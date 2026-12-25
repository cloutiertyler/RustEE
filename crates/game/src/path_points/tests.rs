extern crate std;
use crate::behavior::Target;
use crate::command::{Action, Command};
use crate::group_move::{FIRST, LAST};
use crate::selection_orders::{ADD_PATROL_POINT, ATTACK, PATROL};
use crate::start::PATH_POINT;
use crate::world::World;
use crate::world::tests::Fixture;

/// The path point's class, and the Town Center as a building towns take.
fn points_and_towns(fixture: &mut Fixture) {
    let point = usize::from(PATH_POINT);
    fixture.classes.resize(point + 1, crate::classes::Class::default());
    fixture.classes[point].present = true;
    fixture.classes[point].hit_points = 1;
    fixture.classes[4].unit_class = 2;
}

/// `player`'s order `order` on `units`, as its members; with none, the one member an empty
/// selection sends.
fn order(world: &mut World<'_>, player: u8, order: u8, units: &[u32], (a, b): (u32, u32)) {
    let none = [u32::MAX];
    let units = if units.is_empty() { &none[..] } else { units };
    for (at, &unit) in units.iter().enumerate() {
        let mut marks = 0;
        if at == 0 {
            marks |= FIRST;
        }
        if at + 1 == units.len() {
            marks |= LAST;
        }
        let action = Action::Member { order, unit, a, b, marks };
        world.apply(Command { tick: world.tick(), player, sequence: 0, action });
    }
}

/// The tiles of the group in slot `slot`, and the ids of its points.
fn tiles(world: &World<'_>, slot: u8) -> std::vec::Vec<(u16, u16)> {
    world.patrols.points(slot).iter().map(|point| point.tile).collect()
}

fn ids_of(world: &World<'_>, slot: u8) -> std::vec::Vec<u32> {
    world.patrols.points(slot).iter().map(|point| point.id).collect()
}

fn selected(world: &mut World<'_>, player: u8, units: &[u32]) {
    let old: std::vec::Vec<u32> = world.moves.selected.of(usize::from(player)).to_vec();
    old.iter().for_each(|u| world.order_select(player, *u, false));
    units.iter().for_each(|u| world.order_select(player, *u, true));
}

fn patrol_of(world: &World<'_>, unit: u32) -> (u8, u16) {
    let goal = world.unit(unit).unwrap().order_goal().target;
    let Target::Patrol { group, point, .. } = goal else { panic!("a patrol: {goal:?}") };
    (group, point)
}

/// Three soldiers given a patrol point (`EEMAddPatrolPoint::Execute` 004b2f61) share one new
/// group of one point, one unit id and one set of draws, where an order a unit would have made
/// three: the next unit made is the one after the point. A second point joins the leader's
/// group alone, again once.
#[test]
fn a_selection_shares_one_patrol() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let units = [4.5f32, 5.5, 6.5].map(|x| world.spawn(1, 1, x, 5.5, None).unwrap());
        world.step();
        order(world, 1, ADD_PATROL_POINT, &units, (8, 8));
        let groups = units.map(|u| patrol_of(world, u).0);
        assert!(groups.iter().all(|g| *g == groups[0]), "one group: {groups:?}");
        assert_eq!(tiles(world, groups[0]), [(8, 8)]);
        assert_eq!(ids_of(world, groups[0]), [units[2] + 1]);
        order(world, 1, ADD_PATROL_POINT, &units, (3, 8));
        assert_eq!(tiles(world, groups[0]), [(8, 8), (3, 8)]);
        let next = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
        assert_eq!(next, units[2] + 3, "two points between them");
    });
}

