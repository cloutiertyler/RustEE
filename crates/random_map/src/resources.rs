//! Stage 16, resources (`EERMPIMGenerateResources`, `FUN_10002bc6`; `notes/random_maps.md` 5.11).
//!
//! For each resource type in order (stone, gold, tree, berry, animal, fish, steel), every player
//! places its `ResourcePerPlayer` count on its own land within the type's distance band from
//! its start (`ResourcePlacementLimit`), the main fairness rule, then the neutral land takes
//! `ResourcePerNeutralLand` from a shared order of neutral records. `PlaceResourceInRing`
//! entries follow, per player. A tile is valid when it is no record's centre, unoccupied, at a
//! land height under `MaxResourceElevation`, `ResourceToEdgeDistance` inside the map and
//! `ResourceToWaterDistance` from water; fish want water two steps under the threshold. Each
//! placement occupies a 4 × 4 block.
//!
//! Players go in record order (by team). Fish draw from the water list the EXE collects after
//! the land stage. Herds are in `crate::herds`. A tile also needs no plug-in cliff cell (a
//! 2 × 2 of heights spanning more than a step) within one cell. Each placement but a fish's
//! marks its corridor (`crate::placing`, `crate::corridors`).

use crate::heights::Terrain;
use crate::land::Owners;
use crate::positions::Starts;
use crate::settings::{Generators, Resolved, Settings};
use rts_engine::scalar::X87;

/// Resource types in the order they are placed, as the scripts name them.
pub const TYPES: [&[u8]; 7] = [b"Stone", b"Gold", b"Tree", b"Berry", b"Animal", b"Fish", b"Steel"];
/// Objects one map places at most: a cell of the gigantic map's `441 × 441` each, since every
/// object occupies its own cell before the next is placed (a tree its cell, a resource its
/// 4 × 4 block). The plug-in's list (`S+0x120`, `FUN_10009c40`) grows without a limit; 2048,
/// the bound before, dropped half the forests of a large four-player Highlands map.
pub const OBJECTS_MAX: usize = 441 * 441;
const _: () = assert!(OBJECTS_MAX == (crate::positions::SIDES[5] as usize * 2 + 1).pow(2));

/// A placed resource: its cell and type (an index into [`TYPES`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Object {
    pub x: i32,
    pub y: i32,
    pub kind: u8,
    /// A tree's forest type, as an index among the available forests; 0 otherwise.
    pub variant: u8,
}

/// A type's index from its script name; `Iron` is `Steel`.
pub fn kind(name: &[u8]) -> Option<u8> {
    let name = if name == b"Iron" { b"Steel".as_slice() } else { name };
    let found = TYPES.iter().position(|t| *t == name).and_then(|p| u8::try_from(p).ok());
    assert!(found.is_none_or(|k| usize::from(k) < TYPES.len()));
    assert!(found.is_none_or(|k| TYPES[usize::from(k)] == name), "the index names the type");
    found
}

/// Resources or herds one statement asks for at most. The plug-in has no limit; the shipped
/// scripts ask for 110 fish at most (`kFishPerNeutral` of the gigantic Mediterranean map), and 64,
/// the bound before, left the larger Tournament Islands and Mediterranean maps short of fish.
pub(crate) const COUNT_MAX: u32 = 1024;

/// A statement's count of resources or herds: none for a name, a missing or a negative value.
pub(crate) fn count(value: Option<&Resolved<'_>>) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let count = match value {
        Some(Resolved::Number(n)) => n.clamp(0.0, f64::from(COUNT_MAX)) as u32,
        _ => 0,
    };
    assert!(count <= COUNT_MAX);
    assert!(count == 0 || value.is_some());
    count
}

/// The placement rules from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    pub per_player: [u32; 7],
    pub per_neutral: [u32; 7],
    /// Each type's distance band from its player's start, squared.
    pub bands: [(f32, f32); 7],
    pub separation: f32,
    pub to_edge: i32,
    pub to_water: i32,
    /// Normalized.
    pub max_elevation: f32,
    /// Normalized: trees' own limit (`MaxTreeElevation`).
    pub max_tree_elevation: f32,
    pub tries: u32,
}

