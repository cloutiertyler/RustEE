//! Unit upgrades (`EEUpgrade`, `dbupgrade`; `notes/economy.md` 6.2): stat levels a player buys
//! for a class, one at a time through a queue.
//!
//! `EEMImproveUnit` (message 0x77) buys the next level of a stat for the class of one of the
//! player's units, when the stat's level (1 plus the levels bought, plus those queued) is below
//! the class's upgrade's maximum and the class's points allow it (an armour level weighs 1, any
//! other 2, out of 10, `dbworld` row 47). The price, paid at once, is, for each of resources 2
//! to 6, `trunc(the class's tech cost × the stat's cost fraction × L + 0.0001)` with `L` that
//! level. The level joins the class's queue; the head counts down its time (`dbworld` row 57 plus
//! the stat: the first level, then later ones; `EEPlayer::UpdateUpkeep`), then applies
//! (`FUN_0055c0e0`): the stat rises by `base × fraction` (0.1 when the fraction is 0), at least
//! 0.05 for speed and 1 otherwise, whole stats truncated; range raises the line of sight with it;
//! living units keep their share of hit points, flight time and mana. `EEMRemoveImprovement`
//! (0x8b) takes queued levels back, one a selected unit, refunding exactly what each cost.
//!
//! Ported stats: area effect (0), attack (1), the six armours (2 to 7: arrow, gun, laser,
//! missile, pierce, shock), mana (8, or flight time for a class that has one), hit points (9),
//! morale (10), range (11), speed (14) and
//! transport capacity (15); repair (12) applies though it is never bought (its fraction reads 0),
//! as a saved level or a trigger can set it, and stat 13 changes nothing.

use crate::classes::Class;
use crate::scalar::X87;
use crate::world::World;

/// Stats an upgrade can raise, by the original's index.
pub const STATS: usize = 16;
/// The levels a class can have waiting at once. The original's queue is a vector without a limit
/// (`player+0x920`); every level weighs at least one of the class's [`POINTS`], so no more fit.
pub const QUEUE_MAX: usize = 10;
/// The points a class's upgrades may weigh (`dbworld` row 47, 10 in the user's install).
pub const POINTS: u32 = 10;
pub const ATTACK: u8 = 1;
pub const HIT_POINTS: u8 = 9;
pub const RANGE: u8 = 11;
pub const SPEED: u8 = 14;
/// Stat 12, repair, is offered but never bought: its fraction reads as 0.
pub const REPAIR: u8 = 12;
/// The class's flag bytes, and the stat each offers, in `dbobjects` order.
pub const FLAGS: usize = 9;
const FLAG_STATS: [u8; FLAGS] = [AREA_EFFECT, REPAIR, 7, 6, 2, 4, 3, 5, RANGE];
/// The status box's nine upgrade buttons, and the order it offers the stats in
/// (`EEUIFMGStatusBox_cpp_006549c1`, then `_00654244`; `notes/command_panel.md` 8).
pub const BUTTONS: usize = 9;
const BUTTON_ORDER: [u8; 12] =
    [ATTACK, RANGE, SPEED, AREA_EFFECT, REPAIR, 7, 6, 2, 3, 5, 4, TRANSPORT_CAPACITY];
pub const AREA_EFFECT: u8 = 0;
pub const MANA: u8 = 8;
pub const MORALE: u8 = 10;
/// Stat 15 is a transport's capacity (`class+0x54c`, dbobjects 0x1b0).
pub const TRANSPORT_CAPACITY: u8 = 15;
/// The armour each of stats 2 to 7 raises, by combat type (arrow, gun, laser, missile, pierce,
/// shock; `notes/economy.md` 6.2).
pub const ARMOR_SLOTS: [usize; 6] = [1, 3, 4, 5, 2, 0];

const _: () = assert!(QUEUE_MAX <= 16 && STATS <= 16, "small fixed state");
const _: () = assert!(QUEUE_MAX == POINTS as usize, "a level a point at least");

/// One `dbupgrade` record: per stat its increase and cost fractions, and the maximum level.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Upgrade {
    pub increase: [f32; STATS],
    pub cost: [f32; STATS],
    pub maximum: u8,
}

/// Whether the port raises stat `stat`.
pub fn ported(stat: u8) -> bool {
    // Stat 13 has no case in `ApplyUpgradeLevel` (00627078): it changes nothing.
    let ported = matches!(
        stat,
        AREA_EFFECT | ATTACK | 2
            ..=7 | MANA | HIT_POINTS | MORALE | RANGE | REPAIR | SPEED | TRANSPORT_CAPACITY
    );
    assert!(usize::from(stat) < STATS || !ported, "a stat index");
    assert!(stat != 13 || !ported, "stat 13 is nothing");
    ported
}

/// The stats the status box offers for `class`, in its order, at most nine: attack when the
/// class attacks and is no fishing boat (unit class 22), speed when it moves, the others by the
/// class's flags, and a transport's capacity last.
pub fn offered(class: &Class) -> ([u8; BUTTONS], usize) {
    let mut stats = [0u8; BUTTONS];
    let mut count = 0;
    for stat in BUTTON_ORDER {
        assert!(usize::from(stat) < STATS, "stat indices");
        let shown = match stat {
            ATTACK => class.attack > 0.0 && class.unit_class != crate::units::FISHING_BOAT_CLASS,
            TRANSPORT_CAPACITY => class.transport_capacity > 0,
            SPEED => class.maximum_velocity > 0.0,
            _ => FLAG_STATS.iter().zip(&class.upgrade_flags).any(|(s, f)| *s == stat && *f),
        };
        if shown && count < BUTTONS {
            stats[count] = stat;
            count += 1;
        }
    }
    assert!(count <= BUTTONS, "nine buttons");
    assert!(stats[..count].iter().all(|s| usize::from(*s) < STATS), "stat indices");
    (stats, count)
}

/// What the stats' texts add before rounding down (`DAT_00827ac0`, an `f32`).
const NUDGE: f64 = 0.0001_f32 as f64;

/// A class's value of `stat` and what the text beside its button multiplies it by
/// (`FUN_00655e96`, the armours `UpdateUnitStatUpgradeTexts_00655c2f`): speed 20, area effect
/// 10, the others 1.
fn stat_text(class: &Class, stat: u8) -> (f32, f64) {
    let value = match stat {
        ATTACK => (class.attack, 1.0),
        2..=7 => (class.armor[ARMOR_SLOTS[usize::from(stat - 2)]], 1.0),
        AREA_EFFECT => (class.area_effect, 10.0),
        SPEED => (class.maximum_velocity, 20.0),
        REPAIR => (class.repair_rate, 1.0),
        RANGE => (class.range, 1.0),
        _ => (0.0, 1.0),
    };
    assert!(value.0.is_finite(), "a number");
    assert!(value.1 >= 1.0, "a scale");
    value
}

/// The value the text beside a stat's button shows for a class: rounded down past a nudge of
/// 0.0001 (`DAT_00827ac0`).
pub fn shown_value(class: &Class, stat: u8) -> i32 {
    let (value, scale) = stat_text(class, stat);
    #[allow(clippy::cast_possible_truncation, reason = "clamped")]
    let shown = (f64::from(value) * scale + NUDGE).clamp(-1e6, 1e6) as i32;
    assert!(shown.abs() <= 1_000_000, "clamped");
    assert!(value < 0.0 || shown >= 0, "no less than nothing");
    shown
}

/// The bonus the text beside a stat's button adds for a player's copy `kind` of the class
/// `base` (`FormatStatWithBonus_00656f38`): their difference, not that of the two rounded
/// values, rounded toward zero past the nudge, which is down for a stat below the class's
/// (`DAT_0082b140`), and 0 for one.
pub fn shown_bonus(kind: &Class, base: &Class, stat: u8) -> i32 {
    let ((now, scale), (own, _)) = (stat_text(kind, stat), stat_text(base, stat));
    let nudge = if now < own { -NUDGE } else { NUDGE };
    #[allow(clippy::cast_possible_truncation, reason = "clamped")]
    let shown = ((f64::from(now) - f64::from(own)) * scale + nudge).clamp(0.0, 1e6) as i32;
    assert!((0..=1_000_000).contains(&shown), "clamped");
    assert!(now >= own || shown == 0, "a loss is not shown");
    shown
}

/// Whether a class has `stat` to raise (`ClassHasUpgradeStat` 006266b5): the flag byte for area
/// effect, repair and the armours (`class+0x5ea..`), else a base above nothing (range above 1;
/// stat 8 flight time or mana); stat 13 never.
pub fn class_has_stat(base: &Class, stat: u8) -> bool {
    let flag = |s: u8| FLAG_STATS.iter().zip(&base.upgrade_flags).any(|(f, on)| *f == s && *on);
    let has = match stat {
        AREA_EFFECT | REPAIR | 2..=7 => flag(stat),
        ATTACK => base.attack > 0.0,
        MANA => base.flight_milliseconds > 0 || base.mana_maximum > 0,
        HIT_POINTS => base.hit_points > 0,
        MORALE => base.hero_morale > 0.0,
        RANGE => base.range > 1.0,
        SPEED => base.maximum_velocity > 0.0,
        TRANSPORT_CAPACITY => base.transport_capacity > 0,
        _ => false,
    };
    assert!(usize::from(stat) < STATS || !has, "a stat index");
    assert!(stat != 13 || !has, "stat 13 is nothing");
    has
}

/// A level's weight against the class's points (`FUN_00626f9a`): 1 for an armour, else 2.
pub fn weight(stat: u8) -> u32 {
    let weight = if (2..=7).contains(&stat) { 1 } else { 2 };
    assert!(weight == 1 || weight == 2, "one or two points");
    weight
}

