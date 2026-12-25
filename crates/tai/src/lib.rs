//! Unit AI scripts (`Data\Unit AI Scripts\*.tai`): the state machines that drive every unit.
//!
//! A unit's behavior is a set of **actions** (its states), each with an ordered list of
//! **transitions**: a condition expression and the actions to go to when it holds or fails. The
//! game reads one script per behavior group (`dbobjects` `behavior_group_name`) at load time
//! (`FUN_00619b9d`); `notes/units.md` 3.3 describes the format and how the table runs. This
//! crate reads a script, with its includes, into caller-provided storage, as the loader does:
//!
//! - `/` starts a comment to the end of the line (one slash is enough); whitespace separates.
//! - `#include("Name.tai")` reads that script at that point into the same table. A missing
//!   one is skipped, as the loader skips a file it cannot open.
//! - `Action { ... }` adds transitions to an action, created when first named. A transition is
//!   `Condition`, `anyof(C1,C2,..)` or `allof(C1,C2,..)`, then `true(Action)` and or
//!   `false(Action)`, or `remove()`.
//! - A transition testing one condition (alone, or as a one-condition `anyof`) replaces, in
//!   place, every earlier one-condition transition of the action testing the same condition;
//!   without a target it removes them (`FUN_00618ed9`). Anything else is appended.
//! - A target no script defines becomes an action with no transitions once everything is read
//!   (`EEUnitTrigger::Link` 00618be0): a unit that enters it stays in it.
//! - Unknown names get id 0: an unknown action as a target does nothing, an unknown condition
//!   never holds. The Idle action (5000) always exists.
//!
//! The table is part of the simulation, so this crate is deterministic: `no_std`, no
//! allocation, no recursion (includes go on an explicit stack).
//!
//! # Modules
//!
//! - `names`: the action and condition names scripts use, and their ids.

#![no_std]

pub mod names;

/// Includes nest at most this deep.
pub const INCLUDE_DEPTH_MAX: u32 = 8;
/// A script and its includes, read, are at most this many bytes each.
pub const SCRIPT_BYTES_MAX: u32 = 1 << 20;
/// Conditions in one `anyof` or `allof`.
pub const EXPRESSION_CONDITIONS_MAX: u32 = 16;
/// The Idle action, which every table has.
pub const IDLE: u16 = 5000;

const _: () = assert!(INCLUDE_DEPTH_MAX >= 2 && EXPRESSION_CONDITIONS_MAX >= 2);

/// How a transition combines its conditions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// True when any condition holds (also a single condition).
    #[default]
    AnyOf,
    /// True when every condition holds.
    AllOf,
}

/// A run of entries in a pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub first: u32,
    pub count: u32,
}

impl Span {
    pub fn range(self) -> core::ops::Range<usize> {
        let end = self.first.checked_add(self.count).expect("spans lie in their pools");
        let range = index(self.first)..index(end);
        assert_eq!(range.len(), index(self.count));
        assert!(range.start <= range.end);
        range
    }
}

/// One transition: its conditions (ids, in the conditions pool) and its targets (action ids, 0
/// for none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transition {
    pub kind: Kind,
    pub conditions: Span,
    pub on_true: u16,
    pub on_false: u16,
    /// The action it belongs to; for the loader, which keeps every action's transitions in one
    /// pool until it groups them.
    pub action: u16,
}

/// An action and its transitions, in order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Action {
    pub id: u16,
    pub transitions: Span,
}

/// Where a table lives.
#[derive(Debug)]
pub struct Storage<'a> {
    pub actions: &'a mut [Action],
    pub transitions: &'a mut [Transition],
    pub conditions: &'a mut [u16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A script or include is larger than [`SCRIPT_BYTES_MAX`].
    TooLarge,
    /// Includes nest deeper than [`INCLUDE_DEPTH_MAX`].
    TooDeep,
    /// The storage has no room for another action, transition or condition.
    Full,
    /// A block is not closed, a brace is missing, or an expression is unterminated.
    Malformed { offset: u32 },
}