impl Rules {
    /// The rules, each unset one at the plug-in's default (`FUN_1000ff4d`, run before the
    /// scripts): a separation of 3 (`DAT_100172fc`), edge and water distances of 3, 2000 tries,
    /// elevation ceilings of 20 (`DAT_1001730c`), and bands from 0 to `u32::MAX`. The ceilings
    /// are normalized after reading and raised to the land threshold when below it
    /// (the settings reader's tail, `FUN_1000c268`).
    pub fn new(settings: &Settings<'_, '_>, terrain: &Terrain) -> Rules {
        let number = |name: &str, default: f64| settings.number(name).unwrap_or(default);
        #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
        let ceiling = |name: &str| {
            let normal = terrain.normalize(number(name, 20.0) as f32);
            if normal < terrain.threshold { terrain.threshold } else { normal }
        };
        #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
        #[allow(clippy::cast_sign_loss, reason = "clamped")]
        let mut rules = Rules {
            per_player: [0; 7],
            per_neutral: [0; 7],
            bands: [(0.0, u32::MAX as f32); 7],
            separation: number("ResourceSeperation", 3.0) as f32,
            to_edge: number("ResourceToEdgeDistance", 3.0) as i32,
            to_water: number("ResourceToWaterDistance", 3.0) as i32,
            max_elevation: ceiling("MaxResourceElevation"),
            max_tree_elevation: ceiling("MaxTreeElevation"),
            tries: number("MaxLoopCount", 2000.0).clamp(1.0, 10_000.0) as u32,
        };
        let typed = |values: &[Resolved<'_>]| match values.first() {
            Some(Resolved::Name(name)) => kind(name).map(usize::from),
            _ => None,
        };
        for entry in settings.all("ResourcePerPlayer") {
            if let Some(t) = typed(entry.values()) {
                rules.per_player[t] = count(entry.values().get(1));
            }
        }
        for entry in settings.all("ResourcePerNeutralLand") {
            if let Some(t) = typed(entry.values()) {
                rules.per_neutral[t] = count(entry.values().get(1));
            }
        }
        for entry in settings.all("ResourcePlacementLimit") {
            if let (Some(t), [_, Resolved::Number(a), Resolved::Number(b)]) =
                (typed(entry.values()), entry.values())
            {
                // Squared as integers when read (keyword 806, `S+0x68 + 8t`), as the plug-in
                // compares squared distances.
                #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
                let (a, b) =
                    (a.clamp(-46_340.0, 46_340.0) as i32, b.clamp(-46_340.0, 46_340.0) as i32);
                #[allow(clippy::cast_precision_loss, reason = "small squares")]
                let band = ((a * a) as f32, (b * b) as f32);
                rules.bands[t] = band;
            }
        }
        assert!(rules.tries >= 1);
        assert!(rules.per_player.iter().chain(&rules.per_neutral).all(|c| *c <= COUNT_MAX));
        assert!(rules.max_elevation.is_finite());
        rules
    }
}

/// The shared order in which neutral records take placements (`FUN_10015a2c`), built the first
/// time a neutral placement needs it, and the cursor every type and herd advances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeutralOrder {
    order: [u8; crate::positions::RECORDS_MAX],
    len: usize,
    cursor: usize,
    built: bool,
}

impl Default for NeutralOrder {
    fn default() -> NeutralOrder {
        let order = NeutralOrder {
            order: [0; crate::positions::RECORDS_MAX],
            len: 0,
            cursor: 0,
            built: false,
        };
        assert!(!order.built);
        assert_eq!(order.len, 0);
        order
    }
}

impl NeutralOrder {
    /// The next neutral record (an index among the neutrals), advancing the shared cursor
    /// (`DAT_1001a9a0`); `None` when the order holds none.
    pub(crate) fn next(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        let neutral = usize::from(self.order[self.cursor % self.len]);
        self.cursor += 1;
        assert!(self.built, "a built order");
        assert!(neutral < crate::positions::RECORDS_MAX);
        Some(neutral)
    }

