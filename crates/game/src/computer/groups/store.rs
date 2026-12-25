//! Where the computer players' attack groups are kept (`notes/computer_players.md` 5.2.34).
//!
//! The original's lists all grow: the commander's deque of groups, a group's vector of
//! sub-groups (`+0x08`), a sub-group's vector of members (`+0x54`) and a personnel request's
//! vector of slots. Most are short and a few are very long, so fixed room in each sub-group
//! would be either too little or far too much. A player's sub-groups share pools instead: the
//! heads in one table, the members in one array and the slots in another, each sub-group holding
//! a span of both. The spans lie packed in the heads' order, so putting a list back at the
//! length it had is a copy, and at another length moves what lies after it.
//!
//! An update works on a [`SubGroup`] of its own, taken out with [`Groups::sub`] and put back with
//! [`Groups::put`], because it orders units about as it goes and so needs the whole world.
//! Whoever only reads takes a [`View`], which copies nothing.
//!
//! **[port]** Every pool is bounded. A sub-group, a member, a slot or an order that finds no room in
//! play stops the game, since going on without it would part the game from the others'. What a
//! loaded file has past them, and an enemy, a structure or a used landing past theirs, is left out
//! and counted ([`Groups::refused`]).

use super::{
    ENEMIES_MAX, GROUPS_MAX, Group, Head, MEMBERS_MAX, Member, POSTED_MAX, Posted, SLOTS_MAX, SUBS,
    Slot, SubGroup,
};
use crate::world::PLAYER_COUNT_MAX;

/// Sub-groups a player keeps at once; the user's saved games hold up to 65. A player at its own
/// limit of units (some 2,400 of a two-player game's 4,000) has about 240 of ten each in its area
/// groups, and as many again are left to its attacks. Past this the game stops
/// **[port: the original has no bound]**.
pub const KEPT_MAX: usize = 512;
/// Members in all a player's sub-groups, which are units it has, and slots in all its requests:
/// four of the longest and more. The saved games hold up to 256 and 850.
pub const MEMBER_POOL: usize = 4096;
pub const SLOT_POOL: usize = 16_384;
/// Enemies in all a player's sub-groups' first lists, and structures in their second, as many as
/// a half word counts: a thousand for each of the 65 sub-groups the largest saves hold, whose
/// longest list held 905, and half as many structures. A list is what stands round its
/// sub-group, found anew each time. Past this the game stops **[port: the original's lists
/// grow]**.
pub const ENEMY_POOL: usize = u16::MAX as usize;
pub const STRUCTURE_POOL: usize = 32_768;
/// Used landings in all a player's sub-groups: fourteen full lists at once, each of a party still
/// looking for a shore. Past this the game stops **[port: the original's lists grow]**.
pub const USED_POOL: usize = 16_384;
const _: () = assert!(super::USED_MAX <= USED_POOL && USED_POOL <= u16::MAX as usize, "one fits");
const _: () = assert!(KEPT_MAX < u16::MAX as usize, "a place names one in a half word");
const _: () = assert!(MEMBERS_MAX <= MEMBER_POOL && SLOTS_MAX <= SLOT_POOL, "one list fits");
const _: () = assert!(ENEMIES_MAX <= STRUCTURE_POOL && STRUCTURE_POOL <= ENEMY_POOL);
const _: () = assert!(ENEMY_POOL <= u16::MAX as usize);
const _: () = assert!(MEMBER_POOL <= u16::MAX as usize);
const _: () = assert!(SLOT_POOL <= u16::MAX as usize);

/// A list of at most `N` entries. It reads as the slice of those it holds.
#[derive(Clone)]
pub struct List<T, const N: usize> {
    count: u16,
    /// Entries a full list was asked to take and did not.
    refused: u16,
    items: [T; N],
}

impl<T: Copy + Default, const N: usize> Default for List<T, N> {
    fn default() -> Self {
        const { assert!(N <= u16::MAX as usize, "a count in a half word") };
        Self { count: 0, refused: 0, items: [T::default(); N] }
    }
}

impl<T, const N: usize> core::ops::Deref for List<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.items[..usize::from(self.count)]
    }
}

impl<T, const N: usize> core::ops::DerefMut for List<T, N> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.items[..usize::from(self.count)]
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a List<T, N> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T: PartialEq, const N: usize> PartialEq for List<T, N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq, const N: usize> Eq for List<T, N> {}

impl<T: core::fmt::Debug, const N: usize> core::fmt::Debug for List<T, N> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: Copy, const N: usize> List<T, N> {
    /// An empty list, its room filled with `blank`: a constant is written where it goes, with no
    /// copy on the stack.
    pub(crate) const fn blank(blank: T) -> Self {
        assert!(N <= u16::MAX as usize, "a count in a half word");
        assert!(N > 0, "some room");
        Self { count: 0, refused: 0, items: [blank; N] }
    }

    /// Makes it hold `items`, in place.
    pub(crate) fn take(&mut self, items: &[T]) {
        assert!(items.len() <= N, "as long a list at most");
        self.items[..items.len()].copy_from_slice(items);
        (self.count, self.refused) = (u16::try_from(items.len()).expect("bounded"), 0);
        assert_eq!(self.len(), items.len(), "each of them");
    }

    /// How many entries it was asked to take and had no room for.
    pub(crate) fn left_out(&self) -> u16 {
        assert!(self.refused == 0 || usize::from(self.count) <= N, "a bounded list");
        assert!(N > 0, "some room");
        self.refused
    }
}

impl<T: Copy + Default, const N: usize> List<T, N> {
    /// The list of `items`, those past its room refused.
    pub fn of(items: &[T]) -> Self {
        let mut list = Self::default();
        let kept = items.len().min(N);
        list.items[..kept].copy_from_slice(&items[..kept]);
        list.count = u16::try_from(kept).expect("bounded");
        list.refused = u16::try_from(items.len() - kept).unwrap_or(u16::MAX);
        assert_eq!(list.len(), kept, "those kept");
        assert!(kept == items.len() || list.refused > 0, "the rest counted");
        list
    }

    /// Puts `item` at the back; a full list refuses it, counted. Returns whether it was taken.
    pub fn push(&mut self, item: T) -> bool {
        self.insert(self.len(), item)
    }

