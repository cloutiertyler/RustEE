//! How the resources stage places one resource (`notes/random_maps.md` 5.11), as the plug-in
//! does it: per player (`FUN_10014b19`), per neutral record (`FUN_1001533d`) and in rings
//! (`FUN_1001568e`), each accepting a candidate (`FUN_1001506d`) or falling back on the best one
//! it saw, then committing it (`FUN_10014e36`).
//!
//! The stage keeps one list per record (`FUN_10002bc6`): the record's centre, then every point
//! placed for it except fish. A candidate is refused where it is a centre, outside its own
//! player's distance band, or nearer than `ResourceSeperation` to any listed point. Distances are
//! squared (`GE2DPoint::DistanceToSquared`), and so are the bands, squared when read
//! (`ResourcePlacementLimit`, keyword 806). Committing appends the object, occupies the 4 × 4
//! block from `floor(point − 2)`, and, except for fish, marks a corridor to the nearest listed
//! point of the record (`crate::corridors`) and lists the point.

use crate::random::Random;
use crate::resources::{Object, Placement, Rules, TYPES};
use crate::settings::{Generators, Settings};
use rts_engine::scalar::X87;

/// The fish type.
pub(crate) const FISH: u8 = 5;
/// The tree type.
pub(crate) const TREE: u8 = 2;
/// Points the records' lists hold at most, centres apart: the resource stage's objects (not
/// fish) and the herds' animals; the forests list none.
pub const LISTED_MAX: usize = 4096 + crate::resources::ANIMALS_MAX;

/// A point placed for a record, as its list holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Listed {
    pub record: u8,
    pub x: f32,
    pub y: f32,
}

/// `GE2DPoint::DistanceToSquared`: `dx² + dy²` on the stack.
pub(crate) fn squared(a: (f32, f32), b: (f32, f32)) -> X87 {
    let (dx, dy) = (X87::load(a.0) - b.0, X87::load(a.1) - b.1);
    let squared = dx * dx + dy * dy;
    assert!(squared.double() >= 0.0 || squared.double().is_nan());
    squared
}

/// A draw among `count` listed things, `Generate(0, count - 1)`. With none listed (a script
/// whose climate names no forests or herds) the original still draws, and names nothing.
pub(crate) fn pick_of(count: usize, integers: &mut Random) -> Option<usize> {
    assert!(count < 1 << 20, "a script's short list");
    let Some(last) = count.checked_sub(1) else {
        let _ = integers.next_in_series();
        return None;
    };
    let pick = usize::try_from(integers.integer(0, i32::try_from(last).expect("short"))).ok()?;
    assert!(pick < count, "the draw is within the list");
    Some(pick)
}

/// A point's cell: the floors of its coordinates, as `ROUND` less one does.
fn cell((x, y): (f32, f32)) -> (i32, i32) {
    let floor = crate::catalog::floor;
    let cell = (floor(x), floor(y));
    // `floor` holds a coordinate far off the map at its limit, so compare with it held too.
    let limit = crate::catalog::COORDINATE_MAX;
    let (x, y) = (x.clamp(-limit, limit), y.clamp(-limit, limit));
    assert!(f64::from(cell.0) <= f64::from(x) && f64::from(cell.1) <= f64::from(y));
    cell
}

impl Placement<'_, '_> {
    /// Record `record`'s centre: its position.
    fn centre(&self, record: usize) -> (f32, f32) {
        let point = self.starts.points[record];
        assert!(record < crate::positions::RECORDS_MAX);
        assert!(point.x.is_finite() && point.y.is_finite());
        (point.x, point.y)
    }

    /// Whether `record` is a player's.
    fn is_player(&self, record: usize) -> bool {
        let records = self.starts.players + self.starts.outer_neutrals + self.starts.inner_neutrals;
        assert!(record < records, "a record");
        record < self.starts.players
    }

