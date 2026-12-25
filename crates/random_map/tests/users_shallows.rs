//! The shallows of the port's island maps against the original's, if the user's scripts are
//! present. Each map is generated, its heights put into the mesh as `cargo randommap` does, and
//! each tile classed by the depth rule (`EETile::virtual_5`: deep water, shallow water or land).
//! Water tiles are then counted by their distance from land, in tiles with diagonals.
//!
//! The original's numbers come from the user's own saved games (`game/saves/original`), of
//! which two are six-player Huge maps with a dozen islands of about 1,700 tiles each, Small
//! Islands by their land and island counts (the files record no map type); only the numbers are
//! kept here. On both, about one water tile in six beside land is shallow, a handful one tile
//! further out are, and none further. The port's Small Islands at that size and player count
//! must show the same band, and a seed must give the same map twice.

use random_map::pipeline::{Buffers, Generated, generate_map, sizes};
use random_map::resources::{OBJECTS_MAX, Object};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Resolved};
use rts_engine::map::{
    Map, Storage, TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER, Tile, counts,
};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

const SCRIPTS: &str = "game/installed/Empire Earth/Data/Random Map Scripts";

/// The original's water by distance from land (1 to 3 tiles): `(shallow, all water)`, on the
/// two island maps among the user's saves.
const ORIGINAL_BANDS: [[(u32, u32); 3]; 2] =
    [[(385, 2370), (10, 2368), (0, 2378)], [(343, 2130), (3, 2167), (0, 2198)]];
/// Their islands of 30 tiles or more.
const ORIGINAL_ISLANDS: [u32; 2] = [11, 12];

fn scripts(root: &Path) -> BTreeMap<Vec<u8>, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut pending = vec![PathBuf::from(root)];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rmv")) {
                let relative = path.strip_prefix(root).unwrap().with_extension("");
                files.insert(
                    relative.to_str().unwrap().replace('/', "\\").into_bytes(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}

/// A generated map's working heights and its tiles on the `N × N` grid, every tile land but
/// for the depth rule.
struct Generation {
    map: Generated,
    heights: Vec<f32>,
    side: usize,
    tiles: Vec<Tile>,
}

fn generate(
    files: &BTreeMap<Vec<u8>, Vec<u8>>,
    name: &str,
    inputs: Inputs,
    seed: u32,
) -> Generation {
    let (cells, working) = sizes(inputs.size);
    let mut defines = vec![Define::default(); 4096];
    let mut entries =
        vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 1024];
    let (mut owners, mut flat, mut occupied) =
        (vec![0u16; cells], vec![0u8; cells], vec![false; cells]);
    let mut frontiers = vec![(0i32, 0i32); random_map::land::FRONTIER_MAPS * cells];
    let mut taken = vec![0u32; cells];
    let mut scratch = vec![(0i32, 0i32); cells];
    let mut heights = vec![0.0f32; working];
    let (mut paint_fractal, mut paint) = (vec![0.0f32; working], vec![None; cells]);
    let mut objects = vec![Object::default(); OBJECTS_MAX];
    let mut units = vec![&[][..]; OBJECTS_MAX];
    let mut start_units =
        vec![random_map::units::StartUnit::default(); random_map::units::START_UNITS_MAX];
    let mut cliffs = vec![random_map::cliffs::Cliff::default(); cells];
    let mut buffers = Buffers {
        defines: &mut defines,
        entries: &mut entries,
        owners: &mut owners,
        taken: &mut taken,
        frontiers: &mut frontiers,
        flat: &mut flat,
        cells: &mut scratch,
        heights: &mut heights,
        occupied: &mut occupied,
        objects: &mut objects,
        units: &mut units,
        start_units: &mut start_units,
        paint_fractal: &mut paint_fractal,
        paint: &mut paint,
        cliffs: &mut cliffs,
    };
    let mut include = |path: &[u8]| {
        files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)).map(|(_, v)| v.as_slice())
    };
    let script = &files[name.as_bytes()];
    let map = generate_map(script, &mut include, inputs, seed, &mut buffers).unwrap();
    let side = map.shape.side;
    let (tile_count, vertices, visibility) = counts(side * 2, 2);
    let (mut tiles, mut mesh, mut counters) = (
        vec![Tile::default(); tile_count as usize],
        vec![0.0; vertices as usize],
        vec![0; visibility as usize],
    );
    let storage = Storage { tiles: &mut tiles, heights: &mut mesh, visibility: &mut counters };
    let mut height = |x: u32, y: u32| {
        random_map::heights::vertex_height(&heights, map.working, &map.terrain, x, y)
    };
    Map::generated(side, side, 2, &mut height, &mut |_, _| (0, 0), storage).unwrap();
    Generation { map, heights, side: (side * 2) as usize, tiles }
}

fn water(tile: &Tile) -> bool {
    tile.class == TILE_CLASS_DEEP_WATER || tile.class == TILE_CLASS_SHALLOW_WATER
}

