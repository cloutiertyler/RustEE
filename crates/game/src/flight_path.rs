//! Fliers' paths: the points a straight flight is cut into, kept as points.
//!
//! A flier searches no tiles. Its path is laid point by point: `AddFlightWaypoint_0061d72c`
//! takes a point and a height above the ground and pushes **that point** (`PushWaypoint`
//! 005e8bac) at the height over the lowest corner of its tile, and
//! `PlanStraightFlight_00621277` adds one for every point `GE3DPoint::InterpolateTo` (`lle`
//! 10026113) cuts the line into, the start left out, the end last **[sure]**. Nothing moves a
//! point to its tile's centre, drops two on one tile, or bounds their number, and a flight off
//! the map keeps its points out there. The port laid tiles until 2026-12-20, so every flier
//! flew from centre to centre; NeoEE's `neoee-29` shows the difference at tick 518 (two eagles
//! bound off the map).
//!
//! The airplanes' and air animals' plans pass 1 as the last argument: a point off the map takes
//! its height from the map's nearest tile (`RTSMap::TileAtPosition_005185ca`). The helicopters'
//! (00604cf9) and the runways' pass 0: a point off the map adds nothing, nor does one whose
//! tile lies on an edge line of the diamond (`PushWaypoint`'s own test).

use crate::scalar::X87;
use crate::unit_paths::{Waypoint, segment};
use crate::units::{Unit, WAYPOINTS_MAX};
use crate::world::World;

/// The most points a flight keeps **[port: the original's deque has no bound]**: past the
/// longest the data gives, an eagle's across the largest map, 0.9 of a tile apart, and the
/// longest seen, 444. A longer one stops the game.
const POINTS_MAX: usize = crate::paths::PATH_TILES;

/// A flight being laid: its points, each at its height.
pub(crate) struct FlightPath {
    points: [[f32; 3]; POINTS_MAX],
    count: usize,
}

impl FlightPath {
    #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
    pub(crate) const EMPTY: FlightPath = FlightPath { points: [[0.0; 3]; POINTS_MAX], count: 0 };

    pub(crate) fn points(&self) -> &[[f32; 3]] {
        assert!(self.count <= POINTS_MAX, "a bounded path");
        &self.points[..self.count]
    }

    /// `AddFlightWaypoint_0061d72c` and the `PushWaypoint` it ends in: `(x, y)` at `height`
    /// above its tile's lowest corner. A point off the map is kept when `nearest`, over the
    /// map's nearest tile; otherwise it adds nothing, and one on an edge line neither.
    pub(crate) fn add(
        &mut self,
        world: &World<'_>,
        (x, y): (f32, f32),
        height: f32,
        nearest: bool,
    ) {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let on_map = world.grid_tile((x, y));
        let kept = on_map.is_some_and(|tile| nearest || !world.map().edge_line(tile.0, tile.1));
        if !kept && !nearest {
            return;
        }
        let Some(tile) = on_map.or_else(|| world.nearest_tile((x, y))) else { return };
        assert!(self.count < POINTS_MAX, "a flight is full: all {POINTS_MAX} points");
        self.points[self.count] = [x, y, world.flight_waypoint_height(tile, height)];
        self.count += 1;
        assert!(self.count <= POINTS_MAX, "a bounded path");
    }

    /// `PlanStraightFlight_00621277` from `from` to `to`: every point at the class's flight
    /// height (`class+0x418`) but a short flight's, its end alone at the end's own height.
    ///
    /// The offset's length is taken level for the short test and with both heights for the
    /// cut, whose spacing `2 · top speed / angular speed` is asked of the getters
    /// (006212c3: twice the speed on the stack, over the angular speed, stored).
    pub(crate) fn straight(
        &mut self,
        world: &World<'_>,
        unit: &Unit,
        (from, to): ([f32; 3], [f32; 3]),
        nearest: bool,
    ) {
        assert!(from.iter().chain(&to).all(|v| v.is_finite()), "two points");
        if is_short((from[0], from[1]), (to[0], to[1])) {
            self.add(world, (to[0], to[1]), to[2], nearest);
            return;
        }
        let height = world.class_of(unit).flight.height;
        let rates = world.rates_of(unit);
        let (turning, top) = (rates.max_angular_velocity, rates.max_velocity);
        let spacing = if turning > 0.0 { (X87::load(top + top) / turning).store() } else { 0.0 };
        if spacing > 0.0 {
            // The first point is the start, which the original skips.
            for point in Interpolation::new(from, to, spacing).skip(1).take(POINTS_MAX + 1) {
                self.add(world, point, height, nearest);
            }
        }
        self.add(world, (to[0], to[1]), height, nearest);
        assert!(!nearest || self.count > 0, "the end at least");
    }
}

