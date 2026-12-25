//! The EXE's cliff painter (`PaintCliffs_00512fb0`, reached through `SetCliffTexture_00513923`
//! and called again after painting; `notes/random_maps.md` 5.14).
//!
//! The painter works on the mesh in world units. A tile whose highest corner is at least one
//! elevation step (the map's height scale `k`) above the sea and whose corners span at least
//! `1.5 k − 0.0001` becomes a cliff (tile class 9), and the four mesh terrain entries from
//! `(x − 1, y − 1)` to `(x, y)` that are on the map take a cliff face: the cliff record's first
//! terrain where the tile's mean quantized normal faces `(0, −1, 1)` within 0.075, else its last
//! terrain where it faces `(1, 0, 1)` within 0.075, else an entry of a 32 × 32 table drawn from a
//! fresh `URandom(0)`, `Generate(0, last − first) + first` each, at `(x mod 32, y mod 32)`. A
//! second sweep then makes a cliff of every other tile whose own entry and its three entries
//! `(x − 1, y)`, `(x, y − 1)` and `(x − 1, y − 1)`, each missing or a cliff face, number more
//! than two (the tile's own entry counts only when it is a face).
//!
//! The faces are only what the tiles show; the tile classes are what the simulation reads.
//! Normals are the engine's (`GETerrainMesh::ComputeVertexNormal` 10038fde): `(e + d, f − d', 5)`
//! from the vertex's neighbours in its mesh row, quantized onto the 6 × 41 × 41 cube table
//! (`GEVector::GetQuantizedVersion` 10047b6c).

use crate::positions::Shape;
use crate::random::{Random, round_ties_even};

/// The face table's side: 32 × 32 entries.
const FACE_SIDE: u32 = 32;
/// Entries in the face table.
pub const FACES: usize = (FACE_SIDE * FACE_SIDE) as usize;
/// A face is chosen for one direction when `1 − dot` is below this (`DAT_0082c564`).
const FACING: f32 = 0.075;
const _: () = assert!(FACING > 0.0 && FACING < 1.0);
/// A cliff's span in height steps (`DAT_0082c4fc`), less a margin (`DAT_00827ac0`).
const SPAN_STEPS: f32 = 1.5;
const SPAN_MARGIN: f32 = 0.000_1;
/// The quantized table: six cube faces of 41 × 41 (`GEVector::LoadQuantizedIndex`).
const GRID: u16 = 41;

/// A cliff record's faces (`dbcliffterrain` `terrain_first` and `terrain_last`): `dbterrain`
/// positions, the first no later than the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliffTerrains {
    pub first: u8,
    pub last: u8,
}

/// One tile's cliff state: whether its class is a cliff's, and the cliff face its mesh terrain
/// entry shows (a `dbterrain` position), if the painter gave it one since it was last painted.
/// Without a face, the entry shows the terrain of tile `from` (an index `y · N + x`): painting
/// a tile writes the four entries `(x − 1, y − 1)` to `(x, y)` (`PaintTileTerrain_00512d13`), so
/// an entry shows the last tile painted over it, not its own tile (`crate::paint::show`).
///
/// A tile painted a cliff under water is `sunk` instead: its class goes through the depth rule
/// like every painted class (`EETile::ComputeTileClass` 00516e8c) and comes out as water, so
/// nothing that asks for a cliff finds one, though it still shows its face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cliff {
    pub cliff: bool,
    pub sunk: bool,
    pub face: Option<u8>,
    pub from: Option<u32>,
}

impl Cliff {
    /// Gives a tile with these corner heights the cliff class, through the depth rule.
    fn paint(&mut self, corners: [f32; 4]) {
        let class = rts_engine::map::depth_class(corners, crate::catalog::CLIFF);
        self.cliff = class == crate::catalog::CLIFF;
        self.sunk = !self.cliff;
        assert!(self.cliff != self.sunk, "a cliff or water");
        assert!(self.cliff || corners.iter().any(|h| *h < 0.0), "dry ground is a cliff");
    }
}

