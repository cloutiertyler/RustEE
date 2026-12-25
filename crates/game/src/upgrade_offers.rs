//! What an upgrade button's help string says about the next level (`EEUIBUpgrade::GetHelpString`
//! 006405bd, `notes/command_panel.md` 8): whether the class is exhausted for the stat, and when
//! it is not, the gain the next level brings and its price.
//!
//! The gain (`FormatUpgradeStatDelta_0062695f`) is worked out on the player's current value of
//! the stat, which already holds the levels bought: the next level lies `queued + 1` levels on,
//! and the gain is the stat after that many steps less the stat one step short of it, each
//! truncated (`_ftol`). A step is the class's base value times the stat's increase fraction (0.1
//! when 0; `UpgradeLevelStep_00626fb0`), at least 0.1 for area effect, 0.05 for speed and 1
//! otherwise; a float stat adds the step once a level, stored to `f32` each time
//! (`ApplyUpgradeLevels_00627030`), a whole stat adds the truncated step, at least 1
//! (`ApplyIntegerUpgradeLevels_00626ff3`). Flight time is kept in milliseconds and its gain
//! shown in whole seconds, each side divided by 1000 first.
//!
//! The exhaustion test (`CanUpgradeClassFurther_00556c16`, which answers true when exhausted)
//! asks only for a tech, the points and the level maximum: unlike buying, it does not need the
//! port to raise the stat or the queue to have room.

use crate::classes::Class;
use crate::scalar::X87;
use crate::upgrades::{AREA_EFFECT, ATTACK, HIT_POINTS, MANA, MORALE, RANGE, SPEED, STATS};
use crate::upgrades::{POINTS, REPAIR, TRANSPORT_CAPACITY, weight};
use crate::world::{STOCKPILE_SLOTS, World};

/// The tech id that stands for none (`class+0x4e0`).
const NO_TECH: i32 = 100_000;

/// What the help string offers for a stat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// Text 0x7544 ("At Maximum"): the stat does not rise for the class, or no level is left.
    Exhausted,
    /// The next level: its gain as the help string writes it, and its price by resource slot,
    /// none when the class has no tech to price it by (the string then says "No Technology
    /// Node Associated With This Object", in English, after the gain).
    Next { gain: i32, price: Option<[i32; STOCKPILE_SLOTS]> },
}