/// A loaded table: its actions sorted by id, each with its transitions in order.
#[derive(Debug)]
pub struct Table<'a> {
    actions: &'a [Action],
    transitions: &'a [Transition],
    conditions: &'a [u16],
}

impl<'a> Table<'a> {
    pub fn actions(&self) -> &'a [Action] {
        assert!(self.actions.is_sorted_by_key(|a| a.id));
        assert!(!self.actions.is_empty(), "Idle at least");
        self.actions
    }

    /// The action with `id`, if the table has it.
    pub fn action(&self, id: u16) -> Option<&'a Action> {
        let found = self.actions.binary_search_by_key(&id, |a| a.id).ok();
        let action = found.map(|at| &self.actions[at]);
        assert!(action.is_none_or(|a| a.id == id));
        assert!(action.is_some() || self.actions.iter().all(|a| a.id != id));
        action
    }

    /// An action's transitions, in the order they are tried.
    pub fn transitions(&self, action: &Action) -> &'a [Transition] {
        assert!(index(action.transitions.first) <= self.transitions.len());
        let transitions = &self.transitions[action.transitions.range()];
        assert!(transitions.iter().all(|t| t.action == action.id));
        transitions
    }

    /// A transition's condition ids.
    pub fn conditions(&self, transition: &Transition) -> &'a [u16] {
        let conditions = &self.conditions[transition.conditions.range()];
        assert!(!conditions.is_empty(), "a transition tests something");
        assert!(conditions.len() <= index(EXPRESSION_CONDITIONS_MAX));
        conditions
    }
}

/// `u32` to `usize`, lossless on the targets we build for.
pub fn index(value: u32) -> usize {
    const _: () = assert!(usize::BITS >= 32);
    let converted = usize::try_from(value).expect("usize holds u32");
    assert_eq!(u32::try_from(converted), Ok(value), "lossless both ways");
    converted
}

/// Loads the script `root` (its bytes) into `storage`. `include` returns the bytes of an
/// included script by the name between the quotes, without `.tai`, or `None` when there is no
/// such file.
pub fn load<'s, 'a>(
    root: &'s [u8],
    include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    storage: Storage<'a>,
) -> Result<Table<'a>, Error> {
    let mut loader = Loader { storage, actions: 0, transitions: 0, conditions: 0 };
    loader.add_action(IDLE)?;
    loader.read(root, include)?;
    loader.link()?;
    loader.group();
    let Loader { storage, actions, transitions, conditions } = loader;
    let table = Table {
        actions: &storage.actions[..index(actions)],
        transitions: &storage.transitions[..index(transitions)],
        conditions: &storage.conditions[..index(conditions)],
    };
    assert!(table.action(IDLE).is_some(), "every table has Idle");
    assert!(table.transitions.iter().all(|t| {
        [t.on_true, t.on_false].iter().all(|target| *target == 0 || table.action(*target).is_some())
    }));
    assert!(table.actions.iter().all(|a| a.transitions.first + a.transitions.count <= transitions));
    Ok(table)
}

/// What the reader expects next in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// An include or an action name.
    Top,
    /// The `{` after an action name.
    Open { action: u16 },
    /// A transition's expression, or `}`.
    Expression { action: u16 },
    /// A transition's targets, then the next expression or `}`.
    Targets { action: u16 },
}

/// One file being read: its bytes, where the reader is, and its state.
#[derive(Clone, Copy, Debug)]
struct Frame<'s> {
    bytes: &'s [u8],
    position: u32,
    state: State,
}

struct Loader<'a> {
    storage: Storage<'a>,
    actions: u32,
    transitions: u32,
    conditions: u32,
}

/// The transition being read: its conditions are already in the pool after `self.conditions`.
#[derive(Clone, Copy, Debug)]
struct Building {
    transition: Transition,
}

