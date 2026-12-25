//! The area effect's outline on the ground (`notes/rendering.md` 10.2 step 4): when the
//! person has selected a finished building whose class carries an area effect, the outline of
//! the squares that effect reaches around every finished building of that class the person
//! owns, drawn along the tile edges on the terrain with the `AreaEffect` texture marching
//! along it.
//!
//! `EESelectedGroup::RebuildOutline_005f969d` makes the squares: the first selected unit
//! that is a building (class `+0x4b4` 2), finished (`+0x340`), not of class 0x42, and carries
//! an area effect (the first of its stats' four slots `+0xfc..+0x108` that is set) gives the
//! reach `c`, the template's radius (`+0x2c`) times its stats' `+0x84`; then each of the
//! person's finished units of that class gives the square `floor(x ± c)`, `floor(y ± c)`
//! around its place (`+0x13c`, `+0x14c`), kept as top, left, right, bottom
//! (`FUN_005f98df`). `CollectUnsharedRectEdges_005191ec` cuts each square's edges into unit
//! segments, bottom, top, left and right in turn, each from its low end, and keeps a segment
//! unless another square holds both its ends (its bounds included, `IntRectContainsPoint_0040ddc6`)
//! without sharing that edge's line: a square's segment inside another's is dropped, a segment
//! two squares share on one line is kept twice. The segments go to the map (`+0x1816c0`), which
//! `EEROTerrain`'s frame setup (00506fb9) copies to the list it draws (`DAT_00912900`).
//!
//! The draw (`EEROTerrain::Render` 00508390, `DrawGridLines` in `DX7HRTnLDisplay.dll`
//! 1000588e): a line list, each segment from its first point to its second at the terrain's
//! vertex heights (a height below 0 taken as 0, so over water the line lies on the surface),
//! when both points lie in the mesh's drawn window; texture coordinates `(0, p)` and
//! `(0, p + 1)` with `p` the marching phase (`DAT_008d2b90`), which gains 0.8 a second
//! (`0082c2e8` times `00827ac4` a millisecond) and drops by 1 once it reaches 1
//! (`PrepareRenderFrame_0050130d`). The state: the viewport's depth range [0, 0] with the
//! depth tested (less) and not written, so the lines lie over the ground but under the units
//! drawn after them; opaque (1, 0); the fog off; lit white (the material white, the colour from
//! the material, the sky's or clouds' ambient at least white); the texture (`textures\AreaEffect`,
//! loaded by `LoadSkyAndAreaEffectAssets_0050750a`) modulated, point sampled, wrapped. So each
//! pixel takes the texel of column 0 at the row `v` reaches there.
//!
//! The port rasterizes each line as the rasterizer's 2D lines are (`render::raster::draw_lines`:
//! the pixel centres along the major axis), its `v` interpolated with the perspective, and
//! records each pixel as a point of its texel's colour **[port: the rasterizer's lines carry no
//! texture]**. A line with an end behind the camera is not drawn **[port: Direct3D clips it]**.

use crate::scene::Camera;
use render::command::List;
use render::raster::{Blend, Compare, Cull, Depth, Point2, Source, State, Texture};
use rts_engine::map::Map;

/// A square an area effect reaches, in whole tiles: `y` of the top, `x` of the left and the
/// right, `y` of the bottom, as `FUN_005f98df` keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Square {
    pub top: i32,
    pub left: i32,
    pub right: i32,
    pub bottom: i32,
}

/// A unit segment of the outline, from its first grid point to its second.
pub type Segment = [(i32, i32); 2];

/// The marching phase's gain a millisecond (`0082c2e8`, 0.8, times `00827ac4`, 0.001).
pub const PHASE_SPEED: f32 = 0.8;
pub const PHASE_MILLISECOND: f32 = 0.001;
/// The longest line, in pixels along its major axis (as `render::raster::draw_lines`).
pub const LINE_PIXELS_MAX: i32 = 8192;

impl Square {
    /// Whether `(x, y)` lies in the square, its bounds included (`IntRectContainsPoint_0040ddc6`).
    fn holds(&self, (x, y): (i32, i32)) -> bool {
        let inside = self.left <= x && x <= self.right && self.bottom <= y && y <= self.top;
        assert!(!inside || self.left <= self.right, "a square holding a point is not inverted");
        inside
    }
}

