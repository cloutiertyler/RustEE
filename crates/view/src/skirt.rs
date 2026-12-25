//! The black ground past the map's edges (`notes/rendering.md` 10.2.1): the terrain mesh closes
//! itself with a skirt, so that past the map's diamond the original shows black and not the sky.
//!
//! `GETerrainMesh::UpdateVisibleTerrain` (lle 1003cd4d) ends with
//! `Generate{Front,Back,Left,Right}EdgePolygons` (1003ab3a, 100394a8, 1003aeae, 1003b210) and
//! `GenerateCorner{FrontLeft,FrontRight,BackLeft,BackRight}Polygons` (1003a22a, 10039d87 and
//! their like). From each grid point of an edge the skirt falls to sea level 5 tiles out along
//! both axes, then runs flat out to the rear plane: `⌊rear − t + 1⌋` tiles along both axes, `t`
//! the eye's distance from the edge's plane (the whole rear distance with the eye outside).
//! At a corner a fan of six triangles joins the two sides. Every vertex is black and opaque
//! (`CreateNewEdgeVertex` 100393c1), untextured, and drawn with the terrain's state, so the
//! world's fog takes it into the horizon at the rear plane.
//!
//! The original makes only the stretch its frustum test sees, and in place of a corner out of
//! sight runs the side on for 1000 tiles. The port makes every stretch the view can reach and
//! every corner **[port: the same ground covered]**.

use crate::scene::{Camera, Lens};
use render::command::List;
use render::raster::{Blend, Cull, Depth, Source, State, Vertex};
use rts_engine::map::Map;

/// How far out along both axes the skirt reaches sea level, and how far along one axis a
/// corner's middle point does (`GenerateCornerFrontLeftPolygons`).
const FALL: f32 = 5.0;
const CORNER_FALL: f32 = 7.0;
/// The rear plane of the top-down view (`Camera::transform`'s orthographic planes).
const REAR_ORTHOGRAPHIC: f32 = 400.0;
/// The skirt's colour.
const BLACK: u32 = 0xff00_0000;
/// Edge segments one side can need: a point a tile, and three vertices a point.
const SEGMENTS_MAX: u32 = 2 * rts_engine::map::SIDE_MAX;
const _: () = assert!((SEGMENTS_MAX + 1) * 3 <= 1 << 16, "a side's vertices fit 16-bit indices");

/// One side of the map's diamond: the grid point it starts at, the step along it, its length in
/// steps, and the step out of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    start: (i32, i32),
    step: (i32, i32),
    count: u32,
    out: (f32, f32),
}

/// A step out of the map and how many of them the skirt runs.
type Outward = ((f32, f32), f32);

/// The four sides, front, back, left and right (`InitializePlanes` 1003bcd1), of a map with
/// sides `a` and `b`: the lines `y − x = b`, `x − y = b`, `x + y = b` and `x + y = 2a + b`.
fn sides((a, b): (u32, u32)) -> [Side; 4] {
    assert!(a > 0 && b > 0, "a map with both sides");
    assert!(a + b <= SEGMENTS_MAX, "a bounded map");
    let whole = |v: u32| i32::try_from(v).expect("a map's side");
    let (near, far) = ((0, whole(b)), (whole(a), whole(a + b)));
    [
        Side { start: near, step: (1, 1), count: a, out: (-1.0, 1.0) },
        Side { start: (whole(b), 0), step: (1, 1), count: a, out: (1.0, -1.0) },
        Side { start: near, step: (1, -1), count: b, out: (-1.0, -1.0) },
        Side { start: far, step: (1, -1), count: b, out: (1.0, 1.0) },
    ]
}

