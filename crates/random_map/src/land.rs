//! Stage 3, land and water (`EERMPIMCreatePlayerLandWaterMap`, `FUN_1000149a`;
//! `notes/random_maps.md` 5.5).
//!
//! Every record (each player, then each neutral centre) owns a share of the land budget and
//! grows it as clumps from its centre through the clump machinery (`crate::clumps`). Growth is
//! interleaved: each round calls every record once, in record order, until a round in which
//! none did anything, so the draw order depends on every record. With a water border, each
//! candidate also draws from R0 and must keep a box of allowed cells around it (`FUN_10013628`).
//!
//! With a `RiverWidth`, the island variant (`EEIslandClumps`, `FUN_10008b0a`) keeps water
//! between records: every clump remembers its centre and the farthest cell it took
//! (`FUN_100092e6`), and a candidate that passed the land test draws a gap
//! `R1.Generate(max(1, 3W/4), W)` and is refused when it lies within gap plus radius of any
//! other record's clump, or, with `TeamGrowth`, of any other team's (`FUN_10008bb2`).

use crate::clumps::{Clumps, Field, Limits};
use crate::positions::{Point, Shape, Starts};
use crate::random::{Random, round_ties_even};
use crate::settings::Generators;
use rts_engine::scalar::X87;

pub use crate::clumps::CLUMPS_MAX;
/// The records' frontiers together, in maps' worth of cells: each record's is an equal share,
/// the whole map's cells at most, since a cell joins a frontier once, when it is taken. With 16
/// records or fewer none can fill up; with more, one that does refuses the map. The plug-in's
/// lists grow without a limit.
pub const FRONTIER_MAPS: usize = 16;
/// The owner of a neutral record's cells is its index plus this (`S+0xc0`).
pub const NEUTRAL_OWNER: u16 = 0x400;
/// The island variant's widest river: gaps are drawn up to it, so it bounds the search.
pub const RIVER_WIDTH_MAX: u32 = 256;

/// How one record grows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growth {
    /// Cells to own.
    pub cells: u32,
    /// Clumps to grow them in.
    pub clumps: u32,
    /// How far each new clump's heading turns, as a fraction of half a turn.
    pub chaos: f32,
}

/// The land budget's shares (`notes/random_maps.md` 5.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    /// `PercentLand + LandfillPercentage`.
    pub land: f32,
    pub inner_share: f32,
    pub outer_share: f32,
    pub water_border: i32,
    /// `MaxIterationsClumpGrowth` (`S+0x2f8`): growth tries per call; rounds stop at its
    /// square.
    pub iterations: u32,
    /// `MaxLoopCount` (`S+0x38c`): tries to aim and march a clump, and steps per march.
    pub loops: u32,
    /// `RiverWidth` (`S+0x3b4`): the island variant's widest gap between records, 0 for none.
    pub river_width: u32,
    /// `TeamGrowth` (`S+0x3cc`): gaps only between teams.
    pub team_growth: bool,
    /// The start area each player's first clump claims (`crate::catalog::StartBox`).
    pub start_box: crate::catalog::StartBox,
}

/// A clump as the island variant remembers it (`S+0x1a4`, one list per record): its centre and
/// the distance to the farthest cell it took. Clumps not yet started sit at the origin.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Circle {
    x: f32,
    y: f32,
    radius: f32,
}

/// Every record's clumps, for the island variant's gaps.
struct Islands {
    width: u32,
    team_growth: bool,
    circles: [[Circle; CLUMPS_MAX]; crate::positions::RECORDS_MAX],
    counts: [usize; crate::positions::RECORDS_MAX],
    /// Players are each their own team; outer neutrals are team -15 and inner ones -16.
    teams: [i32; crate::positions::RECORDS_MAX],
    records: usize,
}

