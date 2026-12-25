extern crate std;
use super::super::aircraft::flight;
use super::at_flight_waypoint;
use crate::units::Unit;
use crate::world::World;
use crate::world::tests::Fixture;

/// The fixture with an Eagle-like class: unit class 28, air traffic kind 1, flying 3 high on
/// the fixture's flat ground, with a thousand seconds of flight time; and its index.
fn eyrie() -> (Fixture, u16) {
    let mut fixture = Fixture::new();
    let bird = crate::classes::Class {
        unit_class: 28,
        air_traffic_kind: 1,
        maximum_velocity: 2.0,
        acceleration: 1.0,
        angular_acceleration: 1.5,
        maximum_angular_velocity: 1.0,
        flight_milliseconds: 1_000_000,
        flight: crate::flight::Build { height: 3.0, ..crate::flight::Build::default() },
        ..fixture.classes[1]
    };
    fixture.classes.push(bird);
    let class = u16::try_from(fixture.classes.len() - 1).unwrap();
    (fixture, class)
}

/// A bird of the fixture's class at (8.5, 8.5), 3 high, with one waypoint at (12, 8), 3 high,
/// reached; and its index.
fn perched(world: &mut World<'_>, class: u16) -> u32 {
    let id = world.spawn(0, class, 8.5, 8.5, None).unwrap();
    let index = world.index_of(id).unwrap();
    let bird = world.unit_mut(index);
    (bird.z, bird.waypoint_count, bird.waypoint_next, bird.arrived) = (3.0, 1, 0, true);
    (bird.waypoints[0], bird.waypoint_heights[0]) = ((12, 8), 3.0);
    index
}

/// `IsAtWaypoint` (005fae5a, 005fd338): braking on the last waypoint, an air animal has arrived
/// only at a stored distance of exactly 0, an airplane within 0.05; a class of air traffic
/// kind 2, or one with two waypoints left, is asked the flat distance instead.
#[test]
fn braking_on_the_last_waypoint_reads_the_step_s_distance() {
    let braking = Unit { action: flight::BRAKE, waypoint_count: 1, ..Unit::default() };
    let far = ((5.0, 5.0), (9.0, 9.0));
    assert!(at_flight_waypoint(&braking, (true, 1), 0.0, far), "a bird at 0");
    assert!(!at_flight_waypoint(&braking, (true, 1), 0.01, far), "a bird short of it");
    assert!(at_flight_waypoint(&braking, (false, 1), 0.05, far), "an airplane within 0.05");
    assert!(!at_flight_waypoint(&braking, (false, 1), 0.06, far), "an airplane short of it");
    assert!(!at_flight_waypoint(&braking, (true, 2), 0.0, far), "kind 2 asks the flat distance");
    let two = Unit { waypoint_count: 2, ..braking };
    assert!(!at_flight_waypoint(&two, (true, 1), 0.0, far), "two left, the flat distance");
}

/// Otherwise the waypoint is reached when the flat squared distance is at most 0.25: half a
/// tile exactly counts (the original jumps away only when above), a hair more does not.
#[test]
fn half_a_tile_flat_reaches_the_waypoint() {
    let flying = Unit { action: flight::FLY, waypoint_count: 3, ..Unit::default() };
    for air_animal in [true, false] {
        let kinds = (air_animal, 1);
        assert!(at_flight_waypoint(&flying, kinds, 9.0, ((5.0, 5.0), (5.5, 5.0))), "exactly");
        assert!(!at_flight_waypoint(&flying, kinds, 0.0, ((5.0, 5.0), (5.5, 5.01))), "beyond");
        assert!(at_flight_waypoint(&flying, kinds, 9.0, ((5.0, 5.0), (5.3, 4.7))), "within");
    }
}

/// `EEUCAirAnimal::EvaluateCondition` (005faefd): with the waypoint reached and ahead, its
/// height against the ground under it (0 on the fixture's flat map) answers WaypointOnGround
/// and WaypointInAir, and against the bird's own height the three elevation conditions; with
/// the waypoint not reached, none holds. The airplane's conditions are not the bird's.
#[test]
fn the_elevation_conditions_compare_heights() {
    let (mut fixture, class) = eyrie();
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    let ask = |world: &mut World<'_>, id| world.condition(index, id);
    assert!(!ask(&mut world, 9008), "not on the ground");
    assert!(ask(&mut world, 9009), "in the air");
    assert!(!ask(&mut world, 9010) && ask(&mut world, 9011) && !ask(&mut world, 9012), "level");
    world.unit_mut(index).z = 5.0;
    assert!(ask(&mut world, 9012) && !ask(&mut world, 9011), "the waypoint lower");
    world.unit_mut(index).z = 1.0;
    assert!(ask(&mut world, 9010), "the waypoint higher");
    world.unit_mut(index).waypoint_heights[0] = 0.0;
    assert!(ask(&mut world, 9008) && !ask(&mut world, 9009), "on the ground");
    world.unit_mut(index).arrived = false;
    assert!((9008..=9012).all(|id| !ask(&mut world, id)), "not reached");
    world.unit_mut(index).flight_milliseconds = 0;
    assert!(!ask(&mut world, 1000), "no flight time alarm for a bird");
}

