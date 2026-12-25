//! The wall manager's line search (`EECPWallManager::FindLine` 004985c9, its candidate pick
//! 004993da and the last resort `FindLineNearExistingWalls` 00499577; `notes/computer_players.md`
//! 3.3.1), read in the decompilation and the disassembly.
//!
//! For each step of the route between the row's shares of its length, a line square to the step
//! (`crate::computer::walls::square_line`), half the row's length each side, is listed as a
//! wall's tiles are (`ListTilesOnLine_0063580c`, `crate::wall_lines`). A line with a building
//! of anyone's within two rings of its tiles is passed over (`FUN_004978ee`), but for our own
//! wall pieces standing on the line itself. The rest is cut into runs: the tiles between two
//! blocked ones (off the map, a forest, or a water or cliff area), a run still open at the
//! line's end left out. Of the runs longer than four tiles, the shortest that keeps out of every
//! resource center's reach and crosses the route (`FUN_00497dc7`), with none of our gates
//! within 10 tiles of either end, and that holds five tiles in a row where a gate could stand
//! (`FUN_006036c7`, `World::gate_ground`) becomes a candidate, and the fallback list is let go.
//! With none, every run that crosses the route, has nothing on its tiles, is not listed yet and
//! has none of our walls or gates within 10 tiles of a tile is listed as a fallback (`+0x24`).
//! The search never empties the list it collects those things in, so once one run tried has had
//! something on it, no later run of the same search is listed.
//! The candidates are sorted (004974c6: by the distance from our building to each one's middle
//! when those differ by at least the row's length squared, else the shorter first) and the first
//! the player can pay for is laid (004993da).
//!
//! At the ninth failed attempt the fallbacks are sorted by their middles' distance to each of
//! our gates in turn, then to the base, the first affordable taken (00499577).
//!
//! The route is the planner's (`crate::computer::wall_route`): the query's sub-sector centres
//! joined by the Pather's bounded paths, our building's tile first. **[port]** The fallback list
//! keeps at most [`FALLBACK_MAX`] lines, the route [`ROUTE_MAX`] tiles. The linked
//! area a run stops at (`FindLinkedAreaContainingPoint` 00425cc3) is a forest
//! (`crate::forest_areas`), the only linked areas the port keeps **[likely: the only kind]**.

use super::walls::{GATES, Walls, square_line};
use super::{Computer, Computers};
use crate::scalar::X87;
use crate::wall_lines::{Line, line_tiles};
use crate::world::World;

/// The most candidates one search keeps: one a step, and the steps between two shares of a
/// route are at most a tenth of it and one more.
const CANDIDATES_MAX: usize = ROUTE_MAX / 8;
/// The most fallback lines a manager keeps **[port]**: the original's list grows unbounded,
/// until a line is laid.
pub const FALLBACK_MAX: usize = 2048;
/// The longest joined route the port keeps **[port]**: the Pather's paths between the points.
pub const ROUTE_MAX: usize = 4096;
/// The most runs a line holds: a line of 41 tiles alternates at most 20 times.
const RUNS_MAX: usize = 32;
/// The shortest run so far before any (`0x186a0`).
const NO_RUN: u32 = 100_000;
/// Gates and walls nearer than 10 tiles keep a line away: `HasOwnWallNear` (004655a4) compares
/// its 100.0 (`DAT_00825238`) as a squared distance, `HasOwnGateWithin` (00465468) squares its
/// 10.0 (`DAT_00825ad0`).
const NEAR_SQUARED: f32 = 100.0;
/// A gate's tiles (`FUN_006036c7`).
const GATE_TILES: usize = crate::chains::GATE_PARTS;
const _: () = assert!(GATE_TILES == 5 && RUNS_MAX * 2 > 41 && CANDIDATES_MAX > ROUTE_MAX / 20);

/// A line's two ends.
pub type Ends = [(i32, i32); 2];
/// A line's tiles and its runs, as places in them, first and last.
type Cut<'a> = (&'a [(i32, i32)], &'a [(usize, usize)]);

