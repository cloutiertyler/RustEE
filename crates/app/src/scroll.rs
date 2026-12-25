//! The scroll's move of the point looked at, held inside the map's edge planes
//! (`EECameraControl::Scroll` 0051e2e6, `view::scroll_limits`; `notes/camera_input.md` 1): the
//! keys, the edges of the screen and the grab all move the camera through here.

use rts_engine::map::Map;
use view::scene::{Camera, Lens};
use view::scroll_limits::{Edge, Scroll, edges, scrolled};

/// What holds a scroll: the map's grid side, and the map itself for its edge planes and its
/// ground.
#[derive(Clone, Copy)]
pub struct Limits<'m, 'a> {
    pub side: f32,
    pub map: Option<&'m Map<'a>>,
}

impl Limits<'_, '_> {
    /// Limits of a `side`-wide grid with no map behind them (tests, a map not yet read).
    #[cfg(test)]
    pub fn square(side: f32) -> Limits<'static, 'static> {
        assert!(side > 0.0, "a grid with a side");
        Limits { side, map: None }
    }

    /// The map's four edge planes (`GETerrainMesh::InitializePlanes`).
    fn edges(&self) -> Option<[Edge; 4]> {
        let planes = self.map.map(|m| edges(m.dimensions()));
        assert!(planes.is_none() || self.map.is_some(), "planes come from a map");
        planes
    }

    /// The ground's height at `(x, y)` when the tile there is on the map, as
    /// `GroundPointAlongRay_0051d5af` takes it (the tile row's span, `GETerrainMesh::GetMeshZ`).
    fn ground(&self, x: f32, y: f32) -> Option<f32> {
        let map = self.map?;
        if !(x >= 0.0 && y >= 0.0) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "floored, >= 0")]
        let (tile_x, tile_y) = (x.min(65_536.0) as u32, y.min(65_536.0) as u32);
        map.tile(tile_x, tile_y)?;
        let height = map.height_at(x, y);
        assert!(height.is_none_or(f32::is_finite), "a height on numbers");
        height
    }
}

/// Moves the camera's point looked at by `(right, up)` on the screen. The perspective camera
/// scrolls as the original does (`view::scroll_limits::scrolled`): the step turned by the
/// camera's yaw and pitch, held inside the map's edge planes, dropped to the ground plus 0.4
/// while the camera is within 10 of the point (else 0.4 over sea level), raised to 0.4 over
/// the ground or water under the middle of the view's bottom edge when that is higher. The port's top-down camera, which the original
/// does not have, is held to the grid's square instead. Returns whether a scroll was made (a
/// move asked for): `Scroll` lets go of the centred and the attached unit whether or not the
/// edges leave anything of the move (`FUN_0051ee2e`, `FUN_0051ee45`), so the caller's follow
/// ends (`crate::camera_keys`).
pub fn scroll(
    camera: &mut Camera,
    (right, up): (f32, f32),
    limits: &Limits<'_, '_>,
    size: (u32, u32),
) -> bool {
    assert!(right.is_finite() && up.is_finite(), "a move on numbers");
    assert!(limits.side > 0.0, "a grid with a side");
    if right == 0.0 && up == 0.0 {
        return false;
    }
    let (Lens::Perspective { zoom }, Some(planes)) = (camera.lens, limits.edges()) else {
        let (s, c) = (camera.yaw.sin(), camera.yaw.cos());
        let (tx, ty, tz) = camera.target;
        let side = limits.side;
        camera.target = (
            (tx + right * c - up * s).clamp(0.0, side),
            (ty + right * s + up * c).clamp(0.0, side),
            tz,
        );
        return true;
    };
    // The camera key's position is its offset along the view (`BuildZoomKey_0051ddd7`).
    let near = camera.distance.abs() <= view::scroll_limits::REACH;
    let scroll = Scroll {
        from: camera.target,
        input: (right, up),
        turn: (camera.yaw, camera.pitch),
        zoom,
        near,
        cinematic: false,
    };
    // The ground under the middle of the view's bottom edge (`ScreenPointToWorldRay_00512075`
    // at the viewport's centre across and its centre plus half its height down, `+0x274`,
    // `+0x278`, `+0x268`), where the ray meets the terrain mesh or, nearer, the water's plane
    // (`EEMap::PickTileUnderRay` 005189ac with its flag 1).
    let centre = near.then(|| bottom_ground(camera, limits, size)).flatten();
    camera.target = scrolled(&scroll, &planes, |x, y| limits.ground(x, y), centre);
    // Over the sea near the bed the point may be below sea level: the drop is over the bed, and
    // the water raises it only where the ray under the view's bottom edge meets the map, which
    // it misses near the edge (0051e2e6; its next scroll asks whether the point is below 0).
    assert!(camera.target.2.is_finite(), "a height on numbers");
    assert!(camera.target.0.is_finite() && camera.target.1.is_finite(), "a point on numbers");
    true
}

