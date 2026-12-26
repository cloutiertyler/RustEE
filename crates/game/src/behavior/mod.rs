//! Scripted unit behavior: units run the action tables of their `.tai` script, as the original
//! does (`notes/units.md` 3.3, `notes/actions.md`). Each tick the current action's transitions
//! are tried in order; the first whose outcome has a target moves the unit to that action and
//! runs its entry code. Conditions are answered from the unit's goal, stance and surroundings.
//!
//! A class is scripted when its behavior group's table uses only the actions this module
//! implements (the land soldier's attack, movement and death, the citizen's and fishing boat's
//! gathering and building, the priest's conversion, the gate's opening and closing, the healer's
//! healing, the airplane's flight and attacks, the prophet's casting); any other class keeps
//! following its `Order` (transports for now; airports launch airplanes from their update,
//! `airports`).
//!
//! Attacking units turn in place toward their target and fire only inside their firing arc
//! (`crate::facing`). Simplifications, each marked where it is made: the target scan
//! takes the nearest enemy rather than scoring with `dbaiunittargeting`, every attacker is
//! reachable, and retaliation does not yet pull in nearby allies.

pub(crate) mod air_animals;
pub mod aircraft;
pub mod airports;
mod animals;
pub(crate) mod approach;
mod attack_conditions;
mod builds;
pub mod carriers;
pub mod casts;
pub(crate) mod citizens;
mod clearing;
/// The scripted-citizen with_script_and(0, |fixture| fixture.players = 3, |world| { the citizens' tests run in, for the computer players' tests.
#[cfg(test)]
pub(crate) use citizens::tests::with_fixture as with_citizen_script;
mod conditions;
mod diversion;
mod drop_sites;
mod dropoff;
pub mod explore;
pub(crate) mod farms;
pub(crate) mod flee;
pub(crate) mod forests;
pub mod garrisons;
pub mod gates;
mod gather_conditions;
pub mod healers;
mod launch_copies;
pub mod launches;
pub mod loads;
mod melee;
pub(crate) mod moving_spot;
pub(crate) mod order_answers;
pub(crate) mod passes;
pub(crate) mod physics;
pub(crate) mod places;
pub(crate) mod points;
mod priests;
mod ranged;
mod reach;
pub(crate) mod repath;
mod safe_location;
mod search;
mod smart;
pub(crate) mod stamps;
mod target_scan;
pub(crate) mod unit_facing;
pub mod unloads;
pub(crate) mod unreachable;
mod valid_map;
mod wall_side;

pub use builds::BUILD_QUEUE_MAX;
pub use citizens::{Mode, citizen};
pub use gates::gate;
pub use physics::Physics;
pub use priests::priest;

use crate::goal_queues::Spot;
use crate::units::Unit;
use crate::world::World;

/// Action ids (`crates/tai` names them; `FUN_00619030` registers them).
pub mod action {
    pub const ATTACK_ENEMY_UNIT: u16 = 2001;
    pub const ATTACK_LOCATION: u16 = 2002;
    /// TrackEnemyUnit: a tower's watch on its target between shots; no entry code (0061ad41
    /// and `EEUCBuilding::EnterAction` 00601204 both pass it by).
    pub const TRACK_ENEMY_UNIT: u16 = 2011;
    pub const FACE_ENEMY_UNIT: u16 = 2012;
    pub const CHECK_RANGE: u16 = 2013;
    pub const LOOK_FOR_ENEMIES: u16 = 2015;
    pub const INITIAL_ATTACK_STATE: u16 = 2016;
    pub const UNDER_ATTACK: u16 = 2018;
    pub const RUN_FROM_ATTACKER: u16 = 2019;
    pub const RETALIATE: u16 = 2020;
    pub const WAIT_FOR_RELOAD: u16 = 2021;
    pub const SHOULD_I_FOLLOW: u16 = 2024;
    pub const SHOULD_I_RETURN: u16 = 2025;
    pub const RETURN_TO_CONTACT: u16 = 2026;
    pub const FACE_LOCATION: u16 = 2027;
    pub const IDLE: u16 = 5000;
    pub const REACQUIRE_GOAL: u16 = 5001;
    pub const REACQUIRE_ENEMY_UNIT: u16 = 5002;
    pub const PREPARE_TO_MOVE: u16 = 8000;
    pub const GET_NEXT_AUTO_WAYPOINT: u16 = 8021;
    pub const GET_NEXT_MOVE_WAYPOINT: u16 = 9000;
    pub const REPATH_AROUND_OBSTACLE: u16 = 9002;
    pub const TURN_TO_UNIT_FACING: u16 = 9006;
    pub const ADVANCE: u16 = 10003;
    /// Stop (10006): only the helicopters' entries give it code (`crate::hover`); no script the
    /// user's data holds enters it.
    pub const STOP: u16 = 10006;
}

/// The actions in which a unit turns in place toward its goal's target (physics action 1,
/// `notes/actions.md` 3.2): FaceEnemyUnit, AttackEnemyUnit, FaceLocation and AttackLocation set
/// it on entry. A cast goal sets it entering CastCalamity too (`EEUGCastCalamity::EnterAction`
/// 0060e837), but the cast itself (`Cast_0060e411`) then sets 6, which holds. WaitForReload
/// sets 3 only where it restarts the attack animation and otherwise keeps what it had
/// (`swing_and_walk_entry`).
const TURNING_ACTIONS: [u16; 4] = [
    action::FACE_ENEMY_UNIT,
    action::ATTACK_ENEMY_UNIT,
    action::FACE_LOCATION,
    action::ATTACK_LOCATION,
];

/// Whether a swing crossing its release frame in `action` fires the shot for a class of unit
/// class `unit_class`: each class's `UpdateUnit` (slot 45) calls `ReleaseShotIfDue_0062405b` in
/// its own actions. All that shoot do in AttackEnemyUnit, AttackLocation and WaitForReload:
/// ships (0060686f), airplanes (005fe6aa), citizens (006054d6), helicopters (006048ae),
/// submarines and sea animals (00608b3c) and priests (00600664) in these alone, the land classes
/// (00605347; the heroes' 006055d9 is it) in FaceLocation too, and the buildings (00601c74) in
/// TrackEnemyUnit. The transports (0060a322), fortresses (00601f59, the same), fishing boats
/// (00606ff3) and air animals (005fb0fd) never do.
pub(crate) fn releases_shots(unit_class: i32, action: u16) -> bool {
    /// Unit classes 5, 8, 15 and 23: `EEUCLand` and the military heroes.
    const LAND: [i32; 4] = [5, 8, 15, 23];
    /// Unit classes 2, 19, 21 and 25: `EEUCBuilding`, the docks and the gates.
    const BUILDINGS: [i32; 4] = [2, 19, 21, 25];
    /// The classes that release in the three common actions alone.
    const OTHERS: [i32; 9] = [3, 4, 6, 7, 10, 13, 14, 26, 27];
    let common = [action::ATTACK_ENEMY_UNIT, action::ATTACK_LOCATION, action::WAIT_FOR_RELOAD];
    let (land, building) = (LAND.contains(&unit_class), BUILDINGS.contains(&unit_class));
    let releases = match action {
        action::FACE_LOCATION => land,
        action::TRACK_ENEMY_UNIT => building,
        _ => common.contains(&action) && (land || building || OTHERS.contains(&unit_class)),
    };
    assert!(!(land && building), "one kind");
    assert!(!releases || (2001..=2027).contains(&action), "an attack's action");
    releases
}

/// ChangeTargetForSpecialEnemy (2031): the attack goal leaves an open gate's door.
const CHANGE_TARGET_FOR_SPECIAL_ENEMY: u16 = 2031;
/// How far, in tiles, a retaliation calls allies in (`DAT_00832098`).
const ASSIST_RANGE: f32 = 5.0;

/// The actions a scripted class may use; the container actions are `garrisons`', `unloads`'
/// and `loads`'. ResourcesDepleting (6004) is a resource's death action, whose entry does
/// nothing.
const SUPPORTED_ACTIONS: [u16; 34] = [
    2001, 2002, 2011, 2012, 2013, 2015, 2016, 2018, 2019, 2020, 2021, 2022, 2023, 2024, 2025, 2026,
    2027, 2031, 5000, 5001, 5002, 8000, 8020, 8021, 9000, 9002, 9006, 10003, 11002, 6000, 6001,
    6002, 6003, 6004,
];
/// The death family of actions (6000 to 6005), which `SetAction` (005efcf0) keeps a unit in.
const DYING: core::ops::RangeInclusive<u16> = crate::death::FAMILY;

/// A stance (`EEUnitBehavior`, from a `dbunitbehavior` record; `notes/actions.md` 1.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stance {
    pub moves_freely: bool,
    pub melee_moves_freely: bool,
    pub ranged_moves_freely: bool,
    pub pursues_past_contact: bool,
    pub engages: bool,
    pub returns_to_contact: bool,
    pub flees: bool,
}

/// Reads every `dbunitbehavior` record into `stances`, by position; returns how many.
pub fn load_stances(table: &[u8], stances: &mut [Stance]) -> Result<u32, db::Error> {
    use db::generated::dbunitbehavior::{RECORD_BYTES, Row};
    let table = db::Table::parse(table, RECORD_BYTES)?;
    let count = table.count().min(u32::try_from(stances.len()).unwrap_or(u32::MAX));
    for position in 0..count {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        stances[crate::map::index(position)] = Stance {
            moves_freely: row.moves_freely(),
            melee_moves_freely: row.melee_moves_freely(),
            ranged_moves_freely: row.ranged_moves_freely(),
            pursues_past_contact: row.pursues_past_contact(),
            engages: row.assists_attacked_allies(),
            returns_to_contact: row.returns_to_contact(),
            flees: row.flees_when_attacked(),
        };
    }
    assert!(count <= table.count());
    assert!(crate::map::index(count) <= stances.len());
    Ok(count)
}

/// The scripts and stances the world runs units with.
#[derive(Clone, Copy, Debug)]
pub struct Behaviors<'a> {
    /// One table per behavior group (`Class::behavior_group`).
    pub tables: &'a [tai::Table<'a>],
    /// By `dbunitbehavior` position (`Class::unit_behavior`).
    pub stances: &'a [Stance],
}

/// What a passenger's load goal, the clone of its container's (`Clone` 006142e8, 0061499b), keeps
/// of its own: the units the container waited for when it was made, the passenger always among
/// them (`+0x20`), and the reach within which it is loadable (`+0x64`). `FUN_00613666` asks these
/// and not the container's goal, which may be gone (`crate::behavior::loads`), and `TryLoadUnit`
/// (00614484) the count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnSet {
    /// A transport's reach squared, a whole number (`ComputeLoadRange` 006148d4); 0 where none was
    /// kept, which takes the asker's own. A garrison's is worked out from its class when asked.
    pub reach: u16,
    /// CannotReachContainer took the passenger out (006137c0).
    pub left: bool,
    /// A garrison's count (`+0x6c`), the one its goal had when the order was made, or that of the
    /// building made in its place since (006143ea): a citizen is turned away from a building that
    /// holds just so many, whatever its next tier is by then. `None` where none was kept (a save
    /// before version 347, and the port's own walk), which asks the building as it stands.
    pub count: Option<u32>,
}

impl OwnSet {
    /// The passenger is in the set, and neither a reach nor a count was kept.
    pub const LISTED: OwnSet = OwnSet { reach: 0, left: false, count: None };
}

/// The tile an attack goal records of a target indoors when it is made (0060ad45): the original's
/// (-10000, -10000), where `TakeUnitOffMap_005ef8a8` puts a unit taken off the map.
pub(crate) const INDOORS: (u16, u16) = (u16::MAX, u16::MAX);

/// The corner of the tile an attack goal records, which for [`INDOORS`] is off the map.
pub(crate) fn recorded_corner(tile: (u16, u16)) -> (f32, f32) {
    if tile == INDOORS {
        return (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP);
    }
    assert!(tile.0 < u16::MAX, "a tile of the map");
    assert!(tile.1 < u16::MAX, "a tile of the map");
    (f32::from(tile.0), f32::from(tile.1))
}

/// What a goal is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    None,
    /// Walk to a point (`EEUGLocation`, type 1): the tile `(x, y)` the path is planned to, and
    /// where in it the goal's point (`+0x20`, `+0x24`) lies.
    Location { x: u16, y: u16, point: Point, facing: Facing },
    /// Attack a unit (`EEUGAttackUnit`); `tile` is where it stood when the
    /// goal was made or its path planned, [`INDOORS`] for one a launch found indoors.
    Unit { id: u32, tile: (u16, u16) },
    /// Gather a resource and carry it to a storage (`EEUGGather`, type 6).
    Gather { resource: Option<u32>, storage: Option<u32>, mode: Mode },
    /// Build or repair a building (`EEUGBuildRepair`, type 4). `repair` is the goal's flag
    /// `+0x5a`, fixed when the goal is made: the site was a finished building other than a Farm.
    /// `work` is what the goal keeps of its own actions ([`Work`]). `class` is the site's class
    /// when the goal was made (`+0x40` its stats, `+0x4c` its object, `+0x48` and `+0x44` its
    /// tech and node, `+0x50` its side), which `ReplaceUnit` (0060d759) leaves when the site is
    /// replaced by a unit of another class, and `RepairPointers` (0060cc3a) reads again.
    Build { site: u32, repair: bool, work: Work, class: u16 },
    /// Explore (`EEUGExplore`, type 10): walk to `(x, y)`, the place last picked (`+0x3c`,
    /// `+0x40`); `window` is the open search window in tiles (`+0x44`), 0 once a place is
    /// picked; `modes` the re-scout and skip flags (`+0x48`, `+0x49`); `tried` the number its
    /// tried tiles are kept under, 0 for none (`crate::behavior::explore`,
    /// `crate::explore_tried`).
    Explore { x: u16, y: u16, window: u16, modes: u8, tried: u16 },
    /// Patrol (`EEUGPatrol`, type 9): walk to point `point` of patrol group `group`
    /// (`World::patrols`), then on along the chain, ahead while `forward` (`crate::patrol`).
    /// `lost` is a point its town has deleted: the original's goal holds the point itself
    /// (`+0x24`), so it still leads there, and `point` is only the group's nearest to it
    /// until the next is asked for (`World::next_patrol_point`). `unset` says the goal has no
    /// current point, as a clone from an open chain's first has none: its next is the first.
    Patrol {
        group: u8,
        point: u16,
        forward: bool,
        lost: Option<crate::patrol::LostPoint>,
        unset: bool,
    },
    /// Heal a unit (`EEUGHealUnit`, type 15); `elapsed` is the milliseconds gathered toward the
    /// next second's healing (`goal+0x3c`, `crate::behavior::healers`), and `place` the bits of
    /// where the patient stood when the goal was made ([`Target::heal`]).
    Heal { id: u32, elapsed: u32, place: [u32; 3] },
    /// Attack the ground at a point of a tile (`EEUGAttackGround`, type 3): walk into range,
    /// then fire at it until another order.
    Ground { x: u16, y: u16, point: Point },
    /// Cast a power (`EEUGCastCalamity`, type 11): the `dbcalamity` position `power`, on unit
    /// `target` ([`casts::NO_TARGET`] for none) or at tile `(x, y)` (`crate::behavior::casts`).
    Cast { target: u32, x: u16, y: u16, power: u8 },
    /// A garrison building's load (`EEUGLoadGarrison`, type 12) on the building itself: the
    /// count it waits for (`+0x6c`), the class it becomes then (`+0x68`), and whether it takes
    /// citizens (`+0x70`; `crate::behavior::garrisons`). The citizens bound for it are those
    /// whose `garrison_into` names it, the goal's set (`+0x24`). `other` is the goal's container
    /// (`+0x50`) when that is not the building holding it: `Clone` (006142e8) gives a building
    /// made in another's place the old one's goal, which goes on naming the old one (006146f2).
    Garrison { count: u32, upgrade: Option<u16>, accepting: bool, other: Option<u32> },
    /// A passenger's load goal waiting in its queue: the clone of a transport's
    /// `EEUGLoadTransport` (type 7) or of a building's `EEUGLoadGarrison` (type 12,
    /// `garrison`) that `container` holds, with the passenger's rendezvous tile `(x, y)` the
    /// container's goal computed (`EEUGLoadContainer+0x5c`, `ComputeRendezvousPoint` 00614939
    /// and 006141b6). Only a saved game's queue holds one (`crate::restore_goals`): coming
    /// to the head, it becomes the port's walk to that tile with the passenger bound for its
    /// container ([`World::activate_boarding`]).
    /// `own` is what the clone keeps apart from the container's goal ([`OwnSet`]).
    Board { container: u32, x: u16, y: u16, garrison: bool, own: OwnSet },
    /// A transport's unload (`EEUGUnloadTransport`, type 8) at tile `(x, y)`, the goal's point
    /// (`+0x34`, `+0x38`) after the class's approach (slot 57), with the goal's own water point
    /// and shore tile (`+0x24`, `+0x2c`; `crate::behavior::unloads`).
    Unload { x: u16, y: u16, ends: crate::unload_approach::UnloadEnds },
    /// A transport's load (`EEUGLoadTransport`, type 7) on the transport itself: its own
    /// rendezvous tile `(x, y)` (`+0x54`) and the one its passengers walk to (`passenger`,
    /// `+0x5c`), both from its class's rendezvous (`ComputeRendezvousPoint` 00614939). The
    /// passengers it waits for are those whose `ferry` is boarding it, the goal's set
    /// (`+0x24`; `crate::behavior::loads`). `reach` is the goal's load reach (`+0x64`,
    /// `ComputeLoadRange` 006148d4), squared and whole, from the set's first passenger when the
    /// goal was made.
    Load { x: u16, y: u16, passenger: (u16, u16), reach: u16 },
}

/// A build goal's account of its own actions (`EEUGBuildRepair+0x54`, `+0x58`, `+0x59`,
/// `ComputeBuildProgress` 0060bf56): whether it counts among its site's builders (`+0x58`; the
/// site's `+0x274` is the number of goals that do, [`World::builders_counted`]), whether its
/// second action has corrected the first (`+0x59`), and the first action's hit points
/// (`+0x54`). A new goal counts nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub counted: bool,
    pub smoothed: bool,
    pub first: u32,
}

/// The most hit points [`Work::first`] keeps in a save's word, beside the flags.
pub(crate) const WORK_FIRST_MAX: u32 = (1 << 24) - 1;

impl Work {
    /// The flags and the first action's hit points as the save's second word keeps them after
    /// the repair flag: bit 1 counted, bit 2 smoothed, the hit points from bit 8.
    pub(crate) fn word(self) -> u32 {
        assert!(self.first <= WORK_FIRST_MAX, "a building's hit points");
        let word = u32::from(self.counted) << 1 | u32::from(self.smoothed) << 2 | self.first << 8;
        assert!(word & 1 == 0, "bit 0 is the repair flag");
        word
    }

    /// The work a save's word holds ([`Work::word`]), `None` when a reserved bit is set.
    pub(crate) fn from_word(word: u32) -> Option<Work> {
        if word & 0xf8 != 0 {
            return None;
        }
        let work = Work { counted: word & 2 != 0, smoothed: word & 4 != 0, first: word >> 8 };
        assert!(work.first <= WORK_FIRST_MAX);
        assert_eq!(work.word(), word & !1, "the word again");
        Some(work)
    }
}

/// Where a location goal's point lies (`EEUGLocation` `+0x20`, `+0x24`, read through goal slot
/// 10, `0060aaf0`). The port's orders give tiles, which the original's commands carry as the
/// tile plus 0.5 (`EEMPathTo`, `notes/network_messages.md`), so most goals point at their tile's
/// centre. The herds' wander points and the wolves' circle positions are exact
/// (`notes/herds.md` 4, 4.2), and so is each member's slot in a group move
/// (`crate::group_move`): an exact point keeps its three floats' bits, so goals still compare
/// exactly. `SnapLastWaypoint` (005ee3d2) aims the path's last leg at it
/// ([`World::snap_last_waypoint`]). Its height (`+0x28`) is what PrepareToMove's exact test
/// compares and what the snapped waypoint's length is measured to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Point {
    /// The tile's centre, `(x + 0.5, y + 0.5)`.
    #[default]
    Centre,
    /// An exact point: the bits of its `x`, `y` and height `z`.
    Exact { x: u32, y: u32, z: u32 },
}

/// A location goal's facing (`EEUGLocation+0x2c`, the yaw's bits) and whether the unit turns
/// to it at the goal (`+0x31`; `crate::behavior::facing`). Only a facing-required goal is ever
/// turned to, but the yaw is kept either way, as the original's goals keep it. `engage` is the
/// goal's no-engage byte (`+0x30`) clear: the unit may attack on the way (AttackMoveEnabled);
/// most goals are made with it set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facing {
    pub yaw: u32,
    pub required: bool,
    pub engage: bool,
}

impl Facing {
    /// No facing: yaw 0, not required (`EEUGLocation_00614ce6(point, …, 0, 0, …)`).
    pub const NONE: Facing = Facing { yaw: 0, required: false, engage: false };

    /// A facing of `yaw`, required or not.
    pub fn new(yaw: f32, required: bool) -> Facing {
        assert!(yaw.is_finite(), "a facing");
        let facing = Facing { yaw: yaw.to_bits(), required, engage: false };
        assert_eq!(facing.yaw(), yaw);
        facing
    }

    /// The facing with the goal's no-engage byte clear when `engage`.
    #[must_use]
    pub fn with_engage(self, engage: bool) -> Facing {
        let facing = Facing { engage, ..self };
        assert_eq!(facing.yaw, self.yaw, "the same facing");
        facing
    }

    /// The flags byte a save and the hash keep: required in bit 0, engage in bit 1.
    pub fn flags(self) -> u8 {
        let flags = u8::from(self.required) | u8::from(self.engage) << 1;
        assert!(flags <= 3, "two bits");
        flags
    }

    /// The facing's yaw.
    pub fn yaw(self) -> f32 {
        let yaw = f32::from_bits(self.yaw);
        assert!(yaw.is_finite(), "a facing");
        yaw
    }
}

impl Point {
    /// An exact point at `(x, y)`, height `z`.
    pub fn exact(x: f32, y: f32, z: f32) -> Point {
        assert!(x.is_finite() && y.is_finite(), "a point");
        assert!(z.is_finite(), "a height");
        let point = Point::Exact { x: x.to_bits(), y: y.to_bits(), z: z.to_bits() };
        assert!(point != Point::Centre);
        point
    }

    /// The point's place on the plane, on tile `tile`.
    pub(crate) fn plane(self, tile: (u16, u16)) -> (f32, f32) {
        let place = match self {
            Point::Centre => (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5),
            Point::Exact { x, y, .. } => (f32::from_bits(x), f32::from_bits(y)),
        };
        assert!(place.0.is_finite() && place.1.is_finite(), "a point");
        assert!(self != Point::Centre || place.0 > f32::from(tile.0), "inside the tile");
        place
    }

    /// The height of an exact point; none for a tile's centre, whose height its goal's tile gives.
    pub fn height(self) -> Option<f32> {
        let height = match self {
            Point::Centre => None,
            Point::Exact { z, .. } => Some(f32::from_bits(z)),
        };
        assert!(height.is_none_or(f32::is_finite), "a height");
        assert!(height.is_some() == (self != Point::Centre), "only an exact point keeps one");
        height
    }

