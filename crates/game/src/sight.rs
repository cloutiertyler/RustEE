//! What a unit sees by its state (`notes/world.md` 4.3).
//!
//! A complex unit lays its sight down through its slot 15 (`EEComplexUnit::virtual_15`
//! 005ea210, at a tile) and takes it up through slot 26 (`UnseeAt_005ef0e4`), both gated alike:
//! a sight above 0, an owner whose sight is on (`+0x466`), a place on the map and the global
//! switch `DAT_008b0fa8`. Simple units (trees, mines, rocks) have neither: their slots are
//! `ret 8` (00474e82). What is laid down depends on the unit:
//!
//! - a building whose foundation is not yet begun (class slot 21 and unit slot 22, `+0x345`)
//!   sees nothing, and the rest is skipped (005ea2a4, 005ef175);
//! - a unit with no hit points, or one not finished (`+0x340` clear: a begun foundation), sees
//!   its footprint's tiles only, through `EEPlayer::SeeTile` (so its owner's sharers see them);
//! - any other sees the disk round its centre (`StampLineOfSight_005f8554`).
//!
//! Then, in the last two cases, a wonder (its class's tech of kind 4) is seen by every player:
//! each player from slot 1 sees its footprint, again through `SeeTile`.
//!
//! The state changes in four places, each taking the old sight up before laying the new down
//! where the original does: a foundation begins (`EEComplexUnit::PartFinished` 005ec237 lays
//! the footprint), a site is finished (`SetConstructionFinished_005eff65` takes the footprint up
//! and lays the disk), a unit dies (`EEUnit::Kill` 00616c31 takes its living sight up, zeroes
//! its hit points and lays the body's footprint) and a body is deleted
//! (`EEPlayer::DeleteQueuedUnits` 0055f947, unit slot 9, which is slot 26 at its tile).
//!
//! A unit made while a tick runs sees nothing before the tick's end: its maker sets its tile
//! without telling anyone (`SetTile(x, y, 0)` in `Initialize_005ed24b`), and the first to call
//! its slot 15 is its `AddUnit` (`RTSPlayer::AddUnit` 0055f8fb, unit slot 3, 005f3467), which
//! waits for that end. So it is for the unit an upgrade or a new owner makes of another
//! (`crate::rebuilt`): what is left of the old one's sight is its body's footprint, for its old
//! owner, until the body goes. The computer player's scans, which run in between, find no enemy
//! that only the replaced unit saw **[sure: NeoEE, game 5019, tick 11551: a battleship's
//! group scans with its one ship upgraded in the tick, lists nobody and stops fighting]**.
//! [`World::sees_when_added`] ends the wait. **[port: the new unit's footprint, on the old one's
//! tiles, stands for the body's.]**
//!
//! A finished building seeing its disk also has its footprint seen raw (`RTSTile::See`) by
//! each entry of its owner's list `+0x824` (its items from `+0x828`), which wonder power 5
//! fills ([`World::lent_sight`]), and a class of wonder power 3, the Lighthouse, sees every
//! water tile within `dbworld` row 74 of its centre (`FUN_005129ce`, its unsee `FUN_00511b5b`,
//! the tiles listed by `FUN_00635288`).
//!
//! Slots 15 and 26 also ask the global `DAT_008b0fa8`, which only `EEWorld::SetUpGame`
//! (0052e7c8, clear while it builds the world, set before "Game initialized") and the
//! scenario editor (`EEUIFScenarioEditor::Open` 0058f363) clear: in play it is always set, and
//! the port lays each unit's sight as it places it (`World::spawn`), so it is not kept: nothing
//! reads the counters in between, and they end the same. The
//! local player's mesh fog counters the slots raise beside (`MarkTileForRedraw_0051426e`) are
//! drawing only.
//!
//! A living unit changing tile moves only its disk (`UpdateLineOfSight` 005f1379): by one tile
//! on each axis at most, the new disk's outer rings beyond the old centre are seen and the old
//! disk's beyond the new centre unseen (`MoveLineOfSight_005f8cc4`, [`World::move_sight`]).

