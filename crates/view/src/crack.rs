//! The earthquake's ground marking (`EEE3DEarthquake`, `dbgfxeffects` effect type 26, kind 0x1a
//! in the effect factory `CreateGroundMarkingEffect_004fbc68`; `notes/calamities.md` 4.2): a
//! strip four tiles wide laid on the ground from one point toward another, growing along its
//! length. The earthquake lays one from its caster to its point as it is cast (`Begin`
//! 004a9fb6) and one along each crack (`CreateCrack` 004aa2c9).
//!
//! - **Its frame** (constructor 004e3ef4): the vector from the start to the end, its length
//!   (`+0x84`), the segments `_ftol` of the length (`+0x88`, a tile each), and a transformation
//!   at the start turned to face along the vector (`SetOrientationYPR(UMArcTan2(−dx, dy))`).
//! - **Its strip** (`CreateModel` 004e4089, `PrepareDraw` 004e4720): five vertices a row across
//!   it at −2, −1, 0, 1 and 2 tiles, the first row at the start and row `k + 1` a tile further,
//!   or at the strip's reach (`+0x7c`) when that is shorter; each vertex through the
//!   transformation to the ground's height (`PointWithTerrainHeight_004c0201`) plus 0.01
//!   (`DAT_0082780c`). Texture `u` runs 0 to 1 across, `v` a quarter a tile along; a cut row's
//!   `v` follows its reach. Eight triangles a segment, as `CreateModel` lists them.
//! - **How it draws** (`DrawModel` 004e4abb): the graphic's texture, blended (4, 5), the
//!   terrain's lighting.
//!
//! - **How it grows** (slot 19, 004e4ca3, read from the disassembly; the effect manager's
//!   `Update` 004fc94e runs it every tick, before the calamities, with the tick's milliseconds
//!   `DAT_00919774 + 0x98`) **[sure]**: the constructor sets the reach (`+0x7c`) to 0, the speed
//!   (`+0x80`) to the length over the graphic record's lifetime (`EEGraphicEffect +0x74`,
//!   `dbgfxeffects` 0x8c, milliseconds) and the growing flag (`+0x90`). While growing, the reach
//!   gains `ms × speed`; once past the length it stops growing (unclamped) and holds for 15 000 ms
//!   (`+0x8c`, `0x466a6000`); once that has run below 0 it shrinks (`+0x91`), losing `ms ×
//!   speed` a tick, and the effect ends (the update answers 7) when the reach is below 0
//!   (`DAT_00824e64`). So a strip outlives the calamity that laid it, by the hold and its
//!   shrinking. [`Growth`] keeps it.

use render::raster::{Blend, Cull, Depth, Fog, State, Vertex};

/// The most segments a strip draws: a crack is a radius long (7 in the user's data) and the
/// caster's strip at most a prophet's range.
pub const SEGMENTS_MAX: u32 = 64;
/// Vertices a row, across the strip.
const ACROSS: u32 = 5;
/// The room a strip's vertices and indices need.
pub const VERTICES_MAX: usize = (ACROSS * (SEGMENTS_MAX + 1)) as usize;
pub const INDICES_MAX: usize = (24 * SEGMENTS_MAX) as usize;
/// How far above the ground a strip lies (`DAT_0082780c`).
pub const LIFT: f32 = 0.01;
/// Texture `v` a tile along (`DAT_00825450`).
const V_PER_TILE: f32 = 0.25;

const _: () = assert!(VERTICES_MAX <= u16::MAX as usize, "indices fit u16");

/// One strip: from `start` toward `end`, grown to `reach` tiles of its length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crack {
    pub start: (f32, f32),
    pub end: (f32, f32),
    pub reach: f32,
}

impl Crack {
    /// Its length in tiles (`+0x84`) and its segments (`+0x88`, `_ftol` of it, held to
    /// [`SEGMENTS_MAX`]).
    pub fn segments(&self) -> (f32, u32) {
        let (dx, dy) = (self.end.0 - self.start.0, self.end.1 - self.start.1);
        let length = rts_engine::scalar::sqrt(dx * dx + dy * dy);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held")]
        let segments = (length.clamp(0.0, SEGMENTS_MAX as f32)) as u32;
        assert!(segments <= SEGMENTS_MAX, "a bounded strip");
        assert!(length >= 0.0 || length.is_nan(), "a length");
        (length, segments)
    }
}

