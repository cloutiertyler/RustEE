//! The triggers tab's edits on the scenario chunk (kind 6): its five pools (`EESETriggerScreen`
//! shows them as the Trigger, Condition, Effect, Object and Area pages, strings 0x765b to
//! 0x765f) read into lists, changed, and written back with `scenario::triggers::write`.
//!
//! **The original [sure for what is cited].** Each page's New, Duplicate and Delete (strings
//! 0x7660 to 0x7662) call the manager: `CreateTrigger` (005a095c) and its kin take the pool's
//! counter (`+0x220` to `+0x230`), name the record `<Trigger %d>` with the counter as it was,
//! raise the counter and give the record the raised value as its id; `CopyTrigger` (005a1764)
//! and its kin name the copy `<%s_%s>` (008af0f8) from the name without its brackets and
//! string 0x32ca ("Copy"), with a new id the same way (an area's counter rises by two). A new
//! or copied condition goes before the Exists conditions (kind 1), and a new or copied object
//! brings its own Exists condition at the end (`copy_name`, `Lists::add`). A record is made by
//! its class's constructor: a trigger is on with one reference of each kind (`005b90b2` sets
//! `+0x58`); a condition tests player 1's (spec 7) stockpile 2 equal to player 2's (spec
//! 8), at difficulty 1 (`005aa5eb`: `+0x40` 2, `+0x64` 7, `+0x50` 2, `+0x44` 2, `+0x68` 8,
//! `+0x54` 2, `+0x48` 1); an object (`005b57c5`) is named `<NONE>` (0x32c9), owned by spec 7,
//! tests the players of spec 7, counts 1 to 1 and is dynamic and frozen (`+0x80`, `+0x81`).
//! `DeleteCondition` (005a0d2b) and its kin delete the record and call the pool's remap
//! (`RemapConditionIndex` 005a2ac8 and its kin, through every trigger, condition and effect)
//! with the deleted index and -1; `MoveConditionDown` (005a0a3c) remaps the two indices it
//! swaps. The priority buttons (`IncPriority` 0056cd87, `DecPriority` 0056c955) move a record
//! down or up the list.
//!
//! **What follows a record.** `trigger_remap` renumbers the references and sorts a pool.

use scenario::triggers::{
    self as file, ConditionReference, ConditionReferences, EffectReference, EffectReferences,
    Record,
};

/// The five pages, in the original's order, with their captions' string ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pool {
    Trigger,
    Condition,
    Effect,
    Object,
    Area,
}

pub(super) const POOLS: [(Pool, u32, &str); 5] = [
    (Pool::Trigger, 0x765b, "Trigger"),
    (Pool::Condition, 0x765c, "Condition"),
    (Pool::Effect, 0x765d, "Effect"),
    (Pool::Object, 0x765e, "Object"),
    (Pool::Area, 0x765f, "Area"),
];

impl Pool {
    /// The built-in entries before the file's records (a record at `at` has index `at + this`).
    pub(super) fn built_in(self) -> u32 {
        let built_in = match self {
            Pool::Trigger => 0,
            Pool::Condition => file::BUILT_IN_CONDITIONS,
            Pool::Effect => file::BUILT_IN_EFFECTS,
            Pool::Object => file::BUILT_IN_OBJECTS,
            Pool::Area => file::BUILT_IN_AREAS,
        };
        assert!(built_in <= 2, "at most two built-in entries");
        assert!(self != Pool::Trigger || built_in == 0, "triggers have none");
        built_in
    }

    /// Its place among the five.
    pub(super) fn slot(self) -> usize {
        let slot = POOLS.iter().position(|(pool, _, _)| *pool == self).unwrap_or(0);
        assert!(slot < 5, "one of five");
        assert_eq!(POOLS[slot].0, self, "found");
        slot
    }
}

/// Which side of a trigger's statement: its conditions (If) or its effects (Then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Statement {
    If,
    Then,
}

/// A change to one reference of a trigger's statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// Negates a condition ("not", 0x76b4).
    Not,
    /// Refers to the condition or effect at this index (a line of the combo box's open list).
    Set(u32),
    /// Sets the link after it to End, And or Or (a line of the operator combo box's list); on
    /// the last entry And or Or makes the next (`ChangeOperator` 00586437).
    SetLink(u32),
    /// Removes the reference ("Del", 0x76be).
    Remove,
}

/// The chunk's records, read for an edit or a look, and written back.
#[derive(Clone, Debug)]
pub(crate) struct Lists<'a> {
    pub summary: file::Summary<'a>,
    pub triggers: Vec<file::Trigger<'a>>,
    pub conditions: Vec<file::Condition<'a>>,
    pub effects: Vec<file::Effect<'a>>,
    pub objects: Vec<file::Object<'a>>,
    pub areas: Vec<file::Area<'a>>,
    pub pending: Vec<file::Pending>,
    /// The recorded copies a saved game runs again (a scenario's load drops them).
    pub extra: Vec<file::Effect<'a>>,
    /// Each trigger's references, decoded; `touched` marks the triggers whose references an
    /// edit changed, which are encoded afresh (the others keep their bytes, a stored -1
    /// included).
    pub ifs: Vec<Vec<ConditionReference>>,
    pub thens: Vec<Vec<EffectReference>>,
    pub touched: Vec<bool>,
    /// Each effect's list of object indices (`+0x8`), decoded, for the renumbering to change.
    pub groups: Vec<Vec<u32>>,
}

/// The chunk of a scenario with no triggers yet: empty pools, the counters at 0, the pass
/// clock at 500 ms as in every campaign file, and empty texts.
pub(crate) fn empty_chunk() -> Vec<u8> {
    let summary = file::Summary {
        triggers: 0,
        conditions: 0,
        effects: 0,
        objects: 0,
        areas: 0,
        pending: 0,
        extra: 0,
        dialog_messages: 0,
        dialog: file::DialogMessages::EMPTY,
        ids_last: [0; 5],
        clock_ms: 0.0,
        pass_ms: 500.0,
        texts: [&[]; 7],
        camera_panning: 0,
        camera_target_x: 0.0,
        camera_target_y: 0.0,
        flag_236: 0,
        localization: &[],
        localization_2: &[],
    };
    let lists = Lists::of(summary);
    let body = lists.write().expect("an empty manager writes");
    assert!(Lists::read(&body).is_ok(), "and reads back");
    assert!(body.len() > 4 * 7, "the counts and the tail");
    body
}