/// Reads `dbupgrade` into `upgrades`, by position; returns how many.
pub fn load_upgrades(
    file: &[u8],
    upgrades: &mut [Upgrade],
) -> Result<u32, crate::effects::CatalogError> {
    use db::generated::dbupgrade::{RECORD_BYTES, Row};
    let table =
        db::Table::parse(file, RECORD_BYTES).map_err(crate::effects::CatalogError::Table)?;
    if crate::map::index(table.count()) > upgrades.len() {
        return Err(crate::effects::CatalogError::TooMany);
    }
    for position in 0..table.count() {
        let row = Row::new(table.record(position).expect("in range")).expect("whole records");
        let mut made = Upgrade {
            maximum: u8::try_from(row.maximum_level().clamp(0, 16)).expect("clamped"),
            ..Upgrade::default()
        };
        let pairs = [
            (ATTACK, row.attack_increase_fraction(), row.attack_cost_fraction()),
            (2, row.arrow_armor_increase_fraction(), row.arrow_armor_cost_fraction()),
            (3, row.gun_armor_increase_fraction(), row.gun_armor_cost_fraction()),
            (4, row.laser_armor_increase_fraction(), row.laser_armor_cost_fraction()),
            (5, row.missile_armor_increase_fraction(), row.missile_armor_cost_fraction()),
            (6, row.pierce_armor_increase_fraction(), row.pierce_armor_cost_fraction()),
            (7, row.shock_armor_increase_fraction(), row.shock_armor_cost_fraction()),
            (AREA_EFFECT, row.area_effect_increase_fraction(), row.area_effect_cost_fraction()),
            (MANA, row.mana_increase_fraction(), row.mana_cost_fraction()),
            (MORALE, row.morale_increase_fraction(), row.morale_cost_fraction()),
            (HIT_POINTS, row.hit_points_increase_fraction(), row.hit_points_cost_fraction()),
            (RANGE, row.range_increase_fraction(), row.range_cost_fraction()),
            (SPEED, row.speed_increase_fraction(), row.speed_cost_fraction()),
            (
                TRANSPORT_CAPACITY,
                row.transport_capacity_increase_fraction(),
                row.transport_capacity_cost_fraction(),
            ),
        ];
        for (stat, increase, cost) in pairs {
            let clean = |v: f32| if v.is_finite() && v >= 0.0 { v.min(100.0) } else { 0.0 };
            made.increase[usize::from(stat)] = clean(increase);
            made.cost[usize::from(stat)] = clean(cost);
        }
        assert!(made.maximum <= 16, "a clamped maximum");
        upgrades[crate::map::index(position)] = made;
    }
    assert!(table.count() as usize <= upgrades.len(), "a slot per record");
    assert!(upgrades.iter().all(|u| u.maximum <= 16), "small maxima");
    Ok(table.count())
}

/// Each stat's upgrade times in ms, the first level and later ones (`dbworld` rows 57 to 72).
pub fn load_times(world: &[u8]) -> Result<[(u32, u32); STATS], crate::effects::CatalogError> {
    use db::generated::dbworld::{RECORD_BYTES, Row};
    let table =
        db::Table::parse(world, RECORD_BYTES).map_err(crate::effects::CatalogError::Table)?;
    let mut times = [(0u32, 0u32); STATS];
    for (stat, time) in times.iter_mut().enumerate() {
        let position = 57 + u32::try_from(stat).expect("sixteen");
        let Some(row) = table.record(position).and_then(Row::new) else { continue };
        let ms = |v: i32| u32::try_from(v.clamp(0, 3_600_000)).expect("clamped");
        *time = (ms(row.integer_value()), ms(row.second_integer_value()));
    }
    assert!(times.iter().all(|(a, b)| *a <= 3_600_000 && *b <= 3_600_000), "within an hour");
    assert_eq!(times.len(), STATS, "a pair per stat");
    Ok(times)
}

/// One level's step of a whole-number stat (`ApplyIntegerUpgradeLevels_00626ff3`): `_ftol` of
/// `base × fraction` as `FUN_00626fb0` leaves it on the stack, unrounded, then at least 1.
fn whole_step(base: u32, fraction: f32) -> u32 {
    assert!(fraction.is_finite(), "a fraction");
    let step = (X87::load_double(f64::from(base)) * fraction).truncate().max(1);
    assert!(step >= 1, "at least one");
    u32::try_from(step).expect("positive")
}

/// Raises `stat` of a class copy by one level's step from `base` (`FUN_00626fb0`): `base ×
/// fraction`, at least 0.1 for area effect, 0.05 for speed and 1 otherwise.
pub(crate) fn raise_stat(stats: &mut Class, base: &Class, stat: u8, fraction: f32) {
    assert!(ported(stat), "only a ported stat rises");
    // `ApplyFloatUpgradeLevels` 00627030 keeps the step on the stack: `base × fraction`, at least
    // `least`, added to the stat unrounded, one store a level.
    let raised = |stat: f32, value: f32, least: f32| {
        let step = X87::load(value) * fraction;
        let step = if step < least { X87::load(least) } else { step };
        (step + stat).store()
    };
    match stat {
        ATTACK => stats.attack = raised(stats.attack, base.attack, 1.0),
        2..=7 => {
            let slot = ARMOR_SLOTS[usize::from(stat - 2)];
            assert!(slot < 6, "one of the six combat types");
            stats.armor[slot] = raised(stats.armor[slot], base.armor[slot], 1.0);
        }
        AREA_EFFECT => {
            stats.area_effect = raised(stats.area_effect, base.area_effect, 0.1);
            assert!(stats.area_effect.is_finite(), "a reach");
        }
        MORALE => {
            stats.hero_morale = raised(stats.hero_morale, base.hero_morale, 1.0);
            assert!(stats.hero_morale.is_finite(), "a morale");
        }
        // Stat 8 is the flight time when the class has one, else the maximum mana.
        MANA if base.flight_milliseconds > 0 => {
            let gain = whole_step(base.flight_milliseconds, fraction);
            stats.flight_milliseconds = stats.flight_milliseconds.saturating_add(gain);
            assert!(stats.flight_milliseconds >= gain, "flight time never drops");
        }
        MANA => {
            let gain = whole_step(base.mana_maximum, fraction);
            stats.mana_maximum = stats.mana_maximum.saturating_add(gain);
            assert!(stats.mana_maximum >= gain, "mana never drops");
        }
        HIT_POINTS => {
            let gain = whole_step(base.hit_points, fraction);
            stats.hit_points = stats.hit_points.saturating_add(gain);
        }
        RANGE => {
            stats.range = raised(stats.range, base.range, 1.0);
            stats.line_of_sight = raised(stats.line_of_sight, base.range, 1.0);
        }
        SPEED => {
            let speed = raised(stats.maximum_velocity, base.maximum_velocity, 0.05);
            crate::classes::set_speed(stats, base, speed);
        }
        // Stat 12 raises the whole-number repair rate (`stats+0x140`, class `+0x554`) by the
        // least step, 1: its fraction stays 0 (00626fb0 jumps past the read and the 0.1).
        REPAIR => {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a rate")]
            let gain = whole_step(base.repair_rate.clamp(0.0, 1e6) as u32, 0.0);
            stats.repair_rate = (stats.repair_rate + gain as f32).min(1e6);
            assert!(stats.repair_rate.is_finite(), "a rate");
        }
        // Stat 15 raises a transport's room (`stats+0x14c`, class `+0x54c`).
        TRANSPORT_CAPACITY => {
            let gain = whole_step(base.transport_capacity, fraction);
            stats.transport_capacity = stats.transport_capacity.saturating_add(gain);
            assert!(stats.transport_capacity >= gain, "room never drops");
        }
        _ => {}
    }
    assert!(fraction > 0.0, "a positive step");
    assert!(usize::from(stat) < STATS, "a stat index");
}

