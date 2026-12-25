//! The world's list of complex units (`EEWorld`'s owner at `+0x14`, its first unit at `+0x18`,
//! `DAT_00918318`; each unit's node at `+8`, `{next, previous}`), kept sorted by the units' tile x
//! (`RTSUnit+0x1c`) as they move (`notes/units.md` 2.3, `notes/parity.md` 7.4).
//!
//! The order within one column is history: it depends on where each unit was linked and how it
//! moved since, which is why the list is kept and not derived. Its readers are the walks that go
//! outward from a unit along it, EnemyUnitInLOS (`FUN_0062f730`, `behavior::attack_conditions`)
//! and the nearest threat's ties (`FindNearestThreat_0062fe01`, `behavior::flee`); the checksum
//! sums over it, in no order.
//!
//! - **Linking** (`RTSUnit::Link` 00628d34): after a given unit, or at the front when given the
//!   list's owner; unlinking first (`FUN_00628e29`).
//! - **Placing** (`EEWorld::RelistUnitsAfterRestore_005313d6`, world slot 10): with no hint,
//!   after the last unit whose key is below the unit's, so before every unit of an equal key;
//!   with a hint on the same key, right after it; with a hint of a greater key, walking back from
//!   it to the first unit whose key is not above the unit's (after the equal ones); with a hint
//!   of a smaller key, walking on from it past every unit whose key is below. A file's units are
//!   placed so as it loads, and the units made in play wait in the world's queue
//!   (`QueueUnitForWorldAdd_0053b8e7`, from `CreateUnit` 0061eb9d and `CreateUnitAtTile`
//!   0061ed60) for the tick's end (`RTSWorld::FlushQueuedPlacements` 0053b8ac), before the
//!   players add their pending units.
//! - **Resorting** (`EEWorld::ResortUnit` 005310b3, from `EEUnit::SetTile` 00616f9d when the tile
//!   x changes): a unit alone stays; otherwise it is unlinked, and from its old neighbours (the
//!   previous unit and the next, or the next twice when it was first, or the previous twice when
//!   it was last) the pair walks back while the key is below the left one's, or on while it is
//!   above the right one's, until the left key is at most the key and the right one at least it,
//!   and the unit is linked after the left one (at the front when the walk back reaches the
//!   owner). So a unit that was first and moves onto its next unit's column goes behind it, and
//!   one moving within its column keeps its place.
//!
//! The port **[port]**: one entry per slot of the unit table, in the caller's tables
//! (`crate::world_tables`). A unit is linked from its placement to its deletion
//! (`World::delete_queued`), as the original's is unlinked there: `EEPlayer::DeleteQueuedUnits`
//! (0055f947) calls each queued unit's slot 1, `RTSUnit::Invalidate` (00628b8e), which unlinks
//! a linked node (`RTSUnit::Unlink` 00628e29); its other callers are `ResortUnit` and `Link`,
//! which link again at once, and `EEUnit::RemoveFromWorld_0061637d`. The
//! hints are the makers' (`World::with_list_hint`): the units `CreateUnit` and
//! `CreateUnitAtTile` make carry their caller's last argument to the queue, which is the training
//! building for a trained unit (`UpdateProduction_00624df8`), the airport and then the piece
//! before for an Airport's runway pieces (`PlaceAirportPieces_0061f0de`), and none for every
//! other maker found (a scenario's random map 00596426, the players' set-up 0052da13 and
//! 0052f327, and `ReplaceUnitForNewOwner_0062f2e5`, which pushes 0 for it at 0062f308; the
//! calls with fewer visible arguments were read in the binary) **[sure for the callers found]**.
//! So a unit the port rebuilds in its slot in a tick (`crate::rebuilt`) leaves its place and is
//! placed again at the tick's end with no hint, before every unit of its key, as the original's
//! new unit goes before the old one, which leaves at the deletions.
//!
//! **Projectiles** are complex units of the original's, so they are on the list too
//! (`LaunchProjectile_0062028b` and an explosion's `FUN_006238f3` make them through
//! `CreateUnitAtTile` or `CreateUnit`): a projectile takes a place at the end of its launch's
//! tick with the tile it was made on, from its launcher as the hint (pushed at 00620579 and
//! 00623bda), so right after it on its column; an explosion has no hint (0062396f). It
//! moves along the list as it flies, its movement committing its transformation
//! (`EEPMProjectile::UpdateMovement` 00550695 →
//! `SnapUnitToFreeTileOrCommitTransformation_0063854f` → `EEUnit::SetTile` 00616f9d, or
//! `EEComplexUnit::CommitTransformation` 005f043b) and so resorting it when its tile x changes.
//! What is left of a ground shot keeps the place until it is dead (`crate::remains`), and a
//! projectile leaves the list with the tick's deletions (`DeleteQueuedUnits` 0055f947), even when
//! it struck early in the tick. The port's projectiles live outside the unit table
//! (`crate::shots`), so each takes one of [`PROJECTILE_PLACES`] places past the table's slots,
//! carried by the shot and then its remains (`Shot::list_place`, `Remains::list_place`), with its
//! tile kept here for its readers **[port: a full set of places leaves a projectile off the list;
//! it holds every shot and remains at once and the shots struck in a tick]**. The readers only pass
//! over a projectile, which is never a target (`IsTargetableClass_00631a09` refuses its unit
//! class), but EnemyUnitInLOS asks the visibility of each side's first neighbour, which can be one
//! ([`World::projectile_visible_to`]), and a unit placed or resorted beside a projectile of an
//! equal key lands on its side of it.
//!
//! **Patrol points** are complex units too (object 223, `PathPoint`), so each stands on the list
//! on its tile, never moving: one an order or a trigger makes (`World::add_patrol_point`) and a
//! town's (`crate::start`). They take places as the projectiles do ([`World::list_point`]),
//! with no hint, and the readers pass over them alike (one hit point is under EnemyUnitInLOS's
//! two), but the outward walk of `FindNearestThreat_0062fe01` takes a step for each, which
//! settles the tie between two threats equally near **[sure: NeoEE's list held 37 points at
//! tick 4,369 of `--orders raids --seed 2005`, where one decides which tiger 0x05000045 runs
//! from]**. A town's point deleted by its sync leaves with the tick's deletions
//! ([`World::listed_point_gone`]); every other point stays for good, its group's end or its kill
//! notwithstanding (`crate::reserved_ids`), so its place is never free again **[port: points
//! take the places the projectiles can never need, and past those the game stops]**.

use crate::units::UNIT_COUNT_MAX;
use crate::world::World;