impl Islands {
    /// Whether cell `(x, y)` lies within a drawn gap of another record's (or team's) clump
    /// (`FUN_10008bb2`). Draws the gap from R1.
    fn near_other(&self, record: usize, (x, y): (i32, i32), integers: &mut Random) -> bool {
        assert!(record < self.records);
        assert!(self.width >= 1 && self.width <= RIVER_WIDTH_MAX);
        let low = if self.width > 1 { self.width * 3 / 4 } else { 1 };
        let width = i32::try_from(self.width).expect("bounded");
        let gap = integers.integer(i32::try_from(low).expect("bounded"), width);
        assert!(gap >= 1 && gap <= width, "a gap within the river's width");
        #[allow(clippy::cast_precision_loss, reason = "small cells and gaps")]
        let (px, py, gap) = (x as f32, y as f32, gap as f32);
        for other in 0..self.records {
            let apart = if self.team_growth {
                self.teams[other] != self.teams[record]
            } else {
                other != record
            };
            if !apart {
                continue;
            }
            for circle in &self.circles[other][..self.counts[other]] {
                let reach = f64::from(gap + circle.radius);
                if squared(circle, px, py) <= reach * reach {
                    return true;
                }
            }
        }
        false
    }

    /// Clump `clump` of `record` now reaches cell `(x, y)` (`FUN_100092e6`): the squared
    /// distance compared with the squared radius on the stack, and the CRT's double root of it
    /// stored as the radius.
    fn reach(&mut self, record: usize, clump: usize, (x, y): (i32, i32)) {
        assert!(record < self.records);
        if clump >= self.counts[record] {
            return;
        }
        let circle = &mut self.circles[record][clump];
        #[allow(clippy::cast_precision_loss, reason = "small cells")]
        let distance = squared(circle, x as f32, y as f32);
        if f64::from(circle.radius) * f64::from(circle.radius) < distance {
            circle.radius = X87::load_double(distance).sqrt().store();
        }
        assert!(circle.radius >= 0.0);
    }
}

impl Islands {
    /// The island variant's state when the budget has a river: every record's list empty until
    /// its clump object is built ([`Islands::construct`]).
    fn new(budget: &Budget, starts: &Starts, growths: &[Growth]) -> Option<Islands> {
        if budget.river_width == 0 {
            return None;
        }
        let records = growths.len();
        assert!(records <= crate::positions::RECORDS_MAX);
        #[allow(
            clippy::large_stack_arrays,
            reason = "one land stage's circles, without allocation"
        )]
        let mut islands = Islands {
            width: budget.river_width.min(RIVER_WIDTH_MAX),
            team_growth: budget.team_growth,
            circles: [[Circle::default(); CLUMPS_MAX]; crate::positions::RECORDS_MAX],
            counts: [0; crate::positions::RECORDS_MAX],
            teams: [0; crate::positions::RECORDS_MAX],
            records,
        };
        for record in 0..records {
            islands.teams[record] = if record < starts.players {
                i32::try_from(record).expect("small")
            } else if record < starts.players + starts.outer_neutrals {
                -15
            } else {
                -16
            };
        }
        assert!(islands.width >= 1);
        Some(islands)
    }

    /// `record`'s clump object is built: its list holds `count` circles at the origin
    /// (`FUN_1000935a` in `FUN_10008f5a`). Records built later have empty lists until then.
    fn construct(&mut self, record: usize, count: usize) {
        assert!(record < self.records);
        assert!((1..=CLUMPS_MAX).contains(&count));
        self.counts[record] = count;
        self.circles[record] = [Circle::default(); CLUMPS_MAX];
    }

    /// One more circle at the origin for `record` (`FUN_10009379`, slot 9).
    fn add(&mut self, record: usize) {
        assert!(record < self.records);
        assert!(self.counts[record] < CLUMPS_MAX, "the clumps add one only with room");
        self.circles[record][self.counts[record]] = Circle::default();
        self.counts[record] += 1;
    }

    /// Clump `clump` of `record` starts at `point`, reaching nothing yet
    /// (`EELandClumps::virtual_4`).
    fn start(&mut self, record: usize, clump: usize, point: Point) {
        assert!(record < self.records);
        assert!(point.x.is_finite() && point.y.is_finite());
        assert!(self.counts[record] <= CLUMPS_MAX, "the list fits its storage");
        if clump < self.counts[record] {
            self.circles[record][clump] = Circle { x: point.x, y: point.y, radius: 0.0 };
        }
    }
}