    /// Puts `item` before the entry at `at`, as [`Self::push`] does at the back.
    pub fn insert(&mut self, at: usize, item: T) -> bool {
        let count = self.len();
        assert!(at <= count, "at an entry or the back");
        if count == N {
            self.refused = self.refused.saturating_add(1);
            return false;
        }
        self.items.copy_within(at..count, at + 1);
        self.items[at] = item;
        self.count += 1;
        assert!(self.len() <= N, "a bounded list");
        true
    }

    /// Takes the entry at `at` out, those after it moving up.
    pub fn remove(&mut self, at: usize) -> T {
        let (count, item) = (self.len(), self[at]);
        assert!(at < count, "an entry");
        self.items.copy_within(at + 1..count, at);
        self.count -= 1;
        assert_eq!(self.len() + 1, count, "one fewer");
        item
    }

    /// Keeps the entries `keep` takes, in order.
    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        let count = self.len();
        let mut kept = 0usize;
        for at in 0..count {
            let item = self.items[at];
            if keep(&item) {
                self.items[kept] = item;
                kept += 1;
            }
        }
        self.count = u16::try_from(kept).expect("bounded");
        assert!(kept <= count, "only removes");
        assert!(self.len() == kept, "those kept");
    }

    pub fn clear(&mut self) {
        self.count = 0;
        assert!(self.is_empty(), "nothing held");
        assert!(self.items.len() == N, "its room kept");
    }
}

/// What a file held of a player's groups past the port's room, since the world was made or read:
/// sub-groups, and the orders they had posted; and the request slots of a trigger's order that
/// names more units than any player has. In play nothing is left out: a full list stops the game.
/// Told, never read by the simulation; neither saved nor hashed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    pub subs: u32,
    pub slots: u32,
    pub orders: u32,
}

impl Refused {
    /// All of it together.
    pub fn total(&self) -> u32 {
        let all = [self.subs, self.slots, self.orders];
        let total = all.into_iter().fold(0u32, u32::saturating_add);
        assert!(total >= self.slots, "a sum of parts");
        assert_eq!(total > 0, self.any(), "nothing left out of it");
        total
    }

    /// Whether anything was refused.
    pub fn any(&self) -> bool {
        let any = *self != Refused::default();
        assert!(any || self.subs == 0, "none");
        assert!(any || self.slots == 0, "none");
        any
    }
}

/// What `player`'s landing parties did since the world was made or read: rides to a landing
/// begun (state 2006's entry), landings a ship refused and how many of them a party kept at
/// once at most, parties split ashore (9002), and rides that ended with nobody aboard. Told,
/// never read by the simulation; neither saved nor hashed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Landed {
    pub rides: u32,
    pub refused: u32,
    pub most_refused: u32,
    pub ashore: u32,
    pub landed: u32,
    /// The refusals by why ([`crate::world::World::unload_refusal`]).
    pub why: [u32; 9],
    /// The tile of the last refusal, and its land sub-group's far point and location then.
    pub last: [(u32, u32); 3],
}

/// Which of its player's sub-groups stands at each place of a group: one more than its number in
/// the store, 0 for a free place. A bit for each place taken lets a walk pass over the free ones,
/// which are nearly all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Places {
    taken: [u64; SUBS.div_ceil(64)],
    kept: [u16; SUBS],
}

impl Places {
    /// Every place free.
    pub(crate) const EMPTY: Self = Self { taken: [0; SUBS.div_ceil(64)], kept: [0; SUBS] };

    /// Whether every place is free.
    pub(crate) fn is_empty(&self) -> bool {
        self.taken == [0; SUBS.div_ceil(64)]
    }

    /// Whether a sub-group stands at `place`.
    pub(crate) fn has(&self, place: usize) -> bool {
        self.kept[place] != 0
    }

    /// The places taken, in their order.
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = usize> + Clone + use<> {
        let taken = self.taken;
        (0..taken.len()).flat_map(move |word| Bits(taken[word]).map(move |bit| word * 64 + bit))
    }

    /// The number of the sub-group at `place`.
    fn get(&self, place: usize) -> Option<usize> {
        usize::from(self.kept[place]).checked_sub(1)
    }

    /// Puts sub-group `kept` at `place`, or nobody.
    fn set(&mut self, place: usize, kept: Option<usize>) {
        let bit = 1u64 << (place % 64);
        match kept {
            Some(kept) => {
                self.kept[place] = u16::try_from(kept + 1).expect("bounded");
                self.taken[place / 64] |= bit;
            }
            None => {
                self.kept[place] = 0;
                self.taken[place / 64] &= !bit;
            }
        }
        assert_eq!(self.get(place), kept, "whom it was given");
        assert_eq!(self.taken[place / 64] & bit != 0, self.has(place), "marked as it is taken");
    }
}

/// The bits set in a word, from the lowest, or from the highest walked backwards.
#[derive(Clone)]
struct Bits(u64);

impl Iterator for Bits {
    type Item = usize;
    fn next(&mut self) -> Option<usize> {
        let bit = (self.0 != 0).then(|| self.0.trailing_zeros())?;
        self.0 &= self.0 - 1;
        usize::try_from(bit).ok()
    }
}

impl DoubleEndedIterator for Bits {
    fn next_back(&mut self) -> Option<usize> {
        let bit = self.0.checked_ilog2()?;
        self.0 ^= 1 << bit;
        usize::try_from(bit).ok()
    }
}

/// Where a list lies in its pool.
#[derive(Clone, Copy, Debug, Default)]
struct Span {
    first: u16,
    count: u16,
}

/// A pool of `N` entries shared by a player's sub-groups, a span each, packed in their order.
#[derive(Debug)]
struct Arena<T, const N: usize> {
    used: u16,
    spans: [Span; KEPT_MAX],
    items: [T; N],
}

impl<T: Copy, const N: usize> Arena<T, N> {
    const fn new(blank: T) -> Self {
        assert!(N <= u16::MAX as usize, "a place in a half word");
        assert!(N > 0, "some room");
        Self { used: 0, spans: [Span { first: 0, count: 0 }; KEPT_MAX], items: [blank; N] }
    }

    /// The list of sub-group `kept`.
    fn get(&self, kept: usize) -> &[T] {
        let Span { first, count } = self.spans[kept];
        &self.items[usize::from(first)..usize::from(first) + usize::from(count)]
    }

    /// The same, to change in place.
    fn get_mut(&mut self, kept: usize) -> &mut [T] {
        let Span { first, count } = self.spans[kept];
        &mut self.items[usize::from(first)..usize::from(first) + usize::from(count)]
    }

