//! Markers on the ground under units, drawn first in the units' pass (`notes/rendering.md` 10.4
//! step 1): the morale gauge so far.
//!
//! **The morale gauge** (`DrawGroundMarkers_00509e00`). Every unit drawn that has hit points
//! and has received a morale effect (kinds 2, 5 or 6: morale, morale from buildings, morale
//! from military heroes) shows a half disc on the ground, its wedges filled green, one a point
//! of morale, the rest pale blue. `FillRenderRecord_00502622` puts the morale (slot 6 of the
//! first such effect in the unit's received list `+0x100`, its strength) in the render record's
//! `+0x140`; a unit without one has 0 and no gauge, as does a class without a selection size
//! (`+0xec`), whose scale the gauge takes.
//!
//! The model (`area effect`, built by part 025's initializer, 26 vertices and 10 triangles) is
//! a half disc of radius 0.5 in seven wedges of π/7 (`_DAT_0082c454` = −π/7), from (0.5, 0)
//! clockwise to (−0.5, 0), on the −y side; three further triangles have every corner at the
//! centre and draw nothing, so the port leaves them out. Its texture coordinates are its
//! position moved to the unit square, `(x + 0.5, 0.5 − y)` (`DAT_00824ad0` = 0.5), under the
//! texture `UnitAreaEffectCircle`. Its triangles are listed in the order the gauge fills them,
//! the middle wedge first, then alternately outward:
//!
//! | triangle | 0 | 1 | 2 | 3 | 4 | 5 | 6 |
//! | --- | --- | --- | --- | --- | --- | --- | --- |
//! | wedge (steps of −π/7 from +x) | 3–4 | 4–5 | 2–3 | 5–6 | 1–2 | 6–7 | 0–1 |
//!
//! Each frame the draw colours triangle `k` (its three vertices) green `00912d00` = (0, 1, 0)
//! for `k` below the morale, pale blue `00912d10` = (0.537, 0.678, 1) for the rest (static
//! initializers 00509aeb and 00509ab7); a morale of 7 or more fills every wedge. The gauge
//! stands at the unit, turned by the camera's heading (`009125c4`, so in play it lies on the
//! side toward the viewer), scaled by the selection size.
//!
//! The state (`EEROUnits::Render` 0050d90e step 1): blended (4, 5), depth range [0, 0] tested
//! less without writing (so it shows over the terrain everywhere and the units drawn after it
//! cover it), both faces, colour from the vertices under the white ambient light
//! (`SetLightingPresetWhite` 0050496b, no sun: the colour is the vertex's), the texture's alpha.

use crate::scene::Camera;
use render::command::List;
use render::raster::{Blend, Compare, Cull, Depth, Fog, Source, State, Texture, Vertex};

/// Wedges in the gauge's half disc.
pub const WEDGES: usize = 7;
/// The angle between two of the gauge's spokes (`_DAT_0082c454`, −π/7 as an `f32`).
pub const STEP: f32 = -0.448_798_95;
/// The gauge's radius before its scale (the model's spokes are 0.5 long).
pub const RADIUS: f32 = 0.5;
/// Each triangle's two spokes, counted in steps from +x, in the model's triangle order: the
/// order in which morale fills them.
pub const WEDGE_SPOKES: [(u8, u8); WEDGES] =
    [(3, 4), (4, 5), (2, 3), (5, 6), (1, 2), (6, 7), (0, 1)];
/// A filled wedge's colour, (0, 1, 0) (`00912d00`), opaque.
pub const FILLED: u32 = 0xff00_ff00;
/// An empty wedge's colour, (0.537, 0.678, 1) (`00912d10`: 0x3f0978d5, 0x3f2d9168, 1.0), each
/// channel a byte as the engine converts it **[likely: truncated, as the health bars']**.
pub const EMPTY: u32 = 0xff88_acff;
/// Gauges a batch holds at most: three corners a wedge, indices within `u16`.
pub const BATCH_GAUGES_MAX: usize = 2048;
const _: () = assert!(BATCH_GAUGES_MAX * WEDGES * 3 <= u16::MAX as usize + 1, "indices fit");
const _: () = assert!(STEP < 0.0 && RADIUS > 0.0, "clockwise spokes of a positive length");

/// One unit's gauge: the ground under it, its selection size (the gauge's scale) and its morale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gauge {
    pub ground: [f32; 3],
    pub size: f32,
    pub morale: u8,
}