impl<'a> Lists<'a> {
    fn of(summary: file::Summary<'a>) -> Lists<'a> {
        let lists = Lists {
            summary,
            triggers: Vec::new(),
            conditions: Vec::new(),
            effects: Vec::new(),
            objects: Vec::new(),
            areas: Vec::new(),
            pending: Vec::new(),
            extra: Vec::new(),
            ifs: Vec::new(),
            thens: Vec::new(),
            touched: Vec::new(),
            groups: Vec::new(),
        };
        assert!(lists.triggers.is_empty(), "no records yet");
        assert!(lists.ifs.is_empty() && lists.touched.is_empty(), "no references yet");
        lists
    }

    /// The records of chunk `body`, at the only version the reader reads.
    pub(crate) fn read(body: &'a [u8]) -> Result<Lists<'a>, String> {
        let mut records = Vec::new();
        let (major, minor) = (file::FORMAT_MAJOR, file::FORMAT_MINOR);
        let summary = file::read(body, major, minor, &mut |record| records.push(record))
            .map_err(|e| format!("triggers: {e:?}"))?;
        let mut lists = Lists::of(summary);
        for record in records {
            match record {
                Record::Trigger(t) => {
                    lists.ifs.push(t.conditions.clone().collect());
                    lists.thens.push(t.effects.clone().collect());
                    lists.touched.push(false);
                    lists.triggers.push(t);
                }
                Record::Condition(c) => lists.conditions.push(c),
                Record::Effect(e) => {
                    lists.groups.push(e.unit_ids.clone().collect());
                    lists.effects.push(e);
                }
                Record::Object(o) => lists.objects.push(o),
                Record::Area(a) => lists.areas.push(a),
                Record::Pending(p) => lists.pending.push(p),
                Record::Extra(e) => lists.extra.push(e),
            }
        }
        assert_eq!(lists.triggers.len(), lists.ifs.len(), "references for every trigger");
        assert_eq!(lists.summary.triggers as usize, lists.triggers.len(), "every trigger read");
        Ok(lists)
    }

    /// The chunk's bytes, every untouched field as it was read.
    pub(crate) fn write(&self) -> Result<Vec<u8>, String> {
        let mut spaces: Vec<(Vec<u8>, Vec<u8>)> = self
            .ifs
            .iter()
            .zip(&self.thens)
            .map(|(i, t)| {
                let conditions = ConditionReferences::bytes_for(i);
                (vec![0; conditions], vec![0; EffectReferences::bytes_for(t)])
            })
            .collect();
        let mut triggers: Vec<file::Trigger<'_>> = self.triggers.clone();
        let edited = triggers.iter_mut().zip(spaces.iter_mut()).enumerate();
        for (at, (trigger, (conditions, effects))) in edited {
            if self.touched[at] {
                trigger.conditions = ConditionReferences::encode(&self.ifs[at], conditions);
                trigger.effects = EffectReferences::encode(&self.thens[at], effects);
            }
        }
        let mut lists: Vec<Vec<u8>> = self.groups.iter().map(|g| vec![0; g.len() * 4]).collect();
        let mut effects: Vec<file::Effect<'_>> = self.effects.clone();
        for ((effect, group), bytes) in effects.iter_mut().zip(&self.groups).zip(&mut lists) {
            effect.unit_ids = file::UnitIds::encode(group, bytes);
        }
        assert_eq!(self.groups.len(), effects.len(), "a list an effect");
        let pools = file::Pools {
            triggers: &triggers,
            conditions: &self.conditions,
            effects: &effects,
            objects: &self.objects,
            areas: &self.areas,
            pending: &self.pending,
            extra: &self.extra,
        };
        let length = file::write::bytes(&pools, &self.summary).map_err(|e| format!("{e:?}"))?;
        let mut body = vec![0u8; length as usize];
        let written =
            file::write(&pools, &self.summary, &mut body).map_err(|e| format!("{e:?}"))?;
        assert_eq!(written, length, "as measured");
        assert_eq!(triggers.len(), self.touched.len(), "a flag a trigger");
        Ok(body)
    }

    /// The records in pool `pool`.
    pub(super) fn count(&self, pool: Pool) -> u32 {
        let count = match pool {
            Pool::Trigger => self.triggers.len(),
            Pool::Condition => self.conditions.len(),
            Pool::Effect => self.effects.len(),
            Pool::Object => self.objects.len(),
            Pool::Area => self.areas.len(),
        };
        let count = u32::try_from(count).expect("bounded by the reader");
        assert!(count <= file::RECORD_COUNT_MAX, "a count the reader takes");
        assert!(self.ifs.len() == self.triggers.len(), "references for every trigger");
        count
    }

    /// The name of record `index` of `pool` as the editor's lists show it
    /// (`EEScenarioManager::GetAreaNames` 005a3187, `GetTriggerNames` 005a37da and their kin):
    /// with the manager's byte `+0x236` set, the record's id in brackets first (`[%d]`,
    /// 008af17c, then the name). A built-in entry's id is 0, its constructor's.
    pub(super) fn listed_name(&self, pool: Pool, index: u32) -> String {
        let name = self.name(pool, index);
        let at = index.checked_sub(pool.built_in()).map(|at| at as usize);
        let id = at.and_then(|at| match pool {
            Pool::Trigger => self.triggers.get(at).map(|r| r.id),
            Pool::Condition => self.conditions.get(at).map(|r| r.id),
            Pool::Effect => self.effects.get(at).map(|r| r.id),
            Pool::Object => self.objects.get(at).map(|r| r.id),
            Pool::Area => self.areas.get(at).map(|r| r.id),
        });
        let listed = match id {
            Some(id) if self.summary.flag_236 != 0 => format!("[{id}]{name}"),
            None if self.summary.flag_236 != 0 && index < pool.built_in() => format!("[0]{name}"),
            _ => name.clone(),
        };
        assert!(listed.ends_with(&name), "the name last");
        assert!(self.summary.flag_236 != 0 || listed == name, "bare without the byte");
        listed
    }

    /// The name of record `at` of `pool`, or the built-in's for an index below the file's.
    pub(super) fn name(&self, pool: Pool, index: u32) -> String {
        let Some(at) = index.checked_sub(pool.built_in()) else { return "<NONE>".to_owned() };
        let at = at as usize;
        let name = match pool {
            Pool::Trigger => self.triggers.get(at).map(|r| r.name),
            Pool::Condition => self.conditions.get(at).map(|r| r.name),
            Pool::Effect => self.effects.get(at).map(|r| r.name),
            Pool::Object => self.objects.get(at).map(|r| r.name),
            Pool::Area => self.areas.get(at).map(|r| r.name),
        };
        let named = name.map_or_else(|| format!("({index})"), latin);
        assert!(!named.is_empty() || name.is_some(), "a name or a number");
        assert!(at <= u32::MAX as usize, "an index");
        named
    }
}

/// Bytes of the game's single-byte strings as text (each byte its own character, Latin-1).
pub(super) fn latin(bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| char::from(*b)).collect();
    assert_eq!(text.chars().count(), bytes.len(), "a character a byte");
    assert!(bytes.len() < 1 << 20, "a string of the file");
    text
}

/// Text typed in the editor as the game's single-byte strings: Latin-1, other characters as
/// `?`.
pub(super) fn bytes_of(text: &str) -> Vec<u8> {
    let bytes: Vec<u8> = text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
    assert_eq!(bytes.len(), text.chars().count(), "a byte a character");
    assert!(!bytes.contains(&0) || text.contains('\0'), "no NUL made up");
    bytes
}

/// A new record's name, `<Trigger %d>` and its kin with the pool's counter as it is. An object
/// is not named by `CreateObject` (005a081f): it keeps its constructor's `<NONE>` (0x32c9), and
/// its Exists condition, made with it, is named `<%d:%s %s>` (008af0e0) from the condition
/// counter once raised, the object's name and "Exists" (0x32cb); the two names come joined by
/// a NUL, which no name of the file holds ([`Lists::add`] splits them).
pub(super) fn new_name(lists: &Lists<'_>, pool: Pool) -> Vec<u8> {
    let counter = lists.summary.ids_last[pool.slot()];
    let name = if pool == Pool::Object {
        let condition = lists.summary.ids_last[Pool::Condition.slot()].wrapping_add(1);
        format!("<NONE>\0<{condition}:<NONE> Exists>")
    } else {
        format!("<{} {counter}>", POOLS[pool.slot()].2)
    };
    assert!(name.starts_with('<') && name.ends_with('>'), "bracketed");
    assert!(name.len() < 64, "a short name");
    name.into_bytes()
}

/// A copy's name (`CopyTrigger` 005a1764 and its kin): a name of more than two characters
/// that opens with `<` loses it, and then a closing `>`; the copy is `<%s_%s>` (008af0f8) of
/// what is left and string 0x32ca ("Copy"), so `<Trigger 3>` becomes `<Trigger 3_Copy>`. An
/// object without the brackets is `%s_%s` (008af100, `CopyObject` 005a1505), and its copy's
/// Exists condition is the copy's name, a space and "Exists", joined by a NUL as
/// [`new_name`]'s are.
pub(super) fn copy_name(lists: &Lists<'_>, pool: Pool, at: u32) -> Vec<u8> {
    let name: Vec<char> = lists.name(pool, at + pool.built_in()).chars().collect();
    let bracketed = name.len() > 2 && name[0] == '<';
    let mut inner = if bracketed { &name[1..] } else { &name[..] };
    if bracketed && inner.last() == Some(&'>') {
        inner = &inner[..inner.len() - 1];
    }
    let inner: String = inner.iter().collect();
    let copy = if pool == Pool::Object && !bracketed {
        format!("{inner}_Copy")
    } else {
        format!("<{inner}_Copy>")
    };
    let joined = if pool == Pool::Object { format!("{copy}\0{copy} Exists") } else { copy };
    assert!(joined.contains("_Copy"), "a copy's name");
    assert!(pool == Pool::Object || joined.starts_with('<'), "bracketed");
    bytes_of(&joined)
}

/// The two names a NUL joins (`new_name`, `copy_name`), or the one with none.
fn split_names(name: &[u8]) -> (&[u8], &[u8]) {
    let (first, second) = match name.iter().position(|b| *b == 0) {
        Some(at) => (&name[..at], &name[at + 1..]),
        None => (name, &name[name.len()..]),
    };
    assert!(!first.contains(&0), "one name");
    assert!(first.len() + second.len() <= name.len());
    (first, second)
}

impl<'a> Lists<'a> {
    /// Takes the pool's next id, raising its counter (`+0x220` and on).
    fn next_id(&mut self, pool: Pool) -> u32 {
        let counter = &mut self.summary.ids_last[pool.slot()];
        *counter = counter.wrapping_add(1);
        let id = *counter;
        assert_eq!(self.summary.ids_last[pool.slot()], id, "the counter raised");
        assert!(pool.slot() < 5, "a counter of the five");
        id
    }

