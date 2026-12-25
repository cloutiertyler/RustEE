//! The air animals' own class slots (`EEUCAirAnimal`, unit class 28: the Eagle, `Eagle.tai`;
//! `notes/movement.md` 3's air animals): their entries (`EnterAction` 005fa9f2), conditions
//! (`EvaluateCondition` 005faefd) and waypoint arrival (`IsAtWaypoint` 005fae5a), with the
//! airplane's arrival (`EEUCAirplane::IsAtWaypoint` 005fd338) beside it.
//!
//! A bird's entries are the airplane's flight entries without an airport or a carrier: Takeoff
//! lays the run straight ahead (`LayTakeoffRun_005fa38d`) and fills the flight time whatever
//! happens; Land and RecalculateLanding lay no glide, only fly on; Circle keeps its contact
//! point. Every other flight action (RequestLanding, HoldingPattern, BoardTransport and the
//! rest) is the base class's (`EnterAction` 0061ad41), which has no case for them. Its
//! elevation conditions compare heights, as the airplane's do in the original.

use super::Target;
use super::aircraft::flight;
use crate::physics::{AIR_ANIMAL, Bank};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

// Condition ids (`FUN_00617cfc`) the air animal answers itself (005faefd).
const WAYPOINT_ON_GROUND: u16 = 9008;
const WAYPOINT_IN_AIR: u16 = 9009;
const WAYPOINT_IS_HIGHER_ELEVATION: u16 = 9010;
const WAYPOINT_IS_SAME_ELEVATION: u16 = 9011;
const WAYPOINT_IS_LOWER_ELEVATION: u16 = 9012;
/// The airplane's conditions (`EEUCAirplane::EvaluateCondition` 005fe2d8), FlightTimeAlarm to
/// RequestStillValid: the air animal's switch has no case for them, nor has the base's.
const AIRPLANE_CONDITIONS: core::ops::RangeInclusive<u16> = 1000..=1008;

/// The air traffic kind whose classes skip the Brake test (`class+0x28`, carriers' airplanes).
const CARRIER_KIND: i32 = 2;
/// A waypoint is reached within half a tile measured flat: the squared distance
/// (`DAT_00825450`).
const ARRIVAL_SQUARED: f64 = 0.25;
/// The airplane's braking distance on its last waypoint (`DAT_00825508`).
const BRAKE_DISTANCE: f32 = 0.05;

const _: () = assert!(ARRIVAL_SQUARED > 0.0 && BRAKE_DISTANCE > 0.0);
const _: () = assert!(WAYPOINT_ON_GROUND + 4 == WAYPOINT_IS_LOWER_ELEVATION, "one run of ids");

/// `IsAtWaypoint` of the airplane (005fd338) and the air animal (005fae5a), class slot 34,
/// which the flight step's end stores in `u+0x33f`: braking (Brake, 0x3f6) with at most one
/// waypoint left, a class not of air traffic kind 2 has arrived when the distance the step
/// stored (`distance`, 0 once within 0.05) is at most 0.05 for an airplane, exactly 0 for an
/// air animal; otherwise when the flat squared distance from its point (`at`, after the step)
/// to the waypoint's (`GE3DPoint::DistanceToSquared` 10001dac with both heights 0, on the
/// stack, unrounded) is at most 0.25. With no waypoint `GetTopWaypoint_005ec69d` leaves the
/// point at the map's origin, (0, 0), and the caller gives that.
pub(crate) fn at_flight_waypoint(
    unit: &Unit,
    (air_animal, kind): (bool, i32),
    distance: f32,
    (at, waypoint): ((f32, f32), (f32, f32)),
) -> bool {
    assert!(distance >= 0.0, "a distance");
    assert!(unit.waypoints_left() > 0 || waypoint == (0.0, 0.0), "a waypoint, or the origin");
    let braking = unit.action == flight::BRAKE && unit.waypoints_left() < 2 && kind != CARRIER_KIND;
    if braking {
        return if air_animal { distance == 0.0 } else { distance <= BRAKE_DISTANCE };
    }
    let (dx, dy) = (X87::load(waypoint.0) - at.0, X87::load(waypoint.1) - at.1);
    let flat = X87::load(0.0) * 0.0 + dy * dy + dx * dx;
    assert!(flat.double() >= 0.0, "a square");
    flat.double() <= ARRIVAL_SQUARED
}

