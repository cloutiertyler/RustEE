//! Map sizes, the placement rings, and the start positions of players and neutral land
//! (`notes/random_maps.md` 3, 5.2 to 5.4; `Default.dll` `FUN_10002438` and `FUN_10002173`).
//!
//! Players are scattered on the player ring (radius uniform, angle uniform), relaxed apart until
//! the closest distance settles, chained into teams so that team members sit next to each
//! other, and pushed outward from the centre while the start box stays on the map. Outer
//! neutrals are scattered on the player ring and relaxed against the players; inner neutrals on
//! the neutral ring.
//!
//! Every step follows the plug-in's code: the relaxation against fixed points (`FUN_1000b419`)
//! moves only the free point of a pair that holds a player.

use crate::random::Random;
use crate::script::Error;
use crate::settings::Settings;
use rts_engine::scalar::{X87, cos, sin, sqrt};

/// Tiles per side by size class, tiny to gigantic (`FUN_00524e1f`); maps are square.
pub const SIDES: [u32; 6] = [42, 58, 75, 105, 160, 220];
/// Start positions and neutral centres at most.
pub const RECORDS_MAX: usize = 96;
/// The most `MaxLoopCount` may ask for, as `crate::pipeline` checks it: NeoEE's scripts ask for
/// up to 2,000 (`_zzPerfect Island3`), the shipped ones for less than half of that.
const LOOPS_MAX: usize = 10_000;
/// 1 / (2√2): the diamond's half-diagonal per grid tile (`EERandomMap_cpp_0066e07e`).
const HALF_DIAGONAL: f32 = 0.353_553_39;
const TAU: f32 = core::f32::consts::TAU;

/// A point on the `N × N` grid, `N` twice the side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    /// The straight distance to `other`.
    pub fn distance(self, other: Point) -> f32 {
        let (dx, dy) = (other.x - self.x, other.y - self.y);
        let distance = sqrt(dx * dx + dy * dy);
        assert!(distance >= 0.0 && distance.is_finite());
        assert!(self != other || distance == 0.0, "a point is where it is");
        distance
    }
}

/// The map's shape: a `side × side` map on an `N × N` grid, `N = 2 · side`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub side: u32,
}

impl Shape {
    pub fn new(size: u8) -> Shape {
        assert!(usize::from(size) < SIDES.len(), "the caller checks the size class");
        let shape = Shape { side: SIDES[usize::from(size)] };
        assert!(shape.side >= 42);
        shape
    }

    /// The grid's side, `N`.
    pub fn grid(self) -> u32 {
        assert!(self.side <= 220);
        assert!(SIDES.contains(&self.side), "a size class's side");
        self.side * 2
    }

    /// The centre of the grid.
    pub fn center(self) -> Point {
        #[allow(clippy::cast_precision_loss, reason = "small grids")]
        let half = (self.grid() / 2) as f32;
        assert!(half > 0.0);
        assert!(half * 2.0 == self.grid() as f32, "the grid is even");
        Point { x: half, y: half }
    }

    /// The side of the plug-in's cell grids as the port keeps them, `N + 1`: the allowed grid
    /// (`S+0xf0`) holds the mesh's vertices, whose rows reach column and row `N`.
    pub fn cells(self) -> u32 {
        let cells = self.grid() + 1;
        assert!(cells > self.grid());
        assert!(cells <= 441, "the gigantic map's vertex rows");
        cells
    }

    /// Whether tile `(x, y)` exists: the engine's tile rows (`FUN_005182e2`; `notes/world.md`
    /// 1.2), from `height − 1 − y` (falling to 0, held for two rows, then rising) to
    /// `height + y` (rising to `N − 1`, held for two rows, then falling). That is the closed
    /// diamond: its four edge lines hold tiles, which the pathing and the starting units refuse
    /// ([`Shape::on_border`]) but the map, the painter and the mesh keep.
    pub fn on_map(self, x: i32, y: i32) -> bool {
        let (w, h) =
            (i32::try_from(self.side).expect("small"), i32::try_from(self.side).expect("small"));
        assert_eq!(w, h, "random maps are square");
        let inside = x + y > h - 2 && x + y < 2 * w + h && y - x <= h && x - y <= h;
        assert!(!inside || (x >= 0 && y >= 0), "the diamond lies in the grid");
        inside
    }

    /// Whether tile `(x, y)` lies on one of the diamond's four edge lines, `x + y = H − 1`,
    /// `x + y = 2W + H − 1`, `y − x = H` and `x − y = H`: an existing tile the pathing modifiers
    /// and the random map's starting units refuse.
    pub fn on_border(self, x: i32, y: i32) -> bool {
        let (w, h) =
            (i32::try_from(self.side).expect("small"), i32::try_from(self.side).expect("small"));
        let border = x + y == h - 1 || x + y == 2 * w + h - 1 || y - x == h || x - y == h;
        assert!(!border || self.on_map(x, y) || !(0..=2 * w).contains(&x), "edge lines");
        border && self.on_map(x, y)
    }

