//! Herds (`FUN_100143ad`; `notes/random_maps.md` 5.11), placed after the ring resources and
//! before forests.
//!
//! A herd is `DefineHerd(id, unit, size, min, max)`. The herd statements make a list in script
//! order (keywords 809 to 812): `HerdPerPlayer(id, n)` and `HerdPerNeutral(id, n)` add `n`
//! entries naming a herd, `RandomHerdPerPlayer n` and `RandomHerdPerNeutral n` add `n` entries
//! that draw one from the last `DefineRandomHerdSet` with R1. Each entry is placed in turn:
//!
//! - a player entry, for every player record in record order (drawing the random herd per
//!   player): up to `MaxLoopCount` tries (`FUN_10014934`), each an angle `u·2π − π` and a radius
//!   `u·(max − min) + min` from two `R0.Generate`, the site the floors of
//!   `start + (r·cos a, r·cos(π/2 − a))`, both coordinates at least 0;
//! - a neutral entry, once (`FUN_10014634`): the next record of the shared neutral order, then
//!   up to `MaxLoopCount` sites drawn by R1 from that record's cells in the order taken.
//!
//! A site (`FUN_100147a7`) is no record's centre, its box of half-size `h = round(√size · 0.5)
//! + 1` is allowed and unoccupied (`FUN_1001356e`), its height is within the resource ceiling
//! and above the sea, its box of the larger of `h` and the edge distance is allowed, there is
//! no water within the larger of `h` and the water distance, and `4h² − cliffs ≥ size` with the
//! cliff cells counted in the box of `h`. The animals (`FUN_10013c13`) take the box's allowed,
//! unoccupied, cliff-free cells (bounds clamped to the tile grid as unsigned values, `x` outer),
//! as their centres; each of `min(size, free)` animals draws its cell with R1 (erased, order
//! kept), then (`FUN_10013db2`) its facing and x jitter from `R0.NextInSeries` and its y jitter
//! from `R0.Generate`, each `(u − 0.5) · 0.75`; it occupies the 4 × 4 block from
//! `floor(centre − 2)`, keeps its corridor and joins its record's list. The animals are not
//! objects: the DLL appends them to the placed-unit list as world units at their jittered
//! points, which the EXE creates after every player's starting units
//! (`EERandomMap::PlaceStartingUnitsAndWalls_0066b921`, its last pass).

use crate::random::round_ties_even;
use crate::resources::{Placement, Rules, TYPES};
use crate::settings::{Entry, Generators, Resolved, Settings};
use rts_engine::scalar::{X87, cos};

const ANIMAL: u8 = 4;
/// Cells a herd's patch holds at most: half-size 17, that of a herd of 1024.
const PATCH_MAX: usize = 35 * 35;
/// `2π`, `π` and `π/2` as the plug-in's constants (`DAT_10017134`, `DAT_1001714c`,
/// `DAT_10017140`).
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
const PI: f32 = f32::from_bits(0x4049_0fdb);
const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);

/// One `DefineHerd`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Herd {
    /// Its position among the `DefineHerd` statements.
    index: u8,
    size: u32,
    band: (i32, i32),
}

/// The first herd defined with `id`.
fn herd(settings: &Settings<'_, '_>, id: &Resolved<'_>) -> Option<Herd> {
    let (index, entry) =
        settings.all("DefineHerd").enumerate().find(|(_, e)| e.values().first() == Some(id))?;
    let [_, _, Resolved::Number(size), Resolved::Number(min), Resolved::Number(max)] =
        entry.values()
    else {
        return None;
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped script values"
    )]
    let found = Herd {
        index: u8::try_from(index).ok()?,
        size: size.clamp(0.0, 1024.0) as u32,
        band: (min.clamp(-1.0e6, 1.0e6) as i32, max.clamp(-1.0e6, 1.0e6) as i32),
    };
    assert!(found.size <= 1024);
    assert!(found.band.0.abs() <= 1_000_000, "bands are small");
    Some(found)
}

/// The unit a herd's animals are: its `DefineHerd`'s second argument.
pub fn herd_unit<'s>(settings: &Settings<'s, '_>, index: u8) -> Option<&'s [u8]> {
    let entry: &Entry<'s> = settings.all("DefineHerd").nth(usize::from(index))?;
    let unit = match entry.values().get(1) {
        Some(Resolved::Name(name)) => Some(*name),
        _ => None,
    };
    assert!(entry.count >= 1);
    assert!(unit.is_none_or(|u| !u.is_empty()), "a named unit has a name");
    unit
}

/// One entry of the herd list: a player's or a neutral's, a named herd or a random one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Statement<'s> {
    per_player: bool,
    herd: Option<Resolved<'s>>,
}

