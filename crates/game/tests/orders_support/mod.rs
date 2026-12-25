//! A scenario's world as the campaign tests build it: the user's data (`game/data/db`, models
//! and unit AI scripts), a scenario file's map and players loaded into a world with its unit
//! scripts, and a computer player for every slot but the person's. Copied from
//! `users_campaigns.rs`, whose own harness is private to it.

#![allow(dead_code)]

use game::classes::{CLASS_COUNT_MAX, Class};
use game::combat::Tables;
use game::units::{UNITS_AT_FIRST, Unit};
use game::world::{PLAYER_COUNT_MAX, Rules, World};
use rts_engine::map::{Map, Storage, Tile, counts};
use std::{fs, path::PathBuf};

#[path = "../common/mod.rs"]
mod common;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

pub struct Data {
    pub techs: Vec<game::techs::Tech>,
    pub classes: Vec<Class>,
    pub tables: Tables,
    pub terrain_classes: Vec<u8>,
    /// One unit AI table per behavior group, and the stances (leaked: they live for the test).
    pub scripts: &'static [tai::Table<'static>],
    pub stances: Vec<game::behavior::Stance>,
    /// The computer players' attributes (`dbcpbehavior`) and the classes they build with,
    /// found by `dbobjects` name.
    pub attributes: Box<[game::computer::Attribute; game::computer::ATTRIBUTE_COUNT]>,
    pub roster: game::computer::Roster,
    /// Every graphic's turrets, from the models (`common::turrets`).
    pub turrets: Box<game::turrets::Table>,
    /// The calamity classes by `dbcalamity` position, at the default variant's damage factor,
    /// which a saved game's cast goals name (`game::restore_goals`).
    pub calamities: Vec<game::calamity::Class>,
    /// The unit sets (`dbunitset`), which say what a wall or a gate is: with none, a wall joins
    /// its owner's repair sites from a save and nothing takes it off as it is finished.
    pub sets: Vec<[u64; game::effects::SET_WORDS]>,
}

/// The position of the `dbobjects` record named `name`.
fn class_named(objects: &[u8], name: &str) -> Option<u16> {
    use db::generated::dbobjects::{RECORD_BYTES, Row};
    let table = db::Table::parse(objects, RECORD_BYTES).ok()?;
    (0..table.count())
        .find(|p| Row::new(table.record(*p).unwrap()).unwrap().name() == name.as_bytes())
        .and_then(|p| u16::try_from(p).ok())
}

/// Loads `<group>.tai` for every behavior group, with includes found without regard to case;
/// a group with no script (an empty name) gets a table holding only Idle.
fn scripts(
    names: &[[u8; game::classes::BEHAVIOR_NAME_BYTES]],
) -> Option<&'static [tai::Table<'static>]> {
    let folder = root().join("data/unit ai scripts");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        let stem = path.file_stem()?.to_string_lossy().to_lowercase();
        files.push((stem, fs::read(&path).ok()?));
    }
    let files: &'static [(String, Vec<u8>)] = Box::leak(files.into_boxed_slice());
    let mut tables = Vec::new();
    for name in names {
        let name = String::from_utf8_lossy(
            &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())],
        )
        .to_lowercase();
        let root_script: &'static [u8] =
            files.iter().find(|(n, _)| *n == name).map_or(&[], |(_, b)| b.as_slice());
        let storage = tai::Storage {
            actions: Box::leak(vec![tai::Action::default(); 256].into_boxed_slice()),
            transitions: Box::leak(vec![tai::Transition::default(); 1024].into_boxed_slice()),
            conditions: Box::leak(vec![0u16; 4096].into_boxed_slice()),
        };
        let mut include = |wanted: &[u8]| {
            let wanted = String::from_utf8_lossy(wanted).to_lowercase();
            files.iter().find(|(n, _)| *n == wanted).map(|(_, b)| b.as_slice())
        };
        tables.push(tai::load(root_script, &mut include, storage).ok()?);
    }
    Some(Box::leak(tables.into_boxed_slice()))
}

