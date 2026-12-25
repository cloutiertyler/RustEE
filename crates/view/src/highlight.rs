//! Ground highlights (`notes/rendering.md` 10.2 step 3): tiles of the terrain covered by one
//! flat colour, blended over the ground the way `EEROTerrain::Render` (00508390) draws them
//! through the display plug-in's `DrawTerrainHighlight` (`DX7HRTnLDisplay.dll` 100061ca).
//!
//! The rectangle comes from the current form's brush group (`EEUIFScenarioEditor + 0x244`, an
//! `EEUIFSEBrushGroup`): four floats, top `y`, left `x`, right `x` and bottom `y`, shown while
//! its byte `+0x2c` is set. The render floors each (`fistp` and a step down when the integer is
//! above the float) and the plug-in walks the tile rows from the bottom to the top and, in each,
//! the columns from the left to the right, all four bounds included. A tile is drawn when its
//! four grid points lie in the terrain's drawn window (the plug-in tests the window's rows and
//! their visible spans, and a flag for each corner) **[likely: the port's window is the drawn
//! window]**, as two triangles of six vertices, `(x, y)`, `(x, y + 1)`, `(x + 1, y)` and
//! `(x, y + 1)`, `(x + 1, y + 1)`, `(x + 1, y)`, at the terrain mesh's own camera-space
//! positions, so on the ground as drawn, the shallows' drop included. Every vertex has no
//! normal, no texture coordinates and one colour: `a r g b`, each channel the float times 255
//! rounded to the nearest (`fistp`, ties to even), alpha in the top byte.
//!
//! The state: no texture (`SetTexture(0)`), blended by alpha (4, 5), the depth neither tested
//! nor written (`SetZBuffer(0)`), counter-clockwise faces culled (`SetCulling(2)`), the fog off
//! (the sky's setting), and lighting on with the sky's or the clouds' ambient and no light,
//! the colour taken from the vertices (`SetShadingColorSource(1)` at the pass's start). With no
//! light the lit colour is the vertex colour times that ambient, which is white for the sky
//! (`SetLightingPresetWhite` 0050496b, white times the brightness 1) and at least white for the
//! clouds (`view::clouds`), so the colour drawn is the vertex's own **[sure]**.
//!
//! The editor sets it (the brush's square, `EEUIFSEBrushGroup::SetHighlight` 0059051e, in the
//! elevation and terrain tabs, whose table entries at `008adfde` flag it, and the area a trigger
//! picks, `SetAreaHighlightRectangle_0056dfe4`) in white (`DAT_00912c48`, the static initializer
//! 00506eaa) at alpha one half (`0082c3bc`). The map keeps a second list of rectangles with
//! their own colours and alphas (`DAT_009183bc + 8`, 0x24 bytes each, dropped when their alpha
//! is 0), drawn the same way **[gap: what fills it is not found]**.

use crate::scene::{Camera, WINDOW};
use render::command::List;
use render::raster::{Blend, Compare, Cull, Depth, Source, State, Vertex};
use rts_engine::map::Map;

/// The highlight's colour (`DAT_00912c48`, white) and alpha (`0082c3bc`, one half).
pub const COLOUR: [f32; 3] = [1.0, 1.0, 1.0];
pub const ALPHA: f32 = 0.5;

/// The tiles a highlight covers, both bounds of each range included, and its colour as the
/// plug-in packs it (`0xAARRGGBB`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub columns: (i32, i32),
    pub rows: (i32, i32),
    pub argb: u32,
}

/// Tiles a draw batches, as the plug-in locks its vertex buffer for at most 0x197 of them.
pub const BATCH_TILES_MAX: usize = 0x197;
/// The vertices of a highlighted tile: two triangles, not shared.
pub const TILE_VERTICES: usize = 6;

/// `value` rounded to the nearest integer, ties to the even one, as the x87's `fistp` rounds in
/// its default mode.
fn round_even(value: f32) -> i32 {
    assert!(value.is_finite() && value.abs() < 1.0e9, "a value in range");
    let below = floor_of(value);
    let fraction = value - below;
    #[allow(clippy::cast_possible_truncation, reason = "in range, asserted")]
    let below_integer = below as i32;
    let rounded = if fraction > 0.5 || (fraction == 0.5 && below_integer % 2 != 0) {
        below_integer + 1
    } else {
        below_integer
    };
    assert!((rounded as f32 - value).abs() <= 0.5, "the nearest");
    rounded
}