impl Loader<'_> {
    fn read<'s>(
        &mut self,
        root: &'s [u8],
        include: &mut dyn FnMut(&[u8]) -> Option<&'s [u8]>,
    ) -> Result<(), Error> {
        if u32::try_from(root.len()).map_or(true, |n| n > SCRIPT_BYTES_MAX) {
            return Err(Error::TooLarge);
        }
        let empty = Frame { bytes: &[], position: 0, state: State::Top };
        let mut stack = [empty; INCLUDE_DEPTH_MAX as usize];
        stack[0] = Frame { bytes: root, position: 0, state: State::Top };
        let mut depth = 1u32;
        let mut building: Option<Building> = None;
        // Every step consumes at least one byte of some file, and the files are bounded.
        for _ in 0..u64::from(SCRIPT_BYTES_MAX) * u64::from(INCLUDE_DEPTH_MAX) * 64 {
            let frame = &mut stack[index(depth - 1)];
            let Some((start, end)) = token(frame.bytes, &mut frame.position) else {
                if frame.state != State::Top {
                    return Err(Error::Malformed { offset: frame.position });
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
                continue;
            };
            let bytes = frame.bytes;
            assert!(start < end && index(end) <= bytes.len(), "a word lies in its file");
            let word = &bytes[index(start)..index(end)];
            if frame.state == State::Top && word.starts_with(b"#include") {
                let name = include_name(word).ok_or(Error::Malformed { offset: start })?;
                let Some(bytes) = include(name) else { continue };
                if u32::try_from(bytes.len()).map_or(true, |n| n > SCRIPT_BYTES_MAX) {
                    return Err(Error::TooLarge);
                }
                if depth == INCLUDE_DEPTH_MAX {
                    return Err(Error::TooDeep);
                }
                stack[index(depth)] = Frame { bytes, position: 0, state: State::Top };
                depth += 1;
                assert!(depth <= INCLUDE_DEPTH_MAX);
                continue;
            }
            let frame = &mut stack[index(depth - 1)];
            frame.state = self.step(frame.state, word, start, frame, &mut building)?;
        }
        unreachable!("bounded by the bytes read")
    }

    /// Advances one file's state by one word. A word after a transition's targets that is not
    /// itself a target ends the transition and is then read as the next expression or `}`.
    fn step(
        &mut self,
        state: State,
        word: &[u8],
        start: u32,
        frame: &mut Frame<'_>,
        building: &mut Option<Building>,
    ) -> Result<State, Error> {
        let State::Targets { action } = state else {
            return self.begin(state, word, start, frame, building);
        };
        let current = building.as_mut().ok_or(Error::Malformed { offset: start })?;
        if let Some(target) = target(word, b"true(") {
            current.transition.on_true = names::action(target);
        } else if let Some(target) = target(word, b"false(") {
            current.transition.on_false = names::action(target);
        } else if word != b"remove()" {
            let done = building.take().expect("checked above");
            self.add_transition(done.transition)?;
            let next = self.begin(State::Expression { action }, word, start, frame, building)?;
            assert!(!matches!(next, State::Open { .. }), "a block goes on or ends");
            return Ok(next);
        }
        assert!(building.is_some());
        Ok(state)
    }

    /// Reads a word in any state but a transition's targets.
    fn begin(
        &mut self,
        state: State,
        word: &[u8],
        start: u32,
        frame: &mut Frame<'_>,
        building: &mut Option<Building>,
    ) -> Result<State, Error> {
        assert!(!matches!(state, State::Targets { .. }));
        let next = match state {
            State::Top => {
                let action = names::action(word);
                self.add_action(action)?;
                State::Open { action }
            }
            State::Open { action } if word == b"{" => State::Expression { action },
            State::Expression { .. } if word == b"}" => State::Top,
            State::Expression { action } => {
                *building = Some(self.expression(action, word, start, frame)?);
                State::Targets { action }
            }
            State::Open { .. } | State::Targets { .. } => {
                return Err(Error::Malformed { offset: start });
            }
        };
        assert!(next != state || matches!(state, State::Top), "a word moves the reader on");
        assert_eq!(building.is_some(), matches!(next, State::Targets { .. }));
        Ok(next)
    }

    /// Reads an expression starting with `word` (which, for `anyof(`/`allof(`, may continue
    /// past whitespace up to its `)`), pushing its condition ids.
    fn expression(
        &mut self,
        action: u16,
        word: &[u8],
        start: u32,
        frame: &mut Frame<'_>,
    ) -> Result<Building, Error> {
        let first = self.conditions;
        let (kind, list) = if word.starts_with(b"anyof(") {
            (Kind::AnyOf, true)
        } else if word.starts_with(b"allof(") {
            (Kind::AllOf, true)
        } else {
            (Kind::AnyOf, false)
        };
        if list {
            // The list runs from after the parenthesis to the closing one, across whitespace.
            let open = start + 6;
            let close = (open..u32::try_from(frame.bytes.len()).expect("bounded"))
                .find(|at| frame.bytes[index(*at)] == b')')
                .ok_or(Error::Malformed { offset: start })?;
            for name in frame.bytes[index(open)..index(close)]
                .split(|b| matches!(b, b',' | b' ' | b'\t' | b'\r' | b'\n'))
                .filter(|name| !name.is_empty())
            {
                self.push_condition(names::condition(name))?;
            }
            frame.position = close + 1;
        } else {
            self.push_condition(names::condition(word))?;
        }
        let count = self.conditions - first;
        if count == 0 || count > EXPRESSION_CONDITIONS_MAX {
            return Err(Error::Malformed { offset: start });
        }
        assert!(list || count == 1, "a lone condition is one");
        assert!(frame.position <= u32::try_from(frame.bytes.len()).expect("bounded"));
        let conditions = Span { first, count };
        let transition = Transition { kind, conditions, on_true: 0, on_false: 0, action };
        Ok(Building { transition })
    }

    fn push_condition(&mut self, id: u16) -> Result<(), Error> {
        let slot = self.storage.conditions.get_mut(index(self.conditions)).ok_or(Error::Full)?;
        *slot = id;
        self.conditions += 1;
        assert!(index(self.conditions) <= self.storage.conditions.len());
        assert_eq!(self.storage.conditions[index(self.conditions - 1)], id);
        Ok(())
    }

    fn add_action(&mut self, id: u16) -> Result<(), Error> {
        let actions = &self.storage.actions[..index(self.actions)];
        if actions.iter().any(|a| a.id == id) {
            return Ok(());
        }
        let slot = self.storage.actions.get_mut(index(self.actions)).ok_or(Error::Full)?;
        *slot = Action { id, transitions: Span::default() };
        self.actions += 1;
        assert!(index(self.actions) <= self.storage.actions.len());
        assert!(
            self.storage.actions[..index(self.actions)].iter().filter(|a| a.id == id).count() == 1
        );
        Ok(())
    }

    /// Adds a transition by the loader's rule: a one-condition `anyof` replaces (or, without
    /// targets, removes) every earlier one-condition `anyof` on the same condition in the same
    /// action; anything else is appended.
    fn add_transition(&mut self, new: Transition) -> Result<(), Error> {
        let single = |t: &Transition| t.kind == Kind::AnyOf && t.conditions.count == 1;
        let condition = |t: &Transition| self.storage.conditions[index(t.conditions.first)];
        let mut matched = false;
        let mut kept = 0u32;
        if single(&new) {
            let wanted = condition(&new);
            let remove = new.on_true == 0 && new.on_false == 0;
            for at in 0..self.transitions {
                let old = self.storage.transitions[index(at)];
                let same = old.action == new.action && single(&old) && condition(&old) == wanted;
                matched |= same;
                if same && remove {
                    continue;
                }
                self.storage.transitions[index(kept)] = if same { new } else { old };
                kept += 1;
            }
            self.transitions = kept;
        }
        if matched {
            assert!(
                self.transitions <= u32::try_from(self.storage.transitions.len()).expect("bounded")
            );
            return Ok(());
        }
        let slot = self.storage.transitions.get_mut(index(self.transitions)).ok_or(Error::Full)?;
        *slot = new;
        self.transitions += 1;
        assert!(index(self.transitions) <= self.storage.transitions.len());
        assert_eq!(self.storage.transitions[index(self.transitions - 1)], new);
        Ok(())
    }

    /// Gives every transition's target an action (`EELinkScript` 00619a84 through
    /// `EEUnitAction::Link` and `EEUnitTrigger::Link` 00618be0): a target the scripts never
    /// name becomes an action without transitions, so a unit entering it stays there until
    /// something else moves it. Runs once everything is read, so a transition a later script
    /// replaced or removed adds nothing.
    fn link(&mut self) -> Result<(), Error> {
        let before = self.actions;
        for at in 0..self.transitions {
            let transition = self.storage.transitions[index(at)];
            for target in [transition.on_true, transition.on_false] {
                if target != 0 {
                    self.add_action(target)?;
                }
            }
        }
        assert!(self.actions >= before, "linking only adds actions");
        assert!(self.actions - before <= 2 * self.transitions, "at most one a target");
        Ok(())
    }

    /// Sorts the actions by id and gathers each action's transitions together, keeping their
    /// order (a stable sort by action, by insertion: the pool is a few hundred entries).
    fn group(&mut self) {
        let actions = &mut self.storage.actions[..index(self.actions)];
        actions.sort_unstable_by_key(|a| a.id);
        let transitions = &mut self.storage.transitions[..index(self.transitions)];
        for at in 1..transitions.len() {
            let mut hole = at;
            while hole > 0 && transitions[hole - 1].action > transitions[hole].action {
                transitions.swap(hole - 1, hole);
                hole -= 1;
            }
        }
        let mut first = 0u32;
        for action in actions.iter_mut() {
            let count = transitions.iter().filter(|t| t.action == action.id).count();
            let count = u32::try_from(count).expect("bounded by the pool");
            action.transitions = Span { first, count };
            first += count;
        }
        // Transitions of a block with an unknown name (action 0) belong to action 0, which
        // the actions list holds too, so every transition has its action.
        assert_eq!(first, self.transitions, "every transition belongs to an action");
        assert!(actions.windows(2).all(|w| w[0].id < w[1].id), "action ids are unique");
    }
}

