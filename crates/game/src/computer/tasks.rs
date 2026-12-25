//! The combat manager's task list (`EECPCombatManager +0x14`, records of 0x34 bytes, each an
//! `EECPAGTask`; `notes/computer_players.md` 6.3): places and units a scenario named for a
//! computer player's soldiers. Only Modify AI Military Target (AI kind 0,
//! `TriggerEffectModifyAIMilitaryTarget_005ac03f`) writes it, adding through `FUN_0046f3a6` and
//! erasing through `FUN_004718ba` and `FUN_004716f9`; the guard posts read it
//! (`ChooseGuardPost_004769f7` at 00476b3f and the sea's 0045462a, then
//! `ChooseRandomTaskInRegion_00470160`).
//!
//! The effect's other way of adding, for a hostile target (`+0x18a`, `FUN_0046f289`), pushes to
//! a second vector (`+0x24`; 0046f388 against 0046f4a3), which nothing but the save, the load
//! and its repair reads: no post is ever chosen from it. So only its draw is kept
//! ([`draw_for_hostile`]).
//!
//! A task's location is an `EECPILocation` naming a record of the map by its serial, its point
//! left at (0, 0) (`+0x10`, 0046f47d): the rectangle area of the scenario's area
//! (`crate::rectangle_areas`), or the land or water area at the area's anchor where no
//! rectangle was made for it. A post is chosen by the record alone: a rectangle area counts by
//! its tiles, and any other record not at all ([`choose_in_area`]).
//!
//! A saved game holds both vectors, each a count then its tasks from the last to the first
//! (`LoadCombatManager_004708a1`, its save 00471d16; `EECPAGTask::Load` 0044203e). The first
//! comes back through [`World::load_tasks`] and goes out through [`World::write_tasks`]; the
//! second is read over and written empty, as nothing reads it. A place is saved as its serial,
//! and the load numbers the map's records anew, so a loaded task goes to whatever has that number
//! now (`crate::record_serials`); [`World::settle_serials`] settles it once they are made.

use scenario::computer_fields::{GroupBase, GroupTask};
use scenario::persist::SignedList;

use crate::record_serials::Named;
use crate::world::{PLAYER_COUNT_MAX, World};

/// Tasks the players keep between them (port-only bound: the original's vectors grow; a
/// scenario adds one per effect fired). Past it the game stops. The shipped scenarios come nowhere
/// near it, but a player's own may have a looping trigger that adds at an area, which no prune
/// takes: two a second ([`crate::triggers::PASS_MILLISECONDS`]), and this is 36 hours of them.
pub const TASKS_MAX: usize = 1 << 18;
/// The words one task saves as.
pub const TASK_WORDS: usize = 5;
/// The words one took before [`AREAS_VERSION`].
const OLDER_WORDS: usize = 3;
/// The port's save version from which a task at a place names its record; before, a tile of it.
pub const AREAS_VERSION: u32 = 347;
/// The task kinds the list holds (`+0x28`): at the player's own unit or a place, and at
/// another player's unit.
pub const KIND_OWN: u8 = 1;
pub const KIND_TARGET: u8 = 7;
/// Every task the list holds is in mode 2 (`+0x2c`).
pub const MODE: u8 = 2;
/// The chance of a post at a task (00476b7f): `0.05 n + 0.5` for `n` tasks, never below 0.9
/// (`DAT_00825508`, `DAT_00824ad0`, `DAT_00825530`; the `ja` at 00476ba3 keeps the larger).
const CHANCE_STEP: f32 = 0.05;
const CHANCE_BASE: f32 = 0.5;
const CHANCE_FLOOR: f32 = 0.9;
const _: () = assert!(TASKS_MAX <= u32::MAX as usize, "a count in a word");

/// The location kinds a task's base saves: none, an area, and a rectangle area
/// (`EECPILocation +0x10`).
const LOCATION_NOTHING: i32 = 0;
const LOCATION_AREA: i32 = 1;
const LOCATION_TOWN: i32 = 5;
const LOCATION_RECTANGLE: i32 = 8;

/// The record of the map a task's location names (`+0x10`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A land or water area (`crate::continents`), by its id.
    Area(u16),
    /// A rectangle area (`crate::rectangle_areas`), by its id.
    Rectangle(u16),
    /// Any other record a loaded task's serial names: no post is chosen by it, but the task stays
    /// listed while the record stands.
    Other { serial: u32, named: Named },
}

impl Place {
    /// Four words: which it is (0 for none), its id or serial, and what a serial names.
    fn words(place: Option<Place>) -> [u32; 4] {
        let words = match place {
            None => [0, 0, 0, 0],
            Some(Place::Area(id)) => [1, u32::from(id), 0, 0],
            Some(Place::Rectangle(id)) => [2, u32::from(id), 0, 0],
            Some(Place::Other { serial, named }) => {
                let [which, number] = named.words();
                [3, serial, which, number]
            }
        };
        assert!(words[0] <= 3, "one of the three or none");
        assert!((words[0] == 0) == (words[1] == 0), "a record has a number");
        words
    }

    /// From [`Place::words`]; `None` for words none writes.
    fn from_words(words: [u32; 4]) -> Option<Option<Place>> {
        let id = u16::try_from(words[1]).ok().filter(|id| *id != 0);
        let place = match words[0] {
            0 => None,
            1 => Some(Place::Area(id?)),
            2 => Some(Place::Rectangle(id?)),
            3 if words[1] != 0 => {
                let named = Named::from_words([words[2], words[3]])?;
                Some(Place::Other { serial: words[1], named })
            }
            _ => return None,
        };
        let sound = Place::words(place) == words;
        assert!(sound || words[0] < 3, "a serial's words are checked as they are read");
        assert!(!sound || words[0] <= 3, "one of the three or none");
        sound.then_some(place)
    }
}

/// One task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Task {
    pub kind: u8,
    pub mode: u8,
    /// The task's player (`+0x20`): the target's owner, or a hostile player drawn; 0 none.
    pub enemy: u8,
    /// The record its location names (`+0x10`), for a task at a place.
    pub place: Option<Place>,
    /// The target unit (`+0x1c`).
    pub target: Option<u32>,
}

impl Task {
    fn words(&self) -> [u32; TASK_WORDS] {
        let [which, number, named, value] = Place::words(self.place);
        let header = u32::from(self.kind)
            | u32::from(self.mode) << 8
            | u32::from(self.enemy) << 16
            | which << 24;
        assert!(self.kind == KIND_OWN || self.kind == KIND_TARGET, "a kind the list holds");
        assert!(self.target != Some(u32::MAX), "an id the words can tell from none");
        [header, number, self.target.unwrap_or(u32::MAX), named, value]
    }