    /// Builds the order when it holds none (`FUN_10015a2c`, called on every type's and herd's
    /// neutral pass until it holds a record): the neutral records holding land (`held`), inner
    /// (`+0x39` clear) and outer apart, each in record order. The first is an R1 pick among the
    /// inner ones, or among the outer ones when there are no inner. Then passes alternate, an
    /// outer pass after an inner pick and an inner one after an outer pick, each taking the
    /// remaining record of its kind farthest from the last one taken: a candidate whose squared
    /// distance beats the best score so far (from −1) draws `u` from R0 (`NextInSeries` over
    /// the modulus) and scores `d² − u·d²·0.5`, stored. A pass over an empty kind takes none.
    pub(crate) fn ensure(
        &mut self,
        starts: &Starts,
        held: &dyn Fn(usize) -> bool,
        generators: &mut Generators,
    ) {
        if self.len > 0 {
            return;
        }
        let (outer, neutrals) =
            (starts.outer_neutrals, starts.outer_neutrals + starts.inner_neutrals);
        assert!(starts.players + neutrals <= crate::positions::RECORDS_MAX);
        let point = |n: u8| {
            let p = starts.points[starts.players + usize::from(n)];
            (p.x, p.y)
        };
        let mut kinds = [[0u8; crate::positions::RECORDS_MAX]; 2];
        let mut lengths = [0usize; 2];
        for n in (0..neutrals).filter(|n| held(*n)) {
            let kind = usize::from(n < outer);
            kinds[kind][lengths[kind]] = u8::try_from(n).expect("small");
            lengths[kind] += 1;
        }
        if lengths[0] + lengths[1] == 0 {
            return;
        }
        let first = usize::from(lengths[0] == 0);
        let last = i32::try_from(lengths[first] - 1).expect("small");
        let pick = usize::try_from(generators.integers.integer(0, last)).expect("non-negative");
        self.take(&mut kinds[first], &mut lengths[first], pick);
        let mut pass = 1 - first;
        while lengths[0] + lengths[1] > 0 {
            let previous = point(self.order[self.len - 1]);
            let mut best = -1.0f32;
            let mut chosen = lengths[pass];
            for (index, candidate) in kinds[pass][..lengths[pass]].iter().enumerate() {
                let distance = crate::placing::squared(point(*candidate), previous);
                let stored = distance.store();
                if distance > best {
                    let next = generators.floats.next_in_series();
                    let u = X87::load_double(f64::from(next) / 2_147_483_648.0);
                    best = (X87::load(stored) - u * stored * 0.5).store();
                    chosen = index;
                }
            }
            if chosen < lengths[pass] {
                self.take(&mut kinds[pass], &mut lengths[pass], chosen);
            }
            pass = 1 - pass;
        }
        self.built = true;
        assert!(self.len <= neutrals, "every neutral at most once");
        assert!(self.order[..self.len].iter().all(|n| usize::from(*n) < neutrals));
    }

    /// Appends `kind[pick]` to the order and erases it from `kind`, order kept.
    fn take(&mut self, kind: &mut [u8], length: &mut usize, pick: usize) {
        assert!(pick < *length, "a pick from the list");
        self.order[self.len] = kind[pick];
        self.len += 1;
        kind.copy_within(pick + 1..*length, pick);
        *length -= 1;
        assert!(self.len <= crate::positions::RECORDS_MAX);
    }
}

#[derive(Debug)]
/// Where resources go, and what is placed.
pub struct Placement<'a, 'b> {
    pub land: &'a Owners<'b>,
    /// Each cell's place in the order the land stage took it: a record's cell list
    /// (`record+4`) is its cells in this order.
    pub taken: &'a [u32],
    /// Each record's land clump points, where its forests start.
    pub seeds: &'a crate::land::Seeds,
    pub heights: &'a [f32],
    pub working: u32,
    pub terrain: Terrain,
    pub starts: &'a Starts,
    pub occupied: &'a mut [bool],
    pub objects: &'a mut [Object],
    pub count: usize,
    /// The neutral records' shared order.
    pub neutral_order: NeutralOrder,
    /// The herds' animals, in the order placed: the DLL appends them to the placed-unit list
    /// (`S+0x160`), not the object list, and the EXE creates them after every player's
    /// starting units.
    pub animals: &'a mut [Animal],
    pub animal_count: usize,
    /// The points placed for each record, fish apart, in the order placed (the plug-in's
    /// per-record lists, after each record's centre).
    pub listed: &'a mut [crate::placing::Listed],
    pub listed_count: usize,
    /// Whether a list of fixed size had no room for something the original would have placed
    /// (its lists grow without a limit): the map must then be refused, not left short.
    pub overflowed: bool,
}

