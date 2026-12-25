//! The targets a unit has given up on (`EEComplexUnit` `+0xa0`, a deque of 24-byte entries;
//! `notes/actions.md` 5.5): when a unit finds it cannot reach a target, it records the target
//! with where both stood and an expiry 30 seconds on (`MarkTargetUnreachable_005e8651`). While
//! the entry lasts and neither has moved off its tile, the target scans, the retaliation call
//! and the reachability condition pass the target over (`IsTargetMarkedUnreachable_005ec9bb`).
//!
//! A new entry goes in front (`FUN_005f1a58`, a `push_front`), so an expired one, erased to the
//! deque's end, takes the older marks with it and leaves the newer.
//!
//! The original's deque grows without bound and loses an entry only when it is looked up
//! expired or moved. The port keeps the newest [`ENTRIES_MAX`] in the unit and the older ones in
//! the world's pool (`crate::given_up`), one sequence between them: the unit's own are always
//! full while any wait in the pool.

use crate::units::Unit;
use crate::world::World;

/// The entries a unit keeps itself.
pub const ENTRIES_MAX: usize = 8;
/// How long a mark lasts (`clock + 30000`).
pub const MARK_MS: u32 = 30_000;
const _: () = assert!(ENTRIES_MAX >= 1 && ENTRIES_MAX <= u8::MAX as usize);
const _: () = assert!(MARK_MS % crate::time::TICK_MILLISECONDS == 0, "whole ticks");

/// One entry: the unit's tile and the target's when marked, the target's id, and the game
/// millisecond the mark lasts until (the six words of the original's entry, in its order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub own: (u16, u16),
    pub tile: (u16, u16),
    pub id: u32,
    pub until: u32,
}

impl Entry {
    pub(crate) const EMPTY: Entry = Entry { own: (0, 0), tile: (0, 0), id: 0, until: 0 };
}

/// What a lookup found: no entry, one that went (with every older one, or alone), or one held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Nothing,
    Expired,
    Moved,
    Held,
}

impl Entry {
    /// What a lookup at `now` makes of the entry (`IsTargetMarkedUnreachable_005ec9bb`): with
    /// `still` both units must stand where they stood.
    fn judge(&self, own: (u16, u16), tile: (u16, u16), now: u32, still: bool) -> Found {
        assert!(self.until >= MARK_MS, "every mark has an expiry");
        if now >= self.until {
            return Found::Expired;
        }
        let stayed = self.own == own && self.tile == tile;
        if still && !stayed { Found::Moved } else { Found::Held }
    }
}

/// A unit's newest unreachable targets, newest first, as the deque keeps them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Set {
    pub(crate) entries: [Entry; ENTRIES_MAX],
    pub(crate) count: u8,
}

impl Set {
    /// Whether older entries may wait in the pool.
    pub(crate) fn full(&self) -> bool {
        usize::from(self.count) == ENTRIES_MAX
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        assert!(usize::from(self.count) <= ENTRIES_MAX, "a set that fits");
        let entries = &self.entries[..usize::from(self.count)];
        assert!(entries.iter().all(|e| e.until >= MARK_MS), "every mark has an expiry");
        entries
    }

    /// The set from saved entries; `None` for more than fit.
    pub(crate) fn from_entries(entries: &[Entry]) -> Option<Set> {
        if entries.len() > ENTRIES_MAX {
            return None;
        }
        let mut set = Set::default();
        set.entries[..entries.len()].copy_from_slice(entries);
        set.count = u8::try_from(entries.len()).expect("fits ENTRIES_MAX");
        assert_eq!(set.entries(), entries, "kept in order");
        Some(set)
    }

    pub(crate) fn find(&self, id: u32) -> Option<usize> {
        let found = self.entries().iter().position(|e| e.id == id);
        assert!(found.is_none_or(|at| at < usize::from(self.count)), "inside the set");
        found
    }

    /// Erases entries `first..last` and closes the gap (`FUN_005f1ae9`).
    fn erase(&mut self, first: usize, last: usize) {
        let count = usize::from(self.count);
        assert!(first < last && last <= count, "a range of entries");
        self.entries.copy_within(last..count, first);
        let left = count - (last - first);
        self.entries[left..count].fill(Entry::default());
        self.count = u8::try_from(left).expect("fewer than before");
        assert!(usize::from(self.count) < count, "something erased");
    }

