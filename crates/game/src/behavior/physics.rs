//! The physics action a scripted unit runs every tick (`u+0x264`, run by `FUN_00549f82` from
//! `EEUCLand::UpdateUnit` 00605347 after the action state machine), held as state: an action's
//! entry code sets it (`EEUnitClass::virtual_29` 0061ad41, `notes/actions.md` 3.2), and an
//! action whose entry sets none leaves the last one running. So a unit that reaches a waypoint
//! keeps walking through GetNextMoveWaypoint and LookForEnemies until Advance is entered again
//! (neoee-20 and neoee-21, `notes/parity.md` 7.15): the original's Child Citizen 0x02000019 is
//! two steps ahead of a port that stood still in those two ticks.
//!
//! An entry that writes no physics action leaves the last one running, as the original's
//! field keeps its value: a citizen looking for a new storage place as it walks takes that
//! tick's step too.

use super::aircraft::flight;
use super::{TURNING_ACTIONS, Target, action};
use crate::world::World;

/// A scripted unit's physics action (`u+0x264`; `FUN_00549f82`'s cases).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Physics {
    /// 0: follow the waypoints (`EEPMLand::UpdateMovement` 0054d7ae).
    Walk,
    /// 1: turn in place toward the target.
    Turn,
    /// 2: a helicopter's crash as it dies (`EEPMHelicopter::UpdateCrash` 0054cc8c,
    /// `crate::crash`).
    Crash,
    /// 3: stand (`EEPMLand::UpdateStop` 0054de35 for land).
    Stand,
    /// 4: stop (the same stop for land).
    Stop,
    /// 5: turn to a location goal's facing (each model's `TurnToFacing`, slot 20: land's
    /// 0054e0f1, the helicopter's 0054d5f5), which TurnToUnitFacing (9006) sets unless a
    /// location goal's facing is met. Under any other goal it turns nothing (each model's
    /// first test is the goal's cast to `EEUGLocation`); only the collision step runs.
    TurnToFacing,
    /// 6: nothing moves; only the collision step runs (`RunPhysicsAction` 00549f82's default).
    /// A helicopter's PrepareToMove sets it (`crate::hover`), and it is what a unit is made
    /// with (`EEComplexUnit::Reset` 005ecd26).
    #[default]
    Hold,
}

impl Physics {
    /// The original's number, as a save keeps it.
    pub(crate) fn code(self) -> u8 {
        let code = match self {
            Physics::Walk => 0,
            Physics::Turn => 1,
            Physics::Crash => 2,
            Physics::Stand => 3,
            Physics::Stop => 4,
            Physics::TurnToFacing => 5,
            Physics::Hold => 6,
        };
        assert!(code <= 6, "a case of `RunPhysicsAction` 00549f82");
        assert_eq!(Physics::from_code(code), Some(self), "the code reads back");
        code
    }

    /// The physics action a save's `code` names, `None` for a code that names none.
    pub(crate) fn from_code(code: u8) -> Option<Physics> {
        let physics = match code {
            0 => Physics::Walk,
            1 => Physics::Turn,
            2 => Physics::Crash,
            3 => Physics::Stand,
            4 => Physics::Stop,
            5 => Physics::TurnToFacing,
            6 => Physics::Hold,
            _ => return None,
        };
        assert!(code <= 6, "only the cases held");
        Some(physics)
    }

    /// The physics action a living unit's record names, its word `saved`: any but the crash, which
    /// only the entry into Dying sets (`PlayDeathEffects_00620122`), so that no file's living unit
    /// falls. A `building` may hold it, raised from its ruin (`World::raise_fallen`).
    /// `None` leaves the unit its own.
    pub(crate) fn of_living(saved: u32, building: bool) -> Option<Physics> {
        let physics = u8::try_from(saved).ok().and_then(Physics::from_code);
        let kept = physics.filter(|physics| building || *physics != Physics::Crash);
        assert!(building || kept != Some(Physics::Crash), "only the dying crash");
        assert!(kept.is_none() || saved <= 6, "a case the original has");
        kept
    }
}

/// The entries that walk (physics action 0) besides Advance: a gatherer's way to its resource
/// (`EnterMoveToResource` 006106f9), its storage place (00610a3d) and its waiting spot
/// (00610bb6, but for a tree), and a builder's to its site (`EEUGBuildRepair::EnterAction`
/// 0060c987, 8017).
const WALKING_ACTIONS: [u16; 4] = [
    super::citizen::MOVE_TO_RESOURCE,
    super::citizen::MOVE_TO_STORAGE,
    super::citizen::MOVE_TO_WAITING_AREA,
    super::citizen::MOVE_TO_REPAIR_SITE,
];

