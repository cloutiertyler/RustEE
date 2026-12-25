//! Grants every tech in the user's tech tree (`game/data/db`, git-ignored), if present, to a
//! player in a small world holding one unit of every land class, running every event's effects
//! against the real catalog: no stat may become non-finite or out of range, and every living
//! unit keeps positive health.

use game::classes::{CLASS_COUNT_MAX, Class};
use game::combat::Tables;
use game::effects::{
    Catalog, EFFECT_COUNT_MAX, EVENT_COUNT_MAX, EVENT_EFFECTS_MAX, Effect, Event, SET_WORDS,
    UNIT_SET_COUNT_MAX,
};
use game::techs::{TECH_COUNT_MAX, Tech};
use game::units::Unit;
use game::world::{PLAYER_COUNT_MAX, Rules, World};
use rts_engine::map::{Map, Storage, Tile, counts};
use std::{fs, path::PathBuf};

mod common;

#[allow(clippy::cast_possible_truncation, reason = "17 fits; checked below")]
const PLAYERS: u32 = PLAYER_COUNT_MAX as u32;
const _: () = assert!(PLAYERS as usize == PLAYER_COUNT_MAX);
const SIDE: u32 = 80;

/// The rules, as loaded from the user's files.
struct Data {
    classes: Vec<Class>,
    tables: Tables,
    techs: Vec<Tech>,
    effects: Vec<Effect>,
    events: Vec<Event>,
    event_effects: Vec<u16>,
    sets: Vec<[u64; SET_WORDS]>,
    /// Every graphic's turrets, from the models (`common::turrets`).
    turrets: Box<game::turrets::Table>,
}

fn data() -> Option<Data> {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let read = |name: &str| fs::read(db.join(name)).ok();
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    let objects = read("dbobjects.dat")?;
    game::classes::load(&objects, &mut classes).ok()?;
    classes.truncate(usize::try_from(db::Table::parse(&objects, 1948).ok()?.count()).ok()?);
    let tables =
        Tables::load(&read("dbweapontohit.dat")?, &read("dbfamily.dat")?, &read("dbworld.dat")?)
            .ok()?;
    let mut techs = vec![Tech::default(); TECH_COUNT_MAX];
    let count = game::techs::load(&read("dbtechtree.dat")?, &mut techs).ok()?;
    techs.truncate(usize::try_from(count).ok()?);
    let mut effects = vec![Effect::default(); EFFECT_COUNT_MAX];
    let mut events = vec![Event::default(); EVENT_COUNT_MAX];
    let mut event_effects = vec![0u16; EVENT_EFFECTS_MAX];
    let (mut sets, mut scratch) =
        (vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX], vec![[0u64; SET_WORDS]; UNIT_SET_COUNT_MAX]);
    game::effects::load_effects(&read("dbeffects.dat")?, &mut effects).ok()?;
    game::effects::load_events(&read("dbevents.dat")?, &mut events, &mut event_effects).ok()?;
    let set_count =
        game::effects::load_sets(&read("dbunitset.dat")?, &classes, &mut sets, &mut scratch)
            .ok()?;
    sets.truncate(usize::try_from(set_count).ok()?);
    let turrets = common::turrets(&db.join("../.."), &classes)?;
    Some(Data { classes, tables, techs, effects, events, event_effects, sets, turrets })
}