    /// Whether cell `(x, y)` is allowed (`EERandomMap::CreateValidMap` 0066c836): a vertex of the
    /// mesh's rows (`GETerrainMesh::CreateFlatMesh`, one wider than the tile rows and held for
    /// three rows at each edge), which are exactly the corners of the existing tiles. The
    /// plug-in grows land, places starts and tests resources against this grid.
    pub fn allowed(self, x: i32, y: i32) -> bool {
        let allowed = self.on_map(x, y)
            || self.on_map(x - 1, y)
            || self.on_map(x, y - 1)
            || self.on_map(x - 1, y - 1);
        assert!(!allowed || (x >= 0 && y >= 0), "the vertices lie in the grid");
        assert!(!allowed || (x <= self.grid() as i32 && y <= self.grid() as i32));
        allowed
    }

    /// Whether the box `FUN_10013628` reads around cell `(x, y)` with margin `m` has all four
    /// corners allowed: `(x − m, y − m)`, `(x − m, y + 1 + m)`, `(x + 1 + m, y − m)` and
    /// `(x + 1 + m, y + 1 + m)`, the box of the tile `(x, y)` widened by `m` on every side.
    pub(crate) fn box_allowed(self, x: i32, y: i32, margin: i32) -> bool {
        let (low, high) = (margin, 1 + margin);
        let corners =
            [(x - low, y - low), (x - low, y + high), (x + high, y - low), (x + high, y + high)];
        let all = corners.iter().all(|(cx, cy)| self.allowed(*cx, *cy));
        assert!(!all || margin < 0 || self.allowed(x, y), "the diamond is convex");
        assert!(corners[0].0 <= corners[3].0 || margin < 0, "corners in order");
        all
    }
}

/// An annulus around the centre, in tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub center: Point,
    pub inner: f32,
    pub outer: f32,
}

impl Ring {
    /// The ring between fractions `inner` and `outer` of the usable radius `(N − P) / (2√2)`,
    /// `P` the start box's largest extent (`EERandomMap_cpp_0066e07e`). The radius stays on the
    /// x87 stack: only its products with the fractions are stored (0066e40c..0066e448). Rounding
    /// it first moves a bound by one unit in the last place on some sizes, which the neutral
    /// centres' relaxation can grow into whole tiles, and so into another map.
    pub fn new(shape: Shape, start_extent: f32, inner: f32, outer: f32) -> Ring {
        #[allow(clippy::cast_precision_loss, reason = "small grids")]
        let radius = (X87::load(shape.grid() as f32) - start_extent) * HALF_DIAGONAL;
        let bound = |fraction: f32| (radius * fraction).store();
        let ring = Ring { center: shape.center(), inner: bound(inner), outer: bound(outer) };
        assert!(radius > 0.0, "the start box fits the grid");
        assert!(ring.inner.is_finite() && ring.outer.is_finite());
        ring
    }
}

/// Scatters `points` on `ring` (`FUN_1000b0fc`): radius uniform in `[inner, outer]`, then the
/// angle, `(0, r)` rotated about the centre; R0 draws the radius, then the angle.
pub fn scatter(points: &mut [Point], ring: &Ring, floats: &mut Random) {
    assert!(points.len() <= RECORDS_MAX);
    for point in points.iter_mut() {
        // `(outer − inner) · (NextInSeries / 2^31) + inner` on the x87 stack, stored once.
        let radius = ((X87::load(ring.outer) - ring.inner) * X87::load_double(floats.fraction())
            + ring.inner)
            .store();
        let angle = (floats.quotient() * TAU).store();
        assert!((0.0..=TAU).contains(&angle), "a turn at most");
        *point = Point {
            x: ring.center.x - radius * sin(angle),
            y: ring.center.y + radius * cos(angle),
        };
    }
    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

/// How relaxation settles (`ConvergentSampleSize`, `ConvergentThreshold`, `MaxLoopCount`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relaxation {
    pub sample_size: u32,
    pub threshold: f32,
    pub loops_max: u32,
}

/// The closest pair by squared distance, the first point free (`fixed..`): for each free point
/// `i` in order, every later free point and then every fixed one (`FUN_1000af40` with no fixed
/// points; `FUN_1000afa8` against the players). `GE2DPoint::DistanceToSquared` in extended
/// precision against the best so far, stored, from `FLT_MAX`; the first pair on ties. Returns
/// the pair and the stored squared distance.
fn closest_squared(points: &[Point], fixed: usize) -> (usize, usize, f32) {
    let squared = |a: Point, b: Point| {
        let (dx, dy) = (X87::load(a.x) - b.x, X87::load(a.y) - b.y);
        dx * dx + dy * dy
    };
    let mut best = (fixed, fixed, f32::MAX);
    for i in fixed..points.len() {
        for j in (i + 1..points.len()).chain(0..fixed) {
            let distance = squared(points[i], points[j]);
            if distance < best.2 {
                best = (i, j, distance.store());
            }
        }
    }
    assert!(best.0 >= fixed, "the first point of the pair is free");
    assert!(best.2 >= 0.0, "a squared distance");
    best
}