/// A herd's animal (`FUN_10013db2`): where it stands (its cell plus a jitter of up to 0.375),
/// its facing, and its herd's position among the `DefineHerd` statements.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Animal {
    pub x: f32,
    pub y: f32,
    pub facing: f32,
    pub herd: u8,
}

/// Herd animals one map holds at most.
pub const ANIMALS_MAX: usize = 4096;

impl Placement<'_, '_> {
    /// [`cells_of`] for this placement.
    pub(crate) fn cells_of(&self, owner: Option<u16>, cells: &mut [(i32, i32)]) -> usize {
        assert!(owner != Some(0), "water has no record");
        let count = cells_of(self, owner, cells);
        assert!(count <= cells.len());
        count
    }

    pub(crate) fn height(&self, x: i32, y: i32) -> f32 {
        let index = usize::try_from(y).expect("on the map") * self.working as usize
            + usize::try_from(x).expect("on the map");
        assert!(index < self.heights.len());
        assert!(self.land.shape.allowed(x, y), "heights are read on allowed cells");
        self.heights[index]
    }

    fn grid(&self) -> i32 {
        // The plug-in's grids as the port keeps them: the allowed vertices, `N + 1` a side.
        let grid = i32::try_from(self.land.shape.cells()).expect("small");
        assert!(grid > 0);
        assert!(grid <= 441, "the gigantic grid is 441 cells");
        grid
    }

    /// Whether a resource of type `kind` may stand at `(x, y)` (`FUN_100140e6`).
    pub(crate) fn valid(&self, x: i32, y: i32, kind: u8, rules: &Rules) -> bool {
        assert!(usize::from(kind) < TYPES.len());
        if self.land.owner(x, y).is_none()
            || self.occupied[usize::try_from(y * self.grid() + x).expect("on the map")]
        {
            return false;
        }
        let records = self.starts.players + self.starts.outer_neutrals + self.starts.inner_neutrals;
        // A record's centre is its position's floor (`ROUND`, less one when it rounded up).
        let floor = crate::catalog::floor;
        let centre =
            self.starts.points[..records].iter().any(|p| floor(p.x) == x && floor(p.y) == y);
        // `FUN_10013628`: the tile's box widened by the edge distance, corners allowed.
        if centre || !self.land.shape.box_allowed(x, y, rules.to_edge) {
            return false;
        }
        let height = self.height(x, y);
        if TYPES[usize::from(kind)] == b"Fish" {
            return self.fish_valid(x, y);
        }
        let tall = if TYPES[usize::from(kind)] == b"Tree" {
            rules.max_tree_elevation
        } else {
            rules.max_elevation
        };
        // Refused above the type's ceiling, then accepted from the land threshold up.
        let dry = height <= tall && height >= self.terrain.threshold;
        assert!(height.is_finite());
        assert!(!dry || height >= self.terrain.threshold, "dry ground is above the sea");
        dry && !self.water_near(x, y, rules.to_water) && self.cliffs_near(x, y, 1) == 0
    }

    /// Whether an allowed cell left to no record lies in the box `reach` around `(x, y)`
    /// (`FUN_100134b4`): the box's bounds clamp as the plug-in's unsigned ones do, a low bound
    /// past the grid (or below 0) reading 0 and a high one past it the last row.
    pub(crate) fn water_near(&self, x: i32, y: i32, reach: i32) -> bool {
        let grid = self.grid();
        let low = |v: i32| if v < 0 || v >= grid { 0 } else { v };
        let high = |v: i32| if v < 0 || v >= grid { grid - 1 } else { v };
        let (x_low, x_high) = (low(x - reach), high(x + reach));
        let (y_low, y_high) = (low(y - reach), high(y + reach));
        let near = (x_low..=x_high)
            .any(|cx| (y_low..=y_high).any(|cy| self.land.owner(cx, cy) == Some(0)));
        assert!(x_low >= 0 && y_low >= 0, "the box starts in the grid");
        assert!(x_high < grid && y_high < grid, "the box ends in the grid");
        near
    }

