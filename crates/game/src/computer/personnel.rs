//! The personnel's pool (`EECPPersonnel`, the combat manager's `+0x54`), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`
//! (`notes/computer_players.md` 5.2.16).
//!
//! The personnel keeps the fighters a computer player gained and no request has taken: a
//! multimap by object id (`+0x4`, the class's `+0x4b8`), so its units are sorted by class and,
//! within a class, kept in the order they came (a multimap inserts at the upper bound). A
//! request's fill looks a class up (`find`, the lower bound) and takes the first unit there.
//!
//! - **Units gained** (`AddNewUnitToPool` 00483c59, or `FUN_00483a4d`, which first asks that
//!   the unit is still the player's, not held (`+0x341`) and the player not out (`+0x467`)):
//!   every mobile fighter a computer player makes (its slot 48, 0043f702, which Ghidra left
//!   out of the export: `ChooseRally` 0046e0b9, then the combat manager's `FUN_00471f29`), the
//!   units a deleted request held (`FUN_00481857`) and the members of a sub-group that
//!   disbands (`FUN_0045b4fb`, from the first), a returning explorer (`FUN_0047b395`), a fighter
//!   won by conversion (`FUN_00483114`, at the tick's swaps) and a held unit gone idle
//!   (`FUN_00471f29` again, from slot 50, 0043f7cd). A freshly trained unit is offered to the
//!   requests and pooled like any other: the order the fill gave carries no request, only the
//!   area its producer is picked in (`FUN_00481c6b`, `TrainRequest_0049014f`).
//! - **`AddNewUnitToPool`** first offers the unit to the personnel's requests (`FUN_00482aba`),
//!   in the order they were made, skipping those whose share is 1.0: the first with an open
//!   slot of the unit's class takes it (`FUN_0048166a`: its last such slot, from the back, the
//!   filled count raised). Taken by none, it joins the pool. Then `FUN_00482425` places it.
//! - **The fill** (`FUN_0048260c`, when a request is made): its slots from the back, each
//!   taking the pool's first unit of its class, or else, not yet marked, ordering one unit from
//!   the unit manager and marked (`computer::attack_group`, `computer::island`).
//! - **A unit lost** (`RemoveUnit_00483ccb`): erased from the pool, or else from the requests
//!   (`computer::respond`).
//! - **A request deleted** (`FUN_00482908` → `FUN_00481857`): the units it still holds with hit
//!   points go back through `AddNewUnitToPool`, from the last.
//! - **A unit replaced** (`FUN_00483114`, from the computer player's slot 39 0043d7cc →
//!   `FUN_004716d1`, at the tick's end): see [`World::replace_in_personnel`].
//!
//! `FUN_00482425`'s placement of a gained unit (an area group, `FUN_00450e07` →
//! `FUN_00453e10`) is `computer::area_groups`.
//!
//! Stand-ins, marked: the pool holds at most [`POOL_MAX`] units, more than a player can have
//! **[port]**.

use super::groups::{Emptied, GROUPS_MAX, SUBS, Slot, SubGroup, View, store::KEPT_MAX};
use crate::world::World;

/// Units a pool holds at most (port-only bound; the original's multimap grows): more than a
/// lobby game's highest population, all of it one player's, a unit pooled twice having two
/// entries. The user's saved games hold a few hundred.
pub(crate) const POOL_MAX: usize = 4096;
/// The units the fixed words hold; the further ones follow them ([`Pool::further`]), so a
/// short pool saves and hashes as it did when this was the limit.
pub(crate) const POOL_HEAD: usize = 128;
/// Words one player's pool takes in a save and in the checksum before its further units: the
/// count and the requests' counter, then each entry's class and unit id, the sub-groups'
/// counter and the first explorers' requests.
pub(crate) const POOL_WORDS: usize = SUB_GROUPS_AT + 2 + 3 * EXPLORE_HEAD;
/// Where the sub-groups' counter stands: after the fixed entries.
const SUB_GROUPS_AT: usize = 1 + 2 * POOL_HEAD;
/// Requests for explorers one player has open at most (port-only bound). The exploration manager
/// asks for one of each of three kinds at most every 30 seconds, and a request lapses after 600
/// and is erased at the next look, so play makes 66 at most beside those a file brought
/// ([`EXPLORE_REQUESTS_LOADED_MAX`]).
pub(crate) const EXPLORE_REQUESTS_MAX: usize = EXPLORE_REQUESTS_LOADED_MAX + 72;
/// The explorers' requests a file of the original's may bring; one with more is refused
/// (`crate::load_room`).
pub(crate) const EXPLORE_REQUESTS_LOADED_MAX: usize = 72;
/// The explorers' requests the fixed words hold; the further ones follow ([`Pool::further`]).
pub(crate) const EXPLORE_HEAD: usize = 3;
/// Units the personnel's set of units no group took holds at most (port-only bound: as many as
/// the pool). In play the set never loses one, a dead one neither, so no bound follows from the
/// rules, and long games' saves held up to 434; but only the living are ever offered again
/// (`FUN_00482520`), so a full set drops its dead ([`World::pend`]) and has room for every unit
/// a player has.
pub(crate) const PENDING_MAX: usize = POOL_MAX;
const _: () = assert!(POOL_MAX <= u16::MAX as usize, "a count in a half word");
const _: () = assert!(POOL_HEAD < POOL_MAX, "room past the fixed words");
const _: () = assert!(EXPLORE_REQUESTS_MAX < 256, "a count in a byte");

/// One of the personnel's requests the exploration manager made (its `+0x18`, `FUN_00482f68`
/// from 0047ac74): one slot of one class. The attack sub-groups' are in their sub-groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ExploreRequest {
    /// The slot's class; 0 once the slot is gone (its unit lost, or closed), when the manager's
    /// next look erases the request.
    pub class: u16,
    /// Its place among the player's requests, as a sub-group's.
    pub sequence: u16,
    /// The unit that fills it, 0 while it is open.
    pub unit: u32,
    /// When it lapses (`+0x34`).
    pub until_ms: u32,
}

impl ExploreRequest {
    /// Whether a unit of `class` would fill it (`FUN_0048166a`, its share under 1.0).
    fn open(&self, class: u16) -> bool {
        assert!(self.class != 0 || self.unit == 0, "a slot gone holds nobody");
        assert!(class != 0, "a class");
        self.unit == 0 && self.class == class
    }

    /// Its three words in a save and in the checksum.
    fn words(&self) -> [u32; 3] {
        [u32::from(self.class) | u32::from(self.sequence) << 16, self.unit, self.until_ms]
    }

    /// The request from its words.
    fn from_words(words: [u32; 3]) -> ExploreRequest {
        let request = ExploreRequest {
            class: u16::try_from(words[0] & 0xffff).expect("masked"),
            sequence: u16::try_from(words[0] >> 16).expect("shifted"),
            unit: words[1],
            until_ms: words[2],
        };
        assert_eq!(request.words(), words, "the same words back");
        request
    }
}

/// One computer player's personnel pool: `(class, unit id)` sorted by class, each class's units
/// in the order they came, the counter that orders its requests, and the exploration manager's
/// requests, oldest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pool {
    count: u16,
    requests: u16,
    /// The last sub-group's id, 0 before the first: one less than the combat manager's
    /// `+0x5c` ([`Pool::sub_group_counter`]).
    sub_groups: u32,
    entries: [(u16, u32); POOL_MAX],
    explore: [ExploreRequest; EXPLORE_REQUESTS_MAX],
    explore_count: u8,
    /// The units no group took (`+0x1c`, [`Pool::pend`]), ascending; neither in the checksum nor
    /// in [`Pool::words`].
    pending: [u32; PENDING_MAX],
    pending_count: u16,
}

impl Default for Pool {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Pool {
    /// A new game's.
    #[allow(clippy::large_stack_arrays, reason = "written where it goes, in the world's tables")]
    pub(crate) const EMPTY: Self = Self {
        count: 0,
        requests: 0,
        sub_groups: 0,
        entries: [(0, 0); POOL_MAX],
        explore: [ExploreRequest { class: 0, sequence: 0, unit: 0, until_ms: 0 };
            EXPLORE_REQUESTS_MAX],
        explore_count: 0,
        pending: [0; PENDING_MAX],
        pending_count: 0,
    };

    /// What decides later play (`crate::world::fields`): all of it but the free room.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Pool { count: _, requests, sub_groups, .. } = self;
        assert!(self.entries[usize::from(self.count)..].first().is_none_or(|e| *e == (0, 0)));
        assert!(usize::from(self.explore_count) <= EXPLORE_REQUESTS_MAX, "a bounded list");
        let lists = (self.entries(), self.pending());
        (requests, sub_groups, self.explore_requests(), lists)
    }

    /// The units held, in the multimap's order.
    pub(crate) fn entries(&self) -> &[(u16, u32)] {
        let entries = &self.entries[..usize::from(self.count)];
        assert!(entries.len() <= POOL_MAX, "a bounded pool");
        assert!(entries.windows(2).all(|w| w[0].0 <= w[1].0), "sorted by class");
        entries
    }

    /// The combat manager's counter as the original keeps it (`+0x5c`): the next sub-group's
    /// id. Its constructor (0046f0e7) starts it at 1 and a sub-group's (00459478) takes the
    /// count before raising it, so it is one past the port's last id.
    pub(crate) fn sub_group_counter(&self) -> u32 {
        let counter = self.sub_groups.wrapping_add(1).max(1);
        assert!(counter != 0, "an id");
        assert!(counter != self.sub_groups, "past the last one");
        counter
    }

    /// `insert` at the upper bound of `class`.
    pub(crate) fn insert(&mut self, class: u16, id: u32) {
        assert!(id != 0, "a unit id");
        let count = usize::from(self.count);
        assert!(count < POOL_MAX, "room for every unit a player has");
        let at = self.entries[..count].partition_point(|(c, _)| *c <= class);
        self.entries.copy_within(at..count, at + 1);
        self.entries[at] = (class, id);
        self.count += 1;
        assert!(at == 0 || self.entries[at - 1].0 <= class, "after the class's units");
        assert!(at == count || self.entries[at + 1].0 > class, "before the next class");
    }

    /// Erases entry `at`.
    fn erase(&mut self, at: usize) {
        let count = usize::from(self.count);
        assert!(at < count, "an entry");
        self.entries.copy_within(at + 1..count, at);
        self.entries[count - 1] = (0, 0);
        self.count -= 1;
        assert!(usize::from(self.count) + 1 == count, "one fewer");
    }

    /// The first unit of `class` (`find`, the lower bound), left in place.
    pub(crate) fn first(&self, class: u16) -> Option<(usize, u32)> {
        let entries = self.entries();
        let at = entries.partition_point(|(c, _)| *c < class);
        let found = entries.get(at).filter(|(c, _)| *c == class).map(|(_, id)| (at, *id));
        assert!(found.is_none_or(|(i, _)| i == at), "the lower bound");
        assert!(at <= entries.len(), "inside the pool");
        found
    }

