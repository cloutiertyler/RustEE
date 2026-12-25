//! Filling a hinted outline as Windows does: a sample is on when its centre is inside the
//! outline or on it, with no shades between. Black and white text has a sample a pixel, grey
//! text four by four, counted (`notes/interface.md` 4.3).
//!
//! A stroke thinner than a pixel can pass between two centres and vanish; a font asks for such
//! gaps to be filled (`SCANCTRL`, `SCANTYPE`), and [`Dropouts`] says how.
//!
//! What GDI rounds is rounded here, found by comparing its pixels with the outlines it gives:
//! the outline is scaled to the samples first, then the joints between curves and the turning
//! points of each curve are put on whole units, and only then is the rest exact.

use crate::font::Coverage;
use crate::hint::Point;

/// Crossings of sample lines and outline one glyph may have.
const CROSSINGS_MAX: usize = 4096;
/// A sample in the outline's units, 26.6.
const SAMPLE: i64 = 64;
/// A unit in the parts crossings are kept in. The last part says the crossing lies past the
/// place, before the next: no centre has it, so a place compares with centres exactly.
const PARTS: i64 = 1024;
/// The furthest a crossing may lie from the cell's corner, in samples, and a sample line.
const LINES_MAX: i64 = 1 << 12;
/// The bits a crossing's place and the fraction of a curve are kept in.
const PLACE_BITS: u32 = 46;
const FRACTION_BITS: u32 = 30;
const _: () = assert!(2 * LINES_MAX * SAMPLE * PARTS < 1 << (PLACE_BITS - 2), "a place fits");

/// How thin strokes' gaps are filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dropouts {
    /// The ends of strokes are left alone (`SCANTYPE` 1 and 5).
    pub no_stubs: bool,
    /// The pixel nearest the stroke's middle, not always the first (4 and 5).
    pub smart: bool,
}

impl Dropouts {
    /// What a `SCANTYPE` operand asks for; none for the values that fill nothing.
    pub fn of(scan_type: i32) -> Option<Dropouts> {
        let made = match scan_type {
            0 => Dropouts { no_stubs: false, smart: false },
            1 => Dropouts { no_stubs: true, smart: false },
            4 => Dropouts { no_stubs: false, smart: true },
            5 => Dropouts { no_stubs: true, smart: true },
            _ => return None,
        };
        assert!((0..=5).contains(&scan_type), "a type that fills");
        assert!(made.smart == (scan_type >= 4), "by its number");
        Some(made)
    }
}

/// One place a sample line crosses the outline: where, in [`PARTS`], whether it was on a curve,
/// and what it adds to the winding.
#[derive(Clone, Copy, Debug, Default)]
struct Crossing {
    line: i64,
    place: i64,
    curved: bool,
    turn: i32,
}

/// Where the outline crosses the rows of sample centres, or the columns.
#[derive(Debug)]
struct Crossings {
    /// Each crossing packed to sort by line, then place.
    held: [u64; CROSSINGS_MAX],
    count: usize,
    /// There were more than there is room for.
    full: bool,
}

impl Crossings {
    #[allow(clippy::large_stack_arrays, reason = "built once and boxed by the caller")]
    const fn new() -> Crossings {
        Crossings { held: [0; CROSSINGS_MAX], count: 0, full: false }
    }

    fn add(&mut self, crossing: Crossing) {
        let limit = LINES_MAX * SAMPLE * PARTS;
        let place = u64::try_from(crossing.place.clamp(-limit, limit) + limit).unwrap_or(0);
        let line = u64::try_from(crossing.line).unwrap_or(0);
        let marks = u64::from(crossing.curved) << 1 | u64::from(crossing.turn > 0);
        match self.held.get_mut(self.count) {
            Some(slot) => {
                *slot = line << PLACE_BITS | place << 2 | marks;
                self.count += 1;
            }
            None => self.full = true,
        }
    }

    fn get(&self, n: usize) -> Crossing {
        let packed = self.held[n];
        let place = i64::try_from(packed >> 2 & ((1 << (PLACE_BITS - 2)) - 1)).unwrap_or(0);
        Crossing {
            line: i64::try_from(packed >> PLACE_BITS).unwrap_or(0),
            place: place - LINES_MAX * SAMPLE * PARTS,
            curved: packed & 2 != 0,
            turn: if packed & 1 != 0 { 1 } else { -1 },
        }
    }

