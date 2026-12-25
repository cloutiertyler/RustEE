//! Loading a scenario's triggers from its chunk 6 into the caller's storage, with the built-in
//! entries the game seeds first (`FUN_0059f9a8`): condition 0 always true, effect 0 doing
//! nothing, object 0 empty, area 0 "none" and area 1.

use super::{
    Area, Condition, ConditionReference, Effect, EffectReference, Link, Object, Outcome, Pending,
    Report, Setup, Span, Storage, Trigger, Triggers,
};
use crate::world::PLAYER_COUNT_MAX;
use scenario::triggers::{self as file, Record};

/// What a scenario's triggers need from storage. Members and pending effects grow while the
/// game runs; give them room beyond these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capacity {
    pub triggers: u32,
    pub condition_references: u32,
    pub effect_references: u32,
    /// Built-in entries included.
    pub conditions: u32,
    pub effects: u32,
    pub objects: u32,
    pub areas: u32,
    /// Frozen members in the file, and the room for the listings AI effects aim by.
    pub members: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    Read(scenario::Error),
    /// Storage smaller than [`capacity`] asked for.
    TooSmall,
    /// Assembled parts whose spans reach past their arrays.
    Malformed,
}

/// The AI effects that aim by an object's stored list (`+0x124`'s `+0x1c`): Modify AI Military
/// Target (005ac03f) and Create AI Military Group (005ab8be).
const AI_CATEGORY: u32 = 6;
const AIMING_KINDS: [u32; 2] = [0, 1];
/// The units a dynamic object can list, all of which are kept of its last listing for them: they
/// aim at the first still living, which may be any.
const LISTING_ROOM: u32 = crate::units::UNIT_COUNT_MAX;

/// The room for the last listing of a dynamic object that lists `count_max` units at most
/// (`+0x38`) and whose record stored `stored`.
fn listing_room(count_max: u32, stored: u32) -> u32 {
    let room = count_max.max(stored).clamp(1, LISTING_ROOM);
    assert!(room >= 1, "an aimed object's room says it is one");
    assert!(room <= LISTING_ROOM, "no more than there may be units");
    room
}

/// How much of the assembled arrays is in use: triggers and frozen members. Every condition,
/// effect, object and area in the arrays is in use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub triggers: u32,
    pub members: u32,
}

/// Reads the chunk once to count what loading it needs.
pub fn capacity(chunk: &[u8], major: u32, minor: u32) -> Result<Capacity, scenario::Error> {
    let mut capacity =
        Capacity { conditions: 1, effects: 1, objects: 1, areas: 2, ..Capacity::default() };
    // The listings kept: one an aiming effect at most, each of its own dynamic object.
    let (mut aiming, mut dynamic) = (0u64, 0u64);
    let mut count = |record: Record<'_>| match record {
        Record::Trigger(trigger) => {
            capacity.triggers += 1;
            capacity.condition_references += trigger.conditions.remaining();
            capacity.effect_references += trigger.effects.remaining();
        }
        Record::Condition(_) => capacity.conditions += 1,
        Record::Effect(effect) => {
            capacity.effects += 1;
            if effect.words.category == AI_CATEGORY && AIMING_KINDS.contains(&effect.ai_kind) {
                aiming += u64::from(LISTING_ROOM);
            }
        }
        Record::Object(object) => {
            capacity.objects += 1;
            let stored = object.unit_ids.remaining();
            capacity.members += stored;
            if object.dynamic != 0 {
                dynamic += u64::from(listing_room(object.count_max, stored));
            }
        }
        Record::Area(_) => capacity.areas += 1,
        Record::Pending(_) | Record::Extra(_) => {}
    };
    file::read(chunk, major, minor, &mut count)?;
    let listings = u32::try_from(aiming.min(dynamic)).map_err(|_| scenario::Error::TooLarge)?;
    capacity.members = capacity.members.checked_add(listings).ok_or(scenario::Error::TooLarge)?;
    assert!(capacity.conditions >= 1 && capacity.effects >= 1);
    assert!(capacity.areas >= 2);
    Ok(capacity)
}

