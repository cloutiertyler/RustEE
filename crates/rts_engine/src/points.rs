//! Point sets of tiles as the engine keeps them for areas, towns and continents
//! (`U2DSparseArrayPointContainer`, `Low-Level Engine.dll` 1005f9be..10060443, and the
//! convex hull `U2DConvexHull<>` beside it; `notes/computer_players.md` 5.2.9).
//!
//! **The sparse set** **[sure, disassembled]**. The original keeps an array of columns, one per
//! x from the leftmost (`+0x14`) to the rightmost it has held, each null or a list of runs of
//! consecutive y in increasing order, merged as points arrive; `+0x18` counts the points.
//! `Create` sizes the array to the points' x extent exactly. The draw (`GetRandomPoint`
//! 100601c4) takes a column `U(0, columns − 1)`, up to sixteen times until one is not null;
//! in it a run `U(0, runs − 1)` and in that a y `U(first, last)`, every draw truncating
//! ([`crate::random::Random::integer_truncated`]). After sixteen empty columns it returns
//! the first point (`operator[](0)`: the lowest y of the leftmost column); an empty array
//! gives (0, 0). [`Columns`] is that layout as a view, so a set can live in whatever storage
//! its owner has (sorted points for a town, the map's labels for a continent).
//!
//! **The nearest point** (`GetClosestPoint` 100600ed) **[sure]**: the point itself when the
//! set holds it or is empty; otherwise the point of least squared distance, the list walked
//! from columns high x down and each column's y up, a tie going to the earlier, so to the
//! highest x and then the lowest y.
//!
//! **The hull** (`U2DConvexHull<>`, vtable 00825ddc): an area's outline, rebuilt from each
//! column's lowest and highest point (`GetOnlyExtremeEdgePoints`) by a Graham scan that keeps
//! left turns only (00417bb1), so its vertices run counter-clockwise in (x, y). Its box is the
//! points' extent (`SetFromPolygon` 0041636d, `FUN_004164ef`). It holds a point (`FUN_0040dda4`)
//! when the box does and every edge from vertex i − 1 to vertex i has the point on or left of
//! it (slot 11, 00416945, with the turn `FUN_00416ba8`); an empty hull holds nothing **[sure]**.
//! The scan (`FUN_004172b6`) runs on three points or more (fewer stay the hull as they are):
//! the pivot is the lowest y, the highest x among those (`FUN_00417a32` with
//! `IntPointCompareYThenX_00417aa4`, the candidate in ECX), swapped to the front; the rest are
//! sorted (`StdSort_Stride16_00417d79`) by the turn about the pivot (`FUN_00419015`: a point
//! before another when the pivot lies left of the step between them, so counter-clockwise),
//! and of two in line with the pivot the nearer is flagged (`FUN_0041904a`) and dropped
//! (`CompactUnflaggedEntries_Stride16_00417ac6`); the scan pops every turn below 1. So the
//! vertices are the strict convex hull's, counter-clockwise from the pivot. The port builds
//! them with a monotone chain and turns the cycle to start at the pivot, as the centroid's
//! running sums and the nearest vertex's ties feel the start.

use crate::random::Random;
use crate::scalar::X87;

/// Tries the draw makes for a column that is not null (`local_8` = 0xf, counted down to −1).
pub const COLUMN_TRIES: u32 = 16;

/// A sparse point set's layout as the original's container holds it.
pub trait Columns {
    /// The leftmost column's x (`+0x14`) and how many columns the array spans.
    fn span(&self) -> (i32, u32);
    /// How many runs column `x` holds; 0 for a null column.
    fn run_count(&self, x: i32) -> u32;
    /// Run `k` of column `x`, from low y: its first and last y, inclusive.
    fn run(&self, x: i32, k: u32) -> (i32, i32);
}

