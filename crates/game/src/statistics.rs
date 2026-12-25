//! A player's statistics (`EEPlayerStatistics`, at `EEPlayer+0x4a8`; `notes/players.md` 8):
//! 31 rows, each a running value the game raises, lowers or sets as things happen (resources
//! gathered, units killed and lost, wonders held, the epoch, tributes). The end-game summary
//! reads them, and scenario triggers compare their latest values (player attributes 31 and up,
//! `GetPlayerAttribute_005aacc4` → `EEPlayerStatistics::GetLastValue` 0055dcd3), so they are
//! simulation state: saved and checksummed.
//!
//! The original keeps each row as a vector of (value, game milliseconds) pairs with the highest
//! value beside it (`EEPlayer::ReportStatistic_0055dc0d`). A cleared row holds one (0, 0) pair
//! (`ClearStatisticHistory_0055e3da` resizes it to one); a report replaces a row's last pair,
//! except on the rows `Clear` (0055dde0) flags, 12 to 16, which append. Of those histories only
//! the epoch's is ever read (the score, `FUN_0052f853`, and the time line, `FUN_005d3d70`), and
//! of row 15 only how often it rose (`EEPlayerStatistics::CountIncreases` 0055dd02, the score
//! and `ShowTimeLine` 005d22ac). So the port keeps each row's latest value and highest, the
//! epoch's pairs, and for each flagged row the count of its rises, which is what any reader of
//! the original's vectors computes from them.

use crate::world::World;

/// Rows of a player's statistics (`EEPlayerStatistics::EEPlayerStatistics_0055db1b`: 31).
pub const STATISTIC_COUNT: usize = 31;
/// The first player attribute that reads a statistic: attribute `id + 30` is row `id`.
pub const FIRST_ATTRIBUTE: u32 = 31;

/// The rows the port keeps up, by id. Buildings and units lost are counted on the owner when
/// a unit dies (`EEComplexUnit::Kill` 005ed43f); razed and killed on the attacker's player
/// (`EEUnit::TakeDamage` 006172bc).
pub const BUILDINGS_LOST: u8 = 1;
pub const BUILDINGS_RAZED: u8 = 2;
pub const UNITS_KILLED: u8 = 3;
pub const UNITS_LOST: u8 = 4;
/// Units converted, on the converting player (`ChangeUnitOwner_00638670`).
pub const CONVERTED: u8 = 5;
/// Calamities cast (`EEUGCastCalamity::Cast_0060e411`).
pub const CALAMITIES: u8 = 6;
/// Resources delivered: food, wood, gold, stone, iron (`DeliverResources` 0062f4d3).
pub const GATHERED_FOOD: u8 = 7;
pub const GATHERED_IRON: u8 = 11;
/// The epoch (`EETechTree::AdvanceToEpoch_005bc893`, `SetEpochsFromSettings_005bc8f6`,
/// `EETechTree::ResearchTech` 005bc4b6).
pub const EPOCH: u8 = 12;
/// Units held, by kind (`FUN_0055dd66`): movers that are not of the excluded classes, citizens
/// and fishing boats, and family 8. `EEPlayer::AddUnit` raises a unit's row; a counted kill,
/// garrisoning, sinking and conversion lower it.
pub const MOVERS: u8 = 13;
pub const CITIZENS: u8 = 14;
pub const FAMILY_EIGHT: u8 = 15;
/// Wonders held (`RegisterGainedUnit_0055542d`, `UnregisterLostUnit_00559fb9`).
pub const WONDERS: u8 = 16;
/// Tribute sent and received (`EEPlayer::AddTributeStatistic_004c00d8`).
pub const TRIBUTE_SENT: u8 = 17;
pub const TRIBUTE_RECEIVED: u8 = 18;
/// Techs and epochs researched (`EETechTree::OnResearched_005bc3b1`, from
/// `EETechTreeEpoch::Research` 005bde0f and `EETechTreeNode::MarkResearched` 005bf335).
pub const TECHS_RESEARCHED: u8 = 19;
/// The person's clicks and selections: the interface raises its own player's
/// (the unit-selection hot key 005d8bf0 once it finds units, `FUN_00403aa1` as a
/// selection is sent) and reports them to every peer (0xa6, `FUN_00547365` every 2.5 to 5 s
/// when either changed), whose `Execute` (`FUN_004bb713`) reports them on the sender's rows.
/// The port's rows take the reports alone (`Action::ReportStatistics`), so every peer's agree.
/// The app counts and reports its person's (its `interface_statistics`).
pub const CLICKS: u8 = 20;
pub const SELECTIONS: u8 = 21;
/// Techs whose prerequisites all came to be met (`EETechTreeNode::SatisfyPrerequisite`
/// 005bf283).
pub const TECHS_AVAILABLE: u8 = 22;
/// Tiles explored: each first sight of a tile by the player's own sight
/// (`EEPlayer::SeeTile` 00559153, `AddOwnSight` 00559241).
pub const TILES_EXPLORED: u8 = 24;

