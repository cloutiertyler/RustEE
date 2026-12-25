//! The tiles on a line from one tile to another (`RasterizeTileLine_0063379d`), as the
//! original lists them for its line-of-fire walk, its ships' unload approach and path smoothing,
//! and its free-spot searches.
//!
//! The original draws the line from both ends at once, two tiles per end per step (a
//! symmetric double-step line, four tiles a step), with a decision value that picks one of the
//! step's patterns: both tiles level, a rise on the second, a rise on the first, or (for slopes
//! of a half and more) a rise on both. Along the major axis the end with the lower coordinate
//! is the front; its tiles go to one list in order, the other end's to another, and the result
//! is the front list followed by the back list reversed, or the whole reversed when the line
//! was given from its higher end. So the list runs from the start to the end.
//!
//! Two flags: `ends` lists the start and the end themselves; without `thin` every step that
//! rises also lists a corner tile, so consecutive tiles share an edge. The corners are the
//! original's own, quirks included: a rise in the steepest pattern lists the tile two above, a
//! few corners repeat a tile of the line, and where the two halves meet a tile may be listed
//! twice. The steps left over after whole double steps (`(length − 1) mod 4`) are the front's,
//! the third of them the back's.
//!
//! Read from the disassembly and checked tile for tile against it, run on every line of up
//! to 40 tiles each way and on random lines across a map (`notes/combat.md` 2.4).

/// The most tiles a line of `length` major-axis steps lists: two per step and two more
/// (both ends of a line of no length).
pub const fn tiles_max(length: u32) -> u32 {
    assert!(length < 1 << 30, "a line on a map's scale");
    let tiles = 2 * length + 2;
    assert!(tiles >= 2, "both ends at least");
    tiles
}

use crate::map::index;

/// The longest line drawn: from a corner of the largest map to the place (-10000, -10000) of a
/// unit taken off it, and as far again.
const LENGTH_MAX: i32 = 1 << 15;

/// The decision value's patterns for one double step from the front (the back mirrors it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pattern {
    /// Both tiles level.
    Level,
    /// The second tile rises.
    RiseSecond,
    /// The first tile rises.
    RiseFirst,
    /// Both rise (slopes of a half and more only).
    RiseBoth,
}

/// The line being drawn: the two lists, kept in one buffer, the front from its start and the
/// back from its end.
struct Lists<'a> {
    out: &'a mut [(i32, i32)],
    front: u32,
    back: u32,
    /// Whether the major axis is y (the coordinates are swapped on the way out).
    swapped: bool,
    /// The side of the grid whose tiles alone are kept, or `None` to keep them all.
    grid: Option<u32>,
}

impl Lists<'_> {
    fn tile(&self, major: i32, minor: i32) -> (i32, i32) {
        assert!(major.unsigned_abs() < 1 << 30, "a tile on a map's scale");
        assert!(minor.unsigned_abs() < 1 << 30, "a tile on a map's scale");
        if self.swapped { (minor, major) } else { (major, minor) }
    }

    fn kept(&self, (x, y): (i32, i32)) -> bool {
        let on = |v: i32, side: u32| u32::try_from(v).is_ok_and(|v| v < side);
        self.grid.is_none_or(|side| on(x, side) && on(y, side))
    }

    fn front(&mut self, major: i32, minor: i32) {
        let tile = self.tile(major, minor);
        if !self.kept(tile) {
            return;
        }
        assert!(index(self.front + self.back) < self.out.len(), "room for the line");
        self.out[index(self.front)] = tile;
        self.front += 1;
    }

    fn back(&mut self, major: i32, minor: i32) {
        let tile = self.tile(major, minor);
        if !self.kept(tile) {
            return;
        }
        assert!(index(self.front + self.back) < self.out.len(), "room for the line");
        let at = self.out.len() - 1 - index(self.back);
        self.out[at] = tile;
        self.back += 1;
    }

    /// The result: front then back reversed (the back list sits reversed at the buffer's
    /// end already), all reversed when the line was given from its far end; its length.
    fn finish(self, forward: bool) -> u32 {
        let count = self.front + self.back;
        let from = self.out.len() - index(self.back);
        self.out.copy_within(from.., index(self.front));
        if !forward {
            self.out[..index(count)].reverse();
        }
        assert!(index(count) <= self.out.len(), "the line fits");
        count
    }
}

/// The ends' state as the double steps walk toward the middle.
struct Walk {
    /// The front's tile and the back's (major, minor).
    front: (i32, i32),
    back: (i32, i32),
    /// The minor axis's step from the front toward the back.
    step: i32,
    thin: bool,
}

