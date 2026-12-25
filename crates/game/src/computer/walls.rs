//! The wall manager (`EECPWallManager`, `Update` 00499e20; `notes/computer_players.md` 3.3.1),
//! read in the decompilation.
//!
//! The manager keeps pairs of one of the player's town buildings and a hostile player. A pair is
//! made for the base's Capitol or Town Center on the first think (`PickResourceCenters` calls
//! `AIOnBuildingSiteFinished` 00498017 on it), and again for the building after each wall line
//! (`FUN_00497b0a`): one pair per player we are at war with who has a unit.
//!
//! From epoch 2, each think: with the Build toggle on, no pieces of the last line still to build
//! and its timer come, it waits 300 s with no pairs; otherwise it re-arms 30 s and, unless a wall
//! or gate stands at the last gate's tile whose sub-sector is neither a wall's nor a gate's (then
//! 10 s, and no plan), takes the last pair (so the nearest hostile player first) and plans
//! a route from the hostile player's Capitol (else its first unit) to our building (`Replan`
//! 004982ac). At the next think, with a route that passes its water test (else the pair is
//! dropped) and no citizen to build, the pair goes back and the timer is 5 s;
//! otherwise a line is looked for across the route (`FUN_004985c9`, `crate::computer::wall_plans`)
//! by the attempt's row: between 45 and 55% of the way from our building (30 to 40, then 15 to
//! 25, for later attempts) a run of a wall square to the route, half as long each side as the
//! row's 20, 30 or 40 tiles, between forests, water or cliffs. Found, it is laid as a player's
//! wall order (`EEMBuildWall`, `crate::wall_orders`) by one builder per ten tiles of its length,
//! the free citizens nearest its start (`BuildWallLine` 00497c3f), and the building re-paired;
//! not found, the attempt counts up and the pair goes back, and at the ninth the count starts
//! again and the fallback lines are tried (`FUN_00499577`), the pair dropped when none is laid.
//! The pieces the line's order made are listed; as each is finished it is taken off
//! (`AIOnBuildingSiteFinished` 00498017, [`World::wall_site_finished`]), and the one that empties
//! the list has a gate built at once over five pieces nearest the line's middle (`EEMBuildGate`,
//! `crate::chains`). A Town Center or Capitol finished is paired. A wall piece of the line lost
//! lets the list go (no gate), and a building lost leaves its pairs (`FUN_00499c79`,
//! [`World::wall_unit_lost`]).
//! Its own draws: none; the wall order draws its acknowledgement, and each builder's Idle entry
//! and each piece made draw as they do for a person's.
//!
//! The route is the wall planner's (`crate::computer::wall_route`): its query runs at `Replan`,
//! the pair is dropped when the route's end fails the water test (`FUN_004992da`), and `FindLine`
//! joins its points with the Pather's bounded paths. A wall piece lost off the line is asked
//! for again on its tile, at the back of its queue.

use super::wall_plans::FALLBACK_MAX;
use super::{Computer, Computers};
use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};

/// Pairs one player keeps: one a Capitol, Town Center or gate and hostile player, so 136 of them
/// against everyone **[port: the original's list grows unbounded]**. Nine were seen.
pub const PAIRS_MAX: usize = 2048;
/// The pairs and the fallbacks the fixed words hold; the further ones follow them
/// ([`Walls::further`]), so a short list saves and hashes as it did when these were the limits.
pub(crate) const PAIRS_HEAD: usize = 128;
const FALLBACK_HEAD: usize = 32;
/// The pieces of a line still to build one manager keeps (`+0x18`): a line's tiles at most.
pub const PIECES_MAX: usize = LINE_MAX;
/// The route's points one manager keeps (the request's `+0x08`, the centres of the planner's
/// route) **[port: the original's list grows unbounded]**.
pub const ROUTE_POINTS_MAX: usize = 256;
/// Words one player's wall manager saves as, before its further pairs and fallbacks.
pub const WALL_WORDS: usize =
    8 + 2 * PAIRS_HEAD + PIECES_MAX + 2 * FALLBACK_HEAD + 1 + ROUTE_POINTS_MAX;
/// Where the pairs start in the words, the piece list, and the fallbacks.
pub(crate) const PAIRS_AT: usize = 7;
const PIECES_AT: usize = PAIRS_AT + 2 * PAIRS_HEAD;
const FALLBACK_AT: usize = PIECES_AT + PIECES_MAX + 1;
const ROUTE_AT: usize = FALLBACK_AT + 2 * FALLBACK_HEAD + 1;
/// Timers (`Update`): idle with no pairs, the replan, holding at a standing gate, no builder.
const IDLE_MS: u32 = 300_000;
const REPLAN_MS: u32 = 30_000;
const HOLD_MS: u32 = 10_000;
const NO_BUILDER_MS: u32 = 5_000;
/// The rows the attempts walk (`DAT_008cf6d8`, stride 12): the share of the route from our
/// building where lines are tried, from and to, and the line's length; the default order.
pub(super) const ROWS: [(f32, f32, u32); ATTEMPTS] = [
    (0.45, 0.55, 20),
    (0.45, 0.55, 30),
    (0.45, 0.55, 40),
    (0.3, 0.4, 20),
    (0.3, 0.4, 30),
    (0.3, 0.4, 40),
    (0.15, 0.25, 20),
    (0.15, 0.25, 30),
    (0.15, 0.25, 40),
];
/// The rows when the map is waterless (`+0x181730 & 2`) or more than two computer players play
/// (`FUN_0040dd91` on `gGameState+0x08`, the list `CollectComputerPlayers_0042f30a` fills): the
/// first and last thirds swapped, so lines are tried nearest our building first.
pub(super) const SWAPPED_ROWS: [(f32, f32, u32); ATTEMPTS] = [
    (0.15, 0.25, 20),
    (0.15, 0.25, 30),
    (0.15, 0.25, 40),
    ROWS[3],
    ROWS[4],
    ROWS[5],
    (0.45, 0.55, 20),
    (0.45, 0.55, 30),
    (0.45, 0.55, 40),
];
/// Attempts before the count starts again (`+0x80 == 9`).
const ATTEMPTS: usize = 9;
/// The longest line, in tiles: twice the half of 40, and the middle.
const LINE_MAX: usize = 41;
/// Builders per tile of a line's length (`DAT_00827810`).
const BUILDERS_PER_TILE: f32 = 0.1;
/// The most builders a line takes: one from corner to corner of the largest map is 725 tiles
/// long, 73. The longest the manager lays, 40 tiles each way, takes six.
const BUILDERS_MAX: usize = 80;
/// The tech `BuildWallLine` sends for a class the game lacks.
const NO_TECH: i32 = 100_000;
/// The epoch walls start in (`+0x4e4 < 2` skips the update).
const FIRST_EPOCH: u8 = 2;
/// The wall and gate classes by epoch (`FUN_0046d3c7`, `FUN_0046d23b`).
pub(super) const WALLS: [u16; 14] =
    [0, 0, 467, 468, 468, 469, 469, 470, 470, 471, 471, 471, 472, 472];
pub(super) const GATES: [u16; 14] =
    [46, 46, 473, 454, 454, 444, 444, 443, 443, 442, 442, 442, 294, 294];
const _: () = assert!(ROWS[0].2 < ROWS[2].2 && ROWS[ATTEMPTS - 1].2 + 1 == 41 && LINE_MAX == 41);
const _: () = assert!(WALL_WORDS == 626 && ROUTE_AT + ROUTE_POINTS_MAX == WALL_WORDS);
const _: () = assert!(PIECES_MAX < 256, "a count in a byte");
const _: () = assert!(PAIRS_MAX < 1 << 15, "a count in the fifteen bits a save has for it");
const _: () = assert!(FALLBACK_MAX < 1 << 16, "a count in a half word");
const _: () = assert!(PAIRS_HEAD < PAIRS_MAX && FALLBACK_HEAD < FALLBACK_MAX);
const _: () = assert!(BUILDERS_MAX <= crate::group_move::MEMBERS_MAX, "a selection's members");

/// A building of ours paired with a hostile player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pair {
    pub building: u32,
    pub enemy: u8,
}

