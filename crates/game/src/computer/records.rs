//! The unit manager's records (`EECPUnitManager`, `notes/computer_players.md` 3.4.2): for each
//! object a computer player owns units of, the units in the manager's order.
//!
//! **The map** **[sure]**. The manager keeps a map from object id (`class+0x4b8`) to a record,
//! an MSVC deque of unit pointers. `FUN_0048f8af(object)` is the record or none,
//! `FUN_0048f885(object)` its size. A record is never erased: one whose units are all lost
//! stays, empty, which the readers tell apart from no record at all.
//!
//! **Registering** (`RegisterUnit` 004905df) **[sure]**: a complex unit (`+0x30`; a street lamp
//! or a tree is none) whose unit class is not a projectile's (9, 11, 12) and whose object is not
//! the path point (0xdf). With no record of its
//! object, one is made holding it, and while the base is unset a unit that is not a building
//! sets the base to its tile: the build manager's base (`+0x130 → +0x3c`, `+300`, `+0x130`,
//! -10000 at first) is set here and nowhere else. A unit held off the map (a loaded passenger or
//! garrison) has tile -10000 itself, so the base stays unset, and the next object's first unit
//! sets it. A record not yet holding the unit takes a
//! non-building, or any unit while the base is unset, at the back; a building goes before the
//! first unit farther from the base than itself (the squared tile distance in integers,
//! `FUN_00409914`), so a record of buildings stays nearest the base first, ties in registration
//! order. Last, a non-building takes one off the units in training while any are counted.
//! Every unit gained is registered (`ChooseRally` 0046e0b9, foundations included); when the
//! player is set active (`SetActive` 0043f3e7) and after a load (0048ffa8), every unit of the
//! player's list from its head (`RegisterAllPlayerUnits` 0048fab5).
//!
//! **Unregistering** (`RequeueDeadUnit` 00490866, from the lost hook) **[sure]**: the same
//! tests, and the unit erased from its record.
//!
//! The original rebuilds them as a file loads, each living unit registered as the file makes it
//! (0046e0b9, [`World::register_made`]), then all of them again (0048ffa8), in the players'
//! lists' order and with the units in training counted down again, so a game loaded plays on
//! differently from one never saved; the port saves them, so that a save resumes exactly
//! **[port]**. A player with no unit but
//! buildings at its start keeps the port's base until its first other unit **[port: the
//! original's base is unset until then, which the searches around it test]**.

use crate::classes::CLASS_COUNT_MAX;
use crate::units::{Item, UNIT_COUNT_MAX};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The units the records hold in all, every computer player's together: every unit there may be,
/// since the original's records grow (`RegisterUnit` 004905df).
const ENTRIES_MAX: usize = UNIT_COUNT_MAX as usize;
/// A bit per object, for the records made.
const OBJECT_WORDS: usize = CLASS_COUNT_MAX / 64;
/// The unit classes never registered: projectiles (9, 11 and 12).
const PROJECTILE_UNIT_CLASSES: [i32; 3] = [9, 11, 12];
/// The object never registered: the path point (`dbobjects` 223).
const PATH_POINT: u16 = 0xdf;
/// The units of a player's list registered at a time.
const BATCH: usize = 1024;
/// The units of one area's record a new building shares its training with **[port]**: the
/// original's list grows, so one more stops the game.
const LISTED_MAX: usize = 4096;

/// The building types the civilization manager counts (`Computers::check_building_counts`).
pub(super) const COUNTED_KINDS: usize = 16;

const _: () = assert!(PLAYER_COUNT_MAX <= 32, "the unset bits fit a word");
const _: () = assert!(CLASS_COUNT_MAX % 64 == 0, "whole words of objects");

/// One unit of a record: its owner, its object and its id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    id: u32,
    object: u16,
    owner: u8,
}

/// Every computer player's records, as one list: a record's units are the entries of its owner
/// and object, in the list's order.
#[derive(Debug)]
pub(crate) struct Records {
    entries: [Entry; ENTRIES_MAX],
    count: u32,
    /// A bit per object with a record, by player: made once, never erased.
    made: [[u64; OBJECT_WORDS]; PLAYER_COUNT_MAX],
    /// Whether the records were built since the world was made or loaded.
    built: bool,
    /// Whether each player's base is still unset (-10000 in the original).
    unset: [bool; PLAYER_COUNT_MAX],
    /// What the units a player had as its saved game loaded added to each counted type's units
    /// waiting on it (`Computers::check_building_counts`, a column each). The original counts
    /// them twice: once as each is gained (`ChooseRally` 0046e0b9) and once more in the walk
    /// that ends the load (0046db0e), and keeps no count in the file. A loss takes one off, so
    /// the second stays for good. While a player is not active its managers hear of no unit
    /// gained or lost (0043f702, 0043f736), so its count stands and all of it is here, its own
    /// units' part included; as it is active again that part is what the units then add, so what
    /// is left here may be less than none ([`World::count_stands`]).
    twice: [[i32; COUNTED_KINDS]; PLAYER_COUNT_MAX],
    /// The units a load killed as stranded before the records were built, and how many
    /// ([`World::unregister_stranded`]): empty in play.
    stranded: ([u32; STRANDED_MAX], usize),
    /// Where each of them stood in the entries as it was taken out, `None` for one that had no
    /// place: read again as their loss is settled, in the same call of the start.
    stood: [Option<(u32, Entry)>; STRANDED_MAX],
    /// While that loss is settled, the place in the list of the first still to die.
    settling: Option<usize>,
}

/// The stranded units remembered at most: every unit there may be, since the original kills any
/// number of them (`KillStrandedUnits` 00557585 walks the whole of a vector that grows).
const STRANDED_MAX: usize = UNIT_COUNT_MAX as usize;

/// The most that is counted beside a player's units, either way: far past every unit of a game,
/// each counting twice for a type and that doubled by a load.
const COUNT_MAX: u32 = 1 << 24;

/// Whether a load counted a player's units a second time for any type.
fn any(kinds: &[i32; COUNTED_KINDS]) -> bool {
    *kinds != [0; COUNTED_KINDS]
}

impl Records {
    #[allow(clippy::large_stack_arrays, reason = "built once, in the world's tables")]
    pub(crate) const EMPTY: Records = Records {
        entries: [Entry { id: 0, object: 0, owner: 0 }; ENTRIES_MAX],
        count: 0,
        made: [[0; OBJECT_WORDS]; PLAYER_COUNT_MAX],
        built: false,
        unset: [false; PLAYER_COUNT_MAX],
        twice: [[0; COUNTED_KINDS]; PLAYER_COUNT_MAX],
        stranded: ([0; STRANDED_MAX], 0),
        stood: [None; STRANDED_MAX],
        settling: None,
    };

    /// Empties the records in place, for a new world (`crate::world_tables`).
    pub(crate) fn reset(&mut self) {
        self.count = 0;
        self.made = [[0; OBJECT_WORDS]; PLAYER_COUNT_MAX];
        self.built = false;
        self.unset = [false; PLAYER_COUNT_MAX];
        self.twice = [[0; COUNTED_KINDS]; PLAYER_COUNT_MAX];
        (self.stranded.1, self.settling) = (0, None);
        assert_eq!(self.count, 0, "empty");
        assert!(!self.built, "to be built");
    }

