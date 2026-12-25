//! The target scan (`ScanForEnemy_0061ac11`, `notes/actions.md` 2.2): how a unit that looks for
//! enemies chooses one, read in the decompilation and the disassembly of the user's
//! `Empire Earth.exe`.
//!
//! The scan looks over a box of tiles about its centre (`FindTargetInBox_0062ebee`), nothing
//! when no other player's threat stands in the box's influence cells
//! (`EEInfluenceTable::SumOthersValue_004a03fa`). It takes the region table's cells over the
//! box (`crate::regions`) in two lists, those touching the unit's own cell and the rest, and
//! weighs the units in them (`GetTargetWeight_006399ca`) with the `dbaiunittargeting` record of
//! how the unit fights (`GetTargetingRecord_0062ea64`), until one scores the record's
//! commitment:
//!
//! - A unit that shoots (`FUN_0063969a`) scrambles each list by the tick's draw
//!   (`EEPhysics+0xb0`, [`World::tick_draw`]) and walks the cells, and each cell's units, from
//!   the back.
//! - A hand-to-hand unit (`FUN_00639d7d`) first weighs the near cells' candidates from the
//!   nearest out, equals in the order met, then the far cells as above.
//!
//! A building is listed in every cell its footprint touches (`crate::region_cells`), so it is met
//! in the first of them walked. The original remembers the candidates wider than a tile it has
//! weighed (`GetTargetWeight_006399ca`'s first test) and passes them over the next time; so does
//! the port, for the first [`WIDE_MAX`]. Weighing one again changes nothing, only costs: its
//! score is no longer above the best, or it is given up already.

use super::{Goal, Target};
use crate::computer::targeting::{self, Row, SHIPPED};
use crate::regions::{FOUND_MAX, REGION_TILES};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The score to beat before any candidate is taken (0xfffe7960).
const SCORE_LEAST: i32 = -100_000;
/// Half a tile, to the middle of the centre's (`DAT_00824ad0`).
const HALF: f32 = 0.5;
/// The cells most scans cover: a box of up to 93 tiles a side, a reach of 46.
const CELLS_USUAL: usize = 1024;
/// Every cell of the largest map, for a reach beyond that.
const CELLS_ALL: usize =
    (crate::region_cells::SIDE_CELLS * crate::region_cells::SIDE_CELLS) as usize;
const _: () = assert!(CELLS_USUAL < CELLS_ALL && CELLS_ALL <= 1 << 16, "cells count in u16");

/// The wide candidates a scan remembers.
const WIDE_MAX: usize = 32;

/// A box of tiles, inclusive: `(low, high)` corners.
type Tiles = ((i32, i32), (i32, i32));

/// What a scan knows of its unit (`GetTargetingRecord_0062ea64`) and the best found so far.
struct Scan {
    index: u32,
    unit: Unit,
    row: Row,
    /// How the unit fights: 0 hand to hand, 1 seeing as far as it shoots, 2 shooting farther.
    mode: usize,
    /// The scan's centre when it is not the unit's own tile: that tile's middle.
    centre: Option<(f32, f32)>,
    reach_squared: f32,
    range_squared: f32,
    minimum_squared: f32,
    /// The unit's attack, rounded.
    attack: i32,
    best: Option<u32>,
    score: i32,
    /// A candidate scored the record's commitment: the walk ends.
    chosen: bool,
    /// The candidates wider than a tile weighed so far (`+8`), and how many.
    wide: ([u32; WIDE_MAX], usize),
}

/// `GetTargetWeight_006399ca`'s score of a candidate that passed its tests: the record's words
/// for a target that attacks the scanner, stands in range, hits less hard, moves more slowly
/// and cannot move at all, then its nearness (word 7 over the squared distance) and the family
/// factor times word 6, each stored and rounded to nearest. A candidate at no distance divides
/// by 0 and adds the integer indefinite, as the original's `fistp` gives it.
fn score(row: &Row, facts: &Facts, squared: f32, factor: f32) -> i32 {
    assert!(squared >= 0.0, "a squared distance");
    assert!(factor > 0.0, "a target the weapon hurts");
    let words = [
        (facts.attacks_scanner, row.attacking_self),
        (facts.in_range, row.in_range),
        (facts.weaker, row.stronger),
        (facts.slower, row.faster),
        (facts.stationary, row.stationary),
    ];
    let sum = words.iter().filter(|(holds, _)| *holds).fold(0i32, |s, (_, w)| s.wrapping_add(*w));
    let near = (X87::load_double(f64::from(row.proximity)) / squared).store();
    let family = (X87::load_double(f64::from(row.family)) * factor).store();
    sum.wrapping_add(X87::load(near).round()).wrapping_add(X87::load(family).round())
}

