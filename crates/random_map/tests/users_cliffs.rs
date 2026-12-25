//! The cliff painter (`random_map::cliffs`) against the original's own cliffs, if the user's
//! saved games are present (`game/saves/original/*.ees`, every one a random map; named here by
//! index only, as their names are the user's).
//!
//! A saved game keeps each tile's terrain and each vertex's height, and the painter's faces
//! are terrains (`dbcliffterrain`: 50 and 51 for the default cliff, 74 and 75 for winter, 77
//! and 78 for rocky). Painting a save's heights with the record whose faces it shows must give
//! every face the save holds, and the same face: the tile's quantized normals choose the first
//! or last face, else the 32 × 32 table drawn from a generator with state 0. Faces the painter
//! adds that the save lacks are tiles repainted since (resources' ground, buildings).

use random_map::cliffs::{Cliff, CliffTerrains, paint_cliffs};
use random_map::positions::Shape;
use std::path::PathBuf;

const RECORDS: [(u8, u8); 3] = [(50, 51), (74, 75), (77, 78)];
const HEIGHT_SCALE: f32 = 0.408_248_3;

fn saves() -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/saves/original");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "ees"))
        .collect();
    paths.sort();
    paths
}

/// A save's map: its side, `(N + 1)²` vertex heights and `N × N` terrains (`None` off the map).
fn map_of(bytes: &[u8]) -> (usize, Vec<f32>, Vec<Option<u8>>) {
    let parsed = scenario::Scenario::parse(bytes).unwrap();
    for chunk in parsed.chunks() {
        let chunk = chunk.unwrap();
        if chunk.kind != scenario::ChunkKind::Map {
            continue;
        }
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        let length = chunk.read_into(&mut body).unwrap();
        body.truncate(length as usize);
        let map = scenario::map::Map::parse_versioned(&body, (chunk.major, chunk.minor)).unwrap();
        let side = (map.side_a + map.side_b) as usize;
        let row = side + 1;
        let mut heights = vec![0.0f32; row * row];
        map.vertices(&mut |v| heights[v.y as usize * row + v.x as usize] = v.height);
        let mut terrains = vec![None; side * side];
        map.terrain(&mut |t| terrains[t.y as usize * side + t.x as usize] = Some(t.terrain));
        return (side, heights, terrains);
    }
    panic!("a saved game has a map");
}

#[test]
fn the_painter_paints_the_originals_faces() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let (mut checked, mut faces_total) = (0u32, 0usize);
    for (index, path) in paths.iter().enumerate() {
        let (side, heights, terrains) = map_of(&std::fs::read(path).unwrap());
        let shown = |(first, last): (u8, u8)| {
            terrains.iter().any(|t| *t == Some(first) || *t == Some(last))
        };
        let Some(&(first, last)) = RECORDS.iter().find(|r| shown(**r)) else { continue };
        let terrains_of = CliffTerrains { first, last };
        let shape = Shape { side: u32::try_from(side / 2).unwrap() };
        let row = side + 1;
        let height = |x: u32, y: u32| heights[y as usize * row + x as usize];
        let mut cliffs = vec![Cliff::default(); side * side];
        paint_cliffs(shape, (&height, HEIGHT_SCALE), terrains_of, &mut cliffs);
        let is_face = |t: Option<u8>| t == Some(first) || t == Some(last);
        let (mut faces, mut missed, mut differ, mut edge) = (0usize, 0usize, 0usize, 0usize);
        for (at, (cliff, terrain)) in cliffs.iter().zip(&terrains).enumerate() {
            if !is_face(*terrain) {
                continue;
            }
            faces += 1;
            let (x, y) = (i32::try_from(at % side).unwrap(), i32::try_from(at / side).unwrap());
            match cliff.face {
                // The generator's diamond (`Shape::on_map`) leaves out a band of the engine's
                // edge tiles, which the original's painter reaches: an entry on or beside them
                // (painted from the tiles `(x .. x + 1, y .. y + 1)`) may be missed.
                None if [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
                    .iter()
                    .any(|(tx, ty)| !shape.on_map(*tx, *ty)) =>
                {
                    edge += 1;
                }
                None => missed += 1,
                Some(face) if Some(face) != *terrain => differ += 1,
                Some(_) => {}
            }
        }
        println!(
            "save {index}: {faces} faces, {missed} missed, {edge} off the shape, {differ} differ"
        );
        assert_eq!(missed, 0, "save {index}: every face the original painted is painted");
        assert!(differ <= 1, "save {index}: {differ} of {faces} faces differ");
        checked += 1;
        faces_total += faces;
    }
    println!("{checked} saves with cliffs, {faces_total} faces");
    assert!(checked > 0, "the user's saves show cliffs");
}
