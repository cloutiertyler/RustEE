//! The original's lockstep checksum, computed from the port's state (`notes/parity.md`).
//!
//! The original's peers compare one `u32` per checksummed communications tick, the second word
//! of `NEMWorldDatabaseChecksumResponse` (0x32), computed by `WriteOutOfSyncDump_00545ebf` with
//! the flag set the tick passes (1). It is a plain wrapping sum: every complex unit's hit points
//! and tile, the physics ticks run, the synchronized generator's state and the count of input
//! messages executed. [`World::checksum`] remains the port's own, stronger check; this one is
//! for comparing with the original.
//!
//! What the port only approximates: the set of units (a corpse stands in for a unit not yet
//! deleted) and their tiles (the original moves a unit's tile from positions computed in x87
//! extended precision). The generator's state is the world's own: the port draws from the
//! original's `URandom`, seeded as the original seeds it. The message count is not the port's
//! to give, since its commands are not the original's messages, so the caller supplies it
//! ([`OriginalCounters`]).

use crate::world::World;
use scenario::players::OFF_MAP;

/// The term of the original's checksum that the port does not hold the original's way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OriginalCounters {
    /// Messages addressed to every peer that the original's communications ticks have executed
    /// (`DAT_00919b68`), selection messages included.
    pub messages: u32,
    /// The current physics tick the loaded file restored (`EEPhysics+0x80`, read by
    /// `EEPhysics::Restore` 0054664b from the multiplayer chunk), which the original counts on
    /// from rather than from 0: a scenario keeps its editor's count (`notes/parity.md` 7.9).
    pub physics_ticks_loaded: u32,
    /// What the ticks run (`EEPhysics+0xb4`) add to the world's tick in the same way: a saved
    /// game keeps the count and the original goes on from it. No checksum holds it; the
    /// out-of-sync dump's "Dumped on PT" does (00545ebf), so both machines' dumps say one tick.
    pub ticks_run_loaded: u32,
}

/// One complex unit's term under the communications tick's flags (`EEComplexUnit::GetChecksum`
/// 005ec507, bit 1): hit points plus tile y plus tile x, wrapping as the original's `add` does.
pub fn unit_term(hit_points: i32, (tile_x, tile_y): (i32, i32)) -> u32 {
    assert!(tile_x == OFF_MAP || tile_x >= 0, "a tile of the grid, or off the map");
    assert!(tile_y == OFF_MAP || tile_y >= 0, "a tile of the grid, or off the map");
    assert_eq!(tile_x == OFF_MAP, tile_y == OFF_MAP, "off the map on both axes or neither");
    let term = hit_points.wrapping_add(tile_y).wrapping_add(tile_x);
    assert_eq!(term.wrapping_sub(tile_x).wrapping_sub(tile_y), hit_points, "only a sum went in");
    u32::from_ne_bytes(term.to_ne_bytes())
}

/// The original's combination (`WriteOutOfSyncDump_00545ebf` with flags 1): the units' terms,
/// then the current physics tick, the generator's state (`EEPhysics + 0x18`, its current state,
/// not its starting seed) and the messages executed, summed modulo 2^32. Order does not matter
/// to a sum; it is kept to match the reading.
pub fn combine(units: u32, physics_ticks: u32, generator: u32, counters: OriginalCounters) -> u32 {
    let physics_ticks = physics_ticks.wrapping_add(counters.physics_ticks_loaded);
    let sum =
        units.wrapping_add(physics_ticks).wrapping_add(generator).wrapping_add(counters.messages);
    // Subtracting each term back recovers the units' sum: nothing but addition went in.
    assert_eq!(sum.wrapping_sub(counters.messages).wrapping_sub(generator), {
        units.wrapping_add(physics_ticks)
    });
    assert_eq!(sum.wrapping_sub(physics_ticks.wrapping_add(generator)), {
        units.wrapping_add(counters.messages)
    });
    sum
}