impl World<'_> {
    /// What `player`'s upgrade button for `stat` of its class `class` offers.
    pub fn upgrade_offer(&self, player: u8, class: u16, stat: u8) -> Offer {
        if usize::from(class) >= self.rules.classes.len() || usize::from(stat) >= STATS {
            return Offer::Exhausted;
        }
        let kind = self.kind(player, class);
        let upgrade = self.upgrade_of(kind);
        let fraction = if stat == REPAIR { 0.0 } else { upgrade.increase[usize::from(stat)] };
        if fraction <= 0.0 || self.upgrade_exhausted(player, class, stat) {
            return Offer::Exhausted;
        }
        let level = Self::next_level(kind, stat);
        let queued = kind.upgrade_queue[..usize::from(kind.upgrade_queued)]
            .iter()
            .filter(|s| **s == stat)
            .count();
        let steps = u32::try_from(queued).expect("a short queue") + 1;
        let base = &self.rules.classes[usize::from(class)];
        let gain = level_gain(kind, base, stat, (fraction, steps));
        let priced = crate::techs::find(self.rules.techs, kind.tech_id).is_some();
        let price = priced.then(|| self.upgrade_price(player, class, stat, level));
        assert!(steps >= 1, "at least the next level");
        assert!(price.is_none_or(|p| p.iter().all(|p| *p >= 0)), "a price is not negative");
        Offer::Next { gain, price }
    }

    /// The gain of `player`'s next level of `stat` for `class` as the scenario editor's status
    /// box tells it (`EEUIBUpgrade::GetHelpString` 006405bd with the flag `+0x12c`): past any
    /// maximum and at no price, 0 for a class with no upgrade record.
    pub fn editor_level_gain(&self, player: u8, class: u16, stat: u8) -> i32 {
        if usize::from(class) >= self.rules.classes.len() || !self.has_upgrade(player, class) {
            return 0;
        }
        let kind = self.kind(player, class);
        let queue = &kind.upgrade_queue[..usize::from(kind.upgrade_queued)];
        let queued = queue.iter().filter(|s| **s == stat).count();
        let steps = u32::try_from(queued).expect("a short queue") + 1;
        let base = &self.rules.classes[usize::from(class)];
        let gain = level_gain(kind, base, stat, (self.step_fraction(player, class, stat), steps));
        assert!(usize::from(stat) < STATS, "a stat index");
        assert!(steps >= 1, "at least the next level");
        gain
    }

    /// Whether `player`'s `class` can take no more levels of `stat`
    /// (`CanUpgradeClassFurther_00556c16`): no tech, the points spent and queued plus this
    /// level's weight over the budget, or the next level past the upgrade's maximum.
    pub fn upgrade_exhausted(&self, player: u8, class: u16, stat: u8) -> bool {
        if usize::from(class) >= self.rules.classes.len() || usize::from(stat) >= STATS {
            return true;
        }
        let kind = self.kind(player, class);
        if kind.tech_id == NO_TECH {
            return true;
        }
        let used: u32 = (0..u8::try_from(STATS).expect("sixteen"))
            .map(|s| (Self::next_level(kind, s) - 1) * weight(s))
            .sum();
        let level = Self::next_level(kind, stat);
        let open =
            used + weight(stat) <= POINTS && level <= u32::from(self.upgrade_of(kind).maximum);
        assert!(level >= 1, "levels start at 1");
        assert!(weight(stat) <= 2, "a level weighs 1 or 2");
        !open
    }

    /// The level at the head of `player`'s upgrade queue for `class`, as the unit portrait's
    /// bar shows it (`FUN_0064297d`): its stat (`FUN_00642e3d`), the time its level takes (the
    /// first level's while none is bought, then later ones'; `dbworld` rows 57 on) and the time
    /// left on it (`FUN_00642e87`). None with nothing queued (`FUN_00642e3d`'s 0x10).
    pub fn upgrade_progress(&self, player: u8, class: u16) -> Option<(u8, u32, u32)> {
        if usize::from(class) >= self.rules.classes.len() {
            return None;
        }
        let kind = self.kind(player, class);
        if kind.upgrade_queued == 0 {
            return None;
        }
        let stat = kind.upgrade_queue[0];
        let total = self.upgrade_time(kind, stat).unsigned_abs();
        let left = crate::scalar::ceiling(kind.upgrade_milliseconds.max(0.0)).unsigned_abs();
        assert!(total >= 1, "a level takes time");
        assert!(usize::from(stat) < STATS, "a stat index");
        Some((stat, total, left))
    }
}

