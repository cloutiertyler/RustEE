//! Scenario triggers: the conditions a campaign watches and the effects it runs
//! (`EEScenarioManager`; `notes/triggers.md`, `notes/scenario-triggers-format.md`).
//!
//! Every 500 ms of game time a **pass** evaluates every trigger in list order and then runs the
//! delayed effects that have come due. A trigger whose conditions hold (combined left to right,
//! AND binding tighter than OR, short-circuited) fires: it queues its effects, each with its
//! delay, and turns itself off unless it loops. Effects never run inside the evaluation loop,
//! so flags an effect sets are seen from the next pass. These rules follow the original
//! exactly, draws from the synchronized generator included, because evaluation order decides
//! what a campaign does.
//!
//! Conditions, effects, objects (saved unit queries) and areas are shared pools that triggers
//! refer to by index, with the built-in entries the game seeds before the file's records, so
//! the file's indices work unchanged. All of it lives in storage the caller provides.
//!
//! Not every kind is simulated yet. Presentation (messages, camera, sounds, fades) is reported
//! as [`EventKind::Shown`] for a view to act on. Kinds whose meaning is not read yet are
//! reported as [`EventKind::Unsupported`] when they run, and counted at load in [`Report`];
//! a condition of such a kind is false. `notes/triggers.md` lists what remains.

mod ai;
mod cast_toward;
mod centre;
mod class_names;
mod class_stats;
mod compare;
pub(crate) mod conditions;
mod dialogs;
mod effects;
pub mod extra;
mod fields;
mod game_effects;
mod load;
mod objects;
pub(crate) mod placement;
pub(crate) use placement::tile_disk;
mod save;
mod stats;
pub(crate) mod to_area;
mod toward;
mod town_tiles;
mod types;
mod unported;
mod x87_stats;

pub use class_names::CLASS_NAMES_MAX;
pub use dialogs::{DIALOG_COUNT_MAX, Dialog, VOICE_EXTRA_MILLISECONDS};
pub use load::{Capacity, LoadError, Used, capacity};
pub use placement::{TILES_MAX, TOWN_TILES_MAX};
pub use unported::Unported;

use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};

/// How often triggers are evaluated, in game milliseconds (`DAT_008306dc`).
pub const PASS_MILLISECONDS: f32 = 500.0;
/// The most objects one membership test walks up through parents.
const CHAIN_DEPTH_MAX: usize = 8;
/// The most units one create effect makes, whatever count it draws.
const CREATE_COUNT_MAX: u32 = 1 << 16;

const _: () = assert!(PASS_MILLISECONDS > 0.0);

/// What follows a condition or effect reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    End,
    And,
    Or,
}

/// A run of entries in one of the reference or member arrays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub first: u32,
    pub count: u32,
}

impl Span {
    fn range(self) -> core::ops::Range<usize> {
        let end = self.first.checked_add(self.count).expect("spans are built within arrays");
        assert!(self.first <= end);
        let range = crate::map::index(self.first)..crate::map::index(end);
        assert_eq!(range.len(), crate::map::index(self.count));
        range
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    pub active: bool,
    pub looping: bool,
    pub fired: bool,
    /// Evaluated during cinematics, and its effects run during them.
    pub cinematic: bool,
    /// How long the conditions must hold before it fires; 0 fires at once.
    pub hold_seconds: u32,
    /// The clock when the conditions began to hold, rounded; 0 when not timing.
    pub hold_start_ms: u32,
    pub conditions: Span,
    pub effects: Span,
    /// Every condition it tests is simulated. A trigger testing something the port does not
    /// simulate yet stays dormant rather than firing on a wrong answer: a negated "unit
    /// destroyed" over an unsupported query would otherwise end the game.
    pub simulated: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConditionReference {
    pub not: bool,
    pub link: Link,
    pub condition: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffectReference {
    pub delay_seconds: u32,
    pub link: Link,
    pub effect: u32,
}

/// A condition, with the fields its kind reads (`EESMCondition`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Condition {
    /// 0 always, 1 object, 2 player attribute, 3 research, 4 trigger, 5 diplomacy, 6 game,
    /// 7 chat.
    pub kind: u32,
    pub object: u32,
    pub players: u32,
    pub attribute: u32,
    /// 0 `<`, 1 `<=`, 2 `==`, 3 `>=`, 4 `>`, unsigned.
    pub comparison: u32,
    pub value: u32,
    pub compare_players: bool,
    pub other_players: u32,
    /// The other players' attribute, compared with when `compare_players` (`+0x54`).
    pub other_attribute: u32,
    pub epoch_or_tech: u32,
    pub trigger: u32,
    pub test_active: bool,
    pub test_fired: bool,
    pub stance: u32,
    pub test_window: bool,
    pub window_start_seconds: u32,
    pub window_end_seconds: u32,
    pub test_hour: bool,
    /// The hour test's bound (`+0x74`): the hour must be at least this (`crate::day`).
    pub hour_bound: u32,
    pub test_difficulty: bool,
    pub difficulty: u32,
    /// Kind 7: the text the chat buffer must contain (`+0x2c`, `crate::chat`).
    pub chat: crate::chat::Needle,
}

/// An effect, with the fields its kind reads (`EESMEffect`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effect {
    /// A recorded class change's player (`+0x11c`) and class (`+0x150`, 0 in any other effect):
    /// [`extra`].
    pub class_owner: u32,
    pub class: u32,
    /// 0 none, 1 object, 2 player, 3 trigger, 4 media, 5 game, 6 AI.
    pub category: u32,
    /// The kind within the category.
    pub kind: u32,
    pub object: u32,
    /// Object kind 6: the area its units go to (`+0x164`; once read as a second object).
    pub to_area: u32,
    pub trigger: u32,
    pub players: u32,
    pub other_players: u32,
    pub owner_players: u32,
    pub media_players: u32,
    pub stance: u32,
    pub resource: u32,
    /// 0 set, 1 add, 2 subtract.
    pub resource_operation: u32,
    pub resource_amount: u32,
    pub tech_id: u32,
    /// Player kind 5: open and grant the tech, rather than take it away (`+0x191`,
    /// `crate::tech_triggers`).
    pub tech_grant: bool,
    /// Player kind 6: the civilization points given (`+0x16c`).
    pub civilization_points: u32,
    /// Game kind 2: the calamity (a `dbcalamity` index, 0 for a random one; `+0x128`); game
    /// kind 3: the graphic effect (a `dbgfxeffects` position).
    pub calamity: u32,
    /// Game kinds 2 and 3 (`EESMEffect::Execute` 005ad29b, `super::game_effects`): the area
    /// (`+0x12c`) and the object (`+0x130`) they act on, and whether they act at the area
    /// rather than on the object (`+0x192`).
    pub game_area: u32,
    pub game_object: u32,
    pub game_at_area: bool,
    /// Player kind 11: the object whose first unit a flare goes to (`+0x17c`), or, with
    /// `flare_at_area` (`+0x18f`), the area at whose centre it goes (`+0x178`).
    pub place_object: u32,
    pub place_area: u32,
    pub flare_at_area: bool,
    /// Object kinds 8 and 12 (`notes/trigger_object_effects.md` 1): the attribute (`+0x148`),
    /// its operation (`+0x108`: per unit 0 add, 1 subtract, else set), its value (`+0x14c`),
    /// and whether the value is a percentage (`+0x190`).
    pub attribute: u32,
    pub attribute_operation: u32,
    pub attribute_value: u32,
    pub attribute_percent: bool,
    /// Object kind 5 (`notes/trigger_object_effects.md` 3): the order (`+0x160`: 0 attack,
    /// 2 move, 5 garrison, others not ported) and the object whose units it goes toward
    /// (`+0x168`).
    pub order: u32,
    pub toward_object: u32,
    /// Object kind 7 (`notes/trigger_object_effects.md` 2): the behaviour (`+0x15c`): 0
    /// explore, 1 stop, 5 to 10 a stance (row `value − 5`); others not ported.
    pub behaviour: u32,
    /// AI kinds 4 and 6 (`notes/computer_players.md` 6): the toggle (`+0xec`), its value
    /// (`+0x188`), and the land favorite (`+0x114`); kind 6's sea favorite is `+0x118`
    /// (`ai_second`) and its air favorite `+0x158` (`object`).
    pub ai_toggle: u32,
    pub ai_on: bool,
    /// Game kind 6: the same byte `+0x188`, the weather's setting as stored
    /// (`crate::environment`).
    pub weather: u8,
    pub ai_land: u32,
    /// AI kind 5 (`notes/computer_players.md` 6.1): the attribute (`+0xe8`) and its values,
    /// the integers `+0x114` (`ai_land`) and `+0x118`, and the float `+0x110` as its bits.
    pub ai_variable: u32,
    pub ai_second: u32,
    pub ai_float_bits: u32,
    /// AI kinds 0 to 2 (`computer::scenario_ai`): the area (`+0x120`), the object (`+0x124`),
    /// the objects listed (`+0x4..+0xc`, the first four), and the flags: by area rather than
    /// object (`+0x189`), against an enemy (`+0x18a`, `TargetOwnerMatchesHostility_004706de`
    /// requires a hostile owner when set), favorites (`+0x18b`) and add (`+0x18c`).
    pub ai_area: u32,
    pub ai_object: u32,
    pub ai_objects: [u32; AI_OBJECTS_MAX],
    pub ai_object_count: u8,
    pub ai_by_area: bool,
    pub ai_attack: bool,
    pub ai_favorites: bool,
    pub ai_add: bool,
    /// Media kind 2: how long the message shows without a voice, in seconds (`+0x140`).
    pub message_seconds: u32,
    /// Game kind 4: the cinematic's speed setting (`+0x134`), the game speed
    /// `0.1 × setting + 0.1` while the cinematic plays ([`cinematic_speed`]).
    pub speed_setting: u32,
    /// Game kind 1: whether the day cycles, when not 0 (`+0x138`).
    pub cycle_setting: u32,
    /// Media kind 2: the length of the message's voice, which the caller measures
    /// ([`Triggers::set_voice_milliseconds`]); `None` when it has none.
    pub voice_milliseconds: Option<u32>,
}

/// The objects an AI effect's list keeps (port-only bound: the campaigns list one at most).
pub const AI_OBJECTS_MAX: usize = 4;

/// A saved unit query (`EESMObject`; `notes/triggers.md` 5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Object {
    pub owner_players: u32,
    pub type_filter: u32,
    pub unit_type: u32,
    pub parent: u32,
    pub count_min: u32,
    pub count_max: u32,
    /// Queried afresh every time rather than frozen at the first match.
    pub dynamic: bool,
    /// The membership is fixed: `members` holds its unit ids, and only deaths change it.
    pub frozen: bool,
    pub members: Span,
    /// The room kept at `members` for a dynamic object's last listing, for one an AI effect aims
    /// by (`Triggers::reserve_listings`); 0 for any other, whose listing nobody reads.
    pub listing_room: u32,
    /// 0 none, 1 in the area, 2 not in it.
    pub area_test: u32,
    pub area: u32,
    /// The attribute range test (`+0x70`): 0 none, 1 the unit's attribute within
    /// `attribute_low..=attribute_high`, any other outside it, compared signed. The attribute
    /// is an id of `FUN_005b6fa0` (`+0x4c`), read as a percentage of its maximum when
    /// `attribute_percent` (`+0x82`).
    pub attribute_test: u32,
    pub attribute: u32,
    pub attribute_low: i32,
    pub attribute_high: i32,
    pub attribute_percent: bool,
    /// The selection test (`+0x7c`): 0 none, 1 every player of `test_players` (`+0x60`) has the
    /// unit selected, any other none of them has.
    pub selection_test: u32,
    pub test_players: u32,
    /// The proximity test (`+0x6c`): 0 none, 1 near a unit `proximity_object` (`+0x44`) lists,
    /// any other near none; near is `proximity_mode` (`+0x40`): 0 within that unit's line of
    /// sight, 1 within its weapon's range, 2 within 2 tiles squared of it (`FUN_005b599a`).
    pub proximity_test: u32,
    pub proximity_mode: u32,
    pub proximity_object: u32,
    /// The action test (`+0x78`): 0 none, 1 the unit's current action (its body's `+0x1e8`
    /// action id) is `action` (`+0x5c`), any other it is not. The format notes call it the goal
    /// test. An `action` of 6001 to 6004 (dying and decaying) also lets the dead be candidates,
    /// whatever the test (`crate::death` keeps their bodies in those actions).
    pub action_test: u32,
    pub action: u32,
    /// The visibility test (`+0x74`): 0 none, 1 every player of `test_players` sees the unit,
    /// any other none of them does (`IsUnitVisibleToPlayer_00631b64`; `notes/triggers.md` 5).
    pub visibility_test: u32,
}

/// An area: a rectangle of tiles, or a region around an anchor (`EESMArea`): kind 1 the land
/// or water area holding the anchor, kind 2 the towns there, which stand on their rectangle
/// here. Its tests and tiles are in `placement`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    /// Its own id in the file (`+0x64`), by which its rectangle area is found
    /// (`crate::rectangle_areas`).
    pub id: u32,
    pub x_min: i32,
    pub y_min: i32,
    pub x_max: i32,
    pub y_max: i32,
    pub anchor_x: i32,
    pub anchor_y: i32,
    /// 0 rectangle, 1 region containing the anchor, 2 player-owned region at it.
    pub kind: u32,
    /// `GetTiles`'s kept list (005aa1e1, `+0x44` and `+0x60`; `placement`): the physics tick
    /// of its last use.
    pub listed_tick: u32,
    /// How many times a rectangle's list was built: each build appends the rectangle again.
    pub listings: u32,
    /// A town area's kept list, in the town tiles storage (`Storage::town_tiles`).
    pub kept: Span,
    /// `GetCenterTile`'s centre (`+0x54`, `+0x58`), kept for good once asked (`centre`).
    pub centre: Option<(i32, i32)>,
}

/// A queued effect and the clock at which it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pending {
    pub effect: u32,
    pub due_ms: u32,
    /// May run during a cinematic.
    pub cinematic: bool,
    /// Run in the pass walking the queue now, and left after it (the entry's byte `+9`); only
    /// set inside a pass.
    pub done: bool,
}

/// How a player's game has ended, by trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    Playing,
    Won,
    Lost,
}

/// Something an effect did that the simulation leaves to others to show, or could not do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// The effect, by pool index; its texts and sounds are in the scenario.
    pub effect: u32,
    /// The players it concerns, a bit each; 0 when the effect names none.
    pub players: u32,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// For the view: a message, camera move, sound, fade, flare, name or text.
    Shown,
    Won,
    Lost,
    /// A kind the port does not simulate yet.
    Unsupported,
}

/// What a scenario uses that is not simulated yet, counted at load, and capacity shortfalls
/// met while running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Triggers left dormant because they test something not simulated.
    pub triggers_dormant: u32,
    pub conditions_unsupported: u32,
    pub effects_unsupported: u32,
    pub objects_unsupported: u32,
    /// Memberships that could not be frozen because member storage was full. This and the four
    /// counts after it stay 0 now, for past any of those stores the game stops; a save made
    /// before holds what it counted.
    pub members_full: u32,
    /// Effects not queued because the queue was full.
    pub pending_full: u32,
    /// Messages not queued because the dialog queue was full.
    pub dialogs_full: u32,
    /// Placements whose list of tiles outgrew the tile storage, and were cut short.
    pub tiles_full: u32,
    /// Copies of effects not kept because their storage was full ([`extra`]): with any, no saved
    /// game of the original's can be written.
    pub extras_full: u32,
}

/// Storage the caller provides, at least as large as [`capacity`] says (members and pending
/// with room to grow, scratch large enough for an object's units).
#[derive(Debug)]
pub struct Storage<'a> {
    pub triggers: &'a mut [Trigger],
    pub condition_references: &'a mut [ConditionReference],
    pub effect_references: &'a mut [EffectReference],
    pub conditions: &'a mut [Condition],
    pub effects: &'a mut [Effect],
    pub objects: &'a mut [Object],
    pub areas: &'a mut [Area],
    pub members: &'a mut [u32],
    pub pending: &'a mut [Pending],
    /// Unit positions an object resolves to.
    pub scratch: &'a mut [u32],
    /// Unit positions the object a proximity test names resolves to, in the middle of another
    /// object's query; as large as `scratch`.
    pub nearby: &'a mut [u32],
    /// The positions a proximity test's object lists when it is itself resolved for another
    /// object's proximity test; as large as `scratch`.
    pub deeper: &'a mut [u32],
    /// Tiles a placement lists (`PickTargetPoint_005b65a5`), `x | y << 16`; [`TILES_MAX`]
    /// holds any map's.
    pub tiles: &'a mut [u32],
    /// The town areas' kept lists (`Area::kept`), packed as `tiles`; [`TOWN_TILES_MAX`] is
    /// plenty.
    pub town_tiles: &'a mut [u32],
    /// The classes effects have named (`class_names`); [`CLASS_NAMES_MAX`] holds any.
    pub names: &'a mut [ClassName],
    /// The copies kept for a saved game ([`extra`]), [`extra::EXTRAS_MAX`] at least.
    pub extras: &'a mut [extra::Extra],
    /// The messages for the person that wait their turn; at least [`DIALOG_COUNT_MAX`].
    pub dialogs: &'a mut [Dialog],
}

/// A player's class an effect named: the effect holds the name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassName {
    pub owner: u8,
    pub class: u16,
    pub effect: u32,
}

/// What the scenario does not say: who plays, and how hard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// A bit per human player; the others present, but the world, are computers.
    pub humans: u32,
    /// The game's difficulty, as game conditions compare it.
    pub difficulty: u32,
}

/// Players a player spec names (`FUN_005a23f6`): a bit each, the order the spec lists them in
/// (ascending, but shuffled for specs 1 and 2), and whether a test over them passes for any of
/// them rather than all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Players {
    mask: u32,
    order: [u8; PLAYER_COUNT_MAX],
    any: bool,
}

impl Players {
    fn iter(self) -> impl Iterator<Item = u8> {
        assert!(self.mask >> PLAYER_COUNT_MAX == 0);
        assert!(!self.any || self.mask & 1 == 0, "any-specs never name the world");
        self.order.into_iter().take(crate::map::index(self.mask.count_ones()))
    }

    /// Whether `test` passes for the players: for any, or for all of at least one.
    fn test(self, mut test: impl FnMut(u8) -> bool) -> bool {
        let passed = if self.any { self.iter().any(&mut test) } else { self.iter().all(&mut test) };
        // Tests over nobody fail.
        assert!(self.mask != 0 || !self.any || !passed);
        let result = passed && self.mask != 0;
        assert!(!result || self.mask != 0);
        result
    }
}

/// Whether a player spec stands for its whole list (conditions and objects) or for one player
/// drawn from it (effects): the third argument of `FUN_005a23f6`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Every,
    One,
}

/// The players in `mask` after the shuffle `FUN_005a23f6` gives specs 1 and 2
/// (`FUN_0047956d`: each position from the second swaps with a drawn one at or before it), the
/// entries past them 0; no draws for an empty list.
fn shuffled(mask: u32, world: &mut World<'_>) -> [u8; PLAYER_COUNT_MAX] {
    let mut list = ascending(mask);
    for at in 1..mask.count_ones() {
        let drawn = world.random_below(at + 1);
        list.swap(crate::map::index(at), crate::map::index(drawn));
    }
    assert!(mask == 0 || mask >> list[0] & 1 == 1, "the pick is on the list");
    list
}

/// The players of `mask`, lowest first, the entries past them 0.
fn ascending(mask: u32) -> [u8; PLAYER_COUNT_MAX] {
    assert!(mask >> PLAYER_COUNT_MAX == 0, "player slots");
    let mut list = [0u8; PLAYER_COUNT_MAX];
    let mut length = 0usize;
    for player in (0u8..17).filter(|p| mask >> p & 1 == 1) {
        list[length] = player;
        length += 1;
    }
    assert_eq!(length, crate::map::index(mask.count_ones()), "each bit once");
    list
}

#[derive(Debug)]
pub struct Triggers<'a> {
    storage: Storage<'a>,
    triggers: u32,
    members_used: u32,
    /// The town tiles storage's words in use: the town areas' kept lists, end to end.
    town_tiles_used: u32,
    /// The named classes in use, in the order first named.
    names: u32,
    /// The copies kept for a saved game, and whether a saved game's are being run again, when
    /// none is kept (`+0x234`).
    extras: u32,
    reapplying: bool,
    pending: u32,
    clock_ms: f32,
    pass_ms: f32,
    cinematic: bool,
    /// When the cinematic began and whether it is ending (`EndCinematic`'s `+0x218`, `+0x238`).
    scene: Scene,
    setup: Setup,
    outcomes: [Outcome; PLAYER_COUNT_MAX],
    report: Report,
    /// The messages for the person, waiting and showing (`dialogs`).
    dialogs: dialogs::Dialogs,
}

/// How long an ended cinematic stays on while its band opens again: three seconds
/// (`EndCinematic` posts 0x509 with 3000 ms; `UpdateTriggers` clears the flag once the band is
/// open, `FUN_005a1c33`), and what it adds to the delays it shifts.
pub const CINEMATIC_ENDING_MILLISECONDS: f32 = 3000.0;
const _: () = assert!(CINEMATIC_ENDING_MILLISECONDS > 0.0);

/// A cinematic's own clock (`EEScenarioManager` `+0x218` and `+0x238`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scene {
    /// The scenario clock when the cinematic began.
    pub start_ms: f32,
    /// The clock when it was ended, while its band opens; the flag clears
    /// [`CINEMATIC_ENDING_MILLISECONDS`] later **[the port's: the original waits on the band
    /// itself, which opens over three seconds of real time, as cinematic time runs]**.
    pub ending_ms: Option<f32>,
    /// An end asked for by an effect inside a pass, applied once the pass's queue is walked.
    pub end_asked: bool,
    /// The game speed to put back when the cinematic is over (`DAT_00918e70`): the world's
    /// speed as the cinematic began (`StartCinematic` 005a1cda), which
    /// `FinishCinematic_005a1c33` restores once the band is open. 1 before any.
    pub restore_speed: f32,
}

impl Default for Scene {
    fn default() -> Scene {
        let scene = Scene { start_ms: 0.0, ending_ms: None, end_asked: false, restore_speed: 1.0 };
        assert!(scene.restore_speed > 0.0, "a speed divides");
        assert!(scene.ending_ms.is_none());
        scene
    }
}

/// The game speed a Start Cinematic's setting gives: `(float)setting * 0.1f + 0.1f` on the
/// x87 stack, stored (`EESMEffect::Execute` 005ad29b, game kind 4, `DAT_008254f0` = 0.1f);
/// the editor shows it as `(setting + 1) × 0.1` (`EESETSETGameStartCinematic::WriteControls`
/// 00575df4). The campaigns use 0 to 15 (0.1 to 1.6), 9 (1.0) most.
pub fn cinematic_speed(setting: u32) -> f32 {
    let tenth = 0.1f32;
    let speed = (X87::load_double(f64::from(setting)) * tenth + tenth).store();
    assert!(speed >= tenth, "at least a tenth");
    assert!(speed.is_finite());
    speed
}