impl World<'_> {
    /// The map's tile nearest a point off it (`RTSMap::TileAtPosition_005185ca`).
    pub(crate) fn nearest_tile(&self, point: (f32, f32)) -> Option<(u32, u32)> {
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        let (x, y) = crate::closest_tile::closest_tile(self.map(), point);
        let tile = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        let found = self.map().tile(tile.0, tile.1).map(|_| tile);
        assert!(found.is_none_or(|(x, _)| x < self.map().side()), "on the map");
        found
    }

    /// The tile a waypoint at `point` stands on: its own, or the map's nearest for one off it.
    pub(crate) fn waypoint_tile(&self, point: (f32, f32)) -> (u16, u16) {
        let found = self.grid_tile(point).or_else(|| self.nearest_tile(point));
        let last = self.map().side() - 1;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held")]
        let held = |at: f32| (at.max(0.0) as u32).min(last);
        let tile = found.unwrap_or((held(point.0), held(point.1)));
        assert!(tile.0 <= last && tile.1 <= last, "on the grid");
        crate::physics::waypoint(tile)
    }

    /// An airplane's or air animal's straight flight from where it stands to `to`, its path
    /// replaced. True: such a flight always has its end.
    pub(crate) fn plan_flight(&mut self, index: u32, to: [f32; 3]) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let mut path = FlightPath::EMPTY;
        path.straight(self, &unit, ([unit.x, unit.y, unit.z], to), true);
        self.lay_flight(index, &path);
        let flier = self.units()[crate::map::index(index)];
        let left = flier.waypoints_left();
        assert_eq!(crate::map::index(left), path.count, "every point kept");
        left > 0
    }

    /// Lays `path` on flier `index` in place of its own, from its first point, with the path's
    /// lengths: the first [`WAYPOINTS_MAX`] on the unit, the rest in the world's table.
    pub(crate) fn lay_flight(&mut self, index: u32, path: &FlightPath) {
        let points = path.points();
        let own = points.len().min(WAYPOINTS_MAX);
        let mut tiles = [(0u16, 0u16); WAYPOINTS_MAX];
        for (tile, point) in tiles.iter_mut().zip(points) {
            *tile = self.waypoint_tile((point[0], point[1]));
        }
        let flier = self.unit_mut(index);
        (flier.waypoints, flier.waypoint_next, flier.exact) = (tiles, 0, true);
        flier.waypoint_count = u8::try_from(own).expect("small");
        (flier.waypoint_points, flier.waypoint_heights) =
            ([(0.0, 0.0); WAYPOINTS_MAX], [0.0; WAYPOINTS_MAX]);
        for (slot, point) in points.iter().take(own).enumerate() {
            flier.waypoint_points[slot] = (point[0], point[1]);
            flier.waypoint_heights[slot] = point[2];
        }
        (flier.snapped, flier.snapped_near, flier.waypoint_base) = (None, None, 0.0);
        (flier.waypoints_beyond, flier.length_beyond, flier.path_cut) = (0, 0.0, false);
        flier.waypoint_lengths = crate::motion::path_lengths(flier);
        if points.len() == own {
            return;
        }
        let mut length = flier.waypoint_lengths[own - 1];
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut rest = [Waypoint::default(); POINTS_MAX];
        for (slot, pair) in rest.iter_mut().zip(points[own - 1..].windows(2)) {
            length = (X87::load(length) + segment(pair[1], pair[0])).store();
            *slot = Waypoint { point: pair[1], length };
        }
        self.keep_beyond(index, &rest[..points.len() - own]);
        assert!(self.units()[crate::map::index(index)].waypoints_left() > 0, "a path laid");
    }

    /// Where an airplane that has left the ground flies (`FUN_005fb8e7`), at its flight height:
    /// a location's or an attacked ground's own point, an exploration's, a patrol point's
    /// tile's centre; an attacked unit's position, or its aim point for a class with a
    /// projectile. `None` without a goal.
    pub(crate) fn takeoff_aim(&self, unit: &Unit) -> Option<[f32; 3]> {
        use crate::behavior::Target;
        let class = self.class_of(unit);
        let place = match unit.goal.target {
            Target::Unit { .. } => {
                let target = self.target_body(unit)?;
                if !class.has_projectile() {
                    (target.x, target.y)
                } else {
                    let aim = self.struck_point(&target);
                    (aim[0], aim[1])
                }
            }
            Target::Ground { x, y, point } => {
                let point = self.ground_goal_point((x, y), point);
                (point[0], point[1])
            }
            // Slot 31 (0060f318), which off the grid too is the place's own centre.
            Target::Explore { x, y, .. } => crate::behavior::explore::place_centre((x, y)),
            _ => self.destination_point(unit, self.destination(unit)?).0,
        };
        assert!(place.0.is_finite() && place.1.is_finite(), "a point");
        Some([place.0, place.1, class.flight.height])
    }

    /// Where PrepareToMove flies an airplane (`EEUCAirplane::EnterAction` 005fbba0, case 8000)
    /// or an air animal (005fa9f2): an attack's aim point (`GetAimPoint_00633413`), or, for a
    /// target past the weapon's range (`stats+0x9c`, level), the attack's own destination,
    /// which an airplane asks only for a target that moves (its speed beyond ±0.0001); any
    /// other goal's destination (slot 2), an exploration's at the flight height. `None` when
    /// the goal leads nowhere.
    pub(crate) fn flight_aim(&mut self, index: u32) -> Option<[f32; 3]> {
        use crate::behavior::Target;
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        if let (Target::Unit { .. }, Some(target)) = (unit.goal.target, self.target_body(&unit)) {
            let aim = self.struck_point(&target);
            let bird = class.unit_class == crate::physics::AIR_ANIMAL;
            let moves = !(-MOVING..=MOVING).contains(&target.speed);
            let (dx, dy) = (X87::load(aim[0]) - unit.x, X87::load(aim[1]) - unit.y);
            let range = X87::load(class.range) * class.range;
            if !(bird || moves) || dy * dy + dx * dx <= range {
                return Some(aim);
            }
        }
        let tile = self.goal_destination_flying(index)?;
        let unit = self.units()[crate::map::index(index)];
        let ((x, y), height) = self.destination_point(&unit, tile);
        let height = match unit.goal.target {
            Target::Explore { .. } => class.flight.height,
            Target::Unit { .. } => unit.lead_height.unwrap_or(0.0),
            _ => height.unwrap_or(0.0),
        };
        assert!(x.is_finite() && y.is_finite(), "a point");
        assert!(height.is_finite(), "a height");
        Some([x, y, height])
    }
}