    /// How many crossings `line` has between its centres `along` and the next.
    fn between(&self, line: i64, along: i64) -> usize {
        let Ok(wanted) = u64::try_from(line) else { return 0 };
        let held = &self.held[..self.count];
        let first = held.partition_point(|packed| packed >> PLACE_BITS < wanted);
        let from = centre(along) * PARTS;
        (first..self.count)
            .map(|n| self.get(n))
            .take_while(|crossing| crossing.line == line)
            .filter(|crossing| (from..from + SAMPLE * PARTS).contains(&crossing.place))
            .count()
    }

    /// Walks the crossings line by line and gives each stretch inside the outline (the non-zero
    /// rule): its two ends.
    fn spans(&self, mut give: impl FnMut(Crossing, Crossing)) {
        let (mut line, mut winding, mut start) = (-1, 0, Crossing::default());
        for n in 0..self.count {
            let here = self.get(n);
            if here.line != line {
                (line, winding) = (here.line, 0);
            }
            if winding == 0 {
                start = here;
            }
            winding += here.turn;
            if winding == 0 {
                give(start, here);
            }
        }
        assert!(self.count <= CROSSINGS_MAX, "within the limit");
    }
}

/// Room to fill a glyph in: the crossings of its rows and of its columns.
#[derive(Debug)]
pub struct ScanScratch {
    rows: Crossings,
    columns: Crossings,
}

impl ScanScratch {
    pub const fn new() -> ScanScratch {
        ScanScratch { rows: Crossings::new(), columns: Crossings::new() }
    }
}

impl Default for ScanScratch {
    fn default() -> Self {
        ScanScratch::new()
    }
}

/// A glyph to fill: its points as hinted, its contours' last points, and where its origin
/// stands in the cell, whole pixels right and down.
#[derive(Clone, Copy, Debug)]
pub struct Shape<'a> {
    pub points: &'a [Point],
    pub ends: &'a [u16],
    pub origin: (i32, i32),
}

/// Fills `shape` into `cover` with `samples` by `samples` centres a pixel (1 or 4), each pixel
/// its [`shade`]. False when the outline is too much for the room there is.
pub fn fill(
    shape: &Shape<'_>,
    samples: u32,
    dropouts: Option<Dropouts>,
    cover: &mut Coverage<'_>,
    scratch: &mut ScanScratch,
) -> bool {
    assert!(samples == 1 || samples == 4, "black and white, or grey");
    assert_eq!(cover.values.len(), (cover.width * cover.height) as usize, "a value a pixel");
    cover.values.fill(0.0);
    let size = (i64::from(cover.width * samples), i64::from(cover.height * samples));
    if i64::max(size.0, size.1) >= LINES_MAX {
        return false;
    }
    let each = [i64::from(samples); 2];
    let bounds = cross(shape, (each, size.1), 1, &mut scratch.rows);
    if scratch.rows.full {
        return false;
    }
    // Two strokes that meet on a centre both have it, and it counts once.
    let mut done = (i64::MIN, 0);
    scratch.rows.spans(|from, to| {
        let (first, last) = centres(&from, &to);
        // Rows count up from the cell's bottom, as fonts do.
        let row = size.1 - 1 - from.line;
        let first = if done.0 == from.line { first.max(done.1 + 1) } else { first };
        let reached = if done.0 == from.line { last.max(done.1) } else { last };
        done = (from.line, reached);
        for x in first.max(0)..=last.min(size.0 - 1) {
            if let Some(value) = pixel(cover, x / i64::from(samples), row / i64::from(samples)) {
                *value += 1.0;
            }
        }
    });
    if samples > 1 {
        cover.values.iter_mut().for_each(|value| *value = shade(*value));
        return true;
    }
    if let Some(dropouts) = dropouts {
        cross(shape, (each, size.1), 0, &mut scratch.columns);
        if scratch.columns.full {
            return false;
        }
        let mut grid = Grid { cover, down: 1 };
        fill_gaps(dropouts, (1, bounds[0]), &mut grid, scratch);
        fill_gaps(dropouts, (0, bounds[1]), &mut grid, scratch);
    }
    true
}