    /// `FUN_1001506d`: whether a resource of `kind` may stand at cell `(x, y)` for `record`.
    /// Over every record's list: no centre is the cell itself, the record's own centre (a
    /// player's) lies within the type's squared band, and every placed point is at least the
    /// separation away (squared).
    pub(crate) fn accepts(
        &self,
        rules: &Rules,
        kind: u8,
        (x, y): (i32, i32),
        record: usize,
    ) -> bool {
        assert!(usize::from(kind) < TYPES.len());
        #[allow(clippy::cast_precision_loss, reason = "small cells")]
        let point = (x as f32, y as f32);
        let separation = (X87::load(rules.separation) * rules.separation).store();
        let (low, high) = rules.bands[usize::from(kind)];
        let records = self.starts.players + self.starts.outer_neutrals + self.starts.inner_neutrals;
        for index in self.starts.record_indices() {
            let centre = self.centre(index);
            if centre == point {
                return false;
            }
            if index == record && self.is_player(record) {
                let distance = squared(point, centre);
                if distance < low || distance > high {
                    return false;
                }
            }
        }
        let near = self.listed[..self.listed_count]
            .iter()
            .any(|p| squared((p.x, p.y), point).partial_cmp(&separation).is_none_or(|o| o.is_lt()));
        assert!(records <= crate::positions::RECORDS_MAX);
        assert!(self.listed_count <= self.listed.len());
        !near
    }

    /// Fish's own test (`FUN_100151f9`): an unoccupied cell more than two height steps under
    /// the sea (the bound summed on the stack), whose neighbours `(x + 1, y)`, `(x, y + 1)` and
    /// `(x + 1, y + 1)` lie inside the tile grid and on the allowed grid, and whose box of one
    /// (`FUN_10013628`) is allowed.
    pub(crate) fn fish_valid(&self, x: i32, y: i32) -> bool {
        let shape = self.land.shape;
        let grid = i32::try_from(shape.grid()).expect("small");
        if !shape.allowed(x, y) || self.occupied[self.index(x, y)] {
            return false;
        }
        let bound = X87::load(self.terrain.threshold) - (X87::load(self.terrain.step) * 2.0);
        if bound.partial_cmp(&self.height(x, y)).is_none_or(|o| o.is_le()) {
            return false;
        }
        let inside = x + 1 < grid && y + 1 < grid;
        let neighbours = inside
            && shape.allowed(x + 1, y)
            && shape.allowed(x, y + 1)
            && shape.allowed(x + 1, y + 1);
        assert!(x >= 0 && y >= 0, "an allowed cell is in the grid");
        neighbours && shape.box_allowed(x, y, 1)
    }

    /// Whether a resource of `kind` may stand at `(x, y)`: fish's test or the others'.
    pub(crate) fn valid_for(&self, kind: u8, (x, y): (i32, i32), rules: &Rules) -> bool {
        assert!(usize::from(kind) < TYPES.len());
        let valid =
            if kind == FISH { self.fish_valid(x, y) } else { self.valid(x, y, kind, rules) };
        assert!(!valid || self.land.shape.allowed(x, y), "valid cells are on the map");
        valid
    }

    /// The occupied grid's index of cell `(x, y)`.
    pub(crate) fn index(&self, x: i32, y: i32) -> usize {
        let grid = i32::try_from(self.land.shape.cells()).expect("small");
        assert!((0..grid).contains(&x) && (0..grid).contains(&y), "a cell of the grid");
        usize::try_from(y * grid + x).expect("inside")
    }

    /// Occupies the `size × size` block from `(x, y)` (`FUN_1001376f`), cells off the grid
    /// skipped.
    pub(crate) fn occupy(&mut self, (x, y): (i32, i32), size: i32) {
        let grid = i32::try_from(self.land.shape.cells()).expect("small");
        assert!((1..=16).contains(&size), "a small block");
        for cx in x..x + size {
            for cy in y..y + size {
                if (0..grid).contains(&cx) && (0..grid).contains(&cy) {
                    let index = self.index(cx, cy);
                    self.occupied[index] = true;
                }
            }
        }
        assert!(self.occupied.len() >= usize::try_from(grid * grid).expect("small"));
    }

    /// The tail every placement shares (`FUN_10014e36` and the herd's `FUN_10013db2`): the
    /// corridor from `point` to the nearest point `record`'s list holds (its centre first, a
    /// later point winning a tie), then `point` joins the list.
    pub(crate) fn connect(&mut self, point: (f32, f32), record: usize) {
        let mut best = self.centre(record);
        for listed in &self.listed[..self.listed_count] {
            if usize::from(listed.record) != record {
                continue;
            }
            let here = squared(point, (listed.x, listed.y)).store();
            if squared(point, best) >= here {
                best = (listed.x, listed.y);
            }
        }
        let grid = i32::try_from(self.land.shape.cells()).expect("small");
        crate::corridors::mark(self.occupied, grid, (point, best), crate::corridors::WIDTH);
        if self.listed_count < self.listed.len() {
            let record = u8::try_from(record).expect("a record");
            self.listed[self.listed_count] = Listed { record, x: point.0, y: point.1 };
            self.listed_count += 1;
        } else {
            self.overflowed = true;
        }
        assert!(self.listed_count <= self.listed.len());
    }