/// How far each array has been filled while loading.
#[derive(Clone, Copy, Debug, Default)]
struct Filled {
    triggers: u32,
    condition_references: u32,
    effect_references: u32,
    conditions: u32,
    effects: u32,
    objects: u32,
    areas: u32,
    members: u32,
    pending: u32,
    full: bool,
}

impl<'a> Triggers<'a> {
    /// Loads a scenario's triggers into `storage`, which must be at least [`capacity`].
    pub fn load(
        chunk: &[u8],
        major: u32,
        minor: u32,
        setup: Setup,
        storage: Storage<'a>,
    ) -> Result<Triggers<'a>, LoadError> {
        let needed = capacity(chunk, major, minor).map_err(LoadError::Read)?;
        if !fits(&storage, &needed) {
            return Err(LoadError::TooSmall);
        }
        let mut triggers = Triggers {
            storage,
            triggers: 0,
            members_used: 0,
            town_tiles_used: 0,
            names: 0,
            extras: 0,
            reapplying: false,
            pending: 0,
            clock_ms: 0.0,
            pass_ms: super::PASS_MILLISECONDS,
            cinematic: false,
            scene: super::Scene::default(),
            setup,
            outcomes: [Outcome::Playing; PLAYER_COUNT_MAX],
            report: Report::default(),
            dialogs: super::dialogs::Dialogs::default(),
        };
        triggers.seed_built_ins();
        let mut filled =
            Filled { conditions: 1, effects: 1, objects: 1, areas: 2, ..Filled::default() };
        let storage = &mut triggers.storage;
        let summary =
            file::read(chunk, major, minor, &mut |record| store(storage, &mut filled, record))
                .map_err(LoadError::Read)?;
        // The pending queue is the one array capacity does not count.
        if filled.full {
            return Err(LoadError::TooSmall);
        }
        triggers.triggers = filled.triggers;
        triggers.members_used = filled.members;
        triggers.reserve_listings();
        triggers.pending = filled.pending;
        triggers.clock_ms = summary.clock_ms.max(0.0);
        // Whatever the file holds, a game starts with a pass due (`ApplyPendingEffects`
        // 005a2659 writes `DAT_008306dc`), so its first tick runs one.
        triggers.pass_ms = super::PASS_MILLISECONDS;
        triggers.report = triggers.count_unsupported(&filled);
        triggers.report.triggers_dormant = triggers.mark_simulated();
        assert_eq!(filled.conditions, needed.conditions);
        assert!(triggers.members_used <= needed.members, "within what capacity asked for");
        Ok(triggers)
    }

    /// Sets room aside for the last listing of each dynamic object an AI effect aims by, with
    /// the list its record stored (`EESMObject +0x1c`) in it. An object that is not dynamic
    /// freezes as it lists, so its members stand.
    pub(super) fn reserve_listings(&mut self) {
        let before = self.members_used;
        for at in 0..self.storage.effects.len() {
            let effect = self.storage.effects[at];
            if effect.category != AI_CATEGORY || !AIMING_KINDS.contains(&effect.kind) {
                continue;
            }
            let room = self.storage.members.len();
            let Some(object) = self.storage.objects.get_mut(crate::map::index(effect.ai_object))
            else {
                continue;
            };
            let kept = listing_room(object.count_max, object.members.count);
            let end = self.members_used + kept;
            let done = object.frozen || object.listing_room > 0;
            if !object.dynamic || done || crate::map::index(end) > room {
                continue;
            }
            let stored = Span { count: object.members.count.min(kept), ..object.members };
            object.members = Span { first: self.members_used, count: stored.count };
            object.listing_room = kept;
            self.storage.members.copy_within(stored.range(), crate::map::index(self.members_used));
            self.members_used = end;
        }
        assert!(self.members_used >= before, "only set aside");
        assert!(crate::map::index(self.members_used) <= self.storage.members.len(), "room");
    }

    /// Triggers from parts already in storage, built by a test or a generator rather than read
    /// from a file. Index 0 of each pool (and areas 0 and 1) must hold the built-in entries'
    /// places. Spans are checked; indices between records are not, because a missing record is
    /// handled where it is used, as in the original.
    pub fn assemble(
        setup: Setup,
        storage: Storage<'a>,
        used: Used,
    ) -> Result<Triggers<'a>, LoadError> {
        let length = |slice_length: usize| u32::try_from(slice_length).unwrap_or(u32::MAX);
        if storage.conditions.is_empty()
            || storage.effects.is_empty()
            || storage.objects.is_empty()
            || storage.areas.len() < 2
            || used.triggers > length(storage.triggers.len())
            || used.members > length(storage.members.len())
        {
            return Err(LoadError::TooSmall);
        }
        let within = |span: Span, limit: u32| {
            span.first.checked_add(span.count).is_some_and(|end| end <= limit)
        };
        let triggers_valid = storage.triggers[..crate::map::index(used.triggers)].iter().all(|t| {
            within(t.conditions, length(storage.condition_references.len()))
                && within(t.effects, length(storage.effect_references.len()))
        });
        let objects_valid =
            storage.objects.iter().all(|o| !o.frozen || within(o.members, used.members));
        if !triggers_valid || !objects_valid {
            return Err(LoadError::Malformed);
        }
        let filled = Filled {
            triggers: used.triggers,
            conditions: length(storage.conditions.len()),
            effects: length(storage.effects.len()),
            objects: length(storage.objects.len()),
            areas: length(storage.areas.len()),
            members: used.members,
            ..Filled::default()
        };
        let mut triggers = Triggers {
            storage,
            triggers: used.triggers,
            members_used: used.members,
            town_tiles_used: 0,
            names: 0,
            extras: 0,
            reapplying: false,
            pending: 0,
            clock_ms: 0.0,
            pass_ms: super::PASS_MILLISECONDS,
            cinematic: false,
            scene: super::Scene::default(),
            setup,
            outcomes: [Outcome::Playing; PLAYER_COUNT_MAX],
            report: Report::default(),
            dialogs: super::dialogs::Dialogs::default(),
        };
        triggers.report = triggers.count_unsupported(&filled);
        triggers.report.triggers_dormant = triggers.mark_simulated();
        assert!(triggers.triggers == used.triggers);
        assert!(triggers.report.triggers_dormant <= used.triggers);
        Ok(triggers)
    }

    fn seed_built_ins(&mut self) {
        let storage = &mut self.storage;
        storage.conditions[0] = Condition::default();
        storage.effects[0] = Effect::default();
        // An empty frozen object: it lists nobody.
        storage.objects[0] = Object { frozen: true, ..Object::default() };
        let none = -10_000;
        storage.areas[0] = Area {
            anchor_x: none,
            anchor_y: none,
            x_min: none,
            y_min: none,
            x_max: none,
            y_max: none,
            kind: 0,
            ..Area::default()
        };
        storage.areas[1] = Area {
            anchor_x: -1,
            anchor_y: -1,
            x_min: -1,
            y_min: -1,
            x_max: -1,
            y_max: -1,
            kind: 0,
            ..Area::default()
        };
        assert_eq!(storage.conditions[0].kind, 0, "condition 0 is always true");
        assert_eq!(storage.effects[0].category, 0, "effect 0 does nothing");
    }

    fn count_unsupported(&self, filled: &Filled) -> Report {
        let storage = &self.storage;
        let count = |n: usize| u32::try_from(n).expect("bounded by the record limit");
        let report = Report {
            conditions_unsupported: count(
                storage.conditions[..crate::map::index(filled.conditions)]
                    .iter()
                    .filter(|c| !c.supported())
                    .count(),
            ),
            effects_unsupported: count(
                storage.effects[..crate::map::index(filled.effects)]
                    .iter()
                    .filter(|e| !e.supported())
                    .count(),
            ),
            objects_unsupported: count(
                storage.objects[..crate::map::index(filled.objects)]
                    .iter()
                    .filter(|o| !o.frozen && !(o.supported() && self.tests_simulated(o)))
                    .count(),
            ),
            ..Report::default()
        };
        assert!(report.conditions_unsupported < filled.conditions);
        assert!(report.effects_unsupported < filled.effects);
        report
    }
}

