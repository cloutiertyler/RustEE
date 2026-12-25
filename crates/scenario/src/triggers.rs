//! The scenario chunk (kind 6, `EEScenarioManager`): triggers and the pools they draw on.
//!
//! ```text
//! list<Trigger> list<Condition> list<Effect> list<Object> list<Area>
//! list<Pending> list<Effect> (extra effects)
//! 5 x u32 last ids, f32 clock ms, f32 ms since the last pass, 7 x str scenario texts,
//! u8, f32, f32 camera pan, u8, list<DialogMessage>, str localization file, str
//! ```
//!
//! A list is a `u32` count and that many records; a string is a `u32` length and that many
//! bytes, the last of which is NUL. The layout follows `notes/scenario-triggers-format.md`
//! (`EEScenarioManager::Restore`, 005a3dfa) and what the fields mean follows `notes/triggers.md`.
//!
//! Conditions, effects, objects and areas are shared pools that triggers and each other refer
//! to by index. Before reading, the game seeds built-in entries the file does not hold: one
//! condition, one effect and one object at index 0, and two areas. So file record `i` has index
//! `i` for a trigger, `i + 1` for a condition, effect or object, and `i + 2` for an area, and
//! every reported record carries that index, which is what references use.
//!
//! Only format version 0.231 is read: it is the only one in the campaigns, and the condition
//! loader exists only in assembly, so its branches for other versions were never checked.

use crate::{Cursor, Error, STRING_BYTES_MAX, index};

pub mod write;
pub use write::{Pools, write};

/// The only chunk version read: major 0, minor 231, as in every campaign file.
pub const FORMAT_MAJOR: u32 = 0;
pub const FORMAT_MINOR: u32 = 231;
/// The most records one list may hold; the largest campaign list has 488 effects.
pub const RECORD_COUNT_MAX: u32 = 1 << 12;
/// The most condition or effect references one trigger may hold; the campaigns reach 64.
pub const REFERENCE_COUNT_MAX: u32 = 1 << 10;
/// The most unit ids an object or effect may list; the campaigns reach 303.
pub const UNIT_ID_COUNT_MAX: u32 = 1 << 14;
/// The built-in entries before the file's records in each pool.
pub const BUILT_IN_CONDITIONS: u32 = 1;
pub const BUILT_IN_EFFECTS: u32 = 1;
pub const BUILT_IN_OBJECTS: u32 = 1;
pub const BUILT_IN_AREAS: u32 = 2;
/// The scenario texts after the counters (`FUN_005b56ca`).
pub const SCENARIO_TEXTS: u32 = 7;
/// A condition reference: `u8 not`, `u32 link`, `i32 condition`.
const CONDITION_REFERENCE_BYTES: u32 = 1 + 4 + 4;
/// An effect reference: `u32 delay`, `u32 link`, `i32 effect`.
const EFFECT_REFERENCE_BYTES: u32 = 4 + 4 + 4;
/// The fewest bytes each record can take: every string at least its length word, every list
/// at least its count.
const TRIGGER_BYTES_MIN: u32 = 4 * 2 + 4 + 4 * 3 + 4 * 2;
const CONDITION_BYTES_MIN: u32 = 4 * 3 + 4 * 10 + 3 + 4 * 3 + 3 + 4 * 3;
const EFFECT_BYTES_MIN: u32 = 4 * 2 + 4 + 4 * 6 + 4 * EFFECT_WORDS + 7 + 4 * 3 + 1 + 4 * 3 + 4;
const EFFECT_TAIL_BYTES: u32 = 4 * 3 + 2 + 4 + 2;
const OBJECT_BYTES_MIN: u32 = 4 + 4 + 1 + 4 * 6 + 1 + 4 * OBJECT_WORDS + 1 + 4;
const AREA_BYTES: u32 = 4 * 6 + 2 + 4 * 3;
const AREA_BYTES_MIN: u32 = 4 * 2 + AREA_BYTES;
const PENDING_BYTES: u32 = 4 + 4 + 1;
const DIALOG_MESSAGE_BYTES_MIN: u32 = 4 + 4 + 4 + 4 * 3 + 1;
/// The fewest bytes after the lists: counters, clock, texts, camera, dialog count, two strings.
const TAIL_BYTES_MIN: u32 = 4 * 5 + 4 * 2 + 4 * 7 + 1 + 4 * 2 + 1 + 4 + 4 * 2;
/// The words of an effect's step 3, in file order.
const EFFECT_WORDS: u32 = 37;
/// The words of an object between its re-query flag and its attribute-test flag.
const OBJECT_WORDS: u32 = 15;

const _: () = assert!(CONDITION_REFERENCE_BYTES < EFFECT_REFERENCE_BYTES);
const _: () = assert!(RECORD_COUNT_MAX + BUILT_IN_AREAS < u32::MAX, "indices never overflow");
const _: () = assert!(REFERENCE_COUNT_MAX * EFFECT_REFERENCE_BYTES < STRING_BYTES_MAX * 1024);
const _: () = assert!(UNIT_ID_COUNT_MAX <= u32::MAX / 4, "a list's bytes fit a u32");

/// One record, reported in file order once it has been read whole.
// Records are handed to the callback once, by value, and never stored by the reader; boxing the
// large effect would need allocation, which the crate does not do.
#[derive(Clone, Debug, PartialEq)]
pub enum Record<'a> {
    Trigger(Trigger<'a>),
    Condition(Condition<'a>),
    Effect(Effect<'a>),
    Object(Object<'a>),
    Area(Area<'a>),
    /// A queued delayed effect; none in the campaigns.
    Pending(Pending),
    /// An extra effect: a recorded copy run again as a saved game starts (list 7).
    Extra(Effect<'a>),
}

/// A trigger (`EESMTrigger`, restored by 005b9651).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger<'a> {
    /// The position in the trigger list; triggers have no built-in entry.
    pub index: u32,
    pub id: u32,
    pub name: &'a [u8],
    pub description: &'a [u8],
    /// Non-zero when the trigger is on (+0x58); off triggers are not evaluated.
    pub active: u8,
    /// Non-zero when it stays on after firing (+0x5a).
    pub looping: u8,
    /// Non-zero once it has fired (+0x59).
    pub fired: u8,
    /// Non-zero when it is evaluated during cinematics (+0x5b).
    pub cinematic: u8,
    /// How long the conditions must hold before it fires, in seconds (+0x4c); 0 fires at once.
    pub hold_seconds: u32,
    /// The clock when the conditions became true, in ms (+0x50); 0 when not timing.
    pub hold_start_ms: u32,
    pub conditions: ConditionReferences<'a>,
    pub effects: EffectReferences<'a>,
}

/// A link between references: what follows this one.
pub const LINK_END: u32 = 0;
pub const LINK_AND: u32 = 1;
pub const LINK_OR: u32 = 2;

/// A trigger's reference to a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConditionReference {
    /// Non-zero to negate the condition.
    pub not: u8,
    /// [`LINK_END`], [`LINK_AND`] or [`LINK_OR`]; AND binds tighter than OR.
    pub link: u32,
    /// A condition index. A stored -1 becomes 0, the built-in "none", as the loader does.
    pub condition: u32,
}

/// A trigger's reference to an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectReference {
    pub delay_seconds: u32,
    /// [`LINK_END`], [`LINK_AND`] or [`LINK_OR`]; OR separates groups, one of which is drawn.
    pub link: u32,
    /// An effect index. A stored -1 becomes 0, the built-in "none", as the loader does.
    pub effect: u32,
}

/// The condition references of a trigger, decoded as they are iterated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionReferences<'a> {
    bytes: &'a [u8],
}

/// The effect references of a trigger, decoded as they are iterated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectReferences<'a> {
    bytes: &'a [u8],
}

/// A list of unit ids, decoded as they are iterated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitIds<'a> {
    bytes: &'a [u8],
}

