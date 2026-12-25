//! The computer player's repair pass (`EECPCivilizationManager::RepairBuildings_0046d77d`,
//! `notes/computer_players.md` 3.3), every 31 seconds from the first think **[sure, read in the
//! disassembly]**:
//!
//! 1. The player's unit list is walked from its head for the buildings to tend: finished, or a
//!    site no builder is counted on (`+0x274` zero), so an abandoned site is taken up again;
//!    below 0.8 of their hit points; the head of their chain (`+0x1cc` zero: a gate is tended
//!    once); not a Volcano or a Farm; and not a wall at 1 hit point or none. Nothing asks whether
//!    it stands: a destroyed building is on the list, with none of its hit points, until its body
//!    is deleted (0055f947), and a citizen is sent to it too. So is one replaced earlier in the
//!    tick (a full Settlement now a Town Center): the old one, killed, is still on the list, and
//!    the tick's end points the goal at the new one (`crate::unit_swaps`). The list starts with the
//!    manager's own at `+0x28`, which nothing in the base game's code was found to fill.
//! 2. The free citizens (`CollectFreeCitizens_0048f3a6`): the unit manager's, Female Citizens
//!    first, that `IsUnitFreeForTask_0048f7cb` passes.
//! 3. For each building in turn while citizens remain, that list is sorted **in place** by the
//!    squared distance between the citizens' tiles and the building's (`+0x1c`, `+0x20`, whole
//!    tiles; `StdSort_0046e9b8` with 0048e894, `crate::stl_sort`), so citizens as far from one
//!    building as each other keep the order the building before left them in. The first on the
//!    building's own AI area is taken (0046ea9c), or for a Dock or Navy Yard simply the first;
//!    with none, the building waits for the next pass, the list staying sorted for the next.
//! 4. The citizen leaves the list and gets the build-repair goal, a player's, on a gate's nearer
//!    post: the last part when it is not farther than part 0, whose distance was stored
//!    (0046da29..0046da5f). The goal is pushed with its own kept behind it
//!    (`PushUnitGoal_005f05bd(goal, 1, 0)`, 0046da81) and the entry of the action the citizen is
//!    in is run once more (class slot 29, 0046da93) with no `SetAction` before it. So one that
//!    gathers goes to the building as its script next moves it on and comes back to its
//!    resource; and an idle one draws its idle animation again and, as Idle's entry advances the
//!    goal queue, loses the repair at once.

use super::Computers;
use super::centers::{object_tile, squared};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Below this share of its hit points a building is repaired (0x82792c, 0.8f).
const REPAIR_SHARE: f32 = 0.8;
/// The Volcano (`dbobjects` 366), which the repair pass leaves alone.
const VOLCANO: u16 = 366;
/// The Dock and the Navy Yard (`dbobjects` 36 and 65), which the repair pass sends the nearest
/// free citizen to whatever its area.
const DOCK: u16 = 36;
const NAVY_YARD: u16 = 65;
/// Damaged buildings and free citizens one repair pass lists (port-only bound; the original's
/// vectors grow). The user's saved games reach more than 256 of them, under 1,024.
const REPAIRS_MAX: usize = 4096;

impl Computers<'_> {
    /// The repair pass (the module's comment). Returns how many citizens were sent.
    pub(super) fn repair(&self, computer: &super::Computer, world: &mut World<'_>) -> u32 {
        let player = computer.player;
        let mut damaged = [0u32; REPAIRS_MAX];
        let mut damaged_count = 0usize;
        // The player's unit list from its head (`crate::owner_lists`).
        for id in world.owner_list_ids(player) {
            let Some(unit) = world.unit_or_replaced(id) else { continue };
            if needs_repair(world, &unit) {
                crate::room::push("damaged units", &mut damaged, &mut damaged_count, unit.id);
            }
        }
        let mut free = [0u32; REPAIRS_MAX];
        let mut free_count = 0usize;
        let filed = self.filed_citizens(world, player);
        for unit in filed.filter(|u| super::build::free_citizen(player, (u, self.citizen(u)))) {
            crate::room::push("free citizens", &mut free, &mut free_count, unit.id);
        }
        let mut sent = 0u32;
        for building in damaged[..damaged_count].iter().copied() {
            if free_count == 0 {
                break;
            }
            let Some(at) = nearest_free(world, &mut free[..free_count], building) else { continue };
            let citizen = free[at];
            free.copy_within(at + 1..free_count, at);
            free_count -= 1;
            let part = nearer_post(world, citizen, building);
            tend(world, citizen, part);
            sent += 1;
        }
        assert!(sent <= u32::try_from(damaged_count).expect("bounded"), "one per building");
        assert!(free_count <= REPAIRS_MAX, "the free list only shrinks");
        sent
    }
}