fn fits(storage: &Storage<'_>, needed: &Capacity) -> bool {
    let room = |slots: usize, wanted: u32| slots >= crate::map::index(wanted);
    let fits = room(storage.triggers.len(), needed.triggers)
        && room(storage.condition_references.len(), needed.condition_references)
        && room(storage.effect_references.len(), needed.effect_references)
        && room(storage.conditions.len(), needed.conditions)
        && room(storage.effects.len(), needed.effects)
        && room(storage.objects.len(), needed.objects)
        && room(storage.areas.len(), needed.areas)
        && room(storage.members.len(), needed.members)
        && storage.names.len() >= super::CLASS_NAMES_MAX
        && storage.extras.len() >= super::extra::EXTRAS_MAX
        && storage.dialogs.len() >= super::DIALOG_COUNT_MAX;
    assert!(!fits || storage.areas.len() >= 2);
    assert!(needed.conditions >= 1 && needed.effects >= 1, "built-in entries are counted");
    fits
}

fn link(value: u32) -> Link {
    let link = match value {
        file::LINK_AND => Link::And,
        file::LINK_OR => Link::Or,
        _ => Link::End,
    };
    // Any other value ends the list, as the evaluator treats every link but AND and OR.
    assert!(link == Link::End || value == file::LINK_AND || value == file::LINK_OR);
    assert!(link != Link::End || (value != file::LINK_AND && value != file::LINK_OR));
    link
}

