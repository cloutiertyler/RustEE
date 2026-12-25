//! The tile of the map nearest a point off it (`GETerrainMesh::GetClosestTile`, `lle`
//! 1003bad6, the point's overload, which `RTSMap::TileAtPosition_005185ca` calls), read from
//! the code with its planes (`GETerrainMesh::InitializePlanes` 1003bcd1).
//!
//! The map's tiles form a diamond in the square grid, each row `y` a span from its first
//! column. Four vertical planes bound it, each a point and a normal (`GEVector::Normalize` of
//! a level vector) pointing inward:
//!
//! - `+0xc8c`: at (the last row's first column + 1, the row count), normal `(1, −1)`;
//! - `+0xca4`: at (row 0's first column + 1, 0), normal `(−1, 1)`;
//! - `+0xcbc`: at row 0's point, normal `(1, 1)`;
//! - `+0xcd4`: at the last row's point, normal `(−1, −1)`.
//!
//! A point on or below `+0xcbc` (`GE3DPlane::IsPointOnOrBelowPlane`: the dot of its offset
//! from the plane's point with the normal at or below 0) is carried along the normal onto the
//! plane (`GE3DLine::Intersects`, then `GetPointAt`) and nudged in by 0.001 (`DAT_10096568`)
//! along both axes, the normal's signs; else the same with `+0xcd4`. Then, from where it now
//! is, the same with `+0xc8c`, else `+0xca4`. The tile is the floor of each coordinate. The
//! line from a point along a unit normal meets the plane at the offset's dot over the
//! normal's square, so the arithmetic is the code's; the nudge keeps the floor away from the
//! last bit.
//!
//! The line's overload (1003b79e, `closest_tile_along`) is what `EEMap::TileAtScreenPoint`
//! (00511f4d) asks for the cursor's ray when the mesh pick found nothing: where the ray, from
//! its near end (0) to its far one (1), crosses the map's edge. Presentation only: no
//! simulation code calls it.

use crate::scalar::X87;
use rts_engine::map::Map;

/// The nudge inward after a projection (`DAT_10096568`, 0.001).
const NUDGE: f32 = f32::from_bits(0x3a83_126f);

/// One bounding plane: its point, and its unit normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plane {
    pub(crate) point: [f32; 2],
    pub(crate) normal: [f32; 2],
}

impl Plane {
    pub(crate) fn new(point: [f32; 2], toward: (f32, f32)) -> Plane {
        let normal = crate::turrets::normalized(toward.0, toward.1);
        assert!(normal.0 != 0.0 && normal.1 != 0.0, "a diagonal");
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        Plane { point, normal: [normal.0, normal.1] }
    }

    /// The dot of `p`'s offset from the plane's point with the normal, on the stack
    /// (`IsPointOnOrBelowPlane` 10025f0f, `GE3DLine::Intersects` 10025b07's numerator, with
    /// the plane's offset's sign): x, then y, then the level z's 0.
    fn offset(&self, p: [f32; 2]) -> X87 {
        let x = (X87::load(p[0]) - self.point[0]) * self.normal[0];
        let y = (X87::load(p[1]) - self.point[1]) * self.normal[1];
        let dot = (x + y) + X87::load(0.0) * 0.0;
        assert!(!dot.double().is_nan() || p.iter().any(|v| v.is_nan()), "a dot");
        assert!(self.normal[0].abs() <= 1.0, "a unit normal");
        dot
    }

    /// Whether `p` is on or below the plane (outside the map's side of it).
    pub(crate) fn below(&self, p: [f32; 2]) -> bool {
        let below = self.offset(p) <= 0.0;
        assert!(self.normal[1].abs() <= 1.0, "a unit normal");
        assert!(!below || !p[0].is_nan(), "NaN is never below");
        below
    }

