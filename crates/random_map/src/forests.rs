//! Stage 17, forests (`EERMPIMCreateTrees`, `FUN_10001b86`; `notes/random_maps.md` 5.12), and
//! stage 19's choice of each object's unit (`FUN_0066f0d5`, 5.13).
//!
//! Every record, in record order, grows `ForestsPerPlayer` forests of `MaxClumpsPerForest`
//! clumps each, the trees per clump its kind's tree budget shared out (`budgets`). A forest
//! starts from one of the record's land clump points, takes its type with R1, and searches
//! with R0 for its centre around that point; its clumps then grow there with the land's clump
//! machinery (`crate::clumps`), each tree an object occupying its cell. A forest's tree type
//! indexes the last `AvailableForests` list, as the resource stage's trees do.

use crate::clumps::{CLUMPS_MAX, Clumps, Field, Limits};
use crate::positions::Point;
use crate::random::round_ties_even;
use crate::resources::{Object, Placement, Rules, TYPES};
use crate::settings::{Entry, Generators, Resolved, Settings};
use rts_engine::scalar::X87;

const TREE: u8 = 2;
/// `2π` as the plug-in stores it (`DAT_10017134`).
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
/// The angle a forest's site search advances a try (`DAT_10017284`, about a degree).
const STEP: f32 = f32::from_bits(0x3c8f_5c29);
/// Forest types a map offers at most.
pub const FORESTS_MAX: usize = 32;

/// The forest rules from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forests {
    pub per_record: u32,
    pub clumps: u32,
    pub trees_per_clump_max: u32,
    pub free_radius: f32,
    /// `ForestChaosLevel` (`S+0x274`): the clumps' chaos.
    pub chaos: f32,
    pub tries: u32,
    /// Tree percentages: players, outer neutrals, inner neutrals.
    pub percentages: [f32; 3],
    /// How many forest types are available.
    pub types: u32,
}

impl Forests {
    pub fn new(settings: &Settings<'_, '_>) -> Forests {
        let number = |name: &str, default: f64| settings.number(name).unwrap_or(default);
        // Unset ones as the plug-in resets them (`FUN_1000ff4d`): 3 forests of 4 clumps, 1000
        // tries.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped settings"
        )]
        let forests = Forests {
            per_record: number("ForestsPerPlayer", 3.0).clamp(0.0, 64.0) as u32,
            clumps: number("MaxClumpsPerForest", 4.0).clamp(1.0, 32.0) as u32,
            trees_per_clump_max: number("MaximumTreesPerClump", 10_000.0).clamp(1.0, 1.0e6) as u32,
            free_radius: number("ForestFreeRadius", 0.0).max(0.0) as f32,
            chaos: number("ForestChaosLevel", 0.0) as f32,
            tries: number("MaxTreeLoopCount", 1000.0).clamp(0.0, 10_000.0) as u32,
            percentages: [
                number("PlayerTreePercentage", 0.0) as f32,
                number("OuterNeutralTreePercentage", 0.0) as f32,
                number("InnerNeutralTreePercentage", 0.0) as f32,
            ],
            types: u32::try_from(available(settings).count()).unwrap_or(0).min(FORESTS_MAX as u32),
        };
        assert!(forests.clumps >= 1 && forests.tries <= 10_000);
        assert!(forests.types as usize <= FORESTS_MAX);
        assert!(forests.free_radius >= 0.0 && forests.free_radius.is_finite());
        forests
    }
}

/// The forest a tree's type names: entry `variant` of the last `AvailableForests` list, and
/// the first `DefineForest` with that id.
pub fn forest<'e, 's: 'e>(settings: &'e Settings<'s, '_>, variant: u8) -> Option<&'e Entry<'s>> {
    let list = settings.all("AvailableForests").last()?;
    let id = list.values().get(usize::from(variant))?;
    let found = settings.all("DefineForest").find(|e| e.values().first() == Some(id));
    assert!(found.is_none_or(|f| f.count >= 1), "a forest is named");
    assert!(list.count >= 1);
    found
}