/// The height where the ray through the middle of the bottom edge of a `size` view meets the
/// ground or the water's plane, if it meets either over a tile of the map.
fn bottom_ground(camera: &Camera, limits: &Limits<'_, '_>, size: (u32, u32)) -> Option<f32> {
    let map = limits.map?;
    let size = (size.0.max(1), size.1.max(1));
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let pixel = (size.0 as f32 / 2.0, size.1 as f32 * camera.band.1);
    let projector = camera.projector(size.0, size.1);
    let line = crate::picker::cursor_line(camera, &projector, pixel, size)?;
    let hit = view::terrain_pick::pick(map, &line, true)?;
    assert!(hit.point[2].is_finite(), "a height on numbers");
    assert!(map.tile(hit.tile.0, hit.tile.1).is_some(), "over the map");
    Some(hit.point[2])
}

/// `point` while its tile is on the map, otherwise the corner of the map's nearest tile
/// (`RTSMap::TileAtPosition_005185ca`), as the minimap's action takes the point under the mouse
/// (0040373e for the camera, 00403542 for an order).
pub fn on_map(map: &Map<'_>, (x, y): (f32, f32)) -> (f32, f32) {
    assert!(x.is_finite() && y.is_finite(), "a point on numbers");
    #[allow(clippy::cast_possible_truncation, reason = "a grid's tile, or off it")]
    let tile = |v: f32| u32::try_from(v.floor() as i64).ok();
    if tile(x).zip(tile(y)).is_some_and(|(x, y)| map.tile(x, y).is_some()) {
        return (x, y);
    }
    let (x, y) = game::closest_tile::closest_tile(map, (x, y));
    #[allow(clippy::cast_precision_loss, reason = "a tile by the map")]
    let corner = (x as f32, y as f32);
    assert!(corner.0.is_finite() && corner.1.is_finite(), "a corner on numbers");
    corner
}

/// Where the camera centres for the minimap's point (0040373e, the minimap action's flag 0):
/// the point held to the map ([`on_map`]) and half a tile on along both axes, moved onto the
/// edge planes it then lies on or past, the left one else the right, then the front one else
/// the back.
pub fn centred(map: &Map<'_>, point: (f32, f32)) -> (f32, f32) {
    let (x, y) = on_map(map, point);
    let mut at = (x + 0.5, y + 0.5);
    let [front, back, left, right] = edges(map.dimensions());
    for (first, second) in [(left, right), (front, back)] {
        if first.outside(at) {
            at = first.onto(at);
        } else if second.outside(at) {
            at = second.onto(at);
        }
    }
    assert!(at.0.is_finite() && at.1.is_finite(), "a centre on numbers");
    at
}

#[cfg(test)]
mod tests {
    use super::{Limits, centred, on_map, scroll};
    use rts_engine::map::{Map, Storage, Tile, counts, index};