/// The painter's face table: 1024 draws in order from a `URandom` whose state is 0, each
/// `URandomIntegers::Generate(0, last − first) + first`.
pub fn face_table(terrains: CliffTerrains) -> [u8; FACES] {
    assert!(terrains.first <= terrains.last, "a range of faces");
    // The generator is built with seed 0 (state 1), then its state word is cleared
    // (`and [ebp - 0x58], 0` at 0051301a), so the draws start from state 0.
    let mut random = Random::with_state(0);
    let span = i32::from(terrains.last) - i32::from(terrains.first);
    let table: [u8; FACES] = core::array::from_fn(|_| {
        let drawn = random.integer(0, span) + i32::from(terrains.first);
        u8::try_from(drawn).expect("within the range")
    });
    assert!(table.iter().all(|t| (terrains.first..=terrains.last).contains(t)));
    table
}

/// Which vertices the mesh holds: the engine's vertex rows (`GETerrainMesh::CreateFlatMesh`:
/// one wider than the tile rows, holding three rows at each edge where the tile rows hold two),
/// which are exactly the corners of its tiles ([`Shape::allowed`]).
struct VertexRows {
    shape: Shape,
}

impl VertexRows {
    fn new(shape: Shape) -> VertexRows {
        assert!(shape.grid() <= 440, "the largest map");
        assert!(shape.grid() >= 84, "the smallest map");
        VertexRows { shape }
    }

    /// Whether vertex `(x, y)` is in the mesh.
    fn has(&self, x: i64, y: i64) -> bool {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { return false };
        self.shape.allowed(x, y)
    }
}

/// Vertex `(x, y)`'s normal before quantizing (`GETerrainMesh::ComputeVertexNormal`): with `h`
/// the vertex's height and each neighbour outside its mesh row read as `h`, `d = (h(x−1, y−1) −
/// h(x+1, y+1)) · √½`, `e = h(x−1, y+1) − h(x+1, y−1)`, the normal is `(h(x−1, y) − h(x+1, y) +
/// d + e√½, d + h(x, y−1) − h(x, y+1) − e√½, 5)`, each difference and sum stored as `f32`.
fn vertex_normal(height: &dyn Fn(u32, u32) -> f32, rows: &VertexRows, x: u32, y: u32) -> [f32; 3] {
    assert!(rows.has(i64::from(x), i64::from(y)), "a vertex of the mesh");
    let here = height(x, y);
    let at = |dx: i64, dy: i64| {
        let (vx, vy) = (i64::from(x) + dx, i64::from(y) + dy);
        if rows.has(vx, vy) {
            height(u32::try_from(vx).expect("in a row"), u32::try_from(vy).expect("a row"))
        } else {
            here
        }
    };
    let half = f64::from(core::f32::consts::FRAC_1_SQRT_2);
    #[allow(clippy::cast_possible_truncation, reason = "each value stored as f32")]
    let store = |v: f64| v as f32;
    let diagonal = store(f64::from(store(f64::from(at(-1, -1)) - f64::from(at(1, 1)))) * half);
    let column = store(f64::from(at(0, -1)) - f64::from(at(0, 1)));
    let other = store(f64::from(at(-1, 1)) - f64::from(at(1, -1)));
    let across = f64::from(at(-1, 0)) - f64::from(at(1, 0));
    let normal_x = store(across + f64::from(diagonal) + f64::from(other) * half);
    let normal_y = store(f64::from(diagonal) + f64::from(column) - f64::from(other) * half);
    assert!(normal_x.is_finite() && normal_y.is_finite(), "heights are numbers");
    [normal_x, normal_y, 5.0]
}