/// Copies one record into storage; capacity was checked, so only the pending queue can fill.
fn store(storage: &mut Storage<'_>, filled: &mut Filled, record: Record<'_>) {
    let before = (filled.triggers, filled.conditions, filled.effects, filled.objects);
    assert!(filled.conditions >= 1 && filled.areas >= 2, "built-in entries come first");
    match record {
        Record::Trigger(trigger) => store_trigger(storage, filled, &trigger),
        Record::Condition(condition) => {
            storage.conditions[crate::map::index(condition.index)] = condition_from(&condition);
            filled.conditions = filled.conditions.max(condition.index + 1);
        }
        Record::Effect(effect) => {
            storage.effects[crate::map::index(effect.index)] = effect_from(&effect);
            filled.effects = filled.effects.max(effect.index + 1);
        }
        Record::Object(object) => store_object(storage, filled, &object),
        Record::Area(area) => {
            storage.areas[crate::map::index(area.index)] = area_from(&area);
            filled.areas = filled.areas.max(area.index + 1);
        }
        // Run as a saved game starts, not kept in a pool (`Triggers::reapply`).
        Record::Extra(_) => {}
        Record::Pending(pending) => {
            let entry = Pending {
                effect: pending.effect,
                due_ms: pending.due_ms,
                cinematic: pending.cinematic != 0,
                done: false,
            };
            match storage.pending.get_mut(crate::map::index(filled.pending)) {
                Some(slot) => {
                    *slot = entry;
                    filled.pending += 1;
                }
                None => filled.full = true,
            }
        }
    }
    let after = (filled.triggers, filled.conditions, filled.effects, filled.objects);
    assert!(after.0 >= before.0 && after.1 >= before.1 && after.2 >= before.2);
    assert!(after.3 >= before.3, "filling only grows");
}