/// A condition (`EESMCondition`, restored by 005aae82). Which fields matter depends on `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition<'a> {
    /// The pool index: file record `i` is `i + 1`.
    pub index: u32,
    pub id: u32,
    pub name: &'a [u8],
    pub description: &'a [u8],
    /// Kind 7: the text the chat must contain.
    pub chat_text: &'a [u8],
    /// 0 always true, 1 object, 2 player attribute, 3 research, 4 trigger, 5 diplomacy,
    /// 6 game, 7 chat (+0x40).
    pub kind: u32,
    /// Kind 1: the object whose query must match (+0x60).
    pub object: u32,
    /// The player spec tested (+0x64).
    pub players: u32,
    /// Kind 2: the attribute compared (+0x50).
    pub attribute: u32,
    /// Kind 2: 0 `<`, 1 `<=`, 2 `==`, 3 `>=`, 4 `>`, unsigned (+0x44).
    pub comparison: u32,
    /// Kind 2: the value compared with (+0x5c).
    pub value: u32,
    /// Kinds 2 and 5: the other player spec (+0x68).
    pub other_players: u32,
    /// Kind 2: the other players' attribute, when `compare_players` is set (+0x54).
    pub other_attribute: u32,
    /// Kind 3: an epoch below 14, otherwise a tech id (+0x58).
    pub epoch_or_tech: u32,
    /// Kind 4: the trigger index tested (+0x78).
    pub trigger: u32,
    /// Kind 4: non-zero to test the trigger's active flag (+0x80).
    pub test_active: u8,
    /// Kind 4: non-zero to test its has-fired flag (+0x81).
    pub test_fired: u8,
    /// Kind 2: non-zero to compare with the other players' attribute (+0x85).
    pub compare_players: u8,
    /// Kind 6: the time window, in seconds of clock (+0x6c, +0x70).
    pub window_start_seconds: u32,
    pub window_end_seconds: u32,
    /// Kind 6: the hour-of-day bound (+0x74).
    pub hour_bound: u32,
    /// Kind 6: non-zero to test the difficulty, the window and the hour (+0x82..+0x84).
    pub test_difficulty: u8,
    pub test_window: u8,
    pub test_hour: u8,
    /// Kind 6: the difficulty (+0x48).
    pub difficulty: u32,
    /// Kind 5: the stance (+0x4c); the loader clamps values of 2 and above to 1.
    pub stance: u32,
    /// The stance word as the file holds it, before the clamp, which a writer puts back.
    pub stance_stored: u32,
}

/// An effect (`EESMEffect`, restored by 005af31f). `words.category` picks the kind field.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect<'a> {
    /// The pool index: file record `i` is `i + 1`.
    pub index: u32,
    pub id: u32,
    pub name: &'a [u8],
    pub description: &'a [u8],
    /// How long a message shows, in seconds (+0x140).
    pub duration_seconds: u32,
    pub texts: EffectTexts<'a>,
    pub words: EffectWords,
    pub flags: EffectFlags,
    /// Category 6: the AI effect kind (+0xe4).
    pub ai_kind: u32,
    /// AI kind 5: a fraction in 0..1 (+0x110).
    pub ai_fraction: f32,
    /// An area index: AI kinds' and the player view's look-at area (+0x120).
    pub ai_area: u32,
    /// Fields whose meaning the notes do not give, by offset.
    pub field_e8: u32,
    pub field_114: u32,
    pub field_118: u32,
    pub field_d0: u32,
    pub field_ec: u32,
    /// An object index: AI kinds' and the player view's look-at object (+0x124).
    pub ai_object: u32,
    /// Object indices (+0x8), as `EEScenarioManager`'s object remap (005aec46) and its report
    /// (0058ca8c) take them; at most one in the campaigns.
    pub unit_ids: UnitIds<'a>,
}

/// An effect's six strings, in file order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectTexts<'a> {
    /// Media kind 2: the message (+0x50).
    pub message: &'a [u8],
    pub text_64: &'a [u8],
    pub text_78: &'a [u8],
    /// Object kind 10: the units' new name (+0x8c).
    pub object_name: &'a [u8],
    /// The sound file, under `Sounds\` (+0xa0).
    pub sound: &'a [u8],
    /// Media kind 1: the replacement scenario text (+0xb4).
    pub replacement: &'a [u8],
}

/// An effect's thirty-seven words (step 3 of the note), named by meaning where the notes give
/// one and by offset where they do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectWords {
    /// Player kind 4: the resource (+0xc8).
    pub resource: u32,
    /// Player kind 3: the stance to set (+0xcc).
    pub stance: u32,
    /// Media kind 2: the players who see the message (+0xd4).
    pub media_players: u32,
    /// Object kind 9: the new owner's player spec (+0xd8).
    pub owner_players: u32,
    /// Category 2: the players acted on (+0xdc).
    pub players: u32,
    /// Player kind 3: the players the stance is toward (+0xe0).
    pub other_players: u32,
    /// Category 4: the media kind (+0xf0).
    pub media_kind: u32,
    pub field_f4: u32,
    /// Category 2: the player kind (+0xf8). The loader maps values above 11 down by two, and
    /// to 0 if still above 11; this is the mapped value.
    pub player_kind: u32,
    /// The player kind as the file holds it, before the mapping, which a writer puts back.
    pub player_kind_stored: u32,
    /// Category 3: the trigger kind (+0xfc).
    pub trigger_kind: u32,
    /// 1 object, 2 player, 3 trigger, 4 media, 5 game, 6 AI (+0x100).
    pub category: u32,
    /// Category 1: the object kind (+0x104).
    pub object_kind: u32,
    /// Player kind 5: the tech id (+0x10c).
    pub tech_id: u32,
    /// Game kinds 2 and 3: the calamity or graphic type (+0x128).
    pub calamity_or_graphic: u32,
    /// Game kinds 2 and 3: the area and the object they go to (+0x12c, +0x130).
    pub game_area: u32,
    pub game_object: u32,
    /// Game kinds 0 and 4: the hour or the cinematic speed (+0x134).
    pub game_value: u32,
    /// Game kind 1: the second game value (+0x138).
    pub game_value_2: u32,
    /// Category 5: the game kind (+0x13c).
    pub game_kind: u32,
    /// Media kind 1: which scenario text to change (+0x144).
    pub text_slot: u32,
    /// Object kinds 8 and 12: the attribute index (+0x148).
    pub attribute: u32,
    /// 0xffffffff in every campaign record (+0x11c).
    pub field_11c: u32,
    /// 0 in every campaign record (+0x150).
    pub field_150: u32,
    /// 0xffffffff in every campaign record (+0x154).
    pub field_154: u32,
    /// Object kinds 8 and 12: the attribute operation (+0x108).
    pub attribute_operation: u32,
    /// Object kinds 8 and 12: the attribute value; kind 11: the facing in degrees (+0x14c).
    pub attribute_value: u32,
    /// Category 1: the object acted on (+0x158).
    pub object: u32,
    /// Object kind 7: the behaviour (+0x15c).
    pub behaviour_kind: u32,
    pub field_160: u32,
    /// Object kind 6: the area the order goes to (+0x164).
    pub to_area: u32,
    /// Object kind 5: the object the order is toward (+0x168).
    pub toward_object: u32,
    /// Player kind 6: civilization points (+0x16c).
    pub civilization_points: u32,
    /// Player kind 4: the resource operation and amount (+0x170, +0x174).
    pub resource_operation: u32,
    pub resource_amount: u32,
    /// An area index (+0x178).
    pub area: u32,
    /// Player kinds 1 and 11: the object a view or flare goes to (+0x17c).
    pub place_object: u32,
    /// Category 3: the trigger index (+0x180).
    pub trigger: u32,
}

/// An effect's bytes, by offset where the notes give no meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectFlags {
    pub flag_18d: u8,
    /// Media kind 1: clear the text instead of replacing it (+0x18e).
    pub clear_text: u8,
    /// Player kind 11: set, the flare goes to the area's centre (+0x178), clear, to the
    /// object's first unit (+0x17c; `EESMEffect::Execute` 005aea13). The name is the old reading's.
    pub flare_at_object: u8,
    /// Object kind 11: snap to the facing instead of turning (+0x190).
    pub snap_facing: u8,
    /// Player kind 5: how the tech is granted (+0x191).
    pub tech_mode: u8,
    /// Category 5: at the area rather than the object (+0x192).
    pub game_at_area: u8,
    pub flag_193: u8,
    /// Game kind 6: weather on or off (+0x188).
    pub weather: u8,
    pub flag_189: u8,
    pub flag_18c: u8,
    pub flag_18a: u8,
    pub flag_18b: u8,
}