impl World<'_> {
    /// Whether unit `unit` is an air animal (unit class 28).
    pub(crate) fn is_air_animal(&self, unit: &Unit) -> bool {
        self.class_of(unit).unit_class == AIR_ANIMAL
    }

    /// `EEUCAirAnimal::EnterAction` (005fa9f2) for the flight actions: `None` for an action
    /// it hands to the base class's entry (0061ad41). Dying (6000) and PrepareToMove (8000)
    /// are run where every flier's are (`crate::airplane_crash`, `World::prepare_to_move`).
    pub(super) fn air_animal_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.is_air_animal(&unit), "air animals only");
        match entered {
            // Case 1000: steer toward (order 5), lay the run ahead, fill the flight time
            // (`u+0x28c` from stats `+0x130`) and the rounds (`u+0x2e4` from class `+0x5a0`).
            flight::TAKEOFF => {
                self.unit_mut(index).bank = 0;
                self.takeoff_ahead(index);
                let full = self.kind(unit.owner, unit.class).flight_milliseconds;
                self.unit_mut(index).flight_milliseconds = full;
                self.fill_ammunition(index);
                self.fly_on(index);
            }
            // Cases 0x3ea, 0x3ec, 0x3ee, 0x3f4 and 0x3f6: physics action 0, order 5, not yet
            // arrived, and the roll `u+0x220` cleared. Nothing reads a bird's roll before Dying
            // sets it (`crate::airplane_crash`), but the saved game writes it: the word the port
            // keeps as the bob phase `Reset` drew into it.
            flight::TAXI | flight::CLIMB | flight::FLY | flight::DESCEND | flight::BRAKE => {
                let bird = self.unit_mut(index);
                (bird.arrived, bird.bank) = (false, 0);
                self.clear_roll(index);
            }
            // Cases 0x3eb, 0x3ed, 0x3ef, 0x3f5, 0x3f7 and 0x3fc: order 5, the waypoint reached
            // popped (`FUN_005edcf4`), the arrival flag left as it is (005fab4c to 005fab62).
            flight::CONTINUE_TO_TAXI
            | flight::CONTINUE_TO_CLIMB
            | flight::CONTINUE_TO_FLY
            | flight::CONTINUE_TO_DESCEND
            | flight::CONTINUE_TO_BRAKE
            | flight::CONTINUE_TO_WAIT_FOR_LANDING_CLEARANCE => {
                self.next_waypoint(index);
                self.unit_mut(index).bank = 0;
            }
            // Case 0x3f0 clears the roll too.
            flight::CIRCLE => {
                self.clear_roll(index);
                self.air_animal_circle(index);
            }
            // Cases 0x3f3 and 0x3fb: physics action 0, order 5, then as Takeoff ends.
            flight::LAND | flight::RECALCULATE_LANDING => {
                self.unit_mut(index).bank = 0;
                self.fly_on(index);
            }
            _ => return None,
        }
        let after = self.units()[crate::map::index(index)];
        // A goal that comes up in Circle enters its own action there.
        assert!(after.action == entered || entered == flight::CIRCLE, "no switch");
        assert!(after.bank <= 2, "a way to turn");
        Some(None)
    }

    /// The roll `u+0x220` an airplane's or an air animal's flight entries clear (005fbba0 and
    /// 005fa9f2 at their stores of 0): the word the port keeps as `Attitude::bob_phase`, which
    /// only a ship's and a helicopter's motion read. Any other flier's entries are not these.
    pub(crate) fn clear_roll(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let kind = crate::physics::model(self.class_of(&unit).unit_class);
        if kind != crate::physics::Model::Airplane && !self.is_air_animal(&unit) {
            return;
        }
        assert!(kind != crate::physics::Model::Naval, "a ship's word is its bob");
        self.unit_mut(index).attitude.bob_phase = 0.0;
        assert_eq!(self.units()[crate::map::index(index)].attitude.bob_phase, 0.0, "cleared");
    }

    /// The end the air animal's Takeoff, Land and RecalculateLanding share (005fabd1): the
    /// flight's animation (13), then, with a waypoint ahead, the cruise altitude toward it by
    /// class slot 9 under the order the entry set.
    fn fly_on(&mut self, index: u32) {
        self.start_animation(index, crate::animation::WALK, false);
        self.refresh_airplane_cruise(index, Bank::Toward);
        assert_eq!(self.units()[crate::map::index(index)].bank, 0, "steering toward");
    }

    /// Circle's entry (case 0x3f0): physics action 0, not arrived, the goal queue advanced unless
    /// it is an exploration (`AdvanceGoalQueue` 005eae25 with 0), the synchronized coin for the
    /// way to turn (under a half right, order 0; else left, order 1), and the cruise altitude
    /// over its own point by slot 9 round that way's circle. Unlike the airplane's it keeps its
    /// contact point (`u+0x214`).
    fn air_animal_circle(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        // Written before the queue advances, so a goal that comes up may write its own.
        let circling = self.unit_mut(index);
        (circling.arrived, circling.physics) = (false, super::Physics::Walk);
        if unit.goal.is_some() && !matches!(unit.goal.target, Target::Explore { .. }) {
            self.advance_and_activate(index);
        }
        let right = self.random_quotient() < 0.5f32;
        let bird = self.unit_mut(index);
        bird.bank = if right { 1 } else { 2 };
        assert!(!bird.arrived, "circling from here");
        let order = if right { Bank::Right } else { Bank::Left };
        let turns = self.class_of(&self.units()[crate::map::index(index)]).maximum_angular_velocity;
        if turns > 0.0 {
            self.circle_cruise(index, order);
        }
        assert_eq!(self.units()[crate::map::index(index)].contact, unit.contact, "kept");
    }

    /// `EEUCAirAnimal::EvaluateCondition` (005faefd) for the conditions it answers apart from
    /// Dying's and MovePreparationComplete's (answered where every unit's are): the elevation
    /// conditions from its next waypoint, and none of the airplane's (the base answers them
    /// false). `None` for every other condition.
    pub(super) fn air_animal_condition(&self, unit: &Unit, id: u16) -> Option<bool> {
        assert!(self.is_air_animal(unit), "air animals only");
        if AIRPLANE_CONDITIONS.contains(&id) {
            return Some(false);
        }
        self.elevation_condition(unit, id)
    }

    /// The waypoint conditions 9008 to 9012 of an air animal (005faefd) and an airplane
    /// (`EEUCAirplane::EvaluateCondition` 005fe2d8, from 005fe4ec): with the waypoint reached
    /// (`+0x33f`) and one ahead, its height against the ground under it, or against the unit's
    /// own, compared exactly. The flag is the last step's, so ContinueToDescend, which pops the
    /// waypoint reached, answers once the next is reached too. A carrier's airplane only counts
    /// its waypoints for the last two. With none ahead an airplane answers no to all
    /// (005fbb59). `None` for any other condition.
    pub(super) fn elevation_condition(&self, unit: &Unit, id: u16) -> Option<bool> {
        if !(WAYPOINT_ON_GROUND..=WAYPOINT_IS_LOWER_ELEVATION).contains(&id) {
            return None;
        }
        let left = unit.waypoints_left();
        if left == 0 && !self.is_air_animal(unit) {
            return Some(false);
        }
        let kind = self.class_of(unit).air_traffic_kind;
        // Without a waypoint every height reads 0 (the original's zeroed point).
        let (height, ground, rise) = match left {
            0 => (0.0, 0.0, 0.0),
            _ => self.next_waypoint_heights(unit),
        };
        let reached = unit.arrived && left != 0;
        let holds = match id {
            WAYPOINT_ON_GROUND => reached && height == ground,
            WAYPOINT_IN_AIR => reached && height > ground,
            WAYPOINT_IS_HIGHER_ELEVATION => reached && rise > 0.0,
            WAYPOINT_IS_SAME_ELEVATION if kind == CARRIER_KIND => left <= 1,
            WAYPOINT_IS_SAME_ELEVATION => reached && rise == 0.0,
            _ if kind == CARRIER_KIND => left != 0,
            _ => reached && rise < 0.0,
        };
        assert!(!holds || left != 0 || kind == CARRIER_KIND, "a waypoint to compare");
        assert!(ground >= 0.0, "the ground at 0 or above");
        Some(holds)
    }

    /// The next waypoint's height (`FUN_005ec69d`), the ground under it (the tile at its floor,
    /// or the map's nearest, `RTSMap::TileAtPosition_005185ca`: its lowest corner, at least 0),
    /// and the rise from the unit's height to it, stored.
    fn next_waypoint_heights(&self, unit: &Unit) -> (f32, f32, f32) {
        let next = usize::from(unit.waypoint_next);
        let (x, y) = unit.waypoint_point(next);
        let height = unit.waypoint_heights[next];
        let rise = (X87::load(height) - unit.z).store();
        let map = self.map();
        let floor = (crate::closest_tile::floor(x), crate::closest_tile::floor(y));
        let on_grid = u32::try_from(floor.0).ok().zip(u32::try_from(floor.1).ok());
        let (tx, ty) = match on_grid.filter(|&(tx, ty)| map.tile(tx, ty).is_some()) {
            Some(tile) => tile,
            None => {
                let (cx, cy) = crate::closest_tile::closest_tile(map, (x, y));
                (u32::try_from(cx).expect("on the map"), u32::try_from(cy).expect("on the map"))
            }
        };
        let lowest = map.lowest(tx, ty);
        let ground = if lowest < 0.0 { 0.0 } else { lowest };
        assert!(ground >= 0.0, "clamped");
        assert!(rise.is_finite() || height.is_nan(), "a rise");
        (height, ground, rise)
    }
}

#[cfg(test)]
mod tests;