/// Which statistic a delivered resource type raises (`DeliverResources`): food 7, wood 8,
/// stone 10, gold 9, iron 11, by type 2 to 6.
pub const GATHERED: [u8; 5] = [7, 8, 10, 9, 11];

const _: () = assert!(GATHERED[0] == GATHERED_FOOD && GATHERED[4] == GATHERED_IRON);
const _: () = assert!((TRIBUTE_RECEIVED as usize) < STATISTIC_COUNT);

/// The rows whose values the port keeps as the original does, so that triggers may read them:
/// rows 1 to 30.
/// Rows 23 and 25 to 30 have no writer but the triggers' resource effect.
pub const KEPT: u32 = (1 << STATISTIC_COUNT) - 2;

const _: () = assert!(KEPT & 1 == 0, "row 0 is never written");
const _: () = assert!(KEPT & (1 << CLICKS) != 0 && KEPT & (1 << SELECTIONS) != 0, "reported");
const _: () = assert!(KEPT & (1 << TILES_EXPLORED) != 0 && KEPT & (1 << TRIBUTE_RECEIVED) != 0);
const _: () = assert!(KEPT >> STATISTIC_COUNT == 0, "rows of the statistics");

/// The rows a scenario editor's test play records before it is under way
/// (`ReportStatistic_0055dc0d`: unless `DAT_00918e94` byte 3 is up or `EEUIManager+0x13c`, the
/// scenario editor's flag, is clear; it is no network flag): the epoch, the units by
/// kind, the wonders and the techs researched.
pub const EDITOR_SETUP_ROWS: u32 = 0b1_1111 << EPOCH | 1 << TECHS_RESEARCHED;

const _: () = assert!(EDITOR_SETUP_ROWS & !KEPT == 0, "rows the port keeps");

/// When a report is recorded at all (`ReportStatistic_0055dc0d`): never while a scenario,
/// campaign or saved game loads (`DAT_00918e98`, raised by `SetUpGameFromFile_004ceb70` for
/// game kinds 1, 2 and 4 and by `LoadSavedGame_00540d3b`), whose statistics come from the file
/// instead; and in the editor's test play, before the game is under way, only
/// [`EDITOR_SETUP_ROWS`]. The game under way is the port's first tick having begun
/// (`crate::herds`' flag); the shutdown check (`UShutdownInProgress`) never holds in play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recording {
    /// A file is loading (`DAT_00918e98`).
    pub loading: bool,
    /// The file's computer player whose stranded unit is being killed (`KillStrandedUnits`
    /// 00557585), who takes its seat only later here: its goals end as a computer's do
    /// (`crate::crowding`, `World::strand_loaded`), and it leaves the personnel, the groups and the
    /// explorers.
    pub stranding: Option<u8>,
    /// The scenario editor's test play (`EEUIManager+0x13c`, `DAT_009197a0`), which its caller
    /// sets. A LAN or other network game does not set it.
    pub editor_test: bool,
    /// A generated game's `CreatePlayers_0052f327` is running (`World::create_generated_players`):
    /// each tree's start reaches the computer players' hooks as a file's load does, with the
    /// loading flag down **[port: the original runs the hooks at every tree start; the port
    /// runs them before the computer players start only under these two flags]**.
    pub creating_players: bool,
}

/// The rows whose pairs append rather than replace (`EEPlayerStatistics::Clear` 0055dde0 sets
/// their flags, `+0x2c` of each row): the epoch, the units by kind, and the wonders.
pub const HISTORY_FIRST: u8 = EPOCH;
pub const HISTORY_LAST: u8 = WONDERS;
const HISTORY_ROWS: usize = (HISTORY_LAST - HISTORY_FIRST + 1) as usize;
/// The epoch's pairs the port keeps: a game reports the epoch once a start and once an epoch
/// (fifteen), so this bound is not reached in play; past it the last pair is replaced
/// **[port]**.
pub const EPOCH_SAMPLES_MAX: usize = 32;

const _: () = assert!(HISTORY_ROWS == 5, "rows 12 to 16");
const _: () = assert!(EPOCH_SAMPLES_MAX < 256, "counted in a byte");

/// One pair of a row's history: the value reported and the game's time then, in milliseconds
/// (`DAT_00919774 + 0xd0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    pub value: u32,
    pub milliseconds: u32,
}

impl Sample {
    /// The pair a cleared row holds (`ClearStatisticHistory_0055e3da`).
    pub const ZERO: Sample = Sample { value: 0, milliseconds: 0 };
}