/// The squared distance from a clump's centre to a point, in extended precision.
fn squared(circle: &Circle, x: f32, y: f32) -> f64 {
    let (dx, dy) = (f64::from(x) - f64::from(circle.x), f64::from(y) - f64::from(circle.y));
    assert!(circle.radius >= 0.0 && circle.radius.is_finite(), "a radius is a distance");
    let distance = dx * dx + dy * dy;
    assert!(distance >= 0.0 && distance.is_finite());
    distance
}

/// Each record's land clump points that took cells, in clump order (`record+0x10`, which the
/// land driver fills after the growth, `FUN_1000149a`): where the record's forests start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seeds {
    pub points: [[Point; CLUMPS_MAX]; crate::positions::RECORDS_MAX],
    pub counts: [u8; crate::positions::RECORDS_MAX],
}

impl Seeds {
    /// No seeds.
    #[allow(clippy::large_stack_arrays, reason = "one map's seeds, without allocation")]
    pub const NONE: Seeds = Seeds {
        points: [[Point { x: 0.0, y: 0.0 }; CLUMPS_MAX]; crate::positions::RECORDS_MAX],
        counts: [0; crate::positions::RECORDS_MAX],
    };

    /// Record `record`'s seeds.
    pub fn of(&self, record: usize) -> &[Point] {
        assert!(record < crate::positions::RECORDS_MAX);
        let count = usize::from(self.counts[record]);
        assert!(count <= CLUMPS_MAX);
        &self.points[record][..count]
    }
}

#[derive(Debug)]
/// The grid of owners: 0 water, a player's index plus 1, or a neutral's plus [`NEUTRAL_OWNER`].
pub struct Owners<'a> {
    pub shape: Shape,
    pub cells: &'a mut [u16],
}

impl Owners<'_> {
    fn at(&self, x: i32, y: i32) -> Option<usize> {
        // The allowed grid (`S+0xf0`): the mesh's vertices, `N + 1` a side.
        let stride = i32::try_from(self.shape.cells()).expect("small");
        let inside = self.shape.allowed(x, y);
        let index = inside.then(|| usize::try_from(y * stride + x).expect("non-negative"));
        assert!(index.is_none_or(|i| i < self.cells.len()));
        assert!(index.is_none() || inside);
        index
    }

    /// The owner of cell `(x, y)`, or `None` off the map.
    pub fn owner(&self, x: i32, y: i32) -> Option<u16> {
        let owner = self.at(x, y).map(|i| self.cells[i]);
        assert!(owner.is_none() || self.shape.allowed(x, y));
        assert!(
            owner.is_none_or(|o| o == 0 || o <= 16 || o >= NEUTRAL_OWNER),
            "players or neutrals"
        );
        owner
    }

    /// The map's tiles, the budget's base (`S+0x3b8`, `FUN_00513ae5`: `N² − 2(T(H − 1) +
    /// T(W − 1))`, the grid less its four corner triangles, which the engine's tile rows hold).
    pub fn allowed(&self) -> u32 {
        let grid = i32::try_from(self.shape.grid()).expect("small");
        let mut count = 0u32;
        for y in 0..grid {
            for x in 0..grid {
                count += u32::from(self.shape.on_map(x, y));
            }
        }
        assert!(count > 0);
        assert!(count < self.shape.grid() * self.shape.grid(), "the corners are off the map");
        count
    }
}

