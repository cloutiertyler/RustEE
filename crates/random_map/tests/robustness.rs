//! Malformed random map scripts: seeded noise, mutants and cut copies of the user's real `.rmv`
//! scripts (the install's `Random Map Scripts`, skipped when absent) and of a small script of
//! ours, read into settings and then run through the whole generator on a tiny map. A damaged
//! script may be refused or may make an odd map (every number in it is the script's to choose),
//! but the reader and the stages must never panic or run without bound.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use random_map::pipeline::{Buffers, generate_map, sizes};
use random_map::resources::{OBJECTS_MAX, Object};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Resolved, Settings};
use std::{collections::BTreeMap, fs, path::PathBuf};

const READ_SEEDS: u32 = 30000;
const GENERATE_SEEDS: u32 = 4000;

const SMALL: &[u8] = b"ConvergentSampleSize 10\nConvergentThreshold 0.01\nMaxLoopCount 40\n\
PlayerInnerRadius 0.6\nPlayerOuterRadius 0.8\nNeutralInnerRadius 0.1\nNeutralOuterRadius 0.3\n\
NumOuterNeutrals 0\nNumInnerNeutrals 0\nMinimumStartPositionToMapEdge 2\nWaterBorder 0\n\
#define (HALF, 0.5)\n#if PERCENT(50)\nPercentLand 0.85\n#else\nPercentLand 0.6\n#endif\n\
#include \"Common\\Nothing\"\nPlayerLandClumps 1\nPlayerLandChaos 0.2\n\
PlayerPercentFlat 0.05\nMaxIntElevation 10\nMinIntElevation -5\nInitialElevation 2\n\
DeclareRandomMapTerrain (kGround, Dirt)\nTerrainRegion (0, 100, kGround)\n\
PlaceUnit (Hall, -0.5, -0.5)\nPlaceWorldUnitInRing (Mine, 6, 8)\nDefineHerd (kGoats, Goat, 4, 9, 11)\n";

fn scripts() -> BTreeMap<Vec<u8>, Vec<u8>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../game/installed/Empire Earth/Data/Random Map Scripts");
    let mut files = BTreeMap::new();
    let mut pending = vec![root.clone()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("rmv")) {
                let relative = path.strip_prefix(&root).unwrap().with_extension("");
                let key = relative.to_str().unwrap().replace('/', "\\").into_bytes();
                files.insert(key, fs::read(&path).unwrap());
            }
        }
    }
    files
}

fn corpus(files: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<Vec<u8>> {
    let mut corpus: Vec<Vec<u8>> = files.values().cloned().collect();
    corpus.push(SMALL.to_vec());
    corpus
}

/// Reads `script` into settings with every input the game offers, and looks values up.
fn read_settings(script: &[u8], other: &[u8], files: &BTreeMap<Vec<u8>, Vec<u8>>, looping: bool) {
    let mut include = |path: &[u8]| {
        if looping {
            return Some(script);
        }
        let found = files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path));
        found.map(|(_, v)| v.as_slice()).or(Some(other))
    };
    for (player_count, size, epoch) in [(2u8, 0u8, 0u8), (8, 5, 13), (1, 3, 7)] {
        let inputs = Inputs { player_count, size, epoch };
        let mut defines = vec![Define::default(); 64];
        let mut entries =
            vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 256];
        let mut settings = Settings::new(&mut entries);
        let result = random_map::settings::read(
            script,
            &mut include,
            inputs,
            u32::from(player_count) * 977,
            &mut defines,
            &mut settings,
        );
        if result.is_ok() {
            let _ = settings.number("PercentLand");
            let _ = settings.value("MapCharacteristics");
            let _ = settings.all("PlaceUnit").count();
            let _ = random_map::settings::map_characteristics(settings.entries());
        }
    }
}

#[test]
fn damaged_scripts_never_panic_the_reader() {
    let files = scripts();
    if files.is_empty() {
        eprintln!("no Random Map Scripts; fuzzing our own script only");
    }
    let corpus = corpus(&files);
    fuzz::cases("script", READ_SEEDS, &corpus, |bytes| {
        let other = fuzz::case(u32::try_from(bytes.len()).unwrap(), &corpus);
        read_settings(bytes, &other, &files, false);
    });
    // An include that names its own includer is cut off by the depth limit.
    fuzz::cases("include loop", 400, &corpus, |bytes| read_settings(bytes, bytes, &files, true));
}

/// Everything one generation writes, on a tiny map.
fn generate_tiny(script: &[u8], other: &[u8], files: &BTreeMap<Vec<u8>, Vec<u8>>, seed: u32) {
    let (cells, working) = sizes(0);
    let mut defines = vec![Define::default(); 256];
    let mut entries =
        vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 256];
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
        let found = files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path));
        found.map(|(_, v)| v.as_slice()).or(Some(other))
    };
    let inputs = Inputs { player_count: 2 + u8::try_from(seed % 3).unwrap(), size: 0, epoch: 1 };
    let _ = generate_map(script, &mut include, inputs, seed, &mut buffers);
}

#[test]
fn damaged_scripts_never_panic_the_generator() {
    let files = scripts();
    let corpus = corpus(&files);
    let seed = std::cell::Cell::new(0u32);
    fuzz::cases("generate", GENERATE_SEEDS, &corpus, |bytes| {
        seed.set(seed.get() + 1);
        let other = fuzz::case(u32::try_from(bytes.len()).unwrap(), &corpus);
        generate_tiny(bytes, &other, &files, seed.get());
    });
}
