//! The clump machinery the land stage grows with (`EEClumps`, vtable 10017190, constructor
//! `FUN_10007272`; `notes/random_maps.md` 5.5).
//!
//! One clump object per record holds its clumps' start points (`this+0x14`), the cells each has
//! taken (`this+0x44`) and is to take (`this+0x34`), each clump's size, `round(√(cells per
//! clump))` (the list `this+0x68`), the current clump (`this+0x88`), a heading (`this+4`) and a
//! frontier (`this+0x54`). A subclass decides which cells it may take and what taking one
//! means ([`Field`]: slots 2, 5, 6 and 8, and the extras of slots 4 and 9).
//!
//! - **Init** (`FUN_100079a4`, slot 1): every clump's target is the cells per clump, the first
//!   clump's point is the record's centre, and the heading is aimed ([`Clumps::aim`]).
//! - **One call** (`FUN_1000788f`): a clump with nothing taken starts at its point (slot 4); a
//!   full clump starts the next one ([`Clumps::march`], with [`Clumps::aim`] after each failure,
//!   up to `MaxLoopCount` times), or ends the record when it was the last; otherwise a frontier
//!   cell grows ([`Clumps::grow`], up to `MaxIterationsClumpGrowth` tries), or, with the frontier
//!   empty, the rest of the clump's target moves to a new clump at the end of the list (slot 9).
//!   A failure ends the record.
//! - **Aim** (`FUN_10007e4a`): up to `MaxLoopCount` tries, each turning `(size + 1, 0, 0)` by a
//!   whole random angle; the first turned vector whose cell from the clump's point is
//!   acceptable and has a free neighbour becomes the heading, normalized.
//! - **March** (`FUN_10007b74`, slot 7): the heading is scaled by the clump's size once; up to
//!   `MaxLoopCount` tries, each turning it by `(u·2π − π)·chaos`, starting at the clump's point
//!   plus the turned vector, rounded, and stepping one or two cells at a time along the turned
//!   vector's larger axis to the first acceptable cell with a free neighbour, which becomes the
//!   next clump's point, the turned vector the heading.

use crate::positions::Point;
use crate::random::round_ties_even;
use crate::settings::Generators;
use rts_engine::scalar::{X87, cos, sin};

/// Clumps a record keeps at most: the scripts ask for 3 at most, and each emptied frontier adds
/// one (slot 9). A record that would need more refuses the map ([`Clumps::overflowed`]).
pub const CLUMPS_MAX: usize = 32;
/// `2π` and `π` as the DLL stores them (10017134, 1001714c).
const TWO_PI: f32 = core::f32::consts::TAU;
const PI: f32 = core::f32::consts::PI;
/// The march's step scale, just under 2 (100171b8).
const STRIDE: f32 = f32::from_bits(0x3fff_ffac);
const _: () = assert!(CHAOS_MAX * PI < rts_engine::trig::ANGLE_MAX);
const _: () = assert!(STRIDE < 2.0 && STRIDE > 1.999);
const _: () = assert!(TWO_PI.to_bits() == 0x40c9_0fdb && PI.to_bits() == 0x4049_0fdb);

/// What a clump subclass does with cells: the slots `EEClumps`'s subclasses override.
pub(crate) trait Field {
    /// Slot 2: whether `record` may take `cell`. May draw (the water border, the island gap).
    fn acceptable(&mut self, record: usize, cell: (i32, i32), generators: &mut Generators) -> bool;
    /// Slot 6: whether `cell` is inside the working grid, allowed and free.
    fn free(&self, cell: (i32, i32)) -> bool;
    /// Slot 5: whether `cell` is inside the working grid, allowed and taken.
    fn taken(&self, cell: (i32, i32)) -> bool;
    /// Slot 8's own part, after the base's bookkeeping: `cell` is now `record`'s, in `clump`.
    fn mark(&mut self, record: usize, clump: usize, cell: (i32, i32));
    /// Slot 4's tail: clump `clump` of `record` stands at `point`.
    fn started(&mut self, record: usize, clump: usize, point: Point);
    /// Slot 4's middle: the box of cells a record's first clump claims, if any, `(low, high)`
    /// inclusive.
    fn start_box(&self, record: usize, point: Point) -> Option<((i32, i32), (i32, i32))>;
    /// Whether `cell` is inside the working grid and allowed (`FUN_10002139` on `S+0xf0`).
    fn allowed(&self, cell: (i32, i32)) -> bool;
    /// Slot 9's own part: `record` has one more clump.
    fn added_clump(&mut self, record: usize);
    /// Whether slot 8 marks the cell before the base's bookkeeping (the flat class passes the
    /// base's flag, `FUN_10008084` writing its grid first) rather than after (the land class
    /// writes the owner after the base, `FUN_10009265`).
    fn marks_first(&self) -> bool;
}