    /// Makes `list` sub-group `kept`'s. The game stops when the pool has no room for it: going on
    /// without the rest would part it from the original's, whose lists grow.
    fn put(&mut self, kept: usize, list: &[T]) {
        let (used, Span { first, count }) = (usize::from(self.used), self.spans[kept]);
        let (first, before) = (usize::from(first), usize::from(count));
        let (taken, others) = (list.len(), used - before);
        assert!(
            taken <= N - others,
            "a player's group lists are full: {others} and {taken}, {N} fit"
        );
        if taken != before {
            self.items.copy_within(first + before..used, first + taken);
            let count = u16::try_from(taken).expect("bounded by the pool");
            self.used = u16::try_from(used - before + taken).expect("bounded by the pool");
            self.spans[kept].count = count;
            let mut next = u16::try_from(first + taken).expect("bounded by the pool");
            for span in &mut self.spans[kept + 1..] {
                span.first = next;
                next += span.count;
            }
            assert_eq!(next, self.used, "packed");
        }
        self.items[first..first + taken].copy_from_slice(list);
        assert!(usize::from(self.used) <= N, "within the pool");
    }

    fn reset(&mut self) {
        (self.used, self.spans) = (0, [Span::default(); KEPT_MAX]);
        assert!(self.get(0).is_empty(), "nothing held");
        assert!(self.get(KEPT_MAX - 1).is_empty(), "nothing held");
    }
}

/// Losses remembered for the copies being worked on. One update's orders lose a sub-group at most
/// the units it orders; a copy further behind than this stops the game.
const LOSSES_KEPT: usize = 512;

/// A unit that left the sub-group a player keeps at `kept`, while a copy of it may be worked on.
#[derive(Clone, Copy, Debug)]
struct Loss {
    kept: u16,
    /// Whether it left the members, or else a slot of the request.
    member: bool,
    unit: u32,
    /// The sub-group's point before, and what slot 81 then made of its point and position.
    before: (u16, u16),
    after: Position,
}

impl Loss {
    const NONE: Self =
        Self { kept: 0, member: false, unit: 0, before: (0, 0), after: Position::NONE };
}

/// A sub-group's point, its cached position with the time it lapses, and its box.
#[derive(Clone, Copy, Debug)]
struct Position {
    point: (u16, u16),
    cached: (u16, u16),
    cache_ms: u32,
    low: (u16, u16),
    high: (u16, u16),
}

impl Position {
    const NONE: Self =
        Self { point: (0, 0), cached: (0, 0), cache_ms: 0, low: (0, 0), high: (0, 0) };

    fn of(head: &Head) -> Self {
        let Head { point, cached, cache_ms, low, high, .. } = *head;
        Self { point, cached, cache_ms, low, high }
    }
}

/// How many losses its player had had when a sub-group was copied out of the store
/// ([`Groups::sub`]); none for one that was never kept. It is no part of what the sub-group is, so
/// any two are equal.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen(Option<u32>);

impl Seen {
    pub(super) const NEVER: Self = Self(None);
}

impl PartialEq for Seen {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Seen {}

/// An order waiting in a group's queue: the group's slot, the place of the sub-group that posted
/// it, and the order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    slot: u8,
    order: Posted,
    place: u16,
}

impl Waiting {
    /// An entry past the queue's end.
    const NONE: Self = Self { slot: 0, order: Posted::Remove, place: 0 };

    fn of((slot, place): (usize, usize), order: Posted) -> Self {
        assert!(slot < GROUPS_MAX, "a group");
        assert!(place < SUBS, "a place in the group");
        let slot = u8::try_from(slot).expect("a slot in a byte");
        Self { slot, order, place: u16::try_from(place).expect("a place") }
    }
}

/// The orders the sub-groups of a player's groups posted and their group has not run yet, the
/// first posted first (`EECPAGOrder`, queued by `FUN_0045a6b9`'s callers, run by `FUN_004562c0`).
/// Those posted outside a group's update, by a unit's death or hand-over, wait here for its next
/// one. The original keeps a queue in each group; here one holds all of a player's, each read
/// alone and in its own order, since the sub-groups that can post are bounded a player.
#[derive(Debug)]
struct Queue {
    entries: [Waiting; POSTED_MAX],
    count: usize,
}

impl Queue {
    const EMPTY: Self = Self { entries: [Waiting::NONE; POSTED_MAX], count: 0 };

    fn waiting(&self) -> &[Waiting] {
        &self.entries[..self.count]
    }

    /// Puts `entry` at the back. A removal already waiting is not posted twice: the first to run
    /// cancels the others (`RemoveSubGroup` 00455790). Whether there was room.
    fn post(&mut self, entry: Waiting) -> bool {
        if entry.order == Posted::Remove && self.waiting().contains(&entry) {
            return true;
        }
        if self.count == POSTED_MAX {
            return false;
        }
        self.entries[self.count] = entry;
        self.count += 1;
        assert!(self.waiting().last() == Some(&entry), "at the back");
        true
    }

    /// Takes the entry at `at` out, the others keeping their order.
    fn take(&mut self, at: usize) -> Waiting {
        assert!(at < self.count, "one waiting");
        let entry = self.entries[at];
        self.entries.copy_within(at + 1..self.count, at);
        self.count -= 1;
        assert!(self.count < POSTED_MAX, "one fewer");
        entry
    }

    /// Keeps the entries `kept` says, in their order.
    fn keep(&mut self, kept: impl Fn(&Waiting) -> bool) {
        let (before, mut count) = (self.count, 0usize);
        for at in 0..before {
            let entry = self.entries[at];
            if kept(&entry) {
                self.entries[count] = entry;
                count += 1;
            }
        }
        self.count = count;
        assert!(count <= before, "only removes");
        assert!(before <= POSTED_MAX, "a bounded queue");
    }

    /// Drops the orders of a group that is freed.
    fn drop_group(&mut self, slot: usize) {
        assert!(slot < GROUPS_MAX, "a group");
        self.keep(|entry| usize::from(entry.slot) != slot);
        assert!(self.waiting().iter().all(|w| usize::from(w.slot) != slot), "none left");
    }