/// A slot's `previous` when it is not on the list.
const UNLINKED: u32 = u32::MAX;
/// A slot's `previous` when it is the first: the list's owner (`world+0x14`).
const OWNER: u32 = u32::MAX - 1;
/// A slot's `next` when it is the last, and the head of an empty list.
const END: u32 = u32::MAX;
/// Units made in one tick waiting for their placement at most: every one a tick may rebuild
/// ([`crate::unit_swaps::SWAPS_MAX`]) and as many made. The original's vector grows; past it the
/// game stops.
const PENDING_MAX: usize = 2 * crate::unit_swaps::SWAPS_MAX;
/// The tile x of a unit off the map (`RTSUnit+0x1c`, `-10000`).
pub(crate) const OFF_MAP: i32 = -10_000;
const SLOTS: usize = UNIT_COUNT_MAX as usize;
/// The places the projectiles can need at once: every shot in flight, every remains, and as many
/// shots again that struck in the tick and wait for its end. Before version 319 a save had
/// these places alone.
pub(crate) const SHOT_PLACES: usize = crate::shots::SHOTS_MAX * 2 + crate::remains::REMAINS_MAX;
/// The patrol points listed at once **[port: the original's list links any number]**: the towns',
/// and every one an order made since the game began. Only a person's clicks make those, so in two
/// days of play this is eighty points an hour for each of eight persons.
pub(crate) const POINT_PLACES: usize = 32_768;
/// The same before version 347 of the saves.
pub(crate) const OLDER_POINT_PLACES: usize = 2048;
/// The places on the list past the unit slots: the projectiles' and the patrol points'.
pub const PROJECTILE_PLACES: usize = SHOT_PLACES + POINT_PLACES;
/// Every slot the list links: the unit table's, then the projectiles' places.
const SLOTS_ALL: usize = SLOTS + PROJECTILE_PLACES;
/// [`PROJECTILE_PLACES`] as the free count holds it.
#[allow(clippy::cast_possible_truncation, reason = "a few thousand places")]
const PLACES_COUNT: u32 = PROJECTILE_PLACES as u32;
/// The first projectile's slot.
const FIRST_PROJECTILE: u32 = UNIT_COUNT_MAX;

const _: () = assert!(OWNER != UNLINKED && (SLOTS_ALL as u64) < OWNER as u64);
const _: () = assert!(PROJECTILE_PLACES < u16::MAX as usize, "a place and 1 fits a u16");
const _: () = assert!(PENDING_MAX <= SLOTS_ALL, "a pending unit is a slot");
const _: () = assert!(PROJECTILE_PLACES < u16::MAX as usize, "a place and 1 fit a word");
const _: () = assert!(PENDING_MAX >= crate::shots::SHOTS_MAX, "a tick's shots all wait");

/// The list, by slot of the unit table (see the module's note).
#[derive(Debug)]
pub struct UnitList {
    next: [u32; SLOTS_ALL],
    previous: [u32; SLOTS_ALL],
    /// Each linked unit's key as it was last placed or resorted: its tile x then; a projectile
    /// waiting for its place holds the tile x it was made on.
    keys: [i32; SLOTS_ALL],
    /// Each projectile place's tile y (`+0x20`), kept with its key as it moves.
    rows: [i32; PROJECTILE_PLACES],
    /// When each place's projectile came onto the tile it is over, by the count that stamps the
    /// units' (`Unit::listed`): its place on that tile's list ([`UnitList::stamp`]). 0 for a
    /// patrol point's, which keeps its own.
    stamps: [u32; PROJECTILE_PLACES],
    /// The free projectile places, the lowest on top.
    free: [u16; PROJECTILE_PLACES],
    free_count: u32,
    /// The projectiles struck or dead in this tick, which leave at its end.
    leaving: [u16; PROJECTILE_PLACES],
    leaving_count: u32,
    head: u32,
    linked: u32,
    /// The units made in this tick, waiting for the tick's end, in the order made.
    pending: [u32; PENDING_MAX],
    /// Each pending unit's hint: the unit its maker passed (`QueueUnitForWorldAdd_0053b8e7`'s
    /// second argument), or [`UNLINKED`] for none.
    pending_hints: [u32; PENDING_MAX],
    pending_count: u32,
    /// The hint for the next unit made ([`World::with_list_hint`]), or [`UNLINKED`].
    hint: u32,
}

/// The projectile place of `slot`, if it is one.
fn projectile_place(slot: u32) -> Option<u16> {
    assert!((slot as usize) < SLOTS_ALL, "a slot of the list");
    let place = slot.checked_sub(FIRST_PROJECTILE).map(|p| u16::try_from(p).expect("a place"));
    assert!(place.is_none_or(|p| usize::from(p) < PROJECTILE_PLACES), "a place of the set");
    place
}

/// The slot of a projectile's `list_place` (a place and 1); `None` for 0, no place.
fn projectile_slot(list_place: u16) -> Option<u32> {
    let slot = list_place.checked_sub(1).map(|p| FIRST_PROJECTILE + u32::from(p));
    assert!(usize::from(list_place) <= PROJECTILE_PLACES, "a place of the set, or none");
    assert!(slot.is_none_or(|s| (s as usize) < SLOTS_ALL), "a slot of the list");
    slot
}

/// The first projectile place's word in a save, from when a table held no more units: a unit's
/// slot from here on is written past the places, so the words of every other slot are what they
/// were.
const SAVED_PLACES: u32 = 1 << 16;
const _: () = assert!(SAVED_PLACES <= FIRST_PROJECTILE, "the places come after these slots");

/// The word a save holds for `slot`.
pub(crate) fn saved_word(slot: u32) -> u32 {
    let word = match projectile_place(slot) {
        Some(place) => SAVED_PLACES + u32::from(place),
        None if slot >= SAVED_PLACES => slot + PLACES_COUNT,
        None => slot,
    };
    assert!((word as usize) < SLOTS_ALL, "as many words as slots");
    word
}

/// The slot a save's `word` stands for ([`saved_word`]); `None` for a word past them all.
///
/// `places` is how many places the build that saved had, [`PROJECTILE_PLACES`] now.
pub(crate) fn slot_saved(word: u32, places: usize) -> Option<u32> {
    assert!(places <= PROJECTILE_PLACES, "a version's places");
    let places = u32::try_from(places).expect("a few places");
    let slot = match word.checked_sub(SAVED_PLACES) {
        None => word,
        Some(place) if place < places => FIRST_PROJECTILE + place,
        Some(_) if word - places < UNIT_COUNT_MAX => word - places,
        Some(_) => return None,
    };
    assert!(places < PLACES_COUNT || saved_word(slot) == word, "the word of that slot");
    Some(slot)
}

/// The slot of the projectile at `list_place`, which has a place.
pub(crate) fn slot_of(list_place: u16) -> u32 {
    let slot = projectile_slot(list_place).expect("a projectile with a place");
    assert!(slot >= FIRST_PROJECTILE, "past the units' slots");
    assert!((slot as usize) < SLOTS_ALL, "a slot of the list");
    slot
}

/// Every place free, the lowest on top.
#[allow(clippy::large_stack_arrays, reason = "built once, by the compiler")]
const fn all_free() -> [u16; PROJECTILE_PLACES] {
    let mut free = [0u16; PROJECTILE_PLACES];
    let mut at = 0;
    while at < PROJECTILE_PLACES {
        #[allow(clippy::cast_possible_truncation, reason = "under u16::MAX, asserted above")]
        let place = (PROJECTILE_PLACES - 1 - at) as u16;
        free[at] = place;
        at += 1;
    }
    free
}