/// A random point of `set` (`GetRandomPoint` 100601c4 over `GetRandomPoint` 1005faf4 of the
/// column's list), (0, 0) for an empty array.
pub fn random_point<C: Columns>(set: &C, random: &mut Random) -> (i32, i32) {
    let (base, columns) = set.span();
    if columns == 0 {
        return (0, 0);
    }
    assert!(columns < 1 << 24, "spans the draw keeps exact");
    assert!(i64::from(base) + i64::from(columns) <= i64::from(i32::MAX), "columns fit x");
    let high = i32::try_from(columns - 1).expect("checked above");
    for _ in 0..COLUMN_TRIES {
        let x = base + random.integer_truncated(0, high);
        let runs = set.run_count(x);
        if runs > 0 {
            let k = random.integer_truncated(0, i32::try_from(runs - 1).expect("bounded"));
            let (first, last) = set.run(x, u32::try_from(k).expect("not negative"));
            assert!(first <= last, "a run holds a point");
            let point = (x, random.integer_truncated(first, last));
            assert!(point.1 >= first && point.1 <= last, "inside the run");
            return point;
        }
    }
    first_point(set)
}

/// The set's first point (`operator[](0)` 10060443): the lowest y of the leftmost column that
/// is not null; (0, 0) when every column is.
pub fn first_point<C: Columns>(set: &C) -> (i32, i32) {
    let (base, columns) = set.span();
    assert!(columns < 1 << 24, "a bounded array");
    for column in 0..columns {
        let x = base + i32::try_from(column).expect("bounded");
        if set.run_count(x) > 0 {
            let (first, last) = set.run(x, 0);
            assert!(first <= last, "a run holds a point");
            return (x, first);
        }
    }
    (0, 0)
}

/// Sorted, distinct points, by x then y: a set built fresh (`Create`), whose array spans its
/// points' x extent exactly.
#[derive(Clone, Copy, Debug)]
pub struct Sorted<'a> {
    points: &'a [(i32, i32)],
}

impl<'a> Sorted<'a> {
    /// `points` must be sorted by (x, y) and distinct.
    pub fn new(points: &'a [(i32, i32)]) -> Sorted<'a> {
        assert!(points.windows(2).all(|w| w[0] < w[1]), "sorted and distinct");
        assert!(u32::try_from(points.len()).is_ok(), "a bounded set");
        Sorted { points }
    }

    pub fn points(&self) -> &'a [(i32, i32)] {
        assert!(u32::try_from(self.points.len()).is_ok(), "a bounded set");
        assert!(self.points.first() <= self.points.last(), "sorted");
        self.points
    }

    /// The points of column `x`.
    fn column(&self, x: i32) -> &'a [(i32, i32)] {
        let start = self.points.partition_point(|p| p.0 < x);
        let end = self.points.partition_point(|p| p.0 <= x);
        assert!(start <= end, "an ordered slice");
        let column = &self.points[start..end];
        assert!(column.iter().all(|p| p.0 == x), "one column");
        column
    }

    /// Whether the set holds `point` (`Contains` 1005fd86).
    pub fn contains(&self, point: (i32, i32)) -> bool {
        let found = self.points.binary_search(&point).is_ok();
        assert!(!found || self.points.first() <= Some(&point), "not before the first");
        assert!(!found || !self.points.is_empty(), "found in a set with points");
        found
    }

    /// `GetClosestPoint` (100600ed): `point` itself when held or the set is empty, else the
    /// nearest point, a tie going to the highest x and then the lowest y.
    pub fn closest(&self, point: (i32, i32)) -> (i32, i32) {
        if self.points.is_empty() || self.contains(point) {
            return point;
        }
        let mut best = self.points[0];
        let mut best_squared = squared(best, point);
        for p in &self.points[1..] {
            let s = squared(*p, point);
            // The list runs from high x down and each column's y up; the earliest of equal
            // distance wins.
            if s < best_squared || (s == best_squared && (p.0 > best.0)) {
                (best, best_squared) = (*p, s);
            }
        }
        assert!(self.contains(best), "a point of the set");
        assert!(best_squared > 0, "not the point itself");
        assert!(best_squared <= squared(self.points[0], point), "no farther than the first");
        best
    }
}

