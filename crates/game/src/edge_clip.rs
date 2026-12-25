//! The base static collision (`EEPhysicsModel::ResolveStaticCollision` 00549ff3, class slot
//! 21; `notes/movement.md` 3.1): a step's point held inside the map's diamond. A helicopter
//! keeps the base slot as its whole collision; the land (0054e275) and naval (00550300) rules
//! end in it once their tile test has let the point in.
//!
//! Read from the disassembly (the decompilation drops the `this` of every `GE3DLine` and
//! `GE3DPlane` call). Two lines live on the stack: `A` from the point along the step, and `B`
//! for the projections. The planes are the terrain mesh's four (`RTSMap + 0xca8`, `+0xcc0`,
//! `+0xcd8`, `+0xcf0`, the mesh's `+0xc8c..`; [`crate::closest_tile`]), each a point and a unit
//! normal into the map:
//!
//! 1. a zero step (all three parts equal to 0) is accepted as it is;
//! 2. no tile under the point: the point becomes `A` at −1 (`point − step`), refused;
//! 3. when the tile one down both axes `(x − 1, y − 1)` is missing, the plane with normal
//!    `(1, 1)` is tested, else when `(x + 1, y + 1)` is missing, the one with `(−1, −1)`: a
//!    point on or below it (`IsPointOnOrBelowPlane`) is refused and moved to where `A` crosses
//!    the plane (`GE3DLine::Intersects`; with no crossing, or one outside `[−1, 0]`, at −1),
//!    then nudged 0.001 inward along both axes (`DAT_0082cbd0`, the normal's signs). Still on
//!    or below, it is carried along the normal onto the plane by `B` and nudged again. `A`
//!    then starts from the point, its direction kept;
//! 4. the same for the tiles `(x − 1, y + 1)` (normal `(1, −1)`) else `(x + 1, y − 1)` (normal
//!    `(−1, 1)`), from the tiles of the original point; a point that leaves the plane after
//!    the first move is not carried. The second test reads the grid in place (`+0x1816d4`,
//!    `+0x1816fc`), which is the same answer.
//!
//! Every value is stored as the original stores it: `GetPointAt` (lle 10001f6d) is
//! `start + direction · t` per part, stored; `Intersects` (lle 10025b07) divides
//! `(Δz·nz + Δy·ny) + Δx·nx`, `Δ` the plane's point less the line's start, by
//! `(dz·nz + dy·ny) + dx·nx` on the stack, the quotient stored, and calls a zero divisor no
//! crossing; the nudges are loaded, added and stored. The planes lie on the ground (their third parts 0), so a
//! height moves only along a step that has one (a helicopter's).

use crate::closest_tile::{Plane, floor};
use crate::scalar::X87;
use rts_engine::map::Map;

/// The inward nudge after each move onto a plane (`DAT_0082cbd0`, 0.001).
const NUDGE: f32 = f32::from_bits(0x3a83_126f);

const _: () = assert!(NUDGE > 0.0009 && NUDGE < 0.0011);

/// A line: a start and a direction, three parts each (`GE3DLine`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    start: [f32; 3],
    along: [f32; 3],
}

impl Line {
    /// `GE3DLine::GetPointAt`: `start + along · t` per part, each stored.
    fn at(&self, t: f32) -> [f32; 3] {
        let point = [0, 1, 2].map(|i| (X87::load(self.along[i]) * t + self.start[i]).store());
        assert!(t.is_finite(), "a parameter");
        assert!(point.iter().all(|v| !v.is_nan()), "a point on numbers");
        point
    }

    /// `GE3DLine::Intersects` with a plane on the ground: where along the line it is crossed,
    /// `None` when the line runs level with it.
    fn crossing(&self, plane: &Plane) -> Option<f32> {
        let [nx, ny] = plane.normal;
        let divisor = X87::load(self.along[2]) * 0.0
            + X87::load(self.along[1]) * ny
            + X87::load(self.along[0]) * nx;
        if divisor == 0.0 {
            return None;
        }
        let dz = (X87::load(0.0) - self.start[2]) * 0.0;
        let dy = (X87::load(plane.point[1]) - self.start[1]) * ny;
        let dx = (X87::load(plane.point[0]) - self.start[0]) * nx;
        let t = ((dz + dy + dx) / divisor).store();
        assert!(nx.abs() <= 1.0 && ny.abs() <= 1.0, "a unit normal");
        assert!(!t.is_nan() || self.start.iter().any(|v| !v.is_finite()), "a crossing");
        Some(t)
    }
}

/// Which way each axis is nudged inward from a plane: the normal's signs.
fn nudged(point: [f32; 3], plane: &Plane) -> [f32; 3] {
    let step = |value: f32, sign: f32| {
        if sign > 0.0 {
            (X87::load(value) + NUDGE).store()
        } else {
            (X87::load(value) - NUDGE).store()
        }
    };
    let moved = [step(point[0], plane.normal[0]), step(point[1], plane.normal[1]), point[2]];
    assert!(plane.normal[0] != 0.0 && plane.normal[1] != 0.0, "a diagonal plane");
    assert!(moved[2] == point[2] || point[2].is_nan(), "the height stays");
    moved
}

