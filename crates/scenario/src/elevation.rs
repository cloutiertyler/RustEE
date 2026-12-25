//! The scenario editor's elevation brush (`EESEAPaintElevation::Execute` 00598165 and
//! `FUN_00518cb8`; `notes/world.md` 1.7), applied to an unpacked map chunk in place.
//!
//! A dab sets a rectangle of vertices to one height (a flat plateau) and then limits the slope
//! ring by ring outward, each side sweeping until a ring changes nothing. Afterwards every tile
//! in the changed area gets its stored elevation (the lowest of its four corners) and its water
//! byte (0 dry, else 1 with the shoreline bits) recomputed, as the game saves them.
//!
//! Each height written that is below sea level, or that rises out of the sea, gives its vertex a
//! new colour byte (`EEMap::UpdateVertexColor` 0051183b): [`paint_shaded`] names the vertex, its
//! new height and the terrain whose colour set a dry vertex takes, and the caller, who holds the
//! colour sets and the mesh's noise, gives the byte. The de-cliffer and cliff painter the editor
//! runs after are the editor's (`crates/app/src/editor/ground.rs`, `notes/scenario-editor.md`
//! 4.3).

use crate::map::{Map, SIDE_MAX};
use crate::mesh::{Rows, rows_of};
use crate::{Error, index};

/// The map's height scale, `1/√6` as the original stores it: the `f32` just below the root
/// (`DAT_0082fd34`'s 0x3e5105eb is its half), one step under the nearest to it.
pub const SCALE: f32 = f32::from_bits(0x3ed1_05eb);
/// The levels the editor's picker accepts.
pub const LEVEL_MIN: i32 = -24;
pub const LEVEL_MAX: i32 = 40;
/// Heights this close to sea level snap to it when clamped.
const SNAP: f32 = 0.01;

/// The elevation tab's three radios (`EEUIFSEElevation` 00590734, `notes/scenario-editor.md`
/// 4.4). `Land`, "Paint Hills" (control 0x96, string 0x7701), raises or lowers to `level · s/2`
/// with slopes of `s` a tile. `Water`, "Paint Cliffs" (0x97, 0x7702), goes to `level · 2s` with
/// slopes of `4s`, a gentle beach first (below the sea at negative levels). `Paths`, "Paint
/// Cliff Paths" (0xa0, 0x7703), sets no height: it limits the rectangle's slopes to `s` and the
/// rings' to `4s`, so a path climbs a cliff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Land,
    Water,
    Paths,
}

/// A vertex whose colour byte the brush renews (`EEMap::UpdateVertexColor` 0051183b): where it
/// is, its new height, and, for a vertex at or above sea level, the terrain of the tile whose
/// colour set it takes (`None` when that tile is off the mesh).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade {
    pub x: u32,
    pub y: u32,
    pub height: f32,
    pub terrain: Option<u8>,
}

/// The map chunk's tiles and vertices, addressed by grid position.
struct Mesh<'b, 's> {
    body: &'b mut [u8],
    /// The map's width and height (`+0x1816f8`, `+0x1816f4`: the chunk's first two words).
    sides: (i64, i64),
    shade: &'s mut dyn FnMut(Shade) -> Option<u8>,
    tile_rows: Rows,
    vertex_rows: Rows,
    rows: u32,
    tile_bytes: u32,
    terrain_at: u32,
    vertices_at: u32,
    /// The ring counts at which the top and bottom sweeps changed their row's ends.
    corners: (i64, i64),
}