/// The speed past which an airplane's target counts as moving (`DAT_0082b140`, `DAT_00827ac0`).
const MOVING: f32 = f32::from_bits(0x38d1_b717);

/// A flight whose squared length is at most this squared is its end point alone
/// (`DAT_0083209c`, 0.01; `PlanStraightFlight_00621277`).
const FLIGHT_SHORT: f32 = 0.01;

/// Whether a flight from `from` to `end` is at most [`FLIGHT_SHORT`] long, which
/// `PlanStraightFlight_00621277` lays as its end point alone, at the end's own height: the
/// offset stored, its square (`GE3DVector::LengthSquared`, z 0) against the threshold's.
fn is_short(from: (f32, f32), end: (f32, f32)) -> bool {
    let (dx, dy) = ((X87::load(end.0) - from.0).store(), (X87::load(end.1) - from.1).store());
    let square = X87::load(dx) * dx + X87::load(dy) * dy + X87::load(0.0) * 0.0;
    let short = square <= X87::load(FLIGHT_SHORT) * FLIGHT_SHORT;
    assert!(!short || dx.abs() <= 0.02, "short in x");
    assert!(!short || dy.abs() <= 0.02, "short in y");
    short
}

/// The points `GE3DPoint::InterpolateTo` (`lle` 10026113) cuts a flight from `from` to `to`
/// into, `spacing` apart as it is asked. The offset, its height included, is stored and
/// normalized (`GEVector::Normalize` 10001a71: its length the double root of
/// `(x² + y²) + z²`, the reciprocal on the stack, each component stored), then scaled by the
/// spacing and stored, and the line's parameter for the end solved along x (or y when the
/// direction has no x) and stored (`GE3DLine::SolveForX` 10025b76). The parameter starts at 0
/// and grows by the spacing, stored, while its unrounded value is short of the end's; each
/// point is the direction times the stored parameter plus the start, stored
/// (`GE3DLine::GetPointAt` 10001f6d). Since the direction already has the spacing's length, the
/// points lie the spacing **squared** apart. The points' own heights go unused.
#[derive(Clone, Copy, Debug)]
struct Interpolation {
    origin: (f32, f32),
    direction: (f32, f32),
    spacing: f32,
    end: f32,
    along: X87,
    stored: f32,
}

