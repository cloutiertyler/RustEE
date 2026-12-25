//! Unit attributes an object test reads from the player's stats for the unit's class
//! (`FUN_005b6fa0`, read from the binary where Ghidra lost the x87 operands): 49 the attack,
//! 51 the flight time and 52 the hero morale, each also as a percentage of the class's base.
//!
//! Every value and percentage the function makes whole goes through `_ftol` (0053ba92, 18
//! calls in it), which truncates the unrounded stack value toward zero (`notes/parity.md` 8.2),
//! so a percentage of 77.9 reads 77; only attribute 13 of a unit without a body rounds
//! (`fistp`).

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// `(int)x`: `_ftol` (0053ba92) on the stack value, truncated toward zero.
pub(super) fn ftol(value: X87) -> i32 {
    let whole = value.truncate();
    assert!(f64::from(whole).abs() <= value.double().abs() || whole == 0, "toward zero");
    whole
}

/// `fild dword`: an integer onto the stack, exactly.
pub(super) fn fild(value: i32) -> X87 {
    X87::load_double(f64::from(value))
}

/// Attribute 49: the attack (stats `+0xd8`, truncated; base `class+0x510`; 005b76f7).
pub(super) const ATTACK: u32 = 49;
/// Attribute 51: the flight time in seconds (stats `+0x130` milliseconds × 0.001, truncated;
/// base `class+0x534`; 005b7768, joining 005b73e9).
pub(super) const FLIGHT_TIME: u32 = 51;
/// Attribute 52: a hero's morale (stats `+0xdc`, truncated; base `class+0x538`, an integer;
/// 005b7773, read from the binary: `fld [stats+0xdc]`, `_ftol`, then as attribute 49's
/// percentage, `fild value; fmul 100; fidiv base`).
pub(super) const MORALE: u32 = 52;
/// `DAT_00827ac4`: milliseconds to seconds.
const PER_MILLISECOND: f32 = f32::from_bits(0x3a83_126f);
/// `DAT_00825238`.
const HUNDRED: f32 = 100.0;

const _: () = assert!(PER_MILLISECOND > 0.000_999 && PER_MILLISECOND < 0.001_001);

/// Attribute `attribute` (49, 51 or 52) of `unit`, or its percentage of the class's base: 100 when
/// the base is not above 0, else `value × 100 / base` truncated, with the base in the value's
/// units (seconds for the flight time), each operation on the stack in the binary's order.
pub(super) fn read(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(matches!(attribute, ATTACK | FLIGHT_TIME | MORALE), "a stats attribute");
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let (value, base) = if attribute == ATTACK {
        // The class's base attack is the record's integer, kept here as an exact float.
        #[allow(clippy::cast_possible_truncation, reason = "a whole attack")]
        let base = class.attack as i32;
        (ftol(X87::load(stats.attack)), base)
    } else if attribute == MORALE {
        // The class's morale is the record's integer, kept here as an exact float.
        #[allow(clippy::cast_possible_truncation, reason = "a whole morale")]
        let base = class.hero_morale as i32;
        (ftol(X87::load(stats.hero_morale)), base)
    } else {
        let seconds = fild(signed(stats.flight_milliseconds)) * PER_MILLISECOND;
        (ftol(seconds), signed(class.flight_milliseconds))
    };
    if !percent {
        return value;
    }
    if base <= 0 {
        return 100;
    }
    // `fild value; fmul 100; fidiv base` (005b7722), or over `fild base; fmul 0.001` (005b741d).
    let scaled = if attribute == ATTACK || attribute == MORALE {
        fild(value) * HUNDRED / fild(base)
    } else {
        fild(value) * HUNDRED / (fild(base) * PER_MILLISECOND)
    };
    let share = ftol(scaled);
    assert!(base > 0, "a positive base divides");
    assert!(value != 0 || share == 0, "nothing reads as none");
    share
}

/// Attribute 8: the units aboard a transport (the occupant vector at `+0x70..+0x74`,
/// `FUN_0042e347` on the body at 005b70ad); a percentage of the occupant room (stats
/// `+0x13c`). A simple unit, with no body (`+0x30`), reads 0 either way.
pub(super) const OCCUPANTS: u32 = 8;
/// Attribute 53: the occupant room (stats `+0x13c`), or when that is 0 the garrison room
/// (`class+0x550`, 005b77c0), which as a percentage reads 100; a nonzero room's percentage is
/// of the class's room (`class+0x53c`, 005b745b).
pub(super) const ROOM: u32 = 53;