impl<'b, 's> Mesh<'b, 's> {
    fn new(
        body: &'b mut [u8],
        shade: &'s mut dyn FnMut(Shade) -> Option<u8>,
    ) -> Result<Mesh<'b, 's>, Error> {
        let (side_a, side_b, tile_players) = {
            let map = Map::parse(body)?;
            // The brush addresses tiles at a fixed stride, which doppelgangers break; only a
            // saved game holds them, and the editor works on scenarios.
            if map.doppelganger_count != 0 {
                return Err(Error::Unsupported);
            }
            (map.side_a, map.side_b, map.tile_players())
        };
        let tile_bytes = 4 + tile_players.div_ceil(2) * 4 + 4;
        let mut mesh = Mesh {
            body,
            sides: (i64::from(side_a), i64::from(side_b)),
            shade,
            tile_rows: Rows::new(),
            vertex_rows: Rows::new(),
            rows: side_a + side_b,
            tile_bytes,
            terrain_at: 0,
            vertices_at: 0,
            corners: (0, 0),
        };
        let tiles = rows_of(side_a, side_b, false, &mut mesh.tile_rows);
        let vertices = rows_of(side_a, side_b, true, &mut mesh.vertex_rows);
        mesh.terrain_at = 12 + tiles * tile_bytes + 8;
        mesh.vertices_at = mesh.terrain_at + tiles * 2;
        crate::mesh::check_heights(mesh.body, mesh.vertices_at, vertices)?;
        assert!(index(mesh.vertices_at) < mesh.body.len(), "vertices follow the terrain");
        assert!(mesh.rows <= 2 * SIDE_MAX, "a bounded grid");
        Ok(mesh)
    }

    fn vertex(&self, at: (i64, i64)) -> Option<u32> {
        let found = self.vertex_rows.cell(at);
        assert!(found.is_none_or(|v| v < self.vertex_rows.firsts[index(self.vertex_rows.count)]));
        assert_eq!(self.vertex_rows.count, self.rows + 1, "a vertex row more than tile rows");
        found
    }

    fn tile(&self, at: (i64, i64)) -> Option<u32> {
        let found = self.tile_rows.cell(at);
        assert!(found.is_none_or(|t| t < self.tile_rows.firsts[index(self.tile_rows.count)]));
        assert_eq!(self.tile_rows.count, self.rows, "a tile row per grid row");
        found
    }

    fn height(&self, vertex: u32) -> f32 {
        let at = index(self.vertices_at + vertex * 5);
        assert!(at + 5 <= self.body.len(), "a vertex of the chunk");
        let height = f32::from_le_bytes(self.body[at..at + 4].try_into().expect("four bytes"));
        assert!(height.is_finite(), "maps hold finite heights");
        height
    }

    fn set_height(&mut self, vertex: u32, height: f32) {
        assert!(height.is_finite(), "a height");
        let at = index(self.vertices_at + vertex * 5);
        self.body[at..at + 4].copy_from_slice(&height.to_le_bytes());
        assert_eq!(self.height(vertex).to_bits(), height.to_bits(), "written");
    }

    /// Writes vertex `at`'s height as `GETerrainMesh::SetZ` and its follow-ups do: a height
    /// below the sea, or one that leaves it, renews the vertex's colour byte
    /// (`EEMap::UpdateVertexColor`, from `RTSMap::PaintElevation` 00518cb8 and
    /// `RTSMap::ClampVertexStep` 00518090).
    fn write(&mut self, at: (i64, i64), vertex: u32, height: f32) {
        let before = self.height(vertex);
        self.set_height(vertex, height);
        if (before < 0.0 && height >= 0.0) || height < 0.0 {
            let terrain = if height >= 0.0 { self.shade_terrain(at) } else { None };
            let (x, y) = (u32::try_from(at.0).expect("on"), u32::try_from(at.1).expect("on"));
            if let Some(byte) = (self.shade)(Shade { x, y, height, terrain }) {
                self.body[index(self.vertices_at + vertex * 5 + 4)] = byte;
            }
        }
        assert_eq!(self.height(vertex).to_bits(), height.to_bits(), "written");
        assert!(self.vertex(at) == Some(vertex), "the vertex at its place");
    }

    /// The terrain whose colour set a dry vertex `(x, y)` takes (`EEMap::UpdateVertexColor`):
    /// the tile below and left of a chosen tile, else the chosen tile itself. The chosen tile is
    /// the vertex's own, but a vertex past the map's last tiles takes the tile back along the
    /// edge it lies beyond (both coordinates beyond the width, `x` beyond the height with `y`
    /// within the width, or `y` beyond the height with `x` within the width; signed compares).
    fn shade_terrain(&self, (x, y): (i64, i64)) -> Option<u8> {
        let (width, height) = self.sides;
        let (mut tx, mut ty) = (x, y);
        if self.tile((x, y)).is_none() {
            if width < y && width < x {
                (tx, ty) = (x - 1, y - 1);
            } else if height < x && y <= width {
                tx = x - 1;
            } else if height < y && x <= width {
                ty = y - 1;
            }
        }
        let tile = self.tile((tx - 1, ty - 1)).or_else(|| self.tile((tx, ty)))?;
        let terrain = self.body[index(self.terrain_at + tile * 2)];
        assert!(tx <= x && ty <= y, "the chosen tile is the vertex's or one back");
        assert!(x - tx <= 1 && y - ty <= 1, "one back at most");
        Some(terrain)
    }