/// One player's wall manager.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Walls {
    /// The timer (`+0x78`).
    pub next_ms: u32,
    /// The attempt (`+0x80`), 0 to 8.
    pub attempt: u8,
    /// A route is planned for the next think (`+0x85`): our building and the hostile unit.
    pub planned: Option<(u32, u32)>,
    /// The line laid and not yet gated (`+0x60`, `+0x68`). The original has no other mark for
    /// none: the constructor (00497804) and each gate step (00498017) leave both ends at (0, 0).
    pub line: [(u16, u16); 2],
    /// The last gate's tile (`+0x44`), (0, 0) before the first.
    pub gate: (u16, u16),
    pub count: u16,
    pub pairs: [Pair; PAIRS_MAX],
    /// The last line's pieces still to build (`+0x18`), by id: each foundation the line's wall
    /// order made (`FUN_00499c34` while `+0x84` is set), taken off as it is finished
    /// (`AIOnBuildingSiteFinished` 00498017), all let go when a wall piece on the line dies
    /// (`FUN_00499c79`).
    pub pieces: [u32; PIECES_MAX],
    pub piece_count: u8,
    /// The fallback lines (`+0x24`): runs across the route no gate could close, kept for the
    /// last resort (`FUN_00499577`, `crate::computer::wall_plans`).
    pub fallback: [[(u16, u16); 2]; FALLBACK_MAX],
    pub fallback_count: u16,
    /// The planned route's points (the request's list, `+0x54` → `+0x08`): the centres of the
    /// sub-sectors the planner's query found, the hostile end first
    /// (`crate::computer::wall_route`).
    pub route: [(u16, u16); ROUTE_POINTS_MAX],
    pub route_count: u16,
}

/// What it holds, without the room left.
impl core::fmt::Debug for Walls {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(usize::from(self.count) <= PAIRS_MAX, "a bounded list");
        assert!(usize::from(self.route_count) <= ROUTE_POINTS_MAX, "a bounded list");
        f.debug_struct("Walls")
            .field("next_ms", &self.next_ms)
            .field("attempt", &self.attempt)
            .field("planned", &self.planned)
            .field("line", &self.line)
            .field("gate", &self.gate)
            .field("pairs", &&self.pairs[..usize::from(self.count)])
            .field("pieces", &&self.pieces[..usize::from(self.piece_count)])
            .field("fallback", &&self.fallback[..usize::from(self.fallback_count)])
            .field("route", &&self.route[..usize::from(self.route_count)])
            .finish()
    }
}

impl Default for Walls {
    fn default() -> Walls {
        Walls {
            next_ms: 0,
            attempt: 0,
            planned: None,
            line: [(0, 0); 2],
            gate: (0, 0),
            count: 0,
            pairs: [Pair::default(); PAIRS_MAX],
            pieces: [0; PIECES_MAX],
            piece_count: 0,
            fallback: [[(0, 0); 2]; FALLBACK_MAX],
            fallback_count: 0,
            route: [(0, 0); ROUTE_POINTS_MAX],
            route_count: 0,
        }
    }
}

fn packed((x, y): (u16, u16)) -> u32 {
    let word = u32::from(x) | u32::from(y) << 16;
    assert_eq!(word & 0xffff, u32::from(x), "x in the low half");
    assert_eq!(word >> 16, u32::from(y), "y in the high half");
    word
}

fn unpacked(word: u32) -> (u16, u16) {
    let tile = (
        u16::try_from(word & 0xffff).expect("masked"),
        u16::try_from(word >> 16).expect("shifted"),
    );
    assert_eq!(packed(tile), word, "the same word back");
    assert!(u32::from(tile.0) <= 0xffff, "a half word");
    tile
}

impl Walls {
    /// Its fields as words, in the order the save and the checksum take them: the fixed ones,
    /// which [`Walls::further`] follows.
    pub fn words(&self) -> [u32; WALL_WORDS] {
        let mut words = [0u32; WALL_WORDS];
        let flags = u32::from(self.planned.is_some());
        words[0] = self.next_ms;
        // The count's low byte, and its high bits over the flag.
        let [low, high] = self.count.to_le_bytes();
        words[1] = u32::from(self.attempt)
            | u32::from(low) << 8
            | flags << 16
            | u32::from(high) << 17
            | u32::from(self.piece_count) << 24;
        let (building, unit) = self.planned.unwrap_or((0, 0));
        let [a, b] = self.line;
        words[2..PAIRS_AT].copy_from_slice(&[
            building,
            unit,
            packed(a),
            packed(b),
            packed(self.gate),
        ]);
        for (pair, p) in words[PAIRS_AT..PIECES_AT].chunks_exact_mut(2).zip(&self.pairs) {
            pair.copy_from_slice(&[p.building, u32::from(p.enemy)]);
        }
        words[PIECES_AT..PIECES_AT + PIECES_MAX].copy_from_slice(&self.pieces);
        words[FALLBACK_AT - 1] = u32::from(self.fallback_count);
        for (pair, line) in words[FALLBACK_AT..ROUTE_AT - 1].chunks_exact_mut(2).zip(&self.fallback)
        {
            pair.copy_from_slice(&[packed(line[0]), packed(line[1])]);
        }
        words[ROUTE_AT - 1] = u32::from(self.route_count);
        for (word, point) in words[ROUTE_AT..].iter_mut().zip(&self.route) {
            *word = packed(*point);
        }
        assert!(usize::from(self.attempt) < ATTEMPTS, "an attempt row");
        assert!(usize::from(self.piece_count) <= PIECES_MAX, "a bounded list");
        assert!(usize::from(self.count) <= PAIRS_MAX, "a bounded list");
        words
    }