/// What [`score`] asks of a candidate.
struct Facts {
    attacks_scanner: bool,
    in_range: bool,
    weaker: bool,
    slower: bool,
    stationary: bool,
}

/// The region cells over `tiles` (its corners divided by 3, truncating) on a map of `side`
/// cells, x outer and y inner, as `(near, far)` counts of `cells`: those touching cell `own`
/// from the front, the rest after them.
fn split_cells<const N: usize>(
    tiles: Tiles,
    own: (i32, i32),
    side: i32,
    cells: &mut [u16; N],
) -> (usize, usize) {
    assert!(tiles.0.0 <= tiles.1.0 && tiles.0.1 <= tiles.1.1, "a box");
    let span =
        |low: i32, high: i32| (low / REGION_TILES).max(0)..=(high / REGION_TILES).min(side - 1);
    let (mut near, mut far) = ([0u16; 9], 0usize);
    let mut near_count = 0usize;
    for x in span(tiles.0.0, tiles.1.0) {
        for y in span(tiles.0.1, tiles.1.1) {
            let cell = crate::region_cells::Cells::at(x, y).expect("clamped to the map");
            let cell = u16::try_from(cell).expect("fewer cells than 65536");
            if (x - own.0).abs() <= 1 && (y - own.1).abs() <= 1 {
                near[near_count] = cell;
                near_count += 1;
            } else {
                cells[far] = cell;
                far += 1;
            }
        }
    }
    cells.copy_within(0..far, near_count);
    cells[..near_count].copy_from_slice(&near[..near_count]);
    assert!(near_count + far <= N, "the box's cells fit");
    (near_count, far)
}