    /// Brings vertex `v` within `k` of its neighbour `n` (`FUN_00518090`). With `k` zero it
    /// takes `n`'s height outright. Whether it changed.
    fn clamp(&mut self, v: (i64, i64), n: (i64, i64), k: f32) -> bool {
        let (Some(vertex), Some(neighbour)) = (self.vertex(v), self.vertex(n)) else {
            return false;
        };
        let (here, there) = (self.height(vertex), self.height(neighbour));
        assert!(k >= 0.0, "a slope is not negative");
        assert!(vertex != neighbour, "a vertex and another");
        if k == 0.0 {
            self.write(v, vertex, there);
            return true;
        }
        let diagonal = v.0 != n.0 && v.1 != n.1;
        #[allow(clippy::cast_possible_truncation, reason = "the original rounds to f32")]
        let reach = if diagonal { (core::f64::consts::SQRT_2 * f64::from(k)) as f32 } else { k };
        let clamped = if here < there {
            Some(there - reach).filter(|c| *c > here)
        } else {
            Some(there + reach).filter(|c| *c < here)
        };
        let Some(clamped) = clamped else { return false };
        let snapped = if -SNAP < clamped && clamped < SNAP { 0.0 } else { clamped };
        self.write(v, vertex, snapped);
        assert!(reach >= 0.0, "a slope limit");
        assert!((snapped - there).abs() <= reach + SNAP, "now within reach of its neighbour");
        true
    }

    /// The tile at `(x, y)`: its stored elevation becomes the lowest of its corners and its
    /// water byte 1 when that is under the sea, else 0.
    fn settle_tile(&mut self, (x, y): (i64, i64)) {
        let Some(tile) = self.tile((x, y)) else { return };
        let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
        let lowest = corners
            .iter()
            .filter_map(|c| self.vertex(*c))
            .map(|v| self.height(v))
            .fold(f32::INFINITY, f32::min);
        if !lowest.is_finite() {
            return;
        }
        let at = index(12 + tile * self.tile_bytes);
        self.body[at..at + 4].copy_from_slice(&lowest.to_le_bytes());
        self.body[index(self.terrain_at + tile * 2 + 1)] = u8::from(lowest < 0.0);
        assert!(lowest.is_finite(), "a lowest corner");
        assert!(at + 4 <= index(self.terrain_at), "inside the tiles");
    }

    /// The shoreline bits of underwater tile `(x, y)` (`ComputeShorelines`): 1, plus a bit for
    /// each dry neighbour on the map.
    fn shoreline(&mut self, (x, y): (i64, i64)) {
        let Some(tile) = self.tile((x, y)) else { return };
        let water = |mesh: &Mesh<'_, '_>, at: (i64, i64)| {
            mesh.tile(at).map(|t| mesh.body[index(mesh.terrain_at + t * 2 + 1)] != 0)
        };
        if water(self, (x, y)) != Some(true) {
            return;
        }
        let bits = [
            ((-1, 1), 4u8),
            ((1, 1), 8),
            ((-1, -1), 2),
            ((1, -1), 0x10),
            ((0, 1), 0xc),
            ((1, 0), 0x18),
            ((0, -1), 0x12),
            ((-1, 0), 6),
        ];
        let mut mask = 1u8;
        for ((dx, dy), bit) in bits {
            if water(self, (x + dx, y + dy)) == Some(false) {
                mask |= bit;
            }
        }
        self.body[index(self.terrain_at + tile * 2 + 1)] = mask;
        assert!(mask & 1 == 1, "an underwater tile keeps its flag");
        assert!(index(self.terrain_at + tile * 2 + 1) < index(self.vertices_at), "in the terrain");
    }
}