/// Sends `citizen` to repair `part` as the pass does (the module's point 4).
fn tend(world: &mut World<'_>, citizen: u32, part: u32) {
    let index = world.index_of(citizen).expect("a free citizen");
    let action = world.units()[crate::map::index(index)].action;
    if action == 0 {
        return;
    }
    let target = world.build_target(part);
    let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
    world.push_goal(index, goal, true);
    world.enter(index, action);
    assert!(citizen != part, "a building, not the citizen");
    assert!(world.units()[crate::map::index(index)].action != 0, "a scripted citizen");
}

/// Whether `unit` is a building the repair pass looks after (the module's point 1).
fn needs_repair(world: &World<'_>, unit: &Unit) -> bool {
    // `EEUnit::Kill` (00616c31) leaves none, however the unit fell.
    let left = if unit.alive { unit.hit_points } else { 0 };
    let class = world.class_of(unit);
    if !crate::units::is_building(class) || unit.held || unit.container != 0 {
        return false;
    }
    if unit.class == crate::units::FARM || unit.class == VOLCANO {
        return false;
    }
    let wall = world.rules.catalog.in_set(super::targeting::WALL_SET, unit.class);
    if wall && left <= 1 {
        return false;
    }
    let most = world.kind(unit.owner, unit.class).hit_points;
    // `fild` both and `fidiv` on the stack, compared with the stored 0.8f (0x82792c).
    let share = f64::from(left) / f64::from(most.max(1));
    let low = share < f64::from(REPAIR_SHARE);
    assert!(!low || left < most.max(1), "only a damaged building");
    low && (!unit.foundation || world.builders_counted(unit.id) == 0)
}

/// Sorts `free` by squared tile distance to `building` and returns the place of the citizen
/// that goes (the module's point 3), `None` with none on its area.
fn nearest_free(world: &World<'_>, free: &mut [u32], building: u32) -> Option<usize> {
    assert!(free.len() <= REPAIRS_MAX, "the pass's list");
    let site = world.unit_or_replaced(building)?;
    let tile = object_tile(world, &site);
    // The distance is taken at each comparison: a list of keys would be 64 KB of stack.
    let distance = |id: u32| {
        let unit = world.unit(id).expect("a citizen not yet sent");
        squared(object_tile(world, unit), tile)
    };
    crate::stl_sort::sort(free, &|a, b| distance(*a) < distance(*b));
    let anywhere = site.class == DOCK || site.class == NAVY_YARD;
    let area = super::upgrades::anchor_area(world, &site);
    let at = free.iter().position(|id| {
        let unit = world.unit(*id).expect("listed above");
        anywhere || super::upgrades::anchor_area(world, unit) == area
    });
    assert!(at.is_none_or(|at| at < free.len()), "one of the list");
    at
}