/// One player's statistics: each row's latest value and the highest it reached, the epoch's
/// pairs, and how often each flagged row rose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Statistics {
    pub last: [u32; STATISTIC_COUNT],
    pub highest: [u32; STATISTIC_COUNT],
    /// Row 12's pairs, the first `epoch_samples` of them; a cleared row holds (0, 0).
    pub epochs: [Sample; EPOCH_SAMPLES_MAX],
    pub epoch_samples: u8,
    /// For rows 12 to 16, how many of their pairs hold more than the pair before
    /// (`EEPlayerStatistics::CountIncreases` 0055dd02).
    pub increases: [u32; HISTORY_ROWS],
    /// The game time of each row's last pair (`ReportStatistic_0055dc0d` stamps the pair it
    /// writes), which the saved game writes (`EEPlayerStatistics::Save` 0055df33); 0 for a row
    /// never reported, as the cleared row's pair. Not hashed: nothing in play reads it.
    pub reported: [u32; STATISTIC_COUNT],
}

impl Statistics {
    /// Every row empty, as `EEPlayerStatistics::Clear` (0055dde0) leaves them: one (0, 0) pair
    /// each.
    pub const EMPTY: Statistics = Statistics {
        last: [0; STATISTIC_COUNT],
        highest: [0; STATISTIC_COUNT],
        epochs: [Sample::ZERO; EPOCH_SAMPLES_MAX],
        epoch_samples: 1,
        increases: [0; HISTORY_ROWS],
        reported: [0; STATISTIC_COUNT],
    };

    /// Records `value` as row `id`'s latest at game time `milliseconds`
    /// (`EEPlayer::ReportStatistic_0055dc0d`), keeping the highest: a flagged row appends the
    /// pair (counting a rise over the pair before), any other replaces its one pair.
    pub fn report(&mut self, id: u8, value: u32, milliseconds: u32) {
        let row = usize::from(id);
        assert!(row < STATISTIC_COUNT, "a row of the statistics");
        if (HISTORY_FIRST..=HISTORY_LAST).contains(&id) {
            let flagged = usize::from(id - HISTORY_FIRST);
            self.increases[flagged] += u32::from(self.last[row] < value);
        }
        if id == EPOCH {
            let count = usize::from(self.epoch_samples);
            assert!((1..=EPOCH_SAMPLES_MAX).contains(&count), "a cleared row holds a pair");
            let at = count.min(EPOCH_SAMPLES_MAX - 1);
            self.epochs[at] = Sample { value, milliseconds };
            self.epoch_samples = u8::try_from(at + 1).expect("bounded");
            self.count_epoch_rises();
        }
        self.last[row] = value;
        self.highest[row] = self.highest[row].max(value);
        self.reported[row] = milliseconds;
        assert!(self.highest[row] >= self.last[row], "the highest is at least the latest");
    }

    /// The epoch's rises, counted over the pairs kept, so that a row past
    /// [`EPOCH_SAMPLES_MAX`] and the row read back from what a save wrote agree **[port]**.
    fn count_epoch_rises(&mut self) {
        let rises = self.epoch_history().windows(2).filter(|w| w[0].value < w[1].value).count();
        self.increases[usize::from(EPOCH - HISTORY_FIRST)] =
            u32::try_from(rises).expect("a few pairs");
        assert!(rises < usize::from(self.epoch_samples), "a rise needs a pair");
        assert!(rises < EPOCH_SAMPLES_MAX, "bounded");
    }

    /// Compacts the epoch's row in place (`EEPlayerStatistics::CompactEpochHistory` 0055e022,
    /// `crate::score::compact_epochs`): a row of one pair stays as it is.
    pub fn compact(&mut self) {
        if self.epoch_samples < 2 {
            return;
        }
        let (pairs, count, highest) = crate::score::compact_epochs(self.epoch_history());
        let (row, kept) = (usize::from(EPOCH), &pairs[..count]);
        let rises = kept.windows(2).filter(|w| w[0].value < w[1].value).count();
        self.increases[usize::from(EPOCH - HISTORY_FIRST)] =
            u32::try_from(rises).expect("a few pairs");
        (self.last[row], self.highest[row]) = (kept[count - 1].value, highest);
        self.reported[row] = kept[count - 1].milliseconds;
        (self.epochs, self.epoch_samples) = (pairs, u8::try_from(count).expect("bounded"));
        assert!(self.last[row] <= self.highest[row], "the highest is at least the latest");
        assert!(rises < count, "a rise needs a pair");
    }

    /// Raises row `id` by `amount` (`RecordKillStatistic_0055dbcf`, read in the disassembly:
    /// the row's last entry, its vector's end less 8, read by 0055da51, plus the amount in a
    /// 32-bit `add`, reported through 0055dc0d); wraps as a `u32`.
    pub fn raise(&mut self, id: u8, amount: u32, milliseconds: u32) {
        let before = self.last[usize::from(id)];
        self.report(id, before.wrapping_add(amount), milliseconds);
        assert_eq!(self.last[usize::from(id)], before.wrapping_add(amount));
    }

