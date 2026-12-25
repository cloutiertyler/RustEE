//! The volcano's mountain, as the original's volcano effect builds and raises it
//! (`EEE3DVolcano`, effect type 32, the volcano calamity's first graphic, `notes/calamities.md`
//! 4.4 and `notes/rendering.md` 10.11). The calamity's object throws the lava; this is the
//! mountain the person sees rise out of the ground, stand, and sink back.
//!
//! - **The square** (`EEE3DVolcano::EEE3DVolcano` 004f4744). Made at a point `(x, y)` (the
//!   calamity's, half a tile left and a tile and a half down), it spans `x ± 3` and `y ± 3`
//!   (`DAT_00825ac4`), its centre `(x0 + (x1 − x0)/2, y1 + (y0 − y1)/2 + 1)`.
//! - **The mesh** (`BuildModel_004f494b`, read from the disassembly). With `n = ⌊x1 − x0⌋`
//!   tiles a side, a grid of `N = 3n + 1` points a side, three to a tile, two triangles to a
//!   third of a tile. The tiles are walked from the row `⌊y1⌋` down to `⌊y0⌋ + 1`, each from
//!   `⌊x0⌋` to `⌊x1⌋ − 1`. A tile's four corners each take the terrain colour of a tile (its
//!   own, or the one above, right or above right when that exists, else its own), times the
//!   tint of the corner (the world's colour table by the vertex's colour byte,
//!   `TileCornerColorEntry_00518b3c`), times 0.65 plus 0.35; colours and heights are
//!   interpolated bilinearly at the thirds. Each third's quad writes its four points (top row
//!   first in the grid), its two triangles, texture coordinates running half a unit a tile, an
//!   alpha that fades from 1 within three quarters of the half side to 0 at it (measured in 3D
//!   from the centre, whose height is the last point the colours measured from: a quirk kept),
//!   and a colour that fades from the picture's (`textures\Volcano.tga`, a 19 × 19 picture
//!   whose texel at a grid point gives its colour) to the ground's between half and three
//!   quarters of the half side. A shared point keeps what the last quad wrote.
//! - **The mountain's heights**: each point's picture alpha over 255 times the record's peak
//!   (`dbgfxeffects` 0x7c, 2.5) above the highest corner under the square, blended with the
//!   ground by the squared distance from the grid's middle over the squared half grid (held to
//!   1), so the corners of the square stay on the ground.
//! - **The rise** (004f6e2c, each frame by its milliseconds): the share risen grows by the
//!   frame over the record's delay (`dbgfxeffects` 0x84, 10 s) to 1, the mountain then stands
//!   for its lifetime (0x8c, 300 s), and sinks back over the delay; the effect ends below 0.
//! - **The shaking** (004f6838): while rising, every time more than the record's 0x88
//!   milliseconds (50) have passed since the last, every point near the middle (the weight
//!   `1 − d² / 1.8²` held to 0..1, `d` from the centre at the point's own ground height) is
//!   moved off its ground point by `(2u − 1)·(1 − rise)·weight·amplitude` on each axis, `u`
//!   two draws of a generator of the effect's own (`DAT_008d25b0`, state 1 at the first use,
//!   shared by every volcano), the amplitude the record's 0x78 (0.05); each frame every point's
//!   height is `rise · mountain + (1 − rise) · ground`.
//!
//! The port computes normals from the triangles (`GEModel::ComputeModelNormals`, whose rule is
//! the engine's: area-weighted face normals, **[likely]**), draws both faces (**[port]**),
//! keeps the f32 chains the original runs on the x87 stack rounded at each step where they
//! only place points (presentation, never the simulation), and bounds every write by the grid
//! where the original's vectors would overrun a square of other than six tiles.

use render::raster::{Blend, Cull, Depth, Lighting, State, Vertex};
use rts_engine::random::Random;

/// Half the square's side, in tiles (`DAT_00825ac4`).
pub const HALF_SIDE: f32 = 3.0;
/// The tiles a side the square spans at most: `⌊x1 − x0⌋` of a square `2 × HALF_SIDE` wide.
pub const TILES_MAX: u32 = 6;
/// Grid points a side at most: three to a tile and one more.
pub const SIDE_MAX: u32 = TILES_MAX * 3 + 1;
/// Grid points at most.
pub const VERTICES_MAX: usize = (SIDE_MAX * SIDE_MAX) as usize;
/// Triangles at most: 18 a tile (`CreateModel`'s first argument, `n² · 18`).
pub const TRIANGLES_MAX: usize = (TILES_MAX * TILES_MAX * 18) as usize;
/// The picture's side the build reads, whatever the picture's size (the loops' `0x13`).
pub const PICTURE_SIDE: u32 = 19;
const _: () = assert!(PICTURE_SIDE == SIDE_MAX, "a texel a grid point");
const _: () = assert!(VERTICES_MAX <= u16::MAX as usize, "indices fit u16");