impl World<'_> {
    /// `owner`'s copy of class `class`.
    pub(crate) fn stats_mut(&mut self, owner: u8, class: u16) -> &mut Class {
        let classes = self.rules.classes.len();
        assert!(usize::from(class) < classes, "a class of the rules");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        &mut self.stats[usize::from(owner) * classes + usize::from(class)]
    }

    /// The level a stat would reach next for `owner`'s class: 1, plus bought, plus queued.
    pub(crate) fn next_level(kind: &Class, stat: u8) -> u32 {
        let queued = kind.upgrade_queue[..usize::from(kind.upgrade_queued)]
            .iter()
            .filter(|s| **s == stat)
            .count();
        let level =
            1 + u32::from(kind.bought[usize::from(stat)]) + u32::try_from(queued).expect("small");
        assert!(level >= 1, "levels start at 1");
        assert!(queued <= QUEUE_MAX, "a bounded queue");
        level
    }

    /// The price of the level `level` of `stat` for `owner`'s `class`, before the cost hook: of
    /// each resource the unit's price **as the player pays it now** (`GetCost(slot, 0, 1.0)`,
    /// node slot 3, 005be8b4: the civilization's cut, the wonder's and the variant's factors,
    /// already truncated), times the level times the stat's cost fraction, stored as a float,
    /// plus 0.0001, on the stack, then `_ftol` (`PayUpgrade` 0055bfba to 0055bfe8, and the same
    /// in `RefundUpgrade` 005547af to 005547dd and `CanPayUpgrade` 00555a06).
    pub(crate) fn upgrade_price(
        &self,
        owner: u8,
        class: u16,
        stat: u8,
        level: u32,
    ) -> [i32; crate::world::STOCKPILE_SLOTS] {
        assert!(level <= 1 << 16, "a level of a class");
        let fraction = self.upgrade_of(self.kind(owner, class)).cost[usize::from(stat)];
        // The class's own tech (`DAT_009418a0`'s `+0x4e0`), not the player's copy.
        let tech_id = self.rules.classes[usize::from(class)].tech_id;
        let Some(tech) = crate::techs::find(self.rules.techs, tech_id) else {
            return [0; crate::world::STOCKPILE_SLOTS];
        };
        let share = (X87::load_double(f64::from(level)) * fraction).store();
        let mut price = self.price(owner, class, tech);
        (price[0], price[1]) = (0, 0);
        for amount in &mut price[2..] {
            let cost = X87::load_double(f64::from(*amount));
            *amount = (cost * share + crate::variant::PRICE_NUDGE).truncate();
        }
        assert!(price.iter().all(|p| *p >= 0), "prices are never negative");
        assert_eq!(price[..2], [0, 0], "slots 0 and 1 hold no resource");
        price
    }

    pub(crate) fn upgrade_of(&self, kind: &Class) -> Upgrade {
        let found = usize::try_from(kind.upgrade)
            .ok()
            .and_then(|u| self.rules.catalog.upgrades.get(u))
            .copied()
            .unwrap_or_default();
        assert!(found.maximum <= 16, "small maxima");
        assert!(
            found.increase.iter().chain(&found.cost).all(|f| *f >= 0.0),
            "fractions are not negative"
        );
        found
    }

    /// The increase fraction of `stat` for `player`'s `class` (0 when it has no upgrade). The
    /// status box dims a stat whose fraction is 0 (`EEUIBUpgrade::virtual_38` 0064050d).
    pub fn upgrade_fraction(&self, player: u8, class: u16, stat: u8) -> f32 {
        if usize::from(class) >= self.rules.classes.len() || usize::from(stat) >= STATS {
            return 0.0;
        }
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let fraction = self.upgrade_of(self.kind(player, class)).increase[usize::from(stat)];
        assert!(fraction >= 0.0, "never negative");
        assert!(fraction.is_finite(), "a number");
        fraction
    }

    /// Whether `player` may queue another level of `stat` for its `class` (`FUN_00556c16`,
    /// without the price): a ported stat, room in the queue, below the record's maximum and
    /// within the class's points.
    pub fn improvable(&self, player: u8, class: u16, stat: u8) -> bool {
        if usize::from(class) >= self.rules.classes.len() || !ported(stat) {
            return false;
        }
        let kind = self.kind(player, class);
        assert!(usize::from(kind.upgrade_queued) <= QUEUE_MAX, "a bounded queue");
        if usize::from(kind.upgrade_queued) >= QUEUE_MAX {
            return false;
        }
        // `CanBuyUpgrade` (00555575): the class has a tech, the stat an increase fraction above
        // zero and the class the stat.
        if !self.upgrade_offered(player, class, stat) {
            return false;
        }
        let level = Self::next_level(kind, stat);
        let used: u32 = (0..u8::try_from(STATS).expect("sixteen"))
            .map(|s| (Self::next_level(kind, s) - 1) * weight(s))
            .sum();
        let allowed =
            level <= u32::from(self.upgrade_of(kind).maximum) && used + weight(stat) <= POINTS;
        assert!(!allowed || used + weight(stat) <= POINTS, "within the points");
        assert!(level >= 1, "a level");
        allowed
    }

    /// The first tests of `CanBuyUpgrade` (00555575) and `CanStartUpgrade` (00555954): the
    /// class has a tech, `stat` is not 12 and has an increase fraction above zero, and the
    /// class's base has the stat (`class_has_stat`).
    fn upgrade_offered(&self, player: u8, class: u16, stat: u8) -> bool {
        let kind = self.kind(player, class);
        // The class's own tech (`class+0x4e0`), not the player's copy.
        let base = &self.rules.classes[usize::from(class)];
        let has_tech = crate::techs::find(self.rules.techs, base.tech_id).is_some();
        let fraction =
            if stat == REPAIR { 0.0 } else { self.upgrade_of(kind).increase[usize::from(stat)] };
        assert!(usize::from(stat) < STATS, "a stat index");
        assert!(fraction >= 0.0, "fractions are not negative");
        has_tech && fraction > 0.0 && class_has_stat(base, stat)
    }

    /// The points `owner`'s levels of `class` took (the class record's `+0x48`), which the
    /// portrait shows, at most dbworld row 47's ten (0064297d).
    pub fn points_bought(&self, owner: u8, class: u16) -> u32 {
        let kind = self.kind(owner, class);
        let stats = 0..u8::try_from(STATS).expect("sixteen");
        let points = stats.map(|s| u32::from(kind.bought[usize::from(s)]) * weight(s)).sum();
        assert!(points > 0 || kind.bought.iter().all(|b| *b == 0), "a level takes a point");
        assert!(points <= 0xff * 2 * 16, "sixteen stats' levels");
        points
    }

    /// `CanStartUpgrade` (00555954), asked as the queue's head starts: the first tests, the
    /// levels bought (not those queued) plus this one within the points, and the stat's
    /// current level within the maximum.
    pub(crate) fn upgrade_startable(&self, owner: u8, class: u16, stat: u8) -> bool {
        assert!(usize::from(stat) < STATS, "a stat of the sixteen");
        if !self.upgrade_offered(owner, class, stat) {
            return false;
        }
        let kind = self.kind(owner, class);
        let bought = self.points_bought(owner, class);
        let level = 1 + u32::from(kind.bought[usize::from(stat)]);
        assert!(level >= 1, "levels start at 1");
        bought + weight(stat) <= POINTS && level <= u32::from(self.upgrade_of(kind).maximum)
    }

    /// Whether `player` holds the price of the next level of `stat` for its `class`
    /// (`CanPayUpgrade_00555a06`, asked by `CanBuyUpgrade` 00555575 last): as [`World::pay`]
    /// takes it, after the player's cost hook. A class with no tech has no price to pay.
    pub fn upgrade_payable(&self, player: u8, class: u16, stat: u8) -> bool {
        assert!(usize::from(stat) < STATS, "a stat of the sixteen");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the table");
        let level = Self::next_level(self.kind(player, class), stat);
        let price = self.adjusted(player, &self.upgrade_price(player, class, stat, level));
        let held = &self.player_state(player).stockpile;
        held.iter().zip(&price).all(|(have, cost)| have >= cost)
    }

    /// A command from `player` to buy the next level of `stat` for the class of its unit `unit`
    /// (`EEMImproveUnit::Execute` 004bfc0d).
    pub(crate) fn order_improve(&mut self, player: u8, unit: u32, stat: u8) {
        let Some(index) = self.owned(player, unit) else { return };
        let class = self.units[crate::map::index(index)].class;
        if !self.improvable(player, class, stat) {
            return;
        }
        let kind = *self.kind(player, class);
        let upgrade = self.upgrade_of(&kind);
        let level = Self::next_level(&kind, stat);
        assert!(ported(stat), "a ported stat");
        let price = self.upgrade_price(player, class, stat, level);
        if !self.pay(player, &price) {
            return;
        }
        // The level only joins the queue (`FUN_005544d8`, its map entry made with a zero
        // timer): the player's upkeep starts it later in this tick and counts it down from the
        // next (`EEPlayer::UpdateUpkeep` 0055c802), so a level takes its whole time.
        let stats = self.stats_mut(player, class);
        stats.upgrade_queue[usize::from(stats.upgrade_queued)] = stat;
        stats.upgrade_queued += 1;
        assert!(usize::from(stats.upgrade_queued) <= QUEUE_MAX, "room was checked");
        self.rosters.upgrades(player, class);
        assert!(level <= u32::from(upgrade.maximum), "below the maximum");
    }

    /// The time a level of `stat` takes: the first level's, or a later one's.
    pub(crate) fn upgrade_time(&self, kind: &Class, stat: u8) -> i32 {
        let (first, later) =
            self.rules.catalog.upgrade_times.get(usize::from(stat)).copied().unwrap_or((0, 0));
        let time = if kind.bought[usize::from(stat)] == 0 { first } else { later };
        assert!(time <= 3_600_000, "within an hour");
        assert!(usize::from(stat) < STATS, "a stat index");
        i32::try_from(time.max(1)).expect("within an hour")
    }

    /// A command from `player` to take back queued levels of `stat`
    /// (`EEMRemoveImprovement::Execute` 004bba03): the named unit, anyone's with hit points,
    /// only says which class, and **each** of the sender's selected units of that class takes
    /// back one level, so three selected take back three.
    pub(crate) fn order_unimprove(&mut self, player: u8, named: u32, stat: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let Some(class) = self.unit(named).filter(|u| u.hit_points > 0).map(|u| u.class) else {
            return;
        };
        // A copy: taking a level back never changes the selection.
        let selected = self.moves.selected.order[usize::from(player)];
        let count = usize::from(self.moves.selected.count[usize::from(player)]);
        for &id in &selected[..count] {
            if self.unit(id).is_some_and(|u| u.hit_points > 0 && u.class == class) {
                self.cancel_upgrade(player, class, stat);
            }
        }
        assert!(count <= crate::group_move::MEMBERS_MAX, "a bounded selection");
    }

    /// `CancelQueuedUpgrade_005596d5` as 004bba03 asks it: the first level of `stat` behind the
    /// head of the class's queue, or the head when none waits behind it
    /// (`RemoveLastQueuedUpgrade_00556bb4` counts from the second), is dropped and refunded.
    ///
    /// The running time is the queue's, not the level's, and the original clears it only when
    /// the class's queue is the **first** of the player's map (00559814: the entry against the
    /// map's begin, where the queue's begin was surely meant), whichever level was dropped. So
    /// dropping a level behind the first class's head starts its head again, and dropping
    /// another class's head leaves its time to the level behind it.
    fn cancel_upgrade(&mut self, player: u8, class: u16, stat: u8) {
        let kind = self.kind(player, class);
        let queued = &kind.upgrade_queue[..usize::from(kind.upgrade_queued)];
        let behind = queued.iter().skip(1).position(|s| *s == stat).map(|at| at + 1);
        let head = queued.first().filter(|s| **s == stat).map(|_| 0);
        let Some(at) = behind.or(head) else { return };
        assert!(at < QUEUE_MAX, "an item of the queue");
        let first = (0..class).all(|c| self.kind(player, c).upgrade_queued == 0);
        let level = Self::next_level(self.kind(player, class), stat) - 1;
        let price = self.upgrade_price(player, class, stat, level);
        // Each amount passes the player's cost hook, as paying did (`RefundUpgrade` 0055473f).
        let price = self.adjusted(player, &price);
        let stats = self.stats_mut(player, class);
        stats.upgrade_queue.copy_within(at + 1.., at);
        stats.upgrade_queued -= 1;
        // An emptied queue leaves the map, its time with it.
        if first || stats.upgrade_queued == 0 {
            stats.upgrade_milliseconds = 0.0;
        }
        self.give_back(player, &price);
        assert!(level >= 1, "a queued level has a price");
        assert!(usize::from(self.kind(player, class).upgrade_queued) < QUEUE_MAX, "one fewer");
    }

    /// A convert-units effect's first step (`EEUnitClassUpgrade::Apply_00627855`, the old
    /// class's stats handed the new one's): every level `owner` bought of `from` is bought of
    /// `to` too, stat by stat (`ApplyUpgradeLevelsToClass_006267ee`, `ApplyUpgradeLevel_00627078`
    /// each), each step from `to`'s own base, on top of any level `to` already has. `from` keeps
    /// its own, nothing is paid, and no standing unit of `to` is rescaled. A class with no
    /// upgrade record takes none.
    pub(crate) fn inherit_levels(&mut self, owner: u8, from: u16, to: u16) {
        assert_ne!(from, to, "a conversion changes the class");
        if !self.has_upgrade(owner, to) {
            return;
        }
        let levels = self.kind(owner, from).bought;
        let base = self.rules.classes[usize::from(to)];
        for (stat, count) in (0u8..).zip(levels).filter(|(_, count)| *count > 0) {
            let fraction = self.step_fraction(owner, to, stat);
            if stat == SPEED {
                self.hold_class_attitudes(owner, to);
            }
            let stats = self.stats_mut(owner, to);
            let bought = &mut stats.bought[usize::from(stat)];
            *bought = bought.saturating_add(count);
            // Repair (12), stat 13 and transport capacity (15) change nothing the port keeps.
            if ported(stat) {
                for _ in 0..count {
                    raise_stat(stats, &base, stat, fraction);
                }
            }
        }
        assert_eq!(self.kind(owner, from).bought, levels, "the old class keeps its own");
        let both = self.kind(owner, to).bought.iter().zip(levels);
        assert!(both.into_iter().all(|(new, old)| *new >= old), "at least the old class's");
    }

    /// A convert-units effect moves `owner`'s upgrade queue for `from`, its levels and the
    /// head's time left, to `to`, replacing whatever `to` had queued, and empties `from`'s
    /// (`EEPlayer::RedirectUnitClass_00555e0b`: the map entry at `+0x920` copied, then erased).
    /// Nothing moves when `from` has nothing queued (no entry in the map). The levels were
    /// paid for, so none is refunded **[sure]**; the overwritten levels of `to` are lost, as
    /// the original overwrites them **[sure for the copy; that `to` had any is unlikely]**.
    pub(crate) fn redirect_upgrades(&mut self, owner: u8, from: u16, to: u16) {
        assert_ne!(from, to, "a conversion changes the class");
        let moved = *self.kind(owner, from);
        if moved.upgrade_queued == 0 {
            return;
        }
        let target = self.stats_mut(owner, to);
        target.upgrade_queue = moved.upgrade_queue;
        target.upgrade_queued = moved.upgrade_queued;
        target.upgrade_milliseconds = moved.upgrade_milliseconds;
        self.rosters.upgrades(owner, to);
        self.clear_upgrades(owner, from);
        assert_eq!(self.kind(owner, to).upgrade_queued, moved.upgrade_queued, "moved whole");
    }

    /// Empties `owner`'s upgrade queue for `class` without applying or refunding it
    /// (`FUN_00555c1a`, erasing the class's entry of the map at `+0x920`; its other caller is
    /// the cheat that buys every upgrade, `MaxOutAllUpgrades_00520e8a`).
    pub(crate) fn clear_upgrades(&mut self, owner: u8, class: u16) {
        let stats = self.stats_mut(owner, class);
        stats.upgrade_queue = [0; QUEUE_MAX];
        stats.upgrade_queued = 0;
        stats.upgrade_milliseconds = 0.0;
        assert_eq!(self.kind(owner, class).upgrade_queued, 0, "emptied");
        assert_eq!(self.kind(owner, class).upgrade_milliseconds, 0.0, "no head");
    }

    /// One tick of each of `owner`'s classes' upgrade queues, in its upkeep
    /// (`EEPlayer::UpdateUpkeep` 0055c802). The time left counts down by the tick's unrounded
    /// milliseconds (`EEPhysics+0x98`) and is stored as a float (0055c9c1 to 0055c9ca), where
    /// production counts whole ones: at speed 1.25 a tick is 62.5 of them, not 62.
    pub(crate) fn update_upgrades_of(&mut self, owner: u8) {
        let classes = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
        let mut next = 0;
        // Only those that may have one queued (`crate::rosters`): this is every tick's.
        while let Some(class) = self.rosters.upgrading_from(owner, next) {
            next = class + 1;
            let kind = self.kind(owner, class);
            if kind.upgrade_queued == 0 {
                self.rosters.upgraded(owner, class);
                continue;
            }
            if kind.upgrade_milliseconds == 0.0 {
                self.start_upgrade(owner, class);
                continue;
            }
            let tick = self.time_step().milliseconds;
            let instant = self.players[usize::from(owner)].instant_build;
            let stats = self.stats_mut(owner, class);
            stats.upgrade_milliseconds -= tick;
            // The instant-build cheat holds what is left at 1 ms (`+0xb41`, above 1.0).
            if instant && stats.upgrade_milliseconds > 1.0 {
                stats.upgrade_milliseconds = 1.0;
            }
            if stats.upgrade_milliseconds <= 0.0 {
                let stat = stats.upgrade_queue[0];
                stats.upgrade_queue.copy_within(1.., 0);
                stats.upgrade_queued -= 1;
                stats.upgrade_milliseconds = 0.0;
                self.apply_level(owner, class, stat);
                assert!(self.kind(owner, class).bought[usize::from(stat)] > 0, "a level bought");
                // The next level starts at once, in the same pass (the finished branch
                // jumps back to slot 54, `StartNextUpgrade` 0055a5cc).
                self.start_upgrade(owner, class);
            }
        }
        assert!(self.stats.len() >= usize::from(classes), "a copy per player");
        assert!(classes > 0 || self.stats.is_empty(), "classes or nothing");
    }

    /// A loaded game's queued levels are bought again, as each player's update after a load does
    /// (`EEPlayer::Update` 0055a091, at 0055a30e to 0055a3bc, its civilization applied before):
    /// each class's queue is emptied and its levels put back in order through `CanBuyUpgrade`
    /// (00555575). Nothing is paid, but the price is still asked, so a level already paid for is
    /// lost when its owner no longer holds its price once more. The level behind a lost head
    /// takes the time left; an emptied queue leaves the map, its time with it. A fault of the
    /// original's, kept because every peer that loads the file does the same.
    pub fn rebuy_loaded_levels(&mut self) {
        if self.as_saved {
            return;
        }
        let classes = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
        for owner in 0..self.player_count() {
            for class in 0..classes {
                if self.kind(owner, class).upgrade_queued > 0 {
                    self.rebuy_levels(owner, class);
                }
            }
        }
        assert!(self.stats.len() >= usize::from(classes), "a copy per player");
    }

    /// `owner`'s queue for `class`, bought again ([`World::rebuy_loaded_levels`]).
    fn rebuy_levels(&mut self, owner: u8, class: u16) {
        let kind = self.stats_mut(owner, class);
        let (queue, queued) = (kind.upgrade_queue, kind.upgrade_queued);
        kind.upgrade_queued = 0;
        for stat in &queue[..usize::from(queued)] {
            if self.improvable(owner, class, *stat) && self.upgrade_payable(owner, class, *stat) {
                let kind = self.stats_mut(owner, class);
                kind.upgrade_queue[usize::from(kind.upgrade_queued)] = *stat;
                kind.upgrade_queued += 1;
            }
        }
        let kind = self.stats_mut(owner, class);
        if kind.upgrade_queued == 0 {
            kind.upgrade_milliseconds = 0.0;
        }
        assert!(queued > 0, "a queue to buy again");
        assert!(kind.upgrade_queued <= queued, "none added");
    }

    /// Starts the head of `owner`'s upgrade queue for `class`, if any (`StartNextUpgrade`
    /// 0055a5cc): its timer becomes the stat's time from `dbworld`, the first level's while the
    /// stat has none, a later level's after; 1 ms under the typed instant-build cheat (`+0xb41`,
    /// `CheatToggleInstantBuild` 00520f75, `crate::cheats`).
    fn start_upgrade(&mut self, owner: u8, class: u16) {
        let kind = self.kind(owner, class);
        if kind.upgrade_queued == 0 {
            return;
        }
        // A head no longer buyable waits with no time set, asked again each tick
        // (`StartNextUpgrade` 0055a5cc returns before the timer).
        if !self.upgrade_startable(owner, class, kind.upgrade_queue[0]) {
            return;
        }
        let kind = self.kind(owner, class);
        let instant = self.players[usize::from(owner)].instant_build;
        let time = if instant { 1 } else { self.upgrade_time(kind, kind.upgrade_queue[0]) };
        #[allow(clippy::cast_precision_loss, reason = "within an hour, exact below 2^24")]
        let left = time as f32;
        self.stats_mut(owner, class).upgrade_milliseconds = left;
        assert!(time >= 1, "a started level has time left");
        assert!(self.kind(owner, class).upgrade_queued > 0, "a head to start");
    }

    /// A finished level (`ChangeUpgradeLevel_0055c0e0`): the stat rises by `base × fraction` (0.1
    /// when 0), at least 0.05 for speed and 1 otherwise. The owner's units of the class keep
    /// their share of what changed: hit points rounded up, a flier's time left aloft and mana
    /// rounded down; and for range, which carries the line of sight with it, every one stops
    /// seeing before the change (unit slot 9) and sees again after (slot 3).
    pub(crate) fn apply_level(&mut self, owner: u8, class: u16, stat: u8) {
        assert!(ported(stat), "only ported stats are queued");
        let base = self.rules.classes[usize::from(class)];
        let fraction = self.step_fraction(owner, class, stat);
        if stat == RANGE {
            self.class_sight(owner, class, false);
        }
        if stat == SPEED {
            self.hold_class_attitudes(owner, class);
        }
        let stats = self.stats_mut(owner, class);
        stats.bought[usize::from(stat)] = stats.bought[usize::from(stat)].saturating_add(1);
        let old = *stats;
        raise_stat(stats, &base, stat, fraction);
        let new = *stats;
        match stat {
            RANGE => self.class_sight(owner, class, true),
            HIT_POINTS => {
                self.rescale_health(owner, class, (old.hit_points, new.hit_points), true);
            }
            MANA if base.flight_milliseconds > 0 => {
                let change = (old.flight_milliseconds, new.flight_milliseconds);
                self.rescale_units(owner, class, change, true, |unit, change| {
                    unit.flight_milliseconds = share_kept(unit.flight_milliseconds, change);
                });
            }
            MANA => {
                let change = (old.mana_maximum, new.mana_maximum);
                self.rescale_units(owner, class, change, true, |unit, change| {
                    unit.mana = share_kept(unit.mana, change);
                });
            }
            _ => {}
        }
        assert!(new.hit_points >= old.hit_points, "upgrades never lower health");
    }

    /// The fraction of the class's base one level of `stat` adds (`FUN_00626fb0`): the
    /// upgrade's increase fraction, or 0.1 when that is 0.
    pub(crate) fn step_fraction(&self, owner: u8, class: u16, stat: u8) -> f32 {
        let fraction = match self.upgrade_of(self.kind(owner, class)).increase[usize::from(stat)] {
            f if f > 0.0 => f,
            _ => 0.1,
        };
        assert!(fraction > 0.0, "a positive step");
        assert!(fraction.is_finite(), "a number");
        fraction
    }

    /// `owner`'s units of `class` with hit points keep their share of the maximum, rounded up
    /// ([`share_raised`]); an unfinished building (`+0x340` not 1) keeps what it has been
    /// given (0055c21a, 005ba67e).
    pub(crate) fn rescale_health(
        &mut self,
        owner: u8,
        class: u16,
        change: (u32, u32),
        listed: bool,
    ) {
        self.rescale_units(owner, class, change, listed, |unit, change| {
            if !unit.foundation && unit.hit_points > 0 {
                unit.hit_points = share_raised(unit.hit_points, change);
            }
        });
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Runs `keep` on each of `owner`'s living units of `class`, held ones too, after a maximum
    /// of the class went from the first of `change` to the second; nothing when it was 0.
    /// With `listed`, for an upgrade's level, only those on the player's list (`+0x450`, which
    /// `ChangeUpgradeLevel_0055c0e0` alone walks): a unit made or rebuilt this tick joins it at
    /// the tick's end and keeps what it was made with. A tech's walks those waiting too.
    pub(crate) fn rescale_units(
        &mut self,
        owner: u8,
        class: u16,
        change: (u32, u32),
        listed: bool,
        keep: impl Fn(&mut crate::units::Unit, (u32, u32)),
    ) {
        if change.0 == 0 || change.0 == change.1 {
            return;
        }
        let mut kept = 0u32;
        for index in 0..self.unit_count {
            let unit = &self.units[crate::map::index(index)];
            if !unit.alive || unit.owner != owner || unit.class != class {
                continue;
            }
            if listed && self.waits_to_be_added(index) {
                continue;
            }
            keep(&mut self.units[crate::map::index(index)], change);
            kept += 1;
        }
        assert!(kept <= self.unit_count, "each unit once");
        assert!(change.0 > 0, "a share of something");
    }
}