    /// Appends a new record to `pool`, named `name`, as the original's constructors make it.
    pub(super) fn add(&mut self, pool: Pool, name: &'a [u8]) -> bool {
        if self.count(pool) >= file::RECORD_COUNT_MAX {
            return false;
        }
        if pool == Pool::Object && self.count(Pool::Condition) >= file::RECORD_COUNT_MAX {
            return false;
        }
        let before = self.count(pool);
        let id = self.next_id(pool);
        match pool {
            Pool::Trigger => {
                self.triggers.push(new_trigger(id, name));
                // The constructor gives a trigger one reference of each kind, to the
                // built-ins, linked End (`005b90b2`: `SetCondition(0, 0, 0)`, `SetEffect`).
                self.ifs.push(vec![ConditionReference {
                    not: 0,
                    link: file::LINK_END,
                    condition: 0,
                }]);
                self.thens.push(vec![EffectReference {
                    delay_seconds: 0,
                    link: file::LINK_END,
                    effect: 0,
                }]);
                self.touched.push(true);
            }
            Pool::Condition => self.insert_condition(new_condition(id, name)),
            Pool::Effect => {
                self.effects.push(new_effect(id, name));
                self.groups.push(Vec::new());
            }
            Pool::Object => {
                let (name, exists) = split_names(name);
                self.objects.push(new_object(id, name));
                self.add_exists(exists);
            }
            Pool::Area => self.areas.push(new_area(id, name)),
        }
        assert_eq!(self.count(pool), before + 1, "one record more");
        assert_eq!(self.ifs.len(), self.triggers.len(), "references for every trigger");
        true
    }