/// The square an area effect of reach `reach` covers around `(x, y)`: each bound floored
/// (`fistp` and a step down when the integer is above it), from the x87's exact difference.
pub fn square((x, y): (f32, f32), reach: f32) -> Square {
    assert!(x.is_finite() && y.is_finite() && reach.is_finite(), "a place and a reach");
    assert!((0.0..1.0e6).contains(&reach), "a reach");
    #[allow(clippy::cast_possible_truncation, reason = "map positions")]
    let floor = |value: f64| {
        let truncated = value as i32;
        if f64::from(truncated) > value { truncated - 1 } else { truncated }
    };
    let (x, y, c) = (f64::from(x), f64::from(y), f64::from(reach));
    let found =
        Square { top: floor(y + c), left: floor(x - c), right: floor(x + c), bottom: floor(y - c) };
    assert!(found.left <= found.right && found.bottom <= found.top, "not inverted");
    found
}

/// Whether segment `from`..`to` of square `own`'s edge stays: no other square holds both its
/// ends unless that square's own edge lies on the same line (`same_line`).
fn kept(
    squares: &[Square],
    own: usize,
    (from, to): ((i32, i32), (i32, i32)),
    same_line: &dyn Fn(&Square) -> bool,
) -> bool {
    let dropped = squares
        .iter()
        .enumerate()
        .any(|(at, other)| at != own && other.holds(from) && other.holds(to) && !same_line(other));
    assert!(own < squares.len(), "a square of the list");
    !dropped
}

/// The outline of `squares` (`CollectUnsharedRectEdges_005191ec`): each square's unit
/// segments, bottom, top, left and right, that no other square hides, into `segments` in that
/// order. Returns how many were written; it stops when `segments` is full.
pub fn outline(squares: &[Square], segments: &mut [Segment]) -> usize {
    let mut count = 0usize;
    let mut push = |segment: Segment, count: &mut usize| {
        if *count < segments.len() {
            segments[*count] = segment;
            *count += 1;
        }
    };
    for (own, square) in squares.iter().enumerate() {
        let Square { top, left, right, bottom } = *square;
        assert!(left <= right && bottom <= top, "a square, not inverted");
        for x in left..right {
            let ends = ((x, bottom), (x + 1, bottom));
            if kept(squares, own, ends, &|o: &Square| o.bottom == bottom) {
                push([ends.0, ends.1], &mut count);
            }
        }
        for x in left..right {
            let ends = ((x, top), (x + 1, top));
            if kept(squares, own, ends, &|o: &Square| o.top == top) {
                push([ends.0, ends.1], &mut count);
            }
        }
        for y in bottom..top {
            let ends = ((left, y), (left, y + 1));
            if kept(squares, own, ends, &|o: &Square| o.left == left) {
                push([ends.0, ends.1], &mut count);
            }
        }
        for y in bottom..top {
            let ends = ((right, y), (right, y + 1));
            if kept(squares, own, ends, &|o: &Square| o.right == right) {
                push([ends.0, ends.1], &mut count);
            }
        }
    }
    assert!(count <= segments.len(), "within the room given");
    count
}

/// The marching phase after `milliseconds` more (`PrepareRenderFrame_0050130d`): it gains
/// `ms × 0.8 × 0.001`, on the x87, and drops by 1 once it reaches 1. The original takes off 1 at
/// most once a frame and does not cap the elapsed time, so after a long frame (a slow load) the
/// phase stays above 1 and comes back down by 1 a frame; the texture wraps, so that is harmless.
pub fn phase(phase: f32, milliseconds: u32) -> f32 {
    assert!(phase.is_finite(), "a phase is a number");
    assert!(phase >= 0.0, "a phase never runs backwards");
    let gained = f64::from(milliseconds) * f64::from(PHASE_SPEED) * f64::from(PHASE_MILLISECOND)
        + f64::from(phase);
    #[allow(clippy::cast_possible_truncation, reason = "stored as the float it is")]
    let mut next = gained as f32;
    if next >= 1.0 {
        next -= 1.0;
    }
    assert!(next.is_finite(), "a phase");
    next
}

