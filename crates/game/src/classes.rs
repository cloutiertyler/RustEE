//! Object classes: what the simulation needs from each `dbobjects` record, converted once at
//! load (`EEUnitClass::EEUnitClass` does the same in the original).
//!
//! Values keep the data's units unless a rule says otherwise: reload times become whole ticks,
//! rounding up, as every duration does (PORT.md, "Time"). A record that the simulation cannot
//! hold (a non-finite number, a value out of range) is an error at load, never later.

use crate::map::TILE_CLASS_COUNT;
use db::generated::dbobjects::{RECORD_BYTES, Row};

/// A behavior group's name, as `dbobjects` stores it: at most 52 bytes, zero-padded.
pub const BEHAVIOR_NAME_BYTES: usize = 52;
/// The most distinct behavior groups; the install has 59 scripts.
pub const BEHAVIOR_GROUP_COUNT_MAX: usize = 128;
/// The most classes; `dbobjects` has 724 records.
pub const CLASS_COUNT_MAX: usize = 1024;
/// Gather slots, in the original's order (`FUN_00636c96`).
pub const GATHER_SLOTS: usize = 7;
/// A class's sounds, in `dbobjects` order (`sound_0..5`).
pub const SOUND_SLOTS: usize = 6;
/// Combat types index the 6×6 weapon-to-hit table and the six armor values.
pub const COMBAT_TYPE_COUNT: usize = 6;
/// The longest reload the simulation accepts, in seconds: an hour.
const RELOAD_SECONDS_MAX: f32 = 3600.0;

/// A class's reach scale (`stats+0x84`), which starts at 1.0 (`InitializeFromClass` 00627942
/// copies the class's `+0x428`, which the loader sets to 1.0), so a class made by default
/// reaches as far as its templates say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach(pub f32);