/// A third, a sixth, and a byte's share (`DAT_0082c0a4`, `DAT_0082c0a0`, `DAT_0082aadc`).
const THIRD: f32 = f32::from_bits(0x3eaa_aaab);
const SIXTH: f32 = f32::from_bits(0x3e2a_aaab);
const BYTE: f32 = f32::from_bits(0x3b80_8081);
/// The lit share of a corner's colour and the floor under it (`DAT_0082c03c`, `DAT_0082c040`).
const LIT: f32 = f32::from_bits(0x3f26_6666);
const FLOOR: f32 = f32::from_bits(0x3eb3_3333);
/// The fades' scale (`DAT_00825988`) and how far inside the square's edge the shaking reaches
/// (`DAT_008254ec`).
const FADE: f32 = 4.0;
const SHAKE_INSET: f32 = f32::from_bits(0x3e4c_cccd);
/// The lowest float the highest corner starts from (`0x00800000`).
const HIGHEST_START: f32 = f32::from_bits(0x0080_0000);
const _: () = assert!(LIT + FLOOR > 0.999 && LIT + FLOOR < 1.001, "a colour stays a fraction");

/// What the effect's record gives (`dbgfxeffects`): the mountain's peak above the highest
/// corner (0x7c, the effect's `+0x18`), the shaking's amplitude (0x78, `+0x1c`), the rise's
/// and the sinking's milliseconds (0x84, `+0x6c`), the least milliseconds between shakes (0x88,
/// `+0x70`) and how long it stands (0x8c, `+0x74`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub peak: f32,
    pub shake: f32,
    pub rise_milliseconds: i32,
    pub shake_interval_milliseconds: i32,
    pub lifetime_milliseconds: i32,
}

#[allow(missing_debug_implementations, reason = "three closures")]
/// The ground the square stands on: each grid point's height, each tile's terrain colour
/// (`dbterrain`'s, as fractions; `None` for a tile the map does not hold) and each grid point's
/// tint (fractions).
pub struct Ground<'a> {
    pub height: &'a dyn Fn(u32, u32) -> f32,
    pub terrain: &'a dyn Fn(u32, u32) -> Option<[f32; 3]>,
    pub tint: &'a dyn Fn(u32, u32) -> [f32; 3],
}

/// The volcano picture: `0xAARRGGBB` texels, rows from the top.
#[derive(Clone, Copy, Debug)]
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    pub texels: &'a [u32],
}

/// One volcano effect: its square, its ground and mountain, its mesh as drawn this frame, and
/// its clock.
#[derive(Clone, Debug)]
pub struct Volcano {
    /// `x0`, `x1`, `y0`, `y1` (`+0x98`, `+0x9c`, `+0x94`, `+0xa0`).
    bounds: [f32; 4],
    /// The centre (`+0xa4`, `+0xa8`), and the height the builder last measured from (`+0xac`).
    centre: [f32; 3],
    /// Grid points a side.
    side: u32,
    /// Each grid point on the ground (`+0x74`) and its mountain height (`+0x84`).
    ground: [[f32; 3]; VERTICES_MAX],
    mountain: [f32; VERTICES_MAX],
    /// The mesh as it is drawn now.
    pub vertices: [Vertex; VERTICES_MAX],
    pub indices: [u16; TRIANGLES_MAX * 3],
    pub triangles: u32,
    /// The share risen (`+0xb8`), the milliseconds since the last shake (`+0xc0`), the
    /// milliseconds left once risen (`+0xbc`), and whether it has risen (`+0xc4`) and stands
    /// still (`+0xc5`).
    rise: f32,
    since_shake: i32,
    remaining: i32,
    risen: bool,
    settled: bool,
}

/// One tile's corners: their colours and heights, at `(x, y)`, `(x, y + 1)`, `(x + 1, y + 1)`
/// and `(x + 1, y)`.
#[derive(Clone, Copy, Debug)]
struct Corners {
    colour: [[f32; 3]; 4],
    height: [f32; 4],
}

/// A tile's points at its thirds: colours and heights by `[i][j]`, `i` along x, `j` down from
/// the tile's top edge.
type Grid = ([[[f32; 3]; 4]; 4], [[f32; 4]; 4]);

