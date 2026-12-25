//! Ground shadows, as the original's ground-shadow pass draws them (`notes/rendering.md` 10.3):
//! not computed from the light, but one textured square a unit, lying flat at the ground's
//! height under it, drawn between the terrain and the units.
//!
//! The square is the engine model `StaticShadow` (`FUN_00506851`): corners (∓0.5, ±0.5, 0)
//! with texture coordinates (0, 0) at the top left to (1, 1) at the bottom right, white, normal
//! up, two triangles (0, 3, 1) and (0, 2, 3). Each graphic names its shadow's picture
//! (`dbgraphics`' shadow texture, graphic `+0x188` loaded to `+0x278` by `LoadGraphicModels_004d29bc`;
//! 735 of the 858 graphics name one, most the round `sha_unitdefault_00T`). The pass
//! (`EEROGroundShadows::Render` 00506ad8) draws, when the shadows option is on, first the plain
//! objects' shadows (`DrawGroundShadows_00506c21`), then the units' (`_00506d14`), each list in
//! runs of one picture. Every shadow lies 0.01 (`DAT_0082c38c`) above the ground's height at the
//! unit's centre, as a flat square however the ground slopes.
//!
//! - A tree's (class `+0x619`) is not turned, and is as wide
//!   as its class's shadow size (`dbobjects` `shadow_size`, class `+0x468`), or absent when
//!   trees stand on both its diagonal neighbours (`FUN_00501dff`, `FUN_00502200`).
//! - A unit's (`EEComplexUnit`, anything that moves, fights or is built) turns with the unit's
//!   facing (`UMArcTan2` of its matrix's first column, `SetOrientationYPR`), and its width is
//!   the shadow size times the unit's scale over its class's, times `1 − 0.1 · h` (at most 1,
//!   `DAT_008254dc`, `DAT_0082c390`) for a unit `h` above the ground: an aircraft's shadow
//!   shrinks as it climbs. Units without hit points, and submerged ships (unit class 10), cast
//!   none.
//!
//! The state: alpha blended (4, 5), depth tested and not written, both faces, colour from the
//! material (white under the white ambient light) times the texture, alpha the unit's opacity
//! times the texture's, alpha reference 0, the world fog.

use crate::scene::Camera;
use render::command::List;
use render::raster::{Blend, Cull, Depth, Fog, State, Texture, Vertex};

/// How far above the ground a shadow lies (`DAT_0082c38c`).
pub const LIFT: f32 = 0.01;
/// How fast a unit's shadow shrinks with its height above the ground, a tile (`DAT_0082c390`).
pub const FADE_PER_TILE: f32 = 0.1;
/// The unit class of submerged ships, which cast no shadow (`DrawGroundShadows_00506d14`).
pub const SUBMERGED: i32 = 10;
/// Shadows a batch holds at most: four corners each, indices within `u16`.
pub const BATCH_SHADOWS_MAX: usize = 4096;
const _: () = assert!(BATCH_SHADOWS_MAX * 4 <= u16::MAX as usize + 1, "indices fit u16");
const _: () = assert!(LIFT > 0.0 && FADE_PER_TILE > 0.0, "above the ground, shrinking");

/// One shadow to draw: the ground under the unit's centre, its turn (a rotation about the
/// vertical, row by row), its width, its opacity and its picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub ground: [f32; 3],
    pub yaw: f32,
    pub width: f32,
    pub opacity: f32,
    pub picture: u32,
}

/// A unit's shadow's width: its class's shadow size, times its scale over its class's
/// (`ratio`), times the fade with its height above the ground (`DrawGroundShadows_00506d14`).
/// Free of assertions, as the rest of a shadow's arithmetic: every unit drawn asks it every
/// frame (`draw` checks its batches at the edge).
pub fn unit_width(size: f32, ratio: f32, height: f32) -> f32 {
    let fade = (1.0 - height * FADE_PER_TILE).min(1.0);
    ratio * size * fade
}

/// Whether a tree casts its shadow, from whether trees stand on its tile's two diagonal
/// neighbours, below and to the left and above and to the right (`FUN_00501dff`: a tree is a
/// unit on the tile whose class has `+0x619` set, `FUN_00502200`): in a wood's thick, none.
pub fn plain_casts(tree_below: bool, tree_above: bool) -> bool {
    !(tree_below && tree_above)
}

/// Where a tree of `size` tiles on tile `(x, y)` stands, by its unit `id`: its
/// footprint's centre moved by an eighth of its size, a step chosen from the id in each
/// direction, so that a wood is not a grid (`FUN_00501dff`, `FUN_00502224`, `DAT_0082b380`).
#[allow(clippy::cast_precision_loss, reason = "tiles of a small map, small sizes")]
pub fn plain_place(tile: (u32, u32), size: u32, id: u32) -> (f32, f32) {
    #[allow(clippy::cast_possible_wrap, reason = "the original's signed remainders")]
    let id = id as i32;
    let step = |k: i32| (k - 1) as f32 * size as f32 * 0.125;
    let half = size as f32 * 0.5;
    (tile.0 as f32 + half + step(id % 3), tile.1 as f32 + half + step((id / 3) % 3))
}