    /// What decides later play (`crate::world::fields`): the entries in use and the marks.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Records {
            entries: _,
            count,
            made,
            built,
            unset,
            twice,
            stranded: _,
            stood: _,
            settling,
        } = self;
        assert!(settling.is_none(), "settled within one call");
        let stranded = self.waiting();
        assert!(!built || stranded.is_empty(), "taken out as the records are built");
        let live = self.live();
        assert_eq!(live.len(), crate::map::index(*count), "every entry in use");
        assert!(live.iter().all(|entry| entry.owner != 0), "only players' units");
        (live, made, built, unset, twice, stranded)
    }

    /// The units a load stranded that the records, still to be built, are to leave out.
    fn waiting(&self) -> &[u32] {
        let (ids, count) = &self.stranded;
        assert!(*count <= STRANDED_MAX, "within the list");
        &ids[..*count]
    }

    /// Hands `visit` the records as the save keeps them: whether built, each player's unset
    /// base as a bit, the record bits, the count, then each unit's id and its object and owner;
    /// then, for each player whose units a load counted twice (its bit in the first word), those
    /// counts; last, when the second word's bit of the world, which has no base, is set, how many
    /// units the load stranded and their ids.
    pub(crate) fn visit(&self, visit: &mut dyn FnMut(u32)) {
        // The world, slot 0, has no unit manager, so its bit is the first mark's.
        let twice = self.twice.iter().enumerate().filter(|(_, kinds)| any(kinds));
        visit(twice.fold(u32::from(self.built), |bits, (player, _)| bits | 1 << player));
        assert!(!self.unset[0], "the world has no base");
        let unset = self.unset.iter().enumerate().filter(|(_, u)| **u);
        let stranded = self.waiting();
        let first = u32::from(!stranded.is_empty());
        visit(unset.fold(first, |bits, (player, _)| bits | 1 << player));
        for word in self.made.iter().flatten() {
            visit(u32::try_from(word & 0xffff_ffff).expect("a low word"));
            visit(u32::try_from(word >> 32).expect("a high word"));
        }
        visit(self.count);
        for entry in self.live() {
            visit(entry.id);
            visit(u32::from(entry.object) | u32::from(entry.owner) << 16);
        }
        for kinds in self.twice.iter().filter(|kinds| any(kinds)) {
            kinds.iter().for_each(|count| visit(u32::from_ne_bytes(count.to_ne_bytes())));
        }
        if !stranded.is_empty() {
            visit(u32::try_from(stranded.len()).expect("a bounded list"));
            stranded.iter().for_each(|id| visit(*id));
        }
        assert!(crate::map::index(self.count) <= ENTRIES_MAX, "within the list");
        assert!(self.live().iter().all(|e| e.owner != 0), "only players' units");
    }

    /// Reads what [`Records::visit`] wrote, word by word from `next`, taking it when `write`;
    /// `None` for words no game writes (a count past the list, an owner past the players or
    /// the world's, an unknown flag, stranded units with the records built), and then nothing is
    /// taken. A save before version 298 has no bit of the counts of a load, and one before 337
    /// none of the units it stranded.
    pub(crate) fn restore(
        &mut self,
        next: &mut dyn FnMut() -> Option<u32>,
        write: bool,
    ) -> Option<()> {
        let built = next()?;
        let unset = next()?;
        if built >> PLAYER_COUNT_MAX != 0 || unset >> PLAYER_COUNT_MAX != 0 {
            return None;
        }
        let mut made = [[0u64; OBJECT_WORDS]; PLAYER_COUNT_MAX];
        for word in made.iter_mut().flatten() {
            let low = u64::from(next()?);
            *word = low | u64::from(next()?) << 32;
        }
        let count = next()?;
        if crate::map::index(count) > ENTRIES_MAX {
            return None;
        }
        for at in 0..crate::map::index(count) {
            let id = next()?;
            let packed = next()?;
            let owner = u8::try_from(packed >> 16).ok();
            let owner = owner.filter(|o| *o != 0 && usize::from(*o) < PLAYER_COUNT_MAX)?;
            let object = u16::try_from(packed & 0xffff).expect("sixteen bits");
            if write {
                self.entries[at] = Entry { id, object, owner };
            }
        }
        let players = built & !1;
        let mut twice = [[0i32; COUNTED_KINDS]; PLAYER_COUNT_MAX];
        for (_, kinds) in twice.iter_mut().enumerate().filter(|(p, _)| players >> p & 1 == 1) {
            for count in kinds {
                *count = i32::from_ne_bytes(next()?.to_ne_bytes());
                if count.unsigned_abs() > COUNT_MAX {
                    return None;
                }
            }
        }
        // Never those of the file it is loaded over, whose own records may not be built yet.
        let mut stranded = 0usize;
        if unset & 1 == 1 {
            stranded = crate::map::index(next()?);
            if built & 1 == 1 || stranded == 0 || stranded > STRANDED_MAX {
                return None;
            }
            for at in 0..stranded {
                let id = next()?;
                if write {
                    self.stranded.0[at] = id;
                }
            }
        }
        if !write {
            return Some(());
        }
        (self.twice, self.stranded.1) = (twice, stranded);
        self.built = built & 1 == 1;
        for (player, flag) in self.unset.iter_mut().enumerate().skip(1) {
            *flag = unset >> player & 1 == 1;
        }
        self.made = made;
        self.count = count;
        assert!(crate::map::index(self.count) <= ENTRIES_MAX, "within the list");
        assert!(self.live().iter().all(|e| e.owner != 0), "only players' units");
        Some(())
    }

    /// The entries in use.
    fn live(&self) -> &[Entry] {
        let live = &self.entries[..crate::map::index(self.count)];
        assert!(live.len() <= ENTRIES_MAX, "within the list");
        live
    }

    /// Where unit `id` lies in the list, if registered.
    fn find(&self, id: u32) -> Option<usize> {
        let at = self.live().iter().position(|e| e.id == id);
        assert!(id != 0 || at.is_none(), "no unit has id 0");
        at
    }

    /// Puts `entry` at place `at`, the later entries moving up one.
    fn insert(&mut self, at: usize, entry: Entry) {
        let count = crate::map::index(self.count);
        assert!(at <= count, "within the list or at its end");
        assert!(count < ENTRIES_MAX, "a unit of the table at most once");
        self.entries.copy_within(at..count, at + 1);
        self.entries[at] = entry;
        self.count += 1;
    }

    /// Takes the entry at place `at` out, the later entries moving down one.
    fn erase(&mut self, at: usize) {
        let count = crate::map::index(self.count);
        assert!(at < count, "an entry in use");
        self.entries.copy_within(at + 1..count, at);
        self.count -= 1;
        assert_eq!(crate::map::index(self.count), count - 1, "one fewer");
    }

    /// Whether `player` has a record of `object`, empty or not.
    fn made(&self, player: u8, object: u16) -> bool {
        let words = &self.made[usize::from(player)];
        let word = words.get(usize::from(object) / 64).copied().unwrap_or(0);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        word >> (object % 64) & 1 == 1
    }
}