impl Interpolation {
    /// The interpolation of a flight longer than [`FLIGHT_SHORT`].
    fn new(from: [f32; 3], to: [f32; 3], spacing: f32) -> Self {
        assert!(spacing > 0.0 && spacing.is_finite(), "a spacing");
        let [dx, dy, dz] = [0, 1, 2].map(|at| (X87::load(to[at]) - from[at]).store());
        let length = (X87::load(dx) * dx + X87::load(dy) * dy + X87::load(dz) * dz).sqrt();
        assert!(length > FLIGHT_SHORT, "the caller takes short flights as their end");
        let inverse = 1.0 / length;
        let unit = ((inverse * dx).store(), (inverse * dy).store());
        let direction =
            ((X87::load(unit.0) * spacing).store(), (X87::load(unit.1) * spacing).store());
        let end = if direction.0 != 0.0 {
            ((X87::load(to[0]) - from[0]) / direction.0).store()
        } else if direction.1 != 0.0 {
            ((X87::load(to[1]) - from[1]) / direction.1).store()
        } else {
            0.0
        };
        let origin = (from[0], from[1]);
        Self { origin, direction, spacing, end, along: X87::load(0.0), stored: 0.0 }
    }
}

impl Iterator for Interpolation {
    type Item = (f32, f32);

    fn next(&mut self) -> Option<(f32, f32)> {
        // A parameter that is no number ends the line too.
        let short = self.along < self.end;
        if !short {
            return None;
        }
        let (origin, direction, at) = (self.origin, self.direction, self.stored);
        let point = (
            (X87::load(direction.0) * at + origin.0).store(),
            (X87::load(direction.1) * at + origin.1).store(),
        );
        self.along = X87::load(at) + self.spacing;
        self.stored = self.along.store();
        assert!(self.stored >= at, "the parameter never goes back");
        Some(point)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A flight's points keep `InterpolateTo`'s stores: each equals the double computation
    /// stored where the engine stores, the direction already scaled by the spacing so that the
    /// points lie the spacing squared apart, strictly short of the end; and the stored
    /// parameter's sums differ from `k · spacing` for some spacing.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn flights_are_cut_the_spacing_squared_apart() {
        let (from, to) = ([3.3f32, 4.1, 0.0], [40.5f32, 21.5, 0.0]);
        let mut differing = 0u32;
        for step in 0..200u16 {
            let spacing = 1.7f32 + f32::from(step) * 0.013;
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let inverse =
                1.0 / (f64::from(dx) * f64::from(dx) + f64::from(dy) * f64::from(dy)).sqrt();
            let unit = ((inverse * f64::from(dx)) as f32, (inverse * f64::from(dy)) as f32);
            let direction = (
                (f64::from(unit.0) * f64::from(spacing)) as f32,
                (f64::from(unit.1) * f64::from(spacing)) as f32,
            );
            let end = ((f64::from(to[0]) - f64::from(from[0])) / f64::from(direction.0)) as f32;
            let points: Vec<(f32, f32)> = Interpolation::new(from, to, spacing).collect();
            let (mut expected, mut along, mut at) = (Vec::new(), 0.0f64, 0.0f32);
            while along < f64::from(end) {
                let x = (f64::from(direction.0) * f64::from(at) + f64::from(from[0])) as f32;
                let y = (f64::from(direction.1) * f64::from(at) + f64::from(from[1])) as f32;
                #[allow(clippy::cast_precision_loss, reason = "a few points")]
                let product = spacing * expected.len() as f32;
                differing += u32::from(at != product);
                expected.push((x, y));
                along = f64::from(at) + f64::from(spacing);
                at = along as f32;
            }
            assert_eq!(points, expected, "at spacing {spacing}");
            let (second, first) = (points[1], points[0]);
            let gap = (second.0 - first.0).hypot(second.1 - first.1);
            assert!((gap - spacing * spacing).abs() < 1.0e-3, "{gap} apart, not {spacing}");
        }
        assert!(differing > 0, "the stored sums show somewhere");
        // The length takes the heights in: a climb as high as the line is long packs the points
        // closer by the root of two, on the same level line.
        let spacing = 2.0;
        let gap = |rise: f32| {
            let mut line = Interpolation::new([3.0, 4.0, 1.0], [23.0, 4.0, 1.0 + rise], spacing);
            line.nth(1).unwrap().0 - 3.0
        };
        assert!((gap(0.0) - 4.0).abs() < 1.0e-5, "level: {}", gap(0.0));
        assert!((gap(20.0) - 8.0f32.sqrt()).abs() < 1.0e-5, "climbing: {}", gap(20.0));
    }

