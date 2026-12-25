//! Cliffs (`notes/world.md` 1.8): which tiles are cliff faces, class 9, that nothing on land
//! may cross, and which cliff terrain each face is drawn with.
//!
//! The original never stores cliffs. Restoring a map (`EEMap::Restore` 0051241d) repaints every
//! tile whose terrain is itself a cliff with the map's default terrain, then the cliff painter
//! (`PaintCliffs_00512fb0`) finds the faces again from the heights: a tile whose highest corner
//! is at least the height scale up and whose corners span at least 1.5 scales is a face, and
//! the four tiles meeting at its low corner are painted with the cliff set's terrains, chosen
//! by which way the ground faces. A second pass makes a face of every tile that has at least
//! three cliff-painted (or missing) tiles among itself and its three low neighbours. So a
//! map's cliffs are a function of its heights, its non-cliff terrain and its cliff set.
//!
//! The painter lives in the engine crate, beside the map, because random maps
//! (`random_map`) paint cliffs before the world exists, and that crate cannot reach `game`.

use crate::map::{Map, TILE_CLASS_CLIFF};
use crate::random::Random;
use crate::scalar::X87;

/// A cliff set (`dbcliffterrain`, copied into the cliff object by `EECliffTerrainTable::Load`
/// 004d5c0a): its faces are drawn with the terrains `first..=last` (`dbterrain` positions,
/// `+0x14` and `+0x18`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliffSet {
    pub first: u8,
    pub last: u8,
}

/// The map's height scale, 1/√6 (`+0x1816d8`, `DAT_0082c550`).
pub(crate) const SCALE: f32 = 0.408_248_28;
/// The face test's slope (`DAT_0082c4fc`) and its allowance (`DAT_00827ac0`).
const RELIEF_SCALES: f32 = 1.5;
const RELIEF_ALLOWANCE: f32 = 0.000_1;
/// The noise table's side: 32 × 32 terrain draws, repeating across the map.
const NOISE_SIDE: u32 = 32;
/// The vertex rows a map has at most: `SIDE_MAX + 1`.
const VERTEX_ROWS_MAX: usize = crate::map::SIDE_MAX as usize + 1;
/// How far a face's averaged normal may lean toward one of the two facing directions and still
/// count as facing it: `1 − dot ≥ 0.075` (`DAT_0082c564`, `DAT_008254dc`).
const FACING_SLACK: f32 = 0.075;
/// The vertical part of every vertex normal before it is quantized (`ComputeVertexNormal`).
const NORMAL_Z: f32 = 5.0;
/// `√2 / 2` as `ComputeVertexNormal` weighs the diagonal neighbours (`DAT_10096564`).
const DIAGONAL_WEIGHT: f32 = 0.707_106_77;

const _: () = assert!(SCALE.to_bits() == 0x3ed1_05eb, "the stored 1/√6");
const _: () = assert!(NOISE_SIDE.is_power_of_two());

/// Each vertex row's columns `low..=high`, as the mesh holds them; `None` past the last row.
struct Rows {
    spans: [(u32, u32); VERTEX_ROWS_MAX],
    count: u32,
}

impl Rows {
    fn of(map: &Map<'_>) -> Rows {
        let (side_a, side_b) = map.dimensions();
        let mut rows = Rows { spans: [(u32::MAX, 0); VERTEX_ROWS_MAX], count: 0 };
        let walked = scenario::map::for_each_vertex(side_a, side_b, &mut |x, y| {
            let span = &mut rows.spans[crate::map::index(y)];
            *span = (span.0.min(x), span.1.max(x));
            rows.count = rows.count.max(y + 1);
        });
        assert!(walked.is_ok(), "a loaded map has valid sides");
        assert_eq!(rows.count, map.side() + 1, "one vertex row more than tile rows");
        rows
    }

    /// The height of vertex `(x, y)` if the mesh holds it.
    fn height(&self, map: &Map<'_>, x: i64, y: i64) -> Option<f32> {
        let row = u32::try_from(y).ok().filter(|y| *y < self.count)?;
        let (low, high) = self.spans[crate::map::index(row)];
        let column = u32::try_from(x).ok().filter(|x| (low..=high).contains(x))?;
        let height = map.vertex_height(column, row);
        assert!(height.is_some(), "a mesh vertex lies on the grid");
        assert!(low <= high, "a row holds vertices");
        height
    }
}