impl Computers<'_> {
    /// `FindLine` (004985c9) on the route from `ours` (our building's tile) to `theirs` by the
    /// attempt's row: the line to lay, if any; `walls`' fallback list is kept as it goes.
    pub(super) fn find_line(
        &self,
        world: &World<'_>,
        (player, wall): (u8, u16),
        (ours, route): ((i32, i32), &[(i32, i32)]),
        (row, walls): ((f32, f32, u32), &mut Walls),
    ) -> Option<Ends> {
        let count = route.len();
        let (low, high, length) = row;
        let points = u32::try_from(count).expect("a short route");
        let (first, last) = (share_step(points, low), share_step(points, high));
        let half = i32::try_from(length / 2).expect("a short line");
        #[allow(clippy::large_stack_arrays, reason = "a wall line's tiles, once a search")]
        let mut line = Line::EMPTY;
        let mut candidates = [[(0i32, 0i32); 2]; CANDIDATES_MAX];
        let mut found = 0usize;
        let mut met = false;
        let mut step = u32::try_from(first.max(0)).expect("non-negative");
        let last = u32::try_from(last.max(0)).expect("non-negative");
        while step < last {
            let at = crate::map::index(step);
            step += 1;
            // **[port]** The original reads past the route when the last share rounds to its
            // count; the port stops.
            if at + 1 >= count {
                break;
            }
            let [c, d] = square_line(route[at], route[at + 1], half);
            line_tiles(c, d, &mut line);
            if crowded(world, player, line.tiles()) {
                continue;
            }
            let mut runs = [(0usize, 0usize); RUNS_MAX];
            let run_count = runs_of(world, line.tiles(), &mut runs);
            let runs = &runs[..run_count];
            if let Some(ends) = self.gated_run(world, player, (line.tiles(), runs), route) {
                crate::room::push("lines for a wall", &mut candidates, &mut found, ends);
                walls.let_fallbacks_go();
            } else {
                let lists = (&mut *walls, &mut met);
                self.list_fallbacks(world, player, (line.tiles(), runs), route, lists);
            }
        }
        assert!(found <= CANDIDATES_MAX, "a bounded list");
        assert!(usize::from(walls.fallback_count) <= FALLBACK_MAX, "a bounded list");
        if found == 0 {
            return None;
        }
        let squared = length * length;
        sort_candidates(&mut candidates[..found], ours, squared);
        self.first_affordable(world, (player, wall), &candidates[..found])
    }

    /// The shortest run of more than four tiles that keeps out of the centers and crosses the
    /// route, with none of our gates within 10 tiles of an end, and five tiles in a row where a
    /// gate could stand, tried from each tile but the last four's first.
    fn gated_run(
        &self,
        world: &World<'_>,
        player: u8,
        (tiles, runs): Cut<'_>,
        route: &[(i32, i32)],
    ) -> Option<Ends> {
        let gate = gate_class(world, player);
        let mut best = None;
        let mut best_length = NO_RUN;
        for (at, &(start, end)) in runs.iter().enumerate() {
            let span = u32::try_from(end - start).expect("a short run");
            let length = span + 1;
            if length <= 4 || length >= best_length {
                continue;
            }
            let ends = [tiles[start], tiles[end]];
            if !self.keeps_out(world, player, ends, route, true) {
                continue;
            }
            if ends.iter().any(|t| own_within(world, (player, gate), *t)) {
                continue;
            }
            // The windows from `start + w` for `w` below `span - 4`: a run of five has none.
            for w in 0..crate::map::index(span.saturating_sub(4)) {
                let mut window = [(0i32, 0i32); GATE_TILES];
                window.copy_from_slice(&tiles[start + w..start + w + GATE_TILES]);
                if world.gate_ground(&window) {
                    best = Some(at);
                    best_length = length;
                    break;
                }
            }
        }
        assert!(runs.iter().all(|(s, e)| s <= e), "runs run forward");
        assert!(best.is_none() || best_length < NO_RUN, "a run found is shorter");
        best.map(|at| [tiles[runs[at].0], tiles[runs[at].1]])
    }

    /// Each run that crosses the route, has nothing listed on its tiles, is not listed yet, and
    /// has none of our walls or gates within 10 tiles of a tile, listed as a fallback.
    /// `CollectUnitsOnTiles` (0063646b) adds each run's units, whether it crosses or not, to one
    /// list that `FindLine` makes at its start (`ebp-0xe8`) and never empties, and the test at
    /// 00498fa1 asks whether that list is empty: `met` says a run of this search had something on
    /// it, and none is listed from then on. **[sure, `cargo oracle hunt` seed 30005: NeoEE's
    /// player 4 never lists the clear run (47, 59) to (47, 71)]**
    fn list_fallbacks(
        &self,
        world: &World<'_>,
        player: u8,
        (tiles, runs): Cut<'_>,
        route: &[(i32, i32)],
        (walls, met): (&mut Walls, &mut bool),
    ) {
        let (gate, wall) = (gate_class(world, player), wall_class(world, player));
        #[allow(clippy::large_stack_arrays, reason = "a wall line's tiles, once a search")]
        let mut run = Line::EMPTY;
        for &(start, end) in runs {
            let ends = [tiles[start], tiles[end]];
            line_tiles(ends[0], ends[1], &mut run);
            *met = *met || run.tiles().iter().any(|t| listed_any(world, *t));
            if !self.keeps_out(world, player, ends, route, false) || *met {
                continue;
            }
            let packed = packed_ends(ends);
            let listed = usize::from(walls.fallback_count);
            if walls.fallback[..listed].contains(&packed) {
                continue;
            }
            let near = |t: &(i32, i32)| {
                own_within(world, (player, wall), *t) || own_within(world, (player, gate), *t)
            };
            if run.tiles().iter().any(near) {
                continue;
            }
            let at = crate::room::place("other lines for a wall", listed, FALLBACK_MAX);
            walls.fallback[at] = packed;
            walls.fallback_count += 1;
        }
        assert!(usize::from(walls.fallback_count) <= FALLBACK_MAX, "a bounded list");
        assert!(runs.len() <= RUNS_MAX, "a bounded list");
    }

    /// `FUN_00497dc7`: the line between `ends`; with `centers`, every tile farther than
    /// `round((attr14 × 0.75)²)` (squared, whole tiles) from every resource center's point;
    /// then some tile on the route.
    fn keeps_out(
        &self,
        world: &World<'_>,
        player: u8,
        ends: Ends,
        route: &[(i32, i32)],
        centers: bool,
    ) -> bool {
        #[allow(clippy::large_stack_arrays, reason = "a wall line's tiles, once a test")]
        let mut line = Line::EMPTY;
        line_tiles(ends[0], ends[1], &mut line);
        if centers {
            #[allow(clippy::cast_precision_loss, reason = "a drop-off distance")]
            let keep_out = self.drop_distance() as f32 * 0.75;
            let keep_out = i64::from(crate::scalar::round_ties_even(keep_out * keep_out));
            let list = &world.centers[usize::from(player)];
            for &(x, y) in line.tiles() {
                for center in list.list() {
                    let (cx, cy) = super::centers::centre(world, center);
                    let (dx, dy) = (i64::from(cx) - i64::from(x), i64::from(cy) - i64::from(y));
                    if keep_out >= dx * dx + dy * dy {
                        return false;
                    }
                }
            }
        }
        let crosses = line.tiles().iter().any(|t| route.contains(t));
        assert!(line.count >= 1, "a line has a tile");
        assert!(!route.is_empty(), "a route has its ends");
        crosses
    }

    /// `FUN_004993da` after its sort: the first of `lines` whose pieces, one a tile of
    /// `ListTilesOnLine`, the player can pay for (`CanBuildTech(tech, 0x20, count)`).
    fn first_affordable(
        &self,
        world: &World<'_>,
        (player, wall): (u8, u16),
        lines: &[Ends],
    ) -> Option<Ends> {
        #[allow(clippy::large_stack_arrays, reason = "a wall line's tiles, once a pick")]
        let mut line = Line::EMPTY;
        for ends in lines {
            line_tiles(ends[0], ends[1], &mut line);
            if self.affordable(world, player, wall, crate::map::index(line.count)) {
                assert!(line.count >= 1, "a piece at least");
                return Some(*ends);
            }
        }
        assert!(lines.len() <= CANDIDATES_MAX.max(FALLBACK_MAX), "a bounded list");
        None
    }

    /// `FindLineNearExistingWalls` (00499577): the fallbacks sorted by their middles' distance
    /// to each of our gates of the epoch's class in turn, in our list's order (one copy, sorted
    /// again for each), the first affordable after each sort; with none, a fresh copy sorted by
    /// the distance to the base, and its first affordable.
    pub(super) fn line_near_walls(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (walls, wall): (&Walls, u16),
    ) -> Option<Ends> {
        let player = computer.player;
        let count = usize::from(walls.fallback_count);
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut lines = [[(0i32, 0i32); 2]; FALLBACK_MAX];
        let fresh = |lines: &mut [Ends; FALLBACK_MAX]| {
            for (line, packed) in lines.iter_mut().zip(&walls.fallback[..count]) {
                *line = unpacked_ends(*packed);
            }
        };
        fresh(&mut lines);
        let gate = gate_class(world, player);
        // `CountPlayerObjectsOfClass` (006363cd): the player's list from its head, the dead
        // whose bodies remain included.
        let gates = world.listed_classes(player).filter(|(class, _)| *class == gate);
        for (_, unit) in gates {
            let (x, y) = world.anchor(unit);
            let point = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on it"));
            sort_by_middle(&mut lines[..count], point);
            if let Some(found) = self.first_affordable(world, (player, wall), &lines[..count]) {
                return Some(found);
            }
        }
        fresh(&mut lines);
        // Round an unset base nothing is sorted or taken (00499577's -10000 test).
        if !world.base_set(player) {
            return None;
        }
        let base = (
            i32::try_from(computer.base.0).expect("on the map"),
            i32::try_from(computer.base.1).expect("on the map"),
        );
        sort_by_middle(&mut lines[..count], base);
        assert!(count <= FALLBACK_MAX, "a bounded list");
        self.first_affordable(world, (player, wall), &lines[..count])
    }
}

