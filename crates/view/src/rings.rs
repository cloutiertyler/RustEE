//! The rings on the ground round the selected units (`notes/rendering.md` 10.4).
//!
//! The model (`unit selection`, built by `LoadUnitOverlayAssets_0050c1a2`) is a flat band of 6,
//! 8 or 10 straight pieces by the Model Detail option (`DAT_00919418` 0, 1, 2), its outer edge
//! 0.5 from the centre, its inner edge closer by 0.08, 0.05 or 0.025 (`DAT_008a81a0`): the three
//! models are for selection sizes up to 0.75, up to 1.5 (`DAT_008a8194`) and above, so the band
//! keeps about its width as the ring grows. Its texture, `UnitSelection`, runs across the band
//! (u 0.5, v 0 outside to 1 inside), coloured by its vertices from [`LIGHT`] at the unit's front
//! and back through [`MIDDLE`] to [`DEEP`], so the colours turn with the unit.
//!
//! Three draws place it:
//!
//! - A unit's (`DrawGroundMarkers_0050ac6d`), before the units at the near end of the depth
//!   range, so it lies over the ground whatever its slope and under every model; turned as the
//!   unit is, its scale the class's selection size and 0.3 of it more (`0082c424`).
//! - A tree's (`DrawGroundMarkers_0050b348`), likewise but not turned, its scale the size alone
//!   and its band always the first model's.
//! - A flying unit's (class `+0x5d4` bit 0: `DrawHealthBarsPass_00509d0b`), after the units,
//!   tested against their depth: at the unit, in the air, with its attitude, its scale the size
//!   alone and its band the first model's.

use crate::scene::Camera;
use render::command::List;
use render::raster::{Compare, State, Texture, Vertex};

/// Pieces of the band by the Model Detail option.
const PIECES: [u8; 3] = [6, 8, 10];
/// The most pieces a ring has.
pub const PIECES_MAX: usize = 10;
/// Corners and indices of the largest ring: two corners a spoke, two triangles a piece.
pub const CORNERS_MAX: usize = PIECES_MAX * 2;
pub const INDICES_MAX: usize = PIECES_MAX * 6;
/// The band's width by model (`DAT_008a81a0`), and the largest size of the first two
/// (`DAT_008a8194`).
const BANDS: [f32; 3] = [0.08, 0.05, 0.025];
const SIZES: [f32; 2] = [0.75, 1.5];
/// How much a ground unit's ring grows past its size (`_DAT_0082c424`).
const GROWTH: f32 = 0.3;
/// The outer edge's radius before the scale.
const RADIUS: f32 = 0.5;
/// The spokes' colours: (1, 0.75, 0.5), (1, 0.56, 0.25) and (1, 0.375, 0) (`00912cf0`,
/// `00912ce0`, `00912cd0`; initializers 00509b0f to 00509b77), opaque.
pub const LIGHT: u32 = 0xffff_bf7f;
pub const MIDDLE: u32 = 0xffff_8e3f;
pub const DEEP: u32 = 0xffff_5f00;
const _: () = assert!(PIECES[2] as usize == PIECES_MAX && PIECES[0] >= 3, "a closed band");
const _: () = assert!(BANDS[0] < RADIUS && BANDS[0] > BANDS[2], "a band inside its edge");

/// What stands in a ring, which settles how it is drawn (above).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ground,
    Tree,
    Flying,
}

/// One ring: its unit's place, its rotation (rows of the model's axes, as a placed unit's),
/// its class's selection size (above 0) and its kind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub place: [f32; 3],
    pub rotation: [f32; 9],
    pub size: f32,
    pub kind: Kind,
}

/// The scale of `ring`'s model: its outer radius is half of it.
pub fn scale(ring: &Ring) -> f32 {
    assert!(ring.size > 0.0 && ring.size.is_finite(), "a class with a ring");
    let scale = match ring.kind {
        Kind::Ground => GROWTH * ring.size + ring.size,
        Kind::Tree | Kind::Flying => ring.size,
    };
    assert!(scale >= ring.size, "grown, never shrunk");
    scale
}

