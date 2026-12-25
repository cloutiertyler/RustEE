//! Farms, drawn as the original's farm effect draws them (`notes/rendering.md`, "The farm is an
//! effect"): not the class's model but a ground grid over the farm's footprint, following the
//! terrain, under the crop texture, and once the farm is built, rows of upright stalk cards.
//!
//! The original (`EEE3DFarm`, effect kind 0x29, the class's graphic effect 10): its ground mesh
//! (`FUN_004e4f4a`) has a vertex at each tile corner of the `n × n` footprint (`n` the class's
//! tile size), at the terrain's height there plus 0.001 (`DAT_0082b7e4`), with the mesh's own
//! normal (`crate::slope`); the texture spans the footprint once, `u` from 0 at its low x to 1 and
//! `v` from 0 at its **high** y to 1 at its low. The stalks (`FUN_004e5ce1`): for each tile row
//! `y`, `rows` lines (the effect record's `+0x60`, `dbgfxeffects` 0x90) at `y + 1 − k / rows` for
//! `k` from 1 to `rows`, and along each line a card per tile, upright from the ground at its two
//! ends to `height` above (the record's `+0x18`, `dbgfxeffects` 0x7c), its texture's `u` running
//! on by 2 a tile (`DAT_00825784`) along the line and `v` from 0 at the ground to 1 at the top,
//! all with the normal (1, −1, 1) normalized.
//!
//! **The wind in the stalks** (`EEE3DFarm::Update` 004e76be, 004e68aa): a table of 64 places round
//! a circle of the record's `+0x2c` (0xb4: 0.05 tiles). Two hands walk it a place each the
//! record's `+0x28` (0xb0: 100 ms), one forward and one back, at most one a frame; the cards'
//! tops at the even columns stand at the forward hand's place from their feet and those at the
//! odd columns at the other's ([`Sway`]). A farm still being built does not sway.
//!
//! **Drawing** (`PrepareDraw` 004e69c6, `DrawGround` 004e7399): alpha blended (4, 5), both
//! faces, with the graphic's alpha test. A farm in sight is lit as the **terrain** is
//! (`FUN_005049d6`); one the player only remembers shows as it was last seen under half the
//! units' light ([`remembered_light`], `FUN_00504d17`).

use crate::model::Sun;
use render::raster::{Blend, Cull, Depth, State, Vertex};
use rts_engine::scalar::{cos, sin};

/// The largest footprint drawn, in tiles a side (`game::units` bounds footprints alike).
pub const FARM_TILES_MAX: u32 = 16;
/// How far above the terrain the ground is drawn (`DAT_0082b7e4`).
pub const GROUND_LIFT: f32 = 0.001;
/// How far the stalks' texture runs along a line in one tile (`DAT_00825784`).
pub const STALK_U_PER_TILE: f32 = 2.0;
/// Stalk lines a tile at most.
pub const STALK_ROWS_MAX: u32 = 8;
/// The ground's vertices and indices at most: a corner a vertex, two triangles a tile.
pub const GROUND_VERTICES_MAX: usize = ((FARM_TILES_MAX + 1) * (FARM_TILES_MAX + 1)) as usize;
pub const GROUND_INDICES_MAX: usize = (FARM_TILES_MAX * FARM_TILES_MAX * 6) as usize;
/// The stalks' vertices and indices at most: four corners and two triangles a card.
pub const STALK_CARDS_MAX: usize = (FARM_TILES_MAX * FARM_TILES_MAX * STALK_ROWS_MAX) as usize;
const _: () = assert!(GROUND_VERTICES_MAX <= u16::MAX as usize, "indices fit u16");
const _: () = assert!(STALK_CARDS_MAX * 4 <= u16::MAX as usize, "indices fit u16");
const _: () = assert!(GROUND_LIFT > 0.0 && STALK_U_PER_TILE > 0.0);

/// The places round the stalks' circle.
pub const SWAY_STEPS: u8 = 64;
const _: () = assert!(SWAY_STEPS.is_power_of_two());

/// What a farm effect record gives: the stalks' height in tiles, their lines a tile, and how
/// far their tops swing and how long a step of the swing takes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub stalk_height: f32,
    pub stalk_rows: u32,
    pub sway: f32,
    pub sway_milliseconds: f32,
}

/// Where a farm's stalks are in their swing: the share of the step under way, and the two
/// hands' places once the first step is done (`+0xa8` back and `+0xac` forward).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sway {
    progress: f32,
    hands: Option<(u8, u8)>,
}