    /// The task of a save's words; `area_of` gives the area of a tile, for a save older than
    /// [`AREAS_VERSION`], whose three words hold the tile of the place.
    fn from_words(words: &[u32], area_of: Option<&dyn Fn((u16, u16)) -> u16>) -> Option<Task> {
        assert!(words.len() >= TASK_WORDS, "a task's words");
        let kind = u8::try_from(words[0] & 0xff).expect("masked");
        let mode = u8::try_from(words[0] >> 8 & 0xff).expect("masked");
        let enemy = u8::try_from(words[0] >> 16 & 0xff).expect("masked");
        let which = words[0] >> 24;
        if !(kind == KIND_OWN || kind == KIND_TARGET) {
            return None;
        }
        if usize::from(enemy) >= PLAYER_COUNT_MAX || mode != MODE {
            return None;
        }
        let place = match area_of {
            None => Place::from_words([which, words[1], words[3], words[4]])?,
            Some(_) if which == 0 && words[1] == 0 => None,
            Some(area_of) if which == 1 => {
                let x = u16::try_from(words[1] >> 16).expect("shifted");
                let y = u16::try_from(words[1] & 0xffff).expect("masked");
                Some(area_of((x, y))).filter(|id| *id != 0).map(Place::Area)
            }
            Some(_) => return None,
        };
        let target = (words[2] != u32::MAX).then_some(words[2]);
        let task = Task { kind, mode, enemy, place, target };
        assert!(which != 0 || task.place.is_none(), "a place only as marked");
        assert!(area_of.is_some() || task.words()[..] == words[..TASK_WORDS], "the same back");
        Some(task)
    }

    /// The task of the next words of a save, `None` for words no list makes or that run out;
    /// `area_of` as [`Task::from_words`] takes it.
    pub(crate) fn read(
        next: &mut dyn FnMut() -> Option<u32>,
        area_of: Option<&dyn Fn((u16, u16)) -> u16>,
    ) -> Option<Task> {
        let mut words = [0u32; TASK_WORDS];
        let held = if area_of.is_some() { OLDER_WORDS } else { TASK_WORDS };
        for word in &mut words[..held] {
            *word = next()?;
        }
        let task = Task::from_words(&words, area_of)?;
        assert!(task.mode == MODE, "the list's mode");
        assert!(task.kind == KIND_OWN || task.kind == KIND_TARGET, "a kind the list holds");
        Some(task)
    }

    /// The rectangle area it names, 0 for none: a save's must be one of the file's.
    pub(crate) fn rectangle(&self) -> u16 {
        let named = match self.place {
            Some(Place::Rectangle(id)) => id,
            _ => 0,
        };
        assert!(named == 0 || self.place.is_some(), "a place's");
        assert!(named != 0 || !matches!(self.place, Some(Place::Rectangle(_))), "an id");
        named
    }

    /// Whether a saved task is one the list holds: its kind and mode.
    pub(crate) fn listed_kind(saved: &GroupTask) -> bool {
        let kind = [KIND_OWN, KIND_TARGET].map(i32::from).contains(&saved.signed[0]);
        let mode = saved.signed[1] == i32::from(MODE);
        assert!(!kind || saved.signed[0] > 0, "a kind has a number");
        assert!(!mode || saved.signed[1] > 0, "and so has a mode");
        kind && mode
    }

    /// A saved task after its repair (004420da). Its location is taken again from its point
    /// (`FUN_0047c6cc`) as the file is read, when the map has its areas and hills but none of the
    /// records made after the units stand. So kinds 0 and 1, one case there, take the area at the
    /// point; a town is looked for among its owner's and leaves nothing named; and the others find
    /// no record. Where nothing is found, as at (0, 0), which is off the diamond, the serial saved
    /// is kept, for [`World::settle_serials`]. The target is looked up by its id.
    fn from_saved(world: &World<'_>, saved: &GroupTask) -> Task {
        assert!(Task::listed_kind(saved), "checked as the file was read");
        let base = &saved.base;
        let at = match base.signed {
            LOCATION_NOTHING | LOCATION_AREA => world.record_at((base.tile[0], base.tile[1])),
            _ => 0,
        };
        let kept = Some(Place::Other { serial: base.word, named: Named::Unread });
        let place = match (at, base.signed) {
            (1.., _) => Some(Place::Area(at)),
            (0, LOCATION_TOWN) => None,
            (0, _) => kept.filter(|_| base.word != 0),
        };
        let target = Some(saved.words[0]).filter(|id| {
            *id != u32::MAX && world.unit(*id).is_some() && (*id != 0 || world.first_unit_complex())
        });
        let enemy = u8::try_from(saved.words[1]).ok();
        let enemy = enemy.filter(|p| usize::from(*p) < PLAYER_COUNT_MAX).unwrap_or(0);
        let kind = if saved.signed[0] == i32::from(KIND_OWN) { KIND_OWN } else { KIND_TARGET };
        assert!(place != Some(Place::Area(0)), "0 names no area");
        Task { kind, mode: MODE, enemy, place, target }
    }

    /// The task as `EECPAGTask::Save` (0044213e) writes it: the point (0, 0) and the serial of
    /// its record.
    fn to_saved(self, world: &World<'_>) -> GroupTask {
        let (word, signed) = match self.place {
            None => (0, LOCATION_NOTHING),
            Some(Place::Area(id)) => (u32::from(id), LOCATION_AREA),
            Some(Place::Rectangle(id)) => (world.rectangle_serial(id), LOCATION_RECTANGLE),
            Some(Place::Other { serial, .. }) => (serial, LOCATION_NOTHING),
        };
        let saved = GroupTask {
            base: GroupBase { tile: [0, 0], word, signed, tail: 0 },
            words: [self.target.unwrap_or(u32::MAX), u32::from(self.enemy)],
            float: 0.0,
            signed: [i32::from(self.kind), i32::from(self.mode)],
            flags: [0, 0],
        };
        assert!(Task::listed_kind(&saved), "a load takes it back");
        assert!((word == 0) == self.place.is_none(), "a record has a serial");
        saved
    }

    /// Whether its place still stands (`FUN_004111f6` finds the record): the areas and the
    /// rectangle areas do all game.
    fn placed(&self, world: &World<'_>) -> bool {
        let placed = match self.place {
            None => false,
            Some(Place::Area(_) | Place::Rectangle(_)) => true,
            Some(Place::Other { named, .. }) => world.named_stands(named),
        };
        assert!(!placed || self.place.is_some(), "only a place stands");
        assert!(placed || !matches!(self.place, Some(Place::Area(_))), "an area stands");
        placed
    }
}

/// The computer players' lists, each in the order its tasks were added. One room serves them
/// all, player after player, so that one player's list may grow as long as the room; only an
/// add and an erase move the tasks of the players after it. The room is the caller's
/// ([`crate::units::Storage::tasks`]), a slice and not an array of ours, because its 6 MB must
/// never be a value that crosses a stack; a game touches all but none of it.
#[derive(Debug)]
pub struct Tasks<'a> {
    entries: &'a mut [Task],
    counts: [u32; PLAYER_COUNT_MAX],
}

