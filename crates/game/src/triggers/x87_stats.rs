//! Unit attributes an object test reads from the player's stats for the unit's class whose
//! operands Ghidra lost on the x87 stack (`FUN_005b6fa0`, read from the binary's machine code:
//! the jump table at 005b79d6 and the cases it sends to; `notes/triggers.md`).
//!
//! - **Integer bases** (the percentage is `fild value; fmul 100.0; fidiv base`, `_ftol`, after
//!   a `jle` on the base that reads 100 when it is not above 0; the shared tail at 005b7592):
//!   - 28 the build work period less the class's (stats `+0x134` less `class+0x514`, integer
//!     words, 005b73c0) and 50 the stats' alone (005b7733);
//!   - 32 the repair rate less the class's (`+0x140` less `+0x554`, 005b747d) and 54 alone
//!     (005b77cb);
//!   - 30 the hero morale less the class's (`fild [class+0x538]; fsubr [stats+0xdc]`, `_ftol`,
//!     005b742b; base `class+0x538`);
//!   - 42 to 47 an armour truncated (`fld [stats+0xe0 + 4i]`, `_ftol`; base the class's integer
//!     armour `class+0x4ec + 4i`): 42 slot 0, 43 and 44 slot 1 (the jump table sends both to
//!     005b75d5), 45 slot 3, 46 slot 4, 47 slot 5, so slot 2 is never read here either.
//! - **Float bases** (the percentage is `fild value; fmul 100.0; fld base; fdivp`, `_ftol`, when
//!   the base compares above 0.0, else 100; 005b74f6): 36 the range less the class's (`fld
//!   [class+0x420]; fsubr [stats+0x9c]`, `_ftol`, 005b74cd) and 58 the range alone (005b789f);
//!   37 the line of sight less the class's (`+0xa4` less `class+0x460`, 005b7517) and 59 alone
//!   (005b78aa).
//! - **41** the share of the model's height (stats `+0xf8`) times 100.0, truncated, whatever the
//!   percentage flag (005b7586 returns straight from its `_ftol`).
//!
//! The class keeps its work period and armours as integers (`EEUnitClass::EEUnitClass` makes the
//! work period whole with `_ftol` at 0061c59b); the port keeps both as floats, made whole here
//! the same way.

use super::stats::{fild, ftol, percentage};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The attributes this module reads.
pub(super) const READ: [u32; 16] = [28, 30, 32, 36, 37, 41, 42, 43, 44, 45, 46, 47, 50, 54, 58, 59];
/// Attribute 41: the model-height share in hundredths.
const HEIGHT_SHARE: u32 = 41;
/// `DAT_00825238`.
const HUNDRED: f32 = 100.0;

/// A float the class or the stats keep whole in the original, truncated as `_ftol` does.
fn whole(value: f32) -> i32 {
    let held = value.clamp(-1.0e9, 1.0e9);
    let whole = ftol(X87::load(held));
    assert!(f64::from(whole).abs() <= f64::from(held).abs(), "toward zero");
    whole
}

/// The armour slot attributes 42 to 47 read (005b759c to 005b7686).
fn armour_slot(attribute: u32) -> usize {
    let slot = match attribute {
        42 => 0,
        43 | 44 => 1,
        45 => 3,
        46 => 4,
        _ => 5,
    };
    assert!((42..=47).contains(&attribute), "an armour attribute");
    assert!(slot != 2, "the third armour is never read");
    slot
}

/// The value and integer base of the attributes with integer bases, or none.
fn integer_pair(world: &World<'_>, unit: &Unit, attribute: u32) -> Option<(i32, i32)> {
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let pair = match attribute {
        28 => (whole(stats.work_rate).wrapping_sub(whole(class.work_rate)), whole(class.work_rate)),
        50 => (whole(stats.work_rate), whole(class.work_rate)),
        32 => {
            let base = whole(class.repair_rate);
            (whole(stats.repair_rate).wrapping_sub(base), base)
        }
        54 => (whole(stats.repair_rate), whole(class.repair_rate)),
        30 => {
            // `fild` of the class's integer, `fsubr` of the stats' float: one subtraction on
            // the stack, then `_ftol`.
            let base = whole(class.hero_morale);
            (ftol(X87::load(stats.hero_morale.clamp(-1.0e9, 1.0e9)) - fild(base)), base)
        }
        42..=47 => {
            let slot = armour_slot(attribute);
            (whole(stats.armor[slot]), whole(class.armor[slot]))
        }
        _ => return None,
    };
    assert!(READ.contains(&attribute), "one of this module's");
    Some(pair)
}