/// A tree's model scale by its unit `id`: its class's grown by up to a quarter, by
/// 0.025 a step of the id's remainder by 11 (`FUN_00501dff`, `DAT_0082c2f4`).
#[allow(clippy::cast_precision_loss, reason = "a remainder below 11")]
pub fn plain_scale(scale: f32, id: u32) -> f32 {
    ((id % 11) as f32 * 0.025 + 1.0) * scale
}

/// The shadow's square: its four corners in the world, white with the shadow's opacity. Free of
/// assertions: every shadow drawn makes one every frame.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=255")]
pub fn corners(shadow: &Shadow) -> [Vertex; 4] {
    let (sine, cosine) = (rts_engine::scalar::sin(shadow.yaw), rts_engine::scalar::cos(shadow.yaw));
    let half = 0.5 * shadow.width;
    let [x, y, z] = shadow.ground;
    let alpha = (shadow.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let corner = |(cx, cy): (f32, f32), uv: [f32; 2]| Vertex {
        position: [x + cx * cosine - cy * sine, y + cx * sine + cy * cosine, z + LIFT],
        normal: [0.0, 0.0, 1.0],
        colour: alpha << 24 | 0x00ff_ffff,
        uv,
    };
    [
        corner((-half, half), [0.0, 0.0]),
        corner((half, half), [1.0, 0.0]),
        corner((-half, -half), [0.0, 1.0]),
        corner((half, -half), [1.0, 1.0]),
    ]
}

/// The square's two triangles, as the model lists them.
pub const TRIANGLES: [u16; 6] = [0, 3, 1, 0, 2, 3];

/// How shadows draw: blended (4, 5), tested and not written, both faces, alpha above 0, under
/// the world `fog`.
pub fn state(fog: Option<Fog>) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Test,
        cull: Cull::None,
        alpha_above: Some(0),
        fog,
        ..State::USUAL
    };
    assert_eq!(state.depth, Depth::Test, "shadows write no depth");
    assert_eq!(state.blend, Blend::Alpha, "blended (4, 5)");
    state
}