    /// Whether cell `(x, y)` is a cliff to the plug-in (`FUN_10013fbd`): its four corners
    /// `(x, y)` to `(x + 1, y + 1)` are allowed (`FUN_10002139`) and their heights span more than one
    /// elevation step (`S+0x26c`). The plug-in's own test on its heights after the EXE's
    /// cleanup, apart from the EXE's cliff painter (`crate::cliffs`).
    pub(crate) fn cliff_cell(&self, x: i32, y: i32) -> bool {
        let corners = [(x, y), (x, y + 1), (x + 1, y), (x + 1, y + 1)];
        if !corners.iter().all(|(cx, cy)| self.land.shape.allowed(*cx, *cy)) {
            return false;
        }
        let heights = corners.map(|(cx, cy)| self.height(cx, cy));
        let (low, high) = heights.iter().fold((heights[0], heights[0]), |(low, high), h| {
            (if *h < low { *h } else { low }, if high < *h { *h } else { high })
        });
        assert!(low <= high, "the span runs upward");
        assert!(self.terrain.step > 0.0, "one elevation step");
        // The span in extended precision against the stored step.
        f64::from(high) - f64::from(low) > f64::from(self.terrain.step)
    }

    /// How many cells of the box `reach` around `(x, y)` are cliffs (`FUN_10014307`); the
    /// box's bounds clamp to the grid as the plug-in's unsigned ones do: a low bound past the
    /// grid (or below 0) reads 0, a high bound past it the last row.
    pub(crate) fn cliffs_near(&self, x: i32, y: i32, reach: i32) -> u32 {
        assert!(reach >= 0);
        let grid = self.grid();
        let low = |v: i32| if v < 0 || v >= grid { 0 } else { v };
        let high = |v: i32| if v < 0 || v >= grid { grid - 1 } else { v };
        let (x_low, x_high) = (low(x - reach), high(x + reach));
        let (y_low, y_high) = (low(y - reach), high(y + reach));
        let mut count = 0u32;
        for cx in x_low..=x_high {
            for cy in y_low..=y_high {
                count += u32::from(self.cliff_cell(cx, cy));
            }
        }
        assert!(x_low >= 0 && y_low >= 0, "the box starts in the grid");
        let cells = (x_high - x_low + 1).max(0) * (y_high - y_low + 1).max(0);
        assert!(count <= u32::try_from(cells).expect("a box's cells"), "a count of its cells");
        count
    }
}

/// The cells of one record's land in the order its clumps took them (the record's list,
/// `record+4`, which the land stage fills as each cell is taken), or, for fish (`owner`
/// `None`), the water list: every cell left to no record by the land stage, `x` outer and `y`
/// inner, as the EXE collects it between the land and flat stages (`EERandomMap_cpp_0066b369`,
/// the list the DLL reads at `S+0x134` and never writes).
pub(crate) fn cells_of(
    placement: &Placement<'_, '_>,
    owner: Option<u16>,
    cells: &mut [(i32, i32)],
) -> usize {
    let grid = placement.grid();
    let mut count = 0usize;
    for outer in 0..grid {
        for inner in 0..grid {
            let (x, y, matches) = match owner {
                Some(owner) => (inner, outer, placement.land.owner(inner, outer) == Some(owner)),
                None => (
                    outer,
                    inner,
                    placement.land.shape.on_map(outer, inner)
                        && placement.land.owner(outer, inner) == Some(0),
                ),
            };
            if matches {
                cells[count] = (x, y);
                count += 1;
            }
        }
    }
    if owner.is_some() {
        let taken = placement.taken;
        let stride = grid;
        cells[..count].sort_unstable_by_key(|(x, y)| {
            taken[usize::try_from(y * stride + x).expect("on the grid")]
        });
    }
    assert!(count <= cells.len());
    assert!(cells[..count].iter().all(|(x, y)| placement.land.shape.allowed(*x, *y)));
    count
}