/// The entries that hold (physics action 6): gathering (`EnterGatherResource` 0061029e) and
/// building (`RepairBuilding_0060cb04`).
const HOLDING_ACTIONS: [u16; 2] =
    [super::citizen::GATHER_RESOURCE, super::citizen::REPAIR_BUILDING];

/// The entries that send an airplane along its waypoints (`EEUCAirplane::EnterAction` 005fbba0;
/// an air animal's, 005fa9f2, sets the same in those it has). The Continue actions, Takeoff and
/// RequestLanding write none.
const FLYING_ACTIONS: [u16; 13] = [
    flight::TAXI,
    flight::CLIMB,
    flight::FLY,
    flight::CIRCLE,
    flight::WAIT_FOR_LANDING_CLEARANCE,
    flight::HOLDING_PATTERN,
    flight::LAND,
    flight::DESCEND,
    flight::BRAKE,
    flight::EMERGENCY_TAKEOFF,
    flight::RECALCULATE_LANDING,
    flight::CIRCLE_AIR_TRAFFIC_CONTROLLER,
    action::PREPARE_TO_MOVE,
];

/// The airplane's entries that hold it (physics action 6, 005fbba0's cases 1017 and 1018).
const HOVERING_ACTIONS: [u16; 2] = [flight::SEARCH_FOR_SECONDARY_TARGET, flight::BOARD_TRANSPORT];

/// The entries among those that only a gather goal has (`EEUGGather::EnterAction`): a citizen
/// hands them to its head goal's hook (`EEUCBasicCitizen::EnterAction` 005fec13).
const GATHER_ENTRIES: [u16; 5] = [
    super::citizen::GATHER_RESOURCE,
    super::citizen::MOVE_TO_WAITING_AREA,
    super::citizen::WAIT_FOR_OPEN_POSITION,
    super::citizen::MOVE_TO_RESOURCE,
    super::citizen::MOVE_TO_STORAGE,
];

/// The entries among those that only a build goal has (`EEUGBuildRepair::EnterAction` 0060c987).
const BUILD_ENTRIES: [u16; 3] = [
    super::citizen::REPAIR_BUILDING,
    super::citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR,
    super::citizen::MOVE_TO_REPAIR_SITE,
];

/// Whether `entered`'s entry runs at all under the head goal `head`, and so may write a physics
/// action. A citizen's goal actions belong to the goal's hook: MoveToWaitingArea entered with a
/// build goal in front of the gather goal, as a computer player's idle citizen given both does,
/// writes nothing (0060c987 has no case 4023), so the citizen stands until Advance **[sure:
/// NeoEE's physics action stays 3 through 4023, 8000 and 2015, traced in the emulator]**.
pub(super) fn entry_runs(head: &Target, entered: u16) -> bool {
    let gathers = GATHER_ENTRIES.contains(&entered);
    let builds = BUILD_ENTRIES.contains(&entered);
    assert!(!(gathers && builds), "one goal's");
    let runs = match head {
        Target::Gather { .. } => !builds,
        Target::Build { .. } => !gathers,
        _ => !gathers && !builds,
    };
    assert!(runs || gathers || builds, "every other entry runs under any goal");
    runs
}

impl crate::units::Unit {
    /// Whether its wheels may turn, for drawing (`FUN_00628935`): its physics action walks,
    /// stops or turns to a facing (`+0x264` of 0, 4 or 5). Presentation only.
    pub fn wheels_free(&self) -> bool {
        matches!(self.physics, Physics::Walk | Physics::Stop | Physics::TurnToFacing)
    }
}

