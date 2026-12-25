//! The airport's script (`Airport.tai`; `notes/actions.md` 11.1): an airport launches the
//! airplanes it holds through three actions, one step a tick. Idle opens the airport
//! (AirportOpen 13000) when an airplane is available to launch; AirportOpen, finding one again,
//! waits for its takeoff clearance (WaitForTakeoffClearance 13001, whose entry asks the air
//! traffic control for a takeoff); once the control has cleared it at the front of the takeoff
//! queue, LaunchNextAirplane (13002) puts it on the runway, and the airport opens again. The
//! entries are `EEUCBuilding::EnterAction` (00601204) and the conditions
//! `EEUCBuilding::EvaluateCondition` (00601a4b) and its slot 55
//! (`AirplaneAvailableToLaunch_00600a5c`).
//!
//! A building's entries also differ from the base class's in two places this module keeps:
//! PrepareToMove plans nothing for a building (but unit kind 15, the carriers, which sail), and
//! TrackEnemyUnit has no entry. SearchForSecondaryTarget's entry for a building looks round its
//! attack goal's target for a building to attack instead (`FUN_00600f60`).
//!
//! An airplane is available with a goal of its own, or, a person's, with a command of the
//! airport's for its kind; a computer's never takes the airport's commands (00600ab5). Carriers have a script of their own with the same conditions (`aircraft carrier.tai`),
//! choose an airplane by their own rule ([`World::naval_building_launches`]) and launch it along
//! their decks (`crate::behavior::carriers`).
//! A human's airplane takes no command of the airport's while the command's owner,
//! the airport's, is in the shift mode (`FUN_005f5b1c` on the command, its unit's owner's
//! `+0xb49`; `Action::ShiftMode`), as the original's human branch reads it.

use super::{Target, action};
use crate::motion::NAVAL_BUILDING;
use crate::transport::Ferry;
use crate::world::World;

/// The airport's action ids (`FUN_00619030`).
pub mod airport {
    pub const AIRPORT_OPEN: u16 = 13000;
    pub const WAIT_FOR_TAKEOFF_CLEARANCE: u16 = 13001;
    pub const LAUNCH_NEXT_AIRPLANE: u16 = 13002;
}

/// The airport's actions, for [`super::scriptable_action`].
pub(super) const AIRPORT_ACTIONS: [u16; 3] =
    [airport::AIRPORT_OPEN, airport::WAIT_FOR_TAKEOFF_CLEARANCE, airport::LAUNCH_NEXT_AIRPLANE];

// The airport's condition ids (`FUN_00617cfc`).
const AIRPLANE_AVAILABLE_TO_LAUNCH: u16 = 13000;
const TAKEOFF_CLEARANCE_GRANTED: u16 = 13001;
const LAUNCHED_AIRPLANE: u16 = 13002;
const NO_LAUNCH_REQUESTS: u16 = 13003;
/// The one unit kind (`class+0x4cc`, `dbobjects` 0x224) whose PrepareToMove runs the base entry
/// (case 8000, 006012e9): the carriers'.
const MOVING_BUILDING_KIND: i32 = crate::selection_orders::CARRIER_KIND;
/// The rings a building's secondary target search walks round the old target (`FUN_00600f60`:
/// 1 to 0x13).
const SECONDARY_RINGS: u32 = 19;