/// Where growth happens: the owners, the water border, the island variant's clumps, and the
/// players' start box. The land classes' own slots (`EELandClumps`, vtable 10017218;
/// `EEIslandClumps`, vtable 100171ec, which overrides only slot 2).
struct Land<'a, 'b> {
    owners: &'a mut Owners<'b>,
    /// Each cell's place in the order the records took their cells, `u32::MAX` for none.
    taken: &'a mut [u32],
    takes: u32,
    border: i32,
    islands: Option<Islands>,
    start_box: crate::catalog::StartBox,
    players: usize,
}

/// A record's owner value: a player's index plus 1, a neutral's plus [`NEUTRAL_OWNER`].
pub(crate) fn owner_value(record: usize, players: usize) -> u16 {
    let owner = if record < players {
        u16::try_from(record + 1).expect("small")
    } else {
        NEUTRAL_OWNER + u16::try_from(record - players).expect("small")
    };
    assert!(record < crate::positions::RECORDS_MAX);
    assert!(owner != 0, "0 is water");
    owner
}

/// A clump's size, `round(f32(√(cells per clump)))`: the CRT's double root, stored, then
/// rounded (`FUN_1000149a` at 1000169c, `FUN_1000115e` likewise).
pub(crate) fn clump_size(per_clump: u32) -> u32 {
    let root = X87::load_double(f64::from(per_clump)).sqrt().store();
    let size = u32::try_from(round_ties_even(f64::from(root))).expect("a root is not negative");
    assert!(size <= per_clump.max(1));
    assert!(u64::from(size) * u64::from(size) <= u64::from(per_clump) + u64::from(size) + 1);
    size
}

/// `MaxLoopCount` (`S+0x38c`, 1000 when unset) and `MaxIterationsClumpGrowth` (`S+0x2f8`), as
/// the clump objects read them.
pub(crate) fn loops_and_tries(settings: &crate::settings::Settings<'_, '_>) -> (u32, u32) {
    let number = |name: &str, default: f64| settings.number(name).unwrap_or(default);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let loops = number("MaxLoopCount", 1000.0).clamp(0.0, 100_000.0) as u32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let tries = number("MaxIterationsClumpGrowth", 0.0).clamp(1.0, 4096.0) as u32;
    assert!(loops <= 100_000);
    assert!((1..=4096).contains(&tries));
    (loops, tries)
}

impl Field for Land<'_, '_> {
    /// Slot 2 (`EELandClumps` 10009187): free and keeping its water border (an R0 draw); for
    /// islands (`EEIslandClumps` 10008b80), then clear of the other records' clumps (an R1 draw,
    /// made only when the rest passed).
    fn acceptable(
        &mut self,
        record: usize,
        (x, y): (i32, i32),
        generators: &mut Generators,
    ) -> bool {
        if !bordered(self.owners, x, y, self.border, &mut generators.floats) {
            return false;
        }
        assert!(record < crate::positions::RECORDS_MAX);
        let near = self
            .islands
            .as_ref()
            .is_some_and(|i| i.near_other(record, (x, y), &mut generators.integers));
        assert!(self.owners.owner(x, y) == Some(0), "an acceptable cell is free");
        !near
    }

    /// Slot 6 (`FUN_1000922a`): inside, allowed and nobody's.
    fn free(&self, (x, y): (i32, i32)) -> bool {
        let free = self.owners.owner(x, y) == Some(0);
        assert!(!free || self.owners.shape.allowed(x, y));
        free
    }

    /// Slot 5 (`FUN_100091ef`): inside, allowed and somebody's.
    fn taken(&self, (x, y): (i32, i32)) -> bool {
        let taken = self.owners.owner(x, y).is_some_and(|o| o != 0);
        assert!(!taken || self.owners.shape.allowed(x, y));
        taken
    }