    /// Puts `entry` in front (`FUN_005f1a58`), which hands back the oldest of a full set.
    fn push_front(&mut self, entry: Entry) -> Option<Entry> {
        assert!(self.find(entry.id).is_none(), "a target is marked once");
        let oldest = self.full().then(|| self.entries[ENTRIES_MAX - 1]);
        if oldest.is_some() {
            self.erase(ENTRIES_MAX - 1, ENTRIES_MAX);
        }
        self.entries.copy_within(..usize::from(self.count), 1);
        self.entries[0] = entry;
        self.count += 1;
        assert!(self.find(entry.id) == Some(0), "found where it went");
        oldest
    }

    /// Puts `entry` behind the others, which leave room.
    fn push_back(&mut self, entry: Entry) {
        assert!(!self.full(), "room");
        self.entries[usize::from(self.count)] = entry;
        self.count += 1;
        assert!(self.find(entry.id) == Some(usize::from(self.count) - 1), "the last");
    }
}

impl World<'_> {
    /// Unit `index` marks target `id`, nobody in the world need have it.
    #[cfg(test)]
    pub(crate) fn mark_for_test(&mut self, index: u32, id: u32) {
        self.mark_at(index, Entry { own: (1, 1), tile: (5, 5), id, until: MARK_MS });
    }

    /// The game clock in milliseconds (`DAT_00919774 + 0xd0`).
    fn clock_ms(&self) -> u32 {
        let now = self.now_milliseconds();
        assert!(now >= self.tick() || self.time_step().milliseconds < 1.0, "a step's worth");
        now
    }

    /// Unit `index` gives `target` up for 30 seconds (`MarkTargetUnreachable_005e8651`).
    pub(crate) fn mark_unreachable(&mut self, index: u32, target: u32) {
        let aimed = self.units()[crate::map::index(target)];
        assert_ne!(index, target, "a unit never gives itself up");
        self.mark_body_unreachable(index, &aimed);
        assert!(self.units()[crate::map::index(index)].unreachable.count >= 1, "marked");
    }

    /// [`World::mark_unreachable`] of `aimed` as it stands or lies, in the table or replaced
    /// this tick ([`World::unit_or_replaced`]).
    pub(crate) fn mark_body_unreachable(&mut self, index: u32, aimed: &Unit) {
        let now = self.clock_ms();
        let unit = self.units()[crate::map::index(index)];
        assert_ne!(unit.id, aimed.id, "a unit never targets itself");
        let (own, tile) = (tile_of(self, &unit), tile_of(self, aimed));
        let until = now.saturating_add(MARK_MS);
        self.mark_at(index, Entry { own, tile, id: aimed.id, until });
        assert!(self.units()[crate::map::index(index)].unreachable.count >= 1, "one at least");
    }

    /// `MarkTargetUnreachable_005e8651` for an entry made ready: a target not yet marked is
    /// added in front with both tiles; one already in has only its expiry renewed, its place
    /// and its tiles left as they were.
    fn mark_at(&mut self, index: u32, entry: Entry) {
        let unit = self.units[crate::map::index(index)];
        assert!(entry.until >= MARK_MS, "every mark has an expiry");
        if let Some(at) = unit.unreachable.find(entry.id) {
            self.unit_mut(index).unreachable.entries[at].until = entry.until;
            return;
        }
        if unit.unreachable.full() {
            if let Some(older) = self.given_up.find(index, unit.id, entry.id) {
                older.until = entry.until;
                return;
            }
        } else {
            // No older ones wait behind a set with room: what the pool may still hold for the
            // slot is a set's since emptied.
            self.given_up.clear(index);
        }
        if let Some(oldest) = self.unit_mut(index).unreachable.push_front(entry) {
            self.keep_older_mark(index, oldest);
        }
        assert!(self.units[crate::map::index(index)].unreachable.find(entry.id) == Some(0));
    }

    /// Whether unit `index` has given `target` up (`IsTargetMarkedUnreachable_005ec9bb`),
    /// with `still` the test that neither has left its tile since; the lookup may erase.
    pub(crate) fn marked_unreachable(&mut self, index: u32, target: u32, still: bool) -> bool {
        assert!(index < self.unit_count && target < self.unit_count, "two units");
        let aimed = self.units()[crate::map::index(target)];
        let marked = self.marked_body_unreachable(index, &aimed, still);
        assert!(!marked || index != target, "nobody gives itself up");
        marked
    }

    /// [`World::marked_unreachable`] of `aimed` as it stands or lies, in the table or replaced
    /// this tick ([`World::unit_or_replaced`]).
    pub(crate) fn marked_body_unreachable(
        &mut self,
        index: u32,
        aimed: &Unit,
        still: bool,
    ) -> bool {
        let now = self.clock_ms();
        let unit = &self.units()[crate::map::index(index)];
        assert!(index < self.unit_count, "a unit asks");
        if unit.unreachable.count == 0 {
            return false;
        }
        let (own, tile, id) = (tile_of(self, unit), tile_of(self, aimed), aimed.id);
        let found = self.marked_at(index, id, (own, tile), now, still);
        assert!(found != Found::Held || self.units[crate::map::index(index)].unreachable.count > 0);
        found == Found::Held
    }

    /// The lookup of target `id`: an expired entry goes, with every entry after it, the older
    /// ones (it erases to the deque's end); a live one holds, unless `still` asks that neither
    /// unit has left its tile, and one has, when it alone goes.
    fn marked_at(
        &mut self,
        index: u32,
        id: u32,
        (own, tile): ((u16, u16), (u16, u16)),
        now: u32,
        still: bool,
    ) -> Found {
        let unit = &self.units[crate::map::index(index)];
        let (owner, set) = (unit.id, &unit.unreachable);
        assert!(id != owner, "nobody gives itself up");
        let Some(at) = set.find(id) else {
            if !set.full() {
                return Found::Nothing;
            }
            let Some(older) = self.given_up.find(index, owner, id) else { return Found::Nothing };
            let found = older.judge(own, tile, now, still);
            if found != Found::Held {
                self.given_up.erase(index, owner, id, found == Found::Expired);
            }
            return found;
        };
        let (found, full) = (set.entries[at].judge(own, tile, now, still), set.full());
        if found == Found::Expired {
            let set = &mut self.unit_mut(index).unreachable;
            set.erase(at, usize::from(set.count));
            self.given_up.clear(index);
        } else if found == Found::Moved {
            self.unit_mut(index).unreachable.erase(at, at + 1);
            // The newest of the older ones takes the place left.
            if full && let Some(next) = self.given_up.pop_front(index, owner) {
                self.unit_mut(index).unreachable.push_back(next);
            }
        }
        assert!(found != Found::Nothing, "an entry judged");
        found
    }
}

