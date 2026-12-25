//! The order an airplane or an air animal steers by (`u+0x268`, `notes/movement.md` 6.2), kept
//! from tick to tick as the original keeps it, in `Unit::bank`: 0 order 5 (toward the target),
//! 1 order 0 (turning right, away from a target on the left), 2 order 1 (turning left).
//!
//! Each tick of a flight outside Circle, WaitForLandingClearance and CircleAirtrafficController
//! the class's update (`EEUCAirplane::UpdateUnit` 005fe6aa, `EEUCAirAnimal::UpdateUnit` 005fb0fd)
//! asks the steering (`ChooseSteeringOrder_005fd12f`, `crate::physics::steering`) and keeps the
//! answer, except that a change from one turn away to the other waits: it is held while the
//! flight time (`+0x28c`, counted down just before) keeps its whole seconds and has at least one
//! left, so with a long flight time it changes only as a second runs out; an airplane in
//! FaceEnemyUnit (2012) never changes it (the air animal's update has no such case). A change to
//! or from order 5 is immediate. The entries that start a flight leg set order 5
//! (`EEUCAirplane::EnterAction` 005fbba0, `EEUCAirAnimal::EnterAction` 005fa9f2) and Circle draws
//! its turn.

use crate::physics::Bank;
use crate::units::Unit;
use crate::world::World;

/// The order kept in `Unit::bank`.
pub(crate) fn stored(bank: u8) -> Bank {
    assert!(bank <= 2, "none, right or left");
    let order = match bank {
        1 => Bank::Right,
        2 => Bank::Left,
        _ => Bank::Toward,
    };
    assert!((order == Bank::Toward) == (bank == 0), "0 is order 5");
    order
}

/// `Unit::bank` for an order.
pub(crate) fn kept(order: Bank) -> u8 {
    let bank = match order {
        Bank::Toward => 0,
        Bank::Right => 1,
        Bank::Left => 2,
    };
    assert!(stored(bank) == order, "the two agree");
    bank
}

/// The order the update keeps: `old` the order held, `chosen` the steering's answer, the flight
/// time before and after this tick's countdown, and whether the change waits regardless (an
/// airplane in FaceEnemyUnit).
pub(crate) fn held(old: Bank, chosen: Bank, (before, after): (u32, u32), facing: bool) -> Bank {
    assert!(after <= before, "the flight time only counts down");
    let order = if old == Bank::Toward || chosen == Bank::Toward || old == chosen {
        chosen
    } else if facing || (before / 1000 <= after / 1000 && after / 1000 != 0) {
        old
    } else {
        chosen
    };
    assert!(order == old || order == chosen, "one of the two");
    order
}

