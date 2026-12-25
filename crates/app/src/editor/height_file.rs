//! A blank map's heights from a height file (`EESEACreateBlankMap::BuildMap_005957f7`, the Map
//! tab's Elevation File, `notes/scenario-editor.md` 6.4).
//!
//! **The files [sure].** `data\Scenarios\Elevation Maps\NAME.txt` holds the picture's width and
//! height, read from its first line (`ReadLine` of at most 0x20 bytes, then `sscanf "%d%d"`);
//! `NAME.dat` holds width × height signed 16-bit heights, row by row. A size of 0, or a `.dat`
//! shorter than the picture, leaves the map flat. The map's second side becomes the first times
//! the picture's height over its width (unsigned, truncated).
//!
//! **The numbers [sure].** Four boxes of the Map tab scale the picture: Land Height (0x79) over
//! Land Cutoff (0x78) for heights from 0 up, capped at Land Height; Water Depth (0x7c) over Water
//! Cutoff (0x7d) for those below, floored at minus Water Depth; a cutoff of 0 scales by 0, and a
//! negative scale is made positive. A height between −0.1 and 0 becomes 0.
//!
//! **The picture on the map [sure].** The grid is the map's diamond, so the picture is laid
//! over it by a `GETransformation` (lle: row-major 3 × 4, `Rotate` and `Scale` premultiplying,
//! 10046dff and 10046e66): turned by −π/4 (`SetOrientationYPR`, the table's cosines), its y
//! scaled by −(height − 1)/(side₂ √2), moved so that grid point (0, side₂) is the picture's
//! corner, and its x scaled by (width − 1)/(side₁ √2). Each vertex of the grid below its side
//! takes the picture's sample at its image, rounded to the nearest (ties to even) and held to the
//! picture. The vertices of the grid's last row and column keep 0, as the original's loops stop
//! before them.

use rts_engine::scalar::{HALF_PI, X87};
use std::path::Path;

/// The folder of height files, under the scenarios'.
pub(super) const FOLDER: &str = "Elevation Maps";
/// The heights' and the size's extensions (`DAT_008ae970`, `DAT_008aec7c`).
pub(super) const HEIGHTS_EXTENSION: &str = ".dat";
const SIZE_EXTENSION: &str = ".txt";
/// The bytes `ReadLine` reads of the size's file.
const LINE_BYTES: usize = 0x20;
/// The widest picture read **[port: the original allocates whatever the file says]**.
const PICTURE_SIDE_MAX: u32 = 1 << 13;
/// `-π/4` (`_DAT_0082c5c0`), `√2` (`_DAT_0082c5bc`) and −0.1 (`_DAT_00830068`).
const TURN: f32 = -core::f32::consts::FRAC_PI_4;
const ROOT_TWO: f32 = core::f32::consts::SQRT_2;
const SHALLOW: f32 = -0.1;
const _: () = assert!(TURN.to_bits() == 0xbf49_0fdb && ROOT_TWO.to_bits() == 0x3fb5_04f3);
const _: () = assert!(SHALLOW.to_bits() == 0xbdcc_cccd);

/// A height file read: its size and its heights, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Picture {
    pub width: u32,
    pub height: u32,
    pub heights: Vec<i16>,
}

