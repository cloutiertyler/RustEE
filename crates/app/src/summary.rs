//! The post-game summary (form 25, "Post Game Summary Screen"; `notes/interface.md` 13): after
//! the game-over screen, a click opens it (`EEUIEPGSEOpen::ProcessEvent` 005d342a). Seven tabs
//! (radio buttons 950 to 956, `EEUIEPGSETabSummary` 005d29c0 to `EEUIEPGSETabMisc` 005d306c)
//! each show their control group, 1 to 7, and hide the others (`HideTabs` 005d2a97). The value
//! tabs give each player a bar a statistic (type-13 status bars, sixteen to a statistic, one a
//! player in the order listed, beside the players' names 918 + 2n): its range is the most any
//! player reached, its text the value, its colour the player's, and the player who reached the
//! most (when above 0) earns the gold star (the bar function before `UIStatusBar`'s destructor,
//! 005d2xxx: `SetRange(0, most)`, `SetCurrentRangeValue(value)`, the star when `value == most`).
//! The Time Line tab draws a line graph ("PGS Line Graph", control 916, `EEUIPGSLineGraph`,
//! `crate::line_graph`), one line a player, of the army, the citizens or both over the game;
//! Next Graph (958) steps between those three ([`GRAPHS`]).
//! Exit (917, `EEUIEPGSEExit` 005d3143) leaves the game.
//!
//! The values are the players' statistics rows (`game::statistics`). The original keeps rows 13
//! and 14's pairs for the graph; the port's world keeps only the latest and highest values, so
//! the app takes the rows as the game plays ([`History`]) **[port]**.

use game::score::Record;
use game::statistics::{self as stats, STATISTIC_COUNT};

/// The summary form, its Exit and Next Graph buttons, its graph and its tabs.
pub const SUMMARY_FORM: i32 = 25;
pub const EXIT: u32 = 917;
pub const NEXT_GRAPH: u32 = 958;
pub const GRAPH: u32 = 916;
/// The tabs' radio buttons, Summary to Misc, which show control groups 1 to 7 in order.
pub const TABS: [u32; 7] = [950, 951, 952, 953, 954, 955, 956];
/// The summary as `HideTabs` (005d2a97) leaves it while `DAT_0091840e` is 1 ([`Screen::alone`]),
/// kept beside the form as a form of its own **[port]**: no Economy tab, and the Summary,
/// Military and Society tabs in the columns of the three tabs of the row below.
pub const ALONE_FORM: i32 = -25;
/// The Economy tab, and its group.
pub const ECONOMY_TAB: u32 = TABS[3];
pub const ECONOMY_GROUP: i32 = 4;
/// The tabs moved, each with the tab whose left and right edges it takes (form indexes 34 and
/// 35, 36 and 38, 39 and 40; a control's rectangle is stored bottom, left, right, top).
pub const ALONE_COLUMNS: [(u32, u32); 3] =
    [(TABS[0], TABS[1]), (TABS[2], TABS[4]), (TABS[5], TABS[6])];
const _: () = assert!(ECONOMY_TAB == 953 && ALONE_COLUMNS[2].1 == 956, "by position");
/// The Time Line tab's group.
pub const TIME_LINE: i32 = 2;
/// The first player's name label; the next player's is two controls on.
pub const NAMES: u32 = 918;
/// The opacity of the names' bands in their players' colours on the Time Line tab (00831030).
pub const NAME_OPACITY: f32 = 0.38;
/// The opacity of a bar's black track and of its filled part, both set by
/// `AddPostGameSummaryBar_005d23e7` (00831030).
pub const BAR_OPACITY: f32 = 0.38;
/// The same for the Epoch tab's bars, which keep their records' `background_opacity`.
pub const EPOCH_BAR_OPACITY: f32 = 0.19;
/// The bars' `border_thickness_pixels`: the filled part lies this far inside the track.
pub const BAR_BORDER: f32 = 1.0;
/// The names' and team numbers' size: font 27, Tahoma 14, on every screen (`scale_font` 0).
pub const NAME_PIXELS: f32 = 14.0;
/// Players the form serves.
pub const PLAYERS_MAX: usize = 16;
pub const PLAYERS_MAX_U8: u8 = 16;
/// The time line's first player check box ("PGS Player 1 Check Box"); the sixteen are two
/// positions apart. Each starts checked; its check and uncheck events (152 to 167, 168 to 183,
/// handlers 005d3350 and 005d340e) call `SetSeriesEnabled` (005d336c) with the box's number and
/// 1 or 0, which sets that series in the current graph and in every row's graph 1 to 30, so a
/// record's line shows or hides on every graph Next Graph steps to.
pub const PLAYER_BOXES: u32 = 919;
const _: () = assert!(PLAYER_BOXES + 2 * 15 == 949, "the sixteenth box");
const _: () = assert!(PLAYERS_MAX == PLAYERS_MAX_U8 as usize);
const _: () = assert!(STATISTIC_COUNT > TOTAL_POPULATION as usize, "the graphs are rows");

/// What a column's bars show (each from the record of `game::score`, the original's 0x378-byte
/// one at `EEWorld + 0xdc`, as `FUN_005d3d70` turns it into the form's graphs and the fillers
/// read them back: a bar's value is its series' highest point, `UGraphSeries + 0x28`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A statistics row: its history's highest point, which is its latest value on a row whose
    /// report replaces its pair and its highest on rows 12 to 16, whose reports append.
    Row(u8),
    /// Row 15's highest, its text how often it rose (`ShowTimeLine` 005d22ac:
    /// `EEPlayerStatistics::CountIncreases(15)`).
    Heroes,
    /// A part of the score (`+0x1a4` to `+0x1b0` of the record).
    Military,
    Economy,
    Epochs,
    Holdings,
    /// Rows 7 to 11's highest and row 18's (`FUN_005d3d70`'s first single-point series).
    Collected,
    /// What was collected, less the stockpile left, plus the start, at least 0 (the second).
    Spent,
    /// Row 24, tiles explored, its text the share of the map's tiles in percent (`FUN_005d4b02`).
    Explored,
    /// The player speed rating (`FUN_005d3d70`'s third single-point series, [`speed_rating`]):
    /// rows 20 and 21 (hot keys and mouse clicks) over the record's time in seconds.
    Speed,
}

/// One column of a tab: its first value control (the first record's bar; the next record's
/// is the next control, `AddPostGameSummaryBar_005d23e7`), its source, and whether the star
/// goes to the fewest (the two "lost" columns, form indexes 0x42 and 0x62) rather than the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub first: u32,
    pub source: Source,
    pub fewest: bool,
}

const fn column(first: u32, source: Source) -> Column {
    Column { first, source, fewest: false }
}

