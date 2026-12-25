//! Airplanes' part of the scripts (`Generic Air Movement.tai` and `Generic Air Attack.tai`,
//! included by Air and Bomber; `notes/actions.md` 11): an airplane flies its waypoints (Fly,
//! ContinueToFly), circles when they run out (Circle), attacks with the land actions while it
//! flies on, and looks for another target near the last one when it dies
//! (SearchForSecondaryTarget). An airplane never stops: with no waypoint ahead it circles, flies
//! at its target, or straight on (`crate::physics`).
//!
//! When its flight time runs out an airplane asks its airport to land, circles until cleared,
//! lands and is held inside (`crate::behavior::airports`); an airport launches it along the
//! runway, its flight time filled. One far off the map comes back to it
//! (MoveToValidMapLocation, `super::valid_map`). The secondary target is the target scan's choice
//! (`FindTargetInBox_0062ebee`, `super::target_scan`) round the old target.

use super::Physics;
use super::{Facing, Point, Target, action};
use crate::physics::{Bank, Model};
use crate::units::Unit;
use crate::world::World;

/// Flight action ids (`FUN_00619030`).
pub mod flight {
    pub const TAKEOFF: u16 = 1000;
    pub const TAXI: u16 = 1002;
    pub const CONTINUE_TO_TAXI: u16 = 1003;
    pub const CLIMB: u16 = 1004;
    pub const CONTINUE_TO_CLIMB: u16 = 1005;
    pub const FLY: u16 = 1006;
    pub const CONTINUE_TO_FLY: u16 = 1007;
    pub const CIRCLE: u16 = 1008;
    pub const WAIT_FOR_LANDING_CLEARANCE: u16 = 1009;
    pub const HOLDING_PATTERN: u16 = 1010;
    pub const LAND: u16 = 1011;
    pub const DESCEND: u16 = 1012;
    pub const CONTINUE_TO_DESCEND: u16 = 1013;
    pub const BRAKE: u16 = 1014;
    pub const CONTINUE_TO_BRAKE: u16 = 1015;
    pub const EMERGENCY_TAKEOFF: u16 = 1016;
    pub const SEARCH_FOR_SECONDARY_TARGET: u16 = 1017;
    pub const BOARD_TRANSPORT: u16 = 1018;
    pub const RECALCULATE_LANDING: u16 = 1019;
    pub const CONTINUE_TO_WAIT_FOR_LANDING_CLEARANCE: u16 = 1020;
    pub const REQUEST_LANDING: u16 = 1021;
    pub const CIRCLE_AIR_TRAFFIC_CONTROLLER: u16 = 1022;
    pub const KILL: u16 = 6005;
    pub const MOVE_TO_VALID_MAP_LOCATION: u16 = 8022;
}

/// The flight actions the port runs: every one from Takeoff to CircleAirtrafficController.
pub(super) const FLIGHT_ACTIONS: [u16; 22] = [
    1000, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014, 1015, 1016,
    1017, 1018, 1019, 1020, 1021, 1022,
];

/// The flight action only leaving the map leads to: MoveToValidMapLocation (8022), whose entry
/// is the base class's (`super::valid_map`).
pub(super) const GROUNDED_ACTIONS: [u16; 1] = [flight::MOVE_TO_VALID_MAP_LOCATION];

/// The actions that move along waypoints as Fly does (physics action 0, not yet arrived), and
/// those that pop the waypoint reached as ContinueToFly does (`EnterAction` 005fbba0).
const FLY_LIKE: [u16; 5] =
    [flight::TAXI, flight::CLIMB, flight::FLY, flight::DESCEND, flight::BRAKE];
const CONTINUE_LIKE: [u16; 6] = [
    flight::CONTINUE_TO_TAXI,
    flight::CONTINUE_TO_CLIMB,
    flight::CONTINUE_TO_FLY,
    flight::CONTINUE_TO_DESCEND,
    flight::CONTINUE_TO_BRAKE,
    flight::CONTINUE_TO_WAIT_FOR_LANDING_CLEARANCE,
];

// Condition ids (`FUN_00617cfc`), as `EEUCAirplane::EvaluateCondition` (005fe2d8) answers them.
const FLIGHT_TIME_ALARM: u16 = 1000;
const LANDING_CLEARANCE_GRANTED: u16 = 1001;
const HOLDING_PATTERN_COMPUTED: u16 = 1002;
const AIRPORT_DESTROYED: u16 = 1003;
const SECONDARY_TARGET_FOUND: u16 = 1004;
const BOARDED_TRANSPORT: u16 = 1006;
const AIR_TRAFFIC_CONTROLLER_MOVED: u16 = 1007;
const REQUEST_STILL_VALID: u16 = 1008;

/// The secondary target search box: the larger of sight and three times the range
/// (`DAT_00825ac4`), rounded up, either side (`FindTargetInBox_0062ebee`).
const SEARCH_RANGES: f32 = 3.0;

