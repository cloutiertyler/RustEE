//! The scroll's limits (`EECameraControl::Scroll` 0051e2e6, `GroundPointAlongRay_0051d5af`,
//! `ClipRayToMapEdges_0051d704`; `notes/camera_input.md` 1): the original's scroll step from the
//! point looked at, the four planes along the map's edges it is held inside, the height the new
//! point is dropped to, and the planes' last projection.
//!
//! The planes are the terrain mesh's (`GETerrainMesh::InitializePlanes` lle 1003bcd1, read back
//! through `GetFrontPlane`, `GetBackPlane`, `GetLeftPlane`, `GetRightPlane`; the mesh sits at
//! `RTSMap + 0x1c`, so the map's `+0xca8`, `+0xcc0`, `+0xcd8`, `+0xcf0`): each a point on the
//! ground and a unit normal pointing into the map, through the first column past the first and
//! last tile rows' starts, so along the diamond's four edges ([`edges`]).

use rts_engine::scalar::{cos, sin, sqrt};

/// How far a point on an edge plane is pushed back inside along each of the plane's two axes
/// (`_DAT_00827ac0`, 0.0001).
pub const PULL_BACK: f32 = 0.0001;
/// The height above the ground the point looked at is dropped to (`DAT_0082c6d4`, 0.4) ...
pub const DROP: f32 = 0.4;
/// ... and in zoom mode 3, the cinematic camera (`DAT_0082c6d0`, 0.1).
pub const DROP_CINEMATIC: f32 = 0.1;
/// The ground height is used only while the camera key's position lies within this distance
/// of the point looked at (`_DAT_0082c6d8`, 10): the nearer half of the zoom.
pub const REACH: f32 = 10.0;

/// One edge plane: a point on it and its unit normal into the map, on the ground (the planes'
/// third parts are 0), and which way a crossing is pushed back inside (the signs
/// `ClipRayToMapEdges_0051d704` adds: `(+,-)`, `(-,+)`, `(+,+)`, `(-,-)` in turn, each the
/// normal's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub point: (f32, f32),
    pub normal: (f32, f32),
    pub inward: (f32, f32),
}

/// The four edge planes of a `width` × `height` map (`InitializePlanes`), in the order the
/// original keeps and tests them: front, back, left, right. With the tile rows' first columns
/// `height − 1` (row 0) and `width − 1` (row `width + height − 1`, `CreateFlatMesh`), the front
/// and right planes pass through `(width, width + height)`, the back and left through
/// `(height, 0)`; the normals are `(1, −1)`, `(−1, 1)`, `(1, 1)`, `(−1, −1)` normalised. So
/// the map is the band `height <= x + y <= 2 width + height`, `|x − y| <= height`.
pub fn edges((width, height): (u32, u32)) -> [Edge; 4] {
    assert!(width > 0 && height > 0, "a map has both sides");
    assert!(width + height <= 1 << 16, "a map of bounded size");
    #[allow(clippy::cast_precision_loss, reason = "bounded above")]
    let (first_row, last_row, rows) =
        ((height - 1) as f32, (width - 1) as f32, (width + height) as f32);
    // `GEVector::Normalize` (lle 10001a71): the reciprocal of the magnitude, times each part.
    let unit = |x: f32, y: f32| {
        let reciprocal = 1.0 / sqrt(x * x + y * y);
        (reciprocal * x, reciprocal * y)
    };
    let edge = |point, (x, y): (f32, f32)| Edge { point, normal: unit(x, y), inward: (x, y) };
    let (far, near) = ((last_row + 1.0, rows), (first_row + 1.0, 0.0));
    let planes = [
        edge(far, (1.0, -1.0)),
        edge(near, (-1.0, 1.0)),
        edge(near, (1.0, 1.0)),
        edge(far, (-1.0, -1.0)),
    ];
    assert!(planes.iter().all(|e| e.normal.0.abs() > 0.7 && e.normal.0.abs() < 0.71), "unit");
    assert!(planes.iter().all(|e| e.normal.0.signum() == e.inward.0), "pushed along the normal");
    planes
}