pub fn data() -> Option<Data> {
    let db = root().join("data/db");
    let read = |name: &str| fs::read(db.join(name)).ok();
    let mut classes = vec![Class::default(); CLASS_COUNT_MAX];
    game::classes::load(&read("dbobjects.dat")?, &mut classes).ok()?;
    let mut names = vec![[0u8; game::classes::BEHAVIOR_NAME_BYTES]; 128];
    let groups =
        game::classes::behavior_groups(&read("dbobjects.dat")?, &mut classes, &mut names).ok()?;
    let scripts = scripts(&names[..groups as usize])?;
    let mut stances = vec![game::behavior::Stance::default(); 16];
    let stance_count =
        game::behavior::load_stances(&read("dbunitbehavior.dat")?, &mut stances).ok()?;
    stances.truncate(stance_count as usize);
    let tables =
        Tables::load(&read("dbweapontohit.dat")?, &read("dbfamily.dat")?, &read("dbworld.dat")?)
            .ok()?;
    let mut terrain_classes = Vec::new();
    db::variable::frame("dbterrain.dat", &read("dbterrain.dat")?, &mut |piece| {
        if piece.kind == "terrain" {
            let row = db::generated::dbterrain_terrain::Row::new(piece.record).expect("a block");
            terrain_classes.push(if row.slot() == -1 {
                0
            } else {
                u8::try_from(row.tile_class()).unwrap()
            });
        }
    })
    .ok()?;
    let mut techs = vec![game::techs::Tech::default(); game::techs::TECH_COUNT_MAX];
    let count = game::techs::load(&read("dbtechtree.dat")?, &mut techs).ok()?;
    techs.truncate(count as usize);
    let objects = read("dbobjects.dat")?;
    let named = |name: &str| class_named(&objects, name);
    let roster = game::computer::Roster {
        citizen: named("Citizen")?,
        town_center: named("b  Town Center")?,
        house: named("b  House"),
        barracks: named("b  Barracks"),
        soldiers: [
            named("Inf06 - LongSword"),
            named("Inf04 - Short Sword"),
            named("Inf02 - Spearman"),
            named("Inf01 - Clubman"),
        ],
    };
    let mut attributes =
        Box::new([game::computer::Attribute::default(); game::computer::ATTRIBUTE_COUNT]);
    game::computer::load_attributes(&read("dbcpbehavior.dat")?, &mut attributes).ok()?;
    let turrets = common::turrets(&root(), &classes)?;
    let mut calamities =
        vec![game::calamity::Class::default(); game::calamity::CALAMITY_CLASSES_MAX];
    let files = (&read("dbcalamity.dat")?[..], &read("dbgfxeffects.dat")?[..]);
    game::calamity::load_classes(files, 1.0, &mut calamities).ok()?;
    let empty = [0u64; game::effects::SET_WORDS];
    let mut sets = vec![empty; game::effects::UNIT_SET_COUNT_MAX];
    let mut scratch = sets.clone();
    let file = read("dbunitset.dat")?;
    let count = game::effects::load_sets(&file, &classes, &mut sets, &mut scratch).ok()?;
    sets.truncate(count as usize);
    Some(Data {
        sets,
        calamities,
        techs,
        classes,
        tables,
        terrain_classes,
        scripts,
        stances,
        attributes,
        roster,
        turrets,
    })
}

pub fn campaign_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(root().join("campaigns"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|c| fs::read_dir(c.path().join("scenarios")).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "scn"))
        .collect();
    paths.sort();
    paths
}