/// What each of a column's five samples counts for, of nine: found by comparing GDI's levels
/// with the samples its outlines cover (`notes/interface.md` 4.4).
const DOWN_WEIGHTS: [u8; 5] = [1, 2, 3, 2, 1];

/// Fills `shape` for ClearType into `cover`, six samples across a pixel and one down it, or
/// five when `smooth`: a cell six times as wide as its pixels. On return each row begins with three levels a pixel, red's,
/// green's and blue's, each the sixth part of how many of the six samples about its own third
/// are on (the two in it and two either side). False when the outline is too much.
pub fn fill_thirds(
    shape: &Shape<'_>,
    smooth: bool,
    dropouts: Option<Dropouts>,
    cover: &mut Coverage<'_>,
    scratch: &mut ScanScratch,
) -> bool {
    assert_eq!(cover.values.len(), (cover.width * cover.height) as usize, "a value a sample");
    assert!(cover.width % 6 == 0, "whole pixels");
    cover.values.fill(0.0);
    let down = if smooth { 5 } else { 1 };
    let size = (i64::from(cover.width), i64::from(cover.height) * down);
    if i64::max(size.0, size.1) >= LINES_MAX {
        return false;
    }
    let bounds = cross(shape, ([6, down], size.1), 1, &mut scratch.rows);
    cross(shape, ([6, down], size.1), 0, &mut scratch.columns);
    if scratch.rows.full || scratch.columns.full {
        return false;
    }
    let mut grid = Grid { cover, down };
    scratch.rows.spans(|from, to| {
        let (first, last) = centres(&from, &to);
        for x in first.max(0)..=last.min(size.0 - 1) {
            grid.turn_on((x, size.1 - 1 - from.line));
        }
    });
    if let Some(dropouts) = dropouts {
        fill_gaps(dropouts, (1, bounds[0]), &mut grid, scratch);
        fill_gaps(dropouts, (0, bounds[1]), &mut grid, scratch);
    }
    let weigh = |value: f32| if down == 1 && value > 0.0 { 9 } else { weight_of(value) };
    for row in cover.values.chunks_exact_mut(cover.width as usize) {
        // Thirds are written over samples already read: the six about a third are kept.
        let mut about = [0, 0, 0, 0, weigh(row[0]), weigh(row[1])];
        for third in 0..row.len() / 2 {
            about.copy_within(2.., 0);
            let next = third * 2 + 2;
            (about[4], about[5]) = match row.get(next..next + 2) {
                Some(pair) => (weigh(pair[0]), weigh(pair[1])),
                None => (0, 0),
            };
            let sixths = (about.iter().sum::<u8>() + 4) / 9;
            row[third] = f32::from(sixths) / 6.0;
        }
        let half = row.len() / 2;
        row[half..].fill(0.0);
    }
    true
}

/// What a column of five samples, its bits in `value`, counts for, in ninths.
fn weight_of(value: f32) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "five bits")]
    let bits = value as u32;
    assert!(bits < 32, "five samples");
    DOWN_WEIGHTS.iter().enumerate().filter(|(n, _)| bits >> n & 1 != 0).map(|(_, w)| w).sum()
}

/// How much of the text's colour a pixel with `count` of its sixteen samples covered takes:
/// GDI keeps sixteen shades, so one sample alone does not show.
fn shade(count: f32) -> f32 {
    (count - 1.0).max(0.0) / 15.0
}

fn pixel<'a>(cover: &'a mut Coverage<'_>, x: i64, y: i64) -> Option<&'a mut f32> {
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    if x >= cover.width || y >= cover.height {
        return None;
    }
    cover.values.get_mut((y * cover.width + x) as usize)
}

/// Samples that are on or off: one a value of `cover`, or `down` of them one above another in
/// each, kept as its bits.
struct Grid<'a, 'b> {
    cover: &'a mut Coverage<'b>,
    down: i64,
}

impl Grid<'_, '_> {
    fn height(&self) -> i64 {
        assert!((1..=8).contains(&self.down), "bits a value holds whole");
        i64::from(self.cover.height) * self.down
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "five bits")]
    fn bits(&mut self, (x, y): (i64, i64)) -> (u32, u32) {
        let held = pixel(self.cover, x, y.div_euclid(self.down)).map_or(0, |v| *v as u32);
        (held, 1 << y.rem_euclid(self.down))
    }

    #[allow(clippy::cast_precision_loss, reason = "five bits")]
    fn turn_on(&mut self, (x, y): (i64, i64)) {
        let (held, bit) = self.bits((x, y));
        if let Some(value) = pixel(self.cover, x, y.div_euclid(self.down)) {
            *value = (held | bit) as f32;
        }
    }

    fn is_on(&mut self, (x, y): (i64, i64)) -> bool {
        let (held, bit) = self.bits((x, y));
        held & bit != 0
    }
}