    /// Follows the groups to the slots they moved to.
    fn renumber(&mut self, moved: impl Fn(usize) -> usize) {
        assert!(self.count <= POSTED_MAX, "a bounded queue");
        for entry in &mut self.entries[..self.count] {
            let slot = moved(usize::from(entry.slot));
            assert!(slot < GROUPS_MAX, "a group");
            entry.slot = u8::try_from(slot).expect("a slot in a byte");
        }
    }
}

/// One player's groups and the pools their sub-groups share.
#[derive(Debug)]
struct Player {
    groups: [Group; GROUPS_MAX],
    /// Which of `heads` are in use.
    taken: [bool; KEPT_MAX],
    heads: [Head; KEPT_MAX],
    members: Arena<Member, MEMBER_POOL>,
    slots: Arena<Slot, SLOT_POOL>,
    enemies: Arena<u32, ENEMY_POOL>,
    /// The enemies' crowds, a span as long as the enemies' each.
    crowds: Arena<u16, ENEMY_POOL>,
    structures: Arena<u32, STRUCTURE_POOL>,
    used: Arena<((u16, u16), u32), USED_POOL>,
    refused: Refused,
    landed: Landed,
    /// Orders this think outside its step ([`Groups::count_order`]).
    ordered: u32,
    /// The orders waiting in its groups' queues.
    queue: Queue,
    /// The units its sub-groups lost of late, and how many ever ([`Groups::note_lost`]).
    losses: [Loss; LOSSES_KEPT],
    lost: u32,
}

impl Player {
    #[allow(clippy::large_stack_arrays, reason = "built once, boxed by the caller")]
    const EMPTY: Self = Self {
        groups: [Group::EMPTY; GROUPS_MAX],
        taken: [false; KEPT_MAX],
        heads: [Head::EMPTY; KEPT_MAX],
        members: Arena::new(Member::EMPTY),
        slots: Arena::new(Slot::OPEN),
        enemies: Arena::new(0),
        crowds: Arena::new(0),
        structures: Arena::new(0),
        used: Arena::new(((0, 0), 0)),
        refused: Refused { subs: 0, slots: 0, orders: 0 },
        landed: Landed {
            rides: 0,
            refused: 0,
            most_refused: 0,
            ashore: 0,
            landed: 0,
            why: [0; 9],
            last: [(0, 0); 3],
        },
        ordered: 0,
        queue: Queue::EMPTY,
        losses: [Loss::NONE; LOSSES_KEPT],
        lost: 0,
    };

    /// Which head the sub-group at `place` of group `slot` has.
    fn kept(&self, (slot, place): (usize, usize)) -> Option<usize> {
        let kept = self.groups[slot].places.get(place);
        assert!(kept.is_none_or(|k| self.taken[k]), "a head in use");
        kept
    }

    fn view(&self, at: (usize, usize)) -> View<'_> {
        let Some(kept) = self.kept(at) else { return View::EMPTY };
        View {
            head: &self.heads[kept],
            members: self.members.get(kept),
            slots: self.slots.get(kept),
            enemies: self.enemies.get(kept),
            crowds: self.crowds.get(kept),
            structures: self.structures.get(kept),
            used: self.used.get(kept),
        }
    }

    /// Frees the place, and the head and the lists of the sub-group there.
    fn free(&mut self, (slot, place): (usize, usize)) {
        if let Some(kept) = self.kept((slot, place)) {
            self.members.put(kept, &[]);
            self.slots.put(kept, &[]);
            self.enemies.put(kept, &[]);
            self.crowds.put(kept, &[]);
            self.structures.put(kept, &[]);
            self.used.put(kept, &[]);
            self.taken[kept] = false;
            self.groups[slot].places.set(place, None);
        }
        assert!(!self.groups[slot].places.has(place), "a free place");
        assert!(self.kept((slot, place)).is_none(), "no head");
    }

    /// Whether units left the sub-group at the place since `sub` was copied from it.
    fn behind(&self, at: (usize, usize), sub: &SubGroup) -> bool {
        let Some(seen) = sub.seen.0.filter(|seen| *seen != self.lost) else { return false };
        let since = crate::map::index(self.lost.wrapping_sub(seen));
        assert!(since <= LOSSES_KEPT, "no copy so far behind");
        let Some(kept) = self.kept(at) else { return false };
        (0..since).any(|back| usize::from(self.loss(back).kept) == kept)
    }

    /// The loss `back` before the last.
    fn loss(&self, back: usize) -> &Loss {
        assert!(back < LOSSES_KEPT, "one still kept");
        let number = self.lost.wrapping_sub(1).wrapping_sub(u32::try_from(back).expect("bounded"));
        &self.losses[crate::map::index(number) % LOSSES_KEPT]
    }

    /// Takes out of `sub`, copied from the place, the units that left there since, the first to
    /// leave first ([`Groups::follow`]).
    fn follow(&self, at: (usize, usize), sub: &mut SubGroup) {
        if !self.behind(at, sub) {
            return;
        }
        let kept = self.kept(at).expect("one behind is kept");
        let seen = sub.seen.0.expect("one behind was copied");
        for back in (0..crate::map::index(self.lost.wrapping_sub(seen))).rev() {
            let loss = *self.loss(back);
            if usize::from(loss.kept) != kept {
                continue;
            }
            if !loss.member {
                let _ = crate::computer::personnel::release_held(sub, loss.unit);
                continue;
            }
            // The one that left was the last of its records (0045d814).
            if let Some(member) = sub.members.iter().rposition(|m| m.id == loss.unit) {
                sub.members.remove(member);
            }
            if loss.after.point != loss.before && sub.point == loss.before {
                let Position { point, cached, cache_ms, low, high } = loss.after;
                (sub.point, sub.cached, sub.cache_ms) = (point, cached, cache_ms);
                (sub.low, sub.high) = (low, high);
            }
        }
        sub.order_as(self.members.get(kept));
        sub.seen = Seen(Some(self.lost));
        assert!(!self.behind(at, sub), "up to date");
    }

    /// [`Self::put`] of a copy that is behind. A frame of its own: it copies the sub-group.
    #[inline(never)]
    fn put_followed(&mut self, at: (usize, usize), sub: &SubGroup) {
        let mut sub = sub.clone();
        self.follow(at, &mut sub);
        self.put(at, &sub);
        assert!(!self.behind(at, &sub), "up to date");
    }

    fn put(&mut self, (slot, place): (usize, usize), sub: &SubGroup) {
        // The original's lists grow. These hold the most a game comes to
        // (`super::longest_request`), so one that ran out of room is a wrong bound, and going on
        // without the rest would part the game from the others'.
        assert_eq!(sub.members.refused, 0, "room for every member");
        assert_eq!(sub.slots.refused, 0, "room for every slot");
        if self.behind((slot, place), sub) {
            self.put_followed((slot, place), sub);
            return;
        }
        if !sub.occupied() && sub.head == Head::EMPTY {
            self.free((slot, place));
            return;
        }
        let standing = self.kept((slot, place));
        let kept = standing.or_else(|| self.taken.iter().position(|t| !t));
        let kept = kept.expect("room for every sub-group a player keeps");
        // Where one that stands already stands in the group's vector is not its copy's to say: a
        // push since it was copied may have numbered the vector afresh.
        let ordinal = standing.map_or(sub.ordinal, |kept| self.heads[kept].ordinal);
        (self.taken[kept], self.heads[kept]) = (true, Head { ordinal, ..sub.head });
        self.groups[slot].places.set(place, Some(kept));
        self.members.put(kept, &sub.members);
        self.slots.put(kept, &sub.slots);
        self.enemies.put(kept, sub.listed());
        self.crowds.put(kept, &sub.crowds[..usize::from(sub.enemy_count)]);
        self.structures.put(kept, sub.structures_listed());
        self.used.put(kept, sub.used());
        assert_eq!(self.members.get(kept).len(), sub.members.len(), "its members");
        assert_eq!(self.slots.get(kept).len(), sub.slots.len(), "its slots");
    }
}

