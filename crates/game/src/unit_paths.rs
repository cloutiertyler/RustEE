//! Whole paths: the waypoints a unit has left past the ones its record holds.
//!
//! The original keeps every waypoint of a path on the unit's deque (`+0x7c`, its count
//! `+0x8c`): `PushPathWaypoints` (005ee4e6) pushes each tile of a delivered path through
//! `PushWaypoint` (005e8bac), and neither has a bound. The port's unit record holds the next
//! [`WAYPOINTS_MAX`] and this table the rest, so the record every tick reads stays small. A
//! unit's own are topped up from the table as it walks ([`World::top_up_path`]), so while any
//! wait here it always has more than [`TOP_UP_AT`] of its own.
//!
//! A path here belongs to its unit as long as the unit counts waypoints past its own
//! ([`Unit::beyond`]): dropping the path (a count of 0) drops these too. Their room is taken
//! back when the table fills ([`World::sweep_paths`]), from the paths no unit counts. A path the
//! table has no room for then stops the game: cut short, its unit would plan again where the
//! original's walks on. Only a save from before this table holds a path cut short
//! ([`Unit::path_cut`]).

use crate::scalar::X87;
use crate::units::{Unit, WAYPOINTS_MAX};
use crate::world::World;

/// The waypoints all units keep past their own **[port]**. The most in use at once was over 65,533,
/// 528 units' (124 each), as six people sent their armies across a map 320 tiles wide in a game
/// with a population limit of 4,000: here 4,000 units have 131 each.
pub(crate) const POINTS_MAX: usize = 524_288;
/// The paths kept here at once **[port]**; the most in use in that game was 528.
pub(crate) const PATHS_MAX: usize = 16_384;
/// Own waypoints left at which a unit takes more: past what a local path reaches for, the
/// eighth ahead (`crate::behavior::repath`).
const TOP_UP_AT: usize = 8;

const _: () = assert!(TOP_UP_AT < WAYPOINTS_MAX, "room to take");
const _: () = assert!(crate::paths::PATH_TILES < POINTS_MAX, "the longest path fits");

/// One waypoint: its point and its cumulative length (`+0xc` of its deque entry).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Waypoint {
    pub point: [f32; 3],
    pub length: f32,
}

/// Where one path's points lie in the table.
#[derive(Clone, Copy, Debug)]
struct Kept {
    start: u32,
    count: u16,
}

/// Every path's waypoints past its unit's own (see the module).
#[derive(Debug)]
pub(crate) struct UnitPaths {
    points: [Waypoint; POINTS_MAX],
    used: u32,
    paths: [Kept; PATHS_MAX],
    /// The places of `paths` in use, in the order their points lie; then those free.
    order: [u16; PATHS_MAX],
    count: u16,
}

impl UnitPaths {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    #[allow(clippy::cast_possible_truncation, reason = "under PATHS_MAX")]
    pub(crate) const EMPTY: UnitPaths = UnitPaths {
        points: [Waypoint { point: [0.0; 3], length: 0.0 }; POINTS_MAX],
        used: 0,
        paths: [Kept { start: 0, count: 0 }; PATHS_MAX],
        order: {
            let mut order = [0u16; PATHS_MAX];
            let mut at = 0;
            while at < PATHS_MAX {
                order[at] = at as u16;
                at += 1;
            }
            order
        },
        count: 0,
    };

    /// Forgets every path; the places keep their order, which nothing reads.
    pub(crate) fn clear(&mut self) {
        (self.used, self.count) = (0, 0);
        assert!(self.order.iter().all(|at| usize::from(*at) < PATHS_MAX), "places");
        assert!(self.count == 0, "none kept");
    }

    /// Raises the first point kept at `place`.
    #[cfg(test)]
    pub(crate) fn nudge(&mut self, place: u16) {
        let kept = self.paths[usize::from(place)];
        assert!(kept.count > 0, "a path kept");
        self.points[crate::map::index(kept.start)].point[2] += 1.0;
        assert!(kept.start < self.used, "in use");
    }

    /// Whether a path of `count` points fits as the table stands.
    fn fits(&self, count: usize) -> bool {
        assert!(count > 0, "a path with points");
        assert!(crate::map::index(self.used) <= POINTS_MAX, "in the table");
        usize::from(self.count) < PATHS_MAX && crate::map::index(self.used) + count <= POINTS_MAX
    }