/// The forests a map may grow: those `AvailableForests` names, else every `DefineForest`.
pub fn available<'e, 's: 'e>(
    settings: &'e Settings<'s, '_>,
) -> impl Iterator<Item = &'e Entry<'s>> {
    let listed: Option<&Entry<'s>> = settings.all("AvailableForests").last();
    let defined = settings.all("DefineForest");
    let filtered = defined.filter(move |forest| {
        assert!(forest.count >= 1, "a forest is named");
        listed.is_none_or(|list| list.values().contains(&forest.values()[0]))
    });
    assert!(listed.is_none_or(|l| l.count >= 1) || listed.is_none());
    filtered
}

/// A forest's clump object (`FUN_100099aa`, vtable 1001724c): the base clumps over the occupied
/// grid (`S+0xd0`), whose slot 2 (10009b41) asks for an allowed cell at least
/// `ForestFreeRadius` (squared, stored) from every player's start (`FUN_10009b9d`) that passes the
/// tree test, and whose slot 8 (10009bf7) lists the tree before the base takes the cell, marking
/// it occupied first (the base passes 1).
struct TreeField<'p, 'a, 'b> {
    placement: &'p mut Placement<'a, 'b>,
    rules: &'p Rules,
    radius_squared: f32,
    variant: u8,
}

impl Field for TreeField<'_, '_, '_> {
    fn acceptable(&mut self, _record: usize, (x, y): (i32, i32), _: &mut Generators) -> bool {
        if !self.placement.land.shape.allowed(x, y) {
            return false;
        }
        #[allow(clippy::cast_precision_loss, reason = "small cells")]
        let point = (x as f32, y as f32);
        let starts = self.placement.starts;
        let clear = starts.record_players().all(|player| {
            let start = starts.points[player];
            crate::placing::squared(point, (start.x, start.y)) >= self.radius_squared
        });
        let valid = clear && self.placement.valid(x, y, TREE, self.rules);
        assert!(!valid || self.placement.land.shape.allowed(x, y));
        valid
    }

    fn free(&self, (x, y): (i32, i32)) -> bool {
        let free = self.allowed((x, y)) && !self.placement.occupied[self.placement.index(x, y)];
        assert!(!free || self.placement.land.shape.allowed(x, y));
        free
    }

    fn taken(&self, (x, y): (i32, i32)) -> bool {
        let taken = self.allowed((x, y)) && self.placement.occupied[self.placement.index(x, y)];
        assert!(!taken || self.placement.land.shape.allowed(x, y));
        taken
    }

    fn mark(&mut self, _record: usize, _clump: usize, (x, y): (i32, i32)) {
        let placement = &mut *self.placement;
        if placement.count < placement.objects.len() {
            placement.objects[placement.count] = Object { x, y, kind: TREE, variant: self.variant };
            placement.count += 1;
        } else {
            placement.overflowed = true;
        }
        let index = placement.index(x, y);
        placement.occupied[index] = true;
        assert!(placement.count <= placement.objects.len());
    }

    fn started(&mut self, record: usize, _clump: usize, point: Point) {
        assert!(record < crate::positions::RECORDS_MAX);
        assert!(point.x.is_finite() && point.y.is_finite());
    }

    fn start_box(&self, record: usize, _point: Point) -> Option<((i32, i32), (i32, i32))> {
        assert!(record < crate::positions::RECORDS_MAX);
        None
    }

    fn allowed(&self, (x, y): (i32, i32)) -> bool {
        let allowed = self.placement.land.shape.allowed(x, y);
        assert!(!allowed || (x >= 0 && y >= 0));
        allowed
    }

    fn added_clump(&mut self, record: usize) {
        assert!(record < crate::positions::RECORDS_MAX);
        assert!(self.radius_squared >= 0.0);
    }

    fn marks_first(&self) -> bool {
        assert!(self.radius_squared >= 0.0);
        true
    }
}