/// The settings every clump object reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    /// `MaxLoopCount` (`S+0x38c`): tries to aim, to march, and steps per march.
    pub loops: u32,
    /// `MaxIterationsClumpGrowth` (`S+0x2f8`): growth tries per call.
    pub tries: u32,
    /// The march stops past these (`S+0x384` for the first coordinate, `S+0x37c` for the
    /// second: twice the map's height and width).
    pub high: (i32, i32),
}

/// One record's clumps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clumps {
    record: usize,
    chaos: f32,
    heading: [f32; 3],
    points: [Point; CLUMPS_MAX],
    owned: [u32; CLUMPS_MAX],
    targets: [u32; CLUMPS_MAX],
    sizes: [u32; CLUMPS_MAX],
    count: usize,
    index: usize,
    frontier: usize,
    limits: Limits,
    /// Whether the frontier or the clump list had no room for an entry the plug-in would add.
    overflowed: bool,
}

/// The most a script's chaos may be, either way: the largest number a statement holds
/// (`settings::NUMBER_MAX`), so every chaos a script names is used as it stands. The cosine takes
/// the turns, `(u·2π − π)·chaos`, that this gives.
pub(crate) const CHAOS_MAX: f32 = 32_768.0;

/// `v` turned by `GETransformation::SetOrientationYPR(angle, 0, 0)` (rows `(c, −s, 0)`,
/// `(s, c, 0)`, `(0, 0, 1)`) through `Apply(GEVector const&, GEVector&)` (`lle` 10004b0e):
/// `x' = (z·m02 + y·m01) + x·m00`, `y' = (x·m10 + z·m12) + y·m11`, each stored.
pub(crate) fn turned(angle: f32, v: [f32; 3]) -> [f32; 3] {
    let (c, s) = (cos(angle), sin(angle));
    let x = (X87::load(v[2]) * 0.0 + X87::load(v[1]) * -s + X87::load(v[0]) * c).store();
    let y = (X87::load(v[0]) * s + X87::load(v[2]) * 0.0 + X87::load(v[1]) * c).store();
    let z = (X87::load(v[0]) * 0.0 + X87::load(v[2]) * 1.0 + X87::load(v[1]) * 0.0).store();
    assert!(x.is_finite() && y.is_finite(), "a finite turn");
    assert!(c.abs() <= 1.0 && s.abs() <= 1.0);
    [x, y, z]
}

/// `URandom::NextInSeries` over the modulus, as the DLL divides it on the stack.
fn unit(generators: &mut Generators) -> X87 {
    let next = generators.floats.next_in_series();
    assert!(next < 1 << 31, "a state below the modulus");
    let unit = X87::load_double(f64::from(next) / 2_147_483_648.0);
    assert!((0.0..1.0).contains(&unit.double()));
    unit
}

impl Clumps {
    /// A record's clump object (`FUN_10007272` through the subclass constructors) and its init
    /// (`FUN_100079a4`): `clumps` clumps of `per_clump` cells each, of size `size`, the first at
    /// `center`; then the heading is aimed. `count` is at least 1 and at most [`CLUMPS_MAX`].
    #[allow(clippy::too_many_arguments, reason = "the constructor's own arguments")]
    pub(crate) fn new(
        record: usize,
        (clumps, per_clump, size): (usize, u32, u32),
        chaos: f32,
        center: Point,
        limits: Limits,
        field: &mut impl Field,
        generators: &mut Generators,
    ) -> Clumps {
        assert!((1..=CLUMPS_MAX).contains(&clumps), "the planner bounds the clumps");
        assert!(center.x.is_finite() && center.y.is_finite());
        let mut this = Clumps {
            record,
            chaos,
            heading: [0.0; 3],
            points: [Point::default(); CLUMPS_MAX],
            owned: [0; CLUMPS_MAX],
            targets: [per_clump; CLUMPS_MAX],
            sizes: [size; CLUMPS_MAX],
            count: clumps,
            index: 0,
            frontier: 0,
            limits,
            overflowed: false,
        };
        this.points[0] = center;
        this.aim(field, generators);
        this
    }