    /// Keeps `points`, which fit, and returns their place.
    fn keep(&mut self, points: &[Waypoint]) -> u16 {
        assert!(self.fits(points.len()), "room was made");
        let place = self.order[usize::from(self.count)];
        let start = crate::map::index(self.used);
        self.points[start..start + points.len()].copy_from_slice(points);
        let count = u16::try_from(points.len()).expect("a bounded path");
        self.paths[usize::from(place)] = Kept { start: self.used, count };
        (self.used, self.count) = (self.used + u32::from(count), self.count + 1);
        assert!(crate::map::index(self.used) <= POINTS_MAX, "in the table");
        place
    }

    /// The last `left` points kept at `place`, nearest first.
    fn ahead(&self, place: u16, left: u16) -> &[Waypoint] {
        let kept = self.paths[usize::from(place)];
        assert!(left <= kept.count, "no more than kept");
        let end = crate::map::index(kept.start) + usize::from(kept.count);
        assert!(end <= crate::map::index(self.used), "in use");
        &self.points[end - usize::from(left)..end]
    }
}

/// The length from `from` to `to` as `PushWaypoint` (005e8bac) takes it: `(dz² + dy²) + dx²`
/// stored as a double, its root stored.
pub(crate) fn segment(to: [f32; 3], from: [f32; 3]) -> f32 {
    let [dx, dy, dz] = [0, 1, 2].map(|at| X87::load(to[at]) - from[at]);
    let length = (dz * dz + dy * dy + dx * dx).sqrt().store();
    assert!(length >= 0.0, "a length");
    assert!(length.is_finite(), "between two points");
    length
}

/// A tile's centre at `height`.
pub(crate) fn centre((x, y): (u16, u16), height: f32) -> [f32; 3] {
    assert!(height.is_finite(), "a height");
    [f32::from(x) + 0.5, f32::from(y) + 0.5, height]
}

/// The tile under a waypoint's point.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
fn tile_under([x, y, _]: [f32; 3]) -> (u16, u16) {
    assert!(x >= 0.0 && y >= 0.0, "on the map");
    assert!(x < 512.0 && y < 512.0, "on the largest map");
    (x as u16, y as u16)
}

