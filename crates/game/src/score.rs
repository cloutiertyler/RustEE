//! The end of the game's record and the players' scores (`FUN_0052f853`; `notes/players.md`
//! 11), which the post-game summary shows.
//!
//! The original makes the record as the game is left (`EEWorld::Shutdown` 0052d64b, when a
//! game was played), after the end: it changes the statistics and stockpiles of the players it
//! lists and draws from the synchronized generator, but nothing plays after it. In order:
//!
//! 1. The players listed: each slot still in the game, with a result, or that left before it
//!    was beaten (`+0xb44`), in slot order.
//! 2. Each listed player no person plays is credited by the listed person with the most of each
//!    resource gathered ([`World::summarize`] has the arithmetic, read from the disassembly at
//!    0052fa79 to 0052fcb2): two draws a resource.
//! 3. Each listed player's score from its statistics' highest values ([`Score`]); the world's
//!    slot scores `i32::MAX`.
//! 4. The records in descending score, ties in slot order (a `greater` multimap, 00440075).
//! 5. Each record re-reports rows 14 and 13 and copies the player's statistics; the record of
//!    the person playing here is marked, or, when that person left the game without a result,
//!    the first record.
//! 6. Each record no person played takes tiles explored (row 24) as a share of the persons'
//!    most, by its result, rounded: one draw each. The record takes it, not the player.
//!
//! The port keeps the data the summary reads, [`Summary`], and leaves its drawing to the app.

use crate::scalar::X87;
use crate::statistics::{self as stats, Sample, Statistics};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The 32-bit register's two readings of one word, as the original's arithmetic mixes them.
trait Word {
    fn signed(self) -> i32;
    fn unsigned(self) -> u32;
}

impl Word for u32 {
    #[allow(clippy::cast_possible_wrap, reason = "the same register read signed")]
    fn signed(self) -> i32 {
        let signed = self as i32;
        assert_eq!(signed.to_ne_bytes(), self.to_ne_bytes(), "the same bits");
        signed
    }
    fn unsigned(self) -> u32 {
        self
    }
}

impl Word for i32 {
    fn signed(self) -> i32 {
        self
    }
    #[allow(clippy::cast_sign_loss, reason = "the same register read unsigned")]
    fn unsigned(self) -> u32 {
        let unsigned = self as u32;
        assert_eq!(unsigned.to_ne_bytes(), self.to_ne_bytes(), "the same bits");
        unsigned
    }
}

/// The four parts of a player's score and their sum (the record's `+0x1a4` to `+0x1b0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Score {
    /// Rows 1 to 5 and 13: buildings lost −15, razed 50, units killed 20, lost −5, converted
    /// 20, and the most units that fight 10 each.
    pub military: i32,
    /// The resources gathered (food, wood and stone a tenth, gold and iron an eighth), and a
    /// quarter of what was spent (gathered and received less what is left, plus the start).
    pub economy: i32,
    /// For each epoch reached, the game's length over the time it was reached, times the epochs
    /// it is past the start, times 100 (the original keeps it as a float).
    pub epochs: i32,
    /// The most citizens 10 each, each rise of row 15 100, each wonder 500, each tech 2.
    pub holdings: i32,
    pub total: i32,
}

impl Score {
    /// The world's slot's score, which sorts it first (`0x7fffffff`, 00530051).
    pub const WORLD: Score =
        Score { military: 0, economy: 0, epochs: 0, holdings: 0, total: i32::MAX };
}

/// One player's line of the summary (the 0x378-byte record at `EEWorld + 0xdc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub player: u8,
    pub score: Score,
    /// The player's result: 0 none, 1 victory, 2 defeat (`+0x324`, from `EEPlayer + 0xa30`).
    pub result: u8,
    pub human: bool,
    /// The record the summary shows as the viewer's (`+0x361`).
    pub viewer: bool,
    /// Stockpile slots 2 to 6 at the end (`+0x338`), after the computers' credit.
    pub stockpile: [i32; 5],
    /// The record's time (`+0x32c`): when the player went out (`EEPlayer+0x7a8`), or the game's
    /// end when it never did (the world's `+0x104`; the record builder `FUN_0052f853`).
    pub milliseconds: u32,
    /// The player's statistics as the record copies them (`EEPlayerStatistics::Assign_0055dad1`).
    pub statistics: Statistics,
}

