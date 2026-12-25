//! The sky (`notes/rendering.md` 10.2 step 2): not a model from the data but a box the game
//! builds in code (`LoadSkyAndAreaEffectAssets_0050750a`, the engine model "sky model"), twenty
//! vertices in five rings of four and 36 triangles, coloured by the time of day
//! (`FUN_00509219`) and drawn right after the terrain at the far end of the depth range, so it
//! shows only where nothing else was drawn.
//!
//! Each ring's four corners lie 10,000 tiles out from the map's four corners, one along each
//! axis: with the grid's side `N` = width + height, `(−10000, height)`, `(width, N + 10000)`,
//! `(N + 10000, width)` and `(height, −10000)` (`FUN_00509219` from the map's `+0x1816fc` and
//! `+0x1816f8`). The rings stand at heights −4500, 0, 150, 1000 and 10,000. The two lowest take
//! the world fog's colour (the horizon's, `crate::scene::HORIZON_KEYS`); the three above take
//! their own tables of seventeen keys a sixteenth of a day apart, read from the code that writes
//! them (0050750a): by day a pale blue band at 150, a deeper blue at 1000 and a dark blue
//! overhead; orange at the turns of the day; and black overhead by night.
//!
//! The pass (`EEROTerrain::Render` 00508390): the fog off, opaque (1, 0), depth tested and not
//! written, lighting on with a white ambient light and the colour from the vertices (so the
//! vertex colours as they are), the rear plane moved out to 20,000 (`0082c40c`) and the
//! viewport's depth range set to [1, 1]: every sky pixel lies at depth 1, where the depth
//! buffer was cleared, so the sky passes the less-or-equal test only where the terrain left the
//! buffer clear. Then the rear plane and the depth range [0, 1] are restored.
//!
//! The port draws the sky in the perspective view only: from the top-down view, whose
//! orthographic planes end 400 away, the box lies out of sight as it does in the original. And
//! it draws the sky first, before the terrain, with the depth test off **[the port's order]**:
//! the terrain's opaque base pass then covers it wherever the original's terrain would have
//! kept the sky out, so the picture is the same, while a depth of exactly 1 interpolated across
//! a triangle can round a hair past the cleared 1 and fail the test in single precision.

use crate::scene::{Camera, HORIZON_KEYS, Lens};
use render::command::List;
use render::raster::{Blend, Compare, Cull, Depth, Source, State, Vertex};

/// How far out from the map the box's walls stand (`00827c60`).
pub const REACH: f32 = 10_000.0;
/// The rear plane while the sky draws (`0082c40c`).
pub const REAR: f32 = 20_000.0;
/// The front plane the port draws the sky with **[the port's: the original keeps the camera's,
/// a tenth of a tile or more]**. Nothing of the box lies nearer than 4500 (its floor) and the
/// depth range [1, 1] flattens every depth, so the picture is the same; but a triangle cut at a
/// tenth of a tile reaches millions of pixels off the screen, where single-precision edge tests
/// leave cracks between the box's triangles.
pub const FRONT: f32 = 1000.0;
/// The rings' heights, from the lowest (`FUN_00509219`'s position calls, groups 0 to 3 at
/// −4500, then 0, 150, 1000 and 10,000).
pub const RING_HEIGHTS: [f32; 5] = [-4500.0, 0.0, 150.0, 1000.0, REACH];
/// Vertices and triangles of the box.
pub const VERTICES: usize = 20;
pub const TRIANGLE_COUNT: usize = 36;
const _: () = assert!(VERTICES == RING_HEIGHTS.len() * 4, "four corners a ring");
const _: () = assert!(REAR > REACH * 1.5, "the walls lie inside the sky's rear plane");
const _: () = assert!(FRONT < -RING_HEIGHTS[0], "the floor lies beyond the front plane");