/// Places every resource the rules ask for (`FUN_10002bc6`): for each type in order, every
/// player record's `ResourcePerPlayer` (`FUN_10014aad`), then the neutral records'
/// `ResourcePerNeutralLand` from the shared order (`FUN_10015299`, which builds the order on
/// its first pass even when the count is 0); then the rings. `cells` is scratch: the water
/// list, then one record's cells.
pub fn place(
    placement: &mut Placement<'_, '_>,
    rules: &Rules,
    settings: &Settings<'_, '_>,
    generators: &mut Generators,
    cells: &mut [(i32, i32)],
) {
    let starts = *placement.starts;
    let placed_before = placement.count;
    assert!(starts.players <= 16);
    let water_count = cells_of(placement, None, cells);
    let (water, rest) = cells.split_at_mut(water_count);
    for kind in 0..u8::try_from(TYPES.len()).expect("seven types") {
        for record in starts.record_players() {
            let owner = crate::land::owner_value(record, starts.players);
            let count = cells_of(placement, Some(owner), rest);
            let lists = (&rest[..count], &*water);
            crate::placing::per_player(
                placement,
                (rules, settings),
                (kind, record),
                lists,
                generators,
            );
        }
        neutral_order(placement, generators);
        for _ in 0..rules.per_neutral[usize::from(kind)] {
            let mut order = placement.neutral_order;
            let Some(neutral) = order.next() else { break };
            placement.neutral_order = order;
            let record = starts.players + neutral;
            let owner = crate::land::owner_value(record, starts.players);
            let count = cells_of(placement, Some(owner), rest);
            let lists = (&rest[..count], &*water);
            crate::placing::per_neutral(
                placement,
                (rules, settings),
                (kind, record),
                lists,
                generators,
            );
        }
    }
    crate::placing::in_rings(placement, (rules, settings), generators);
    assert!(placement.count <= placement.objects.len());
    assert!(placement.count >= placed_before, "placing only adds");
}

/// Builds the shared neutral order if it holds none, from the neutral records holding land.
pub(crate) fn neutral_order(placement: &mut Placement<'_, '_>, generators: &mut Generators) {
    let starts = *placement.starts;
    let mut order = placement.neutral_order;
    let held = |neutral: usize| {
        let owner = crate::land::owner_value(starts.players + neutral, starts.players);
        let grid = placement.grid();
        (0..grid).any(|y| (0..grid).any(|x| placement.land.owner(x, y) == Some(owner)))
    };
    order.ensure(&starts, &held, generators);
    placement.neutral_order = order;
    assert!(placement.neutral_order.len <= crate::positions::RECORDS_MAX);
}

#[cfg(test)]
mod tests {
    use super::{COUNT_MAX, NeutralOrder, count};
    use crate::positions::{Point, RECORDS_MAX, Starts};
    use crate::settings::{Generators, Resolved};

    /// A script's count is kept whole: the shipped scripts ask for up to 110 fish, and a count
    /// held at 64 parted a large Tournament Islands map from NeoEE's
    /// (`notes/random_maps.md` 5.11). Only what no script means is held.
    #[test]
    fn counts_past_sixty_four_are_kept() {
        assert_eq!(count(Some(&Resolved::Number(90.0))), 90);
        assert_eq!(count(Some(&Resolved::Number(110.0))), 110);
        assert_eq!(count(Some(&Resolved::Number(1.0e9))), COUNT_MAX);
        assert_eq!(count(Some(&Resolved::Number(-1.0))), 0);
        assert_eq!(count(Some(&Resolved::Name(b"Fish"))), 0);
        assert_eq!(count(None), 0);
    }

    /// The shared neutral order visits every neutral record once before repeating, alternates
    /// inner and outer while both remain, and is the same from the same seed.
    #[test]
    fn the_neutral_order_visits_each_record_once() {
        let mut starts = Starts {
            points: [Point::default(); RECORDS_MAX],
            players: 2,
            outer_neutrals: 3,
            inner_neutrals: 3,
            order: crate::positions::PLAYER_ORDER,
        };
        for (n, point) in starts.points.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let a = n as f32;
            *point = Point { x: 40.0 + 10.0 * (a * 1.3).cos(), y: 40.0 + 10.0 * (a * 1.3).sin() };
        }
        let run = || {
            let (mut order, mut generators) = (NeutralOrder::default(), Generators::new(17));
            order.ensure(&starts, &|_| true, &mut generators);
            let picks: [usize; 12] = core::array::from_fn(|_| order.next().unwrap());
            (picks, generators)
        };
        let (picks, after) = run();
        assert_eq!(run(), (picks, after), "one seed, one order");
        let mut first = picks[..6].to_vec();
        first.sort_unstable();
        assert_eq!(first, [0, 1, 2, 3, 4, 5], "each neutral once");
        assert_eq!(picks[..6], picks[6..], "then the order repeats");
        for pair in picks[..6].windows(2) {
            assert_ne!(pair[0] < 3, pair[1] < 3, "inner and outer alternate");
        }
    }
}