    /// The point as floats, for a goal planned to `tile`.
    pub fn at(self, (x, y): (u16, u16)) -> (f32, f32) {
        let point = match self {
            Point::Centre => (f32::from(x) + 0.5, f32::from(y) + 0.5),
            Point::Exact { x, y, .. } => (f32::from_bits(x), f32::from_bits(y)),
        };
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        point
    }
}

impl Target {
    /// A new build or repair goal on `site`, of class `class` (`EEUGBuildRepair_0060bad0`), its
    /// work not begun.
    pub const fn build(site: u32, repair: bool, class: u16) -> Target {
        let work = Work { counted: false, smoothed: false, first: 0 };
        Target::Build { site, repair, work, class }
    }

    /// A new heal goal on `patient` (`EEUGHealUnit_00612a8a`): its location base's point
    /// (`+0x20`) is where the patient stands now (`+0x13c`, `+0x14c`, `+0x15c`) and stays there
    /// as the patient walks off; a swap keeps it (00612de9). The original's save leaves it out
    /// (00612d8d) and a load makes the goal at 0, 0, 0 (00612a45).
    pub fn heal(patient: &Unit) -> Target {
        let place = [patient.x, patient.y, patient.z];
        assert!(place.iter().all(|v| v.is_finite()), "a place");
        // A player's order takes whatever it is given, one standing with no hit points too; the
        // goal's conditions then let it go (HealeeDestroyed).
        assert!(patient.sunk == 0 || patient.spent(), "below 0 only while it stands");
        Target::Heal { id: patient.id, elapsed: 0, place: place.map(f32::to_bits) }
    }

    /// The class a build goal keeps (see [`Target::Build`]); none for another goal.
    pub fn build_class(&self) -> Option<u16> {
        let class = match *self {
            Target::Build { class, .. } => Some(class),
            _ => None,
        };
        assert!(class.is_some() == matches!(self, Target::Build { .. }), "a build goal's");
        assert!(class.is_none_or(|c| c < u16::MAX), "a class of the rules");
        class
    }

    /// The site a build goal names; none for another goal.
    pub(crate) fn build_site(&self) -> Option<u32> {
        let site = match *self {
            Target::Build { site, .. } => Some(site),
            _ => None,
        };
        assert!(site.is_some() == matches!(self, Target::Build { .. }), "a build goal's");
        site
    }

    /// A location goal at tile `(x, y)`'s centre.
    pub const fn location(x: u16, y: u16) -> Target {
        Target::Location { x, y, point: Point::Centre, facing: Facing::NONE }
    }

    /// An explore goal as it is made (`EEUGExplore::EEUGExplore` 0060ec79): no search open, no
    /// mode set and no tile tried. Its place is the tile it is made on, where the original
    /// writes 0, 0: either way its first search finds nothing there to pass over.
    pub const fn explore((x, y): (u16, u16)) -> Target {
        Target::Explore { x, y, window: 0, modes: 0, tried: 0 }
    }

    /// The target as saves and the checksum keep it: a tag (0 none, 1 location, 2 unit, 3 and 4
    /// gather, 5 build, 6 explore, 7 patrol, 8 heal, 9 ground, 10 gather at the waiting spot,
    /// 11 cast: the target, then x, y and the power in 12, 12 and 8 bits, 12 a location at an
    /// exact point, whose point's three words follow, [`Target::point_words`], 13 a garrison:
    /// the count, then the upgrade class (0xffff none) and the accepting flag above it, 14 and
    /// 21 a passenger's load: the container, then x and y in 12 bits each and the garrison
    /// flag, 17 the ground at an exact point, whose words follow, 18 a heal, whose place
    /// follows; a save before version 295 has it as 8, without one, 19 a patrol to a lost point,
    /// whose tile and height follow, 20 an unload: x and y, its two approach points following;
    /// a save before version 304 has it as 15, without them, 21 a passenger's load, whose reach
    /// and whether it left its own set follow, then a garrison's count and one, 0 for none kept; a
    /// save before version 315 has it as 14, without them, 22 a garrison whose goal names another
    /// building, which follows) and two words.
    pub(crate) fn words(&self) -> (u8, u32, u32) {
        let words = match *self {
            Target::None => (0u8, 0u32, 0u32),
            Target::Location { x, y, point: Point::Centre, .. } => (1, u32::from(x), u32::from(y)),
            Target::Location { x, y, point: Point::Exact { .. }, .. } => {
                (12, u32::from(x), u32::from(y))
            }
            Target::Unit { id, tile } => (2, id, u32::from(tile.0) << 16 | u32::from(tile.1)),
            Target::Gather { resource, storage, mode } => (
                match mode {
                    Mode::Resource => 3,
                    Mode::Storage => 4,
                    Mode::Waiting => 10,
                },
                resource.unwrap_or(u32::MAX),
                storage.unwrap_or(u32::MAX),
            ),
            Target::Build { site, repair, work, .. } => (5, site, u32::from(repair) | work.word()),
            Target::Explore { x, y, window, modes, tried } => {
                assert!(window < 4096 && modes < 4, "a window of the map, two modes");
                let flags = u32::from(tried) << 14 | u32::from(modes) << 12;
                (6, u32::from(x) << 16 | u32::from(y), flags | u32::from(window))
            }
            Target::Patrol { group, point, forward, lost, unset } => {
                // The point's low byte, the flags, then what is left of the point: a point under
                // 256 as it was written before version 347.
                let flags = u32::from(forward) << 8 | u32::from(unset) << 9;
                let head = u32::from(point & 0xff) | flags | u32::from(point >> 8) << 10;
                (if lost.is_some() { 19 } else { 7 }, u32::from(group), head)
            }
            Target::Heal { id, elapsed, .. } => (18, id, elapsed),
            Target::Ground { x, y, point: Point::Centre } => (9, u32::from(x), u32::from(y)),
            Target::Ground { x, y, point: Point::Exact { .. } } => (17, u32::from(x), u32::from(y)),
            Target::Cast { target, x, y, power } => {
                assert!(x < 4096 && y < 4096, "a map is at most 512 tiles a side");
                (11, target, u32::from(x) << 20 | u32::from(y) << 8 | u32::from(power))
            }
            Target::Garrison { count, upgrade, accepting, other } => {
                let next = u32::from(upgrade.unwrap_or(u16::MAX));
                let tag = if other.is_some() { 22 } else { 13 };
                (tag, count, next | u32::from(accepting) << 16)
            }
            Target::Board { container, x, y, garrison, .. } => {
                assert!(x < 4096 && y < 4096, "a map is at most 512 tiles a side");
                (21, container, u32::from(x) << 20 | u32::from(y) << 8 | u32::from(garrison))
            }
            Target::Unload { x, y, .. } => (20, u32::from(x), u32::from(y)),
            Target::Load { x, y, passenger, reach } => {
                assert!(x < 4096 && y < 4096, "a map is at most 512 tiles a side");
                assert!(passenger.0 < 4096 && passenger.1 < 4096, "a tile of the map");
                (
                    16,
                    u32::from(x) << 20 | u32::from(y) << 8 | u32::from(reach & 0xff),
                    u32::from(passenger.0) << 20
                        | u32::from(passenger.1) << 8
                        | u32::from(reach >> 8),
                )
            }
        };
        assert!(words.0 <= TAG_MAX, "a known tag");
        assert!(words.0 != 0 || *self == Target::None, "tag 0 is no target");
        words
    }

    /// The three words after the target's two in saves and the checksum: its exact point's
    /// ([`Target::point_words`]), a heal goal's place, a lost patrol point's x, y and height, an
    /// unload's water point and shore tile, then 0, a passenger's load's reach, whether it left
    /// its own set, and its count and one (0 for none), or the building a garrison's goal names,
    /// then 0 twice.
    pub(crate) fn place_words(&self) -> Option<(u32, u32, u32)> {
        let words = match *self {
            Target::Heal { place: [x, y, z], .. } => Some((x, y, z)),
            Target::Patrol { lost: Some(point), .. } => {
                Some((point.tile.0.into(), point.tile.1.into(), point.height))
            }
            Target::Unload { ends, .. } => {
                let [water, shore] = ends.words();
                Some((water, shore, 0))
            }
            Target::Board { own, garrison, .. } => {
                assert!(garrison || own.count.is_none(), "only a garrison counts");
                let count = own.count.map_or(0, |count| count + 1);
                Some((own.reach.into(), own.left.into(), count))
            }
            Target::Garrison { other: Some(id), .. } => Some((id, 0, 0)),
            _ => self.point_words(),
        };
        assert!(words.is_none() || matches!(self.words().0, 12 | 17..=22), "tags with a place");
        assert!(words.is_some() || self.words().0 != 18, "a heal goal has one");
        words
    }

    /// The exact point's bits after a tag 12's or 17's words; `None` for every other target.
    pub(crate) fn point_words(&self) -> Option<(u32, u32, u32)> {
        let words = match *self {
            Target::Location { point: Point::Exact { x, y, z }, .. }
            | Target::Ground { point: Point::Exact { x, y, z }, .. } => Some((x, y, z)),
            _ => None,
        };
        let tag = self.words().0;
        assert!(words.is_none() || tag == 12 || tag == 17, "tags 12 and 17 carry the point");
        words
    }
}

/// The bit of [`Goal::attempts`] that says the goal was routed.
const ROUTED: u8 = 0x80;
/// The bit of [`Goal::attempts`] that marks a waiting auto waypoint ([`Goal::auto`]).
const AUTO: u8 = 0x40;

/// The highest tag [`Target::words`] gives, which the save and the checksum know.
pub(crate) const TAG_MAX: u8 = 22;

/// A goal (`EEUnitGoal`): its target, whether a player ordered it, and path attempts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Goal {
    pub target: Target,
    pub player: bool,
    /// The path attempts (`+0x18`, [`Goal::tried`]) in the low six bits, above them whether a
    /// waiting goal is an auto waypoint (`EEUGLocation+0x32`, [`Goal::auto`]), and in the top bit
    /// whether the goal was given its sub-sector route (`+0x1d`, [`Goal::routed`]). The byte is
    /// the goal's own: its constructor clears it (006283ca), the route sets it
    /// (`CreateAutoWaypointGoals_004a26e3`), and nothing clears it again, so a goal changed in
    /// place (a citizen's between its resource and its storage, an explorer's, a patrol's, an
    /// attack's whose target was given up) is never routed twice, and one made anew with the
    /// same target is.
    pub attempts: u8,
}

impl Goal {
    /// The path attempts counted since the goal began (`+0x18`).
    pub(crate) fn tried(&self) -> u8 {
        let tried = self.attempts & !(ROUTED | AUTO);
        assert!(tried < AUTO, "six bits");
        assert!(tried <= self.attempts, "a part of the byte");
        tried
    }

    /// Counts `more` path attempts, as far as six bits go: every limit lies far below.
    pub(crate) fn try_again(&mut self, more: u8) {
        let tried = self.tried().saturating_add(more).min(AUTO - 1);
        assert!(tried >= self.tried(), "only up");
        self.attempts = tried | (self.attempts & (ROUTED | AUTO));
        assert_eq!(self.tried(), tried, "counted");
    }

    /// Counts the attempts from 0 again (goal slot 23 with 0).
    pub(crate) fn start_over(&mut self) {
        let routed = self.routed();
        self.attempts &= ROUTED | AUTO;
        assert_eq!(self.tried(), 0, "from 0");
        assert_eq!(self.routed(), routed, "routed as before");
    }

    /// Whether the goal was routed (`+0x1d`): PrepareToMove asks for no other route.
    pub(crate) fn routed(&self) -> bool {
        let routed = self.attempts & ROUTED != 0;
        assert!(routed == (self.attempts >= ROUTED), "the top bit");
        assert!(!routed || self.target != Target::None, "no goal is not routed");
        routed
    }

    /// Whether the goal is an auto waypoint of a walk whose chain another took the place of
    /// (`EEUGLocation+0x32`, `crate::laid_waypoints`). Only a waiting goal is marked: at the
    /// head of the queue the waypoints are the unit's chain again.
    pub(crate) fn auto(&self) -> bool {
        let auto = self.attempts & AUTO != 0;
        assert!(!auto || matches!(self.target, Target::Location { .. }), "a location goal");
        assert!(!auto || self.tried() == 0, "not yet walked to");
        auto
    }

    /// Whether the attempts' byte a save gave says nothing impossible: a marked waypoint is a
    /// location goal not yet walked to.
    pub(crate) fn well_marked(&self) -> bool {
        let marked = self.attempts & AUTO != 0;
        let location = matches!(self.target, Target::Location { .. });
        let well = !marked || (location && self.tried() == 0);
        assert!(well || marked, "only a mark is refused");
        well
    }

    /// The goal as an auto waypoint waiting in the queue, its tries started over.
    pub(crate) fn as_auto(mut self) -> Goal {
        assert!(matches!(self.target, Target::Location { .. }), "a location goal");
        self.attempts = AUTO;
        assert!(self.auto(), "marked");
        self
    }

    /// Marks the goal routed (`+0x1d` 1).
    pub(crate) fn mark_routed(&mut self) {
        assert!(self.target != Target::None, "a goal to route");
        self.attempts |= ROUTED;
        assert!(self.routed(), "marked");
    }

    pub(crate) fn is_some(&self) -> bool {
        let some = self.target != Target::None;
        assert!(some || !self.player, "an empty goal was nobody's order");
        assert!(some || self.attempts == 0 || !self.player, "an empty goal is cleared");
        some
    }
}

/// The most goals that wait behind a unit's goal in goal queue 0 (`crate::goal_queues`).
pub use crate::goal_queues::QUEUED_MAX;

/// A build goal's site once `ReplaceUnit` (0060d759) emptied it: no unit's id.
pub(crate) const NO_SITE: u32 = u32::MAX;

/// Retaliation range, squared, until the edge gives the table's: 8 tiles, the retail
/// `dbcpbehavior` attribute 48 (`FUN_004d070e`, [`crate::world::World::set_retaliation_range`]).
pub(crate) const RETALIATION_RANGE_SQUARED: f32 = 64.0;
/// The attribute's id.
const RETALIATION_RANGE: u8 = 48;
/// How many path attempts a location goal allows before the unit gives up (`EEUnitGoal` slot
/// 11); attack goals have no limit.
const LOCATION_ATTEMPTS_MAX: u8 = 3;
/// The load goals' attempt limit (`EEUGLoadContainer` and its two kinds, slot 11 004b8180).
const LOAD_ATTEMPTS_MAX: u8 = 6;
/// The unload goal's attempt limit (`EEUGUnloadTransport`, slot 11 004b8b21).
const UNLOAD_ATTEMPTS_MAX: u8 = 9;

/// A goal's attempt limit (goal slot 11), past which PrepareToMove's entry sends the unit to
/// Idle (0061ad41, case 8000; read from the vtables): the base 3 (006285bf) for the location,
/// patrol, ground, gather, build, heal, explore and cast goals, 6 for the load goals, 9 for an
/// unload; `None` for an attack on a unit, whose limit is its attempts plus one (0060b26a), and
/// for no goal.
fn attempt_limit(target: Target) -> Option<u8> {
    let limit = match target {
        Target::Location { .. }
        | Target::Patrol { .. }
        | Target::Ground { .. }
        | Target::Gather { .. }
        | Target::Build { .. }
        | Target::Heal { .. }
        | Target::Explore { .. }
        | Target::Cast { .. } => LOCATION_ATTEMPTS_MAX,
        Target::Load { .. } | Target::Board { .. } | Target::Garrison { .. } => LOAD_ATTEMPTS_MAX,
        Target::Unload { .. } => UNLOAD_ATTEMPTS_MAX,
        _ => return None,
    };
    assert!(limit >= LOCATION_ATTEMPTS_MAX, "the base limit is the least");
    assert!(limit <= UNLOAD_ATTEMPTS_MAX, "the unload's is the most");
    Some(limit)
}
/// Entry code can lead to another action (Idle resuming a goal, a failed plan going Idle);
/// at most this many in a row.
const ENTRIES_MAX: u32 = 8;

/// Whether the port runs action `id`.
pub fn scriptable_action(id: u16) -> bool {
    let known = SUPPORTED_ACTIONS.contains(&id)
        || loads::PASSENGER_ACTIONS.contains(&id)
        || citizens::CITIZEN_ACTIONS.contains(&id)
        || casts::CAST_ACTIONS.contains(&id)
        || gates::GATE_ACTIONS.contains(&id)
        || priests::PRIEST_ACTIONS.contains(&id)
        || healers::HEALER_ACTIONS.contains(&id)
        || aircraft::FLIGHT_ACTIONS.contains(&id)
        // Targets no script defines (`EEUnitTrigger::Link`), run by their entries alone.
        || id == aircraft::flight::KILL
        || id == citizen::FLEE_DANGER
        || aircraft::GROUNDED_ACTIONS.contains(&id)
        || launches::AIRPORT_ACTIONS.contains(&id)
        || garrisons::GARRISON_ACTIONS.contains(&id)
        || unloads::UNLOAD_ACTIONS.contains(&id)
        || id == animals::ANIMAL_RETALIATION
        || id == animals::ANIMAL_PARENTAL_VENGEANCE
        || id == 7000;
    assert!(id != 0 || !known);
    assert!(!known || id >= 1000, "action ids start at 1000");
    known
}

/// Whether a script uses only actions this module implements.
pub fn scriptable(table: &tai::Table<'_>) -> bool {
    let supported = table.actions().iter().all(|a| scriptable_action(a.id));
    assert!(table.action(action::IDLE).is_some(), "every table has Idle");
    assert!(!table.actions().is_empty());
    supported
}

/// The point the attack goal at `unit`'s head, or the one its auto waypoints lead to, last
/// stored (`EEUGAttackUnit+0x20..+0x28`), its height with it; `None` before its first.
fn attack_stands(unit: &Unit) -> Spot {
    let point = unit.approach.map(|(x, y)| (x, y, unit.lead_height.unwrap_or(0.0)));
    assert!(unit.goal.is_some(), "a goal's point");
    assert!(point.is_none_or(|(x, y, z)| x.is_finite() && y.is_finite() && z.is_finite()));
    point
}

