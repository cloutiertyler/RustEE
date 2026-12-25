//! A town's tiles as an area lists them (`EESMArea::GetTiles` 005aa1e1, kind 2): each town
//! holding the area's anchor fills its kept hull row by row (`EEAIArea::GetTiles` 004115eb),
//! the rows found by tracing the hull's edges through the grid
//! (`U2DConvexHull::TraceEdges_00416530`, the hull's slot 14, and slot 15 at 0041660a), read
//! from the disassembly.
//!
//! 1. **The edges.** Each vertex in the hull's order to the next, the last back to the first, as
//!    a line from the vertex (its coordinates as floats, height 0) along the difference to the
//!    next. A hull of one vertex traces one edge of no length.
//! 2. **The walk.** An edge starts in the cell of its start and ends in the cell of its end
//!    (`GE3DLine::GetPointAt(1.0)`), each coordinate truncated (`_ftol`) and one less when it is
//!    not above 0, so a vertex on row or column 0 starts in −1. It steps x by the sign of its x
//!    direction (+1 for 0) and y by that of its y direction. In each cell it records the cell
//!    in its row's run (a `std::map` keyed by y, each entry the least and greatest x), then
//!    asks where the edge crosses the vertical line `x + 1` (moving right or straight) or `x`
//!    (moving left), as a parameter over the row from `y` (`GE3DLine::IntersectsIn2D` against
//!    the line from `(x', y)` along `(0, 1)`, in double precision, the parameter stored as a
//!    float): within −0.00001 to 1.0001 (`DAT_00825e68`, `DAT_00825e64`) it steps x, else
//!    (or for an edge with no x extent) y. It stops once x or y is further from the start than
//!    the end is.
//! 3. **The tiles.** The rows in ascending y, each run's x ascending, appended to the list.

/// The first row a trace may touch: a vertex on row 0 starts in row −1.
const ROW_FIRST: i32 = -1;
/// Rows from −1 to the largest map's last, 511, and one beyond for safety.
pub(super) const ROWS: usize = 514;
/// The crossing's parameter taken as inside the row (`DAT_00825e68`, `DAT_00825e64`).
const CROSSING_LOW: f32 = f32::from_bits(0xb727_c5ac);
const CROSSING_HIGH: f32 = f32::from_bits(0x3f80_0347);

const _: () = assert!(CROSSING_LOW < 0.0 && CROSSING_HIGH > 1.0, "a little beyond the row");
const _: () = assert!(ROWS > 513, "every row of the largest map, from -1");

/// The runs a trace records: for each row from [`ROW_FIRST`], its least and greatest x.
pub(super) struct Rows {
    low: [i32; ROWS],
    high: [i32; ROWS],
    held: [bool; ROWS],
}

impl Rows {
    pub(super) fn new() -> Rows {
        Rows { low: [0; ROWS], high: [0; ROWS], held: [false; ROWS] }
    }

    /// Records `(x, y)` in its row's run (`FUN_00416b49`, then a new entry or the run widened).
    fn add(&mut self, (x, y): (i32, i32)) {
        let row = usize::try_from(y - ROW_FIRST).expect("a row from -1");
        assert!(row < ROWS, "a row of the largest map");
        if self.held[row] {
            self.low[row] = self.low[row].min(x);
            self.high[row] = self.high[row].max(x);
        } else {
            (self.low[row], self.high[row], self.held[row]) = (x, x, true);
        }
        assert!(self.low[row] <= x && x <= self.high[row], "inside its run");
    }

    /// Each tile of the runs, rows in ascending y and each run's x ascending
    /// (`EEAIArea::GetTiles` 004115eb).
    pub(super) fn visit(&self, visit: &mut dyn FnMut((i32, i32))) {
        let mut visited = 0usize;
        for row in 0..ROWS {
            if !self.held[row] {
                continue;
            }
            let y = i32::try_from(row).expect("a row") + ROW_FIRST;
            for x in self.low[row]..=self.high[row] {
                visit((x, y));
                visited += 1;
            }
        }
        assert!(visited >= self.held.iter().filter(|h| **h).count(), "a tile a row at least");
        assert!(self.held.iter().all(|h| !h) || visited > 0, "rows hold tiles");
    }
}

/// The cell a coordinate starts or ends in (0041665a..00416695): truncated, and one less when
/// the value is not above 0.
fn cell(value: f32) -> i32 {
    assert!(value.abs() < 1.0e6, "a coordinate of the map");
    // Truncation toward zero, as `_ftol` does.
    #[allow(clippy::cast_possible_truncation, reason = "bounded above")]
    let truncated = value as i32;
    let cell = if value > 0.0 { truncated } else { truncated - 1 };
    assert!(cell <= truncated, "never above the truncation");
    cell
}

/// Where the edge from `origin` along `direction` crosses the vertical line through `(x, y)`,
/// as a parameter over the row from `y` (`GE3DLine::IntersectsIn2D` 10025a93 with the edge as
/// `this` and the line from `(x, y)` along `(0, 1)`): none for an edge with no x extent. The
/// x87 runs at 53 bits (`notes/parity.md` 8.1), so the arithmetic is `f64`, the parameter
/// stored as an `f32`.
fn crossing(origin: (f32, f32), direction: (f32, f32), (x, y): (f32, f32)) -> Option<f32> {
    let (dx, dy) = (f64::from(direction.0), f64::from(direction.1));
    let determinant = dx * 1.0 - dy * 0.0;
    if determinant == 0.0 {
        return None;
    }
    let across = f64::from(origin.0) - f64::from(x);
    let along = f64::from(origin.1) - f64::from(y);
    let reciprocal = 1.0 / determinant;
    #[allow(clippy::cast_possible_truncation, reason = "the original stores a float")]
    let parameter = ((along * dx - dy * across) * reciprocal) as f32;
    assert!(determinant.is_finite(), "a finite edge");
    assert!(!parameter.is_nan(), "a crossing of two lines that are not parallel");
    Some(parameter)
}

