//! A transport's unload by its script (`Transport.tai` over `Load Container.tai`;
//! `notes/movement.md` 5.4): ordered to unload at a point, a transport with passengers holds an
//! unload goal (`EEUGUnloadTransport`, type 8), starts in PrepareToMove (its activation,
//! 00615e6a, and its slot 12, 0061614c) and walks there with the movement actions. In
//! PrepareToMove, GetNextMoveWaypoint and ReacquireGoal, `allof(GoalIsUnloadTransport,
//! ContainerInRange)` sends it to UnloadTransport (12001), whose entry sets the passengers down
//! (`UnloadAtPoint_006160b2`); the next tick GoalIsUnloadTransport sends it to Idle, which
//! drops the goal.
//!
//! The goal's conditions are its hook (`EEUGUnloadTransport::EvaluateCondition` 00615fc4, read
//! from the disassembly: Ghidra made no function of it), asked before the class's: 12001 is
//! whether the goal is of type 8, 12002 the point in reach with somebody aboard and the first
//! occupant's reach test (`World::unload_in_range`); every other id goes to the base goal's
//! hook (0062871e), true for UnitFacingNotRequired alone, which is the class's answer too.
//! Its entry hook (00615d56, slot 16) unloads when the action entered is 12001; the base entry
//! calls it for 12000 to 12008 and 12010 to 12012 (0061ad41).
//!
//! The sound the original plays when the number aboard changed (0x184, `FUN_004d4a69`) is the
//! view's, not kept.

use super::Target;
use crate::world::World;

/// UnloadTransport (`FUN_00619030`).
pub const UNLOAD_TRANSPORT: u16 = 12001;

/// The unload actions a transport's script names, for [`super::scriptable_action`].
pub(super) const UNLOAD_ACTIONS: [u16; 1] = [UNLOAD_TRANSPORT];

// The unload goal's conditions (`FUN_00617cfc`).
const GOAL_IS_UNLOAD_TRANSPORT: u16 = 12001;
const CONTAINER_IN_RANGE: u16 = 12002;

impl World<'_> {
    /// The unload goal's conditions for the transport holding it; `None` for any other unit or
    /// condition, which the class answers.
    pub(super) fn unload_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        let Target::Unload { x, y, ends } = self.units()[crate::map::index(index)].goal.target
        else {
            return None;
        };
        let unit = self.units()[crate::map::index(index)];
        let holds = match id {
            GOAL_IS_UNLOAD_TRANSPORT => true,
            CONTAINER_IN_RANGE => self.unload_in_range(index, (x, y), ends),
            _ => return None,
        };
        assert!(unit.alive, "a living transport asks");
        assert!(self.units()[crate::map::index(index)].goal.target == unit.goal.target);
        Some(holds)
    }

    /// The unload goal's entry: UnloadTransport sets the passengers down around the goal's point
    /// (`UnloadAtPoint_006160b2`, class slot 64: `World::unload`); `None` for any other unit or
    /// action.
    pub(super) fn unload_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Unload { x, y, .. } = unit.goal.target else { return None };
        if entered != UNLOAD_TRANSPORT {
            return None;
        }
        self.unload_at_point(index, (x, y));
        assert!(self.units()[crate::map::index(index)].alive, "the living unload");
        assert_eq!(self.units()[crate::map::index(index)].action, UNLOAD_TRANSPORT);
        Some(None)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::UNLOAD_TRANSPORT;
    use crate::behavior::{Behaviors, Stance, Target, action};
    use crate::command::{Action, Command};
    use crate::unload_approach::UnloadEnds;
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// `Transport.tai` over `Load Container.tai`, without the death and attack actions.
    pub(crate) const SCRIPT: &[u8] = b"BumpExtraLoadableUnits { ExtraLoadableUnitsBumped true(TurnToUnitFacing) }