    /// Whether this record has finished growing (`this+0x88 == this+0x90`).
    pub(crate) fn done(&self) -> bool {
        assert!(self.index <= self.count);
        assert!(self.count <= CLUMPS_MAX);
        self.index == self.count
    }

    /// The points of the clumps that took cells, in clump order, into `out` (the land
    /// driver's copy into `record+0x10` after the growth, `FUN_1000149a`); returns how many.
    pub(crate) fn seeds(&self, out: &mut [Point]) -> usize {
        let mut count = 0usize;
        for (point, owned) in self.points[..self.count].iter().zip(&self.owned[..self.count]) {
            if *owned != 0 && count < out.len() {
                out[count] = *point;
                count += 1;
            }
        }
        assert!(count <= self.count);
        assert!(count <= out.len());
        count
    }

    /// Whether a fixed list filled up, which the plug-in's never do: the map must be refused.
    pub(crate) fn overflowed(&self) -> bool {
        assert!(self.count <= CLUMPS_MAX);
        assert!(self.index <= self.count);
        self.overflowed
    }

    /// The cells every clump has taken (`FUN_10007783`).
    pub(crate) fn owned(&self) -> u32 {
        let owned = self.owned[..self.count].iter().fold(0u32, |sum, o| sum.wrapping_add(*o));
        assert!(self.count >= 1);
        assert!(self.index <= self.count);
        owned
    }

    /// One call of the interleaved growth (`FUN_1000788f`): whether the record did anything.
    pub(crate) fn step(
        &mut self,
        field: &mut impl Field,
        generators: &mut Generators,
        frontier: &mut [(i32, i32)],
    ) -> bool {
        if self.done() {
            return false;
        }
        let index = self.index;
        let owned = self.owned[index];
        if owned == 0 {
            if self.start(field, generators, frontier) {
                return true;
            }
        } else if owned == self.targets[index] {
            if index + 1 >= self.count {
                self.index = self.count;
                return true;
            }
            for _ in 0..self.limits.loops {
                if self.march(field, generators) {
                    self.index += 1;
                    self.owned[self.index] = 0;
                    assert!(self.index < self.count);
                    return true;
                }
                self.aim(field, generators);
            }
        } else if self.frontier == 0 {
            if self.split(field) {
                return true;
            }
        } else {
            for _ in 0..self.limits.tries {
                if self.grow(field, generators, frontier) {
                    return true;
                }
            }
        }
        // Every failure ends the record, which still counts as progress this round.
        self.index = self.count;
        assert!(self.done());
        true
    }

    /// Growth to completion (`FUN_1000779b`, the flat stage): each clump in turn starts (slot
    /// 4; a refusal ends the record), then grows up to `MaxIterationsClumpGrowth` times its
    /// target per clump tries, stopping once full; an emptied frontier with the clump short
    /// moves the rest to a new clump (slot 9). Then the next clump's point is marched (slot 7,
    /// with the fallback heading after each failure, up to `MaxLoopCount` times); if every try
    /// fails the record ends.
    pub(crate) fn grow_all(
        &mut self,
        field: &mut impl Field,
        generators: &mut Generators,
        frontier: &mut [(i32, i32)],
    ) {
        // `this+0x94`: `MaxIterationsClumpGrowth` times the cells per clump, set at construction.
        let tries = self.limits.tries.wrapping_mul(self.targets[0]);
        assert_eq!(self.index, 0, "a fresh clump object");
        assert_eq!(self.owned(), 0, "nothing taken yet");
        while self.index < self.count {
            if !self.start(field, generators, frontier) {
                return;
            }
            for _ in 0..tries {
                self.grow(field, generators, frontier);
                let short = self.owned[self.index] < self.targets[self.index];
                if !short {
                    break;
                }
                if self.frontier == 0 {
                    // An emptied frontier with room for one more clump moves the rest on.
                    let _ = self.split(field);
                    break;
                }
            }
            if self.index + 1 < self.count && !self.next(field, generators) {
                return;
            }
            self.index += 1;
        }
        assert!(self.index <= self.count);
    }