    /// Erases unit `id`'s first entry (`RemoveUnit_00483ccb`'s walk of its class, which stops
    /// at the first). Returns whether held. `insert` asks nothing, as in the original, so a
    /// unit offered twice would have two entries. A unit made anew this tick is still under its
    /// old one's class ([`Pool::rename`]) and is found there.
    pub(crate) fn remove(&mut self, class: u16, id: u32) -> bool {
        let entries = &self.entries[..usize::from(self.count)];
        let count = entries.len();
        let at = entries.iter().position(|e| *e == (class, id));
        let at = at.or_else(|| entries.iter().position(|e| e.1 == id));
        if let Some(at) = at {
            self.erase(at);
        }
        assert!(usize::from(self.count) + usize::from(at.is_some()) == count, "one at most");
        assert!(id != 0 || at.is_none(), "only units are held");
        at.is_some()
    }

    /// The first entry of unit `old` names `new`, made anew from it, and stays where it is under
    /// the old class: until the tick's swaps the original's pool lists the old unit, so a
    /// request for the new class does not find it. Returns whether `old` was held.
    fn rename(&mut self, old: u32, new: u32) -> bool {
        assert!(new != 0 && old != new, "a new unit");
        let entries = &mut self.entries[..usize::from(self.count)];
        let entry = entries.iter_mut().find(|e| e.1 == old);
        if let Some(entry) = entry {
            entry.1 = new;
            assert!(entry.0 != 0, "a class");
            return true;
        }
        false
    }

    /// A loaded game's pool (`EECPPersonnel::Load` 00482d0a: the multimap's pairs, class then
    /// unit, in its order; `computer::loaded`) with the combat manager's sub-group counter
    /// (`+0x5c`, the next id: [`Pool::sub_group_counter`]). A unit pooled twice keeps its first
    /// entry alone: the repair (`RepairPointers` 0048379f) erases each entry of a unit it has met.
    /// A pair whose class is no `u16` is not kept **[port]**; a file with more than [`POOL_MAX`]
    /// is refused (`crate::load_room`).
    pub(crate) fn loaded(pairs: impl Iterator<Item = [u32; 2]>, counter: u32) -> Pool {
        let sub_groups = counter.saturating_sub(1);
        let mut pool = Pool { sub_groups, ..Pool::default() };
        for [class, id] in pairs {
            let met = pool.entries().iter().any(|(_, pooled)| *pooled == id);
            if let Some(class) = u16::try_from(class).ok().filter(|_| id != 0 && !met) {
                pool.insert(class, id);
            }
        }
        assert!(usize::from(pool.count) <= POOL_MAX, "a bounded pool");
        assert!(counter <= 1 || pool.sub_group_counter() == counter, "the counter as saved");
        pool
    }

    /// The requests a loaded game's personnel had made (`EECPPersonnel::Load` 00482d0a), so the
    /// next one made comes after them (`computer::groups::load`).
    pub(crate) fn set_requests(&mut self, made: u16) {
        self.requests = made;
        assert_eq!(self.requests, made, "the count as loaded");
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
    }

    /// The next request's place in the personnel's list.
    pub(crate) fn next_request(&mut self) -> u16 {
        let sequence = self.requests;
        self.requests = self.requests.wrapping_add(1);
        assert_eq!(self.requests, sequence.wrapping_add(1), "counted");
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
        sequence
    }

    /// The next sub-group's id (00459478); never 0, which a free place holds.
    pub(crate) fn next_sub_group(&mut self) -> u32 {
        let before = self.sub_groups;
        self.sub_groups = self.sub_groups.wrapping_add(1).max(1);
        assert!(self.sub_groups != 0, "an id");
        assert!(self.sub_groups != before, "a new one");
        self.sub_groups
    }

    /// The units no group took, ascending (the personnel's set `+0x1c`).
    pub(crate) fn pending(&self) -> &[u32] {
        let pending = &self.pending[..usize::from(self.pending_count)];
        assert!(pending.len() <= PENDING_MAX, "a bounded set");
        assert!(pending.windows(2).all(|w| w[0] < w[1]), "a set");
        pending
    }

    /// `FUN_00482425`'s insert into the set `+0x1c` (`FUN_00505007`): unit `id`, which no group
    /// took, kept once; only a load's restart takes any out (`crate::computer_restart`). In play
    /// [`World::pend`] calls it, which makes room.
    pub(crate) fn pend(&mut self, id: u32) {
        assert!(id != 0, "a unit id");
        let count = usize::from(self.pending_count);
        let at = self.pending[..count].partition_point(|held| *held < id);
        if self.pending[..count].get(at) == Some(&id) {
            return;
        }
        assert!(count < PENDING_MAX, "room for a unit no group took");
        self.pending.copy_within(at..count, at + 1);
        self.pending[at] = id;
        self.pending_count += 1;
        assert!(self.pending[..=count].windows(2).all(|w| w[0] < w[1]), "a set");
    }

    /// Keeps the pending units `kept` says.
    fn retain_pending(&mut self, mut kept: impl FnMut(u32) -> bool) {
        let count = usize::from(self.pending_count);
        let mut left = 0usize;
        for at in 0..count {
            let id = self.pending[at];
            if kept(id) {
                self.pending[left] = id;
                left += 1;
            }
        }
        self.pending[left..count].fill(0);
        self.pending_count = u16::try_from(left).expect("no more than before");
        assert!(left <= count, "none added");
        assert!(self.pending().iter().all(|id| *id != 0), "unit ids");
    }

    /// The set as a save holds it, in place of the one held.
    pub(crate) fn set_pending(&mut self, ids: impl Iterator<Item = u32>) {
        self.pending.fill(0);
        self.pending_count = 0;
        for id in ids.filter(|id| *id != 0) {
            self.pend(id);
        }
        assert!(usize::from(self.pending_count) <= PENDING_MAX, "a bounded set");
    }

    /// The next request's place in the personnel's list, which none made yet holds.
    pub(crate) fn request_counter(&self) -> u16 {
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
        assert!(usize::from(self.explore_count) <= EXPLORE_REQUESTS_MAX, "a bounded list");
        self.requests
    }

    /// How long ago, in requests made, `sequence` was given: the oldest has the largest age.
    pub(super) fn age(&self, sequence: u16) -> u16 {
        let age = self.requests.wrapping_sub(sequence);
        assert_eq!(age.wrapping_add(sequence), self.requests, "the counter's distance");
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
        age
    }

    /// Its fields as words, in the order the save and the checksum take them: the fixed ones,
    /// which [`Pool::further`] follows.
    pub(crate) fn words(&self) -> [u32; POOL_WORDS] {
        let mut words = [0u32; POOL_WORDS];
        words[0] = u32::from(self.count) | u32::from(self.requests) << 16;
        for ((class, id), pair) in
            self.entries.iter().zip(words[1..SUB_GROUPS_AT].chunks_exact_mut(2))
        {
            (pair[0], pair[1]) = (u32::from(*class), *id);
        }
        words[SUB_GROUPS_AT] = self.sub_groups;
        words[SUB_GROUPS_AT + 1] = u32::from(self.explore_count);
        let triples = words[SUB_GROUPS_AT + 2..].chunks_exact_mut(3);
        for (request, triple) in self.explore.iter().zip(triples) {
            triple.copy_from_slice(&request.words());
        }
        assert_eq!(words[0] & 0xffff, u32::from(self.count), "the count first");
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
        words
    }

    /// The units past the fixed words', class and id each, then the explorers' requests past
    /// them.
    pub(crate) fn further(&self) -> impl Iterator<Item = u32> + '_ {
        let units = self.entries().iter().skip(POOL_HEAD);
        const { assert!(POOL_WORDS > 2 * POOL_HEAD, "the others are in the fixed words") };
        assert!(units.len() <= POOL_MAX - POOL_HEAD, "a bounded pool");
        let requests = self.explore_requests().iter().skip(EXPLORE_HEAD);
        let units = units.flat_map(|(class, id)| [u32::from(*class), *id]);
        units.chain(requests.flat_map(ExploreRequest::words))
    }

    /// A pool from its words, the fixed and then the further ones; `None` for a count, an order
    /// or an entry no pool holds.
    pub(crate) fn read(next: &mut dyn FnMut() -> Option<u32>) -> Option<Pool> {
        let mut words = [0u32; POOL_WORDS];
        for word in &mut words {
            *word = next()?;
        }
        let count = u16::try_from(words[0] & 0xffff).expect("masked");
        let requests = u16::try_from(words[0] >> 16).expect("shifted");
        if usize::from(count) > POOL_MAX {
            return None;
        }
        let sub_groups = words[SUB_GROUPS_AT];
        let explore_count = u8::try_from(words[SUB_GROUPS_AT + 1]).ok()?;
        let mut pool = Pool { count, requests, sub_groups, explore_count, ..Pool::default() };
        let triples = words[SUB_GROUPS_AT + 2..].chunks_exact(3);
        for (request, triple) in pool.explore.iter_mut().zip(triples) {
            *request = ExploreRequest::from_words([triple[0], triple[1], triple[2]]);
        }
        let asked = usize::from(explore_count);
        if asked > EXPLORE_REQUESTS_MAX
            || pool.explore.iter().any(|r| r.class == 0 && r.unit != 0)
            || pool.explore[asked..].iter().any(|r| *r != ExploreRequest::default())
        {
            return None;
        }
        let pairs = words[1..SUB_GROUPS_AT].chunks_exact(2);
        for (entry, pair) in pool.entries.iter_mut().zip(pairs) {
            *entry = (u16::try_from(pair[0]).ok()?, pair[1]);
        }
        for entry in pool.entries[..usize::from(count)].iter_mut().skip(POOL_HEAD) {
            *entry = (u16::try_from(next()?).ok()?, next()?);
        }
        for request in pool.explore[..asked].iter_mut().skip(EXPLORE_HEAD) {
            *request = ExploreRequest::from_words([next()?, next()?, next()?]);
            if request.class == 0 && request.unit != 0 {
                return None;
            }
        }
        let held = &pool.entries[..usize::from(count)];
        let sorted = held.windows(2).all(|w| w[0].0 <= w[1].0);
        let empty_after = pool.entries[usize::from(count)..].iter().all(|e| *e == (0, 0));
        if !sorted || !empty_after || held.iter().any(|(_, id)| *id == 0) {
            return None;
        }
        assert_eq!(pool.words(), words, "the same words back");
        assert!(usize::from(pool.count) <= POOL_MAX, "a bounded pool");
        Some(pool)
    }
}

impl Pool {
    /// The exploration manager's requests, oldest first.
    pub(crate) fn explore_requests(&self) -> &[ExploreRequest] {
        assert!(usize::from(self.explore_count) <= EXPLORE_REQUESTS_MAX, "a bounded list");
        assert!(usize::from(self.count) <= POOL_MAX, "a bounded pool");
        &self.explore[..usize::from(self.explore_count)]
    }