fn store_trigger(storage: &mut Storage<'_>, filled: &mut Filled, trigger: &file::Trigger<'_>) {
    let conditions =
        Span { first: filled.condition_references, count: trigger.conditions.remaining() };
    for reference in trigger.conditions.clone() {
        storage.condition_references[crate::map::index(filled.condition_references)] =
            ConditionReference {
                not: reference.not != 0,
                link: link(reference.link),
                condition: reference.condition,
            };
        filled.condition_references += 1;
    }
    let effects = Span { first: filled.effect_references, count: trigger.effects.remaining() };
    for reference in trigger.effects.clone() {
        storage.effect_references[crate::map::index(filled.effect_references)] = EffectReference {
            delay_seconds: reference.delay_seconds,
            link: link(reference.link),
            effect: reference.effect,
        };
        filled.effect_references += 1;
    }
    assert_eq!(trigger.index, filled.triggers, "triggers come in order");
    storage.triggers[crate::map::index(trigger.index)] = Trigger {
        active: trigger.active != 0,
        looping: trigger.looping != 0,
        fired: trigger.fired != 0,
        cinematic: trigger.cinematic != 0,
        hold_seconds: trigger.hold_seconds,
        hold_start_ms: trigger.hold_start_ms,
        conditions,
        effects,
        // Decided once every condition and object is read.
        simulated: false,
    };
    filled.triggers += 1;
    assert_eq!(conditions.first + conditions.count, filled.condition_references);
}

fn store_object(storage: &mut Storage<'_>, filled: &mut Filled, object: &file::Object<'_>) {
    let members = Span { first: filled.members, count: object.unit_ids.remaining() };
    for id in object.unit_ids.clone() {
        storage.members[crate::map::index(filled.members)] = id;
        filled.members += 1;
    }
    // The reader names +0x74 the relation test and +0x7c the visibility test; the code tests
    // visibility at +0x74 and the selection at +0x7c (`notes/triggers.md` 5).
    let signed = |word: u32| i32::from_ne_bytes(word.to_ne_bytes());
    storage.objects[crate::map::index(object.index)] = Object {
        owner_players: object.owner_players,
        type_filter: object.type_filter,
        unit_type: object.unit_type,
        parent: object.parent,
        count_min: object.count_min,
        count_max: object.count_max,
        dynamic: object.dynamic != 0,
        // A frozen flag with no members still freezes: the object then lists nobody.
        frozen: object.frozen != 0,
        members,
        listing_room: 0,
        area_test: object.area_test,
        area: object.area,
        attribute_test: object.attribute_test,
        attribute: object.attribute,
        attribute_low: signed(object.attribute_low),
        attribute_high: signed(object.attribute_high),
        attribute_percent: object.attribute_flag != 0,
        selection_test: object.visibility_test,
        test_players: object.test_players,
        proximity_test: object.proximity_test,
        proximity_mode: object.proximity_mode,
        proximity_object: object.proximity_object,
        action_test: object.goal_test,
        action: object.goal_type,
        visibility_test: object.relation_test,
    };
    filled.objects = filled.objects.max(object.index + 1);
    assert_eq!(members.first + members.count, filled.members);
    let stored = &storage.objects[crate::map::index(object.index)];
    assert_eq!(stored.visibility_test, object.relation_test, "+0x74 is the visibility test");
}

fn condition_from(condition: &file::Condition<'_>) -> Condition {
    let converted = Condition {
        kind: condition.kind,
        object: condition.object,
        players: condition.players,
        attribute: condition.attribute,
        comparison: condition.comparison,
        value: condition.value,
        compare_players: condition.compare_players != 0,
        other_players: condition.other_players,
        other_attribute: condition.other_attribute,
        epoch_or_tech: condition.epoch_or_tech,
        trigger: condition.trigger,
        test_active: condition.test_active != 0,
        test_fired: condition.test_fired != 0,
        stance: condition.stance,
        test_window: condition.test_window != 0,
        window_start_seconds: condition.window_start_seconds,
        window_end_seconds: condition.window_end_seconds,
        test_hour: condition.test_hour != 0,
        hour_bound: condition.hour_bound,
        test_difficulty: condition.test_difficulty != 0,
        difficulty: condition.difficulty,
        chat: crate::chat::Needle::new(condition.chat_text),
    };
    assert_eq!(converted.kind, condition.kind);
    assert_eq!(converted.object, condition.object);
    converted
}