/// `sscanf(line, "%d%d")`: two decimal integers, each after optional white space and a sign;
/// none when either is missing.
fn two_numbers(line: &[u8]) -> Option<(i32, i32)> {
    let mut rest = line;
    let mut number = || -> Option<i32> {
        let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
        rest = &rest[start..];
        let sign = usize::from(matches!(rest.first(), Some(b'-' | b'+')));
        let digits = rest[sign..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        let text = std::str::from_utf8(&rest[..sign + digits]).ok()?;
        rest = &rest[sign + digits..];
        // `%d` past `i32` is the C library's to settle; such a size is refused below anyway.
        text.parse::<i64>().ok().map(|n| i32::try_from(n).unwrap_or(i32::MAX))
    };
    let first = number()?;
    let second = number()?;
    assert!(rest.len() <= line.len(), "read from the line");
    Some((first, second))
}

/// The height file `name` of `folder`: none when either file is missing or short, or its size
/// is 0 or negative.
pub(super) fn read(folder: &Path, name: &str) -> Option<Picture> {
    let size = std::fs::read(folder.join(format!("{name}{SIZE_EXTENSION}"))).ok()?;
    let line = &size[..size.len().min(LINE_BYTES - 1)];
    let line = &line[..line.iter().position(|b| *b == b'\n').unwrap_or(line.len())];
    let (width, height) = two_numbers(line)?;
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    if width == 0 || height == 0 || width > PICTURE_SIDE_MAX || height > PICTURE_SIDE_MAX {
        return None;
    }
    let bytes = std::fs::read(folder.join(format!("{name}{HEIGHTS_EXTENSION}"))).ok()?;
    let count = usize::try_from(width * height).ok()?;
    if bytes.len() < count * 2 {
        return None;
    }
    let heights: Vec<i16> =
        bytes[..count * 2].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert_eq!(heights.len(), count, "a height a point");
    assert!(width <= PICTURE_SIDE_MAX && height <= PICTURE_SIDE_MAX, "a bounded picture");
    Some(Picture { width, height, heights })
}

/// The map's second side for a first side `side` and a picture (`+0x10 = +0xc × h / w`).
pub(super) fn second_side(side: u32, picture: &Picture) -> u32 {
    assert!(picture.width > 0, "a picture with points");
    let second = u64::from(side) * u64::from(picture.height) / u64::from(picture.width);
    let second = u32::try_from(second).unwrap_or(u32::MAX);
    assert!(u64::from(second) * u64::from(picture.width) <= u64::from(side) * 8192, "bounded");
    second
}

/// The four boxes' scales: above the sea and its cap, below it and its floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Scales {
    land: f32,
    land_height: i32,
    water: f32,
    water_depth: i32,
}

/// The scales from the boxes' numbers: Land Cutoff (0x78), Land Height (0x79), Water Depth
/// (0x7c) and Water Cutoff (0x7d), as `GetTextAsInt` reads them.
pub(super) fn scales([land_cutoff, land_height, water_depth, water_cutoff]: [i32; 4]) -> Scales {
    // `(float)(int)` of a cutoff read as a float; a cutoff of 0 scales by 0.
    #[allow(clippy::cast_precision_loss, reason = "six digits at most, exact")]
    let ratio = |over: i32, under: i32| -> f32 {
        let under = under as f32;
        if under == 0.0 { 0.0 } else { (over as f32 / under).abs() }
    };
    let made = Scales {
        land: ratio(land_height, land_cutoff),
        land_height,
        water: ratio(water_depth, water_cutoff),
        water_depth,
    };
    assert!(made.land >= 0.0 && made.water >= 0.0, "positive scales");
    assert!(made.land.is_finite() && made.water.is_finite(), "numbers");
    made
}

/// A `GETransformation`'s first three rows: each a row of the 3 × 3 part and its translation.
type Rows = [[f32; 4]; 3];

/// `GETransformation::Apply(a, b)`: `a · b`, each element summed on the stack in the
/// original's order and stored (lle 100468a9).
fn product(a: &Rows, b: &Rows) -> Rows {
    let mut out = [[0.0f32; 4]; 3];
    for (row, a_row) in a.iter().enumerate() {
        for column in 0..4 {
            let sum = X87::load(b[0][column]) * a_row[0]
                + X87::load(b[1][column]) * a_row[1]
                + X87::load(b[2][column]) * a_row[2];
            out[row][column] = if column == 3 { (sum + a_row[3]).store() } else { sum.store() };
        }
    }
    assert!(out.iter().flatten().all(|v| v.is_finite()), "a finite transformation");
    assert_eq!(out.len(), 3, "three rows");
    out
}