/// Attribute 8 or 53 of `unit` (`FUN_005b6fa0` cases 8 and 0x35, read from the binary).
pub(super) fn read_room(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(attribute == OCCUPANTS || attribute == ROOM, "a room attribute");
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let room = stats.occupant_room;
    if attribute == OCCUPANTS {
        if !crate::units::is_complex(class, unit.class) {
            return 0;
        }
        let aboard = signed(world.aboard(unit.id).0);
        // The room is loaded (`fild`) and compared with `DAT_00824e64` (0) first: no room
        // reads 100 even with nobody aboard.
        let share = if !percent {
            aboard
        } else if room <= 0 || aboard == room {
            100
        } else if aboard == 0 {
            0
        } else {
            percentage(aboard, room)
        };
        assert!(aboard >= 0, "a count");
        return share;
    }
    if room == 0 {
        assert!(class.garrison_capacity <= 1000, "a bounded garrison");
        return if percent { 100 } else { signed(class.garrison_capacity) };
    }
    if !percent || class.occupant_room <= 0 {
        return if percent { 100 } else { room };
    }
    assert!(class.occupant_room > 0, "a positive base divides");
    percentage(room, class.occupant_room)
}

/// The bonus attributes this module reads (`FUN_005b6fa0` cases 0x14 to 0x26): what the
/// player's stats for the class add to the class's own value. 20 to 25 the armours (22 reads
/// 21's, as the binary's jump table sends both to 005b7348, so stats `+0xe8` is never read),
/// 26 the reload time, 27 the attack, 29 the flight time in seconds, 33 the hit points and 38
/// the top speed in twentieths.
pub(super) const BONUSES: [u32; 11] = [20, 21, 22, 23, 24, 25, 26, 27, 29, 33, 38];

/// The armour slot (`Class::armor`, stats `+0xe0 + 4i`, class `+0x4ec + 4i`) bonus attribute
/// `attribute` reads (005b7334 to 005b7384).
fn armour_slot(attribute: u32) -> usize {
    let slot = match attribute {
        20 => 0,
        21 | 22 => 1,
        23 => 3,
        24 => 4,
        _ => 5,
    };
    assert!((20..=25).contains(&attribute), "an armour attribute");
    assert!(slot != 2, "the third armour is never read");
    slot
}

/// Bonus attribute `attribute` of `unit` (005b7334 to 005b753a): the stats value less the
/// class's, truncated where either is a float; as a percentage, that bonus × 100 over the
/// class's value, truncated, or 100 when the class's value is not above 0 (0.0001 for the
/// speed). Read from the binary: Ghidra lost the x87 operands.
pub(super) fn read_bonus(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(BONUSES.contains(&attribute), "a bonus attribute");
    let stats = world.kind(unit.owner, unit.class);
    let class = &world.rules.classes[usize::from(unit.class)];
    let rounded = |value: f64| ftol(X87::load_double(value.clamp(-1.0e9, 1.0e9)));
    // `fild` of the class's integer, `fsubr` of the stats float: exact in the x87's precision.
    let float_bonus = |own: f32, base: f32| rounded(f64::from(own) - f64::from(base));
    let int = |value: u32| i64::from(value);
    let (bonus, base) = match attribute {
        20..=25 => {
            let slot = armour_slot(attribute);
            (float_bonus(stats.armor[slot], class.armor[slot]), f64::from(class.armor[slot]))
        }
        26 => (
            clamped(int(stats.reload_milliseconds) - int(class.reload_milliseconds)),
            f64::from(class.reload_milliseconds),
        ),
        27 => (float_bonus(stats.attack, class.attack), f64::from(class.attack)),
        29 => {
            // Milliseconds less the base, then `fmul DAT_00827ac4` to seconds (005b73d4).
            let difference = int(stats.flight_milliseconds) - int(class.flight_milliseconds);
            let seconds = f64::from(clamped(difference)) * f64::from(PER_MILLISECOND);
            // The percentage divides by the base in seconds (005b741d), after the integer's
            // `jle` test.
            let base = f64::from(class.flight_milliseconds) * f64::from(PER_MILLISECOND);
            (rounded(seconds), base)
        }
        33 => (clamped(int(stats.hit_points) - int(class.hit_points)), f64::from(class.hit_points)),
        _ => {
            // The difference of two floats, scaled by `DAT_00825994` (20) before rounding.
            let difference = f64::from(stats.maximum_velocity) - f64::from(class.maximum_velocity);
            let base = f64::from(class.maximum_velocity);
            let share = if base > f64::from(SPEED_EPSILON) {
                rounded(f64::from(rounded(difference * SPEED_SCALE)) * 100.0 / (base * SPEED_SCALE))
            } else {
                100
            };
            return if percent { share } else { rounded(difference * SPEED_SCALE) };
        }
    };
    if !percent {
        return bonus;
    }
    // The class's integer is tested `jle` before the division (005b75bc).
    let share = if base > 0.0 { rounded(f64::from(bonus) * 100.0 / base) } else { 100 };
    assert!(base > 0.0 || share == 100, "no base reads whole");
    assert!(bonus != 0 || share == 0 || share == 100, "no bonus reads as none");
    share
}