    /// On a 30 × 20 map, a long scroll towards the left edge stops just inside its plane
    /// `x + y = 20`, not at the grid's corner; the point is 0.4 over the flat ground.
    #[test]
    fn a_scroll_stops_at_the_maps_edge_plane() {
        let (tiles, vertices, visibility) = counts(50, 1);
        let mut tiles = vec![Tile::default(); index(tiles)];
        let mut heights = vec![0.0f32; index(vertices)];
        let mut seen = vec![0u16; index(visibility)];
        let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut seen };
        let map = Map::flat(30, 20, 1, 0, storage).expect("a flat map");
        let limits = Limits { side: 50.0, map: Some(&map) };
        let mut camera = view::scene::Camera::perspective((25.0, 25.0), 0.0, 0.2);
        for _ in 0..40 {
            scroll(&mut camera, (-1.0, 0.0), &limits, (800, 600));
        }
        let (x, y, z) = camera.target;
        assert!((x + y - 20.0).abs() < 0.01, "on the left plane: {x} {y}");
        assert_eq!(z, 0.4, "over the flat ground");
    }

    /// Zoomed in over a bed 3 below sea level, a scroll to an edge of the map looks at a point
    /// 0.4 over the bed, below sea level, once the view's bottom edge shows none of the map, and
    /// scrolling on from there goes on: it ended the game.
    #[test]
    fn a_scroll_near_the_sea_bed_goes_below_sea_level() {
        let (tiles, vertices, visibility) = counts(50, 1);
        let mut tiles = vec![Tile::default(); index(tiles)];
        let mut heights = vec![0.0f32; index(vertices)];
        let mut seen = vec![0u16; index(visibility)];
        let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut seen };
        let mut map = Map::flat(30, 20, 1, 0, storage).expect("a flat map");
        for at in 0..51 * 51 {
            map.restore_height(at, -3.0);
        }
        let limits = Limits { side: 50.0, map: Some(&map) };
        let mut below = 0u32;
        for way in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            let mut camera = view::scene::Camera::perspective((25.0, 25.0), 0.0, 0.0);
            let mut lowest = f32::MAX;
            for _ in 0..60 {
                assert!(scroll(&mut camera, way, &limits, (800, 600)));
                lowest = lowest.min(camera.target.2);
            }
            below += u32::from((lowest + 2.6).abs() < 1.0e-4);
        }
        assert!(below > 0, "an edge the view looks out over");
    }

    /// A flare aimed at the minimap goes to the tile under the mouse, and nowhere where the map
    /// has none: past the grid, and in the grid's corners outside its diamond
    /// (`crate::minimap_mouse::flare_tile`).
    #[test]
    fn a_flare_wants_a_tile() {
        let (tiles, vertices, visibility) = counts(50, 1);
        let mut tiles = vec![Tile::default(); index(tiles)];
        let mut heights = vec![0.0f32; index(vertices)];
        let mut seen = vec![0u16; index(visibility)];
        let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut seen };
        let map = Map::flat(30, 20, 1, 0, storage).expect("a flat map");
        let flare = |at| crate::minimap_mouse::flare_tile(&map, at);
        assert_eq!(flare((25.25, 24.0)), Some((25, 24)), "the tile under the mouse");
        for off in [(2.0, 3.0), (48.5, 48.5), (-0.5, 25.0), (25.0, 60.0)] {
            assert_eq!(flare(off), None, "no tile at {off:?}");
        }
    }

    /// The minimap's point on a 30 × 20 map: inside, the camera centres half a tile on along
    /// both axes; past the left edge (`x + y = 20`) it comes to the nearest tile there, and past
    /// the others likewise: the centre never leaves the planes.
    #[test]
    fn the_minimap_centres_on_the_map() {
        let (tiles, vertices, visibility) = counts(50, 1);
        let mut tiles = vec![Tile::default(); index(tiles)];
        let mut heights = vec![0.0f32; index(vertices)];
        let mut seen = vec![0u16; index(visibility)];
        let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut seen };
        let map = Map::flat(30, 20, 1, 0, storage).expect("a flat map");
        assert_eq!(centred(&map, (25.25, 24.0)), (25.75, 24.5), "half a tile on");
        assert_eq!(on_map(&map, (25.25, 24.0)), (25.25, 24.0), "an order's point is kept");
        for far in [(2.0, 3.0), (-40.0, 25.0), (90.0, 70.0), (25.0, -30.0), (25.0, 90.0)] {
            let (x, y) = centred(&map, far);
            assert!((19.99..=80.01).contains(&(x + y)), "between left and right: {x} {y}");
            assert!((x - y).abs() <= 20.01, "between front and back: {x} {y}");
        }
        let (x, y) = centred(&map, (2.0, 3.0));
        assert!((x + y - 20.0).abs() <= 2.0 && (x - y + 1.0).abs() <= 2.0, "straight in: {x} {y}");
    }

    /// With no map the scroll keeps to the grid's square: a long move left stops at 0.
    #[test]
    fn without_a_map_the_square_holds() {
        let mut camera = view::scene::Camera::perspective((5.0, 5.0), 0.0, 0.5);
        assert!(scroll(&mut camera, (-100.0, 0.0), &Limits::square(20.0), (800, 600)));
        assert!(camera.target.0 >= 0.0 && camera.target.1 >= 0.0, "{:?}", camera.target);
        let before = camera.target;
        assert!(!scroll(&mut camera, (0.0, 0.0), &Limits::square(20.0), (800, 600)), "no move");
        assert_eq!(camera.target, before, "no move, no change");
        // A move the edge leaves nothing of is still a scroll, which lets go of a followed unit.
        assert!(scroll(&mut camera, (-5.0, 0.0), &Limits::square(20.0), (800, 600)));
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
        fn real(&mut self, range: f32) -> f32 {
            (self.below(2_000_001) as f32 / 1_000_000.0 - 1.0) * range
        }
    }

    /// A scroll from anywhere (even off the map), with any yaw, pitch and zoom, any size of
    /// window (a zero one too) and any input, on a map or on the plain grid, ends on numbers
    /// above sea level; on the grid it stays inside it.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn random_scrolls_end_on_numbers() {
        let (tiles, vertices, visibility) = counts(50, 1);
        let mut tiles = vec![Tile::default(); index(tiles)];
        let mut heights = vec![0.0f32; index(vertices)];
        let mut seen = vec![0u16; index(visibility)];
        let storage = Storage { tiles: &mut tiles, heights: &mut heights, visibility: &mut seen };
        let map = Map::flat(30, 20, 1, 0, storage).expect("a flat map");
        let mut rng = Rng(0x5c01_1001);
        for round in 0..4000 {
            let mut camera = view::scene::Camera::perspective(
                (rng.real(60.0) + 30.0, rng.real(60.0) + 30.0),
                0.0,
                (rng.real(0.5) + 0.5).clamp(0.0, 1.0),
            );
            camera.yaw = rng.real(7.0);
            camera.pitch = rng.real(1.5);
            let size = [(0, 0), (1, 1), (800, 600), (3840, 2160)][rng.below(4) as usize];
            let input = (rng.real(30.0), rng.real(30.0));
            let on_map = round % 2 == 0;
            let limits =
                if on_map { Limits { side: 50.0, map: Some(&map) } } else { Limits::square(50.0) };
            scroll(&mut camera, input, &limits, size);
            let (x, y, z) = camera.target;
            assert!(x.is_finite() && y.is_finite() && z.is_finite() && z >= 0.0);
            if !on_map {
                assert!((0.0..=50.0).contains(&x) && (0.0..=50.0).contains(&y), "{x} {y}");
            }
        }
    }
}