/// The plane of the four the code reads (in the original's order: `+0xca8` normal `(1, −1)`,
/// `+0xcc0` `(−1, 1)`, `+0xcd8` `(1, 1)`, `+0xcf0` `(−1, −1)`), from the map's sides: row 0
/// starts at column `height − 1` and the last row at `width − 1`, so the first two pass through
/// `(width, width + height)` and `(height, 0)` (`GETerrainMesh::InitializePlanes` lle
/// 1003bcd1). Built only when a test needs it.
fn plane(map: &Map, which: usize) -> Plane {
    let (width, height) = map.dimensions();
    assert!(which < 4, "four planes");
    #[allow(clippy::cast_precision_loss, reason = "a map's sides")]
    let (last, first) = ([width as f32, (width + height) as f32], [height as f32, 0.0]);
    let plane = match which {
        0 => Plane::new(last, (1.0, -1.0)),
        1 => Plane::new(first, (-1.0, 1.0)),
        2 => Plane::new(first, (1.0, 1.0)),
        _ => Plane::new(last, (-1.0, -1.0)),
    };
    assert!(plane.point[0] > 0.0, "inside the grid");
    plane
}

/// Whether the map has tile `(x, y)`; a negative one it never has (`MapGetTile_004039ac`
/// compares unsigned).
fn has_tile(map: &Map, x: i64, y: i64) -> bool {
    let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok());
    let has = tile.is_some_and(|(x, y)| map.tile(x, y).is_some());
    assert!(!has || x >= 0, "a tile has a column");
    has
}

/// One plane's move (module docs, steps 3 and 4): the point moved along `line` to the
/// plane, nudged; then, still on or below it, carried along the normal and nudged again.
fn onto(line: &Line, point: [f32; 3], plane: &Plane) -> [f32; 3] {
    let t = line.crossing(plane).filter(|t| (-1.0..=0.0).contains(t)).unwrap_or(-1.0);
    let moved = nudged(line.at(t), plane);
    if !plane.below([moved[0], moved[1]]) {
        return moved;
    }
    let normal = Line { start: moved, along: [plane.normal[0], plane.normal[1], 0.0] };
    // `Intersects` leaves `t` as it was when it finds no crossing; along the normal it always
    // finds one.
    let across = normal.crossing(plane).unwrap_or(t);
    let carried = nudged(normal.at(across), plane);
    assert!(point.iter().all(|v| v.is_finite()), "a point on numbers");
    assert!(carried[2] == moved[2], "carried level");
    carried
}

/// `EEPhysicsModel::ResolveStaticCollision` (00549ff3) of `point`, reached by `step`: the
/// point held inside the map's diamond, and whether it stood as it was (module docs).
pub(crate) fn clip(map: &Map, point: [f32; 3], step: [f32; 3]) -> ([f32; 3], bool) {
    assert!(point.iter().all(|v| v.is_finite()), "a point on numbers");
    assert!(step.iter().all(|v| v.is_finite()), "a step on numbers");
    if step == [0.0; 3] {
        return (point, true);
    }
    let (x, y) = (floor(point[0]), floor(point[1]));
    let mut line = Line { start: point, along: step };
    if !has_tile(map, x, y) {
        return (line.at(-1.0), false);
    }
    let mut point = point;
    let mut stood = true;
    let first = if has_tile(map, x - 1, y - 1) {
        (!has_tile(map, x + 1, y + 1)).then_some(3)
    } else {
        Some(2)
    };
    if let Some(which) = first {
        let plane = plane(map, which);
        if plane.below([point[0], point[1]]) {
            stood = false;
            point = onto(&line, point, &plane);
            line.start = point;
        }
    }
    let second = if has_tile(map, x - 1, y + 1) {
        (!has_tile(map, x + 1, y - 1)).then_some(1)
    } else {
        Some(0)
    };
    if let Some(which) = second {
        let plane = plane(map, which);
        if plane.below([point[0], point[1]]) {
            stood = false;
            point = onto(&line, point, &plane);
        }
    }
    assert!(point.iter().all(|v| v.is_finite()), "a point on numbers");
    assert!(stood || line.along != [0.0; 3], "only a step is refused");
    (point, stood)
}

impl crate::world::World<'_> {
    /// Where a helicopter's step `along` from `at` ends: the base static collision is its
    /// whole collision (`EEPMHelicopter::UpdateMovement` 0054c34f, `UpdateStop`, the turn; the
    /// answer is not read), so the point is held inside the diamond with its height moved
    /// along the step, over water, cliffs and buildings alike.
    pub(crate) fn hover_clip(
        &self,
        at: (f32, f32, f32),
        along: (f32, f32, f32),
    ) -> (f32, f32, f32) {
        let point = [at.0 + along.0, at.1 + along.1, at.2 + along.2];
        let ([x, y, z], _) = clip(self.map(), point, [along.0, along.1, along.2]);
        assert!(x.is_finite() && y.is_finite(), "a point on numbers");
        assert!(z.is_finite(), "a height on numbers");
        (x, y, z)
    }
}