    /// Appends a copy of record `at` of `pool`, named `name`, with a new id.
    pub(super) fn duplicate(&mut self, pool: Pool, at: u32, name: &'a [u8]) -> bool {
        if at >= self.count(pool) || self.count(pool) >= file::RECORD_COUNT_MAX {
            return false;
        }
        if pool == Pool::Object && self.count(Pool::Condition) >= file::RECORD_COUNT_MAX {
            return false;
        }
        let before = self.count(pool);
        // `CopyArea` (005a0ff9) raises its counter by two and gives the copy the first.
        let id = if pool == Pool::Area {
            let id = self.next_id(pool);
            self.next_id(pool);
            id
        } else {
            self.next_id(pool)
        };
        let at = at as usize;
        match pool {
            Pool::Trigger => {
                // `EESMTrigger::Copy` (005b9261) takes the names, both lists, the switches,
                // the hold time and the cinematic flag, not the hold timer's start.
                let copy =
                    file::Trigger { id, name, hold_start_ms: 0, ..self.triggers[at].clone() };
                self.triggers.push(copy);
                self.ifs.push(self.ifs[at].clone());
                self.thens.push(self.thens[at].clone());
                self.touched.push(self.touched[at]);
            }
            Pool::Condition => {
                self.insert_condition(file::Condition { id, name, ..self.conditions[at].clone() });
            }
            Pool::Effect => {
                self.effects.push(file::Effect { id, name, ..self.effects[at].clone() });
                self.groups.push(self.groups[at].clone());
            }
            Pool::Object => {
                let (name, exists) = split_names(name);
                // `EESMObject::Copy` (005b5bdc) takes every field the file keeps, the parent
                // included, but the unit list only for a frozen object.
                let source = &self.objects[at];
                let unit_ids =
                    if source.frozen != 0 { source.unit_ids.clone() } else { file::UnitIds::EMPTY };
                self.objects.push(file::Object { id, name, unit_ids, ..source.clone() });
                self.add_exists(exists);
            }
            Pool::Area => self.areas.push(file::Area { id, name, ..self.areas[at] }),
        }
        assert_eq!(self.count(pool), before + 1, "one record more");
        assert_eq!(self.ifs.len(), self.triggers.len(), "references for every trigger");
        true
    }

    /// Where the newest record of `pool` stands: the last, or for conditions the last before
    /// the Exists conditions (`insert_condition`).
    pub(super) fn made_at(&self, pool: Pool) -> u32 {
        let end = if pool == Pool::Condition { self.exists_first() } else { self.count(pool) };
        let at = end.saturating_sub(1);
        assert!(at <= self.count(pool), "within the pool");
        assert!(end <= self.count(pool));
        at
    }

    /// Where the Exists conditions begin: the first of kind 1, or the end. User conditions
    /// are kept before them (`CreateCondition` 005a05c9, `MoveConditionDown` 005a0a3c).
    fn exists_first(&self) -> u32 {
        let found = self.conditions.iter().position(|c| c.kind == 1);
        let at = found.map_or(self.count(Pool::Condition), |at| u32::try_from(at).unwrap_or(0));
        assert!(at <= self.count(Pool::Condition), "within the pool");
        assert!(found.is_none() || self.conditions[at as usize].kind == 1, "an Exists");
        at
    }

    /// Inserts a new condition before the Exists conditions and moves the references to
    /// those after it on one (`CreateCondition` 005a05c9 and `CopyCondition` 005a1144 insert,
    /// then remap every condition reference by the old order's place in the new).
    fn insert_condition(&mut self, condition: file::Condition<'a>) {
        let at = self.exists_first();
        let index = at + Pool::Condition.built_in();
        let end = self.count(Pool::Condition) + Pool::Condition.built_in();
        let places: Vec<u32> = (0..end).map(|i| i + u32::from(i >= index)).collect();
        self.reorder(Pool::Condition, &places);
        self.conditions.insert(at as usize, condition);
        assert_eq!(self.exists_first(), at + 1, "before the Exists conditions");
        assert!(self.conditions[at as usize].kind != 1 || at == 0, "a user condition");
    }

    /// The Exists condition (kind 1) of the object just appended, at the end of the
    /// conditions, with the next condition id (`CreateObject` 005a081f, `CopyObject` 005a1505).
    fn add_exists(&mut self, name: &'a [u8]) {
        let object = self.count(Pool::Object) - 1 + Pool::Object.built_in();
        let id = self.next_id(Pool::Condition);
        let condition = file::Condition { kind: 1, object, ..new_condition(id, name) };
        self.conditions.push(condition);
        assert_eq!(self.conditions.last().map(|c| c.object), Some(object), "its object's");
        assert!(object >= Pool::Object.built_in(), "a file object");
    }

    /// Names object `at` and its Exists conditions (`EESMObject::SetName` 005b8f23: every
    /// condition of kind 1 naming the object becomes its name and " Exists", 008af31c).
    /// `EESMObject::SetParent` (005b8fb2): object `at` (a pool position) becomes a subset of
    /// object `parent` (an index); walking the parents up from it to none or the built-in
    /// object 0, one met again (this object included) would close a loop, and the parent is
    /// set to none instead. Whether the parent stands as asked.
    pub(super) fn set_parent(&mut self, at: usize, parent: u32) -> bool {
        let Some(object) = self.objects.get_mut(at) else { return false };
        object.parent = parent;
        let own = u32::try_from(at).expect("a bounded pool") + Pool::Object.built_in();
        let mut visited = vec![own];
        let mut current = parent;
        // Each step visits a new object or stops, so the walk is bounded by the pool.
        for _ in 0..=self.objects.len() {
            let Some(position) = current.checked_sub(Pool::Object.built_in()) else { break };
            let Some(next) = self.objects.get(position as usize) else { break };
            if visited.contains(&current) {
                self.objects[at].parent = 0;
                assert!(visited.len() <= self.objects.len() + 1, "each object once");
                return false;
            }
            visited.push(current);
            current = next.parent;
        }
        assert_eq!(self.objects[at].parent, parent, "set as asked");
        assert!(visited.len() <= self.objects.len() + 1, "each object once");
        true
    }

