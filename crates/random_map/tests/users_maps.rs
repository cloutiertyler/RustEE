//! Generates whole maps from every shipped script, if the user's install is present, with the
//! original's retries: every map type at every size from tiny to gigantic and every player count
//! from 2 to 16 (tiny to medium and 2 to 8 players in a debug build, for time). Every generation
//! finishes within 11 attempts without error, the same seed gives the same map, playable maps
//! are painted and carry ambient objects, and most maps are playable.

use random_map::paint::{Ambient, Placed};
use random_map::pipeline::{Ambients, Buffers, Generated, generate_map_with_ambients, sizes};
use random_map::resources::{OBJECTS_MAX, Object};
use random_map::script::{Define, Inputs};
use random_map::settings::{Entry, Resolved};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SCRIPTS: &str = "game/installed/Empire Earth/Data/Random Map Scripts";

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

/// Every terrain offers three ambient objects at 5%: the terrain table is the user's database,
/// which this test does not read.
fn ambient(_: &[u8]) -> Option<Ambient> {
    Some(Ambient { chance_percent: 5, objects: 3, terrain: 0 })
}

/// One generation's outcome: playable, attempts, objects, and a checksum of the heights, the
/// objects and the ambient objects.
fn generate(
    files: &BTreeMap<Vec<u8>, Vec<u8>>,
    name: &[u8],
    inputs: Inputs,
    seed: u32,
) -> (bool, u32, usize, u64) {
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
    let mut ambients = vec![Placed::default(); cells];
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
    let mut offers = Ambients { offer: &ambient, placed: &mut ambients };
    let mut include = |path: &[u8]| {
        files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)).map(|(_, v)| v.as_slice())
    };
    let script = &files[name];
    let map = match generate_map_with_ambients(
        script,
        &mut include,
        inputs,
        seed,
        &mut buffers,
        &mut offers,
    ) {
        Ok(map) => map,
        Err(e) => panic!("{}: {inputs:?}: {e:?}", String::from_utf8_lossy(name)),
    };
    let label = String::from_utf8_lossy(name);
    check_painting(&label, &map, &paint, &ambients[..map.ambients]);
    let fold = |h: u64, v: u64| (h ^ v).wrapping_mul(0x100_0000_01b3);
    let digest =
        heights.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| fold(h, u64::from(v.to_bits())));
    let digest = objects[..map.objects]
        .iter()
        .fold(digest, |h, o| fold(h, (o.x as u64) << 32 | (o.y as u64) << 8 | u64::from(o.kind)));
    let digest = ambients[..map.ambients]
        .iter()
        .fold(digest, |h, a| fold(h, (a.x as u64) << 32 | (a.y as u64) << 8 | u64::from(a.pick)));
    (map.playable, map.attempts, map.objects, digest)
}

/// Painting (5.10): nearly every tile of a playable map takes a terrain, the regions make more
/// than one, and ambient objects stand on painted, distinct tiles. A failed attempt stops
/// before painting, so it has no paint, objects or ambient objects.
fn check_painting(label: &str, map: &Generated, paint: &[Option<&[u8]>], ambients: &[Placed]) {
    let grid = (map.shape.grid() * map.shape.grid()) as usize;
    let painted: Vec<&[u8]> = paint[..grid].iter().flatten().copied().collect();
    if map.playable {
        assert!(painted.len() * 10 >= grid * 9, "{label}: {} of {grid} painted", painted.len());
        let mut kinds = painted.clone();
        kinds.sort_unstable();
        kinds.dedup();
        assert!(kinds.len() >= 2, "{label}: more than one terrain");
        assert!(!ambients.is_empty(), "{label}: ambient objects at 5%");
    } else {
        assert!(painted.is_empty() && map.objects == 0 && ambients.is_empty(), "{label}: stopped");
    }
    let side = map.shape.grid();
    let mut tiles: Vec<(i32, i32)> = ambients.iter().map(|a| (a.x, a.y)).collect();
    assert!(ambients.iter().all(|a| a.pick < 3), "{label}: picks in the list");
    assert!(tiles.iter().all(|(x, y)| paint[(*y as u32 * side + *x as u32) as usize].is_some()));
    tiles.sort_unstable();
    tiles.dedup();
    assert_eq!(tiles.len(), ambients.len(), "{label}: one ambient object per tile");
}

#[test]
fn shipped_maps_generate_with_retries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCRIPTS);
    if !root.exists() {
        eprintln!("no random map scripts; skipping");
        return;
    }
    let files = scripts(&root);
    let types: Vec<Vec<u8>> = files.keys().filter(|k| !k.contains(&b'\\')).cloned().collect();
    let (sizes, players) =
        if cfg!(debug_assertions) { (0..3u8, 2..=8u8) } else { (0..6u8, 2..=16u8) };
    let (mut maps, mut playable, mut retried) = (0u32, 0u32, 0u32);
    for name in &types {
        for size in sizes.clone() {
            for player_count in players.clone() {
                let inputs = Inputs { player_count, size, epoch: 1 };
                let seed = 1000 * u32::from(size) + u32::from(player_count);
                let first = generate(&files, name, inputs, seed);
                assert!((1..=11).contains(&first.1));
                if player_count == 4 {
                    assert_eq!(generate(&files, name, inputs, seed), first, "one seed, one map");
                }
                (maps, playable, retried) =
                    (maps + 1, playable + u32::from(first.0), retried + u32::from(first.1 > 1));
            }
        }
    }
    eprintln!("{maps} maps, {playable} playable, {retried} needed retries");
    assert!(playable * 10 >= maps * 8, "most maps are playable");
}

/// The largest maps with the fewest and the most players of a lobby: no list of fixed size fills
/// up, which would refuse the map. A Huge map for two gives each player so much land that its
/// growing edge passes 4096 cells, where the port once dropped the rest.
#[test]
fn the_largest_maps_fill_no_list() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(SCRIPTS);
    if !root.exists() {
        eprintln!("no random map scripts; skipping");
        return;
    }
    let files = scripts(&root);
    let types: Vec<Vec<u8>> = files.keys().filter(|k| !k.contains(&b'\\')).cloned().collect();
    let mut maps = 0u32;
    for name in &types {
        for (size, player_count) in [(4, 2), (4, 8), (5, 2), (5, 8)] {
            let inputs = Inputs { player_count, size, epoch: 1 };
            let (_, attempts, ..) = generate(&files, name, inputs, 90 + u32::from(size));
            assert!((1..=11).contains(&attempts));
            maps += 1;
        }
    }
    assert!(maps >= 4, "the folder holds map types");
}