/// An object (`EESMObject`, restored by 005b7b12): a saved unit query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object<'a> {
    /// The pool index: file record `i` is `i + 1`.
    pub index: u32,
    pub id: u32,
    pub name: &'a [u8],
    /// The units of a frozen membership.
    pub unit_ids: UnitIds<'a>,
    /// Non-zero once the membership is resolved and frozen (+0x80).
    pub frozen: u8,
    /// The owners' player spec (+0x28).
    pub owner_players: u32,
    /// 0 any, 1..14 epoch + 1, 15..71 class, 72..112 second category, 113.. custom set (+0x2c).
    pub type_filter: u32,
    /// The unit type id; 0 any (+0x30).
    pub unit_type: u32,
    /// The object this is a subset of (+0x48).
    pub parent: u32,
    pub count_min: u32,
    pub count_max: u32,
    /// Non-zero to query again on every evaluation (+0x81).
    pub dynamic: u8,
    /// The tests: 0 none, 1 in or near or inside, 2 not (+0x68..+0x7c).
    pub area_test: u32,
    pub proximity_test: u32,
    pub attribute_test: u32,
    pub relation_test: u32,
    pub goal_test: u32,
    pub visibility_test: u32,
    /// The area for the area test (+0x3c).
    pub area: u32,
    /// 0 within line of sight, 1 attacking, 2 within a fixed distance (+0x40).
    pub proximity_mode: u32,
    /// The object for the proximity test (+0x44).
    pub proximity_object: u32,
    /// The attribute and range for the attribute test (+0x4c, +0x50, +0x54).
    pub attribute: u32,
    pub attribute_low: u32,
    pub attribute_high: u32,
    /// 1 in most records (+0x58).
    pub field_58: u32,
    /// The goal type for the goal test; 1000 by default (+0x5c).
    pub goal_type: u32,
    /// The players for the relation and visibility tests (+0x60).
    pub test_players: u32,
    /// The attribute-test flag (+0x82).
    pub attribute_flag: u8,
}

/// An area (`EESMArea`, restored by 005aa3bc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area<'a> {
    /// The pool index: file record `i` is `i + 2`.
    pub index: u32,
    pub id: u32,
    pub name: &'a [u8],
    pub description: &'a [u8],
    /// The anchor point (+0x2c, +0x30).
    pub anchor_x: f32,
    pub anchor_y: f32,
    /// The rectangle in tile units (+0x38, +0x40, +0x3c, +0x34).
    pub x_min: f32,
    pub y_min: f32,
    pub x_max: f32,
    pub y_max: f32,
    /// Non-zero when the map gave the area a rectangle (+0x68, `FUN_0056e0f1`).
    pub flag_68: u8,
    /// Non-zero when the anchor is set (+0x69).
    pub anchor_set: u8,
    /// 0 rectangle, 1 region containing the anchor, 2 player-owned region at it (+0x5c).
    pub kind: u32,
    /// 0 in every campaign record (+0x60).
    pub field_60: u32,
}

/// A delayed effect waiting in the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub effect: u32,
    /// The clock at which it runs, in ms.
    pub due_ms: u32,
    /// Non-zero when it may run during a cinematic.
    pub cinematic: u8,
}

/// Everything after the records: the counts read, the clock and the scenario's texts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary<'a> {
    /// File records in each list, the built-in entries not counted.
    pub triggers: u32,
    pub conditions: u32,
    pub effects: u32,
    pub objects: u32,
    pub areas: u32,
    pub pending: u32,
    /// The recorded copies a saved game runs again ([`Record::Extra`]).
    pub extra: u32,
    pub dialog_messages: u32,
    /// The dialog messages queued to show, as [`DialogMessages`] reads them.
    pub dialog: DialogMessages<'a>,
    /// The last id handed out for triggers, conditions, effects, objects and areas.
    pub ids_last: [u32; 5],
    /// The scenario clock, in ms (+0x210).
    pub clock_ms: f32,
    /// Time since the last trigger pass, in ms (+0x214); a pass runs at 500.
    pub pass_ms: f32,
    /// In file order; `[1]` hints, `[2]` history, `[4]` intro movie, `[5]` briefing, `[6]`
    /// briefing image, by content.
    pub texts: [&'a [u8]; 7],
    /// Non-zero while a camera pan is in progress (+0x235), and the pan's target.
    pub camera_panning: u8,
    pub camera_target_x: f32,
    pub camera_target_y: f32,
    /// Whether the editor's name lists put each record's id before its name (+0x236,
    /// `EEScenarioManager::GetAreaNames` 005a3187 and its kin: `[%d]`, 008af17c); 0 everywhere.
    pub flag_236: u8,
    /// The localization file (`*.lcl`) and a second string, empty everywhere.
    pub localization: &'a [u8],
    pub localization_2: &'a [u8],
}

/// Reads a whole unpacked scenario chunk of the given version, which must end exactly at its
/// last byte, calling `found` for every record in file order.
pub fn read<'a>(
    chunk: &'a [u8],
    major: u32,
    minor: u32,
    found: &mut dyn FnMut(Record<'a>),
) -> Result<Summary<'a>, Error> {
    if major != FORMAT_MAJOR || minor != FORMAT_MINOR {
        return Err(Error::UnsupportedVersion { major, minor });
    }
    let mut cursor = Cursor { bytes: chunk, offset: 0 };
    let counts = records(&mut cursor, found)?;
    let summary = tail(&mut cursor, counts)?;
    if !cursor.at_end() {
        return Err(Error::Malformed);
    }
    assert_eq!(index(cursor.offset), chunk.len());
    assert!(summary.triggers <= RECORD_COUNT_MAX);
    assert!(summary.areas <= RECORD_COUNT_MAX);
    assert!(summary.pending <= RECORD_COUNT_MAX);
    assert!(chunk.len() >= index(4 * 7 + TAIL_BYTES_MIN), "an empty manager is the smallest");
    Ok(summary)
}

/// The record counts, in list order.
#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    triggers: u32,
    conditions: u32,
    effects: u32,
    objects: u32,
    areas: u32,
    pending: u32,
    extra: u32,
}

impl Counts {
    /// The fewest bytes lists 1 to 7 can take with these counts.
    fn bytes_min(&self) -> u64 {
        let records = [
            (self.triggers, TRIGGER_BYTES_MIN),
            (self.conditions, CONDITION_BYTES_MIN),
            (self.effects, EFFECT_BYTES_MIN),
            (self.objects, OBJECT_BYTES_MIN),
            (self.areas, AREA_BYTES_MIN),
            (self.pending, PENDING_BYTES),
            (self.extra, EFFECT_BYTES_MIN),
        ];
        let bytes = records.iter().map(|(n, size)| u64::from(*n) * u64::from(*size)).sum::<u64>();
        assert!(records.iter().all(|(n, _)| *n <= RECORD_COUNT_MAX));
        assert!(bytes <= u64::from(RECORD_COUNT_MAX) * 7 * u64::from(EFFECT_BYTES_MIN));
        bytes + 4 * 7
    }
}

/// Lists 1 to 7: the records, the queue and the extra effects.
fn records<'a>(
    cursor: &mut Cursor<'a>,
    found: &mut dyn FnMut(Record<'a>),
) -> Result<Counts, Error> {
    let mut counts = Counts { triggers: count(cursor, RECORD_COUNT_MAX)?, ..Counts::default() };
    for position in 0..counts.triggers {
        found(Record::Trigger(trigger(cursor, position)?));
    }
    // `Restore` (005a3dfa) reads an Exists condition that names no object and leaves it out of
    // the pool, so the conditions after it take the indices one lower.
    for _ in 0..count(cursor, RECORD_COUNT_MAX)? {
        let read = condition(cursor, counts.conditions + BUILT_IN_CONDITIONS)?;
        if read.kind != 1 || read.object != 0 {
            counts.conditions += 1;
            found(Record::Condition(read));
        }
    }
    counts.effects = count(cursor, RECORD_COUNT_MAX)?;
    for position in 0..counts.effects {
        found(Record::Effect(effect(cursor, position + BUILT_IN_EFFECTS)?));
    }
    counts.objects = count(cursor, RECORD_COUNT_MAX)?;
    for position in 0..counts.objects {
        found(Record::Object(object(cursor, position + BUILT_IN_OBJECTS)?));
    }
    counts.areas = count(cursor, RECORD_COUNT_MAX)?;
    for position in 0..counts.areas {
        found(Record::Area(area(cursor, position + BUILT_IN_AREAS)?));
    }
    counts.pending = count(cursor, RECORD_COUNT_MAX)?;
    for _ in 0..counts.pending {
        let pending_before = cursor.offset;
        let (effect, due_ms, cinematic) = (cursor.u32()?, cursor.u32()?, cursor.u8()?);
        assert_eq!(cursor.offset - pending_before, PENDING_BYTES);
        found(Record::Pending(Pending { effect, due_ms, cinematic }));
    }
    // The extra effects have a list of their own (the manager's `+0x134`), which a scenario's
    // loading drops (`DAT_009198c8`); their index is their place in it.
    counts.extra = count(cursor, RECORD_COUNT_MAX)?;
    for position in 0..counts.extra {
        found(Record::Extra(effect(cursor, position + BUILT_IN_EFFECTS)?));
    }
    assert!(counts.triggers <= RECORD_COUNT_MAX);
    assert!(counts.conditions <= RECORD_COUNT_MAX);
    assert!(counts.effects <= RECORD_COUNT_MAX);
    assert!(counts.objects <= RECORD_COUNT_MAX);
    assert!(counts.areas <= RECORD_COUNT_MAX);
    assert!(counts.pending <= RECORD_COUNT_MAX);
    assert!(counts.extra <= RECORD_COUNT_MAX);
    assert!(u64::from(cursor.offset) >= counts.bytes_min(), "each record has its fixed parts");
    Ok(counts)
}