impl Columns for Sorted<'_> {
    fn span(&self) -> (i32, u32) {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return (0, 0);
        };
        let columns = u32::try_from(last.0 - first.0 + 1).expect("sorted by x");
        assert!(first <= last, "sorted");
        assert!(columns > 0, "a column at least");
        (first.0, columns)
    }

    fn run_count(&self, x: i32) -> u32 {
        let column = self.column(x);
        assert!(column.windows(2).all(|w| w[0].1 < w[1].1), "a column runs up");
        let breaks = column.windows(2).filter(|w| w[1].1 != w[0].1 + 1).count();
        let runs = if column.is_empty() { 0 } else { breaks + 1 };
        assert!(runs <= column.len(), "a run holds a point");
        u32::try_from(runs).expect("bounded")
    }

    fn run(&self, x: i32, k: u32) -> (i32, i32) {
        let column = self.column(x);
        assert!(!column.is_empty(), "a run of a column with points");
        assert!(k < u32::try_from(column.len()).expect("bounded"), "a run past the points");
        let mut run = 0u32;
        let mut first = column.first().map_or(0, |p| p.1);
        for (i, p) in column.iter().enumerate() {
            let ends = column.get(i + 1).is_none_or(|n| n.1 != p.1 + 1);
            if ends {
                if run == k {
                    assert!(first <= p.1, "a run runs up");
                    return (first, p.1);
                }
                run += 1;
                first = column.get(i + 1).map_or(0, |n| n.1);
            }
        }
        panic!("run {k} of column {x} past its {run} runs");
    }
}

/// The squared distance between two points (`FUN_100605bf`, `IntPointSquaredDistance`).
pub fn squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    let squared = dx * dx + dy * dy;
    assert!(squared >= 0, "a square");
    assert!(squared >= dx * dx, "both terms count");
    squared
}

/// The turn of `point` against the edge from `previous` to `vertex` (`FUN_00416ba8`, `this`
/// the point): the sign of `(p.y − v.y)(b.x − v.x) − (b.y − v.y)(p.x − v.x)`, exact (`fild`
/// of tile differences).
fn turn(point: (i32, i32), vertex: (i32, i32), previous: (i32, i32)) -> i64 {
    let (px, py) = (i64::from(point.0 - vertex.0), i64::from(point.1 - vertex.1));
    let (bx, by) = (i64::from(previous.0 - vertex.0), i64::from(previous.1 - vertex.1));
    assert!(px.abs() < 1 << 24 && py.abs() < 1 << 24, "tile differences");
    assert!(bx.abs() < 1 << 24 && by.abs() < 1 << 24, "tile differences");
    let value = py * bx - by * px;
    value.signum()
}

/// A convex hull: its vertices counter-clockwise and its box, `(x_min, y_min, x_max, y_max)`.
#[derive(Clone, Copy, Debug)]
pub struct Hull<'a> {
    vertices: &'a [(i32, i32)],
    bounds: (i32, i32, i32, i32),
}