impl World<'_> {
    /// Keeps `counts` as what the units `player` had as its saved game loaded were counted a
    /// second time for ([`Records`]'s `twice`), each counted type's.
    pub(super) fn count_loaded_twice(&mut self, player: u8, counts: [i32; COUNTED_KINDS]) {
        assert!(player != 0, "the world counts nothing");
        assert!(self.records.built, "once the player's units are registered");
        self.records.twice[usize::from(player)] = counts;
    }

    /// `player`'s count as its managers stop hearing of its units (`stands`), or hear of them
    /// again: what its units add now is kept with the rest, or taken off it, so that the count
    /// goes on from where it stood.
    pub(super) fn count_stands(&mut self, player: u8, stands: bool) {
        assert!(player != 0, "the world counts nothing");
        let added = super::Computers::units_count(self, player);
        for (count, more) in self.records.twice[usize::from(player)].iter_mut().zip(added) {
            *count += if stands { more } else { -more };
            assert!(count.unsigned_abs() <= COUNT_MAX, "within what a game's units can count");
        }
    }

    /// Makes the counts of the players not active in a port save from before version 347 stand as
    /// `count_stands` keeps them. Such a save holds only what a load counted beside the units,
    /// never when a player was switched off nor the units it had then (its records are emptied,
    /// 0043f3e7), so the count that stood cannot be worked out. The nearest is taken: the units
    /// it has now, right if it gained and lost none since. Active again, it counts on from there.
    pub(crate) fn count_older_stands(&mut self) {
        // Records still to be built count these players as they are built.
        for player in (1u8..).take(PLAYER_COUNT_MAX - 1) {
            let computer = self.computer_state.players[usize::from(player)].is_some();
            if self.records.built && computer && !self.ai_toggle(player, crate::world::AI_ACTIVE) {
                self.count_stands(player, true);
            }
        }
        assert!(self.records.twice[0].iter().all(|count| *count == 0), "the world counts nothing");
        assert!(crate::map::index(self.records.count) <= ENTRIES_MAX, "within the list");
    }

    /// What `player`'s units as its saved game loaded add to the units waiting on the counted
    /// type at `place`, 0 in a game never loaded.
    pub(super) fn counted_twice(&self, player: u8, place: usize) -> i32 {
        assert!(place < COUNTED_KINDS, "a counted type");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.records.twice[usize::from(player)][place]
    }

    /// Whether `player`'s unit manager has a record of `object` (`FUN_0048f8af` not null), one
    /// left empty by its units' loss included.
    pub(crate) fn record_made(&self, player: u8, object: u16) -> bool {
        let made = self.records.made(player, object);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(!made || self.records.built, "records only once built");
        made
    }

    /// `player`'s record of `object`, in its order, by id: empty with no record.
    pub(crate) fn record(&self, player: u8, object: u16) -> impl Iterator<Item = u32> + '_ {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(self.records.count <= UNIT_COUNT_MAX, "within the list");
        let live = self.records.live().iter();
        live.filter(move |e| e.owner == player && e.object == object).map(|e| e.id)
    }

    /// The size of `player`'s record of `object` (`FUN_0048f885`), 0 with none.
    pub(crate) fn record_size(&self, player: u8, object: u16) -> u32 {
        let size = self.record(player, object).count();
        let size = u32::try_from(size).expect("within the table");
        assert!(size == 0 || self.record_made(player, object), "units only in a record made");
        assert!(size <= self.records.count, "within the list");
        size
    }

    /// Builds the records when the computer players start (`SetActive` 0043f3e7) or step first
    /// after a load (0048ffa8): every computer player's units from the head of its list
    /// (`RegisterAllPlayerUnits` 0048fab5). At the game's start each player's base is unset
    /// until a unit sets it; a loaded game keeps its base. A player loaded from one of the
    /// original's files, a bit each in `loaded`, has its living units registered before, in the
    /// order the file made them ([`World::register_made`]).
    pub(crate) fn build_records(&mut self, fresh: bool, loaded: u32) {
        if self.records.built {
            return;
        }
        self.records.built = true;
        for player in 1..PLAYER_COUNT_MAX {
            if self.computer_state.players[player].is_none() {
                continue;
            }
            self.records.unset[player] = fresh;
            if fresh
                && !self.ai_toggle(u8::try_from(player).expect("a slot"), crate::world::AI_ACTIVE)
            {
                // Its units were gained with its constructor's toggle, on.
                self.count_stands(u8::try_from(player).expect("a slot"), true);
            }
            let owner = u8::try_from(player).expect("a player slot");
            if fresh && loaded >> player & 1 == 1 {
                self.register_made(owner);
            }
            // A player loaded with its Active toggle off waits for `SetActive`.
            if self.ai_toggle(owner, crate::world::AI_ACTIVE) {
                self.register_all(owner);
            }
        }
        self.unregister_stranded();
        assert!(self.records.built, "built");
        assert!(self.records.count <= self.unit_count, "each unit once at most");
    }

    /// Registers the living units of a player loaded from one of the original's files as the file
    /// makes them: each is added to its player as it is read, which tells the managers of it
    /// (slot 48, `OnUnitCreated` 0046e0b9, which passes over the dead), so a record has them in
    /// the file's order and not the list's, where all but a bucket's first are turned round
    /// ([`World::owner_nodes_saved`]). The repair pass sorts the citizens by distance alone, and
    /// between two on one tile the earlier in the record goes: in one of the user's saves the
    /// list's order sent another citizen than NeoEE at tick 256. The computer player's own
    /// fields are read after its units, so the Active toggle is still its constructor's, on, and
    /// the units in training, still none, are not counted down. The first that is no building
    /// sets the base.
    ///
    /// A bug of the original's: the file holds the base (`+0x12c`), but its load
    /// (`EECPBuildManager::Load_00467d18`, 00467e78) reads the point into a local and drops it.
    fn register_made(&mut self, player: u8) {
        assert!(self.records.unset[usize::from(player)], "no base yet");
        let slot = usize::from(player);
        let training = self.computer_state.players[slot].as_ref().map(|c| c.in_training);
        let mut done = 0u32;
        for _ in 0..=crate::map::index(UNIT_COUNT_MAX) / BATCH {
            let mut batch = [0u32; BATCH];
            let (mut at, mut taken) = (0u32, 0usize);
            self.owner_nodes_saved(player, &mut |_, node| {
                if at >= done && taken < BATCH {
                    batch[taken] = node;
                    taken += 1;
                }
                at += 1;
            });
            for node in batch[..taken].iter().copied() {
                let unit = self.listed_point(node).is_none();
                if unit && self.units[crate::map::index(node)].hit_points > 0 {
                    self.register_unit(node);
                }
            }
            done += u32::try_from(taken).expect("a batch");
            if taken < BATCH {
                break;
            }
        }
        if let (Some(computer), Some(count)) = (&mut self.computer_state.players[slot], training) {
            computer.in_training = count;
        }
        assert!(player != 0, "the world registers nothing");
        assert!(self.records.count <= self.unit_count, "each unit once at most");
    }

    /// Remembers a unit killed as stranded while the records are not built yet.
    pub(crate) fn note_stranded(&mut self, id: u32) {
        let (ids, count) = &mut self.records.stranded;
        if self.records.built {
            return;
        }
        assert!(*count < STRANDED_MAX, "each unit dies once");
        ids[*count] = id;
        *count += 1;
        // An animal's id may be 0: the first unit of player 0.
        assert_eq!(ids[*count - 1], id, "noted last");
        assert!(*count <= STRANDED_MAX, "within the list");
    }

    /// The units a load stranded that the records, still to be built, are to leave out.
    pub(super) fn stranded_waiting(&self) -> impl Iterator<Item = &crate::units::Unit> {
        // Once they are built, those left wait for `World::settle_stranded` alone.
        let ids = if self.records.built { &[] } else { self.records.waiting() };
        assert!(ids.len() <= STRANDED_MAX, "within the list");
        ids.iter().filter_map(|id| self.unit(*id))
    }

    /// Takes the units a load stranded out of their records: the original registers a player's
    /// units as they load and kills the stranded after (`KillStrandedUnits` 00557585), which
    /// unregisters each (`RequeueDeadUnit` 00490866), while the bodies the file holds are
    /// registered dead and stay. The port strands them before it builds the records. One left in
    /// was a military unit too many: in one of the user's saves an attack group formed at tick
    /// 444 had room for 9 units where NeoEE's had 10.
    ///
    /// The rest of their loss waits for [`World::settle_stranded`].
    fn unregister_stranded(&mut self) {
        assert!(self.records.built, "after they are built");
        for at in 0..self.records.stranded.1 {
            let id = self.records.stranded.0[at];
            let found = self.records.find(id);
            self.records.stood[at] = found.map(|found| {
                (u32::try_from(found).expect("within the list"), self.records.entries[found])
            });
            if let Some(found) = found {
                self.records.erase(found);
            }
            assert!(self.records.find(id).is_none(), "taken out");
        }
    }

    /// Whether the loss of units a load stranded is still to be settled.
    pub(super) fn strandings_wait(&self) -> bool {
        let waits = self.records.stranded.1 > 0;
        assert!(self.records.stranded.1 <= STRANDED_MAX, "within the list");
        assert!(self.records.built || !waits, "once the records are built");
        waits
    }

    /// What the civilization manager's loss hook (`CivManagerOnUnitAttacked` 0046e246) does for
    /// the units a load stranded, in the order they died. `OnUnitKilled` (0043f736) runs it for an
    /// active computer player and asks nothing of the loading flag, but in the port the kill comes
    /// before the players have their seats. So it is made up here, as their file's demand and
    /// queues are in place and before the first command: a builder's site not begun goes to
    /// another citizen or back to the front of its queue (0046569c), what a finished building
    /// was making and was to make is asked for again (00490866), a citizen's cost joins the demand
    /// (0048b2d5), and a building or wall piece is the wall manager's (00499c79). In a LAN game's
    /// save a stranded wall piece was asked for again in NeoEE alone, so its build queue ran a turn
    /// behind the port's and 1,965 ticks later it laid a tower the port did not.
    ///
    /// The original kills one after another, so those still to die stand by as each is lost: they
    /// are back in their records until their turn, a site may be handed to one of them
    /// ([`World::strands_later`]), and its own death then chooses again. All of it happens on the
    /// set-up's clock, which is a step behind the start's.
    pub(super) fn settle_stranded(&mut self) {
        assert!(self.records.built, "after they are built");
        let count = self.records.stranded.1;
        for at in (0..count).rev() {
            if let Some((place, entry)) = self.records.stood[at].take() {
                self.records.insert(crate::map::index(place), entry);
            }
        }
        for at in 0..count {
            self.records.settling = Some(at + 1);
            if let Some(found) = self.records.find(self.records.stranded.0[at]) {
                self.records.erase(found);
            }
            let Some(index) = self.index_of(self.records.stranded.0[at]) else { continue };
            let unit = self.units[crate::map::index(index)];
            assert!(!unit.alive, "a stranded unit is dead");
            let owner = usize::from(unit.owner);
            if self.computer_state.players[owner].is_some()
                && self.ai_toggle(unit.owner, crate::world::AI_ACTIVE)
            {
                self.hand_over_site(&unit);
                self.note_lost_producer(index);
                self.citizen_lost_demand(&unit);
                self.wall_unit_lost(index);
            }
            // The kill then empties its goals (005ed6ac), whose manager looks at a builder's site
            // again whether the player is active or not (`computer::abandoned`).
            self.goals_leave(index);
            if unit.queue_length > 0 {
                self.ruin_keeps_production(index);
            }
        }
        (self.records.stranded.1, self.records.settling) = (0, None);
        assert!(self.records.count <= self.unit_count, "each unit once at most");
    }

    /// Whether unit `id`, a body already, is one the load stranded whose turn to die has not come
    /// yet while the loss of another is settled ([`World::settle_stranded`]): the original has it
    /// alive still.
    pub(crate) fn strands_later(&self, id: u32) -> bool {
        let Some(from) = self.records.settling else { return false };
        let waiting = self.records.waiting();
        assert!(from <= waiting.len(), "a place of the list or its end");
        waiting[from..].contains(&id)
    }

    /// The clock a loss is told by: the game's, but the set-up's while what a load stranded is
    /// settled, since the start runs inside the first step, after the clock moved on by it.
    pub(super) fn loss_milliseconds(&self) -> u32 {
        let now = self.now_milliseconds();
        let late = if self.records.settling.is_some() { self.step_milliseconds() } else { 0 };
        assert!(late < 60_000, "a step of under a minute");
        now.saturating_sub(late)
    }

    /// Whether `player` is a computer player whose units are registered, as they are before a
    /// game's first tick and from a load on ([`World::build_records`]).
    pub(super) fn registers(&self, player: usize) -> bool {
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        let registers = self.records.built && self.computer_state.players[player].is_some();
        assert!(!registers || player != 0, "the world registers nothing");
        registers
    }

    /// `RegisterAllPlayerUnits` (0048fab5): every unit of `player`'s list from its head
    /// registered, and each citizen and fishing boat with hit points alone in gatherer list 0
    /// (`OnUnitCreated_0048b344`).
    fn register_all(&mut self, player: u8) {
        // The list in batches, since registering needs the world (the list's own nodes, the
        // units' and the points', are walked by `World::owner_list`).
        let mut done = 0usize;
        for _ in 0..=crate::map::index(UNIT_COUNT_MAX) / BATCH {
            let mut batch = [0u32; BATCH];
            let mut taken = 0usize;
            for index in self.owner_list(player).skip(done).take(BATCH) {
                batch[taken] = index;
                taken += 1;
            }
            for index in batch[..taken].iter().copied() {
                self.register_unit(index);
                if self.units[crate::map::index(index)].hit_points > 0 {
                    self.gatherers_gained(index);
                }
            }
            done += taken;
            if taken < BATCH {
                break;
            }
        }
        assert!(player != 0, "the world registers nothing");
        assert!(self.records.count <= self.unit_count, "each unit once at most");
    }

    /// `EEComputerPlayer::SetActive` (0043f3e7), by a trigger's AI toggle 0 or a player's
    /// victory or defeat: switched off, its unit manager's records are emptied (`FUN_0048ee0d`),
    /// switched on again, they are built from the player's units; then the toggle. Before the
    /// computer players start only the toggle is set: the start builds the records of those
    /// that are active.
    pub(crate) fn set_computer_active(&mut self, player: u8, on: bool) {
        let slot = usize::from(player);
        assert!(slot < PLAYER_COUNT_MAX, "a player slot");
        let active = self.ai_toggle(player, crate::world::AI_ACTIVE);
        self.set_ai_toggle(player, crate::world::AI_ACTIVE, on);
        if active == on || !self.records.built || self.computer_state.players[slot].is_none() {
            return;
        }
        self.count_stands(player, !on);
        if on {
            self.register_all(player);
            return;
        }
        let count = crate::map::index(self.records.count);
        let mut kept = 0usize;
        for at in 0..count {
            let entry = self.records.entries[at];
            if entry.owner != player {
                self.records.entries[kept] = entry;
                kept += 1;
            }
        }
        self.records.count = u32::try_from(kept).expect("within the list");
        self.records.made[slot] = [0u64; OBJECT_WORDS];
        assert!(kept <= count, "only dropped");
    }

    /// A unit a computer player gains (`ChooseRally` 0046e0b9 → `RegisterUnit` 004905df),
    /// once the records are built. The rest of `ChooseRally`, a citizen's way to the building
    /// held, is [`World::rally_to_held`].
    pub(crate) fn computer_gained(&mut self, index: u32) {
        let owner = usize::from(self.units[crate::map::index(index)].owner);
        if !self.records.built || self.computer_state.players[owner].is_none() {
            return;
        }
        // Slot 48 (0043f702) tells the managers only with the Active toggle on.
        if !self.ai_toggle(self.units[crate::map::index(index)].owner, crate::world::AI_ACTIVE) {
            return;
        }
        assert!(self.units[crate::map::index(index)].alive, "a living unit is gained");
        // One a change of owner left with no hit points is never registered (0046e0b9).
        if self.units[crate::map::index(index)].hit_points > 0 {
            self.register_unit(index);
        }
        assert!(owner != 0, "the world has no computer player");
    }

    /// A projectile a computer player's unit fired, as the player adds it at the tick's end: slot
    /// 48 runs for it as for any unit (0043f702 → `ChooseRally` 0046e0b9, which asks only for hit
    /// points), and `RegisterUnit` (004905df) leaves out only the unit classes 9, 11 and 12. So a
    /// torpedo (class 20, object 288) is a unit gained: it takes one off the units in training,
    /// as a trained unit does, and the manager then asks for one more. The projectile's own
    /// entry is not kept **[port]**: nothing asks for the records of its object, whose units
    /// take no population. Its other hooks do nothing: no technology makes it
    /// (`FUN_0046c777`), and its class joins no personnel (`FUN_00470823`).
    pub(crate) fn computer_gained_shot(&mut self, at: usize) {
        let shot = &self.shots[at];
        let (owner, projectile) = (shot.source.owner, shot.projectile);
        let player = usize::from(owner);
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        if !self.records.built || !self.ai_toggle(owner, crate::world::AI_ACTIVE) {
            return;
        }
        let Some(kind) = self.class(projectile) else { return };
        if PROJECTILE_UNIT_CLASSES.contains(&kind.unit_class) || kind.hit_points < 1 {
            return;
        }
        let (x, y) = self.shot_tile(&self.shots[at]);
        let tile = (x.unsigned_abs(), y.unsigned_abs());
        if self.computer_state.players[player].is_none() {
            return;
        }
        self.one_from_training(player);
        // The first of its object, with no base yet, sets the base, as any unit's does.
        if !self.records.made(owner, projectile) {
            self.records.made[player][usize::from(projectile) / 64] |= 1 << (projectile % 64);
            if core::mem::replace(&mut self.records.unset[player], false) {
                self.set_base(owner, tile);
            }
        }
        assert!(self.records.made(owner, projectile), "its record made");
    }

    /// A unit gained takes one off `player`'s units in training, while any are counted (004905df
    /// at 00490842). A foundation laid in the middle of the player's own think adds every unit it
    /// has waiting (`CreateBuildingFoundation_0062ef8a`, its slot 1), one trained in that tick
    /// among them; the think holds the count then, so it takes the unit off itself
    /// (`super::demand::settle`).
    fn one_from_training(&mut self, player: usize) {
        if self.thinking && usize::from(self.computer_state.cursor) == player {
            self.gained_thinking += 1;
            assert!(crate::map::index(self.gained_thinking) <= self.units.len(), "units made");
            return;
        }
        let slot = self.computer_state.players[player].as_mut().expect("a computer player");
        slot.in_training -= i32::from(slot.in_training > 0);
        assert_eq!(usize::from(slot.player), player, "its own state");
    }

    /// Whether unit `id` is in a computer player's record.
    pub(crate) fn registered(&self, id: u32) -> bool {
        let found = self.records.find(id).is_some();
        assert!(!found || self.records.built, "records only once built");
        assert!(!found || self.records.count > 0, "a record that holds it");
        found
    }

    /// Whether unit `index` is registered at all: neither a projectile's unit class nor the
    /// path point, and not a simple object: `RegisterUnit` asks for the unit's complex part
    /// (`+0x30`) and leaves one without (004905df). Jewel in the East gives a computer player a
    /// street lamp before its first citizen, and its base is the citizen's tile.
    fn registered_kind(&self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let kind = self.class_of(&unit);
        let registered = !PROJECTILE_UNIT_CLASSES.contains(&kind.unit_class)
            && unit.class != PATH_POINT
            && crate::units::is_complex(kind, unit.class);
        assert!(unit.class != PATH_POINT || !registered, "never the path point");
        registered
    }

    /// `RegisterUnit` (004905df) for unit `index` of a computer player's.
    fn register_unit(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let player = usize::from(unit.owner);
        let Some(computer) = &self.computer_state.players[player] else { return };
        let base = computer.base;
        if !self.registered_kind(index) {
            return;
        }
        let building = crate::units::is_building(self.class_of(&unit));
        let entry = Entry { id: unit.id, object: unit.class, owner: unit.owner };
        if !self.records.made(unit.owner, unit.class) {
            let word = &mut self.records.made[player][usize::from(unit.class) / 64];
            *word |= 1 << (unit.class % 64);
            let count = crate::map::index(self.records.count);
            self.records.insert(count, entry);
            // One held stands at tile -10000, and writing that leaves the base unset: a loaded
            // passenger, registered before its transport takes it aboard, sets none.
            if self.records.unset[player] && !building && !unit.held {
                self.records.unset[player] = false;
                self.set_base(unit.owner, self.anchor(&unit));
            }
        } else if self.records.find(unit.id).is_none() {
            let at = if !building || self.records.unset[player] {
                crate::map::index(self.records.count)
            } else {
                self.record_place(unit.owner, unit.class, self.anchor(&unit), base)
            };
            self.records.insert(at, entry);
        }
        // A unit, not a building, takes one off the units in training while any are counted.
        if !building {
            self.one_from_training(player);
        }
        assert!(self.records.find(unit.id).is_some(), "registered");
        assert!(self.records.made(unit.owner, unit.class), "its record made");
    }

    /// Where a building with its low corner at `tile` (`+0x1c`, `+0x20`) goes in `player`'s record of `object`: before the first unit
    /// farther from `base` (`jl` on `FUN_00409914`'s squared distances), else after the
    /// list's last entry.
    fn record_place(&self, player: u8, object: u16, tile: (u32, u32), base: (u32, u32)) -> usize {
        let own = squared_distance(tile, base);
        let live = self.records.live();
        let mut place = live.len();
        for (at, entry) in live.iter().enumerate() {
            if entry.owner != player || entry.object != object {
                continue;
            }
            let Some(other) = self.unit(entry.id) else { continue };
            if own < squared_distance(self.anchor(other), base) {
                place = at;
                break;
            }
        }
        assert!(place <= live.len(), "within the list or at its end");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        place
    }

    /// Whether `player`'s base is set (the build manager's `+0x12c` not -10000): from the first
    /// unit that is not a building its records take. Until then every search round the base
    /// passes (`LaunchAttacks` 0046f4ff, the build, resource and wall managers' searches).
    pub(crate) fn base_set(&self, player: u8) -> bool {
        let set = !self.records.unset[usize::from(player)];
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(set || self.computer_state.players[usize::from(player)].is_some(), "a computer");
        set
    }

    /// Sets `player`'s base, as its first unit that is not a building registered does.
    fn set_base(&mut self, player: u8, tile: (u32, u32)) {
        let computer = self.computer_state.players[usize::from(player)].as_mut();
        let computer = computer.expect("a computer player");
        computer.base = tile;
        assert!(tile.0 < self.map.side() && tile.1 < self.map.side(), "on the map");
        assert_eq!(computer.base, tile, "set");
    }

    /// A unit a computer player loses (`RequeueDeadUnit` 00490866's first part): it leaves its
    /// record, which stays made; then a citizen's cost joins the demand (`FUN_0048b2d5`).
    pub(crate) fn computer_lost(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        self.citizen_lost_demand(&unit);
        self.computer_forgets(&unit);
        if !self.records.built || self.computer_state.players[usize::from(unit.owner)].is_none() {
            return;
        }
        // Out of its record, a builder hands its site on (`FUN_0046569c`).
        self.hand_over_site(&unit);
        assert!(self.records.find(unit.id).is_none(), "out of its record");
    }

    /// `unit`, gone, leaves its computer player's lists and its record, and nothing else comes of
    /// it: all there is to one deleted at exactly 0 hit points, whose kill tells nobody
    /// (005ed46b), so that no demand is raised for it and no site handed on
    /// ([`World::delete_standing`]). **[port: the original's lists go on naming it]**
    pub(crate) fn computer_forgets(&mut self, unit: &crate::units::Unit) {
        self.citizen_unlisted(unit);
        if !self.records.built || self.computer_state.players[usize::from(unit.owner)].is_none() {
            return;
        }
        if let Some(at) = self.records.find(unit.id) {
            self.records.erase(at);
        }
        assert!(self.records.find(unit.id).is_none(), "out of its record");
        assert!(self.records.count <= self.unit_count, "each unit once at most");
    }
}

