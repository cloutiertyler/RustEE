//! Picking a point on the ground under the cursor as the original does it
//! (`EEMap::PickTileUnderRay` 005189ac, `GETerrainMesh::Intersects` 1003be69 and
//! `DoesLineIntersectTile` 1003c71d of `Low-Level Engine.dll`; `notes/interface.md` 7.3.1).
//!
//! The ray is the line from where the cursor's view crosses the near plane to where it crosses
//! the far one (`EEMap::ScreenPointToWorldRay` 00512075): its direction is their difference, so
//! parameter 0 is the near point and 1 the far.
//!
//! - **The mesh pick** walks the tiles the ray's footprint crosses, from the tile holding its
//!   origin: after each tile it steps along x when the ray crosses that tile's far x edge
//!   (the edge on the side the ray goes) within the tile's rows (`GE3DLine::IntersectsIn2D`,
//!   parameter −0.00001 to 1.0001), else along y; it stops after the tile where the steps taken
//!   in x or in y pass the number of tiles between the origin's tile and the far point's. Each
//!   tile is two triangles split along the diagonal from `(x, y + 1)` to `(x + 1, y)` (which is
//!   not the diagonal `Map::height_at` interpolates along **[gap: read from the code in both,
//!   not yet reconciled]**): `(x, y)`, `(x, y + 1)`, `(x + 1, y)` and `(x, y + 1)`,
//!   `(x + 1, y + 1)`, `(x + 1, y)`. The ray meets a triangle's plane (`GE3DLine::Intersects`:
//!   none when parallel), and the point is inside when two barycentric-like shares computed from the
//!   triangle's corners are at least 0.99999 (the first) and within −0.00001 to 1.0001 (the second). The
//!   first tile that holds a hit ends the walk, and counts as a hit only when its parameter is
//!   at most 1.
//! - **The water plane** (`PickTileUnderRay`'s flag, which the right button's press sets): the
//!   ray's point at height 0, when its parameter is 0 to 1 and the tile there exists, is kept
//!   unless the mesh is hit nearer.
//!
//! **The tile** under the cursor (`tile`, `EEPointUnitOrTileXY` 0066322b): the pick's
//! (`EEMap::PickScreenTile` 00512344, whose `PickTileUnderRay_00518817` is the same pick giving
//! the tile's coordinates), else the one the ray enters the map by (`EEMap::TileAtScreenPoint`
//! 00511f4d): in the perspective view the mesh's closest tile to the line
//! (`game::closest_tile::closest_tile_along`), in the top-down view (`DAT_00919461`) the closest
//! to the line's point at height 0.
//!
//! Presentation only; the hit becomes the press's point and an order's.

use rts_engine::map::Map;
use rts_engine::scalar::round_ties_even;

/// The share limit of a triangle's first barycentric-like coordinate (`_DAT_100965f8`).
const SHARE_LEAST: f32 = f32::from_bits(0x3f7f_ff58);
/// The second's range (`_DAT_10096570`, `_DAT_1009656c`).
const EDGE_LEAST: f32 = f32::from_bits(0xb727_c5ac);
const EDGE_MOST: f32 = f32::from_bits(0x3f80_0347);

/// The whole tile at or below `value`, as the original takes a floor.
fn floor_whole(value: f32) -> i32 {
    let rounded = round_ties_even(value);
    #[allow(clippy::cast_precision_loss, reason = "a map coordinate")]
    let floor = if rounded as f32 > value { rounded - 1 } else { rounded };
    assert!(value - (floor as f32) < 1.0, "the floor");
    floor
}

/// A line: a point and a direction (`GE3DLine`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub origin: [f32; 3],
    pub direction: [f32; 3],
}

impl Line {
    /// The line from `near` to `far`.
    pub fn between(near: [f32; 3], far: [f32; 3]) -> Line {
        let direction = [far[0] - near[0], far[1] - near[1], far[2] - near[2]];
        assert!(direction.iter().all(|v| v.is_finite()), "a direction");
        Line { origin: near, direction }
    }

    /// The point at parameter `t` (`GE3DLine::GetPointAt`).
    pub fn at(&self, t: f32) -> [f32; 3] {
        core::array::from_fn(|i| self.origin[i] + self.direction[i] * t)
    }
}