/// The face test's relief, `1.5 × scale − 0.0001` stored as `f32` (`local_4c`).
fn face_relief() -> f32 {
    let relief = (X87::load(SCALE) * RELIEF_SCALES - RELIEF_ALLOWANCE).store();
    assert!(relief > 0.612 && relief < 0.613, "one and a half scales");
    assert!(relief < RELIEF_SCALES * SCALE, "less the allowance");
    relief
}

/// `EEMap::Restore`'s terrain pass (0051241d), then its closing call of the cliff painter over
/// the whole map. `classes[t]` is the class of terrain position `t`; a tile painted with a
/// cliff terrain (class 9) is repainted with `default_terrain` and given its class, so only the
/// painter decides where faces are.
pub fn restore(map: &mut Map<'_>, classes: &[u8], default_terrain: u8, cliffs: CliffSet) {
    restore_noting(map, (classes, default_terrain), cliffs, &mut |_, _| {});
}

/// [`restore`], telling `faces` of each face the painter paints around ([`paint_noting`]).
pub fn restore_noting(
    map: &mut Map<'_>,
    (classes, default_terrain): (&[u8], u8),
    cliffs: CliffSet,
    faces: &mut dyn FnMut(u32, u32),
) {
    let default_class = classes.get(usize::from(default_terrain)).copied().unwrap_or(0);
    assert!(!classes.is_empty(), "a map has terrains");
    let side = map.side();
    for x in 0..side {
        for y in 0..side {
            let Some(tile) = map.tile(x, y) else { continue };
            if classes.get(usize::from(tile.terrain)) == Some(&TILE_CLASS_CLIFF) {
                assert!(map.set_terrain(x, y, default_terrain));
                assert!(map.classify(x, y, default_class));
            }
        }
    }
    paint_noting(map, cliffs, ((0, side), (0, side)), faces);
}

/// The 32 × 32 terrains the painter draws for faces that face neither way: a fresh generator
/// whose state is then cleared to 0, each draw `first + Generate(0, last − first)`, row after
/// row (`URandomIntegers::Generate`).
fn noise(cliffs: CliffSet) -> [u8; (NOISE_SIDE * NOISE_SIDE) as usize] {
    let mut random = Random::with_state(0);
    let mut table = [cliffs.first; (NOISE_SIDE * NOISE_SIDE) as usize];
    let span = i32::from(cliffs.last) - i32::from(cliffs.first);
    for terrain in &mut table {
        let drawn = i32::from(cliffs.first) + random.integer(0, span.max(0));
        *terrain = u8::try_from(drawn).expect("between two terrain positions");
    }
    assert!(table.iter().all(|t| *t >= cliffs.first && *t <= cliffs.last.max(cliffs.first)));
    assert_ne!(random.state(), 0, "the generator moved");
    table
}

/// The cliff painter (`PaintCliffs_00512fb0`) over tiles `xs.0..xs.1` by `ys.0..ys.1`.
///
/// First pass, columns outer and rows inner: a tile whose highest corner is at least the
/// height scale and whose corners span at least [`face_relief`] becomes a face (class 9,
/// through the depth rule), and it and the tiles left of it, below it and below-left are
/// painted with a cliff terrain ([`face_terrain`]). Second pass, over the same tiles: a tile
/// not yet a face becomes one when at least three of itself, its left, lower and lower-left
/// neighbours are missing or painted with a terrain of the set. The colour bytes the original
/// also writes around each face (`FUN_00512dfb`) are the chunk's, not the map's: [`paint_noting`]
/// reports the faces for them.
pub fn paint(map: &mut Map<'_>, cliffs: CliffSet, xs: (u32, u32), ys: (u32, u32)) {
    paint_noting(map, cliffs, (xs, ys), &mut |_, _| {});
}

