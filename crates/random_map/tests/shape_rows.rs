//! The generator's shape against the engine's rows, as the scenario crate reads them from a map
//! chunk (`FUN_005182e2` for the tiles, `GETerrainMesh::CreateFlatMesh` for the vertices): for
//! every random-map size, `Shape::on_map` holds exactly the tiles a map chunk holds, and
//! `Shape::allowed` exactly its vertices (`EERandomMap::CreateValidMap` marks those).

#![allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, reason = "small test grids")]

use random_map::positions::{SIDES, Shape};

#[test]
fn the_shape_is_the_engines_rows() {
    for size in 0..u8::try_from(SIDES.len()).unwrap() {
        let shape = Shape::new(size);
        let side = shape.side;
        let mut chunk = vec![0u8; 8 << 20];
        let length = scenario::blank::map_chunk((side, side), 1, 7, &|_, _| 0, &mut chunk).unwrap();
        let map = scenario::map::Map::parse(&chunk[..length as usize]).unwrap();
        let n = shape.grid() as usize;
        let mut tiles = vec![false; n * n];
        map.tiles(&mut |t| tiles[t.y as usize * n + t.x as usize] = true);
        let mut vertices = vec![false; (n + 1) * (n + 1)];
        map.vertices(&mut |v| vertices[v.y as usize * (n + 1) + v.x as usize] = true);
        for y in -2..=n as i32 + 2 {
            for x in -2..=n as i32 + 2 {
                let inside = |limit: i32| (0..limit).contains(&x) && (0..limit).contains(&y);
                let tile = inside(n as i32) && tiles[y as usize * n + x as usize];
                let vertex = inside(n as i32 + 1) && vertices[y as usize * (n + 1) + x as usize];
                assert_eq!(shape.on_map(x, y), tile, "size {size}: tile ({x}, {y})");
                assert_eq!(shape.allowed(x, y), vertex, "size {size}: vertex ({x}, {y})");
            }
        }
        let count = tiles.iter().filter(|t| **t).count() as u32;
        // `FUN_00513ae5`: N² − 2(round(0.5·(H − 1)·H) + round(0.5·(W − 1)·W)).
        assert_eq!(count, shape.grid() * shape.grid() - 2 * (side * (side - 1)), "size {size}");
    }
}