    /// Adds `request`, after the others. Returns whether there was room.
    pub(crate) fn ask_explorer(&mut self, request: ExploreRequest) -> bool {
        let count = usize::from(self.explore_count);
        if count >= EXPLORE_REQUESTS_MAX {
            return false;
        }
        assert!(request.class != 0, "a class asked for");
        self.explore[count] = request;
        self.explore_count += 1;
        assert_eq!(self.explore_requests().last(), Some(&request), "the last");
        true
    }

    /// Erases the exploration manager's request `at` (`PointerVectorErase_005a5486`).
    pub(crate) fn erase_explore_request(&mut self, at: usize) {
        let count = usize::from(self.explore_count);
        assert!(at < count, "a request");
        self.explore.copy_within(at + 1..count, at);
        self.explore[count - 1] = ExploreRequest::default();
        self.explore_count -= 1;
        assert!(self.explore_requests().len() + 1 == count, "one fewer");
    }

    /// The oldest of the exploration manager's requests that passes `test` and was made before
    /// `sequence`, every one with none: its place.
    fn explore_before(
        &self,
        sequence: Option<u16>,
        test: impl Fn(&ExploreRequest) -> bool,
    ) -> Option<usize> {
        let older =
            |r: &ExploreRequest| sequence.is_none_or(|s| self.age(r.sequence) > self.age(s));
        let found = self.explore_requests().iter().position(|r| older(r) && test(r));
        assert!(found.is_none_or(|at| at < usize::from(self.explore_count)), "a request");
        assert!(found.is_none_or(|at| test(&self.explore[at])), "one that passes");
        found
    }

    /// The oldest of those requests past its time at `now` with its slot still open, made before
    /// `sequence`: its slot is closed, and the class it asked for is returned
    /// (`CloseUnfilledSlots` 0048199a's erase).
    pub(super) fn lapse_explorer(&mut self, sequence: Option<u16>, now: u32) -> Option<u16> {
        let lapsed = |r: &ExploreRequest| r.class != 0 && r.unit == 0 && now >= r.until_ms;
        let at = self.explore_before(sequence, lapsed)?;
        let class = core::mem::take(&mut self.explore[at].class);
        assert!(class != 0, "it asked for one");
        assert!(self.explore[at].unit == 0, "its slot was open");
        Some(class)
    }

    /// `ReleaseUnit_0048206e` over those requests: the slots `id` fills are erased. Returns
    /// whether it filled one.
    fn release_explorer(&mut self, id: u32) -> bool {
        assert!(id != 0, "a unit id");
        let mut released = false;
        for request in self.explore.iter_mut().filter(|r| r.unit == id) {
            (request.class, request.unit) = (0, 0);
            released = true;
        }
        assert!(self.explore.iter().all(|r| r.unit != id), "gone from each");
        released
    }

    /// `ReplaceUnit_00482344` over those requests: the slot `old` fills holds `new`.
    fn replace_explorer(&mut self, old: u32, new: u32) -> bool {
        assert_ne!(old, new, "a replacement is another unit");
        assert!(old != 0 && new != 0, "unit ids");
        let mut replaced = false;
        for request in self.explore.iter_mut().filter(|r| r.unit == old) {
            request.unit = new;
            replaced = true;
        }
        replaced
    }
}

/// `FUN_0048166a` for a class slot: `sub`'s last open slot of `class` takes unit `id`.
/// Returns whether one did.
pub(super) fn take_into(sub: &mut SubGroup, class: u16, id: u32) -> bool {
    let last = sub.slots.iter_mut().rev().find(|s| s.unit == 0 && s.class == class);
    let Some(slot) = last else { return false };
    *slot = Slot::filled(id);
    assert!(sub.requested, "a request's slot");
    assert!(sub.held().any(|held| held == id), "held by the request");
    true
}

/// `IsMobileMilitaryUnit_004707d8`: a unit of a class that fights and moves, with stats
/// (`+0x34`), hit points (`+0x3c`), no follower in a chain (`+0x1cc`), held by nobody (`+0x341`),
/// and a top speed above zero (`GetMaxSpeed_0046123f`). Nothing asks where it stands: an
/// airplane parked in its Airport, or a unit garrisoned or carried, is mobile too, so one
/// trained into an Airport joins the pool as any other does.
pub(super) fn mobile_military(world: &World<'_>, unit: &crate::units::Unit) -> bool {
    let class = world.class_of(unit);
    let mobile = !world.held_by_computer(unit.owner, unit.id)
        && super::respond::combat_class(class, unit.class)
        && unit.hit_points > 0
        && world.top_speed_of(unit) > 0.0;
    assert!(!mobile || class.maximum_velocity > 0.0, "a class that moves");
    assert!(!mobile || unit.hit_points > 0, "alive");
    mobile
}

/// Whether `id` may join a scenario's group (005ab8be): `player`'s own, alive, a mobile fighter.
pub(crate) fn mobile_fighter(world: &World<'_>, player: u8, id: u32) -> bool {
    let unit = world.unit(id).filter(|u| u.alive && u.owner == player);
    let fights = unit.is_some_and(|u| mobile_military(world, u));
    assert!(player != 0, "a computer player's");
    assert!(!fights || world.unit(id).is_some_and(|u| u.hit_points > 0), "a living unit");
    fights
}

impl World<'_> {
    /// `FUN_00505007`: `player`'s unit `id` into its personnel's set of units no group took
    /// ([`Pool::pend`]). A full set first drops the units no longer alive **[port]**: the
    /// original keeps them, and the restart after a load, the set's one reader, passes them over
    /// (`FUN_00482520`).
    pub(crate) fn pend(&mut self, player: u8, id: u32) {
        let slot = usize::from(player);
        assert!(slot < crate::world::PLAYER_COUNT_MAX, "a player slot");
        if self.personnel[slot].pending().len() == PENDING_MAX {
            let mut pool = self.personnel[slot];
            pool.retain_pending(|held| self.unit(held).is_some_and(|unit| unit.alive));
            self.personnel[slot] = pool;
        }
        self.personnel[slot].pend(id);
        assert!(self.personnel[slot].pending_count > 0, "it is there");
    }

    /// The unit at `index`, just made (the computer player's slot 48, 0043f702, after
    /// `ChooseRally`): the combat manager's `FUN_00471f29`. With the AI active and outside a
    /// load, a mobile fighter (`IsMobileMilitaryUnit_004707d8`) that is no half of a swap
    /// queued this tick (`AttackPairRelation_00546478`, which `FUN_00483114` answers at the
    /// tick's end) goes to `AddNewUnitToPool`. Returns whether it was handed on.
    pub(crate) fn personnel_gained(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let owner = usize::from(unit.owner);
        if !self.computer_state.started || self.computer_state.players[owner].is_none() {
            return false;
        }
        if !self.ai_toggle(unit.owner, crate::world::AI_ACTIVE) || !mobile_military(self, &unit) {
            return false;
        }
        let swapped =
            self.unit_swaps.pairs().iter().any(|(old, new)| *old == unit.id || *new == unit.id);
        if swapped {
            return false;
        }
        let _ = self.add_to_personnel(unit.owner, unit.id);
        assert!(unit.owner != 0, "the world has no personnel");
        assert!(unit.alive, "a unit just made");
        true
    }

    /// `FUN_00483a4d`: unit `id` goes back to `player`'s personnel when the player is still in,
    /// and it is still the player's, alive or dead, and not held: a transport with passengers is
    /// sent to let them out first (`ChooseIdlePlacement_00483d97`), and held. Returns whether it
    /// was handed on.
    /// It offers the unit to the requests and pools it as `AddNewUnitToPool` does, but leaves its
    /// flight time as it is (00483a4d writes no `u+0x28c`), so an airplane back from a group
    /// keeps the time it has left. One made anew this tick goes back as the old unit it stands
    /// for, whose class is asked (00483a4d and 00482aba read the old unit, hit points or not):
    /// the swaps put it under its own ([`World::replace_in_personnel`]).
    pub(crate) fn return_to_personnel(&mut self, player: u8, id: u32) -> bool {
        let out = self.player(player).is_none() || self.out(player);
        // A transport with somebody aboard is first sent to let them out, which holds it
        // (`computer::idle_placement`).
        if !out {
            self.place_idle_transport(id);
        }
        let held = self.held_by_computer(player, id);
        let theirs = self.unit(id).is_some_and(|u| u.owner == player);
        if out || held || !theirs {
            return false;
        }
        let class = self.unit_swaps.class_before(id);
        self.pool(player, (id, class), false);
        assert!(theirs && !held, "the player's own, not held");
        assert!(player != 0, "the world has no personnel");
        true
    }

    /// `AddNewUnitToPool` (00483c59): unit `id` is offered to `player`'s requests, and joins
    /// the pool when none takes it, its flight time refilled from its kind's (stats `+0x130`
    /// into `u+0x28c`). Returns whether a request took it.
    pub(crate) fn add_to_personnel(&mut self, player: u8, id: u32) -> bool {
        self.pool(player, (id, None), true)
    }

    /// Unit `id` offered to `player`'s requests (`FUN_00482aba`), else pooled, its flight time
    /// refilled first when `refill` (00483c59 does, 00483a4d does not); then the area groups'
    /// look at it (`FUN_00482425`). `class` is the class to offer it as when not its own. Returns
    /// whether a request took it.
    fn pool(&mut self, player: u8, (id, class): (u32, Option<u16>), refill: bool) -> bool {
        let Some(index) = self.index_of(id) else { return false };
        let class = class.unwrap_or(self.units[crate::map::index(index)].class);
        let taken = offer(self, player, class, id);
        if !taken {
            if refill {
                let flight = self.kind(player, class).flight_milliseconds;
                self.units[crate::map::index(index)].flight_milliseconds = flight;
            }
            self.personnel[usize::from(player)].insert(class, id);
        }
        // Taken or pooled, it guards its area until an attack's rally takes it in.
        let _ = super::area_groups::place(self, player, id);
        assert!(id != 0, "a unit id");
        assert!(player != 0, "the world has no personnel");
        taken
    }

    /// `RemoveUnit_00483ccb`'s first step: unit `id` of `class` leaves `player`'s pool, its
    /// first entry alone, or, not there, every request that holds it ([`release_requests`]);
    /// and then, no transport kind, its area group (`FUN_004717e1`). Returns whether the pool
    /// had it.
    pub(crate) fn remove_from_personnel(&mut self, player: u8, class: u16, id: u32) -> bool {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(player != 0, "the world has no personnel");
        let pool = &mut self.personnel[usize::from(player)];
        let pooled = pool.remove(class, id);
        let left = pooled || release_requests(self, player, id);
        if left && !TRANSPORT_KINDS.contains(&self.kind(player, class).unit_class) {
            super::groups::leave_area(self, player, id);
        }
        pooled
    }

    /// The last walk of `Update_0048294d`, every 30 s: each of `player`'s pooled units with
    /// somebody aboard, from the last, gets a place to let them out
    /// (`ChooseIdlePlacement_00483d97`); one held then (by it, or already) leaves the pool
    /// (`RemoveUnit_00483ccb`). Returns how many left.
    pub(crate) fn place_pooled_transports(&mut self, player: u8) -> u32 {
        let slot = usize::from(player);
        let pool = self.personnel[slot];
        let mut placed = 0;
        for &(class, id) in pool.entries().iter().rev() {
            if self.unit(id).is_none_or(|u| u.owner != player) || self.aboard(id).0 == 0 {
                continue;
            }
            self.place_idle_transport(id);
            if self.held_by_computer(player, id) {
                self.personnel[slot].remove(class, id);
                placed += 1;
            }
        }
        assert!(placed <= u32::from(pool.count), "each entry once");
        assert!(player != 0, "the world has no personnel");
        placed
    }

    /// The fill's look-up (`FUN_0048260c`): `player`'s first pool unit of `class`, taken out of
    /// the pool, whatever else holds it: one pooled twice fills two slots, of one request or of two
    /// (0048166a asks only for an open slot of its class). Nor does it ask whether the unit lives:
    /// `notes/computer_players.md` 1.6, "A dead unit in the pool".
    pub(crate) fn take_from_personnel(&mut self, player: u8, class: u16) -> Option<u32> {
        let slot = usize::from(player);
        assert!(player != 0, "the world has no personnel");
        let (at, id) = self.personnel[slot].first(class)?;
        self.personnel[slot].erase(at);
        assert!(id != 0, "a unit id");
        Some(id)
    }

    /// The fill of a slot made for unit `id` at hand (0048260c's walk of the whole pool), whose
    /// slot `sub` holds filled already: every entry of the unit's, in the pool's order, is
    /// offered to the request (0048166a) and erased when it takes it. The first fills the slot made
    /// for the unit; a unit pooled twice goes on to the last open slot of its class. The walk
    /// answers what its last offer did: when that one was refused, or nobody pooled the unit, the
    /// other requests let it go (0048375a), and in the second case alone the area groups look
    /// at it (`FUN_00482425`, after a fill).
    pub(crate) fn take_at_hand(&mut self, player: u8, sub: &mut SubGroup, id: u32) {
        let slot = usize::from(player);
        let (mut offered, mut taken) = (0usize, false);
        let mut at = 0usize;
        for _ in 0..POOL_MAX {
            let Some(entry) = self.personnel[slot].entries().get(at).copied() else { break };
            if entry.1 != id {
                at += 1;
                continue;
            }
            taken = offered == 0 || take_into(sub, entry.0, id);
            offered += 1;
            if taken {
                self.personnel[slot].erase(at);
            } else {
                at += 1;
            }
        }
        if !taken {
            let _ = release_requests(self, player, id);
        }
        if offered == 0 {
            let _ = super::area_groups::place(self, player, id);
        }
        assert!(sub.view().holds(id), "in the slot made for it");
        assert!(taken || offered != 1, "the first offer is never refused");
    }
}