impl Walk {
    /// One double step from each end in `pattern`; `meet` lists the tile past the front's
    /// second, where the halves meet, on the last step of a line with no steps left over.
    fn double_step(&mut self, lists: &mut Lists<'_>, pattern: Pattern, meet: bool) {
        let ((x, y), (bx, by), s) = (self.front, self.back, self.step);
        assert!(s == 1 || s == -1, "a unit step");
        let corners = !self.thin;
        match pattern {
            Pattern::Level => {
                lists.front(x + 1, y);
                lists.front(x + 2, y);
                lists.back(bx - 1, by);
                lists.back(bx - 2, by);
            }
            Pattern::RiseSecond => {
                lists.front(x + 1, y);
                if corners {
                    lists.front(x + 1, y + s);
                }
                lists.front(x + 2, y + s);
                lists.back(bx - 1, by);
                if corners {
                    lists.back(bx - 1, by - s);
                }
                lists.back(bx - 2, by - s);
            }
            Pattern::RiseFirst => {
                if corners {
                    lists.front(x + 1, y);
                }
                lists.front(x + 1, y + s);
                lists.front(x + 2, y + s);
                if corners {
                    lists.back(bx - 1, by);
                }
                lists.back(bx - 1, by - s);
                lists.back(bx - 2, by - s);
            }
            Pattern::RiseBoth => {
                if corners {
                    lists.front(x + 1, y);
                }
                lists.front(x + 1, y + s);
                if corners {
                    lists.front(x + 1, y + 2 * s);
                }
                lists.front(x + 2, y + 2 * s);
                if corners {
                    lists.back(bx - 1, by);
                }
                lists.back(bx - 1, by - s);
                if corners {
                    lists.back(bx - 1, by - 2 * s);
                }
                lists.back(bx - 2, by - 2 * s);
            }
        }
        let rise = match pattern {
            Pattern::Level => 0,
            Pattern::RiseSecond | Pattern::RiseFirst => s,
            Pattern::RiseBoth => 2 * s,
        };
        self.front = (x + 2, y + rise);
        self.back = (bx - 2, by - rise);
        if meet && corners {
            lists.front(x + 3, y + rise);
        }
        assert!(self.front.0 <= self.back.0 + 2, "the ends never pass each other far");
    }
}

/// The tiles on the line from `start` to `end` into `out`, from the start to the end
/// (`RasterizeTileLine_0063379d` with `ends` and `thin` its two flags); returns how many.
/// `out` must hold [`tiles_max`] of the line's length along its major axis.
pub fn tile_line(
    start: (i32, i32),
    end: (i32, i32),
    ends: bool,
    thin: bool,
    out: &mut [(i32, i32)],
) -> u32 {
    let length = (end.0 - start.0).abs().max((end.1 - start.1).abs());
    assert!(out.len() >= index(tiles_max(length.unsigned_abs())), "room for the line");
    let count = draw((start, end), (ends, thin), None, out);
    assert!(count <= tiles_max(length.unsigned_abs()), "within the bound");
    count
}

/// The tiles of [`tile_line`]'s line that lie on a grid of `side`, in the same order: for a
/// line to a point far off the map, whose other tiles nothing reads. `out` must hold
/// [`tiles_max`] of `side`, the most a line has there.
pub fn tile_line_on_grid(
    (start, end): ((i32, i32), (i32, i32)),
    (ends, thin): (bool, bool),
    side: u32,
    out: &mut [(i32, i32)],
) -> u32 {
    assert!(out.len() >= index(tiles_max(side)), "room for the line across the grid");
    let count = draw((start, end), (ends, thin), Some(side), out);
    assert!(count <= tiles_max(side), "within the grid's bound");
    count
}

/// The line of [`tile_line`], only its tiles on a grid of side `grid` when one is given.
fn draw(
    (start, end): ((i32, i32), (i32, i32)),
    (ends, thin): (bool, bool),
    grid: Option<u32>,
    out: &mut [(i32, i32)],
) -> u32 {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    // The minor axis steps up when both differences have one sign (0 counting as up).
    let step = if (dx >= 0) == (dy >= 0) { 1 } else { -1 };
    let swapped = dy.abs() > dx.abs();
    let (mut a, mut b) = (start, end);
    if swapped {
        (a, b) = ((a.1, a.0), (b.1, b.0));
    }
    let (length, rise) = (dx.abs().max(dy.abs()), dx.abs().min(dy.abs()));
    assert!(length <= LENGTH_MAX, "a line from the map to a point off it");
    let forward = a.0 <= b.0;
    if !forward {
        (a, b) = (b, a);
    }
    let mut lists = Lists { out, front: 0, back: 0, swapped, grid };
    // Whole double steps from each end, and the steps left over; a line of no length has
    // none, and lists only its ends.
    let (steps, left) = ((length - 1) / 4, (length - 1) % 4);
    if ends {
        lists.front(a.0, a.1);
        lists.back(b.0, b.1);
    }
    if !thin && left == 0 && steps == 0 && length == 1 && rise == 1 {
        lists.front(a.0 + 1, a.1);
    }
    if left >= 0 {
        let mut walk = Walk { front: a, back: b, step, thin };
        if 2 * rise < length {
            shallow(&mut walk, &mut lists, (length, rise), (steps, left));
        } else {
            steep(&mut walk, &mut lists, (length, rise), (steps, left));
        }
    }
    lists.finish(forward)
}

