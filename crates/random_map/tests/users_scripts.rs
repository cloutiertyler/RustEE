//! Reads every shipped random map script into settings, if the user's install is present, as
//! each map type, size, player count and starting epoch would: every statement names a
//! registered keyword, every draw is made, and the core attributes are set.

use random_map::flat::{Flat, grow_flat, plan_flat};
use random_map::heights::{Maps, Terrain, generate, working_side};
use random_map::land::{FRONTIER_MAPS, Growth, Owners, grow, plan};
use random_map::positions::{Shape, starts};
use random_map::resources::{NeutralOrder, OBJECTS_MAX, Object, Placement, Rules, place};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Generators, Resolved, Settings, read};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SCRIPTS: &str = "game/installed/Empire Earth/Data/Random Map Scripts";

/// Every `.rmv` under the scripts directory, keyed as includes name them: relative, with
/// backslashes and no extension.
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
                let key = relative.to_str().unwrap().replace('/', "\\").into_bytes();
                files.insert(key, std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// Places the starts for one reading: every player and neutral centre on the map. Returns
/// whether every two players start at least 6 tiles apart, as the playability check requires.
fn starts_apart(
    settings: &Settings<'_, '_>,
    inputs: Inputs,
    floats: &mut random_map::random::Random,
) -> bool {
    let shape = Shape::new(inputs.size);
    let teams: Vec<u8> = (0..inputs.player_count).collect();
    let start_box = random_map::catalog::StartBox::new(settings, &random_map::catalog::plain());
    let starts = starts(settings, shape, &teams, start_box, floats).unwrap();
    for point in starts.players().iter().chain(starts.neutrals()) {
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = (point.x as i32, point.y as i32);
        assert!(shape.on_map(x, y), "{inputs:?}: {point:?} off the map");
    }
    land(settings, &starts, shape, floats);
    let players = starts.players();
    (0..players.len()).all(|i| {
        (i + 1..players.len()).all(|j| {
            let (dx, dy) = (players[i].x - players[j].x, players[i].y - players[j].y);
            dx * dx + dy * dy >= 36.0
        })
    })
}

/// Grows flat areas and heights twice from the same state: heights in [0, 1], flat cells at the
/// flat elevation, and the same seed giving the same heights.
fn relief(
    settings: &Settings<'_, '_>,
    starts: &random_map::positions::Starts,
    (owners, taken): (&Owners<'_>, &[u32]),
    generators: &mut Generators,
) {
    let grid = owners.shape.cells() as usize;
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    let mut flats = vec![Flat::NONE; records];
    plan_flat(settings, starts, owners.allowed(), &mut flats).unwrap();
    let terrain = Terrain::new(settings).unwrap();
    let side = working_side(owners.shape.grid());
    let run = |generators: &mut Generators| {
        let mut flat = vec![0u8; grid * grid];
        let mut frontier = vec![(0i32, 0i32); grid * grid];
        let start_box = random_map::catalog::StartBox::default();
        grow_flat(owners, &mut flat, (starts, start_box), &flats, generators, &mut frontier)
            .unwrap();
        let mut heights = vec![0.0f32; (side * side) as usize];
        generate(
            &mut heights,
            side,
            &Maps { land: owners, flat: &flat },
            &terrain,
            3,
            &mut generators.floats,
        );
        (flat, heights)
    };
    let (mut copy, before) = (*generators, *generators);
    let (flat, heights) = run(generators);
    assert_eq!(run(&mut copy).1, heights, "one seed, one map");
    // A script may put its land threshold below the lowest elevation (a map with no water), so
    // coastal values can sit a little under 0.
    let low = terrain.threshold.min(0.0) - terrain.step;
    let bad = heights.iter().find(|h| !h.is_finite() || **h < low || **h > 1.0);
    assert!(bad.is_none(), "heights out of range: {bad:?} with {terrain:?}");
    for (index, is_flat) in flat.iter().enumerate() {
        let (x, y) = (index % grid, index / grid);
        if *is_flat != 0 && x % 2 == 1 && y % 2 == 1 {
            assert_eq!(
                heights[y * side as usize + x],
                terrain.flat,
                "flat cells sit at the flat elevation"
            );
        }
    }
    assert_ne!(*generators, before, "relief draws");
    let rules = Rules::new(settings, &terrain);
    let mut occupied = vec![false; grid * grid];
    let mut objects = vec![Object::default(); OBJECTS_MAX];
    let mut animals = vec![random_map::resources::Animal::default(); 1024];
    let mut listed = vec![random_map::placing::Listed::default(); random_map::placing::LISTED_MAX];
    let mut placement = Placement {
        land: owners,
        taken,
        seeds: &random_map::land::Seeds::NONE,
        heights: &heights,
        working: side,
        terrain,
        starts,
        occupied: &mut occupied,
        objects: &mut objects,
        count: 0,
        neutral_order: NeutralOrder::default(),
        animals: &mut animals,
        animal_count: 0,
        listed: &mut listed,
        listed_count: 0,
        overflowed: false,
    };
    let mut scratch = vec![(0i32, 0i32); grid * grid];
    place(&mut placement, &rules, settings, generators, &mut scratch);
    let placed = placement.count;
    assert!(placed > 0, "every map has resources");
    assert!(objects[..placed].iter().all(|o| owners.shape.on_map(o.x, o.y)));
}

/// Grows the land: each player's start is its own land, and the land stays within the budget.
fn land(
    settings: &Settings<'_, '_>,
    starts: &random_map::positions::Starts,
    shape: Shape,
    floats: &mut random_map::random::Random,
) {
    let grid = shape.cells() as usize;
    let mut cells = vec![0u16; grid * grid];
    let mut owners = Owners { shape, cells: &mut cells };
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    let mut growths = vec![Growth { cells: 0, clumps: 1, chaos: 0.0 }; records];
    let budget = plan(settings, starts, owners.allowed(), &mut growths).unwrap();
    let mut generators =
        Generators { floats: *floats, integers: random_map::random::Random::new(7) };
    let mut frontiers = vec![(0i32, 0i32); FRONTIER_MAPS * grid * grid];
    let mut taken = vec![0u32; owners.cells.len()];
    grow((&mut owners, &mut taken), starts, &growths, budget, &mut generators, &mut frontiers)
        .unwrap();
    *floats = generators.floats;
    if shape.side <= 75 {
        relief(settings, starts, (&owners, &taken), &mut generators);
    }
    for (index, point) in starts.players().iter().enumerate() {
        #[allow(clippy::cast_possible_truncation)]
        let owner = owners.owner(point.x.round() as i32, point.y.round() as i32);
        assert_eq!(owner, Some(u16::try_from(index + 1).unwrap()), "a player starts on its land");
    }
    let owned = cells.iter().filter(|c| **c != 0).count() as u64;
    // Each player's first clump also stamps its start box, 2 × 2 cells for the empty box.
    let stamped = 4 * starts.players as u64;
    let planned: u64 = growths.iter().map(|g| u64::from(g.cells.max(1))).sum::<u64>() + stamped;
    assert!(owned <= planned, "{owned} > {planned}");
}

/// The shipped scripts, or none when the user's install is absent.
fn shipped() -> Option<BTreeMap<Vec<u8>, Vec<u8>>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCRIPTS);
    if !root.exists() {
        eprintln!("no random map scripts; skipping");
        return None;
    }
    Some(scripts(&root))
}