impl<'a> Tasks<'a> {
    /// No tasks, in the `room` of [`TASKS_MAX`] the caller lends, whatever it holds.
    pub(crate) fn over(room: &'a mut [Task]) -> Tasks<'a> {
        assert_eq!(room.len(), TASKS_MAX, "room for the tasks a game may list");
        let tasks = Tasks { entries: room, counts: [0; PLAYER_COUNT_MAX] };
        assert!(tasks.is_empty(), "no tasks");
        tasks
    }

    /// No tasks, in place: what lies past the counts holds nothing anybody reads.
    pub(crate) fn reset(&mut self) {
        self.counts = [0; PLAYER_COUNT_MAX];
        assert!(self.is_empty(), "no tasks");
        assert!(self.of(1).is_empty(), "nor any player's");
    }

    /// The tasks of every player.
    fn held(&self) -> usize {
        let held = self.counts.iter().map(|count| crate::map::index(*count)).sum::<usize>();
        assert!(held <= TASKS_MAX, "bounded");
        assert!(held >= crate::map::index(self.counts[0]), "a player's among them");
        held
    }

    /// Where `player`'s tasks lie.
    fn span(&self, player: u8) -> core::ops::Range<usize> {
        let at = usize::from(player);
        assert!(at < PLAYER_COUNT_MAX, "a player slot");
        let first = self.counts[..at].iter().map(|c| crate::map::index(*c)).sum::<usize>();
        let last = first + crate::map::index(self.counts[at]);
        assert!(last <= TASKS_MAX, "bounded");
        first..last
    }

    /// `player`'s list.
    pub fn of(&self, player: u8) -> &[Task] {
        let listed = &self.entries[self.span(player)];
        assert_eq!(listed.len(), crate::map::index(self.counts[usize::from(player)]));
        assert!(listed.iter().take(1).all(|t| t.mode == MODE), "the list's mode");
        listed
    }

    pub fn is_empty(&self) -> bool {
        let empty = self.held() == 0;
        assert!(!empty || self.counts[0] == 0, "the count says it");
        assert!(empty || self.counts.iter().any(|count| *count > 0), "somebody's");
        empty
    }

    /// What decides later play (`crate::world::fields`).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Tasks { entries, counts } = self;
        assert!(self.held() <= entries.len(), "within the room");
        assert!(entries.len() == TASKS_MAX, "the whole room, as it was lent");
        (&entries[..self.held()], counts)
    }

    /// One task more, for the test that every field of the world decides something.
    #[cfg(test)]
    pub(crate) fn mark_one(&mut self) {
        let place = Some(Place::Area(1));
        let task = Task { kind: KIND_OWN, mode: MODE, enemy: 0, place, target: None };
        assert!(self.push(1, task), "room");
    }

    /// `player`'s task at `at`, for its serial to be named.
    pub(crate) fn name_place(&mut self, (player, at): (u8, usize), place: Option<Place>) {
        let span = self.span(player);
        assert!(at < span.len(), "a listed task");
        assert!(!matches!(place, Some(Place::Other { named: Named::Unread, .. })), "read");
        self.entries[span.start + at].place = place;
    }

    /// What the serials of the loaded tasks of `player` name.
    pub(crate) fn named_mut(&mut self, player: u8) -> impl Iterator<Item = &mut Named> {
        let span = self.span(player);
        assert!(span.end <= TASKS_MAX, "bounded");
        self.entries[span].iter_mut().filter_map(|task| match &mut task.place {
            Some(Place::Other { named, .. }) => Some(named),
            _ => None,
        })
    }

    /// Appends `task` to `player`'s list (`VectorPushBack_00472ddf`); false with no room left.
    pub fn push(&mut self, player: u8, task: Task) -> bool {
        assert!(task.mode == MODE, "the list's mode");
        let held = self.held();
        if held == TASKS_MAX {
            return false;
        }
        let at = self.span(player).end;
        self.entries.copy_within(at..held, at + 1);
        self.entries[at] = task;
        self.counts[usize::from(player)] += 1;
        assert_eq!(self.of(player).last(), Some(&task), "the last");
        true
    }

    /// Erases `player`'s task at `at`, keeping the order of the rest (`FUN_00472e0b`).
    fn erase(&mut self, player: u8, at: usize) {
        let (span, held) = (self.span(player), self.held());
        assert!(at < span.len(), "a listed task");
        self.entries.copy_within(span.start + at + 1..held, span.start + at);
        self.counts[usize::from(player)] -= 1;
        assert!(self.held() < held, "one fewer");
    }

    /// `player`'s words: the count, then each task's.
    pub fn visit(&self, player: u8, visit: &mut dyn FnMut(u32)) {
        let listed = self.of(player);
        visit(self.counts[usize::from(player)]);
        for task in listed {
            task.words().into_iter().for_each(&mut *visit);
        }
        assert!(listed.len() <= TASKS_MAX, "bounded");
        assert!(listed.last().is_none_or(|t| t.mode == MODE), "listed tasks");
    }
}

/// The computer players' combat managers' state the world keeps beside their task lists: the
/// wonder notices and flags (`computer::wonder_response`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combat {
    pub wonders: super::wonder_response::Watch,
    /// The hit buckets and the answers to attacks not yet run (`computer::respond`).
    pub hits: super::respond::Hits,
}

impl Combat {
    pub const EMPTY: Combat =
        Combat { wonders: super::wonder_response::Watch::EMPTY, hits: super::respond::Hits::EMPTY };

    /// Empties it, in place.
    pub(crate) fn reset(&mut self) {
        self.wonders = super::wonder_response::Watch::EMPTY;
        self.hits.reset();
        assert!(!self.wonders.any(), "no notice");
        assert!(!self.hits.any(), "no hit");
    }
}

/// The sub-groups of `player` whose task names `target` lose their active byte (`+0x12c`;
/// `FUN_004705cb`).
fn stand_down(world: &mut World<'_>, player: u8, target: u32) {
    let mut cleared = 0u32;
    for sub in world.groups.heads_of(player).filter(|sub| sub.target == Some(target)) {
        sub.active = false;
        cleared += 1;
    }
    assert!(player != 0, "the world has no groups");
    assert!(cleared as usize <= super::groups::store::KEPT_MAX, "each at most once");
}

/// `FUN_004718ba`: the last task whose location names `place` is erased. The effect asks it to
/// leave the sub-groups there alone. Returns whether one was erased.
pub(crate) fn remove_at_place(world: &mut World<'_>, player: u8, place: Option<Place>) -> bool {
    assert!(player != 0, "a computer player's");
    assert!(!matches!(place, Some(Place::Other { .. })), "an effect names an area or a rectangle");
    let Some(place) = place else { return false };
    let found = world.tasks.of(player).iter().rposition(|t| t.place == Some(place));
    if let Some(at) = found {
        world.tasks.erase(player, at);
    }
    found.is_some()
}

