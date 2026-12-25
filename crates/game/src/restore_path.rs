//! A complex unit's saved path into the port's (`EEComplexUnit::Restore` 005e191d step 2 and
//! step 6; `notes/saved-games-format.md` 4 step 6).
//!
//! The original keeps a unit's waypoints on a deque, pushed to the back nearest first
//! (`FUN_005ee4e6`), so the front is the waypoint it walks to; each entry is a point, its
//! cumulative length (`+0xc`, `FUN_005e8bac`, `crate::motion::path_lengths`) and the length
//! before it (`+0x10`). The record lists the deque from the front (`EEComplexUnit::Save`
//! 005e6c29 walks it from the start index `+0x88`), and the loader pushes each entry to the
//! back in that order (`FUN_0059844c`), so the file's first waypoint is the next (read in the
//! disassembly, 2026-11-28; an earlier reading had it reversed). The port keeps the
//! path nearest first from `Unit::waypoint_next`, at most `WAYPOINTS_MAX` waypoints, each a
//! tile; a point that is not its tile's centre is the goal's exact point (`Unit::snapped`,
//! `SnapLastWaypoint` 005ee3d2). With the path come the first entry's `+0x10`
//! (`Unit::waypoint_base`), the order code (`+0x330`, step 6) and whether the unit reached
//! the waypoint it walks to (`+0x33f`, step 6's fifth flag).
//!
//! A file with no waypoints leaves the path the unit's order planned: the original's unit
//! with a goal and an empty stack plans one when its script next asks, which the order's
//! entry already did. A path longer than `WAYPOINTS_MAX` keeps the rest in the world's table
//! ([`restore_beyond`]). Every waypoint keeps its point and height: a flier's, and a path with
//! two or more off their tiles' centres (one joined to the waypoints it met), as points
//! (`Unit::exact`), one such point alone as `Unit::snapped`.

use crate::restore_goals::tile_of;
use crate::units::{Unit, WAYPOINTS_MAX};
use crate::world::World;
use scenario::players_fields::ComplexUnit;

/// A path as the port's unit keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Path {
    waypoints: [(u16, u16); WAYPOINTS_MAX],
    count: u8,
    lengths: [f32; WAYPOINTS_MAX],
    base: f32,
    heights: [f32; WAYPOINTS_MAX],
    snapped: Option<(u8, f32, f32)>,
    /// The points of a flier (`crate::flight_path`), or of a path with several off their
    /// tiles' centres.
    points: Option<[(f32, f32); WAYPOINTS_MAX]>,
    order_code: u8,
    arrived: bool,
}

/// The position of the "reached" flag `+0x33f` among step 6's flags.
const ARRIVED_AT: usize = 4;

/// Whether `unit` flies a path of points (`crate::flight_path`): an airplane, an air animal or
/// a helicopter.
fn flier(world: &World<'_>, unit: &Unit) -> bool {
    use crate::physics::{Model, airborne, model};
    let class = world.class_of(unit).unit_class;
    let flies = airborne(class) || model(class) == Model::Helicopter;
    assert!(!flies || class > 0, "a unit class");
    flies
}

