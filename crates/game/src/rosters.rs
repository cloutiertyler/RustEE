//! Which slots of the unit table hold whose units, as sets of bits: a slot is never used again,
//! so late in a long game most of the table's slots are the deleted's, and most of the rest
//! trees, mines and other players' units. A question about one player's units, about every unit
//! not yet deleted, or about the few airplanes queued at an airport walks its set, in slot order
//! as a walk over the whole table goes, and reads no unit outside it.
//!
//! Each set holds at least the slots it is named for, and its walk asks the unit again, so a
//! slot left in a set it has gone from costs a look and changes nothing. A slot missing from one
//! would be passed over: every unit made or restored joins its sets (`World::index_new`), a new
//! owner's set takes a unit handed over (`World::give_to`), and a queue's an airplane that joins
//! it. `World::check_lookups` holds the sets to the units.
//!
//! Derived, never saved or hashed, and rebuilt with the other lookups.

use crate::units::{UNIT_COUNT_MAX, Unit};
use crate::world::{PLAYER_COUNT_MAX, World};

/// Slots a word of a set covers.
const WORD_SLOTS: u32 = u64::BITS;
const WORDS: usize = (UNIT_COUNT_MAX / WORD_SLOTS) as usize;
const _: () = assert!(UNIT_COUNT_MAX % WORD_SLOTS == 0, "whole words");

/// A set of slots, a bit each.
type Slots = [u64; WORDS];

/// What a marked unit is, each with a set of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mark {
    /// An airport, finished or not.
    Airport,
    /// A member of a move's group (`crate::active_groups`).
    Grouped,
    /// A unit asking to leave the active list (`crate::active`).
    Leaving,
    /// A unit inside another.
    Carried,
    /// A wonder, finished or not.
    Wonder,
    /// A Farm, finished or not.
    Farm,
}

/// What a unit's class makes of it, for the marks no field of its own tells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kinds {
    pub(crate) airport: bool,
    pub(crate) wonder: bool,
}

/// How many marks there are.
const MARKS: usize = 6;
const _: () = assert!(Mark::Farm as usize + 1 == MARKS, "a set a mark");

/// Words of a bit for every class.
const CLASS_WORDS: usize = crate::classes::CLASS_COUNT_MAX / 64;
const _: () = assert!(crate::classes::CLASS_COUNT_MAX % 64 == 0, "whole words");

/// What one unit counts on the map's tiles (`World::refresh_blockers`): the low corner and side
/// of its footprint, whether it is a gate part standing there, and whether it blocks, as a tree
/// or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blocker {
    pub(crate) corner: (u16, u16),
    pub(crate) size: u8,
    pub(crate) gate: bool,
    pub(crate) blocks: bool,
    pub(crate) tree: bool,
}

/// What the map's tiles were last counted from, in slot order, once `known`.
#[derive(Debug)]
pub(crate) struct Blockers {
    pub(crate) entries: [Blocker; UNIT_COUNT_MAX as usize],
    pub(crate) count: usize,
    pub(crate) known: bool,
}

/// The sets, held with the path tables (`crate::world_tables`).
#[derive(Debug)]
pub struct Rosters {
    /// The units not deleted.
    kept: Slots,
    /// Each owner's units not deleted.
    owned: [Slots; PLAYER_COUNT_MAX],
    /// The units of each [`Mark`], deleted or not.
    marked: [Slots; MARKS],
    /// Each player's classes with an upgrade queued, by class (`crate::upgrades`).
    upgrading: [[u64; CLASS_WORDS]; PLAYER_COUNT_MAX],
    /// The blockers the map was last counted from.
    pub(crate) blockers: Blockers,
}

/// Puts `slot` in `set`.
fn put(set: &mut Slots, slot: u32) {
    set[crate::map::index(slot / WORD_SLOTS)] |= 1 << (slot % WORD_SLOTS);
}

/// Takes `slot` out of `set`.
fn take(set: &mut Slots, slot: u32) {
    set[crate::map::index(slot / WORD_SLOTS)] &= !(1 << (slot % WORD_SLOTS));
}