    /// Lowers row `id` by `amount` (`EEPlayerStatistics::Lower` 0055db8e): the latest value
    /// less the amount is reported when the latest is at least the amount (unsigned, `jb`);
    /// otherwise nothing is reported (read from the disassembly at 0055dbb5).
    pub fn lower(&mut self, id: u8, amount: u32, milliseconds: u32) {
        let before = self.last[usize::from(id)];
        if before >= amount {
            self.report(id, before - amount, milliseconds);
        }
        assert!(self.last[usize::from(id)] <= before, "lowered or left");
    }

    /// Puts back row `id` as a file holds it (`EEPlayerStatistics::Restore` 0055de34, a row at
    /// a time): its highest value and its pairs; the row's flag is read and dropped, so rows 12
    /// to 16 keep appending. The latest value is the last pair's (0 for none, as
    /// `GetLastValue` 0055dcd3 reads an empty row); the epoch's pairs are kept as reports keep
    /// them (past [`EPOCH_SAMPLES_MAX`] the last replaced **[port]**, an empty row read as the
    /// cleared row's one pair); a flagged row's rises are counted over its pairs. A highest
    /// value below the last pair is raised to it **[port: the original keeps the two apart; no
    /// file the game writes holds one]**.
    pub fn restore_row(&mut self, id: u8, highest: u32, pairs: impl Iterator<Item = [u32; 2]>) {
        let row = usize::from(id);
        assert!(row < STATISTIC_COUNT, "a row of the statistics");
        let epoch = id == EPOCH;
        if epoch {
            self.epochs = [Sample::ZERO; EPOCH_SAMPLES_MAX];
        }
        let mut stamp = 0u32;
        let (mut count, mut rises, mut last) = (0usize, 0u32, None::<u32>);
        for [value, milliseconds] in pairs.take(crate::map::index(u32::MAX >> 4)) {
            stamp = milliseconds;
            rises += u32::from(last.is_some_and(|before| value > before));
            if epoch {
                self.epochs[count.min(EPOCH_SAMPLES_MAX - 1)] = Sample { value, milliseconds };
            }
            (count, last) = (count + 1, Some(value));
        }
        self.last[row] = last.unwrap_or(0);
        self.reported[row] = stamp;
        self.highest[row] = highest.max(self.last[row]);
        if (HISTORY_FIRST..=HISTORY_LAST).contains(&id) {
            self.increases[usize::from(id - HISTORY_FIRST)] = rises;
        }
        if epoch {
            let kept = count.clamp(1, EPOCH_SAMPLES_MAX);
            self.epoch_samples = u8::try_from(kept).expect("bounded");
            self.count_epoch_rises();
        }
        assert!(self.last[row] <= self.highest[row], "never above the highest");
        assert!((1..=EPOCH_SAMPLES_MAX).contains(&usize::from(self.epoch_samples)));
    }

    /// The epoch's pairs in the order reported, the first the cleared row's (0, 0).
    pub fn epoch_history(&self) -> &[Sample] {
        let count = usize::from(self.epoch_samples);
        assert!(count <= self.epochs.len(), "a count within the list");
        assert!((1..=EPOCH_SAMPLES_MAX).contains(&count), "a cleared row holds a pair");
        &self.epochs[..count]
    }

    /// How many pairs of flagged row `id` (12 to 16) hold more than the pair before
    /// (`EEPlayerStatistics::CountIncreases` 0055dd02).
    pub fn increases(&self, id: u8) -> u32 {
        assert!((HISTORY_FIRST..=HISTORY_LAST).contains(&id), "a row that keeps its pairs");
        let count = self.increases[usize::from(id - HISTORY_FIRST)];
        assert!(id != EPOCH || count < u32::from(self.epoch_samples), "a rise needs a pair");
        count
    }

    /// The latest value of row `id` (`EEPlayerStatistics::GetLastValue` 0055dcd3), 0 before
    /// anything was recorded.
    pub fn last(&self, id: u8) -> u32 {
        assert!(usize::from(id) < STATISTIC_COUNT, "a row of the statistics");
        let value = self.last[usize::from(id)];
        assert!(value <= self.highest[usize::from(id)], "never above the highest");
        value
    }
}

/// Continues an FNV-1a `hash` over every player's statistics, which triggers read: part of
/// [`World::checksum`].
pub(crate) fn hash(players: &[crate::world::Player], hash: u64) -> u64 {
    assert_eq!(players.len(), crate::world::PLAYER_COUNT_MAX, "every slot");
    let rows = players.iter().flat_map(|p| {
        let s = &p.statistics;
        let epochs = s.epoch_history().iter().flat_map(|e| [e.value, e.milliseconds]);
        s.last.iter().chain(&s.highest).chain(&s.increases).copied().chain(epochs)
    });
    let hashed = rows.fold(hash, |hash, word| {
        word.to_le_bytes()
            .iter()
            .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
    });
    assert!(players.iter().all(|p| {
        p.statistics.last.iter().zip(&p.statistics.highest).all(|(last, high)| last <= high)
    }));
    hashed
}