/// Every player's groups.
#[derive(Debug)]
pub struct Groups {
    players: [Player; PLAYER_COUNT_MAX],
}

/// A sub-group among a player's: the player, the group's slot, the place in the group.
pub type At = (u8, usize, usize);

impl Groups {
    /// No groups.
    #[allow(clippy::large_stack_arrays, reason = "built once, boxed by the caller")]
    pub fn new() -> Self {
        let groups = Self { players: [const { Player::EMPTY }; PLAYER_COUNT_MAX] };
        assert!(groups.players[0].groups[0] == Group::EMPTY, "free slots");
        assert!(groups.players[0].kept((0, 0)).is_none(), "free places");
        groups
    }

    /// Back to no groups, in place. A free head and the pools' free room hold nothing anybody
    /// reads, so they are left as they are.
    pub(crate) fn reset(&mut self) {
        for player in &mut self.players {
            player.groups.fill(Group::EMPTY);
            player.taken.fill(false);
            player.members.reset();
            player.slots.reset();
            player.enemies.reset();
            player.crowds.reset();
            player.structures.reset();
            player.used.reset();
            player.refused = Refused::default();
            player.landed = Landed::default();
            player.ordered = 0;
            player.queue.count = 0;
            player.lost = 0;
        }
        assert!(self.players.iter().all(|p| p.groups[0] == Group::EMPTY), "free slots");
        assert!(self.players.iter().all(|p| !p.taken[0]), "free heads");
    }

    /// Every player's group slots, by player.
    pub(crate) fn slots() -> impl Iterator<Item = (u8, usize)> + Clone {
        let players = 0..u8::try_from(PLAYER_COUNT_MAX).expect("few players");
        players.flat_map(|player| (0..GROUPS_MAX).map(move |slot| (player, slot)))
    }

    /// The slots in use, by player.
    pub(crate) fn live(&self) -> impl Iterator<Item = (u8, usize)> + Clone {
        Self::slots().filter(|(player, slot)| self.group(*player, *slot).mission.is_some())
    }

    /// `player`'s groups by slot.
    pub(crate) fn of(&self, player: u8) -> &[Group; GROUPS_MAX] {
        &self.players[usize::from(player)].groups
    }

    pub(crate) fn group(&self, player: u8, slot: usize) -> &Group {
        &self.players[usize::from(player)].groups[slot]
    }

    /// Group `slot`'s own fields. Its sub-groups go through [`Self::put`], and a group goes
    /// through [`Self::clear`].
    pub(crate) fn group_mut(&mut self, player: u8, slot: usize) -> &mut Group {
        &mut self.players[usize::from(player)].groups[slot]
    }