    /// The pairs and then the fallbacks past the fixed words', two words each.
    pub fn further(&self) -> impl Iterator<Item = u32> + '_ {
        let pairs = self.pairs[..usize::from(self.count)].iter().skip(PAIRS_HEAD);
        let lines = self.fallback[..usize::from(self.fallback_count)].iter().skip(FALLBACK_HEAD);
        assert!(usize::from(self.count) <= PAIRS_MAX, "a bounded list");
        assert!(usize::from(self.fallback_count) <= FALLBACK_MAX, "a bounded list");
        let pairs = pairs.flat_map(|p| [p.building, u32::from(p.enemy)]);
        pairs.chain(lines.flat_map(|l| l.map(packed)))
    }

    /// The manager from its words, the fixed and then the further ones; `None` for an attempt,
    /// a count, a player or flags no game makes.
    pub fn read(next: &mut dyn FnMut() -> Option<u32>) -> Option<Walls> {
        let mut words = [0u32; WALL_WORDS];
        for word in &mut words {
            *word = next()?;
        }
        let mut walls = Walls::head(&words)?;
        for pair in walls.pairs[..usize::from(walls.count)].iter_mut().skip(PAIRS_HEAD) {
            *pair = Pair { building: next()?, enemy: u8::try_from(next()?).ok()? };
        }
        let lines = &mut walls.fallback[..usize::from(walls.fallback_count)];
        for line in lines.iter_mut().skip(FALLBACK_HEAD) {
            *line = [unpacked(next()?), unpacked(next()?)];
        }
        let bad_enemy = walls.pairs.iter().any(|p| usize::from(p.enemy) >= PLAYER_COUNT_MAX);
        let stray = walls.pairs[usize::from(walls.count)..].iter().any(|p| *p != Pair::default())
            || walls.pieces[usize::from(walls.piece_count)..].iter().any(|p| *p != 0)
            || walls.fallback[usize::from(walls.fallback_count)..]
                .iter()
                .any(|l| l[0] != (0, 0) || l[1] != (0, 0))
            || walls.route[usize::from(walls.route_count)..].iter().any(|p| *p != (0, 0));
        if bad_enemy || stray || walls.words() != words {
            return None;
        }
        assert!(usize::from(walls.count) <= PAIRS_MAX, "a bounded list");
        assert!(usize::from(walls.attempt) < ATTEMPTS, "an attempt row");
        Some(walls)
    }

    /// The manager the fixed words hold, its further pairs and fallbacks still empty.
    fn head(words: &[u32; WALL_WORDS]) -> Option<Walls> {
        let attempt = u8::try_from(words[1] & 0xff).expect("masked");
        let count =
            u16::try_from(words[1] >> 8 & 0xff | (words[1] >> 17 & 0x7f) << 8).expect("masked");
        let flags = words[1] >> 16 & 1;
        let piece_count = u8::try_from(words[1] >> 24).expect("shifted");
        if usize::from(attempt) >= ATTEMPTS
            || usize::from(count) > PAIRS_MAX
            || usize::from(piece_count) > PIECES_MAX
        {
            return None;
        }
        let mut walls = Walls {
            next_ms: words[0],
            attempt,
            planned: (flags == 1).then_some((words[2], words[3])),
            line: [unpacked(words[4]), unpacked(words[5])],
            gate: unpacked(words[6]),
            count,
            pairs: [Pair::default(); PAIRS_MAX],
            pieces: [0; PIECES_MAX],
            piece_count,
            fallback: [[(0, 0); 2]; FALLBACK_MAX],
            fallback_count: u16::try_from(words[FALLBACK_AT - 1]).ok()?,
            route: [(0, 0); ROUTE_POINTS_MAX],
            route_count: u16::try_from(words[ROUTE_AT - 1]).ok()?,
        };
        if usize::from(walls.fallback_count) > FALLBACK_MAX
            || usize::from(walls.route_count) > ROUTE_POINTS_MAX
        {
            return None;
        }
        for (point, word) in walls.route.iter_mut().zip(&words[ROUTE_AT..]) {
            *point = unpacked(*word);
        }
        walls.pieces.copy_from_slice(&words[PIECES_AT..PIECES_AT + PIECES_MAX]);
        let fallbacks = words[FALLBACK_AT..ROUTE_AT - 1].chunks_exact(2);
        for (line, pair) in walls.fallback.iter_mut().zip(fallbacks) {
            *line = [unpacked(pair[0]), unpacked(pair[1])];
        }
        for (p, pair) in walls.pairs.iter_mut().zip(words[PAIRS_AT..PIECES_AT].chunks_exact(2)) {
            *p = Pair { building: pair[0], enemy: u8::try_from(pair[1]).ok()? };
        }
        assert!(usize::from(walls.count) <= PAIRS_MAX, "a bounded list");
        assert!(usize::from(walls.attempt) < ATTEMPTS, "an attempt row");
        Some(walls)
    }

    /// Adds a pair at the back. The game stops when the list is full.
    fn push(&mut self, pair: Pair) {
        let held = usize::from(self.count);
        self.pairs[crate::room::place("walls to build", held, PAIRS_MAX)] = pair;
        self.count += 1;
        assert!(usize::from(self.count) <= PAIRS_MAX, "a bounded list");
        assert!(pair.enemy != 0, "the world is nobody's enemy");
        assert!(usize::from(pair.enemy) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// Takes the last pair (`Replan` 004982ac reads the element before the vector's end,
    /// `FUN_00452d96`, and erases it, 0049a5fc): of a fresh list, filed farthest first, the
    /// nearest hostile player's.
    fn pop(&mut self) -> Option<Pair> {
        if self.count == 0 {
            return None;
        }
        self.count -= 1;
        let last = core::mem::take(&mut self.pairs[usize::from(self.count)]);
        assert!(usize::from(self.count) < PAIRS_MAX, "one taken");
        assert!(self.pairs[usize::from(self.count)] == Pair::default(), "the tail cleared");
        assert!(last != Pair::default(), "a pair filed");
        Some(last)
    }
}

/// The tiles from `a` to `b` as a wall's are listed (`ListTilesOnLine_0063580c`,
/// `crate::wall_lines`): all of them, for a file's line may be longer than those the manager
/// lays ([`LINE_MAX`]).
fn line_tiles(a: (u16, u16), b: (u16, u16)) -> crate::wall_lines::Line {
    let mut line = crate::wall_lines::Line::EMPTY;
    let tile = |(x, y): (u16, u16)| (i32::from(x), i32::from(y));
    crate::wall_lines::line_tiles(tile(a), tile(b), &mut line);
    assert!(!line.tiles().is_empty(), "a line has a tile");
    assert!(line.tiles().iter().all(|t| t.0 >= 0 && t.1 >= 0), "ends on the map");
    line
}

/// The line square to the route's step from `p` to `q`, `half` tiles each side of `p`
/// (`FUN_004985c9`): across a vertical step, a row; across a horizontal one, a column; across a
/// diagonal, the other diagonal.
pub(super) fn square_line(p: (i32, i32), q: (i32, i32), half: i32) -> [(i32, i32); 2] {
    let line = if p.0 == q.0 {
        [(p.0 - half, p.1), (p.0 + half, p.1)]
    } else if p.1 == q.1 {
        [(p.0, p.1 - half), (p.0, p.1 + half)]
    } else if (p.0 < q.0) == (p.1 < q.1) {
        [(p.0 - half, p.1 + half), (p.0 + half, p.1 - half)]
    } else {
        [(p.0 + half, p.1 + half), (p.0 - half, p.1 - half)]
    };
    assert!(line[0] != line[1] || half == 0, "a line");
    assert!((line[0].0 - line[1].0).abs() <= 2 * half, "within the half each side");
    assert!((line[0].1 - line[1].1).abs() <= 2 * half, "within the half each side");
    assert_eq!((line[0].0 + line[1].0, line[0].1 + line[1].1), (2 * p.0, 2 * p.1), "about p");
    line
}

impl Walls {
    /// Lets the fallback lines go, clearing the places they used.
    pub(super) fn let_fallbacks_go(&mut self) {
        let used = usize::from(core::mem::take(&mut self.fallback_count));
        self.fallback[..used].fill([(0, 0); 2]);
        assert!(self.fallback_count == 0, "none kept");
        assert!(self.fallback[0] == [(0, 0); 2], "and its place clear");
    }
}

impl World<'_> {
    /// The wall manager's part of the unit swaps (`FUN_004997ee`): each pair's old unit among
    /// the line's pieces still to build (`+0x18`) gives its place to the new one.
    pub(crate) fn replace_wall_pieces(&mut self, player: u8, pairs: &[(u32, u32)]) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let walls = &mut self.walls[usize::from(player)];
        let pieces = &mut walls.pieces[..usize::from(walls.piece_count)];
        for &(old, new) in pairs.iter().filter(|p| p.0 != 0 && p.1 != 0) {
            if let Some(piece) = pieces.iter_mut().find(|p| **p == old) {
                *piece = new;
            }
        }
        assert!(pieces.iter().all(|p| *p != 0), "units by id");
    }
}