/// The record's path as the port keeps it; `None` when the record holds no waypoint, or one
/// off the map.
pub(crate) fn path_of(world: &World<'_>, unit: &Unit, saved: &ComplexUnit<'_>) -> Option<Path> {
    let total = saved.waypoints.count();
    if total == 0 || unit.held || !unit.alive {
        return None;
    }
    let flies = flier(world, unit);
    let kept = total.min(u32::try_from(WAYPOINTS_MAX).expect("a few"));
    let mut path = Path {
        waypoints: [(0, 0); WAYPOINTS_MAX],
        count: u8::try_from(kept).expect("at most WAYPOINTS_MAX"),
        lengths: [0.0; WAYPOINTS_MAX],
        base: 0.0,
        heights: [0.0; WAYPOINTS_MAX],
        snapped: None,
        points: None,
        order_code: u8::try_from(saved.state.half_330).unwrap_or(0),
        arrived: saved.state.flags[ARRIVED_AT] != 0,
    };
    // Front first in the file: the nearest is the first, and the port's first.
    let number = |value: f32| if value.is_finite() { value } else { 0.0 };
    let (mut points, mut off_centre) = ([(0.0, 0.0); WAYPOINTS_MAX], 0u32);
    for (at, waypoint) in saved.waypoints.iter().take(crate::map::index(kept)).enumerate() {
        let [x, y, z] = waypoint.point;
        let tile = if flies && x.is_finite() && y.is_finite() {
            world.waypoint_tile((x, y))
        } else {
            tile_of(world, x, y)?
        };
        points[at] = (x, y);
        path.waypoints[at] = tile;
        path.lengths[at] = number(waypoint.floats[0]);
        if at == 0 {
            path.base = number(waypoint.floats[1]);
        }
        path.heights[at] = number(z);
        let centre = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        if (x, y) != centre {
            off_centre += 1;
            path.snapped = Some((u8::try_from(at).expect("a slot"), x, y));
        }
    }
    if flies || off_centre > 1 {
        (path.points, path.snapped) = (Some(points), None);
    }
    assert!(usize::from(path.count) <= WAYPOINTS_MAX, "a path that fits");
    assert!(path.snapped.is_none_or(|(at, ..)| at < path.count), "a waypoint of the path");
    Some(path)
}

/// Gives `unit` the path, walking to its first waypoint.
pub(crate) fn apply(unit: &mut Unit, path: &Path) {
    unit.waypoints = path.waypoints;
    unit.waypoint_count = path.count;
    unit.waypoint_next = 0;
    unit.waypoint_lengths = path.lengths;
    unit.waypoint_base = path.base;
    unit.waypoint_heights = path.heights;
    unit.snapped = path.snapped;
    (unit.exact, unit.waypoint_points) =
        (path.points.is_some(), path.points.unwrap_or([(0.0, 0.0); WAYPOINTS_MAX]));
    unit.order_code = path.order_code;
    unit.arrived = path.arrived;
    (unit.waypoints_beyond, unit.length_beyond, unit.path_cut) = (0, 0.0, false);
    assert!(matches(unit, path), "the path given");
    assert!(unit.waypoints_left() == u32::from(path.count), "every waypoint ahead");
}

/// Gives unit `index`, walking the path [`apply`] gave it, the record's waypoints past its own
/// (`crate::unit_paths`), up to the first off the map.
pub(crate) fn restore_beyond(world: &mut World<'_>, index: u32, saved: &ComplexUnit<'_>) {
    let unit = world.units()[crate::map::index(index)];
    let own = usize::from(unit.waypoint_count);
    if own < WAYPOINTS_MAX {
        return;
    }
    let flies = flier(world, &unit);
    #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
    let mut points = [crate::unit_paths::Waypoint::default(); crate::paths::PATH_TILES];
    let mut count = 0usize;
    for (slot, waypoint) in points.iter_mut().zip(saved.waypoints.iter().skip(own)) {
        let [x, y, z] = waypoint.point;
        let length = waypoint.floats[0];
        let placed =
            if flies { x.is_finite() && y.is_finite() } else { tile_of(world, x, y).is_some() };
        if !placed || !length.is_finite() || length < 0.0 {
            break;
        }
        let z = if z.is_finite() { z } else { 0.0 };
        *slot = crate::unit_paths::Waypoint { point: [x, y, z], length };
        count += 1;
    }
    if count > 0 {
        world.keep_beyond(index, &points[..count]);
    }
    let after = &world.units()[crate::map::index(index)];
    assert!(usize::from(after.beyond()) <= count, "no more than the record's");
    assert!(after.waypoint_count == unit.waypoint_count, "its own as they were");
}

/// Whether `unit` walks the path from its start, bit for bit.
pub(crate) fn matches(unit: &Unit, path: &Path) -> bool {
    let count = usize::from(path.count);
    let bits = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
    let same = unit.waypoint_count == path.count
        && unit.waypoint_next == 0
        && unit.waypoints[..count] == path.waypoints[..count]
        && bits(&unit.waypoint_lengths[..count], &path.lengths[..count])
        && unit.waypoint_base.to_bits() == path.base.to_bits()
        && bits(&unit.waypoint_heights[..count], &path.heights[..count])
        && unit.snapped.map(|(at, x, y)| (at, x.to_bits(), y.to_bits()))
            == path.snapped.map(|(at, x, y)| (at, x.to_bits(), y.to_bits()))
        && unit.exact == path.points.is_some()
        && path.points.is_none_or(|points| unit.waypoint_points == points)
        && unit.order_code == path.order_code
        && unit.arrived == path.arrived;
    assert!(count <= WAYPOINTS_MAX, "a path that fits");
    assert!(!same || unit.waypoint_count == path.count, "a match has the path's length");
    same
}