/// One relaxation step (`FUN_1000b1f0`; `FUN_1000b419` against fixed points; step 1.0): the
/// closest pair `(a, b)` moves apart along `v`, the normalized `a − b` (each difference stored):
/// `a + v`, then, unless `b` is a fixed point, `b − v`, each component stored. A moved point
/// beyond the ring's outer radius (its squared distance from the centre above `round(outer²)`,
/// the square stored before rounding) or inside the inner one (below `round(inner²)`) returns to
/// that radius along its normalized offset: each offset component times the radius, stored,
/// plus the centre, stored. `FUN_1000b419` finds `b` among the fixed points by address and
/// returns before moving it.
fn step(points: &mut [Point], fixed: usize, ring: &Ring) {
    let square = |r: f32| X87::load((X87::load(r) * r).store()).round();
    let (inner, outer) = (square(ring.inner), square(ring.outer));
    #[allow(clippy::cast_precision_loss, reason = "fild then fstp dword, as the original")]
    let outer_limit = outer as f32;
    let (i, j, _) = closest_squared(points, fixed);
    let (a, b) = (points[i], points[j]);
    let v = normalized(((X87::load(a.x) - b.x).store(), (X87::load(a.y) - b.y).store()));
    let project = |p: Point| -> Point {
        let (dx, dy) = (X87::load(p.x) - ring.center.x, X87::load(p.y) - ring.center.y);
        let squared = dx * dx + dy * dy;
        let radius = if squared > outer_limit {
            ring.outer
        } else if squared < X87::load_double(f64::from(inner)) {
            ring.inner
        } else {
            return p;
        };
        let w = normalized((
            (X87::load(p.x) - ring.center.x).store(),
            (X87::load(p.y) - ring.center.y).store(),
        ));
        let w = ((X87::load(radius) * w.0).store(), (X87::load(w.1) * radius).store());
        Point {
            x: (X87::load(ring.center.x) + w.0).store(),
            y: (X87::load(ring.center.y) + w.1).store(),
        }
    };
    points[i] = project(Point {
        x: (X87::load(v.0) * 1.0f32 + a.x).store(),
        y: (X87::load(v.1) * 1.0f32 + a.y).store(),
    });
    assert!(i != j, "two points of the pair");
    if j < fixed {
        return;
    }
    points[j] = project(Point {
        x: (X87::load(b.x) - X87::load(v.0) * 1.0f32).store(),
        y: (X87::load(b.y) - X87::load(v.1) * 1.0f32).store(),
    });
    assert!(points[i].x.is_finite() && points[j].x.is_finite());
}

/// Relaxes the free points (`fixed..`) apart, against each other and the fixed ones
/// (`FUN_1000ae2c` then `FUN_1000ad52` with no fixed points, `FUN_1000aeb3` then `FUN_1000ad9b`
/// against the players): batches of `ConvergentSampleSize` steps, each summing the closest
/// squared distance after the step (stored `f32`), until a batch's mean `sum / size` differs by
/// less than the threshold from the last (the first from 0), or `MaxLoopCount` batches; then,
/// from 0, steps while the closest squared distance is at most that mean (stored), at most
/// `MaxLoopCount` of them (the disassembly at 1000ad5e: `ja` past the mean ends it, and so does
/// the count; Ghidra's condition reads otherwise). The callers relax only two free points or
/// more (`FUN_10002173` tests the count; the players' stage has at least two).
pub fn relax(points: &mut [Point], fixed: usize, ring: &Ring, relaxation: Relaxation) {
    assert!(fixed <= points.len());
    if points.len() - fixed < 2 {
        return;
    }
    #[allow(clippy::cast_precision_loss, reason = "a script count")]
    let sample = relaxation.sample_size as f32;
    let mut mean = X87::load(0.0);
    let mut previous = 0.0f32;
    for batch in 0..relaxation.loops_max {
        if batch > 0 {
            previous = mean.store();
        }
        let (mut sum, mut steps) = (0.0f32, 0u32);
        #[allow(clippy::cast_precision_loss, reason = "a step count")]
        while (steps as f32) < sample {
            step(points, fixed, ring);
            sum = (X87::load(closest_squared(points, fixed).2) + sum).store();
            steps += 1;
        }
        mean = X87::load(sum) / sample;
        if (mean - previous).abs() < relaxation.threshold {
            break;
        }
    }
    let mean = mean.store();
    let mut closest = 0.0f32;
    let mut steps = 0u32;
    // `ja` past the mean ends it; an unordered comparison does not.
    while closest.partial_cmp(&mean) != Some(core::cmp::Ordering::Greater)
        && steps < relaxation.loops_max
    {
        step(points, fixed, ring);
        closest = closest_squared(points, fixed).2;
        steps += 1;
    }
    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
}