/// The Summary tab (group 1, `ShowSociety` 005d4c76 by its matched name): the score's parts;
/// its fifth, Misc, is never filled.
pub const SUMMARY: [Column; 4] = [
    column(1356, Source::Military),
    column(1372, Source::Economy),
    column(1388, Source::Epochs),
    column(1404, Source::Holdings),
];
/// Military (group 3, `ShowMilitary` 005d459c): units killed, units lost, buildings razed,
/// buildings lost, conversions, the largest army (rows 3, 4, 2, 1, 5, 13).
pub const MILITARY: [Column; 6] = [
    column(966, Source::Row(stats::UNITS_KILLED)),
    Column { first: 982, source: Source::Row(stats::UNITS_LOST), fewest: true },
    column(998, Source::Row(stats::BUILDINGS_RAZED)),
    Column { first: 1014, source: Source::Row(stats::BUILDINGS_LOST), fewest: true },
    column(1030, Source::Row(stats::CONVERTED)),
    column(1046, Source::Row(stats::MOVERS)),
];
/// Economy (group 4, `ShowEconomy` 005d46d2): food, wood, gold, stone and iron collected
/// (rows 7 to 11), the total collected and the total spent.
pub const ECONOMY: [Column; 7] = [
    column(1069, Source::Row(7)),
    column(1085, Source::Row(8)),
    column(1101, Source::Row(9)),
    column(1117, Source::Row(10)),
    column(1133, Source::Row(11)),
    column(1149, Source::Collected),
    column(1165, Source::Spent),
];
/// Society (group 6, `ShowTimeLine` 005d22ac by its matched name): wonders, heroes, the
/// villager high, tribute sent and received, research count (rows 16, 15, 14, 17, 18, 19).
pub const SOCIETY: [Column; 6] = [
    column(1187, Source::Row(stats::WONDERS)),
    column(1203, Source::Heroes),
    column(1219, Source::Row(stats::CITIZENS)),
    column(1235, Source::Row(stats::TRIBUTE_SENT)),
    column(1251, Source::Row(stats::TRIBUTE_RECEIVED)),
    column(1267, Source::Row(19)),
];
/// Misc (group 7, `FUN_005d4b02`): map explored, hot keys, mouse clicks, the speed rating
/// (rows 24, 20, 21).
pub const MISC: [Column; 4] = [
    column(1287, Source::Explored),
    column(1303, Source::Row(20)),
    column(1319, Source::Row(21)),
    column(1335, Source::Speed),
];

/// The Epoch tab's group, its first title and its first value control: epoch `e`'s title is
/// `EPOCH_TITLES + e` and its bars start at `EPOCH_VALUES + 16 e` (`ShowEpochTimes_005d47bb`).
/// The filler lays the epochs shown evenly across the screen between two fractions of its
/// width; the port spans the first title's left to the last's right **[likely: the fractions,
/// `DAT_0082e77c` and `DAT_008310c8`, are not read]**.
pub const EPOCH_GROUP: i32 = 5;
pub const EPOCH_TITLES: u32 = 1436;
pub const EPOCH_VALUES: u32 = 1450;
/// The text of an epoch a player never reached (string 0x7a30).
pub const NOT_REACHED: u32 = 0x7a30;

/// The columns of tab group `group`; the Time Line's and the Epoch tab's are drawn otherwise.
pub fn columns_of(group: i32) -> &'static [Column] {
    let columns: &[Column] = match group {
        1 => &SUMMARY,
        3 => &MILITARY,
        4 => &ECONOMY,
        6 => &SOCIETY,
        7 => &MISC,
        _ => &[],
    };
    assert!(columns.len() <= 7, "a tab's columns");
    assert!(columns.iter().all(|c| (966..1420).contains(&c.first)), "value controls");
    columns
}

/// What the summary reads besides the records: the game's starting resources by stockpile
/// slot 2 to 6 (`GetStartingResources_00526bc1`), the map's tiles (`DAT_00918408`), and the
/// record's time is the record's own (`+0x32c`, `game::score::Record::milliseconds`: when the
/// player went out, else the game's end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Basis {
    pub starting: [i32; 5],
    pub tiles: u32,
}

/// The names the records show, in the records' order (`FUN_0052f853`, 0052fa17 to 0052fa73, and
/// 005302b6): each player's own, and a computer whose name is still the stock one (`stock`,
/// string 0x7621) with its number among those, ` #1` up in slot order (`" #%d"` at 008a9fb0).
pub fn names(records: &[&Record], stock: &str, name: &dyn Fn(u8) -> String) -> Vec<String> {
    let unnamed = |r: &Record| !r.human && name(r.player) == stock;
    let made: Vec<String> = records
        .iter()
        .map(|record| {
            let own = name(record.player);
            if !unnamed(record) {
                return own;
            }
            let before = records.iter().filter(|r| r.player < record.player && unnamed(r)).count();
            format!("{own} #{}", before + 1)
        })
        .collect();
    assert_eq!(made.len(), records.len(), "a name a record");
    assert!(records.len() <= PLAYERS_MAX, "the form's rows");
    made
}

/// The speed rating of `hot_keys` (row 20) and `clicks` (row 21) over `milliseconds`
/// (005d4269..005d429b): the time as `u64 × 0.001` stored in a float, then on the x87 stack
/// `(hot_keys as u64 × 3.0 + clicks as int) × 1000.0 / time + 0.5`, truncated by `_ftol`
/// (0053ba92). Each step rounds to the stack's 53-bit precision, which `f64` does; a time of
/// 0 divides to infinity, which `_ftol` turns into `0x80000000`.
pub fn speed_rating(hot_keys: u32, clicks: i32, milliseconds: u32) -> i32 {
    #[allow(clippy::cast_possible_truncation, reason = "stored in a float as the original")]
    let seconds = (f64::from(milliseconds) * f64::from(0.001f32)) as f32;
    let rating =
        (f64::from(hot_keys) * 3.0 + f64::from(clicks)) * 1000.0 / f64::from(seconds) + 0.5;
    let truncated = if rating.is_finite() && rating.abs() < 2_147_483_648.0 {
        #[allow(clippy::cast_possible_truncation, reason = "checked to fit")]
        let whole = rating.trunc() as i32;
        whole
    } else {
        i32::MIN
    };
    assert!(milliseconds > 0 || hot_keys > 0 || clicks != 0 || truncated == i32::MIN);
    assert!(truncated != i32::MIN || !rating.is_finite() || rating.abs() >= 2_147_483_648.0);
    truncated
}

