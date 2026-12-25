//! The generator's shape against the user's saved games, if present (`game/saves/original/*.ees`,
//! every one a random map; named here by index only, as their names are the user's): each
//! save's map holds exactly the tiles `Shape::on_map` gives and exactly the vertices
//! `Shape::allowed` gives, for its side. The engine builds both from the sides alone
//! (`FUN_005182e2`, `GETerrainMesh::CreateFlatMesh`), so a random map's diamond is the saved
//! one, edge lines included.

#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, reason = "small test grids")]

use random_map::positions::{SIDES, Shape};
use std::path::PathBuf;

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

#[test]
fn every_saved_map_is_the_generators_diamond() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    for (index, path) in paths.iter().enumerate() {
        let bytes = std::fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let chunk = parsed
            .chunks()
            .map(Result::unwrap)
            .find(|c| c.kind == scenario::ChunkKind::Map)
            .expect("a saved game has a map");
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        let length = chunk.read_into(&mut body).unwrap();
        body.truncate(length as usize);
        let map = scenario::map::Map::parse_versioned(&body, (chunk.major, chunk.minor)).unwrap();
        assert_eq!(map.side_a, map.side_b, "save {index}: random maps are square");
        assert!(SIDES.contains(&map.side_a), "save {index}: a random map's side");
        let shape = Shape { side: map.side_a };
        let n = shape.grid() as usize;
        let (mut tiles, mut vertices) = (vec![false; n * n], vec![false; (n + 1) * (n + 1)]);
        map.terrain(&mut |t| tiles[t.y as usize * n + t.x as usize] = true);
        map.vertices(&mut |v| vertices[v.y as usize * (n + 1) + v.x as usize] = true);
        for y in 0..=n {
            for x in 0..=n {
                let (xi, yi) = (x as i32, y as i32);
                let tile = x < n && y < n && tiles[y * n + x];
                assert_eq!(shape.on_map(xi, yi), tile, "save {index}: tile ({x}, {y})");
                assert_eq!(
                    shape.allowed(xi, yi),
                    vertices[y * (n + 1) + x],
                    "save {index}: ({x}, {y})"
                );
            }
        }
    }
    println!("{} saves: tiles and vertices as the shape gives them", paths.len());
}