/// `value / old × new` on the x87, as the original computes a living unit's share of a changed
/// maximum (`fild`, `fidiv`, `fimul`).
fn share(value: u32, (old, new): (u32, u32)) -> X87 {
    assert!(old > 0, "a share of something");
    let wide = |value: u32| X87::load_double(f64::from(value));
    let share = wide(value) / wide(old) * wide(new);
    assert!(share.double() >= 0.0, "a share is not negative");
    share
}

/// The share truncated (0055c2b0, 0055c2f6): what is left of a flight or of the mana.
fn share_kept(value: u32, change: (u32, u32)) -> u32 {
    let kept = u32::try_from(share(value, change).truncate()).unwrap_or(0);
    assert!(value > 0 || kept == 0, "nothing of nothing");
    kept
}

/// The share stored as an `f32` and rounded up (0055c239..0055c250, 005ba67e): its nearest whole
/// number, one more when that is below it.
pub(crate) fn share_raised(value: u32, change: (u32, u32)) -> u32 {
    let stored = X87::load(share(value, change).store());
    let nearest = stored.round();
    let below = X87::load_double(f64::from(nearest)) < stored;
    let raised = u32::try_from(nearest.saturating_add(i32::from(below))).unwrap_or(0);
    assert!(value > 0 || raised == 0, "nothing of nothing");
    raised
}