impl World<'_> {
    /// `DistributeTrainingToNewBuilding` (0048ee84), from a computer player's `OnUnitGained`
    /// (004306ed) for a building, after its resource centers are offered it: when the record of
    /// the building's object holds more than one unit and one of the techs the class builds makes
    /// an object, the record's units in the building's area (`FUN_0041e111`, the building among
    /// them) are listed in the record's order; each one's waiting items are taken from the front
    /// into one list, a plain erase that refunds nothing, the item in production staying; then
    /// each listed unit in turn is given `n / size` of them (`n` the items taken, `size` the
    /// whole record's, every area), and the new building the rest, every one the list's last
    /// (`FUN_0055ce7d` reads it, `FUN_00457537` erases it), so the last item waiting is the
    /// first handed out, each through `StartTrainingOrResearch` (005e8908), which pays again. So
    /// a second Barracks finished while the first has units waiting buys them again and shares
    /// them. A research or an epoch taken keeps its node's "may be queued" flag clear, so
    /// starting it again is refused: it is lost, paid for, and can never be queued again, unless
    /// a refund elsewhere had opened its node (`World::research_open_again`) **[sure: party game
    /// 7094, a hunting tech lost to a second Town Center and never bought again]**. The port
    /// distributes for a finished building only.
    pub(crate) fn distribute_training(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let owner = unit.owner;
        let kind = *self.class_of(&unit);
        let managed =
            self.records.built && self.computer_state.players[usize::from(owner)].is_some();
        if !managed || unit.foundation || !crate::units::is_building(&kind) {
            return;
        }
        let size = self.record_size(owner, unit.class);
        if size < 2 || !self.rules.techs.iter().any(|t| t.object >= 0 && t.produced_by(unit.class))
        {
            return;
        }
        let area = self.area_under(&unit);
        let mut listed = [0u32; LISTED_MAX];
        let mut count = 0usize;
        for id in self.record(owner, unit.class) {
            let same = self.unit(id).is_some_and(|u| self.area_under(u) == area);
            if same {
                crate::room::push("buildings sharing their training", &mut listed, &mut count, id);
            }
        }
        #[allow(clippy::large_stack_arrays, reason = "one copy, as a building is gained")]
        let mut items = [Item::Empty; crate::queues::ITEMS_MAX];
        let taken = self.drain_waiting(&listed[..count], &mut items);
        let share = taken / crate::map::index(size);
        let mut left = taken;
        for id in listed[..count].iter().copied() {
            for item in items[left - share..left].iter().rev() {
                self.start_again(owner, id, *item);
            }
            left -= share;
        }
        for item in items[..left].iter().rev() {
            self.start_again(owner, unit.id, *item);
        }
        // A building rebuilt as its next class is gained before its record takes it (at the
        // tick's end, `crate::rebuilt`), so none of its area may be listed.
        assert!(count > 0 || taken == 0, "items only from a listed queue");
        assert!(left <= taken, "within the items taken");
    }

    /// Takes the waiting items of each of `listed`'s queues, front first, into `items`; the
    /// number taken.
    fn drain_waiting(&mut self, listed: &[u32], items: &mut [Item]) -> usize {
        let mut taken = 0usize;
        for id in listed {
            let Some(index) = self.index_of(*id) else { continue };
            let unit = self.units[crate::map::index(index)];
            let length = usize::from(unit.queue_length);
            let started = usize::from(unit.production_milliseconds != 0 && length > 0);
            for _ in started..length {
                items[taken] = self.queue_remove(index, started);
                if let Item::Research(position) = items[taken] {
                    self.research_stays_shut(unit.owner, position);
                }
                taken += 1;
            }
            assert_eq!(
                usize::from(self.units[crate::map::index(index)].queue_length),
                started,
                "the item in production stays"
            );
        }
        assert!(taken <= items.len(), "every item fits");
        taken
    }

    /// `StartTrainingOrResearch` (005e8908) of a taken item at `building`: a unit is ordered
    /// and paid for again; a research or an epoch is refused, its flag clear, unless it was
    /// opened again. It never asks whether the building lives, so a body the record holds
    /// ([`World::train_at`]) pays for its share and keeps it in a queue that never runs, for the
    /// next new building to take back.
    fn start_again(&mut self, owner: u8, building: u32, item: Item) {
        assert!(item != Item::Empty, "an item taken");
        assert!(owner != 0, "the world produces nothing");
        let Some(index) = self.index_of(building) else { return };
        match item {
            Item::Unit(class) => self.train_at(owner, index, class),
            Item::Research(position) => {
                let tech = self.rules.techs[usize::from(position)].id;
                self.research_at(owner, index, tech);
            }
            Item::Empty => {}
        }
    }
}