/// The chunk of `kind` in a file, unpacked, with its version.
pub fn unpacked(file: &[u8], kind: scenario::ChunkKind) -> (Vec<u8>, (u32, u32)) {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == kind).unwrap();
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    (body, (chunk.major, chunk.minor))
}
/// Loads a saved game into a fresh world on its map and hands the world, with what the load
/// did, to `then`.
pub fn with_world<T>(
    data: &Data,
    file: &[u8],
    then: &mut dyn FnMut(&mut World<'_>, game::original::Loaded) -> T,
) -> T {
    let (map_chunk, _) = unpacked(file, scenario::ChunkKind::Map);
    let (players_chunk, _) = unpacked(file, scenario::ChunkKind::Players);
    let (world_chunk, world_version) = unpacked(file, scenario::ChunkKind::World);
    let (physics_chunk, physics_version) = unpacked(file, scenario::ChunkKind::Other(8));
    let settings = scenario::world::read(&world_chunk, world_version).unwrap();
    let physics = scenario::physics::read(&physics_chunk, physics_version).unwrap();
    let source = scenario::map::Map::parse(&map_chunk).unwrap();
    let side = source.side_a + source.side_b;
    let players = u32::try_from(PLAYER_COUNT_MAX).unwrap();
    let (tiles, vertices, visibility) = counts(side, players);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, &data.terrain_classes, players, storage).unwrap();
    let grid = (side * side) as usize;
    let (mut stamp, mut cost, mut parent, mut state) =
        (vec![0; grid], vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut heap, mut parked) =
        (vec![(0, 0, 0); 1 << 16], vec![rts_engine::path::Parked::default(); 1 << 16]);
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let mut unit_tables = UnitTables::new();
    let rules = Rules {
        classes: &data.classes,
        combat: &data.tables,
        techs: &data.techs,
        catalog: game::effects::Catalog {
            calamities: &data.calamities,
            sets: &data.sets,
            ..game::effects::Catalog::empty()
        },
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let tables = unit_tables.storage();
    let mut world =
        World::new(1, u8::try_from(players).unwrap(), map, rules, tables, &mut stats, path);
    world.set_behaviors(game::behavior::Behaviors { tables: data.scripts, stances: &data.stances });
    world.set_turrets(&data.turrets);
    let loaded =
        game::original::load(&mut world, &players_chunk, Some(&physics), Some(&settings)).unwrap();
    then(&mut world, loaded)
}

/// A world's unit table at full size, its hot records and its grid's chain heads.
/// The unit table a world borrows, with its hot records, grid heads and contact pool.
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

impl UnitTables {
    fn new() -> UnitTables {
        let units = vec![Unit::default(); UNITS_AT_FIRST as usize];
        let hot = vec![game::lookup::Hot::default(); units.len()];
        let contacts = vec![game::contacts::Node::default(); game::contacts::nodes(units.len())];
        UnitTables {
            units,
            hot,
            cells: vec![0; game::lookup::CHAIN_COUNT],
            contacts,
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

/// A new blank scenario's world (`scenario::blank`: `side` by `side` tiles of terrain 3, no
/// units) with the unit scripts, handed to `then`.
pub fn with_blank_world<T>(data: &Data, side: u32, then: &mut dyn FnMut(&mut World<'_>) -> T) -> T {
    let mut scratch = vec![0u8; scenario::blank::scratch_bytes(side, side).unwrap() as usize];
    let mut file = vec![0u8; scratch.len() * 2];
    let length =
        scenario::blank::scenario(b"New", ((side, side), 3, 1), &|_, _| 0, &mut scratch, &mut file)
            .unwrap();
    file.truncate(length as usize);
    let (map_chunk, _) = unpacked(&file, scenario::ChunkKind::Map);
    let (players_chunk, _) = unpacked(&file, scenario::ChunkKind::Players);
    let source = scenario::map::Map::parse(&map_chunk).unwrap();
    let players = u32::try_from(PLAYER_COUNT_MAX).unwrap();
    let side = source.side_a + source.side_b;
    let (tiles, vertices, visibility) = counts(side, players);
    let (mut tile_storage, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage =
        Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, &data.terrain_classes, players, storage).unwrap();
    let grid = (side * side) as usize;
    let (mut stamp, mut cost, mut parent, mut state) =
        (vec![0; grid], vec![0; grid], vec![0; grid], vec![0; grid]);
    let (mut heap, mut parked) =
        (vec![(0, 0, 0); 1 << 16], vec![rts_engine::path::Parked::default(); 1 << 16]);
    let path = rts_engine::path::Storage {
        stamp: &mut stamp,
        cost: &mut cost,
        parent: &mut parent,
        state: &mut state,
        heap: &mut heap,
        parked: &mut parked,
    };
    let mut unit_tables = UnitTables::new();
    let rules = Rules {
        classes: &data.classes,
        combat: &data.tables,
        techs: &data.techs,
        catalog: game::effects::Catalog {
            calamities: &data.calamities,
            sets: &data.sets,
            ..game::effects::Catalog::empty()
        },
    };
    let mut stats = vec![Class::default(); PLAYER_COUNT_MAX * data.classes.len()];
    let tables = unit_tables.storage();
    let mut world =
        World::new(1, u8::try_from(players).unwrap(), map, rules, tables, &mut stats, path);
    world.set_behaviors(game::behavior::Behaviors { tables: data.scripts, stances: &data.stances });
    world.set_turrets(&data.turrets);
    game::original::load(&mut world, &players_chunk, None, None).unwrap();
    then(&mut world)
}