impl<'a> World<'a> {
    /// A scripted unit's transitions for the tick (`FUN_005f0f7e`), first in its turn
    /// (`TickUnit_00547e0e`); Idle is evaluated every tick (`notes/actions.md` 4). Its class's
    /// update follows: [`World::behave_work`], the physics action ([`World::physics_action`])
    /// and the rest in `World::unit_turn`.
    pub(crate) fn behave(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.alive && unit.action != 0, "only scripted living units behave");
        // A gatherer whose last path falls short goes Idle (`notes/actions.md` 4, step 1).
        if self.path_falls_short(unit) {
            self.enter(index, action::IDLE);
        } else {
            self.acquire(index);
        }
        assert!(
            self.units()[crate::map::index(index)].action != 0
                || !self.units()[crate::map::index(index)].alive
        );
    }

    /// The first part of a scripted unit's class's update, after its transitions (or alone, for
    /// a frozen unit: `TickUnit_00547e0e` skips only `FUN_005f0f7e`): its countdowns, a flier's
    /// flight (`EEUCAirplane::UpdateUnit` 005fe6aa: the flight time, the steering order, the
    /// queue timers, then the physics step) and a gate's opening (`EEUCGate::UpdateUnit`
    /// 00603790). A healer's and a citizen's work end the update (`World::unit_turn`). Returns
    /// whether the unit still lives.
    pub(crate) fn behave_work(&mut self, index: u32) -> bool {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.alive && unit.action != 0, "only scripted living units behave");
        let tick = self.step_milliseconds_signed();
        let (timed, flies) = (unit.queue_one_timer.is_some() && !unit.held, self.flies(unit));
        // Not in an unarmed building's or a fishing boat's update (00601c1f, 00606ff3).
        let class = self.class_of(unit);
        let still = crate::tick::fish_update(class, unit.class)
            || crate::tick::armed_site_waits(class, unit);
        if crate::tick::counts_down_attack(class) && !still {
            let scan = &mut self.unit_mut(index).scan_milliseconds;
            *scan = (*scan - tick).max(0);
        }
        // An airplane's queue timers (`EEUCAirplane::UpdateUnit` 005fe7a6): only queue 1 runs
        // one, and only once the airplane is out (`crate::queue_one`).
        if timed {
            self.queue_one_expire(index);
        }
        if flies {
            self.fly(index);
        }
        self.gate_work(index);
        self.units()[crate::map::index(index)].alive
    }

    pub(crate) fn table(&self, unit: &Unit) -> Option<&'a tai::Table<'a>> {
        self.class_table(unit.class)
    }

    /// The action table of a class's script (`class+0x370`).
    pub(crate) fn class_table(&self, class: u16) -> Option<&'a tai::Table<'a>> {
        let behaviors = self.behaviors?;
        let group = self.rules.classes[usize::from(class)].behavior_group;
        let table = behaviors.tables.get(usize::from(group));
        assert!(table.is_none_or(|t| t.action(action::IDLE).is_some()));
        assert!(usize::from(class) < self.rules.classes.len());
        table
    }

    pub(crate) fn stance(&self, unit: &Unit) -> Stance {
        let own = self.rules.classes[usize::from(unit.class)].unit_behavior;
        assert!(unit.stance != Some(u8::MAX), "a chosen stance is a position");
        let behavior = unit.stance.map_or(own, i32::from);
        let stance = self
            .behaviors
            .and_then(|b| usize::try_from(behavior).ok().and_then(|at| b.stances.get(at)).copied())
            .unwrap_or_default();
        assert!(!stance.flees || !stance.pursues_past_contact, "no stance both flees and pursues");
        assert!(usize::from(unit.class) < self.rules.classes.len());
        stance
    }

    /// Moves the unit to `action` and runs its entry code, following any action the entry
    /// switches to (`EEUnitClass::virtual_29`, `notes/actions.md` 3.2).
    ///
    /// `EEComplexUnit::SetAction` (005efcf0) refuses to take a unit that is not a building
    /// (class slot 21) out of the death family (6000 to 6005). Bodies run their death actions
    /// apart (`crate::death`), so the living units in the family here are a resource running
    /// out (ResourcesDepleting 6004) and a unit a saved game left rotting with hit points
    /// (6002), which nothing but a neighbour's call moves on ([`World::assist`], which refuses
    /// it): the refusal is held as an assertion.
    pub(crate) fn enter(&mut self, index: u32, mut next: u16) {
        // A helicopter's Idle runs the base entry, whatever it activates included, and then
        // starts the flying animation (`crate::hover`, `World::hover_idle_after`).
        let mut hovering_idle = false;
        for _ in 0..ENTRIES_MAX {
            hovering_idle |= next == action::IDLE;
            let current = self.units()[crate::map::index(index)].action;
            let building =
                crate::units::is_building(self.class_of(&self.units()[crate::map::index(index)]));
            assert!(
                building || !DYING.contains(&current) || DYING.contains(&next),
                "SetAction keeps a unit in the death family"
            );
            self.hold_shown_pitch(index, next);
            self.unit_mut(index).action = next;
            self.gate_entered(index, next);
            let head = self.units()[crate::map::index(index)].goal.target;
            let follow = self.entry(index, next);
            // The entry's physics action (`crate::behavior::physics`), before any switch, where
            // the head goal the entry was handed to has one.
            let ran = physics::entry_runs(&head, next);
            if ran && self.units()[crate::map::index(index)].action == next {
                self.set_physics(index, next);
            }
            // The common exit stamps the head goal (`stamps`); a nested entry's stamp and its
            // caller's are the same game time.
            self.stamp_goal(index, next);
            match follow {
                Some(follow) => next = follow,
                None => {
                    if hovering_idle {
                        self.hover_idle_after(index);
                        // Idle's entry clears the initial contact after the goal it activated
                        // has entered its action (0061ad41, case 5000).
                        self.unit_mut(index).contact = None;
                    }
                    return;
                }
            }
        }
        // A cycle of entries that each switch again would be a script error; stop in Idle.
        assert!(next != 0, "targets are real actions");
        self.unit_mut(index).action = action::IDLE;
        assert_eq!(self.units()[crate::map::index(index)].action, action::IDLE);
    }

    /// Entry code; returns the action it switches to, if any.
    fn entry(&mut self, index: u32, entered: u16) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.action, entered);
        assert!(unit.alive, "the dead enter nothing");
        // A load-garrison goal's hook, then a building's own entries
        // (`EEUCBuilding::EnterAction` 00601204).
        if let Some(next) = self.garrison_entry(index, entered) {
            return next;
        }
        // An unload goal's hook (`EEUGUnloadTransport` 00615d56).
        if let Some(next) = self.unload_entry(index, entered) {
            return next;
        }
        // A load goal's hook (`EEUGLoadContainer::EnterAction` 006136fc).
        if let Some(next) = self.load_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.building_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.citizen_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.herd_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.priest_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.healer_entry(index, entered) {
            return next;
        }
        if let Some(next) = self.flight_entry(index, entered) {
            return next;
        }
        if self.hover_stop_entry(index, entered) {
            return None;
        }
        if let Some(next) = self.cast_entry(index, entered) {
            return next;
        }
        if self.swing_and_walk_entry(index, entered) {
            return None;
        }
        match entered {
            action::IDLE => {
                // It stands before anything else (`+0x264` 3), so an order the idle hook gives
                // below keeps the stand as it prepares to move (`World::set_physics`).
                self.unit_mut(index).physics = Physics::Stand;
                // The idle animation and its draws come first (`EnterAction` 0061ad41).
                self.idle_animation(index);
                self.stop(index);
                // A ship takes its class's water mode again (`SetWaterMode_005ea17a(0)`).
                let class = self.class_of(&self.units()[crate::map::index(index)]).unit_class;
                if crate::collision::on_water(class) {
                    self.set_water_mode(index, false);
                }
                // The player's slot 50 (`EEPlayer::OnUnitCreated` 0055c567, a computer player's
                // 0043f7cd): `crate::computer::idle_hook`, then a unit with a short queue
                // leaves its group (`crate::active_groups`).
                self.computer_unit_idle(index);
                self.group_leave_idle(index);
                // The goal queue advances, the next goal's entry nested inside; only then is
                // the initial contact cleared (`u+0x214`, at the end of the chain `enter` runs,
                // so a PrepareToMove entered from here keeps none), and with no goal left the
                // unit's path requests are dropped (`RemoveUnitRequests_004a35aa(u, 1)`).
                // A held citizen with goals queued keeps them (`stamps`).
                let unit = self.units()[crate::map::index(index)];
                let next = if self.idle_keeps_goals(&unit) {
                    None
                } else {
                    self.advance_goal_in_entry(index)
                };
                let unit = self.units()[crate::map::index(index)];
                if next.is_none() && !unit.goal.is_some() {
                    self.remove_all_requests(unit.id);
                }
                return next;
            }
            action::CHECK_RANGE | action::SHOULD_I_FOLLOW => self.record_contact(index),
            action::REPATH_AROUND_OBSTACLE => return self.repath(index),
            action::PREPARE_TO_MOVE => return self.prepare_to_move(index),
            // GetNextAutoWaypoint advances goal queue 0 past the auto waypoint at its head
            // (`AdvanceGoalQueue` 005eae25 with 0, which first gives up the worker place), and
            // the goal that comes up is activated at once, its action entered in this same
            // entry (goal slot 21), not by the script's next transition.
            action::GET_NEXT_AUTO_WAYPOINT => return self.advance_goal_in_entry(index),
            explore::FIND_UNEXPLORED_AREA => self.find_unexplored(index),
            crate::patrol::GET_NEXT_PATROL_POINT => return self.next_patrol_point(index),
            action::GET_NEXT_MOVE_WAYPOINT => self.get_next_move_waypoint(index),
            action::STOP => self.stop_entry(index),
            action::RUN_FROM_ATTACKER => {
                // A bomber with flight time left takes commands again (005fc385).
                if self.drops_bombs(index) {
                    let unit = self.unit_mut(index);
                    unit.deaf &= unit.flight_milliseconds == 0;
                }
                return Some(self.run_from_attacker(index));
            }
            action::RETALIATE => self.retaliate(index),
            action::RETURN_TO_CONTACT => self.return_to_contact(index),
            // The attack goal's hook sends it from an open gate's door to a post.
            CHANGE_TARGET_FOR_SPECIAL_ENEMY => self.retarget_gate(index),
            _ => {}
        }
        None
    }

    /// The entries that start an animation for fighting and walking (`EnterAction` 0061ad41,
    /// `EEUGAttackUnit::EnterAction` 0060b26f); true for the actions handled here.
    fn swing_and_walk_entry(&mut self, index: u32, entered: u16) -> bool {
        use crate::animation::{ATTACK, WALK};
        if entered == action::ATTACK_ENEMY_UNIT && self.drops_bombs(index) {
            self.settle_bombing(index);
        }
        let unit = self.units()[crate::map::index(index)];
        // The ground goal's hook (0060ab08) runs both attacks alike: a bomber's goal became one.
        let ground = matches!(unit.goal.target, Target::Ground { .. });
        let swings = if entered == action::ATTACK_ENEMY_UNIT && ground {
            action::ATTACK_LOCATION
        } else {
            entered
        };
        match swings {
            action::ATTACK_ENEMY_UNIT => {
                // The swing starts; the shot goes now only if it starts on its release frame,
                // else as it crosses it, in WaitForReload (`crate::animation`).
                // Nothing asks whether the target still lives (0060b330 to 0060b33c, then
                // `UnitFireWeaponOnce_0061e11c`): a missile base whose script comes here with
                // its reload fires at the body too.
                if self.begin_attack(index) {
                    self.release_shot(index);
                }
                if matches!(unit.goal.target, Target::Unit { .. }) {
                    self.attack_entry_tail(index);
                }
            }
            action::FACE_ENEMY_UNIT => {
                // Turning to face plays the walk.
                let facing = self.aim_point(&unit).is_none_or(|point| self.faces(&unit, point));
                if !facing && unit.animation != WALK {
                    self.start_animation(index, WALK, false);
                }
                self.stop(index);
            }
            action::FACE_LOCATION => self.stop(index),
            action::ATTACK_LOCATION => {
                // As AttackEnemyUnit, at the ground goal's point.
                if let Target::Ground { x, y, point } = unit.goal.target {
                    if self.begin_attack(index) {
                        self.strike_ground(index, self.ground_goal_point((x, y), point));
                    }
                    self.attack_entry_tail(index);
                }
            }
            // The attack, held on its first frame, with physics action 3, unless it already
            // plays, the class flies (`class+0x5d4 & 1`), or a high shooter plays 8, its high
            // attack; then nothing changes, so a unit that shot keeps turning (1) as it waits
            // (0061af36..0061af7a, disassembled) **[sure]**.
            // A priest's only stands (`EEUCBasicPriest::EnterAction` 00600267, case 2021 at
            // 006002af): what it plays, the conversion's animation, goes on.
            action::WAIT_FOR_RELOAD
                if crate::conversion::PRIEST_KINDS.contains(&self.class_of(&unit).unit_class) =>
            {
                self.unit_mut(index).physics = Physics::Stand;
            }
            action::WAIT_FOR_RELOAD => {
                let class = self.class_of(&unit);
                let flies = crate::animation::AIR_CLASSES.contains(&class.unit_class);
                let high = class.shoots_high && unit.animation == crate::animation::IDLE_ALTERNATE;
                if !(flies || high || unit.animation == ATTACK) {
                    self.unit_mut(index).physics = Physics::Stand;
                    self.start_animation(index, ATTACK, true);
                }
            }
            // Advance clears the arrival flag (`u+0x33f`) before its walk (0061ad41).
            action::ADVANCE => {
                self.unit_mut(index).arrived = false;
                self.walk_animation(index, false);
            }
            // Under a location goal whose facing is completed (snapped), nothing starts; else
            // the walk animation with physics action 5 (0061b3f2, `crate::behavior::unit_facing`).
            action::TURN_TO_UNIT_FACING => {
                if !self.enters_faced(index) {
                    self.walk_animation(index, true);
                }
            }
            _ => return false,
        }
        let after = self.units()[crate::map::index(index)].animation;
        assert!(usize::from(after) < crate::animation::ANIMATIONS, "an animation it keeps");
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "no switch");
        true
    }

    /// The attack goals' entry hooks' tail (`EEUGAttackUnit::EnterAction` 0060b26f and
    /// `EEUGAttackGround`'s 0060ab08, after the shot or the reload): the target scan's
    /// countdown cleared (`u+0x2ac`), the unit stopped (`StopMoving` 005e9770), and the goal's
    /// attempts counted from 0 again (goal slot 23), so a long fight never runs out of the
    /// reachability test's attempts. An attack goal's slot 23 (0060ba00) given 0 clears its
    /// sidesteps too: a soldier who has struck since he last stepped aside may do so again.
    pub(super) fn attack_entry_tail(&mut self, index: u32) {
        self.unit_mut(index).scan_milliseconds = 0;
        self.stop(index);
        self.unit_mut(index).goal.start_over();
        let unit = self.units()[crate::map::index(index)];
        if let Target::Unit { id, .. } = unit.goal.target {
            self.sidesteps_dropped(index, id);
        }
        assert!(unit.goal.is_some(), "an attack goal's hook");
        assert_eq!(unit.scan_milliseconds, 0, "the scan comes at once");
    }

    /// The unit's goal is done: drop it and resume the interrupted goal, if it is still valid
    /// (`FUN_005eae25`); returns the action that goal starts in.
    pub(crate) fn advance_goal(&mut self, index: u32) -> Option<u16> {
        // `EEComplexUnit::AdvanceGoalQueue` (005eae25) gives up the worker place first.
        self.set_worker_place(index, None, false);
        // An auto waypoint done is popped like any head goal: the next head is the next auto
        // waypoint's location goal, or the goal the chain led to. Each is activated as any goal
        // that comes up is (slot 21, 005eaf35), so a waypoint that lets the unit fight makes its
        // target scan due at once (0061529e).
        if self.pass_auto_waypoint(index) {
            if let Some(start) = self.goal_start(index) {
                return Some(start);
            }
        }
        // Auto waypoints waiting behind the attack now done come to the head, leading to the
        // goal kept behind them (`crate::routes::Chain::behind`).
        let unit = self.units()[crate::map::index(index)];
        if unit.chain.waits_behind(&unit.goal, &self.goal_front(&unit)) {
            let (kept, spot) = self.goal_pop_front(index);
            self.goal_dropped(index, &unit.goal);
            let unit = self.unit_mut(index);
            unit.goal = unit.chain.come_forward(kept);
            // The goal the auto waypoints lead to keeps its point while they head the queue
            // (none of them reads it).
            unit.spot = spot;
            assert!(unit.chain.head(&unit.goal).is_some(), "an auto waypoint at the head");
            return self.goal_start(index);
        }
        // The head goes and the next comes up; one no longer valid (slot 28) is popped in turn,
        // until a valid goal is activated (slot 21) or none is left.
        let mut start = None;
        for _ in 0..=QUEUED_MAX {
            if !self.goal_come_up(index).is_some() {
                break;
            }
            start = self.goal_start(index);
            if start.is_some() {
                break;
            }
        }
        if start.is_none() {
            self.head_dropped(index);
            self.unit_mut(index).goal = Goal::default();
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(start.is_some() || unit.queued.is_empty(), "only a valid goal stops the popping");
        assert!(start.is_some() == unit.goal.is_some());
        start
    }

    /// The action the unit's goal starts or resumes in, `None` when it is no longer valid.
    pub(crate) fn goal_start(&mut self, index: u32) -> Option<u16> {
        let goal = self.units()[crate::map::index(index)].goal;
        let start = match goal.target {
            Target::None => None,
            Target::Location { .. } => Some(self.activate_location(index)),
            Target::Explore { .. } => Some(explore::FIND_UNEXPLORED_AREA),
            Target::Patrol { .. } => Some(self.activate_patrol(index)),
            // Slot 28 (0060e247) asks for a citizen's or a fishing boat's class. An airplane
            // copies either from its carrier's commands behind another goal
            // (`crate::behavior::launch_copies`), and passes it over as it comes up.
            Target::Gather { .. } | Target::Build { .. }
                if !self.takes_work(&self.units()[crate::map::index(index)]) =>
            {
                None
            }
            Target::Gather { resource, .. } => {
                Some(if resource.is_some() { citizen::MOVE_TO_WAITING_AREA } else { action::IDLE })
            }
            // Slot 28 never asks whether the site still stands: MoveToRepairSite then finds it destroyed and sends the citizen to Idle.
            Target::Build { .. } => Some(citizen::MOVE_TO_REPAIR_SITE),
            // Slot 28 (`World::attack_valid`), then slot 21: InitialAttackState (0060b498).
            Target::Unit { id, .. } => {
                let unit = self.units()[crate::map::index(index)];
                self.attack_valid(&unit, id).then_some(action::INITIAL_ATTACK_STATE)
            }
            // Slot 28 (00612fac): `CanHealUnit_00630e07`, so a patient already whole, or not hurt
            // enough for the healer, is passed over like one that is gone.
            Target::Heal { id, .. } => {
                let unit = self.units()[crate::map::index(index)];
                self.heal_valid(&unit, id).then_some(healers::healer::TURN_TO_FACE_HEALEE)
            }
            // Slot 28 (004c209f) asks for a class with a projectile, slot 21 is the attack's
            // (0060b498): the script goes on to FaceLocation a turn later **[sure: NeoEE's
            // unit after its last auto waypoint, `cargo oracle hunt`, 2026-12-22]**.
            Target::Ground { .. } => {
                let unit = &self.units()[crate::map::index(index)];
                self.class_of(unit).has_projectile().then_some(action::INITIAL_ATTACK_STATE)
            }
            // A cast resumes as it began, by preparing to move (`EEMCastCalamity::Execute`).
            Target::Cast { .. } => Some(action::PREPARE_TO_MOVE),
            // `EEUGLoadGarrison::Activate` (0061459e): PrepareToMove, for a living building.
            Target::Garrison { .. } => Some(action::PREPARE_TO_MOVE),
            Target::Board { .. } => self.activate_boarding(index),
            // `EEUGUnloadTransport` slot 12 (0061614c): PrepareToMove, its point asked again
            // for a computer player's citizens (00615e6a, `crate::computer::island`).
            Target::Unload { .. } => {
                self.unload_reapproached(index);
                Some(action::PREPARE_TO_MOVE)
            }
            // `EEUGLoadTransport` slot 12 (0061614c): PrepareToMove.
            Target::Load { .. } => Some(action::PREPARE_TO_MOVE),
        };
        assert!(start.is_none() || goal.is_some(), "only a goal starts an action");
        assert!(start != Some(0), "a real action");
        start
    }

    /// Puts `goal` at the head of goal queue 0 (`PushUnitGoal_005f05bd`): with `keep`, the
    /// current goal waits behind it, its path attempts reset (slot 23 with 0); without, the
    /// current goal is replaced and the goals behind it stay. Either way the unit keeps its
    /// worker place, which a caller that means to give it up does itself.
    pub(crate) fn push_goal(&mut self, index: u32, goal: Goal, keep: bool) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let (goal, asked) = self.attack_goal_asked(index, goal);
        self.push_made_goal(index, (goal, asked), keep);
    }

    /// [`World::push_goal`] for a goal already counted as made (`crate::crowding`): the
    /// replaced head is destroyed. The worker place stays whatever the goal: every goal class's
    /// slot 26, which the pop calls on the replaced head, is the empty `0054a4c7` (read from
    /// each `EEUG*` vtable), and `SetWorkerPlace` (005f007a) is called only by the queue's
    /// clearing and advance, the kill, a load, and the gather's own steps. So a citizen ordered
    /// off its resource by a bare push (a patrol, a drop-off with nothing to deliver, a
    /// resource outside its zone, a ride, a smart farmer's walk) keeps its place, and a waiter
    /// its turn, until its queue next advances or is cleared. `asked` is the point an attack
    /// goal is made with when that is not its target's ([`World::attack_goal_asked`]).
    fn push_made_goal(&mut self, index: u32, (goal, asked): (Goal, Spot), keep: bool) {
        let unit = self.units()[crate::map::index(index)];
        let place = unit.place;
        // The waypoints waiting behind an attack know it by its target alone. A new attack on
        // the same unit is another goal, so they are laid down behind the one they follow.
        if unit.chain.behind && unit.chain.routed(&goal.target) {
            self.lay_waypoints_down(index);
        }
        if !keep {
            // A passenger's clone goes without its slot 19, so its transport waits on for it.
            self.still_awaited(index);
            let unit = self.units()[crate::map::index(index)];
            if unit.chain.head(&unit.goal).is_some() && unit.chain.order.auto() {
                // Another run of waypoints follows the chain's: they are popped with them.
                self.skip_auto_waypoints(index);
            }
            // Waypoints waiting behind the attack replaced wait on behind the new goal.
            if unit.chain.waits_behind(&unit.goal, &self.goal_front(&unit)) {
                self.lay_waypoints_down(index);
            }
            // `PushUnitGoal_005f05bd` without keep (005f066c..005f06e2, read from the code):
            // while the head is a location goal (`EEUGLocation`, RTTI 008a2998) with `+0x32`
            // set, an auto waypoint, it is popped; then, the queue not empty, the head once
            // more: so a walked chain's waypoints go with the order they lead to. The port's
            // waypoints lead only from the head (`routes::Chain`, not `behind`), so dropping
            // the head and the chain's order (`World::head_dropped`) is that pop, and the chain
            // leads no more once the new goal heads the queue (`Chain::head` asks for its own
            // waypoint at the head); a chain `behind` the head was laid down above, as the
            // original's loop stops at a head that is no auto waypoint.
            self.head_dropped(index);
            if unit.chain.head(&unit.goal).is_some() {
                // The chain dropped with it leads from no goal of the queue at the same place.
                self.unit_mut(index).chain.clear_waypoints();
            }
            // The new goal has no waiting spot yet: the spot is the goal's own (`made_spot`
            // below). The worker place (`u+0x1f8`) stays as it is: every goal class's slot 26,
            // which the pop calls on the replaced head, is the empty `0054a4c7` (read from each
            // `EEUG*` vtable). A citizen that flees or garrisons keeps its place until its
            // queue advances or is emptied, which give it up (005eae25, 005e9664).
            self.unit_mut(index).spot = None;
        }
        let unit = self.units()[crate::map::index(index)];
        let waiting = unit.queued.len();
        if keep && unit.goal.is_some() {
            // The interrupted goal waits with the point it had; a walk's first waypoint with
            // that of the gather it leads to, which the original keeps as a goal behind it.
            let walked = unit.chain.head(&unit.goal).is_some();
            let spot = match unit.goal.target {
                Target::Gather { .. } => Some(self.gather_point(&unit)),
                _ if walked && matches!(unit.chain.order.target, Target::Gather { .. }) => {
                    unit.spot.or_else(|| self.made_spot(&unit.chain.order))
                }
                // An attack keeps the point its GetDestination stored (`+0x20..+0x28`).
                Target::Unit { .. } => attack_stands(&unit),
                _ if walked && matches!(unit.chain.order.target, Target::Unit { .. }) => {
                    attack_stands(&unit)
                }
                _ => None,
            };
            let mut waiting = unit.goal;
            waiting.start_over();
            // The new goal has no sidesteps yet, and the one that waits has none left: its
            // attempts are set to 0 (0060ba00).
            for target in [waiting.target, goal.target] {
                if let Target::Unit { id, .. } = target {
                    self.sidesteps_dropped(index, id);
                }
            }
            self.goal_push_front(index, waiting, spot);
            // With the standing point it last had too (`+0x2c`), not the new head's.
            // A build goal keeps its point the same way (`goal+0x20`).
            let order = if walked { unit.chain.order.target } else { unit.goal.target };
            let stands = spot.is_some() || matches!(order, Target::Build { .. });
            if stands && !self.units()[crate::map::index(index)].queued.is_empty() {
                self.goal_stands(index, 0, unit.approach);
            }
        }
        // `Chain::head` knows a walk's first waypoint by its place alone. A new goal at the
        // same place (an attack's firing spot, 00459dc6) is another goal, so the walk waiting
        // behind it is laid down first, its waypoints marked as the original's are (`+0x32`).
        if self.units()[crate::map::index(index)].chain.head(&goal).is_some() {
            self.lay_waypoints_down(index);
        }
        // A gather goal is made with its point (`EEUGGather::EEUGGather` 0060f6a4,
        // `super::gather_conditions`).
        let made = self.made_spot(&goal);
        let unit = self.unit_mut(index);
        // A new goal ends high mode (`PushUnitGoal_005f05bd`).
        unit.high = false;
        unit.goal = goal;
        unit.spot = made;
        if let Some((x, y, z)) = made {
            // Its standing point is made on it, whatever the goal before stood at.
            (unit.approach, unit.lead_height) = (Some((x, y)), Some(z));
        }
        // Made with no stamp (`+0x0c` 0, `EEUnitGoal` 006283ab), until an entry stamps it.
        unit.goal_stamp = 0;
        if unit.queued.is_empty() {
            self.goal_made(index, 0);
        }
        self.build_head_made(index);
        self.asked_point_kept(index, asked);
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.goal.is_some());
        assert_eq!(unit.place, place, "the place kept");
        assert_eq!(goal.attempts, 0, "a new goal has not tried yet");
        assert!(unit.queued.len() >= waiting, "nothing behind is lost");
    }

    /// Whether the goal at the head of unit `index`'s queue does nothing when activated: the
    /// slot 21 of a cast (`EEUGCastCalamity`) and of a heal is empty (006048ab), and an unload's
    /// (`EEUGUnloadTransport::Activate` 00615e6a) asks for somebody aboard first (00615e98), so
    /// a transport given the same unload several times stays Idle once it is empty. A patrol's
    /// (006158db) looks for the point nearest the unit, and a group with none left gives none.
    pub(crate) fn starts_nothing(&self, index: u32) -> bool {
        let unit = &self.units()[crate::map::index(index)];
        let inert = match unit.goal.target {
            Target::Cast { .. } | Target::Heal { .. } => true,
            Target::Unload { .. } => self.aboard(unit.id).0 == 0,
            Target::Patrol { group, .. } => self.patrols[usize::from(group)].count == 0,
            _ => false,
        };
        assert!(!inert || unit.goal.is_some(), "a goal");
        inert
    }

    /// [`World::advance_goal`] for a caller that enters the action it returns: nothing when the
    /// goal that comes up does nothing as it is activated, so the unit stays in its action.
    fn advance_goal_in_entry(&mut self, index: u32) -> Option<u16> {
        let start = self.advance_goal(index);
        let entered = start.filter(|_| !self.starts_nothing(index));
        assert!(entered.is_none() || start == entered, "the goal's own start");
        assert!(start.is_none() || self.units()[crate::map::index(index)].goal.is_some());
        entered
    }

    /// [`World::advance_goal`] with the goal that comes up activated as `AdvanceGoalQueue`
    /// (005eae25) does itself (goal slot 21): the unit enters the action that goal starts in,
    /// for a caller that then gives it another. A cast's and a heal's slot 21 (006048ab) does
    /// nothing, so under those the unit stays in the action it was in.
    pub(crate) fn advance_and_activate(&mut self, index: u32) {
        assert!(self.units()[crate::map::index(index)].action != 0, "a scripted unit");
        if let Some(start) = self.advance_goal_in_entry(index) {
            self.enter(index, start);
        }
        assert!(self.units()[crate::map::index(index)].alive, "an activation never kills");
    }

    /// `AdvanceGoalQueue_005eae25(0)` then `PushUnitGoal_005f05bd(goal, 0, 0)`, as a trigger's
    /// turn (005aee9a), flight (005b32cb) and casts (005b32cb, 005b1f5b) and the explore order
    /// (005dd463, 11002) give their goal: the head goes, the next valid goal is activated and
    /// then replaced, and the goals farther back wait behind the new one.
    pub(crate) fn advance_and_push(&mut self, index: u32, goal: Goal) {
        assert!(goal.is_some(), "a goal to give");
        self.advance_and_activate(index);
        self.push_goal(index, goal, false);
        assert_eq!(self.units()[crate::map::index(index)].goal.target, goal.target, "the head");
    }

    /// Empties goal queue 0 (`ClearGoalQueue_005e9664` with 0): every goal is detached, the
    /// worker place given up, and the goal's waiting spot forgotten; an airport or a carrier
    /// also lets the airplanes waiting to take off go ([`World::clear_queued_airplanes`]).
    pub(crate) fn clear_goals(&mut self, index: u32) {
        // Every goal's slot 19 is called first (`crate::computer::abandoned`).
        self.goals_leave(index);
        self.garrison_goals_leave(index);
        self.set_worker_place(index, None, false);
        self.goals_clear(index);
        self.head_dropped(index);
        self.waypoints_emptied(index);
        let unit = self.unit_mut(index);
        unit.goal = Goal::default();
        unit.spot = None;
        assert!(unit.queued.is_empty(), "nothing waits");
        assert!(!unit.goal.is_some(), "no head");
        let _ = self.clear_queued_airplanes(index, None);
    }

    /// `EEComplexUnit::DropUnsuitedGoals` (005ede89, called by `ReplaceUnitWithClass_0062f192`
    /// once a unit has its new class): while the head of goal queue 0 is no longer valid for
    /// the unit (slot 28), it is popped and the next comes up, not activated.
    pub(crate) fn drop_unsuited_goals(&mut self, index: u32) {
        for _ in 0..=QUEUED_MAX {
            let unit = self.units()[crate::map::index(index)];
            if !unit.goal.is_some() || self.goal_valid(&unit) {
                break;
            }
            self.goal_come_up(index);
        }
        let unit = self.units()[crate::map::index(index)];
        assert!(!unit.goal.is_some() || self.goal_valid(&unit), "a valid head or none");
        assert!(unit.goal.is_some() || unit.queued.is_empty(), "none waits behind no head");
    }

    /// Whether the unit's head goal is still valid for it (goal slot 28, `notes/actions.md`
    /// 1.1): an attack's as [`World::attack_valid`]; a heal's [`World::heal_valid`]; every other goal
    /// always, but a gather or a build only for a unit that works ([`World::takes_work`]), a
    /// build's even on a site that is gone (0060e247 asks the unit's class alone).
    fn goal_valid(&self, unit: &Unit) -> bool {
        let valid = match unit.goal.target {
            Target::Unit { id, .. } => self.attack_valid(unit, id),
            Target::Heal { id, .. } => self.heal_valid(unit, id),
            Target::Gather { .. } | Target::Build { .. } => self.takes_work(unit),
            _ => true,
        };
        assert!(unit.goal.is_some(), "a goal to test");
        assert!(!valid || unit.goal.target != Target::None);
        valid
    }

    /// `EEUGAttackUnit`'s slot 28 (0060b96b, read with the disassembly) for `unit` attacking
    /// `target`: a target object (`+0x30`, which the goal's reference keeps whatever becomes of
    /// the unit: the port's slot, never used again), of another player
    /// (`+0x18`), one the attacker's player is at war with (`player+0x9e4[index]`), and either
    /// the attacker's class fires no ammunition (`class+0x4c8` below 0) or the target's class
    /// can be damaged ([`World::damageable`]) and the family table as read
    /// (`DAT_008d200c[family +0x4c4][ammunition]`) is above 0. Whether the target lives or
    /// stands on the map is not asked: a dead, deleted or garrisoned target keeps the goal valid,
    /// and so does one made anew or given away this tick, which the goal follows at its end.
    pub(crate) fn attack_valid(&self, unit: &Unit, target: u32) -> bool {
        let Some(target) = self.unit_or_replaced(target) else { return false };
        if target.owner == unit.owner || !self.at_war(unit.owner, target.owner) {
            return false;
        }
        let ammunition = self.class_of(unit).ammo_type;
        if ammunition < 0 {
            return true;
        }
        let theirs = self.class_of(&target);
        let fraction = self.rules.combat.family_fraction(
            theirs.family,
            ammunition,
            crate::combat::Handicap::None,
        );
        let valid = self.damageable(target.class) && fraction > 0.0;
        assert!(target.owner != unit.owner, "another player's");
        assert!(!valid || fraction > 0.0, "the table lets it hurt");
        valid
    }

    /// A player's order for a scripted unit (`EEActiveGroup::DispatchGoal` 005dd463,
    /// `IssueMoveGoals_005db641`): shift-queued (`queued`, the group's `+0xb5`) behind a unit
    /// with a goal, it is appended and the unit carries on; otherwise goal queue 0 is emptied
    /// (`ClearGoalQueue_005e9664`) and the order heads it. True when it heads the queue, so
    /// the caller enters its first action.
    pub(crate) fn give_order(&mut self, index: u32, goal: Goal, queued: bool) -> bool {
        // The order's goal is made before the queue is emptied (`crate::crowding`).
        let made = self.attack_goal_asked(index, goal);
        self.give_made_order(index, made, queued)
    }

    /// [`World::give_order`] of a member's copy of its group's goal, which stays aimed as the
    /// group's leader aimed it ([`World::attack_goal_copied`]).
    pub(crate) fn give_copied_order(&mut self, index: u32, goal: Goal, queued: bool) -> bool {
        assert!(goal.is_some(), "a group's goal");
        self.attack_goal_copied(index, &goal);
        let heads = self.give_made_order(index, (goal, None), queued);
        assert!(heads || queued, "only a queued order waits");
        heads
    }

    /// [`World::give_order`] for a goal already counted as made.
    fn give_made_order(&mut self, index: u32, made: (Goal, Spot), queued: bool) -> bool {
        let goal = made.0;
        if queued && self.units()[crate::map::index(index)].goal.is_some() {
            self.append_made_goal(index, made);
            return false;
        }
        self.clear_goals(index);
        self.push_made_goal(index, made, false);
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.queued.is_empty(), "the order alone");
        assert_eq!(unit.goal, goal, "the order heads the queue");
        true
    }

    /// Puts `goal` at the back of goal queue 0 (`AppendGoal_004412d4` with 0), behind the
    /// current goal, which carries on. A unit with no
    /// goal takes it as its head, not yet started, as the original's refresh of the head does.
    pub(crate) fn append_goal(&mut self, index: u32, goal: Goal) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let made = self.attack_goal_asked(index, goal);
        self.append_made_goal(index, made);
    }

    /// [`World::append_goal`] for a member's copy of its group's goal
    /// ([`World::attack_goal_copied`]).
    pub(crate) fn append_copied_goal(&mut self, index: u32, goal: Goal) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.attack_goal_copied(index, &goal);
        self.append_made_goal(index, (goal, None));
    }

    /// [`World::append_goal`] for a goal already counted as made.
    fn append_made_goal(&mut self, index: u32, (goal, asked): (Goal, Spot)) {
        assert!(goal.is_some(), "a goal to append");
        // A gather goal is made with its point, which it keeps while it waits.
        let made = self.made_spot(&goal);
        self.goal_made(index, 0);
        let unit = self.unit_mut(index);
        if !unit.goal.is_some() {
            assert!(unit.queued.is_empty(), "no goal waits behind no head");
            unit.goal = goal;
            unit.spot = made;
            if let Some((x, y, z)) = made {
                (unit.approach, unit.lead_height) = (Some((x, y)), Some(z));
            }
            self.build_head_made(index);
            self.asked_point_kept(index, asked);
            return;
        }
        self.goal_push_back(index, goal, made.or(asked));
        assert!(self.units()[crate::map::index(index)].goal.is_some(), "behind a head");
    }

    /// The target of an attack goal, which may be the unit itself: an attack order gives every
    /// member of its group a copy of the goal, the one it is aimed at too (`DispatchGoal`
    /// 005dd463 tests no member against the target), and the goal's own test (0060b96b) ends it
    /// at the next look, since a unit's owner is no enemy of its own.
    pub(crate) fn goal_target(&self, unit: &Unit) -> Option<u32> {
        let target = match unit.goal.target {
            Target::Unit { id, .. } => Some(id),
            _ => None,
        };
        assert!(target.is_none() || unit.goal.is_some());
        assert!(target != Some(unit.id) || !self.attack_valid(unit, unit.id), "never a valid one");
        target
    }

    /// The initial contact location's record (CheckRange's and ShouldIFollowEnemyUnit's
    /// entries, 0061ad41 cases 0x7dd and 0x7e8 through `FUN_005fe8e6`, and PrepareToMove's,
    /// 006222a8): with none held (`u+0x214` still −10000), the point `(x, y, 0)` into `u+0x118`
    /// and the yaw read back from the transformation's forward axis (`(0, 1, 0)` turned,
    /// `UMArcTan2(−f.x, f.y)`, [`World::held_heading`]) into `u+0x214`. An airplane's own
    /// entries (005fbba0, 005fc3ef and 005fc428) record its whole place, its height with it,
    /// and the yaw 0.
    fn record_contact(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if unit.contact.is_none() {
            let airplane = crate::airplane_crash::is_airplane(self, &unit);
            let (yaw, height) =
                if airplane { (0.0, unit.z) } else { (self.held_heading(&unit), 0.0) };
            let unit = self.unit_mut(index);
            unit.contact = Some((unit.x, unit.y));
            unit.contact_point = (unit.x, unit.y);
            (unit.contact_yaw, unit.contact_height) = (yaw, height);
        }
        let after = self.units()[crate::map::index(index)];
        assert!(after.contact.is_some());
        assert!(after.contact_yaw.abs() <= crate::scalar::PI, "a yaw read back");
        assert!(after.action != 0, "scripted units fight");
    }

    /// PrepareToMove's entry: give up past the attempt limit, else plan a path to the goal.
    fn prepare_to_move(&mut self, index: u32) -> Option<u16> {
        // The airplane's and the air animal's own entries ask no limit (005fc48f, 005fad13).
        if self.flies(&self.units()[crate::map::index(index)]) {
            return self.prepare_to_fly(index);
        }
        // The three helicopter classes' EnterAction (0060462a, 0060510f, 00604bbe) takes 8000
        // itself, before the base's attempt limit: a helicopter never gives a goal up here
        // (`crate::hover`).
        if self.hover_prepare(index) {
            return None;
        }
        // EnterAction's case 8000 (0061ad41) first gives a goal past its attempt limit up
        // (goal `+0x18` against slot 11), then asks the class (slot 52).
        let goal = self.units()[crate::map::index(index)].goal;
        if attempt_limit(goal.target).is_some_and(|limit| goal.tried() > limit) {
            return Some(action::IDLE);
        }
        let unit = self.units()[crate::map::index(index)];
        // An auto waypoint's location goal is never routed itself (`+0x32`, `crate::routes`).
        let auto = unit.chain.head(&unit.goal).is_some();
        // A hand-to-hand attacker that gave its target up goes on with the point its search left
        // (the old target's position, or the last spot tried beside it; (0, 0, 0) as passed in
        // when none was, `crate::behavior::melee`): it asks for a path there, in CheckRange when
        // another target was found (`GiveUpOnUnreachableTarget_0062cd12`), else still in
        // PrepareToMove.
        let Some(destination) = self.goal_destination_giving_up(index) else {
            return Some(action::IDLE);
        };
        self.stop(index);
        // A ship takes its water mode from the tile it stands on before it plans
        // (`PrepareToMove` 006222a8, `SetWaterMode_005ea17a(1)`; `crate::water`).
        if crate::collision::on_water(self.class_of(&unit).unit_class) {
            self.set_water_mode(index, true);
        }
        // The original skips the request only when the unit stands exactly on the goal's
        // point (`EEUnitClass::PrepareToMove` 006222a8 compares the position's three floats
        // with the destination's), so a unit on the goal's tile but off its point still plans:
        // one waypoint, the point (neoee-12, Child Citizen 0x02000018, `notes/parity.md` 7.12).
        // The point and its height: `crate::behavior::points`. A class with no top speed
        // (`stats+0xac` not above 0) makes no request at all.
        let here = self.units()[crate::map::index(index)];
        let on_point = self.on_destination_point(&here, destination);
        let moves = self.class_of(&here).maximum_velocity > 0.0;
        if moves && on_point {
            // There already, it drops what it still waited for (006222a8).
            self.remove_all_requests(here.id);
        }
        if moves && !on_point {
            // Only a request records the contact and counts an attempt (006222a8). An attack
            // goal's target tile was recorded by its destination (`RecordTargetTile_0060b9d8`,
            // `crate::behavior::approach`).
            self.record_contact(index);
            let unit = self.unit_mut(index);
            unit.goal.try_again(1);
            // A goal not routed yet (its `+0x1d` clear) asks the path request for a sub-sector
            // route first (`RequestUnitPath_004a1aff`'s graph flag).
            let unit = self.units()[crate::map::index(index)];
            if !auto && !unit.goal.routed() {
                self.routes.routing = true;
            }
            // A group move's goal asks for its first full search capped (`+0x34` 1 pushes 15,
            // then becomes 2; `crate::group_move`).
            if unit.capped.is_some() && unit.capped == unit.goal.target.point_words() {
                self.unit_mut(index).capped = None;
                self.paths.fixed_cap = Some(crate::paths::GROUP_FIRST_CAP);
            }
            self.plan_to(index, destination);
            self.routes.routing = false;
            self.paths.fixed_cap = None;
        }
        let after = self.units()[crate::map::index(index)];
        assert!(after.goal.tried() > 0 || !moves || on_point, "a request counts");
        assert!(after.contact.is_some() || !moves || on_point, "a request records");
        None
    }

    /// PrepareToMove's entry for an airplane (`EEUCAirplane::EnterAction` 005fbba0) or an air
    /// animal (`EEUCAirAnimal::EnterAction` 005fa9f2), case 8000: the straight flight to the
    /// goal's own point ([`World::flight_aim`]), even on its own tile, the flying animation
    /// (13), and the cruise altitude toward the top waypoint, by class slot 9
    /// (`GetAltitudeAt`) with the order 5 the entry set (005fc1f2, 005fabd1). No attempt is
    /// counted, and only the airplane records its initial contact, with the yaw 0
    /// and its own height (005fc4b5 to 005fc4ea): the straight flight is always found.
    fn prepare_to_fly(&mut self, index: u32) -> Option<u16> {
        assert!(self.flies(&self.units()[crate::map::index(index)]), "a flier in flight");
        let Some(to) = self.flight_aim(index) else { return Some(action::IDLE) };
        self.stop(index);
        let bird = self.class_of(&self.units()[crate::map::index(index)]).unit_class
            == crate::physics::AIR_ANIMAL;
        let flier = self.unit_mut(index);
        if !bird && flier.contact.is_none() {
            (flier.contact, flier.contact_yaw) = (Some((flier.x, flier.y)), 0.0);
            (flier.contact_point, flier.contact_height) = ((flier.x, flier.y), flier.z);
        }
        if flier.capped.is_some() && flier.capped == flier.goal.target.point_words() {
            flier.capped = None;
        }
        if !flier.held {
            self.plan_flight(index, to);
        }
        self.start_animation(index, crate::animation::WALK, false);
        self.unit_mut(index).bank = 0;
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
        let after = self.units()[crate::map::index(index)];
        assert!(after.contact.is_some() || bird, "an airplane records");
        None
    }

    /// RetaliateAgainstAttacker's entry (`virtual_54`): attack the attacker, the current goal
    /// waiting behind, and bring in the allies nearby ([`World::assist`]).
    fn retaliate(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        self.unit_mut(index).attacker = None;
        // Whether it still lives is not asked: the answer to one that fell since is an attack on
        // its body, which the next turn gives up, for the unit and the allies it calls alike.
        // One off the map (at −10000) is let go **[port]**.
        if let Some(attacker) = unit.attacker.and_then(|a| self.body_named(a)).filter(|a| !a.held) {
            // An attacker the owner does not see is gone to, not attacked, by a unit that moves
            // (00623488 to 00623500): a location goal at its exact point, height 0, which may
            // fight on its way (`+0x30` clear).
            let seen = crate::triggers::conditions::visible_to(self, &attacker, unit.owner, true);
            let moves = self.class_of(&unit).maximum_velocity != 0.0;
            let target = if seen || !moves {
                Target::Unit { id: attacker.id, tile: self.attack_tile(&attacker) }
            } else {
                let tile = crate::physics::waypoint(attacker.tile());
                let (x, y, z) = (attacker.x.to_bits(), attacker.y.to_bits(), 0);
                let point = Point::Exact { x, y, z };
                let facing = Facing::NONE.with_engage(true);
                Target::Location { x: tile.0, y: tile.1, point, facing }
            };
            let goal = Goal { target, player: false, attempts: 0 };
            self.push_goal(index, goal, true);
            assert!(self.units()[crate::map::index(index)].goal.is_some(), "a goal to answer by");
            self.assist(index, &attacker, goal);
        }
        assert_eq!(self.units()[crate::map::index(index)].attacker, None);
    }

    /// The units that may join victim `index`'s answer to `attacker`, before what their goals
    /// and paths say ([`World::assist`]), in the order they are asked, written to `found`;
    /// returns how many.
    fn assistants(
        &self,
        index: u32,
        attacker: &Unit,
        found: &mut [u32; crate::regions::FOUND_MAX],
    ) -> usize {
        let victim = &self.units()[crate::map::index(index)];
        let count = self.units_in_circle((victim.x, victim.y), ASSIST_RANGE, found);
        found[..count].reverse();
        let mut kept = 0usize;
        for at in 0..count {
            let ally = &self.units()[crate::map::index(found[at])];
            let class = self.class_of(ally);
            let stance = self.stance(ally);
            let moves = stance.moves_freely
                || if class.melee { stance.melee_moves_freely } else { stance.ranged_moves_freely };
            let joins = ally.id != attacker.id
                && ally.alive
                && ally.hit_points > 0
                && !ally.held
                && ally.owner == victim.owner
                && ally.action != 0
                && stance.engages
                && moves
                && class.unit_class != crate::units::CITIZEN_CLASS
                && self.can_attack_target(ally, attacker);
            if joins {
                found[kept] = found[at];
                kept += 1;
            }
        }
        assert!(kept <= count, "only units found");
        let last = kept.checked_sub(1).map(|at| &self.units()[crate::map::index(found[at])]);
        assert!(last.is_none_or(|ally| ally.owner == victim.owner), "its own player's");
        kept
    }

    /// Allies joining a retaliation (`virtual_54` 00623450, `notes/actions.md` 3.2), unless the
    /// victim is nature's, or a citizen or fishing boat struck by nature: the units
    /// `FindUnitsInCircle_00635f39` lists within 5 tiles of it, visited last to first. Each of
    /// its owner's with hit points (`+0x3c`) that engages and moves freely, is no citizen, can
    /// hurt the attacker's class (`CanAttackTarget_004c02a3`) and has no goal, or an attack of
    /// its own choosing on a building that cannot hurt, takes the same goal (its own kept
    /// behind) and enters the goal's first action.
    ///
    /// An ally that has given the attacker up (`crate::behavior::unreachable`) stays out, and
    /// one that cannot come within its range of the attacker (`crate::can_path`) marks it so.
    /// The class flag `+0x620` is the projectiles' (`crate::crowding`), which are no units here.
    ///
    /// The victim itself is asked with the rest, which the original never leaves out: its new
    /// goal keeps it from joining (but for an attack on a building that cannot hurt), after the
    /// lookup at 00623629 has dropped its own mark of the attacker if either has left its tile
    /// since. Oracle seed 20003 has it at tick 7738: a member that looked its attacker up there
    /// marks it afresh three ticks later, where the old mark would have been kept.
    ///
    /// The attacker is never one of them. The original has no test for it, and needs none:
    /// `TakeDamage` remembers only another player's unit ([`World::blames`]), and a unit that
    /// changes hands is made anew while the old one is killed with its old owner
    /// (`ChangeUnitOwner_00638670`, `ReplaceUnitForNewOwner_0062f2e5`), the swap leaving
    /// `+0x1dc` alone (00547025), so the attacker remembered never becomes the victim's own. In
    /// play the port gives such a unit a new id (`crate::rebuilt`), which the one remembered no
    /// longer finds; the test here keeps that true of a unit that kept its id **[port]**.
    fn assist(&mut self, index: u32, attacker: &Unit, goal: Goal) {
        let victim = self.units()[crate::map::index(index)];
        let against = self.index_of(attacker.id);
        let worker = |class: i32| {
            matches!(class, crate::units::CITIZEN_CLASS | crate::units::FISHING_BOAT_CLASS)
        };
        let kind = self.class_of(&victim).unit_class;
        if victim.owner == 0 || (worker(kind) && attacker.owner == 0) {
            return;
        }
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.assistants(index, attacker, &mut found);
        let mut joined = 0usize;
        for other in found[..count].iter().copied() {
            let ally = self.units()[crate::map::index(other)];
            // An ally that has given the attacker up stays out (`IsTargetMarkedUnreachable`,
            // asked after the class tests and before the goal test).
            let joins = ally.hit_points > 0
                && against.is_none_or(|a| !self.marked_unreachable(other, a, true))
                && (!ally.goal.is_some()
                    || !ally.goal.player && self.attacks_defenceless_building(&ally));
            // Last, the path test: an ally that cannot come within range marks the attacker
            // unreachable instead of joining (`CanPathToUnit_0062d696`, `MarkTargetUnreachable`).
            // A body the table no longer has is asked the same, and has no mark to take.
            if joins && !self.can_path_to_body(other, attacker).0 {
                if let Some(a) = against {
                    self.mark_unreachable(other, a);
                }
                continue;
            }
            // Only one whose script has the goal's first action (`GetActionEntry_00622017` of the
            // goal's slot 12): a tower takes no walk to an attacker nobody sees.
            let attack = matches!(goal.target, Target::Unit { .. });
            let first = if attack { action::CHECK_RANGE } else { action::PREPARE_TO_MOVE };
            let joins = joins && self.table(&ally).is_some_and(|t| t.action(first).is_some());
            if joins {
                self.push_goal(other, goal, true);
                assert!(self.units()[crate::map::index(other)].goal.is_some(), "the victim's goal");
                // `SetAction` (005efcf0) takes no unit out of the death family.
                if !DYING.contains(&ally.action) {
                    self.enter(other, first);
                }
                assert!(self.units()[crate::map::index(other)].action != 0, "in an action");
                joined += 1;
            }
        }
        assert!(joined <= count, "each joins once");
        assert!(victim.owner != 0, "nature's units call no one");
    }

    /// ReturnToInitialContactLocation's entry (0061ad41 case 0x7ea): walk back to where the
    /// fight began. The goal (`EEUGLocation` 00614d47) is at the recorded point itself,
    /// `(x, y, 0)` or an airplane's with its height, not player-initiated, its no-engage byte clear, and facing required with
    /// the recorded yaw; it goes in front with keep when the head is a location, patrol or
    /// explore goal (types 1, 9 and 10), and the scan countdown is cleared.
    fn return_to_contact(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some((x, y)) = unit.contact else { return };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a map position"
        )]
        let (tile_x, tile_y) = (x as u16, y as u16);
        let facing = Facing::new(unit.contact_yaw, true).with_engage(true);
        let point = Point::exact(x, y, unit.contact_height);
        let target = Target::Location { x: tile_x, y: tile_y, point, facing };
        let keep = matches!(
            unit.goal.target,
            Target::Location { .. } | Target::Patrol { .. } | Target::Explore { .. }
        );
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, keep);
        self.unit_mut(index).scan_milliseconds = 0;
        assert!(self.units()[crate::map::index(index)].goal.is_some());
        assert!(!self.units()[crate::map::index(index)].goal.player, "the unit's own idea");
    }

    /// `TakeDamage`'s notification (006172bc, 00617380 to 00617431), before the blow lets any
    /// passenger out, is told to the owner or takes a hit point: a blow from a unit a complex
    /// victim may turn on ([`World::blames`]) is remembered (`SetLastAttacker_00617917`), and an
    /// idle one enters UnderAttack at once (`SetAction` 005efcf0, then the class's slot 29). Any
    /// other blow only hurts.
    pub(crate) fn attacked(&mut self, index: u32, attacker: u32) {
        let struck = self.units()[crate::map::index(index)];
        let complex = crate::units::is_complex(self.class_of(&struck), struck.class);
        if !complex || !self.blames(index, attacker) {
            return;
        }
        // Only a class whose script has the action (`GetActionEntry_00622017(0x7e2)`).
        let turns = self
            .table(&self.units()[crate::map::index(index)])
            .is_some_and(|table| table.action(action::UNDER_ATTACK).is_some());
        self.unit_mut(index).attacker = Some(attacker);
        if struck.action == action::IDLE && turns {
            self.enter(index, action::UNDER_ATTACK);
        }
        assert_eq!(self.units()[crate::map::index(index)].attacker, Some(attacker));
        assert!(
            !turns || self.units()[crate::map::index(index)].action != action::IDLE,
            "an idle unit turns"
        );
    }

    /// Whether unit `index` remembers `attacker` as who hit it (an id; 0 is the world's first
    /// unit's when there is one, else none) (`TakeDamage` 006172bc): its player is another's, toward whom the victim's player is at
    /// war (`owner+0x9e4`), and the attacker, a projectile's launcher (`+0x1e0`) when it has
    /// one, is of a targetable class (`IsTargetableClass_00631a09`). So a friend's splash, or an
    /// ally's, is never avenged. An attacker rebuilt since is the old body ([`World::body_named`]);
    /// one nobody knows is told by its id's player, and its class is taken as targetable
    /// **[port]**.
    fn blames(&self, index: u32, attacker: u32) -> bool {
        let victim = self.units()[crate::map::index(index)];
        let found = self.body_named(attacker);
        let owner = found.map_or(attacker >> 24, |a| u32::from(a.owner));
        let owner = u8::try_from(owner).expect("an id's top byte");
        if (attacker == 0 && found.is_none())
            || owner == victim.owner
            || usize::from(owner) >= rts_engine::PLAYER_COUNT_MAX
        {
            return false;
        }
        let targetable =
            found.is_none_or(|a| crate::struck::targetable(self.class_of(&a).unit_class, a.class));
        assert_ne!(attacker, victim.id, "nobody is its own enemy");
        targetable && self.at_war(victim.owner, owner)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// PrepareToMove's entry gives a goal up past its own attempt limit (goal slot 11, read
    /// from the vtables): 3 for the base goals, 6 for the loads, 9 for an unload, none for an
    /// attack on a unit; a gather goal four attempts in goes Idle, where one at three plans.
    #[test]
    fn prepare_to_move_gives_up_past_each_goals_limit() {
        let gather = Target::Gather { resource: None, storage: None, mode: Mode::Resource };
        assert_eq!(attempt_limit(gather), Some(3));
        assert_eq!(attempt_limit(Target::location(1, 1)), Some(3));
        assert_eq!(
            attempt_limit(Target::Unload {
                x: 1,
                y: 1,
                ends: crate::unload_approach::UnloadEnds::default()
            }),
            Some(9)
        );
        let board =
            Target::Board { container: 0, x: 1, y: 1, garrison: false, own: OwnSet::LISTED };
        assert_eq!(attempt_limit(board), Some(6));
        assert_eq!(attempt_limit(Target::Unit { id: 0, tile: (0, 0) }), None, "never reached");
        assert_eq!(attempt_limit(Target::None), None, "no goal");
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = Goal { target: Target::location(8, 6), player: true, attempts: 4 };
        (world.unit_mut(index).goal, world.unit_mut(index).action) =
            (goal, action::PREPARE_TO_MOVE);
        assert_eq!(world.prepare_to_move(index), Some(action::IDLE), "past three: Idle");
        world.unit_mut(index).goal = Goal { attempts: 3, ..goal };
        assert_eq!(world.prepare_to_move(index), None, "at three it plans");
        assert_eq!(world.units()[index as usize].goal.tried(), 4, "and counts the attempt");
    }

    /// PrepareToMove in the air (005fc48f, 005fad13) counts no attempt and asks no limit; an
    /// airplane records where it was with the yaw 0, a bird records nothing.
    #[test]
    fn a_flight_is_no_attempt() {
        for (unit_class, records) in
            [(crate::air_dispatch::AIRPLANE, true), (crate::physics::AIR_ANIMAL, false)]
        {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let goal = Goal { target: Target::location(8, 6), player: true, attempts: 4 };
            let unit = world.unit_mut(index);
            (unit.goal, unit.action, unit.yaw) = (goal, action::PREPARE_TO_MOVE, 1.0);
            assert!(world.flies(&world.units()[index as usize]), "in the air");
            assert_eq!(world.prepare_to_move(index), None, "past three it flies all the same");
            let unit = world.units()[index as usize];
            assert_eq!(unit.goal.tried(), 4, "none counted");
            let recorded = records.then_some((5.5, 6.5));
            assert_eq!((unit.contact, unit.contact_yaw), (recorded, 0.0), "{unit_class}");
        }
    }

    /// Each class's update releases a swing's shot in its own actions (slot 45 of the vtables):
    /// FaceLocation is the land classes', TrackEnemyUnit the buildings', WaitForReload every
    /// shooter's, and a transport or fishing boat never releases.
    #[test]
    fn each_class_releases_in_its_own_actions() {
        let ship = 4;
        for unit_class in [5, 23, 2, 25, ship, 7, 10, 13] {
            assert!(releases_shots(unit_class, action::WAIT_FOR_RELOAD), "{unit_class}");
            assert!(!releases_shots(unit_class, action::ADVANCE), "{unit_class}");
        }
        assert!(releases_shots(5, action::FACE_LOCATION) && !releases_shots(ship, 2027));
        assert!(releases_shots(2, action::TRACK_ENEMY_UNIT) && !releases_shots(5, 2011));
        for unit_class in [16, 18, 22, 28, 29] {
            assert!(!releases_shots(unit_class, action::ATTACK_ENEMY_UNIT), "{unit_class}");
        }
    }

    /// A soldier's script in the shape of the game's land script (attack, movement and the
    /// way back), written for these tests.
    const SCRIPT: &[u8] = b"
        Idle { CanISeeEnemy true(CheckRange) }
        CheckRange {
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap) true(ShouldIReturnToInitialContactLocation)
            UnitInWeaponRange true(FaceEnemyUnit)
            anyof(CanIMoveFreely,GoalIsPlayerInitiated) true(ShouldIFollowEnemyUnit) false(ShouldIReturnToInitialContactLocation)
        }
        ShouldIFollowEnemyUnit {
            anyof(CanIPursuePastInitialContactLOS,EnemyInsideInitialContactLOS,GoalIsPlayerInitiated) true(PrepareToMove) false(ShouldIReturnToInitialContactLocation)
        }
        InitialAttackState { GoalIsUnit true(FaceEnemyUnit) }
        FaceEnemyUnit {
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap) true(ShouldIReturnToInitialContactLocation)
            UnitInWeaponRange false(CheckRange)
            allof(Reloaded,EnemyUnitInsideFiringArch) true(AttackEnemyUnit)
            FacingEnemyUnit true(WaitForReload)
        }
        AttackEnemyUnit { AlwaysTrue true(WaitForReload) }
        FaceLocation {
            LocationInWeaponRange false(PrepareToMove)
            allof(Reloaded,LocationInsideFiringArch) true(AttackLocation)
            LocationInsideFiringArch true(WaitForReload)
        }
        AttackLocation { AlwaysTrue true(WaitForReload) }
        WaitForReload {
            allof(GoalIsAttackLocation,Reloaded) true(FaceLocation)
            Reloaded true(FaceEnemyUnit)
            anyof(EnemyUnitDestroyed,CeaseFire) true(ShouldIReturnToInitialContactLocation)
        }
        PrepareToMove { NoMoreWaypoints true(TurnToUnitFacing) MovePreparationComplete true(LookForEnemies) }
        LookForEnemies {
            allof(CanITargetEnemies,GoalIsNotPlayerInitiated,GoalIsNotAttack,EnemyUnitSpotted) true(CheckRange) false(Advance)
        }
        Advance {
            ArrivedAtMoveWaypoint true(GetNextMoveWaypoint)
            allof(OneWaypointRemaining,GoalIsUnit) true(ReacquireEnemyUnit)
        }
        GetNextMoveWaypoint {
            anyof(EnemyUnitDestroyed,CeaseFire) true(ShouldIReturnToInitialContactLocation)
            allof(GoalIsAttackLocation,LocationInWeaponRange) true(FaceLocation)
            EnemyUnitMoved true(CheckRange)
            NextWaypointRetrieved true(LookForEnemies) false(TurnToUnitFacing)
        }
        TurnToUnitFacing { UnitFacingNotRequired true(ReacquireGoal) }
        UnderAttack { CanITargetEnemies true(RetaliateAgainstAttacker) false(ReacquireGoal) }
        RetaliateAgainstAttacker { GoalIsUnit true(CheckRange) false(PrepareToMove) }
        FindUnexploredArea {
            SearchingForAreaToExplore true(FindUnexploredArea)
            NoUnexploredAreasLeft true(Idle) false(PrepareToMove)
        }
        GetNextPatrolPoint {
            NextPatrolPointRetrieved true(PrepareToMove) false(ShouldIReturnToInitialContactLocation)
        }
        ReacquireGoal {
            GoalIsAttackLocation true(FaceLocation)
            GoalIsPatrol true(GetNextPatrolPoint)
            GoalIsExplore true(FindUnexploredArea)
            GoalIsUnit true(ReacquireEnemyUnit)
            GoalIsLocation true(Idle)
            UnitHasGoal false(ShouldIReturnToInitialContactLocation)
        }
        ReacquireEnemyUnit { EnemyUnitReachable true(CheckRange) false(ShouldIReturnToInitialContactLocation) }
        ShouldIReturnToInitialContactLocation {
            allof(HasValidInitialContactLocation,ReturnsToInitialContactLocation,GoalIsNotPlayerInitiated) true(ReturnToInitialContactLocation) false(Idle)
        }
        ReturnToInitialContactLocation { AlwaysTrue true(PrepareToMove) }
    ";

    /// Stance 0 engages and moves freely (Aggressive); stance 1 engages but stands its ground.
    const STANCES: [Stance; 2] = [
        Stance {
            moves_freely: true,
            melee_moves_freely: false,
            ranged_moves_freely: false,
            pursues_past_contact: true,
            engages: true,
            returns_to_contact: false,
            flees: false,
        },
        Stance {
            moves_freely: false,
            melee_moves_freely: false,
            ranged_moves_freely: false,
            pursues_past_contact: false,
            engages: true,
            returns_to_contact: false,
            flees: false,
        },
    ];

    /// Runs `body` with a world whose every class follows the script, after setting the
    /// fighter's stance to `stance`.
    fn with_script(stance: i32, body: impl FnOnce(&mut World<'_>)) {
        with_script_and(stance, |_| {}, body);
    }

    /// As [`with_script`], after `tweak` changes the fixture.
    pub(crate) fn with_script_and(
        stance: i32,
        tweak: impl FnOnce(&mut Fixture),
        body: impl FnOnce(&mut World<'_>),
    ) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(scriptable(&table));
        let tables = [table];
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_behavior = stance;
        fixture.classes[1].scan_milliseconds = 500;
        tweak(&mut fixture);
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &STANCES });
        body(&mut world);
    }

    fn run(world: &mut World<'_>, ticks: u32) {
        for _ in 0..ticks {
            world.step();
        }
    }

    /// A unit whose script lacks the action it was put in asks nothing, not even Idle's
    /// transitions, until an order gives it another (`SetAction` 005efcf0 stores no action and
    /// `RunGoalAcquisition` returns at 005f0fcd): two soldiers in sight of an enemy, the one in
    /// Idle turns on it and the one in ReacquireLoadContainer, which this script lacks, stands,
    /// struck or not, and then takes an order to move.
    #[test]
    fn an_action_the_script_lacks_asks_nothing() {
        with_script(0, |world| {
            let idle = world.spawn(0, 1, 5.5, 5.5, None).unwrap();
            let stuck = world.spawn(0, 1, 5.5, 7.5, None).unwrap();
            let enemy = world.spawn(1, 1, 9.5, 6.5, None).unwrap();
            world.stats[1].line_of_sight = 6.0;
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            let at = world.index_of(stuck).unwrap();
            let lacking = loads::passenger::REACQUIRE_LOAD_CONTAINER;
            let own = *world.unit(stuck).unwrap();
            assert!(world.table(&own).is_some_and(|t| t.action(lacking).is_none()), "lacks it");
            world.enter(at, lacking);
            world.attacked(at, enemy);
            // Longer than the half second between two looks for an enemy.
            for _ in 0..15 {
                world.step();
                assert_eq!(world.unit(stuck).unwrap().action, lacking, "it stands as it was");
            }
            assert_ne!(world.unit(idle).unwrap().action, action::IDLE, "the other turns on it");
            let walk = Target::location(3, 3);
            world.give_order(at, Goal { target: walk, player: true, attempts: 0 }, false);
            world.enter(at, action::PREPARE_TO_MOVE);
            world.step();
            assert_ne!(world.unit(stuck).unwrap().action, lacking, "an order wakes it");
        });
    }

    /// A unit of the world's slot shooting one of player 1's two soldiers from 4 tiles: the
    /// victim turns on it, and its neighbour, too short-sighted to see the shooter itself, is
    /// called in against the same attacker, which a citizen farther off shows them.
    #[test]
    fn allies_join_a_retaliation() {
        with_script(0, |world| {
            let classes = world.rules.classes.len();
            world.stats[classes + 1].line_of_sight = 1.0;
            world.stats[classes + 2].line_of_sight = 8.0;
            world.spawn(1, 2, 8.5, 3.5, None).unwrap();
            world.stats[1].range = 4.0;
            world.stats[1].line_of_sight = 6.0;
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let ally = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            let action = crate::command::Action::Attack { unit: enemy, target: victim };
            world
                .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                .unwrap();
            run(world, 60);
            let target = |id| match world.unit(id).unwrap().goal.target {
                Target::Unit { id, .. } => Some(id),
                _ => None,
            };
            assert_eq!(target(victim), Some(enemy), "the victim turns on its attacker");
            assert_eq!(target(ally), Some(enemy), "and its neighbour is called in");
        });
    }

    /// An ally whose script lacks the goal's first action joins nothing (00623450's
    /// `GetActionEntry_00622017` of the goal's slot 12, CheckRange for an attack): an idle
    /// guard tower beside the victim stays Idle with no goal, where a soldier there joins.
    #[test]
    fn a_tower_is_not_called_in() {
        const TOWER: &[u8] = b"
            Idle { EnemyUnitSpotted true(TrackEnemyUnit) }
            TrackEnemyUnit { EnemyUnitDestroyed true(Idle) }
            UnderAttack { AlwaysTrue true(Idle) }
        ";
        for tower in [true, false] {
            let mut stores = [loads::tests::storage(64), loads::tests::storage(8)];
            let [soldiers, towers] = &mut stores;
            let tables =
                [loads::tests::table(SCRIPT, soldiers), loads::tests::table(TOWER, towers)];
            assert!(tables[1].action(action::CHECK_RANGE).is_none(), "towers track instead");
            let mut fixture = Fixture::new();
            let behavior_group = u16::from(tower);
            fixture.classes[2] = crate::classes::Class { behavior_group, ..fixture.classes[1] };
            let mut world = fixture.world(3);
            world.set_behaviors(Behaviors { tables: &tables, stances: &STANCES });
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let ally = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            let [index, beside] = [victim, ally].map(|id| world.index_of(id).unwrap());
            world.unit_mut(beside).action = action::IDLE;
            world.unit_mut(index).attacker = Some(enemy);
            world.retaliate(index);
            assert!(world.unit(victim).unwrap().goal.is_some(), "the victim answers");
            let ally = world.unit(ally).unwrap();
            assert_eq!(ally.goal.is_some(), !tower, "tower: {tower}");
            let action = if tower { action::IDLE } else { action::CHECK_RANGE };
            assert_eq!(ally.action, action, "tower: {tower}");
        }
    }

    /// A shooter the victim's owner does not see is gone to, not attacked (00623488 to
    /// 00623500): the victim and the ally called in both head for the point it shot from, free
    /// to fight on the way. A victim that cannot move takes the attack goal all the same.
    #[test]
    fn an_unseen_attacker_is_gone_to() {
        for moves in [true, false] {
            with_script(0, |world| {
                let classes = world.rules.classes.len();
                world.stats[classes + 1].line_of_sight = 1.0;
                let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let ally = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
                let enemy = world.spawn(0, 1, 9.25, 6.75, None).unwrap();
                world.set_war(0, 1, true);
                world.set_war(1, 0, true);
                world.step();
                if !moves {
                    world.stats[classes + 1].maximum_velocity = 0.0;
                }
                let index = world.index_of(victim).unwrap();
                world.unit_mut(index).attacker = Some(enemy);
                world.retaliate(index);
                let goal = world.unit(victim).unwrap().goal;
                assert!(!goal.player, "its own idea");
                match goal.target {
                    Target::Location { x, y, point, .. } => {
                        assert!(moves, "a fixed unit goes nowhere");
                        assert_eq!((x, y), (9, 6), "the shooter's tile");
                        assert_eq!(point.at((x, y)), (9.25, 6.75), "its exact point");
                        let called = world.unit(ally).unwrap();
                        assert_eq!(called.goal.target, goal.target, "the ally goes too");
                        assert_eq!(called.action, action::PREPARE_TO_MOVE, "on its way");
                    }
                    Target::Unit { id, .. } => assert!(!moves && id == enemy, "turned on it"),
                    other => panic!("an answer: {other:?}"),
                }
            });
        }
    }

    /// A launcher whose blast hurts its own side beside its target (a friendly splash factor, as
    /// the towers of the user's save that crashed have): the neighbour it hurts does not
    /// remember it (`TakeDamage` 006172bc asks for another player's unit at war with the
    /// victim's), so it neither turns on it nor, calling the allies near, sets it on itself. The
    /// enemy in the same blast remembers it, and one at peace with it does not.
    #[test]
    fn a_friends_splash_is_not_avenged() {
        for war in [true, false] {
            with_script(0, |world| {
                let own = world.rules.classes.len() + 1;
                world.stats[own].area_effect = 3.0;
                world.stats[own].friendly_splash = 0.5;
                let tower = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
                let friend = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
                let target = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
                let beside = world.spawn(0, 1, 5.5, 7.5, None).unwrap();
                world.set_war(1, 0, true);
                world.set_war(0, 1, war);
                for id in [friend, beside] {
                    let at = world.index_of(id).unwrap();
                    world.unit_mut(at).action = action::IDLE;
                }
                let full = world.unit(friend).unwrap().hit_points;
                world.strike(world.index_of(tower).unwrap(), world.index_of(target).unwrap());
                let unit = |id| *world.unit(id).unwrap();
                assert!(unit(friend).hit_points < full, "its own side is hurt");
                assert_eq!(unit(friend).attacker, None, "and lets it be");
                assert_eq!(unit(friend).action, action::IDLE, "still idle");
                assert!(unit(beside).hit_points < full, "the enemy's neighbour is hurt");
                let (blamed, turned) =
                    if war { (Some(tower), action::UNDER_ATTACK) } else { (None, action::IDLE) };
                assert_eq!(unit(beside).attacker, blamed, "war: {war}");
                assert_eq!(unit(beside).action, turned, "war: {war}");
            });
        }
    }

    /// The allies are asked from the last of the circle's units to its first (00623450 walks
    /// `FindUnitsInCircle_00635f39` from the back), and a citizen struck by nature calls none.
    #[test]
    fn allies_are_called_from_the_circle_s_last() {
        with_script(0, |world| {
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let [near, far] = [(3.5, 6.5), (7.5, 6.5)].map(|(x, y)| {
                let id = world.spawn(1, 1, x, y, None).unwrap();
                world.index_of(id).unwrap()
            });
            let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            let attacker = *world.unit(enemy).unwrap();
            let mut called = [0u32; crate::regions::FOUND_MAX];
            let index = world.index_of(victim).unwrap();
            let count = world.assistants(index, &attacker, &mut called);
            assert_eq!(&called[..count], &[far, index, near], "the far cell's first");
        });
        let worker = |fixture: &mut Fixture| fixture.classes[2].unit_class = 6;
        with_script_and(0, worker, |world| {
            let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
            let soldier = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let wolf = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            let attacker = *world.unit(wolf).unwrap();
            let target = Target::Unit { id: wolf, tile: (8, 6) };
            let goal = Goal { target, player: false, attempts: 0 };
            world.assist(world.index_of(citizen).unwrap(), &attacker, goal);
            assert_eq!(world.unit(soldier).unwrap().goal, Goal::default(), "nature's blow");
        });
    }

    /// The victim looks its own attacker up among those it asks (00623629 in 00623450, which
    /// leaves it in): a mark it holds of the attacker goes when it has left the tile it was
    /// made on, and stays when it has not. Either way it answers, once.
    #[test]
    fn a_victim_drops_its_own_stale_mark_of_the_attacker() {
        for moved in [true, false] {
            with_script(0, |world| {
                let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
                world.set_war(0, 1, true);
                world.set_war(1, 0, true);
                let [at, foe] = [victim, enemy].map(|id| world.index_of(id).unwrap());
                world.mark_unreachable(at, foe);
                if moved {
                    world.unit_mut(at).x = 6.5;
                }
                world.unit_mut(at).attacker = Some(enemy);
                world.retaliate(at);
                let unit = *world.unit(victim).unwrap();
                assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == enemy));
                assert_eq!(unit.chain.count, 0, "one attack, not two");
                assert_eq!(unit.unreachable.find(enemy).is_none(), moved, "moved: {moved}");
            });
        }
    }

    /// An attacker that fell before the answer is answered all the same (00623450 asks only
    /// whether the owner sees it): the victim and the neighbour it calls both take an attack on
    /// the body, as NeoEE's Clubman 04000012 did at tick 2387 of its lab game 929.
    #[test]
    fn a_dead_attacker_is_answered_and_the_allies_called() {
        with_script(0, |world| {
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let ally = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let enemy = world.spawn(0, 1, 7.5, 6.5, None).unwrap();
            let [at, fallen] = [victim, enemy].map(|id| world.index_of(id).unwrap());
            world.unit_mut(fallen).hit_points = 0;
            world.kill(fallen);
            assert!(!world.unit(enemy).unwrap().alive, "a body");
            world.unit_mut(at).attacker = Some(enemy);
            world.retaliate(at);
            for id in [victim, ally] {
                let goal = world.unit(id).unwrap().goal;
                assert!(matches!(goal.target, Target::Unit { id, .. } if id == enemy), "{goal:?}");
            }
            assert_eq!(world.unit(ally).unwrap().action, action::CHECK_RANGE, "called in");
        });
    }

    /// Two neighbours called in while rotting (6002), as a saved game can leave them: the one
    /// with hit points takes the goal but not the action, `SetAction` (005efcf0) refusing to
    /// take it out of the death family; the one with none (`+0x3c`) is not called at all.
    #[test]
    fn a_rotting_ally_is_not_brought_back() {
        with_script(0, |world| {
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let hurt = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let spent = world.spawn(1, 1, 5.5, 7.5, None).unwrap();
            let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            for (id, hit_points) in [(hurt, 1), (spent, 0)] {
                let at = world.index_of(id).unwrap();
                let unit = world.unit_mut(at);
                (unit.action, unit.hit_points) = (crate::death::UNIT_ROTTING, hit_points);
            }
            let goal = Goal {
                target: Target::Unit { id: enemy, tile: (8, 6) },
                player: false,
                attempts: 0,
            };
            let attacker = *world.unit(enemy).unwrap();
            world.assist(world.index_of(victim).unwrap(), &attacker, goal);
            let unit = |id| *world.unit(id).unwrap();
            assert_eq!(unit(hurt).goal, goal, "the goal is pushed");
            assert_eq!(unit(hurt).action, crate::death::UNIT_ROTTING, "the action refused");
            assert_eq!(unit(spent).goal, Goal::default(), "no hit points, not called");
        });
    }

    /// An attacker that is the victim's own player's, which the original never has (see
    /// `World::assist`), is not called in against itself.
    #[test]
    fn an_attacker_of_the_same_player_is_not_called_on_itself() {
        with_script(0, |world| {
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let turned = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let target = Target::Unit { id: turned, tile: (4, 6) };
            let goal = Goal { target, player: false, attempts: 0 };
            let attacker = *world.unit(turned).unwrap();
            world.assist(world.index_of(victim).unwrap(), &attacker, goal);
            assert_eq!(world.unit(turned).unwrap().goal, Goal::default(), "no goal on itself");
            assert_eq!(world.unit(turned).unwrap().crowding, 0, "and no attack counted");
        });
    }

    /// The same retaliation with the neighbour penned in by tiles it may not enter: its path
    /// test to the attacker (`CanPathToUnit_0062d696` from `RetaliateAgainstAttacker` 00623450)
    /// fails, so it marks the attacker unreachable and stays out.
    #[test]
    fn a_penned_ally_marks_the_attacker_unreachable() {
        with_script(0, |world| {
            let classes = world.rules.classes.len();
            world.stats[classes + 1].line_of_sight = 1.0;
            world.stats[classes + 1].passes[1] = false;
            world.stats[1].range = 4.0;
            world.stats[1].line_of_sight = 6.0;
            for x in 2..=4u32 {
                for y in 5..=7u32 {
                    if (x, y) != (3, 6) {
                        assert!(world.map.set_class(x, y, 1), "a tile on the map");
                    }
                }
            }
            let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let ally = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            world.set_war(1, 0, true);
            let action = crate::command::Action::Attack { unit: enemy, target: victim };
            world
                .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                .unwrap();
            run(world, 60);
            let (at, foe) = (world.index_of(ally).unwrap(), world.index_of(enemy).unwrap());
            assert_eq!(world.unit(ally).unwrap().goal, Goal::default(), "it stays out");
            assert!(world.marked_unreachable(at, foe, false), "the attacker marked");
        });
    }

    /// The Explore command sends a scripted unit off from its tile toward unexplored ground: it
    /// keeps an explore goal and walks away from where it stood.
    #[test]
    fn explorers_walk_into_the_unknown() {
        with_script(0, |world| {
            let scout = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let start = world.unit(scout).unwrap().tile();
            let action = crate::command::Action::Explore { unit: scout };
            world
                .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                .unwrap();
            run(world, 200);
            let unit = *world.unit(scout).unwrap();
            assert!(matches!(unit.goal.target, Target::Explore { .. }), "still exploring");
            assert_ne!(unit.tile(), start, "it walked off");
        });
    }

    /// The reload counts down after the unit's actions and physics, before its animation
    /// (`EEUCLand::UpdateUnit` 00605347). A scripted soldier with a two-tick reload and its release
    /// on frame 1 (100 ms into the swing) swings every five ticks: the reload its AttackEnemyUnit
    /// entry starts loses a tick in that same update, runs out before the release, and the
    /// release restarts it after that tick's countdown, so Reloaded, tested in the actions,
    /// waits two more ticks. Counting down before the actions gave a swing every three.
    #[test]
    fn the_reload_counts_down_after_the_actions() {
        let swing = |fixture: &mut Fixture| {
            let attack = crate::animation::Animation {
                start: 0,
                end: 5,
                frame_milliseconds: 100,
                release_frame: 1,
                ..crate::animation::Animation::default()
            };
            fixture.classes[1].animations[usize::from(crate::animation::ATTACK)] = attack;
            fixture.classes[1].reload_milliseconds = 100;
        };
        with_script_and(0, swing, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let action = crate::command::Action::Attack { unit: soldier, target };
            world
                .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                .unwrap();
            let mut hits = Vec::new();
            let mut last = world.unit(target).unwrap().hit_points;
            for tick in 0..80 {
                world.step();
                let now = world.unit(target).map_or(0, |t| t.hit_points);
                if now < last {
                    hits.push(tick);
                }
                last = now;
            }
            assert!(hits.len() >= 3, "three swings: {hits:?}");
            assert_eq!(hits[1] - hits[0], 5, "swing to swing");
            assert_eq!(hits[2] - hits[1], 5, "and again");
        });
    }

    /// A target killed by another just after a swing at it starts is still shot at. The tick
    /// after AttackEnemyUnit asks only whether the target is inside the arc, which a body may be
    /// (`IsUnitFacingTarget_0061fc51`), and goes to WaitForReload; there the release frame,
    /// 100 ms in, fires (`UnitFireWeaponOnce_0061e11c` tests no hit points): an archer's
    /// projectile is made, and a swordsman's kill counter counts one though the body loses
    /// nothing. The tick after, EnemyUnitDestroyed ends the attack. The port turned to face the
    /// dead target instead and fired nothing.
    #[test]
    fn a_swing_goes_through_at_a_target_just_killed() {
        for projectile in [3, 0] {
            let swing = |fixture: &mut Fixture| {
                let attack = crate::animation::Animation {
                    start: 0,
                    end: 5,
                    frame_milliseconds: 100,
                    release_frame: 1,
                    ..crate::animation::Animation::default()
                };
                fixture.classes[1].animations[usize::from(crate::animation::ATTACK)] = attack;
                fixture.classes[1].reload_milliseconds = 5000;
                fixture.classes[1].projectile = projectile;
                fixture.classes[1].range = 4.0;
                fixture.classes[3].acceleration = 2.0;
            };
            with_script_and(0, swing, |world| {
                let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
                let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
                world.set_war(0, 1, true);
                let action = crate::command::Action::Attack { unit: soldier, target };
                world
                    .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                    .unwrap();
                for _ in 0..200 {
                    if world.unit(soldier).unwrap().action == action::ATTACK_ENEMY_UNIT {
                        break;
                    }
                    world.step();
                }
                let started = world.unit(soldier).unwrap();
                assert_eq!(started.action, action::ATTACK_ENEMY_UNIT, "the swing starts");
                assert_eq!((world.shots().len(), started.kills), (0, 0), "nothing released yet");
                let victim = world.index_of(target).unwrap();
                world.unit_mut(victim).hit_points = 0;
                world.kill(victim);
                world.step();
                let after = *world.unit(soldier).unwrap();
                assert_eq!(after.action, action::WAIT_FOR_RELOAD, "inside the arc, as a body");
                let expected = if projectile > 0 { (1, 0) } else { (0, 1) };
                assert_eq!((world.shots().len(), after.kills), expected, "fired all the same");
                world.step();
                let done = world.unit(soldier).unwrap();
                assert_ne!(done.action, action::WAIT_FOR_RELOAD, "then the target is destroyed");
            });
        }
    }

    /// A soldier ordered to attack itself, walking or standing, takes the goal and starts the
    /// attack, which drops its walk, and gives it up at its next looks, unhurt: a goal on one's
    /// own is never valid (0060b96b). NeoEE does the same (`notes/actions.md` 5.1).
    #[test]
    fn a_unit_ordered_to_attack_itself_stops() {
        for walking in [false, true] {
            with_script(0, |world| {
                let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
                let mut sequence = 0;
                let mut order = |world: &mut World<'_>, action| {
                    let tick = world.tick();
                    sequence += 1;
                    let command = crate::command::Command { tick, player: 0, sequence, action };
                    world.submit(command).unwrap();
                };
                if walking {
                    order(world, crate::command::Action::Move { unit: soldier, goal: (8, 6) });
                    run(world, 5);
                }
                let before = *world.unit(soldier).unwrap();
                assert_eq!(before.goal.is_some(), walking, "on its way, or idle");
                order(world, crate::command::Action::Attack { unit: soldier, target: soldier });
                run(world, 40);
                let after = *world.unit(soldier).unwrap();
                assert!(!after.goal.is_some(), "given up: {:?}", after.goal);
                assert_eq!((after.hit_points, after.alive), (before.hit_points, true), "unhurt");
                assert!(after.x < 7.5, "it never reached its walk's end: {}", after.x);
            });
        }
    }

    /// Sends player 0's patrol points for `unit`, one command each, in order, at tick 0.
    fn patrol(world: &mut World<'_>, unit: u32, points: &[(u16, u16)]) {
        for (sequence, (x, y)) in (0u32..).zip(points) {
            let action = crate::command::Action::Patrol { unit, x: *x, y: *y };
            world.submit(crate::command::Command { tick: 0, player: 0, sequence, action }).unwrap();
        }
    }

    /// The patrol points `unit` stands on over `ticks` ticks, each once per visit.
    fn visits(world: &mut World<'_>, unit: u32, points: &[(u16, u16)], ticks: u32) -> Vec<usize> {
        let mut seen = vec![];
        for _ in 0..ticks {
            world.step();
            let (x, y) = world.unit(unit).unwrap().tile();
            let on = points.iter().position(|p| (u32::from(p.0), u32::from(p.1)) == (x, y));
            if on.is_some() && seen.last().copied() != on {
                seen.extend(on);
            }
        }
        seen
    }

    /// A unit given two patrol points walks to the nearer, then back and forth between them,
    /// still patrolling at the end.
    #[test]
    fn two_points_ping_pong() {
        with_script(0, |world| {
            let guard = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let points = [(3, 6), (9, 6)];
            patrol(world, guard, &points);
            let seen = visits(world, guard, &points, 1500);
            assert!(seen.len() >= 5, "several legs: {seen:?}");
            assert_eq!(seen[..5], [0, 1, 0, 1, 0], "back and forth");
            assert!(matches!(world.unit(guard).unwrap().goal.target, Target::Patrol { .. }));
        });
    }

    /// A patrol goal waiting behind auto waypoints lives in the unit's chain (`routes::Chain`),
    /// not its goal queue; it still refers to its group, so another unit's new group does not
    /// take the slot (the campaign Supply and Demand later asked a released group for a point).
    #[test]
    fn a_patrol_goal_in_a_chain_keeps_its_group() {
        with_script(0, |world| {
            let guard = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            world.order_patrol(0, guard, (3, 6));
            world.order_patrol(0, guard, (9, 6));
            let index = world.index_of(guard).unwrap();
            let unit = world.units()[crate::map::index(index)];
            let Target::Patrol { group, .. } = unit.goal.target else { panic!("a patrol goal") };
            let walker = world.unit_mut(index);
            walker.chain.order = walker.goal;
            walker.goal = Goal { target: Target::location(4, 6), ..walker.goal };
            let other = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
            world.order_patrol(0, other, (7, 7));
            let Target::Patrol { group: new, .. } = world.unit(other).unwrap().goal.target else {
                panic!("the other patrols")
            };
            assert_ne!(new, group, "a slot of its own");
            assert!(world.patrols[usize::from(group)].live, "the chain's group kept");
        });
    }

    /// Clicking the first point again closes three points into a loop, which the unit walks
    /// round in one direction.
    #[test]
    fn a_closed_loop_of_three_cycles() {
        with_script(0, |world| {
            let guard = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
            // Inside the fixture's diamond-shaped map.
            let points = [(3, 5), (8, 5), (6, 8)];
            patrol(world, guard, &[points[0], points[1], points[2], points[0]]);
            run(world, 1);
            let Target::Patrol { group, .. } = world.unit(guard).unwrap().goal.target else {
                panic!("a patrol goal");
            };
            assert!(world.patrols[usize::from(group)].closed, "the loop closed");
            let tiles = world.patrols.points(group).iter().map(|p| p.tile);
            assert!(tiles.eq(points), "no fourth point");
            let seen = visits(world, guard, &points, 2500);
            assert!(seen.len() >= 7, "several rounds: {seen:?}");
            assert_eq!(seen[..7], [0, 1, 2, 0, 1, 2, 0], "round one way");
        });
    }

    /// A single patrol point is walked to once; there the unit idles with no goal left.
    #[test]
    fn a_single_point_is_reached_once() {
        with_script(0, |world| {
            let guard = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            patrol(world, guard, &[(8, 3)]);
            run(world, 600);
            let guard = *world.unit(guard).unwrap();
            assert_eq!(guard.tile(), (8, 3), "it got there");
            assert_eq!((guard.action, guard.goal), (action::IDLE, Goal::default()));
        });
    }

    /// Patrol orders off the map or for another player's unit are ignored: no goal and no
    /// group comes of them.
    #[test]
    fn bad_patrol_orders_are_ignored() {
        with_script(0, |world| {
            let guard = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let other = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
            let before = world.checksum();
            let orders =
                [(0, guard, 200, 3), (0, guard, 3, 12), (0, other, 3, 3), (1, guard, 3, 3)];
            for (sequence, (player, unit, x, y)) in (0u32..).zip(orders) {
                let action = crate::command::Action::Patrol { unit, x, y };
                let command = crate::command::Command { tick: 0, player, sequence, action };
                world.submit(command).unwrap();
            }
            crate::world::tests::form_keeping_stances(world);
            run(world, 1);
            assert_eq!(world.unit(guard).unwrap().goal, Goal::default(), "no goal taken");
            assert_eq!(world.unit(other).unwrap().goal, Goal::default(), "no goal taken");
            assert!(world.patrols.iter().all(|g| !g.live), "no group made");
            assert_ne!(world.checksum(), before, "only the tick moved");
        });
    }

    /// A patrol saved mid-walk and loaded into a fresh world runs on with equal checksums.
    #[test]
    fn a_patrol_survives_a_save() {
        with_script(0, |played| {
            let guard = played.spawn(0, 1, 5.5, 6.5, None).unwrap();
            patrol(played, guard, &[(3, 6), (9, 6), (9, 9)]);
            run(played, 150);
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            with_script(0, |loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(loaded.patrols, played.patrols, "the groups as saved");
                crate::digest::assert_alike(loaded, played);
                for _ in 0..400 {
                    played.step();
                    loaded.step();
                    crate::digest::assert_alike(loaded, played);
                }
                let goal = loaded.unit(guard).unwrap().goal.target;
                assert!(matches!(goal, Target::Patrol { .. }), "still patrolling");
            });
        });
    }

    /// Set Unit Behavior gives a unit its own stance, which the behavior code then uses; a
    /// stance the rules do not have, and another player's command, are ignored.
    #[test]
    fn units_take_the_stance_they_are_given() {
        with_script(0, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            assert_eq!(world.stance(world.unit(soldier).unwrap()), STANCES[0], "the class's own");
            let order = |tick, player, stance| crate::command::Command {
                tick,
                player,
                sequence: tick,
                action: crate::command::Action::SetBehavior { unit: soldier, stance },
            };
            world.submit(order(0, 1, 1)).unwrap();
            world.submit(order(0, 0, 200)).unwrap();
            run(world, 1);
            assert_eq!(world.unit(soldier).unwrap().stance, None, "neither applies");
            world.submit(order(1, 0, 1)).unwrap();
            run(world, 1);
            assert_eq!(world.unit(soldier).unwrap().stance, Some(1));
            assert_eq!(world.stance(world.unit(soldier).unwrap()), STANCES[1], "its own now");
            // A class without the Set Unit Behavior button (`class+0x621`) takes none
            // (`EEMSetUnitBehavior::Execute` 004bff1a): the tree, class 3.
            let tree = world.spawn(0, 3, 8.5, 8.5, None).unwrap();
            let sent = crate::command::Command {
                tick: 2,
                player: 0,
                sequence: 2,
                action: crate::command::Action::SetBehavior { unit: tree, stance: 1 },
            };
            world.submit(sent).unwrap();
            run(world, 1);
            assert_eq!(world.unit(tree).unwrap().stance, None, "no button, no stance");
        });
    }

    /// `EEUGAttackUnit`'s slot 28 (0060b96b): a target dead, deleted or off the map keeps the
    /// goal valid; one of the attacker's own player, or of a player it is not at war with, does
    /// not; with ammunition, a target whose class has no combat type (slot 26) or whose family
    /// the table gives 0 does not, and with none (`class+0x4c8` below 0) it does.
    #[test]
    fn an_attack_goal_holds_by_owner_war_and_the_family_table() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        // Family -1 is outside the table, which reads 0 there; the fixture's table is 1.
        fixture.classes[1].family = -1;
        let mut world = fixture.world(3);
        let attacker = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let soldier = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
        let citizen = world.spawn(2, 2, 7.5, 6.5, None).unwrap();
        let own = world.spawn(1, 2, 5.5, 7.5, None).unwrap();
        let unit = *world.unit(attacker).unwrap();
        world.set_war(1, 2, false);
        assert!(!world.attack_valid(&unit, soldier), "not at war");
        world.set_war(1, 2, true);
        assert!(!world.attack_valid(&unit, own), "its own player's");
        assert!(!world.attack_valid(&unit, soldier), "family -1: the table's 0");
        assert!(world.attack_valid(&unit, citizen), "family 0: the table's 1");
        let index = world.index_of(citizen).unwrap();
        (world.unit_mut(index).alive, world.unit_mut(index).held) = (false, true);
        assert!(world.attack_valid(&unit, citizen), "dead and off the map, still valid");
        world.unit_mut(index).deleted = true;
        assert!(world.attack_valid(&unit, citizen), "deleted too: the goal holds it");
        assert!(!world.attack_valid(&unit, 0x0300_0000), "no such unit");
        let mut none = fixture_without_ammunition();
        none.players = 3;
        let mut world = none.world(3);
        let attacker = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let soldier = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
        world.set_war(1, 2, true);
        let unit = *world.unit(attacker).unwrap();
        assert!(world.attack_valid(&unit, soldier), "no ammunition: the table is not read");
    }

    /// A unit made anew or given away this tick is dead to the goals naming it until the
    /// tick's end, and a dead target keeps an attack goal valid (0060b96b): an order queued on
    /// it is not dropped when its turn comes. An attack on such a building is still one on a
    /// defenceless building (case 0x809).
    #[test]
    fn an_attack_goal_holds_on_a_unit_replaced_in_the_tick() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        for class in [3, 4] {
            (fixture.classes[class].unit_class, fixture.classes[class].attack) = (2, 0.0);
            fixture.classes[class].combat_type = Some(0);
        }
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let attacker = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let citizen = world.spawn(2, 2, 7.5, 6.5, None).unwrap();
        let hall = world.spawn(2, 4, 8.5, 9.5, None).unwrap();
        let [given, upgraded] = [citizen, hall].map(|id| world.index_of(id).unwrap());
        world.added.ticking = true;
        world.set_owner(given, 1);
        world.upgrade_garrison(upgraded, 3);
        assert!(world.index_of(citizen).is_none() && world.index_of(hall).is_none(), "new ids");
        let mut unit = *world.unit(attacker).unwrap();
        assert!(world.attack_valid(&unit, citizen), "its old owner's, at war");
        assert!(world.attack_valid(&unit, hall), "upgraded");
        unit.goal.target = Target::Unit { id: hall, tile: (8, 9) };
        assert!(world.attacks_defenceless_building(&unit), "a building with no attack");
        assert_eq!(world.named_slot(hall), Some(upgraded), "where it stands");
        let given_now = world.units()[given as usize].id;
        assert!(!world.attack_valid(&unit, given_now), "the attacker's own now");
        // Waiting behind another, it comes up with the point it stored (0060af05).
        let at = world.index_of(attacker).unwrap();
        let goal =
            |id| Goal { target: Target::Unit { id, tile: (8, 9) }, player: false, attempts: 0 };
        world.give_order(at, goal(hall), false);
        let waits = world.unit_mut(at);
        (waits.approach, waits.lead_height) = (Some((7.25, 9.5)), Some(0.25));
        world.push_goal(at, goal(citizen), true);
        assert_eq!(world.goal_come_up(at).target, goal(hall).target, "not dropped");
        let unit = world.units()[at as usize];
        assert_eq!((unit.approach, unit.lead_height), (Some((7.25, 9.5)), Some(0.25)));
    }

    fn fixture_without_ammunition() -> Fixture {
        let mut fixture = Fixture::new();
        fixture.classes[1].family = -1;
        fixture.classes[1].ammo_type = -1;
        fixture
    }

    /// An idle aggressive soldier spots an enemy two tiles away, walks up, kills it, and
    /// goes idle with no goal left; the enemy, standing its ground with no attack, never moves.
    #[test]
    fn an_idle_soldier_spots_chases_and_kills() {
        with_script(0, |world| {
            let hunter = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let prey = world.spawn(1, 1, 7.5, 6.5, Some(30)).unwrap();
            world.set_war(0, 1, true);
            assert_eq!(world.unit(hunter).unwrap().action, action::IDLE);
            for t in 0..400 {
                world.step();
                let h = *world.unit(hunter).unwrap();
                let p = *world.unit(prey).unwrap();
                std::println!(
                    "T{t} a{} {:?} ({:.4},{:.4}) v{:.4} yaw{:.4} r{:.3} goal{:?} prey hp{} alive{} ({:.3},{:.3})",
                    h.action,
                    h.physics,
                    h.x,
                    h.y,
                    h.speed,
                    h.yaw,
                    h.yaw_rate,
                    h.goal.target,
                    p.hit_points,
                    p.alive,
                    p.x,
                    p.y
                );
            }
            assert!(!world.unit(prey).unwrap().alive, "the prey died");
            let hunter = *world.unit(hunter).unwrap();
            assert_eq!((hunter.action, hunter.goal), (action::IDLE, Goal::default()));
        });
    }

    /// A scripted catapult ordered to attack the ground walks into range (GetNextMoveWaypoint
    /// stops at LocationInWeaponRange), faces the place and bombards it, AttackLocation and
    /// WaitForReload in turn, until the enemy standing there falls; the goal stays.
    #[test]
    fn a_scripted_catapult_bombards_the_ground() {
        // It throws a shell (class 3, with a fall), as a direct weapon's blast at the ground
        // centres on itself (`ApplySplashDamage_0061dae6`).
        let tweak = |fixture: &mut Fixture| {
            fixture.classes[1].range = 2.0;
            fixture.classes[1].area_effect = 1.0;
            fixture.classes[1].can_attack_ground = true;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].acceleration = 2.0;
        };
        with_script_and(1, tweak, |world| {
            let catapult = world.spawn(0, 1, 1.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 8.5, 6.5, Some(30)).unwrap();
            let action = crate::command::Action::AttackGround { unit: catapult, tile: (8, 6) };
            let command = crate::command::Command { tick: 0, player: 0, sequence: 0, action };
            world.submit(command).unwrap();
            let mut attacked = false;
            for _ in 0..700 {
                world.step();
                attacked |= world.unit(catapult).unwrap().action == action::ATTACK_LOCATION;
            }
            assert!(attacked, "it reached AttackLocation");
            let catapult = *world.unit(catapult).unwrap();
            assert!(8 - catapult.tile().0 <= 2, "it closed to its range");
            assert_eq!(
                catapult.goal.target,
                Target::Ground { x: 8, y: 6, point: Point::Centre },
                "the goal stays"
            );
            assert!(!world.unit(target).unwrap().alive, "the blasts brought it down");
        });
    }

    /// A soldier that stands its ground does not walk to an enemy it sees out of reach, and
    /// a player's move order still takes it where it is sent, ending idle.
    #[test]
    fn stand_ground_holds_until_ordered() {
        with_script(1, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let enemy = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            run(world, 100);
            assert_eq!(world.unit(soldier).unwrap().tile(), (5, 6), "it held its ground");
            assert!(world.unit(enemy).unwrap().alive);
            world.order_move(0, soldier, (4, 4));
            run(world, 200);
            let soldier = *world.unit(soldier).unwrap();
            assert_eq!(soldier.tile(), (4, 4), "the order took it there");
            assert_eq!(soldier.action, action::IDLE);
        });
    }

    /// A unit frozen on the move by its flag alone, as a calamity freezes its caster
    /// (`FUN_005f01cf(1)` from 004ac171 and 004ac57d, no action set), walks on as before
    /// (`TickUnit_00547e0e` skips only the transitions; `EEUCLand::UpdateUnit` 00605347, its
    /// physics step and its collisions read no `+0x33b`): two soldiers sent the same way, one
    /// of them frozen mid-walk, keep the same place and speed tick for tick while the other is
    /// still walking, and the frozen one does move.
    #[test]
    fn a_unit_frozen_on_the_move_walks_on() {
        let trace = |freeze: bool| {
            let mut trace = Vec::new();
            with_script(0, |world| {
                let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
                world.order_move(0, soldier, (1, 6));
                let index = world.index_of(soldier).unwrap();
                for _ in 0..200 {
                    if world.units()[crate::map::index(index)].x != 5.5 {
                        break;
                    }
                    world.step();
                }
                assert!(world.units()[crate::map::index(index)].x < 5.5, "under way");
                let walking = world.units()[crate::map::index(index)].action;
                world.unit_mut(index).frozen = freeze;
                for _ in 0..10 {
                    world.step();
                    let unit = *world.unit(soldier).unwrap();
                    trace.push((unit.x.to_bits(), unit.y.to_bits(), unit.speed.to_bits()));
                    assert_eq!(unit.action, walking, "still in the action it walked in");
                }
            });
            trace
        };
        let (frozen, free) = (trace(true), trace(false));
        assert_eq!(frozen, free, "frozen or not, the same steps");
        assert_ne!(frozen.first().map(|t| t.0), frozen.last().map(|t| t.0), "it walked on");
    }

    /// The target scan's countdown (`EEComplexUnit::CountDownTargetScan` 005fe985) runs in the
    /// class's update, after the transitions: in a new soldier's first turn its Idle looks for
    /// enemies at once (the countdown starts at 0) and restarts the countdown at the class's
    /// 500 ms, which that same update then counts a tick down.
    #[test]
    fn a_new_units_first_scan_restarts_its_countdown_before_the_tick_counts() {
        with_script(0, |world| {
            let soldier = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            assert_eq!(world.unit(soldier).unwrap().scan_milliseconds, 0, "ready to look");
            world.step();
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(unit.action, action::IDLE, "nothing found");
            let step = world.step_milliseconds_signed();
            assert_eq!(unit.scan_milliseconds, 500 - step, "restarted, then counted");
        });
    }

    /// A blow a unit lives through clears its target-scan countdown, whoever struck it
    /// (`TakeDamage` 006172bc, 006176c6): a friend's does too, though nobody is blamed for it. A
    /// frozen unit, which the blow does not hurt, keeps its countdown.
    #[test]
    fn a_blow_makes_a_unit_look_at_once() {
        with_script_and(
            0,
            |_| (),
            |world| {
                let struck = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
                let friend = world.spawn(1, 1, 8.5, 5.5, None).unwrap();
                let enemy = world.spawn(0, 1, 5.5, 9.5, None).unwrap();
                world.set_war(1, 0, true);
                let index = world.index_of(struck).unwrap();
                for (attacker, blamed) in [(friend, false), (enemy, true)] {
                    let unit = world.unit_mut(index);
                    (unit.scan_milliseconds, unit.attacker, unit.action) =
                        (2000, None, action::IDLE);
                    world.wound(index, 1, attacker);
                    let unit = world.units()[crate::map::index(index)];
                    assert_eq!(unit.scan_milliseconds, 0, "it looks at once");
                    assert_eq!(unit.attacker, blamed.then_some(attacker));
                    assert_eq!(
                        unit.action == action::UNDER_ATTACK,
                        blamed,
                        "and turns on an enemy"
                    );
                }
                let unit = world.unit_mut(index);
                (unit.scan_milliseconds, unit.frozen) = (2000, true);
                world.wound(index, 1, enemy);
                assert_eq!(world.units()[crate::map::index(index)].scan_milliseconds, 2000);
            },
        );
    }

    /// The attacker is remembered before the blow takes a hit point (`TakeDamage` 006172bc,
    /// 006173ef against 006176b8 and the kill at 0061778d), so a unit struck dead remembers it
    /// too; a tree, a simple object, remembers nobody.
    #[test]
    fn a_unit_struck_dead_remembers_who_did_it() {
        with_script(0, |world| {
            let victim = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let tree = world.spawn(1, 3, 8.5, 5.5, None).unwrap();
            let enemy = world.spawn(0, 1, 5.5, 9.5, None).unwrap();
            world.set_war(1, 0, true);
            let (victim, tree) = (world.index_of(victim).unwrap(), world.index_of(tree).unwrap());
            world.unit_mut(victim).action = action::IDLE;
            world.wound(tree, 1, enemy);
            world.wound(victim, 10_000, enemy);
            let unit = world.units()[crate::map::index(victim)];
            assert!(!unit.alive, "struck dead");
            assert_eq!(unit.attacker, Some(enemy), "and knows by whom");
            assert_eq!(world.units()[crate::map::index(tree)].attacker, None, "a tree");
        });
    }

    /// An unarmed building's update (`EEUCBuilding::UpdateUnit` 00601c1f) and a fishing boat's
    /// (00606ff3) count neither the target scan nor the reload down; a soldier's (00605347) and an
    /// armed building's (00601c74) count both, a tick each.
    #[test]
    fn unarmed_buildings_and_fishing_boats_count_no_scan_or_reload() {
        let tweak = |fixture: &mut Fixture| {
            fixture.classes[4].unit_class = 2;
            fixture.classes[4].attack = 0.0;
            let mut armed = fixture.classes[4];
            armed.attack = 5.0;
            let mut boat = fixture.classes[1];
            (boat.unit_class, boat.attack) = (crate::units::FISHING_BOAT_CLASS, 0.0);
            fixture.classes.extend([armed, boat]);
        };
        with_script_and(0, tweak, |world| {
            let step = world.step_milliseconds_signed();
            let units = [
                (1u16, (2.5f32, 8.5f32), true),
                (6, (8.5, 2.5), false),
                (4, (4.5, 4.5), false),
                (5, (7.5, 7.5), true),
            ];
            let mut ids = [0u32; 4];
            for (at, (class, (x, y), _)) in units.iter().enumerate() {
                ids[at] = world.spawn(1, *class, *x, *y, None).unwrap();
                let index = world.index_of(ids[at]).unwrap();
                world.unit_mut(index).scan_milliseconds = 300;
                world.unit_mut(index).reload_milliseconds = 300;
            }
            world.step();
            for (at, (class, _, counts)) in units.iter().enumerate() {
                let unit = *world.unit(ids[at]).unwrap();
                let left = if *counts { 300 - step } else { 300 };
                assert_eq!(unit.reload_milliseconds, left, "class {class}'s reload");
                assert_eq!(unit.scan_milliseconds, left, "class {class}'s scan");
            }
        });
    }

    /// A class with no top speed asks for no path at all (`EEUnitClass::PrepareToMove`
    /// 006222a8 tests the stats' `+0xac` first): sent to (4, 4), the soldier stays on its
    /// tile with no waypoint, and its goal counts no attempt.
    #[test]
    fn a_unit_with_no_speed_asks_for_no_path() {
        with_script_and(
            1,
            |fixture| fixture.classes[1].maximum_velocity = 0.0,
            |world| {
                let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
                world.order_move(0, soldier, (4, 4));
                world.step();
                let unit = *world.unit(soldier).unwrap();
                assert_eq!(unit.goal.target, Target::location(4, 4), "the goal is taken");
                assert_eq!(unit.goal.attempts, 0, "no attempt counted");
                assert_eq!(unit.waypoints_left(), 0, "no path asked for");
                run(world, 50);
                assert_eq!(world.unit(soldier).unwrap().tile(), (5, 6), "it stays");
            },
        );
    }

    /// A goal's routed byte is its own (`+0x1d`): counting attempts, starting them over and a
    /// change of its target in place leave it, and a goal made anew has none.
    #[test]
    fn a_goal_is_routed_once() {
        let gather = |mode| Target::Gather { resource: Some(3), storage: Some(4), mode };
        let mut goal = Goal { target: gather(Mode::Resource), player: true, attempts: 0 };
        assert!(!goal.routed() && goal.tried() == 0, "fresh");
        goal.try_again(1);
        goal.mark_routed();
        assert_eq!((goal.tried(), goal.routed()), (1, true));
        goal.target = gather(Mode::Storage);
        goal.start_over();
        assert_eq!((goal.tried(), goal.routed()), (0, true), "its trip back asks for none");
        goal.try_again(8);
        goal.try_again(255);
        assert_eq!((goal.tried(), goal.routed()), (63, true), "six bits");
        assert!(!Goal { attempts: 0, ..goal }.routed(), "made anew");
    }

    /// A hand-to-hand attacker that can stand nowhere beside its target, a building on an
    /// island, and finds no other: PrepareToMove (006222a8) goes on with its zeroed point, so
    /// the unit counts an attempt, marks the target and walks off toward tile (0, 0).
    #[test]
    fn an_attacker_with_no_room_walks_toward_the_corner() {
        with_script_and(
            1,
            |fixture| fixture.classes[1].melee = true,
            |world| {
                for (x, y) in (5..=11).flat_map(|x| (3..=9).map(move |y| (x, y))) {
                    if world.map().tile(x, y).is_some() {
                        world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                    }
                }
                let soldier = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
                let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
                world.set_war(0, 1, true);
                let index = world.index_of(soldier).unwrap();
                let target = Target::Unit { id: hall, tile: (8, 6) };
                world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
                world.enter(index, action::PREPARE_TO_MOVE);
                let unit = *world.unit(soldier).unwrap();
                // The goal records the tile the hall keeps, its low corner (0060b9d8).
                let kept = Target::Unit { id: hall, tile: (7, 5) };
                assert_eq!(unit.goal.target, kept, "no other target");
                assert_eq!(unit.unreachable.count, 1, "the hall is given up");
                assert_eq!(unit.goal.tried(), 1, "a path asked for");
                assert_eq!(unit.approach, Some((0.0, 0.0)), "to the buffer's point");
                assert!(unit.waypoints_left() > 0, "and it has one");
                let end = unit.waypoints[usize::from(unit.waypoint_count) - 1];
                assert!(end.0 + end.1 < 3 + 6, "toward the corner: {end:?}");
            },
        );
    }

    /// Shift-queued orders (`Action::Queue`): a soldier sent to (4, 4) takes two moves appended
    /// behind it and walks them in turn, ending on the last with nothing left waiting; it passes
    /// over the middle one on the way. A plain order then clears the queue. A save taken while
    /// two goals wait holds them: loaded and run on, the world matches the run that went on
    /// without it. Two runs agree.
    #[test]
    fn shift_queued_moves_are_walked_in_turn() {
        use crate::command::{Action, Command, Queued};
        let run_once = || {
            let mut result = (0u64, (0, 0));
            with_script(1, |world| {
                let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
                let orders = [
                    Action::Move { unit: soldier, goal: (4, 4) },
                    Action::Queue { unit: soldier, order: Queued::Move { goal: (8, 5) } },
                    Action::Queue { unit: soldier, order: Queued::Move { goal: (7, 8) } },
                ];
                for (sequence, action) in (0..).zip(orders) {
                    world.submit(Command { tick: 0, player: 0, sequence, action }).unwrap();
                }
                world.step();
                let unit = *world.unit(soldier).unwrap();
                assert_eq!(unit.goal.target, Target::location(4, 4), "the first heads");
                assert_eq!(unit.queued.len(), 2, "two wait behind it");
                let mut bytes = vec![0u8; 1 << 20];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                let mut passed = false;
                for _ in 0..600 {
                    world.step();
                    passed |= world.unit(soldier).unwrap().tile() == (8, 5);
                }
                let unit = *world.unit(soldier).unwrap();
                assert!(passed, "it walked to the middle move");
                assert_eq!(unit.tile(), (7, 8), "and on to the last");
                assert!(unit.queued.is_empty(), "nothing left waiting");
                let checksum = world.checksum();
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(
                    world.goals_queued(world.unit(soldier).unwrap()).len(),
                    2,
                    "kept in the save"
                );
                run(world, 600);
                assert_eq!(world.checksum(), checksum, "the save holds the queue");
                let action = Action::Queue { unit: soldier, order: Queued::Move { goal: (4, 7) } };
                let tick = world.tick();
                world.submit(Command { tick, player: 0, sequence: 3, action }).unwrap();
                world.step();
                let unit = *world.unit(soldier).unwrap();
                assert_eq!(unit.goal.target, Target::location(4, 7), "no goal: plain");
                assert!(unit.queued.is_empty(), "nothing waits behind a plain order");
                result = (checksum, unit.tile());
            });
            result
        };
        assert_eq!(run_once(), run_once(), "two runs agree");
    }

    /// Rally appends (`EEMSetRallyGoal` with its byte 21, `Queued::Rally`): a plain rally and
    /// two appended ones give the town center three points; the citizen it trains heads for
    /// the first with the other two waiting behind as its goals. The points survive a save
    /// (and change the checksum), and a plain click replaces them all. Two runs agree.
    #[test]
    fn appended_rally_points_become_the_trained_units_goals() {
        use crate::command::{Action, Command, NO_TARGET, Queued};
        let target = NO_TARGET;
        let run_once = || {
            let mut result = 0u64;
            with_script(1, |world| {
                world.set_stockpile(0, [0, 0, 30, 0, 0, 0, 0]);
                let hall = world.spawn(0, 4, 5.5, 5.5, None).unwrap();
                world.selection_add(0, hall);
                let orders = [
                    Action::SetRally { building: hall, tile: (8, 6), target: NO_TARGET },
                    Action::Queue { unit: hall, order: Queued::Rally { tile: (8, 8), target } },
                    Action::Queue { unit: hall, order: Queued::Rally { tile: (3, 8), target } },
                    Action::Train { building: hall, class: 2 },
                ];
                for (sequence, action) in (0..).zip(orders) {
                    world.submit(Command { tick: 0, player: 0, sequence, action }).unwrap();
                }
                world.step();
                let building = *world.unit(hall).unwrap();
                let places: Vec<_> = building.rally.goals().iter().map(|r| r.place()).collect();
                assert_eq!(places, [Some((8, 6)), Some((8, 8)), Some((3, 8))], "three points");
                let mut bytes = vec![0u8; 1 << 20];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                let checksum = world.checksum();
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(world.checksum(), checksum, "the points are saved");
                assert_eq!(world.unit(hall).unwrap().rally, building.rally);
                let trained = (0..200).find_map(|_| {
                    world.step();
                    world.units().iter().find(|u| u.class == 2).copied()
                });
                let citizen = trained.expect("a citizen was trained");
                // Each walk's point is moved to room on its tile (`World::rally_spot`).
                let tile = |target: Target| match target {
                    Target::Location { x, y, point: Point::Exact { .. }, .. } => (x, y),
                    other => panic!("a walk to a spot: {other:?}"),
                };
                assert_eq!(tile(citizen.goal.target), (8, 6), "the first");
                let behind: Vec<_> =
                    world.goals_queued(&citizen).iter().map(|g| tile(g.target)).collect();
                assert_eq!(behind, [(8, 8), (3, 8)], "the others wait");
                let tick = world.tick();
                let plain = Action::SetRally { building: hall, tile: (2, 6), target };
                world.submit(Command { tick, player: 0, sequence: 4, action: plain }).unwrap();
                world.step();
                let building = *world.unit(hall).unwrap();
                let places: Vec<_> = building.rally.goals().iter().map(|r| r.place()).collect();
                assert_eq!(places, [Some((2, 6))], "replaced by one");
                result = world.checksum();
            });
            result
        };
        assert_eq!(run_once(), run_once(), "two runs agree");
    }

    /// `AdvanceGoalQueue(0)` then `PushUnitGoal(goal, 0, 0)` (005aee9a, 005b32cb, 005b1f5b,
    /// 11002 of 005dd463): of three goals the head goes, the second is entered and replaced, the
    /// third stays behind the new one; a cast that comes up is not entered (slot 21, 006048ab).
    #[test]
    fn an_advance_and_push_keeps_the_goals_farther_back() {
        with_script(1, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            let at = |x: u16| Goal { target: Target::location(x, 5), player: true, attempts: 0 };
            world.give_order(index, at(5), false);
            world.append_goal(index, at(7));
            world.append_goal(index, at(8));
            world.unit_mut(index).action = action::IDLE;
            world.advance_and_push(index, at(3));
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(unit.goal, at(3), "the new head");
            assert_eq!(world.goals_queued(&unit), [at(8)], "the third stays");
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "the second was entered");
            let cast = Target::Cast { target: crate::command::NO_TARGET, x: 4, y: 4, power: 1 };
            world.give_order(index, at(5), false);
            world.append_goal(index, Goal { target: cast, ..at(0) });
            world.unit_mut(index).action = action::IDLE;
            world.advance_and_activate(index);
            let unit = *world.unit(soldier).unwrap();
            assert_eq!((unit.goal.target, unit.action), (cast, action::IDLE), "not entered");
        });
    }

    /// An unload that comes up sends a transport with somebody aboard on (PrepareToMove), and
    /// leaves an empty one in the action it was in, the goal at the head of its queue
    /// (`EEUGUnloadTransport::Activate` 00615e6a, its count of occupants at 00615e93).
    #[test]
    fn an_unload_comes_up_for_a_transport_with_somebody_aboard() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let ends = crate::unload_approach::UnloadEnds::both((9, 6));
        let unload = Target::Unload { x: 9, y: 6, ends };
        let goal = |target| Goal { target, player: true, attempts: 0 };
        for (carries, start) in [(false, None), (true, Some(action::PREPARE_TO_MOVE))] {
            let transport = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(transport).unwrap();
            if carries {
                let rider = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let slot = world.index_of(rider).unwrap();
                let rider = world.unit_mut(slot);
                rider.held = true;
                rider.ferry = crate::transport::Ferry::Carried { transport };
                world.rostered(slot);
            }
            world.give_order(index, goal(Target::location(6, 6)), false);
            world.append_goal(index, goal(unload));
            assert_eq!(world.advance_goal_in_entry(index), start, "carries {carries}");
            assert_eq!(world.units()[crate::map::index(index)].goal.target, unload, "the head");
        }
    }

    /// An attack-ground goal that comes up starts in InitialAttackState (slot 21, 0060b498) for
    /// a class with a projectile, and is popped for one without (slot 28, 004c209f), its record
    /// naming none with 0 or -1. After the
    /// last auto waypoint a cast that comes up enters nothing (slot 21, 006048ab).
    #[test]
    fn a_ground_goal_comes_up_as_an_attack_and_a_cast_as_nothing() {
        let mut fixture = Fixture::new();
        fixture.classes[1].projectile = 3;
        (fixture.classes[2].projectile, fixture.classes[3].projectile) = (0, -1);
        let mut world = fixture.world(1);
        let goal = |target| Goal { target, player: true, attempts: 0 };
        let ground = goal(Target::Ground { x: 9, y: 6, point: Point::Centre });
        for (class, start) in [(1, Some(action::INITIAL_ATTACK_STATE)), (2, None), (3, None)] {
            let id = world.spawn(1, class, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.give_order(index, goal(Target::location(6, 6)), false);
            world.append_goal(index, ground);
            assert_eq!(world.advance_goal_in_entry(index), start, "class {class}");
        }
        let caster = world.spawn(1, 1, 5.5, 8.5, None).unwrap();
        let cast = Target::Cast { target: crate::command::NO_TARGET, x: 9, y: 9, power: 1 };
        let index = world.index_of(caster).unwrap();
        world.give_order(index, goal(Target::location(6, 6)), false);
        world.append_goal(index, goal(cast));
        assert_eq!(world.advance_goal_in_entry(index), None, "a cast's start does nothing");
        assert!(world.starts_nothing(index), "it heads the queue");
    }

    /// A goal pushed in front with keep waits behind with its attempts reset (slot 23 with 0),
    /// one pushed without replaces the head and leaves the goals behind it, and advancing pops
    /// past goals no longer valid to the next valid one (`AdvanceGoalQueue` 005eae25). An
    /// attack on a target that died is still valid (slot 28, 0060b96b, asks no life) and is
    /// activated; one on a target of a player now at peace is popped.
    #[test]
    fn pushes_keep_or_replace_and_advancing_skips_dead_goals() {
        with_script(1, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let enemy = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let index = world.index_of(soldier).unwrap();
            let at = |x: u16| Goal { target: Target::location(x, 5), player: true, attempts: 0 };
            world.give_order(index, at(5), false);
            world.unit_mut(index).goal.attempts = 2;
            let attack = Target::Unit { id: enemy, tile: (8, 6) };
            world.push_goal(index, Goal { target: attack, player: false, attempts: 0 }, true);
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(world.goals_queued(&unit), [at(5)], "the move waits, its attempts reset");
            world.append_goal(index, at(7));
            let replacement = Goal { target: Target::location(3, 3), ..at(0) };
            world.push_goal(index, replacement, false);
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(unit.goal, replacement, "the head replaced");
            assert_eq!(world.goals_queued(&unit), [at(5), at(7)], "the goals behind it stay");
            // A dead target's attack comes up and is activated.
            let goal = Goal { target: attack, player: false, attempts: 0 };
            world.push_goal(index, goal, false);
            world.push_goal(index, at(1), true);
            let dead = world.index_of(enemy).unwrap();
            world.unit_mut(dead).hit_points = 0;
            world.kill(dead);
            assert_eq!(world.advance_goal(index), Some(action::INITIAL_ATTACK_STATE));
            assert_eq!(world.unit(soldier).unwrap().goal, goal, "the dead target's attack");
            // Advanced past an attack on a player at peace in front of the move.
            world.push_goal(index, at(1), true);
            world.set_war(0, 1, false);
            assert_eq!(world.advance_goal(index), Some(action::PREPARE_TO_MOVE));
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(unit.goal, at(5), "the peaceful target's goal popped too");
            assert_eq!(world.goals_queued(&unit), [at(7)]);
        });
    }

    /// CheckRange's entry records the initial contact once (`u+0x118` the point, `u+0x214` the
    /// yaw read back), and ReturnToInitialContactLocation's (0061ad41 case 0x7ea) walks back to
    /// that exact point at height 0, facing required with the recorded yaw, the no-engage byte
    /// clear, in front of an explore goal with keep, and clears the scan countdown.
    #[test]
    fn the_way_back_faces_as_the_fight_began() {
        with_script(0, |world| {
            let soldier = world.spawn(0, 1, 5.25, 6.75, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            world.unit_mut(index).yaw = 0.75;
            world.enter(index, action::CHECK_RANGE);
            let recorded = *world.unit(soldier).unwrap();
            assert_eq!(recorded.contact, Some((5.25, 6.75)), "where it stood");
            let yaw = world.held_heading(&recorded);
            assert_eq!(recorded.contact_yaw, yaw, "the yaw read back");
            assert!((yaw - 0.75).abs() < 1.0e-2, "level, the unit's own to the tables' step");
            // A second record keeps the first.
            world.unit_mut(index).x = 7.5;
            world.unit_mut(index).yaw = -1.0;
            world.enter(index, action::CHECK_RANGE);
            let kept = *world.unit(soldier).unwrap();
            assert_eq!((kept.contact, kept.contact_yaw), (recorded.contact, yaw), "kept");
            let explore = Target::explore((9, 9));
            world.unit_mut(index).goal = Goal { target: explore, player: false, attempts: 0 };
            world.unit_mut(index).scan_milliseconds = 300;
            world.return_to_contact(index);
            let back = *world.unit(soldier).unwrap();
            let facing = Facing::new(yaw, true).with_engage(true);
            let point = Point::exact(5.25, 6.75, 0.0);
            let target = Target::Location { x: 5, y: 6, point, facing };
            assert_eq!(back.goal, Goal { target, player: false, attempts: 0 }, "the way back");
            let queued = world.goals_queued(&back);
            assert_eq!(queued.len(), 1, "the explore goal kept behind");
            assert_eq!(queued[0].target, explore);
            assert_eq!(back.scan_milliseconds, 0, "the scan countdown cleared");
        });
    }

    /// `DropUnsuitedGoals` (005ede89): an attack on a player no longer at war heads the queue,
    /// a second behind it, then a move; both attacks are popped and the move comes up, left
    /// for the unit's next action. A valid head is kept.
    #[test]
    fn unsuited_goals_are_dropped_from_the_front() {
        with_script(1, |world| {
            let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let other = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            let attack = Goal {
                target: Target::Unit { id: other, tile: (8, 6) },
                player: true,
                attempts: 0,
            };
            let walk = Goal { target: Target::location(4, 4), ..attack };
            world.give_order(index, attack, false);
            world.append_goal(index, attack);
            world.append_goal(index, walk);
            world.set_war(0, 1, true);
            world.drop_unsuited_goals(index);
            assert_eq!(world.unit(soldier).unwrap().goal, attack, "at war: kept");
            world.set_war(0, 1, false);
            world.drop_unsuited_goals(index);
            let unit = *world.unit(soldier).unwrap();
            assert_eq!(unit.goal, walk, "both attacks dropped");
            assert!(unit.queued.is_empty(), "nothing left behind");
        });
    }

    /// With acceleration and turning in its class, a soldier sent off speeds up a little each
    /// tick, turns toward its way, and still stops on the tile it was sent to.
    #[test]
    fn soldiers_accelerate_turn_and_arrive() {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [tai::load(SCRIPT, &mut |_| None, storage).unwrap()];
        let mut fixture = Fixture::new();
        fixture.classes[1].acceleration = 2.0;
        fixture.classes[1].angular_acceleration = 6.0;
        fixture.classes[1].maximum_angular_velocity = 3.0;
        fixture.classes[1].inner_collision_sphere = 0.3;
        let mut world = fixture.world(3);
        world.set_behaviors(Behaviors { tables: &tables, stances: &STANCES[1..] });
        let soldier = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        world.order_move(0, soldier, (4, 4));
        // The order takes a few evaluations to reach Advance; the first speed is one tick's
        // acceleration.
        let mut first = 0.0;
        for _ in 0..10 {
            world.step();
            first = world.unit(soldier).unwrap().speed;
            if first > 0.0 {
                break;
            }
        }
        assert!(first > 0.0 && first <= 2.0 * 0.05 + 1.0e-6, "one tick of acceleration: {first}");
        for _ in 0..400 {
            world.step();
        }
        let soldier = *world.unit(soldier).unwrap();
        assert_eq!(soldier.tile(), (4, 4), "it arrived");
        assert_eq!(soldier.action, action::IDLE);
        assert_eq!(soldier.speed, 0.0, "and stopped");
        assert!(soldier.yaw.abs() <= core::f32::consts::PI);
    }

    /// The tick of the first hit by a soldier standing its ground, facing −y, on an enemy two
    /// tiles to +y, with the class's angular speed `turn_rate` (0 turns at once).
    fn first_hit(turn_rate: f32) -> u32 {
        let tweak = |fixture: &mut Fixture| {
            fixture.classes[1].range = 3.0;
            fixture.classes[1].maximum_angular_velocity = turn_rate;
            fixture.classes[1].angular_acceleration = 100.0;
        };
        let mut hit = None;
        with_script_and(1, tweak, |world| {
            let soldier = world.spawn(0, 1, 5.5, 4.5, None).unwrap();
            world.reloaded(soldier);
            let target = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let full = world.unit(target).unwrap().hit_points;
            assert!(world.face(soldier, core::f32::consts::PI));
            world.set_war(0, 1, true);
            for tick in 0..400 {
                world.step();
                if world.unit(target).unwrap().hit_points < full {
                    let unit = *world.unit(soldier).unwrap();
                    let class = world.class_of(&unit);
                    let inside =
                        crate::facing::inside_arc(class, &world.placement(&unit), (5.5, 6.5));
                    assert!(inside, "it fired inside its arc, at yaw {}", unit.yaw);
                    hit = Some(tick);
                    break;
                }
            }
        });
        hit.expect("it hit")
    }

    /// A soldier facing away from its target turns at its class's angular speed before it
    /// fires: at 1 radian a second, the 170° to the edge of its 20° arc take about 59 ticks
    /// more than a soldier that turns at once.
    #[test]
    fn soldiers_turn_to_face_before_firing() {
        let (at_once, turning) = (first_hit(0.0), first_hit(1.0));
        assert!(turning >= at_once + 55, "turned first: {turning} against {at_once}");
        assert!(turning <= at_once + 70, "and not much longer: {turning} against {at_once}");
    }

    /// Two peers running the same scripted fight agree on every tick's checksum.
    #[test]
    fn scripted_peers_agree() {
        let mut checksums = vec![vec![]; 2];
        for checksums in &mut checksums {
            with_script(0, |world| {
                for i in 0..4u8 {
                    let x = f32::from(i) + 4.5;
                    world.spawn(i % 2, 1, x, 5.5 + f32::from(i % 2) * 2.0, None).unwrap();
                }
                world.set_war(0, 1, true);
                world.set_war(1, 0, true);
                for _ in 0..300 {
                    world.step();
                    checksums.push(world.checksum());
                }
            });
        }
        assert_eq!(checksums[0], checksums[1]);
    }

    /// An ally that has given the attacker up (`crate::behavior::unreachable`) is not called
    /// into the retaliation: the retaliation of `allies_join_a_retaliation`, with the ally
    /// marking the shooter first; the victim still turns on it. Two runs give one checksum.
    #[test]
    fn an_ally_that_gave_the_attacker_up_stays_out() {
        let mut checksums = [0u64; 2];
        for checksum in &mut checksums {
            with_script(0, |world| {
                let classes = world.rules.classes.len();
                world.stats[classes + 1].line_of_sight = 1.0;
                world.stats[1].range = 4.0;
                world.stats[1].line_of_sight = 6.0;
                let victim = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let ally = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
                let enemy = world.spawn(0, 1, 8.5, 6.5, None).unwrap();
                world.set_war(0, 1, true);
                world.set_war(1, 0, true);
                let (ally_slot, enemy_slot) =
                    (world.index_of(ally).unwrap(), world.index_of(enemy).unwrap());
                world.mark_unreachable(ally_slot, enemy_slot);
                let action = crate::command::Action::Attack { unit: enemy, target: victim };
                world
                    .submit(crate::command::Command { tick: 0, player: 0, sequence: 0, action })
                    .unwrap();
                run(world, 60);
                let target = |id| match world.unit(id).unwrap().goal.target {
                    Target::Unit { id, .. } => Some(id),
                    _ => None,
                };
                assert_eq!(target(victim), Some(enemy), "the victim turns on its attacker");
                assert_eq!(target(ally), None, "the ally has given it up");
                *checksum = world.checksum();
            });
        }
        assert_eq!(checksums[0], checksums[1], "one run, one state");
    }

    /// EnemyUnitReachable fails past 25 path attempts and marks the target; the target scan
    /// then passes it over until 30 seconds have gone, and a save carries the mark.
    #[test]
    fn an_unreachable_enemy_is_passed_over_for_thirty_seconds() {
        with_script_and(
            0,
            |fixture| fixture.players = 3,
            |world| {
                let classes = world.rules.classes.len();
                world.stats[classes + 1].line_of_sight = 6.0;
                world.stats[classes + 1].range = 4.0;
                let soldier = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let enemy = world.spawn(2, 1, 8.5, 6.5, None).unwrap();
                let full = world.unit(enemy).unwrap().hit_points;
                world.set_war(1, 2, true);
                let (slot, enemy_slot) =
                    (world.index_of(soldier).unwrap(), world.index_of(enemy).unwrap());
                let tile = (8, 6);
                let goal =
                    Goal { target: Target::Unit { id: enemy, tile }, player: false, attempts: 26 };
                world.unit_mut(slot).goal = goal;
                assert!(!world.condition(slot, 5005), "past 25 attempts");
                assert!(world.marked_unreachable(slot, enemy_slot, true), "marked");
                world.unit_mut(slot).goal.attempts = 3;
                assert!(world.condition(slot, 5005), "within the attempts");
                world.unit_mut(slot).goal = Goal::default();
                world.unit_mut(slot).scan_milliseconds = 0;
                assert!(!world.condition(slot, 20002), "the marked enemy is passed over");
                let mut bytes = vec![0u8; 1 << 22];
                let length = crate::map::index(crate::save::save(world, &mut bytes).unwrap());
                let saved = world.units()[crate::map::index(slot)].unreachable;
                world.unit_mut(slot).unreachable = unreachable::Set::default();
                crate::save::load(world, &bytes[..length]).unwrap();
                assert_eq!(
                    world.units()[crate::map::index(slot)].unreachable,
                    saved,
                    "loaded back"
                );
                assert_eq!(saved.count, 1, "one mark");
                for _ in 0..700 {
                    world.step();
                }
                assert!(!world.marked_unreachable(slot, enemy_slot, false), "expired after 35 s");
                assert_eq!(world.units()[crate::map::index(slot)].unreachable.count, 0, "erased");
                let hurt = world.unit(enemy).is_none_or(|e| !e.alive || e.hit_points < full);
                assert!(hurt, "once the mark is gone the soldier attacks it");
            },
        );
    }
}