    /// The sub-group there to read; an empty one when the place is free.
    pub(crate) fn view(&self, (player, slot, place): At) -> View<'_> {
        self.players[usize::from(player)].view((slot, place))
    }

    /// A copy of the sub-group there to work on; an empty one when the place is free.
    pub(crate) fn sub(&self, at: At) -> SubGroup {
        let view = self.view(at);
        // Filled where it stands: a list made apart would be written twice.
        let mut sub = SubGroup::EMPTY;
        sub.head = *view.head;
        sub.members.take(view.members);
        sub.slots.take(view.slots);
        sub.enemies[..view.enemies.len()].copy_from_slice(view.enemies);
        sub.crowds[..view.crowds.len()].copy_from_slice(view.crowds);
        sub.structures[..view.structures.len()].copy_from_slice(view.structures);
        sub.used[..view.used.len()].copy_from_slice(view.used);
        assert_eq!(sub.members.len(), view.members.len(), "every member");
        assert_eq!(sub.slots.len(), view.slots.len(), "every slot");
        sub.seen = Seen(Some(self.players[usize::from(at.0)].lost));
        sub
    }

    /// Remembers that `unit` left the sub-group at `at`, whose point was `before` it did: its
    /// members, or a slot of its request. An order can kill the unit it is given to (an airplane
    /// with nowhere to land crashes as it takes one), and the unit then leaves in the middle of
    /// its sub-group's own update, which works on a copy; the copy lets it go too
    /// ([`Self::follow`], and [`Self::put`] at the latest).
    pub(crate) fn note_lost(&mut self, at: At, (unit, member): (u32, bool), before: (u16, u16)) {
        let held = &mut self.players[usize::from(at.0)];
        let Some(kept) = held.kept((at.1, at.2)) else { return };
        let after = Position::of(&held.heads[kept]);
        let kept = u16::try_from(kept).expect("a few hundred");
        held.losses[crate::map::index(held.lost) % LOSSES_KEPT] =
            Loss { kept, member, unit, before, after };
        held.lost = held.lost.wrapping_add(1);
        assert!(unit != 0, "a unit");
        assert!(held.loss(0).unit == unit, "the last");
    }

    /// Brings `sub`, copied from `at`, up to date with the units that left there since.
    pub(crate) fn follow(&self, (player, slot, place): At, sub: &mut SubGroup) {
        self.players[usize::from(player)].follow((slot, place), sub);
        assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
    }

    /// Puts `sub` there, one that is none ([`View::occupied`]) freeing the place. A sub-group, a
    /// member or a slot past the player's pools stops the game.
    pub(crate) fn put(&mut self, (player, slot, place): At, sub: &SubGroup) {
        assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
        self.players[usize::from(player)].put((slot, place), sub);
        assert!(sub.occupied() || sub.slots.is_empty(), "nothing lost");
    }

    /// Frees the place, whatever stands there.
    pub(crate) fn remove(&mut self, (player, slot, place): At) {
        assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
        self.players[usize::from(player)].free((slot, place));
        assert!(!self.view((player, slot, place)).occupied(), "a free place");
    }

    /// Whether `player`'s pools have room for a new sub-group of `sub`'s members and slots: a
    /// loaded file may ask for more than any game holds.
    pub(crate) fn fits(&self, player: u8, sub: &SubGroup) -> bool {
        let held = &self.players[usize::from(player)];
        let members = usize::from(held.members.used) + sub.members.len();
        let slots = usize::from(held.slots.used) + sub.slots.len();
        assert!(player != 0, "the world has no groups");
        assert!(slots >= sub.slots.len(), "a sum");
        let head = held.taken.iter().any(|taken| !taken);
        let used = usize::from(held.used.used) + sub.used().len();
        head && members <= MEMBER_POOL && slots <= SLOT_POOL && used <= USED_POOL
    }

    /// Runs `act` on the sub-group there, put back as it leaves it.
    pub(crate) fn edit<R>(&mut self, at: At, act: impl FnOnce(&mut SubGroup) -> R) -> R {
        let mut sub = self.sub(at);
        let answer = act(&mut sub);
        self.put(at, &sub);
        answer
    }

    /// The sub-group's fields but its lists, `None` for a free place.
    pub(crate) fn head_mut(&mut self, (player, slot, place): At) -> Option<&mut Head> {
        let player = &mut self.players[usize::from(player)];
        let kept = player.kept((slot, place))?;
        assert!(player.taken[kept], "in use");
        Some(&mut player.heads[kept])
    }

    /// The members of the sub-group there, in place; none for a free place.
    pub(crate) fn members_mut(&mut self, (player, slot, place): At) -> &mut [Member] {
        let player = &mut self.players[usize::from(player)];
        assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
        match player.kept((slot, place)) {
            Some(kept) => player.members.get_mut(kept),
            None => &mut [],
        }
    }

    /// The slots of the request of the sub-group there, in place; none for a free place.
    pub(crate) fn slots_mut(&mut self, (player, slot, place): At) -> &mut [Slot] {
        let player = &mut self.players[usize::from(player)];
        assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
        match player.kept((slot, place)) {
            Some(kept) => player.slots.get_mut(kept),
            None => &mut [],
        }
    }

    /// `player`'s sub-groups' fields, each once, in no order anybody may rely on.
    pub(crate) fn heads_of(&mut self, player: u8) -> impl Iterator<Item = &mut Head> {
        let player = &mut self.players[usize::from(player)];
        let heads = player.heads.iter_mut().zip(&player.taken);
        heads.filter(|(_, taken)| **taken).map(|(head, _)| head)
    }

    /// Every player's sub-groups' fields, as [`Self::heads_of`].
    pub(crate) fn heads_mut(&mut self) -> impl Iterator<Item = &mut Head> {
        self.players.iter_mut().flat_map(|player| {
            let heads = player.heads.iter_mut().zip(&player.taken);
            heads.filter(|(_, taken)| **taken).map(|(head, _)| head)
        })
    }

    /// `player`'s sub-groups with their groups' slots and their places, in that order.
    pub(crate) fn views(
        &self,
        player: u8,
    ) -> impl DoubleEndedIterator<Item = ((usize, usize), View<'_>)> {
        let held = &self.players[usize::from(player)];
        let slots = held.groups.iter().enumerate();
        let places =
            slots.flat_map(|(slot, group)| group.places.iter().map(move |place| (slot, place)));
        places.map(|at| (at, held.view(at)))
    }

    /// Makes `group` the player's at `slot`, with no sub-group yet, in place of the one there.
    pub(crate) fn begin(&mut self, player: u8, slot: usize, group: Group) {
        assert!(group.places.is_empty(), "its sub-groups are put there after");
        self.clear(player, slot);
        *self.group_mut(player, slot) = group;
        assert!(group.mission.is_some() || group == Group::EMPTY, "a group or a free slot");
    }

    /// Frees group `slot` and its sub-groups.
    pub(crate) fn clear(&mut self, player: u8, slot: usize) {
        let held = &mut self.players[usize::from(player)];
        for place in held.groups[slot].places.iter() {
            held.free((slot, place));
        }
        held.groups[slot] = Group::EMPTY;
        held.queue.drop_group(slot);
        assert!(held.groups[slot].places.is_empty(), "no sub-groups");
    }

    /// Units in all of group `slot`'s sub-groups, those held in their requests and the slots
    /// open there included.
    pub(crate) fn members(&self, player: u8, slot: usize) -> u32 {
        let group = self.group(player, slot);
        let count = group
            .places
            .iter()
            .map(|place| self.view((player, slot, place)))
            .map(|sub| sub.members.len() + sub.slots.len())
            .sum::<usize>();
        assert!(group.mission.is_some() || count == 0, "a free group holds nobody");
        assert!(count <= MEMBER_POOL + SLOT_POOL, "within the pools");
        u32::try_from(count).expect("bounded")
    }

    /// The orders waiting in group `slot`'s queue, the first posted first: each sub-group's place
    /// and what it posted.
    pub(crate) fn posted(
        &self,
        player: u8,
        slot: usize,
    ) -> impl Iterator<Item = (u16, Posted)> + Clone + '_ {
        let waiting = self.players[usize::from(player)].queue.waiting();
        assert!(slot < GROUPS_MAX, "a group");
        assert!(waiting.is_empty() || player != 0, "the world has no groups");
        waiting.iter().filter(move |w| usize::from(w.slot) == slot).map(|w| (w.place, w.order))
    }

    /// Posts `order` of the sub-group at `at` to its group's queue ([`Queue::post`]), which
    /// past [`POSTED_MAX`] stops the game **[port: the original's queue grows]**.
    pub(crate) fn post(&mut self, at: At, order: Posted) {
        assert!(self.post_read(at, order), "room for every order waiting");
        assert!(self.posted(at.0, at.1).any(|w| w.1 == order), "it waits");
    }

    /// [`Self::post`] of an order a file holds, which may be more than any game does: whether
    /// there was room.
    pub(super) fn post_read(&mut self, (player, slot, place): At, order: Posted) -> bool {
        let waiting = Waiting::of((slot, place), order);
        assert!(self.group(player, slot).mission.is_some(), "a group's orders");
        assert!(player != 0, "the world has no groups");
        self.players[usize::from(player)].queue.post(waiting)
    }

    /// Takes the first order waiting in group `slot`'s queue out.
    pub(super) fn next_posted(&mut self, player: u8, slot: usize) -> Option<(usize, Posted)> {
        let queue = &mut self.players[usize::from(player)].queue;
        let at = queue.waiting().iter().position(|w| usize::from(w.slot) == slot)?;
        let next = queue.take(at);
        assert!(usize::from(next.slot) == slot, "the group's");
        assert!(usize::from(next.place) < SUBS, "a place in the group");
        Some((usize::from(next.place), next.order))
    }

    /// The orders of the sub-group at `at` are dropped, the others keeping their order.
    pub(super) fn cancel_posted(&mut self, (player, slot, place): At) {
        let of = |w: &Waiting| (usize::from(w.slot), usize::from(w.place)) == (slot, place);
        self.players[usize::from(player)].queue.keep(|w| !of(w));
        assert!(place < SUBS, "a place in the group");
        assert!(self.posted(player, slot).all(|w| usize::from(w.0) != place), "all of its");
    }

    /// Swaps two of `player`'s groups, each taking its sub-groups with it.
    pub(crate) fn swap(&mut self, player: u8, slot: usize, other: usize) {
        let held = &mut self.players[usize::from(player)];
        held.groups.swap(slot, other);
        held.queue.renumber(|own| match own {
            _ if own == slot => other,
            _ if own == other => slot,
            _ => own,
        });
    }

    /// Turns the first `count` of `player`'s groups left by `by`.
    pub(crate) fn rotate_left(&mut self, player: u8, count: usize, by: usize) {
        assert!(by <= count, "no more than once round");
        assert!(count <= GROUPS_MAX, "the player's groups");
        let held = &mut self.players[usize::from(player)];
        held.groups[..count].rotate_left(by);
        held.queue.renumber(|own| if own < count { (own + count - by) % count } else { own });
    }

    /// Counts an order given where the think's step is not at hand, in the commander's one count
    /// (`+0x2c`): a unit's as it joins a sub-group. A think starts it afresh
    /// ([`Self::start_orders`]), so no save keeps it.
    pub(crate) fn count_order(&mut self, player: u8) {
        let ordered = &mut self.players[usize::from(player)].ordered;
        *ordered = ordered.saturating_add(1);
        assert!(player != 0, "the world gives no orders");
        assert!(*ordered > 0, "counted");
    }

    /// The orders counted by [`Self::count_order`] since the think began.
    pub(crate) fn ordered(&self, player: u8) -> u32 {
        let ordered = self.players[usize::from(player)].ordered;
        assert!(player != 0 || ordered == 0, "the world gives no orders");
        ordered
    }

    /// Clears the count for a new think of `player`'s commander (004516c6).
    pub(crate) fn start_orders(&mut self, player: u8) {
        assert!(player != 0, "the world has no commander");
        self.players[usize::from(player)].ordered = 0;
    }

    /// What `player`'s bounds refused.
    pub fn refused(&self, player: u8) -> Refused {
        self.players[usize::from(player)].refused
    }

    /// What `player`'s landing parties did ([`Landed`]).
    pub fn landed(&self, player: u8) -> Landed {
        self.players[usize::from(player)].landed
    }

    /// Counts a ride begun, or with `ashore` a party that splits there.
    pub(crate) fn count_ride(&mut self, player: u8, ashore: bool) {
        let landed = &mut self.players[usize::from(player)].landed;
        let count = if ashore { &mut landed.ashore } else { &mut landed.rides };
        *count = count.saturating_add(1);
        assert!(*count > 0, "counted");
        assert!(player != 0, "the world lands nobody");
    }

    /// Counts a ride of `player`'s that ended with nobody aboard.
    pub(crate) fn count_landed(&mut self, player: u8) {
        let landed = &mut self.players[usize::from(player)].landed;
        landed.landed = landed.landed.saturating_add(1);
        assert!(landed.landed > 0, "counted");
        assert!(player != 0, "the world lands nobody");
    }

    /// Counts a landing a ship refused, a party of `player`'s now keeping `kept`.
    pub(crate) fn count_refused(
        &mut self,
        player: u8,
        (kept, why): (u16, u8),
        last: [(u32, u32); 3],
    ) {
        let landed = &mut self.players[usize::from(player)].landed;
        landed.last = last;
        landed.why[usize::from(why.min(8))] += 1;
        landed.refused = landed.refused.saturating_add(1);
        landed.most_refused = landed.most_refused.max(u32::from(kept));
        assert!(landed.refused > 0, "counted");
        assert!(landed.most_refused > 0, "one kept at least");
    }

    /// Counts a sub-group a group of `player`'s had no place for.
    pub(crate) fn refuse_sub(&mut self, player: u8) {
        let refused = &mut self.players[usize::from(player)].refused;
        refused.subs = refused.subs.saturating_add(1);
        assert!(refused.subs > 0, "counted");
    }

    /// Counts an order a full queue of `player`'s took no more.
    pub(crate) fn refuse_order(&mut self, player: u8) {
        let refused = &mut self.players[usize::from(player)].refused;
        refused.orders = refused.orders.saturating_add(1);
        assert!(refused.orders > 0, "counted");
    }

    pub(crate) fn refuse_slots(&mut self, player: u8, count: usize) {
        let count = u32::try_from(count).expect("bounded");
        let refused = &mut self.players[usize::from(player)].refused;
        refused.slots = refused.slots.saturating_add(count);
        assert!(refused.slots >= count, "counted");
    }

    /// The fighting sub-groups' places in the order of the group's vector ([`Self::vector`]),
    /// the transports' left out.
    pub(crate) fn fighting(
        &self,
        player: u8,
        slot: usize,
    ) -> impl DoubleEndedIterator<Item = usize> + Clone + use<> {
        let (order, count) = self.vector(player, slot);
        assert!(count <= KEPT_MAX, "each sub-group once");
        assert!(slot < GROUPS_MAX, "a group");
        (0..count).map(move |at| order[at]).filter(|place| !super::is_ferry(*place))
    }
}