impl Sway {
    /// A frame of `milliseconds` on a farm that is built (004e76be): a step at most.
    pub fn step(&mut self, look: &Look, milliseconds: f32) {
        assert!(milliseconds >= 0.0 && milliseconds.is_finite(), "a frame's time");
        if look.sway_milliseconds <= 0.0 {
            return;
        }
        self.progress += milliseconds / look.sway_milliseconds;
        if self.progress > 1.0 {
            self.progress -= 1.0;
            let (back, forward) = self.hands.unwrap_or((0, 0));
            let back = back.checked_sub(1).unwrap_or(SWAY_STEPS - 1);
            self.hands = Some((back, (forward + 1) % SWAY_STEPS));
        }
        assert!(self.progress >= 0.0, "time runs on");
        assert!(self.hands.is_none_or(|(b, f)| b < SWAY_STEPS && f < SWAY_STEPS), "on the circle");
    }

    /// Where the tops stand from their feet, in tiles: the even columns', then the odd ones'.
    pub fn tops(&self, look: &Look) -> [(f32, f32); 2] {
        let Some((back, forward)) = self.hands else { return [(0.0, 0.0); 2] };
        assert!(look.sway.is_finite(), "a swing on numbers");
        let place = |hand: u8| {
            let angle = f32::from(hand) * (core::f32::consts::TAU / f32::from(SWAY_STEPS));
            (cos(angle) * look.sway, sin(angle) * look.sway)
        };
        let tops = [place(forward), place(back)];
        assert!(tops.iter().all(|t| t.0.abs() <= look.sway.abs() + 1.0e-6), "on the circle");
        tops
    }
}

/// The light on a farm the player only remembers (`FUN_00504d17`): half the units' light
/// `units`, ambient and sun.
pub fn remembered_light(units: &Sun) -> Sun {
    let light = units.halved();
    assert!(light.ambient[0] <= units.ambient[0], "dimmer");
    assert_eq!(light.toward, units.toward, "the same sun");
    light
}

/// One farm to draw: the low corner of its footprint in tiles, its side, and whether it is
/// built (stalks only then: `EEE3DFarm::virtual_2` draws them once the unit's `+0x340` is set).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Farm {
    pub corner: (u32, u32),
    pub size: u32,
    pub built: bool,
}

/// The low corner of the `size`-tile footprint of a building centred at `center`, as the
/// simulation places footprints (`game::units::footprint_corner`).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a tile of a map at most 512 wide"
)]
pub fn corner(center: (f32, f32), size: u32) -> (u32, u32) {
    assert!((1..=FARM_TILES_MAX).contains(&size), "a bounded footprint");
    assert!(center.0.is_finite() && center.1.is_finite(), "a place");
    let low = |at: f32| (at - size as f32 * 0.5 + 0.5).max(0.0) as u32;
    let found = (low(center.0), low(center.1));
    assert!(found.0 as f32 <= center.0.max(0.0), "below the centre");
    assert!(found.1 as f32 <= center.1.max(0.0), "below the centre");
    found
}

/// The terrain under a farm: its height at a place, and the mesh's normal at a tile corner.
pub type Slope<'a> = (&'a dyn Fn(f32, f32) -> f32, &'a dyn Fn(u32, u32) -> [f32; 3]);

/// The farm's ground: a vertex at each tile corner of the footprint at the terrain's height
/// (`height`, sampled at corners) plus [`GROUND_LIFT`] with the mesh's `normal` there, two
/// triangles a tile (004e4f4a). Returns the vertices and indices written; `vertices` and
/// `indices` hold at least [`GROUND_VERTICES_MAX`] and [`GROUND_INDICES_MAX`].
#[allow(clippy::cast_precision_loss, reason = "corners of a map at most 512 wide")]
pub fn ground(
    farm: &Farm,
    (height, normal): Slope<'_>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> (usize, usize) {
    assert!((1..=FARM_TILES_MAX).contains(&farm.size), "a bounded footprint");
    assert!(vertices.len() >= GROUND_VERTICES_MAX && indices.len() >= GROUND_INDICES_MAX);
    let n = farm.size;
    let side = n + 1;
    let (x0, y0) = (farm.corner.0 as f32, farm.corner.1 as f32);
    for j in 0..side {
        for i in 0..side {
            let (x, y) = (x0 + i as f32, y0 + j as f32);
            vertices[(j * side + i) as usize] = Vertex {
                position: [x, y, height(x, y) + GROUND_LIFT],
                normal: normal(farm.corner.0 + i, farm.corner.1 + j),
                colour: 0xffff_ffff,
                uv: [i as f32 / n as f32, (n - j) as f32 / n as f32],
            };
        }
    }
    let mut used = 0usize;
    for j in 0..n {
        for i in 0..n {
            let at = |di: u32, dj: u32| u16::try_from((j + dj) * side + i + di).expect("small");
            let corners = [at(0, 0), at(1, 0), at(1, 1), at(0, 0), at(1, 1), at(0, 1)];
            indices[used..used + 6].copy_from_slice(&corners);
            used += 6;
        }
    }
    let made = (side * side) as usize;
    assert!(made <= GROUND_VERTICES_MAX && used <= GROUND_INDICES_MAX, "within the room");
    assert!(vertices[..made].iter().all(|v| v.position[2].is_finite()), "heights on numbers");
    assert_eq!(used, (n * n * 6) as usize, "two triangles a tile");
    assert!(indices[..used].iter().all(|i| usize::from(*i) < made), "inside the vertices");
    (made, used)
}