/// The container kinds a transport's unload applies to (`IsTransportContainerKind_00404b37`:
/// unit classes 0x10 to 0x12 and 0x1d), whose units `FUN_00482a7a` refuses.
pub(super) const TRANSPORT_KINDS: [i32; 4] = [0x10, 0x11, 0x12, 0x1d];

/// One half of a swap as `FUN_00483114` reads it: the unit's class and owner (`+0x2c`,
/// `+0x18`), the old unit dead but still in the table at the tick's end.
#[derive(Clone, Copy)]
struct Half {
    id: u32,
    class: u16,
    owner: u8,
}

impl World<'_> {
    /// `FUN_00483114` for `player`, from the computer player's slot 39
    /// (`EEComputerPlayer::ReplaceUnitsInGroups` 0043d7cc → `FUN_004716d1`) at the tick's
    /// swaps (`crate::unit_swaps`), each step walking the pairs from the back and taking only
    /// a pair whose old unit's class fights (`IsCombatUnitClass_00470823`) and whose old or new
    /// unit is the player's:
    ///
    /// 1. With anyone pooled: the new unit leaves the pool (it may have joined as it was made),
    ///    and an old unit pooled is replaced by the new, at its class's upper bound.
    /// 2. Each request in the order made: the new unit leaves it (`ReleaseUnit_0048206e`; then,
    ///    not a transport kind, the area groups let it go, `FUN_004717e1`), and the old unit's
    ///    slot takes the new (`ReplaceUnit_00482344`).
    /// 3. A new unit of the player's whose class fights, gained from another player (a
    ///    conversion) and of no citizen's or fishing boat's class, is gained
    ///    (`AddNewUnitToPool`) unless an attack group of its type stands near, which takes it
    ///    (`AnyAttackGroupMatchesMobileUnit_0046f4c1` → 00450dc2 → 00453cf1, `computer::claim`).
    ///
    /// A unit made anew in its own slot (`World::rebuild_as_new`) no longer answers to its old
    /// id here: step 2 was done as it was made ([`World::followed_by_rebuilt`]), and step 1 is
    /// done here, since a request made in between must not find it under its new class: two made
    /// anew into one class stand the last pair's first, behind whatever else of the class was
    /// pooled by then (mixed game 5027). And
    /// step 3 reads the old owner as the pair was queued (`UnitSwaps::owner_of`), not from the
    /// id's top byte: a unit given away outside a tick keeps the id its maker gave it, and read
    /// as won it would be pooled besides the place it already has.
    ///
    /// Returns how many units it handed on in step 3.
    pub(crate) fn replace_in_personnel(&mut self, player: u8, pairs: &[(u32, u32)]) -> u32 {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let both = |world: &World<'_>, (old, new): (u32, u32)| {
            let half = |id: u32| {
                let unit = world.units[crate::map::index(world.index_of(id)?)];
                Some(Half { id, class: unit.class, owner: unit.owner })
            };
            Some((half(old)?, half(new)?))
        };
        // Steps 1 and 2 look at a pair whose old unit's class fights (`FUN_00470823`) and
        // either half of which is the player's.
        let halves = |world: &World<'_>, pair: (u32, u32)| {
            let (old, new) = both(world, pair)?;
            let fights = super::respond::combat_class(world.kind(old.owner, old.class), old.class);
            (fights && (old.owner == player || new.owner == player)).then_some((old, new))
        };
        let slot = usize::from(player);
        if self.personnel[slot].count > 0 {
            for &pair in pairs.iter().rev() {
                // A unit made anew stands in its old one's entry, under the old class; here
                // each goes to its own class, from the last pair.
                if self.index_of(pair.0).is_none() {
                    let Some(made) = self.unit(pair.1).map(|unit| (unit.class, unit.id)) else {
                        continue;
                    };
                    let pool = &mut self.personnel[slot];
                    if pool.remove(made.0, made.1) {
                        pool.insert(made.0, made.1);
                    }
                    continue;
                }
                let Some((old, new)) = halves(self, pair) else { continue };
                let pool = &mut self.personnel[slot];
                pool.remove(new.class, new.id);
                if pool.remove(old.class, old.id) {
                    pool.insert(new.class, new.id);
                }
            }
        }
        let (requests, count) = requests_in_order(self, player);
        for &(group, at) in &requests[..count] {
            for &pair in pairs.iter().rev() {
                let Some((old, new)) = halves(self, pair) else { continue };
                let released = self.groups.edit((player, group, at), |sub| {
                    let released = release_held(sub, new.id);
                    replace_held(&mut sub.slots, old.id, new.id);
                    released
                });
                let kind = self.kind(new.owner, new.class).unit_class;
                if released && !TRANSPORT_KINDS.contains(&kind) {
                    super::groups::leave_area(self, player, new.id);
                }
            }
        }
        // The explorers' requests among them **[port: after the sub-groups', which differs for
        // no pair: a unit fills one request]**.
        for &pair in pairs.iter().rev() {
            let Some((old, new)) = halves(self, pair) else { continue };
            let pool = &mut self.personnel[slot];
            let released = pool.release_explorer(new.id);
            pool.replace_explorer(old.id, new.id);
            let kind = self.kind(new.owner, new.class).unit_class;
            if released && !TRANSPORT_KINDS.contains(&kind) {
                super::groups::leave_area(self, player, new.id);
            }
        }
        let mut gained = 0;
        // Step 3 asks only of the new unit: its class (no citizen's or fishing boat's), its
        // owner and whether its class fights (004835c9..004836d5).
        for &(old, new) in pairs.iter().rev() {
            let queued = self.unit_swaps.owner_of(old).map_or(old >> 24, u32::from);
            let before = self.unit(old).map_or(queued, |unit| u32::from(unit.owner));
            let Some(unit) = self.unit(new) else { continue };
            let new = Half { id: new, class: unit.class, owner: unit.owner };
            let class = self.kind(new.owner, new.class);
            let citizen = [6, crate::units::FISHING_BOAT_CLASS].contains(&class.unit_class);
            let fights = super::respond::combat_class(class, new.class);
            let won = new.owner == player && before != u32::from(new.owner);
            // An attack group of its type standing near takes it first (`FUN_0046f4c1`).
            if won && !citizen && fights && !super::claim::claim(self, player, new.id) {
                self.add_to_personnel(player, new.id);
                gained += 1;
            }
        }
        assert!(gained as usize <= pairs.len(), "each pair once at most");
        assert!(usize::from(self.personnel[slot].count) <= POOL_MAX, "a bounded pool");
        gained
    }
}

