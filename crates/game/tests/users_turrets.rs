//! The turret table from the user's models (`game/data`, git-ignored), if present, as the edges
//! build it: the classes whose graphics have `turret_` parts are tanks, anti-aircraft guns and
//! warships, each turning its turrets at a speed its record gives; and an armed turret class
//! ordered to attack a unit beside it turns its turrets toward it with its body still, the
//! same way in two runs.

use game::classes::{CLASS_COUNT_MAX, Class};
use game::combat::Tables;
use game::units::{UNIT_COUNT_MAX, Unit};
use game::world::{PLAYER_COUNT_MAX, Rules, World};
use rts_engine::map::{Map, Storage, Tile, counts};
use std::{fs, path::PathBuf};

mod common;

const SIDE: u32 = 48;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

/// Plays `tank` attacking `target` on a flat map for `ticks`, and returns each tick's turret
/// angle, yaw and checksum.
fn duel(
    (classes, tables, turrets): (&[Class], &Tables, &game::turrets::Table),
    (tank, target): (u16, u16),
    ticks: u32,
) -> Vec<(f32, f32, u64)> {
    let (tile_count, vertices, visibility) = counts(SIDE, 3);
    let grid = (SIDE * SIDE) as usize;
    let mut tiles = vec![Tile::default(); tile_count as usize];
    let mut heights = vec![0.0; vertices as usize];
    let mut counters = vec![0; visibility as usize];
    let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(SIDE / 2, SIDE / 2, 3, 0, storage).unwrap();
    let (mut stamp, mut cost, mut parent) = (vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut state, mut heap) = (vec![0; grid], vec![(0, 0, 0); 1 << 12]);
    let mut parked = vec![rts_engine::path::Parked::default(); 1 << 16];
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let techs = [game::techs::Tech::default()];
    let catalog = game::effects::Catalog::empty();
    let rules = Rules { classes, combat: tables, techs: &techs, catalog };
    let count = 256usize;
    let mut units = vec![Unit::default(); count];
    let mut hot = vec![game::lookup::Hot::default(); count];
    let mut cells = vec![0; game::lookup::CHAIN_COUNT];
    let mut contacts = vec![game::contacts::Node::default(); game::contacts::nodes(count)];
    let mut sub_sectors =
        vec![game::subsectors::SubSector::default(); game::subsectors::SUB_SECTORS_MAX];
    let mut route_nodes = vec![game::routes::Node::default(); game::routes::POOL_NODES];
    let mut tables: Box<game::world_tables::Tables> = Box::default();
    let mut path_tables: Box<game::world_tables::PathTables> = Box::default();
    let mut group_tables: Box<game::world_tables::GroupTables> = Box::default();
    let mut tasks = vec![game::world_tables::Task::default(); game::world_tables::TASKS_MAX];
    let mut marks = vec![game::units::OlderMark::default(); game::units::OLDER_MARKS_MAX];
    let mut tried = vec![0; game::units::TRIED_WORDS];
    let storage = game::units::Storage {
        units: &mut units,
        more: None,
        hot: &mut hot,
        cells: &mut cells,
        contacts: &mut contacts,
        sub_sectors: &mut sub_sectors,
        route_nodes: &mut route_nodes,
        tables: &mut tables,
        path_tables: &mut path_tables,
        group_tables: &mut group_tables,
        tasks: &mut tasks,
        marks: &mut marks,
        tried: &mut tried,
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * classes.len()];
    let mut world = World::new(7, 3, map, rules, storage, &mut stats, path);
    world.set_turrets(turrets);
    world.set_war(1, 2, true);
    let shooter = world.spawn(1, tank, 20.5, 20.5, None).unwrap();
    let victim = world.spawn(2, target, 23.5, 20.5, None).unwrap();
    let order = game::command::Command {
        tick: 0,
        player: 1,
        sequence: 0,
        action: game::command::Action::Attack { unit: shooter, target: victim },
    };
    world.submit(order).unwrap();
    let mut seen = Vec::new();
    for _ in 0..ticks {
        world.step();
        let unit = *world.unit(shooter).unwrap();
        seen.push((unit.turret_angles[0], unit.yaw, world.checksum()));
    }
    assert!(UNIT_COUNT_MAX as usize >= count, "a small table");
    seen
}

#[test]
fn turret_classes_aim_their_turrets() {
    let db = root().join("data/db");
    let (Ok(objects), Ok(to_hit), Ok(family), Ok(world)) = (
        fs::read(db.join("dbobjects.dat")),
        fs::read(db.join("dbweapontohit.dat")),
        fs::read(db.join("dbfamily.dat")),
        fs::read(db.join("dbworld.dat")),
    ) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    game::classes::load(&objects, &mut classes).unwrap();
    let tables = Tables::load(&to_hit, &family, &world).unwrap();
    let turrets = common::turrets(&root(), &classes).expect("the models");
    let with: Vec<u16> = (0u16..)
        .zip(&classes)
        .filter(|(_, c)| c.present && !turrets.of(c.graphic).is_empty())
        .map(|(i, _)| i)
        .collect();
    let graphics: std::collections::BTreeSet<i32> =
        with.iter().map(|c| classes[usize::from(*c)].graphic).collect();
    eprintln!("{} classes on {} graphics have turrets", with.len(), graphics.len());
    assert_eq!(graphics.len(), 34, "every turret model in the game, the pillbox among them");
    assert!(turrets.count() >= 30, "ships carry several");
    // Every armed turret class turns its turrets: a positive speed in its record.
    let armed: Vec<u16> =
        with.iter().copied().filter(|c| classes[usize::from(*c)].attack > 0.0).collect();
    assert!(!armed.is_empty());
    for class in &armed {
        let speed = classes[usize::from(*class)].turret_speed;
        assert!(speed > 0.0, "class {class}: turret speed {speed}");
    }
    // A land tank with a range, against the first land class without turrets.
    let tank = armed
        .iter()
        .copied()
        .find(|c| {
            let class = &classes[usize::from(*c)];
            class.passes[0] && class.range >= 4.0 && class.maximum_velocity > 0.0
        })
        .expect("a land turret class");
    let target = (0u16..)
        .zip(&classes)
        .find(|(_, c)| c.present && c.passes[0] && c.hit_points > 1000 && c.graphic >= 0)
        .map(|(i, _)| i)
        .unwrap();
    let data = (classes.as_slice(), &tables, turrets.as_ref());
    let seen = duel(data, (tank, target), 60);
    let speed = classes[usize::from(tank)].turret_speed;
    assert!(seen[0].0 < 0.0, "the turret turns right toward the east: {}", seen[0].0);
    assert!(seen[0].0.abs() <= speed * 0.05 + 1.0e-5, "by at most a step");
    assert!(seen.iter().all(|s| s.1 == 0.0), "the body keeps facing +y");
    let last = seen.last().unwrap().0;
    assert!((last + std::f32::consts::FRAC_PI_2).abs() < 0.2, "on the target: {last}");
    assert_eq!(seen, duel(data, (tank, target), 60), "two runs agree");
}