impl World<'_> {
    /// The checksum the original would send for this state in its 0x32 response, given the
    /// message count the port does not keep ([`OriginalCounters`]). `notes/parity.md` §4 says
    /// which terms are exact.
    pub fn original_checksum(&self, counters: OriginalCounters) -> u32 {
        let mut units = 0u32;
        let mut counted = 0u32;
        for unit in self.units() {
            let Some(term) = self.original_unit_term(unit) else { continue };
            units = units.wrapping_add(term);
            counted += 1;
        }
        assert!(crate::map::index(counted) <= self.units().len(), "each unit at most once");
        assert!(counted <= self.unit_count, "only units the world has placed");
        // The towns' patrol points are complex units on the original's list (`crate::start`).
        let units = units.wrapping_add(self.town_points_term());
        // So are the points the patrol orders made (`crate::reserved_ids`).
        let units = units.wrapping_add(self.patrol_points_term());
        // And every projectile, in flight or in its remains (`crate::remains`).
        let units = units.wrapping_add(self.projectiles_term());
        let generator = self.random_state();
        let sum = combine(units, self.tick(), generator, counters);
        assert_eq!(sum.wrapping_sub(units), combine(0, self.tick(), generator, counters));
        sum
    }

    /// A unit's term, or `None` when the original would not have it on its complex-unit list:
    /// a simple unit, or one deleted: a unit was queued for delete as its Dead
    /// action began, and `EEPlayer::DeleteQueuedUnits` (0055f947) at the tick's end unlinks it
    /// from the list (its slot 1, `RTSUnit::Invalidate` 00628b8e, then `RTSUnit::Unlink`), as
    /// `World::delete_queued` does. One a message killed since the last tick is still listed
    /// (`crate::communications`), and one a file held queued, so long as no physics tick has run.
    pub fn original_unit_term(&self, unit: &crate::units::Unit) -> Option<u32> {
        let tile = self.original_listed_tile(unit)?;
        assert!(self.sound(unit), "the living have health");
        let hit_points =
            i32::try_from(unit.signed_hit_points()).expect("hit points fit the original's i32");
        let term = unit_term(hit_points, tile);
        assert_eq!(unit.held, tile.0 == OFF_MAP, "off the map exactly when held");
        assert!(unit.held || (tile.0 >= 0 && tile.1 >= 0), "a placed unit stands on the grid");
        Some(term)
    }
}

