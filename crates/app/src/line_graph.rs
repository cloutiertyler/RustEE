//! The engine's graphs as the post-game summary's time line draws them (`notes/interface.md` 13):
//! `UGraphSeries` and `UGraph` (lle:100620cf to 1006267e), the data; `UIGraph` (lle:10073e32 to
//! 10074c62) and `UILineGraph` (lle:10076555, 100765c9), the control.
//!
//! **The data [sure].** A series is points `(x, y)` of whole numbers with its colour and whether
//! it shows. `AddDataPoint` replaces the last point when the new one has its `x`
//! ([`Series::add`]); `UGraph::AddSeries` widens the graph's bounds to the series'.
//! `PruneGraph` keeps one point an `x`, the highest; `CombineGraph` makes, series by series,
//! the points at every `x` either graph's series has (the first's first), each the sum of what
//! both series hold there ([`Series::value_at`]: the point after the one at or before `x`, read
//! from the disassembly at lle:10062610..10062673).
//!
//! **The control [sure].** `CopyData` (lle:10074120) lays the title at the top centre, the
//! x axis's name at the bottom centre and the y axis's at the left middle, each 5 pixels in, and
//! the plot inside them, with room for the grid's labels: below, one line; at the left, 10 pixels
//! more than the width of the x label of the graph's highest y (`FormatXValues` of it, as the
//! code asks). At zoom 1 the ranges are the graph's bounds. `DrawPolygons` draws a grid of 15
//! columns and 10 rows in the text's colour at 0.25; `UILineGraph::DrawSeries` a line between
//! each two points of each shown series of two points or more, unless both share an `x` at the
//! series' least. `DrawGridText` labels the 16 column lines below the plot, left-aligned, and the
//! top 10 row lines left of it, right-aligned, each with its value. The engine can zoom a
//! graph (`UIGraph::ZoomIn` lle:10074ed4, `ZoomOut` lle:10074fd5, up to 4), but the game never does
//! **[sure]**: the two stand only in the vtables, no call of their slots (0xb0, 0xb4) lies in the
//! summary's code, and every mouse and key handler of `UIGraph` returns at once (lle:10046b2c,
//! lle:10075c2d), none overridden by `EEUIPGSLineGraph` (vtable 008358c4).

use view::layout::Rectangle;

/// The margin round the graph's texts (lle:1009668c).
pub const MARGIN: f32 = 5.0;
/// The grid's columns and rows (`UIGraph::UIGraph`'s `+0x19c` and `+0x1a0`) and its lines'
/// opacity (lle:10096690).
pub const COLUMNS: u32 = 15;
pub const ROWS: u32 = 10;
pub const GRID_OPACITY: f32 = 0.25;

/// One series: its points, its colour and whether it shows (`+0x2c`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    pub points: Vec<(i32, i32)>,
    pub colour: u32,
    pub shown: bool,
}

impl Series {
    pub fn new(colour: u32) -> Series {
        Series { points: Vec::new(), colour, shown: true }
    }

    /// `UGraphSeries::AddDataPoint` (lle:1006210e): a point at the last point's `x` replaces it;
    /// the points stay in `x` order.
    pub fn add(&mut self, point: (i32, i32)) {
        if self.points.last().is_some_and(|last| last.0 == point.0) {
            self.points.pop();
        }
        self.points.push(point);
        self.points.sort_by_key(|p| p.0);
        assert!(self.points.windows(2).all(|w| w[0].0 <= w[1].0), "in x order");
        assert!(!self.points.is_empty(), "the point added");
    }

    /// The least and greatest `x` and `y` (`RecomputeMinMaxValues` lle:10062208), `None` without
    /// points.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let first = self.points.first()?;
        let mut bounds = (first.0, first.0, first.1, first.1);
        for &(x, y) in &self.points {
            bounds = (bounds.0.min(x), bounds.1.max(x), bounds.2.min(y), bounds.3.max(y));
        }
        assert!(bounds.0 <= bounds.1 && bounds.2 <= bounds.3, "ordered bounds");
        Some(bounds)
    }

    /// What `CombineGraph` reads at `x` (lle:100625e6): nothing before the first point; past
    /// the last point its `y`; otherwise the `y` of the point after the last one at or before `x`.
    pub fn value_at(&self, x: i32) -> Option<i32> {
        let first = self.points.first()?;
        if x < first.0 {
            return None;
        }
        for (index, point) in self.points.iter().enumerate() {
            let next = self.points.get(index + 1).copied().unwrap_or(*point);
            if x >= point.0 && x < next.0 {
                return Some(next.1);
            }
        }
        let last = self.points.last().copied().unwrap_or(*first);
        assert!(x >= first.0, "within the series");
        Some(last.1)
    }
}