impl World<'_> {
    /// The steering's answer for `unit` (`ChooseSteeringOrder_005fd12f`): toward its next
    /// waypoint, else its goal's point ([`World::steering_aim`]), else order 5 with nothing to
    /// aim at, measured in its transformation (`World::placement`). A class that cannot turn
    /// steers toward **[port]**.
    pub(crate) fn steering_order(&self, unit: &Unit) -> Bank {
        let class = self.class_of(unit);
        let aim = if unit.waypoints_left() > 0 {
            let next = usize::from(unit.waypoint_next);
            let (x, y) = unit.waypoint_point(next);
            Some([x, y, unit.waypoint_heights[next]])
        } else {
            self.steering_aim(unit)
        };
        let order = match aim {
            Some(point) if class.maximum_angular_velocity > 0.0 => {
                crate::physics::steering(&self.placement(unit), class, point)
            }
            _ => Bank::Toward,
        };
        assert!(aim.is_some() || order == Bank::Toward, "nothing to aim at steers toward");
        order
    }

    /// What the steering aims at with no waypoint left, by the head goal's type (005fd1ce..
    /// 005fd27c): a location's or an attacked ground's own point (types 1 and 3, `+0x20`), an
    /// attack's target where it stands, or a simple unit's tile centre at its tile's lowest
    /// corner (type 2), a patrol's point (type 9, the PathPoint unit at `+0x24`, made at its
    /// tile's centre on the ground of that moment), and an exploration's destination (type 10, slot `0x7c`
    /// 0060f318: the tile's centre, the height left 0). Any other goal and no goal give nothing.
    fn steering_aim(&self, unit: &Unit) -> Option<[f32; 3]> {
        use crate::behavior::Target;
        #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
        let centre = |(x, y): (u32, u32)| (x as f32 + 0.5, y as f32 + 0.5);
        let aim = match unit.goal.target {
            Target::Location { x, y, .. } => {
                let ((x, y), height) = self.destination_point(unit, (x.into(), y.into()));
                Some([x, y, height.unwrap_or(0.0)])
            }
            Target::Unit { .. } => self.target_body(unit).map(|target| {
                if self.made_complex(target.class) {
                    return [target.x, target.y, target.z];
                }
                let tile = self.anchor(&target);
                let (x, y) = centre(tile);
                [x, y, self.map().lowest(tile.0, tile.1)]
            }),
            Target::Ground { x, y, point } => Some(self.ground_goal_point((x, y), point)),
            Target::Patrol { group, point, lost, .. } => {
                let (x, y) = centre(self.patrol_point((group, point), lost));
                Some([x, y, self.patrol_point_height((group, point), lost)])
            }
            Target::Explore { x, y, .. } => {
                let (x, y) = crate::behavior::explore::place_centre((x, y));
                Some([x, y, 0.0])
            }
            _ => None,
        };
        assert!(aim.is_none() || unit.goal.is_some(), "only a goal is aimed at");
        assert!(aim.is_none_or(|p| p.iter().all(|v| v.is_finite())), "a point");
        aim
    }

    /// The order unit `index` keeps this tick (005fe6aa, 005fb0fd), its flight time going from
    /// the first of `flight` milliseconds to the second (the countdown as reckoned, even in a
    /// cinematic, which does not store it).
    pub(crate) fn choose_flight_order(&mut self, index: u32, flight: (u32, u32)) {
        assert!(flight.1 <= flight.0, "time runs down");
        let unit = self.units()[crate::map::index(index)];
        let chosen = self.steering_order(&unit);
        let airplane = self.class_of(&unit).unit_class != crate::physics::AIR_ANIMAL;
        let facing = airplane && unit.action == crate::behavior::action::FACE_ENEMY_UNIT;
        let order = held(stored(unit.bank), chosen, flight, facing);
        self.unit_mut(index).bank = kept(order);
        assert!(self.units()[crate::map::index(index)].bank <= 2, "an order");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A change between the two turns waits for a whole second to run out while one is left;
    /// with under a second left, or to and from order 5, it is immediate; FaceEnemyUnit holds it.
    #[test]
    fn a_turn_changes_side_only_as_a_second_runs_out() {
        let (left, right, toward) = (Bank::Left, Bank::Right, Bank::Toward);
        assert_eq!(held(right, left, (5_000, 4_950), false), left, "5 s ran out");
        assert_eq!(held(right, left, (4_990, 4_940), false), right, "still 4 s");
        assert_eq!(held(right, left, (990, 940), false), left, "under a second");
        assert_eq!(held(right, toward, (4_990, 4_940), false), toward, "to order 5 at once");
        assert_eq!(held(toward, left, (4_990, 4_940), false), left, "from order 5 at once");
        assert_eq!(held(right, left, (5_000, 4_950), true), right, "facing an enemy");
        for bank in 0..=2 {
            assert_eq!(kept(stored(bank)), bank, "round trip");
        }
    }

    /// With no waypoint left the steering aims at the goal: a location or an attacked ground
    /// beside the plane, inside its turning circle, is turned away from; one well ahead, a goal
    /// of another type and no goal are steered toward.
    #[test]
    fn the_steering_aims_at_the_goal_without_waypoints() {
        use crate::behavior::{Facing, Goal, Point, Target};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[1].maximum_velocity = 3.0;
        fixture.classes[1].maximum_angular_velocity = 1.0;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 32.5, 32.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut order = |target: Target| {
            let unit = world.unit_mut(index);
            unit.yaw = 0.0;
            unit.goal = Goal { target, player: true, attempts: 0 };
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.waypoints_left(), 0, "nowhere to go");
            world.steering_order(&unit)
        };
        let at = |x, y| Target::Location { x, y, point: Point::Centre, facing: Facing::NONE };
        assert!(order(at(34, 32)) == Bank::Left, "on its right");
        assert!(order(at(30, 32)) == Bank::Right, "on its left");
        assert!(order(at(32, 47)) == Bank::Toward, "well ahead");
        assert!(
            order(Target::Ground { x: 30, y: 32, point: Point::Centre }) == Bank::Right,
            "a bombed place"
        );
        assert!(
            order(Target::Unload {
                x: 30,
                y: 32,
                ends: crate::unload_approach::UnloadEnds::default()
            }) == Bank::Toward,
            "not aimed at"
        );
        assert!(order(Target::None) == Bank::Toward, "no goal");
    }

    /// Fleet game 1324 at tick 7674: a fighter with no waypoint left whose target had been
    /// deleted turned away from the place it had died in, for 005fd12f reads the goal's unit
    /// without asking whether it is still in the game; a target aboard a transport is aimed at
    /// far off the map, at (-10000, -10000).
    #[test]
    fn the_steering_aims_at_a_target_that_is_gone() {
        use crate::behavior::{Goal, Target};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[1].maximum_velocity = 3.0;
        fixture.classes[1].maximum_angular_velocity = 1.0;
        let mut world = fixture.world(1);
        let flier = world.spawn(1, 1, 32.5, 32.5, None).unwrap();
        let prey = world.spawn(0, 1, 30.5, 32.5, None).unwrap();
        let (index, target) = (world.index_of(flier).unwrap(), world.index_of(prey).unwrap());
        world.unit_mut(index).yaw = 0.0;
        let attack = Target::Unit { id: prey, tile: (30, 32) };
        world.unit_mut(index).goal = Goal { target: attack, player: true, attempts: 0 };
        let order = |world: &World<'_>| {
            let unit = world.units()[crate::map::index(index)];
            world.steering_order(&unit)
        };
        assert!(order(&world) == Bank::Right, "on its left");
        let gone = world.unit_mut(target);
        (gone.alive, gone.deleted, gone.hit_points) = (false, true, 0);
        assert!(order(&world) == Bank::Right, "deleted, still aimed at");
        let aboard = world.unit_mut(target);
        (aboard.alive, aboard.deleted, aboard.held) = (true, false, true);
        assert!(order(&world) == Bank::Toward, "off the map, outside the circle");
        let unit = world.units()[crate::map::index(index)];
        let aim = world.steering_aim(&unit).unwrap();
        assert_eq!((aim[0], aim[1]), (-10_000.0, -10_000.0), "where the taken off stand");
    }
}