/// One dab of the brush on tile `(x, y)` with `radius`, to `level` in `mode`. Returns the
/// rectangle of tiles it changed, `(left, bottom, right, top)`, inclusive. The colour bytes are
/// left as they were; [`paint_shaded`] renews them.
pub fn paint(
    body: &mut [u8],
    dab: (u32, u32, u32),
    level: i32,
    mode: Mode,
) -> Result<(i64, i64, i64, i64), Error> {
    paint_shaded(body, dab, level, mode, &mut |_| None)
}

/// Every tile of the map settled after its heights were all set, as
/// `EESEACreateBlankMap::BuildMap_005957f7` does after a height file: each tile's stored
/// elevation (its lowest corner) and water byte, then the shoreline bits of each underwater
/// tile, over the whole grid. Returns how many tiles are under the sea.
pub fn settle_all(body: &mut [u8]) -> Result<u32, Error> {
    let mut keep = |_: Shade| None;
    let mut mesh = Mesh::new(body, &mut keep)?;
    let rows = i64::from(mesh.rows);
    for y in 0..rows {
        for x in 0..rows {
            mesh.settle_tile((x, y));
        }
    }
    let mut wet = 0u32;
    for y in 0..rows {
        for x in 0..rows {
            mesh.shoreline((x, y));
            let tile = mesh.tile((x, y));
            wet +=
                u32::from(tile.is_some_and(|t| mesh.body[index(mesh.terrain_at + t * 2 + 1)] != 0));
        }
    }
    assert!(rows <= 2 * i64::from(SIDE_MAX), "a bounded grid");
    assert!(i64::from(wet) <= rows * rows, "a tile at most once");
    Ok(wet)
}

/// [`paint`], with `shade` giving the colour byte of each vertex the original recolours (see
/// [`Shade`]), in the order the original writes them; `None` leaves the byte.
pub fn paint_shaded(
    body: &mut [u8],
    (x, y, radius): (u32, u32, u32),
    level: i32,
    mode: Mode,
    shade: &mut dyn FnMut(Shade) -> Option<u8>,
) -> Result<(i64, i64, i64, i64), Error> {
    if !(LEVEL_MIN..=LEVEL_MAX).contains(&level) || radius > SIDE_MAX {
        return Err(Error::Malformed);
    }
    let mut mesh = Mesh::new(body, shade)?;
    assert!((LEVEL_MIN..=LEVEL_MAX).contains(&level), "a level the picker offers");
    // `EESEAPaintElevation::Execute` 00598165: the target (`level` times 0x3e5105eb or
    // 0x3f5105eb), the inner slope, the rings' slope (0x3ed105eb or 0x3fd105eb) and ramp.
    #[allow(clippy::cast_precision_loss, reason = "small levels")]
    let (target, inner, slope, ramp) = match mode {
        Mode::Land => (Some(level as f32 * (SCALE / 2.0)), 0.0, SCALE, 1.0),
        Mode::Water => {
            let target = level as f32 * (2.0 * SCALE);
            (Some(target), 0.0, 4.0 * SCALE, if target >= 4.0 * SCALE { 0.26 } else { 0.4 })
        }
        Mode::Paths => (None, SCALE, 4.0 * SCALE, 1.0),
    };
    let (cx, cy, r) = (i64::from(x), i64::from(y), i64::from(radius));
    let rect = (cx - r, cy - r, cx + r, cy + r);
    inner_pass(&mut mesh, rect, target, inner);
    let changed = outer_rings(&mut mesh, rect, (slope, ramp));
    let (left, bottom, right, top) = changed;
    for ty in bottom - 1..=top + 1 {
        for tx in left - 1..=right + 1 {
            mesh.settle_tile((tx, ty));
        }
    }
    for ty in bottom - 1..=top + 1 {
        for tx in left - 1..=right + 1 {
            mesh.shoreline((tx, ty));
        }
    }
    assert!(left <= right && bottom <= top, "a rectangle");
    assert!(target.is_none_or(f32::is_finite), "a target height");
    Ok(changed)
}