#[cfg(test)]
mod route_tests {
    extern crate std;
    use super::tests::with_script_and;
    use crate::command::{Action, Command};
    use crate::map::TILE_CLASS_DEEP_WATER;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A 64-tile map walled by deep water down x = 32, open only at y = 58, and a scripted
    /// fighter that cannot swim.
    fn walled(fixture: &mut Fixture) {
        let mut sized = Fixture::sized(32);
        sized.classes[1] = fixture.classes[1];
        sized.classes[1].passes[usize::from(TILE_CLASS_DEEP_WATER)] = false;
        sized.classes[1].maximum_velocity = 4.0;
        *fixture = sized;
    }

    fn wall(world: &mut World<'_>) {
        for y in 2..62 {
            if y != 58 && world.map().tile(32, y).is_some() {
                assert!(world.map_mut().set_class(32, y, TILE_CLASS_DEEP_WATER));
            }
        }
        world.analyze_map();
    }

    /// A move across the wall asks for a sub-sector route first: the fighter's goal becomes a
    /// location goal at the first auto waypoint, the move order waits behind as the order, and
    /// the auto waypoints lead down to the gap's sector and back up; the fighter walks them
    /// one by one and ends at the goal with no auto-path left. Two runs, the same checksums.
    #[test]
    fn a_long_move_follows_its_sub_sector_route() {
        let run = || {
            let mut trace = (Vec::new(), Vec::new(), (0, 0));
            with_script_and(0, walled, |world| {
                wall(world);
                let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
                let action = Action::Move { unit: fighter, goal: (44, 30) };
                world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
                world.step();
                let unit = *world.unit(fighter).unwrap();
                let order = crate::behavior::Target::location(44, 30);
                assert_eq!(unit.order_goal().target, order, "the order waits behind");
                assert_ne!(unit.goal.target, order, "an auto waypoint leads");
                let tiles = unit.chain.tiles().to_vec();
                assert!(tiles.len() >= 2, "a route of sub-sectors: {tiles:?}");
                assert!(tiles.iter().any(|(_, y)| *y >= 48), "down to the gap: {tiles:?}");
                trace.1 = tiles;
                for _ in 0..2400 {
                    world.step();
                    trace.0.push(world.checksum());
                }
                let unit = *world.unit(fighter).unwrap();
                assert_eq!(unit.chain.count, 0, "every auto waypoint walked");
                trace.2 = unit.tile();
            });
            trace
        };
        let first = run();
        assert!(first.2.0 > 32, "across the wall: {:?}", first.2);
        assert_eq!(run(), first, "one order, one game");
    }

