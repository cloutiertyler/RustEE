//! Smart citizens: the next task a person's citizen takes up by itself after it finishes a
//! build with nothing left in its build queue (`EEUGBuildRepair::EnterTaskSmartCitizen`
//! 0060d36c, `notes/citizens.md` 6.7).
//!
//! The transitions `allof(BuildingRepaired, GoalIsBuild, BuildQueueEmpty)` lead to
//! TaskSmartCitizen; its entry (`EEUGBuildRepair::EnterAction` 0060c987) runs this only for a
//! human owner (player slot 29). By what was finished:
//!
//! - a Farm worked by nobody: the builder farms it;
//! - a Farm someone works, or a Granary: the builder delivers its load to the granary if it
//!   takes it, then tends the nearest free farm beside it (`super::farms`, `TendNextFarm`);
//! - a wall piece that is not a guard tower: the owner's nearest repair site, the unfinished
//!   wall pieces the wall builder laid (`EEPlayer::NearestRepairSite_00556490`,
//!   `crate::repair_sites`);
//! - a building that is no drop site: the first unfinished, paid building of the owner
//!   around it (`FindNearbyUnfinishedBuilding_0060c407`);
//! - a drop site: the load is delivered if it takes it, and, when the build was the player's
//!   order, the nearest resource of any kind around it is gathered for it
//!   (`FindResourceNearDropSite_0060c634`).
//!
//! When nothing is assigned the build goal stays at the head and SmartTaskNotAssigned sends the
//! citizen Idle. The units around a point are visited in the region table's order
//! (`World::units_around_point`). A resource is an animal of `dbanimals` when a record names its class
//! (`Class::animal`, `classes::mark_animals`).

use super::{Goal, Mode, Target, citizen};
use crate::repair_sites::{GUARD_TOWERS, WALL_SET};
use crate::units::{FARM, GRANARIES, Unit};
use crate::world::World;

/// The rings the resource search around a drop site walks (`FUN_0060c634`).
const DROP_SITE_RINGS: i32 = 6;
/// The reach of the search for an unfinished building, in tiles (`DAT_008319e8`).
const UNFINISHED_REACH: f32 = 4.0;
/// Full resources one search around a drop site sets aside at most **[port: the original's
/// vector has no bound]**.
const SET_ASIDE_MAX: usize = 1024;
/// The class the drop-site test takes whatever it is (`IsDropSiteClass_00404aee`).
const ALWAYS_DROP_SITE: u16 = 194;
/// Buildings that take resources but are no drop site for the test: the Farm, the Dock and
/// the Navy Yard.
const NOT_DROP_SITES: [u16; 3] = [FARM, 36, 65];

const _: () = assert!(DROP_SITE_RINGS < super::search::RINGS_MAX);
const _: () = assert!(UNFINISHED_REACH > 0.0 && SET_ASIDE_MAX > 1);