/// Records `shadows` from `camera` into `list`, each run of one picture as one textured draw
/// (`texture` gives a picture, if loaded; a shadow whose picture is not is skipped), as many
/// to a draw as `vertices` and `indices` have room for, up to [`BATCH_SHADOWS_MAX`]. Returns
/// the shadows recorded.
pub fn draw<'t>(
    shadows: &[Shadow],
    texture: &dyn Fn(u32) -> Option<Texture<'t>>,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let room = (vertices.len() / 4).min(indices.len() / 6).min(BATCH_SHADOWS_MAX);
    assert!(room >= 1, "room for a shadow");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let state = state(camera.fog());
    let (mut written, mut count, mut batch) = (0u32, 0usize, None::<(u32, Option<Texture<'t>>)>);
    for shadow in shadows {
        if batch.is_none_or(|(p, _)| p != shadow.picture) || count == room {
            if let Some((_, Some(picture))) = batch.filter(|_| count > 0) {
                let (v, i) = (&vertices[..count * 4], &indices[..count * 6]);
                let recorded = list.draw_triangles(&state, &transform, v, i, Some(&picture));
                written += u32::try_from(count).expect("a batch") * u32::from(recorded);
            }
            count = 0;
            batch = Some((shadow.picture, texture(shadow.picture)));
        }
        if batch.is_none_or(|(_, t)| t.is_none()) || shadow.width == 0.0 {
            continue;
        }
        vertices[count * 4..count * 4 + 4].copy_from_slice(&corners(shadow));
        let base = u16::try_from(count * 4).expect("a batch's corners fit u16");
        indices[count * 6..count * 6 + 6].copy_from_slice(&TRIANGLES.map(|k| base + k));
        count += 1;
        assert!(count <= room, "a bounded batch");
    }
    if let Some((_, Some(picture))) = batch.filter(|_| count > 0) {
        let (v, i) = (&vertices[..count * 4], &indices[..count * 6]);
        let recorded = list.draw_triangles(&state, &transform, v, i, Some(&picture));
        written += u32::try_from(count).expect("a batch") * u32::from(recorded);
    }
    assert!(written as usize <= shadows.len(), "a square a shadow at most");
    written
}

#[cfg(test)]
mod tests {
    use super::{LIFT, unit_width};
    use super::{Shadow, TRIANGLES, corners, draw, plain_casts, plain_place, plain_scale};
    use crate::scene::Camera;
    use render::raster::{Target, Texture, Vertex};

    /// A unit on the ground casts its whole shadow size times its scale over its class's; one
    /// 4 tiles up casts six tenths of it; one 12 up casts the square turned inside out, as the
    /// original's arithmetic does (nothing clamps it below).
    #[test]
    fn a_climbing_unit_s_shadow_shrinks() {
        assert_eq!(unit_width(0.5, 1.0, 0.0), 0.5);
        assert!((unit_width(0.5, 1.0, 4.0) - 0.3).abs() < 1.0e-6);
        assert!((unit_width(2.0, 0.5, -3.0) - 1.0).abs() < 1.0e-6, "never more than whole");
        assert!(unit_width(1.0, 1.0, 12.0) < 0.0);
    }

    /// A tree loses its shadow only with trees on both diagonals; its place moves by an
    /// eighth of its size by its id's remainders by 3, and its scale grows by its id's by 11.
    #[test]
    fn woods_are_shaded_and_scattered_by_id() {
        assert!(plain_casts(false, false) && plain_casts(true, false) && plain_casts(false, true));
        assert!(!plain_casts(true, true));
        assert_eq!(plain_place((10, 20), 1, 4), (10.5, 20.5), "id 4: the middle both ways");
        assert_eq!(plain_place((10, 20), 1, 0), (10.375, 20.375), "id 0: an eighth down");
        assert_eq!(plain_place((10, 20), 2, 8), (11.25, 21.25), "id 8: a quarter up both ways");
        assert_eq!(plain_scale(2.0, 11), 2.0);
        assert!((plain_scale(2.0, 21) - 2.5).abs() < 1.0e-6, "ten steps of a fortieth");
    }

    /// The square's corners: its top left (texture (0, 0)) to the north-west of the unit, then
    /// turned with it; a quarter turn puts that corner to the south-west.
    #[test]
    fn the_square_lies_flat_and_turns() {
        let shadow =
            Shadow { ground: [5.0, 6.0, 2.0], yaw: 0.0, width: 2.0, opacity: 0.5, picture: 0 };
        let made = corners(&shadow);
        assert_eq!(made[0].position, [4.0, 7.0, 2.0 + LIFT]);
        assert_eq!(made[0].uv, [0.0, 0.0]);
        assert_eq!(made[3].position, [6.0, 5.0, 2.0 + LIFT]);
        assert_eq!(made[3].uv, [1.0, 1.0]);
        assert_eq!(made[0].colour, 0x80ff_ffff, "white at half opacity");
        let turned = corners(&Shadow { yaw: core::f32::consts::FRAC_PI_2, ..shadow });
        assert!((turned[0].position[0] - 4.0).abs() < 1.0e-5, "west");
        assert!((turned[0].position[1] - 5.0).abs() < 1.0e-5, "south");
        assert_eq!(TRIANGLES, [0, 3, 1, 0, 2, 3]);
    }

    /// A half-transparent black shadow over a grey ground halves it under the square and leaves
    /// the rest; it writes no depth; a shadow whose picture is missing draws nothing.
    #[test]
    fn a_shadow_darkens_the_ground_under_it() {
        let texels = [0x8000_0000u32; 4];
        let picture = Texture { width: 2, height: 2, texels: &texels, levels: &[] };
        let found = |p: u32| (p == 3).then_some(picture);
        let shadows = [
            Shadow { ground: [8.0, 8.0, 0.0], yaw: 0.0, width: 1.5, opacity: 1.0, picture: 3 },
            Shadow { ground: [8.0, 8.0, 0.0], yaw: 0.0, width: 0.4, opacity: 1.0, picture: 4 },
        ];
        let (mut colour, mut depth) = ([0x0080_8080u32; 256], [1.0f32; 256]);
        let mut target = Target::new(16, 16, &mut colour, &mut depth);
        let camera = Camera::top_down((8.0, 8.0, 0.0), 0.2);
        let (mut vertices, mut indices) = ([Vertex::default(); 8], [0u16; 12]);
        let (drawn, written) = crate::testing::draw(&mut target, |list| {
            draw(&shadows, &found, &camera, list, (&mut vertices, &mut indices))
        });
        assert_eq!(drawn, 1, "the missing picture's shadow is skipped");
        assert!(written > 16, "a square of some pixels: {written}");
        let centre = colour[8 * 16 + 8];
        assert!((0x3e..=0x42).contains(&(centre & 0xff)), "halved: {centre:08x}");
        assert_eq!(colour[0], 0x0080_8080, "the corner is outside the square");
        assert!(depth.iter().all(|d| *d == 1.0), "shadows write no depth");
    }
}