impl Edge {
    /// Where along the line from `from` by `along` the plane is crossed
    /// (`GE3DLine::Intersects` lle 10025b07): none when the line runs parallel to it.
    pub fn crossing(&self, from: (f32, f32), along: (f32, f32)) -> Option<f32> {
        let slope = along.0 * self.normal.0 + along.1 * self.normal.1;
        if slope == 0.0 {
            return None;
        }
        let t = ((self.point.0 - from.0) * self.normal.0 + (self.point.1 - from.1) * self.normal.1)
            / slope;
        assert!(t.is_finite(), "a crossing on numbers");
        assert!(slope != 0.0, "a line across the plane");
        Some(t)
    }

    /// Whether `point` lies on the plane or outside the map (`GE3DPlane::IsPointOnOrBelowPlane`
    /// lle 10025f0f: the point less the plane's along the normal, at most 0).
    pub fn outside(&self, point: (f32, f32)) -> bool {
        assert!(point.0.is_finite() && point.1.is_finite(), "a point on numbers");
        (point.0 - self.point.0) * self.normal.0 + (point.1 - self.point.1) * self.normal.1 <= 0.0
    }

    /// `point` moved onto the plane along its normal (`Scroll`: a line from the point along
    /// the plane's normal, `GE3DLine::Intersects` and `GetPointAt`).
    pub fn onto(&self, point: (f32, f32)) -> (f32, f32) {
        let Some(t) = self.crossing(point, self.normal) else { return point };
        let moved = (point.0 + self.normal.0 * t, point.1 + self.normal.1 * t);
        assert!(moved.0.is_finite() && moved.1.is_finite(), "a point on numbers");
        moved
    }
}

/// The end of the line from `from` by `along` (its point at 1) held inside `edges`, as
/// `ClipRayToMapEdges_0051d704` does for the four planes in order: each plane crossed at
/// `0 <= t` strictly nearer than the last one taken (the first bound 1) moves the end to the
/// crossing, then [`PULL_BACK`] along that plane's `inward` signs.
pub fn held_inside(from: (f32, f32), along: (f32, f32), edges: &[Edge; 4]) -> (f32, f32) {
    assert!(from.0.is_finite() && from.1.is_finite(), "a start on numbers");
    assert!(along.0.is_finite() && along.1.is_finite(), "a direction on numbers");
    let mut end = (from.0 + along.0, from.1 + along.1);
    let mut bound = 1.0f32;
    for edge in edges {
        let Some(t) = edge.crossing(from, along) else { continue };
        if 0.0 <= t && t < bound {
            end = (from.0 + along.0 * t, from.1 + along.1 * t);
            end = (end.0 + edge.inward.0 * PULL_BACK, end.1 + edge.inward.1 * PULL_BACK);
            bound = t;
        }
    }
    assert!((0.0..=1.0).contains(&bound), "a bound within the segment");
    assert!(end.0.is_finite() && end.1.is_finite(), "an end on numbers");
    end
}

/// The scroll's step on the ground: the input `(across, forward)` scaled by `factor`
/// (`zoom + 0.5`) and turned by the camera's transformation (`EECameraControl + 0x84`, its yaw
/// and its pitch, so the forward part shortens by the pitch's cosine), its height dropped. If
/// the turn leaves nothing (both parts exactly 0, a camera looking straight down) the vector
/// `(across × factor, 0, forward)` is tried, the forward part on the camera's up axis, and
/// then `(0, forward, across)`, as the original orders them. The result is normalised and
/// scaled back to the input's length (`0051e2e6`, `GETransformation::Apply`, `Normalize`).
pub fn step(input: (f32, f32), (yaw, pitch): (f32, f32), factor: f32) -> (f32, f32) {
    assert!(input.0.is_finite() && input.1.is_finite(), "an input on numbers");
    assert!(factor > 0.0 && factor.is_finite(), "a positive scale");
    let length = sqrt(input.0 * input.0 + input.1 * input.1);
    if length == 0.0 {
        return (0.0, 0.0);
    }
    let (s, c, level, rise) = (sin(yaw), cos(yaw), cos(pitch), sin(pitch));
    // Across stays level; forward tilts by the pitch, and the up axis leans forward as the
    // camera looks down.
    let turn = |(a, f, u): (f32, f32, f32)| {
        let ahead = f * level - u * rise;
        (a * c - ahead * s, a * s + ahead * c)
    };
    let mut moved = turn((input.0 * factor, input.1 * factor, 0.0));
    if moved == (0.0, 0.0) {
        moved = turn((input.0 * factor, 0.0, input.1));
        if moved == (0.0, 0.0) {
            moved = turn((0.0, input.1, input.0));
        }
    }
    let size = sqrt(moved.0 * moved.0 + moved.1 * moved.1);
    if size == 0.0 {
        return (0.0, 0.0);
    }
    let scaled = (moved.0 / size * length, moved.1 / size * length);
    assert!(scaled.0.is_finite() && scaled.1.is_finite(), "a step on numbers");
    scaled
}