impl Default for Groups {
    fn default() -> Self {
        Self::new()
    }
}

/// The same groups hold the same sub-groups at the same places, whichever heads they have.
impl PartialEq for Groups {
    fn eq(&self, other: &Self) -> bool {
        let fields = |group: &Group| Group { places: Places::EMPTY, ..*group };
        (0u8..).zip(&self.players).all(|(player, held)| {
            let mut pairs = held.groups.iter().zip(other.of(player));
            // Each group's orders by themselves: how two groups' lie between each other says
            // nothing.
            let waiting = |slot| self.posted(player, slot).eq(other.posted(player, slot));
            pairs.all(|(a, b)| fields(a) == fields(b))
                && (0..GROUPS_MAX).all(waiting)
                && self.views(player).eq(other.views(player))
        })
    }
}

/// A sub-group where it is kept, to read. It reads as its [`Head`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View<'a> {
    pub head: &'a Head,
    pub members: &'a [Member],
    pub slots: &'a [Slot],
    /// The enemies listed (`+0x30`), the crowd of each, and the structures (`+0x40`).
    pub enemies: &'a [u32],
    pub crowds: &'a [u16],
    pub structures: &'a [u32],
    /// The landings found wanting (`+0x1e8`).
    pub used: &'a [((u16, u16), u32)],
}