/// The trees each kind of record grows (`FUN_10001b86`'s head): with `L = round(f32(cells ·
/// PercentLand))`, a player `round(f32(L · ((1 − outer) − inner) · PlayerTreePercentage /
/// players))`, an inner neutral `round(f32(L · inner · InnerNeutralTreePercentage / inner
/// neutrals))` and an outer one likewise, each divided (unsigned) by forests times clumps and
/// at least 1: the trees a clump grows.
fn budgets(
    settings: &Settings<'_, '_>,
    starts: &crate::positions::Starts,
    (cells, forests): (u32, &Forests),
) -> [u32; 3] {
    #[allow(clippy::cast_possible_truncation, reason = "script values are small")]
    let get = |name: &str| settings.number(name).map_or(0.0, |v| v as f32);
    let (inner, outer) = crate::land::neutral_shares(settings, starts);
    let players = (X87::load(1.0) - outer - inner).store();
    let land = (X87::load_double(f64::from(cells)) * get("PercentLand")).store();
    let land = X87::load_double(f64::from(round_ties_even(f64::from(land))));
    let records = starts.players + starts.outer_neutrals + starts.inner_neutrals;
    // `fistp` of a quotient past `i32` (a kind with no records) is the integer indefinite.
    let rounded = |value: f32| {
        if value.is_finite() && value.abs() < 2.0e9 {
            u32::from_ne_bytes(round_ties_even(f64::from(value)).to_ne_bytes())
        } else {
            0x8000_0000
        }
    };
    let count = |n: usize| X87::load_double(f64::from(u32::try_from(n).expect("small")));
    let player = (land * players * get("PlayerTreePercentage")
        / count(records - starts.outer_neutrals - starts.inner_neutrals))
    .store();
    let land_f32 = land.store();
    let inner = (X87::load(land_f32) * inner * get("InnerNeutralTreePercentage")
        / count(starts.inner_neutrals))
    .store();
    let outer = (X87::load(land_f32) * outer * get("OuterNeutralTreePercentage")
        / count(starts.outer_neutrals))
    .store();
    let per = forests.per_record.wrapping_mul(forests.clumps).max(1);
    let budget = |trees: f32| (rounded(trees) / per).max(1);
    let budgets = [budget(player), budget(outer), budget(inner)];
    assert!(budgets.iter().all(|b| *b >= 1));
    budgets
}

/// The forest type a clump object takes (`FUN_100099aa`'s tail): `round(f32(u · n))` of the
/// available forests with `u` R1's quotient, `n` itself taken as the last; an index into the
/// last `AvailableForests` list.
fn forest_type(settings: &Settings<'_, '_>, generators: &mut Generators) -> u8 {
    let types = settings.all("AvailableForests").last().map_or(0, |l| l.values().len());
    let types = u32::try_from(types).expect("small");
    let u = X87::load_double(generators.integers.fraction());
    let scaled = (u * X87::load_double(f64::from(types))).store();
    let index = u32::try_from(round_ties_even(f64::from(scaled))).unwrap_or(0);
    let index = if index == types { types.saturating_sub(1) } else { index };
    assert!(index <= types);
    u8::try_from(index).unwrap_or(u8::MAX)
}