    /// A fighter sent at an enemy across the wall walks auto waypoints, and its conditions read
    /// the attack behind them (`u+0x1ec`), not the waypoint's location goal. While the target
    /// stands nothing changes; moved, its EnemyUnitMoved is a 2 in GetNextMoveWaypoint
    /// (`EvaluateTransition_00618ccb`): the waypoints go, the attack is activated
    /// (InitialAttackState) and its transitions run at once, to FaceEnemyUnit. Dead, its
    /// EnemyUnitDestroyed does the same: the attack stays valid until the target is deleted
    /// (slot 28, 0060b96b), so it is activated too.
    #[test]
    fn auto_waypoints_are_dropped_when_the_target_answers() {
        use super::{Target, action};
        let three = |fixture: &mut Fixture| {
            walled(fixture);
            fixture.players = 3;
            // A target out of its owner's sight ends the attack.
            fixture.classes[1].line_of_sight = 30.0;
        };
        for killed in [false, true] {
            with_script_and(0, three, |world| {
                wall(world);
                let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
                let enemy = world.spawn(2, 2, 44.5, 30.5, None).unwrap();
                world.set_war(1, 2, true);
                let action = Action::Attack { unit: fighter, target: enemy };
                world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
                let index = world.index_of(fighter).unwrap();
                let at = crate::map::index(index);
                for _ in 0..40 {
                    world.step();
                    if world.units()[at].chain.count >= 2 {
                        break;
                    }
                }
                let unit = world.units()[at];
                assert!(unit.chain.count >= 2, "a route: {} {:?}", unit.action, unit.goal);
                assert!(world.condition(index, 5010), "GoalIsUnit reads the attack");
                assert!(!world.condition(index, 5009), "and GoalIsLocation");
                assert!(world.condition(index, 9014), "a waypoint is never the last goal");
                assert!(!world.condition(index, 2003), "the target lives");
                let head = world.units()[at].goal;
                assert!(matches!(head.target, Target::Location { .. }), "the waypoint leads");
                if killed {
                    let victim = world.index_of(enemy).unwrap();
                    world.unit_mut(victim).hit_points = 0;
                    world.kill(victim);
                } else if let Target::Unit { tile, .. } =
                    &mut world.unit_mut(index).chain.order.target
                {
                    tile.0 -= 1;
                }
                world.unit_mut(index).action = action::GET_NEXT_MOVE_WAYPOINT;
                world.acquire(index);
                let after = world.units()[at];
                assert_eq!(after.chain.count, 0, "the waypoints are skipped");
                assert!(matches!(after.goal.target, Target::Unit { .. }), "the attack leads");
                assert_eq!(after.action, action::FACE_ENEMY_UNIT, "killed: {killed}");
            });
        }
    }
}