impl World<'_> {
    /// The game's time in milliseconds, as the statistics stamp their pairs: the integer clock
    /// (`DAT_00919774 + 0xd0`), which runs at the game's speed.
    pub fn game_milliseconds(&self) -> u32 {
        self.now_milliseconds()
    }

    /// Whether a report to row `id` is recorded now ([`Recording`]).
    pub(crate) fn records_statistic(&self, id: u8) -> bool {
        assert!(usize::from(id) < STATISTIC_COUNT, "a row of the statistics");
        let recording = self.recording;
        let set_up = !recording.editor_test || self.herds.live || EDITOR_SETUP_ROWS & 1 << id != 0;
        let records = !recording.loading && set_up;
        assert!(!records || !recording.loading, "nothing while a file loads");
        records
    }

    /// Marks the world as the scenario editor's test play (`EEUIManager+0x13c`): until its first tick
    /// only [`EDITOR_SETUP_ROWS`] are recorded. Not saved; the session sets it.
    pub fn set_editor_test_play(&mut self, editor_test: bool) {
        self.recording.editor_test = editor_test;
        assert_eq!(self.recording.editor_test, editor_test);
    }

    /// A peer's report of its person's clicks and selections (`EEMReportStatistics::Execute`
    /// 004bb713): rows 20 and 21 of the sender take the values.
    pub(crate) fn report_interface_statistics(&mut self, player: u8, clicks: u32, selections: u32) {
        self.report_statistic(player, CLICKS, clicks);
        self.report_statistic(player, SELECTIONS, selections);
        let statistics = &self.player_state(player).statistics;
        assert!(!self.records_statistic(CLICKS) || statistics.last(CLICKS) == clicks, "reported");
        assert!(statistics.highest[usize::from(SELECTIONS)] >= statistics.last(SELECTIONS));
    }

    /// Raises or lowers the loading flag (`DAT_00918e98`) around a file's load.
    pub(crate) fn set_loading(&mut self, loading: bool) {
        assert_ne!(self.recording.loading, loading, "raised and lowered in turn");
        self.recording.loading = loading;
        assert_eq!(self.recording.loading, loading, "the flag as asked");
    }

    /// Statistic 24: the tiles `player`'s own sight explored since the map's first-sight count
    /// stood at `before` ([`rts_engine::map::Map::first_sights`]).
    pub(crate) fn count_explored(&mut self, player: u8, before: u32) {
        let explored = self.map.first_sights(u32::from(player)).wrapping_sub(before);
        if explored > 0 {
            self.raise_statistic(player, TILES_EXPLORED, explored);
        }
        assert!(explored <= self.map.side() * self.map.side(), "tiles of the map");
    }

    /// Raises statistic `id` of `player` by `amount`.
    pub(crate) fn raise_statistic(&mut self, player: u8, id: u8, amount: u32) {
        assert!(KEPT & (1 << id) != 0, "a row the port keeps");
        if !self.records_statistic(id) {
            return;
        }
        let milliseconds = self.game_milliseconds();
        let statistics = &mut self.player_state_mut(player).statistics;
        statistics.raise(id, amount, milliseconds);
        assert!(statistics.highest[usize::from(id)] >= statistics.last[usize::from(id)]);
    }

    /// Lowers statistic `id` of `player` by `amount`, not below 0.
    pub(crate) fn lower_statistic(&mut self, player: u8, id: u8, amount: u32) {
        assert!(KEPT & (1 << id) != 0, "a row the port keeps");
        if !self.records_statistic(id) {
            return;
        }
        let milliseconds = self.game_milliseconds();
        let statistics = &mut self.player_state_mut(player).statistics;
        statistics.lower(id, amount, milliseconds);
        assert!(statistics.highest[usize::from(id)] >= statistics.last[usize::from(id)]);
    }

    /// Sets statistic `id` of `player` to `value`.
    pub(crate) fn report_statistic(&mut self, player: u8, id: u8, value: u32) {
        assert!(KEPT & (1 << id) != 0, "a row the port keeps");
        if !self.records_statistic(id) {
            return;
        }
        let milliseconds = self.game_milliseconds();
        self.player_state_mut(player).statistics.report(id, value, milliseconds);
        assert_eq!(self.player_state(player).statistics.last(id), value);
    }

    /// The statistics recorded when `victim` (a unit whose hit points just fell to zero) dies
    /// of `attacker`'s hit (`EEUnit::TakeDamage` 006172bc, after `EEComplexUnit::Kill`, which
    /// counts the loss itself, [`World::count_loss`]): an attacker of another
    /// player than the owner, when the owner is not the world, razed a building (kinds 2, 19,
    /// 24, 25) or killed a unit. Resources and ambient objects (kinds 0 and 1) count nothing.
    /// `named` is the attacking player `TakeDamage` was given (its third argument, whose
    /// statistic it raises, 00617745..00617780), else the attacker's own.
    pub(crate) fn count_death(&mut self, victim: u32, attacker: u32, named: Option<u8>) {
        let unit = self.units[crate::map::index(victim)];
        assert!(!unit.alive && unit.hit_points == 0, "counted as it dies");
        let kind = self.class_of(&unit).unit_class;
        if kind == 0 || kind == 1 || unit.class == crate::units::ALWAYS_COMPLEX {
            assert!(self.kind_row(&unit).is_none(), "no kind's row counts these");
            return;
        }
        let lost = if matches!(kind, 2 | 19 | 24 | 25 | 29) { BUILDINGS_LOST } else { UNITS_LOST };
        let by = named.or_else(|| self.unit(attacker).map(|a| a.owner));
        if let Some(by) = by.filter(|by| *by != unit.owner && unit.owner != 0) {
            let razed = matches!(kind, 2 | 19 | 24 | 25);
            self.raise_statistic(by, if razed { BUILDINGS_RAZED } else { UNITS_KILLED }, 1);
        }
        assert!(lost == BUILDINGS_LOST || lost == UNITS_LOST);
    }

    /// The owner's side of a counted kill (`EEComplexUnit::Kill` 005ed43f with its first flag,
    /// a unit not inside another): a building lost (unit classes 2, 19, 24, 25, 29) or a unit
    /// lost, unless its object is 0xdf, and its kind's row lowered (`FUN_0055dd66`).
    pub(crate) fn count_loss(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "counted as it dies");
        let kind = self.class_of(&unit).unit_class;
        if unit.class != crate::units::ALWAYS_COMPLEX {
            let building = matches!(kind, 2 | 19 | 24 | 25 | 29);
            self.raise_statistic(unit.owner, if building { BUILDINGS_LOST } else { UNITS_LOST }, 1);
        }
        self.uncount_kind(&unit);
        assert!(unit.hit_points == 0, "a dead unit has no hit points");
    }

    /// Which row counts `unit` among the units by kind (`FUN_0055dd66`), if any: none for unit
    /// classes 0 and 1, family 17 and object 0xdf; then citizens and fishing boats (unit
    /// classes 6 and 22) in row 14, family 8 in row 15, and in row 13 anything else that moves
    /// (its owner's maximum velocity, `stats+0xac`, above 0) and is not of unit class 9, 11, 12
    /// or 20.
    pub fn kind_row(&self, unit: &crate::units::Unit) -> Option<u8> {
        let class = self.class_of(unit);
        let kind = class.unit_class;
        if kind == 0
            || kind == 1
            || class.family == 17
            || unit.class == crate::units::ALWAYS_COMPLEX
        {
            return None;
        }
        let row = if kind == 6 || kind == 22 {
            Some(CITIZENS)
        } else if class.family == 8 {
            Some(FAMILY_EIGHT)
        } else {
            let moves = self.kind(unit.owner, unit.class).maximum_velocity > 0.0;
            (moves && !matches!(kind, 9 | 11 | 12 | 20)).then_some(MOVERS)
        };
        assert!(row.is_none_or(|r| (MOVERS..=FAMILY_EIGHT).contains(&r)), "rows 13 to 15");
        row
    }

    /// `EEPlayer::AddUnit` (005549d1) counts a new unit in its kind's row.
    pub(crate) fn count_kind(&mut self, unit: &crate::units::Unit) {
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player's unit");
        if let Some(row) = self.kind_row(unit) {
            self.raise_statistic(unit.owner, row, 1);
        }
    }

    /// A unit that leaves its owner (killed with a count, garrisoned, sunk, converted) leaves
    /// its kind's row (`EEPlayerStatistics::Lower` 0055db8e).
    pub(crate) fn uncount_kind(&mut self, unit: &crate::units::Unit) {
        assert!(usize::from(unit.owner) < crate::world::PLAYER_COUNT_MAX, "a player's unit");
        if let Some(row) = self.kind_row(unit) {
            self.lower_statistic(unit.owner, row, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row's latest value moves with raises, lowers and reports, and the highest keeps the
    /// peak: food 30 + 20; a lower by 70, more than the latest, reports nothing
    /// (`EEPlayerStatistics::Lower` 0055db8e); a lower by 50 reports 0; then set to 5.
    #[test]
    fn rows_keep_their_latest_and_highest() {
        let mut statistics = Statistics::EMPTY;
        statistics.raise(GATHERED_FOOD, 30, 0);
        statistics.raise(GATHERED_FOOD, 20, 50);
        assert_eq!((statistics.last(GATHERED_FOOD), statistics.highest[7]), (50, 50));
        statistics.lower(GATHERED_FOOD, 70, 100);
        assert_eq!((statistics.last(GATHERED_FOOD), statistics.highest[7]), (50, 50));
        statistics.lower(GATHERED_FOOD, 50, 100);
        assert_eq!((statistics.last(GATHERED_FOOD), statistics.highest[7]), (0, 50));
        statistics.report(GATHERED_FOOD, 5, 150);
        assert_eq!((statistics.last(GATHERED_FOOD), statistics.highest[7]), (5, 50));
        assert_eq!(statistics.last(EPOCH), 0, "untouched rows read 0");
    }

    /// Player 0's fighter kills player 1's (a unit of kind 3, which counts): player 1 loses a
    /// unit and player 0 killed one; the dead fighter, whose death has one frame and whose class
    /// has no rot time, is deleted three ticks after it fell (Dying, ResourcesRotting and
    /// UnitRotting a tick each, `crate::death`), so player 1's list (attribute 9) is empty though
    /// the slot stays.
    /// Two worlds agree tick by tick, and a save taken after keeps the statistics and the
    /// deletion, running on in step.
    #[test]
    fn a_kill_is_counted_and_the_dead_deleted() {
        extern crate std;
        use crate::world::tests::Fixture;
        let (mut first, mut second, mut third) = (Fixture::new(), Fixture::new(), Fixture::new());
        for fixture in [&mut first, &mut second, &mut third] {
            fixture.classes[1].unit_class = 3;
        }
        let (mut a, mut b) = (first.world(7), second.world(7));
        let (mine, theirs) = (0, 1 << 24);
        for world in [&mut a, &mut b] {
            world.spawn(0, 1, 3.5, 6.5, None).unwrap();
            world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            // The airplane fires at once, its reload run out.
            world.reloaded(mine);
            world.set_war(0, 1, true);
            assert_eq!(world.player_unit_count(1), 1, "one unit in player 1's list");
        }
        let mut fell = None;
        for _ in 0..400 {
            crate::digest::assert_alike(&a, &b);
            a.step();
            b.step();
            let victim = a.unit(theirs).unwrap();
            if fell.is_none() && !victim.alive {
                fell = Some(a.tick());
                assert!(!victim.deleted, "a body first");
            }
            if fell.is_some_and(|t| a.tick() == t + 3) {
                assert!(victim.deleted, "deleted three ticks on");
            }
        }
        assert!(fell.is_some(), "the fight ended");
        let (winner, loser) = (a.player(0).unwrap().statistics, a.player(1).unwrap().statistics);
        assert_eq!((winner.last(UNITS_KILLED), loser.last(UNITS_LOST)), (1, 1));
        assert_eq!((winner.last(UNITS_LOST), loser.last(UNITS_KILLED)), (0, 0));
        assert_eq!((winner.last(MOVERS), loser.last(MOVERS)), (1, 0), "a mover each, one lost");
        assert_eq!(loser.highest[usize::from(MOVERS)], 1);
        assert_eq!((a.player_unit_count(0), a.player_unit_count(1)), (1, 0));
        assert!(a.unit(mine).unwrap().alive, "the winner stands");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&a, &mut bytes).unwrap() as usize;
        let mut loaded = third.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &a);
        assert_eq!(loaded.player(1).unwrap().statistics, loser, "statistics are saved");
        assert!(loaded.unit(theirs).unwrap().deleted, "and the deletion");
        for _ in 0..20 {
            a.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &a);
        }
    }

    /// The units by kind (`FUN_0055dd66`, rows 13 to 15): a fighter (unit class 3, it moves)
    /// counts in row 13, a citizen (unit class 6) in row 14, a fighter of family 8 in row 15,
    /// and a town center (unit class 2, it does not move) and a family 17 unit nowhere. A
    /// deleted citizen leaves row 14 and counts as lost. Two worlds agree.
    #[test]
    fn units_are_counted_by_kind() {
        use crate::command::{Action, Command};
        use crate::world::tests::Fixture;
        let mut sums = [0u64; 2];
        for sum in &mut sums {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = 3;
            fixture.classes[2].unit_class = 6;
            fixture.classes[4].unit_class = 2;
            let mut eighth = fixture.classes[1];
            eighth.family = 8;
            let mut seventeenth = fixture.classes[1];
            seventeenth.family = 17;
            fixture.classes.extend([eighth, seventeenth]);
            let mut world = fixture.world(3);
            for class in [1, 1, 2, 4, 5, 6] {
                world.spawn(1, class, 5.5, 5.5, None).unwrap();
            }
            let rows = |w: &World<'_>| {
                let s = w.player(1).unwrap().statistics;
                (s.last(MOVERS), s.last(CITIZENS), s.last(FAMILY_EIGHT))
            };
            assert_eq!(rows(&world), (2, 1, 1));
            let citizen = world.units().iter().find(|u| u.class == 2).unwrap().id;
            let action = Action::Delete { unit: citizen };
            world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
            world.step();
            assert_eq!(rows(&world), (2, 0, 1), "the deleted citizen left its row");
            assert_eq!(world.player(1).unwrap().statistics.last(UNITS_LOST), 1);
            *sum = world.checksum();
        }
        assert_eq!(sums[0], sums[1], "deterministic");
    }

    /// The tiles a player has explored, counted as the map's counters say: a fighter seeing
    /// round it, then a second one far off, each time row 24 equals the tiles of player 1's
    /// counters above 0 (`EEPlayer::SeeTile` 00559153 on first sight). Player 0, who sees
    /// nothing, explores nothing. A restamp in place explores nothing more.
    #[test]
    fn tiles_explored_are_first_sights() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let explored = |w: &World<'_>, player: u32| {
            let side = w.map().side();
            let seen =
                (0..side * side).filter(|t| w.map().visibility(player, t % side, t / side) > 0);
            u32::try_from(seen.count()).expect("tiles of the map")
        };
        world.spawn(1, 1, 6.5, 3.5, None).unwrap();
        let first = world.player(1).unwrap().statistics.last(TILES_EXPLORED);
        assert!(first > 0, "the fighter explored its disk");
        assert_eq!(first, explored(&world, 1));
        world.spawn(1, 1, 6.5, 9.5, None).unwrap();
        let second = world.player(1).unwrap().statistics.last(TILES_EXPLORED);
        assert!(second > first, "more ground");
        assert_eq!(second, explored(&world, 1));
        assert_eq!(world.player(0).unwrap().statistics.last(TILES_EXPLORED), 0);
        for _ in 0..5 {
            world.step();
        }
        assert_eq!(world.player(1).unwrap().statistics.last(TILES_EXPLORED), explored(&world, 1));
    }

    /// An editor's test play records only the epoch, the units by kind, the wonders and the techs
    /// researched until it is under way (`ReportStatistic_0055dc0d`): a fighter placed before
    /// the first tick counts as a mover but its sight explores nothing on the record; one
    /// placed after the first tick counts both. A world that is not a test play counts
    /// both from the start.
    #[test]
    fn an_editor_test_play_records_little_before_it_starts() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.set_editor_test_play(true);
        world.spawn(1, 1, 6.5, 3.5, None).unwrap();
        let statistics = world.player(1).unwrap().statistics;
        assert_eq!((statistics.last(MOVERS), statistics.last(TILES_EXPLORED)), (1, 0));
        world.step();
        world.spawn(1, 1, 6.5, 9.5, None).unwrap();
        let statistics = world.player(1).unwrap().statistics;
        assert_eq!(statistics.last(MOVERS), 2);
        assert!(statistics.last(TILES_EXPLORED) > 0, "under way: the second's sight counts");
        let mut other = Fixture::new();
        let mut single = other.world(1);
        single.spawn(1, 1, 6.5, 3.5, None).unwrap();
        assert!(single.player(1).unwrap().statistics.last(TILES_EXPLORED) > 0);
    }

    /// Every tech researched counts once in row 19 (`EETechTree::OnResearched_005bc3b1`): a
    /// granted tech and whatever its event frees; granting it again counts nothing.
    #[test]
    fn techs_researched_are_counted() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let count = |w: &World<'_>| {
            let positions = 0..u16::try_from(w.techs().len()).expect("bounded");
            u32::try_from(positions.filter(|p| w.researched(1, *p)).count()).expect("bounded")
        };
        let (before, row) = (count(&world), world.player(1).unwrap().statistics.last(19));
        assert!(world.grant(1, 9100), "researched now");
        let after = world.player(1).unwrap().statistics.last(TECHS_RESEARCHED);
        assert!(count(&world) > before);
        assert_eq!(after - row, count(&world) - before, "one a tech");
        assert!(!world.grant(1, 9100), "already researched");
        assert_eq!(world.player(1).unwrap().statistics.last(TECHS_RESEARCHED), after);
    }

    /// A file's rows put back (`EEPlayerStatistics::Restore` 0055de34): row 13's pairs 0, 1, 3,
    /// 2 under a highest of 5 leave 2 latest, 5 highest and two rises; the epoch's two pairs
    /// are its history, its highest raised to the last pair's 2 **[port]**; row 1, not
    /// listed, keeps what it held.
    #[test]
    fn a_files_rows_are_restored() {
        let mut statistics = Statistics::EMPTY;
        statistics.raise(BUILDINGS_LOST, 4, 0);
        let pairs = [[0, 0], [1, 10], [3, 20], [2, 30]];
        statistics.restore_row(MOVERS, 5, pairs.into_iter());
        assert_eq!((statistics.last(MOVERS), statistics.highest[13]), (2, 5));
        assert_eq!(statistics.increases(MOVERS), 2);
        statistics.restore_row(EPOCH, 0, [[0, 0], [2, 50]].into_iter());
        let history = statistics.epoch_history();
        assert_eq!(history, [Sample::ZERO, Sample { value: 2, milliseconds: 50 }]);
        assert_eq!((statistics.highest[12], statistics.increases(EPOCH)), (2, 1));
        statistics.restore_row(EPOCH, 0, core::iter::empty());
        assert_eq!(statistics.epoch_history(), [Sample::ZERO], "an empty row reads cleared");
        assert_eq!(statistics.last(BUILDINGS_LOST), 4, "unlisted rows are left");
    }
}
