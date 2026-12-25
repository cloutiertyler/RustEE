//! What the player sees, drawn from the simulation's state (`notes/platform.md`: a `no_std`
//! view layer first, then a software rasterizer, then the platform).
//!
//! Everything here reads the simulation and writes pixels the caller provides; nothing feeds
//! back into the simulation, so drawing can use any arithmetic without threatening lockstep.
//! The crate root draws the minimap: the map's tiles in their terrain colors, shaded by height,
//! with every living unit as a dot of its owner's color; the modules below draw the scene, models,
//! effects, interface and controls.
//!
//! # Modules
//!
//! - `area_lines`: the area effect's outline on the ground, the texture marching along it.
//! - `blasts`: the nuclear explosion (smoke models and a flash) and the blast wave.
//! - `cinematic`: the cinematic camera: zoom mode 3 and the camera effects' keys.
//! - `clouds`: the cloud layer over the map, its texture drifting with the weather.
//! - `confirmations`: command confirmations: the ring that answers an order, swelling and fading.
//! - `controls`: the engine's standard controls: their looks in each state and their input.
//! - `day`: the light through the day: the sun's colour and the ambient intensities by time.
//! - `effects`: particles, emitters and bursts, as the original's effect manager runs them.
//! - `crack`: the earthquake's ground marking, a strip laid along a crack.
//! - `facing_arrow`: the arrow a right-button drag draws on the ground, turned to the facing.
//! - `farm`: farms, the original's farm effect: the crop ground and its stalks.
//! - `device_advances`: the advances Windows gives a font at the sizes its table leaves out.
//! - `font`: TrueType text for the interface, read and rasterized by the port.
//! - `fractal`: the terrain's colour noise (the algorithm is `random_map::fractal`).
//! - `goal_marks`: the marks of a selection's goals: rally flags, waypoints and marching lines.
//! - `highlight`: ground highlights: tiles covered in one blended colour, the editor's brush and areas.
//! - `hint`: TrueType hinting: a font's own programs fitting its glyphs to whole pixels.
//! - `hint::{arithmetic, glyph, machine, moves}`: its fixed-point arithmetic, the glyphs it runs
//!   over, its stack machine, and the instructions that move points.
//! - `interface`: drawing the interface's backgrounds into a frame.
//! - `layout`: where a form or control sits inside its parent.
//! - `markers`: markers on the ground under units: the morale gauge.
//! - `minimap_cells`: the minimap's placement of the map and its 64 × 64 layer of fog and markers.
//! - `model`: one frame of a `.cem` model drawn through the rasterizer.
//! - `model_effects`: effects drawn as models: the water splash, the teleport and the beams.
//! - `orbitals`: spinning parts: model nodes turned about their vertical as the clock runs.
//! - `parts`: a unit's moving parts: turrets, spinning parts, wheels and a gate's door.
//! - `rings`: the rings on the ground round the selected units.
//! - `scan`: filling hinted glyphs as Windows does, in black and white or by four by four samples.
//! - `scene`: the 3D view of the world: camera, terrain, water and units.
//! - `scroll`: scroll bars and sliders.
//! - `scroll_limits`: the scroll's step, its drop to the ground and its pull back from the world's edge planes.
//! - `shadow`: ground shadows: a textured square under each unit, between terrain and units.
//! - `skirt`: the black ground past the map's edges, out to the rear plane.
//! - `slope`: the terrain's normals, as the engine's mesh keeps and blends them.
//! - `smoke`: smoke plumes and muzzle smoke, blended quads drawn with the particles.
//! - `sky`: the sky: the box around the map coloured by the time of day, behind everything.
//! - `steering`: how the person steers the camera: zoom steps and scrolling speeds.
//! - `tags`: tag points by kind, placed through a unit's hierarchy, and the lights' blinking.
//! - `terrain_grid`: the scenario editor's red grid over the ground, shown and hidden by T.
//! - `terrain_pick`: the point on the ground under a ray, as the original's mesh pick finds it.
//! - `unit_effects`: 3D effects standing on units: disease, virus, shield and hurricane.
//! - `view_quad`: the minimap's view outline: the camera's corners at the original's fixed pitch.
//! - `volcano`: the volcano effect's mountain: its mesh, rising, shaking and sinking.
//! - `weather`: rain and snow over an area, their drops and flakes.
//! - `water`: open water, the animated layer at the waterline.
//!
//! The crate root draws the minimap and writes BMP files.