impl UnitList {
    /// An empty list.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub const EMPTY: UnitList = UnitList {
        next: [END; SLOTS_ALL],
        previous: [UNLINKED; SLOTS_ALL],
        keys: [0; SLOTS_ALL],
        rows: [0; PROJECTILE_PLACES],
        stamps: [0; PROJECTILE_PLACES],
        free: all_free(),
        free_count: PLACES_COUNT,
        leaving: [0; PROJECTILE_PLACES],
        leaving_count: 0,
        head: END,
        linked: 0,
        pending: [0; PENDING_MAX],
        pending_hints: [UNLINKED; PENDING_MAX],
        pending_count: 0,
        hint: UNLINKED,
    };

    /// What decides later play (`crate::world::fields`): the linked slots in order, each with
    /// its key and a projectile's tile y and stamp; the free projectile places in the order they are
    /// taken; and what leaves or waits to join, none between ticks.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let UnitList {
            next,
            previous: _,
            keys,
            rows,
            stamps,
            free,
            free_count,
            leaving,
            leaving_count,
            head,
            linked,
            pending,
            pending_hints,
            pending_count,
            hint,
        } = self;
        let mut at = *head;
        let order = (0..*linked).map_while(move |_| {
            let slot = Some(at).filter(|slot| *slot != END)?;
            at = next[slot as usize];
            let row = projectile_place(slot)
                .map(|place| (rows[usize::from(place)], stamps[usize::from(place)]));
            Some((slot, keys[slot as usize], row))
        });
        assert!(*linked as usize <= SLOTS_ALL, "a slot each");
        assert_eq!(*linked == 0, *head == END, "an empty list has no head");
        let waiting = *pending_count as usize;
        (
            crate::digest::Each(order),
            &free[..*free_count as usize],
            &leaving[..*leaving_count as usize],
            (&pending[..waiting], &pending_hints[..waiting], hint),
        )
    }

    /// Empties the list in place.
    pub(crate) fn reset(&mut self) {
        self.next.fill(END);
        self.previous.fill(UNLINKED);
        self.keys.fill(0);
        self.rows.fill(0);
        self.stamps.fill(0);
        self.free = all_free();
        (self.free_count, self.leaving_count) = (PLACES_COUNT, 0);
        (self.head, self.linked, self.pending_count, self.hint) = (END, 0, 0, UNLINKED);
        assert!(self.first().is_none(), "empty");
        assert!(self.previous.iter().all(|p| *p == UNLINKED), "nothing linked");
    }

    /// Whether `slot` is on the list.
    pub fn is_linked(&self, slot: u32) -> bool {
        self.previous[slot as usize] != UNLINKED
    }

    /// The first unit, if any.
    pub fn first(&self) -> Option<u32> {
        let head = (self.head != END).then_some(self.head);
        assert!(head.is_none_or(|h| self.previous[h as usize] == OWNER), "the first's owner");
        head
    }

    /// The unit after `slot`.
    pub fn next(&self, slot: u32) -> Option<u32> {
        assert!(self.is_linked(slot), "a linked unit");
        let next = self.next[slot as usize];
        (next != END).then_some(next)
    }

    /// The unit before `slot`; `None` when it is first.
    pub fn previous(&self, slot: u32) -> Option<u32> {
        assert!(self.is_linked(slot), "a linked unit");
        let previous = self.previous[slot as usize];
        (previous != OWNER).then_some(previous)
    }

    /// The key `slot` was last placed or resorted with.
    pub fn key(&self, slot: u32) -> i32 {
        assert!(self.is_linked(slot), "a linked unit");
        self.keys[slot as usize]
    }

    /// How many units are on the list.
    pub fn len(&self) -> u32 {
        assert!(self.linked as usize <= SLOTS_ALL, "a slot each");
        self.linked
    }

    /// Whether the list is empty.
    pub fn is_empty(&self) -> bool {
        let empty = self.linked == 0;
        assert_eq!(empty, self.head == END, "an empty list has no head");
        empty
    }

    /// Takes `slot` off the list (`FUN_00628e29`), its neighbours joined.
    fn unlink(&mut self, slot: u32) {
        assert!(self.is_linked(slot), "a linked unit");
        let (next, previous) = (self.next[slot as usize], self.previous[slot as usize]);
        if next != END {
            self.previous[next as usize] = previous;
        }
        if previous == OWNER {
            self.head = next;
        } else {
            self.next[previous as usize] = next;
        }
        (self.next[slot as usize], self.previous[slot as usize]) = (END, UNLINKED);
        self.linked -= 1;
        assert!(!self.is_linked(slot), "off the list");
    }

    /// Links unlinked `slot` after `after`, or at the front for [`OWNER`] (`RTSUnit::Link`
    /// 00628d34), with `key`.
    fn link_after(&mut self, slot: u32, after: u32, key: i32) {
        assert!(!self.is_linked(slot), "linked once");
        assert!(after == OWNER || self.is_linked(after), "after the owner or a linked unit");
        let next = if after == OWNER { self.head } else { self.next[after as usize] };
        (self.next[slot as usize], self.previous[slot as usize]) = (next, after);
        if after == OWNER {
            self.head = slot;
        } else {
            self.next[after as usize] = slot;
        }
        if next != END {
            self.previous[next as usize] = slot;
        }
        self.keys[slot as usize] = key;
        self.linked += 1;
        assert!(self.linked as usize <= SLOTS_ALL, "a slot each");
    }

    /// Places unlinked `slot` with `key`, after `hint` when given (the linking of
    /// `RelistUnitsAfterRestore_005313d6`; see the module's note).
    pub(crate) fn place(&mut self, slot: u32, key: i32, hint: Option<u32>) {
        assert!(!self.is_linked(slot), "placed once");
        let mut after = OWNER;
        match hint {
            None => {
                let mut at = self.head;
                for _ in 0..self.linked {
                    if at == END || self.keys[at as usize] >= key {
                        break;
                    }
                    after = at;
                    at = self.next[at as usize];
                }
            }
            Some(hint) => {
                assert!(self.is_linked(hint), "a hint on the list");
                let hinted = self.keys[hint as usize];
                after = hint;
                if key < hinted {
                    after = self.previous[hint as usize];
                    for _ in 0..self.linked {
                        if after == OWNER || key >= self.keys[after as usize] {
                            break;
                        }
                        after = self.previous[after as usize];
                    }
                } else if key > hinted {
                    for _ in 0..self.linked {
                        let next = self.next[after as usize];
                        if next == END || self.keys[next as usize] >= key {
                            break;
                        }
                        after = next;
                    }
                }
            }
        }
        self.link_after(slot, after, key);
        assert!(self.is_linked(slot), "placed");
        assert!(after == OWNER || self.keys[after as usize] <= key || hint.is_some());
    }

    /// `EEWorld::ResortUnit` (005310b3) for `slot`, whose key is now `key` (see the module's
    /// note). Returns whether it was relinked.
    pub(crate) fn resort(&mut self, slot: u32, key: i32) -> bool {
        assert!(self.is_linked(slot), "a unit on the list");
        let (next, previous) = (self.next[slot as usize], self.previous[slot as usize]);
        self.keys[slot as usize] = key;
        if previous == OWNER && next == END {
            return false;
        }
        self.unlink(slot);
        // The walk's pair: the old neighbours, the one there is twice at an end.
        let (mut left, mut right) = match (previous == OWNER, next == END) {
            (true, _) => (next, next),
            (false, true) => (previous, previous),
            (false, false) => (previous, next),
        };
        for _ in 0..=self.linked {
            if right == END {
                break;
            }
            if key < self.keys[left as usize] {
                let before = self.previous[left as usize];
                right = left;
                left = before;
                if before == OWNER {
                    break;
                }
            } else if key <= self.keys[right as usize] {
                break;
            } else {
                left = right;
                right = self.next[right as usize];
            }
        }
        self.link_after(slot, left, key);
        assert!(self.is_linked(slot), "back on the list");
        assert!(left == OWNER || self.next[left as usize] == slot, "after the left one");
        true
    }

    /// Takes `slot` off the list for good, if on it.
    pub(crate) fn remove(&mut self, slot: u32) {
        if self.is_linked(slot) {
            self.unlink(slot);
        }
        assert!(!self.is_linked(slot), "off the list");
    }

    /// Queues `slot`, made in a tick, for the tick's end, with its maker's `hint`.
    fn queue(&mut self, slot: u32, hint: Option<u32>) {
        assert!(!self.is_linked(slot), "not placed yet");
        assert!(hint != Some(slot), "a unit is not its own hint");
        let waiting = self.pending_count as usize;
        let at = crate::room::place("units a tick places", waiting, PENDING_MAX);
        self.pending[at] = slot;
        self.pending_hints[at] = hint.unwrap_or(UNLINKED);
        self.pending_count += 1;
        assert!(self.pending_count as usize <= PENDING_MAX, "bounded");
    }

    /// The slots that wait for the tick's end to be placed, in the order they were made.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = u32> + '_ {
        let count = self.pending_count as usize;
        assert!(count <= PENDING_MAX, "bounded");
        self.pending[..count].iter().copied()
    }

    /// Every linked slot from the first, for a save.
    pub fn order(&self, visit: &mut impl FnMut(u32)) {
        let mut at = self.head;
        for _ in 0..self.linked {
            assert_ne!(at, END, "the list holds `linked` units");
            visit(at);
            at = self.next[at as usize];
        }
        assert_eq!(at, END, "the walk ends with the list");
    }

    /// Appends `slot` with `key` after `last`, the list's back (none when empty), as a save's
    /// order is read; a projectile's place is taken, its tile y `row`. False for a slot out of
    /// range or already on the list. [`UnitList::set_free_places`] follows the last.
    pub(crate) fn append(&mut self, slot: u32, (key, row): (i32, i32), last: Option<u32>) -> bool {
        if slot as usize >= SLOTS_ALL || self.is_linked(slot) {
            return false;
        }
        if let Some(place) = projectile_place(slot) {
            self.rows[usize::from(place)] = row;
        }
        assert_eq!(last.is_none(), self.is_empty(), "the back of a list, or none of an empty one");
        assert!(last.is_none_or(|l| self.next(l).is_none()), "after the back");
        self.link_after(slot, last.unwrap_or(OWNER), key);
        assert!(self.next(slot).is_none(), "at the back");
        true
    }

    /// The free projectile places, the next taken last: the order the projectiles left the
    /// list in, which picks the next projectile's place (`crate::save`).
    pub(crate) fn free_places(&self) -> &[u16] {
        assert!(self.leaving_count == 0, "between ticks");
        let free = &self.free[..self.free_count as usize];
        assert!(free.len() + self.projectiles() as usize == PROJECTILE_PLACES, "a place each");
        free
    }

    /// Puts back the free places a save kept ([`UnitList::free_places`]) after its order put
    /// the projectiles on the list; false, and nothing changed, unless they are exactly the
    /// places off the list, each once.
    pub(crate) fn set_free_places(&mut self, places: &[u16]) -> bool {
        assert!(self.pending_count == 0, "between ticks");
        let off_list = |place: &u16| {
            usize::from(*place) < PROJECTILE_PLACES
                && !self.is_linked(FIRST_PROJECTILE + u32::from(*place))
        };
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut seen = [false; PROJECTILE_PLACES];
        let mut fresh = |place: &u16| !core::mem::replace(&mut seen[usize::from(*place)], true);
        let whole = places.len() + self.projectiles() as usize == PROJECTILE_PLACES;
        if !whole || !places.iter().all(|p| off_list(p) && fresh(p)) {
            return false;
        }
        self.free[..places.len()].copy_from_slice(places);
        (self.free_count, self.leaving_count) = (PLACES_COUNT - self.projectiles(), 0);
        assert_eq!(self.free_count as usize, places.len(), "every free place");
        true
    }

    /// How many projectiles' places are on the list.
    fn projectiles(&self) -> u32 {
        let linked = self.previous[SLOTS..].iter().filter(|p| **p != UNLINKED).count();
        assert!(linked <= PROJECTILE_PLACES, "a place each");
        u32::try_from(linked).expect("a few places")
    }

    /// Whether `slot` is a projectile's place rather than a unit's slot.
    pub fn is_projectile(slot: u32) -> bool {
        let projectile = slot >= FIRST_PROJECTILE;
        assert!((slot as usize) < SLOTS_ALL, "a slot of the list");
        projectile
    }

    /// The tile of the projectile at `slot` on the list (`+0x1c`, `+0x20`).
    pub fn projectile_tile(&self, slot: u32) -> (i32, i32) {
        let place = projectile_place(slot).expect("a projectile's place");
        assert!(self.is_linked(slot), "a projectile on the list");
        (self.keys[slot as usize], self.rows[usize::from(place)])
    }

    /// The `list_place` (a place and 1) of a free place, taken for a projectile made on `tile`;
    /// 0 when none is free.
    fn take_place(&mut self, tile: (i32, i32)) -> u16 {
        if self.free_count == 0 {
            return 0;
        }
        self.free_count -= 1;
        let place = self.free[self.free_count as usize];
        let slot = FIRST_PROJECTILE + u32::from(place);
        assert!(!self.is_linked(slot), "a free place is off the list");
        (self.keys[slot as usize], self.rows[usize::from(place)]) = tile;
        self.stamps[usize::from(place)] = 0;
        place + 1
    }

    /// When the projectile at `list_place` came onto its tile, for its place on the tile's list,
    /// whose head is the newest; the newest of all for one with no place **[port]**.
    pub(crate) fn stamp(&self, list_place: u16) -> u32 {
        assert!(usize::from(list_place) <= PROJECTILE_PLACES, "a place of the set, or none");
        let stamp = list_place.checked_sub(1).map(|place| self.stamps[usize::from(place)]);
        assert!(stamp.is_none_or(|s| s != 0), "a projectile's place is stamped");
        stamp.unwrap_or(u32::MAX)
    }

    /// Gives the projectile at the place `slot` the stamp a save kept ([`UnitList::stamp`]).
    pub(crate) fn set_place_stamp(&mut self, slot: u32, stamp: u32) {
        let place = projectile_place(slot).expect("a projectile's place");
        assert!(self.is_linked(slot), "a projectile on the list");
        self.stamps[usize::from(place)] = stamp;
    }

    /// Whether every key is at least its predecessor's.
    pub fn sorted(&self) -> bool {
        let mut sorted = true;
        let mut previous = i32::MIN;
        self.order(&mut |slot| {
            sorted &= self.keys[slot as usize] >= previous;
            previous = self.keys[slot as usize];
        });
        sorted
    }
}