    pub(super) fn name_object(&mut self, at: usize, name: &'a [u8], exists: &'a [u8]) -> bool {
        let Some(object) = self.objects.get_mut(at) else { return false };
        object.name = name;
        let index = u32::try_from(at).expect("a bounded pool") + Pool::Object.built_in();
        for condition in self.conditions.iter_mut().filter(|c| c.kind == 1) {
            if condition.object == index {
                condition.name = exists;
            }
        }
        assert_eq!(self.objects[at].name, name, "named");
        assert!(at < self.objects.len(), "an object");
        true
    }

    /// Deletes record `at` of `pool` and renumbers every reference to the pool ([`renumbered`]).
    /// An object takes the first Exists condition naming it along (`DeleteObject` 005a0e1f calls
    /// `DeleteCondition` on it before the objects are renumbered), and an effect its pending
    /// entries (`DeleteEffect` 005a0da1, `RemovePendingEffect_005a0f46`).
    pub(super) fn remove(&mut self, pool: Pool, at: u32) -> bool {
        let count = self.count(pool);
        if at >= count {
            return false;
        }
        let gone = at + pool.built_in();
        if pool == Pool::Object {
            let exists = self.conditions.iter().position(|c| c.kind == 1 && c.object == gone);
            if let Some(exists) = exists.and_then(|e| u32::try_from(e).ok()) {
                self.renumber(Pool::Condition, exists + Pool::Condition.built_in(), None);
                self.conditions.remove(exists as usize);
            }
        }
        self.renumber(pool, gone, None);
        let at = at as usize;
        match pool {
            Pool::Trigger => {
                self.triggers.remove(at);
                self.ifs.remove(at);
                self.thens.remove(at);
                self.touched.remove(at);
            }
            Pool::Condition => drop(self.conditions.remove(at)),
            Pool::Effect => {
                self.effects.remove(at);
                self.groups.remove(at);
            }
            Pool::Object => drop(self.objects.remove(at)),
            Pool::Area => drop(self.areas.remove(at)),
        }
        assert_eq!(self.count(pool) + 1, count, "one record fewer");
        assert_eq!(self.ifs.len(), self.triggers.len(), "references for every trigger");
        true
    }

    /// Swaps record `at` of `pool` with the one `step` places on, remapping their references;
    /// whether both exist.
    pub(super) fn shift(&mut self, pool: Pool, at: u32, step: i32) -> bool {
        let Some(other) = at.checked_add_signed(step).filter(|o| *o < self.count(pool)) else {
            return false;
        };
        if at >= self.count(pool) || other == at {
            return false;
        }
        // A condition moves down only from before the Exists conditions (`MoveConditionDown`).
        if pool == Pool::Condition && step > 0 && at >= self.exists_first() {
            return false;
        }
        let count = self.count(pool);
        // An object takes its Exists condition along, swapped with its neighbour on the same
        // side (`MoveObjectDown_005a0b2e`, `MoveObjectUp` 005a3cc1), found before the move.
        if pool == Pool::Object {
            let index = at + pool.built_in();
            let exists = self.conditions.iter().position(|c| c.kind == 1 && c.object == index);
            if let Some(exists) = exists {
                self.swap(Pool::Condition, u32::try_from(exists).unwrap_or(u32::MAX), step);
            }
        }
        self.swap(pool, at, step);
        assert_eq!(self.count(pool), count, "a move adds and takes no record");
        true
    }

    /// Swaps record `at` of `pool` with the one `step` on, when both exist, remapping their
    /// references.
    fn swap(&mut self, pool: Pool, at: u32, step: i32) {
        let Some(other) = at.checked_add_signed(step).filter(|o| *o < self.count(pool)) else {
            return;
        };
        self.renumber(pool, at + pool.built_in(), Some(other + pool.built_in()));
        let (x, y) = (at as usize, other as usize);
        match pool {
            Pool::Trigger => {
                self.triggers.swap(x, y);
                self.ifs.swap(x, y);
                self.thens.swap(x, y);
                self.touched.swap(x, y);
            }
            Pool::Condition => self.conditions.swap(x, y),
            Pool::Effect => {
                self.effects.swap(x, y);
                self.groups.swap(x, y);
            }
            Pool::Object => self.objects.swap(x, y),
            Pool::Area => self.areas.swap(x, y),
        }
        assert!(x != y, "two records");
        assert_eq!(self.ifs.len(), self.triggers.len(), "references for every trigger");
    }

    /// Changes reference `at` of trigger `trigger`'s statement `side`; whether it changed.
    pub(super) fn change_reference(
        &mut self,
        (trigger, side, at): (u32, Statement, u32),
        change: Change,
    ) -> bool {
        let (t, at) = (trigger as usize, at as usize);
        let Some(_) = self.triggers.get(t) else { return false };
        let pool_end = |pool: Pool, lists: &Lists<'_>| lists.count(pool) + pool.built_in();
        let ends = (pool_end(Pool::Condition, self), pool_end(Pool::Effect, self));
        let done = match side {
            Statement::If => {
                let Some(r) = self.ifs[t].get_mut(at) else { return false };
                match change {
                    Change::Not => r.not = u8::from(r.not == 0),
                    Change::Set(line) if line < ends.0 && line != r.condition => r.condition = line,
                    Change::Set(_) => return false,
                    Change::SetLink(link) if link <= file::LINK_OR && link != r.link => {
                        r.link = link;
                        return self.finish_link((t, Statement::If), at);
                    }
                    Change::SetLink(_) => return false,
                    Change::Remove => remove_last_ended(&mut self.ifs[t], at, |r| &mut r.link),
                }
                true
            }
            Statement::Then => {
                let Some(r) = self.thens[t].get_mut(at) else { return false };
                match change {
                    Change::Not => return false,
                    Change::Set(line) if line < ends.1 && line != r.effect => r.effect = line,
                    Change::Set(_) => return false,
                    Change::SetLink(link) if link <= file::LINK_OR && link != r.link => {
                        r.link = link;
                        return self.finish_link((t, Statement::Then), at);
                    }
                    Change::SetLink(_) => return false,
                    Change::Remove => remove_last_ended(&mut self.thens[t], at, |r| &mut r.link),
                }
                true
            }
        };
        self.touched[t] |= done;
        assert!(self.ifs[t].iter().all(|r| r.link <= file::LINK_OR), "links the game reads");
        assert!(self.thens[t].iter().all(|r| r.link <= file::LINK_OR), "links the game reads");
        done
    }