    /// The next clump's point (`FUN_1000779b`'s second loop): up to `MaxLoopCount` marches,
    /// each failure followed by the fallback heading. Whether one was placed.
    fn next(&mut self, field: &mut impl Field, generators: &mut Generators) -> bool {
        assert!(self.index + 1 < self.count, "a next clump");
        for _ in 0..self.limits.loops {
            if self.march(field, generators) {
                return true;
            }
            self.aim(field, generators);
        }
        assert!(self.index < self.count);
        false
    }

    /// Slot 4 (`FUN_10009019`, through `FUN_1000764b`): the current clump starts at its point's
    /// cell if that is acceptable: the frontier cleared (slot 3), the cell taken, and for a
    /// player's first clump its start box; the clump's circle is written either way.
    fn start(
        &mut self,
        field: &mut impl Field,
        generators: &mut Generators,
        frontier: &mut [(i32, i32)],
    ) -> bool {
        let point = self.points[self.index];
        let floor = crate::catalog::floor;
        let cell = (floor(point.x), floor(point.y));
        let accepted = field.acceptable(self.record, cell, generators);
        if accepted {
            self.frontier = 0;
            self.take(field, cell, frontier);
            if self.index == 0 {
                if let Some((low, high)) = field.start_box(self.record, point) {
                    self.stamp(field, (low, high), frontier);
                }
            }
        }
        field.started(self.record, self.index, point);
        assert!(!accepted || self.owned[self.index] >= 1, "an accepted start is taken");
        assert!(self.index < self.count);
        accepted
    }