const DAY: [f32; 3] = [0.698, 0.894, 0.984];
/// The band at height 150 (`009129dc`): orange at the turns, the horizon's pale blue by day.
pub const LOW_KEYS: [[f32; 3]; 17] = {
    const TURN: [f32; 3] = [0.941, 0.69, 0.259];
    const DUSK: [f32; 3] = [0.023, 0.11, 0.185];
    const NIGHT: [f32; 3] = [0.008, 0.031, 0.125];
    [
        TURN, DAY, DAY, DAY, DAY, DAY, DAY, DAY, TURN, DUSK, NIGHT, NIGHT, NIGHT, NIGHT, NIGHT,
        DUSK, TURN,
    ]
};
/// The band at height 1000 (`00912aa8`).
pub const MIDDLE_KEYS: [[f32; 3]; 17] = {
    const TURN: [f32; 3] = [0.302, 0.267, 0.349];
    const BLUE: [f32; 3] = [0.2, 0.29, 0.659];
    const DUSK: [f32; 3] = [0.008, 0.031, 0.125];
    const NIGHT: [f32; 3] = [0.0, 0.0, 0.0];
    [
        TURN, BLUE, BLUE, BLUE, BLUE, BLUE, BLUE, BLUE, TURN, DUSK, NIGHT, NIGHT, NIGHT, NIGHT,
        NIGHT, DUSK, TURN,
    ]
};
/// The band overhead, at height 10,000 (`00912b74`).
pub const HIGH_KEYS: [[f32; 3]; 17] = {
    const TURN: [f32; 3] = [0.008, 0.031, 0.125];
    const BLUE: [f32; 3] = [0.1, 0.15, 0.325];
    const NIGHT: [f32; 3] = [0.0, 0.0, 0.0];
    [
        TURN, BLUE, BLUE, BLUE, BLUE, BLUE, BLUE, BLUE, TURN, NIGHT, NIGHT, NIGHT, NIGHT, NIGHT,
        NIGHT, NIGHT, TURN,
    ]
};

/// The box's triangles, as `LoadSkyAndAreaEffectAssets_0050750a` lists them: for each of the
/// first three sides, the quads between rings 0 to 4 as two triangles each; the fourth side,
/// from corner 3 back to corner 0; the top as (16, 17, 18) and (16, 18, 19); the bottom as
/// (0, 3, 2) and (0, 2, 1).
pub const TRIANGLES: [[u16; 3]; TRIANGLE_COUNT] = {
    let mut triangles = [[0u16; 3]; TRIANGLE_COUNT];
    let mut side = 0u16;
    while side < 3 {
        let mut ring = 0u16;
        while ring < 4 {
            let (low, high) = (ring * 4 + side, ring * 4 + 4 + side);
            let at = (side * 8 + ring * 2) as usize;
            triangles[at] = [low, low + 1, high + 1];
            triangles[at + 1] = [low, high + 1, high];
            ring += 1;
        }
        side += 1;
    }
    let mut ring = 0u16;
    while ring < 4 {
        let (low, high) = (ring * 4, ring * 4 + 4);
        let at = (24 + ring * 2) as usize;
        triangles[at] = [low + 3, low, high];
        triangles[at + 1] = [low + 3, high, high + 3];
        ring += 1;
    }
    triangles[32] = [16, 17, 18];
    triangles[33] = [16, 18, 19];
    triangles[34] = [0, 3, 2];
    triangles[35] = [0, 2, 1];
    triangles
};

/// The colour of a 17-key table at time of day `time` (wrapped to a day), `0xffRRGGBB`: the key
/// at `⌊16 t⌋` and the next (at most key 16) mixed by the fraction, `next × f + key × (1 − f)`
/// as `FUN_00509219` sums them, each channel truncated to a byte.
pub fn table_colour(keys: &[[f32; 3]; 17], time: f32) -> u32 {
    assert!(time.is_finite(), "a time of day");
    let wrapped = time - floor(time);
    let place = wrapped * 16.0;
    let below = floor(place);
    let share = place - below;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 16")]
    let low = (below as usize).min(16);
    let high = (low + 1).min(16);
    let channel = |k: usize| {
        let mixed = keys[high][k] * share + keys[low][k] * (1.0 - share);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
        let byte = (mixed.clamp(0.0, 1.0) * 255.0) as u32;
        byte
    };
    let colour = 0xff00_0000 | channel(0) << 16 | channel(1) << 8 | channel(2);
    assert!((0.0..=1.0).contains(&share), "between two keys");
    assert!(high <= 16 && low <= high, "keys of the table");
    colour
}