    /// After the link of reference `at` was set: a link other than End on the last entry makes
    /// the next entry (`FUN_005b9bbe` and `FUN_005b9cbc`, which `ChangeOperator` 00586437 calls,
    /// append a zeroed reference after the last), which ends the statement; the trigger is
    /// marked changed. Always true.
    fn finish_link(&mut self, (t, side): (usize, Statement), at: usize) -> bool {
        let (count, link) = match side {
            Statement::If => (self.ifs[t].len(), self.ifs[t][at].link),
            Statement::Then => (self.thens[t].len(), self.thens[t][at].link),
        };
        if at + 1 == count && link != file::LINK_END {
            // The new reference is zeroed (`FUN_005b9bbe` and `FUN_005b9cbc` make it with the
            // condition or effect 0, no delay, no "not" and the link that ends it).
            match side {
                Statement::If if count < file::REFERENCE_COUNT_MAX as usize => {
                    let end = ConditionReference { not: 0, link: file::LINK_END, condition: 0 };
                    self.ifs[t].push(end);
                }
                Statement::Then if count < file::REFERENCE_COUNT_MAX as usize => {
                    let end = EffectReference { delay_seconds: 0, link: file::LINK_END, effect: 0 };
                    self.thens[t].push(end);
                }
                // A full statement keeps the link it had: nothing follows to be linked to.
                Statement::If => self.ifs[t][at].link = file::LINK_END,
                Statement::Then => self.thens[t][at].link = file::LINK_END,
            }
        }
        self.touched[t] = true;
        assert!(self.ifs[t].iter().all(|r| r.link <= file::LINK_OR), "links the game reads");
        assert!(self.thens[t].iter().all(|r| r.link <= file::LINK_OR), "links the game reads");
        true
    }

    /// Sets the delay of effect reference `row` of trigger `trigger` to the seconds `typed` holds,
    /// four digits at most (the edit box's limit, ids 0x9d2 and 0x9d3); whether it changed.
    pub(super) fn set_delay(&mut self, (trigger, row): (u32, u32), typed: &str) -> bool {
        let Ok(parsed) = typed.trim().parse::<u32>() else { return false };
        let seconds = parsed.min(9999);
        let Some(reference) =
            self.thens.get_mut(trigger as usize).and_then(|t| t.get_mut(row as usize))
        else {
            return false;
        };
        if reference.delay_seconds == seconds {
            return false;
        }
        reference.delay_seconds = seconds;
        self.touched[trigger as usize] = true;
        assert!(reference.delay_seconds <= 9999, "four digits");
        true
    }

    /// Appends a reference to trigger `trigger`'s statement `side`, to the first record of its
    /// pool (or the built-in when there is none), the link before it turned from End to And.
    #[cfg(test)]
    pub(super) fn add_reference(&mut self, trigger: u32, side: Statement) -> bool {
        let t = trigger as usize;
        if t >= self.triggers.len() {
            return false;
        }
        let first =
            |pool: Pool, lists: &Lists<'_>| u32::from(lists.count(pool) > 0) * pool.built_in();
        let (condition, effect) = (first(Pool::Condition, self), first(Pool::Effect, self));
        match side {
            Statement::If if self.ifs[t].len() < file::REFERENCE_COUNT_MAX as usize => {
                if let Some(last) = self.ifs[t].last_mut().filter(|r| r.link == file::LINK_END) {
                    last.link = file::LINK_AND;
                }
                self.ifs[t].push(ConditionReference { not: 0, link: file::LINK_END, condition });
            }
            Statement::Then if self.thens[t].len() < file::REFERENCE_COUNT_MAX as usize => {
                if let Some(last) = self.thens[t].last_mut().filter(|r| r.link == file::LINK_END) {
                    last.link = file::LINK_AND;
                }
                let reference = EffectReference { delay_seconds: 0, link: file::LINK_END, effect };
                self.thens[t].push(reference);
            }
            _ => return false,
        }
        self.touched[t] = true;
        assert!(!self.ifs[t].is_empty() || side == Statement::Then, "a condition added");
        assert!(!self.thens[t].is_empty() || side == Statement::If, "an effect added");
        true
    }
}

/// Removes reference `at`; when it was the last, the new last ends the statement
/// (`EESMTrigger::DeleteCondition` 005b92c2 and `DeleteEffect` 005b9339 set its link to 0).
fn remove_last_ended<T>(references: &mut Vec<T>, at: usize, link: impl Fn(&mut T) -> &mut u32) {
    let count = references.len();
    references.remove(at);
    if at == references.len() {
        if let Some(last) = references.last_mut() {
            *link(last) = file::LINK_END;
        }
    }
    assert_eq!(references.len() + 1, count, "one fewer");
    assert!(at < count, "an existing reference");
}

/// A new trigger's record (`005b90b2`): on; [`Lists::add`] gives it its two references.
fn new_trigger(id: u32, name: &[u8]) -> file::Trigger<'_> {
    let trigger = file::Trigger {
        index: 0,
        id,
        name,
        description: &[],
        active: 1,
        looping: 0,
        fired: 0,
        cinematic: 0,
        hold_seconds: 0,
        hold_start_ms: 0,
        conditions: ConditionReferences::encode(&[], &mut []),
        effects: EffectReferences::encode(&[], &mut []),
    };
    assert_eq!(trigger.conditions.remaining(), 0, "no conditions");
    assert_eq!(trigger.active, 1, "starts on");
    trigger
}

/// A new condition (`005aa5eb`): player 1's stockpile 2 equal to player 2's, difficulty 1.
fn new_condition(id: u32, name: &[u8]) -> file::Condition<'_> {
    let condition = file::Condition {
        index: 0,
        id,
        name,
        description: &[],
        chat_text: &[],
        kind: 2,
        object: 0,
        players: 7,
        attribute: 2,
        comparison: 2,
        value: 0,
        other_players: 8,
        other_attribute: 2,
        epoch_or_tech: 0,
        trigger: 0,
        test_active: 0,
        test_fired: 0,
        compare_players: 0,
        window_start_seconds: 0,
        window_end_seconds: 0,
        hour_bound: 0,
        test_difficulty: 0,
        test_window: 0,
        test_hour: 0,
        difficulty: 1,
        stance: 0,
        stance_stored: 0,
    };
    assert_eq!(condition.kind, 2, "a player attribute test");
    assert_eq!(condition.stance, condition.stance_stored, "nothing clamped");
    condition
}