/// A record's value in `source` and the text its bar shows when not the value
/// (`AddPostGameSummaryBar_005d23e7` prints the value with `%d` when given no text).
pub fn value(record: &Record, source: Source, basis: Basis) -> (i32, Option<String>) {
    let statistics = &record.statistics;
    let row = |id: u8| -> i32 {
        let flagged = (stats::HISTORY_FIRST..=stats::HISTORY_LAST).contains(&id);
        let found = if flagged { statistics.highest[usize::from(id)] } else { statistics.last(id) };
        i32::try_from(found).unwrap_or(i32::MAX)
    };
    let collected = || (7..=11).chain([18]).map(&row).fold(0i32, i32::wrapping_add);
    let found = match source {
        Source::Row(id) => (row(id), None),
        Source::Heroes => (row(15), Some(statistics.increases(15).to_string())),
        Source::Military => (record.score.military, None),
        Source::Economy => (record.score.economy, None),
        Source::Epochs => (record.score.epochs, None),
        Source::Holdings => (record.score.holdings, None),
        Source::Collected => (collected(), None),
        Source::Spent => {
            let left = record.stockpile.iter().fold(0i32, |sum, s| sum.wrapping_add(*s));
            let start = basis.starting.iter().fold(0i32, |sum, s| sum.wrapping_add(*s));
            (start.wrapping_sub(left).wrapping_add(collected()).max(0), None)
        }
        Source::Explored => {
            let explored = statistics.last(24);
            #[allow(clippy::cast_precision_loss, reason = "the original divides in floats")]
            let share = explored as f32 / basis.tiles.max(1) as f32 * 100.0;
            #[allow(clippy::cast_possible_truncation, reason = "a percentage")]
            let percent = share as i32;
            (row(24), Some(format!("{percent}%")))
        }
        Source::Speed => {
            let hot_keys = u32::try_from(row(20)).unwrap_or(0);
            (speed_rating(hot_keys, row(21), record.milliseconds), None)
        }
    };
    assert!(!matches!(source, Source::Spent) || found.0 >= 0, "spent is at least 0");
    assert!(found.1.is_some() || !matches!(source, Source::Heroes | Source::Explored));
    found
}

/// One record's bar: its value, its range's top (the highest point of every series in the
/// column, `UGraph + 0x58`), and whether it earns the gold star.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub value: i32,
    pub most: i32,
    pub star: bool,
}

/// The bars of `values`, a record each: the range is the highest; the star goes to every
/// record at the highest when it is not 0, or for a `fewest` column to every record at the
/// lowest (`UGraph + 0x54`), 0 included.
pub fn bars(values: &[i32], fewest: bool) -> Vec<Bar> {
    let most = values.iter().copied().max().unwrap_or(0);
    let least = values.iter().copied().min().unwrap_or(0);
    let made: Vec<Bar> = values
        .iter()
        .map(|v| {
            let star = if fewest { *v == least } else { *v == most && *v != 0 };
            Bar { value: *v, most, star }
        })
        .collect();
    assert_eq!(made.len(), values.len(), "a bar a record");
    assert!(made.iter().all(|b| b.value <= b.most), "in range");
    made
}

/// The Epoch tab's columns: from the lowest starting epoch any record shows (its epoch
/// history's second pair, 0 with fewer; at most 14 to begin with) to the highest epoch any
/// reached (`FUN_005d3d70`, `+0x340` and `+0x344` of the form's data).
pub fn epoch_span(records: &[&Record]) -> (u32, u32) {
    let mut first = 14u32;
    let mut last = 0u32;
    for record in records {
        let history = record.statistics.epoch_history();
        let start = if history.len() < 2 { 0 } else { history[1].value };
        first = first.min(start);
        last = last.max(record.statistics.highest[usize::from(stats::EPOCH)]);
    }
    assert!(first <= 14, "a start");
    assert!(records.is_empty() || first <= last || last < 14, "a span");
    (first, last)
}

/// When `record` reached `epoch`, as `h:mm:ss` (`"%d:%.2d:%.2d"`), from its epoch history's
/// last pair of that value once compacted (`CompactEpochHistory` 0055e022, which the score
/// reads too) **[likely: `UGraph::PruneGraph` is not read]**; none when it never did.
pub fn epoch_time(record: &Record, epoch: u32) -> Option<String> {
    let (pairs, count, _) = game::score::compact_epochs(record.statistics.epoch_history());
    let found = pairs[..count].iter().rev().find(|p| p.value == epoch)?;
    let ms = found.milliseconds;
    let (hours, minutes, seconds) = (ms / 3_600_000, ms % 3_600_000 / 60_000, ms % 60_000 / 1000);
    let text = format!("{hours}:{minutes:02}:{seconds:02}");
    assert!(minutes < 60 && seconds < 60, "a clock");
    assert!(count >= 1, "a pair at least");
    Some(text)
}

/// A graph's x value as the line graph's axis prints it (`EEUIPGSLineGraph::FormatXValues`
/// 0065efa2): the value in milliseconds, under 1 taken as 1, rounded to an integer by
/// `_ftol` (0053ba92, to nearest) and printed as `%d:%02d` of its whole minutes and the
/// seconds past them (`FUN_00546433`, which divides by 60000 and 1000).
pub fn time_label(milliseconds: f32) -> String {
    assert!(!milliseconds.is_nan(), "a number");
    let taken = if milliseconds < 1.0 { 1.0 } else { milliseconds };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a graph's time")]
    let rounded = taken.round_ties_even().min(u32::MAX as f32) as u32;
    let text = format!("{}:{:02}", rounded / 60_000, rounded % 60_000 / 1000);
    assert!(text.len() >= 4, "minutes, a colon and two digits");
    text
}

/// The graphs Next Graph steps through, in order, and the one the form opens on: Army Size
/// (row 13), Citizen Count (14) and Total Population (graph 23, the two combined). The Next
/// Graph event (005d4ec1, read from the disassembly; Ghidra made no function of it) selects
/// graph 13, 14 or 23 by its counter `DAT_00941388` (0, 1, 2) and steps the counter on modulo
/// 3; the form's opening clears the counter and `FUN_005d3d70` selects graph 23.
pub const GRAPHS: [u8; 3] = [stats::MOVERS, stats::CITIZENS, TOTAL_POPULATION];
/// The combined graph (`Language.dll` 0x79f7, "Total Population").
pub const TOTAL_POPULATION: u8 = 23;
/// A graph's row's name (`0x79e0 +` the row) and the words after it in its title, "Over Time",
/// and under its x axis, "Game Time (minutes:seconds)" (`FUN_005d3d70`: the title
/// `"%s %s"` of the first two, the axes the row's name and the third).
pub const ROW_NAMES: u32 = 0x79e0;
pub const OVER_TIME: u32 = 0x7a01;
pub const GAME_TIME: u32 = 0x7a02;
const _: () = assert!(GRAPHS[0] == 13 && GRAPHS[1] == 14, "army and citizens");

/// Rows 13 and 14 of each player as the game reports them, for the time line: the original's
/// pairs (`EEPlayerStatistics`, which append on these rows), as `AddGraphSeries` (0065eee5)
/// turns them into points: (game milliseconds, value), a point at the last one's time
/// replacing it. The world keeps only the latest value, so the app takes the rows after each
/// frame's ticks and adds a point when one changed **[port: a report that leaves the value as
/// it was, and a value between two in one frame, add no point; a game loaded from a save
/// starts afresh]**. Presentation only: the world is read, never written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    /// Slot `n + 1`'s points of rows 13 and 14, each with the tick it was taken at.
    pub points: Vec<[Vec<Taken>; 2]>,
    /// The tick of the last sample.
    pub tick: Option<u32>,
}

/// A point of [`History`]: the tick it was taken at, and its game milliseconds and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub tick: u32,
    pub x: i32,
    pub y: i32,
}