    /// The start box: every allowed, free cell from `low` to `high`, column by column, taken
    /// (`FUN_10009019`; no draws).
    fn stamp(
        &mut self,
        field: &mut impl Field,
        (low, high): ((i32, i32), (i32, i32)),
        frontier: &mut [(i32, i32)],
    ) {
        assert!(low.0 <= high.0 && low.1 <= high.1, "the box holds its start");
        assert!(high.0 - low.0 < 1 << 16, "script boxes are small");
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                if field.allowed((x, y)) && field.free((x, y)) {
                    self.take(field, (x, y), frontier);
                }
            }
        }
    }

    /// Slot 8: the base's bookkeeping (`FUN_10008084`: counted, onto the frontier when a
    /// neighbour is free, then the taken neighbours with no free neighbour left off it,
    /// `FUN_10008104`), with the subclass's mark before or after it ([`Field::marks_first`]).
    /// With the mark after, the cell itself is still free while its neighbours are tested, so
    /// none leaves the frontier.
    fn take(&mut self, field: &mut impl Field, cell: (i32, i32), frontier: &mut [(i32, i32)]) {
        assert!(field.free(cell), "only a free cell is taken");
        let first = field.marks_first();
        if first {
            field.mark(self.record, self.index, cell);
        }
        self.owned[self.index] = self.owned[self.index].wrapping_add(1);
        if free_neighbour(field, cell) {
            if self.frontier < frontier.len() {
                frontier[self.frontier] = cell;
                self.frontier += 1;
            } else {
                self.overflowed = true;
            }
        }
        let (x, y) = cell;
        for neighbour in [(x, y + 1), (x, y - 1), (x + 1, y), (x - 1, y)] {
            if field.taken(neighbour) && !free_neighbour(field, neighbour) {
                self.forget(neighbour, frontier);
            }
        }
        if !first {
            field.mark(self.record, self.index, cell);
        }
        assert!(!field.free(cell), "a taken cell is no longer free");
    }

    /// Every frontier entry equal to `cell` removed, order kept (`FUN_1000771b`).
    fn forget(&mut self, cell: (i32, i32), frontier: &mut [(i32, i32)]) {
        let mut at = 0;
        while at < self.frontier {
            if frontier[at] == cell {
                frontier.copy_within(at + 1..self.frontier, at);
                self.frontier -= 1;
            } else {
                at += 1;
            }
        }
        assert!(self.frontier <= frontier.len());
        assert!(!frontier[..self.frontier].contains(&cell));
    }

    /// One growth try (`FUN_100073a5`): a frontier cell and a direction from R1, then the four
    /// neighbours from that direction round, `(x, y + 1)`, `(x + 1, y)`, `(x, y − 1)`,
    /// `(x − 1, y)`; the first acceptable one is taken. After four refusals the cell leaves the
    /// frontier, order kept, and the try failed.
    fn grow(
        &mut self,
        field: &mut impl Field,
        generators: &mut Generators,
        frontier: &mut [(i32, i32)],
    ) -> bool {
        if self.frontier == 0 {
            return false;
        }
        let last = i32::try_from(self.frontier - 1).expect("small");
        let pick = usize::try_from(generators.integers.integer(0, last)).expect("non-negative");
        let mut direction = usize::try_from(generators.integers.integer(0, 3)).expect("small");
        assert!(pick < self.frontier, "the draw is within the frontier");
        let (x, y) = frontier[pick];
        for _ in 0..4 {
            let cell = [(x, y + 1), (x + 1, y), (x, y - 1), (x - 1, y)][direction];
            if field.acceptable(self.record, cell, generators) {
                self.take(field, cell, frontier);
                return true;
            }
            direction = (direction + 1) & 3;
        }
        frontier.copy_within(pick + 1..self.frontier, pick);
        self.frontier -= 1;
        assert!(self.frontier < frontier.len());
        false
    }

    /// Slot 9 (`FUN_1000931d`, `FUN_100081bd`): the current clump ends at what it has taken,
    /// and a new clump at the end of the list, at the origin, takes the rest of its target and
    /// its size. Whether there was room for it.
    fn split(&mut self, field: &mut impl Field) -> bool {
        if self.count >= CLUMPS_MAX {
            self.overflowed = true;
            return false;
        }
        let index = self.index;
        let rest = self.targets[index].wrapping_sub(self.owned[index]);
        let added = self.count;
        self.count += 1;
        self.points[added] = Point::default();
        self.owned[added] = 0;
        self.targets[added] = rest;
        self.sizes[added] = self.sizes[index];
        self.targets[index] = self.owned[index];
        field.added_clump(self.record);
        assert!(self.count <= CLUMPS_MAX);
        assert!(index < added);
        true
    }

    /// The fallback heading (`FUN_10007e4a`): cleared, then up to `MaxLoopCount` tries, each
    /// `(f32(size + 1), 0, 0)` turned by `u·2π − π` from R0; the turned vector is the heading,
    /// and the first whose cell, the floors of the clump's point plus it, is acceptable and has
    /// a free neighbour ends the search, the heading normalized. Whether one was found.
    fn aim(&mut self, field: &mut impl Field, generators: &mut Generators) -> bool {
        self.heading = [0.0; 3];
        let floor = crate::catalog::floor;
        #[allow(clippy::cast_precision_loss, reason = "small sizes, exact as the DLL loads them")]
        let reach = (X87::load(self.sizes[self.index] as f32) + 1.0).store();
        for _ in 0..self.limits.loops {
            let angle = (unit(generators) * TWO_PI - PI).store();
            self.heading = turned(angle, [reach, 0.0, 0.0]);
            let point = self.points[self.index];
            let x = floor((X87::load(point.x) + self.heading[0]).store());
            let y = floor((X87::load(point.y) + self.heading[1]).store());
            if field.acceptable(self.record, (x, y), generators) && free_neighbour(field, (x, y)) {
                let (nx, ny) = crate::positions::normalized((self.heading[0], self.heading[1]));
                self.heading = [nx, ny, 0.0];
                return true;
            }
        }
        assert!(reach >= 1.0);
        assert!(self.heading.iter().all(|v| v.is_finite()));
        false
    }

    /// Slot 7, the next clump's point (`FUN_10007b74`): see the module's notes. Whether one was
    /// found; the march writes the point of clump `index + 1`.
    fn march(&mut self, field: &mut impl Field, generators: &mut Generators) -> bool {
        assert!(self.index + 1 < self.count, "a next clump to place");
        #[allow(clippy::cast_precision_loss, reason = "small sizes, exact as the DLL loads them")]
        let size = self.sizes[self.index] as f32;
        self.heading = self.heading.map(|v| (X87::load(size) * v).store());
        for _ in 0..self.limits.loops {
            let angle = ((unit(generators) * TWO_PI - PI) * self.chaos).store();
            let turn = turned(angle, self.heading);
            let point = self.points[self.index];
            let x = round_ties_even(f64::from((X87::load(point.x) + turn[0]).store()));
            let y = round_ties_even(f64::from((X87::load(point.y) + turn[1]).store()));
            let (nx, ny) = crate::positions::normalized((turn[0], turn[1]));
            let (nx, ny) = ((X87::load(nx) * STRIDE).store(), (X87::load(ny) * STRIDE).store());
            let (mut dx, mut dy) = (round_ties_even(f64::from(nx)), round_ties_even(f64::from(ny)));
            if nx.abs() <= ny.abs() {
                dx = 0;
            } else {
                dy = 0;
            }
            if let Some(cell) = self.walk(field, generators, (x, y), (dx, dy)) {
                #[allow(clippy::cast_precision_loss, reason = "small cells")]
                let next = Point { x: cell.0 as f32, y: cell.1 as f32 };
                self.points[self.index + 1] = next;
                let (hx, hy) = crate::positions::normalized((turn[0], turn[1]));
                self.heading = [hx, hy, 0.0];
                return true;
            }
        }
        assert!(self.heading.iter().all(|v| v.is_finite()));
        false
    }

    /// The march's walk: up to `MaxLoopCount` steps of `(dx, dy)` from `start`, stopping when it
    /// heads further out of the working grid; the first acceptable cell with a free neighbour.
    fn walk(
        &self,
        field: &mut impl Field,
        generators: &mut Generators,
        start: (i32, i32),
        (dx, dy): (i32, i32),
    ) -> Option<(i32, i32)> {
        assert!(dx == 0 || dy == 0, "one axis");
        assert!(dx.abs() <= 2 && dy.abs() <= 2, "steps under two cells");
        let (mut x, mut y) = start;
        for _ in 0..self.limits.loops {
            let out = (x < 0 && dx < 0)
                || (y < 0 && dy < 0)
                || (x > self.limits.high.0 && dx > 0)
                || (y > self.limits.high.1 && dy > 0);
            if out {
                return None;
            }
            if field.acceptable(self.record, (x, y), generators) && free_neighbour(field, (x, y)) {
                return Some((x, y));
            }
            x += dx;
            y += dy;
        }
        None
    }
}