/// Attribute 7: an airplane's flight time left (`u+0x28c`) in seconds, truncated (005b705e).
pub(super) const FLIGHT_LEFT: u32 = 7;
/// Attributes 67 and 68: the class's altitude threshold (`class+0x418`) and minimum range
/// (`class+0x41c`), truncated; 100 as a percentage (005b797c).
pub(super) const CLASS_FLOATS: [u32; 2] = [67, 68];

/// Attribute 7, 67 or 68 of `unit` (`FUN_005b6fa0`, read from the binary). The flight time's
/// percentage divides its seconds by the stats' flight time in milliseconds (`+0x130`), as the
/// binary does; with none it reads 100, and a simple unit reads 0.
pub(super) fn read_other(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(attribute == FLIGHT_LEFT || CLASS_FLOATS.contains(&attribute), "another attribute");
    let class = &world.rules.classes[usize::from(unit.class)];
    if attribute != FLIGHT_LEFT {
        let value = if attribute == 67 { class.altitude_threshold } else { class.minimum_range };
        let whole = ftol(X87::load(value.clamp(-1.0e9, 1.0e9)));
        return if percent { 100 } else { whole };
    }
    if !crate::units::is_complex(class, unit.class) {
        return 0;
    }
    let seconds = fild(signed(unit.flight_milliseconds)) * PER_MILLISECOND;
    let value = ftol(seconds);
    let base = signed(world.kind(unit.owner, unit.class).flight_milliseconds);
    if !percent {
        return value;
    }
    let share = if base <= 0 || value == base {
        100
    } else if value == 0 {
        0
    } else {
        ftol(fild(value) * HUNDRED / fild(base))
    };
    assert!(base > 0 || share == 100, "no flight time reads whole");
    share
}

/// Attribute 1: the unit's `+0x40`, a resource's amount left or a gatherer's load (one word in
/// the original, two in the port: `Unit::amount` and `Unit::load`); as a percentage of the
/// player's carry capacity for the class (stats `+0x14c`, an integer; 005b7038).
pub(super) const CARRIED: u32 = 1;
/// Attributes 14 and 15: the rot timer (`+0x2a8`) as a percentage of the class's rot time
/// (`class+0x548`). Case 14 loads the mana and its percentage and then, with no `break`,
/// runs case 15's code over them (read from the binary: 005b7277 falls into 005b7279), so
/// both read the rot timer.
pub(super) const ROT: [u32; 2] = [14, 15];

/// Attributes 2 to 6: attribute 1's word when the unit's resource type (`+0x38`) is the one
/// the attribute names ([`crate::attributes::LOAD_TYPES`]: stone, gold, wood, food, iron),
/// else 0 (`FUN_005b6fa0` cases 2 to 6, which jump into case 1 on a match).
pub(super) const CARRIED_KINDS: core::ops::RangeInclusive<u32> = 2..=6;