/// The tiles next to tile `i` on the `n × n` grid (four or eight neighbours).
fn neighbours(n: usize, i: usize, diagonals: bool) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % n) as i64, (i / n) as i64);
    let steps: &[(i64, i64)] = if diagonals {
        &[(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)]
    } else {
        &[(-1, 0), (1, 0), (0, -1), (0, 1)]
    };
    steps.iter().filter_map(move |(dx, dy)| {
        let (a, b) = (x + dx, y + dy);
        let inside = (0..n as i64).contains(&a) && (0..n as i64).contains(&b);
        inside.then(|| usize::try_from(b * n as i64 + a).expect("inside the grid"))
    })
}

/// Water by distance from land, 1 to 3 tiles with diagonals: `(shallow, all water)`.
fn bands(generation: &Generation) -> [(u32, u32); 3] {
    let (n, tiles) = (generation.side, &generation.tiles);
    let mut distance = vec![u32::MAX; n * n];
    let mut queue: VecDeque<usize> =
        (0..n * n).filter(|i| tiles[*i].on_map && !water(&tiles[*i])).collect();
    queue.iter().for_each(|i| distance[*i] = 0);
    while let Some(i) = queue.pop_front() {
        for j in neighbours(n, i, true) {
            if tiles[j].on_map && distance[j] == u32::MAX {
                distance[j] = distance[i] + 1;
                queue.push_back(j);
            }
        }
    }
    let mut bands = [(0, 0); 3];
    for i in (0..n * n).filter(|i| tiles[*i].on_map && water(&tiles[*i])) {
        if let Some(band) = bands.get_mut((distance[i] as usize).wrapping_sub(1)) {
            band.0 += u32::from(tiles[i].class == TILE_CLASS_SHALLOW_WATER);
            band.1 += 1;
        }
    }
    bands
}

/// The islands of 30 tiles or more (land joined along edges).
fn islands(generation: &Generation) -> u32 {
    let (n, tiles) = (generation.side, &generation.tiles);
    let mut seen = vec![false; n * n];
    let mut count = 0;
    for start in 0..n * n {
        if !tiles[start].on_map || water(&tiles[start]) || seen[start] {
            continue;
        }
        let (mut stack, mut size) = (vec![start], 0u32);
        seen[start] = true;
        while let Some(i) = stack.pop() {
            size += 1;
            for j in neighbours(n, i, false) {
                if tiles[j].on_map && !water(&tiles[j]) && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        count += u32::from(size >= 30);
    }
    count
}

fn share((part, whole): (u32, u32)) -> f64 {
    assert!(whole > 0, "water at that distance");
    f64::from(part) / f64::from(whole)
}

#[test]
fn island_maps_have_the_originals_shallows_band() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCRIPTS);
    if !root.exists() {
        eprintln!("no random map scripts; skipping");
        return;
    }
    let files = scripts(&root);
    let original: Vec<f64> = ORIGINAL_BANDS.iter().map(|b| share(b[0])).collect();
    assert!(original.iter().all(|s| (0.15..0.17).contains(s)), "one in six: {original:?}");
    let original_second = ORIGINAL_BANDS.iter().map(|b| share(b[1])).fold(0.0, f64::max);
    assert!(original_second < 0.01, "a few one tile out");
    assert!(ORIGINAL_BANDS.iter().all(|b| b[2].0 == 0), "none further");
    let low = ORIGINAL_ISLANDS.iter().min().unwrap() - 2;
    let high = ORIGINAL_ISLANDS.iter().max().unwrap() + 2;
    let seeds: &[u32] = if cfg!(debug_assertions) { &[7] } else { &[7, 11, 12345] };
    for &seed in seeds {
        let inputs = Inputs { player_count: 6, size: 4, epoch: 1 };
        let generation = generate(&files, "Small Islands", inputs, seed);
        let (bands, islands) = (bands(&generation), islands(&generation));
        eprintln!("Small Islands, Huge, 6 players, seed {seed}: {bands:?}, {islands} islands");
        assert!(generation.map.playable, "seed {seed}: playable");
        assert!((low..=high).contains(&islands), "seed {seed}: {islands} islands");
        // Beside land, the original's one in six, give or take half.
        assert!((0.08..0.25).contains(&share(bands[0])), "seed {seed}: {bands:?}");
        // One tile further, a few in a hundred at most.
        assert!(share(bands[1]) < 0.02, "seed {seed}: {bands:?}");
        // Further out, none.
        assert_eq!(bands[2].0, 0, "seed {seed}: shallows out at sea");
    }
}

#[test]
fn island_maps_generate_the_same_twice() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCRIPTS);
    if !root.exists() {
        eprintln!("no random map scripts; skipping");
        return;
    }
    let files = scripts(&root);
    for (name, size, player_count) in [("Large Islands", 1u8, 3u8), ("Small Islands", 4, 6)] {
        let inputs = Inputs { player_count, size, epoch: 1 };
        let first = generate(&files, name, inputs, 7);
        let second = generate(&files, name, inputs, 7);
        assert_eq!(first.map, second.map, "{name}: the same stages");
        let bits = |g: &Generation| g.heights.iter().map(|h| h.to_bits()).collect::<Vec<u32>>();
        assert_eq!(bits(&first), bits(&second), "{name}: the same heights, bit for bit");
        assert_eq!(first.tiles, second.tiles, "{name}: the same tiles");
        let shallow = first.tiles.iter().filter(|t| t.class == TILE_CLASS_SHALLOW_WATER).count();
        assert!(shallow > 0, "{name}: an island map has shallows");
    }
}