/// Items 8 to 16: the counters, the clock, the texts, the camera, the dialog messages and the
/// localization file.
fn tail<'a>(cursor: &mut Cursor<'a>, counts: Counts) -> Result<Summary<'a>, Error> {
    let before = cursor.offset;
    let ids_last = words::<5>(cursor)?;
    let (clock_ms, pass_ms) = (cursor.f32()?, cursor.f32()?);
    let mut texts: [&'a [u8]; 7] = [&[]; 7];
    for slot in &mut texts {
        *slot = text(cursor)?;
    }
    let camera_panning = cursor.u8()?;
    let (camera_target_x, camera_target_y) = (cursor.f32()?, cursor.f32()?);
    let flag_236 = cursor.u8()?;
    let dialog_messages = count(cursor, RECORD_COUNT_MAX)?;
    let dialog_at = cursor.offset;
    for _ in 0..dialog_messages {
        dialog_message(cursor)?;
    }
    let dialog = DialogMessages {
        bytes: &cursor.bytes[index(dialog_at)..index(cursor.offset)],
        count: dialog_messages,
    };
    let (localization, localization_2) = (text(cursor)?, text(cursor)?);
    const _: () = assert!(SCENARIO_TEXTS == 7, "the texts array's length");
    assert!(dialog_messages <= RECORD_COUNT_MAX);
    assert!(texts.iter().all(|text| text.len() < index(STRING_BYTES_MAX)));
    assert!(localization.len() < index(STRING_BYTES_MAX));
    let dialog_bytes_min = dialog_messages * DIALOG_MESSAGE_BYTES_MIN;
    assert!(cursor.offset - before >= TAIL_BYTES_MIN + dialog_bytes_min);
    Ok(Summary {
        triggers: counts.triggers,
        conditions: counts.conditions,
        effects: counts.effects,
        objects: counts.objects,
        areas: counts.areas,
        pending: counts.pending,
        extra: counts.extra,
        dialog_messages,
        dialog,
        ids_last,
        clock_ms,
        pass_ms,
        texts,
        camera_panning,
        camera_target_x,
        camera_target_y,
        flag_236,
        localization,
        localization_2,
    })
}

/// A trigger: two strings, four flags, three words, then its two reference lists.
fn trigger<'a>(cursor: &mut Cursor<'a>, position: u32) -> Result<Trigger<'a>, Error> {
    assert!(position < RECORD_COUNT_MAX);
    let before = cursor.offset;
    let (name, description) = (text(cursor)?, text(cursor)?);
    let (active, looping) = (cursor.u8()?, cursor.u8()?);
    let (fired, cinematic) = (cursor.u8()?, cursor.u8()?);
    let [hold_seconds, hold_start_ms, id] = words::<3>(cursor)?;
    let condition_count = count(cursor, REFERENCE_COUNT_MAX)?;
    let bytes = cursor.take(condition_count * CONDITION_REFERENCE_BYTES)?;
    let conditions = ConditionReferences { bytes };
    let effect_count = count(cursor, REFERENCE_COUNT_MAX)?;
    let effects = EffectReferences { bytes: cursor.take(effect_count * EFFECT_REFERENCE_BYTES)? };
    assert_eq!(conditions.remaining(), condition_count);
    assert_eq!(effects.remaining(), effect_count);
    let references_bytes =
        condition_count * CONDITION_REFERENCE_BYTES + effect_count * EFFECT_REFERENCE_BYTES;
    assert!(cursor.offset - before >= TRIGGER_BYTES_MIN + references_bytes);
    Ok(Trigger {
        index: position,
        id,
        name,
        description,
        active,
        looping,
        fired,
        cinematic,
        hold_seconds,
        hold_start_ms,
        conditions,
        effects,
    })
}

/// A condition: three strings, ten words, three flags, three words, three flags, three words.
fn condition<'a>(cursor: &mut Cursor<'a>, condition_index: u32) -> Result<Condition<'a>, Error> {
    assert!(condition_index >= BUILT_IN_CONDITIONS);
    let before = cursor.offset;
    let (name, description, chat_text) = (text(cursor)?, text(cursor)?, text(cursor)?);
    let [kind, object, players, attribute, comparison, value, other_players] = words::<7>(cursor)?;
    let [other_attribute, epoch_or_tech, trigger] = words::<3>(cursor)?;
    let (test_active, test_fired, compare_players) = (cursor.u8()?, cursor.u8()?, cursor.u8()?);
    let [window_end_seconds, window_start_seconds, hour_bound] = words::<3>(cursor)?;
    let (test_difficulty, test_window, test_hour) = (cursor.u8()?, cursor.u8()?, cursor.u8()?);
    let [difficulty, stance, id] = words::<3>(cursor)?;
    let stance_stored = stance;
    let stance = stance.min(1);
    assert!(stance <= 1);
    assert!(condition_index < RECORD_COUNT_MAX + BUILT_IN_CONDITIONS);
    assert!(cursor.offset - before >= CONDITION_BYTES_MIN);
    Ok(Condition {
        index: condition_index,
        id,
        name,
        description,
        chat_text,
        kind,
        object,
        players,
        attribute,
        comparison,
        value,
        other_players,
        other_attribute,
        epoch_or_tech,
        trigger,
        test_active,
        test_fired,
        compare_players,
        window_start_seconds,
        window_end_seconds,
        hour_bound,
        test_difficulty,
        test_window,
        test_hour,
        difficulty,
        stance,
        stance_stored,
    })
}

/// An effect, in the seven steps of the note.
fn effect<'a>(cursor: &mut Cursor<'a>, effect_index: u32) -> Result<Effect<'a>, Error> {
    assert!(effect_index >= BUILT_IN_EFFECTS);
    let before = cursor.offset;
    let (name, description, duration_seconds) = (text(cursor)?, text(cursor)?, cursor.u32()?);
    let texts = EffectTexts {
        message: text(cursor)?,
        text_64: text(cursor)?,
        text_78: text(cursor)?,
        object_name: text(cursor)?,
        sound: text(cursor)?,
        replacement: text(cursor)?,
    };
    let step_3 = effect_words(words::<37>(cursor)?);
    let step_4 = cursor.take(7)?;
    assert_eq!(step_4.len(), 7);
    let [ai_kind, ai_area, field_e8] = words::<3>(cursor)?;
    let weather = cursor.u8()?;
    let ai_fraction = cursor.f32()?;
    let [field_114, field_118] = words::<2>(cursor)?;
    let unit_ids = unit_ids(cursor)?;
    let tail_before = cursor.offset;
    let [field_d0, ai_object, field_ec] = words::<3>(cursor)?;
    let (flag_189, flag_18c, id) = (cursor.u8()?, cursor.u8()?, cursor.u32()?);
    let (flag_18a, flag_18b) = (cursor.u8()?, cursor.u8()?);
    assert_eq!(cursor.offset - tail_before, EFFECT_TAIL_BYTES);
    let flags = EffectFlags {
        flag_18d: step_4[0],
        clear_text: step_4[1],
        flare_at_object: step_4[2],
        snap_facing: step_4[3],
        tech_mode: step_4[4],
        game_at_area: step_4[5],
        flag_193: step_4[6],
        weather,
        flag_189,
        flag_18c,
        flag_18a,
        flag_18b,
    };
    const _: () = assert!(EFFECT_WORDS == 37, "the step's word count");
    assert!(cursor.offset - before >= EFFECT_BYTES_MIN + 4 * unit_ids.remaining());
    assert!(effect_index < RECORD_COUNT_MAX + BUILT_IN_EFFECTS);
    Ok(Effect {
        index: effect_index,
        id,
        name,
        description,
        duration_seconds,
        texts,
        words: step_3,
        flags,
        ai_kind,
        ai_fraction,
        ai_area,
        field_e8,
        field_114,
        field_118,
        field_d0,
        field_ec,
        ai_object,
        unit_ids,
    })
}

