//! Units in the world: spawning, orders, movement along tile paths, attacks and death
//! (`notes/units.md`, `notes/movement.md`, `notes/combat.md`).
//!
//! A unit's id is its owner in the top byte and a per-player serial below, never reused, as in
//! the original (`RTSPlayer::virtual_10`). Units update back to front, the order the original
//! walks its active units. A moving unit steps toward the center of its next path tile at its
//! class's top speed each tick (the original accelerates and turns; that refinement waits for
//! the movement milestone), and its owner's sight moves when it enters a new tile, centered on
//! the tile as in the original. An attacking unit closes to range, then hits every reload.
//!
//! Range is measured center to center, allowing both units' outer collision radii; the
//! original measures to the target's aim point and allows half a building's inner radius, so
//! this is an approximation until those are read.

use crate::classes::{Class, GATHER_SLOTS};
use crate::map::SIGHT_RADIUS_MAX;
use crate::scalar::{X87, sqrt};
use crate::world::{CAPITOL_TECH, CITIZEN_TECH, PLAYER_COUNT_MAX, SETTLEMENT_TECH, World};

/// The population limit of a world nobody gave one **[port]**: no game of the original's.
pub(crate) const NO_LIMIT: u32 = u32::MAX;

/// The most units one game makes, its trees and buildings among them, for a slot is never used
/// again: past them the game stops. The largest campaign starts with about 12,500 and a Huge
/// random map with 13,000, and ten computer players at a late epoch make some 16,500 an hour, so
/// this is about twenty hours of eight such players. Each slot is 2.9 KB, so a game starts with
/// [`UNITS_AT_FIRST`] and takes the rest only when it gets there; but the tables by slot, some
/// 210 bytes of one, every game has whole (`notes/port_bounds.md` 3).
pub const UNIT_COUNT_MAX: u32 = 1 << 18;
/// The unit slots a world starts with, 190 MB of them: past them it takes its larger table
/// ([`MoreUnits`]), and without one the game stops.
pub const UNITS_AT_FIRST: u32 = 1 << 16;

const _: () = assert!(UNITS_AT_FIRST < UNIT_COUNT_MAX, "a larger table to take");

/// The larger unit table that whoever lends a world its storage keeps back: made only when a
/// game has used every slot of its first one, so that no other game pays for it, in memory or in
/// the time its start takes.
pub trait MoreUnits: core::fmt::Debug + Send {
    /// [`UNIT_COUNT_MAX`] slots, the first of them holding `units`, the others default.
    fn more(&mut self, units: &[Unit]) -> &mut [Unit];
}
/// Path tiles a unit keeps; a longer path is followed this far, then planned again.
pub const WAYPOINTS_MAX: usize = 16;
/// The order code (`+0x330`) of a path whose next waypoint was given up to a blocker standing
/// on it (`ResolveStaticCollision` 0054e275, 00550300).
pub(crate) const ORDER_GIVEN_UP: u8 = 2;
/// The order code of a unit stopped on its last waypoint by a neighbour there (`virtual_15`
/// 00549179), which its arrival test takes as arrived (`virtual_34` 006213d8).
pub(crate) const ORDER_STOPPED: u8 = 8;
/// The numbers triggers keep on a unit (attributes 17 to 19).
pub const MARKS: usize = 3;
pub use crate::queues::QUEUE_MAX;
/// How long a building waits to try again when there is no room to place what it made.
const PLACE_RETRY_MILLISECONDS: i32 = 5000;
/// The wait before a finished airplane asks again for air traffic room (006251eb).
const AIR_RETRY_MILLISECONDS: i32 = 1000;
/// The airplanes' unit class (`class+0x4b4`).
const AIRPLANE: i32 = 3;
/// Seconds of game time per tick at the standard step (50 ms); the world's own step is
/// `World::time_step`.
pub const TICK_SECONDS: f32 = 0.05;
pub(crate) const SERIAL_MAX: u32 = (1 << 24) - 1;
/// How often an idle armed unit looks for enemies (`notes/combat.md` 3).
const SCAN_MILLISECONDS: i32 = 350;
/// The countdown hit-point regeneration restarts at after each share (`u+0x290`,
/// `RegenerateHitPoints_00625b47`): once a second.
pub(crate) const REGENERATION_MILLISECONDS: i32 = 1000;

const _: () = assert!(crate::time::TICK_MILLISECONDS == 50);

/// What a building's queue holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Item {
    #[default]
    Empty,
    /// Train a unit of this class.
    Unit(u16),
    /// Research the tech at this position of the rules' techs.
    Research(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Idle,
    /// Walk to a tile.
    Move { goal: (u16, u16) },
    /// Close on a unit, by id, and attack it until it dies.
    Attack { target: u32 },
    /// Close to weapon range of a tile and bombard it until another order.
    AttackGround { point: (u16, u16) },
}

/// The Farm (`dbobjects` 42): the one building paid for on its first builder's first action
/// rather than at placement (`EEUGBuildRepair::virtual_29`, `notes/economy.md` 2.5, 3.2).
pub const FARM: u16 = 42;
/// The Citizen and the Female Citizen (`dbobjects` 32, 480): a citizen in production becomes a
/// female citizen half the time (`notes/economy.md` 4.2).
pub const CITIZEN: u16 = 32;
pub const FEMALE_CITIZEN: u16 = 480;
/// Both, whose techs a queue's cancel takes as one (`EEIsSameResearch` 0062c665).
const CITIZENS: [u16; 2] = [CITIZEN, FEMALE_CITIZEN];
/// The Granary and the Improved Granary (`dbobjects` 52, 698): deleted unfinished, they give
/// nothing back (`FUN_004b7e84`).
pub const GRANARIES: [u16; 2] = [52, 698];
/// The `unit_class` values whose classes are buildings (class slot 21 answers yes: the factory
/// builds `EEUCBuilding` for 2 and 19, and classes on its vtable for 24, the gate 25 and the
/// fortress 29; the naval building, 21, answers no).
const BUILDING_CLASSES: [i32; 5] = [2, 19, 24, 25, 29];
/// Buildings that never flatten the ground (`FlattenGroundUnderBuilding_0061d80b`): the Farm,
/// the Volcano (366), and the granaries, which only take the mean height for themselves.
const UNFLATTENED: [u16; 4] = [FARM, 366, GRANARIES[0], GRANARIES[1]];
/// How far above the ground it levelled a building stands (`DAT_00832078`, 0.01 tiles):
/// `FlattenGroundUnderBuilding_0061d80b` returns the level plus this as the building's height,
/// and the granaries' mean height plus it. It keeps the models' ground plates, flat at the
/// model's foot, off the terrain they would otherwise share a plane with (`notes/rendering.md`
/// 10.4).
pub const BUILDING_LIFT: f32 = 0.01;
const _: () = assert!(BUILDING_LIFT > 0.0 && BUILDING_LIFT < 0.1, "a lift, not a step");
/// How far above its place's height a building is made (`DAT_00831668`, 0.001 tiles), which only
/// the Farm and the Volcano keep: every other's height is set as its ground is levelled.
pub(crate) const PLACED_LIFT: f32 = 0.001;
const _: () = assert!(PLACED_LIFT > 0.0 && PLACED_LIFT < BUILDING_LIFT, "less than the other");
/// The scenario editor's camera object, a building class that stands where it is put.
const CAMERA: u16 = 359;

/// Whether a building of `class` (its `unit_class` and footprint `tile_size`) levels the ground
/// under it as it is placed (`FlattenGroundUnderBuilding_0061d80b`, `notes/world.md` 5.1): a
/// building at least two tiles wide, and not the farm, the volcano or the granaries.
pub fn levels_ground(class: u16, unit_class: i32, tile_size: u32) -> bool {
    let levels = BUILDING_CLASSES.contains(&unit_class)
        && tile_size.clamp(1, 16) >= 2
        && !UNFLATTENED.contains(&class);
    assert!(!levels || unit_class > 0, "only buildings level");
    assert!(!levels || class != FARM, "a farm never levels");
    levels
}

/// Whether a building of `class` one tile wide takes the height of its tile's low vertex as it
/// is placed (`FlattenGroundUnderBuilding_0061d80b`): every one but the camera object, the Farm,
/// the Volcano and the granaries.
pub fn lone_building(class: u16, unit_class: i32, tile_size: u32) -> bool {
    let lone = BUILDING_CLASSES.contains(&unit_class)
        && tile_size == 1
        && class != CAMERA
        && !UNFLATTENED.contains(&class);
    assert!(!lone || !levels_ground(class, unit_class, tile_size), "its ground is unchanged");
    assert!(!lone || unit_class > 0, "only buildings");
    lone
}

/// How far above the ground under its centre a unit of `class` stands, as
/// `FlattenGroundUnderBuilding_0061d80b` sets its height: [`BUILDING_LIFT`] for a building
/// that levels the ground and for the granaries, which take the ground's mean height plus it;
/// 0 for everything else (a one-tile building takes its corner vertex's height).
pub fn ground_lift(class: u16, unit_class: i32, tile_size: u32) -> f32 {
    let lifted = GRANARIES.contains(&class) || levels_ground(class, unit_class, tile_size);
    let lift = if lifted { BUILDING_LIFT } else { 0.0 };
    assert!(lift == 0.0 || lift == BUILDING_LIFT, "one lift");
    assert!(lifted == (lift > 0.0), "lifted exactly when the original adds it");
    lift
}
/// A fishing boat's unit class (`dbobjects` `unit_class` 22, `EEUCBasicCitizen` like a
/// citizen's), and the buildings it delivers to: the Dock and object 65 (`FUN_005ff597`).
pub const FISHING_BOAT_CLASS: i32 = 22;
/// The land citizens' unit class (`class+0x4b4`), which update as `EEUCLandCitizen`.
pub const CITIZEN_CLASS: i32 = 6;
const _: () = assert!(CITIZEN_CLASS != FISHING_BOAT_CLASS, "two kinds of citizen");
pub const BOAT_DROP_SITES: [u16; 2] = [36, 65];
/// The unit class of the resources a fishing boat gathers (fish, `notes/citizens.md` 6.1).
pub const BOAT_RESOURCE_CLASS: i32 = 4;
/// The carriers' unit class (`EEUCNavalBuilding`: the Enterprise and the Nexus Carrier), a
/// building to its script and production that moves and sinks as a ship does.
pub const NAVAL_BUILDING_CLASS: i32 = 21;
/// The share of an unfinished building's price that deleting it gives back (`dbworld` row 45,
/// 0.85 in the user's install; `EEMKillUnit::Execute` 004b7ed0).
pub const DELETE_REFUND: f32 = 0.85;
/// The unit class (`dbobjects` 0x120, class `+0x4b4`) of a fortress, the holder whose
/// occupants the population leaves out (005554fb) and that `fits_fortress` passengers enter.
pub const FORTRESS_UNIT_CLASS: i32 = 29;
/// The unit kind (`dbobjects` 0x224, class `+0x4cc`) of limited units, the heroes, of which a
/// player may have `LIMITED_UNITS_MAX` alive and in production together (`FUN_005e8908`).
pub const LIMITED_UNIT_KIND: i32 = 27;
/// A player's limit on limited units (`EEPlayer+0xae8`, set to 1 by
/// `EEPlayer::InitializeState_00557182` and written nowhere else that was found).
pub const LIMITED_UNITS_MAX: u32 = 1;
const _: () = assert!(BUILDING_CLASSES[4] == FORTRESS_UNIT_CLASS, "a fortress is a building");
const _: () = assert!(DELETE_REFUND < 1.0, "deleting never gives back more than was paid");

/// A unit's time to make, its tech's `milliseconds` shortened by a civilization's time cut
/// (slot 15): the original stores the product with the multiplier `stats+0x94` as a float
/// and rounds that with `fistp`, ties to even (`FUN_005ef9ff`, 005efc1f to 005efc2b).
fn build_milliseconds(milliseconds: u32, time_cut: f32) -> u32 {
    assert!((0.0..=1.0).contains(&time_cut), "a share of the time");
    let made = (X87::load_double(f64::from(milliseconds)) * (1.0 - time_cut)).store();
    let rounded = crate::scalar::round_ties_even(made);
    assert!(rounded >= 0, "a time cut never makes time negative");
    u32::try_from(rounded).expect("not negative")
}

/// An epoch's time to research for its player (`EETechTreeEpoch::GetBuildTime` 005bd685,
/// disassembled): the record's milliseconds whole for a human player, and for anyone else (a
/// computer player, the world's slot 0) halved by `cdq; sub; sar`, a signed division by two that
/// truncates. `StartNextProduction` (005ef9ff) then multiplies it by 1.0, as for every tech
/// that makes nothing, so the timer is exactly this.
fn epoch_milliseconds(milliseconds: u32, human: bool) -> u32 {
    let time = if human { milliseconds } else { milliseconds / 2 };
    assert!(time <= milliseconds, "never longer than the record's");
    assert!(human || time * 2 + 1 >= milliseconds, "half, rounded down");
    time
}

/// What deleting gives back of one resource's `price` (`EEPlayer::RefundCost` 005546f5, from
/// 0055471e): `fild` the price, `fmul` the share, `_ftol` of the unrounded product, with no
/// nudge.
fn delete_refund(price: i32) -> i32 {
    let back = (X87::load_double(f64::from(price)) * DELETE_REFUND).truncate();
    assert!(price < 0 || (0..=price).contains(&back), "a share of the price");
    assert!(price > 0 || back <= 0, "nothing back from nothing");
    back
}

pub use crate::rally::{RALLIES_MAX, Rallies};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Unit {
    pub id: u32,
    pub class: u16,
    pub owner: u8,
    pub alive: bool,
    /// Position in tile units.
    pub x: f32,
    pub y: f32,
    pub hit_points: u32,
    pub order: Order,
    /// The attack timer (`u+0x2a0`): milliseconds until the unit can attack again, set from its
    /// stats' reload as it fires and counted down by the step's milliseconds
    /// (`crate::shots`). Signed as the original keeps it: a file may hold a negative timer,
    /// which never counts down.
    pub reload_milliseconds: i32,
    /// What a gatherer carries, and its resource type.
    pub load: u32,
    pub load_type: u8,
    /// What a resource has left.
    pub amount: u32,
    /// Game milliseconds until the next gather action; may run negative by a tick's overshoot.
    pub timer_milliseconds: i32,
    /// Whether the port's old unscripted gatherer was on its way to drop off: never set since
    /// every gatherer runs its script, and kept as a byte of the unit's checksum and save so
    /// that both stay as they were.
    pub returning: bool,
    /// Game milliseconds until an idle armed unit next looks for an enemy.
    pub scan_milliseconds: i32,
    /// A building still being built: it does nothing until its hit points reach its class's.
    pub foundation: bool,
    /// A building site not yet paid for: the paid byte `+0x338` clear. `EEComplexUnit::Reset`
    /// (005ecd26) clears it for a building and sets it for anything else; a site laid in play
    /// is paid at once (`CreateBuildingFoundation_0062ef8a`, a wall line, a computer's shore
    /// building) but a Farm, which its first builder's first action pays (`virtual_29`
    /// 0060d7a5); a file's site keeps the file's byte (step 7); and finishing sets it
    /// (`SetConstructionFinished_005eff65`). Only a foundation's is read.
    pub unpaid: bool,
    /// A foundation whose construction has begun (unit slot 22 false, `+0x345` cleared when a
    /// build step first takes it to 2 hit points; `crate::sight`). It stays set once begun.
    pub begun: bool,
    /// A building's production queue: how many items it holds (`World::queue` reads them,
    /// front first), where they start in the world's arena (`crate::queues`; 0 for none, never
    /// saved, hashed or compared), and the milliseconds left on the front item (0 until it
    /// starts).
    pub queue_length: u16,
    pub queue_at: u16,
    pub production_milliseconds: i32,
    /// Held by a scenario (`FUN_005f01cf`, the flag at +0x33b): a frozen unit does nothing
    /// and is not a target. Its player may order it, a computer player's groups may not
    /// ([`World::owned_unfrozen`]).
    pub frozen: bool,
    /// Its player may not delete it now (the byte `+0x334` at 0, `crate::deletion`): its
    /// class's own, or a fire, a plague, a hurricane or a trigger's freezing holds it.
    pub undeletable: bool,
    /// The contagions' marks on it (the body's `+0x250`): see [`World::afflictions`].
    pub afflictions: u8,
    /// Off the map (the original's position -10000): garrisoned, carried, or parked in an
    /// airport. A held unit stands nowhere: it does nothing, sees nothing, takes no orders, is
    /// no target and lies in no area, but it is the player's and scenario queries count it.
    pub held: bool,
    /// The scripted behavior's current action (`u+0x1e8`, a `tai` action id); 0 for a unit no
    /// script drives, which follows `order` instead (`crate::behavior`).
    pub action: u16,
    /// Goal queue 0 (`u+0x94`): the current goal, its head (`u+0x1f0`), and the goals waiting
    /// behind it, nearest first, which lie in the world's arena (`crate::goal_queues`;
    /// `World::goals_queued` reads them): interrupted goals pushed back
    /// (`PushUnitGoal_005f05bd` with keep) and shift-queued orders (`AppendGoal_004412d4`).
    pub goal: crate::behavior::Goal,
    pub queued: crate::goal_queues::Queued,
    /// The game time (`EEPhysics+0xd0`) the unit last entered an action under its head goal:
    /// the head's `+0x0c`, which `EnterAction` (0061ad41) writes through goal slot 24 and the
    /// elapsed conditions read through slot 13; 0 for a goal never entered under
    /// (`crate::behavior::stamps`).
    pub goal_stamp: u32,
    /// The initial contact location (`u+0x118`), where a fight or a move began.
    pub contact: Option<(f32, f32)>,
    /// The point of the last contact recorded (`u+0x118`), which ending the contact leaves as it
    /// was: only `u+0x214` marks one ended. The saved game writes it whatever
    /// [`Unit::contact`] holds (`EEComplexUnit::Save` 005e6c29, step 12).
    pub contact_point: (f32, f32),
    /// The yaw the unit held as the contact was recorded (`u+0x214`, whose −10000 marks no
    /// contact), which ReturnToInitialContactLocation's goal turns it back to; read only while
    /// [`Unit::contact`] holds one.
    pub contact_yaw: f32,
    /// The height recorded with the contact (`u+0x120`): an airplane's own (005fc3ef,
    /// 005fc4c6), which its way back is laid to; 0 for every other unit (`(x, y, 0)`).
    pub contact_height: f32,
    /// Who last hit it and may still be attacking (`u+0x1dc`).
    pub attacker: Option<u32>,
    /// Reached the waypoint it walks to (`u+0x33f`).
    pub arrived: bool,
    /// Facing (radians, 0 toward +y), speed (tiles per second) and turning rate (radians per
    /// second) of a scripted unit (`crate::motion`).
    pub yaw: f32,
    pub speed: f32,
    pub yaw_rate: f32,
    /// The height of its body (`+0x15c`): the ground's under it when it was placed or last
    /// moved itself (`GetMeshZ`); a push leaves it as it was (`MoveToPoint_005f0252` keeps z).
    /// The elevation factor reads it (`EEUnitClass::ElevationFactor_0061e500`).
    pub z: f32,
    /// The animation playing (`+0x260`, a place in `crate::animation`), its frame (`+0x178`),
    /// the milliseconds carried toward the next frame (`+0x2fc`; while held, the milliseconds
    /// of the loop delay waited), and the hold flag (`+0x337`): a loop waiting out its delay
    /// on its first frame, or an animation that does not loop stopped on its last.
    pub animation: u8,
    pub frame: u16,
    pub frame_milliseconds: u32,
    pub animation_held: bool,
    /// A dead unit's body: [`crate::death::BODY`] while it remains on its tile, in the death
    /// actions (`crate::death`), [`crate::death::LAST_TICK`] when a load queued it for delete; 0
    /// once Dead did, or for the living.
    pub corpse: u32,
    /// The rot timer (`u+0x2a8`): a rotting resource's milliseconds toward its next loss
    /// (ResourcesRotting), then the body's milliseconds left (UnitRotting); 0 for the living.
    pub rot: i32,
    /// The body's own scale (`u+0x174`, the physical model's): its class's model scale for a
    /// unit made in play (`class+0x42c`, which `EEComplexUnit::Initialize_005ed24b` stores
    /// after `Reset` 005ecd26 has stored 1.0), a scenario unit's stored value, or its class's
    /// model scale when that is 0 (`EEComplexUnit::Restore`). Trigger unit attribute 13 reads
    /// and writes it; a carrier airplane's flight sets it from its height (`crate::airplane::
    /// low_scale`). The aim point and the physical model's hit test read it.
    pub scale: f32,
    /// Where it stood as a trigger took it off the map (`+0xdc`, `+0xe0`; `crate::stood`).
    pub stood: crate::stood::Stood,
    /// Its collision radius (`+0x244`): its class's inner collision sphere (`class+0x474`, from
    /// `EEComplexUnit::Initialize_005ed24b`), a calf's scaled by its size factor
    /// (`SetSizeFactor` 005f0133, `World::set_size_factor`). The collisions, the head-on
    /// resolution, the push's rate reset and the lobbed weapons' reach read it.
    pub collision_radius: f32,
    /// A priest's mana (`u+0x2d0`), and the game clock (milliseconds) as its conversion attempts on
    /// the current target began (`u+0x300`; 0 for none; one step's worth before any tick ran).
    pub mana: u32,
    pub conversion_start: u32,
    /// The kill counter (`u+0x332`, 16 bits): one for each of its direct hits, main or splash,
    /// that leaves its victim below one hit point (`UnitApplyHitAndSplash` 0061de61,
    /// `ApplySplashDamage` 0061dae6). A projectile's hits count on the projectile, so not here.
    pub kills: u16,
    /// The crowding count (`u+0x318`): computer attack goals made on it and not yet destroyed,
    /// as the goals' constructor and destructor keep it (`crate::crowding`).
    pub crowding: u32,
    /// The strongest morale an area effect gave it at the last pass (0 to 10): damage it takes
    /// is cut by a tenth per point (`notes/combat.md` 4.5).
    pub morale: u8,
    /// The hero whose morale it is, whose stats and hit points each blow reads anew, or 0 for a
    /// morale of another kind or none (`World::morale_received`). Saved (version 272).
    pub morale_from: u32,
    /// Immunities an area effect gave it at the last pass: bit 0 calamities (kind 3), bit 1
    /// conversion (kind 4); bit 2 marks a cloaking effect (kind 8) received, which the next
    /// pass takes back (`crate::cloak`).
    pub shielded: u8,
    /// Cloaked (`u+0x339`) and, while cloaked, hidden from enemies (`u+0x33a`), and the reveal
    /// range of the cloaking effect it received at the last pass (template `+0x3c`), 0 with
    /// none (`crate::cloak`).
    pub cloaked: bool,
    pub hidden: bool,
    pub cloak_range: u8,
    /// The rate of the strongest healing effect offered to it in this beat's second pass,
    /// which its sixth applies (`KeepStrongest` 00664edb keeps one per kind, by slot 6, the
    /// template's `+0x40`); `None` outside the beat (`crate::areas`).
    pub healing: Option<i32>,
    /// Each of its morale-from-buildings effects' kept count (`EEAEMoraleFromBuildings+0x24`),
    /// by its class's effect slot, already held to the template's most: counted in the beat's
    /// fourth pass and offered in the next beat's second (`crate::building_morale`). Saved
    /// (version 179).
    pub houses: [u8; 4],
    /// Whether those effects have been moved to it, as each beat does (`MoveAndUpdate` 00664f3d):
    /// they are made at (0, 0), and a count asked before their first beat is of the Houses
    /// there ([`World::ask_houses`]). Saved in the counts' bytes (version 298).
    pub houses_placed: bool,
    /// The effects (a bit a slot) that keep such a count, no longer marked for another: they
    /// count again once the owner gains or loses a House. Saved with [`Unit::houses_placed`].
    pub houses_held: u8,
    /// Where its area effects stood at the last 2000 ms beat, when they were listed
    /// (`RebuildAreaEffectRegionList_00663cff`, `World::region_covers`); `None` before the first
    /// beat, unfinished, or without one. Saved (version 239).
    pub area_point: Option<(f32, f32)>,
    /// Whose effects were listed there and which ([`crate::areas::Source`]). Saved (version 272).
    pub area_source: crate::areas::Source,
    /// A cloaked unit's opacity (`u+0x218`), fading toward 1 or, hidden, 0.6 each update
    /// (`crate::cloak`); presentation only, read by the draw. 0 from `EEComplexUnit::Reset`.
    pub opacity: f32,
    /// Morale calamities holding it (`notes/calamities.md` 4.8): how many raise its morale
    /// (`body+0x2c4`, the Shield Battery: damage it takes loses 80%) and how many lower it
    /// (`body+0x2c8`, battle cries and the Ion Pulse Cannon: damage grows by 60%).
    pub heartened: u8,
    pub shaken: u8,
    /// The game clock (milliseconds) as it first stood a finished wonder (`+0x31c`,
    /// `FUN_0055542d`); 0 for a unit that is not one, and for a campaign's wonders, which the
    /// file lists with the stamp 0 and the original counts from 0.
    pub wonder_since: u32,
    /// Whether its owner's wonder list (`player+0x8fc`) holds it: registered as it first stood
    /// finished (`RegisterGainedUnit_0055542d`) or listed by the file (step 26), until it is
    /// lost (`UnregisterLostUnit_00559fb9`). The stamp alone cannot say so, since a listed
    /// wonder may carry 0.
    pub wonder_listed: bool,
    /// The most it moves, in hundredths of a tile a second: its group's shared speed from its
    /// last order (`Action::MoveAt`); 0 for its own.
    pub pace: u16,
    /// Its lane in its last group move (`u+0x2dc`): `_ftol(i / n · 4)` for the member in slot
    /// `i` of `n` (`EEActiveGroup::IssueMoveGoals_005db641`), 0 until then
    /// (`EEComplexUnit::Reset` 005ecd26). The path costs read it as a footprint radius
    /// (`crate::move_costs`).
    pub(crate) lane: u8,
    /// Its group (`u+0x1c8`): a slot of [`crate::active_groups::Groups`] plus one, or
    /// [`crate::active_groups::NO_GROUP`].
    pub(crate) group: u16,
    /// Its place among its group's members (`EEGroup+0x24`): the order they joined in.
    pub(crate) group_rank: u16,
    /// The point it claims in its group (the group's map by unit id, `ClaimPoint_005df33d`):
    /// the last its gather or build goal's destination found while in the group; dropped
    /// when it leaves (`crate::group_claims`).
    pub(crate) claim: Option<(f32, f32, f32)>,
    /// Its slot in its last group move's formation (`u+0x298`, `IssueMoveGoals_005db641`);
    /// none for the 1 `EEComplexUnit::Reset` (005ecd26) leaves. Only the move's markers read it
    /// (`FUN_004b12a2`: slots below 15 or 20 by formation).
    pub(crate) formation_slot: Option<u16>,
    /// The exact point (its three words) of the group move's location goal whose path mode
    /// (`goal+0x34`) is still 1 (`IssueMoveGoals_005db641` makes it with 1); none otherwise.
    /// PrepareToMove (006222a8) consumes it on the goal's first path request, which then caps
    /// the full search at [`crate::paths::GROUP_FIRST_CAP`] expansions.
    pub(crate) capped: Option<(u32, u32, u32)>,
    /// Its stance, a `dbunitbehavior` position, as Set Unit Behavior chose it (`u+0x208`,
    /// `EEMSetUnitBehavior`); `None` for its class's own.
    pub stance: Option<u8>,
    /// A building's rally goals: what the units it trains do first (`EEMSetRallyGoal`, its
    /// goal queue 1; `crate::rally`). Clicks with the append byte (`+0x20`, Shift) add one
    /// each behind the first, where a plain click replaces them all.
    pub rally: Rallies,
    /// An airplane's goal queue 1 as a move or a scramble fills it while the airplane is held
    /// (`crate::queue_one`): one location goal, none when empty.
    pub(crate) queue_one: crate::behavior::Goal,
    /// Queue 1's timer while it runs (`+0x24`): its start (`+0x1c`) and duration (`+0x20`),
    /// in game milliseconds (`StartOrExtendTimer_005f5b43`).
    pub(crate) queue_one_timer: Option<(u32, u32)>,
    /// Three numbers triggers set and test on a unit (attributes 17 to 19: the slots of the
    /// array at its body's `+0xd0`; `notes/trigger_object_effects.md` 1). Nothing else is known
    /// to read them.
    pub marks: [u32; MARKS],
    /// A bit per player whose selection holds the unit: in its selected group
    /// (`EEPlayer+0x9bc`) or as its one selected unit of another player (`+0x9d8`). The
    /// original's selection is lockstep state, changed by selection messages; trigger objects
    /// test it (`notes/triggers.md` 5).
    pub selected: u32,
    /// Queued for delete and deleted (`+0x28`, `RTSPlayer::QueueUnitForDelete` 0055fd76): its
    /// body gone, it left its player's list at the end of that tick
    /// (`EEPlayer::DeleteQueuedUnits` 0055f947), so no lookup by id finds it any more and
    /// the player's unit count (`+0x460`) no longer holds it. The slot is never reused.
    pub deleted: bool,
    pub(crate) waypoints: [(u16, u16); WAYPOINTS_MAX],
    pub(crate) waypoint_count: u8,
    pub(crate) waypoint_next: u8,
    /// Each waypoint's cumulative length (`+0xc` of its deque entry, `FUN_005e8bac`): the
    /// path's length from where the unit stood to it, which
    /// `GetRemainingPathLength_005ec655` reads for the back: set when the path is laid
    /// (`crate::motion::path_lengths`).
    pub(crate) waypoint_lengths: [f32; WAYPOINTS_MAX],
    /// The `+0x10` of the entry at index 0: the length before it (each later entry's is the
    /// one before's `+0xc`). 0 for a path the port lays, which starts at the unit; a saved
    /// game's path keeps the file's (`EEComplexUnit::Save` 005e6c29 writes it after `+0xc`).
    pub(crate) waypoint_base: f32,
    /// An airplane's waypoints' heights (the `z` of each stack entry, as
    /// `AddFlightWaypoint_0061d72c` stores it: the ground's lowest corner under the point plus
    /// the height asked for, or that height over water; `crate::airplane`). Only airplanes'
    /// flight plans set them; every other unit's stay 0.
    pub(crate) waypoint_heights: [f32; WAYPOINTS_MAX],
    /// The path's waypoints past the unit's own, their place in the world's table and the
    /// last one's cumulative length (`crate::unit_paths`); counted only while the unit has one
    /// of its own ahead ([`Unit::beyond`]).
    pub(crate) waypoints_beyond: u16,
    pub(crate) beyond_place: u16,
    pub(crate) length_beyond: f32,
    /// The path was cut short, as saves before version 267 have them: at its end the unit plans
    /// again **[port]**.
    pub(crate) path_cut: bool,
    /// The waypoint `SnapLastWaypoint` (005ee3d2) moved from its tile's centre to its goal's
    /// exact point, and that point: `(index, x, y)`; `None` when every waypoint is a tile's
    /// centre ([`Unit::waypoint_point`]).
    pub(crate) snapped: Option<(u8, f32, f32)>,
    /// A second exact waypoint, as [`Unit::snapped`]: the near point of a hand-to-hand sidestep
    /// (`crate::behavior::repath`), pushed before the far one, which takes `snapped`. Cleared
    /// with it whenever the waypoints are replaced.
    pub(crate) snapped_near: Option<(u8, f32, f32)>,
    /// A flier's waypoints are points, not tiles (`crate::flight_path`): with `exact` raised
    /// each lies at `waypoint_points`, and `waypoints` holds the tile under it, or the map's
    /// nearest. Every other path's `exact` is down and its points are unread.
    pub(crate) exact: bool,
    pub(crate) waypoint_points: [(f32, f32); WAYPOINTS_MAX],
    /// The auto waypoints a sub-sector route put in front of the goal, and the goal routed
    /// (`crate::routes`).
    pub(crate) chain: crate::routes::Chain,
    /// The path's order code (`+0x330`): 2 once a waypoint was given up to a blocker on its tile
    /// (the static collision, `EEPMLand::ResolveStaticCollision` 0054e275 and the naval one),
    /// cleared when the waypoint conditions see it arrive or run out (9004, 9006) and by the
    /// head-on rule; 0 otherwise. The head-on rule reads it (`crate::head_on`).
    pub(crate) order_code: u8,
    /// The object that made it give its next waypoint up (`+0x20c`, a counted reference set by
    /// `SetWaypointBlocker` 005eff37), by id: ObstacleDetected holds while it is set, and
    /// RepathAroundObstacle steers round it (`crate::behavior::repath`). Saved, though the
    /// original's is not **[port]**.
    pub(crate) blocker: Option<u32>,
    /// The tile (`+0x1c`, `+0x20`) of a projectile that is the blocker, once it is deleted, or of
    /// a unit that is, once another replaced it: the reference keeps the object, and the repath
    /// avoids that tile ([`World::projectiles_leave_tiles`], [`World::replaced_blockers_stay`]). Saved, though the original's is not **[port]**.
    pub(crate) blocker_tile: Option<(u16, u16)>,
    /// The tiles its path searches treat as blocked (`+0x194`), which RepathAroundObstacle
    /// lists (`crate::behavior::repath`). Saved, though the original's is not **[port]**.
    pub(crate) avoid: crate::behavior::repath::Avoid,
    /// The attack order's sidesteps round its target (`EEUGAttackUnit+0x3c`), with the target's
    /// id they count for (`crate::behavior::repath`). Saved.
    pub(crate) sidesteps: (u32, u8),
    /// A ship's wait after meeting another head-on with both standing (`+0x320`, the game
    /// clock in milliseconds it lasts to; `crate::head_on`): until then other ships give way to it.
    pub(crate) head_on_until: u32,
    /// A ship's water mode (`+0x2e0`, `crate::water`): 0 anywhere, 2 off shore tiles, 3 off
    /// shore tiles and those beside them; 0 for every unit of a class not on water.
    pub(crate) water_mode: u8,
    /// Milliseconds spent sliding against obstacles since the last waypoint or the last tile
    /// a move took it to (`+0x248`, "Coll Resolut Cnt"; `notes/movement.md` 3.1).
    /// An `f32`, as every static collision, push and head-on meeting adds the step's `f32`
    /// milliseconds to it (`EEPhysics+0x98`, [`Unit::add_blocked`]).
    pub(crate) blocked_ms: f32,
    /// The blocked time it had when a move last took it to another tile (`+0x24c`,
    /// `EEUnit::SetTile` 00616f9d), which a push seeds the blocked time from
    /// (`World::apply_push`).
    pub(crate) blocked_before_ms: f32,
    /// The physics action it runs each tick (`+0x264`, `crate::behavior::physics`): set by
    /// the entries of the actions that set one, kept through those that set none.
    pub(crate) physics: crate::behavior::Physics,
    /// The gather goal's resource and storage ids (`u32::MAX` for none) when its last path
    /// ended short of its target (`EEUGGather+0x04` cleared by `CheckPathReachesTarget_00611065`;
    /// `crate::behavior::reach`); `None` when it reached. It stays while the
    /// goal waits behind another, and goes when the goal does.
    pub(crate) short_path: Option<(u32, u32)>,
    /// The standing point its gather or build goal last led it to (`EEUGGather+0x2c/+0x30`,
    /// `crate::behavior::approach`); `None` when the goal led to a tile.
    pub(crate) approach: Option<(f32, f32)>,
    /// The height of the point its attack goal stored (`EEUGAttackUnit::GetDestination`
    /// 0060af05, slot 10's third float), by the branch that wrote it
    /// (`World::attack_point`), or a passenger's (`EEUGLoadContainer::GetDestination` 006132b4,
    /// `+0x4c`); `None` for the other goals, or before any was stored, when
    /// the point is the one the goal was made with, at height 0 (0060ad45).
    pub(crate) lead_height: Option<f32>,
    /// The targets it has given up on for a while (`+0xa0`; `crate::behavior::unreachable`).
    pub(crate) unreachable: crate::behavior::unreachable::Set,
    /// The push velocity its neighbours gave it, tiles per second along x and y (`+0x230`,
    /// `+0x234`; `crate::collision`): moved by and cleared in its own collision step.
    pub(crate) push: (f32, f32),
    /// A garrison building's count, in population (`+0x284`; `notes/garrisons.md`).
    pub garrison: u32,
    /// The garrison building a citizen is walking to enter, by id.
    pub(crate) garrison_into: Option<u32>,
    /// The containers whose load goals still hold this unit in their sets after a plain push took
    /// the unit's clone of the goal away (`crate::behavior::loads`); a body's, those that count
    /// it among their dead (`Unit::awaited_dead`), for a saved game to name it.
    pub(crate) awaited_by: crate::load_sets::Awaiting,
    /// A container's dead that its load goal's set still holds, and the population they take
    /// (`World::dead_still_awaited`).
    pub(crate) awaited_dead: (u16, u16),
    /// A building's fog: who saw it at the last tick's end and who holds an image of it
    /// (`crate::fog_images`).
    pub(crate) fog: crate::fog_images::Fog,
    /// What the unit is doing with a transport (`crate::transport`): boarding one, carried in
    /// one, or, as a transport, meeting passengers or going to unload them. Once `Carried` is
    /// written, [`World::moved`] puts the unit in the set of those aboard (`crate::rosters`).
    pub ferry: crate::transport::Ferry,
    /// A passenger's place in its transport's occupant list (`+0x6c`), counted from 1 as it
    /// boards: the first occupant is the one with the least (`crate::unload_approach`).
    pub boarded: u32,
    /// How far a gate stands open (`u+0x228`, 0.0 closed to 1.0 open by 0.2 an update;
    /// `crate::behavior::gates`).
    pub gate_open: f32,
    /// The unit before it in its chain, by id, 0 for none and [`crate::chains::FIRST_UNIT`] for
    /// the unit of id 0 (`+0x1cc`; `crate::chains`): a
    /// gate's parts are chained from the middle part, which has none. Damage it takes goes to
    /// that unit (`EEUnit::TakeDamage` 006172bc).
    pub container: u32,
    /// The unit after it in its chain, written as `container` is (`+0x1d0`): the part that dies, rots
    /// and is deleted with it (`EEUnitClass::EnterAction` 0061ad41, 6001 to 6003).
    pub next: u32,
    /// A healer's countdown to its next search for someone to heal, in seconds (`u+0x22c`,
    /// `crate::behavior::healers`): its class's `heal_search_seconds` at first, down to 0.
    pub heal_search: f32,
    /// A building's angle round its footprint at which the next ship it lets out begins its
    /// search (`+0x224`, `FindExitPointAroundFootprint_0062d91e`, `crate::ship_exit`): 0 at
    /// first (`EEComplexUnit::Reset` 005ecd26).
    pub exit_angle: f32,
    /// The tile of an airplane or air animal whose position lies off the map
    /// (`crate::off_map`): `FUN_0063854f` keeps the position it flew to and sets the tile
    /// (`+0x1c`, `+0x20`) to the map's nearest (`RTSMap::TileAtPosition_005185ca`). `None` while
    /// the position's own tile is on the map. A carrier made anew has the tile it was made on
    /// here, until it steps (`World::stands_apart`).
    pub off_map: Option<(u16, u16)>,
    /// Whether a building's tile (`+0x1c`, `+0x20`) is the one its middle is on, and no longer
    /// the low corner of its place: a fortress that unloaded where it stands
    /// ([`World::tile_on_middle`]).
    pub tile_on_middle: bool,
    /// The tile its record gave it (`+0x1c`, `+0x20`, which `RTSUnit`'s load takes as they are)
    /// when its position gives another, until it moves ([`KeptTile`]).
    pub(crate) kept_tile: Option<KeptTile>,
    /// The countdown to its next second of hit-point regeneration, in game milliseconds
    /// (`u+0x290`; `World::regenerate_hit_points`): 0 at first, so a hurt unit regains
    /// its first share on its first update, then 1000 after each share. A building's counts down to
    /// its next second of healing what it holds (`World::heal_occupants`), from 1000.
    pub regeneration_milliseconds: i32,
    /// The countdown to a priest's next mana regeneration, in game milliseconds (`u+0x2cc`,
    /// `crate::conversion`): its class's regeneration at first (`EEComplexUnit::Reset`
    /// 005ecd26), so the first share comes on its first update, then 5000 after each share.
    pub mana_milliseconds: i32,
    /// The way a circling airplane turns (`u+0x268` while in Circle; `crate::behavior::aircraft`):
    /// 0 none, 1 right (the original's order 0), 2 left (order 1).
    pub bank: u8,
    /// A unit that takes no command (`+0x335` clear). An airplane (`EEUCAirplane::EnterAction`
    /// 005fbba0): from HoldingPattern until it has boarded its airport, and a bomber from its
    /// first bomb until it runs from an attacker or boards. And any unit a trigger froze
    /// ([`World::freeze`]), not one a calamity froze. The orders' filters pass it over.
    pub deaf: bool,
    /// Locked by its player (`+0x33c`; `EEMLockUnlock`): a locked gate opens only for enemy
    /// gate openers (`crate::behavior::gates`).
    pub locked: bool,
    /// An airplane's flight time left, in milliseconds (`u+0x28c`): filled from its stats at
    /// takeoff, counted down by the tick in any action but Idle (`crate::behavior::aircraft`).
    pub flight_milliseconds: u32,
    /// A bomber's rounds left (`u+0x2e4`): its class's ammunition as it is made and as it takes
    /// off, one less a shot when its class spends them (`crate::ammunition`).
    pub ammunition: u32,
    /// The airport an airplane belongs to, lands at and takes off from (`u+0x1d4`), by id.
    pub airport: Option<u32>,
    /// An airplane cleared to land or take off by an air traffic control's queue it stands in
    /// (`u+0x336`; the queues are the airports', `crate::air_queues`).
    pub cleared: bool,
    /// An airport's place in its air traffic control, 0 for one that has not joined: the
    /// stamps order each control's airports as they joined ([`crate::air_controls`]), and
    /// [`crate::air_controls::LEFT`] marks one let go for having no hit points.
    pub registered: u32,
    /// An airport's commands for the airplanes it launches, by kind: fighters, bombers, the
    /// rest (the heads of its goal queues 1 to 3, `EEMSetAirportCommand`; the goals behind
    /// them are in `crate::queue_tails`).
    pub sorties: [crate::behavior::Goal; 3],
    /// How many of the first goals of its goal queues 1 to 3 (its commands, or a building's
    /// rally) a load made, 255 for any more: an attack among them has lost its point
    /// (`crate::rally::Rally::Attack`). Emptying a queue forgets them.
    pub loaded_commands: [u8; 3],
    /// When the last goal of each of an Airport's or a carrier's goal queues 0 to 3 was made
    /// (`EEUnitGoal+0x10`, the game's milliseconds), 0 for any other unit's. Only the rings an
    /// order leaves read it (`crate::order_markers`), so no checksum holds it.
    pub goals_made: [u32; 4],
    /// The timers of those queues, start and duration (`crate::rally_timers`), none when not
    /// running.
    pub rally_timers: [Option<crate::rally_timers::Timer>; crate::rally_timers::TIMERS],
    /// The held airplane an airport's script has chosen to launch next (`u+0x294`, −1 for
    /// none), by id: set by AirplaneAvailableToLaunch, cleared by AirportOpen's entry
    /// (`crate::behavior::launches`).
    pub launch: Option<u32>,
    /// The resource on which a citizen holds a worker place (`u+0x1f8`,
    /// `crate::behavior::places`), by id; at most one.
    pub place: Option<u32>,
    /// The hit points the unit had at its last update (`u+0x29c`), which each land or naval
    /// update refreshes after the unit's actions (`EEUCLandCitizen::UpdateUnit` 006054d6,
    /// `EEUCNavalCitizen::UpdateUnit` 00606ff3), so TakingLightDamage (5000) holds for a unit
    /// hit since its last update.
    pub seen_hit_points: u32,
    /// A gather goal's waiting spot, the point a citizen waits on for a worker place and its
    /// tile's lowest corner (`EEUGGather+0x20..+0x28`, `FindWaitingSpot` 0060fe7e,
    /// `crate::behavior::places`); `None` until one is found.
    pub spot: Option<(f32, f32, f32)>,
    /// A citizen's build queue (`u+0x58..+0x6c`, a deque of buildings; `crate::behavior::builds`):
    /// the sites it builds or repairs next, by id, front first; `build_count` of them in use.
    pub builds: [u32; crate::behavior::BUILD_QUEUE_MAX],
    pub build_count: u8,
    /// The resource a gatherer last took a unit from (`u+0x1f4`,
    /// `SetLastGatheredResource_005f0224`, set by each take in `EEUGGather::GatherOnce`
    /// 00611801 and cleared by `EEComplexUnit::Kill`), by id. A delivery's garrison bonus
    /// reads it (`DeliverResources` 0062f4d3), whatever goal the gatherer has by then.
    pub last_gathered: Option<u32>,
    /// Its place on the active list (`crate::active`): the stamp of its request to join, 0 when
    /// it is on no list; and its neighbours there, toward the front and the back, by index.
    pub(crate) activation: u32,
    pub(crate) behind: u32,
    pub(crate) ahead: u32,
    /// It asked to leave the active list at the start of the next tick.
    pub(crate) leaving: bool,
    /// Startled from a forest (`EEComplexUnit+0x344`): an eagle a tree's gathering made
    /// (`SpawnAmbientObjectsNearTile_0042c935`), whose herd leaves the map once it takes it
    /// (`FUN_0049c882`, state 10; `crate::herds`).
    pub(crate) startled: bool,
    /// Made as a copy of another unit (`+0x343`): `EEComplexUnit::CopyFrom` (005e979b) sets it on
    /// the unit `ReplaceUnitForNewOwner_0062f2e5` builds, and only `EEHerd::RestoreAfterLoad`
    /// (0049e6df) reads it, but the saved game writes it (005e6c29, step 12's first byte).
    pub(crate) copied: bool,
    /// What its count of builders (`+0x274`) holds past the build goals that count themselves
    /// ([`World::builders_counted`]). `CopyFrom` (005e979b, at 005ea047) gives a rebuilt
    /// building the old one's count, and a builder that drops its goal before the tick's end
    /// repoints it lowers the old one's alone (0060bc04), so the new one counts it for good.
    /// So are the builders whose goals name another part of its chain than itself: their first
    /// action raises the head's count (0060d7a5) and their goal's end lowers the part's.
    pub(crate) builders_kept: i16,
    /// How far below 0 a standing building's hit points are (`+0x3c`, signed, while
    /// [`Unit::hit_points`] is 0): a site or a gate several citizens work on may be left at 0 or
    /// below ([`Unit::spent`]); 0 for everything else.
    pub(crate) sunk: u32,
    /// The resource type (`+0x38`) a trigger gave one that carries nothing, in place of its
    /// class's (`crate::attributes`, 005b8823); 0 without one ([`World::resource_type_of`]).
    pub(crate) given_type: u8,
    /// High mode (`+0x342`): a high shooter (`Class::shoots_high`) whose projectile took a
    /// replacement target in unit set 42 (`FindReplacementTargetNearOldTarget_0061f6a4`, not
    /// ported, so nothing sets it yet) attacks with animation 8 and reloads half as long again;
    /// a new goal clears it (`PushUnitGoal_005f05bd`).
    pub(crate) high: bool,
    /// The weapon mount its next projectile leaves from (`+0x2e8`, `crate::models`): the
    /// firing moves it on to the next of its animation's mounts.
    pub(crate) weapon_mount: u8,
    /// A finished Farm's stalks in the wind (its effect's `+0xa4` to `+0xac`,
    /// `crate::farm_mesh`); as made for any other unit.
    pub(crate) stalks: crate::farm_mesh::Sway,
    /// Its turrets' angles about their own axes, radians (`+0x204`, `crate::turrets`): one per
    /// turret of its graphic, 0 when made, the rest 0.
    pub turret_angles: [f32; crate::turrets::TURRETS_MAX],
    /// A flier's attitude and height above the ground (`crate::flight`): pitch, pitch rate,
    /// cruise altitude and bob phase; all zero for a unit that has never flown.
    pub attitude: crate::flight::Attitude,
    /// A sea animal's kept yaw (`+0x188`) while its transformation no longer shows it: a stop
    /// or a turn of the submerged model sets the transformation to the yaw it turned to with
    /// no pitch and leaves the kept orientation, which the next swim step starts from
    /// (`crate::submerged`). `None` while the transformation shows the kept yaw and pitch.
    /// A walker's or a ship's: the heading its file's transformation reads back, while that one
    /// stands and the unit's yaw does not read it (`World::held_heading`).
    /// An airplane's that has just begun to brake on a deck: its carrier's, until its step
    /// (`World::keep_orientation`).
    pub(crate) kept_yaw: Option<f32>,
    /// A land unit's pitch and roll (in its transformation `+0x130`) where they are not what the
    /// ground gives its facing at its point (`World::land_tilt`): after a push, which samples
    /// along the tilt it had (`AlignToGround_005ee7d7`), and level after it snapped to a goal's
    /// facing (`CompletedUnitFacing` 00614f52). Its next move, stop or turn forgets them. An
    /// airplane's, while it stops where it is: the stop commits the transformation it loaded
    /// (0054bf25), so it stays pitched and rolled as it last flew though its yaw rate decays.
    /// And one's that enters or leaves a descent, until its next step (`hold_shown_pitch`).
    /// A helicopter's that a stop, a neighbour or a push left as it was (`World::hold_shown`).
    pub(crate) held_tilt: Option<(f32, f32)>,
    /// The axes its file gave it, where no angles of the tables make them (`crate::file_axes`):
    /// those the scenario editor writes, or a tilt of a class that takes none. A trigger that
    /// puts it back on the map may give it such a tilt too (`crate::triggers::to_area`).
    pub(crate) file_axes: Option<crate::file_axes::FileAxes>,
    /// The graphic whose model it still has, when its class was given another in the tick it was
    /// made (`World::replace_graphic`): until its animation starts or steps, which sets the model
    /// (005efd6d, 005e7c72). 0 for its class's.
    pub(crate) made_graphic: i32,
    /// Its computer player keeps it busy (`+0x341`, set by the player's slot 19
    /// `SetFlag341_005553de`), until it goes idle with at most one goal (`computer::idle_hook`).
    pub(crate) computer_hold: bool,
    /// The stamp of its last listing on a tile (`crate::contacts`): a tile lists its units by
    /// descending stamp, newest first, as `EEUnit::SetTile` prepends them; 0 off the map.
    pub(crate) listed: u32,
    /// The stamp of its last entry into its region cell (`crate::regions`): a cell's vector
    /// holds its units by ascending stamp, as `EEUnit::SetTile` appends them; 0 when unlisted.
    pub(crate) regioned: u32,
    /// Its place in its owner's unit list (`crate::owner_lists`, the unit's `+0x0c` and
    /// `+0x10`): the slots after and before it, and its bucket plus one (0 on no list). Saved as
    /// the lists' order, not with the unit.
    pub(crate) list_next: u32,
    pub(crate) list_previous: u32,
    pub(crate) list_bucket: u8,
    /// Rebuilt as a new unit this tick (`crate::rebuilt`): it takes no turn until the tick's
    /// end moves it to the back of the active list. Always clear between ticks, so not saved.
    pub(crate) rebuilt: bool,
    /// A new unit whose swap for the one it replaced still waits (`crate::unit_swaps`): until the
    /// tick's end applies it, a computer player's groups name the old unit, dead and in no
    /// container. It outlasts [`Unit::rebuilt`] when its player adds its units early, for a
    /// foundation (`World::place_foundation`). Always clear between ticks, so not saved.
    pub(crate) swap_waits: bool,
    /// Rebuilt this tick from a unit whose held idle runs out its loop delay in this tick's step:
    /// the old, dead unit still draws for its next idle at its turn (`crate::rebuilt`). Always
    /// clear between ticks, so not saved.
    pub(crate) old_idle_due: bool,
    /// Whose sight waits for its `AddUnit` at the tick's end (`crate::sight`): 0 for a unit
    /// that sees, [`crate::sight::NEWBORN`] for one made this tick, else one more than the
    /// owner of the unit it was rebuilt from. Always 0 between ticks, so not saved.
    pub(crate) sight_waits: u8,
    /// Derived, never saved (`crate::lookup`): the next slot in its id's bucket and the grid
    /// chain it stands in (the next slot in that chain is in its hot record).
    pub(crate) id_next: u32,
    pub(crate) cell: u32,
}

/// Hands `write` a unit's animation state: the animation, its frame, the hold flag and high
/// mode in one byte, and the carried milliseconds (`crate::animation`).
fn hash_animation(unit: &Unit, write: &mut dyn FnMut(&[u8])) {
    assert!(usize::from(unit.animation) < crate::animation::ANIMATIONS, "a kept animation");
    let [f0, f1] = unit.frame.to_le_bytes();
    let flags = u8::from(unit.animation_held) | u8::from(unit.high) << 1;
    write(&[unit.animation, f0, f1, flags]);
    write(&unit.frame_milliseconds.to_le_bytes());
    assert!(flags < 4, "two flags");
}

/// Hands `write` a building's rally goals.
fn hash_rally(unit: &Unit, write: &mut dyn FnMut(&[u8])) {
    // A building's rally goals: none hashes as no point did, and a single place as
    // its tile did before goals on units were kept.
    let (rx, ry) =
        unit.rally.first().and_then(crate::rally::Rally::place).unwrap_or((u16::MAX, u16::MAX));
    write(&rx.to_le_bytes());
    write(&ry.to_le_bytes());
    for (at, goal) in unit.rally.goals().iter().enumerate() {
        match goal.place() {
            Some((x, y)) if at > 0 => {
                write(&x.to_le_bytes());
                write(&y.to_le_bytes());
            }
            Some(_) => {}
            None => {
                let (tag, a, b, _) = goal.words();
                write(&[tag]);
                write(&a.to_le_bytes());
                write(&b.to_le_bytes());
            }
        }
        // A garrison's own count, where one is kept.
        if let Some(count) = goal.counted() {
            write(&count.to_le_bytes());
        }
        // A place off its tile's centre (tag 6) adds its point.
        if let (tag @ 6, a, b, c) = goal.words() {
            write(&[tag]);
            write(&a.to_le_bytes());
            write(&b.to_le_bytes());
            write(&c.to_le_bytes());
        }
    }
    assert!(unit.rally.goals().len() <= RALLIES_MAX, "a bounded rally");
    assert!(unit.rally.is_empty() || unit.rally.first().is_some(), "the first hashed");
}

/// Hands `write` one goal: its target's words, its point or place and facing when it has them, and a
/// build goal's class.
pub(crate) fn hash_goal(goal: &crate::behavior::Goal, write: &mut dyn FnMut(&[u8])) {
    let (tag, a, b) = goal.target.words();
    write(&[tag, u8::from(goal.player), goal.attempts]);
    write(&a.to_le_bytes());
    write(&b.to_le_bytes());
    if let Some((x, y, z)) = goal.target.place_words() {
        write(&x.to_le_bytes());
        write(&y.to_le_bytes());
        write(&z.to_le_bytes());
    }
    // A location's facing, when it has one, so goals without one hash as before.
    if let crate::behavior::Target::Location { facing, .. } = goal.target
        && facing != crate::behavior::Facing::NONE
    {
        write(&facing.yaw.to_le_bytes());
        write(&[facing.flags()]);
    }
    if let Some(class) = goal.target.build_class() {
        write(&class.to_le_bytes());
    }
    assert!(tag <= crate::behavior::TAG_MAX, "a known goal tag");
    assert!(goal.is_some() || !goal.player, "no goal is nobody's order");
}

/// Hands `write` goal queue 0: the head, the next goal (none when nothing waits), then the
/// rest, so a queue of at most one hashes as the single kept goal did.
fn hash_goals(unit: &Unit, queued: &[crate::behavior::Goal], write: &mut dyn FnMut(&[u8])) {
    let farther = queued.get(1..).unwrap_or_default();
    let front = queued.first().copied().unwrap_or_default();
    for goal in [unit.goal, front].iter().chain(farther) {
        hash_goal(goal, write);
    }
    assert!(farther.len() < crate::behavior::QUEUED_MAX, "the rest of a bounded queue");
}

/// Hands `write` place `at` of a goal queue: a byte, or past 254 the byte 255 and two more, so
/// the places of a short queue hash as before.
fn hash_place(at: usize, write: &mut dyn FnMut(&[u8])) {
    assert!(at < crate::behavior::QUEUED_MAX, "a bounded queue");
    match u8::try_from(at) {
        Ok(short) if short < u8::MAX => write(&[short]),
        _ => {
            write(&[u8::MAX]);
            write(&u16::try_from(at).expect("bounded").to_le_bytes());
        }
    }
    assert!(u16::try_from(at).is_ok(), "two bytes hold it");
}

/// Hands `write` the points of the goals waiting behind a unit's head, each with its place in
/// the queue, only for the goals that have one, so queues without hash as before.
fn hash_queued_spots(spots: &[crate::goal_queues::Spot], write: &mut dyn FnMut(&[u8])) {
    for (at, spot) in spots.iter().enumerate() {
        let Some((x, y, z)) = *spot else { continue };
        write(&[0xe4]);
        hash_place(at, write);
        [x, y, z].iter().for_each(|v| write(&v.to_bits().to_le_bytes()));
    }
    assert!(spots.len() <= crate::behavior::QUEUED_MAX, "a bounded queue");
}

/// Hands `write` each waiting gather goal's standing point with its place.
fn hash_queued_standing(standing: &[crate::goal_queues::Standing], write: &mut dyn FnMut(&[u8])) {
    for (at, point) in standing.iter().enumerate() {
        let Some((x, y)) = *point else { continue };
        write(&[0xe5]);
        hash_place(at, write);
        [x, y].iter().for_each(|v| write(&v.to_bits().to_le_bytes()));
    }
    assert!(standing.len() <= crate::behavior::QUEUED_MAX, "a bounded queue");
}

/// Hands `write` an airplane's queue 1 and its timer (`crate::queue_one`), only when it has
/// either, so the rest hash as before.
fn hash_queue_one(unit: &Unit, write: &mut dyn FnMut(&[u8])) {
    if !unit.queue_one.is_some() && unit.queue_one_timer.is_none() {
        return;
    }
    let (tag, a, b) = unit.queue_one.target.words();
    write(&[tag, u8::from(unit.queue_one.player)]);
    write(&a.to_le_bytes());
    write(&b.to_le_bytes());
    let (x, y, z) = unit.queue_one.target.point_words().unwrap_or((0, 0, 0));
    [x, y, z].iter().for_each(|word| write(&word.to_le_bytes()));
    if let crate::behavior::Target::Location { facing, .. } = unit.queue_one.target {
        write(&facing.yaw.to_le_bytes());
        write(&[facing.flags()]);
    }
    let (start, duration) = unit.queue_one_timer.unwrap_or((u32::MAX, u32::MAX));
    write(&start.to_le_bytes());
    write(&duration.to_le_bytes());
    assert!(unit.queue_one.is_some() || unit.queue_one_timer.is_some(), "something to hash");
}

/// The unit table a world borrows: the units, beside them a hot record per slot
/// (`crate::lookup::Hot`, as long as the table), the grid's chain heads
/// (`crate::lookup::CHAIN_COUNT` of them), and the contact lists' pool
/// (`crate::contacts::nodes` of the table's length). The world fills all four.
#[derive(Debug)]
pub struct Storage<'a> {
    pub units: &'a mut [Unit],
    /// The larger table for a game that uses all of `units`, `hot` and `contacts` having room
    /// for it already; `None` for a world that never needs one.
    pub more: Option<&'a mut (dyn MoreUnits + 'static)>,
    pub hot: &'a mut [crate::lookup::Hot],
    pub cells: &'a mut [u32],
    pub contacts: &'a mut [crate::contacts::Node],
    /// The sub-sector records (`crate::subsectors::SUB_SECTORS_MAX` of them) and the graph
    /// searches' node pool (`crate::routes::POOL_NODES`).
    pub sub_sectors: &'a mut [crate::subsectors::SubSector],
    pub route_nodes: &'a mut [crate::routes::Node],
    /// The world's largest tables (`crate::world_tables`), reset for the new world.
    pub tables: &'a mut crate::world_tables::Tables,
    /// The path manager's tables (`crate::world_tables::PathTables`), reset for the new world.
    pub path_tables: &'a mut crate::world_tables::PathTables,
    /// The attack groups, apart for their size (`crate::world_tables::GroupTables`).
    pub group_tables: &'a mut crate::world_tables::GroupTables,
    /// The room of the computer players' listed tasks, `crate::computer::tasks::TASKS_MAX` of
    /// them: a slice, to be made on the heap, as it is too large for a stack.
    pub tasks: &'a mut [crate::computer::tasks::Task],
    /// The room of the marks of unreachable targets past each unit's own (`crate::given_up`),
    /// made on the heap too: [`OLDER_MARKS_MAX`] of them, or fewer for a small world. Past it
    /// the game stops, so the peers of a game give the same.
    pub marks: &'a mut [OlderMark],
    /// The room of the tiles the explore goals have tried (`crate::explore_tried`), made on the
    /// heap and all 0 at first, so that what a game never uses costs no memory: [`TRIED_WORDS`]
    /// of them, or fewer for a small world.
    pub tried: &'a mut [u32],
}

/// The room of [`Storage::tried`].
pub use crate::explore_tried::TRIED_WORDS;
/// The room of [`Storage::marks`].
pub use crate::given_up::{PLACES as OLDER_MARKS_MAX, Place as OlderMark};

/// The tables a world takes from [`Storage`], the contact pool among them.
type Tables<'a> = (
    &'a mut [Unit],
    &'a mut [crate::lookup::Hot],
    &'a mut [u32],
    crate::contacts::Pool<'a>,
    (&'a mut [crate::subsectors::SubSector], &'a mut [crate::routes::Node]),
    LargeTables<'a>,
);

/// The boxed tables of `crate::world_tables`: the world's, the path manager's and the groups';
/// and the room of the tasks, of the older marks and of the tiles tried.
type LargeTables<'a> = (
    &'a mut crate::world_tables::Tables,
    &'a mut crate::world_tables::PathTables,
    &'a mut crate::world_tables::GroupTables,
    (&'a mut [crate::computer::tasks::Task], &'a mut [OlderMark], &'a mut [u32]),
);

impl<'a> Storage<'a> {
    /// The tables emptied for a new world: no units, no hot records, every grid chain empty,
    /// every contact list empty and every other node free.
    pub(crate) fn cleared(self, classes: &[Class]) -> Tables<'a> {
        let Storage { units, hot, cells, contacts, sub_sectors, route_nodes, .. } = self;
        let (tables, paths, groups) = (self.tables, self.path_tables, self.group_tables);
        tables.reset();
        paths.reset();
        groups.reset();
        assert_eq!(sub_sectors.len(), crate::subsectors::SUB_SECTORS_MAX, "a record a serial");
        assert_eq!(route_nodes.len(), crate::routes::POOL_NODES, "the node pool");
        assert!(units.len() <= hot.len(), "a hot record per slot");
        assert!(hot.len() <= UNIT_COUNT_MAX as usize, "slots fit the ids' serials");
        assert_eq!(cells.len(), crate::lookup::CHAIN_COUNT, "a head per grid chain");
        assert_eq!(contacts.len(), crate::contacts::nodes(hot.len()), "the contact pool");
        units.fill(Unit::default());
        hot.fill(crate::lookup::Hot::default());
        cells.fill(crate::lookup::NONE);
        let free = crate::contacts::clear(contacts, hot.len());
        let footprint_max = World::footprint_widest(classes);
        let footprint_any_max = World::footprint_any_widest(classes);
        let pool = crate::contacts::Pool {
            nodes: contacts,
            free,
            listings: 0,
            regions: 0,
            footprint_max,
            footprint_any_max,
        };
        assert!(self.tasks.len() == crate::world_tables::TASKS_MAX, "the tasks' whole room");
        let lent = (self.tasks, self.marks, self.tried);
        (units, hot, cells, pool, (sub_sectors, route_nodes), (tables, paths, groups, lent))
    }
}

impl Unit {
    /// The order: the first goal that is not an auto waypoint (`u+0x1ec`,
    /// `EEComplexUnit::RefreshOrderGoal` 005efc8e), the goal an auto-path leads to while one is
    /// walked (`crate::routes`).
    pub fn order_goal(&self) -> crate::behavior::Goal {
        let walking = self.chain.head(&self.goal).is_some();
        let order = if walking { self.chain.order } else { self.goal };
        assert!(!walking || order.is_some(), "an auto-path leads to a goal");
        order
    }
}

impl Unit {
    /// The point waypoint `at` stands for: a flier's own point ([`Unit::exact`]); any other's
    /// tile's centre, as path waypoints are, or the goal's exact point when `SnapLastWaypoint`
    /// put it there (the snap is kept only while that waypoint is still the point's tile).
    pub(crate) fn waypoint_point(&self, at: usize) -> (f32, f32) {
        assert!(at < WAYPOINTS_MAX, "a waypoint slot");
        if self.exact {
            return self.waypoint_points[at];
        }
        let (x, y) = self.waypoints[at];
        let centre = (f32::from(x) + 0.5, f32::from(y) + 0.5);
        let exact = [self.snapped, self.snapped_near]
            .into_iter()
            .flatten()
            .find(|(index, ..)| usize::from(*index) == at);
        let Some((_, px, py)) = exact else { return centre };
        // A positive coordinate's truncation is its floor.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "tested")]
        let inside = px >= 0.0 && py >= 0.0 && (px as u32, py as u32) == (x.into(), y.into());
        let point = if inside { (px, py) } else { centre };
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        point
    }

    /// Adds `step`, the tick's `f32` milliseconds (`EEPhysics+0x98`), to the blocked time, the
    /// sum stored: what a slide, a push and a head-on meeting each do (0054e275, 00549a08,
    /// 00548a3c). With a host's fractional steps (8.4 ms at rate 120) whole milliseconds would
    /// find an obstacle ticks late.
    pub(crate) fn add_blocked(&mut self, step: f32) {
        assert!(step > 0.0, "time runs forward");
        self.blocked_ms = (X87::load(step) + self.blocked_ms).store();
        assert!(self.blocked_ms > 0.0, "a slide counts");
    }

    /// Leaves the unit no waypoint, and its blocked time counted afresh, as
    /// `EEComplexUnit::StopMoving` (005e9770) does: its speed stays.
    pub(crate) fn pop_waypoints(&mut self) {
        (self.waypoint_count, self.waypoint_next, self.snapped) = (0, 0, None);
        (self.snapped_near, self.exact, self.blocked_ms) = (None, false, 0.0);
        assert_eq!(self.waypoints_left(), 0);
        assert_eq!(self.waypoint_next, 0, "none passed");
    }

    /// Moves on past the waypoint just reached (GetNextMoveWaypoint).
    /// ([`World::next_waypoint`]: the unit's own must then be topped up.)
    pub(crate) fn pass_waypoint(&mut self) {
        assert!(self.waypoint_count as usize <= WAYPOINTS_MAX);
        self.waypoint_next = (self.waypoint_next + 1).min(self.waypoint_count);
        self.blocked_ms = 0.0;
        assert!(self.waypoint_next <= self.waypoint_count);
    }

    /// The path still to walk as `GetRemainingPathLength_005ec655` reads it (read in the
    /// disassembly): the back's cumulative length `+0xc` less the front's `+0x10`, the length
    /// before the front. `PushWaypoint` (005e8bac) gives the first entry pushed onto an empty
    /// deque its 3D distance from the unit and `+0x10` 0, and each later one the back's `+0xc`
    /// as `+0x10` and that plus the segment as `+0xc`; the unit pops the front as it walks
    /// (`PopReachedWaypoint` 005edcf4). So this is the path from the waypoint before the front
    /// (or where the unit stood when the path was laid) to the end, with no distance from
    /// where the unit stands now.
    pub(crate) fn remaining_path_length(&self) -> f32 {
        let next = usize::from(self.waypoint_next);
        assert!(self.waypoints_left() > 0, "a waypoint ahead");
        let back = match self.beyond() {
            0 => self.waypoint_lengths[usize::from(self.waypoint_count) - 1],
            _ => self.length_beyond,
        };
        let before = if next == 0 { self.waypoint_base } else { self.waypoint_lengths[next - 1] };
        // Two floats' difference rounds the same once from the x87 stack as in single.
        let left = back - before;
        assert!(left.is_finite(), "a length");
        left
    }

    /// Waypoints still ahead.
    pub fn waypoints_left(&self) -> u32 {
        u32::from(self.waypoint_count.saturating_sub(self.waypoint_next)) + u32::from(self.beyond())
    }

    /// The waypoints still ahead past the unit's own (`crate::unit_paths`): none once its own
    /// are gone, since a dropped path drops them all.
    pub(crate) fn beyond(&self) -> u16 {
        if self.waypoint_next < self.waypoint_count { self.waypoints_beyond } else { 0 }
    }

    /// Whether an attack finds it standing: it has hit points, alive or dead with some builders
    /// have given it since. EnemyUnitDestroyed (0060b5cb, case 0x7d3), the scans and the projectiles
    /// ask only for hit points, so a runway piece its owner deleted from a site is a target
    /// again once the site's builders have raised the whole chain.
    pub(crate) fn standing(&self) -> bool {
        // ORIGINAL BUG: a dead piece that builders raise sees and is shot at (0060d980).
        self.hit_points > 0
    }

    /// Whether it stands with no hit points, 0 or fewer. Any unit may stand at exactly 0 that a
    /// change of owner made ([`crate::unit_copy`]). Below 0 is a building the negative second step of
    /// five builders or more (`ComputeBuildProgress` 0060bf56) left so. Any building may be, a
    /// foundation as well as a finished one: nothing there or in the step (0060d7a5) asks which it
    /// is. A repair is paid for, and `CanAffordRepair` (00556854) refuses a negative amount
    /// unless it wraps, so of the finished ones it is above all the gates, which cost nothing.
    /// `SetHitPoints_00616f30` kills
    /// nothing, and from then on it is dead to whoever asks its hit points: attacks and shots do
    /// nothing to it (`TakeDamage` 006172bc returns at once), it lets everyone through
    /// (005ec317), it cannot be deleted (004b7ed0), and only builders already at work on it
    /// raise it again.
    pub(crate) fn spent(&self) -> bool {
        self.alive && self.hit_points == 0
    }

    /// The hit points as the original's signed word holds them (`+0x3c`).
    pub fn signed_hit_points(&self) -> i64 {
        assert!(self.sunk == 0 || self.spent(), "below 0 only while it stands with none");
        i64::from(self.hit_points) - i64::from(self.sunk)
    }

    /// Whether its hit points are as they may be: a living unit has some, but for a `building`
    /// ([`Unit::spent`]) and for one made a copy ([`Unit::copied`]), whose share of its new
    /// owner's maximum may round to 0; and only a building is below 0.
    pub(crate) fn sound_health(&self, building: bool) -> bool {
        (!self.spent() || building || self.copied) && (self.sunk == 0 || (self.spent() && building))
    }

    /// Sets the hit points as the original's signed word (`SetHitPoints_00616f30`, which stores
    /// them and kills nothing): below 0 only for one that stands.
    pub(crate) fn set_health(&mut self, health: i64) {
        self.hit_points = u32::try_from(health.max(0)).expect("a word");
        self.sunk = u32::try_from((-health).max(0)).expect("a word");
        assert_eq!(self.signed_hit_points(), health, "as the original stores it");
        assert!(self.sunk == 0 || self.alive, "a body is at 0");
    }

    /// The tile the unit's position lies in (its middle). Every mover is one tile, for which this
    /// is also the tile the original keeps (`RTSUnit+0x1c`, `+0x20`). It is not for an object of
    /// two tiles or more: wherever the original reads `+0x1c` of what may be a building, ask
    /// [`World::anchor`].
    #[allow(clippy::cast_possible_truncation, reason = "positions lie on the map, under 512")]
    pub fn tile(&self) -> (u32, u32) {
        if let Some((x, y)) = self.off_map {
            return (u32::from(x), u32::from(y));
        }
        if let Some(kept) = self.kept_tile.filter(|kept| kept.single) {
            return (u32::from(kept.tile.0), u32::from(kept.tile.1));
        }
        // Truncation is the floor for these non-negative positions.
        (self.x as u32, self.y as u32)
    }

    /// The tile the unit keeps (`RTSUnit+0x1c`, `+0x20`), with a footprint of `size` tiles a
    /// side: the footprint's low corner, or the map's nearest tile for a flier off the map
    /// (`FUN_0063854f`, `crate::off_map`), which is not where its position lies.
    /// [`World::anchor`] supplies the class's size.
    pub(crate) fn corner(&self, size: u32) -> (u32, u32) {
        if self.off_map.is_some() {
            assert_eq!(size, 1, "fliers stand on one tile");
            return self.tile();
        }
        let corner = self.kept_corner(size);
        assert!(corner.0 < 512 && corner.1 < 512, "a tile of the largest map");
        corner
    }

    /// The low corner of the unit's footprint of `size` tiles a side. A building's body shakes as
    /// it sinks (`EEPMBuilding::UpdateCollapse` 0054bf34), which writes its transformation alone,
    /// never the tile it keeps, and never leaves the tile its middle was on: so its corner is
    /// worked out from that tile, not from where the shaking took it. That tells the two apart
    /// only for a body that never goes (WaitForGarrisonCost, `World::lay_waiting`; mixed game
    /// 1116, tick 23573). Nothing of two tiles or more moves otherwise.
    ///
    /// A building whose transformation was committed since it was placed keeps the tile its
    /// middle is on ([`Unit::tile_on_middle`]).
    /// A file's unit stands on the tile its record names until it moves ([`KeptTile`]).
    pub(crate) fn kept_corner(&self, size: u32) -> (u32, u32) {
        if let Some(kept) = self.kept_tile {
            assert!(size <= 1 || !kept.single, "its class's size");
            return (u32::from(kept.tile.0), u32::from(kept.tile.1));
        }
        if self.tile_on_middle {
            return self.tile();
        }
        if self.alive || size < 2 {
            return footprint_corner((self.x, self.y), size);
        }
        let (x, y) = self.tile();
        let corner = (x.saturating_sub(size / 2), y.saturating_sub(size / 2));
        assert!(corner.0 <= x && corner.1 <= y, "the corner below the middle");
        corner
    }
}

/// The tile a scenario's or a saved game's unit stands on where its position gives another: the
/// original reads both from the file and works neither out from the other. In the campaigns'
/// maps some buildings lie half a tile off their footprint's middle, and some camera markers
/// tiles away from where they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeptTile {
    /// The footprint's low corner.
    pub(crate) tile: (u16, u16),
    /// Whether its class stands on one tile, which is then its middle's too.
    pub(crate) single: bool,
}

/// What a file says of a unit it holds: its id, whether it is finished, and its tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Filed {
    pub(crate) id: u32,
    pub(crate) finished: bool,
    pub(crate) tile: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    NoSuchPlayer,
    NoSuchClass,
    /// The position is not on the map.
    OffMap,
    Full,
    /// A given id whose top byte is not the owner, or that is already taken.
    BadId,
}

/// How a unit is killed: the three flags of `EEComplexUnit::Kill` (005ed43f) and
/// `EEUnit::Kill` (00616c31), slot 24. The first plays its death (Dying, else Dead at once) and
/// counts it as lost; either of the others says that another unit takes its place, which its
/// player's `OnUnitKilled` (0055c397) is told, and it leaves no explosion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Killed {
    /// `(1, 0, 0)`: by damage, a deletion, a crash, a self-destruct, a scenario's kill.
    Dying,
    /// `(0, 0, 0)`: gone at once, with no body: disbanded, stranded, gone into a garrison, a
    /// storm's end, a scenario's removal or an attribute set to nothing, a cheat.
    Gone,
    /// `(0, 1, 0)`: replaced by a unit of its own player's (`ReplaceUnitWithClass_0062f192`).
    Replaced,
    /// `(0, 0, 1)`: replaced by another player's unit (`ChangeUnitOwner_00638670`).
    Converted,
    /// A runway piece of an Airport handed over ([`World::replace_runway_pieces`]): as `Replaced`,
    /// but it leaves its owner's towns after the Airport does, not at its kill.
    HandedPiece,
}

impl Killed {
    /// Whether another unit takes its place.
    fn silent(self) -> bool {
        matches!(self, Self::Replaced | Self::Converted | Self::HandedPiece)
    }
}

impl<'a> World<'a> {
    /// Places a unit of `class` for `owner` at `(x, y)`, at full health or `hit_points`, and
    /// returns its id. Its owner starts seeing around it.
    pub fn spawn(
        &mut self,
        owner: u8,
        class: u16,
        x: f32,
        y: f32,
        hit_points: Option<u32>,
    ) -> Result<u32, SpawnError> {
        self.spawn_counted(owner, class, (x, y), hit_points, (false, true))
    }

    /// [`World::spawn`], `made` by the class factory or not (`crate::factory`), on ground a
    /// building `levels` or not ([`World::prepare_ground`]).
    pub(crate) fn spawn_counted(
        &mut self,
        owner: u8,
        class: u16,
        (x, y): (f32, f32),
        hit_points: Option<u32>,
        (made, levels): (bool, bool),
    ) -> Result<u32, SpawnError> {
        let count = self.unit_count;
        let how = (None, true, made, levels);
        let spawned = self.spawn_as(owner, class, Some((x, y)), hit_points, how);
        // An airport made in play lays its runway pieces (`crate::runway_pieces`).
        if let Ok(id) = spawned {
            let index = self.index_of(id).expect("just spawned");
            self.place_runway_pieces(index, false, made);
        }
        // A computer player's civilization manager rallies a new citizen (`ChooseRally`
        // 0046e0b9) as it is added: at the tick's end while one runs (`crate::active`).
        if let (Ok(id), false) = (&spawned, self.added.ticking) {
            self.rally_to_held(owner, *id);
        }
        assert!(self.unit_count >= count + u32::from(spawned.is_ok()), "the unit and any pieces");
        assert!(spawned.is_err() || spawned.as_ref().is_ok_and(|id| id >> 24 == u32::from(owner)));
        spawned
    }

    /// Turns unit `id` to face `yaw` (radians, 0 toward +y, positive toward −x), as a scenario
    /// saved it. Like [`World::spawn`], it builds a world before its first tick; orders turn
    /// units afterwards. Returns whether the unit exists.
    pub fn face(&mut self, id: u32, yaw: f32) -> bool {
        if !yaw.is_finite() {
            return false;
        }
        let Some(index) = self.index_of(id) else { return false };
        self.forget_heading(index);
        let unit = &mut self.units[crate::map::index(index)];
        assert_eq!(unit.id, id, "the index found is the unit's");
        // A trigger's facing at once (005aee9a) ends in `AlignToGround_005ee7d7`.
        (unit.yaw, unit.held_tilt) = (crate::motion::wrap(yaw), None);
        assert!(unit.yaw.abs() <= core::f32::consts::PI + 1.0e-4, "wrapped");
        true
    }

    /// Places a unit as [`World::spawn`] does, with the id a scenario gave it (`owner << 24 |
    /// serial`), so that the scenario's triggers find it. Later serials for the owner start
    /// past it. The caller keeps ids unique: checking would mean scanning every unit.
    pub fn spawn_with_id(
        &mut self,
        owner: u8,
        class: u16,
        (x, y): (f32, f32),
        hit_points: Option<u32>,
        id: u32,
    ) -> Result<u32, SpawnError> {
        if id >> 24 != u32::from(owner) || id & SERIAL_MAX >= SERIAL_MAX {
            return Err(SpawnError::BadId);
        }
        let spawned = self.spawn_as(
            owner,
            class,
            Some((x, y)),
            hit_points,
            (Some((id, None)), true, false, true),
        )?;
        assert_eq!(spawned, id);
        assert!(self.serials[usize::from(owner)] > id & SERIAL_MAX);
        Ok(spawned)
    }

    /// The tile a unit of `class` at `place` keeps from its record's `tile`: none when the
    /// position gives the same, or when the record's is no tile of the map **[port]**.
    fn file_tile(&self, (class, (x, y)): (u16, (f32, f32)), tile: (i32, i32)) -> Option<KeptTile> {
        let side = self.map.side() as f32;
        let size = self.class(class)?.tile_size.clamp(1, 16);
        let narrow = |v: i32| u16::try_from(v).ok();
        let kept = (narrow(tile.0)?, narrow(tile.1)?);
        self.map.tile(u32::from(kept.0), u32::from(kept.1))?;
        let fits = |v: u16| u32::from(v) + size <= self.map.side();
        if !(x >= 0.0 && y >= 0.0 && x < side && y < side && fits(kept.0) && fits(kept.1)) {
            return None;
        }
        let own = footprint_corner((x, y), size);
        let parts = own != (u32::from(kept.0), u32::from(kept.1));
        assert!(size >= 1, "a footprint");
        assert!(u32::from(kept.0) < self.map.side(), "a tile of the map");
        parts.then_some(KeptTile { tile: kept, single: size == 1 })
    }

    /// Places a unit of a scenario or a saved game as [`World::spawn_with_id`] does, standing on
    /// the tile its record names ([`KeptTile`]); unfinished, it is a building site: a saved
    /// complex unit whose construction byte (`+0x340`) is clear (`crate::original`). No tech is
    /// researched for a site, as for a foundation laid in play ([`World::spawn_foundation`]).
    pub(crate) fn spawn_filed(
        &mut self,
        owner: u8,
        class: u16,
        (x, y): (f32, f32),
        hit_points: Option<u32>,
        filed: Filed,
    ) -> Result<u32, SpawnError> {
        let Filed { id, finished, tile } = filed;
        if id >> 24 != u32::from(owner) || id & SERIAL_MAX >= SERIAL_MAX {
            return Err(SpawnError::BadId);
        }
        let kept = self.file_tile((class, (x, y)), tile);
        let how = (Some((id, kept)), finished, false, true);
        let spawned = self.spawn_as(owner, class, Some((x, y)), hit_points, how)?;
        assert_eq!(spawned, id);
        assert!(self.unit(id).is_some_and(|u| u.foundation != finished), "finished or laid");
        Ok(spawned)
    }

    /// The most units the world can come to hold: the larger table's while it is still to be
    /// taken ([`World::make_room_for_units`]), else the table's in use.
    pub(crate) fn units_most(&self) -> usize {
        let most = if self.more_units.is_some() { self.hot.len() } else { self.units.len() };
        assert!(most >= self.units.len(), "never fewer than now");
        assert!(most <= UNIT_COUNT_MAX as usize, "slots fit the ids' serials");
        most
    }

    /// Takes the larger unit table when `count` units do not fit the first one. Nothing the
    /// game computes changes with it.
    pub(crate) fn make_room_for_units(&mut self, count: u32) {
        if crate::map::index(count) <= self.units.len() {
            return;
        }
        let Some(more) = self.more_units.take() else { return };
        let larger = more.more(self.units);
        let made = crate::map::index(self.unit_count);
        assert!(larger.len() > self.units.len(), "a larger table");
        assert!(larger.len() <= self.hot.len(), "a hot record per slot");
        assert!(made == 0 || larger[made - 1].id == self.units[made - 1].id, "the same units");
        self.units = larger;
    }

    /// Spawns at `at`, or held off the map when `None` (at the origin, which nothing reads);
    /// `finished` unless it is a foundation to build; `made` by the class factory rather than
    /// restored from a file (`crate::factory`); `levels` its ground unless a map is still being
    /// generated ([`World::prepare_ground`]).
    pub(crate) fn spawn_as(
        &mut self,
        owner: u8,
        class: u16,
        at: Option<(f32, f32)>,
        hit_points: Option<u32>,
        (id, finished, made, levels): (Option<(u32, Option<KeptTile>)>, bool, bool, bool),
    ) -> Result<u32, SpawnError> {
        if self.player(owner).is_none() {
            return Err(SpawnError::NoSuchPlayer);
        }
        let classes = self.rules.classes.get(usize::from(class));
        let kind = classes.filter(|c| c.present).ok_or(SpawnError::NoSuchClass)?;
        let ((x, y), side) = (at.unwrap_or((0.0, 0.0)), self.map.side() as f32);
        if !(x >= 0.0 && y >= 0.0 && x < side && y < side) {
            return Err(SpawnError::OffMap);
        }
        let serial = self.serials[usize::from(owner)];
        self.make_room_for_units(self.unit_count + 1);
        let full = crate::map::index(self.unit_count) == self.units.len();
        // A file's unit past the table is refused; one made in play stops the game, for the
        // original's units and their serials' slots have no such bound (`notes/port_bounds.md`).
        if id.is_some() && full {
            return Err(SpawnError::Full);
        }
        assert!(!full, "the units are full: {}, {} fit", self.unit_count, self.units.len());
        assert!(serial < SERIAL_MAX, "player {owner}'s ids are used up");
        let (serial, most) = (
            id.map_or(serial, |(id, _)| id & SERIAL_MAX),
            self.made_hit_points((owner, class), made),
        );
        // A file's unit takes its record's height.
        let mut unit = Unit {
            id: u32::from(owner) << 24 | serial,
            class,
            owner,
            alive: true,
            x,
            y,
            z: if made && AFLOAT.contains(&kind.unit_class) {
                0.0
            } else {
                self.map.height_at(x, y).unwrap_or(0.0)
            },
            hit_points: hit_points.unwrap_or(most).min(most).max(1),
            // `InitializeUnit` (0062113b) sets the last-seen hit points with them; a file's
            // unit has its own at its first update.
            seen_hit_points: if made { most } else { 0 },
            amount: made_amount(kind),
            held: at.is_none(),
            undeletable: kind.undeletable, // `+0x334` from `class+0x613` (005ed24b).
            afflictions: 0,
            // Full mana when placed (`EESEAPlaceUnit::Execute` 005994ef); a scenario's units take
            // their record's ratio (`World::restore_mana`). One made in play has none: `Reset`
            // (005ecd26) clears it, and only the priests' regeneration then fills it.
            mana: if made { 0 } else { kind.mana_maximum },
            // `EEComplexUnit::Reset` (005ecd26) starts the mana countdown at the regeneration
            // of the owner's stats (`+0x2cc` from `stats+300`), which a made unit has; only
            // the priests' update reads it (`crate::conversion::PRIEST_KINDS`).
            mana_milliseconds: self.reset_mana_countdown((owner, class), made),
            garrison: kind.garrison_start.min(kind.garrison_capacity),
            // `EEUnitClass::InitializeUnit` (0062113b) starts the heal search countdown.
            heal_search: kind.heal_search_seconds,
            regeneration_milliseconds: first_countdown(kind),
            water_mode: crate::water::class_mode(kind),
            // `EEComplexUnit::Reset` (005ecd26) starts it cloaked as its class is, not hidden.
            cloaked: kind.cloaked,
            // An airplane placed on the map starts with its full flight time **[port]**: the
            // original fills it at takeoff and in `FUN_00483c59`, whose caller was not traced.
            // A bird keeps `Reset`'s 0 (005ecd26), which its entry of Takeoff alone fills.
            flight_milliseconds: match at {
                Some(_) if kind.unit_class != crate::physics::AIR_ANIMAL => {
                    self.kind(owner, class).flight_milliseconds
                }
                _ => 0,
            },
            // `Reset` (005ecd26) starts the attack timer at the owner's reload, and
            // `InitializeUnit` (0062113b) gives the class's rounds; a file's units then take
            // their record's (`crate::restore`).
            reload_milliseconds: i32::try_from(self.kind(owner, class).reload_milliseconds)
                .unwrap_or(i32::MAX),
            ammunition: kind.ammunition,
            // A foundation is laid unfinished and waiting to begin before it is placed, so it
            // lays no sight down (`CreateBuildingFoundation_0062ef8a`, `crate::sight`).
            foundation: !finished,
            scale: kind.model_scale,
            collision_radius: self.rules.classes[usize::from(class)].inner_collision_sphere,
            kept_tile: id.and_then(|(_, kept)| kept),
            ..Unit::default()
        };
        // A building stands by its footprint's low corner (`+0x1c`, `+0x20`): at the diamond's
        // edge the middle of an even footprint can fall a tile past it, and the original raises
        // the building there all the same.
        let on = |(x, y): (u32, u32)| self.map.tile(x, y).is_some();
        let corner = unit.corner(kind.tile_size.clamp(1, 16));
        if at.is_some() && !on(unit.tile()) && !(is_building(kind) && on(corner)) {
            return Err(SpawnError::OffMap);
        }
        // A restored building's ground and height are its file's (`EEComplexUnit::Restore`
        // 005e191d levels nothing: only the class's slots 12 and 13 and the editor do).
        if at.is_some() && id.is_none() {
            (unit.z, unit.yaw) = self.prepare_ground(&unit, levels);
        }
        // A unit the class factory makes draws its bob phase in `EEComplexUnit::Reset` (005ece5a,
        // `crate::factory`); ships and helicopters keep it below. A restored unit draws none.
        let bob_phase = self.reset_drawn(class, made);
        // And it takes `Reset`'s reload and `CreateUnitAtTile`'s facing (`crate::factory`).
        let unit = if made { self.made_fresh(owner, class, unit) } else { unit };
        assert_eq!(unit.id >> 24, u32::from(owner), "an id carries its first owner");
        let next = &mut self.serials[usize::from(owner)];
        *next = (*next).max(serial + 1);
        self.units[crate::map::index(self.unit_count)] = unit;
        self.unit_count += 1;
        self.index_new(self.unit_count - 1);
        // It takes its place on the world's list, at the tick's end when one runs
        // (`crate::unit_list`).
        self.unit_list_made(self.unit_count - 1);
        // It joins its owner's unit list, at the tick's end when one runs (`crate::owner_lists`).
        // `EEPlayer::AddUnit` (005549d1) researches a finished unit's class tech after it
        // lists it: at once between ticks, at the tick's end while one runs, after that
        // tick's computer players and triggers (`World::list_pending`). Then its slot 48
        // (`ChooseRally` 0046e0b9) has a computer player's unit manager register it, and its
        // kind is counted ([`World::added_tail`]), with the research.
        if self.list_made(self.unit_count - 1) {
            self.pending_was_made(self.unit_count - 1);
        } else {
            self.research_added(self.unit_count - 1, finished);
            self.added_tail(self.unit_count - 1);
        }
        // Placed, it is listed on its tiles and its region's cell and finds its contacts
        // (`crate::contacts`, `crate::regions`): at once outside a tick, at the tick's end in one
        // (`World::place_queued_units`).
        if at.is_some() {
            if !self.added.ticking {
                self.relist(self.unit_count - 1, false);
                self.region_moved(self.unit_count - 1, crate::contacts::END);
            }
            // A helicopter rises to its cruise altitude (`crate::flight`).
            let model = crate::physics::model(self.class_of(&unit).unit_class);
            if model == crate::physics::Model::Helicopter {
                self.lift_helicopter(self.unit_count - 1);
            }
            // A submarine or sea animal takes its depth (`crate::submerged_depth`).
            if crate::submerged::submerged(self.class_of(&unit).unit_class) {
                self.settle_submerged(self.unit_count - 1, unit.z);
            }
        }
        // Ships and helicopters bob from the drawn phase (`crate::hull`, `crate::flight`); every
        // other unit keeps it unread, as the original's `+0x220`, which its saved game writes
        // (`EEComplexUnit::Save` 005e6c29, step 5's third word).
        if let Some(phase) = bob_phase {
            self.unit_mut(self.unit_count - 1).attitude.bob_phase = phase;
        }
        self.join_placed(self.unit_count - 1, &unit, at.is_some());
        self.sight(self.unit_count - 1, true);
        if self.scripted(self.unit_count - 1) {
            let first = self.initial_action(&unit);
            self.units[crate::map::index(self.unit_count - 1)].action = first;
            // A unit starts standing (`u+0x264 = 3` with its first Idle; every unit of the
            // original's tick-0 dumps stands, neoee-6).
            self.units[crate::map::index(self.unit_count - 1)].physics =
                crate::behavior::Physics::Stand;
        }
        // A complex unit made in play then enters Idle, whose draws pick its idle animation
        // (`InitializeUnit` 0062113b, which every class's calls); a simple one has none.
        // That entry calls the owner's slot 50 as every Idle's does (0061ad41, with no condition),
        // so a computer player lists a citizen or fishing boat as it is made
        // (`OnUnitCreated_0043f7cd` to `OnUnitCreated_0048b344`), in making order and before the
        // tick's end adds it to the player. Listed only at a later idle, one trained at tick 582
        // missed the assignment at 601 and stood ten seconds longer than NeoEE's (lan14).
        if made && self.made_complex(class) {
            self.initialize_animation(self.unit_count - 1);
            self.gatherers_gained(self.unit_count - 1);
        }
        // A carrier then moves what stands on its tile off it (`crate::eviction`).
        if made {
            self.carrier_gained(self.unit_count - 1);
        }
        // Its class's first unit loads the class's graphic (`EEUnit::RequestClassMedia_00616bf5`
        // to `UnitClassAddMediaReference_00627d0f`), which settles the frame map of any shared
        // model file no graphic loaded before (`crate::models::Table::record_load`).
        self.reference_class(owner, class);
        assert!(self.units[crate::map::index(self.unit_count - 1)].alive);
        assert_eq!(unit.held, at.is_none());
        Ok(unit.id)
    }

    /// What a unit set down on the map joins, in the order `spawn_as` gave it: the active list
    /// and the herds, the sector queue, its owner's resource centers and gatherer lists.
    fn join_placed(&mut self, index: u32, unit: &Unit, placed: bool) {
        assert!(index < self.unit_count, "the unit was just made");
        assert_eq!(unit.held, !placed);
        // A unit placed on the map joins the active list at the next tick's start; one held
        // off it does not (`notes/units.md` 2). One made during a tick waits for the tick's end,
        // where its owner adds it (`crate::active`).
        if placed && !self.defer_add(index) {
            // Added now, it counts toward keeping its player in (`crate::keep_alive`).
            self.keeper_added(index);
            if self.joins_when_placed(index) {
                self.request_join(index);
            }
            // An animal placed in play waits to join a herd (`crate::births`).
            self.queue_herd_join(index);
            // `EEPlayer::OnUnitGained` 00555ce7 queues the sectors under a blocking unit, at
            // once for a gate (`crate::subsectors`).
            let gate = self.class_of(unit).unit_class == crate::behavior::gates::GATE_CLASS;
            self.queue_sub_sectors(index, gate);
            // A computer player's `OnUnitGained` (004306ed) offers it to its resource centers.
            self.centers_gained(index);
            // A computer player's mobile fighter joins its personnel (its slot 48, 0043f702 →
            // `FUN_00471f29`); one made in a tick joins at the tick's end (`crate::active`).
            self.personnel_gained(index);
            // And a citizen or fishing boat joins its gatherer list 0 (`OnUnitCreated_0048b344`).
            self.gatherers_gained(index);
        } else if !placed && !self.defer_add(index) {
            // One made off the map (an airplane inside its Airport) has slot 48 too.
            self.keeper_added(index);
            self.personnel_gained(index);
        }
    }

    /// The ground made ready for `unit`, just made: levelled under a building, an Airport's
    /// runway too (`crate::runway_ground`). Returns the height and the yaw it takes.
    ///
    /// Not while a random map is generated (`levels` false): `FlattenGroundUnderBuilding_0061d80b`
    /// returns at once while the game has no map (`DAT_009183bc`, `EEWorld+0xbc`), and the
    /// generated map becomes the game's only once it is whole (`EEWorld::SetMap_0053229a` from
    /// `EEWorld::SetUpGame_0052e7c8`, after `CreateGame_0052599b` ran
    /// `GenerateRandomMapWithRetries_0066d402`, whose `PlaceStartingUnitsAndWalls_0066b921` makes
    /// the starting units). So a starting Town Center stands a thousandth above the ground at its
    /// centre, and the ground under it keeps its slopes.
    fn prepare_ground(&mut self, unit: &Unit, levels: bool) -> (f32, f32) {
        let center = (unit.x, unit.y);
        if !levels {
            let building = is_building(&self.rules.classes[usize::from(unit.class)]);
            let lift = if building && unit.class != CAMERA { PLACED_LIFT } else { 0.0 };
            return (unit.z + lift, unit.yaw);
        }
        self.hold_tilts(unit.class, center);
        let level = self.flatten_under(unit.class, center);
        let z = self.settled_height(unit, level).unwrap_or(unit.z);
        let layout = self.level_runway(unit.class, center);
        let yaw = layout.map_or(unit.yaw, crate::behavior::airports::layout_yaw);
        assert!(z.is_finite(), "a height");
        assert!(yaw.is_finite(), "a facing");
        (z, yaw)
    }

    /// The leaning units standing near a building of `class` about to level the ground round
    /// `center` keep the tilt they have: the levelling writes the mesh's vertices alone
    /// (`GETerrainMesh::SetZ` from 0061d80b and 0061f0de; only the editor's elevation tools
    /// send units to `AlignToGround_005ee7d7`, 00517f1d from 00518090 and 00518cb8), so their
    /// transformations, and their heights, wait for their next step.
    pub(crate) fn hold_tilts(&mut self, class: u16, center: (f32, f32)) {
        let kind = self.rules.classes[usize::from(class)];
        if !levels_ground(class, kind.unit_class, kind.tile_size) {
            return;
        }
        // An airport's strip reaches four footprints from its anchor (`crate::runway_ground`);
        // a tilt is sampled within a tile of its unit.
        #[allow(clippy::cast_precision_loss, reason = "a footprint's tiles")]
        let reach = (4 * kind.tile_size.clamp(1, 16) + 2) as f32;
        for at in 0..self.units().len() {
            let unit = self.units[at];
            let near = (unit.x - center.0).abs() <= reach && (unit.y - center.1).abs() <= reach;
            // Id 0 is a unit like any other: nature's first, often an animal.
            if unit.held || unit.held_tilt.is_some() || !near {
                continue;
            }
            if crate::models::leans(self.class_of(&unit)) != (false, false) {
                self.units[at].held_tilt = Some(self.land_tilt(&unit));
            }
        }
        assert!(reach >= 6.0, "past the footprint and the samples");
        assert!(kind.present, "a class the caller checked");
    }

    /// Levels the ground under a building of `class` about to stand centred at `center`, as
    /// `EEUnitClass::CreateUnit` does before it builds the unit (`notes/world.md` 5.1): only
    /// buildings at least two tiles wide, and not the farm, the volcano or the granaries.
    /// Returns the level the ground was brought to, if it was.
    pub(crate) fn flatten_under(&mut self, class: u16, center: (f32, f32)) -> Option<f32> {
        let kind = self.rules.classes[usize::from(class)];
        assert!(kind.present, "a class the caller checked");
        let size = kind.tile_size.clamp(1, 16);
        if !levels_ground(class, kind.unit_class, kind.tile_size) {
            return None;
        }
        let (x, y) = footprint_corner(center, size);
        let corner = |v: u32| i32::try_from(v).expect("a tile under 512");
        let (low, high) = ((corner(x), corner(y)), (corner(x + size), corner(y + size)));
        self.keep_farm_grounds(low, high);
        let level = self.map.flatten(x, y, size);
        self.settle_farm_grounds();
        assert!(level.is_none_or(|h| h >= 0.0), "a dry level");
        let corner = self.map.vertex_height(x, y);
        assert!(
            level.is_none() || corner.is_some_and(|h| h < 0.0 || Some(h) == level),
            "the footprint's corner is under water or levelled"
        );
        assert!(size >= 2 && kind.unit_class > 0, "only wide buildings level");
        level
    }

    /// The height a building of `class` placed at `center` stands at, its ground levelled to
    /// `level` or left (`FlattenGroundUnderBuilding_0061d80b`'s height and the class's slots 12
    /// and 13, `EEUCBuilding::CreateUnitAtTile` 00600d6c and `CreateUnit` 00600d11): the level
    /// and a hundredth; for the granaries the mean height of their footprint's vertices and a
    /// hundredth; for a building one tile wide the height of its tile's low vertex; for the Farm
    /// and the Volcano their place's and a thousandth. A foundation is made by its low tile
    /// (`CreateBuildingFoundation_0062ef8a` → slot 12), so a Farm's place is that tile's middle
    /// (00600dde), not its own. `None` for everything that is no building,
    /// and the camera object, which stand on their place's height.
    fn settled_height(&self, unit: &Unit, level: Option<f32>) -> Option<f32> {
        let (class, center) = (unit.class, (unit.x, unit.y));
        let kind = &self.rules.classes[usize::from(class)];
        assert!(kind.present, "a class the caller checked");
        if let Some(level) = level {
            return Some(level + BUILDING_LIFT);
        }
        let size = kind.tile_size.clamp(1, 16);
        let (x, y) = footprint_corner(center, size);
        if GRANARIES.contains(&class) {
            let height = self.mean_height((x, y), size) + f64::from(BUILDING_LIFT);
            assert!(height.is_finite(), "a mean of heights");
            #[allow(clippy::cast_possible_truncation, reason = "stored once, as fstp does")]
            return Some(height as f32);
        }
        if !is_building(kind) || class == CAMERA {
            return None;
        }
        if UNFLATTENED.contains(&class) {
            #[allow(clippy::cast_precision_loss, reason = "a tile under 512, as fild loads it")]
            let low = (x as f32 + 0.5, y as f32 + 0.5);
            let place = if unit.foundation { low } else { center };
            return self.map.height_at(place.0, place.1).map(|height| height + PLACED_LIFT);
        }
        let low = self.map.vertex_height(x, y).filter(|_| kind.tile_size == 1);
        assert!(low.is_none_or(f32::is_finite), "a height");
        low
    }

    /// The mean height of the `(size + 1)²` vertices from `corner`, a column at a time, as
    /// 0061d80b sums them on the stack; those off the grid are left out.
    fn mean_height(&self, corner: (u32, u32), size: u32) -> f64 {
        assert!((1..=16).contains(&size), "a bounded footprint");
        let (mut sum, mut count) = (0.0f64, 0u32);
        for x in corner.0..=corner.0 + size {
            for y in corner.1..=corner.1 + size {
                if let Some(height) = self.map.vertex_height(x, y) {
                    sum += f64::from(height);
                    count += 1;
                }
            }
        }
        assert!(count <= (size + 1) * (size + 1), "the footprint's vertices");
        sum / f64::from(count.max(1))
    }

    /// Adds a unit the scenario keeps off the map (garrisoned, carried, or in an airport) with
    /// its scenario id: see [`Unit::held`]. Getting it onto the map waits for garrisons.
    pub fn spawn_held(
        &mut self,
        owner: u8,
        class: u16,
        hit_points: Option<u32>,
        id: u32,
    ) -> Result<u32, SpawnError> {
        if id >> 24 != u32::from(owner) || id & SERIAL_MAX >= SERIAL_MAX {
            return Err(SpawnError::BadId);
        }
        let spawned =
            self.spawn_as(owner, class, None, hit_points, (Some((id, None)), true, false, true))?;
        assert_eq!(spawned, id);
        assert!(self.unit(id).is_some_and(|u| u.held));
        Ok(spawned)
    }

    /// Lays a foundation of `class` for `owner` centred at `(x, y)` with one hit point, as
    /// [`World::spawn`] places a unit but unfinished: the original clears the finished byte
    /// (`+0x340`) before the queued add reaches `EEPlayer::AddUnit`, so no tech is researched.
    pub(crate) fn spawn_foundation(
        &mut self,
        owner: u8,
        class: u16,
        (x, y): (f32, f32),
    ) -> Result<u32, SpawnError> {
        let site = self.spawn_as(owner, class, Some((x, y)), Some(1), (None, false, true, true))?;
        let index = self.index_of(site).expect("just spawned");
        // Every caller in play pays for the site as it is laid but for a Farm's.
        self.units[crate::map::index(index)].unpaid = class == FARM;
        // An Airport's pieces are laid with it, each at one hit point (`crate::runway_pieces`).
        self.place_runway_pieces(index, true, true);
        assert!(self.units[crate::map::index(index)].foundation, "laid unfinished");
        assert_eq!(self.units[crate::map::index(index)].hit_points, 1, "a site starts at one");
        assert_eq!(site >> 24, u32::from(owner), "the owner's site");
        Ok(site)
    }

    /// `EEPlayer::AddUnit` (005549d1, the call at 00554a5c): a unit added finished has the tech
    /// tree's slot 4 (`EETechTree::ResearchTech` 005bc4b6) research its class's tech: once per
    /// tech, with its research event, and a counting tech counts toward the next epoch
    /// ([`World::complete_research`]). Reset (005ecd26) marks every new unit finished, so units
    /// made in play, placed by a scenario or a trigger, or converted all research it.
    fn research_added(&mut self, index: u32, finished: bool) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        // First the class's tech node is marked available, finished or not (00554a3b).
        self.mark_class_tech_node(unit.owner, unit.class);
        if !finished {
            return;
        }
        assert!(unit.alive && !unit.foundation, "a finished unit");
        self.research_class_tech(unit.owner, &unit);
    }

    /// `EEPlayer::AddUnit` (005549d1) for unit `index` at the tick's end
    /// ([`World::list_pending`]): when its finished byte (`+0x340`) is set, its owner's tree
    /// researches its class's tech through slot 4. The original's test is the byte alone, so
    /// a unit killed since it was made researches too.
    pub(crate) fn research_added_at_end(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        // First the class's tech node is marked available, a foundation's too (00554a3b).
        self.mark_class_tech_node(unit.owner, unit.class);
        if unit.foundation {
            return;
        }
        assert!(self.player(unit.owner).is_some(), "a unit of a player in the game");
        self.research_class_tech(unit.owner, &unit);
    }

    /// A unit built anew in its slot (`crate::rebuilt`: an owner change, a garrison's or a
    /// tech's upgrade) is added as a new unit, whose `EEPlayer::AddUnit` (005549d1) researches
    /// its class's tech when it is finished: at the tick's end while one runs, for which
    /// [`World::rebuild_as_new`] has queued it, else at once. Asked after that rebuild, and
    /// queues nothing itself: a second entry would count the tech toward the next epoch twice
    /// (NeoEE, mixed game 5013, tick 2087). Returns whether it waits.
    pub(crate) fn research_when_added(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let waits = self.research_waits(index);
        if !waits {
            self.research_added_at_end(index);
        }
        assert!(waits || self.added_research_done(index), "researched at once");
        waits
    }

    /// Whether unit `index` needs no class-tech research: a foundation, a class with no tech,
    /// or its owner has the tech.
    fn added_research_done(&self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let tech_id = self.kind(unit.owner, unit.class).tech_id;
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return true;
        };
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        assert!(index < self.unit_count, "a unit in the table");
        unit.foundation
            || self.researched(unit.owner, position)
            || !self.slot_six_takes(unit.owner, position)
    }

    /// The tech tree's slot 4 (`EETechTree::ResearchTech` 005bc4b6) on `player`'s tree with the
    /// tech of `unit`'s class (class `+0x4e0`, the unit owner's class object): researched once,
    /// with its event. A counting tech counts toward the next epoch every time, because
    /// `ResearchTech` counts when the node answers 2 (researched before, 005bc4f4) as when it
    /// answers 0, so a second Barracks counts as the first did. The node's slot 6
    /// (`MarkResearched` 005bf335) refuses a disabled tech, one of kind 3 or 5 and one whose
    /// node is not available (`+6`) in this tree. Returns whether it was researched now.
    pub(crate) fn research_class_tech(&mut self, player: u8, unit: &Unit) -> bool {
        let tech_id = self.kind(unit.owner, unit.class).tech_id;
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return false;
        };
        let position = u16::try_from(position).expect("under TECH_COUNT_MAX");
        assert!(usize::from(position) < self.rules.techs.len(), "a tech of the rules");
        // In the node's order: a tree that does not take the tech (disabled, or kind 3 or 5)
        // answers 9 before it looks whether the tech is researched, so nothing counts again.
        if !self.slot_six_takes(player, position) {
            return false;
        }
        if self.researched(player, position) {
            self.count_researched_again(player, position);
            return false;
        }
        // A node that is shut (an ally's builder finishing what its own player may not build).
        if !self.tech_nodes[usize::from(player)].available(position) {
            return false;
        }
        self.complete_research(player, position);
        assert!(self.researched(player, position), "the class's tech is researched");
        true
    }

    /// The completion inside `EEUGBuildRepair::BuildingRepaired` (0060bd19, `notes/citizens.md`
    /// 5.4), for a site at full health whose finished byte (`+0x340`) is still clear, built by
    /// a unit of `builder_owner`: in the original's order, the builder's owner's tree
    /// researches the site's class tech (the vtable call at 0060bd47, before anything else; so
    /// a building raised by citizens counts toward the next epoch as one placed finished
    /// does), the debug log `LogUnitButtonsWarning_0055cd08` (nothing to port), then
    /// `SetConstructionFinished_005eff65(1, 1, 1)`: the finished byte, and the owner's
    /// `OnUnitGained` (00555ce7), of which the port keeps the sectors queued under it; then the
    /// builder's owner's computer callback (`AIOnBuildingSiteFinished_00498017`: walls and
    /// gates, [`World::wall_site_finished`]). The local player's made sound (the edge plays it,
    /// `app::game_sounds`), and the interface flag are not simulation state here. Returns whether
    /// the site was finished now.
    pub(crate) fn finish_construction(&mut self, site_index: u32, builder_owner: u8) -> bool {
        let site = self.units[crate::map::index(site_index)];
        let maximum = self.kind(site.owner, site.class).hit_points;
        if !site.foundation || site.hit_points < maximum {
            return false;
        }
        assert!(site.alive, "a standing site");
        if self.player(builder_owner).is_some() {
            self.research_class_tech(builder_owner, &site);
        }
        // `SetConstructionFinished_005eff65(1, 1, 1)`: a building's footprint sight is taken
        // up, the finished byte set, and its finished sight laid down (`crate::sight`).
        let building = is_building(self.class_of(&site));
        if building {
            self.sight(site_index, false);
        }
        self.units[crate::map::index(site_index)].foundation = false;
        self.units[crate::map::index(site_index)].unpaid = false;
        self.sight(site_index, true);
        self.gain_queues_sectors(site_index);
        // `OnUnitGained` registers a wonder first (`RegisterGainedUnit_0055542d`), then pushes
        // the units on the footprint off it (`crate::eviction`), takes a
        // finished wall off its owner's repair sites (00559fa6), and a
        // computer player's offers the building to its resource centers (004306ed).
        self.register_wonder(site_index);
        self.evict_from_footprint(site_index);
        self.drop_repair_site(site_index);
        // Then it joins its owner's towns, which resync their patrol points
        // (`AddBuildingToTowns_00554f11`, `crate::town_patrols`).
        self.town_gained(site_index);
        self.centers_gained(site_index);
        // It counts toward keeping its owner in (`crate::keep_alive`).
        self.keeper_gained(site_index);
        // A granary finished for a player sends its replant (`SetConstructionFinished_005eff65`,
        // `crate::local_input`).
        if GRANARIES.contains(&site.class) && self.player(site.owner).is_some() {
            self.post_replant(site.id);
        }
        // Then the parts chained after it: an Airport's runway pieces (`crate::runway_pieces`).
        self.finish_parts(site_index);
        // Then the builder's owner's computer player hears of it: its wall manager pairs a town
        // or gates a finished line (`AIOnBuildingSiteFinished` 00498017,
        // `crate::computer::walls`).
        self.wall_site_finished(builder_owner, site_index);
        assert!(!self.units[crate::map::index(site_index)].foundation, "finished");
        true
    }

    /// The unit with `id`, alive or dead, found through the id table (`crate::lookup`).
    pub fn unit(&self, id: u32) -> Option<&Unit> {
        let found = self.index_of(id).map(|index| &self.units[crate::map::index(index)]);
        assert!(found.is_none_or(|u| u.id == id));
        assert!(found.is_none_or(|u| crate::map::index(u32::from(u.owner)) < PLAYER_COUNT_MAX));
        found
    }

    /// Whether the unit of id 0, nature's first, is there and a complex one: what a saved word of
    /// 0 names where the original looks it up and casts it (005e6024).
    pub(crate) fn first_unit_complex(&self) -> bool {
        let first = self.unit(0).filter(|unit| !unit.deleted);
        assert!(first.is_none_or(|unit| unit.owner == 0), "nature's");
        assert!(first.is_none_or(|unit| unit.id == 0), "the first");
        first.is_some_and(|unit| is_complex(self.class_of(unit), unit.class))
    }

    pub fn units(&self) -> &[Unit] {
        &self.units[..crate::map::index(self.unit_count)]
    }

    /// A command from `player` to move its unit `unit` to `goal`; ignored when the unit isn't
    /// the player's or is dead (a command can arrive after its unit died).
    /// Sets the pace of `player`'s unit `unit` (0 for its own speed); ignored for another's.
    pub(crate) fn set_pace(&mut self, player: u8, unit: u32, pace: u16) {
        let Some(index) = self.reached(player, unit) else { return };
        let unit = &mut self.units[crate::map::index(index)];
        assert_eq!(unit.owner, player, "a player paces its own units");
        unit.pace = pace;
        assert!(unit.pace == pace);
    }

    pub(crate) fn order_move(&mut self, player: u8, unit: u32, goal: (u16, u16)) {
        self.order_move_queued(player, unit, goal, false);
    }

    /// A move at a pace (`Action::MoveAt`): the move, then the pace.
    pub(crate) fn order_move_at(&mut self, player: u8, unit: u32, goal: (u16, u16), pace: u16) {
        self.order_move(player, unit, goal);
        self.set_pace(player, unit, pace);
    }

    /// Whether `player`'s unit `unit` is scripted and has a goal, behind which a shift-queued
    /// order is appended (the head `+0x1f0` that `DispatchGoal` tests).
    pub(crate) fn heads_goal(&self, player: u8, unit: u32) -> bool {
        let Some(index) = self.reached(player, unit) else { return false };
        let found = &self.units[crate::map::index(index)];
        let heads = found.action != 0 && found.goal.is_some();
        assert!(found.owner == player, "the player's own unit");
        heads
    }

    /// As [`World::order_move`]; with `queued`, a scripted unit with a goal appends the move
    /// behind it (`IssueMoveGoals_005db641` with the flag `+0xb5`).
    pub(crate) fn order_move_queued(
        &mut self,
        player: u8,
        unit: u32,
        goal: (u16, u16),
        queued: bool,
    ) {
        self.order_move_to(player, unit, (goal, crate::behavior::Point::Centre), queued);
    }

    /// As [`World::order_move_queued`], to a point of the tile.
    pub(crate) fn order_move_to(
        &mut self,
        player: u8,
        unit: u32,
        (goal, point): ((u16, u16), crate::behavior::Point),
        queued: bool,
    ) {
        let side = self.map.side();
        let Some(index) = self.owned(player, unit) else { return };
        if u32::from(goal.0) >= side || u32::from(goal.1) >= side {
            return;
        }
        // `EEMPathTo` empties the members' build queues first (`FUN_005dd27c`).
        self.clear_builds(index);
        if self.units[crate::map::index(index)].action != 0 {
            // A player's move order (`EEMPathTo`): the goal replaces the queue; PrepareToMove.
            let facing = crate::behavior::Facing::NONE;
            let target = crate::behavior::Target::Location { x: goal.0, y: goal.1, point, facing };
            let order = crate::behavior::Goal { target, player: true, attempts: 0 };
            if self.give_order(index, order, queued) {
                self.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
            }
            return;
        }
        let unit = &mut self.units[crate::map::index(index)];
        unit.order = Order::Move { goal };
        unit.waypoint_count = 0;
        assert!(unit.alive);
        assert!(u32::from(goal.0) < side && u32::from(goal.1) < side);
    }

    /// A command from `player` for its unit `unit` to attack `target`; ignored unless the
    /// unit is the player's and both are alive. A unit sent at itself takes the goal as any
    /// other does (`EEMAttackUnit::Execute` 004b3958 and 005dd463 compare the two nowhere).
    pub(crate) fn order_attack(&mut self, player: u8, unit: u32, target: u32) {
        self.order_attack_as(player, (unit, target), (false, false));
    }

    /// As [`World::order_attack`] for a member of a group, whose goal is a copy of the group's
    /// ([`World::attack_goal_copied`]); with `queued`, appended behind a scripted unit's goal.
    pub(crate) fn order_attack_queued(&mut self, player: u8, unit: u32, target: u32, queued: bool) {
        self.order_attack_as(player, (unit, target), (queued, true));
    }

    /// An attack order whose goal is made for the unit itself or, `copied`, is its group's.
    fn order_attack_as(
        &mut self,
        player: u8,
        (unit, target): (u32, u32),
        (queued, copied): (bool, bool),
    ) {
        assert!(copied || !queued, "only a group's order is queued");
        let Some(index) = self.reached(player, unit) else { return };
        let target_stands = self.index_of(target).is_some_and(|at| self.stands_or_was_part(at));
        if !target_stands {
            return;
        }
        if self.units[crate::map::index(index)].action != 0 {
            // A player's attack order (`EEMAttackUnit`): the goal replaces the queue, and the
            // unit starts in InitialAttackState (`notes/actions.md` 5.1).
            let tile = self.attack_tile(self.unit(target).expect("found above"));
            let target = crate::behavior::Target::Unit { id: target, tile };
            let order = crate::behavior::Goal { target, player: true, attempts: 0 };
            let heads = if copied {
                self.give_copied_order(index, order, queued)
            } else {
                self.give_order(index, order, queued)
            };
            if !heads {
                return;
            }
            self.enter(index, self.attack_start(index));
            return;
        }
        if unit == target {
            return;
        }
        let unit = &mut self.units[crate::map::index(index)];
        unit.order = Order::Attack { target };
        unit.waypoint_count = 0;
        assert!(unit.alive);
        assert_ne!(unit.id, target, "an unscripted unit never attacks itself");
    }

    /// The action an attack order starts the unit at `index` in: a priest goes straight to
    /// converting (`FUN_005dd463`, `notes/actions.md` 5.1; 00459ca3 for a computer player's).
    pub(crate) fn attack_start(&self, index: u32) -> u16 {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.action != 0, "a scripted unit");
        let convert = crate::behavior::priest::CONVERT_ENEMY_UNIT;
        let converts = self.class_of(&unit).conversion_chance > 0.0
            && self.table(&unit).is_some_and(|t| t.action(convert).is_some());
        let first = if converts { convert } else { crate::behavior::action::INITIAL_ATTACK_STATE };
        assert!(first != 0, "a real action");
        first
    }

    /// A command from `player` for its unit `unit` to gather from `target`; ignored unless the
    /// unit is the player's and alive, its class can gather that resource or it is a citizen
    /// sent out of its zone, and the resource has something left (a felled tree or a dead
    /// animal still does).
    #[cfg(test)]
    pub(crate) fn order_gather(&mut self, player: u8, unit: u32, target: u32) {
        self.order_gather_queued(player, unit, target, false);
    }

    /// As [`World::order_gather`]; with `queued`, appended behind a scripted unit's goal.
    pub(crate) fn order_gather_queued(&mut self, player: u8, unit: u32, target: u32, queued: bool) {
        let Some(index) = self.owned(player, unit) else { return };
        let Some(resource) = self.unit(target).copied().filter(|r| r.amount > 0 && !r.held) else {
            return;
        };
        let member = self.units[crate::map::index(index)];
        let gatherer = *self.class_of(&member);
        // `DispatchGoal`'s gather (0xfa4) never asks whether the class can gather the resource:
        // a citizen sent to fish, or a fishing boat to gold, that shares no zone with it walks
        // as near as it can.
        let sent = matches!(gatherer.unit_class, CITIZEN_CLASS | FISHING_BOAT_CLASS);
        if sent && member.action != 0 && self.gather_outside_zone(index, &resource, queued) {
            return;
        }
        let kind = self.resource_type_of(&resource);
        let Some(slot) = gather_slot((self.class_of(&resource), resource.class), kind, &gatherer)
        else {
            return;
        };
        assert!(slot < GATHER_SLOTS);
        if member.action != 0 {
            if !sent && self.gather_outside_zone(index, &resource, queued) {
                return;
            }
            // `EEMGatherResource`: a gather goal on the resource; MoveToWaitingArea first.
            let mode = crate::behavior::Mode::Resource;
            let target =
                crate::behavior::Target::Gather { resource: Some(target), storage: None, mode };
            let order = crate::behavior::Goal { target, player: true, attempts: 0 };
            if self.give_order(index, order, queued) {
                self.enter(index, crate::behavior::citizen::MOVE_TO_WAITING_AREA);
            }
        }
    }

    /// A command from `player` for its building `building` to train a unit of `class`; ignored
    /// unless the class has a tech that makes it, the building is one of that tech's producers,
    /// its queue has room, and the player can pay, which happens now (`FUN_005e8908`).
    /// What `player` pays to make `class` by `tech`: the tech's `costs` times a wonder's epoch
    /// factor and the game variant's factor for its bonus set, less the class's cost cut
    /// (civilization slot 23), `trunc((1 − cut) × cost × wonder × variant + 0.0001)` as the
    /// price is figured (`EETechTreeNode::GetCost`, `notes/economy.md` 4.4 and 7).
    pub fn price(
        &self,
        player: u8,
        class: u16,
        tech: &crate::techs::Tech,
    ) -> [i32; crate::world::STOCKPILE_SLOTS] {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        self.price_at(player, class, tech, None)
    }

    /// [`World::price`] at `producer`, an object of the tech's producer list or none: the
    /// record's costs at that producer ([`crate::techs::Tech::costs_at`]) are the base, as
    /// `GetCost` (005be8b4) takes them.
    pub fn price_at(
        &self,
        player: u8,
        class: u16,
        tech: &crate::techs::Tech,
        producer: Option<u16>,
    ) -> [i32; crate::world::STOCKPILE_SLOTS] {
        let made = self.class_price(player, (class, producer), tech);
        let base = tech.costs_at(producer);
        assert!(
            self.variant_class_factor(class) * self.wonder_factor(player, tech) > 1.0
                || made.iter().zip(&base).all(|(m, c)| m <= c),
            "a cut never raises a price"
        );
        made
    }

    /// `GetCost` with the factor 1.0: the wonder's factor and then the variant's, each stored as
    /// a float (005be96e, 005be9c9), and the class's factor (`1 − cut`, `stats+0x90`) joins the
    /// unrounded tail ([`crate::variant::class_cost`]).
    fn class_price(
        &self,
        player: u8,
        (class, producer): (u16, Option<u16>),
        tech: &crate::techs::Tech,
    ) -> [i32; crate::world::STOCKPILE_SLOTS] {
        let cut = 1.0 - self.kind(player, class).cost_cut;
        let factor = self.variant_class_factor(class) * self.wonder_factor(player, tech);
        let made = tech.costs_at(producer).map(|c| crate::variant::class_cost(c, cut, factor));
        assert!((0.0..=1.0).contains(&cut), "a share of the price");
        assert!(factor.is_finite(), "a price factor");
        made
    }

    /// A command from `player` for its building `building` to drop one item of tech `tech_id`
    /// (`EEMRemoveTechnology::Execute` 004bbbb1): the first queued copy behind the item in
    /// production (`FUN_005ef738`), else the item in production (`FUN_005ef6a7`), its full
    /// price, recomputed now, given back. Ignored when nothing queued matches. A Citizen's tech
    /// and a Female Citizen's are one here (`EEIsSameResearch` 0062c665), so a click on the
    /// Citizen's button drops the Female Citizen the one in production became.
    pub(crate) fn order_dequeue(&mut self, player: u8, building: u32, tech_id: i32) {
        let Some(index) = self.owned(player, building) else { return };
        let Ok(position) = self.rules.techs.binary_search_by_key(&tech_id, |t| t.id) else {
            return;
        };
        let tech = self.rules.techs[position];
        let matches = |item: &Item| match *item {
            Item::Unit(class) => {
                let citizen = |object: i32| CITIZENS.map(i32::from).contains(&object);
                tech.object == i32::from(class) || citizen(tech.object) && citizen(i32::from(class))
            }
            Item::Research(at) => usize::from(at) == position,
            Item::Empty => false,
        };
        let queued = self.queue(&self.units[crate::map::index(index)]);
        // The item in production is apart from those waiting (`+0x25c`, `+0x4c`) and is asked
        // last; a front item not begun yet is the first of those waiting.
        let begun = self.units[crate::map::index(index)].production_milliseconds != 0;
        let Some(at) = (usize::from(begun)..queued.len())
            .find(|i| matches(&queued[*i]))
            .or_else(|| queued.first().filter(|i| matches(i)).map(|_| 0))
        else {
            return;
        };
        assert!(matches(&queued[at]), "the item dropped is the tech's");
        assert!(at < queued.len(), "an item that was queued");
        assert!(position < self.rules.techs.len(), "a tech of the rules");
        let length = queued.len();
        // At the building's own price (`GetCost` with its object, 005be8b4).
        let producer = Some(self.units[crate::map::index(index)].class);
        let refund = match queued[at] {
            Item::Unit(class) => {
                // The price of what was queued, by its own tech's node.
                let own = crate::techs::find(self.rules.techs, self.kind(player, class).tech_id);
                let own = own.filter(|t| t.object == i32::from(class)).copied();
                self.price_at(player, class, &own.unwrap_or(tech), producer)
            }
            _ => self.research_price_at(player, &tech, producer),
        };
        // Each amount passes the player's cost hook, as paying did (`RefundCost` 005546f5).
        let refund = self.adjusted(player, &refund);
        let taken = self.queue_remove(index, at);
        if at == 0 {
            self.units[crate::map::index(index)].production_milliseconds = 0;
        }
        if let Item::Research(position) = taken {
            self.research_reopened(player, position);
        }
        self.give_back(player, &refund);
        assert_eq!(
            usize::from(self.units[crate::map::index(index)].queue_length),
            length - 1,
            "one fewer"
        );
    }

    /// A dying building's production queue cleared (`ClearProductionQueue` 005e94c1, from
    /// `EEComplexUnit::Kill` 005ed43f; `notes/economy.md` 4.4): every waiting item is refunded
    /// at its full price, recomputed now, and the item in production (one whose countdown has
    /// started, the original's `+0x25c`) is lost with the building. Every research in it, the
    /// one in production too, may be queued again: the port's derived rule (`order_research`),
    /// but for one another building works on (`World::research_reopened`).
    pub(crate) fn clear_production_queue(&mut self, index: u32) {
        let building = self.units[crate::map::index(index)];
        self.refund_waiting(index, building.class);
        while self.units[crate::map::index(index)].queue_length > 0 {
            if let Item::Research(position) = self.queue_remove(index, 0) {
                self.research_reopened(building.owner, position);
            }
        }
        self.units[crate::map::index(index)].production_milliseconds = 0;
        assert_eq!(self.units[crate::map::index(index)].queue_length, 0, "emptied");
    }

    /// What [`World::clear_production_queue`] gives back for the items waiting in building
    /// `index`'s queue, last first, at the prices its class `class` asks; the queue stays. A
    /// building rebuilt as another class keeps its queue while the old one's kill refunds it
    /// (`World::rebuilt_old_refunds`). Returns how many it refunded.
    pub(crate) fn refund_waiting(&mut self, index: u32, class: u16) -> usize {
        let building = Unit { class, ..self.units[crate::map::index(index)] };
        let length = usize::from(building.queue_length);
        let started = usize::from(building.production_milliseconds != 0 && length > 0);
        let player = building.owner;
        for at in (started..length).rev() {
            let item = self.queue(&self.units[crate::map::index(index)])[at];
            let refund = match item {
                Item::Unit(class) => {
                    let tech_id = self.kind(player, class).tech_id;
                    crate::techs::find(self.rules.techs, tech_id)
                        .map(|tech| self.price_at(player, class, tech, Some(building.class)))
                }
                Item::Research(at) => self
                    .rules
                    .techs
                    .get(usize::from(at))
                    .map(|t| self.research_price_at(player, t, Some(building.class))),
                Item::Empty => None,
            };
            let refund = refund.unwrap_or([0; crate::world::STOCKPILE_SLOTS]);
            let refund = self.adjusted(player, &refund);
            self.give_back(player, &refund);
        }
        assert!(started <= length, "the item in production is one of the queue");
        assert!(length <= QUEUE_MAX, "a bounded queue");
        length - started
    }

    /// A command from `player` to delete its unit `unit` (`EEMKillUnit::Execute` 004b7ed0): the
    /// unit dies at once; an unfinished building whose price was paid (a farm not yet worked
    /// on was not) and that is not a granary (`IsRefundableFoundation_004b7e84`) first gives
    /// back `DELETE_REFUND` of its price, recomputed now: `EEPlayer::RefundCost` (005546f5)
    /// asks the class's tech node for its price (slot 3) at the deletion, the unit keeping no
    /// record of what was paid.
    /// A unit held from deletion (its byte `+0x334` at 0, `crate::deletion`) is not deleted,
    /// nor a player's last finished unit that trains Citizens (`FUN_005ec2c3`: a finished
    /// producer, `+0x340`, while `+0xb18` is 1). A deleted unit counts as lost, as a kill with its
    /// first flag does (`EEComplexUnit::Kill` 005ed43f, rows 1 and 4, and its kind's row lowered).
    pub(crate) fn order_delete(&mut self, player: u8, unit: u32) {
        let Some(index) = self.owned(player, unit) else {
            // A patrol point is no unit of the port's table (`crate::reserved_ids`).
            self.kill_patrol_point(player, unit);
            return;
        };
        let found = self.units[crate::map::index(index)];
        // One that stands with no hit points is passed over (004b7ed0 asks for more than 0).
        if found.undeletable || found.spent() {
            return;
        }
        let last = !found.foundation
            && self.trains_citizens(found.class)
            && self.citizen_producers(player) == 1;
        if last {
            return;
        }
        // `IsRefundableFoundation_004b7e84` reads the paid byte.
        let paid = !found.unpaid;
        if found.foundation && paid && !GRANARIES.contains(&found.class) {
            assert!(found.foundation, "only an unfinished building gives back");
            let kind = self.kind(player, found.class);
            if let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) {
                let back = self.price(player, found.class, tech).map(delete_refund);
                self.give_back(player, &back);
            }
        }
        self.units[crate::map::index(index)].hit_points = 0;
        self.kill(index);
        assert!(!self.units[crate::map::index(index)].alive, "deleted");
        assert!(found.owner == player, "a player deletes its own");
    }

    /// Kills the living unit `id` as a stranded one (`EEPlayer::KillStrandedUnits` 00557585,
    /// `crate::original`): no body is left and no statistic counts it (unit slot 0x60 with no
    /// flags); it is deleted at the end of the first tick, and so is one at exactly 0
    /// ([`Unit::spent`]), whom the kill passes over and the queue for deletion doesn't
    /// ([`World::delete_standing`]). Returns whether it goes.
    pub(crate) fn strand(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id).filter(|i| self.units[crate::map::index(*i)].alive)
        else {
            return false;
        };
        if self.units[crate::map::index(index)].signed_hit_points() == 0 {
            self.delete_standing(index);
            return true;
        }
        // The rest of its chain dies with it ([`World::kill_as`]), each lost to its player too.
        let mut chain = [(index, false); crate::chains::CHAIN_MAX as usize];
        let mut at = index;
        for part in &mut chain[1..] {
            let Some(next) = self.chain_next(at) else { break };
            let unit = &self.units[crate::map::index(next)];
            if unit.signed_hit_points() == 0 {
                break;
            }
            *part = (next, unit.alive);
            at = next;
        }
        self.units[crate::map::index(index)].hit_points = 0;
        self.kill_as(index, Killed::Gone);
        self.note_stranded(id);
        for (part, _) in chain.iter().filter(|(_, lived)| *lived) {
            self.note_stranded(self.units[crate::map::index(*part)].id);
        }
        assert!(!self.units[crate::map::index(index)].alive, "stranded units die");
        assert_eq!(self.units[crate::map::index(index)].id, id);
        true
    }

    /// Unit `index`, standing at exactly 0 hit points, goes with the tick's deletions though
    /// nothing kills it: `EEPlayer::KillStrandedUnits` (00557585) queues it for delete after a
    /// `Kill` that does nothing (005ed46b). So nothing of a death happens: no explosion or
    /// statistic, its owner is kept in the game by it still, and the rest of its chain stands.
    /// **[port: it leaves its owner's towns and its computer player's records, which hold only
    /// units there are; the original's go on naming the deleted one]**
    fn delete_standing(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "it stands");
        assert_eq!(unit.signed_hit_points(), 0, "a kill passes over it");
        // No `OnUnitKilled` takes its population off (`+0xb10`): it stays counted until a load
        // counts afresh.
        if !self.in_fortress(&unit) {
            let population = self.kind(unit.owner, unit.class).population;
            let population = i32::try_from(population).expect("a class's");
            self.population_apart[usize::from(unit.owner)] += population;
        }
        self.sight(index, false);
        self.clear_contacts(index);
        let gone = &mut self.units[crate::map::index(index)];
        (gone.alive, gone.corpse, gone.selected) = (false, 0, 0);
        self.sight(index, true);
        self.town_lost(index);
        self.computer_forgets(&unit);
    }

    /// [`World::strand`] as a file loads, where `computer` says that a computer player owns
    /// the unit: the original's computer players sit by then, so the attack goals it destroys
    /// lower their targets' crowding.
    pub(crate) fn strand_loaded(&mut self, id: u32, computer: bool) -> bool {
        assert!(self.recording.stranding.is_none(), "one stranded unit at a time");
        self.recording.stranding = self.unit(id).filter(|_| computer).map(|unit| unit.owner);
        let killed = self.strand(id);
        self.recording.stranding = None;
        assert!(self.recording.stranding.is_none(), "for this kill alone");
        // A body is past killing, but `KillStrandedUnits` queues whoever it holds for delete.
        if let Some(index) = self.index_of(id)
            && !killed
        {
            let body = &mut self.units[crate::map::index(index)];
            if !body.alive && body.corpse > 0 {
                body.corpse = crate::death::LAST_TICK;
            }
        }
        killed
    }

    /// How many of `player`'s units can train Citizens (`EEPlayer+0xb18`, `notes/players.md`
    /// 9.6): `EEPlayer::AddUnit` (005549d1) counts each unit whose class is a producer of the
    /// Citizen tech (1074; `UnitMayCast_005befcb`), finished or not, and `OnUnitKilled`
    /// (0055c397) uncounts it, so the count is the living ones; the port counts afresh.
    pub fn citizen_producers(&self, player: u8) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let count = self.owned_living(player).filter(|u| self.trains_citizens(u.class)).count();
        let count = u32::try_from(count).expect("bounded by UNIT_COUNT_MAX");
        assert!(count <= self.unit_count, "at most every unit");
        count
    }

    /// A player's Build command (`EEMBuildUnit::Execute` 004b3d85): it lays no building that
    /// trains Citizens while the player has one (`+0xb18`), so another town grows from a
    /// Settlement. The computer players lay foundations directly (`FUN_0062ef8a`), without
    /// this test, through [`World::order_build`]. It is refused, too, when the tile it names
    /// fails the placement test (`CanPlaceBuilding_00638d2a` for the sender with the ordered
    /// flag, `crate::placement_test`): off the selection's area, unexplored, at the map's edge,
    /// of a class the building cannot enter, sloped, or under a unit that stays; units that
    /// will move aside are left where they are.
    ///
    /// With `appends` (the message's shift byte 17, `+0x1c`, for a scripted citizen) the site
    /// goes to the back of the build queue (`AppendToBuildQueue_005e8b19`) instead of first,
    /// and a citizen whose head goal is not a build goal (type 4) enters Idle, whose
    /// BuildingInBuildQueue then takes the queue up; one already building carries on.
    pub(crate) fn command_build(
        &mut self,
        player: u8,
        unit: u32,
        (class, tile): (u16, (u16, u16)),
        appends: bool,
    ) {
        self.set_pace(player, unit, 0);
        let town = self.trains_citizens(class) && self.citizen_producers(player) > 0;
        assert!(!town || self.trains_citizens(class), "only a town centre is refused");
        let placer = self.placer(Some(player), false);
        let at = (i32::from(tile.0), i32::from(tile.1));
        if !town && self.can_place(&placer, class, at, true) {
            self.order_build_appended(player, unit, (class, tile), appends);
        }
    }

    /// Whether `player`'s unit `unit` is driven by its script.
    pub(crate) fn scripted_unit(&self, player: u8, unit: u32) -> bool {
        let Some(index) = self.owned(player, unit) else { return false };
        let scripted = self.units[crate::map::index(index)].action != 0;
        assert_eq!(self.units[crate::map::index(index)].owner, player, "the player's own");
        scripted
    }

    /// Whether a unit of `class` trains Citizens: the class is one of the Citizen tech's
    /// producers (`UnitMayCast_005befcb` on node 1074).
    pub fn trains_citizens(&self, class: u16) -> bool {
        let trains = crate::techs::find(self.rules.techs, CITIZEN_TECH)
            .is_some_and(|citizen| citizen.produced_by(class));
        assert!(!trains || usize::from(class) < self.rules.classes.len(), "a class of the rules");
        trains
    }

    /// The node flag `+0x1d` ("may be queued") the Citizen producers move for the Capitol
    /// (1053) and the Settlement (1028): with no producer the Capitol is open and the
    /// Settlement closed, with one or more the reverse (`AddUnit` on the first, `OnUnitKilled`
    /// on the last, `EEPlayer::Load` from the count). The command panel offers a building only
    /// while it is open; every other tech is open here. A fresh tree opens both until the
    /// first producer appears (a node starts with `+0x1d` = 1, `EETechTreeNode_005be782`),
    /// which the port does not keep apart **[port: the panel alone reads the flag, so a game
    /// that has never had a producer offers the Settlement there in the original]**.
    pub fn town_tech_open(&self, player: u8, tech_id: i32) -> bool {
        let open = match tech_id {
            CAPITOL_TECH => self.citizen_producers(player) == 0,
            SETTLEMENT_TECH => self.citizen_producers(player) > 0,
            _ => true,
        };
        assert!(open || tech_id == CAPITOL_TECH || tech_id == SETTLEMENT_TECH, "only the two");
        assert!(usize::from(player) < PLAYER_COUNT_MAX);
        open
    }

    /// Sets the game options' starting and ending epochs (`+0x3e0`, `+0x3e4`), as the set-up
    /// copies the lobby's or a file header's options into the world (`DAT_009187f0`,
    /// `DAT_009187f4`); a computer player's attack timer spans them (`SetNextAttackTime`
    /// 0043dd2f). Each is held to the epochs there are.
    pub fn set_game_epochs(&mut self, start: i32, end: i32) {
        let last = i32::from(crate::techs::EPOCH_COUNT) - 1;
        let held = |epoch: i32| u8::try_from(epoch.clamp(0, last)).expect("clamped");
        self.game_epochs = Some((held(start), held(end)));
        assert!(self.game_epochs.is_some(), "given");
        assert!(held(end) < crate::techs::EPOCH_COUNT, "an epoch");
    }

    /// Sets the game's population limit for all players together. 0 is a limit like any other
    /// (0053b728 divides it, 00556ebc adds the bonuses): nobody may train past the bonuses.
    pub fn set_population_limit(&mut self, limit: u32) {
        self.population_limit = limit;
        assert_eq!(self.population_limit, limit, "set");
        assert!(limit <= 100_000, "a limit of the lobby's order");
        assert!(
            self.base_population_cap(1).is_some(),
            "a limit gives a cap, of 0 for a limit of 0"
        );
    }

    /// `player`'s population cap (`EEPlayer::virtual_31`): its share of the game's limit, the
    /// limit divided by the players that are not nature (`RTSWorld::virtual_1` 0053b728); `None`
    /// in a world given no limit **[port: a test's]**. A computer player answers its population
    /// target instead (`EEComputerPlayer` slot 31, 004311b9; `notes/computer_players.md` 3.1),
    /// so its training and its economy plan against that, but not while its Ignore toggle
    /// (`+0xf02`) is on. The target `+0xccc` is 0 from the constructor until the first think
    /// works it out, so a computer player asked before then has a cap of 0: one answering an
    /// ally's flare in the game's first tick finds no room for a ship or an aircraft. Slot 31
    /// works the target out itself only while the Active toggle (`+0xef9`) is off; the port
    /// answers the player's own cap there **[port]**.
    pub fn population_cap(&self, player: u8) -> Option<u32> {
        let own = self.base_population_cap(player)?;
        // Before its first step the world knows a seat's computer player by its construction.
        let constructed =
            self.computer_state.constructed.get(usize::from(player)).is_some_and(Option::is_some);
        let computer = constructed || self.is_computer(player);
        let target = self.population_target.get(usize::from(player)).copied().flatten();
        let unset =
            if computer && self.ai_toggle(player, crate::world::AI_ACTIVE) { 0 } else { own };
        let cap = if self.ai_toggle(player, crate::world::AI_IGNORE) {
            own
        } else {
            target.unwrap_or(unset)
        };
        assert!(computer || target.is_some() || cap == own, "a person's own");
        assert!(target.is_none() || cap == own || Some(cap) == target, "a target in force");
        Some(cap)
    }

    /// `player`'s own population cap (`EEPlayer::GetPopulationCap` 00556ebc, called directly),
    /// whatever a computer player's target says. The share divides the limit among the
    /// players the game holds past the world's slot (`RTSWorld::virtual_1` 0053b728 walks
    /// players 1 to `+0xcc`, the players in use, `DAT_009183cc`): a campaign file of 17 slots
    /// with 4 in use shares among 3, not 16.
    pub fn base_population_cap(&self, player: u8) -> Option<u32> {
        if self.population_limit == NO_LIMIT {
            return None;
        }
        let share = self.population_even_share();
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        // `GetPopulationCap` 00556ebc: `+0xb20 + +0xb1c + DAT_009183d4`.
        let bonus = i64::from(self.population_bonus[usize::from(player)])
            + i64::from(self.population_tech_bonus[usize::from(player)]);
        Some(
            u32::try_from((i64::from(share) + bonus).clamp(0, i64::from(u32::MAX)))
                .expect("clamped"),
        )
    }

    /// The even share of the game's population limit (`DAT_009183d4`, the world's `+0xd4`):
    /// the limit divided by the players the game holds past the world's slot
    /// (`RTSWorld::virtual_1` 0053b728) but the spectators; 0 with no limit. The original asks
    /// each player's slot 5 (00556a76), which is false for one marked out with no result. It
    /// asks as a game is made or loaded (0052e7c8) and not in play: when made only the
    /// spectators are (`EEPlayer+0x467`, set at 005262c9), so a player who leaves later is
    /// still counted until the game is next loaded ([`World::count_for_shares`]).
    pub(crate) fn population_even_share(&self) -> u32 {
        if self.population_limit == NO_LIMIT {
            return 0;
        }
        let in_use = self.players_in_use.min(self.player_count());
        assert!(in_use >= 1, "the world's slot at least");
        let shares = |p: &u8| {
            self.player(*p)
                .is_some_and(|player| !player.spectates() && self.left_before_load >> *p & 1 == 0)
        };
        let players = (1..in_use).filter(shares).count();
        let share = self.population_limit / u32::try_from(players.max(1)).expect("a few players");
        assert!(share <= self.population_limit, "a share of the limit");
        assert!(players <= PLAYER_COUNT_MAX, "players of the slots");
        share
    }

    /// The count of the even share taken again as a game is loaded (`SetPlayerCount_005311f1`
    /// at the end of 0052e7c8's players): whoever had left by then has no share from here on.
    pub(crate) fn count_for_shares(&mut self) {
        self.left_before_load = 0;
        for slot in 1..self.player_count() {
            let left = |p: &crate::world::Player| p.resigned && !p.won && !p.lost;
            let left = self.player(slot).is_some_and(left);
            self.left_before_load |= u32::from(left) << slot;
        }
        assert_eq!(self.left_before_load & 1, 0, "never the world");
        assert!(self.left_before_load >> PLAYER_COUNT_MAX == 0, "players of the slots");
    }

    /// The amount that sets `player`'s population bonus to what it is now, as
    /// [`change_population`](Self::change_population) sets one: the bonus and the even share
    /// (`TriggerChangeResource_005ac7f5`, resource 8's copy).
    pub(crate) fn population_setting(&self, player: u8) -> u32 {
        let bonus = i64::from(self.population_bonus[usize::from(player)]);
        let share = i64::from(self.population_even_share());
        let setting = i32::try_from(bonus + share).unwrap_or(i32::MAX);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(share >= 0, "a share of the limit");
        u32::from_ne_bytes(setting.to_ne_bytes())
    }

    /// A scenario trigger's change to `player`'s population cap (resource 8 of `FUN_005ac7f5`,
    /// on `+0xb1c`): setting stores the value less the even share (`-DAT_009183d4 + value`),
    /// so the cap becomes the value and the techs' bonus; adding or subtracting moves the
    /// bonus by `delta`.
    pub(crate) fn change_population(&mut self, player: u8, set: bool, delta: i32) {
        let bonus = self.population_bonus[usize::from(player)];
        let share = i64::from(self.population_even_share());
        let changed =
            if set { i64::from(delta) - share } else { i64::from(bonus) + i64::from(delta) };
        let changed = i32::try_from(changed.clamp(-1_000_000, 1_000_000)).expect("clamped");
        self.population_bonus[usize::from(player)] = changed;
        assert!(changed.unsigned_abs() <= 1_000_000, "a bounded bonus");
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// The population `player` uses (`EEPlayer::CountPopulationAndKeepAliveUnits` 005554fb):
    /// its living units' classes' populations. A held unit counts like any other unless its
    /// holder (`+0x1d8`) is of unit class 29, a fortress; passengers of a transport and
    /// airplanes parked in an airport count. So does one that a change of owner left with no hit
    /// points, but not from a load on ([`World::recount_population`]).
    ///
    /// A signed word that nothing holds at 0: `OnUnitKilled` (0055c397) takes the class's
    /// population off whatever is there, so one left out at a load, given hit points and then
    /// killed leaves it below.
    pub fn population_used(&self, player: u8) -> i32 {
        let living = self
            .owned_living(player)
            .filter(|u| !self.in_fortress(u))
            .map(|u| self.kind(u.owner, u.class).population)
            .fold(0u32, u32::saturating_add);
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(u64::from(living) <= u64::from(self.unit_count) * 1000, "at most 1000 a unit");
        assert!(self.unit_count as usize <= self.units.len(), "units of the storage");
        self.population_apart[usize::from(player)].wrapping_add_unsigned(living)
    }

    /// `CountPopulationAndKeepAliveUnits` (005554fb) for the population (`+0xb10`), as the one
    /// pass after a load runs it (0055a27f): a unit with less than 1 hit point is left out, where
    /// `AddUnit` (005549d1), which counts in play, asks for none **[sure]**. Between loads the
    /// word is a running count that only `AddUnit`, `OnUnitKilled` (0055c397) and a Fortress
    /// change, as it lets a unit out or in (00601e18, 00601e36, read in the machine code). So one
    /// standing with none at a load stays out of it for good (nothing kills one at 0, 005ed46b),
    /// and one given hit points later and then killed is taken off though it never was in. The
    /// port counts the living afresh and keeps what the original's word has apart from that.
    pub(crate) fn recount_population(&mut self) {
        let mut apart = [0i32; PLAYER_COUNT_MAX];
        for unit in self.units().iter().filter(|u| u.spent() && !self.in_fortress(u)) {
            let population = self.kind(unit.owner, unit.class).population;
            apart[usize::from(unit.owner)] -= i32::try_from(population).expect("a class's");
        }
        assert!(apart.iter().all(|a| *a <= 0), "only left out");
        self.population_apart = apart;
        let counted = (0..self.player_count()).all(|p| self.population_used(p) >= 0);
        assert!(counted, "a count afresh is of units there are");
    }

    /// Unit `old`, rebuilt as one of `class`: aboard a Fortress its owner's population (`+0xb10`)
    /// changes by what the two classes take, for good or until a load, though those aboard are out
    /// of it **[sure: read]**. `CopyFrom` (005e979b) puts the new unit in the old one's place there
    /// (005f09bb) without the hooks by which a Fortress counts (00601e18, 00601e36), so the old
    /// one's kill takes its own off a second time (0055c397) and `AddUnit` (005549d1) adds the new
    /// one's. One upgrade of the user's data changes it, class 142 to 91, from 2 to 1.
    pub(crate) fn fortress_passenger_rebuilt(&mut self, old: &Unit, class: u16) {
        // Between ticks only a file's load rebuilds, and the count afresh comes after it.
        if !self.added.ticking || !self.in_fortress(old) {
            return;
        }
        let takes = |class: u16| i32::try_from(self.kind(old.owner, class).population);
        let more = takes(class).expect("a class's") - takes(old.class).expect("a class's");
        self.population_apart[usize::from(old.owner)] += more;
        assert!(more.abs() <= 1000, "at most 1000 a unit");
        assert!(old.held, "aboard");
    }

    /// `player`'s limited units (`EEPlayer::GetLimitedUnitCount` 00555e93 over the counts
    /// `RecountLimitedUnits_0055cc03` keeps): with `alive`, its living units of the limited
    /// kind (`+0xb24`); with `production`, the items of that kind in its living buildings'
    /// queues, the one in production included (`+0xb28`). Counted afresh, as the recount does,
    /// less those the original's count has lost since (`World::uncount_production`).
    /// A unit made in a tick is counted from the tick's end, when its player adds it
    /// (`OnUnitGained` 0055c315, 0055c341).
    pub fn limited_units(&self, player: u8, alive: bool, production: bool) -> u32 {
        let limited = |class: u16| {
            self.rules
                .classes
                .get(usize::from(class))
                .is_some_and(|c| c.unit_kind == LIMITED_UNIT_KIND)
        };
        let mut count = 0u32;
        for (index, unit) in self.owned_units(player).filter(|(_, unit)| unit.alive) {
            if alive && limited(unit.class) && !self.waits_to_be_added(index) {
                count += 1;
            }
            if production {
                let queued = self.queue(unit);
                let made = queued.iter().filter(|i| matches!(i, Item::Unit(c) if limited(*c)));
                count += u32::try_from(made.count()).expect("a bounded queue");
            }
        }
        if production {
            count = count.saturating_sub(self.uncounted(player));
        }
        let most = u64::from(self.unit_count) * (1 + QUEUE_MAX as u64);
        assert!(u64::from(count) <= most, "each unit and item once");
        assert!(alive || production || count == 0, "nothing asked, nothing counted");
        count
    }

    /// Whether `unit` is held in a fortress (its holder's class `+0x4b4 == 0x1d`), the one
    /// holder whose occupants leave the population (005554fb).
    pub(crate) fn in_fortress(&self, unit: &Unit) -> bool {
        let crate::transport::Ferry::Carried { transport } = unit.ferry else { return false };
        if !unit.held {
            return false;
        }
        let holder = self.unit(transport);
        let fortress = holder.is_some_and(|h| self.class_of(h).unit_class == FORTRESS_UNIT_CLASS);
        assert!(unit.held, "only a held unit has a holder");
        assert!(!fortress || holder.is_some(), "a fortress that exists");
        fortress
    }

    /// Whether the front item `item` of one of `owner`'s buildings may start: for a unit,
    /// `CanBuildTech` past its node in mode 2 with no price (`StartNextProduction` 005ef9ff).
    /// The node's availability, which the original tests first and answers by dropping the
    /// item and refunding it, is `World::drop_unavailable`'s.
    fn may_start(&self, owner: u8, item: Item) -> bool {
        let Item::Unit(class) = item else { return true };
        let tech_id = self.kind(owner, class).tech_id;
        let Some(tech) = crate::techs::find(self.rules.techs, tech_id) else { return true };
        // No price is asked, so the producer is not needed.
        let may =
            self.build_terms(owner, (tech, None), 1, false, crate::can_build::Limited::Living);
        assert!(may.is_ok() || tech.object >= 0 || tech.producer_count == 0, "a unit's tech");
        assert!(may != Err(crate::can_build::Refusal::Unaffordable), "no price asked");
        may.is_ok()
    }

    /// A Citizen starting production may become a Female Citizen (`StartNextProduction`
    /// 005ef9ff, disassembled at 005efb91..005efbe5): for a Citizen (the class's `+0x4b8` is
    /// 0x20) one synchronized draw is made whatever else holds (`URandom::Generate`, then
    /// `fcomp` against 0.5 and `jb` past), and at 0.5 or above the Female Citizen is made when
    /// its class (`DAT_00942020`) and tech are there and the tech is available to the player;
    /// below 0.5, or without them, the Citizen stays **[sure]**.
    fn citizen_or_female(&mut self, index: u32, item: Item) -> Item {
        if item != Item::Unit(CITIZEN) {
            return item;
        }
        let owner = self.units[crate::map::index(index)].owner;
        let draw = self.random_quotient();
        let female =
            self.rules.classes.get(usize::from(FEMALE_CITIZEN)).filter(|c| c.present).copied();
        let available = female
            .and_then(|c| crate::techs::find(self.rules.techs, c.tech_id).copied())
            .is_some_and(|t| self.available(owner, &t));
        let chosen = if draw >= 0.5f32 && available { Item::Unit(FEMALE_CITIZEN) } else { item };
        self.queue_set(index, 0, chosen);
        assert!(matches!(chosen, Item::Unit(CITIZEN | FEMALE_CITIZEN)), "a citizen either way");
        assert!(chosen == item || available, "a Female Citizen only when there is one");
        assert!(
            self.queue(&self.units[crate::map::index(index)])[0] == chosen,
            "the front item is the one chosen"
        );
        chosen
    }

    pub(crate) fn order_train(&mut self, player: u8, building: u32, class: u16) {
        let Some(index) = self.owned(player, building) else { return };
        self.train_at(player, index, class);
    }

    /// [`World::order_train`] at the building in slot `index`, which need not live: a computer
    /// player's record can hold a body (`computer::records`), and `StartTrainingOrResearch`
    /// (005e8908) never asks whether its unit lives, so the body is paid for and queued at as a
    /// living building is, into a queue that never runs (a body takes no turn).
    pub(crate) fn train_at(&mut self, player: u8, index: u32, class: u16) {
        assert!(index < self.unit_count, "a unit of the table");
        assert_eq!(self.units[crate::map::index(index)].owner, player, "its own building");
        let Some(kind) = self.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return;
        };
        let Some(tech) = crate::techs::find(self.rules.techs, kind.tech_id) else { return };
        // `StartTrainingOrResearch_005e8908` asks neither whether the tech is available nor
        // whether the building makes it: an order the interface sent before the tech went
        // obsolete is paid and queued, and `StartNextProduction` drops and refunds it
        // (`crate::production_start`); a Capitol's unit ordered with a Town Center selected
        // goes to both.
        let producer = self.units[crate::map::index(index)];
        if tech.object != i32::from(class) {
            return;
        }
        // The population is not asked here: the interface asks `CanBuildTech` before it sends
        // (`crate::can_build`), production as the unit starts and again as it is finished.
        // A limited unit (a hero) is queued only while the player's limited units alive and in
        // production are under its limit (`StartTrainingOrResearch_005e8908`, slot 20 with both
        // flags against `+0xae8`), or in a scenario's game (`crate::scenario_game`).
        if kind.unit_kind == LIMITED_UNIT_KIND && self.limited_units_full(player, true, true) {
            return;
        }
        // `StartTrainingOrResearch_005e8908` asks and pays the price at the building's object
        // (slots 32 and 45 with `class+0x4b8`).
        if !self.pay_tech(player, tech, &self.price_at(player, class, tech, Some(producer.class))) {
            return;
        }
        let at = usize::from(producer.queue_length);
        self.queue_insert(index, at, Item::Unit(class));
        assert!(usize::from(self.units[crate::map::index(index)].queue_length) <= QUEUE_MAX);
        assert_eq!(self.queue(&self.units[crate::map::index(index)])[at], Item::Unit(class));
    }

    /// One tick of a building's production: start the front item with its build time, or count
    /// down, place the finished unit beside the building and start the next item, or try again
    /// in five seconds if there is no room or population (`FUN_005ef9ff`, `FUN_00624df8`, `crate::can_build`).
    pub(crate) fn produce(&mut self, index: u32) {
        let building = self.units[crate::map::index(index)];
        assert!(building.queue_length > 0, "only buildings with something queued produce");
        assert!(building.alive);
        let item = self.queue(&building)[0];
        if building.production_milliseconds == 0 {
            self.start_next_production(index);
            return;
        }
        self.count_down_production(index, item);
    }

    /// `StartNextProductionIfIdle_006055bb`, which a land citizen's update runs before its
    /// action timer (`EEUCLandCitizen::UpdateUnit` 006054d6): with its production timer
    /// (`+0x27c`) at 0 and something queued, the front item starts
    /// (`StartNextProduction` 005ef9ff). No citizen's update counts production down
    /// (`UpdateProduction_00624df8` is the buildings'). Returns whether an item started.
    pub(crate) fn start_next_production_if_idle(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        if unit.production_milliseconds != 0 || unit.queue_length == 0 {
            return false;
        }
        self.start_next_production(index);
        let started = self.units[crate::map::index(index)].production_milliseconds > 0;
        assert!(unit.alive, "the living produce");
        assert!(!started || self.units[crate::map::index(index)].queue_length > 0, "an item");
        started
    }

    /// `StartNextProduction` (005ef9ff) for the producer at `index`, its timer at 0: the front
    /// item starts with its build time, unless it may not start yet.
    fn start_next_production(&mut self, index: u32) {
        let building = self.units[crate::map::index(index)];
        assert!(building.queue_length > 0, "something queued");
        assert_eq!(building.production_milliseconds, 0, "nothing under way");
        {
            // `StartNextProduction` (005ef9ff) re-checks the front item through
            // `EEPlayer::CanBuildTech` in mode 2 with no price (0055574d, `crate::can_build`):
            // a unit starts only while its population fits the added units' with the allowance
            // and a limited unit only while the living ones are under the limit; otherwise it
            // waits at the front, unpaid back, before the Female Citizen's draw.
            // Its front items no longer available are dropped first, and an airplane waits
            // for air traffic room after it (`crate::production_start`).
            if !self.drop_unavailable(index) {
                return;
            }
            let item = self.queue(&self.units[crate::map::index(index)])[0];
            if !self.may_start(building.owner, item) || !self.air_room_allows(building.owner, item)
            {
                return;
            }
            // The time is the queued item's, read before the draw (005efb29 to 005efb4e), also
            // when a Female Citizen is made.
            let _ = self.citizen_or_female(index, item);
            let build = match item {
                Item::Unit(class) => {
                    let kind = self.kind(building.owner, class);
                    crate::techs::find(self.rules.techs, kind.tech_id)
                        .map(|t| build_milliseconds(t.build_milliseconds, kind.time_cut))
                }
                Item::Research(tech) => self.rules.techs.get(usize::from(tech)).map(|t| {
                    if t.is_epoch() {
                        epoch_milliseconds(t.build_milliseconds, self.is_human(building.owner))
                    } else {
                        t.build_milliseconds
                    }
                }),
                Item::Empty => None,
            };
            let time = build.map_or(1, |ms| i32::try_from(ms).unwrap_or(i32::MAX));
            // The instant-build cheat starts every item with 1 ms (`crate::cheats`).
            let time = if self.instant_build(building.owner) { 1 } else { time };
            if time <= 0 {
                self.lose_untimed(index);
                return;
            }
            self.units[crate::map::index(index)].production_milliseconds = time;
            assert!(self.units[crate::map::index(index)].production_milliseconds > 0);
        }
    }

    /// `UpdateProduction_00624df8`'s count for the item under way at `index`: down a tick, and
    /// the finished item placed or researched.
    pub(crate) fn count_down_production(&mut self, index: u32, item: Item) {
        let building = self.units[crate::map::index(index)];
        assert!(building.production_milliseconds != 0, "an item under way");
        // What is under way stands still while a cinematic plays (`DAT_00918ea0`, 00624df8);
        // `StartNextProduction` does not ask.
        if self.cinematic {
            return;
        }
        let tick = self.step_milliseconds_signed();
        let instant = self.instant_build(building.owner);
        let building = &mut self.units[crate::map::index(index)];
        building.production_milliseconds -= tick;
        // Under the instant-build cheat whatever is left is done (`FUN_00624df8`: −1 at most).
        if instant {
            building.production_milliseconds = building.production_milliseconds.min(-1);
        }
        if building.production_milliseconds > 0 {
            return;
        }
        let owner = building.owner;
        let done = match item {
            // A finished unit waits while the population is full (`notes/economy.md` 4.3).
            Item::Unit(class) if !self.finished_unit_fits(owner, class) => false,
            Item::Unit(class) if self.class(class).is_some_and(|c| c.unit_class == AIRPLANE) => {
                if !self.air_room_allows(owner, item) {
                    let waits = &mut self.units[crate::map::index(index)];
                    waits.production_milliseconds = AIR_RETRY_MILLISECONDS;
                    return;
                }
                self.make_inside(index, class)
            }
            Item::Unit(class) => self.place_beside(index, class),
            Item::Research(tech) => {
                self.finish_research(owner, tech);
                true
            }
            Item::Empty => true,
        };
        if !done {
            self.units[crate::map::index(index)].production_milliseconds = PLACE_RETRY_MILLISECONDS;
            return;
        }
        let length = self.units[crate::map::index(index)].queue_length;
        self.queue_remove(index, 0);
        self.units[crate::map::index(index)].production_milliseconds = 0;
        assert_eq!(self.units[crate::map::index(index)].queue_length, length - 1, "the front done");
        // The same update ends with `StartNextProductionIfIdle_006055bb` (00625633 to its call),
        // so the next item starts in the tick the one before it finished.
        let _ = self.start_next_production_if_idle(index);
    }

    /// Makes an airplane of `class` inside the airport at `index` that trained it
    /// (`UpdateProduction_00624df8`, 0062518c to 006251e9): made at the unset tile, then loaded
    /// with `LoadOccupant_005e8715(unit, 1)`, whose flag skips the room test, behind the
    /// occupants already in. It takes none of the rally goals and waits Idle for a launch.
    /// False for a class the rules lack.
    fn make_inside(&mut self, index: u32, class: u16) -> bool {
        let airport = self.units[crate::map::index(index)];
        let last = self.last_boarded(airport.id);
        let made = self.with_list_hint(index, |w| w.spawn_made_off_map(airport.owner, class));
        let Ok(id) = made else { return false };
        let at = self.index_of(id).expect("just made");
        let airplane = self.unit_mut(at);
        assert!(airplane.held, "made off the map");
        (airplane.x, airplane.y) = (airport.x, airport.y);
        airplane.boarded = last + 1;
        airplane.ferry = crate::transport::Ferry::Carried { transport: airport.id };
        assert!(!airplane.goal.is_some(), "no rally goals");
        self.moved(at);
        true
    }

    /// Places a new unit of `class` for the building's owner where the building lets it out
    /// (`World::exit_spot`). False if there is no spot for it.
    pub(crate) fn place_beside(&mut self, index: u32, class: u16) -> bool {
        let building = self.units[crate::map::index(index)];
        assert!(building.alive, "the dead don't produce");
        let units_before = self.unit_count;
        // A ship goes round the footprint (`FindExitPointAroundFootprint_0062d91e`).
        let spot = if crate::collision::on_water(self.kind(building.owner, class).unit_class) {
            self.ship_exit(index, class).map(|(point, yaw)| (point, Some(yaw)))
        } else {
            self.exit_spot(&building, class)
        };
        let Some(((x, y), yaw)) = spot else {
            return false;
        };
        // The building passes itself as the new unit's hint on the world's list
        // (`UpdateProduction_00624df8`, `crate::unit_list`).
        let placed =
            self.with_list_hint(index, |world| world.spawn_made(building.owner, class, (x, y)));
        // The new unit takes the next slot; an Airport's runway pieces, which only an order out
        // of its panel trains, follow it (`crate::runway_pieces`).
        assert!(
            placed.as_ref().is_err()
                || placed == Ok(self.units[crate::map::index(units_before)].id),
            "its slot"
        );
        if let Some(yaw) = yaw.filter(|_| placed.is_ok()) {
            let unit_class = self.rules.classes[usize::from(class)].unit_class;
            let model = crate::physics::model(unit_class);
            let made = &mut self.units[crate::map::index(units_before)];
            made.yaw = yaw;
            // `CreateUnit` (0061eb9d) keeps no tilt of the ground's, and a helicopter stands
            // level (`crate::exit_spot`).
            (made.attitude.pitch, made.held_tilt) = (0.0, None);
            // Nor the facing: a helicopter's own orientation stays at `Reset`'s 0 (005ed17e), and
            // its first turn to a facing starts there (0054d699, `crate::hover`). No other
            // class trained here reads its own.
            if model == crate::physics::Model::Helicopter {
                made.kept_yaw = (yaw != 0.0).then_some(0.0);
            }
            // A submarine comes out at the water's surface, height 0, and takes its depth from
            // there, along its way out (`CreateUnit` 00608748, `crate::submerged_depth`).
            if crate::submerged::submerged(unit_class) {
                self.settle_submerged(units_before, 0.0);
            }
        }
        // A new unit takes its building's rally goals (`FUN_00624df8`, `crate::rally`).
        if let Ok(id) = &placed {
            self.take_rallies(index, *id);
        }
        assert!(placed.is_err() || self.unit_count > units_before, "one more unit");
        placed.is_ok()
    }

    /// Kills a living unit with its animation, its hit points emptied.
    #[cfg(test)]
    pub(crate) fn remove(&mut self, index: u32) {
        self.remove_as(index, Killed::Dying);
        assert!(!self.units[crate::map::index(index)].alive, "killed");
    }

    /// Kills a living unit as a scenario's effect does: as `how` says, its hit points emptied.
    pub(crate) fn remove_as(&mut self, index: u32, how: Killed) {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.alive, "only the living are removed");
        unit.hit_points = 0;
        self.kill_as(index, how);
        assert!(!self.units[crate::map::index(index)].alive);
    }

    /// Gives a living unit to `owner`: it stops, and its sight moves to the new owner. It is
    /// rebuilt as the new owner's unit, with the new owner's next id (`crate::rebuilt`).
    pub(crate) fn set_owner(&mut self, index: u32, owner: u8) {
        let old = self.units[crate::map::index(index)];
        let place = self.give_to(index, owner);
        self.passengers_handed(&old, index);
        self.given_away(index, &old, place);
        assert_eq!(self.units[crate::map::index(index)].owner, owner);
    }

    /// The first half of [`World::set_owner`]: the old unit lost to its owner and the new one
    /// made and copied from it. Its passengers pass between the halves
    /// ([`World::passengers_handed`]), each through both of its own. Returns the resource it
    /// held a worker place on, whose waiter [`World::given_away`] wakes.
    pub(crate) fn give_to(&mut self, index: u32, owner: u8) -> Option<u32> {
        assert!(self.player(owner).is_some(), "units go only to players in the game");
        assert!(self.units[crate::map::index(index)].alive);
        self.sight(index, false);
        if self.units[crate::map::index(index)].owner != owner {
            // Its goals' clones, before its own goals go (`crate::crowding`).
            self.cloned_goals_end(index, (owner, None));
        }
        // A carrier under way is put on its way before the new one is made, below.
        let sails =
            self.class_of(&self.units[crate::map::index(index)]).unit_class == NAVAL_BUILDING_CLASS;
        if !sails {
            self.stop(index);
        }
        // A unit changing hands forgets its build queue (`ChangeUnitOwner_00638670`).
        self.clear_builds(index);
        // The new unit joins its owner's air traffic control anew.
        if self.units[crate::map::index(index)].registered == crate::air_controls::LEFT {
            self.units[crate::map::index(index)].registered = 0;
        }
        // And it leaves every selection (`EEPlayer::RemoveUnitFromSelection` 00559e80).
        self.units[crate::map::index(index)].selected = 0;
        let holder = self.units[crate::map::index(index)].owner;
        self.moves.formations.forget_saved(usize::from(holder));
        self.hand_over_repair_site(index);
        // What its kill takes back from its old owner (`crate::transfer`).
        let making = self.unit_in_production(index);
        // It leaves its old owner's towns last of all, as the old unit is killed once the new
        // one stands ([`World::given_away`]). A computer player's building with something in
        // production leaves them here, before its unit manager asks for that again, as in a kill
        // ([`World::kill_as`]) **[port: the asking comes last in the original too]**.
        let given = self.units[crate::map::index(index)];
        if given.owner != owner && self.asks_again(&given) {
            self.town_lost(index);
        }
        // Its kill leaves it in its group until that group's upkeep (`crate::unit_swaps`).
        let group = self.units[crate::map::index(index)].group;
        let place = self.leaves_old_owner(index);
        // The old unit is lost to its owner's unit manager (`crate::computer::records`); the
        // new one is gained by the new owner's as it is rebuilt below.
        self.computer_lost(index);
        if given.owner != owner {
            self.explorer_lost(index);
        }
        // It leaves its owner's list; the new unit joins the new owner's below
        // (`crate::owner_lists`, `crate::rebuilt`).
        self.list_replaced(index);
        let mut old = self.units[crate::map::index(index)];
        let previous = old.owner;
        self.units[crate::map::index(index)].owner = owner;
        self.rostered(index);
        // `ChangeUnitOwner_00638670` builds the unit anew for its owner
        // (`ReplaceUnitForNewOwner_0062f2e5`), and the new unit's `EEPlayer::AddUnit` (005549d1)
        // researches its class's tech when it is finished, as any unit added finished does.
        // At the tick's end while one runs.
        let mut unit = self.units[crate::map::index(index)];
        // That new unit comes from the class factory (`CreateUnitAtTile` 0061ed60): it takes the
        // new owner's next serial as its id and, complex, draws its bob phase
        // (`crate::factory`, `crate::rebuilt`); an Airport then lays new pieces for its new
        // owner (`crate::runway_pieces`).
        let complex = self.rebuild_as_new(index, owner, unit.class);
        if sails {
            // Where it stood, before the new one's place is taken for its own.
            self.rebuilt_target_gone(&old);
            let stood = self.units[crate::map::index(index)];
            (old.x, old.y, old.z) = (stood.x, stood.y, stood.z);
            (unit.x, unit.y, unit.z) = (stood.x, stood.y, stood.z);
            self.stop(index);
        }
        self.sight(index, true);
        self.research_when_added(index);
        // Its `CopyFrom` carries the attack timer to the new owner's reload, and the hit points
        // to the new owner's maximum (`crate::unit_copy`).
        self.carry_reload(index, (previous, unit.class), (owner, unit.class));
        self.rebuilt_from(index, &old, unit.class);
        self.rebuilt_afresh(index, &old);
        self.copy_unit(index, &unit, previous);
        // `ChangeUnitOwner_00638670` queues the pair for the tick's end when the new unit has a
        // complex part (`EEPhysics::QueueUnitSwap` 0054770c, `crate::unit_swaps`), which
        // repoints the goals, the contagions and the scenario's objects that named the old one.
        let id = self.units[crate::map::index(index)].id;
        if complex && id != unit.id {
            self.queue_swap_from((previous, unit.class), unit.id, id);
            self.unit_swaps.was_making(unit.id, making);
            self.unit_swaps.stood_as(&old);
            self.old_still_listed(&old, group);
        } else if complex {
            // Outside a tick the unit keeps its id and no swap is queued: its listing as a
            // repair site, the swap's part, is done at once (`crate::repair_sites`).
            self.list_replacement(id);
        }
        assert_eq!(self.units[crate::map::index(index)].owner, owner, "given");
        place
    }

    /// The second half of [`World::set_owner`], for unit `index`, given away from the unit it
    /// was, `old`: its new owner gains it, it starts again ([`World::starts_for_new_owner`]), and
    /// its old owner loses the old one, whose worker place was on `place`: its kill, the last
    /// step, gives that up, so the waiter's draw comes after the new unit's entry.
    pub(crate) fn given_away(&mut self, index: u32, old: &Unit, place: Option<u32>) {
        let unit = self.units[crate::map::index(index)];
        let (owner, previous) = (unit.owner, old.owner);
        // Its new owner's unit manager registers it as any unit added (`AddUnit` 005549d1,
        // slot 48): at the tick's end while one runs (`World::rebuilt_added`).
        if !unit.rebuilt {
            self.computer_gained(index);
            self.rally_to_held(owner, unit.id);
        }
        // Its gain queues the sectors under it before any old unit's kill does, the runway
        // pieces' among them, so it is the gain that sets the time (`crate::subsectors`).
        if !unit.foundation {
            self.gain_queues_sectors(index);
        }
        let (pieces, count) = self.replace_runway_pieces(index);
        // Finished, it is gained again (`SetConstructionFinished(0, 0, 1)`, then `(1, 0, 1)`),
        // a wonder is registered by its new owner, and a building moves the units off its
        // footprint (`crate::eviction`).
        let wonder = self.unlist_handed_wonder(index, previous);
        if !unit.foundation {
            self.gain_finished(self.units[crate::map::index(index)].id);
        }
        self.starts_for_new_owner(index, old);
        // Then the old unit is killed (slot 24 with `(0, 0, 1)`), and its owner's
        // `OnUnitKilled` takes it out of that player's towns, whose points are laid anew after
        // the new owner's (`crate::town_list`; a building a computer player asks again for left
        // them in [`World::give_to`]), and, a listed wonder, unregisters it (`crate::wonders`).
        if previous == owner || !self.asks_again(old) {
            self.town_lost_to(index, previous);
        }
        // Its kill goes on down its chain, so an Airport's pieces leave the towns after it, one
        // at a time (`RemoveBuildingFromTowns_00559eca` for each, probed in NeoEE's own code).
        for &piece in &pieces[..crate::map::index(count)] {
            assert_eq!(self.units[crate::map::index(piece)].owner, previous, "his piece still");
            self.town_lost(piece);
        }
        // And it queues the sectors for the next tick, which counts for a begun site alone.
        self.queue_sub_sectors(index, true);
        self.keeper_rebuilt(index, old);
        self.rebuilt_old_unblocks(index, old);
        if old.id != unit.id {
            self.centers_forget(previous, old.id);
        }
        if wonder {
            self.wonder_changed_hands(index, previous);
        }
        self.wake_for(place);
        assert_eq!(self.units[crate::map::index(index)].owner, owner);
    }

    /// Whether the computer player that loses `unit` asks again for what it was making
    /// (`RequeueDeadUnit` 00490866, `World::note_lost_producer`).
    fn asks_again(&self, unit: &Unit) -> bool {
        let computer = self.computer_state.players[usize::from(unit.owner)].is_some();
        let asks = computer && unit.queue_length > 0;
        assert!(!asks || unit.owner != 0, "the world makes nothing");
        assert!(!asks || is_building(self.class_of(unit)), "only buildings make");
        asks
    }

    /// Freezes or thaws a living unit (`EESMEffect::FreezeObject_005af0bb`, object effects 1
    /// and 2). Freezing stops it first: goal queue 0 advances (`AdvanceGoalQueue(0)`, the
    /// next goal not started) and a scripted unit is set to an action by its unit class
    /// (`+0x4b4`): an airplane (3) to Circle 1008 unless it idles, class 25 to 15003, any
    /// other but a wall (`class+0x612`) to Idle, whose entry draws (traced on NeoEE: the
    /// Priest frozen in tick 1 of `parity-basics.scn`, `notes/parity.md` 7.12). Then the
    /// class's slot 0x74 runs **[gap: not read]**. The original also saves and restores the
    /// unit's stance, not read yet.
    pub(crate) fn freeze(&mut self, index: u32, frozen: bool) {
        assert!(self.units[crate::map::index(index)].alive, "only the living are frozen");
        if frozen {
            self.freeze_action(index);
            self.stop_unless_flying(index);
        }
        self.set_frozen(index, frozen);
        // `+0x335` goes with it here (005af247 to 005af257), and with no calamity's freeze: a
        // unit a trigger froze is passed over by the orders to a group.
        self.units[crate::map::index(index)].deaf = frozen;
        let unit = self.units[crate::map::index(index)];
        assert!(!frozen || unit.order == Order::Idle, "a frozen unit has stopped");
    }

    /// The flag alone (`FUN_005f01cf`), as the calamities set it: the unit keeps its action and
    /// its goals. An airport leaves its air traffic control.
    pub(crate) fn set_frozen(&mut self, index: u32, frozen: bool) {
        let alive = self.units[crate::map::index(index)].alive;
        assert!(alive || !frozen, "only the living are frozen");
        let served = self.serves_air_traffic(&self.units[crate::map::index(index)]);
        let unit = &mut self.units[crate::map::index(index)];
        unit.frozen = frozen;
        // Thawed, an airport joins its control again, whatever its hit points (005f01cf).
        if !frozen && unit.registered == crate::air_controls::LEFT {
            unit.registered = 0;
        }
        // A frozen airport leaves its air traffic control (`UnregisterAirport` 00543a92).
        if frozen && served {
            let unit = self.units[crate::map::index(index)];
            self.unregister_airport(unit.id, self.anchor(&unit));
        }
        let unit = self.units[crate::map::index(index)];
        assert_eq!(unit.frozen, frozen);
    }

    /// The action a freeze sets (`FreezeObject_005af0bb`, 005af19e to 005af20f): goal queue 0
    /// advances, activating what comes up, and the branch reads the action after that: an
    /// airplane not Idle circles; any other unit but a wall, an Idle airplane too, enters Idle.
    fn freeze_action(&mut self, index: u32) {
        if self.units[crate::map::index(index)].action == 0 {
            return;
        }
        self.advance_and_activate(index);
        let unit = self.units[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let idle = crate::behavior::action::IDLE;
        let next = match class.unit_class {
            3 if unit.action != idle => Some(crate::behavior::aircraft::flight::CIRCLE),
            25 => Some(15_003),
            _ if self.rules.catalog.in_set(crate::computer::targeting::WALL_SET, unit.class) => {
                None
            }
            _ => Some(idle),
        };
        if let Some(next) = next {
            self.enter(index, next);
        }
        assert!(self.units[crate::map::index(index)].alive, "a freeze kills no one");
        assert!(next.is_none() || self.units[crate::map::index(index)].action != 0, "scripted");
    }

    /// A command from `player` for its unit `unit` to stop (the Stop button,
    /// `EEMStopActiveGroup::Execute` 004bf2d7, to each selected unit with hit points): an
    /// airplane stops as [`World::stop_airplane`] says; any other scripted unit is reset to
    /// Idle (`ResetToIdle_005f0c73`); every unit but an airplane drops its order and path. An
    /// airplane inside an airport or a carrier stops too, being selected there like any other.
    pub(crate) fn order_stop(&mut self, player: u8, unit: u32) {
        let Some(index) = self.selectable(player, unit) else { return };
        let found = self.units[crate::map::index(index)];
        if found.hit_points == 0 {
            return;
        }
        if found.action != 0 && self.class_of(&found).unit_class == 3 {
            self.stop_airplane(index);
            return;
        }
        if found.action != 0 {
            self.reset_to_idle(index);
        } else {
            // `ClearBuildTargets` (`FUN_005e95d2`), as `ResetToIdle` begins.
            self.clear_builds(index);
        }
        self.stop(index);
        let stopped = self.units[crate::map::index(index)];
        assert!(stopped.goal == crate::behavior::Goal::default(), "no goal");
        assert_eq!(stopped.order, Order::Idle, "no order");
        assert_eq!(stopped.waypoint_count, 0, "no path");
        assert!(stopped.queued.is_empty(), "no goal waiting");
    }

    /// `EEComplexUnit::ResetToIdle_005f0c73`: the build queue (`ClearBuildTargets`) and goal
    /// queue 0 are emptied (`ClearGoalQueue_005e9664`, which gives up the worker place, then
    /// `AdvanceGoalQueue` on nothing), and the unit enters Idle (an airplane, unit class 3,
    /// Circle 1008, though the Stop order sends airplanes elsewhere). An airport's queued
    /// airplanes are let go too (`ClearQueuedAirplanes_00542bc2`), once as its goals are
    /// cleared and once more, which then finds none.
    pub(crate) fn reset_to_idle(&mut self, index: u32) {
        assert!(self.units[crate::map::index(index)].action != 0, "a scripted unit");
        self.clear_builds(index);
        self.clear_goals(index);
        let airplane = self.class_of(&self.units[crate::map::index(index)]).unit_class == 3;
        let next = if airplane {
            crate::behavior::aircraft::flight::CIRCLE
        } else {
            crate::behavior::action::IDLE
        };
        self.enter(index, next);
        let unit = self.units[crate::map::index(index)];
        assert!(unit.queued.is_empty(), "no goal waiting");
        assert_eq!(unit.build_count, 0, "no site waiting");
    }

    /// Stop for an airplane (`EEMStopActiveGroup::Execute`'s branch for unit class 3): its
    /// build and goal queues are emptied; then by its action, Takeoff (1000) and the taxiing,
    /// circling and landing actions from 1002 to 1005 and 1007 to 1022 carry on (their entry
    /// runs again), and any other (Fly 1006, RequestLanding 1001, those past 1022, the ones
    /// below 1000) takes a location goal at its own tile, not the player's
    /// (`EEUGLocation_00614c86(x, y, 0, 0, 1, …)`: its fourth argument goes to
    /// `EEUnitGoal::EEUnitGoal` 006283ab's `+0x1c`, which GoalIsPlayerInitiated reads), and
    /// PrepareToMove: it flies a straight line there. One inside its airport stands at the tile
    /// (-10000, -10000) (`TakeUnitOffMap_005ef8a8`); the goal has the airport open for it as
    /// for one with somewhere to go (NeoEE, fleet game 217, tick 8790).
    fn stop_airplane(&mut self, index: u32) {
        self.clear_builds(index);
        self.clear_goals(index);
        let unit = self.units[crate::map::index(index)];
        let carries_on = matches!(unit.action, 1000 | 1002..=1005 | 1007..=1022);
        if carries_on {
            self.enter(index, unit.action);
        } else {
            let (x, y) = unit.tile();
            let x = u16::try_from(x).expect("a tile of the map");
            let y = u16::try_from(y).expect("a tile of the map");
            // The tile's whole numbers as floats (`fild` of `+0x1c` and `+0x20`): its low corner.
            let corner = if unit.held {
                (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP)
            } else {
                (f32::from(x), f32::from(y))
            };
            let point = crate::behavior::Point::exact(corner.0, corner.1, 0.0);
            let facing = crate::behavior::Facing::NONE;
            let target = crate::behavior::Target::Location { x, y, point, facing };
            let goal = crate::behavior::Goal { target, player: false, attempts: 0 };
            self.push_goal(index, goal, false);
            self.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
        }
        let after = self.units[crate::map::index(index)];
        assert!(after.queued.is_empty(), "no goal waiting");
        assert!(carries_on || after.goal.is_some() || !after.alive, "a goal at its own tile");
    }

    /// A command from `player` for its unit `unit` to take stance `stance` (a `dbunitbehavior`
    /// position; `EEMSetUnitBehavior`); ignored for a stance there is not.
    pub(crate) fn order_behavior(&mut self, player: u8, unit: u32, stance: u8) {
        let Some(index) = self.owned(player, unit) else { return };
        self.take_stance(index, stance);
    }

    /// Unit `index` takes `stance`, on the map or inside something, when the rules have it.
    pub(crate) fn take_stance(&mut self, index: u32, stance: u8) {
        let known = self.behaviors.is_some_and(|b| usize::from(stance) < b.stances.len());
        if !known || stance == u8::MAX {
            return;
        }
        self.units[crate::map::index(index)].stance = Some(stance);
        assert_eq!(self.units[crate::map::index(index)].stance, Some(stance), "taken");
        assert!(known, "a stance of the rules");
    }

    /// Stops a unit: it drops its order and its path, and its time blocked starts again
    /// (`EEComplexUnit::StopMoving` 005e9770 clears the waypoints and zeroes `+0x248`).
    pub(crate) fn stop(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        unit.order = Order::Idle;
        unit.waypoint_count = 0;
        unit.waypoint_next = 0;
        unit.blocked_ms = 0.0;
        assert_eq!(unit.order, Order::Idle);
        assert_eq!(unit.waypoint_count, 0, "a stopped unit has no path");
    }

    /// Stops a unit that a freeze or a Time Warp has just sent idle, but for an airplane in the
    /// air: `FreezeObject_005af0bb`, `EECCTimeWarp::Begin` 004ac886 and its end 004ac93d call
    /// no `StopMoving`. Idle's entry does; Circle's does not, so the airplane keeps its path,
    /// whose next waypoint its cruise altitude goes by at each new tile
    /// ([`World::refresh_airplane_cruise`]).
    pub(crate) fn stop_unless_flying(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let grounded = [0, crate::behavior::action::IDLE].contains(&unit.action);
        if grounded || self.class_of(&unit).unit_class != 3 {
            self.stop(index);
            return;
        }
        self.units[crate::map::index(index)].order = Order::Idle;
        let left = self.units[crate::map::index(index)].waypoints_left();
        assert_eq!(left, unit.waypoints_left(), "the path as it was");
        assert!(unit.alive, "a living airplane");
    }

    /// Unit `index` turns at once to face the point `(x, y)` (`EEComplexUnit::FacePoint_005f0a7b`:
    /// the yaw is `atan2(-dx, dy)`, pitch and roll level, committed). Standing on the point,
    /// `UMArcTan2` of two zeros answers π/2 (`rts_engine::trig::arc_tan2`), and the unit turns
    /// to it.
    pub(crate) fn face_point(&mut self, index: u32, (x, y): (f32, f32)) {
        let unit = self.units[crate::map::index(index)];
        let (dx, dy) = (x - unit.x, y - unit.y);
        assert!(dx.is_finite() && dy.is_finite(), "a point to face");
        let yaw = crate::motion::wrap(crate::scalar::atan2(-dx, dy));
        self.units[crate::map::index(index)].yaw = yaw;
        assert!(yaw.is_finite(), "a facing");
        assert!(dx != 0.0 || dy != 0.0 || yaw == core::f32::consts::FRAC_PI_2, "π/2 on the point");
    }

    /// Unit `index` turns to face unit `target` (`FUN_005f0b9c`, from the entries of
    /// RepairBuilding, GatherResource and WaitForOpenPosition): a target whose class's footprint
    /// is under two tiles is faced at its model's tag point (`FacePoint_005f0a7b`,
    /// [`World::lying_point`]: a carcass lies beside its position); a larger one at the centre
    /// of the tile its footprint's middle falls on (`FaceTile_005f0ade`: the footprint's low
    /// corner plus half its size, floored, plus a half).
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "tiles of a map at most 512 wide"
    )]
    pub(crate) fn face_unit(&mut self, index: u32, target: u32) {
        let found = self.units[crate::map::index(target)];
        let size = self.class_of(&found).tile_size;
        assert_ne!(index, target, "a unit does not face itself");
        let point = if size < 2 {
            self.lying_point(&found)
        } else {
            let (x, y) = found.corner(size.min(16));
            let middle = |corner: u32| (corner as f32 + size as f32 * 0.5) as u32 as f32 + 0.5;
            (middle(x), middle(y))
        };
        // A bird or an airplane past the map's edge (`crate::off_map`) keeps its own position,
        // which may be below 0 on an axis; it is faced there all the same.
        assert!(point.0.is_finite() && point.1.is_finite(), "a place");
        self.face_point(index, point);
    }

    /// The index of `player`'s living unit `unit` on the map, which its orders reach. A frozen
    /// one is among them: no command of a player reads the flag (`+0x33b`), so a Stop sends a
    /// caster frozen by its own Teleport to Idle, still frozen (`EEMStopActiveGroup::Execute`
    /// 004bf2d7; mixed game 5053, tick 9,644), and a move's goal waits for the thaw. Only the
    /// computer player's own order functions refuse the frozen ([`World::owned_unfrozen`]).
    /// One that stands with no hit points ([`Unit::spent`]) takes no order, unless it is a
    /// building, which each order asks about itself: the groups that orders go by pass over
    /// whoever has fewer than 1 (005de44a, 005deb70, 005dee09, 005dee6a), and so do a computer
    /// player's (`OrderUnit`, 0045cbea, 00442ad8).
    pub(crate) fn owned(&self, player: u8, unit: u32) -> Option<u32> {
        let index = self.index_of(unit)?;
        let found = &self.units[crate::map::index(index)];
        let orderly = found.hit_points > 0 || is_building(self.class_of(found));
        let owned = found.alive && found.owner == player && !found.held && orderly;
        // An id carries the unit's first owner; a scenario can give the unit away since.
        assert!(found.id == unit);
        assert!(!owned || found.alive, "the dead own nothing");
        owned.then_some(index)
    }

    /// As [`World::owned`], but not a frozen unit: whom a computer player's sub-group orders
    /// (`OrderUnit`, slot 57: 0045cbea, and the air's 00442ad8, both reading `+0x33b`).
    pub(crate) fn owned_unfrozen(&self, player: u8, unit: u32) -> Option<u32> {
        let index = self.owned(player, unit)?;
        let found = &self.units[crate::map::index(index)];
        assert!(found.owner == player, "the player's own");
        assert!(!found.held, "on the map");
        (!found.frozen).then_some(index)
    }

    /// A unit's actions for the tick: production, an airport's launches, then its script or
    /// its order.
    pub(crate) fn act(&mut self, index: u32) {
        // What the turn reads of the unit as it starts, field by field.
        let unit = &self.units[crate::map::index(index)];
        assert!(unit.alive, "the living act");
        assert!(!(unit.foundation || unit.frozen || unit.held), "a unit free to act");
        let (id, class, action, order) = (unit.id, unit.class, unit.action, unit.order);
        // Whether it is an airport serving its traffic, as it starts (before its production).
        let launches = action == 0 && self.serves_air_traffic(unit);
        if action != 0 {
            // The transitions, then the class's update (`TickUnit_00547e0e`), which for a
            // building is its production (`EEUCBuilding::UpdateUnit` 00601c1f → 00624df8).
            self.behave(index);
            // Made anew by its own transition (a full garrison's upgrade, `FUN_006147b0`): the
            // update that follows is the old, dead building's, which produces nothing.
            if self.units[crate::map::index(index)].rebuilt {
                return;
            }
            let now = &self.units[crate::map::index(index)];
            if now.alive && now.action != 0 && self.behave_work(index) {
                self.physics_action(index);
            }
            let now = &self.units[crate::map::index(index)];
            if now.alive
                && now.queue_length > 0
                && !crate::tick::starts_production_only(self.class_of(now))
            {
                self.produce(index);
            }
            return;
        }
        // An unscripted building produces as it starts, and an unscripted airport serving its
        // traffic launches its airplanes itself (the port's stand-ins for a script).
        if unit.queue_length > 0 && !crate::tick::starts_production_only(self.class_of(unit)) {
            self.produce(index);
        }
        if launches {
            self.launch_airplane(index);
        }
        use crate::probe::Section;
        let section = match order {
            Order::Idle | Order::Attack { .. } | Order::AttackGround { .. } => Section::Combat,
            Order::Move { .. } => Section::Movement,
        };
        self.mark(section, true);
        match order {
            // An unscripted volcano throws its lava as its script would, and seeks no enemy.
            Order::Idle if self.volcano_class_of(class).is_some() => self.throw_lava(index),
            Order::Idle => self.scan(index),
            Order::Move { goal } => {
                if self.advance(index, (u32::from(goal.0), u32::from(goal.1))) {
                    self.units[crate::map::index(index)].order = Order::Idle;
                }
            }
            Order::Attack { target } => self.attack(index, target),
            Order::AttackGround { point } => self.attack_ground(index, point),
        }
        self.mark(section, false);
        let now = &self.units[crate::map::index(index)];
        assert!(now.id == id || now.rebuilt, "the same unit, or rebuilt as a new one");
    }

    fn attack(&mut self, index: u32, target: u32) {
        // A frozen unit is no target, nor one that stands with no hit points: the attack ends, as
        // on a dead one.
        let Some(target_index) = self.index_of(target).filter(|t| {
            let target = &self.units[crate::map::index(*t)];
            target.alive && target.standing() && !target.frozen && !target.held
        }) else {
            self.units[crate::map::index(index)].order = Order::Idle;
            return;
        };
        assert_ne!(index, target_index, "orders never target their own unit");
        // The fields read, not the two units: every attacker asks every tick.
        let (attacker, defender) =
            (&self.units[crate::map::index(index)], &self.units[crate::map::index(target_index)]);
        let (attacker_class, defender_class) = (self.class_of(attacker), self.class_of(defender));
        let (dx, dy) = (defender.x - attacker.x, defender.y - attacker.y);
        let reach = attacker_class.range
            + attacker_class.outer_collision_sphere
            + defender_class.outer_collision_sphere;
        let (target_at, goal, reload) =
            ((defender.x, defender.y), defender.tile(), attacker.reload_milliseconds);
        if dx * dx + dy * dy > reach * reach {
            let unit = &mut self.units[crate::map::index(index)];
            if unit.waypoint_count == 0 || unit.waypoint_next >= unit.waypoint_count {
                unit.waypoint_count = 0;
            }
            self.mark(crate::probe::Section::Movement, true);
            self.advance(index, goal);
            self.mark(crate::probe::Section::Movement, false);
            return;
        }
        // In range: turn toward the target, and fire once it is inside the arc
        // (`crate::facing`).
        if !self.face_to_fire(index, target_at) || reload != 0 {
            return;
        }
        // The attack starts; the shot goes now if the swing starts on its release frame, else
        // when it crosses it (`crate::animation`).
        if self.begin_attack(index) {
            self.strike(index, target_index);
        }
        let unit = &self.units[crate::map::index(index)];
        let reload = self.class_of(unit).reload_milliseconds;
        assert!(unit.reload_milliseconds != 0 || reload == 0, "it reloads");
    }

    /// One tick of an ordered unit turning toward `point` before firing; true when the point is
    /// inside its firing arc after the turn. Airplanes aim by flying and always may fire.
    fn face_to_fire(&mut self, index: u32, point: (f32, f32)) -> bool {
        let class = self.class_of(&self.units[crate::map::index(index)]);
        let (unit_class, present) = (class.unit_class, class.present);
        if crate::physics::model(unit_class) == crate::physics::Model::Airplane {
            return true;
        }
        self.turn_toward(index, point);
        let unit = &self.units[crate::map::index(index)];
        let inside = self.inside_arc(unit, point);
        assert!(unit.alive, "the living turn");
        assert!(present, "a class of the rules");
        assert!(unit.yaw.is_finite(), "a facing");
        inside
    }

    /// A command from `player` for its unit `unit` to attack the ground at `tile`
    /// (`EEUGAttackGround`, `notes/actions.md` 5.1); ignored unless the unit is the player's,
    /// its class can attack the ground (`class+0x5f6`) and the tile is on the map. A scripted
    /// unit takes it as its only goal and starts with PrepareToMove.
    pub(crate) fn order_attack_ground(&mut self, player: u8, unit: u32, tile: (u16, u16)) {
        self.order_attack_ground_queued(player, unit, tile, false);
    }

    /// As [`World::order_attack_ground`]; with `queued`, appended behind a scripted unit's goal.
    pub(crate) fn order_attack_ground_queued(
        &mut self,
        player: u8,
        unit: u32,
        tile: (u16, u16),
        queued: bool,
    ) {
        // A held airplane takes its launch goals (`crate::air_dispatch`).
        if self.attack_ground_held(player, unit, tile, queued) {
            return;
        }
        let Some(index) = self.reached(player, unit) else { return };
        let side = self.map.side();
        let class = *self.class_of(&self.units[crate::map::index(index)]);
        if !class.can_attack_ground || u32::from(tile.0) >= side || u32::from(tile.1) >= side {
            return;
        }
        if self.units[crate::map::index(index)].action != 0 {
            let target = self.ground_target(player, tile);
            let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            if self.give_order(index, goal, queued) {
                self.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
            }
            return;
        }
        let unit = &mut self.units[crate::map::index(index)];
        unit.order = Order::AttackGround { point: tile };
        unit.waypoint_count = 0;
        assert!(unit.alive, "the living take orders");
        assert!(class.can_attack_ground, "only a class that can");
    }

    /// One tick of an attack on the ground: close to range, then fire when reloaded. The
    /// order lasts until another replaces it (`notes/actions.md` 5.1).
    fn attack_ground(&mut self, index: u32, point: (u16, u16)) {
        if !self.ground_in_range(index, point) {
            let unit = &mut self.units[crate::map::index(index)];
            if unit.waypoint_count == 0 || unit.waypoint_next >= unit.waypoint_count {
                unit.waypoint_count = 0;
            }
            if self.advance(index, (u32::from(point.0), u32::from(point.1))) {
                // As close as it can get, and still short: the order ends.
                self.units[crate::map::index(index)].order = Order::Idle;
            }
            return;
        }
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "the living attack");
        let centre = (f32::from(point.0) + 0.5, f32::from(point.1) + 0.5);
        if !self.face_to_fire(index, centre) || unit.reload_milliseconds != 0 {
            return;
        }
        if self.begin_attack(index) {
            let aim = self.ground_goal_point(point, crate::behavior::Point::Centre);
            self.strike_ground(index, aim);
        }
        let reload = self.class_of(&unit).reload_milliseconds;
        let timer = self.units[crate::map::index(index)].reload_milliseconds;
        assert!(timer != 0 || reload == 0, "it reloads");
    }

    /// One gather action: a living resource (an animal, or a tree still standing) is struck
    /// first; otherwise one unit moves from the resource to the gatherer. Then the timer is
    /// re-armed with the slot's time, keeping this tick's overshoot so the rate is exact.
    pub(crate) fn gather_once(&mut self, index: u32, resource_index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let resource = self.units[crate::map::index(resource_index)];
        let kind = self.resource_type_of(&resource);
        let Some(slot) = gather_slot((self.class_of(&resource), resource.class), kind, &class)
        else {
            self.units[crate::map::index(index)].order = Order::Idle;
            return;
        };
        // A Farm is never struck: its hit points are a building's, and every action takes food
        // from it (`EEUGGather::virtual_29` 00611801, `notes/citizens.md` 5.2).
        if resource.alive && resource.hit_points > 0 && resource.class != FARM {
            // The resource's slot 28, `TakeDamage(gatherer, round(stats attack), 0, 1)`: with
            // morale and calamities, the owner's hook and the kill statistic told player 0,
            // and at no hit points a tree felled, anything else killed (006172bc).
            let strike = u32::try_from(crate::scalar::round_ties_even(class.attack))
                .expect("an attack is not negative");
            self.wound_by(resource_index, strike, unit.id, Some(0));
            let struck = self.units[crate::map::index(resource_index)];
            assert!(struck.hit_points <= resource.hit_points, "a strike never heals");
            assert!(struck.alive == (struck.hit_points > 0), "dead at no hit points");
        } else {
            let kind = u8::try_from(kind).expect("a resource type, 2 to 6");
            let gatherer = &mut self.units[crate::map::index(index)];
            // `AddToLoad` (0061624b) adds one whatever the load's type, which GatherResource's
            // entry (0061029e) made the resource's.
            gatherer.load += 1;
            gatherer.load_type = kind;
            // Every take remembers its resource (`GatherOnce` 00611801 calls
            // `SetLastGatheredResource_005f0224`); a strike does not.
            gatherer.last_gathered = Some(resource.id);
            let taken = &mut self.units[crate::map::index(resource_index)];
            assert!(taken.amount > 0, "gather checks the resource has something left");
            taken.amount -= 1;
            let used_up = taken.amount == 0;
            let simple = self.class_of(&resource).unit_class == 1;
            if used_up && simple {
                self.resource_used_up(resource_index);
            }
        }
        // Every action at a tree asks its forest's regrowth (`GatherOnce` 00611801 calls
        // `TreeGatherRegrowth_00617841` for a class with `+0x619`).
        if self.class_of(&resource).resource_type == 3 {
            self.tree_gathered(resource_index, index);
        }
        let period = self.gather_period(class.gather_milliseconds[slot], kind);
        let period = i32::try_from(period).expect("under 2^31");
        let gatherer = &mut self.units[crate::map::index(index)];
        gatherer.timer_milliseconds = (gatherer.timer_milliseconds + period).max(1);
        assert!(gatherer.timer_milliseconds >= 1);
        assert!(gatherer.load as f32 <= class.carry_capacity.max(1.0), "loads never overflow");
    }

    /// A simple resource (unit class 1) at slot `index` whose amount has just run out
    /// (`FUN_0061724d`): its player's `OnUnitKilled` (0055c397) queues the sectors under it for
    /// the next tick (`FUN_004288a7` with 1, a blocking class standing still), and for a tree,
    /// with the game under way, takes its tile out of its forest (`FUN_004285c6`). Then it is
    /// queued for delete, whatever hit points it has left (a mine, which nobody strikes).
    pub(crate) fn resource_used_up(&mut self, index: u32) {
        let resource = self.units[crate::map::index(index)];
        assert_eq!(resource.amount, 0, "used up");
        assert_eq!(self.class_of(&resource).unit_class, 1, "a simple resource");
        self.queue_sub_sectors(index, true);
        if self.class_of(&resource).resource_type == 3 {
            self.tree_used_up(index);
        }
        if resource.alive {
            self.clear_contacts(index);
        }
        let gone = &mut self.units[crate::map::index(index)];
        (gone.alive, gone.hit_points, gone.corpse) = (false, 0, 0);
        (gone.order, gone.action) = (Order::Idle, crate::death::DEAD);
    }

    /// The tile `unit` keeps (`RTSUnit+0x1c`, `+0x20`; [`Unit::corner`] with its class's size):
    /// the low corner of its footprint, from which a building is listed on its tiles
    /// (`AddBuildingFootprintToTiles_00636b26`). A footprint is square and does not turn.
    pub(crate) fn anchor(&self, unit: &Unit) -> (u32, u32) {
        let size = self.class_of(unit).tile_size;
        let tile = if size <= 1 { unit.tile() } else { unit.corner(size) };
        let kept = unit.kept_tile.is_some();
        assert!(kept || tile.0 <= unit.tile().0, "no farther than its middle");
        assert!(kept || tile.1 <= unit.tile().1, "no farther than its middle");
        tile
    }

    /// The tile an attack goal keeps of its target `unit` ([`World::anchor`]): the one it is made
    /// with (`EEUGAttackUnit` 0060ad45, `+0x34`, `+0x38`) and the one it records each time its
    /// destination is asked (`RecordTargetTile_0060b9d8`), which EnemyUnitMoved compares.
    pub(crate) fn attack_tile(&self, unit: &Unit) -> (u16, u16) {
        let tile = crate::physics::waypoint(self.anchor(unit));
        assert!(u32::from(tile.0) < self.map.side(), "on the map");
        assert!(u32::from(tile.1) < self.map.side(), "on the map");
        tile
    }

    /// A unit's class as its owner has it: the per-player stats, upgrades included.
    pub(crate) fn class_of(&self, unit: &Unit) -> &Class {
        // Asked many times a unit every tick: that upgrades never change a unit's kind is
        // checked with the whole table (`World::check_lookups`), not here.
        self.kind(unit.owner, unit.class)
    }

    /// Whether unit `index` is within `reach` tiles of unit `other`, center to center, allowing
    /// both units' outer collision radii.
    pub(crate) fn within(&self, index: u32, other: u32, reach: f32) -> bool {
        let (a, b) = (&self.units[crate::map::index(index)], &self.units[crate::map::index(other)]);
        let asked = reach;
        let reach = reach
            + self.class_of(a).outer_collision_sphere
            + self.class_of(b).outer_collision_sphere;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        assert!(reach.is_finite());
        assert!(reach >= asked, "collision radii are never negative");
        dx * dx + dy * dy <= reach * reach
    }

    /// Whether a target scan by `scanner` may take `target` for its owner: another player's
    /// always (the stance is the caller's test), the world's (slot 0: trees, rocks, animals,
    /// camera objects) only while it attacks the scanner (`GetTargetWeight_006399ca`, which for
    /// a slot 0 candidate asks `FUN_0062d611` whether the candidate's attack goal targets the
    /// scanner). A scenario's diplomacy may put a player at war with slot 0 (Waterloo does), so
    /// the stance alone would send idle soldiers against the forest. A guard tower (the class
    /// flag `+0x61e`) is refused even an attacking animal.
    pub(crate) fn scannable_owner(&self, scanner: &Unit, target: &Unit) -> bool {
        let tower = crate::computer::targeting::flagged(scanner);
        let may = target.owner != 0 || (!tower && self.attack_goal_on(target, scanner.id));
        assert!(may || target.owner == 0, "only the world's are refused");
        assert!(may || self.units.len() > 1, "two units");
        may
    }

    /// Whether `unit`'s head goal is an attack on the unit `target` (an `EEUGAttackUnit` whose
    /// `+0x30` is it), or, for the port's unscripted unit, its attack order **[port]**.
    pub(crate) fn attack_goal_on(&self, unit: &Unit, target: u32) -> bool {
        let attacking = match unit.goal.target {
            crate::behavior::Target::Unit { id, .. } => id == target,
            _ => matches!(unit.order, Order::Attack { target: ordered } if ordered == target),
        };
        assert!(!attacking || unit.goal.is_some() || unit.order != Order::Idle, "it has a goal");
        attacking
    }

    /// An idle armed unit looks for the nearest enemy it can see every 350 ms of game time,
    /// and attacks it (`FUN_005f0f7e`, `EnemyUnitInLOS`; `notes/combat.md` 3). Only units of
    /// players it is at war with, that can fight back or be fought (a combat type), count.
    /// This scans every unit; the original's spatial buckets are an optimization for later.
    fn scan(&mut self, index: u32) {
        // Every idle unit comes here every tick and most leave at once: the class's fields are
        // read in place and the unit copied only when its timer says to look (the unit and its
        // class are a few hundred bytes each).
        let class = self.class_of(&self.units[crate::map::index(index)]);
        if class.attack <= 0.0 || class.combat_type.is_none() {
            return;
        }
        let sight = class.line_of_sight;
        let tick = self.step_milliseconds_signed();
        let scanner = &mut self.units[crate::map::index(index)];
        scanner.scan_milliseconds -= tick;
        if scanner.scan_milliseconds > 0 {
            return;
        }
        scanner.scan_milliseconds = SCAN_MILLISECONDS;
        assert!(scanner.scan_milliseconds > 0, "the timer re-arms");
        let unit = *scanner;
        let mut nearest: Option<(u32, f32)> = None;
        // The nearest enemy, the lowest slot among equals: what a walk over the table in slot
        // order keeps, so the grid's cells may be visited in any order.
        #[allow(clippy::cast_precision_loss, reason = "a side under 512")]
        let reach = if sight.is_finite() { sight.abs() } else { self.map.side() as f32 };
        self.each_near(crate::lookup::around((unit.x, unit.y), reach), &mut |other, target| {
            if !target.alive || !target.standing() || target.frozen || target.held {
                return;
            }
            // Distance first: most units are out of sight, and the tests are all pure.
            let (dx, dy) = (target.x - unit.x, target.y - unit.y);
            let distance = dx * dx + dy * dy;
            if distance > sight * sight || !self.at_war(unit.owner, target.owner) {
                return;
            }
            // A hidden unit is not seen (`IsUnitVisibleToPlayer_00631b64`, `crate::cloak`).
            if self.hidden_from(target, unit.owner) {
                return;
            }
            if !self.scannable_owner(&unit, target) {
                return;
            }
            if !self.damageable(target.class) {
                return;
            }
            let better = nearest
                .is_none_or(|(slot, best)| distance < best || (distance == best && other < slot));
            if distance <= sight * sight && better {
                nearest = Some((other, distance));
            }
        });
        assert!(nearest.is_none_or(|(slot, _)| slot != index), "nobody is its own enemy");
        if let Some((target, _)) = nearest {
            let found = self.units[crate::map::index(target)];
            assert!(found.alive && self.at_war(unit.owner, found.owner), "only living enemies");
            let id = found.id;
            let attacker = &mut self.units[crate::map::index(index)];
            attacker.order = Order::Attack { target: id };
            attacker.waypoint_count = 0;
            assert_ne!(id, attacker.id, "nobody is at war with itself");
        }
    }

    /// A computer player's foundation (`EECPBuildManager::PlaceBuilding` 0046580a): laid as a
    /// command's is ([`World::lay_order`]), then `unit`'s goals are cleared for a build goal on
    /// it (`computer::build::send_to_site`). Whether it may be built was asked for a Citizen
    /// (`CanBuildTech` 004302e9), and nothing asks it of the citizen chosen, who may be a Female
    /// Citizen. Returns the foundation laid, if any.
    pub(crate) fn place_building(
        &mut self,
        player: u8,
        unit: u32,
        class: u16,
        tile: (u16, u16),
    ) -> Option<u32> {
        let (index, site) = self.lay_order(player, (unit, None), (class, tile))?;
        crate::computer::build::send_to_site(self, unit, site);
        assert!(self.units[crate::map::index(index)].owner == player, "its own citizen");
        assert!(unit != site, "a citizen and its site");
        Some(site)
    }

    /// A command from `player` for its unit `unit` to lay a foundation of `class` with its
    /// corner at `tile` and build it (`EEMBuildUnit::Execute`): the site put first in its build
    /// queue, or, with `appends` (the shift byte), last ([`World::append_site_order`]).
    fn order_build_appended(
        &mut self,
        player: u8,
        unit: u32,
        build: (u16, (u16, u16)),
        appends: bool,
    ) -> Option<u32> {
        let producer = self.units[crate::map::index(self.owned(player, unit)?)].class;
        let (index, site) = self.lay_order(player, (unit, Some(producer)), build)?;
        if appends {
            self.append_site_order(index, site);
        } else {
            self.order_site(index, site, false);
        }
        assert!(self.units[crate::map::index(index)].action != 0, "a scripted builder");
        Some(site)
    }

    /// Lays a foundation of `class` with its corner at `tile` for `player`'s `unit` to build:
    /// refused unless the unit can
    /// build (a work period), the class has a tech `producer`, if asked, makes, the footprint lies
    /// on the grid, and the player can pay, which happens now; a person's command has tested
    /// its tile first ([`World::command_build`]). The foundation starts with one
    /// hit point, the ground levelled under it ([`World::spawn_foundation`]), and Farms pay now,
    /// not on the first builder's action as in the original. Returns the unit's index and the
    /// foundation laid, if any.
    fn lay_order(
        &mut self,
        player: u8,
        (unit, producer): (u32, Option<u16>),
        (class, tile): (u16, (u16, u16)),
    ) -> Option<(u32, u32)> {
        let index = self.owned(player, unit)?;
        let builder = self.units[crate::map::index(index)];
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present)?;
        let tech = crate::techs::find(self.rules.techs, kind.tech_id)?;
        if !self.available(player, tech) {
            return None;
        }
        let size = kind.tile_size.clamp(1, 16);
        let (x, y) = (u32::from(tile.0), u32::from(tile.1));
        let can_build = self.class_of(&builder).work_rate > 0.0;
        // A person's command has tested its one tile (`World::command_build`); a computer
        // player lays its foundation directly (`CreateBuildingFoundation_0062ef8a`) on a site
        // its own search tested, so only a footprint off the grid is refused here.
        let on_grid = x.checked_add(size).is_some_and(|end| end <= self.map.side())
            && y.checked_add(size).is_some_and(|end| end <= self.map.side());
        if !can_build
            || tech.object != i32::from(class)
            || producer.is_some_and(|p| !tech.produced_by(p))
            || !on_grid
        {
            return None;
        }
        let tech = *tech;
        // Every builder runs its unit script; a unit with none builds nothing.
        let scripted = self.units[crate::map::index(index)].action != 0;
        if !scripted {
            return None;
        }
        let site = self.lay_foundation(player, (class, &tech), tile)?;
        assert!(scripted, "a scripted builder");
        Some((index, site))
    }

    /// `CreateBuildingFoundation_0062ef8a` for `player`: the foundation of `class` (made by
    /// `tech`) with its corner at `tile`, paid now unless it is a Farm, with one hit point; a
    /// granary sends its replant. None when the footprint leaves the grid **[port]** or the
    /// player cannot pay.
    pub(crate) fn lay_foundation(
        &mut self,
        player: u8,
        (class, tech): (u16, &crate::techs::Tech),
        tile: (u16, u16),
    ) -> Option<u32> {
        let kind = self.rules.classes.get(usize::from(class)).filter(|c| c.present)?;
        let size = kind.tile_size.clamp(1, 16);
        let (x, y) = (u32::from(tile.0), u32::from(tile.1));
        let on_grid = x.checked_add(size).is_some_and(|end| end <= self.map.side())
            && y.checked_add(size).is_some_and(|end| end <= self.map.side());
        if !on_grid {
            return None;
        }
        // A farm is paid on its first builder's first action instead (`notes/economy.md` 3.2).
        let paid_later = class == FARM;
        let before = self.players[usize::from(player)].stockpile;
        if !paid_later && !self.pay_tech(player, tech, &self.price(player, class, tech)) {
            return None;
        }
        assert!(
            !paid_later || self.players[usize::from(player)].stockpile == before,
            "a farm waits"
        );
        let half = size as f32 * 0.5;
        let site = self.spawn_foundation(player, class, (x as f32 + half, y as f32 + half)).ok()?;
        let placed = self.index_of(site).expect("just spawned");
        assert_eq!(self.units[crate::map::index(placed)].owner, player);
        self.place_foundation(player);
        // A granary laid sends its replant as the local player's input
        // (`CreateBuildingFoundation_0062ef8a`, `crate::local_input`).
        if GRANARIES.contains(&class) {
            self.post_replant(site);
        }
        Some(site)
    }

    /// A player's gather order as `EEActiveGroup::DispatchGoal` (005dd463, its group action
    /// 4004 branch, 0x005dd7b9) gives it to a scripted member (`+0x335`): when the resource's
    /// anchor tile (`+0x1c`, `+0x20`) lies outside the member's zone
    /// (`IsTileInUnitZone_004256be`), the member takes a location goal at that tile's corner (the
    /// integers as floats, no half added) and PrepareToMove (8000), or, shift-queued behind a
    /// goal (`+0xb5`), has it appended (`FUN_004412d4`), in place of the gather goal. Returns
    /// whether the zone branch took it. A build or repair order never comes here: it goes
    /// through the build queue (`EEMRepairUnit::Execute` 004bb27c, [`World::order_construct`]).
    fn gather_outside_zone(&mut self, index: u32, resource: &Unit, queued: bool) -> bool {
        let member = self.units[crate::map::index(index)];
        assert!(member.action != 0, "a scripted member");
        assert!(resource.amount > 0, "a resource with something left (felled or dead counts)");
        let size = self.class_of(resource).tile_size.clamp(1, 16);
        let tile = resource.corner(size);
        if self.tile_in_unit_zone(&member, tile) {
            return false;
        }
        let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return false };
        #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
        let point = crate::behavior::Point::exact(tile.0 as f32, tile.1 as f32, 0.0);
        let facing = crate::behavior::Facing::NONE;
        let target = crate::behavior::Target::Location { x, y, point, facing };
        let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
        if queued && member.goal.is_some() {
            self.append_goal(index, goal);
        } else {
            self.push_goal(index, goal, false);
            self.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
        }
        assert!(self.units[crate::map::index(index)].goal.is_some(), "a goal given or kept");
        true
    }

    /// A command from `player` for its unit `unit` to help build the foundation `target`.
    pub(crate) fn order_construct(&mut self, player: u8, unit: u32, target: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        // A citizen also repairs a damaged finished building (the build goal serves both,
        // `EEUGBuildRepair`); a unit with no script builds nothing.
        let scripted = self.units[crate::map::index(index)].action != 0;
        if !scripted {
            return;
        }
        // A gate's damage is its head's (`crate::chains`), whichever part is named.
        let head = self.index_of(target).map(|at| self.chain_head(at));
        let damaged = head.is_some_and(|at| {
            let head = &self.units[crate::map::index(at)];
            head.hit_points < self.kind(head.owner, head.class).hit_points
        });
        let site = self
            .unit(target)
            .copied()
            .filter(|s| s.alive && s.owner == player && (s.foundation || damaged));
        if site.is_none() || self.class_of(&self.units[crate::map::index(index)]).work_rate <= 0.0 {
            return;
        }
        assert!(scripted, "a scripted builder");
        self.order_site(index, target, true);
        assert!(site.is_some_and(|s| s.owner == player), "players build only their own sites");
    }

    /// A construct order shift-queued behind a scripted citizen's goal (with the flag `+0xb5`):
    /// the build goal on the site is appended to its goal queue, the build queue left alone. The
    /// caller has checked that the citizen has a goal.
    pub(crate) fn order_construct_queued(&mut self, player: u8, unit: u32, target: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        let site = self.unit(target).copied().filter(|s| {
            let damaged = s.hit_points < self.kind(s.owner, s.class).hit_points;
            s.alive && s.owner == player && (s.foundation || damaged)
        });
        if site.is_none() || self.class_of(&self.units[crate::map::index(index)]).work_rate <= 0.0 {
            return;
        }
        assert!(self.units[crate::map::index(index)].goal.is_some(), "a goal to queue behind");
        let order =
            crate::behavior::Goal { target: self.build_target(target), player: true, attempts: 0 };
        self.append_goal(index, order);
        assert!(self.units[crate::map::index(index)].action != 0, "a scripted citizen");
    }

    /// The builders counted on `site` (its chain's head's `+0x274`): the build goals, at the
    /// head of a living unit's queue or behind it, on a part of the same chain that count
    /// themselves ([`crate::behavior::Work::counted`]). The original raises the count at a
    /// goal's first action (`EEUGBuildRepair::virtual_29` 0060d7a5) and lowers it when the site
    /// is finished (`BuildingRepaired` 0060bd19) or the goal is destroyed (0060bc04, with the
    /// unit's goals when it dies), so the goals that count themselves are the count, derived
    /// here rather than kept, but for what a rebuild left over ([`Unit::builders_kept`]).
    pub(crate) fn builders_counted(&self, site: u32) -> u32 {
        let Some(at) = self.index_of(site) else { return 0 };
        let kept = self.units[crate::map::index(self.chain_head(at))].builders_kept;
        let goals = self.builders_with_goals(site);
        let count = goals.saturating_add_signed(i32::from(kept));
        assert!(kept != 0 || count == goals, "the goals alone");
        assert!(kept <= 0 || count >= goals, "and what was left over");
        count
    }

    /// The build goals that count themselves on `site`'s chain and name its head: those whose end
    /// lowers the head's count (0060bc04). One that names another part is in the head's
    /// remainder ([`World::builder_moved`]).
    pub(crate) fn builders_with_goals(&self, site: u32) -> u32 {
        let Some(at) = self.index_of(site) else { return 0 };
        let head = self.chain_head(at);
        let named = self.units[crate::map::index(head)].id;
        let on = |goal: &crate::behavior::Goal| match goal.target {
            crate::behavior::Target::Build { site: s, work, .. } => work.counted && s == named,
            _ => false,
        };
        let mut builders = 0u32;
        // Asked at every build and repair step: only the units made are looked through.
        for (_, unit) in self.kept_units().filter(|(_, u)| u.alive || self.strands_later(u.id)) {
            let goals = core::iter::once(&unit.goal).chain(self.goals_queued(unit));
            let counted = goals.filter(|g| on(g)).count();
            builders += u32::try_from(counted).expect("a bounded queue");
        }
        assert!(builders == 0 || self.unit_count > 0, "builders are units");
        assert!(head < self.unit_count, "a unit of the table");
        builders
    }

    /// A builder counted on the chain of the unit at `at` names its part `to`, where it named
    /// `from` (or was not counted, `None`). `EEUGBuildRepair::DoWorkStep` (0060d7a5) raises the
    /// count of the chain's head, up `+0x1cc`, but the goal's destructor (0060bc04) lowers that
    /// of the unit it names, a part's, which holds none. So a builder that worked through a
    /// gate's end part counts on the gate for good, and the head's remainder holds it.
    ///
    /// ORIGINAL BUG: every such builder that leaves slows the gate's later repairs.
    pub(crate) fn builder_moved(&mut self, at: u32, from: Option<u32>, to: u32) {
        assert!(at < self.unit_count, "a unit of the table");
        let head = self.chain_head(at);
        let unit = &mut self.units[crate::map::index(head)];
        let derived = from == Some(unit.id);
        let derives = to == unit.id;
        if derives && from.is_some() && !derived {
            unit.builders_kept = unit.builders_kept.saturating_sub(1);
        } else if !derives && (derived || from.is_none()) {
            unit.builders_kept = unit.builders_kept.saturating_add(1);
        }
        assert!(unit.builders_kept > i16::MIN, "no overflow");
    }

    /// The builders working on `site` as the build and repair steps count them (site `+0x274`):
    /// none when the one at work counted itself on a wall piece that a gate took the place of,
    /// other than the middle one (0060d7a5 reads the head's count, and a goal counts itself once).
    fn builders_on(&self, site: u32) -> f32 {
        let builders = self.builders_counted(site);
        let counted = f32::from(u16::try_from(builders.min(1000)).expect("bounded"));
        assert!(counted >= 0.0, "a count");
        assert!(counted <= 1000.0, "a bounded crowd");
        counted
    }

    /// `builder` is about to count itself on the chain of the unit at `at`. The original's count
    /// never goes below 0 (0060bc04 and 0060bd19 lower one above it alone), so a remainder below
    /// what the goals make up is from a builder counted off a count of 0, and is forgotten.
    pub(crate) fn builders_level(&mut self, at: u32) {
        assert!(at < self.unit_count, "a unit of the table");
        let head = self.chain_head(at);
        let unit = self.units[crate::map::index(head)];
        if unit.builders_kept < 0 {
            let goals = crate::rebuilt::kept_count(self.builders_with_goals(unit.id));
            self.units[crate::map::index(head)].builders_kept = unit.builders_kept.max(-goals);
        }
        assert!(self.units[crate::map::index(head)].builders_kept >= unit.builders_kept);
    }

    /// The hit points one action of `builder` restores to a finished building (`FUN_0060bf56`,
    /// `notes/economy.md` 3.3): the builder's own repair rate (its stats `+0x140`, an integer:
    /// `fild`, `fmul` 0.01, `fimul` the building's maximum, stored as `f32`) rounded up; then
    /// `3 / (n + 2)` for `n` builders (`fild`, `fadd` 2, `fdivr` 3, `fimul` the first, stored)
    /// rounded up; at least 1, and at most what is missing. Every building's own rate in the
    /// user's data is 0, a citizen's 1, so the building's rate would repair nothing. With no
    /// builder counted ([`World::builders_on`]) the share is 3 halves; the `preview` of an action
    /// counts one at least.
    pub(crate) fn repair_step(&self, site_index: u32, builder_index: u32, preview: bool) -> u32 {
        use crate::scalar::X87;
        let site = self.units[crate::map::index(site_index)];
        let builder = self.units[crate::map::index(builder_index)];
        if let Some(missing) = self.instant_share(builder.owner, site_index) {
            return missing;
        }
        let maximum = self.kind(site.owner, site.class).hit_points;
        let rate = self.kind(builder.owner, builder.class).repair_rate.clamp(0.0, 10_000.0);
        let per = X87::load(rate) * 0.01f32 * X87::load_double(f64::from(maximum));
        let per = crate::scalar::ceiling(per.store().clamp(0.0, 8_000_000.0));
        let least = if preview { 1.0f32 } else { 0.0 };
        let builders = X87::load(self.builders_on(site.id).max(least));
        let scaled = 3.0f32 / (builders + 2.0f32) * X87::load_double(f64::from(per));
        let scaled = crate::scalar::ceiling(scaled.store().clamp(0.0, 8_000_000.0)).max(1);
        let missing = maximum.saturating_sub(site.hit_points).saturating_add(site.sunk);
        let gained = u32::try_from(scaled).expect("at least 1").min(missing);
        assert!(gained <= missing, "never past full health");
        assert!(per >= 0 && scaled >= 1, "repairs never harm, and restore at least one");
        assert!(gained >= 1 || missing == 0, "a repair of a hurt building restores something");
        gained
    }

    /// Whether `player`'s instant-build cheat is on (`EEPlayer+0xb41`, `crate::cheats`): its
    /// productions start at 1 ms and finish on their next tick, and its builders' actions
    /// restore every missing hit point.
    pub(crate) fn instant_build(&self, player: u8) -> bool {
        let index = usize::from(player);
        assert!(index < PLAYER_COUNT_MAX, "a player slot");
        let on = self.players[index].instant_build;
        assert!(!on || self.players[index].present, "only a player in the game cheats");
        on
    }

    /// One build or repair action of a builder of `owner` under the instant-build cheat
    /// (`ComputeBuildProgress` 0060bf56, the builder's owner's `+0xb41`): every hit point the
    /// site `site_index` is missing; `None` without the cheat.
    pub(crate) fn instant_share(&self, owner: u8, site_index: u32) -> Option<u32> {
        if !self.instant_build(owner) {
            return None;
        }
        let site = self.units[crate::map::index(site_index)];
        let maximum = self.kind(site.owner, site.class).hit_points;
        let missing = maximum.saturating_sub(site.hit_points).saturating_add(site.sunk);
        assert!(site.sunk > 0 || missing <= maximum, "at most the whole");
        assert!(site.hit_points + missing >= maximum, "to full health");
        Some(missing)
    }

    /// The hit points one action of a builder whose work period is `period` adds to the
    /// foundation `site_index` (`ComputeBuildProgress` 0060bf56, `notes/citizens.md` 5.3), on
    /// the x87 stack as the original orders it: `n` (the builders) and the maximum are stored
    /// as `f32`; the tech node's build time (`fild`) times the site's time multiplier (stats
    /// `+0x94`, one less the class's time cut) times `3 / (n + 2)` divides the maximum, stored
    /// (`T` in the notes, inverted); the period (`fild`) times that over `n`, stored, rounded
    /// up; at most the maximum, at least 1, and at most what is missing. With no builder counted
    /// ([`World::builders_on`]) the share is divided by 0, and its rounding (`fistp` of an
    /// infinity, then one more) leaves the least, 1.
    pub(crate) fn build_step(&self, site_index: u32, period: f32) -> u32 {
        use crate::scalar::X87;
        let site = self.units[crate::map::index(site_index)];
        let kind = self.kind(site.owner, site.class);
        let maximum = kind.hit_points;
        let build = crate::techs::find(self.rules.techs, kind.tech_id)
            .map_or(1, |t| t.build_milliseconds.max(1));
        let builders = self.builders_on(site.id);
        #[allow(clippy::cast_precision_loss, reason = "fild of a maximum under 2^24")]
        let most = maximum.min(8_000_000) as f32;
        let multiplier = 1.0f32 - kind.time_cut;
        let time = X87::load_double(f64::from(build)) * multiplier;
        let share = 3.0f32 / (X87::load(builders) + 2.0f32);
        let per = (most / (time * share)).store();
        let gain = (X87::load(period) * per / builders).store();
        let gain = if builders < 1.0 { 0.0 } else { gain };
        let gain = if gain.is_finite() { gain.clamp(0.0, 8_000_000.0) } else { 8_000_000.0 };
        let gain = u32::try_from(crate::scalar::ceiling(gain)).expect("not negative");
        let gain = gain.min(maximum).max(1);
        let missing = maximum.saturating_sub(site.hit_points).saturating_add(site.sunk);
        assert!(builders >= 0.0, "a count");
        assert!(missing > 0, "a foundation is missing hit points");
        gain.min(missing)
    }

    pub(crate) fn elevation(
        &self,
        attacker: &Unit,
        defender: &Unit,
        attacker_class: &Class,
        defender_class: &Class,
    ) -> f32 {
        let ground =
            crate::combat::elevation_applies(attacker_class.unit_class, defender_class.unit_class);
        let bonus = self.elevation_bonus[usize::from(attacker.owner)];
        let difference = X87::load(attacker.z) - defender.z;
        let factor = self.rules.combat.elevation(difference, ground, bonus);
        assert!(factor.is_finite());
        assert!(factor >= 0.0, "elevation scales damage, never inverts it");
        factor
    }

    /// Kills unit `index` with its animation, and with it the parts chained after it
    /// ([`World::kill_as`], [`Killed::Dying`]).
    pub(crate) fn kill(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.kill_as(index, Killed::Dying);
        assert!(!self.units[crate::map::index(index)].alive, "killed");
    }

    /// Kills unit `index` as `how` says, then each unit chained after it in turn
    /// (`EEComplexUnit::Kill` 005ed43f ends its action's entry by calling the slot 24 `Kill` of
    /// the unit at `+0x1d0` with its own first flag and the other two clear, 005ed61d). A part
    /// at exactly 0 hit points, dead or standing ([`Unit::spent`]), does nothing and passes
    /// nothing on (005ed46b, `+0x3c` other than 0, holds the whole body), so the walk stops
    /// there: a site's piece its builders left so stands on, and those after it. A
    /// dead part that builders have given hit points since ([`World::killed_again`]) goes on.
    pub(crate) fn kill_as(&mut self, index: u32, how: Killed) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.kill_alone_as(index, how);
        let parts = if how == Killed::Dying { Killed::Dying } else { Killed::Gone };
        let mut at = index;
        for _ in 0..crate::chains::CHAIN_MAX {
            let Some(next) = self.chain_next(at) else { break };
            let part = self.units[crate::map::index(next)];
            if part.signed_hit_points() == 0 {
                break;
            }
            at = next;
            if part.alive {
                self.units[crate::map::index(at)].hit_points = 0;
                self.kill_alone_as(at, parts);
            } else {
                self.killed_again(at, parts);
            }
        }
        assert!(!self.units[crate::map::index(at)].alive, "the chain's last fell");
    }

    /// A part already dead, but with hit points again: a site's builders raise every part of its
    /// chain, a runway piece its owner deleted among them, and `EEComplexUnit::Kill` (005ed43f)
    /// looks at the hit points alone (005ed46b). So it dies a second time when its site does: its
    /// hit points go, it leaves its owner's towns, and its body starts Dying again. One deleted
    /// in between is part of no chain (`+0x1cc`, cleared by 005e91c3), so it was counted among
    /// the units that keep its owner in the game as it was gained, and is taken off again and
    /// counted as a loss. The rest of a first death is not repeated: a runway piece, the one
    /// part builders raise, has no passengers, goals or production.
    pub(crate) fn killed_again(&mut self, index: u32, how: Killed) {
        let part = self.units[crate::map::index(index)];
        assert!(!part.alive, "dead before");
        assert!(part.hit_points > 0, "and with hit points again");
        // `EEUnit::Kill` (00616c31) takes up what it sees with its hit points, then lays down
        // what it sees without them (`crate::sight`).
        self.sight(index, false);
        self.units[crate::map::index(index)].hit_points = 0;
        self.sight(index, true);
        self.keeper_killed(&part);
        if how == Killed::Dying && part.container == 0 {
            self.count_loss(index);
        }
        // `OnUnitKilled` (0055c397) once more: one finished with its site while it lay dead joined
        // a town then ([`World::finish_parts`]), and leaves it now.
        self.queue_sub_sectors(index, true);
        if how != Killed::HandedPiece {
            self.town_lost(index);
        }
        if part.corpse == 0 {
            return;
        }
        if how == Killed::Dying {
            self.fall(index);
        } else {
            self.dead_at_once(index);
        }
    }

    /// A tree or other simple object of unit class 0 or 1 struck to no hit points: its
    /// `EEUnit::TakeDamage` (006172bc, 00617598..006175a8) only empties its hit points and
    /// never calls `EEUnit::Kill`, so nothing of a death happens: no effect or sound, no body,
    /// its player's `OnUnitKilled` (0055c397) not called and its sectors not queued
    /// (`FUN_004288a7`). It stands as it did until its wood or other resource runs out
    /// (`FUN_0061724d`, [`World::resource_used_up`]); an ambient object, which has none, stands
    /// for good ([`World::felled`]).
    pub(crate) fn fell(&mut self, index: u32) {
        let felled = self.units[crate::map::index(index)];
        assert!(felled.alive && felled.hit_points == 0, "struck to nothing");
        assert!(!is_complex(self.class_of(&felled), felled.class), "a simple object");
        // Its contacts are the port's lookup, which holds only the living.
        self.clear_contacts(index);
        let unit = &mut self.units[crate::map::index(index)];
        (unit.alive, unit.corpse, unit.order) = (false, 0, Order::Idle);
        if unit.action == crate::death::DEAD {
            unit.action = 0;
        }
        assert!(self.units[crate::map::index(index)].action != crate::death::DEAD, "it stands");
    }

    /// Whether `unit`'s hit points are as they may be ([`Unit::sound_health`]).
    pub fn sound(&self, unit: &Unit) -> bool {
        let building = is_building(self.class_of(unit));
        assert!(usize::from(unit.class) < self.rules.classes.len(), "a class of the rules");
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
        unit.sound_health(building)
    }

    /// Unit `index`, about to be killed, takes up what it sees as it stood until then
    /// (`EEUnit::Kill` 00616c31, before it empties the hit points); what it counted on its tiles.
    /// Its killer has emptied its hit points already, but not those of a building that stood
    /// below 0 ([`Unit::spent`]), which had been letting everyone through and takes up no more
    /// than its footprint. One at exactly 0 is never killed (005ed46b).
    fn leaves_as_it_stood(&mut self, index: u32) -> Option<crate::rosters::Blocker> {
        self.fog_before_kill(index);
        let at = crate::map::index(index);
        let emptied = self.units[at].hit_points;
        if self.units[at].sunk == 0 {
            self.units[at].hit_points = emptied.max(1);
        }
        self.sight(index, false);
        let blocked = self.blocker_of(index);
        self.units[at].hit_points = emptied;
        assert!(self.units[at].alive, "not killed yet");
        assert!(blocked.is_none() || !self.units[at].held, "only one on the map blocks");
        blocked
    }

    /// Kills unit `index` alone, its chain left out ([`World::kill_as`]).
    pub(crate) fn kill_alone_as(&mut self, index: u32, how: Killed) {
        assert!(self.units[crate::map::index(index)].alive);
        // An Airport leaves its air traffic control as it dies (`UnregisterAirport` 00543a92), a
        // carrier only at its owner's upkeep ([`World::in_air_control`]). Its hit points are
        // already gone, so this is `serves_air_traffic` without them.
        let dying = self.units[crate::map::index(index)];
        // Its owner's `OnUnitKilled` (0055c397) takes it off the count that keeps the owner in
        // (`crate::keep_alive`), whatever kind of kill.
        self.keeper_killed(&dying);
        let served = self.class_of(&dying).airport
            && !(dying.foundation || dying.frozen || dying.held)
            && dying.registered != crate::air_controls::LEFT
            && !(dying.registered != 0 && self.leaves_at_upkeep(&dying));
        // `EEComplexUnit::Kill` (005ed43f) clears its goal queues, which destroys its attack
        // goals (`crate::crowding`); the port keeps them for the dying actions.
        self.goals_dropped(index);
        let still_awaited = self.dead_still_awaited(index, how);
        // `EEComplexUnit::Kill` (005ed43f) activates an inert class's unit, so that it plays out
        // its death; one made or rebuilt this tick has no id yet (`+0x24` -1, set by
        // `Reset_00628cdd`), which `ActivateUnit` (00530896) refuses: its `AddUnit` at the
        // tick's end asks for it instead (`World::rebuilt_joins`). A simple
        // unit (`EEUnit::Kill` 00616c31) is never active.
        let complex = is_complex(self.class_of(&dying), dying.class);
        let inert = complex && self.class_of(&dying).inert;
        if inert && !self.waits_to_be_added(index) {
            self.request_join(index);
        }
        let blocked = self.leaves_as_it_stood(index);
        let unit = &mut self.units[crate::map::index(index)];
        (unit.alive, unit.sunk) = (false, 0);
        unit.order = Order::Idle;
        // A building with no hit points lets everyone through at once (005ec317).
        self.blocking_changed(index, blocked);
        // `EEUnit::Kill` (00616c31) lays the body's sight down once its hit points are gone:
        // its footprint, until its deletion takes it up (`crate::sight`).
        self.sight(index, true);
        // `EEComplexUnit::Kill` 005ed43f drops its graph search, and `EEPlayer::OnUnitKilled`
        // 0055c397 queues the sectors a blocking unit stood on for the next tick.
        self.cancel_routes(dying.id);
        // Its tile search goes too (`RemoveUnitRequests_004a35aa(u, 1)`, 005ed4ff), at once, so
        // the queue's length, which sizes the next bounded searches, no longer counts it.
        self.remove_path_requests(dying.id);
        self.killed_tree_gone(index);
        self.queue_sub_sectors(index, true);
        // Only a kill with its animation is a loss, and only of a unit no chain holds (`+0x1cc`
        // clear, 005ed4a3), so a gate counts once; a simple unit's never is.
        if how == Killed::Dying && complex && dying.container == 0 {
            self.count_loss(index);
        }
        // A building leaves its owner's towns, which resync their patrol points
        // (`RemoveBuildingFromTowns_00559eca`, from `EEPlayer::OnUnitKilled` 0055c397;
        // `crate::town_list`). A computer player's own `OnUnitKilled` (0043f736) calls that
        // first (0043f745) and its managers after (0043f75e), so what the building was making
        // is asked for again at the town nearest it once it is gone, never at the one its loss
        // emptied.
        if how != Killed::HandedPiece {
            self.town_lost(index);
        }
        // `OnUnitKilled` takes a wall that dies unfinished off its owner's repair sites, and a
        // computer player's lets its resource centers' drop site go (`ForgetBuilding` 00488a74).
        self.drop_repair_site(index);
        self.centers_lost(index);
        // The civilization manager's loss hook (`CivManagerOnUnitAttacked_0046e246`, 0043f75e)
        // comes before the combat manager's: a computer player's unit manager forgets the unit
        // first (`RequeueDeadUnit` 00490866), so an answer to its death no longer counts it.
        self.computer_lost(index);
        // Then the hook hands a building or wall piece to the wall manager (`FUN_00499c79`),
        // unless the unit is being replaced; then the combat manager counts a citizen's death
        // (`CombatHookOnUnitAttacked_00471f8e`), which a same-owner replacement
        // (`AttackPairRelation_00546478` 1) skips too.
        if !how.silent() {
            self.wall_unit_lost(index);
        }
        if !matches!(how, Killed::Replaced | Killed::HandedPiece) {
            self.note_lost_to_attack(index);
            // Then the exploration manager forgets it (`FUN_0047b2f9`).
            self.explorer_lost(index);
        }
        let unit = &mut self.units[crate::map::index(index)];
        // A dying unit leaves every selection (`EEPlayer::RemoveUnitFromSelection` 00559e80,
        // from the dying action's entry 0061ad41).
        unit.selected = 0;
        // A destroyed garrison's count is cleared; nobody comes out (`FUN_005eb0c4`).
        unit.garrison = 0;
        // `MarkUnitOffMap_005331a9`, as `World::mark_off_map` for the living.
        (unit.order_code, unit.blocked_ms) = (0, 0.0);
        // One a priest converted is in the sets that wait for it until the tick's end
        // (`World::converted_leave_loads`).
        if how != Killed::Converted {
            unit.garrison_into = None;
            unit.awaited_by = still_awaited;
        }
        unit.ferry = crate::transport::Ferry::None;
        // `EEComplexUnit::Kill` (005ed43f) lets go of the last gathered resource.
        unit.last_gathered = None;
        // Its kill empties the area effects it receives (005ed6b4 to 005ed6cb) without the slot
        // 14 that gives back its class's cloak, so a body fallen under a cloak stays cloaked,
        // and hidden if it was, until it is deleted (`crate::cloak`).
        (unit.morale, unit.morale_from) = (0, 0);
        (unit.shielded, unit.cloak_range) = (0, 0);
        // `EEUnit::Kill` (00616c31) empties the resource word (`u+0x40`) of a citizen or a
        // fishing boat (unit classes 6 and 22), whose load it is, and of a Farm (object 0x2a),
        // so their bodies have nothing to rot.
        // So does a building's Dying entry (00601204), whatever the building.
        let class = &self.rules.classes[usize::from(dying.class)];
        let empties = [6, FISHING_BOAT_CLASS].contains(&class.unit_class);
        let spoils = dying.class == FARM || is_building(class) && how == Killed::Dying;
        let unit = &mut self.units[crate::map::index(index)];
        if empties {
            unit.load = 0;
        }
        if spoils {
            unit.amount = 0;
        }
        assert_eq!(unit.hit_points, 0);
        // `EEComplexUnit::Kill` (005ed43f) clears the production queue before the contacts.
        if self.units[crate::map::index(index)].queue_length > 0 {
            // A computer player's unit manager asks again for the units it loses here
            // (`RequeueDeadUnit` 00490866's second part).
            self.note_lost_producer(index);
            // One the load strands keeps its queue until its player is there to be asked
            // (`World::settle_stranded`).
            if self.recording.stranding != Some(dying.owner) {
                self.ruin_keeps_production(index);
            }
        }
        // `EEComplexUnit::Kill` (005ed43f) leaves every contact's list (`ClearContacts_005e960d`).
        self.clear_contacts(index);
        // A transport's passengers die with it, before its own death action (`FUN_005eb000`,
        // 005ed562).
        if self.class_of(&self.units[crate::map::index(index)]).transport_capacity > 0 {
            self.sink(index);
        }
        // An Airport leaves its control, and its landings are sent on or crash, before its own
        // death action (`UnregisterAirport` 00543a92, 005ed5f0).
        if served {
            let unit = self.units[crate::map::index(index)];
            self.unregister_airport(unit.id, self.anchor(&unit));
        }
        if how == Killed::Dying && complex {
            // The Dying entry leaves the class's debris first (`crate::debris`).
            self.leave_debris(index);
            self.fall(index);
            // A helicopter's Dying entry starts its crash (`crate::crash`).
            self.begin_crash(index);
            self.begin_sinking(index);
            // An airplane's starts its own (`crate::airplane_crash`).
            self.begin_airplane_crash(index, &dying);
        } else {
            self.dead_at_once(index);
        }
        // Then the explosion its class leaves, whatever killed it (005ed631..005ed652), but not
        // when something takes its place.
        if complex && !how.silent() {
            self.explode(index, &dying);
        }
        // `EEComplexUnit::Kill` (005ed43f) gives up the worker place after both (005ed66a), in
        // the dying action, so a waiter's draw comes after theirs.
        self.set_worker_place(index, None, true);
        // It clears its goals last (`ClearGoalQueue_005e9664` for each queue), and the site it
        // was making for is handed on or taken away (`crate::computer::abandoned`).
        self.goals_leave(index);
        // A wonder lost is unregistered (`UnregisterLostUnit_00559fb9`, from
        // `EEPlayer::OnUnitKilled` 0055c397): its stamp cleared and statistic 16 lowered.
        let unit = self.units[crate::map::index(index)];
        if unit.wonder_listed {
            self.units[crate::map::index(index)].wonder_since = 0;
            self.units[crate::map::index(index)].wonder_listed = false;
            self.lower_statistic(unit.owner, crate::statistics::WONDERS, 1);
            // The last of its class takes its power back (`FUN_005598d5`).
            self.wonder_lost(index);
        }
        // A herd animal leaves its herd (`EEPlayer::RemoveUnitFromHerd` 00559cfa, from
        // `EEPlayer::OnUnitKilled` 0055c397).
        self.leave_herd(index);
    }

    /// The end of a tick's deletion lists (`EEPlayer::DeleteQueuedUnits` 0055f947, every player
    /// in index order): a unit whose body is gone was queued for delete as its Dead action
    /// began (`RTSPlayer::QueueUnitForDelete` 0055fd76), and now leaves its player's list and
    /// count, so lookups by id no longer find it. One pass over the table is the same as the
    /// players one by one, as a deletion touches its own unit and owner only.
    ///
    /// A simple object is no body: struck to no hit points it is felled, not killed
    /// ([`World::felled`]), and a resource stays valid while it holds anything; it is queued
    /// for delete when its amount runs out (`TakeResourceAmount` 0061724d calls
    /// `QueueUnitForDelete`).
    pub(crate) fn delete_queued(&mut self) {
        let mut deleted = 0u32;
        // The players' classes a unit not yet deleted holds (`crate::media_references`).
        let mut held: crate::media_references::Held = [0; crate::media_references::REFERENCE_WORDS];
        // Only those not deleted yet (`crate::rosters`): late in a game most of the slots are
        // the deleted's, and this walk is every tick's.
        let mut at = 0;
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let unit = &self.units[crate::map::index(index)];
            let queued = matches!(unit.corpse, 0 | crate::death::LAST_TICK);
            if !unit.alive && queued && !self.felled(unit) {
                self.units[crate::map::index(index)].corpse = 0;
                // Unit slot 9, slot 26 at its tile: the body's footprint is taken up.
                self.sight(index, false);
                self.unit_target_gone(index);
                self.units[crate::map::index(index)].deleted = true;
                self.units[crate::map::index(index)].awaited_by =
                    crate::load_sets::Awaiting::default();
                // `EEUnit::RemoveFromWorld` (0061637d) empties `+0x3c`, which builders may have
                // filled again while it lay there.
                self.units[crate::map::index(index)].hit_points = 0;
                // It asks to leave the active list now (`EEUnit::RemoveFromWorld` 0061637d), so one
                // killed after its turn is gone from the next tick's list, whose length is the
                // push scale's.
                self.request_leave(index);
                self.ruin_production_goes(index);
                self.deleted_goals_go(index);
                self.deleted_unlinks(index);
                let owner = self.units[crate::map::index(index)].owner;
                self.rosters.leave(index, owner);
                self.list_remove(index);
                self.unit_list.remove(index);
                // The player's slot 14 (`EEPlayer::virtual_14` 00559db2): off its tiles' lists
                // (class slot 37), then out of its region cell (slot 36, 00622544).
                self.take_off_tiles(index);
                let gone = &self.units[crate::map::index(index)];
                assert!(!gone.alive && gone.corpse == 0, "only the gone");
                deleted += 1;
            }
            // A unit not deleted holds its class's media reference; a deleted one gave it up
            // (`EEUnit::RemoveFromWorld` 0061637d).
            let unit = &self.units[crate::map::index(index)];
            if !unit.deleted {
                crate::media_references::hold(&mut held, unit.owner, unit.class);
                // So does what a building is making.
                if unit.production_milliseconds != 0 {
                    self.load_production(index, &mut held);
                }
            }
        }
        assert!(deleted <= self.unit_count, "each unit once");
        // So do the projectiles struck or dead in the tick (`crate::unit_list`).
        self.end_projectile_goals();
        self.projectiles_leave_tiles();
        self.delete_gone_projectiles();
        // The path points deleted this tick leave their lists too (`crate::owner_lists`).
        self.delete_queued_points();
        // The classes whose last unit went give their media reference up.
        self.release_unheld(&held);
    }

    /// A deleted unit leaves its tiles' lists and its region cell (`EEPlayer::virtual_14`
    /// 00559db2, from `DeleteQueuedUnits` 0055f947): its anchor is no tile from now on
    /// ([`crate::contacts::anchor`]), so its tile stamp and region stamp go and the tile walks
    /// and circle searches no longer meet it. The influence grid (`FUN_004a056b`) is read from the
    /// units on the map (`crate::computer::influence`), so it needs no change.
    fn take_off_tiles(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.deleted, "only a deleted unit");
        let before = self.hot[crate::map::index(index)].tile;
        if before == crate::contacts::END {
            return;
        }
        let colliding = self.hot[crate::map::index(index)].radius > 0.0;
        let side = self.hot[crate::map::index(index)].footprint;
        self.hot[crate::map::index(index)].tile = crate::contacts::END;
        self.anchor_moved(index, (before, side), (crate::contacts::END, side));
        self.relist(index, colliding);
        self.region_moved(index, before);
        let gone = &self.units[crate::map::index(index)];
        assert_eq!(gone.listed, 0, "off its tiles");
        assert_eq!(gone.regioned, 0, "out of its cell");
    }

    /// Whether `unit` is a felled simple object ([`World::fell`]): struck to no hit points, but
    /// never killed, so it stands where it did, on its tiles and its owner's list, and is drawn
    /// as before. A resource (unit class 1) does so while it holds an amount; an ambient
    /// object (unit class 0), which no gatherer empties, for good. A kill (a scenario's effect,
    /// a cheat) sets it Dead, and it goes ([`World::delete_queued`]).
    pub fn felled(&self, unit: &Unit) -> bool {
        if unit.alive || unit.deleted || unit.corpse > 0 || unit.action == crate::death::DEAD {
            return false;
        }
        let class = self.class_of(unit);
        let felled = !is_complex(class, unit.class) && (class.unit_class == 0 || unit.amount > 0);
        assert!(!felled || unit.hit_points == 0, "felled: no hit points");
        assert!(!felled || class.unit_class <= 1, "a simple object");
        felled
    }

    /// The units in `player`'s list (`EEPlayer+0x460`, trigger attribute 9): every unit it
    /// owns that is not yet deleted, the dead with bodies included, and its path points, which
    /// the original's list holds as units (`crate::owner_lists`).
    pub fn player_unit_count(&self, player: u8) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let count = self.owned_units(player).count();
        let count = u32::try_from(count).expect("bounded by UNIT_COUNT_MAX");
        assert!(count <= self.unit_count, "at most every unit");
        count + self.listed_point_count(player)
    }

    /// Class `class` as player `owner` has it (`EEUnitClassUpgrade`, `notes/economy.md` 2.1).
    pub fn kind(&self, owner: u8, class: u16) -> &Class {
        let classes = self.rules.classes.len();
        &self.stats[usize::from(owner) * classes + usize::from(class)]
    }

    /// Moves the unit one tick toward `goal`, planning a path when it has none; true when it
    /// has arrived or cannot get closer.
    fn advance(&mut self, index: u32, goal: (u32, u32)) -> bool {
        let mut unit = self.units[crate::map::index(index)];
        // Out of waypoints with a search waiting, it finishes that search first
        // (`FinishPendingPathRequest` 005eb119; `crate::paths`).
        if unit.waypoints_left() == 0 && self.path_queued(unit.id) {
            self.complete_path(index);
            unit = self.units[crate::map::index(index)];
        }
        let exhausted = unit.waypoint_next >= unit.waypoint_count || unit.waypoint_count == 0;
        if exhausted && (unit.tile() == goal || !self.plan(index, goal)) {
            return true;
        }
        let unit = self.units[crate::map::index(index)];
        assert!(unit.waypoint_next < unit.waypoint_count, "a waypoint remains after planning");
        // Airplanes and air animals fly by their own models (`crate::physics`): turning, never
        // braking.
        if crate::physics::airborne(self.class_of(&unit).unit_class) {
            if self.fly_step(index) {
                self.next_waypoint(index);
            }
            return false;
        }
        // Helicopters climb and descend to their cruise altitude (`crate::flight`).
        if crate::physics::model(self.class_of(&unit).unit_class)
            == crate::physics::Model::Helicopter
        {
            self.hover_step(index);
            let flown = &mut self.units[crate::map::index(index)];
            if flown.arrived {
                flown.arrived = false;
                self.next_waypoint(index);
            }
            return false;
        }
        let (wx, wy) = unit.waypoints[usize::from(unit.waypoint_next)];
        let (target_x, target_y) = (f32::from(wx) + 0.5, f32::from(wy) + 0.5);
        let step = self.class_of(&unit).maximum_velocity * self.time_step().seconds;
        assert!(step.is_finite() && step >= 0.0, "classes hold finite, non-negative speeds");
        let (dx, dy) = (target_x - unit.x, target_y - unit.y);
        let distance = sqrt(dx * dx + dy * dy);
        assert!(distance.is_finite());
        let (x, y, reached) = if distance <= step {
            (target_x, target_y, true)
        } else {
            (unit.x + dx / distance * step, unit.y + dy / distance * step, false)
        };
        let Some((x, y)) = self.accepted_step(index, (x, y), (wx, wy)) else {
            return false;
        };
        assert!(x.is_finite() && y.is_finite(), "a step lands somewhere");
        // A ship's slide onto no tile leaves it standing (`crate::physics::Step`).
        self.relocate_on_grid(index, (x, y));
        if reached && (x, y) == (target_x, target_y) {
            self.next_waypoint(index);
        }
        assert!(
            self.units[crate::map::index(index)].waypoint_next
                <= self.units[crate::map::index(index)].waypoint_count
        );
        false
    }

    /// Where a step to `(x, y)` lands (`EEPMLand::virtual_21` 0054e275; `notes/movement.md`
    /// 3.1): there, when the unit may enter that tile; else, when the refused tile is the next
    /// waypoint's, the waypoint is abandoned and the unit stays (`None`); else it slides, with
    /// only the step's y part, then only its x part, or stays, adding the tick to its blocked
    /// time.
    fn accepted_step(
        &mut self,
        index: u32,
        (x, y): (f32, f32),
        next: (u16, u16),
    ) -> Option<(f32, f32)> {
        let unit = self.units[crate::map::index(index)];
        // Ships and helicopters resolve the step by their own models (`crate::physics`).
        match crate::physics::model(self.class_of(&unit).unit_class) {
            crate::physics::Model::Land => {}
            crate::physics::Model::Naval => {
                return match self.naval_step(index, (x, y), next) {
                    crate::physics::Step::At(x, y) => {
                        assert!(x.is_finite() && y.is_finite(), "a ship stays somewhere");
                        Some((x, y))
                    }
                    crate::physics::Step::GivenUp(..) => {
                        self.next_waypoint(index);
                        let unit = &mut self.units[crate::map::index(index)];
                        unit.order_code = ORDER_GIVEN_UP;
                        None
                    }
                };
            }
            crate::physics::Model::Helicopter | crate::physics::Model::Airplane => {
                return Some(self.airborne_step(index, (x, y)));
            }
        }
        if self.may_step_by_land(&unit, (x, y)) {
            return Some((x, y));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let tile = (x.max(0.0) as u32, y.max(0.0) as u32);
        if tile == (u32::from(next.0), u32::from(next.1)) {
            // The object that refused the tile becomes the waypoint's blocker.
            let blocker = self.land_blocker(&unit, tile);
            self.next_waypoint(index);
            let unit = &mut self.units[crate::map::index(index)];
            unit.order_code = ORDER_GIVEN_UP;
            if blocker.is_some() {
                self.name_blocker(index, blocker);
            }
            let after = &self.units[crate::map::index(index)];
            assert!(after.waypoint_next <= after.waypoint_count, "within the path");
            return None;
        }
        let slid =
            [(unit.x, y), (x, unit.y)].into_iter().find(|p| self.may_step_by_land(&unit, *p));
        let step = self.time_step().milliseconds;
        self.units[crate::map::index(index)].add_blocked(step);
        assert!(slid.is_none_or(|p| p.0 == unit.x || p.1 == unit.y), "one axis at a time");
        Some(slid.unwrap_or((unit.x, unit.y)))
    }

    /// Whether `unit` may step to `(x, y)`: the tile is on the map, its class may enter its
    /// tile class, its water mode lets it in (`crate::water`, always for
    /// land units), nothing blocks it, and a diagonal move to another tile has an open side.
    /// The unit's own tile never refuses it.
    pub(crate) fn may_step(&self, unit: &Unit, point: (f32, f32)) -> bool {
        self.may_enter(unit, point, true)
    }

    /// Whether a push may take `unit` to `(x, y)` (`ApplyPush` 00549a08 asks `FUN_0062c7c8` of
    /// the landing tile whatever it is): as [`World::may_step`], but its own tile is asked as
    /// any other. The unit is listed on its own tile (`notes/world.md` 3.3.1), but a mover's
    /// class does not block, so it never refuses itself (`RefusesPassage_005ec317`): only the
    /// ground, its water mode or another object refuse it there.
    pub(crate) fn may_push(&self, unit: &Unit, point: (f32, f32)) -> bool {
        self.may_enter(unit, point, false)
    }

    fn may_enter(&self, unit: &Unit, (x, y): (f32, f32), own_tile_open: bool) -> bool {
        let side = self.map.side();
        if !(x >= 0.0 && y >= 0.0) {
            return false;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
        let (to, from) = ((x as u32, y as u32), unit.tile());
        if to == from && own_tile_open {
            return true;
        }
        assert!(from.0 < side && from.1 < side, "the unit stands on the map");
        assert!(x.is_finite() && y.is_finite(), "a position");
        self.tile_open(unit, to) && self.corner_open(unit, to)
    }

    /// Whether `tile` lets `unit` in (`IsTilePassableForUnit_0062c7c8`): on the grid, of a tile
    /// class it may enter, at a depth its water mode allows, with no object refusing it.
    fn tile_open(&self, unit: &Unit, (tx, ty): (u32, u32)) -> bool {
        let class = self.class_of(unit);
        let side = self.map.side();
        tx < side
            && ty < side
            && self.map.passable(tx, ty, &class.passes)
            && self.water_allows(unit, (tx, ty))
            && !self.map.blocked(tx, ty, class.passes_trees)
            && self.gate_lets_through(Some(unit), (tx, ty))
    }

    /// Whether `unit`'s step to tile `to` cuts no closed corner: not diagonal, or one of the two
    /// tiles beside the diagonal open.
    fn corner_open(&self, unit: &Unit, to: (u32, u32)) -> bool {
        let from = unit.tile();
        let diagonal = to.0 != from.0 && to.1 != from.1;
        assert!(to != from || !diagonal, "its own tile is no corner");
        !diagonal || self.tile_open(unit, (to.0, from.1)) || self.tile_open(unit, (from.0, to.1))
    }

    /// [`World::may_step`] for a land unit's own step and stop
    /// (`EEPMLand::ResolveStaticCollision` 0054e275): a building still to be finished (class
    /// slot 21 true, `+0x340` clear) refuses no step onto its ground, begun or not, where it
    /// refuses a push, a path, a corner and a ship as any building does. So a unit whose path
    /// was laid past a site may cut over it, and is then in contact with it.
    pub(crate) fn may_step_by_land(&self, unit: &Unit, point: (f32, f32)) -> bool {
        if self.may_step(unit, point) {
            return true;
        }
        let Some(tile) = self.grid_tile(point) else { return false };
        let class = self.class_of(unit);
        if !self.map.passable(tile.0, tile.1, &class.passes) || !self.water_allows(unit, tile) {
            return false;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        let mut sites = 0u32;
        for at in &listed[..on] {
            let object = &self.units[crate::map::index(*at)];
            if self.lets_pass(object, unit) {
                continue;
            }
            if !self.unfinished_site(object) {
                return false;
            }
            sites += 1;
        }
        assert!(tile != unit.tile(), "its own tile let it in");
        sites > 0 && self.corner_open(unit, tile)
    }

    /// Whether `object` is a building still to be finished: its class's slot 21, its `+0x340`
    /// clear.
    pub(crate) fn unfinished_site(&self, object: &Unit) -> bool {
        let building = is_building(&self.rules.classes[usize::from(object.class)]);
        assert!(!object.foundation || object.alive || object.deleted, "a site stands");
        building && object.foundation
    }

    /// A scripted citizen's build (`EEMBuildUnit::Execute` 004b3d85) or repair
    /// (`EEMRepairUnit::Execute` 004bb27c) order, without Shift: the site goes to the front of
    /// its build queue and the citizen goes Idle, whose BuildingInBuildQueue then takes it up
    /// (`crate::behavior::builds`). A repair order enters Idle once more. A new granary also
    /// queues the first free farm around it behind it.
    /// A site placed with Shift (`EEMBuildUnit::Execute` 004b3d85, the flag `+0x1c` set): the
    /// site goes to the back of the build queue (`AppendToBuildQueue_005e8b19`); a citizen
    /// whose head goal is not a build goal (type 4) enters Idle (`SetAction(5000)` and the
    /// class's entry), whose BuildingInBuildQueue takes the queue up; one already building, or
    /// with no goal, carries on. A granary's farms follow it into the queue either way.
    fn append_site_order(&mut self, index: u32, site: u32) {
        self.append_site(index, site);
        let unit = self.units[crate::map::index(index)];
        let builds = matches!(unit.goal.target, crate::behavior::Target::Build { .. });
        if unit.goal.is_some() && !builds {
            self.enter(index, crate::behavior::action::IDLE);
        }
        self.queue_granary_farms(index, site);
        let unit = self.units[crate::map::index(index)];
        assert!(unit.action != 0, "a scripted citizen");
        assert!(usize::from(unit.build_count) <= crate::behavior::BUILD_QUEUE_MAX);
    }

    pub(crate) fn order_site(&mut self, index: u32, site: u32, repair: bool) {
        self.put_site_first(index, site);
        if repair {
            self.enter(index, crate::behavior::action::IDLE);
        } else {
            self.queue_granary_farms(index, site);
        }
        let unit = self.units[crate::map::index(index)];
        assert!(unit.action != 0, "a scripted citizen");
        assert!(unit.build_count == 0 || unit.builds[0] == site, "the site is first");
    }

    /// The unit at `index`, to change.
    pub(crate) fn unit_mut(&mut self, index: u32) -> &mut Unit {
        &mut self.units[crate::map::index(index)]
    }

    /// Whether a script drives units of this unit's class: the world has the scripts, and the
    /// class's script uses only actions the port runs (`crate::behavior::scriptable`).
    pub(crate) fn scripted(&self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let Some(behaviors) = self.behaviors else { return false };
        let group = self.rules.classes[usize::from(unit.class)].behavior_group;
        let table = behaviors.tables.get(usize::from(group));
        let scripted =
            table.is_some_and(|t| t.actions().len() > 1 && crate::behavior::scriptable(t));
        assert!(!scripted || unit.alive);
        assert!(!scripted || table.is_some(), "a script drives it");
        scripted
    }

    /// Plans a path toward `destination` for a scripted unit.
    /// Counts afresh, on every tile, the objects that block movers (`notes/world.md` 3.3.1):
    /// each unit whose class blocks, alive (or a resource), not held, and not a foundation
    /// still to begin (unit slot 22, `+0x345`: `EEComplexUnit::virtual_18` 005ec317 lets every
    /// mover through one, whatever its hit points), over its footprint; wood resources count as
    /// trees **[guess: trees are the wood resources]**.
    pub(crate) fn count_blockers(&mut self) {
        self.rosters.blockers.known = false;
        self.refresh_blockers();
        assert!(self.rosters.blockers.known, "the map counts what is listed");
        assert!(self.unit_count as usize <= self.units.len(), "units of the storage");
    }

    /// [`World::count_blockers`] when the map still holds the last count: each tick's. Trees and
    /// buildings stand still, so most ticks list what the last one did and the map is left as it
    /// is; any difference counts it afresh.
    pub(crate) fn refresh_blockers(&mut self) {
        let (listed, mut same) = (self.rosters.blockers.count, self.rosters.blockers.known);
        let (mut counted, mut at) = (0usize, 0);
        // A deleted unit is off every tile's list (its destructor's slot 37), so only the rest.
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let Some(blocker) = self.blocker_of(index) else { continue };
            let kept = &mut self.rosters.blockers.entries[counted];
            same &= *kept == blocker;
            *kept = blocker;
            counted += 1;
        }
        same &= counted == listed;
        self.rosters.blockers.count = counted;
        if !same {
            self.map.clear_blockers();
            for blocker in &self.rosters.blockers.entries[..counted] {
                let (size, corner) =
                    (u32::from(blocker.size), (blocker.corner.0, blocker.corner.1));
                let corner = (u32::from(corner.0), u32::from(corner.1));
                if blocker.gate {
                    for (dx, dy) in (0..size).flat_map(|dx| (0..size).map(move |dy| (dx, dy))) {
                        self.map.add_gate((corner.0 + dx, corner.1 + dy));
                    }
                }
                if blocker.blocks {
                    self.map.add_blocker(corner, size, blocker.tree);
                }
            }
        }
        self.rosters.blockers.known = true;
        assert!(counted <= crate::map::index(self.unit_count), "a blocker per unit at most");
        assert!(self.unit_count as usize <= self.units.len(), "units of the storage");
    }

    /// Unit `index` started or stopped blocking its footprint in the middle of a tick, having
    /// counted `before` until now: the map's count follows at once, since the original keeps
    /// no count and asks the objects on a tile each time (`IsTilePassableForUnit_0062c7c8`, unit
    /// slot 18, 005ec317). So a unit updated later in the tick in which a site begins is no
    /// longer pushed about on the site (`ApplyPush` 00549a08, `notes/movement.md` 3.2). Only
    /// this unit's own count changes: a unit made this tick joins its tiles at the tick's end.
    pub(crate) fn blocking_changed(&mut self, index: u32, before: Option<crate::rosters::Blocker>) {
        let blocking = |counted: Option<crate::rosters::Blocker>| {
            let blocker = counted.filter(|blocker| blocker.blocks)?;
            let corner = (u32::from(blocker.corner.0), u32::from(blocker.corner.1));
            Some((corner, u32::from(blocker.size), blocker.tree))
        };
        let (before, after) = (blocking(before), blocking(self.blocker_of(index)));
        // One rebuilt this tick is off its tiles already (`World::rebuilt_old_unblocks`).
        let waits = self.unit_list.waiting().any(|unit| unit == index);
        if before == after || waits || self.pending_units().any(|unit| unit == index) {
            return;
        }
        if let Some((corner, size, tree)) = before {
            self.map.remove_blocker(corner, size, tree);
        }
        if let Some((corner, size, tree)) = after {
            self.map.add_blocker(corner, size, tree);
        }
        // The next tick counts afresh: the kept list no longer says what the map holds.
        self.rosters.blockers.known = false;
        assert!(before.is_some() || after.is_some(), "it blocked, or it does now");
        assert!(!self.units[crate::map::index(index)].deleted, "still on its tiles");
    }

    /// What unit `index`, not deleted, counts on the map's tiles, if anything. Called for every
    /// unit every tick, so it asserts nothing.
    pub(crate) fn blocker_of(&self, index: u32) -> Option<crate::rosters::Blocker> {
        self.blocker_as(index, &self.units[crate::map::index(index)])
    }

    /// [`World::blocker_of`] for unit `index` as it was, `unit`. As hot, so it asserts nothing.
    pub(crate) fn blocker_as(&self, index: u32, unit: &Unit) -> Option<crate::rosters::Blocker> {
        let class = self.kind(unit.owner, unit.class);
        // Spent, only a simple object (a felled tree, a mine) still blocks: a building lets
        // everyone through from the moment it has no hit points, sinking or not, one that stores
        // resources too (005ec317's last test, `+0x3c` below 1).
        let resource = class.resource_type > 0 && !is_complex(class, unit.class);
        if unit.held || !(unit.alive && unit.hit_points > 0 || resource) {
            return None;
        }
        // A living gate part is asked of each mover (`crate::chains`).
        let gate = class.unit_class == crate::behavior::gates::GATE_CLASS;
        let gated = gate && unit.alive;
        let begun = !crate::sight::waiting_to_begin(unit);
        let blocks = class.blocks && begun && !(gate && self.open_gate(index));
        if !gated && !blocks {
            return None;
        }
        let size = class.tile_size.clamp(1, 16);
        let (x, y) = unit.corner(size);
        // A corner past the map's far edge counts on no tile, wherever it is.
        let narrow = |tile: u32| u16::try_from(tile).unwrap_or(u16::MAX);
        Some(crate::rosters::Blocker {
            corner: (narrow(x), narrow(y)),
            size: u8::try_from(size).expect("clamped to 16"),
            gate: gated,
            blocks,
            tree: class.resource_type == 3,
        })
    }

    /// Whether gate part `index`, standing with hit points, is open to everyone, which the
    /// blocker count skips: a door not in Closed whose chain's head is not frozen
    /// (`World::door_lets_through` with no mover, `notes/world.md` 3.3.1). Gate classes do not
    /// block (`class+0x600` is clear for every one shipped), so only a modded class reaches it;
    /// a closed door is asked of each mover by the path test (`World::gate_lets_through`).
    /// Called for every blocking gate every tick, so it asserts nothing.
    fn open_gate(&self, index: u32) -> bool {
        self.door_lets_through(index, None)
    }

    pub(crate) fn plan_to(&mut self, index: u32, destination: (u32, u32)) -> bool {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.action != 0, "only scripted units plan this way");
        assert!(destination.0 < self.map.side() && destination.1 < self.map.side());
        // The arrival flag (`+0x33f`) stays: only Advance's entry (0061b4fa), a step, a repath
        // round an obstacle and the fliers' own entries write it.
        // A unit off the map (at -10000) requests nothing (`RequestUnitPath_004a1aff`): a
        // passenger whose next goal came up as it boarded.
        if unit.held {
            self.routes.routing = false;
            assert_eq!(unit.waypoint_count, 0, "stopped as it was taken off the map");
            return false;
        }
        let planned = self.plan(index, destination);
        assert!(planned || self.units[crate::map::index(index)].waypoint_count == 0);
        planned
    }

    /// One tick of walking for a scripted unit in Advance (physics action 0): toward the next
    /// waypoint, stopping on it and saying so (`u+0x33f`); GetNextMoveWaypoint moves on.
    pub(crate) fn walk(&mut self, index: u32) {
        assert!(self.units[crate::map::index(index)].action != 0, "scripted units walk this way");
        self.steer(index);
        assert!(self.units[crate::map::index(index)].alive);
    }

    /// Plans a path to `goal` and keeps its first tiles after the start; false when the unit
    /// cannot move closer.
    fn plan(&mut self, index: u32, goal: (u32, u32)) -> bool {
        assert!(goal.0 < self.map.side() && goal.1 < self.map.side(), "a goal on the map");
        self.mark(crate::probe::Section::Pathing, true);
        let mut planned = self.search_path(index, goal);
        // An unscripted unit has no waypoint conditions to finish a waiting search, so it
        // finishes it now when the bounded search gave it nothing to walk (`crate::paths`).
        let unit = self.units[crate::map::index(index)];
        if !planned && unit.action == 0 && self.path_queued(unit.id) {
            self.complete_path(index);
            planned = self.units[crate::map::index(index)].waypoints_left() > 0;
        }
        self.mark(crate::probe::Section::Pathing, false);
        assert!(!planned || self.units[crate::map::index(index)].waypoint_count > 0, "a step");
        planned
    }

    /// [`World::plan`]'s search, unmarked: the path manager's request (`crate::paths`).
    fn search_path(&mut self, index: u32, goal: (u32, u32)) -> bool {
        let unit = self.units[crate::map::index(index)];
        // Airplanes and air animals search no tiles: they fly the straight line
        // (`crate::physics`; the air animal's PrepareToMove, 005fa9f2 case 8000, plans with
        // `PlanStraightFlight_00621277` as the airplane's does).
        if crate::physics::airborne(self.class_of(&unit).unit_class) {
            // A unit under its script has its flight laid by its entry, to the goal's own point
            // (`World::flight_aim`).
            #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
            let centre = [goal.0 as f32 + 0.5, goal.1 as f32 + 0.5, 0.0];
            return self.plan_flight(index, centre);
        }
        let planned = self.request_path(index, goal);
        let unit = &self.units[crate::map::index(index)];
        assert!(usize::from(unit.waypoint_count) <= WAYPOINTS_MAX);
        assert_eq!(planned, unit.waypoints_left() > 0, "a step to walk");
        planned
    }

    /// Moves a unit, and its owner's sight with it when it changes tile. An airplane or air
    /// animal may move off the map ([`World::off_map_tile`]): it keeps the point and stands on
    /// the map's nearest tile.
    pub(crate) fn relocate(&mut self, index: u32, x: f32, y: f32) {
        let unit = &self.units[crate::map::index(index)];
        let (before, id) = (unit.tile(), unit.id);
        let was_far = unit.off_map.is_some() || unit.kept_tile.is_some();
        self.relocate_far(index, x, y);
        // A step moves a tile at most, but the nearest tile off the map can come from either
        // of two edges, and a long step can cross several ([`World::long_step`]).
        let now = &self.units[crate::map::index(index)];
        let off = was_far || now.off_map.is_some();
        let moved = before.0.abs_diff(now.tile().0);
        assert!(moved <= 1 || self.long_step() || off, "a step's tile");
        assert_eq!(now.id, id, "the same unit");
    }

    /// [`World::relocate`] however far the point lies, as `FUN_0063854f` commits a place, which
    /// it compares with no old one: for the one move that is no step, a carrier's airplane put
    /// back on the deck that sailed on without it (`crate::behavior::carriers`).
    pub(crate) fn relocate_far(&mut self, index: u32, x: f32, y: f32) {
        let before = self.units[crate::map::index(index)].tile();
        let off_map = self.off_map_tile(index, (x, y));
        let side = self.map.side() as f32;
        let inside = x >= 0.0 && y >= 0.0 && x < side && y < side;
        assert!(inside || off_map.is_some(), "units move between map tiles");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
        let after = off_map.map_or((x as u32, y as u32), |(x, y)| (u32::from(x), u32::from(y)));
        let same_tile = after == before;
        self.forget_heading(index);
        // Within its tile a unit's sight is left as it lies, whatever its class sees by now
        // (`EEComplexUnit::UpdateLineOfSight` 005f1379 runs on a change of tile alone). A
        // living unit's disk moves with it (`crate::sight`).
        let disk = self.sight_mode(&self.units[crate::map::index(index)])
            == Some(crate::sight::Sight::Disk);
        if !same_tile && !disk {
            self.sight(index, false);
        }
        let unit = &mut self.units[crate::map::index(index)];
        unit.x = x;
        unit.y = y;
        (unit.off_map, unit.kept_tile) = (off_map, None);
        unit.held_tilt = None;
        if !same_tile {
            // A move to another tile (`EEUnit::SetTile` 00616f9d with its moving flag, which
            // every physics model's move passes) keeps the blocked time as the second stamp
            // and starts it again from 0.
            (unit.blocked_before_ms, unit.blocked_ms) = (unit.blocked_ms, 0.0);
        }
        self.moved(index);
        assert_eq!(self.units[crate::map::index(index)].tile() == before, same_tile, "the tile");
        if disk && !same_tile {
            self.mark(crate::probe::Section::Visibility, true);
            self.move_sight(index, before);
            self.mark(crate::probe::Section::Visibility, false);
        } else if !same_tile {
            self.sight(index, true);
        }
    }

    /// Starts or stops the unit's owner seeing around the center of the unit's tile.
    pub(crate) fn sight(&mut self, index: u32, see: bool) {
        assert!(index < self.unit_count, "a unit of the table");
        let id = self.units[crate::map::index(index)].id;
        self.mark(crate::probe::Section::Visibility, true);
        self.stamp_sight(index, see);
        self.mark(crate::probe::Section::Visibility, false);
        assert_eq!(self.units[crate::map::index(index)].id, id, "sight moves no unit");
    }

    /// [`World::sight`]'s stamp, unmarked: slot 15 or 26 at the unit's tile, what the unit's
    /// state lays down (`crate::sight`), then a wonder's footprint for every player, unless it is
    /// a site not yet begun.
    fn stamp_sight(&mut self, index: u32, see: bool) {
        assert!(index < self.unit_count, "a unit in the table");
        let unit = self.units[crate::map::index(index)];
        let Some(mode) = self.sight_mode(&unit) else { return };
        match mode {
            // A site that waits skips the wonder's part too (jumps at 005ea2a4, 005ef175).
            crate::sight::Sight::Nothing => return,
            crate::sight::Sight::Footprint => self.footprint_sight(&unit, unit.owner, see),
            crate::sight::Sight::Body(owner) => self.footprint_sight(&unit, owner, see),
            crate::sight::Sight::Disk => {
                self.stamp_disk(index, see);
                self.building_sight(&unit, see);
            }
        }
        self.wonder_sight(&unit, see);
    }

    /// The disk of unit `index`'s line of sight round its tile's centre, for its owner and
    /// the owner's sharers.
    fn stamp_disk(&mut self, index: u32, see: bool) {
        let unit = self.units[crate::map::index(index)];
        let radius = self.class_of(&unit).line_of_sight.min(SIGHT_RADIUS_MAX);
        assert!(radius > 0.0 && !unit.held, "a unit that sees");
        let (x, y) = self.sight_tile(&unit);
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX);
        assert!(radius <= SIGHT_RADIUS_MAX);
        let before = self.map.first_sights(u32::from(unit.owner));
        self.map.stamp(u32::from(unit.owner), x as f32 + 0.5, y as f32 + 0.5, radius, see);
        // The owner's first sights count as tiles explored; its sharers' do not
        // (`EEPlayer::SeeTile` 00559153 counts for itself only).
        self.count_explored(unit.owner, before);
        // So do the allies sharing its owner's sight (`EEPlayer::SeeTile` 00559153 and
        // `UnseeTile` 00555ef7, over the list at `+0x888`).
        let sharers = self.sight_sharers(unit.owner);
        for sharer in crate::sharing::each_player(sharers).map(u32::from) {
            self.map.stamp(sharer, x as f32 + 0.5, y as f32 + 0.5, radius, see);
        }
        // What the shared-sight wonder is lent is a building's footprint alone
        // ([`World::building_sight`]): `StampLineOfSight_005f8554` sees through `SeeTile`, which
        // reads the allies' list and not the wonder's (`+0x824`).
    }

    /// Hands `write` unit `index`'s place on its tile's list and its contacts, newest first, then
    /// an end mark (`crate::contacts`): they order its pushes.
    fn hash_contacts(&self, index: u32, write: &mut dyn FnMut(&[u8])) {
        write(&self.units[crate::map::index(index)].listed.to_le_bytes());
        let mut at = self.contacts.nodes[crate::map::index(index)].next;
        let mut count = 0u32;
        for _ in 0..self.contacts.nodes.len() {
            if at == crate::contacts::END {
                break;
            }
            let node = self.contacts.nodes[crate::map::index(at)];
            write(&node.unit.to_le_bytes());
            (at, count) = (node.next, count + 1);
        }
        write(&u32::MAX.to_le_bytes());
        assert_eq!(at, crate::contacts::END, "every contact hashed");
        assert!(count < self.unit_count.max(1), "never itself, each once");
    }

    /// Continues an FNV-1a `hash` over every unit.
    pub(crate) fn hash_units(&self, mut hash: u64) -> u64 {
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for (index, unit) in (0..self.unit_count).zip(self.units()) {
            write(&unit.id.to_le_bytes());
            write(&unit.class.to_le_bytes());
            write(&[unit.owner, u8::from(unit.alive)]);
            write(&unit.x.to_bits().to_le_bytes());
            write(&unit.y.to_bits().to_le_bytes());
            write(&unit.hit_points.to_le_bytes());
            write(&unit.reload_milliseconds.to_le_bytes());
            write(&unit.load.to_le_bytes());
            // The length as it was while a byte held it, and its high byte only past that.
            let [low, high] = unit.queue_length.to_le_bytes();
            write(&[unit.load_type, u8::from(unit.returning), low]);
            if high > 0 {
                write(&[high]);
            }
            write(&[u8::from(unit.frozen), u8::from(unit.held), u8::from(unit.arrived)]);
            write(&[u8::from(unit.begun), u8::from(unit.unpaid)]);
            write(&unit.action.to_le_bytes());
            hash_animation(unit, &mut write);
            write(&unit.corpse.to_le_bytes());
            write(&unit.rot.to_le_bytes());
            write(&unit.scale.to_bits().to_le_bytes());
            // A collision radius of its own, only when it is not its class's (version 157).
            let class_radius = self.rules.classes[usize::from(unit.class)].inner_collision_sphere;
            if unit.collision_radius.to_bits() != class_radius.to_bits() {
                write(&[0xf3]);
                write(&unit.collision_radius.to_bits().to_le_bytes());
            }
            write(&unit.mana.to_le_bytes());
            write(&unit.conversion_start.to_le_bytes());
            write(&[unit.morale, unit.shielded, unit.heartened, unit.shaken]);
            write(&unit.morale_from.to_le_bytes());
            write(&[u8::from(unit.cloaked), u8::from(unit.hidden), unit.cloak_range]);
            write(&unit.wonder_since.to_le_bytes());
            write(&[u8::from(unit.wonder_listed)]);
            write(&unit.pace.to_le_bytes());
            write(&unit.kills.to_le_bytes());
            write(&unit.crowding.to_le_bytes());
            write(&unit.blocked_ms.to_le_bytes());
            write(&unit.blocked_before_ms.to_le_bytes());
            write(&unit.garrison.to_le_bytes());
            write(&unit.garrison_into.unwrap_or(u32::MAX).to_le_bytes());
            for transport in unit.awaited_by.iter() {
                write(&transport.to_le_bytes());
            }
            if unit.awaited_dead != (0, 0) {
                write(&[0xf9]);
                write(&unit.awaited_dead.0.to_le_bytes());
                write(&unit.awaited_dead.1.to_le_bytes());
            }
            // Its place on the active list, which orders the tick.
            write(&unit.activation.to_le_bytes());
            write(&[u8::from(unit.leaving)]);
            self.hash_contacts(index, &mut write);
            hash_extras(unit, &mut write);
            write(&[unit.stance.unwrap_or(u8::MAX)]);
            hash_rally(unit, &mut write);
            hash_queue_one(unit, &mut write);
            unit.marks.iter().for_each(|m| write(&m.to_le_bytes()));
            write(&unit.selected.to_le_bytes());
            write(&[u8::from(unit.deleted), unit.order_code]);
            write(&unit.head_on_until.to_le_bytes());
            write(&unit.attacker.unwrap_or(u32::MAX).to_le_bytes());
            hash_goals(unit, self.goals_queued(unit), &mut write);
            hash_queued_spots(self.spots_queued(unit), &mut write);
            hash_queued_standing(self.standing_queued(unit), &mut write);
            // The waypoints past the chain's own, only when there are some.
            for target in self.far_targets(unit) {
                write(&[0xf5]);
                hash_goal(&crate::behavior::Goal { target, ..Default::default() }, &mut write);
            }
            let (cx, cy) = unit.contact.unwrap_or((-1.0, -1.0));
            let contact_yaw = if unit.contact.is_some() { unit.contact_yaw } else { -1.0 };
            for value in [cx, cy, contact_yaw] {
                write(&value.to_bits().to_le_bytes());
            }
            if unit.contact_height != 0.0 {
                write(&unit.contact_height.to_bits().to_le_bytes());
            }
            write(&unit.scan_milliseconds.to_le_bytes());
            for value in [unit.yaw, unit.speed, unit.yaw_rate, unit.z] {
                write(&value.to_bits().to_le_bytes());
            }
            write(&unit.amount.to_le_bytes());
            write(&unit.timer_milliseconds.to_le_bytes());
            write(&unit.production_milliseconds.to_le_bytes());
            assert!(usize::from(unit.queue_length) <= QUEUE_MAX, "a queue that fits");
            for item in self.queue(unit) {
                let (tag, value) = match item {
                    Item::Empty => (0u8, 0u16),
                    Item::Unit(class) => (1, *class),
                    Item::Research(tech) => (2, *tech),
                };
                write(&[tag]);
                write(&value.to_le_bytes());
            }
        }
        assert!(crate::map::index(self.unit_count) <= self.units.len());
        hash
    }
}

/// The low corner of the `size`-tile footprint of an object centred at `center`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a tile of a map at most 512 wide"
)]
pub fn footprint_corner(center: (f32, f32), size: u32) -> (u32, u32) {
    let corner = |at: f32| (at - size as f32 * 0.5 + 0.5).max(0.0) as u32;
    let (x, y) = (corner(center.0), corner(center.1));
    (x, y)
}

/// The unit classes made at height 0 whatever the ground: the ships, fish and aircraft carriers,
/// whose class slots 12 and 13 (00607173, 006063a5) put them there before `CreateUnit`. A fish
/// never moves from it (`crate::tick::fish_update`). The land priests and heroes (13) are not
/// among them: `EEUnitClass_cpp_0062188d` builds them with 006055e5, whose vtable 00831698 has
/// the land units' slots (0061ed60, 0061eb9d); the naval priest (14, 00607098) has the ships'.
pub(crate) const AFLOAT: [i32; 5] = [4, 14, 18, 21, 22];

/// The unit classes whose making gives a unit its class's resource: `InitializeUnit` (class slot
/// 30) of the buildings (0060135e), the ships (006064c7) and the land units, animals,
/// submarines and transports (0060a1c9), and a resource's slot 31 (006081b6). The citizens',
/// fliers', birds', priests', fortresses' and shots' own give none. An ambient's (0) gives none
/// either, but none of the game's has a type, and the fixtures' tree is one **[port]**.
const HOLDERS: [i32; 13] = [0, 1, 2, 4, 5, 8, 15, 16, 18, 19, 23, 24, 25];

/// Whether a unit of class `kind` is made with its class's resource type (`+0x568`) and amount
/// (`+0x56c`): one of [`HOLDERS`] whose type is set.
pub(crate) fn made_holding(kind: &Class) -> bool {
    let holds = kind.resource_type != 0 && HOLDERS.contains(&kind.unit_class);
    assert!(!holds || kind.unit_class != CITIZEN_CLASS, "a citizen's load is no resource");
    assert!(!holds || kind.unit_class != crate::physics::AIR_ANIMAL, "a bird holds none");
    holds
}

/// What a unit of class `kind` holds as it is made ([`made_holding`]). So an Eagle, whose class
/// gives an amount, holds nothing, and its body feeds nobody.
pub(crate) fn made_amount(kind: &Class) -> u32 {
    let amount = if made_holding(kind) { kind.resource_amount } else { 0 };
    assert!(amount <= kind.resource_amount, "never more than the class holds");
    assert!(amount == 0 || kind.resource_type != 0, "a typeless unit holds nothing");
    amount
}

impl World<'_> {
    /// The resource type of `unit` (`+0x38`): the one a trigger gave it, else its class's
    /// (`+0x568`), which its making wrote. What the original asks of the class instead (a tree's
    /// `+0x619`, the forests' `+0x568`) does not come here. A gatherer's word is the type of its
    /// load, kept apart ([`Unit::load_type`]), and its class has none.
    pub fn resource_type_of(&self, unit: &Unit) -> i32 {
        assert!(unit.given_type <= 6, "a resource type");
        let own = self.class_of(unit).resource_type;
        if unit.given_type > 0 { i32::from(unit.given_type) } else { own }
    }

    /// Gives unit `index`, which carries nothing, resource type `kind`: only what is not its
    /// class's own is kept, so that a world where no trigger did so saves as it always has.
    pub(crate) fn give_resource_type(&mut self, index: u32, kind: u8) {
        assert!((1..=6).contains(&kind), "a resource type");
        let class = self.class_of(&self.units[crate::map::index(index)]);
        assert!(class.carry_capacity <= 0.0, "a gatherer's is its load's");
        let own = class.resource_type == i32::from(kind);
        self.units[crate::map::index(index)].given_type = if own { 0 } else { kind };
        assert_eq!(self.resource_type_of(&self.units[crate::map::index(index)]), i32::from(kind));
    }
}

/// A gatherer's last resource, only when it has taken from one.
fn hash_last_gathered(unit: &Unit, write: &mut impl FnMut(&[u8])) {
    if let Some(resource) = unit.last_gathered {
        write(&[0xe4]);
        write(&resource.to_le_bytes());
    }
}

/// The targets a unit has given up on, only while it has any (nothing for an empty set, so
/// states without marks hash as before).
fn hash_given_up(unit: &Unit, write: &mut impl FnMut(&[u8])) {
    let entries = unit.unreachable.entries();
    for entry in entries {
        for half in [entry.own.0, entry.own.1, entry.tile.0, entry.tile.1] {
            write(&half.to_le_bytes());
        }
        write(&entry.id.to_le_bytes());
        write(&entry.until.to_le_bytes());
    }
    assert!(entries.len() <= crate::behavior::unreachable::ENTRIES_MAX, "a set that fits");
    assert!(entries.iter().all(|e| e.id != unit.id), "nobody gives itself up");
}

/// The auto-path, only while the unit has a goal routed (`crate::routes`): the routed goal's
/// key, the auto waypoints and the order they lead to.
fn hash_chain(unit: &Unit, write: &mut impl FnMut(&[u8])) {
    let Some((tag, first, second)) = unit.chain.routed else { return };
    write(&[0xa7, tag, unit.chain.count, u8::from(unit.chain.behind)]);
    write(&first.to_le_bytes());
    write(&second.to_le_bytes());
    for (at, (x, y)) in unit.chain.tiles().iter().enumerate() {
        write(&x.to_le_bytes());
        write(&y.to_le_bytes());
        // A group's exact waypoint adds its point; a centre adds nothing, as before.
        if let crate::behavior::Point::Exact { x, y, z } = unit.chain.point(at) {
            write(&[1]);
            [x, y, z].iter().for_each(|word| write(&word.to_le_bytes()));
        }
    }
    let (tag, first, second) = unit.chain.order.target.words();
    write(&[tag, u8::from(unit.chain.order.player), unit.chain.order.attempts]);
    write(&first.to_le_bytes());
    write(&second.to_le_bytes());
}

fn hash_extras(unit: &Unit, write: &mut impl FnMut(&[u8])) {
    hash_given_up(unit, write);
    // The turret angles only once one has turned, so a world whose turrets never moved
    // hashes as it did before they were kept (save version 80).
    if unit.turret_angles.iter().any(|a| a.to_bits() != 0) {
        unit.turret_angles.iter().for_each(|a| write(&a.to_bits().to_le_bytes()));
    }
    hash_last_gathered(unit, write);
    hash_chain(unit, write);
    // A sea animal's kept yaw, only while a stop or turn has levelled it (version 217).
    if let Some(kept) = unit.kept_yaw {
        write(&[0xf4]);
        write(&kept.to_bits().to_le_bytes());
    }
    // A tilt the ground does not give, only while held (version 263).
    if let Some((pitch, roll)) = unit.held_tilt {
        write(&[0xf6]);
        write(&pitch.to_bits().to_le_bytes());
        write(&roll.to_bits().to_le_bytes());
    }
    // The axes of its file, only while it stands by them (version 347).
    if let Some(axes) = unit.stands_by() {
        write(&[0xfa]);
        axes.iter().for_each(|axis| write(&axis.to_bits().to_le_bytes()));
    }
    // Its computer player's hold, only while held (version 223).
    if unit.computer_hold {
        write(&[0xf5]);
    }
    // A flier's attitude, only once it has one (version 88).
    if unit.attitude.is_set() {
        write(&[0xf1]);
        unit.attitude.words().iter().for_each(|word| write(&word.to_le_bytes()));
    }
    // An airplane's waypoints' heights, only once one is set (version 97).
    if unit.waypoint_heights.iter().any(|h| h.to_bits() != 0) {
        write(&[0xf2]);
        unit.waypoint_heights.iter().for_each(|h| write(&h.to_bits().to_le_bytes()));
    }
    // The path past the unit's own waypoints, only while there is one, and a cut one.
    if unit.beyond() > 0 {
        write(&[0xf7]);
        write(&unit.beyond().to_le_bytes());
        write(&unit.length_beyond.to_bits().to_le_bytes());
    }
    if unit.path_cut && unit.waypoint_count > 0 {
        write(&[0xf8]);
    }
    // A gather goal's short path, only while it has one.
    if let Some((resource, storage)) = unit.short_path {
        write(&resource.to_le_bytes());
        write(&storage.to_le_bytes());
    }
    // A goal's standing point, only while it has one (save version 89).
    if let Some((x, y)) = unit.approach {
        write(&x.to_bits().to_le_bytes());
        write(&y.to_bits().to_le_bytes());
    }
    if unit.ferry != crate::transport::Ferry::None {
        let (tag, word) = unit.ferry.words();
        write(&[tag]);
        write(&word.to_le_bytes());
    }
    if unit.gate_open.to_bits() != 0 {
        write(&unit.gate_open.to_bits().to_le_bytes());
    }
    // A passenger's place aboard, only while it is set (save version 115).
    if unit.boarded != 0 {
        write(&unit.boarded.to_le_bytes());
    }
    // A chained unit's links, only for the units in a chain (version 89).
    if unit.container != 0 || unit.next != 0 {
        write(&[0xc1]);
        write(&unit.container.to_le_bytes());
        write(&unit.next.to_le_bytes());
    }
    // A healer's countdown and a circling airplane's way, only for the units that have them.
    if unit.heal_search != 0.0 {
        write(&unit.heal_search.to_bits().to_le_bytes());
    }
    if unit.bank != 0 {
        write(&[0xb0 | unit.bank]);
    }
    // Hit-point regeneration's countdown, only for the units of a regenerating class that
    // have started it (version 65).
    if unit.regeneration_milliseconds != 0 {
        write(&[0xa9]);
        write(&unit.regeneration_milliseconds.to_le_bytes());
    }
    // A priest's mana countdown, only for the units that have one (version 88).
    if unit.mana_milliseconds != 0 {
        write(&[0xaa]);
        write(&unit.mana_milliseconds.to_le_bytes());
    }
    // A locked unit, only when locked, so that games without locks keep their checksums.
    if unit.locked {
        write(&[0xd1]);
    }
    // A ship's water mode, only when it keeps off some water (version 78).
    if unit.water_mode != crate::water::ANYWHERE {
        write(&[0xd2, unit.water_mode]);
    }
    // A citizen's worker place and waiting spot, only when it has them.
    if let Some(place) = unit.place {
        write(&[0xe1]);
        write(&place.to_le_bytes());
    }
    // The hit points seen at the last update are not hashed: refreshed from the hit points at
    // every update, they differ only for a unit hit since, whose hit points tell it.
    if let Some((x, y, z)) = unit.spot {
        write(&[0xe2]);
        write(&x.to_bits().to_le_bytes());
        write(&y.to_bits().to_le_bytes());
        write(&z.to_bits().to_le_bytes());
    }
    // A citizen's build queue, only when it holds sites.
    if unit.build_count > 0 {
        write(&[0xe3, unit.build_count]);
        unit.builds[..usize::from(unit.build_count)].iter().for_each(|s| write(&s.to_le_bytes()));
    }
    hash_air(unit, write);
    // A push waiting for the unit's next collision step.
    if unit.push != (0.0, 0.0) {
        write(&[0xc0]);
        write(&unit.push.0.to_bits().to_le_bytes());
        write(&unit.push.1.to_bits().to_le_bytes());
    }
    assert!(unit.bank <= 2, "none, right or left");
    assert!(unit.heal_search >= 0.0, "a countdown stops at 0");
    assert!((0.0..=1.0).contains(&unit.gate_open), "between closed and open");
    assert!(
        unit.gate_open.to_bits() == 0 || unit.ferry == crate::transport::Ferry::None,
        "gates ride no ship"
    );
}

/// Hands `write` an airplane's flight time, airport and air traffic, and an airport's commands,
/// only for the units that have them.
fn hash_air(unit: &Unit, write: &mut impl FnMut(&[u8])) {
    if unit.flight_milliseconds != 0 {
        write(&[0xa1]);
        write(&unit.flight_milliseconds.to_le_bytes());
    }
    if unit.ammunition != 0 {
        write(&[0xa6]);
        write(&unit.ammunition.to_le_bytes());
    }
    if let Some(airport) = unit.airport {
        write(&[0xa2, u8::from(unit.cleared)]);
        write(&airport.to_le_bytes());
    }
    for (kind, sortie) in (0u8..).zip(unit.sorties).filter(|(_, s)| s.is_some()) {
        let (tag, a, b) = sortie.target.words();
        write(&[0xa3, kind, tag]);
        write(&a.to_le_bytes());
        write(&b.to_le_bytes());
        if let Some((x, y, z)) = sortie.target.point_words() {
            write(&x.to_le_bytes());
            write(&y.to_le_bytes());
            write(&z.to_le_bytes());
        }
    }
    for (kind, loaded) in (0u8..).zip(unit.loaded_commands).filter(|(_, l)| *l > 0) {
        write(&[0xb7, kind, loaded]);
    }
    for (kind, timer) in (0u8..).zip(unit.rally_timers) {
        let Some((start, duration)) = timer else { continue };
        write(&[0xab, kind]);
        write(&start.to_le_bytes());
        write(&duration.to_le_bytes());
    }
    if let Some(launch) = unit.launch {
        write(&[0xa4]);
        write(&launch.to_le_bytes());
    }
    // Its airport may be any unit, itself too: ReturnToBase tests none (004bc0f7).
    assert!(unit.launch.is_none_or(|l| l != unit.id), "nobody launches itself");
}

/// The unit classes whose units are simple (`EEUnit`, no world-list node): ambient objects (0)
/// and resources (1), built with the factory's first argument 0 (`EEUnitClass_cpp_0062188d`);
/// every other unit class, and object 0xdf whatever its class, makes complex units.
const SIMPLE_CLASSES: [i32; 2] = [0, 1];
pub(crate) const ALWAYS_COMPLEX: u16 = 0xdf;

/// Whether `id` can be a unit's: its top byte is a player's slot. 0 is one, nature's first object
/// (a tree, a rock or an animal of the map); -1, the word for no unit, is none.
pub(crate) const fn names_unit(id: u32) -> bool {
    ((id >> 24) as usize) < PLAYER_COUNT_MAX
}
const _: () = assert!(names_unit(0) && !names_unit(NO_LIMIT), "nature's first, and none");

/// Whether units of `class`, object `object`, are complex (`EEComplexUnit`, on the world's
/// unit list that the lockstep checksum walks) rather than simple.
pub fn is_complex(class: &Class, object: u16) -> bool {
    !SIMPLE_CLASSES.contains(&class.unit_class) || object == ALWAYS_COMPLEX
}

/// Whether units of `class` are buildings (class slot 21, `vtable+0x54`).
pub fn is_building(class: &Class) -> bool {
    BUILDING_CLASSES.contains(&class.unit_class)
}

/// Whether units of `class` answer yes to class slot 18 (`vtable+0x48`, read from the vtables in
/// the binary): the buildings and the carriers (`EEUCNavalBuilding`), but neither a fortress,
/// which is a transport, nor any unit (004b129c against 004b129f). `TrainRequest` (0049014f)
/// asks it of a producer's class.
pub fn may_train(class: &Class) -> bool {
    let may = class.unit_class == NAVAL_BUILDING_CLASS
        || (is_building(class) && class.unit_class != FORTRESS_UNIT_CLASS);
    assert!(!may || class.unit_class != FORTRESS_UNIT_CLASS, "a fortress trains nothing");
    assert!(may || class.unit_class != BUILDING_CLASSES[0], "a building may");
    may
}

/// The healing countdown a new unit of `class` starts with: a building's a second
/// (`EEUCBuilding::InitializeUnit` 0060135e, `EEUCFortress::InitializeUnit` 00601eec), every
/// other unit's 0.
fn first_countdown(class: &Class) -> i32 {
    let countdown = if heals_occupants(class) { REGENERATION_MILLISECONDS } else { 0 };
    assert!(countdown >= 0, "a wait");
    assert!(countdown <= REGENERATION_MILLISECONDS, "a second at most");
    countdown
}

/// Whether a class updates as a building does (`EEUCBuilding::UpdateUnit` 00601c1f, which the
/// naval buildings' 00606d22 ends in), so that it heals what it holds.
pub(crate) fn heals_occupants(class: &Class) -> bool {
    let heals = is_building(class) || class.unit_class == NAVAL_BUILDING_CLASS;
    assert!(!heals || class.unit_class >= 2, "resources and ambients hold nobody");
    assert!(!heals || class.unit_class != CITIZEN_CLASS, "no citizen is a building");
    heals
}

/// The gather slot for a resource (`FUN_00636c96`; `notes/citizens.md` 5.2): wood, stone, gold
/// and iron have their own. Food from a simple unit (a forage bush) is slot 5; from a complex
/// unit, slot 6 when it is a building (a Farm), else slot 4 (animals, fish). `None` when the
/// gatherer has no time for that slot. `kind` is the resource's own type (`+0x38`,
/// [`World::resource_type_of`]).
pub(crate) fn gather_slot(
    (resource, object): (&Class, u16),
    kind: i32,
    class: &Class,
) -> Option<usize> {
    let complex = is_complex(resource, object);
    let slot = match kind {
        3 => 0,
        4 => 1,
        5 => 2,
        6 => 3,
        2 if !complex => 5,
        2 if is_building(resource) => 6,
        2 => 4,
        _ => return None,
    };
    assert!(slot < GATHER_SLOTS);
    assert!((2..=6).contains(&kind), "only resources have a slot");
    assert!(complex || slot != 6, "a simple unit is never a farm");
    (class.gather_milliseconds[slot] > 0).then_some(slot)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// The checksum takes a goal of every tag a save does: a patrol to a point its town has
    /// deleted (tag 19, since save version 296) with the point's tile and height, so that two
    /// such points differ and the same one does not.
    #[test]
    fn the_checksum_takes_a_patrol_to_a_lost_point() {
        use crate::behavior::{Goal, TAG_MAX, Target};
        let hashed = |x: u16| {
            let lost = Some(crate::patrol::LostPoint { tile: (x, 4), height: 0 });
            let target = Target::Patrol { group: 0, point: 0, forward: true, lost, unset: false };
            assert!(target.words().0 <= TAG_MAX, "a tag it knows");
            let mut bytes = std::vec::Vec::new();
            let goal = Goal { target, player: true, attempts: 0 };
            super::hash_goal(&goal, &mut |more| bytes.extend_from_slice(more));
            bytes
        };
        assert_eq!(hashed(5), hashed(5));
        assert_ne!(hashed(5), hashed(6));
    }

    /// The tile an object keeps is the one it is listed from (`AddBuildingFootprintToTiles`
    /// 00636b26: `class+0x58c` tiles each way from `+0x1c`, `+0x20`): for one, two, three and
    /// five tiles a side it is the least tile that lists the object, the last lies size less one
    /// past it, only a single tile's is the one under the middle, and turning the object moves
    /// nothing.
    #[test]
    fn an_object_keeps_its_footprint_s_low_corner() {
        for size in [1u32, 2, 3, 5] {
            let mut fixture = Fixture::sized(32);
            fixture.classes[4].tile_size = size;
            let mut world = fixture.world(1);
            let middle = if size % 2 == 0 { 30.0 } else { 30.5 };
            let id = world.spawn(1, 4, middle, middle + 4.0, None).unwrap();
            let index = world.index_of(id).unwrap();
            for yaw in [0.0f32, 1.0, -2.5] {
                world.unit_mut(index).yaw = yaw;
                world.moved(index);
                let mut tiles = std::vec::Vec::new();
                for tile in (20..40).flat_map(|y| (20..40).map(move |x| (x, y))) {
                    let mut listed = crate::lookup::tile_units();
                    let on = world.listed_on(tile, &mut listed);
                    if listed[..on].contains(&index) {
                        tiles.push(tile);
                    }
                }
                let unit = world.unit(id).unwrap();
                let anchor = world.anchor(unit);
                assert_eq!(u32::try_from(tiles.len()), Ok(size * size), "{size} each way");
                assert_eq!(tiles[0], anchor, "{size}: the least is the one it keeps");
                let last = (anchor.0 + size - 1, anchor.1 + size - 1);
                assert_eq!(tiles.last(), Some(&last), "{size}: the last");
                assert_eq!(anchor == unit.tile(), size == 1, "{size}: the middle's only for one");
                let signed = crate::computer::centers::object_tile(&world, unit);
                assert_eq!((signed.0.unsigned_abs(), signed.1.unsigned_abs()), anchor, "the same");
            }
        }
    }

    /// `FacePoint_005f0a7b` takes `UMArcTan2(-dx, dy)` with no test of the distance: a unit
    /// facing a point ahead on +x turns to −π/2, and one standing on the point turns to π/2,
    /// the arctangent of two zeros.
    #[test]
    fn facing_the_point_underfoot_turns_to_a_quarter() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.face_point(index, (5.5, 6.5));
        assert_eq!(world.units()[index as usize].yaw, -core::f32::consts::FRAC_PI_2, "toward +x");
        world.face_point(index, (4.5, 6.5));
        assert_eq!(world.units()[index as usize].yaw, core::f32::consts::FRAC_PI_2, "on it");
    }

    /// A Citizen at the front of a queue (`StartNextProduction` 005ef9ff at 005efb91): one
    /// synchronized draw is made whether or not the Female Citizen exists, and the Female
    /// Citizen comes out exactly when the draw is 0.5 or above (`fcomp`, `jb` past) and its
    /// class and tech are there. Twelve seeds, spread, give both kinds.
    #[test]
    fn a_citizen_draws_for_the_female_citizen() {
        use super::{CITIZEN, FEMALE_CITIZEN, Item};
        let mut kinds = [0u32; 2];
        for with_female in [false, true] {
            for seed in 1..13 {
                let mut fixture = Fixture::new();
                let mut citizen = fixture.classes[2];
                fixture.classes.resize(usize::from(FEMALE_CITIZEN) + 1, Default::default());
                citizen.tech_id = 9700;
                fixture.classes[usize::from(CITIZEN)] = citizen;
                if with_female {
                    citizen.tech_id = 9800;
                    fixture.classes[usize::from(FEMALE_CITIZEN)] = citizen;
                }
                for (id, object) in [(9700, CITIZEN), (9800, FEMALE_CITIZEN)] {
                    fixture.techs.push(crate::techs::Tech {
                        id,
                        object: i32::from(object),
                        producers: [4, 0, 0, 0],
                        producer_count: 1,
                        ..crate::techs::Tech::default()
                    });
                }
                let mut world = fixture.world(3);
                // Spread over the generator's range: a small state's next draw is small.
                world.random = rts_engine::random::Random::with_state(seed * 178_956_970);
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let index = world.index_of(hall).unwrap();
                world.queue_insert(index, 0, Item::Unit(CITIZEN));
                let mut expected = world.random;
                let female = expected.quotient() >= 0.5f32 && with_female;
                let chosen = world.citizen_or_female(index, Item::Unit(CITIZEN));
                assert_eq!(world.random, expected, "one draw, female class or not");
                let wanted = if female { FEMALE_CITIZEN } else { CITIZEN };
                assert_eq!(chosen, Item::Unit(wanted), "seed {seed}");
                // The Citizen's button drops either from the queue.
                world.queue_remove(index, 0);
                world.queue_insert(index, 0, chosen);
                world.order_dequeue(1, hall, 9700);
                assert_eq!(world.units[crate::map::index(index)].queue_length, 0, "dropped");
                kinds[usize::from(female)] += 1;
            }
        }
        assert!(kinds[0] > 12 && kinds[1] > 0, "both kinds with the class: {kinds:?}");
    }

    /// A finished airplane is made inside its airport (`UpdateProduction_00624df8`, 0062518c):
    /// held, the airport's occupant, with none of its rally goals; with no air traffic room left
    /// it waits a second, not the five of a unit with nowhere to stand.
    #[test]
    fn a_trained_airplane_waits_inside_its_airport() {
        let mut fixture = Fixture::new();
        let hall = fixture.classes[4];
        fixture.classes.resize(67, crate::classes::Class::default());
        fixture.classes[66] = crate::classes::Class {
            unit_class: 2,
            airport: true,
            air_traffic_kind: 1,
            transport_capacity: 1,
            ..hall
        };
        fixture.classes[2].unit_class = super::AIRPLANE;
        fixture.classes[2].air_traffic_kind = 1;
        fixture.classes[2].population = 1;
        let mut world = fixture.world(5);
        let airport = world.spawn(1, 66, 5.5, 5.5, None).unwrap();
        let index = world.index_of(airport).unwrap();
        let place = crate::rally::Rally::at((8.5f32.to_bits(), 8.5f32.to_bits())).unwrap();
        assert!(world.unit_mut(index).rally.push(place), "a rally");
        let finish = |world: &mut crate::world::World<'_>| {
            world.queue_insert(index, 0, crate::units::Item::Unit(2));
            world.units[crate::map::index(index)].production_milliseconds = 1;
            world.count_down_production(index, crate::units::Item::Unit(2));
        };
        finish(&mut world);
        let made = *world.units().iter().find(|u| u.class == 2).expect("made");
        assert!(made.held, "off the map");
        assert_eq!(made.ferry, crate::transport::Ferry::Carried { transport: airport });
        assert_eq!((made.boarded, made.goal.is_some()), (1, false), "first in, no rally");
        assert_eq!(world.units[crate::map::index(index)].queue_length, 0, "done");
        finish(&mut world);
        let full = world.units[crate::map::index(index)];
        assert_eq!((full.queue_length, full.production_milliseconds), (1, 1000), "no room");
        assert_eq!(world.units().iter().filter(|u| u.class == 2).count(), 1);
    }

    /// `UpdateProduction_00624df8` ends with `StartNextProductionIfIdle_006055bb`: in the tick
    /// an item finishes the next one starts, its whole time still to count.
    #[test]
    fn the_next_item_starts_in_the_tick_the_last_one_finishes() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [1000; crate::world::STOCKPILE_SLOTS]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        for _ in 0..2 {
            world.order_train(1, hall, 2);
        }
        let index = world.index_of(hall).unwrap();
        world.produce(index);
        let whole = world.units[crate::map::index(index)].production_milliseconds;
        assert!(whole > 1, "the first is under way");
        world.units[crate::map::index(index)].production_milliseconds = 1;
        world.produce(index);
        let building = world.units[crate::map::index(index)];
        assert_eq!((building.queue_length, building.production_milliseconds), (1, whole));
        assert_eq!(world.units().iter().filter(|u| u.class == 2).count(), 1, "one made");
    }

    /// Fills the fixture's sixty-four slots, then runs `then`.
    fn with_every_slot_used(then: impl FnOnce(&mut crate::world::World<'_>)) {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        for _ in 0..world.units.len() {
            world.spawn_made(1, 1, (4.5, 4.5)).unwrap();
        }
        assert_eq!(world.units().len(), world.units.len(), "full");
        then(&mut world);
    }

    /// The original's units have no such bound, so one made in play with every slot used stops
    /// the game, whatever makes it, instead of being left out.
    #[test]
    #[should_panic(expected = "the units are full: 64, 64 fit")]
    fn a_unit_made_past_the_last_slot_stops_the_game() {
        with_every_slot_used(|world| {
            let _ = world.spawn_made(1, 1, (4.5, 4.5));
        });
    }

    /// A world that uses every slot of its first table takes the larger one it was lent and plays
    /// on as one with that room from its start; its save loads into a new world of either kind.
    #[test]
    fn a_world_takes_its_larger_table_when_the_first_is_full() {
        let (mut small, mut large) = (Fixture::new(), Fixture::new());
        small.keep_larger(256);
        large.make_room(256);
        let (mut grown, mut roomy) = (small.world(1), large.world(1));
        for made in 0..100u32 {
            for world in [&mut grown, &mut roomy] {
                world.spawn_made(1, 2, (4.5, 4.5)).unwrap();
            }
            assert_eq!(grown.units.len(), if made < 64 { 64 } else { 256 }, "taken when needed");
            assert_eq!(grown.checksum(), roomy.checksum(), "after {made}");
        }
        for _ in 0..20 {
            grown.step();
            roomy.step();
        }
        assert_eq!(grown.checksum(), roomy.checksum(), "a second later");
        let mut bytes = std::vec![0u8; 1 << 21];
        let length = crate::save::save(&grown, &mut bytes).unwrap() as usize;
        let mut again = Fixture::new();
        again.keep_larger(256);
        let mut loaded = again.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.units.len(), 256, "the save's units need the larger table");
        assert_eq!(loaded.checksum(), grown.checksum(), "as saved");
    }

    /// A file's unit past the last slot is refused, and so is the file.
    #[test]
    fn a_files_unit_past_the_last_slot_is_refused() {
        with_every_slot_used(|world| {
            let refused = world.spawn_with_id(1, 1, (4.5, 4.5), None, 1 << 24 | 9_000);
            assert_eq!(refused, Err(super::SpawnError::Full));
        });
    }

    /// A resource is made full (`EEUCResource::ResetUnitToFull` 006081b6): its full hit points,
    /// and its class's amount only when the class gives it a type. A land animal holds its
    /// class's as well (0060a1c9); a bird of the same class nothing, as NeoEE's save of
    /// neoee-29 has its Eagles.
    #[test]
    fn a_resource_is_made_full_by_its_type() {
        let mut fixture = Fixture::new();
        fixture.classes[3].unit_class = 1;
        let typeless = crate::classes::Class { resource_type: 0, ..fixture.classes[3] };
        let animal = crate::classes::Class { unit_class: 5, ..fixture.classes[3] };
        let bird = crate::classes::Class { unit_class: 28, ..animal };
        let mut world = fixture.world(1);
        let id = world.spawn(0, 3, 2.5, 4.5, None).unwrap();
        let tree = *world.unit(id).unwrap();
        assert_eq!((tree.amount, tree.hit_points), (20, 1), "its type's amount, at full health");
        assert_eq!(super::made_amount(&typeless), 0, "a typeless resource holds nothing");
        assert_eq!(super::made_amount(&animal), 20, "an animal its class's");
        assert_eq!(super::made_amount(&bird), 0, "a bird nothing");
    }

    /// A felled tree is no body (`EEUnit::TakeDamage` never kills a simple object): it stays
    /// valid through the tick's deletions while it holds wood; once its wood runs out it is
    /// queued (`TakeResourceAmount` 0061724d) and deleted at the tick's end.
    #[test]
    fn a_felled_tree_is_deleted_when_used_up() {
        let mut fixture = Fixture::new();
        fixture.classes[3].unit_class = 1;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 3, 5.5, 5.5, None).unwrap();
        let tree = world.index_of(id).unwrap();
        // Felled: no hit points, no body (`World::fell` leaves none to a simple object).
        let felled = world.unit_mut(tree);
        (felled.hit_points, felled.alive, felled.corpse) = (0, false, 0);
        world.delete_queued();
        assert!(!world.units()[tree as usize].deleted, "felled, still holding wood");
        world.unit_mut(tree).amount = 0;
        let mut found = [0u32; crate::regions::FOUND_MAX];
        assert_ne!(world.units()[tree as usize].listed, 0, "still on its tile");
        assert_eq!(world.units_in_circle((5.5, 5.5), 1.0, &mut found), 0, "never in a cell");
        world.delete_queued();
        assert!(world.units()[tree as usize].deleted, "used up: deleted");
        // `EEPlayer::virtual_14` (00559db2) takes it off its tiles and out of its cell.
        let gone = world.units()[tree as usize];
        assert_eq!((gone.listed, gone.regioned), (0, 0), "no stamps left");
        assert_eq!(world.units_in_circle((5.5, 5.5), 1.0, &mut found), 0, "no search meets it");
    }

    /// One build action on a foundation (`ComputeBuildProgress` 0060bf56): a Town Center of
    /// 600 hit points whose tech takes 9000 ms gains, with one builder of period 1000 ms,
    /// `ceil(1000 × (600 / (9000 × 1 × 3/3)) / 1)` = 67; a time cut of a half halves the time
    /// (stats `+0x94`), giving 134; the gain never passes what is missing.
    #[test]
    fn a_build_action_follows_the_build_time_and_its_multiplier() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(0, 4, 6.5, 6.5, Some(1)).unwrap();
        let at = world.index_of(id).unwrap();
        world.unit_mut(at).foundation = true;
        assert_eq!(world.build_step(at, 1000.0), 1, "nobody counted: divided by 0");
        world.unit_mut(at).builders_kept = 1;
        assert_eq!(world.build_step(at, 1000.0), 67, "a fifteenth of 1000 rounded up");
        world.stats_mut(0, 4).time_cut = 0.5;
        assert_eq!(world.build_step(at, 1000.0), 134, "half the time, twice the gain");
        world.unit_mut(at).hit_points = 590;
        assert_eq!(world.build_step(at, 1000.0), 10, "only what is missing");
    }

    /// Hit-point regeneration (`RegenerateHitPoints_00625b47`): a hero of rate 3 at 20 of 50
    /// regains 3 on its first update, then 3 a second (every 20 ticks), up to its maximum; one
    /// a trigger raised above its maximum falls back to it at the first share; a class without
    /// the rate keeps its hit points and its countdown at 0. Two runs agree tick by tick, and a
    /// save taken between two shares carries the countdown.
    #[test]
    fn heroes_regenerate_hit_points_once_a_second() {
        let mut fixture = Fixture::new();
        fixture.classes[1].hit_point_regeneration = 3;
        let run = |world: &mut crate::world::World<'_>| {
            let hero = world.spawn(1, 1, 3.5, 3.5, Some(20)).unwrap();
            let plain = world.spawn(1, 2, 8.5, 8.5, Some(20)).unwrap();
            let high = world.spawn(1, 1, 5.5, 8.5, Some(70)).unwrap();
            let mut seen = std::vec::Vec::new();
            for _ in 0..250 {
                world.step();
                let at = |id| *world.unit(id).unwrap();
                assert_eq!(at(plain).hit_points, 20, "a class without the rate");
                assert_eq!(at(plain).regeneration_milliseconds, 0, "and no countdown");
                let (h, o) = (at(hero), at(high));
                seen.push((
                    h.hit_points,
                    h.regeneration_milliseconds,
                    o.hit_points,
                    world.checksum(),
                ));
            }
            seen
        };
        let mut world = fixture.world(5);
        let seen = run(&mut world);
        let hero = |tick: usize| (seen[tick].0, seen[tick].1);
        assert_eq!(hero(0), (23, 1000), "the first share on the first update");
        assert_eq!(hero(1), (23, 950), "then the countdown runs");
        assert_eq!(hero(19), (23, 50));
        assert_eq!(hero(20), (26, 1000), "a second later, the next share");
        assert_eq!(hero(200).0, 50, "up to its maximum");
        assert_eq!(seen[0].2, 50, "above its maximum, it falls back at the first share");
        let mut other = Fixture::new();
        other.classes[1].hit_point_regeneration = 3;
        let mut again = other.world(5);
        assert_eq!(seen, run(&mut again), "two runs agree, checksums and all");
        assert_eq!(hero(249).1, 550, "saved between two shares");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut third = Fixture::new();
        third.classes[1].hit_point_regeneration = 3;
        let mut loaded = third.world(5);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
        for _ in 0..10 {
            world.step();
            loaded.step();
        }
        crate::digest::assert_alike(&loaded, &world);
    }

    /// The world's land units take the other branch of the land update (`FUN_006256fb` from
    /// `EEUCLand::UpdateUnit` 00605347, `World::gaia_update`), which regenerates nothing: of two
    /// wounded fighters of a regenerating class, the world's keeps its hit points and player 1's
    /// regains its shares.
    #[test]
    fn the_worlds_land_units_do_not_regenerate() {
        let mut fixture = Fixture::new();
        fixture.classes[1].hit_point_regeneration = 3;
        let mut world = fixture.world(5);
        assert_eq!(world.class(1).unwrap().unit_class, 5, "a land class");
        let wild = world.spawn(0, 1, 3.5, 3.5, Some(20)).unwrap();
        let owned = world.spawn(1, 1, 7.5, 3.5, Some(20)).unwrap();
        assert!(world.gaia_update(world.unit(wild).unwrap()), "the world's");
        assert!(!world.gaia_update(world.unit(owned).unwrap()), "a player's");
        for _ in 0..45 {
            world.step();
        }
        assert_eq!(world.unit(wild).unwrap().hit_points, 20, "the world's regains nothing");
        assert!(world.unit(owned).unwrap().hit_points > 20, "a share a second");
    }

    /// While a cinematic plays (`DAT_00918ea0`) nobody is hurt (`TakeDamage` 006172bc), no hero
    /// regains hit points (00625b47) and what a building has in production stands still
    /// (00624df8); once it ends, all three go on. A Bad Case of Deja Vu's opening has its
    /// heroes beside a gate that three nuclear bombers hit.
    #[test]
    fn a_land_citizen_starts_its_production_but_never_counts_it() {
        // `EEUCLandCitizen::UpdateUnit` (006054d6) runs `StartNextProductionIfIdle_006055bb`
        // (its timer at 0 and something queued: `StartNextProduction` 005ef9ff) and never
        // `UpdateProduction_00624df8`: a citizen with an item queued starts it in its first
        // turn and keeps the whole build time after; a building counts its own down.
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = super::CITIZEN_CLASS;
        let mut world = fixture.world(5);
        let citizen = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
        let at = world.index_of(citizen).unwrap();
        world.queue_insert(at, 0, super::Item::Unit(2));
        world.step();
        let started = world.unit(citizen).unwrap().production_milliseconds;
        assert!(started > 0, "the front item started");
        for _ in 0..3 {
            world.step();
        }
        let unit = *world.unit(citizen).unwrap();
        assert_eq!(unit.production_milliseconds, started, "never counted down");
        assert_eq!(unit.queue_length, 1, "still queued");
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let at = world.index_of(hall).unwrap();
        world.queue_insert(at, 0, super::Item::Unit(2));
        world.step();
        let begun = world.unit(hall).unwrap().production_milliseconds;
        world.step();
        assert!(world.unit(hall).unwrap().production_milliseconds < begun, "a building counts");
    }

    #[test]
    fn a_cinematic_holds_damage_regeneration_and_production() {
        use crate::command::{Action, Command};
        let mut fixture = Fixture::new();
        fixture.classes[1].hit_point_regeneration = 3;
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
        let hero = world.spawn(1, 1, 8.5, 8.5, Some(20)).unwrap();
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let action = Action::Train { building: hall, class: 2 };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.cinematic = true;
        for _ in 0..40 {
            world.step();
        }
        let at = world.index_of(hero).unwrap();
        world.wound(at, 1000, hall);
        assert_eq!(world.unit(hero).unwrap().hit_points, 20, "neither hurt nor healed");
        let production = world.unit(hall).unwrap().production_milliseconds;
        assert!(production > 0, "in production, not a tick of it done");
        world.step();
        assert_eq!(world.unit(hall).unwrap().production_milliseconds, production, "held");
        world.cinematic = false;
        world.step();
        assert!(world.unit(hall).unwrap().production_milliseconds < production, "under way");
        assert_eq!(world.unit(hero).unwrap().hit_points, 23, "the first share");
        world.wound(at, 1000, hall);
        assert!(world.unit(hero).is_none_or(|u| !u.alive), "and the next blow kills");
    }

    /// Under the instant-build cheat (`+0xb41`) a town center's citizen starts with 1 ms
    /// (`StartNextProduction` 005ef9ff) and comes out on the next tick (`FUN_00624df8`: what is
    /// left taken to -1), where its 1000 ms would take twenty ticks; without the cheat the same
    /// order is still in production then.
    #[test]
    fn the_instant_build_cheat_trains_on_the_next_tick() {
        use crate::command::{Action, Command};
        let made = |instant: bool| {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            world.players[1].instant_build = instant;
            world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let action = Action::Train { building: hall, class: 2 };
            world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
            let start = world.units().iter().filter(|u| u.class == 2).count();
            for _ in 0..4 {
                world.step();
            }
            assert!(world.unit(hall).unwrap().alive, "the hall stands");
            world.units().iter().filter(|u| u.class == 2).count() - start
        };
        assert_eq!(made(true), 1, "made at once");
        assert_eq!(made(false), 0, "still in production");
    }

    /// A building's production is its class's update, after its transitions
    /// (`TickUnit_00547e0e`; `EEUCBuilding::UpdateUnit` 00601c1f → 00624df8): in the tick a
    /// town center finishes a citizen, its Idle's ObstacleDetected draws (every evaluation does,
    /// 0061bd3f) before the new citizen's bob phase is drawn.
    #[test]
    fn a_building_produces_after_its_transitions() {
        use crate::behavior::{Behaviors, Stance};
        use crate::command::{Action, Command};
        // A second action makes the table a script (`World::scripted`); nothing enters it.
        let script = concat!(
            "Idle { ObstacleDetected true(Idle) } ",
            "ReturnToInitialContactLocation { AlwaysTrue true(Idle) }"
        )
        .as_bytes();
        let (mut actions, mut transitions, mut conditions) = (
            std::vec![tai::Action::default(); 8],
            std::vec![tai::Transition::default(); 8],
            std::vec![0u16; 8],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [tai::load(script, &mut |_| None, storage).unwrap()];
        let stances = [Stance::default()];
        let mut fixture = Fixture::new();
        (fixture.classes[4].behavior_group, fixture.classes[2].behavior_group) = (0, 0);
        let mut world = fixture.world(5);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let action = Action::Train { building: hall, class: 2 };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert_ne!(world.unit(hall).unwrap().action, 0, "the hall is scripted");
        let step = world.step_milliseconds_signed();
        for _ in 0..200 {
            if world.unit(hall).unwrap().production_milliseconds <= step {
                break;
            }
            world.step();
        }
        let before = world.units().iter().filter(|u| u.class == 2).count();
        world.trace_draws(true);
        world.step();
        let empty = crate::draws::Draw { tick: 0, file: "", line: 0, count: 0, state: 0 };
        let mut draws = [empty; crate::draws::DRAWS_MAX];
        let (count, _) = world.take_draws(&mut draws);
        let made = world.units().iter().filter(|u| u.class == 2).count();
        assert_eq!(made, before + 1, "a citizen came out");
        let drawn = &draws[..count as usize];
        let at = |file: &str| drawn.iter().position(|d| d.file.ends_with(file));
        let (scan, bob) = (at("conditions.rs"), at("flight.rs"));
        assert!(scan.is_some() && bob.is_some(), "both drew: {drawn:?}");
        assert!(scan < bob, "the transition's draw first: {drawn:?}");
    }

    /// `UpdateProduction_00624df8` ends in `StartNextProductionIfIdle_006055bb`: a town center
    /// with three citizens queued has the next one under way, its whole build time to go, in the
    /// very tick one comes out, so they come out a build time apart and not a tick more.
    #[test]
    fn the_next_item_starts_as_the_last_comes_out() {
        use crate::command::{Action, Command};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 400, 0, 0, 0, 0]);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        for sequence in 0..3 {
            let action = Action::Train { building: hall, class: 2 };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        let step = world.step_milliseconds_signed();
        let (mut whole, mut out) = (0, std::vec::Vec::new());
        for tick in 0..400 {
            let before = world.units().iter().filter(|u| u.class == 2).count();
            world.step();
            let hall = world.unit(hall).unwrap();
            if whole == 0 {
                whole = hall.production_milliseconds;
            }
            if world.units().iter().filter(|u| u.class == 2).count() > before {
                out.push(tick);
                let left = if out.len() < 3 { whole } else { 0 };
                assert_eq!(hall.production_milliseconds, left, "the next one under way");
            }
        }
        assert_eq!(out.len(), 3, "three came out");
        let apart = (whole + step - 1) / step;
        assert_eq!((out[1] - out[0], out[2] - out[1]), (apart, apart), "a build time apart");
    }

    /// A frozen building still produces (`TickUnit_00547e0e` skips only the transitions of a
    /// unit whose `+0x33b` is set; the class's update, `EEUCBuilding::UpdateUnit` 00601c1f, runs
    /// the production 00624df8 whatever the flag): a town center frozen with a citizen ordered
    /// counts down and places it as an unfrozen one does, tick for tick.
    #[test]
    fn a_frozen_building_goes_on_producing() {
        use crate::command::{Action, Command};
        let run = |frozen: bool| {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let action = Action::Train { building: hall, class: 2 };
            world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
            world.step();
            let at = world.index_of(hall).unwrap();
            world.units[at as usize].frozen = frozen;
            let mut trace = std::vec::Vec::new();
            for _ in 0..30 {
                world.step();
                let made = world.units().iter().filter(|u| u.alive && u.class == 2).count();
                trace.push((world.unit(hall).unwrap().production_milliseconds, made));
            }
            assert!(world.unit(hall).unwrap().frozen == frozen, "still as it was set");
            trace
        };
        let (frozen, free) = (run(true), run(false));
        assert!(frozen.last().unwrap().1 > frozen.first().unwrap().1, "a citizen came out");
        assert_eq!(frozen, free, "frozen or not, the same production");
    }

    /// A building's death clears what waits in its production queue (`ClearProductionQueue`
    /// 005e94c1): a town center with three citizens queued at 10 food each, the first in
    /// production, is deleted; the two waiting are refunded, and the one in production is lost but
    /// stays on the body, which never empties it. Two runs agree.
    #[test]
    fn a_dying_building_refunds_its_waiting_items() {
        use crate::command::{Action, Command};
        let run = || {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(5);
            world.set_stockpile(1, [0, 0, 40, 0, 0, 0, 0]);
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let order = |tick, action| Command { tick, player: 1, sequence: tick, action };
            for tick in 0..3 {
                world.submit(order(tick, Action::Train { building: hall, class: 2 })).unwrap();
            }
            for _ in 0..4 {
                world.step();
            }
            let building = *world.unit(hall).unwrap();
            assert_eq!(world.player(1).unwrap().stockpile[2], 10, "three paid for");
            assert_eq!(building.queue_length, 3);
            assert!(building.production_milliseconds > 0, "the first in production");
            world.submit(order(4, Action::Delete { unit: hall })).unwrap();
            world.step();
            let building = *world.unit(hall).unwrap();
            assert!(!building.alive, "deleted");
            assert_eq!(building.queue_length, 1, "only the one in production stays");
            assert_eq!(world.player(1).unwrap().stockpile[2], 30, "two waiting refunded");
            world.checksum()
        };
        assert_eq!(run(), run(), "two runs agree");
    }

    /// A time to make is the stored product rounded with ties to even, as `fistp` rounds it:
    /// 25 ms at half time is 12.5, so 12 (the half-up rounding gave 13); 1000 ms less a
    /// quarter is 750 either way.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the old rule")]
    fn build_times_round_ties_to_even() {
        let half_up = |ms: u32, cut: f32| (ms as f32 * (1.0 - cut) + 0.5) as u32;
        assert_eq!(super::build_milliseconds(25, 0.5), 12, "a tie to the even 12");
        assert_eq!(half_up(25, 0.5), 13, "half up");
        assert_eq!(super::build_milliseconds(1000, 0.25), 750);
        assert_eq!(half_up(1000, 0.25), 750, "agreeing off a tie");
    }

    /// Deleting gives back `trunc(price × 0.85f)` of the unrounded product with no nudge:
    /// 786447 × 0.85f is just below 668480, which an `f32` product rounds up to; 100 gives 85
    /// either way.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "the old rule")]
    fn deleting_truncates_the_unrounded_share() {
        let old = |price: i32| (price as f32 * super::DELETE_REFUND + 0.0001) as i32;
        assert_eq!(super::delete_refund(786_447), 668_479, "the stack's product");
        assert_eq!(old(786_447), 668_480, "rounded up as a float");
        assert_eq!(super::delete_refund(100), 85);
        assert_eq!(old(100), 85, "agreeing on a small price");
    }

    /// A gather strike is the resource's `TakeDamage` (slot 28, 00611801 calls it with the
    /// gatherer, its rounded attack, player 0 and 1): an animal of the world's loses the
    /// citizen's attack of 10 each action and takes nothing into the load, and the blow that
    /// kills it counts its owner's loss, which the strike that only lowered its hit points did
    /// not; a dead animal then gives food.
    #[test]
    fn a_gather_strike_takes_damage_as_a_blow_does() {
        let mut fixture = Fixture::new();
        // The fighter becomes an animal of 50 hit points holding 120 food (unit class 5, so
        // complex), and the citizen hunts it on slot 4.
        (fixture.classes[1].resource_type, fixture.classes[1].resource_amount) = (2, 120);
        fixture.classes[2].gather_milliseconds[4] = 3500;
        let mut world = fixture.world(3);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let animal = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let (hunter, prey) = (world.index_of(citizen).unwrap(), world.index_of(animal).unwrap());
        let lost = |world: &crate::world::World<'_>| {
            world.player(0).unwrap().statistics.last(crate::statistics::UNITS_LOST)
        };
        world.gather_once(hunter, prey);
        let struck = world.units()[crate::map::index(prey)];
        assert_eq!(struck.hit_points, 40, "the citizen's attack of 10");
        assert_eq!(world.units()[crate::map::index(hunter)].load, 0, "a strike gathers nothing");
        assert_eq!(lost(&world), 0, "alive");
        for _ in 0..4 {
            world.gather_once(hunter, prey);
        }
        let dead = world.units()[crate::map::index(prey)];
        assert!(!dead.alive && dead.hit_points == 0, "the fifth blow kills");
        assert_eq!(lost(&world), 1, "the owner's loss counted, as a blow's is");
        world.gather_once(hunter, prey);
        assert_eq!(world.units()[crate::map::index(hunter)].load, 1, "the body gives food");
        assert_eq!(world.units()[crate::map::index(prey)].amount, 119);
    }

    /// A swing released at a target a trigger froze is fired as at any other
    /// (`UnitFireWeaponOnce_0061e11c` tests no freeze): an archer's projectile is launched and
    /// lands, and the frozen target takes nothing (`TakeDamage` 006172bc). The port skipped the
    /// shot, so no projectile, factory draw or reload came of it.
    #[test]
    fn a_frozen_target_is_shot_at_and_takes_nothing() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let full = world.unit(target).unwrap().hit_points;
        world.freeze(t, true);
        world.reloaded(archer);
        world.units[crate::map::index(a)].order = super::Order::Attack { target };
        world.release_shot(a);
        assert_eq!(world.shot_count, 1, "the projectile is made");
        let timer = world.units[crate::map::index(a)].reload_milliseconds;
        assert!(timer > 0, "the reload starts");
        for _ in 0..40 {
            world.step();
        }
        assert_eq!(world.shot_count, 0, "and lands");
        assert_eq!(world.unit(target).unwrap().hit_points, full, "on a target that takes nothing");
    }

    /// A building with no hit points left lets everyone through, one that stores a resource too
    /// (005ec317's last test); a simple object that holds one, a mine, still blocks.
    #[test]
    fn a_spent_building_blocks_nobody_whatever_it_stores() {
        let scene = |unit_class: i32| {
            let mut fixture = Fixture::new();
            (fixture.classes[4].unit_class, fixture.classes[4].resource_type) = (unit_class, 4);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(2);
            let id = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.count_blockers();
            let standing = world.map().blocked(7, 7, false);
            let unit = world.unit_mut(index);
            (unit.alive, unit.hit_points) = (false, 0);
            world.count_blockers();
            (standing, world.map().blocked(7, 7, false))
        };
        assert_eq!(scene(2), (true, false), "a building");
        assert_eq!(scene(super::SIMPLE_CLASSES[0]), (true, true), "a simple object");
    }

    /// A swing released at a target that boarded a transport since the script last looked is
    /// fired too (0062405b, 0061e11c and `GetAimPoint_00633413` ask no place of the target): the
    /// projectile is made, with its factory's draws, and the reload starts.
    #[test]
    fn a_target_that_boarded_is_shot_at() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.reloaded(archer);
        world.units[crate::map::index(a)].order = super::Order::Attack { target };
        world.units[crate::map::index(t)].held = true;
        world.release_shot(a);
        assert_eq!(world.shot_count, 1, "the projectile is made");
        assert_eq!(world.shots[0].target, target, "at the one aboard");
        assert!(world.units[crate::map::index(a)].reload_milliseconds > 0, "the reload starts");
    }

    /// A swing released once the unit's goal is the unit itself is fired at it (0062405b and
    /// 0061e11c compare the two nowhere): the reload starts, and an archer's projectile is
    /// launched, seen in flight, and lands. The blow does nothing, as any on a unit of the
    /// shooter's own player outside a herd (0061de61). The port stopped at this in oracle
    /// battle 1 (`--orders battle --ticks 5000`).
    #[test]
    fn a_shot_released_at_its_shooter_is_fired() {
        for projectile in [0, 3] {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = projectile;
            fixture.classes[3].acceleration = 2.0;
            let mut world = fixture.world(7);
            let soldier = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            let before = world.unit(soldier).unwrap().hit_points;
            world.reloaded(soldier);
            world.units[crate::map::index(index)].order = super::Order::Attack { target: soldier };
            world.release_shot(index);
            assert!(world.unit(soldier).unwrap().reload_milliseconds > 0, "the reload starts");
            world.units[crate::map::index(index)].order = super::Order::Idle;
            assert_eq!(world.shots().len(), usize::from(projectile > 0), "in flight, or at once");
            for _ in 0..40 {
                world.step();
            }
            assert!(world.shots().is_empty(), "landed");
            let after = *world.unit(soldier).unwrap();
            assert_eq!((after.alive, after.hit_points), (true, before), "unhurt by its own");
        }
    }

    /// AttackEnemyUnit's entry (0060b26f) fires at once when the swing starts on its release
    /// frame, at a target that has died too: a missile base fires at the body once its reload
    /// is over (battle 8, 0x0100001d, tick 4095), and at where it lay when it has been deleted
    /// (battle 1 of theme 9, 0x0100002d, dead at tick 969 and fired at in 1274).
    #[test]
    fn a_swing_that_starts_released_fires_at_the_body() {
        for deleted in [false, true] {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].acceleration = 2.0;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
            world.reloaded(archer);
            let goal = crate::behavior::Target::Unit { id: target, tile: (7, 6) };
            world.units[crate::map::index(a)].goal =
                crate::behavior::Goal { target: goal, player: true, attempts: 0 };
            let body = &mut world.units[crate::map::index(t)];
            (body.alive, body.hit_points) = (false, 0);
            if deleted {
                world.delete_queued();
            }
            assert_eq!(world.units[crate::map::index(t)].deleted, deleted, "the body gone");
            world.enter(a, crate::behavior::action::ATTACK_ENEMY_UNIT);
            assert_eq!(world.shot_count, 1, "the projectile is made");
            assert_eq!(world.shots[0].target, target, "at the body");
            assert_eq!(world.shots[0].point, (7.5, 6.5), "where it lay");
            assert!(world.units[crate::map::index(a)].reload_milliseconds > 0, "it reloads");
            for _ in 0..40 {
                world.step();
            }
            assert_eq!(world.shot_count, 0, "it lands");
        }
    }
}