/// `FUN_00409914`: the squared distance between two tiles, in wrapping 32-bit integers.
fn squared_distance(a: (u32, u32), b: (u32, u32)) -> i32 {
    // Tiles of a map fit an `i32`, as the original's are.
    let signed = |v: u32| i32::try_from(v).expect("a tile of a map");
    let dx = signed(a.0).wrapping_sub(signed(b.0));
    let dy = signed(a.1).wrapping_sub(signed(b.1));
    let squared = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
    assert!(a.0 < 1 << 15 && b.0 < 1 << 15, "tiles of a map");
    assert!(squared >= 0, "small tiles make no overflow");
    squared
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::units::{Item, UNIT_COUNT_MAX};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Citizens (2) trained at town centers (4), which are buildings, for 10 food.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(16);
        fixture.classes[4].unit_class = 2;
        fixture
    }

    fn computers<'a>(
        world: &World<'_>,
        attributes: &'a [Attribute; ATTRIBUTE_COUNT],
    ) -> Computers<'a> {
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        Computers::new(world, 1 << 1, attributes, roster, Difficulty::Medium)
    }

    fn record(world: &World<'_>, object: u16) -> Vec<u32> {
        world.record(1, object).collect()
    }

    /// A loaded player's units are registered in the order the file made them, not the list's:
    /// of a bucket's building and three citizens, made in that order, the list turns the
    /// citizens round and the record keeps them as made. The first living one sets the base; a
    /// dead one is passed over and joins last, as the list is walked. Only that walk takes the
    /// units off those in training.
    #[test]
    fn a_loaded_player_s_units_are_registered_as_made() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for dead in [false, true] {
            let mut fixture = fixture();
            fixture.players = 3;
            let mut world = fixture.world(5);
            let mut made = |serial: u32, class: u16, x: f32| {
                world.serials[1] = serial;
                world.spawn(1, class, x, 20.5, None).unwrap()
            };
            let hall = made(0x100, 4, 10.5);
            let [one, two, three] =
                [(0x180, 14.5), (0x200, 16.5), (0x280, 18.5)].map(|(serial, x)| made(serial, 2, x));
            let ids: Vec<u32> = world.owner_list_ids(1).collect();
            assert_eq!(ids, [hall, three, two, one], "each joins after the bucket's first");
            if dead {
                let index = world.index_of(one).unwrap();
                world.unit_mut(index).hit_points = 0;
            }
            let mut computer = computers(&world, &attributes).computer(&world, 1);
            computer.in_training = 5;
            world.computer_state.players[1] = Some(computer);
            world.set_computer_active(1, true);
            world.build_records(true, 1 << 1);
            let kept = if dead { [two, three, one] } else { [one, two, three] };
            assert_eq!(record(&world, 2), kept, "as made, the dead last");
            let computer = world.computer_state.players[1].unwrap();
            assert_eq!(computer.base, if dead { (16, 20) } else { (14, 20) }, "the first living");
            assert_eq!(computer.in_training, 2, "one off for each citizen, once");
        }
    }

    /// A simple object is never registered (`RegisterUnit` 004905df asks for the complex part), so
    /// a computer player's street lamp, first in its list, neither has a record nor sets its base:
    /// its first citizen does.
    #[test]
    fn a_simple_object_is_not_registered() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.classes[3].unit_class = 0;
        let mut world = fixture.world(5);
        let lamp = world.spawn(1, 3, 10.5, 20.5, None).unwrap();
        let citizen = world.spawn(1, 2, 14.5, 20.5, None).unwrap();
        assert_eq!(world.owner_list_ids(1).collect::<Vec<u32>>(), [lamp, citizen], "listed both");
        computers(&world, &attributes).start(&mut world);
        assert!(!world.record_made(1, 3) && record(&world, 3).is_empty(), "no lamps");
        assert_eq!(record(&world, 2), [citizen]);
        assert_eq!(world.computer_state.players[1].unwrap().base, (14, 20), "the citizen's tile");
    }

    /// A unit a load strands is in no record once they are built, though its body is still on
    /// its player's list, where a unit that was dead in the file is registered with the living.
    #[test]
    fn a_unit_a_load_strands_leaves_its_record() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let [one, two, three] =
            [14.5, 16.5, 18.5].map(|x| world.spawn(1, 2, x, 20.5, None).unwrap());
        let index = world.index_of(one).unwrap();
        (world.unit_mut(index).alive, world.unit_mut(index).hit_points) = (false, 0);
        assert!(world.strand(two), "it lived");
        let computer = computers(&world, &attributes).computer(&world, 1);
        world.computer_state.players[1] = Some(computer);
        world.computer_state.started = true;
        world.set_computer_active(1, true);
        world.build_records(true, 0);
        world.settle_stranded();
        let mut kept = record(&world, 2);
        kept.sort_unstable();
        assert_eq!(kept, [one, three], "the body and the living one");
        assert!(world.owner_list_ids(1).any(|id| id == two), "its body still listed");
        // A save loaded over a world that stranded a unit and has built no records yet.
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut again = fixture.world(5);
        let waiting = again.spawn(1, 2, 20.5, 20.5, None).unwrap();
        assert!(again.strand(waiting) && again.records.stranded.1 == 1, "it waits");
        crate::save::load(&mut again, &bytes[..length]).unwrap();
        assert_eq!(again.records.stranded.1, 0, "the save's records are built");
    }

    /// A unit is registered however many are: with 16,384 of the computer players' in the records
    /// already, the next is in its own.
    #[test]
    fn a_unit_past_sixteen_thousand_is_registered() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let computer = computers(&world, &attributes).computer(&world, 1);
        world.computer_state.players[1] = Some(computer);
        world.set_computer_active(1, true);
        world.build_records(true, 0);
        for id in 0..16_384u32 {
            let count = world.records.count as usize;
            world.records.insert(count, super::Entry { id: 2 << 24 | id, object: 2, owner: 2 });
        }
        let next = world.spawn(1, 2, 14.5, 20.5, None).unwrap();
        world.register_unit(world.index_of(next).unwrap());
        assert_eq!(record(&world, 2), [next], "in its record");
        assert_eq!(world.records.count, 16_385, "beside the others");
    }

    /// However many units a load strands, each is out of its record: three hundred of them, and a
    /// save made before the records are built holds every one.
    #[test]
    fn three_hundred_stranded_units_leave_their_record() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        (fixture.players, fixture.classes[2].population) = (3, 0);
        fixture.make_room(512);
        let mut world = fixture.world(5);
        let mut spawned = |_| world.spawn(1, 2, 14.5, 20.5, None).unwrap();
        let lost: Vec<u32> = (0..300).map(&mut spawned).collect();
        let kept = spawned(0);
        assert!(lost.iter().all(|id| world.strand(*id)), "they lived");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        crate::save::load(&mut world, &bytes[..length]).unwrap();
        assert_eq!(world.records.waiting(), lost, "the save holds them all");
        let computer = computers(&world, &attributes).computer(&world, 1);
        world.computer_state.players[1] = Some(computer);
        world.computer_state.started = true;
        world.set_computer_active(1, true);
        world.build_records(true, 0);
        world.settle_stranded();
        assert_eq!(record(&world, 2), [kept], "the living one alone");
        assert!(world.records.waiting().is_empty(), "none waits");
    }

    /// A save made before the records are built, as one at tick 0 or a restarted game's start,
    /// holds the units the load stranded, so the game that goes on from it leaves them out too;
    /// those of the game it is loaded over are forgotten. A count no game writes is refused.
    #[test]
    fn a_save_before_the_records_keeps_the_stranded() {
        let (mut fixture, mut other) = (fixture(), fixture());
        let mut world = fixture.world(5);
        let ids = [14.5, 16.5].map(|x| world.spawn(1, 2, x, 20.5, None).unwrap());
        assert!(world.strand(ids[1]), "it lived");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut again = other.world(5);
        for x in [20.5, 22.5, 24.5] {
            let theirs = again.spawn(1, 2, x, 20.5, None).unwrap();
            assert!(again.strand(theirs), "another game's");
        }
        crate::save::load(&mut again, &bytes[..length]).unwrap();
        assert_eq!(again.records.waiting(), &ids[1..], "the save's alone");
        assert!(!again.records.built, "still to be built");
        let mut words = Vec::new();
        world.records.visit(&mut |word| words.push(word));
        let at = words.len() - 2;
        assert_eq!(words[at..], [1, ids[1]], "last, their count and ids");
        for wrong in [0, UNIT_COUNT_MAX + 1] {
            words[at] = wrong;
            let mut left = words.iter().copied();
            assert_eq!(again.records.restore(&mut || left.next(), true), None, "{wrong}");
        }
        assert_eq!(again.records.waiting(), &ids[1..], "nothing taken");
    }

    /// A torpedo fired is a unit gained (004905df leaves out the unit classes 9, 11 and 12, not
    /// its 20): one less in training while any are counted, at the end of the tick it is fired
    /// in; a missile (12) changes nothing, nor does a torpedo of a player no computer plays.
    #[test]
    fn a_torpedo_takes_one_off_the_units_in_training() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for (kind, firing, left) in [(20, 1, [1, 0, 0]), (12, 1, [2, 2, 2]), (20, 2, [2, 2, 2])] {
            let mut fixture = fixture();
            fixture.players = 3;
            (fixture.classes[1].projectile, fixture.classes[3].unit_class) = (3, kind);
            (fixture.classes[1].range, fixture.classes[1].area_effect) = (9.0, 0.5);
            fixture.classes[1].reload_milliseconds = 500;
            (fixture.classes[3].hit_points, fixture.classes[3].maximum_velocity) = (1, 1.7);
            fixture.classes[3].acceleration = 50.0;
            let mut world = fixture.world(5);
            let units = [1, 2].map(|p| {
                let x = if p == 1 { 12.5 } else { 16.5 };
                world.spawn(p, 1, x, 16.5, None).unwrap()
            });
            let computers = computers(&world, &attributes);
            computers.start(&mut world);
            world.computer_state.players[1].as_mut().unwrap().in_training = 2;
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let [one, two] = units.map(|id| world.index_of(id).unwrap());
            let (launcher, target) = if firing == 1 { (one, two) } else { (two, one) };
            for expected in left {
                world.added.ticking = true;
                world.strike(launcher, target);
                assert_eq!(world.shots[world.shot_count - 1].projectile, 3, "fired");
                let training = |w: &World<'_>| w.computer_state.players[1].unwrap().in_training;
                let before = training(&world);
                world.flush_additions();
                assert_eq!(training(&world), expected, "class {kind} by {firing}, from {before}");
            }
        }
    }

    /// A foundation a computer player lays while it thinks adds the units it has waiting
    /// (`CreateBuildingFoundation_0062ef8a`), so one trained in that tick comes off the units in
    /// training its think holds, once, and is not lost with the world's copy; one gained outside
    /// a think comes off at once.
    #[test]
    fn a_unit_gained_in_the_middle_of_a_think_comes_off_those_in_training() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        let mut held = computers.computer(&world, 1);
        held.in_training = 3;
        world.computer_state.players[1] = Some(held);
        world.computer_state.cursor = 1;
        world.added.ticking = true;
        world.spawn(1, 2, 14.5, 12.5, None).unwrap();
        assert_eq!(computers.computer(&world, 1).in_training, 3, "it waits for the tick's end");
        world.thinking = true;
        world.place_foundation(1);
        for _ in 0..2 {
            super::super::demand::settle(&mut held, &mut world);
            assert_eq!(held.in_training, 2, "off the count the think holds, once");
        }
        world.computer_state.players[1] = Some(held);
        world.thinking = false;
        world.spawn(1, 2, 16.5, 12.5, None).unwrap();
        world.place_foundation(1);
        assert_eq!(computers.computer(&world, 1).in_training, 1, "outside a think at once");
    }

    /// `RegisterUnit` (004905df) as the players start: a town center registered while the base
    /// is unset goes to the back, the first citizen sets the base to its tile, and each building
    /// after it goes before the first one farther from the base (squared tiles), so the record
    /// is sorted nearest first, ties in registration order. A unit lost leaves its record,
    /// which stays made when empty. The same twice.
    #[test]
    fn records_keep_buildings_nearest_the_base_first() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            let far = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            let citizen = world.spawn(1, 2, 12.5, 12.5, None).unwrap();
            let farther = world.spawn(1, 4, 22.5, 22.5, None).unwrap();
            let computers = computers(&world, &attributes);
            computers.start(&mut world);
            assert_eq!(computers.computer(&world, 1).base, (12, 12), "the citizen's tile");
            assert_eq!(record(&world, 4), [far, farther], "both after the base");
            let near = world.spawn(1, 4, 13.5, 12.5, None).unwrap();
            let middle = world.spawn(1, 4, 10.5, 12.5, None).unwrap();
            let tied = world.spawn(1, 4, 12.5, 13.5, None).unwrap();
            assert_eq!(record(&world, 4), [near, tied, middle, far, farther], "nearest first");
            assert_eq!(world.record_size(1, 4), 5);
            world.remove(world.index_of(middle).unwrap());
            world.remove(world.index_of(citizen).unwrap());
            assert_eq!(record(&world, 4), [near, tied, far, farther], "the lost one leaves");
            assert!(world.record_made(1, 2) && world.record_size(1, 2) == 0, "made, empty");
            assert!(!world.record_made(1, 1) && !world.record_made(2, 4), "never made");
            runs.push(record(&world, 4));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// Buildings are placed in a record by their low corners (`+0x1c`, `+0x20`, read at
    /// 004905df), not their middles: of two three tiles wide with middles as far from the base,
    /// the one past it, whose corner is nearer, goes first though it comes second.
    #[test]
    fn a_record_measures_to_the_low_corner() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(5);
        world.spawn(1, 2, 16.5, 16.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        let before = world.spawn(1, 4, 12.5, 16.5, None).unwrap();
        let past = world.spawn(1, 4, 20.5, 16.5, None).unwrap();
        let tiles = [before, past].map(|id| world.unit(id).unwrap().tile());
        assert_eq!(tiles, [(12, 16), (20, 16)], "their middles four tiles away each");
        assert_eq!(record(&world, 4), [past, before], "corners at 19 and 11 from 16");
    }

    /// A player that starts with buildings alone has no base (-10000) until its first unit that
    /// is not a building makes a record (`RegisterUnit` 004905df), and the searches round the
    /// base find nothing meanwhile (the build manager's, 00466235's airport here).
    #[test]
    fn buildings_alone_set_no_base() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        assert!(!world.base_set(1), "unset with buildings alone");
        let computer = computers.computer(&world, 1);
        assert_eq!(computers.airport_site(&computer, &world), None, "no site round no base");
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        assert!(world.base_set(1), "the citizen sets it");
        assert_eq!(computers.computer(&world, 1).base, (12, 12), "to its tile");
    }

    /// A unit held off the map has tile -10000 (`+0x1c`), so as the first of its object it
    /// leaves the base unset (`RegisterUnit` 004905df, 00490823), wherever its holder stands: the
    /// next object's first unit on the map sets it, not another of the held one's object.
    #[test]
    fn a_unit_held_off_the_map_sets_no_base() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let aboard = world.spawn(1, 2, 20.5, 20.5, None).unwrap();
        let held = world.index_of(aboard).unwrap();
        world.unit_mut(held).held = true;
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        assert!(world.unit(aboard).unwrap().held, "off the map");
        assert!(world.base_set(1), "set by a unit on the map");
        assert_eq!(computers.computer(&world, 1).base, (8, 8), "the first of another object");
    }

    /// The items a new building shares go out from the last waiting to the first
    /// (`DistributeTrainingToNewBuilding` 0048ee84 takes the vector's back, 0055ce7d and
    /// 00457537): of `citizen, other, other, citizen, other` waiting, the first town center gets
    /// the last two and the new one the other three, each last first.
    #[test]
    fn a_new_building_is_given_the_last_items_first() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let other = u16::try_from(fixture.classes.len()).unwrap();
        let citizen = fixture.classes[2];
        let tech = *fixture.techs.iter().find(|t| t.id == citizen.tech_id).unwrap();
        let id = fixture.techs.iter().map(|t| t.id).max().unwrap() + 1;
        fixture.classes.push(crate::classes::Class { tech_id: id, ..citizen });
        fixture.techs.push(crate::techs::Tech { id, object: i32::from(other), ..tech });
        let mut world = fixture.world(5);
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let first = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        for class in [2, 2, other, other, 2, other] {
            world.order_train(1, first, class);
        }
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].production_milliseconds = 500;
        let second = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let queue = |id: u32| world.queue(world.unit(id).unwrap()).to_vec();
        let items = |classes: [u16; 3]| classes.map(Item::Unit);
        assert_eq!(queue(first), items([2, other, 2]), "one under way, then the last two");
        assert_eq!(queue(second), items([other, other, 2]), "the rest, the last first");
    }

    /// `DistributeTrainingToNewBuilding` (0048ee84): a town center with one citizen in
    /// production and five waiting; a second finished beside it takes the five waiting off it
    /// with no refund and gives each of the two `5 / 2`, paying again, the new
    /// one keeping any rest; the item in production stays where it was.
    #[test]
    fn a_new_building_shares_its_siblings_training() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let first = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        for _ in 0..6 {
            world.order_train(1, first, 2);
        }
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].production_milliseconds = 500;
        assert_eq!(world.player(1).unwrap().stockpile[2], 940, "six paid for");
        let second = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let lengths =
            (world.unit(first).unwrap().queue_length, world.unit(second).unwrap().queue_length);
        assert_eq!(lengths, (3, 3), "two back to the first, two and the rest to the second");
        assert_eq!(world.player(1).unwrap().stockpile[2], 890, "the five bought again");
        assert_eq!(world.unit(first).unwrap().production_milliseconds, 500, "still producing");
        assert!(world.queue(world.unit(second).unwrap()).iter().all(|i| *i == Item::Unit(2)));
    }

    /// A town center with five citizens waiting, behind `others` more of its record, and a new one
    /// finished: the citizens waiting in the new one's queue.
    fn shared_behind(others: u32) -> usize {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let other = world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let first = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
        computers(&world, &attributes).start(&mut world);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        for _ in 0..5 {
            world.order_train(1, first, 2);
        }
        let front = super::Entry { id: other, object: 4, owner: 1 };
        let at = world.records.live().iter().position(|e| (e.owner, e.object) == (1, 4)).unwrap();
        for _ in 0..others {
            world.records.insert(at, front);
        }
        let second = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        world.queue(world.unit(second).unwrap()).len()
    }

    /// Every building of the record's area gives up its training, however many stand before it
    /// there: 1,100 of them, more than the port listed until 2026-12-25. None is due a share of
    /// five, so the new one takes them all.
    #[test]
    fn a_building_behind_a_thousand_shares_its_training() {
        assert_eq!(shared_behind(1_100), 5, "all five");
    }

    /// One building more than the list holds stops the game.
    #[test]
    #[should_panic(expected = "the buildings sharing their training are full")]
    fn more_buildings_than_share_their_training_stop_the_game() {
        shared_behind(u32::try_from(super::LISTED_MAX).unwrap());
    }

    /// A body its record holds takes its share as the standing do (0048ee84 walks the record's
    /// units, and 005e8908 never asks whether its unit lives): of a town center's seven waiting
    /// citizens, with a dead center beside it and a third finished, each of the first two is
    /// given `7 / 3` and the new one the rest, all seven bought again. A fourth finished takes
    /// the body's two back with the others: `7 / 4` each, and four to itself. In the party's
    /// game a Barracks dead in the save held eleven in NeoEE and none here, so the next Barracks
    /// was given 10 of 45 there and 9 of 34 here.
    #[test]
    fn a_body_in_the_record_is_given_its_share() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let first = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
        let body = world.spawn(1, 4, 15.5, 20.5, None).unwrap();
        computers(&world, &attributes).start(&mut world);
        let index = world.index_of(body).unwrap();
        world.remove_as(index, crate::units::Killed::Gone);
        world.set_computer_active(1, false);
        world.set_computer_active(1, true);
        assert_eq!(world.record_size(1, 4), 2, "registered again, dead");
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        for _ in 0..7 {
            world.order_train(1, first, 2);
        }
        let waiting = |world: &World<'_>, id: u32| world.unit(id).unwrap().queue_length;
        let third = world.spawn(1, 4, 20.5, 10.5, None).unwrap();
        assert_eq!([first, body, third].map(|id| waiting(&world, id)), [2, 2, 3], "of seven");
        assert_eq!(world.player(1).unwrap().stockpile[2], 860, "seven bought twice");
        let fourth = world.spawn(1, 4, 25.5, 20.5, None).unwrap();
        let held = [first, body, third, fourth].map(|id| waiting(&world, id));
        assert_eq!(held, [1, 1, 1, 4], "the body's two taken back and shared");
        assert_eq!(world.player(1).unwrap().stockpile[2], 790, "and bought once more");
        assert!(!world.unit(body).unwrap().alive, "still a body");
    }

    /// A research waiting behind a citizen as a second town center is finished is taken off the
    /// queue and lost: nothing is given back, and its node stays shut, so it is never bought
    /// again (party game 7094, tick 28,291), but where a refund had opened it, when the
    /// new one buys it again.
    #[test]
    fn a_research_shared_out_is_lost_for_good() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for opened in [false, true] {
            let mut fixture = fixture();
            let mut world = fixture.world(5);
            world.spawn(1, 2, 12.5, 12.5, None).unwrap();
            let first = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
            computers(&world, &attributes).start(&mut world);
            let made = |t: &crate::techs::Tech| t.object < 0 && t.produced_by(4) && !t.is_epoch();
            let position = world.rules.techs.iter().position(made).unwrap();
            let tech = world.rules.techs[position].id;
            let position = u16::try_from(position).unwrap();
            world.set_stockpile(1, [0, 0, 1000, 1000, 1000, 1000, 1000]);
            world.order_train(1, first, 2);
            let index = world.index_of(first).unwrap();
            world.units[crate::map::index(index)].production_milliseconds = 500;
            world.order_research(1, first, tech);
            assert_eq!(world.unit(first).unwrap().queue_length, 2, "behind the citizen");
            if opened {
                world.research_reopened(1, position);
            }
            let paid = world.player(1).unwrap().stockpile;
            let second = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
            let held = |id: u32| world.queue(world.unit(id).unwrap()).to_vec();
            assert_eq!(held(first), [Item::Unit(2)], "the citizen stays");
            let bought = if opened { std::vec![Item::Research(position)] } else { Vec::new() };
            assert_eq!(held(second), bought, "to the new one, if its node was open");
            assert!(world.research_queued(1, position), "shut, lost or queued");
            if !opened {
                world.order_research(1, first, tech);
                assert_eq!(world.unit(first).unwrap().queue_length, 1, "refused");
                assert_eq!(world.player(1).unwrap().stockpile, paid, "nothing paid or refunded");
            }
        }
    }

    /// A Town Center filled into its next class in play is gained at once (`FUN_0062f2e5`,
    /// 004306ed), before the tick's end registers it: with two of that class in its record, it
    /// takes the citizen the first of them has waiting, paid for again, while with one it takes
    /// none. The old one's kill refunds the one citizen that waited there and not the one
    /// shared.
    #[test]
    fn a_building_made_anew_shares_its_siblings_training_at_once() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for siblings in [1u8, 2] {
            let mut fixture = fixture();
            let next = u16::try_from(fixture.classes.len()).unwrap();
            fixture.classes.push(fixture.classes[4]);
            for tech in &mut fixture.techs {
                if tech.produced_by(4) {
                    tech.producers[usize::from(tech.producer_count)] = i32::from(next);
                    tech.producer_count += 1;
                }
            }
            let mut world = fixture.world(5);
            world.spawn(1, 2, 12.5, 12.5, None).unwrap();
            let sibling = world.spawn(1, next, 10.5, 10.5, None).unwrap();
            if siblings == 2 {
                world.spawn(1, next, 20.5, 10.5, None).unwrap();
            }
            let town = world.spawn(1, 4, 15.5, 20.5, None).unwrap();
            computers(&world, &attributes).start(&mut world);
            world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
            world.order_train(1, sibling, 2);
            world.order_train(1, town, 2);
            assert_eq!(world.player(1).unwrap().stockpile[2], 980, "two paid for");
            let slot = world.index_of(town).unwrap();
            world.added.ticking = true;
            world.upgrade_garrison(slot, next);
            let shared = u16::from(siblings == 2);
            let waiting = world.unit(sibling).unwrap().queue_length;
            assert_eq!(waiting, 1 - shared, "the sibling's, {siblings} of the class");
            assert_eq!(world.units()[slot as usize].queue_length, 1 + shared, "its own copied");
            let food = world.player(1).unwrap().stockpile[2];
            assert_eq!(food, 990 - 10 * i32::from(shared), "one refunded, the shared bought");
        }
    }

    /// A computer player's Town Center filled into its next class (`FUN_006147b0` ->
    /// `ReplaceUnitWithClass_0062f192`): the old unit's kill takes it out of its class's record
    /// at once (`RequeueDeadUnit` 00490866), and the new one is registered under the next class
    /// by its `AddUnit` at the tick's end (`RegisterUnit` 004905df), or at once between ticks.
    /// Given away in a tick, it joins its new owner's record at the tick's end as well. So the
    /// player still finds a building to train its citizens at.
    #[test]
    fn a_rebuilt_building_moves_to_its_new_class_record() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        for ticking in [false, true] {
            let mut fixture = fixture();
            fixture.classes.push(fixture.classes[4]);
            let mut world = fixture.world(5);
            world.spawn(1, 2, 12.5, 12.5, None).unwrap();
            let town = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
            computers(&world, &attributes).start(&mut world);
            assert_eq!(record(&world, 4), [town]);
            let slot = world.index_of(town).unwrap();
            world.added.ticking = ticking;
            world.upgrade_garrison(slot, 5);
            assert_eq!(world.record_size(1, 4), 0, "the old one left its record");
            assert_eq!(world.record_size(1, 5), u32::from(!ticking), "added at the tick's end");
            world.add_pending_units();
            world.added.ticking = false;
            let id = world.units()[slot as usize].id;
            assert_eq!(id == town, !ticking, "a new id in play");
            assert_eq!(record(&world, 5), [id], "in its new class's record, by its id");
            assert_eq!(world.record_size(1, 4), 0);
        }
    }

    /// `SetActive` (0043f3e7): switched off, the player's records are emptied (`FUN_0048ee0d`),
    /// and a unit gained meanwhile is not registered (0043f702 asks the toggle); switched on
    /// again, every unit of the player's is. Set to what it is, nothing happens.
    #[test]
    fn switching_a_computer_player_off_empties_its_records() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = fixture();
        let mut world = fixture.world(5);
        let citizen = world.spawn(1, 2, 12.5, 12.5, None).unwrap();
        let town = world.spawn(1, 4, 8.5, 8.5, None).unwrap();
        let computers = computers(&world, &attributes);
        computers.start(&mut world);
        world.set_computer_active(1, true);
        assert_eq!((record(&world, 2), record(&world, 4)), (std::vec![citizen], std::vec![town]));
        world.set_computer_active(1, false);
        assert!(record(&world, 2).is_empty() && !world.record_made(1, 4), "emptied, unmade");
        let second = world.spawn(1, 2, 14.5, 12.5, None).unwrap();
        assert!(record(&world, 2).is_empty(), "nothing registered while off");
        world.set_computer_active(1, true);
        assert_eq!(record(&world, 4), [town], "registered again");
        let mut citizens = record(&world, 2);
        citizens.sort_unstable();
        assert_eq!(citizens, [citizen, second], "with the one gained meanwhile");
    }
}