/// A graph: its series, its title and its axes' names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    pub series: Vec<Series>,
    pub title: String,
    pub x_name: String,
    pub y_name: String,
}

impl Graph {
    /// The bounds of every series, shown or not (`UGraph::AddSeries` lle:10062353), `None`
    /// without points.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let all = self.series.iter().filter_map(Series::bounds);
        let bounds = all.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)));
        assert!(bounds.is_none_or(|b| b.0 <= b.1 && b.2 <= b.3), "ordered bounds");
        bounds
    }

    /// `UGraph::PruneGraph` (lle:10062690): each series keeps one point an `x`, its highest, in
    /// the order the `x`s first come.
    pub fn prune(&mut self) {
        for series in &mut self.series {
            let mut kept: Vec<(i32, i32)> = Vec::with_capacity(series.points.len());
            for &(x, y) in &series.points {
                match kept.iter_mut().find(|p| p.0 == x) {
                    Some(point) => point.1 = point.1.max(y),
                    None => kept.push((x, y)),
                }
            }
            assert!(kept.len() <= series.points.len(), "pruning only takes away");
            series.points = kept;
        }
    }

    /// `UGraph::CombineGraph` (lle:100623ae): for as many series as the fewer of the two
    /// graphs has, the `x`s of this graph's series and then those of `other`'s it lacks, each
    /// with the sum of both series' values there (0 for one that has none yet). The series take
    /// no colour; the caller gives them theirs.
    pub fn combine(&self, other: &Graph) -> Graph {
        let count = self.series.len().min(other.series.len());
        let mut made = Graph { series: Vec::with_capacity(count), ..Graph::default() };
        for (mine, theirs) in self.series.iter().zip(&other.series) {
            let mut xs: Vec<i32> = Vec::with_capacity(mine.points.len() + theirs.points.len());
            for &(x, _) in mine.points.iter().chain(&theirs.points) {
                if !xs.contains(&x) {
                    xs.push(x);
                }
            }
            let mut series = Series::new(0);
            for x in xs {
                let sum =
                    mine.value_at(x).unwrap_or(0).wrapping_add(theirs.value_at(x).unwrap_or(0));
                series.add((x, sum));
            }
            made.series.push(series);
        }
        assert_eq!(made.series.len(), count, "a series a pair");
        made
    }
}

/// What `UIGraph::CopyData` works out (lle:10074120): the plot and the texts' places, in
/// pixels, and the ranges the plot spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub plot: Rectangle,
    pub title: Rectangle,
    pub x_name: Rectangle,
    pub y_name: Rectangle,
    pub x_range: (i32, i32),
    pub y_range: (i32, i32),
}

/// An `x` label (`EEUIPGSLineGraph::FormatXValues` 0065efa2: minutes and seconds).
pub fn x_label(value: f32) -> String {
    crate::summary::time_label(value)
}

/// A `y` label (`EEUIPGSLineGraph` slot 39, 0065ef7d, read from the disassembly: `"%d"` of the
/// value plus 0.5, rounded by `_ftol`, to nearest on the x87's stack).
pub fn y_label(value: f32) -> String {
    let rounded = (f64::from(value) + 0.5).round_ties_even();
    #[allow(clippy::cast_possible_truncation, reason = "a graph's value")]
    let text = (rounded.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32).to_string();
    assert!(!text.is_empty(), "digits");
    assert!(value.is_finite() || text == "0" || !text.is_empty(), "a number");
    text
}