impl World<'_> {
    /// Where a saved game would have `unit`, its footprint's low tile (or -10000 twice when it is
    /// held), and its greatest hit points, which turn the save's ratio back.
    pub fn original_place(&self, unit: &crate::units::Unit) -> ((i32, i32), u32) {
        let tile =
            if unit.held { (OFF_MAP, OFF_MAP) } else { crate::original::tile_of(self, unit, true) };
        assert_eq!(tile.0 == OFF_MAP, tile.1 == OFF_MAP, "off the map on both axes or neither");
        assert_eq!(unit.held, tile.0 == OFF_MAP, "off the map exactly when held");
        (tile, self.class_of(unit).hit_points)
    }

    /// Whether a game the original saved now would hold `unit`: a resource struck to no hit
    /// points and not yet used up is dead and still there (`EEPlayer::Save`'s buckets).
    pub fn original_holds(&self, unit: &crate::units::Unit) -> bool {
        let holds = !self.leaves_no_entry(unit);
        assert!(holds || !unit.alive, "the living are held");
        assert!(holds || unit.corpse == 0 || unit.deleted, "so are bodies");
        holds
    }

    /// The codes of the powers `player`'s civilization holds, in the order bought.
    pub fn power_codes(&self, player: u8) -> &[u16] {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let codes = self.civilizations.record(player).powers();
        assert!(codes.len() <= crate::civilization::POWERS_MAX, "a bounded list");
        codes
    }

    /// The serial `player`'s next unit takes (`+0x458`).
    pub fn next_serial(&self, player: u8) -> u32 {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let next = self.serials[usize::from(player)];
        assert!(next <= crate::units::SERIAL_MAX, "inside the id's serial");
        next
    }

    /// The tile a unit on the original's complex-unit list stands on (-10000 twice when held),
    /// or `None` when the original would not have it there ([`World::original_checksum`]).
    pub(crate) fn original_listed_tile(&self, unit: &crate::units::Unit) -> Option<(i32, i32)> {
        let class = self.class(unit.class)?;
        // The dead stay listed until a physics tick's end deletes them: those a message killed
        // since the last one, and those a file held queued for delete, which the load queues
        // again (`EEPlayer::RestoreUnit` 00558daf). The units a message made are on no list
        // before it (`crate::communications`).
        let listed = !unit.deleted;
        let waits = self.commanded && self.unit_waits(unit.id);
        if !crate::units::is_complex(class, unit.class) || !listed || waits {
            return None;
        }
        let tile =
            if unit.held { (OFF_MAP, OFF_MAP) } else { crate::original::tile_of(self, unit, true) };
        assert_eq!(tile.0 == OFF_MAP, tile.1 == OFF_MAP, "off the map on both axes or neither");
        assert!(unit.held || (tile.0 >= 0 && tile.1 >= 0), "a placed unit stands on the grid");
        Some(tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unit term is the wrapping sum of hit points and both tile coordinates, and a held
    /// unit's tile counts as -10000 twice, so its term wraps below zero.
    #[test]
    fn a_unit_adds_its_hit_points_and_tile() {
        assert_eq!(unit_term(50, (3, 4)), 57);
        assert_eq!(unit_term(0, (0, 0)), 0);
        assert_eq!(unit_term(100, (OFF_MAP, OFF_MAP)), 100u32.wrapping_sub(20_000));
        assert_eq!(unit_term(i32::MAX, (1, 0)), 0x8000_0000, "wraps as the x86 add does");
    }

    /// The combination is a plain sum modulo 2^32: each counter adds one for one, and sums past
    /// 2^32 wrap.
    #[test]
    fn the_terms_add_with_wraparound() {
        let counters =
            OriginalCounters { messages: 7, physics_ticks_loaded: 0, ticks_run_loaded: 0 };
        assert_eq!(combine(57, 40, 1000, counters), 57 + 40 + 1000 + 7);
        let bumped = OriginalCounters { messages: 8, physics_ticks_loaded: 0, ticks_run_loaded: 0 };
        assert_eq!(combine(57, 40, 1000, bumped), combine(57, 40, 1000, counters) + 1);
        assert_eq!(combine(57, 40, 1001, counters), combine(57, 40, 1000, counters) + 1);
        assert_eq!(
            combine(
                0,
                0,
                u32::MAX,
                OriginalCounters { messages: 2, physics_ticks_loaded: 0, ticks_run_loaded: 0 }
            ),
            1
        );
        // The physics tick a scenario restored (neoee-6's dump: 45) adds to the ticks run.
        let loaded =
            OriginalCounters { messages: 7, physics_ticks_loaded: 45, ticks_run_loaded: 0 };
        assert_eq!(combine(57, 40, 1000, loaded), combine(57, 85, 1000, counters));
    }

    /// A hand-built world: two fighters (made complex), a held fighter and a tree (a resource,
    /// so simple). The checksum is the three fighters' terms plus the counters; the tree adds
    /// nothing; a unit losing hit points lowers it by as many; and the order of units does not
    /// matter, so swapping two units' places leaves it alone.
    #[test]
    fn a_world_sums_its_complex_units() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 2;
        assert!(fixture.classes[3].unit_class <= 1, "the tree is a resource");
        let mut world = fixture.world(1);
        world.spawn(1, 1, 2.5, 3.5, Some(40)).unwrap();
        world.spawn(1, 1, 5.5, 1.5, Some(30)).unwrap();
        world.spawn_held(1, 1, Some(20), 1 << 24 | 100).unwrap();
        world.spawn(0, 3, 4.5, 4.5, None).unwrap();
        let counters =
            OriginalCounters { messages: 3, physics_ticks_loaded: 0, ticks_run_loaded: 0 };
        assert_eq!(world.random_state(), 1, "the generator's state is the seed before a tick");
        let units = (40 + 2 + 3) + (30 + 5 + 1) + (20u32.wrapping_sub(20_000));
        let expected = units.wrapping_add(world.tick()).wrapping_add(1 + 3);
        assert_eq!(world.original_checksum(counters), expected);
        world.units[0].hit_points -= 10;
        assert_eq!(world.original_checksum(counters), expected - 10);
        world.units.swap(0, 1);
        assert_eq!(world.original_checksum(counters), expected - 10, "order is irrelevant");
    }

    /// A dead unit counts while its body remains (with 0 hit points) and drops out once the
    /// body is gone.
    #[test]
    fn a_corpse_counts_until_it_is_gone() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 2;
        let mut world = fixture.world(1);
        world.spawn(1, 1, 2.5, 3.5, Some(40)).unwrap();
        let counters = OriginalCounters::default();
        assert_eq!(world.original_checksum(counters), 45 + world.tick() + 1, "seed 1 is the state");
        let unit = &mut world.units[0];
        (unit.alive, unit.hit_points, unit.corpse) = (false, 0, crate::death::BODY);
        assert_eq!(world.original_checksum(counters), 5 + world.tick() + 1);
        world.units[0].corpse = 0;
        world.delete_queued();
        assert_eq!(world.original_checksum(counters), world.tick() + 1);
    }
}