/// Orders `points` into a chain so that each team takes neighbouring points (`FUN_1000263c`).
///
/// For every candidate first point `c` in order, a walker starts at `c` moved 0.01 in x
/// (`DAT_10017138`) over the list of all points: each team in turn, `sizes[t]` times, hops to
/// the nearest point left (`FUN_1000adea`: `GE2DPoint::DistanceToSquared` in extended
/// precision, the first of equals, its value stored), adds that squared hop to the cost (stored
/// `f32`) and removes the point; after each team, while points remain, the squared hop to the
/// nearest one left is taken back off without moving, so the hops between teams are free. The
/// cheapest walk wins (strict `<` from `FLT_MAX`, the first on ties) and is walked again to give
/// each team its points: `order` lists them team after team.
pub fn chain(points: &[Point], sizes: &[usize], order: &mut [usize]) {
    assert_eq!(points.len(), order.len());
    assert!(points.len() <= RECORDS_MAX);
    assert_eq!(sizes.iter().sum::<usize>(), points.len(), "every point to a team");
    let walk = |first: usize, order: &mut [usize]| -> f32 {
        let mut left = [0usize; RECORDS_MAX];
        let mut remaining = points.len();
        (0..remaining).for_each(|i| left[i] = i);
        let mut at =
            Point { x: (X87::load(points[first].x) + 0.01f32).store(), y: points[first].y };
        let nearest = |at: Point, left: &[usize]| -> (usize, f32) {
            let mut best = (0usize, f32::MAX);
            for (slot, index) in left.iter().enumerate() {
                let (dx, dy) =
                    (X87::load(at.x) - points[*index].x, X87::load(at.y) - points[*index].y);
                let squared = dx * dx + dy * dy;
                if squared < best.1 {
                    best = (slot, squared.store());
                }
            }
            best
        };
        let (mut cost, mut filled) = (0.0f32, 0usize);
        for &size in sizes {
            for _ in 0..size {
                let (slot, squared) = nearest(at, &left[..remaining]);
                let index = left[slot];
                cost = (X87::load(squared) + cost).store();
                at = points[index];
                left.copy_within(slot + 1..remaining, slot);
                remaining -= 1;
                order[filled] = index;
                filled += 1;
            }
            if remaining > 0 {
                cost = (X87::load(cost) - nearest(at, &left[..remaining]).1).store();
            }
        }
        assert_eq!(remaining, 0, "every point walked");
        cost
    };
    let mut scratch = [0usize; RECORDS_MAX];
    let (mut best, mut best_first) = (f32::MAX, 0usize);
    for first in 0..points.len() {
        let cost = walk(first, &mut scratch[..points.len()]);
        if cost < best {
            (best, best_first) = (cost, first);
        }
    }
    if !points.is_empty() {
        walk(best_first, order);
    }
    assert!(best_first < points.len().max(1));
}

/// Team spread (`FUN_100034e8`): within each team, members sorted by their angle about `center`,
/// a gap above `max_angle` (radians) between neighbours closes to exactly `max_angle`; each
/// member keeps its radius. **[likely]** in the notes.
pub fn spread(points: &mut [Point], teams: &[u8], center: Point, max_angle: f32) {
    assert_eq!(points.len(), teams.len());
    assert!(points.len() <= 16);
    if max_angle.is_nan() || max_angle <= 0.0 {
        return;
    }
    let mut seen = [false; 256];
    for &team in teams {
        if core::mem::replace(&mut seen[usize::from(team)], true) {
            continue;
        }
        let mut members = [0usize; 16];
        let mut count = 0usize;
        for index in (0..points.len()).filter(|i| teams[*i] == team) {
            members[count] = index;
            count += 1;
        }
        assert!(count >= 1 && count <= points.len(), "a team has its members");
        if count > 1 {
            spread_team(points, &members[..count], center, max_angle);
        }
    }
}

/// `x` brought into `[−π, π]` by whole turns (`FUN_10003aad`), each turn stored.
fn wrap(mut x: f32) -> f32 {
    const PI_F: f32 = core::f32::consts::PI;
    for _ in 0..64 {
        if x <= PI_F {
            break;
        }
        x -= TAU;
    }
    for _ in 0..64 {
        if x >= -PI_F {
            break;
        }
        x += TAU;
    }
    assert!(x.is_finite());
    x
}

/// One team of two or more (`FUN_100034e8`): each member's radius (`GetMagnitude` of its offset
/// from the centre, each difference stored) and angle (`UMArcTan2(−dx, dy)`), kept relative to
/// a running mean angle (the first member's, then moved by each later one's wrapped difference
/// over its count, every earlier relative angle moved back by the same); sorted by relative
/// angle (an exchange sort, strict `<`); gaps above `max_angle` closed from the middle member
/// outward; then every member placed again at the mean plus its angle, `(0, r)` turned by
/// `SetOrientationYPR` about the centre.
fn spread_team(points: &mut [Point], members: &[usize], center: Point, max_angle: f32) {
    let n = members.len();
    // Each entry: relative angle, radius, member slot.
    let mut entries = [(0.0f32, 0.0f32, 0usize); 16];
    let mut mean = 0.0f32;
    for (k, &index) in members.iter().enumerate() {
        let p = points[index];
        let (dx, dy) = ((X87::load(p.x) - center.x).store(), (X87::load(p.y) - center.y).store());
        let radius =
            (X87::load(dx) * dx + X87::load(dy) * dy + X87::load(0.0) * 0.0).sqrt().store();
        let angle = rts_engine::scalar::atan2(-dx, dy);
        entries[k] = (angle, radius, k);
        if k == 0 {
            (mean, entries[0].0) = (angle, 0.0);
            continue;
        }
        let difference = wrap((X87::load(angle) - mean).store());
        #[allow(clippy::cast_precision_loss, reason = "a team's size")]
        let count = (k + 1) as f32;
        let delta = (X87::load(difference) / count).store();
        mean = wrap((X87::load(difference) / count + mean).store());
        entries[k].0 = wrap((X87::load(angle) - mean).store());
        for entry in &mut entries[..k] {
            entry.0 = wrap((X87::load(entry.0) - delta).store());
        }
    }
    for i in 0..n.saturating_sub(1) {
        for j in i + 1..n {
            if entries[j].0 < entries[i].0 {
                entries.swap(i, j);
            }
        }
    }
    // From the middle outward: the low side against its upper neighbour, the high side
    // against its lower one.
    let middle = n / 2;
    for step in 1..=n {
        let (low, high) = (middle.checked_sub(step), middle + step);
        if let Some(low) = low {
            if (X87::load(entries[low + 1].0) - entries[low].0) > max_angle {
                entries[low].0 = (X87::load(entries[low + 1].0) - max_angle).store();
            }
        } else if high >= n {
            break;
        }
        if high < n && (X87::load(entries[high].0) - entries[high - 1].0) > max_angle {
            entries[high].0 = (X87::load(max_angle) + entries[high - 1].0).store();
        }
    }
    for &(angle, radius, slot) in &entries[..n] {
        let turned = (X87::load(mean) + angle).store();
        let (c, s) = (cos(turned), sin(turned));
        let (x, y) = ((X87::load(-s) * radius).store(), (X87::load(c) * radius).store());
        points[members[slot]] =
            Point { x: (X87::load(center.x) + x).store(), y: (X87::load(y) + center.y).store() };
    }
    assert!(n <= 16, "a team of players");
}