/// The rectangle's vertices, rows from the top down (`RTSMap::PaintElevation` 00518cb8). With a
/// `target`, the first vertex on the mesh is set to it; each vertex but the top left corner is
/// then clamped within `inner` of the neighbours already visited (with `inner` zero, copied
/// from them, so all end at `target`). The first vertex set has no visited neighbour on the
/// mesh, so its clamps change nothing.
fn inner_pass(
    mesh: &mut Mesh<'_, '_>,
    (x0, y0, x1, y1): (i64, i64, i64, i64),
    target: Option<f32>,
    inner: f32,
) {
    let mut unset = target.is_some();
    assert!(target.is_none_or(f32::is_finite), "a target height");
    assert!(inner >= 0.0, "a slope limit or a copy");
    for y in (y0..=y1 + 1).rev() {
        for x in x0..=x1 + 1 {
            let Some(vertex) = mesh.vertex((x, y)) else { continue };
            if let (true, Some(target)) = (unset, target) {
                mesh.write((x, y), vertex, target);
                unset = false;
            }
            if y == y1 + 1 {
                if x != x0 {
                    mesh.clamp((x, y), (x - 1, y), inner);
                }
            } else if x == x0 {
                mesh.clamp((x, y), (x, y + 1), inner);
                mesh.clamp((x, y), (x + 1, y + 1), inner);
            } else {
                mesh.clamp((x, y), (x - 1, y + 1), inner);
                mesh.clamp((x, y), (x - 1, y), inner);
                mesh.clamp((x, y), (x, y + 1), inner);
            }
        }
    }
    assert!(x0 <= x1 + 1 && y0 <= y1 + 1, "a rectangle of vertices");
    assert!(
        target.is_none()
            || inner != 0.0
            || mesh.vertex((x0, y1 + 1)).is_none()
            || Some(mesh.height(mesh.vertex((x0, y1 + 1)).expect("on"))) == target
    );
}

/// The slope of ring `k`: steeper ring by ring up to `slope` (`floor(1 / ramp)` rings).
fn ring_slope(k: i64, (slope, ramp): (f32, f32)) -> f32 {
    #[allow(clippy::cast_possible_truncation, reason = "a few rings")]
    let gentle = (1.0 / ramp) as i64;
    #[allow(clippy::cast_precision_loss, reason = "a few rings")]
    let value = if k < gentle { (k as f32 * slope) * ramp } else { slope };
    assert!(value > 0.0, "a positive slope");
    assert!(value <= slope, "never steeper than the slope");
    value
}

/// The four sweeps outward; returns the changed rectangle of tiles.
fn outer_rings(
    mesh: &mut Mesh<'_, '_>,
    (x0, y0, x1, y1): (i64, i64, i64, i64),
    slopes: (f32, f32),
) -> (i64, i64, i64, i64) {
    mesh.corners = (0, 0);
    let limit = i64::from(mesh.rows) + 2;
    assert!(slopes.0 > 0.0 && slopes.1 > 0.0, "a slope and a ramp");
    assert!(x0 <= x1 && y0 <= y1, "a rectangle of tiles");
    let sweep = |mesh: &mut Mesh<'_, '_>, horizontal: bool, sign: i64| {
        let mut k = 1;
        while k <= limit {
            let slope = ring_slope(k, slopes);
            let changed = if horizontal {
                row_ring(mesh, (x0, y0, x1, y1), (k, sign), slope)
            } else {
                column_ring(mesh, (x0, y0, x1, y1), (k, sign), slope)
            };
            let bound = if horizontal {
                0
            } else if sign < 0 {
                mesh.corners.0
            } else {
                mesh.corners.1
            };
            if !changed && k >= bound {
                break;
            }
            k += 1;
        }
        k
    };
    let top = y1 + sweep(mesh, true, 1);
    let bottom = y0 - sweep(mesh, true, -1);
    let left = x0 - sweep(mesh, false, -1).max(mesh.corners.0);
    let right = x1 + sweep(mesh, false, 1).max(mesh.corners.1);
    assert!(top > y1 && bottom < y0, "rows beyond the rectangle");
    assert!(mesh.corners.0 >= 0 && mesh.corners.1 >= 0, "ring counts");
    assert!(left < x0 && right > x1, "columns beyond the rectangle");
    (left, bottom, right, top)
}