    /// An airplane taking off for a unit flies to where the unit stands when its class fires no
    /// projectile, whose record says so with 0 or -1, and to the unit's aim point when it does
    /// (005fba40; the class link 0062188d sets `class+0x3fc` above 0 only). NeoEE's fighter
    /// 040000a1 of deathmatch 1201, whose record holds -1, flew to the tank itself at 9,600.
    #[test]
    fn a_takeoff_without_a_projectile_aims_at_the_unit_itself() {
        for (projectile, at) in [(-1, (6.25, 6.75)), (0, (6.25, 6.75)), (3, (6.5, 6.5))] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].projectile = projectile;
            let mut world = fixture.world(3);
            // A target without a model of its own is aimed at over its tile's centre (00633413).
            let table = crate::models::Table::new(&[], &[], &[]);
            world.set_models(&table);
            let plane = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
            let target = world.spawn(1, 2, 6.25, 6.75, None).unwrap();
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).goal.target =
                crate::behavior::Target::Unit { id: target, tile: (6, 6) };
            let aim = world.takeoff_aim(world.unit(plane).unwrap()).expect("somewhere to fly");
            assert_eq!((aim[0], aim[1]), at, "projectile {projectile}");
            assert_eq!(aim[2], world.kind(0, 1).flight.height, "at its flight height");
        }
    }

    /// A bird sent off the map flies the line's own points, as `AddFlightWaypoint_0061d72c`
    /// keeps them: none moved to a tile's centre, two on one tile both kept, more than a unit's
    /// own sixteen, the last the goal itself, off the map, at the flight height over the
    /// nearest tile. A save keeps every one, to the bit.
    #[test]
    fn a_flight_keeps_its_points() {
        let sized = || {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let class = &mut fixture.classes[1];
            (class.unit_class, class.flight.height) = (crate::physics::AIR_ANIMAL, 2.0);
            (class.maximum_velocity, class.maximum_angular_velocity) = (1.0, 2.5);
            fixture
        };
        let mut fixture = sized();
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 20.25, 20.75, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = [20.5, -3.25, world.unit(id).unwrap().z];
        assert!(world.plan_flight(index, goal), "a flight");
        let unit = *world.unit(id).unwrap();
        // 0.8 squared apart over 24 tiles.
        assert_eq!(unit.waypoints_left(), 38, "every point and the end");
        let own: Vec<_> = (0..WAYPOINTS_MAX).map(|at| unit.waypoint_point(at)).collect();
        let beyond = world.path_beyond(&unit).to_vec();
        let points: Vec<_> =
            own.iter().copied().chain(beyond.iter().map(|w| (w.point[0], w.point[1]))).collect();
        let gaps = points.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1));
        assert!(gaps.take(points.len() - 2).all(|gap| (gap - 0.64).abs() < 1.0e-3), "as cut");
        let repeats = unit.waypoints.windows(2).filter(|pair| pair[0] == pair[1]).count();
        assert!(repeats > 0, "two points on one tile");
        let end = beyond.last().unwrap().point;
        assert_eq!((end[0], end[1]), (goal[0], goal[1]), "the goal itself, off the map");
        let under = world.nearest_tile((goal[0], goal[1])).unwrap();
        assert_eq!(end[2], world.flight_waypoint_height(under, 2.0), "over the nearest tile");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = sized();
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        let unit = *loaded.unit(id).unwrap();
        let kept: Vec<_> = (0..WAYPOINTS_MAX).map(|at| unit.waypoint_point(at)).collect();
        assert_eq!(kept, own, "its own points");
        assert_eq!(loaded.path_beyond(&unit), beyond, "and the rest");
        for _ in 0..40 {
            world.next_waypoint(index);
        }
        assert_eq!(world.units()[0].waypoints_left(), 0, "flown to the end");
    }
}
