//! What a sub-group's task aims at, read as the original reads it: through a counted reference
//! to the unit (`EECPAGTask::SetTargetUnit` 00442246 raises `+0x04`), so one deleted since is
//! still there for the task, on the tile it was deleted on.
//!
//! The deletion (`EEPlayer::DeleteQueuedUnits` 0055f947) takes the unit off its lists and
//! releases the player's own reference (004fcad3), which destroys it only when no other is
//! left; its tile (`+0x1c`, `+0x20`), place (`+0x124`, `+0x128`) and hit points (`+0x3c`) stay
//! as they were. Those are what the task's readers ask: where to pursue it
//! (`ArmRetargetWait` 0045ec4e), whether it moved off the location (slot 108, 0045e59c) or
//! drifted (slot 55, 0045c9ce), and whether it lives (slot 117, 0045f6f5 and the sea's
//! 0044f403).
//!
//! It matters most for a shell over the water, which a sea sub-group takes for a ship
//! (`super::sea_post`) and which is gone a second later: mixed game 5022, tick 4,306, where
//! NeoEE sent five warships to the shell's last tile (43, 85) and the port to (46, 85), where
//! it had been when chosen. The port deletes for good, so it writes the last of a target into
//! each task that names it ([`GoneTarget`]).
//!
//! A unit made anew, by an upgrade or for another owner, is another unit: the old one is killed
//! and deleted where it stood, and the swap puts the new one in a sub-group's members alone
//! (`EECPAttackGroup` slot 74, 0045edac), never in its task. So the task still aims at the old
//! one's last tile ([`World::rebuilt_target_gone`]). NeoEE's game 162, tick 17,515: two warships
//! went on to where such a target had stood, and the port, which had kept nothing of it, sent
//! them to the task's old location.

//!
//! A target off the map has the tile and place (-10000, -10000) (`TakeUnitOffMap_005ef8a8`,
//! `DAT_0082c730`): one inside another unit, or taken by a Time Warp. Killed there, it is let go of
//! by what held it (`DropOccupant` 005ee9e3, from `Kill` 005ed43f), so a pursuit no longer finds
//! the holder: its location becomes that far tile, no tile of the map, and nobody is sent
//! (0045ec4e). So for one upgraded inside a building, whose old unit is killed there. The port has
//! [`OFF_MAP`] for the tile.

use super::groups::{SubGroup, standing_tile};
use crate::units::Unit;
use crate::world::World;

/// The words a gone target takes in a save and the checksum.
pub(super) const GONE_WORDS: usize = 3;
/// The tile of a target off the map, the original's (-10000, -10000): past any map and at least
/// as far from any tile of one, for the tests that ask no more.
pub(super) const OFF_MAP: (u16, u16) = (0x7fff, 0x7fff);
const _: () = assert!(OFF_MAP.0 as u32 >= rts_engine::map::SIDE_MAX, "off every map");
/// `tile` in the original's numbers, where one off the map is (-10000, -10000): for what asks on
/// which side of the map it lies.
pub(super) fn original_tile(tile: (u16, u16)) -> (i64, i64) {
    let off = i64::from(crate::unit_list::OFF_MAP);
    let there = (i64::from(tile.0), i64::from(tile.1));
    assert!(off < 0, "before the first row");
    assert!(there.0 >= 0, "a tile");
    if tile == OFF_MAP { (off, off) } else { there }
}

/// The place of one off the map, on both axes (`DAT_0082c730`).
const OFF_PLACE: f32 = -10_000.0;
/// The mark of hit points left, over the tile in the first word.
const LIVES: u32 = 1 << 31;

/// A target deleted while a task named it: which, its last tile and place (as bits, so that
/// equal means the same), and whether it still had hit points, as a missile that struck does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoneTarget {
    pub id: u32,
    pub tile: (u16, u16),
    pub place: (u32, u32),
    pub lives: bool,
}

impl GoneTarget {
    /// Its last tile, place and life as words; the task's target says which it is.
    pub(super) fn words(self) -> [u32; GONE_WORDS] {
        let tile = u32::from(self.tile.0) << 16 | u32::from(self.tile.1);
        assert_eq!(tile & LIVES, 0, "a tile of a map");
        let first = tile | if self.lives { LIVES } else { 0 };
        assert_eq!(first & LIVES != 0, self.lives, "the mark kept");
        [first, self.place.0, self.place.1]
    }

    /// The gone target `id` from [`GoneTarget::words`].
    pub(super) fn from_words(id: u32, [first, x, y]: [u32; GONE_WORDS]) -> Self {
        let half = |word: u32| u16::try_from(word & 0xffff).expect("masked");
        let tile = (half((first & !LIVES) >> 16), half(first));
        let gone = Self { id, tile, place: (x, y), lives: first & LIVES != 0 };
        assert_eq!(gone.words(), [first, x, y], "the same words back");
        assert_eq!(gone.id, id, "the target named");
        gone
    }
}