/// The height the scrolled point is dropped to (`GroundPointAlongRay_0051d5af`): the ground
/// there plus [`DROP`] ([`DROP_CINEMATIC`] in mode 3) when the point is on the map and the
/// ground is used (the camera within [`REACH`], or the point below sea level), else the drop
/// alone.
pub fn dropped(ground: Option<f32>, use_ground: bool, cinematic: bool) -> f32 {
    let drop = if cinematic { DROP_CINEMATIC } else { DROP };
    let height = match ground {
        Some(ground) if use_ground => ground + drop,
        _ => drop,
    };
    assert!(height.is_finite(), "a height");
    assert!(use_ground || height == drop, "the ground unused, only the drop");
    height
}

/// One scroll of the point looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    /// The point looked at now (`CameraKeyLerpOffset_0051d56a` at the key's progress).
    pub from: (f32, f32, f32),
    /// The input, across and forward on the screen.
    pub input: (f32, f32),
    /// The camera's yaw and pitch, radians.
    pub turn: (f32, f32),
    /// The zoom level (`+0xe0`).
    pub zoom: f32,
    /// Whether the camera key's position lies within [`REACH`] of the point looked at.
    pub near: bool,
    /// Zoom mode 3, the cinematic camera.
    pub cinematic: bool,
}

/// Where the point looked at goes (`EECameraControl::Scroll` 0051e2e6): the [`step`] from it
/// held inside `edges` ([`held_inside`]) and [`dropped`] to the height `ground` gives there
/// (`None` off the map); near, raised to the ground under the view's centre plus the drop when
/// that is higher (`centre`, `ScreenPointToWorldRay_00512075` and `FUN_005189ac`); then moved
/// onto the left plane if on or outside it, else onto the right one if so, and the same for
/// the front and then the back.
pub fn scrolled(
    scroll: &Scroll,
    edges: &[Edge; 4],
    ground: impl Fn(f32, f32) -> Option<f32>,
    centre: Option<f32>,
) -> (f32, f32, f32) {
    let Scroll { from, input, turn, zoom, near, cinematic } = *scroll;
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    let along = step(input, turn, zoom + 0.5);
    let (x, y) = held_inside((from.0, from.1), along, edges);
    let mut z = dropped(ground(x, y), near || from.2 < 0.0, cinematic);
    let drop = if cinematic { DROP_CINEMATIC } else { DROP };
    if let Some(centre) = centre.filter(|_| near) {
        z = z.max(centre + drop);
    }
    let [front, back, left, right] = edges;
    let mut point = (x, y);
    for (first, second) in [(left, right), (front, back)] {
        if first.outside(point) {
            point = first.onto(point);
        } else if second.outside(point) {
            point = second.onto(point);
        }
    }
    assert!(point.0.is_finite() && point.1.is_finite() && z.is_finite(), "a point on numbers");
    assert!(z >= drop.min(z), "a height");
    (point.0, point.1, z)
}

#[cfg(test)]
mod tests {
    use super::{Edge, Scroll, dropped, edges, held_inside, scrolled, step};