use crate::units::{Unit, is_building, is_complex};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The player slots, as a count of viewers.
#[allow(clippy::cast_possible_truncation, reason = "a handful of slots")]
const VIEWERS_MAX: u32 = PLAYER_COUNT_MAX as u32;
const _: () = assert!(VIEWERS_MAX as usize == PLAYER_COUNT_MAX);

/// The wonder power of a class whose buildings see water far off: the Lighthouse
/// (`class+0x5b4` tested against 3 in slots 15 and 26).
const LIGHTHOUSE_POWER: u8 = 3;

/// Whether `unit` is a foundation not yet begun (unit slot 22, `EEComplexUnit` 005f3487, byte
/// `+0x345`): set as a foundation is laid, cleared as a build step first takes it past 1 hit
/// point ([`World::begin_site`]). Such a site sees nothing and blocks no mover.
pub(crate) fn waiting_to_begin(unit: &Unit) -> bool {
    let waiting = unit.foundation && !unit.begun;
    assert!(!waiting || unit.foundation, "only a site waits");
    assert!(!(waiting && unit.begun), "a begun site no longer waits");
    waiting
}

/// `Unit::sight_waits` of a unit made this tick: it sees nothing yet. A rebuilt unit has one
/// more than its old owner's slot, which is less.
pub(crate) const NEWBORN: u8 = u8::MAX;
const _: () = assert!(VIEWERS_MAX < NEWBORN as u32, "an owner's mark is another");

/// What a unit's sight lays down ([`World::sight_mode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sight {
    /// A building's foundation not yet begun: nothing, not even a wonder's footprint.
    Nothing,
    /// Without hit points, or not finished: its footprint's tiles. The slots ask `+0x3c`
    /// (005ea2aa, 005ef17b), not whether it died: a dead runway piece that its site's builders
    /// gave hit points sees its disk once the site is finished.
    // ORIGINAL BUG: a finished building a repair leaves at 0 or below (`Unit::spent`) keeps the
    // disk it laid, since `SetHitPoints` (00616f30) moves no sight, and whatever has it take up
    // its sight after that (a kill, a longer line of sight) takes up its footprint alone.
    Footprint,
    /// The disk of its line of sight round its centre.
    Disk,
    /// Rebuilt this tick: the footprint of the old unit's body, for this player, its owner.
    Body(u8),
}