/// Sample `along`'s centre, in units.
fn centre(along: i64) -> i64 {
    along * SAMPLE + SAMPLE / 2
}

/// The first and last samples with their centres from one crossing to another.
fn centres(from: &Crossing, to: &Crossing) -> (i64, i64) {
    let (sample, half) = (SAMPLE * PARTS, SAMPLE * PARTS / 2);
    let first = (from.place - half + sample - 1).div_euclid(sample);
    let last = (to.place - half).div_euclid(sample);
    assert!(first <= last + 1, "at most one gap between two centres");
    (first, last)
}

/// A crossing in whole units, as Windows keeps it to find a stroke's middle: the nearest on a
/// line, and the one below on a curve.
fn whole(crossing: &Crossing) -> i64 {
    if crossing.curved {
        crossing.place.div_euclid(PARTS)
    } else {
        (crossing.place + PARTS / 2 - 1).div_euclid(PARTS)
    }
}

/// Goes over the outline's stretches along rows (`axis` 1) or columns (0) after the fill: what
/// no centre lies in is given a pixel, and on columns what touches a centre that rows missed.
/// `bounds` are the first and last samples of the outline's box that way.
fn fill_gaps(
    dropouts: Dropouts,
    (axis, bounds): (usize, (i64, i64)),
    grid: &mut Grid<'_, '_>,
    scratch: &ScanScratch,
) {
    let height = grid.height();
    let at = |line: i64, along: i64| {
        let (x, up) = if axis == 1 { (along, line) } else { (line, along) };
        (x, height - 1 - up)
    };
    let (own, other) = if axis == 1 {
        (&scratch.rows, &scratch.columns)
    } else {
        (&scratch.columns, &scratch.rows)
    };
    // The stroke goes on past the gap when the outline crosses the rest of the square on that
    // side of it at least twice.
    let goes_on = |line: i64, side: i64, along: i64| {
        let near = if side < 0 { line - 1 } else { line };
        own.between(line + side, along)
            + other.between(along, near)
            + other.between(along + 1, near)
            >= 2
    };
    own.spans(|from, to| {
        let (line, (first, last)) = (from.line, centres(&from, &to));
        if first <= last {
            if axis == 0 {
                for along in first.max(0)..=last.min(height - 1) {
                    grid.turn_on(at(line, along));
                }
            }
            return;
        }
        // The two centres the stroke passes between: `last` and `first`. Half way, the lower.
        let middle = (whole(&from) + whole(&to) - 1).div_euclid(2).div_euclid(SAMPLE);
        let chosen = if dropouts.smart { middle.clamp(last, first) } else { last };
        let chosen = if bounds.0 <= bounds.1 { chosen.clamp(bounds.0, bounds.1) } else { chosen };
        let stub = dropouts.no_stubs && !(goes_on(line, -1, last) && goes_on(line, 1, last));
        if !stub && !grid.is_on(at(line, first)) && !grid.is_on(at(line, last)) {
            grid.turn_on(at(line, chosen));
        }
    });
    assert!(axis < 2, "rows or columns");
}

/// A place in the cell in units: across, and up from its bottom.
type Place = [i64; 2];