/// A task's target as its readers ask it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Aimed {
    /// Where it stands for a pursuit: its holder's tile when one holds it, [`OFF_MAP`] for one
    /// off the map that nobody holds.
    pub stands: (u16, u16),
    /// Its own tile, [`OFF_MAP`] for one off the map.
    pub tile: (u16, u16),
    pub place: (f32, f32),
    /// Whether it has hit points.
    pub lives: bool,
}

/// What the task of `sub` aims at: a unit, a projectile in flight or lying, or one gone since;
/// none without a target.
pub(super) fn aimed(world: &World<'_>, sub: &SubGroup) -> Option<Aimed> {
    let id = sub.target?;
    if let Some(unit) = world.unit(id) {
        let (tile, place) = own_stand(world, unit);
        let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
        return Some(Aimed {
            stands: if unit.held && !carried { tile } else { standing_tile(world, unit) },
            tile,
            place,
            lives: unit.alive && unit.hit_points > 0,
        });
    }
    let gone = world.projectile_last(id).or(sub.gone.filter(|gone| gone.id == id))?;
    assert_eq!(gone.id, id, "the one asked for");
    let place = (f32::from_bits(gone.place.0), f32::from_bits(gone.place.1));
    Some(Aimed { stands: gone.tile, tile: gone.tile, place, lives: gone.lives })
}

/// The tile (`+0x1c`) and the place (`+0x124`) of `unit` itself, whoever holds it.
fn own_stand(world: &World<'_>, unit: &Unit) -> ((u16, u16), (f32, f32)) {
    if unit.held {
        return (OFF_MAP, (OFF_PLACE, OFF_PLACE));
    }
    let tile = tile_of(world.anchor(unit));
    assert!(tile != OFF_MAP, "a tile of a map");
    assert!(unit.x >= 0.0, "on the map");
    assert!(unit.y >= 0.0, "on the map");
    (tile, (unit.x, unit.y))
}

/// A tile as a pair of `u16`.
fn tile_of((x, y): (u32, u32)) -> (u16, u16) {
    let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
    assert_eq!(u32::from(tile.0), x, "exact on a map");
    assert_eq!(u32::from(tile.1), y, "exact on a map");
    tile
}