impl<'a> Hull<'a> {
    /// The hull of `set`'s points, its vertices into `vertices`, which needs one entry more than
    /// the set has points (the chain's scratch): counter-clockwise from the lowest y (the
    /// highest x among those) for three points or more, else the points themselves.
    pub fn of(set: &Sorted<'_>, vertices: &'a mut [(i32, i32)]) -> Hull<'a> {
        let points = set.points();
        assert!(vertices.len() > points.len(), "room for every vertex and the scratch");
        let count = chain(points, vertices);
        // The original's cycle starts at its pivot (00417a32); fewer than three points are
        // left as they came (004172b6 does nothing for them).
        if points.len() >= 3 {
            let pivot = (0..count)
                .min_by_key(|&at| (vertices[at].1, core::cmp::Reverse(vertices[at].0)))
                .expect("three points make at least two vertices");
            vertices[..count].rotate_left(pivot);
            assert!(vertices[..count].iter().all(|v| v.1 >= vertices[0].1), "the lowest first");
        }
        let bounds = points.iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, p| {
            (b.0.min(p.0), b.1.min(p.1), b.2.max(p.0), b.3.max(p.1))
        });
        assert!(count <= points.len(), "vertices are points");
        assert!(count > 0 || points.is_empty(), "a hull of a set with points");
        Hull { vertices: &vertices[..count], bounds }
    }

    pub fn vertices(&self) -> &'a [(i32, i32)] {
        assert!(u32::try_from(self.vertices.len()).is_ok(), "bounded");
        assert!(self.vertices.is_empty() || self.bounds.0 <= self.bounds.2, "a box");
        self.vertices
    }

    /// The box, `(x_min, y_min, x_max, y_max)`; meaningless for an empty hull.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        assert!(self.vertices.is_empty() || self.bounds.0 <= self.bounds.2, "x ordered");
        assert!(self.vertices.is_empty() || self.bounds.1 <= self.bounds.3, "y ordered");
        self.bounds
    }

    /// The vertices' mean (`U2DPolygon::ComputeCentroid` 004161b8, disassembled), which the
    /// area keeps at `+0x44` (the polygon's `+0x24`): the vertices from the last to the first,
    /// `x / n` added to an `x` sum kept on the stack and `y / n` to a `y` sum stored as `f32`
    /// each time, both truncated (`_ftol`); (0, 0) for an empty hull.
    pub fn centroid(&self) -> (i32, i32) {
        let count = i32::try_from(self.vertices.len()).expect("a bounded hull");
        let n = X87::load_double(f64::from(count));
        let mut x = X87::load_double(0.0);
        let mut y = 0.0f32;
        for &(vx, vy) in self.vertices.iter().rev() {
            x = X87::load_double(f64::from(vx)) / n + x;
            y = (X87::load_double(f64::from(vy)) / n + X87::load(y)).store();
        }
        let centroid = (x.truncate(), X87::load(y).truncate());
        assert!(count > 0 || centroid == (0, 0), "an empty hull's mean is the origin");
        assert!(
            count == 0 || (self.bounds.0 - 1 <= centroid.0 && centroid.0 <= self.bounds.2),
            "inside the box, give or take the truncation"
        );
        centroid
    }

    /// Whether the hull holds `point` (`FUN_0040dda4`: the box, then slot 11).
    pub fn contains(&self, point: (i32, i32)) -> bool {
        let (x_min, y_min, x_max, y_max) = self.bounds;
        let boxed = point.0 >= x_min && point.0 <= x_max && point.1 >= y_min && point.1 <= y_max;
        let n = self.vertices.len();
        let inside = boxed
            && n > 0
            && (0..n).all(|i| turn(point, self.vertices[i], self.vertices[(i + n - 1) % n]) <= 0);
        assert!(!inside || boxed, "inside the box");
        assert!(!inside || n > 0, "an empty hull holds nothing");
        inside
    }
}

impl<'a> Hull<'a> {
    /// A hull kept from an earlier build: its vertices counter-clockwise (any rotation) and its
    /// box. An area keeps its hull while points join it without a rebuild (a town's merge,
    /// `EETown::Merge` 004a6ace), so the kept hull may no longer be its set's.
    pub fn kept(vertices: &'a [(i32, i32)], bounds: (i32, i32, i32, i32)) -> Hull<'a> {
        assert!(vertices.is_empty() || bounds.0 <= bounds.2, "x ordered");
        assert!(vertices.is_empty() || bounds.1 <= bounds.3, "y ordered");
        Hull { vertices, bounds }
    }
}

/// A sorted set held in an array that spans more columns than its points reach: the
/// container's `+0x14` and column count kept as `Insert` grew them (`ExpandArrayForPoint`
/// 1005fe9c) while `Remove` (1006039d) left them, so the draw's column range is the array's.
#[derive(Clone, Copy, Debug)]
pub struct Spanned<'a> {
    set: Sorted<'a>,
    base: i32,
    columns: u32,
}

impl<'a> Spanned<'a> {
    /// `set` held in the columns from `base`, `columns` of them, which cover every point.
    pub fn new(set: Sorted<'a>, base: i32, columns: u32) -> Spanned<'a> {
        let points = set.points();
        let end = i64::from(base) + i64::from(columns);
        assert!(points.iter().all(|p| p.0 >= base && i64::from(p.0) < end), "inside the span");
        assert!(columns > 0 || points.is_empty(), "points need columns");
        Spanned { set, base, columns }
    }
}

impl Columns for Spanned<'_> {
    fn span(&self) -> (i32, u32) {
        assert!(self.columns > 0 || self.set.points().is_empty(), "points need columns");
        assert!(self.columns < 1 << 24, "a bounded array");
        (self.base, self.columns)
    }