/// The part of `building` the citizen goes to (the module's point 4): the building itself, or
/// for the head of a gate the nearer of its posts.
fn nearer_post(world: &World<'_>, citizen: u32, building: u32) -> u32 {
    // One replaced this tick has no unit of its own; its goal goes to its chain's head whichever
    // post is nearer (0060bad0 follows `+0x1cc`).
    let Some(head) = world.index_of(building) else { return building };
    let walker = *world.unit(citizen).expect("a free citizen");
    let last = world.chain_last(head);
    let gate = world.class_of(&world.units()[crate::map::index(head)]).unit_class
        == crate::behavior::gates::GATE_CLASS;
    if !gate || last == head {
        return building;
    }
    let Some(first) = world.chain_container(last) else { return building };
    // `UnitSquaredDistance2D_00406d5e`: the two differences squared and added on the stack.
    let distance = |part: u32| {
        let post = world.units()[crate::map::index(part)];
        let (dx, dy) = (X87::load(post.x) - walker.x, X87::load(post.y) - walker.y);
        dy * dy + dx * dx
    };
    let stored = X87::load(distance(first).store());
    let part = if distance(last) <= stored { last } else { first };
    let id = world.units()[crate::map::index(part)].id;
    assert!(id != citizen, "never the citizen itself");
    assert!(world.chain_head(part) == head, "a part of the gate");
    id
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::centers::{object_tile, squared};
    use super::{Computers, nearest_free, needs_repair};
    use crate::computer::tests::{attributes, estate_roster};
    use crate::units::{CITIZEN, FEMALE_CITIZEN};
    use crate::world::World;
    use std::vec::Vec;

    fn with(world_of: impl FnMut(&mut World<'_>)) {
        crate::behavior::with_citizen_script(
            |fixture| {
                fixture.classes[2].repair_rate = 10.0;
                fixture.classes[4].unit_class = 2;
            },
            world_of,
        );
    }

    /// The free list is sorted in place for each building (0046d95f sorts the pass's own
    /// vector): three citizens as far from the second building as each other go in the order
    /// the first building left them, nearest to it first, not in the order they were listed.
    #[test]
    fn ties_keep_the_order_the_building_before_left() {
        // Wide enough that nobody stands on the map's edge, an area of its own.
        let mut fixture = crate::world::tests::Fixture::sized(24);
        fixture.classes[4].unit_class = 2;
        {
            let world = &mut fixture.world(7);
            let first = world.spawn(1, 4, 30.5, 24.5, Some(300)).unwrap();
            let second = world.spawn(1, 4, 24.5, 24.5, Some(300)).unwrap();
            let at = object_tile(world, world.unit(second).unwrap());
            let tile = |dx: i32, dy: i32| {
                let centre = |v: i32| f32::from(i16::try_from(v).unwrap()) + 0.5;
                (centre(at.0 + dx), centre(at.1 + dy))
            };
            let spots = [tile(-3, 0), tile(0, 3), tile(3, 0)];
            let free = spots.map(|(x, y)| world.spawn(1, 2, x, y, None).unwrap());
            let away = |id: u32| squared(object_tile(world, world.unit(id).unwrap()), at);
            assert_eq!(free.map(away), [9, 9, 9], "a tie");
            let mut fresh = free;
            assert_eq!(nearest_free(world, &mut fresh, second), Some(0), "the list's first");
            assert_eq!(fresh, free, "a tie moves nobody");
            let mut sorted = free;
            assert_eq!(nearest_free(world, &mut sorted, first), Some(0), "the nearest");
            assert_eq!(sorted, [free[2], free[1], free[0]], "by distance to the first");
            let kept = sorted;
            assert_eq!(nearest_free(world, &mut sorted, second), Some(0));
            assert_eq!(sorted, kept, "the second building takes the list as it is");
        }
    }

    /// A site nobody is counted on is tended like a damaged building (0046d7e4..0046d7f4), one
    /// with a builder counted is not. 480 of 600 is still tended: the stored 0.8f (0x82792c) is
    /// a little more than 0.8, so the first that is not is 481.
    #[test]
    fn an_abandoned_site_is_taken_up_again() {
        with(|world| {
            let hall = world.spawn(1, 4, 5.5, 5.5, Some(479)).unwrap();
            let index = world.index_of(hall).unwrap();
            let most = world.kind(1, 4).hit_points;
            assert_eq!(most, 600, "the fixture's");
            let tended = |world: &World<'_>| needs_repair(world, world.unit(hall).unwrap());
            assert!(tended(world), "479 of 600");
            world.unit_mut(index).foundation = true;
            assert_eq!(world.builders_counted(hall), 0);
            assert!(tended(world), "a site left alone");
            let citizen = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
            let builder = world.index_of(citizen).unwrap();
            let target = world.build_target(hall);
            let mut goal = crate::behavior::Goal { target, ..Default::default() };
            if let crate::behavior::Target::Build { work, .. } = &mut goal.target {
                work.counted = true;
            }
            world.unit_mut(builder).goal = goal;
            assert_eq!(world.builders_counted(hall), 1);
            assert!(!tended(world), "somebody builds it");
            world.unit_mut(index).foundation = false;
            assert!(tended(world), "finished: whoever works on it");
            world.unit_mut(index).hit_points = 480;
            assert!(tended(world), "0.8 is below 0.8f");
            world.unit_mut(index).hit_points = 481;
            assert!(!tended(world), "enough");
        });
    }

    /// The pass walks the player's list with no life test (0046d77d): a destroyed building whose
    /// body is not yet deleted is still tended, being below its share of hit points, and once
    /// deleted it is not on the list.
    #[test]
    fn a_destroyed_building_is_tended_until_deleted() {
        with(|world| {
            let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            let listed = |world: &World<'_>| {
                world
                    .owner_list(1)
                    .any(|slot| needs_repair(world, &world.units()[crate::map::index(slot)]))
            };
            assert!(!listed(world), "whole");
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let body = *world.unit(hall).unwrap();
            assert!(!body.alive && !body.deleted, "a body");
            assert!(listed(world), "the original sends a citizen to it");
        });
    }

    /// A Settlement that fills up and becomes the next tier earlier in the tick is still on the
    /// list as the dead building it was, so the pass sends the nearest citizen to it, and the
    /// tick's end points the goal at the new, whole one (NeoEE, fleet 403, tick 8,406: citizen
    /// 06000086's goal, of class 43, on the new Town Center 06000111). The new one alone is not
    /// tended.
    #[test]
    fn a_building_replaced_this_tick_is_tended() {
        use crate::behavior::Target;
        crate::behavior::with_citizen_script(
            |fixture| {
                fixture.classes[4].unit_class = 2;
                fixture.classes.resize(6, fixture.classes[4]);
            },
            |world| {
                let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
                let citizen = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
                let index = world.index_of(hall).unwrap();
                let damaged = |world: &World<'_>| -> Vec<u32> {
                    let listed =
                        world.owner_list_ids(1).filter_map(|id| world.unit_or_replaced(id));
                    listed.filter(|unit| needs_repair(world, unit)).map(|unit| unit.id).collect()
                };
                assert!(damaged(world).is_empty(), "whole");
                world.added.ticking = true;
                world.upgrade_garrison(index, 5);
                assert_eq!(damaged(world), [hall], "the old one, dead on the list");
                assert_eq!(nearest_free(world, &mut [citizen], hall), Some(0));
                assert_eq!(super::nearer_post(world, citizen, hall), hall);
                let target = world.build_target(hall);
                let repairs = Target::build(hall, true, 4);
                assert_eq!(target, repairs, "a repair, of the class it was");
                let at = world.index_of(citizen).unwrap();
                let goal = crate::behavior::Goal { target, player: true, attempts: 0 };
                world.unit_mut(at).goal = goal;
                world.add_pending_units();
                world.apply_unit_swaps();
                world.delete_queued();
                world.added.ticking = false;
                let new = world.units()[crate::map::index(index)].id;
                assert_ne!(new, hall, "a new unit");
                let goal = world.unit(citizen).unwrap().goal.target;
                assert!(matches!(goal, Target::Build { site, .. } if site == new), "{goal:?}");
                assert!(damaged(world).is_empty(), "the new one is whole");
            },
        );
    }

    /// The unit manager's citizens come Female Citizens first, each kind in its filing order
    /// (`CollectCitizens` 0048f725 inserts both at its list's begin).
    #[test]
    fn female_citizens_are_listed_first() {
        let mut fixture = crate::world::tests::Fixture::sized(24);
        let women = usize::from(FEMALE_CITIZEN);
        fixture.classes.resize(women + 1, crate::classes::Class::default());
        fixture.classes[usize::from(CITIZEN)] = fixture.classes[2];
        fixture.classes[women] = fixture.classes[2];
        let mut world = fixture.world(7);
        let men =
            [(20.5, 24.5), (22.5, 24.5)].map(|(x, y)| world.spawn(1, CITIZEN, x, y, None).unwrap());
        let women = [(24.5, 24.5), (26.5, 24.5)]
            .map(|(x, y)| world.spawn(1, FEMALE_CITIZEN, x, y, None).unwrap());
        let attributes = attributes();
        let easy = super::super::Difficulty::Easy;
        let computers = Computers::new(&world, 1 << 1, &attributes, estate_roster(), easy);
        computers.start(&mut world);
        let filed: Vec<u32> = computers.filed_citizens(&world, 1).map(|u| u.id).collect();
        let of = |ids: [u32; 2]| -> Vec<u32> {
            world.record(1, world.unit(ids[0]).unwrap().class).collect()
        };
        assert_eq!((filed.len(), of(women).len(), of(men).len()), (4, 2, 2), "all filed");
        assert_eq!(filed, [of(women), of(men)].concat(), "the women's record, then the men's");
    }

    /// The repair goal is pushed and the citizen's own action entered again, with no `SetAction`
    /// (0046da62..0046da93): a gathering citizen keeps its action and its gather goal behind the
    /// repair; an idle one, whose entry advances the goal queue, is left with no goal.
    #[test]
    fn a_repair_waits_on_the_citizen_s_action() {
        use crate::behavior::{Goal, Mode, Target, action, citizen};
        with(|world| {
            let hall = world.spawn(1, 4, 5.5, 5.5, Some(300)).unwrap();
            let id = world.spawn(1, 2, 8.5, 8.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            assert_eq!(world.unit(id).unwrap().action, action::IDLE);
            super::tend(world, id, hall);
            let unit = *world.unit(id).unwrap();
            assert_eq!((unit.goal.target, unit.action), (Target::None, action::IDLE), "popped");
            assert_eq!(unit.build_count, 0, "nor is it queued");
            let tree = world.spawn(0, 3, 9.5, 7.5, None).unwrap();
            let target =
                Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.unit_mut(index).action = citizen::MOVE_TO_RESOURCE;
            super::tend(world, id, hall);
            let unit = *world.unit(id).unwrap();
            assert!(matches!(unit.goal.target, Target::Build { site, .. } if site == hall));
            assert!(unit.goal.player, "made with 1");
            assert_eq!(unit.queued.len(), 1, "its gathering waits behind");
            assert_eq!(unit.action, citizen::MOVE_TO_RESOURCE, "the action it was in");
        });
    }
}