/// `SetOrientationYPR(yaw, 0, 0)` (lle 100472d3) with the table's cosines.
fn turned(yaw: f32) -> Rows {
    use rts_engine::trig::cos;
    let (c_yaw, s_yaw) = (cos(yaw), cos((X87::load(HALF_PI) - yaw).store()));
    let (c_pitch, s_pitch) = (cos(0.0), cos(HALF_PI));
    let (c_roll, s_roll) = (cos(0.0), cos(HALF_PI));
    let a = (X87::load(-s_pitch) * -s_yaw).store();
    let b = (X87::load(-s_pitch) * c_yaw).store();
    let rows = [
        [
            (X87::load(c_roll) * c_yaw + X87::load(a) * s_roll).store(),
            (X87::load(c_pitch) * -s_yaw).store(),
            (X87::load(-s_roll) * c_yaw + X87::load(a) * c_roll).store(),
            0.0,
        ],
        [
            (X87::load(c_roll) * s_yaw + X87::load(b) * s_roll).store(),
            (X87::load(c_pitch) * c_yaw).store(),
            (X87::load(-s_roll) * s_yaw + X87::load(b) * c_roll).store(),
            0.0,
        ],
        [
            (X87::load(s_roll) * c_pitch).store(),
            s_pitch,
            (X87::load(c_roll) * c_pitch).store(),
            0.0,
        ],
    ];
    assert!(rows[1][1].abs() <= 1.0, "a cosine");
    assert!(c_pitch == 1.0 && c_roll == 1.0, "no pitch, no roll");
    rows
}

/// `SetScale(x, y, z)`.
fn scaled(x: f32, y: f32, z: f32) -> Rows {
    assert!(x.is_finite() && y.is_finite(), "scales");
    assert!(z.is_finite(), "a scale");
    [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0]]
}

/// A point through the transformation (`Apply(GE3DPoint)`), its z 0.
fn through(rows: &Rows, (x, y): (f32, f32)) -> (f32, f32) {
    let image = |row: &[f32; 4]| (X87::load(row[0]) * x + X87::load(row[1]) * y + row[3]).store();
    let point = (image(&rows[0]), image(&rows[1]));
    assert!(point.0.is_finite(), "a point");
    assert!(point.1.is_finite(), "a point");
    point
}

/// `−(points − 1) / (side √2)` or its positive, as the code computes it on the stack.
#[allow(clippy::cast_precision_loss, reason = "sides and sizes far below 2^24")]
fn edge_scale(points: u32, side: u32) -> f32 {
    let scale = ((X87::load(points as f32) - 1.0) / (X87::load(side as f32) * ROOT_TWO)).store();
    assert!(side > 0, "a side");
    assert!(scale >= 0.0, "a positive scale");
    scale
}

/// The transformation from grid points to the picture for a map of `sides`.
pub(super) fn transformation(sides: (u32, u32), picture: &Picture) -> Rows {
    let mut rows = scaled(1.0, 1.0, 1.0);
    rows = product(&turned(TURN), &rows);
    rows = product(&scaled(1.0, -edge_scale(picture.height, sides.1), 1.0), &rows);
    #[allow(clippy::cast_precision_loss, reason = "a side below 2^24")]
    let corner = through(&rows, (0.0, sides.1 as f32));
    rows[0][3] = (-X87::load(corner.0) + rows[0][3]).store();
    rows[1][3] = (X87::load(rows[1][3]) - corner.1).store();
    rows = product(&scaled(edge_scale(picture.width, sides.0), 1.0, 1.0), &rows);
    assert!(rows[2][2] == 1.0, "heights untouched");
    assert!(rows.iter().flatten().all(|v| v.is_finite()), "finite");
    rows
}