impl World<'_> {
    /// `ScanForEnemy_0061ac11` for unit `index`: while the countdown (`+0x2ac`) runs, nothing,
    /// unless the order is a move that may fight on its way (`+0x30` clear), which looks at every
    /// evaluation. A find is attacked, the order waiting behind when it is a move, a patrol or
    /// an exploration, and the owner marks contact with the target's. Every look restarts the
    /// countdown.
    pub(super) fn target_scan(&mut self, index: u32) -> bool {
        // Read in place: most scripted units ask every tick and leave here.
        let order = self.units()[crate::map::index(index)].order_goal();
        let fights_on_the_way =
            matches!(order.target, Target::Location { facing, .. } if facing.engage);
        if self.units()[crate::map::index(index)].scan_milliseconds > 0 && !fights_on_the_way {
            return false;
        }
        let unit = self.units()[crate::map::index(index)];
        let countdown = self.class_of(&unit).scan_milliseconds;
        let found = self.find_target(index, self.scan_centre(index), 1.0);
        if let Some(target) = found {
            let aimed = &self.units()[crate::map::index(target)];
            let goal = Target::Unit { id: aimed.id, tile: self.attack_tile(aimed) };
            let keep = matches!(
                order.target,
                Target::Location { .. } | Target::Patrol { .. } | Target::Explore { .. }
            );
            assert_ne!(aimed.id, unit.id, "nobody is at war with itself");
            self.push_goal(index, Goal { target: goal, player: false, attempts: 0 }, keep);
            // The owner marks contact with the target's (`EEPlayer::MarkContact` 0055609b).
            self.mark_contact(unit.owner, target);
        }
        self.unit_mut(index).scan_milliseconds = i32::try_from(countdown).unwrap_or(i32::MAX);
        assert!(order.is_some() || !fights_on_the_way, "a move is an order");
        found.is_some()
    }

    /// The tile a scan by unit `index` looks about: the floor of the point it made contact at
    /// (`+0x118`), when it has one, its stance goes back there (`+9`) and no player gave its
    /// order; else its own (`+0x1c`, `+0x20`).
    fn scan_centre(&self, index: u32) -> (i32, i32) {
        let unit = &self.units()[crate::map::index(index)];
        let order = unit.order_goal();
        let returns = self.stance(unit).returns_to_contact && !(order.is_some() && order.player);
        let floor = |value: f32| {
            let whole = X87::load(value).round();
            if value < whole as f32 { whole - 1 } else { whole }
        };
        let centre = match unit.contact {
            Some((x, y)) if returns => (floor(x), floor(y)),
            _ => self.region_tile(index),
        };
        assert!(centre.0 >= 0 && centre.1 >= 0, "a tile of the map");
        assert!(centre.0 < 512 && centre.1 < 512, "a tile of the largest map");
        centre
    }

    /// The tile unit `index` is listed under (`+0x1c`, `+0x20`). Its deletion writes neither
    /// (`EEComplexUnit::Invalidate` 005e91c3, `RTSUnit::Invalidate` 00628b8e), so a deleted
    /// building keeps its footprint's low corner, about which a fighter that razed it looks for
    /// its next target; its position's while it is off the map.
    pub(super) fn region_tile(&self, index: u32) -> (i32, i32) {
        let listed = self.hot[crate::map::index(index)];
        let (x, y) = if listed.tile != crate::contacts::END {
            (listed.tile % 512, listed.tile / 512)
        } else {
            let unit = &self.units()[crate::map::index(index)];
            // Only some classes, a building's among them, are listed by a corner
            // (`crate::contacts::footprint`).
            match u32::from(listed.footprint) {
                0 | 1 => unit.tile(),
                side => unit.kept_corner(side),
            }
        };
        assert!(x < 1 << 16 && y < 1 << 16, "a tile");
        (i32::try_from(x).expect("small"), i32::try_from(y).expect("small"))
    }

    /// `FindTargetInBox_0062ebee` about `centre`: the target unit `index` picks
    /// (`PickAttackTarget_0062e99d`) in the box whose half side is the larger of its sight and
    /// its range times `ranges`, rounded up. Nothing for a unit with no attack, or when the influence
    /// cells over the box hold no other player's threat.
    pub(super) fn find_target(
        &mut self,
        index: u32,
        centre: (i32, i32),
        ranges: f32,
    ) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let (sight, range) = (class.line_of_sight, class.range * ranges);
        if class.attack == 0.0 {
            return None;
        }
        let half = crate::scalar::ceiling(if range <= sight { sight } else { range }).min(1024);
        let tiles = ((centre.0 - half, centre.1 - half), (centre.0 + half, centre.1 + half));
        if !crate::computer::influence::others_in_tiles(self, unit.owner, tiles) {
            return None;
        }
        let mut scan = self.scan_of(index, centre, ranges);
        // The box's cells, at most one more a side than its tiles hold.
        let along = usize::try_from(half * 2 / REGION_TILES + 2).expect("not negative");
        if along * along <= CELLS_USUAL {
            self.walk_cells::<CELLS_USUAL>(&mut scan, tiles);
        } else {
            self.walk_cells::<CELLS_ALL>(&mut scan, tiles);
        }
        assert!(scan.best.is_none_or(|b| b != index), "never itself");
        assert!(scan.best.is_some() || !scan.chosen, "only a target is chosen");
        scan.best
    }

    /// `GetTargetingRecord_0062ea64`: what the scan by unit `index` about tile `centre` knows
    /// of its unit: its range times `ranges`, but for how it fights.
    fn scan_of(&self, index: u32, centre: (i32, i32), ranges: f32) -> Scan {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let base = &self.rules.classes[usize::from(unit.class)];
        let (sight, range) = (class.line_of_sight, class.range);
        let mode = if base.melee {
            0
        } else if sight < range {
            2
        } else {
            1
        };
        let own = self.region_tile(index) == centre;
        #[allow(clippy::cast_precision_loss, reason = "a tile of the largest map")]
        let middle = (centre.0 as f32 + HALF, centre.1 as f32 + HALF);
        let range = range * ranges;
        let reach = if range <= sight { sight } else { range };
        assert!(mode < SHIPPED.len(), "a record for every mode");
        assert!(reach >= 0.0, "sight and range are never negative");
        Scan {
            index,
            unit,
            row: SHIPPED[mode],
            mode,
            centre: (!own).then_some(middle),
            reach_squared: reach * reach,
            range_squared: range * range,
            minimum_squared: base.minimum_range * base.minimum_range,
            attack: X87::load(class.attack).round(),
            best: None,
            score: SCORE_LEAST,
            chosen: false,
            wide: ([0; WIDE_MAX], 0),
        }
    }

    /// The walks of `FUN_0063969a` and `FUN_00639d7d` (the module's note) over `tiles`, leaving
    /// the best candidate in `scan`.
    #[inline(never)]
    fn walk_cells<const N: usize>(&mut self, scan: &mut Scan, tiles: Tiles) {
        let side = i32::try_from(self.map().side()).expect("a map's side");
        let side = (side + REGION_TILES - 1) / REGION_TILES;
        let own = self.region_tile(scan.index);
        let own = (own.0 / REGION_TILES, own.1 / REGION_TILES);
        let mut cells = [0u16; N];
        let (near, far) = split_cells(tiles, own, side, &mut cells);
        let (near, far) = cells[..near + far].split_at_mut(near);
        let draw = u32::from(self.tick_draw);
        if scan.mode == 0 {
            self.weigh_by_distance(scan, near, tiles);
        } else {
            crate::computer::aid::scramble(near, draw);
            self.weigh_cells(scan, near, tiles);
        }
        if !scan.chosen {
            crate::computer::aid::scramble(far, draw);
            self.weigh_cells(scan, far, tiles);
        }
        assert!(near.len() <= 9, "the cells about one cell");
        assert!(scan.best.is_none() || scan.score > SCORE_LEAST, "a target scored");
    }

    /// Weighs the candidates of `cells` within `tiles`, the last cell first and each cell's
    /// newest unit first, until one is chosen.
    fn weigh_cells(&mut self, scan: &mut Scan, cells: &[u16], tiles: Tiles) {
        let mut units = [0u32; FOUND_MAX];
        for cell in cells.iter().rev() {
            let count = self.candidates_in(scan, u32::from(*cell), tiles, &mut units);
            for at in units[..count].iter().rev() {
                self.weigh(scan, *at);
                if scan.chosen {
                    return;
                }
            }
        }
        assert!(!scan.chosen, "a choice ends the walk");
        assert!(cells.len() <= CELLS_ALL, "cells of the map");
    }

    /// Weighs the candidates of the near `cells` within `tiles` from the nearest to the unit's
    /// position out, until one is chosen. The original files them in a map by squared distance
    /// (stored as a float) as it meets them, an equal after those before it.
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    fn weigh_by_distance(&mut self, scan: &mut Scan, cells: &[u16], tiles: Tiles) {
        let mut units = [0u32; FOUND_MAX];
        let mut sorted = [(0.0f32, 0u32); FOUND_MAX];
        let mut total = 0usize;
        for cell in cells {
            let count = self.candidates_in(scan, u32::from(*cell), tiles, &mut units);
            for at in units[..count].iter().rev() {
                crate::room::place("units a scan weighs", total, FOUND_MAX);
                let unit = &self.units()[crate::map::index(*at)];
                let squared = super::melee::flat_distance_squared(
                    (scan.unit.x, scan.unit.y),
                    (unit.x, unit.y),
                );
                // Before the first one farther, so after its equals.
                let place = sorted[..total].partition_point(|(other, _)| *other <= squared);
                sorted.copy_within(place..total, place + 1);
                sorted[place] = (squared, *at);
                total += 1;
            }
        }
        assert!(sorted[..total].windows(2).all(|w| w[0].0 <= w[1].0), "nearest first");
        for (_, at) in &sorted[..total] {
            self.weigh(scan, *at);
            if scan.chosen {
                break;
            }
        }
        assert!(scan.mode == 0, "only hand to hand");
    }

    /// The units of region cell `cell` standing on `tiles` that `IsAttackableCandidate_00639993`
    /// lets through, oldest entry first, in `units`; returns how many: another player's, whom
    /// the scanner's owner is at war with, with hit points left and not frozen (`+0x33b`).
    fn candidates_in(
        &self,
        scan: &Scan,
        cell: u32,
        (low, high): Tiles,
        units: &mut [u32; FOUND_MAX],
    ) -> usize {
        let mut count = 0usize;
        let mut at = self.region_cells.first(cell);
        for _ in 0..self.unit_count {
            if at == crate::region_cells::NONE {
                break;
            }
            let slot = self.region_cells.slot(at);
            let unit = &self.units[crate::map::index(slot)];
            let alive = unit.hit_points > 0 && !unit.frozen;
            if alive && self.at_war(scan.unit.owner, unit.owner) && unit.owner != scan.unit.owner {
                let (x, y) = self.region_tile(slot);
                if (low.0..=high.0).contains(&x) && (low.1..=high.1).contains(&y) {
                    crate::room::push("units a scan weighs", units, &mut count, slot);
                }
            }
            at = self.region_cells.next(at);
        }
        assert!(count <= FOUND_MAX, "a bounded cell");
        assert!(units[..count].iter().all(|u| *u != scan.index), "never the scanner");
        count
    }

    /// `GetTargetWeight_006399ca` for candidate `at`: past its tests and scoring more than the
    /// best so far, it must be one the unit can get to (`CanPathToUnit_0062d696`), or is given
    /// up for 30 s (`MarkTargetUnreachable_005e8651`). It becomes the best, and is chosen when
    /// its score reaches the record's commitment (word 9) or its object is the record's own
    /// (word 5), which scores 0.
    fn weigh(&mut self, scan: &mut Scan, at: u32) {
        assert!(!scan.chosen, "a choice ends the walk");
        assert_ne!(at, scan.index, "never itself");
        let target = self.units()[crate::map::index(at)];
        if self.rules.classes[usize::from(target.class)].tile_size > 1 {
            let (listed, count) = &mut scan.wide;
            if listed[..*count].contains(&at) {
                return;
            }
            // Past the room one is only weighed again, which changes nothing.
            if *count < WIDE_MAX {
                listed[*count] = at;
                *count += 1;
            }
        }
        let Some(squared) = self.weighed_distance(scan, &target, at) else { return };
        // Asked last of the lookups, and only when the set holds any: it may erase.
        let given_up = self.units()[crate::map::index(scan.index)].unreachable.count != 0;
        if given_up && self.marked_unreachable(scan.index, at, true) {
            return;
        }
        let Some(factor) = self.weapon_factor(scan, &target, squared) else { return };
        let special = i32::from(target.class) == scan.row.object;
        let weight = if special {
            0
        } else {
            let theirs = self.class_of(&target);
            #[allow(clippy::cast_precision_loss, reason = "an attack, small")]
            let facts = Facts {
                attacks_scanner: self.attack_goal_on(&target, scan.unit.id),
                in_range: squared <= scan.range_squared,
                weaker: theirs.attack < scan.attack as f32,
                slower: theirs.maximum_velocity < self.class_of(&scan.unit).maximum_velocity,
                stationary: theirs.maximum_velocity == 0.0,
            };
            score(&scan.row, &facts, squared, factor)
        };
        if weight <= scan.score {
            return;
        }
        if !self.can_path_to_unit(scan.index, at).0 {
            self.mark_unreachable(scan.index, at);
            return;
        }
        scan.best = Some(at);
        scan.score = weight;
        scan.chosen = special || weight >= scan.row.commit;
    }

    /// The first tests of `GetTargetWeight_006399ca`: the squared distance from the unit, or
    /// from the scan's centre when that is another tile, to `target`'s aim point
    /// (`SquaredDistanceToAimPoint_00633541`; its position for a hand-to-hand unit), `None`
    /// beyond the reach, or when the target is not one to look for: the world's unless it
    /// attacks the scanner, a wall, a class never targeted, a foundation not begun, one the
    /// owner does not see, an open gate door, or a priest the scanner can neither convert nor
    /// attack.
    fn weighed_distance(&self, scan: &Scan, target: &Unit, at: u32) -> Option<f32> {
        let wall = targeting::wall(self, target) && !targeting::flagged(target);
        if wall || !self.scannable_owner(&scan.unit, target) {
            return None;
        }
        let from = scan.centre.unwrap_or((scan.unit.x, scan.unit.y));
        let to = if scan.mode == 0 {
            (target.x, target.y)
        } else {
            let aim = self.struck_point(target);
            (aim[0], aim[1])
        };
        // Stored (`fst`, 00639a93), but compared as it still stands on the stack.
        let unrounded = crate::weapon_range::flat_squared(from, to);
        let squared = unrounded.store();
        if unrounded > scan.reach_squared || !self.special_targetable(&scan.unit, target) {
            return None;
        }
        let owner = scan.unit.owner;
        if crate::sight::waiting_to_begin(target)
            || !crate::triggers::conditions::visible_to(self, target, owner, true)
            || self.open_door(at)
        {
            return None;
        }
        // The class asked about is the candidate's (`mov ebx, [target+0x2c]`, 006399d8; its
        // `+0x4b4`, 00639b2a): a priest is no target for what can neither convert it nor
        // attack it. What a priest itself looks for is not asked here.
        let kind = self.class_of(target).unit_class;
        let priest = crate::conversion::PRIEST_KINDS.contains(&kind);
        if priest
            && !self.convertible(&scan.unit, target)
            && !self.can_attack_target(&scan.unit, target)
        {
            return None;
        }
        assert!(squared >= 0.0, "a square");
        assert!(target.owner != owner, "another player's");
        Some(squared)
    }

    /// The weapon's tests of `GetTargetWeight_006399ca` at `squared`: the family factor of the
    /// unit's ammunition on the target, `None` when it is 0, nearer than the minimum range,
    /// not in range of a unit that cannot move and sees as far as it shoots, or behind
    /// something that blocks the line of fire.
    fn weapon_factor(&self, scan: &Scan, target: &Unit, squared: f32) -> Option<f32> {
        let fixed = self.class_of(&scan.unit).maximum_velocity == 0.0;
        if fixed && scan.mode == 1 && squared >= scan.range_squared {
            return None;
        }
        if squared < scan.minimum_squared {
            return None;
        }
        let family = self.rules.classes[usize::from(target.class)].family;
        let factor = targeting::family_factor(self, &scan.unit, family, target);
        assert!(factor >= 0.0, "a factor");
        assert!(squared <= scan.reach_squared, "within the reach");
        (factor > 0.0 && self.fire_clear(&scan.unit, target)).then_some(factor)
    }

    /// `FUN_006319bc`: whether `unit` may target `target`'s class: one that may be targeted at
    /// all (`IsTargetableClass_00631a09`), and the guarded objects (0x5a and 0x1ff) only by a
    /// building or a computer's unit (`player+0x9b4`).
    pub(super) fn special_targetable(&self, unit: &Unit, target: &Unit) -> bool {
        if !crate::struck::targetable(self.class_of(target).unit_class, target.class) {
            return false;
        }
        let guarded = super::melee::GUARDED_OBJECTS.contains(&target.class);
        let building = crate::units::is_building(self.class_of(unit));
        assert!(unit.id != target.id, "never itself");
        !guarded || building || self.is_computer(unit.owner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::{Facing, Point};
    use crate::world::tests::Fixture;

    const SPOTTED: u16 = 5004;

    /// The shooting record's words (`SHIPPED[1]`) for a weaker, slower target in range that
    /// attacks the scanner, then its nearness and family parts rounded to even, and the integer
    /// indefinite for a target at no distance.
    #[test]
    fn the_score_sums_the_records_words() {
        let mut facts = Facts {
            attacks_scanner: false,
            in_range: false,
            weaker: false,
            slower: false,
            stationary: false,
        };
        let row = SHIPPED[1];
        // 2 / 4 and 1 · 1.5 round to the even 0 and 2.
        assert_eq!(score(&row, &facts, 4.0, 1.5), 2);
        facts.attacks_scanner = true;
        facts.in_range = true;
        assert_eq!(score(&row, &facts, 4.0, 1.5), 15 + 30 + 2);
        facts.weaker = true;
        facts.slower = true;
        facts.stationary = true;
        assert_eq!(score(&row, &facts, 1.0, 1.0), 15 + 30 + 6 + 6 - 500 + 2 + 1);
        facts.stationary = false;
        assert!(score(&row, &facts, 0.0, 1.0) < SCORE_LEAST, "divided by 0");
    }

    /// The cells of a box split into those touching the unit's own and the rest, x outer and y
    /// inner, with the cells off the map left out.
    #[test]
    fn the_boxs_cells_split_about_the_units() {
        let mut cells = [0u16; CELLS_USUAL];
        // Tiles -1 to 11 each way: cells 0 to 3 on a map of 3 cells a side, so 0 to 2.
        let (near, far) = split_cells(((-1, -1), (11, 11)), (0, 0), 3, &mut cells);
        let at = |x, y| u16::try_from(crate::region_cells::Cells::at(x, y).unwrap()).unwrap();
        assert_eq!((near, far), (4, 5));
        assert_eq!(cells[..4], [at(0, 0), at(0, 1), at(1, 0), at(1, 1)], "touching");
        let rest = [at(0, 2), at(1, 2), at(2, 0), at(2, 1), at(2, 2)];
        assert_eq!(cells[4..9], rest, "the rest in order");
    }

    /// A world where player 1's scanner (class 1) stands at (25.5, 24.5), seeing 12 tiles, with
    /// enemies of player 2 as given (class, tile x); returns whom the scan attacks, by place.
    fn attacked(tweak: impl FnOnce(&mut Fixture), enemies: &[(u16, f32)]) -> Option<usize> {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 12.0;
        fixture.classes[1].range = 6.0;
        fixture.classes[2] = fixture.classes[1];
        tweak(&mut fixture);
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        let mut ids = [0u32; 4];
        for (id, (class, x)) in ids.iter_mut().zip(enemies) {
            *id = world.spawn(2, *class, *x, 24.5, None).unwrap();
        }
        let found = world.condition(index, SPOTTED);
        let goal = world.unit(me).unwrap().goal;
        let Target::Unit { id, .. } = goal.target else {
            assert!(!found, "a find is attacked");
            return None;
        };
        assert!(found && !goal.player, "its own idea");
        ids[..enemies.len()].iter().position(|i| *i == id)
    }

    /// Mixed game 5105, tick 11,796: a fighter that had razed a building two tiles wide looked
    /// about its middle, a tile off the corner NeoEE's search is laid from, and took another
    /// target. A building keeps its corner through its death and its deletion; a
    /// person, whatever its class's size, the tile it stood on.
    #[test]
    fn a_deleted_building_keeps_its_corner() {
        let mut fixture = Fixture::sized(24);
        (fixture.classes[2].tile_size, fixture.classes[2].unit_class) = (2, 2);
        fixture.classes[1].tile_size = 2;
        let mut world = fixture.world(2);
        for (class, at, kept) in [(2, (24.0, 26.0), (23, 25)), (1, (28.0, 24.0), (28, 24))] {
            let id = world.spawn(1, class, at.0, at.1, None).unwrap();
            let index = world.index_of(id).unwrap();
            assert_eq!(world.region_tile(index), kept, "where it stands");
            world.remove_as(index, crate::units::Killed::Gone);
            world.delete_queued();
            assert!(world.units()[crate::map::index(index)].deleted, "its body gone");
            let tile = world.hot[crate::map::index(index)].tile;
            assert_eq!(tile, crate::contacts::END, "it is listed nowhere");
            assert_eq!(world.region_tile(index), kept, "and keeps its tile");
        }
    }

    /// A target that cannot move loses 500, so a mobile one farther off, out of range, is
    /// attacked before it; alone, it is attacked all the same.
    #[test]
    fn what_cannot_move_waits() {
        let fixed = |fixture: &mut Fixture| fixture.classes[2].maximum_velocity = 0.0;
        assert_eq!(attacked(fixed, &[(2, 28.5), (1, 35.5)]), Some(1), "the mobile one");
        assert_eq!(attacked(fixed, &[(2, 28.5)]), Some(0), "better than nothing");
    }

    /// Nearer than the minimum range, behind the reach, of no threat to anyone, or with a
    /// scanner that has no attack: nothing is found.
    #[test]
    fn some_enemies_are_never_found() {
        assert_eq!(attacked(|_| (), &[(1, 28.5)]), Some(0), "the plain case");
        assert_eq!(attacked(|f| f.classes[1].minimum_range = 4.0, &[(1, 28.5)]), None);
        assert_eq!(attacked(|_| (), &[(1, 38.5)]), None, "13 tiles off");
        assert_eq!(attacked(|f| f.classes[2].threat_value = 0, &[(2, 28.5)]), None);
        assert_eq!(attacked(|f| f.classes[1].attack = 0.0, &[(2, 28.5)]), None);
    }

    /// Hand to hand, the near cells' candidates are weighed from the nearest out, and the first
    /// in range scores the commitment, 50, at once: here the one half a tile off, though it
    /// entered the map first.
    #[test]
    fn hand_to_hand_takes_the_nearest() {
        let melee = |fixture: &mut Fixture| {
            fixture.classes[1].melee = true;
            fixture.classes[1].range = 2.0;
        };
        assert_eq!(attacked(melee, &[(2, 26.0), (2, 27.0)]), Some(0));
        assert_eq!(attacked(melee, &[(2, 27.0), (2, 26.0)]), Some(1));
    }

    /// A building is met in every region cell its footprint touches (`AddUnitToGridCells_006368f4`
    /// and `FUN_0063969a`'s near cells first): of two that score alike, the one whose corner lies
    /// beyond the cells about the scanner's but whose side reaches into them is found before the
    /// one wholly beyond, whichever way the tick's draw turns the lists.
    #[test]
    fn a_building_reaching_into_the_near_cells_is_met_first() {
        for draw in [0u8, 1] {
            let mut fixture = Fixture::sized(24);
            fixture.players = 3;
            fixture.classes[1].line_of_sight = 12.0;
            fixture.classes[1].range = 12.0;
            (fixture.classes[4].threat_value, fixture.classes[4].combat_type) = (1, Some(0));
            let mut world = fixture.world(4);
            world.tick_draw = draw;
            // The scanner's cell is 8 along x, so 7 to 9 are near; the corners lie in 6 and 10.
            let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
            let reaching = world.spawn(2, 4, 20.5, 30.5, None).unwrap();
            let beyond = world.spawn(2, 4, 31.5, 24.5, None).unwrap();
            let index = world.index_of(me).unwrap();
            let cells = |id: u32| world.footprint_cells(world.index_of(id).unwrap()).0;
            assert_eq!((cells(reaching), cells(beyond)), ((6, 7), (10, 10)));
            assert!(world.condition(index, SPOTTED), "a target found");
            let target = world.unit(me).unwrap().goal.target;
            assert!(matches!(target, Target::Unit { id, .. } if id == reaching), "draw {draw}");
        }
    }

    /// While the countdown runs the scan looks only under a move that may fight on its way,
    /// which then waits behind the attack; every look restarts the countdown.
    #[test]
    fn an_attack_move_looks_at_every_evaluation() {
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 12.0;
        fixture.classes[1].scan_milliseconds = 350;
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
        let enemy = world.spawn(2, 1, 28.5, 24.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        for engage in [false, true] {
            let facing = Facing::NONE.with_engage(engage);
            let target = Target::Location { x: 20, y: 24, point: Point::Centre, facing };
            let unit = world.unit_mut(index);
            unit.goal = Goal { target, player: true, attempts: 0 };
            unit.scan_milliseconds = 100;
            assert_eq!(world.condition(index, SPOTTED), engage, "with the byte clear only");
        }
        let unit = *world.unit(me).unwrap();
        assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == enemy));
        assert_eq!(unit.scan_milliseconds, 350, "restarted");
        let behind = world.goals_queued(&unit);
        assert!(matches!(behind.first().map(|g| g.target), Some(Target::Location { .. })));
    }

    /// The guarded objects (0x5a) are targets only for a building (`FUN_006319bc`; no computer
    /// plays here).
    #[test]
    fn guarded_objects_need_a_building() {
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(0x5b, crate::classes::Class::default());
        fixture.classes[0x5a] = fixture.classes[1];
        fixture.classes[2] = fixture.classes[1];
        fixture.classes[2].unit_class = 2;
        let mut world = fixture.world(3);
        let soldier = world.spawn(0, 1, 25.5, 24.5, None).unwrap();
        let tower = world.spawn(0, 2, 28.5, 24.5, None).unwrap();
        let guarded = world.spawn(1, 0x5a, 31.5, 24.5, None).unwrap();
        let unit = |id| *world.unit(id).unwrap();
        assert!(!world.special_targetable(&unit(soldier), &unit(guarded)), "a soldier");
        assert!(world.special_targetable(&unit(tower), &unit(guarded)), "a building");
        assert!(world.special_targetable(&unit(soldier), &unit(tower)), "any other object");
    }
}