/// Attribute 1 to 6 of `unit` (`FUN_005b6fa0` cases 1 to 6, 005b7038): the word, or its
/// percentage of the carry capacity: 100 when that is not positive or the word equals it, 0 for
/// nothing, else `word × 100 / capacity` truncated. Attributes 2 to 6 read 0, with no
/// percentage, for a unit whose type is another: a resource's type is its own ([`World::resource_type_of`]), a load's the
/// load's. An empty gatherer's type is not kept by the port; its word is 0, which reads 0 either
/// way, since a class that carries has a capacity.
pub(super) fn read_carried(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(attribute == CARRIED || CARRIED_KINDS.contains(&attribute), "a carried attribute");
    if attribute != CARRIED {
        let wanted = crate::attributes::LOAD_TYPES[crate::map::index(attribute - 2)];
        let kind =
            if unit.load > 0 { i32::from(unit.load_type) } else { world.resource_type_of(unit) };
        if kind != i32::from(wanted) {
            return 0;
        }
    }
    // A unit is either a resource, whose amount is its word, or something that carries.
    let word = signed(if unit.load > 0 { unit.load } else { unit.amount });
    assert!(word >= 0, "a count");
    if !percent {
        return word;
    }
    // Stats `+0x14c` is an integer; the port keeps the capacity whole in a float.
    #[allow(clippy::cast_possible_truncation, reason = "a whole capacity, clamped")]
    let capacity = world.kind(unit.owner, unit.class).carry_capacity.clamp(0.0, 1.0e9) as i32;
    let share = if capacity <= 0 || word == capacity {
        100
    } else if word == 0 {
        0
    } else {
        percentage(word, capacity)
    };
    assert!(capacity > 0 || share == 100, "no capacity reads whole");
    share
}

/// Attribute 14 or 15 of `unit` (005b721d, 005b7279): its rot timer, or the timer's
/// percentage of the class's rot time: 100 when that is not positive or the timer equals it,
/// 0 for a stopped timer, else truncated. A simple unit, with no body, reads 0. The timer runs
/// only in the death actions ResourcesRotting and UnitRotting (`EEUCLand::UpdateUnit` 00605347,
/// `FUN_006256fb`); a complex unit starts with it at 0 (`EEComplexUnit::Reset` 005ecd26) and
/// every campaign unit stores 0 (`+0x2a8`, `scenario::players::Animation::rot_milliseconds`),
/// so a living unit reads 0 and a body its timer (`Unit::rot`, `crate::death`).
pub(super) fn read_rot(world: &World<'_>, unit: &Unit, attribute: u32, percent: bool) -> i32 {
    assert!(ROT.contains(&attribute), "a rot attribute");
    let class = &world.rules.classes[usize::from(unit.class)];
    if !crate::units::is_complex(class, unit.class) {
        return 0;
    }
    let timer = unit.rot;
    assert!(unit.alive || !unit.deleted, "a unit still listed");
    if !percent {
        return timer;
    }
    let share = if class.rot_milliseconds <= 0 || timer == class.rot_milliseconds {
        100
    } else if timer == 0 {
        0
    } else {
        percentage(timer, class.rot_milliseconds)
    };
    assert!(class.rot_milliseconds > 0 || share == 100, "no rot time reads whole");
    share
}

/// Attribute 13: the body's scale (`u+0x174`, `Unit::scale`).
pub(super) const SCALE: u32 = 13;

/// Attribute 13 of `unit` (`FUN_005b6fa0` case 0xd, read from the binary at 005b718e): the
/// body's scale truncated (`_ftol`); as a percentage of the player's model scale for the class
/// (stats `+0x98`): 100 when that is not above 0, then 0 for a whole scale of 0, 100 when the
/// whole scale equals the stats' truncated, else `(int)(scale × 100.0 / stats)` truncated. A simple unit, with
/// no body, reads the stats' scale rounded (`fistp`), or 1 with no stats.
pub(super) fn read_scale(world: &World<'_>, unit: &Unit, percent: bool) -> i32 {
    let base = world.kind(unit.owner, unit.class).model_scale;
    let class = &world.rules.classes[usize::from(unit.class)];
    if !crate::units::is_complex(class, unit.class) {
        return X87::load(base).round();
    }
    // A Farm's is its effect's (`SetModel_005f010d`), derived where it is read.
    let whole_scale = world.farm_body_scale(unit).unwrap_or(unit.scale);
    let whole = ftol(X87::load(whole_scale));
    if !percent {
        return whole;
    }
    let share = if base <= 0.0 {
        100
    } else if whole == 0 {
        0
    } else if whole == ftol(X87::load(base)) {
        100
    } else {
        ftol(fild(whole) * HUNDRED / base)
    };
    assert!(base > 0.0 || share == 100, "no scale reads whole");
    assert!(whole != 0 || base <= 0.0 || share == 0, "a zero reads none");
    share
}