/// [`Layout`] for `graph` in the control at `place`, with `extent` measuring a text in the
/// graph's font. A graph with no points keeps the control's first ranges, 0 to 10.
pub fn layout(graph: &Graph, place: Rectangle, extent: &dyn Fn(&str) -> (f32, f32)) -> Layout {
    let (x0, x1, y0, y1) = graph.bounds().unwrap_or((0, 10, 0, 10));
    let middle = (
        place.left + (place.right - place.left) * 0.5,
        place.top + (place.bottom - place.top) * 0.5,
    );
    let (title_wide, title_high) = extent(&graph.title);
    let title_left = middle.0 - title_wide * 0.5;
    let title = Rectangle {
        left: title_left,
        right: title_left + title_wide,
        top: place.top + MARGIN,
        bottom: place.top + MARGIN + title_high,
    };
    // The grid's labels: the height of a `y` label of the highest `x`, and the width of an `x`
    // label of the highest `y` with a margin each side (`CopyData` asks slots 0x9c and 0xa0 so).
    #[allow(clippy::cast_precision_loss, reason = "a graph's value")]
    let (_, grid_high) = extent(&y_label(x1 as f32));
    #[allow(clippy::cast_precision_loss, reason = "a graph's value")]
    let grid_wide = MARGIN + MARGIN + extent(&x_label(y1 as f32)).0;
    let (y_wide, y_high) = extent(&graph.y_name);
    let y_name = Rectangle {
        left: place.left + MARGIN,
        right: place.left + MARGIN + y_wide,
        top: middle.1 - y_high * 0.5,
        bottom: middle.1 - y_high * 0.5 + y_high,
    };
    let (x_wide, x_high) = extent(&graph.x_name);
    let x_left = middle.0 - x_wide * 0.5;
    let x_name = Rectangle {
        left: x_left,
        right: x_left + x_wide,
        top: place.bottom - MARGIN - x_high,
        bottom: place.bottom - MARGIN,
    };
    let plot = Rectangle {
        left: place.left + MARGIN + MARGIN + (y_name.right - y_name.left) + grid_wide,
        right: place.right - (MARGIN + MARGIN + grid_wide),
        top: place.top + MARGIN + MARGIN + (title.bottom - title.top),
        bottom: place.bottom - (MARGIN + MARGIN + (x_name.bottom - x_name.top) + grid_high),
    };
    assert!(title.left.is_finite() && plot.left.is_finite(), "places");
    assert!(x0 <= x1 && y0 <= y1, "ordered ranges");
    Layout { plot, title, x_name, y_name, x_range: (x0, x1), y_range: (y0, y1) }
}

/// The lines `UILineGraph::DrawSeries` draws for `series` in `layout`, in pixels.
pub fn series_lines(series: &Series, layout: &Layout) -> Vec<((f32, f32), (f32, f32))> {
    let plot = layout.plot;
    let wide = i64::from(layout.x_range.1) - i64::from(layout.x_range.0);
    let high = i64::from(layout.y_range.1) - i64::from(layout.y_range.0);
    #[allow(clippy::cast_precision_loss, reason = "a graph's span")]
    let (per_x, per_y) = (
        (plot.right - plot.left) / if wide == 0 { 1 } else { wide } as f32,
        (plot.bottom - plot.top) / if high == 0 { 1 } else { high } as f32,
    );
    let least = series.points.iter().map(|p| p.0).min().unwrap_or(0);
    #[allow(clippy::cast_precision_loss, reason = "a graph's value")]
    let at = |(x, y): (i32, i32)| {
        let across = (i64::from(x) - i64::from(layout.x_range.0)) as f32;
        let up = (i64::from(y) - i64::from(layout.y_range.0)) as f32;
        (across * per_x + plot.left, plot.bottom - up * per_y)
    };
    let lines: Vec<_> = series
        .points
        .windows(2)
        .filter(|w| w[0].0 != w[1].0 || least < w[0].0)
        .map(|w| (at(w[0]), at(w[1])))
        .collect();
    assert!(lines.len() < series.points.len().max(1), "a line between two points");
    assert!(per_x.is_finite() && per_y.is_finite(), "a scale");
    lines
}