/// The parameter at which the line meets the plane through `point` with `normal`
/// (`GE3DLine::Intersects`), none when it runs parallel.
fn meets_plane(line: &Line, point: [f32; 3], normal: [f32; 3]) -> Option<f32> {
    let along = line.direction[0] * normal[0]
        + line.direction[1] * normal[1]
        + line.direction[2] * normal[2];
    if along == 0.0 {
        return None;
    }
    let t = ((point[0] - line.origin[0]) * normal[0]
        + (point[1] - line.origin[1]) * normal[1]
        + (point[2] - line.origin[2]) * normal[2])
        / along;
    Some(t)
}

/// One of a tile's two triangles: the ray's parameter when it lands inside it
/// (`DoesLineIntersectTile`'s loop body), and whether it did. The parameter is the plane's
/// whenever the plane was met, as the original writes it.
fn triangle(line: &Line, [p0, p1, p2]: [[f32; 3]; 3]) -> (Option<f32>, bool) {
    let a = [p0[0] - p1[0], p0[1] - p1[1], p0[2] - p1[2]];
    let b = [p1[0] - p2[0], p1[1] - p2[1], p1[2] - p2[2]];
    let normal = [b[1] * a[2] - b[2] * a[1], b[2] * a[0] - b[0] * a[2], b[0] * a[1] - b[1] * a[0]];
    let Some(t) = meets_plane(line, p0, normal) else { return (None, false) };
    let at = line.at(t);
    let edge = [p2[0] - p1[0], p2[1] - p1[1]];
    let (dx, dy) = (at[0] - p0[0], at[1] - p0[1]);
    let denominator = edge[1] * dx - dy * edge[0];
    if denominator == 0.0 {
        let on_corner = at[0] == p0[0] && at[1] == p0[1] && at[2] == p0[2];
        return (Some(t), on_corner);
    }
    let inverse = 1.0 / denominator;
    let (f58, f54) = (p0[0] - p1[0], p0[1] - p1[1]);
    let u = (f54 * dx - dy * f58) * inverse;
    let share = (f54 * edge[0] - edge[1] * f58) * inverse;
    let inside = share >= SHARE_LEAST && (EDGE_LEAST..=EDGE_MOST).contains(&u);
    (Some(t), inside)
}

/// The parameter at which `line` meets tile `(x, y)`'s ground, if it does
/// (`DoesLineIntersectTile`): none for a tile off the grid.
fn meets_tile(map: &Map<'_>, line: &Line, (x, y): (i32, i32)) -> Option<f32> {
    let side = i64::from(map.side());
    if x < 0 || y < 0 || i64::from(x) >= side || i64::from(y) >= side {
        return None;
    }
    let (tx, ty) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    assert!(tx < map.side() && ty < map.side(), "a tile of the grid");
    let [h00, h10, h01, h11] = map.corners(tx, ty);
    #[allow(clippy::cast_precision_loss, reason = "a map coordinate")]
    let (fx, fy) = (x as f32, y as f32);
    let (fx1, fy1) = (fx + 1.0, fy + 1.0);
    let lower = [[fx, fy, h00], [fx, fy1, h01], [fx1, fy, h10]];
    let upper = [[fx, fy1, h01], [fx1, fy1, h11], [fx1, fy, h10]];
    for corners in [lower, upper] {
        let (t, inside) = triangle(line, corners);
        if inside {
            return t;
        }
    }
    None
}

/// The parameter of the first tile hit along `line` when it is at most 1
/// (`GETerrainMesh::Intersects`).
pub fn mesh_hit(map: &Map<'_>, line: &Line) -> Option<f32> {
    assert!(line.origin.iter().all(|v| v.is_finite()), "an origin");
    let (start_x, start_y) = (floor_whole(line.origin[0]), floor_whole(line.origin[1]));
    let end = line.at(1.0);
    let steps_x = (floor_whole(end[0]) - start_x).abs();
    let steps_y = (floor_whole(end[1]) - start_y).abs();
    let step_x: i32 = if line.direction[0] < 0.0 { -1 } else { 1 };
    let step_y: i32 = if line.direction[1] < 0.0 { -1 } else { 1 };
    let edge_offset: f32 = if line.direction[0] < 0.0 { 0.0 } else { 1.0 };
    let (mut x, mut y) = (start_x, start_y);
    // The walk is bounded by the steps the far point allows, and one more tile.
    let bound = steps_x.saturating_add(steps_y).saturating_add(2);
    for _ in 0..=bound {
        if let Some(t) = meets_tile(map, line, (x, y)) {
            return (t <= 1.0).then_some(t);
        }
        if steps_x < (x - start_x).abs() || steps_y < (y - start_y).abs() {
            return None;
        }
        // Where the ray crosses the tile's x edge on the side it goes, against the tile's rows.
        #[allow(clippy::cast_precision_loss, reason = "a map coordinate")]
        let (edge_x, row) = (x as f32 + edge_offset, y as f32);
        let across = if line.direction[0] == 0.0 {
            None
        } else {
            let (dx, dy) = (line.direction[0], line.direction[1]);
            Some(((line.origin[1] - row) * dx - dy * (line.origin[0] - edge_x)) * (1.0 / dx))
        };
        match across {
            Some(b) if (EDGE_LEAST..=EDGE_MOST).contains(&b) => x += step_x,
            _ => y += step_y,
        }
    }
    None
}