PickedUpLoadableUnits {
  ContainerIsFull true(BumpExtraLoadableUnits)
  allof(CanIMove,NoMoreWaypoints) true(TurnToUnitFacing)
  allof(CanIMove,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing)
  CanIMove true(Advance)
  NoMoreLoadableUnitsToPickUp true(Idle)
}
PrepareToMove { allof(GoalIsLoadContainer,NoMoreLoadableUnitsToPickUp) true(TurnToUnitFacing) }
TurnToUnitFacing {
  anyof(UnitFacingNotRequired,CompletedUnitFacing) true(ReacquireGoal)
  GoalIsLocation false(ReacquireGoal)
}
ReacquireGoal {
  allof(GoalIsLoadContainer,HaveNotReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(PrepareToMove)
  allof(GoalIsLoadContainer,HaveReachedRendezvousPoint,MoreLoadableUnitsToPickUp) true(WaitForPassengers)
  GoalIsLoadContainer true(Idle)
}
WaitForPassengers { NoMoreLoadableUnitsToPickUp true(Idle) }
PrepareToMove {
  allof(GoalIsUnloadTransport,ContainerInRange) true(UnloadTransport)
  NoMoreWaypoints true(TurnToUnitFacing)
  MovePreparationComplete true(Advance)
}
RepathAroundObstacle { MovePreparationComplete true(Advance) false(Idle) }
Advance {
  NoMoreLoadableUnitsToPickUp true(TurnToUnitFacing)
  ArrivedAtMoveWaypoint true(GetNextMoveWaypoint)
  ObstacleDetected true(RepathAroundObstacle)
}
GetNextAutoWaypoint { UnitHasGoal true(PrepareToMove) false(Idle) }
ReacquireGoal {
  GoalIsLocation true(Idle)
  GoalIsExplore true(FindUnexploredArea)
  allof(GoalIsUnloadTransport,ContainerInRange) true(UnloadTransport)
  allof(GoalIsUnloadTransport,CanIMove) true(PrepareToMove) false(Idle)
}
GetNextMoveWaypoint {
  allof(GoalIsUnloadTransport,ContainerInRange) true(UnloadTransport)
  allof(GoalIsLoadContainer,NextWaypointRetrieved) true(PickedUpLoadableUnits)
  ShouldMoveToNextAutoWaypoint true(GetNextAutoWaypoint)
  NextWaypointRetrieved true(Advance)
  NoMoreWaypoints true(TurnToUnitFacing) false(TurnToUnitFacing)
}
FindUnexploredArea {
  SearchingForAreaToExplore true(FindUnexploredArea)
  NoUnexploredAreasLeft true(Idle) false(PrepareToMove)
}
UnloadTransport { GoalIsUnloadTransport true(Idle) }
";

    /// A land transport carrying two units, told to unload at a point across the map, follows
    /// its script: PrepareToMove with the unload goal (tag 15, saved), Advance until the point is
    /// within its unloading reach, UnloadTransport, which sets both down near the point, and Idle
    /// the tick after, with the goal dropped.
    #[test]
    fn a_scripted_transport_unloads_by_its_script() {
        unloads_by_its_script(6, ((6, 6), (9, 7)), |unload| unload);
    }

    /// The same when the order comes as the app sends it, one member of an order on the
    /// selection (004bf756): the goal is marked routed before the transport enters
    /// PrepareToMove. Marked after, the goal was lost with the waypoints the entry had put in
    /// front of it, and a ship stopped at the first one with everybody aboard (The Trojan War).
    #[test]
    fn a_scripted_transport_unloads_as_a_member_of_the_selection() {
        use crate::group_move::{FIRST, LAST, member_of};
        let sent = |unload| member_of(unload, FIRST | LAST).expect("a member");
        unloads_by_its_script(6, ((6, 6), (9, 7)), sent);
        // Far enough for auto waypoints on the way.
        unloads_by_its_script(32, ((14, 32), (48, 30)), sent);
    }

    /// The two tests above: the unload order sent as `sent` makes it.
    fn unloads_by_its_script(
        half: u32,
        (from, to): ((u16, u16), (u16, u16)),
        sent: fn(Action) -> Action,
    ) {
        let (mut actions, mut transitions, mut conditions) =
            (vec![tai::Action::default(); 32], vec![tai::Transition::default(); 96], vec![0; 160]);
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(crate::behavior::scriptable(&table), "the transport's actions are ported");
        let mut fixture = Fixture::sized(half);
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        (carrier.attack, carrier.combat_type, carrier.hit_points) = (0.0, None, 100);
        // It brakes when idled short of its meeting point, as every real class does.
        carrier.acceleration = 4.0;
        carrier.behavior_group = 1;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0; 4]);
        let idle = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let tables = [tai::load(b"", &mut |_| None, idle).unwrap(), table];
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let (at_x, at_y) = (f32::from(from.0) + 0.5, f32::from(from.1) + 0.5);
        let transport = world.spawn(1, transport_class, at_x, at_y, None).unwrap();
        let riders: [u32; 2] = core::array::from_fn(|i| {
            world.spawn(1, 1, at_x - 3.0 + i as f32, at_y - 2.0, None).unwrap()
        });
        let host = world.index_of(transport).unwrap();
        assert_eq!(world.units()[host as usize].action, action::IDLE, "scripted");
        let order = |world: &mut crate::world::World<'_>, sequence: u32, action: Action| {
            let tick = world.tick();
            world.submit(Command { tick, player: 1, sequence, action }).unwrap();
        };
        for (sequence, unit) in (0u32..).zip(riders) {
            world.order_select(1, unit, true);
            order(&mut world, sequence, Action::Load { unit, transport });
        }
        for _ in 0..400 {
            world.step();
        }
        assert_eq!(world.aboard(transport).0, 2, "both aboard");
        // Away from where it met them, on the map's diamond.
        let (to_x, to_y) = to;
        let far = world.units()[host as usize].tile();
        let (dx, dy) = (far.0.abs_diff(to_x.into()), far.1.abs_diff(to_y.into()));
        assert!(dx.pow(2) + dy.pow(2) > 4, "out of reach: {far:?}");
        order(&mut world, 2, sent(Action::Unload { transport, x: to_x, y: to_y }));
        world.step();
        let unit = world.units()[host as usize];
        // The goal waits behind an auto waypoint on the way (`crate::routes`).
        let goal = if unit.chain.head(&unit.goal).is_some() { unit.chain.order } else { unit.goal };
        assert!(
            matches!(goal.target, Target::Unload { x, y, .. } if (x, y) == (to_x, to_y)),
            "the unload goal"
        );
        assert!(goal.player, "the player's order");
        let mut bytes = vec![0u8; 1 << 20];
        assert!(crate::save::save(&world, &mut bytes).unwrap() > 0, "saved with tag 20");
        let mut seen = Vec::new();
        for _ in 0..4000 {
            world.step();
            let unit = world.units()[host as usize];
            if seen.last() != Some(&unit.action) {
                seen.push(unit.action);
            }
            if world.aboard(transport).0 == 0 && unit.action == action::IDLE {
                break;
            }
        }
        assert!(seen.contains(&UNLOAD_TRANSPORT), "unloaded by its script: {seen:?}");
        assert_eq!(seen.last(), Some(&action::IDLE), "Idle after: {seen:?}");
        let unit = world.units()[host as usize];
        assert_eq!(unit.goal.target, Target::None, "the goal dropped");
        // In reach: the transport's tile within 2 whole tiles of the point.
        let (x, y) = unit.tile();
        let reach = x.abs_diff(to_x.into()).pow(2) + y.abs_diff(to_y.into()).pow(2);
        assert!(reach <= 4, "in reach at ({x}, {y})");
        for rider in riders {
            let rider = world.unit(rider).unwrap();
            assert!(!rider.held && rider.alive, "set down");
            let (dx, dy) = (rider.x - f32::from(to_x) - 0.5, rider.y - f32::from(to_y) - 0.5);
            assert!(dx.abs() <= 3.0 && dy.abs() <= 3.0, "near");
        }
        // Its tiles are on the small map; the large one's diamond does not hold them.
        if half == 6 {
            unloads_by_a_trigger(&mut world, transport, riders[0]);
        }
    }

    /// A trigger's unload order (005b3dde) replaces the head of the queue and the goal behind
    /// it, and keeps the rest: with `rider` aboard, `transport` takes the unload goal; empty, it
    /// walks to the tile's corner.
    fn unloads_by_a_trigger(world: &mut crate::world::World<'_>, transport: u32, rider: u32) {
        let host = world.index_of(transport).unwrap();
        for loaded in [true, false] {
            let at = world.index_of(rider).unwrap();
            let carried = world.unit_mut(at);
            (carried.held, carried.boarded) = (loaded, u32::from(loaded));
            carried.ferry = crate::transport::Ferry::None;
            if loaded {
                carried.ferry = crate::transport::Ferry::Carried { transport };
            }
            world.rostered(at);
            world.clear_goals(host);
            for tile in [(8, 6), (7, 7), (6, 8)] {
                world.order_move_queued(1, transport, tile, true);
            }
            world.trigger_unload(host, (9, 7));
            let unit = world.units()[host as usize];
            // Over a distance the goal waits behind an auto waypoint (`crate::routes`).
            let chained = unit.chain.head(&unit.goal).is_some();
            let goal = if chained { unit.chain.order } else { unit.goal };
            if loaded {
                assert!(matches!(goal.target, Target::Unload { x: 9, y: 7, .. }), "unloads");
            } else {
                assert!(matches!(goal.target, Target::Location { x: 9, y: 7, .. }), "walks");
            }
            assert_eq!(unit.action, action::PREPARE_TO_MOVE);
            assert_eq!(unit.queued.len(), 1, "the third move waits");
        }
    }

    /// The unload goal's hook answers only under its own goal: any other goal leaves every
    /// condition and entry to the class (`None`); under an unload goal, 12001 holds whatever
    /// the point, 12002 needs the point in reach and somebody aboard (a transport with nobody,
    /// or too far from the point, says no), and every other id goes to the base goal's hook;
    /// entering any action but UnloadTransport does nothing.
    #[test]
    fn the_unload_goals_hook_answers_only_its_own_conditions() {
        let mut fixture = Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        carrier.transport_capacity = 4;
        (carrier.load_range, carrier.unload_range) = (1.5, 2.0);
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(2);
        let transport = world.spawn(1, transport_class, 6.5, 6.5, None).unwrap();
        let host = world.index_of(transport).unwrap();
        let goal = |target| crate::behavior::Goal { target, player: true, attempts: 0 };
        for id in [12001, 12002, 9014, 0] {
            assert_eq!(world.unload_condition(host, id), None, "no goal, no answer: {id}");
        }
        assert_eq!(world.unload_entry(host, UNLOAD_TRANSPORT), None, "no goal, no entry");
        world.unit_mut(host).goal = goal(Target::location(6, 6));
        assert_eq!(world.unload_condition(host, 12001), None, "another goal's");
        world.unit_mut(host).goal =
            goal(Target::Unload { x: 6, y: 6, ends: UnloadEnds::both((6, 6)) });
        assert_eq!(world.unload_condition(host, 12001), Some(true), "the goal is the type");
        assert_eq!(world.unload_condition(host, 12002), Some(false), "nobody aboard");
        assert_eq!(world.unload_condition(host, 12003), None, "the class's");
        assert_eq!(world.unload_condition(host, 0), None, "the class's");
        assert_eq!(world.unload_entry(host, action::IDLE), None, "only UnloadTransport unloads");
        assert_eq!(world.unload_entry(host, 12000), None, "not 12000");
        world.unit_mut(host).goal =
            goal(Target::Unload { x: 1, y: 1, ends: UnloadEnds::both((1, 1)) });
        assert_eq!(world.unload_condition(host, 12002), Some(false), "far and empty");
    }

    /// PrepareToMove (006222a8) asks the unload goal's slot 2 (00615aa4), the centre of the water
    /// point (`+0x24`), so a ship makes for the water beside the shore and not for its unload
    /// point on land (oracle seed 40004, tick 2500). A water point off the map leaves the
    /// zeroed point (`TileCentrePosition_0051200b`).
    #[test]
    fn a_ship_makes_for_its_water_point_not_its_unload_point() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(2);
        let ship = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let unload = |water| Target::Unload { x: 7, y: 6, ends: UnloadEnds::new(water, (7, 7)) };
        world.unit_mut(index).goal =
            crate::behavior::Goal { target: unload((7, 8)), player: true, attempts: 0 };
        assert_eq!(world.goal_destination(index), Some((7, 8)), "the water point");
        let unit = *world.unit(ship).unwrap();
        assert_eq!(world.destination_point(&unit, (7, 8)).0, (7.5, 8.5), "its centre");
        world.unit_mut(index).goal.target = unload(crate::unload_approach::NONE);
        assert_eq!(world.goal_destination(index), Some((0, 0)), "off the map");
    }
}