pub(super) fn effect_from(effect: &file::Effect<'_>) -> Effect {
    let words = &effect.words;
    let kind = match words.category {
        1 => words.object_kind,
        2 => words.player_kind,
        3 => words.trigger_kind,
        4 => words.media_kind,
        5 => words.game_kind,
        6 => effect.ai_kind,
        _ => 0,
    };
    let converted = Effect {
        class_owner: words.field_11c,
        class: words.field_150,
        category: words.category,
        kind,
        object: words.object,
        to_area: words.to_area,
        trigger: words.trigger,
        players: words.players,
        other_players: words.other_players,
        owner_players: words.owner_players,
        media_players: words.media_players,
        stance: words.stance,
        resource: words.resource,
        resource_operation: words.resource_operation,
        resource_amount: words.resource_amount,
        tech_id: words.tech_id,
        tech_grant: effect.flags.tech_mode != 0,
        civilization_points: words.civilization_points,
        calamity: words.calamity_or_graphic,
        game_area: words.game_area,
        game_object: words.game_object,
        game_at_area: effect.flags.game_at_area != 0,
        place_object: words.place_object,
        place_area: words.area,
        // Set, the area (`EESMEffect::Execute` 005aea13 takes the object's unit when clear).
        flare_at_area: effect.flags.flare_at_object != 0,
        attribute: words.attribute,
        attribute_operation: words.attribute_operation,
        attribute_value: words.attribute_value,
        attribute_percent: effect.flags.snap_facing != 0,
        order: words.field_160,
        toward_object: words.toward_object,
        behaviour: words.behaviour_kind,
        ai_toggle: effect.field_ec,
        ai_on: effect.flags.weather != 0,
        weather: effect.flags.weather,
        ai_land: effect.field_114,
        ai_variable: effect.field_e8,
        ai_second: effect.field_118,
        ai_float_bits: effect.ai_fraction.to_bits(),
        ai_area: effect.ai_area,
        ai_object: effect.ai_object,
        ai_objects: ai_objects(effect),
        ai_object_count: u8::try_from(effect.unit_ids.remaining().min(AI_OBJECTS_COUNTED))
            .expect("a few"),
        ai_by_area: effect.flags.flag_189 != 0,
        ai_attack: effect.flags.flag_18a != 0,
        ai_favorites: effect.flags.flag_18b != 0,
        ai_add: effect.flags.flag_18c != 0,
        message_seconds: effect.duration_seconds,
        speed_setting: words.game_value,
        cycle_setting: words.game_value_2,
        voice_milliseconds: None,
    };
    assert_eq!(converted.category, words.category);
    assert_eq!(converted.attribute, words.attribute, "the attribute read");
    assert_eq!(converted.behaviour, words.behaviour_kind, "the behaviour read");
    assert!(words.category > 6 || converted.kind == kind, "the kind comes from its category");
    converted
}

/// [`super::AI_OBJECTS_MAX`] as a count of the file's.
const AI_OBJECTS_COUNTED: u32 = 4;
const _: () = assert!(AI_OBJECTS_COUNTED as usize == super::AI_OBJECTS_MAX, "the same bound");

/// The first objects an AI effect lists (its vector at `+0x4`).
fn ai_objects(effect: &file::Effect<'_>) -> [u32; super::AI_OBJECTS_MAX] {
    let mut objects = [0u32; super::AI_OBJECTS_MAX];
    for (slot, id) in objects.iter_mut().zip(effect.unit_ids.clone()) {
        *slot = id;
    }
    assert!(objects.len() == super::AI_OBJECTS_MAX, "a fixed list");
    objects
}