#![no_std]

pub mod area_lines;
pub mod blasts;
pub mod cinematic;
pub mod clouds;
pub mod confirmations;
pub mod controls;
pub mod crack;
pub mod day;
pub mod device_advances;
pub mod effects;
pub mod facing_arrow;
pub mod farm;
pub mod font;
pub mod fractal;
pub mod goal_marks;
pub mod highlight;
pub mod hint;
pub mod interface;
pub mod layout;
pub mod markers;
pub mod minimap_cells;
pub mod model;
pub mod model_effects;
pub mod orbitals;
pub mod parts;
pub mod rings;
pub mod scan;
pub mod scene;
pub mod scroll;
pub mod scroll_limits;
pub mod shadow;
pub mod skirt;
pub mod sky;
pub mod slope;
pub mod smoke;
pub mod steering;
pub mod tags;
pub mod terrain_grid;
pub mod terrain_pick;
pub mod unit_effects;
pub mod view_quad;
pub mod volcano;
pub mod water;
pub mod weather;

/// Drawing into a target through a command list with roomy pools, for the tests.
#[cfg(test)]
pub(crate) mod testing {
    extern crate std;
    use render::command::{Command, List, Pools};
    use render::raster::{Point2, Target, Vertex};
    use std::vec;

    /// Records with `record` and executes into `target`: what `record` returned, and the
    /// pixels written.
    pub fn draw<'t, R>(
        target: &mut Target<'_>,
        record: impl FnOnce(&mut List<'_, '_, 't>) -> R,
    ) -> (R, u64) {
        let mut commands = vec![Command::Clear { colour: 0, depth: 1.0 }; 1 << 12];
        let (mut vertices, mut indices) = (vec![Vertex::default(); 1 << 16], vec![0u16; 3 << 15]);
        let mut points = vec![Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 1 << 12];
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut points,
        };
        render::software::draw(target, pools, record)
    }
}

use game::units::Unit;
use game::world::PLAYER_COUNT_MAX;
use rts_engine::map::Map;

/// An RGB image the caller owns, `width × height` pixels, row by row from the top.
#[derive(Debug)]
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a mut [[u8; 3]],
}

impl Image<'_> {
    fn set(&mut self, x: u32, y: u32, color: [u8; 3]) {
        assert!(self.width > 0 && self.height > 0);
        if x < self.width && y < self.height {
            let at = usize::try_from(y * self.width + x).expect("bounded by the buffer");
            self.pixels[at] = color;
        }
        assert_eq!(self.pixels.len(), usize::try_from(self.width * self.height).expect("bounded"));
    }
}

/// What to draw with: a color per `dbterrain` position, per player slot, and per grid point
/// its tint from the terrain's colour table (`ColorPalette.tga` by the point's colour byte, as
/// the terrain is tinted; `crate::scene::point_index` order), empty for white.
#[derive(Clone, Copy, Debug)]
pub struct Palette<'a> {
    pub terrain: &'a [[u8; 3]],
    pub players: &'a [[u8; 3]; PLAYER_COUNT_MAX],
    pub tints: &'a [[u8; 3]],
}

/// The minimap's ambient light (`DAT_00913010`..`18`, from the static initializer 00513d57):
/// a dark blue that unlit ground keeps.
pub const MINIMAP_AMBIENT: [f32; 3] =
    [f32::from_bits(0x3dd2_6c06), f32::from_bits(0x3e07_baee), f32::from_bits(0x3e40_c0c1)];
/// The minimap's light, as the minimap's constructor sets it (`EEMiniMap::EEMiniMap` 00513d83,
/// `DAT_00913020`..`28`): (0, 1.5, 1) normalized in place (`GEVector::Normalize`, its ECX the
/// vector's address), so flat ground keeps 0.555 of its colour and a slope toward +y up to all.
pub const MINIMAP_LIGHT: [f32; 3] = [0.0, 0.832_050_3, 0.554_700_2];
const _: () = assert!(MINIMAP_AMBIENT[0] > 0.1 && MINIMAP_AMBIENT[2] < 0.19, "a dark blue");