/// Finds where the outline crosses the sample lines, rows for `axis` 1 and columns for 0; and
/// the first and last samples in the outline's box, across and up.
fn cross(
    shape: &Shape<'_>,
    (samples, rows): ([i64; 2], i64),
    axis: usize,
    crossings: &mut Crossings,
) -> [(i64, i64); 2] {
    (crossings.count, crossings.full) = (0, false);
    let origin = [
        i64::from(shape.origin.0) * SAMPLE * samples[0],
        (rows - i64::from(shape.origin.1) * samples[1]) * SAMPLE,
    ];
    let place = |point: &Point| -> Place {
        [0, 1].map(|n| i64::from(point.current[n]) * samples[n] + origin[n])
    };
    let (mut low, mut high) = ([i64::MAX; 2], [i64::MIN; 2]);
    let mut piece = |piece: [Place; 3]| {
        for end in [piece[0], piece[2]] {
            for n in 0..2 {
                (low[n], high[n]) = (low[n].min(end[n]), high[n].max(end[n]));
            }
        }
        cross_piece(piece.map(|p| (p[1 - axis], p[axis])), crossings);
    };
    let mut start = 0usize;
    for &end in shape.ends {
        let end = usize::from(end) + 1;
        let Some(points) = shape.points.get(start..end) else { break };
        contour(points, &place, &mut |curve| split(curve, &mut piece));
        start = end;
    }
    crossings.held[..crossings.count].sort_unstable();
    assert!(axis < 2, "rows or columns");
    assert!(crossings.count <= CROSSINGS_MAX, "within the limit");
    [0, 1].map(|n| {
        let half = SAMPLE / 2;
        let first = low[n].saturating_sub(half).saturating_add(SAMPLE - 1).div_euclid(SAMPLE);
        (first, high[n].saturating_sub(half).div_euclid(SAMPLE))
    })
}

/// One contour as curves `[from, bend, to]`, straight ones with their bend on their start.
fn contour(points: &[Point], place: &impl Fn(&Point) -> Place, emit: &mut impl FnMut([Place; 3])) {
    let count = points.len();
    if count < 2 {
        return;
    }
    // The joint of two curves, which the font leaves out: half way, on a whole unit.
    let middle = |a: Place, b: Place| [0, 1].map(|n: usize| (a[n] + b[n] + 1).div_euclid(2));
    let first = points.iter().position(|p| p.on);
    let start = match first {
        Some(n) => place(&points[n]),
        None => middle(place(&points[count - 1]), place(&points[0])),
    };
    let skip = first.map_or(0, |n| n + 1);
    let (mut current, mut control) = (start, None);
    for step in 0..count {
        let point = &points[(skip + step) % count];
        let here = place(point);
        match (point.on, control) {
            (true, bend) => {
                emit([current, bend.unwrap_or(current), here]);
                (current, control) = (here, None);
            }
            (false, None) => control = Some(here),
            (false, Some(bend)) => {
                let between = middle(bend, here);
                emit([current, bend, between]);
                (current, control) = (between, Some(here));
            }
        }
    }
    emit([current, control.unwrap_or(current), start]);
    assert!(skip <= count, "a start on the contour");
}

/// Cuts a curve where it turns back across and then up, so that each piece goes one way; the
/// new points are on whole units.
fn split(curve: [Place; 3], emit: &mut impl FnMut([Place; 3])) {
    for half in split_along(curve, 0).into_iter().flatten() {
        for piece in split_along(half, 1).into_iter().flatten() {
            emit(piece);
        }
    }
}

fn split_along([a, b, c]: [Place; 3], axis: usize) -> [Option<[Place; 3]>; 2] {
    assert!(axis < 2, "across or up");
    let (out, back) = (b[axis] - a[axis], c[axis] - b[axis]);
    if out == 0 || back == 0 || (out > 0) == (back > 0) {
        return [Some([a, b, c]), None];
    }
    // It turns at `part` of `whole` of its way.
    let (part, whole) = (i128::from(out.abs()), i128::from(out.abs() + back.abs()));
    assert!(part < whole, "within the curve");
    let round = |value: i128, scale: i128| {
        i64::try_from((2 * value + scale).div_euclid(2 * scale)).unwrap_or(0)
    };
    let wide = |p: Place, n: usize| i128::from(p[n]);
    let between = |p: Place, q: Place| {
        [0, 1].map(|n| round(wide(p, n) * (whole - part) + wide(q, n) * part, whole))
    };
    let turn = [0, 1].map(|n| {
        let rest = whole - part;
        let sum =
            wide(a, n) * rest * rest + 2 * wide(b, n) * part * rest + wide(c, n) * part * part;
        round(sum, whole * whole)
    });
    let (mut before, mut after) = (between(a, b), between(b, c));
    (before[axis], after[axis]) = (turn[axis], turn[axis]);
    [Some([a, before, turn]), Some([turn, after, c])]
}