#[cfg(test)]
mod tests {
    //! A saved path against `EEComplexUnit::Restore` 005e191d steps 2 and 6, in a fixture world:
    //! the deque is listed from its front, so the file's first waypoint is the next one.
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use scenario::persist::{Field, SignedList};
    use scenario::players_fields::Waypoint;

    fn waypoint(x: f32, y: f32, z: f32, length: f32) -> Waypoint {
        Waypoint { point: [x, y, z], floats: [length, 0.0] }
    }

    /// The saved unit holding `waypoints`, with step 6's order code and "reached" flag.
    fn saved<'a>(
        waypoints: &[Waypoint],
        buffer: &'a mut [u8],
        order_code: u16,
        arrived: u8,
    ) -> ComplexUnit<'a> {
        let mut saved = ComplexUnit::blank();
        saved.waypoints = SignedList::encode(waypoints, buffer).expect("a list");
        saved.state.half_330 = order_code;
        saved.state.flags[ARRIVED_AT] = arrived;
        saved
    }

    /// Checks that the file's first waypoint stays the port's first (`EEComplexUnit::Save`
    /// writes the deque from its front and `FUN_0059844c` pushes each entry to the back in file
    /// order, so the front, the one walked to, is the first), that each entry's length (`+0xc`)
    /// goes with its waypoint and the first's `+0x10` is the path's base, and that step 6's
    /// order code and fifth flag come with the path. A file holding no waypoint gives no path.
    #[test]
    fn the_files_first_waypoint_is_the_next() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let unit = *world.unit(id).unwrap();
        let mut list = [waypoint(6.5, 5.5, 0.0, 20.0), waypoint(9.5, 9.5, 0.0, 30.0)];
        list[0].floats[1] = 4.0;
        let mut buffer = [0u8; 40];
        let record = saved(&list, &mut buffer, 7, 1);
        let path = path_of(&world, &unit, &record).expect("a path");
        assert_eq!(&path.waypoints[..2], &[(6, 5), (9, 9)], "nearest first");
        assert_eq!(&path.lengths[..2], &[20.0, 30.0], "each length with its waypoint");
        assert_eq!(path.base, 4.0, "the front's +0x10");
        assert_eq!((path.count, path.order_code, path.arrived), (2, 7, true));
        assert_eq!(path.snapped, None, "tile centres snap to nothing");
        let mut empty = [0u8; 0];
        let none = saved(&[], &mut empty, 7, 1);
        assert_eq!(path_of(&world, &unit, &none), None, "no waypoint, no path");
    }

    /// A waypoint that is not its tile's centre is the goal's exact point
    /// (`SnapLastWaypoint` 005ee3d2), with its height; with several, as `FUN_0059844c` pushes
    /// them, every point stays.
    #[test]
    fn every_exact_point_is_kept() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let unit = *world.unit(id).unwrap();
        let list = [
            waypoint(2.5, 2.5, 0.0, 1.0),
            waypoint(7.5, 4.75, 0.5, 2.0),
            waypoint(9.25, 9.5, 0.0, 3.0),
        ];
        let mut buffer = [0u8; 40];
        let record = saved(&list[..2], &mut buffer, 0, 0);
        let path = path_of(&world, &unit, &record).expect("a path");
        assert_eq!((path.snapped, path.points), (Some((1, 7.5, 4.75)), None), "one alone");
        assert_eq!(&path.heights[..2], &[0.0, 0.5], "with its height");
        let mut buffer = [0u8; 60];
        let record = saved(&list, &mut buffer, 0, 0);
        let path = path_of(&world, &unit, &record).expect("a path");
        let points = path.points.expect("kept as points");
        assert_eq!(&points[..3], &[(2.5, 2.5), (7.5, 4.75), (9.25, 9.5)]);
        assert_eq!(path.snapped, None, "in one place only");
        assert!(!path.arrived);
    }

    /// A dead or held unit, or a waypoint off the map, gives no path.
    #[test]
    fn a_path_off_the_map_or_of_the_dead_is_refused() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let unit = *world.unit(id).unwrap();
        let mut buffer = [0u8; 20];
        let off = saved(&[waypoint(-0.5, 3.5, 0.0, 1.0)], &mut buffer, 0, 0);
        assert_eq!(path_of(&world, &unit, &off), None, "off the map");
        let mut buffer = [0u8; 20];
        let off = saved(&[waypoint(f32::NAN, 3.5, 0.0, 1.0)], &mut buffer, 0, 0);
        assert_eq!(path_of(&world, &unit, &off), None, "not a number");
        let mut buffer = [0u8; 20];
        let fine = saved(&[waypoint(3.5, 3.5, 0.0, 1.0)], &mut buffer, 0, 0);
        assert!(path_of(&world, &unit, &fine).is_some());
        let dead = Unit { alive: false, ..unit };
        assert_eq!(path_of(&world, &dead, &fine), None, "a dead unit");
        let held = Unit { held: true, ..unit };
        assert_eq!(path_of(&world, &held, &fine), None, "a unit another holds");
    }

    /// A path longer than [`WAYPOINTS_MAX`] keeps the nearest waypoints (the file's first); a
    /// length that is not a number reads as 0; every waypoint keeps its height.
    #[test]
    fn a_long_path_keeps_the_nearest_with_their_heights() {
        let mut fixture = Fixture::new();
        fixture.classes[1].flight_milliseconds = 30_000;
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let flier = *world.unit(id).unwrap();
        let ground = world.spawn(1, 2, 5.5, 7.5, None).unwrap();
        let ground = *world.unit(ground).unwrap();
        let total = WAYPOINTS_MAX + 2;
        let mut list = std::vec::Vec::new();
        for n in 0..total {
            let x = f32::from(u16::try_from(n % 12).unwrap()) + 0.5;
            let marker = f32::from(u16::try_from(n).unwrap());
            list.push(waypoint(x, 3.5, 40.0, marker));
        }
        list[0].floats[0] = f32::NAN;
        let mut buffer = std::vec![0u8; total * 20];
        let record = saved(&list, &mut buffer, 0, 0);
        let path = path_of(&world, &flier, &record).expect("a path");
        assert_eq!(usize::from(path.count), WAYPOINTS_MAX);
        assert_eq!(path.lengths[0], 0.0, "the first entry's length is no number");
        let last = f32::from(u16::try_from(WAYPOINTS_MAX - 1).unwrap());
        assert_eq!(path.lengths[WAYPOINTS_MAX - 1], last, "the two farthest are dropped");
        assert_eq!(path.heights[0], 40.0, "a flier keeps its height");
        let path = path_of(&world, &ground, &record).expect("a path");
        assert_eq!(path.heights, [40.0; WAYPOINTS_MAX], "and so does a walker");
        assert_eq!((path.points, path.snapped), (None, None), "on its tiles' centres");
    }

    /// `apply` gives a unit the path to walk from its start, and `matches` compares by bits.
    #[test]
    fn a_path_applied_is_a_path_matched() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let mut unit = *world.unit(id).unwrap();
        let list = [waypoint(6.25, 5.5, 0.0, 20.0), waypoint(9.5, 9.5, 0.0, 30.0)];
        let mut buffer = [0u8; 40];
        let record = saved(&list, &mut buffer, 3, 1);
        let path = path_of(&world, &unit, &record).expect("a path");
        assert!(!matches(&unit, &path), "not before");
        apply(&mut unit, &path);
        assert!(matches(&unit, &path));
        assert_eq!(unit.waypoints_left(), 2);
        assert_eq!((unit.order_code, unit.arrived), (3, true));
        unit.waypoint_lengths[0] = -0.0 + 20.5;
        assert!(!matches(&unit, &path), "a length that differs");
    }
}