    /// `FUN_10014e36`: a tree first draws its forest type with R1 among the available forests;
    /// the object joins the list, its 4 × 4 block from `floor(point − 2)` is occupied, and,
    /// except for fish, the record's corridor is marked and the point listed.
    pub(crate) fn commit_resource(
        &mut self,
        settings: &Settings<'_, '_>,
        (kind, point, record): (u8, (f32, f32), usize),
        generators: &mut Generators,
    ) {
        assert!(usize::from(kind) < TYPES.len());
        let variant = if kind == TREE {
            let forests = settings.all("AvailableForests").last().map_or(0, |l| l.values().len());
            let picked = pick_of(forests, &mut generators.integers);
            u8::try_from(picked.unwrap_or(0)).unwrap_or(0)
        } else {
            0
        };
        let (x, y) = cell(point);
        if self.count < self.objects.len() {
            self.objects[self.count] = Object { x, y, kind, variant };
            self.count += 1;
        } else {
            self.overflowed = true;
        }
        let corner = (
            crate::catalog::floor((X87::load(point.0) - 2.0).store()),
            crate::catalog::floor((X87::load(point.1) - 2.0).store()),
        );
        self.occupy(corner, 4);
        if kind != FISH {
            self.connect(point, record);
        }
        assert!(self.count <= self.objects.len());
    }
}

/// A record's cells in the order taken, and the water list.
pub(crate) type Lists<'a> = (&'a [(i32, i32)], &'a [(i32, i32)]);

/// What a search remembers when no candidate is accepted: the best one and its score.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fallback {
    point: (f32, f32),
    miss: f32,
}

/// One player's `ResourcePerPlayer` of `kind` (`FUN_10014b19`): for each, up to `MaxLoopCount`
/// candidates, each an R1 pick from the record's cells in the order its land was taken (fish
/// from the water list); a valid candidate either is accepted and committed, or is scored by
/// how far its squared distance from the start lies from the squared band's low end, when
/// below it, else from its high end, the first scored and then any strictly better one kept.
/// With none accepted, the kept one is committed.
pub(crate) fn per_player(
    placement: &mut Placement<'_, '_>,
    (rules, settings): (&Rules, &Settings<'_, '_>),
    (kind, record): (u8, usize),
    (cells, water): Lists<'_>,
    generators: &mut Generators,
) {
    if cells.is_empty() {
        return;
    }
    let centre = placement.centre(record);
    let (low, high) = rules.bands[usize::from(kind)];
    for _ in 0..rules.per_player[usize::from(kind)] {
        let mut kept: Option<Fallback> = None;
        let mut placed = false;
        for _ in 0..rules.tries {
            let list = if kind == FISH { water } else { cells };
            if list.is_empty() {
                break;
            }
            let last = i32::try_from(list.len() - 1).expect("bounded");
            let picked = list[usize::try_from(generators.integers.integer(0, last)).expect("pick")];
            #[allow(clippy::cast_precision_loss, reason = "small cells")]
            let point = (picked.0 as f32, picked.1 as f32);
            if !placement.valid_for(kind, picked, rules) {
                continue;
            }
            let distance = squared(point, centre).store();
            if placement.accepts(rules, kind, picked, record) {
                placement.commit_resource(settings, (kind, point, record), generators);
                placed = true;
                break;
            }
            let bound = if low <= distance { high } else { low };
            let miss = (X87::load(distance) - bound).abs();
            if kept.is_none_or(|k| miss < k.miss) {
                kept = Some(Fallback { point, miss: miss.store() });
            }
        }
        if let Some(fallback) = kept.filter(|_| !placed) {
            placement.commit_resource(settings, (kind, fallback.point, record), generators);
        }
    }
    assert!(placement.count <= placement.objects.len());
    assert!(low <= high || low > high, "bands are numbers");
}