/// The summary's records, best score first, and the game's length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    records: [Option<Record>; PLAYER_COUNT_MAX],
    pub end_milliseconds: u32,
}

impl Summary {
    /// The records in the summary's order.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        let records = self.records.iter().map_while(Option::as_ref);
        assert!(self.records.iter().skip_while(|r| r.is_some()).all(Option::is_none));
        records
    }
}

/// The rows each resource is gathered in, by stockpile slot 2 to 6 (food, wood, stone, gold,
/// iron; the first loop's switch at 0052fa9c).
const GATHERED_BY_SLOT: [u8; 5] = [7, 8, 10, 9, 11];
const _: () = assert!(GATHERED_BY_SLOT[0] == stats::GATHERED_FOOD);
/// Tiles explored (`EEPlayer::SeeTile` 00559153) and techs researched.
const EXPLORED: u8 = stats::TILES_EXPLORED;
const TECHS: u8 = stats::TECHS_RESEARCHED;
const TRIBUTE_RECEIVED: u8 = stats::TRIBUTE_RECEIVED;

/// The epoch's pairs as the score reads them (`EEPlayerStatistics::CompactEpochHistory`
/// 0055e022, disassembled): a pair is kept where a run of equal values ends, unless its value
/// is 0, and the last pair unless it repeats the last kept; a kept pair whose time and the time
/// of the last kept are both 0 replaces that one. The new row starts from the cleared row's
/// (0, 0). Returns the pairs, their count and the highest value kept.
pub fn compact_epochs(history: &[Sample]) -> ([Sample; stats::EPOCH_SAMPLES_MAX], usize, u32) {
    assert!(history.len() <= stats::EPOCH_SAMPLES_MAX, "a bounded history");
    let mut kept = [Sample::ZERO; stats::EPOCH_SAMPLES_MAX];
    let (mut count, mut highest) = (1usize, 0u32);
    if history.len() < 2 {
        kept[..history.len()].copy_from_slice(history);
        let count = history.len().max(1);
        return (kept, count, history.iter().map(|s| s.value).max().unwrap_or(0));
    }
    for (index, current) in history.iter().enumerate() {
        let keep = match history.get(index + 1) {
            None => kept[count - 1].value != current.value,
            Some(next) => current.value != 0 && next.value != current.value,
        };
        if !keep {
            continue;
        }
        let back = kept[count - 1];
        if count > 1 && back.milliseconds == current.milliseconds && back.milliseconds == 0 {
            count -= 1;
        }
        kept[count] = *current;
        count += 1;
        highest = highest.max(current.value);
    }
    assert!((1..=history.len()).contains(&count), "never more pairs than given");
    assert!(kept[..count].iter().all(|s| s.value <= highest || s.value == 0));
    (kept, count, highest)
}

/// The epochs' part of the score (case 12 of the score's switch, 0052fe58): with `base` the
/// second pair's value (0 with fewer pairs), each pair adds `trunc(end / (time + 1) ×
/// (max(value, base) − base) × 100 + 0.5)`, computed on the x87 stack from the unsigned words.
pub fn epochs_score(pairs: &[Sample], end_milliseconds: u32) -> i32 {
    assert!(!pairs.is_empty(), "a row holds a pair");
    let base = if pairs.len() < 2 { 0 } else { pairs[1].value };
    let mut sum = 0i32;
    for pair in pairs {
        let past = pair.value.max(base) - base;
        let since = u64::from(pair.milliseconds.wrapping_add(1));
        #[allow(clippy::cast_precision_loss, reason = "fild qword of a value below 2^33: exact")]
        let ratio = X87::load_double(f64::from(end_milliseconds)) / X87::load_double(since as f64);
        let term = ratio * X87::load_double(f64::from(past)) * X87::load_double(100.0)
            + X87::load_double(0.5);
        sum = sum.wrapping_add(term.truncate());
    }
    assert!(base <= pairs.iter().map(|p| p.value).max().unwrap_or(0), "the base is a value");
    sum
}