impl Computers<'_> {
    /// The first Capitol of the unit manager's record (0x29), paired with every hostile player
    /// (`PickResourceCenters` → `AIOnBuildingSiteFinished`), the timer 30 s past `now`, the
    /// clock of the call: the set-up's comes before the first tick (`Computers::start`). With no
    /// base set the pick ends before it (0043083e), and nothing is paired.
    pub(super) fn pair_base(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        use crate::garrison::CAPITOL;
        let player = computer.player;
        let set = world.base_set(player);
        let base = world.record(player, CAPITOL).next().filter(|_| set);
        if let Some(building) = base {
            pair_building(world, player, building);
            world.walls[usize::from(player)].next_ms = now.saturating_add(REPLAN_MS);
        }
        assert!(usize::from(world.walls[usize::from(player)].count) <= PAIRS_MAX, "bounded");
        assert!(base.is_none_or(|b| world.unit(b).is_some_and(|u| u.owner == player)), "ours");
    }

    /// The wall manager's update, each think after research (`Update` 00499e20).
    pub(super) fn walls(&self, computer: &Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        if epoch < FIRST_EPOCH {
            return;
        }
        // Read where it stands: most thinks find nothing to do here, and its lists are long.
        let walls = &mut world.walls[usize::from(player)];
        let pending = walls.piece_count;
        if let Some((building, unit)) = walls.planned.take() {
            // The request is let go when planning ends (`FUN_00497fd2`), whatever comes of it.
            let (route, count) = (walls.route, usize::from(walls.route_count));
            (walls.route, walls.route_count) = ([(0, 0); ROUTE_POINTS_MAX], 0);
            self.lay(computer, world, (building, unit), (&route[..count], now));
            assert!(world.walls[usize::from(player)].planned.is_none(), "the plan is spent");
            return;
        }
        let building = world.ai_toggle(player, crate::world::AI_BUILD);
        if !building || pending > 0 || now < world.walls[usize::from(player)].next_ms {
            return;
        }
        let mut walls = world.walls[usize::from(player)];
        if walls.count == 0 {
            walls.next_ms = now.saturating_add(IDLE_MS);
        } else if walls.gate != (0, 0) && held_by_gate(world, walls.gate) {
            walls.next_ms = now.saturating_add(HOLD_MS);
        } else {
            walls.next_ms = now.saturating_add(REPLAN_MS);
            // `Replan`: the last pair, and the hostile player's Capitol or first unit.
            let pair = walls.pop();
            if let Some(pair) = pair {
                // Only the hostile side is asked for (004982ac): a building fallen and not yet
                // deleted is planned for like a standing one. One deleted drops the pair, where
                // the original's pair still holds the object **[port]**.
                let building = world.unit(pair.building).map(|u| u.id);
                walls.planned = building.zip(hostile_unit(world, pair.enemy));
            }
            // The route query, from the hostile unit's tile to our building's, done at once
            // (`QueueRouteQuery_004a15e7`, `crate::computer::wall_route`) and asked as the
            // hostile player (its `+0x45c`, to the query and to the planner's modifier
            // 00414764): the gates it passes are theirs. The last line is forgotten
            // (`+0x60..+0x6c`).
            if let Some((pair, (building, unit))) = pair.zip(walls.planned) {
                let ours = *world.unit(building).expect("a unit just found");
                let (_, theirs) = hostile_place(world, unit).expect("a place just found");
                let ends = (theirs, world.anchor(&ours));
                let count = world.planner_route(pair.enemy, ends, &mut walls.route);
                walls.route_count = u16::try_from(count).expect("a bounded route");
                walls.line = [(0, 0); 2];
            }
        }
        assert!(walls.next_ms > now, "the timer ahead");
        world.walls[usize::from(player)] = walls;
        assert!(epoch >= FIRST_EPOCH, "walls from epoch 2");
        let replanned = walls.next_ms == now.saturating_add(REPLAN_MS);
        assert!(walls.planned.is_none() || replanned, "a plan only on the 30 s replan");
    }

    /// The planned route, a think after `Replan`: a builder, then a line by the attempt's row.
    fn lay(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        (building, unit): (u32, u32),
        (route, now): (&[(u16, u16)], u32),
    ) {
        let player = computer.player;
        // The hostile side may be a patrol's point, a unit to the original (its `+0x5c`): only
        // its owner and its tile are read.
        let (Some(ours), Some(enemy)) = (world.unit(building).copied(), hostile_owner(world, unit))
        else {
            return;
        };
        // The route's water test (`FUN_004992da`): a route that fails it drops the pair.
        // Both ends by their low corners (`+0x1c`, `+0x20`: 004982ac, 004985c9, 004992da).
        let own_tile = world.anchor(&ours);
        let (_, hostile_tile) = hostile_place(world, unit).expect("a unit just found");
        if !world.route_usable(route, own_tile) {
            return;
        }
        let mut walls = world.walls[usize::from(player)];
        let back = Pair { building, enemy };
        let near = (u16::try_from(own_tile.0).unwrap_or(0), u16::try_from(own_tile.1).unwrap_or(0));
        let epoch = usize::from(world.player(player).map_or(0, |p| p.epoch));
        let wall = WALLS[epoch.min(WALLS.len() - 1)];
        // `FindNearestCitizen` (0048f41c) from a random point of our building's region
        // (00499e20: `GetObjectRegion` 00430ed6, then its record's slot 8, a draw); from the
        // building's tile when it stands in none **[port]**.
        let region = world.object_region(own_tile);
        let drawn = super::towns::region_random_point(world, region);
        let near = drawn.map_or(near, |(x, y)| {
            (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"))
        });
        if self.nearest_builder(world, player, (near, wall)).is_none() {
            walls.push(back);
            walls.next_ms = now.saturating_add(NO_BUILDER_MS);
            world.walls[usize::from(player)] = walls;
            return;
        }
        // `FindLine`'s route (`+0x34`): the request's points joined by the Pather's paths.
        let index = world.index_of(building).expect("a building just found");
        #[allow(clippy::large_stack_arrays, reason = "a route across the largest map, once a plan")]
        let mut joined = [(0i32, 0i32); super::wall_plans::ROUTE_MAX];
        let ends = (signed(own_tile), hostile_tile);
        let length = world.joined_route(index, ends, route, &mut joined);
        let row = self.wall_rows()[usize::from(walls.attempt)];
        let plan = (ends.0, &joined[..length]);
        let mut found = self.find_line(world, (player, wall), plan, (row, &mut walls));
        if found.is_none() {
            walls.attempt += 1;
            if usize::from(walls.attempt) < ATTEMPTS {
                walls.push(back);
                world.walls[usize::from(player)] = walls;
                return;
            }
            // The ninth: the count starts again and the fallbacks are tried; with none the pair
            // is dropped.
            walls.attempt = 0;
            found = self.line_near_walls(computer, world, (&walls, wall));
        }
        if let Some(ends) = found {
            let line = super::wall_plans::packed_ends(ends);
            walls.attempt = 0;
            walls.line = line;
            // The fallbacks let go (`FUN_0049a471` on `+0x24`), the line laid and the building
            // paired again.
            walls.let_fallbacks_go();
            world.walls[usize::from(player)] = walls;
            self.lay_line(computer, world, line, (wall, true));
            pair_building(world, player, building);
            assert_eq!(world.walls[usize::from(player)].next_ms, now.saturating_add(REPLAN_MS));
        } else {
            world.walls[usize::from(player)] = walls;
        }
        assert!(usize::from(world.walls[usize::from(player)].attempt) < ATTEMPTS, "a row");
        assert!(enemy != player, "a hostile player's unit");
        assert!(ours.owner == player, "our own building");
    }

    /// The rows the attempts walk (`DAT_008cf6d8`, filled by the first `Update` of any manager,
    /// 00499e20..0049a050): swapped on a waterless map or with more than two computer players.
    /// The original fills them once a process **[port: once a game, from this game's
    /// players]**.
    fn wall_rows(&self) -> &'static [(f32, f32, u32); ATTEMPTS] {
        let swapped = self.map_characteristics & 2 == 2 || self.mask.count_ones() > 2;
        let rows = if swapped { &SWAPPED_ROWS } else { &ROWS };
        assert!(rows[0].2 == 20 && rows[8].2 == 40, "the lengths stay");
        assert!(swapped || rows[0].0 > rows[8].0, "the default order runs from the middle");
        rows
    }

    /// Whether `player` can pay for `count` pieces of `class` (`CanBuildTech(tech, 0x20, n)`).
    pub(super) fn affordable(
        &self,
        world: &World<'_>,
        player: u8,
        class: u16,
        count: usize,
    ) -> bool {
        let Some(kind) = world.rules.classes.get(usize::from(class)).filter(|c| c.present) else {
            return false;
        };
        let Some(tech) = crate::techs::find(world.rules.techs, kind.tech_id) else { return false };
        let pieces = u32::try_from(count).expect("a short line");
        // Each price as the player pays it, at the Citizen, through the cost hook, then times
        // the count (slot 32, `CanAfford` 00556faa).
        let paid = world.affords(player, (tech, Some(crate::units::CITIZEN)), pieces);
        assert!(pieces >= 1, "at least one piece");
        assert!(tech.object == i32::from(class) || !paid, "the tech that makes the piece");
        assert!(usize::from(class) < world.rules.classes.len(), "a class");
        paid && world.available(player, tech)
    }

    /// `BuildWallLine` (00497c3f): the line laid as a player's wall order is
    /// (`EEMBuildWall`, [`World::order_build_wall`]), by builders the manager picks itself.
    ///
    /// One builder per ten tiles of the line's length (`GE2DPoint::DistanceTo` between the ends
    /// times `DAT_00827810`, rounded and raised while below it), at least one. Each is the free
    /// citizen nearest the line's start that can build the class (`FUN_0048f463`, passing over
    /// those already picked, `u+0x341`): it joins the player's selection, its goal queue is
    /// emptied (`ClearGoalQueue_005e9664(0)`) and it enters Idle (`SetAction(5000)` and its
    /// class's entry). With anyone picked, the message is made with the ends, the class's tech
    /// (`+0x4e0`, 100000 for no class) and the player, and executed at once on that selection,
    /// which is then emptied (`EEPlayer::UnselectAll`). The pieces made are listed to the line
    /// while it runs (`+0x84`, `FUN_00499c34`) when `listed`: the manager's own lines, not a
    /// piece the build manager lays again (`PlaceBuilding` 0046580a).
    pub(super) fn lay_line(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        line: [(u16, u16); 2],
        (wall, listed): (u16, bool),
    ) {
        let player = computer.player;
        // `GE2DPoint::DistanceTo` (`lle` 10001bd4) leaves the root of the squares' sum on the
        // stack, unrounded; `fmul` by 0.1f and one store (00497c95..00497c9d).
        let (dx, dy) = (
            f64::from(line[1].0) - f64::from(line[0].0),
            f64::from(line[1].1) - f64::from(line[0].1),
        );
        let root = X87::load_double(dx * dx + dy * dy).sqrt();
        let length = (root * BUILDERS_PER_TILE).store();
        let wanted = usize::try_from(crate::scalar::ceiling(length).max(1)).unwrap_or(1);
        let mut builders = [0u32; BUILDERS_MAX];
        let mut found = 0usize;
        assert!(wanted <= BUILDERS_MAX, "{wanted} builders of a line, {BUILDERS_MAX} fit");
        for _ in 0..wanted {
            let taken = &builders[..found];
            let Some(builder) = self.nearest_builder_but(world, player, (line[0], wall), taken)
            else {
                continue;
            };
            let index = world.index_of(builder).expect("a living citizen is listed");
            world.clear_goals(index);
            world.enter(index, crate::behavior::action::IDLE);
            builders[found] = builder;
            found += 1;
        }
        if found == 0 {
            return;
        }
        let tech = world
            .rules
            .classes
            .get(usize::from(wall))
            .filter(|c| c.present)
            .map_or(NO_TECH, |c| c.tech_id);
        let ends = (
            (i32::from(line[0].0), i32::from(line[0].1)),
            (i32::from(line[1].0), i32::from(line[1].1)),
        );
        // While the order runs (`+0x84`), each wall foundation it makes is listed
        // (`OnUnitGained` → `ChooseRally` 0046e0b9 → `FUN_00499c34`), in the order made.
        let mut walls = world.walls[usize::from(player)];
        let held = usize::from(walls.piece_count);
        let pieces = if listed { &mut walls.pieces[held..] } else { &mut [] };
        let made = world.order_build_wall(player, &builders[..found], ends, tech, pieces);
        // The selection the builders joined is emptied (`EEPlayer::UnselectAll` 0055c618).
        for builder in &builders[..found] {
            world.selection_remove(player, *builder);
        }
        walls.piece_count = u8::try_from(held + made).expect("a line's pieces");
        world.walls[usize::from(player)] = walls;
        // The player adds its pieces and the world places them here, before the tick's end
        // (00497c3f's end: the player's slot 1, then `FlushQueuedPlacements` 0053b8ac).
        world.place_foundation(player);
        assert!(found <= wanted, "no more builders than the length asks");
        assert!(builders[..found].iter().all(|b| world.unit(*b).is_some()), "living citizens");
    }
}