    fn square() -> [Edge; 4] {
        let edge = |point, normal, inward| Edge { point, normal, inward };
        [
            edge((0.0, 0.0), (1.0, 0.0), (1.0, -1.0)),
            edge((10.0, 0.0), (-1.0, 0.0), (-1.0, 1.0)),
            edge((0.0, 0.0), (0.0, 1.0), (1.0, 1.0)),
            edge((0.0, 10.0), (0.0, -1.0), (-1.0, -1.0)),
        ]
    }

    /// A segment out through the first plane ends at the crossing, nudged by 0.0001; one that
    /// stays inside keeps its end.
    #[test]
    fn an_end_past_a_plane_is_pulled_back() {
        let held = held_inside((2.0, 5.0), (-5.0, 0.0), &square());
        assert!((held.0 - 0.0001).abs() < 1.0e-6 && (held.1 - 4.9999).abs() < 1.0e-6, "{held:?}");
        assert_eq!(held_inside((2.0, 5.0), (1.0, 0.0), &square()), (3.0, 5.0));
    }

    /// The planes of a 40 × 20 map follow its edges, as `InitializePlanes` builds them: the
    /// back and left through (20, 0), the front and right through (40, 60), each normal into
    /// the map; the map's centre is inside them all, a point past each edge outside that one.
    #[test]
    fn the_planes_follow_the_diamonds_edges() {
        let [front, back, left, right] = edges((40, 20));
        assert_eq!((back.point, left.point), ((20.0, 0.0), (20.0, 0.0)));
        assert_eq!((front.point, right.point), ((40.0, 60.0), (40.0, 60.0)));
        let half = core::f32::consts::FRAC_1_SQRT_2;
        assert!((front.normal.0 - half).abs() < 1.0e-6 && (front.normal.1 + half).abs() < 1.0e-6);
        let centre = (30.0, 30.0);
        assert!(edges((40, 20)).iter().all(|e| !e.outside(centre)), "the centre is inside");
        assert!(left.outside((5.0, 5.0)) && right.outside((50.0, 50.0)));
        assert!(front.outside((10.0, 40.0)) && back.outside((40.0, 10.0)));
    }

    /// A point outside the left plane moves onto it along its normal.
    #[test]
    fn a_point_outside_moves_onto_the_plane() {
        let [_, _, left, _] = edges((40, 20));
        let (x, y) = left.onto((5.0, 5.0));
        assert!((x + y - 20.0).abs() < 1.0e-4 && (x - y).abs() < 1.0e-4, "{x} {y}");
    }

    /// The step keeps the input's length, turned by the yaw; the pitch shortens only the
    /// forward part before the step is scaled back; a zero input stays still.
    #[test]
    fn the_step_is_turned_and_keeps_its_length() {
        let (x, y) = step((0.0, 1.0), (core::f32::consts::FRAC_PI_2, -0.5), 1.5);
        assert!((x + 1.0).abs() < 1.0e-5 && y.abs() < 1.0e-5, "{x} {y}");
        let (x, y) = step((1.0, 1.0), (0.0, core::f32::consts::FRAC_PI_3), 1.0);
        assert!((x * x + y * y - 2.0).abs() < 1.0e-5 && x > y, "the forward part shortened");
        assert_eq!(step((0.0, 0.0), (1.0, 0.0), 1.0), (0.0, 0.0));
    }

    /// The point is dropped to the ground plus 0.4 near the key, 0.1 in mode 3, else 0.4 alone.
    #[test]
    fn the_point_is_dropped_to_the_ground() {
        assert_eq!(dropped(Some(2.0), true, false), 2.4);
        assert_eq!(dropped(Some(2.0), true, true), 2.1);
        assert_eq!(dropped(Some(2.0), false, false), 0.4);
        assert_eq!(dropped(None, true, false), 0.4);
    }