fn area_from(area: &file::Area<'_>) -> Area {
    // Rectangles and anchors are stored integral (`notes/scenario-triggers-format.md` 6).
    let whole = |value: f32| crate::scalar::round_ties_even(value.clamp(-1.0e6, 1.0e6));
    let converted = Area {
        id: area.id,
        x_min: whole(area.x_min),
        y_min: whole(area.y_min),
        x_max: whole(area.x_max),
        y_max: whole(area.y_max),
        anchor_x: whole(area.anchor_x),
        anchor_y: whole(area.anchor_y),
        kind: area.kind,
        ..Area::default()
    };
    assert!(converted.x_min.abs() <= 1_000_000);
    assert!(converted.anchor_x.abs() <= 1_000_000 && converted.y_max.abs() <= 1_000_000);
    converted
}

impl Triggers<'_> {
    /// Marks each trigger simulated when every condition it tests is; returns how many are
    /// not.
    fn mark_simulated(&mut self) -> u32 {
        let mut dormant = 0;
        for index in 0..crate::map::index(self.triggers) {
            let span = self.storage.triggers[index].conditions;
            let simulated = self.storage.condition_references[span.range()]
                .iter()
                .all(|reference| self.condition_simulated(reference.condition));
            self.storage.triggers[index].simulated = simulated;
            dormant += u32::from(!simulated);
        }
        assert!(dormant <= self.triggers);
        assert!(
            self.storage.triggers[..crate::map::index(self.triggers)]
                .iter()
                .filter(|t| t.simulated)
                .count()
                + crate::map::index(dormant)
                == crate::map::index(self.triggers)
        );
        dormant
    }

    /// A missing condition is simulated: it is false, as in the original.
    fn condition_simulated(&self, index: u32) -> bool {
        let Some(condition) = self.storage.conditions.get(crate::map::index(index)) else {
            return true;
        };
        let simulated = condition.supported()
            && (condition.kind != 1 || self.object_simulated(condition.object));
        assert!(simulated || condition.kind != 0);
        assert!(!simulated || condition.supported());
        simulated
    }

    /// An object is simulated when it is frozen, or its own tests are and so are its parents'.
    /// A chain longer than the evaluator walks, or a cycle of parents, is not: the evaluator
    /// keeps nothing for it.
    pub(super) fn object_simulated(&self, index: u32) -> bool {
        let simulated = self.object_simulated_in::<0>(index);
        let object = self.storage.objects.get(crate::map::index(index));
        assert!(!simulated || object.is_none_or(|o| self.tests_simulated(o)), "its own tests");
        simulated
    }

    /// As [`Self::object_simulated`], for an object resolved at `LEVEL` of a proximity chain,
    /// which at the chain's depth must not test proximity itself wherever its tests apply
    /// (`conditions::PROXIMITY_DEPTH`).
    pub(super) fn object_simulated_in<const LEVEL: u8>(&self, index: u32) -> bool {
        let mut current = index;
        for _ in 0..super::CHAIN_DEPTH_MAX {
            let Some(object) = self.storage.objects.get(crate::map::index(current)) else {
                return true;
            };
            // A frozen object applies its own tests to its members; as a parent, only its
            // membership counts.
            if object.frozen && current != index {
                return true;
            }
            if !self.tests_simulated_in::<LEVEL>(object) {
                return false;
            }
            if object.frozen || object.parent == 0 {
                return true;
            }
            current = object.parent;
        }
        // Only a simulated object with a parent continues the walk, so it ends on a parent.
        assert_ne!(current, 0, "the walk follows only non-zero parents");
        assert!(crate::map::index(index) < self.storage.objects.len() || current == index);
        false
    }
}