/// The quantized table's index for `vector` (`GEVector::GetQuantizedVersion`): the first cube
/// face, in the order +z, +y, +x, −x, −y, −z, whose plane the ray along `vector` meets at a
/// positive `t = ±1 / component` (stored as `f32`) within the face, the two other components
/// times `t` (each stored) giving the row and column `round((c + 1) · 0.5 · 40)`. The positive
/// faces are tried only when their component is not negative, −x and −y only when theirs is
/// negative. `None` when no face takes it (the original then has no vector).
fn quantized_index([x, y, z]: [f32; 3]) -> Option<u16> {
    // (component the plane is set on, the two read across it, sign, face's offset in a row)
    let faces: [(f32, f32, f32, f32, u16); 6] = [
        (z, x, y, 1.0, 5 * GRID),
        (y, x, z, 1.0, 4 * GRID),
        (x, y, z, 1.0, 3 * GRID),
        (x, y, z, -1.0, 0),
        (y, x, z, -1.0, GRID),
        (z, x, y, -1.0, 2 * GRID),
    ];
    let tried = [z >= 0.0, y >= 0.0, x >= 0.0, x < 0.0, y < 0.0, true];
    for ((axis, a, b, sign, offset), tried) in faces.into_iter().zip(tried) {
        if !tried || axis == 0.0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the engine does")]
        let t = (f64::from(sign) / f64::from(axis)) as f32;
        if t <= 0.0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the engine does")]
        let (u, v) = ((f64::from(t) * f64::from(a)) as f32, (f64::from(t) * f64::from(b)) as f32);
        if !((-1.0..=1.0).contains(&u) && (-1.0..=1.0).contains(&v)) {
            continue;
        }
        let cell = |c: f32| round_ties_even((f64::from(c) + 1.0) * 0.5 * 40.0);
        let (row, column) = (cell(u), cell(v));
        assert!((0..=40).contains(&row) && (0..=40).contains(&column), "on the face's grid");
        let index = u16::try_from(row).expect("small") * 6 * GRID
            + offset
            + u16::try_from(column).expect("small");
        assert!(index < 6 * GRID * GRID);
        return Some(index);
    }
    None
}

/// Entry `which` of the engine's quantized table (`FUN_1004770e`, as `model::quantized_normal`
/// reads it): index = row · 246 + face · 41 + column, `a = row · 0.05 − 1`, `b = column · 0.05 −
/// 1`, faces −x `(−1, a, b)`, −y `(a, −1, b)`, −z `(a, b, −1)`, then +x, +y, +z as their
/// mirrors, each normalized.
fn table_entry(which: u16) -> [f32; 3] {
    assert!(which < 6 * GRID * GRID, "an entry of the table");
    let (row, rest) = (which / (6 * GRID), which % (6 * GRID));
    let (face, column) = (rest / GRID, rest % GRID);
    #[allow(clippy::cast_possible_truncation, reason = "rounded once to f32 [likely]")]
    let step = |k: u16| (f64::from(k) * f64::from(0.05f32) - 1.0) as f32;
    let (a, b) = (step(row), step(column));
    let mut vector = match face % 3 {
        0 => [-1.0, a, b],
        1 => [a, -1.0, b],
        _ => [a, b, -1.0],
    };
    normalize(&mut vector);
    if face >= 3 {
        let axis = usize::from(face - 3);
        vector[axis] = -vector[axis];
    }
    assert!(vector.iter().all(|v| v.abs() <= 1.0), "a unit vector's components");
    vector
}

/// `GEVector::Normalize` on a vector at least one long: the squares summed in `f64`, the root
/// rounded to `f32`, each component times its reciprocal in `f64`, stored.
fn normalize(vector: &mut [f32; 3]) {
    let [x, y, z] = vector.map(f64::from);
    let squares = z * z + y * y + x * x;
    assert!(squares >= 1.0, "a vector at least one long");
    let reciprocal = 1.0 / f64::from(sqrt_rounded(squares));
    for value in vector.iter_mut() {
        #[allow(clippy::cast_possible_truncation, reason = "the product rounded to f32")]
        let scaled = (reciprocal * f64::from(*value)) as f32;
        *value = scaled;
    }
    assert!(reciprocal > 0.0 && reciprocal <= 1.0, "a length of at least one");
}

