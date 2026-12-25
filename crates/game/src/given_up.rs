//! The rest of the units' unreachable targets **[port]**: the marks older than the
//! [`ENTRIES_MAX`](crate::behavior::unreachable::ENTRIES_MAX) newest, which a unit holds itself.
//!
//! The original's deque of marks (`EEComplexUnit` `+0xa0`, `crate::behavior::unreachable`) has
//! no bound, and loses an entry only when it is looked up expired or moved, so a soldier that
//! fought for an hour carries one for nearly every enemy it ever gave up: in the games players
//! saved, up to hundreds for one unit. An old one still counts: its target, marked again, keeps
//! its place and its first tiles. So none may be dropped while its target stands.
//!
//! Most units hold a few, which stay in the unit, where the target scans read them. The older
//! ones wait here, one pool for every unit: each unit slot has a chain, newest first, the
//! unit's own marks before it. A slot has a chain only while its unit's own marks are full
//! (`behavior::unreachable` keeps that so), and the chain is the unit's whose id it carries, so
//! a unit rebuilt under a new id starts without one.
//!
//! When every place is taken, the marks of units and targets that have left the table go: an id
//! is never used again, so no lookup misses them. A dead one still in it, or one replaced this
//! tick (`World::unit_or_replaced`), may still be asked about and keeps its marks. If none does the game stops, with the counts:
//! to go on without a mark would part it from the original's. Until 2026-12-25 there were 65,536
//! places and a mark past them was let go in silence. A saved game of four computer players had
//! 86,016 marks at once, so a soldier attacked what NeoEE's had given up, and the two parted
//! 4,485 ticks after the load.

use crate::behavior::unreachable::Entry;
use crate::units::{UNIT_COUNT_MAX, Unit};
use crate::world::World;

/// The marks a game keeps here at once: the room its caller lends (`crate::units::Storage`).
pub const PLACES: usize = 1 << 20;
/// No place: the end of a chain.
const NONE: u32 = u32::MAX;

const _: () = assert!(PLACES < NONE as usize, "a place is never NONE");

/// A mark, and the next older one of its unit; a free place's `next` is the next free one.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    entry: Entry,
    next: u32,
}

impl Default for Place {
    fn default() -> Place {
        Place { entry: Entry::EMPTY, next: NONE }
    }
}

/// A slot's chain: the id of the unit it belongs to and its newest mark.
#[derive(Clone, Copy, Debug)]
struct Chain {
    owner: u32,
    first: u32,
}

const NO_CHAIN: Chain = Chain { owner: 0, first: NONE };

/// Every slot's chain, none of a mark, as a new world starts them.
#[derive(Debug)]
pub(crate) struct Spill {
    chains: [Chain; UNIT_COUNT_MAX as usize],
}

impl Spill {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Spill = Spill { chains: [NO_CHAIN; UNIT_COUNT_MAX as usize] };

    /// No chains, in place.
    pub(crate) fn reset(&mut self) {
        self.chains.fill(NO_CHAIN);
        assert!(self.chains[0].first == NONE, "no chain");
        assert!(self.chains.len() == UNIT_COUNT_MAX as usize, "a chain a slot");
    }
}

/// Every unit's older marks (see the module).
#[derive(Debug)]
pub(crate) struct Marks<'a> {
    /// The room the caller lends: what no chain leads to holds nothing anybody reads.
    places: &'a mut [Place],
    chains: &'a mut [Chain; UNIT_COUNT_MAX as usize],
    /// The places from here on were never used.
    fresh: u32,
    /// The first place given back.
    free: u32,
    /// The marks kept.
    held: u32,
}