/// The most points a row keeps, past which the last is replaced **[port: the original's vector
/// has no bound]**.
pub const POINTS_MAX: usize = 1 << 16;

impl History {
    /// Takes the rows of `world` once a tick: a point for each of rows 13 and 14 that changed,
    /// after the cleared row's (0, 0). Returns whether it took a sample.
    pub fn sample(&mut self, world: &game::world::World<'_>) -> bool {
        let tick = world.tick();
        if self.tick == Some(tick) {
            return false;
        }
        let x = i32::try_from(world.game_milliseconds()).unwrap_or(i32::MAX);
        self.points.resize_with(PLAYERS_MAX, Default::default);
        for (slot, rows) in self.points.iter_mut().enumerate() {
            let player = u8::try_from(slot + 1).expect("a few players");
            let Some(found) = world.player(player) else { continue };
            for (kept, row) in rows.iter_mut().zip(&GRAPHS[..2]) {
                let y = i32::try_from(found.statistics.last[usize::from(*row)]).unwrap_or(i32::MAX);
                if kept.is_empty() {
                    kept.push(Taken { tick, x: 0, y: 0 });
                }
                if kept.last().is_some_and(|last| last.y != y) {
                    let at_once = kept.last().is_some_and(|last| last.x == x);
                    if at_once || kept.len() >= POINTS_MAX {
                        kept.pop();
                    }
                    kept.push(Taken { tick, x, y });
                }
            }
        }
        self.tick = Some(tick);
        assert_eq!(self.points.len(), PLAYERS_MAX, "a player a slot");
        assert!(self.points.iter().flatten().all(|k| k.len() <= POINTS_MAX), "bounded rows");
        true
    }

    /// Forgets what was taken from `tick` on, as the game goes back there: all of it as a game
    /// begins again (`EEStatisticsHistory::Reset` 0055e261).
    pub fn back_to(&mut self, tick: u32) {
        for kept in self.points.iter_mut().flatten() {
            kept.retain(|t| t.tick < tick);
        }
        self.tick = None;
        assert!(self.points.iter().flatten().flatten().all(|t| t.tick < tick), "none from later");
        assert!(self.tick.is_none(), "the next frame samples");
    }

    /// Slot `index + 1`'s points of row `row` (13 or 14).
    pub fn row(&self, index: usize, row: u8) -> &[Taken] {
        assert!(index < PLAYERS_MAX, "a listed player");
        let at = GRAPHS[..2].iter().position(|r| *r == row).expect("row 13 or 14");
        let kept = self.points.get(index).map_or(&[][..], |rows| rows[at].as_slice());
        assert!(kept.windows(2).all(|w| w[0].x <= w[1].x), "in time order");
        kept
    }
}

/// A record's line on the time line: its player, its colour, and the last values of rows 13
/// and 14 in the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub player: u8,
    pub colour: u32,
    pub last: [u32; 2],
}

/// The time line's graph `graph` (13, 14 or 23) for `records` (in the form's order) as
/// `FUN_005d3d70` makes it: a series a record from its row's points ([`History`]), titled and
/// pruned; graph 23 the two combined, each series given its record's colour again. `string`
/// reads the language library; `shown` is the check boxes' bits.
///
/// Every line runs to `end`, the game's milliseconds as it ended: the record's builder reports
/// rows 14 and 13 of each listed player again with their last values at the clock then
/// (`FUN_0052f853`, the calls of 0055dcd3 and 0055dc0d as it orders the records), and a report
/// on these rows appends. A player beaten or gone earlier is listed and closed there too.
pub fn time_line(
    (history, graph, end): (&History, u8, u32),
    records: &[Line],
    shown: u16,
    string: &dyn Fn(u32) -> String,
) -> crate::line_graph::Graph {
    assert!(GRAPHS.contains(&graph), "a graph Next Graph reaches");
    let whole = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    let of_row = |at: usize| {
        let row = GRAPHS[at];
        let series = records.iter().enumerate().map(|(index, &Line { player, colour, last })| {
            let mut series = crate::line_graph::Series::new(colour);
            series.shown = shown & 1 << index != 0;
            let slot = usize::from(player).saturating_sub(1).min(PLAYERS_MAX - 1);
            for taken in history.row(slot, row) {
                series.add((taken.x, taken.y));
            }
            series.add((whole(end), whole(last[at])));
            series
        });
        let mut made = crate::line_graph::Graph { series: series.collect(), ..Default::default() };
        made.prune();
        made
    };
    let mut made = if graph == TOTAL_POPULATION {
        let mut total = of_row(0).combine(&of_row(1));
        for (index, (series, line)) in total.series.iter_mut().zip(records).enumerate() {
            series.colour = line.colour;
            series.shown = shown & 1 << index != 0;
        }
        total
    } else {
        of_row(usize::from(graph - GRAPHS[0]))
    };
    let name = string(ROW_NAMES + u32::from(graph));
    made.title = format!("{} {}", name, string(OVER_TIME));
    made.x_name = string(GAME_TIME);
    made.y_name = name;
    assert_eq!(made.series.len(), records.len(), "a series a record");
    assert!(!made.title.is_empty(), "a title");
    made
}

/// The open summary: the tab shown and the statistic the graph draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub group: i32,
    /// The graph shown (13, 14 or 23) and Next Graph's counter (`DAT_00941388`).
    pub graph: u8,
    pub next: u8,
    /// The world's `+0x10e` (`DAT_0091840e`), which the end's record sets for a scenario's or a
    /// campaign's game (0052f910) and clears when more than one person is listed (005305b9): no
    /// Economy tab.
    pub alone: bool,
}

/// The form's title control ("PGS Main Title") **[likely: the control `UIForm::SetTitle` fills,
/// the only large centred label]**, and the strings the tabs' handlers join into it with
/// `"%s %s %s"` (005d2c27 and its kin): 0x7a00, 0x7a31 and the tab's own, by tab 1 to 7.
pub const TITLE: u32 = 959;
pub const TITLE_STRINGS: (u32, u32) = (0x7a00, 0x7a31);
pub const TAB_STRINGS: [u32; 7] = [0x7a05, 0x7a06, 0x7a07, 0x7a08, 0x7a09, 0x7a0a, 0x7a0c];

/// The title of tab `group` (1 to 7) from `string`, which reads the language library.
pub fn title(group: i32, string: impl Fn(u32) -> String) -> String {
    assert!((1..=7).contains(&group), "a tab's group");
    let tab = TAB_STRINGS[usize::try_from(group - 1).expect("a tab")];
    let text = format!("{} {} {}", string(TITLE_STRINGS.0), string(TITLE_STRINGS.1), string(tab));
    assert!(text.len() >= 2, "three words and their spaces");
    text
}