/// How many tiles out along both axes a side's skirt runs, seen from `eye` with the rear plane
/// at `rear`; `None` for a side beyond the rear plane, which nothing sees.
fn reach(side: &Side, eye: [f32; 3], rear: f32) -> Option<f32> {
    assert!(rear > 0.0, "a rear plane ahead");
    #[allow(clippy::cast_precision_loss, reason = "small grid positions")]
    let start = (side.start.0 as f32, side.start.1 as f32);
    let along = (start.0 - eye[0]) * side.out.0 + (start.1 - eye[1]) * side.out.1;
    let distance = along * core::f32::consts::FRAC_1_SQRT_2;
    let out = if distance <= 0.0 { rear } else { rear - distance + 1.0 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = (out.max(0.0) as i32) as f32;
    // A tile past the rear plane when the eye stands on the side's line itself.
    assert!(whole <= rear + 1.0, "no farther than a tile past the rear plane");
    (whole >= 1.0).then_some(whole)
}

/// A black point of the skirt.
fn point(x: f32, y: f32, z: f32) -> Vertex {
    assert!(x.is_finite() && y.is_finite(), "a place on the ground");
    assert!(z.is_finite(), "a height");
    Vertex { position: [x, y, z], colour: BLACK, ..Vertex::default() }
}

/// Writes the stretch of `side` within the view's reach of `eye`, running `out` tiles out, into
/// `vertices` and `indices`; returns how many of each.
fn stretch(
    map: &Map<'_>,
    (side, out): (&Side, f32),
    (eye, rear): ([f32; 3], f32),
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> (usize, usize) {
    #[allow(clippy::cast_precision_loss, reason = "small grid positions")]
    let (start, step) =
        ((side.start.0 as f32, side.start.1 as f32), (side.step.0 as f32, side.step.1 as f32));
    // Where along the side the eye stands, in steps, and the steps the view can reach from
    // there: nothing drawn lies farther from the eye than twice the rear plane's depth.
    let at = ((eye[0] - start.0) * step.0 + (eye[1] - start.1) * step.1) * 0.5;
    let near = rear * 2.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let bound = |v: f32| (v.max(0.0) as u32).min(side.count);
    let (first, last) = (bound(at - near), bound(at + near + 1.0));
    assert!(first <= last && last <= side.count, "a stretch of the side");
    let (mut made, mut used) = (0usize, 0usize);
    for n in first..=last {
        let n = i32::try_from(n).expect("a map's side");
        let (x, y) = (side.start.0 + side.step.0 * n, side.start.1 + side.step.1 * n);
        let on = u32::try_from(x).ok().zip(u32::try_from(y).ok()).expect("a grid point");
        let height = map.vertex_height(on.0, on.1).unwrap_or(0.0);
        #[allow(clippy::cast_precision_loss, reason = "small grid positions")]
        let (x, y) = (x as f32, y as f32);
        let away = |d: f32| point(x + side.out.0 * d, y + side.out.1 * d, 0.0);
        vertices[made..made + 3].copy_from_slice(&[point(x, y, height), away(FALL), away(out)]);
        if made > 0 {
            let base = u16::try_from(made - 3).expect("a side fits 16 bits");
            let quads = [0, 4, 1, 0, 3, 4, 1, 5, 2, 1, 4, 5].map(|k| base + k);
            indices[used..used + 12].copy_from_slice(&quads);
            used += 12;
        }
        made += 3;
    }
    assert!(made >= 3 && used == (made / 3 - 1) * 12, "four triangles a segment");
    (made, used)
}

/// A corner's fan: the corner at `at` between a side going out by `one` and one by `other`, each
/// given with its reach (`GenerateCornerFrontLeftPolygons` 1003a22a's seven points and six
/// triangles).
fn corner(
    map: &Map<'_>,
    at: (i32, i32),
    ((one, one_reach), (other, other_reach)): (Outward, Outward),
) -> ([Vertex; 7], [u16; 18]) {
    let on = u32::try_from(at.0).ok().zip(u32::try_from(at.1).ok()).expect("a grid point");
    assert!(on.0 <= map.side() && on.1 <= map.side(), "a corner of the map");
    assert!(one_reach >= 1.0 && other_reach >= 1.0, "both sides in reach");
    let height = map.vertex_height(on.0, on.1).unwrap_or(0.0);
    #[allow(clippy::cast_precision_loss, reason = "small grid positions")]
    let (x, y) = (at.0 as f32, at.1 as f32);
    let away =
        |d: f32, e: f32| point(x + one.0 * d + other.0 * e, y + one.1 * d + other.1 * e, 0.0);
    let vertices = [
        point(x, y, height),
        away(FALL, 0.0),
        away(CORNER_FALL * 0.5, CORNER_FALL * 0.5),
        away(0.0, FALL),
        away(one_reach, 0.0),
        away(one_reach, other_reach),
        away(0.0, other_reach),
    ];
    (vertices, [0, 2, 1, 0, 3, 2, 1, 2, 4, 2, 3, 6, 2, 6, 4, 4, 6, 5])
}

/// Records the skirt round `map` seen from `camera` into `list`, with `vertices` and `indices`
/// as scratch. Returns the triangles recorded.
pub fn draw(
    map: &Map<'_>,
    camera: &Camera,
    list: &mut List<'_, '_, '_>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let most = (SEGMENTS_MAX + 1) as usize;
    assert!(vertices.len() >= most * 3 && indices.len() >= most * 12, "room for a side");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let state = State {
        blend: Blend::Opaque,
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        cull: Cull::None,
        depth: Depth::TestWrite,
        fog: camera.fog(),
        ..State::USUAL
    };
    let rear = if camera.lens == Lens::Orthographic { REAR_ORTHOGRAPHIC } else { camera.rear() };
    let eye = camera.eye();
    let sides = sides(map.dimensions());
    let reaches = sides.map(|side| reach(&side, eye, rear));
    let mut recorded = 0u32;
    for (side, out) in sides.iter().zip(reaches) {
        let Some(out) = out else { continue };
        let scratch = (&mut *vertices, &mut *indices);
        let (made, used) = stretch(map, (side, out), (eye, rear), scratch);
        // An eye far past the side's end leaves a stretch of one point and no triangle.
        if used > 0 {
            let (v, i) = (&vertices[..made], &indices[..used]);
            let drawn = list.draw_triangles(&state, &transform, v, i, None);
            recorded += u32::try_from(used / 3).expect("a side's triangles") * u32::from(drawn);
        }
    }
    let [front, back, left, right] = [0, 1, 2, 3].map(|n: usize| (sides[n], reaches[n]));
    let end = |side: Side| {
        let count = i32::try_from(side.count).expect("a map's side");
        (side.start.0 + side.step.0 * count, side.start.1 + side.step.1 * count)
    };
    let corners = [
        (front.0.start, front, left),
        (end(front.0), front, right),
        (back.0.start, back, left),
        (end(back.0), back, right),
    ];
    for (at, one, other) in corners {
        let (Some(a), Some(b)) = (one.1, other.1) else { continue };
        let (v, i) = corner(map, at, ((one.0.out, a), (other.0.out, b)));
        let drawn = list.draw_triangles(&state, &transform, &v, &i, None);
        recorded += 6 * u32::from(drawn);
    }
    assert!(recorded % 2 == 0, "triangles in pairs");
    recorded
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{draw, reach, sides};
    use crate::scene::{Camera, REAR, TIME_OF_DAY_START};
    use render::raster::{Target, Vertex};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;

    /// The sides of a 30 by 20 map meet at the diamond's corners (0, 20), (30, 50), (20, 0) and
    /// (50, 30).
    #[test]
    fn the_sides_meet_at_the_corners() {
        let [front, back, left, right] = sides((30, 20));
        assert_eq!((front.start, front.count), ((0, 20), 30));
        assert_eq!((back.start, back.count), ((20, 0), 30));
        assert_eq!((left.start, left.count), ((0, 20), 20), "ending at (20, 0)");
        assert_eq!((right.start, right.count), ((30, 50), 20), "ending at (50, 30)");
    }

    /// The skirt runs `⌊35 − t + 1⌋` out from a side `t` away, the whole 35 with the eye
    /// outside it, and a side beyond the rear plane has none.
    #[test]
    fn the_skirt_runs_to_the_rear_plane() {
        let front = sides((40, 40))[0];
        // The front side is the line y − x = 40; 10 inside it is 10 √2 less.
        let inside = |t: f32| [20.0, 60.0 - t * core::f32::consts::SQRT_2, 5.0];
        assert_eq!(reach(&front, inside(10.5), REAR), Some(25.0));
        assert_eq!(reach(&front, inside(-3.0), REAR), Some(35.0), "outside");
        assert_eq!(reach(&front, inside(40.0), REAR), None, "out of sight");
        // A hair inside the line, which a camera scrolled to the edge stands on.
        assert_eq!(reach(&front, [1.0e-7, 40.0, 5.0], REAR), Some(36.0), "a tile more");
    }

    /// From the farthest zoom looking at each of a map's sides and a corner, over a sky, no
    /// ground past the edge and nearer than the fog's end shows the sky, and beside the sides
    /// that run away from the camera, where the skirt lies at one depth, it is black.
    #[test]
    fn past_every_edge_the_ground_is_black() {
        let (tiles, points, visibility) = counts(80, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; points as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(40, 40, 1, 0, storage).unwrap();
        let (mut vertices, mut indices) = (vec![Vertex::default(); 1 << 16], vec![0u16; 1 << 17]);
        let sky = crate::scene::horizon_colour(TIME_OF_DAY_START) & 0x00ff_ffff;
        let (mut seen, mut black) = (0u32, 0u32);
        for at in [(20.0, 60.0), (60.0, 20.0), (20.0, 20.0), (60.0, 60.0), (0.0, 40.0)] {
            let (mut colour, mut depth) = (vec![0u32; 64 * 48], vec![1.0f32; 64 * 48]);
            let mut target = Target::new(64, 48, &mut colour, &mut depth);
            let camera = Camera::perspective(at, 0.0, 1.0);
            crate::testing::draw(&mut target, |list| {
                crate::sky::draw(&camera, map.dimensions(), TIME_OF_DAY_START, list);
                draw(&map, &camera, list, (&mut vertices, &mut indices))
            });
            // Whether a pixel's ground point lies outside the diamond, clear of its line.
            let projector = camera.projector(64, 48);
            for row in 0..48u16 {
                for column in 0..64u16 {
                    let pixel = (f32::from(column) + 0.5, f32::from(row) + 0.5);
                    let Some((x, y)) = projector.ground_point(pixel, 0.0, REAR) else { continue };
                    let inside = (x + y - 80.0).abs() < 40.5 && (x - y).abs() < 40.5;
                    let index = usize::from(row) * 64 + usize::from(column);
                    let near = projector.normalized([x, y, 0.0]).2 < 30.0;
                    if !inside && near {
                        let shown = colour[index] & 0x00ff_ffff;
                        assert_ne!(shown, sky, "{at:?} {column} {row}");
                        seen += 1;
                        black += u32::from(shown == 0);
                    }
                }
            }
        }
        assert!(seen > 1000, "some ground past the edges: {seen}");
        assert!(black > 500, "black beside the camera: {black}");
    }
    /// The far edge as NeoEE drew it (its picture s7, 1920 by 1080, the edge 126 rows down),
    /// through its camera, the farther reach between the bars: the ground runs unhazed to the edge,
    /// and above it all is black but for a fade into the horizon's colour toward the top, the same
    /// as the picture's row by row (this ground lies at sea level, the picture's a little above, which
    /// makes it up to 9 of 255 brighter). That fade is the world's fog, 8 units deep, by each
    /// pixel's own depth: no other depth gives its slope, and a factor clamped at the skirt's far
    /// corners would begin it at the edge.
    #[test]
    fn past_the_far_edge_is_black_as_neoees_picture_shows() {
        let (tiles, points, visibility) = counts(160, 1);
        let (mut tiles, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; points as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(80, 80, 1, 0, storage).unwrap();
        let (mut vertices, mut indices) = (vec![Vertex::default(); 1 << 16], vec![0u16; 1 << 17]);
        let sky = crate::scene::horizon_colour(TIME_OF_DAY_START);
        // The far side is y − x = 80. The camera stands where that line falls on row 126.
        let standing = |back: f32| {
            let mut camera = Camera::perspective((40.0 + back, 120.0 - back), 0.0, 1.0);
            camera.set_reach(crate::scene::Reach::FARTHER);
            camera.band = crate::scene::PLAY_BAND;
            camera
        };
        let edge = |back: f32| standing(back).project([40.0, 120.0, 0.0], 1920, 1080).unwrap().1;
        let back = (0..4000u16).map(|step| f32::from(step) * 0.01).find(|b| edge(*b) <= 126.0);
        let camera = standing(back.expect("a place the edge is seen so from"));
        let (mut colour, mut depth) = (vec![0u32; 1920 * 1080], vec![1.0f32; 1920 * 1080]);
        let mut target = Target::new(1920, 1080, &mut colour, &mut depth);
        crate::testing::draw(&mut target, |list| {
            list.clear(0x00ff_00ff, 1.0);
            draw(&map, &camera, list, (&mut vertices, &mut indices));
            let colours = [[60, 120, 40]];
            crate::scene::terrain(&map, &colours, &camera, list, &mut vertices, &mut indices);
        });
        for column in [100, 960, 1400] {
            let at = |row: usize| colour[row * 1920 + column] & 0x00ff_ffff;
            // NeoEE's own pixels, the same in every column of the picture.
            let seen = [
                (33, 0x0021_2b2f),
                (40, 0x001c_2327),
                (50, 0x0013_191b),
                (60, 0x000b_0e10),
                (70, 0x0003_0405),
            ];
            for (row, neoee) in seen {
                for shift in [16, 8, 0] {
                    let (shown, theirs) = (at(row) >> shift & 0xff, neoee >> shift & 0xff);
                    assert!(shown.abs_diff(theirs) <= 9, "{column} {row}: {:06x}", at(row));
                }
            }
            assert!(at(33) & 0xff < (sky & 0xff) / 4, "faint");
            // NeoEE's own pixels are black from row 80 down.
            let black = |row: usize| [16, 8, 0].iter().all(|s| at(row) >> s & 0xff <= 2);
            assert!((80..124).all(black), "black next to the edge");
            let ground = at(130);
            assert!((ground >> 8 & 0xff) > (ground & 0xff) + 40, "unhazed: {ground:06x}");
            assert_eq!(at(130), at(150), "no fade on the ground");
        }
    }
}