impl Triggers<'_> {
    /// Advances the trigger clock one tick, after the world's own step, and runs a pass when
    /// 500 ms have gathered (`FUN_005a1ed2`).
    pub fn step(&mut self, world: &mut World<'_>, events: &mut dyn FnMut(Event)) {
        assert!(self.pass_ms >= 0.0 && self.clock_ms >= 0.0);
        // The trigger pass is the tick's own (`crate::participants`).
        if world.asked() != crate::participants::Asked::Pass {
            return;
        }
        // A player taken out in the last tick's victory check ended any cinematic there
        // (`MarkPlayerOut_0052e2b7` calls `EndCinematic` 005a18d0); nothing has moved the
        // trigger clock since, so ending it now gives the same length and shifts.
        if world.take_cinematic_end() {
            self.end_cinematic(world);
        }
        self.step_dialogs();
        // A cinematic's time is a tick's game time over the game speed (`DAT_009183c0`, which
        // Start Cinematic set), so it keeps to real time (`UpdateTriggers` 005a1ed2).
        // The tick's game time is the step's seconds times 1000.0 on the stack, stored
        // (`local_c`): 50 ms at the standard step, 75 at speed 1.5, so passes every 7 ticks.
        let tick_ms = (X87::load(world.time_step().seconds) * 1000.0).store();
        let step_ms = if self.cinematic { tick_ms / world.speed() } else { tick_ms };
        self.clock_ms += step_ms;
        self.pass_ms += step_ms;
        self.pass(world, events);
        // Every call, pass or not: an ended cinematic is over once its band is open.
        if let Some(ending_ms) = self.scene.ending_ms {
            if self.clock_ms - ending_ms >= CINEMATIC_ENDING_MILLISECONDS {
                (self.cinematic, self.scene.ending_ms) = (false, None);
                world.cinematic = false;
                // `FinishCinematic_005a1c33`: the speed from before the cinematic, through the
                // speed's listener, so the next tick's step is the game's own again.
                world.set_speed(self.scene.restore_speed);
            }
        }
        // The units replaced this tick are replaced in the objects' lists too. The original does
        // it at the tick's end (`ReplaceUnitEverywhere_00546f84` → `EEScenarioManager::
        // ReplaceUnit` 005a2fd4); nothing reads the lists between this step and that end.
        let swaps = world.queued_unit_swaps();
        if !swaps.is_empty() {
            #[allow(clippy::large_stack_arrays, reason = "32 KB, no allocation")]
            let mut pairs = [(0u32, 0u32); crate::unit_swaps::SWAPS_MAX];
            pairs[..swaps.len()].copy_from_slice(swaps);
            self.replace_units(&pairs[..swaps.len()]);
        }
        assert!(self.scene.ending_ms.is_none() || self.cinematic, "only a cinematic ends");
        assert!(!self.scene.end_asked, "an asked end is applied within its pass");
    }

    /// `EEScenarioManager::ReplaceUnit` (005a2fd4) for each pair in order: every object, in
    /// pool order, puts the new unit's id wherever its list holds the old one's
    /// (`EESMObject` slot 6, 005b7e32, read from the disassembly: the whole list, every match).
    /// The port's stored lists are the frozen memberships, and the last listing of a dynamic
    /// object an AI effect aims by (`Object::listing_room`), the only one read.
    pub fn replace_units(&mut self, pairs: &[(u32, u32)]) {
        let mut replaced = 0u32;
        for &(old, new) in pairs {
            assert_ne!(old, new, "a replacement is another unit");
            for object in 0..self.storage.objects.len() {
                let span = self.storage.objects[object].members;
                for id in &mut self.storage.members[span.range()] {
                    if *id == old {
                        *id = new;
                        replaced += 1;
                    }
                }
            }
        }
        assert!(replaced as usize <= pairs.len() * self.storage.members.len(), "bounded");
    }

    /// Runs a pass when 500 ms have gathered. The original also asks for a human (slot 29)
    /// still in the game (`+0x467` clear) among the players from slot 0 (005a1ed2), and the
    /// world's own player always is one: an `EEHumanPlayer` (005261a3) nothing marks out. So the
    /// passes go on once every seat has won or lost, which shows only while an ending
    /// cinematic holds back the victory check that then ends the game.
    fn pass(&mut self, world: &mut World<'_>, events: &mut dyn FnMut(Event)) {
        assert!(world.is_human(0) && !world.out(0), "the world's player keeps the passes going");
        if self.pass_ms < PASS_MILLISECONDS {
            return;
        }
        assert!(!self.scene.end_asked, "nothing asked before the pass");
        for trigger in 0..self.triggers {
            self.evaluate(trigger, world);
        }
        self.run_due(world, events);
        if self.scene.end_asked {
            assert!(self.cinematic, "an end asked of a cinematic");
            self.scene.end_asked = false;
            self.end_cinematic(world);
        }
        // The chat typed since the last pass is forgotten (`notes/triggers.md` 2.2, 4).
        world.clear_chat();
        // Reset, not decremented: passes are at least 500 ms apart, quantized to ticks.
        self.pass_ms = 0.0;
        assert!(self.pending <= u32::try_from(self.storage.pending.len()).unwrap_or(u32::MAX));
        assert!(self.scene.ending_ms.is_none() || self.cinematic, "only a cinematic ends");
    }

    /// Evaluates one trigger and, if it fires, queues its effects (`FUN_005b93b0`).
    fn evaluate(&mut self, index: u32, world: &mut World<'_>) {
        let trigger = self.storage.triggers[crate::map::index(index)];
        if !trigger.active || !trigger.simulated || (self.cinematic && !trigger.cinematic) {
            return;
        }
        let holds = self.combine(trigger.conditions, world);
        let clock = self.clock_ms;
        let state = &mut self.storage.triggers[crate::map::index(index)];
        if !holds {
            state.hold_start_ms = 0;
            return;
        }
        if state.hold_seconds > 0 {
            if state.hold_start_ms == 0 {
                // `fld clock; call _ftol` (005b949c): truncated.
                state.hold_start_ms = u32::try_from(X87::load(clock).truncate()).unwrap_or(0);
                return;
            }
            // `(clock − (float)start) × 0.001f < (float)seconds` on the stack, unrounded
            // (005b93b0): the difference and the product of two `f32`s are exact in `f64`.
            let held = f64::from(clock) - f64::from(state.hold_start_ms);
            let held_seconds = held * f64::from(0.001f32);
            if held_seconds < f64::from(state.hold_seconds) {
                return;
            }
        }
        state.fired = true;
        state.hold_start_ms = 0;
        if !state.looping {
            state.active = false;
        }
        assert!(state.fired);
        assert_eq!(state.active, state.looping, "only looping triggers stay on after firing");
        self.queue(trigger.effects, trigger.cinematic, world);
    }

    /// Combines a trigger's conditions: a sum of products, short-circuited, so conditions
    /// after the deciding one are not evaluated and draw nothing.
    fn combine(&mut self, span: Span, world: &mut World<'_>) -> bool {
        assert!(span.range().end <= self.storage.condition_references.len());
        let mut at = 0;
        let mut value = false;
        for _ in 0..span.count {
            if at >= span.count {
                break;
            }
            let reference = self.storage.condition_references[crate::map::index(span.first + at)];
            value = self.condition(reference.condition, world) != reference.not;
            match reference.link {
                Link::End => return value,
                Link::Or if value => return true,
                Link::Or => at += 1,
                Link::And if value => at += 1,
                Link::And => {
                    // A false product: resume after the next OR, or fail if there is none.
                    // The original's scan (005b93b0) looks only for an OR, past any END.
                    let rest = span.first + at + 1..span.first + span.count;
                    let references = &self.storage.condition_references;
                    let next =
                        rest.clone().find(|j| references[crate::map::index(*j)].link == Link::Or);
                    match next {
                        Some(j) => at = j - span.first + 1,
                        None => return false,
                    }
                }
            }
        }
        assert!(at >= span.count || span.count == 0);
        value
    }

    /// Queues a fired trigger's effects. With OR links, one group is drawn and only it runs.
    fn queue(&mut self, span: Span, cinematic: bool, world: &mut World<'_>) {
        let references = &self.storage.effect_references[span.range()];
        let groups = u32::try_from(references.iter().filter(|r| r.link == Link::Or).count())
            .expect("bounded by the references");
        let chosen = (groups > 0).then(|| world.random_below(groups + 1));
        let mut group = 0;
        for at in span.range() {
            let reference = self.storage.effect_references[at];
            if chosen.is_none_or(|chosen| chosen == group) {
                // `fild qword delay; fmul 1000.0; fadd clock; call _ftol` (005b954b): the sum
                // on the stack, truncated.
                let due = X87::load_double(f64::from(reference.delay_seconds)) * 1000.0f32
                    + self.clock_ms;
                let due_ms = u32::try_from(due.truncate()).unwrap_or(0);
                self.push(Pending { effect: reference.effect, due_ms, cinematic, done: false });
            }
            if reference.link == Link::Or {
                group += 1;
            }
        }
        assert!(group == groups);
        assert!(chosen.is_none_or(|chosen| chosen <= groups), "a drawn group exists");
    }

    /// Queues an effect in order of its due time, after those due no later: the original
    /// pushes it and stable-sorts the queue by the due milliseconds, unsigned
    /// (`QueueEffect` → `SortPendingEffects_005a5bba` → `InsertionSortPendingEffects_005a8051`),
    /// so effects falling due in one pass run soonest first, and in queuing order among equals.
    fn push(&mut self, pending: Pending) {
        let count = crate::map::index(self.pending);
        crate::room::place("effects waiting", count, self.storage.pending.len());
        let queue = &mut self.storage.pending[..=count];
        let at = queue[..count].partition_point(|p| p.due_ms <= pending.due_ms);
        queue[at..].rotate_right(1);
        queue[at] = pending;
        self.pending += 1;
        assert!(crate::map::index(self.pending) <= self.storage.pending.len());
        assert_eq!(self.storage.pending[at], pending);
        let queue = &self.storage.pending[..crate::map::index(self.pending)];
        assert!(at == 0 || queue[at - 1].due_ms <= pending.due_ms, "after those due no later");
    }

    /// Runs the queued effects that are due, in queue order, keeping the rest in order.
    /// During a cinematic only those queued by cinematic triggers run.
    /// An entry is marked done before its effect runs, and the done entries leave the queue
    /// after the walk, as the original removes them walking backwards; an effect may clear
    /// its own entry's mark to stay queued (End Cinematic waiting on messages).
    fn run_due(&mut self, world: &mut World<'_>, events: &mut dyn FnMut(Event)) {
        let count = self.pending;
        for at in 0..count {
            let pending = self.storage.pending[crate::map::index(at)];
            assert!(!pending.done, "nothing is done before its walk");
            let exists = crate::map::index(pending.effect) < self.storage.effects.len();
            let due =
                pending.due_ms as f32 <= self.clock_ms && (!self.cinematic || pending.cinematic);
            // Once an end is asked in this walk, the cinematic's own entries are done
            // (`EndCinematic` marks them so); they are dropped after it.
            if self.scene.end_asked && pending.cinematic {
                self.storage.pending[crate::map::index(at)].done = true;
            } else if due && exists {
                self.storage.pending[crate::map::index(at)].done = true;
                self.execute(pending.effect, pending.cinematic, world, events);
            }
        }
        let mut kept = 0;
        for at in 0..count {
            let pending = self.storage.pending[crate::map::index(at)];
            if !pending.done {
                self.storage.pending[crate::map::index(kept)] = pending;
                kept += 1;
            }
        }
        assert!(kept <= count);
        assert_eq!(self.pending, count, "effects never queue effects");
        self.pending = kept;
    }

    /// Keeps a queued effect for the next pass (`SetPendingEffectFlag_005a437b` with 0): the
    /// first entry of `effect` marked done in this walk is unmarked.
    fn keep_queued(&mut self, effect: u32) {
        let count = crate::map::index(self.pending);
        let found = self.storage.pending[..count].iter().position(|p| p.effect == effect && p.done);
        if let Some(at) = found {
            self.storage.pending[at].done = false;
        }
        assert!(found.is_some(), "an effect running from the queue has its entry");
        assert!(found.is_none_or(|at| at < count), "within the queue");
    }

    /// The players a spec names (`FUN_005a23f6`): 0 the world, 1 every human, 2 every
    /// computer, 3 any human, 4 any computer, 5 every player, 6 every player but the world,
    /// `6 + p` player `p` (7 is player 1: "P1 Any Grigor" is spec 7). Effects ask for
    /// [`Pick::One`]: specs 1, 2, 5 and 6 then name one player drawn from that list. The draws
    /// happen whatever is asked: specs 1 and 2 shuffle their list (one draw per player after
    /// the first), and 5 and 6 draw one player. The players are those in use
    /// (`DAT_009183cc`): a file's world keeps seventeen slots, and one nobody plays is in no
    /// list and no draw.
    fn players(&self, spec: u32, world: &mut World<'_>, pick: Pick) -> Players {
        let present = (0..world.players_in_use()).fold(0u32, |m, p| m | 1 << p);
        let humans = self.setup.humans & present & !1;
        let computers = present & !self.setup.humans & !1;
        let count = u32::from(world.players_in_use());
        let one = |player: u32| if player < 17 { present & 1 << player } else { 0 };
        // The list specs 1 and 2 shuffle; the others stay ascending.
        let mut order = None;
        let mut first = |mask: u32, world: &mut World<'_>| {
            let list = shuffled(mask, world);
            order = Some(list);
            (mask != 0).then(|| 1u32 << list[0])
        };
        let (every, drawn, any) = match spec {
            0 => (one(0), None, false),
            1 => (humans, first(humans, world), false),
            2 => (computers, first(computers, world), false),
            3 => (humans, None, true),
            4 => (computers, None, true),
            5 => (present, Some(one(world.random_below(count))), false),
            6 if count > 1 => (present & !1, Some(one(world.random_integer(1, count - 1))), false),
            6 => (0, None, false),
            _ => (one(spec - 6), None, false),
        };
        let mask = match (pick, drawn) {
            (Pick::One, Some(drawn)) => drawn,
            _ => every,
        };
        assert!(mask & !present == 0, "specs name players in the game");
        assert!(!any || matches!(spec, 3 | 4), "only specs 3 and 4 mean any");
        assert!(mask & !every == 0, "a pick comes from the list");
        let order = order.filter(|_| mask == every).unwrap_or_else(|| ascending(mask));
        Players { mask, order, any }
    }

    /// The scenario clock, in milliseconds.
    /// How long since the last pass, in milliseconds (`+0x214`).
    pub fn pass_ms(&self) -> f32 {
        assert!(self.pass_ms >= 0.0, "the pass clock only counts up from zero");
        assert!(self.pass_ms.is_finite(), "a time");
        self.pass_ms
    }

    /// The effects waiting for their time, in the queue's order.
    pub fn queued(&self) -> &[Pending] {
        let queued = &self.storage.pending[..crate::map::index(self.pending)];
        assert_eq!(queued.len(), crate::map::index(self.pending), "the entries in use");
        assert!(queued.len() <= self.storage.pending.len(), "within the storage");
        queued
    }

    pub fn clock_ms(&self) -> f32 {
        assert!(self.clock_ms >= 0.0);
        assert!(self.clock_ms.is_finite());
        self.clock_ms
    }

    pub fn trigger(&self, index: u32) -> Option<&Trigger> {
        assert!(self.triggers <= u32::try_from(self.storage.triggers.len()).unwrap_or(u32::MAX));
        let found =
            self.storage.triggers[..crate::map::index(self.triggers)].get(crate::map::index(index));
        assert!(found.is_some() == (index < self.triggers));
        found
    }

    pub fn outcome(&self, player: u8) -> Outcome {
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        let outcome = self.outcomes[usize::from(player)];
        assert!(player != 0 || outcome == Outcome::Playing, "the world neither wins nor loses");
        outcome
    }

    /// Whether a cinematic is playing.
    pub fn cinematic(&self) -> bool {
        assert!(self.pass_ms >= 0.0, "the pass clock only counts up from zero");
        assert!(self.clock_ms >= 0.0);
        self.cinematic
    }

    /// The game speed the cinematic playing will put back once its band is open
    /// (`DAT_00918e70`); None outside one.
    pub fn restore_speed(&self) -> Option<f32> {
        let speed = self.cinematic.then_some(self.scene.restore_speed);
        assert!(speed.is_none_or(|s| s > 0.0 && s.is_finite()), "a speed");
        assert!(speed.is_some() == self.cinematic);
        speed
    }

    /// Whether the cinematic playing has been ended and is waiting for its band to open: the
    /// view shows normal play coming back, while triggers still run as in a cinematic.
    pub fn cinematic_ending(&self) -> bool {
        let ending = self.scene.ending_ms.is_some();
        assert!(!ending || self.cinematic, "only a cinematic ends");
        assert!(self.scene.ending_ms.is_none_or(|e| e <= self.clock_ms), "ended by now");
        ending
    }

    /// Starts a cinematic (game kind 4, `EEScenarioManager::StartCinematic` 005a1cda): only
    /// when none is on, an ending one included, and it notes the clock and the game speed to
    /// put back (`_DAT_00918e70 = DAT_009183c0`).
    pub(crate) fn start_cinematic(&mut self, world: &mut World<'_>) {
        if !self.cinematic {
            self.cinematic = true;
            world.cinematic = true;
            let restore_speed = world.speed();
            self.scene = Scene { start_ms: self.clock_ms, restore_speed, ..Scene::default() };
            // Every player but the world unselects all (`EEPlayer::UnselectAll`, players 1 on).
            world.unselect_all();
            // The label is hidden and the messages not for the cinematic dropped.
            self.drop_dialogs(false);
        }
        assert!(self.cinematic, "a cinematic is on");
        assert!(self.scene.start_ms <= self.clock_ms, "begun by now");
    }

    /// Ends the cinematic playing, as game kind 5 and the person's skip do
    /// (`EEScenarioManager::EndCinematic` 005a18d0, reached by the effect and by
    /// `EEMEndCinematic`, which Escape sends in the cinematic's keyboard mode): the effects
    /// still queued by cinematic triggers are dropped; the others, and the hold timers of
    /// triggers not run in cinematics, are put off by the cinematic's length plus three
    /// seconds; the flag stays on while the band opens. Nothing when no cinematic is on or
    /// one is already ending.
    pub fn end_cinematic(&mut self, world: &mut World<'_>) {
        if !self.cinematic || self.scene.ending_ms.is_some() {
            return;
        }
        // Stored as `f32` (005a18ee), then `_ftol` (005a197c): truncated.
        let length = X87::load((self.clock_ms - self.scene.start_ms).clamp(0.0, 2.0e9)).truncate();
        let shift = u32::try_from(length).unwrap_or(0).saturating_add(3000);
        // The wonders' stamps move by the length alone (`EEPlayer::ShiftUnitTimestamps_00554932`,
        // every player), so a cinematic does not count toward holding them.
        world.shift_wonders(u32::try_from(length).unwrap_or(0));
        let count = crate::map::index(self.pending);
        let mut kept = 0;
        for at in 0..count {
            let mut pending = self.storage.pending[at];
            if !pending.cinematic {
                pending.due_ms = pending.due_ms.saturating_add(shift);
                self.storage.pending[kept] = pending;
                kept += 1;
            }
        }
        self.pending = u32::try_from(kept).expect("fewer than were queued");
        // Every trigger with a hold timer that does not run in cinematics, timing or not,
        // as the original adds to the stored start whatever it is.
        for trigger in &mut self.storage.triggers[..crate::map::index(self.triggers)] {
            if !trigger.cinematic && trigger.hold_seconds != 0 {
                trigger.hold_start_ms = trigger.hold_start_ms.saturating_add(shift);
            }
        }
        // The speed stays the cinematic's until the band is open (`FinishCinematic_005a1c33`
        // puts the game's own back).
        self.scene = Scene { start_ms: 0.0, ending_ms: Some(self.clock_ms), ..self.scene };
        self.scene.end_asked = false;
        // The label is hidden and the cinematic's own messages dropped.
        self.drop_dialogs(true);
        assert!(self.cinematic && self.cinematic_ending(), "on while its band opens");
        assert!(kept <= count, "only dropped");
        assert!(shift >= 3000, "at least the band's three seconds");
        let left = &self.storage.pending[..kept];
        assert!(left.iter().all(|p| !p.cinematic), "none of the cinematic's effects is left");
    }

    pub fn report(&self) -> Report {
        assert!(self.members_used <= u32::try_from(self.storage.members.len()).unwrap_or(0));
        assert!(self.report.triggers_dormant <= self.triggers);
        self.report
    }

    /// Continues an FNV-1a `hash` over the trigger state: what lockstep peers compare along
    /// with the world's checksum.
    pub fn hash(&self, mut hash: u64) -> u64 {
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        write(&self.clock_ms.to_bits().to_le_bytes());
        write(&self.pass_ms.to_bits().to_le_bytes());
        write(&[u8::from(self.cinematic)]);
        write(&self.scene.start_ms.to_bits().to_le_bytes());
        write(&self.scene.ending_ms.map_or(u32::MAX, f32::to_bits).to_le_bytes());
        write(&self.scene.restore_speed.to_bits().to_le_bytes());
        for outcome in self.outcomes {
            write(&[outcome as u8]);
        }
        for trigger in &self.storage.triggers[..crate::map::index(self.triggers)] {
            write(&[u8::from(trigger.active), u8::from(trigger.fired)]);
            write(&trigger.hold_start_ms.to_le_bytes());
        }
        for object in self.storage.objects.iter() {
            write(&[u8::from(object.frozen)]);
            write(&object.members.first.to_le_bytes());
            write(&object.members.count.to_le_bytes());
        }
        for member in &self.storage.members[..crate::map::index(self.members_used)] {
            write(&member.to_le_bytes());
        }
        for pending in &self.storage.pending[..crate::map::index(self.pending)] {
            write(&pending.effect.to_le_bytes());
            write(&pending.due_ms.to_le_bytes());
        }
        write(&self.dialogs.showing_until_ms.map_or(u32::MAX, f32::to_bits).to_le_bytes());
        for dialog in self.waiting_dialogs() {
            write(&dialog.effect.to_le_bytes());
            write(&dialog.milliseconds.to_le_bytes());
            write(&[u8::from(dialog.cinematic)]);
            write(&dialog.unit.to_le_bytes());
        }
        assert!(self.members_used <= u32::try_from(self.storage.members.len()).unwrap_or(0));
        assert!(self.pending <= u32::try_from(self.storage.pending.len()).unwrap_or(u32::MAX));
        hash
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::units::Unit;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// Trigger arrays a test fills by hand, as a load would.
    #[derive(Default)]
    struct Parts {
        triggers: Vec<Trigger>,
        condition_references: Vec<ConditionReference>,
        effect_references: Vec<EffectReference>,
        conditions: Vec<Condition>,
        effects: Vec<Effect>,
        objects: Vec<Object>,
        areas: Vec<Area>,
        members: Vec<u32>,
        pending: Vec<Pending>,
        scratch: Vec<u32>,
        nearby: Vec<u32>,
        deeper: Vec<u32>,
        tiles: Vec<u32>,
        town_tiles: Vec<u32>,
        names: Vec<ClassName>,
        extras: Vec<extra::Extra>,
        dialogs: Vec<Dialog>,
    }

    impl Parts {
        /// The built-in entries, and `inputs` triggers that only serve as switches: condition
        /// `1 + i` tests whether switch trigger `i` is active.
        fn new(inputs: u32) -> Parts {
            let mut parts = Parts {
                conditions: vec![Condition::default()],
                effects: vec![Effect::default()],
                objects: vec![Object { frozen: true, ..Object::default() }],
                areas: vec![Area::default(); 2],
                members: vec![0; 64],
                pending: vec![Pending::default(); 64],
                scratch: vec![0; 64],
                nearby: vec![0; 64],
                deeper: vec![0; 64],
                tiles: vec![0; 4096],
                town_tiles: vec![0; 1024],
                names: vec![ClassName::default(); CLASS_NAMES_MAX],
                extras: vec![extra::Extra::default(); extra::EXTRAS_MAX],
                dialogs: vec![Dialog::default(); DIALOG_COUNT_MAX],
                ..Parts::default()
            };
            for input in 0..inputs {
                parts.triggers.push(Trigger::default());
                parts.conditions.push(Condition {
                    kind: 4,
                    trigger: input,
                    test_active: true,
                    ..Condition::default()
                });
            }
            parts
        }

        /// Adds a trigger testing `conditions` (not, link, condition) and running `effects`
        /// (delay, link, effect); returns its index.
        fn trigger(
            &mut self,
            conditions: &[(bool, Link, u32)],
            effects: &[(u32, Link, u32)],
        ) -> u32 {
            let span = |first: usize, count: usize| Span {
                first: u32::try_from(first).unwrap(),
                count: u32::try_from(count).unwrap(),
            };
            let trigger = Trigger {
                active: true,
                simulated: true,
                conditions: span(self.condition_references.len(), conditions.len()),
                effects: span(self.effect_references.len(), effects.len()),
                ..Trigger::default()
            };
            for (not, link, condition) in conditions {
                self.condition_references.push(ConditionReference {
                    not: *not,
                    link: *link,
                    condition: *condition,
                });
            }
            for (delay_seconds, link, effect) in effects {
                self.effect_references.push(EffectReference {
                    delay_seconds: *delay_seconds,
                    link: *link,
                    effect: *effect,
                });
            }
            self.triggers.push(trigger);
            u32::try_from(self.triggers.len() - 1).unwrap()
        }

        /// An effect turning trigger `trigger` on (kind 0) or off (kind 1); returns its index.
        fn switch(&mut self, trigger: u32, kind: u32) -> u32 {
            self.effects.push(Effect { category: 3, kind, trigger, ..Effect::default() });
            u32::try_from(self.effects.len() - 1).unwrap()
        }

        fn triggers(&mut self) -> Triggers<'_> {
            let count = u32::try_from(self.triggers.len()).unwrap();
            Triggers {
                storage: Storage {
                    triggers: &mut self.triggers,
                    condition_references: &mut self.condition_references,
                    effect_references: &mut self.effect_references,
                    conditions: &mut self.conditions,
                    effects: &mut self.effects,
                    objects: &mut self.objects,
                    areas: &mut self.areas,
                    members: &mut self.members,
                    pending: &mut self.pending,
                    scratch: &mut self.scratch,
                    nearby: &mut self.nearby,
                    deeper: &mut self.deeper,
                    tiles: &mut self.tiles,
                    town_tiles: &mut self.town_tiles,
                    names: &mut self.names,
                    extras: &mut self.extras,
                    dialogs: &mut self.dialogs,
                },
                triggers: count,
                members_used: 0,
                town_tiles_used: 0,
                names: 0,
                extras: 0,
                reapplying: false,
                pending: 0,
                clock_ms: 0.0,
                pass_ms: PASS_MILLISECONDS,
                cinematic: false,
                scene: Scene::default(),
                setup: Setup { humans: 1 << 1, difficulty: 1 },
                outcomes: [Outcome::Playing; PLAYER_COUNT_MAX],
                report: Report::default(),
                dialogs: dialogs::Dialogs::default(),
            }
        }
    }

    /// Player specs are lists for conditions and objects and one drawn player for effects
    /// (a Jewel in the East defeat counted factories for a drawn player instead of every
    /// player). The fixture has players 0 and 1, 1 human: spec 5 lists both and draws each
    /// across seeds, 6 lists player 1 only, and the draw happens whichever is asked.
    #[test]
    fn specs_list_for_tests_and_pick_for_effects() {
        let mut parts = Parts::new(0);
        let triggers = parts.triggers();
        let mut drawn = 0u32;
        for seed in 0..32 {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(seed);
            let before = world.checksum();
            assert_eq!(triggers.players(5, &mut world, Pick::Every).mask, 0b11);
            assert_ne!(world.checksum(), before, "the list still draws");
            let one = triggers.players(5, &mut world, Pick::One).mask;
            assert_eq!(one.count_ones(), 1);
            drawn |= one;
            assert_eq!(triggers.players(6, &mut world, Pick::Every).mask, 0b10);
            assert_eq!(triggers.players(6, &mut world, Pick::One).mask, 0b10);
            assert_eq!(triggers.players(1, &mut world, Pick::One).mask, 0b10);
            assert_eq!(triggers.players(2, &mut world, Pick::Every).mask, 0, "no computers");
            assert_eq!(triggers.players(7, &mut world, Pick::One).mask, 0b10, "7 is player 1");
        }
        assert_eq!(drawn, 0b11, "both players were drawn");
    }

    /// On-screen text for every human goes to one of them, drawn as a message's is: a draw with
    /// two people, none with one. A sound and a scenario text ask for no players.
    #[test]
    fn on_screen_text_is_for_one_player_drawn_from_its_spec() {
        for (kind, humans, draws) in
            [(3, 0b110, 1), (3, 0b10, 0), (2, 0b110, 1), (0, 0b110, 0), (1, 0b110, 0)]
        {
            let mut parts = Parts::new(0);
            let text = Effect { category: 4, kind, media_players: 1, ..Effect::default() };
            parts.effects.push(text);
            let mut triggers = parts.triggers();
            triggers.setup.humans = humans;
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(5);
            let mut replay = rts_engine::random::Random::with_state(world.random_state());
            let mut named = None;
            triggers.execute(1, false, &mut world, &mut |event| named = Some(event.players));
            (0..draws).for_each(|_| {
                replay.fraction();
            });
            assert_eq!(world.random_state(), replay.state(), "kind {kind}, {humans:#b}");
            let named = named.expect("shown");
            assert_eq!(named.count_ones(), u32::from(kind >= 2), "kind {kind}: one, or everyone");
            assert_eq!(named & !humans, 0, "a human");
        }
    }

    /// A file's slots that nobody plays are in no list and no draw (`DAT_009183cc` bounds every
    /// loop of 005a23f6): with four slots and two in use, every spec lists what a world of
    /// two slots does, and leaves the generator where that one does.
    #[test]
    fn specs_leave_out_the_slots_nobody_plays() {
        let mut parts = Parts::new(0);
        let triggers = parts.triggers();
        for seed in 0..8 {
            for spec in 0..13 {
                let listed = [2u8, 4].map(|slots| {
                    let mut fixture = Fixture::new();
                    fixture.players = slots;
                    let mut world = fixture.world(seed);
                    world.set_players_in_use(2);
                    let every = triggers.players(spec, &mut world, Pick::Every).mask;
                    let one = triggers.players(spec, &mut world, Pick::One).mask;
                    (every, one, world.random_state())
                });
                assert_eq!(listed[0], listed[1], "seed {seed}, spec {spec}");
                assert!(listed[0].0 < 1 << 2, "players in use only");
            }
        }
    }

    /// Runs `ticks` ticks of world and triggers, collecting events.
    fn run(world: &mut World<'_>, triggers: &mut Triggers<'_>, ticks: u32) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..ticks {
            world.step_with(&mut |w| triggers.step(w, &mut |event| events.push(event)));
        }
        events
    }

    /// Conditions combine as a sum of products: `a AND b OR c` is `(a AND b) OR c`. For every
    /// assignment of the three switches, a trigger testing that fires exactly when the
    /// formula holds, on the first pass.
    #[test]
    fn conditions_combine_with_and_binding_tighter() {
        for bits in 0u32..8 {
            let mut parts = Parts::new(3);
            for input in 0..3 {
                parts.triggers[input].active = bits >> input & 1 == 1;
            }
            let tested = parts.trigger(
                &[(false, Link::And, 1), (false, Link::Or, 2), (false, Link::End, 3)],
                &[],
            );
            let mut fixture = Fixture::new();
            let mut world = fixture.world(1);
            let mut triggers = parts.triggers();
            run(&mut world, &mut triggers, 1);
            let (a, b, c) = (bits & 1 == 1, bits & 2 == 2, bits & 4 == 4);
            assert_eq!(triggers.trigger(tested).unwrap().fired, a && b || c, "switches {bits:03b}");
            assert_eq!(triggers.trigger(tested).unwrap().active, !(a && b || c));
        }
    }

    /// NOT flips a condition, and a false product with no OR after it fails the trigger even
    /// when a later reference would hold.
    #[test]
    fn negation_and_a_failed_last_product() {
        let mut parts = Parts::new(2);
        parts.triggers[1].active = true;
        let negated = parts.trigger(&[(true, Link::End, 1)], &[]);
        let failed = parts.trigger(&[(false, Link::And, 1), (false, Link::End, 2)], &[]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert!(triggers.trigger(negated).unwrap().fired, "switch 0 is off, so NOT holds");
        assert!(!triggers.trigger(failed).unwrap().fired, "off AND on is false");
    }

    /// A false product skips to the reference after the next OR even past an END in between,
    /// as the original's scan looks only for an OR (005b93b0): `off AND, on END, on OR, on END`
    /// holds by its last reference.
    #[test]
    fn a_false_product_skips_past_an_end_to_the_next_or() {
        let mut parts = Parts::new(3);
        parts.triggers[1].active = true;
        parts.triggers[2].active = true;
        let tested = parts.trigger(
            &[
                (false, Link::And, 1),
                (false, Link::End, 2),
                (false, Link::Or, 2),
                (false, Link::End, 3),
            ],
            &[],
        );
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert!(triggers.trigger(tested).unwrap().fired, "the reference after the OR decides");
    }

    /// A trigger whose conditions must hold for two seconds starts timing on its first true
    /// pass and fires on the first pass at least two seconds later: passes every 500 ms from
    /// the first tick, so at 2050 ms.
    #[test]
    fn a_hold_timer_waits_for_its_seconds() {
        let mut parts = Parts::new(0);
        let held = parts.trigger(&[(false, Link::End, 0)], &[]);
        parts.triggers[crate::map::index(held)].hold_seconds = 2;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.trigger(held).unwrap().hold_start_ms, 50, "timing from the first pass");
        run(&mut world, &mut triggers, 39);
        assert!(!triggers.trigger(held).unwrap().fired, "at 2000 ms it has held 1950");
        run(&mut world, &mut triggers, 1);
        assert!(triggers.trigger(held).unwrap().fired, "at 2050 ms it has held 2000");
        assert_eq!(triggers.trigger(held).unwrap().hold_start_ms, 0);
    }

    /// Ending a cinematic (`EndCinematic`): the effects its triggers still have queued are
    /// dropped, the others are put off by its length plus three seconds, and the flag stays on
    /// for three seconds while the band opens. A cinematic trigger starts one on the first
    /// pass (50 ms) and has a switch queued for 10 s; a plain trigger has one for 5 s. Skipped
    /// at 2050 ms, the plain switch moves from 5050 to 10050 ms and the other never runs.
    #[test]
    fn ending_a_cinematic_drops_its_effects_and_puts_off_the_rest() {
        let mut parts = Parts::new(2);
        let (plain_target, cinematic_target) = (0, 1);
        let on_plain = parts.switch(plain_target, 0);
        let on_cinematic = parts.switch(cinematic_target, 0);
        // Setting 9: the cinematic plays at speed 1, so its clock keeps the ticks' time.
        parts.effects.push(Effect { category: 5, kind: 4, speed_setting: 9, ..Effect::default() });
        let start = u32::try_from(parts.effects.len() - 1).unwrap();
        parts.trigger(&[(false, Link::End, 0)], &[(5, Link::End, on_plain)]);
        let scene = parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, start), (10, Link::End, on_cinematic)],
        );
        parts.triggers[crate::map::index(scene)].cinematic = true;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        // A wonder stamped at 50 ms (tick 1) and a unit player 1 had selected (`StartCinematic`
        // unselects it; `EndCinematic` moves the stamp on by the 2000 ms played, 40 ticks).
        let wonder = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let at = world.index_of(wonder).unwrap();
        (world.unit_mut(at).wonder_since, world.unit_mut(at).selected) = (50, 0b10);
        world.unit_mut(at).wonder_listed = true;
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 41);
        assert!(triggers.cinematic() && !triggers.cinematic_ending(), "playing at 2050 ms");
        assert_eq!(world.unit(wonder).unwrap().selected, 0, "unselected as it began");
        triggers.end_cinematic(&mut world);
        assert_eq!(world.unit(wonder).unwrap().wonder_since, 2050, "the stamp moved 40 ticks");
        assert!(triggers.cinematic() && triggers.cinematic_ending(), "ending");
        assert_eq!(triggers.pending, 1, "the cinematic's switch is dropped");
        assert_eq!(triggers.storage.pending[0].due_ms, 5050 + 2000 + 3000, "the other put off");
        triggers.end_cinematic(&mut world);
        assert_eq!(triggers.pending, 1, "a second end does nothing");
        run(&mut world, &mut triggers, 59);
        assert!(triggers.cinematic(), "on while the band opens, at 5000 ms");
        run(&mut world, &mut triggers, 1);
        assert!(!triggers.cinematic() && !triggers.cinematic_ending(), "over at 5100 ms");
        run(&mut world, &mut triggers, 99);
        assert!(!triggers.trigger(plain_target).unwrap().active, "not yet at 10000 ms");
        run(&mut world, &mut triggers, 1);
        assert!(triggers.trigger(plain_target).unwrap().active, "the put-off switch ran");
        assert!(!triggers.trigger(cinematic_target).unwrap().active, "the dropped one never");
    }

    /// A cinematic's speed (`EESMEffect::Execute` game kind 4, `UpdateTriggers`,
    /// `FinishCinematic_005a1c33`): the setting gives `0.1 × setting + 0.1` as the x87 computes
    /// it and becomes the world's speed, so each tick covers 25 ms of game time at setting 4,
    /// while the trigger clock runs that over the speed, 50 ms, real time. A cinematic at
    /// setting 4 starts on the first pass (50 ms); 20 ticks later the clock reads 50 + 20 × 50
    /// ms and the game clock 50 + 20 × 25; once it is ended the band's three seconds pass in 60
    /// ticks, after which the speed is 1.0 again and the ticks 50 ms.
    #[test]
    fn a_cinematic_runs_its_clock_at_its_speed() {
        assert_eq!(cinematic_speed(9), 1.0, "the campaigns' usual setting is normal speed");
        assert_eq!(cinematic_speed(0).to_bits(), 0.1f32.to_bits(), "the least");
        assert_eq!(cinematic_speed(4), 0.5);
        assert_eq!(cinematic_speed(15).to_bits(), 1.6f32.to_bits());
        let mut parts = Parts::new(0);
        parts.effects.push(Effect { category: 5, kind: 4, speed_setting: 4, ..Effect::default() });
        let start = u32::try_from(parts.effects.len() - 1).unwrap();
        let scene = parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, start)]);
        parts.triggers[crate::map::index(scene)].cinematic = true;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert_eq!(triggers.restore_speed(), None, "no cinematic");
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.restore_speed(), Some(1.0), "the speed to put back");
        assert_eq!(world.speed(), 0.5, "the cinematic's speed is the world's");
        run(&mut world, &mut triggers, 20);
        assert_eq!(triggers.clock_ms(), 50.0 + 20.0 * 50.0, "real time at half speed");
        assert_eq!(world.now_milliseconds(), 50 + 20 * 25, "game time at half speed");
        triggers.end_cinematic(&mut world);
        run(&mut world, &mut triggers, 59);
        assert!(triggers.cinematic_ending(), "the band still opens");
        assert_eq!(world.speed(), 0.5, "the speed holds while it opens");
        run(&mut world, &mut triggers, 1);
        assert!(!triggers.cinematic() && triggers.restore_speed().is_none(), "over");
        assert_eq!(*world.time_step(), crate::time::Step::STANDARD, "the speed put back");
        let before = triggers.clock_ms();
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.clock_ms(), before + 50.0, "game time again");
    }

    /// A trigger's flare (player kind 11, `EESMEffect::Execute` 005aea13) with `+0x18f` set goes
    /// to its area's centre for each player of its spec (7: player 1): a flare event (kind 3,
    /// `MinimapFlare_0055eda6`) at the tile in that player's list alone, and one flare in the
    /// view's ring that only it sees. With the area off the map there is none.
    #[test]
    fn a_trigger_flare_lists_a_flare_event() {
        let mut parts = Parts::new(0);
        let rectangle = Area { x_min: 2, y_min: 4, x_max: 6, y_max: 8, ..Area::default() };
        let off = Area { x_min: 40, y_min: 40, x_max: 50, y_max: 50, ..Area::default() };
        parts.areas.extend([rectangle, off]);
        let area = u32::try_from(parts.areas.len() - 2).unwrap();
        let flare =
            Effect { category: 2, kind: 11, players: 7, flare_at_area: true, ..Effect::default() };
        parts.effects.push(Effect { place_area: area, ..flare });
        parts.effects.push(Effect { place_area: area + 1, ..flare });
        let first = u32::try_from(parts.effects.len() - 2).unwrap();
        parts
            .trigger(&[(false, Link::End, 0)], &[(0, Link::And, first), (0, Link::End, first + 1)]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        let events = world.events(1).all();
        assert_eq!(events.len(), 1, "one flare, none off the map");
        assert_eq!((events[0].kind, events[0].at), (crate::player_events::FLARE, (4, 6)));
        assert!(world.events(2).all().is_empty(), "player 2 is not of the spec");
        let shown: Vec<_> = world.flares().map(|f| (f.sender, f.recipients)).collect();
        assert_eq!(shown, [(1, 2)], "for player 1 alone");
    }

    /// `GetCenterTile` (005aa061): a rectangle's centre is its bounds' mean, truncated; a
    /// region's is its continent's centroid (`EEAIContinent+0x44`); a town area with no town
    /// holding its anchor takes the anchor. Each is worked out once and kept, so a rectangle
    /// whose bounds change after keeps its first centre.
    #[test]
    fn area_centres_are_worked_out_once() {
        let mut parts = Parts::new(0);
        let rectangle = Area { x_min: 3, y_min: 4, x_max: 6, y_max: 9, ..Area::default() };
        let region = Area { anchor_x: 8, anchor_y: 5, kind: 1, ..Area::default() };
        let towns = Area { anchor_x: 8, anchor_y: 5, kind: 2, ..Area::default() };
        parts.areas.extend([rectangle, region, towns]);
        let first = u32::try_from(parts.areas.len() - 3).unwrap();
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert_eq!(triggers.centre_tile(first, &world), (4, 6));
        triggers.storage.areas[crate::map::index(first)].x_max = 20;
        assert_eq!(triggers.centre_tile(first, &world), (4, 6), "kept for good");
        let land = world.area_at((8, 5));
        let centroid = crate::computer::tower_sites::continent_centroid(&world, land);
        assert_eq!(triggers.centre_tile(first + 1, &world), centroid);
        assert_ne!(centroid, (8, 5), "the continent's centre, not the anchor");
        assert_eq!(triggers.centre_tile(first + 2, &world), (8, 5), "no town: the anchor");
    }

    /// A defeat marks its player out, which ends a cinematic (`EEWorld::MarkPlayerOut`
    /// 0052e2b7 calls `EndCinematic`): a cinematic trigger starts one and defeats player 1 in
    /// the same pass; the cinematic is ending once the pass is over, and a second defeat of the
    /// player, already out, would end nothing.
    #[test]
    fn a_defeat_ends_the_cinematic() {
        let mut parts = Parts::new(0);
        parts.effects.push(Effect { category: 5, kind: 4, speed_setting: 9, ..Effect::default() });
        let start = u32::try_from(parts.effects.len() - 1).unwrap();
        parts.effects.push(Effect { category: 2, kind: 2, players: 7, ..Effect::default() });
        let lose = start + 1;
        let scene =
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::And, start), (0, Link::End, lose)]);
        parts.triggers[crate::map::index(scene)].cinematic = true;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.outcome(1), Outcome::Lost, "defeated");
        assert!(triggers.cinematic_ending(), "and the cinematic it was in ends");
        // The world marks it out with defeat (`SetGameResult(2)`, then `MarkPlayerOut`): the
        // whole map in sight, and no second end waiting for the triggers' next run.
        let player = *world.player(1).unwrap();
        assert!(player.defeated && player.lost && !player.resigned, "out with defeat");
        assert!(world.sees_all(1), "the whole map in sight");
        assert!(!world.take_cinematic_end(), "the trigger ended it itself");
    }

    /// The passes go on once every seat is out, while an ending cinematic holds the victory check
    /// back (00546c63): the original looks for a human still in from slot 0, the world's own
    /// player (005a1ed2). Player 1, the only seat, loses on the first pass (50 ms) as the
    /// cinematic starts; a cinematic trigger held a second fires at the pass of 1050 ms, before
    /// the band has opened (3 s).
    #[test]
    fn the_passes_go_on_when_every_seat_is_out() {
        let mut parts = Parts::new(0);
        parts.effects.push(Effect { category: 5, kind: 4, speed_setting: 9, ..Effect::default() });
        let start = u32::try_from(parts.effects.len() - 1).unwrap();
        parts.effects.push(Effect { category: 2, kind: 2, players: 7, ..Effect::default() });
        let lose = start + 1;
        let scene =
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::And, start), (0, Link::End, lose)]);
        let held = parts.trigger(&[(false, Link::End, 0)], &[]);
        parts.triggers[crate::map::index(scene)].cinematic = true;
        parts.triggers[crate::map::index(held)].cinematic = true;
        parts.triggers[crate::map::index(held)].hold_seconds = 1;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.outcome(1), Outcome::Lost, "the only seat is out");
        assert!(triggers.cinematic_ending() && !world.over(), "the game's end waits");
        assert!(!triggers.trigger(held).unwrap().fired, "held a second first");
        run(&mut world, &mut triggers, 20);
        assert!(triggers.cinematic_ending() && !world.over(), "still waiting");
        assert!(triggers.trigger(held).unwrap().fired, "a later pass ran");
    }

    /// The victory check waits for a cinematic (`EEPhysics::Update` 00546c63 calls
    /// `FUN_00531913` only with `DAT_00918ea0` clear): player 1, with nothing that keeps it in,
    /// is not conquered while one plays. A player taken out then by another way
    /// (`MarkPlayerOut_0052e2b7`) ends it: it still plays when the tick ends and is ending once
    /// the triggers next run, with its length as at that point: the clock had not moved.
    #[test]
    fn a_conquest_waits_for_the_cinematic_and_a_player_out_ends_it() {
        let mut parts = Parts::new(0);
        parts.effects.push(Effect { category: 5, kind: 4, speed_setting: 9, ..Effect::default() });
        let start = u32::try_from(parts.effects.len() - 1).unwrap();
        let scene = parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, start)]);
        parts.triggers[crate::map::index(scene)].cinematic = true;
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].keeps_player_alive = true;
        let mut world = fixture.world(1);
        world.set_conquest(true);
        world.spawn(2, 1, 6.5, 6.5, None).unwrap();
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert!(!world.player(1).unwrap().defeated, "not judged while it plays");
        world.conclude(1, 2);
        assert!(triggers.cinematic() && !triggers.cinematic_ending(), "the triggers ran first");
        let clock = triggers.clock_ms();
        run(&mut world, &mut triggers, 1);
        assert!(triggers.cinematic_ending(), "ended as the triggers next ran");
        assert_eq!(triggers.scene.ending_ms, Some(clock), "at the clock it went out at");
        assert!(!world.take_cinematic_end(), "taken once");
    }

    /// The queue is kept in order of due time (`QueueEffect`'s stable sort), not in the order
    /// effects were queued: a trigger whose references queue a switch off in 2 s and then a
    /// switch on in 1 s leaves the queue with the switch on first; the walk then runs them in
    /// that order as each falls due, and the switch off, due last, wins.
    #[test]
    fn queued_effects_wait_in_order_of_due_time() {
        let mut parts = Parts::new(0);
        let target = parts.trigger(&[(false, Link::End, 0)], &[]);
        parts.triggers[crate::map::index(target)].active = false;
        let off = parts.switch(target, 1);
        let on = parts.switch(target, 0);
        parts.trigger(&[(false, Link::End, 0)], &[(2, Link::And, off), (1, Link::End, on)]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        let queue = &triggers.storage.pending[..crate::map::index(triggers.pending)];
        let order: Vec<u32> = queue.iter().map(|p| p.effect).collect();
        assert_eq!(order, [on, off], "sorted by due time, not by queuing");
        assert!(queue[0].due_ms < queue[1].due_ms);
        run(&mut world, &mut triggers, 60);
        assert_eq!(triggers.pending, 0, "both ran");
        assert!(!triggers.trigger(target).unwrap().active, "the later switch, off, ran last");
    }

    /// Effects run after every trigger is evaluated, and only when due: a trigger switching
    /// another on lets it fire from the next pass, and a delayed switch waits its seconds.
    #[test]
    fn effects_run_after_the_pass_and_when_due() {
        let mut parts = Parts::new(0);
        let later = parts.trigger(&[(false, Link::End, 0)], &[]);
        let delayed = parts.trigger(&[(false, Link::End, 0)], &[]);
        parts.triggers[crate::map::index(later)].active = false;
        parts.triggers[crate::map::index(delayed)].active = false;
        let on_later = parts.switch(later, 0);
        let on_delayed = parts.switch(delayed, 0);
        parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, on_later), (1, Link::End, on_delayed)],
        );
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        let (later_state, delayed_state) =
            (triggers.trigger(later).unwrap(), triggers.trigger(delayed).unwrap());
        assert!(later_state.active && !later_state.fired, "switched on after the evaluation");
        assert!(!delayed_state.active, "its switch is a second away");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(later).unwrap().fired);
        assert!(!triggers.trigger(delayed).unwrap().active, "due at 1050 ms, the pass was at 550");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(delayed).unwrap().active, "the pass at 1050 ms ran it");
    }

    /// OR-linked effects form groups and one is drawn: exactly one of two switches runs, the
    /// same one for the same seed, and over seeds both are drawn.
    #[test]
    fn or_linked_effects_run_one_random_group() {
        let mut drawn = [0u32; 2];
        for seed in 0..32 {
            let mut parts = Parts::new(2);
            let first = parts.switch(0, 0);
            let second = parts.switch(1, 0);
            parts
                .trigger(&[(false, Link::End, 0)], &[(0, Link::Or, first), (0, Link::End, second)]);
            let mut fixture = Fixture::new();
            let mut world = fixture.world(seed);
            let mut triggers = parts.triggers();
            run(&mut world, &mut triggers, 1);
            let on = [0, 1].map(|t| triggers.trigger(t).unwrap().active);
            assert_eq!(on.iter().filter(|o| **o).count(), 1, "seed {seed}: one group runs");
            drawn[usize::from(on[1])] += 1;
        }
        assert!(drawn[0] > 0 && drawn[1] > 0, "both groups are drawn: {drawn:?}");
    }

    /// Object kind 5's order 6 only unfreezes its movers toward a unit that is nothing to them
    /// (`FUN_005b1f5b`'s step 4 gives it nothing), where order 2 walks them; order 1 hands them to the patrol, which takes
    /// scripted units only (`World::order_patrol`), so these unscripted ones stay too.
    #[test]
    fn units_patrol_toward_an_object_or_stay() {
        for order in [1u32, 2, 6] {
            let mut parts = Parts::new(0);
            let units = |unit_type| Object {
                owner_players: 7,
                unit_type,
                count_max: 9,
                dynamic: true,
                ..Object::default()
            };
            parts.objects.push(units(1));
            parts.objects.push(units(2));
            parts.conditions.push(Condition { kind: 0, ..Condition::default() });
            let effect = Effect {
                category: 1,
                kind: 5,
                object: 1,
                toward_object: 2,
                order,
                ..Effect::default()
            };
            parts.effects.push(effect);
            parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
            let mut fixture = Fixture::new();
            let mut world = fixture.world(1);
            world.spawn(1, 2, 8.5, 6.5, None).unwrap();
            let mover = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
            world.freeze(world.index_of(mover).unwrap(), true);
            let mut triggers = parts.triggers();
            assert!(effect.supported(), "order {order} is ported");
            run(&mut world, &mut triggers, 1);
            let unit = *world.unit(mover).unwrap();
            assert!(!unit.frozen, "unfrozen either way");
            let walking = matches!(unit.order, crate::units::Order::Move { .. });
            assert_eq!(walking, order == 2, "order {order}");
        }
        let cast = Effect { category: 1, kind: 5, order: 7, ..Effect::default() };
        assert!(cast.supported(), "the prophets' casts are ported");
    }

    /// Object kind 5 (005b1f5b) sifts its movers before it deals them to the targets: with two
    /// fighters on the map and one aboard, the two take a target each wherever the shuffle put
    /// the passenger, which keeps its place and stays frozen.
    #[test]
    fn passengers_take_no_target_from_the_movers() {
        let mut parts = Parts::new(0);
        let units = |unit_type| Object {
            owner_players: 7,
            unit_type,
            count_max: 9,
            dynamic: true,
            ..Object::default()
        };
        parts.objects.push(units(1));
        parts.objects.push(units(4));
        let effect = Effect {
            category: 1,
            kind: 5,
            object: 1,
            toward_object: 2,
            order: 2,
            ..Effect::default()
        };
        let mut fixture = Fixture::new();
        for seed in 0..12 {
            let mut world = fixture.world(seed);
            world.spawn(1, 4, 8.5, 6.5, None).unwrap();
            world.spawn(1, 4, 4.5, 9.5, None).unwrap();
            let [aboard, first, second] = [(3.5, 5.5), (4.5, 5.5), (6.5, 4.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            let passenger = world.index_of(aboard).unwrap();
            world.unit_mut(passenger).held = true;
            world.freeze(passenger, true);
            let mut triggers = parts.triggers();
            triggers.order_toward(&effect, &mut world);
            let bound = |id| match world.unit(id).unwrap().order {
                crate::units::Order::Move { goal } => goal,
                ref other => panic!("walking: {other:?}"),
            };
            assert_ne!(bound(first), bound(second), "seed {seed}: a target each");
            assert!(world.unit(aboard).unwrap().frozen, "seed {seed}: not a mover");
        }
    }

    /// A resource listed among the movers takes no target from them (005b1f5b asks each for its
    /// complex part, `+0x30`): Young William's first trigger orders eight citizens and the two
    /// Stone Mines beside them to three mines. Here the tree listed first would leave the second
    /// fighter the first target.
    #[test]
    fn a_resource_among_the_movers_takes_no_target() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
        let [first, second] =
            [(3.5, 5.5), (6.5, 4.5)].map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
        let halls = [(8.5, 6.5), (4.5, 9.5)].map(|(x, y)| world.spawn(1, 4, x, y, None).unwrap());
        assert!(!world.made_complex(3), "a tree is a simple object");
        let members = [tree, first, second, halls[0], halls[1]];
        parts.members[..5].copy_from_slice(&members);
        for (first, count) in [(0, 3), (3, 2)] {
            let members = Span { first, count };
            parts.objects.push(Object { frozen: true, members, ..Object::default() });
        }
        let mut triggers = parts.triggers();
        triggers.members_used = 5;
        let effect = Effect {
            category: 1,
            kind: 5,
            object: 1,
            toward_object: 2,
            order: 2,
            ..Effect::default()
        };
        triggers.order_toward(&effect, &mut world);
        let bound = |id| match world.unit(id).unwrap().order {
            crate::units::Order::Move { goal } => (u32::from(goal.0), u32::from(goal.1)),
            ref other => panic!("walking: {other:?}"),
        };
        let tile = |id| world.anchor_tile(world.unit(id).unwrap());
        assert_eq!(bound(first), tile(halls[0]), "the first with the first");
        assert_eq!(bound(second), tile(halls[1]), "the second with the second");
    }

    /// Both orders of an object take over whom they order (005b3564..005b35b5, 005b1f5b): a
    /// computer player's fighter leaves its attack group and the personnel (slot 19, 004301cd)
    /// and is held until it is idle again; a unit that takes no command and is not frozen, as an
    /// airplane landing, is neither ordered nor let go; one frozen as well is.
    #[test]
    fn ordered_units_leave_their_computer_player() {
        use crate::computer::groups::{Head, Mission, SubGroup};
        use crate::computer::intelligence::LAND;
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        for (kind, deaf, frozen) in
            [5, 6].into_iter().flat_map(|k| [(k, false, false), (k, true, false), (k, true, true)])
        {
            let case = std::format!("kind {kind}, deaf {deaf}, frozen {frozen}");
            let mut parts = Parts::new(0);
            for unit_type in [1, 4] {
                parts.objects.push(Object {
                    owner_players: 7,
                    unit_type,
                    count_max: 9,
                    dynamic: true,
                    ..Object::default()
                });
            }
            parts.areas.push(Area { anchor_x: 6, anchor_y: 7, ..Area::default() });
            let effect = Effect {
                category: 1,
                kind,
                object: 1,
                toward_object: 2,
                to_area: u32::try_from(parts.areas.len() - 1).unwrap(),
                order: 2,
                ..Effect::default()
            };
            let mut fixture = Fixture::new();
            let mut world = fixture.world(1);
            world.spawn(1, 4, 8.5, 6.5, None).unwrap();
            let [grouped, pooled] = [3.5, 4.5].map(|x| world.spawn(1, 1, x, 5.5, None).unwrap());
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            world.computer_state.players[1] = Some(computers.computer(&world, 1));
            world.groups.group_mut(1, 0).mission = Some(Mission::Attack);
            world.groups.put((1, 0, LAND), &SubGroup::manned(Head::EMPTY, &[grouped]));
            world.add_to_personnel(1, pooled);
            for id in [grouped, pooled] {
                let index = world.index_of(id).unwrap();
                let unit = world.unit_mut(index);
                (unit.deaf, unit.frozen) = (deaf, frozen);
            }
            let mut triggers = parts.triggers();
            match kind {
                5 => triggers.order_toward(&effect, &mut world),
                _ => triggers.object_to_area(&effect, &mut world),
            }
            let taken = !deaf || frozen;
            let inside = world.groups.view((1, 0, LAND)).has_member(grouped);
            assert_eq!(inside, !taken, "{case}: its group");
            let listed = world.personnel[1].entries().iter().any(|&(_, id)| id == pooled);
            assert_eq!(listed, !taken, "{case}: the pool");
            for id in [grouped, pooled] {
                let unit = world.unit(id).unwrap();
                assert_eq!(unit.computer_hold, taken, "{case}: held");
                assert_eq!(unit.deaf, !taken, "{case}: takes commands");
                let walking = matches!(unit.order, crate::units::Order::Move { .. });
                // How a group walks to an area is not tested here.
                assert!(kind == 6 || walking == taken, "{case}: walks");
            }
        }
    }

    /// An object freezes on its first match: a fighter spawned later does not join it, and
    /// when the member dies, a negated "exists" condition holds and the player is defeated.
    /// Object kind 5: the effect's units go toward its second object's units. Ordered to move
    /// (2), two fighters, one frozen, walk to the town center and the frozen one is unfrozen.
    #[test]
    fn units_are_ordered_toward_an_object() {
        let mut parts = Parts::new(0);
        let mover_type: u16 = 1;
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: u32::from(mover_type),
            count_max: 9,
            dynamic: true,
            ..Object::default()
        });
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 4,
            count_max: 9,
            dynamic: true,
            ..Object::default()
        });
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.effects.push(Effect {
            category: 1,
            kind: 5,
            object: 1,
            toward_object: 2,
            order: 2,
            ..Effect::default()
        });
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let movers = [
            world.spawn(1, mover_type, 2.5, 6.5, None).unwrap(),
            world.spawn(1, mover_type, 3.5, 6.5, None).unwrap(),
        ];
        world.freeze(world.index_of(movers[0]).unwrap(), true);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 30);
        let (x, y) = world.anchor_tile(world.unit(hall).unwrap());
        for id in movers {
            let unit = *world.unit(id).unwrap();
            assert!(!unit.frozen, "unfrozen");
            let walking = matches!(
                unit.order,
                // Its place in the group, round the hall's corner.
                crate::units::Order::Move { goal: g }
                    if u32::from(g.0).abs_diff(x) <= 1 && u32::from(g.1).abs_diff(y) <= 1
            );
            assert!(walking || unit.goal.is_some(), "walking to the hall: {:?}", unit.order);
        }
    }

    /// Object kind 7, behaviour 1: a trigger stops a fighter walking to a tile.
    #[test]
    fn a_trigger_stops_units() {
        let mut parts = Parts::new(0);
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 1,
            count_max: 9,
            dynamic: true,
            ..Object::default()
        });
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.effects.push(Effect {
            category: 1,
            kind: 7,
            object: 1,
            behaviour: 1,
            ..Effect::default()
        });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let walker = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
        let action = crate::command::Action::Move { unit: walker, goal: (10, 6) };
        world.submit(crate::command::Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert!(world.unit(walker).unwrap().order != crate::units::Order::Idle, "walking");
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 30);
        assert_eq!(world.unit(walker).unwrap().order, crate::units::Order::Idle, "stopped");
    }

    /// Object kind 7, behaviours 2 and 3 (`FUN_005b1826`): a trigger locks a unit, then another
    /// trigger unlocks it (`+0x33c`).
    #[test]
    fn a_trigger_locks_and_unlocks_units() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let unit = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
        assert!(!world.unit(unit).unwrap().locked, "unlocked at first");
        for (behaviour, locked) in [(2, true), (3, false)] {
            let mut parts = Parts::new(0);
            parts.objects.push(Object {
                owner_players: 7,
                unit_type: 1,
                count_max: 9,
                dynamic: true,
                ..Object::default()
            });
            parts.conditions.push(Condition { kind: 0, ..Condition::default() });
            let effect = Effect { category: 1, kind: 7, object: 1, behaviour, ..Effect::default() };
            assert!(effect.supported(), "behaviour {behaviour} is simulated");
            parts.effects.push(effect);
            parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
            let mut triggers = parts.triggers();
            run(&mut world, &mut triggers, 30);
            assert_eq!(world.unit(unit).unwrap().locked, locked, "behaviour {behaviour}");
        }
    }

    /// AI effects for a computer player: a toggle switched off (Active) and a land favorite
    /// named, both on the world for the computer players to read.
    #[test]
    fn ai_effects_set_toggles_and_favorites() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        let off = Effect {
            category: 6,
            kind: 4,
            players: 7,
            ai_toggle: 0,
            ai_on: false,
            weather: 0,
            ..Effect::default()
        };
        let favorite = Effect { category: 6, kind: 6, players: 7, ai_land: 2, ..Effect::default() };
        parts.effects.push(off);
        parts.effects.push(favorite);
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::And, 1), (0, Link::End, 2)]);
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 5;
        let mut world = fixture.world(1);
        assert!(world.ai_toggle(1, crate::world::AI_ACTIVE), "active at first");
        let mut triggers = parts.triggers();
        triggers.setup.humans = 0;
        run(&mut world, &mut triggers, 30);
        assert!(!world.ai_toggle(1, crate::world::AI_ACTIVE), "switched off");
        assert!(world.ai_toggle(1, crate::world::AI_ATTACK), "the others untouched");
        assert!(world.ai_toggle(1, crate::world::AI_BUILD), "build stays on");
        assert!(world.ai_toggle(1, crate::world::AI_GATHER), "gather stays on");
        assert_eq!(world.favorites(1), [Some(2), None, None], "the named favorite, a land unit");
    }

    /// Create AI Military Group (AI kind 1, `FUN_005ab8be`) by area, against an enemy: the
    /// task's point is drawn in the anchor's area, a hostile player is drawn (player 2),
    /// and the object listed resolves to player 1's two soldiers, which the order names; the
    /// computer players then make an attack group of them there, against player 2.
    /// Build Object (kind 2) for a human's spec posts nothing.
    #[test]
    fn create_ai_military_group_names_the_listed_units() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.areas.push(Area { anchor_x: 6, anchor_y: 7, ..Area::default() });
        let area = u32::try_from(parts.areas.len() - 1).unwrap();
        let soldiers = Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 10,
            ..Object::default()
        };
        parts.objects.push(soldiers);
        let mut objects = [0; AI_OBJECTS_MAX];
        objects[0] = u32::try_from(parts.objects.len() - 1).unwrap();
        let group = Effect {
            category: 6,
            kind: 1,
            players: 7,
            ai_by_area: true,
            ai_area: area,
            ai_attack: true,
            ai_objects: objects,
            ai_object_count: 1,
            ..Effect::default()
        };
        let build = Effect { category: 6, kind: 2, players: 8, ai_object: 1, ..Effect::default() };
        parts.effects.push(group);
        parts.effects.push(build);
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::And, 1), (0, Link::End, 2)]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let first = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let second = world.spawn(1, 1, 4.5, 3.5, None).unwrap();
        // Player 2's region to attack, which a task of kind 2 needs.
        world.spawn(2, 4, 8.5, 8.5, None).unwrap();
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        run(&mut world, &mut triggers, 30);
        assert!(!world.scenario_orders.is_empty(), "an order posted");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        assert_eq!(computers.take_scenario_orders(&mut world), 1, "one group");
        assert!(world.scenario_orders.is_empty(), "taken");
        // Its units were at hand, so their area's guards, made meanwhile, stand before it
        // (0045102e).
        let attack = Some(crate::computer::groups::Mission::Attack);
        let place = world.groups.of(1).iter().position(|g| g.mission == attack).expect("a group");
        let made = &world.groups.of(1)[place];
        let area = |x: u16, y: u16| world.map().area(u32::from(x), u32::from(y));
        assert_eq!(made.enemy, 2, "against 2");
        assert_eq!(area(made.point.0, made.point.1), area(6, 7), "in the anchor's area");
        assert_eq!(world.groups.members(1, place), 2, "both soldiers");
        assert!(crate::computer::groups::grouped(&world, 1, first), "the first grouped");
        assert!(crate::computer::groups::grouped(&world, 1, second), "the second grouped");
    }

    /// What an object without units asks for, by its type filter (005ab55d): a class of the
    /// rules the editor lists by its type, the land favorite for an epoch (nobody without one), nobody for 15 to
    /// 70, a unit kind from 71 to 112, and no criterion past that, so no order. Its count is the
    /// order's size; a range of 0 to 0 draws nothing and leaves the size to the selector.
    #[test]
    fn a_type_filter_names_a_class_a_kind_or_nobody() {
        use crate::computer::scenario_ai::ORDER_WORDS;
        /// The filter, the unit type, and what is wanted (its tag and value), if anything.
        type Case = (u32, u32, Option<(u32, u32)>);
        let cases: [Case; 9] = [
            (0, 2, Some((1, 2))),
            // A class the editor does not list is no criterion.
            (0, 4, None),
            (0, 60_000, None),
            (1, 0, Some((1, 3))),
            (14, 0, Some((1, 3))),
            (15, 0, Some((3, 0))),
            (71, 0, Some((2, 1))),
            (112, 0, Some((2, 42))),
            (113, 0, None),
        ];
        for (type_filter, unit_type, expected) in cases {
            for (range, size) in [((3, 3), 3u32), ((0, 0), 0)] {
                let mut parts = Parts::new(0);
                let (count_min, count_max) = range;
                parts.objects.push(Object {
                    type_filter,
                    unit_type,
                    count_min,
                    count_max,
                    ..Object::default()
                });
                let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
                let build =
                    Effect { category: 6, kind: 2, players: 7, ai_object, ..Effect::default() };
                let mut fixture = Fixture::new();
                fixture.classes[2].editor_listed = true;
                (fixture.classes[3].unit_class, fixture.classes[3].maximum_velocity) = (5, 1.0);
                let mut world = fixture.world(5);
                world.name_favorites(1, [3, 0, 0]);
                let mut triggers = parts.triggers();
                triggers.setup.humans = 0;
                triggers.ai_group_effect(&build, &mut world);
                let mut words = Vec::new();
                world.scenario_orders.visit(&mut |word| words.push(word));
                let Some((tag, value)) = expected else {
                    assert_eq!(words, [0], "filter {type_filter} of {unit_type}: no order");
                    continue;
                };
                assert_eq!(words.len(), 1 + ORDER_WORDS, "filter {type_filter}: one order");
                let found = (words[3] >> 24, words[4], words[5]);
                assert_eq!(found, (tag, value, size), "filter {type_filter}, range {range:?}");
            }
        }
    }

    /// Set Object Name (object kind 10, `EESMEffect::SetObjectName_005ac64e`) writes the name
    /// on its owner's record of the class: an object listing a unit names that unit's class for
    /// its owner, one listing none names its type for the player its spec names, the later
    /// effect winning, and a save keeps the names.
    #[test]
    fn set_object_name_names_the_owners_class() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        let soldier = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.spawn(2, 1, 8.5, 8.5, None).unwrap();
        parts.members[0] = soldier;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        parts.objects.push(Object { owner_players: 8, unit_type: 1, ..Object::default() });
        let name = |object| Effect { category: 1, kind: 10, object, ..Effect::default() };
        parts.effects.extend([name(1), name(2), name(1)]);
        parts.trigger(
            &[(false, Link::End, 1)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        assert_eq!(triggers.class_name(1, 1), None, "unnamed at first");
        run(&mut world, &mut triggers, 30);
        assert_eq!(triggers.class_name(1, 1), Some(3), "the last effect's");
        assert_eq!(triggers.class_name(2, 1), Some(2), "the other player's own");
        assert_eq!(triggers.class_names().len(), 2, "a name a class a player");
        let mut saved = vec![0u8; 1 << 16];
        let length = triggers.save(&mut saved).unwrap() as usize;
        let before = triggers.class_names().to_vec();
        triggers.name_class(1, 2, 1);
        triggers.restore(&saved[..length]).unwrap();
        assert_eq!(triggers.class_names(), before, "as saved");
    }

    /// Set Object Name on an object whose fixed list holds only a unit that is gone names nothing
    /// and draws nothing: `Resolve` (005b5cae) erases only from a list it has just made, so the
    /// list is not empty. The start of Band of Brothers has one.
    #[test]
    fn naming_the_dead_draws_no_class() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        parts.members[0] = 0x0100_0fff;
        assert!(world.unit(parts.members[0]).is_none(), "gone");
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { owner_players: 7, frozen: true, members, ..Object::default() });
        parts.effects.push(Effect { category: 1, kind: 10, object: 1, ..Effect::default() });
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        let effect = triggers.storage.effects[1];
        let before = world.random_state();
        triggers.rename((1, &effect), &mut world);
        assert_eq!(world.random_state(), before, "no class drawn");
        assert!(triggers.class_names().is_empty(), "nothing named");
    }

    /// Effects that change what a saved game does not hold are kept as copies
    /// (`RecordEffectCopy_0059fe04`): a class change as the amount its percentage came to, a
    /// technology whole, the population bonus as what it came to; the triggers' own save keeps
    /// them, and a change of stockpile is none.
    #[test]
    fn effects_a_save_must_run_again_are_kept() {
        use extra::{Change, Extra};
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.objects.push(Object { owner_players: 7, unit_type: 1, ..Object::default() });
        let resource = |resource, amount| Effect {
            category: 2,
            kind: 4,
            players: 7,
            resource,
            resource_operation: 1,
            resource_amount: amount,
            ..Effect::default()
        };
        parts.effects.extend([
            Effect {
                category: 1,
                kind: 12,
                object: 1,
                attribute: 33,
                attribute_value: 50,
                attribute_percent: true,
                ..Effect::default()
            },
            resource(2, 100),
            resource(effects::POPULATION, 10),
        ]);
        parts.trigger(
            &[(false, Link::End, 1)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let base = world.kind(1, 1).hit_points;
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 30);
        let kept = triggers.extras().to_vec();
        assert_eq!(kept.len(), 2, "not the stockpile");
        let Change::Class { owner, class, attribute, operation, amount } = kept[0].change else {
            panic!("a class change first: {kept:?}");
        };
        assert_eq!((owner, class, attribute, operation), (1, 1, 33, 0));
        assert_eq!(world.kind(1, 1).hit_points, base + amount, "the amount it came to");
        let amount = world.population_setting(1);
        assert_eq!(kept[1], Extra { effect: 3, change: Change::Population { player: 1, amount } });
        let bonus = world.population_setting(1);
        world.change_population(1, true, i32::try_from(bonus).unwrap());
        assert_eq!(world.population_setting(1), bonus, "setting it again changes nothing");
        let mut saved = vec![0u8; 1 << 16];
        let length = triggers.save(&mut saved).unwrap() as usize;
        triggers.record(Extra { effect: 1, change: Change::Whole });
        triggers.restore(&saved[..length]).unwrap();
        assert_eq!(triggers.extras(), kept, "as saved");
    }

    /// Create AI Military Group by an area with no width, so with no rectangle, where the
    /// anchor's tile has no continent: `GetAreaRecordAtTile` (0041c537) finds no record, so the
    /// task has no location and nothing is posted.
    #[test]
    fn create_ai_military_group_needs_an_area_at_the_anchor() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.areas.push(Area { anchor_x: 6, anchor_y: 7, ..Area::default() });
        let area = u32::try_from(parts.areas.len() - 1).unwrap();
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 10,
            ..Object::default()
        });
        let mut objects = [0; AI_OBJECTS_MAX];
        objects[0] = u32::try_from(parts.objects.len() - 1).unwrap();
        let group = Effect {
            category: 6,
            kind: 1,
            players: 7,
            ai_by_area: true,
            ai_area: area,
            ai_attack: true,
            ai_objects: objects,
            ai_object_count: 1,
            ..Effect::default()
        };
        parts.effects.push(group);
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        world.map_mut().set_area(6, 7, 0);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        run(&mut world, &mut triggers, 30);
        assert!(world.scenario_orders.is_empty(), "no location, no order");
    }

    /// Create AI Military Group by an area with a rectangle (005ab8be): the point is drawn in the
    /// rectangle (its column, run and row) and then the hostile player, and the order names the
    /// rectangle, though the anchor stands elsewhere, on a tile of no area.
    #[test]
    fn a_military_group_goes_to_the_area_s_rectangle() {
        use crate::rectangle_areas::ScenarioArea;
        let mut parts = Parts::new(0);
        parts.areas.push(Area { id: 40, anchor_x: 2, anchor_y: 2, ..Area::default() });
        let ai_area = u32::try_from(parts.areas.len() - 1).unwrap();
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 10,
            ..Object::default()
        });
        let mut ai_objects = [0; AI_OBJECTS_MAX];
        ai_objects[0] = u32::try_from(parts.objects.len() - 1).unwrap();
        let place =
            Effect { category: 6, players: 7, ai_by_area: true, ai_area, ..Effect::default() };
        let group = Effect { kind: 1, ai_attack: true, ai_objects, ai_object_count: 1, ..place };
        for seed in 0..16 {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(seed);
            world.set_war(1, 2, true);
            world.set_war(1, 0, true);
            world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let other = ScenarioArea { id: 7, anchor: (1.0, 1.0), x: (0.0, 9.0), y: (0.0, 9.0) };
            let own = ScenarioArea { id: 40, anchor: (2.0, 2.0), x: (5.0, 9.0), y: (6.0, 8.0) };
            world.list_rectangles_of(&[own, other]);
            let mut expected = rts_engine::random::Random::with_state(world.random_state());
            let x = 5 + expected.integer_truncated(0, 4);
            let _ = expected.integer_truncated(0, 0);
            let y = expected.integer_truncated(6, 8);
            let mut triggers = parts.triggers();
            triggers.setup.humans = 1 << 2;
            triggers.ai_group_effect(&group, &mut world);
            let mut words = Vec::new();
            world.scenario_orders.visit(&mut |word| words.push(word));
            assert_eq!(words[0], 1, "an order");
            let point = u32::try_from(x << 16 | y).unwrap();
            assert_eq!((words[2], words[words.len() - 1]), (point, 2), "the rectangle's point");
            let after = world.random_state();
            // The hostile player's draw comes after the point's.
            let mut drawn = Fixture::new();
            drawn.players = 3;
            let mut drawn = drawn.world(1);
            drawn.set_war(1, 2, true);
            drawn.set_war(1, 0, true);
            drawn.random = expected;
            let enemy = crate::computer::scenario_ai::random_hostile(&mut drawn, 1);
            assert_eq!(words[1] >> 16 & 0xff, u32::from(enemy), "the player drawn next");
            assert_eq!(after, drawn.random_state(), "and no other draw");
        }
    }

    /// Modify AI Military Target by an area with a rectangle lists the rectangle, and removing
    /// erases by it: the last task there, and none of another area's in the same continent
    /// (`FUN_004718ba` by the location's id).
    #[test]
    fn a_task_is_listed_at_the_area_s_rectangle() {
        use crate::computer::tasks::Place;
        use crate::rectangle_areas::ScenarioArea;
        let mut parts = Parts::new(0);
        let first = u32::try_from(parts.areas.len()).unwrap();
        for id in [40, 41] {
            parts.areas.push(Area { id, anchor_x: 6, anchor_y: 7, ..Area::default() });
        }
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let sides = |id| ScenarioArea { id, anchor: (6.0, 7.0), x: (5.0, 9.0), y: (6.0, 8.0) };
        world.list_rectangles_of(&[sides(40), sides(41)]);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        let add =
            Effect { category: 6, players: 7, ai_area: first, ai_add: true, ..Effect::default() };
        let other = Effect { ai_area: first + 1, ..add };
        for effect in [add, other, add] {
            triggers.ai_group_effect(&effect, &mut world);
        }
        let places = |world: &World<'_>| {
            world.tasks.of(1).iter().map(|t| t.place.unwrap()).collect::<Vec<_>>()
        };
        let (own, its) = (Place::Rectangle(2), Place::Rectangle(1));
        assert_eq!(places(&world), [own, its, own], "the last area's record is the first");
        triggers.ai_group_effect(&Effect { ai_add: false, ..add }, &mut world);
        assert_eq!(places(&world), [own, its], "the last at it");
        triggers.ai_group_effect(&Effect { ai_add: false, ..add }, &mut world);
        triggers.ai_group_effect(&Effect { ai_add: false, ..add }, &mut world);
        assert_eq!(places(&world), [its], "the other area's stays");
    }

    /// Modify AI Military Target (AI kind 0, `FUN_005ac03f`) by area: adding twice lists two
    /// tasks in the anchor's area (`FUN_0046f3a6`), each kind 1 in mode 2 against a hostile player
    /// drawn (player 2, the only one); removing erases one (`FUN_004718ba`). The human player
    /// of the spec gets none.
    #[test]
    fn modify_ai_military_target_lists_tasks() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.areas.push(Area { anchor_x: 6, anchor_y: 7, ..Area::default() });
        let area = u32::try_from(parts.areas.len() - 1).unwrap();
        let add = Effect {
            category: 6,
            kind: 0,
            players: 7,
            ai_area: area,
            ai_add: true,
            ..Effect::default()
        };
        let remove = Effect { ai_add: false, ..add };
        parts.effects.push(add);
        parts.effects.push(add);
        parts.effects.push(remove);
        parts.trigger(
            &[(false, Link::End, 1)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        run(&mut world, &mut triggers, 30);
        let listed = world.tasks.of(1);
        assert_eq!(listed.len(), 1, "two added, one removed");
        let task = listed[0];
        assert_eq!((task.kind, task.mode, task.enemy), (1, 2, 2), "kind 1, mode 2, against 2");
        let area = world.map().area(6, 7);
        let place = Some(crate::computer::tasks::Place::Area(area));
        assert_eq!((task.place, task.target), (place, None), "in the anchor's area");
        assert!(world.tasks.of(2).is_empty(), "the human has no combat manager");
    }

    /// A looping trigger that adds a task at an area lists one every pass, two a second, for as
    /// long as the game lasts, as the original's vector grows.
    #[test]
    fn a_looping_trigger_lists_tasks_without_end() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        parts.areas.push(Area { anchor_x: 6, anchor_y: 7, ..Area::default() });
        let area = u32::try_from(parts.areas.len() - 1).unwrap();
        let add =
            Effect { category: 6, players: 7, ai_area: area, ai_add: true, ..Effect::default() };
        parts.effects.push(add);
        let every = parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        parts.triggers[crate::map::index(every)].looping = true;
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        run(&mut world, &mut triggers, 6000);
        let listed = world.tasks.of(1).len();
        assert!((590..=600).contains(&listed), "one for each of 600 passes, not {listed}");
        let own = world.tasks.of(1).iter().all(|t| t.place.is_some() && t.target.is_none());
        assert!(own, "each at the area");
    }

    /// Create AI Military Group at an object's unit (005ab8be), player 1 at war with player 2 and
    /// with gaia. A living unit gives its place and player. One dead but not yet deleted gives no
    /// target and so no group. One the world lacks makes none either, but draws a hostile player
    /// (005abc7a), which the generator shows. The world's first unit, whose id is 0, is the
    /// target without its place or player (005abc54); Modify AI Military Target lists nothing at it
    /// (0046f3f8).
    #[test]
    fn a_military_group_is_aimed_at_a_listed_unit() {
        /// The unit listed, whether it lives, and what is posted: the player, point, kind and
        /// target's word.
        type Case = (u32, bool, Option<(u32, u32, u32, u32)>);
        const ENEMY: u32 = 0x0200_0000;
        let cases: [Case; 4] = [
            (ENEMY, true, Some((2, 8 << 16 | 7, 7, ENEMY))),
            (ENEMY, false, None),
            (0x0200_0063, true, None),
            (0, true, Some((0, 0, 2, u32::MAX))),
        ];
        let mut states = Vec::new();
        for (listed, lives, expected) in cases {
            let mut parts = Parts::new(0);
            parts.members[0] = listed;
            parts
                .objects
                .push(Object { members: Span { first: 0, count: 1 }, ..Object::default() });
            let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
            parts.objects.push(Object {
                owner_players: 7,
                unit_type: 1,
                count_min: 1,
                count_max: 10,
                ..Object::default()
            });
            let mut ai_objects = [0; AI_OBJECTS_MAX];
            ai_objects[0] = ai_object + 1;
            let aim =
                Effect { category: 6, players: 7, ai_object, ai_attack: true, ..Effect::default() };
            let group = Effect { kind: 1, ai_objects, ai_object_count: 1, ..aim };
            let mut fixture = Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(5);
            world.set_war(1, 2, true);
            world.set_war(1, 0, true);
            assert_eq!(world.spawn(0, 1, 5.5, 5.5, None), Ok(0), "the first unit");
            world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            assert_eq!(world.spawn(2, 1, 8.5, 7.5, None), Ok(ENEMY), "the enemy's");
            if !lives {
                let index = world.index_of(listed).unwrap();
                world.units[crate::map::index(index)].hit_points = 0;
            }
            let mut triggers = parts.triggers();
            triggers.members_used = 1;
            triggers.setup.humans = 1 << 2;
            triggers.ai_group_effect(&group, &mut world);
            let posted = |world: &World<'_>| {
                let mut words = Vec::new();
                world.scenario_orders.visit(&mut |word| words.push(word));
                (words[0] == 1)
                    .then(|| (words[1] >> 16 & 0xff, words[2], words[3] >> 8 & 0xff, words[6]))
            };
            assert_eq!(posted(&world), expected, "{listed:#x}, living {lives}");
            states.push(world.random_state());
            if listed == 0 {
                let friendly = Effect { ai_add: true, ai_attack: false, ..aim };
                triggers.ai_group_effect(&friendly, &mut world);
                assert!(world.tasks.of(1).is_empty(), "no task at it");
            } else if listed == ENEMY && lives {
                let _ = world.random_below(1);
                states.push(world.random_state());
                // Aboard a carrier it is found at the carrier's tile (005abc82).
                let index = crate::map::index(world.index_of(ENEMY).unwrap());
                world.units[index].held = true;
                world.units[index].ferry =
                    crate::transport::Ferry::Carried { transport: 0x0100_0000 };
                world.scenario_orders = crate::computer::scenario_ai::Orders::EMPTY;
                triggers.ai_group_effect(&group, &mut world);
                assert_eq!(posted(&world).map(|p| p.1), Some(3 << 16 | 3), "its holder's");
            }
        }
        let [living, drawn, dead, missing, first] = states[..] else { panic!("five") };
        assert_eq!((dead, first), (living, living), "nobody drawn");
        assert_eq!(missing, drawn, "one player drawn");
        assert_ne!(living, drawn, "a draw shows");
    }

    /// Modify AI Military Target at a dynamic object: it aims at the first still living of what
    /// the object last listed, not resolved again, and at the first listed when all are dead;
    /// removing finds the last task by the same id. With an enemy asked for (`+0x18a` set)
    /// nothing is added, as the object's owner is none.
    #[test]
    fn a_military_target_is_the_dynamic_objects_last_listing() {
        let mut parts = Parts::new(0);
        parts.members.resize(256, 0);
        let soldiers = Object {
            owner_players: 8,
            unit_type: 1,
            count_min: 1,
            count_max: 10,
            dynamic: true,
            ..Object::default()
        };
        parts.objects.push(soldiers);
        let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
        let add = Effect { category: 6, players: 7, ai_object, ai_add: true, ..Effect::default() };
        parts.effects.push(add);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        let soldiers = [3.5, 4.5].map(|x| world.spawn(2, 1, x, 3.5, None).unwrap());
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        triggers.reserve_listings();
        let at_enemies = Effect { ai_attack: true, ..add };
        triggers.ai_group_effect(&add, &mut world);
        assert!(world.tasks.of(1).is_empty(), "never listed: nobody to aim at");
        let (holds, listed) = triggers.resolve_in::<0>(ai_object, &mut world);
        assert_eq!((holds, listed), (true, 2), "both soldiers");
        let order = triggers.object_members(ai_object).to_vec();
        assert!(order.iter().all(|id| soldiers.contains(id)), "{order:?}");
        let aimed = |world: &World<'_>| world.tasks.of(1).last().map(|t| t.target);
        triggers.ai_group_effect(&at_enemies, &mut world);
        assert_eq!(aimed(&world), None, "an enemy is asked for, and the soldiers' owner is none");
        triggers.ai_group_effect(&add, &mut world);
        assert_eq!(world.tasks.of(1).len(), 1, "one task");
        let kill = |world: &mut World<'_>, id: u32| {
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
        };
        kill(&mut world, order[0]);
        let remove = Effect { ai_add: false, ..add };
        triggers.ai_group_effect(&remove, &mut world);
        assert_eq!(world.tasks.of(1).len(), 1, "the second's, not the first's");
        kill(&mut world, order[1]);
        triggers.ai_group_effect(&add, &mut world);
        assert_eq!(aimed(&world), Some(Some(order[0])), "the first listed, dead as it is");
        triggers.ai_group_effect(&remove, &mut world);
        assert_eq!(world.tasks.of(1).len(), 1, "its last task erased");
    }

    /// The last listing keeps every unit the object may list, so an aim finds the one living unit
    /// at its end behind 99 dead ones (`target_unit`). The effect adds without an enemy asked for
    /// (`FUN_0046f3a6`), so the players are at peace: with one, `FUN_0046f289` adds to the vector
    /// at `+0x20` that nothing reads, not to the list at `+0x10`.
    #[test]
    fn a_long_last_listing_is_kept_whole() {
        let mut parts = Parts::new(0);
        parts.members.resize(256, 0);
        parts.scratch.resize(128, 0);
        parts.objects.push(Object {
            owner_players: 8,
            unit_type: 1,
            count_min: 1,
            count_max: 200,
            dynamic: true,
            ..Object::default()
        });
        let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
        let aim = Effect { category: 6, players: 7, ai_object, ai_add: true, ..Effect::default() };
        parts.effects.push(aim);
        let mut fixture = Fixture::sized(12);
        fixture.make_room(128);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        let side = world.map().side();
        let mut placed = 0;
        for at in 0..side * side {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let (x, y) = ((at % side) as f32 + 0.5, (at / side) as f32 + 0.5);
            placed += u32::from(placed < 100 && world.spawn(2, 1, x, y, None).is_ok());
        }
        assert_eq!(placed, 100, "more than the old room of 64");
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        triggers.reserve_listings();
        assert_eq!(triggers.resolve_in::<0>(ai_object, &mut world), (true, 100));
        let order = triggers.object_members(ai_object).to_vec();
        assert_eq!(order.len(), 100, "every one kept");
        for id in &order[..99] {
            let index = world.index_of(*id).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
        }
        triggers.ai_group_effect(&aim, &mut world);
        assert_eq!(world.tasks.of(1).len(), 1, "one task");
        let aimed = world.tasks.of(1).last().map(|t| t.target);
        assert_eq!(aimed, Some(Some(order[99])), "the one still living");
    }

    /// A build with other rooms made the save: 64 places for each aimed object's last listing,
    /// whatever it may list, as every save before version 11 has and a later one says, for two
    /// such objects, of 100 units and of 5, with stored members before them and a frozen object's
    /// after. Read now, each object has the members it had, in its own room, and what follows
    /// goes after them. One whose rooms do not add up is refused.
    #[test]
    fn a_save_with_other_rooms_moves_to_these() {
        const OLDER: u32 = 64;
        // Where the objects' records begin, with no trigger before them.
        const RECORDS: usize = 24 + 8 + 1 + 12 + PLAYER_COUNT_MAX + 20;
        let build = || {
            let mut parts = Parts::new(0);
            parts.members.resize(512, 0);
            for (count_max, dynamic) in [(100, true), (5, true), (9, false)] {
                let kinds = Object { unit_type: 1, owner_players: 8, ..Object::default() };
                parts.objects.push(Object { count_max, dynamic, ..kinds });
                let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
                parts.effects.push(Effect { category: 6, ai_object, ..Effect::default() });
            }
            parts
        };
        let (mut older_parts, mut parts) = (build(), build());
        let last = parts.objects.len() - 1;
        let (mut older, mut triggers) = (older_parts.triggers(), parts.triggers());
        for each in [&mut older, &mut triggers] {
            // Three members a file stored, before the rooms.
            each.storage.members[..3].copy_from_slice(&[901, 902, 903]);
            each.members_used = 3;
            each.reserve_listings();
        }
        assert_eq!(triggers.members_used, 3 + 100 + 5, "a room each for all it lists");
        // As the build before had them: 64 places each, then the frozen object's.
        let rooms = [(last - 2, 3, 40), (last - 1, 3 + OLDER, 4), (last, 3 + 2 * OLDER, 9)];
        for (at, first, count) in rooms {
            let object = &mut older.storage.objects[at];
            object.members = Span { first, count };
            (object.listing_room, object.frozen) =
                if at == last { (0, true) } else { (OLDER, false) };
            for member in first..first + count {
                older.storage.members[crate::map::index(member)] = 1000 + member;
            }
        }
        older.members_used = 3 + 2 * OLDER + 9;
        let objects = older.storage.objects.len();
        let saved = |older: &Triggers<'_>, version: u32| {
            let mut bytes = vec![0u8; 1 << 16];
            let length = older.save(&mut bytes).unwrap() as usize;
            bytes.truncate(length);
            // Its rooms for members and for queued effects were that build's.
            bytes[16..20].copy_from_slice(&7u32.to_le_bytes());
            bytes[20..24].copy_from_slice(&7u32.to_le_bytes());
            if version < 11 {
                bytes[4..8].copy_from_slice(&version.to_le_bytes());
                // No room stood in an object's record, the four bytes that end each of 13.
                let end = RECORDS + 13 * objects;
                (1..=objects)
                    .for_each(|at| drop(bytes.drain(end - 13 * at + 9..end - 13 * at + 13)));
            }
            bytes
        };
        for version in [10, 11] {
            triggers.restore(&saved(&older, version)).unwrap();
            for (at, _, count) in rooms {
                let index = u32::try_from(at).unwrap();
                let members = triggers.object_members(index);
                assert_eq!(members, older.object_members(index), "object {at}");
                assert_eq!(members.len(), crate::map::index(count));
            }
            assert_eq!(triggers.storage.members[..3], [901, 902, 903], "the file's as they were");
            assert_eq!(triggers.members_used, 3 + 100 + 5 + 9, "and what follows, after them");
        }
        older.members_used = 3 + OLDER;
        for version in [10, 11] {
            assert!(triggers.restore(&saved(&older, version)).is_err(), "a room short");
        }
    }

    /// Set AI Variable (AI kind 5, `FUN_005b0581`) on the computer players of its spec: case 6
    /// leaves the attack frequency's range ordered and posts a re-timing for the computer
    /// players, and case 2 the difficulty; a human player of the spec is passed by.
    #[test]
    fn ai_variables_are_set_on_the_computer_players() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 0, ..Condition::default() });
        let frequency = Effect {
            category: 6,
            kind: 5,
            players: 7,
            ai_variable: 6,
            ai_land: 9,
            ai_second: 3,
            ..Effect::default()
        };
        let difficulty =
            Effect { category: 6, kind: 5, players: 8, ai_variable: 2, ..Effect::default() };
        parts.effects.push(frequency);
        parts.effects.push(difficulty);
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::And, 1), (0, Link::End, 2)]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 2;
        run(&mut world, &mut triggers, 30);
        assert!(world.ai_variables.any(), "set");
        assert!(world.ai_variables.lists(1), "player 1 has its range");
        assert!(!world.ai_variables.lists(2), "the human player has nothing");
        assert_eq!(world.ai_variables.difficulty(1, 1), 1, "the game's for player 1");
        let base = [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let mut attributes = base;
        let mut level = crate::computer::Difficulty::Medium;
        let mut direct = crate::computer::variables::Direct::default();
        world.ai_variables.apply(1, (&mut attributes, &base), &mut level, &mut direct);
        assert_eq!((attributes[6].first, attributes[6].second), (3, 9), "ordered");
        let (retimes, _) = world.ai_variables.take_retimes();
        assert_eq!(retimes, 1 << 1, "player 1's attack is re-timed");
    }

    /// The campaign runner's markers (`unported`): a trigger testing chat (simulated: nobody
    /// types) and an object with an area test the port does not run (3), and running an AI
    /// effect of kind 7 (no editor kind, so not ported), a victory and an AI toggle, reports the object and the AI
    /// effect, but neither the chat, the toggle nor the victory; it ends the game, and a trigger of toggles does not.
    #[test]
    fn unported_conditions_effects_and_objects_are_reported() {
        let mut parts = Parts::new(0);
        parts.conditions.push(Condition { kind: 7, ..Condition::default() });
        parts.objects.push(Object { area_test: 3, ..Object::default() });
        parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
        let unported = Effect { category: 6, kind: 7, ..Effect::default() };
        let won = Effect { category: 2, kind: 0, players: 6, ..Effect::default() };
        let toggle = Effect { category: 6, kind: 4, players: 7, ..Effect::default() };
        parts.effects.extend([unported, won, toggle]);
        let ending = parts.trigger(
            &[(false, Link::Or, 1), (false, Link::End, 2)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let quiet = parts.trigger(&[], &[(0, Link::End, 3)]);
        let triggers = parts.triggers();
        let mut found = Vec::new();
        triggers.unported(ending, &mut |u| found.push(u));
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(matches!(found[0], Unported::Object(o) if o.area_test == 3));
        assert_eq!(found[1], Unported::Effect(unported));
        triggers.unported(quiet, &mut |u| panic!("nothing unported: {u:?}"));
        assert!(triggers.ends_game(ending));
        assert!(!triggers.ends_game(quiet));
        assert!(!triggers.ends_game(quiet + 1), "no trigger past the list");
        assert_eq!(triggers.effect_record(1), Some(unported), "an event's effect, by index");
    }

    /// Player kinds 9, 6 and 10 for player 1: whole-map sight on and civilization points at
    /// once, sight off two seconds later.
    #[test]
    fn player_effects_reveal_the_map_and_give_points() {
        let mut parts = Parts::new(0);
        let player = |kind| Effect { category: 2, kind, players: 7, ..Effect::default() };
        parts.effects.push(player(9));
        parts.effects.push(Effect { civilization_points: 25, ..player(6) });
        parts.effects.push(player(10));
        parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, 1), (0, Link::And, 2), (2, Link::End, 3)],
        );
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert!(!world.sees_all(1), "nobody sees everything at first");
        assert!(!world.explored(1, (11, 11)), "nor has explored a corner with no units");
        let events = run(&mut world, &mut triggers, 10);
        assert!(world.sees_all(1), "kind 9 shows player 1 the map");
        assert!(world.explored(1, (11, 11)), "so the computer's site search finds it");
        assert!(!world.sees_all(2), "only the spec's player");
        assert_eq!(world.civilization_points(1), 25);
        assert!(events.iter().any(|e| e.kind == EventKind::Shown && e.effect == 1));
        run(&mut world, &mut triggers, 40);
        assert!(!world.sees_all(1), "kind 10 hides it again");
        assert!(!world.explored(1, (11, 11)), "and the corner is unexplored again");
        assert_eq!(world.civilization_points(1), 25, "points are given once");
    }

    /// Kind 8 sets a unit's first mark (attribute 17) and an object testing that mark within
    /// 3..=5 then holds; another tests hit points as a percentage of the maximum (25 of 50 is
    /// 50%), within and outside a range.
    #[test]
    fn marks_and_hit_points_are_tested_by_objects() {
        let mut parts = Parts::new(0);
        let fighters = Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 5,
            dynamic: true,
            ..Object::default()
        };
        let tested = |attribute, test, (low, high), percent| Object {
            attribute_test: test,
            attribute,
            attribute_low: low,
            attribute_high: high,
            attribute_percent: percent,
            ..fighters
        };
        parts.objects.push(fighters);
        parts.objects.push(tested(17, 1, (3, 5), false));
        parts.objects.push(tested(0, 1, (45, 55), true));
        parts.objects.push(tested(0, 2, (45, 55), true));
        for object in 1..=4 {
            parts.conditions.push(Condition { kind: 1, object, ..Condition::default() });
        }
        let mark = Effect {
            category: 1,
            kind: 8,
            object: 1,
            attribute: 17,
            attribute_operation: 2,
            attribute_value: 4,
            ..Effect::default()
        };
        parts.effects.push(mark);
        parts.effects.push(Effect { category: 2, kind: 9, players: 7, ..Effect::default() });
        parts.effects.push(Effect { category: 2, kind: 9, players: 8, ..Effect::default() });
        parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
        let marked = parts.trigger(&[(false, Link::End, 2)], &[(0, Link::End, 2)]);
        parts.trigger(&[(false, Link::And, 3), (true, Link::End, 4)], &[(0, Link::End, 3)]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.change_attribute(index, 0, (2, 25), false);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 10);
        assert_eq!(world.unit(id).unwrap().marks, [4, 0, 0], "set by kind 8");
        assert!(!triggers.trigger(marked).unwrap().fired, "the mark is seen from the next pass");
        assert!(world.sees_all(2), "50% is within 45..=55 and not outside it");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(marked).unwrap().fired, "the mark within 3..=5");
        assert!(world.sees_all(1));
    }

    /// Kind 8 on a listed unit with no hit points (`EESMEffect::SetObjectAttribute`,
    /// 005b1c37..005b1c4d): a frozen object passes over a body unless its class is a tree; a
    /// dynamic object, never frozen, changes every unit it lists. One body each: a felled tree
    /// under a plain object (frozen by its first resolve), and a soldier's body under an object
    /// naming the dying action, once not dynamic and once dynamic. Hit points are never given
    /// back to a body (005b8823 asks `0 < u+0x3c`).
    #[test]
    fn kind_eight_changes_a_body_unless_frozen_and_no_tree() {
        let marked = |class: u16, dynamic: bool, attribute: u32| {
            let mut parts = Parts::new(0);
            let object = Object {
                owner_players: 7,
                unit_type: u32::from(class),
                action: 6002,
                count_min: 1,
                count_max: 5,
                dynamic,
                ..Object::default()
            };
            parts.objects.push(object);
            parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
            parts.effects.push(Effect {
                category: 1,
                kind: 8,
                object: 1,
                attribute,
                attribute_operation: 2,
                attribute_value: 4,
                ..Effect::default()
            });
            parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 1)]);
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].is_tree = true;
            let mut world = fixture.world(1);
            let id = world.spawn(1, class, 5.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert!(!world.unit(id).unwrap().alive, "a body");
            let mut triggers = parts.triggers();
            run(&mut world, &mut triggers, 3);
            let unit = *world.unit(id).unwrap();
            assert_eq!(unit.hit_points, 0, "no hit points given back");
            unit.marks[0]
        };
        assert_eq!(marked(1, false, 17), 4, "a frozen object's felled tree");
        assert_eq!(marked(2, false, 17), 0, "a frozen object's body of no tree");
        assert_eq!(marked(2, true, 17), 4, "a dynamic object's body");
        assert_eq!(marked(2, true, 0), 0, "hit points: the unit's own none");
    }

    /// Proximity tests (`FUN_005b599a`) against player 1's fighter at (6.5, 6.5): citizen A at
    /// (5.5, 5.5) touches it diagonally (2 tiles squared), citizen B at (9.5, 6.5) is 9 away,
    /// just within the fighter's line of sight of 3, and citizen C at (4.5, 4.5) touches A and is 8
    /// from the fighter. The fighters' object is resolved in the middle of the citizens' queries
    /// and freezes there. An object whose proximity names an object that tests proximity itself
    /// resolves that one in the middle, two deep: the citizens touching a citizen who touches
    /// the fighter are C alone. A third level is not simulated.
    #[test]
    fn proximity_resolves_the_other_object_mid_query() {
        let mut parts = Parts::new(0);
        let units = |unit_type| Object {
            owner_players: 7,
            unit_type,
            count_min: 1,
            count_max: 5,
            ..Object::default()
        };
        let near = |test, mode, count_min, proximity_object| Object {
            proximity_test: test,
            proximity_mode: mode,
            proximity_object,
            count_min,
            dynamic: true,
            ..units(2)
        };
        parts.objects.push(units(1));
        // Touching: A only; so not two. Within sight: A, B and C. Not touching: B and C. Not in
        // sight: nobody. Touching object 2's (A): C. Touching object 7's: three deep.
        for object in [
            near(1, 2, 1, 1),
            near(1, 2, 2, 1),
            near(1, 0, 2, 1),
            near(2, 2, 1, 1),
            near(2, 0, 1, 1),
        ] {
            parts.objects.push(object);
        }
        parts.objects.push(near(1, 2, 1, 2));
        parts.objects.push(near(1, 2, 1, 7));
        let mut fired = Vec::new();
        for object in 2..=8 {
            parts.conditions.push(Condition { kind: 1, object, ..Condition::default() });
            let condition = u32::try_from(parts.conditions.len() - 1).unwrap();
            fired.push(parts.trigger(&[(false, Link::End, condition)], &[]));
        }
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let fighter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        world.spawn(1, 2, 9.5, 6.5, None).unwrap();
        world.spawn(1, 2, 4.5, 4.5, None).unwrap();
        let mut triggers = parts.triggers();
        assert!(!triggers.object_simulated(8), "proximity is followed two levels deep");
        assert!(triggers.object_simulated(2) && triggers.object_simulated(7));
        run(&mut world, &mut triggers, 1);
        let outcomes: Vec<bool> =
            fired.iter().map(|t| triggers.trigger(*t).unwrap().fired).collect();
        assert_eq!(outcomes, [true, false, true, true, false, true, false]);
        let fighters = triggers.storage.objects[1];
        assert!(fighters.frozen, "resolved and frozen in the middle of another query");
        assert_eq!(triggers.storage.members[fighters.members.range()], [fighter]);
    }

    /// The selection test (`+0x7c`) against player 1: a fighter is selected by player 1's
    /// command, and objects for "selected by every test player" and "by none" swap answers.
    #[test]
    fn objects_test_what_players_have_selected() {
        let mut parts = Parts::new(0);
        let fighters = |selection_test| Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 5,
            dynamic: true,
            selection_test,
            test_players: 7,
            ..Object::default()
        };
        parts.objects.push(fighters(1));
        parts.objects.push(fighters(2));
        parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
        parts.conditions.push(Condition { kind: 1, object: 2, ..Condition::default() });
        let selected = parts.trigger(&[(false, Link::End, 1)], &[]);
        let unselected = parts.trigger(&[(false, Link::End, 2)], &[]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert!(!triggers.trigger(selected).unwrap().fired, "nothing is selected at first");
        assert!(triggers.trigger(unselected).unwrap().fired);
        let select = crate::command::Action::Select { unit: id };
        let command =
            crate::command::Command { tick: world.tick(), player: 1, sequence: 0, action: select };
        world.submit(command).unwrap();
        run(&mut world, &mut triggers, 10);
        assert!(world.selected_by(1, id), "the command selects it");
        assert!(!world.selected_by(0, id), "for its sender alone");
        assert!(triggers.trigger(selected).unwrap().fired, "selected by player 1");
    }

    /// Resource and attribute ids 11 to 20 are each player's ten scenario variables
    /// (`EEPlayer+0xa44`): one firing sets player 1's variable 11 to 7 and adds 5 then
    /// subtracts 2 on variable 20; a condition comparing variable 11 with 7 holds from the next
    /// pass, and player 2's variables stay 0.
    #[test]
    fn resource_effects_drive_the_scenario_variables() {
        let mut parts = Parts::new(0);
        let change = |resource, resource_operation, resource_amount| Effect {
            category: 2,
            kind: 4,
            players: 7,
            resource,
            resource_operation,
            resource_amount,
            ..Effect::default()
        };
        parts.effects.push(change(11, 0, 7));
        parts.effects.push(change(20, 1, 5));
        parts.effects.push(change(20, 2, 2));
        parts.effects.push(Effect { category: 2, kind: 9, players: 7, ..Effect::default() });
        let equal = Condition {
            kind: 2,
            players: 7,
            attribute: 11,
            comparison: 2,
            value: 7,
            ..Condition::default()
        };
        parts.conditions.push(equal);
        parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let compared = parts.trigger(&[(false, Link::End, 1)], &[(0, Link::End, 4)]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert!(equal.supported(), "a variable is a simulated attribute");
        assert!(triggers.storage.effects[1..].iter().all(Effect::supported), "and a resource");
        run(&mut world, &mut triggers, 10);
        assert_eq!((world.variable(1, 0), world.variable(1, 9)), (7, 3), "set, added, taken");
        assert_eq!(world.variable(2, 0), 0, "only the spec's player");
        assert!(!triggers.trigger(compared).unwrap().fired, "seen from the next pass");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(compared).unwrap().fired, "variable 11 is 7");
        assert!(world.sees_all(1));
    }

    /// Game effect kind 0 sets the hour and kind 1 the day's cycle (`crate::day`); a game
    /// condition testing the hour holds from its bound on: at hour 20, a bound of 20 holds and
    /// one of 21 does not, and the hour is seen from the next pass.
    #[test]
    fn the_hour_is_set_and_tested() {
        let mut parts = Parts::new(0);
        parts.effects.push(Effect { category: 5, kind: 0, speed_setting: 20, ..Effect::default() });
        parts.effects.push(Effect { category: 5, kind: 1, cycle_setting: 1, ..Effect::default() });
        let from =
            |hour_bound| Condition { kind: 6, test_hour: true, hour_bound, ..Condition::default() };
        parts.conditions.push(from(20));
        parts.conditions.push(from(21));
        parts.trigger(&[(false, Link::End, 0)], &[(0, Link::And, 1), (0, Link::End, 2)]);
        let at_twenty = parts.trigger(&[(false, Link::End, 1)], &[]);
        let at_twenty_one = parts.trigger(&[(false, Link::End, 2)], &[]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert!(from(20).supported(), "the hour is simulated");
        assert_eq!(world.hour(), 14, "a world starts at two in the afternoon");
        run(&mut world, &mut triggers, 1);
        assert_eq!(world.hour(), 20, "set by the effect");
        assert!(world.day_cycles(), "and the day cycles");
        assert!(!triggers.trigger(at_twenty).unwrap().fired, "seen from the next pass");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(at_twenty).unwrap().fired, "20 is from 20 on");
        assert!(!triggers.trigger(at_twenty_one).unwrap().fired, "but not from 21");
    }

    /// A game condition's window of seconds (`FUN_005aa80b` case 6) compares the clock times
    /// 0.001f, unrounded: 1000 ms is inside a window from 1 s (the product is a little over 1),
    /// 2950 ms inside one to 3 s, and 3000 ms already past its end, where a division by 1000
    /// would have said inside.
    #[test]
    fn a_window_ends_just_before_its_last_thousand_milliseconds() {
        let mut parts = Parts::new(0);
        let window = Condition {
            kind: 6,
            test_window: true,
            window_start_seconds: 1,
            window_end_seconds: 3,
            ..Condition::default()
        };
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        let mut triggers = parts.triggers();
        for (clock, inside) in [(950.0, false), (1000.0, true), (2950.0, true), (3000.0, false)] {
            triggers.clock_ms = clock;
            assert_eq!(triggers.game_holds(&window, &world), inside, "at {clock} ms");
        }
    }

    /// A chat condition (kind 7) holds when the line said since the last pass contains its
    /// text, whatever the case (`crate::chat`): nothing typed, it waits; a chat command from
    /// player 1 fills the buffer, the next pass fires the trigger, and the pass empties it.
    #[test]
    fn a_chat_condition_reads_the_line_typed() {
        let mut parts = Parts::new(0);
        let needle = crate::chat::Needle::new(b"help");
        parts.conditions.push(Condition { kind: 7, chat: needle, ..Condition::default() });
        let asked = parts.trigger(&[(false, Link::End, 1)], &[]);
        assert!(parts.conditions[1].supported(), "chat is simulated");
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 12);
        assert!(!triggers.trigger(asked).unwrap().fired, "nobody typed");
        let line = crate::chat::Line::new(b"Send HELP please").unwrap();
        let action = crate::command::Action::Chat { line };
        let command =
            crate::command::Command { tick: world.tick(), player: 1, sequence: 0, action };
        world.submit(command).unwrap();
        world.step();
        assert_eq!(world.chat().bytes(), line.bytes(), "the buffer holds the line");
        run(&mut world, &mut triggers, 12);
        assert!(triggers.trigger(asked).unwrap().fired, "the line holds the text");
        assert!(world.chat().bytes().is_empty(), "the pass forgot it");
    }

    /// Resource ids 21 to 30 are the tributes by resource (`TriggerChangeResource_005ac7f5`):
    /// odd ids sent, even ids received, by stockpile slot. Setting writes the word and reports
    /// the statistic (17 sent, 18 received); adding and taking go through
    /// `AddTributeStatistic_004c00d8`, raising both. Condition attribute 24 reads word 6.
    #[test]
    fn resource_effects_drive_the_tributes() {
        let mut parts = Parts::new(0);
        let change = |resource, resource_operation, resource_amount| Effect {
            category: 2,
            kind: 4,
            players: 7,
            resource,
            resource_operation,
            resource_amount,
            ..Effect::default()
        };
        parts.effects.push(change(24, 0, 9));
        parts.effects.push(change(21, 1, 5));
        parts.effects.push(change(21, 2, 2));
        let received = Condition {
            kind: 2,
            players: 7,
            attribute: 24,
            comparison: 3,
            value: 9,
            ..Condition::default()
        };
        parts.conditions.push(received);
        parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let compared = parts.trigger(&[(false, Link::End, 1)], &[]);
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        assert!(
            received.supported() && triggers.storage.effects[1..].iter().all(Effect::supported)
        );
        run(&mut world, &mut triggers, 10);
        assert_eq!(
            (world.tribute(1, 24), world.tribute(1, 21)),
            (Some(9), Some(3)),
            "set, added, taken"
        );
        let statistics = world.player(1).unwrap().statistics;
        assert_eq!(statistics.last(crate::statistics::TRIBUTE_RECEIVED), 9, "reported");
        assert_eq!(statistics.last(crate::statistics::TRIBUTE_SENT), 3, "raised and lowered");
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(compared).unwrap().fired, "attribute 24 is 9");
    }

    /// Kind 2 comparing players (`+0x85`): player 1's variable 11 against the other spec's
    /// variable 12. With the other spec every player (5: players 1 and 2) every comparison must
    /// hold; with an any-spec of computers (4: player 2) one must. A spec naming nobody fails.
    #[test]
    fn players_compare_attributes_with_other_players() {
        let mut parts = Parts::new(0);
        let against = |other_players, comparison| Condition {
            kind: 2,
            players: 7,
            attribute: 11,
            comparison,
            compare_players: true,
            other_players,
            other_attribute: 12,
            ..Condition::default()
        };
        parts.conditions.push(against(5, 4));
        parts.conditions.push(against(4, 4));
        parts.conditions.push(against(5, 1));
        parts.conditions.push(against(3, 1));
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.change_variable(1, 0, true, 5);
        world.change_variable(1, 1, true, 4);
        world.change_variable(2, 1, true, 6);
        let mut triggers = parts.triggers();
        assert!(triggers.storage.conditions[1..].iter().all(Condition::supported));
        assert!(!triggers.condition(1, &mut world), "5 > 4 but not 5 > 6");
        assert!(!triggers.condition(2, &mut world), "player 2's 6 is not below 5");
        assert!(!triggers.condition(3, &mut world), "5 <= 4 fails, so the every-spec fails");
        assert!(!triggers.condition(4, &mut world), "no other human to compare with");
        world.change_variable(2, 1, true, 3);
        assert!(triggers.condition(1, &mut world), "5 > 4 and 5 > 3");
        assert!(triggers.condition(2, &mut world), "5 > 3 for the computer");
    }

    /// The action test (`+0x78`) on player 1's two fighters, unscripted here: one is ordered to
    /// move, so only the other is doing Idle (5000). An object naming a dying action (6002)
    /// lists the dead: a third fighter, killed, is listed once its body rots (UnitRotting), and
    /// no longer once it is deleted.
    #[test]
    fn objects_test_what_units_are_doing() {
        let mut parts = Parts::new(0);
        let doing = |action_test, action| Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 5,
            dynamic: true,
            action_test,
            action,
            ..Object::default()
        };
        parts.objects.push(doing(1, 5000));
        parts.objects.push(doing(2, 5000));
        parts.objects.push(doing(1, 6002));
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let idle = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mover = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.order_move(1, mover, (8, 5));
        let mut triggers = parts.triggers();
        assert!(triggers.object_simulated(3), "a dying action lists the dead");
        let listed = |triggers: &mut Triggers<'_>, world: &mut World<'_>, object| {
            let (_, listed) = triggers.resolve(object, world);
            let positions = &triggers.storage.scratch[..crate::map::index(listed)];
            positions.iter().map(|p| world.units()[crate::map::index(*p)].id).collect::<Vec<_>>()
        };
        assert_eq!(listed(&mut triggers, &mut world, 1), [idle], "doing Idle");
        assert_eq!(listed(&mut triggers, &mut world, 2), [mover], "doing something else");
        assert!(listed(&mut triggers, &mut world, 3).is_empty(), "nobody rots yet");
        let fallen = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let at = world.index_of(fallen).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.kill(at);
        world.body_turn(at);
        assert!(listed(&mut triggers, &mut world, 3).is_empty(), "it rots its resources first");
        world.body_turn(at);
        assert_eq!(listed(&mut triggers, &mut world, 3), [fallen], "its body rots");
        assert_eq!(listed(&mut triggers, &mut world, 1), [idle], "the dead are not Idle");
        for _ in 0..100 {
            world.step();
        }
        assert!(listed(&mut triggers, &mut world, 3).is_empty(), "the body is gone");
    }

    /// What `random_shuffle` (00440311) leaves of `list` from the generator's `state`.
    fn shuffled_from(state: u32, list: &[u32]) -> Vec<u32> {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.random = rts_engine::random::Random::with_state(state);
        let mut list = list.to_vec();
        for at in 1..list.len() {
            let drawn = world.random_below(u32::try_from(at + 1).unwrap());
            list.swap(at, crate::map::index(drawn));
        }
        list
    }

    /// An object's units are shuffled from their player's list's order (005b5cae walks `+0x450`):
    /// of fighters with serials 1, 2 and 129, the last made stands second, behind the first of
    /// its bucket. One with a parent takes the parent's own list, already shuffled and cut, and
    /// shuffles it again.
    #[test]
    fn objects_list_units_in_their_players_lists_order() {
        let mut parts = Parts::new(0);
        let fighters = |parent, count_max| Object {
            owner_players: 7,
            unit_type: 1,
            parent,
            count_min: 1,
            count_max,
            dynamic: true,
            ..Object::default()
        };
        parts.objects.push(fighters(0, 9));
        parts.objects.push(fighters(0, 2));
        parts.objects.push(fighters(2, 9));
        let mut fixture = Fixture::new();
        for seed in 0..8 {
            let mut world = fixture.world(seed);
            let [first, second, third] = [(1u32, 3.5), (2, 6.5), (129, 9.5)].map(|(serial, x)| {
                let id = 1 << 24 | serial;
                world.spawn_with_id(1, 1, (x, 5.5), None, id).unwrap();
                world.index_of(id).unwrap()
            });
            let order = [first, third, second];
            assert!(world.owner_list(1).eq(order), "a bucket holds 1 and 129");
            let mut triggers = parts.triggers();
            let mut resolved = |world: &mut World<'_>, object| {
                let (holds, listed) = triggers.resolve(object, world);
                assert!(holds, "units listed");
                triggers.storage.scratch[..crate::map::index(listed)].to_vec()
            };
            let state = world.random_state();
            assert_eq!(resolved(&mut world, 1), shuffled_from(state, &order), "seed {seed}");
            let state = world.random_state();
            let listed = resolved(&mut world, 3);
            let parent = shuffled_from(state, &order);
            world.random = rts_engine::random::Random::with_state(state);
            let _ = resolved(&mut world, 2);
            let after = world.random_state();
            assert_eq!(listed, shuffled_from(after, &parent[..2]), "the parent's two again");
        }
    }

    /// Specs 1 and 2 name their players in the order their shuffle leaves them, which is the
    /// order their units are listed in; the other specs stay ascending.
    #[test]
    fn a_shuffled_spec_names_its_players_in_the_shuffle_s_order() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut moved = false;
        for seed in 0..8 {
            let mut world = fixture.world(seed);
            let triggers = parts.triggers();
            let computers = world.player_count();
            let ascending: Vec<u32> = (1..u32::from(computers)).collect();
            let named = |spec, world: &mut World<'_>| {
                let players = triggers.players(spec, world, Pick::Every);
                players.iter().map(u32::from).collect::<Vec<u32>>()
            };
            let people = named(3, &mut world).len();
            let state = world.random_state();
            let listed = named(2, &mut world);
            assert_eq!(listed, shuffled_from(state, &ascending[people..]), "seed {seed}");
            moved |= listed[..] != ascending[people..];
            assert_eq!(named(6, &mut world), ascending, "every player ascending");
        }
        assert!(moved, "some seed moves them");
    }

    /// Build Object (category 6, kind 2, 005ab55d) asks its spec for one player: every computer
    /// (2) is the one the shuffle puts first, and only any computer (4) is each of them, from
    /// the last. Each one's place, hostile player and count are its own draws.
    #[test]
    fn ai_groups_go_to_the_players_effects_name() {
        use crate::computer::scenario_ai::{ORDER_WORDS, random_hostile};
        let mut parts = Parts::new(0);
        parts.objects.push(Object {
            unit_type: 1,
            count_min: 1,
            count_max: 100,
            ..Object::default()
        });
        let ai_object = u32::try_from(parts.objects.len() - 1).unwrap();
        let mut fixture = Fixture::new();
        fixture.players = 4;
        fixture.classes[1].editor_listed = true;
        let mut drawn_players = 0u32;
        for (seed, spec) in (0..8).map(|s| s * 7919).flat_map(|seed| [(seed, 2u32), (seed, 4)]) {
            let build =
                Effect { category: 6, kind: 2, players: spec, ai_object, ..Effect::default() };
            let mut world = fixture.world(seed);
            let mut triggers = parts.triggers();
            triggers.setup.humans = 1 << 1;
            let state = world.random_state();
            triggers.ai_group_effect(&build, &mut world);
            let mut words = Vec::new();
            world.scenario_orders.visit(&mut |word| words.push(word));
            let wanted = |order: &[u32]| (order[0] & 0xff, order[4]);
            let posted: Vec<(u32, u32)> = words[1..].chunks(ORDER_WORDS).map(wanted).collect();
            world.random = rts_engine::random::Random::with_state(state);
            let named: Vec<u8> =
                if spec == 2 { vec![shuffled(0b1100, &mut world)[0]] } else { vec![3, 2] };
            let mut expected = Vec::new();
            let mut town_owner = None;
            for player in named {
                let _ = ai::first_town_or_area(&mut world, player, &mut town_owner);
                let _ = random_hostile(&mut world, player);
                let drawn = effects::draw_range(&mut world, 1, 100);
                expected.push((u32::from(player), u32::try_from(drawn).unwrap()));
            }
            assert_eq!(posted, expected, "seed {seed}, spec {spec}");
            drawn_players |= u32::from(spec == 2) << posted[0].0;
        }
        assert_eq!(drawn_players, 0b1100, "either computer is drawn");
    }

    /// The other effects ask the same way: an AI toggle for every computer turns one drawn
    /// computer's, and a class attribute for an object of every computer's changes one's class.
    #[test]
    fn toggles_and_class_changes_go_to_one_drawn_player() {
        let mut parts = Parts::new(0);
        parts.objects.push(Object { owner_players: 2, unit_type: 1, ..Object::default() });
        let toggle = Effect {
            category: 6,
            kind: 4,
            players: 2,
            ai_toggle: 3,
            ai_on: true,
            ..Effect::default()
        };
        let class = Effect {
            category: 1,
            kind: 12,
            object: 1,
            attribute: 33,
            attribute_operation: 2,
            attribute_value: 77,
            ..Effect::default()
        };
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut seen = [0u32; 2];
        for seed in (0..8).map(|s| s * 7919) {
            let mut world = fixture.world(seed);
            let mut triggers = parts.triggers();
            triggers.setup.humans = 1 << 1;
            for player in 1..4 {
                world.ai_toggles[player] = 0;
            }
            let before: Vec<_> = (2..4u8).map(|p| *world.kind(p, 1)).collect();
            triggers.ai_effect((0, &toggle), &mut world);
            let on = (1..4u8).filter(|p| world.ai_toggle(*p, 1 << 3)).fold(0, |m, p| m | 1 << p);
            triggers.class_effect((0, &class), &mut world);
            let changed = (2..4u8)
                .zip(&before)
                .filter(|(p, old)| world.kind(*p, 1) != *old)
                .fold(0, |m, (p, _)| m | 1 << p);
            for (seen, mask) in seen.iter_mut().zip([on, changed]) {
                assert!(u32::count_ones(mask) == 1 && mask & !0b1100 == 0, "{seed}: {mask:b}");
                *seen |= mask;
            }
        }
        assert_eq!(seen, [0b1100; 2], "either computer is drawn");
    }

    /// Every player of the fixture at war with every other.
    fn all_at_war(world: &mut World<'_>) {
        for player in 0..world.player_count() {
            for other in (0..world.player_count()).filter(|o| *o != player) {
                world.set_war(player, other, true);
            }
        }
    }

    /// Condition kind 5 (005aa916): an any-spec of others needs one with the stance, others
    /// that name nobody fail, a player is at peace with itself, and, as built, a spec of others
    /// that is not an any-spec holds for the first player walked alone.
    #[test]
    fn stances_are_tested_as_built() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(1);
        let mut parts = Parts::new(0);
        let mut triggers = parts.triggers();
        triggers.setup.humans = 1 << 1;
        let stance = |players, other_players, stance| Condition {
            kind: 5,
            players,
            other_players,
            stance,
            ..Condition::default()
        };
        all_at_war(&mut world);
        assert!(triggers.diplomacy_holds(&stance(7, 8, 1), &mut world), "player 1 on player 2");
        assert!(!triggers.diplomacy_holds(&stance(7, 5, 1), &mut world), "not on itself");
        assert!(triggers.diplomacy_holds(&stance(7, 7, 0), &mut world), "at peace with itself");
        assert!(!triggers.diplomacy_holds(&stance(7, 15, 1), &mut world), "nobody is player 9");
        assert!(triggers.diplomacy_holds(&stance(4, 7, 1), &mut world), "the first computer");
        assert!(!triggers.diplomacy_holds(&stance(2, 7, 1), &mut world), "the second is not read");
        world.set_war(1, 2, false);
        assert!(triggers.diplomacy_holds(&stance(7, 4, 1), &mut world), "one of the computers");
        world.set_war(2, 1, false);
        assert!(!triggers.diplomacy_holds(&stance(4, 7, 1), &mut world), "only the first is read");
    }

    /// Player effect 3 (005aea13): the others' spec is resolved for each player in turn, so
    /// two computers make peace each with a player of its own draw.
    #[test]
    fn each_player_draws_its_own_peace() {
        let mut fixture = Fixture::new();
        fixture.players = 4;
        let peace =
            Effect { category: 2, kind: 3, players: 4, other_players: 6, ..Effect::default() };
        let mut apart = false;
        for seed in 0..8 {
            let mut world = fixture.world(seed);
            let mut parts = Parts::new(0);
            let mut triggers = parts.triggers();
            triggers.setup.humans = 1 << 1;
            all_at_war(&mut world);
            let state = world.random_state();
            triggers.player_effect((0, &peace), &mut world, &mut |_, _| {});
            let stances: Vec<Vec<bool>> =
                (2..4u8).map(|p| (0..4u8).map(|o| world.at_war(p, o)).collect()).collect();
            world.random = rts_engine::random::Random::with_state(state);
            let drawn: Vec<u32> = (2..4).map(|_| world.random_integer(1, 3)).collect();
            for (player, (stances, drawn)) in (2..4u32).zip(stances.iter().zip(&drawn)) {
                for (other, war) in (0..4u32).zip(stances) {
                    let expected = other != player && other != *drawn;
                    assert_eq!(*war, expected, "seed {seed}: player {player} on {other}");
                }
            }
            apart |= drawn[0] != drawn[1];
        }
        assert!(apart, "some seed gives them different players");
    }

    /// Unit attributes 60 and 66 (`FUN_005b6fa0`): a fighter's top speed of 2 tiles a second
    /// reads 40, and 60 (150% of its class's) once a class change adds 1; a town center's
    /// footprint side reads 3, and as a percentage always 100.
    #[test]
    fn objects_test_speed_and_footprint() {
        let mut parts = Parts::new(0);
        let tested = |unit_type, attribute, (low, high), percent| Object {
            owner_players: 7,
            unit_type,
            count_min: 1,
            count_max: 5,
            dynamic: true,
            attribute_test: 1,
            attribute,
            attribute_low: low,
            attribute_high: high,
            attribute_percent: percent,
            ..Object::default()
        };
        parts.objects.push(tested(1, 60, (40, 40), false));
        parts.objects.push(tested(1, 60, (60, 60), false));
        parts.objects.push(tested(1, 60, (150, 150), true));
        parts.objects.push(tested(4, 66, (3, 3), false));
        parts.objects.push(tested(4, 66, (100, 100), true));
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let mut triggers = parts.triggers();
        let holds = |triggers: &mut Triggers<'_>, world: &mut World<'_>| {
            (1..=5).map(|object| triggers.resolve(object, world).0).collect::<Vec<_>>()
        };
        assert_eq!(holds(&mut triggers, &mut world), [true, false, false, true, true]);
        // Kind 12's attribute 38 adds a twentieth of its value to the top speed.
        world.change_class_attribute((1, 1), 38, (0, 20), false);
        assert_eq!(holds(&mut triggers, &mut world), [false, true, true, true, true]);
    }

    /// The visibility test (`+0x74`) for player 1, whose fighter at (2.5, 5.5) sees 3 tiles:
    /// player 2's fighter next to it is seen, the one in the far corner is not, and a town
    /// center whose footprint reaches into that sight is seen though its centre is outside.
    #[test]
    fn objects_test_what_players_see() {
        let mut parts = Parts::new(0);
        let seen = |unit_type, visibility_test| Object {
            owner_players: 8,
            unit_type,
            count_min: 1,
            count_max: 5,
            dynamic: true,
            visibility_test,
            test_players: 7,
            ..Object::default()
        };
        parts.objects.push(seen(1, 1));
        parts.objects.push(seen(1, 2));
        parts.objects.push(seen(4, 1));
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.spawn(1, 1, 2.5, 5.5, None).unwrap();
        let near = world.spawn(2, 1, 3.5, 5.5, None).unwrap();
        let far = world.spawn(2, 1, 9.5, 5.5, None).unwrap();
        world.spawn(2, 4, 6.5, 5.5, None).unwrap();
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert!(world.map().visibility(1, 5, 5) >= 2, "the footprint's edge is in sight");
        assert!(world.map().visibility(1, 6, 5) < 2, "its centre is not");
        let listed = |triggers: &mut Triggers<'_>, world: &mut World<'_>, object| {
            let (_, listed) = triggers.resolve(object, world);
            let positions = &triggers.storage.scratch[..crate::map::index(listed)];
            positions.iter().map(|p| world.units()[crate::map::index(*p)].id).collect::<Vec<_>>()
        };
        assert_eq!(listed(&mut triggers, &mut world, 1), [near], "seen by player 1");
        assert_eq!(listed(&mut triggers, &mut world, 2), [far], "not seen");
        assert_eq!(listed(&mut triggers, &mut world, 3).len(), 1, "the footprint is seen");
    }

    #[test]
    fn a_frozen_object_watches_its_members_die() {
        let mut parts = Parts::new(0);
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 5,
            ..Object::default()
        });
        parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
        parts.effects.push(Effect { category: 2, kind: 2, players: 7, ..Effect::default() });
        parts.trigger(&[(true, Link::End, 1)], &[(0, Link::End, 1)]);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        let object = triggers.storage.objects[1];
        assert!(object.frozen && object.members.count == 1, "{object:?}");
        world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        run(&mut world, &mut triggers, 10);
        assert_eq!(triggers.outcome(1), Outcome::Playing);
        world.remove(world.index_of(first).unwrap());
        let events = run(&mut world, &mut triggers, 10);
        assert_eq!(triggers.outcome(1), Outcome::Lost, "the only member died");
        assert!(events.iter().any(|e| e.kind == EventKind::Lost && e.players == 1 << 1));
    }

    /// A frozen object still applies its tests to its members (Waterloo's "Duke of Wellington
    /// in Brit Camp" holds only once he is in the camp): the same living member makes the
    /// condition false outside the area and true inside it, whatever the owner spec says.
    #[test]
    fn a_frozen_object_still_tests_its_members() {
        for (x_min, inside) in [(10, false), (0, true)] {
            let mut parts = Parts::new(0);
            parts.areas.push(Area { x_min, y_min: 0, x_max: 12, y_max: 12, ..Area::default() });
            parts.objects.push(Object {
                owner_players: 0,
                count_min: 3,
                count_max: 3,
                frozen: true,
                members: Span { first: 0, count: 1 },
                area_test: 1,
                area: 2,
                ..Object::default()
            });
            parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
            let tested = parts.trigger(&[(false, Link::End, 1)], &[]);
            let mut fixture = Fixture::new();
            let mut world = fixture.world(1);
            parts.members[0] = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let mut triggers = parts.triggers();
            triggers.members_used = 1;
            run(&mut world, &mut triggers, 1);
            assert_eq!(triggers.trigger(tested).unwrap().fired, inside, "area from {x_min}");
            assert_eq!(triggers.storage.objects[1].members.count, 1, "the member lives");
        }
    }

    /// Resource effects name stockpiles as the original does: resource 5 is food (slot 2),
    /// and operations set, add or subtract.
    #[test]
    fn resource_effects_set_add_and_subtract() {
        let mut parts = Parts::new(0);
        let effect = |resource_operation, resource_amount| Effect {
            category: 2,
            kind: 4,
            players: 7,
            resource: 5,
            resource_operation,
            resource_amount,
            ..Effect::default()
        };
        parts.effects.extend([effect(0, 100), effect(1, 30), effect(2, 50)]);
        parts.trigger(
            &[(false, Link::End, 0)],
            &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
        );
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let mut triggers = parts.triggers();
        run(&mut world, &mut triggers, 1);
        assert_eq!(world.player(1).unwrap().stockpile[2], 80, "100 set, 30 added, 50 taken");
        assert_eq!(world.player(1).unwrap().stockpile[3..], [0; 4]);
    }

    /// Trigger state saved mid-game with the world and restored into a second copy runs on in
    /// step: a looping trigger adds food every pass, another waits two seconds and then queues
    /// a delayed effect; the save is made between them. Bad saves are errors.
    #[test]
    fn saved_triggers_run_on_exactly() {
        let build = || {
            let mut parts = Parts::new(0);
            let add = Effect {
                category: 2,
                kind: 4,
                players: 7,
                resource: 5,
                resource_operation: 1,
                resource_amount: 10,
                ..Effect::default()
            };
            parts.effects.push(add);
            let every = parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
            parts.triggers[crate::map::index(every)].looping = true;
            let later = parts.trigger(&[(false, Link::End, 0)], &[(3, Link::End, 1)]);
            parts.triggers[crate::map::index(later)].hold_seconds = 2;
            parts
        };
        let (mut first_parts, mut second_parts) = (build(), build());
        let (mut first_fixture, mut second_fixture) = (Fixture::new(), Fixture::new());
        let (mut first_world, mut second_world) = (first_fixture.world(4), second_fixture.world(4));
        let (mut first, mut second) = (first_parts.triggers(), second_parts.triggers());
        run(&mut first_world, &mut first, 45);
        let mut bytes = vec![0u8; 4096];
        let length = first.save(&mut bytes).unwrap() as usize;
        let mut world_bytes = vec![0u8; 1 << 20];
        let world_length = crate::save::save(&first_world, &mut world_bytes).unwrap() as usize;
        crate::save::load(&mut second_world, &world_bytes[..world_length]).unwrap();
        for cut in 0..length {
            assert!(second.restore(&bytes[..cut]).is_err(), "{cut}");
        }
        second.restore(&bytes[..length]).unwrap();
        assert_eq!(second.hash(second_world.checksum()), first.hash(first_world.checksum()));
        let digest = crate::digest::Digest::of(&second_world).with_triggers(&second);
        assert_eq!(digest, crate::digest::Digest::of(&first_world).with_triggers(&first));
        for _ in 0..120 {
            run(&mut first_world, &mut first, 1);
            run(&mut second_world, &mut second, 1);
            assert_eq!(second.hash(second_world.checksum()), first.hash(first_world.checksum()));
            let digest = crate::digest::Digest::of(&second_world).with_triggers(&second);
            assert_eq!(digest, crate::digest::Digest::of(&first_world).with_triggers(&first));
        }
        assert!(
            first_world.player(1).unwrap().stockpile[2] > 100,
            "the looping trigger kept adding"
        );
    }

    /// A cinematic does not end while a message shows or waits (`EESMEffect::Execute`, game
    /// kind 5): a cinematic trigger starts one, queues a three-second message for player 1
    /// and asks for its end, all at once on the first pass (50 ms). The message shows from the
    /// next tick until 3050 ms; the end is kept queued and tried every pass, and succeeds on
    /// the first pass after the message is done, at 3550 ms. A save taken while the message
    /// shows continues exactly.
    #[test]
    fn a_cinematic_ends_only_after_its_messages() {
        let build = || {
            let mut parts = Parts::new(0);
            for (category, kind) in [(5, 4), (4, 2), (5, 5)] {
                let message_seconds = 3;
                let effect = Effect {
                    category,
                    kind,
                    media_players: 7,
                    message_seconds,
                    // At speed 1, the cinematic's clock keeps the ticks' time.
                    speed_setting: 9,
                    ..Effect::default()
                };
                parts.effects.push(effect);
            }
            let scene = parts.trigger(
                &[(false, Link::End, 0)],
                &[(0, Link::And, 1), (0, Link::And, 2), (0, Link::End, 3)],
            );
            parts.triggers[crate::map::index(scene)].cinematic = true;
            parts
        };
        let (mut first_parts, mut second_parts) = (build(), build());
        let (mut first_fixture, mut second_fixture) = (Fixture::new(), Fixture::new());
        let (mut world, mut second_world) = (first_fixture.world(2), second_fixture.world(2));
        let (mut triggers, mut second) = (first_parts.triggers(), second_parts.triggers());
        run(&mut world, &mut triggers, 1);
        assert!(triggers.cinematic(), "started");
        assert_eq!((triggers.dialogs().0.len(), triggers.pending), (1, 1), "queued and kept");
        run(&mut world, &mut triggers, 1);
        assert_eq!(triggers.dialogs(), (&[][..], Some(3050.0)), "shows until 3050 ms");
        run(&mut world, &mut triggers, 18);
        let mut bytes = vec![0u8; 4096];
        let length = triggers.save(&mut bytes).unwrap() as usize;
        let mut world_bytes = vec![0u8; 1 << 20];
        let world_length = crate::save::save(&world, &mut world_bytes).unwrap() as usize;
        crate::save::load(&mut second_world, &world_bytes[..world_length]).unwrap();
        second.restore(&bytes[..length]).unwrap();
        assert_eq!(second.hash(second_world.checksum()), triggers.hash(world.checksum()));
        let digest = crate::digest::Digest::of(&second_world).with_triggers(&second);
        assert_eq!(digest, crate::digest::Digest::of(&world).with_triggers(&triggers));
        run(&mut world, &mut triggers, 50);
        run(&mut second_world, &mut second, 50);
        assert!(!triggers.cinematic_ending(), "still waiting at 3500 ms");
        assert_eq!(triggers.dialogs(), (&[][..], None), "the message is done");
        run(&mut world, &mut triggers, 1);
        run(&mut second_world, &mut second, 1);
        assert!(triggers.cinematic_ending(), "ended on the pass at 3550 ms");
        assert_eq!(triggers.pending, 0, "the end left the queue");
        assert_eq!(second.hash(second_world.checksum()), triggers.hash(world.checksum()));
        let digest = crate::digest::Digest::of(&second_world).with_triggers(&second);
        assert_eq!(digest, crate::digest::Digest::of(&world).with_triggers(&triggers));
    }

    /// A tree an effect kills or removes is queued for delete with its wood on it
    /// (`DestroyObjectUnits_005af26f`: a unit without a world-list node), so the way through it
    /// is open (Young Alexander's trigger 10 clears the woods before the stables). One only
    /// felled still stands in the way.
    #[test]
    fn a_tree_removed_by_an_effect_no_longer_blocks() {
        for kind in [3, 4] {
            let mut fixture = Fixture::new();
            let class = &mut fixture.classes[3];
            (class.unit_class, class.resource_type, class.blocks) = (1, 3, true);
            let mut world = fixture.world(1);
            let tree = world.spawn(0, 3, 5.5, 5.5, None).unwrap();
            let at = crate::map::index(world.index_of(tree).unwrap());
            assert!(world.units()[at].amount > 0, "it holds wood");
            world.count_blockers();
            assert!(world.map().blocked(5, 5, false), "it blocks");
            let mut parts = Parts::new(0);
            parts.members[0] = tree;
            let members = Span { first: 0, count: 1 };
            parts.objects.push(Object { frozen: true, members, ..Object::default() });
            parts.effects.push(Effect { category: 1, kind, object: 1, ..Effect::default() });
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
            let mut triggers = parts.triggers();
            triggers.members_used = 1;
            run(&mut world, &mut triggers, 2);
            assert!(world.units()[at].deleted, "kind {kind}: queued for delete");
            world.count_blockers();
            assert!(!world.map().blocked(5, 5, false), "kind {kind}: the way is open");
        }
    }

    /// Object kinds 3 and 4 (`DestroyObjectUnits_005af26f` with 1 and 0): kill leaves the
    /// unit's body to decay as any death does, remove leaves none.
    #[test]
    fn kill_leaves_a_body_and_remove_none() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let reference = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let at = world.index_of(reference).unwrap();
        world.remove(at);
        let body = world.units()[crate::map::index(at)].corpse;
        for kind in [3, 4] {
            let mut parts = Parts::new(0);
            let unit = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            parts.members[0] = unit;
            let members = Span { first: 0, count: 1 };
            parts.objects.push(Object { frozen: true, members, ..Object::default() });
            parts.effects.push(Effect { category: 1, kind, object: 1, ..Effect::default() });
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
            let mut triggers = parts.triggers();
            triggers.members_used = 1;
            let before = world.checksum();
            run(&mut world, &mut triggers, 1);
            assert_ne!(world.checksum(), before);
            let dead = world.units()[crate::map::index(world.index_of(unit).unwrap())];
            assert!(!dead.alive, "kind {kind} kills");
            assert_eq!(dead.corpse, if kind == 3 { body } else { 0 }, "kind {kind}'s body");
        }
    }

    /// Object kind 9 (`SetObjectOwner` 005acc11) names the new owner once per unit: with spec
    /// 5 (one of every player, drawn) over three of the world's units, a unit goes to player 1
    /// when its draw names 1 and stays when it names the world, so across seeds the units of
    /// one effect part ways.
    #[test]
    fn change_owner_draws_for_each_unit() {
        let mut parted = false;
        for seed in 0..16 {
            let mut parts = Parts::new(0);
            let mut fixture = Fixture::new();
            let mut world = fixture.world(seed);
            for (at, x) in [3.5f32, 5.5, 7.5].into_iter().enumerate() {
                parts.members[at] = world.spawn(0, 1, x, 3.5, None).unwrap();
            }
            let members = Span { first: 0, count: 3 };
            parts.objects.push(Object { frozen: true, members, ..Object::default() });
            let effect =
                Effect { category: 1, kind: 9, object: 1, owner_players: 5, ..Effect::default() };
            parts.effects.push(effect);
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
            let slots = parts.members[..3].iter().map(|id| world.index_of(*id).unwrap());
            let slots: Vec<u32> = slots.collect();
            let mut triggers = parts.triggers();
            triggers.members_used = 3;
            run(&mut world, &mut triggers, 1);
            // A unit changing hands is a new unit with a new id (`crate::rebuilt`): read by slot.
            let owners: Vec<u8> = slots.iter().map(|s| world.units()[*s as usize].owner).collect();
            assert!(owners.iter().all(|o| *o <= 1), "{owners:?}");
            parted |= owners.contains(&0) && owners.contains(&1);
        }
        assert!(parted, "one effect's units went different ways");
    }

    /// An object keeps a unit given away by one effect when a later effect of the same tick
    /// names it again (`Resolve` 005b5cae erases nothing from a frozen object's list): We Band
    /// of Brothers' "End of Movie" gives the Earl to player 1, then thaws his object, and the
    /// Earl is not dead for "Defeat - Earl Died" (here trigger 2, losing the game when
    /// the object holds nobody).
    #[test]
    fn an_object_keeps_a_unit_given_away_and_named_again_in_one_tick() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let old = world.spawn(0, 1, 5.5, 5.5, None).unwrap();
        parts.members[0] = old;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let give =
            Effect { category: 1, kind: 9, object: 1, owner_players: 7, ..Effect::default() };
        parts.effects.push(give);
        parts.effects.push(Effect { category: 1, kind: 2, object: 1, ..Effect::default() });
        parts.trigger(&[(false, Link::End, 0)], &[(0, Link::And, 1), (0, Link::End, 2)]);
        parts.conditions.push(Condition { kind: 1, object: 1, ..Condition::default() });
        let died = parts.trigger(&[(true, Link::End, 1)], &[]);
        let slot = world.index_of(old).unwrap();
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        run(&mut world, &mut triggers, 1);
        let new = world.units()[crate::map::index(slot)];
        assert_eq!((new.owner, new.id == old), (1, false), "a new unit of player 1");
        assert_eq!(triggers.storage.members[0], new.id, "listed by its new id");
        run(&mut world, &mut triggers, 30);
        assert!(!triggers.trigger(died).unwrap().fired, "the unit lives");
        // Killed, it still fills its place in the list and holds nothing.
        world.remove(slot);
        run(&mut world, &mut triggers, 30);
        assert!(triggers.trigger(died).unwrap().fired, "the only member died");
        assert_eq!(triggers.storage.objects[1].members.count, 1, "the list keeps its id");
    }

    /// A unit given to another player is a new unit with a new id (`crate::rebuilt`), and the
    /// objects that listed the old one list the new one from the tick's end
    /// (`ChangeUnitOwner_00638670` queues the swap, `EEScenarioManager::ReplaceUnit` 005a2fd4
    /// applies it): a frozen object of one world unit, given to player 1 (spec 7) by kind 9,
    /// still holds it, by its new id, and a second frozen object on it, testing that player 1 has
    /// it selected, fires once player 1 selects the new unit.
    #[test]
    fn objects_follow_a_unit_given_to_another_player() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let old = world.spawn(0, 1, 5.5, 5.5, None).unwrap();
        parts.members[0] = old;
        parts.members[1] = old;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let selected = Object {
            frozen: true,
            members: Span { first: 1, count: 1 },
            count_min: 1,
            selection_test: 1,
            test_players: 7,
            ..Object::default()
        };
        parts.objects.push(selected);
        let effect =
            Effect { category: 1, kind: 9, object: 1, owner_players: 7, ..Effect::default() };
        parts.effects.push(effect);
        parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
        parts.conditions.push(Condition { kind: 1, object: 2, ..Condition::default() });
        let watched = parts.trigger(&[(false, Link::End, 1)], &[]);
        let slot = world.index_of(old).unwrap();
        let mut triggers = parts.triggers();
        triggers.members_used = 2;
        run(&mut world, &mut triggers, 1);
        let new = world.units()[slot as usize].id;
        assert_ne!(new, old, "a new unit");
        assert_eq!(world.unit(new).unwrap().owner, 1, "given to player 1");
        assert_eq!(triggers.object_members(1), [new], "the object follows it");
        assert_eq!(triggers.object_members(2), [new]);
        assert!(!triggers.trigger(watched).unwrap().fired, "not selected yet");
        let select = crate::command::Action::Select { unit: new };
        let command =
            crate::command::Command { tick: world.tick(), player: 1, sequence: 0, action: select };
        world.submit(command).unwrap();
        run(&mut world, &mut triggers, 10);
        assert!(triggers.trigger(watched).unwrap().fired, "selected by player 1");
    }

    /// Object kind 6 is object to area (`EESMEffect::ObjectToArea` 005b32cb: its `+0x164` is
    /// an area): one draw picks a tile of the area's rectangle, and the object's units walk
    /// there with order 2; with order 3 nothing moves, though the tile is still drawn.
    #[test]
    fn units_go_to_a_tile_of_an_area() {
        for (order, walks) in [(2u32, true), (3, false)] {
            let mut parts = Parts::new(0);
            // On the 12-tile grid's diamond (its tiles only are listed).
            parts.areas.push(Area { x_min: 6, y_min: 4, x_max: 8, y_max: 6, ..Area::default() });
            let mut fixture = Fixture::new();
            let mut world = fixture.world(3);
            let unit = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            parts.members[0] = unit;
            let members = Span { first: 0, count: 1 };
            parts.objects.push(Object { frozen: true, members, ..Object::default() });
            let effect =
                Effect { category: 1, kind: 6, object: 1, to_area: 2, order, ..Effect::default() };
            parts.effects.push(effect);
            parts.trigger(&[(false, Link::End, 0)], &[(0, Link::End, 1)]);
            let mut triggers = parts.triggers();
            triggers.members_used = 1;
            assert!(triggers.storage.effects[1].supported(), "orders 2 and 3 are ported");
            run(&mut world, &mut triggers, 1);
            let moved = world.unit(unit).unwrap();
            let going = match moved.order {
                crate::units::Order::Move { goal } => Some(goal),
                _ => None,
            };
            let inside = going.is_some_and(|(x, y)| (6..=8).contains(&x) && (4..=6).contains(&y));
            assert_eq!(inside || moved.goal.is_some(), walks, "order {order}: {:?}", moved.order);
        }
    }

    /// An area with no anchor holds exactly the units off the map (`ContainsUnit` 005a9e1d),
    /// one with a negative anchor a unit whose tile is where it stood (`crate::stood`: never
    /// set, the unset mark, so the held), a rectangle those on its tiles, and a region the
    /// tiles of its anchor's land area: checked on a unit on the map, then held.
    #[test]
    fn areas_hold_units_as_the_original_tests_them() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let unset = Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() };
        let negative = Area { anchor_x: -1, anchor_y: -1, ..Area::default() };
        let rectangle = Area { x_min: 4, y_min: 4, x_max: 6, y_max: 6, ..Area::default() };
        let elsewhere = Area { x_min: 7, y_min: 7, x_max: 8, y_max: 8, ..Area::default() };
        let region = Area { anchor_x: 8, anchor_y: 5, kind: 1, ..Area::default() };
        let on_map = *world.unit(id).unwrap();
        let held = Unit { held: true, ..on_map };
        let holds = |area: &Area, unit: &Unit| area.contains_unit(&world, unit);
        assert!(!holds(&unset, &on_map) && holds(&unset, &held), "no anchor: the held only");
        assert!(!holds(&negative, &on_map) && holds(&negative, &held), "negative: the held");
        let corner = world.anchor_tile(&on_map);
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let stood = crate::stood::Stood(corner.0 as f32, corner.1 as f32);
        let standing = Unit { stood, ..on_map };
        assert!(holds(&negative, &standing), "negative: one on the tile where it stood");
        assert!(!holds(&negative, &Unit { held: true, ..standing }), "taken off elsewhere");
        assert!(holds(&rectangle, &on_map) && !holds(&rectangle, &held), "a rectangle");
        assert!(!holds(&elsewhere, &on_map), "not another rectangle");
        assert!(holds(&region, &on_map) && !holds(&region, &held), "the flat map's one land");
        assert!(!region.contains_tile(&world, (-1, 5)), "regions hold no tile below zero");
    }

    /// Object kind 0 for an object with an area test makes the count it draws (one draw even
    /// for equal bounds) of its type inside the area, finished, and holds them afterwards; a
    /// second run of the effect makes as many again, of its members' classes.
    #[test]
    fn created_units_are_placed_in_the_area_and_held() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { x_min: 5, y_min: 4, x_max: 7, y_max: 6, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let object = Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 2,
            count_max: 2,
            area_test: 1,
            area: 2,
            ..Object::default()
        };
        parts.objects.push(object);
        parts.effects.push(Effect { category: 1, kind: 0, object: 1, ..Effect::default() });
        let effect = Effect { category: 1, kind: 0, object: 1, ..Effect::default() };
        let mut triggers = parts.triggers();
        let before = world.random_state();
        triggers.create(&effect, &mut world);
        assert_ne!(world.random_state(), before, "the count, classes and places draw");
        let made: Vec<Unit> = world.units().iter().filter(|u| u.alive).copied().collect();
        assert_eq!(made.len(), 2, "two units made");
        for unit in &made {
            let (x, y) = unit.tile();
            assert!((5..=7).contains(&x) && (4..=6).contains(&y), "inside the area: {x}, {y}");
            assert_eq!((unit.owner, unit.class), (1, 1), "player 1's fighters");
        }
        assert_ne!(made[0].tile(), made[1].tile(), "a unit stands in the second's way");
        let held = triggers.storage.objects[1];
        assert!(held.frozen && held.members.count == 2, "the object holds what it made");
        triggers.create(&effect, &mut world);
        assert_eq!(world.units().iter().filter(|u| u.alive).count(), 4, "two more");
    }

    /// A priest a trigger creates has its full mana at once (005acd49), so it converts before its
    /// first regeneration; one trained has none. The object's own mana test then sets another.
    #[test]
    fn a_created_priest_has_its_full_mana() {
        for (test, want) in [(0, 100), (1, 30)] {
            let mut fixture = Fixture::new();
            (fixture.classes[1].unit_class, fixture.classes[1].mana_maximum) = (13, 100);
            let mut world = fixture.world(3);
            let trained = world.spawn_made(1, 1, (4.5, 4.5)).unwrap();
            assert_eq!(world.unit(trained).unwrap().mana, 0, "made without any");
            let mut parts = Parts::new(0);
            parts.areas.push(Area { x_min: 5, y_min: 4, x_max: 7, y_max: 6, ..Area::default() });
            parts.objects.push(Object {
                owner_players: 7,
                unit_type: 1,
                count_min: 1,
                count_max: 1,
                area_test: 1,
                area: 2,
                attribute_test: test,
                attribute: 14,
                attribute_low: 30,
                attribute_high: 30,
                ..Object::default()
            });
            let effect = Effect { category: 1, kind: 0, object: 1, ..Effect::default() };
            let mut triggers = parts.triggers();
            triggers.create(&effect, &mut world);
            let made = world.units().iter().find(|u| u.alive && u.id != trained).unwrap();
            assert_eq!(made.mana, want, "test {test}");
        }
    }

    /// A flier a trigger creates (005acd49, 005ad0a5 to 005ad16c), an airplane, a helicopter or a
    /// bird: its flight time is full, where a bird made otherwise has none, and it is level on a
    /// hillside, turned by the original's slip: from the tile (7, 4) of a map 12 across it goes by
    /// (6 - 7, 7 - 4), where the middle would be (6 - 7, 6 - 4). It still steers by the π and the
    /// hill's tilt it was made with. One made at the unset point is turned by that point; a
    /// soldier is not turned at all. (The original's arctangent is a table's, near the true one.)
    #[test]
    fn a_created_flier_is_fuelled_and_turned() {
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let hill: fn(u32, u32) -> f32 = |x, y| (x + 2 * y) as f32 * 0.02;
        for unit_class in [3, 7, 28, 8] {
            for (on_map, facing) in [(true, 0.321_75f32), (false, -core::f32::consts::FRAC_PI_2)] {
                let mut fixture = Fixture::new();
                fixture.shape(hill);
                fixture.classes[1].unit_class = unit_class;
                fixture.classes[1].tilts = (true, true);
                fixture.classes[1].flight_milliseconds = 30_000;
                let mut world = fixture.world(3);
                let plain = world.spawn_made(1, 1, (4.5, 4.5)).unwrap();
                let plain = *world.unit(plain).unwrap();
                let mut parts = Parts::new(0);
                let tile = Area { x_min: 7, y_min: 4, x_max: 7, y_max: 4, ..Area::default() };
                let unset = Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() };
                parts.areas.push(if on_map { tile } else { unset });
                parts.objects.push(Object {
                    owner_players: 7,
                    unit_type: 1,
                    count_min: 1,
                    count_max: 1,
                    area_test: 1,
                    area: 2,
                    ..Object::default()
                });
                let effect = Effect { category: 1, kind: 0, object: 1, ..Effect::default() };
                parts.triggers().create(&effect, &mut world);
                let made = *world.units().iter().find(|u| u.alive && u.id != plain.id).unwrap();
                assert_eq!(made.held, !on_map, "off the map at the unset point");
                if unit_class == 8 {
                    assert_eq!((made.yaw, made.kept_yaw), (core::f32::consts::PI, None));
                    assert_eq!(made.held_tilt, None, "the ground's tilt");
                    continue;
                }
                let case = (unit_class, on_map);
                assert!((made.yaw - facing).abs() < 1.0e-4, "{case:?}: {}", made.yaw);
                assert_eq!(made.held_tilt, Some((0.0, 0.0)), "{case:?}: level");
                assert_eq!(made.kept_yaw, Some(core::f32::consts::PI), "{case:?}: as made");
                assert_eq!(made.flight_milliseconds, 30_000, "{case:?}: fuelled");
                if on_map {
                    let pitch = plain.attitude.pitch;
                    assert!(pitch != 0.0 && made.attitude.pitch == pitch, "{case:?}: as made");
                    let before = if unit_class == 28 { 0 } else { 30_000 };
                    assert_eq!(plain.flight_milliseconds, before, "{case:?}: made otherwise");
                }
            }
        }
    }

    /// A ship made on a tile stands on its corner, for the ships' own slot 12 (00607173) adds no
    /// half tile, where a land unit stands on its centre (0061ed60); and it faces yaw 0, not π.
    #[test]
    fn a_created_ship_stands_on_its_tiles_corner() {
        for (unit_class, half) in [(8, 0.5f32), (18, 0.0)] {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(3);
            let at = effects::make(&mut world, 1, 1, Some((6, 5))).expect("a unit made");
            let unit = world.units()[crate::map::index(at)];
            assert_eq!((unit.x, unit.y), (6.0 + half, 5.0 + half), "unit class {unit_class}");
            assert_eq!(unit.tile(), (6, 5), "on the tile either way");
            let facing = if unit_class == 18 { 0.0f32 } else { core::f32::consts::PI };
            assert_eq!(unit.yaw.to_bits(), facing.to_bits(), "unit class {unit_class}");
        }
    }

    /// The unit a trigger's create effect makes is in its owner's list for the trigger's next
    /// effect of the same tick (005acd49 has the player and the world take it in at once): the
    /// second effect removes "the owner's units in the area" and finds the one just made.
    #[test]
    fn a_created_unit_is_found_by_the_next_effect() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { x_min: 6, y_min: 5, x_max: 6, y_max: 5, ..Area::default() });
        parts.objects.push(Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 1,
            count_max: 1,
            dynamic: true,
            area_test: 1,
            area: 2,
            ..Object::default()
        });
        let effect = |kind| Effect { category: 1, kind, object: 1, ..Effect::default() };
        parts.effects.extend([effect(0), effect(4)]);
        let effects = [(0, Link::And, 1), (0, Link::End, 2)];
        let trigger = parts.trigger(&[(false, Link::End, 0)], &effects);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let mut triggers = parts.triggers();
        let before = world.units().iter().filter(|u| u.alive).count();
        run(&mut world, &mut triggers, 2);
        assert!(triggers.trigger(trigger).unwrap().fired, "both effects ran");
        assert_eq!(world.serials[1], 1, "one unit made");
        assert_eq!(world.units().iter().filter(|u| u.alive).count(), before, "and removed");
    }

    /// Object kind 0 with an "in area" test of an area with no anchor makes its units at the
    /// unset point (`CreateObjectUnits_005acd49` hands −10000 to `CreateUnitAtTile` 0061ed60):
    /// made, with the factory's draws, off the map and held, and the object holds them.
    #[test]
    fn units_made_at_the_unset_point_are_off_the_map() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let object = Object {
            owner_players: 7,
            unit_type: 1,
            count_min: 2,
            count_max: 2,
            area_test: 1,
            area: 2,
            ..Object::default()
        };
        parts.objects.push(object);
        let effect = Effect { category: 1, kind: 0, object: 1, ..Effect::default() };
        parts.effects.push(effect);
        let mut triggers = parts.triggers();
        triggers.create(&effect, &mut world);
        let made: Vec<Unit> = world.units().iter().filter(|u| u.alive).copied().collect();
        assert_eq!(made.len(), 2, "two units made");
        assert!(made.iter().all(|u| u.held && (u.owner, u.class) == (1, 1)), "held: {made:?}");
        let held = triggers.storage.objects[1];
        assert!(held.frozen && held.members.count == 2, "the object holds what it made");
    }

    /// A placement near another object's units by mode 2 lists the ring around each unit's
    /// footprint; the unit made stands on it. An "in area" test of an area with no anchor
    /// places at the unset point, and object kind 6 to such an area takes units off the map.
    #[test]
    fn placements_near_units_and_off_the_map() {
        let mut parts = Parts::new(0);
        // Area 2 is the built-in "none": no anchor.
        parts.areas.push(Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let target = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        parts.members[0] = target;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let near = Object {
            unit_type: 1,
            proximity_test: 1,
            proximity_mode: 2,
            proximity_object: 1,
            ..Object::default()
        };
        parts.objects.push(near);
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        let placed = triggers.pick_target_point(&near, 1, true, &mut world);
        let Some(placement::Placed::Tile((x, y))) = placed else { panic!("{placed:?}") };
        assert!((5..=7).contains(&x) && (4..=6).contains(&y), "on the ring: {x}, {y}");
        assert_ne!((x, y), (6, 5), "not on the unit itself");
        let unset = Object { area_test: 1, area: 2, ..Object::default() };
        let placed = triggers.pick_target_point(&unset, 1, true, &mut world);
        assert_eq!(placed, Some(placement::Placed::Unset), "the unset point");
        let away = Effect { category: 1, kind: 6, object: 1, to_area: 2, ..Effect::default() };
        triggers.object_to_area(&away, &mut world);
        assert!(world.unit(target).unwrap().held, "taken off the map");
    }

    /// An object placed near one that is itself near a third, as The Battle of Hastings makes its
    /// wounded William: the new unit's object near the flare (2), the flare's near the old
    /// William (1), who is dead by then. `PickTargetPoint_005b65a5` resolves the flare's object
    /// whatever it tests, and the near test (`FUN_005b599a`) finds a body still in the world, so
    /// the unit is made on the flare's ring; once the body is deleted the flare's object holds
    /// no more and nothing is made.
    #[test]
    fn a_placement_follows_an_object_near_a_body() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let william = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let flare = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        (parts.members[0], parts.members[1]) = (william, flare);
        let held = |first| Span { first, count: 1 };
        parts.objects.push(Object { frozen: true, members: held(0), ..Object::default() });
        let near = |proximity_object| Object {
            proximity_test: 1,
            proximity_mode: 2,
            proximity_object,
            ..Object::default()
        };
        parts.objects.push(Object { frozen: true, members: held(1), ..near(1) });
        let wounded = Object { unit_type: 1, ..near(2) };
        parts.objects.push(wounded);
        let mut triggers = parts.triggers();
        triggers.members_used = 2;
        let at = world.index_of(william).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.unit_mut(at).alive = false;
        assert_eq!(triggers.resolve(1, &mut world), (false, 0), "he holds no more");
        assert!(triggers.resolve(2, &mut world).0, "the flare is near his body");
        let placed = triggers.pick_target_point(&wounded, 1, true, &mut world);
        let Some(placement::Placed::Tile((x, y))) = placed else { panic!("{placed:?}") };
        assert!((6..=8).contains(&x) && (4..=6).contains(&y), "on the ring: {x}, {y}");
        world.unit_mut(at).deleted = true;
        assert!(!triggers.resolve(2, &mut world).0, "nothing is left to be near");
        assert_eq!(triggers.pick_target_point(&wounded, 1, true, &mut world), None);
    }

    /// Near by weapon range (mode 1, `IsAnyUnitNearPoint_005b5af3`) asks
    /// `IsLocationInWeaponRange` (005f0e42): the squared distance from the unit's point to the
    /// tile's whole coordinates (`crate::ground_range`). A fighter of range 3 at (5.5, 5.5)
    /// reaches tile (3, 5), 2.55 away, and not (2, 5), 3.54 away; a tree, a simple unit, reaches
    /// nothing.
    #[test]
    fn weapon_range_nearness_counts_to_the_tiles_corner() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 3.0;
        let mut world = fixture.world(3);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 8.5, 8.5, None).unwrap();
        let triggers = parts.triggers();
        triggers.storage.nearby[0] = world.index_of(fighter).unwrap();
        assert!(triggers.near_point(1, &world, (3, 5), 1), "2.55 from its point");
        assert!(!triggers.near_point(1, &world, (2, 5), 1), "3.54 from it");
        assert!(triggers.near_point(1, &world, (8, 5), 1), "2.55 the other way");
        triggers.storage.nearby[0] = world.index_of(tree).unwrap();
        assert!(!triggers.near_point(1, &world, (8, 8), 1), "a simple unit has no weapon");
        assert!(triggers.near_point(1, &world, (8, 8), 2), "but stands near its own tile");
    }

    /// The object test's weapon mode (`IsNearAnyMember_005b599a` mode 1): the other object's
    /// member must be a complex unit with a weapon that reaches the tested unit; a tree whose
    /// class has a range reaches nothing. A frozen object's member behind another in a chain
    /// (`+0x1cc`, a gate's parts) stays listed and never holds (`EESMObject::Resolve` 005b5cae).
    #[test]
    fn weapons_reach_and_chained_parts_never_hold() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 3.0;
        fixture.classes[3].range = 3.0;
        let mut world = fixture.world(3);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let tree = world.spawn(0, 3, 8.5, 5.5, None).unwrap();
        (parts.members[0], parts.members[1]) = (fighter, tree);
        let one =
            |first| Object { frozen: true, members: Span { first, count: 1 }, ..Object::default() };
        let near = |object: Object, other| Object {
            proximity_test: 1,
            proximity_mode: 1,
            proximity_object: other,
            ..object
        };
        // 1 the fighter, 2 the tree, 3 the tree in the fighter's reach, 4 the other way.
        parts.objects.extend([one(0), one(1), near(one(1), 1), near(one(0), 2)]);
        let mut triggers = parts.triggers();
        triggers.members_used = 2;
        assert!(triggers.resolve(3, &mut world).0, "three tiles, in the fighter's range");
        assert!(!triggers.resolve(4, &mut world).0, "a simple unit has no weapon");
        assert_eq!(triggers.resolve(1, &mut world), (true, 1), "the fighter lives");
        let at = world.index_of(fighter).unwrap();
        world.unit_mut(at).container = 99;
        assert_eq!(triggers.resolve(1, &mut world), (false, 1), "listed, and not holding");
    }

    /// A town area (kind 2, `ContainsTile` 005a9ea0) holds the tiles the kept hull of a town
    /// holding its anchor holds: two buildings four tiles apart make one town, whose hull is the
    /// segment between them; an anchor outside every town holds nothing.
    #[test]
    fn town_areas_hold_their_towns_hulls() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        for x in [18.5f32, 22.5] {
            let id = world.spawn(1, 4, x, 32.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
        }
        assert_eq!(world.town_list(1).towns().len(), 1, "one town");
        let towns = world.town_list(1);
        let mut hull = [(0i32, 0i32); 8];
        assert_eq!(towns.vertices_into(towns.towns()[0].id, &mut hull), 2, "a segment");
        let (a, b) = (hull[0], hull[1]);
        let town = Area { anchor_x: a.0, anchor_y: a.1, kind: 2, ..Area::default() };
        assert!(town.contains_tile(&world, b), "the other end of the hull");
        assert!(town.contains_tile(&world, ((a.0 + b.0) / 2, a.1)), "between them");
        assert!(!town.contains_tile(&world, (a.0, a.1 + 3)), "off the hull");
        let nowhere = Area { anchor_x: a.0, anchor_y: a.1 + 3, ..town };
        assert!(!nowhere.contains_tile(&world, b), "no town at the anchor");
    }

    /// Object kind 11 without `+0x190` turns a scripted idle unit in place (`FaceObject_005aee9a`
    /// at 005aef9b): its queue emptied, the player's location goal at its own position with the
    /// facing required pushed, and PrepareToMove entered. A unit facing within a degree of the
    /// angle is left alone.
    #[test]
    fn units_turn_in_place_to_face() {
        crate::behavior::tests::with_script_and(
            0,
            |fixture| fixture.classes[1].maximum_angular_velocity = 0.5,
            |world| {
                let mut parts = Parts::new(0);
                let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
                parts.members[0] = id;
                let members = Span { first: 0, count: 1 };
                parts.objects.push(Object { frozen: true, members, ..Object::default() });
                let mut triggers = parts.triggers();
                triggers.members_used = 1;
                let face = Effect { category: 1, kind: 11, object: 1, ..Effect::default() };
                triggers.face(&Effect { attribute_value: 0, ..face }, world);
                assert!(!world.unit(id).unwrap().goal.is_some(), "facing 0 already: no turn");
                triggers.face(&Effect { attribute_value: 90, ..face }, world);
                let unit = *world.unit(id).unwrap();
                let crate::behavior::Target::Location { point, facing, .. } = unit.goal.target
                else {
                    panic!("a location goal: {:?}", unit.goal.target);
                };
                assert_eq!(
                    point,
                    crate::behavior::Point::exact(5.5, 5.5, unit.z),
                    "where it stands"
                );
                assert!(facing.required && !facing.engage, "the facing required, no-engage");
                assert!((facing.yaw() - core::f32::consts::FRAC_PI_2).abs() < 1.0e-5, "90 degrees");
                assert!(unit.goal.player, "the player's goal");
            },
        );
    }

    /// Object kind 6 with order 2 sends its units as one active group (`ObjectToObject_005b32cb`
    /// builds an `EEActiveGroup` per owner and `DispatchGoal` lays it out): each member walks to
    /// its own slot of the group's short line round the drawn tile's corner, and they share the
    /// group.
    #[test]
    fn units_go_to_an_area_as_one_group() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { x_min: 6, y_min: 5, x_max: 6, y_max: 5, ..Area::default() });
        let mut fixture = Fixture::new();
        // A whole tile a member, so each slot falls in its own tile.
        fixture.classes[1].outer_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let ids = [4.5f32, 5.5, 6.5].map(|x| world.spawn(1, 1, x, 8.5, None).unwrap());
        parts.members[..3].copy_from_slice(&ids);
        let members = Span { first: 0, count: 3 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let effect =
            Effect { category: 1, kind: 6, object: 1, to_area: 2, order: 2, ..Effect::default() };
        let mut triggers = parts.triggers();
        triggers.members_used = 3;
        triggers.object_to_area(&effect, &mut world);
        let units = ids.map(|id| *world.unit(id).unwrap());
        let mut tiles = units.map(|u| match u.order {
            crate::units::Order::Move { goal } => goal,
            _ => panic!("a move: {:?}", u.order),
        });
        tiles.sort_unstable();
        assert!(tiles.windows(2).all(|w| w[0] != w[1]), "a slot each: {tiles:?}");
        assert_ne!(units[0].group, crate::active_groups::NO_GROUP, "in a group");
        assert!(units.iter().all(|u| u.group == units[0].group), "one group");
    }

    /// Object kind 6 to an area with no anchor takes a unit off the map and remembers where it
    /// stood (`crate::stood`, 005b3617..005b365c); to an area with a negative anchor, as the
    /// built-in area 1, it comes back to that very point (005b3401) and draws no tile. The
    /// negative area holds the unit taken off nowhere: its tile is not where it stood.
    #[test]
    fn units_taken_off_the_map_come_back_where_they_stood() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() });
        parts.areas.push(Area { anchor_x: -1, anchor_y: -1, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.25, 5.75, None).unwrap();
        parts.members[0] = id;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        let away = Effect { category: 1, kind: 6, object: 1, to_area: 2, ..Effect::default() };
        triggers.object_to_area(&away, &mut world);
        let gone = *world.unit(id).unwrap();
        assert!(gone.held, "taken off the map");
        assert_eq!(gone.stood, crate::stood::Stood(6.25, 5.75), "where it stood");
        let negative = triggers.storage.areas[3];
        assert!(negative.negative(), "area 3 is the negative one");
        assert!(!negative.contains_unit(&world, &gone), "off the map, but it stood on the map");
        let back = Effect { to_area: 3, ..away };
        triggers.object_to_area(&back, &mut world);
        let returned = *world.unit(id).unwrap();
        assert!(!returned.held, "back on the map");
        assert_eq!((returned.x, returned.y), (6.25, 5.75), "on the very point");
        triggers.object_to_area(&back, &mut world);
        assert_eq!(*world.unit(id).unwrap(), returned, "a unit on the map stays put");
    }

    /// One trigger takes a unit off the map and its next effect puts it back, with no tick
    /// between, as The Trojan War's trigger 29 does to the Horse: the first effect flushes the
    /// active list at its end (`FlushPendingUnitQueues_0053066a` from 005b32cb), so the unit has
    /// left and joins again, and it still carries out an order. Without that flush the unit
    /// would stand on the map and never be updated.
    #[test]
    fn a_unit_taken_off_the_map_and_put_back_at_once_still_acts() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { anchor_x: -10_000, anchor_y: -10_000, ..Area::default() });
        parts.areas.push(Area { anchor_x: -1, anchor_y: -1, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        world.step();
        let at = world.index_of(id).unwrap();
        let before = world.units()[crate::map::index(at)].activation;
        assert!(before != 0, "on the active list");
        parts.members[0] = id;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        let away = Effect { category: 1, kind: 6, object: 1, to_area: 2, ..Effect::default() };
        triggers.object_to_area(&away, &mut world);
        assert_eq!(world.unit(id).unwrap().activation, 0, "off the list at once");
        let back = Effect { to_area: 3, ..away };
        triggers.object_to_area(&back, &mut world);
        assert!(world.unit(id).unwrap().activation > before, "at the back of the list");
        world.step();
        assert!(world.unit(id).unwrap().activation != 0, "and it stays there");
        let action = crate::command::Action::Move { unit: id, goal: (2, 5) };
        let tick = world.tick();
        world.submit(crate::command::Command { tick, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..40 {
            world.step();
        }
        assert!(world.unit(id).unwrap().x < 6.0, "it walks when told to");
    }

    /// Object kind 6 to a placed area brings a unit a transport carries back by unloading it
    /// from its holder (`UnloadOccupantById_005ef068`) on the tile the placement draws: back on
    /// the map inside the area, off the transport, its room given back, idle.
    #[test]
    fn carried_units_are_unloaded_into_the_area() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { x_min: 6, y_min: 4, x_max: 8, y_max: 6, ..Area::default() });
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 2, 3.5, 8.5, None).unwrap();
        let rider = world.spawn(1, 1, 3.5, 8.5, None).unwrap();
        let at = world.index_of(rider).unwrap();
        let carried = world.unit_mut(at);
        (carried.held, carried.boarded) = (true, 1);
        carried.ferry = crate::transport::Ferry::Carried { transport };
        world.rostered(at);
        assert_eq!(world.aboard(transport).0, 1, "aboard");
        parts.members[0] = rider;
        let members = Span { first: 0, count: 1 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let mut triggers = parts.triggers();
        triggers.members_used = 1;
        let effect =
            Effect { category: 1, kind: 6, object: 1, to_area: 2, order: 3, ..Effect::default() };
        triggers.object_to_area(&effect, &mut world);
        let back = *world.unit(rider).unwrap();
        assert!(!back.held, "back on the map");
        assert_eq!(back.ferry, crate::transport::Ferry::None, "off the transport");
        assert_eq!(world.aboard(transport).0, 0, "its room given back");
        let (x, y) = back.tile();
        assert!((6..=8).contains(&x) && (4..=6).contains(&y), "inside the area: {x}, {y}");
        assert_eq!(back.order, crate::units::Order::Idle, "idle");
    }

    /// Object kind 6 with order 7 casts the power at `dbcalamity` position 1 on the drawn tile
    /// (`ObjectToObject_005b32cb` at 005b3cb5): the prophet, which may cast it through tech 9900,
    /// takes the cast goal, the player's, walks into reach and casts there once; order 8, a
    /// position with no class, gives nothing. Kind 6 is simulated for every order.
    #[test]
    fn units_cast_a_power_at_an_area() {
        use crate::behavior::casts::tests::{power, with_prophet_at};
        for (order, casts) in [(8u32, false), (7, true)] {
            let class = power(crate::calamity::KIND_EXTRA_DAMAGE);
            with_prophet_at(class, 1, |world| {
                let mut parts = Parts::new(0);
                parts.areas.push(Area {
                    x_min: 16,
                    y_min: 10,
                    x_max: 16,
                    y_max: 10,
                    ..Area::default()
                });
                let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
                parts.members[0] = prophet;
                let members = Span { first: 0, count: 1 };
                parts.objects.push(Object { frozen: true, members, ..Object::default() });
                let mut triggers = parts.triggers();
                triggers.members_used = 1;
                let effect = Effect {
                    category: 1,
                    kind: 6,
                    object: 1,
                    to_area: 2,
                    order,
                    ..Effect::default()
                };
                assert!(effect.supported(), "every order of kind 6");
                triggers.object_to_area(&effect, world);
                // The cast goal walks into reach first: a location goal heads the queue.
                let goal = world.unit(prophet).unwrap().goal;
                assert_eq!(goal.is_some(), casts, "order {order}: {goal:?}");
                assert_eq!(goal.player, casts, "the player's goal");
                for _ in 0..300 {
                    world.step();
                }
                assert_eq!(world.calamities().len(), usize::from(casts), "order {order}");
            });
        }
    }

    /// Object kind 5 with order 7 casts the unit power at `dbcalamity` position 1 on its target
    /// (`OrderObjectToObject_005b1f5b` at 005b26a0): the prophet, which may cast it through tech
    /// 9900, takes the cast goal on the enemy citizen and walks into reach; but its goal names
    /// the tile (−10000, −10000) (005b2726), so CalamityTargetStillValid (0060e793) refuses it
    /// there and nothing is cast. Order 8, a position with no class, gives nothing. Kind 5 is
    /// simulated for every order.
    #[test]
    fn units_ordered_to_cast_on_a_unit_walk_there_and_stop() {
        use crate::behavior::casts::tests::{power, with_prophet_at};
        for (order, goes) in [(8u32, false), (7, true)] {
            let class = power(crate::calamity::KIND_PLAGUE);
            with_prophet_at(class, 1, |world| {
                let mut parts = Parts::new(0);
                let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
                let citizen = world.spawn(2, 2, 9.5, 10.5, None).unwrap();
                (parts.members[0], parts.members[1]) = (prophet, citizen);
                let (first, second) = (Span { first: 0, count: 1 }, Span { first: 1, count: 1 });
                parts.objects.push(Object { frozen: true, members: first, ..Object::default() });
                parts.objects.push(Object { frozen: true, members: second, ..Object::default() });
                let mut triggers = parts.triggers();
                triggers.members_used = 2;
                let effect = Effect {
                    category: 1,
                    kind: 5,
                    object: 1,
                    toward_object: 2,
                    order,
                    ..Effect::default()
                };
                assert!(effect.supported(), "every order of kind 5");
                triggers.order_toward(&effect, world);
                let goal = world.unit(prophet).unwrap().goal;
                assert_eq!(goal.is_some(), goes, "order {order}: {goal:?}");
                assert_eq!(goal.player, goes, "the player's goal");
                for _ in 0..300 {
                    world.step();
                }
                assert!(world.calamities().is_empty(), "order {order}: nothing cast");
                let after = world.unit(prophet).unwrap();
                assert_eq!(after.x > 5.5, goes, "order {order}: walked into reach: {}", after.x);
                assert!(!after.goal.is_some(), "and stopped");
            });
        }
    }

    /// A game calamity (kind 2, `EESMEffect::Execute` 005ad29b) reads the effect's own area
    /// (`+0x12c`), object (`+0x130`) and area flag (`+0x192`). At area 2 (tiles 3..=5 by
    /// 3..=5, x outer), a famine shuffles the nine tiles (eight draws) and starts at the first
    /// alone; on an object of two citizens it starts one at each citizen's tile; a plague at the
    /// area strikes each citizen on its tiles once, and on the object each of its citizens.
    #[test]
    fn game_calamities_take_the_area_or_each_unit() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area {
            x_min: 3,
            x_max: 5,
            y_min: 3,
            y_max: 5,
            anchor_x: 4,
            anchor_y: 4,
            ..Area::default()
        });
        let mut fixture = Fixture::new();
        fixture.classes[2].hit_points = 100;
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 74];
        sets[73][0] = 1 << 2;
        fixture.sets = sets;
        let famine = crate::calamity::Class {
            kind: crate::calamity::KIND_FAMINE,
            unit_set: 73,
            duration_milliseconds: 7000,
            ..crate::calamity::Class::default()
        };
        let plague = crate::calamity::Class {
            kind: crate::calamity::KIND_PLAGUE,
            unit_set: 73,
            duration_milliseconds: 7000,
            ..crate::calamity::Class::default()
        };
        fixture.calamities = vec![crate::calamity::Class::default(), famine, plague];
        let mut world = fixture.world(3);
        let first = world.spawn(0, 2, 7.5, 7.5, None).unwrap();
        let second = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
        parts.members[..2].copy_from_slice(&[first, second]);
        let members = Span { first: 0, count: 2 };
        parts.objects.push(Object { frozen: true, members, ..Object::default() });
        let mut triggers = parts.triggers();
        triggers.members_used = 2;
        let at_area = Effect {
            category: 5,
            kind: 2,
            calamity: 1,
            game_area: 2,
            game_at_area: true,
            ..Effect::default()
        };
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        let mut tiles: Vec<(u32, u32)> =
            (3..=5).flat_map(|x| (3..=5).map(move |y| (x, y))).collect();
        for k in 1..tiles.len() {
            let drawn = probe.integer_stored(0, i32::try_from(k).unwrap());
            tiles.swap(k, usize::try_from(drawn).unwrap());
        }
        triggers.trigger_calamity(&at_area, &mut world);
        let started = world.calamities();
        assert_eq!(started.len(), 1, "one at the area");
        #[allow(clippy::cast_precision_loss)]
        let centre = (tiles[0].0 as f32 + 0.5, tiles[0].1 as f32 + 0.5);
        assert_eq!((started[0].x, started[0].y), centre, "the shuffled first tile");
        let on_object = Effect { game_object: 1, game_at_area: false, ..at_area };
        triggers.trigger_calamity(&on_object, &mut world);
        let points: Vec<_> = world.calamities()[1..].iter().map(|c| (c.x, c.y)).collect();
        assert_eq!(points, [(7.5, 7.5), (4.5, 4.5)], "one at each unit's tile");
        let plague_at_area = Effect { calamity: 2, ..at_area };
        triggers.trigger_calamity(&plague_at_area, &mut world);
        let struck: Vec<_> = world.calamities()[3..].iter().map(|c| c.afflicted()[0]).collect();
        assert_eq!(struck, [second], "the citizen on the area's tiles, once");
        let plague_on_object = Effect { calamity: 2, ..on_object };
        triggers.trigger_calamity(&plague_on_object, &mut world);
        let struck: Vec<_> = world.calamities()[4..].iter().map(|c| c.afflicted()[0]).collect();
        assert_eq!(struck, [first, second], "each of the object's citizens");
    }

    /// A game graphic effect (kind 3) at an area shuffles the area's tiles (eight draws for nine
    /// tiles) unless it is rain or snow, and does nothing for an effect the game does not load.
    #[test]
    fn game_graphic_effects_shuffle_the_area() {
        use crate::graphic_effects::{NONE, RAIN};
        let mut parts = Parts::new(0);
        parts.areas.push(Area {
            x_min: 3,
            x_max: 5,
            y_min: 3,
            y_max: 5,
            anchor_x: 4,
            anchor_y: 4,
            ..Area::default()
        });
        let mut fixture = Fixture::new();
        fixture.graphic_effects = vec![NONE, 5, RAIN];
        let mut world = fixture.world(3);
        let mut triggers = parts.triggers();
        let effect = |calamity| Effect {
            category: 5,
            kind: 3,
            calamity,
            game_area: 2,
            game_at_area: true,
            ..Effect::default()
        };
        let before = world.random_state();
        triggers.graphic_effect(&effect(0), &mut world);
        triggers.graphic_effect(&effect(2), &mut world);
        triggers.graphic_effect(&effect(9), &mut world);
        assert_eq!(world.random_state(), before, "none for none, rain or a missing effect");
        let mut probe = rts_engine::random::Random::with_state(before);
        for k in 1..9 {
            probe.integer_stored(0, k);
        }
        triggers.graphic_effect(&effect(1), &mut world);
        assert_eq!(world.random_state(), probe.state(), "eight draws for nine tiles");
        // Both are kept for the view: the rain over its tiles' box, the other at one of them.
        use crate::shown_graphics::Place;
        let (shown, made) = world.shown_graphics();
        let shown: Vec<_> = shown.copied().collect();
        assert_eq!((made, shown[0].record, shown[1].record), (2, 2, 1), "two shown, in order");
        let whole = Place::Tiles { least: (3, 3), greatest: (5, 5), tiles: 9 };
        assert_eq!(shown[0].place, whole, "over the area");
        let Place::Tile { x, y } = shown[1].place else { panic!("at a tile") };
        assert!((3..=5).contains(&x) && (3..=5).contains(&y), "a tile of the area");
    }

    /// A tile disk (`FUN_00635288`): a radius of 1 or less is the tile holding the centre; a
    /// larger one each tile whose near edge lies within it.
    #[test]
    fn disks_list_the_tiles_within_reach() {
        let mut tiles = Vec::new();
        placement::disk_for_tests((4.0, 4.0), 1.0, &mut |t| tiles.push(t));
        assert_eq!(tiles, [(4, 4)], "one tile");
        tiles.clear();
        placement::disk_for_tests((4.0, 4.0), 1.2, &mut |t| tiles.push(t));
        assert!(tiles.contains(&(3, 3)) && tiles.contains(&(2, 4)) && tiles.contains(&(5, 3)));
        assert!(!tiles.contains(&(2, 2)), "a corner tile's corner is too far: {tiles:?}");
        assert_eq!(tiles.len(), 12, "four within, two beside each side: {tiles:?}");
    }

    /// A region's tiles (area kind 1) come as the sparse container builds its list
    /// (`BuildPointList` 1005fc87): x from the greatest down, each column's y upward; a
    /// rectangle's x upward.
    #[test]
    fn region_tiles_come_columns_last_first() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { anchor_x: 6, anchor_y: 6, kind: 1, ..Area::default() });
        parts.areas.push(Area { x_min: 5, y_min: 5, x_max: 7, y_max: 7, ..Area::default() });
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let mut triggers = parts.triggers();
        let count = triggers.list_area_tiles(2, &world);
        let tiles: Vec<(i32, i32)> = (0..count).map(|at| triggers.listed_tile(at)).collect();
        assert!(count > 9, "the whole land");
        assert!(tiles.windows(2).all(|w| w[0].0 > w[1].0 || w[0].0 == w[1].0 && w[0].1 < w[1].1));
        let count = triggers.list_area_tiles(3, &world);
        assert_eq!((triggers.listed_tile(0), triggers.listed_tile(count - 1)), ((5, 5), (7, 7)));
    }

    /// An area keeps its list (`GetTiles` 005aa1e1): used again within 3000 physics ticks of
    /// its last use it is given as it was; after a longer wait it is built again without being
    /// cleared, so a rectangle then lists its tiles twice, and a region (built afresh) once.
    #[test]
    fn kept_lists_grow_when_built_again() {
        let mut parts = Parts::new(0);
        parts.areas.push(Area { x_min: 5, y_min: 5, x_max: 7, y_max: 7, ..Area::default() });
        parts.areas.push(Area { anchor_x: 6, anchor_y: 6, kind: 1, ..Area::default() });
        let mut fixture = Fixture::new();
        let world = fixture.world(3);
        let mut triggers = parts.triggers();
        assert_eq!(triggers.list_area_tiles(2, &world), 9, "the rectangle once");
        let region = triggers.list_area_tiles(3, &world);
        let now = world.tick();
        triggers.storage.areas[2].listed_tick = now.wrapping_sub(2999);
        assert_eq!(triggers.list_area_tiles(2, &world), 9, "kept, and stamped again");
        assert_eq!(triggers.storage.areas[2].listed_tick, now, "the use stamped");
        triggers.storage.areas[2].listed_tick = now.wrapping_sub(3000);
        assert_eq!(triggers.list_area_tiles(2, &world), 18, "built again onto itself");
        assert_eq!(triggers.listed_tile(9), triggers.listed_tile(0), "the same tiles again");
        triggers.storage.areas[3].listed_tick = now.wrapping_sub(3000);
        assert_eq!(triggers.list_area_tiles(3, &world), region, "a region built afresh");
    }

    /// A trigger that draws a tile of a rectangle every 150 seconds for eighty hours, then places
    /// a unit there: the list has grown by its tiles each time, and each draw ranges over all of
    /// them and gives the tile the whole list written out would.
    #[test]
    fn an_area_used_for_hours_keeps_its_draws() {
        let mut parts = Parts::new(0);
        parts.tiles = vec![0; TILES_MAX];
        parts.areas.push(Area { x_min: 20, y_min: 20, x_max: 39, y_max: 39, ..Area::default() });
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        let mut triggers = parts.triggers();
        let once = triggers.list_area_tiles(2, &world);
        assert_eq!(once, 400, "every tile on the map");
        let tiles: Vec<(i32, i32)> = (0..once).map(|at| triggers.listed_tile(at)).collect();
        for listings in 2..=2000u32 {
            triggers.storage.areas[2].listed_tick = world.tick().wrapping_sub(3000);
            let mut probe = rts_engine::random::Random::with_state(world.random_state());
            let last = i32::try_from(once * listings - 1).unwrap();
            let at = u32::try_from(probe.integer_stored(0, last)).unwrap() % once;
            let drawn = triggers.area_tile_drawn(2, &mut world).unwrap();
            let wanted = tiles[crate::map::index(at)];
            assert_eq!((i32::from(drawn.0), i32::from(drawn.1)), wanted, "listing {listings}");
            assert_eq!(world.random_state(), probe.state(), "one draw");
        }
        // Past the 786,432 the list once held.
        let object = Object { area_test: 1, area: 2, ..Object::default() };
        let before = world.random_state();
        let placed = triggers.pick_target_point(&object, 1, false, &mut world);
        assert!(matches!(placed, Some(placement::Placed::Tile((20..=39, 20..=39)))));
        let mut probe = rts_engine::random::Random::with_state(before);
        for k in 1..i32::try_from(once * 2000).unwrap() {
            probe.integer_stored(0, k);
        }
        assert_eq!(world.random_state(), probe.state(), "a draw for every tile but the first");
    }

    /// A town area drawn from until its kept list is longer than the 262,144 tiles there once was
    /// room for, a hundred days of a town of five tiles.
    #[test]
    fn a_town_area_used_for_hours_keeps_its_draws() {
        let mut parts = Parts::new(0);
        parts.town_tiles = vec![0; TOWN_TILES_MAX];
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        for x in [18.5f32, 22.5] {
            let id = world.spawn(1, 4, x, 32.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
        }
        let towns = world.town_list(1);
        let mut hull = [(0i32, 0i32); 8];
        towns.vertices_into(towns.towns()[0].id, &mut hull);
        let (x, y) = hull[0];
        parts.areas.push(Area { anchor_x: x, anchor_y: y, kind: 2, ..Area::default() });
        let mut triggers = parts.triggers();
        triggers.area_tile_drawn(2, &mut world).unwrap();
        let once = triggers.storage.areas[2].kept.count;
        let rebuilds = (1u32 << 18) / once + 2;
        for _ in 1..rebuilds {
            triggers.storage.areas[2].listed_tick = world.tick().wrapping_sub(3000);
            let (_, drawn) = triggers.area_tile_drawn(2, &mut world).unwrap();
            assert_eq!(i32::from(drawn), y, "a tile of the row");
        }
        let kept = triggers.storage.areas[2].kept.count;
        assert_eq!(kept, once * rebuilds, "the town's tiles, each time");
        assert!(kept > 1 << 18, "more than there was room for");
    }

    /// A looping trigger's three-second message, queued twice a second for five hours: every one
    /// waits its turn, and a save holds them.
    #[test]
    fn a_looping_message_waits_its_turn_for_hours() {
        let message = Effect { category: 4, kind: 2, message_seconds: 3, ..Effect::default() };
        let build = || {
            let mut parts = Parts::new(0);
            parts.effects.push(message);
            parts
        };
        let (mut parts, mut others) = (build(), build());
        let (mut triggers, mut again) = (parts.triggers(), others.triggers());
        for pass in 0..5 * 3600 * 2u32 {
            triggers.requeue(1, (pass, false));
            triggers.step_dialogs();
            triggers.clock_ms += 500.0;
        }
        let (waiting, _) = triggers.dialogs();
        assert_eq!(waiting.len(), 30_000, "one in six has shown");
        assert!(waiting.windows(2).all(|w| w[0].unit + 1 == w[1].unit), "in order");
        let mut bytes = vec![0u8; 1 << 20];
        let length = triggers.save(&mut bytes).unwrap() as usize;
        again.restore(&bytes[..length]).unwrap();
        assert_eq!(again.dialogs(), triggers.dialogs(), "as saved");
    }

    /// Class changes past the copies kept do not stop the game: they are counted, in a save too,
    /// so that a saved game of the original's is refused rather than written without them.
    #[test]
    fn copies_past_the_room_are_counted() {
        let copy = extra::Extra { effect: 0, change: extra::Change::Player { player: 1 } };
        let (mut parts, mut others) = (Parts::new(0), Parts::new(0));
        let (mut triggers, mut again) = (parts.triggers(), others.triggers());
        for _ in 0..extra::EXTRAS_MAX {
            triggers.record(copy);
        }
        assert_eq!(triggers.report().extras_full, 0, "all kept");
        for _ in 0..3 {
            triggers.record(copy);
        }
        assert_eq!(triggers.report().extras_full, 3, "three left out");
        assert_eq!(triggers.extras().len(), extra::EXTRAS_MAX, "a full list");
        let mut bytes = vec![0u8; 1 << 23];
        let length = triggers.save(&mut bytes).unwrap() as usize;
        again.restore(&bytes[..length]).unwrap();
        assert_eq!((again.report(), again.extras().len()), (triggers.report(), extra::EXTRAS_MAX));
    }

    /// A town area lists its town's hull filled row by row (`EEAIArea::GetTiles` 004115eb):
    /// two buildings four tiles apart make one town whose hull is a segment, listed from one
    /// end to the other. The list is kept as the town was: a third building does not change
    /// it until the list is built again, which appends the grown town after it. An anchor in
    /// no town lists the anchor.
    #[test]
    fn town_areas_list_their_towns_hulls() {
        let mut parts = Parts::new(0);
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let build = |world: &mut World<'_>, x: f32| {
            let id = world.spawn(1, 4, x, 32.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
        };
        for x in [18.5f32, 22.5] {
            build(&mut world, x);
        }
        let towns = world.town_list(1);
        let mut hull = [(0i32, 0i32); 8];
        assert_eq!(towns.vertices_into(towns.towns()[0].id, &mut hull), 2, "a segment");
        let (a, b) = (hull[0], hull[1]);
        parts.areas.push(Area { anchor_x: a.0, anchor_y: a.1, kind: 2, ..Area::default() });
        parts.areas.push(Area { anchor_x: a.0, anchor_y: a.1 + 5, kind: 2, ..Area::default() });
        let mut triggers = parts.triggers();
        let count = triggers.list_area_tiles(2, &world);
        let tiles: Vec<(i32, i32)> = (0..count).map(|at| triggers.listed_tile(at)).collect();
        let (low, high) = (a.0.min(b.0), a.0.max(b.0));
        let segment: Vec<(i32, i32)> = (low..=high).map(|x| (x, a.1)).collect();
        assert_eq!(tiles, segment, "the segment's row, x ascending");
        build(&mut world, 20.5);
        assert_eq!(triggers.list_area_tiles(2, &world), count, "kept as it was");
        triggers.storage.areas[2].listed_tick = world.tick().wrapping_sub(3000);
        let again = triggers.list_area_tiles(2, &world);
        assert!(again >= 2 * count, "the town appended again: {again}");
        assert_eq!(triggers.listed_tile(0), tiles[0], "the old list first");
        assert_eq!(triggers.list_area_tiles(3, &world), 1, "no town: the anchor alone");
        assert_eq!(triggers.listed_tile(0), (a.0, a.1 + 5), "the anchor");
    }
}