impl World<'_> {
    /// Unit `index` was made anew from `old` for its own player (a tech's conversion of its
    /// class, a gate's part): what a computer player's combat manager holds of the old unit
    /// goes on with the new one. The old unit's kill takes it out of nothing, being half of a
    /// queued swap of one owner (`CombatHookOnUnitAttacked` 00471f8e asks
    /// `AttackPairRelation_00546478`), and the swaps then put the new unit in its place:
    /// `RemapUnitPointers_004514de` → `RemapUnitPointer_004570a3` → 0045edac in each group's
    /// sub-groups, the member keeping its state, its target and its personality
    /// (0046136f stores the pointer alone); one record a group, the last of the newest
    /// sub-group holding it (both walks go from the back and stop at the first found, 0045ede3
    /// and 004570a3), and `EECPPersonnel::ReplaceUnits_00483114`'s first
    /// two steps in the pool and the requests, for a class that fights (00470823).
    ///
    /// **[port: at once rather than at the tick's end, since the port's old id finds nothing
    /// from here on and a group updating in between would drop the member; such a
    /// group passes over the member and gives it no orders, as the original does for the old,
    /// dead unit (`super::groups`' `made_anew`).]**
    ///
    /// The new unit is put where the old one was and nowhere else: its id is new, so nothing
    /// names it yet; its registration at the tick's end (`World::rebuilt_added`) asks the unit
    /// manager alone; and the pool takes no half of a queued swap (`World::personnel_gained`).
    /// A unit listed twice ([`Pool::remove`]) has one record replaced, as in
    /// the original; the other names a unit that is gone.
    ///
    /// Returns how many places named the old unit.
    pub(crate) fn followed_by_rebuilt(&mut self, old: &crate::units::Unit, index: u32) -> u32 {
        let new = self.units[crate::map::index(index)];
        assert!(new.id != old.id && new.id != 0, "a new unit");
        assert_eq!(new.owner, old.owner, "its own player's");
        let slot = usize::from(old.owner);
        if self.computer_state.players[slot].is_none() {
            return 0;
        }
        let fights = super::respond::combat_class(self.kind(old.owner, old.class), old.class);
        let mut places = 0;
        let pool = &mut self.personnel[slot];
        // Under the old class until the tick's end: an epoch's attack asks for its units while
        // the epoch's units are being made anew, and trains them rather than find those (sea
        // game 838, tick 10,657).
        places += u32::from(fights && pool.rename(old.id, new.id));
        places += u32::from(fights && pool.replace_explorer(old.id, new.id));
        let player = old.owner;
        for group in 0..GROUPS_MAX {
            if self.groups.group(player, group).mission.is_none() {
                continue;
            }
            let (order, count) = self.groups.vector(player, group);
            for at in order[..count].iter().rev() {
                let members = self.groups.members_mut((player, group, *at));
                assert!(members.iter().all(|m| m.id != new.id), "no member yet");
                if let Some(member) = members.iter_mut().rev().find(|m| m.id == old.id) {
                    member.id = new.id;
                    places += 1;
                    break;
                }
            }
            let taken = self.groups.group(player, group).places.iter();
            for at in taken.filter(|_| fights) {
                let slots = self.groups.slots_mut((player, group, at));
                places += u32::from(replace_held(slots, old.id, new.id));
            }
        }
        assert!(places <= 2 + 2 * u32::try_from(KEPT_MAX).expect("few"), "bounded");
        places
    }
}

/// `player`'s requests in the order they were made (the personnel's list `+0x14`): each
/// sub-group holding one, oldest first.
pub(super) fn requests_in_order(
    world: &World<'_>,
    player: u8,
) -> ([(usize, usize); KEPT_MAX], usize) {
    let pool = &world.personnel[usize::from(player)];
    let mut found = [(0u16, 0usize, 0usize); KEPT_MAX];
    let mut count = 0;
    for ((slot, at), sub) in world.groups.views(player).filter(|(_, sub)| sub.requested) {
        found[count] = (pool.age(sub.sequence), slot, at);
        count += 1;
    }
    // The oldest has the largest age.
    found[..count].sort_unstable_by_key(|f| core::cmp::Reverse(f.0));
    let mut ordered = [(0usize, 0usize); KEPT_MAX];
    for (place, (_, slot, at)) in ordered.iter_mut().zip(&found[..count]) {
        *place = (*slot, *at);
    }
    assert!(count <= KEPT_MAX, "a request a sub-group");
    assert!(found[..count].windows(2).all(|w| w[0].0 >= w[1].0), "oldest first");
    (ordered, count)
}

/// `RemoveEmptySlotsOfClass` (004825c6): `player`'s requests in the order they were made, each
/// losing its open slots of `class` from the back (00481b26), until `count` are gone. Returns how
/// many went. The explorers' requests are among them (`Pool::explore_requests`).
pub(super) fn remove_empty_slots(world: &mut World<'_>, player: u8, class: u16, count: u32) -> u32 {
    let (ordered, requests) = requests_in_order(world, player);
    let mut left = count;
    for (slot, at) in &ordered[..requests] {
        let place = (player, *slot, *at);
        let sequence = world.groups.view(place).sequence;
        left -= remove_explorers(world, player, (class, left), Some(sequence));
        // The walk of the list ends once `count` are gone (004825e1).
        let asked = left > 0;
        // One left with no slot disbands at its sub-group's next update (condition 1021).
        if asked && world.groups.view(place).open().any(|open| open == class) {
            world.groups.edit(place, |sub| {
                for slot in (0..sub.slots.len()).rev() {
                    if left > 0 && sub.slots[slot].unit == 0 && sub.slots[slot].class == class {
                        sub.slots.remove(slot);
                        left -= 1;
                    }
                }
            });
        }
        // Its share is worked out again whether or not a slot went (00481bb5), and is 0 of no
        // slots.
        let bare = world.groups.view(place).slots.is_empty();
        let head = world.groups.head_mut(place).expect("a request listed");
        let settled = if bare { Emptied::Filled } else { Emptied::Closed };
        if asked && head.emptied == settled {
            head.emptied = Emptied::Unfilled;
        }
    }
    left -= remove_explorers(world, player, (class, left), None);
    assert!(left <= count, "no more than asked");
    count - left
}

/// [`remove_empty_slots`] over the explorers' requests made before `sequence`. Returns how many
/// went.
fn remove_explorers(
    world: &mut World<'_>,
    player: u8,
    (class, count): (u16, u32),
    sequence: Option<u16>,
) -> u32 {
    let pool = &mut world.personnel[usize::from(player)];
    let mut gone = 0;
    for _ in 0..EXPLORE_REQUESTS_MAX {
        let Some(at) = pool.explore_before(sequence, |r| r.open(class)) else { break };
        if gone == count {
            break;
        }
        pool.explore[at].class = 0;
        gone += 1;
    }
    assert!(gone <= count, "no more than asked");
    assert!(class != 0, "a class");
    gone
}

/// `ReleaseUnitFromPersonnelRequests_0048375a`: every request of `player`'s, the explorers' among
/// them, lets unit `id` go, one slot each. Returns whether one held it. A request left with no
/// slot stands until its sub-group's next update disbands it (condition 1021).
pub(super) fn release_requests(world: &mut World<'_>, player: u8, id: u32) -> bool {
    let mut released = world.personnel[usize::from(player)].release_explorer(id);
    for slot in 0..GROUPS_MAX {
        for at in world.groups.group(player, slot).places.iter() {
            if world.groups.view((player, slot, at)).holds(id) {
                released |= world.groups.edit((player, slot, at), |sub| release_held(sub, id));
                let point = world.groups.view((player, slot, at)).point;
                world.groups.note_lost((player, slot, at), (id, false), point);
            }
        }
    }
    assert!(player != 0, "the world has no personnel");
    assert!(id != 0, "a unit");
    released
}

/// `ReleaseUnit_0048206e`: unit `id` leaves `sub`'s request, the first slot holding it
/// erased and no other: a unit pooled twice may be held twice ([`Pool::remove`]). Returns whether
/// it held it.
pub(super) fn release_held(sub: &mut SubGroup, id: u32) -> bool {
    assert!(id != 0, "a unit");
    let Some(at) = sub.slots.iter().position(|s| s.unit == id) else { return false };
    let released = sub.slots.remove(at);
    assert_eq!(released.unit, id, "the one asked for");
    // Of no slots left the share is 1.0 (004820e3), not the 0 of 00484d5a; of any, the count over
    // them.
    sub.emptied = if sub.slots.is_empty() { Emptied::Filled } else { Emptied::Unfilled };
    true
}

/// `ReplaceUnit_00482344`: the first of a request's `slots` holding `old` holds `new`.
/// Returns whether one did.
fn replace_held(slots: &mut [Slot], old: u32, new: u32) -> bool {
    assert_ne!(old, new, "a replacement is another unit");
    assert!(old != 0 && new != 0, "units");
    let Some(slot) = slots.iter_mut().find(|s| s.unit == old) else { return false };
    slot.unit = new;
    true
}

/// `FUN_00482aba`: `player`'s requests in the order they were made, each whose share is not 1.0
/// (one that a load left counting too many is passed over with a slot open, `Head::surplus`),
/// offered unit `id` of `class` until one with an open slot of the class takes it.
fn offer(world: &mut World<'_>, player: u8, class: u16, id: u32) -> bool {
    let pool = &world.personnel[usize::from(player)];
    let mut oldest: Option<(u16, usize, usize)> = None;
    let asking =
        |sub: &View<'_>| sub.requested && sub.open().any(|c| c == class) && !sub.share_is_whole();
    for ((slot, at), sub) in world.groups.views(player).filter(|(_, sub)| asking(sub)) {
        let age = pool.age(sub.sequence);
        if oldest.is_none_or(|(a, _, _)| age > a) {
            oldest = Some((age, slot, at));
        }
    }
    // An explorer's request made before that one takes it first.
    let sequence = oldest.map(|(_, slot, at)| world.groups.view((player, slot, at)).sequence);
    if let Some(at) = pool.explore_before(sequence, |r| r.open(class)) {
        world.personnel[usize::from(player)].explore[at].unit = id;
        return true;
    }
    let Some((_, slot, at)) = oldest else { return false };
    let taken = world.groups.edit((player, slot, at), |sub| take_into(sub, class, id));
    assert!(taken, "an open slot of the class");
    assert!(slot < GROUPS_MAX && at < SUBS, "a sub-group");
    taken
}

#[cfg(test)]
mod tests {
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use super::{PENDING_MAX, POOL_HEAD, POOL_MAX, POOL_WORDS, Pool};
    use crate::computer::groups::{GATHER, Head, Member, Mission, Slot, SubGroup};
    use crate::computer::intelligence::LAND;
    use crate::world::World;
    use crate::world::tests::Fixture;
    extern crate std;
    use std::vec;