    /// `p` carried along the normal onto the plane: `t` the plane's offset from `p` dotted
    /// with the normal over the normal's own square, which stays on the stack (`fdiv st, st(1)`
    /// at 10025b59: rounded first, it moves a corner's tile), stored once divided; then
    /// `normal · t + p`.
    fn project(&self, p: [f32; 2]) -> [f32; 2] {
        let [nx, ny] = self.normal;
        let square = (X87::load(nx) * nx + X87::load(ny) * ny) + X87::load(0.0) * 0.0;
        let x = (X87::load(self.point[0]) - p[0]) * nx;
        let y = (X87::load(self.point[1]) - p[1]) * ny;
        let t = (((x + y) + X87::load(0.0) * 0.0) / square).store();
        let projected = [(X87::load(nx) * t + p[0]).store(), (X87::load(ny) * t + p[1]).store()];
        assert!(square > 0.0, "a unit normal's square");
        assert!(!t.is_nan() || p.iter().any(|v| !v.is_finite()), "a parameter");
        projected
    }

    /// Where the line `origin + t * direction` crosses the plane (`GE3DLine::Intersects`
    /// 10025b07, then `GetPointAt`), none when it runs along it or `t` is outside 0 to 1.
    fn crossed(&self, origin: [f32; 3], direction: [f32; 3]) -> Option<[f32; 2]> {
        let [nx, ny] = self.normal;
        let along = X87::load(direction[0]) * nx + X87::load(direction[1]) * ny;
        if along == 0.0 {
            return None;
        }
        let x = (X87::load(self.point[0]) - origin[0]) * nx;
        let y = (X87::load(self.point[1]) - origin[1]) * ny;
        let t = ((x + y) / along).store();
        assert!(!t.is_nan() || origin.iter().any(|v| !v.is_finite()), "a parameter");
        let point = [0, 1].map(|i| (X87::load(direction[i]) * t + origin[i]).store());
        assert!(nx.abs() <= 1.0 && ny.abs() <= 1.0, "a unit normal");
        (0.0..=1.0).contains(&t).then_some(point)
    }

    /// `project`, then the nudge along each axis in the normal's sign.
    fn onto(&self, p: [f32; 2]) -> [f32; 2] {
        let [x, y] = self.project(p);
        let step = |value: f32, sign: f32| {
            let nudged =
                if sign > 0.0 { X87::load(value) + NUDGE } else { X87::load(value) - NUDGE };
            nudged.store()
        };
        let nudged = [step(x, self.normal[0]), step(y, self.normal[1])];
        assert!(nudged[0] >= x || self.normal[0] < 0.0 || x.is_nan(), "inward along x");
        assert!(nudged[1] >= y || self.normal[1] < 0.0 || y.is_nan(), "inward along y");
        nudged
    }
}

/// The first column of row `y` on the map.
fn row_start(map: &Map, y: u32) -> u32 {
    let side = map.side();
    let start = (0..side).find(|&x| map.tile(x, y).is_some()).unwrap_or(0);
    assert!(y < side, "a row of the grid");
    assert!(start < side, "a column of the grid");
    start
}

/// The four planes (`InitializePlanes` 1003bcd1): `+0xc8c`, `+0xca4`, `+0xcbc`, `+0xcd4`.
pub(crate) fn planes(map: &Map) -> [Plane; 4] {
    let rows = map.side();
    #[allow(clippy::cast_precision_loss, reason = "a map's columns")]
    let column = |y: u32| (X87::load(row_start(map, y) as f32) + 1.0).store();
    #[allow(clippy::cast_precision_loss, reason = "a map's rows")]
    let last = [column(rows - 1), rows as f32];
    let first = [column(0), 0.0];
    let planes = [
        Plane::new(last, (1.0, -1.0)),
        Plane::new(first, (-1.0, 1.0)),
        Plane::new(first, (1.0, 1.0)),
        Plane::new(last, (-1.0, -1.0)),
    ];
    assert!(rows >= 2, "a map of rows");
    assert!(planes[2].normal == [planes[2].normal[0]; 2], "the diagonal's two equal parts");
    planes
}

