//! The clouds (`notes/rendering.md` 10.2 step 2): a flat layer the game builds in code
//! (`FUN_00507029`, the engine model "cloud layer model"), eight vertices and ten triangles at
//! height 200 over the map, textured with `textures\fx\cloudtexture` whose coordinates scroll
//! with the weather's drift, drawn right after the sky when the clouds option is on
//! (`DAT_00919453`, on by default: the options' constructor `FUN_0052779d`).
//!
//! The layer is two rings of four corners around the map, along the axes as the sky's are
//! (`FUN_00508a49` places them each frame): with the grid's side `N` = width + height and the map's
//! height `H`, `(−d, H)`, `(W, N + d)`, `(H, −d)` and `(N + d, W)`, the outer ring at
//! `d` = 4500 (`0082c3ac` + `0082c3b0`, 1500 + 3000) and the inner at 3000, all at height 200
//! (`0082c3b4`). The outer ring's alpha is 0 and the inner's 1 (`FUN_00507029`'s alpha calls),
//! so the layer fades out toward its edge; its colour is white, lit by the clouds' own ambient
//! (`FUN_00504915` with `DAT_00912594`, which `PrepareRenderFrame_0050130d` makes 1 plus the sun's
//! share, so at least white: the texture as it is).
//!
//! The texture coordinates (`FUN_00508a49`): the outer edges' lengths `|p0 p1|` and `|p0 p2|`
//! over 4000 (`0082c3b8`) give the texture's repeats `u` and `v`; the inner ring's corners sit in
//! from the outer's by `(1 − inner / outer) / 2` of each edge, measured on the inner edges
//! `|p4 p5|` and `|p4 p6|`. Every coordinate adds the scroll `o`, the same to `u` and `v`, so the
//! clouds drift along the diagonal. The scroll (`DAT_009125bc`) grows each frame by the frame's
//! milliseconds (`timeGetTime` since the last frame) times the weather's drift
//! (`EEEnvironmentManager +0x34`, `game::environment::Environment::drift`), and is cut back to
//! its fraction whenever it reaches 1.
//!
//! The pass (`EEROTerrain::Render` 00508390): in the sky's setting (fog off, the rear plane at
//! 20,000 and the depth range [1, 1]), blended by alpha (4, 5). The port draws it right after
//! the sky, before the terrain, the depth off, as it draws the sky **[the port's order: the
//! same picture]**.

use crate::scene::{Camera, Lens};
use crate::sky::{FRONT, REAR};
use render::command::List;
use render::raster::{
    Address, Blend, Compare, Cull, Depth, Filter, Source, State, Texture, Vertex,
};
use rts_engine::scalar::sqrt;

/// The inner ring's distance out from the map (`0082c3b0`) and how much farther the outer
/// ring's is (`0082c3ac`).
pub const INNER: f32 = 3000.0;
pub const BORDER: f32 = 1500.0;
/// The layer's height (`0082c3b4`).
pub const HEIGHT: f32 = 200.0;
/// The tiles one repeat of the texture covers (`0082c3b8`).
pub const REPEAT: f32 = 4000.0;
/// Vertices and triangles of the layer.
pub const VERTICES: usize = 8;
pub const TRIANGLE_COUNT: usize = 10;
const _: () = assert!(HEIGHT > 0.0 && HEIGHT < crate::sky::RING_HEIGHTS[3], "under the sky");
const _: () = assert!(INNER + BORDER < REAR, "the layer lies inside the sky's rear plane");

/// The triangles as `FUN_00507029` lists them (each frame's `FUN_00508a49` lists them again,
/// the same): the four quads between the rings, then the inner square.
pub const TRIANGLES: [[u16; 3]; TRIANGLE_COUNT] = [
    [0, 1, 4],
    [4, 1, 5],
    [2, 0, 6],
    [6, 0, 4],
    [3, 2, 7],
    [7, 2, 6],
    [1, 3, 5],
    [5, 3, 7],
    [4, 5, 6],
    [6, 5, 7],
];

/// The scroll after a frame of `milliseconds` with the weather's `drift`
/// (`PrepareRenderFrame_0050130d`: the milliseconds as a float times the drift, plus the scroll),
/// cut back to its fraction once it reaches 1 (`FUN_00508a49`).
pub fn scrolled(scroll: f32, (milliseconds, drift): (u32, f32)) -> f32 {
    assert!(scroll.is_finite() && drift.is_finite(), "numbers");
    #[allow(clippy::cast_precision_loss, reason = "a frame's milliseconds, as the game's float")]
    let moved = milliseconds as f32 * drift + scroll;
    let kept = if moved >= 1.0 { moved - floor(moved) } else { moved };
    assert!(kept < 1.0 || !moved.is_finite(), "within a repeat once wrapped");
    assert!(kept.is_finite(), "a scroll");
    kept
}

