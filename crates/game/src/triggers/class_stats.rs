//! Unit attributes an object test reads whose values the decompiled switch shows whole
//! (`FUN_005b6fa0`, `notes/triggers.md`): integers of the player's stats for the class and of
//! the class itself, and the class's bytes. The cases that make an x87 value whole through
//! `_ftol` with operands Ghidra lost are `crate::triggers::stats`'s, read from the binary.
//!
//! - **Stats against the class** (the bonus cases): 31 the occupant room (stats `+0x13c` less
//!   `class+0x53c`), 34 the carry capacity (`+0x14c` less `+0x570`), 35 the healing points
//!   (`+0x150` less `+0x574`), 39 the maximum mana (`+0x148` less `+0x580`).
//! - **Stats alone**: 48 the reload milliseconds (`+0x138`, base `class+0x50c`), 55 the
//!   maximum hit points (`+0x144`, base `+0x55c`), 56 the carry capacity (`+0x14c`, base
//!   `+0x570`), 57 the healing points (`+0x150`, base `+0x574`), 61 the maximum mana (`+0x148`,
//!   base `+0x580`).
//!
//!   As a percentage each of these is `value × 100 / base` truncated (`fild`, `fmul 100.0`,
//!   the division, `_ftol`; `notes/triggers.md`) when the base is above 0 (61 compares the
//!   base loaded as a float with 0.0), else 100.
//! - **Bytes and words read as they are**: 11 the animation hold (`+0x337`; 0 for a unit with
//!   no body), 40 whether the class's animals roam (stats `+0x160`), 62 and 63 zero, all four
//!   without a percentage. 64 the transport room (`class+0x54c`), 65 the population a unit
//!   takes (`+0x558`), 69 to 72 the transport fits (`+0x601` to `+0x604`, as 0 or 1), 73 and
//!   74 zero; as a percentage these read 100.
//!
//! The base offsets `+0x570`, `+0x574` and `+0x580` pair with their stats fields as the other
//! bonus cases' do (`+0x50c` with the reload, `+0x55c` with the hit points): the per-player
//! stats start as copies of exactly these (`EEUnitClassUpgrade::InitializeFromClass` 00627942:
//! `+0x14c` from `class+0x570`, `+0x150` from `+0x574`, `+0x148` from `+0x580`, `+0x13c` from
//! `+0x53c`), so the port, which keeps one record per class and per player, pairs them by
//! field.

use super::stats::{ftol, percentage};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The attributes this module reads.
pub(super) const READ: [u32; 21] =
    [11, 31, 34, 35, 39, 40, 48, 55, 56, 57, 61, 62, 63, 64, 65, 69, 70, 71, 72, 73, 74];

/// A whole capacity kept in a float, as the stats' integer.
fn whole(value: f32) -> i32 {
    let held = value.clamp(-1.0e9, 1.0e9);
    let whole = ftol(X87::load(held));
    assert!(f64::from(whole).abs() <= f64::from(held).abs(), "toward zero");
    whole
}

fn signed(value: u32) -> i32 {
    let signed = i32::try_from(value).unwrap_or(i32::MAX);
    assert!(signed >= 0, "a count");
    signed
}

/// The stats value and the class's base for the stats attributes, or none.
fn stats_pair(world: &World<'_>, unit: &Unit, attribute: u32) -> Option<(i32, i32)> {
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let pair = match attribute {
        31 => (stats.occupant_room, class.occupant_room),
        34 | 56 => (whole(stats.carry_capacity), whole(class.carry_capacity)),
        35 | 57 => (signed(stats.healing_points), signed(class.healing_points)),
        39 | 61 => (signed(stats.mana_maximum), signed(class.mana_maximum)),
        48 => (signed(stats.reload_milliseconds), signed(class.reload_milliseconds)),
        55 => (signed(stats.hit_points), signed(class.hit_points)),
        _ => return None,
    };
    assert!(READ.contains(&attribute), "one of this module's");
    Some(pair)
}

/// Attribute `attribute` of `unit` ([`READ`]), or its percentage.
pub(super) fn read(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(READ.contains(&attribute), "one of this module's");
    if let Some((own, base)) = stats_pair(world, unit, attribute) {
        let bonus = matches!(attribute, 31 | 34 | 35 | 39);
        let value = if bonus { own.wrapping_sub(base) } else { own };
        if !percent {
            return value;
        }
        return if base > 0 { percentage(value, base) } else { 100 };
    }
    let class = &world.rules.classes[usize::from(unit.class)];
    let value = match attribute {
        11 => {
            let complex = crate::units::is_complex(class, unit.class);
            return i32::from(complex && unit.animation_held);
        }
        40 => return i32::from(!world.kind(unit.owner, unit.class).herds_still),
        62 | 63 => return 0,
        64 => signed(class.transport_capacity),
        65 => signed(class.population),
        69..=72 => i32::from(class.fits[crate::map::index(attribute - 69)]),
        _ => 0,
    };
    assert!(value >= 0, "a count or a flag");
    if percent { 100 } else { value }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// The stats attributes read the player's value, the bonus ones less the class's, each as
    /// a percentage of the class's; the class's words read whole and 100 as a percentage.
    #[test]
    fn the_class_attributes_read_the_stats_and_the_class() {
        let mut fixture = Fixture::new();
        fixture.classes[1].hit_points = 80;
        fixture.classes[1].transport_capacity = 6;
        fixture.classes[1].fits = [false, true, false, false];
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, Some(80)).unwrap();
        world.stats_mut(1, 1).hit_points = 100;
        let unit = *world.unit(id).unwrap();
        assert_eq!(read(&world, &unit, 55, false), 100, "the player's maximum");
        assert_eq!(read(&world, &unit, 55, true), 125, "over the class's 80");
        assert_eq!(read(&world, &unit, 64, false), 6, "the transport room");
        assert_eq!(read(&world, &unit, 64, true), 100);
        assert_eq!((read(&world, &unit, 69, false), read(&world, &unit, 70, false)), (0, 1));
        assert_eq!(read(&world, &unit, 62, true), 0, "62 is zero even as a percentage");
        assert_eq!(read(&world, &unit, 40, false), 1, "a class's animals roam at first");
    }
}