/// Names an effect's step-3 words, applying the loader's one adjustment at this version.
fn effect_words(w: [u32; 37]) -> EffectWords {
    // The loader maps player kinds above 11 down by two, then any still above 11 to 0.
    let player_kind = if w[8] > 11 { w[8] - 2 } else { w[8] };
    let player_kind = if player_kind > 11 { 0 } else { player_kind };
    assert!(player_kind <= 11);
    assert!(w[8] > 11 || player_kind == w[8], "kinds up to 11 are kept");
    assert!(player_kind <= w[8], "the mapping only lowers a kind");
    assert!(w.len() == index(EFFECT_WORDS));
    EffectWords {
        resource: w[0],
        stance: w[1],
        media_players: w[2],
        owner_players: w[3],
        players: w[4],
        other_players: w[5],
        media_kind: w[6],
        field_f4: w[7],
        player_kind,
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
    }
}

/// An object: a name, its unit ids, flags and fifteen words of query, then its id.
fn object<'a>(cursor: &mut Cursor<'a>, object_index: u32) -> Result<Object<'a>, Error> {
    assert!(object_index >= BUILT_IN_OBJECTS);
    let before = cursor.offset;
    let name = text(cursor)?;
    let unit_ids = unit_ids(cursor)?;
    let frozen = cursor.u8()?;
    let [owner_players, type_filter, unit_type, parent, count_min, count_max] = words::<6>(cursor)?;
    let dynamic = cursor.u8()?;
    let w = words::<15>(cursor)?;
    // Present when the minor version is above 20, as it always is here.
    let attribute_flag = cursor.u8()?;
    let id = cursor.u32()?;
    const _: () = assert!(OBJECT_WORDS == 15 && FORMAT_MINOR > 20);
    assert!(w.len() == index(OBJECT_WORDS));
    assert!(object_index < RECORD_COUNT_MAX + BUILT_IN_OBJECTS);
    assert!(cursor.offset - before >= OBJECT_BYTES_MIN + 4 * unit_ids.remaining());
    Ok(Object {
        index: object_index,
        id,
        name,
        unit_ids,
        frozen,
        owner_players,
        type_filter,
        unit_type,
        parent,
        count_min,
        count_max,
        dynamic,
        area_test: w[0],
        proximity_test: w[1],
        attribute_test: w[2],
        relation_test: w[3],
        goal_test: w[4],
        visibility_test: w[5],
        area: w[6],
        proximity_mode: w[7],
        proximity_object: w[8],
        attribute: w[9],
        attribute_low: w[10],
        attribute_high: w[11],
        field_58: w[12],
        goal_type: w[13],
        test_players: w[14],
        attribute_flag,
    })
}

/// An area: two strings, six floats, two flags and three words.
fn area<'a>(cursor: &mut Cursor<'a>, area_index: u32) -> Result<Area<'a>, Error> {
    assert!(area_index >= BUILT_IN_AREAS);
    let before = cursor.offset;
    let (name, description) = (text(cursor)?, text(cursor)?);
    let fixed_before = cursor.offset;
    let (anchor_x, anchor_y) = (cursor.f32()?, cursor.f32()?);
    let (x_min, y_min, x_max, y_max) = (cursor.f32()?, cursor.f32()?, cursor.f32()?, cursor.f32()?);
    let (flag_68, anchor_set) = (cursor.u8()?, cursor.u8()?);
    let [kind, field_60, id] = words::<3>(cursor)?;
    assert_eq!(cursor.offset - fixed_before, AREA_BYTES);
    assert!(cursor.offset - before >= AREA_BYTES_MIN);
    assert!(area_index < RECORD_COUNT_MAX + BUILT_IN_AREAS);
    Ok(Area {
        index: area_index,
        id,
        name,
        description,
        anchor_x,
        anchor_y,
        x_min,
        y_min,
        x_max,
        y_max,
        flag_68,
        anchor_set,
        kind,
        field_60,
    })
}

/// A dialog message queued to show (`EESMDialogMessage`, 0x40 bytes in memory), as its restore
/// (0059f722, not in the export; `notes/scenario-triggers-format.md` 7) reads it. None in the
/// campaigns or the user's saved games.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogMessage<'a> {
    /// `+4`: the message's text.
    pub text: &'a [u8],
    pub word_30: u32,
    /// `+0x18`: the second string.
    pub text_18: &'a [u8],
    pub word_34: u32,
    pub word_38: u32,
    pub word_2c: u32,
    /// `+0x3c`, present because the minor version is above 199.
    pub flag_3c: u8,
}

/// The dialog messages of a chunk, decoded one at a time from the bytes the reader framed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogMessages<'a> {
    bytes: &'a [u8],
    count: u32,
}

impl DialogMessages<'_> {
    /// No messages.
    pub const EMPTY: DialogMessages<'static> = DialogMessages { bytes: &[], count: 0 };

    /// How many messages there are.
    pub fn count(&self) -> u32 {
        assert!(self.count <= RECORD_COUNT_MAX, "the reader bounded the count");
        assert!(self.bytes.len() >= index(self.count * DIALOG_MESSAGE_BYTES_MIN), "framed");
        self.count
    }
}

impl<'a> DialogMessages<'a> {
    /// The bytes `messages` take as a file holds them, for [`encode`](Self::encode).
    pub fn bytes_for(messages: &[DialogMessage<'_>]) -> usize {
        assert!(messages.len() <= index(RECORD_COUNT_MAX), "a bounded list");
        // Each string with its NUL, which the least message, of two empty ones, has none of.
        let strings = |m: &DialogMessage<'_>| m.text.len() + m.text_18.len() + 2;
        let length: usize =
            messages.iter().map(|m| index(DIALOG_MESSAGE_BYTES_MIN) + strings(m)).sum();
        assert!(length >= messages.len() * index(DIALOG_MESSAGE_BYTES_MIN), "the fixed parts");
        length
    }

    /// `messages` laid out as a file holds them in `bytes` (sized by
    /// [`bytes_for`](Self::bytes_for)), in the order [`dialog_message`] reads them.
    pub fn encode(messages: &[DialogMessage<'_>], bytes: &'a mut [u8]) -> Self {
        assert_eq!(bytes.len(), Self::bytes_for(messages), "sized for the messages");
        let mut at = 0usize;
        let mut put = |field: &[u8]| {
            bytes[at..at + field.len()].copy_from_slice(field);
            at += field.len();
        };
        for message in messages {
            let length = |text: &[u8]| u32::try_from(text.len() + 1).expect("a bounded string");
            put(&length(message.text).to_le_bytes());
            put(message.text);
            put(&[0]);
            put(&message.word_30.to_le_bytes());
            put(&length(message.text_18).to_le_bytes());
            put(message.text_18);
            put(&[0]);
            for word in [message.word_34, message.word_38, message.word_2c] {
                put(&word.to_le_bytes());
            }
            put(&[message.flag_3c]);
        }
        assert_eq!(at, bytes.len(), "every byte written");
        let count = u32::try_from(messages.len()).expect("a bounded list");
        DialogMessages { bytes, count }
    }

    /// Every message, in file order.
    pub fn iter(&self) -> impl Iterator<Item = DialogMessage<'a>> + 'a {
        let mut cursor = Cursor { bytes: self.bytes, offset: 0 };
        (0..self.count()).map(move |_| dialog_message(&mut cursor).expect("framed when read"))
    }
}

/// A dialog message: a string, a word, a string, three words, and a flag because the minor
/// version is above 199.
fn dialog_message<'a>(cursor: &mut Cursor<'a>) -> Result<DialogMessage<'a>, Error> {
    let before = cursor.offset;
    let text = text(cursor)?;
    let word_30 = cursor.u32()?;
    let text_18 = self::text(cursor)?;
    let [word_34, word_38, word_2c] = words::<3>(cursor)?;
    let flag_3c = cursor.u8()?;
    const _: () = assert!(FORMAT_MINOR > 199, "the flag is present");
    assert!(cursor.offset - before >= DIALOG_MESSAGE_BYTES_MIN);
    Ok(DialogMessage { text, word_30, text_18, word_34, word_38, word_2c, flag_3c })
}