/// Ring `k` of the top (`sign` 1, row `y1 + 1 + k`) or bottom (`sign` −1, row `y0 − k`) sweep.
fn row_ring(
    mesh: &mut Mesh<'_, '_>,
    (x0, y0, x1, y1): (i64, i64, i64, i64),
    (k, sign): (i64, i64),
    slope: f32,
) -> bool {
    let y = if sign > 0 { y1 + 1 + k } else { y0 - k };
    let inward = -sign;
    assert!(sign == 1 || sign == -1, "a side");
    assert!(slope > 0.0, "a slope limit");
    let (first, last) = (x0 - k, x1 + 1 + k);
    let mut changed = false;
    for x in first..=last {
        let neighbour = if x == first {
            (x + 1, y + inward)
        } else if x == last {
            (x - 1, y + inward)
        } else {
            (x, y + inward)
        };
        if mesh.clamp((x, y), neighbour, slope) {
            changed = true;
            if x == first {
                mesh.corners.0 = mesh.corners.0.max(k);
            } else if x == last {
                mesh.corners.1 = mesh.corners.1.max(k);
            }
        }
    }
    assert!(first < last, "a row wider than the rectangle");
    let limit = i64::from(mesh.rows) + 2;
    assert!(mesh.corners.0 <= limit && mesh.corners.1 <= limit, "corners from rings on the map");
    changed
}