impl core::ops::Deref for View<'_> {
    type Target = Head;
    fn deref(&self) -> &Head {
        self.head
    }
}

impl<'a> View<'a> {
    const EMPTY: View<'static> = View {
        head: &Head::EMPTY,
        members: &[],
        slots: &[],
        enemies: &[],
        crowds: &[],
        structures: &[],
        used: &[],
    };

    /// How many members it has.
    pub fn count(&self) -> u32 {
        assert!(self.members.is_empty() || self.occupied(), "units keep a sub-group");
        u32::try_from(self.members.len()).expect("a bounded sub-group")
    }

    /// Whether a sub-group stands here: one with units or a request, or one left with neither
    /// whose removal waits for its group's next update (`RemoveUnit` 004570e5), known by its id.
    pub fn occupied(&self) -> bool {
        let occupied = self.id != 0 || self.requested || !self.members.is_empty();
        assert!(self.requested || self.slots.is_empty(), "slots in a request");
        occupied
    }

    /// The units the request holds, from its last slot to its first, as they join
    /// (`PopUnit`).
    pub fn held(&self) -> impl DoubleEndedIterator<Item = u32> + Clone + use<'a> {
        self.slots.iter().rev().map(|s| s.unit).filter(|unit| *unit != 0)
    }

    pub fn held_count(&self) -> u32 {
        let held = self.held().count();
        assert!(held <= self.slots.len(), "one a slot");
        assert!(held == 0 || self.requested, "only a request holds");
        u32::try_from(held).expect("a bounded request")
    }

    /// The classes the request's open slots wait for, in the slots' order.
    pub fn open(&self) -> impl DoubleEndedIterator<Item = u16> + Clone + use<'a> {
        self.slots.iter().filter(|s| s.unit == 0).map(|s| s.class)
    }

    pub fn open_count(&self) -> u32 {
        let open = self.open().count();
        assert!(open <= self.slots.len(), "one a slot");
        assert!(open == 0 || self.requested, "only a request waits");
        u32::try_from(open).expect("a bounded request")
    }

    /// Whether the filled share of its request (`+0x24`) is exactly 1.0: the units it counts, those
    /// a load erased without taking them off the count among them ([`super::Head::surplus`]), as
    /// many as its slots; or what changed them last left it so ([`super::Emptied`]).
    pub fn share_is_whole(&self) -> bool {
        use super::Emptied;
        let whole = match self.head.emptied {
            Emptied::Unfilled => {
                !self.slots.is_empty() && self.open_count() == u32::from(self.head.surplus)
            }
            Emptied::Filled | Emptied::Struck | Emptied::Closed => true,
        };
        assert!(self.requested || self.slots.is_empty(), "slots in a request");
        assert!(!whole || self.open_count() <= self.head.surplus.into(), "one counted for each");
        whole
    }

    pub fn has_member(&self, id: u32) -> bool {
        self.members.iter().any(|m| m.id == id)
    }

    /// Whether the request holds unit `id`.
    pub fn holds(&self, id: u32) -> bool {
        id != 0 && self.slots.iter().any(|s| s.unit == id)
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
impl View<'_> {
    pub(crate) fn held_list(&self) -> std::vec::Vec<u32> {
        self.held().collect()
    }

    pub(crate) fn open_list(&self) -> std::vec::Vec<u16> {
        self.open().collect()
    }
}

#[cfg(test)]
impl Groups {
    /// Makes `group` the one at `slot` with `subs` at their places.
    pub(crate) fn make(
        &mut self,
        (player, slot): (u8, usize),
        group: Group,
        subs: &[(usize, SubGroup)],
    ) {
        self.begin(player, slot, group);
        for (place, sub) in subs {
            self.put((player, slot, *place), sub);
        }
    }

    /// Every group's words, for comparing two games.
    pub(crate) fn all_words(&self) -> std::vec::Vec<u32> {
        self.live().flat_map(|(player, slot)| self.words(player, slot)).collect()
    }

    /// The slot of `player`'s first group.
    pub(crate) fn first(&self, player: u8) -> usize {
        self.of(player).iter().position(|g| g.mission.is_some()).expect("a group")
    }

    /// A copy of every sub-group of group `slot` of `player`'s, by place as far as the last taken:
    /// on the heap, for their lists together take megabytes of a test's stack.
    pub(crate) fn subs(&self, player: u8, slot: usize) -> std::vec::Vec<SubGroup> {
        let last = self.group(player, slot).places.iter().next_back();
        let count = last.map_or(0, |last| last + 1).max(super::FERRIES + 2);
        (0..count).map(|place| self.sub((player, slot, place))).collect()
    }
}