/// A list of unit ids behind a `u32` count.
fn unit_ids<'a>(cursor: &mut Cursor<'a>) -> Result<UnitIds<'a>, Error> {
    let count = count(cursor, UNIT_ID_COUNT_MAX)?;
    let bytes = cursor.take(count * 4)?;
    assert_eq!(bytes.len(), index(count) * 4);
    let ids = UnitIds { bytes };
    assert_eq!(ids.remaining(), count);
    assert!(count <= UNIT_ID_COUNT_MAX);
    Ok(ids)
}

/// A `u32` count, rejected above `maximum`.
fn count(cursor: &mut Cursor<'_>, maximum: u32) -> Result<u32, Error> {
    assert!(maximum > 0 && maximum <= UNIT_ID_COUNT_MAX);
    let count = cursor.u32()?;
    if count > maximum {
        return Err(Error::Malformed);
    }
    assert!(count <= maximum);
    assert!(cursor.offset >= 4, "the count was read");
    Ok(count)
}

/// `N` consecutive `u32` words.
fn words<const N: usize>(cursor: &mut Cursor<'_>) -> Result<[u32; N], Error> {
    const { assert!(N > 0 && N <= 64) };
    let before = cursor.offset;
    let mut words = [0; N];
    for word in &mut words {
        *word = cursor.u32()?;
    }
    assert_eq!(index(cursor.offset - before), 4 * N);
    Ok(words)
}

/// A string as `UWideString::Load` reads it: a `u32` length, then that many bytes, the last of
/// which must be NUL. The result drops the NUL. A zero length is an empty string.
fn text<'a>(cursor: &mut Cursor<'a>) -> Result<&'a [u8], Error> {
    let length = cursor.u32()?;
    if length > STRING_BYTES_MAX {
        return Err(Error::Malformed);
    }
    let bytes = cursor.take(length)?;
    let Some((&last, text)) = bytes.split_last() else {
        assert_eq!(length, 0, "only a zero length has no last byte");
        return Ok(bytes);
    };
    if last != 0 {
        return Err(Error::Malformed);
    }
    assert_eq!(text.len() + 1, bytes.len());
    assert!(length <= STRING_BYTES_MAX);
    Ok(text)
}

/// The little-endian word at `offset`, which the caller has checked is in bounds.
fn word_at(bytes: &[u8], offset: u32) -> u32 {
    let at = index(offset);
    assert!(at + 4 <= bytes.len(), "the caller checked the bounds");
    let word = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
    let value = u32::from_le_bytes(word);
    assert_eq!(value.to_le_bytes(), word);
    value
}

/// A stored reference index, with -1 mapped to the built-in entry 0 as the loaders do.
fn reference_index(stored: u32) -> u32 {
    let mapped = if stored == u32::MAX { 0 } else { stored };
    assert!(mapped != u32::MAX);
    assert!(mapped == stored || mapped == 0);
    mapped
}

impl<'a> ConditionReferences<'a> {
    /// The bytes `references` take as a file holds them, for [`encode`](Self::encode).
    pub fn bytes_for(references: &[ConditionReference]) -> usize {
        assert!(references.len() <= index(REFERENCE_COUNT_MAX), "a bounded list");
        let length = references.len() * index(CONDITION_REFERENCE_BYTES);
        assert_eq!(length % index(CONDITION_REFERENCE_BYTES), 0);
        length
    }

    /// `references` laid out as a file holds them in `bytes` (sized by
    /// [`bytes_for`](Self::bytes_for)), for a trigger built in an editor and written back.
    pub fn encode(references: &[ConditionReference], bytes: &'a mut [u8]) -> Self {
        assert_eq!(bytes.len(), Self::bytes_for(references), "sized for the references");
        for (reference, record) in references.iter().zip(bytes.chunks_exact_mut(9)) {
            record[0] = reference.not;
            record[1..5].copy_from_slice(&reference.link.to_le_bytes());
            record[5..9].copy_from_slice(&reference.condition.to_le_bytes());
        }
        let encoded = ConditionReferences { bytes };
        assert_eq!(index(encoded.remaining()), references.len(), "one record each");
        encoded
    }
}

impl ConditionReferences<'_> {
    /// How many references are left to iterate.
    pub fn remaining(&self) -> u32 {
        let length = u32::try_from(self.bytes.len()).expect("a reference list is bounded");
        assert_eq!(length % CONDITION_REFERENCE_BYTES, 0);
        assert!(
            length / CONDITION_REFERENCE_BYTES <= REFERENCE_COUNT_MAX,
            "the reader bounded the count"
        );
        length / CONDITION_REFERENCE_BYTES
    }
}

impl Iterator for ConditionReferences<'_> {
    type Item = ConditionReference;

    fn next(&mut self) -> Option<ConditionReference> {
        let (record, rest) = self.bytes.split_at_checked(index(CONDITION_REFERENCE_BYTES))?;
        assert_eq!(record.len(), index(CONDITION_REFERENCE_BYTES));
        let before = self.remaining();
        self.bytes = rest;
        let reference = ConditionReference {
            not: record[0],
            link: word_at(record, 1),
            condition: reference_index(word_at(record, 5)),
        };
        assert_eq!(self.remaining() + 1, before);
        Some(reference)
    }
}

impl<'a> EffectReferences<'a> {
    /// The bytes `references` take as a file holds them, for [`encode`](Self::encode).
    pub fn bytes_for(references: &[EffectReference]) -> usize {
        assert!(references.len() <= index(REFERENCE_COUNT_MAX), "a bounded list");
        let length = references.len() * index(EFFECT_REFERENCE_BYTES);
        assert_eq!(length % index(EFFECT_REFERENCE_BYTES), 0);
        length
    }

    /// `references` laid out as a file holds them in `bytes` (sized by
    /// [`bytes_for`](Self::bytes_for)).
    pub fn encode(references: &[EffectReference], bytes: &'a mut [u8]) -> Self {
        assert_eq!(bytes.len(), Self::bytes_for(references), "sized for the references");
        for (reference, record) in references.iter().zip(bytes.chunks_exact_mut(12)) {
            record[0..4].copy_from_slice(&reference.delay_seconds.to_le_bytes());
            record[4..8].copy_from_slice(&reference.link.to_le_bytes());
            record[8..12].copy_from_slice(&reference.effect.to_le_bytes());
        }
        let encoded = EffectReferences { bytes };
        assert_eq!(index(encoded.remaining()), references.len(), "one record each");
        encoded
    }
}

impl EffectReferences<'_> {
    /// How many references are left to iterate.
    pub fn remaining(&self) -> u32 {
        let length = u32::try_from(self.bytes.len()).expect("a reference list is bounded");
        assert_eq!(length % EFFECT_REFERENCE_BYTES, 0);
        assert!(
            length / EFFECT_REFERENCE_BYTES <= REFERENCE_COUNT_MAX,
            "the reader bounded the count"
        );
        length / EFFECT_REFERENCE_BYTES
    }
}

impl Iterator for EffectReferences<'_> {
    type Item = EffectReference;

    fn next(&mut self) -> Option<EffectReference> {
        let (record, rest) = self.bytes.split_at_checked(index(EFFECT_REFERENCE_BYTES))?;
        assert_eq!(record.len(), index(EFFECT_REFERENCE_BYTES));
        let before = self.remaining();
        self.bytes = rest;
        let reference = EffectReference {
            delay_seconds: word_at(record, 0),
            link: word_at(record, 4),
            effect: reference_index(word_at(record, 8)),
        };
        assert_eq!(self.remaining() + 1, before);
        Some(reference)
    }
}

impl<'a> UnitIds<'a> {
    /// No units.
    pub const EMPTY: UnitIds<'static> = UnitIds { bytes: &[] };

    /// `ids` laid out as a file holds them in `bytes`, four bytes each.
    pub fn encode(ids: &[u32], bytes: &'a mut [u8]) -> Self {
        assert_eq!(bytes.len(), ids.len() * 4, "sized for the ids");
        assert!(ids.len() <= index(UNIT_ID_COUNT_MAX), "a bounded list");
        for (id, record) in ids.iter().zip(bytes.chunks_exact_mut(4)) {
            record.copy_from_slice(&id.to_le_bytes());
        }
        let encoded = UnitIds { bytes };
        assert_eq!(index(encoded.remaining()), ids.len(), "one id each");
        encoded
    }
}