impl World<'_> {
    /// The airport's conditions (13000 to 13003), for any unit; `None` for every other id.
    pub(super) fn airport_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        if !(AIRPLANE_AVAILABLE_TO_LAUNCH..=NO_LAUNCH_REQUESTS).contains(&id) {
            return None;
        }
        let unit = self.units()[crate::map::index(index)];
        if !self.serves_air_traffic(&unit) {
            // An airport not finished, frozen or held: nothing to launch.
            return Some(id == LAUNCHED_AIRPLANE || id == NO_LAUNCH_REQUESTS);
        }
        let holds = match id {
            AIRPLANE_AVAILABLE_TO_LAUNCH => self.airplane_available(index),
            TAKEOFF_CLEARANCE_GRANTED => self.takeoff_clearance_granted(index),
            LAUNCHED_AIRPLANE => true,
            _ => self.takeoff_queue_length(index) == 0 || unit.launch.is_none(),
        };
        assert!(self.units()[crate::map::index(index)].alive, "conditions never kill");
        assert!(!holds || id != AIRPLANE_AVAILABLE_TO_LAUNCH || self.chosen(index).is_some());
        Some(holds)
    }

    /// A building's entries that differ from the base class's (`EEUCBuilding::EnterAction`
    /// 00601204): the airport's three, SearchForSecondaryTarget, PrepareToMove and
    /// TrackEnemyUnit. `None` for any other unit or action; `Some(next)` when handled.
    pub(super) fn building_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        // Airports are buildings in the data; a test's may borrow another unit class.
        if !crate::units::is_building(class) && !class.airport {
            return None;
        }
        let airport = self.serves_air_traffic(&unit);
        match entered {
            airport::AIRPORT_OPEN => self.unit_mut(index).launch = None,
            airport::WAIT_FOR_TAKEOFF_CLEARANCE if airport => {
                if let Some(plane) = self.chosen(index) {
                    // Asked of the control of the airplane's own kind and owner, which refuses an
                    // airport it does not list: a carrier's airplane inside an Airport. The
                    // answer is not looked at (0060133f), so the airport opens again and
                    // chooses the same airplane, tick after tick.
                    self.request(plane, index, super::airports::traffic::TAKEOFF);
                }
            }
            airport::LAUNCH_NEXT_AIRPLANE if airport => {
                if let Some(plane) = self.chosen(index) {
                    self.put_on_runway(index, plane);
                }
            }
            super::aircraft::flight::SEARCH_FOR_SECONDARY_TARGET => {
                self.building_secondary_target(index);
            }
            action::PREPARE_TO_MOVE if class.unit_kind != MOVING_BUILDING_KIND => {}
            action::TRACK_ENEMY_UNIT => {}
            airport::WAIT_FOR_TAKEOFF_CLEARANCE | airport::LAUNCH_NEXT_AIRPLANE => {}
            _ => return None,
        }
        assert!(self.units()[crate::map::index(index)].alive, "an entry never kills here");
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "no switch");
        Some(None)
    }

    /// The airplane the airport has chosen (`+0x294`), by index, when the airport still holds
    /// it (`FindOccupantById_005ec40d`).
    fn chosen(&self, index: u32) -> Option<u32> {
        let host = self.units()[crate::map::index(index)];
        let plane = host.launch.and_then(|id| self.index_of(id))?;
        let inside =
            self.units()[crate::map::index(plane)].ferry == (Ferry::Carried { transport: host.id });
        assert!(plane != index, "an airport holds no itself");
        assert!(host.launch.is_some(), "a choice was made");
        inside.then_some(plane)
    }

    /// AirplaneAvailableToLaunch (13000, `AirplaneAvailableToLaunch_00600a5c`): the first
    /// airplane the airport holds, in the order they came in, that has its full hit points and
    /// somewhere to go (a goal of its own, or, for a human's airplane alone, a command of the
    /// airport's for its kind while the airport's owner is not in the shift mode) becomes the
    /// airport's choice.
    fn airplane_available(&mut self, index: u32) -> bool {
        let host = self.units()[crate::map::index(index)];
        let naval = self.class_of(&host).unit_class == NAVAL_BUILDING;
        let carried = Ferry::Carried { transport: host.id };
        let mut first: Option<(u32, u32)> = None;
        for (at, plane) in self.marked(crate::rosters::Mark::Carried) {
            if !plane.alive || plane.ferry != carried || plane.action == 0 {
                continue;
            }
            let class = self.kind(plane.owner, plane.class);
            let wanted = if naval {
                self.naval_building_launches(&host, plane)
            } else {
                let sortie = host.sorties[super::airports::sortie_kind(class.family)];
                // Only a person's airplane asks the airport's queues (00600ab5).
                let commanded = sortie.is_some()
                    && self.is_human(plane.owner)
                    && !self.players[usize::from(host.owner)].shift_mode;
                // An airplane whose queue 1 holds a goal is taken whatever else it has.
                plane.goal.is_some() || commanded || self.queue_one_held(plane)
            };
            let ready = plane.hit_points == class.hit_points && wanted;
            if ready && first.is_none_or(|(_, boarded)| plane.boarded < boarded) {
                first = Some((at, plane.boarded));
            }
        }
        let Some((plane, _)) = first else { return false };
        let id = self.units()[crate::map::index(plane)].id;
        self.unit_mut(index).launch = Some(id);
        // A person's airplane drops its head goal (00600b68, `+0x341` never set for one); one
        // whose queue 1 holds a goal empties its queue 0 (00600b98..00600bd3), which the
        // launch fills with queue 1's copies (`crate::queue_one`).
        let chosen = self.units()[crate::map::index(plane)];
        // A carrier's rule (0060697e) only chooses.
        let person = !naval && self.is_human(chosen.owner) && chosen.goal.is_some();
        if person || (!naval && self.queue_one_held(&chosen)) {
            self.clear_goals(plane);
        }
        // One whose queue 1 an explore goal heads enters FindUnexploredArea (00600bd8, its goal
        // read before), which finds nothing to pick for with queue 0 empty, so only its action
        // changes: no longer Idle, it keeps its place in the takeoff queue when its airport's
        // commands are cleared.
        let explores = matches!(self.queue_one_goals(&chosen).0[0].target, Target::Explore { .. });
        if !naval && explores {
            self.enter(plane, super::explore::FIND_UNEXPLORED_AREA);
        }
        assert!(!self.units()[crate::map::index(plane)].goal.is_some() || !person, "dropped");
        assert_eq!(self.chosen(index), Some(plane), "the choice is held inside");
        assert!(self.units()[crate::map::index(plane)].held, "a held airplane");
        true
    }

    /// Whether a naval building (a carrier, unit class 21) launches `plane`, which it holds at
    /// full hit points (`EEUCNavalBuilding::HasQueuedShipGoal_0060697e`, its slot 55): a
    /// person's airplane when the front of its goal queue 1, or else of the carrier's own (the
    /// orders given to the carrier's airplanes, whatever their family), is an attack, a location
    /// or an exploration; failing that, with a computer playing the carrier's owner
    /// (`player+0x9b4`), an airplane with a head goal. The shift mode is not asked.
    fn naval_building_launches(
        &self,
        host: &crate::units::Unit,
        plane: &crate::units::Unit,
    ) -> bool {
        assert_eq!(plane.ferry, Ferry::Carried { transport: host.id }, "an airplane it holds");
        let flown = |target: &Target| {
            matches!(target, Target::Unit { .. } | Target::Location { .. } | Target::Explore { .. })
        };
        if self.is_human(plane.owner) {
            let (waiting, count) = self.queue_one_goals(plane);
            if (count > 0 && flown(&waiting[0].target)) || flown(&host.sorties[0].target) {
                return true;
            }
        }
        let launches = !self.is_human(host.owner) && plane.goal.is_some();
        assert!(!launches || plane.goal.is_some(), "somewhere to go");
        launches
    }

    /// TakeoffClearanceGranted (13001): the chosen airplane's clearance (`u+0x336`). An
    /// airplane no longer inside is forgotten and leaves this airport's queues
    /// (`EEAirTrafficControl::RemoveFromQueues`).
    fn takeoff_clearance_granted(&mut self, index: u32) -> bool {
        let host = self.units()[crate::map::index(index)];
        let Some(id) = host.launch else { return false };
        if let Some(plane) = self.chosen(index) {
            return self.units()[crate::map::index(plane)].cleared;
        }
        self.unit_mut(index).launch = None;
        if let Some(gone) = self.index_of(id) {
            self.leave_airport(gone, host.id);
        }
        assert!(self.units()[crate::map::index(index)].launch.is_none(), "forgotten");
        assert!(host.alive, "a living airport asks");
        false
    }

    /// SearchForSecondaryTarget's entry for a building (case 0x3f9, `FUN_00600f60`): with an
    /// attack goal whose target is still known, the rings round the target's tile, nearest
    /// first, are searched for a living building that may be targeted, which becomes the
    /// goal's target (`EEUGAttackUnit::SetTarget_0060b544`). The owner is not looked at. A
    /// building is met on any tile of its footprint, and a tile's list is walked newest first.
    fn building_secondary_target(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Unit { id, .. } = unit.goal.target else { return };
        let Some(old) = self.named_slot(id) else { return };
        let centre = self.region_tile(old);
        let side = i64::from(self.map().side());
        let mut listed = crate::lookup::tile_units();
        for ring in 1..=SECONDARY_RINGS {
            for step in 0..8 * ring {
                let (dx, dy) = crate::computer::build::square_ring(ring, step);
                let (x, y) = (i64::from(centre.0) + dx, i64::from(centre.1) + dy);
                if !(0..side).contains(&x) || !(0..side).contains(&y) {
                    continue;
                }
                let tile = (u32::try_from(x).expect("on it"), u32::try_from(y).expect("on it"));
                let on = self.listed_on(tile, &mut listed);
                let found = listed[..on].iter().copied().find(|at| {
                    let u = &self.units()[crate::map::index(*at)];
                    let class = self.class_of(u);
                    u.alive
                        && !u.held
                        && u.hit_points >= 1
                        && crate::units::is_building(class)
                        && crate::struck::targetable(class.unit_class, u.class)
                });
                if let Some(found) = found {
                    let (x, y) = self.region_tile(found);
                    let small = |v: i32| u16::try_from(v).expect("a tile of the map");
                    let id = self.units()[crate::map::index(found)].id;
                    let target = Target::Unit { id, tile: (small(x), small(y)) };
                    self.unit_mut(index).goal.target = target;
                    return;
                }
            }
        }
        assert!(matches!(unit.goal.target, Target::Unit { .. }), "an attack goal searched");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::aircraft::tests::{until, with_airfield_and, with_airfield_as};
    use super::super::{Goal, Target};
    use super::airport;
    use crate::world::World;

    /// `Airport.tai` without its include: the launches.
    const SCRIPT: &[u8] =
        b"Idle { anyof(EnemyUnitSpotted,AirplaneAvailableToLaunch) true(AirportOpen) }
AirportOpen {
  anyof(EnemyUnitDestroyed,UnitNotOnMap) true(SearchForSecondaryTarget)
  AirplaneAvailableToLaunch true(WaitForTakeoffClearance)
}
WaitForTakeoffClearance {
  TakeoffClearanceGranted true(LaunchNextAirplane)
  NoLaunchRequests true(AirportOpen)
}
LaunchNextAirplane { LaunchedAirplane true(AirportOpen) }
SearchForSecondaryTarget { SecondaryTargetFound true(AirportOpen) false(Idle) }
PrepareToMove { AlwaysTrue true(Idle) false(Idle) }
";

    /// The airport's script launches a landed airplane given somewhere to go, one step a tick:
    /// Idle finds it available and opens; AirportOpen finds it again and waits for its
    /// clearance, asking for a takeoff, the airplane still held; the next air traffic pass
    /// clears the front of the takeoff queue, so the tick after LaunchNextAirplane puts it on
    /// the runway, and the airport opens again with nothing chosen. Two runs agree tick by tick.
    #[test]
    fn the_airport_script_launches_one_step_a_tick() {
        let run = || {
            let mut trace = std::vec::Vec::new();
            with_airfield_and(SCRIPT, |world| {
                let (plane, airport) = super::super::aircraft::tests::land_one(world);
                let at = world.index_of(airport).unwrap();
                assert_eq!(world.unit(airport).unwrap().action, super::action::IDLE, "idle");
                let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
                let target = Target::location(tile.0 + 3, tile.1 + 3);
                let index = world.index_of(plane).unwrap();
                // As a move or a scramble leaves it: the goal in queues 0 and 1 (a person's
                // airplane with its head goal alone drops it and is not launched).
                world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
                world.unit_mut(index).queue_one = Goal { target, player: true, attempts: 0 };
                let mut seen = std::vec::Vec::new();
                for _ in 0..4 {
                    world.step();
                    let host = *world.unit(airport).unwrap();
                    seen.push((host.action, world.unit(plane).unwrap().held));
                    trace.push(world.checksum());
                }
                assert_eq!(
                    seen,
                    [
                        (airport::AIRPORT_OPEN, true),
                        (airport::WAIT_FOR_TAKEOFF_CLEARANCE, true),
                        (airport::LAUNCH_NEXT_AIRPLANE, false),
                        (airport::AIRPORT_OPEN, false),
                    ],
                    "one step a tick"
                );
                assert_eq!(world.unit(airport).unwrap().launch, None, "nothing chosen");
                assert!(world.takeoff_queue_length(at) <= 1, "the launched one at most");
                let gone = until(world, 600, |w| w.traffic_of(plane) == 0);
                assert!(gone, "off the runway, out of the queue");
            });
            trace
        };
        assert_eq!(run(), run(), "one trace");
    }

    /// A group move that lists a landed airplane (005db6c4) gives it the move's own point as
    /// its goal while it is still inside, leaves it out of the group (so no acknowledgement
    /// draw), and its airport then launches it.
    #[test]
    fn a_group_move_launches_a_held_airplane() {
        use crate::group_move::{FIRST, LAST};
        with_airfield_and(SCRIPT, |world| {
            let (plane, _airport) = super::super::aircraft::tests::land_one(world);
            let state = world.random.state();
            let point = (6.25f32.to_bits(), 6.75f32.to_bits(), 0);
            world.order_group_member(1, plane, point, FIRST | LAST);
            assert_eq!(world.random.state(), state, "no group left to acknowledge");
            let unit = *world.unit(plane).unwrap();
            assert!(unit.held, "still inside");
            let Target::Location { x, y, point, .. } = unit.goal.target else { panic!("a move") };
            assert_eq!(point.at((x, y)), (6.25, 6.75), "the move's own point");
            let launched = until(world, 20, |w| !w.unit(plane).unwrap().held);
            assert!(launched, "its airport launches it");
        });
    }

    /// An airplane with nowhere to go is not available:the airport stays Idle and the
    /// airplane inside; an airplane short of its full hit points is not either.
    #[test]
    fn an_airplane_with_nowhere_to_go_stays_inside() {
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            for _ in 0..5 {
                world.step();
            }
            assert_eq!(world.unit(airport).unwrap().action, super::action::IDLE, "idle");
            assert!(world.unit(plane).unwrap().held, "inside");
            let index = world.index_of(plane).unwrap();
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let target = Target::location(tile.0, tile.1);
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.unit_mut(index).hit_points -= 1;
            for _ in 0..5 {
                world.step();
            }
            assert_eq!(world.unit(airport).unwrap().action, super::action::IDLE, "hurt: idle");
            assert!(world.unit(plane).unwrap().held, "still inside");
        });
    }

    /// An airport heals the airplanes it holds once a second (`HealGarrisonedUnits_00625a31`):
    /// its points each time, never past their maximum, and an airplane hurt and sent somewhere
    /// leaves once it is whole. An armed airport, whose update is another, heals nobody, and a
    /// cinematic holds the healing and its countdown (`DAT_00918ea0`).
    #[test]
    fn a_held_airplane_heals_and_leaves_whole() {
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let (index, host) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let class = world.unit(airport).unwrap().class;
            let full = world.unit(plane).unwrap().hit_points;
            world.stats_mut(1, class).healing_points = 10;
            world.stats_mut(1, class).attack = 1.0;
            (world.unit_mut(index).hit_points, world.unit_mut(host).regeneration_milliseconds) =
                (full - 15, 1000);
            for _ in 0..40 {
                world.step();
            }
            assert_eq!(world.unit(plane).unwrap().hit_points, full - 15, "armed: no healing");
            world.stats_mut(1, class).attack = 0.0;
            world.cinematic = true;
            for _ in 0..40 {
                world.step();
            }
            assert_eq!(world.unit(plane).unwrap().hit_points, full - 15, "a cinematic holds it");
            world.cinematic = false;
            for _ in 0..19 {
                world.step();
            }
            assert_eq!(world.unit(plane).unwrap().hit_points, full - 15, "950 ms");
            world.step();
            assert_eq!(world.unit(plane).unwrap().hit_points, full - 5, "a second");
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let target = Target::location(tile.0, tile.1);
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.unit_mut(index).queue_one = Goal { target, player: true, attempts: 0 };
            for _ in 0..19 {
                world.step();
            }
            assert!(world.unit(plane).unwrap().held, "still hurt");
            let left = until(world, 400, |w| !w.unit(plane).unwrap().held);
            assert!(left, "whole, it is launched");
            assert_eq!(world.unit(plane).unwrap().hit_points, full, "at its maximum, not past it");
        });
    }

    /// A group move of a landed airplane (`IssueMoveGoals_005db641`'s held branch) fills its
    /// goal queues 0 and 1 and starts queue 1's timer at 1 ms; its airport launches it with
    /// queue 1's copy, and its first update out empties queue 1 and ends the timer. A scramble
    /// (004bc873) starts a 1000 ms timer instead, which outlasts the launch.
    #[test]
    fn a_held_airplane_s_queue_one_ends_after_its_launch() {
        use crate::command::{Action, Command};
        use crate::group_move::{FIRST, LAST};
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let owner = world.unit(plane).unwrap().owner;
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let (x, y) = (f32::from(tile.0 + 4) + 0.5, f32::from(tile.1 + 2) + 0.5);
            let settings = u16::from(FIRST | LAST);
            let action = Action::GroupMove {
                unit: plane,
                x: x.to_bits(),
                y: y.to_bits(),
                yaw: 0.0f32.to_bits(),
                settings,
            };
            let tick = world.tick();
            world.submit(Command { tick, player: owner, sequence: 0, action }).unwrap();
            world.step();
            let unit = *world.unit(plane).unwrap();
            assert!(unit.held, "still inside");
            assert!(unit.queue_one.is_some(), "queue 1 holds the move");
            assert_eq!(unit.queue_one_timer.map(|t| t.1), Some(1), "a 1 ms timer");
            let launched = until(world, 20, |w| !w.unit(plane).unwrap().held);
            assert!(launched, "its airport launches it");
            let emptied = until(world, 2, |w| !w.unit(plane).unwrap().queue_one.is_some());
            assert!(emptied, "emptied on its first update out");
            let unit = *world.unit(plane).unwrap();
            assert!(unit.queue_one_timer.is_none(), "the timer ended");
            assert!(unit.goal.is_some(), "queue 0 keeps the move");
        });
    }

    /// A rally click for a landed airplane (`EEMSetRallyGoal::Execute` 004be00d's class-3
    /// branch) puts the goal in its goal queues 0 and 1, so its airport launches it (choosing it, the
    /// airport empties queue 0, and the launch copies queue 1 back in); a second,
    /// appended click adds a goal behind; a click on the airplane itself empties both.
    #[test]
    fn a_rally_on_an_airplane_launches_it() {
        use crate::command::{Action, Command, NO_TARGET, Queued};
        use crate::rally::Rally;
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let owner = world.unit(plane).unwrap().owner;
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let (near, far) = ((tile.0 + 3, tile.1 + 3), (tile.0 + 5, tile.1 + 2));
            world.selection_add(owner, plane);
            let orders = [
                Action::SetRally { building: plane, tile: near, target: NO_TARGET },
                Action::Queue {
                    unit: plane,
                    order: Queued::Rally { tile: far, target: NO_TARGET },
                },
            ];
            for (sequence, action) in (0u32..).zip(orders) {
                let tick = world.tick();
                world.submit(Command { tick, player: owner, sequence, action }).unwrap();
            }
            world.step();
            let unit = *world.unit(plane).unwrap();
            let places = [near, far]
                .map(|tile| Rally::Place { tile, point: crate::behavior::Point::Centre });
            assert_eq!(unit.rally.goals(), places, "queue 1: both");
            let launched = until(world, 20, |w| !w.unit(plane).unwrap().held);
            assert!(launched, "its airport launches it");
            // The airport emptied queue 0 when it chose the airplane, and the launch copied queue
            // 1 into it (`crate::queue_one`).
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.goal.target, Target::location(near.0, near.1), "queue 0's head");
            assert_eq!(unit.queued.len(), 1, "and one behind");
            assert_eq!(unit.rally.goals(), places, "queue 1 stays: a rally starts no timer");
            let action = Action::SetRally { building: plane, tile: near, target: plane };
            let tick = world.tick();
            world.submit(Command { tick, player: owner, sequence: 2, action }).unwrap();
            world.step();
            let unit = *world.unit(plane).unwrap();
            assert!(unit.rally.is_empty(), "itself: queue 1 emptied");
            assert!(!unit.goal.is_some(), "and queue 0");
        });
    }

    /// Stop on an airplane inside its airport (004bf2d7) gives it a location goal at the tile it
    /// has off the map and PrepareToMove, and the airport opens for it (NeoEE's airport in fleet
    /// game 217 left Idle the tick after, 8791); a person's drops that goal as it is chosen and
    /// has nowhere to fly, so it stays inside.
    #[test]
    fn a_stop_on_a_landed_airplane_opens_its_airport() {
        use crate::command::{Action, Command};
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, host) = super::super::aircraft::tests::land_one(world);
            world.step();
            assert_eq!(world.unit(host).unwrap().action, super::action::IDLE, "idle");
            let owner = world.unit(plane).unwrap().owner;
            let action = Action::Stop { unit: plane };
            let tick = world.tick();
            world.submit(Command { tick, player: owner, sequence: 0, action }).unwrap();
            let mut opened = false;
            for _ in 0..40 {
                world.step();
                opened |= world.unit(host).unwrap().action == airport::AIRPORT_OPEN;
            }
            assert!(opened, "it opened for the airplane");
            let unit = *world.unit(plane).unwrap();
            assert!(unit.held && !unit.goal.is_some(), "still inside, with no goal");
        });
    }

    /// Set out on the runway, a person's airplane goes Idle before its goals are copied
    /// (`UnloadOccupant_005eed30` in 0060147b), so a goal it was given while it waited for its
    /// clearance is dropped and only queue 1's copies are flown; a computer player's keeps it.
    /// With nothing to fly to it goes back inside, out of the takeoff queue.
    #[test]
    fn a_person_s_launch_goes_idle_first() {
        use crate::behavior::airports::traffic;
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let (at, index) = (world.index_of(airport).unwrap(), world.index_of(plane).unwrap());
            assert!(world.is_human(world.unit(plane).unwrap().owner), "a person's");
            assert!(world.request(index, at, traffic::TAKEOFF), "queued");
            world.put_on_runway(at, index);
            let unit = *world.unit(plane).unwrap();
            assert!(unit.held && unit.boarded > 0, "nowhere to go: inside again");
            assert_eq!(world.traffic_of(plane), traffic::NONE, "out of the queue");
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let goal = |x| {
                let target = Target::location(tile.0 + x, tile.1 + 3);
                Goal { target, player: true, attempts: 0 }
            };
            assert!(world.request(index, at, traffic::TAKEOFF), "queued again");
            world.unit_mut(index).goal = goal(2);
            world.unit_mut(index).queue_one = goal(4);
            world.put_on_runway(at, index);
            let unit = *world.unit(plane).unwrap();
            assert!(!unit.held, "out");
            assert_eq!(unit.goal.target, goal(4).target, "queue 1's copy alone");
            assert!(unit.queued.is_empty(), "the goal it was given is gone");
        });
    }

    /// The shift mode (`EEMEnterShiftMode`, 0x88; `AirplaneAvailableToLaunch_00600a5c`'s
    /// `FUN_005f5b1c`): while the airport's owner, a person, is in it, a landed airplane takes
    /// no standing command of the airport's, and the airport stays Idle; leaving it (0x89)
    /// launches the airplane on the command.
    #[test]
    fn the_shift_mode_holds_the_airports_commands() {
        use crate::command::{Action, Command};
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let owner = world.unit(airport).unwrap().owner;
            assert!(world.is_human(owner), "no computer plays the airport's owner");
            let shift = |world: &mut World<'_>, on: bool| {
                let (tick, action) = (world.tick(), Action::ShiftMode { on, clock: 7 });
                let sequence = u32::from(on);
                world.submit(Command { tick, player: owner, sequence, action }).unwrap();
            };
            shift(world, true);
            let host = world.index_of(airport).unwrap();
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let kind = {
                let unit = *world.unit(plane).unwrap();
                super::super::airports::sortie_kind(world.class_of(&unit).family)
            };
            let target = Target::location(tile.0 + 3, tile.1 + 3);
            world.unit_mut(host).sorties[kind] = Goal { target, player: true, attempts: 0 };
            for _ in 0..5 {
                world.step();
            }
            assert!(world.player(owner).unwrap().shift_mode, "in the shift mode");
            assert_eq!(world.unit(airport).unwrap().action, super::action::IDLE, "held: idle");
            assert!(world.unit(plane).unwrap().held, "inside");
            shift(world, false);
            let launched = until(world, 20, |w| !w.unit(plane).unwrap().held);
            assert!(!world.player(owner).unwrap().shift_mode, "out of it");
            assert!(launched, "the command launches it");
        });
    }

    /// A computer's airplane launches for a goal of its own, never for its airport's command
    /// (00600ab5 asks the airport's queues only for a person's): a seat a computer plays with
    /// commands standing on its airports, as a saved game's may, keeps its airplanes inside.
    #[test]
    fn a_computers_airplane_takes_no_command_of_its_airport() {
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let owner = world.unit(airport).unwrap().owner;
            let (at, index) = (world.index_of(airport).unwrap(), world.index_of(plane).unwrap());
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let target = Target::location(tile.0 + 3, tile.1 + 3);
            let away = Goal { target, player: true, attempts: 0 };
            world.unit_mut(at).sorties = [away; 3];
            assert!(world.airplane_available(at), "a person's takes the command");
            crate::crowding::tests::played_by_computer(world, owner);
            assert!(!world.airplane_available(at), "a computer's does not");
            world.unit_mut(index).goal = away;
            assert!(world.airplane_available(at), "but flies to a goal of its own");
            assert!(world.unit(plane).unwrap().goal.is_some(), "which it keeps");
        });
    }

    /// A carrier (unit class 21) launches a person's airplane on the carrier's own orders
    /// whatever the airplane's family, where an airport asks for the family's command; not on
    /// the airplane's head goal alone, which a computer's goes by (0060697e).
    #[test]
    fn a_carrier_chooses_by_its_own_rule() {
        with_airfield_and(SCRIPT, |world: &mut World<'_>| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let owner = world.unit(airport).unwrap().owner;
            let (at, index) = (world.index_of(airport).unwrap(), world.index_of(plane).unwrap());
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let goal = |target| Goal { target, player: true, attempts: 0 };
            let away = goal(Target::location(tile.0 + 3, tile.1 + 3));
            let class = world.unit(plane).unwrap().class;
            world.stats_mut(owner, class).family = super::super::airports::FIGHTER_FAMILY + 100;
            let host_class = world.unit(airport).unwrap().class;
            let before = world.stats_mut(owner, host_class).unit_class;
            world.unit_mut(at).sorties[0] = away;
            assert!(!world.airplane_available(at), "an airport's command for its fighters");
            world.stats_mut(owner, host_class).unit_class = super::NAVAL_BUILDING;
            assert!(world.airplane_available(at), "the carrier's orders are every airplane's");
            world.unit_mut(at).sorties[0] = Goal::default();
            world.unit_mut(index).goal = away;
            assert!(!world.airplane_available(at), "a person's head goal alone");
            assert!(world.unit(plane).unwrap().goal.is_some(), "and it keeps it");
            world.unit_mut(index).queue_one = goal(Target::Ground {
                x: tile.0,
                y: tile.1,
                point: crate::behavior::Point::Centre,
            });
            assert!(!world.airplane_available(at), "not a goal it flies to");
            world.unit_mut(index).queue_one = away;
            assert!(world.airplane_available(at), "its queue 1");
            assert!(world.unit(plane).unwrap().goal.is_some(), "queue 0 is kept");
            world.stats_mut(owner, host_class).unit_class = before;
            assert!(world.airplane_available(at), "an airport takes it too");
            assert!(!world.unit(plane).unwrap().goal.is_some(), "emptying queue 0");
        });
    }

    /// A rally given to a carrier (its panel's Rally button) goes in its queue 1 and launches its
    /// airplane (004be00d, 0060697e), entering no action of the carrier's; a click on the
    /// carrier itself empties the queue; a rally on a building with garrison room launches
    /// nobody; a second click with Shift waits behind the first.
    #[test]
    fn a_rally_on_a_carrier_launches_its_airplanes() {
        use crate::command::{Action, Command, NO_TARGET, Queued};
        let carrier_class = super::NAVAL_BUILDING;
        with_airfield_as((SCRIPT, carrier_class), |world: &mut World<'_>| {
            let (plane, carrier) = super::super::aircraft::tests::land_one(world);
            let host = *world.unit(carrier).unwrap();
            let owner = host.owner;
            world.stats_mut(owner, host.class).maximum_velocity = 1.0;
            let flown = world.unit(plane).unwrap().class;
            world.stats_mut(owner, flown).family = super::super::airports::FIGHTER_FAMILY;
            let tile = crate::physics::waypoint(host.tile());
            let (near, far) = ((tile.0 + 3, tile.1 + 3), (tile.0 + 5, tile.1 + 2));
            world.selection_add(owner, carrier);
            let mut sequence = 0;
            let mut order = |world: &mut World<'_>, action| {
                let tick = world.tick();
                world.submit(Command { tick, player: owner, sequence, action }).unwrap();
                sequence += 1;
                world.step();
            };
            let to = |tile, target| Action::SetRally { building: carrier, tile, target };
            let place = |tile: (u16, u16)| Target::location(tile.0, tile.1);
            order(world, to(near, NO_TARGET));
            let action = world.unit(carrier).unwrap().action;
            assert_eq!(world.unit(carrier).unwrap().sorties[0].target, place(near), "queue 1");
            let queued = Queued::Rally { tile: far, target: NO_TARGET };
            order(world, Action::Queue { unit: carrier, order: queued });
            let behind = world.tail_goals(carrier, 1).next().unwrap().target;
            assert_eq!(behind, place(far), "behind it");
            assert_ne!(action, 0, "its script goes on");
            order(world, to(near, carrier));
            assert!(!world.unit(carrier).unwrap().sorties[0].is_some(), "itself: emptied");
            assert!(world.tail_goals(carrier, 1).next().is_none(), "all of it");
            assert!(world.unit(plane).unwrap().held, "and nobody out yet");
            order(world, to(near, NO_TARGET));
            let launched = until(world, 20, |w| !w.unit(plane).unwrap().held);
            assert!(launched, "the carrier launches it");
            assert_eq!(world.unit(plane).unwrap().goal.target, place(near), "to the place");
        });
    }

    /// An airplane inside an airport of the other kind of air traffic control (a carrier's in an
    /// Airport) is refused its takeoff, by its own kind's control (0060133f, 005428fb), and
    /// nobody looks at the answer: the airport opens and asks again for ever, the airplane held.
    /// With a clearance left from before it is launched all the same (`u+0x336`, 00601b7e).
    #[test]
    fn a_refused_takeoff_is_asked_again() {
        with_airfield_and(SCRIPT, |world| {
            let (plane, airport) = super::super::aircraft::tests::land_one(world);
            let (index, at) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let (owner, class) =
                (world.unit(plane).unwrap().owner, world.unit(plane).unwrap().class);
            world.stats_mut(owner, class).air_traffic_kind = crate::airplane::CARRIER_TRAFFIC;
            let kind = world.class_of(world.unit(airport).unwrap()).air_traffic_kind;
            assert_ne!(kind, crate::airplane::CARRIER_TRAFFIC, "an Airport");
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let target = Target::location(tile.0 + 3, tile.1 + 3);
            let away = Goal { target, player: true, attempts: 0 };
            (world.unit_mut(index).goal, world.unit_mut(index).queue_one) = (away, away);
            world.unit_mut(index).cleared = false;
            assert!(!world.request(index, at, super::super::airports::traffic::TAKEOFF), "refused");
            let (mut waited, mut opened) = (0, 0);
            for _ in 0..12 {
                world.step();
                let action = world.unit(airport).unwrap().action;
                waited += u32::from(action == airport::WAIT_FOR_TAKEOFF_CLEARANCE);
                opened += u32::from(action == airport::AIRPORT_OPEN);
                assert!(world.unit(plane).unwrap().held, "never let out");
                assert_eq!(world.takeoff_queue_length(at), 0, "nor queued");
            }
            assert!(waited > 2 && opened > 2, "asked again and again: {waited}, {opened}");
            world.unit_mut(index).cleared = true;
            let out = until(world, 12, |w| !w.unit(plane).unwrap().held);
            assert!(out, "an old clearance lets it out");
            for _ in 0..20 {
                world.step();
            }
            assert!(world.unit(airport).unwrap().alive, "and the game goes on");
        });
    }

    /// A building's next target is met on any tile of its footprint, not only its centre's
    /// (00600f60 walks each ring tile's list): a three-tile building whose edge is two rings
    /// from the old target comes before a one-tile one three rings off.
    #[test]
    fn a_building_s_next_target_is_met_at_its_edge() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].combat_type = Some(0);
        let small = crate::classes::Class { tile_size: 1, ..fixture.classes[4] };
        fixture.classes.push(small);
        let mut world = fixture.world(1);
        let host = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let old = world.spawn(0, 1, 10.5, 10.5, None).unwrap();
        world.spawn(0, 5, 13.5, 10.5, None).unwrap();
        let wide = world.spawn(0, 4, 7.5, 10.5, None).unwrap();
        let index = world.index_of(host).unwrap();
        let target = Target::Unit { id: old, tile: (10, 10) };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        world.building_secondary_target(index);
        let goal = world.unit(host).unwrap().goal.target;
        assert_eq!(goal, Target::Unit { id: wide, tile: (6, 9) }, "its corner's tile");
    }
}