/// Slot 15 (0041660a): the edge from vertex `a` to vertex `b` walked through the grid, each
/// cell recorded in `rows`.
fn trace_edge(rows: &mut Rows, a: (i32, i32), b: (i32, i32)) {
    // Tiles of the map, so exact as floats.
    #[allow(clippy::cast_precision_loss, reason = "tiles of the map")]
    let (origin, end) = ((a.0 as f32, a.1 as f32), (b.0 as f32, b.1 as f32));
    let direction = (end.0 - origin.0, end.1 - origin.1);
    let start = (cell(origin.0), cell(origin.1));
    let finish = (cell(origin.0 + direction.0 * 1.0), cell(origin.1 + direction.1 * 1.0));
    let span = ((finish.0 - start.0).abs(), (finish.1 - start.1).abs());
    let (step_x, offset) = if direction.0 < 0.0 { (-1, 0.0) } else { (1, 1.0) };
    let step_y = if direction.1 < 0.0 { -1 } else { 1 };
    let (mut x, mut y) = start;
    // Each step takes x or y one further from the start; the walk ends one past the end.
    let steps = span.0 + span.1 + 2;
    let mut left = false;
    for _ in 0..steps {
        if (x - start.0).abs() > span.0 || (y - start.1).abs() > span.1 {
            left = true;
            break;
        }
        rows.add((x, y));
        #[allow(clippy::cast_precision_loss, reason = "cells of the map")]
        let line = (x as f32 + offset, y as f32);
        match crossing(origin, direction, line) {
            Some(t) if (CROSSING_LOW..=CROSSING_HIGH).contains(&t) => x += step_x,
            _ => y += step_y,
        }
    }
    assert!(left, "the walk leaves the edge's cells");
    assert!(span.0 >= 0 && span.1 >= 0, "distances");
}

/// Slot 14 (`TraceEdges_00416530`): every edge of the hull with `vertices`, in order.
pub(super) fn trace_hull(rows: &mut Rows, vertices: &[(i32, i32)]) {
    let count = vertices.len();
    for at in 0..count {
        trace_edge(rows, vertices[at], vertices[(at + 1) % count]);
    }
    assert!(count == 0 || rows.held.iter().any(|h| *h), "a hull's edges touch a row");
    assert!(count <= crate::town_list::TILES_MAX, "a town's hull");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn tiles(vertices: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let mut rows = Rows::new();
        trace_hull(&mut rows, vertices);
        let mut out = Vec::new();
        rows.visit(&mut |tile| out.push(tile));
        out
    }

    /// A single vertex is one cell; a vertex on row or column 0 starts in −1, as the original
    /// steps down from a value not above 0.
    #[test]
    fn a_point_is_its_cell() {
        assert_eq!(tiles(&[(5, 3)]), [(5, 3)]);
        assert_eq!(tiles(&[(0, 4)]), [(-1, 4)]);
        assert_eq!(cell(0.0), -1);
        assert_eq!(cell(2.0), 2);
    }

    /// A segment both ways: its row from one end to the other, and a horizontal edge walked
    /// left reaches the same cells as walked right.
    #[test]
    fn a_segment_fills_its_row() {
        assert_eq!(tiles(&[(2, 3), (5, 3)]), [(2, 3), (3, 3), (4, 3), (5, 3)]);
        assert_eq!(tiles(&[(5, 3), (2, 3)]), tiles(&[(2, 3), (5, 3)]), "either way round");
    }

    /// A triangle's rows: each row from its least to its greatest cell any edge passed, rows
    /// ascending; the diagonal steps x while the edge crosses the next column inside the row.
    #[test]
    fn a_triangle_fills_its_rows() {
        let filled = tiles(&[(2, 2), (6, 2), (2, 6)]);
        assert_eq!(filled.first(), Some(&(2, 2)), "the lowest row from its least x");
        let rows: Vec<i32> = filled.iter().map(|t| t.1).collect();
        assert!(rows.windows(2).all(|w| w[0] <= w[1]), "rows ascending");
        assert!(filled.contains(&(6, 2)) && filled.contains(&(2, 6)), "the vertices");
        assert!(!filled.contains(&(6, 6)), "not the far corner");
        let row_four: Vec<i32> = filled.iter().filter(|t| t.1 == 4).map(|t| t.0).collect();
        assert_eq!(row_four.first(), Some(&2), "from the vertical edge");
        assert!(row_four.windows(2).all(|w| w[1] == w[0] + 1), "a run");
    }

    /// The crossing's parameter is the row offset where the edge meets the line: an edge from
    /// (0, 0) to (4, 2) meets x = 2 at y = 1, a whole row up from row 0; a vertical edge meets
    /// no vertical line.
    #[test]
    fn crossings_are_offsets_in_the_row() {
        assert_eq!(crossing((0.0, 0.0), (4.0, 2.0), (2.0, 0.0)), Some(1.0));
        assert_eq!(crossing((0.0, 0.0), (4.0, 2.0), (2.0, 1.0)), Some(0.0));
        assert_eq!(crossing((3.0, 0.0), (0.0, 5.0), (4.0, 0.0)), None);
    }
}