/// Whether a unit shows a gauge (`DrawGroundMarkers_00509e00`): a morale received and a
/// selection size above 0. The draw's caller has already kept only units with hit points.
pub fn shows(morale: u8, size: f32) -> bool {
    morale != 0 && size > 0.0
}

/// The gauge's spoke `k` in the model's own space: (0.5, 0) turned `k` steps of −π/7.
fn spoke(k: u8) -> (f32, f32) {
    let angle = f32::from(k) * STEP;
    let (sine, cosine) = (rts_engine::scalar::sin(angle), rts_engine::scalar::cos(angle));
    (RADIUS * cosine, RADIUS * sine)
}

/// The gauge's wedges as triangles in the world: each its centre and two spokes, turned by
/// `heading` (the camera's), scaled by the size and placed at the ground, coloured by the
/// morale, with the model's texture coordinates. Free of assertions: every gauge drawn makes
/// one every frame.
pub fn wedges(gauge: &Gauge, heading: f32) -> [Vertex; WEDGES * 3] {
    let (sine, cosine) = (rts_engine::scalar::sin(heading), rts_engine::scalar::cos(heading));
    let [x, y, z] = gauge.ground;
    let corner = |(px, py): (f32, f32), colour: u32| Vertex {
        position: [
            x + (px * cosine - py * sine) * gauge.size,
            y + (px * sine + py * cosine) * gauge.size,
            z,
        ],
        normal: [0.0, 0.0, 0.0],
        colour,
        uv: [px + 0.5, -(py - 0.5)],
    };
    let mut made = [Vertex::default(); WEDGES * 3];
    for (k, (from, to)) in WEDGE_SPOKES.iter().enumerate() {
        let colour = if k < usize::from(gauge.morale) { FILLED } else { EMPTY };
        made[k * 3] = corner((0.0, 0.0), colour);
        made[k * 3 + 1] = corner(spoke(*from), colour);
        made[k * 3 + 2] = corner(spoke(*to), colour);
    }
    made
}

/// How gauges draw: blended (4, 5), at the near end of the depth range, tested less and not
/// written, both faces, the vertices' colour times the texture, alpha above 0, under `fog`.
pub fn state(fog: Option<Fog>) -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Test,
        compare: Compare::Less,
        depth_range: (0.0, 0.0),
        cull: Cull::None,
        colour: Source::Modulate,
        alpha: Source::Modulate,
        alpha_above: Some(0),
        fog,
        ..State::USUAL
    };
    assert_eq!(state.depth, Depth::Test, "markers write no depth");
    assert_eq!(state.depth_range, (0.0, 0.0), "at the near end");
    state
}

/// Records `gauges` from `camera` into `list` with `texture` (`UnitAreaEffectCircle`), as many
/// to a draw as `vertices` and `indices` have room for, up to [`BATCH_GAUGES_MAX`]. Returns the
/// gauges recorded.
pub fn draw<'t>(
    gauges: &[Gauge],
    texture: Option<Texture<'t>>,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    const CORNERS: usize = WEDGES * 3;
    let room = (vertices.len() / CORNERS).min(indices.len() / CORNERS).min(BATCH_GAUGES_MAX);
    assert!(room >= 1, "room for a gauge");
    let Some(picture) = texture else { return 0 };
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let state = state(camera.fog());
    // The gauge turns with the camera's heading, the yaw the camera-facing objects take plus
    // the play camera's π/4 (`crate::scene::Camera::object_yaw`).
    let heading = camera.object_yaw() + core::f32::consts::FRAC_PI_4;
    let (mut written, mut count) = (0u32, 0usize);
    for chunk in gauges.chunks(room) {
        for gauge in chunk.iter().filter(|g| shows(g.morale, g.size)) {
            let at = count * CORNERS;
            vertices[at..at + CORNERS].copy_from_slice(&wedges(gauge, heading));
            for (k, index) in indices[at..at + CORNERS].iter_mut().enumerate() {
                *index = u16::try_from(at + k).expect("a batch's corners fit u16");
            }
            count += 1;
        }
        if count > 0 {
            let (v, i) = (&vertices[..count * CORNERS], &indices[..count * CORNERS]);
            let recorded = list.draw_triangles(&state, &transform, v, i, Some(&picture));
            written += u32::try_from(count).expect("a batch") * u32::from(recorded);
        }
        count = 0;
    }
    assert!(written as usize <= gauges.len(), "a gauge a unit at most");
    written
}