/// What a pick found: the point on the ground and the tile it lies on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub point: [f32; 3],
    pub tile: (u32, u32),
}

/// The tile of the map under `point`, if the map has one there.
fn tile_under(map: &Map<'_>, point: [f32; 3]) -> Option<(u32, u32)> {
    let (x, y) = (floor_whole(point[0]), floor_whole(point[1]));
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    map.tile(x, y).map(|_| (x, y))
}

/// The point the ray meets (`EEMap::PickTileUnderRay`): the water plane at height 0 when `water`
/// is set and the ray reaches it over a tile of the map, the mesh when it is nearer or the water
/// found nothing; none when the tile under the hit is not on the map.
pub fn pick(map: &Map<'_>, line: &Line, water: bool) -> Option<Pick> {
    let mut found: Option<Pick> = None;
    let mut water_at = None;
    if water && line.direction[2] != 0.0 {
        let t = (0.0 - line.origin[2]) / line.direction[2];
        if (0.0..=1.0).contains(&t) {
            let point = line.at(t);
            if let Some(tile) = tile_under(map, point) {
                found = Some(Pick { point, tile });
                water_at = Some(t);
            }
        }
    }
    if let Some(t) = mesh_hit(map, line) {
        if water_at.is_none_or(|w| t < w) {
            let point = line.at(t);
            found = tile_under(map, point).map(|tile| Pick { point, tile });
        }
    }
    assert!(found.is_none_or(|p| p.point.iter().all(|v| v.is_finite())), "a point");
    assert!(found.is_none_or(|p| map.tile(p.tile.0, p.tile.1).is_some()), "a tile of the map");
    found
}

/// The tile under the cursor's ray when it meets neither the mesh nor the water
/// (`EEMap::TileAtScreenPoint` 00511f4d); `top_down` for the top-down view. None when even the
/// closest tile lies off the grid, as the original's lookup then finds no tile.
pub fn tile_beside(map: &Map<'_>, line: &Line, top_down: bool) -> Option<(u32, u32)> {
    assert!(line.origin.iter().all(|v| v.is_finite()), "an origin");
    let (x, y) = if top_down {
        let level = if line.direction[2] == 0.0 {
            line.origin
        } else {
            line.at((0.0 - line.origin[2]) / line.direction[2])
        };
        game::closest_tile::closest_tile(map, (level[0], level[1]))
    } else {
        game::closest_tile::closest_tile_along(map, line.origin, line.direction)
    };
    let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok());
    let found = tile.filter(|&(x, y)| map.tile(x, y).is_some());
    assert!(found.is_none_or(|(x, y)| x < map.side() && y < map.side()), "a tile of the grid");
    found
}