impl World<'_> {
    /// `AIOnBuildingSiteFinished` (00498017): `BuildingRepaired` (0060bd19) calls it on the wall
    /// manager of the builder's owner, when a computer plays it, for the site it has just
    /// finished (after `SetConstructionFinished`, [`World::finish_construction`]).
    ///
    /// A Town Center or Capitol (object 0x23 or 0x29) is paired (`FUN_00497b0a`). A wall piece
    /// (`class+0x612`, not a guard tower `+0x61e`) listed for the last line (`+0x18`) is taken
    /// off; when that empties the list, the gate step runs at once: the line's tiles
    /// (`FUN_0063580c` from `+0x60` to `+0x68`) sorted by squared distance to the middle one,
    /// the element at half the count (`FUN_0049aa99`, the library sort, `crate::stl_sort`), and
    /// the first holding a living wall piece over which a gate fits (`FUN_00498431`) gets an
    /// `EEMBuildGate` of the epoch's gate (`FUN_0046d23b`; the class's tech, 100000 for none) in
    /// the first orientation that fits, executed at once on the player. The gate's tile, or the
    /// middle when none fits, is kept (`+0x44`), and the line set to (0, 0), (0, 0). A listed
    /// piece finished after that runs the step on that one tile, finds no gate and keeps (0, 0)
    /// as the gate's tile. Whether the gate is built does not matter to the manager.
    pub(crate) fn wall_site_finished(&mut self, player: u8, site_index: u32) {
        let computer =
            self.computer_state.players.get(usize::from(player)).and_then(Option::as_ref);
        if computer.is_none() {
            return;
        }
        let site = self.units[crate::map::index(site_index)];
        if !is_line_piece(self, site.class) {
            if [crate::garrison::TOWN_CENTER, crate::garrison::CAPITOL].contains(&site.class) {
                pair_building(self, player, site.id);
            }
            return;
        }
        let mut walls = self.walls[usize::from(player)];
        let count = usize::from(walls.piece_count);
        let Some(at) = walls.pieces[..count].iter().position(|id| *id == site.id) else { return };
        walls.pieces.copy_within(at + 1..count, at);
        walls.pieces[count - 1] = 0;
        walls.piece_count -= 1;
        self.walls[usize::from(player)] = walls;
        if walls.piece_count > 0 {
            return;
        }
        // With the line already cleared this is the one tile (0, 0), off the map, so no gate fits.
        let line = walls.line;
        let mut tiles = line_tiles(line[0], line[1]);
        let length = tiles.tiles().len();
        let tiles = &mut tiles.tiles[..length];
        let middle = tiles[length / 2];
        let away = |(x, y): (i32, i32)| {
            let (dx, dy) = (i64::from(x) - i64::from(middle.0), i64::from(y) - i64::from(middle.1));
            dx * dx + dy * dy
        };
        crate::stl_sort::sort(tiles, &|a, b| away(*a) < away(*b));
        let epoch = usize::from(self.player(player).map_or(0, |p| p.epoch));
        let gate = GATES[epoch.min(GATES.len() - 1)];
        let kept = match pick_gate(self, tiles) {
            Some((at, orientation)) => {
                let (x, y) = tiles[at];
                // `EEMBuildGate` (`FUN_004019da`) of the tile, the class's tech and the
                // orientation, executed (`EEMBuildGate::Execute` 004b3c04): the port builds the
                // class the tech names (`World::build_gate`), as a received message does.
                let present = self.rules.classes.get(usize::from(gate)).is_some_and(|c| c.present);
                if present {
                    let _ = self.build_gate(player, gate, (x, y), orientation);
                }
                (x, y)
            }
            None => middle,
        };
        let walls = &mut self.walls[usize::from(player)];
        walls.gate =
            (u16::try_from(kept.0).expect("a tile"), u16::try_from(kept.1).expect("a tile"));
        walls.line = [(0, 0); 2];
        assert!(away(tiles[0]) == 0, "the middle sorts first");
        assert!(self.walls[usize::from(player)].piece_count == 0, "the line is done");
    }

    /// The wall manager's loss hook (`FUN_00499c79`), from the civilization manager's
    /// (`CivManagerOnUnitAttacked` 0046e246) while the computer player is active (`+0xef9`),
    /// for a building, or a wall piece that is not a guard tower, killed rather than replaced
    /// (the kill's flag clear: `ReplaceUnitWithClass_0062f192` passes it set).
    ///
    /// A building that is no wall piece, a guard tower or a gate (unit class 0x19) leaves every
    /// pair it is in. A wall piece standing on the last line's tiles lets go of every listed
    /// piece (`+0x18` emptied; the line is kept), so no gate follows that line. Any other wall
    /// piece, with no line or off it, is asked for again on its tile (`QueueBuildingAt` 00468189
    /// with the piece's object and `u+0x1c`, `u+0x20`), and the build manager lays it there
    /// alone when its turn comes (`PlaceBuilding` 0046580a).
    pub(crate) fn wall_unit_lost(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let player = unit.owner;
        let computer =
            self.computer_state.players.get(usize::from(player)).and_then(Option::as_ref);
        if computer.is_none() || !self.ai_toggle(player, crate::world::AI_ACTIVE) {
            return;
        }
        let building = crate::units::is_building(self.class_of(&unit));
        let gate = self.class_of(&unit).unit_class == crate::behavior::gates::GATE_CLASS;
        let piece = is_line_piece(self, unit.class);
        if !building && !piece {
            return;
        }
        let mut walls = self.walls[usize::from(player)];
        if !piece || gate {
            let mut kept = Walls { pairs: [Pair::default(); PAIRS_MAX], count: 0, ..walls };
            let pairs = walls.pairs[..usize::from(walls.count)].iter();
            pairs.filter(|p| p.building != unit.id).for_each(|p| kept.push(*p));
            walls = kept;
        } else {
            // The line counts only with neither end at (0, 0).
            let on_line = !walls.line.contains(&(0, 0)) && {
                let line = line_tiles(walls.line[0], walls.line[1]);
                line.tiles().iter().any(|t| (t.0.unsigned_abs(), t.1.unsigned_abs()) == unit.tile())
            };
            if on_line {
                walls.pieces = [0; PIECES_MAX];
                walls.piece_count = 0;
            } else {
                let (x, y) = unit.tile();
                let spot = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
                self.file_piece_again(player, unit.class, spot);
            }
        }
        self.walls[usize::from(player)] = walls;
        assert!(
            walls.pairs[..usize::from(walls.count)].iter().all(|p| p.building != unit.id || piece)
        );
        assert!(usize::from(walls.piece_count) <= PIECES_MAX, "a bounded list");
    }
}