/// Lines below half a slope (`2·rise < length`): level and single-rise steps. `d` starts at
/// `4·rise − length`; below 0 a level step adds `4·rise`, else a rise (on the second tile
/// below `2·rise`, on the first from it) adds `4·rise − 2·length`.
fn shallow(
    walk: &mut Walk,
    lists: &mut Lists<'_>,
    (length, rise): (i32, i32),
    (steps, left): (i32, i32),
) {
    assert!(2 * rise < length, "a shallow line");
    assert!(rise >= 0, "a rise toward the back");
    assert!(steps >= 0 && (0..4).contains(&left), "whole double steps and up to three left");
    let mut d = 4 * rise - length;
    for at in 0..steps {
        let meet = at == steps - 1 && left == 0;
        let pattern = if d < 0 {
            Pattern::Level
        } else if d < 2 * rise {
            Pattern::RiseSecond
        } else {
            Pattern::RiseFirst
        };
        walk.double_step(lists, pattern, meet);
        d += if d < 0 { 4 * rise } else { 4 * rise - 2 * length };
    }
    if left == 0 {
        return;
    }
    let ((x, y), (bx, by), s, corners) = (walk.front, walk.back, walk.step, !walk.thin);
    if d < 0 {
        lists.front(x + 1, y);
        if left > 1 {
            lists.front(x + 2, y);
        }
        if left >= 3 {
            lists.back(bx - 1, by);
        }
    } else if d < 2 * rise {
        lists.front(x + 1, y);
        if left > 1 {
            if corners {
                lists.front(x + 1, y + s);
            }
            lists.front(x + 2, y + s);
        }
        if left >= 3 {
            lists.back(bx - 1, by);
        }
    } else {
        if corners {
            lists.front(x + 1, y);
        }
        lists.front(x + 1, y + s);
        if left > 1 {
            lists.front(x + 2, y + s);
        }
        if left >= 3 {
            lists.back(bx - 1, by - s);
        }
    }
}

/// Lines of half a slope and more: `c = 2·(rise − length)` and `d` from `4·rise − 3·length`.
/// At or below 0 a step rises once (on the second tile below `c`, on the first from it) and
/// adds `4·rise − 2·length`; above 0 both tiles rise and it adds `4·(rise − length)`.
fn steep(
    walk: &mut Walk,
    lists: &mut Lists<'_>,
    (length, rise): (i32, i32),
    (steps, left): (i32, i32),
) {
    assert!(2 * rise >= length, "a steep line");
    assert!(rise <= length, "the minor axis is the shorter");
    assert!(steps >= 0 && (0..4).contains(&left), "whole double steps and up to three left");
    let c = 2 * (rise - length);
    let mut d = 4 * rise - 3 * length;
    for at in 0..steps {
        let meet = at == steps - 1 && left == 0;
        if d < 1 && d < c {
            // The steep line's single rise on the second tile lists its corner beside the
            // first tile's far side, and the back's corner on its second tile.
            steep_rise_second(walk, lists, meet);
        } else {
            let pattern = if d < 1 { Pattern::RiseFirst } else { Pattern::RiseBoth };
            walk.double_step(lists, pattern, meet);
        }
        d += if d < 1 { 4 * rise - 2 * length } else { 4 * (rise - length) };
    }
    if left == 0 {
        return;
    }
    let ((x, y), (bx, by), s, corners) = (walk.front, walk.back, walk.step, !walk.thin);
    if d < 1 && d < c {
        lists.front(x + 1, y);
        if left > 1 {
            if corners {
                lists.front(x + 1, y + s);
            }
            lists.front(x + 2, y + s);
        }
        if left >= 3 {
            lists.back(bx - 1, by);
        }
    } else if d < 1 {
        if corners {
            lists.front(x + 1, y);
        }
        lists.front(x + 1, y + s);
        if left > 1 {
            lists.front(x + 2, y + s);
            if corners {
                lists.front(x + 2, y + 2 * s);
            }
        }
        if left >= 3 && c < d {
            if corners {
                lists.back(bx - 1, by);
            }
            lists.back(bx - 1, by - s);
        } else if left >= 3 {
            lists.back(bx - 1, by);
        }
    } else {
        if corners {
            lists.front(x + 1, y);
        }
        lists.front(x + 1, y + s);
        if corners {
            lists.front(x + 2, y + s);
        }
        if left > 1 {
            lists.front(x + 2, y + 2 * s);
            if corners {
                lists.front(x + 2, y + 3 * s);
            }
        }
        if left >= 3 {
            lists.back(bx - 1, by - s);
        }
    }
}