impl Screen {
    /// The summary as `EEUIEPGSEOpen::ProcessEvent` 005d342a opens it: on the tab `last` shown, 1
    /// to 7, the option Last Open Post Game Stats Page (`DAT_00919440`, held to that range at
    /// 005d3b0b), which each tab's handler sets (005d2c27 and its siblings;
    /// `crate::kept_options`); or on the Summary tab when that was Economy and the game is one
    /// person's scenario (005d3b23), the graph on the first row counted.
    pub fn open(alone: bool, last: u32) -> Screen {
        let last = i32::try_from(last.clamp(1, 7)).expect("seven tabs");
        let group = if alone && last == ECONOMY_GROUP { 1 } else { last };
        assert!(!alone || group != ECONOMY_GROUP, "a tab it has");
        let screen = Screen { group, alone, ..Screen::new() };
        assert_eq!(screen.graph, TOTAL_POPULATION, "the combined graph");
        screen
    }

    /// A summary on the Summary tab, the graph on Total Population (`FUN_005d3d70`).
    pub fn new() -> Screen {
        Screen { group: 1, graph: TOTAL_POPULATION, next: 0, alone: false }
    }

    /// The tab showing, 1 to 7, as the option keeps it.
    pub fn tab(&self) -> u32 {
        assert!((1..=7).contains(&self.group), "a tab's group");
        self.group.unsigned_abs()
    }

    /// The form the summary shows: [`ALONE_FORM`] in one person's scenario.
    pub fn form(&self) -> i32 {
        let form = if self.alone { ALONE_FORM } else { SUMMARY_FORM };
        assert!((1..=7).contains(&self.group), "a tab's group");
        assert!(form.abs() == SUMMARY_FORM, "the summary either way");
        form
    }

    /// Acts on a click on `control`: a tab shows its group, Next Graph steps the graph to the
    /// next of [`GRAPHS`] by its counter. Returns whether Exit was clicked.
    pub fn click(&mut self, control: u32) -> bool {
        if let Some(at) = TABS.iter().position(|t| *t == control) {
            self.group = i32::try_from(at).expect("seven tabs") + 1;
        }
        if control == NEXT_GRAPH {
            self.graph = GRAPHS[usize::from(self.next % 3)];
            self.next = (self.next + 1) % 3;
        }
        assert!((1..=7).contains(&self.group), "a tab's group");
        assert!(GRAPHS.contains(&self.graph) && self.next < 3, "a graph Next Graph reaches");
        control == EXIT
    }
}

/// The series the time line draws, a bit a listed record (the check box of the same number),
/// from each box's state as `checked` reports it: a box the form does not have counts checked.
pub fn series_shown(checked: impl Fn(u32) -> Option<bool>) -> u16 {
    let mut shown = 0u16;
    for number in 0..PLAYERS_MAX_U8 {
        if checked(PLAYER_BOXES + 2 * u32::from(number)).unwrap_or(true) {
            shown |= 1 << number;
        }
    }
    assert!(u32::from(shown).count_ones() <= u32::from(PLAYERS_MAX_U8), "a bit a box");
    assert!(shown == u16::MAX || (0..16).any(|n| checked(PLAYER_BOXES + 2 * n) == Some(false)));
    shown
}

/// The team numbers' control type and first form index.
const TEAM_CONTROL: i32 = 20;
const TEAM_INDEXES: i32 = 0x5ec;

/// The summary form's control layouts by `dbuicontrols` position, which the form's own drawing
/// does not place: the graph, the players' names, the bars; and the gold star's picture
/// (`textures\gold star`, which `AddPostGameSummaryBar_005d23e7` loads for a starred bar).
#[derive(Clone, Debug, Default)]
pub struct Layouts {
    pub by_position: std::collections::BTreeMap<u32, view::layout::Layout>,
    /// The team numbers' boxes, by the row from 0 (type 20, form indexes 0x5ec to 0x5fb).
    pub teams: std::collections::BTreeMap<u32, view::layout::Layout>,
    pub star: Option<(u32, u32, Vec<u32>)>,
}

impl Layouts {
    /// Form 25's controls from the user's `dbuicontrols`; none when it cannot be read.
    pub fn load(root: &std::path::Path) -> Layouts {
        use db::generated::dbuicontrols::{RECORD_BYTES, Row};
        let bytes = std::fs::read(root.join("game/data/db/dbuicontrols.dat")).unwrap_or_default();
        let mut by_position = std::collections::BTreeMap::new();
        let mut teams = std::collections::BTreeMap::new();
        if let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) {
            for position in 0..table.count().min(1 << 16) {
                let Some(row) = table.record(position).and_then(Row::new) else { continue };
                if row.form_id() == SUMMARY_FORM {
                    by_position.insert(position, crate::hud::layout_of_control(&row));
                    let team = row.form_index().wrapping_sub(TEAM_INDEXES);
                    if row.control_type() == TEAM_CONTROL && (0..16).contains(&team) {
                        let team = team.unsigned_abs();
                        teams.insert(team, crate::hud::layout_of_control(&row));
                    }
                }
            }
        }
        assert!(by_position.len() < 1 << 12, "a form's controls");
        assert!(by_position.keys().all(|p| *p < 1 << 16), "positions in the table");
        let star = crate::scene::picture(&root.join("game/data/textures/gold star.sst"));
        assert!(star.as_ref().is_none_or(|s| s.2.len() == (s.0 * s.1) as usize), "every texel");
        assert!(teams.len() <= PLAYERS_MAX, "a box a row");
        Layouts { by_position, teams, star }
    }
}

/// Where a starred bar's star lies (`AddPostGameSummaryBar_005d23e7`, 005d2723): a square the
/// bar's height at its left, over it **[likely: the bitmap's rectangle is built from the
/// bar's top and left and its height; which of the two rectangles it is given places it is not
/// settled]**.
pub fn star_place(bar: view::layout::Rectangle) -> view::layout::Rectangle {
    let side = bar.bottom - bar.top;
    let place = view::layout::Rectangle { right: bar.left + side, ..bar };
    assert!(side >= 0.0 || !side.is_finite(), "a bar's height");
    assert!((place.right - place.left - side).abs() < 1e-3 || !side.is_finite(), "square");
    place
}

/// The filled part of the bar `at`, none of it when the value is 0: `share` of the control's
/// width from its left (`UIStatusBar::SetCurrentRangeValue` 1007b48e, at least a pixel), then
/// drawn in by the border on each side (`UIStatusBar::CopyData` 1007b24f).
pub fn bar_filled(at: view::layout::Rectangle, share: f32) -> Option<view::layout::Rectangle> {
    assert!((0.0..=1.0).contains(&share), "a share of the most");
    assert!(at.right >= at.left && at.bottom >= at.top, "a bar");
    let wide = (at.right - at.left) * share;
    let wide = if share > 0.0 { wide.max(1.0) } else { wide };
    let filled = view::layout::Rectangle {
        left: at.left + BAR_BORDER,
        top: at.top + BAR_BORDER,
        right: at.left + wide - BAR_BORDER,
        bottom: at.bottom - BAR_BORDER,
    };
    (filled.right > filled.left && filled.bottom > filled.top).then_some(filled)
}