impl World<'_> {
    /// The physics action after `entered`'s entry code has run (0061ad41): Advance walks, Idle
    /// and WaitForBuildSiteToClear stand, the attacks and facings turn, PrepareToMove stops when it planned no waypoint
    /// (`virtual_52` 006222a8) and otherwise keeps the last, and TurnToUnitFacing keeps the
    /// last when a location goal's facing is met and otherwise turns to the facing (5; read
    /// from the disassembly, 0061b3f2: with no goal or a goal of any other type, always).
    pub(crate) fn set_physics(&mut self, index: u32, entered: u16) {
        let unit = self.units()[crate::map::index(index)];
        let helicopter = crate::physics::model(self.class_of(&unit).unit_class)
            == crate::physics::Model::Helicopter;
        let airborne = crate::physics::airborne(self.class_of(&unit).unit_class);
        let physics = match entered {
            _ if airborne && FLYING_ACTIONS.contains(&entered) => Physics::Walk,
            _ if airborne && HOVERING_ACTIONS.contains(&entered) => Physics::Hold,
            action::ADVANCE => Physics::Walk,
            // A helicopter's PrepareToMove holds (`crate::hover`).
            action::PREPARE_TO_MOVE if helicopter => Physics::Hold,
            // Stop stops (case 10006), a helicopter's by its own entry (`crate::hover`).
            action::STOP => Physics::Stop,
            // CastCalamity's entry turns (1), then its cast holds (6, `Cast_0060e411`).
            super::casts::cast::CAST_CALAMITY => Physics::Hold,
            action::IDLE | super::garrisons::container::WAIT_FOR_PASSENGERS => Physics::Stand,
            // The load goal's hook stands its waits and a transport's ReacquireGoal (006136fc's
            // last branch).
            super::loads::passenger::WAIT_FOR_TRANSPORT => Physics::Stand,
            action::REACQUIRE_GOAL if self.load_reacquires(index) => Physics::Stand,
            // WaitForBuildSiteToClear stands (`EnterWaitForBuildSiteToClear` 0060dab4).
            super::citizen::WAIT_FOR_BUILD_SITE_TO_CLEAR => Physics::Stand,
            action::PREPARE_TO_MOVE if unit.waypoints_left() == 0 => Physics::Stop,
            action::PREPARE_TO_MOVE => unit.physics,
            // Completed (and snapped by the entry) under a location goal, the last is kept.
            action::TURN_TO_UNIT_FACING if self.enters_faced(index) => unit.physics,
            action::TURN_TO_UNIT_FACING => Physics::TurnToFacing,
            _ if TURNING_ACTIONS.contains(&entered) => Physics::Turn,
            // A priest turns to the unit it converts (`EEUCBasicPriest::EnterAction` 00600267)
            // and a healer to its patient (`EEUGHealUnit::EnterAction` 00612ca3).
            super::priests::priest::CONVERT_ENEMY_UNIT
            | super::healers::healer::TURN_TO_FACE_HEALEE => Physics::Turn,
            // A woodcutter's waiting area entry returns before it writes the walk (00610bb6), so
            // the last goes on: after Idle, a tick of standing, which ends a turn left over.
            super::citizen::MOVE_TO_WAITING_AREA if self.gathers_tree(&unit) => unit.physics,
            _ if WALKING_ACTIONS.contains(&entered) => Physics::Walk,
            _ if HOLDING_ACTIONS.contains(&entered) => Physics::Hold,
            // Reached only where the entry does not switch (`EnterWaitForOpenPosition`
            // 00611946). At a fish with no other about, it returns having written nothing.
            super::citizen::WAIT_FOR_OPEN_POSITION if self.waits_at_fish(&unit) => unit.physics,
            super::citizen::WAIT_FOR_OPEN_POSITION => Physics::Stop,
            // Every other entry writes nothing, or has written it itself: WaitForReload's 3
            // (`swing_and_walk_entry`), MoveToValidMapLocation's 0 (`super::valid_map`).
            _ => unit.physics,
        };
        self.unit_mut(index).physics = physics;
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "set on entry");
        assert!(entered != action::ADVANCE || physics == Physics::Walk, "Advance walks");
    }

    /// Whether `unit`'s gather goal is on the fish object, whose waiters look for other fish.
    fn waits_at_fish(&self, unit: &crate::units::Unit) -> bool {
        let Target::Gather { resource: Some(id), .. } = unit.goal.target else { return false };
        let fish = self.unit(id).is_some_and(|r| r.class == super::search::FISH);
        assert_ne!(id, unit.id, "nobody gathers itself");
        assert!(unit.goal.is_some(), "a gather goal");
        fish
    }

    /// Whether `unit`'s gather goal is on a tree (resource type `+0x38` 3, as 00548a3c and 0054f84c
    /// ask it).
    fn gathers_tree(&self, unit: &crate::units::Unit) -> bool {
        let Target::Gather { resource: Some(id), .. } = unit.goal.target else { return false };
        let tree = self.unit(id).is_some_and(|r| self.resource_type_of(r) == 3);
        assert_ne!(id, unit.id, "nobody gathers itself");
        assert!(unit.goal.is_some(), "a gather goal");
        tree
    }

    /// A scripted unit's physics action for the tick, after its action state machine, as
    /// `EEUCLand::UpdateUnit` (00605347) runs it with the unit's action machine: a unit that
    /// entered Advance this tick takes its first step in the same tick (neoee-14: the Child
    /// Citizens are five ticks into their walk at tick 6, not four). Walking (physics action 0, also in
    /// the actions after it that set none), turning in place toward the target (1), or, for
    /// land and ships, coasting to a stop (3 and 4); a ship's turn and stop end in its hull bob,
    /// and a helicopter turns and stops by its own model (`crate::hover`). Airplanes fly in
    /// [`World::behave`].
    pub(crate) fn physics_action(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        // A frozen unit's step runs too (`EEUCLand::UpdateUnit` 00605347 reads no `+0x33b`).
        if !unit.alive || unit.action == 0 || unit.held || self.flies(unit) {
            return;
        }
        // Nor does a fish's update take a step (`crate::tick::fish_update`).
        if crate::tick::fish_update(self.class_of(unit), unit.class) {
            return;
        }
        // A building's model does nothing (`EEPMBuilding`, 0054a4c7): a tower keeps its facing.
        // Only one raised from its own ruin can still sink (`World::raise_fallen`), before it
        // produces (00601c1f).
        if crate::physics::stands(self.class_of(unit).unit_class) {
            if unit.physics == Physics::Crash && crate::units::is_building(self.class_of(unit)) {
                self.collapse(index);
            }
            return;
        }
        // A helicopter turns and stops by its own model (`crate::hover`), a sea animal by the
        // submerged naval model's code (`crate::submerged`).
        if self.hover_physics(index) || self.sea_physics(index) {
            return;
        }
        let unit = &self.units()[crate::map::index(index)];
        let unit_class = self.class_of(unit).unit_class;
        let (id, model) = (unit.id, crate::physics::model(unit_class));
        let physics = unit.physics;
        let to_facing = physics == Physics::TurnToFacing;
        let stops = to_facing && facing_stops(unit, model);
        let turns = to_facing && facing_turns(unit, model);
        match physics {
            Physics::Walk => self.walk(index),
            // A land unit or a ship brakes even with nothing to turn toward, and drifts on
            // along its new facing (`crate::turn_in_place`).
            Physics::Turn => self.turn_in_place(index),
            Physics::Stand | Physics::Stop => {
                // An idle airplane slows where it is (`crate::airplane_crash`), and so does an
                // air animal, whose model's slot 19 is the airplane's stop (0054aa1f).
                if crate::physics::airborne(unit_class) {
                    self.airplane_stop(index);
                } else if matches!(
                    model,
                    crate::physics::Model::Land | crate::physics::Model::Naval
                ) {
                    self.coast(index);
                }
            }
            // Turning to a facing (`EEPMLand::TurnToFacing` 0054e0f1, `EEPMNaval::TurnToFacing`
            // 005501e0) turns nothing under a goal that is no location (a heal goal is one by
            // its class); under one, a unit still moving stops instead (slot 19), and one at
            // rest turns toward the goal's facing (`+0x2c`, `crate::behavior::unit_facing`).
            Physics::TurnToFacing => {
                if stops {
                    self.coast(index);
                } else if turns {
                    self.turn_to_goal_facing(index);
                }
            }
            // Only the dead crash, and they do not come here (`World::crash_step`).
            Physics::Crash | Physics::Hold => {}
        }
        // A ship's turn and stop end in its hull bob (`EEPMNaval::TurnTowardTarget` 0054ee13,
        // `UpdateStop` 00550008); its walk bobs in its step (`crate::hull`).
        let turns_or_stops =
            matches!(physics, Physics::Turn | Physics::Stand | Physics::Stop) || stops || turns;
        if model == crate::physics::Model::Naval && turns_or_stops {
            self.hull_bob(index);
        }
        assert!(self.units()[crate::map::index(index)].id == id, "the same unit");
    }
}

