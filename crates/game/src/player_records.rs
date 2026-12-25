//! What a file's player holds beside its units, its tech tree and its statistics
//! (`EEPlayer::Load` 005575f3, `notes/players.md` 12): the unit-class upgrades and their queue,
//! whether the player is out and its result, and the tribute records.
//!
//! - **Upgrades** (steps 2 and 3, `FUN_00627452` for the file's version 0xe7): each record names
//!   a class and holds its sixteen levels; the loader zeroes the points used, and for each stat
//!   whose level is above 1 sets the level back to 1 and applies `level − 1` levels at once
//!   (`FUN_00627078`), which raises the level, the points and the stat but touches no unit. A
//!   class without an upgrade record (`class+0x410` null) takes none. The levels come before the
//!   units in the file, so the units are placed with the upgraded stats.
//! - **The upgrade queue** (step 18, "Queued Improvements"): per class, the head's timer (a
//!   float, in milliseconds) and the stats queued.
//! - **Out and the result** (step 4's `+0x467`, step 22's `+0xa30`).
//! - **Tribute records** (step 21, `+0xab8`): two rows of five words, tribute sent and received
//!   of each resource (stockpile slots 2 to 6), which `EEPlayer::AddTributeStatistic_004c00d8`
//!   raises with each tribute and the triggers read and write as player attributes and
//!   resources 21 to 30 (`GetPlayerAttribute_005aacc4`, `TriggerChangeResource_005ac7f5`).
//! - **Step 24**: two floats, the elevation bonus (`+0xa3c`, civilization slot 20 and techs add
//!   to it) and the healing wonder's countdown (`+0xa40`), then four bytes: `+0xb44` (the
//!   player left before it was beaten, which the port derives from out without a result) and
//!   `+0xb45` to `+0xb47`, which only the local player's interface reads (`notes/players.md`
//!   12). The countdown is rounded up to a whole millisecond, as the queue's timer is.

use crate::world::World;

/// The healing countdowns a file may hold: within a period.
#[allow(clippy::cast_precision_loss, reason = "ten thousand is exact")]
const HEALING_RANGE: core::ops::RangeInclusive<f32> =
    0.0..=crate::wonders::HEALING_MILLISECONDS as f32;

/// The tribute records' rows: sent, then received.
pub const TRIBUTE_SENT: usize = 0;
pub const TRIBUTE_RECEIVED: usize = 1;
pub const TRIBUTE_ROWS: usize = 2;
/// One column per resource, stockpile slots 2 to 6.
pub const TRIBUTE_COLUMNS: usize = 5;
/// The player attributes and trigger resources of the records: 21 is food sent, 22 food
/// received, and so on two by two through the stockpile slots.
pub const TRIBUTE_IDS: core::ops::RangeInclusive<u32> = 21..=30;
/// The highest level a file may hold. The scenario editor sets levels freely (`FUN_0055c0e0`
/// without the buyable test): the campaigns give the world's class 370 its hit points at level
/// 77 and player 1's class 32 its transport capacity at level 101. A larger one is refused, as
/// the original would add that many steps one at a time.
pub const LEVEL_MAX: i32 = 1 << 16;
/// The longest a queued level's timer may hold: an hour, as the `dbworld` times are bounded.
const TIMER_MILLISECONDS_MAX: f32 = 3_600_000.0;

const _: () = assert!(TRIBUTE_ROWS * TRIBUTE_COLUMNS == 10, "ten trigger ids");

/// A file's player record the port refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// The record and the column a tribute attribute or resource `id` (21 to 30) names: odd ids
/// are sent, even received, two ids per resource from food (slot 2).
pub fn tribute_cell(id: u32) -> Option<(usize, usize)> {
    let at = crate::map::index(id.checked_sub(*TRIBUTE_IDS.start())?);
    if at >= TRIBUTE_ROWS * TRIBUTE_COLUMNS {
        return None;
    }
    let cell = (at % TRIBUTE_ROWS, at / TRIBUTE_ROWS);
    assert!(cell.0 < TRIBUTE_ROWS && cell.1 < TRIBUTE_COLUMNS, "a cell of the records");
    assert!(TRIBUTE_IDS.contains(&id), "one of the ten ids");
    Some(cell)
}