/// The tile under the cursor's ray (`EEPointUnitOrTileXY` 0066322b): the pick's, else
/// [`tile_beside`]'s.
pub fn tile(map: &Map<'_>, line: &Line, (water, top_down): (bool, bool)) -> Option<(u32, u32)> {
    let picked = pick(map, line, water).map(|p| p.tile);
    let found = picked.or_else(|| tile_beside(map, line, top_down));
    assert!(picked.is_none() || found == picked, "the pick wins");
    assert!(found.is_none_or(|(x, y)| map.tile(x, y).is_some()), "a tile of the map");
    found
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rts_engine::map::{Storage, Tile, counts};
    use std::vec;

    /// Runs `check` on a flat map of two diamond sides of 8 (a grid of 16), heights 0.
    fn on_flat(check: impl FnOnce(&mut Map<'_>)) {
        let (tiles, vertices, visibility) = counts(16, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let mut map = Map::flat(8, 8, 1, 0, storage).unwrap();
        check(&mut map);
    }

    /// Checks `GETerrainMesh::Intersects`: a ray straight down onto flat ground at height 0
    /// meets it at the parameter that reaches 0, and the pick names the tile under the point.
    #[test]
    fn a_ray_down_meets_flat_ground_where_it_falls() {
        on_flat(|map| {
            let line = Line::between([8.25, 7.75, 10.0], [8.25, 7.75, -10.0]);
            let t = mesh_hit(map, &line).expect("a hit");
            assert!((t - 0.5).abs() < 1e-6, "{t}");
            let found = pick(map, &line, false).expect("a pick");
            assert_eq!(found.tile, (8, 7));
            assert!((found.point[0] - 8.25).abs() < 1e-5 && (found.point[1] - 7.75).abs() < 1e-5);
            assert!(found.point[2].abs() < 1e-5);
        });
    }

    /// Checks the walk along a slanted ray: from (6, 7.5) at height 4 toward (12, 7.5) at -4 it
    /// meets height 0 at x = 9, in tile 9.
    #[test]
    fn a_slanted_ray_walks_to_its_tile() {
        on_flat(|map| {
            let line = Line::between([6.0, 7.5, 4.0], [12.0, 7.5, -4.0]);
            let found = pick(map, &line, false).expect("a pick");
            assert_eq!(found.tile, (9, 7));
            assert!((found.point[0] - 9.0).abs() < 1e-4, "{:?}", found.point);
            let back = Line::between([12.0, 7.5, 4.0], [6.0, 7.5, -4.0]);
            let found = pick(map, &back, false).expect("a pick going the other way");
            assert!((found.point[0] - 9.0).abs() < 1e-4, "{:?}", found.point);
        });
    }

    /// Checks the limits: a ray that ends above the ground hits nothing (a hit past parameter 1
    /// does not count), and one over a point off the grid finds no tile.
    #[test]
    fn a_ray_short_of_the_ground_or_off_the_map_finds_nothing() {
        on_flat(|map| {
            assert_eq!(mesh_hit(map, &Line::between([8.5, 8.5, 10.0], [8.5, 8.5, 5.0])), None);
            let off = Line::between([40.5, 8.5, 10.0], [40.5, 8.5, -10.0]);
            assert_eq!(pick(map, &off, true), None);
        });
    }

    /// Checks `PickTileUnderRay`'s water plane: it answers a ray over the map with the point at
    /// height 0, and ground raised to 2 under the ray, met nearer, is kept instead.
    #[test]
    fn the_water_plane_gives_way_to_nearer_ground() {
        on_flat(|map| {
            let line = Line::between([8.5, 8.5, 10.0], [8.5, 8.5, -10.0]);
            let water = pick(map, &line, true).expect("water");
            assert!(water.point[2].abs() < 1e-5);
            assert_eq!(water.tile, (8, 8));
            map.set_heights((8, 8), (9, 9), 2.0);
            let ground = pick(map, &line, true).expect("ground");
            assert!((ground.point[2] - 2.0).abs() < 1e-4, "{:?}", ground.point);
        });
    }

    /// Checks `EEPointUnitOrTileXY`: a ray on the ground names the pick's tile whichever view;
    /// one that misses the map comes to the map's closest tile to its point at height 0
    /// (`TileAtScreenPoint` 00511f4d), in the top-down view and in the perspective one when it
    /// crosses no edge.
    #[test]
    fn a_ray_past_the_map_names_its_closest_tile() {
        on_flat(|map| {
            let down = Line::between([8.25, 7.75, 10.0], [8.25, 7.75, -10.0]);
            for view in [(true, true), (true, false), (false, false)] {
                assert_eq!(tile(map, &down, view), Some((8, 7)));
            }
            let off = Line::between([-3.0, -2.0, 10.0], [-3.5, -2.5, -10.0]);
            assert_eq!(pick(map, &off, true), None);
            let closest = game::closest_tile::closest_tile(map, (-3.25, -2.25));
            for top_down in [true, false] {
                let (x, y) = tile(map, &off, (true, top_down)).expect("a tile");
                assert_eq!((i64::from(x), i64::from(y)), closest);
            }
        });
    }
}