/// The greatest whole number at most `value`, as the render's `fistp` and step down make it.
fn floor_of(value: f32) -> f32 {
    assert!(value.is_finite() && value.abs() < 1.0e9, "a value in range");
    #[allow(clippy::cast_possible_truncation, reason = "in range, asserted")]
    let truncated = value as i32;
    #[allow(clippy::cast_precision_loss, reason = "in range")]
    let whole = truncated as f32;
    let floor = if whole > value { whole - 1.0 } else { whole };
    assert!(floor <= value && value - floor < 1.0, "the floor");
    floor
}

/// The vertex colour the plug-in packs from `colour` and `alpha`: each times 255, rounded to
/// the nearest, alpha in the top byte (`DrawTerrainHighlight` 100061ca).
pub fn argb(colour: [f32; 3], alpha: f32) -> u32 {
    let channel = |value: f32| {
        let rounded = round_even(value * 255.0);
        assert!((0..=255).contains(&rounded), "a channel in range: {value}");
        u32::try_from(rounded).expect("a channel in range")
    };
    let packed = (channel(alpha) << 24)
        | (channel(colour[0]) << 16)
        | (channel(colour[1]) << 8)
        | channel(colour[2]);
    assert_eq!(packed >> 24, channel(alpha), "alpha on top");
    packed
}

/// The brush group's rectangle around the ground point `(x, y)` for a brush of radius
/// `radius` (`EEUIFSEBrushGroup::SetHighlight` 0059051e), as top `y`, left `x`, right `x` and
/// bottom `y`: each bound truncated toward zero (`_ftol`). Centred, `x ± r`; for the terrain
/// brush (`centred` false: the terrain tab paints terrain rather than mountains, its paint-type
/// button 0xca unchecked, `EEUIFSETerrain::UpdateMouse` 0059c905) the point is moved half a tile
/// on (`00824ad0`) and the low bounds a tile further (`008254dc`), `x + ½ − r − 1` to
/// `x + ½ + r`: the tiles around the grid points the brush paints.
pub fn brush(point: (f32, f32), radius: u32, centred: bool) -> [f32; 4] {
    assert!(radius <= 64, "a brush of the editor's");
    #[allow(clippy::cast_precision_loss, reason = "a small radius")]
    let r = radius as f32;
    let (x, y) = if centred { point } else { (point.0 + 0.5, point.1 + 0.5) };
    let step = if centred { 0.0 } else { 1.0 };
    let truncated = |value: f32| {
        assert!(value.is_finite() && value.abs() < 1.0e9, "a bound in range");
        #[allow(clippy::cast_possible_truncation, reason = "in range, asserted")]
        let whole = value as i32;
        #[allow(clippy::cast_precision_loss, reason = "in range")]
        let bound = whole as f32;
        bound
    };
    let rectangle =
        [truncated(y + r), truncated(x - r - step), truncated(x + r), truncated(y - r - step)];
    assert!(rectangle[1] <= rectangle[2] && rectangle[3] <= rectangle[0], "not inverted");
    rectangle
}

/// The highlight of the rectangle `[top, left, right, bottom]` in `colour` at `alpha`: each
/// bound floored as `EEROTerrain::Render` floors them.
pub fn of_rectangle(rectangle: [f32; 4], colour: [f32; 3], alpha: f32) -> Highlight {
    #[allow(clippy::cast_possible_truncation, reason = "floored values in range")]
    let floor = |value: f32| floor_of(value) as i32;
    let highlight = Highlight {
        columns: (floor(rectangle[1]), floor(rectangle[2])),
        rows: (floor(rectangle[3]), floor(rectangle[0])),
        argb: argb(colour, alpha),
    };
    assert!(highlight.columns.0 <= highlight.columns.1 + 1, "a rectangle, maybe empty");
    assert!(highlight.rows.0 <= highlight.rows.1 + 1, "a rectangle, maybe empty");
    highlight
}

/// How a highlight draws: blended by alpha, the depth off, counter-clockwise faces culled, the
/// vertices' colour and alpha alone, no fog and no lighting (the lit colour is the vertex's,
/// above).
pub fn state() -> State {
    let state = State {
        blend: Blend::Alpha,
        depth: Depth::Off,
        compare: Compare::LessEqual,
        alpha_above: None,
        cull: Cull::CounterClockwise,
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        fog: None,
        lighting: None,
        ..State::USUAL
    };
    assert_eq!(state.depth, Depth::Off, "SetZBuffer(0)");
    assert!(state.fog.is_none(), "the sky's fog setting, off");
    state
}