/// The height grid point `(x, y)` takes from the picture.
pub(super) fn height(picture: &Picture, rows: &Rows, scales: Scales, (x, y): (u32, u32)) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a grid below 2^24")]
    let (column, row) = through(rows, (x as f32, y as f32));
    let held = |at: f32, points: u32| -> u32 {
        let rounded = X87::load(at).round();
        let at = u32::try_from(rounded).ok().filter(|_| rounded >= 1).unwrap_or(0);
        at.min(points - 1)
    };
    let (column, row) = (held(column, picture.width), held(row, picture.height));
    let at = usize::try_from(row * picture.width + column).expect("a picture's point");
    let value = f32::from(picture.heights[at]);
    #[allow(clippy::cast_precision_loss, reason = "six digits at most, exact")]
    let z = if value >= 0.0 {
        let scaled = X87::load(value) * scales.land;
        let cap = scales.land_height as f32;
        if X87::load(cap) < scaled { X87::load(cap) } else { scaled }
    } else {
        let floor = -(scales.water_depth as f32);
        let scaled = X87::load(value) * scales.water;
        if scaled < X87::load(floor) { X87::load(floor) } else { scaled }
    };
    let z = if z < X87::load(0.0) && X87::load(SHALLOW) < z { 0.0 } else { z.store() };
    assert!(z.is_finite(), "a height");
    assert!(column < picture.width && row < picture.height, "on the picture");
    z
}

/// The terrain an underwater tile is painted with (`PaintTileTerrain_00512d13(x, y, 0x1f)`).
const WATER_TERRAIN: u8 = 0x1f;

impl super::Editing {
    /// A new blank map of first side `side` and terrain `terrain` with its heights from
    /// `picture` scaled by `scales` (005957f7 after the reset): the heights, the tiles settled
    /// with their water, each vertex under the sea painting its tile with the water's terrain
    /// and, deep enough below its eight neighbours, taking the water's colour by its depth, then
    /// the cliffs over the whole map. Returns the map's sides.
    pub(super) fn map_from_picture(
        &mut self,
        (side, terrain): (u32, u8),
        picture: &Picture,
        scales: Scales,
    ) -> Result<(u32, u32), String> {
        let sides = (side, second_side(side, picture));
        let map = self.blank_scenario(sides, terrain)?;
        self.reset_to(map)?;
        self.classes.clear();
        let grid = self.world.map()?.side();
        let rows = transformation(sides, picture);
        {
            let mut mesh = scenario::mesh::Mesh::open(self.world.map_chunk_mut())
                .map_err(|e| format!("height file: {e:?}"))?;
            for x in 0..grid {
                for y in 0..grid {
                    if mesh.height(x, y).is_some() {
                        mesh.set_height(x, y, height(picture, &rows, scales, (x, y)));
                    }
                }
            }
        }
        scenario::elevation::settle_all(self.world.map_chunk_mut())
            .map_err(|e| format!("height file: {e:?}"))?;
        self.paint_water(grid)?;
        self.restore_cliffs()?;
        assert!(sides.0 == side, "the first side as chosen");
        assert!(grid > 0, "a map with tiles");
        Ok(sides)
    }

    /// The vertices below the sea, columns outer, and whether each lies deeper than its eight
    /// neighbours are high (their highest, at least 0).
    fn wet_vertices(&mut self, grid: u32) -> Result<Vec<(u32, u32, bool)>, String> {
        let map = self.world.map()?;
        let wet: Vec<(u32, u32, bool)> = (0..grid)
            .flat_map(|x| (0..grid).map(move |y| (x, y)))
            .filter_map(|(x, y)| {
                let depth = map.vertex_height(x, y).filter(|h| *h < 0.0)?;
                let highest =
                    [(-1, 1), (0, 1), (1, 1), (-1, 0), (1, 0), (-1, -1), (0, -1), (1, -1)]
                        .iter()
                        .filter_map(|(dx, dy)| {
                            map.vertex_height(
                                x.checked_add_signed(*dx)?,
                                y.checked_add_signed(*dy)?,
                            )
                        })
                        .fold(0.0f32, |high, h| if high <= h { h } else { high });
                Some((x, y, highest < -depth))
            })
            .collect();
        assert!(wet.len() <= ((grid + 1) * (grid + 1)) as usize, "a vertex at most once");
        assert!(wet.iter().all(|(x, y, _)| *x < grid && *y < grid), "on the grid");
        Ok(wet)
    }