/// One neutral record's resource of `kind` (`FUN_1001533d`, once: `FUN_10015666` gives a
/// neutral one): fish from the water list, committed at the first valid cell; others from the
/// record's cells, committed when accepted, else kept, the candidate farther from the centre
/// (squared, a tie to the newer) replacing the kept one (`FUN_100155cc`).
pub(crate) fn per_neutral(
    placement: &mut Placement<'_, '_>,
    (rules, settings): (&Rules, &Settings<'_, '_>),
    (kind, record): (u8, usize),
    (cells, water): Lists<'_>,
    generators: &mut Generators,
) {
    let centre = placement.centre(record);
    let mut kept: Option<(f32, f32)> = None;
    for _ in 0..rules.tries {
        let list = if kind == FISH { water } else { cells };
        if list.is_empty() {
            continue;
        }
        let last = i32::try_from(list.len() - 1).expect("bounded");
        let picked = list[usize::try_from(generators.integers.integer(0, last)).expect("pick")];
        #[allow(clippy::cast_precision_loss, reason = "small cells")]
        let point = (picked.0 as f32, picked.1 as f32);
        if kind == FISH {
            if placement.fish_valid(picked.0, picked.1) {
                placement.commit_resource(settings, (kind, point, record), generators);
                return;
            }
            continue;
        }
        if !placement.valid(picked.0, picked.1, kind, rules) {
            continue;
        }
        if placement.accepts(rules, kind, picked, record) {
            placement.commit_resource(settings, (kind, point, record), generators);
            return;
        }
        kept = Some(match kept {
            None => point,
            Some(old) => {
                let before = squared(centre, old).store();
                if squared(centre, point) >= before { point } else { old }
            }
        });
    }
    if let Some(point) = kept {
        placement.commit_resource(settings, (kind, point, record), generators);
    }
    assert!(placement.count <= placement.objects.len());
}

/// `PlaceResourceInRing(type, min, max)` for every player record and every such statement
/// (`FUN_1001568e`): up to `MaxLoopCount` tries, each an angle `u·2π − π` and a radius
/// `(max − min)·u + min` from two `R0.NextInSeries`, the point `start + (r·cos a, r·cos(π/2 −
/// a))` with the engine's cosine, kept unrounded; its cell must be allowed and valid for the
/// type. An accepted one is committed; otherwise the best is kept by `|d² − bound|`, the bound
/// the ring's unsquared `max` when its `min` is at most `d²`, else `min`.
pub(crate) fn in_rings(
    placement: &mut Placement<'_, '_>,
    (rules, settings): (&Rules, &Settings<'_, '_>),
    generators: &mut Generators,
) {
    use crate::settings::Resolved;
    const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
    const PI: f32 = f32::from_bits(0x4049_0fdb);
    const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);
    let before = placement.count;
    let starts = *placement.starts;
    for record in starts.record_players() {
        let centre = placement.centre(record);
        for entry in settings.all("PlaceResourceInRing") {
            let [Resolved::Name(name), Resolved::Number(low), Resolved::Number(high)] =
                entry.values()
            else {
                continue;
            };
            let Some(kind) = crate::resources::kind(name) else { continue };
            #[allow(clippy::cast_possible_truncation, reason = "integer keywords")]
            let (low, high) = (*low as i32, *high as i32);
            let mut kept: Option<Fallback> = None;
            let mut placed = false;
            for _ in 0..rules.tries {
                let u = X87::load_double(
                    f64::from(generators.floats.next_in_series()) / 2_147_483_648.0,
                );
                let angle = (u * TWO_PI - PI).store();
                let v = X87::load_double(
                    f64::from(generators.floats.next_in_series()) / 2_147_483_648.0,
                );
                #[allow(clippy::cast_precision_loss, reason = "small ring widths")]
                let radius =
                    (X87::load((high - low) as f32) * v + X87::load_double(f64::from(low))).store();
                let x = (X87::load(rts_engine::scalar::cos(angle)) * radius + centre.0).store();
                let across = (X87::load(HALF_PI) - angle).store();
                let y = (X87::load(rts_engine::scalar::cos(across)) * radius + centre.1).store();
                let at = cell((x, y));
                if !placement.land.shape.allowed(at.0, at.1)
                    || !placement.valid_for(kind, at, rules)
                {
                    continue;
                }
                let distance = squared((x, y), centre).store();
                if placement.accepts(rules, kind, at, record) {
                    placement.commit_resource(settings, (kind, (x, y), record), generators);
                    placed = true;
                    break;
                }
                #[allow(clippy::cast_precision_loss, reason = "small ring radii")]
                let bound = if low as f32 <= distance { high as f32 } else { low as f32 };
                let miss = (X87::load(distance) - bound).abs();
                if kept.is_none_or(|k| miss < k.miss) {
                    kept = Some(Fallback { point: (x, y), miss: miss.store() });
                }
            }
            if let Some(fallback) = kept.filter(|_| !placed) {
                placement.commit_resource(settings, (kind, fallback.point, record), generators);
            }
        }
    }
    assert!(placement.count >= before);
    assert!(placement.count <= placement.objects.len());
}