#[cfg(test)]
mod tests {
    use super::{EMPTY, FILLED, Gauge, WEDGE_SPOKES, draw, shows, spoke, wedges};
    use crate::scene::Camera;
    use render::raster::{Target, Texture, Vertex};

    /// The spokes run clockwise from +x to −x through −y, a seventh of a half turn apart; the
    /// first wedge filled is the middle one, across −y, and the fill alternates outward.
    #[test]
    fn the_gauge_fills_from_its_middle_outward() {
        let (x0, y0) = spoke(0);
        assert!((x0 - 0.5).abs() < 1.0e-6 && y0.abs() < 1.0e-6, "+x");
        let (x7, y7) = spoke(7);
        assert!((x7 + 0.5).abs() < 1.0e-5 && y7.abs() < 1.0e-5, "−x");
        assert!((1..7).all(|k| spoke(k).1 < 0.0), "on the −y side");
        let middle = |(a, b): (u8, u8)| f32::from(a + b) / 2.0;
        assert_eq!(middle(WEDGE_SPOKES[0]), 3.5, "the middle wedge first");
        let order: [f32; 7] = WEDGE_SPOKES.map(|w| (middle(w) - 3.5).abs());
        assert_eq!(order, [0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0], "then outward by turns");
    }

    /// Morale 3 colours the first three triangles green and the other four pale blue; morale
    /// 9 fills all seven; the texture coordinates are the model's position in the unit square;
    /// the size scales the spokes.
    #[test]
    fn morale_colours_the_wedges() {
        let gauge = Gauge { ground: [10.0, 20.0, 1.0], size: 2.0, morale: 3 };
        let made = wedges(&gauge, 0.0);
        assert!(made[..9].iter().all(|v| v.colour == FILLED), "three filled");
        assert!(made[9..].iter().all(|v| v.colour == EMPTY), "four empty");
        let full = wedges(&Gauge { morale: 9, ..gauge }, 0.0);
        assert!(full.iter().all(|v| v.colour == FILLED), "every wedge");
        assert_eq!(made[0].position, [10.0, 20.0, 1.0], "the centre at the unit");
        assert_eq!(made[0].uv, [0.5, 0.5]);
        let tip = made[18 + 1];
        assert!((tip.position[0] - 11.0).abs() < 1.0e-5, "spoke 0 at 0.5 times the size");
        assert!((tip.uv[0] - 1.0).abs() < 1.0e-6 && (tip.uv[1] - 0.5).abs() < 1.0e-6);
        assert!(!shows(0, 1.0) && !shows(5, 0.0) && shows(5, 0.4));
    }

    /// A gauge draws over a terrain already in the depth buffer and leaves its depths alone;
    /// a unit with no morale draws none; without the texture, nothing draws.
    #[test]
    fn a_gauge_shows_over_the_ground() {
        let texels = [0xffff_ffffu32; 4];
        let picture = Texture { width: 2, height: 2, texels: &texels, levels: &[] };
        let gauges = [
            Gauge { ground: [8.0, 8.0, 0.0], size: 4.0, morale: 7 },
            Gauge { ground: [8.0, 8.0, 0.0], size: 4.0, morale: 0 },
        ];
        let (mut colour, mut depth) = ([0x0080_8080u32; 256], [0.5f32; 256]);
        let mut target = Target::new(16, 16, &mut colour, &mut depth);
        let camera = Camera::top_down((8.0, 8.0, 0.0), 0.2);
        let (mut vertices, mut indices) = ([Vertex::default(); 42], [0u16; 42]);
        let (drawn, written) = crate::testing::draw(&mut target, |list| {
            draw(&gauges, Some(picture), &camera, list, (&mut vertices, &mut indices))
        });
        assert_eq!(drawn, 1, "the unit without morale shows none");
        assert!(written > 8, "a half disc of some pixels: {written}");
        assert!(colour.contains(&0x0000_ff00), "green wedges");
        assert!(depth.iter().all(|d| *d == 0.5), "markers write no depth");
        let none = crate::testing::draw(&mut Target::new(16, 16, &mut colour, &mut depth), |l| {
            draw(&gauges, None, &camera, l, (&mut vertices, &mut indices))
        });
        assert_eq!(none.0, 0, "no texture, no gauge");
    }
}