    fn run_count(&self, x: i32) -> u32 {
        let runs = self.set.run_count(x);
        assert!(runs == 0 || x >= self.base, "a held column inside the span");
        assert!(runs == 0 || i64::from(x) < i64::from(self.base) + i64::from(self.columns));
        runs
    }

    fn run(&self, x: i32, k: u32) -> (i32, i32) {
        let run = self.set.run(x, k);
        assert!(x >= self.base, "a held column inside the span");
        assert!(run.0 <= run.1, "a run holds a point");
        run
    }
}

/// Andrew's monotone chain over sorted points, counter-clockwise, collinear points dropped;
/// returns the vertex count.
fn chain(points: &[(i32, i32)], out: &mut [(i32, i32)]) -> usize {
    let cross = |o: (i32, i32), a: (i32, i32), b: (i32, i32)| {
        (i64::from(a.0 - o.0)) * i64::from(b.1 - o.1) - i64::from(a.1 - o.1) * i64::from(b.0 - o.0)
    };
    if points.len() < 3 {
        out[..points.len()].copy_from_slice(points);
        return points.len();
    }
    // The lower chain left to right, then the upper chain right to left, each popping
    // non-left turns; the scratch holds at most one point more than the input.
    let mut n = 0usize;
    for pass in 0..2 {
        let floor = n;
        for i in 0..points.len() {
            let p = if pass == 0 { points[i] } else { points[points.len() - 1 - i] };
            while n >= floor + 2 && cross(out[n - 2], out[n - 1], p) <= 0 {
                n -= 1;
            }
            out[n] = p;
            n += 1;
        }
        // Each chain's last point starts the other.
        n -= 1;
    }
    let count = n;
    assert!(count <= points.len(), "vertices are points");
    assert!(count >= 2 || points.len() < 2, "distinct points span a segment");
    count
}

#[cfg(test)]
mod tests {
    use super::{Columns, Hull, Sorted, first_point, random_point};
    use crate::random::Random;

    /// A set of two columns three apart (x 2: y 1..=3 and 7; x 5: y 4) spans four columns, two
    /// null; its runs are as merged; every draw lands on a held point, through the null
    /// columns' retries, and two generators from one seed draw the same points.
    #[test]
    fn draws_land_on_points_and_repeat() {
        let points = [(2, 1), (2, 2), (2, 3), (2, 7), (5, 4)];
        let set = Sorted::new(&points);
        assert_eq!(set.span(), (2, 4));
        assert_eq!((set.run_count(2), set.run_count(3), set.run_count(5)), (2, 0, 1));
        assert_eq!((set.run(2, 0), set.run(2, 1), set.run(5, 0)), ((1, 3), (7, 7), (4, 4)));
        assert_eq!(first_point(&set), (2, 1), "the leftmost column's lowest");
        let (mut a, mut b) = (Random::new(9), Random::new(9));
        for _ in 0..200 {
            let point = random_point(&set, &mut a);
            assert!(set.contains(point), "{point:?} is held");
            assert_eq!(point, random_point(&set, &mut b), "the same draws");
        }
        assert_eq!(random_point(&Sorted::new(&[]), &mut a), (0, 0), "empty");
    }

    /// The nearest point is the point itself when held; else the nearest, a tie going to the
    /// higher x and then to the lower y.
    #[test]
    fn the_nearest_point_breaks_ties_as_the_list_runs() {
        let points = [(0, 0), (0, 4), (4, 0), (4, 4)];
        let set = Sorted::new(&points);
        assert_eq!(set.closest((4, 4)), (4, 4), "held");
        assert_eq!(set.closest((2, 2)), (4, 0), "four at equal distance: high x, low y");
        assert_eq!(set.closest((1, 2)), (0, 0), "two at equal distance: low y");
        assert_eq!(set.closest((3, 4)), (4, 4));
    }