impl<'a> Marks<'a> {
    /// No marks, in the `room` the caller lends, whatever it holds, for the empty `chains`.
    pub(crate) fn over(room: &'a mut [Place], chains: &'a mut Spill) -> Marks<'a> {
        assert!(!room.is_empty() && room.len() <= PLACES, "room for a game's marks");
        assert!(chains.chains[0].first == NONE, "no chain yet");
        Marks { places: room, chains: &mut chains.chains, fresh: 0, free: NONE, held: 0 }
    }

    /// The marks there is room for.
    pub(crate) fn room(&self) -> usize {
        assert!(!self.places.is_empty(), "some");
        assert!(crate::map::index(self.fresh) <= self.places.len(), "used places are among them");
        self.places.len()
    }

    /// Whether every place holds a mark.
    fn full(&self) -> bool {
        assert!(self.held <= self.fresh, "only used places hold one");
        let held = crate::map::index(self.held);
        assert!(held <= self.places.len(), "a place a mark");
        held == self.places.len()
    }

    /// Forgets every mark; nothing to do for a pool never used.
    pub(crate) fn reset(&mut self) {
        if self.fresh > 0 {
            self.chains.fill(NO_CHAIN);
        }
        (self.fresh, self.free, self.held) = (0, NONE, 0);
        assert!(self.chains[0].first == NONE, "no chain");
        assert!(!self.full(), "every place");
    }

    /// The first place of slot `slot`'s chain, if it is unit `owner`'s.
    fn first(&self, slot: u32, owner: u32) -> u32 {
        let chain = self.chains[crate::map::index(slot)];
        assert!(chain.first == NONE || chain.first < self.fresh, "a used place");
        if chain.owner == owner { chain.first } else { NONE }
    }

    /// Unit `owner`'s marks here, newest first.
    pub(crate) fn chain(&self, slot: u32, owner: u32) -> impl Iterator<Item = Entry> + '_ {
        let mut at = self.first(slot, owner);
        (0..self.held).map_while(move |_| {
            let place = self.places.get(crate::map::index(at))?;
            at = place.next;
            Some(place.entry)
        })
    }

    /// The place before target `id`'s in the chain from `first` (none for the first) and its
    /// own, if it is there.
    fn seek(&self, first: u32, id: u32) -> Option<(u32, u32)> {
        let (mut before, mut at) = (NONE, first);
        for _ in 0..self.held {
            if at == NONE {
                return None;
            }
            let place = &self.places[crate::map::index(at)];
            if place.entry.id == id {
                return Some((before, at));
            }
            (before, at) = (at, place.next);
        }
        assert!(at == NONE, "a chain ends");
        None
    }

    /// Target `id`'s mark among unit `owner`'s here.
    pub(crate) fn find(&mut self, slot: u32, owner: u32, id: u32) -> Option<&mut Entry> {
        let (_, at) = self.seek(self.first(slot, owner), id)?;
        let entry = &mut self.places[crate::map::index(at)].entry;
        assert_eq!(entry.id, id, "the target's");
        Some(entry)
    }

    /// Gives the places from `at` to their chain's end back.
    fn give_back(&mut self, at: u32) {
        let mut at = at;
        for _ in 0..self.held {
            if at == NONE {
                break;
            }
            let place = &mut self.places[crate::map::index(at)];
            let next = core::mem::replace(&mut place.next, self.free);
            (self.free, at) = (at, next);
            self.held -= 1;
        }
        assert!(at == NONE, "a chain ends");
        assert!(self.held <= self.fresh, "only used places hold one");
    }

    /// Sets the link out of place `before`, or slot `slot`'s first when it is none.
    fn link(&mut self, slot: u32, before: u32, to: u32) {
        assert!(before != to || to == NONE, "no loop");
        assert!(to == NONE || to < self.fresh, "a used place");
        match self.places.get_mut(crate::map::index(before)) {
            Some(place) => place.next = to,
            None => self.chains[crate::map::index(slot)].first = to,
        }
    }

    /// Drops unit `owner`'s mark of target `id`, and with `older` every mark after it.
    pub(crate) fn erase(&mut self, slot: u32, owner: u32, id: u32, older: bool) {
        let (before, at) = self.seek(self.first(slot, owner), id).expect("a mark to erase");
        let next = self.places[crate::map::index(at)].next;
        if older {
            self.link(slot, before, NONE);
        } else {
            self.link(slot, before, next);
            self.places[crate::map::index(at)].next = NONE;
        }
        self.give_back(at);
        assert!(self.seek(self.first(slot, owner), id).is_none(), "a target is marked once");
    }

    /// Drops whatever chain slot `slot` has.
    pub(crate) fn clear(&mut self, slot: u32) {
        let chain = core::mem::replace(&mut self.chains[crate::map::index(slot)], NO_CHAIN);
        if chain.first != NONE {
            self.give_back(chain.first);
        }
        assert!(self.chains[crate::map::index(slot)].first == NONE, "none left");
        assert!(self.held <= self.fresh, "only used places hold one");
    }

    /// Slot `slot`'s chain goes on as unit `to`'s if it was unit `from`'s (a rebuilt unit's new
    /// id, `World::rebuild_as_new`).
    pub(crate) fn follow(&mut self, slot: u32, (from, to): (u32, u32)) {
        assert!(from != to, "a new id");
        let chain = &mut self.chains[crate::map::index(slot)];
        if chain.owner == from && chain.first != NONE {
            chain.owner = to;
        }
        assert!(self.first(slot, from) == NONE, "the old id's no more");
    }

    /// Puts `entry` before unit `owner`'s marks here; false when every place is taken.
    pub(crate) fn push_front(&mut self, slot: u32, owner: u32, entry: Entry) -> bool {
        if self.chains[crate::map::index(slot)].owner != owner {
            self.clear(slot);
        }
        let at = if self.free != NONE {
            let at = self.free;
            self.free = self.places[crate::map::index(at)].next;
            at
        } else if crate::map::index(self.fresh) < self.places.len() {
            self.fresh += 1;
            self.fresh - 1
        } else {
            assert!(self.full(), "every place holds one");
            return false;
        };
        let first = self.chains[crate::map::index(slot)].first;
        self.places[crate::map::index(at)] = Place { entry, next: first };
        self.chains[crate::map::index(slot)] = Chain { owner, first: at };
        self.held += 1;
        assert!(at != first, "no loop");
        true
    }

    /// Takes unit `owner`'s newest mark here out.
    pub(crate) fn pop_front(&mut self, slot: u32, owner: u32) -> Option<Entry> {
        let at = self.first(slot, owner);
        let entry = self.places.get(crate::map::index(at))?.entry;
        self.erase(slot, owner, entry.id, false);
        assert!(self.first(slot, owner) != at, "taken out");
        Some(entry)
    }
}