/// `FUN_004716f9`: the last task at unit `target` is erased, and the sub-groups at it lose
/// their task. Returns whether one was erased.
pub(crate) fn remove_at_target(world: &mut World<'_>, player: u8, target: u32) -> bool {
    let found = world.tasks.of(player).iter().rposition(|t| t.target == Some(target));
    if let Some(at) = found {
        world.tasks.erase(player, at);
        stand_down(world, player, target);
    }
    assert!(player != 0, "a computer player's");
    assert!(target != u32::MAX, "a unit's id");
    found.is_some()
}

/// The target the adds take: none for -1, nor for the world's first unit, whose id is 0
/// (0046f3f8 and 0046f3fe).
fn aimed(target: Option<u32>) -> Option<u32> {
    let aimed = target.filter(|id| *id != 0);
    assert!(aimed != Some(u32::MAX), "none is no unit");
    assert!(aimed.is_none() || aimed == target, "the same unit");
    aimed
}

/// `FUN_0046f3a6`: a task at `target`, its owner's, kind 1 when that is `player`, else 7; or
/// with no target, at `place` with a hostile player drawn (`PickRandomHostilePlayer` 0047d99a),
/// kind 1; neither, nothing. A target no longer in the world, or one the cast to `EEComplexUnit`
/// (008a1940) refuses, as a tree or a rock, leaves a task of kind 7 at nothing against the
/// world's slot, which the next prune erases. Mode 2. Returns whether a task was added.
pub(crate) fn add(
    world: &mut World<'_>,
    player: u8,
    (target, place): (Option<u32>, Option<Place>),
) -> bool {
    let task = match aimed(target) {
        None => {
            let Some(place) = place else { return false };
            let enemy = super::scenario_ai::random_hostile(world, player);
            Task { kind: KIND_OWN, mode: MODE, enemy, place: Some(place), target: None }
        }
        Some(id) => {
            let complex =
                |u: &&crate::units::Unit| crate::units::is_complex(world.class_of(u), u.class);
            let unit = world.unit(id).filter(complex).copied();
            let owner = unit.map_or(0, |u| u.owner);
            let kind = if unit.is_some() && owner == player { KIND_OWN } else { KIND_TARGET };
            Task { kind, mode: MODE, enemy: owner, place: None, target: unit.map(|u| u.id) }
        }
    };
    let added = world.tasks.push(player, task);
    assert!(player != 0, "a computer player's");
    assert!(added, "room for a task beside the {TASKS_MAX} listed");
    added
}

/// `FUN_0046f289`, the add of a hostile target: its task goes to the vector nothing reads (see
/// the module's head), so what is left of it is the hostile player drawn for a place.
pub(crate) fn draw_for_hostile(
    world: &mut World<'_>,
    player: u8,
    (target, place): (Option<u32>, Option<Place>),
) {
    assert!(player != 0, "a computer player's");
    assert!(place != Some(Place::Area(0)), "an area has an id");
    if aimed(target).is_none() && place.is_some() {
        let _ = super::scenario_ai::random_hostile(world, player);
    }
}

impl World<'_> {
    /// Computer player `player`'s task list from a saved game's (`LoadCombatManager_004708a1`
    /// and its repair 00471980), which holds the last task first. The file's bounds and kinds
    /// were checked before any of it was loaded (`crate::load_room`).
    pub(super) fn load_tasks(&mut self, player: u8, saved: &SignedList<'_, GroupTask>) {
        assert!(player != 0, "the world has no combat manager");
        for at in (0..self.tasks.of(player).len()).rev() {
            self.tasks.erase(player, at);
        }
        for task in saved.iter() {
            let pushed = self.tasks.push(player, Task::from_saved(self, &task));
            assert!(pushed, "checked as the file was read");
        }
        let span = self.tasks.span(player);
        self.tasks.entries[span].reverse();
        assert_eq!(self.tasks.counts[usize::from(player)], saved.count(), "every task");
    }

    /// The list as [`World::load_tasks`] takes it.
    pub(super) fn write_tasks<'a>(
        &self,
        player: u8,
        pieces: &mut crate::save_player::Pieces<'a>,
    ) -> Result<SignedList<'a, GroupTask>, scenario::Error> {
        let listed = self.tasks.of(player);
        let written = pieces.gather(listed.iter().rev().map(|t| t.to_saved(self)))?;
        assert_eq!(crate::map::index(written.count()), listed.len(), "every task");
        assert!(player != 0, "the world has no combat manager");
        Ok(written)
    }
}

/// `FUN_004717f0`, the list's prune: from the back, a task with neither a place that stands nor
/// a living target is erased.
fn prune(world: &mut World<'_>, player: u8) {
    let count = world.tasks.of(player).len();
    for at in (0..count).rev() {
        let task = world.tasks.of(player)[at];
        let living = task.target.and_then(|id| world.unit(id)).is_some_and(|u| u.hit_points > 0);
        if !living && !task.placed(world) {
            world.tasks.erase(player, at);
        }
    }
    let listed = world.tasks.of(player);
    assert!(listed.len() <= count, "only erased");
    assert!(listed.last().is_none_or(|t| t.place.is_some() || t.target.is_some()));
}

/// The guard post's chance of a post at a task (00476b7f..00476bd5): `0.05 n + 0.5` on the
/// stack, kept when at least 0.9, else 0.9, stored as `f32`.
pub(crate) fn chance(count: u32) -> f32 {
    let scaled = crate::scalar::X87::load_double(f64::from(count)) * CHANCE_STEP + CHANCE_BASE;
    let chance = if scaled < CHANCE_FLOOR { CHANCE_FLOOR } else { scaled.store() };
    assert!(chance >= CHANCE_FLOOR, "never below the floor");
    assert!(count > 0 || chance == CHANCE_FLOOR, "one task at least to matter");
    chance
}

/// A task the guard post takes (`ChooseRandomTaskInRegion_00470160`), with where it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub task: Task,
    /// Its target's tile, or a point of its rectangle area.
    pub tile: (u16, u16),
}

/// The tiles of a rectangle area a post may count by: the land's and the water's bytes
/// (00470160's second and third arguments).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grounds {
    pub land: bool,
    pub water: bool,
}

impl Grounds {
    pub(crate) const LAND: Grounds = Grounds { land: true, water: false };
    pub(crate) const WATER: Grounds = Grounds { land: false, water: true };
    pub(crate) const BOTH: Grounds = Grounds { land: true, water: true };
}