impl World<'_> {
    /// TaskSmartCitizen's entry for citizen `index` whose build goal's site is `site`; returns
    /// the action of the task it took up, `None` when it took none.
    pub(super) fn task_smart_citizen(&mut self, index: u32, site: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        if !self.is_human(unit.owner) {
            return None;
        }
        let at = self.index_of(site)?;
        let built = self.units()[crate::map::index(at)];
        assert_eq!(built.id, site);
        let next = if built.class == FARM {
            if self.workers(site) == 0 {
                let target =
                    Target::Gather { resource: Some(site), storage: None, mode: Mode::Resource };
                self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
                Some(citizen::MOVE_TO_RESOURCE)
            } else {
                self.tend_next_farm(index, at)
            }
        } else if GRANARIES.contains(&built.class) {
            self.deliver_if_taken(index, at);
            self.tend_next_farm(index, at)
        } else if self.rules.catalog.in_set(WALL_SET, built.class)
            && !GUARD_TOWERS.contains(&built.class)
        {
            self.take_up_repair_site(index)
        } else if !self.drop_site_class(&built) {
            self.find_nearby_unfinished(index, at)
        } else {
            self.deliver_if_taken(index, at);
            if unit.goal.player { self.find_resource_near_drop_site(index, at) } else { None }
        };
        assert!(self.units()[crate::map::index(index)].alive, "the citizen lives on");
        assert!(next.is_none() || self.units()[crate::map::index(index)].goal.is_some());
        next
    }

    /// Delivers the citizen's load to the building at `at` when it has one and the building
    /// takes its type (`BuildingAcceptsResource` 005e911a, `DeliverResources` 0062f4d3).
    pub(crate) fn deliver_if_taken(&mut self, index: u32, at: u32) {
        let unit = self.units()[crate::map::index(index)];
        let kind = self.resource_type_of(&self.units()[crate::map::index(at)]);
        let takes = kind == 1 || kind == i32::from(unit.load_type);
        if unit.load > 0 && takes {
            self.deliver_to(index, at);
        }
        assert!(index != at, "a citizen is not a building");
        assert!(!takes || unit.load == 0 || self.units()[crate::map::index(index)].load == 0);
    }

    /// After a wall piece: the owner's nearest repair site within ten tiles of the citizen
    /// (`EEPlayer::NearestRepairSite_00556490`, the citizen's owner and tile) becomes a build
    /// goal for the site's owner (not the player's); MoveToRepairSite.
    fn take_up_repair_site(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let site = self.nearest_repair_site(unit.owner, unit.tile())?;
        let target = self.build_target(site);
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert!(self.repair_sites(unit.owner).any(|s| s == site), "a listed site");
        assert!(self.units()[crate::map::index(index)].goal.is_some(), "the goal it took up");
        Some(citizen::MOVE_TO_REPAIR_SITE)
    }

    /// `IsDropSiteClass_00404aee`: object 194 always; otherwise a building, not a Farm, Dock
    /// or Navy Yard, that takes a resource type from 1 to 6.
    pub fn drop_site_class(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit);
        let drop_site = unit.class == ALWAYS_DROP_SITE
            || (crate::units::is_building(class)
                && !NOT_DROP_SITES.contains(&unit.class)
                && (1..=6).contains(&class.resource_type));
        assert!(!drop_site || unit.class == ALWAYS_DROP_SITE || class.resource_type >= 1);
        assert!(!drop_site || unit.class != FARM);
        drop_site
    }

    /// `FindNearbyUnfinishedBuilding_0060c407`: the units whose footprint corner lies within
    /// four tiles of the finished site's corner (`FUN_00636262` with a whole-tile point: the
    /// tiles `corner − 4 ..= corner + 3` each way), the first in its order that is an unfinished building
    /// of the citizen's owner with hit points, paid for, and not the site itself, is given to
    /// the citizen as a build goal (not the player's); MoveToRepairSite.
    fn find_nearby_unfinished(&mut self, index: u32, at: u32) -> Option<u16> {
        let owner = self.units()[crate::map::index(index)].owner;
        let site = self.units()[crate::map::index(at)];
        let ((x, y), _) = self.footprint(&site);
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let corner = (x as f32, y as f32);
        let mut listed = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_around_point(corner, UNFINISHED_REACH, &mut listed);
        let found = listed[..count].iter().map(|at| &self.units()[crate::map::index(*at)]);
        let found = found.copied().find(|u| {
            u.alive
                && !u.held
                && u.foundation
                && u.id != site.id
                && u.hit_points > 0
                && crate::units::is_building(self.class_of(u))
                && self.site_paid(u)
                && u.owner == owner
        });
        let found = found.map(|u| u.id)?;
        let target = self.build_target(found);
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert!(found != site.id, "another building");
        assert!(matches!(target, Target::Build { repair: false, .. }), "an unfinished one");
        Some(citizen::MOVE_TO_REPAIR_SITE)
    }

    /// `FindResourceNearDropSite_0060c634`: the nearest resource of any kind within six rings
    /// of the drop site at `at`, forest animals left out (`FindNearestResource` 005fef27; when
    /// the first search finds nothing it is made once more, drawing again). A resource that is
    /// neither a tree nor an animal and already has the game rule's six workers, whoever's,
    /// is set aside and the search made again without it; when only such resources are left,
    /// the set-aside list is shuffled (`random_shuffle` 00478f04) and its first taken. The
    /// citizen gets a gather goal on it with the drop site as storage (not the player's) and
    /// goes to MoveToWaitingArea.
    fn find_resource_near_drop_site(&mut self, index: u32, at: u32) -> Option<u16> {
        let search = super::search::Search {
            center: at,
            model: None,
            kind: 1,
            rings: DROP_SITE_RINGS,
            animals: false,
            again: false,
        };
        // Nothing moves from one search to the next.
        let searching_on = super::search::Search { again: true, ..search };
        let mut set_aside = [0u32; SET_ASIDE_MAX];
        let mut count = 0usize;
        let mut found = self.find_nearest_resource_excluding(index, search, &[]);
        if found.is_none() {
            found = self.find_nearest_resource_excluding(index, searching_on, &[]);
        }
        let mut chosen = None;
        for _ in 0..=SET_ASIDE_MAX {
            let Some(resource) = found else { break };
            let full = self.limited(resource)
                && self.workers(resource) >= super::places::WORKERS_PER_RESOURCE_MAX;
            if !full {
                chosen = Some(resource);
                break;
            }
            crate::room::push("full resources", &mut set_aside, &mut count, resource);
            found = self.find_nearest_resource_excluding(index, searching_on, &set_aside[..count]);
        }
        if chosen.is_none() && count > 0 {
            let list = &mut set_aside[..count];
            for i in 1..list.len() {
                let j = self.random_below(u32::try_from(i + 1).expect("small"));
                list.swap(i, crate::map::index(j));
            }
            chosen = Some(list[0]);
        }
        let resource = chosen?;
        let storage = Some(self.units()[crate::map::index(at)].id);
        let target = Target::Gather { resource: Some(resource), storage, mode: Mode::Resource };
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        assert!(count <= SET_ASIDE_MAX);
        assert!(self.unit(resource).is_some(), "a resource of the world");
        Some(citizen::MOVE_TO_WAITING_AREA)
    }

    /// Whether a resource's workers are held to the game rule: neither a tree (class `+0x619`)
    /// nor an animal of `dbanimals`.
    fn limited(&self, resource: u32) -> bool {
        let Some(found) = self.unit(resource) else { return false };
        let class = self.class_of(found);
        let limited = class.resource_type != 3 && !class.animal;
        assert!(!limited || class.resource_type != 3, "trees are never held");
        assert!(!limited || !class.animal, "animals are never held");
        limited
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::citizens::tests::with_fixture;
    use super::super::farms::tests::with_farms;
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// A building of no drop site (a House: two tiles, 100 hit points, taking nothing).
    const HOUSE: u16 = 5;
    /// A drop site that takes everything (two tiles, unit class 2).
    const STORE: u16 = 6;

    /// The farms' fixture with a House and a store laid by citizens.
    fn prepare(fixture: &mut Fixture) {
        with_farms(fixture);
        let farm = fixture.classes[usize::from(FARM)];
        let house = crate::classes::Class { resource_type: 0, resource_amount: 0, ..farm };
        let store = crate::classes::Class { resource_type: 1, ..house };
        fixture.classes[usize::from(HOUSE)] = house;
        fixture.classes[usize::from(STORE)] = store;
    }

    /// Player `player` orders `action` for this tick.
    fn order(world: &mut World<'_>, player: u8, action: Action) {
        let sequence = world.tick();
        world.submit(Command { tick: world.tick(), player, sequence, action }).unwrap();
    }

    /// A foundation of `class` for `player`, centred at `(x, y)`, at 1 hit point, paid for as
    /// a site laid in play is: a Farm not yet.
    fn foundation(world: &mut World<'_>, player: u8, class: u16, (x, y): (f32, f32)) -> u32 {
        let id = world.spawn(player, class, x, y, Some(1)).unwrap();
        let at = world.index_of(id).unwrap();
        (world.unit_mut(at).foundation, world.unit_mut(at).unpaid) = (true, class == FARM);
        id
    }

    /// Steps until `site` is finished, at most `ticks` times.
    fn build(world: &mut World<'_>, site: u32, ticks: u32) {
        for _ in 0..ticks {
            if !world.unit(site).unwrap().foundation {
                break;
            }
            world.step();
        }
        assert!(!world.unit(site).unwrap().foundation, "the site was finished");
        world.step();
    }

    /// After a granary (`TendNextFarm` 0060c52e): a person's builder of a granary with two free,
    /// finished farms beside it, east and west, takes the nearer, the east one, with a gather
    /// goal that is not the player's; a computer player's builder goes Idle with no goal.
    #[test]
    fn a_smart_citizen_tends_the_nearest_farm_after_a_granary() {
        for computer in [false, true] {
            with_fixture(prepare, |world| {
                let player = 1u8;
                if computer {
                    crate::crowding::tests::played_by_computer(world, player);
                }
                let granary = foundation(world, player, GRANARIES[0], (6.0, 6.0));
                let east = world.spawn(player, FARM, 8.0, 6.0, None).unwrap();
                world.spawn(player, FARM, 4.0, 6.0, None).unwrap();
                let builder = world.spawn(player, 2, 9.5, 4.5, None).unwrap();
                order(world, player, Action::Construct { unit: builder, target: granary });
                build(world, granary, 2000);
                let unit = *world.unit(builder).unwrap();
                if !computer {
                    let Target::Gather { resource, storage, .. } = unit.goal.target else {
                        panic!("a gather goal: {:?}", unit.goal);
                    };
                    assert_eq!((resource, storage), (Some(east), None), "the nearer farm");
                    assert!(!unit.goal.player, "AssignFarmGoal's own");
                } else {
                    assert!(!unit.goal.is_some(), "no task: {:?}", unit.goal);
                }
            });
        }
    }

    /// After a farm someone already works the builder tends the next free farm around its
    /// granary; after one nobody works it farms it itself.
    #[test]
    fn a_smart_citizen_farms_the_farm_it_built() {
        with_fixture(prepare, |world| {
            world.set_stockpile(1, [0, 0, 0, 100, 0, 0, 0]);
            world.spawn(1, GRANARIES[0], 6.0, 6.0, None).unwrap();
            let farm = foundation(world, 1, FARM, (8.0, 6.0));
            let builder = world.spawn(1, 2, 9.5, 4.5, None).unwrap();
            order(world, 1, Action::Construct { unit: builder, target: farm });
            build(world, farm, 2000);
            let goal = world.unit(builder).unwrap().goal;
            assert!(
                matches!(goal.target, Target::Gather { resource: Some(f), .. } if f == farm),
                "it farms what it built: {goal:?}"
            );
        });
    }

    /// After a House (`FindNearbyUnfinishedBuilding` 0060c407): the builder takes up the next
    /// unfinished, paid building of its owner within four tiles, with a build goal that is not
    /// the player's; another player's foundation beside it is passed over.
    #[test]
    fn a_smart_citizen_builds_the_next_house() {
        with_fixture(prepare, |world| {
            let first = foundation(world, 1, HOUSE, (4.0, 4.0));
            foundation(world, 0, HOUSE, (4.0, 6.0));
            let second = foundation(world, 1, HOUSE, (6.0, 4.0));
            let builder = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            order(world, 1, Action::Construct { unit: builder, target: first });
            build(world, first, 2000);
            let goal = world.unit(builder).unwrap().goal;
            assert_eq!(goal.target, world.build_target(second), "{goal:?}");
            assert!(!goal.player, "the citizen's own idea");
        });
    }

    /// After a wall piece (`EEPlayer::NearestRepairSite_00556490`): the finished piece leaves
    /// its owner's repair sites, and the builder takes up the nearest one left within ten tiles,
    /// passing over a nearer one of another player's list, with a build goal that is not the
    /// player's. A piece that dies unfinished leaves the list too.
    #[test]
    fn a_smart_citizen_builds_the_next_wall_piece() {
        const WALL: u16 = 7;
        let walls = |fixture: &mut Fixture| {
            prepare(fixture);
            let house = fixture.classes[usize::from(HOUSE)];
            fixture.classes[usize::from(WALL)] = crate::classes::Class { tile_size: 1, ..house };
            let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
            sets[9][0] |= 1 << WALL;
            fixture.sets = sets;
        };
        with_fixture(walls, |world| {
            let piece = |world: &mut World<'_>, player: u8, (x, y): (f32, f32)| {
                let id = foundation(world, player, WALL, (x, y));
                world.note_wall_foundation(world.index_of(id).unwrap());
                id
            };
            let first = piece(world, 1, (4.5, 4.5));
            piece(world, 0, (5.5, 4.5));
            let next = piece(world, 1, (7.5, 4.5));
            let lost = piece(world, 1, (8.5, 4.5));
            let listed = |world: &World<'_>| std::vec::Vec::from_iter(world.repair_sites(1));
            assert_eq!(listed(world), [first, next, lost]);
            let index = world.index_of(lost).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert_eq!(listed(world), [first, next], "a lost piece leaves");
            let builder = world.spawn(1, 2, 4.5, 3.5, None).unwrap();
            order(world, 1, Action::Construct { unit: builder, target: first });
            build(world, first, 2000);
            assert_eq!(listed(world), [next], "the finished piece left");
            let goal = world.unit(builder).unwrap().goal;
            assert_eq!(goal.target, world.build_target(next), "{goal:?}");
            assert!(!goal.player, "the citizen's own idea");
        });
    }

    /// After a drop site the player ordered built (`FindResourceNearDropSite` 0060c634): the
    /// builder gathers the nearest resource around it, with the new building as its storage.
    /// The player sees the whole map, so the tree is explored (the search asks it).
    #[test]
    fn a_smart_citizen_gathers_beside_a_new_drop_site() {
        with_fixture(prepare, |world| {
            world.set_sees_all(1, true);
            world.set_war(1, 0, true);
            let store = foundation(world, 1, STORE, (4.0, 4.0));
            let tree = world.spawn(0, 3, 7.5, 4.5, None).unwrap();
            let builder = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            order(world, 1, Action::Construct { unit: builder, target: store });
            build(world, store, 2000);
            let goal = world.unit(builder).unwrap().goal;
            let Target::Gather { resource, storage, .. } = goal.target else {
                panic!("a gather goal: {goal:?}");
            };
            assert_eq!((resource, storage), (Some(tree), Some(store)));
            assert!(!goal.player, "the citizen's own idea");
        });
    }

    /// GoalIsRepairSite (5011) reads the order (`+0x1ec`, 005ffb75): a builder walking an auto
    /// waypoint is asked about its site, so it looks for it at every point of its path.
    #[test]
    fn a_builder_on_auto_waypoints_still_has_its_site() {
        const GOAL_IS_REPAIR_SITE: u16 = 5011;
        with_fixture(prepare, |world| {
            let site = foundation(world, 1, HOUSE, (6.0, 4.0));
            let builder = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            let at = world.index_of(builder).unwrap();
            assert!(!world.condition(at, GOAL_IS_REPAIR_SITE), "no goal");
            let target = world.build_target(site);
            world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
            assert!(world.condition(at, GOAL_IS_REPAIR_SITE), "its goal");
            crate::routes::put_behind_waypoint(world.unit_mut(at), (5, 3));
            let head = world.units()[crate::map::index(at)].goal;
            assert!(world.condition(at, GOAL_IS_REPAIR_SITE), "its order behind the waypoint");
            assert_eq!(world.units()[crate::map::index(at)].goal, head, "the waypoint still leads");
        });
    }

    /// BuildingDestroyed (2001) is the build goal's hook (0060d4fd), asked of the order: a builder
    /// that walks an auto waypoint to a site killed meanwhile finds so in CheckBuildSiteVisibility
    /// (4013), whose `anyof(BuildingDestroyed, BuildingRepaired)` answers 2: the waypoint is
    /// dropped (005ee965), and MoveToRepairSite, evaluated at once, sends it Idle with no goal
    /// left. NeoEE does it in the emulator's game 40004 at tick 638 (site 04000010, a Dock).
    #[test]
    fn a_builder_on_auto_waypoints_gives_up_a_destroyed_site() {
        const BUILDING_DESTROYED: u16 = 2001;
        const CHECK_BUILD_SITE_VISIBILITY: u16 = 4013;
        with_fixture(prepare, |world| {
            let site = foundation(world, 1, HOUSE, (6.0, 4.0));
            let builder = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            let at = world.index_of(builder).unwrap();
            let target = world.build_target(site);
            let goal = Goal { target, player: false, attempts: 0 };
            world.unit_mut(at).goal = goal;
            crate::routes::put_behind_waypoint(world.unit_mut(at), (5, 3));
            assert!(!world.condition(at, BUILDING_DESTROYED), "the site stands");
            let place = world.index_of(site).unwrap();
            world.unit_mut(place).hit_points = 0;
            world.kill_as(place, crate::units::Killed::Gone);
            assert_eq!(world.units()[crate::map::index(at)].chain.order, goal, "its order still");
            assert!(world.condition(at, BUILDING_DESTROYED), "its order's site is gone");
            world.unit_mut(at).action = CHECK_BUILD_SITE_VISIBILITY;
            world.acquire(at);
            let unit = world.units()[crate::map::index(at)];
            assert_eq!(unit.action, crate::behavior::action::IDLE);
            assert!(!unit.goal.is_some(), "neither the waypoint nor the site: {:?}", unit.goal);
        });
    }

    /// A citizen bound for a store behind an auto waypoint, with no resource left to go back to,
    /// comes into the store's reach: GoalIsStorage and StorageInRange answer 2, the waypoint is
    /// dropped, and activating the gather goal sends it Idle with no goal. `RunGoalAcquisition`
    /// (005f1011) then enters Idle and asks nothing more, so the site in its build queue is taken
    /// up on its next turn and not on this one. NeoEE does it in the emulator's deathmatch 1179
    /// at tick 4,292 (citizen 01000003).
    #[test]
    fn a_citizen_idled_by_its_order_takes_its_build_queue_up_a_turn_later() {
        with_fixture(prepare, |world| {
            let store = world.spawn(1, STORE, 4.0, 4.0, None).unwrap();
            let site = foundation(world, 1, HOUSE, (8.0, 8.0));
            let citizen = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            let at = world.index_of(citizen).unwrap();
            let mode = Mode::Storage;
            let target = Target::Gather { resource: None, storage: Some(store), mode };
            world.unit_mut(at).goal = Goal { target, player: false, attempts: 0 };
            crate::routes::put_behind_waypoint(world.unit_mut(at), (5, 3));
            world.append_site(at, site);
            world.unit_mut(at).action = crate::behavior::action::GET_NEXT_MOVE_WAYPOINT;
            world.acquire(at);
            let unit = world.units()[crate::map::index(at)];
            assert_eq!(unit.action, crate::behavior::action::IDLE);
            assert!(!unit.goal.is_some(), "its order is over: {:?}", unit.goal);
            assert_eq!(unit.build_count, 1, "the site still waits");
            world.acquire(at);
            let unit = world.units()[crate::map::index(at)];
            assert_eq!(unit.goal.target, world.build_target(site), "taken up a turn later");
            assert_eq!(unit.build_count, 0, "no longer queued");
        });
    }

    /// Two unfinished Houses in reach of a finished one: the search takes the first in the region
    /// table's order, which with a building wider than a tile on the list is the lowest unit id
    /// first (`QueryUnitsAroundPoint_00636262`, 00411bd1): the first made. An unpaid one, as an
    /// Airport's runway pieces are (`+0x338`, 0060c4bf), is passed over: in the emulated
    /// NeoEE's work game 88044 the builder of a Tank Factory beside one went Idle.
    #[test]
    fn the_next_house_is_the_first_in_the_search_s_order() {
        with_fixture(prepare, |world| {
            let site = world.spawn(1, HOUSE, 4.0, 4.0, None).unwrap();
            let unpaid = foundation(world, 1, HOUSE, (6.0, 6.0));
            let unpaid = world.index_of(unpaid).unwrap();
            world.unit_mut(unpaid).unpaid = true;
            let first = foundation(world, 1, HOUSE, (6.0, 4.0));
            foundation(world, 1, HOUSE, (4.0, 6.0));
            let builder = world.spawn(1, 2, 4.5, 2.5, None).unwrap();
            let [builder, at] = [builder, site].map(|id| world.index_of(id).unwrap());
            let next = world.find_nearby_unfinished(builder, at);
            assert_eq!(next, Some(citizen::MOVE_TO_REPAIR_SITE));
            let goal = world.units()[crate::map::index(builder)].goal;
            assert_eq!(goal.target, world.build_target(first));
        });
    }
}
