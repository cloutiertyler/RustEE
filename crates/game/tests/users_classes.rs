//! Loads the user's `dbobjects` (`game/data/db`, git-ignored) into the simulation's class
//! table, if present: every used record must convert, and a Citizen and a Galley must keep the
//! passability the data gives them.

use game::classes::{CLASS_COUNT_MAX, Class, load};
use rts_engine::map::{TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER};
use std::{fs, path::PathBuf};

#[test]
fn every_used_object_becomes_a_class() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbobjects.dat");
    let Ok(objects) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    let present = load(&objects, &mut classes).unwrap();
    assert_eq!(present, 574, "612 of the 724 records are named, 38 of them out of the game");
    let (citizen, galley) = (&classes[32], &classes[97]);
    assert!(citizen.passes[0] && !citizen.passes[usize::from(TILE_CLASS_DEEP_WATER)]);
    assert!(galley.passes[usize::from(TILE_CLASS_DEEP_WATER)] && !galley.passes[0]);
    assert!(galley.passes[usize::from(TILE_CLASS_SHALLOW_WATER)]);
    assert!(citizen.hit_points > 0 && citizen.line_of_sight > 0.0);
    eprintln!("citizen: {citizen:?}");
}

/// Every present class names a behavior group, and every group has its script in the install
/// (`game/data/unit ai scripts`), found without regard to case as the game finds it. Classes
/// with no group name (resources, decorations) get a table holding only Idle.
#[test]
fn every_behavior_group_has_a_script() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data");
    let (Ok(objects), Ok(scripts)) =
        (fs::read(root.join("db/dbobjects.dat")), fs::read_dir(root.join("unit ai scripts")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let scripts: Vec<String> =
        scripts.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let mut names = vec![[0u8; game::classes::BEHAVIOR_NAME_BYTES]; 128];
    let count = game::classes::behavior_groups(&objects, &mut classes, &mut names).unwrap();
    let names: Vec<String> = names[..count as usize]
        .iter()
        .map(|n| {
            String::from_utf8_lossy(&n[..n.iter().position(|b| *b == 0).unwrap_or(52)]).into_owned()
        })
        .collect();
    let missing: Vec<&String> = names
        .iter()
        .filter(|n| !n.is_empty() && !scripts.contains(&format!("{}.tai", n.to_lowercase())))
        .collect();
    eprintln!("{count} behavior groups; without a script: {missing:?}");
    assert!(missing.is_empty());
    assert_eq!(names[usize::from(classes[32].behavior_group)], "Citizen");
}

/// `EEPlayer::AddUnit` (005549d1) marks its class's tech node available through
/// `FUN_004019a1`, which takes an id from 0 to 13 as an epoch's own node: no present class
/// names an epoch as its tech, so the port's mark (`World::mark_class_tech_node`) only ever
/// reaches a tech's node. The one air animal (unit class 28, the Eagle) is of air traffic kind
/// 1, not 2, which its `IsAtWaypoint` (005fae5a) and `EvaluateCondition` (005faefd) test.
#[test]
fn no_class_names_an_epoch_as_its_tech() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbobjects.dat");
    let Ok(objects) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let epochs: Vec<usize> = (0..classes.len())
        .filter(|at| classes[*at].present && (0..14).contains(&classes[*at].tech_id))
        .collect();
    assert!(epochs.is_empty(), "classes naming an epoch: {epochs:?}");
    let birds: Vec<(usize, i32)> = (0..classes.len())
        .filter(|at| classes[*at].present && classes[*at].unit_class == 28)
        .map(|at| (at, classes[at].air_traffic_kind))
        .collect();
    assert_eq!(birds, [(327, 1)], "the Eagle, of air traffic kind 1");
}

/// The constructor's derived flags (`EEUnitClass::EEUnitClass` 0061c35b) on the user's data: the
/// classes whose buildable list names a power (`+0x61f`, `game::classes::mark_powers`) are the
/// prophets (unit classes 13 and 26); some classes have the Set Unit Behavior (`+0x621`) and
/// Patrol buttons; no line of sight reaches past 32, so the cut changes nothing in the data.
#[test]
fn the_constructor_s_flags_from_the_data() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let (Ok(objects), Ok(tree)) =
        (fs::read(root.join("dbobjects.dat")), fs::read(root.join("dbtechtree.dat")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
    let used = game::techs::load(&tree, &mut techs).unwrap() as usize;
    let casting = game::classes::mark_powers(&objects, &techs[..used], &mut classes).unwrap();
    let casters: Vec<(usize, i32)> = (0..classes.len())
        .filter(|at| classes[*at].casts_powers)
        .map(|at| (at, classes[at].unit_class))
        .collect();
    assert_eq!(casting, 24, "the prophets: {casters:?}");
    assert!(casting > 0 && casters.iter().all(|c| c.1 == 13 || c.1 == 26), "prophets: {casters:?}");
    let most = classes.iter().map(|c| c.power_count).max().unwrap_or(0);
    eprintln!("the caster with the most powers has {most}");
    assert!(most > 1 && usize::from(most) < game::classes::POWERS_MAX, "room to spare: {most}");
    let sight = classes.iter().filter(|c| c.present).map(|c| c.line_of_sight).fold(0.0, f32::max);
    assert!(sight <= game::classes::LINE_OF_SIGHT_MAX, "the farthest sight {sight}");
    let setters = classes.iter().filter(|c| c.sets_behavior).count();
    let patrollers = classes.iter().filter(|c| c.patrol_button).count();
    eprintln!("{setters} with Set Unit Behavior, {patrollers} with Patrol");
    assert!(setters > 0 && patrollers > 0);
}

/// The debris classes of the shipped data (`dbobjects+0x328`, `class+0x404`): 63 buildings
/// of the game leave one (Steel Mill 4, out of it, names 362 too), 30 of them object 361, 25
/// object 362 and 8 object 364, of one, two and three tiles. The three are ambient objects (unit class 0, so simple units with no draws), of one
/// hit point, never in a building's way and with no population, and only 361 is not inert.
#[test]
fn sixty_three_buildings_leave_debris() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbobjects.dat");
    let Ok(objects) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    let leaves = |debris: u16| classes.iter().filter(|c| c.present && c.debris == debris).count();
    assert_eq!([361, 362, 364].map(leaves), [30, 25, 8]);
    let leaving = classes.iter().filter(|c| c.present && c.debris != 0);
    assert!(leaving.clone().all(|c| c.unit_class >= 2), "complex units");
    assert_eq!(leaving.count(), 63);
    for (object, size) in [(361, 1), (362, 2), (364, 3)] {
        let debris = &classes[object];
        assert_eq!((debris.unit_class, debris.tile_size, debris.hit_points), (0, size, 1));
        assert_eq!((debris.never_in_the_way, debris.population), (true, 0));
        assert_eq!(debris.inert, object != 361, "object {object}");
        assert!(!debris.path_obstacle, "it stops nobody");
    }
}

/// Only the trees are trees (`class+0x619`, resource type 3): not a Barracks or a Capitol,
/// though both have the byte `dbobjects` 0x3ae set as a tree does (`class+0x618`).
#[test]
fn a_building_is_no_tree() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbobjects.dat");
    let Ok(objects) = fs::read(path) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    load(&objects, &mut classes).unwrap();
    assert!(classes[238].is_tree && classes[341].is_tree, "a Maple and a Spruce");
    assert!(!classes[34].is_tree && !classes[41].is_tree, "a Barracks and the Capitol");
    let trees = classes.iter().filter(|c| c.present && c.is_tree);
    assert!(trees.clone().all(|c| c.resource_type == 3) && trees.count() > 10);
}