/// The first slot of `set` from `from` on.
fn from(set: &Slots, from: u32) -> Option<u32> {
    from_within(set, from, UNIT_COUNT_MAX)
}

/// The first slot of `set` from `from` on, reading no word past those of the first `count`
/// slots.
fn from_within(set: &Slots, from: u32, count: u32) -> Option<u32> {
    let first = crate::map::index(from / WORD_SLOTS);
    let last = crate::map::index(count.min(UNIT_COUNT_MAX).div_ceil(WORD_SLOTS));
    let mut mask = u64::MAX << (from % WORD_SLOTS);
    for (at, word) in (from / WORD_SLOTS..).zip(set[..last].get(first..)?) {
        let left = word & mask;
        if left != 0 {
            return Some(at * WORD_SLOTS + left.trailing_zeros());
        }
        mask = u64::MAX;
    }
    None
}

/// Whether `unit`, of a class of `kinds`, is what `mark` says.
fn is(unit: &Unit, kinds: Kinds, mark: Mark) -> bool {
    match mark {
        Mark::Airport => kinds.airport,
        Mark::Wonder => kinds.wonder,
        Mark::Farm => unit.class == crate::units::FARM,
        Mark::Grouped => unit.group != crate::active_groups::NO_GROUP,
        Mark::Leaving => unit.leaving,
        Mark::Carried => matches!(unit.ferry, crate::transport::Ferry::Carried { .. }),
    }
}

/// Every mark.
const EVERY: [Mark; MARKS] =
    [Mark::Airport, Mark::Grouped, Mark::Leaving, Mark::Carried, Mark::Wonder, Mark::Farm];

impl Rosters {
    /// No unit in any set.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub(crate) const EMPTY: Rosters = Rosters {
        kept: [0; WORDS],
        owned: [[0; WORDS]; PLAYER_COUNT_MAX],
        marked: [[0; WORDS]; MARKS],
        upgrading: [[0; CLASS_WORDS]; PLAYER_COUNT_MAX],
        blockers: Blockers {
            entries: [Blocker { corner: (0, 0), size: 0, gate: false, blocks: false, tree: false };
                UNIT_COUNT_MAX as usize],
            count: 0,
            known: false,
        },
    };

    /// Empties every set, in place.
    pub(crate) fn reset(&mut self) {
        self.kept.fill(0);
        self.owned.iter_mut().for_each(|set| set.fill(0));
        self.marked.iter_mut().for_each(|set| set.fill(0));
        self.upgrading.iter_mut().for_each(|set| set.fill(0));
        (self.blockers.count, self.blockers.known) = (0, false);
        assert!(from(&self.kept, 0).is_none(), "nobody kept");
        assert!(self.marked.iter().all(|set| from(set, 0).is_none()), "nobody marked");
    }

    /// Unit `slot`, `unit`, of a class of `kinds`, joins the sets it belongs in.
    pub(crate) fn join(&mut self, slot: u32, unit: &Unit, kinds: Kinds) {
        assert!(slot < UNIT_COUNT_MAX, "a slot of the table");
        if !unit.deleted {
            put(&mut self.kept, slot);
            put(&mut self.owned[usize::from(unit.owner)], slot);
        }
        for mark in EVERY {
            if is(unit, kinds, mark) {
                put(&mut self.marked[mark as usize], slot);
            }
        }
        assert!(unit.deleted || from(&self.kept, slot) == Some(slot), "among the kept");
    }

    /// Unit `slot`, `owner`'s, was deleted.
    pub(crate) fn leave(&mut self, slot: u32, owner: u8) {
        take(&mut self.kept, slot);
        take(&mut self.owned[usize::from(owner)], slot);
        assert!(from(&self.kept, slot) != Some(slot), "gone");
        assert!(from(&self.owned[usize::from(owner)], slot) != Some(slot), "and its owner's");
    }

    /// Unit `slot` becomes what `mark` says.
    pub(crate) fn mark(&mut self, mark: Mark, slot: u32) {
        assert!(slot < UNIT_COUNT_MAX, "a slot of the table");
        put(&mut self.marked[mark as usize], slot);
        assert_eq!(from(&self.marked[mark as usize], slot), Some(slot), "marked");
    }

    /// Unit `slot` is no longer what `mark` says.
    pub(crate) fn unmark(&mut self, mark: Mark, slot: u32) {
        assert!(slot < UNIT_COUNT_MAX, "a slot of the table");
        take(&mut self.marked[mark as usize], slot);
        assert_ne!(from(&self.marked[mark as usize], slot), Some(slot), "unmarked");
    }

    /// `player`'s class `class` has an upgrade queued.
    pub(crate) fn upgrades(&mut self, player: u8, class: u16) {
        let words = &mut self.upgrading[usize::from(player)];
        words[usize::from(class / 64)] |= 1 << (class % 64);
        assert!(usize::from(class) < crate::classes::CLASS_COUNT_MAX, "a class");
        assert!(words.iter().any(|word| *word != 0), "one at least");
    }

    /// `player`'s class `class` was found with none queued.
    pub(crate) fn upgraded(&mut self, player: u8, class: u16) {
        self.upgrading[usize::from(player)][usize::from(class / 64)] &= !(1 << (class % 64));
        assert!(usize::from(class) < crate::classes::CLASS_COUNT_MAX, "a class");
        assert_ne!(self.upgrading_from(player, class), Some(class), "out of the set");
    }

    /// The first of `player`'s classes from `class` on that may have an upgrade queued.
    pub(crate) fn upgrading_from(&self, player: u8, class: u16) -> Option<u16> {
        let words = &self.upgrading[usize::from(player)];
        let mut mask = u64::MAX << (class % 64);
        for (at, word) in (class / 64..).zip(words.get(usize::from(class / 64)..)?) {
            if word & mask != 0 {
                let bit = u16::try_from((word & mask).trailing_zeros()).expect("a bit");
                return Some(at * 64 + bit);
            }
            mask = u64::MAX;
        }
        None
    }
}