/// What a score is made from besides the statistics: the stockpile slots 2 to 6, the game's
/// starting resources in the same order, whether a quarter of what was spent counts at least
/// the stockpile, and the game's length. The floor is the world's `+0x10e`, which the record's
/// maker (`FUN_0052f853`) sets to `+0x519 || (+0x49c && +0x50c)`. The three are the world's copy of the options (at
/// `+0x110`, `EEGameOptions`' assignment 00524b8f): `+0x519` is their `+0x409`, a scenario's game
/// (`crate::scenario_game`), and the others the length of the campaign's name (`+0x38c`) and the
/// campaign's checksum (`+0x3fc`), so a campaign's game, which has `+0x409` too **[sure]**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Basis {
    pub stockpile: [i32; 5],
    pub starting: [i32; 5],
    pub floor: bool,
    pub end_milliseconds: u32,
}

/// A player's score from its statistics (the switch over rows 0 to 30, 0052fd02 to 00530056).
pub fn score(statistics: &Statistics, basis: Basis) -> Score {
    let high = |row: u8| statistics.highest[usize::from(row)];
    // The score multiplies and sums in 32-bit registers, wrapping.
    let times = |row: u8, factor: i32| high(row).signed().wrapping_mul(factor);
    let military = [(1, -15), (2, 50), (3, 20), (4, -5), (5, 20), (13, 10)]
        .iter()
        .fold(0i32, |sum, (row, factor)| sum.wrapping_add(times(*row, *factor)));
    let (mut gathered, mut economy) = (0u32, 0u32);
    for row in GATHERED_BY_SLOT {
        gathered = gathered.wrapping_add(high(row));
        let share = if row == 9 || row == 11 { high(row) >> 3 } else { high(row) / 10 };
        economy = economy.wrapping_add(share);
    }
    gathered = gathered.wrapping_add(high(TRIBUTE_RECEIVED));
    let left = basis.stockpile.iter().fold(0i32, |sum, s| sum.wrapping_add(*s));
    let start = basis.starting.iter().fold(0i32, |sum, s| sum.wrapping_add(*s));
    let spent = gathered.signed().wrapping_sub(left).wrapping_add(start) / 4;
    let economy = economy.signed().wrapping_add(spent.max(if basis.floor { left } else { 0 }));
    let (pairs, count, _) = compact_epochs(statistics.epoch_history());
    let epochs = epochs_score(&pairs[..count], basis.end_milliseconds);
    let holdings = times(14, 10)
        .wrapping_add(statistics.increases(15).signed().wrapping_mul(100))
        .wrapping_add(times(stats::WONDERS, 500))
        .wrapping_add(times(TECHS, 2));
    let total = holdings.wrapping_add(military).wrapping_add(epochs).wrapping_add(economy);
    assert!((1..=stats::EPOCH_SAMPLES_MAX).contains(&count), "the compacted pairs");
    Score { military, economy, epochs, holdings, total }
}