/// How the outline draws: the depth tested (less) and not written at depth 0, opaque, no fog,
/// no culling, the points' colours as they are (each the texel its pixel samples).
pub fn state() -> State {
    let state = State {
        blend: Blend::Opaque,
        depth: Depth::Test,
        compare: Compare::Less,
        alpha_above: None,
        cull: Cull::None,
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        fog: None,
        lighting: None,
        depth_range: (0.0, 0.0),
        ..State::USUAL
    };
    assert_eq!(state.depth, Depth::Test, "z test only");
    assert_eq!(state.depth_range, (0.0, 0.0), "at the front, whatever the lines' depth");
    assert_eq!(state.blend, Blend::Opaque, "blend (1, 0)");
    state
}

/// Texel `(0, v)` of `texture` point sampled with wrapping, as `render::raster` samples it:
/// column 0, row `floor(v · height − ½ + ½)` wrapped.
fn texel(texture: &Texture<'_>, v: f32) -> u32 {
    assert!(texture.width > 0 && texture.height > 0, "a texture with texels");
    #[allow(clippy::cast_precision_loss, reason = "a small texture")]
    let y = v * texture.height as f32 - 0.5;
    #[allow(clippy::cast_possible_truncation, reason = "a texel row near the texture")]
    let row = {
        let shifted = y + 0.5;
        let truncated = shifted as i32;
        #[allow(clippy::cast_precision_loss, reason = "small")]
        let floor = if truncated as f32 > shifted { truncated - 1 } else { truncated };
        floor.rem_euclid(i32::try_from(texture.height).expect("a small texture"))
    };
    let at = usize::try_from(row).expect("wrapped into the texture")
        * usize::try_from(texture.width).expect("a small texture");
    assert!(at < texture.texels.len(), "a texel of the texture");
    texture.texels[at] | 0xff00_0000
}

/// A line's end on the target: pixel position and `1/w`.
pub(crate) fn end_of(
    matrix: &render::math::Matrix,
    point: [f32; 3],
    (w, h): (f32, f32),
) -> Option<[f32; 3]> {
    let clip = matrix.apply(point);
    if clip[3] <= 0.0 || !clip.iter().all(|v| v.is_finite()) {
        return None;
    }
    let inverse = 1.0 / clip[3];
    let pixel = [(clip[0] * inverse + 1.0) * 0.5 * w, (1.0 - clip[1] * inverse) * 0.5 * h, inverse];
    assert!(pixel.iter().all(|v| v.is_finite()), "a finite end");
    Some(pixel)
}

/// The pixels of one line from `a` to `b` (pixel position and `1/w`), as `draw_lines` covers
/// them, each with its `v` from `v0` to `v0 + 1` corrected for the perspective, into `points`
/// from `count`. Returns the new count.
fn line_points(
    (a, b): ([f32; 3], [f32; 3]),
    (v0, texture): (f32, &Texture<'_>),
    points: &mut [Point2],
    mut count: usize,
) -> usize {
    let (x0, y0, x1, y1) = (a[0] + 0.001, a[1] + 0.001, b[0] + 0.001, b[1] + 0.001);
    let (dx, dy) = (x1 - x0, y1 - y0);
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return count;
    }
    let along_x = dx.abs() >= dy.abs();
    let (start, end, length) = if along_x { (x0, x1, dx) } else { (y0, y1, dy) };
    let (low, high) = (start.min(end), start.max(end));
    #[allow(clippy::cast_possible_truncation, reason = "pixel positions on a target")]
    let floor = |value: f32| {
        let truncated = value.clamp(-1.0e7, 1.0e7) as i32;
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let back = truncated as f32;
        if back > value { truncated - 1 } else { truncated }
    };
    let first = floor(low - 0.5) + 1;
    let last = (floor(high - 0.5) + 1).min(first + LINE_PIXELS_MAX);
    assert!(last - first <= LINE_PIXELS_MAX, "a bounded span");
    for major in first..last {
        if count == points.len() {
            break;
        }
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let t = ((major as f32 + 0.5) - start) / length;
        let minor = if along_x { y0 + t * dy } else { x0 + t * dx };
        let (px, py) = if along_x { (major, floor(minor)) } else { (floor(minor), major) };
        // `v / w` and `1 / w` move linearly on the screen; their ratio is `v` there.
        let inverse = a[2] + (b[2] - a[2]) * t;
        let v = (v0 * a[2] + (v0 + 1.0) * b[2] * t - v0 * a[2] * t) / inverse;
        // A 2D point names its pixel by its corner, as the rasterizer floors it and the GPU
        // centres it: half a pixel on lands on the pixel's edge, which drivers break apart.
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let (x, y) = (px as f32, py as f32);
        // The depth range puts every point at the front, whatever its depth inside the volume.
        points[count] = Point2 { x, y, z: 0.5, colour: texel(texture, v) };
        count += 1;
    }
    count
}