/// The step `share` of the way along a route of `points` points: `fild` of the count, `fmul` by
/// the share, stored to a float and only then rounded to a whole number, for the first step of a
/// row (004988e2..004988f8) as for its last (00498921..00498937). The store matters at a half:
/// 0.45 of 30 is just under 13.5 on the stack and 13.5 once stored, so it rounds to 14.
fn share_step(points: u32, share: f32) -> i32 {
    assert!((0.0..1.0).contains(&share), "a share of the route");
    let step = X87::load((X87::load_double(f64::from(points)) * share).store()).round();
    assert!(i64::from(step) <= i64::from(points), "a step of the route, or one past it");
    step
}

/// The runs of `tiles`: from the first open tile after a blocked one to the last open before the
/// next blocked one; a run still open at the end is left out.
fn runs_of(
    world: &World<'_>,
    tiles: &[(i32, i32)],
    runs: &mut [(usize, usize); RUNS_MAX],
) -> usize {
    let (mut open, mut seen, mut start, mut count) = (false, false, 0usize, 0usize);
    for (at, tile) in tiles.iter().enumerate() {
        if blocked(world, *tile) {
            if open && count < RUNS_MAX {
                runs[count] = (start, at - 1);
                count += 1;
            }
            open = false;
            seen = true;
        } else if seen && !open {
            open = true;
            start = at;
        }
    }
    assert!(count <= RUNS_MAX, "a bounded list");
    assert!(runs[..count].iter().all(|(s, e)| s <= e), "runs run forward");
    count
}