/// The farm's stalks: [`Look::stalk_rows`] lines a tile row, a card a tile along each, upright
/// from the ground to [`Look::stalk_height`] above it, the tops at the even and the odd columns
/// moved by `tops` ([`Sway::tops`]). Returns the vertices and indices written;
/// `vertices` and `indices` hold at least `4 ×` and `6 ×` [`STALK_CARDS_MAX`].
#[allow(clippy::cast_precision_loss, reason = "corners of a map at most 512 wide")]
pub fn stalks(
    farm: &Farm,
    (look, tops): (&Look, [(f32, f32); 2]),
    height: &dyn Fn(f32, f32) -> f32,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> (usize, usize) {
    assert!((1..=FARM_TILES_MAX).contains(&farm.size), "a bounded footprint");
    assert!(vertices.len() >= STALK_CARDS_MAX * 4 && indices.len() >= STALK_CARDS_MAX * 6);
    let rows = look.stalk_rows.min(STALK_ROWS_MAX);
    // (1, −1, 1) normalized: each component 1 / √3.
    let length = 0.577_350_26;
    let normal = [length, -length, length];
    let (mut cards, n) = (0usize, farm.size);
    for row in (0..n).rev() {
        for k in 1..=rows {
            let y = (farm.corner.1 + row) as f32 + 1.0 - k as f32 / rows as f32;
            for i in 0..n {
                let x = (farm.corner.0 + i) as f32;
                let (low, high) = (height(x, y) + GROUND_LIFT, height(x + 1.0, y) + GROUND_LIFT);
                let u = i as f32 * STALK_U_PER_TILE;
                let corner = |position: [f32; 3], uv: [f32; 2]| Vertex {
                    position,
                    normal,
                    colour: 0xffff_ffff,
                    uv,
                };
                let first = cards * 4;
                let top = |column: u32, (x, z): (f32, f32)| {
                    let (dx, dy) = tops[(column % 2) as usize];
                    [x + dx, y + dy, z + look.stalk_height]
                };
                let far = u + STALK_U_PER_TILE;
                vertices[first] = corner([x, y, low], [u, 0.0]);
                vertices[first + 1] = corner([x + 1.0, y, high], [far, 0.0]);
                vertices[first + 2] = corner(top(i + 1, (x + 1.0, high)), [far, 1.0]);
                vertices[first + 3] = corner(top(i, (x, low)), [u, 1.0]);
                let base = u16::try_from(first).expect("bounded by STALK_CARDS_MAX");
                // Split from the low top corner to the high one on the ground.
                let card = [0, 1, 3, 1, 2, 3].map(|c| base + c);
                indices[cards * 6..cards * 6 + 6].copy_from_slice(&card);
                cards += 1;
            }
        }
    }
    assert_eq!(cards, (n * n * rows) as usize, "a card a tile a line");
    assert!(rows > 0 || cards == 0, "no lines, no cards");
    assert!(look.stalk_height >= 0.0, "stalks stand up");
    assert!(cards <= STALK_CARDS_MAX, "within the room");
    (cards * 4, cards * 6)
}

/// How the ground and the stalks draw: alpha blended (4, 5), both faces, depth tested and
/// written where the alpha test passes (`alpha_above`, the graphic's reference), textured with
/// wrapping, under `lighting` and `fog`.
pub fn state(
    alpha_above: u8,
    lighting: render::raster::Lighting,
    fog: Option<render::raster::Fog>,
) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::TestWrite,
        cull: Cull::None,
        alpha_above: Some(alpha_above),
        lighting: Some(lighting),
        fog,
        ..State::USUAL
    };
    assert_eq!(state.blend, Blend::Alpha, "blended (4, 5)");
    assert_eq!(state.cull, Cull::None, "both faces");
    assert!(state.lighting.is_some(), "lit as objects are");
    assert_eq!(state.alpha_above, Some(alpha_above), "the graphic's alpha test");
    assert_eq!(state.depth, Depth::TestWrite, "tested and written");
    state
}

#[cfg(test)]
mod tests {
    use super::{Farm, Look, Sway, corner, ground, stalks};
    use render::raster::Vertex;
    extern crate std;
    use std::vec;

    /// The user's farm record's own numbers.
    const LOOK: Look =
        Look { stalk_height: 0.3, stalk_rows: 3, sway: 0.05, sway_milliseconds: 100.0 };

    fn slope(x: f32, y: f32) -> f32 {
        x * 0.25 + y * 0.5
    }

