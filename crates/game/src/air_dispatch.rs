//! `EEActiveGroup::DispatchGoal` (005dd463)'s own branches for airplanes, the Airport (object
//! 0x42) and carriers (unit kind 15), and the gather's no-op, which the port's plain per-unit
//! orders do not give (`crate::selection_orders` runs the plain order for every other member)
//! **[sure, read from the code of 005dd463, 005e9664, 005f05bd, 004412d4 and 005f5b43]**.
//!
//! A member's branch is chosen in the original's order, each test on a member that takes
//! commands (`+0x335`) unless said otherwise:
//!
//! - **Attack (group action 2001, 0x7d1).** An Airport's three goal queues (3, 2, 1, the port's
//!   `Unit::sorties`) each take the attack: not shifted, each is advanced and emptied
//!   (`AdvanceGoalQueue_005eae25`, `ClearGoalQueue_005e9664`) and takes it
//!   (`PushUnitGoal_005f05bd`), and the Airport enters AirportOpen (13000); shifted, a queue with
//!   no head takes it and one with a head has it appended, and no action is entered. An
//!   airplane (unit class 3) held by an airport or carrier (`+0x1d8`) takes its launch goals
//!   (below). An airplane on the ground (its speed `+0x238` exactly 0, or its height `+0x15c`
//!   that of its tile's lowest corner, `RTSTile+0x10`) has goal queue 0 emptied and the attack
//!   pushed, and enters Takeoff (1000), unless the order is shifted behind a head goal, when it
//!   is appended. A carrier's queue 1 (its airplanes', the port's first sortie) takes the
//!   attack and the carrier enters AirportOpen, unless shifted behind a head there. Every other
//!   member (airplanes in the air among them) takes the plain order, InitialAttackState (2016)
//!   or a priest's conversion.
//! - **Attack ground (2002, 0x7d2),** for a class that attacks the ground (`class+0x5f6`): a
//!   held airplane takes its launch goals; the rest the plain order, PrepareToMove (8000).
//! - **Explore (11002, 0x2afa).** A held airplane takes its launch goals, always replacing. An
//!   Airport's three queues are advanced, emptied and each takes the explore goal at the
//!   Airport's own tile (`+0x3c`, `+0x40` of the copy); the Airport then enters
//!   FindUnexploredArea (11002) and at once AirportOpen (13000). Any other member has queue 0
//!   advanced and the goal pushed and enters 11002, and an airplane on the ground then enters
//!   Takeoff (1000) as well.
//! - **Heal (16001, 0x3e81),** with no `+0x335` test first: a held airplane takes launch goals
//!   to a location at the target's point (`+0x13c`, `+0x14c`, `+0x15c`), not player-initiated
//!   (`EEUGLocation(point, 0, 1)`: `+0x1c` 0, the no-engage byte `+0x30` 1). A member that does
//!   not take commands or cannot take the heal goal (slot 0x70, read from the disassembly as
//!   `CanHealUnit_00630e07(member, target)`: it would heal the target now, so a medic sent to a
//!   whole unit walks there too), but moves (stats `+0xac` above 0), has that location goal
//!   pushed and enters PrepareToMove (8000); the rest take the plain heal order. The port's
//!   members without a script (action 0) are left to the plain order **[port]**.
//!
//! **A held airplane's launch goals** (as the move's, `crate::group_move`): unless the order is
//! shifted and the airplane has a head goal, goal queues 0 and 1 are emptied; the goal is
//! appended to both (`AppendGoal_004412d4`, each a copy, so each is made), which its airport
//! launches it on (`crate::behavior::airports`), and queue 1's timer is started or extended by
//! 1 ms (`StartOrExtendTimer_005f5b43`, [`crate::queue_one`]). A goal
//! appended behind another waits in `crate::queue_tails`, as an Airport's or carrier's appended
//! command does.
//!
//! - **Gather (4004, 0xfa4).** A member whose zone holds the resource and whose head goal
//!   already gathers from it is left alone, shifted or not; the rest take the plain order.
//!
//! Gaps, each the port's plain order: an unscripted member (the port's `action` 0) takes the
//! plain order where the original pushes the heal's location goal; the explore goal's search
//! starts from the member's own tile, as the plain explore's.