/// The next whitespace-separated word from `position`, skipping comments (a `/` to the end of
/// the line). Braces are words of their own. Quotes keep spaces in a word (include names).
fn token(bytes: &[u8], position: &mut u32) -> Option<(u32, u32)> {
    let length = u32::try_from(bytes.len()).expect("scripts are bounded");
    let at = |p: u32| bytes[index(p)];
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n');
    while *position < length && (space(at(*position)) || at(*position) == b'/') {
        if at(*position) == b'/' {
            while *position < length && at(*position) != b'\n' {
                *position += 1;
            }
        } else {
            *position += 1;
        }
    }
    if *position == length {
        return None;
    }
    let start = *position;
    if matches!(at(start), b'{' | b'}') {
        *position += 1;
        return Some((start, start + 1));
    }
    let mut quoted = false;
    while *position < length {
        let byte = at(*position);
        if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && (space(byte) || matches!(byte, b'/' | b'{' | b'}')) {
            break;
        }
        *position += 1;
    }
    assert!(*position > start, "a word has a byte");
    assert!(*position <= length);
    Some((start, *position))
}

/// The name in `#include("Name.tai")`, without the extension. The loader takes the bytes from
/// the tenth to six before the end, so a trailing `;` spoils the name and the include finds
/// no file; that is kept.
fn include_name(word: &[u8]) -> Option<&[u8]> {
    if word.len() < 16 || !word.starts_with(b"#include(\"") {
        return None;
    }
    let name = &word[10..word.len() - 6];
    assert!(name.len() + 16 == word.len());
    assert!(word.starts_with(b"#include"));
    Some(name)
}