/// A class of air traffic kind 2 answers WaypointIsSameElevation with at most one waypoint
/// left and WaypointIsLowerElevation with any, reached or not (005faefd).
#[test]
fn kind_two_counts_waypoints() {
    let (mut fixture, class) = eyrie();
    fixture.classes[usize::from(class)].air_traffic_kind = 2;
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    world.unit_mut(index).arrived = false;
    assert!(world.condition(index, 9011) && world.condition(index, 9012), "one left");
    world.unit_mut(index).waypoint_next = 1;
    assert!(world.condition(index, 9011) && !world.condition(index, 9012), "none left");
}

/// The bird's Land (005fa9f2, cases 0x3f3 and 0x3fb) lays no glide and asks no airport: it
/// steers toward its waypoint (order 5) with the flight's animation (13), its waypoint kept;
/// its Takeoff lays the run ahead and fills its flight time with no airport to crash for; a
/// landing request is the base class's, which does nothing.
#[test]
fn a_bird_lands_and_takes_off_without_an_airport() {
    let (mut fixture, class) = eyrie();
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    world.unit_mut(index).bank = 1;
    world.enter(index, flight::LAND);
    let landed = world.units()[crate::map::index(index)];
    assert_eq!((landed.bank, landed.animation), (0, crate::animation::WALK), "flying on");
    assert_eq!((landed.waypoint_count, landed.waypoints[0]), (1, (12, 8)), "its waypoint");
    world.unit_mut(index).flight_milliseconds = 5;
    world.enter(index, flight::TAKEOFF);
    let up = world.units()[crate::map::index(index)];
    assert!(up.alive, "no crash without an airport");
    assert_eq!(up.flight_milliseconds, 1_000_000, "filled");
    assert!(up.waypoints_left() >= 1, "the run ahead");
    world.unit_mut(index).bank = 2;
    world.enter(index, flight::REQUEST_LANDING);
    let asked = world.units()[crate::map::index(index)];
    assert_eq!((asked.bank, asked.airport), (2, None), "nothing done");
}

/// The bird's Circle (case 0x3f0) tosses the coin for its way as the airplane's does but keeps
/// its contact point, which the airplane's forgets.
#[test]
fn a_circling_bird_keeps_its_contact() {
    let (mut fixture, class) = eyrie();
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    world.unit_mut(index).contact = Some((3.5, 4.5));
    world.enter(index, flight::CIRCLE);
    let circling = world.units()[crate::map::index(index)];
    assert_eq!(circling.contact, Some((3.5, 4.5)), "kept");
    assert!(circling.bank == 1 || circling.bank == 2, "a way drawn");
    assert!(!circling.arrived, "not arrived");
}

/// With no waypoint left the step's arrival test measures from the map's origin
/// (`EEPMAirAnimal::UpdateMovement` 0054a5ae, whose slot 34 finds no waypoint and compares with
/// a point of zeroes), so a bird flying on from its last waypoint no longer counts as arrived,
/// and ArrivedAtMoveWaypoint (9005) stops holding.
#[test]
fn a_bird_flying_on_past_its_last_waypoint_has_not_arrived() {
    let (mut fixture, class) = eyrie();
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    let bird = world.unit_mut(index);
    (bird.action, bird.waypoint_next, bird.physics) =
        (flight::FLY, 1, crate::behavior::Physics::Walk);
    assert!(bird.arrived && bird.waypoints_left() == 0, "reached its last");
    world.fly(index);
    let after = world.units()[crate::map::index(index)];
    assert!(!after.arrived, "flying on");
    assert_ne!((after.x, after.y), (8.5, 8.5), "it moved");
}

/// The bird's Continue entries (005fab4c) pop the waypoint and leave the arrival flag, which
/// its Fly entries (005faa8a) clear.
#[test]
fn a_bird_going_on_stays_arrived_until_its_step() {
    let (mut fixture, class) = eyrie();
    let mut world = fixture.world(5);
    let index = perched(&mut world, class);
    world.enter(index, flight::CONTINUE_TO_FLY);
    let after = world.units()[crate::map::index(index)];
    assert_eq!((after.waypoints_left(), after.arrived), (0, true), "popped, the flag kept");
    world.enter(index, flight::FLY);
    assert!(!world.units()[crate::map::index(index)].arrived, "cleared");
}