use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::selection_orders::{ATTACK, EXPLORE, GATHER, HEAL};
use crate::world::World;

/// The Airport (object 0x42).
const AIRPORT: u16 = 0x42;
/// The airplanes' unit class (`class+0x4b4`).
pub(crate) const AIRPLANE: i32 = 3;
/// The carriers' unit kind (`class+0x4cc`).
const CARRIER_KIND: i32 = 15;
/// Takeoff, an airplane's first action from the ground.
const TAKEOFF: u16 = crate::behavior::aircraft::flight::TAKEOFF;
/// AirportOpen, an Airport's and a carrier's action with commands.
const AIRPORT_OPEN: u16 = crate::behavior::launches::airport::AIRPORT_OPEN;

const _: () = assert!(TAKEOFF == 1000 && AIRPORT_OPEN == 13000, "the original's ids");

impl World<'_> {
    /// `DispatchGoal`'s own branch for member `index` of order `order` (`a` the target, `b`
    /// the shift flag, as `crate::selection_orders::member` reads them): true when it took
    /// the member, false for the plain order.
    pub(crate) fn dispatch_air(
        &mut self,
        player: u8,
        order: u8,
        index: u32,
        (a, b): (u32, u32),
    ) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let taken = match order {
            // A priest's branch (`crate::dispatch_goal`) is tested after the airplanes' and the
            // carriers', as the original's chain tests it.
            ATTACK => {
                self.dispatch_air_attack(player, index, (a, b == 1))
                    || self.dispatch_priest(player, index, (a, b == 1))
            }
            EXPLORE => self.dispatch_air_explore(index),
            HEAL => self.dispatch_air_heal(index, a),
            GATHER => {
                self.gathers_already(index, a) || self.gather_replace(player, index, (a, b == 1))
            }
            _ => false,
        };
        assert!(!taken || matches!(order, ATTACK | EXPLORE | HEAL | GATHER), "only these branch");
        taken
    }

    /// The attack's branches (0x7d1) on target `target`, shifted with `shift`.
    fn dispatch_air_attack(
        &mut self,
        player: u8,
        index: u32,
        (target, shift): (u32, bool),
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some(aimed) = self.look_up(target).copied() else { return false };
        if unit.action == 0 {
            return false;
        }
        let (x, y) = self.anchor(&aimed);
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        let goal = Goal { target: Target::Unit { id: target, tile }, player: true, attempts: 0 };
        let class = *self.class_of(&unit);
        let shifted = shift && unit.goal.is_some();
        let airplane = class.unit_class == AIRPLANE;
        let held = airplane && self.held_airplane(index);
        let grounded = airplane && !held && self.on_the_ground(index) && !shifted;
        let carrier = !airplane && class.unit_kind == CARRIER_KIND;
        if unit.class != AIRPORT && !held && !grounded && !carrier {
            return false;
        }
        // The plain order's own pace (`World::apply_queueable`), which a held unit refuses.
        if !shift {
            self.set_pace(player, unit.id, 0);
        }
        if unit.class == AIRPORT {
            self.airport_commands(index, goal, shift);
        } else if held {
            self.launch_goals(index, goal, shift);
        } else if grounded {
            let given = self.give_copied_order(index, goal, false);
            assert!(given, "a replacing order is given");
            self.enter(index, TAKEOFF);
        } else {
            self.carrier_command(index, goal, shift);
        }
        // Takeoff's entry may end the airplane (no runway under it), so only its slot is kept.
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the member's own slot");
        assert!(aimed.id == target, "the order's target");
        true
    }

    /// The explore's branches (0x2afa).
    fn dispatch_air_explore(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        if unit.action == 0 {
            return false;
        }
        let airplane = self.class_of(&unit).unit_class == AIRPLANE;
        // Read before any goal changes, as the original reads `+0x238` and `+0x15c` first.
        let grounded = airplane && !unit.held && self.on_the_ground(index);
        // `EEMExplore::Execute` (004b6297) makes the goal at the map's corner, no player's order.
        let goal = Goal { target: Target::explore((0, 0)), player: false, attempts: 0 };
        if airplane && self.held_airplane(index) {
            self.launch_goals(index, goal, false);
        } else if unit.class == AIRPORT {
            self.airport_commands(index, goal, false);
            self.enter(index, crate::behavior::explore::FIND_UNEXPLORED_AREA);
            self.enter(index, AIRPORT_OPEN);
        } else if grounded {
            self.order_explore(unit.owner, unit.id, false);
            self.enter(index, TAKEOFF);
        } else {
            return false;
        }
        // Takeoff's entry may end the airplane (no runway under it), as in the attack's branch.
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the member's own slot");
        assert!(!grounded || !unit.held, "an airplane on the ground is out");
        true
    }

    /// The heal's branches (0x3e81) on target `target`.
    fn dispatch_air_heal(&mut self, index: u32, target: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some(aimed) = self.look_up(target).copied() else { return false };
        // A target indoors stands off the map.
        let point = aimed.place_seen();
        let tile = crate::group_move::goal_tile(self.map(), point);
        let place = Point::exact(point[0], point[1], point[2]);
        let location =
            Target::Location { x: tile.0, y: tile.1, point: place, facing: Facing::NONE };
        let goal = Goal { target: location, player: false, attempts: 0 };
        if self.class_of(&unit).unit_class == AIRPLANE && self.held_airplane(index) {
            self.launch_goals(index, goal, false);
        } else if unit.action != 0
            && !(self.commanded(index) && self.healable(&unit, &aimed))
            && self.top_speed_of(&unit) > 0.0
        {
            self.push_goal(index, goal, false);
            self.enter(index, action::PREPARE_TO_MOVE);
        } else {
            return false;
        }
        assert!(!goal.player, "the heal's walk is not the player's own goal");
        assert!(self.units()[crate::map::index(index)].alive, "a living member");
        true
    }

    /// The gather's no-op (4004, 0xfa4, 005dd7b9): a member that takes commands, whose zone
    /// holds the resource's anchor tile (`IsTileInUnitZone_004256be`) and whose head goal
    /// already gathers from `resource` (`EEUGGather`'s `+0x38`), is left as it is, shifted or
    /// not; it keeps its action and its place.
    fn gathers_already(&self, index: u32, resource: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some(aimed) = self.look_up(resource) else { return false };
        let same =
            matches!(unit.goal.target, Target::Gather { resource: Some(r), .. } if r == resource);
        if unit.action == 0 || !same {
            return false;
        }
        let size = self.class_of(aimed).tile_size.clamp(1, 16);
        let tile = aimed.corner(size);
        let inside = self.tile_in_unit_zone(&unit, tile);
        assert!(unit.goal.is_some(), "a head goal");
        assert!(aimed.id == resource, "the order's resource");
        inside
    }

    /// The attack ground's branch (0x7d2) for `player`'s unit `unit` at `tile`, shifted with
    /// `shift`: a held airplane of a class that attacks the ground takes its launch goals. True
    /// when it took the order.
    pub(crate) fn attack_ground_held(
        &mut self,
        player: u8,
        unit: u32,
        tile: (u16, u16),
        shift: bool,
    ) -> bool {
        let Some(index) = self.selectable(player, unit) else { return false };
        let member = self.units()[crate::map::index(index)];
        let class = *self.class_of(&member);
        let side = self.map().side();
        let on_map = u32::from(tile.0) < side && u32::from(tile.1) < side;
        if !member.held || member.action == 0 || !class.can_attack_ground || !on_map {
            return false;
        }
        if class.unit_class != AIRPLANE || !self.held_airplane(index) {
            return false;
        }
        let goal = Goal { target: self.ground_target(player, tile), player: true, attempts: 0 };
        self.launch_goals(index, goal, shift);
        assert!(self.units()[crate::map::index(index)].held, "still inside until launched");
        assert!(class.can_attack_ground, "only a class that can");
        true
    }

    /// Whether airplane `index` is on the ground (0x7d1 and 0x2afa's test): its speed
    /// (`+0x238`) exactly 0, or its height (`+0x15c`) that of its tile's lowest corner
    /// (`RTSTile+0x10`).
    pub(crate) fn on_the_ground(&self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let (x, y) = unit.tile();
        let side = self.map().side();
        let corner = (x < side && y < side).then(|| self.map().lowest(x, y));
        #[allow(clippy::float_cmp, reason = "the original compares the floats exactly")]
        let grounded = !unit.held && (unit.speed == 0.0 || corner.is_some_and(|c| unit.z == c));
        assert!(!grounded || !unit.held, "an airplane out");
        assert!(corner.is_some() || x >= side || y >= side, "a tile on the map has a corner");
        grounded
    }

    /// A held airplane's launch goals (see the module): `goal` in goal queues 0 and 1, both
    /// emptied first unless `shift` and the airplane has a head goal; queue 1's timer extended
    /// by 1 ms.
    pub(crate) fn launch_goals(&mut self, index: u32, goal: Goal, shift: bool) {
        let unit = self.units()[crate::map::index(index)];
        if !shift || !unit.goal.is_some() {
            self.clear_goals(index);
            self.queue_one_clear(index);
        }
        self.append_copied_goal(index, goal);
        // The second copy is a goal of its own.
        self.queue_one_append(index, goal);
        self.queue_one_timer(index, crate::queue_one::MOVE_MILLISECONDS);
        let after = self.units()[crate::map::index(index)];
        assert!(self.queue_one_held(&after), "queue 1 holds a goal");
        assert!(after.goal.is_some(), "somewhere to go");
        assert!(after.held, "still inside until launched");
    }

    /// An Airport's three command queues (3, 2, 1: `Unit::sorties`) take `goal`: not shifted,
    /// each is emptied, its Idle airplanes let go from the takeoff queue
    /// (`ClearGoalQueue_005e9664`), and takes it, and the Airport enters AirportOpen; shifted,
    /// each has it appended, first in an empty queue, and no action is entered.
    pub(crate) fn airport_commands(&mut self, index: u32, goal: Goal, shift: bool) {
        for kind in (0..3).rev() {
            if shift {
                let _ = self.append_sortie(index, kind, goal);
            } else {
                self.replace_sorties(index, kind, goal);
            }
        }
        if !shift && self.units()[crate::map::index(index)].action != 0 {
            self.enter(index, AIRPORT_OPEN);
        }
        let airport = self.units()[crate::map::index(index)];
        assert!(airport.sorties.iter().all(Goal::is_some), "every queue holds a goal");
        assert!(shift || airport.sorties.iter().all(|s| *s == goal), "the new goal");
    }

    /// A carrier's queue 1 (its airplanes' commands, the port's first sortie) takes `goal`: not
    /// `shift`, emptied first and its Idle fighters let go (`ClearGoalQueue_005e9664(1)`);
    /// shifted, behind what it holds, which leaves the carrier's action alone. It enters
    /// AirportOpen when the goal heads the queue.
    pub(crate) fn carrier_command(&mut self, index: u32, goal: Goal, shift: bool) {
        let heads = if shift {
            self.append_sortie(index, 0, goal)
        } else {
            self.replace_sorties(index, 0, goal);
            true
        };
        if heads && self.units()[crate::map::index(index)].action != 0 {
            self.enter(index, AIRPORT_OPEN);
        }
        let carrier = self.units()[crate::map::index(index)];
        assert!(carrier.sorties[0].is_some(), "a command held");
        assert!(!heads || carrier.sorties[0] == goal, "the head");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{AIRPORT_OPEN, TAKEOFF};
    use crate::behavior::aircraft::tests::{land_one, spawn_circling, until, with_airfield_and};
    use crate::behavior::{Goal, Target, action};
    use crate::command::{Action, Command};
    use crate::group_move::{FIRST, LAST, QUEUED};
    use crate::selection_orders::{ATTACK, EXPLORE, GATHER, HEAL};
    use crate::world::World;

    /// `Airport.tai`'s launches, as `crate::behavior::launches`' tests use them.
    const SCRIPT: &[u8] = b"Idle { AirplaneAvailableToLaunch true(AirportOpen) }
AirportOpen { AirplaneAvailableToLaunch true(WaitForTakeoffClearance) }
WaitForTakeoffClearance {
  TakeoffClearanceGranted true(LaunchNextAirplane)
  NoLaunchRequests true(AirportOpen)
}
LaunchNextAirplane { LaunchedAirplane true(AirportOpen) }
";

    /// An attack goal on `target` at its tile, the player's own.
    fn attack(world: &World<'_>, target: u32) -> Goal {
        let (x, y) = world.unit(target).unwrap().tile();
        let tile = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
        Goal { target: Target::Unit { id: target, tile }, player: true, attempts: 0 }
    }

    /// An attack ordered on the selection (`EEMAttackUnit`, 0x4c) that lists a landed
    /// airplane (005dd463's 0x7d1 held branch): goal queues 0 and 1 take the attack and queue
    /// 1's timer starts at 1 ms, the airplane stays inside, and its airport launches it on the
    /// attack. Before, the order refused a held unit and the airplane stayed in.
    #[test]
    fn an_attack_launches_a_held_airplane() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let owner = world.unit(plane).unwrap().owner;
            let marks = FIRST | LAST;
            let action = Action::Member { order: ATTACK, unit: plane, a: enemy, b: 0, marks };
            let tick = world.tick();
            world.submit(Command { tick, player: owner, sequence: 0, action }).unwrap();
            world.step();
            let unit = *world.unit(plane).unwrap();
            let goal = attack(world, enemy);
            // Its airport chose it in the same tick, which empties queue 0 for queue 1's copy.
            assert_eq!(unit.queue_one, goal, "queue 1 holds the attack");
            assert!(unit.held && !unit.goal.is_some(), "chosen, not yet out");
            assert_eq!(unit.queue_one_timer.map(|t| t.1), Some(1), "a 1 ms timer");
            assert!(until(world, 20, |w| !w.unit(plane).unwrap().held), "launched");
            let out = *world.unit(plane).unwrap();
            assert!(matches!(out.goal.target, Target::Unit { id, .. } if id == enemy));
        });
    }

    /// A game saved while a hurt airplane waits inside its airport with an order goes on as the
    /// one it was saved from: once healed, the airplane leaves in as many ticks, for the same
    /// place (`Save` 005e6c29 writes every unit's goal queues, `Restore` 005e191d reads them).
    #[test]
    fn a_held_airplane_s_order_outlives_a_save() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let full = world.unit(plane).unwrap().hit_points;
            world.unit_mut(index).hit_points = full - 1;
            let goal = Goal { target: Target::location(8, 6), player: true, attempts: 0 };
            world.launch_goals(index, goal, false);
            (0..5).for_each(|_| world.step());
            assert!(world.unit(plane).unwrap().held, "hurt, it waits inside");
            let identity =
                crate::save_player::Identity { name: b"", color: [0.0; 3], civilization_name: b"" };
            let shown = crate::save_player::Presentation::INITIAL;
            let seat = crate::save_players::Seat { identity, shown };
            let seats = std::vec![seat; usize::from(world.player_count())];
            let (mut room, mut bytes) = (std::vec![0; 1 << 17], std::vec![0; 1 << 17]);
            let length = world.write_players(None, (&seats, 1), &mut room, &mut bytes).unwrap();
            let leaves = |world: &mut World<'_>| {
                let index = world.index_of(plane).unwrap();
                world.unit_mut(index).hit_points = full;
                let mut waited = 0;
                while world.unit(plane).unwrap().held && waited < 200 {
                    world.step();
                    waited += 1;
                }
                (waited, world.unit(plane).unwrap().goal.target)
            };
            let played = leaves(world);
            assert!(played.0 < 200, "healed, it leaves");
            with_airfield_and(SCRIPT, |again| {
                let chunk = &bytes[..crate::map::index(length)];
                crate::original::load(again, chunk, None, None).unwrap();
                let held = again.unit(plane).unwrap();
                assert!(held.held && held.goal.is_some(), "inside, with its order: {held:?}");
                assert_eq!(leaves(again), played, "as the game it was saved from");
            });
        });
    }

    /// An attack's goal keeps a building's own tile, its footprint's low corner (`+0x1c`,
    /// `+0x20`, which 005dd463's 0x7d1 reads), not the one under its middle.
    #[test]
    fn an_attack_on_a_building_keeps_its_low_corner() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = land_one(world);
            let enemy = world.spawn(2, 6, 9.0, 7.0, None).unwrap();
            let building = *world.unit(enemy).unwrap();
            let corner = world.anchor(&building);
            assert_ne!(corner, building.tile(), "two tiles wide");
            let index = world.index_of(plane).unwrap();
            assert!(world.dispatch_air(1, ATTACK, index, (enemy, 0)), "a held airplane's");
            let tile = (u16::try_from(corner.0).unwrap(), u16::try_from(corner.1).unwrap());
            let target = Target::Unit { id: enemy, tile };
            assert_eq!(world.unit(plane).unwrap().queue_one.target, target, "its corner");
        });
    }

    /// An attack shifted behind a held airplane's head goal is appended to queues 0 and 1,
    /// behind the goal each held, and the timer grows by another millisecond.
    #[test]
    fn a_shifted_attack_is_appended_behind_a_held_airplane_s_goal() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let index = world.index_of(plane).unwrap();
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let first =
                Goal { target: Target::location(tile.0, tile.1), player: true, attempts: 0 };
            world.launch_goals(index, first, false);
            assert!(world.dispatch_air(1, ATTACK, index, (enemy, 1)), "a held airplane's");
            let unit = *world.unit(plane).unwrap();
            assert_eq!((unit.goal, unit.queue_one), (first, first), "the first goal leads");
            assert_eq!(world.goals_queued(&unit), [attack(world, enemy)], "the attack behind");
            assert!(world.tail_goals(plane, 1).eq([attack(world, enemy)]), "in queue 1 too");
            assert_eq!(unit.queue_one_timer.map(|t| t.1), Some(2), "1 ms more");
        });
    }

    /// An Airport's commands for an attack (0x7d1, object 0x42, which the test classes do not
    /// number): all three take it and the Airport enters AirportOpen; shifted, the commands it
    /// holds stay; not shifted, all three are replaced.
    #[test]
    fn an_airport_takes_an_attack_as_its_commands() {
        with_airfield_and(SCRIPT, |world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let other = world.spawn(2, 2, 8.5, 7.5, Some(10)).unwrap();
            let index = world.index_of(airport).unwrap();
            world.airport_commands(index, attack(world, enemy), false);
            let host = *world.unit(airport).unwrap();
            assert_eq!(host.sorties, [attack(world, enemy); 3], "every command");
            assert_eq!(host.action, AIRPORT_OPEN, "open");
            world.airport_commands(index, attack(world, other), true);
            assert_eq!(world.unit(airport).unwrap().sorties, [attack(world, enemy); 3], "kept");
            let behind = |w: &World<'_>, k| w.tail_goals(airport, k).collect::<std::vec::Vec<_>>();
            assert!((1..=3).all(|k| behind(world, k) == [attack(world, other)]), "behind each");
            world.airport_commands(index, attack(world, other), false);
            assert_eq!(world.unit(airport).unwrap().sorties, [attack(world, other); 3]);
            assert!((1..=3).all(|k| behind(world, k).is_empty()), "what waited is gone");
        });
    }

    /// An airplane on the ground (speed 0) ordered to attack has queue 0 replaced and enters
    /// Takeoff (0x7d1's 1000); one in the air is left to the plain order.
    #[test]
    fn an_airplane_on_the_ground_takes_off_to_attack() {
        with_airfield_and(SCRIPT, |world| {
            let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let index = world.index_of(plane).unwrap();
            (world.unit_mut(index).speed, world.unit_mut(index).z) = (0.25, 3.0);
            assert!(!world.on_the_ground(index), "flying");
            assert!(!world.dispatch_air(1, ATTACK, index, (enemy, 0)), "the plain order");
            world.unit_mut(index).speed = 0.0;
            assert!(world.on_the_ground(index), "stopped");
            assert!(world.dispatch_air(1, ATTACK, index, (enemy, 0)), "the airplane's branch");
            // Off a runway, Takeoff's entry may end it; alive, it holds the attack alone.
            let unit = world.units()[index as usize];
            assert!(!unit.alive || unit.goal == attack(world, enemy), "the attack alone");
            assert!(unit.queued.is_empty(), "queue 0 emptied first");
            assert_ne!(unit.action, action::INITIAL_ATTACK_STATE, "Takeoff ({TAKEOFF}) first");
        });
    }

    /// Two Idle airplanes on the ground, whose owner has no Airport, crash as any order sends
    /// them off (Takeoff's entry, 005fbba0): the first dies while its group's order is still
    /// being carried out, and the order goes on to the second. Every order a person may give
    /// them ends so, or leaves them as they were.
    #[test]
    fn airplanes_that_crash_inside_an_order_do_not_stop_it() {
        use crate::selection_orders::{ADD_PATROL_POINT, ATTACK_GROUND};
        let member = |order, unit, a, b, marks| Action::Member { order, unit, a, b, marks };
        let mut crashed = 0;
        for case in 0u32..14 {
            with_airfield_and(SCRIPT, |world| {
                let planes = [6.5f32, 7.5].map(|x| world.spawn(1, 5, x, 6.5, None).unwrap());
                let enemy = world.spawn(2, 2, 8.5, 8.5, Some(10)).unwrap();
                for plane in planes {
                    let index = world.index_of(plane).unwrap();
                    world.unit_mut(index).action = action::IDLE;
                }
                let shift = case % 2;
                for (at, unit) in (0u32..).zip(planes) {
                    let marks = if at == 0 { FIRST } else { LAST };
                    let action = match case / 2 {
                        0 => Action::GroupMove {
                            unit,
                            x: 3.5f32.to_bits(),
                            y: 3.5f32.to_bits(),
                            yaw: 0,
                            settings: u16::from(marks | if shift == 1 { QUEUED } else { 0 }),
                        },
                        1 => member(ATTACK, unit, enemy, shift, marks),
                        2 => member(EXPLORE, unit, 0, 0, marks),
                        3 => member(HEAL, unit, planes[0], 0, marks),
                        4 => member(ATTACK_GROUND, unit, 3, 3, marks),
                        5 => member(ADD_PATROL_POINT, unit, 3, 3, marks),
                        _ => Action::SetRally { building: unit, tile: (3, 3), target: u32::MAX },
                    };
                    let (tick, sequence) = (world.tick(), at);
                    let _ = world.submit(Command { tick, player: 1, sequence, action });
                }
                world.step();
                let dead = planes.iter().filter(|p| world.unit(**p).is_none_or(|u| !u.alive));
                crashed += u32::from(dead.count() == 2);
                world.step();
            });
        }
        assert!(crashed >= 6, "the orders that take off crash both: {crashed}");
    }

    /// Explore (0x2afa) on a landed airplane gives it launch goals to explore from, in goal
    /// queues 0 and 1, and leaves its airport's commands alone.
    #[test]
    fn explore_launches_a_held_airplane_and_sets_an_airport_s_commands() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = land_one(world);
            let index = world.index_of(plane).unwrap();
            assert!(world.dispatch_air(1, EXPLORE, index, (0, 0)), "a held airplane's");
            let unit = *world.unit(plane).unwrap();
            assert!(matches!(unit.goal.target, Target::Explore { .. }), "an explore goal");
            assert_eq!(unit.queue_one, unit.goal, "queue 1 too");
            let host = *world.unit(airport).unwrap();
            assert!(host.sorties.iter().all(|s| !s.is_some()), "its commands untouched");
        });
    }

    /// The computer player's scout parked in its Airport takes the explore goal itself
    /// (0047bba6: the head goal pushed, the action 11002), where the plain order refuses a held
    /// flier; queue 1 is left alone, unlike a player's order's. The place it picks off the grid
    /// costs two draws, as NeoEE's in mixed game 5105 at tick 11,101.
    #[test]
    fn a_parked_scout_takes_its_explore_goal() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let before = *world.unit(plane).unwrap();
            world.order_explore(1, plane, false);
            assert_eq!(world.unit(plane).unwrap().goal, before.goal, "the plain order refuses it");
            world.explore_from(index, false);
            let unit = *world.unit(plane).unwrap();
            assert!(unit.held, "still parked");
            assert!(matches!(unit.goal.target, Target::Explore { .. }), "an explore goal");
            assert!(!unit.goal.player, "not a player's order");
            assert_eq!(unit.action, crate::behavior::explore::FIND_UNEXPLORED_AREA);
            assert_eq!(unit.queue_one, before.queue_one, "queue 1 as it was");
        });
    }

    /// Heal (0x3e81) on a member that cannot heal but moves walks it to the target's point,
    /// a goal not the player's own, in PrepareToMove; a landed airplane takes the same walk as
    /// its launch goals.
    #[test]
    fn heal_walks_a_non_healer_to_its_target() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = land_one(world);
            let friend = world.spawn(1, 2, 8.25, 7.75, Some(10)).unwrap();
            let flier = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(flier).unwrap();
            assert!(world.dispatch_air(1, HEAL, index, (friend, 0)), "a non-healer walks");
            let unit = *world.unit(flier).unwrap();
            let Target::Location { x, y, point, .. } = unit.goal.target else { panic!("a walk") };
            assert_eq!((x, y), (8, 7), "the target's tile");
            assert_eq!(point.at((x, y)), (8.25, 7.75), "its point");
            assert!(!unit.goal.player, "not the player's own");
            let held = world.index_of(plane).unwrap();
            assert!(world.dispatch_air(1, HEAL, held, (friend, 0)), "a held airplane's");
            let inside = *world.unit(plane).unwrap();
            let walk = unit.goal.target;
            assert_eq!((inside.goal.target, inside.queue_one.target), (walk, walk), "the walk");
            assert!(!inside.goal.player && !inside.queue_one.player, "not the player's");
        });
    }

    /// A gather on the resource a member already gathers from leaves it alone (0xfa4); another
    /// resource in its zone is the replace's (`crate::dispatch_goal`).
    #[test]
    fn a_gather_on_the_same_resource_is_left_alone() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let tree = world.spawn(0, 3, 8.5, 7.5, None).unwrap();
        let other = world.spawn(0, 3, 9.5, 5.5, None).unwrap();
        assert!(world.dispatch_air(1, GATHER, index, (tree, 0)), "the replace gives it");
        world.order_gather(1, citizen, tree);
        let before = *world.unit(citizen).unwrap();
        assert!(world.dispatch_air(1, GATHER, index, (tree, 0)), "the same tree");
        assert!(world.dispatch_air(1, GATHER, index, (tree, 1)), "shifted too");
        assert_eq!(*world.unit(citizen).unwrap(), before, "left as it was");
        assert!(world.dispatch_air(1, GATHER, index, (other, 0)), "another tree: the replace");
    }
}