/// Whether a run stops at `tile`: off the map (`FUN_004039ac`), in a forest
/// (`FindLinkedAreaContainingPoint` 00425cc3), or in a water or cliff area (the area record's
/// kind `+0xd8`, 2 or 3).
fn blocked(world: &World<'_>, tile: (i32, i32)) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return true };
    if world.map().tile(x, y).is_none() {
        return true;
    }
    let area = world.record_at(tile);
    let kind = world.continents.area(area).map_or(0, |a| a.kind);
    let shut = kind == crate::continents::WATER || kind == crate::continents::CLIFF;
    assert!(area == 0 || world.continents.area(area).is_some(), "a known area");
    shut || world.forest_at((x, y)).is_some()
}

/// `FUN_004978ee`: whether a building of anyone's is listed within two rings of a tile of
/// `tiles`, but for our own wall pieces (no gate) standing on a tile of the line itself.
fn crowded(world: &World<'_>, player: u8, tiles: &[(i32, i32)]) -> bool {
    assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    let side = i32::try_from(world.map().side()).expect("a map's side");
    for &(x, y) in tiles {
        for (dx, dy) in (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))) {
            let (tx, ty) = (x + dx, y + dy);
            if !(0..side).contains(&tx) || !(0..side).contains(&ty) {
                continue;
            }
            let mut listed = crate::lookup::tile_units();
            let on = world.listed_on((tx.unsigned_abs(), ty.unsigned_abs()), &mut listed);
            let crowds = |unit: &crate::units::Unit| {
                let class = world.class_of(unit);
                let (ux, uy) = world.anchor(unit);
                let point = (i32::try_from(ux).unwrap_or(-1), i32::try_from(uy).unwrap_or(-1));
                let ours = unit.owner == player
                    && world.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class)
                    && class.unit_class != crate::behavior::gates::GATE_CLASS
                    && tiles.contains(&point);
                crate::units::is_building(class) && !ours
            };
            // None is asked its hit points: one replaced this tick is on its tiles still.
            let found =
                listed[..on].iter().any(|at| crowds(&world.units()[crate::map::index(*at)]))
                    || world
                        .replaced_on((tx.unsigned_abs(), ty.unsigned_abs()))
                        .any(|old| crowds(&old));
            if found {
                return true;
            }
        }
    }
    assert!(side > 0, "a map");
    false
}

