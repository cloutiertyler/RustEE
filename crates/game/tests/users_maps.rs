//! Loads every campaign map in the user's data (`game/campaigns` and `game/data/db`, both
//! git-ignored) into the simulation's world map, if present, and checks it: heights
//! interpolate exactly at every vertex, the depth rule makes deep water, a Citizen keeps to
//! land and a Galley to water, and loading a map twice hashes the same.

use db::generated::{dbobjects, dbterrain_terrain};
use rts_engine::map::{Map, Storage, TILE_CLASS_COUNT, TILE_CLASS_DEEP_WATER, Tile, counts};
use std::{fs, path::PathBuf};

const CITIZEN: u32 = 32;
const COPPER_GALLEY: u32 = 97;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

/// Each `dbterrain` position's tile class.
fn classes() -> Option<Vec<u8>> {
    let bytes = fs::read(root().join("data/db/dbterrain.dat")).ok()?;
    let mut classes = Vec::new();
    db::variable::frame("dbterrain.dat", &bytes, &mut |piece| {
        if piece.kind == "terrain" {
            let row = dbterrain_terrain::Row::new(piece.record).expect("a terrain block");
            classes.push(if row.slot() == -1 {
                0
            } else {
                u8::try_from(row.tile_class()).unwrap()
            });
        }
    })
    .expect("dbterrain frames");
    Some(classes)
}

/// The tile classes an object may enter, from its `dbobjects` flags (`EEUnitClass::EEUnitClass`).
fn passes(objects: &[u8], position: u32) -> [bool; TILE_CLASS_COUNT] {
    let table = db::Table::parse(objects, dbobjects::RECORD_BYTES).unwrap();
    let row = dbobjects::Row::new(table.record(position).unwrap()).unwrap();
    let grass = row.passes_tile_class_0_and_5();
    [
        grass,
        row.passes_tile_class_1(),
        row.passes_tile_class_2(),
        row.passes_tile_class_3(),
        row.passes_tile_class_4(),
        grass,
        row.passes_tile_class_6(),
        row.passes_tile_class_7(),
        row.passes_tile_class_8(),
        row.passes_tile_class_9(),
        row.passes_tile_class_10(),
        row.passes_tile_class_11(),
    ]
}

fn map_chunk(path: &PathBuf) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    let scenario = scenario::Scenario::parse(&bytes).unwrap();
    let chunk = scenario.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Map).unwrap();
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    body
}

/// Loads `body` into fresh storage and returns the map's hash, after `check` has looked at it.
fn load(body: &[u8], classes: &[u8], check: &mut dyn FnMut(&Map<'_>)) -> u64 {
    let source = scenario::map::Map::parse(body).unwrap();
    let (tiles, vertices, visibility) = counts(source.side_a + source.side_b, 2);
    let (mut tiles, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
    let map = Map::load(&source, classes, 2, storage).unwrap();
    check(&map);
    map.hash(0xcbf2_9ce4_8422_2325)
}

#[test]
fn every_campaign_map_loads_into_the_world() {
    let mut paths: Vec<PathBuf> = fs::read_dir(root().join("campaigns"))
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|c| fs::read_dir(c.path().join("scenarios")).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "scn"))
        .collect();
    paths.sort();
    let (Some(classes), Ok(objects)) = (classes(), fs::read(root().join("data/db/dbobjects.dat")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    let (citizen, galley) = (passes(&objects, CITIZEN), passes(&objects, COPPER_GALLEY));
    let (mut deep, mut land_for_citizen, mut water_for_galley) = (0u32, 0u32, 0u32);
    for path in &paths {
        let body = map_chunk(path);
        let first = load(&body, &classes, &mut |map| {
            let side = map.side();
            for y in 0..side {
                for x in 0..side {
                    let at_vertex = map.height_at(x as f32, y as f32).unwrap();
                    assert_eq!(at_vertex.to_bits(), map.vertex_height(x, y).unwrap().to_bits());
                    let Some(tile) = map.tile(x, y) else { continue };
                    let deep_water = tile.class == TILE_CLASS_DEEP_WATER;
                    deep += u32::from(deep_water);
                    // Nothing walks into deep water, and no ship sails onto grass.
                    assert!(!deep_water || !map.passable(x, y, &citizen));
                    assert!(tile.class != 0 || !map.passable(x, y, &galley));
                    land_for_citizen += u32::from(map.passable(x, y, &citizen));
                    water_for_galley += u32::from(map.passable(x, y, &galley));
                }
            }
        });
        assert_eq!(first, load(&body, &classes, &mut |_| {}), "{}", path.display());
    }
    eprintln!(
        "{} maps: {deep} deep water tiles, citizens can stand on {land_for_citizen}, galleys on {water_for_galley}",
        paths.len()
    );
    assert!(deep > 0 && land_for_citizen > 0 && water_for_galley > 0);
}

/// Every campaign map was saved by the original's editor, whose brush ran the cliff painter, so
/// the terrain each file holds is what the painter drew. Restoring a map as `EEMap::Restore`
/// does (cliff terrain back to the default, then the painter over the whole map) must give the
/// file's terrain back, tile for tile: the faces, their terrain choice by the corners' quantized
/// normals and the noise table. Faces are class 9, and painting twice changes nothing.
#[test]
fn restoring_a_campaign_map_repaints_its_cliffs() {
    let paths = campaign_maps();
    let table = fs::read(root().join("data/db/dbcliffterrain.dat"));
    let (Some(classes), Ok(table)) = (classes(), table) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let sets = game::cliffs::CliffSets::parse(&table).unwrap();
    let (mut faces, mut painted, mut differ, mut tiles) = (0u32, 0u32, 0u32, 0u32);
    for path in &paths {
        let body = map_chunk(path);
        let source = scenario::map::Map::parse(&body).unwrap();
        let mut file = Vec::new();
        source.terrain(&mut |cell| file.push((cell.x, cell.y, cell.terrain)));
        let (count, vertices, visibility) = counts(source.side_a + source.side_b, 2);
        let mut grid = vec![Tile::default(); count as usize];
        let mut heights = vec![0.0f32; vertices as usize];
        let mut counters = vec![0u16; visibility as usize];
        let storage =
            Storage { tiles: &mut grid, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::load(&source, &classes, 2, storage).unwrap();
        game::cliffs::restore(&mut map, &source, &classes, &sets);
        let once = map.hash(0);
        game::cliffs::restore(&mut map, &source, &classes, &sets);
        assert_eq!(once, map.hash(0), "{}: painting is idempotent", path.display());
        let mut wrong = Vec::new();
        for (x, y, terrain) in &file {
            let tile = map.tile(*x, *y).unwrap();
            tiles += 1;
            faces += u32::from(tile.class == 9);
            painted += u32::from(classes[usize::from(*terrain)] == 9);
            if tile.terrain != *terrain {
                differ += 1;
                wrong.push((*x, *y, *terrain, tile.terrain));
            }
        }
        if !wrong.is_empty() {
            let shown = &wrong[..wrong.len().min(6)];
            eprintln!("{}: {} tiles differ, e.g. {shown:?}", path.display(), wrong.len());
        }
    }
    eprintln!(
        "{} maps, {tiles} tiles: {faces} faces, {painted} painted as cliffs in the files",
        paths.len()
    );
    assert_eq!(differ, 0, "every tile's terrain as the original painted it");
    assert!(paths.is_empty() || (faces > 0 && painted >= faces), "faces lie on cliff terrain");
}

fn campaign_maps() -> Vec<PathBuf> {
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