    /// A scroll past the map's left edge stops just inside it, over the ground near, at 0.4
    /// far; the ground under the view's centre lifts it when higher.
    #[test]
    fn a_scroll_stops_at_the_edge() {
        let planes = edges((40, 20));
        let scroll = Scroll {
            from: (12.0, 12.0, 1.0),
            input: (-10.0, 0.0),
            turn: (core::f32::consts::FRAC_PI_4, -0.3),
            zoom: 0.2,
            near: true,
            cinematic: false,
        };
        let (x, y, z) = scrolled(&scroll, &planes, |_, _| Some(1.0), None);
        assert!(x + y >= 20.0 - 1.0e-3 && x + y < 20.01, "{x} {y}");
        assert_eq!(z, 1.4);
        let far = Scroll { near: false, ..scroll };
        assert_eq!(scrolled(&far, &planes, |_, _| Some(1.0), Some(3.0)).2, 0.4);
        assert_eq!(scrolled(&scroll, &planes, |_, _| Some(1.0), Some(3.0)).2, 3.4);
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
        /// A real in `-range..range`.
        fn real(&mut self, range: f32) -> f32 {
            (self.below(2_000_001) as f32 / 1_000_000.0 - 1.0) * range
        }
    }

    /// A scroll from anywhere (inside the map, near its edges, outside it), at any yaw, pitch,
    /// zoom and input size, near or far, ends on numbers over the ground, never below the
    /// drop, and from a point inside the planes ends inside them (within the pull back).
    #[test]
    fn random_scrolls_end_on_the_map() {
        let mut rng = Rng(0x5c01_0001);
        for (width, height) in [(1u32, 1u32), (30, 20), (40, 20), (200, 200), (1, 255)] {
            let planes = edges((width, height));
            let span = (width + height) as f32 * 1.5;
            for _ in 0..3000 {
                let from = (
                    (rng.real(1.0) * 0.5 + 0.5) * span,
                    (rng.real(1.0) * 0.5 + 0.5) * span,
                    rng.real(5.0).abs(),
                );
                let was_inside = planes.iter().all(|e| !e.outside((from.0, from.1)));
                let scroll = Scroll {
                    from,
                    input: (rng.real(40.0), rng.real(40.0)),
                    turn: (rng.real(7.0), rng.real(1.6)),
                    zoom: rng.real(0.5) + 0.5,
                    near: rng.below(2) == 0,
                    cinematic: rng.below(5) == 0,
                };
                let ground = |x: f32, y: f32| (x > 3.0).then_some(y.abs() * 0.01);
                let centre = (rng.below(2) == 0).then(|| rng.real(9.0));
                let (x, y, z) = scrolled(&scroll, &planes, ground, centre);
                assert!(x.is_finite() && y.is_finite() && z.is_finite(), "{scroll:?}");
                assert!(z >= 0.1, "over the ground: {z}");
                if was_inside {
                    let slack = 1.0e-2;
                    assert!(
                        planes.iter().all(|e| {
                            (x - e.point.0) * e.normal.0 + (y - e.point.1) * e.normal.1 > -slack
                        }),
                        "left the map: {scroll:?} -> {x} {y}"
                    );
                }
            }
        }
    }

    /// A scroll along a plane (parallel to an edge), exactly on a plane, in a one-tile map and
    /// with tiny and huge inputs keeps to numbers.
    #[test]
    fn scrolls_along_and_on_the_planes() {
        let planes = edges((40, 20));
        for input in [(1.0e-3, 0.0), (0.0, 1.0e-3), (1.0e3, 0.0), (0.0, -1.0e3), (1.0, 1.0)] {
            for yaw in [0.0, core::f32::consts::FRAC_PI_4, core::f32::consts::FRAC_PI_2, 3.0] {
                for from in
                    [(20.0, 0.0, 0.0), (40.0, 60.0, 0.0), (30.0, 30.0, 0.0), (21.0, 1.0, 0.4)]
                {
                    let scroll = Scroll {
                        from,
                        input,
                        turn: (yaw, 0.0),
                        zoom: 0.0,
                        near: true,
                        cinematic: false,
                    };
                    let (x, y, z) = scrolled(&scroll, &planes, |_, _| Some(0.0), None);
                    assert!(x.is_finite() && y.is_finite() && z >= 0.4, "{scroll:?}");
                }
            }
        }
    }
}