impl World<'_> {
    /// The first unit of `set` in a slot from `at` on that `belongs`.
    fn roster_from(
        &self,
        set: &Slots,
        at: u32,
        belongs: impl Fn(&Unit) -> bool,
    ) -> Option<(u32, &Unit)> {
        let mut next = from_within(set, at, self.unit_count)?;
        for _ in 0..UNIT_COUNT_MAX {
            let unit = self.units().get(crate::map::index(next))?;
            if belongs(unit) {
                return Some((next, unit));
            }
            next = from_within(set, next + 1, self.unit_count)?;
        }
        unreachable!("a set holds no more slots than the table")
    }

    /// The units not deleted, with their slots, in slot order.
    pub(crate) fn kept_units(&self) -> impl Iterator<Item = (u32, &Unit)> {
        let mut at = 0;
        core::iter::from_fn(move || {
            let found = self.roster_from(&self.rosters.kept, at, |unit| !unit.deleted)?;
            at = found.0 + 1;
            Some(found)
        })
    }

    /// The living units, in slot order, as a walk over [`World::units`] that keeps the living
    /// gives them, without a look at the deleted, whose slots are never used again.
    pub fn living(&self) -> impl Iterator<Item = &Unit> {
        self.kept_units().map(|(_, unit)| unit).filter(|unit| unit.alive)
    }

    /// `player`'s units not deleted, with their slots, in slot order.
    pub(crate) fn owned_units(&self, player: u8) -> impl Iterator<Item = (u32, &Unit)> {
        let mut at = 0;
        core::iter::from_fn(move || {
            let found = self.owned_from(player, at)?;
            at = found + 1;
            Some((found, &self.units[crate::map::index(found)]))
        })
    }

    /// `player`'s living units, in slot order. The living are never deleted.
    pub(crate) fn owned_living(&self, player: u8) -> impl Iterator<Item = &Unit> {
        self.owned_units(player).map(|(_, unit)| unit).filter(|unit| unit.alive)
    }

    /// The slot of `player`'s first unit not deleted from slot `at` on, for a walk that changes
    /// the units as it goes.
    pub(crate) fn owned_from(&self, player: u8, at: u32) -> Option<u32> {
        let set = &self.rosters.owned[usize::from(player)];
        let belongs = |unit: &Unit| !unit.deleted && unit.owner == player;
        self.roster_from(set, at, belongs).map(|(slot, _)| slot)
    }

    /// The slot of the first unit that is what `mark` says from slot `at` on, for a walk that
    /// changes them as it goes.
    pub(crate) fn marked_from(&self, mark: Mark, at: u32) -> Option<u32> {
        let set = &self.rosters.marked[mark as usize];
        // A class's marks are as they were put: no unit is asked what its class is again.
        let kinds = Kinds { airport: true, wonder: true };
        let belongs = |unit: &Unit| is(unit, kinds, mark);
        self.roster_from(set, at, belongs).map(|(slot, _)| slot)
    }

    /// The units that are what `mark` says, the dead and the deleted too, with their slots, in
    /// slot order.
    pub(crate) fn marked(&self, mark: Mark) -> impl Iterator<Item = (u32, &Unit)> {
        let mut at = 0;
        core::iter::from_fn(move || {
            let found = self.marked_from(mark, at)?;
            at = found + 1;
            Some((found, &self.units[crate::map::index(found)]))
        })
    }

    /// The airports, with their slots, in slot order: the dead and the deleted too.
    pub(crate) fn airports(&self) -> impl Iterator<Item = (u32, &Unit)> {
        self.marked(Mark::Airport)
    }

    /// The slot of the first unit not deleted from slot `at` on, for a walk that changes them.
    pub(crate) fn kept_from(&self, at: u32) -> Option<u32> {
        self.roster_from(&self.rosters.kept, at, |unit| !unit.deleted).map(|(slot, _)| slot)
    }

    /// Unit `index`, new, handed over or just written another class, joins the sets it belongs in.
    pub(crate) fn rostered(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let kinds = Kinds { airport: self.class_of(&unit).airport, wonder: self.is_wonder(&unit) };
        assert!(index < self.unit_count, "a unit of the table");
        self.rosters.join(index, &unit, kinds);
        assert!(unit.deleted || self.owned_from(unit.owner, index) == Some(index), "its owner's");
    }

    /// Asserts that every unit is in the sets it belongs in.
    pub(crate) fn check_rosters(&self) {
        let holds = |set: &Slots, slot: u32| from(set, slot) == Some(slot);
        for (slot, unit) in (0u32..).zip(self.units()) {
            let owned = &self.rosters.owned[usize::from(unit.owner)];
            let kept = holds(&self.rosters.kept, slot) && holds(owned, slot);
            assert!(unit.deleted || kept, "every unit is in its owner's set");
            // Whether it is a wonder is a search of the techs, asked as the sets are made and as
            // a class is written (`World::rostered`), not of every unit here.
            let kinds = Kinds { airport: self.class_of(unit).airport, wonder: false };
            let marked = EVERY.iter().all(|mark| {
                !is(unit, kinds, *mark) || holds(&self.rosters.marked[*mark as usize], slot)
            });
            assert!(marked, "every unit is in the sets of its marks");
        }
    }

    /// Finds the classes with an upgrade queued again, as the other lookups are rebuilt.
    pub(crate) fn rebuild_upgrading(&mut self) {
        let classes = self.rules.classes.len();
        let copies = self.stats.chunks(classes.max(1)).take(PLAYER_COUNT_MAX);
        for (player, copies) in (0u8..).zip(copies) {
            for (class, _) in (0u16..).zip(copies).filter(|(_, kind)| kind.upgrade_queued > 0) {
                self.rosters.upgrades(player, class);
            }
        }
        assert!(classes <= crate::classes::CLASS_COUNT_MAX, "bounded classes");
        assert!(self.stats.len() >= classes, "a copy a player");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Slots, WORDS, from, put, take};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A set gives its slots back in order from any slot on, across words and to the last one.
    #[test]
    fn a_set_is_walked_in_slot_order() {
        #[allow(clippy::large_stack_arrays, reason = "a test's")]
        let mut set: Slots = [0; WORDS];
        let last = crate::units::UNIT_COUNT_MAX - 1;
        for slot in [300, 5, 64, 63, last] {
            put(&mut set, slot);
        }
        let walk = |set: &Slots| {
            let mut slots = Vec::new();
            let mut next = from(set, 0);
            while let Some(slot) = next {
                slots.push(slot);
                next = from(set, slot + 1);
            }
            slots
        };
        assert_eq!(walk(&set), [5, 63, 64, 300, last]);
        assert_eq!(from(&set, 65), Some(300));
        take(&mut set, 64);
        assert_eq!(walk(&set), [5, 63, 300, last]);
    }

    /// The walks list what a filter over the whole table lists, in its order, as units are
    /// made, handed over and killed, and after the lookups are rebuilt.
    #[test]
    fn the_walks_match_the_whole_table() {
        let mut rng = crate::seeded::Seeded::new(77);
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(3);
        for round in 0..200u32 {
            let at = (20.5 + rng.below(20) as f32, 20.5 + rng.below(20) as f32);
            let owner = 1 + u8::try_from(rng.below(3)).unwrap();
            // The fixture's table holds 64, and one more would stop the game.
            if world.units().len() < 64 {
                world.spawn(owner, 1, at.0, at.1, None).unwrap();
            }
            let slot = rng.below(u32::try_from(world.units().len()).unwrap());
            if world.units()[slot as usize].alive {
                match rng.below(4) {
                    0 => world.set_owner(slot, owner),
                    1 => world.remove(slot),
                    _ => {}
                }
            }
            if round % 10 == 0 {
                world.step();
            }
            if round == 150 {
                world.rebuild_lookups();
            }
            let slots = |keep: &dyn Fn(&crate::units::Unit) -> bool| -> Vec<u32> {
                (0u32..).zip(world.units()).filter(|(_, u)| keep(u)).map(|(at, _)| at).collect()
            };
            let kept: Vec<u32> = world.kept_units().map(|(at, _)| at).collect();
            assert_eq!(kept, slots(&|u| !u.deleted), "round {round}");
            let living: Vec<u32> = world.living().map(|u| u.id).collect();
            let alive = world.units().iter().filter(|u| u.alive).map(|u| u.id);
            assert_eq!(living, alive.collect::<Vec<u32>>(), "round {round}");
            for player in 0..4 {
                let owned: Vec<u32> = world.owned_units(player).map(|(at, _)| at).collect();
                assert_eq!(owned, slots(&|u| !u.deleted && u.owner == player), "round {round}");
            }
            world.check_rosters();
        }
        assert!(world.units().iter().any(|u| u.deleted), "some were deleted");
    }

    /// The map left alone while no blocker changes holds what a fresh count gives: units that
    /// block are made, killed and lifted off the map, and every tick's counts are compared.
    #[test]
    fn the_kept_blockers_are_a_fresh_count() {
        let mut rng = crate::seeded::Seeded::new(91);
        let mut fixture = Fixture::sized(32);
        fixture.players = 4;
        fixture.classes[1].blocks = true;
        let mut world = fixture.world(5);
        let counts = |world: &crate::world::World<'_>| -> Vec<(u8, u8, u8)> {
            world.map().tiles().iter().map(|t| (t.blockers, t.trees, t.gates)).collect()
        };
        let (mut changed, mut still) = (0, 0);
        let mut last = counts(&world);
        for _ in 0..200u32 {
            let at = (20.5 + rng.below(20) as f32, 20.5 + rng.below(20) as f32);
            match rng.below(6) {
                0 => drop(world.spawn(1, 1, at.0, at.1, None)),
                1 if !world.units().is_empty() => {
                    let slot = rng.below(u32::try_from(world.units().len()).unwrap());
                    if world.units()[slot as usize].alive {
                        world.remove(slot);
                    }
                }
                _ => {}
            }
            world.refresh_blockers();
            let kept = counts(&world);
            world.count_blockers();
            assert_eq!(kept, counts(&world), "as counted afresh");
            if kept == last {
                still += 1
            } else {
                changed += 1
            }
            last = kept;
            world.step();
        }
        assert!(changed > 10 && still > 10, "both ways: {changed} changed, {still} still");
    }
}