/// With nothing selected the point is made in a group of its own, which no unit patrols; the
/// group stays, its point can be selected, and a point added after it goes right behind the
/// selected one while a patrol further on keeps walking to the point it was walking to
/// (`InsertPointAfter_005528d3`).
#[test]
fn a_selected_point_takes_the_next_one_behind_it() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let guard = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.step();
        order(world, 1, ADD_PATROL_POINT, &[], (8, 8));
        let alone = guard + 1;
        let point = world.path_point(alone).expect("the point made");
        assert_eq!((point.owner, point.tile, point.killed), (1, (8, 8), false));
        order(world, 1, ADD_PATROL_POINT, &[guard], (3, 8));
        order(world, 1, ADD_PATROL_POINT, &[guard], (9, 5));
        let (group, _) = patrol_of(world, guard);
        let ids = ids_of(world, group);
        assert_eq!(ids[..2], [guard + 2, guard + 3], "a second group");
        // The guard walks to its second point; a third goes in before it.
        let index = world.index_of(guard).unwrap();
        world.unit_mut(index).goal.target =
            Target::Patrol { group, point: 1, forward: true, lost: None, unset: false };
        selected(world, 1, &[ids[0]]);
        assert_eq!(world.selection_leader(1), Some(ids[0]), "the point leads");
        world.sweep_selections();
        assert_eq!(world.moves.selected.of(1), &[ids[0]], "and stays selected");
        order(world, 1, ADD_PATROL_POINT, &[ids[0]], (6, 8));
        assert_eq!(tiles(world, group), [(3, 8), (6, 8), (9, 5)]);
        assert_eq!(ids_of(world, group), [guard + 2, guard + 4, guard + 3], "each keeps its id");
        assert_eq!(patrol_of(world, guard), (group, 2), "still to (9, 5)");
        let mut points = std::vec::Vec::new();
        assert_eq!(world.path_point_group(ids[0], &mut |id| points.push(id)), 3);
        assert_eq!(points, [guard + 2, guard + 4, guard + 3], "its whole group");
        let none = world.path_point_group(guard, &mut |id| points.push(id));
        assert_eq!((none, points.len()), (0, 3), "a soldier is no point");
    });
}

/// The Patrol button (0x73 with −1) sends every member round the leader's town from the point
/// nearest the leader, though another member stands nearer the other point: each walks to that
/// point first (the goal's clone 00615588 stands on the point before it, 00552879, and 8020 takes
/// the next, 0055274c). One target serves the whole selection: `EEMPatrol::Execute` 004ba255
/// finds it once, from its first unit (005ecb95, 005526e3), before it makes the groups. Led by a
/// patrol point (object 0xdf there), the order adds a point on the town's nearest one to the
/// leader's own group instead (00552616).
#[test]
fn the_patrol_button_takes_the_leaders_point_for_everyone() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.spawn(1, 4, 11.5, 5.5, None).unwrap();
        world.load_towns();
        let chunk: [u8; 0] = [];
        assert_eq!(world.set_up_players(&chunk), 2, "two points");
        world.start_towns();
        let leader = world.spawn(1, 1, 10.5, 7.5, None).unwrap();
        let other = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        world.step();
        order(world, 1, PATROL, &[leader, other], (u32::MAX, 0));
        let (group, at) = patrol_of(world, leader);
        assert_eq!(patrol_of(world, other), (group, at), "the leader's town and point");
        let town = *world.patrol_group(group).unwrap();
        let aimed = tiles(world, group)[usize::from(at)];
        assert!(town.town && aimed.0 > 8, "the eastern, its nearest");
        selected(world, 1, &[]);
        order(world, 1, ADD_PATROL_POINT, &[], (8, 8));
        // A fresh selection led by the lone point: its group gains the town's eastern point.
        let lone = other + 1;
        selected(world, 1, &[lone]);
        let before = world.random_state();
        order(world, 1, PATROL, &[lone], (u32::MAX, 0));
        let slot = world.point_group(lone).unwrap();
        let chain = *world.patrol_group(slot).unwrap();
        assert_eq!(chain.count, 2, "one more");
        assert_eq!(tiles(world, slot)[1], aimed, "on the eastern point");
        assert_ne!(world.random_state(), before, "the point drew");
        assert_eq!(patrol_of(world, leader), (group, at), "the soldiers patrol on");
    });
}

