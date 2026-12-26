//! A computer player's unit going idle: the player's slot 50
//! (`EEComputerPlayer::OnUnitCreated` 0043f7cd, read in the disassembly 0043f7cd..0043f8e4;
//! `notes/computer_players.md` 4.2.2), which Idle's entry calls (0061ad41 at 0061b14f) before it
//! advances the goal queue, so the goal that just ended is still the queue's head.
//!
//! For a transport (`IsTransportContainerKind_00404b37`: unit classes 16 to 18 and 29):
//!
//! 1. The resource manager's hook (`OnUnitCreated_0048ce8f`). An order (`+0x1ec`) that is a load
//!    goal still waiting for somebody: each of the unit manager's citizens in its set drops its
//!    goals and goes idle; with any, a transport that carries somebody and stands at its
//!    rendezvous (12011) unloads there (`UnloadOccupants_005eeae8` at the goal's `+0x54`), and
//!    its own goals are cleared. An order that is an unload goal, on a held transport (`+0x341`)
//!    that still carries somebody: another unload goal for the same point goes last in the queue,
//!    when the class accepts the point.
//! 2. With one goal in the queue as slot 50 began, hurt (`IsHurt_005edc82`) and empty, it goes
//!    home to be repaired (`RallyNewUnit_0043db7d`): the player's Docks, for a ship, sorted by
//!    distance (the library's sort), the way round the nearest one's footprint
//!    (`crate::ship_exit`, from the Dock's kept angle), a location goal there and the hold. A
//!    helicopter asks the player's Airports, whose footprints lie in no water body, so no angle
//!    passes: only the Airport's kept angle would move, which nothing reads **[not kept]**.
//! 3. A head goal (`+0x1f0`) that is a load (type 7) on an empty transport: its goals cleared.
//!
//! Then for any unit: held, with at most one goal now in the queue, the hold is lifted and the
//! combat manager hears of it (`FUN_00471f29`, `computer::personnel`), so an idle held transport
//! goes back to the pool; a citizen or a fishing boat joins the gatherer list 0
//! (`computer::gatherers`); and, with at most one goal, the unit leaves its group
//! (`World::group_leave_idle`, by the caller).

use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::transport::{Ferry, KINDS};
use crate::units::{CITIZEN, FEMALE_CITIZEN, Unit};
use crate::world::World;

/// The Dock (object 0x24), where a hurt ship transport goes.
const DOCK: u16 = 0x24;
/// The ship transports' unit class.
const SHIP_TRANSPORT: i32 = 0x12;
/// The Docks one player's list is sorted from at most: port-only, the original's vector grows, and
/// far past any game (a computer player that files Docks nobody builds had 34 in one).
const DOCKS_MAX: usize = 1024;

/// How many auto waypoints `unit`'s chain has, each a goal of the original's queue 0.
pub(crate) fn waypoints(unit: &Unit) -> u32 {
    let waypoints = unit.chain.waypoints();
    assert!(waypoints >= usize::from(unit.chain.count), "those here and more");
    assert!(waypoints <= crate::far_waypoints::WAYPOINTS_MAX, "a bounded walk");
    u32::try_from(waypoints).expect("a bounded walk")
}

/// The goals in `unit`'s queue 0, its head and any auto waypoint ahead of it included.
pub(crate) fn goal_count(unit: &Unit) -> u32 {
    let ahead = if unit.chain.head(&unit.goal).is_some() { waypoints(unit) } else { 0 };
    let goals = u32::from(unit.goal.is_some()) + ahead + unit.queued.len();
    assert!(goals >= unit.queued.len(), "those waiting and more");
    assert!(goals > 0 || unit.queued.is_empty(), "none means none waiting");
    goals
}