/// The layer around a map `width` by `height` diamond tiles, scrolled by `scroll`.
#[allow(clippy::cast_precision_loss, reason = "map sides are small")]
pub fn vertices(width: u32, height: u32, scroll: f32) -> [Vertex; VERTICES] {
    assert!(width > 0 && height > 0, "a map with both sides");
    let side = (width + height) as f32;
    let (width, height) = (width as f32, height as f32);
    let ring = |d: f32| [[-d, height], [width, side + d], [height, -d], [side + d, width]];
    let (outer, inner) = (ring(INNER + BORDER), ring(INNER));
    let distance = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        sqrt(dx * dx + dy * dy)
    };
    let (along, across) = (distance(outer[0], outer[1]), distance(outer[0], outer[2]));
    let inset_u = (1.0 - distance(inner[0], inner[1]) / along) * 0.5;
    let inset_v = (1.0 - distance(inner[0], inner[2]) / across) * 0.5;
    let (u, v) = ((1.0 / REPEAT) * along, (1.0 / REPEAT) * across);
    let (inner_u, inner_v) = (inset_u * u, inset_v * v);
    let o = scroll;
    let uvs = [
        [o, o],
        [u + o, o],
        [o, v + o],
        [u + o, v + o],
        [inner_u + o, inner_v + o],
        [(u - inner_u) + o, inner_v + o],
        [inner_u + o, (v - inner_v) + o],
        [(u - inner_u) + o, (v - inner_v) + o],
    ];
    let made: [Vertex; VERTICES] = core::array::from_fn(|i| {
        let corner = if i < 4 { outer[i] } else { inner[i - 4] };
        let alpha = if i < 4 { 0x00 } else { 0xff };
        Vertex {
            position: [corner[0], corner[1], HEIGHT],
            normal: [0.0; 3],
            colour: alpha << 24 | 0x00ff_ffff,
            uv: uvs[i],
        }
    });
    assert!(made.iter().all(|v| v.uv.iter().all(|c| c.is_finite())), "finite coordinates");
    assert!(inset_u > 0.0 && inset_v > 0.0, "the inner ring lies inside the outer");
    made
}

/// How the clouds draw: blended by alpha, the depth neither tested nor written (the original
/// tests it at depth 1 after the terrain), both faces, the texture times the vertices' white
/// and fading alpha, wrapped and filtered, no fog.
pub fn state() -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Off,
        compare: Compare::LessEqual,
        alpha_above: None,
        cull: Cull::None,
        colour: Source::Modulate,
        alpha: Source::Modulate,
        address: Address::Wrap,
        filter: Filter::Bilinear,
        fog: None,
        depth_range: (1.0, 1.0),
        lighting: None,
        ..State::USUAL
    };
    assert_eq!(state.blend, Blend::Alpha, "blended (4, 5)");
    assert!(state.fog.is_none(), "the fog off, as for the sky");
    state
}

/// Records the clouds over a map `width` by `height` at `scroll` with `texture` into `list`,
/// seen from `camera`: in the perspective view only, as the sky. Returns whether they were.
pub fn draw<'t>(
    camera: &Camera,
    (width, height): (u32, u32),
    scroll: f32,
    texture: Option<Texture<'t>>,
    list: &mut List<'_, '_, 't>,
) -> bool {
    let Some(texture) = texture else { return false };
    if camera.lens == Lens::Orthographic {
        return false;
    }
    let viewport = list.viewport();
    let transform = camera.transform_to(viewport.width, viewport.height, (FRONT, REAR));
    let corners = vertices(width, height, scroll);
    let mut indices = [0u16; TRIANGLE_COUNT * 3];
    for (slot, index) in indices.iter_mut().zip(TRIANGLES.iter().flatten()) {
        *slot = *index;
    }
    // Its mip filter is none, or linear with the option, and its bias 0.
    let state = State { mip: list.blends_levels(), ..state() };
    let recorded = list.draw_triangles(&state, &transform, &corners, &indices, Some(&texture));
    assert!(indices.iter().all(|i| usize::from(*i) < VERTICES), "indices of the layer");
    assert!(viewport.width > 0, "a frame to draw on");
    recorded
}

/// The greatest whole number at most `value`.
fn floor(value: f32) -> f32 {
    assert!(value.is_finite() && value.abs() < 1.0e15, "a number with a whole part");
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = value as i64 as f32;
    let floored = if whole > value { whole - 1.0 } else { whole };
    assert!(floored <= value, "the floor");
    floored
}

#[cfg(test)]
mod tests {
    use super::{TRIANGLES, VERTICES, draw, scrolled, vertices};
    use crate::scene::Camera;
    use render::raster::{Target, Texture};