/// Whether anything is listed on `tile` (`CollectUnitsOnTiles` 0063646b), one replaced this tick
/// too, dead but not yet deleted.
fn listed_any(world: &World<'_>, tile: (i32, i32)) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
    if x >= world.map().side() || y >= world.map().side() {
        return false;
    }
    let mut listed = crate::lookup::tile_units();
    world.listed_on((x, y), &mut listed) > 0
        || world.apart_on((x, y)) > 0
        || world.replaced_on((x, y)).next().is_some()
}

/// Whether one of `player`'s units of `class` stands within 10 tiles of `tile`.
fn own_within(world: &World<'_>, (player, class): (u8, u16), tile: (i32, i32)) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
    super::spots::any_within(world, (player, class), (x, y), NEAR_SQUARED)
}

fn gate_class(world: &World<'_>, player: u8) -> u16 {
    let epoch = usize::from(world.player(player).map_or(0, |p| p.epoch));
    GATES[epoch.min(GATES.len() - 1)]
}

fn wall_class(world: &World<'_>, player: u8) -> u16 {
    let epoch = usize::from(world.player(player).map_or(0, |p| p.epoch));
    super::walls::WALLS[epoch.min(super::walls::WALLS.len() - 1)]
}

/// The tile in the middle of the line between `ends` (`ListTilesOnLine`, the element at half
/// the count) and the count.
fn middle(ends: Ends) -> ((i32, i32), usize) {
    #[allow(clippy::large_stack_arrays, reason = "a wall line's tiles")]
    let mut line = Line::EMPTY;
    line_tiles(ends[0], ends[1], &mut line);
    let count = crate::map::index(line.count);
    assert!(count >= 1, "a line has a tile");
    (line.tiles[count / 2], count)
}

fn squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    dx * dx + dy * dy
}