/// A new effect, as its constructor leaves it (`EESMEffect::Reset` 005ab388): an object effect
/// (category 1), 20 seconds for a message, player 1 (spec 7) where a player is named first and
/// spec 8 where another is, a game value of 15, one civilization point, the two words every
/// campaign effect holds as -1 and six of the bytes set.
pub(crate) fn new_effect(id: u32, name: &[u8]) -> file::Effect<'_> {
    let mut words = [0u32; 37];
    (words[2], words[3], words[4], words[5]) = (7, 7, 7, 8);
    (words[10], words[16], words[31]) = (1, 15, 1);
    (words[21], words[23]) = (u32::MAX, u32::MAX);
    let effect = file::Effect {
        index: 0,
        id,
        name,
        description: &[],
        duration_seconds: 20,
        texts: file::EffectTexts {
            message: &[],
            text_64: &[],
            text_78: &[],
            object_name: &[],
            sound: &[],
            replacement: &[],
        },
        words: effect_words(words),
        flags: file::EffectFlags {
            flag_18d: 0,
            clear_text: 1,
            flare_at_object: 1,
            snap_facing: 0,
            tech_mode: 1,
            game_at_area: 1,
            flag_193: 0,
            weather: 0,
            flag_189: 0,
            flag_18c: 1,
            flag_18a: 0,
            flag_18b: 0,
        },
        ai_kind: 0,
        ai_fraction: 0.0,
        ai_area: 0,
        field_e8: 0,
        field_114: 0,
        field_118: 0,
        field_d0: 8,
        field_ec: 0,
        ai_object: 0,
        unit_ids: file::UnitIds::EMPTY,
    };
    assert_eq!(effect.words.category, 1, "an object effect");
    assert_eq!(effect.words.field_154, u32::MAX, "as every campaign effect");
    assert_eq!(effect.unit_ids.remaining(), 0, "no units");
    effect
}

/// The step-3 words of an effect from their file order, as the reader names them.
fn effect_words(w: [u32; 37]) -> file::EffectWords {
    let words = file::EffectWords {
        resource: w[0],
        stance: w[1],
        media_players: w[2],
        owner_players: w[3],
        players: w[4],
        other_players: w[5],
        media_kind: w[6],
        field_f4: w[7],
        player_kind: w[8],
        player_kind_stored: w[8],
        trigger_kind: w[9],
        category: w[10],
        object_kind: w[11],
        tech_id: w[12],
        calamity_or_graphic: w[13],
        game_area: w[14],
        game_object: w[15],
        game_value: w[16],
        game_value_2: w[17],
        game_kind: w[18],
        text_slot: w[19],
        attribute: w[20],
        field_11c: w[21],
        field_150: w[22],
        field_154: w[23],
        attribute_operation: w[24],
        attribute_value: w[25],
        object: w[26],
        behaviour_kind: w[27],
        field_160: w[28],
        to_area: w[29],
        toward_object: w[30],
        civilization_points: w[31],
        resource_operation: w[32],
        resource_amount: w[33],
        area: w[34],
        place_object: w[35],
        trigger: w[36],
    };
    assert_eq!(words.category, w[10], "in file order");
    assert!(w[8] <= 11, "a player kind kept as it is");
    words
}

/// A new object (`005b57c5`): owned by player 1 (spec 7), one unit, dynamic and frozen.
fn new_object(id: u32, name: &[u8]) -> file::Object<'_> {
    let object = file::Object {
        index: 0,
        id,
        name,
        unit_ids: file::UnitIds::EMPTY,
        frozen: 1,
        owner_players: 7,
        type_filter: 0,
        unit_type: 0,
        parent: 0,
        count_min: 1,
        count_max: 1,
        dynamic: 1,
        area_test: 0,
        proximity_test: 0,
        attribute_test: 0,
        relation_test: 0,
        goal_test: 0,
        visibility_test: 0,
        area: 0,
        proximity_mode: 0,
        proximity_object: 0,
        attribute: 0,
        attribute_low: 0,
        attribute_high: 0,
        field_58: 0,
        goal_type: 0,
        test_players: 7,
        attribute_flag: 0,
    };
    assert!(object.count_min <= object.count_max, "a range");
    assert_eq!(object.owner_players, 7, "player 1");
    object
}

/// A new area (`EESMArea::EESMArea` 005a9d7b): a rectangle kind with neither a rectangle nor an
/// anchor, every number and both flags zero until the map gives it one.
fn new_area(id: u32, name: &[u8]) -> file::Area<'_> {
    let area = file::Area {
        index: 0,
        id,
        name,
        description: &[],
        anchor_x: 0.0,
        anchor_y: 0.0,
        x_min: 0.0,
        y_min: 0.0,
        x_max: 0.0,
        y_max: 0.0,
        flag_68: 0,
        anchor_set: 0,
        kind: 0,
        field_60: 0,
    };
    assert!(area.flag_68 == 0 && area.anchor_set == 0, "no place yet");
    assert_eq!(area.kind, 0, "a rectangle");
    area
}

#[cfg(test)]
mod tests {
    use super::{Change, Lists, Pool, Statement, copy_name, empty_chunk, file, new_name};