/// How long a grown strip holds before it shrinks, in milliseconds (`0x466a6000`).
pub const HOLD_MILLISECONDS: f32 = 15_000.0;

/// A strip's reach as its effect's update (004e4ca3) moves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    /// The reach in tiles (`+0x7c`).
    pub reach: f32,
    /// Tiles a millisecond (`+0x80`).
    pub speed: f32,
    /// The strip's length (`+0x84`).
    pub length: f32,
    /// The hold's milliseconds left (`+0x8c`).
    pub hold: f32,
    /// Growing (`+0x90`) and shrinking (`+0x91`).
    pub growing: bool,
    pub shrinking: bool,
}

impl Growth {
    /// As the constructor (004e3ef4) leaves it: nothing reached, growing, the speed the length
    /// over `lifetime` milliseconds (the record's unsigned lifetime, divided in extended
    /// precision, then stored).
    #[allow(clippy::cast_possible_truncation, reason = "stored as the original stores it")]
    pub fn new(length: f32, lifetime: u32) -> Growth {
        let speed = (f64::from(length) / f64::from(lifetime)) as f32;
        let growth =
            Growth { reach: 0.0, speed, length, hold: 0.0, growing: true, shrinking: false };
        assert!(growth.growing && !growth.shrinking, "it starts growing");
        assert!(growth.reach == 0.0, "from nothing");
        growth
    }

    /// One update of `milliseconds`; false when the effect ends (the update's 7).
    #[allow(clippy::cast_possible_truncation, reason = "stored as the original stores it")]
    pub fn update(&mut self, milliseconds: f32) -> bool {
        assert!(!(self.growing && self.shrinking), "never both");
        // The step is `ms × speed` on the x87 stack, added to the reach there and stored.
        let step = f64::from(milliseconds) * f64::from(self.speed);
        if self.growing {
            self.reach = (f64::from(self.reach) + step) as f32;
            if self.reach > self.length {
                self.growing = false;
                self.hold = HOLD_MILLISECONDS;
            }
        } else if self.shrinking {
            self.reach = (f64::from(self.reach) - step) as f32;
            // `jae` past the end: a NaN reach ends it too.
            if self.reach.is_nan() || self.reach < 0.0 {
                return false;
            }
        } else {
            self.hold -= milliseconds;
            if self.hold.is_nan() || self.hold < 0.0 {
                self.shrinking = true;
            }
        }
        assert!(!(self.growing && self.shrinking), "never both");
        true
    }
}

