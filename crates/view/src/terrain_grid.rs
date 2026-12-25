//! The scenario editor's terrain grid: red lines along the tile edges, over the ground and
//! under the units (`notes/rendering.md` 10.2 step 4).
//!
//! T in the editor (`EEUIFScenarioEditor::UpdateKeyboard` 0058f997, DirectInput key 0x14)
//! steps the number the terrain pass keeps (005089c2, `EEROTerrain +4`) up through 0 to 15 and
//! round, or down with Shift held, and the pass draws the grid whenever it is not 0
//! (`EEROTerrain::Render` 00508390): so the first press shows the grid, and fifteen more, or
//! one with Shift, hide it. The numbers from 1 to 15 all look the same.
//!
//! The draw (`DrawTerrainGrid`, `DX7HRDisplay.dll` 10005d04): for every vertex of the mesh's
//! window that is drawn with its next one along each axis, a line to each of the two, opaque
//! red (0xffff0000), no texture, at the mesh's own positions. The state is the one the area
//! effect's outline draws in (`area_lines::state`): the depth range [0, 0], tested and not
//! written.

use crate::area_lines::{end_of, state};
use crate::scene::Camera;
use render::command::List;
use render::raster::Point2;
use rts_engine::map::Map;

/// The numbers T steps through (005089c2).
pub const STEPS: u32 = 16;
/// The lines' colour as the plug-in writes it in each vertex.
const RED: u32 = 0xffff_0000;
/// The points two lines take.
const VERTEX_POINTS: usize = 4;

/// The number after `step` (005089c2): the next, or the one before when `backward`, round the
/// sixteen.
pub fn stepped(step: u32, backward: bool) -> u32 {
    assert!(step < STEPS, "one of the sixteen");
    let next = if backward { step + STEPS - 1 } else { step + 1 } % STEPS;
    assert!(next != step, "always moves");
    next
}

/// Records the grid over the ground of `map` seen from `camera`, the shallows at wave phase
/// `wave`, into `list` through `points`. Returns the lines drawn. A line with an end behind
/// the camera is not drawn **[port: Direct3D clips it]**.
pub fn draw(
    map: &Map<'_>,
    (camera, wave): (&Camera, f32),
    list: &mut List<'_, '_, '_>,
    points: &mut [Point2],
) -> u32 {
    assert!(points.len() >= VERTEX_POINTS, "room for a vertex's two lines");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let matrix = transform.projection.then_after(&transform.world_view);
    #[allow(clippy::cast_precision_loss, reason = "small targets")]
    let size = (viewport.width as f32, viewport.height as f32);
    let (x0, y0, x1, y1) = crate::scene::window(map, camera);
    let state = state();
    let at = |x: u32, y: u32| {
        #[allow(clippy::cast_precision_loss, reason = "small map positions")]
        let point = [x as f32, y as f32, crate::scene::shore(map, (x, y), wave)];
        let end = end_of(&matrix, point, size)?;
        // The depth range puts every point at the front, whatever its depth.
        Some(Point2 { x: end[0], y: end[1], z: 0.5, colour: RED })
    };
    let (mut count, mut drawn) = (0usize, 0u32);
    for x in x0..x1.saturating_sub(1) {
        for y in y0..y1.saturating_sub(1) {
            if count + VERTEX_POINTS > points.len() {
                list.draw_points(&state, &points[..count], true);
                count = 0;
            }
            let Some(here) = at(x, y) else { continue };
            for next in [at(x, y + 1), at(x + 1, y)].into_iter().flatten() {
                points[count] = here;
                points[count + 1] = next;
                count += 2;
                drawn += 1;
            }
        }
    }
    if count > 0 {
        list.draw_points(&state, &points[..count], true);
    }
    assert!(count % 2 == 0, "two points a line");
    assert!(drawn <= 2 * crate::scene::WINDOW * crate::scene::WINDOW, "two lines a vertex");
    drawn
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{draw, stepped};
    use crate::scene::Camera;
    use render::raster::{Point2, Target};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;

    /// T goes up through 0 to 15 and round, Shift+T down, as 005089c2 steps the number.
    #[test]
    fn the_key_steps_through_sixteen() {
        assert_eq!((stepped(0, false), stepped(15, false)), (1, 0));
        assert_eq!((stepped(0, true), stepped(1, true)), (15, 0));
        assert_eq!((0..16).fold(0, |step, _| stepped(step, false)), 0, "round in sixteen");
    }

    /// Over a flat 32 by 32 map the grid is red lines with the ground left between them, in
    /// front of any depth and leaving it, the same whether the points fit at once or not.
    #[test]
    fn the_grid_rules_the_ground_in_red() {
        let (tiles, vertices, visibility) = counts(32, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(16, 16, 1, 0, storage).unwrap();
        let camera = Camera::top_down((16.0, 16.0, 0.0), 1.0);
        let run = |room: usize| {
            let (mut colour, mut depth) =
                (vec![0x0040_4040u32; 320 * 240], vec![0.5f32; 320 * 240]);
            let mut target = Target::new(320, 240, &mut colour, &mut depth);
            let mut points = vec![Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; room];
            let (drawn, _) = crate::testing::draw(&mut target, |list| {
                draw(&map, (&camera, 0.0), list, &mut points)
            });
            assert!(depth.iter().all(|d| *d == 0.5), "no depth written");
            (drawn, colour)
        };
        let (drawn, colour) = run(4096);
        assert_eq!(drawn, 2 * 32 * 32, "two lines for each tile's corner");
        let red = colour.iter().filter(|c| **c == 0x00ff_0000).count();
        let ground = colour.iter().filter(|c| **c == 0x0040_4040).count();
        assert!(red > 0 && ground > red, "lines on the ground: {red} red, {ground} ground");
        assert_eq!(red + ground, colour.len(), "nothing but red and the ground");
        assert!(run(6).1 == colour, "the same in small batches");
    }
}