impl World<'_> {
    /// Whether the unit is an airplane (`crate::physics::Model::Airplane`) or an air animal
    /// (`crate::physics::airborne`) that the script flies: in any action but Idle and dying.
    pub(crate) fn flies(&self, unit: &Unit) -> bool {
        let airplane = crate::physics::airborne(self.class_of(unit).unit_class);
        let dying = (6000..=6005).contains(&unit.action);
        let flies = airplane && unit.action != 0 && unit.action != action::IDLE && !dying;
        assert!(!flies || unit.alive, "the dead do not fly");
        assert!(!flies || airplane);
        flies
    }

    /// Where an airplane turning toward its attack's target aims (`EEPMAirplane::TurnTowardTarget`
    /// 0054ae53, 0054af4b to 0054af8d): the goal's unit's position, or a simple one's tile
    /// centre, with no test of its life. So a plane waiting to reload over a target it has shot
    /// down goes on making for the wreck, and keeps its nose down or up for that distance; one
    /// off the map is aimed at in its place there, and one replaced this tick where it stood
    /// ([`World::unit_or_replaced`]). `None` under no attack goal.
    fn turning_aim(&self, unit: &Unit) -> Option<(f32, f32)> {
        let target = self.goal_target(unit).and_then(|t| self.unit_or_replaced(t))?;
        let aim = if target.held {
            (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP)
        } else if self.made_complex(target.class) {
            (target.x, target.y)
        } else {
            let (x, y) = target.tile();
            let half = |v: u32| f32::from(u16::try_from(v).expect("on the map")) + 0.5;
            (half(x), half(y))
        };
        assert!(aim.0.is_finite() && aim.1.is_finite(), "a point");
        assert!(unit.goal.is_some(), "an attack goal's");
        Some(aim)
    }

    /// One tick of a flying airplane: its flight time counts down (`EEUCAirplane::UpdateUnit`
    /// 005fe6aa, in every action but Idle, and not while a cinematic plays, `DAT_00918ea0`), then along its waypoints while one is ahead
    /// (`crate::physics::World::fly_step`), reached already or not, else free flight: circling
    /// the held way in Circle, at its attack target, or straight on. Waiting for a landing it
    /// flies HoldingPattern's waypoints too, by the order it holds (the update does not choose
    /// it again there).
    pub(super) fn fly(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.flies(&unit), "only flying airplanes fly");
        let tick = self.step_milliseconds();
        let left = unit.flight_milliseconds.saturating_sub(tick);
        if !self.cinematic {
            self.unit_mut(index).flight_milliseconds = left;
        }
        let waiting = matches!(
            unit.action,
            flight::WAIT_FOR_LANDING_CLEARANCE | flight::CIRCLE_AIR_TRAFFIC_CONTROLLER
        );
        // Outside the circling states the order is chosen afresh, held back by the flight
        // time's seconds (`crate::flight_order`).
        if unit.action != flight::CIRCLE && !waiting {
            self.choose_flight_order(index, (unit.flight_milliseconds, left));
        }
        let unit = self.units()[crate::map::index(index)];
        if unit.held {
            // Boarded in this very turn it is off the map, and the update runs no physics there
            // (005fe6aa tests `+0x1c`): no stop, so it keeps the pitch rate it landed with.
            return;
        }
        match unit.physics {
            // SearchForSecondaryTarget and BoardTransport hold it where it is (physics action 6),
            // and one that comes out of Idle stands its first tick (3).
            Physics::Hold => return,
            Physics::Stand | Physics::Stop => {
                self.airplane_stop(index);
                return;
            }
            _ => {}
        }
        let turns = unit.physics == Physics::Turn;
        if unit.waypoints_left() > 0 && !turns {
            self.take_kept_orientation(index);
            // On a carrier's deck it first moves with the deck (`crate::behavior::carriers`).
            self.carry_on_deck(index);
            let arrived = self.fly_step(index);
            self.unit_mut(index).arrived = arrived;
            return;
        }
        match unit.physics {
            // TurnTowardTarget (physics action 1): [`World::turning_aim`].
            Physics::Turn => {
                let aim = self.turning_aim(&unit);
                self.turning_flight(index, aim);
            }
            _ => {
                self.free_flight(index);
                // The step ends in the arrival test with or without a waypoint (0054aa2b's and
                // 0054a5ae's slot 34), here measured from the origin: so it clears the flag but
                // in the map's corner. The point made for lies a tile or more ahead.
                let flown = self.units()[crate::map::index(index)];
                let class = self.class_of(&flown);
                let kinds = (self.is_air_animal(&flown), class.air_traffic_kind);
                let at = ((flown.x, flown.y), (0.0, 0.0));
                let arrived = super::air_animals::at_flight_waypoint(&flown, kinds, 1.0, at);
                self.unit_mut(index).arrived = arrived;
            }
        }
        let flown = self.units()[crate::map::index(index)];
        assert!(flown.alive, "flying kills nobody");
        assert!(flown.speed >= 0.0);
        assert!(flown.flight_milliseconds <= unit.flight_milliseconds, "it only counts down");
    }

    /// Answers a flight condition, or `None` when the id is not one or the unit is no airplane
    /// (`EEUCAirplane::EvaluateCondition` 005fe2d8).
    pub(super) fn flight_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        // Asked for every condition of every scripted unit: most are neither, and leave before
        // the unit is copied.
        let asked = &self.units()[crate::map::index(index)];
        let model = crate::physics::model(self.class_of(asked).unit_class);
        if model != Model::Airplane
            && !self.is_air_animal(asked)
            && !(FLIGHT_TIME_ALARM..=REQUEST_STILL_VALID).contains(&id)
        {
            return None;
        }
        let unit = *asked;
        // An air animal's are its own (`EEUCAirAnimal::EvaluateCondition` 005faefd).
        if self.is_air_animal(&unit) {
            return self.air_animal_condition(&unit, id);
        }
        let airplane = model == Model::Airplane;
        // UnitInWeaponRange (2013) of a bomber whose projectile is a bomb (unit class 11): in
        // range once it has dropped a round of its class's (`EEUCAirplane::EvaluateCondition`
        // 005fe2d8, `crate::ammunition`); with all its rounds, once the bomb would hit
        // (`crate::bombing`), the base test standing in without the models **[port]**.
        if airplane && id == crate::behavior::conditions::UNIT_IN_WEAPON_RANGE {
            let class = self.class_of(&unit);
            let shell = u16::try_from(class.projectile).ok().filter(|p| *p > 0);
            let shell = shell.and_then(|p| self.rules.classes.get(usize::from(p)));
            let bombs =
                shell.is_some_and(|s| s.present && s.unit_class == crate::ballistic::BOMB_KIND);
            let rounds = self.rules.classes[usize::from(unit.class)].ammunition;
            if bombs {
                let dropping = unit.ammunition < rounds;
                return if dropping { Some(true) } else { self.bomb_would_hit(&unit) };
            }
        }
        if let Some(holds) = self.elevation_condition(&unit, id).filter(|_| airplane) {
            return Some(holds);
        }
        let ours = (FLIGHT_TIME_ALARM..=REQUEST_STILL_VALID).contains(&id);
        if !ours || (!airplane && matches!(id, BOARDED_TRANSPORT | AIR_TRAFFIC_CONTROLLER_MOVED)) {
            return None;
        }
        let holds = match id {
            // No flight time left, and not exactly at its tile's lowest corner (005fe2d8).
            FLIGHT_TIME_ALARM => {
                let tile = self.region_tile(index);
                let tile = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
                self.map().lowest(tile.0, tile.1) != unit.z && unit.flight_milliseconds == 0
            }
            LANDING_CLEARANCE_GRANTED => unit.cleared,
            HOLDING_PATTERN_COMPUTED => true,
            AIRPORT_DESTROYED => self.own_airport(&unit).is_none(),
            // An attack goal whose target still has hit points.
            SECONDARY_TARGET_FOUND => {
                self.goal_target(&unit).and_then(|t| self.unit(t)).is_some_and(|t| t.hit_points > 0)
            }
            BOARDED_TRANSPORT => unit.held,
            // Either queue of its airport (`QueuePosition` 00543472 with 1, then 0).
            REQUEST_STILL_VALID => {
                self.queue_position(&unit, true).is_some()
                    || self.queue_position(&unit, false).is_some()
            }
            // A carrier moved under its landing airplane (`crate::behavior::carriers`).
            AIR_TRAFFIC_CONTROLLER_MOVED => self.carrier_moved(&unit),
            _ => false,
        };
        assert!(unit.alive, "the living are asked");
        assert!(!holds || id != FLIGHT_TIME_ALARM || unit.flight_milliseconds == 0);
        assert!(!holds || id != SECONDARY_TARGET_FOUND || unit.goal.is_some(), "an attack goal");
        Some(holds)
    }

    /// The flight actions' entries (`EEUCAirplane::EnterAction` 005fbba0); `None` when the
    /// action is not one of them.
    pub(super) fn flight_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        // An air animal's entries are its own (`EEUCAirAnimal::EnterAction` 005fa9f2).
        if self.is_air_animal(&self.units()[crate::map::index(index)]) {
            return self.air_animal_entry(index, entered);
        }
        let airplane = crate::physics::model(
            self.class_of(&self.units()[crate::map::index(index)]).unit_class,
        ) == Model::Airplane;
        if airplane && entered == action::INITIAL_ATTACK_STATE {
            self.raise_to_cruise(index);
        }
        // AttackEnemyUnit and FaceEnemyUnit steer toward (order 5, 005fc341) before the base
        // entry, so the way a circling airplane turned holds no longer.
        if airplane && matches!(entered, action::ATTACK_ENEMY_UNIT | action::FACE_ENEMY_UNIT) {
            self.unit_mut(index).bank = 0;
        }
        let next = match entered {
            // Fly and its kin (cases 0x3ea, 0x3ec, 0x3ee, 0x3f4, 0x3f6): steer toward, not
            // yet arrived.
            _ if FLY_LIKE.contains(&entered) => {
                // Brake on a carrier's deck (case 0x3f6, `FUN_005fcaa8`) first lays the run to
                // the deck's end.
                let plane = self.units()[crate::map::index(index)];
                if entered == flight::BRAKE && self.carrier_based(&plane) {
                    self.carrier_brake(index);
                }
                let unit = self.unit_mut(index);
                (unit.arrived, unit.bank) = (false, 0);
                // The roll `+0x220` cleared (005fbc4e on to 005fc2b5).
                self.clear_roll(index);
                None
            }
            // ContinueToTaxi off a carrier's deck (case 0x3eb): the climb off its bow, the
            // waypoint not popped (`crate::behavior::carriers`), and the roll cleared as Fly's.
            flight::CONTINUE_TO_TAXI if self.carrier_climb(index) => {
                self.clear_roll(index);
                None
            }
            // ContinueToFly and its kin: pop the reached waypoint, steering toward (order 5).
            // The arrival flag stays (005fbdac to 005fbdc2): the step after it clears it, but
            // where a Stop runs the entry before the turn, the turn still reads it.
            _ if CONTINUE_LIKE.contains(&entered) => {
                self.next_waypoint(index);
                self.unit_mut(index).bank = 0;
                None
            }
            // Circle (case 0x3f0) clears the roll first.
            flight::CIRCLE => {
                self.clear_roll(index);
                self.circle(index);
                None
            }
            flight::SEARCH_FOR_SECONDARY_TARGET => self.search_for_secondary_target(index),
            flight::TAKEOFF => {
                // Case 1000 steers toward (order 5) before it takes off.
                self.unit_mut(index).bank = 0;
                self.takeoff(index);
                // With an airport to fly from, the flight's animation (13).
                let flier = self.units()[crate::map::index(index)];
                if flier.alive && flier.airport.is_some() {
                    self.start_animation(index, crate::animation::WALK, false);
                }
                None
            }
            flight::REQUEST_LANDING => {
                self.request_landing(index);
                None
            }
            flight::HOLDING_PATTERN => {
                self.holding_pattern(index);
                // It takes no command from here until it has boarded (`+0x335`, 005fbed0).
                if self.units()[crate::map::index(index)].alive && airplane {
                    self.unit_mut(index).deaf = true;
                }
                None
            }
            // Case 0x3f1 keeps the order it has: HoldingPattern's draw, or toward (5) once
            // ContinueToWaitForLandingClearance has popped a waypoint; case 0x3fe turns right
            // (order 0).
            // Both clear the roll (005fc299 on to 005fc2b5).
            flight::WAIT_FOR_LANDING_CLEARANCE | flight::CIRCLE_AIR_TRAFFIC_CONTROLLER => {
                self.clear_roll(index);
                let unit = self.unit_mut(index);
                unit.arrived = false;
                if entered == flight::CIRCLE_AIR_TRAFFIC_CONTROLLER {
                    unit.bank = 1;
                }
                None
            }
            flight::LAND | flight::RECALCULATE_LANDING => {
                let unit = self.units()[crate::map::index(index)];
                if self.carrier_based(&unit) {
                    self.carrier_landing(index, entered == flight::LAND);
                } else {
                    self.land_at_airport(index);
                }
                // Cases 0x3f3 and 0x3fb then steer toward (order 5, 005fbba0).
                self.unit_mut(index).bank = 0;
                // The flight's animation (13), airport or not (cases 0x3f3, 0x3fb).
                self.start_animation(index, crate::animation::WALK, false);
                None
            }
            flight::EMERGENCY_TAKEOFF => self.emergency_takeoff(index),
            flight::BOARD_TRANSPORT => {
                self.board_airport(index);
                None
            }
            flight::KILL if airplane => {
                self.crash(index);
                None
            }
            // Case 0x1f56 of the base entry (0061ad41, `FUN_006220e8`, `super::valid_map`).
            flight::MOVE_TO_VALID_MAP_LOCATION => {
                self.move_to_valid_map_location(index);
                None
            }
            _ => return None,
        };
        assert!(next.is_none_or(|n| n != entered), "no entry re-enters itself");
        assert!(
            FLIGHT_ACTIONS.contains(&entered)
                || GROUNDED_ACTIONS.contains(&entered)
                || entered == flight::KILL
        );
        Some(next)
    }

    /// InitialAttackState's entry for an airplane (case 0x7e0), before the base's, which does
    /// nothing: a cruise altitude (`u+0x210`) below its class's flight height is raised to it.
    pub(crate) fn raise_to_cruise(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let height = self.class_of(&unit).flight.height;
        if unit.attitude.altitude < height {
            self.unit_mut(index).attitude.altitude = height;
        }
        assert!(height.is_finite(), "a flight height");
        assert!(self.units()[crate::map::index(index)].attitude.altitude >= height, "cruising");
    }

    /// Circle's entry (case 0x3f0): advance the goal queue unless an exploration heads it (a
    /// goal that comes up is activated, its action entered in here: 005fbcc1, 005eaf35, so the
    /// airplane goes on to it and only passes through Circle), forget the contact point, and
    /// toss the synchronized generator's coin for the way to turn: under a
    /// half, right (order 0), else left (order 1). Physics action 0 is written before the queue
    /// advances (005fbba0): an attack that comes up enters InitialAttackState, which writes
    /// none, so the airplane flies straight on for that tick and turns only from FaceEnemyUnit.
    fn circle(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let circling = self.unit_mut(index);
        (circling.arrived, circling.physics) = (false, Physics::Walk);
        if unit.goal.is_some() && !matches!(unit.goal.target, Target::Explore { .. }) {
            self.advance_and_activate(index);
        }
        let right = self.random_quotient() < 0.5f32;
        let unit = self.unit_mut(index);
        unit.contact = None;
        unit.bank = if right { 1 } else { 2 };
        assert!(unit.bank == 1 || unit.bank == 2, "a way to turn");
        assert!(!unit.arrived && unit.contact.is_none(), "circling from here");
        assert!(unit.queued.is_empty() || unit.goal.is_some(), "no goal waits behind no head");
        // The cruise altitude over itself, round the drawn way's circle (005fc0f8).
        let order = if right { Bank::Right } else { Bank::Left };
        let turns = self.class_of(&self.units()[crate::map::index(index)]).maximum_angular_velocity;
        if turns > 0.0 {
            self.circle_cruise(index, order);
        }
    }

    /// SearchForSecondaryTarget's entry (case 0x3f9): with an attack goal, look in a box round
    /// its target's tile (or the airplane's own, for a target off the map) for another enemy;
    /// a stance that engages retargets the goal onto it. Failing that, fly to where the target
    /// was (a move goal, PrepareToMove), or with no target on the map drop the goal. Physics
    /// action 6 is written first, so an attack that comes up holds through its own entry.
    fn search_for_secondary_target(&mut self, index: u32) -> Option<u16> {
        self.unit_mut(index).physics = Physics::Hold;
        let unit = self.units()[crate::map::index(index)];
        let Target::Unit { id, .. } = unit.goal.target else { return None };
        // The goal holds the unit itself, so one made anew or given away this tick is still
        // searched round, and flown to, as any dead one (005fbba0, case 0x3f9).
        let old = self.unit_or_replaced(id);
        if old.is_none() {
            // The target is gone for good: the queue advances, its next goal activated
            // (005fc0bf).
            self.advance_and_activate(index);
            return None;
        }
        let on_map = self.named_slot(id).filter(|_| old.is_some_and(|t| !t.held));
        let center = self.region_tile(on_map.unwrap_or(index));
        let small = |v: i32| u16::try_from(v).expect("a tile of the map");
        if let Some(found) = self.find_target(index, center, SEARCH_RANGES)
            && self.stance(&unit).engages
        {
            let (x, y) = self.region_tile(found);
            let id = self.units()[crate::map::index(found)].id;
            let target = Target::Unit { id, tile: (small(x), small(y)) };
            self.unit_mut(index).goal.target = target;
            return None;
        }
        if old.is_some_and(|t| !t.held) {
            // The move keeps the attack goal's player byte (`+0x1c`). Its point is the tile's
            // centre at the class's flight height (`+0x418`, the third argument 005fbba0 gives
            // 00614c86), not on the ground: the flight is cut with both ends' heights, so the
            // height moves every point between them.
            let (x, y) = (small(center.0), small(center.1));
            let height = self.class_of(&unit).flight.height;
            let point = Point::exact(f32::from(x) + 0.5, f32::from(y) + 0.5, height);
            let target = Target::Location { x, y, point, facing: Facing::NONE };
            let player = unit.goal.player;
            self.push_goal(index, super::Goal { target, player, attempts: 0 }, false);
            return Some(action::PREPARE_TO_MOVE);
        }
        self.advance_and_activate(index);
        let left = self.units()[crate::map::index(index)];
        assert!(left.queued.len() <= unit.queued.len(), "the queue moved up");
        assert!(left.goal.is_some() || left.queued.is_empty(), "none waits behind no head");
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::{Behaviors, Goal, Stance, airports};
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec;

    /// The game's Generic Air Attack and Generic Air Movement scripts, cut to the actions the
    /// port runs.
    const SCRIPT: &[u8] = b"
        Fly {
            EnemyUnitMoved true(CheckRange)
            allof(CanITargetEnemies,GoalIsNotPlayerInitiated,EnemyUnitSpotted) true(CheckRange)
            anyof(EnemyUnitDestroyed,CeaseFire) true(SearchForSecondaryTarget)
            allof(GoalIsUnit,UnitInWeaponRange) true(FaceEnemyUnit)
            FlightTimeAlarm true(RequestLanding)
            ArrivedAtMoveWaypoint true(ContinueToFly)
        }
        ContinueToFly {
            EnemyUnitMoved true(CheckRange)
            allof(GoalIsUnit,UnitInWeaponRange) true(FaceEnemyUnit)
            NextWaypointRetrieved true(Fly) false(Circle)
        }
        Circle {
            allof(CanITargetEnemies,EnemyUnitSpotted) true(CheckRange)
            FlightTimeAlarm true(RequestLanding)
        }
        CheckRange {
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap) true(ShouldIReturnToInitialContactLocation)
            allof(GoalIsUnit,UnitInWeaponRange) true(FaceEnemyUnit) false(ShouldIFollowEnemyUnit)
        }
        ShouldIFollowEnemyUnit {
            GoalIsPlayerInitiated true(FaceEnemyUnit)
            anyof(CanIPursuePastInitialContactLOS,EnemyInsideInitialContactLOS) true(FaceEnemyUnit) false(ShouldIReturnToInitialContactLocation)
        }
        ShouldIReturnToInitialContactLocation {
            allof(HasValidInitialContactLocation,ReturnsToInitialContactLocation,GoalIsNotPlayerInitiated) true(ReturnToInitialContactLocation) false(Circle)
        }
        ReturnToInitialContactLocation { AlwaysTrue true(PrepareToMove) }
        PrepareToMove {
            anyof(EnemyUnitDestroyed,CeaseFire) true(SearchForSecondaryTarget)
            allof(GoalIsUnit,UnitInWeaponRange) true(FaceEnemyUnit)
            MovePreparationComplete true(Fly)
        }
        FaceEnemyUnit {
            anyof(EnemyUnitDestroyed,UnitNotOnMap) true(SearchForSecondaryTarget)
            UnitInWeaponRange false(PrepareToMove)
            allof(Reloaded,EnemyUnitInsideFiringArch) true(AttackEnemyUnit)
        }
        AttackEnemyUnit {
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap) true(SearchForSecondaryTarget)
            AlwaysTrue true(WaitForReload)
        }
        WaitForReload { allof(GoalIsUnit,Reloaded) true(FaceEnemyUnit) }
        InitialAttackState { GoalIsUnit true(FaceEnemyUnit) }
        SearchForSecondaryTarget {
            allof(CanITargetEnemies,SecondaryTargetFound) true(FaceEnemyUnit) false(ShouldIReturnToInitialContactLocation)
        }
        Takeoff {
            AirportDestroyed true(Kill)
            MovePreparationComplete true(Taxi)
        }
        Taxi {
            AirportDestroyed true(Kill)
            ArrivedAtMoveWaypoint true(ContinueToTaxi)
        }
        ContinueToTaxi {
            AirportDestroyed true(Kill)
            WaypointInAir true(Fly)
            WaypointOnGround true(Taxi)
            NextWaypointRetrieved false(BoardTransport)
        }
        RequestLanding {
            AirportDestroyed true(EmergencyTakeoff)
            AlwaysTrue true(HoldingPattern)
        }
        HoldingPattern {
            AirportDestroyed true(EmergencyTakeoff)
            HoldingPatternComputed true(WaitForLandingClearance)
        }
        WaitForLandingClearance {
            AirportDestroyed true(EmergencyTakeoff)
            LandingClearanceGranted true(Land)
            ArrivedAtMoveWaypoint true(ContinueToWaitForLandingClearance)
            RequestStillValid false(RequestLanding)
        }
        ContinueToWaitForLandingClearance {
            NextWaypointRetrieved true(WaitForLandingClearance) false(CircleAirtrafficController)
        }
        CircleAirtrafficController {
            AirportDestroyed true(EmergencyTakeoff)
            AlwaysTrue true(WaitForLandingClearance)
        }
        Land { MovePreparationComplete true(Descend) }
        Descend {
            AirportDestroyed true(EmergencyTakeoff)
            ArrivedAtMoveWaypoint true(ContinueToDescend)
        }
        ContinueToDescend {
            AirportDestroyed true(EmergencyTakeoff)
            WaypointIsSameElevation true(Brake)
            anyof(WaypointIsHigherElevation,WaypointIsLowerElevation) true(Descend)
            NextWaypointRetrieved false(BoardTransport)
        }
        Brake {
            AirportDestroyed true(Kill)
            ArrivedAtMoveWaypoint true(ContinueToBrake)
        }
        ContinueToBrake {
            AirportDestroyed true(Kill)
            NextWaypointRetrieved true(Brake) false(BoardTransport)
        }
        BoardTransport {
            AirportDestroyed true(Kill)
            BoardedTransport true(Idle)
        }
        EmergencyTakeoff { AlwaysTrue true(RequestLanding) }
    ";

    /// Runs `body` with class 5 an airplane (unit class 3: half a tile a second, a turn of
    /// 1 rad/s, range 1.5, sight 4, a minute aloft, one population) following the script, and
    /// class 6 an airport (room for 15), between players 1 and 2 at war; the fighter (1), the
    /// citizen (2) and the town center (4) follow no script.
    pub(crate) fn with_airfield(body: impl FnOnce(&mut World<'_>)) {
        with_airfield_and(b"", body);
    }

    /// As [`with_airfield`], the airport following `airport_script` when it is not empty.
    pub(crate) fn with_airfield_and(airport_script: &[u8], body: impl FnOnce(&mut World<'_>)) {
        with_airfield_as((airport_script, 2), body);
    }

    /// As [`with_airfield_and`], the airport of unit class `unit_class`: 2, or a carrier's 21.
    pub(crate) fn with_airfield_as(
        (airport_script, unit_class): (&[u8], i32),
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
        assert!(super::super::scriptable(&table));
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0u16; 4]);
        let storage = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let (mut airport_actions, mut airport_transitions, mut airport_conditions) = (
            vec![tai::Action::default(); 16],
            vec![tai::Transition::default(); 32],
            vec![0u16; 64],
        );
        let airport_storage = tai::Storage {
            actions: &mut airport_actions,
            transitions: &mut airport_transitions,
            conditions: &mut airport_conditions,
        };
        let airport_table = tai::load(airport_script, &mut |_| None, airport_storage).unwrap();
        assert!(super::super::scriptable(&airport_table));
        let tables = [tai::load(b"", &mut |_| None, storage).unwrap(), table, airport_table];
        let stances = [Stance { moves_freely: true, engages: true, ..Stance::default() }];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut plane = fixture.classes[1];
        (plane.unit_class, plane.behavior_group, plane.can_fly) = (3, 1, true);
        (plane.maximum_velocity, plane.acceleration) = (0.5, 2.0);
        (plane.maximum_angular_velocity, plane.angular_acceleration) = (1.0, 4.0);
        (plane.range, plane.line_of_sight, plane.attack) = (1.5, 4.0, 10.0);
        (plane.hit_points, plane.scan_milliseconds) = (100, 500);
        (plane.flight_milliseconds, plane.population) = (60_000, 1);
        // The air traffic kind of every airplane and of the Airport (dbobjects 0x344).
        plane.air_traffic_kind = 1;
        plane.flight.height = 1.0;
        fixture.classes.push(plane);
        let mut airport = fixture.classes[4];
        (airport.airport, airport.transport_capacity, airport.tile_size) = (true, 15, 2);
        (airport.resource_type, airport.tech_id, airport.air_traffic_kind) = (0, 0, 1);
        if !airport_script.is_empty() {
            (airport.behavior_group, airport.unit_class) = (2, unit_class);
        }
        fixture.classes.push(airport);
        // Class 7 a bomber, whose projectile, class 8, is a bomb.
        let mut bomb = fixture.classes[1];
        (bomb.unit_class, bomb.attack) = (crate::ballistic::BOMB_KIND, 0.0);
        (bomb.acceleration, bomb.maximum_velocity) = (2.0, 2.0);
        plane.projectile = 8;
        fixture.classes.extend([plane, bomb]);
        let mut world = fixture.world(3);
        assert_eq!(world.kind(1, 6).transport_capacity, 15, "an airport's room");
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        body(&mut world);
    }

    /// An airplane of class 5 for player 1 placed at `(x, y)` and put in the air as
    /// `ResetToIdle` (005f0c73, a freeze's or the time warp's) puts one: placed, it is Idle, as
    /// `InitializeUnit` leaves it, and the reset enters Circle, unit class 3's idle.
    pub(crate) fn spawn_circling(world: &mut World<'_>, (x, y): (f32, f32)) -> u32 {
        let plane = world.spawn(1, 5, x, y, None).unwrap();
        let index = world.index_of(plane).unwrap();
        assert_eq!(world.unit(plane).unwrap().action, action::IDLE, "placed idle");
        // In the air: at its tile's lowest corner it would not count as flying (005fe2d8).
        world.unit_mut(index).z = 1.0;
        world.reset_to_idle(index);
        assert_eq!(world.unit(plane).unwrap().action, flight::CIRCLE, "reset to circling");
        plane
    }

    /// A new airplane is Idle (`EEUCAirplane`'s `InitializeUnit` 005fc706 calls
    /// `EEUnitClass::InitializeUnit` 0062113b, `SetAction(5000)`): it stays where it was put,
    /// its flight time untouched (`EEUCAirplane::UpdateUnit` 005fe6aa counts only outside
    /// Idle). Reset to idle (`ResetToIdle` 005f0c73), it circles: it turns one way, never stops,
    /// and stays on the map; its way is the synchronized generator's coin, so two worlds agree
    /// on it.
    #[test]
    fn a_new_airplane_idles_and_a_reset_one_circles() {
        with_airfield(|world| {
            let idle = world.spawn(1, 5, 3.5, 3.5, None).unwrap();
            let placed = *world.unit(idle).unwrap();
            assert_eq!(placed.action, action::IDLE, "placed idle");
            for _ in 0..20 {
                world.step();
            }
            let still = *world.unit(idle).unwrap();
            assert_eq!((still.action, still.x, still.y), (action::IDLE, placed.x, placed.y));
            assert_eq!(still.flight_milliseconds, placed.flight_milliseconds, "no time counted");
            let plane = spawn_circling(world, (6.5, 6.5));
            let unit = *world.unit(plane).unwrap();
            assert!(unit.bank == 1 || unit.bank == 2, "a way chosen");
            let mut moved = 0.0;
            for _ in 0..200 {
                let before = *world.unit(plane).unwrap();
                world.step();
                let after = *world.unit(plane).unwrap();
                let (dx, dy) = (after.x - before.x, after.y - before.y);
                moved += crate::scalar::sqrt(dx * dx + dy * dy);
                assert!(after.speed > 0.0, "it never stops");
                assert_eq!(after.action, flight::CIRCLE, "still circling");
                assert_eq!(after.yaw_rate.signum(), if unit.bank == 2 { 1.0 } else { -1.0 });
            }
            assert!(moved > 4.0, "ten seconds at nearly half a tile a second: {moved}");
        });
    }

    /// Ordered onto an enemy citizen, an airplane flies there, strikes it while flying on, and
    /// when it dies looks for another enemy near it: a second citizen nearby becomes its target.
    #[test]
    fn an_airplane_attacks_and_finds_a_second_target() {
        with_airfield(|world| {
            let plane = world.spawn(1, 5, 3.5, 6.5, None).unwrap();
            let first = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let second = world.spawn(2, 2, 8.5, 7.5, Some(10)).unwrap();
            let tick = world.tick();
            let action = Action::Attack { unit: plane, target: first };
            world.submit(Command { tick, player: 1, sequence: 0, action }).unwrap();
            let mut retargeted = false;
            for _ in 0..600 {
                world.step();
                let goal = world.unit(plane).unwrap().goal.target;
                retargeted |= matches!(goal, Target::Unit { id, .. } if id == second);
            }
            assert!(!world.unit(first).unwrap().alive, "the first target died");
            assert!(retargeted, "the second became the target");
            assert!(!world.unit(second).unwrap().alive, "and died too");
            assert!(world.unit(plane).unwrap().speed > 0.0, "still flying");
        });
    }

    /// An airplane turning toward its target goes on making for it once it is dead (0054ae53
    /// reads the goal's unit with no test of its life): the step over a dead target is the one
    /// over the same target alive, and not the straight one of a plane with no target.
    #[test]
    fn a_turning_airplane_makes_for_a_target_it_has_shot_down() {
        #[derive(PartialEq, Debug)]
        enum Aimed {
            Living,
            Dead,
            Nothing,
        }
        let flown = |aimed: Aimed| {
            let mut kept = (0, 0, 0);
            with_airfield(|world| {
                let plane = spawn_circling(world, (6.5, 6.5));
                let enemy = world.spawn(2, 2, 7.1, 8.3, None).unwrap();
                let [at, target] = [plane, enemy].map(|id| world.index_of(id).unwrap());
                world.unit_mut(target).alive = aimed != Aimed::Dead;
                let goal = Target::Unit { id: enemy, tile: (7, 8) };
                let unit = world.unit_mut(at);
                unit.goal.target = if aimed == Aimed::Nothing { Target::None } else { goal };
                (unit.physics, unit.attitude.altitude) = (Physics::Turn, 1.4);
                let unit = *world.unit(plane).unwrap();
                let aim = world.turning_aim(&unit);
                assert_eq!(aim, (aimed != Aimed::Nothing).then_some((7.1, 8.3)));
                world.turning_flight(at, aim);
                let unit = world.unit(plane).unwrap();
                kept = (unit.yaw.to_bits(), unit.attitude.pitch.to_bits(), unit.x.to_bits());
            });
            kept
        };
        assert_eq!(flown(Aimed::Dead), flown(Aimed::Living), "the wreck is made for");
        assert_ne!(flown(Aimed::Dead), flown(Aimed::Nothing), "not the way ahead");
    }

    /// An airplane turning toward a target replaced this tick makes for where the old one stood:
    /// the goal's pointer is to that one until the tick's end (0054af4b reads its place).
    #[test]
    fn a_turning_airplane_makes_for_a_target_replaced_this_tick() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let old = world.spawn(2, 2, 7.1, 8.3, None).unwrap();
            world.step();
            let at = world.index_of(plane).unwrap();
            world.unit_mut(at).goal.target = Target::Unit { id: old, tile: (7, 8) };
            let stood = world.unit(old).map(|u| (u.x, u.y));
            world.added.ticking = true;
            world.convert_units(2, 2, 1);
            assert!(world.unit(old).is_none(), "rebuilt under a new id");
            let unit = *world.unit(plane).unwrap();
            assert_eq!(world.turning_aim(&unit), stood, "where the old one stood");
        });
    }

    /// Sent to a point, an airplane flies its straight line there and circles; its goal is
    /// dropped on entering Circle. (Its first waypoint lies on its right turning circle, so it
    /// turns away and loops once at its full rate, held only on the side it turns to.)
    #[test]
    fn an_airplane_flies_to_a_point_and_circles() {
        with_airfield(|world| {
            let plane = world.spawn(1, 5, 3.5, 7.5, None).unwrap();
            world.order_move(1, plane, (10, 7));
            let mut reached = false;
            for _ in 0..400 {
                world.step();
                reached |= world.unit(plane).unwrap().tile() == (10, 7);
            }
            let unit = *world.unit(plane).unwrap();
            assert!(reached, "it got there");
            // PrepareToMove started the flight's animation (13), which Circle keeps.
            assert_eq!(unit.animation, crate::animation::WALK, "flying");
            assert_eq!((unit.action, unit.goal), (flight::CIRCLE, Goal::default()));
        });
    }

    /// An airplane with a second goal queued goes on to it: Circle's entry advances the queue
    /// (005fbcc1), which activates the goal that comes up (`EEUGLocation::Activate` 0061529e
    /// enters PrepareToMove), and still makes its one draw for the way to turn.
    #[test]
    fn an_airplane_goes_on_to_its_queued_goal() {
        with_airfield(|world| {
            let plane = world.spawn(1, 5, 3.5, 7.5, None).unwrap();
            world.order_move(1, plane, (8, 7));
            let index = world.index_of(plane).unwrap();
            let next = Goal { target: Target::location(4, 11), player: true, attempts: 0 };
            world.goal_push_back(index, next, None);
            let mut expected = crate::random::Random::with_state(world.random_state());
            let _ = expected.quotient();
            world.enter(index, flight::CIRCLE);
            let unit = *world.unit(plane).unwrap();
            assert_eq!(world.random_state(), expected.state(), "the coin alone");
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "straight on");
            assert_eq!(unit.goal.target, next.target, "to the second");
            let near = |(x, y): (u32, u32)| x.abs_diff(4) <= 1 && y.abs_diff(11) <= 1;
            let reached = until(world, 600, |w| near(w.unit(plane).unwrap().tile()));
            assert!(reached, "it got there");
        });
    }

    /// Circle writes physics action 0, and SearchForSecondaryTarget 6, before the queue
    /// advances (005fbba0, cases 0x3f0 and 0x3f9): an attack that comes up enters
    /// InitialAttackState, which writes none, so the airplane that was turning flies straight
    /// on, or holds, for that tick (NeoEE's fighter 07000975 of late game 1305, tick 17,762).
    #[test]
    fn an_attack_that_comes_up_keeps_the_physics_of_the_entry_it_came_up_in() {
        for (entered, kept) in
            [(flight::CIRCLE, Physics::Walk), (flight::SEARCH_FOR_SECONDARY_TARGET, Physics::Hold)]
        {
            with_airfield(|world| {
                let plane = spawn_circling(world, (6.5, 6.5));
                let enemy = world.spawn(2, 2, 9.1, 8.3, None).unwrap();
                let index = world.index_of(plane).unwrap();
                let attack = |id: u32| {
                    let target = Target::Unit { id, tile: (9, 8) };
                    Goal { target, player: false, attempts: 0 }
                };
                // The head's target is gone from the world.
                world.unit_mut(index).goal = attack(enemy + 1000);
                world.goal_push_back(index, attack(enemy), None);
                world.unit_mut(index).physics = Physics::Turn;
                world.enter(index, entered);
                let unit = *world.unit(plane).unwrap();
                assert_eq!(unit.action, action::INITIAL_ATTACK_STATE, "{entered}: come up");
                assert_eq!(unit.goal.target, attack(enemy).target);
                assert_eq!(unit.physics, kept, "{entered}");
            });
        }
    }

    /// An airplane's own entries (`EEUCAirplane::EnterAction` 005fbba0): FaceEnemyUnit and
    /// AttackEnemyUnit steer toward (005fc341), whichever way it circled; CheckRange records
    /// the whole place it was at, with the yaw 0 (005fc3ef), which a save keeps, and
    /// ReturnToInitialContactLocation's goal leads back to that height (0061af9d).
    #[test]
    fn an_airplane_fights_by_its_own_entries() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            for entered in [action::FACE_ENEMY_UNIT, action::ATTACK_ENEMY_UNIT] {
                world.unit_mut(index).bank = 2;
                let _ = world.flight_entry(index, entered);
                assert_eq!(world.unit(plane).unwrap().bank, 0, "{entered}: toward");
            }
            let flier = world.unit_mut(index);
            (flier.contact, flier.yaw, flier.z) = (None, 1.0, 2.5);
            world.enter(index, action::CHECK_RANGE);
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.contact, Some((unit.x, unit.y)));
            assert_eq!((unit.contact_yaw, unit.contact_height), (0.0, 2.5));
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(world, &mut bytes).unwrap() as usize;
            with_airfield(|loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(loaded.unit(plane).unwrap().contact_height, 2.5, "saved");
            });
            world.enter(index, action::RETURN_TO_CONTACT);
            let back = world.unit(plane).unwrap().goal.target;
            let Target::Location { point, .. } = back else { panic!("{back:?}") };
            assert_eq!(point.height(), Some(2.5), "where it was");
        });
    }

    /// A circling airplane saved and loaded into a fresh world keeps its way and checksum.
    #[test]
    fn circling_survives_a_save() {
        with_airfield(|played| {
            let plane = spawn_circling(played, (6.5, 6.5));
            for _ in 0..30 {
                played.step();
            }
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            with_airfield(|loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(loaded.unit(plane).unwrap().bank, played.unit(plane).unwrap().bank);
                for _ in 0..60 {
                    crate::digest::assert_alike(loaded, played);
                    played.step();
                    loaded.step();
                }
            });
        });
    }

    /// Steps `world` until `done` holds of it, at most `ticks` times; whether it did.
    pub(crate) fn until(
        world: &mut World<'_>,
        ticks: u32,
        done: impl Fn(&World<'_>) -> bool,
    ) -> bool {
        for _ in 0..ticks {
            if done(world) {
                return true;
            }
            world.step();
        }
        done(world)
    }

    /// An airplane given two seconds of flight time beside its player's airport: the time
    /// counts down by the tick, runs out, and the airplane asks to land, circles, is cleared,
    /// comes down the runway and is held inside, out of every queue.
    pub(crate) fn land_one(world: &mut World<'_>) -> (u32, u32) {
        let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
        let plane = spawn_circling(world, (6.5, 6.5));
        let index = world.index_of(plane).unwrap();
        world.unit_mut(index).flight_milliseconds = 2_000;
        world.cinematic = true;
        world.step();
        assert_eq!(world.unit(plane).unwrap().flight_milliseconds, 2_000, "a cinematic holds it");
        world.cinematic = false;
        world.step();
        assert_eq!(world.unit(plane).unwrap().flight_milliseconds, 1_950, "one tick less");
        let asked = until(world, 60, |w| w.traffic_of(plane) == airports::traffic::LANDING);
        assert!(asked, "it asked to land when its time ran out");
        assert_eq!(world.unit(plane).unwrap().airport, Some(airport), "at its airport");
        let landed = until(world, 3_000, |w| w.unit(plane).unwrap().held);
        let unit = *world.unit(plane).unwrap();
        assert!(landed && unit.alive, "it landed: {unit:?}");
        assert_eq!(unit.ferry, crate::transport::Ferry::Carried { transport: airport });
        assert_eq!(world.traffic_of(plane), 0, "out of every queue");
        assert_eq!((unit.cleared, unit.action), (false, action::IDLE));
        assert_eq!(world.room(world.index_of(airport).unwrap()), 14, "it takes its room");
        (plane, airport)
    }

    /// Landing (Land, 0x3f3) starts the flight's animation (13), and the landed airplane idles.
    #[test]
    fn an_airplane_out_of_flight_time_lands_at_its_airport() {
        with_airfield(|world| {
            world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 50;
            assert!(until(world, 600, |w| w.unit(plane).unwrap().action == flight::LAND));
            assert_eq!(world.unit(plane).unwrap().animation, crate::animation::WALK, "13");
        });
        with_airfield(|world| {
            land_one(world);
        });
    }

    /// A landing's goal is the airport's own point (005fd664), a corner of its tile for an
    /// airport of an even side: NeoEE's was (44.0, 94.0) for an airport there, and its airplane
    /// (object 72), 0.44 tiles before it with no waypoint left, kept order 5 and flew straight.
    /// Aimed at the tile's centre (44.5, 94.5), beside it, the airplane turned away.
    #[test]
    fn a_landing_leads_to_the_airport_s_own_point() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.0, 3.0, None).unwrap();
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 50;
            assert!(until(world, 600, |w| w.unit(plane).unwrap().action == flight::LAND));
            let host = *world.unit(airport).unwrap();
            assert_eq!((host.x, host.y), (5.0, 3.0), "it stands on a corner");
            let unit = *world.unit(plane).unwrap();
            let Target::Location { point, .. } = unit.goal.target else {
                panic!("{:?}", unit.goal.target)
            };
            let lowest = world.map().lowest(5, 3);
            assert_eq!(point, Point::exact(5.0, 3.0, lowest), "its own point");
            let step = world.units()[crate::map::index(index)];
            assert_eq!(world.destination_point(&step, (5, 3)).0, (5.0, 3.0), "what it steers by");
        });
    }

    /// From HoldingPattern until it is inside its airport an airplane takes no command
    /// (`+0x335`, 005fbed0 and 005fbd58).
    #[test]
    fn a_landing_airplane_takes_no_command_until_it_is_inside() {
        with_airfield(|world| {
            world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            assert!(world.commanded(index), "in the air");
            world.unit_mut(index).flight_milliseconds = 50;
            assert!(until(world, 600, |w| w.unit(plane).unwrap().action == flight::LAND));
            assert!(world.unit(plane).unwrap().deaf && !world.commanded(index), "landing");
            assert!(until(world, 3_000, |w| w.unit(plane).unwrap().held));
            assert!(!world.unit(plane).unwrap().deaf && world.commanded(index), "inside");
        });
    }

    /// A bomb is let go at the same places over a target that died earlier in the tick as over a
    /// living one (005fc749 asks no life of the goal's unit).
    #[test]
    fn a_bomb_is_let_go_over_a_target_that_just_died() {
        with_airfield(|world| {
            let table = crate::models::Table::new(&[], &[], &[]);
            world.set_models(std::boxed::Box::leak(std::boxed::Box::new(table)));
            let plane = spawn_circling(world, (3.5, 6.5));
            let index = world.index_of(plane).unwrap();
            let target = world.spawn(2, 2, 6.5, 6.5, None).unwrap();
            let unit = world.unit_mut(index);
            unit.class = 7;
            unit.goal =
                Goal { target: Target::Unit { id: target, tile: (6, 6) }, ..Goal::default() };
            let answers = |world: &World<'_>| {
                let unit = *world.unit(plane).unwrap();
                (0..60u8)
                    .map(|step| {
                        let y = 3.5 + f32::from(step) * 0.1;
                        let over = Unit { x: 6.5, y, z: 1.0, yaw: 0.0, ..unit };
                        world.bomb_would_hit(&over).expect("with the models")
                    })
                    .collect::<vec::Vec<_>>()
            };
            let living = answers(world);
            assert!(living.contains(&true) && living.contains(&false), "somewhere on the way");
            let at = world.index_of(target).unwrap();
            world.unit_mut(at).hit_points = 0;
            world.kill(at);
            assert!(!world.units()[crate::map::index(at)].alive, "a body");
            assert_eq!(answers(world), living, "the same places");
        });
    }

    /// A bomber that starts its attack takes no command and bombs the place its target stood on
    /// (005fc2cf..005fc33c): its goal no longer names the unit. It listens again when it runs
    /// from an attacker with flight time left (005fc385). A fighter does neither.
    #[test]
    fn a_bomber_settles_on_the_place_its_target_stood_on() {
        with_airfield(|world| {
            let target = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
            for (class, bombs) in [(5, false), (7, true)] {
                let plane = world.spawn(1, class, 3.5, 6.5, None).unwrap();
                let index = world.index_of(plane).unwrap();
                let action = Action::Attack { unit: plane, target };
                world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
                world.enter(index, action::ATTACK_ENEMY_UNIT);
                let unit = *world.unit(plane).unwrap();
                assert_eq!((world.drops_bombs(index), unit.deaf), (bombs, bombs), "{class}");
                let place = matches!(unit.goal.target, Target::Ground { x: 8, y: 6, .. });
                assert_eq!(place, bombs, "{:?}", unit.goal.target);
                world.unit_mut(index).flight_milliseconds = 1_000;
                world.enter(index, action::RUN_FROM_ATTACKER);
                assert!(!world.unit(plane).unwrap().deaf, "it listens again");
            }
        });
    }

    /// Waiting for its clearance, an airplane flies the waypoints HoldingPattern laid to its
    /// airport (0054aa2b asks nothing of the action) instead of circling where it asked, and
    /// pops each in ContinueToWaitForLandingClearance (1020) and waits again; with none left it
    /// turns right there (CircleAirtrafficController, 1022) and keeps that order as it waits on
    /// (case 0x3f1). The states are entered by hand, since the control clears a landing at its
    /// next update.
    #[test]
    fn a_waiting_airplane_flies_to_its_airport() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = spawn_circling(world, (6.5, 10.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).airport = Some(airport);
            world.enter(index, flight::HOLDING_PATTERN);
            world.enter(index, flight::WAIT_FOR_LANDING_CLEARANCE);
            let laid = world.unit(plane).unwrap().waypoints_left();
            assert!(laid > 1, "a flight to the airport: {laid}");
            let mut popped = 0;
            for _ in 0..3_000 {
                world.fly(index);
                if !world.unit(plane).unwrap().arrived {
                    continue;
                }
                world.enter(index, flight::CONTINUE_TO_WAIT_FOR_LANDING_CLEARANCE);
                popped += 1;
                if world.unit(plane).unwrap().waypoints_left() == 0 {
                    break;
                }
                world.enter(index, flight::WAIT_FOR_LANDING_CLEARANCE);
            }
            let unit = *world.unit(plane).unwrap();
            assert_eq!((popped, unit.waypoints_left()), (laid, 0), "every one reached: {unit:?}");
            assert!(unit.y < 6.0, "at its airport: {unit:?}");
            world.enter(index, flight::CIRCLE_AIR_TRAFFIC_CONTROLLER);
            world.enter(index, flight::WAIT_FOR_LANDING_CLEARANCE);
            assert_eq!(world.unit(plane).unwrap().bank, 1, "turning right there");
        });
    }

    /// Out of flight time with no airport of its player's, an airplane crashes; an enemy's
    /// airport is no help.
    #[test]
    fn with_no_airport_an_airplane_crashes() {
        with_airfield(|world| {
            world.spawn(2, 6, 5.5, 2.5, None).unwrap();
            let plane = spawn_circling(world, (2.5, 8.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 100;
            assert!(until(world, 20, |w| !w.unit(plane).unwrap().alive), "it crashed");
        });
    }

    /// The mixed game 5063 at tick 9,657: an airplane its own actions crash (case 0x3fd,
    /// `Kill`) takes the crash's first step in that same turn, since `TickUnit_00547e0e` runs
    /// the class's update (slot 45, 005fe6aa) after the transitions whatever they did. It ends
    /// the tick a step from where it flew, no longer where it was refused.
    #[test]
    fn an_airplane_that_crashes_itself_flies_on_that_tick() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (5.5, 5.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 100;
            let mut before = *world.unit(plane).unwrap();
            for _ in 0..20 {
                world.step();
                if !world.unit(plane).unwrap().alive {
                    break;
                }
                before = *world.unit(plane).unwrap();
            }
            let after = *world.unit(plane).unwrap();
            assert_eq!((after.alive, after.action), (false, crate::death::DYING), "it crashed");
            assert!(before.speed > 0.0, "it was flying");
            assert_ne!((after.x, after.y), (before.x, before.y), "a step on in its last turn");
            let step = (after.x - before.x).hypot(after.y - before.y);
            let longest = after.speed * world.time_step().seconds;
            assert!(step <= longest * 1.001, "one step, not two: {step} of {longest}");
        });
    }

    /// With its target dead and nothing else to strike (case 0x3f9), an airplane flies on to
    /// where the target stands, at its own flight height, the new goal keeping the attack
    /// goal's player byte.
    #[test]
    fn a_spent_attack_becomes_a_move_of_the_same_kind() {
        for player in [true, false] {
            with_airfield(|world| {
                let plane = spawn_circling(world, (6.5, 6.5));
                let enemy = world.spawn(2, 5, 3.5, 8.5, None).unwrap();
                let at = world.index_of(enemy).unwrap();
                world.unit_mut(at).hit_points = 0;
                world.unit_mut(at).alive = false;
                let index = world.index_of(plane).unwrap();
                let target = Target::Unit { id: enemy, tile: (3, 8) };
                world.unit_mut(index).goal = Goal { target, player, attempts: 0 };
                let next = world.search_for_secondary_target(index);
                assert_eq!(next, Some(action::PREPARE_TO_MOVE), "it flies on");
                let goal = world.unit(plane).unwrap().goal;
                assert!(matches!(goal.target, Target::Location { x: 3, y: 8, .. }), "{goal:?}");
                assert_eq!(goal.player, player, "the attack goal's own byte");
                let unit = *world.unit(plane).unwrap();
                let height = world.class_of(&unit).flight.height;
                assert!(height > 0.0, "it flies above the ground");
                let Target::Location { point, .. } = goal.target else { panic!("a move") };
                assert_eq!(point, Point::exact(3.5, 8.5, height), "at its flight height");
            });
        }
    }

    /// A target given away is a dead one to the airplane attacking it until the tick's end: it
    /// flies on to where that stands, its attack goal gone only behind the move.
    #[test]
    fn an_airplane_flies_to_a_target_given_away_in_the_tick() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let enemy = world.spawn(2, 2, 3.5, 8.5, None).unwrap();
            let [index, at] = [plane, enemy].map(|id| world.index_of(id).unwrap());
            let target = Target::Unit { id: enemy, tile: (3, 8) };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.added.ticking = true;
            world.set_owner(at, 1);
            assert!(world.index_of(enemy).is_none(), "under a new id");
            let next = world.search_for_secondary_target(index);
            assert_eq!(next, Some(action::PREPARE_TO_MOVE), "it flies on");
            let goal = world.unit(plane).unwrap().goal;
            assert!(matches!(goal.target, Target::Location { x: 3, y: 8, .. }), "{goal:?}");
        });
    }

    /// An airplane inside a base a priest converts is made anew inside the new one, circling
    /// (`ChangeUnitOwner_00638670`'s 0x3f0): its holder takes it off the map again
    /// (`TakeUnitOffMap_005ef8a8`), which changes the action of one with a goal alone, and it
    /// runs no script there. NeoEE's fighter 01000023, in battle 1 of carriers and priests.
    #[test]
    fn an_airplane_in_a_converted_base_circles_inside() {
        with_airfield(|world| {
            let (plane, airport) = land_one(world);
            let inside = *world.unit(plane).unwrap();
            assert!(inside.held && inside.action == action::IDLE, "landed");
            let [at, base] = [plane, airport].map(|id| world.index_of(id).unwrap());
            let new = world.convert(base, 2).unwrap();
            let plane = world.units()[crate::map::index(at)];
            assert_eq!((plane.owner, plane.held), (2, true), "the new owner's, inside");
            assert_eq!(plane.ferry, crate::transport::Ferry::Carried { transport: new });
            assert_eq!(plane.action, flight::CIRCLE, "circling there");
        });
    }

    /// Scrambled from its airport, a landed airplane takes off along the runway with its
    /// flight time full again and circles over the airport; the command's checksum and the
    /// world's agree after a save in the middle of the takeoff.
    #[test]
    fn a_scrambled_airplane_takes_off_refuelled() {
        with_airfield(|played| {
            let (plane, airport) = land_one(played);
            let tile = played.unit(airport).unwrap().tile();
            let tile = crate::physics::waypoint(tile);
            let tick = played.tick();
            let action = Action::Scramble { unit: plane, tile };
            played.submit(Command { tick, player: 1, sequence: 0, action }).unwrap();
            played.step();
            played.step();
            let unit = *played.unit(plane).unwrap();
            assert!(!unit.held, "out on the runway");
            assert!(unit.flight_milliseconds > 59_000, "refuelled: {}", unit.flight_milliseconds);
            assert_eq!(
                played.traffic_of(plane),
                airports::traffic::TAKEOFF,
                "in the takeoff queue"
            );
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            with_airfield(|loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                for _ in 0..600 {
                    crate::digest::assert_alike(loaded, played);
                    played.step();
                    loaded.step();
                }
            });
            let circling = until(played, 600, |w| w.unit(plane).unwrap().action == flight::CIRCLE);
            let unit = *played.unit(plane).unwrap();
            assert!(unit.alive && !unit.held, "flying");
            assert_eq!(played.traffic_of(plane), 0, "off the runway, out of the queue");
            assert!(circling, "circling over its airport, where it was sent");
        });
    }

    /// An airport's command for all its airplanes (15) launches the one it holds at the point
    /// given; cleared, the airport launches nothing more.
    #[test]
    fn an_airport_command_launches_its_airplanes() {
        with_airfield(|world| {
            let (plane, airport) = land_one(world);
            let order = |world: &mut World<'_>, action| {
                let tick = world.tick();
                world.submit(Command { tick, player: 1, sequence: 0, action }).unwrap();
                world.step();
            };
            order(world, Action::ClearAirport { airport });
            let action = Action::AirportCommand {
                airport,
                command: 15,
                tile: (7, 7),
                target: None,
                append: false,
            };
            order(world, action);
            // The command's tick asks for the takeoff; the next clears and launches it.
            let unit = *world.unit(plane).unwrap();
            assert!(
                unit.held && world.traffic_of(plane) == airports::traffic::TAKEOFF,
                "waits inside"
            );
            assert!(!unit.cleared, "not yet cleared");
            world.step();
            assert!(!world.unit(plane).unwrap().held, "launched");
            let there = until(world, 600, |w| w.unit(plane).unwrap().tile() == (7, 7));
            assert!(there, "it flew to the point");
            order(world, Action::ClearAirport { airport });
            let host = *world.unit(airport).unwrap();
            assert!(host.sorties.iter().all(|s| *s == Goal::default()), "no commands left");
        });
    }
}