/// Shows the check boxes of the first `listed` rows and hides the rest: the form opens with all
/// sixteen hidden (`HideAllPageControls` 005d3c95) and each record shows its own (`ShowName`
/// 005d4d29).
pub fn show_boxes(widgets: &crate::widgets::Widgets, listed: usize) {
    assert!(listed <= usize::from(PLAYERS_MAX_U8), "a row a player");
    for row in 0..PLAYERS_MAX_U8 {
        let position = PLAYER_BOXES + 2 * u32::from(row);
        let found = widgets.set_hidden(position, usize::from(row) >= listed);
        assert!(found || widgets.items().is_empty(), "the form has a box a row");
    }
}

#[cfg(test)]
mod tests {
    /// A bar's filled part is its share of the whole width less a pixel of border all round,
    /// and nothing at 0 or when the border leaves nothing.
    #[test]
    fn a_bar_fills_inside_its_border() {
        let at = view::layout::Rectangle { left: 10.0, top: 20.0, right: 110.0, bottom: 40.0 };
        let half = super::bar_filled(at, 0.5).unwrap();
        assert_eq!((half.left, half.right, half.top, half.bottom), (11.0, 59.0, 21.0, 39.0));
        assert_eq!(super::bar_filled(at, 1.0).unwrap().right, 109.0, "the border stays");
        assert!(super::bar_filled(at, 0.0).is_none() && super::bar_filled(at, 0.01).is_none());
    }

    /// The time line shows a record's line while the check box of its number is checked; a
    /// box the form lacks counts checked.
    #[test]
    fn the_check_boxes_choose_the_lines() {
        assert_eq!(super::series_shown(|_| None), u16::MAX, "every line without boxes");
        let unchecked = [super::PLAYER_BOXES + 2, super::PLAYER_BOXES + 30];
        let shown = super::series_shown(|p| Some(!unchecked.contains(&p)));
        assert_eq!(shown, !(1u16 << 1 | 1 << 15), "the second and the sixteenth hidden");
    }

    /// The bars' range is the highest value, and the star goes to whoever reached it, unless
    /// that is 0; in a "lost" column it goes to the fewest, 0 included.
    #[test]
    fn the_highest_value_earns_the_star() {
        let bars = super::bars(&[3, 7, 7, 0], false);
        assert!(bars.iter().all(|b| b.most == 7), "one range");
        let starred: Vec<bool> = bars.iter().map(|b| b.star).collect();
        assert_eq!(starred, [false, true, true, false]);
        assert!(super::bars(&[0, 0], false).iter().all(|b| !b.star), "no star at 0");
        let lost: Vec<bool> = super::bars(&[3, 0, 5], true).iter().map(|b| b.star).collect();
        assert_eq!(lost, [false, true, false], "the fewest lost");
    }

    /// The columns follow the fillers: the Summary's score parts, Military's rows 3, 4, 2, 1,
    /// 5 and 13 with the two "lost" columns starred for the fewest, and Society's heroes from
    /// row 15 with its rises as the text.
    #[test]
    fn the_columns_read_the_record() {
        assert_eq!(super::columns_of(1)[0].source, Source::Military);
        let fewest: Vec<u32> =
            super::MILITARY.iter().filter(|c| c.fewest).map(|c| c.first).collect();
        assert_eq!(fewest, [982, 1014], "form indexes 0x42 and 0x62");
        let mut statistics = game::statistics::Statistics::EMPTY;
        for value in [1, 2, 1, 3] {
            statistics.report(15, value, 0);
        }
        statistics.report(7, 500, 0);
        statistics.report(18, 40, 0);
        let score =
            game::score::Score { military: 0, economy: 0, epochs: 0, holdings: 0, total: 0 };
        let record = &game::score::Record {
            player: 1,
            score,
            result: 0,
            human: true,
            viewer: true,
            stockpile: [60, 0, 0, 0, 0],
            milliseconds: 60_000,
            statistics,
        };
        let basis = Basis { starting: [100, 0, 0, 0, 0], tiles: 100 };
        assert_eq!(super::value(record, Source::Heroes, basis), (3, Some("3".into())));
        assert_eq!(super::value(record, Source::Collected, basis).0, 540, "food and tribute");
        assert_eq!(super::value(record, Source::Spent, basis).0, 100 - 60 + 540);
        assert_eq!(super::value(record, Source::Explored, basis).1.as_deref(), Some("0%"));
        assert_eq!(super::value(record, Source::Speed, basis).0, 0, "no keys, no clicks");
    }

    /// The speed rating is three per hot key and one per click a thousand seconds, rounded by
    /// adding a half and truncating (005d4269): 10 hot keys and 20 clicks in a minute make
    /// 50 000 / 60 + 0.5, so 833; a game of no time divides to `_ftol`'s overflow value.
    #[test]
    fn the_speed_rating_follows_the_expression() {
        assert_eq!(super::speed_rating(10, 20, 60_000), 833);
        assert_eq!(super::speed_rating(0, 0, 60_000), 0);
        assert_eq!(super::speed_rating(1, 0, 6_000), 500, "3000 / 6 + 0.5");
        assert_eq!(super::speed_rating(1, 0, 0), i32::MIN);
    }

    /// The axis prints milliseconds as minutes and seconds, a value under 1 as 1 (0065efa2).
    #[test]
    fn the_axis_prints_minutes_and_seconds() {
        assert_eq!(super::time_label(0.0), "0:00");
        assert_eq!(super::time_label(0.5), "0:00", "under 1 is 1 millisecond");
        assert_eq!(super::time_label(59_999.0), "0:59");
        assert_eq!(super::time_label(60_000.0), "1:00");
        assert_eq!(super::time_label(3_725_000.0), "62:05", "minutes do not wrap at the hour");
        assert_eq!(super::time_label(1499.5), "0:01", "to nearest, ties to even");
    }

    /// The tabs choose their groups; the graph opens on Total Population and Next Graph
    /// (005d4ec1) steps Army Size, Citizen Count, Total Population, round again; Exit leaves.
    #[test]
    fn tabs_and_the_graph_follow_clicks() {
        let mut screen = super::Screen::new();
        assert_eq!(screen.group, 1);
        assert!(!screen.click(super::TABS[2]));
        assert_eq!(screen.group, 3, "Military shows group 3");
        assert_eq!(screen.graph, 23, "the combined graph first");
        let mut seen = Vec::new();
        for _ in 0..4 {
            screen.click(super::NEXT_GRAPH);
            seen.push(screen.graph);
        }
        assert_eq!(seen, [13, 14, 23, 13], "the counter's three graphs");
        assert!(screen.click(super::EXIT), "Exit leaves");
    }

    use super::{Basis, Source};
    type Statistics = game::statistics::Statistics;
    type Record = game::score::Record;
    type Score = game::score::Score;

    fn record(statistics: Statistics, stockpile: [i32; 5]) -> Record {
        let score = Score { military: 11, economy: 22, epochs: 33, holdings: 44, total: 110 };
        Record {
            player: 1,
            score,
            result: 0,
            human: true,
            viewer: true,
            stockpile,
            milliseconds: 60_000,
            statistics,
        }
    }