#[cfg(test)]
mod tests {
    extern crate std;

    use crate::classes::Class;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// A fixture whose class 1 has a tech (9990, free) and an upgrade raising `stats` by a
    /// tenth, to a maximum of 2: what `CanBuyUpgrade` (00555575) asks before anything else.
    fn buyable(stats: &[u8]) -> Fixture {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        fixture.techs.push(crate::techs::Tech { id: 9990, object: 1, ..Default::default() });
        let mut upgrade = super::Upgrade { maximum: 2, ..super::Upgrade::default() };
        for stat in stats {
            upgrade.increase[usize::from(*stat)] = 0.1;
        }
        fixture.upgrades = std::vec![upgrade];
        fixture
    }

    /// Each stat's increase and cost fraction comes from the record's field `LoadUpgrades`
    /// (004d67ce, 004d6863 to 004d6936) copies to its pair: the record starts at `ebp-0xf8`, so
    /// the gun armour (stat 3, `EEUpgrade+0x1c` and `+0x20`) takes 0xb8 and 0x80, and the pierce
    /// armour (stat 6) 0x7c, before the gun, laser and missile armours'.
    #[test]
    fn each_stat_reads_its_own_fields() {
        const FIELDS: [(u8, usize, usize); 14] = [
            (0, 0x94, 0xd0),
            (1, 0x64, 0x9c),
            (2, 0x78, 0xb0),
            (3, 0x80, 0xb8),
            (4, 0x84, 0xbc),
            (5, 0x88, 0xc0),
            (6, 0x7c, 0xb4),
            (7, 0x74, 0xac),
            (8, 0x8c, 0xc4),
            (9, 0x68, 0xa0),
            (10, 0x90, 0xc8),
            (11, 0x70, 0xa8),
            (14, 0x6c, 0xa4),
            (15, 0x98, 0xd4),
        ];
        let mut file = std::vec![0u8; 4 + 240];
        file[0] = 1;
        let of = |offset: usize| f32::from(u8::try_from(offset).unwrap()) / 256.0;
        for (_, increase, cost) in FIELDS {
            for offset in [increase, cost] {
                file[4 + offset..8 + offset].copy_from_slice(&of(offset).to_le_bytes());
            }
        }
        let mut upgrades = [super::Upgrade::default(); 1];
        assert_eq!(super::load_upgrades(&file, &mut upgrades).unwrap(), 1);
        for (stat, increase, cost) in FIELDS {
            let read = [upgrades[0].increase, upgrades[0].cost].map(|f| f[usize::from(stat)]);
            let same = read.map(f32::to_bits) == [of(increase), of(cost)].map(f32::to_bits);
            assert!(same, "stat {stat}: {read:?}");
        }
    }

    /// A stat is not offered for sale with an increase fraction of 0, when the class lacks it
    /// (no flag for an armour), or when the class has no tech (`CanBuyUpgrade` 00555575,
    /// `ClassHasUpgradeStat` 006266b5); with all three it is.
    #[test]
    fn only_a_stat_the_class_has_is_for_sale() {
        let mut fixture = buyable(&[super::HIT_POINTS, 7]);
        fixture.classes[1].hit_points = 50;
        let world = fixture.world(5);
        assert!(world.improvable(1, 1, super::HIT_POINTS), "a fraction, a tech, hit points");
        assert!(!world.improvable(1, 1, super::ATTACK), "no increase fraction");
        assert!(!world.improvable(1, 1, 7), "no shock flag");
        assert!(!super::class_has_stat(&Class::default(), 13), "13 never");
        let mut untech = buyable(&[super::HIT_POINTS]);
        untech.classes[1].hit_points = 50;
        untech.classes[1].tech_id = 100_000;
        assert!(!untech.world(5).improvable(1, 1, super::HIT_POINTS), "no tech");
    }