/// `FUN_004993da`'s sort (0049abf9 with the comparator 004974c6): with the distances from our
/// building to the two middles apart by at least the row's length squared (both as floats), the
/// nearer middle first; else the shorter line first. That is no strict order: of three lines
/// each near the next, the first and the last can be far enough apart to go by distance, so each
/// comes before another in a ring. The library sorts them without checking, and so does this.
fn sort_candidates(lines: &mut [Ends], building: (i32, i32), length_squared: u32) {
    assert!(lines.len() <= CANDIDATES_MAX, "the lines fit the sort's keys");
    let mut keyed = [([(0i32, 0i32); 2], 0i64, 0usize); CANDIDATES_MAX];
    for (slot, ends) in keyed.iter_mut().zip(lines.iter()) {
        let (point, count) = middle(*ends);
        *slot = (*ends, squared(point, building), count);
    }
    let count = lines.len();
    #[allow(clippy::cast_precision_loss, reason = "small integers, as the original's fild")]
    let less = |a: &(Ends, i64, usize), b: &(Ends, i64, usize)| {
        if length_squared as f32 <= (b.1 - a.1).abs() as f32 { a.1 < b.1 } else { a.2 < b.2 }
    };
    crate::stl_sort::sort_any_order(&mut keyed[..count], &less);
    for (ends, key) in lines.iter_mut().zip(&keyed[..count]) {
        *ends = key.0;
    }
    assert!(count <= CANDIDATES_MAX, "a bounded list");
}

/// The fallbacks sorted by the squared distance from `point` to each one's middle, nearer first
/// (`FUN_0049acc2` with the comparator 004976b8).
fn sort_by_middle(lines: &mut [Ends], point: (i32, i32)) {
    assert!(lines.len() <= FALLBACK_MAX, "the lines fit the sort's keys");
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    let mut keyed = [([(0i32, 0i32); 2], 0i64); FALLBACK_MAX];
    for (slot, ends) in keyed.iter_mut().zip(lines.iter()) {
        *slot = (*ends, squared(middle(*ends).0, point));
    }
    let count = lines.len();
    crate::stl_sort::sort(&mut keyed[..count], &|a, b| a.1 < b.1);
    for (ends, key) in lines.iter_mut().zip(&keyed[..count]) {
        *ends = key.0;
    }
    assert!(count <= FALLBACK_MAX, "a bounded list");
}

/// Ends on the map as the manager keeps them.
pub fn packed_ends(ends: Ends) -> [(u16, u16); 2] {
    let tile = |(x, y): (i32, i32)| {
        (u16::try_from(x).expect("a run's end is on the map"), u16::try_from(y).expect("on it"))
    };
    let packed = [tile(ends[0]), tile(ends[1])];
    assert!(unpacked_ends(packed) == ends, "the same ends back");
    packed
}

pub fn unpacked_ends(packed: [(u16, u16); 2]) -> Ends {
    let tile = |(x, y): (u16, u16)| (i32::from(x), i32::from(y));
    let ends = [tile(packed[0]), tile(packed[1])];
    assert!(ends[0].0 >= 0 && ends[1].1 >= 0, "on the map");
    ends
}

#[cfg(test)]
mod tests {
    use super::{Ends, share_step, sort_candidates};

    /// Both ends of a row are stored to a float before they are rounded, which decides the
    /// shares that fall on a half: on a route of 30 points the rows from 0.45 and from 0.15
    /// start at 14 and at 4 (13 and 5 unstored). NeoEE's player 4 tries the lines of steps 14
    /// and 15 alone in the live game Drop1, and lays no wall at tick 4,347.
    #[test]
    fn a_row_s_steps_are_rounded_from_floats() {
        assert_eq!((share_step(30, 0.45), share_step(30, 0.55)), (14, 16), "the middle rows");
        assert_eq!((share_step(30, 0.15), share_step(30, 0.25)), (4, 8), "the near rows");
        assert_eq!((share_step(30, 0.3), share_step(30, 0.4)), (9, 12), "no half here");
        assert_eq!(share_step(0, 0.45), 0, "an empty route has no step");
    }