impl World<'_> {
    /// [`World::lay_points`] with each of `tiles` at its centre and its height.
    #[cfg(test)]
    pub(crate) fn lay_path(&mut self, index: u32, tiles: &[(u16, u16)], heights: &[f32]) {
        assert_eq!(tiles.len(), heights.len(), "a height each");
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut points = [[0.0f32; 3]; crate::paths::PATH_TILES];
        for ((point, tile), height) in points.iter_mut().zip(tiles).zip(heights) {
            *point = centre(*tile, *height);
        }
        self.lay_points(index, tiles, &points[..tiles.len()]);
        assert!(!self.units[crate::map::index(index)].exact, "tile centres");
    }

    /// Lays `points`, each on its tile of `tiles`, on unit `index` in place of its waypoints,
    /// nearest first (`PushPathWaypoints` 005ee4e6, the tiles refused already left out): the
    /// cumulative lengths run on from where the unit stands ([`crate::motion::path_lengths`]).
    /// A path of tile centres keeps its tiles alone; one with any point off its tile's centre
    /// keeps every point ([`Unit::exact`]).
    pub(crate) fn lay_points(&mut self, index: u32, tiles: &[(u16, u16)], points: &[[f32; 3]]) {
        assert_eq!(tiles.len(), points.len(), "a point each");
        assert!(tiles.len() <= crate::paths::PATH_TILES, "a bounded path");
        let own = tiles.len().min(WAYPOINTS_MAX);
        let unit = &mut self.units[crate::map::index(index)];
        unit.waypoints[..own].copy_from_slice(&tiles[..own]);
        unit.waypoint_heights = [0.0; WAYPOINTS_MAX];
        for (height, point) in unit.waypoint_heights.iter_mut().zip(&points[..own]) {
            *height = point[2];
        }
        unit.waypoint_count = u8::try_from(own).expect("small");
        (unit.waypoint_next, unit.waypoint_base) = (0, 0.0);
        (unit.snapped, unit.snapped_near) = (None, None);
        unit.exact =
            tiles.iter().zip(points).any(|(tile, point)| *point != centre(*tile, point[2]));
        if unit.exact {
            unit.waypoint_points = [(0.0, 0.0); WAYPOINTS_MAX];
            for (kept, point) in unit.waypoint_points.iter_mut().zip(&points[..own]) {
                *kept = (point[0], point[1]);
            }
        }
        (unit.waypoints_beyond, unit.length_beyond, unit.path_cut) = (0, 0.0, false);
        unit.waypoint_lengths = crate::motion::path_lengths(unit);
        if tiles.len() == own {
            return;
        }
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut rest = [Waypoint::default(); crate::paths::PATH_TILES];
        let mut before = points[own - 1];
        let mut length = unit.waypoint_lengths[own - 1];
        for (slot, &point) in rest.iter_mut().zip(&points[own..]) {
            length = (X87::load(length) + segment(point, before)).store();
            *slot = Waypoint { point, length };
            before = point;
        }
        self.keep_beyond(index, &rest[..tiles.len() - own]);
        assert!(self.units[crate::map::index(index)].waypoints_left() >= 1, "a path laid");
    }

    /// Every unit with waypoints past its own, or a path cut short, with those waypoints: what
    /// a save keeps of this table.
    pub(crate) fn long_paths(&self) -> impl Iterator<Item = (&Unit, &[Waypoint])> {
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(units.len() <= self.units.len(), "units in use");
        units
            .iter()
            .filter(|u| u.beyond() > 0 || (u.path_cut && u.waypoint_count > 0))
            .map(|unit| (unit, self.path_beyond(unit)))
    }

    /// What decides later play (`crate::world::fields`): the waypoints units count here.
    pub(crate) fn unit_paths_decide(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let paths = DecidedPaths(self);
        assert!(crate::map::index(self.unit_paths.used) <= POINTS_MAX, "in the table");
        paths
    }

    /// Gives unit `index`, whose own waypoints are full, `points` past them.
    pub(crate) fn keep_beyond(&mut self, index: u32, points: &[Waypoint]) {
        assert!(!points.is_empty(), "points past its own");
        assert!(self.units[crate::map::index(index)].beyond() == 0, "its old ones dropped");
        if !self.unit_paths.fits(points.len()) {
            self.sweep_paths();
        }
        assert!(
            self.unit_paths.fits(points.len()),
            "the units' paths are full: {} of {PATHS_MAX} paths, {} of {POINTS_MAX} points, {} more",
            self.unit_paths.count,
            self.unit_paths.used,
            points.len()
        );
        let place = self.unit_paths.keep(points);
        let unit = &mut self.units[crate::map::index(index)];
        (unit.beyond_place, unit.path_cut) = (place, false);
        unit.waypoints_beyond = u16::try_from(points.len()).expect("a bounded path");
        unit.length_beyond = points[points.len() - 1].length;
        assert!(usize::from(unit.beyond()) == points.len(), "counted with its own");
    }

    /// Takes back the room of every path no unit counts, the kept ones moved down in order.
    fn sweep_paths(&mut self) {
        let mut counted = [false; PATHS_MAX];
        for unit in self.units[..crate::map::index(self.unit_count)].iter() {
            if unit.beyond() > 0 {
                counted[usize::from(unit.beyond_place)] = true;
            }
        }
        let table = &mut *self.unit_paths;
        let (mut kept, mut to) = (0usize, 0usize);
        for at in 0..usize::from(table.count) {
            let place = table.order[at];
            if !counted[usize::from(place)] {
                continue;
            }
            let path = &mut table.paths[usize::from(place)];
            let from = crate::map::index(path.start);
            table.points.copy_within(from..from + usize::from(path.count), to);
            path.start = u32::try_from(to).expect("in the table");
            to += usize::from(path.count);
            table.order.swap(kept, at);
            kept += 1;
        }
        table.used = u32::try_from(to).expect("in the table");
        table.count = u16::try_from(kept).expect("a place each");
        assert!(to <= POINTS_MAX, "in the table");
        assert!(kept <= PATHS_MAX, "a place each");
    }

    /// The waypoints of `unit` past its own, nearest first.
    pub(crate) fn path_beyond(&self, unit: &Unit) -> &[Waypoint] {
        let left = unit.beyond();
        if left == 0 {
            return &[];
        }
        let ahead = self.unit_paths.ahead(unit.beyond_place, left);
        assert!(!ahead.is_empty(), "points ahead");
        assert!(ahead[ahead.len() - 1].length.to_bits() == unit.length_beyond.to_bits(), "its own");
        ahead
    }

    /// Waypoint `at` of those `unit` has left, the next the first: its point.
    pub(crate) fn waypoint_ahead(&self, unit: &Unit, at: u32) -> [f32; 3] {
        assert!(at < unit.waypoints_left(), "a waypoint left");
        let slot = usize::from(unit.waypoint_next) + crate::map::index(at);
        let own = usize::from(unit.waypoint_count);
        if slot >= own {
            return self.path_beyond(unit)[slot - own].point;
        }
        let (x, y) = unit.waypoint_point(slot);
        assert!(x.is_finite() && y.is_finite(), "a point");
        [x, y, unit.waypoint_heights[slot]]
    }

    /// The tile of waypoint `at` of those `unit` has left.
    pub(crate) fn waypoint_tile_ahead(&self, unit: &Unit, at: u32) -> (u16, u16) {
        assert!(at < unit.waypoints_left(), "a waypoint left");
        let slot = usize::from(unit.waypoint_next) + crate::map::index(at);
        let own = usize::from(unit.waypoint_count);
        let tile = if slot < own {
            unit.waypoints[slot]
        } else {
            let [x, y, _] = self.path_beyond(unit)[slot - own].point;
            self.waypoint_tile((x, y))
        };
        assert!(u32::from(tile.0) < self.map().side(), "on the map");
        tile
    }

    /// The tiles of every waypoint `unit` has left, nearest first, into `out`.
    pub(crate) fn tiles_ahead<'t>(
        &self,
        unit: &Unit,
        out: &'t mut [(u16, u16); crate::paths::PATH_TILES],
    ) -> &'t [(u16, u16)] {
        // A unit stopped with no waypoints may keep a stale `waypoint_next`.
        let to = usize::from(unit.waypoint_count);
        let own = &unit.waypoints[usize::from(unit.waypoint_next).min(to)..to];
        out[..own.len()].copy_from_slice(own);
        let beyond = self.path_beyond(unit);
        for (slot, waypoint) in out[own.len()..].iter_mut().zip(beyond) {
            *slot = self.waypoint_tile((waypoint.point[0], waypoint.point[1]));
        }
        let left = own.len() + beyond.len();
        assert!(left <= out.len(), "a bounded path");
        assert_eq!(left, crate::map::index(unit.waypoints_left()), "every one");
        &out[..left]
    }

    /// The points of every waypoint `unit` has left, nearest first, into `out`.
    pub(crate) fn points_ahead<'t>(
        &self,
        unit: &Unit,
        out: &'t mut [[f32; 3]; crate::paths::PATH_TILES],
    ) -> &'t [[f32; 3]] {
        let to = usize::from(unit.waypoint_count);
        let from = usize::from(unit.waypoint_next).min(to);
        for (slot, at) in out.iter_mut().zip(from..to) {
            let (x, y) = unit.waypoint_point(at);
            *slot = [x, y, unit.waypoint_heights[at]];
        }
        let beyond = self.path_beyond(unit);
        for (slot, waypoint) in out[to - from..].iter_mut().zip(beyond) {
            *slot = waypoint.point;
        }
        let left = to - from + beyond.len();
        assert!(left <= out.len(), "a bounded path");
        assert_eq!(left, crate::map::index(unit.waypoints_left()), "every one");
        &out[..left]
    }

    /// Where the path of `unit` ends, the tile of its last waypoint; none without one.
    pub(crate) fn last_tile(&self, unit: &Unit) -> Option<(u16, u16)> {
        let left = unit.waypoints_left();
        assert!(left <= u32::from(u16::MAX), "a bounded path");
        let end = left.checked_sub(1).map(|last| self.waypoint_tile_ahead(unit, last));
        assert!(end.is_some() == (left > 0), "an end while there is a path");
        end
    }

    /// Puts the last waypoint of unit `index` at the point `[x, y, z]` of its tile
    /// (`SnapLastWaypoint` 005ee3d2 pops it and pushes the point): its length measured again
    /// from the one before.
    pub(crate) fn move_path_end(&mut self, index: u32, [x, y, z]: [f32; 3]) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.waypoints_left() > 0, "a waypoint to move");
        let beyond = usize::from(unit.beyond());
        if beyond == 0 {
            let unit = &mut self.units[crate::map::index(index)];
            let last = usize::from(unit.waypoint_count) - 1;
            unit.waypoint_heights[last] = z;
            if unit.exact {
                unit.waypoint_points[last] = (x, y);
            } else if unit.waypoint_point(last) != (x, y) {
                unit.snapped = Some((unit.waypoint_count - 1, x, y));
            }
            unit.waypoint_lengths = crate::motion::path_lengths(unit);
            return;
        }
        let before = match beyond {
            1 => {
                let last = usize::from(unit.waypoint_count) - 1;
                let (bx, by) = unit.waypoint_point(last);
                let point = [bx, by, unit.waypoint_heights[last]];
                Waypoint { point, length: unit.waypoint_lengths[last] }
            }
            _ => self.path_beyond(&unit)[beyond - 2],
        };
        let kept = self.unit_paths.paths[usize::from(unit.beyond_place)];
        let last = crate::map::index(kept.start) + usize::from(kept.count) - 1;
        let end = &mut self.unit_paths.points[last];
        assert!(tile_under(end.point) == tile_under([x, y, 0.0]), "on its tile");
        let point = [x, y, z];
        let length = (X87::load(before.length) + segment(point, before.point)).store();
        *end = Waypoint { point, length };
        self.units[crate::map::index(index)].length_beyond = length;
    }

    /// Unit `index` moves on past the waypoint it reached or gave up (`PopReachedWaypoint`
    /// 005edcf4), its own waypoints topped up.
    pub(crate) fn next_waypoint(&mut self, index: u32) {
        let left = self.units[crate::map::index(index)].waypoints_left();
        self.units[crate::map::index(index)].pass_waypoint();
        self.top_up_path(index);
        let after = self.units[crate::map::index(index)].waypoints_left();
        assert_eq!(after, left.saturating_sub(1), "one fewer");
    }

    /// Tops unit `index`'s own waypoints up from the table once few are left.
    pub(crate) fn top_up_path(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let passed = usize::from(unit.waypoint_next);
        let own = usize::from(unit.waypoint_count).saturating_sub(passed);
        if unit.beyond() == 0 || own > TOP_UP_AT {
            return;
        }
        let taken = usize::from(unit.beyond()).min(WAYPOINTS_MAX - own);
        let mut points = [Waypoint::default(); WAYPOINTS_MAX];
        points[..taken].copy_from_slice(&self.path_beyond(&unit)[..taken]);
        let mut tiles = [(0u16, 0u16); WAYPOINTS_MAX];
        for (tile, waypoint) in tiles.iter_mut().zip(&points[..taken]) {
            *tile = self.waypoint_tile((waypoint.point[0], waypoint.point[1]));
        }
        let unit = &mut self.units[crate::map::index(index)];
        // The waypoints passed leave, the length before the first staying with it.
        if passed > 0 {
            unit.waypoint_base = unit.waypoint_lengths[passed - 1];
        }
        unit.waypoints.copy_within(passed.., 0);
        unit.waypoint_lengths.copy_within(passed.., 0);
        unit.waypoint_heights.copy_within(passed.., 0);
        unit.waypoint_points.copy_within(passed.., 0);
        let shift = |exact: Option<(u8, f32, f32)>| {
            let (at, x, y) = exact?;
            Some((at.checked_sub(unit.waypoint_next)?, x, y))
        };
        (unit.snapped, unit.snapped_near) = (shift(unit.snapped), shift(unit.snapped_near));
        for (slot, waypoint) in (own..).zip(&points[..taken]) {
            let tile = tiles[slot - own];
            unit.waypoints[slot] = tile;
            unit.waypoint_lengths[slot] = waypoint.length;
            unit.waypoint_heights[slot] = waypoint.point[2];
            if unit.exact {
                unit.waypoint_points[slot] = (waypoint.point[0], waypoint.point[1]);
            } else if waypoint.point != centre(tile, waypoint.point[2]) {
                let slot = u8::try_from(slot).expect("its own");
                unit.snapped_near = unit.snapped.or(unit.snapped_near);
                unit.snapped = Some((slot, waypoint.point[0], waypoint.point[1]));
            }
        }
        unit.waypoint_next = 0;
        unit.waypoint_count = u8::try_from(own + taken).expect("its own");
        unit.waypoints_beyond -= u16::try_from(taken).expect("its own");
        unit.waypoint_lengths[own + taken..].fill(0.0);
        unit.waypoint_heights[own + taken..].fill(0.0);
        unit.waypoint_points[own + taken..].fill((0.0, 0.0));
        assert!(unit.waypoints_left() > 0, "waypoints ahead");
        assert!(unit.beyond() == 0 || own + taken == WAYPOINTS_MAX, "filled while any wait");
    }
}

