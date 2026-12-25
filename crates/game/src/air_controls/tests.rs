//! Two controls a player, each with its own airports in the order they joined.

use crate::behavior::aircraft::tests::with_airfield;
use crate::behavior::airports::traffic;
use crate::world::World;

/// The airplane's and the airport's classes of the airfield, and a class no unit of it has,
/// made a carrier.
const PLANE: u16 = 5;
const AIRPORT: u16 = 6;
const CARRIER: u16 = 4;

/// Gives player 1's airport class and airplanes kind 1, and its spare class the airport's
/// stats at kind 2.
fn two_kinds(world: &mut World<'_>) {
    for class in [PLANE, AIRPORT] {
        world.stats_mut(1, class).air_traffic_kind = 1;
    }
    let airport = *world.kind(1, AIRPORT);
    *world.stats_mut(1, CARRIER) = airport;
    world.stats_mut(1, CARRIER).air_traffic_kind = 2;
    assert!(world.kind(1, CARRIER).airport, "a carrier serves");
    assert_ne!(world.kind(1, CARRIER).air_traffic_kind, airport.air_traffic_kind);
}

/// An airplane of kind 1 counts against its own control's airports only: with only a carrier
/// its request is refused and none is found for it, however near and empty; with an Airport it
/// is sent there.
#[test]
fn an_airplane_asks_the_airports_of_its_own_kind() {
    with_airfield(|world| {
        two_kinds(world);
        let carrier = world.spawn(1, CARRIER, 5.5, 3.5, None).unwrap();
        let plane = world.spawn(1, PLANE, 6.5, 6.5, None).unwrap();
        let index = world.index_of(plane).unwrap();
        let carrier_at = world.index_of(carrier).unwrap();
        assert!(world.serves_air_traffic(world.unit(carrier).unwrap()), "it serves");
        assert!(!world.request(index, carrier_at, traffic::LANDING), "another kind's");
        assert!(!world.request(index, carrier_at, traffic::TAKEOFF), "nor to take off");
        assert_eq!(world.first_airport(1, 1), None, "no airport of its kind");
        assert_eq!(world.first_airport(1, 2), Some(carrier_at), "the carrier's control");
        assert_eq!(world.air_traffic_totals(1, 1), (0, 1), "its size, and no room");
        assert_eq!(world.air_traffic_totals(1, 2), (15, 0), "the carrier's room");
        let airport = world.spawn(1, AIRPORT, 3.5, 9.5, None).unwrap();
        let airport_at = world.index_of(airport).unwrap();
        assert_eq!(world.first_airport(1, 1), Some(airport_at));
        world.request_landing(index);
        let after = world.unit(plane).unwrap();
        assert_eq!(after.airport, Some(airport));
        assert_eq!(world.traffic_of(plane), traffic::LANDING);
    });
}

/// A carrier that sinks stays in its control until its owner's upkeep (0054401a): its room
/// counts, and the airplane queued to land on it is sent to the other carrier only then. An
/// Airport leaves as it dies (005ed43f), and its airplane is sent on at once.
#[test]
fn a_sunk_carrier_leaves_its_control_at_the_upkeep() {
    for carriers in [true, false] {
        with_airfield(|world| {
            two_kinds(world);
            let host = if carriers { CARRIER } else { AIRPORT };
            let kind = if carriers { 2 } else { 1 };
            world.stats_mut(1, PLANE).air_traffic_kind = kind;
            let lost = world.spawn(1, host, 3.5, 9.5, None).unwrap();
            let left = world.spawn(1, host, 8.5, 3.5, None).unwrap();
            let plane = world.spawn(1, PLANE, 6.5, 6.5, None).unwrap();
            world.air_traffic();
            let [at, flier] = [lost, plane].map(|id| world.index_of(id).unwrap());
            assert!(world.request(flier, at, traffic::LANDING), "cleared for the first");
            assert_eq!(world.air_traffic_totals(1, kind), (30, 1), "both hosts' room");
            world.unit_mut(at).hit_points = 0;
            world.kill(at);
            let after = if carriers { (30, lost) } else { (15, left) };
            assert_eq!(world.air_traffic_totals(1, kind), (after.0, 1), "a carrier's room stays");
            assert_eq!(world.unit(plane).unwrap().airport, Some(after.1), "sent on with it");
            assert_eq!(world.airport_index(Some(lost)).is_some(), carriers, "of the control");
            let flown = *world.unit(plane).unwrap();
            let home = if carriers { None } else { world.index_of(left) };
            assert_eq!(world.own_airport(&flown), home, "a sunk carrier is no home, asked early");
            world.air_traffic();
            assert_eq!(world.air_traffic_totals(1, kind), (15, 1), "gone");
            assert_eq!(world.unit(plane).unwrap().airport, Some(left), "sent on");
            assert!(world.airport_index(Some(lost)).is_none(), "out of the control");
            assert!(world.unit(plane).unwrap().alive, "it flies");
        });
    }
}