/// The herd list's entries one statement adds (keywords 809 to 812), as `(statement, count)`.
fn statement<'s>(entry: &Entry<'s>) -> Option<(Statement<'s>, u32)> {
    let named = |name: &str| {
        let position = crate::keywords::KEYWORDS.iter().position(|k| k.name == name);
        position == Some(usize::from(entry.keyword))
    };
    let count = crate::resources::count;
    let values = entry.values();
    let found = if named("HerdPerPlayer") || named("HerdPerNeutral") {
        let per_player = named("HerdPerPlayer");
        (Statement { per_player, herd: values.first().copied() }, count(values.get(1)))
    } else if named("RandomHerdPerPlayer") || named("RandomHerdPerNeutral") {
        let per_player = named("RandomHerdPerPlayer");
        (Statement { per_player, herd: None }, count(values.first()))
    } else {
        return None;
    };
    assert!(found.1 <= crate::resources::COUNT_MAX);
    assert!(found.0.herd.is_some() || values.len() <= 1, "a random herd names no herd");
    Some(found)
}

/// Places every herd the settings ask for (`FUN_100143ad`). `land` is scratch for one record's
/// cells.
pub fn place_herds(
    placement: &mut Placement<'_, '_>,
    rules: &Rules,
    settings: &Settings<'_, '_>,
    generators: &mut Generators,
    land: &mut [(i32, i32)],
) {
    assert_eq!(TYPES[usize::from(ANIMAL)], b"Animal");
    let placed_before = placement.count;
    let starts = *placement.starts;
    let set = settings.all("DefineRandomHerdSet").last();
    let chosen = |statement: Statement<'_>, generators: &mut Generators| match statement.herd {
        Some(id) => herd(settings, &id),
        None => {
            let names = set.map_or(&[][..], Entry::values);
            let pick = crate::placing::pick_of(names.len(), &mut generators.integers)?;
            names.get(pick).and_then(|id| herd(settings, id))
        }
    };
    for entry in settings.entries() {
        let Some((statement, count)) = statement(entry) else { continue };
        for _ in 0..count {
            if statement.per_player {
                for record in starts.record_players() {
                    let Some(herd) = chosen(statement, generators) else { continue };
                    around_start(placement, rules, (herd, record), generators);
                }
            } else if let Some(herd) = chosen(statement, generators) {
                on_neutral(placement, rules, herd, generators, land);
            }
        }
    }
    assert!(placement.count <= placement.objects.len());
    assert!(placement.count == placed_before, "herds are not objects");
}

/// A herd's half-size: `round(f32(√size) · 0.5) + 1`, the root the CRT's double one.
fn half_size(herd: Herd) -> i32 {
    let root = X87::load_double(f64::from(herd.size)).sqrt();
    let half = round_ties_even(f64::from((root * 0.5f32).store())) + 1;
    assert!(half >= 1);
    assert!(half <= 17, "a herd of at most 1024");
    half
}

/// A player's herd around its start (`FUN_10014934`).
fn around_start(
    placement: &mut Placement<'_, '_>,
    rules: &Rules,
    (herd, record): (Herd, usize),
    generators: &mut Generators,
) {
    let half = half_size(herd);
    let start = placement.starts.points[record];
    for _ in 0..rules.tries {
        let u = X87::load_double(generators.floats.fraction());
        let angle = (u * TWO_PI - PI).store();
        let v = X87::load_double(generators.floats.fraction());
        let width = X87::load_double(f64::from(herd.band.1 - herd.band.0));
        let radius = (v * width + X87::load_double(f64::from(herd.band.0))).store();
        let x = (X87::load(cos(angle)) * radius + start.x).store();
        // `fst`: stored for the floor, compared with 0 as it stands.
        let y = X87::load(cos((X87::load(HALF_PI) - angle).store())) * radius + start.y;
        if x < 0.0 || y < 0.0 {
            continue;
        }
        let site = (crate::catalog::floor(x), crate::catalog::floor(y.store()));
        if site_fits(placement, rules, herd, half, site) {
            animals(placement, (herd, half, record), site, generators);
            return;
        }
    }
    assert!(record < placement.starts.players, "a player's record");
}

/// A herd on the next neutral record of the shared order (`FUN_10014634`).
fn on_neutral(
    placement: &mut Placement<'_, '_>,
    rules: &Rules,
    herd: Herd,
    generators: &mut Generators,
    land: &mut [(i32, i32)],
) {
    let half = half_size(herd);
    crate::resources::neutral_order(placement, generators);
    let mut order = placement.neutral_order;
    let Some(neutral) = order.next() else { return };
    placement.neutral_order = order;
    let record = placement.starts.players + neutral;
    let owner = crate::land::owner_value(record, placement.starts.players);
    let count = placement.cells_of(Some(owner), land);
    assert!(count <= land.len());
    for _ in 0..rules.tries {
        let last = i32::try_from(count).expect("small") - 1;
        let pick = usize::try_from(generators.integers.integer(0, last)).unwrap_or(0);
        let Some(&site) = land[..count].get(pick) else { continue };
        if site_fits(placement, rules, herd, half, site) {
            animals(placement, (herd, half, record), site, generators);
            return;
        }
    }
}