/// Grants every tech to player 1 in a world holding one unit of every land class, checks the
/// stats, runs 20 ticks, and returns (techs granted, units placed).
fn grant_all(data: &Data) -> (usize, u32) {
    let (tile_count, vertices, visibility) = counts(SIDE, PLAYERS);
    let grid = usize::try_from(SIDE * SIDE).unwrap();
    let mut tiles = vec![Tile::default(); usize::try_from(tile_count).unwrap()];
    let mut heights = vec![0.0; usize::try_from(vertices).unwrap()];
    let mut counters = vec![0; usize::try_from(visibility).unwrap()];
    let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(SIDE / 2, SIDE / 2, PLAYERS, 0, storage).unwrap();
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
    let catalog = Catalog {
        effects: &data.effects,
        events: &data.events,
        event_effects: &data.event_effects,
        sets: &data.sets,
        listless: &[],
        areas: &[],
        calamities: &[],
        upgrades: &[],
        upgrade_times: &[],
        graphic_effects: &[],
        graphics: &[],
    };
    let rules = Rules { classes: &data.classes, combat: &data.tables, techs: &data.techs, catalog };
    let mut tables = unit_tables(1024);
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let mut world = World::new(5, 2, map, rules, tables.storage(), &mut stats, path);
    world.set_turrets(&data.turrets);
    let mut placed = 0u32;
    for (class, kind) in (0u16..).zip(&data.classes) {
        if kind.present && kind.passes[0] {
            let (x, y) = (
                f32::from(u16::try_from(40 + placed % 20).unwrap()) + 0.5,
                f32::from(u16::try_from(30 + placed / 20).unwrap()) + 0.5,
            );
            placed += u32::from(world.spawn(1, class, x, y, None).is_ok());
        }
    }
    // Garrison tiers (notes/garrisons.md 1): Settlement 43 → Town Center 35 → Capitol 41;
    // Granary 52 → Improved Granary 698; the last tiers have none.
    for (from, to) in [(43, Some(35)), (35, Some(41)), (41, None), (52, Some(698))] {
        assert_eq!(world.garrison_upgrade(1, from).0, to, "the tier after {from}");
    }
    assert!(data.classes[32].can_garrison && data.classes[480].can_garrison, "citizens garrison");
    // The units placed researched their own classes' techs as they were added
    // (`EEPlayer::AddUnit`); the grants give the rest, so count every tech researched.
    data.techs.iter().for_each(|tech| {
        world.grant(1, tech.id);
    });
    let granted =
        (0..data.techs.len()).filter(|p| world.researched(1, u16::try_from(*p).unwrap())).count();
    for class in (0u16..).take(data.classes.len()) {
        let kind = world.kind(1, class);
        let floats = [kind.attack, kind.range, kind.line_of_sight, kind.maximum_velocity];
        assert!(floats.iter().chain(&kind.armor).all(|v| v.is_finite()), "class {class}");
        assert!(kind.range >= 0.0 && kind.line_of_sight >= 0.0, "class {class}");
        assert!(kind.maximum_velocity >= 0.0, "class {class}");
        assert!(!kind.present || kind.hit_points >= 1, "class {class}");
    }
    assert!(world.units().iter().all(|u| !u.alive || u.hit_points > 0));
    for _ in 0..20 {
        world.step();
    }
    (granted, placed)
}

#[test]
fn every_tech_applies_cleanly() {
    let Some(data) = data() else {
        eprintln!("no game/data; skipping");
        return;
    };
    let (granted, placed) = grant_all(&data);
    eprintln!("granted {granted} of {} techs to a world of {placed} units", data.techs.len());
    assert!(granted > 600);
}

/// A unit table of `slots`, its hot records, grid heads and contact pool, and the sub-sector
/// records and graph node pool a world borrows beside them.
struct UnitTables {
    units: Vec<Unit>,
    hot: Vec<game::lookup::Hot>,
    cells: Vec<u32>,
    contacts: Vec<game::contacts::Node>,
    sub_sectors: Vec<game::subsectors::SubSector>,
    route_nodes: Vec<game::routes::Node>,
    tables: Box<game::world_tables::Tables>,
    path_tables: Box<game::world_tables::PathTables>,
    group_tables: Box<game::world_tables::GroupTables>,
    tasks: Vec<game::world_tables::Task>,
    marks: Vec<game::units::OlderMark>,
    tried: Vec<u32>,
}

fn unit_tables(slots: usize) -> UnitTables {
    UnitTables {
        units: vec![Unit::default(); slots],
        hot: vec![game::lookup::Hot::default(); slots],
        cells: vec![0; game::lookup::CHAIN_COUNT],
        contacts: vec![game::contacts::Node::default(); game::contacts::nodes(slots)],
        sub_sectors: vec![
            game::subsectors::SubSector::default();
            game::subsectors::SUB_SECTORS_MAX
        ],
        route_nodes: vec![game::routes::Node::default(); game::routes::POOL_NODES],
        tables: Box::default(),
        path_tables: Box::default(),
        group_tables: Box::default(),
        tasks: vec![game::world_tables::Task::default(); game::world_tables::TASKS_MAX],
        marks: vec![game::units::OlderMark::default(); game::units::OLDER_MARKS_MAX],
        tried: vec![0; game::units::TRIED_WORDS],
    }
}

impl UnitTables {
    fn storage(&mut self) -> game::units::Storage<'_> {
        game::units::Storage {
            units: &mut self.units,
            more: None,
            hot: &mut self.hot,
            cells: &mut self.cells,
            contacts: &mut self.contacts,
            sub_sectors: &mut self.sub_sectors,
            route_nodes: &mut self.route_nodes,
            tables: &mut self.tables,
            path_tables: &mut self.path_tables,
            group_tables: &mut self.group_tables,
            tasks: &mut self.tasks,
            marks: &mut self.marks,
            tried: &mut self.tried,
        }
    }
}