/// The value and float base of the range and sight attributes (36, 37, 58, 59).
fn float_pair(world: &World<'_>, unit: &Unit, attribute: u32) -> (i32, f32) {
    assert!(matches!(attribute, 36 | 37 | 58 | 59), "a range or sight attribute");
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let (own, base) = if attribute == 36 || attribute == 58 {
        (stats.range, class.range)
    } else {
        (stats.line_of_sight, class.line_of_sight)
    };
    let own = X87::load(own.clamp(-1.0e9, 1.0e9));
    // `fld [class]; fsubr [stats]`: the stats' value less the class's, unrounded.
    let value = if attribute < 50 { ftol(own - base.clamp(-1.0e9, 1.0e9)) } else { ftol(own) };
    assert!(attribute < 50 || f64::from(value).abs() <= own.double().abs(), "truncated");
    (value, base)
}

/// Attribute `attribute` of `unit` ([`READ`]), or its percentage of the class's base.
pub(super) fn read(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(READ.contains(&attribute), "one of this module's");
    if attribute == HEIGHT_SHARE {
        let share = world.kind(unit.owner, unit.class).marker_height;
        return ftol(X87::load(share.clamp(-1.0e7, 1.0e7)) * HUNDRED);
    }
    if let Some((value, base)) = integer_pair(world, unit, attribute) {
        if !percent {
            return value;
        }
        return if base > 0 { percentage(value, base) } else { 100 };
    }
    let (value, base) = float_pair(world, unit, attribute);
    if !percent {
        return value;
    }
    // `fcomp DAT_00824e64` (0.0), `jbe` to 100: a base not above 0, or NaN, reads whole.
    let share = if base > 0.0 { ftol(fild(value) * HUNDRED / X87::load(base)) } else { 100 };
    assert!(base > 0.0 || share == 100, "no base reads whole");
    assert!(value != 0 || share == 0 || share == 100, "nothing reads as none");
    share
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// The integer cases subtract the class's whole word for the bonus attributes and read the
    /// stats' alone for the others, each as a percentage of the class's word (`fidiv`); the
    /// armours truncate the stats' float by the binary's slots (43 and 44 both slot 1).
    #[test]
    fn the_integer_cases() {
        let mut fixture = Fixture::new();
        fixture.classes[1].work_rate = 1000.75;
        fixture.classes[1].repair_rate = 0.0;
        fixture.classes[1].hero_morale = 4.0;
        fixture.classes[1].armor = [2.0, 4.0, 6.0, 8.0, 0.0, 1.0];
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let stats = world.stats_mut(0, 1);
        stats.work_rate = 750.0;
        stats.repair_rate = 30.0;
        stats.hero_morale = 6.5;
        stats.armor = [3.0, 5.5, 9.0, 10.0, 2.0, 1.0];
        let unit = *world.unit(id).expect("spawned");
        let read = |attribute, percent| read(&world, &unit, attribute, percent);
        assert_eq!((read(28, false), read(28, true)), (-250, -25), "750 less 1000");
        assert_eq!((read(50, false), read(50, true)), (750, 75), "750 of 1000");
        assert_eq!((read(32, false), read(32, true)), (30, 100), "no base repair");
        assert_eq!((read(54, false), read(54, true)), (30, 100));
        assert_eq!((read(30, false), read(30, true)), (2, 50), "2.5 truncated, of 4");
        assert_eq!((read(42, false), read(42, true)), (3, 150), "3 of 2");
        assert_eq!((read(43, false), read(44, false)), (5, 5), "5.5 truncated, twice");
        assert_eq!((read(45, false), read(45, true)), (10, 125), "the fourth slot");
        assert_eq!((read(46, false), read(46, true)), (2, 100), "no base armour");
        assert_eq!((read(47, false), read(47, true)), (1, 100), "1 of 1");
    }

    /// The range and sight cases truncate the stats' float (less the class's for 36 and 37) and
    /// divide by the class's float; 41 is the height share in hundredths, as a percentage too.
    #[test]
    fn the_float_cases() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].line_of_sight = 0.0;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let stats = world.stats_mut(0, 1);
        stats.range = 7.5;
        stats.line_of_sight = 9.25;
        stats.marker_height = 0.7;
        let unit = *world.unit(id).expect("spawned");
        let read = |attribute, percent| read(&world, &unit, attribute, percent);
        assert_eq!((read(36, false), read(36, true)), (3, 75), "3.5 truncated, over 4.0");
        assert_eq!((read(58, false), read(58, true)), (7, 175), "7 over 4.0");
        assert_eq!((read(37, false), read(37, true)), (9, 100), "no base sight");
        assert_eq!((read(59, false), read(59, true)), (9, 100));
        // 0.7 as a float is a little below 0.7, so times 100 it truncates to 69.
        assert_eq!((read(41, false), read(41, true)), (69, 69), "the percentage is ignored");
    }
}