/// The name in `prefix Name )`, as in `true(Name)`.
fn target<'w>(word: &'w [u8], prefix: &[u8]) -> Option<&'w [u8]> {
    let inner = word.strip_prefix(prefix)?.strip_suffix(b")")?;
    assert!(inner.len() + prefix.len() + 1 == word.len());
    assert!(prefix.ends_with(b"("));
    Some(inner)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Loads `root` with `files` as includes into roomy storage, and returns the table's
    /// actions as (action, [(kind, conditions, true, false)]) for comparing.
    #[allow(clippy::type_complexity)]
    fn load_all(
        root: &[u8],
        files: &[(&[u8], &[u8])],
    ) -> Result<Vec<(u16, Vec<(Kind, Vec<u16>, u16, u16)>)>, Error> {
        let (mut actions, mut transitions, mut conditions) =
            (vec![Action::default(); 64], vec![Transition::default(); 64], vec![0u16; 256]);
        let storage = Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let mut include = |name: &[u8]| files.iter().find(|(n, _)| *n == name).map(|(_, b)| *b);
        let table = load(root, &mut include, storage)?;
        Ok(table
            .actions()
            .iter()
            .map(|a| {
                let list = table
                    .transitions(a)
                    .iter()
                    .map(|t| (t.kind, table.conditions(t).to_vec(), t.on_true, t.on_false))
                    .collect();
                (a.id, list)
            })
            .collect())
    }

    /// The grammar: comments (one slash), single conditions, `anyof` across whitespace,
    /// `allof`, both targets, unknown names as 0, and Idle always present.
    #[test]
    fn reads_actions_and_transitions() {
        let script =
            b"// a comment\r\nIdle\r\n{\r\n\tCanISeeEnemy true(CheckRange) / note\r\n}\r\n\
            CheckRange { anyof(EnemyUnitDestroyed, CeaseFire) true(Idle)\n\
            allof(Reloaded,NoSuchCondition) true(AttackEnemyUnit) false(NoSuchAction) }";
        let table = load_all(script, &[]).unwrap();
        let (idle, check, attack) = (5000, 2013, 2001);
        let (see, destroyed, cease, reloaded) = (
            names::condition(b"CanISeeEnemy"),
            names::condition(b"EnemyUnitDestroyed"),
            names::condition(b"CeaseFire"),
            names::condition(b"Reloaded"),
        );
        assert_eq!(names::action(b"CheckRange"), check);
        let expected = vec![
            (
                check,
                vec![
                    (Kind::AnyOf, vec![destroyed, cease], idle, 0),
                    (Kind::AllOf, vec![reloaded, 0], attack, 0),
                ],
            ),
            (idle, vec![(Kind::AnyOf, vec![see], check, 0)]),
            // Named only as a target: linked as an action without transitions.
            (attack, vec![]),
        ];
        let mut expected = expected;
        expected.sort_by_key(|(id, _)| *id);
        assert_eq!(table, expected);
    }

    /// Overrides as the loader makes them: a later one-condition transition replaces the
    /// included one in place, `remove()` drops one, and `allof` transitions only append.
    #[test]
    fn later_single_conditions_replace_and_remove() {
        let base: &[u8] = b"Idle { Reloaded true(Idle) CeaseFire true(Idle) \
            allof(Reloaded,CeaseFire) true(Idle) AlwaysTrue true(Idle) }";
        let root = b"#include(\"Base.tai\")\nIdle { CeaseFire true(Stop) AlwaysTrue remove() \
            allof(Reloaded,CeaseFire) true(Stop) }";
        let mut table = load_all(root, &[(b"Base", base)]).unwrap();
        let linked = table.iter().position(|(id, _)| *id == names::action(b"Stop")).unwrap();
        assert_eq!(table.remove(linked).1, vec![], "the target has an action of its own");
        let (reloaded, cease) = (names::condition(b"Reloaded"), names::condition(b"CeaseFire"));
        let stop = names::action(b"Stop");
        assert_eq!(
            table,
            vec![(
                5000,
                vec![
                    (Kind::AnyOf, vec![reloaded], 5000, 0),
                    (Kind::AnyOf, vec![cease], stop, 0),
                    (Kind::AllOf, vec![reloaded, cease], 5000, 0),
                    (Kind::AllOf, vec![reloaded, cease], stop, 0),
                ]
            )]
        );
    }

    /// A target no script defines is an action without transitions (`EEUnitTrigger::Link`
    /// 00618be0); one only a removed or replaced transition named is none, since linking runs
    /// after everything is read; and a table without room for it is full.
    #[test]
    fn undefined_targets_become_empty_actions() {
        let script = b"Idle { CeaseFire true(CheckRange) Reloaded true(Advance) \
            AlwaysTrue false(Stop) } Idle { Reloaded remove() AlwaysTrue true(Dead) }";
        let table = load_all(script, &[]).unwrap();
        let of = |name: &[u8]| table.iter().find(|(id, _)| *id == names::action(name));
        assert_eq!(of(b"CheckRange").unwrap().1, vec![]);
        assert_eq!(of(b"Dead").unwrap().1, vec![]);
        assert!(of(b"Advance").is_none(), "its transition was removed");
        assert!(of(b"Stop").is_none(), "its transition was replaced");
        assert_eq!(table.len(), 3);
        let (mut actions, mut transitions, mut conditions) =
            ([Action::default(); 2], [Transition::default(); 4], [0u16; 4]);
        let storage = Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        assert_eq!(load(script, &mut |_| None, storage).unwrap_err(), Error::Full);
    }

    /// Bad input is an error, never a panic: unclosed blocks, a missing brace, an unterminated
    /// list, a self-include past the depth limit; a missing include is skipped.
    #[test]
    fn rejects_malformed_scripts() {
        assert!(matches!(
            load_all(b"Idle { Reloaded true(Idle)", &[]),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(load_all(b"Idle Reloaded", &[]), Err(Error::Malformed { .. })));
        assert!(matches!(load_all(b"Idle { anyof(Reloaded", &[]), Err(Error::Malformed { .. })));
        let looping: &[u8] = b"#include(\"Loop.tai\")";
        assert_eq!(load_all(looping, &[(b"Loop", looping)]), Err(Error::TooDeep));
        assert_eq!(load_all(b"#include(\"Missing.tai\")", &[]).unwrap().len(), 1);
        let semicolon = b"#include(\"Base.tai\");";
        let base: &[u8] = b"Stop { AlwaysTrue true(Idle) }";
        assert_eq!(load_all(semicolon, &[(b"Base", base)]).unwrap().len(), 1, "no such file");
    }
}