fn blend3(a: [f32; 3], wa: f32, b: [f32; 3], wb: f32) -> [f32; 3] {
    let blended = [a[0] * wa + b[0] * wb, a[1] * wa + b[1] * wb, a[2] * wa + b[2] * wb];
    assert!(wa.is_finite() && wb.is_finite(), "weights on numbers");
    assert!(blended.iter().all(|c| !c.is_nan()) || a.iter().chain(&b).any(|c| c.is_nan()));
    blended
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    let found = dx * dx + dy * dy + dz * dz;
    assert!(found >= 0.0, "a square");
    assert!(found.is_finite(), "between points on numbers");
    found
}

/// `GE3DPoint::DistanceTo`.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let found = rts_engine::scalar::sqrt(squared(a, b));
    assert!(found >= 0.0, "a length");
    assert!(found * found <= squared(a, b) * 1.001 + 1.0e-6, "the square's root");
    found
}

/// `value` held to 0..1 as the fades hold it: 1 from 1 up, 0 at 0 and below.
fn held(value: f32) -> f32 {
    let found = if value >= 1.0 {
        1.0
    } else if value > 0.0 {
        value
    } else {
        0.0
    };
    assert!((0.0..=1.0).contains(&found), "a share");
    assert!(value.is_nan() || found == value.clamp(0.0, 1.0), "the clamp it amounts to");
    found
}

/// `x` floored as the original floors (`fistp` then one down when above).
#[allow(clippy::cast_precision_loss, reason = "a coordinate of a map at most 512 wide")]
fn floor(x: f32) -> i32 {
    let rounded = rts_engine::scalar::round_ties_even(x);
    let found = if (rounded as f32) > x { rounded - 1 } else { rounded };
    assert!(x.is_nan() || (found as f32) <= x, "below or at");
    assert!(x.is_nan() || x - (found as f32) < 1.0 + x.abs() * f32::EPSILON, "within one");
    found
}