/// The square root of `value` correctly rounded to `f32`: Newton's method in `f64`, then the
/// candidate moved until the midpoints to its neighbours bracket the root (as in `model`).
#[allow(clippy::cast_possible_truncation, reason = "rounded to nearest, then corrected")]
fn sqrt_rounded(value: f64) -> f32 {
    assert!(value.is_finite() && value >= 1.0, "a squared length of at least one");
    let mut root = f64::from_bits((value.to_bits() >> 1) + 0x1ff8_0000_0000_0000);
    for _ in 0..6 {
        root = 0.5 * (root + value / root);
    }
    let mut candidate = root as f32;
    for _ in 0..4 {
        let below = f64::from(f32::from_bits(candidate.to_bits() - 1));
        let above = f64::from(f32::from_bits(candidate.to_bits() + 1));
        let lower = (f64::from(candidate) + below) * 0.5;
        let upper = (f64::from(candidate) + above) * 0.5;
        if lower * lower > value {
            candidate = below as f32;
        } else if upper * upper < value {
            candidate = above as f32;
        } else {
            break;
        }
    }
    assert!(candidate >= 1.0, "the root of at least one");
    candidate
}

/// The quantized normal of vertex `(x, y)`, or zero where the table has none.
fn quantized_normal(
    height: &dyn Fn(u32, u32) -> f32,
    rows: &VertexRows,
    x: u32,
    y: u32,
) -> [f32; 3] {
    let normal = vertex_normal(height, rows, x, y);
    assert!(normal[2] > 0.0, "terrain normals point up");
    quantized_index(normal).map_or([0.0; 3], table_entry)
}

/// The face mesh entry `(x, y)` takes (`PaintCliffs_00512fb0`'s inner loop): the mean of its
/// tile's four corner normals, `0.25 ·` the sum, its x and y stored as `f32`, against the two
/// directions.
fn face(
    height: &dyn Fn(u32, u32) -> f32,
    rows: &VertexRows,
    (x, y): (u32, u32),
    (terrains, table): (CliffTerrains, &[u8; FACES]),
) -> u8 {
    let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
    let normals = corners.map(|(cx, cy)| quantized_normal(height, rows, cx, cy));
    let mean = |axis: usize| {
        let sum = normals.iter().fold(0.0f64, |sum, n| sum + f64::from(n[axis]));
        sum * 0.25
    };
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the EXE does")]
    let (mean_x, mean_y) = (f64::from(mean(0) as f32), f64::from(mean(1) as f32));
    // The z mean stays on the x87 stack [likely].
    let mean_z = mean(2);
    let (mut toward_first, mut toward_last) = ([0.0f32, -1.0, 1.0], [1.0f32, 0.0, 1.0]);
    normalize(&mut toward_first);
    normalize(&mut toward_last);
    let dot = |d: [f32; 3]| {
        f64::from(d[2]) * mean_z + f64::from(d[1]) * mean_y + f64::from(d[0]) * mean_x
    };
    let picked = if f64::from(FACING) > 1.0 - dot(toward_first) {
        terrains.first
    } else if f64::from(FACING) > 1.0 - dot(toward_last) {
        terrains.last
    } else {
        table[((x % FACE_SIDE) * FACE_SIDE + y % FACE_SIDE) as usize]
    };
    assert!((terrains.first..=terrains.last).contains(&picked), "a face of the record");
    assert!(mean_z.is_finite());
    picked
}

/// Paints the cliffs of an `N × N` map (`PaintCliffs_00512fb0` over the whole map): `height`
/// gives each vertex's height in world units, `step` is one elevation step in world units (the
/// map's height scale), and `cliffs` (`N × N`, row by row) holds each tile's state, which the
/// painter only adds to. Returns how many tiles are cliffs afterwards.
pub fn paint_cliffs(
    shape: Shape,
    (height, step): (&dyn Fn(u32, u32) -> f32, f32),
    terrains: CliffTerrains,
    cliffs: &mut [Cliff],
) -> u32 {
    let n = shape.grid();
    assert_eq!(cliffs.len(), (n * n) as usize, "a state per tile");
    assert!(step > 0.0, "a height step");
    let rows = VertexRows::new(shape);
    let table = face_table(terrains);
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the EXE does")]
    let span = (f64::from(step) * f64::from(SPAN_STEPS) - f64::from(SPAN_MARGIN)) as f32;
    let on_map = |x: i64, y: i64| {
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { return false };
        shape.on_map(x, y)
    };
    for x in 0..n {
        for y in 0..n {
            if !on_map(i64::from(x), i64::from(y)) {
                continue;
            }
            let corners = [height(x, y), height(x, y + 1), height(x + 1, y), height(x + 1, y + 1)];
            let (low, high) = corners.iter().fold((corners[0], corners[0]), |(low, high), h| {
                (if *h < low { *h } else { low }, if high < *h { *h } else { high })
            });
            if !(step <= high && f64::from(span) <= f64::from(high) - f64::from(low)) {
                continue;
            }
            cliffs[(y * n + x) as usize].paint(corners);
            for ex in i64::from(x) - 1..=i64::from(x) {
                for ey in i64::from(y) - 1..=i64::from(y) {
                    if on_map(ex, ey) {
                        let entry =
                            (u32::try_from(ex).expect("on"), u32::try_from(ey).expect("on"));
                        let picked = face(height, &rows, entry, (terrains, &table));
                        cliffs[(entry.1 * n + entry.0) as usize].face = Some(picked);
                    }
                }
            }
        }
    }
    enclose(shape, height, terrains, cliffs)
}