impl Default for Reach {
    fn default() -> Self {
        Reach(1.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Class {
    /// Whether the record is in use (an empty slot otherwise).
    pub present: bool,
    pub hit_points: u32,
    pub line_of_sight: f32,
    pub minimum_range: f32,
    pub range: f32,
    /// The reload in milliseconds (`class+0x50c`, stats `+0x138`), which techs change: a unit
    /// counts its own down by the step's milliseconds (`crate::shots`).
    pub reload_milliseconds: u32,
    /// The rounds a unit of it starts with and takes off again with (`dbobjects` 0x214,
    /// `class+0x5a0`), and whether each shot spends one (0x218, `class+0x5e8`): the bombers.
    pub ammunition: u32,
    pub spends_ammunition: bool,
    pub maximum_velocity: f32,
    /// Stats techs change are floats, as in the original's `EEUnitClassUpgrade`.
    pub attack: f32,
    /// The row and column of the weapon-to-hit table, or `None` (-1 in the data) for objects
    /// that don't fight, such as projectiles and resources.
    pub combat_type: Option<u8>,
    pub armor: [f32; COMBAT_TYPE_COUNT],
    /// A `dbfamily` position, or -1.
    pub family: i32,
    /// Whether a `dbanimals` record names this object (class `+0x5d0` other than 1000, the index
    /// `EEAnimal::Find` 004cfad2 gives): such a resource is worked by any number of citizens
    /// (`notes/citizens.md` 6.7). Set by [`mark_animals`]; false until then.
    pub animal: bool,
    /// The column of the family table this class's attacks use (dbobjects `ammo_type`).
    pub ammo_type: i32,
    /// The tile classes the class may enter.
    pub passes: [bool; TILE_CLASS_COUNT],
    pub tile_size: u32,
    /// The radius units keep from each other, in tiles.
    pub outer_collision_sphere: f32,
    pub can_fly: bool,
    /// Whether its buildings need no flat ground (`build_on_elevation`, `dbobjects` 0x31a,
    /// `class+0x5ff`): the placement test then skips `RTSMap::IsTileFlat`.
    pub build_on_elevation: bool,
    pub work_rate: f32,
    /// Hundredths of its maximum hit points a builder's action repairs (`dbobjects` 0x168,
    /// `stats+0x140`; `notes/economy.md` 3.3).
    pub repair_rate: f32,
    /// The population a unit of it takes (`dbobjects` 0x1ac, `class+0x558`).
    pub population: u32,
    /// Whether a unit of it blocks movers (`dbobjects` 0x37c, `class+0x600`), and whether it
    /// walks through trees (0x3ac, `class+0x617`; `notes/world.md` 3.3.1).
    pub blocks: bool,
    pub passes_trees: bool,
    /// Whether it is a tree: `class+0x619`, which `EEUnitClass::EEUnitClass` (0061d466 to
    /// 0061d471) sets where the resource type (`+0x568`) is 3. Not the byte `dbobjects` 0x3ae,
    /// which the line before copies to `+0x618` alone and which most buildings have too. A
    /// trigger object keeps a dead tree among its candidates until it is deleted
    /// (`EESMObject::Resolve` 005b5cae, `crate::triggers`).
    pub is_tree: bool,
    /// Whether the scenario editor lets the world place it (`dbobjects` 0x245, `class+0x609`):
    /// animals, resources and ambients. The computer players' enemy search takes such a unit
    /// only while it attacks (`computer::enemies_near`).
    pub world_placeable: bool,
    /// Which shore water it keeps off, when it passes deep water (`dbobjects` 0x7c,
    /// `class+0x4e8`; `crate::routes::allowance`).
    pub movement_kind: i32,
    /// Whether its units push and are pushed by others (`path_obstacle`, `dbobjects` 0x208,
    /// `class+0x606`): with it, a unit's collisions are on (`u+0x2d8`; `crate::collision`).
    pub path_obstacle: bool,
    /// How much an uphill slope slows it (`slope_sensitivity`, `dbobjects` 0x354,
    /// `class+0x488`): below 1, its top speed on a slope of 30 degrees or more is `1 − this`
    /// of the flat one (`notes/movement.md` 1.4); 0.5 for most land units.
    pub slope_sensitivity: f32,
    /// Its upgrade (`dbobjects` 0x238, a `dbupgrade` position; `class+0x410`).
    pub upgrade: i32,
    /// The unit class (`dbobjects` 0x120, `class+0x4b4`): 22 for fishing boats, which
    /// civilization slots 9 and 17 tell apart.
    pub unit_class: i32,
    /// The unit kind (`dbobjects` 0x224, `class+0x4cc`): the computer players' unit selector
    /// groups classes by it; 27 marks limited units.
    pub unit_kind: i32,
    /// The unit kinds that counter this class, best first (`dbobjects` 0x228 to 0x230).
    pub counter_kinds: [i32; 3],
    /// Whether the computer players take the class along on an attack (`dbobjects` 0x2eb,
    /// `class+0x615`) and on a raid (0x2ec, `+0x616`): the priest, prophet and hero joins test
    /// it (`notes/computer_players.md` 5.6).
    pub ai_attack_use: bool,
    pub ai_raid_use: bool,
    /// Garrisons (`notes/garrisons.md` 1): the room, in population (`0x338`, `+0x550`), the
    /// count a new one starts with (`0x33c`), the tech naming its next tier (`0x340`), and
    /// whether this class may enter one (`0x381`, the citizens).
    pub garrison_capacity: u32,
    pub garrison_start: u32,
    pub garrison_tech: i32,
    pub can_garrison: bool,
    /// The share of a delivered load each garrisoned citizen adds (`0x360`).
    pub garrison_bonus: f32,
    /// Transports (`notes/movement.md` 5): the room, in population (`0x1b0`, `+0x54c`), the
    /// boarding reach (`0x3a4`, `+0x4a8`) and the unloading reach (`0x3a8`, `+0x4ac`), in
    /// tiles; and which transports this class fits in, by `crate::transport` kind: land
    /// (`0x1e8`), helicopter (`0x1e9`), naval (`0x1ea`) and the Fortress (`0x2e3`).
    pub transport_capacity: u32,
    pub load_range: f32,
    pub unload_range: f32,
    pub fits: [bool; 4],
    /// The scale of the reach of the class's area effects (`stats+0x84`, from the class's
    /// `+0x428`, 1.0 at load; civilization slot 19 adds to it), read by `GetRadiusScale_0066409a`.
    pub reach: Reach,
    /// Which upgrades the status box offers (`dbobjects` 0x1b4 to 0x1bc, `class+0x5ea` to
    /// `+0x5f2`): area effect, repair, then the shock, pierce, arrow, laser, gun and missile
    /// armours, then range (`upgrades::offered`).
    pub upgrade_flags: [bool; crate::upgrades::FLAGS],
    /// A player's upgrade levels bought per stat (the level is 1 plus these), the levels
    /// queued (stat indices, in order) and the head's time left (`notes/economy.md` 6.2).
    pub bought: [u8; crate::upgrades::STATS],
    pub upgrade_queue: [u8; crate::upgrades::QUEUE_MAX],
    pub upgrade_queued: u8,
    /// Kept unrounded (the queue's `+0x10`), since the tick it counts down by is
    /// (`World::update_upgrades_of`).
    pub upgrade_milliseconds: f32,
    pub carry_capacity: f32,
    /// For a resource, the type it yields; for a building, the type it accepts (1 for any);
    /// 0 for neither. Types 2 to 6 are food, wood, stone, gold and iron.
    pub resource_type: i32,
    /// How much a resource holds when placed; 0 for everything else.
    pub resource_amount: u32,
    /// Milliseconds to gather one unit, by slot: wood, stone, gold, iron, owned food,
    /// unowned food, other food (`notes/economy.md`, 2.2). 0 where the class can't gather it.
    pub gather_milliseconds: [u32; GATHER_SLOTS],
    /// The class fired as a projectile, or 0 or -1 for none.
    pub projectile: i32,
    /// How long a missile it launches flies straight before it steers, in milliseconds
    /// (`dbobjects+0x20c` seconds times 1000, truncated; `class+0x588`; `crate::missiles`).
    pub missile_boost_milliseconds: i32,
    /// The pitch a missile it launches is turned up by, in radians (`dbobjects+0x210` degrees
    /// times π/180, `class+0x478`).
    pub missile_pitch: f32,
    /// A `dbtechtree.tech` id.
    pub tech_id: i32,
    /// Which unit AI script drives it: an index into the names [`behavior_groups`] collects
    /// (`behavior_group_name`, `dbobjects+0xec`).
    pub behavior_group: u16,
    /// Its stance by default: a `dbunitbehavior` position (`dbobjects+0x390`).
    pub unit_behavior: i32,
    /// Fights hand to hand (`dbobjects+0x3b0`, `class+0x61a`): stances move such units freely
    /// under their own rule.
    pub melee: bool,
    /// How often an idle unit looks for enemies, in milliseconds (`dbobjects+0x1dc`).
    pub scan_milliseconds: u32,
    /// Tiles per second², radians per second² and radians per second (`dbobjects+0x98..0xa0`).
    pub acceleration: f32,
    pub angular_acceleration: f32,
    pub maximum_angular_velocity: f32,
    /// The firing arc in radians (`dbobjects+0xb4`, `class+0x45c`): a target is inside it within
    /// half the arc of the facing, and 2π fires all round. The class build replaces 0 with 20°
    /// (`0061c646`); a class made in code with 0 is read the same way (`crate::facing`).
    pub firing_arc: f32,
    /// Added to the facing before every facing test and turn (`dbobjects+0xb0`, `class+0x458`).
    pub facing_yaw_offset: f32,
    /// It may face its target backward as well (`dbobjects+0xb8`, `class+0x5f5`).
    pub can_face_backward: bool,
    /// The radius within which a waypoint short of the last counts as reached (`+0x204`).
    pub inner_collision_sphere: f32,
    /// The splash radius of its hits, in tiles (`dbobjects+0x90`, `stats+0xa0`); 0 for none.
    pub area_effect: f32,
    /// The share of a splash its own player's units take (`dbobjects+0x35c`, `class+0x494`);
    /// at 0 or below they are spared (`notes/combat.md` 1.6).
    pub friendly_splash: f32,
    /// It shoots over obstacles (`dbobjects+0x21b`, `class+0x5e9`): no line-of-fire test, and
    /// its projectiles take the high arc (`notes/combat.md` 2.5).
    pub ignores_line_of_fire: bool,
    /// It shoots high (`dbobjects+0x219`, `class+0x5f7`, stats `+0x15c`; `notes/animation.md` 7):
    /// it idles on its first idle animation only, and in high mode (`Unit::high`) attacks with
    /// animation 8, reloading half as long again.
    pub shoots_high: bool,
    /// Its units pitch and roll with the ground's slope (`dbobjects+0x1c8`, `+0x1c9`:
    /// `class+0x5f3`, `+0x5f4`; `AlignToGround_005ee7d7`).
    pub tilts: (bool, bool),
    /// It may be ordered to attack a place on the ground (`dbobjects+0x3af`, `class+0x5f6`).
    pub can_attack_ground: bool,
    /// Its rally point may be set (`dbobjects+0x234`, `class+0x607`): UI mode 2 and the right
    /// click with buildings selected send `EEMSetRallyGoal` only for such a class.
    pub can_set_rally_point: bool,
    /// Its living units keep their player in a conquest game (`dbobjects+0x246`).
    pub keeps_player_alive: bool,
    /// The record's own epoch (`dbobjects+0x70`), which the class's epoch (`class+0x508`)
    /// takes only when its tech is not in the tech tree (`crate::triggers::types`).
    pub record_epoch: i32,
    /// Listed in the editor's unit lists (`dbobjects+0x318`, `class+0x5f8`): a trigger object
    /// with no unit type takes only such classes (`EESMObject::UnitQualifies` 005b58a3).
    pub editor_listed: bool,
    /// The occupant room (`dbobjects+0x314`, `class+0x53c` -> `stats+0x13c`), 0 in every
    /// record: trigger unit attribute 53 reads it, and attribute 8's percentage is of it
    /// (`crate::triggers::stats`).
    pub occupant_room: i32,
    /// The altitude below which an airplane ramps its acceleration
    /// (`altitude_acceleration_threshold`, `dbobjects+0x1d4`, `class+0x418`); trigger unit
    /// attribute 67 reads it rounded (`crate::triggers::stats`).
    pub altitude_threshold: f32,
    /// What the computer players count it as when weighing armies (`ai_threat_value`,
    /// `dbobjects+0x370`, `class+0x540`): an armed class with none counts 1, as
    /// `EEUnitClass::EEUnitClass` (0061c35b) sets it.
    pub threat_value: u32,
    /// What a finished unit of the class adds to its owner's tally (`gained_tally`,
    /// `dbobjects+0x320`, `class+0x594`): `EEPlayer::OnUnitGained` (00555ce7) adds it to
    /// `+0xb0c` and `OnUnitKilled` (0055c397) takes it off, which only a save writes
    /// ([`crate::world::World::gained_tally`]).
    pub gained_tally: i32,
    /// A priest's conversion chance (dbobjects `+0x23c` × 0.01), the class's resistance to
    /// being converted (`+0x240`, 1 immune), its mana's maximum and regeneration every 5 s
    /// (`+0x388`, `+0x38c`), and the milliseconds before its first attempt (`+0x394`)
    /// (`notes/combat.md` 4.2).
    pub conversion_chance: f32,
    pub conversion_resistance: f32,
    pub mana_maximum: u32,
    pub mana_regeneration: u32,
    pub conversion_delay_milliseconds: u32,
    /// A healer's powers (`notes/actions.md` 10): the hit points it gives a second
    /// (`healing_points`, `dbobjects+0x1e0`, stats `+0x150`), the unit set of the objects it
    /// heals (`+0x350`), the seconds between its searches for someone to heal (`+0x398`), its
    /// reach (`+0x39c`), and the share of full health at or below which it heals (`+0x3a0`).
    pub healing_points: u32,
    /// The hit points a unit of it regains each second on its own (`dbobjects+0x1e4`,
    /// `class+0x578`; `EEUnitClass::RegenerateHitPoints_00625b47`, `notes/combat.md` 4.7): the
    /// heroes and the Mech Ares in the data. 0 for a class whose update never regenerates
    /// ([`REGENERATING_UNIT_CLASSES`]).
    pub hit_point_regeneration: u32,
    pub healable_set: i32,
    /// A wonder's power (`dbobjects+0x34c`, `class+0x5b4`; `game::wonders`): 1 conversions
    /// spread, 2 hit points, 3 sight, 4 population, 5 shared sight, 6 healing, 0 none. Powers 2
    /// and 6 act on the units of [`Class::healable_set`] (`class+0x5b8`).
    pub wonder_power: u8,
    /// Whether a unit of it is never in a building's way (`dbobjects` 0x249, `class+0x5fb`,
    /// `FUN_0062e5d2`): most map ambients (logs, rocks, seaweed), the cacti, vermin and flies.
    pub never_in_the_way: bool,
    /// The unit set (`dbobjects` 0x348, `class+0x59c`) whose units do not stand in the way of
    /// one of this class being placed (`FUN_0062e5d2`): the fish under a ship, or 0.
    pub overlap_set: i32,
    pub heal_search_seconds: f32,
    pub healing_range: f32,
    pub heal_threshold: f32,
    /// Its units may be disbanded for part of their price (`dbobjects+0x3ad`, `class+0x61b`;
    /// `EEMDisband`, `notes/command_panel.md` 3.8). No class of the user's data has it.
    pub disbandable: bool,
    /// It leaves an explosion object when killed (`dbobjects+0x384` positive, `class+0x408`),
    /// which is what lets it self-destruct (`EEMSelfDestruct`): the Mech Fury in the data.
    pub explodes: bool,
    /// The class of that object (`class+0x408`; 662, the Bomb for Explosive unit), 0 for none:
    /// a projectile its dying unit leaves, which blasts where it fell (`crate::shots`).
    pub explosion: u16,
    /// The class of the debris its unit leaves as it dies (`dbobjects+0x328`, `class+0x404`;
    /// 361, 362 or 364, the Debris of one to three tiles, on 64 buildings), 0 for none
    /// (`crate::debris`).
    pub debris: u16,
    /// Its units start cloaked (`dbobjects+0x37d`, `class+0x60e`: Sharpshooter, Sniper, Shock
    /// Trooper), and a cloaked unit is revealed to an enemy within `reveal_radius` tiles
    /// (`dbobjects+0x330`, `class+0x590`) plus half a tile (`crate::cloak`).
    pub cloaked: bool,
    pub reveal_radius: i32,
    /// The area effects its units carry (`dbobjects` `area_effect_1..4`, `dbareaeffect` ids,
    /// 0 or below for none), and a military hero's morale (`hero_morale`).
    pub area_effects: [i32; 4],
    pub hero_morale: f32,
    /// An airplane's flight time in milliseconds (`dbobjects` `flight_time_seconds` × 1000,
    /// `class+0x534`, stats `+0x130`): what techs, civilizations, upgrades and triggers change.
    /// Airplanes count it down in the air (`notes/actions.md` 11.1).
    pub flight_milliseconds: u32,
    /// Its flight: the height it keeps above the ground (`dbobjects` 0x1d4, `class+0x418`,
    /// the schema's `altitude_acceleration_threshold`), how far its hull or rotor bobs
    /// (`bob_height`, 0x358, `+0x48c`) and how far it banks in a turn (`bank_factor`, 0x1cc,
    /// `+0x454`); `crate::flight`.
    pub flight: crate::flight::Build,
    /// How long a body rots, in milliseconds (`class+0x548`: `dbobjects` `rot_time_seconds`
    /// times `DAT_008265c4`, 1000.0, truncated by `_ftol` at 0061c703): UnitRotting's entry
    /// starts the rot timer from it, and trigger unit attributes 14 and 15 take it as their
    /// percentage's base.
    pub rot_milliseconds: i32,
    /// An airport or aircraft carrier: objects 0x42, 0x7e and 0x7f, which join their owner's
    /// air traffic control (`FUN_005428b2`; `notes/actions.md` 11.1).
    pub airport: bool,
    /// An inert class (`dbobjects` 0x36c, `class+0x614`): houses, walls, props, path points.
    /// Its units join the active list only once their hit points are gone or they are killed,
    /// to play out their death (`AddUnit` 005549d1, `FUN_00616f30`, `EEComplexUnit::Kill`
    /// 005ed43f; `notes/units.md` 2).
    pub inert: bool,
    /// Its player may not delete its units: `dbobjects` 0x248 is 0 (`EEUnitClass` 0061cc23
    /// copies it to `class+0x613`, each unit's `+0x334` starts from it, and `FUN_005ec2c3`,
    /// which `EEMKillUnit::Execute` asks, refuses while that byte is 0): the volcano, the
    /// ambient props, flares and path points of the user's data (`crate::deletion`).
    pub undeletable: bool,
    /// The kind of air traffic control the class joins or asks (`class+0x28`, `dbobjects` 0x344):
    /// 1 for the Airport and the airplanes, 2 for the carriers and their fighters, else 0; the
    /// bodies of kind 2 airplanes shrink while low (`crate::airplane::low_scale`).
    pub air_traffic_kind: i32,
    /// Whether the class's priests may convert units of their own unit class (stats `+0x15f`,
    /// tech attribute 36) and buildings (stats `+0x15e`, attribute 37); both start false
    /// (`EEUnitClass::EEUnitClass` clears `class+0x60a`, `+0x60b`; `notes/economy.md` 5.3).
    pub converts_priests: bool,
    pub converts_buildings: bool,
    /// Whether the player's animals of this class stand still: the negation of stats `+0x160`,
    /// which `EEUnitClassUpgrade::InitializeFromClass` (00627942) sets to 1 and only trigger
    /// class attribute 40 changes (`FUN_005b80ff`). A herd joined takes its flag as active
    /// (`+0xf9`, `FUN_0049c882`) and a calm member wanders only while it is set (`FUN_0049f5ef`).
    /// Kept negated so that a class made by default roams.
    pub herds_still: bool,
    /// A share of the model's height (stats `+0xf8`, 0.5 from `InitializeFromClass`; trigger
    /// class attribute 41 changes it in hundredths). Only the view reads it (`FUN_0051d890`: a
    /// point on the unit at that share of its model's height, times its scale).
    pub marker_height: f32,
    /// Shares cut from the time to make it and from its price by civilization bonuses (slots 15
    /// and 23): 0 for none, so a made class costs and takes `(1 − cut)` of its tech's.
    pub time_cut: f32,
    pub cost_cut: f32,
    /// Its graphic, a position in `dbgraphics` (`dbobjects+0x12c`, class `+0x3dc`, stats
    /// `+0x68`); negative for none. Per player, tech effect kind 6 replaces it, and with it the
    /// animations below (`crate::media`).
    pub graphic: i32,
    /// Its own button, a `dbbuttons` position (`dbobjects+0x128`, class `+0x3e0`, stats
    /// `+0x64`), which tech effect kind 1 replaces per player (`crate::media`).
    pub button: i32,
    /// Its six sounds, `dbsounds` positions in `dbobjects` order (`sound_0..5`, class
    /// `+0x3e4..+0x3f8`): made (stats `+0x6c`), the two acknowledgements (`+0x74`), the two
    /// selections (`+0x7c`) and death (`+0x70`), which tech effect kinds 15 to 21 replace per
    /// player (`crate::media`); negative for none.
    pub sounds: [i32; SOUND_SLOTS],
    /// Its nine command buttons (`dbbuttons` positions, -1 for none), Action buttons 1 to 9
    /// (`notes/command_panel.md` 2.1).
    pub commands: [i32; 9],
    /// Whether one of its first eight command buttons is Set Unit Behavior (29), whose units
    /// take a stance sent to them (`class+0x621`, 0061c35b; read by `EEMSetUnitBehavior::Execute`
    /// 004bff1a).
    pub sets_behavior: bool,
    /// Whether one of its first eight command buttons is Patrol (18): the first half of
    /// `class+0x623`, whose other half asks its script for GetNextPatrolPoint
    /// (`GetActionEntry_00622017(0x1f54)`); `EEActiveGroup::DispatchGoal` (005dd463) reads both.
    pub patrol_button: bool,
    /// Whether its buildable list names a power, a tech of kind 5 (`class+0x61f`,
    /// [`mark_powers`]).
    pub casts_powers: bool,
    /// The techs of kind 5 in its buildable list (`class+0x2c`, count `+0x544`), in the list's
    /// order, as positions in the tech table: a computer player's caster judges each
    /// (`crate::computer::prophets`).
    pub powers: [u16; POWERS_MAX],
    pub power_count: u8,
    /// Its graphic's animations, in [`crate::animation::GRAPHIC_INDEX`] order.
    pub animations: [crate::animation::Animation; crate::animation::ANIMATIONS],
    /// How fast its turrets turn, radians a second (`turret_maximum_angular_velocity`,
    /// `dbobjects+0xa4`, `class+0x448`, stats `+0xb8`; `crate::turrets`).
    pub turret_speed: f32,
    /// The uniform scale its model is drawn at (`dbobjects+0xe8`, `class+0x42c`, stats `+0x98`):
    /// the class build keeps a value above 1e-4 and makes any other 0 (0061c512). Turret parts
    /// are placed at this scale (`crate::turrets`).
    pub model_scale: f32,
}

impl Class {
    /// Whether it fires a projectile (`class+0x3fc`, not null): the class link (0062188d) sets
    /// that only from a `projectile_object` above 0, so the many records of -1 have none, as
    /// those of 0.
    pub(crate) fn has_projectile(&self) -> bool {
        self.projectile > 0
    }
}

/// The least model scale the class build keeps (`DAT_00827ac0`, `0x38d1b717`).
const MODEL_SCALE_MIN: f32 = f32::from_bits(0x38d1_b717);

/// A record's model scale as the class build keeps it: above [`MODEL_SCALE_MIN`], or 0.
fn model_scale(value: f32) -> f32 {
    let kept = if value > MODEL_SCALE_MIN && value.is_finite() { value } else { 0.0 };
    assert!(kept == 0.0 || kept > MODEL_SCALE_MIN, "kept above the floor");
    assert!(kept == value || kept == 0.0, "kept or zeroed");
    kept
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassError {
    /// `dbobjects` is not a table of whole records.
    Table(db::Error),
    TooMany,
    /// Record `position` holds a value the simulation can't use.
    Invalid(u32),
}

/// A class's threat value: `ai_threat_value`, or 1 for an armed class with none
/// (`EEUnitClass::EEUnitClass`, 0061c35b).
fn threat_value(row: &Row<'_>) -> u32 {
    let stored = u32::try_from(row.ai_threat_value()).unwrap_or(0);
    let value = if stored == 0 && row.attack() > 0 { 1 } else { stored };
    assert!(value >= stored, "only raised");
    assert!(row.attack() <= 0 || value > 0, "an armed class counts");
    value
}

/// The unit classes `CreateUnitClassesFromDatabase_0062188d` makes a class object for.
const UNIT_CLASSES: core::ops::RangeInclusive<i32> = 0..=0x1d;

/// Reads every record of `dbobjects` into `classes`, by position, and returns how many are in
/// use: those with an id, whose `in_game` byte (`0xe4`) is set and whose unit class is one of
/// [`UNIT_CLASSES`]. The class table keeps null for any other
/// (`CreateUnitClassesFromDatabase_0062188d`), so nothing that walks or names classes finds it. `classes` must hold at least as many entries as the table has records.
pub fn load(objects: &[u8], classes: &mut [Class]) -> Result<u32, ClassError> {
    let table = db::Table::parse(objects, RECORD_BYTES).map_err(ClassError::Table)?;
    if crate::map::index(table.count()) > classes.len() || classes.len() > CLASS_COUNT_MAX {
        return Err(ClassError::TooMany);
    }
    assert!(table.count() <= u32::try_from(CLASS_COUNT_MAX).expect("small"));
    classes.fill(Class::default());
    let mut present: u32 = 0;
    for position in 0..table.count() {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        if row.object_id() == -1 || !row.in_game() || !UNIT_CLASSES.contains(&row.unit_class()) {
            continue;
        }
        let class = convert(&row).ok_or(ClassError::Invalid(position))?;
        classes[crate::map::index(position)] = class;
        present += 1;
    }
    assert!(present <= table.count());
    assert_eq!(classes.iter().filter(|c| c.present).count(), crate::map::index(present));
    Ok(present)
}

/// Marks the classes `dbanimals` names (`unit_type`, a `dbobjects` position as `load` reads it):
/// each gets `animal`. Returns how many records were read. `classes` must be what [`load`]
/// filled; a record naming no class is refused.
pub fn mark_animals(animals: &[u8], classes: &mut [Class]) -> Result<u32, ClassError> {
    use db::generated::dbanimals::{RECORD_BYTES, Row};
    let table = db::Table::parse(animals, RECORD_BYTES).map_err(ClassError::Table)?;
    for position in 0..table.count() {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        let class = usize::try_from(row.unit_type()).ok().and_then(|at| classes.get_mut(at));
        let Some(class) = class.filter(|c| c.present) else {
            return Err(ClassError::Invalid(position));
        };
        class.animal = true;
    }
    assert!(classes.iter().filter(|c| c.animal).all(|c| c.present), "only classes in use");
    assert!(classes.iter().filter(|c| c.animal).count() <= crate::map::index(table.count()));
    Ok(table.count())
}

/// Collects the distinct behavior group names of the present classes into `names`, in record
/// order (the original caches one action table per name, `FUN_00619ac0`), sets each class's
/// `behavior_group` to its name's index, and returns how many names there are. The caller loads
/// `<name>.tai` for each. `classes` must be what [`load`] filled from the same table.
pub fn behavior_groups(
    objects: &[u8],
    classes: &mut [Class],
    names: &mut [[u8; BEHAVIOR_NAME_BYTES]],
) -> Result<u32, ClassError> {
    let table = db::Table::parse(objects, RECORD_BYTES).map_err(ClassError::Table)?;
    if crate::map::index(table.count()) > classes.len() {
        return Err(ClassError::TooMany);
    }
    let mut count = 0u32;
    for position in 0..table.count() {
        let class = &mut classes[crate::map::index(position)];
        if !class.present {
            continue;
        }
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        let mut name = [0u8; BEHAVIOR_NAME_BYTES];
        let text = row.behavior_group_name();
        assert!(text.len() <= BEHAVIOR_NAME_BYTES, "the reader bounds the text");
        name[..text.len()].copy_from_slice(text);
        let known = names[..crate::map::index(count)].iter().position(|n| *n == name);
        let group = match known {
            Some(group) => u32::try_from(group).expect("bounded by the count"),
            None => {
                let slot = names.get_mut(crate::map::index(count)).ok_or(ClassError::TooMany)?;
                *slot = name;
                count += 1;
                count - 1
            }
        };
        class.behavior_group = u16::try_from(group).map_err(|_| ClassError::TooMany)?;
        assert_eq!(names[crate::map::index(group)], name, "the class names its group");
    }
    assert!(crate::map::index(count) <= names.len());
    assert!(classes.iter().all(|c| !c.present || u32::from(c.behavior_group) < count.max(1)));
    Ok(count)
}

/// Whether a record's distances, speeds and rates are numbers the simulation can use: finite
/// and not negative.
fn usable(row: &Row<'_>) -> bool {
    let finite = [row.line_of_sight(), row.minimum_range(), row.range(), row.maximum_velocity()];
    let rates = [
        row.work_rate(),
        row.carry_capacity(),
        row.reload_time_seconds(),
        row.outer_collision_sphere(),
    ];
    let usable = finite.iter().chain(&rates).all(|v| v.is_finite() && *v >= 0.0);
    assert!(!usable || row.range() >= 0.0, "a usable range");
    assert!(!usable || row.maximum_velocity().is_finite(), "a usable speed");
    usable
}

/// A class's nine command buttons (`dbobjects` 0x16c..0x18c): `dbbuttons` positions, -1 for
/// none.
/// The command buttons the constructor scans for `+0x621` and `+0x623`: the first eight of nine.
const COMMANDS_SCANNED: usize = 8;
/// The Set Unit Behavior and Patrol commands (`dbbuttons` positions 29 and 18).
const SET_UNIT_BEHAVIOR: i32 = 29;
const PATROL: i32 = 18;
/// The farthest a class sees (`DAT_00832074`): the constructor cuts a longer line of sight to it
/// and logs the record.
pub const LINE_OF_SIGHT_MAX: f32 = 32.0;
/// A power: the tech kind that grants a calamity (`dbtechtree` kind 5).
const POWER_KIND: i32 = 5;
/// The most powers kept of one class's buildable list (port-only bound; `tests/users_classes.rs`
/// checks that the user's data stays under it).
pub const POWERS_MAX: usize = 16;
const _: () = assert!(COMMANDS_SCANNED < 9, "the ninth is not scanned");

/// The line of sight the constructor keeps (0061c35b): the record's, at most
/// [`LINE_OF_SIGHT_MAX`].
fn sight_clamped(sight: f32) -> f32 {
    let kept = if LINE_OF_SIGHT_MAX < sight { LINE_OF_SIGHT_MAX } else { sight };
    assert!(kept <= LINE_OF_SIGHT_MAX || kept.is_nan(), "at most the farthest");
    assert!(kept.to_bits() == sight.to_bits() || sight > LINE_OF_SIGHT_MAX, "cut only beyond");
    kept
}

/// `EEUnitClass::EEUnitClass` (0061c35b, from 0061ce6b): a class casts powers (`+0x61f`) when one
/// of the first `buildable_tech_count` entries of its buildable list (`dbobjects+0x47c`, 200
/// tech ids) names a tech of kind 5 (looked up by `FUN_004019a1`; record `+0x48`). `techs` are
/// the rules' techs sorted by id; `classes` what [`load`] filled. Returns how many cast powers.
///
/// The powers themselves are kept too, in the list's order ([`Class::powers`]); a list naming
/// more than [`POWERS_MAX`] is refused.
pub fn mark_powers(
    objects: &[u8],
    techs: &[crate::techs::Tech],
    classes: &mut [Class],
) -> Result<u32, ClassError> {
    const LIST_AT: u32 = 0x47c;
    const LIST_LENGTH: u32 = 200;
    let table = db::Table::parse(objects, RECORD_BYTES).map_err(ClassError::Table)?;
    if crate::map::index(table.count()) > classes.len() {
        return Err(ClassError::TooMany);
    }
    let mut casting = 0;
    for position in 0..table.count() {
        let record = table.record(position).expect("in range");
        let row = Row::new(record).expect("whole records");
        let class = &mut classes[crate::map::index(position)];
        if !class.present {
            continue;
        }
        let count = u32::try_from(row.buildable_tech_count()).unwrap_or(0).min(LIST_LENGTH);
        (class.powers, class.power_count) = ([0; POWERS_MAX], 0);
        for at in 0..count {
            let id = record.i32_at(LIST_AT + 4 * at).expect("inside the record");
            let Ok(found) = techs.binary_search_by_key(&id, |t| t.id) else { continue };
            if techs[found].kind != POWER_KIND {
                continue;
            }
            let held = usize::from(class.power_count);
            if held == POWERS_MAX {
                return Err(ClassError::TooMany);
            }
            class.powers[held] = u16::try_from(found).map_err(|_| ClassError::TooMany)?;
            class.power_count += 1;
        }
        let power = class.power_count > 0;
        class.casts_powers = power;
        casting += u32::from(power);
    }
    assert!(casting <= table.count(), "at most every class");
    assert!(techs.windows(2).all(|w| w[0].id < w[1].id), "sorted by id");
    Ok(casting)
}

fn commands_of(row: &Row<'_>) -> [i32; 9] {
    let commands = [
        row.command_1(),
        row.command_2(),
        row.command_3(),
        row.command_4(),
        row.command_5(),
        row.command_6(),
        row.command_7(),
        row.command_8(),
        row.command_9(),
    ];
    assert_eq!(commands.len(), 9, "the nine Action buttons");
    assert!(commands.iter().all(|c| *c >= -1), "a button or none");
    commands
}

/// `class` with the record's media: its graphic, its button and its six sounds, which tech
/// effects replace per player (`crate::media`).
fn with_media(class: Class, row: &Row<'_>) -> Class {
    let made =
        Class { graphic: row.graphic(), button: row.button(), sounds: sounds_of(row), ..class };
    assert_eq!(made.graphic, row.graphic(), "the record's graphic");
    assert_eq!(made.present, class.present, "the same class");
    made
}

/// A class's six sounds (`dbobjects` `sound_0..5`, class `+0x3e4..+0x3f8`), in record order.
fn sounds_of(row: &Row<'_>) -> [i32; SOUND_SLOTS] {
    let sounds =
        [row.sound_0(), row.sound_1(), row.sound_2(), row.sound_3(), row.sound_4(), row.sound_5()];
    assert_eq!(sounds.len(), SOUND_SLOTS, "six sounds");
    sounds
}

/// `class` with the record's powers: its conversion fields and its area effects
/// (`notes/combat.md` 4.2, 4.5), and its population and blocking (`notes/economy.md` 1.2,
/// `notes/world.md` 3.3.1).
#[allow(clippy::cast_precision_loss, reason = "small percentages and morale")]
fn with_powers(class: Class, row: &Row<'_>) -> Class {
    let made = Class {
        conversion_chance: finite_or_zero(row.conversion_chance_percent() as f32 * 0.01),
        conversion_resistance: finite_or_zero(row.conversion_resistance()).min(1.0),
        mana_maximum: u32::try_from(row.mana_maximum()).unwrap_or(0),
        mana_regeneration: u32::try_from(row.mana_regeneration()).unwrap_or(0),
        conversion_delay_milliseconds: u32::try_from(row.conversion_delay_milliseconds())
            .unwrap_or(0),
        area_effects: [
            row.area_effect_1(),
            row.area_effect_2(),
            row.area_effect_3(),
            row.area_effect_4(),
        ],
        hero_morale: row.hero_morale() as f32,
        friendly_splash: finite_or_zero(row.friendly_splash_factor()).min(1000.0),
        ignores_line_of_fire: row.ignores_line_of_fire(),
        shoots_high: row.shoots_high(),
        tilts: (row.tilts_with_terrain_pitch(), row.tilts_with_terrain_roll()),
        can_attack_ground: row.can_attack_ground(),
        can_set_rally_point: row.can_set_rally_point(),
        population: u32::try_from(row.population().clamp(0, 1000)).expect("clamped"),
        blocks: row.blocks(),
        passes_trees: row.passes_trees(),
        is_tree: row.resource_type() == 3,
        world_placeable: row.editor_world_placeable(),
        path_obstacle: row.path_obstacle(),
        slope_sensitivity: finite_or_zero(row.slope_sensitivity()),
        upgrade: row.upgrade(),
        unit_class: row.unit_class(),
        unit_kind: row.unit_kind(),
        counter_kinds: [row.counter_kind_1(), row.counter_kind_2(), row.counter_kind_3()],
        ai_attack_use: row.ai_attack_use(),
        ai_raid_use: row.ai_raid_use(),
        garrison_capacity: u32::try_from(row.garrison_capacity().clamp(0, 1000)).expect("clamped"),
        garrison_start: u32::try_from(row.garrison_start().clamp(0, 1000)).expect("clamped"),
        garrison_tech: row.garrison_upgrade_tech(),
        can_garrison: row.can_garrison(),
        transport_capacity: u32::try_from(row.transport_capacity().clamp(0, 1000))
            .expect("clamped"),
        load_range: finite_or_zero(row.load_range()).clamp(0.0, 64.0),
        unload_range: finite_or_zero(row.unload_range()).clamp(0.0, 64.0),
        fits: [
            row.fits_land_transport(),
            row.fits_helicopter_transport(),
            row.fits_naval_transport(),
            row.fits_fortress(),
        ],
        garrison_bonus: if row.garrison_bonus().is_finite() {
            row.garrison_bonus().clamp(0.0, 1.0)
        } else {
            0.0
        },
        herds_still: false,
        marker_height: 0.5,
        upgrade_flags: [
            row.upgrades_area_effect(),
            row.upgrades_repair(),
            row.upgrades_shock_armor(),
            row.upgrades_pierce_armor(),
            row.upgrades_arrow_armor(),
            row.upgrades_laser_armor(),
            row.upgrades_gun_armor(),
            row.upgrades_missile_armor(),
            row.upgrades_range(),
        ],
        ..class
    };
    assert!((0.0..=1.0).contains(&made.conversion_resistance), "a share");
    assert!(made.conversion_chance >= 0.0 && made.hero_morale.is_finite(), "powers are numbers");
    assert!(made.population <= 1000, "a bounded population");
    assert!(!made.converts_priests && !made.converts_buildings, "only techs grant these");
    assert!((0.0..=1000.0).contains(&made.friendly_splash), "a bounded friendly share");
    assert!(made.transport_capacity <= 1000, "a bounded transport room");
    assert!(made.load_range <= 64.0 && made.unload_range <= 64.0, "bounded reaches");
    assert!((0.0..=1.0).contains(&made.garrison_bonus), "a garrison rate is a share");
    made
}

/// The families of building objects that count as one when an order is shared across a
/// selection (`EEUnitClass::IsEquivalentObjectId_00620f6b`): the town center and capitol; the
/// two objects 0x24 and 0x41; and seven more. An object outside every family is equivalent to
/// none, not even itself (callers test equality first).
const EQUIVALENT_OBJECTS: [&[u16]; 3] =
    [&[0x23, 0x29], &[0x24, 0x41], &[0x22, 0x36, 0x3f, 0x40, 0x44, 0x45, 0x24a]];

/// Whether object `other` belongs to the same building family as `own`
/// (`EEUnitClass::IsEquivalentObjectId_00620f6b`): Set Rally Point gives every selected
/// building of an equivalent object the same point (`EEMSetRallyGoal::Execute` 004be00d).
pub fn equivalent_objects(own: u16, other: u16) -> bool {
    let family = EQUIVALENT_OBJECTS.iter().find(|family| family.contains(&own));
    let same = family.is_some_and(|family| family.contains(&other));
    assert!(!same || family.is_some(), "only a family member has equivalents");
    assert!(!same || equivalent_family_member(other), "symmetric: the other is a member too");
    same
}

fn equivalent_family_member(object: u16) -> bool {
    let member = EQUIVALENT_OBJECTS.iter().any(|family| family.contains(&object));
    assert!(EQUIVALENT_OBJECTS.iter().all(|family| !family.is_empty()), "no empty family");
    member
}

const _: () = assert!(EQUIVALENT_OBJECTS.len() == 3, "three families");

/// The objects that hold airplanes and run an air traffic control: the airport (0x42) and the
/// two aircraft carriers (0x7e, 0x7f; `SetConstructionFinished` 005eff65).
const AIRPORT_OBJECTS: [i32; 3] = [0x42, 0x7e, 0x7f];

/// The unit classes (`dbobjects` 0x120) whose class object's update (slot 45) reaches
/// `RegenerateHitPoints_00625b47`, read from the class factory `CreateUnitClassesFromDatabase`
/// (0062188d) and the vtables in the binary: `EEUCLand::UpdateUnit` 00605347 (5, 8, 15, and 23
/// through its thunk 006055d9), `EEUCHelicopter::UpdateUnit` 006048ae (7), and
/// `EEUCBasicPriest::UpdateUnit` 00600664 (26, and 13 and 14 through 00604e69). Citizens,
/// buildings, ships, airplanes, transports and projectiles never regenerate.
pub const REGENERATING_UNIT_CLASSES: [i32; 8] = [5, 7, 8, 13, 14, 15, 23, 26];

/// `class` with the record's healing powers (`notes/actions.md` 10), its flight time, and
/// whether it may be disbanded or self-destructed; a negative or unknown number reads as none.
fn with_healing(class: Class, row: &Row<'_>) -> Class {
    let made = Class {
        flight_milliseconds: u32::try_from(row.flight_time_seconds().clamp(0, 3600))
            .expect("clamped")
            * 1000,
        healing_points: u32::try_from(row.healing_points().clamp(0, 100_000)).expect("clamped"),
        hit_point_regeneration: if REGENERATING_UNIT_CLASSES.contains(&row.unit_class()) {
            u32::try_from(row.hit_point_regeneration().clamp(0, 100_000)).expect("clamped")
        } else {
            0
        },
        healable_set: row.healable_unit_set(),
        wonder_power: u8::try_from(row.wonder_power()).ok().filter(|p| *p <= 6).unwrap_or(0),
        never_in_the_way: row.never_in_the_way(),
        overlap_set: row.overlap_unit_set(),
        heal_search_seconds: finite_or_zero(row.heal_search_seconds()).clamp(0.0, 3600.0),
        healing_range: finite_or_zero(row.healing_range()).clamp(0.0, 64.0),
        heal_threshold: finite_or_zero(row.heal_threshold()).clamp(0.0, 1.0),
        disbandable: row.disbandable(),
        explodes: row.explosion_object() > 0,
        explosion: u16::try_from(row.explosion_object()).unwrap_or(0),
        debris: u16::try_from(row.debris_object()).unwrap_or(0),
        cloaked: row.cloaked(),
        reveal_radius: row.reveal_radius().clamp(0, 64),
        airport: AIRPORT_OBJECTS.contains(&row.object_id()),
        inert: row.inert(),
        // The schema calls the byte `default_stance`; its readers make it the deletable flag.
        undeletable: row.default_stance() == 0,
        air_traffic_kind: row.air_traffic_kind().clamp(0, 15),
        rot_milliseconds: rot_milliseconds(row.rot_time_seconds()),
        ..class
    };
    assert_eq!(
        made.airport,
        AIRPORT_OBJECTS.contains(&row.object_id()),
        "only the three hold airplanes"
    );
    assert!(made.explodes == (row.explosion_object() > 0), "a positive object explodes");
    assert!((0..=64).contains(&made.reveal_radius), "a bounded reveal radius");
    assert!(made.healing_points <= 100_000, "a bounded rate");
    assert!(made.hit_point_regeneration <= 100_000, "a bounded regeneration");
    assert!(made.flight_milliseconds <= 3_600_000, "at most an hour aloft");
    assert!(made.healing_range <= 64.0 && made.heal_search_seconds <= 3600.0, "bounded");
    assert!((0.0..=1.0).contains(&made.heal_threshold), "a share of full health");
    made
}

/// `class+0x548` from the record's seconds: `fld`, `fmul` by 1000.0, then `_ftol` (0053ba92),
/// which truncates; held to a day either way.
fn rot_milliseconds(seconds: f32) -> i32 {
    let kept = if seconds.is_finite() { seconds.clamp(-86_400.0, 86_400.0) } else { 0.0 };
    let whole = (crate::scalar::X87::load(kept) * 1000.0f32).truncate();
    assert!(whole.abs() <= 86_400_000, "a day at most");
    assert!(seconds.is_finite() || whole == 0, "nothing for a malformed number");
    whole
}

fn convert(row: &Row<'_>) -> Option<Class> {
    if !usable(row) {
        return None;
    }
    let combat_type = match row.combat_type() {
        -1 => None,
        code => Some(u8::try_from(code).ok().filter(|t| usize::from(*t) < COMBAT_TYPE_COUNT)?),
    };
    let class = Class {
        present: true,
        hit_points: u32::try_from(row.hit_points()).ok()?,
        line_of_sight: sight_clamped(row.line_of_sight()),
        minimum_range: row.minimum_range(),
        range: row.range(),
        // The class keeps the word as it is (`class+0x5a0`); every reader takes it unsigned.
        ammunition: u32::from_ne_bytes(row.ammunition().to_ne_bytes()),
        spends_ammunition: row.spends_ammunition(),
        reload_milliseconds: reload_milliseconds(row.reload_time_seconds())?,
        maximum_velocity: row.maximum_velocity(),
        attack: row.attack() as f32,
        combat_type,
        armor: [
            row.armor_combat_type_0() as f32,
            row.armor_combat_type_1() as f32,
            row.armor_combat_type_2() as f32,
            row.armor_combat_type_3() as f32,
            row.armor_combat_type_4() as f32,
            row.armor_combat_type_5() as f32,
        ],
        family: row.family(),
        ammo_type: row.ammo_type(),
        passes: passes(row),
        tile_size: u32::try_from(row.tile_size()).ok()?,
        outer_collision_sphere: row.outer_collision_sphere(),
        can_fly: row.can_fly(),
        build_on_elevation: row.build_on_elevation(),
        work_rate: row.work_rate(),
        #[allow(clippy::cast_precision_loss, reason = "a small rate")]
        repair_rate: row.repair_rate().clamp(0, 10_000) as f32,
        carry_capacity: row.carry_capacity(),
        resource_type: row.resource_type(),
        resource_amount: whole(row.resource_amount())?,
        gather_milliseconds: [
            whole(row.gather_rate_wood())?,
            whole(row.gather_rate_stone())?,
            whole(row.gather_rate_gold())?,
            whole(row.gather_rate_iron())?,
            whole(row.gather_rate_food_owned())?,
            whole(row.gather_rate_food_unowned())?,
            whole(row.gather_rate_food_other())?,
        ],
        projectile: row.projectile_object(),
        missile_boost_milliseconds: missile_boost(row.missile_boost_seconds()),
        missile_pitch: missile_pitch(row.missile_pitch_degrees()),
        tech_id: row.tech_id(),
        behavior_group: 0,
        unit_behavior: row.unit_behavior(),
        melee: row.melee(),
        scan_milliseconds: u32::try_from(row.scan_milliseconds()).ok()?,
        acceleration: finite_or_zero(row.acceleration()),
        angular_acceleration: finite_or_zero(row.angular_acceleration()),
        maximum_angular_velocity: finite_or_zero(row.maximum_angular_velocity()),
        inner_collision_sphere: finite_or_zero(row.inner_collision_sphere()),
        area_effect: finite_or_zero(row.area_effect()),
        keeps_player_alive: row.keeps_player_alive(),
        record_epoch: row.epoch(),
        editor_listed: row.editor_listed(),
        occupant_room: row.occupant_room(),
        altitude_threshold: finite_or_zero(row.altitude_acceleration_threshold()),
        threat_value: threat_value(row),
        gained_tally: row.gained_tally(),
        commands: commands_of(row),
        sets_behavior: commands_of(row)[..COMMANDS_SCANNED].contains(&SET_UNIT_BEHAVIOR),
        patrol_button: commands_of(row)[..COMMANDS_SCANNED].contains(&PATROL),
        animations: [crate::animation::Animation::default(); crate::animation::ANIMATIONS],
        ..Class::default()
    };
    let class = with_media(with_facing(with_healing(with_powers(class, row), row), row), row);
    let class = Class { flight: crate::flight::Build::of(row), ..class };
    assert!(class.present);
    assert!(class.combat_type.is_none_or(|t| usize::from(t) < COMBAT_TYPE_COUNT));
    Some(class)
}

/// A missile's straight flight in milliseconds: `fld` the seconds, `fmul` 1000.0f
/// (`DAT_008265c4`) and `_ftol` of the unrounded product (`EEUnitClass::EEUnitClass` 0061caf2).
/// A value that is not finite counts as none.
fn missile_boost(seconds: f32) -> i32 {
    let kept = if seconds.is_finite() { seconds.clamp(-1.0e6, 1.0e6) } else { 0.0 };
    let milliseconds = (crate::scalar::X87::load(kept) * 1000.0f32).truncate();
    assert!(milliseconds.unsigned_abs() <= 1_000_000_000, "within the clamp");
    assert!(kept != 0.0 || milliseconds == 0, "none is none");
    milliseconds
}

/// A missile's launch pitch in radians: `fld` the degrees, `fmul` `DAT_00830798` (π/180 as an
/// `f32`), stored (`EEUnitClass::EEUnitClass` 0061cb09).
fn missile_pitch(degrees: f32) -> f32 {
    let kept = if degrees.is_finite() { degrees } else { 0.0 };
    let radians = (crate::scalar::X87::load(kept) * DEGREE).store();
    assert!(radians.is_finite(), "a finite pitch");
    assert!(kept != 0.0 || radians == 0.0, "level is level");
    radians
}

/// One degree in radians as the class build multiplies by it (`DAT_00830798`, `0x3c8efa35`).
const DEGREE: f32 = f32::from_bits(0x3c8e_fa35);

/// A non-negative finite value, else 0 (the class then moves as if it had none).
/// `stats` with the top speed `speed` (`EEUnitClassUpgrade::SetSpeed` 00628051), which every
/// change of speed goes through (upgrades, tech effects, civilization bonuses, triggers): the
/// acceleration, the maximum angular velocity, the angular acceleration and the turret speed
/// (`stats+0xb8`) become the base class's times `speed` over its top speed, the ratio kept
/// unrounded on the x87 stack and each product stored once. The reciprocals beside them are
/// not kept. A base that does not move is left as it is **[port: the original divides by
/// zero, and no speed change reaches such a class]**.
pub fn set_speed(stats: &mut Class, base: &Class, speed: f32) {
    assert!(speed.is_finite(), "a speed");
    stats.maximum_velocity = speed;
    if base.maximum_velocity <= 0.0 || base.maximum_velocity.is_nan() {
        return;
    }
    let ratio = crate::scalar::X87::load(speed) / base.maximum_velocity;
    let scaled = |value: f32| (crate::scalar::X87::load(value) * ratio).store();
    stats.acceleration = scaled(base.acceleration);
    stats.maximum_angular_velocity = scaled(base.maximum_angular_velocity);
    stats.angular_acceleration = scaled(base.angular_acceleration);
    stats.turret_speed = scaled(base.turret_speed);
    assert!(stats.acceleration.is_finite(), "a finite acceleration");
    assert!(stats.maximum_angular_velocity.is_finite(), "a finite turn rate");
}

fn finite_or_zero(value: f32) -> f32 {
    let kept = if value.is_finite() && value > 0.0 { value } else { 0.0 };
    assert!(kept >= 0.0);
    assert!(kept == value || kept == 0.0, "kept or zeroed");
    kept
}

/// The class with its facing: firing arc, yaw offset and backward facing (`notes/combat.md` 2.7).
fn with_facing(class: Class, row: &Row<'_>) -> Class {
    let faced = Class {
        firing_arc: crate::facing::firing_arc(row.firing_arc_radians()),
        facing_yaw_offset: finite_or_nothing(row.facing_yaw_offset()),
        can_face_backward: row.can_face_backward(),
        movement_kind: row.movement_kind(),
        turret_speed: finite_or_nothing(row.turret_maximum_angular_velocity()),
        model_scale: model_scale(row.model_scale()),
        ..class
    };
    assert!(faced.firing_arc > 0.0, "the build gives every class an arc");
    assert!(faced.facing_yaw_offset.is_finite());
    faced
}

/// A finite value of either sign, else 0.
fn finite_or_nothing(value: f32) -> f32 {
    let kept = if value.is_finite() { value } else { 0.0 };
    assert!(kept.is_finite());
    assert!(kept == value || kept == 0.0, "kept or zeroed");
    kept
}

/// The tile classes a record may enter, one flag per class; snow (5) reuses grass's byte, as
/// `EEUnitClass::EEUnitClass` copies them.
fn passes(row: &Row<'_>) -> [bool; TILE_CLASS_COUNT] {
    let grass = row.passes_tile_class_0_and_5();
    let passes = [
        grass,
        row.passes_tile_class_1(),
        row.passes_tile_class_2(),
        row.passes_tile_class_3(),
        row.passes_tile_class_4(),
        grass,
        row.passes_tile_class_6(),
        row.passes_tile_class_7(),
        row.passes_tile_class_8(),
        row.passes_tile_class_9(),
        row.passes_tile_class_10(),
        row.passes_tile_class_11(),
    ];
    assert_eq!(passes[0], passes[5], "grass and snow share a flag");
    passes
}

/// A non-negative amount from the data as a whole number: the class constructor converts
/// gather rates and resource amounts with `_ftol` (`EEUnitClass::EEUnitClass`, 0061c579 to
/// 0061c618), which truncates, and `as` truncates a stored float the same way in this range.
/// `None` if negative, not finite, or huge.
#[allow(clippy::cast_possible_truncation, reason = "checked to lie in 0..2^24")]
fn whole(value: f32) -> Option<u32> {
    if !(0.0..16_777_216.0).contains(&value) {
        return None;
    }
    let truncated = value as u32;
    assert!(truncated as f32 <= value && value - (truncated as f32) < 1.0, "truncated");
    assert!(truncated < 16_777_216, "within the checked range");
    Some(truncated)
}

/// A reload time in seconds as whole milliseconds: `fld` the seconds, `fmul` 1000.0f
/// (`DAT_008265c4`) and `_ftol` of the unrounded product (0061c623 to 0061c62f), so a time a
/// hair under a whole millisecond is truncated below it. `None` outside
/// `0..=RELOAD_SECONDS_MAX`.
fn reload_milliseconds(seconds: f32) -> Option<u32> {
    if !(0.0..=RELOAD_SECONDS_MAX).contains(&seconds) {
        return None;
    }
    let milliseconds = (crate::scalar::X87::load(seconds) * 1000.0f32).truncate();
    let milliseconds = u32::try_from(milliseconds).expect("not negative");
    assert!(milliseconds <= 3_600_000);
    assert!(seconds >= 0.001 || milliseconds == 0, "under a millisecond, none");
    Some(milliseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reload times are truncated milliseconds: 0.051 s is 0.050999999 as a float, so 50 ms
    /// (the half-up rounding made 51); 1.5 s is 1500 ms; none is 0, and a negative or unknown
    /// time is refused.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the old rule")]
    fn reload_times_truncate_to_milliseconds() {
        assert_eq!(reload_milliseconds(0.0), Some(0));
        assert_eq!(reload_milliseconds(1.5), Some(1500));
        assert_eq!(reload_milliseconds(0.051), Some(50), "truncated as _ftol does");
        assert_eq!((0.051f32 * 1000.0 + 0.5) as u32, 51, "rounded half up before");
        assert_eq!(reload_milliseconds(-1.0), None);
        assert_eq!(reload_milliseconds(f32::NAN), None);
    }

    /// Gather rates and resource amounts truncate: 2.7 is 2 (it was 3), 500 is 500.
    #[test]
    fn amounts_truncate() {
        assert_eq!(whole(2.7), Some(2));
        assert_eq!(whole(500.0), Some(500));
        assert_eq!(whole(-1.0), None);
    }

    /// The constructor cuts a line of sight beyond 32 (`DAT_00832074`) to 32 and keeps any
    /// other, 32 itself included.
    #[test]
    fn a_line_of_sight_is_cut_at_thirty_two() {
        assert_eq!(sight_clamped(40.0), LINE_OF_SIGHT_MAX);
        assert_eq!(sight_clamped(32.0), 32.0);
        assert_eq!(sight_clamped(7.5), 7.5);
    }
}