/// The world's own objects (trees, animals, scenery) are drawn this dark green.
pub const WORLD_COLOR: [u8; 3] = [34, 70, 30];

/// Draws the minimap: `scale` pixels per tile, the whole `side × side` grid, off-map tiles
/// black. Each tile takes the colour the original's minimap gives a vertex
/// (`MiniMapTerrainColorAt_00514c21`, [`terrain_colour`]) at its low corner. The image must be
/// `side × scale` pixels square.
pub fn minimap(
    map: &Map<'_>,
    units: &[Unit],
    palette: Palette<'_>,
    scale: u32,
    image: &mut Image<'_>,
) {
    minimap_terrain(map, palette, scale, image);
    minimap_units(units, palette, scale, image);
    assert!(image.pixels.iter().any(|p| *p != [0, 0, 0]) || map.side() == 0);
}

/// The minimap's ground alone ([`minimap`] without the units), which changes only with the
/// map: callers keep it and lay the units over a copy ([`minimap_units`]).
pub fn minimap_terrain(map: &Map<'_>, palette: Palette<'_>, scale: u32, image: &mut Image<'_>) {
    let side = map.side();
    assert!(scale >= 1 && image.width == side * scale && image.height == side * scale);
    image.pixels.fill([0, 0, 0]);
    let row = side + 1;
    let tinted = palette.tints.len() == (row * row) as usize;
    let walked = rts_engine::cliffs::vertex_normals(map, &mut |x, y, normal| {
        let Some(tile) = map.tile(x, y).filter(|t| t.on_map) else { return };
        let base =
            palette.terrain.get(usize::from(tile.terrain)).copied().unwrap_or([128, 128, 128]);
        let tint = if tinted { palette.tints[(y * row + x) as usize] } else { [255; 3] };
        let color = terrain_colour(base, tint, normal);
        for dy in 0..scale {
            for dx in 0..scale {
                image.set(x * scale + dx, y * scale + dy, color);
            }
        }
    });
    assert!(walked <= (side + 1) * (side + 1), "a vertex a grid point at most");
}

/// The units on the minimap, a dot each in its owner's colour (nature's dark green), over
/// what `image` holds.
pub fn minimap_units(units: &[Unit], palette: Palette<'_>, scale: u32, image: &mut Image<'_>) {
    assert!(scale >= 1 && image.width % scale == 0, "whole tiles");
    assert!(units.iter().all(|u| usize::from(u.owner) < PLAYER_COUNT_MAX));
    for unit in units.iter().filter(|u| u.alive && !u.held) {
        let color =
            if unit.owner == 0 { WORLD_COLOR } else { palette.players[usize::from(unit.owner)] };
        let (x, y) = unit.tile();
        let dot = scale.max(2);
        for dy in 0..dot {
            for dx in 0..dot {
                image.set(x * scale + dx, y * scale + dy, color);
            }
        }
    }
}

/// The minimap's colour of ground of terrain colour `terrain` and tint `tint` whose vertex
/// normal is `normal` (`MiniMapTerrainColorAt_00514c21` over one vertex): the terrain's colour
/// (`dbterrain`'s, the terrain record's `+0x24`) times the tint (the world's colour table by the
/// vertex's colour byte, `+0xa8`) times the normal's product with [`MINIMAP_LIGHT`] where that
/// is positive, plus [`MINIMAP_AMBIENT`], each channel clamped to 1 (`GEColor::Normalize`) and
/// taken to a byte. The original averages the lit part over the vertices a minimap pixel
/// covers; the port draws a tile a pixel, its low corner's.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
pub fn terrain_colour(terrain: [u8; 3], tint: [u8; 3], normal: [f32; 3]) -> [u8; 3] {
    let facing =
        MINIMAP_LIGHT[0] * normal[0] + MINIMAP_LIGHT[1] * normal[1] + MINIMAP_LIGHT[2] * normal[2];
    let lit = |k: usize| {
        let colour = f32::from(terrain[k]) / 255.0 * (f32::from(tint[k]) / 255.0);
        let light = if facing > 0.0 { colour * facing } else { 0.0 };
        ((light + MINIMAP_AMBIENT[k]).clamp(0.0, 1.0) * 255.0) as u8
    };
    let shaded = [lit(0), lit(1), lit(2)];
    assert!(normal.iter().all(|n| n.is_finite()), "a normal");
    assert!(shaded.iter().zip(MINIMAP_AMBIENT).all(|(c, a)| f32::from(*c) >= a * 255.0 - 1.0));
    shaded
}