/// How many times `task` is a candidate in `area`: once with a living target standing there, and
/// not at all with one elsewhere (one off the map stands in no area, `GetAIAreaOfUnit_0042c49a`).
/// Without a living target it counts by a rectangle area alone (0047031f..004704a1): for the land,
/// when the post may stand on land and the rectangle has any, once if `area` is its main body
/// and else once for each of its tiles in `area`; then for the water the same way, beside.
fn weight(world: &World<'_>, task: &Task, (area, grounds): (u16, Grounds)) -> u32 {
    assert!(area != 0, "an area's id");
    let living = task.target.and_then(|id| world.unit(id)).filter(|u| u.hit_points > 0);
    if let Some(unit) = living {
        return u32::from(super::groups::own_area(world, unit) == area);
    }
    let Some(Place::Rectangle(id)) = task.place else { return 0 };
    let Some(record) = world.rectangle_areas().get(id).copied() else { return 0 };
    let kinds =
        u32::from(grounds.land && record.land > 0) + u32::from(grounds.water && record.water > 0);
    if kinds == 0 {
        return 0;
    }
    let each = if record.body == area { 1 } else { world.rectangle_tiles_in(id, area) };
    assert!(kinds <= 2, "the land and the water");
    kinds * each
}

/// `ChooseRandomTaskInRegion_00470160` for `player`'s sub-group in `area` (0, the area ignored,
/// chooses nothing): after the prune, from the back, each task as many times as [`weight`] says;
/// one draw `U(0, n − 1)` picks among them. The chosen task goes to its target's tile, or, its
/// point (0, 0) being off the map, to a random point of its rectangle area
/// (`EnsureTileOnMap_0047c537`, its slot 8's draws after the pick's), and holds when an AI area
/// lies there. The listed task keeps its point.
pub(crate) fn choose_in_area(
    world: &mut World<'_>,
    player: u8,
    (area, grounds): (u16, Grounds),
) -> Option<Chosen> {
    prune(world, player);
    if area == 0 {
        return None;
    }
    let weigh = |world: &World<'_>, task: &Task| weight(world, task, (area, grounds));
    let count = world.tasks.of(player).iter().map(|task| weigh(world, task)).sum::<u32>();
    if count == 0 {
        return None;
    }
    let mut left = world.random_below(count);
    let mut picked = None;
    for task in world.tasks.of(player).iter().rev() {
        let times = weigh(world, task);
        if left < times {
            picked = Some(*task);
            break;
        }
        left -= times;
    }
    let task = picked.expect("a draw below the sum");
    let living = task.target.and_then(|id| world.unit(id)).filter(|u| u.hit_points > 0);
    let point = match (living, task.place) {
        (Some(target), _) => {
            let (x, y) = world.anchor(target);
            (i32::try_from(x).ok()?, i32::try_from(y).ok()?)
        }
        (None, Some(Place::Rectangle(id))) => {
            // The diamond's corners are off every map of the original's.
            if world.map_tile((0, 0)).is_some() {
                (0, 0)
            } else {
                world.rectangle_random_point(id)?
            }
        }
        _ => unreachable!("only a target or a rectangle counts"),
    };
    let tile = (u16::try_from(point.0).ok()?, u16::try_from(point.1).ok()?);
    let holds = world.record_at(point) != 0;
    assert!(task.mode == MODE, "a listed task");
    holds.then_some(Chosen { task, tile })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
    use super::*;
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    /// A list round-trips through its words, erases keep the order, and words no list makes
    /// are refused.
    #[test]
    fn tasks_round_trip() {
        let mut room = vec![Task::default(); TASKS_MAX];
        let mut tasks = Tasks::over(&mut room);
        let place = Some(Place::Area(9));
        let at_place = Task { kind: KIND_OWN, mode: MODE, enemy: 3, place, target: None };
        let at_unit =
            Task { kind: KIND_TARGET, mode: MODE, enemy: 2, place: None, target: Some(77) };
        for task in [at_place, at_unit, at_place] {
            assert!(tasks.push(4, task));
        }
        tasks.erase(4, 0);
        assert_eq!(tasks.of(4), &[at_unit, at_place], "the order kept");
        let mut words = words_of(&tasks, 4);
        assert_eq!(words.len(), 1 + 2 * TASK_WORDS, "every word");
        assert_eq!(read_words(&words).as_deref(), Some(tasks.of(4)), "the same back");
        words[1] = u32::from(KIND_OWN) | 3 << 8;
        assert_eq!(read_words(&words), None, "mode 3 is no listed task's");
    }

    /// The players' lists share one room: an add and an erase in one leave the others as they
    /// were. A list may take the whole room, past which an add is refused and changes nothing.
    #[test]
    fn the_lists_share_one_room() {
        let mut room = vec![Task::default(); TASKS_MAX];
        let mut tasks = Tasks::over(&mut room);
        let mut kept: Vec<Vec<Task>> = vec![Vec::new(); PLAYER_COUNT_MAX];
        let mut rng = crate::seeded::Seeded::new(11);
        for step in 0..2000u32 {
            let player = 1 + rng.below(PLAYER_COUNT_MAX as u32 - 1) as u8;
            let list = &mut kept[usize::from(player)];
            if !list.is_empty() && rng.below(3) == 0 {
                let at = rng.below(list.len() as u32) as usize;
                tasks.erase(player, at);
                list.remove(at);
            } else {
                let target = Some(step);
                let task = Task { kind: KIND_TARGET, mode: MODE, enemy: 1, place: None, target };
                assert!(tasks.push(player, task));
                list.push(task);
            }
        }
        for (player, list) in (0u8..).zip(&kept) {
            assert_eq!(tasks.of(player), &list[..], "player {player}'s own");
        }
        let one = kept[1][0];
        while tasks.held() < TASKS_MAX {
            assert!(tasks.push(16, one));
        }
        assert!(!tasks.push(2, one), "full");
        assert_eq!(tasks.of(2), &kept[2][..], "a refusal changes nothing");
        tasks.reset();
        assert!(tasks.is_empty());
    }

    /// Adding at units (`FUN_0046f3a6`): the player's own soldier makes kind 1, another
    /// player's kind 7, each against its owner. The choice (`FUN_00470160`) in the soldiers'
    /// area draws once among both; with no area it chooses nothing and draws nothing; a dead
    /// target is pruned first, and erasing by target (`FUN_004716f9`) takes the last naming it.
    #[test]
    fn tasks_at_units_are_chosen_in_their_area() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let own = world.spawn(1, 1, 28.5, 32.5, None).unwrap();
        let theirs = world.spawn(2, 1, 30.5, 32.5, None).unwrap();
        assert!(add(&mut world, 1, (Some(own), None)));
        assert!(add(&mut world, 1, (Some(theirs), None)));
        assert!(!add(&mut world, 1, (None, None)), "nothing named, nothing listed");
        let listed = world.tasks.of(1);
        assert_eq!((listed[0].kind, listed[0].enemy, listed[0].target), (KIND_OWN, 1, Some(own)));
        assert_eq!((listed[1].kind, listed[1].enemy), (KIND_TARGET, 2), "at another's unit");
        let area = world.area_at(world.unit(own).unwrap().tile());
        assert_ne!(area, 0, "the soldiers stand in an area");
        let before = world.random_state();
        assert_eq!(choose_in_area(&mut world, 1, (0, Grounds::BOTH)), None, "no area, no choice");
        assert_eq!(world.random_state(), before, "and no draw");
        let chosen =
            choose_in_area(&mut world, 1, (area, Grounds::LAND)).expect("a task in the area");
        assert_ne!(world.random_state(), before, "one draw");
        assert!(chosen.task.target == Some(own) || chosen.task.target == Some(theirs));
        let away = world.index_of(own).unwrap();
        world.unit_mut(away).held = true;
        for _ in 0..8 {
            let chosen =
                choose_in_area(&mut world, 1, (area, Grounds::LAND)).expect("the other task");
            assert_eq!(chosen.task.target, Some(theirs), "one off the map is in no area");
        }
        world.unit_mut(away).held = false;
        assert!(remove_at_target(&mut world, 1, theirs));
        assert!(!remove_at_target(&mut world, 1, theirs), "once");
        assert_eq!(world.tasks.of(1).len(), 1, "the own soldier's left");
        let index = world.index_of(own).unwrap();
        world.unit_mut(index).hit_points = 0;
        assert_eq!(choose_in_area(&mut world, 1, (area, Grounds::LAND)), None, "dead, pruned");
        assert!(world.tasks.of(1).is_empty(), "the list emptied");
    }

    /// A save from before [`AREAS_VERSION`] names a tile, which becomes its area; one in no
    /// area leaves no place.
    #[test]
    fn an_older_save_s_tile_becomes_its_area() {
        let header = u32::from(KIND_OWN) | u32::from(MODE) << 8 | 1 << 24;
        let words = [2, header, 5 << 16 | 9, u32::MAX, header, 6 << 16, u32::MAX];
        let area_of = |tile: (u16, u16)| if tile == (5, 9) { 3 } else { 0 };
        let tasks = read_lists(&words, Some(&area_of)).expect("two tasks");
        assert_eq!(tasks[0].place, Some(Place::Area(3)), "the tile's area");
        assert_eq!(tasks[1].place, None, "a tile in none");
    }

    /// The world's first unit, whose id is 0, is no target to the add (0046f3f8): with an area
    /// the task is at the area, without one nothing is listed. A place is erased by its area
    /// (`FUN_004718ba`), the last one first. The add of a hostile target lists nothing and draws
    /// only for a place.
    #[test]
    fn a_place_is_an_area_and_unit_0_no_target() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let first = Some(Place::Area(1));
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        assert_eq!(world.spawn(0, 1, 28.5, 32.5, None), Ok(0), "the first unit");
        let theirs = world.spawn(2, 1, 30.5, 32.5, None).unwrap();
        assert!(!add(&mut world, 1, (Some(0), None)), "no target and no place");
        assert!(add(&mut world, 1, (Some(0), first)));
        let task = world.tasks.of(1)[0];
        assert_eq!((task.kind, task.enemy, task.place, task.target), (KIND_OWN, 2, first, None));
        assert!(!remove_at_place(&mut world, 1, Some(Place::Area(2))), "another area's");
        assert!(!remove_at_place(&mut world, 1, None), "no place");
        assert!(remove_at_place(&mut world, 1, first));
        let before = world.random_state();
        draw_for_hostile(&mut world, 1, (Some(theirs), first));
        assert_eq!(world.random_state(), before, "a target draws nothing");
        draw_for_hostile(&mut world, 1, (None, first));
        assert_ne!(world.random_state(), before, "a place draws its player");
        assert!(world.tasks.of(1).is_empty(), "and neither is listed");
    }

    /// Tasks as the original saves them, the last first (00471d16), come back in the list's
    /// order after the repair: a unit still there by its id, one gone as none, an area by its
    /// id though its point is (0, 0), and by its point where that lies in an area; and the list
    /// writes the same records again.
    #[test]
    fn a_saved_list_comes_back_in_order() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let theirs = world.spawn(2, 1, 30.5, 32.5, None).unwrap();
        let area = world.area_at(world.unit(theirs).unwrap().tile());
        assert_ne!(area, 0, "a recorded area");
        assert_eq!(world.record_at((0, 0)), 0, "off the diamond");
        let own = Task {
            kind: KIND_OWN,
            mode: MODE,
            enemy: 2,
            place: Some(Place::Area(area)),
            target: None,
        };
        let target = Some(theirs);
        let at_unit = Task { kind: KIND_TARGET, mode: MODE, enemy: 2, place: None, target };
        let mut gone = at_unit.to_saved(&world);
        gone.words[0] = theirs + 7;
        let mut by_point = own.to_saved(&world);
        (by_point.base.tile, by_point.base.word) = ([30, 32], 0);
        let saved = [at_unit.to_saved(&world), gone, by_point, own.to_saved(&world)];
        let mut buffer = vec![0u8; 42 * saved.len()];
        let list = SignedList::encode(&saved, &mut buffer).expect("four records");
        world.load_tasks(1, &list);
        world.build_sub_sectors();
        world.settle_serials(&Default::default(), &|_, _| 0);
        let missing = Task { target: None, ..at_unit };
        assert_eq!(world.tasks.of(1), &[own, own, missing, at_unit]);
        let mut room = vec![0u8; 42 * saved.len()];
        let mut pieces = crate::save_player::Pieces { rest: &mut room };
        let written: Vec<GroupTask> = world.write_tasks(1, &mut pieces).unwrap().iter().collect();
        let expected = [at_unit, missing, own, own].map(|t| t.to_saved(&world));
        assert_eq!(written, expected, "the last first again");
    }

    /// The chance as 00476b7f computes it: 0.9 until the tasks lift `0.05 n + 0.5` past it
    /// (eight tasks, 0.9 exactly on the stack, then 0.95 stored), never the smaller.
    #[test]
    fn the_chance_keeps_the_larger() {
        assert_eq!(chance(1), 0.9, "0.55 is below the floor");
        assert_eq!(chance(7), 0.9);
        assert_eq!(
            chance(8),
            crate::scalar::X87::load_double(8.0 * f64::from(0.05f32) + 0.5).store(),
            "the sum, stored"
        );
        assert_eq!(
            chance(9),
            crate::scalar::X87::load_double(9.0 * f64::from(0.05f32) + 0.5).store()
        );
        assert!(chance(9) > 0.9);
    }

    /// A list as words, the way a save writes it.
    fn words_of(tasks: &Tasks<'_>, player: u8) -> Vec<u32> {
        let mut words = Vec::new();
        tasks.visit(player, &mut |w| words.push(w));
        words
    }

    /// A place of any kind.
    fn seeded_place(rng: &mut crate::seeded::Seeded) -> Place {
        let id = 1 + rng.below(65535) as u16;
        let named = [
            Named::Unread,
            Named::Lasting,
            Named::PathArea(id),
            Named::Forest(id),
            Named::Town(rng.below(1 << 20)),
            Named::Herd(id),
            Named::Ahead(1 + rng.below(9)),
            Named::Gone,
        ][rng.below(8) as usize];
        match rng.below(3) {
            0 => Place::Area(id),
            1 => Place::Rectangle(id),
            _ => Place::Other { serial: 1 + rng.below(1 << 20), named },
        }
    }

    /// The list `words` reads as.
    fn read_words(words: &[u32]) -> Option<Vec<Task>> {
        read_lists(words, None)
    }

    /// The same, of an older save with `area_of`: the count, then as many tasks, as the save reads
    /// them.
    fn read_lists(words: &[u32], area_of: Option<&dyn Fn((u16, u16)) -> u16>) -> Option<Vec<Task>> {
        let mut words = words.iter().copied();
        let count = words.next()?;
        (0..count).map(|_| Task::read(&mut || words.next(), area_of)).collect()
    }

    /// Seeded lists round-trip through their words (the count, then five words a task), and
    /// erasing from anywhere keeps the order of the rest.
    #[test]
    fn seeded_lists_round_trip_and_erase_in_order() {
        let mut rng = crate::seeded::Seeded::new(7);
        let mut room = vec![Task::default(); TASKS_MAX];
        let mut tasks = Tasks::over(&mut room);
        for size in 0..=80 {
            let mut kept = Vec::new();
            for _ in 0..size {
                let place = rng.below(2) == 0;
                let task = Task {
                    kind: if rng.below(2) == 0 { KIND_OWN } else { KIND_TARGET },
                    mode: MODE,
                    enemy: u8::try_from(rng.below(PLAYER_COUNT_MAX as u32)).unwrap(),
                    place: place.then(|| seeded_place(&mut rng)),
                    target: (!place).then(|| rng.below(1 << 20)),
                };
                assert!(tasks.push(3, task));
                kept.push(task);
            }
            assert_eq!(words_of(&tasks, 3).len(), 1 + TASK_WORDS * size, "the count and tasks");
            while !kept.is_empty() {
                assert_eq!(tasks.of(3), &kept[..], "the order of the rest");
                assert_eq!(read_words(&words_of(&tasks, 3)).as_ref(), Some(&kept), "reads back");
                let at = rng.below(u32::try_from(kept.len()).unwrap()) as usize;
                tasks.erase(3, at);
                kept.remove(at);
            }
            assert!(tasks.is_empty());
        }
    }

    /// Words no list writes are refused, never mistaken: a kind that is
    /// neither, an enemy past the players, a located flag that is not 0 or 1, an area with no
    /// location, a location with no area or one past an id's room, and words that run out. Seeded words either read as the list that
    /// writes them or are refused.
    #[test]
    fn words_no_list_writes_are_refused() {
        let header = |kind: u32, mode: u32, enemy: u32, located: u32| {
            kind | mode << 8 | enemy << 16 | located << 24
        };
        let one = |header: u32, area: u32, target: u32| vec![1, header, area, target, 0, 0];
        let good = one(header(1, 2, 3, 1), 9, 77);
        assert!(read_words(&good).is_some());
        assert_eq!(read_words(&one(header(2, 2, 0, 0), 0, 0)), None, "kind 2");
        assert_eq!(read_words(&one(header(0, 2, 0, 0), 0, 0)), None, "kind 0");
        assert_eq!(read_words(&one(header(1, 1, 0, 0), 0, 0)), None, "mode 1");
        assert_eq!(read_words(&one(header(1, 2, PLAYER_COUNT_MAX as u32, 0), 0, 0)), None);
        assert_eq!(read_words(&one(header(1, 2, 0, 4), 9, 0)), None, "no such place");
        assert_eq!(read_words(&one(header(7, 2, 0, 0), 4, 0)), None, "an area with no place");
        assert_eq!(read_words(&one(header(1, 2, 0, 1), 0, 0)), None, "a place with no area");
        assert_eq!(read_words(&one(header(1, 2, 0, 1), 1 << 16, 0)), None, "past an id");
        assert_eq!(read_words(&good[..good.len() - 1]), None, "a word short");
        assert_eq!(read_words(&[]), None, "no count");
        let serial = |named: u32, value: u32| vec![1, header(1, 2, 0, 3), 9, 77, named, value];
        assert!(read_words(&serial(6, 2)).is_some(), "a record to come");
        assert_eq!(read_words(&serial(6, 0)), None, "one to come is not here");
        assert_eq!(read_words(&serial(1, 5)), None, "a lasting record has no number");
        assert_eq!(read_words(&serial(8, 0)), None, "no such record");
        let mut rng = crate::seeded::Seeded::new(99);
        let (mut read, mut refused) = (0u32, 0u32);
        let mut room = vec![Task::default(); TASKS_MAX];
        let mut list = Tasks::over(&mut room);
        for _ in 0..2000 {
            let count = rng.below(3);
            let mut words = vec![count];
            for _ in 0..count * 5 {
                // Mostly plausible headers, so some read.
                let word = match rng.below(6) {
                    0 => rng.next() as u32,
                    1 => header(1 + 6 * rng.below(2), 2, rng.below(10), rng.below(4)),
                    2 | 3 => rng.below(2),
                    _ => u32::MAX,
                };
                words.push(word);
            }
            match read_words(&words) {
                Some(tasks) => {
                    list.reset();
                    assert!(tasks.iter().all(|task| list.push(5, *task)));
                    assert_eq!(words_of(&list, 5), words, "reads as it writes");
                    read += 1;
                }
                None => refused += 1,
            }
        }
        assert!(read > 20 && refused > 20, "both outcomes: {read} read, {refused} refused");
    }

    /// The chance grows by `0.05` a task once past the floor, and never falls: it is the
    /// floor for up to seven tasks and rises with every task after, to the list's bound.
    #[test]
    fn the_chance_never_falls_with_tasks() {
        let mut last = chance(0);
        assert_eq!(last, CHANCE_FLOOR, "the floor with none");
        for count in 1..=TASKS_MAX as u32 {
            let now = chance(count);
            assert!(now >= last, "{count}: {now} below {last}");
            assert!(now >= CHANCE_FLOOR);
            if count <= 7 {
                assert_eq!(now, CHANCE_FLOOR, "{count} below the floor's crossing");
            }
            last = now;
        }
        assert!(chance(TASKS_MAX as u32) > 2.0, "0.05 * 32 + 0.5");
    }

    /// A target the cast to a complex unit refuses, a tree here, lists a task at nothing (kind
    /// 7, the world's player), which the next prune erases (0046f3a6).
    #[test]
    fn a_tree_is_no_target() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(5);
        world.spawn(0, 1, 28.5, 30.5, None).unwrap();
        let tree = world.spawn(0, 3, 30.5, 30.5, None).unwrap();
        assert_ne!(tree, 0, "not the world's first unit");
        let class = world.class_of(world.unit(tree).unwrap());
        assert!(!crate::units::is_complex(class, 3), "a simple resource");
        assert!(add(&mut world, 1, (Some(tree), None)), "a task all the same");
        let task = world.tasks.of(1)[0];
        assert_eq!((task.kind, task.enemy, task.target), (KIND_TARGET, 0, None));
        prune(&mut world, 1);
        assert!(world.tasks.of(1).is_empty(), "erased");
    }

    /// `ChooseRandomTaskInRegion_00470160` over rectangles, an area of land beside a lake: a
    /// rectangle whose main body is the area counts once, and any other once for each of its
    /// tiles there; for a post that takes both grounds, twice where it has both; and not at all
    /// for a ground it has none of. The pick's draw comes first, then the point's.
    #[test]
    fn a_rectangle_counts_by_its_tiles() {
        use crate::rectangle_areas::ScenarioArea;
        let mut shares = [0u32; 2];
        for seed in 0..64u32 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(seed.wrapping_mul(0x3b9a_ca07) >> 1);
            for (x, y) in (30..34).flat_map(|y| (34..38).map(move |x| (x, y))) {
                let deep = crate::map::TILE_CLASS_DEEP_WATER;
                assert!(world.map_mut().set_class(x, y, deep), "on the map");
            }
            world.analyze_map();
            world.build_sub_sectors();
            let (land, lake) = (world.record_at((28, 30)), world.record_at((34, 30)));
            let sides = |id, x, y| ScenarioArea { id, anchor: (0.0, 0.0), x, y };
            // The last listed is record 1: land alone, then both, 24 tiles of land and 4 of lake.
            let both = sides(1, (28.0, 34.0), (30.0, 33.0));
            world.list_rectangles_of(&[both, sides(2, (24.0, 26.0), (30.0, 31.0))]);
            let at = |id| Task {
                kind: KIND_OWN,
                mode: MODE,
                enemy: 2,
                place: Some(Place::Rectangle(id)),
                target: None,
            };
            let count =
                |world: &World<'_>, id, area, grounds| weight(world, &at(id), (area, grounds));
            let greatest = land.max(lake);
            let by = |area, tiles| if area == greatest { 1 } else { tiles };
            assert_eq!(count(&world, 1, land, Grounds::LAND), 1, "its main body");
            assert_eq!(count(&world, 1, land, Grounds::WATER), 0, "no water");
            assert_eq!(count(&world, 1, lake, Grounds::BOTH), 0, "none of its tiles");
            assert_eq!(count(&world, 2, land, Grounds::LAND), by(land, 24));
            assert_eq!(count(&world, 2, land, Grounds::BOTH), 2 * by(land, 24), "both grounds");
            assert_eq!(count(&world, 2, lake, Grounds::WATER), by(lake, 4));
            assert!(world.tasks.push(1, at(1)) && world.tasks.push(1, at(2)));
            let total = 1 + by(land, 24);
            let mut expected = rts_engine::random::Random::with_state(world.random_state());
            let picked = expected.integer_stored(0, i32::try_from(total - 1).unwrap());
            // From the back: the last listed fills the first places.
            let id = if picked < i32::try_from(by(land, 24)).unwrap() { 2 } else { 1 };
            let record = *world.rectangle_areas().get(id).unwrap();
            let x = expected.integer_truncated(0, record.x.1 - record.x.0) + record.x.0;
            let _ = expected.integer_truncated(0, 0);
            let y = expected.integer_truncated(record.y.0, record.y.1);
            let chosen = choose_in_area(&mut world, 1, (land, Grounds::LAND)).expect("a task");
            assert_eq!(chosen.task, at(id), "the one drawn");
            assert_eq!((i32::from(chosen.tile.0), i32::from(chosen.tile.1)), (x, y));
            assert_eq!(world.random_state(), expected.state(), "the pick, then the point");
            shares[usize::from(id) - 1] += 1;
        }
        assert!(shares.iter().all(|s| *s > 0), "both chosen: {shares:?}");
    }

    /// A loaded task's serial names the record that has it once the set-up has numbered them; it
    /// stays listed while that stands, one to come is named as it is made, and a rectangle's is
    /// written back as it was.
    #[test]
    fn a_loaded_serial_is_named_by_the_set_up() {
        use crate::rectangle_areas::ScenarioArea;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.analyze_map();
        let sides = ScenarioArea { id: 1, anchor: (0.0, 0.0), x: (30.0, 32.0), y: (30.0, 32.0) };
        world.list_rectangles_of(&[sides]);
        world.build_sub_sectors();
        world.settle_serials(&Default::default(), &|_, _| 0);
        let base = world.rectangle_serial(1);
        let at = |word, signed| GroupTask {
            base: GroupBase { tile: [0, 0], word, signed, tail: 0 },
            words: [u32::MAX, 2],
            float: 0.0,
            signed: [i32::from(KIND_OWN), i32::from(MODE)],
            flags: [0, 0],
        };
        let saved = [at(base, 8), at(base, 0), at(base + 1, 8), at(base + 2, 8), at(3, 5)];
        let tasks = saved.map(|t| Task::from_saved(&world, &t));
        tasks.iter().for_each(|t| assert!(world.tasks.push(1, *t)));
        world.settle_serials(&Default::default(), &|_, _| 0);
        let places = world.tasks.of(1).iter().map(|t| t.place);
        let places: Vec<_> = places.collect();
        let ahead = |serial, n| Some(Place::Other { serial, named: Named::Ahead(n) });
        let own = Some(Place::Rectangle(1));
        assert_eq!(places, [own, own, ahead(base + 1, 1), ahead(base + 2, 2), None]);
        let written = world.tasks.of(1)[0].to_saved(&world);
        assert_eq!(written.base, saved[0].base, "the serial back");
        world.serial_given(Named::Town(9));
        let places: Vec<_> = world.tasks.of(1)[2..4].iter().map(|t| t.place).collect();
        let town = Some(Place::Other { serial: base + 1, named: Named::Town(9) });
        assert_eq!(places, [town, ahead(base + 2, 1)], "the next is named, the other nearer");
        prune(&mut world, 1);
        assert_eq!(world.tasks.of(1).len(), 2, "no such town, and none to come");
    }
}