/// Grows every record's forests into the placement's objects (`FUN_10001b86`): in record
/// order, `ForestsPerPlayer` forests, each from the record's land clump points in turn (the
/// stride `n/F + 1` when there are more points than forests, `F/n + 1` when fewer, else 1).
/// Each forest's clump object first takes its type; then R0 gives the start angle (`u · 2π`)
/// and, up to `MaxTreeLoopCount` tries (`FUN_1000b045`), a radius `u · r + r` (`r` the
/// `ForestFreeRadius`), the point `seed + (0, radius)` turned by the angle, rounded to the
/// nearest cell, the angle advancing 0.0175 a try; the first allowed cell passing the tree test
/// is the forest's centre, and its clumps grow there to completion (`FUN_1000779b`). `cells` is
/// scratch for a frontier.
pub fn grow_forests(
    placement: &mut Placement<'_, '_>,
    (rules, settings): (&Rules, &Settings<'_, '_>),
    forests: &Forests,
    generators: &mut Generators,
    cells: &mut [(i32, i32)],
) {
    assert_eq!(TYPES[usize::from(TREE)], b"Tree");
    let available = settings.all("AvailableForests").last().map_or(0, |l| l.values().len());
    if available == 0 {
        return;
    }
    let starts = *placement.starts;
    let budgets = budgets(settings, &starts, (placement.land.allowed(), forests));
    let size_of = |per: u32| crate::land::clump_size(per);
    let grid = i32::try_from(placement.land.shape.grid()).expect("small");
    let (loops, tries) = crate::land::loops_and_tries(settings);
    let limits = Limits { loops, tries, high: (grid, grid) };
    let radius = forests.free_radius;
    let radius_squared = (X87::load(radius) * radius).store();
    let reach = (X87::load(radius) + radius).store();
    for record in starts.record_indices() {
        let kind = if record < starts.players {
            0
        } else if record < starts.players + starts.outer_neutrals {
            1
        } else {
            2
        };
        let per = budgets[kind];
        let size = size_of(per);
        let seeds = *placement.seeds;
        let seeds = seeds.of(record);
        let (count, wanted) = (seeds.len(), usize::try_from(forests.per_record).expect("small"));
        // No forest is asked for, or nowhere to grow one.
        if count == 0 || wanted == 0 {
            continue;
        }
        let stride = if wanted < count {
            count / wanted + 1
        } else if count < wanted {
            wanted / count + 1
        } else {
            1
        };
        let mut next = 0usize;
        for _ in 0..wanted {
            let variant = forest_type(settings, generators);
            let seed = seeds[next];
            next = (stride + next) % count;
            let u = X87::load_double(generators.floats.fraction());
            let mut angle = (u * TWO_PI).store();
            let mut centre = None;
            for _ in 0..forests.tries {
                let u = X87::load_double(generators.floats.fraction());
                let distance = ((X87::load(reach) - radius) * u + radius).store();
                let turned = crate::clumps::turned(angle, [0.0, distance, 0.0]);
                let x = (X87::load(seed.x) + turned[0]).store();
                let y = (X87::load(turned[1]) + seed.y).store();
                angle = (X87::load(STEP) + angle).store();
                let cell = (round_ties_even(f64::from(x)), round_ties_even(f64::from(y)));
                if placement.land.shape.allowed(cell.0, cell.1)
                    && placement.valid(cell.0, cell.1, TREE, rules)
                {
                    centre = Some(cell);
                    break;
                }
            }
            let Some(centre) = centre else { continue };
            #[allow(clippy::cast_precision_loss, reason = "small cells")]
            let point = Point { x: centre.0 as f32, y: centre.1 as f32 };
            let clumps = usize::try_from(forests.clumps).expect("small").clamp(1, CLUMPS_MAX);
            let mut field =
                TreeField { placement: &mut *placement, rules, radius_squared, variant };
            let chaos = forests.chaos;
            let mut object = Clumps::new(
                record,
                (clumps, per, size),
                chaos,
                point,
                limits,
                &mut field,
                generators,
            );
            object.grow_all(&mut field, generators, cells);
            placement.overflowed |= object.overflowed();
        }
    }
    assert!(placement.count <= placement.objects.len());
}

/// The unit an object becomes (`FUN_0066f0d5`): fixed units for stone, gold, berries, fish and
/// steel; a tree picks one of its forest's units with R1. Names are as the scripts write them.
pub fn unit<'s>(
    settings: &Settings<'s, '_>,
    object: &Object,
    integers: &mut crate::random::Random,
) -> Option<&'s [u8]> {
    let fixed: [&'static [u8]; 7] =
        [b"Res-StoneMine", b"Res-GoldMine", b"", b"Res-ForageBush", b"", b"Res-Fish", b"Res-Iron"];
    if object.kind != TREE {
        let name = fixed[usize::from(object.kind)];
        return (!name.is_empty()).then_some(name);
    }
    assert_eq!(object.kind, TREE);
    let forest = forest(settings, object.variant)?;
    let units = forest.values().get(2..).unwrap_or(&[]);
    if units.is_empty() {
        return None;
    }
    let last = i32::try_from(units.len() - 1).expect("small");
    assert!(last >= 0);
    let chosen = units[usize::try_from(integers.integer(0, last)).expect("non-negative")];
    assert!(usize::from(object.kind) < TYPES.len());
    match chosen {
        Resolved::Name(name) => Some(name),
        Resolved::Number(_) => None,
    }
}

/// Whether two unit names match as the game matches them: spaces and case ignored.
pub fn same_unit(script: &[u8], database: &[u8]) -> bool {
    assert!(script.len() <= 256 && database.len() <= 256, "names are short");
    let mut a = script.iter().filter(|b| **b != b' ').map(u8::to_ascii_lowercase);
    let mut b = database.iter().filter(|b| **b != b' ').map(u8::to_ascii_lowercase);
    for _ in 0..script.len() + database.len() + 1 {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (x, y) if x != y => return false,
            _ => {}
        }
    }
    unreachable!("both names end within their lengths")
}
