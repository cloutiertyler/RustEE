//! A passenger's load goal that waited in its queue coming to the head (`Target::Board`).
//!
//! A passenger ordered aboard a transport or into a garrison holds a clone of its container's
//! load goal (`EEUGLoadContainer`, `AddLoadUnits_00613277`), which carries the rendezvous point
//! the container's goal computed for the passenger (`+0x5c`, `+0x60`:
//! `EEUGLoadTransport::ComputeRendezvousPoint` 00614939, `EEUGLoadGarrison::
//! ComputeRendezvousPoint` 006141b6). Shift-queued behind other goals, the
//! clone waits in goal queue 0 with that point; a saved game keeps it so
//! (`notes/saved-games-format.md` 4). When it comes to the head it activates as a goal with a
//! destination does: PrepareToMove toward the point (`EEUGLoadContainer::GetDestination`
//! 006132b4), and the passenger boards or enters once its container is in reach
//! (`EEUGLoadTransport::TryLoadUnit` 00614a6e, `EEUGLoadGarrison::TryLoadUnit` 00614484).
//!
//! The port's passenger walks with a location goal and is bound for its container by
//! `Unit::ferry` or `Unit::garrison_into` (`crate::transport`, `crate::garrison`), so the goal
//! becomes those here, unless both run their loads by script: the clone then stays the goal,
//! also when the container has dropped its own load meanwhile. Unlike a fresh Load order
//! (`EEMLoadTransport::Execute` 004b9446), the container is not sent anywhere: its own goal
//! already leads it to the point. A clone is always valid (slot 28, 006159d7), so a passenger with
//! a script walks on to one whose container is dead, gone, another's or full, and its script finds
//! that out. The port's own walk, for a unit whose script lacks the passenger actions, is given
//! up for such a container, and the next goal comes up.

use crate::behavior::{Goal, Target, action};
use crate::transport::Ferry;
use crate::world::World;