    /// Every vertex is used; the four quads join the rings corner to corner and the inner
    /// square closes the middle.
    #[test]
    fn the_layer_is_listed_as_the_loader_lists_it() {
        let used = (0..u16::try_from(VERTICES).unwrap())
            .all(|v| TRIANGLES.iter().flatten().any(|i| *i == v));
        assert!(used, "every corner of both rings");
        assert_eq!(TRIANGLES[8], [4, 5, 6], "the inner square");
        assert!(
            TRIANGLES[..8].iter().all(|t| t.iter().any(|i| *i < 4) && t.iter().any(|i| *i >= 4))
        );
    }

    /// For a 30 by 20 map (side 50) the outer ring stands 4500 out and the inner 3000, at
    /// height 200, the outer transparent and the inner opaque; the texture's repeats are each
    /// outer edge over 4000, the inner corners inset by the same share on both edges; the scroll
    /// adds to every coordinate.
    #[test]
    fn the_rings_surround_the_map() {
        let made = vertices(30, 20, 0.0);
        assert_eq!(made[0].position, [-4500.0, 20.0, 200.0]);
        assert_eq!(made[1].position, [30.0, 4550.0, 200.0]);
        assert_eq!(made[2].position, [20.0, -4500.0, 200.0]);
        assert_eq!(made[3].position, [4550.0, 30.0, 200.0]);
        assert_eq!(made[4].position, [-3000.0, 20.0, 200.0]);
        assert_eq!((made[0].colour >> 24, made[4].colour >> 24), (0, 0xff), "fading outward");
        let along = ((4530.0f32 * 4530.0) + (4530.0 * 4530.0)).sqrt() / 4000.0;
        assert!((made[1].uv[0] - along).abs() < 1.0e-4, "{} {along}", made[1].uv[0]);
        assert_eq!(made[0].uv, [0.0, 0.0], "unscrolled, the first corner at the origin");
        assert!(made[4].uv[0] > 0.0 && made[4].uv[0] < made[5].uv[0], "inset between");
        let moved = vertices(30, 20, 0.25);
        assert!(moved.iter().zip(&made).all(|(a, b)| (a.uv[0] - b.uv[0] - 0.25).abs() < 1.0e-5));
    }

    /// The scroll adds the frame's milliseconds times the drift and keeps only the fraction
    /// once it reaches 1: a 16 ms frame at the constructor's drift of 1/800,000 moves it by
    /// 2e-5; from 0.99999 a long frame wraps it.
    #[test]
    fn the_scroll_drifts_and_wraps() {
        let drift = 1.0 / 800_000.0;
        assert!((scrolled(0.0, (16, drift)) - 2.0e-5).abs() < 1.0e-9);
        let wrapped = scrolled(0.999_99, (80, drift));
        assert!((0.0..0.001).contains(&wrapped), "{wrapped}");
        assert_eq!(scrolled(0.5, (0, drift)), 0.5, "no time, no drift");
    }

    /// Through the perspective camera zoomed in, the white texture's clouds show at the top of
    /// the frame, blended over what was there, and write no depth; from the top-down view and
    /// without a texture nothing is drawn.
    #[test]
    fn the_clouds_show_above_the_horizon() {
        let texels = [0x80ff_ffffu32; 4];
        let texture = Texture { width: 2, height: 2, texels: &texels, levels: &[] };
        let (mut colour, mut depth) = ([0u32; 64 * 48], [1.0f32; 64 * 48]);
        let mut target = Target::new(64, 48, &mut colour, &mut depth);
        let camera = Camera::perspective((16.0, 16.0), 0.0, 0.0);
        let (drawn, written) = crate::testing::draw(&mut target, |list| {
            draw(&camera, (16, 16), 0.0, Some(texture), list)
        });
        assert!(drawn && written > 0, "clouds over the perspective view");
        assert!(colour[..64].iter().any(|c| c & 0x00ff_ffff != 0), "the top row is clouded");
        assert!(depth.iter().all(|d| *d == 1.0), "the clouds write no depth");
        let (mut colour, mut depth) = ([0u32; 64], [1.0f32; 64]);
        let mut target = Target::new(8, 8, &mut colour, &mut depth);
        let top = Camera::top_down((16.0, 16.0, 0.0), 1.0);
        let (drawn, _) = crate::testing::draw(&mut target, |list| {
            draw(&top, (16, 16), 0.0, Some(texture), list)
        });
        assert!(!drawn, "none from above");
        let (drawn, _) =
            crate::testing::draw(&mut target, |list| draw(&camera, (16, 16), 0.0, None, list));
        assert!(!drawn, "none without the texture");
    }
}