/// Whether `class` is a wall piece the manager lists: a wall (`class+0x612`, unit set 9) that is
/// not a guard tower (`+0x61e`).
pub(super) fn is_line_piece(world: &World<'_>, class: u16) -> bool {
    let wall = world.rules.catalog.in_set(crate::repair_sites::WALL_SET, class);
    let tower = crate::repair_sites::GUARD_TOWERS.contains(&class);
    assert!(usize::from(class) < world.rules.classes.len(), "a class");
    assert!(!tower || crate::repair_sites::GUARD_TOWERS.len() == 7, "the seven towers");
    wall && !tower
}

/// `FUN_00498431`: in `tiles`' order, the first on the map holding a living wall piece of
/// anyone's (`class+0x612`, hit points above 0; the first such on the tile's list) over which a
/// gate of the piece's class fits in orientation 1, 2, 3 or 4 (`FUN_006028df`, tried in turn).
/// Returns its place in `tiles` and the orientation.
fn pick_gate(world: &World<'_>, tiles: &[(i32, i32)]) -> Option<(usize, u8)> {
    let side = world.map().side();
    for (at, &tile) in tiles.iter().enumerate() {
        let (x, y) = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
        if x >= side || y >= side {
            continue;
        }
        let mut listed = crate::lookup::tile_units();
        let on = world.listed_on((x, y), &mut listed);
        let piece = listed[..on].iter().copied().find(|at| {
            let unit = world.units()[crate::map::index(*at)];
            unit.hit_points > 0
                && world.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class)
        });
        let Some(piece) = piece else { continue };
        if let Some(orientation) = (1..=4u8).find(|o| world.gate_fits(piece, *o)) {
            assert!((1..=4).contains(&orientation), "an orientation");
            return Some((at, orientation));
        }
    }
    assert!(tiles.len() <= crate::wall_lines::LINE_MAX, "a bounded line");
    None
}

/// Pairs `building` with every player at war with `player` who has a unit, farthest first, after
/// taking out its old pairs, and sets the timer 30 s ahead (`FUN_00497b0a`).
fn pair_building(world: &mut World<'_>, player: u8, building: u32) {
    let mut walls = world.walls[usize::from(player)];
    let mut kept = Walls { pairs: [Pair::default(); PAIRS_MAX], count: 0, ..walls };
    for pair in walls.pairs[..usize::from(walls.count)].iter().filter(|p| p.building != building) {
        kept.push(*pair);
    }
    walls = kept;
    // The hostile players in slot order, then sorted farthest first (`FUN_0049a9d3` with the
    // comparator 00497456: the squared distance from our building to each one's Capitol or
    // first unit, `UnitSquaredDistance2D_00406d5e`, stored as `f32`, the greater first; eight at
    // most, so the library's insertion sort, which keeps ties in slot order).
    let ours = world.unit(building).copied();
    let away = |enemy: u8| -> f32 {
        let (Some(ours), Some(theirs)) =
            (ours, hostile_unit(world, enemy).and_then(|id| hostile_place(world, id)))
        else {
            return 0.0;
        };
        let ((x, y), _) = theirs;
        let dy = X87::load(ours.y) - y;
        let dx = X87::load(ours.x) - x;
        (dy * dy + dx * dx).store()
    };
    let mut enemies = [(0u8, 0.0f32); PLAYER_COUNT_MAX];
    let mut count = 0usize;
    for enemy in 1..world.players_in_use() {
        if enemy != player && world.at_war(player, enemy) && hostile_unit(world, enemy).is_some() {
            enemies[count] = (enemy, away(enemy));
            count += 1;
        }
    }
    crate::stl_sort::sort(&mut enemies[..count], &|a, b| a.1 > b.1);
    for (enemy, _) in &enemies[..count] {
        walls.push(Pair { building, enemy: *enemy });
    }
    assert!(usize::from(walls.count) <= PAIRS_MAX, "bounded");
    assert!(walls.pairs[..usize::from(walls.count)].iter().all(|p| p.enemy != player), "others");
    let paired = walls.pairs[..usize::from(walls.count)].iter().filter(|p| p.building == building);
    assert!(paired.count() < PLAYER_COUNT_MAX, "a pair per hostile player at most");
    walls.next_ms = world.now_milliseconds().saturating_add(REPLAN_MS);
    world.walls[usize::from(player)] = walls;
}

/// A player's first Capitol, else its first unit, as its own list has them (`FUN_004983f5`,
/// from `+0x450`), with no life test: one that fell counts until its body is deleted, one
/// replaced or given away until the tick's end. The first may be a patrol's point, a unit to the
/// original; at a projectile, no unit (its `+0x30`), there is none.
fn hostile_unit(world: &World<'_>, enemy: u8) -> Option<u32> {
    use crate::garrison::CAPITOL;
    let capitol = world.listed_classes(enemy).find(|(class, _)| *class == CAPITOL);
    let found = capitol.map(|(_, unit)| unit.id).or_else(|| world.listed_first(enemy));
    let found = found.filter(|id| hostile_place(world, *id).is_some());
    assert!(usize::from(enemy) < PLAYER_COUNT_MAX, "a player slot");
    assert!(found.is_none() || !world.owner_list_empty(enemy), "one of their list");
    found
}

/// Where the unit or path point `id` of [`hostile_unit`] is: its position and its tile. A unit
/// inside another is off the map, at -10000 on both axes (`TakeUnitOffMap_005ef8a8`), and is
/// planned against from there: the route query brings the tile onto the map (004a668a).
fn hostile_place(world: &World<'_>, id: u32) -> Option<((f32, f32), (i32, i32))> {
    use crate::missiles::OFF_MAP;
    if let Some(unit) = world.unit(id) {
        if unit.held {
            return Some(((OFF_MAP, OFF_MAP), (OFF_MAP_TILE, OFF_MAP_TILE)));
        }
        return Some(((unit.x, unit.y), signed(world.anchor(unit))));
    }
    let tile = world.path_point(id)?.tile;
    assert!(u32::from(tile.0) < world.map().side(), "a column of the map");
    assert!(u32::from(tile.1) < world.map().side(), "a row of the map");
    let centre = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
    Some((centre, (i32::from(tile.0), i32::from(tile.1))))
}

/// Whose the unit or path point `id` of [`hostile_unit`] is (`+0x18`), `None` once it is gone.
fn hostile_owner(world: &World<'_>, id: u32) -> Option<u8> {
    let unit = world.unit(id).map(|unit| unit.owner);
    let owner = unit.or_else(|| world.path_point(id).map(|point| point.owner));
    assert!(owner.is_none_or(|o| usize::from(o) < PLAYER_COUNT_MAX), "a player slot");
    assert!(owner.is_none() || hostile_place(world, id).is_some(), "it stands somewhere");
    owner
}

/// The tile of a unit off the map, on both axes.
const OFF_MAP_TILE: i32 = -10_000;