/// The sunk carrier's room is off the control's total before its landings are sent on (0054401a,
/// 00543884): with more airplanes than the other carrier's room, however empty its deck, the
/// airplane sent there is refused and crashes; with one fewer it flies on.
#[test]
fn a_sunk_carriers_landings_are_refused_past_the_room_left() {
    for (others, survives) in [(14, true), (15, false)] {
        with_airfield(|world| {
            two_kinds(world);
            world.stats_mut(1, PLANE).air_traffic_kind = 2;
            let lost = world.spawn(1, CARRIER, 3.5, 9.5, None).unwrap();
            let left = world.spawn(1, CARRIER, 8.5, 3.5, None).unwrap();
            let plane = world.spawn(1, PLANE, 6.5, 6.5, None).unwrap();
            for _ in 0..others {
                world.spawn(1, PLANE, 6.5, 1.5, None).unwrap();
            }
            world.air_traffic();
            let [at, flier] = [lost, plane].map(|id| world.index_of(id).unwrap());
            assert!(world.request(flier, at, traffic::LANDING), "cleared for the first");
            world.unit_mut(at).hit_points = 0;
            world.kill(at);
            assert_eq!(world.air_traffic_totals(1, 2), (30, others + 1), "room for all yet");
            world.air_traffic();
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.alive, survives, "{others} others");
            assert_eq!(unit.airport, Some(left), "sent there either way");
            assert_eq!(world.air_queues.leaving, None, "gone");
        });
    }
}

/// Airports stand in the order they joined: one frozen and thawed joins again at the back,
/// though its slot is first.
#[test]
fn an_airport_thawed_joins_at_the_back() {
    with_airfield(|world| {
        two_kinds(world);
        let first = world.spawn(1, AIRPORT, 3.5, 9.5, None).unwrap();
        let second = world.spawn(1, AIRPORT, 8.5, 3.5, None).unwrap();
        let slots = [first, second].map(|id| world.index_of(id).unwrap());
        world.air_traffic();
        assert_eq!([first, second].map(|id| world.unit(id).unwrap().registered), [1, 2]);
        assert_eq!(world.first_airport(1, 1), Some(slots[0]));
        world.freeze(slots[0], true);
        world.air_traffic();
        assert_eq!(world.unit(first).unwrap().registered, 0, "it left");
        assert_eq!(world.first_airport(1, 1), Some(slots[1]));
        world.freeze(slots[0], false);
        assert_eq!(world.first_airport(1, 1), Some(slots[1]), "behind before it is stamped");
        world.air_traffic();
        assert_eq!(world.unit(first).unwrap().registered, 3, "at the back");
        assert_eq!(world.first_airport(1, 1), Some(slots[1]));
    });
}

/// An airport converted when nearly dead joins its new owner's control as it is made, its room
/// counted, and leaves it at that player's next upkeep for having no hit points (0054401a): the
/// airplane queued for it meanwhile is sent to the player's other airport. It stands on, and
/// raised by a builder it is not taken back (nothing but its finishing or a thaw registers one,
/// 005428b2), in the port's save too.
#[test]
fn an_airport_left_with_none_leaves_its_control_at_the_upkeep() {
    with_airfield(|world| {
        two_kinds(world);
        let theirs = world.spawn(2, AIRPORT, 3.5, 9.5, None).unwrap();
        let other = world.spawn(1, AIRPORT, 8.5, 3.5, None).unwrap();
        let plane = world.spawn(1, PLANE, 6.5, 6.5, None).unwrap();
        let mut lost = None;
        world.step_with(&mut |world| {
            if lost.is_none() {
                lost = world.give_nearly_dead(theirs, 1);
            }
        });
        let lost = lost.expect("converted");
        let [at, flier] = [lost, plane].map(|id| world.index_of(id).unwrap());
        assert!(world.unit(lost).unwrap().spent(), "with none");
        // The players' hook comes after their upkeep, so it is in the control this tick.
        assert_eq!(world.air_traffic_totals(1, 1), (30, 1), "both airports' room");
        assert!(world.request(flier, at, traffic::LANDING), "it takes an airplane");
        world.air_traffic();
        assert_eq!(world.air_traffic_totals(1, 1), (15, 1), "its room is gone");
        assert_eq!(world.unit(plane).unwrap().airport, Some(other), "sent on");
        world.unit_mut(at).set_health(5);
        world.air_traffic();
        assert_eq!(world.air_traffic_totals(1, 1), (15, 1), "raised, it stays out");
        world.set_frozen(at, true);
        world.set_frozen(at, false);
        world.air_traffic();
        assert_eq!(world.air_traffic_totals(1, 1), (30, 1), "thawed, it joins again");
    });
}