/// The crossings of one piece, its ends `(along the line, across the lines)`, with the sample
/// lines it spans: from its lower end to before its upper.
fn cross_piece([from, bend, to]: [(i64, i64); 3], crossings: &mut Crossings) {
    if from.1 == to.1 {
        return;
    }
    let up = to.1 > from.1;
    let (low, high) = if up { (from, to) } else { (to, from) };
    let curved = bend != from;
    let reach = |at: i64| (at - SAMPLE / 2 + SAMPLE - 1).div_euclid(SAMPLE);
    let (first, end) = (reach(low.1).max(0), reach(high.1).min(LINES_MAX));
    for line in first..end {
        let above = centre(line) - low.1;
        let place = if curved {
            on_curve([low, bend, high], above)
        } else {
            let (wide, tall) = ((high.0 - low.0) * above * PARTS / 2, high.1 - low.1);
            let past = i64::from(wide.rem_euclid(tall) != 0);
            low.0 * PARTS + wide.div_euclid(tall) * 2 + past
        };
        crossings.add(Crossing { line, place, curved, turn: if up { 1 } else { -1 } });
    }
    assert!(high.1 > low.1, "upwards");
    assert!(end <= LINES_MAX, "within the limit");
}

/// Where a curve that only rises is `above` its start, in [`PARTS`].
fn on_curve([low, bend, high]: [(i64, i64); 3], above: i64) -> i64 {
    let root = |value: i128| i128::try_from(value.max(0).unsigned_abs().isqrt()).unwrap_or(0);
    // The way `t` along it: a t² + b t = above, by the form that loses nothing.
    let a = i128::from(low.1 - 2 * bend.1 + high.1);
    let b = i128::from(2 * (bend.1 - low.1));
    let above = i128::from(above);
    let scale = 1i128 << FRACTION_BITS;
    let below = b * scale + root((b * b + 4 * a * above) * scale * scale);
    let way = if below > 0 { (2 * above * scale * scale / below).clamp(0, scale) } else { 0 };
    let (c, d) = (i128::from(low.0 - 2 * bend.0 + high.0), i128::from(2 * (bend.0 - low.0)));
    let across = (c * way * way + d * way * scale) * i128::from(PARTS);
    let across = (across + scale * scale / 2).div_euclid(scale * scale);
    assert!((0..=scale).contains(&way), "on the curve");
    low.0 * PARTS + i64::try_from(across).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    fn drawn(
        places: &[(i32, i32, bool)],
        samples: u32,
        dropouts: Option<Dropouts>,
        (width, height): (u32, u32),
    ) -> Vec<f32> {
        let points: Vec<Point> = places
            .iter()
            .map(|&(x, y, on)| Point { current: [x, y], on, ..Point::default() })
            .collect();
        let ends = [u16::try_from(points.len() - 1).unwrap()];
        let mut values = vec![9.0; (width * height) as usize];
        let mut cover = Coverage { width, height, values: &mut values };
        let origin = (0, i32::try_from(height).unwrap());
        let shape = Shape { points: &points, ends: &ends, origin };
        let mut scratch = Box::new(ScanScratch::new());
        assert!(fill(&shape, samples, dropouts, &mut cover, &mut scratch));
        values
    }

    /// A square covers the pixels whose centres are inside it or on its edge, and in grey a
    /// half covered pixel has eight of its sixteen samples, less the one GDI drops.
    #[test]
    fn centres_on_the_edge_count() {
        let square = [(32, 0, true), (32, 64, true), (96, 64, true), (96, 0, true)];
        assert_eq!(drawn(&square, 1, None, (3, 1)), [1.0, 1.0, 0.0]);
        let grey = drawn(&square, 4, None, (3, 1));
        assert!((grey[0] - 7.0 / 15.0).abs() < 1e-6, "{grey:?}");
        assert!((grey[1] - 7.0 / 15.0).abs() < 1e-6, "{grey:?}");
        assert!(grey[2].abs() < 1e-6, "{grey:?}");
    }

    /// Two boxes that meet on a column of centres light it once: whole, and no more than whole.
    #[test]
    fn strokes_that_meet_count_once() {
        let pair = [(0, 0), (0, 64), (32, 64), (32, 0), (32, 0), (32, 64), (64, 64), (64, 0)];
        let points: Vec<Point> = pair
            .iter()
            .map(|&(x, y)| Point { current: [x, y], on: true, ..Point::default() })
            .collect();
        let shape = Shape { points: &points, ends: &[3, 7], origin: (0, 1) };
        let mut scratch = Box::new(ScanScratch::new());
        for samples in [1, 4] {
            let mut values = vec![9.0; 1];
            let mut cover = Coverage { width: 1, height: 1, values: &mut values };
            assert!(fill(&shape, samples, Dropouts::of(4), &mut cover, &mut scratch));
            assert_eq!(values, [1.0], "{samples} samples");
        }
    }

    /// A stem between two columns of centres vanishes without dropout control; with it, it is
    /// one unbroken column, and its ends past the last centres add nothing.
    #[test]
    fn thin_stems_are_kept_whole() {
        let stem = [(40, 10, true), (40, 180, true), (60, 180, true), (60, 10, true)];
        assert!(drawn(&stem, 1, None, (2, 3)).iter().all(|v| *v == 0.0));
        let kept = drawn(&stem, 1, Dropouts::of(4), (2, 3));
        assert_eq!(kept, [1.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
        assert_eq!(Dropouts::of(2), None);
    }

    /// A stem a pixel wide lights the thirds about it as GDI's do, 2 4 6 4 2 of six each side
    /// of a third; one covering the lower two fifths of its pixel counts a third of them when
    /// smoothed down the page, the rows weighing 1 2 3 2 1, and all or nothing when not.
    #[test]
    fn thirds_are_lit_about_a_stem() {
        let levels = |top: i32, smooth: bool| {
            let stem = [(64, 0), (64, top), (128, top), (128, 0)];
            let points: Vec<Point> = stem
                .iter()
                .map(|&(x, y)| Point { current: [x, y], on: true, ..Point::default() })
                .collect();
            let mut values = vec![9.0; 18];
            let mut cover = Coverage { width: 18, height: 1, values: &mut values };
            let shape = Shape { points: &points, ends: &[3], origin: (0, 1) };
            let mut scratch = Box::new(ScanScratch::new());
            assert!(fill_thirds(&shape, smooth, None, &mut cover, &mut scratch));
            assert!(values[9..].iter().all(|v| *v == 0.0), "three levels a pixel, then nothing");
            values[..9].iter().map(|v| (v * 6.0).round()).collect::<Vec<f32>>()
        };
        assert_eq!(levels(64, false), [0.0, 0.0, 2.0, 4.0, 6.0, 4.0, 2.0, 0.0, 0.0]);
        assert_eq!(levels(64, true), [0.0, 0.0, 2.0, 4.0, 6.0, 4.0, 2.0, 0.0, 0.0]);
        assert_eq!(levels(25, true), [0.0, 0.0, 1.0, 1.0, 2.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(levels(25, false), [0.0; 9], "no centre inside");
    }

    /// A round dot from four curves is the same turned on its side and upside down.
    #[test]
    fn curves_fill_evenly() {
        let dot = [(0, 0, false), (0, 256, false), (256, 256, false), (256, 0, false)];
        let values = drawn(&dot, 4, None, (4, 4));
        for y in 0..4 {
            for x in 0..4 {
                let value = values[y * 4 + x];
                assert!((value - values[x * 4 + y]).abs() < 1e-6, "{values:?}");
                assert!((value - values[(3 - y) * 4 + x]).abs() < 0.2, "{values:?}");
            }
        }
        assert!((values[5] - 1.0).abs() < 1e-6 && values[0] < 0.6, "{values:?}");
    }

    /// An outline with more crossings than there is room for is refused, not half drawn.
    #[test]
    fn too_much_is_refused() {
        let comb: Vec<(i32, i32, bool)> =
            (0..700).map(|n| (n, if n % 2 == 0 { 0 } else { 64 * 100 }, true)).collect();
        let points: Vec<Point> = comb
            .iter()
            .map(|&(x, y, on)| Point { current: [x, y], on, ..Point::default() })
            .collect();
        let mut values = vec![0.0; 1200];
        let mut cover = Coverage { width: 12, height: 100, values: &mut values };
        let shape = Shape { points: &points, ends: &[699], origin: (0, 100) };
        let mut scratch = Box::new(ScanScratch::new());
        assert!(!fill(&shape, 1, None, &mut cover, &mut scratch));
    }
}