/// A tile of the map as the searches count them.
fn signed((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
    assert!(tile.0 >= 0, "a column");
    assert!(tile.1 >= 0, "a row");
    tile
}

/// Whether the last gate's tile puts planning off ten seconds (00499e20): an object listed on it
/// (`EEGetUnitsOnTile`) is a gate (`class+0x4b4` 0x19) or a wall piece (`class+0x612`) with hit
/// points, whoever owns it, and the tile's sub-sector is of neither the wall's kind nor the
/// gate's (`+0x54`, 13 and 14). So a finished gate, which cuts its own sub-sector, lets the next
/// plan go ahead.
fn held_by_gate(world: &mut World<'_>, tile: (u16, u16)) -> bool {
    use crate::subsectors::kind;
    let at = (u32::from(tile.0), u32::from(tile.1));
    world.ensure_sub_sectors();
    let mut listed = crate::lookup::tile_units();
    let on = world.listed_on(at, &mut listed);
    let standing = listed[..on].iter().any(|at| {
        let unit = &world.units()[crate::map::index(*at)];
        let gate = world.class_of(unit).unit_class == crate::behavior::gates::GATE_CLASS;
        let wall = world.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
        unit.hit_points > 0 && (gate || wall)
    });
    let serial = world.sub_sector_at(at);
    let cut = world.graph.get(serial).is_some_and(|s| matches!(s.kind, kind::WALL | kind::GATE));
    assert!(on <= listed.len(), "a bounded list");
    assert!(tile != (0, 0), "a gate's tile");
    standing && !cut
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A manager's words come back as they went, and a row past the ninth is refused.
    #[test]
    fn walls_round_trip() {
        let mut walls =
            Walls { next_ms: 30_000, attempt: 3, planned: Some((7, 9)), ..Walls::default() };
        walls.line = [(1, 2), (21, 2)];
        walls.gate = (11, 2);
        walls.push(Pair { building: 7, enemy: 2 });
        let read = |words: &[u32]| {
            let mut words = words.iter().copied();
            let walls = Walls::read(&mut || words.next());
            walls.filter(|_| words.next().is_none())
        };
        let words = walls.words();
        assert_eq!(read(&words), Some(walls));
        // Past the fixed words, the further pairs and fallbacks follow.
        let mut long = walls;
        let pairs = PAIRS_HEAD + 13;
        (long.count, long.fallback_count) = (u16::try_from(pairs).unwrap(), 50);
        for (at, pair) in (1u32..).zip(&mut long.pairs[..pairs]) {
            *pair = Pair { building: at, enemy: 2 };
        }
        for (at, line) in (1u16..).zip(&mut long.fallback[..50]) {
            *line = [(at, 7), (at, 12)];
        }
        let all: std::vec::Vec<u32> = long.words().into_iter().chain(long.further()).collect();
        assert_eq!(all.len(), WALL_WORDS + 2 * (13 + 18), "two words each past the fixed ones");
        assert_eq!(read(&all), Some(long), "the same manager back");
        assert_eq!(read(&all[..all.len() - 1]), None, "a word short");
        // A list past what a byte counts.
        while usize::from(long.count) < PAIRS_MAX {
            long.push(Pair { building: 5000 + u32::from(long.count), enemy: 3 });
        }
        let all: std::vec::Vec<u32> = long.words().into_iter().chain(long.further()).collect();
        assert_eq!(all.len(), WALL_WORDS + 2 * (PAIRS_MAX - PAIRS_HEAD + 18), "every pair");
        assert_eq!(read(&all), Some(long), "the same manager back");
        let mut bad = words;
        bad[1] = 9;
        assert_eq!(read(&bad), None, "no tenth row");
        bad = words;
        bad[1] |= 2 << 16;
        assert_eq!(read(&bad), None, "a count of pairs that are not there");
        // Three towns against seven enemies (`FUN_00497b0a`): every pair waits its turn.
        for (building, enemy) in (20..23).flat_map(|b| (2..9).map(move |e| (b, e))) {
            walls.push(Pair { building, enemy });
        }
        assert_eq!(walls.count, 22, "none dropped");
        assert_eq!(read(&walls.words()), Some(walls));
        assert_eq!(walls.pop(), Some(Pair { building: 22, enemy: 8 }), "the last filed first");
        assert_eq!(walls.pairs[0], Pair { building: 7, enemy: 2 }, "the first waits");
    }

    /// A listed piece finished after the gate step (`AIOnBuildingSiteFinished` 00498017): the
    /// step left the line at (0, 0), (0, 0), the original's only "no line", so it runs again on
    /// that one tile, off the map, builds no gate and keeps (0, 0) as the gate's tile in place
    /// of the last one's. A piece not listed changes nothing.
    #[test]
    fn a_piece_finished_after_the_gate_step_runs_it_on_no_line() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let wall = crate::classes::Class { unit_class: 2, ..fixture.classes[4] };
        fixture.classes.resize(474, crate::classes::Class::default());
        fixture.classes[467] = wall;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[9][467 / 64] |= 1 << (467 % 64);
        fixture.sets = sets;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 24.5, 24.5, None).unwrap();
        let piece = world.spawn(1, 467, 30.5, 24.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let at = world.index_of(piece).unwrap();
        world.walls[1].gate = (28, 24);
        let before = (world.walls[1], world.unit_count);
        world.wall_site_finished(1, at);
        assert_eq!((world.walls[1], world.unit_count), before, "not listed");
        world.walls[1].pieces[0] = piece;
        world.walls[1].piece_count = 1;
        world.wall_site_finished(1, at);
        let walls = world.walls[1];
        assert_eq!((walls.piece_count, walls.line), (0, [(0, 0); 2]), "taken off, no line");
        assert_eq!(walls.gate, (0, 0), "the one tile kept as the gate's");
        assert_eq!(world.unit_count, before.1, "no gate built");
    }

    /// The set-up pairs the first Capitol of the record of object 0x29 alone (004307a7): a base
    /// with only a town center is paired with nobody. Nor is a Capitol whose player has nothing
    /// but buildings, so no base (0043083e ends the pick before the pairing).
    #[test]
    fn only_a_capitol_is_paired_at_the_start() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        for (capitol, citizen) in [(false, true), (true, true), (true, false)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let hall = crate::classes::Class { unit_class: 2, ..fixture.classes[4] };
            fixture.classes.resize(64, crate::classes::Class::default());
            fixture.classes[4] = hall;
            fixture.classes[usize::from(crate::garrison::CAPITOL)] = hall;
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            let class = if capitol { crate::garrison::CAPITOL } else { 4 };
            let base = world.spawn(1, class, 20.5, 32.5, None).unwrap();
            if citizen {
                world.spawn(1, 2, 24.5, 32.5, None).unwrap();
            }
            world.spawn(2, 1, 40.5, 32.5, None).unwrap();
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            let paired = world.walls[1].pop().map(|p| (p.building, p.enemy));
            assert_eq!(paired, (capitol && citizen).then_some((base, 2)));
        }
    }

    /// `Replan` takes the pair filed last (004982ac, 0049a5fc), which of a fresh list, farthest
    /// first (00497b0a), is the nearest hostile player's.
    #[test]
    fn the_nearest_hostile_player_is_planned_against_first() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.set_war(1, 3, true);
        let town = world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.spawn(2, 1, 26.5, 32.5, None).unwrap();
        world.spawn(3, 1, 40.5, 32.5, None).unwrap();
        pair_building(&mut world, 1, town);
        let mut walls = world.walls[1];
        let order = [walls.pop(), walls.pop()].map(|p| p.map(|p| (p.building, p.enemy)));
        assert_eq!(order, [Some((town, 2)), Some((town, 3))], "nearest first");
        assert_eq!((walls.pop(), walls.count), (None, 0), "and no more");
        // Every building keeps its own pairs, however many there are: the one paired last is
        // planned for first, then the one before it.
        let towns =
            [10.5f32, 16.5, 22.5, 42.5, 48.5].map(|y| world.spawn(1, 4, 32.5, y, None).unwrap());
        towns.iter().for_each(|t| pair_building(&mut world, 1, *t));
        let mut walls = world.walls[1];
        assert_eq!(walls.count, 12, "two for each of six");
        let order = [walls.pop(), walls.pop(), walls.pop()].map(|p| p.unwrap().building);
        assert_eq!(order, [towns[4], towns[4], towns[3]], "the last building's first");
    }

    /// `Replan` (004982ac) plans for a pair whose building has fallen and is not yet deleted: only
    /// the hostile side is asked for.
    #[test]
    fn a_fallen_building_is_planned_for_until_it_is_deleted() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        world.players[1].epoch = FIRST_EPOCH;
        let town = world.spawn(1, 4, 20.5, 32.5, None).unwrap();
        world.spawn(2, 1, 40.5, 32.5, None).unwrap();
        world.build_sub_sectors();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        pair_building(&mut world, 1, town);
        let at = world.index_of(town).unwrap();
        (world.unit_mut(at).alive, world.unit_mut(at).hit_points) = (false, 0);
        world.walls[1].next_ms = 0;
        let computer = computers.computer(&world, 1);
        computers.walls(&computer, &mut world, 1000);
        assert_eq!(world.walls[1].planned.map(|p| p.0), Some(town), "planned for");
        assert_eq!(world.walls[1].next_ms, 1000 + REPLAN_MS, "the timer on");
    }

    /// 004983f5 takes the first unit of the hostile player's list, fallen or not: its body still
    /// stands for the player until it is deleted.
    #[test]
    fn a_fallen_unit_still_stands_for_its_player() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.spawn(2, 1, 26.5, 32.5, None).unwrap();
        world.spawn(2, 1, 30.5, 32.5, None).unwrap();
        let first = hostile_unit(&world, 2).unwrap();
        let index = world.index_of(first).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert!(!world.unit(first).unwrap().alive, "a body");
        assert_eq!(hostile_unit(&world, 2), Some(first), "still the first listed");
    }

    /// A unit given away is still the first of its old owner's list until the tick's end, and a
    /// patrol's point that heads the list, a unit to the original, is where the wall is planned
    /// against.
    #[test]
    fn the_head_of_the_hostile_list_is_planned_against() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(3);
        let given = world.spawn(2, 1, 26.5, 32.5, None).unwrap();
        let point = 2 << 24 | 99;
        world.list_point_made(2, point);
        let group = crate::patrol::Group { owner: 2, live: true, ..crate::patrol::Group::EMPTY };
        let at = crate::patrol::Point { id: point, tile: (40, 32), ..crate::patrol::Point::FREE };
        world.patrols.put(0, group, &[at]);
        let index = world.index_of(given).unwrap();
        world.added.ticking = true;
        world.set_owner(index, 3);
        let now = world.units()[crate::map::index(index)].id;
        assert_eq!(hostile_unit(&world, 2), Some(now), "the unit given away");
        assert_eq!(hostile_unit(&world, 3), None, "not the new owner's yet");
        world.added.ticking = false;
        world.flush_additions();
        assert_eq!(hostile_unit(&world, 3), Some(now), "the new owner's");
        assert_eq!(hostile_unit(&world, 2), Some(point), "the point is left");
        assert_eq!(hostile_place(&world, point), Some(((40.5, 32.5), (40, 32))), "its tile");
    }

    /// The think after `Replan` goes on against a patrol's point as against a unit on the same
    /// tile (00499e20 reads only the kept unit's owner and tile): with no citizen to build, the
    /// pair goes back and the timer is 5 s (NeoEE, late deathmatch 1305, tick 18,406: point
    /// 05000100).
    #[test]
    fn a_plan_against_a_patrol_s_point_goes_on() {
        use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        for point in [false, true] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            // The query goes by what a Citizen may pass.
            let citizen = usize::from(crate::units::CITIZEN);
            fixture.classes.resize(citizen + 1, crate::classes::Class::default());
            fixture.classes[citizen] = fixture.classes[1];
            let mut world = fixture.world(3);
            world.set_war(1, 2, true);
            world.players[1].epoch = FIRST_EPOCH;
            let town = world.spawn(1, 4, 20.5, 32.5, None).unwrap();
            let hostile = if point {
                let id = 2 << 24 | 99;
                world.list_point_made(2, id);
                let group =
                    crate::patrol::Group { owner: 2, live: true, ..crate::patrol::Group::EMPTY };
                let free = crate::patrol::Point::FREE;
                let point = crate::patrol::Point { id, tile: (40, 32), ..free };
                world.patrols.put(0, group, &[point]);
                id
            } else {
                world.spawn(2, 1, 40.5, 32.5, None).unwrap()
            };
            world.build_sub_sectors();
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            computers.start(&mut world);
            pair_building(&mut world, 1, town);
            world.walls[1].next_ms = 0;
            let computer = computers.computer(&world, 1);
            computers.walls(&computer, &mut world, 1000);
            assert_eq!(world.walls[1].planned, Some((town, hostile)), "planned, point {point}");
            assert_eq!(world.walls[1].count, 0, "the pair taken");
            computers.walls(&computer, &mut world, 2000);
            let walls = &world.walls[1];
            assert_eq!(walls.planned, None, "the plan is spent");
            assert_eq!(walls.pairs[0], Pair { building: town, enemy: 2 }, "back, point {point}");
            assert_eq!((walls.count, walls.next_ms), (1, 2000 + NO_BUILDER_MS), "point {point}");
        }
    }

    /// A unit inside another stands at -10000 on both axes (`TakeUnitOffMap_005ef8a8`), and a
    /// wall is planned against it there and not where it went in: the route query and the search
    /// that joins the route's last points start from the map's nearest tile (004a668a; NeoEE,
    /// deathmatch 1145, tick 11541).
    #[test]
    fn a_unit_inside_is_planned_against_from_off_the_map() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        // The query goes by what a Citizen may pass.
        let citizen = usize::from(crate::units::CITIZEN);
        fixture.classes.resize(citizen + 1, crate::classes::Class::default());
        fixture.classes[citizen] = fixture.classes[1];
        let mut world = fixture.world(3);
        let ours = world.spawn(1, 1, 30.5, 24.5, None).unwrap();
        let theirs = world.spawn(2, 1, 34.5, 40.5, None).unwrap();
        assert_eq!(hostile_place(&world, theirs), Some(((34.5, 40.5), (34, 40))), "outside");
        let index = world.index_of(theirs).unwrap();
        world.unit_mut(index).held = true;
        let (point, tile) = hostile_place(&world, theirs).unwrap();
        assert_eq!((point, tile), ((-10_000.0, -10_000.0), (-10_000, -10_000)), "inside");

        let near = crate::closest_tile::snapped(world.map(), (-10_000, -10_000)).unwrap();
        let near = signed(near);
        assert_ne!(near, tile, "a tile of the map");
        let route = |world: &mut World<'_>, start| {
            let mut route = [(0, 0); ROUTE_POINTS_MAX];
            let count = world.planner_route(2, (start, (30, 24)), &mut route);
            (route, count)
        };
        let found = route(&mut world, tile);
        assert!(found.1 > 0, "a route from off the map");
        assert_eq!(found, route(&mut world, near), "the one from the nearest tile");

        // Two points: our building's end, and the last, the hostile unit's.
        let building = world.index_of(ours).unwrap();
        let joined = |theirs| {
            let mut out = [(0, 0); 256];
            let count =
                world.joined_route(building, ((30, 24), theirs), &[(0, 0), (30, 24)], &mut out);
            (out, count)
        };
        let (out, count) = joined(tile);
        assert!(count > 0, "tiles joined");
        let side = i32::try_from(world.map().side()).unwrap();
        let on = |(x, y): &(i32, i32)| (0..side).contains(x) && (0..side).contains(y);
        assert!(out[..count].iter().all(on), "every one on the map");
    }

    /// The last gate's tile holds planning off (00499e20) while a wall piece or gate with hit
    /// points is on it and its sub-sector is no wall's or gate's: once the piece has cut its own
    /// (kinds 13 and 14), or nothing is left standing, the next plan goes ahead.
    #[test]
    fn a_finished_piece_at_the_gate_s_tile_lets_the_next_plan_go() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let wall = crate::classes::Class { unit_class: 2, ..fixture.classes[4] };
        fixture.classes.resize(474, crate::classes::Class::default());
        fixture.classes[467] = wall;
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 10];
        sets[9][467 / 64] |= 1 << (467 % 64);
        fixture.sets = sets;
        let mut world = fixture.world(3);
        let piece = world.spawn(1, 467, 30.5, 24.5, None).unwrap();
        let tile = world.anchor(world.unit(piece).unwrap());
        world.ensure_sub_sectors();
        let kind = world.graph.get(world.sub_sector_at(tile)).map(|s| s.kind);
        let cut = matches!(kind, Some(crate::subsectors::kind::WALL));
        let at = (u16::try_from(tile.0).unwrap(), u16::try_from(tile.1).unwrap());
        assert_eq!(held_by_gate(&mut world, at), !cut, "kind {kind:?}");
        assert!(!held_by_gate(&mut world, (40, 40)), "nothing there");
    }

    /// Lines square to a step: a row across a vertical step, the other diagonal across a
    /// diagonal one; and a line's tiles run end to end.
    #[test]
    fn lines_cross_the_route() {
        assert_eq!(square_line((5, 5), (5, 6), 10), [(-5, 5), (15, 5)]);
        assert_eq!(square_line((5, 5), (6, 6), 2), [(3, 7), (7, 3)]);
        let line = line_tiles((0, 0), (4, 2));
        assert_eq!(line.tiles(), [(0, 0), (1, 1), (2, 1), (3, 2), (4, 2)]);
        // A file's line may cross the largest map.
        assert_eq!(line_tiles((3, 0), (3, 511)).tiles().len(), 512, "every tile");
    }
}