/// The seven map types, as the keys of the top-level scripts, in order.
fn map_types(files: &BTreeMap<Vec<u8>, Vec<u8>>) -> Vec<&Vec<u8>> {
    let types: Vec<&Vec<u8>> = files.keys().filter(|k| !k.contains(&b'\\')).collect();
    assert_eq!(types.len(), 7, "seven map types");
    types
}

#[test]
fn there_are_seven_map_types() {
    let Some(files) = shipped() else { return };
    map_types(&files);
}

/// Reads one map type at one size, as every player count and starting epoch would (see the
/// top of this file). The whole check is the product of the seven types and six sizes, one
/// test for each pair, so a test runner that runs tests side by side can run them together.
fn script_reads(type_index: usize, size: u8) {
    assert!(type_index < 7, "seven map types");
    assert!(size < 6, "six map sizes");
    let Some(files) = shipped() else { return };
    let types = map_types(&files);
    let name = types[type_index];
    let (mut readings, mut drawn, mut entries_max, mut spread) = (0u32, 0u32, 0usize, 0u32);
    for player_count in 2..=8u8 {
        for epoch in [0u8, 1, 5, 8, 10, 13] {
            let inputs = Inputs { player_count, size, epoch };
            let seed = u32::from(size) * 1000 + u32::from(player_count);
            let mut defines = vec![Define::default(); 4096];
            let mut storage =
                vec![Entry { keyword: 0, values: [Resolved::Number(0.0); 16], count: 0 }; 1024];
            let mut settings = Settings::new(&mut storage);
            let mut include = |path: &[u8]| {
                let key = files.keys().find(|k| k.eq_ignore_ascii_case(path))?;
                Some(files[key].as_slice())
            };
            let after = read(&files[name], &mut include, inputs, seed, &mut defines, &mut settings)
                .unwrap_or_else(|e| panic!("{} {inputs:?}: {e:?}", String::from_utf8_lossy(name)));
            assert_eq!(settings.value("UseMapGenerator"), Some(Resolved::Name(b"Default")));
            let land = settings.number("PercentLand").expect("every type sets its land");
            assert!((0.0..=1.0).contains(&land), "{land}");
            let players = settings.number("PlayerOuterRadius").unwrap();
            assert!(players >= settings.number("PlayerInnerRadius").unwrap());
            let mut floats = after.floats;
            let apart = starts_apart(&settings, inputs, &mut floats);
            spread += u32::from(apart);
            drawn += u32::from(after != Generators::new(seed));
            entries_max = entries_max.max(settings.entries().len());
            readings += 1;
        }
    }
    assert_eq!(readings, 7 * 6);
    eprintln!(
        "{readings} readings, {drawn} drew, at most {entries_max} statements, {spread} with players 6 apart"
    );
    assert!(drawn > readings / 2, "most readings draw");
}