    /// Slot 8 (`FUN_10009265`): the owner written, and the clump's circle widened
    /// (`FUN_100092e6`).
    fn mark(&mut self, record: usize, clump: usize, cell: (i32, i32)) {
        let owner = owner_value(record, self.players);
        let index = self.owners.at(cell.0, cell.1).expect("a taken cell is on the grid");
        assert_eq!(self.owners.cells[index], 0, "taken once");
        self.owners.cells[index] = owner;
        // Slot 8 appends the cell to the clump object's list (`FUN_10008084`), which becomes
        // the record's cell list (`record+4`) after the growth.
        self.taken[index] = self.takes;
        self.takes += 1;
        if let Some(islands) = self.islands.as_mut() {
            islands.reach(record, clump, cell);
        }
    }

    fn started(&mut self, record: usize, clump: usize, point: Point) {
        if let Some(islands) = self.islands.as_mut() {
            islands.start(record, clump, point);
        }
        assert!(point.x.is_finite() && point.y.is_finite());
    }

    /// A player's first clump claims its start box (`EELandClumps::virtual_4`).
    fn start_box(&self, record: usize, point: Point) -> Option<((i32, i32), (i32, i32))> {
        assert!(record < crate::positions::RECORDS_MAX);
        (record < self.players).then(|| box_cells(point, self.start_box))
    }

    fn allowed(&self, (x, y): (i32, i32)) -> bool {
        let allowed = self.owners.shape.allowed(x, y);
        assert!(!allowed || (x >= 0 && y >= 0));
        allowed
    }

    /// Slot 9's tail (`FUN_10009379`): one more circle, at the origin.
    fn added_clump(&mut self, record: usize) {
        if let Some(islands) = self.islands.as_mut() {
            islands.add(record);
        }
        assert!(record < crate::positions::RECORDS_MAX);
    }

    fn marks_first(&self) -> bool {
        assert!(self.players <= 16);
        false
    }
}

/// Whether a candidate cell is free and keeps its water border (`FUN_10009187`): an R0 draw,
/// `d = round(f32((u·0.25 + 0.75)·border))`, and the box `FUN_10013628` reads around the cell
/// with margin `d` must lie on the allowed grid.
fn bordered(owners: &Owners<'_>, x: i32, y: i32, border: i32, floats: &mut Random) -> bool {
    if owners.owner(x, y) != Some(0) {
        return false;
    }
    if border <= 0 {
        return true;
    }
    // `URandom::Generate`'s quotient, unstored, then `fmul 0.25`, `fadd 0.75`, `fimul`.
    let u = X87::load_double(floats.fraction());
    assert!((0.0..1.0).contains(&u.double()));
    #[allow(clippy::cast_precision_loss, reason = "small borders, exact as `fimul` loads them")]
    let d = ((u * 0.25 + 0.75) * border as f32).store();
    let d = round_ties_even(f64::from(d));
    let kept = owners.shape.box_allowed(x, y, d);
    assert!(d >= 0);
    assert!(!kept || owners.owner(x, y) == Some(0), "a kept cell is free");
    kept
}