/// Moves `point` outward from the centre by `push`, reducing the push by 1.0 per failed try, while
/// the box of half-size `margin` around the rounded position stays on the map (`FUN_10003ae0`).
/// The record takes the rounded position, a whole tile (`pfVar1 = (float)uVar3`); it keeps the
/// old position when every try fails.
///
/// The direction is `GEVector::Normalize` (engine 10001a71) of `(x − cx, y − cy, 0)`, each
/// difference stored: the double root of the squared length, a zero vector within `1e−4` of 0,
/// else each component times the root's reciprocal, stored. A try's point is
/// `round(f32(ux·push + x))` and `round(f32(y + f32(uy·push)))` (the disassembly at 10003c93
/// stores the second product first); it must lie inside the working grid (`G`, unsigned), on an
/// allowed cell, and the box `FUN_10013628` reads (corners `x − m` and `x + 1 + m`, `y − m` and
/// `y + 1 + m`) allowed at all four corners. The push itself is an `f32`, one less per try.
pub fn push(point: Point, shape: Shape, push: f32, margin: i32, tries: u32) -> Point {
    let center = shape.center();
    let (ux, uy) = normalized((point.x - center.x, point.y - center.y));
    let working = i64::from(crate::heights::working_side(shape.grid()));
    let mut push = push;
    for _ in 0..tries {
        let x = X87::load(ux) * push + point.x;
        let y = point.y + X87::load((X87::load(uy) * push).store());
        let (x, y) = (X87::load(x.store()).round(), X87::load(y.store()).round());
        // Compared unsigned with the working grid's side: a negative or indefinite point (a
        // push left at the reader's sentinel, `Settings::number`) fails, as the original's
        // does.
        let inside = (0..working).contains(&i64::from(x)) && (0..working).contains(&i64::from(y));
        if inside && shape.allowed(x, y) && shape.box_allowed(x, y, margin) {
            #[allow(clippy::cast_precision_loss, reason = "small grids")]
            return Point { x: x as f32, y: y as f32 };
        }
        push -= 1.0;
    }
    assert!(margin >= 0);
    assert!(point.x.is_finite() && point.y.is_finite());
    point
}

/// `GEVector::Normalize` (engine 10001a71) of a level vector: the double root of
/// `(x² + y²) + 0²` (`GetMagnitude`), a zero vector within `LENGTH_MIN` of 0, else each
/// component times the root's reciprocal on the stack, stored.
pub(crate) fn normalized((x, y): (f32, f32)) -> (f32, f32) {
    const LENGTH_MIN: f32 = f32::from_bits(0x38d1_b717);
    let squared = X87::load(x) * x + X87::load(y) * y + X87::load(0.0) * 0.0;
    let length = squared.sqrt();
    let near = f64::from(LENGTH_MIN);
    if (-near..=near).contains(&length.double()) {
        return (0.0, 0.0);
    }
    let inverse = 1.0 / length;
    let unit = ((inverse * x).store(), (inverse * y).store());
    assert!(unit.0.abs() <= 1.0 + 1.0e-6 && unit.1.abs() <= 1.0 + 1.0e-6, "a unit vector");
    assert!(length.double() > 0.0, "a length");
    unit
}

/// Start positions and neutral centres, by index: players first, then outer and inner neutrals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Starts {
    pub points: [Point; RECORDS_MAX],
    pub players: usize,
    pub outer_neutrals: usize,
    pub inner_neutrals: usize,
    /// The players in record order (`S+0xe0`), as the stages that go "per player" visit them: their
    /// own order, whatever their teams (`FUN_10002438` makes a record for each id from 1 up, and
    /// writes each team member's point into the record of its id).
    pub order: [u8; 16],
}

/// Players `0..16` in their own order: every player alone.
pub const PLAYER_ORDER: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

impl Starts {
    /// The players' indices in record order.
    pub fn record_players(&self) -> impl Iterator<Item = usize> + '_ {
        assert!(self.players <= 16);
        assert!(self.order[..self.players].iter().all(|p| usize::from(*p) < self.players));
        self.order[..self.players].iter().map(|p| usize::from(*p))
    }

    /// Every record's index into `points` in record order: the players, then the neutrals.
    pub fn record_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let records = self.players + self.outer_neutrals + self.inner_neutrals;
        assert!(records <= RECORDS_MAX);
        self.record_players().chain(self.players..records)
    }

    pub fn players(&self) -> &[Point] {
        assert!(self.players <= RECORDS_MAX);
        assert!(self.players <= 16, "at most sixteen players");
        &self.points[..self.players]
    }

    /// The neutral centres, outer then inner.
    pub fn neutrals(&self) -> &[Point] {
        let end = self.players + self.outer_neutrals + self.inner_neutrals;
        assert!(end <= RECORDS_MAX);
        assert!(self.players <= end);
        &self.points[self.players..end]
    }
}