    /// The hull of a square's corners and its centre holds its edges and inside, not past
    /// them; a segment holds only its line; one point holds itself.
    #[test]
    fn hulls_hold_their_closed_region() {
        let points = [(0, 0), (0, 4), (2, 2), (4, 0), (4, 4)];
        let mut vertices = [(0, 0); 6];
        let hull = Hull::of(&Sorted::new(&points), &mut vertices);
        assert_eq!(hull.vertices(), &[(4, 0), (4, 4), (0, 4), (0, 0)], "from the pivot");
        assert_eq!(hull.bounds(), (0, 0, 4, 4));
        for p in [(0, 0), (2, 0), (1, 3), (4, 4), (2, 2)] {
            assert!(hull.contains(p), "{p:?} inside or on the edge");
        }
        assert!(!hull.contains((5, 2)) && !hull.contains((-1, 0)), "outside");
        let line = [(1, 1), (2, 2), (3, 3)];
        let mut vertices = [(0, 0); 4];
        let segment = Hull::of(&Sorted::new(&line), &mut vertices);
        assert_eq!(segment.vertices(), &[(1, 1), (3, 3)]);
        assert!(segment.contains((2, 2)) && !segment.contains((1, 2)), "the line only");
        let mut vertices = [(0, 0); 2];
        let one = Hull::of(&Sorted::new(&[(5, 6)]), &mut vertices);
        assert!(one.contains((5, 6)) && !one.contains((5, 7)));
        let mut none = [(0, 0); 1];
        assert!(!Hull::of(&Sorted::new(&[]), &mut none).contains((0, 0)), "empty");
    }

    /// A set whose array spans more columns than its points (x 5 only, held in columns 2 to 9)
    /// draws its column over the whole array: the draws differ from the exact set's, still land
    /// on its points, and an all-null draw falls back to the first point. A kept hull holds
    /// what the fresh one does.
    #[test]
    fn a_wider_array_draws_over_its_columns() {
        use super::Spanned;
        let points = [(5, 1), (5, 2)];
        let set = Sorted::new(&points);
        let wide = Spanned::new(set, 2, 8);
        assert_eq!((wide.span(), set.span()), ((2, 8), (5, 1)));
        assert_eq!((wide.run_count(3), wide.run_count(5)), (0, 1));
        let mut a = Random::new(4);
        let mut differed = false;
        for _ in 0..50 {
            let mut exact = a;
            let point = random_point(&wide, &mut a);
            assert!(set.contains(point), "{point:?} is held");
            random_point(&set, &mut exact);
            differed |= a.state() != exact.state();
        }
        assert!(differed, "the null columns' retries draw more");
        let mut vertices = [(0, 0); 3];
        let fresh = Hull::of(&set, &mut vertices);
        let kept = Hull::kept(fresh.vertices(), fresh.bounds());
        assert!(kept.contains((5, 1)) && !kept.contains((4, 1)), "the same region");
    }

    /// The centroid (`ComputeCentroid` 004161b8) sums `v / n` from the last vertex. The
    /// triangle (1, 1), (4, 1), (1, 4) starts at its pivot (4, 1) (`FUN_00417a32`: the lowest
    /// y, the highest x among those), so the `x` sum on the stack is 1/3 + 1/3 + 4/3 = 2.0,
    /// where the cycle from (1, 1) would give 1/3 + 4/3 + 1/3 = 1.9999999999999998, truncated
    /// to 1: the start shows. The `y` sum, stored as `f32` after each step, reaches 2.0. A
    /// kept hull's own order is summed as it is. A square's mean is its middle; an empty
    /// hull's (0, 0).
    #[test]
    fn centroids_truncate_the_running_sums() {
        let points = [(1, 1), (1, 4), (4, 1)];
        let mut vertices = [(0, 0); 4];
        let hull = Hull::of(&Sorted::new(&points), &mut vertices);
        assert_eq!(hull.vertices(), &[(4, 1), (1, 4), (1, 1)], "counter-clockwise from (4, 1)");
        assert_eq!(hull.centroid(), (2, 2));
        let other = [(1, 1), (4, 1), (1, 4)];
        assert_eq!(Hull::kept(&other, hull.bounds()).centroid(), (1, 2), "from (1, 1)");
        let square = [(0, 0), (0, 4), (4, 0), (4, 4)];
        let mut vertices = [(0, 0); 5];
        assert_eq!(Hull::of(&Sorted::new(&square), &mut vertices).centroid(), (2, 2));
        let mut none = [(0, 0); 1];
        assert_eq!(Hull::of(&Sorted::new(&[]), &mut none).centroid(), (0, 0));
    }
}