    /// A unit pooled twice: offered twice with nothing asked for, it has two entries; its loss
    /// erases the first alone; a fill is given it twice; and a load keeps its first entry
    /// alone (0048379f).
    #[test]
    fn a_unit_can_be_pooled_twice() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        let twice = |world: &mut World<'_>| {
            assert!(!world.add_to_personnel(1, id), "pooled");
            assert!(!world.add_to_personnel(1, id), "and again");
        };
        twice(&mut world);
        assert_eq!(world.personnel[1].entries(), &[(1, id), (1, id)]);
        assert!(world.remove_from_personnel(1, 1, id), "the first entry");
        assert_eq!(world.personnel[1].entries(), &[(1, id)], "one stays");
        assert!(world.remove_from_personnel(1, 1, id), "the second");
        twice(&mut world);
        assert_eq!(world.take_from_personnel(1, 1), Some(id), "the first fill");
        assert_eq!(world.take_from_personnel(1, 1), Some(id), "and the second");
        assert!(world.personnel[1].entries().is_empty(), "both entries gone");
        let saved = [[1, id], [1, 9], [1, id], [2, 9]];
        let loaded = Pool::loaded(saved.into_iter(), 1);
        assert_eq!(loaded.entries(), &[(1, id), (1, 9)], "each unit once");
    }

    /// A soldier the load strands leaves its request and its sub-group in the kill, before its
    /// player has its seat (00471f8e, let through by 0052e7c8's `+0xba3`), as one killed in play
    /// does: NeoEE's rally, 16 ticks into a user's save of tick 248,585, takes the living alone.
    #[test]
    fn a_stranded_soldier_leaves_its_request_and_its_group() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let ids: [u32; 4] =
            core::array::from_fn(|at| world.spawn(1, 1, 4.5 + at as f32, 7.5, None).unwrap());
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        world.groups.put((1, 0, LAND), &SubGroup::asking(Head::EMPTY, &ids[..2], &[]));
        world.groups.group_mut(1, 1).mission = Some(Mission::Attack);
        world.groups.put((1, 1, LAND), &SubGroup::manned(Head::EMPTY, &ids[2..]));
        for id in [ids[0], ids[2]] {
            assert!(world.computer_state.players[1].is_none(), "no seat yet");
            assert!(world.strand_loaded(id, true), "killed");
        }
        assert!(world.groups.view((1, 0, LAND)).held().eq([ids[1]]), "out of its request");
        let sub = world.groups.view((1, 1, LAND));
        assert!(sub.members.iter().map(|m| m.id).eq([ids[3]]), "out of its sub-group");
    }

    /// A soldier pooled twice leaves one entry behind when it dies (00483ccb), stranded or in play,
    /// and stays pooled, dead: it counts at hand, fills an open slot (0048260c, 0048166a), is
    /// handed back like any other (00483a4d) and joins the group of the area where it fell
    /// (00450e07). One pooled once leaves the pool in its kill.
    #[test]
    fn a_soldier_pooled_twice_stays_dead_in_the_personnel() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 2;
        let mut world = fixture.world(3);
        world.analyze_map();
        let ids = [26.5, 27.5].map(|x| world.spawn(1, 1, x, 32.5, None).unwrap());
        for id in [ids[0], ids[0], ids[1]] {
            world.personnel[1].insert(1, id);
        }
        assert!(world.strand_loaded(ids[0], true), "killed");
        assert!(!world.unit(ids[0]).unwrap().alive, "dead");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[0]), (1, ids[1])], "one entry");
        let mut at_hand = super::super::at_hand::AtHand::of(&world, 1);
        assert!(at_hand.take(1) && at_hand.take(1) && !at_hand.take(1), "two at hand");
        assert_eq!(world.take_from_personnel(1, 1), Some(ids[0]), "the first, dead");
        assert!(world.return_to_personnel(1, ids[0]), "handed on");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[1]), (1, ids[0])], "pooled again");
        assert!(super::super::area_groups::place_pooled(&mut world, 1, ids[0]), "a guard");
        assert!(crate::computer::groups::guards_area(&world, 1, ids[0]), "of its area");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        let index = world.index_of(ids[1]).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert_eq!(world.personnel[1].entries(), &[(1, ids[0])], "one killed in play is out");
    }

    /// The fill of a slot made for a unit at hand walks the whole pool (0048260c): a unit pooled
    /// twice fills that slot and then the last open one of its class; with none open the second
    /// entry stays and the unit's other requests let it go (0048375a); one pooled once, or not at
    /// all, fills its own slot alone.
    #[test]
    fn a_unit_at_hand_pooled_twice_fills_two_slots() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let ids = [6.5, 7.5].map(|x| world.spawn(1, 1, x, 7.5, None).unwrap());
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        let mut fill = |open: &[u16], entries: &[u32]| {
            while let Some(at) = world.personnel[1].first(1) {
                world.personnel[1].erase(at.0);
            }
            for id in entries {
                world.personnel[1].insert(1, *id);
            }
            // Another request holds it too.
            world.groups.put((1, 0, LAND), &SubGroup::asking(Head::EMPTY, &[ids[0]], &[]));
            let mut sub = SubGroup::asking(Head::EMPTY, &[ids[0]], open);
            world.take_at_hand(1, &mut sub, ids[0]);
            let slots: vec::Vec<u32> = sub.slots.iter().map(|s| s.unit).collect();
            let pooled = world.personnel[1].entries().iter().map(|e| e.1).collect();
            (slots, pooled, world.groups.view((1, 0, LAND)).holds(ids[0]))
        };
        let [a, b] = ids;
        assert_eq!(fill(&[1, 1, 3], &[a, b, a]), (vec![0, a, 0, a], vec![b], true));
        assert_eq!(fill(&[3], &[a, b, a]), (vec![0, a], vec![b, a], false), "refused");
        assert_eq!(fill(&[1], &[b, a]), (vec![0, a], vec![b], true), "pooled once");
        assert_eq!(fill(&[1], &[b]), (vec![0, a], vec![b], false), "not pooled");
    }

    /// A request whose count a load left one too high (`Head::surplus`) is full with one slot open
    /// (00459aad) and passed over by the offers (00482aba); its loss of a unit works the share out
    /// again, under 1.0, so it is offered units, and with no slot open it is past full, which is
    /// not 1.0 either.
    #[test]
    fn a_request_that_counts_too_many_is_full_with_a_slot_open() {
        use crate::computer::groups::request_filled;
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let ids: [u32; 4] =
            core::array::from_fn(|at| world.spawn(1, 1, 4.5 + at as f32, 7.5, None).unwrap());
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        let sub = SubGroup::asking(Head { surplus: 1, ..Head::EMPTY }, &ids[..2], &[1]);
        world.groups.put((1, 0, LAND), &sub);
        assert!(request_filled(&world.groups.view((1, 0, LAND))), "three counted of three");
        assert!(!world.add_to_personnel(1, ids[2]), "passed over");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[2])], "pooled");
        world.groups.edit((1, 0, LAND), |sub| super::release_held(sub, ids[0]));
        assert!(request_filled(&world.groups.view((1, 0, LAND))), "two counted of two");
        let sub = SubGroup::asking(Head { surplus: 1, ..Head::EMPTY }, &ids[..1], &[1, 1]);
        world.groups.put((1, 0, LAND), &sub);
        assert!(!request_filled(&world.groups.view((1, 0, LAND))), "two counted of three");
        assert!(world.add_to_personnel(1, ids[3]), "offered");
        assert!(request_filled(&world.groups.view((1, 0, LAND))), "full with one open");
        let sub = SubGroup::asking(Head { surplus: 1, ..Head::EMPTY }, &ids[..2], &[]);
        assert!(!request_filled(&sub.view()), "three counted of two");
    }

    /// A unit that fills a request and still guards its area leaves both when the personnel lets
    /// it go (`RemoveUnit_00483ccb`: out of no pool, `FUN_0048375a` erases its slot, and found
    /// there the area groups let it go, `FUN_004717e1`).
    #[test]
    fn a_lost_unit_leaves_its_request_and_its_area() {
        use crate::computer::groups::{Group, guards_area};
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        world.analyze_map();
        let ids = [26.5, 27.5].map(|x| world.spawn(1, 1, x, 32.5, None).unwrap());
        for id in ids {
            assert!(super::super::area_groups::place_pooled(&mut world, 1, id), "guards");
        }
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.begin(1, 9, group);
        let mut sub = SubGroup { head: Head { requested: true, ..Head::EMPTY }, ..SubGroup::EMPTY };
        for id in ids {
            sub.slots.push(Slot::filled(id));
        }
        world.groups.put((1, 9, LAND), &sub);
        assert!(!world.remove_from_personnel(1, 1, ids[0]), "in no pool");
        assert!(!world.groups.view((1, 9, LAND)).holds(ids[0]), "its slot erased");
        assert!(!guards_area(&world, 1, ids[0]), "its area lets it go");
        assert!(world.groups.view((1, 9, LAND)).holds(ids[1]), "the other's kept");
        assert!(guards_area(&world, 1, ids[1]), "and its guard");
    }

    /// A unit handed back (`FUN_00483a4d`) is pooled with the flight time it has left, where a
    /// unit gained (`AddNewUnitToPool` 00483c59) has it refilled from its kind's (`u+0x28c`).
    #[test]
    fn a_unit_handed_back_keeps_its_flight_time() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        let full = world.kind(1, 1).flight_milliseconds;
        let left = full.wrapping_add(12_345);
        let at = world.index_of(id).unwrap();
        world.units[crate::map::index(at)].flight_milliseconds = left;
        assert!(world.return_to_personnel(1, id), "handed on");
        assert_eq!(world.personnel[1].entries(), &[(1, id)], "pooled");
        assert_eq!(world.unit(id).unwrap().flight_milliseconds, left, "as it was");
        assert!(world.remove_from_personnel(1, 1, id), "out again");
        assert!(!world.add_to_personnel(1, id), "pooled");
        assert_eq!(world.unit(id).unwrap().flight_milliseconds, full, "refilled");
    }

    /// The pool is a multimap by class: units sorted by class, each class's in the order they
    /// came; the look-up finds the class's first, and an erase keeps the rest in order. Its
    /// words read back, and a pool out of order does not.
    #[test]
    fn the_pool_keeps_classes_sorted_and_arrivals_in_order() {
        let mut pool = Pool::default();
        for (class, id) in [(5, 10), (3, 11), (5, 12), (3, 13), (4, 14)] {
            pool.insert(class, id);
        }
        assert_eq!(pool.entries(), &[(3, 11), (3, 13), (4, 14), (5, 10), (5, 12)]);
        assert_eq!(pool.first(5), Some((3, 10)), "the first that came");
        assert_eq!(pool.first(6), None, "no class 6");
        assert!(pool.remove(3, 11) && !pool.remove(3, 11), "once");
        assert_eq!(pool.first(3), Some((0, 13)), "the next in line");
        let read = |pool: &[u32]| {
            let mut words = pool.iter().copied();
            let pool = Pool::read(&mut || words.next());
            pool.filter(|_| words.next().is_none())
        };
        let words = pool.words();
        assert_eq!(read(&words), Some(pool), "the same pool back");
        let mut swapped = words;
        swapped.swap(1, 3);
        assert_eq!(read(&swapped), None, "classes out of order");
        let mut full = Pool::default();
        for id in 1..=u32::try_from(POOL_MAX).unwrap() {
            full.insert(1, id);
        }
        assert_eq!(full.entries().len(), POOL_MAX, "every one kept");
        let all: vec::Vec<u32> = full.words().into_iter().chain(full.further()).collect();
        assert_eq!(
            all.len(),
            POOL_WORDS + 2 * (POOL_MAX - POOL_HEAD),
            "the further units after the fixed words"
        );
        assert_eq!(read(&all), Some(full), "a long pool back");
        assert_eq!(read(&all[..all.len() - 1]), None, "a word short");
    }

    /// The set of units no group took keeps every one past the old limit of 1,024, and a full
    /// one lets its dead go for the next: the living stay, and there is room for it.
    #[test]
    fn a_full_pending_set_drops_only_the_dead() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 26.5, 31.5, None).unwrap();
        let last = world.spawn(1, 1, 28.5, 31.5, None).unwrap();
        let gone = 1_000_000u32;
        let most = u32::try_from(PENDING_MAX).unwrap();
        world.pend(1, first);
        for id in gone..gone + most - 1 {
            world.pend(1, id);
        }
        assert_eq!(world.personnel[1].pending().len(), PENDING_MAX, "every one kept");
        world.pend(1, last);
        assert_eq!(world.personnel[1].pending(), [first, last], "the living");
        world.pend(1, last);
        assert_eq!(world.personnel[1].pending(), [first, last], "once");
    }

    /// A set full of the living, which no player has so many of, stops the game rather than
    /// lose one.
    #[test]
    #[should_panic(expected = "room for a unit no group took")]
    fn a_pending_set_past_its_room_stops() {
        let mut pool = Pool::default();
        for id in 1..=u32::try_from(PENDING_MAX).unwrap() + 1 {
            pool.pend(id);
        }
    }

    /// `AddNewUnitToPool` (00483c59): a unit gained goes to the oldest request with an open
    /// slot of its class (`FUN_00482aba`), taking that request's last such slot
    /// (`FUN_0048166a`); with no slot of its class open anywhere it joins the pool.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn a_gained_unit_fills_the_oldest_request_first() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let pool = &mut world.personnel[1];
        let (older, newer) = (pool.next_request(), pool.next_request());
        for (slot, sub) in [(0, request(newer, &[1, 1])), (1, request(older, &[1, 3, 1]))] {
            world.groups.group_mut(1, slot).mission = Some(Mission::Attack);
            world.groups.put((1, slot, LAND), &sub);
        }
        let ids: [u32; 4] =
            core::array::from_fn(|at| world.spawn(1, 1, 5.5 + at as f32, 5.5, None).unwrap());
        assert!(world.add_to_personnel(1, ids[0]), "taken");
        let old = world.groups.sub((1, 1, LAND));
        assert_eq!((old.held_list(), old.open_list()), (vec![ids[0]], vec![1, 3]));
        assert!(world.add_to_personnel(1, ids[1]), "taken");
        assert!(world.add_to_personnel(1, ids[2]), "taken by the newer");
        assert_eq!(world.groups.view((1, 1, LAND)).open_list(), &[3], "the older's class 3 left");
        assert_eq!(world.groups.view((1, 0, LAND)).held_list(), &[ids[2]], "the newer's turn");
        world.groups.edit((1, 0, LAND), |sub| sub.slots.retain(|s| s.unit != 0));
        assert!(!world.add_to_personnel(1, ids[3]), "nothing open: the pool");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[3])], "pooled");
        assert_eq!(world.take_from_personnel(1, 1), Some(ids[3]), "the fill takes it");
        assert_eq!(world.take_from_personnel(1, 1), None, "and the pool is empty");
    }

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A request of `sequence` with open slots of `wanted`, every one ordered.
    fn request(sequence: u16, wanted: &[u16]) -> SubGroup {
        SubGroup::asking(Head { state: GATHER, sequence, ..Head::EMPTY }, &[], wanted)
    }

    /// The computer player's slot 48 (0043f702 → `FUN_00471f29` → `AddNewUnitToPool`): a
    /// fighter player 1 makes while its AI is active goes to its open request of the class,
    /// and with none open joins the pool; one made while the AI is off, or one that is half of
    /// a swap queued this tick, is left alone.
    #[test]
    fn a_made_fighter_is_offered_then_pooled() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        let sequence = world.personnel[1].next_request();
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        world.groups.put((1, 0, LAND), &request(sequence, &[1]));
        let first = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        assert_eq!(world.groups.view((1, 0, LAND)).held_list(), &[first], "the request takes it");
        assert!(world.personnel[1].entries().is_empty(), "not pooled");
        let second = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
        assert_eq!(world.personnel[1].entries(), &[(1, second)], "pooled");
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, false);
        let third = world.spawn(1, 1, 6.5, 4.5, None).unwrap();
        assert_eq!(world.personnel[1].entries(), &[(1, second)], "the AI is off");
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, true);
        world.queue_unit_swap(third, second);
        let index = world.index_of(third).unwrap();
        assert!(!world.personnel_gained(index), "half of a queued swap");
        assert_eq!(world.personnel[1].entries(), &[(1, second)], "nobody more");
        world.spawn(2, 1, 8.5, 8.5, None).unwrap();
        assert!(world.personnel[2].entries().is_empty(), "no personnel for 2");
    }

    /// `IsMobileMilitaryUnit_004707d8` asks for stats (`+0x34`), hit points, no chain, no hold
    /// and a top speed, and nothing about where the unit stands: a fighter inside something (an
    /// airplane trained into its Airport) is gained by the pool all the same.
    #[test]
    fn a_fighter_inside_something_is_pooled() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, false);
        let host = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let inside = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        world.set_ai_toggle(1, crate::world::AI_ACTIVE, true);
        let index = world.index_of(inside).unwrap();
        world.units[crate::map::index(index)].container = host;
        assert!(
            crate::computer::personnel::mobile_fighter(&world, 1, inside),
            "inside, and mobile military"
        );
        assert!(world.personnel_gained(index), "handed on");
        assert_eq!(world.personnel[1].entries(), &[(1, inside)], "pooled");
    }

    /// `PopUnit` takes the request's slots from the last (slot 85), whatever the order they
    /// filled in: with one unit at hand and the classes 1, 2, 1, 2 asked for, the units come as
    /// 1, 2, 2, 1, each to the last open slot of its class, and join as the one at hand, then
    /// the slots' units from the last. One lost meanwhile leaves the others' order.
    #[test]
    fn a_requests_units_join_from_its_last_slot() {
        let mut sub = SubGroup::asking(Head::EMPTY, &[9], &[1, 2, 1, 2]);
        for (class, id) in [(1, 20), (2, 30)] {
            assert!(super::take_into(&mut sub, class, id), "an open slot");
        }
        assert_eq!(sub.held_list(), &[9, 30, 20], "slot 3's before slot 2's");
        assert_eq!(sub.slots[..2], [1, 2].map(|c| Slot { ordered: true, ..Slot::of_class(c) }));
        assert!(super::release_held(&mut sub, 20), "held");
        assert!(super::take_into(&mut sub, 1, 0x0a), "slot 0, before slot 1");
        assert_eq!(sub.held_list(), &[9, 30, 10], "the last to join");
        assert_eq!(sub.slots[0].unit, 10, "before slot 1");
        assert!(super::take_into(&mut sub, 2, 40), "slot 1");
        assert_eq!(sub.held_list(), &[9, 30, 40, 10], "between slots 3 and 0");
        assert!(!super::take_into(&mut sub, 2, 50), "full");
    }

    /// A unit held twice (it was pooled twice) leaves one slot at a time, the first first.
    #[test]
    fn a_unit_held_twice_is_released_once() {
        let mut sub = SubGroup::asking(Head::EMPTY, &[9, 8, 7, 9], &[]);
        assert!(super::release_held(&mut sub, 9), "held");
        assert_eq!(sub.held_list(), [9, 8, 7], "the first slot's gone, the last to join");
        assert!(super::release_held(&mut sub, 9) && !super::release_held(&mut sub, 9), "twice");
    }

    /// `FUN_00483114` at the swaps: an old unit pooled is replaced by its new one, a request's
    /// old unit too, and a fighter won from another player is claimed by a sub-group near it,
    /// or with no attack group gained (offered, then pooled);
    /// a pair whose old unit does not fight, or that is nobody's of the player's, is left.
    #[test]
    fn replaced_units_follow_into_the_pool_and_requests() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        let ids: [u32; 6] = core::array::from_fn(|at| {
            let owner = if at < 4 { 1 } else { 2 };
            world.spawn(owner, 1, 4.5 + at as f32, 4.5, None).unwrap()
        });
        let pool = &mut world.personnel[1];
        pool.insert(1, ids[0]);
        let sequence = pool.next_request();
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        let head = Head { sequence, state: GATHER, ..Head::EMPTY };
        world.groups.put((1, 0, LAND), &SubGroup::asking(head, &[ids[2]], &[]));
        let pairs = [(ids[0], ids[1]), (ids[2], ids[3]), (ids[4], ids[5])];
        assert_eq!(world.replace_in_personnel(1, &pairs), 0, "nobody won");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[1])], "the new pooled");
        assert_eq!(world.groups.view((1, 0, LAND)).held_list(), &[ids[3]], "the new requested");
        let index = world.index_of(ids[5]).unwrap();
        world.units[crate::map::index(index)].owner = 1;
        // Within 18 tiles of the land sub-group's point, the won fighter is claimed by it.
        assert_eq!(world.replace_in_personnel(1, &pairs[2..]), 0, "claimed, not gained");
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!(land.members.len(), 1, "one member");
        assert_eq!(land.members[0].id, ids[5], "the won fighter");
        assert_eq!(world.personnel[1].entries(), &[(1, ids[1])], "not pooled");
        // With no attack group, a won fighter is pooled last.
        world.groups.begin(1, 0, super::super::groups::Group::default());
        let won = world.spawn(2, 1, 10.5, 4.5, None).unwrap();
        let index = world.index_of(won).unwrap();
        world.units[crate::map::index(index)].owner = 1;
        assert_eq!(world.replace_in_personnel(1, &[(ids[4], won)]), 1, "a conversion");
        let pooled = world.personnel[1].entries();
        assert_eq!(pooled, &[(1, ids[1]), (1, won)], "the won fighter pooled last");
        assert_eq!(world.replace_in_personnel(1, &[(ids[1], ids[0])]), 0, "nobody won");
        assert_eq!(world.personnel[1].entries(), &[(1, won), (1, ids[0])]);
    }

    /// How many records of `player`'s pool, requests and sub-groups name unit `id`.
    fn records(world: &World<'_>, player: usize, id: u32) -> usize {
        let pooled = world.personnel[player].entries();
        let mut records = pooled.iter().filter(|(_, pooled)| *pooled == id).count();
        for (_, sub) in world.groups.views(u8::try_from(player).unwrap()) {
            records += sub.members.iter().filter(|m| m.id == id).count();
            records += sub.held().filter(|held| *held == id).count();
        }
        records
    }

    /// An upgraded fighter is put in the old one's place once and added nowhere else, whichever
    /// player made it: through the tick's end, the swaps and its going idle. Player 1's units here
    /// were made by player 2, as units given away outside a tick are, so the old id's top byte
    /// names another player. One listed twice has its last record replaced.
    #[test]
    fn an_upgraded_fighter_is_added_nowhere_else() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes.push(fixture.classes[1]);
        fixture.classes.last_mut().unwrap().present = true;
        let to = u16::try_from(fixture.classes.len() - 1).unwrap();
        for maker in [1u8, 2] {
            let mut world = fixture.world(9);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let at = [4.5, 5.5, 6.5, 7.5];
            let ids = at.map(|x| world.spawn(maker, 1, x, 4.5, None).unwrap());
            for id in ids {
                let index = world.index_of(id).unwrap();
                if maker != 1 {
                    world.set_owner(index, 1);
                }
                assert_eq!((world.unit(id).unwrap().owner, id >> 24), (1, u32::from(maker)));
            }
            world.computer_state.players[1] = Some(computers.computer(&world, 1));
            world.computer_state.started = true;
            let pool = &mut world.personnel[1];
            pool.insert(1, ids[2]);
            let sequence = pool.next_request();
            world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
            let head = Head { sequence, state: GATHER, ..Head::EMPTY };
            let mut sub = SubGroup::asking(head, &[ids[1]], &[]);
            for id in [ids[0], ids[3], ids[3]] {
                assert!(sub.members.push(Member { id, ..Member::default() }), "room");
            }
            world.groups.put((1, 0, LAND), &sub);
            world.added.ticking = true;
            let made = world.spawn(1, 1, 8.5, 4.5, None).unwrap();
            assert_eq!(records(&world, 1, made), 0, "waiting for the tick's end");
            world.convert_units(1, 1, i32::from(to));
            let id_at = |world: &World<'_>, x: f32| {
                world.units().iter().find(|u| u.alive && u.x == x).map(|u| u.id).unwrap()
            };
            let new = at.map(|x| id_at(&world, x));
            let check = |world: &World<'_>, when: &str| {
                for (place, id) in new.iter().enumerate() {
                    assert_eq!(records(world, 1, *id), 1, "unit {place} once, {when}, {maker}");
                }
            };
            check(&world, "as made");
            world.add_pending_units();
            check(&world, "registered");
            world.added.ticking = false;
            world.apply_unit_swaps();
            check(&world, "swapped");
            // One made in the tick is on no list yet, so it is not converted; it joins as made.
            assert_eq!(id_at(&world, 8.5), made, "not made anew");
            let pooled = world.personnel[1].entries().iter();
            assert_eq!(pooled.filter(|(_, id)| *id == made).count(), 1, "pooled once");
            for id in new {
                let index = world.index_of(id).unwrap();
                world.computer_unit_idle(index);
            }
            check(&world, "idle");
            let sub = world.groups.sub((1, 0, LAND));
            let members = sub.members.iter().map(|m| m.id);
            assert!(members.eq([new[0], ids[3], new[3]]), "the last record replaced");
            assert!(world.unit(ids[3]).is_none(), "the other names nobody");
        }
    }

    /// A tech that makes a computer player's fighters anew as another class (the whole path,
    /// `World::convert_units` in a tick, then the tick's swaps): the one in an attack group
    /// stays its member with its state, the one a request holds stays held and the pooled one
    /// is pooled under its new class; nobody is handed on as won.
    #[test]
    fn upgraded_fighters_keep_their_places() {
        let mut fixture = Fixture::new();
        fixture.classes.push(fixture.classes[1]);
        fixture.classes.last_mut().unwrap().present = true;
        let to = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let at = [4.5, 5.5, 6.5];
        let ids = at.map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        let pool = &mut world.personnel[1];
        pool.insert(1, ids[2]);
        let sequence = pool.next_request();
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        let head = Head { sequence, state: GATHER, ..Head::EMPTY };
        let mut sub = SubGroup::asking(head, &[ids[1]], &[]);
        assert!(sub.members.push(Member { id: ids[0], due_ms: 77, ..Member::default() }), "room");
        world.groups.put((1, 0, LAND), &sub);
        world.added.ticking = true;
        world.convert_units(1, 1, i32::from(to));
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        let id_at = |x: f32| world.units().iter().find(|u| u.x == x).map(|u| (u.id, u.class));
        let new = at.map(|x| id_at(x).expect("where it stood"));
        assert!(new.iter().zip(ids).all(|((id, class), old)| *id != old && *class == to));
        let sub = world.groups.sub((1, 0, LAND));
        assert_eq!(
            (sub.members.len(), sub.members[0].id, sub.members[0].due_ms),
            (1, new[0].0, 77)
        );
        assert_eq!(sub.held_list(), [new[1].0], "still the request's");
        assert_eq!(world.personnel[1].entries(), &[(to, new[2].0)], "still pooled");
    }

    /// Two pooled ships one tech makes anew stand in the pool the last made first, behind one of
    /// the new class pooled before them: 00483114's first step walks the tick's pairs from the
    /// back (00483144..0048314f) and puts each new unit at its class's upper bound. So the next
    /// request takes the later of the two (mixed game 5027, tick 8,306).
    #[test]
    fn units_made_anew_are_pooled_from_the_last_pair() {
        let mut fixture = Fixture::new();
        fixture.classes.push(fixture.classes[1]);
        fixture.classes.last_mut().unwrap().present = true;
        let to = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let ids = [4.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        let before = world.spawn(1, to, 6.5, 4.5, None).unwrap();
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        let pool = &mut world.personnel[1];
        for (class, id) in [(1, ids[0]), (1, ids[1]), (to, before)] {
            pool.insert(class, id);
        }
        world.added.ticking = true;
        world.convert_units(1, 1, i32::from(to));
        let pairs = *world.unit_swaps;
        let [(first, made_first), (last, made_last)] = pairs.pairs() else { panic!("two pairs") };
        assert!(ids.contains(first) && ids.contains(last) && first != last, "both made anew");
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        let pooled = world.personnel[1].entries();
        assert_eq!(pooled, &[(to, before), (to, *made_last), (to, *made_first)], "from the back");
        assert_eq!(world.take_from_personnel(1, to), Some(before), "the first there");
        assert_eq!(world.take_from_personnel(1, to), Some(*made_last), "the last made");
    }

    /// A request made in the tick that made a pooled unit anew does not find it under its new
    /// class (`FUN_0048260c` looks in the multimap, which 00483114 changes at the tick's end):
    /// it is found under the old one until then, and under the new one after (sea game 838,
    /// tick 10,657, whose epoch attack trains a unit more than the pool seemed to leave).
    #[test]
    fn a_unit_made_anew_is_pooled_under_its_old_class_until_the_swaps() {
        let mut fixture = Fixture::new();
        fixture.classes.push(fixture.classes[1]);
        fixture.classes.last_mut().unwrap().present = true;
        let to = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(9);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let ids = [4.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        world.computer_state.players[1] = Some(computers.computer(&world, 1));
        world.computer_state.started = true;
        let pool = &mut world.personnel[1];
        pool.insert(1, ids[0]);
        pool.insert(1, ids[1]);
        world.added.ticking = true;
        world.convert_units(1, 1, i32::from(to));
        let pairs = *world.unit_swaps;
        let [(_, made_first), (_, made_last)] = pairs.pairs() else { panic!("two pairs") };
        assert_eq!(world.take_from_personnel(1, to), None, "none of the new class");
        // Nor does one a group gives back in the same tick.
        assert!(world.personnel[1].remove(1, *made_last), "taken by a group");
        assert!(world.return_to_personnel(1, *made_last), "and given back");
        assert_eq!(world.take_from_personnel(1, to), None, "as the old unit");
        // The other way out of the pool finds it wherever it stands.
        assert!(world.personnel[1].remove(to, *made_first), "still pooled");
        world.add_pending_units();
        world.added.ticking = false;
        world.apply_unit_swaps();
        assert_eq!(world.personnel[1].entries(), &[(to, *made_last)], "its own class");
        assert_eq!(world.take_from_personnel(1, to), Some(*made_last), "found");
    }

    /// The epoch's clean-up takes erased unit requests off the requests' empty slots
    /// (`RemoveEmptySlotsOfClass` 004825c6): the older request first, each from its last slot,
    /// the units held and the other classes left alone, and no more than were erased.
    #[test]
    fn erased_requests_take_empty_slots_from_the_oldest() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let (older, newer) = {
            let pool = &mut world.personnel[1];
            (pool.next_request(), pool.next_request())
        };
        world.groups.put((1, 0, LAND), &request(newer, &[1, 1, 1]));
        let mut held = request(older, &[1, 3, 1]);
        held.slots.push(Slot::filled(77));
        world.groups.put((1, 1, LAND), &held);
        assert_eq!(super::remove_empty_slots(&mut world, 1, 1, 3), 3, "three of the class");
        assert_eq!(world.groups.view((1, 1, LAND)).open_list(), [3], "the older's both");
        assert_eq!(world.groups.view((1, 1, LAND)).held_count(), 1, "its unit kept");
        assert_eq!(world.groups.view((1, 0, LAND)).open_list(), [1, 1], "one of the newer's");
        assert_eq!(super::remove_empty_slots(&mut world, 1, 2, 4), 0, "none of class 2");
    }

    /// The share of a request with no slot left is what the last change to its slots made it:
    /// 1.0 with its unit released (004820e3), so its transport is ready (condition 1000, slot 4),
    /// and 0 again at the next request erased by class, though that finds no slot of its own
    /// (00484d5a), but not one the walk ends before (004825e1).
    #[test]
    fn a_request_with_its_unit_released_stays_full() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let place = (1, 0, LAND);
        // Only a group with a mission stands, and only its requests let a unit go.
        world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
        let filled =
            |world: &World<'_>| crate::computer::groups::request_filled(&world.groups.view(place));
        let mut sub = request(world.personnel[1].next_request(), &[]);
        world.groups.put(place, &sub);
        assert!(!filled(&world), "asked with no slot");
        sub.slots.push(Slot::filled(77));
        world.groups.put(place, &sub);
        assert!(super::release_requests(&mut world, 1, 77), "held");
        assert!(world.groups.view(place).slots.is_empty(), "no slot left");
        assert!(filled(&world), "its share is 1.0");
        assert_eq!(super::remove_empty_slots(&mut world, 1, 1, 0), 0, "nothing erased");
        assert!(filled(&world), "the walk never came to it");
        assert_eq!(super::remove_empty_slots(&mut world, 1, 1, 1), 0, "no slot to take");
        assert!(!filled(&world), "its share is 0 of no slots");
    }

    /// The sub-group counter as the original keeps it: the combat manager starts it at 1
    /// (0046f0e7) and a sub-group takes it before it is raised (00459478), so a new game's first
    /// id is 1 and the counter then 2, and a loaded counter of 3 gives the next sub-group id 3.
    #[test]
    fn the_sub_group_counter_is_the_next_id() {
        let mut pool = Pool::default();
        assert_eq!(pool.sub_group_counter(), 1, "a new combat manager's");
        assert_eq!(pool.next_sub_group(), 1, "the first id");
        assert_eq!(pool.sub_group_counter(), 2, "one past it");
        let mut loaded = Pool::loaded(core::iter::empty(), 3);
        assert_eq!(loaded.sub_group_counter(), 3, "as saved");
        assert_eq!(loaded.next_sub_group(), 3, "the saved counter is the next id");
        assert_eq!(Pool::loaded(core::iter::empty(), 0).next_sub_group(), 1, "never 0");
    }
}