impl World<'_> {
    /// What `unit` lays down when it sees, or `None` when slots 15 and 26 do nothing for it: a
    /// simple unit, one off the map, or one whose sight is 0 or less.
    pub(crate) fn sight_mode(&self, unit: &Unit) -> Option<Sight> {
        let class = self.class_of(unit);
        if unit.sight_waits == NEWBORN {
            return None;
        }
        // An owner whose sight is off (`+0x466` clear) lays none down nor takes any up, as
        // slots 15 and 26 and `UpdateLineOfSight` (005f1379) test before anything else.
        let blind = !self.sight_on(unit.owner);
        if blind || unit.held || !is_complex(class, unit.class) || class.line_of_sight <= 0.0 {
            return None;
        }
        let mode = if unit.sight_waits != 0 {
            Sight::Body(unit.sight_waits - 1)
        } else if is_building(class) && waiting_to_begin(unit) {
            Sight::Nothing
        } else if unit.hit_points == 0 || unit.foundation {
            Sight::Footprint
        } else {
            Sight::Disk
        };
        Some(mode)
    }

    /// Unit `index`'s `AddUnit` at the tick's end has it see (unit slot 3, 005f3467): what it
    /// lays from now on, dead or alive, in place of nothing or of its old body's footprint.
    pub(crate) fn sees_when_added(&mut self, index: u32) {
        let at = crate::map::index(index);
        if self.units[at].sight_waits == 0 {
            return;
        }
        let waits = self.units[at].sight_waits;
        assert!(waits == NEWBORN || u32::from(waits) <= VIEWERS_MAX, "new, or its old owner's");
        self.sight(index, false);
        self.units[at].sight_waits = 0;
        self.sight(index, true);
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units[at].sight_waits, 0, "it waits no more");
    }

    /// The low corner and side of `unit`'s footprint: its class's tile size (`class+0x58c`)
    /// square from the tile the original keeps (`+0x1c`, `+0x20`), which for a unit one tile
    /// wide is the tile under it.
    fn sight_footprint(&self, unit: &Unit) -> ((u32, u32), u32) {
        let size = self.class_of(unit).tile_size.clamp(1, 16);
        let corner = if size < 2 { unit.tile() } else { unit.corner(size) };
        assert!((1..=16).contains(&size), "a bounded footprint");
        assert!(corner.0 < self.map.side() && corner.1 < self.map.side(), "on the grid");
        (corner, size)
    }

    /// `player` sees (or, with `see` false, stops seeing) every tile of `unit`'s footprint, x
    /// outer and y inner from the corner, as `EEPlayer::SeeTile` (00559153) and `UnseeTile`
    /// (00555ef7) do: for itself and each of its sharers ([`World::sight_sharers`]).
    pub(crate) fn footprint_sight(&mut self, unit: &Unit, player: u8, see: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let ((x, y), size) = self.sight_footprint(unit);
        let viewers = self.sight_sharers(player) | 1 << player;
        let mut touched = 0u32;
        let before = self.map.first_sights(u32::from(player));
        for tx in x..x + size {
            for ty in y..y + size {
                for viewer in crate::sharing::each_player(viewers).map(u32::from) {
                    touched += u32::from(self.map.stamp_tile(viewer, tx, ty, see));
                }
            }
        }
        // `SeeTile` counts the player's own first sights as tiles explored, not its sharers'.
        self.count_explored(player, before);
        assert!(touched <= size * size * VIEWERS_MAX, "each tile once a viewer");
    }

    /// Whether `unit`'s class is a wonder: its tech's kind is 4 (`GetUnitTypeTechNode_0040dce7`,
    /// node `+8`, `+0x48`).
    pub(crate) fn is_wonder(&self, unit: &Unit) -> bool {
        let tech_id = self.class_of(unit).tech_id;
        let wonder = crate::techs::find(self.rules.techs, tech_id)
            .is_some_and(|tech| tech.kind == crate::epochs::WONDER_KIND);
        assert!(!wonder || tech_id != 0, "a wonder has a tech");
        wonder
    }

    /// A wonder's footprint, seen (or no longer) by every player from slot 1, in slot order,
    /// whatever its state once it is begun (the tail of slots 15 and 26).
    pub(crate) fn wonder_sight(&mut self, unit: &Unit, see: bool) {
        if !self.is_wonder(unit) {
            return;
        }
        let mut players = 0u32;
        for player in 1..PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a slot");
            if self.player(player).is_some() {
                self.footprint_sight(unit, player, see);
                players += 1;
            }
        }
        assert!(players < VIEWERS_MAX, "never the world's slot");
    }

    /// The centre the original stamps a unit's sight round (`OffsetPointByFootprint_005ec443`):
    /// its footprint's low corner plus half its side, plus a half for a unit one tile wide.
    fn sight_center(&self, unit: &Unit) -> (f32, f32) {
        let ((x, y), size) = self.sight_footprint(unit);
        let half = if size < 2 { 0.5 } else { size as f32 * 0.5 };
        assert!((0.5..=8.0).contains(&half), "half a footprint");
        assert!(x < self.map.side() && y < self.map.side(), "on the grid");
        (x as f32 + half, y as f32 + half)
    }

    /// The tile `unit`'s disk is stamped round: the one its centre is on, half its side past the
    /// tile it keeps ([`World::sight_center`]). That is where it stands, but for a building
    /// whose tile was moved to its middle ([`Unit::tile_on_middle`]).
    pub(crate) fn sight_tile(&self, unit: &Unit) -> (u32, u32) {
        let (x, y) = unit.tile();
        if !unit.tile_on_middle {
            return (x, y);
        }
        let half = self.class_of(unit).tile_size.clamp(1, 16) / 2;
        assert!(half > 0, "a building of two tiles at least");
        assert!(unit.off_map.is_none(), "no flier");
        (x + half, y + half)
    }

    /// What a finished building lays down after its disk (the tail of slots 15 and 26): its
    /// footprint raw (`RTSTile::See` and `Unsee`, so not their own sharers) for each entry of
    /// its owner's list `+0x824` (the vector's items from `+0x828`), which wonder power 5
    /// fills (`AddSightSharer_005545e3`, [`World::lent_sight`]): entry by entry, x outer and y
    /// inner; then a Lighthouse's water.
    pub(crate) fn building_sight(&mut self, unit: &Unit, see: bool) {
        let class = *self.class_of(unit);
        if !is_building(&class) {
            return;
        }
        let ((x, y), size) = self.sight_footprint(unit);
        let lent = self.lent_sight(unit);
        let mut entries = 0u32;
        for (sharer, count) in (0u32..).zip(lent) {
            for _ in 0..count {
                entries += 1;
                for tx in x..x + size {
                    for ty in y..y + size {
                        self.map.stamp_tile(sharer, tx, ty, see);
                    }
                }
            }
        }
        assert!(entries <= VIEWERS_MAX * u32::from(u8::MAX), "a bounded list");
        if class.wonder_power == LIGHTHOUSE_POWER {
            self.lighthouse_sight(unit, see);
        }
        assert!(size <= 16, "a bounded footprint");
    }

    /// A Lighthouse's owner sees (or stops seeing) every water tile within `dbworld` row 74 of
    /// its centre, itself only (`FUN_005129ce` and `FUN_00511b5b` with their last argument 0:
    /// `FUN_00559241`, `FUN_00555f97`, no sharers). The tiles are `FUN_00635288`'s: for a reach
    /// of at most 1 the centre's tile; otherwise, x outer and y inner over the square
    /// `floor(c − r)..=floor(c + r)`, each tile whose corner nearest the centre (on each axis the
    /// tile's far edge when the centre lies past its middle) is within the reach. A water tile
    /// is one the terrain mesh marks (its byte 3, `cmp` at 00512b4f), whatever its height is now:
    /// a runway strip over the sea stays marked.
    fn lighthouse_sight(&mut self, unit: &Unit, see: bool) {
        let reach = self.rules.combat.lighthouse_sight;
        let (center_x, center_y) = self.sight_center(unit);
        let (owner, side) = (u32::from(unit.owner), self.map.side());
        assert!(reach.is_finite() && reach >= 0.0, "a reach");
        let before = self.map.first_sights(owner);
        let (map, mut seen) = (&mut self.map, 0u32);
        crate::triggers::placement::disk((center_x, center_y), reach, &mut |(x, y)| {
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return };
            if map.tile(x, y).is_some() && map.is_water(x, y) {
                seen += u32::from(map.stamp_tile(owner, x, y, see));
            }
        });
        // `AddOwnSight` (00559241) counts its first sights as tiles explored.
        self.count_explored(unit.owner, before);
        assert!(seen <= side * side, "tiles of the map");
    }

    /// Unit `index`, alive, has moved from tile `from` to the tile it now stands on, which
    /// differs (`UpdateLineOfSight` 005f1379 with both tiles on the map): only its disk moves,
    /// for its owner and the owner's sharers. A move of at most one tile on each axis sees the
    /// new disk's outer rings beyond the old centre, then unsees the old disk's beyond the new
    /// (`MoveLineOfSight_005f8cc4`); a longer one unsees the old disk and sees the new. The
    /// centres are the tiles' plus a half, which differ from the original's footprint centres
    /// by the same fraction at both ends, so every distance and tile is the same.
    pub(crate) fn move_sight(&mut self, index: u32, from: (u32, u32)) {
        let unit = self.units[crate::map::index(index)];
        assert_eq!(self.sight_mode(&unit), Some(Sight::Disk), "a living unit's disk moves");
        let to = self.sight_tile(&unit);
        assert_ne!(to, from, "a change of tile");
        let radius = self.class_of(&unit).line_of_sight.min(rts_engine::map::SIGHT_RADIUS_MAX);
        let (old, new) =
            ((from.0 as f32 + 0.5, from.1 as f32 + 0.5), (to.0 as f32 + 0.5, to.1 as f32 + 0.5));
        let near = from.0.abs_diff(to.0) <= 1 && from.1.abs_diff(to.1) <= 1;
        let sharers = self.sight_sharers(unit.owner);
        let owner = u32::from(unit.owner);
        let players =
            || core::iter::once(owner).chain(crate::sharing::each_player(sharers).map(u32::from));
        let before = self.map.first_sights(owner);
        for player in players() {
            if near {
                self.map.stamp_ring_delta(player, new, old, radius, true);
            } else {
                self.map.stamp(player, new.0, new.1, radius, true);
            }
        }
        // The owner's first sights are tiles explored (`SeeTile` from
        // `SeeLineOfSightRingDelta_005f86f4` and `StampLineOfSight_005f8554`).
        self.count_explored(unit.owner, before);
        for player in players() {
            if near {
                self.map.stamp_ring_delta(player, old, new, radius, false);
            } else {
                self.map.stamp(player, old.0, old.1, radius, false);
            }
        }
        assert!(radius <= rts_engine::map::SIGHT_RADIUS_MAX, "a sight the map stamps");
    }

    /// A foundation's construction begins as a build step takes it to 2 hit points or more
    /// (`EEUGBuildRepair::virtual_29` 0060d7a5, `notes/citizens.md` 5.3): slot 25 clears its
    /// waiting byte `+0x345`, and `EEComplexUnit::PartFinished` (005ec237) lays its sight down,
    /// its footprint now. Returns whether it began now.
    pub(crate) fn begin_site(&mut self, index: u32) -> bool {
        let site = self.units[crate::map::index(index)];
        if !site.alive || !site.foundation || site.begun || site.hit_points < 2 {
            return false;
        }
        self.lay_begun(index);
        assert!(self.units[crate::map::index(index)].begun, "begun");
        assert!(self.units[crate::map::index(index)].foundation, "still a site");
        true
    }

    /// The site at `index` waits no longer: its byte `+0x345` is cleared and its footprint's
    /// sight laid down. For a build step's beginning, and for a replanted farm, which is laid
    /// so: `ReplantFarm` (0061f097) passes 0 to the class's create slot, which hands it to slot
    /// 25 (0061ecef), where `CreateBuildingFoundation_0062ef8a` passes 1. So its player adds the
    /// farm to its towns in the flush that ends the replant (0055c34b, `crate::active`).
    pub(crate) fn lay_begun(&mut self, index: u32) {
        assert!(self.units[crate::map::index(index)].foundation, "a site");
        let blocked = self.blocker_of(index);
        self.units[crate::map::index(index)].begun = true;
        // From here on its tiles refuse the units updated after its builder.
        self.blocking_changed(index, blocked);
        // Its chained parts begin before it lays its own sight (`crate::runway_pieces`).
        self.begin_parts(index);
        self.sight(index, true);
        assert!(!waiting_to_begin(&self.units[crate::map::index(index)]), "it waits no longer");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Player `player`'s counter at tile `(x, y)`.
    fn counter(world: &World<'_>, player: u8, (x, y): (u32, u32)) -> u16 {
        world.map.visibility(u32::from(player), x, y)
    }

    /// A building three tiles wide, laid as a foundation, sees nothing until it begins, then
    /// its nine footprint tiles only, then its disk once finished, as slots 15 and 26 lay them
    /// down; when it dies its owner still sees the body's footprint, and the body's deletion
    /// takes that up, leaving every tile explored at 1.
    #[test]
    fn a_site_sees_nothing_then_its_footprint_then_its_disk() {
        let mut fixture = Fixture::sized(40);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        let mut world = fixture.world(2);
        let site = world.spawn_foundation(1, 4, (40.5, 40.5)).expect("a site");
        let index = world.index_of(site).expect("spawned");
        let far = (40, 44);
        assert_eq!(counter(&world, 1, (40, 40)), 0, "a waiting site sees nothing");
        world.unit_mut(index).hit_points = 2;
        assert!(world.begin_site(index), "it begins");
        assert!(!world.begin_site(index), "once");
        for x in 39..42 {
            for y in 39..42 {
                assert_eq!(counter(&world, 1, (x, y)), 2, "the footprint is seen");
            }
        }
        assert_eq!(counter(&world, 1, (42, 40)), 0, "only the footprint");
        let maximum = world.kind(1, 4).hit_points;
        world.unit_mut(index).hit_points = maximum;
        assert!(world.finish_construction(index, 1), "finished");
        assert_eq!(counter(&world, 1, (40, 40)), 2, "the disk, the footprint taken up");
        assert_eq!(counter(&world, 1, far), 2, "four tiles out");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert_eq!(counter(&world, 1, far), 1, "the disk is taken up");
        assert_eq!(counter(&world, 1, (40, 40)), 2, "the body's footprint stays seen");
        world.dead_at_once(index);
        world.delete_queued();
        assert_eq!(counter(&world, 1, (40, 40)), 1, "the deleted body's is taken up");
        assert_eq!(counter(&world, 1, (39, 39)), 1, "explored stays explored");
    }
    /// A finished wonder (its class's tech of kind 4) has its footprint seen by every player,
    /// the enemy too, and only its footprint for the others; its removal takes it up again.
    #[test]
    fn every_player_sees_a_wonder() {
        let mut fixture = Fixture::sized(40);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        let wonder = fixture.techs.iter_mut().find(|t| t.id == 9200).expect("the tech");
        wonder.kind = crate::epochs::WONDER_KIND;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let id = world.spawn(1, 4, 40.5, 40.5, None).expect("a wonder");
        let index = world.index_of(id).expect("spawned");
        assert_eq!(counter(&world, 2, (39, 41)), 2, "the enemy sees its footprint");
        assert_eq!(counter(&world, 2, (42, 40)), 0, "and nothing round it");
        assert_eq!(counter(&world, 1, (40, 40)), 3, "its owner, by its disk and the footprint");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        world.dead_at_once(index);
        world.delete_queued();
        assert_eq!(counter(&world, 2, (39, 41)), 1, "explored, no longer seen");
        assert_eq!(counter(&world, 1, (40, 40)), 1, "explored, no longer seen");
    }

    /// A wonder's foundation shows nobody anything until it begins: slots 15 and 26 leave at once
    /// for a waiting building (005ea2a4, 005ef175), before the wonder's part. Begun, every player
    /// sees its footprint, counted once (0 to 2). In a game against NeoEE an order was refused
    /// on a tile the port held explored for having such a site on it.
    #[test]
    fn nobody_sees_a_wonder_before_it_begins() {
        let mut fixture = Fixture::sized(40);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        let wonder = fixture.techs.iter_mut().find(|t| t.id == 9200).expect("the tech");
        wonder.kind = crate::epochs::WONDER_KIND;
        let mut world = fixture.world(3);
        let site = world.spawn_foundation(1, 4, (40.5, 40.5)).expect("a site");
        let index = world.index_of(site).expect("spawned");
        for player in 1..3 {
            assert_eq!(counter(&world, player, (39, 41)), 0, "a waiting wonder is hidden");
        }
        assert!(!world.explored(2, (39, 41)), "unexplored, so nothing may be built there");
        world.unit_mut(index).hit_points = 2;
        assert!(world.begin_site(index), "it begins");
        assert_eq!(counter(&world, 2, (39, 41)), 2, "the enemy sees its footprint, once");
        assert_eq!(counter(&world, 1, (39, 41)), 3, "its owner, as its site and as a wonder");
    }

    /// A Lighthouse (wonder power 3) seeing its disk also lets its owner, and only its owner,
    /// see every water tile within `dbworld` row 74 (70 tiles in the even tables) of its centre,
    /// and no dry tile past its disk; its removal takes the water up again, leaving it explored.
    #[test]
    fn a_lighthouse_sees_the_water() {
        let mut fixture = Fixture::sized(40);
        fixture.shape(|x, _| if x >= 50 { -2.0 } else { 0.0 });
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 5.0;
        fixture.classes[4].wonder_power = super::LIGHTHOUSE_POWER;
        let mut world = fixture.world(2);
        let id = world.spawn(1, 4, 40.5, 40.5, None).expect("a lighthouse");
        let index = world.index_of(id).expect("spawned");
        assert!(world.map.lowest(60, 40) < 0.0, "the sea");
        assert_eq!(counter(&world, 1, (60, 40)), 2, "water twenty tiles out is seen");
        assert_eq!(counter(&world, 1, (55, 60)), 2, "and twenty-four tiles away diagonally");
        assert_eq!(counter(&world, 1, (48, 40)), 0, "dry land past the disk is not");
        assert_eq!(counter(&world, 2, (60, 40)), 0, "nor by anyone else");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert_eq!(counter(&world, 1, (60, 40)), 1, "taken up as it dies");
    }

    /// The strip an Airport's runway raises over the sea (0061f0de) stands at the land's height
    /// with its lowest corners, but its tiles stay marked as water in the terrain mesh: a
    /// Lighthouse goes on seeing them, and a saved game keeps them marked (NeoEE, game 88047,
    /// tick 13,151). Dry land beside it is not seen.
    #[test]
    fn a_lighthouse_sees_a_runway_over_the_sea() {
        let sea = || {
            let mut fixture = Fixture::sized(40);
            fixture.shape(|x, _| if x >= 50 { -2.0 } else { 0.0 });
            fixture.classes[4].unit_class = 2;
            fixture.classes[4].line_of_sight = 5.0;
            fixture.classes[4].wonder_power = super::LIGHTHOUSE_POWER;
            fixture
        };
        let (mut fixture, mut other) = (sea(), sea());
        let mut world = fixture.world(2);
        assert!(world.map.set_heights((56, 38), (58, 42), 0.0) > 0, "the strip's vertices");
        for (x, y) in (56..58).flat_map(|x| (38..42).map(move |y| (x, y))) {
            assert!(world.map.set_lowest(x, y, 0.0), "and its tiles' lowest corners");
        }
        assert!(world.map.lowest(57, 40) >= 0.0 && world.map.is_water(57, 40), "raised water");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).expect("room") as usize;
        let mut loaded = other.world(2);
        crate::save::load(&mut loaded, &bytes[..length]).expect("a save");
        assert!(loaded.map.is_water(57, 40), "kept by the save");
        assert!(loaded.map.is_water(60, 40) && !loaded.map.is_water(40, 40), "sea and land");
        for world in [&mut world, &mut loaded] {
            world.spawn(1, 4, 40.5, 40.5, None).expect("a lighthouse");
            assert_eq!(counter(world, 1, (57, 40)), 2, "the raised water is seen");
            assert_eq!(counter(world, 1, (48, 40)), 0, "dry land past the disk is not");
        }
    }

    /// A walking unit's disk moves by ring deltas (`MoveLineOfSight_005f8cc4`): after a walk of
    /// one-tile steps, straight and diagonal, its owner sees exactly the disk round where it
    /// stands, and everything it passed stays explored.
    #[test]
    fn a_walker_moves_its_disk_by_rings() {
        let mut fixture = Fixture::sized(40);
        fixture.classes[1].line_of_sight = 6.0;
        let mut world = fixture.world(2);
        let id = world.spawn(1, 1, 40.5, 40.5, None).expect("a walker");
        let index = world.index_of(id).expect("spawned");
        for (x, y) in [(41.5, 40.5), (42.5, 41.5), (43.5, 42.5), (43.5, 43.5), (42.5, 44.5)] {
            world.relocate(index, x, y);
        }
        for x in 30..56u32 {
            for y in 30..56u32 {
                let (dx, dy) = (i64::from(x) - 42, i64::from(y) - 44);
                let (dx0, dy0) = (i64::from(x) - 40, i64::from(y) - 40);
                let expected = if dx * dx + dy * dy <= 36 {
                    2
                } else if dx0 * dx0 + dy0 * dy0 <= 36 {
                    1
                } else {
                    counter(&world, 1, (x, y)).min(1)
                };
                assert_eq!(counter(&world, 1, (x, y)), expected, "({x}, {y})");
            }
        }
        assert_eq!(counter(&world, 1, (34, 40)), 1, "the first disk's edge is explored");
    }

    /// The blocker count asks unit slot 22, not the hit points: a waiting foundation blocks no
    /// mover, and a begun one does, even hurt back to 1 hit point.
    #[test]
    fn a_begun_site_blocks_whatever_its_hit_points() {
        let mut fixture = Fixture::sized(40);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(2);
        let site = world.spawn_foundation(1, 4, (40.5, 40.5)).expect("a site");
        let index = world.index_of(site).expect("spawned");
        world.count_blockers();
        assert!(!world.map.blocked(40, 40, false), "a waiting site lets movers through");
        world.unit_mut(index).hit_points = 2;
        assert!(world.begin_site(index), "it begins");
        world.unit_mut(index).hit_points = 1;
        world.count_blockers();
        assert!(world.map.blocked(40, 40, false), "a begun site blocks at 1 hit point");
    }

    /// A site closes its tiles as it begins and opens them as it is killed, in the middle of
    /// the tick, without a new count: a unit standing on it may be pushed about there before
    /// the first blow and after the end, and not between. In the recording lan13 a citizen
    /// walking off a site was pushed once too often, in the tick of the first blow (3403).
    #[test]
    fn a_site_closes_its_tiles_the_moment_it_begins() {
        let mut fixture = Fixture::sized(40);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(2);
        let site = world.spawn_foundation(1, 4, (40.5, 40.5)).expect("a site");
        let walker = world.spawn(1, 1, 40.4, 40.4, None).expect("a walker");
        world.count_blockers();
        let index = world.index_of(site).expect("spawned");
        assert!(!world.pending_units().any(|unit| unit == index), "on its tiles");
        let pushed = |world: &World<'_>| {
            let unit = *world.unit(walker).expect("alive");
            world.may_push(&unit, (unit.x + 0.01, unit.y))
        };
        assert!(pushed(&world), "the site waits");
        world.unit_mut(index).hit_points = 2;
        assert!(world.begin_site(index), "it begins");
        assert!(!pushed(&world), "refused in the same tick");
        world.refresh_blockers();
        assert!(!pushed(&world), "as the next tick counts it");
        world.unit_mut(index).hit_points = 0;
        world.kill_as(index, crate::units::Killed::Gone);
        assert!(pushed(&world), "open once it has no hit points");
        world.refresh_blockers();
        assert!(pushed(&world), "as the next tick counts it");
    }

    /// A unit rebuilt in a tick (a tech's new class, then a new owner) leaves its owner only the
    /// old body's tile until the tick's end, and the new unit's own disk comes with its
    /// `AddUnit`: no counter is left behind when it dies later.
    #[test]
    fn a_rebuilt_unit_sees_again_at_the_ticks_end() {
        let mut fixture = Fixture::new();
        for class in [1, 2] {
            fixture.classes[class].line_of_sight = 2.0;
        }
        fixture.players = 3;
        let mut world = fixture.world(7);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let sees = |world: &World<'_>, player| {
            [(5, 5), (6, 5)].map(|(x, y)| world.map().visibility(player, x, y) >= 2)
        };
        assert_eq!(sees(&world, 1), [true, true], "its disk");
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        assert_eq!(world.units()[0].class, 2, "made anew");
        assert_eq!(sees(&world, 1), [true, false], "the old body's tile alone");
        world.add_pending_units();
        assert_eq!(sees(&world, 1), [true, true], "the new unit's disk");
        world.set_owner(0, 2);
        assert_eq!(sees(&world, 1), [true, false], "the old owner's body");
        assert_eq!(sees(&world, 2), [false, false], "the new owner's unit sees nothing yet");
        world.add_pending_units();
        assert_eq!((sees(&world, 1), sees(&world, 2)), ([false; 2], [true; 2]), "handed over");
        world.added.ticking = false;
        world.sight(0, false);
        assert_eq!(sees(&world, 2), [false, false], "nothing left behind");
    }
}