/// The scenario editor's de-cliffer (`EEMap::RemoveShallowCliffs_0051357b`), run after an
/// elevation dab over tiles `xs.0..xs.1` by `ys.0..ys.1`, columns outer: a face (class 9)
/// whose corners now span less than `f32(1.5 × scale)` (no allowance, unlike the painter's
/// test) is repainted with the map's default terrain as a brushed tile is (`FUN_00512d13`: the
/// tile and those left of it, below it and below-left, each on the map, take `default_terrain`)
/// and given `default_class` through the depth rule. `repainted` hears each such tile, whose
/// colour bytes the original then rewrites (`FUN_00512dfb`). The original's bounds are
/// unsigned, so a caller with a negative start runs nothing. Returns how many it repainted.
pub fn decliff(
    map: &mut Map<'_>,
    (default_terrain, default_class): (u8, u8),
    (xs, ys): ((u32, u32), (u32, u32)),
    repainted: &mut dyn FnMut(u32, u32),
) -> u32 {
    let relief = (X87::load(SCALE) * RELIEF_SCALES).store();
    assert!(relief > face_relief(), "the de-cliffer's bound has no allowance");
    let (side, mut count) = (map.side(), 0);
    for x in xs.0..xs.1.min(side) {
        for y in ys.0..ys.1.min(side) {
            let Some(tile) = map.tile(x, y) else { continue };
            let corners = map.corners(x, y);
            let (mut low, mut high) = (corners[0], corners[0]);
            for height in [corners[2], corners[1], corners[3]] {
                low = if height < low { height } else { low };
                high = if height > high { height } else { high };
            }
            if !(X87::load(high) - low < relief && tile.class == TILE_CLASS_CLIFF) {
                continue;
            }
            for (tx, ty) in [(x.wrapping_sub(1), y.wrapping_sub(1)), (x.wrapping_sub(1), y)] {
                map.set_terrain(tx, ty, default_terrain);
            }
            for (tx, ty) in [(x, y.wrapping_sub(1)), (x, y)] {
                map.set_terrain(tx, ty, default_terrain);
            }
            assert!(map.classify(x, y, default_class), "an on-map tile is classified");
            repainted(x, y);
            count += 1;
        }
    }
    assert!(count <= side * side, "a tile at most once");
    count
}

/// [`paint`], telling `faces` of each face pass one paints around, at the face's own tile
/// (the original rewrites the colour bytes of the tiles `x − 1..=x` by `y − 1..=y` there with
/// the cliff set's first terrain's type, `FUN_00512dfb`).
pub fn paint_noting(
    map: &mut Map<'_>,
    cliffs: CliffSet,
    (xs, ys): ((u32, u32), (u32, u32)),
    faces: &mut dyn FnMut(u32, u32),
) {
    assert!(map.side() > 0, "a map with tiles");
    let rows = Rows::of(map);
    let table = noise(cliffs);
    let (relief, side) = (face_relief(), map.side());
    for x in xs.0..xs.1.min(side) {
        for y in ys.0..ys.1.min(side) {
            if map.tile(x, y).is_none() {
                continue;
            }
            let corners = map.corners(x, y);
            let (mut low, mut high) = (corners[0], corners[0]);
            for height in [corners[2], corners[1], corners[3]] {
                low = if height < low { height } else { low };
                high = if height > high { height } else { high };
            }
            if high < SCALE || X87::load(high) - low < relief {
                continue;
            }
            assert!(map.classify(x, y, TILE_CLASS_CLIFF));
            for (tx, ty) in [(x.wrapping_sub(1), y.wrapping_sub(1)), (x.wrapping_sub(1), y)] {
                paint_face(map, &rows, cliffs, &table, (tx, ty));
            }
            for (tx, ty) in [(x, y.wrapping_sub(1)), (x, y)] {
                paint_face(map, &rows, cliffs, &table, (tx, ty));
            }
            faces(x, y);
        }
    }
    for x in xs.0..xs.1.min(side) {
        for y in ys.0..ys.1.min(side) {
            if map.tile(x, y).is_some_and(|t| t.class != TILE_CLASS_CLIFF)
                && cliff_neighbours(map, cliffs, x, y) > 2
            {
                assert!(map.classify(x, y, TILE_CLASS_CLIFF));
            }
        }
    }
    assert!(map.side() == side, "painting keeps the map's shape");
}

/// How many of tile `(x, y)` and its neighbours `(x − 1, y)`, `(x, y − 1)` and `(x − 1, y − 1)`
/// are off the map or painted with one of the set's terrains: the second pass's count.
fn cliff_neighbours(map: &Map<'_>, cliffs: CliffSet, x: u32, y: u32) -> u32 {
    let mut count = 0;
    let near = [(x, y), (x.wrapping_sub(1), y), (x, y.wrapping_sub(1))];
    for (nx, ny) in near.into_iter().chain([(x.wrapping_sub(1), y.wrapping_sub(1))]) {
        let cliff =
            map.tile(nx, ny).is_none_or(|t| (cliffs.first..=cliffs.last).contains(&t.terrain));
        count += u32::from(cliff);
    }
    assert!(count <= 4, "four tiles");
    assert!(cliffs.first <= cliffs.last || count < 4 || map.tile(x, y).is_none(), "an empty set");
    count
}