impl World<'_> {
    /// The projectile `id`, in flight or its remains, as its deletion would leave it. A shell's
    /// impact takes its hit points and a missile's leaves them (`crate::remains`), so one in
    /// flight has its class's.
    fn projectile_last(&self, id: u32) -> Option<GoneTarget> {
        let (_, hit_points, tile) = self.projectile_listed(id)?;
        let place = self.projectile_place(id)?;
        let struck = self
            .shots()
            .iter()
            .any(|shot| shot.id == id && shot.activation == 0 && shot.missile.is_none());
        let tile = (u16::try_from(tile.0).ok()?, u16::try_from(tile.1).ok()?);
        assert!(tile.0 < 1 << 15, "a tile of a map");
        let place = (place.0.to_bits(), place.1.to_bits());
        Some(GoneTarget { id, tile, place, lives: hit_points > 0 && !struck })
    }

    /// The projectile `id` is being deleted: the tasks aimed at it keep its last.
    pub(crate) fn projectile_target_gone(&mut self, id: u32) {
        if self.aimed_at(id)
            && let Some(gone) = self.projectile_last(id)
        {
            self.keep_gone(gone);
        }
    }

    /// The unit at `index` is being deleted: the tasks aimed at it keep its last.
    pub(crate) fn unit_target_gone(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if !self.aimed_at(unit.id) {
            return;
        }
        assert!(crate::units::names_unit(unit.id), "a unit");
        self.keep_last(&unit, unit.hit_points > 0);
    }

    /// `old` was made anew as another unit and is killed, its hit points zeroed (00616c31): the
    /// tasks aimed at it keep its last, the first time it is told.
    pub(crate) fn rebuilt_target_gone(&mut self, old: &Unit) {
        // Outside a tick the unit keeps its id, so nothing lost it.
        if self.unit(old.id).is_some() || !self.aimed_at(old.id) {
            return;
        }
        let told = |gone: GoneTarget| gone.id == old.id;
        if self.groups.heads_mut().any(|head| head.gone.is_some_and(told)) {
            return;
        }
        assert!(crate::units::names_unit(old.id), "a unit");
        self.keep_last(old, false);
    }

    /// Keeps the last of `unit`, killed: what held it has let go of it, so it stands where it is
    /// itself, off the map inside another.
    fn keep_last(&mut self, unit: &Unit, lives: bool) {
        let (tile, (x, y)) = own_stand(self, unit);
        assert!(tile.0 < 1 << 15, "room for the mark of life");
        assert!(unit.held == (tile == OFF_MAP), "off the map inside another alone");
        self.keep_gone(GoneTarget { id: unit.id, tile, place: (x.to_bits(), y.to_bits()), lives });
    }

    /// Whether any computer player's task aims at `id`: asked at every deletion, so it reads
    /// the heads alone.
    fn aimed_at(&mut self, id: u32) -> bool {
        assert!(crate::units::names_unit(id), "a unit or a projectile");
        self.groups.heads_mut().any(|head| head.target == Some(id))
    }

    fn keep_gone(&mut self, gone: GoneTarget) {
        let mut kept = 0u32;
        for head in self.groups.heads_mut().filter(|head| head.target == Some(gone.id)) {
            head.gone = Some(gone);
            kept += 1;
        }
        assert!(kept > 0, "a task that names it");
        assert!(gone.tile.0 < 1 << 15, "a tile of a map, its top bit the mark of life");
        assert!(
            crate::units::names_unit(gone.id),
            "a unit or a projectile of a player's, or nature's"
        );
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::GoneTarget;
    use crate::computer::groups::{Group, Head, SubGroup};

    /// A unit upgraded or given away while a task aims at it leaves the task its last tile, dead,
    /// and the new unit is not aimed at.
    #[test]
    fn a_target_made_anew_is_kept_where_it_stood() {
        for owner in [2, 3] {
            let mut fixture = crate::world::tests::Fixture::sized(48);
            fixture.players = 4;
            let mut world = fixture.world(9);
            let member = world.spawn(1, 1, 40.5, 40.5, None).unwrap();
            let target = world.spawn(2, 1, 52.5, 48.5, None).unwrap();
            let sub = SubGroup::manned(
                Head { active: true, target: Some(target), location: (20, 60), ..Head::EMPTY },
                &[member],
            );
            let group = Group {
                mission: Some(crate::computer::groups::Mission::Attack),
                enemy: 2,
                ..Group::default()
            };
            let at = (1, 0, 0); // The land sub-group.
            world.groups.make((1, 0), group, &std::vec![(at.2, sub)]);
            let slot = world.index_of(target).unwrap();
            let old = world.units()[crate::map::index(slot)];
            world.added.ticking = true;
            if owner == 2 {
                let complex = world.rebuild_as_new(slot, 2, 1);
                world.queue_replaced(&old, slot, complex);
                world.rebuilt_afresh(slot, &old);
            } else {
                world.set_owner(slot, owner);
            }
            world.added.ticking = false;
            assert!(world.unit(target).is_none(), "another id now");
            let sub = world.groups.sub(at);
            assert_eq!(sub.target, Some(target), "the task's own is not swapped");
            let aimed = super::aimed(&world, &sub).expect("still aimed at");
            assert_eq!((aimed.stands, aimed.tile), ((52, 48), (52, 48)), "its last tile");
            assert!(!aimed.lives, "killed");
        }
    }

    /// A pursuit of a unit inside a building goes to the building; once the unit is upgraded in
    /// there, its old self is let go of off the map, and the pursuit loses the place and sends
    /// nobody (0045ec4e), where it once sent the group to the place it had.
    #[test]
    fn a_target_made_anew_inside_a_building_is_lost() {
        let mut fixture = crate::world::tests::Fixture::sized(48);
        (fixture.players, fixture.classes[4].tile_size) = (3, 3);
        let mut world = fixture.world(9);
        let member = world.spawn(1, 1, 40.5, 40.5, None).unwrap();
        let holder = world.spawn(2, 4, 55.5, 48.5, None).unwrap();
        let target = world.spawn(2, 1, 60.5, 48.5, None).unwrap();
        let slot = world.index_of(target).unwrap();
        world.unit_mut(slot).ferry = crate::transport::Ferry::Carried { transport: holder };
        world.unit_mut(slot).held = true;
        let head = Head { active: true, target: Some(target), location: (20, 60), ..Head::EMPTY };
        let group = Group {
            mission: Some(crate::computer::groups::Mission::Attack),
            enemy: 2,
            ..Group::default()
        };
        let at = (1, 0, 0); // The land sub-group.
        world.groups.make((1, 0), group, &std::vec![(at.2, SubGroup::manned(head, &[member]))]);
        let aimed = super::aimed(&world, &world.groups.sub(at)).expect("aimed at");
        assert_eq!((aimed.stands, aimed.tile), ((54, 47), super::OFF_MAP), "at its holder's");
        let old = world.units()[crate::map::index(slot)];
        world.added.ticking = true;
        let complex = world.rebuild_as_new(slot, 2, 1);
        world.queue_replaced(&old, slot, complex);
        world.rebuilt_afresh(slot, &old);
        world.added.ticking = false;
        assert!(world.unit(target).is_none(), "another id now");
        let mut sub = world.groups.sub(at);
        let aimed = super::aimed(&world, &sub).expect("still aimed at");
        assert_eq!((aimed.stands, aimed.tile), (super::OFF_MAP, super::OFF_MAP), "lost");
        let sent = crate::computer::groups::tests::pursued(&mut world, &mut sub);
        assert_eq!((sent, sub.location), (0, super::OFF_MAP), "nobody goes anywhere");
    }

    /// A gone target's words read back as the same, its life marked over the tile.
    #[test]
    fn a_gone_target_round_trips() {
        for lives in [false, true] {
            let place = (43.25f32.to_bits(), 85.75f32.to_bits());
            let gone = GoneTarget { id: 77, tile: (43, 85), place, lives };
            let words = gone.words();
            assert_eq!(words[0] >> 31 == 1, lives, "the mark");
            assert_eq!(GoneTarget::from_words(77, words), gone, "the same back");
        }
    }
}