impl World<'_> {
    /// The key of unit `index` on the list: its tile x (`RTSUnit+0x1c`, a building's footprint
    /// corner), or [`OFF_MAP`] while it is held.
    pub(crate) fn list_key(&self, index: u32) -> i32 {
        let unit = &self.units[crate::map::index(index)];
        let key = if unit.held { OFF_MAP } else { crate::original::tile_of(self, unit, true).0 };
        assert!(key >= OFF_MAP, "a tile or off the map");
        assert!(index < self.unit_count, "a unit of the table");
        key
    }

    /// Whether unit `index` takes a place on the list: a complex unit (the original allocates a
    /// node, `FUN_00628ca3(1)`, only for those).
    pub(crate) fn takes_list_place(&self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let class = self.class_of(unit);
        let complex = crate::units::is_complex(class, unit.class);
        assert!(index < self.unit_count, "a unit of the table");
        complex
    }

    /// Unit `index`, just made: in a tick it waits for the tick's end
    /// ([`World::place_queued_units`]); outside one it is placed at once, as a file's units are;
    /// either way from its maker's hint ([`World::with_list_hint`]), if any.
    pub(crate) fn unit_list_made(&mut self, index: u32) {
        // The hint is for the maker's one unit: anything made on its way gets none.
        let hint = core::mem::replace(&mut self.unit_list.hint, UNLINKED);
        let hint = (hint != UNLINKED && hint != index).then_some(hint);
        // Every unit made in a tick waits, simple ones too: the tick's end lists it on its tiles.
        if self.added.ticking {
            self.unit_list.queue(index, hint);
        } else if self.takes_list_place(index) {
            let key = self.list_key(index);
            let hint = hint.filter(|h| self.unit_list.is_linked(*h));
            self.unit_list.place(index, key, hint);
        }
        assert!(self.unit_list.pending_count as usize <= PENDING_MAX, "bounded");
    }

    /// `RTSWorld::FlushQueuedPlacements` (0053b8ac), the world's slot 10
    /// (`RelistUnitsAfterRestore_005313d6`) over the units made in the tick, in the order made:
    /// each is listed on its tiles (class slot 33; `EEComplexUnit::Initialize_005ed24b` set its
    /// tile without notifying); a complex one is then listed in its region's cell (slot 32, on
    /// the map), placed on the world's list with its key as it stands now and its maker's hint,
    /// and, with hit points and collisions on, finds its contacts (`ClearContacts_005e960d`,
    /// `FindContacts_005e8f0e`). Returns how many waited.
    pub(crate) fn place_queued_units(&mut self) -> u32 {
        let count = self.unit_list.pending_count;
        // The towns' patrol points wait in the same queue (`crate::start`): made as the players
        // added the last tick's units, they come before this tick's.
        self.place_town_points();
        for at in 0..count as usize {
            let slot = self.unit_list.pending[at];
            if slot < self.unit_count && !self.units[crate::map::index(slot)].deleted {
                self.list_on_tiles(slot);
                // Slot 32: a building clears the scenery under it (`crate::cleared_ground`).
                self.clear_ground(slot);
            }
            if UnitList::is_projectile(slot) {
                // Made in the tick, it has not moved: the tile it was made on.
                let key = self.unit_list.keys[slot as usize];
                let hint = self.unit_list.pending_hints[at];
                let hint = (hint != UNLINKED && self.unit_list.is_linked(hint)).then_some(hint);
                self.unit_list.place(slot, key, hint);
                continue;
            }
            let complex = slot < self.unit_count && self.takes_list_place(slot);
            if complex && !self.units[crate::map::index(slot)].deleted {
                let key = self.list_key(slot);
                // A hint off the list (one the port could not place) leaves the unit to its key
                // alone **[port: the original's hints are always on it]**.
                let hint = self.unit_list.pending_hints[at];
                let hint = (hint != UNLINKED && self.unit_list.is_linked(hint)).then_some(hint);
                self.unit_list.place(slot, key, hint);
            }
        }
        self.unit_list.pending_count = 0;
        let places = u32::try_from(PROJECTILE_PLACES).expect("a few places");
        assert!(self.unit_list.len() <= self.unit_count + places, "a place a unit at most");
        count
    }

    /// The `list_place` for a projectile just made on `tile`, its launcher's slot the `hint`, if
    /// one launched it: in a tick it waits for the tick's end, outside one it is placed at once; 0
    /// when no place is free.
    pub(crate) fn list_projectile(&mut self, tile: (i32, i32), hint: Option<u32>) -> u16 {
        let list_place = self.place_listed(tile, hint);
        self.stamp_projectile(list_place);
        assert!(usize::from(list_place) <= PROJECTILE_PLACES, "a place or none");
        assert!(list_place == 0 || self.unit_list.stamp(list_place) == self.contacts.listings);
        list_place
    }

    /// The projectile at `list_place` came onto a tile: it goes to the head of the tile's list
    /// (`EEUnit::SetTile` 00616f9d, which leaves one that keeps its tile where it was).
    pub(crate) fn stamp_projectile(&mut self, list_place: u16) {
        assert!(usize::from(list_place) <= PROJECTILE_PLACES, "a place or none");
        let Some(place) = list_place.checked_sub(1) else { return };
        self.contacts.listings += 1;
        self.unit_list.stamps[usize::from(place)] = self.contacts.listings;
        assert!(self.contacts.listings > 0, "a stamp");
    }

    /// A place on the list for a projectile or a patrol point ([`World::list_projectile`]).
    fn place_listed(&mut self, tile: (i32, i32), hint: Option<u32>) -> u16 {
        let list_place = self.unit_list.take_place(tile);
        let Some(slot) = projectile_slot(list_place) else { return 0 };
        if self.added.ticking {
            self.unit_list.queue(slot, hint);
        } else {
            let hint = hint.filter(|h| self.unit_list.is_linked(*h));
            self.unit_list.place(slot, tile.0, hint);
        }
        assert_eq!(self.unit_list.keys[slot as usize], tile.0, "made on its tile");
        assert!(self.added.ticking || self.unit_list.is_linked(slot), "placed outside a tick");
        list_place
    }

    /// The projectile at `list_place` now stands on `tile` (`EEUnit::SetTile` 00616f9d from its
    /// movement's commit): resorted when its tile x changed (`ResortUnit` 005310b3).
    pub(crate) fn projectile_moved(&mut self, list_place: u16, tile: (i32, i32)) {
        let Some(slot) = projectile_slot(list_place) else { return };
        let place = usize::from(list_place - 1);
        if (self.unit_list.keys[slot as usize], self.unit_list.rows[place]) != tile {
            self.stamp_projectile(list_place);
        }
        let list = &mut *self.unit_list;
        list.rows[place] = tile.1;
        if !list.is_linked(slot) {
            // Waiting for the tick's end, it is placed with this tile.
            list.keys[slot as usize] = tile.0;
        } else if list.key(slot) != tile.0 {
            list.resort(slot, tile.0);
        }
        assert_eq!(list.keys[slot as usize], tile.0, "the key follows the tile");
        assert_eq!(list.rows[usize::from(list_place - 1)], tile.1, "and the row");
    }

    /// The projectile `id` at `list_place` struck or died: it leaves the list with the tick's
    /// deletions ([`World::delete_gone_projectiles`]), and its owner's list, which it joined at
    /// its launch, with them (`crate::owner_lists`).
    pub(crate) fn projectile_gone(&mut self, id: u32, list_place: u16) {
        // One whose place its remains took over stays on both lists with them.
        if projectile_slot(list_place).is_none() {
            return;
        }
        self.projectile_target_gone(id);
        self.list_point_deleted(id);
        let list = &mut *self.unit_list;
        assert!((list.leaving_count as usize) < PROJECTILE_PLACES, "a place leaves once");
        list.leaving[list.leaving_count as usize] = list_place - 1;
        list.leaving_count += 1;
        assert!(list.leaving_count as usize + list.free_count as usize <= PROJECTILE_PLACES);
    }

    /// The `list_place` for a patrol point just made on `tile`, as [`World::list_projectile`]
    /// gives a projectile's. Past [`POINT_PLACES`] the game stops: a point left off the list
    /// would part the game from the original's in silence.
    pub(crate) fn list_point(&mut self, tile: (u16, u16)) -> u16 {
        let free = self.unit_list.free_count;
        assert!(
            free as usize > SHOT_PLACES,
            "the patrol points' places are full: {free} free, {SHOT_PLACES} of them the shots', and \
             {POINT_PLACES} the points'"
        );
        let tile = (i32::from(tile.0), i32::from(tile.1));
        let list_place = self.place_listed(tile, None);
        assert!(list_place > 0, "a place");
        list_place
    }

    /// The `list_place` of a patrol point on `tile` that no table names, as those of the patrols
    /// the players ordered are ([`crate::patrol::Point`] keeps no place); 0 for none. Two such
    /// points on one tile are told apart by nothing **[port: the lower place first]**.
    pub(crate) fn patrol_point_place(&self, tile: (u16, u16)) -> u16 {
        let list = &*self.unit_list;
        let tile = (i32::from(tile.0), i32::from(tile.1));
        let named = |place: u16| {
            list.leaving[..list.leaving_count as usize].contains(&(place - 1))
                || self.town_points().iter().any(|p| p.list_place == place)
                || self.shots().iter().any(|s| s.list_place == place)
                || self.remains().iter().any(|r| r.list_place == place)
        };
        let places = u16::try_from(PROJECTILE_PLACES).expect("asserted below u16::MAX");
        let found = (1..=places).find(|place| {
            let slot = FIRST_PROJECTILE + u32::from(*place) - 1;
            list.is_linked(slot) && list.projectile_tile(slot) == tile && !named(*place)
        });
        let list_place = found.unwrap_or(0);
        assert!(list_place <= places, "a place or none");
        assert!(projectile_slot(list_place).is_none_or(|s| list.is_linked(s)), "on the list");
        list_place
    }

    /// The patrol point at `list_place` was deleted (killed and queued for delete,
    /// `FUN_0055fd76`): it leaves with the tick's deletions, or at once when no tick runs, so
    /// that none waits between ticks **[port]**.
    pub(crate) fn listed_point_gone(&mut self, list_place: u16) {
        let Some(slot) = projectile_slot(list_place) else { return };
        let list = &mut *self.unit_list;
        assert!((list.leaving_count as usize) < PROJECTILE_PLACES, "a place leaves once");
        assert!(self.added.ticking || list.is_linked(slot), "placed when it was made");
        list.leaving[list.leaving_count as usize] = list_place - 1;
        list.leaving_count += 1;
        if !self.added.ticking && !self.town_lists.flushing() {
            self.delete_gone_projectiles();
        }
    }

    /// The patrol points a save of before version 319 kept off the list, placed on it: the
    /// towns' and then the groups', whose order on it such a save does not say. Returns how many.
    pub(crate) fn list_older_points(&mut self) -> u32 {
        assert!(!self.added.ticking, "between ticks");
        let mut placed = 0u32;
        for at in 0..self.town_points().len() {
            let point = self.town_points()[at];
            if !point.waiting {
                self.patrols.town.points[at].list_place = self.list_point(point.tile);
                placed += 1;
            }
        }
        for slot in 0..u8::try_from(crate::patrol::GROUPS_MAX).expect("a byte's") {
            let group = self.patrols[usize::from(slot)];
            if !group.live || group.town {
                continue;
            }
            for at in 0..usize::from(group.count) {
                let point = self.patrols.points(slot)[at];
                // A point the original's file held is a unit of the table, listed as one.
                if self.unit(point.id).is_none() {
                    let _ = self.list_point(point.tile);
                    placed += 1;
                }
            }
        }
        assert!(self.unit_list.sorted(), "the list keeps its order");
        placed
    }

    /// The projectiles gone in the tick leave the list, and their places are free again
    /// (`DeleteQueuedUnits` 0055f947).
    pub(crate) fn delete_gone_projectiles(&mut self) {
        let list = &mut *self.unit_list;
        for at in 0..list.leaving_count as usize {
            let place = list.leaving[at];
            list.remove(FIRST_PROJECTILE + u32::from(place));
            list.free[list.free_count as usize] = place;
            list.free_count += 1;
        }
        list.leaving_count = 0;
        assert!(list.free_count as usize <= PROJECTILE_PLACES, "a place each");
    }

    /// Whether `player` sees the projectile at `slot` on the list
    /// (`IsUnitVisibleToPlayer_00631b64` with whole-map sight counting, as EnemyUnitInLOS asks
    /// it): with its sight off, always; otherwise its tile on the map and seen, or the whole
    /// map seen. A projectile's class is one tile and never cloaks, so the tile alone answers.
    pub(crate) fn projectile_visible_to(&self, slot: u32, player: u8) -> bool {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        if !self.sight_on(player) {
            return true;
        }
        let (x, y) = self.unit_list.projectile_tile(slot);
        let side = self.map().side();
        let visible = match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) if x < side && y < side => {
                self.sees_all(player) || self.map().visibility(u32::from(player), x, y) >= 2
            }
            _ => false,
        };
        assert!(UnitList::is_projectile(slot), "a projectile's place");
        visible
    }

    /// The tile listing, region cell and contacts of unit `index`, made in the tick, at the
    /// tick's end ([`World::place_queued_units`]): the port's listing stamp and contacts
    /// (`World::relist`) and region stamp (`World::region_moved`) for a unit on the map.
    fn list_on_tiles(&mut self, index: u32) {
        let on_map = self.hot[crate::map::index(index)].tile != crate::contacts::END;
        if on_map {
            self.relist(index, true);
            self.region_moved(index, crate::contacts::END);
        }
        let unit = &self.units[crate::map::index(index)];
        assert!(!on_map || unit.listed != 0 || unit.deleted, "listed on its tiles");
        assert!(on_map || unit.regioned == 0, "off the map, in no cell");
    }

    /// Runs `make` with `hint` as the unit its new units are placed from on the list: the
    /// argument `EEUnitClass::CreateUnit` (0061eb9d) and `CreateUnitAtTile` (0061ed60) pass on
    /// to the world's queue (`QueueUnitForWorldAdd_0053b8e7`). A building training a unit passes
    /// itself (`UpdateProduction_00624df8`), an airport's pieces the airport and then each the
    /// piece before (`PlaceAirportPieces_0061f0de`); every other maker passes none.
    pub(crate) fn with_list_hint<T>(&mut self, hint: u32, make: impl FnOnce(&mut Self) -> T) -> T {
        assert!(hint < self.unit_count, "a unit of the table");
        assert_eq!(self.unit_list.hint, UNLINKED, "one maker at a time");
        self.unit_list.hint = hint;
        let made = make(self);
        self.unit_list.hint = UNLINKED;
        made
    }

    /// `EEUnit::SetTile` (00616f9d) resorting unit `index` when its tile x changed
    /// (`ResortUnit` 005310b3); a unit waiting for its placement has no place to leave.
    pub(crate) fn resort_unit(&mut self, index: u32) {
        if !self.unit_list.is_linked(index) {
            return;
        }
        let key = self.list_key(index);
        if key != self.unit_list.key(index) {
            self.unit_list.resort(index, key);
        }
        assert!(self.unit_list.is_linked(index), "still on the list");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::boxed::Box;
    use std::vec::Vec;

    fn list(keys: &[(u32, i32)]) -> Box<UnitList> {
        let mut list = Box::new(UnitList::EMPTY);
        for (slot, key) in keys {
            list.place(*slot, *key, None);
        }
        list
    }

    fn slots(list: &UnitList) -> Vec<u32> {
        let mut order = Vec::new();
        list.order(&mut |slot| order.push(slot));
        order
    }

    /// Placed with no hint, a unit goes after every lower key and before every equal one, so
    /// a column runs from the unit placed last (`RelistUnitsAfterRestore_005313d6`, as the
    /// start's twenty pushes of neoee-17 showed, `notes/parity.md` 7.4). With a hint on its key
    /// it goes right after the hint; with a hint further on, after the equal ones before it;
    /// with one further back, before the equal ones after it.
    #[test]
    fn placing_follows_the_key_and_the_hint() {
        let mut list = list(&[(0, 5), (1, 3), (2, 5), (3, 7)]);
        assert_eq!(slots(&list), [1, 2, 0, 3], "a column from the last placed");
        list.place(4, 5, Some(2));
        assert_eq!(slots(&list), [1, 2, 4, 0, 3], "right after the hint on its key");
        list.place(5, 5, Some(3));
        assert_eq!(slots(&list), [1, 2, 4, 0, 5, 3], "back from a later hint, after the equal");
        list.place(6, 5, Some(1));
        assert_eq!(slots(&list), [1, 6, 2, 4, 0, 5, 3], "on from an earlier hint, before them");
        assert!(list.sorted());
        assert_eq!(list.len(), 7);
    }

    /// ResortUnit: a unit alone stays; one moving within reach of its neighbours' keys keeps
    /// its place; a first unit moving onto its next unit's column goes behind it; a unit moving
    /// past several goes to its new column's front from behind, or its back from ahead; one
    /// moving below every key goes first. The list stays sorted.
    #[test]
    fn resorting_walks_from_the_old_neighbours() {
        let mut alone = list(&[(0, 4)]);
        assert!(!alone.resort(0, 9), "alone, it stays");
        assert_eq!(alone.key(0), 9);
        let mut list = list(&[(0, 2), (1, 4), (2, 6), (3, 8)]);
        assert_eq!(slots(&list), [0, 1, 2, 3]);
        list.resort(1, 5);
        assert_eq!(slots(&list), [0, 1, 2, 3], "between its neighbours' keys");
        list.resort(0, 5);
        assert_eq!(slots(&list), [1, 0, 2, 3], "the first onto its next's column, behind it");
        list.resort(3, 5);
        assert_eq!(slots(&list), [1, 0, 3, 2], "from behind, after the equal keys");
        list.resort(1, 6);
        assert_eq!(slots(&list), [0, 3, 1, 2], "from ahead, before the equal key");
        list.resort(2, 1);
        assert_eq!(slots(&list), [2, 0, 3, 1], "below every key, first");
        assert!(list.sorted());
        list.remove(3);
        assert_eq!(slots(&list), [2, 0, 1]);
        assert!(!list.is_linked(3));
    }

    /// The world keeps the list as its units are made and move: units placed outside a tick go
    /// in at once by key; a move within the column keeps the place, a first unit moving onto
    /// the next one's column goes behind it; a unit made in a tick waits for the tick's end
    /// and goes before the equal keys; a deleted unit leaves.
    #[test]
    fn the_world_keeps_its_list_as_units_move() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(2);
        let at = |world: &World<'_>, x: f32| {
            let id = world.units().iter().position(|u| u.x == x).unwrap();
            u32::try_from(id).unwrap()
        };
        for x in [3.5, 5.5, 7.5] {
            world.spawn(1, 1, x, 4.5, None).unwrap();
        }
        let (a, b, c) = (at(&world, 3.5), at(&world, 5.5), at(&world, 7.5));
        assert_eq!(slots(world.unit_list), [a, b, c], "by key");
        world.unit_mut(b).x = 7.6;
        world.moved(b);
        assert_eq!(slots(world.unit_list), [a, b, c], "within reach of its neighbours' keys");
        world.unit_mut(a).x = 7.4;
        world.moved(a);
        assert_eq!(slots(world.unit_list), [b, a, c], "the first behind its next on its column");
        world.added.ticking = true;
        world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let d = at(&world, 5.5);
        assert!(!world.unit_list.is_linked(d), "waiting for the tick's end");
        assert_eq!(world.place_queued_units(), 1);
        world.added.ticking = false;
        assert_eq!(slots(world.unit_list), [d, b, a, c], "before every greater key");
        assert!(world.unit_list.sorted());
        world.unit_list.remove(a);
        assert_eq!(world.unit_list.len(), 3);
    }

    /// A maker's hint places its unit from the hinted one, right after it on an equal key, at
    /// the tick's end as at once; the hint is spent on the one unit, so the next unit made goes
    /// before every equal key again (`UpdateProduction_00624df8` passing its building). Units
    /// made in a tick go on their tiles and region cells only at its end
    /// (`RelistUnitsAfterRestore_005313d6`).
    #[test]
    fn a_hint_places_the_unit_after_its_maker() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(2);
        let a = world.spawn(1, 1, 5.5, 2.5, None).unwrap();
        let b = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
        let (a, b) = (world.index_of(a).unwrap(), world.index_of(b).unwrap());
        assert_eq!(slots(world.unit_list), [b, a], "the last placed first");
        let c = world.with_list_hint(b, |w| w.spawn(1, 1, 5.5, 6.5, None)).unwrap();
        let c = world.index_of(c).unwrap();
        assert_eq!(slots(world.unit_list), [b, c, a], "right after its maker");
        world.added.ticking = true;
        let d = world.with_list_hint(a, |w| w.spawn(1, 1, 5.5, 3.5, None)).unwrap();
        let e = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let (d, e) = (world.index_of(d).unwrap(), world.index_of(e).unwrap());
        let stamps = |world: &World<'_>| {
            (world.units()[d as usize].listed, world.units()[e as usize].regioned)
        };
        assert_eq!(stamps(&world), (0, 0), "on no tile and in no cell until the tick's end");
        assert_eq!(world.place_queued_units(), 2);
        assert!(stamps(&world).0 > 0 && stamps(&world).1 > 0, "listed at the tick's end");
        assert_eq!(slots(world.unit_list), [e, b, c, a, d], "a hint each, then none");
        assert_eq!(world.unit_list.hint, UNLINKED, "spent");
    }

    /// An archer and its target on the fixture's land (complex units), the archer's class
    /// firing a ballistic projectile (class 3, unit class 9) once.
    fn archery() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[3].unit_class = 9;
        fixture
    }

    /// The list slot of shot `at`.
    fn shot_slot(world: &World<'_>, at: usize) -> u32 {
        let place = world.shots[at].list_place;
        assert!(place > 0, "a shot on the list");
        FIRST_PROJECTILE + u32::from(place) - 1
    }

    /// A projectile is a complex unit on the world's list, placed from its launcher: launched in
    /// a tick it waits for the tick's end and goes right after the launcher on its column (as
    /// 0x0100002e after 0x0100000c in the hunt's raids 2005, tick 2,928), before the launcher's
    /// other neighbours; as it flies its key follows its tile x, resorting it past the units
    /// between; when it strikes, it stays on the list until the tick's deletions, and its place is
    /// free again.
    #[test]
    fn projectiles_ride_the_list_as_they_fly() {
        let mut fixture = archery();
        let mut world = fixture.world(7);
        let archer = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        let between = world.spawn(2, 1, 5.5, 2.5, None).unwrap();
        world.set_war(1, 2, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let b = world.index_of(between).unwrap();
        assert_eq!(slots(world.unit_list), [a, b, t], "by key");
        world.added.ticking = true;
        world.strike(a, t);
        assert_eq!(world.shot_count, 1, "launched");
        let shot = shot_slot(&world, 0);
        assert!(!world.unit_list.is_linked(shot), "waiting for the tick's end");
        world.place_queued_units();
        world.added.ticking = false;
        let key = world.shot_tile(&world.shots[0]).0;
        assert_eq!(world.unit_list.key(shot), key, "the tile it was made on");
        assert_eq!(key, 3, "at the archer's muzzle");
        assert_eq!(slots(world.unit_list), [a, shot, b, t], "right after its launcher");
        let mut passed = false;
        for _ in 0..60 {
            world.step();
            if world.shot_count == 0 {
                break;
            }
            let shot = shot_slot(&world, 0);
            assert_eq!(world.unit_list.key(shot), world.shot_tile(&world.shots[0]).0);
            let order = slots(world.unit_list);
            let at = |slot: u32| order.iter().position(|s| *s == slot).unwrap();
            passed |= at(shot) > at(b);
            assert!(world.unit_list.sorted(), "the list stays sorted");
        }
        assert!(passed, "resorted past the unit between");
        assert_eq!(world.shot_count, 0, "it struck");
        assert_eq!(slots(world.unit_list), [a, b, t], "and left with the tick's deletions");
        assert_eq!(world.unit_list.free_count as usize, PROJECTILE_PLACES, "its place free");
    }

    /// EnemyUnitInLOS's first neighbour can be a projectile, whose visibility is its tile's:
    /// seen by the launcher's owner at the muzzle, not by a player with no sight of it, unless
    /// that player's sight is off or it sees the whole map.
    #[test]
    fn a_projectile_is_seen_on_its_tile() {
        let mut fixture = archery();
        let mut world = fixture.world(7);
        // The world's sight, off in a new game, starts on here.
        world.set_sight(0, true);
        let archer = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        world.set_war(1, 2, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        let shot = shot_slot(&world, 0);
        assert!(world.unit_list.is_linked(shot), "placed at once outside a tick");
        let (x, y) = world.unit_list.projectile_tile(shot);
        let unseen = world.map().visibility(0, x.unsigned_abs(), y.unsigned_abs()) < 2;
        assert!(world.projectile_visible_to(shot, 1), "its owner sees its muzzle");
        assert_eq!(world.projectile_visible_to(shot, 0), !unseen, "the tile answers");
        assert!(unseen, "nature has no sight there");
        world.set_sees_all(0, true);
        assert!(world.projectile_visible_to(shot, 0), "the whole map seen");
        world.set_sees_all(0, false);
        world.set_sight(0, false);
        assert!(world.projectile_visible_to(shot, 0), "sight off sees everything");
    }

    /// A save's order is appended back as it was written.
    #[test]
    fn an_order_appends_back() {
        let list = list(&[(0, 5), (1, 3), (2, 5)]);
        let mut copy = Box::new(UnitList::EMPTY);
        let mut last = None;
        list.order(&mut |slot| {
            assert!(copy.append(slot, (list.key(slot), 0), last));
            last = Some(slot);
        });
        assert_eq!(slots(&copy), slots(&list));
        assert!(!copy.append(0, (5, 0), last), "once");
        copy.reset();
        assert!(copy.is_empty());
    }

    /// A unit more than a tick places stops the game.
    #[test]
    #[should_panic(expected = "the units a tick places are full: 8192, 8192 fit")]
    fn a_unit_past_a_ticks_room_stops_the_game() {
        let mut list = Box::new(UnitList::EMPTY);
        for slot in 0..=8192 {
            list.queue(slot, None);
        }
    }

    /// A save's word of a slot below 65,536 is the slot, of a projectile's place 65,536 and the
    /// place, as when no table held more, and of a slot from there on one past them; each word
    /// reads back as its slot, and one past them all as none.
    #[test]
    fn a_saves_words_stand_for_the_slots() {
        let places = u32::try_from(PROJECTILE_PLACES).unwrap();
        assert_eq!((saved_word(0), saved_word(65_535)), (0, 65_535), "as they were");
        assert_eq!(saved_word(FIRST_PROJECTILE), 65_536, "the first place, as it was");
        assert_eq!(saved_word(65_536), 65_536 + places, "past the places");
        let all = u32::try_from(SLOTS_ALL).unwrap();
        for slot in (0..all).step_by(97).chain([65_535, 65_536, FIRST_PROJECTILE - 1, all - 1]) {
            assert_eq!(slot_saved(saved_word(slot), PROJECTILE_PLACES), Some(slot));
        }
        assert_eq!(slot_saved(all, PROJECTILE_PLACES), None, "no slot's");
    }
}