/// Paints tile `at`, when it is on the map, with the cliff terrain its corners' averaged normal
/// picks ([`face_terrain`]).
fn paint_face(map: &mut Map<'_>, rows: &Rows, cliffs: CliffSet, table: &[u8], at: (u32, u32)) {
    let (x, y) = at;
    if map.tile(x, y).is_none() {
        return;
    }
    let terrain = face_terrain(map, rows, cliffs, table, (x, y));
    assert!(terrain >= cliffs.first.min(cliffs.last), "a terrain of the set");
    assert!(map.set_terrain(x, y, terrain));
}

/// The terrain of face tile `(x, y)`: the mean of its four corners' quantized normals
/// (`ComputeVertexNormal`, `GetQuantizedVersion`) faces "down the rows" `(0, −1, 1)` → the
/// set's first terrain; failing that, "up the columns" `(1, 0, 1)` → its last; otherwise the
/// noise table's entry for `(x mod 32, y mod 32)`.
fn face_terrain(
    map: &Map<'_>,
    rows: &Rows,
    cliffs: CliffSet,
    table: &[u8],
    (x, y): (u32, u32),
) -> u8 {
    let (x, y) = (i64::from(x), i64::from(y));
    let mut sum = [X87::load(0.0), X87::load(0.0), X87::load(0.0)];
    let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
    for (corner, (vx, vy)) in corners.into_iter().enumerate() {
        let normal = quantized(vertex_normal(map, rows, vx, vy));
        // The original keeps the x sum on the stack, stores y after each addition, and z after
        // each but the last.
        sum[0] = sum[0] + normal[0];
        sum[1] = X87::load((sum[1] + normal[1]).store());
        sum[2] = sum[2] + normal[2];
        if corner < 3 {
            sum[2] = X87::load(sum[2].store());
        }
    }
    let mean = [(sum[0] * 0.25).store(), (sum[1] * 0.25).store()];
    let mean_z = sum[2] * 0.25;
    let facing = |toward: [f32; 3]| {
        let dot = X87::load(toward[0]) * mean[0] + X87::load(toward[1]) * mean[1];
        let dot = dot + X87::load(toward[2]) * mean_z;
        X87::load(1.0) - dot < FACING_SLACK
    };
    let index = (y % i64::from(NOISE_SIDE)) + (x % i64::from(NOISE_SIDE)) * i64::from(NOISE_SIDE);
    let terrain = if facing(normalized([0.0, -1.0, 1.0])) {
        cliffs.first
    } else if facing(normalized([1.0, 0.0, 1.0])) {
        cliffs.last
    } else {
        table[usize::try_from(index).expect("a table cell")]
    };
    assert!(x >= 0 && y >= 0, "a tile of the map");
    assert!(mean_z > 0.0, "the mean normal points up");
    terrain
}

/// Every mesh vertex's quantized normal, as the terrain mesh keeps it for the lights
/// (`GETerrainMesh::ComputeVertexNormal` 10038fde, then `GEVector::GetQuantizedVersion`), to
/// `found` with the vertex's `(x, y)`, row by row. The minimap shades its terrain by them
/// (`MiniMapTerrainColorAt_00514c21`). Returns the vertices walked.
pub fn vertex_normals(map: &Map<'_>, found: &mut dyn FnMut(u32, u32, [f32; 3])) -> u32 {
    let rows = Rows::of(map);
    let mut walked = 0u32;
    for row in 0..rows.count {
        let (low, high) = rows.spans[crate::map::index(row)];
        if low > high {
            continue;
        }
        for column in low..=high {
            let normal = quantized(vertex_normal(map, &rows, i64::from(column), i64::from(row)));
            found(column, row, normal);
            walked += 1;
        }
    }
    assert!(walked > 0, "a mesh has vertices");
    assert!(rows.count == map.side() + 1, "every vertex row");
    walked
}