/// A person who goes on clicking patrol points gets every one (`CreatePoint_00552947` inserts
/// into a vector with no bound, and each order brings one, 004b2f61): here 1,200 in one group,
/// past the 64 the port once kept in silence, a byte's 256 and the 1,024 its owner's list once
/// held. Each draws, takes a serial, stands on both lists and counts in the checksum; one goes in
/// after a selected point far along the chain and moves the goal past it on; one is killed there;
/// and the soldier walks the chain to its end and back. A save holds them all, and so does the
/// group in the original's own format.
#[test]
fn a_patrol_takes_every_point_a_person_gives_it() {
    const CLICKS: u16 = 1200;
    let tile = |at: u16| if at == 0 { (9, 9) } else { (1 + at % 7, 1 + at / 7 % 7) };
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let guard = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        for at in 0..CLICKS {
            let before = world.random_state();
            let (x, y) = tile(at);
            order(world, 1, ADD_PATROL_POINT, &[guard], (u32::from(x), u32::from(y)));
            assert_ne!(world.random_state(), before, "point {at} drew");
        }
        let (slot, _) = patrol_of(world, guard);
        let made: std::vec::Vec<u32> = (1..=u32::from(CLICKS)).map(|n| guard + n).collect();
        assert_eq!(ids_of(world, slot), made, "a serial each, in the order clicked");
        assert!(tiles(world, slot).iter().copied().eq((0..CLICKS).map(tile)), "each on its tile");
        let index = world.index_of(guard).unwrap();
        let goal = |point, forward| {
            let (lost, unset) = (None, false);
            Target::Patrol { group: slot, point, forward, lost, unset }
        };
        // One after the seventy-first, before the one the goal is on.
        world.unit_mut(index).goal.target = goal(1000, true);
        let after = made[70];
        selected(world, 1, &[after]);
        order(world, 1, ADD_PATROL_POINT, &[after], (8, 2));
        let made_last = guard + u32::from(CLICKS) + 1;
        assert_eq!(ids_of(world, slot)[70..73], [after, made_last, made[71]], "in its place");
        assert_eq!(world.unit(guard).unwrap().goal.target, goal(1001, true), "the same point");
        // The Delete command on the thousandth.
        world.order_delete(1, made[999]);
        assert!(world.path_point(made[999]).unwrap().killed, "its hit point gone");
        let term = |id: &u32| {
            let point = world.path_point(*id).unwrap();
            u32::from(!point.killed) + u32::from(point.tile.0) + u32::from(point.tile.1)
        };
        let ids = ids_of(world, slot);
        assert_eq!(world.patrol_points_term(), ids.iter().map(term).sum::<u32>(), "each counts");
        assert_eq!(world.listed_point_count(1), u32::from(CLICKS) + 1, "on its owner's list");
        assert_eq!(world.points_on((8, 2), 0), 1, "and on its tile's");
        a_whole_group_is_saved(world, slot);
        // To the end of the open chain and back to its start, point by point.
        world.unit_mut(index).goal.target = goal(0, true);
        let last = CLICKS;
        for next in (1..=last).chain((0..last).rev()) {
            assert!(world.next_patrol_point(index).is_some(), "a next point");
            let Target::Patrol { point, .. } = world.unit(guard).unwrap().goal.target else {
                panic!("patrolling")
            };
            assert_eq!(point, next, "one further");
        }
    });
}

/// The group in slot `slot` of player 1's comes back whole from a save of the port's, with all
/// else, and is written whole among the player's groups in the original's format, where every
/// point is an empty entry of its bucket and the group names each (`FUN_00552bd3`); and a load
/// of that file has the room for it (`crate::load_room`).
fn a_whole_group_is_saved(world: &mut World<'_>, slot: u8) {
    // A game is saved between ticks.
    world.step();
    let ids = ids_of(world, slot);
    let mut bytes = std::vec![0u8; 1 << 22];
    let length = crate::save::save(world, &mut bytes).unwrap() as usize;
    crate::behavior::tests::with_script_and(0, points_and_towns, |loaded| {
        crate::save::load(loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(loaded, world);
        assert_eq!(loaded.patrols.points(slot), world.patrols.points(slot), "every point");
    });
    let identity =
        crate::save_player::Identity { name: b"", color: [0.0; 3], civilization_name: b"" };
    let shown = crate::save_player::Presentation::INITIAL;
    let seats = [crate::save_players::Seat { identity, shown }; 2];
    let (mut room, mut whole) = (std::vec![0; 1 << 21], std::vec![0; 1 << 21]);
    let length = world.write_players(None, (&seats, 1), &mut room, &mut whole).unwrap();
    let read = scenario::players_fields::read(&whole[..length as usize]).unwrap();
    let player = read.players.iter().nth(1).unwrap();
    let group = player.player.groups.iter().next().expect("the group");
    assert!(group.units.iter().eq(ids.iter().copied()), "names every point");
    let entries = player.player.roster.buckets.iter().flat_map(|b| b.iter());
    let points = entries.filter(|unit| unit.class_id == u32::from(PATH_POINT)).count();
    assert_eq!(points, ids.len(), "an entry a point");
    assert_eq!(crate::load_room::check(&whole[..length as usize]), Ok(()), "a load has room");
}

/// The state with selected points, an inserted one and a group nobody patrols comes back whole
/// from a save, and both play on alike.
#[test]
fn patrol_points_survive_a_save() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let guard = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        order(world, 1, ADD_PATROL_POINT, &[], (8, 8));
        order(world, 1, ADD_PATROL_POINT, &[guard], (3, 8));
        selected(world, 1, &[guard + 1]);
        order(world, 1, ADD_PATROL_POINT, &[guard + 1], (6, 8));
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(world, &mut bytes).unwrap() as usize;
        let (patrols, checksum) = (world.patrols, world.checksum());
        crate::save::load(world, &bytes[..length]).unwrap();
        assert_eq!(world.patrols, patrols, "the groups");
        assert_eq!(world.checksum(), checksum, "the state");
        assert_eq!(world.moves.selected.of(1), &[guard + 1], "the selected point");
    });
}