/// A box's bounds on a grid of `grid` a side, clamped as the plug-in's unsigned ones: a low
/// bound past the grid (or below 0) reads 0, a high one past it the last.
fn clamped(grid: i32, (low, high): (i32, i32)) -> (i32, i32) {
    let low = if low < 0 || low >= grid { 0 } else { low };
    let high = if high < 0 || high >= grid { grid - 1 } else { high };
    assert!(low >= 0 && high < grid);
    (low, high)
}

/// `FUN_100147a7`: whether a herd of half-size `half` fits at `site`.
fn site_fits(
    placement: &Placement<'_, '_>,
    rules: &Rules,
    herd: Herd,
    half: i32,
    (x, y): (i32, i32),
) -> bool {
    let floor = crate::catalog::floor;
    let starts = placement.starts;
    if starts.record_indices().any(|r| {
        let p = starts.points[r];
        floor(p.x) == x && floor(p.y) == y
    }) {
        return false;
    }
    let shape = placement.land.shape;
    let grid = i32::try_from(shape.cells()).expect("small");
    if !shape.allowed(x, y) {
        return false;
    }
    // `FUN_1001356e`: the box of `half`, clamped, allowed and unoccupied.
    let ((x_low, x_high), (y_low, y_high)) =
        (clamped(grid, (x - half, x + half)), clamped(grid, (y - half, y + half)));
    for cx in x_low..=x_high {
        for cy in y_low..=y_high {
            if !shape.allowed(cx, cy) || placement.occupied[placement.index(cx, cy)] {
                return false;
            }
        }
    }
    let height = placement.height(x, y);
    if height > rules.max_elevation || height < placement.terrain.threshold {
        return false;
    }
    let (edge, water) = (rules.to_edge.max(half), rules.to_water.max(half));
    if !shape.box_allowed(x, y, edge) || placement.water_near(x, y, water) {
        return false;
    }
    let cliffs = placement.cliffs_near(x, y, half);
    let room = u32::try_from(4 * half * half).expect("small").wrapping_sub(cliffs);
    room >= herd.size
}

/// `FUN_10013c13`: the herd's animals on the free cells of its box.
fn animals(
    placement: &mut Placement<'_, '_>,
    (herd, half, record): (Herd, i32, usize),
    (x, y): (i32, i32),
    generators: &mut Generators,
) {
    let grid = i32::try_from(placement.land.shape.grid()).expect("small");
    let ((x_low, x_high), (y_low, y_high)) =
        (clamped(grid, (x - half, x + half)), clamped(grid, (y - half, y + half)));
    let mut patch = [(0.0f32, 0.0f32); PATCH_MAX];
    let mut free = 0usize;
    for cx in x_low..=x_high {
        for cy in y_low..=y_high {
            let open = placement.land.shape.allowed(cx, cy)
                && !placement.occupied[placement.index(cx, cy)]
                && !placement.cliff_cell(cx, cy);
            if open {
                #[allow(clippy::cast_precision_loss, reason = "small cells")]
                let centre = (cx as f32 + 0.5, cy as f32 + 0.5);
                patch[free] = centre;
                free += 1;
            }
        }
    }
    let count = herd.size.min(u32::try_from(free).expect("small"));
    for _ in 0..count {
        let last = i32::try_from(free - 1).expect("small");
        let pick = usize::try_from(generators.integers.integer(0, last)).expect("non-negative");
        assert!(pick < free, "the draw is within the free cells");
        let centre = patch[pick];
        animal(placement, (herd, record), centre, generators);
        patch.copy_within(pick + 1..free, pick);
        free -= 1;
    }
    assert!(free <= PATCH_MAX);
    assert!(count <= herd.size, "no more animals than the herd");
}

/// `FUN_10013db2`: one animal from its cell's centre.
fn animal(
    placement: &mut Placement<'_, '_>,
    (herd, record): (Herd, usize),
    centre: (f32, f32),
    generators: &mut Generators,
) {
    let series = |generators: &mut Generators| {
        X87::load_double(f64::from(generators.floats.next_in_series()) / 2_147_483_648.0)
    };
    let facing = (series(generators) * TWO_PI - PI).store();
    let x = (X87::load(centre.0) + (series(generators) - 0.5f32) * 0.75f32).store();
    let u = X87::load_double(generators.floats.fraction());
    let y = (X87::load(centre.1) + (u - 0.5f32) * 0.75f32).store();
    let animal = crate::resources::Animal { x, y, facing, herd: herd.index };
    assert!((animal.x - centre.0).abs() <= 0.375 + 1.0e-6, "the jitter is small");
    let corner = (
        crate::catalog::floor((X87::load(centre.0) - 2.0).store()),
        crate::catalog::floor((X87::load(centre.1) - 2.0).store()),
    );
    if placement.animal_count < placement.animals.len() {
        placement.animals[placement.animal_count] = animal;
        placement.animal_count += 1;
    } else {
        placement.overflowed = true;
    }
    placement.occupy(corner, 4);
    placement.connect(centre, record);
    assert!(placement.animal_count <= placement.animals.len());
}