/// A setting the stage needs, as a number.
fn required(settings: &Settings<'_, '_>, name: &str) -> Result<f32, Error> {
    assert!(!name.is_empty());
    let value = settings.number(name).ok_or(Error::BadStatement)?;
    #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
    let value = value as f32;
    assert!(value.is_finite());
    Ok(value)
}

/// A count setting; one past `max` is refused, since holding it would build another map.
fn count(settings: &Settings<'_, '_>, name: &str, max: usize) -> Result<usize, Error> {
    let value = required(settings, name)?;
    if !(0.0..=1.0e6).contains(&value) {
        return Err(Error::BadStatement);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let value = value as usize;
    if value > max {
        return Err(Error::TooLarge);
    }
    assert!(value <= 1_000_000, "checked above");
    Ok(value)
}

/// Stages 1 and 2 (`EERMPIMGeneratePlayerPositions`, `EERMPIMGenerateNeutralPositions`): the
/// players' starts, grouped by `teams` (one team id per player) along the chain, and the
/// neutral land centres. `start_box` is the script's start area (`crate::catalog::StartBox`):
/// its largest bound shrinks the rings, its larger side widens a player's edge margin.
pub fn starts(
    settings: &Settings<'_, '_>,
    shape: Shape,
    teams: &[u8],
    start_box: crate::catalog::StartBox,
    floats: &mut Random,
) -> Result<Starts, Error> {
    let players = teams.len();
    if players == 0 || players > 16 {
        return Err(Error::BadStatement);
    }
    let relaxation = Relaxation {
        sample_size: u32::try_from(count(settings, "ConvergentSampleSize", 1000)?)
            .expect("bounded"),
        threshold: required(settings, "ConvergentThreshold")?,
        loops_max: u32::try_from(count(settings, "MaxLoopCount", LOOPS_MAX)?).expect("bounded"),
    };
    let extent = start_box.extent();
    let ring = |inner, outer| -> Result<Ring, Error> {
        Ok(Ring::new(shape, extent, required(settings, inner)?, required(settings, outer)?))
    };
    let (player_ring, neutral_ring) = (
        ring("PlayerInnerRadius", "PlayerOuterRadius")?,
        ring("NeutralInnerRadius", "NeutralOuterRadius")?,
    );
    assert!(players <= 16, "rejected above");
    let outer_neutrals = count(settings, "NumOuterNeutrals", RECORDS_MAX)?;
    let inner_neutrals = count(settings, "NumInnerNeutrals", RECORDS_MAX)?;
    if players + outer_neutrals + inner_neutrals > RECORDS_MAX {
        return Err(Error::TooLarge);
    }
    let mut starts = Starts {
        points: [Point::default(); RECORDS_MAX],
        players,
        outer_neutrals,
        inner_neutrals,
        order: PLAYER_ORDER,
    };
    place_players(&mut starts, teams, &player_ring, relaxation, floats);
    let margin = |extra: i32| -> Result<i32, Error> {
        let edge = required(settings, "MinimumStartPositionToMapEdge")?
            + required(settings, "WaterBorder")?;
        #[allow(clippy::cast_possible_truncation, reason = "small margins")]
        Ok(edge.max(0.0) as i32 + extra)
    };
    let tries = relaxation.loops_max;
    let (outer_push, inner_push) = (
        required(settings, "OuterPushFromMapCenter")?,
        required(settings, "InnerPushFromMapCenter")?,
    );
    // Keyword 309 stores degrees times `DAT_10017308` (π/180 as an `f32`), one stored product;
    // unset, the settings keep 360 (`DAT_100172b0`), unconverted. The spread runs either way.
    #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
    let radians = settings
        .number("MaxAngleBetweenTeamMembers")
        .map_or(360.0, |degrees| (X87::load(degrees as f32) * 0.017_453_292_f32).store());
    spread(&mut starts.points[..players], teams, player_ring.center, radians);
    let player_margin = margin(start_box.span())?;
    for player in 0..players {
        let index = usize::from(starts.order[player]);
        starts.points[index] = push(starts.points[index], shape, outer_push, player_margin, tries);
    }
    place_neutrals(
        &mut starts,
        shape,
        (&player_ring, &neutral_ring),
        (outer_push, inner_push),
        margin(0)?,
        relaxation,
        floats,
    );
    assert!(starts.players().iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    Ok(starts)
}

/// Stage 1's scatter, relaxation and chain: players grouped by team id, ascending and stable,
/// take the chain's points in order; the records stay in the players' own order ([`Starts::order`]).
fn place_players(
    starts: &mut Starts,
    teams: &[u8],
    player_ring: &Ring,
    relaxation: Relaxation,
    floats: &mut Random,
) {
    let players = teams.len();
    assert!(players <= 16 && players == starts.players);
    let mut scattered = [Point::default(); 16];
    scatter(&mut scattered[..players], player_ring, floats);
    relax(&mut scattered[..players], 0, player_ring, relaxation);
    let mut grouped = [0usize; 16];
    (0..players).for_each(|p| grouped[p] = p);
    grouped[..players].sort_unstable_by_key(|p| (teams[*p], *p));
    // Each team's size, in team order (the team list's order, `teams` numbering them so).
    let mut sizes = [0usize; 16];
    let mut team_count = 0usize;
    for (slot, player) in grouped[..players].iter().enumerate() {
        if slot == 0 || teams[*player] != teams[grouped[slot - 1]] {
            team_count += 1;
        }
        sizes[team_count - 1] += 1;
    }
    let mut order = [0usize; 16];
    chain(&scattered[..players], &sizes[..team_count], &mut order[..players]);
    for (slot, player) in grouped[..players].iter().enumerate() {
        starts.points[*player] = scattered[order[slot]];
    }
    assert!(starts.record_players().count() == players, "every player has a record");
}

/// Stage 2: outer neutrals on the player ring, relaxed against the fixed players; inner
/// neutrals on the neutral ring, relaxed among themselves; then each pushed outward.
fn place_neutrals(
    starts: &mut Starts,
    shape: Shape,
    (player_ring, neutral_ring): (&Ring, &Ring),
    (outer_push, inner_push): (f32, f32),
    neutral_margin: i32,
    relaxation: Relaxation,
    floats: &mut Random,
) {
    let (players, outer_neutrals) = (starts.players, starts.outer_neutrals);
    let tries = relaxation.loops_max;
    let outer_end = players + outer_neutrals;
    let inner_end = outer_end + starts.inner_neutrals;
    assert!(inner_end <= RECORDS_MAX);
    scatter(&mut starts.points[players..outer_end], player_ring, floats);
    relax(&mut starts.points[..outer_end], players, player_ring, relaxation);
    scatter(&mut starts.points[outer_end..inner_end], neutral_ring, floats);
    relax(&mut starts.points[outer_end..inner_end], 0, neutral_ring, relaxation);
    for (at, point) in starts.points[players..inner_end].iter_mut().enumerate() {
        let push_by = if at < outer_neutrals { outer_push } else { inner_push };
        *point = push(*point, shape, push_by, neutral_margin, tries);
    }
    assert!(starts.neutrals().len() == inner_end - players);
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Point, Relaxation, Ring, Shape, chain, relax, scatter};
    use crate::random::Random;
    use std::vec;

    /// With interleaved teams (players 1 and 3 against player 2) the records stay in the players'
    /// order, 1, 2, 3, though the chain gives the two allies its first two points.
    #[test]
    fn the_records_keep_the_players_order_whatever_the_teams() {
        let shape = Shape::new(1);
        let ring = Ring::new(shape, 8.0, 0.6, 0.9);
        let relaxation = Relaxation { sample_size: 20, threshold: 0.01, loops_max: 50 };
        let placed = |teams: &[u8]| {
            let mut starts = super::Starts {
                points: [Point::default(); super::RECORDS_MAX],
                players: 3,
                outer_neutrals: 0,
                inner_neutrals: 0,
                order: super::PLAYER_ORDER,
            };
            let mut floats = Random::new(7);
            super::place_players(&mut starts, teams, &ring, relaxation, &mut floats);
            starts
        };
        let teams = placed(&[0, 1, 0]);
        let order: vec::Vec<usize> = teams.record_players().collect();
        assert_eq!(order, [0, 1, 2], "the players' own order");
        let alone = placed(&[0, 1, 2]);
        assert_eq!(alone.record_players().collect::<vec::Vec<_>>(), [0, 1, 2]);
        assert!(teams.players().iter().all(|p| alone.players().contains(p)), "the same points");
    }

    /// A ring's bounds are rounded once, after the fraction, as the original stores them
    /// (0066e40c..0066e448): the bits are the exact products', worked out apart from this code.
    /// Each would be one unit in the last place off if the radius were rounded first, which
    /// gave another map than the original's from some seeds.
    #[test]
    fn a_rings_bounds_are_rounded_once() {
        let small = Ring::new(Shape::new(0), 8.0, 0.65, 0.85);
        assert_eq!(small.inner.to_bits(), 0x418b_b96b, "not 0x418bb96c");
        let larger = Ring::new(Shape::new(1), 8.0, 0.65, 0.85);
        assert_eq!(Shape::new(1).grid(), 116);
        assert_eq!(larger.outer.to_bits(), 0x4201_d327, "not 0x4201d326");
        assert!(larger.inner < larger.outer && larger.center == Shape::new(1).center());
    }

    /// The diamond: the centre is on the map, the grid's corners are not, and the edge lines
    /// hold tiles (the engine's rows start at `(H − 1, 0)` and `(H, 0)`), which are on the
    /// border. The allowed cells are their corners, reaching column `N`.
    #[test]
    fn the_diamond_is_the_map() {
        let shape = Shape::new(0);
        assert_eq!(shape.grid(), 84);
        assert!(shape.on_map(42, 42) && !shape.on_border(42, 42));
        assert!(!shape.on_map(0, 0) && !shape.on_map(83, 83) && !shape.on_map(0, 83));
        assert!(shape.on_map(41, 0) && shape.on_border(41, 0), "x + y = side - 1 is an edge");
        assert!(shape.on_map(42, 0) && shape.on_border(42, 0), "x - y = side is an edge too");
        assert!(!shape.on_map(40, 0) && !shape.on_map(43, 0), "row 0 holds two tiles");
        assert!(shape.allowed(43, 0) && !shape.allowed(44, 0), "a vertex row is one wider");
        assert!(shape.allowed(84, 42) && !shape.on_map(84, 42), "vertices reach column N");
        assert!(!shape.allowed(-1, 42) && !shape.allowed(85, 42));
    }

    /// Scattered points land in the ring; relaxing spreads them apart and keeps them in it.
    #[test]
    fn scatter_and_relax_stay_in_the_ring() {
        let shape = Shape::new(2);
        let ring = Ring::new(shape, 8.0, 0.65, 0.85);
        let mut points = [Point::default(); 6];
        scatter(&mut points, &ring, &mut Random::new(5));
        let within = |p: &Point| {
            let d = ring.center.distance(*p);
            d >= ring.inner - 1.0e-3 && d <= ring.outer + 1.0e-3
        };
        assert!(points.iter().all(within));
        let closest = |points: &[Point]| {
            let mut best = f32::INFINITY;
            for i in 0..points.len() {
                for j in i + 1..points.len() {
                    best = best.min(points[i].distance(points[j]));
                }
            }
            best
        };
        let before = closest(&points);
        relax(
            &mut points,
            0,
            &ring,
            Relaxation { sample_size: 20, threshold: 0.01, loops_max: 50 },
        );
        assert!(points.iter().all(within));
        assert!(closest(&points) > before, "{} after {before}", closest(&points));
    }

    /// Against fixed points (`FUN_1000afa8`, `FUN_1000b419`), only the free points move: a pair
    /// holding a player moves its free point alone, and the free points end farther from the
    /// players than they were scattered.
    #[test]
    fn relaxing_against_players_moves_only_the_free_points() {
        let shape = Shape::new(2);
        let ring = Ring::new(shape, 2.0, 0.65, 0.85);
        let mut points = [Point::default(); 5];
        scatter(&mut points, &ring, &mut Random::new(11));
        let players = [points[0], points[1]];
        // The free points start beside the first player.
        points[2] = Point { x: players[0].x + 0.5, y: players[0].y };
        points[3] = Point { x: players[0].x, y: players[0].y + 0.5 };
        points[4] = Point { x: players[0].x - 0.5, y: players[0].y };
        let nearest = |points: &[Point]| {
            let mut best = f32::INFINITY;
            for free in &points[2..] {
                for player in &points[..2] {
                    best = best.min(free.distance(*player));
                }
            }
            best
        };
        let before = nearest(&points);
        let relaxation = Relaxation { sample_size: 32, threshold: 1.0, loops_max: 200 };
        relax(&mut points, 2, &ring, relaxation);
        assert_eq!([points[0], points[1]], players, "the players stay");
        assert!(nearest(&points) > before + 5.0, "{} after {before}", nearest(&points));
    }

    /// One free point is left alone, as `FUN_10002173` relaxes only two or more.
    #[test]
    fn one_free_point_is_not_relaxed() {
        let ring = Ring::new(Shape::new(2), 2.0, 0.65, 0.85);
        let mut points = [Point { x: 10.0, y: 10.0 }, Point { x: 10.5, y: 10.0 }];
        let relaxation = Relaxation { sample_size: 32, threshold: 1.0, loops_max: 200 };
        relax(&mut points, 1, &ring, relaxation);
        assert_eq!(points[1], Point { x: 10.5, y: 10.0 });
    }

    /// Team spread closes a wide gap between teammates to the limit, keeping radii, and leaves
    /// other teams alone.
    #[test]
    fn team_spread_closes_wide_gaps() {
        let center = Point { x: 50.0, y: 50.0 };
        let at = |degrees: f32| {
            let a = degrees.to_radians();
            Point { x: center.x + 20.0 * a.cos(), y: center.y + 20.0 * a.sin() }
        };
        let mut points = [at(0.0), at(90.0), at(180.0)];
        let solo = points[2];
        super::spread(&mut points, &[1, 1, 2], center, 30f32.to_radians());
        let angle = |p: Point| (p.y - center.y).atan2(p.x - center.x).to_degrees();
        let gap = angle(points[1]) - angle(points[0]);
        assert!((gap - 30.0).abs() < 0.1, "{gap}");
        // The member above the middle stays; the one below closes the gap.
        assert!((angle(points[1]) - 90.0).abs() < 0.1, "{}", angle(points[1]));
        assert!((center.distance(points[0]) - 20.0).abs() < 1.0e-3, "radius kept");
        assert_eq!(points[2], solo, "a lone member stays");
    }

    /// The chain visits every point once, and on a line it runs end to end.
    #[test]
    fn chains_visit_every_point_once() {
        let points = [3.0, 0.0, 2.0, 1.0].map(|x| Point { x, y: 0.0 });
        let mut order = [0usize; 4];
        chain(&points, &[1, 1, 1, 1], &mut order);
        let mut seen = order;
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
        // Four lone players cost nothing past the first hop, 0.01², from any first point: the
        // first point wins the tie and the walk goes on to its nearest, x = 2, then 1, then 0.
        assert_eq!(order, [0, 2, 3, 1], "from x = 3 down to x = 0");
        // Two pairs: the walk keeps each pair's points together.
        let pairs = [0.0, 10.0, 1.0, 11.0].map(|x| Point { x, y: 0.0 });
        chain(&pairs, &[2, 2], &mut order);
        assert_eq!(order, [0, 2, 1, 3], "each team its two neighbouring points");
    }
}