    /// 005957f7's last pass, columns outer: each vertex below the sea paints its tile with
    /// the water's terrain (`PaintTileTerrain_00512d13`: the tile and those left of it, below
    /// and below-left, the tile's class, their colour bytes from the terrain's type), and one
    /// deeper than every neighbour is high (the neighbours' highest, at least 0) takes the
    /// water's colour by its depth (`SetWaterColorSet` 1003c45a).
    fn paint_water(&mut self, grid: u32) -> Result<(), String> {
        let wet = self.wet_vertices(grid)?;
        let class = self.terrain_classes.get(usize::from(WATER_TERRAIN)).copied().unwrap_or(0);
        let kind = self.world.ground.types.get(usize::from(WATER_TERRAIN)).copied();
        let colour = kind.and_then(|t| u32::try_from(t).ok());
        let water = self.world.shading.water;
        for &(x, y, deep) in &wet {
            let painted = self.world.edit_map(&mut self.classes, |map| {
                if map.tile(x, y).is_none() {
                    return false;
                }
                for (tx, ty) in [(x.wrapping_sub(1), y.wrapping_sub(1)), (x.wrapping_sub(1), y)] {
                    map.set_terrain(tx, ty, WATER_TERRAIN);
                }
                for (tx, ty) in [(x, y.wrapping_sub(1)), (x, y)] {
                    map.set_terrain(tx, ty, WATER_TERRAIN);
                }
                map.classify(x, y, class)
            })?;
            if painted {
                let (x, y) = (i64::from(x), i64::from(y));
                self.colour_rectangle((x - 1, x), (y, y - 1), colour);
            }
            let Some((run, depth)) = water.filter(|w| deep && w.1 < 0.0) else { continue };
            let mut mesh = scenario::mesh::Mesh::open(self.world.map_chunk_mut())
                .map_err(|e| format!("height file: {e:?}"))?;
            if let Some(height) = mesh.height(x, y) {
                let entry = view::scene::water_entry(height, run, depth);
                mesh.set_shade(x, y, u8::try_from(entry).unwrap_or(u8::MAX));
            }
        }
        assert!(wet.len() <= ((grid + 1) * (grid + 1)) as usize, "a vertex at most once");
        assert!(usize::from(WATER_TERRAIN) < 256, "a terrain");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `"%d%d"` reads two numbers across white space and signs; a line without both reads none.
    #[test]
    fn the_size_line_reads_two_numbers() {
        assert_eq!(two_numbers(b"256 128\r\n"), Some((256, 128)));
        assert_eq!(two_numbers(b"  -3\t+7"), Some((-3, 7)));
        assert_eq!(two_numbers(b"256"), None);
        assert_eq!(two_numbers(b"a 1 2"), None);
    }

    /// The boxes' scales: height over cutoff made positive, 0 for a cutoff of 0.
    #[test]
    fn the_boxes_scale_the_heights() {
        let made = scales([100, 10, 4, -200]);
        assert_eq!((made.land, made.water), (0.1, 0.02));
        assert_eq!(scales([0, 10, 4, 0]).land, 0.0, "no cutoff, no scale");
    }

    /// The transformation lays the picture on the diamond: grid point (0, side₂) is the
    /// picture's corner (0, 0), the grid's centre its middle, and (side₁, side₂) about its far
    /// column on the first row; a sample is scaled, capped above and floored below, and a
    /// shallow one is the sea's level.
    #[test]
    fn the_picture_lies_on_the_diamond() {
        let picture = Picture { width: 101, height: 101, heights: vec![0; 101 * 101] };
        let rows = transformation((50, 50), &picture);
        let near =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01;
        assert!(near(through(&rows, (0.0, 50.0)), (0.0, 0.0)), "{:?}", through(&rows, (0.0, 50.0)));
        assert!(near(through(&rows, (50.0, 50.0)), (50.0, 50.0)), "the middle");
        assert!(near(through(&rows, (50.0, 100.0)), (100.0, 0.0)), "the far corner of a row");
        let mut picture = Picture { width: 2, height: 1, heights: vec![1000, -1000] };
        let rows = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let scales = scales([100, 5, 3, 100]);
        assert_eq!(height(&picture, &rows, scales, (0, 0)), 5.0, "capped at Land Height");
        assert_eq!(height(&picture, &rows, scales, (1, 0)), -3.0, "floored at Water Depth");
        picture.heights[1] = -2;
        assert_eq!(height(&picture, &rows, scales, (1, 0)), 0.0, "−0.06 is the sea's level");
        assert_eq!(height(&picture, &rows, scales, (9, 0)), 0.0, "held to the last column");
    }

    /// With the user's data, a picture half sea and half land makes a blank map of the first
    /// side chosen and the second from its shape: its vertices take heights from both halves,
    /// capped and floored by the boxes, tiles over the sea are the water's terrain and wet, and
    /// the map saved reads back with those heights.
    #[test]
    fn a_height_file_shapes_a_blank_map() {
        use super::super::tests::{saved_chunks, waterloo};
        let Some((mut editing, copy)) = waterloo("height-file") else { return };
        let (width, height) = (64u32, 32u32);
        let heights = (0..width * height)
            .map(|at| if at % width < width / 2 { -1000 } else { 1000 })
            .collect();
        let picture = Picture { width, height, heights };
        let scales = scales([100, 4, 2, 100]);
        let sides = editing.map_from_picture((50, 0), &picture, scales).unwrap();
        assert_eq!(sides, (50, 25), "the second side from the picture's shape");
        let (map, _, _) = saved_chunks(&editing, &copy);
        let parsed = scenario::map::Map::parse(&map).unwrap();
        assert_eq!((parsed.side_a, parsed.side_b), sides);
        let mut found = Vec::new();
        parsed.vertices(&mut |v| found.push(v.height));
        assert!(found.contains(&4.0), "land capped at Land Height");
        assert!(found.contains(&-2.0), "sea floored at Water Depth");
        assert!(found.iter().all(|h| (-2.0..=4.0).contains(h)), "within the boxes");
        let mut water = 0;
        // The second byte of a tile's terrain is its water byte (`scenario::mesh::Mesh::water`).
        parsed.terrain(&mut |t| water += u32::from(t.terrain == WATER_TERRAIN && t.variant != 0));
        assert!(water > 0, "the sea's tiles painted and wet");
    }

    /// With the user's data, a new blank map takes a new environment manager's chunk (00523ffc),
    /// whatever Waterloo's was, and one step back gives Waterloo's again.
    #[test]
    fn a_new_map_takes_a_new_environment() {
        use super::super::tests::waterloo;
        let Some((mut editing, copy)) = waterloo("environment") else { return };
        let kind = scenario::ChunkKind::Environment;
        let Ok(before) = super::super::chunk_body(&editing.base, kind) else { return };
        editing.checkpoint();
        editing.new_map((20, 20), 0).unwrap();
        let after = super::super::chunk_body(&editing.base, kind).unwrap();
        assert_eq!(after, scenario::small::new_environment(), "a new manager's");
        assert!(editing.step_back(), "undone");
        assert_eq!(super::super::chunk_body(&editing.base, kind).unwrap(), before);
        std::fs::remove_file(&copy).unwrap();
    }

    /// The second side follows the picture's shape.
    #[test]
    fn the_second_side_follows_the_picture() {
        let picture = Picture { width: 200, height: 100, heights: Vec::new() };
        assert_eq!(second_side(150, &picture), 75);
    }
}