/// The grid's lines (`UIGraph::DrawPolygons` lle:100749fa): the 16 column lines top to bottom,
/// then the 11 row lines left to right.
pub fn grid_lines(plot: Rectangle) -> Vec<((f32, f32), (f32, f32))> {
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let (across, down) =
        ((plot.right - plot.left) / COLUMNS as f32, (plot.bottom - plot.top) / ROWS as f32);
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let columns = (0..=COLUMNS).map(|i| {
        let x = plot.left + i as f32 * across;
        ((x, plot.top), (x, plot.bottom))
    });
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let rows = (0..=ROWS).map(|i| {
        let y = plot.top + i as f32 * down;
        ((plot.left, y), (plot.right, y))
    });
    let lines: Vec<_> = columns.chain(rows).collect();
    assert_eq!(lines.len(), (COLUMNS + ROWS + 2) as usize, "the grid's lines");
    assert!(lines.iter().all(|l| l.0.0.is_finite()), "places");
    lines
}

/// The grid's labels (`UIGraph::DrawGridText` lle:1007464a), each its text and the top left of
/// its cell: under the plot at each column line, the `x` from the least by a fifteenth of the
/// span, held at the greatest; left of the plot at each row line but the last, flush right, the
/// `y` from the greatest down by a tenth, held at it.
pub fn grid_labels(
    layout: &Layout,
    extent: &dyn Fn(&str) -> (f32, f32),
) -> Vec<(String, (f32, f32))> {
    let plot = layout.plot;
    #[allow(clippy::cast_precision_loss, reason = "a graph's span")]
    let (x0, x1, y0, y1) = (
        layout.x_range.0 as f32,
        layout.x_range.1 as f32,
        layout.y_range.0 as f32,
        layout.y_range.1 as f32,
    );
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let (across, down) =
        ((plot.right - plot.left) / COLUMNS as f32, (plot.bottom - plot.top) / ROWS as f32);
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let (step_x, step_y) = ((x1 - x0) / COLUMNS as f32, (y1 - y0) / ROWS as f32);
    let mut labels = Vec::with_capacity((COLUMNS + ROWS + 1) as usize);
    let mut gone = 0.0f32;
    for column in 0..=COLUMNS {
        let value = (x0 + gone).min(x1);
        gone += step_x;
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        labels.push((x_label(value), (plot.left + column as f32 * across, plot.bottom)));
    }
    gone = 0.0;
    for row in 0..ROWS {
        let value = (y1 - gone).min(y1);
        gone += step_y;
        let text = y_label(value);
        let wide = extent(&text).0;
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        labels.push((text, (plot.left - wide, plot.top + row as f32 * down)));
    }
    assert_eq!(labels.len(), (COLUMNS + 1 + ROWS) as usize, "a label a line but the last row");
    assert!(labels.iter().all(|l| l.1.0.is_finite() && l.1.1.is_finite()), "places");
    labels
}