/// The steep line's rise on the second tile: front `(x+1, y)`, corner `(x+2, y)`, then
/// `(x+2, y+s)`; back `(bx−1, by)`, then `(bx−2, by−s)` twice (the corner repeats it).
fn steep_rise_second(walk: &mut Walk, lists: &mut Lists<'_>, meet: bool) {
    let ((x, y), (bx, by), s, corners) = (walk.front, walk.back, walk.step, !walk.thin);
    assert!(s == 1 || s == -1, "a unit step");
    lists.front(x + 1, y);
    if corners {
        lists.front(x + 2, y);
    }
    lists.front(x + 2, y + s);
    lists.back(bx - 1, by);
    if corners {
        lists.back(bx - 2, by - s);
    }
    lists.back(bx - 2, by - s);
    walk.front = (x + 2, y + s);
    walk.back = (bx - 2, by - s);
    if meet && corners {
        lists.front(x + 3, y + s);
    }
    assert!(walk.front.0 <= walk.back.0 + 2, "the ends never pass each other far");
}

#[cfg(test)]
mod tests {
    //! The lists checked against the original's function run instruction by instruction from
    //! its disassembly: a digest of every line from (20, 30) to each tile up to 20 away, with
    //! each pair of flags, and a few lines written out.
    use super::{tile_line, tile_line_on_grid, tiles_max};

    fn line(
        start: (i32, i32),
        end: (i32, i32),
        ends: bool,
        thin: bool,
    ) -> ([(i32, i32); 64], usize) {
        let mut out = [(0, 0); 64];
        let count = tile_line(start, end, ends, thin, &mut out);
        (out, crate::map::index(count))
    }