/// Records the outline `segments` over the ground of `map` seen from `camera` into `list`, the
/// texture `texture` at marching phase `phase`, through `points` (the pixels of a frame's
/// lines). Returns the segments drawn.
pub fn draw<'t>(
    map: &Map<'_>,
    segments: &[Segment],
    (camera, phase): (&Camera, f32),
    texture: &Texture<'t>,
    list: &mut List<'_, '_, 't>,
    points: &mut [Point2],
) -> u32 {
    assert!(!points.is_empty(), "room for the lines' pixels");
    assert!(phase.is_finite(), "a phase");
    if segments.is_empty() {
        return 0;
    }
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let matrix = transform.projection.then_after(&transform.world_view);
    #[allow(clippy::cast_precision_loss, reason = "small targets")]
    let size = (viewport.width as f32, viewport.height as f32);
    let (x0, y0, x1, y1) = crate::scene::window(map, camera);
    let inside = |(x, y): (i32, i32)| {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return None };
        (x0 <= x && x < x1 && y0 <= y && y < y1).then_some((x, y))
    };
    let (mut count, mut drawn) = (0usize, 0u32);
    for segment in segments {
        let (Some(a), Some(b)) = (inside(segment[0]), inside(segment[1])) else { continue };
        // The vertex's height, none below the water's surface.
        let at = |(x, y): (u32, u32)| {
            #[allow(clippy::cast_precision_loss, reason = "small map positions")]
            let point = [x as f32, y as f32, map.vertex_height(x, y).unwrap_or(0.0).max(0.0)];
            end_of(&matrix, point, size)
        };
        let (Some(a), Some(b)) = (at(a), at(b)) else { continue };
        count = line_points((a, b), (phase, texture), points, count);
        drawn += 1;
    }
    if count > 0 {
        let recorded = list.draw_points(&state(), &points[..count], false);
        assert!(recorded || list.dropped() > 0, "recorded, or the list's pool is full");
    }
    assert!(drawn as usize <= segments.len(), "a line a segment at most");
    drawn
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Segment, Square, draw, outline, phase, square};
    use crate::scene::Camera;
    use render::raster::{Point2, Target, Texture};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;
    use std::vec::Vec;

    /// A square's bounds are floored from the exact differences: `10.5 ± 2` gives 8 and 12, and
    /// near the map's corner `0.5 − 1` floors to −1, not up to 0.
    #[test]
    fn a_square_floors_its_bounds() {
        let found = square((10.5, 20.25), 2.0);
        assert_eq!(found, Square { top: 22, left: 8, right: 12, bottom: 18 });
        assert_eq!(square((0.5, 0.5), 1.0), Square { top: 1, left: -1, right: 1, bottom: -1 });
        assert_eq!(square((3.0, 3.0), 0.0), Square { top: 3, left: 3, right: 3, bottom: 3 });
    }

    /// One square two tiles by one makes six segments, bottom, top, left, right, each from its
    /// low end. Two squares overlapping by two columns: each one's edge inside the other is
    /// dropped (A's right, B's left), but the bottom and top segments both lie on are kept by
    /// each, as `CollectUnsharedRectEdges_005191ec` keeps them: twelve and twelve.
    #[test]
    fn the_outline_drops_the_edges_inside_another_square() {
        let mut segments = [[(0, 0); 2]; 64];
        let one = [Square { top: 1, left: 0, right: 2, bottom: 0 }];
        assert_eq!(outline(&one, &mut segments), 6);
        let expected: [Segment; 6] = [
            [(0, 0), (1, 0)],
            [(1, 0), (2, 0)],
            [(0, 1), (1, 1)],
            [(1, 1), (2, 1)],
            [(0, 0), (0, 1)],
            [(2, 0), (2, 1)],
        ];
        assert_eq!(segments[..6], expected);
        let two = [
            Square { top: 4, left: 0, right: 4, bottom: 0 },
            Square { top: 4, left: 2, right: 6, bottom: 0 },
        ];
        let count = outline(&two, &mut segments);
        assert_eq!(count, 24);
        assert!(!segments[..count].contains(&[(4, 1), (4, 2)]), "A's right inside B");
        assert!(!segments[..count].contains(&[(2, 1), (2, 2)]), "B's left inside A");
        let shared = segments[..count].iter().filter(|s| **s == [(3, 0), (4, 0)]).count();
        assert_eq!(shared, 2, "a bottom segment both lie on, kept by each");
        assert_eq!(outline(&two, &mut segments[..5]), 5, "stops when full");
    }

    /// The phase gains 0.8 a second and drops by 1 once it reaches 1.
    #[test]
    fn the_phase_marches_and_wraps() {
        assert!((phase(0.0, 1000) - 0.8).abs() < 1.0e-6);
        assert!((phase(0.9, 250) - 0.1).abs() < 1.0e-6);
        assert_eq!(phase(0.5, 0), 0.5);
    }

    /// A 10-second first step (a slow load) leaves the phase above 1, as the original's single
    /// subtraction does, and 16 ms steps bring it back below 1 by 1 a frame without a panic.
    #[test]
    fn a_long_first_frame_unwinds_one_a_frame() {
        let mut marching = phase(0.0, 10_000);
        assert!(marching > 7.0, "7.2 after ten seconds: {marching}");
        let mut frames = 0u32;
        while marching >= 1.0 {
            marching = phase(marching, 16);
            frames += 1;
            assert!(frames <= 8, "about 7 frames to come back: {marching}");
        }
        assert!(frames >= 6, "one off a frame, less 16 ms of gain: {frames}");
    }

    /// A segment on a flat 32 × 32 map seen from above draws its pixels in the texture's
    /// colours of column 0, the rows the marching phase reaches, over a grey ground, leaving the
    /// depth as it was; a segment off the drawn window draws nothing.
    #[test]
    fn a_segment_takes_the_texture_along_it() {
        let (tiles, vertices, visibility) = counts(64, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(32, 32, 1, 0, storage).unwrap();
        let texels = [0x00ff_0000u32, 0x00ff_0000, 0x0000_00ff, 0x0000_00ff, 0, 0, 0, 0];
        let texture = Texture { width: 2, height: 4, texels: &texels, levels: &[] };
        let camera = Camera::top_down((16.0, 16.0, 0.0), 1.0);
        let run = |segments: &[Segment]| -> (u32, Vec<u32>, Vec<f32>) {
            let (mut colour, mut depth) = (vec![0x0040_4040u32; 64 * 48], vec![0.5f32; 64 * 48]);
            let mut target = Target::new(64, 48, &mut colour, &mut depth);
            let mut points = vec![Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 256];
            let (drawn, _) = crate::testing::draw(&mut target, |list| {
                draw(&map, segments, (&camera, 0.0), &texture, list, &mut points)
            });
            (drawn, colour, depth)
        };
        let (drawn, colour, depth) = run(&[[(14, 16), (18, 16)]]);
        assert_eq!(drawn, 1);
        assert!(colour.contains(&0x00ff_0000), "the first rows' red");
        assert!(colour.contains(&0x0000_00ff), "then blue");
        assert!(colour.contains(&0x0040_4040), "the ground around it");
        assert!(depth.iter().all(|d| *d == 0.5), "no depth written");
        let (drawn, colour, _) = run(&[[(200, 16), (201, 16)]]);
        assert_eq!(drawn, 0, "off the window");
        assert!(colour.iter().all(|c| *c == 0x0040_4040));
    }
}