#[cfg(test)]
mod corrupted {
    extern crate std;
    use super::*;
    use std::vec;

    /// Corrupted scripts give an error or a table, never a panic: a small script with includes
    /// has random bytes overwritten, inserted or cut, thousands of times, from fixed seeds.
    #[test]
    fn corrupted_scripts_never_panic() {
        let base: &[u8] = b"// Base\nIdle { CanISeeEnemy true(CheckRange) }\n\
            CheckRange { anyof(EnemyUnitDestroyed,CeaseFire) true(Idle) false(Stop)\n\
            allof(Reloaded,UnitInWeaponRange) true(AttackEnemyUnit) Reloaded remove() }";
        let root: &[u8] = b"#include(\"Base.tai\")\nStop { AlwaysTrue true(Idle) }";
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |bound: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 33).unwrap() % bound
        };
        let bytes = b"{}()\"/,# \nanyoftrueIdle";
        for _ in 0..4000 {
            let (mut a, mut b) = (base.to_vec(), root.to_vec());
            for _ in 0..1 + next(4) {
                let target = if next(2) == 0 { &mut a } else { &mut b };
                let at = next(target.len() + 1);
                match next(3) {
                    0 if at < target.len() => target[at] = bytes[next(bytes.len())],
                    1 => target.insert(at, bytes[next(bytes.len())]),
                    _ if at < target.len() => drop(target.remove(at)),
                    _ => {}
                }
            }
            let (mut actions, mut transitions, mut conditions) =
                (vec![Action::default(); 16], vec![Transition::default(); 16], vec![0u16; 32]);
            let storage = Storage {
                actions: &mut actions,
                transitions: &mut transitions,
                conditions: &mut conditions,
            };
            let mut include = |name: &[u8]| (name == b"Base").then_some(a.as_slice());
            if let Ok(table) = load(&b, &mut include, storage) {
                assert!(table.action(IDLE).is_some());
            }
        }
    }
}