/// Whether a land unit or a ship turning to its facing (physics action 5) stops instead: its
/// goal is a location (the models' cast to `EEUGLocation`) and its speed (`+0x238`) is not 0.
fn facing_stops(unit: &crate::units::Unit, model: crate::physics::Model) -> bool {
    let grounded = matches!(model, crate::physics::Model::Land | crate::physics::Model::Naval);
    let location = super::unit_facing::location_facing(unit).is_some();
    assert!(unit.speed.is_finite(), "a speed");
    assert!(unit.physics == Physics::TurnToFacing, "turning to a facing");
    grounded && location && unit.speed != 0.0
}

/// Whether a land unit or a ship turning to its facing (physics action 5) turns: its goal is a
/// location and it is at rest (speed exactly 0).
fn facing_turns(unit: &crate::units::Unit, model: crate::physics::Model) -> bool {
    let grounded = matches!(model, crate::physics::Model::Land | crate::physics::Model::Naval);
    let location = super::unit_facing::location_facing(unit).is_some();
    assert!(unit.speed.is_finite(), "a speed");
    assert!(unit.physics == Physics::TurnToFacing, "turning to a facing");
    grounded && location && unit.speed == 0.0
}

#[cfg(test)]
mod tests {
    use super::{Physics, action};

    /// A unit walking to its next waypoint (physics action 0) keeps walking in the two actions
    /// after it reached one, GetNextMoveWaypoint and LookForEnemies, which set no physics
    /// action, as 0x02000019 does in neoee-20 ticks 76 and 77; Advance walks, Idle stands,
    /// fleeing writes none, and a builder at work holds.
    #[test]
    fn the_last_physics_action_keeps_running() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 60.5, 60.5, None).unwrap();
        let index = u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap();
        let unit = world.unit_mut(index);
        (unit.waypoints[0], unit.waypoint_count, unit.waypoint_next) = ((60, 70), 1, 0);
        (unit.speed, unit.action) = (0.4, action::ADVANCE);
        world.set_physics(index, action::ADVANCE);
        // The last leg to an enemy cycles through ReacquireEnemyUnit, CheckRange and
        // ShouldIFollowEnemyUnit, walking all the while; a retaliation and a flight walk on too.
        for (entered, kept) in [
            (action::REACQUIRE_ENEMY_UNIT, Physics::Walk),
            (action::CHECK_RANGE, Physics::Walk),
            (action::SHOULD_I_FOLLOW, Physics::Walk),
            (action::RUN_FROM_ATTACKER, Physics::Walk),
            (action::RETALIATE, Physics::Walk),
            (action::RETURN_TO_CONTACT, Physics::Walk),
            (action::REACQUIRE_GOAL, Physics::Walk),
            (action::GET_NEXT_MOVE_WAYPOINT, Physics::Walk),
            (action::LOOK_FOR_ENEMIES, Physics::Walk),
            (action::IDLE, Physics::Stand),
            (action::PREPARE_TO_MOVE, Physics::Stand),
            (action::RUN_FROM_ATTACKER, Physics::Stand),
            (super::super::citizen::REPAIR_BUILDING, Physics::Hold),
        ] {
            let before = world.units()[index as usize];
            world.unit_mut(index).action = entered;
            world.set_physics(index, entered);
            assert_eq!(world.units()[index as usize].physics, kept, "{entered}");
            world.physics_action(index);
            let after = world.units()[index as usize];
            match kept {
                Physics::Walk => assert!(after.y > before.y && after.speed == 0.4, "{entered}"),
                Physics::Stand => assert!(after.speed < before.speed, "{entered} slows"),
                _ => assert_eq!((after.y, after.speed), (before.y, before.speed), "{entered}"),
            }
        }
    }

    /// A walk to a resource, a storage or a repair site writes the walk, work on the spot
    /// holds, and an entry that writes nothing keeps whichever ran.
    #[test]
    fn an_entry_that_writes_nothing_keeps_the_last() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut held = |entered: u16| {
            world.unit_mut(index).action = entered;
            world.set_physics(index, entered);
            world.units()[crate::map::index(index)].physics
        };
        use super::super::citizen;
        assert_eq!(held(citizen::MOVE_TO_RESOURCE), Physics::Walk);
        assert_eq!(held(action::GET_NEXT_MOVE_WAYPOINT), Physics::Walk, "kept");
        assert_eq!(held(citizen::GATHER_RESOURCE), Physics::Hold);
        assert_eq!(held(action::GET_NEXT_MOVE_WAYPOINT), Physics::Hold, "kept");
        assert_eq!(held(citizen::MOVE_TO_STORAGE), Physics::Walk);
    }

    /// A citizen that turns from its build goal to a tree goes through Idle and
    /// MoveToWaitingArea in one tick. The entry writes no physics action for a tree
    /// (00610bb6), so that tick stands: the turn its walk left over decays to nothing, its
    /// facing kept. Toward any other resource the entry walks, and the turn stays. A live
    /// mixed game (2026-12-21) parted at tick 794 over it: the original's citizen began its
    /// next turn from rest, the port's from -0.916.
    #[test]
    fn a_woodcutter_stands_through_its_waiting_area_entry() {
        use super::super::{Goal, Mode, Target, citizen};
        for (kind, physics) in [(3, Physics::Stand), (5, Physics::Walk)] {
            let mut fixture = crate::world::tests::Fixture::new();
            let class = &mut fixture.classes[2];
            (class.acceleration, class.maximum_velocity) = (1.2, 0.5);
            (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
            fixture.classes[3].resource_type = kind;
            let mut world = fixture.world(1);
            let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
            let resource = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
            let index = world.index_of(citizen).unwrap();
            let target =
                Target::Gather { resource: Some(resource), storage: None, mode: Mode::Resource };
            let unit = world.unit_mut(index);
            unit.goal = Goal { target, player: true, attempts: 0 };
            let left_over = -12.217_305 * crate::time::Step::STANDARD.seconds;
            (unit.yaw, unit.yaw_rate, unit.speed) = (0.25, left_over, 0.0);
            for entered in [action::IDLE, citizen::MOVE_TO_WAITING_AREA] {
                world.unit_mut(index).action = entered;
                world.set_physics(index, entered);
            }
            assert_eq!(world.units()[crate::map::index(index)].physics, physics, "type {kind}");
            world.physics_action(index);
            let after = world.units()[crate::map::index(index)];
            let rate = if kind == 3 { 0.0 } else { left_over };
            // The step's `a·dt` is not rounded before the sum, so a hair of the turn is left.
            assert!((after.yaw_rate - rate).abs() < 1.0e-6, "type {kind}: {}", after.yaw_rate);
            assert!((after.yaw - 0.25).abs() < 1.0e-3, "it faces where it did");
        }
    }

    /// A standing citizen that enters MoveToWaitingArea with a build goal in front of its gather
    /// goal goes on standing: the entry is the gather goal's, and the build goal's hook
    /// (0060c987) has none. With the gather goal in front it walks. The live game Night003
    /// (2026-12-21) parted over it: the port's builders set out two ticks early.
    #[test]
    fn a_gather_entry_under_a_build_goal_writes_nothing() {
        use super::super::{Goal, Mode, Target, citizen};
        for (building, physics) in [(true, Physics::Stand), (false, Physics::Walk)] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[3].resource_type = 5;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
            let resource = world.spawn(0, 3, 4.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let gather =
                Target::Gather { resource: Some(resource), storage: None, mode: Mode::Resource };
            let head = if building { world.build_target(resource) } else { gather };
            world.unit_mut(index).goal = Goal { target: head, player: false, attempts: 0 };
            world.unit_mut(index).physics = Physics::Stand;
            assert_eq!(super::entry_runs(&head, citizen::MOVE_TO_WAITING_AREA), !building);
            assert_eq!(super::entry_runs(&head, citizen::MOVE_TO_REPAIR_SITE), building);
            assert!(super::entry_runs(&head, action::ADVANCE), "under any goal");
            assert!(!super::entry_runs(&Target::None, citizen::GATHER_RESOURCE), "no head");
            world.enter(index, citizen::MOVE_TO_RESOURCE);
            assert_eq!(world.units()[crate::map::index(index)].physics, physics, "{building}");
        }
    }

    /// Every held physics action reads back from the code a save writes, and the codes the
    /// original has no case for (7 and up) read as none.
    #[test]
    fn physics_codes_read_back() {
        let all = [
            Physics::Walk,
            Physics::Turn,
            Physics::Crash,
            Physics::Stand,
            Physics::Stop,
            Physics::TurnToFacing,
            Physics::Hold,
        ];
        for physics in all {
            assert_eq!(Physics::from_code(physics.code()), Some(physics));
        }
        for code in [7u8, 8, 0xff] {
            assert_eq!(Physics::from_code(code), None, "{code}");
        }
        assert_eq!(Physics::of_living(2, false), None, "no living unit falls");
        assert_eq!(Physics::of_living(2, true), Some(Physics::Crash), "a raised building sinks");
    }
}