/// `DAT_00825994`: the speed's scale.
const SPEED_SCALE: f64 = 20.0;
/// `DAT_00827ac0`: the base speed a percentage needs to exceed.
const SPEED_EPSILON: f32 = 1.0e-4;

fn clamped(value: i64) -> i32 {
    i32::try_from(value.clamp(-1_000_000_000, 1_000_000_000)).expect("clamped")
}

/// `value × 100 / base`, truncated (`fild`, `fmul DAT_00825238`, `fdiv` or `fidiv`, then
/// `_ftol` 0053ba92).
pub(super) fn percentage(value: i32, base: i32) -> i32 {
    assert!(base > 0, "a positive base divides");
    let share = ftol(fild(value) * HUNDRED / fild(base));
    assert!(value != 0 || share == 0, "nothing reads as none");
    share
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// The attack reads the player's stats truncated (`_ftol`), and against the class's integer
    /// base; the flight time reads milliseconds as whole seconds through the binary's 0.001, and
    /// its percentage divides by the base in seconds; a class with no base reads 100 percent.
    #[test]
    fn attack_and_flight_time() {
        let mut fixture = Fixture::new();
        fixture.classes[1].attack = 8.0;
        fixture.classes[1].flight_milliseconds = 40_000;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        world.stats_mut(0, 1).attack = 10.5;
        world.stats_mut(0, 1).flight_milliseconds = 30_500;
        let unit = *world.unit(id).expect("spawned");
        assert_eq!(read(&world, &unit, ATTACK, false), 10, "10.5 truncates");
        assert_eq!(read(&world, &unit, ATTACK, true), 125, "10 of 8");
        // 0.001 as a float is a little above a thousandth, so 30,500 ms is just over 30.5 s,
        // and 40,000 ms just over 40 s.
        assert_eq!(read(&world, &unit, FLIGHT_TIME, false), 30, "30.5 s and a little");
        assert_eq!(read(&world, &unit, FLIGHT_TIME, true), 74, "30 of 40 s and a little");
        let mut fixture = Fixture::new();
        fixture.classes[1].attack = 0.0;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let unit = *world.unit(id).expect("spawned");
        assert_eq!(read(&world, &unit, ATTACK, true), 100, "no base attack");
        assert_eq!(read(&world, &unit, FLIGHT_TIME, true), 100, "no base flight time");
        assert_eq!(read(&world, &unit, MORALE, true), 100, "no base morale");
    }

    /// The hero morale reads the player's stats truncated, as a percentage of the class's
    /// integer morale (005b7773): 7.9 of 5 reads 7 and 140.
    #[test]
    fn hero_morale() {
        let mut fixture = Fixture::new();
        fixture.classes[1].hero_morale = 5.0;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        world.stats_mut(0, 1).hero_morale = 7.9;
        let unit = *world.unit(id).expect("spawned");
        assert_eq!(read(&world, &unit, MORALE, false), 7, "7.9 truncates");
        assert_eq!(read(&world, &unit, MORALE, true), 140, "7 of 5");
    }

    /// Attribute 8 counts the units aboard; with no occupant room (every record's) its
    /// percentage is 100, and a simple unit reads 0. Attribute 53 reads the garrison room
    /// when the occupant room is 0 (100 as a percentage), else the room, as a percentage of
    /// the class's.
    #[test]
    fn occupants_and_room() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].garrison_capacity = 6;
        let mut world = fixture.world(1);
        let ship = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let rider = world.spawn(0, 1, 5.5, 5.5, None).expect("room");
        let index = world.index_of(rider).expect("spawned");
        let aboard = world.unit_mut(index);
        (aboard.held, aboard.ferry) = (true, crate::transport::Ferry::Carried { transport: ship });
        world.rostered(index);
        let unit = *world.unit(ship).expect("spawned");
        assert_eq!(read_room(&world, &unit, OCCUPANTS, false), 1, "one aboard");
        assert_eq!(read_room(&world, &unit, OCCUPANTS, true), 100, "no room reads whole");
        assert_eq!(read_room(&world, &unit, ROOM, false), 6, "the garrison room");
        assert_eq!(read_room(&world, &unit, ROOM, true), 100);
        world.stats_mut(0, 1).occupant_room = 4;
        assert_eq!(read_room(&world, &unit, OCCUPANTS, true), 25, "1 of 4");
        assert_eq!(read_room(&world, &unit, ROOM, false), 4, "the player's room");
        assert_eq!(read_room(&world, &unit, ROOM, true), 100, "no class room");
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 1;
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let unit = *world.unit(tree).expect("spawned");
        assert_eq!(read_room(&world, &unit, OCCUPANTS, true), 0, "a simple unit has no body");
    }

    /// The bonuses read the player's stats less the class's: the armours by the binary's
    /// slots (22 reads 21's), the attack truncated, hit points as integers, the speed in
    /// twentieths; percentages are of the class's value, 100 with none.
    #[test]
    fn bonuses_over_the_class() {
        let mut fixture = Fixture::new();
        fixture.classes[1].armor = [2.0, 4.0, 6.0, 8.0, 0.0, 1.0];
        fixture.classes[1].attack = 8.0;
        fixture.classes[1].hit_points = 50;
        fixture.classes[1].maximum_velocity = 0.5;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let stats = world.stats_mut(0, 1);
        stats.armor = [3.0, 5.5, 9.0, 10.0, 2.0, 1.0];
        stats.attack = 10.5;
        stats.hit_points = 75;
        stats.maximum_velocity = 0.6;
        let unit = *world.unit(id).expect("spawned");
        let read = |attribute, percent| read_bonus(&world, &unit, attribute, percent);
        assert_eq!((read(20, false), read(20, true)), (1, 50), "1 over 2");
        assert_eq!((read(21, false), read(22, false)), (1, 1), "1.5 truncated, twice");
        assert_eq!((read(23, false), read(23, true)), (2, 25), "the fourth slot");
        assert_eq!((read(24, false), read(24, true)), (2, 100), "no base armour");
        assert_eq!((read(27, false), read(27, true)), (2, 25), "2.5 truncated, 2 of 8");
        assert_eq!((read(33, false), read(33, true)), (25, 50), "25 of 50");
        assert_eq!((read(38, false), read(38, true)), (2, 20), "0.1 is 2 twentieths of 10");
    }

    /// Attribute 1 is a resource's amount or a gatherer's load, as a percentage of the carry
    /// capacity (100 with none); 14 and 15 read the rot timer, 0 for the living, whose
    /// percentage is 0 of a rot time and 100 of none, and 0 for a simple unit.
    #[test]
    fn carried_and_rot() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 4;
        fixture.classes[1].carry_capacity = 20.0;
        fixture.classes[1].rot_milliseconds = 30_000;
        fixture.classes[2].unit_class = 1;
        // A tree: a resource holds its amount only with a type (`ResetUnitToFull` 006081b6).
        fixture.classes[2].resource_type = 3;
        fixture.classes[2].resource_amount = 300;
        fixture.classes[2].carry_capacity = 0.0;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).expect("room");
        let index = world.index_of(id).expect("spawned");
        world.unit_mut(index).load = 5;
        let tree = world.spawn(0, 2, 6.5, 6.5, None).expect("room");
        let (unit, tree) = (*world.unit(id).expect("spawned"), *world.unit(tree).expect("spawned"));
        assert_eq!(
            (read_carried(&world, &unit, 1, false), read_carried(&world, &unit, 1, true)),
            (5, 25)
        );
        assert_eq!(read_carried(&world, &tree, 1, false), 300, "a resource's amount");
        assert_eq!(read_carried(&world, &tree, 1, true), 100, "no capacity reads whole");
        assert_eq!((read_rot(&world, &unit, 14, false), read_rot(&world, &unit, 15, true)), (0, 0));
        assert_eq!(read_rot(&world, &tree, 15, true), 0, "a simple unit has no timer");
        world.stats_mut(1, 1).carry_capacity = 5.0;
        let unit = *world.unit(id).expect("spawned");
        assert_eq!(read_carried(&world, &unit, 1, true), 100, "a full load");
    }

    /// Attributes 2 to 6 read attribute 1's word only for their own type (stone, gold, wood,
    /// food, iron): a tree of wood reads its amount under 4 and 0 under 2, a citizen carrying
    /// stone its load and percentage under 2 and 0 under 4, with no percentage either.
    #[test]
    fn carried_by_type() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 4;
        fixture.classes[1].carry_capacity = 20.0;
        fixture.classes[2].unit_class = 1;
        fixture.classes[2].resource_amount = 300;
        fixture.classes[2].resource_type = 3;
        fixture.classes[2].carry_capacity = 0.0;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).expect("room");
        let index = world.index_of(id).expect("spawned");
        (world.unit_mut(index).load, world.unit_mut(index).load_type) = (5, 4);
        let tree = world.spawn(0, 2, 6.5, 6.5, None).expect("room");
        let (unit, tree) = (*world.unit(id).expect("spawned"), *world.unit(tree).expect("spawned"));
        assert_eq!(read_carried(&world, &tree, 4, false), 300, "wood under wood");
        assert_eq!(read_carried(&world, &tree, 4, true), 100, "no capacity reads whole");
        assert_eq!(read_carried(&world, &tree, 2, true), 0, "not stone, not even whole");
        assert_eq!(read_carried(&world, &unit, 2, false), 5, "stone under stone");
        assert_eq!(read_carried(&world, &unit, 2, true), 25, "a quarter of the capacity");
        assert_eq!(read_carried(&world, &unit, 4, false), 0, "not wood");
        assert_eq!(read_carried(&world, &unit, 6, true), 0, "not iron");
    }

    /// Attribute 13 is the body's scale truncated: its class's (2) for a unit made in play; as a
    /// percentage of its player's model scale (stats `+0x98`) 0 for a scale under 1, 100 when
    /// the whole parts agree, else the truncated ratio; a simple unit reads its stats' scale
    /// rounded.
    /// Object effect kind 8 changes it: adding 50 percent of the class's model scale of 2.0
    /// gives 1.0 more, subtracting more than it has leaves 0.001, and setting takes the value.
    #[test]
    fn the_body_scale() {
        let mut fixture = Fixture::new();
        fixture.classes[1].model_scale = 2.0;
        fixture.classes[2].unit_class = 1;
        fixture.classes[2].model_scale = 2.5;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).expect("room");
        let tree = world.spawn(0, 2, 6.5, 6.5, None).expect("room");
        let index = world.index_of(id).expect("spawned");
        let read = |world: &World<'_>, percent| read_scale(world, world.unit(id).unwrap(), percent);
        assert_eq!((read(&world, false), read(&world, true)), (2, 100), "made in play: 2.0");
        assert_eq!(read_scale(&world, world.unit(tree).unwrap(), false), 2, "2.5 rounds to even");
        world.change_attribute(index, SCALE, (0, 50), true);
        assert_eq!(world.unit(id).unwrap().scale, 3.0, "2.0 and half of 2.0");
        assert_eq!(read(&world, true), 150, "half again the class's");
        world.unit_mut(index).scale = 0.5;
        assert_eq!((read(&world, false), read(&world, true)), (0, 0), "under 1 reads none");
        world.change_attribute(index, SCALE, (1, 3), false);
        assert_eq!(world.unit(id).unwrap().scale, 0.001, "never below 0.001");
        world.change_attribute(index, SCALE, (2, 7), false);
        assert_eq!((read(&world, false), read(&world, true)), (7, 350), "set to 7");
    }

    /// Attribute 7 is the flight time left in whole seconds, its percentage of the stats'
    /// milliseconds (the binary's mixed units); 67 and 68 truncate the class's floats and read
    /// 100 as percentages.
    #[test]
    fn flight_left_and_class_floats() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        fixture.classes[1].flight_milliseconds = 400;
        fixture.classes[1].altitude_threshold = 2.5;
        fixture.classes[1].minimum_range = 3.5;
        let mut world = fixture.world(1);
        let id = world.spawn(0, 1, 3.5, 3.5, None).expect("room");
        let index = world.index_of(id).expect("spawned");
        world.unit_mut(index).flight_milliseconds = 30_000;
        let unit = *world.unit(id).expect("spawned");
        assert_eq!(read_other(&world, &unit, FLIGHT_LEFT, false), 30);
        assert_eq!(read_other(&world, &unit, FLIGHT_LEFT, true), 7, "30 s over 400 ms, 7.5");
        assert_eq!(read_other(&world, &unit, 67, false), 2, "2.5 truncated");
        assert_eq!(read_other(&world, &unit, 68, false), 3, "3.5 truncated");
        assert_eq!(read_other(&world, &unit, 68, true), 100);
    }
}