impl World<'_> {
    /// Whether `owner`'s `class` has an upgrade record (`class+0x410` not null): a `dbupgrade`
    /// position the rules hold. A class without one takes no level (`ApplyUpgradeLevel_00627078`).
    pub fn has_upgrade(&self, owner: u8, class: u16) -> bool {
        let upgrade = self.kind(owner, class).upgrade;
        let held = usize::try_from(upgrade).is_ok_and(|u| u < self.rules.catalog.upgrades.len());
        assert!(!held || upgrade >= 0, "a position");
        held
    }

    /// Puts `owner`'s levels of `class` back as the file holds them (`FUN_00627452`): each stat
    /// above level 1 applies its levels at once, stat by stat (`FUN_00627078`), the steps from
    /// the class's base; no unit is rescaled. A class out of the rules is passed over, as the
    /// original reads it into a dummy upgrade. Returns the levels applied.
    pub(crate) fn restore_upgrade_levels(
        &mut self,
        owner: u8,
        class: u16,
        levels: &[i32; crate::upgrades::STATS],
    ) -> Result<u32, Refused> {
        if levels.iter().any(|level| *level > LEVEL_MAX) {
            return Err(Refused);
        }
        if usize::from(class) >= self.rules.classes.len() || !self.has_upgrade(owner, class) {
            return Ok(0);
        }
        let base = self.rules.classes[usize::from(class)];
        let mut applied = 0u32;
        for (stat, level) in (0u8..).zip(levels) {
            let Ok(count) = u32::try_from(level.saturating_sub(1)) else { continue };
            let fraction = self.step_fraction(owner, class, stat);
            let stats = self.stats_mut(owner, class);
            // The port counts the levels bought in a byte: a level past 256 is only ever the
            // editor's, beyond any maximum, so it can never be bought further either way.
            stats.bought[usize::from(stat)] = u8::try_from(count).unwrap_or(u8::MAX);
            // Repair (12), stat 13 and transport capacity (15) change nothing the port keeps.
            if crate::upgrades::ported(stat) {
                for _ in 0..count {
                    crate::upgrades::raise_stat(stats, &base, stat, fraction);
                }
            }
            applied += count;
        }
        assert!(applied <= 16 * u32::try_from(LEVEL_MAX).expect("positive"), "bounded");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        Ok(applied)
    }

    /// Puts `owner`'s upgrade queue for `class` back: the stats in order and the head's time
    /// left, as the file's float holds it (rounded up to a whole millisecond, which ends on the
    /// same tick as the float would: the ticks' milliseconds are whole). A stat the port does
    /// not raise, or a timer that is not a time, is refused; levels past the port's queue are
    /// dropped **[port: the original's queue is a vector]**. A class out of the rules is passed
    /// over.
    pub(crate) fn restore_upgrade_queue(
        &mut self,
        owner: u8,
        class: u32,
        timer: f32,
        stats: impl Iterator<Item = u32>,
    ) -> Result<u8, Refused> {
        if !(0.0..=TIMER_MILLISECONDS_MAX).contains(&timer) {
            return Err(Refused);
        }
        let Some(class) = u16::try_from(class).ok().filter(|c| self.class(*c).is_some()) else {
            return Ok(0);
        };
        let mut queue = [0u8; crate::upgrades::QUEUE_MAX];
        let mut queued = 0u8;
        for stat in stats.take(crate::upgrades::QUEUE_MAX) {
            let stat = u8::try_from(stat).ok().filter(|s| crate::upgrades::ported(*s));
            queue[usize::from(queued)] = stat.ok_or(Refused)?;
            queued += 1;
        }
        let kind = self.stats_mut(owner, class);
        kind.upgrade_queue = queue;
        kind.upgrade_queued = queued;
        kind.upgrade_milliseconds = if queued == 0 { 0.0 } else { timer };
        self.rosters.upgrades(owner, class);
        assert!(usize::from(queued) <= crate::upgrades::QUEUE_MAX, "a bounded queue");
        assert!(timer <= TIMER_MILLISECONDS_MAX, "within an hour");
        Ok(queued)
    }

    /// Whether `player` is out (`+0x467`) and its result (`+0xa30`: 0 none, 1 victory, 2
    /// defeat), as the file holds them: a winner has won, a loser lost and is out, and a player
    /// out without a result left the game, as resigning leaves it (`FUN_00530bf8`). Another
    /// result is refused.
    pub(crate) fn restore_result(
        &mut self,
        player: u8,
        out: bool,
        result: u32,
    ) -> Result<(), Refused> {
        if result > 2 {
            return Err(Refused);
        }
        let state = self.player_state_mut(player);
        state.won = result == 1;
        state.lost = result == 2;
        state.defeated = result == 2 || (out && result == 0);
        state.resigned = out && result == 0;
        assert!(!state.won || !state.defeated, "a winner is not beaten");
        assert_eq!(self.result_of(player), u8::try_from(result).expect("checked"), "restored");
        Ok(())
    }

    /// `player`'s tribute records as the file holds them (`+0xab8`): `rows` rows of `columns`
    /// words, row by row, five words to a row. More than the two rows of five is refused: the
    /// original would write past them.
    pub(crate) fn restore_tributes(
        &mut self,
        player: u8,
        (rows, columns): (u32, u32),
        cells: impl Iterator<Item = u32>,
    ) -> Result<(), Refused> {
        if crate::map::index(rows) > TRIBUTE_ROWS || crate::map::index(columns) > TRIBUTE_COLUMNS {
            return Err(Refused);
        }
        let columns = crate::map::index(columns);
        let tributes = &mut self.player_state_mut(player).tributes;
        for (at, cell) in cells.enumerate().take(TRIBUTE_ROWS * TRIBUTE_COLUMNS) {
            let (row, column) = (at / columns, at % columns);
            tributes[row][column] = i32::from_ne_bytes(cell.to_ne_bytes());
        }
        assert!(columns <= TRIBUTE_COLUMNS, "a row of five at most");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        Ok(())
    }

    /// `player`'s step 24 (`EEPlayer::Load` at 00558b1b): the elevation bonus as written, and
    /// the healing countdown, which a value outside a period leaves as it was.
    pub(crate) fn restore_step_24(&mut self, player: u8, [bonus, countdown]: [f32; 2]) {
        let slot = usize::from(player);
        if bonus.is_finite() {
            self.elevation_bonus[slot] = bonus;
        }
        let healing = HEALING_RANGE
            .contains(&countdown)
            .then(|| u32::try_from(crate::scalar::ceiling(countdown)).unwrap_or(0));
        if let Some(healing) = healing {
            self.wonder_powers[slot].heal_milliseconds = healing;
        }
        assert!(slot < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(
            self.wonder_powers[slot].heal_milliseconds <= crate::wonders::HEALING_MILLISECONDS,
            "within a period"
        );
    }

    /// `player`'s tribute record `id` (21 to 30): the amount sent or received of one resource.
    pub fn tribute(&self, player: u8, id: u32) -> Option<i32> {
        let (row, column) = tribute_cell(id)?;
        let value = self.player(player)?.tributes[row][column];
        assert!(row < TRIBUTE_ROWS, "sent or received");
        assert!(column < TRIBUTE_COLUMNS, "a resource");
        Some(value)
    }

    /// Counts `amount` of stockpile slot `slot` in `player`'s record `row` and raises statistic
    /// 17 or 18 by it (`EEPlayer::AddTributeStatistic_004c00d8`).
    pub(crate) fn add_tribute(&mut self, player: u8, (row, slot): (usize, usize), amount: i32) {
        assert!(row < TRIBUTE_ROWS, "sent or received");
        assert!((2..2 + TRIBUTE_COLUMNS).contains(&slot), "a resource slot");
        let cell = &mut self.player_state_mut(player).tributes[row][slot - 2];
        *cell = cell.wrapping_add(amount);
        let id = if row == TRIBUTE_SENT {
            crate::statistics::TRIBUTE_SENT
        } else {
            crate::statistics::TRIBUTE_RECEIVED
        };
        self.raise_statistic(player, id, u32::from_ne_bytes(amount.to_ne_bytes()));
    }

    /// A trigger's resource `id` (21 to 30) set to `amount`, or changed by it
    /// (`TriggerChangeResource_005ac7f5`): setting writes the record and reports statistic 17
    /// or 18 at the amount; adding or subtracting goes through [`World::add_tribute`].
    pub(crate) fn change_tribute(&mut self, player: u8, id: u32, set: bool, amount: i32) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let (row, column) = tribute_cell(id).expect("a tribute id");
        if !set {
            self.add_tribute(player, (row, column + 2), amount);
            return;
        }
        self.player_state_mut(player).tributes[row][column] = amount;
        let statistic = if row == TRIBUTE_SENT {
            crate::statistics::TRIBUTE_SENT
        } else {
            crate::statistics::TRIBUTE_RECEIVED
        };
        self.report_statistic(player, statistic, u32::from_ne_bytes(amount.to_ne_bytes()));
        assert_eq!(self.player_state(player).tributes[row][column], amount, "set");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{TRIBUTE_RECEIVED, TRIBUTE_SENT, tribute_cell};
    use crate::world::tests::Fixture;

    /// The ten ids pair off by resource, sent before received (`GetPlayerAttribute_005aacc4`:
    /// 21 reads `+0xab8`, food sent; 22 `+0xacc`, food received; 30 `+0xadc`, iron received).
    #[test]
    fn tribute_ids_name_their_cells() {
        assert_eq!(tribute_cell(21), Some((TRIBUTE_SENT, 0)));
        assert_eq!(tribute_cell(22), Some((TRIBUTE_RECEIVED, 0)));
        assert_eq!(tribute_cell(23), Some((TRIBUTE_SENT, 1)));
        assert_eq!(tribute_cell(30), Some((TRIBUTE_RECEIVED, 4)));
        assert_eq!(tribute_cell(20), None);
        assert_eq!(tribute_cell(31), None);
    }

    /// A file's results: a winner won and is not beaten, a loser lost and is out, a player out
    /// without a result left; result 3 is refused.
    #[test]
    fn results_come_back_from_the_file() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.restore_result(1, true, 1).unwrap();
        world.restore_result(2, true, 2).unwrap();
        assert_eq!((world.result_of(1), world.result_of(2)), (1, 2));
        assert!(world.out(1) && world.out(2));
        world.restore_result(2, true, 0).unwrap();
        assert_eq!(world.result_of(2), 0);
        assert!(world.out(2) && world.player(2).unwrap().resigned, "left without a result");
        world.set_population_limit(100);
        world.count_for_shares();
        assert_eq!(world.base_population_cap(1), Some(100), "one who left shares no limit");
        world.come_back(2);
        assert_eq!(world.base_population_cap(1), Some(50), "one who is back does");
        world.restore_result(2, false, 0).unwrap();
        assert!(!world.out(2), "still in");
        assert!(world.restore_result(2, false, 3).is_err());
    }

    /// The records: a file's two rows of five land by row, a third row or a sixth column is
    /// refused; a trigger sets one record (and reports its statistic) or adds to it (and raises
    /// the statistic).
    #[test]
    fn tribute_records_load_and_change() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.restore_tributes(1, (2, 5), 1..=10).unwrap();
        assert_eq!(world.tribute(1, 21), Some(1), "food sent");
        assert_eq!(world.tribute(1, 22), Some(6), "food received, the second row");
        assert_eq!(world.tribute(1, 30), Some(10), "iron received");
        assert!(world.restore_tributes(1, (3, 5), 1..=15).is_err());
        assert!(world.restore_tributes(1, (2, 6), 1..=12).is_err());
        world.change_tribute(1, 23, true, 40);
        assert_eq!(world.tribute(1, 23), Some(40));
        let sent = crate::statistics::TRIBUTE_SENT;
        assert_eq!(world.player(1).unwrap().statistics.last(sent), 40, "reported");
        world.change_tribute(1, 23, false, 2);
        assert_eq!(world.tribute(1, 23), Some(42));
        assert_eq!(world.player(1).unwrap().statistics.last(sent), 42, "raised");
    }

    /// A file's levels: hit points at level 3 apply two steps of the class's base at once, the
    /// levels counted as bought; no living unit is rescaled; a level above `LEVEL_MAX` is refused, and a
    /// class without an upgrade record takes nothing.
    #[test]
    fn upgrade_levels_come_back_from_the_file() {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        let mut upgrade = crate::upgrades::Upgrade { maximum: 2, ..Default::default() };
        upgrade.increase[usize::from(crate::upgrades::HIT_POINTS)] = 0.1;
        fixture.upgrades = std::vec![upgrade];
        fixture.classes[2].upgrade = -1;
        let mut world = fixture.world(1);
        let unit = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let base = world.kind(1, 1).hit_points;
        let mut levels = [1i32; crate::upgrades::STATS];
        levels[usize::from(crate::upgrades::HIT_POINTS)] = 3;
        assert_eq!(world.restore_upgrade_levels(1, 1, &levels), Ok(2));
        let step = (base / 10).max(1);
        assert_eq!(world.kind(1, 1).hit_points, base + 2 * step);
        assert_eq!(world.kind(1, 1).bought[usize::from(crate::upgrades::HIT_POINTS)], 2);
        assert_eq!(world.unit(unit).unwrap().hit_points, base, "no unit rescaled");
        levels[0] = super::LEVEL_MAX + 1;
        assert!(world.restore_upgrade_levels(1, 1, &levels).is_err());
        let none = [3i32; crate::upgrades::STATS];
        assert_eq!(world.restore_upgrade_levels(1, 2, &none), Ok(0), "no record");
    }

    /// A file's queue: the stats in order and the timer as it stands; an unraised stat or a
    /// negative timer is refused.
    #[test]
    fn upgrade_queues_come_back_from_the_file() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let stats = [u32::from(crate::upgrades::ATTACK), u32::from(crate::upgrades::RANGE)];
        assert_eq!(world.restore_upgrade_queue(1, 1, 1234.5, stats.into_iter()), Ok(2));
        let kind = world.kind(1, 1);
        assert_eq!(kind.upgrade_queue[..2], [crate::upgrades::ATTACK, crate::upgrades::RANGE]);
        assert_eq!(kind.upgrade_milliseconds, 1234.5);
        assert!(world.restore_upgrade_queue(1, 1, 0.0, [13u32].into_iter()).is_err());
        assert!(world.restore_upgrade_queue(1, 1, -1.0, [1u32].into_iter()).is_err());
    }
}