/// Ring `k` of the left (`sign` −1, column `x0 − k`) or right (`sign` 1, column `x1 + 1 + k`)
/// sweep, from the top row down.
fn column_ring(
    mesh: &mut Mesh<'_, '_>,
    (x0, y0, x1, y1): (i64, i64, i64, i64),
    (k, sign): (i64, i64),
    slope: f32,
) -> bool {
    let x = if sign > 0 { x1 + 1 + k } else { x0 - k };
    let inward = -sign;
    assert!(sign == 1 || sign == -1, "a side");
    assert!(k >= 1, "rings from one");
    let (top, bottom) = (y1 + 1 + k, y0 - k);
    let mut changed = false;
    for y in (bottom..=top).rev() {
        let neighbour = if y == top {
            (x + inward, y - 1)
        } else if y == bottom {
            (x + inward, y + 1)
        } else {
            (x + inward, y)
        };
        changed |= mesh.clamp((x, y), neighbour, slope);
    }
    assert!(bottom < top, "a column taller than the rectangle");
    assert!(slope > 0.0, "a slope limit");
    changed
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// The brush's constants are the original's words: the hills' half scale 0x3e5105eb, the
    /// cliffs' double 0x3f5105eb and the slopes 0x3ed105eb and 0x3fd105eb (00598165).
    #[test]
    fn the_scale_gives_the_originals_words() {
        assert_eq!((SCALE / 2.0).to_bits(), 0x3e51_05eb, "a hill's level");
        assert_eq!((2.0 * SCALE).to_bits(), 0x3f51_05eb, "a cliff's level");
        assert_eq!(SCALE.to_bits(), 0x3ed1_05eb, "a hill's slope");
        assert_eq!((4.0 * SCALE).to_bits(), 0x3fd1_05eb, "a cliff's slope");
    }

    /// A flat map chunk of `side × side` tiles with no players' data, every height `height`.
    fn flat(side: u32, height: f32) -> Vec<u8> {
        let (tiles, vertices) = crate::map::cell_counts(side, side).unwrap();
        let mut body = Vec::new();
        for word in [side, side, 0] {
            body.extend_from_slice(&word.to_le_bytes());
        }
        for _ in 0..tiles {
            body.extend_from_slice(&height.to_le_bytes());
            body.extend_from_slice(&0u32.to_le_bytes());
        }
        body.extend_from_slice(&side.to_le_bytes());
        body.extend_from_slice(&side.to_le_bytes());
        for _ in 0..tiles {
            body.extend_from_slice(&[3, 0]);
        }
        for _ in 0..vertices {
            body.extend_from_slice(&height.to_le_bytes());
            body.push(0);
        }
        for word in [0u32, 3, 0, 0] {
            body.extend_from_slice(&word.to_le_bytes());
        }
        body
    }

    fn heights(body: &[u8]) -> Vec<(u32, u32, f32)> {
        let map = Map::parse(body).unwrap();
        let mut found = Vec::new();
        map.vertices(&mut |v| found.push((v.x, v.y, v.height)));
        found
    }

    /// Settling a whole map (005957f7's passes after a height file): a flat map under the sea
    /// has every tile wet with its lowest corner stored, and the same map above it none.
    #[test]
    fn settling_a_whole_map_marks_its_water() {
        let mut body = flat(6, -1.0);
        let (tiles, _) = crate::map::cell_counts(6, 6).unwrap();
        assert_eq!(settle_all(&mut body).unwrap(), tiles, "every tile under the sea");
        let map = Map::parse(&body).unwrap();
        let mut lowest = Vec::new();
        map.tiles(&mut |t| lowest.push(t.elevation));
        assert!(lowest.iter().all(|h| *h == -1.0), "the lowest corner stored");
        let mut dry = flat(6, 1.0);
        assert_eq!(settle_all(&mut dry).unwrap(), 0, "none above it");
    }

    /// A land dab of level 4 on a flat map: the rectangle's vertices reach `4 · s/2` exactly,
    /// every vertex is within one slope `s` (times √2 diagonally) of its neighbours, nothing
    /// rises above the plateau, and every tile stores its lowest corner.
    #[test]
    fn a_land_dab_makes_a_plateau_with_limited_slopes() {
        let mut body = flat(20, 0.0);
        let changed = paint(&mut body, (20, 20, 1), 4, Mode::Land).unwrap();
        let target = 4.0 * (SCALE / 2.0);
        let all = heights(&body);
        let at = |x: u32, y: u32| all.iter().find(|v| (v.0, v.1) == (x, y)).map(|v| v.2);
        for y in 19..=22 {
            for x in 19..=22 {
                assert_eq!(at(x, y), Some(target), "({x}, {y}) on the plateau");
            }
        }
        for (x, y, h) in &all {
            assert!(*h <= target && *h >= 0.0, "between the sea and the plateau");
            if let Some(right) = at(x + 1, *y) {
                assert!((h - right).abs() <= SCALE + 1e-5, "a limited slope at ({x}, {y})");
            }
        }
        assert!(changed.0 < 19 && changed.2 > 21, "the rings reach past the rectangle");
        let map = Map::parse(&body).unwrap();
        map.tiles(&mut |t| {
            let corners = [(t.x, t.y), (t.x + 1, t.y), (t.x, t.y + 1), (t.x + 1, t.y + 1)];
            let lowest = corners.iter().filter_map(|(x, y)| at(*x, *y)).fold(f32::MAX, f32::min);
            assert_eq!(t.elevation, lowest, "tile ({}, {}) stores its lowest corner", t.x, t.y);
        });
    }

    /// A water dab of level −1 sinks the rectangle to `−2s`, marks its tiles underwater with
    /// shoreline bits where they border dry land, and an out-of-range level is refused.
    #[test]
    fn a_water_dab_floods_and_marks_the_shore() {
        let mut body = flat(20, 0.5);
        paint(&mut body, (20, 20, 2), -1, Mode::Water).unwrap();
        let map = Map::parse(&body).unwrap();
        let mut wet = 0;
        let mut shore = 0;
        map.terrain(&mut |t| {
            wet += u32::from(t.variant != 0);
            shore += u32::from(t.variant > 1);
            assert!(t.variant == 0 || t.variant & 1 == 1, "a water byte is 0 or 1 plus bits");
        });
        assert!(wet >= 25, "the dab's tiles are underwater: {wet}");
        assert!(shore > 0, "some border dry land");
        assert!(heights(&body).iter().any(|v| v.2 == -2.0 * SCALE), "the bottom");
        assert_eq!(paint(&mut body, (20, 20, 1), 41, Mode::Land), Err(Error::Malformed));
    }

    /// Every vertex's colour byte, by `(x, y)`.
    fn shades(body: &[u8]) -> Vec<((u32, u32), u8)> {
        let mut found = Vec::new();
        Map::parse(body).unwrap().vertices(&mut |v| found.push(((v.x, v.y), v.shade)));
        found
    }

    /// Cliff paths on a flat map with a wall (column 20 of vertices six scales up): the dab sets
    /// no height of its own, but within the rectangle each vertex ends within one scale of its
    /// left neighbour, as the inner pass clamps it against the vertices it visited first; the
    /// wall's top-left corner, which the pass never clamps, keeps its height; nothing rises
    /// above the wall or sinks below the plain.
    #[test]
    fn cliff_paths_limit_the_slope_without_a_target() {
        let mut body = flat(20, 0.0);
        let mut wall = Vec::new();
        Map::parse(&body).unwrap().vertices(&mut |v| wall.push((v.x, v.y)));
        let high = 6.0 * SCALE;
        {
            let mut no_shade = |_: Shade| None;
            let mut mesh = Mesh::new(&mut body, &mut no_shade).unwrap();
            for (x, y) in wall.iter().filter(|(x, _)| *x == 20) {
                let vertex = mesh.vertex((i64::from(*x), i64::from(*y))).unwrap();
                mesh.set_height(vertex, high);
            }
        }
        paint(&mut body, (20, 20, 2), 0, Mode::Paths).unwrap();
        let all = heights(&body);
        let at = |x: u32, y: u32| all.iter().find(|v| (v.0, v.1) == (x, y)).map(|v| v.2).unwrap();
        assert_eq!(at(18, 23), 0.0, "the corner the pass starts from is not clamped");
        for y in 18..=23 {
            for x in 19..=23 {
                let step = (at(x, y) - at(x - 1, y)).abs();
                assert!(step <= SCALE + 1e-6, "({x}, {y}) within a scale of its left: {step}");
            }
        }
        assert!(at(20, 20) < high, "the wall is cut down inside the rectangle");
        assert!(all.iter().all(|v| (0.0..=high).contains(&v.2)), "between the plain and wall");
    }

    /// Cliff paths on a flat map change no height and no colour byte.
    #[test]
    fn cliff_paths_on_a_flat_map_change_nothing() {
        let mut body = flat(20, 0.25);
        let before = body.clone();
        let mut calls = 0u32;
        paint_shaded(&mut body, (20, 20, 3), 0, Mode::Paths, &mut |_| {
            calls += 1;
            Some(9)
        })
        .unwrap();
        assert_eq!(body, before, "nothing to limit");
        assert_eq!(calls, 0, "no height written below or out of the sea");
    }

    /// The colour bytes (`EEMap::UpdateVertexColor`): sinking dry land below the sea renews
    /// every vertex that goes under, with no terrain asked (the water's set is by depth), and
    /// leaves the dry ones; raising it back out renews the vertices that leave the sea, each
    /// with the terrain of the tile below and left of it (terrain 3 on this map).
    #[test]
    fn writes_below_or_out_of_the_sea_renew_the_colour_byte() {
        let mut body = flat(20, 0.5);
        let mut sunk = Vec::new();
        paint_shaded(&mut body, (20, 20, 2), -1, Mode::Water, &mut |shade| {
            assert!(shade.height < 0.0, "only wet vertices while sinking");
            assert_eq!(shade.terrain, None, "the water's set needs no terrain");
            sunk.push((shade.x, shade.y));
            Some(200)
        })
        .unwrap();
        let after = shades(&body);
        let wet: Vec<_> = heights(&body).iter().filter(|v| v.2 < 0.0).map(|v| (v.0, v.1)).collect();
        assert!(wet.len() >= 36, "the rectangle and more went under: {}", wet.len());
        for (at, shade) in &after {
            assert_eq!(*shade == 200, wet.contains(at), "{at:?}: renewed exactly when wet");
        }
        assert!(wet.iter().all(|at| sunk.contains(at)), "every wet vertex was shaded");
        let mut raised = Vec::new();
        paint_shaded(&mut body, (20, 20, 6), 2, Mode::Land, &mut |shade| {
            assert!(shade.height >= 0.0, "nothing stays under a dab to level 2");
            assert_eq!(shade.terrain, Some(3), "the flat map's terrain");
            raised.push((shade.x, shade.y));
            Some(7)
        })
        .unwrap();
        assert!(wet.iter().all(|at| raised.contains(at)), "every wet vertex left the sea");
        let renewed = shades(&body).iter().filter(|(_, s)| *s == 7).count();
        assert_eq!(renewed, wet.len(), "only the vertices that left the sea were renewed");
    }
}