impl World<'_> {
    /// The end of the game's record (`FUN_0052f853`), made as the game is left: see the module
    /// note. `viewer` is the slot of the person playing here, `starting` the game's starting
    /// resources for stockpile slots 2 to 6.
    pub fn summarize(&mut self, viewer: u8, starting: [i32; 5]) -> Summary {
        assert!(usize::from(viewer) < PLAYER_COUNT_MAX, "a player slot");
        let end = self.game_milliseconds();
        let count = self.player_count();
        let mut listed = [0u8; PLAYER_COUNT_MAX];
        let mut listed_count = 0usize;
        let mut viewer_left = false;
        for player in 0..count {
            let state = self.player_state(player);
            let result = u8::from(state.won) + 2 * u8::from(state.lost);
            // One who left has `+0xb44` (`PlayerLeft_00530bf8`) and is listed as well
            // (0052f997).
            if !self.out(player) || result != 0 || state.resigned {
                listed[listed_count] = player;
                listed_count += 1;
            } else if player == viewer {
                viewer_left = true;
            }
        }
        let listed = &listed[..listed_count];
        for &player in listed {
            if !self.is_human(player) {
                self.credit_computer(player, listed, starting);
            }
        }
        // The score first compacts each player's epochs in place (0052fcf1), not the world's.
        for &player in listed.iter().filter(|p| **p != 0) {
            self.player_state_mut(player).statistics.compact();
        }
        let mut summary = self.order_records(listed, viewer, viewer_left, starting, end);
        assert!(summary.records().count() == listed.len(), "a record a listed player");
        // Step 6 walks the scores' map again, so its draws go in the records' order.
        self.report_exploration(&mut summary);
        summary
    }

    /// Step 2 for computer `player`: for each resource, the listed person with the most
    /// gathered (the first on ties) gives `H`, its highest, and `A = H − its stockpile + start`;
    /// a draw `f` in 0.5 to 1.5 scales both (`G = round(H f)`, `E = round(A f)`; with `H` not
    /// above 0, both are the computer's own highest), `G` rises to `E − start` when below it,
    /// a draw `g` in 0.03 to 0.06 takes `round(g E)` from `E`, the computer's row is raised to
    /// `G` when that is more (else `G` is its highest), and its stockpile becomes
    /// `start − E + G`.
    fn credit_computer(&mut self, player: u8, listed: &[u8], starting: [i32; 5]) {
        assert!(!self.is_human(player), "a computer's credit");
        let humans = || listed.iter().copied().filter(|p| self.is_human(*p));
        if humans().next().is_none() {
            // The original reads the best person's statistics unchecked; a game no person
            // plays is the port's own **[port]**.
            return;
        }
        for (resource, row) in GATHERED_BY_SLOT.iter().copied().enumerate() {
            let start = starting[resource];
            let high = |world: &World<'_>, p: u8| {
                world.player_state(p).statistics.highest[usize::from(row)]
            };
            let mut best = None::<u8>;
            for person in listed.iter().copied().filter(|p| self.is_human(*p)) {
                if best.is_none_or(|b| high(self, person) > high(self, b)) {
                    best = Some(person);
                }
            }
            let best = best.expect("a person is listed");
            let h = high(self, best);
            let stock = self.player_state(best).stockpile[resource + 2];
            let a = h.signed().wrapping_sub(stock).wrapping_add(start);
            let f = self.random_range(0.5, 1.5);
            let scale = |value: i32| (X87::load_double(f64::from(value)) * f).store();
            let (mut g, mut e) = if h.signed() > 0 {
                (X87::load(scale(h.signed())).round(), X87::load(scale(a)).round())
            } else {
                let own = high(self, player).signed();
                (own, own)
            };
            let short = e.wrapping_sub(start).wrapping_sub(g);
            if short > 0 {
                g = g.wrapping_add(short);
            }
            let fraction = self.random_range_unrounded(0.03, 0.06);
            e = e.wrapping_sub(
                X87::load((fraction * X87::load_double(f64::from(e))).store()).round(),
            );
            let own = high(self, player);
            let end = self.game_milliseconds();
            if g.unsigned() > own {
                self.player_state_mut(player).statistics.report(row, g.unsigned(), end);
            } else {
                g = own.signed();
            }
            self.player_state_mut(player).stockpile[resource + 2] =
                start.wrapping_sub(e).wrapping_add(g);
        }
        assert!(listed.contains(&player), "a listed player");
    }

    /// Steps 3 to 5: the scores, the records in descending score (ties in slot order), each
    /// player's rows 14 and 13 re-reported before its statistics are copied, and the viewer's
    /// mark.
    fn order_records(
        &mut self,
        listed: &[u8],
        viewer: u8,
        mut viewer_left: bool,
        starting: [i32; 5],
        end: u32,
    ) -> Summary {
        // `+0x10e`: a scenario's game, which a campaign's always is.
        let floor = self.scenario_game();
        let mut scored = [(0u8, Score::WORLD); PLAYER_COUNT_MAX];
        for (at, &player) in listed.iter().enumerate() {
            scored[at] = (player, self.score_of(player, starting, floor, end));
        }
        let scored = &mut scored[..listed.len()];
        // Descending, and an insertion sort keeps slot order among equal scores, as the
        // multimap inserts after them.
        for at in 1..scored.len() {
            let mut back = at;
            while back > 0 && scored[back - 1].1.total < scored[back].1.total {
                scored.swap(back - 1, back);
                back -= 1;
            }
        }
        let mut summary = Summary { records: [None; PLAYER_COUNT_MAX], end_milliseconds: end };
        for (at, (player, score)) in scored.iter().copied().enumerate() {
            for row in [stats::CITIZENS, stats::MOVERS] {
                let statistics = &mut self.player_state_mut(player).statistics;
                statistics.report(row, statistics.last(row), end);
            }
            let state = self.player_state(player);
            let mut stockpile = [0i32; 5];
            stockpile.copy_from_slice(&state.stockpile[2..7]);
            let mut marked = player == viewer;
            if !marked && viewer_left {
                viewer_left = false;
                marked = true;
            }
            summary.records[at] = Some(Record {
                player,
                score,
                result: u8::from(state.won) + 2 * u8::from(state.lost),
                human: self.is_human(player),
                viewer: marked,
                stockpile,
                milliseconds: if state.out_milliseconds == 0 {
                    end
                } else {
                    state.out_milliseconds
                },
                statistics: state.statistics,
            });
        }
        assert!(summary.records().filter(|r| r.viewer).count() <= 1, "one viewer's record");
        summary
    }

    /// A listed player's score: the world's slot scores `i32::MAX`.
    fn score_of(&self, player: u8, starting: [i32; 5], floor: bool, end: u32) -> Score {
        if player == 0 {
            return Score::WORLD;
        }
        let state = self.player_state(player);
        let mut stockpile = [0i32; 5];
        stockpile.copy_from_slice(&state.stockpile[2..7]);
        let basis = Basis { stockpile, starting, floor, end_milliseconds: end };
        let score = score(&state.statistics, basis);
        assert!(self.player(player).is_some(), "a listed player is in the game");
        score
    }

    /// Step 6: each computer's record takes tiles explored as a share of the persons' most, by
    /// its result: 0.75 to 0.9 won, 0.6 to 0.75 lost, 0.6 to 0.9 neither. The draw stays on the
    /// x87 stack, times the most, plus 0.5 (`fadd [0x824ad0]`, 00530581), truncated, and
    /// `ReportStatistic` runs on the record's own copy of the statistics (`EEWorld+0xdc`,
    /// 0053058c), made in step 5, so it is what the summary shows.
    fn report_exploration(&mut self, summary: &mut Summary) {
        let people = summary.records().filter(|r| r.human);
        let most = people.map(|r| r.statistics.highest[usize::from(EXPLORED)]).max().unwrap_or(0);
        let end = summary.end_milliseconds;
        for record in summary.records.iter_mut().flatten().filter(|r| !r.human) {
            let (low, high) = match record.result {
                1 => (0.75, 0.9),
                2 => (0.6, 0.75),
                _ => (0.6, 0.9),
            };
            let share = self.random_range_unrounded(low, high);
            let most = X87::load_double(f64::from(most.signed()));
            let explored = (share * most + X87::load_double(0.5)).truncate();
            record.statistics.report(EXPLORED, explored.unsigned(), end);
        }
        assert!(summary.records().count() <= PLAYER_COUNT_MAX, "every slot at most");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn pairs(list: &[(u32, u32)]) -> Vec<Sample> {
        list.iter()
            .map(|(value, milliseconds)| Sample { value: *value, milliseconds: *milliseconds })
            .collect()
    }

    /// `CompactEpochHistory` as disassembled: the cleared (0, 0) and the zero runs go, each run
    /// of an epoch keeps its last pair, and the start's pairs at time 0 collapse to the last.
    #[test]
    fn the_epoch_history_keeps_where_each_epoch_was_reached() {
        let history = pairs(&[(0, 0), (1, 0), (2, 0), (3, 600_000), (3, 650_000), (4, 900_000)]);
        let (kept, count, highest) = compact_epochs(&history);
        assert_eq!(&kept[..count], &pairs(&[(0, 0), (2, 0), (3, 650_000), (4, 900_000)])[..]);
        assert_eq!(highest, 4);
        let repeated = pairs(&[(0, 0), (5, 0), (5, 1000)]);
        let (kept, count, _) = compact_epochs(&repeated);
        assert_eq!(&kept[..count], &pairs(&[(0, 0), (5, 1000)])[..], "the last of the run");
        let (_, count, _) = compact_epochs(&pairs(&[(0, 0)]));
        assert_eq!(count, 1, "a row never reported keeps its pair");
    }

    /// The epochs' part: from a start in epoch 2 at time 0, epoch 3 at 10 minutes and 4 at 20,
    /// a game of 30 minutes scores `1800000 / 600001 × 100 + 0.5` and `1800000 / 1200001 × 200
    /// + 0.5`, each truncated: 300 each.
    #[test]
    fn earlier_epochs_score_more() {
        let history = pairs(&[(0, 0), (2, 0), (3, 600_000), (4, 1_200_000)]);
        assert_eq!(epochs_score(&history, 1_800_000), 300 + 300);
        let later = pairs(&[(0, 0), (2, 0), (3, 900_000)]);
        assert_eq!(epochs_score(&later, 1_800_000), 200, "1800000 / 900001 × 100 + 0.5");
        assert_eq!(epochs_score(&pairs(&[(0, 0)]), 1_800_000), 0, "no epoch reached");
    }

    /// The other parts from the highest values: military, the economy with a quarter of what
    /// was spent, and the holdings with row 15's rises.
    #[test]
    fn the_score_weighs_each_row() {
        let mut statistics = Statistics::EMPTY;
        for (row, value) in [(1, 2), (2, 3), (3, 10), (4, 4), (5, 1), (13, 30)] {
            statistics.report(row, value, 0);
        }
        // Food 1000, wood 500, gold 80, stone 90, iron 16; 40 received.
        for (row, value) in [(7, 1000), (8, 500), (9, 80), (10, 90), (11, 16), (18, 40)] {
            statistics.report(row, value, 0);
        }
        for value in [1, 2, 1, 3] {
            statistics.report(15, value, 0);
        }
        statistics.report(14, 25, 0);
        statistics.report(stats::WONDERS, 1, 0);
        statistics.report(TECHS, 12, 0);
        let basis = Basis {
            stockpile: [100, 100, 0, 50, 0],
            starting: [200, 200, 100, 100, 0],
            floor: false,
            end_milliseconds: 0,
        };
        let score = score(&statistics, basis);
        assert_eq!(score.military, -30 + 150 + 200 - 20 + 20 + 300);
        // 100 + 50 + 10 + 9 + 2, and (1726 - 250 + 600) / 4.
        assert_eq!(score.economy, 171 + 519);
        assert_eq!(score.holdings, 250 + 3 * 100 + 500 + 24, "three rises of row 15");
        assert_eq!(score.total, score.military + score.economy + score.holdings);
        let floored =
            super::score(&statistics, Basis { floor: true, stockpile: [5000; 5], ..basis });
        assert_eq!(floored.economy, 171 + 25_000, "the stockpile is the floor");
    }

    /// A world with two people: the summary lists the world's slot first, then the better
    /// score; the viewer's record is marked; rows 13 and 14 are re-reported; and the world's
    /// slot, whose player is a person's kind too (`World::is_human`), makes no exploration draw.
    #[test]
    fn the_summary_orders_the_records() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.report_statistic(2, stats::UNITS_KILLED, 4);
        world.report_statistic(1, stats::UNITS_KILLED, 1);
        let before = world.random_state();
        let summary = world.summarize(1, [0; 5]);
        let order: Vec<u8> = summary.records().map(|r| r.player).collect();
        assert_eq!(order, [0, 2, 1]);
        let records: Vec<&Record> = summary.records().collect();
        assert_eq!(records[0].score, Score::WORLD);
        assert_eq!((records[1].score.military, records[2].score.military), (80, 20));
        assert!(records[2].viewer && !records[1].viewer, "the viewer is marked");
        assert!(records[1].human && records[0].human);
        assert_eq!(world.random_state(), before, "no draw");
        assert_eq!(records[1].statistics.epoch_history().len(), 1);
    }

    /// The computers' exploration draws (the last loop of 0052f853) go in the records' order,
    /// not the slots': computer 3, which scores above computer 2, draws its share of the
    /// person's tiles first.
    #[test]
    fn the_exploration_is_drawn_in_the_records_order() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        crate::crowding::tests::played_by_computer(&mut world, 2);
        crate::crowding::tests::played_by_computer(&mut world, 3);
        world.report_statistic(3, stats::UNITS_KILLED, 4);
        world.report_statistic(1, EXPLORED, 100_000);
        let mut probe = rts_engine::random::Random::with_state(world.random_state());
        // The credit's two draws a resource for each computer come before.
        for _ in 0..2 * 2 * GATHERED_BY_SLOT.len() {
            probe.next_in_series();
        }
        let expected = [3u8, 2].map(|player| {
            let share = probe.range_unrounded(0.6, 0.9);
            let rounded = share * X87::load_double(100_000.0) + X87::load_double(0.5);
            (player, rounded.truncate().unsigned())
        });
        assert_ne!(expected[0].1, expected[1].1, "two shares");
        let summary = world.summarize(1, [0; 5]);
        let order: Vec<u8> = summary.records().map(|r| r.player).collect();
        assert_eq!(order, [0, 3, 1, 2]);
        for (player, explored) in expected {
            let record = summary.records().find(|r| r.player == player).unwrap();
            assert_eq!(record.statistics.last(EXPLORED), explored, "player {player}'s record");
            let own = world.player(player).unwrap().statistics.last(EXPLORED);
            assert_eq!(own, 0, "the player's own statistics were copied before");
        }
        assert_eq!(world.random_state(), probe.state(), "a draw a computer");
    }

    /// A record's time is when its player went out (`MarkPlayerOut_0052e2b7` stamps `+0x7a8` from
    /// the clock), and the game's end when it never did (the record builder 0052f853).
    #[test]
    fn a_record_takes_the_time_its_player_went_out() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.step();
        assert_eq!(world.player(2).unwrap().out_milliseconds, 0, "not out yet");
        world.conclude(2, 2);
        let stamped = world.player(2).unwrap().out_milliseconds;
        assert_eq!(stamped, world.now_milliseconds(), "the clock's reading");
        assert!(stamped > 0, "a step has passed");
        world.step();
        let summary = world.summarize(1, [0; 5]);
        let time =
            |player: u8| summary.records().find(|r| r.player == player).unwrap().milliseconds;
        assert_eq!(time(2), stamped, "out when it went out");
        assert_eq!(time(1), summary.end_milliseconds, "the end for one who stayed");
    }

    /// A player who left before being beaten has no result, and is listed all the same by its
    /// `+0xb44` (0052f997). Its record, like every one, holds its epochs compacted
    /// (`CompactEpochHistory` 0055e022 replaces the row): the start's pairs at time 0 are one,
    /// so the second pair is the epoch the game started in.
    #[test]
    fn one_who_left_is_listed_and_the_epochs_are_compacted() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 4;
        let mut world = fixture.world(5);
        for value in [1, 2, 3] {
            world.player_state_mut(2).statistics.report(stats::EPOCH, value, 0);
        }
        world.player_state_mut(2).statistics.report(stats::EPOCH, 4, 9000);
        world.resign(2);
        assert_eq!(world.result_of(2), 0, "no result");
        let summary = world.summarize(1, [0; 5]);
        let left = summary.records().find(|r| r.player == 2).expect("listed");
        assert_eq!(left.statistics.epoch_history(), &pairs(&[(0, 0), (3, 0), (4, 9000)])[..]);
        assert_eq!(left.statistics.last(stats::EPOCH), 4);
        assert_eq!(left.statistics.increases(stats::EPOCH), 2, "two rises among the three pairs");
        assert_eq!(summary.records().filter(|r| r.viewer).count(), 1, "the viewer's alone");
    }
}