/// Vertex `(x, y)`'s normal before quantizing (`GETerrainMesh::ComputeVertexNormal` 10038fde):
/// from the height differences across it, the diagonals weighed by `√2 / 2`, over a vertical
/// part of 5; a neighbour the mesh lacks counts as the vertex's own height.
fn vertex_normal(map: &Map<'_>, rows: &Rows, x: i64, y: i64) -> [f32; 3] {
    let own = rows.height(map, x, y).expect("a face's corners are mesh vertices");
    let at = |dx: i64, dy: i64| rows.height(map, x + dx, y + dy).unwrap_or(own);
    let (up_left, up, up_right) = (at(-1, 1), at(0, 1), at(1, 1));
    let (down_left, down, down_right) = (at(-1, -1), at(0, -1), at(1, -1));
    let (left, right) = (at(-1, 0), at(1, 0));
    let across = (X87::load(down_left) - up_right).store();
    let along = (X87::load(down) - up).store();
    let other = (X87::load(up_left) - down_right).store();
    let across = (X87::load(across) * DIAGONAL_WEIGHT).store();
    let normal_x = (X87::load(left) - right + across + X87::load(other) * DIAGONAL_WEIGHT).store();
    let normal_y = (X87::load(across) + along - X87::load(other) * DIAGONAL_WEIGHT).store();
    assert!(normal_x.is_finite() && normal_y.is_finite(), "finite heights");
    [normal_x, normal_y, NORMAL_Z]
}

/// The engine's quantized version of `vector` (`GEVector::GetQuantizedVersion` 10047b6c): the
/// line along it meets a face of the unit cube, tried in the order +z, +y, +x, −x, −y, −z (each
/// only when the vector points that way), and the point on that face is rounded to the face's
/// 41 × 41 grid; the result is that grid point's unit vector.
fn quantized(vector: [f32; 3]) -> [f32; 3] {
    assert!(vector[2] > 0.0, "terrain normals point up");
    // (axis, sign, the two other axes in the table's row and column order)
    let faces = [(2, 1.0, 0, 1), (1, 1.0, 0, 2), (0, 1.0, 1, 2), (0, -1.0, 1, 2), (1, -1.0, 0, 2)];
    for (axis, sign, row_axis, column_axis) in faces {
        if (sign > 0.0) != (vector[axis] >= 0.0) || vector[axis] == 0.0 {
            continue;
        }
        let reach = (X87::load(sign) / vector[axis]).store();
        let row = (X87::load(reach) * vector[row_axis]).store();
        let column = (X87::load(reach) * vector[column_axis]).store();
        if !((-1.0..=1.0).contains(&row) && (-1.0..=1.0).contains(&column)) {
            continue;
        }
        let grid = |value: f32| ((X87::load(value) + 1.0) * 0.5 * 40.0).store();
        let (row, column) = (grid(row), grid(column));
        let step = |cell: f32| {
            let cell = crate::scalar::round_ties_even(cell);
            (X87::load_double(f64::from(cell)) * 0.05 - 1.0).store()
        };
        let mut point = [0.0; 3];
        (point[axis], point[row_axis], point[column_axis]) = (sign, step(row), step(column));
        return normalized(point);
    }
    unreachable!("a vector pointing up meets the +z face or a side face")
}