/// [`World::unit_paths_decide`]'s view of the table: each long path by its unit.
struct DecidedPaths<'w, 'a>(&'w World<'a>);

impl PartialEq for DecidedPaths<'_, '_> {
    fn eq(&self, other: &Self) -> bool {
        let ids = |world: &World<'_>| world.long_paths().count();
        let same = self.0.long_paths().map(|(u, p)| (u.id, p));
        ids(self.0) == ids(other.0) && same.eq(other.0.long_paths().map(|(u, p)| (u.id, p)))
    }
}

impl core::fmt::Debug for DecidedPaths<'_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_list().entries(self.0.long_paths().map(|(u, p)| (u.id, p))).finish()
    }
}

#[cfg(test)]
mod tests {
    //! A path longer than a unit's own waypoints is kept whole, against a plain list.
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    fn snake(length: u16) -> Vec<(u16, u16)> {
        // Row by row, twenty tiles each way, one step at a time.
        (0..length)
            .map(|at| {
                let (row, along) = (at / 20, at % 20);
                (20 + if row % 2 == 0 { along } else { 19 - along }, 22 + row)
            })
            .collect()
    }

    /// A path of 200 waypoints, its end at an exact point: every waypoint, length and the path
    /// left read as they would from one whole list, at each step of the walk.
    #[test]
    fn a_long_path_is_walked_whole() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let path = snake(200);
        world.lay_path(index, &path, &[0.0; 200]);
        let (x, y) = path[199];
        let end = (f32::from(x) + 0.25, f32::from(y) + 0.75);
        // The end's height counts in the length (`SnapLastWaypoint`).
        world.move_path_end(index, [end.0, end.1, 0.75]);
        let mut lengths = Vec::new();
        let (mut before, mut length) = ([20.5f32, 20.5, world.units()[0].z], 0.0f32);
        for (at, tile) in path.iter().enumerate() {
            let point = if at == 199 { [end.0, end.1, 0.75] } else { centre(*tile, 0.0) };
            length += segment(point, before);
            lengths.push(length);
            before = point;
        }
        for passed in 0..200u16 {
            let unit = world.units()[crate::map::index(index)];
            assert_eq!(unit.waypoints_left(), u32::from(200 - passed), "left after {passed}");
            let seen: Vec<_> =
                (0..unit.waypoints_left()).map(|at| world.waypoint_tile_ahead(&unit, at)).collect();
            assert_eq!(seen, path[usize::from(passed)..], "the tiles ahead");
            assert_eq!(world.last_tile(&unit), Some(path[199]));
            let last = world.waypoint_ahead(&unit, unit.waypoints_left() - 1);
            assert_eq!((last[0], last[1]), end, "the exact end");
            let done = if passed == 0 { 0.0 } else { lengths[usize::from(passed) - 1] };
            assert_eq!(unit.remaining_path_length(), lengths[199] - done, "after {passed}");
            world.next_waypoint(index);
        }
        assert_eq!(world.units()[0].waypoints_left(), 0, "walked");
    }

    /// A full table takes back the room of the paths dropped.
    #[test]
    fn a_full_table_takes_back() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let other = world.spawn(1, 1, 24.5, 20.5, None).unwrap();
        let (index, other) = (world.index_of(id).unwrap(), world.index_of(other).unwrap());
        let path = snake(200);
        world.lay_path(other, &path, &[0.0; 200]);
        for _ in 0..2 * POINTS_MAX / 184 {
            world.lay_path(index, &path, &[0.0; 200]);
            assert_eq!(world.units()[crate::map::index(index)].waypoints_left(), 200);
        }
        let kept = world.units()[crate::map::index(other)];
        assert_eq!(world.last_tile(&kept), Some(path[199]), "moved, not lost");
    }

    /// A path past what the units that walk leave room for stops the game: the original's deque
    /// takes it (`PushWaypoint` 005e8bac).
    #[test]
    #[should_panic(expected = "2849 of 16384 paths, 524216 of 524288 points, 184 more")]
    fn a_path_past_a_full_table_stops_the_game() {
        let mut fixture = Fixture::sized(32);
        fixture.make_room(4096);
        let mut world = fixture.world(1);
        let path = snake(200);
        for _ in 0..=2849 {
            let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.lay_path(index, &path, &[0.0; 200]);
        }
    }
}