/// The tile the entries keep for a unit off the map, the original's (-10000, -10000).
const HELD_TILE: (u16, u16) = (u16::MAX, u16::MAX);

/// A unit's tile as the entries keep it (`+0x1c`, `+0x20`): off the map while it is held, so
/// that a mark made of a target indoors does not hold once it is out.
fn tile_of(world: &World<'_>, unit: &Unit) -> (u16, u16) {
    if unit.held {
        return HELD_TILE;
    }
    let (x, y) = world.anchor(unit);
    let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
    assert!(u32::from(tile.0) == x || x > u32::from(u16::MAX), "a map tile fits");
    assert!(u32::from(tile.1) == y || y > u32::from(u16::MAX), "a map tile fits");
    tile
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Unit `at` marks `id` at `now`, both on the same tiles as ever.
    fn mark(world: &mut World<'_>, id: u32, now: u32) {
        world.mark_at(0, Entry { own: (1, 1), tile: (5, 5), id, until: now + MARK_MS });
    }

    fn held(world: &mut World<'_>, id: u32, now: u32) -> bool {
        world.marked_at(0, id, ((1, 1), (5, 5)), now, true) == Found::Held
    }

    /// Every mark of the unit, its own and the pool's, newest first.
    fn marks(world: &World<'_>) -> Vec<u32> {
        let own = world.units()[0].unreachable;
        own.entries().iter().copied().chain(world.older_marks(0)).map(|e| e.id).collect()
    }

    /// A mark holds for 30 s while neither unit moves, a renewal keeps the first tiles, and a
    /// move of either drops only that entry (005e8651, 005ec9bb).
    #[test]
    fn a_mark_holds_until_it_expires_or_either_moves() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        mark(&mut world, 7, 1000);
        assert!(held(&mut world, 7, 30_999), "held within 30 s");
        assert!(!held(&mut world, 8, 2000), "another target is not marked");
        world.mark_at(0, Entry { own: (2, 2), tile: (6, 6), id: 7, until: 40_000 });
        let set = world.units()[0].unreachable;
        assert_eq!(set.entries(), &[Entry { own: (1, 1), tile: (5, 5), id: 7, until: 40_000 }]);
        let anywhere = world.marked_at(0, 7, ((9, 9), (0, 0)), 39_950, false);
        assert_eq!(anywhere, Found::Held, "moves ignored without still");
        let moved = world.marked_at(0, 7, ((1, 2), (5, 5)), 20_000, true);
        assert_eq!(moved, Found::Moved, "the unit moved");
        assert!(marks(&world).is_empty(), "the moved entry went");
    }

    /// A target given up while it was indoors is marked with the tile off the map: once out it
    /// has moved, though it stands where its building took it in.
    #[test]
    fn a_mark_made_of_one_indoors_ends_as_it_comes_out() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(2);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.spawn(2, 1, 7.5, 5.5, None).unwrap();
        world.unit_mut(1).held = true;
        world.mark_unreachable(0, 1);
        assert_eq!(world.units()[0].unreachable.entries()[0].tile, HELD_TILE);
        assert!(world.marked_unreachable(0, 1, true), "given up while indoors");
        world.unit_mut(1).held = false;
        assert!(!world.marked_unreachable(0, 1, true), "out, it may be attacked again");
    }

    /// A new mark goes in front (`FUN_005f1a58`), so an expired one takes the older marks with
    /// it and the newer hold: A at 0 s, B at 10 s and C at 20 s, A looked up at 30 s leaves B
    /// and C; B expired takes A, renewed or not, and leaves C.
    #[test]
    fn expiry_erases_the_older_marks() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        for (id, now) in [(1, 0), (2, 10_000), (3, 20_000)] {
            mark(&mut world, id, now);
        }
        assert!(held(&mut world, 2, 25_000), "B holds");
        assert!(!held(&mut world, 1, 30_000), "A expired at 30 s");
        assert_eq!(marks(&world), [3, 2], "B and C hold still");
        mark(&mut world, 4, 21_000);
        mark(&mut world, 2, 22_000);
        assert!(!held(&mut world, 3, 50_000), "C expired");
        assert_eq!(marks(&world), [4], "B, marked before it, went too, though renewed");
    }

    /// The deque has no bound: thirty marks stay one sequence between the unit and the pool, as
    /// a plain list kept beside them does, through renewals, moves and expiries of the unit's
    /// own and the older ones; and a save of them loads.
    #[test]
    fn marks_past_the_units_own_are_kept_in_order() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut kept: Vec<(u32, u32)> = Vec::new();
        for step in 0..600u32 {
            let (id, now) = (1 + step * 7 % 31, step * 400);
            let at = kept.iter().position(|(marked, _)| *marked == id);
            match (step % 5, at) {
                (4, Some(at)) => {
                    world.marked_at(0, id, ((1, 1), (0, 0)), now, true);
                    if now >= kept[at].1 {
                        kept.truncate(at);
                    } else {
                        kept.remove(at);
                    }
                }
                (3, at) => {
                    let live = at.is_some_and(|at| now < kept[at].1);
                    assert_eq!(held(&mut world, id, now), live, "step {step}");
                    if let Some(at) = at.filter(|_| !live) {
                        kept.truncate(at);
                    }
                }
                (_, at) => {
                    mark(&mut world, id, now);
                    match at {
                        Some(at) => kept[at].1 = now + MARK_MS,
                        None => kept.insert(0, (id, now + MARK_MS)),
                    }
                }
            }
            let ids: Vec<u32> = kept.iter().map(|(id, _)| *id).collect();
            assert_eq!(marks(&world), ids, "step {step}");
        }
        for id in 101..=130 {
            mark(&mut world, id, 300_000);
        }
        let before = marks(&world);
        assert!(before.len() >= 30, "past the unit's own");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut second = Fixture::new();
        let mut loaded = second.world(2);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        assert_eq!(marks(&loaded), before, "loaded in order");
    }
}