#[cfg(test)]
mod forest_tests {
    extern crate std;
    use super::Target;
    use super::action;
    use super::tests::with_script_and;
    use crate::command::{Action, Command};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A 32-tile map, a fighter made a rider (fast, colliding, wider than half a tile) and a
    /// tree class that blocks its tile and collides, as the user's trees do.
    fn wooded(fixture: &mut Fixture) {
        let mut sized = Fixture::sized(16);
        sized.classes[1] = fixture.classes[1];
        sized.classes[1].maximum_velocity = 4.0;
        sized.classes[1].path_obstacle = true;
        sized.classes[1].inner_collision_sphere = 0.6;
        // A rider keeps to land: a class that may enter deep water prices its steps by the sea
        // rule (`crate::move_costs`), and the wood's signed bytes would make it stop sooner.
        sized.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        sized.classes[3].blocks = true;
        sized.classes[3].path_obstacle = true;
        sized.classes[3].inner_collision_sphere = 0.5;
        *fixture = sized;
    }

    /// Plants a tree on each tile of `tiles` and sends a rider from `start` to `goal`; plays
    /// `ticks` and returns the checksums, the rider at the end, and how many times it entered
    /// GetNextMoveWaypoint.
    fn ride(
        tiles: &[(u32, u32)],
        start: (f32, f32),
        goal: (u16, u16),
        ticks: u32,
    ) -> (Vec<u64>, crate::units::Unit, u32) {
        let mut out = (Vec::new(), crate::units::Unit::default(), 0u32);
        with_script_and(0, wooded, |world: &mut World<'_>| {
            for (x, y) in tiles {
                world.spawn(0, 3, *x as f32 + 0.5, *y as f32 + 0.5, None).unwrap();
            }
            let rider = world.spawn(1, 1, start.0, start.1, None).unwrap();
            let action = Action::Move { unit: rider, goal };
            world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
            for _ in 0..ticks {
                world.step();
                out.0.push(world.checksum());
                let unit = world.unit(rider).unwrap();
                out.2 += u32::from(unit.action == action::GET_NEXT_MOVE_WAYPOINT);
            }
            out.1 = *world.unit(rider).unwrap();
        });
        out
    }

    /// The rider at the end of a ride has stopped: its move is over and it stands Idle.
    fn at_rest(unit: &crate::units::Unit) -> bool {
        unit.action == action::IDLE && !matches!(unit.goal.target, Target::Location { .. })
    }

    fn block(xs: core::ops::Range<u32>, ys: core::ops::Range<u32>) -> Vec<(u32, u32)> {
        xs.flat_map(|x| ys.clone().map(move |y| (x, y))).collect()
    }

    /// Ordered to a tile deep in a wood, a rider walks to the wood's edge and stops there,
    /// Idle, as the original does when its path ends short of the goal; it does not stand at
    /// the edge asking for the same one-tile path every few ticks. The failed search ends on
    /// the visited tile nearest the goal by Manhattan distance (`SelectPartialPathEnd_004a5d16`):
    /// the far edge, three from the goal, beats the near one, four. Two runs agree.
    #[test]
    fn a_rider_sent_into_a_wood_stops_at_its_edge() {
        let wood = block(18..24, 12..21);
        let first = ride(&wood, (12.5, 16.5), (21, 16), 1200);
        assert!(at_rest(&first.1), "at rest: action {}", first.1.action);
        assert_eq!(first.1.tile(), (24, 16), "at the wood's far edge: {:?}", first.1.tile());
        assert!(first.2 < 40, "waypoints taken: {}", first.2);
        assert_eq!(ride(&wood, (12.5, 16.5), (21, 16), 1200).0, first.0, "one order, one game");
    }

    /// Ordered onto a lone tree, a rider stops beside it.
    #[test]
    fn a_rider_sent_onto_a_tree_stops_beside_it() {
        let (_, unit, waypoints) = ride(&[(18, 16)], (12.5, 16.5), (18, 16), 1200);
        assert!(at_rest(&unit), "at rest: action {}", unit.action);
        let (x, y) = unit.tile();
        assert!(x.abs_diff(18) <= 1 && y.abs_diff(16) <= 1, "beside the tree: {:?}", (x, y));
        assert!(waypoints < 40, "waypoints taken: {waypoints}");
    }

    /// Along a tree line, past its end, around a lone tree and through a one-tile gap in a
    /// line of trees (narrower than the rider's circle), a rider reaches its goal and stands.
    #[test]
    fn a_rider_passes_tree_lines_trees_and_gaps() {
        let line = block(14..23, 17..18);
        let mut gapped = block(18..19, 6..27);
        gapped.retain(|t| *t != (18, 16));
        let lone = std::vec![(18, 16)];
        let rides = [(&line, (24, 16)), (&line, (24, 19)), (&lone, (24, 16)), (&gapped, (24, 16))];
        for (trees, goal) in rides {
            let (_, unit, _) = ride(trees, (12.5, 16.5), goal, 1200);
            assert!(at_rest(&unit), "{goal:?}: at rest, action {}", unit.action);
            let reached = (u32::from(goal.0), u32::from(goal.1));
            assert_eq!(unit.tile(), reached, "{goal:?}: there");
        }
    }
}