/// Draws a one-pixel line from `from` to `to` in `colour` at `opacity` into `frame`, a pixel
/// for each step along its longer axis (the rasterizer's line, `GERasterizer` slot 0x50).
pub fn draw_line(
    frame: &mut view::interface::Frame<'_>,
    (from, to): ((f32, f32), (f32, f32)),
    (colour, opacity): (u32, f32),
) -> u32 {
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).ceil().clamp(1.0, 8192.0);
    let mut drawn = 0u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    for step in 0..=steps as u32 {
        #[allow(clippy::cast_precision_loss, reason = "a few steps")]
        let t = step as f32 / steps;
        let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
        let dot = Rectangle {
            left: x.floor(),
            top: y.floor(),
            right: x.floor() + 1.0,
            bottom: y.floor() + 1.0,
        };
        drawn += crate::hud::solid(frame, dot, (colour, opacity)).min(1);
    }
    assert!(opacity >= 0.0, "an opacity");
    assert!(drawn <= 8193, "a pixel a step at most");
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `AddDataPoint` replaces a point at the last one's `x` and keeps the rest in order.
    #[test]
    fn a_point_at_the_same_time_replaces_the_last() {
        let mut series = Series::new(0);
        for point in [(0, 0), (0, 5), (50, 6), (100, 6), (100, 4)] {
            series.add(point);
        }
        assert_eq!(series.points, [(0, 5), (50, 6), (100, 4)]);
        assert_eq!(series.bounds(), Some((0, 100, 4, 6)));
    }

    /// `CombineGraph` reads each series at an `x` as the point after the one at or before it
    /// (lle:10062610..10062673), the last point past the end and nothing before the first:
    /// army (0,2) (100,3) and citizens (0,5) (50,4) give 0: 3+4, 100: 3+4, 50: 3+4.
    #[test]
    fn combining_reads_the_next_point() {
        let army = Series { points: vec![(0, 2), (100, 3)], colour: 1, shown: true };
        let citizens = Series { points: vec![(0, 5), (50, 4)], colour: 1, shown: true };
        assert_eq!(army.value_at(-1), None, "before the first");
        assert_eq!(army.value_at(0), Some(3), "the next point's value");
        assert_eq!(army.value_at(100), Some(3), "the last at its own x");
        assert_eq!(army.value_at(500), Some(3), "the last past the end");
        let a = Graph { series: vec![army], ..Graph::default() };
        let b = Graph { series: vec![citizens], ..Graph::default() };
        let total = a.combine(&b);
        assert_eq!(total.series[0].points, [(0, 7), (50, 7), (100, 7)]);
        assert_eq!(total.series[0].colour, 0, "no colour carried");
    }

    /// `PruneGraph` keeps one point an `x`, its highest, in first-seen order.
    #[test]
    fn pruning_keeps_the_highest_at_each_x() {
        let points = vec![(0, 1), (10, 4), (0, 3), (10, 2), (20, 0)];
        let mut graph =
            Graph { series: vec![Series { points, colour: 0, shown: true }], ..Graph::default() };
        graph.prune();
        assert_eq!(graph.series[0].points, [(0, 3), (10, 4), (20, 0)]);
    }

    /// The plot sits inside the title, the axes' names and the grid's labels, each 5 pixels from
    /// what is round it; a series of one point draws nothing, two points one line from the
    /// plot's bottom left to its top right when they span the ranges; both sharing the least `x`
    /// draw nothing.
    #[test]
    fn the_layout_and_the_lines_follow_copy_data() {
        let extent = |text: &str| (text.chars().count() as f32 * 6.0, 10.0);
        let place = Rectangle { left: 0.0, top: 0.0, right: 400.0, bottom: 300.0 };
        let line = Series { points: vec![(0, 0), (60_000, 20)], colour: 0xff, shown: true };
        let graph = Graph {
            series: vec![line.clone()],
            title: "Army Size Over Time".into(),
            x_name: "Game Time".into(),
            y_name: "Army Size".into(),
        };
        let made = layout(&graph, place, &extent);
        assert_eq!((made.x_range, made.y_range), ((0, 60_000), (0, 20)));
        assert_eq!(made.title.top, 5.0);
        assert_eq!(made.plot.top, 20.0, "two margins and the title's line");
        // The x label of the highest y, 20 ms: "0:00", four characters.
        assert_eq!(made.plot.left, 5.0 + 5.0 + 54.0 + 10.0 + 24.0);
        assert_eq!(made.plot.right, 400.0 - (10.0 + 10.0 + 24.0), "the label room each side");
        assert_eq!(made.plot.bottom, 300.0 - (10.0 + 10.0 + 10.0));
        let lines = series_lines(&line, &made);
        assert_eq!(lines, [((made.plot.left, made.plot.bottom), (made.plot.right, made.plot.top))]);
        let one = Series { points: vec![(5, 5)], colour: 0, shown: true };
        assert!(series_lines(&one, &made).is_empty(), "one point draws nothing");
        let upright = Series { points: vec![(0, 0), (0, 9)], colour: 0, shown: true };
        assert!(series_lines(&upright, &made).is_empty(), "at the least x");
        assert_eq!(grid_lines(made.plot).len(), 27);
        let labels = grid_labels(&made, &extent);
        assert_eq!(labels[0].0, "0:00");
        assert_eq!(labels[15].0, "1:00", "the last column at the greatest");
        assert_eq!(labels[16].0, "20", "20 plus 0.5, rounded to even");
        assert_eq!(y_label(1.5), "2");
        assert_eq!(y_label(21.0), "22", "21.5 rounds to even");
    }
}