/// `GEVector::Normalize` (10001a71): the squares summed on the stack, the magnitude stored as
/// `f32`, each component times its reciprocal.
fn normalized(vector: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = vector.map(X87::load);
    let squares = z * z + y * y + x * x;
    let magnitude = squares.sqrt().store();
    assert!(magnitude > 0.0, "a vector with a direction");
    let reciprocal = X87::load(1.0) / magnitude;
    let unit = vector.map(|v| (reciprocal * v).store());
    assert!(unit.iter().all(|v| v.abs() <= 1.0), "a unit vector's components");
    unit
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::map::{Storage, Tile, counts};
    use std::vec;
    use std::vec::Vec;

    const SET: CliffSet = CliffSet { first: 20, last: 23 };

    /// Runs `check` on a flat 8 by 8 map of terrain 0 for one player, after `shape` has set its
    /// heights and the painter has run over the whole map.
    fn painted(shape: &dyn Fn(u32, u32) -> f32, check: &dyn Fn(&Map<'_>)) {
        let (tiles, vertices, visibility) = counts(16, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map =
            Map::generated(8, 8, 1, &mut |x, y| shape(x, y), &mut |_, _| (0, 0), storage).unwrap();
        let classes: Vec<u8> =
            (0..30).map(|t| if (20..=23).contains(&t) { 9 } else { 0 }).collect();
        restore(&mut map, &classes, 0, SET);
        check(&map);
    }

    /// A vertex raised by 1 (over the scale, and 1.5 scales above its neighbours) makes faces
    /// of the four tiles around it; each paints itself and its three low neighbours with the
    /// set's terrains, without making them faces. The flat ground beyond keeps terrain 0.
    #[test]
    fn a_steep_vertex_makes_four_faces() {
        let peak = |x: u32, y: u32| if (x, y) == (8, 8) { 1.0 } else { 0.0 };
        painted(&peak, &|map| {
            for (x, y) in [(7, 7), (8, 7), (7, 8), (8, 8)] {
                let tile = map.tile(x, y).unwrap();
                assert_eq!(tile.class, TILE_CLASS_CLIFF, "({x}, {y}) is a face");
                assert!((20..=23).contains(&tile.terrain), "({x}, {y}) is painted");
            }
            let painted = (6..=8).flat_map(|x| (6..=8).map(move |y| (x, y)));
            for (x, y) in painted {
                assert!((20..=23).contains(&map.tile(x, y).unwrap().terrain), "({x}, {y})");
            }
            let beyond = map.tile(9, 9).unwrap();
            assert_eq!((beyond.terrain, beyond.class), (0, 0), "flat ground stays");
            // Painted is not a face: (6, 6) has only itself painted of its four, and (9, 8) two
            // (its left and lower-left), short of the second pass's three.
            assert_eq!(map.tile(6, 6).unwrap().class, 0);
            assert_eq!(map.tile(9, 8).unwrap().class, 0);
        });
    }

    /// A rise of 0.6 is not a face (under 1.5 scales, 0.6122...), nor one of 1.0 from a base of
    /// −0.5 whose top is under the scale.
    #[test]
    fn gentle_or_low_slopes_are_not_faces() {
        let gentle = |x: u32, y: u32| if (x, y) == (8, 8) { 0.6 } else { 0.0 };
        painted(&gentle, &|map| assert_eq!(map.tile(8, 8).unwrap().class, 0));
        let low = |x: u32, y: u32| if (x, y) == (8, 8) { 0.4 } else { -0.6 };
        painted(&low, &|map| {
            let tile = map.tile(8, 8).unwrap();
            assert_ne!(tile.class, TILE_CLASS_CLIFF, "the top is under the scale");
            assert_eq!(tile.terrain, 0);
        });
    }

    /// A tile whose left, lower and lower-left neighbours are all off the map is a face on flat
    /// ground, as the original counts a missing tile as a cliff: the start of every row of the
    /// diamond's lower half (row `y` begins at `B − 1 − y`), and of row 0.
    #[test]
    fn missing_neighbours_count_as_cliff() {
        painted(&|_, _| 0.0, &|map| {
            for y in 0..8 {
                let start = 7 - y;
                assert_eq!(map.tile(start, y).unwrap().class, TILE_CLASS_CLIFF, "row {y}");
                assert!(map.tile(start + 1, y).is_some_and(|t| t.class == 0), "row {y}");
            }
            assert_eq!(map.tile(8, 0).map(|t| t.class), Some(0), "two of four missing");
            assert!(map.tiles().iter().all(|t| t.terrain == 0), "nothing is painted");
        });
    }

    /// The noise table is 1024 draws from a generator whose state is 0, each `first` plus an
    /// integer in `0..=last − first`, in order.
    #[test]
    fn the_noise_table_draws_from_state_zero() {
        let table = noise(SET);
        let mut random = Random::with_state(0);
        for terrain in table {
            assert_eq!(i32::from(terrain), 20 + random.integer(0, 3));
        }
        assert!(table.contains(&20) && table.contains(&23));
    }

    /// Straight up quantizes to the +z face's middle cell, and a normal leaning past 45°
    /// toward +x falls on the +x face; normals come out unit length.
    #[test]
    fn normals_quantize_onto_the_cube() {
        let up = quantized([0.0, 0.0, NORMAL_Z]);
        assert!(up[0].abs() < 1e-6 && up[1].abs() < 1e-6 && (up[2] - 1.0).abs() < 1e-6);
        let side = quantized([6.0, 0.0, NORMAL_Z]);
        assert!(side[0] > side[2], "on the +x face");
        for vector in [up, side, quantized([-3.0, 2.0, NORMAL_Z])] {
            let length = vector.iter().map(|v| v * v).sum::<f32>();
            assert!((length - 1.0).abs() < 1e-5, "{vector:?}");
        }
        assert!(face_relief() < 1.5 * SCALE, "the allowance");
    }

    /// The de-cliffer repaints a face whose relief has fallen under 1.5 scales: after the peak
    /// at vertex (8, 8) is lowered to 0.6 (under 0.6124), each of its four faces and the tiles
    /// left of, below and below-left of it take the default terrain 5 and its class, and each
    /// face is reported; a face still steep keeps its cliff. (The faces the second pass makes on
    /// flat ground at the diamond's edge would be repainted too: the rectangle stays clear of them.) The bound has no allowance: a
    /// relief of exactly `f32(1.5 × scale)` stays.
    #[test]
    fn the_de_cliffer_repaints_shallow_faces() {
        let peak = |x: u32, y: u32| if (x, y) == (8, 8) { 1.0 } else { 0.0 };
        let (tiles, vertices, visibility) = counts(16, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0f32; vertices as usize],
            vec![0u16; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let mut map =
            Map::generated(8, 8, 1, &mut |x, y| peak(x, y), &mut |_, _| (0, 0), storage).unwrap();
        let classes: Vec<u8> =
            (0..30).map(|t| if (20..=23).contains(&t) { 9 } else { 0 }).collect();
        restore(&mut map, &classes, 0, SET);
        let mut steep = Vec::new();
        let kept = decliff(&mut map, (5, 1), ((5, 12), (5, 12)), &mut |x, y| steep.push((x, y)));
        assert_eq!(kept, 0, "every face is still steep");
        assert!(steep.is_empty());
        assert!(map.restore_height(8 * 17 + 8, 0.6), "the peak lowered");
        let mut repainted = Vec::new();
        let count = decliff(&mut map, (5, 1), ((5, 12), (5, 12)), &mut |x, y| {
            repainted.push((x, y));
        });
        assert_eq!(repainted, [(7, 7), (7, 8), (8, 7), (8, 8)], "columns outer");
        assert_eq!(count, 4);
        for (x, y) in (6..=8).flat_map(|x| (6..=8).map(move |y| (x, y))) {
            assert_eq!(map.tile(x, y).unwrap().terrain, 5, "({x}, {y}) repainted");
        }
        assert_eq!(map.tile(8, 8).unwrap().class, 1, "the default terrain's class");
        let relief = (X87::load(SCALE) * RELIEF_SCALES).store();
        assert!(map.restore_height(8 * 17 + 8, relief), "exactly the bound");
        paint(&mut map, SET, (0, 16), (0, 16));
        assert_eq!(map.tile(8, 8).unwrap().class, TILE_CLASS_CLIFF, "the painter's allowance");
        let mut none = 0;
        decliff(&mut map, (5, 1), ((5, 12), (5, 12)), &mut |_, _| none += 1);
        assert_eq!(none, 0, "not under the bound");
    }

    /// Three of four painted make a face of a flat tile: peaks at vertices (8, 8) and
    /// (10, 10) paint tiles 6..=8 by 6..=8 and 8..=10 by 8..=10. Tile (9, 8), whose corners are
    /// all at 0, has itself, its left (8, 8) and its lower-left (8, 7) painted, so the second
    /// pass makes it a face; (9, 7) has only two and stays.
    #[test]
    fn three_painted_of_four_make_a_face() {
        let peaks = |x: u32, y: u32| if [(8, 8), (10, 10)].contains(&(x, y)) { 1.0 } else { 0.0 };
        painted(&peaks, &|map| {
            assert_eq!(map.corners(9, 8), [0.0; 4], "flat");
            assert_eq!(cliff_neighbours(map, SET, 9, 8), 3);
            assert_eq!(map.tile(9, 8).unwrap().class, TILE_CLASS_CLIFF);
            assert_eq!(cliff_neighbours(map, SET, 9, 7), 2);
            assert_eq!(map.tile(9, 7).unwrap().class, 0);
        });
    }
}