/// `GetClosestTile` of the point `(x, y)` (level): the floors of where it ends, which may
/// still lie off the grid for a point far enough away.
pub fn closest_tile(map: &Map, (x, y): (f32, f32)) -> (i64, i64) {
    let [top, bottom, low, high] = planes(map);
    let mut p = [x, y];
    if low.below(p) {
        p = low.onto(p);
    } else if high.below(p) {
        p = high.onto(p);
    }
    if top.below(p) {
        p = top.onto(p);
    } else if bottom.below(p) {
        p = bottom.onto(p);
    }
    let tile = (floor(p[0]), floor(p[1]));
    assert!(x.is_nan() || p[0].is_nan() || p[0].abs() > 1.0e15 || tile.0 as f32 <= p[0]);
    assert!(y.is_nan() || p[1].is_nan() || p[1].abs() > 1.0e15 || tile.1 as f32 <= p[1]);
    tile
}

/// The tile the line `origin + t * direction` enters the map's edge by (`GetClosestTile` of a
/// line, 1003b79e). The planes are tried in the code's order: `+0xcbc`, or when the line does
/// not cross it with `t` in 0 to 1, `+0xcd4`; whether the crossing's floor is a tile is kept.
/// Then `+0xc8c` is tried when it is not, and `+0xca4` only when the line misses `+0xc8c`. A
/// crossing on the map is the answer; otherwise the line's point at height 0, whatever its
/// parameter (a level line's origin), comes to its closest tile.
pub fn closest_tile_along(map: &Map, origin: [f32; 3], direction: [f32; 3]) -> (i64, i64) {
    assert!(origin.iter().chain(&direction).all(|v| v.is_finite()), "a line");
    let [top, bottom, low, high] = planes(map);
    let on_map = |p: [f32; 2]| {
        let tile = (u32::try_from(floor(p[0])).ok(), u32::try_from(floor(p[1])).ok());
        matches!(tile, (Some(x), Some(y)) if map.tile(x, y).is_some())
    };
    let side = low.crossed(origin, direction).or_else(|| high.crossed(origin, direction));
    let crossing = side.filter(|&p| on_map(p)).or_else(|| {
        let end = top.crossed(origin, direction).or_else(|| bottom.crossed(origin, direction));
        end.filter(|&p| on_map(p))
    });
    if let Some(p) = crossing {
        let tile = (floor(p[0]), floor(p[1]));
        assert!(tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
        return tile;
    }
    let level = if direction[2] == 0.0 {
        [origin[0], origin[1]]
    } else {
        let t = (X87::load(0.0) - origin[2]) / direction[2];
        [0, 1].map(|i| (X87::load(direction[i]) * t + origin[i]).store())
    };
    closest_tile(map, (level[0], level[1]))
}

/// The code's floor (`ROUND`, then one less when the value is below the rounded integer),
/// saturating far away.
pub(crate) fn floor(value: f32) -> i64 {
    #[allow(clippy::cast_possible_truncation, reason = "saturating")]
    let truncated = value as i64;
    #[allow(clippy::cast_precision_loss, reason = "compared as the code compares")]
    let floor = if value < truncated as f32 { truncated.saturating_sub(1) } else { truncated };
    assert!(!value.is_nan() || floor == 0, "NaN truncates to 0");
    assert!(floor <= truncated, "never above the truncation");
    floor
}

/// The tile of the map `at` names, `None` off the grid or in a corner of the grid outside the
/// map's diamond (`MapGetTile_004039ac`).
pub(crate) fn tile_of(map: &Map, at: (i64, i64)) -> Option<(u32, u32)> {
    let tile = u32::try_from(at.0).ok().zip(u32::try_from(at.1).ok())?;
    let found = map.tile(tile.0, tile.1).map(|_| tile);
    assert!(found.is_none_or(|(x, y)| x < map.side() && y < map.side()), "on the grid");
    found
}

/// A path request's end brought onto the map (`SnapPointToMapTile_004a668a`): kept when it is a
/// tile of the map, else the tile nearest its centre. `None` when even that lies off the map
/// (a point farther off than the map is wide).
pub(crate) fn snapped(map: &Map, at: (i64, i64)) -> Option<(u32, u32)> {
    if let Some(tile) = tile_of(map, at) {
        return Some(tile);
    }
    #[allow(clippy::cast_precision_loss, reason = "`fild` of the tile, stored single")]
    let centre = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
    let found = tile_of(map, closest_tile(map, centre));
    assert!(found.is_none_or(|(x, y)| (i64::from(x), i64::from(y)) != at), "another tile");
    found
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A diamond map's corners: a point beyond row 0's first column is carried diagonally
    /// onto the `x + y` edge and lands on a tile of the map, as is one far off past the top;
    /// a point on the map stays on its own tile.
    #[test]
    fn a_point_off_the_diamond_comes_to_its_edge() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(2);
        let map = world.map();
        let side = map.side();
        let start = row_start(map, 0);
        // On the map: its own tile.
        let (x, y) = (start as f32 + 0.5, 0.5);
        assert_eq!(closest_tile(map, (x, y)), (i64::from(start), 0));
        for point in [(-3.5f32, -2.5f32), (0.5, 0.5), (side as f32 + 5.5, side as f32 + 9.5)] {
            let (tx, ty) = closest_tile(map, point);
            let on = u32::try_from(tx).ok().zip(u32::try_from(ty).ok());
            assert!(on.is_some_and(|(a, b)| map.tile(a, b).is_some()), "{point:?} → {tx}, {ty}");
        }
    }

    /// Past the diamond's right corner a point is carried onto one edge and then the other, whose
    /// nudge brings it to the corner's row give or take a last bit: the eagle that leaves
    /// neoee-29-end's map of 116 rows stands on row 57 in NeoEE's own code, not 58.
    #[test]
    fn a_point_past_the_corner_takes_the_corner_s_own_row() {
        let mut fixture = crate::world::tests::Fixture::sized(58);
        let world = fixture.world(1);
        assert_eq!(closest_tile(world.map(), (125.506_59, 48.574_76)), (115, 57));
    }

    /// The nearest tile is always one the map has, for any point within ten of the map's widths
    /// (the cursor's rays end well inside that, so NeoEE's click never names a missing tile):
    /// asked for the point and for a ray falling to it, all round maps of several shapes.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "a point on a map's scale")]
    fn the_nearest_tile_is_a_tile_of_the_map() {
        for (a, b) in [(8u32, 8u32), (5, 9), (58, 58), (90, 40), (128, 128), (200, 200)] {
            let side = a + b;
            let (tiles, vertices, visibility) = rts_engine::map::counts(side, 1);
            let mut tiles = std::vec![rts_engine::map::Tile::default(); tiles as usize];
            let mut heights = std::vec![0.0f32; vertices as usize];
            let mut seen = std::vec![0u16; visibility as usize];
            let storage = rts_engine::map::Storage {
                tiles: &mut tiles,
                heights: &mut heights,
                visibility: &mut seen,
            };
            let map = Map::flat(a, b, 1, 0, storage).unwrap();
            let middle = side as f32 / 2.0;
            for turn in 0u16..720 {
                let (sine, cosine) = (f64::from(turn) * 0.008_737).sin_cos();
                for step in 0u16..100 {
                    let far = f64::from(step) * f64::from(step) * 0.001 * f64::from(side);
                    let x = (far * cosine) as f32 + middle;
                    let y = (far * sine) as f32 + middle;
                    let tile = closest_tile(&map, (x, y));
                    assert!(tile_of(&map, tile).is_some(), "{a} by {b}: ({x}, {y}) to {tile:?}");
                    let from = [middle, middle, 10.0];
                    let fall = [2.0 * (x - middle), 2.0 * (y - middle), -20.0];
                    let tile = closest_tile_along(&map, from, fall);
                    assert!(tile_of(&map, tile).is_some(), "{a} by {b}: a ray to {tile:?}");
                }
            }
        }
    }

    /// A path's end off the map is brought onto it (`SnapPointToMapTile_004a668a`): a corner of
    /// the grid outside the diamond and a tile before the grid each take an edge tile; a tile of
    /// the map keeps itself; and a unit asked to walk to the corner walks to that edge tile.
    #[test]
    fn a_path_goal_off_the_map_takes_its_nearest_tile() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(2);
        let start = row_start(world.map(), 0);
        assert!(start > 1 && tile_of(world.map(), (0, 0)).is_none(), "a corner of the grid");
        for at in [(0i64, 0i64), (-2, -1)] {
            let (x, y) = snapped(world.map(), at).expect("a tile of the map");
            assert!(world.map().tile(x, y).is_some());
            assert!(x + y <= start + 2, "({x}, {y}) lies by the edge x + y = {start}");
        }
        assert_eq!(snapped(world.map(), (i64::from(start), 0)), Some((start, 0)), "its own");
        let walker = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        assert!(world.request_path(index, (0, 0)), "a path");
        let unit = *world.unit(walker).unwrap();
        let last = unit.waypoints[usize::from(unit.waypoint_count) - 1];
        let end = (u32::from(last.0), u32::from(last.1));
        assert_eq!(Some(end), snapped(world.map(), (0, 0)), "to the edge");
    }

    /// The line's overload (1003b79e) on a 12-tile diamond. A ray that comes in over the
    /// `x + y` edge (`+0xcbc`) and stays above the ground ends on the edge's tile; one wholly
    /// outside, descending past height 0, comes to the closest tile of its point at height 0;
    /// a level one to its origin's closest tile.
    #[test]
    fn a_line_enters_by_the_edge_it_crosses() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(2);
        let map = world.map();
        let middle = map.side() as f32 / 2.0;
        // Along the diagonal from outside to the middle, high above the ground.
        let (near, reach) = ([-4.0f32, -4.0, 50.0], [middle + 4.0, middle + 4.0, -10.0]);
        let (x, y) = closest_tile_along(map, near, reach);
        let on = map.tile(u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
        assert!(on.is_some(), "({x}, {y}) is on the map");
        let edge = x + y;
        let first = i64::from(row_start(map, 0));
        assert!((first..=first + 2).contains(&edge), "({x}, {y}) lies on the edge x + y = {first}");
        // Outside, going away: height 0 at t = 0.5, (-5, -6).
        let away = closest_tile_along(map, [-4.0, -4.0, 10.0], [-2.0, -4.0, -20.0]);
        assert_eq!(away, closest_tile(map, (-5.0, -6.0)));
        // Outside, level and going away: its origin's.
        let level = closest_tile_along(map, [-4.0, -3.0, 10.0], [-1.0, -1.0, 0.0]);
        assert_eq!(level, closest_tile(map, (-4.0, -3.0)));
        // The height-0 point counts behind the origin too: a ray to the sky.
        let sky = closest_tile_along(map, [middle, middle, 10.0], [0.0, 0.1, 10.0]);
        assert_eq!(sky, closest_tile(map, (middle, middle - 0.1)));
    }

    /// The projection is the code's: (3.5, −0.5), a whole unit below the plane x + y = 4, is
    /// carried half a unit along each axis onto it, then nudged in; a point on the plane is
    /// below it too (on or below), one beyond is not.
    #[test]
    fn the_projection_lands_half_a_tile_along_the_normal() {
        let plane = Plane::new([4.0, 0.0], (1.0, 1.0));
        let projected = plane.project([3.5, -0.5]);
        assert!((projected[0] - 4.0).abs() < 1.0e-6 && projected[1].abs() < 1.0e-6);
        let nudged = plane.onto([3.5, -0.5]);
        assert!(nudged[0] > 4.0 && nudged[1] > 0.0, "nudged inward: {nudged:?}");
        assert!(plane.below([3.5, 0.5]) && !plane.below([4.5, 0.5]));
    }

    /// The code's floor (`ROUND`, then one less below the rounded integer): negatives round
    /// away from zero, whole numbers stay, NaN is 0, and a point far away saturates rather than
    /// wrapping, on either side.
    #[test]
    fn the_floor_is_the_codes_floor() {
        for (value, floor_of) in [
            (0.0f32, 0i64),
            (-0.0, 0),
            (0.999, 0),
            (1.0, 1),
            (-0.001, -1),
            (-1.0, -1),
            (-1.5, -2),
            (2.5, 2),
            (f32::NAN, 0),
        ] {
            assert_eq!(floor(value), floor_of, "{value}");
        }
        assert_eq!(floor(1.0e30), i64::MAX, "saturates high");
        assert_eq!(floor(f32::INFINITY), i64::MAX, "infinity saturates high");
        assert!(floor(-1.0e30) <= i64::MIN + 1, "saturates low");
        assert!(floor(f32::NEG_INFINITY) <= i64::MIN + 1, "negative infinity saturates low");
    }

    /// A point that lies on the map is its own tile, and a point off it, wherever it is within
    /// a map's width of the grid, comes to a tile of the map; the tile found is its own
    /// closest tile again from its centre. Seeded points over a 12-tile diamond.
    #[test]
    fn closest_tiles_lie_on_the_map_and_are_fixed_points() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(2);
        let map = world.map();
        let side = map.side() as f32;
        let mut rng = crate::seeded::Seeded::new(0x06c0_5e57);
        let (mut on, mut off) = (0u32, 0u32);
        for _ in 0..400 {
            let point = (rng.float(-side, 2.0 * side), rng.float(-side, 2.0 * side));
            let found = closest_tile(map, point);
            let tile = (u32::try_from(found.0).unwrap(), u32::try_from(found.1).unwrap());
            assert!(map.tile(tile.0, tile.1).is_some(), "{point:?} comes to {found:?}");
            let own = (floor(point.0), floor(point.1));
            let own_on = u32::try_from(own.0).ok().zip(u32::try_from(own.1).ok());
            if own_on.is_some_and(|(x, y)| map.tile(x, y).is_some()) {
                assert_eq!(found, own, "{point:?} is on the map");
                on += 1;
            } else {
                off += 1;
            }
            let centre = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
            assert_eq!(closest_tile(map, centre), found, "{found:?} is its own closest");
        }
        assert!(on > 20 && off > 20, "both kinds drawn: {on} on, {off} off");
    }

    /// Points mirrored through the diamond's centre come to tiles mirrored through it: the
    /// four planes are symmetric about the centre, so the nudge and the floors are too, for a
    /// point off every tile boundary.
    #[test]
    fn the_planes_treat_opposite_sides_alike() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(2);
        let map = world.map();
        let side = map.side() as f32;
        let mut rng = crate::seeded::Seeded::new(41);
        for _ in 0..200 {
            // A sixteenth plus a thirty-second: never on a tile boundary, nor on a diagonal.
            let (x, y) = (rng.float(-6.0, 18.0) + 0.03125, rng.float(-6.0, 18.0) + 0.03125);
            let (a, b) = (closest_tile(map, (x, y)), closest_tile(map, (side - x, side - y)));
            let lopsided = (a.0 + b.0 - (i64::from(map.side()) - 1)).abs()
                + (a.1 + b.1 - (i64::from(map.side()) - 1)).abs();
            assert!(lopsided <= 2, "({x}, {y}) {a:?} against {b:?}");
        }
    }
}