    const BASIS: Basis = Basis { starting: [10, 0, 0, 0, 0], tiles: 100 };

    /// Every line of the time line runs to the game's end: a player whose rows stopped changing
    /// (or who never had any) is closed at the end with its last values, as the record's
    /// builder reports them there (0052f853), on both rows' graphs and the combined one.
    #[test]
    fn every_line_runs_to_the_end() {
        let taken = |x: i32, y: i32| super::Taken { tick: x.unsigned_abs() / 50, x, y };
        let mut history = super::History::default();
        history.points.resize_with(super::PLAYERS_MAX, Default::default);
        history.points[0] =
            [vec![taken(0, 0), taken(1000, 4), taken(9000, 7)], vec![taken(0, 0), taken(2000, 5)]];
        history.points[1] =
            [vec![taken(0, 0), taken(1000, 3), taken(4000, 0)], vec![taken(0, 0), taken(1000, 6)]];
        let line = |player, last| super::Line { player, colour: u32::from(player), last };
        let records = [line(1, [7, 5]), line(2, [0, 6]), line(3, [0, 0])];
        let string = |id: u32| format!("{id:#x}");
        let ends = |graph| {
            let made = super::time_line((&history, graph, 10_000), &records, u16::MAX, &string);
            assert_eq!(made.bounds().unwrap().1, 10_000, "the graph ends with the game");
            made.series.iter().map(|s| *s.points.last().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(ends(super::GRAPHS[0]), [(10_000, 7), (10_000, 0), (10_000, 0)]);
        assert_eq!(ends(super::GRAPHS[1]), [(10_000, 5), (10_000, 6), (10_000, 0)]);
        assert_eq!(ends(super::TOTAL_POPULATION), [(10_000, 12), (10_000, 6), (10_000, 0)]);
        // A change on the last tick is the closing point itself, not a second one there.
        let last = super::time_line((&history, 13, 9000), &records[..1], 1, &string);
        assert_eq!(last.series[0].points, [(0, 0), (1000, 4), (9000, 7)]);
    }

    /// Computers with the stock name are numbered in slot order whatever their rank; a person
    /// and a computer with a name of its own keep theirs (0052fa17).
    #[test]
    fn unnamed_computers_are_numbered_by_slot() {
        let of =
            |player: u8, human: bool| Record { player, human, ..record(Statistics::EMPTY, [0; 5]) };
        let records = [of(4, false), of(1, true), of(2, false), of(3, false)];
        let name = |player: u8| if player == 3 { "Napoleon" } else { "Computer Player" }.to_owned();
        let records: Vec<&Record> = records.iter().collect();
        assert_eq!(
            super::names(&records, "Computer Player", &name),
            ["Computer Player #2", "Computer Player", "Computer Player #1", "Napoleon"],
        );
    }

    /// The Summary tab's four columns are the score's parts (`FUN_005d3d70`): military,
    /// economy, epochs and holdings, read from the record's score and not from a row.
    #[test]
    fn the_summary_tab_reads_the_score() {
        let record = record(Statistics::EMPTY, [0; 5]);
        for (source, expected) in [
            (Source::Military, 11),
            (Source::Economy, 22),
            (Source::Epochs, 33),
            (Source::Holdings, 44),
        ] {
            assert_eq!(super::value(&record, source, BASIS), (expected, None), "{source:?}");
        }
    }

    /// A row's bar is its latest value, except rows 12 to 16 (epoch, largest army, villagers,
    /// family eight, wonders), whose reports append and whose bar is the highest point.
    #[test]
    fn a_row_is_its_latest_or_for_the_history_rows_its_highest() {
        let mut statistics = Statistics::EMPTY;
        for amount in [10, 4] {
            statistics.report(game::statistics::UNITS_KILLED, amount, 0);
            statistics.report(game::statistics::CITIZENS, amount + 5, 0);
        }
        let record = record(statistics, [0; 5]);
        let killed = super::value(&record, Source::Row(game::statistics::UNITS_KILLED), BASIS);
        assert_eq!(killed.0, 4, "the latest, 4, not the 10 before");
        let villagers = super::value(&record, Source::Row(game::statistics::CITIZENS), BASIS);
        assert_eq!(villagers.0, 15, "the highest, 15, not the 9 now");
    }

    /// Spent is what was started with, less what is left, plus what was collected, and never
    /// below 0; collected is rows 7 to 11 and 18 (tribute received), not row 12 or 17.
    #[test]
    fn spent_is_never_negative_and_collected_counts_the_gathered_rows() {
        let mut statistics = Statistics::EMPTY;
        statistics.report(8, 30, 0);
        statistics.report(game::statistics::TRIBUTE_RECEIVED, 40, 0);
        statistics.report(game::statistics::TRIBUTE_SENT, 1000, 0);
        let rich = record(statistics, [500, 0, 0, 0, 0]);
        assert_eq!(super::value(&rich, Source::Collected, BASIS).0, 70);
        assert_eq!(super::value(&rich, Source::Spent, BASIS).0, 0, "10 - 500 + 70 is below 0");
        let poor = record(statistics, [20, 0, 0, 0, 0]);
        assert_eq!(super::value(&poor, Source::Spent, BASIS).0, 60, "10 - 20 + 70");
    }

    /// The map explored shows as a percentage of the map's tiles truncated, and a map of no
    /// tiles is taken as one (`max(1)`), as the filler divides.
    #[test]
    fn explored_shows_the_share_of_the_map() {
        let mut statistics = Statistics::EMPTY;
        statistics.report(game::statistics::TILES_EXPLORED, 25, 0);
        let record = record(statistics, [0; 5]);
        assert_eq!(super::value(&record, Source::Explored, BASIS), (25, Some("25%".into())));
        let third = Basis { tiles: 75, ..BASIS };
        assert_eq!(super::value(&record, Source::Explored, third).1.as_deref(), Some("33%"));
        let none = Basis { tiles: 0, ..BASIS };
        assert_eq!(super::value(&record, Source::Explored, none).1.as_deref(), Some("2500%"));
    }

    /// A speed rating beyond what an `int` holds is `_ftol`'s overflow value, as a game of no
    /// time is; a long game of nothing is 0; the rating reads rows 20 and 21 of the record.
    #[test]
    fn the_speed_rating_overflows_as_ftol_does() {
        assert_eq!(super::speed_rating(u32::MAX, i32::MAX, 1), i32::MIN);
        assert_eq!(super::speed_rating(0, 0, 0), i32::MIN, "0 / 0 is not a number");
        assert_eq!(super::speed_rating(0, 0, u32::MAX), 0);
        let mut statistics = Statistics::EMPTY;
        statistics.report(game::statistics::CLICKS, 10, 0);
        statistics.report(game::statistics::SELECTIONS, 20, 0);
        assert_eq!(super::value(&record(statistics, [0; 5]), Source::Speed, BASIS).0, 833);
    }

    /// With no records the range is 0 and there is nothing to star; a column of negative
    /// numbers still stars its highest, and a "lost" column of equal values stars every one.
    #[test]
    fn the_bars_at_the_edges() {
        assert!(super::bars(&[], false).is_empty());
        assert!(super::bars(&[], true).is_empty());
        let negative = super::bars(&[-2, -5], false);
        assert_eq!(negative.iter().map(|b| b.most).collect::<Vec<_>>(), [-2, -2]);
        assert_eq!(negative.iter().map(|b| b.star).collect::<Vec<_>>(), [true, false]);
        assert!(super::bars(&[4, 4, 4], true).iter().all(|b| b.star), "everyone lost the fewest");
        assert!(super::bars(&[4, 4, 4], false).iter().all(|b| b.star), "everyone reached the most");
    }

    /// The tabs' columns are 16 value controls apart or more, none shared between columns,
    /// and the Time Line and the Epoch tabs, which are drawn otherwise, have none.
    #[test]
    fn the_columns_are_laid_out_without_overlap() {
        let mut spans = Vec::new();
        for group in [1, 3, 4, 6, 7] {
            let columns = super::columns_of(group);
            assert!(!columns.is_empty(), "group {group}");
            spans.extend(columns.iter().map(|c| (c.first, c.first + 16)));
        }
        assert_eq!(spans.len(), 4 + 6 + 7 + 6 + 4);
        spans.sort_unstable();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "no two columns share a control");
        for group in [0, super::TIME_LINE, super::EPOCH_GROUP, 8, -1] {
            assert!(super::columns_of(group).is_empty(), "group {group}");
        }
    }

    /// In one person's scenario (`DAT_0091840e`) the summary opens on the Summary tab when the
    /// last one ended on Economy, which it has not; any other tab is kept, as everywhere else.
    #[test]
    fn one_person_s_scenario_opens_without_economy() {
        let mut screen = super::Screen::new();
        for (tab, alone, opened) in [(3, false, 4), (3, true, 1), (5, true, 6)] {
            screen.click(super::TABS[tab]);
            let open = super::Screen::open(alone, screen.tab());
            assert_eq!((open.group, open.alone), (opened, alone));
            assert_eq!(open.form() == super::ALONE_FORM, alone);
        }
    }

    /// Each of the seven tabs' radio buttons shows its own group, 1 to 7, in order; a click on
    /// any other control changes nothing and does not exit; Next Graph steps the graph alone.
    #[test]
    fn every_tab_shows_its_group_and_other_clicks_change_nothing() {
        let mut screen = super::Screen::new();
        for (at, tab) in super::TABS.iter().enumerate() {
            assert!(!screen.click(*tab));
            assert_eq!(screen.group, i32::try_from(at).unwrap() + 1);
        }
        assert_eq!(super::TABS[1], 951, "the Time Line is the second tab");
        let before = screen;
        assert!(!screen.click(12345));
        assert_eq!(screen, before);
        screen.click(super::NEXT_GRAPH);
        assert_eq!(screen.graph, 13, "Army Size after the combined graph");
        assert_eq!(screen.group, before.group, "Next Graph leaves the tab");
    }

    /// The title joins the form's two strings with the tab's, as `%s %s %s`.
    #[test]
    fn the_title_names_the_tab() {
        let string = |id: u32| format!("<{id:x}>");
        assert_eq!(super::title(1, string), "<7a00> <7a31> <7a05>");
        assert_eq!(super::title(7, string), "<7a00> <7a31> <7a0c>", "Misc skips 0x7a0b");
        let tabs: std::collections::BTreeSet<u32> = super::TAB_STRINGS.into_iter().collect();
        assert_eq!(tabs.len(), 7, "a string a tab");
    }

    /// A tab's click is what the next opening takes (`DAT_00919440`), a number that is no tab's
    /// held to the nearest; a screen made by `new` starts on the Summary regardless.
    #[test]
    fn the_next_summary_opens_on_the_tab_last_shown() {
        let mut screen = super::Screen::new();
        assert_eq!(screen.group, 1);
        screen.click(super::TABS[4]);
        assert_eq!(super::Screen::open(false, screen.tab()).group, 5, "the Epoch tab");
        screen.click(super::TABS[0]);
        assert_eq!(super::Screen::open(false, screen.tab()).group, 1, "back on the Summary");
        assert_eq!([0, 99].map(|last| super::Screen::open(false, last).group), [1, 7]);
    }

    /// The epoch tab's times are `h:mm:ss` of the pair reached, none for an epoch never
    /// reached, and its span runs from the lowest starting epoch to the highest reached
    /// (14 and 0 with no records).
    #[test]
    fn epochs_show_when_they_were_reached() {
        let mut statistics = Statistics::EMPTY;
        statistics.report(game::statistics::EPOCH, 1, 10_000);
        statistics.report(game::statistics::EPOCH, 2, 3_725_000);
        statistics.report(game::statistics::EPOCH, 3, 4_000_000);
        let record = record(statistics, [0; 5]);
        assert_eq!(super::epoch_time(&record, 2).as_deref(), Some("1:02:05"));
        assert_eq!(super::epoch_time(&record, 1).as_deref(), Some("0:00:10"));
        assert_eq!(super::epoch_time(&record, 9), None);
        assert_eq!(super::epoch_span(&[&record]), (1, 3));
        assert_eq!(super::epoch_span(&[]), (14, 0));
    }

    /// The gold star sits in a square of the bar's height at the bar's left.
    #[test]
    fn the_star_is_a_square_at_the_bars_left() {
        let bar = view::layout::Rectangle { left: 10.0, top: 20.0, right: 100.0, bottom: 50.0 };
        let place = super::star_place(bar);
        assert_eq!(place, view::layout::Rectangle { right: 40.0, ..bar });
    }

    /// With three rows listed, only the first three boxes take a click, and none has a caption.
    #[test]
    fn only_listed_players_have_boxes() {
        use super::{PLAYER_BOXES, PLAYERS_MAX_U8, SUMMARY_FORM, show_boxes};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(widgets) = crate::widgets::Widgets::load(&root, SUMMARY_FORM) else {
            eprintln!("no game data; skipping");
            return;
        };
        let screen =
            (view::layout::Rectangle { left: 0.0, top: 0.0, right: 800.0, bottom: 600.0 }, false);
        show_boxes(&widgets, 3);
        for row in 0..PLAYERS_MAX_U8 {
            let position = PLAYER_BOXES + 2 * u32::from(row);
            let item = widgets.items().iter().find(|w| w.position == position).unwrap();
            assert!(item.caption.is_empty(), "no placeholder beside a box");
            let place = item.layout.pixels(&screen.0, screen.1);
            #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
            let (x, y) = (place.left as i32 + 3, place.top as i32 + 3);
            let button = platform::Button::Left;
            let click = [
                platform::Event::MouseDown { button, x, y },
                platform::Event::MouseUp { button, x, y },
            ];
            assert_eq!(widgets.click(&click, screen).len(), usize::from(row < 3), "row {row}");
        }
    }
}