/// A patrol leads to its point's unit, which stays at the height it was made at (0061572c):
/// NeoEE's helicopter (seed 84002, tick 7542) flew to a point made at 0.001155 whose ground a
/// building had since levelled, and a flight's cuts depend on the whole length, so the port's,
/// flying to the ground of the moment, drifted from it by the last digit. Ground raised after
/// the point was made does not raise it, nor does a save and a load; one made then is higher.
#[test]
fn a_patrol_point_keeps_the_height_it_was_made_at() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let unit = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
        world.step();
        order(world, 1, ADD_PATROL_POINT, &[unit], (8, 8));
        let height = |world: &World<'_>| {
            let unit = world.unit(unit).unwrap();
            world.destination_point(unit, (8, 8))
        };
        let made = world.map().height_at(8.5, 8.5).unwrap();
        assert_eq!(height(world), ((8.5, 8.5), Some(made)), "the ground it was made on");
        world.map_mut().set_heights((7, 7), (10, 10), made + 0.75);
        assert_eq!(world.map().height_at(8.5, 8.5), Some(made + 0.75), "raised");
        assert_eq!(height(world), ((8.5, 8.5), Some(made)), "the point stays");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(world, &mut bytes).unwrap() as usize;
        crate::save::load(world, &bytes[..length]).unwrap();
        assert_eq!(height(world), ((8.5, 8.5), Some(made)), "saved with it");
        let group = patrol_of(world, unit).0;
        order(world, 1, ADD_PATROL_POINT, &[unit], (9, 8));
        let points = world.patrols.points(group);
        assert_eq!(
            [points[0].height, points[1].height],
            [made.to_bits(), (made + 0.75).to_bits()],
            "each its own"
        );
    });
}

/// An attack order naming a patrol point (`EEMAttackUnit::Execute` 004b3958): nobody may attack
/// it, so the soldier is split off (005de545) and walks to the corner of its tile, facing
/// required (005de6fa..005de732), as NeoEE sent one to (29, 21) in fleet game 217; and a point
/// whose hit point is gone is no target.
#[test]
fn an_attack_on_a_patrol_point_walks_to_it() {
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let unit = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
        world.step();
        order(world, 2, ADD_PATROL_POINT, &[], (8, 8));
        let point = world.patrols.live().next().expect("the point's group").2[0].id;
        assert!(world.unit(point).is_none(), "no unit of the table");
        order(world, 1, ATTACK, &[unit], (point, 0));
        let goal = world.unit(unit).unwrap().order_goal();
        let Target::Location { x, y, point: at, facing } = goal.target else {
            panic!("a walk: {goal:?}")
        };
        assert_eq!((x, y), (8, 8), "the point's tile");
        assert_eq!(at.at((x, y)), (8.0, 8.0), "its corner");
        assert!(facing.required && !facing.engage, "facing it, not to fight on the way");
        assert!(world.kill_patrol_point(2, point), "its hit point gone");
        order(world, 1, ATTACK, &[unit], (point, 0));
        assert_eq!(world.unit(unit).unwrap().order_goal(), goal, "the walk goes on");
    });
}