/// The five rings' colours at time of day `time`, lowest first: the horizon's twice, then the
/// bands at 150, 1000 and 10,000.
pub fn ring_colours(time: f32) -> [u32; 5] {
    let horizon = table_colour(&HORIZON_KEYS, time);
    let colours = [
        horizon,
        horizon,
        table_colour(&LOW_KEYS, time),
        table_colour(&MIDDLE_KEYS, time),
        table_colour(&HIGH_KEYS, time),
    ];
    assert!(colours.iter().all(|c| c >> 24 == 0xff), "an opaque sky");
    assert_eq!(colours[0], crate::scene::horizon_colour(time), "the fog's own colour");
    colours
}

/// The box around a map `width` by `height` diamond tiles at time of day `time`.
#[allow(clippy::cast_precision_loss, reason = "map sides are small")]
pub fn vertices(width: u32, height: u32, time: f32) -> [Vertex; VERTICES] {
    assert!(width > 0 && height > 0, "a map with both sides");
    let side = (width + height) as f32;
    let (width, height) = (width as f32, height as f32);
    let corners =
        [[-REACH, height], [width, side + REACH], [side + REACH, width], [height, -REACH]];
    let colours = ring_colours(time);
    let made: [Vertex; VERTICES] = core::array::from_fn(|i| Vertex {
        position: [corners[i % 4][0], corners[i % 4][1], RING_HEIGHTS[i / 4]],
        normal: [0.0; 3],
        colour: colours[i / 4],
        uv: [0.0; 2],
    });
    assert!(made.iter().all(|v| v.position.iter().all(|p| p.is_finite())), "a finite box");
    assert_eq!(made[16].position, [-REACH, height, REACH], "the top ring's first corner");
    made
}

/// How the sky draws: opaque, the depth neither tested nor written (the original tests it
/// less-or-equal at depth 1, after the terrain), both faces, the vertex colours, no fog.
pub fn state() -> State {
    let state = State {
        blend: Blend::Opaque,
        depth: Depth::Off,
        compare: Compare::LessEqual,
        alpha_above: None,
        cull: Cull::None,
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        fog: None,
        depth_range: (1.0, 1.0),
        lighting: None,
        ..State::USUAL
    };
    assert_eq!(state.depth_range, (1.0, 1.0), "at the far end");
    assert!(state.fog.is_none(), "the fog off");
    state
}

/// Records the sky around a map `width` by `height` at time of day `time` into `list`, seen
/// from `camera`: the box in the perspective view, nothing from the top-down one. Returns
/// whether it was recorded.
pub fn draw(
    camera: &Camera,
    (width, height): (u32, u32),
    time: f32,
    list: &mut List<'_, '_, '_>,
) -> bool {
    if camera.lens == Lens::Orthographic {
        return false;
    }
    let viewport = list.viewport();
    let transform = camera.transform_to(viewport.width, viewport.height, (FRONT, REAR));
    let corners = vertices(width, height, time);
    let mut indices = [0u16; TRIANGLE_COUNT * 3];
    for (slot, index) in indices.iter_mut().zip(TRIANGLES.iter().flatten()) {
        *slot = *index;
    }
    let recorded = list.draw_triangles(&state(), &transform, &corners, &indices, None);
    assert!(indices.iter().all(|i| usize::from(*i) < VERTICES), "indices of the box");
    assert!(viewport.width > 0, "a frame to draw on");
    recorded
}

/// The greatest whole number at most `value`.
fn floor(value: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = value as i64 as f32;
    assert!(value.is_finite() && value.abs() < 1.0e15, "a number with a whole part");
    let floored = if whole > value { whole - 1.0 } else { whole };
    assert!(floored <= value && value - floored < 1.0, "the floor");
    floored
}

#[cfg(test)]
mod tests {
    use super::{
        HIGH_KEYS, LOW_KEYS, MIDDLE_KEYS, TRIANGLES, VERTICES, draw, ring_colours, table_colour,
        vertices,
    };
    use crate::scene::{Camera, TIME_OF_DAY_START};
    use render::raster::Target;