    /// Deleting a trigger renumbers trigger references as `RemapTriggerIndex(gone, -1)` does
    /// (005ab08a, 005aed8b): the deleted one's become 0, later ones move down, a stored -1
    /// becomes the deleted index, and conditions and effects of any kind are renumbered.
    #[test]
    fn deleting_a_trigger_renumbers_as_the_original() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        for name in [&b"a"[..], b"b", b"c"] {
            assert!(lists.add(Pool::Trigger, name));
        }
        for _ in 0..4 {
            assert!(lists.add(Pool::Condition, b"c"));
        }
        assert!(lists.add(Pool::Effect, b"e"));
        for (condition, (kind, trigger)) in
            [(4, 1), (4, 2), (1, 2), (4, u32::MAX)].iter().enumerate()
        {
            lists.conditions[condition].kind = *kind;
            lists.conditions[condition].trigger = *trigger;
        }
        lists.effects[0].words.trigger = 2;
        assert!(lists.remove(Pool::Trigger, 1));
        let triggers: Vec<u32> = lists.conditions.iter().map(|c| c.trigger).collect();
        assert_eq!(triggers, [0, 1, 1, 1], "deleted to 0, later down, -1 to the deleted");
        assert_eq!(lists.effects[0].words.trigger, 1, "an effect of any category");
    }

    /// `EESMObject::Copy` (005b5bdc) copies an object's unit list only when it is frozen,
    /// and its parent with the rest.
    #[test]
    fn a_copy_takes_the_units_of_a_frozen_object_only() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Object, b"o\0o Exists"));
        lists.objects[0].unit_ids = file::UnitIds::encode_borrowed(&[7, 0, 0, 0]);
        lists.objects[0].parent = 1;
        // A new object starts frozen (`005b57c5`); this one is thawed.
        lists.objects[0].frozen = 0;
        assert!(lists.duplicate(Pool::Object, 0, b"c\0c Exists"));
        assert_eq!(lists.objects[1].unit_ids.remaining(), 0, "not frozen: no units");
        assert_eq!(lists.objects[1].parent, 1, "the parent copied");
        lists.objects[0].frozen = 1;
        assert!(lists.duplicate(Pool::Object, 0, b"d\0d Exists"));
        assert_eq!(lists.objects[2].unit_ids.remaining(), 1, "frozen: its units");
    }

    /// `EESMObject::SetParent` (005b8fb2) takes a parent unless walking up from it meets the
    /// object again: objects 1 → 2 → 3 chain, then 3 under 1 would close the loop and is set to
    /// none; an object under itself is refused too.
    #[test]
    fn a_parent_closing_a_loop_is_set_to_none() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        for _ in 0..3 {
            assert!(lists.add(Pool::Object, b"o\0o Exists"));
        }
        assert!(lists.set_parent(0, 2), "object 1 under object 2");
        assert!(lists.set_parent(1, 3), "object 2 under object 3");
        assert!(!lists.set_parent(2, 1), "object 3 under object 1 loops");
        assert_eq!(lists.objects[2].parent, 0, "set to none");
        assert!(!lists.set_parent(0, 1), "nor under itself");
        assert_eq!(lists.objects[0].parent, 0);
        assert!(lists.set_parent(2, 0), "none is always taken");
    }

    /// The manager's bookkeeping of new records and copies, as the original's editor keeps it:
    /// a new trigger holds one reference of each kind (`005b90b2`); a new object is `<NONE>`
    /// with an Exists condition (kind 1) at the end named `<id:<NONE> Exists>` (`CreateObject`
    /// 005a081f); a new condition goes before the Exists conditions, moving the references to
    /// them on one (`CreateCondition` 005a05c9); copies are `<name_Copy>` (`<%s_%s>`, string
    /// 0x32ca), an area's copy raising its counter by two (`CopyArea` 005a0ff9).
    #[test]
    fn new_records_and_copies_keep_the_manager_s_order() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        assert!(lists.add(Pool::Trigger, b"<Trigger 0>"));
        assert_eq!(lists.ifs[0].len(), 1, "one condition reference");
        assert_eq!((lists.ifs[0][0].condition, lists.ifs[0][0].link), (0, file::LINK_END));
        assert_eq!((lists.thens[0][0].effect, lists.thens[0][0].link), (0, file::LINK_END));
        let name = new_name(&lists, Pool::Object);
        assert_eq!(name, b"<NONE>\0<1:<NONE> Exists>", "the object and its condition");
        let name: &'static [u8] = Box::leak(name.into_boxed_slice());
        assert!(lists.add(Pool::Object, name));
        assert_eq!(lists.objects[0].name, b"<NONE>");
        let exists = &lists.conditions[0];
        assert_eq!((exists.kind, exists.object, exists.id), (1, 1, 1), "kind 1 on object 1");
        assert_eq!(exists.name, b"<1:<NONE> Exists>");
        // The trigger tests the Exists condition (index 1); a new condition goes before it.
        lists.ifs[0][0].condition = 1;
        assert!(lists.add(Pool::Condition, b"<Condition 1>"));
        assert_eq!(lists.conditions[0].name, b"<Condition 1>", "before the Exists");
        assert_eq!(lists.ifs[0][0].condition, 2, "the reference follows the Exists condition");
        assert_eq!(copy_name(&lists, Pool::Trigger, 0), b"<Trigger 0_Copy>");
        assert_eq!(copy_name(&lists, Pool::Object, 0), b"<NONE_Copy>\0<NONE_Copy> Exists");
        assert!(lists.add(Pool::Area, b"<Area 0>"));
        let ids = lists.summary.ids_last[Pool::Area.slot()];
        assert!(lists.duplicate(Pool::Area, 0, b"<Area 0_Copy>"));
        assert_eq!(lists.areas[1].id, ids + 1, "the first of the two");
        assert_eq!(lists.summary.ids_last[Pool::Area.slot()], ids + 2, "the counter by two");
        assert!(lists.write().is_ok(), "the chunk writes");
    }

    /// An object moved takes its Exists condition along (`MoveObjectDown_005a0b2e`), renaming
    /// an object renames its Exists condition (`EESMObject::SetName`), a condition moves down
    /// only from before the Exists conditions, and deleting a statement's last reference ends
    /// the one before it (`EESMTrigger::DeleteCondition` 005b92c2).
    #[test]
    fn objects_move_and_rename_with_their_exists_conditions() {
        let body = empty_chunk();
        let mut lists = Lists::read(&body).unwrap();
        for name in [&b"a\0a Exists"[..], b"b\0b Exists"] {
            assert!(lists.add(Pool::Object, name));
        }
        assert!(lists.shift(Pool::Object, 0, 1));
        let names: Vec<&[u8]> = lists.conditions.iter().map(|c| c.name).collect();
        assert_eq!(names, [&b"b Exists"[..], b"a Exists"], "the conditions swapped too");
        let objects: Vec<u32> = lists.conditions.iter().map(|c| c.object).collect();
        assert_eq!(objects, [1, 2], "each still on its object");
        assert_eq!(lists.objects[0].name, b"b");
        assert!(lists.name_object(0, b"c", b"c Exists"));
        assert_eq!(lists.conditions[0].name, b"c Exists", "renamed with its object");
        assert!(!lists.shift(Pool::Condition, 0, 1), "an Exists condition stays");
        assert!(lists.add(Pool::Trigger, b"t"));
        assert!(lists.add_reference(0, Statement::If));
        assert_eq!(lists.ifs[0][0].link, file::LINK_AND, "linked to the new one");
        assert!(lists.change_reference((0, Statement::If, 1), Change::Remove));
        assert_eq!(lists.ifs[0][0].link, file::LINK_END, "the new last ends the statement");
    }
}