/// A 24-bit BMP file for `image`: the header, then rows bottom up, each padded to four bytes.
/// Returns the bytes written into `out`, which must hold [`bmp_bytes`] bytes.
pub fn write_bmp(image: &Image<'_>, out: &mut [u8]) -> usize {
    let row = (image.width * 3).div_ceil(4) * 4;
    let size = 54 + row * image.height;
    assert_eq!(out.len(), usize::try_from(size).expect("bounded"));
    out.fill(0);
    out[..2].copy_from_slice(b"BM");
    let words: [(usize, u32); 6] = [
        (2, size),
        (10, 54),
        (14, 40),
        (18, image.width),
        (22, image.height),
        (34, row * image.height),
    ];
    for (at, value) in words {
        out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    for y in 0..image.height {
        let start = usize::try_from(54 + (image.height - 1 - y) * row).expect("bounded");
        for x in 0..image.width {
            let [r, g, b] = image.pixels[usize::try_from(y * image.width + x).expect("bounded")];
            let at = start + usize::try_from(x * 3).expect("bounded");
            out[at..at + 3].copy_from_slice(&[b, g, r]);
        }
    }
    assert!(out.starts_with(b"BM"));
    out.len()
}

/// The size of the BMP file for an image of this size.
pub fn bmp_bytes(width: u32, height: u32) -> u32 {
    let bytes = 54 + (width * 3).div_ceil(4) * 4 * height;
    assert!(bytes >= 54);
    assert_eq!((bytes - 54) % 4, 0, "rows are padded to four bytes");
    bytes
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rts_engine::map::{Storage, Tile, counts};
    use std::vec;

    /// A flat 4 by 4 map draws its diamond in the terrain's lit color, black outside, and a BMP
    /// of it has the right header and size.
    #[test]
    fn draws_a_minimap_and_writes_a_bmp() {
        let (tiles, vertices, visibility) = counts(8, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(4, 4, 1, 0, storage).unwrap();
        let mut pixels = vec![[0u8; 3]; 16 * 16];
        let mut image = Image { width: 16, height: 16, pixels: &mut pixels };
        let players = [[255, 0, 0]; PLAYER_COUNT_MAX];
        let palette = Palette { terrain: &[[10, 200, 30]], players: &players, tints: &[] };
        minimap(&map, &[], palette, 2, &mut image);
        assert_eq!(image.pixels[0], [0, 0, 0], "the grid's corner is off the map");
        let flat = terrain_colour([10, 200, 30], [255; 3], [0.0, 0.0, 1.0]);
        assert!(image.pixels.contains(&flat), "on-map tiles show their lit terrain");
        let mut bmp = vec![0u8; bmp_bytes(16, 16) as usize];
        assert_eq!(write_bmp(&image, &mut bmp), 54 + 48 * 16);
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32::from_le_bytes([bmp[18], bmp[19], bmp[20], bmp[21]]), 16);
    }

    /// The minimap's light: flat ground under a white tint takes the terrain's colour at the
    /// light's upward 0.555 plus the dark blue ambient (green 200 → 111 + 33); a slope toward +y
    /// catches more (0.943 here); a slope away from the light keeps only the ambient;
    /// a tint darkens the terrain's colour before the light.
    #[test]
    fn the_minimap_is_lit_from_its_own_light() {
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 1);
        let flat = terrain_colour([10, 200, 30], [255; 3], [0.0, 0.0, 1.0]);
        assert!(near(flat, [31, 144, 64]), "terrain plus the ambient: {flat:?}");
        let toward = terrain_colour([200, 200, 200], [255; 3], [0.0, 0.6, 0.8]);
        assert!(near(toward, [214, 222, 236]), "0.943 of the colour: {toward:?}");
        let away = terrain_colour([200, 200, 200], [255; 3], [0.0, -0.9, 0.3]);
        assert!(near(away, [26, 33, 48]), "the ambient alone: {away:?}");
        let tinted = terrain_colour([200, 200, 200], [128, 255, 255], [0.0, 0.0, 1.0]);
        assert!(tinted[0] < tinted[1], "the tint takes red away");
    }
}