impl World<'_> {
    /// The marks of unit `index` past its own, newest first.
    pub(crate) fn older_marks(&self, index: u32) -> impl Iterator<Item = Entry> + '_ {
        let unit = &self.units[crate::map::index(index)];
        let full = unit.unreachable.full();
        assert!(index < self.unit_count, "a unit of the table");
        self.given_up.chain(index, unit.id).filter(move |_| full)
    }

    /// Puts `entry`, the oldest of unit `index`'s own, before the older ones here. With no
    /// place left, even of what has left the world, the game stops.
    pub(crate) fn keep_older_mark(&mut self, index: u32, entry: Entry) {
        let id = self.units[crate::map::index(index)].id;
        assert!(entry.id != id, "nobody gives itself up");
        if self.given_up.full() {
            self.sweep_marks();
        }
        let kept = self.given_up.push_front(index, id, entry);
        let (held, units) = (self.given_up.held, self.unit_count);
        assert!(kept, "room for a unit's mark beside {held}, with {units} units");
    }

    /// Puts a save's `entry` before unit `index`'s marks here; false for one it cannot have: its
    /// own marks leave room, or it has the target's already.
    pub(crate) fn load_older_mark(&mut self, index: u32, entry: Entry) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let (id, set) = (unit.id, &unit.unreachable);
        let known = entry.id == id || set.find(entry.id).is_some();
        let full = set.full();
        assert!(index < self.unit_count, "a unit of the table");
        if known || !full || self.given_up.find(index, id, entry.id).is_some() {
            return false;
        }
        self.given_up.push_front(index, id, entry)
    }

    /// Drops the marks here of every unit and every target that has left the table.
    fn sweep_marks(&mut self) {
        let before = self.given_up.held;
        for slot in 0..UNIT_COUNT_MAX {
            let Chain { owner, first } = self.given_up.chains[crate::map::index(slot)];
            if first == NONE {
                continue;
            }
            let held = |u: &Unit| u.id == owner && !u.deleted;
            if slot >= self.unit_count || !held(&self.units[crate::map::index(slot)]) {
                self.given_up.clear(slot);
                continue;
            }
            let (mut last, mut at) = (NONE, first);
            for _ in 0..before {
                if at == NONE {
                    break;
                }
                let Place { entry, next } = self.given_up.places[crate::map::index(at)];
                if self.unit_or_replaced(entry.id).is_some_and(|target| !target.deleted) {
                    last = at;
                } else {
                    self.given_up.link(slot, last, next);
                    self.given_up.places[crate::map::index(at)].next = NONE;
                    self.given_up.give_back(at);
                }
                at = next;
            }
            assert!(at == NONE, "a chain ends");
        }
        assert!(self.given_up.held <= before, "only drops");
    }

    /// Every unit with marks here, by slot, with how many: what a save keeps.
    pub(crate) fn units_with_older_marks(&self) -> impl Iterator<Item = (u32, usize)> + '_ {
        assert!(self.unit_count <= UNIT_COUNT_MAX, "a bounded table");
        let slots = if self.given_up.held == 0 { 0 } else { self.unit_count };
        (0..slots).map(|at| (at, self.older_marks(at).count())).filter(|(_, count)| *count > 0)
    }

    /// Continues `digest` over the marks here, in slot order; a world with none leaves it.
    pub(crate) fn hash_older_marks(&self, digest: u64) -> u64 {
        assert!(crate::map::index(self.given_up.held) <= self.given_up.room(), "a bounded pool");
        let fold = |hash: u64, word: u32| {
            word.to_le_bytes().iter().fold(hash, |hash, byte| {
                (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
            })
        };
        self.units_with_older_marks().fold(digest, |digest, (slot, count)| {
            assert!(count > 0, "only units with some");
            self.older_marks(slot).fold(fold(digest, slot), |digest, entry| {
                let pair = |(x, y): (u16, u16)| u32::from(x) << 16 | u32::from(y);
                [pair(entry.own), pair(entry.tile), entry.id, entry.until]
                    .into_iter()
                    .fold(digest, fold)
            })
        })
    }

    /// What decides later play (`crate::world::fields`): each unit's marks here, in order.
    pub(crate) fn older_marks_decide(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        // The digest of every mark in its order, and how many units and marks it covers.
        let (units, marks) = self
            .units_with_older_marks()
            .fold((0u32, 0usize), |(units, marks), (_, count)| (units + 1, marks + count));
        assert!(marks >= crate::map::index(units), "one at least each");
        assert!(marks <= self.given_up.room(), "in the pool");
        (units, marks, self.hash_older_marks(0xcbf2_9ce4_8422_2325))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec::Vec;

    fn entry(id: u32) -> Entry {
        Entry { own: (1, 2), tile: (3, 4), id, until: 40_000 }
    }

    fn ids(spill: &Marks<'_>, slot: u32, owner: u32) -> Vec<u32> {
        spill.chain(slot, owner).map(|e| e.id).collect()
    }

    /// Two units' chains keep apart and in order, one mark or a mark and all the older ones go,
    /// places given back are used again, and a chain is only its owner's.
    #[test]
    fn chains_keep_their_order_and_owner() {
        let (mut places, mut chains) = ([Place::default(); 16], Box::new(Spill::EMPTY));
        let mut spill = Marks::over(&mut places, &mut chains);
        for id in 1..=5 {
            assert!(spill.push_front(7, 70, entry(id)));
            assert!(spill.push_front(8, 80, entry(id + 10)));
        }
        assert_eq!(ids(&spill, 7, 70), [5, 4, 3, 2, 1]);
        spill.erase(7, 70, 4, false);
        assert_eq!(ids(&spill, 7, 70), [5, 3, 2, 1], "one out of the middle");
        spill.erase(7, 70, 2, true);
        assert_eq!(ids(&spill, 7, 70), [5, 3], "it and the older");
        assert_eq!(spill.pop_front(7, 70), Some(entry(5)));
        assert_eq!(ids(&spill, 8, 80), [15, 14, 13, 12, 11], "the other's untouched");
        assert_eq!((spill.held, spill.fresh), (6, 10));
        assert!(spill.push_front(7, 70, entry(6)));
        assert_eq!(spill.fresh, 10, "a place given back is used first");
        assert!(ids(&spill, 7, 71).is_empty(), "another unit in the slot has none");
        assert!(spill.push_front(7, 71, entry(9)));
        assert_eq!(ids(&spill, 7, 71), [9], "the old unit's went");
        spill.reset();
        assert!(ids(&spill, 8, 80).is_empty() && spill.held == 0);
    }

    /// Two units give up 40 targets each with room for 80 marks past their own, so none is let
    /// go, not even the first ones of a unit that had none here when the other's filled most of
    /// it: a unit still attacks nothing it gave up.
    #[test]
    fn a_unit_keeps_every_mark_while_there_is_room() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.marks.truncate(80);
        let mut world = fixture.world(1);
        for x in [3.5, 6.5] {
            world.spawn(1, 1, x, 3.5, None).unwrap();
        }
        for (unit, first) in [(0, 1000), (1, 2000)] {
            (0..48).for_each(|n| world.mark_for_test(unit, first + n));
        }
        assert!(world.given_up.full(), "every place taken");
        for (unit, first) in [(0u32, 1000u32), (1, 2000)] {
            let kept: Vec<u32> = world.older_marks(unit).map(|e| e.id).collect();
            assert_eq!(kept, (first..first + 40).rev().collect::<Vec<_>>(), "newest first");
        }
    }

    /// With every place taken, the marks of targets that have left the table make room; with
    /// nothing but targets still in it, dead ones too, the game stops, where it once let the mark
    /// go in silence.
    #[test]
    fn a_full_pool_drops_the_gone_and_then_stops() {
        let marked = |standing: bool, alive: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.marks.truncate(2);
            let mut world = fixture.world(1);
            for n in 0u8..12 {
                world.spawn(1, 1, f32::from(n) * 2.0 + 20.5, 32.5, None).unwrap();
            }
            for n in 1..12u32 {
                let there = world.units()[crate::map::index(n)].id;
                world.unit_mut(n).alive = alive;
                let id = if standing { there } else { 1000 + n };
                world.mark_for_test(0, id);
            }
            world.older_marks(0).count()
        };
        assert_eq!(marked(false, true), 1, "the two gone went, and the last one came");
        for alive in [true, false] {
            let stopped = std::panic::catch_unwind(|| marked(true, alive)).expect_err("no room");
            let words = stopped.downcast_ref::<std::string::String>().expect("a message");
            assert!(words.contains("room for a unit's mark beside 2"), "{words}");
        }
    }
}