/// An `0xAARRGGBB` colour of `colour` and `alpha`, fractions held to 0..1.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held to a byte")]
fn packed(colour: [f32; 3], alpha: f32) -> u32 {
    let byte = |c: f32| u32::from((c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    let found =
        (byte(alpha) << 24) | (byte(colour[0]) << 16) | (byte(colour[1]) << 8) | byte(colour[2]);
    assert!(alpha.is_nan() || alpha < 1.0 || found >> 24 == 0xff, "opaque stays opaque");
    assert!(alpha.is_nan() || alpha > 0.0 || found >> 24 == 0, "clear stays clear");
    found
}

/// The picture's colour and height share at grid point `(column, row)`: its texel's red, green
/// and blue over 255, and its alpha (`GEUnpack*`); nothing past its edge.
fn texel(picture: &Picture<'_>, column: u32, row: u32) -> ([f32; 3], u32) {
    let inside = column < picture.width && row < picture.height;
    let word = if inside {
        picture.texels.get((row * picture.width + column) as usize).copied().unwrap_or(0)
    } else {
        0
    };
    #[allow(clippy::cast_precision_loss, reason = "a byte")]
    let share = |shift: u32| ((word >> shift) & 0xff) as f32 * BYTE;
    let found = ([share(16), share(8), share(0)], word >> 24);
    assert!(found.0.iter().all(|c| (0.0..=1.0).contains(c)), "fractions");
    assert!(found.1 <= 0xff, "an alpha byte");
    found
}

impl Volcano {
    /// A volcano made at `(x, y)` (`EEE3DVolcano::EEE3DVolcano` 004f4744), not yet built.
    pub fn new((x, y): (f32, f32)) -> Volcano {
        assert!(x.is_finite() && y.is_finite(), "a point on numbers");
        let (x0, x1, y0, y1) = (x - HALF_SIDE, x + HALF_SIDE, y - HALF_SIDE, y + HALF_SIDE);
        let centre = [x0 + (x1 - x0) * 0.5, y1 + (y0 - y1) * 0.5 + 1.0, 0.0];
        let volcano = Volcano {
            bounds: [x0, x1, y0, y1],
            centre,
            side: 0,
            ground: [[0.0; 3]; VERTICES_MAX],
            mountain: [0.0; VERTICES_MAX],
            vertices: [Vertex::default(); VERTICES_MAX],
            indices: [0; TRIANGLES_MAX * 3],
            triangles: 0,
            rise: 0.0,
            since_shake: 0,
            remaining: 0,
            risen: false,
            settled: false,
        };
        assert!(volcano.bounds[0] < volcano.bounds[1], "a square with room");
        assert!(volcano.bounds[2] < volcano.bounds[3], "a square with room");
        volcano
    }

    /// The share risen, 0 to 1.
    pub fn rise(&self) -> f32 {
        assert!((0.0..=1.0).contains(&self.rise), "a share");
        assert!(!self.settled || self.rise == 1.0, "standing still only once risen");
        self.rise
    }

    /// Grid points a side, once built.
    pub fn side(&self) -> u32 {
        assert!(self.side <= SIDE_MAX, "a bounded grid");
        assert!(self.side == 0 || self.side % 3 == 1, "three a tile and one");
        self.side
    }

    /// The points used: the grid's.
    pub fn vertex_count(&self) -> usize {
        let count = (self.side * self.side) as usize;
        assert!(count <= VERTICES_MAX, "a bounded grid");
        assert!(self.triangles as usize <= TRIANGLES_MAX, "bounded triangles");
        count
    }
}

/// One tile's corners from `ground` (`BuildModel_004f494b`): the terrain of the tile and of its
/// neighbours above, above right and right where the map holds them (else its own), each
/// corner's tint, `tint · terrain · 0.65 + 0.35`; and the corners' heights.
fn corners(ground: &Ground<'_>, (x, y): (u32, u32)) -> Corners {
    let own = (ground.terrain)(x, y).unwrap_or([0.5; 3]);
    let terrain = [
        own,
        (ground.terrain)(x, y + 1).unwrap_or(own),
        (ground.terrain)(x + 1, y + 1).unwrap_or(own),
        (ground.terrain)(x + 1, y).unwrap_or(own),
    ];
    let points = [(x, y), (x, y + 1), (x + 1, y + 1), (x + 1, y)];
    let mut colour = [[0.0; 3]; 4];
    let mut height = [0.0; 4];
    for (k, &(px, py)) in points.iter().enumerate() {
        let tint = (ground.tint)(px, py);
        colour[k] = [0, 1, 2].map(|c| tint[c] * terrain[k][c] * LIT + FLOOR);
        height[k] = (ground.height)(px, py);
    }
    assert!(colour.iter().flatten().all(|c| c.is_finite()), "colours on numbers");
    assert!(height.iter().all(|h| h.is_finite()), "heights on numbers");
    Corners { colour, height }
}

/// A tile's points at its thirds: along `j` (down from the top edge, `t = j/3`) the left and
/// right edges' colours and heights, `(1 − t)` of the top corner and `t` of the bottom one,
/// then along `i` (`s = i/3`) `(1 − s)` of the left edge and `s` of the right.
fn grid(corners: &Corners) -> Grid {
    let [c00, c01, c11, c10] = corners.colour;
    let [h00, h01, h11, h10] = corners.height;
    let mut colours = [[[0.0; 3]; 4]; 4];
    let mut heights = [[0.0; 4]; 4];
    for j in 0..4u8 {
        let t = f32::from(j) * THIRD;
        let up = 1.0 - t;
        let left = blend3(c01, up, c00, t);
        let right = blend3(c11, up, c10, t);
        let (high_left, high_right) = (t * h00 + up * h01, t * h10 + up * h11);
        for i in 0..4u8 {
            let s = f32::from(i) * THIRD;
            let across = 1.0 - s;
            colours[usize::from(i)][usize::from(j)] = blend3(left, across, right, s);
            heights[usize::from(i)][usize::from(j)] = s * high_right + high_left * across;
        }
    }
    assert_eq!(heights[0][0], h01, "the top left corner is the tile's (x, y + 1)");
    assert!(colours.iter().flatten().flatten().all(|c| c.is_finite()), "colours on numbers");
    (colours, heights)
}

/// Where a quad's points lie: the grid indices of `A` (below left), `B` (top left), `C` (top
/// right) and `D` (below right), and the picture's.
#[derive(Clone, Copy, Debug)]
struct Quad {
    vertex: u32,
    picture: u32,
}

/// One of a quad's points: its grid index, its picture index, its position, its texture
/// coordinates and its ground colour.
type Point = (u32, u32, [f32; 3], [f32; 2], [f32; 3]);

impl Volcano {
    /// Builds the mesh on `ground` under `picture` (`BuildModel_004f494b`): the ground points,
    /// triangles, texture coordinates, alphas and colours, then the mountain's heights and the
    /// normals. The mesh starts on the ground.
    #[allow(clippy::cast_possible_truncation, reason = "the x87's wider product, stored as f32")]
    pub fn build(&mut self, look: &Look, ground: &Ground<'_>, picture: &Picture<'_>) {
        assert!(look.peak.is_finite(), "a peak on a number");
        let [x0, x1, y0, y1] = self.bounds;
        #[allow(clippy::cast_sign_loss, reason = "held to 0..=TILES_MAX")]
        let tiles = floor(x1 - x0).clamp(0, TILES_MAX as i32) as u32;
        let side = tiles * 3 + 1;
        self.side = side;
        let mut colours = [[0.0f32; 3]; VERTICES_MAX];
        for column in 0..PICTURE_SIDE {
            for row in 0..PICTURE_SIDE {
                let (colour, alpha) = texel(picture, column, row);
                let at = (column + row * side) as usize;
                if at < VERTICES_MAX {
                    colours[at] = colour;
                    #[allow(clippy::cast_precision_loss, reason = "a byte")]
                    let share =
                        (f64::from(alpha as f32) * f64::from(look.peak) * f64::from(BYTE)) as f32;
                    self.mountain[at] = share;
                }
            }
        }
        let fade = 1.0 / distance(self.centre, [self.centre[0], y1 + 1.0, 0.0]) * FADE;
        let (top, bottom, left, right) = (floor(y1), floor(y0), floor(x0), floor(x1));
        let mut highest = HIGHEST_START;
        let (mut v, mut row_base, mut picture_row) = (0.0f32, 0u32, 0u32);
        self.triangles = 0;
        let mut y = top;
        while bottom < y && y >= 0 {
            let mut u = 0.0f32;
            let (mut tile_base, mut picture_tile) = (row_base, 0u32);
            let mut x = left.max(0);
            while x < right {
                #[allow(clippy::cast_sign_loss, reason = "not below zero")]
                let tile = (x as u32, y as u32);
                let corners = corners(ground, tile);
                highest = corners.height.iter().fold(highest, |h, c| if h <= *c { *c } else { h });
                let quad = Quad { vertex: tile_base, picture: picture_row + picture_tile };
                self.tile(tile, quad, (u, v), &grid(&corners), (&colours, fade));
                (x, u, tile_base, picture_tile) = (x + 1, u + 0.5, tile_base + 3, picture_tile + 3);
            }
            v += 0.5;
            y -= 1;
            row_base = tile_base + 2 * side + 1;
            picture_row += 3 * side;
        }
        self.raise(highest);
        self.normals();
        assert!(self.triangles as usize <= TRIANGLES_MAX, "bounded triangles");
        assert!(self.side <= SIDE_MAX, "a bounded grid");
    }

    /// One tile's nine quads, `quad` the tile's top left grid and picture indices.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "small coordinates; the x87's wider sums, stored as f32"
    )]
    fn tile(
        &mut self,
        (x, y): (u32, u32),
        quad: Quad,
        (u, v): (f32, f32),
        grid: &Grid,
        (colours, fade): (&[[f32; 3]; VERTICES_MAX], f32),
    ) {
        let n = self.side;
        let (column, high) = (x as f32, y as f32 + 1.0);
        for j in 0..3u8 {
            let below = high - (f64::from(j + 1) * f64::from(THIRD)) as f32;
            let at_top = high - f32::from(j) * THIRD;
            let (v_top, v_below) = (v + f32::from(j) * THIRD * 0.5, f32::from(j + 1) * SIXTH + v);
            for i in 0..3u8 {
                let s = f32::from(i) * THIRD;
                let (left, right) =
                    (column + s, (f64::from(column) + f64::from(i + 1) * f64::from(THIRD)) as f32);
                let (u_left, u_right) = (u + s * 0.5, f32::from(i + 1) * SIXTH + u);
                let (fi, fj) = (usize::from(i), usize::from(j));
                let b = quad.vertex + u32::from(j) * n + u32::from(i);
                let p = quad.picture + u32::from(j) * n + u32::from(i);
                let points = [
                    (
                        b + n,
                        p + n,
                        [left, below, grid.1[fi][fj + 1]],
                        [u_left, v_below],
                        grid.0[fi][fj + 1],
                    ),
                    (b, p, [left, at_top, grid.1[fi][fj]], [u_left, v_top], grid.0[fi][fj]),
                    (
                        b + 1,
                        p + 1,
                        [right, at_top, grid.1[fi + 1][fj]],
                        [u_right, v_top],
                        grid.0[fi + 1][fj],
                    ),
                    (
                        b + n + 1,
                        p + n + 1,
                        [right, below, grid.1[fi + 1][fj + 1]],
                        [u_right, v_below],
                        grid.0[fi + 1][fj + 1],
                    ),
                ];
                self.quad(&points, (colours, fade));
            }
        }
        assert!(self.triangles as usize <= TRIANGLES_MAX, "bounded triangles");
        assert!(quad.vertex <= n * n, "a tile inside the grid");
    }

    /// One quad's points `A`, `B`, `C`, `D` (grid index, picture index, position, texture
    /// coordinates, ground colour): its alphas measured from the centre at the height it last
    /// held, then its colours each measured at its own point's height, its two triangles
    /// `(A, B, D)` and `(B, C, D)`. A point outside the grid is not written.
    fn quad(&mut self, points: &[Point; 4], (colours, fade): (&[[f32; 3]; VERTICES_MAX], f32)) {
        let count = self.side * self.side;
        let alphas = points.map(|p| held(FADE - distance(self.centre, p.2) * fade));
        for (k, &(at, picture, position, uv, ground)) in points.iter().enumerate() {
            self.centre[2] = position[2];
            let share = held(FADE - distance(self.centre, position) * fade - 1.0);
            let own = colours.get(picture as usize).copied().unwrap_or([0.0; 3]);
            let colour = blend3(own, share, ground, 1.0 - share);
            if at < count {
                self.ground[at as usize] = position;
                let colour = packed(colour, alphas[k]);
                self.vertices[at as usize] =
                    Vertex { position, normal: [0.0, 0.0, 1.0], colour, uv };
            }
        }
        let [a, b, c, d] = points.map(|p| p.0);
        if a.max(b).max(c).max(d) < count && (self.triangles as usize) + 2 <= TRIANGLES_MAX {
            let first = self.triangles as usize * 3;
            for (k, index) in [a, b, d, b, c, d].into_iter().enumerate() {
                self.indices[first + k] = u16::try_from(index).expect("bounded by the grid");
            }
            self.triangles += 2;
        }
        assert!(alphas.iter().all(|a| (0.0..=1.0).contains(a)), "alphas are shares");
        assert!(self.triangles as usize <= TRIANGLES_MAX, "bounded triangles");
    }

    /// The mountain's heights: `(highest + picture) · (1 − w) + w · ground`, `w` the squared
    /// distance of the grid point from the grid's middle over the squared half grid, at most 1.
    #[allow(clippy::cast_precision_loss, reason = "a small grid")]
    fn raise(&mut self, highest: f32) {
        let side = self.side;
        let middle = (side as f32 - 1.0) * 0.5;
        let scale = 1.0 / squared([middle, middle, 0.0], [middle, 0.0, 0.0]);
        for row in 0..side {
            for column in 0..side {
                let at = (row + column * side) as usize;
                let share =
                    squared([middle, middle, 0.0], [column as f32, row as f32, 0.0]) * scale;
                let share = if share > 1.0 { 1.0 } else { share };
                self.mountain[at] =
                    (highest + self.mountain[at]) * (1.0 - share) + share * self.ground[at][2];
            }
        }
        assert!(side <= SIDE_MAX, "a bounded grid");
        assert!(self.mountain.iter().all(|h| h.is_finite()), "heights on numbers");
    }

    /// Every point's normal: the sum of its triangles' upward face normals, each as long as
    /// twice its triangle's area, made unit (`GEModel::ComputeModelNormals`, **[likely]**).
    fn normals(&mut self) {
        let count = self.vertex_count();
        let mut sums = [[0.0f32; 3]; VERTICES_MAX];
        for triangle in self.indices[..self.triangles as usize * 3].chunks_exact(3) {
            let [a, b, d] = [0, 1, 2].map(|k| self.vertices[usize::from(triangle[k])].position);
            let (e, f) =
                ([d[0] - a[0], d[1] - a[1], d[2] - a[2]], [b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
            let face =
                [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]];
            for &k in triangle {
                let sum = &mut sums[usize::from(k)];
                (sum[0], sum[1], sum[2]) = (sum[0] + face[0], sum[1] + face[1], sum[2] + face[2]);
            }
        }
        for (vertex, sum) in self.vertices[..count].iter_mut().zip(&sums) {
            let length = rts_engine::scalar::sqrt(squared(*sum, [0.0; 3]));
            vertex.normal = if length > 0.0 { sum.map(|c| c / length) } else { [0.0, 0.0, 1.0] };
        }
        assert!(self.vertices[..count].iter().all(|v| v.normal[2] >= -1.0), "unit normals");
        assert!(count <= VERTICES_MAX, "a bounded grid");
    }

    /// One frame's clock (004f6e2c): rising by `milliseconds` over the record's delay, then
    /// standing for its lifetime and sinking back over the delay. Returns whether the effect has
    /// ended (the original's 7).
    pub fn advance(&mut self, look: &Look, milliseconds: f32) -> bool {
        assert!(look.rise_milliseconds > 0, "a rise that takes time");
        assert!(milliseconds.is_finite() && milliseconds >= 0.0, "a frame's time");
        let step = rts_engine::scalar::round_ties_even(milliseconds).max(1);
        if !self.risen {
            self.since_shake = self.since_shake.saturating_add(step);
            #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
            let risen = milliseconds / look.rise_milliseconds as f32 + self.rise;
            self.rise = risen;
            if 1.0 <= self.rise {
                self.rise = 1.0;
                self.risen = true;
                self.remaining = look.lifetime_milliseconds.saturating_add(look.rise_milliseconds);
            }
            return false;
        }
        self.remaining = self.remaining.saturating_sub(step);
        if self.remaining < look.rise_milliseconds {
            self.settled = false;
            #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
            let left = self.remaining as f32 / look.rise_milliseconds as f32;
            self.rise = left.max(0.0);
        }
        self.remaining < 0
    }

    /// One frame's mesh (004f6838): while the mountain moves, each point's height between its
    /// ground and its mountain by the share risen, and, when more than the record's interval has
    /// passed since the last, each point near the middle shaken off its ground point by two
    /// draws of `random`; the normals again; standing still once fully risen.
    #[allow(clippy::cast_possible_truncation, reason = "the x87's wider offsets, stored as f32")]
    pub fn pose(&mut self, look: &Look, random: &mut Random) {
        if self.settled {
            return;
        }
        let count = self.vertex_count();
        let (rise, after) = (self.rise, 1.0 - self.rise);
        if self.since_shake > look.shake_interval_milliseconds {
            self.since_shake = 0;
            let reach = [self.centre[0], self.bounds[3] - SHAKE_INSET, self.centre[2]];
            let scale = 1.0 / squared(self.centre, reach);
            for at in 0..count {
                let ground = self.ground[at];
                self.centre[2] = ground[2];
                let weight = held(1.0 - squared(self.centre, ground) * scale);
                let moved = |base: f32, draw: f64| {
                    let offset = (draw + draw - 1.0) * f64::from(after) * f64::from(weight);
                    (offset * f64::from(look.shake) + f64::from(base)) as f32
                };
                let (x, y) =
                    (moved(ground[0], random.fraction()), moved(ground[1], random.fraction()));
                let z = after * ground[2] + self.mountain[at] * rise;
                self.vertices[at].position = [x, y, z];
            }
        } else {
            for at in 0..count {
                self.vertices[at].position[2] =
                    after * self.ground[at][2] + rise * self.mountain[at];
            }
        }
        self.normals();
        if self.rise == 1.0 {
            self.settled = true;
        }
        assert!(self.vertices[..count].iter().all(|v| v.position[2].is_finite()), "placed");
        assert!(!self.settled || self.rise == 1.0, "still only once risen");
    }
}

/// How the volcano draws (`004f6bf5`): alpha blended (4, 5), its graphic's alpha test, lit with
/// its points' colours and alphas as the material, depth tested and written, both faces
/// (**[port]**), under `fog`.
pub fn state(alpha_above: u8, lighting: Lighting, fog: Option<render::raster::Fog>) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::TestWrite,
        cull: Cull::None,
        alpha_above: Some(alpha_above),
        lighting: Some(Lighting { vertex_colour: true, ..lighting }),
        fog,
        ..State::USUAL
    };
    assert_eq!(state.blend, Blend::Alpha, "blended (4, 5)");
    assert!(state.lighting.is_some_and(|l| l.vertex_colour), "lit by its points' colours");
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's record 35 ("Volcano - effect"): peak 2.5, amplitude 0.05, a 10 s rise, 50 ms
    /// between shakes, standing 300 s.
    const LOOK: Look = Look {
        peak: 2.5,
        shake: 0.05,
        rise_milliseconds: 10_000,
        shake_interval_milliseconds: 50,
        lifetime_milliseconds: 300_000,
    };

    fn built(at: (f32, f32), alpha: u32) -> Volcano {
        let height = |_: u32, _: u32| 1.0;
        let terrain = |_: u32, _: u32| Some([0.4, 0.6, 0.2]);
        let tint = |_: u32, _: u32| [1.0; 3];
        let ground = Ground { height: &height, terrain: &terrain, tint: &tint };
        let texels = [(alpha << 24) | 0x00ff_0000; 19 * 19];
        let picture = Picture { width: 19, height: 19, texels: &texels };
        let mut volcano = Volcano::new(at);
        volcano.build(&LOOK, &ground, &picture);
        volcano
    }

    /// A square at a whole point spans six tiles: 19 points a side, 18 triangles a tile, the
    /// first point the top left corner (`⌊x0⌋`, `⌊y1⌋ + 1`), and every point on the ground.
    #[test]
    fn the_grid_covers_six_tiles_from_the_top_row() {
        let volcano = built((100.0, 50.0), 0xff);
        assert_eq!(volcano.side(), SIDE_MAX);
        assert_eq!(volcano.triangles as usize, TRIANGLES_MAX);
        assert_eq!(volcano.vertices[0].position, [97.0, 54.0, 1.0]);
        let last = volcano.vertices[VERTICES_MAX - 1].position;
        assert_eq!([last[0], last[1]], [103.0, 48.0], "the bottom right corner");
        assert!(volcano.vertices.iter().all(|v| v.position[2] == 1.0), "built on the ground");
        assert!(volcano.indices.iter().all(|i| usize::from(*i) < VERTICES_MAX));
    }

    /// The alpha fades from opaque near the centre (100, 51) to clear three tiles away, and the
    /// colour from the picture's red to the ground's colour, lit at 0.65 over 0.35.
    #[test]
    fn it_fades_into_the_ground() {
        let volcano = built((100.0, 50.0), 0xff);
        let at = |x: f32, y: f32| {
            volcano.vertices.iter().find(|v| v.position[0] == x && v.position[1] == y).unwrap()
        };
        assert_eq!(at(100.0, 51.0).colour >> 24, 0xff, "opaque at the centre");
        assert_eq!(at(100.0, 51.0).colour & 0x00ff_ffff, 0x00ff_0000, "the picture's red");
        assert_eq!(at(97.0, 54.0).colour >> 24, 0, "clear at the corner");
        let edge = at(97.0, 51.0).colour;
        assert_eq!(edge >> 24, 0, "clear three tiles out");
        // 0.4 · 0.65 + 0.35 = 0.61, 0.6 · 0.65 + 0.35 = 0.74, 0.2 · 0.65 + 0.35 = 0.48.
        assert_eq!(edge & 0x00ff_ffff, 0x009c_bd7a, "the lit ground");
    }

    /// The mountain stands the picture's share of the peak above the highest corner at the
    /// middle and stays on the ground at the square's corners, rising over the delay.
    #[test]
    fn it_rises_to_the_mountain_and_sinks_back() {
        let mut volcano = built((100.0, 50.0), 0xff);
        let middle = (9 + 9 * 19) as usize;
        assert!(
            (volcano.mountain[middle] - 3.5).abs() < 1.0e-5,
            "the peak over the highest corner"
        );
        assert_eq!(volcano.mountain[0], 1.0, "a corner on the ground");
        let mut random = Random::with_state(1);
        assert!(!volcano.advance(&LOOK, 5_000.0), "half risen");
        volcano.pose(&LOOK, &mut random);
        assert!((volcano.vertices[middle].position[2] - 2.25).abs() < 1.0e-5, "half way");
        assert!(!volcano.advance(&LOOK, 5_000.0), "risen");
        volcano.pose(&LOOK, &mut random);
        assert_eq!(volcano.vertices[middle].position[2], volcano.mountain[middle], "standing");
        assert!(volcano.settled, "still once risen");
        let mut ended = false;
        for _ in 0..3_099 {
            ended = volcano.advance(&LOOK, 100.0);
            assert!(!ended, "standing, then sinking");
        }
        assert!(volcano.rise() < 0.02, "nearly sunk");
        for _ in 0..2 {
            ended = volcano.advance(&LOOK, 100.0);
        }
        assert!(ended, "gone after the delay, the lifetime and the delay again");
    }

    /// While it rises past the interval, points near the middle shake off their ground points by
    /// the generator's draws, two a point, and points far out do not move.
    #[test]
    fn it_shakes_near_the_middle_while_rising() {
        let mut volcano = built((100.0, 50.0), 0xff);
        let mut random = Random::with_state(1);
        assert!(!volcano.advance(&LOOK, 60.0));
        volcano.pose(&LOOK, &mut random);
        let count = volcano.vertex_count();
        let moved = (0..count)
            .filter(|&k| {
                let (p, g) = (volcano.vertices[k].position, volcano.ground[k]);
                p[0] != g[0] || p[1] != g[1]
            })
            .count();
        assert!((70..=100).contains(&moved), "the points within 1.8 of the middle: {moved}");
        assert_eq!(volcano.vertices[0].position[0], 97.0, "a corner holds still");
        let mut replay = Random::with_state(1);
        for _ in 0..count * 2 {
            replay.fraction();
        }
        assert_eq!(random, replay, "two draws a point");
    }
}