/// The six corners of tile `(x, y)` in the plug-in's order, on the drawn ground.
fn tile_vertices(map: &Map<'_>, (x, y): (u32, u32), wave: f32, argb: u32) -> [Vertex; 6] {
    let at = |px: u32, py: u32| {
        #[allow(clippy::cast_precision_loss, reason = "small map positions")]
        let position = [px as f32, py as f32, crate::scene::shore(map, (px, py), wave)];
        Vertex { position, normal: [0.0; 3], colour: argb, uv: [0.0; 2] }
    };
    let corners =
        [at(x, y), at(x, y + 1), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1), at(x + 1, y)];
    assert!(corners.iter().all(|v| v.colour == argb), "one colour");
    corners
}

/// Records `highlights` over the ground of `map` seen from `camera` into `list`, the shallows
/// at wave phase `wave`, through `vertices` and `indices` (room for at least a tile). Returns
/// the tiles drawn.
pub fn draw(
    map: &Map<'_>,
    highlights: &[Highlight],
    (camera, wave): (&Camera, f32),
    list: &mut List<'_, '_, '_>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let room = (vertices.len() / TILE_VERTICES).min(indices.len() / TILE_VERTICES);
    let room = room.min(BATCH_TILES_MAX);
    assert!(room >= 1, "room for a tile");
    if highlights.is_empty() {
        return 0;
    }
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let (x0, y0, x1, y1) = crate::scene::window(map, camera);
    let state = state();
    let (mut count, mut drawn) = (0usize, 0u32);
    let flush =
        |count: &mut usize, list: &mut List<'_, '_, '_>, vertices: &[Vertex], indices: &[u16]| {
            if *count > 0 {
                let (v, i) = (&vertices[..*count * 6], &indices[..*count * 6]);
                list.draw_triangles(&state, &transform, v, i, None);
            }
            *count = 0;
        };
    // Only the tiles whose four grid points lie in the drawn window (`x1`, `y1` exclusive), in
    // the plug-in's order: rows from the bottom up, each from the left.
    let (last_x, last_y) = (i64::from(x1) - 2, i64::from(y1) - 2);
    for highlight in highlights {
        let rows = i64::from(highlight.rows.0).max(i64::from(y0))
            ..=i64::from(highlight.rows.1).min(last_y);
        let columns = i64::from(highlight.columns.0).max(i64::from(x0))
            ..=i64::from(highlight.columns.1).min(last_x);
        assert!(rows.clone().count() <= WINDOW as usize, "rows of the window at most");
        for row in rows {
            for column in columns.clone() {
                let (Ok(x), Ok(y)) = (u32::try_from(column), u32::try_from(row)) else { continue };
                assert!(x + 1 < x1 && y + 1 < y1, "the tile's corners in the window");
                if count == room {
                    flush(&mut count, list, vertices, indices);
                }
                let corners = tile_vertices(map, (x, y), wave, highlight.argb);
                vertices[count * 6..count * 6 + 6].copy_from_slice(&corners);
                let base = u16::try_from(count * 6).expect("a batch fits u16 indices");
                for (k, index) in indices[count * 6..count * 6 + 6].iter_mut().enumerate() {
                    *index = base + u16::try_from(k).expect("six");
                }
                count += 1;
                drawn += 1;
            }
        }
    }
    flush(&mut count, list, vertices, indices);
    assert!(drawn <= WINDOW * WINDOW * u32::try_from(highlights.len()).unwrap_or(u32::MAX));
    drawn
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{ALPHA, COLOUR, Highlight, argb, brush, draw, of_rectangle};
    use crate::scene::Camera;
    use render::raster::{Target, Vertex};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;
    use std::vec::Vec;

    /// The editor's white at one half packs as the plug-in packs it: 127.5 rounds to the even
    /// 128 (`fistp`), the channels to 255; and other colours round to the nearest.
    #[test]
    fn the_colour_packs_as_the_plug_in_packs_it() {
        assert_eq!(argb(COLOUR, ALPHA), 0x80ff_ffff);
        assert_eq!(argb([0.0, 0.5, 1.0], 1.0), 0xff00_80ff, "127.5 to 128, the even");
        assert_eq!(argb([0.0015, 0.006, 0.25], 0.0), 0x0000_0240, "0.38 to 0, 1.53 to 2");
    }

    /// `SetHighlight` truncates each bound toward zero: the centred brush covers `x ± r`, the
    /// terrain brush moves the point half a tile on and its low bounds a tile further; near the
    /// map's edge the low bound truncates up to −1, not down to −2. The render floors them.
    #[test]
    fn the_brush_sets_its_rectangle_as_set_highlight_does() {
        assert_eq!(brush((10.7, 4.2), 2, true), [6.0, 8.0, 12.0, 2.0]);
        assert_eq!(brush((10.7, 4.2), 2, false), [6.0, 8.0, 13.0, 1.0]);
        assert_eq!(brush((10.0, 4.0), 3, false), [7.0, 6.0, 13.0, 0.0], "2r + 2 tiles");
        assert_eq!(brush((0.3, 0.3), 2, true), [2.0, -1.0, 2.0, -1.0]);
        let highlight = of_rectangle([2.5, -0.5, 3.0, -1.0], COLOUR, ALPHA);
        assert_eq!(highlight.columns, (-1, 3), "floored");
        assert_eq!(highlight.rows, (-1, 2), "floored");
    }

    /// Draws `highlights` over a flat 32 × 32 (side 64) map, cleared to dark grey, from
    /// `camera` into 64 × 48 pixels: the tiles drawn, the colours and the depths.
    fn highlighted(highlights: &[Highlight], camera: &Camera) -> (u32, Vec<u32>, Vec<f32>) {
        let (tiles, vertices, visibility) = counts(64, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(32, 32, 1, 0, storage).unwrap();
        let (mut colour, mut depth) = (vec![0u32; 64 * 48], vec![1.0f32; 64 * 48]);
        let mut target = Target::new(64, 48, &mut colour, &mut depth);
        let (mut vertices, mut indices) = (vec![Vertex::default(); 60], vec![0u16; 60]);
        let (drawn, _) = crate::testing::draw(&mut target, |list| {
            list.clear(0x0040_4040, 0.5);
            draw(&map, highlights, (camera, 0.0), list, (&mut vertices, &mut indices))
        });
        (drawn, colour, depth)
    }

    /// A 3 × 3 brush's highlight covers nine tiles, drawn in batches of the scratch's ten,
    /// white at one half over the grey ground (0x40 to 0xa0), from above and in perspective
    /// alike (the counter-clockwise faces culled are not the ground's), without touching the
    /// depth; tiles off the drawn window are skipped, and nothing is drawn without highlights.
    #[test]
    fn a_highlight_lies_white_and_half_clear_on_the_ground() {
        let square = of_rectangle(brush((16.5, 16.5), 1, true), COLOUR, ALPHA);
        assert_eq!((square.columns, square.rows), ((15, 17), (15, 17)));
        let wide = of_rectangle([20.0, 10.0, 22.0, 18.0], COLOUR, ALPHA);
        for camera in
            [Camera::top_down((16.0, 16.0, 0.0), 1.0), Camera::perspective((16.0, 16.0), 0.0, 1.0)]
        {
            let (drawn, colour, depth) = highlighted(&[square], &camera);
            assert_eq!(drawn, 9, "nine tiles");
            assert!(colour.contains(&0x00a0_a0a0), "white at 128 over 0x40 grey: 0xa0");
            assert!(colour.contains(&0x0040_4040), "the ground around it");
            assert!(depth.iter().all(|d| *d == 0.5), "the depth untouched");
            let (drawn, _, _) = highlighted(&[square, wide], &camera);
            assert_eq!(drawn, 9 + 39, "both, thirteen columns by three rows");
        }
        let far = Highlight { columns: (-40, -30), rows: (500, 600), argb: 0x80ff_ffff };
        let (drawn, colour, _) = highlighted(&[far], &Camera::top_down((16.0, 16.0, 0.0), 1.0));
        assert_eq!(drawn, 0, "off the window");
        assert!(colour.iter().all(|c| *c == 0x0040_4040), "nothing drawn");
        assert_eq!(highlighted(&[], &Camera::top_down((16.0, 16.0, 0.0), 1.0)).0, 0);
    }
}