    /// Fighters (class 1, 50 hit points) with two levels of hit points and one of attack bought
    /// are converted to class 3 (80 hit points, attack 20), which has bought one of hit points
    /// itself: class 3 comes to three levels and one, each step a tenth of its own base, the
    /// fighters keep theirs, nothing is paid, and the converted unit has its share of the new
    /// maximum. Another player's class 3 is as it was.
    #[test]
    fn a_converted_class_takes_the_levels_bought() {
        let mut fixture = buyable(&[super::HIT_POINTS, super::ATTACK]);
        fixture.classes[3] = Class { hit_points: 80, attack: 20.0, ..fixture.classes[1] };
        fixture.classes[1].hit_points = 50;
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        for (class, stat) in [(1, 0), (1, 0), (1, 1), (3, 0)] {
            let stat = [super::HIT_POINTS, super::ATTACK][stat];
            world.apply_level(1, class, stat);
        }
        assert_eq!(world.kind(1, 1).hit_points, 60, "two levels of 5");
        let before = (*world.kind(1, 1), world.players[1].stockpile);
        world.convert_units(1, 1, 3);
        let new = *world.kind(1, 3);
        let bought = |stat: u8| new.bought[usize::from(stat)];
        assert_eq!((bought(super::HIT_POINTS), bought(super::ATTACK)), (3, 1));
        assert_eq!((new.hit_points, new.attack), (80 + 3 * 8, 22.0), "steps of its own base");
        let after = (*world.kind(1, 1), world.players[1].stockpile);
        assert_eq!((after.0.bought, after.1), (before.0.bought, before.1), "kept, unpaid");
        assert_eq!(world.kind(2, 3).hit_points, 80, "another player's");
        assert_eq!(world.unit(fighter).unwrap().hit_points, 104, "whole, at the new maximum");
    }