/// The painter's second sweep: every tile not yet a cliff whose own entry is a face (counting
/// one) and whose entries `(x − 1, y)`, `(x, y − 1)` and `(x − 1, y − 1)`, each missing or a
/// face, add up to more than two becomes one. Returns the cliffs.
fn enclose(
    shape: Shape,
    height: &dyn Fn(u32, u32) -> f32,
    terrains: CliffTerrains,
    cliffs: &mut [Cliff],
) -> u32 {
    let n = i32::try_from(shape.grid()).expect("small");
    let index = |x: i32, y: i32| usize::try_from(y * n + x).expect("inside");
    let faced = |cliffs: &[Cliff], x: i32, y: i32| {
        cliffs[index(x, y)].face.is_some_and(|f| (terrains.first..=terrains.last).contains(&f))
    };
    for x in 0..n {
        for y in 0..n {
            if !shape.on_map(x, y) || cliffs[index(x, y)].cliff {
                continue;
            }
            let mut count = u32::from(faced(cliffs, x, y));
            for (nx, ny) in [(x - 1, y), (x, y - 1), (x - 1, y - 1)] {
                count += u32::from(!shape.on_map(nx, ny) || faced(cliffs, nx, ny));
            }
            if count > 2 {
                let (cx, cy) = (u32::try_from(x).expect("on"), u32::try_from(y).expect("on"));
                let corners = [(0, 0), (1, 0), (0, 1), (1, 1)];
                cliffs[index(x, y)].paint(corners.map(|(dx, dy)| height(cx + dx, cy + dy)));
            }
        }
    }
    let total = cliffs.iter().filter(|c| c.cliff).count();
    assert!(total <= cliffs.len());
    u32::try_from(total).expect("small")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vertex's missing neighbours read as the vertex itself: on flat ground every normal
    /// is straight up, at the map's edge too.
    #[test]
    fn flat_normals_at_the_edge() {
        let shape = Shape::new(0);
        let rows = VertexRows::new(shape);
        let flat = |_: u32, _: u32| 0.25f32;
        let n = shape.grid();
        let edge = (0..n).find(|x| rows.has(i64::from(*x), 1)).unwrap();
        assert_eq!(vertex_normal(&flat, &rows, edge, 1), [0.0, 0.0, 5.0]);
        assert!(!rows.has(-1, 0) && !rows.has(0, 0), "a corner off the diamond");
    }

    /// The table's flat-up entry is (0, 0, 1), and a flat vertex quantizes to it: the +z
    /// face's middle, row 20, column 20.
    #[test]
    fn flat_ground_points_straight_up() {
        let index = quantized_index([0.0, 0.0, 5.0]).unwrap();
        assert_eq!(index, 20 * 246 + 5 * 41 + 20);
        // The table's steps are `k · 0.05 − 1` rounded once, so the middle is 1.5e-8, not 0.
        let up = table_entry(index);
        assert!(up[0].abs() < 1.0e-7 && up[1].abs() < 1.0e-7 && up[2] == 1.0, "{up:?}");
        // A steep slope in x falls past the +z face onto the +x face.
        let steep = quantized_index([8.0, 0.0, 5.0]).unwrap();
        assert_eq!(steep % 246 / 41, 3, "the +x face");
    }

    /// The face table draws from URandom(0), whose state starts at 1, so both faces appear and
    /// the first draw is the generator's first fraction rounded.
    #[test]
    fn face_table_draws_from_seed_one() {
        let table = face_table(CliffTerrains { first: 50, last: 51 });
        let mut random = Random::new(1);
        assert_eq!(table[0], 50 + u8::try_from(random.integer(0, 1)).unwrap());
        assert!(table.contains(&50) && table.contains(&51));
    }

    /// A single raised vertex makes cliffs of the tiles around it when it stands 1.5 steps
    /// high, and none when it stands a step high; faces go only to on-map entries. On flat
    /// ground the second sweep still makes cliffs of the tiles whose three entries toward the
    /// low corner are all off the map: the diamond's edge toward `(0, 0)`.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a test of the tiny map, without allocation")]
    fn a_spike_paints_its_tiles() {
        let shape = Shape::new(0);
        let n = shape.grid();
        let (cx, cy) = (n / 2, n / 2);
        let step = 0.408_248_3f32;
        let edge = (0..n * n)
            .filter(|i| {
                let (x, y) = (i32::try_from(i % n).unwrap(), i32::try_from(i / n).unwrap());
                let off = |x: i32, y: i32| !shape.on_map(x, y);
                shape.on_map(x, y) && off(x - 1, y) && off(x, y - 1) && off(x - 1, y - 1)
            })
            .count();
        assert!(edge > 0, "the edge toward the origin");
        for (raised, expected) in [(1.5f32, true), (1.0, false)] {
            let height = |x: u32, y: u32| if (x, y) == (cx, cy) { raised * step } else { 0.0 };
            let mut cliffs = [Cliff::default(); 84 * 84];
            assert_eq!(cliffs.len(), (n * n) as usize, "the tiny grid");
            let terrains = CliffTerrains { first: 50, last: 51 };
            let total = paint_cliffs(shape, (&height, step), terrains, &mut cliffs);
            let at = |x: u32, y: u32| cliffs[(y * n + x) as usize];
            assert_eq!(at(cx, cy).cliff, expected);
            assert_eq!(at(cx - 1, cy - 1).cliff, expected);
            assert_eq!(total as usize > edge, expected, "{total} cliffs, {edge} on the edge");
            assert!(!at(cx + 1, cy + 1).cliff, "a tile the spike does not touch");
            assert!(cliffs.iter().all(|c| c.face.is_none_or(|f| f == 50 || f == 51)));
        }
    }

    /// A slope that rises from under the sea: its tiles with fewer than three corners at or
    /// above the water are painted with cliff faces but are water, not cliffs, so a fish may
    /// stand there (the Huge Mediterranean map of seed 909160016, whose fish at (205, 171) the
    /// port refused).
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a test of the tiny map, without allocation")]
    fn a_cliff_under_water_is_water() {
        let shape = Shape::new(0);
        let n = shape.grid();
        let (cx, cy) = (n / 2, n / 2);
        let step = 0.408_248_3f32;
        let height = |x: u32, _: u32| if x > cx { 2.0 * step } else { -0.25 * step };
        let mut cliffs = [Cliff::default(); 84 * 84];
        paint_cliffs(shape, (&height, step), CliffTerrains { first: 50, last: 51 }, &mut cliffs);
        let at = cliffs[(cy * n + cx) as usize];
        assert!(at.sunk && !at.cliff && at.face.is_some(), "{at:?}");
        let spike = |x: u32, y: u32| if (x, y) == (cx, cy) { -0.25 * step } else { 2.0 * step };
        let mut cliffs = [Cliff::default(); 84 * 84];
        paint_cliffs(shape, (&spike, step), CliffTerrains { first: 50, last: 51 }, &mut cliffs);
        let at = cliffs[(cy * n + cx) as usize];
        assert!(at.cliff && !at.sunk, "three dry corners keep the cliff: {at:?}");
    }
}