impl World<'_> {
    /// Unit `index`'s head goal, a waiting load ([`Target::Board`]), is activated: it stays the
    /// goal of a unit whose script runs it, whatever its container is, and becomes any other
    /// unit's walk to its rendezvous tile, bound for its container. Returns PrepareToMove, or
    /// `None` when such a walk leads to no container that takes the unit.
    pub(crate) fn activate_boarding(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let Target::Board { container, x, y, garrison, .. } = unit.goal.target else {
            unreachable!("only a waiting load activates here")
        };
        let side = self.map().side();
        if u32::from(x) >= side || u32::from(y) >= side {
            return None;
        }
        // A unit already inside a container: the container just took it (`TakeUnitOffMap`
        // 005ef8a8 sets Idle, whose entry advances the queue, bringing up a load that waited
        // behind the goal it boarded under, such as an attack pushed over the load). The
        // original keeps the passenger in its holder's occupant list (`u+0x1d8`, the holder's
        // `+0x6c`) whatever its goal, and a load takes no unit in a container (slot 63,
        // 0060a1fe). Bound for a container once more, the port's passenger left the room it
        // takes (`Ferry::Carried`), so the goal is passed over.
        //
        // A unit Teleport lifts is in no container. `TakeUnitOffMap` sets it Idle too, which pops
        // the head goal: with an auto waypoint there, the load it leads to, ordered while the
        // unit stood frozen, comes up and waits, the unit still frozen, until it is down again
        // and walks to its transport (NeoEE, epochs game 1203, 0200017a, ticks 18,476 to
        // 18,508). Only a calamity's lift leaves a unit off the map frozen.
        if unit.held && !unit.frozen {
            return None;
        }
        if container == unit.id {
            return None;
        }
        let Some(host) = self.index_of(container).filter(|h| self.takes(*h, index, garrison))
        else {
            // The original asks nothing of the container (slot 28 is always yes, 006159d7; slot 21
            // enters PrepareToMove, 00628690): the clone stays the goal, in no set, until the
            // script asks ContainerIsDead or ContainerHasLostGoal (NeoEE, LAN game 441, tick
            // 19,038: the transport sunk while its passenger walked an auto waypoint).
            return self.boards_live(&unit).then_some(action::PREPARE_TO_MOVE);
        };
        // A container that runs its load by its script, and a passenger whose script has the
        // passenger actions: the clone stays the goal (`crate::behavior::loads`). The container's
        // order (`+0x1ec`) is asked: its load waits behind the auto waypoints it walks first
        // (NeoEE, seed 40004, tick 1995).
        let loading = match self.units()[crate::map::index(host)].order_goal().target {
            Target::Load { .. } => !garrison,
            Target::Garrison { .. } => garrison,
            _ => false,
        };
        // The clone is activated whatever its container's order is now: `AdvanceGoalQueue`
        // (005eae25) asks only its slot 28, always yes (006159d7), and its slot 21 enters
        // PrepareToMove and changes no goal and no set (00628690; a garrison's 0061459e). Under
        // a container with no order or another than a load the passenger walks on until its
        // script finds the goal lost: ContainerHasLostGoal (00613b44) casts the container's
        // order (`+0x1ec`) to a load, and one that is none has lost it.
        // So a clone of an earlier load, whose set went with it, comes up in no set though its
        // transport holds a new load by now, and its passenger goes Idle at the next
        // GetContainerProgress (ContainerHasLostGoal; NeoEE, mixed game 5001, ticks 9,361 to 9,385).
        // A garrison's the same: a citizen on its way to a Settlement as others raised it, whose
        // goal ended with the upgrade, is in no set of the goal the new one is given since
        // (NeoEE, battle 21 of theme 20, tick 468).
        let container_runs = self.has_container_actions(&self.units()[crate::map::index(host)]);
        if (loading || container_runs) && self.has_passenger_actions(&unit) {
            if loading && unit.awaited_by.holds(container) {
                // In the set still, and at its clone again.
                let member = self.unit_mut(index);
                if garrison {
                    member.garrison_into = Some(container);
                } else {
                    member.ferry = Ferry::Boarding { transport: container };
                }
                member.awaited_by.remove(container);
            }
            assert!(self.boards_live(&self.units()[crate::map::index(index)]), "a live load");
            return Some(action::PREPARE_TO_MOVE);
        }
        let target = Target::location(x, y);
        let walker = self.unit_mut(index);
        walker.goal = Goal { target, ..unit.goal };
        if garrison {
            walker.garrison_into = Some(container);
        } else {
            walker.ferry = Ferry::Boarding { transport: container };
        }
        let after = self.units()[crate::map::index(index)];
        assert!(matches!(after.goal.target, Target::Location { .. }), "a walk to the point");
        assert!(after.garrison_into.is_some() || after.ferry != Ferry::None, "bound aboard");
        Some(action::PREPARE_TO_MOVE)
    }

    /// Whether container `host` still takes unit `index`: alive, on the map, its owner's, and a
    /// building that garrisons it or a transport that can carry it.
    fn takes(&self, host: u32, index: u32, garrison: bool) -> bool {
        assert_ne!(host, index, "a container takes another unit");
        let unit = self.units()[crate::map::index(index)];
        let found = self.units()[crate::map::index(host)];
        if !found.alive || found.held || found.owner != unit.owner {
            return false;
        }
        assert!(unit.alive, "a living passenger");
        if garrison {
            self.kind(unit.owner, unit.class).can_garrison
                && self.kind(found.owner, found.class).garrison_capacity > 0
                && !found.foundation
        } else {
            self.can_carry(host, index)
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Target, action};
    use crate::transport::Ferry;

    /// A waiting garrison load behind a walk: once the walk's goal is done the load comes up,
    /// the citizen walks to the rendezvous tile bound for the building, and a waiting load
    /// whose building is gone is passed over (`advance_goal`, `activate_boarding`).
    #[test]
    fn a_waiting_load_comes_up_as_a_walk_to_its_point() {
        let prepare = |fixture: &mut crate::world::tests::Fixture| {
            fixture.classes[4].garrison_capacity = 2;
            fixture.classes[2].can_garrison = true;
        };
        crate::behavior::with_citizen_script(prepare, |world| {
            let building = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
            let id = world.spawn(1, 2, 2.5, 3.5, None).unwrap();
            let citizen = world.index_of(id).unwrap();
            assert_ne!(world.units()[citizen as usize].action, 0, "a scripted citizen");
            let walk = Goal { target: Target::location(3, 3), player: true, attempts: 0 };
            let board = |container| Goal {
                target: Target::Board {
                    container,
                    x: 6,
                    y: 6,
                    garrison: true,
                    own: crate::behavior::OwnSet::LISTED,
                },
                player: true,
                attempts: 0,
            };
            world.give_order(citizen, walk, false);
            world.append_goal(citizen, board(id + 0x4000));
            world.append_goal(citizen, board(building));
            let start = world.advance_goal(citizen);
            let unit = world.units()[citizen as usize];
            assert_eq!(start, Some(action::PREPARE_TO_MOVE), "a walk");
            assert_eq!(unit.goal.target, Target::location(6, 6), "to the point");
            assert!(unit.goal.player, "still the player's");
            assert_eq!(unit.garrison_into, Some(building), "bound for the building");
            assert_eq!(unit.ferry, Ferry::None, "not a transport's");
            assert!(unit.queued.is_empty(), "nothing left behind");
        });
    }

    /// A passenger's load coming up stays the load whether its transport's own load goal leads
    /// or waits behind an auto waypoint (NeoEE's seed 40004: the passenger's waypoints ended
    /// while the ship still walked its own, and the port made the load a plain walk, which
    /// looked for enemies at every point instead of asking for its container). It stays the load
    /// under a transport bound elsewhere or gone idle too (NeoEE, fleet game 311, tick 8527, is
    /// the idle one): its activation asks nothing of the transport (005eae25, 006159d7,
    /// 00628690), and the script then finds the goal lost, as the transport's order is no load
    /// (00613b44). The passenger is in no set. Nor does its activation put it in one: a clone of an
    /// earlier load comes up in no set under a transport that holds a new load (NeoEE, mixed game
    /// 5001: 05000058's, tick 9,367), and only a passenger awaited still is bound.
    #[test]
    fn a_load_comes_up_live_behind_the_transports_waypoints() {
        with_passenger(comes_up_live);
    }

    /// Runs `test` in a world with a transport and a passenger, both scripted, with their ids.
    fn with_passenger(test: fn(&mut crate::world::World<'_>, u32, u32)) {
        use crate::behavior::loads::tests::{PASSENGER, TRANSPORT, storage, table};
        use crate::behavior::{Behaviors, Stance};
        let (mut idle, mut carrier_storage, mut rider_storage) =
            (storage(4), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(TRANSPORT, &mut carrier_storage),
            table(PASSENGER, &mut rider_storage),
        ];
        let mut fixture = crate::world::tests::Fixture::new();
        let mut carrier = fixture.classes[1];
        carrier.unit_class = crate::transport::KINDS[0];
        (carrier.transport_capacity, carrier.load_range) = (4, 1.5);
        (carrier.attack, carrier.combat_type, carrier.behavior_group) = (0.0, None, 1);
        carrier.garrison_capacity = 5;
        fixture.classes[1].can_garrison = true;
        fixture.classes.push(carrier);
        let transport_class = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture.classes[1].fits[0], fixture.classes[1].population) = (true, 1);
        fixture.classes[1].behavior_group = 2;
        let stances = [Stance::default()];
        let mut world = fixture.world(2);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        let transport = world.spawn(1, transport_class, 9.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        assert!(transport != rider, "two units");
        assert!(world.units()[world.index_of(rider).unwrap() as usize].action != 0, "scripted");
        test(&mut world, transport, rider);
    }

    /// The body of [`a_load_comes_up_live_behind_the_transports_waypoints`].
    fn comes_up_live(world: &mut crate::world::World<'_>, transport: u32, rider: u32) {
        let [host, index] = [transport, rider].map(|id| world.index_of(id).unwrap());
        let goal = |target| Goal { target, player: true, attempts: 0 };
        let load = goal(Target::Load { x: 6, y: 6, passenger: (6, 5), reach: 2 });
        let board = goal(Target::Board {
            container: transport,
            x: 6,
            y: 5,
            garrison: false,
            own: crate::behavior::OwnSet::LISTED,
        });
        let bound = Ferry::Boarding { transport };
        for (behind, awaited) in [(false, true), (true, true), (false, false)] {
            world.unit_mut(host).goal = load;
            world.unit_mut(index).awaited_by = awaited.then_some(transport).into();
            if behind {
                crate::routes::put_behind_waypoint(world.unit_mut(host), (8, 6));
            }
            (world.unit_mut(index).goal, world.unit_mut(index).ferry) = (board, Ferry::None);
            assert_eq!(world.activate_boarding(index), Some(action::PREPARE_TO_MOVE));
            let unit = world.units()[index as usize];
            let ferry = if awaited { bound } else { Ferry::None };
            assert_eq!((unit.goal, unit.ferry), (board, ferry), "live, behind {behind}");
            assert_eq!(unit.awaited_by, None.into(), "in the set once, or in none");
        }
        world.unit_mut(host).chain = crate::routes::Chain::default();
        for order in [goal(Target::location(8, 6)), Goal::default()] {
            world.unit_mut(host).goal = order;
            (world.unit_mut(index).goal, world.unit_mut(index).ferry) = (board, Ferry::None);
            assert_eq!(world.activate_boarding(index), Some(action::PREPARE_TO_MOVE));
            let unit = world.units()[index as usize];
            assert_eq!((unit.goal, unit.ferry), (board, Ferry::None), "live, in no set");
        }
        // The waypoints before the load are dropped as GetNextMoveWaypoint asks
        // GoalIsLoadContainer (the order's answer, 2), and the load is activated: PrepareToMove,
        // whose own conditions are asked at once, whether the transport holds a newer load the
        // passenger is in no set of, or is dead (NeoEE, LAN game 441, tick 19,038).
        for dead in [false, true] {
            world.unit_mut(host).goal = if dead { Goal::default() } else { load };
            world.unit_mut(host).alive = !dead;
            (world.unit_mut(index).goal, world.unit_mut(index).ferry) = (board, Ferry::None);
            world.unit_mut(index).awaited_by = None.into();
            assert_eq!(world.activate_boarding(index), Some(action::PREPARE_TO_MOVE));
            crate::routes::put_behind_waypoint(world.unit_mut(index), (5, 5));
            world.reach_order(index);
            let unit = world.units()[index as usize];
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "activated, dead {dead}");
            assert_eq!(unit.goal.target, board.target, "the load kept, dead {dead}");
            assert_eq!(unit.ferry, Ferry::None, "in no set, dead {dead}");
            assert_eq!(unit.chain.head(&unit.goal), None, "no waypoint leads");
        }
    }

    /// The clone of a garrison's load goal that comes up again puts its citizen in no set
    /// (`Activate` 0061459e enters PrepareToMove and changes neither): one of a goal that ended
    /// is not bound under the goal the building holds now, one the building awaits still is, and
    /// one in the set already stays in it.
    #[test]
    fn a_garrison_s_load_comes_up_in_no_set() {
        with_passenger(|world, building, citizen| {
            let [host, index] = [building, citizen].map(|id| world.index_of(id).unwrap());
            let goal = |target| Goal { target, player: true, attempts: 0 };
            let own = crate::behavior::OwnSet::LISTED;
            let board = Target::Board { container: building, x: 6, y: 5, garrison: true, own };
            world.unit_mut(host).goal =
                goal(Target::Garrison { count: 5, upgrade: None, accepting: true, other: None });
            for (bound, awaited) in [(false, false), (false, true), (true, false)] {
                let unit = world.unit_mut(index);
                unit.goal = goal(board);
                unit.garrison_into = bound.then_some(building);
                unit.awaited_by = awaited.then_some(building).into();
                assert_eq!(world.activate_boarding(index), Some(action::PREPARE_TO_MOVE));
                let unit = world.units()[index as usize];
                let member = (bound || awaited).then_some(building);
                assert_eq!(unit.garrison_into, member, "bound {bound}, awaited {awaited}");
                assert_eq!(unit.awaited_by, None.into(), "in the set once, or in none");
            }
        });
    }

    /// A unit ordered aboard while it stands frozen in its Teleport, on a way with an auto
    /// waypoint, keeps the load when it is lifted: `TakeUnitOffMap_005ef8a8` sets Idle, whose
    /// entry pops the waypoint (005eae25), and the load comes up, always valid (slot 28,
    /// 006159d7). Down again, half a map away, it is still bound for its transport. The port
    /// dropped the load and the unit stood where it came down (NeoEE, epochs game 1203, tick
    /// 18,508). With no waypoint the load itself is the head, and is popped.
    #[test]
    fn a_lifted_unit_keeps_its_load() {
        with_passenger(|world, transport, rider| {
            let [host, index] = [transport, rider].map(|id| world.index_of(id).unwrap());
            let goal = |target| Goal { target, player: true, attempts: 0 };
            let own = crate::behavior::OwnSet::LISTED;
            let board = Target::Board { container: transport, x: 6, y: 5, garrison: false, own };
            world.unit_mut(host).goal =
                goal(Target::Load { x: 6, y: 6, passenger: (6, 5), reach: 2 });
            (world.unit_mut(index).goal, world.unit_mut(index).ferry) =
                (goal(board), Ferry::Boarding { transport });
            world.unit_mut(index).action = action::PREPARE_TO_MOVE;
            crate::routes::put_behind_waypoint(world.unit_mut(index), (4, 4));
            world.set_frozen(index, true);
            world.lift(index);
            let kept = |world: &crate::world::World<'_>| {
                let unit = world.unit(rider).unwrap();
                assert_eq!(unit.goal.target, board, "the load kept");
                assert_eq!(unit.ferry, Ferry::Boarding { transport }, "awaited still");
                assert_eq!(unit.action, action::PREPARE_TO_MOVE, "activated afresh");
                assert_eq!(unit.waypoints_left(), 0, "no path from off the map");
            };
            kept(world);
            assert!(world.unit(rider).unwrap().held, "off the map");
            world.set_down_at(index, (3.5, 3.5));
            world.set_frozen(index, false);
            kept(world);
            world.set_frozen(index, true);
            world.lift(index);
            let unit = world.unit(rider).unwrap();
            assert_eq!((unit.goal, unit.ferry), (Goal::default(), Ferry::None), "popped");
        });
    }

    /// For a unit whose script lacks the passenger actions, which walks the port's way, a
    /// waiting garrison load is not valid, and the next goal comes up, when its rendezvous
    /// tile is off the grid, the unit is inside a container already, its container is gone,
    /// held, another player's or the unit itself, the building has no room or is still a site,
    /// or the unit cannot garrison; valid, it binds the unit to the building and leaves the
    /// container where it is. A refusal changes nothing of the unit (the caller's
    /// `advance_goal` drops the goal).
    #[test]
    fn a_waiting_load_is_refused_when_it_cannot_be_kept() {
        use crate::world::World;
        // What is broken, given the citizen's and the building's ids: classes 5 and 6 are the
        // building with no room and the citizen who cannot garrison.
        type Spoil = fn(&mut World<'_>, u32, u32);
        let cases: [(&str, Spoil, bool); 10] = [
            ("nothing", |_, _, _| {}, true),
            (
                "a unit already inside",
                |w, c, _| w.unit_mut(w.index_of(c).unwrap()).held = true,
                false,
            ),
            ("a held container", |w, _, b| w.unit_mut(w.index_of(b).unwrap()).held = true, false),
            ("a dead container", |w, _, b| w.unit_mut(w.index_of(b).unwrap()).alive = false, false),
            ("another's container", |w, _, b| w.unit_mut(w.index_of(b).unwrap()).owner = 0, false),
            (
                "a building with no room",
                |w, _, b| w.unit_mut(w.index_of(b).unwrap()).class = 5,
                false,
            ),
            ("a site", |w, _, b| w.unit_mut(w.index_of(b).unwrap()).foundation = true, false),
            (
                "a unit that cannot garrison",
                |w, c, _| w.unit_mut(w.index_of(c).unwrap()).class = 6,
                false,
            ),
            (
                "a point off the grid",
                |w, c, b| {
                    let side = u16::try_from(w.map().side()).unwrap();
                    let target = Target::Board {
                        container: b,
                        x: side,
                        y: 6,
                        garrison: true,
                        own: crate::behavior::OwnSet::LISTED,
                    };
                    w.unit_mut(w.index_of(c).unwrap()).goal.target = target;
                },
                false,
            ),
            (
                "itself as the container",
                |w, c, _| {
                    let target = Target::Board {
                        container: c,
                        x: 6,
                        y: 6,
                        garrison: true,
                        own: crate::behavior::OwnSet::LISTED,
                    };
                    w.unit_mut(w.index_of(c).unwrap()).goal.target = target;
                },
                false,
            ),
        ];
        for (name, spoil, valid) in cases {
            crate::behavior::with_citizen_script(
                |fixture| {
                    fixture.classes[4].garrison_capacity = 2;
                    fixture.classes[2].can_garrison = true;
                    let none = crate::classes::Class { garrison_capacity: 0, ..fixture.classes[4] };
                    let shy = crate::classes::Class { can_garrison: false, ..fixture.classes[2] };
                    assert_eq!(fixture.classes.len(), 5, "the fixture's classes");
                    fixture.classes.push(none);
                    fixture.classes.push(shy);
                },
                |world| {
                    let building = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
                    let id = world.spawn(1, 2, 2.5, 3.5, None).unwrap();
                    let citizen = world.index_of(id).unwrap();
                    let target = Target::Board {
                        container: building,
                        x: 6,
                        y: 6,
                        garrison: true,
                        own: crate::behavior::OwnSet::LISTED,
                    };
                    world.unit_mut(citizen).goal = Goal { target, player: true, attempts: 0 };
                    spoil(world, id, building);
                    let before = world.units()[citizen as usize];
                    let started = world.activate_boarding(citizen);
                    let after = world.units()[citizen as usize];
                    assert_eq!(started.is_some(), valid, "{name}");
                    if valid {
                        assert_eq!(after.garrison_into, Some(building), "{name}");
                        assert_eq!(after.goal.target, Target::location(6, 6), "{name}");
                    } else {
                        assert_eq!(after, before, "{name}: a refusal changes nothing");
                    }
                },
            );
        }
    }
}