macro_rules! script_tests {
    ($($name:ident $type_index:literal $size:literal)*) => {
        $( #[test] fn $name() { script_reads($type_index, $size); } )*
    };
}

script_tests! {
    every_shipped_script_reads_0_0 0 0
    every_shipped_script_reads_0_1 0 1
    every_shipped_script_reads_0_2 0 2
    every_shipped_script_reads_0_3 0 3
    every_shipped_script_reads_0_4 0 4
    every_shipped_script_reads_0_5 0 5
    every_shipped_script_reads_1_0 1 0
    every_shipped_script_reads_1_1 1 1
    every_shipped_script_reads_1_2 1 2
    every_shipped_script_reads_1_3 1 3
    every_shipped_script_reads_1_4 1 4
    every_shipped_script_reads_1_5 1 5
    every_shipped_script_reads_2_0 2 0
    every_shipped_script_reads_2_1 2 1
    every_shipped_script_reads_2_2 2 2
    every_shipped_script_reads_2_3 2 3
    every_shipped_script_reads_2_4 2 4
    every_shipped_script_reads_2_5 2 5
    every_shipped_script_reads_3_0 3 0
    every_shipped_script_reads_3_1 3 1
    every_shipped_script_reads_3_2 3 2
    every_shipped_script_reads_3_3 3 3
    every_shipped_script_reads_3_4 3 4
    every_shipped_script_reads_3_5 3 5
    every_shipped_script_reads_4_0 4 0
    every_shipped_script_reads_4_1 4 1
    every_shipped_script_reads_4_2 4 2
    every_shipped_script_reads_4_3 4 3
    every_shipped_script_reads_4_4 4 4
    every_shipped_script_reads_4_5 4 5
    every_shipped_script_reads_5_0 5 0
    every_shipped_script_reads_5_1 5 1
    every_shipped_script_reads_5_2 5 2
    every_shipped_script_reads_5_3 5 3
    every_shipped_script_reads_5_4 5 4
    every_shipped_script_reads_5_5 5 5
    every_shipped_script_reads_6_0 6 0
    every_shipped_script_reads_6_1 6 1
    every_shipped_script_reads_6_2 6 2
    every_shipped_script_reads_6_3 6 3
    every_shipped_script_reads_6_4 6 4
    every_shipped_script_reads_6_5 6 5
}