impl World<'_> {
    /// Slot 50 for unit `index`, whose Idle has just been entered, up to its group's part:
    /// nothing but the hold's lifting (`EEPlayer::OnUnitCreated` 0055c567) for a player no
    /// computer plays.
    pub(crate) fn computer_unit_idle(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "the living go idle");
        if !self.computer_state.started
            || self.computer_state.players[usize::from(unit.owner)].is_none()
        {
            if unit.computer_hold {
                self.unit_mut(index).computer_hold = false;
            }
            return;
        }
        let class = self.class_of(&unit).unit_class;
        if KINDS.contains(&class) {
            self.transport_idle(index);
        }
        let unit = self.units()[crate::map::index(index)];
        if unit.computer_hold && goal_count(&unit) < 2 {
            self.unit_mut(index).computer_hold = false;
            let _ = self.personnel_gained(index);
        }
        // A citizen or a fishing boat alone (`gatherers_gained` asks the class).
        self.gatherers_gained(index);
        assert!(self.units()[crate::map::index(index)].owner == unit.owner, "still its player's");
    }

    /// Slot 50's part for a transport: the module's steps 1 to 3.
    fn transport_idle(&mut self, index: u32) {
        let before = goal_count(&self.units()[crate::map::index(index)]);
        self.resume_transport(index);
        let unit = self.units()[crate::map::index(index)];
        let hurt = unit.hit_points > 0
            && unit.hit_points < self.kind(unit.owner, unit.class).hit_points
            && !unit.foundation;
        if before == 1 && hurt && self.aboard(unit.id).0 == 0 {
            self.send_home(index);
        }
        let unit = self.units()[crate::map::index(index)];
        let loading = matches!(unit.goal.target, Target::Load { .. })
            && unit.chain.head(&unit.goal).is_none();
        if loading && self.aboard(unit.id).0 == 0 {
            self.clear_goals(index);
        }
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same transport");
        assert!(!loading || unit.goal.is_some(), "a load is a goal");
    }

    /// `OnUnitCreated_0048ce8f`, the module's step 1.
    fn resume_transport(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        match unit.order_goal().target {
            Target::Load { x, y, .. } => {
                let waiting = self.wake_boarders(&unit);
                if !waiting {
                    return;
                }
                let carrier = self.units()[crate::map::index(index)];
                if self.aboard(unit.id).0 > 0
                    && crate::behavior::loads::at_rendezvous(&carrier, (x, y))
                {
                    self.unload(index, (x, y));
                }
                self.clear_goals(index);
                assert!(!self.units()[crate::map::index(index)].goal.is_some(), "cleared");
            }
            Target::Unload { x, y, .. } if unit.computer_hold && self.aboard(unit.id).0 > 0 => {
                self.unload_again(index, (x, y));
            }
            _ => {}
        }
        assert!(self.units()[crate::map::index(index)].alive, "a living transport");
    }

    /// The unit manager's citizens on their way into `transport` drop their goals and go idle,
    /// each drawing for its idle animation: the Female Citizens' record before the Citizens',
    /// for `CollectCitizens` (0048f725) puts both at its list's begin (0048f767, 0048f7b0), the
    /// Citizens' first (NeoEE, hunt seed 40009, tick 19,701). They are those of the load goal's
    /// set (`+0x20`, asked by 00664fda), one at another goal among them. Neither asks whether the
    /// citizen lives: a body that a load put back in both the record and the set counts, and is
    /// told to go idle too ([`World::body_told_to_idle`]). Returns whether any was.
    fn wake_boarders(&mut self, transport: &Unit) -> bool {
        let mut waiting = false;
        for class in [FEMALE_CITIZEN, CITIZEN] {
            // The original copies the manager's list first; going idle takes nobody off it.
            for at in 0..crate::map::index(crate::units::UNIT_COUNT_MAX) {
                let next = self.record(transport.owner, class).nth(at);
                let Some(id) = next else { break };
                let Some(citizen) = self.index_of(id) else { continue };
                let boarder = &self.units()[crate::map::index(citizen)];
                if boarder.deleted || !Self::member(boarder, transport.id, false) {
                    continue;
                }
                waiting = true;
                if !boarder.alive {
                    self.body_told_to_idle(citizen);
                    continue;
                }
                self.clear_goals(citizen);
                self.unit_mut(citizen).ferry = Ferry::None;
                self.enter(citizen, action::IDLE);
            }
        }
        assert!(transport.alive, "a living transport");
        assert!(transport.id != 0, "a unit id");
        waiting
    }

    /// An unload goal for transport `index` at tile `at`, last in its queue, when its class
    /// accepts the point the goal holds (00615a1f, `CanUnloadAtPoint_00615cbc`).
    fn unload_again(&mut self, index: u32, at: (u16, u16)) {
        let approach = self.unload_point(index, (i32::from(at.0), i32::from(at.1)));
        let point = u16::try_from(approach.point.0).ok().zip(u16::try_from(approach.point.1).ok());
        let Some((x, y)) = point else { return };
        if !self.transport_unloads_at(index, (u32::from(x), u32::from(y))) {
            return;
        }
        let target = Target::Unload { x, y, ends: approach.ends() };
        let goal = Goal { target, player: true, attempts: 0 };
        self.goal_push_back(index, goal, None);
        assert!(u32::from(x) < self.map().side(), "on the map");
    }

    /// `RallyNewUnit_0043db7d`, the module's step 2: the hurt, empty transport at `index` goes
    /// to the nearest Dock's side. A refused search leaves it alone. The Docks are the list's of
    /// that object with no life test (`CountPlayerObjectsOfClass_006363cd`), so a fallen one's body
    /// counts until it is deleted.
    fn send_home(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if self.class_of(&unit).unit_class != SHIP_TRANSPORT {
            return;
        }
        let here = super::centers::object_tile(self, &unit);
        let mut docks = [(0u32, 0i64); DOCKS_MAX];
        let mut count = 0usize;
        for (class, dock) in self.listed_classes(unit.owner) {
            if class == DOCK {
                assert!(count < DOCKS_MAX, "every one is sorted");
                let slot = self.index_of(dock.id).expect("a unit of the table");
                let squared =
                    super::centers::squared(super::centers::object_tile(self, dock), here);
                docks[count] = (slot, squared);
                count += 1;
            }
        }
        if count == 0 {
            return;
        }
        crate::stl_sort::sort(&mut docks[..count], &|a, b| a.1 < b.1);
        let Some(((x, y), _)) = self.exit_round(docks[0].0, unit.class, None) else { return };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a point of a tile of the map"
        )]
        let tile = (x as u16, y as u16);
        let target = Target::Location {
            x: tile.0,
            y: tile.1,
            point: Point::exact(x, y, 0.0),
            facing: Facing::NONE,
        };
        self.goal_push_back(index, Goal { target, player: false, attempts: 0 }, None);
        self.hold_for_computer(unit.id);
        assert!(docks[..count].iter().all(|d| d.1 >= docks[0].1), "the nearest first");
        assert!(u32::from(tile.0) < self.map().side(), "on the map");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::behavior::{Goal, Target, action};
    use crate::computer::groups::{self, Head, Mission, SubGroup};
    use crate::computer::transport_group::BY_SEA;
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::transport::Ferry;
    use crate::unload_approach::UnloadEnds;
    use crate::world::World;
    use crate::world::tests::Fixture;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
    const TRANSPORT: u16 = 0x139;

    /// A 32-tile map, its sea west of `x = 20`, with a Dock class of three tiles and a ship
    /// transport of 100 hit points.
    fn harbour() -> Fixture {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(usize::from(TRANSPORT) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(super::DOCK)] = fixture.classes[4];
        fixture.classes[usize::from(crate::units::CITIZEN)] = fixture.classes[2];
        let mut ship = fixture.classes[1];
        (ship.unit_class, ship.transport_capacity, ship.hit_points) = (18, 10, 100);
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
        (ship.outer_collision_sphere, ship.inner_collision_sphere) = (1.0, 1.0);
        fixture.classes[usize::from(TRANSPORT)] = ship;
        fixture
    }

    /// The world of `fixture` with its sea, a computer as player 1, and its transport at sea.
    fn at_sea(fixture: &mut Fixture) -> (World<'_>, u32) {
        let mut world = fixture.world(3);
        for x in 0..20 {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        computers.start(&mut world);
        let transport = world.spawn(1, TRANSPORT, 10.5, 30.5, None).unwrap();
        (world, transport)
    }

    /// A held transport with one goal at most that goes idle is let go and pooled again
    /// (0043f8a5: `+0x341` cleared, `FUN_00471f29`); with two goals it stays held.
    #[test]
    fn an_idle_held_transport_goes_back_to_the_pool() {
        let mut fixture = harbour();
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        world.hold_for_computer(transport);
        world.personnel[1].remove(TRANSPORT, transport);
        let goal = |x| Goal {
            target: Target::Unload { x, y: 30, ends: UnloadEnds::both((x, 30)) },
            player: true,
            attempts: 0,
        };
        world.unit_mut(index).goal = goal(8);
        world.goal_push_back(index, goal(9), None);
        world.computer_unit_idle(index);
        assert!(world.held_by_computer(1, transport), "two goals: still busy");
        assert_eq!(world.personnel[1].first(TRANSPORT), None, "not offered");
        world.clear_goals(index);
        world.enter(index, action::IDLE);
        assert!(!world.held_by_computer(1, transport), "let go");
        let pooled = world.personnel[1].first(TRANSPORT).map(|(_, id)| id);
        assert_eq!(pooled, Some(transport), "the personnel's again");
    }

    /// Idle stands the unit before its hook (0061ad41), so a fighter handed back there, which a
    /// sub-group sends off at once, prepares to move standing: it brakes meanwhile. The port left
    /// it turning to its last goal's facing, which with that goal gone moved nothing, and a tank
    /// of Preparations for Invasion stopped two ticks behind NeoEE's.
    #[test]
    fn an_idle_unit_sent_on_by_its_hook_brakes() {
        use crate::behavior::Physics;
        let mut fixture = harbour();
        let (mut world, _) = at_sea(&mut fixture);
        // The sub-group of its area stands four tiles off.
        let comrade = world.spawn(1, 1, 28.5, 30.5, None).unwrap();
        crate::computer::area_groups::place_pooled(&mut world, 1, comrade);
        let fighter = world.spawn(1, 1, 24.5, 30.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        world.hold_for_computer(fighter);
        groups::leave_area(&mut world, 1, fighter);
        world.unit_mut(index).physics = Physics::TurnToFacing;
        world.enter(index, action::IDLE);
        assert!(!world.held_by_computer(1, fighter), "handed back");
        let unit = world.unit(fighter).unwrap();
        assert_eq!(unit.action, action::PREPARE_TO_MOVE, "sent on");
        assert!(unit.waypoints_left() > 0, "somewhere to go");
        assert_eq!(unit.physics, Physics::Stand, "as Idle left it");
    }

    /// Each unload goal keeps its own water point (`+0x24`, `ComputeApproachPoints_00615cf5`):
    /// the unload a loaded transport gets behind the one it is carrying out (0048ce8f) leaves
    /// the ship going where that one's leads (00615aa4). In mixed game 5003 the port took the
    /// later goal's point for both, and the ship's path at tick 5,884 ended a tile short.
    #[test]
    fn a_later_unload_leaves_the_current_ones_water_point() {
        let mut fixture = harbour();
        fixture.classes[usize::from(TRANSPORT)].unload_range = 4.0;
        fixture.classes[1].fits[2] = true;
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        let rider = world.spawn(1, 1, 24.5, 30.5, None).unwrap();
        let rider = world.index_of(rider).unwrap();
        let unit = world.unit_mut(rider);
        (unit.ferry, unit.boarded, unit.held) = (Ferry::Carried { transport }, 1, true);
        world.moved(rider);
        assert_eq!(world.aboard(transport).0, 1, "somebody aboard");
        let current = UnloadEnds::new((18, 28), (20, 29));
        let target = Target::Unload { x: 21, y: 30, ends: current };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.unit_mut(index).computer_hold = true;
        world.resume_transport(index);
        let unit = world.units()[crate::map::index(index)];
        let &[Goal { target: Target::Unload { ends, .. }, .. }] = world.goals_queued(&unit) else {
            panic!("one unload waits: {:?}", world.goals_queued(&unit));
        };
        assert_ne!(ends, current, "with points of its own");
        assert_eq!(world.goal_destination(index), Some((18, 28)), "the current goal's water");
    }

    /// A hurt, empty transport that goes idle with one goal left gets a place beside the
    /// player's nearest Dock, standing or a body, and is held (`RallyNewUnit_0043db7d`), which
    /// takes it out of the pool and of its landing's sub-group (slot 19, 004301cd); a whole one
    /// stays.
    #[test]
    fn a_hurt_empty_transport_goes_to_the_dock() {
        let mut fixture = harbour();
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        world.spawn(1, super::DOCK, 19.5, 45.5, None).unwrap();
        let near = world.spawn(1, super::DOCK, 19.5, 29.5, None).unwrap();
        let target = Target::Unload { x: 8, y: 30, ends: UnloadEnds::both((8, 30)) };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.computer_unit_idle(index);
        assert!(world.units()[crate::map::index(index)].queued.is_empty(), "whole: no errand");
        let near = world.index_of(near).unwrap();
        world.unit_mut(near).hit_points = 0;
        world.kill(near);
        world.unit_mut(index).hit_points = 40;
        assert!(world.personnel[1].first(TRANSPORT).is_some(), "the personnel's");
        let mission = Some(Mission::Attack);
        let group = groups::Group { mission, enemy: 2, ..groups::Group::default() };
        let head = Head { id: 5, carrier: BY_SEA, ..Head::EMPTY };
        let subs = std::vec![(groups::FERRIES, SubGroup::manned(head, &[transport]))];
        world.groups.make((1, 0), group, &subs);
        world.computer_unit_idle(index);
        assert!(world.held_by_computer(1, transport), "busy with it");
        assert_eq!(world.groups.view((1, 0, groups::FERRIES)).count(), 0, "out of its landing");
        assert_eq!(world.personnel[1].first(TRANSPORT), None, "and of the pool");
        let unit = world.units()[crate::map::index(index)];
        let sent = world.goals_queued(&unit)[0].target;
        let Target::Location { x, y, .. } = sent else { panic!("a place to go") };
        assert!(x < 20 && (26..=33).contains(&y), "by the nearer Dock, though it fell: {x}, {y}");
    }

    /// The nearest of all the Docks, however many come before it in the list (0043db7d sorts the
    /// whole vector of 006363cd): the port once sorted the first 64.
    #[test]
    fn a_hurt_transport_goes_to_the_nearest_of_seventy_docks() {
        let mut fixture = harbour();
        // Each Dock on one spot is in contact with every other.
        fixture.make_room(1024);
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        for _ in 0..70 {
            world.spawn(1, super::DOCK, 19.5, 45.5, None).unwrap();
        }
        let near = world.spawn(1, super::DOCK, 19.5, 29.5, None).unwrap();
        let docks = world.listed_classes(1).filter(|(class, _)| *class == super::DOCK);
        assert_eq!(docks.last().map(|(_, dock)| dock.id), Some(near), "the last of the list");
        let target = Target::Unload { x: 8, y: 30, ends: UnloadEnds::both((8, 30)) };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.unit_mut(index).hit_points = 40;
        world.computer_unit_idle(index);
        let unit = world.units()[crate::map::index(index)];
        let sent = world.goals_queued(&unit)[0].target;
        let Target::Location { x, y, .. } = sent else { panic!("a place to go") };
        assert!(x < 20 && (26..=33).contains(&y), "by the near Dock: {x}, {y}");
    }

    /// A transport whose order is a load with a citizen still on the way (0048ce8f): the
    /// citizen drops its goal, and the transport's goals are cleared.
    #[test]
    fn an_idle_transport_gives_up_on_its_citizens() {
        let mut fixture = harbour();
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        let citizen = world.spawn(1, crate::units::CITIZEN, 25.5, 30.5, None).unwrap();
        let walker = world.index_of(citizen).unwrap();
        world.unit_mut(walker).ferry = Ferry::Boarding { transport };
        let load = Target::Load { x: 19, y: 30, passenger: (21, 30), reach: 1 };
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        world.computer_unit_idle(index);
        assert_eq!(world.units()[crate::map::index(walker)].ferry, Ferry::None, "woken");
        assert!(!world.units()[crate::map::index(index)].goal.is_some(), "nobody to wait for");
        // One the set still holds, at another goal, is woken as well.
        let walk = Target::location(28, 30);
        world.unit_mut(walker).goal = Goal { target: walk, player: true, attempts: 0 };
        world.unit_mut(walker).awaited_by = Some(transport).into();
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        world.computer_unit_idle(index);
        assert!(!world.units()[crate::map::index(walker)].goal.is_some(), "woken from it");
    }

    /// A citizen's body in the load goal's set, as a load leaves it (006139e8 puts it back in the
    /// set and 0048fab5 in the unit manager's record, neither asking for life), counts as one on
    /// the way (0048cf57 to 0048cf9e): the transport gives its load up. `SetAction` (005efcf0)
    /// keeps the body in its death action, whose entry runs again (class slot 29, 0061ad41):
    /// UnitRotting's sets the rot timer back to the class's.
    #[test]
    fn an_idle_transport_gives_up_on_a_citizen_s_body() {
        let mut fixture = harbour();
        fixture.classes[usize::from(crate::units::CITIZEN)].rot_milliseconds = 9_000;
        let (mut world, transport) = at_sea(&mut fixture);
        let index = world.index_of(transport).unwrap();
        let citizen = world.spawn(1, crate::units::CITIZEN, 25.5, 30.5, None).unwrap();
        let body = world.index_of(citizen).unwrap();
        world.unit_mut(body).hit_points = 0;
        world.kill(body);
        world.set_computer_active(1, false);
        world.set_computer_active(1, true);
        assert!(world.record(1, crate::units::CITIZEN).any(|id| id == citizen), "on record, dead");
        world.unit_mut(body).awaited_by = Some(transport).into();
        world.enter_death(body, crate::death::UNIT_ROTTING);
        world.unit_mut(body).rot = 50;
        let load = Target::Load { x: 19, y: 30, passenger: (21, 30), reach: 1 };
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        world.computer_unit_idle(index);
        assert!(!world.units()[crate::map::index(index)].goal.is_some(), "its load given up");
        let after = &world.units()[crate::map::index(body)];
        assert_eq!((after.action, after.rot), (crate::death::UNIT_ROTTING, 9_000), "rots anew");
        assert!(!after.alive && after.corpse > 0, "a body still");
    }

    /// The Female Citizens on their way go idle before the Citizens, whoever was made first
    /// (`CollectCitizens` 0048f725 puts the second record it reads at its list's begin): each
    /// goes to the end of the gatherer list 0 as it does.
    #[test]
    fn the_female_citizens_on_their_way_wake_first() {
        use crate::units::{CITIZEN, FEMALE_CITIZEN};
        let mut fixture = harbour();
        fixture.classes.resize(usize::from(FEMALE_CITIZEN) + 1, crate::classes::Class::default());
        for class in [CITIZEN, FEMALE_CITIZEN] {
            fixture.classes[usize::from(class)] = fixture.classes[2];
            fixture.classes[usize::from(class)].unit_class = super::super::gatherers::CITIZEN_CLASS;
        }
        let (mut world, transport) = at_sea(&mut fixture);
        world.gatherers[1].built = true;
        let index = world.index_of(transport).unwrap();
        let ids = [(CITIZEN, 24.5), (FEMALE_CITIZEN, 26.5)]
            .map(|(class, x)| world.spawn(1, class, x, 30.5, None).unwrap());
        for id in ids {
            let walker = world.index_of(id).unwrap();
            world.unit_mut(walker).ferry = Ferry::Boarding { transport };
            world.gatherers[1].remove(id);
        }
        let load = Target::Load { x: 19, y: 30, passenger: (21, 30), reach: 1 };
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        world.computer_unit_idle(index);
        let mut listed = [0; crate::computer::gatherers::LISTED_MAX];
        let count = world.gatherers[1].members(0, &mut listed);
        assert_eq!(listed[..count], [ids[1], ids[0]], "the woman, then the man");
    }
}