impl<'a> UnitIds<'a> {
    /// The ids `bytes` holds as a file holds them, four bytes each (a multiple of four, at most
    /// [`UNIT_ID_COUNT_MAX`] ids).
    pub fn encode_borrowed(bytes: &'a [u8]) -> Self {
        assert_eq!(bytes.len() % 4, 0, "whole ids");
        assert!(bytes.len() / 4 <= index(UNIT_ID_COUNT_MAX), "a bounded list");
        UnitIds { bytes }
    }
}

impl UnitIds<'_> {
    /// How many ids are left to iterate.
    pub fn remaining(&self) -> u32 {
        let length = u32::try_from(self.bytes.len()).expect("a unit id list is bounded");
        assert_eq!(length % 4, 0);
        assert!(length / 4 <= UNIT_ID_COUNT_MAX, "the reader bounded the count");
        length / 4
    }
}

impl Iterator for UnitIds<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let (record, rest) = self.bytes.split_at_checked(4)?;
        assert_eq!(record.len(), 4);
        let before = self.remaining();
        self.bytes = rest;
        let id = word_at(record, 0);
        assert_eq!(self.remaining() + 1, before);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    /// Little-endian writers for building chunks by hand.
    fn word(bytes: &mut Vec<u8>, value: u32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn words(bytes: &mut Vec<u8>, values: &[u32]) {
        values.iter().for_each(|value| word(bytes, *value));
    }

    fn string(bytes: &mut Vec<u8>, text: &[u8]) {
        word(bytes, u32::try_from(text.len()).unwrap() + 1);
        bytes.extend_from_slice(text);
        bytes.push(0);
    }

    /// Everything after the lists, with the given clock: counters 1 to 5, the clock, 500 ms,
    /// seven texts, the camera, no dialog messages and the localization file.
    fn tail(bytes: &mut Vec<u8>, clock_ms: f32) {
        words(bytes, &[1, 2, 3, 4, 5, clock_ms.to_bits(), 500f32.to_bits()]);
        for text in [&b""[..], b"hints", b"history", b"<NONE>", b"movie", b"brief", b"image"] {
            string(bytes, text);
        }
        bytes.push(0);
        words(bytes, &[0, 0]);
        bytes.push(0);
        word(bytes, 0);
        string(bytes, b"scenario.lcl");
        string(bytes, b"");
    }

    /// A queued dialog message is read with every field and written back the same bytes, in the
    /// place `SaveDialogMessages_005a5d42` writes it: after the camera, before the
    /// localization file.
    #[test]
    fn a_dialog_message_is_kept_and_written_back() {
        let mut bytes = Vec::new();
        words(&mut bytes, &[0; 7]);
        words(&mut bytes, &[1, 2, 3, 4, 5, 0, 500f32.to_bits()]);
        (0..7).for_each(|_| string(&mut bytes, b""));
        bytes.push(0);
        words(&mut bytes, &[0, 0]);
        bytes.push(0);
        word(&mut bytes, 1);
        string(&mut bytes, b"Hold the bridge");
        word(&mut bytes, 7);
        string(&mut bytes, b"voice");
        words(&mut bytes, &[8, 9, 0x0100_0002]);
        bytes.push(1);
        string(&mut bytes, b"");
        string(&mut bytes, b"");
        let summary = read(&bytes, FORMAT_MAJOR, FORMAT_MINOR, &mut |_| {}).unwrap();
        assert_eq!(summary.dialog_messages, 1);
        let message = summary.dialog.iter().next().unwrap();
        assert_eq!((message.text, message.text_18), (&b"Hold the bridge"[..], &b"voice"[..]));
        assert_eq!((message.word_30, message.word_2c, message.flag_3c), (7, 0x0100_0002, 1));
        let pools = Pools {
            triggers: &[],
            conditions: &[],
            effects: &[],
            objects: &[],
            areas: &[],
            pending: &[],
            extra: &[],
        };
        let length = write::bytes(&pools, &summary).unwrap();
        let mut written = std::vec![0u8; index(length)];
        assert_eq!(write(&pools, &summary, &mut written).unwrap(), length);
        assert_eq!(written, bytes);
    }

    fn empty() -> Vec<u8> {
        let mut bytes = Vec::new();
        words(&mut bytes, &[0; 7]);
        tail(&mut bytes, 0.0);
        bytes
    }

    /// One trigger with a NOT condition reference to -1 and an effect reference with a delay.
    fn trigger(bytes: &mut Vec<u8>) {
        string(bytes, b"Start");
        string(bytes, b"");
        bytes.extend_from_slice(&[1, 0, 0, 1]);
        words(bytes, &[5, 0, 7]);
        word(bytes, 1);
        bytes.push(1);
        words(bytes, &[LINK_END, u32::MAX]);
        words(bytes, &[1, 30, LINK_END, 1]);
    }

    /// A kind-4 condition on trigger 0's has-fired flag, with a stance of 3 to be clamped.
    fn condition(bytes: &mut Vec<u8>) {
        string(bytes, b"Fired");
        string(bytes, b"");
        string(bytes, b"");
        words(bytes, &[4, 0, 8, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 1, 0]);
        words(bytes, &[0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0]);
        words(bytes, &[1, 3, 9]);
    }

    /// A trigger-activate effect (category 3) on trigger 0, with one unit id and player kind 13.
    fn effect(bytes: &mut Vec<u8>) {
        string(bytes, b"Go");
        string(bytes, b"");
        word(bytes, 10);
        (0..6).for_each(|_| string(bytes, b"x"));
        let mut step_3 = [0u32; 37];
        (step_3[8], step_3[10], step_3[36]) = (13, 3, 0);
        words(bytes, &step_3);
        bytes.extend_from_slice(&[0; 7]);
        words(bytes, &[0, 0, 0]);
        bytes.push(0);
        words(bytes, &[0.5f32.to_bits(), 0, 0, 1, 0x0100_0001, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0]);
        word(bytes, 11);
        bytes.extend_from_slice(&[0, 0]);
    }

    /// An object with no units, then an area.
    fn object_and_area(bytes: &mut Vec<u8>) {
        string(bytes, b"Army");
        word(bytes, 0);
        bytes.push(0);
        words(bytes, &[8, 0, 12, 0, 1, 5]);
        bytes.push(1);
        words(bytes, &[0; 15]);
        bytes.push(0);
        word(bytes, 13);
        word(bytes, 1);
        string(bytes, b"Camp");
        string(bytes, b"");
        let floats = [0.0f32, 0.0, 1.0, 2.0, 3.0, 4.0];
        floats.iter().for_each(|value| word(bytes, value.to_bits()));
        bytes.extend_from_slice(&[1, 0]);
        words(bytes, &[0, 0, 14]);
    }

    fn full() -> Vec<u8> {
        let mut bytes = Vec::new();
        word(&mut bytes, 1);
        trigger(&mut bytes);
        word(&mut bytes, 1);
        condition(&mut bytes);
        word(&mut bytes, 1);
        effect(&mut bytes);
        word(&mut bytes, 1);
        object_and_area(&mut bytes);
        words(&mut bytes, &[0, 0]);
        tail(&mut bytes, 1000.0);
        bytes
    }

    fn read_all(bytes: &[u8]) -> Result<(Summary<'_>, Vec<Record<'_>>), Error> {
        let mut records = Vec::new();
        let summary = read(bytes, 0, 231, &mut |record| records.push(record))?;
        Ok((summary, records))
    }

    /// A manager with no records reads to the end and reports only its tail.
    #[test]
    fn reads_an_empty_manager() {
        let bytes = empty();
        let (summary, records) = read_all(&bytes).unwrap();
        assert!(records.is_empty());
        assert_eq!((summary.triggers, summary.conditions, summary.areas), (0, 0, 0));
        assert_eq!(summary.ids_last, [1, 2, 3, 4, 5]);
        assert_eq!((summary.clock_ms, summary.pass_ms), (0.0, 500.0));
        assert_eq!((summary.texts[1], summary.texts[6]), (&b"hints"[..], &b"image"[..]));
        assert_eq!((summary.localization, summary.localization_2), (&b"scenario.lcl"[..], &[][..]));
    }

    /// One record of each kind comes back in file order, with the in-memory indices, the
    /// loader's adjustments (-1 to 0, stance clamped, player kind mapped) and every field.
    #[test]
    fn reads_one_record_of_each_kind() {
        let bytes = full();
        let (summary, records) = read_all(&bytes).unwrap();
        assert_eq!(records.len(), 5);
        assert_eq!(summary.clock_ms, 1000.0);
        let Record::Trigger(trigger) = &records[0] else { panic!("{:?}", records[0]) };
        assert_eq!((trigger.index, trigger.id, trigger.name), (0, 7, &b"Start"[..]));
        assert_eq!((trigger.active, trigger.cinematic, trigger.hold_seconds), (1, 1, 5));
        let conditions: Vec<_> = trigger.conditions.clone().collect();
        assert_eq!(conditions, [ConditionReference { not: 1, link: LINK_END, condition: 0 }]);
        let effects: Vec<_> = trigger.effects.clone().collect();
        assert_eq!(effects, [EffectReference { delay_seconds: 30, link: LINK_END, effect: 1 }]);
        let Record::Condition(condition) = &records[1] else { panic!("{:?}", records[1]) };
        assert_eq!((condition.index, condition.id, condition.kind), (1, 9, 4));
        assert_eq!((condition.players, condition.test_fired, condition.stance), (8, 1, 1));
        let Record::Effect(effect) = &records[2] else { panic!("{:?}", records[2]) };
        assert_eq!((effect.index, effect.id, effect.duration_seconds), (1, 11, 10));
        assert_eq!((effect.words.category, effect.words.player_kind), (3, 11));
        assert_eq!((effect.ai_fraction, effect.texts.sound), (0.5, &b"x"[..]));
        assert_eq!(effect.unit_ids.clone().collect::<Vec<_>>(), [0x0100_0001]);
        let Record::Object(object) = &records[3] else { panic!("{:?}", records[3]) };
        assert_eq!((object.index, object.id, object.owner_players), (1, 13, 8));
        assert_eq!((object.unit_type, object.count_max, object.dynamic), (12, 5, 1));
        let Record::Area(area) = &records[4] else { panic!("{:?}", records[4]) };
        assert_eq!((area.index, area.id, area.name), (2, 14, &b"Camp"[..]));
        assert_eq!([area.x_min, area.y_min, area.x_max, area.y_max], [1.0, 2.0, 3.0, 4.0]);
    }

    /// Writes back what `bytes` reads as, through [`write`].
    fn rewrite(bytes: &[u8]) -> Vec<u8> {
        let (summary, records) = read_all(bytes).unwrap();
        let (mut t, mut c, mut e, mut o, mut a, mut p) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut extra = Vec::new();
        for record in records {
            match record {
                Record::Trigger(x) => t.push(x),
                Record::Condition(x) => c.push(x),
                Record::Effect(x) => e.push(x),
                Record::Object(x) => o.push(x),
                Record::Area(x) => a.push(x),
                Record::Pending(x) => p.push(x),
                Record::Extra(x) => extra.push(x),
            }
        }
        let pools = Pools {
            triggers: &t,
            conditions: &c,
            effects: &e,
            objects: &o,
            areas: &a,
            pending: &p,
            extra: &extra,
        };
        let length = write::bytes(&pools, &summary).unwrap();
        let mut out = std::vec![0u8; index(length)];
        assert_eq!(write(&pools, &summary, &mut out).unwrap(), length, "as measured");
        assert_eq!(write(&pools, &summary, &mut out[..index(length) - 1]), Err(Error::OutputSmall));
        out
    }

    /// An empty manager and one with a record of each kind write back byte for byte, the
    /// clamped stance, the mapped player kind and the -1 reference included; references
    /// encoded from their values read back as those values.
    #[test]
    fn chunks_write_back_byte_for_byte() {
        for bytes in [empty(), full()] {
            assert_eq!(rewrite(&bytes), bytes);
        }
        let references = [
            ConditionReference { not: 1, link: LINK_AND, condition: 3 },
            ConditionReference { not: 0, link: LINK_END, condition: 4 },
        ];
        let mut space = std::vec![0u8; ConditionReferences::bytes_for(&references)];
        let encoded = ConditionReferences::encode(&references, &mut space);
        assert_eq!(encoded.collect::<Vec<_>>(), references);
        let effects = [EffectReference { delay_seconds: 2, link: LINK_OR, effect: 9 }];
        let mut space = std::vec![0u8; EffectReferences::bytes_for(&effects)];
        assert_eq!(EffectReferences::encode(&effects, &mut space).collect::<Vec<_>>(), effects);
        let mut space = [0u8; 8];
        assert_eq!(UnitIds::encode(&[7, 8], &mut space).collect::<Vec<_>>(), [7, 8]);
    }

    /// Every proper prefix of a valid chunk is an error, and so is a trailing byte.
    #[test]
    fn truncated_or_long_chunks_are_errors() {
        for bytes in [empty(), full()] {
            for length in 0..bytes.len() {
                assert!(read_all(&bytes[..length]).is_err(), "{length}");
            }
            let mut long = bytes.clone();
            long.push(0);
            assert_eq!(read_all(&long).err(), Some(Error::Malformed));
        }
    }

    /// Another version, an oversized count, a string without its NUL, and too many extra
    /// effects are all rejected.
    #[test]
    fn bad_input_is_rejected() {
        let bytes = empty();
        let wrong = read(&bytes, 0, 230, &mut |_| {});
        assert_eq!(wrong, Err(Error::UnsupportedVersion { major: 0, minor: 230 }));
        let mut many = empty();
        many[..4].copy_from_slice(&(RECORD_COUNT_MAX + 1).to_le_bytes());
        assert_eq!(read_all(&many).err(), Some(Error::Malformed));
        let mut extra = empty();
        extra[24..28].copy_from_slice(&(RECORD_COUNT_MAX + 1).to_le_bytes());
        assert_eq!(read_all(&extra).err(), Some(Error::Malformed));
        let mut unterminated = empty();
        let hints = 4 * 7 + 4 * 7 + 5 + 4 + 5;
        assert_eq!(unterminated[hints], 0);
        unterminated[hints] = b'!';
        assert_eq!(read_all(&unterminated).err(), Some(Error::Malformed));
    }

    /// An Exists condition that names no object is read and left out of the pool, as the
    /// original's loader drops it.
    #[test]
    fn an_exists_condition_without_an_object_is_dropped() {
        let mut dropped = full();
        // The condition's kind and object words follow the trigger and three empty strings.
        let mut prefix = Vec::new();
        word(&mut prefix, 1);
        trigger(&mut prefix);
        let kind_at = prefix.len() + 4 + (4 + 6) + 2 * (4 + 1);
        assert_eq!(dropped[kind_at], 4);
        dropped[kind_at] = 1;
        let bytes = full();
        let whole = read_all(&bytes).unwrap();
        let read = read_all(&dropped).unwrap();
        assert_eq!(read.0.conditions, whole.0.conditions - 1, "left out of the pool");
        assert_eq!(read.0.effects, whole.0.effects, "the rest as they were");
    }

    /// A saved game's extra effects read as their own records, in their own list, and write
    /// back the same bytes; messages encode as the reader frames them.
    #[test]
    fn extra_effects_and_messages_write_back() {
        let mut bytes = Vec::new();
        words(&mut bytes, &[0; 6]);
        word(&mut bytes, 2);
        effect(&mut bytes);
        effect(&mut bytes);
        tail(&mut bytes, 0.0);
        let (mut summary, records) = read_all(&bytes).unwrap();
        assert_eq!((summary.effects, summary.extra), (0, 2), "none in the pool");
        let extra: Vec<Effect<'_>> = records
            .into_iter()
            .map(|record| match record {
                Record::Extra(effect) => effect,
                other => panic!("{other:?}"),
            })
            .collect();
        let pools = Pools {
            triggers: &[],
            conditions: &[],
            effects: &[],
            objects: &[],
            areas: &[],
            pending: &[],
            extra: &extra,
        };
        let length = write::bytes(&pools, &summary).unwrap();
        let mut written = std::vec![0u8; index(length)];
        assert_eq!(write(&pools, &summary, &mut written).unwrap(), length);
        assert_eq!(written, bytes, "the same bytes");
        let message = DialogMessage {
            text: b"Hold the bridge",
            word_30: 7,
            text_18: b"voice",
            word_34: 8000,
            word_38: 9,
            word_2c: 1,
            flag_3c: 1,
        };
        let messages = [message, message];
        let mut framed = std::vec![0u8; DialogMessages::bytes_for(&messages)];
        summary.dialog = DialogMessages::encode(&messages, &mut framed);
        let length = write::bytes(&pools, &summary).unwrap();
        let mut written = std::vec![0u8; index(length)];
        assert_eq!(write(&pools, &summary, &mut written).unwrap(), length);
        let (read, _) = read_all(&written).unwrap();
        assert!(read.dialog.iter().eq(messages.iter().cloned()), "the messages as given");
    }
}