    /// The ground of a 3-tile farm at (10, 20): 16 corners at the terrain's height plus the
    /// lift with the mesh's normal there, its texture spanning the footprint once with its top
    /// at the high y, two triangles a tile.
    #[test]
    fn the_ground_follows_the_terrain_under_one_texture() {
        let farm = Farm { corner: (10, 20), size: 3, built: false };
        let mut vertices = vec![Vertex::default(); super::GROUND_VERTICES_MAX];
        let mut indices = vec![0u16; super::GROUND_INDICES_MAX];
        #[allow(clippy::cast_precision_loss, reason = "a small corner")]
        let normal = |x: u32, y: u32| [x as f32, y as f32, 1.0];
        let (made, used) = ground(&farm, (&slope, &normal), (&mut vertices, &mut indices));
        assert_eq!((made, used), (16, 54));
        let far = vertices[15];
        assert_eq!(far.position[..2], [13.0, 23.0]);
        assert_eq!(far.normal, [13.0, 23.0, 1.0], "the mesh's normal at the corner");
        assert!((far.position[2] - (slope(13.0, 23.0) + super::GROUND_LIFT)).abs() < 1.0e-6);
        assert_eq!(vertices[0].uv, [0.0, 1.0], "the texture's bottom left at the low corner");
        assert_eq!(far.uv, [1.0, 0.0], "one texture over the footprint");
    }

    /// Three lines of stalks a tile row, a card a tile, from the ground up the stalks' height,
    /// the texture running 2 a tile along the line with its bottom row at the top; a farm is
    /// centred on its footprint. The tops alone move, the even columns' together and the odd
    /// ones' together.
    #[test]
    fn stalks_stand_in_lines() {
        let farm = Farm { corner: (4, 4), size: 2, built: true };
        let mut vertices = vec![Vertex::default(); super::STALK_CARDS_MAX * 4];
        let mut indices = vec![0u16; super::STALK_CARDS_MAX * 6];
        let tops = [(0.05, 0.0), (0.0, -0.05)];
        let room = (&mut vertices[..], &mut indices[..]);
        let (made, used) = stalks(&farm, (&LOOK, tops), &|_, _| 1.0, room);
        assert_eq!((made, used), (2 * 2 * 3 * 4, 2 * 2 * 3 * 6));
        assert!((vertices[0].position[1] - (5.0 + 1.0 - 1.0 / 3.0)).abs() < 1.0e-6, "top row");
        assert!((vertices[3].position[2] - (1.0 + super::GROUND_LIFT + 0.3)).abs() < 1.0e-6);
        assert_eq!(vertices[5].uv, [4.0, 0.0], "the second card runs on");
        assert_eq!(vertices[0].position[0], 4.0, "a foot stays");
        assert_eq!(vertices[3].position[0], 4.05, "an even column's top");
        let odd = (vertices[1].position, vertices[2].position);
        assert!((odd.1[1] - odd.0[1] + 0.05).abs() < 1.0e-6, "an odd column's top");
        assert_eq!(vertices[2].position, vertices[7].position, "neighbouring cards meet");
        assert_eq!(corner((5.0, 5.0), 2), (4, 4), "a 2-tile farm about its centre");
    }

    /// The swing: nothing until the first whole step, then a step a frame at most, the hands
    /// parting from place 0 and coming round after 64; a record without a time never sways.
    #[test]
    fn the_stalks_swing_a_step_at_a_time() {
        let mut sway = Sway::default();
        sway.step(&LOOK, 100.0);
        assert_eq!(sway.tops(&LOOK), [(0.0, 0.0); 2], "a whole step is not past it");
        sway.step(&LOOK, 250.0);
        assert_eq!(sway.hands, Some((63, 1)), "one step, however long the frame");
        let [even, odd] = sway.tops(&LOOK);
        assert!((even.0 - odd.0).abs() < 1.0e-6 && (even.1 + odd.1).abs() < 1.0e-6, "mirrored");
        assert!((even.0 * even.0 + even.1 * even.1).sqrt() - 0.05 < 1.0e-6, "on the circle");
        for _ in 0..63 {
            sway.step(&LOOK, 100.0);
        }
        assert_eq!(sway.hands, Some((0, 0)), "round");
        let mut still = Sway::default();
        still.step(&Look { sway_milliseconds: 0.0, ..LOOK }, 1000.0);
        assert_eq!(still, Sway::default());
    }

    /// A remembered farm is lit by half of what the units are.
    #[test]
    fn a_remembered_farm_is_half_lit() {
        let units = crate::model::Sun::units_at(0.5);
        let half = super::remembered_light(&units);
        for i in 0..3 {
            assert_eq!(half.ambient[i] * 2.0, units.ambient[i]);
            assert_eq!(half.direct[i] * 2.0, units.direct[i]);
        }
    }
}