/// A player with no building left still has regions to attack where its patrol points stand
/// (0047d258 lists every complex unit on the map then, and object 223 is one): the points of
/// one influence cell make one region, the last on the player's list, for the list is taken
/// from its back. A building of its own leaves no other region.
#[test]
fn patrol_points_are_regions_once_the_buildings_are_gone() {
    use crate::computer::attack_regions::{ENTRIES_MAX, Region, list};
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut regions = [Region::default(); ENTRIES_MAX];
        assert_eq!(list(world, 2, 1, &mut regions), 0, "player 1 has nothing");
        order(world, 1, ADD_PATROL_POINT, &[], (7, 8));
        order(world, 1, ADD_PATROL_POINT, &[], (8, 7));
        order(world, 1, ADD_PATROL_POINT, &[], (9, 5));
        world.step();
        let count = list(world, 2, 1, &mut regions);
        let tiles: std::vec::Vec<_> = regions[..count].iter().map(|r| r.tile).collect();
        assert_eq!(tiles, [(9, 5), (8, 7)], "a region for each cell, its last point's");
        world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.step();
        let count = list(world, 2, 1, &mut regions);
        assert_eq!(count, 1, "the building alone");
        assert!(world.listed_point(regions[0].slot).is_none(), "and no point");
    });
}

/// A patrol point stretches its owner's box in the intelligence files (0047cbcc widens it over
/// every complex unit with hit points, and a point has one): round the guard at (5, 5) alone
/// the box is that tile, and with points at (8, 8) and (9, 5) it reaches both. A dead guard
/// still heads the list, so the box starts at its tile; a list of nothing leaves all 0.
#[test]
fn patrol_points_stretch_the_box() {
    use crate::computer::intelligence::refresh;
    crate::behavior::tests::with_script_and(0, points_and_towns, |world| {
        let bounds = |world: &mut World<'_>| {
            refresh(world, (1.0, 1.0), (2, 1), 0, (true, false));
            world.intelligence[2][1].bounds
        };
        assert_eq!(bounds(world), [0; 4], "nothing listed");
        let guard = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        world.step();
        assert_eq!(bounds(world), [5, 5, 5, 5], "the guard alone");
        order(world, 1, ADD_PATROL_POINT, &[], (8, 8));
        order(world, 1, ADD_PATROL_POINT, &[], (9, 5));
        assert_eq!(bounds(world), [8, 5, 9, 5], "top, left, right, bottom");
        let index = world.index_of(guard).unwrap();
        world.unit_mut(index).hit_points = 0;
        assert_eq!(bounds(world), [8, 5, 9, 5], "from the head's tile, dead or not");
    });
}

/// A rally order that names another player's patrol point finds it, a unit of the original's
/// table (`EEMSetRallyGoal::Execute` 004be00d by 0053b889): at peace it is the place clicked, at
/// war an attack on the point where the sender sees it and the place where he does not; an id
/// nothing has leaves the rally as it was. The port ignored the order (state comparison, mixed
/// orders, seed 1203: NeoEE's next citizen walked to the place, tick 8,546).
#[test]
fn a_rally_order_on_a_patrol_point_is_taken() {
    use crate::behavior::Point;
    use crate::rally::Rally;
    let prepare = |fixture: &mut Fixture| {
        points_and_towns(fixture);
        fixture.players = 3;
    };
    crate::behavior::tests::with_script_and(0, prepare, |world| {
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let soldier = world.spawn(2, 1, 8.5, 5.5, None).unwrap();
        world.step();
        order(world, 2, ADD_PATROL_POINT, &[soldier], (8, 8));
        let (group, _) = patrol_of(world, soldier);
        let point = world.patrols.points(group)[0].id;
        assert!(world.unit(point).is_none() && world.path_point(point).is_some(), "a point");
        selected(world, 1, &[hall]);
        let rallied = |world: &mut World<'_>, tile, target| {
            let action = Action::SetRally { building: hall, tile, target };
            world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
            world.unit(hall).unwrap().rally.goals().to_vec()
        };
        let place = |tile| Rally::Place { tile, point: Point::Centre };
        world.set_war(1, 2, false);
        assert_eq!(rallied(world, (3, 4), point), [place((3, 4))], "at peace, the place");
        assert_eq!(rallied(world, (4, 4), point + 100), [place((3, 4))], "nothing by that id");
        world.set_war(1, 2, true);
        world.set_sees_all(1, true);
        let attack = Rally::Attack { target: point, tile: (8, 8), loaded: false };
        assert_eq!(rallied(world, (4, 4), point), [attack], "seen, at war");
    });
}