    #[test]
    fn lines_list_the_originals_tiles() {
        type Case = ((i32, i32), (i32, i32), bool, bool, &'static [(i32, i32)]);
        let cases: [Case; 6] = [
            ((0, 0), (5, 2), true, true, &[(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)]),
            ((5, 2), (0, 0), true, true, &[(5, 2), (4, 2), (3, 1), (2, 1), (1, 0), (0, 0)]),
            ((0, 0), (1, 1), true, false, &[(0, 0), (1, 0), (1, 1)]),
            ((3, 3), (3, 3), true, true, &[(3, 3), (3, 3)]),
            (
                (0, 0),
                (5, 2),
                true,
                false,
                &[(0, 0), (1, 0), (1, 1), (2, 1), (3, 1), (3, 1), (4, 1), (4, 2), (5, 2)],
            ),
            (
                (0, 0),
                (2, 7),
                true,
                true,
                &[(0, 0), (0, 1), (1, 2), (1, 3), (1, 4), (1, 5), (2, 6), (2, 7)],
            ),
        ];
        for (start, end, ends, thin, expected) in cases {
            let (out, count) = line(start, end, ends, thin);
            assert_eq!(&out[..count], expected, "{start:?} to {end:?}");
        }
    }

    #[test]
    fn every_short_line_matches_the_originals_digest() {
        let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
        let mut feed = |value: i32| {
            for byte in value.to_le_bytes() {
                digest = (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        };
        for dx in -20..=20 {
            for dy in -20..=20 {
                for (ends, thin) in [(false, false), (false, true), (true, false), (true, true)] {
                    let (out, count) = line((20, 30), (20 + dx, 30 + dy), ends, thin);
                    assert!(u32::try_from(count).unwrap() <= tiles_max(20), "within the bound");
                    feed(i32::try_from(count).unwrap());
                    for (x, y) in &out[..count] {
                        feed(*x);
                        feed(*y);
                    }
                }
            }
        }
        assert_eq!(digest, DIGEST);
    }

    /// The digest of the original's lists over the same lines (computed from the disassembly).
    const DIGEST: u64 = 0x9dc2_66e1_8de9_24e5;

    /// Over every line from the middle of a 21 by 21 field to each tile of it, both flags:
    /// the list starts on the start and ends on the end, stays inside the two ends' box, holds
    /// no more than [`tiles_max`] tiles, and no step skips a tile (consecutive tiles are
    /// neighbours or the same tile listed twice, the original's own quirk).
    #[test]
    fn every_line_runs_from_its_start_to_its_end_without_gaps() {
        let mut out = [(0, 0); 64];
        for (ends, thin) in [(true, true), (true, false)] {
            for x in -10..=10 {
                for y in -10..=10 {
                    for start in [(0, 0), (3, -2), (-4, 5)] {
                        let end = (start.0 + x, start.1 + y);
                        let count = crate::map::index(tile_line(start, end, ends, thin, &mut out));
                        let tiles = &out[..count];
                        let length = x.unsigned_abs().max(y.unsigned_abs());
                        assert!(count <= crate::map::index(tiles_max(length)), "{start:?}{end:?}");
                        assert_eq!(tiles[0], start, "{start:?} to {end:?} {thin}");
                        assert_eq!(tiles[count - 1], end, "{start:?} to {end:?} {thin}");
                        let (low, high) = (
                            (start.0.min(end.0), start.1.min(end.1)),
                            (start.0.max(end.0), start.1.max(end.1)),
                        );
                        for tile in tiles {
                            assert!(
                                tile.0 >= low.0 - 1 && tile.0 <= high.0 + 1,
                                "{start:?}{end:?}{tile:?}"
                            );
                            assert!(
                                tile.1 >= low.1 - 1 && tile.1 <= high.1 + 1,
                                "{start:?}{end:?}{tile:?}"
                            );
                        }
                        for pair in tiles.windows(2) {
                            let step =
                                ((pair[1].0 - pair[0].0).abs(), (pair[1].1 - pair[0].1).abs());
                            assert!(
                                step.0 <= 1 && step.1 <= 1,
                                "{start:?}{end:?}{pair:?} thin {thin}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A line drawn along an axis lists each tile once, in order, with both ends; a diagonal
    /// of the same flag lists the diagonal.
    #[test]
    fn axis_lines_and_diagonals_are_exact() {
        let (out, count) = line((2, 3), (7, 3), true, true);
        assert_eq!(&out[..count], &[(2, 3), (3, 3), (4, 3), (5, 3), (6, 3), (7, 3)]);
        let (out, count) = line((7, 3), (2, 3), true, true);
        assert_eq!(&out[..count], &[(7, 3), (6, 3), (5, 3), (4, 3), (3, 3), (2, 3)]);
        let (out, count) = line((4, 1), (4, 5), true, true);
        assert_eq!(&out[..count], &[(4, 1), (4, 2), (4, 3), (4, 4), (4, 5)], "along y");
        let (out, count) = line((0, 0), (4, 4), true, true);
        assert_eq!(&out[..count], &[(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
        let (out, count) = line((0, 4), (4, 0), true, true);
        assert_eq!(&out[..count], &[(0, 4), (1, 3), (2, 2), (3, 1), (4, 0)], "down in y");
    }

    /// `tiles_max` is two a step and two more, a bound the longest line on a map still meets.
    /// The tiles on the grid alone are those of the whole line that lie there, in its order,
    /// with either pair of flags and from either end.
    #[test]
    fn a_line_off_the_grid_keeps_its_tiles_on_it() {
        for end in [(-25, -25), (-30, 11), (9, 41), (35, -8), (-3, 5), (12, 14)] {
            for (ends, thin) in [(false, true), (true, false)] {
                for (from, to) in [((10, 12), end), (end, (10, 12))] {
                    let mut whole = [(0, 0); 128];
                    let count = tile_line(from, to, ends, thin, &mut whole);
                    let on = |v: i32| (0..20).contains(&v);
                    let mut wanted = [(0, 0); 128];
                    let mut kept = 0;
                    for tile in &whole[..crate::map::index(count)] {
                        if on(tile.0) && on(tile.1) {
                            wanted[kept] = *tile;
                            kept += 1;
                        }
                    }
                    let mut out = [(0, 0); 42];
                    let count = tile_line_on_grid((from, to), (ends, thin), 20, &mut out);
                    assert_eq!(out[..crate::map::index(count)], wanted[..kept], "{from:?} {to:?}");
                }
            }
        }
    }

    #[test]
    fn the_most_tiles_is_two_a_step_and_two() {
        assert_eq!(tiles_max(0), 2);
        assert_eq!(tiles_max(1), 4);
        assert_eq!(tiles_max(511), 1024);
    }
}