/// The width of `ring`'s band before its scale: the model its size picks, or the first.
fn band(ring: &Ring) -> f32 {
    let model = match ring.kind {
        Kind::Ground => SIZES.iter().take_while(|most| ring.size > **most).count(),
        Kind::Tree | Kind::Flying => 0,
    };
    assert!(model < BANDS.len(), "one of the three models");
    assert!(ring.size > 0.0, "a class with a ring");
    BANDS[model]
}

/// The colour of spoke `spoke` of a ring of `pieces`: light at the front and the back, deep at
/// the sides, with a step between where there are spokes for it.
fn colour(pieces: u8, spoke: u8) -> u32 {
    assert!(PIECES.contains(&pieces), "a detail's ring");
    assert!(spoke < pieces, "a spoke of the ring");
    let half = pieces / 2;
    let from_end = (spoke % half).min(half - spoke % half);
    match (pieces, from_end) {
        (_, 0) => LIGHT,
        (8 | 10, 1) => MIDDLE,
        _ => DEEP,
    }
}

/// Writes `ring` at Model Detail `detail` into `vertices` and `indices`; returns how many of
/// each.
fn fill(
    ring: &Ring,
    detail: u8,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> (usize, usize) {
    assert!(vertices.len() >= CORNERS_MAX && indices.len() >= INDICES_MAX, "room for a ring");
    let pieces = PIECES[usize::from(detail.min(2))];
    let (scale, inner) = (scale(ring), RADIUS - band(ring));
    let (r, [x, y, z]) = (&ring.rotation, ring.place);
    for spoke in 0..pieces {
        let angle = f32::from(spoke) * core::f32::consts::TAU / f32::from(pieces);
        let (sine, cosine) = (rts_engine::scalar::sin(angle), rts_engine::scalar::cos(angle));
        for (edge, radius, v) in [(0, RADIUS, 0.0), (1, inner, 1.0)] {
            let (px, py) = (-sine * radius * scale, cosine * radius * scale);
            vertices[usize::from(spoke) * 2 + edge] = Vertex {
                position: [
                    x + r[0] * px + r[1] * py,
                    y + r[3] * px + r[4] * py,
                    z + r[6] * px + r[7] * py,
                ],
                normal: [0.0; 3],
                colour: colour(pieces, spoke),
                uv: [0.5, v],
            };
        }
    }
    let corners = u16::from(pieces) * 2;
    for piece in 0..u16::from(pieces) {
        let (near, far) = (piece * 2, (piece * 2 + 2) % corners);
        let at = usize::from(piece) * 6;
        indices[at..at + 6].copy_from_slice(&[near, far, near + 1, near + 1, far, far + 1]);
    }
    assert!(indices[..usize::from(pieces) * 6].iter().all(|i| *i < corners), "its own corners");
    (usize::from(corners), usize::from(pieces) * 6)
}

/// Records the rings of `rings` that are drawn over the units (`aloft`: the flying ones) or
/// under them (the rest) from `camera` into `list`, with `texture` (`UnitSelection`) at Model
/// Detail `detail`. Returns the rings recorded.
pub fn draw<'t>(
    (rings, aloft): (&[Ring], bool),
    (texture, detail): (Option<Texture<'t>>, u8),
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let Some(picture) = texture else { return 0 };
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let marker = crate::markers::state(camera.fog());
    let state = if aloft {
        State { compare: Compare::LessEqual, depth_range: (0.0, 1.0), ..marker }
    } else {
        marker
    };
    let mut recorded = 0u32;
    for ring in rings.iter().filter(|r| (r.kind == Kind::Flying) == aloft) {
        let (corners, count) = fill(ring, detail, (vertices, indices));
        let shape = (&vertices[..corners], &indices[..count]);
        let drawn = list.draw_triangles(&state, &transform, shape.0, shape.1, Some(&picture));
        recorded += u32::from(drawn);
    }
    assert!(recorded as usize <= rings.len(), "a ring a unit at most");
    assert_eq!(state.depth, render::raster::Depth::Test, "rings write no depth");
    recorded
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{CORNERS_MAX, DEEP, INDICES_MAX, Kind, LIGHT, MIDDLE, Ring, draw, fill, scale};
    use crate::scene::Camera;
    use render::raster::{Target, Texture, Vertex};
    use std::vec;

    const LEVEL: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    fn ring(size: f32, kind: Kind) -> Ring {
        Ring { place: [8.0, 8.0, 0.0], rotation: LEVEL, size, kind }
    }

    /// A ground unit's ring is 0.65 of its class's size in radius: the Imperial Cuirassier's
    /// 0.4 gives 0.26 of a tile, a Town Center's 1.9 gives 1.235. A tree's and a flier's are
    /// half the size.
    #[test]
    fn a_ring_is_sized_from_its_class() {
        let radius = |size, kind| scale(&ring(size, kind)) * 0.5;
        assert!((radius(0.4, Kind::Ground) - 0.26).abs() < 1.0e-6, "a cuirassier's");
        assert!((radius(1.9, Kind::Ground) - 1.235).abs() < 1.0e-5, "a town center's");
        assert!((radius(1.0, Kind::Flying) - 0.5).abs() < 1.0e-6, "an aircraft's");
        assert!((radius(0.5, Kind::Tree) - 0.25).abs() < 1.0e-6, "a tree's");
    }

    /// Each detail's ring has the original's spoke colours in order and closes on itself; the
    /// band narrows, before its scale, as the size passes 0.75 and 1.5.
    #[test]
    fn the_band_is_the_originals() {
        let (mut v, mut i) = ([Vertex::default(); CORNERS_MAX], [0u16; INDICES_MAX]);
        let (l, m, d) = (LIGHT, MIDDLE, DEEP);
        let expected: [&[u32]; 3] =
            [&[l, d, d, l, d, d], &[l, m, d, m, l, m, d, m], &[l, m, d, d, m, l, m, d, d, m]];
        for (detail, colours) in (0u8..).zip(expected) {
            let (corners, count) = fill(&ring(1.0, Kind::Ground), detail, (&mut v[..], &mut i[..]));
            assert_eq!((corners, count), (colours.len() * 2, colours.len() * 6));
            let made = v[..corners].chunks(2).map(|c| c[0].colour);
            assert!(made.eq(colours.iter().copied()), "detail {detail}");
            assert_eq!(i[count - 5], 0, "the last piece ends at the first spoke");
        }
        let width = |size: f32, v: &mut [Vertex], i: &mut [u16]| {
            let made = ring(size, Kind::Ground);
            fill(&made, 2, (&mut *v, i));
            (v[0].position[1] - v[1].position[1]) / scale(&made)
        };
        for (size, band) in [(0.75, 0.08), (0.8, 0.05), (1.5, 0.05), (1.6, 0.025)] {
            assert!((width(size, &mut v, &mut i) - band).abs() < 1.0e-5, "size {size}");
        }
    }

    /// A ground ring shows over ground already in the depth buffer, its middle left open, and
    /// writes no depth; a flier's waits for the pass over the units, and its depth is tested.
    #[test]
    fn rings_draw_in_their_pass() {
        let texels = [0xffff_ffffu32; 4];
        let picture = Texture { width: 2, height: 2, texels: &texels, levels: &[] };
        let rings = [ring(6.0, Kind::Ground), ring(6.0, Kind::Flying)];
        let camera = Camera::top_down((8.0, 8.0, 0.0), 1.0);
        let (mut v, mut i) = ([Vertex::default(); CORNERS_MAX], [0u16; INDICES_MAX]);
        for (aloft, expected) in [(false, true), (true, false)] {
            let (mut colour, mut depth) = (vec![0u32; 64 * 64], vec![0.0f32; 64 * 64]);
            if !aloft {
                depth.fill(0.5);
            }
            let before = depth.clone();
            let mut target = Target::new(64, 64, &mut colour, &mut depth);
            let (drawn, _) = crate::testing::draw(&mut target, |list| {
                draw((&rings, aloft), (Some(picture), 2), &camera, list, (&mut v, &mut i))
            });
            assert_eq!(drawn, 1, "one ring a pass");
            assert_eq!(colour.iter().any(|c| *c != 0), expected, "aloft {aloft}");
            assert_eq!(colour[32 * 64 + 32], 0, "open in the middle");
            assert_eq!(depth, before, "no depth written");
        }
    }
}