#[cfg(test)]
mod tests {
    //! Each test builds the fixture's diamond map and checks a step against the original's
    //! arithmetic, written out with the same stores.
    use super::*;
    use crate::world::tests::Fixture;

    /// The planes built from the map's sides are the ones `GetClosestTile` builds from the
    /// rows' first columns.
    #[test]
    fn the_planes_from_the_sides_are_the_rows_planes() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let rows = crate::closest_tile::planes(world.map());
        for (which, row) in rows.iter().enumerate() {
            assert_eq!(plane(world.map(), which), *row, "plane {which}");
        }
    }

    /// A point well inside the map stays, accepted; so does any point under a zero step.
    #[test]
    fn a_point_inside_stands() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let side = world.map().side() as f32;
        let centre = [side / 2.0 + 0.25, side / 2.0 + 0.25, 0.0];
        assert_eq!(clip(world.map(), centre, [0.5, 0.0, 0.0]), (centre, true));
        assert_eq!(clip(world.map(), [-3.0, 1.0, 0.0], [0.0; 3]), ([-3.0, 1.0, 0.0], true));
    }

    /// A point off the map is put back where the step began.
    #[test]
    fn a_point_off_the_grid_steps_back() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let (point, stood) = clip(world.map(), [0.25, 0.25, 0.0], [0.5, -0.5, 0.0]);
        assert!(!stood, "refused");
        let back = |a: f32, b: f32| (X87::load(b) * -1.0 + a).store();
        assert_eq!(point, [back(0.25, 0.5), back(0.25, -0.5), 0.0]);
    }

    /// A step out across the edge `x + y = height`: its crossing lies before the step began
    /// (`t = −1.25`), so the point goes back by the whole step, is nudged, is still outside,
    /// and is carried along the normal onto the plane and nudged in again, onto a tile of the
    /// map.
    #[test]
    fn a_step_across_the_low_edge_is_held_inside() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let map = world.map();
        let (_, height) = map.dimensions();
        let low = plane(map, 2);
        let point = [height as f32 - 0.7, 0.2, 0.0];
        let step = [-0.2, -0.2, 0.0];
        assert!(map.tile(height - 1, 0).is_some() && low.below([point[0], point[1]]));
        let line = Line { start: point, along: step };
        let t = line.crossing(&low).unwrap();
        assert!(t < -1.0 && t > -1.26, "before the step began: {t}");
        let back = nudged(line.at(-1.0), &low);
        assert!(low.below([back[0], back[1]]), "still outside once stepped back");
        let normal = Line { start: back, along: [low.normal[0], low.normal[1], 0.0] };
        let carried = nudged(normal.at(normal.crossing(&low).unwrap()), &low);
        let (held, stood) = clip(map, point, step);
        assert_eq!((held, stood), (carried, false));
        assert!(!low.below([held[0], held[1]]), "inside: {held:?}");
        let tile = (floor(held[0]), floor(held[1]));
        assert!(has_tile(map, tile.0, tile.1), "on the map: {held:?}");
    }

    /// A helicopter's step off the grid comes back along the whole step, its height too.
    #[test]
    fn a_helicopter_off_the_grid_steps_back() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let point = world.hover_clip((0.25, 0.25, 3.0), (-0.5, -0.5, 0.25));
        let back = |a: f32, b: f32| (X87::load(b) * -1.0 + (a + b)).store();
        assert_eq!(point, (back(0.25, -0.5), back(0.25, -0.5), back(3.0, 0.25)));
    }

    /// A helicopter's pitched step moves its height along the step back to the crossing: from
    /// a point 0.05 outside the plane `x + y = h`, a step of `(−0.5, −0.5)` crosses it at
    /// `t ≈ −0.05`, so a rising step of 1 comes back down by about 0.05.
    #[test]
    fn the_height_follows_the_step_to_the_crossing() {
        let mut fixture = Fixture::sized(20);
        let world = fixture.world(2);
        let map = world.map();
        let low = plane(map, 2);
        let (_, height) = map.dimensions();
        let point = [height as f32 - 0.5, 0.45, 2.0];
        assert!(low.below([point[0], point[1]]), "past the edge");
        let step = [-0.5, -0.5, 1.0];
        let line = Line { start: point, along: step };
        let t = line.crossing(&low).unwrap();
        assert!((-1.0..=0.0).contains(&t), "within the step: {t}");
        let (held, stood) = clip(map, point, step);
        assert!(!stood);
        assert_eq!(held[2], (X87::load(1.0) * t + 2.0).store(), "the height along the step");
        assert!(held[2] < 2.0, "back along a rising step");
    }
}