    /// A fighter class (50 hit points, made for 100 food) whose upgrade raises hit points at a
    /// cost fraction of 0.5, to a maximum of 2: the first level costs 50 food and, after its
    /// second, adds 5 (a tenth), the living fighter keeping its share; the second costs 100, a
    /// third is refused, and a queued level taken back is refunded in full.
    #[test]
    fn upgrades_raise_a_class() {
        let mut fixture = Fixture::new();
        fixture.classes[1].upgrade = 0;
        fixture.classes[1].tech_id = 9990;
        fixture.techs.push(crate::techs::Tech {
            id: 9990,
            costs: [0, 0, 100, 0, 0, 0, 0],
            object: 1,
            ..crate::techs::Tech::default()
        });
        let mut upgrade = super::Upgrade { maximum: 2, ..super::Upgrade::default() };
        upgrade.cost[usize::from(super::HIT_POINTS)] = 0.5;
        upgrade.increase[usize::from(super::HIT_POINTS)] = 0.1;
        fixture.upgrades = std::vec![upgrade];
        fixture.upgrade_times = std::vec![(1000, 2000); super::STATS];
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 1000, 0, 0, 0, 0]);
        let fighter = world.spawn(1, 1, 5.5, 5.5, Some(25)).unwrap();
        let order = |tick, sequence, action| Command { tick, player: 1, sequence, action };
        let improve = Action::Improve { unit: fighter, stat: super::HIT_POINTS };
        world.submit(order(0, 0, improve)).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 950, "the first level costs 50");
        for _ in 0..25 {
            world.step();
        }
        assert_eq!(world.kind(1, 1).hit_points, 55, "a tenth of 50 more");
        assert_eq!(world.unit(fighter).unwrap().hit_points, 28, "half health kept, rounded up");
        let tick = world.tick();
        world.submit(order(tick, 1, improve)).unwrap();
        world.submit(order(tick, 2, improve)).unwrap();
        world.step();
        assert_eq!(
            world.player(1).unwrap().stockpile[2],
            850,
            "the second costs 100, a third refused"
        );
        let unimprove = Action::Unimprove { unit: fighter, stat: super::HIT_POINTS };
        world.submit(order(tick + 1, 3, Action::Select { unit: fighter })).unwrap();
        world.submit(order(tick + 1, 4, unimprove)).unwrap();
        world.step();
        assert_eq!(world.player(1).unwrap().stockpile[2], 950, "taken back, refunded");
        assert_eq!(world.kind(1, 1).upgrade_queued, 0, "nothing queued");
    }

    /// A level costs its share of what the player pays for the unit now (`PayUpgrade` 0055bf4a
    /// asks the tech node's slot 3): with the civilization's cut of a fifth, a 100 food fighter
    /// costs 80 and its levels at a half 40 and 80, not 50 and 100. Another
    /// player pays in full.
    #[test]
    fn a_level_costs_a_share_of_the_cut_price() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        fixture.upgrades[0].cost = [0.5; super::STATS];
        fixture.techs.last_mut().expect("the class's own").costs[2] = 100;
        let mut world = fixture.world(5);
        world.stats_mut(1, 1).cost_cut = 0.2;
        let price = |world: &crate::world::World<'_>, player: u8, level: u32| {
            world.upgrade_price(player, 1, super::HIT_POINTS, level)[2]
        };
        assert_eq!((price(&world, 1, 1), price(&world, 1, 2)), (40, 80), "cut by a fifth");
        assert_eq!((price(&world, 2, 1), price(&world, 2, 2)), (50, 100), "in full");
    }

    /// `EEMRemoveImprovement::Execute` (004bba03): each selected unit of the class takes one
    /// level back, the first of the stat behind the head before the head itself, and the time
    /// running is cleared only for the lowest class with a queue (00559814), whatever was
    /// dropped.
    #[test]
    fn each_selected_unit_takes_a_level_back() {
        let (a, b) = (super::HIT_POINTS, super::HIT_POINTS - 1);
        let mut fixture = buyable(&[a]);
        fixture.classes[2] = fixture.classes[1];
        let mut world = fixture.world(5);
        let units = [(1u16, 5.5), (1, 6.5), (2, 7.5)]
            .map(|(class, x)| world.spawn(1, class, x, 5.5, None).unwrap());
        for (sequence, unit) in (0..).zip(units) {
            let action = Action::Select { unit };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        world.step();
        let set = |world: &mut crate::world::World<'_>, class: u16, queue: &[u8]| {
            let stats = world.stats_mut(1, class);
            stats.upgrade_queue[..queue.len()].copy_from_slice(queue);
            stats.upgrade_queued = u8::try_from(queue.len()).unwrap();
            stats.upgrade_milliseconds = 700.0;
        };
        let state = |world: &crate::world::World<'_>, class: u16| {
            let kind = world.kind(1, class);
            let queue = &kind.upgrade_queue[..usize::from(kind.upgrade_queued)];
            (queue.to_vec(), kind.upgrade_milliseconds)
        };
        // Two units of class 1: the third item, then the fifth; the head's time is cleared.
        set(&mut world, 1, &[a, b, a, b, a]);
        world.order_unimprove(1, units[0], a);
        assert_eq!(state(&world, 1), (std::vec![a, b, b], 0.0), "two behind the head");
        // Class 2 is not the first with a queue: its head goes and leaves its time.
        set(&mut world, 2, &[a, b]);
        world.order_unimprove(1, units[2], a);
        assert_eq!(state(&world, 2), (std::vec![b], 700.0), "the next takes the time left");
        world.order_unimprove(1, units[2], b);
        assert_eq!(state(&world, 2), (std::vec![], 0.0), "emptied");
        assert_eq!(state(&world, 1), (std::vec![a, b, b], 0.0), "the other class untouched");
    }

    /// A loaded queue is bought again without paying, the price still asked (0055a30e): an owner
    /// who holds the first level's price but not the second's keeps the first and the time left,
    /// and one who holds nothing loses both, with the time. Nothing is taken either way.
    #[test]
    fn a_loaded_level_is_lost_when_its_price_is_not_held_again() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        fixture.upgrades[0].cost = [0.5; super::STATS];
        fixture.techs.last_mut().expect("the class's own").costs[2] = 100;
        let mut world = fixture.world(5);
        let queued = || [u32::from(super::HIT_POINTS); 2].into_iter();
        let first = world.upgrade_price(1, 1, super::HIT_POINTS, 1);
        let second = world.upgrade_price(1, 1, super::HIT_POINTS, 2);
        assert!(first.iter().zip(&second).any(|(one, two)| one < two), "a dearer second level");
        for (held, kept, left) in [(second, 2, 1234.5), (first, 1, 1234.5), ([0; 7], 0, 0.0)] {
            world.player_state_mut(1).stockpile = held;
            assert_eq!(world.restore_upgrade_queue(1, 1, 1234.5, queued()), Ok(2));
            world.rebuy_loaded_levels();
            assert_eq!(world.kind(1, 1).upgrade_queued, kept);
            assert_eq!(world.kind(1, 1).upgrade_milliseconds, left);
            assert_eq!(world.player_state(1).stockpile, held, "nothing paid or given back");
        }
    }

    /// A level takes its whole time and applies only when it runs out (`EEPlayer::UpdateUpkeep`
    /// 0055c802): bought at tick 0, the upkeep starts it that tick (1000 ms, the first level's
    /// time) and counts 50 ms from the next, so it lands on tick 21, not before; the second
    /// level, queued behind it, starts in the same pass and takes the later time (2000 ms), so
    /// it lands 40 ticks later, on tick 61.
    #[test]
    fn a_level_applies_when_its_time_runs_out() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        fixture.upgrade_times = std::vec![(1000, 2000); super::STATS];
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let base = world.kind(1, 1).hit_points;
        let action = Action::Improve { unit: fighter, stat: super::HIT_POINTS };
        for sequence in 0..2 {
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        world.step();
        assert_eq!(world.kind(1, 1).upgrade_queued, 2, "both levels queued");
        assert_eq!(world.kind(1, 1).upgrade_milliseconds, 1000.0, "started, not yet counted");
        let mut landed = std::vec::Vec::new();
        let mut bought = 0;
        while world.tick() < 100 {
            world.step();
            let now = world.kind(1, 1).bought[usize::from(super::HIT_POINTS)];
            if now != bought {
                landed.push(world.tick());
                bought = now;
            }
        }
        assert_eq!(landed, [21, 61], "each level when its time runs out");
        assert_eq!(world.kind(1, 1).hit_points, base + 2 * (base / 10).max(1), "two steps");
        assert_eq!(world.kind(1, 1).upgrade_queued, 0, "nothing left queued");
    }

    /// The time left counts the tick's unrounded milliseconds (`EEPhysics+0x98`, 0055c9c1): at
    /// speed 1.25 a tick is 62.5 ms, so a level of 1000 ms started on tick 1 lands 16 ticks on
    /// and the next, of 2000 ms, 32 after it, where whole milliseconds (62) take 17 and 33.
    #[test]
    fn a_level_counts_the_ticks_fraction() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        fixture.upgrade_times = std::vec![(1000, 2000); super::STATS];
        let mut world = fixture.world(5);
        world.set_speed(1.25);
        assert_eq!(world.time_step().milliseconds, 62.5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let action = Action::Improve { unit: fighter, stat: super::HIT_POINTS };
        for sequence in 0..2 {
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        let mut landed = std::vec::Vec::new();
        while world.tick() < 60 {
            let before = world.kind(1, 1).bought[usize::from(super::HIT_POINTS)];
            world.step();
            if world.kind(1, 1).bought[usize::from(super::HIT_POINTS)] != before {
                landed.push(world.tick());
            }
        }
        assert_eq!(landed, [17, 49]);
    }

    /// Ten levels of armour, a point each, queue at once for a class: the original's queue has no
    /// limit of its own (`BuyUnitUpgrade_005544d8`), only the class's ten points, which refuse
    /// the eleventh unpaid. The price is held before each (`CanPayUpgrade_00555a06`) and not
    /// once the stockpile is empty.
    #[test]
    fn ten_levels_queue_at_once() {
        let mut fixture = buyable(&[7, 2]);
        fixture.upgrades[0].maximum = 8;
        fixture.upgrades[0].cost = [0.1; super::STATS];
        let tech = fixture.techs.last_mut().expect("the class's own");
        tech.costs[2] = 100;
        (fixture.classes[1].upgrade_flags[2], fixture.classes[1].upgrade_flags[4]) = (true, true);
        fixture.upgrade_times = std::vec![(60_000, 60_000); super::STATS];
        let mut world = fixture.world(5);
        world.set_stockpile(1, [0, 0, 9000, 9000, 9000, 9000, 9000]);
        let unit = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        for sequence in 0..11u32 {
            let stat = if sequence % 2 == 0 { 7 } else { 2 };
            assert_eq!(world.improvable(1, 1, stat), sequence < 10, "level {sequence}");
            assert!(world.upgrade_payable(1, 1, stat), "rich");
            let before = world.players[1].stockpile;
            world.order_improve(1, unit, stat);
            assert_eq!(world.players[1].stockpile == before, sequence == 10, "ten are paid for");
        }
        assert_eq!(world.kind(1, 1).upgrade_queued, 10, "all queued");
        world.set_stockpile(1, [0; crate::world::STOCKPILE_SLOTS]);
        assert!(!world.upgrade_payable(1, 1, 7), "nothing to pay with");
    }

    /// Armour stats raise the armour of the combat type the original's table gives: stat 7
    /// the shock armour (slot 0), stat 2 the arrow armour (slot 1), by at least one point.
    #[test]
    fn armour_upgrades_raise_their_own_armour() {
        let mut fixture = buyable(&[7, 2]);
        // dbobjects order: shock (stat 7) third, arrow (stat 2) fifth.
        (fixture.classes[1].upgrade_flags[2], fixture.classes[1].upgrade_flags[4]) = (true, true);
        fixture.upgrade_times = std::vec![(100, 100); super::STATS];
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let before = world.kind(1, 1).armor;
        for (sequence, stat) in [(0, 7u8), (1, 2u8)] {
            let action = Action::Improve { unit: fighter, stat };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        for _ in 0..20 {
            world.step();
        }
        let after = world.kind(1, 1).armor;
        assert!(after[0] >= before[0] + 1.0, "shock from stat 7");
        assert!(after[1] >= before[1] + 1.0, "arrow from stat 2");
        assert_eq!(after[2..], before[2..], "the others untouched");
    }

    /// The status box offers attack, range and speed first, then the flagged stats in its own
    /// order (repair before the armours, shock first), and nothing a class lacks.
    #[test]
    fn the_box_offers_stats_in_its_order() {
        let mut class = Class { attack: 5.0, maximum_velocity: 1.0, ..Class::default() };
        // dbobjects order: area effect, repair, shock, pierce, arrow, laser, gun, missile, range.
        class.upgrade_flags = [false, true, true, false, true, false, false, false, true];
        let (stats, count) = super::offered(&class);
        assert_eq!(
            &stats[..count],
            &[super::ATTACK, super::RANGE, super::SPEED, super::REPAIR, 7, 2]
        );
        let still = Class::default();
        assert_eq!(super::offered(&still).1, 0, "a class with nothing offers nothing");
        let carrier = Class { transport_capacity: 10, ..class };
        let (stats, count) = super::offered(&carrier);
        assert_eq!((count, stats[count - 1]), (7, super::TRANSPORT_CAPACITY), "its room last");
        let boat = Class { attack: 1.0, unit_class: 22, ..Class::default() };
        assert_eq!(super::offered(&boat).1, 0, "a fishing boat's attack is not shown");
        class.maximum_velocity = 0.05;
        assert_eq!(super::shown_value(&class, super::SPEED), 1, "speed shown x20");
        // 4.5 to 5.25 is three quarters more, shown as nothing though 4 becomes 5.
        let (base, kind) =
            (Class { range: 4.5, ..class }, Class { range: 5.25, maximum_velocity: 0.15, ..class });
        assert_eq!(super::shown_bonus(&kind, &base, super::RANGE), 0, "the difference rounded");
        assert_eq!(super::shown_bonus(&kind, &base, super::SPEED), 2, "a tenth more, x20");
        assert_eq!(super::shown_bonus(&base, &kind, super::SPEED), 0, "a loss not shown");
    }

    /// A new top speed rescales the derived speeds by new over base (`SetSpeed` 00628051): a
    /// class of speed 2, acceleration 3, turn rate 1.5 and turn acceleration 0.75 made 2.5
    /// accelerates at 3.75, turns at 1.875 and turns up at 0.9375; a class that does not move
    /// only takes the speed.
    #[test]
    fn a_new_speed_rescales_what_derives_from_it() {
        let base = Class {
            maximum_velocity: 2.0,
            acceleration: 3.0,
            maximum_angular_velocity: 1.5,
            angular_acceleration: 0.75,
            ..Class::default()
        };
        let mut stats = base;
        crate::classes::set_speed(&mut stats, &base, 2.5);
        assert_eq!(stats.maximum_velocity, 2.5);
        assert_eq!(stats.acceleration, 3.75, "by 1.25");
        assert_eq!(stats.maximum_angular_velocity, 1.875);
        assert_eq!(stats.angular_acceleration, 0.9375);
        let still = Class { acceleration: 1.0, ..Class::default() };
        let mut moved = still;
        crate::classes::set_speed(&mut moved, &still, 0.5);
        assert_eq!((moved.maximum_velocity, moved.acceleration), (0.5, 1.0), "only the speed");
    }

    /// Stat 8 raises the flight time of a class that has one (30 s, a tenth more: 33 s) and
    /// leaves its mana alone; a class with no flight time gains mana instead (100, then 110).
    #[test]
    fn stat_eight_is_flight_time_for_fliers() {
        let mut fixture = Fixture::new();
        for class in [1, 2] {
            fixture.classes[class].upgrade = 0;
            fixture.classes[class].mana_maximum = 100;
        }
        fixture.classes[1].flight_milliseconds = 30_000;
        let mut upgrade = super::Upgrade { maximum: 2, ..super::Upgrade::default() };
        upgrade.increase[usize::from(super::MANA)] = 0.1;
        fixture.upgrades = std::vec![upgrade];
        let mut world = fixture.world(5);
        world.apply_level(1, 1, super::MANA);
        world.apply_level(1, 2, super::MANA);
        assert_eq!(world.kind(1, 1).flight_milliseconds, 33_000, "a tenth longer aloft");
        assert_eq!(world.kind(1, 1).mana_maximum, 100, "the flier's mana untouched");
        assert_eq!(world.kind(1, 2).mana_maximum, 110, "mana where there is no flight time");
        assert_eq!(world.kind(0, 1).flight_milliseconds, 30_000, "another player's copy");
    }

    /// A level of stat 8 rescales what each of the player's units has left, truncated
    /// (`ChangeUpgradeLevel_0055c0e0`, 0055c27e and 0055c2c8): 10001 ms of 30000 become 11001
    /// (11001.1) of 33000, 45 mana of 100 becomes 49 (49.5) of 110, none stays none, and
    /// another player's units keep theirs.
    #[test]
    fn a_level_of_stat_eight_rescales_what_is_left() {
        let mut fixture = buyable(&[super::MANA]);
        fixture.classes[2].upgrade = 0;
        fixture.classes[1].flight_milliseconds = 30_000;
        fixture.classes[2].mana_maximum = 100;
        let mut world = fixture.world(5);
        let ids = [(1, 1), (1, 1), (0, 1), (1, 2)]
            .map(|(owner, class)| world.spawn(owner, class, 5.5, 5.5, None).unwrap());
        let slots = ids.map(|id| world.index_of(id).unwrap());
        for (slot, left) in slots.into_iter().zip([10_001, 0, 10_001, 0]) {
            world.unit_mut(slot).flight_milliseconds = left;
        }
        world.unit_mut(slots[3]).mana = 45;
        world.apply_level(1, 1, super::MANA);
        world.apply_level(1, 2, super::MANA);
        let flights = ids.map(|id| world.unit(id).unwrap().flight_milliseconds);
        assert_eq!(flights, [11_001, 0, 10_001, 0], "truncated shares of the new flight time");
        assert_eq!(world.unit(ids[3]).unwrap().mana, 49, "and of the new mana");
    }

    /// An upgrade's level walks the player's list alone (0055c1ed), which a unit made this tick
    /// joins at its end: with a level of hit points from 100 to 110, a listed fighter of 50
    /// has 55 and one just made keeps its 100.
    #[test]
    fn a_level_passes_over_a_unit_made_this_tick() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        fixture.classes[1].hit_points = 100;
        let mut world = fixture.world(5);
        let listed = world.spawn(1, 1, 5.5, 5.5, Some(50)).unwrap();
        world.added.ticking = true;
        let made = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        world.apply_level(1, 1, super::HIT_POINTS);
        assert_eq!(world.kind(1, 1).hit_points, 110);
        let health = [listed, made].map(|id| world.unit(id).unwrap().hit_points);
        assert_eq!(health, [55, 100]);
        world.add_pending_units();
        assert_eq!(world.pending_units().count(), 0, "listed at the tick's end");
    }

    /// Nor is a unit rebuilt this tick on the list yet: hunt sea game 830's Marines (class 30,
    /// 488 hit points) became Doughboys (204) of 462 in tick 5,917, and the level of hit points
    /// that then raised that class to 572 left NeoEE's twelve at 462. Here fighters of 100 become
    /// citizens of 200, whose level of a tenth leaves the rebuilt one 200 and lifts the listed.
    #[test]
    fn a_level_passes_over_a_unit_rebuilt_this_tick() {
        let mut fixture = buyable(&[super::HIT_POINTS]);
        (fixture.classes[1].hit_points, fixture.classes[2].hit_points) = (100, 200);
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let listed = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        let slots = [fighter, listed].map(|id| world.index_of(id).unwrap());
        world.added.ticking = true;
        world.convert_units(1, 1, 2);
        world.apply_level(1, 2, super::HIT_POINTS);
        assert_eq!(world.kind(1, 2).hit_points, 220);
        let health = slots.map(|slot| world.units()[crate::map::index(slot)].hit_points);
        assert_eq!(health, [200, 220], "the rebuilt, the listed");
        world.add_pending_units();
        world.apply_level(1, 2, super::HIT_POINTS);
        let health = slots.map(|slot| world.units()[crate::map::index(slot)].hit_points);
        assert_eq!(health, [219, 240], "both on the list, 200 of 220 rounded up from 218.2");
    }

    /// A range level lifts the line of sight with it, so each unit's sight is taken off before
    /// and laid again after (0055c151 and 0055c1ba): a fighter that then dies leaves no tile
    /// seen, where a sight left at its old radius would leave counters behind.
    #[test]
    fn a_range_level_lays_the_sight_again() {
        let mut fixture = buyable(&[super::RANGE]);
        fixture.classes[1].line_of_sight = 2.0;
        let mut world = fixture.world(12);
        let fighter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let seen = |world: &crate::world::World<'_>| -> u32 {
            let side = world.map().side();
            let tiles = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
            tiles.map(|(x, y)| u32::from(world.map().visibility(1, x, y) >= 2)).sum()
        };
        let before = seen(&world);
        world.apply_level(1, 1, super::RANGE);
        assert_eq!(world.kind(1, 1).line_of_sight, 3.0, "a tile farther");
        assert!(seen(&world) > before, "sees farther at once");
        let index = world.index_of(fighter).unwrap();
        world.sight(index, false);
        assert_eq!(seen(&world), 0, "nothing left behind");
    }

    /// What a bought level does to the units already standing (`ChangeUpgradeLevel_0055c0e0`): a
    /// flier with 10 001 ms left of 30 000 has 11 001 of 33 000, a priest with 55 mana of 100
    /// has 60 of 110, a fighter's hit points keep their share rounded up, a building still
    /// going up keeps its own, and a range level widens the disk its units see at once, so that
    /// nothing stays seen once they have gone.
    #[test]
    fn a_level_reaches_the_units_already_standing() {
        let mut fixture = Fixture::new();
        for class in [1, 2] {
            fixture.classes[class].upgrade = 0;
            fixture.classes[class].mana_maximum = 100;
            fixture.classes[class].hit_points = 30;
        }
        fixture.classes[1].flight_milliseconds = 30_000;
        fixture.classes[1].line_of_sight = 0.0;
        fixture.classes[2].range = 4.0;
        fixture.classes[2].line_of_sight = 3.0;
        let mut upgrade = super::Upgrade { maximum: 2, ..super::Upgrade::default() };
        upgrade.increase[usize::from(super::MANA)] = 0.1;
        fixture.upgrades = std::vec![upgrade];
        let mut world = fixture.world(5);
        let flier = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let priest = world.spawn(1, 2, 5.5, 5.5, None).unwrap();
        let at =
            |world: &crate::world::World<'_>, id| crate::map::index(world.index_of(id).unwrap());
        let (f, p) = (at(&world, flier), at(&world, priest));
        world.units[f].flight_milliseconds = 10_001;
        world.units[f].mana = 0;
        world.units[p].mana = 55;
        world.units[p].hit_points = 7;
        world.apply_level(1, 1, super::MANA);
        world.apply_level(1, 2, super::MANA);
        assert_eq!(world.units[f].flight_milliseconds, 11_001, "11 001.1 truncated");
        assert_eq!(world.units[p].mana, 60, "60.5 truncated");
        assert_eq!(world.units[f].mana, 0, "a flier's mana is not its flight");
        let seen = |world: &crate::world::World<'_>| world.map.visibility(1, 9, 5);
        let before = seen(&world);
        world.apply_level(1, 2, super::RANGE);
        assert_eq!(world.kind(1, 2).line_of_sight, 4.0, "the sight goes with the range");
        assert_eq!(seen(&world), before.max(1) + 1, "four tiles away, seen at once");
        world.sight(u32::try_from(p).unwrap(), false);
        assert_eq!(seen(&world), 1, "explored, and watched no more");
        world.sight(u32::try_from(p).unwrap(), true);
        world.apply_level(1, 2, super::HIT_POINTS);
        assert_eq!(world.kind(1, 2).hit_points, 33);
        assert_eq!(world.units[p].hit_points, 8, "7.7 of 33, rounded up");
        world.units[p].foundation = true;
        world.rescale_health(1, 2, (33, 66), true);
        assert_eq!(world.units[p].hit_points, 8, "a site keeps its own");
    }

    /// A whole-number stat's level step truncates the unrounded `base × fraction`: 10 hit
    /// points at 0.7f is 6.99999988, so 6 (the `f32` product rounded to 7 first); 100 at 0.1
    /// is 10 either way, and a tiny step is still 1.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the old rule")]
    fn whole_steps_truncate_the_unrounded_product() {
        assert_eq!(super::whole_step(10, 0.7), 6, "the stack's product");
        assert_eq!((10.0f32 * 0.7).max(1.0) as u32, 7, "rounded first");
        assert_eq!(super::whole_step(100, 0.1), 10);
        assert_eq!(super::whole_step(3, 0.1), 1, "at least one");
    }

    /// A level's step is added to the stat before it is rounded (`FUN_00627030`: `fadd`, then
    /// `fstp dword`): 47 raised by 0.35 is one last place above the sum of the rounded step.
    #[test]
    fn a_step_is_rounded_once() {
        let base = Class { attack: 47.0, ..Class::default() };
        let mut stats = base;
        super::raise_stat(&mut stats, &base, super::ATTACK, 0.35);
        let rounded = 47.0f32 * 0.35 + 47.0;
        assert_eq!(stats.attack.to_bits(), rounded.to_bits() + 1, "{} {rounded}", stats.attack);
        super::raise_stat(&mut stats, &Class { attack: 2.0, ..base }, super::ATTACK, 0.35);
        assert_eq!(stats.attack, 64.45, "at least one");
    }

    /// Stat 15 raises a transport's room and stat 12 the repair rate, each by a whole step of
    /// its base (`ApplyUpgradeLevel` 00627078 cases 0xf and 0xc, `FUN_00626ff3`): 20 places at
    /// 0.1 gain 2, a rate of 3 gains the least step, 1, and stat 13 changes nothing.
    #[test]
    fn transport_room_and_repair_rise_by_whole_steps() {
        let mut base = Class { transport_capacity: 20, repair_rate: 3.0, ..Class::default() };
        let mut stats = base;
        super::raise_stat(&mut stats, &base, super::TRANSPORT_CAPACITY, 0.1);
        super::raise_stat(&mut stats, &base, super::REPAIR, 0.1);
        assert_eq!(stats.transport_capacity, 22, "two places");
        assert_eq!(stats.repair_rate, 4.0, "at least one");
        super::raise_stat(&mut stats, &base, super::TRANSPORT_CAPACITY, 0.1);
        assert_eq!(stats.transport_capacity, 24, "steps come from the base, not the stat");
        assert!(super::ported(super::REPAIR) && super::ported(super::TRANSPORT_CAPACITY));
        assert!(!super::ported(13), "stat 13 has no case");
        base.transport_capacity = 0;
        assert!(!super::class_has_stat(&base, super::TRANSPORT_CAPACITY), "no room, no stat");
    }
}