    /// The tiles a computer player builds on are asked what their lists hold, never its hit
    /// points: a building replaced this tick crowds a wall's line (004978ee), stands in its run
    /// (0063646b) and takes a center's tile (0048844c), until the tick's deletions.
    #[test]
    fn a_building_replaced_this_tick_is_in_the_way() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[4];
        let mut world = fixture.world(3);
        let old = world.spawn(2, 4, 20.5, 22.5, None).unwrap();
        let asked = |world: &crate::world::World<'_>, tile: (i32, i32)| {
            let free = crate::computer::centers::tile_free(world, tile);
            (super::crowded(world, 1, &[tile]), super::listed_any(world, tile), free)
        };
        assert_eq!(asked(&world, (20, 22)), (true, true, false), "it stands there");
        world.added.ticking = true;
        world.convert_units(2, 4, 5);
        assert!(world.index_of(old).is_none(), "rebuilt under a new id");
        assert_eq!(asked(&world, (20, 22)), (true, true, false), "the old one, dead");
        assert_eq!(asked(&world, (10, 10)), (false, false, true), "nothing there");
        world.flush_additions();
        assert_eq!(asked(&world, (20, 22)), (true, true, false), "the new one");
    }

    /// One list collects the units on every run of a search (`FindLine` 004985c9, 0063646b), so
    /// a run after one with a unit on it is not listed, clear as it is, even when that one does
    /// not cross the route; a run before it is, and a new search starts with nothing met.
    #[test]
    fn a_run_after_one_with_a_unit_is_not_listed() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.spawn(2, 2, 20.5, 22.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut tiles = [(0i32, 0i32); 31];
        for (y, tile) in (10i32..).zip(&mut tiles) {
            *tile = (20, y);
        }
        // The runs cover y 12 to 16, 20 to 24 (the unit's, off the route) and 28 to 32.
        let (runs, route) = ([(2, 6), (10, 14), (18, 22)], [(20, 14), (20, 30)]);
        let (first, last) = ([(20u16, 12u16), (20, 16)], [(20u16, 28u16), (20, 32)]);
        let mut walls = super::Walls::default();
        let mut met = false;
        let lists = (&mut walls, &mut met);
        computers.list_fallbacks(&world, 1, (&tiles, &runs), &route, lists);
        assert_eq!((walls.fallback_count, walls.fallback[0]), (1, first), "the one before");
        assert!(met, "the unit was met");
        let lists = (&mut walls, &mut false);
        computers.list_fallbacks(&world, 1, (&tiles, &runs[2..]), &route, lists);
        assert_eq!((walls.fallback_count, walls.fallback[1]), (2, last), "a new search");
    }

    /// Lines whose order goes round in a ring are sorted by the library's steps without a claim
    /// that the result is sorted (004974c6 in 0049abf9). The 27 lines stand `x` tiles from the
    /// building, each `tiles` long, so placed that the partitions split off a line or two each
    /// until the sort's budget is spent and the last 17, each a tile from the next, are heap
    /// sorted; the heap sort used to panic there. The order expected comes from working the
    /// library's steps apart from this code.
    #[test]
    fn lines_before_each_other_in_a_ring_are_sorted() {
        let columns: [(i32, i32); 27] = [
            (100, 6),
            (212, 9),
            (120, 5),
            (214, 7),
            (140, 5),
            (210, 8),
            (160, 8),
            (216, 8),
            (180, 10),
            (208, 8),
            (215, 6),
            (213, 5),
            (211, 8),
            (110, 5),
            (130, 8),
            (150, 8),
            (170, 9),
            (190, 5),
            (209, 10),
            (206, 8),
            (207, 7),
            (204, 10),
            (205, 6),
            (202, 9),
            (203, 5),
            (200, 7),
            (201, 5),
        ];
        let mut lines: [Ends; 27] = columns.map(|(x, tiles)| {
            let top = 10 - tiles / 2;
            [(x, top), (x, top + tiles - 1)]
        });
        sort_candidates(&mut lines, (0, 10), 900);
        let expected: [i32; 27] = [
            100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 201, 200, 203, 202, 205, 207, 208,
            206, 204, 210, 209, 213, 211, 214, 212, 215, 216,
        ];
        assert_eq!(lines.map(|ends| ends[0].0), expected, "the library's order");
        assert!(lines.iter().all(|ends| ends[0].0 == ends[1].0), "the same lines");
    }
}