/// The gain of the level `steps` on from `current`'s value of `stat`
/// (`FormatUpgradeStatDelta_0062695f`), with `base` the class's own values.
fn level_gain(current: &Class, base: &Class, stat: u8, (fraction, steps): (f32, u32)) -> i32 {
    assert!(fraction > 0.0 && fraction.is_finite(), "a step to take");
    assert!(steps >= 1, "at least one step");
    let floats = |value: f32, from: f32, least: f32| {
        let step = X87::load(from) * fraction;
        let step = if step < least { X87::load(least) } else { step };
        float_levels(value, step, steps).wrapping_sub(float_levels(value, step, steps - 1))
    };
    let wholes = |value: u32, from: u32| {
        let step = (X87::load_double(f64::from(from)) * fraction).truncate().max(1);
        // The original's stats are `int`s: a value past `i32::MAX` wraps as its sums do.
        #[allow(clippy::cast_possible_wrap, reason = "the original's int")]
        let (value, levels) = (value as i32, steps as i32);
        let after = value.wrapping_add(step.wrapping_mul(levels));
        let before = value.wrapping_add(step.wrapping_mul(levels - 1));
        (after, before)
    };
    match stat {
        AREA_EFFECT => floats(current.area_effect, base.area_effect, 0.1),
        ATTACK => floats(current.attack, base.attack, 1.0),
        2..=7 => {
            let slot = crate::upgrades::ARMOR_SLOTS[usize::from(stat - 2)];
            floats(current.armor[slot], base.armor[slot], 1.0)
        }
        MANA if base.flight_milliseconds > 0 => {
            let (after, before) = wholes(current.flight_milliseconds, base.flight_milliseconds);
            after / 1000 + before / -1000
        }
        MANA => difference(wholes(current.mana_maximum, base.mana_maximum)),
        HIT_POINTS => difference(wholes(current.hit_points, base.hit_points)),
        MORALE => floats(current.hero_morale, base.hero_morale, 1.0),
        RANGE => floats(current.range, base.range, 1.0),
        // Repair (`stats+0x140`) is never offered: its fraction reads 0 (`GetHelpString`
        // tests that first), so the string never reaches its case.
        REPAIR => 0,
        SPEED => floats(current.maximum_velocity, base.maximum_velocity, 0.05),
        TRANSPORT_CAPACITY => {
            difference(wholes(current.transport_capacity, base.transport_capacity))
        }
        // Stat 13 has no case: the string reads " + 0".
        _ => 0,
    }
}

fn difference((after, before): (i32, i32)) -> i32 {
    let gain = after.wrapping_sub(before);
    assert!(gain >= 0 || after < before, "the subtraction as the original's");
    gain
}

/// `value` after `levels` steps of `step`, stored to `f32` after each, then truncated
/// (`ApplyUpgradeLevels_00627030`, then `_ftol`).
fn float_levels(value: f32, step: X87, levels: u32) -> i32 {
    assert!(levels <= 64, "a few levels");
    let mut stored = value;
    for _ in 0..levels {
        stored = (step + stored).store();
    }
    let whole = X87::load(stored).truncate();
    assert!(levels > 0 || stored == value, "no level leaves the value");
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A class with attack 10 and 50 hit points: an increase fraction of 0.15 steps attack by
    /// 1.5, so from 10 the first level shows 11 - 10 = 1 and the second, one queued ahead,
    /// shows 13 - 11 = 2 (the stored 11.5 and 13.0 truncated); hit points step by
    /// `trunc(50 × 0.15)` = 7 each level.
    #[test]
    fn gains_truncate_each_side() {
        let base = Class { attack: 10.0, hit_points: 50, ..Class::default() };
        let current = base;
        assert_eq!(level_gain(&current, &base, ATTACK, (0.15, 1)), 1);
        assert_eq!(level_gain(&current, &base, ATTACK, (0.15, 2)), 2);
        assert_eq!(level_gain(&current, &base, HIT_POINTS, (0.15, 1)), 7);
        assert_eq!(level_gain(&current, &base, HIT_POINTS, (0.15, 3)), 7);
    }

    /// The least step: attack 2 at a fraction of 0.1 steps by 1, not 0.2; speed 1.0 steps by
    /// 0.1, which truncates to a gain of 0 until a whole number is crossed; flight time steps
    /// 30,000 ms by 3,000 and shows 33 - 30 = 3 seconds.
    #[test]
    fn least_steps_and_flight_time() {
        let base = Class {
            attack: 2.0,
            maximum_velocity: 1.0,
            flight_milliseconds: 30_000,
            ..Class::default()
        };
        let current = base;
        assert_eq!(level_gain(&current, &base, ATTACK, (0.1, 1)), 1);
        assert_eq!(level_gain(&current, &base, SPEED, (0.1, 1)), 0);
        assert_eq!(level_gain(&current, &base, MANA, (0.1, 1)), 3);
        assert_eq!(level_gain(&current, &base, 13, (0.1, 1)), 0, "stat 13 has no case");
    }
}