    /// The triangles as the loader lists them: the first side's quads between rings 0 and 1
    /// are (0, 1, 5) and (0, 5, 4), the fourth side's (3, 0, 4) and (3, 4, 7), the top
    /// (16, 17, 18), the bottom (0, 3, 2) and (0, 2, 1); every vertex is used.
    #[test]
    fn the_box_is_listed_as_the_loader_lists_it() {
        assert_eq!(TRIANGLES[0], [0, 1, 5]);
        assert_eq!(TRIANGLES[1], [0, 5, 4]);
        assert_eq!(TRIANGLES[7], [12, 17, 16], "the first side's top quad");
        assert_eq!(TRIANGLES[8], [1, 2, 6], "the second side starts at corner 1");
        assert_eq!(TRIANGLES[23], [14, 19, 18]);
        assert_eq!(TRIANGLES[24], [3, 0, 4]);
        assert_eq!(TRIANGLES[31], [15, 16, 19]);
        assert_eq!(TRIANGLES[32], [16, 17, 18]);
        assert_eq!(TRIANGLES[35], [0, 2, 1]);
        let used = (0..u16::try_from(VERTICES).unwrap())
            .all(|v| TRIANGLES.iter().flatten().any(|i| *i == v));
        assert!(used, "every corner of every ring");
    }

    /// The corners stand 10,000 out from the map's corners: for a 30 by 20 map (side 50),
    /// (−10000, 20), (30, 10050), (10050, 30) and (20, −10000), at the rings' heights.
    #[test]
    fn the_corners_surround_the_map() {
        let made = vertices(30, 20, TIME_OF_DAY_START);
        assert_eq!(made[0].position, [-10_000.0, 20.0, -4500.0]);
        assert_eq!(made[5].position, [30.0, 10_050.0, 0.0]);
        assert_eq!(made[10].position, [10_050.0, 30.0, 150.0]);
        assert_eq!(made[15].position, [20.0, -10_000.0, 1000.0]);
        assert_eq!(made[19].position, [20.0, -10_000.0, 10_000.0]);
    }

    /// By day (0.35) the rings run from the horizon's pale blue (177, 227, 250) up through
    /// (51, 73, 168) to (25, 38, 82) overhead; at dawn the band at 150 is orange; at midnight
    /// the upper two are black; halfway between two keys the mix is even.
    #[test]
    fn the_sky_turns_with_the_day() {
        let day = ring_colours(TIME_OF_DAY_START);
        assert_eq!(day, [0xffb1_e3fa, 0xffb1_e3fa, 0xffb1_e3fa, 0xff33_49a8, 0xff19_2652]);
        assert_eq!(ring_colours(0.0)[2], 0xffef_af42, "dawn's orange");
        assert_eq!(ring_colours(0.75)[3..], [0xff00_0000, 0xff00_0000], "black by night");
        let halfway = table_colour(&HIGH_KEYS, 1.0 / 32.0);
        assert_eq!(halfway, 0xff0d_1739, "between the dawn's and the day's keys");
        assert_eq!(table_colour(&LOW_KEYS, 1.0), table_colour(&LOW_KEYS, 0.0), "a day wraps");
        assert_eq!(MIDDLE_KEYS[0], MIDDLE_KEYS[16], "the day ends as it starts");
    }

    /// From the perspective camera looking at a small map, the sky fills the top of the frame
    /// above the horizon in the bands' colours and leaves the depth buffer as it was; from the
    /// top-down camera nothing is drawn.
    #[test]
    fn the_sky_fills_the_view_above_the_horizon() {
        let (mut colour, mut depth) = ([0u32; 64 * 48], [1.0f32; 64 * 48]);
        let mut target = Target::new(64, 48, &mut colour, &mut depth);
        let camera = Camera::perspective((16.0, 16.0), 0.0, 0.0);
        let (drawn, written) = crate::testing::draw(&mut target, |list| {
            draw(&camera, (16, 16), TIME_OF_DAY_START, list)
        });
        assert!(drawn, "the perspective view has a sky");
        assert_eq!(written, 64 * 48, "nothing else drawn, the sky covers the frame");
        assert!(colour[..64].iter().all(|c| c & 0x00ff_ffff != 0), "the top row is sky");
        assert!(depth.iter().all(|d| *d == 1.0), "the sky writes no depth");
        let (mut colour, mut depth) = ([0u32; 64], [1.0f32; 64]);
        let mut target = Target::new(8, 8, &mut colour, &mut depth);
        let top = Camera::top_down((16.0, 16.0, 0.0), 1.0);
        let (drawn, _) =
            crate::testing::draw(&mut target, |list| draw(&top, (16, 16), TIME_OF_DAY_START, list));
        assert!(!drawn && colour.iter().all(|c| *c == 0), "none from above");
    }
}