/// Grows the records' land, interleaved (`FUN_1000149a`): each record's clump object is built
/// and aimed in record order, then every round calls each record once (`FUN_1000788f`) until a
/// round in which none did anything, at most `MaxIterationsClumpGrowth²` rounds. `frontiers`
/// holds every record's frontier, [`FRONTIER_MAPS`] maps' cells shared equally. `taken` (one per cell of
/// `owners`) receives each cell's place in the order the cells were taken.
pub fn grow(
    (owners, taken): (&mut Owners<'_>, &mut [u32]),
    starts: &Starts,
    growths: &[Growth],
    budget: Budget,
    generators: &mut Generators,
    frontiers: &mut [(i32, i32)],
) -> Result<Seeds, crate::script::Error> {
    assert_eq!(taken.len(), owners.cells.len(), "a place per cell");
    taken.fill(u32::MAX);
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    assert_eq!(growths.len(), records);
    assert!(frontiers.len() >= FRONTIER_MAPS * taken.len(), "the caller sizes the frontiers");
    let each = (frontiers.len() / records.max(1)).min(taken.len());
    assert!(records <= crate::positions::RECORDS_MAX);
    let islands = Islands::new(&budget, starts, growths);
    let mut land = Land {
        owners,
        taken,
        takes: 0,
        border: budget.water_border,
        islands,
        start_box: budget.start_box,
        players: starts.players,
    };
    let grid = i32::try_from(land.owners.shape.grid()).expect("small");
    let limits = Limits { loops: budget.loops, tries: budget.iterations, high: (grid, grid) };
    let mut order = [0usize; crate::positions::RECORDS_MAX];
    starts.record_indices().zip(order.iter_mut()).for_each(|(index, slot)| *slot = index);
    #[allow(clippy::large_stack_arrays, reason = "one land stage's clumps, without allocation")]
    let mut clumps = [None::<Clumps>; crate::positions::RECORDS_MAX];
    for &index in &order[..records] {
        let growth = growths[index];
        let count = usize::try_from(growth.clumps).expect("small").clamp(1, CLUMPS_MAX);
        let per_clump = growth.cells / u32::try_from(count).expect("small");
        let size = clump_size(per_clump);
        if let Some(islands) = land.islands.as_mut() {
            islands.construct(index, count);
        }
        let point = starts.points[index];
        let shape = (count, per_clump, size);
        clumps[index] =
            Some(Clumps::new(index, shape, growth.chaos, point, limits, &mut land, generators));
    }
    let rounds = budget.iterations.max(1).saturating_mul(budget.iterations.max(1));
    assert!(rounds >= 1);
    for _ in 0..rounds {
        let mut progressed = false;
        for &index in &order[..records] {
            let record = clumps[index].as_mut().expect("every record has its clumps");
            let frontier = &mut frontiers[index * each..(index + 1) * each];
            progressed |= record.step(&mut land, generators, frontier);
        }
        if !progressed {
            break;
        }
    }
    let cells = land.owners.shape.cells() * land.owners.shape.cells();
    assert!(clumps.iter().flatten().all(|c| c.owned() <= cells), "no record owns more than all");
    if clumps.iter().flatten().any(Clumps::overflowed) {
        return Err(crate::script::Error::TooLarge);
    }
    let mut seeds = Seeds::NONE;
    for &index in &order[..records] {
        let record = clumps[index].as_ref().expect("every record has its clumps");
        let count = record.seeds(&mut seeds.points[index]);
        seeds.counts[index] = u8::try_from(count).expect("at most the clumps");
    }
    Ok(seeds)
}
/// The cells a start box covers around `start`: the floors of its bounds, one past the high
/// ones, as the clump stamps and the reservation read them.
pub(crate) fn box_cells(
    start: Point,
    start_box: crate::catalog::StartBox,
) -> ((i32, i32), (i32, i32)) {
    let floor = crate::catalog::floor;
    let low = (floor(start.x + start_box.min_x), floor(start.y + start_box.min_y));
    let high = (floor(start.x + start_box.max_x) + 1, floor(start.y + start_box.max_y) + 1);
    assert!(low.0 < high.0 && low.1 < high.1);
    assert!(high.0 - low.0 < 1 << 16, "script boxes are small");
    (low, high)
}

/// The neutral kinds' shares of the land, `(inner, outer)`: `InnerNeutralPercentLand` and
/// `OuterNeutralPercentLand`, each zeroed when its kind has no records (the settings reader's
/// tail, `FUN_1000c268`: `S+0x28c` cleared when `S+0x394` is 0, `S+0x2b8` when `S+0x398` is),
/// so the players take that share too.
pub(crate) fn neutral_shares(
    settings: &crate::settings::Settings<'_, '_>,
    starts: &Starts,
) -> (f32, f32) {
    let share = |name: &str, count: usize| -> f32 {
        #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
        let value = settings.number(name).map_or(0.0, |v| v as f32);
        if count == 0 { 0.0 } else { value }
    };
    let shares = (
        share("InnerNeutralPercentLand", starts.inner_neutrals),
        share("OuterNeutralPercentLand", starts.outer_neutrals),
    );
    assert!(starts.inner_neutrals > 0 || shares.0 == 0.0, "no records, no share");
    assert!(starts.outer_neutrals > 0 || shares.1 == 0.0, "no records, no share");
    shares
}

/// One record's cells: `round(f32(total · share / count))` (`FUN_1000149a`: `fmul`, `fidiv`,
/// stored, `fistp`). The players' share is `(1 − outer) − inner`, stored.
fn record_cells(total: f32, share: f32, count: usize) -> u32 {
    assert!(count > 0, "a kind with records");
    assert!(total >= 0.0);
    let count = i32::try_from(count).expect("small");
    #[allow(clippy::cast_precision_loss, reason = "a record count")]
    let cells = (X87::load(total) * share / count as f32).store();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let cells = round_ties_even(f64::from(cells)).max(0) as u32;
    cells
}

/// Each record's growth and the budget, from the settings: the land `T = round((PercentLand +
/// LandfillPercentage) · cells)`; players share what the neutral percentages leave, evenly; each
/// neutral kind splits its percentage evenly.
pub fn plan(
    settings: &crate::settings::Settings<'_, '_>,
    starts: &Starts,
    allowed: u32,
    growths: &mut [Growth],
) -> Result<Budget, crate::script::Error> {
    use crate::script::Error;
    let number = |name: &str| -> Result<f32, Error> {
        #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
        settings.number(name).map(|v| v as f32).ok_or(Error::BadStatement)
    };
    let optional = |name: &str| number(name).unwrap_or(0.0);
    let (percent, fill) = (number("PercentLand")?, optional("LandfillPercentage"));
    let land = percent + fill;
    assert!(land.is_finite());
    let (inner_share, outer_share) = neutral_shares(settings, starts);
    // `(LandfillPercentage + PercentLand) · cells` on the x87 stack, stored, then rounded
    // (`FUN_1000149a` at 1000156f).
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let total = (X87::load(fill) + percent) * (allowed as f32);
    #[allow(clippy::cast_precision_loss, reason = "small grids")]
    let total = round_ties_even(f64::from(total.store())).max(0) as f32;
    assert!(total >= 0.0 && total <= allowed as f32 * land.abs().max(1.0) + 1.0);
    let kinds = [
        (starts.players, (X87::load(1.0) - outer_share - inner_share).store(), "Player"),
        (starts.outer_neutrals, outer_share, "OuterNeutral"),
        (starts.inner_neutrals, inner_share, "InnerNeutral"),
    ];
    let mut at = 0usize;
    for (count, share, prefix) in kinds {
        let mut name = [0u8; 32];
        let mut field = |suffix: &str| -> Result<f32, Error> {
            let length = prefix.len() + suffix.len();
            name[..prefix.len()].copy_from_slice(prefix.as_bytes());
            name[prefix.len()..length].copy_from_slice(suffix.as_bytes());
            number(core::str::from_utf8(&name[..length]).expect("ascii"))
        };
        let (clumps, chaos) =
            if count > 0 { (field("LandClumps")?, field("LandChaos")?) } else { (1.0, 0.0) };
        for _ in 0..count {
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "small, clamped"
            )]
            let cells = record_cells(total, share, count);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let clumps = clumps.clamp(1.0, CLUMPS_MAX as f32) as u32;
            growths[at] = Growth {
                cells,
                clumps,
                chaos: chaos.clamp(-crate::clumps::CHAOS_MAX, crate::clumps::CHAOS_MAX),
            };
            at += 1;
        }
    }
    #[allow(clippy::cast_possible_truncation, reason = "small settings")]
    let budget = Budget {
        land,
        inner_share,
        outer_share,
        water_border: optional("WaterBorder") as i32,
        iterations: optional("MaxIterationsClumpGrowth").clamp(1.0, 4096.0) as u32,
        loops: loops_and_tries(settings).0,
        river_width: optional("RiverWidth").clamp(0.0, RIVER_WIDTH_MAX as f32) as u32,
        team_growth: optional("TeamGrowth") > 0.0,
        start_box: crate::catalog::StartBox::default(),
    };
    assert_eq!(at, growths.len());
    assert!(budget.iterations >= 1 && budget.iterations <= 4096);
    assert!(growths.iter().all(|g| g.clumps >= 1));
    assert!(growths.iter().all(|g| g.cells as f32 <= total + 1.0), "no share exceeds the land");
    Ok(budget)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Budget, FRONTIER_MAPS, Growth, Owners, grow};
    use crate::positions::{Point, RECORDS_MAX, Shape, Starts};
    use crate::settings::Generators;
    use std::{vec, vec::Vec};

    /// Grows two players' land from opposite sides of a small map and returns the owners.
    fn two_players(river_width: u32) -> Vec<u16> {
        let shape = Shape::new(1);
        let stride = shape.cells();
        let mut cells = vec![0u16; (stride * stride) as usize];
        let mut owners = Owners { shape, cells: &mut cells };
        let mut points = [Point::default(); RECORDS_MAX];
        let center = shape.center();
        points[0] = Point { x: center.x - 10.0, y: center.y };
        points[1] = Point { x: center.x + 10.0, y: center.y };
        let starts = Starts {
            points,
            players: 2,
            outer_neutrals: 0,
            inner_neutrals: 0,
            order: crate::positions::PLAYER_ORDER,
        };
        let growths = [Growth { cells: 2000, clumps: 2, chaos: 0.5 }; 2];
        let budget = Budget {
            land: 0.5,
            inner_share: 0.0,
            outer_share: 0.0,
            water_border: 0,
            iterations: 100,
            loops: 100,
            river_width,
            team_growth: false,
            start_box: crate::catalog::StartBox::default(),
        };
        let mut frontiers = vec![(0, 0); FRONTIER_MAPS * owners.cells.len()];
        let mut generators = Generators::new(5);
        let mut taken = vec![0u32; owners.cells.len()];
        grow((&mut owners, &mut taken), &starts, &growths, budget, &mut generators, &mut frontiers)
            .expect("no list fills up");
        cells
    }

    /// The closest squared distance between the two players' cells.
    fn closest(cells: &[u16]) -> i32 {
        let grid = i32::try_from(Shape::new(1).cells()).unwrap();
        let of = |owner: u16| -> Vec<(i32, i32)> {
            (0..grid * grid)
                .filter(|i| cells[usize::try_from(*i).unwrap()] == owner)
                .map(|i| (i % grid, i / grid))
                .collect()
        };
        let (first, second) = (of(1), of(2));
        assert!(first.len() > 100 && second.len() > 100, "both grew");
        let mut best = i32::MAX;
        for a in &first {
            for b in &second {
                best = best.min((a.0 - b.0).pow(2) + (a.1 - b.1).pow(2));
            }
        }
        best
    }

    /// Without a river the two players' land meets; with `RiverWidth 8`, every cell of one is
    /// more than the smallest drawn gap (6 = 3·8/4) from every cell of the other, because each
    /// clump's circle covers its cells. The island variant draws R1 for every candidate, so the
    /// generators end elsewhere, and one seed still gives one map.
    #[test]
    fn rivers_keep_records_apart() {
        let touching = two_players(0);
        assert!(closest(&touching) <= 2, "land without a river meets");
        let islands = two_players(8);
        assert!(closest(&islands) > 36, "a river at least six cells wide");
        assert_eq!(two_players(8), islands, "one seed, one map");
        assert_ne!(touching, islands);
    }
}
