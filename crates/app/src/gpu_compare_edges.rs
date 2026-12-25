//! The map's edges (`view::skirt`, `notes/rendering.md` 10.2.1): the sky, the black ground past
//! the diamond and the terrain's straight border, through the GPU backends against software.

use crate::opengl::tests::{Gpu, both, device, difference, save_compared};
use render::raster::Vertex;
use rts_engine::map::{Map, Storage, Tile, counts};
use view::scene::{Camera, TIME_OF_DAY_START, VERTICES_MAX};

const SIZE: (u32, u32) = (320, 240);
const SKY: u32 = 0x00b1_e3fa;

/// Draws a flat 40 by 40 map from beside each edge and over a corner, in perspective and from
/// above, and holds `gpu` to software: black shows past the edge, and no sky along the frame's bottom row.
fn edges_agree(gpu: Gpu) {
    if device(gpu, 8, 8).is_none() {
        eprintln!("no {gpu:?}; skipping");
        return;
    }
    let (tiles, points, visibility) = counts(80, 1);
    let (mut tiles, mut heights, mut counters) = (
        vec![Tile::default(); tiles as usize],
        vec![0.0; points as usize],
        vec![0; visibility as usize],
    );
    let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
    let map = Map::flat(40, 40, 1, 0, storage).unwrap();
    assert_eq!(map.dimensions(), (40, 40), "the diamond whose edges the cameras look at");
    let cameras = [
        ("front", Camera::perspective((20.0, 60.0), 0.0, 1.0)),
        ("back", Camera::perspective((60.0, 20.0), 0.0, 1.0)),
        ("left", Camera::perspective((20.0, 20.0), 0.0, 1.0)),
        ("right", Camera::perspective((60.0, 60.0), 0.0, 1.0)),
        ("corner", Camera::perspective((40.0, 80.0), 0.0, 1.0)),
        ("near", Camera::perspective((60.0, 20.0), 0.0, 0.3)),
        ("top-down", Camera::top_down((60.0, 20.0, 0.0), 1.0)),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (name, camera) in cameras {
        let (software, drawn) = both(gpu, SIZE, &|list| {
            let mut vertices = vec![Vertex::default(); VERTICES_MAX.max(1 << 14)];
            let mut indices = vec![0u16; 1 << 17];
            list.clear(SKY, 1.0);
            view::sky::draw(&camera, map.dimensions(), TIME_OF_DAY_START, list);
            view::skirt::draw(&map, &camera, list, (&mut vertices, &mut indices));
            let colours = [[60, 120, 40]];
            view::scene::terrain(&map, &colours, &camera, list, &mut vertices, &mut indices);
        });
        let drawn = drawn.expect("a device");
        if root.join("game").exists() {
            let folder = root.join("game/compare/edges");
            save_compared(&folder, &format!("{gpu:?}-{name}"), SIZE, (&software, &drawn));
        }
        let (largest, mean, share) = difference(&software, &drawn, 8);
        eprintln!("{gpu:?} edge {name}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        assert!(mean < 0.05, "{name}: close on average: {mean}");
        assert!(share < 0.002, "{name}: few pixels apart: {share}");
        let bottom = &software[software.len() - SIZE.0 as usize..];
        assert!(bottom.iter().all(|p| p & 0x00ff_ffff != SKY), "{name}: no sky underfoot");
        let green = software.iter().filter(|p| (**p >> 8 & 0xff) > (**p & 0xff) + 40).count();
        assert!(green > 1000, "{name}: the map's own ground inside the edge: {green} pixels");
        let black = software.iter().filter(|p| **p & 0x00ff_ffff == 0).count();
        assert!(black > 1000, "{name}: black past the edge: {black} pixels");
    }
}

#[test]
fn opengl_draws_the_maps_edges_as_software_does() {
    edges_agree(Gpu::OpenGl);
}

#[test]
fn metal_draws_the_maps_edges_as_software_does() {
    edges_agree(Gpu::Metal);
}