/// The strip's vertices and triangles for `crack` on the ground `height`; returns how many of
/// each were written. `vertices` and `indices` hold at least [`VERTICES_MAX`] and
/// [`INDICES_MAX`].
#[allow(clippy::cast_precision_loss, reason = "rows of a short strip")]
pub fn strip(
    crack: &Crack,
    height: &dyn Fn(f32, f32) -> f32,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> (usize, usize) {
    assert!(vertices.len() >= VERTICES_MAX && indices.len() >= INDICES_MAX, "room");
    let (length, segments) = crack.segments();
    if segments == 0 || !crack.reach.is_finite() {
        return (0, 0);
    }
    // The transformation's rows: local +y along the strip, local +x to its right.
    let (along_x, along_y) =
        ((crack.end.0 - crack.start.0) / length, (crack.end.1 - crack.start.1) / length);
    let place = |x: f32, y: f32, v: f32, u: f32| {
        let (wx, wy) =
            (crack.start.0 + x * along_y + y * along_x, crack.start.1 - x * along_x + y * along_y);
        Vertex {
            position: [wx, wy, height(wx, wy) + LIFT],
            normal: [0.0, 0.0, 1.0],
            colour: 0xffff_ffff,
            uv: [u, v],
        }
    };
    let reach = crack.reach.clamp(0.0, length);
    for (column, x) in (0..ACROSS).zip([-2.0f32, -1.0, 0.0, 1.0, 2.0]) {
        vertices[column as usize] = place(x, 0.0, 0.0, column as f32 * 0.25);
    }
    for k in 0..segments {
        let row = (k + 1) as f32;
        let (y, v) = if row <= reach {
            (row, V_PER_TILE * row)
        } else {
            (
                reach,
                ((1.0 - (row - reach)) * V_PER_TILE + V_PER_TILE * k as f32 + V_PER_TILE)
                    - V_PER_TILE,
            )
        };
        for (column, x) in (0..ACROSS).zip([-2.0f32, -1.0, 0.0, 1.0, 2.0]) {
            vertices[((k + 1) * ACROSS + column) as usize] = place(x, y, v, column as f32 * 0.25);
        }
    }
    let mut used = 0;
    for k in 0..segments {
        let at = |n: u32| u16::try_from(k * ACROSS + n).expect("a bounded strip");
        // `CreateModel`'s eight triangles: the next row's vertex, this row's, and so on across.
        for c in 0..4 {
            let pair =
                [at(ACROSS + c), at(c), at(ACROSS + c + 1), at(ACROSS + c + 1), at(c), at(c + 1)];
            indices[used..used + 6].copy_from_slice(&pair);
            used += 6;
        }
    }
    let made = ((segments + 1) * ACROSS) as usize;
    assert!(made <= VERTICES_MAX && used <= INDICES_MAX, "within the room");
    assert!(indices[..used].iter().all(|i| usize::from(*i) < made), "inside the vertices");
    (made, used)
}

/// How a strip draws (`EEE3DEarthquake::DrawModel` 004e4abb): blended (4, 5) where its alpha is
/// above its graphic's reference `alpha_above`, depth tested and not written, both faces, under
/// `fog`.
pub fn state(alpha_above: u8, fog: Option<Fog>) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Test,
        cull: Cull::None,
        alpha_above: Some(alpha_above),
        fog,
        ..State::USUAL
    };
    assert_eq!(state.blend, Blend::Alpha, "blended (4, 5)");
    assert_eq!(state.depth, Depth::Test, "over the ground");
    state
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Crack, Growth, HOLD_MILLISECONDS, INDICES_MAX, VERTICES_MAX, strip};
    use render::raster::Vertex;
    use std::vec;

    /// A strip three and a half tiles long along +x has three segments of five vertices a row,
    /// four tiles wide across it, at the ground plus the lift; grown to 1.5 tiles, its rows
    /// past the reach stop there, their `v` following it.
    #[test]
    fn a_strip_lies_along_its_line_and_stops_at_its_reach() {
        let mut vertices = vec![Vertex::default(); VERTICES_MAX];
        let mut indices = vec![0u16; INDICES_MAX];
        let crack = Crack { start: (10.0, 10.0), end: (13.5, 10.0), reach: 1.5 };
        let (made, used) = strip(&crack, &|_, _| 2.0, (&mut vertices, &mut indices));
        assert_eq!((made, used), (20, 72));
        let at = |n: usize| vertices[n].position;
        // The first row across the start: +y local is +x, so local +x (right) is −y.
        assert_eq!(at(0), [10.0, 12.0, 2.01]);
        assert_eq!(at(4), [10.0, 8.0, 2.01]);
        assert_eq!(at(7), [11.0, 10.0, 2.01], "row 1 a tile along");
        assert_eq!(at(12), [11.5, 10.0, 2.01], "row 2 cut at the reach");
        assert_eq!(vertices[12].uv, [0.5, 0.375]);
        assert_eq!(vertices[7].uv, [0.5, 0.25]);
        assert_eq!(indices[..6], [5, 0, 6, 6, 0, 1], "CreateModel's first two triangles");
    }

    /// A crack 7 tiles long on a 2000 ms graphic grows 0.175 tiles a 50 ms tick: past its length
    /// on the 40th update (the stored sums of 0.175 round just past 7), holds 15 000 ms (301
    /// updates, the last taking the hold below 0 and starting the shrink), then shrinks and ends
    /// on the update that takes it below 0.
    #[test]
    fn a_strip_grows_over_its_lifetime_holds_and_shrinks() {
        let mut growth = Growth::new(7.0, 2000);
        assert_eq!(growth.speed, 0.0035);
        let mut updates = 0u32;
        while growth.growing {
            assert!(growth.update(50.0));
            updates += 1;
        }
        assert_eq!(updates, 40);
        assert!(growth.reach > 7.0 && growth.hold == HOLD_MILLISECONDS);
        let mut held = 0u32;
        while !growth.shrinking {
            assert!(growth.update(50.0));
            held += 1;
        }
        assert_eq!(held, 301);
        let mut shrunk = 1u32;
        while growth.update(50.0) {
            shrunk += 1;
        }
        assert!(growth.reach < 0.0);
        assert!((39..=41).contains(&shrunk), "about as long as it grew: {shrunk}");
    }
}