/// Whether one of `cell`'s four neighbours is free (`FUN_10007a3a`, slot 6 on `(x, y + 1)`,
/// `(x, y − 1)`, `(x + 1, y)`, `(x − 1, y)`; no draws, so the order is the DLL's only for
/// form).
fn free_neighbour(field: &impl Field, (x, y): (i32, i32)) -> bool {
    let free = [(x, y + 1), (x, y - 1), (x + 1, y), (x - 1, y)].iter().any(|c| field.free(*c));
    assert!(x > i32::MIN + 1 && y > i32::MIN + 1, "small cells");
    free
}

#[cfg(test)]
mod tests {
    use super::{PI, STRIDE, TWO_PI, turned};

    /// The DLL's constants are the `f32` values of `2π`, `π` and just under 2, read from the
    /// image (10017134, 1001714c, 100171b8).
    #[test]
    fn constants() {
        assert_eq!(TWO_PI, 2.0 * core::f32::consts::PI);
        assert_eq!(PI, core::f32::consts::PI);
        assert_eq!(STRIDE, 1.99999);
    }

    /// A turn by zero keeps the vector; a quarter turn takes `+x` to `+y`, as `SetOrientationYPR`
    /// turns counter-clockwise (rows `(c, −s)` and `(s, c)`).
    #[test]
    fn turns() {
        assert_eq!(turned(0.0, [3.0, 4.0, 0.0]), [3.0, 4.0, 0.0]);
        let quarter = turned(core::f32::consts::FRAC_PI_2, [5.0, 0.0, 0.0]);
        assert!(quarter[0].abs() < 1.0e-3, "{quarter:?}");
        assert!((quarter[1] - 5.0).abs() < 1.0e-3, "{quarter:?}");
    }
}
