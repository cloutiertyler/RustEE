//! Civilizations (`EECivilization`, `notes/economy.md` 6.1): the powers a player's
//! civilization buys, each a `(category << 6) | slot` code naming a `dbcivilization` category
//! and one of its 37 bonus slots.
//!
//! A civilization file (`Data\Civilizations\*.civ`) is little-endian: a `u32` length and that
//! many bytes of name, then a `u32` count and that many `u32` power codes, and nothing after.

use crate::scalar::X87;

/// Powers one civilization holds at most.
pub const POWERS_MAX: usize = 64;
/// The bonus slots per category.
pub const SLOTS: u32 = 37;
/// The slot that raises the player's population cap by a share of it (`notes/economy.md` 6.1).
pub(crate) const POPULATION_SLOT: u32 = 21;
/// The slot that raises hit points, the one the game variant scales.
const HIT_POINT_SLOT: u32 = 2;
/// The unit class of fishing boats (`dbobjects` 0x120), which slot 9 skips and slot 17 alone
/// reaches (`FUN_00669b64` compares `class+0x4b4` with 22).
const FISHING_BOAT: i32 = 22;
/// The slots that change the player's conversion susceptibility (×) and elevation bonus (+).
const CONVERSION_SLOT: u32 = 16;
const ELEVATION_SLOT: u32 = 20;
const NAME_BYTES_MAX: u32 = 256;
const _: () = assert!(POWERS_MAX > 0 && SLOTS < 64, "a slot fits in six bits");

/// Why a civilization file could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CivilizationError {
    Truncated,
    /// A length or count beyond the limits, or bytes after the last power.
    Malformed,
}

/// A civilization: its name and its powers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civilization<'a> {
    pub name: &'a [u8],
    powers: [u32; POWERS_MAX],
    count: u8,
}

/// One power: a `dbcivilization` category and a bonus slot in it, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Power {
    pub category: u32,
    pub slot: u32,
}

impl Power {
    /// The power a code names (`EECivilizationManager::SplitAttribute` 00669a6a): the
    /// original keeps codes as 16-bit words, so only the low 16 bits name the category,
    /// `(code & 0xffff) >> 6`, and the slot is the low six.
    pub fn of(code: u32) -> Power {
        let made = Power { category: (code & 0xffff) >> 6, slot: code & 63 };
        assert_eq!(made.category << 6 | made.slot, code & 0xffff, "the word splits exactly");
        assert!(made.category < 1024, "ten bits of category");
        assert!(made.slot < 64, "six bits");
        made
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, CivilizationError> {
    let word = bytes.get(at..at + 4).ok_or(CivilizationError::Truncated)?;
    assert_eq!(word.len(), 4, "a word");
    assert!(at + 4 <= bytes.len(), "read inside the file");
    Ok(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

impl<'a> Civilization<'a> {
    /// Reads a civilization file.
    pub fn parse(bytes: &'a [u8]) -> Result<Civilization<'a>, CivilizationError> {
        let length = u32_at(bytes, 0)?;
        if length > NAME_BYTES_MAX {
            return Err(CivilizationError::Malformed);
        }
        let name_end = 4 + crate::map::index(length);
        let name = bytes.get(4..name_end).ok_or(CivilizationError::Truncated)?;
        let count = u32_at(bytes, name_end)?;
        if crate::map::index(count) > POWERS_MAX {
            return Err(CivilizationError::Malformed);
        }
        let mut powers = [0u32; POWERS_MAX];
        for (k, power) in powers.iter_mut().take(crate::map::index(count)).enumerate() {
            *power = u32_at(bytes, name_end + 4 + 4 * k)?;
        }
        if bytes.len() != name_end + 4 + 4 * crate::map::index(count) {
            return Err(CivilizationError::Malformed);
        }
        let made = Civilization { name, powers, count: u8::try_from(count).expect("bounded") };
        assert!(usize::from(made.count) <= POWERS_MAX, "a bounded list");
        assert_eq!(made.name.len(), crate::map::index(length), "the whole name");
        assert_eq!(bytes.len(), name_end + 4 + 4 * usize::from(made.count), "the whole file");
        Ok(made)
    }

    /// Its powers, in the file's order.
    pub fn powers(&self) -> impl Iterator<Item = Power> + '_ {
        assert!(usize::from(self.count) <= POWERS_MAX, "a bounded list");
        self.powers[..usize::from(self.count)].iter().map(|c| Power::of(*c))
    }
}

/// The categories the manager holds at most: its array at `+4` has room for 35 records of
/// 0x1a0 bytes before the count at `+0x3904`, and `ForEachUpgrade` (0066996b) walks 35.
pub const CATEGORIES_MAX: usize = 35;
const _: () = assert!(CATEGORIES_MAX * 0x1a0 + 4 <= 0x3904, "the array fits before the count");

/// A `dbcivilization` category: the unit set its bonuses touch, each slot's value and base
/// point cost, and the cost each pick already made in the category adds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Category {
    pub unit_set: i32,
    pub values: [f32; SLOTS as usize],
    /// Each slot's base cost, the float after its value (`0x7c + 8 × (slot − 1)`); a pick
    /// costs it times 100, rounded (`FUN_00521acb`).
    pub costs: [f32; SLOTS as usize],
    /// Points each power already picked in the category adds to a pick (`+0x70`, 0066952c).
    pub cost_increase_per_pick: i32,
}

impl Default for Category {
    fn default() -> Category {
        let made = Category {
            unit_set: -1,
            values: [0.0; SLOTS as usize],
            costs: [0.0; SLOTS as usize],
            cost_increase_per_pick: 0,
        };
        assert!(made.unit_set < 0, "no unit set");
        assert_eq!(made.cost_increase_per_pick, 0, "free");
        made
    }
}

/// Reads `dbcivilization` into `categories` as `FUN_00669292` and `FUN_00669263` do: every
/// record whose `index` is positive is appended, in file order, so a power's category is a
/// position among the kept records and not a record's index. The shipped table's empty
/// records 0 and 13 are skipped, so category 0 is "Civ - General" (index 1) and category 24
/// "Civ - Economy" (index 26), which China's power 0x60c (slot 12, other food) names.
/// A slot's value is the float at `0x78 + 8 × (slot − 1)` and its base cost the one after it.
/// Slots past the kept records are left empty. Returns how many were read.
pub fn load_categories(file: &[u8], categories: &mut [Category]) -> Result<u32, db::Error> {
    use db::generated::dbcivilization::{RECORD_BYTES, Row};
    let table = db::Table::parse(file, RECORD_BYTES)?;
    categories.fill(Category::default());
    let room = categories.len().min(CATEGORIES_MAX);
    let mut read = 0u32;
    for position in 0..table.count() {
        let record = table.record(position).expect("in range");
        let row = Row::new(record).expect("whole records");
        if row.index() <= 0 {
            continue;
        }
        let Some(slot) = categories[..room].get_mut(crate::map::index(read)) else {
            break;
        };
        let float_at = |at: usize| {
            let word = &record.bytes[at..at + 4];
            let v = f32::from_le_bytes([word[0], word[1], word[2], word[3]]);
            if v.is_finite() { v } else { 0.0 }
        };
        let mut made = Category {
            unit_set: row.unit_set(),
            cost_increase_per_pick: row.cost_increase_per_pick(),
            ..Category::default()
        };
        for k in 0..SLOTS as usize {
            made.values[k] = float_at(0x78 + 8 * k);
            made.costs[k] = float_at(0x7c + 8 * k);
        }
        *slot = made;
        read += 1;
    }
    assert!(read <= table.count(), "a category per record at most");
    assert!(crate::map::index(read) <= room, "within the manager's array");
    assert!(categories.iter().all(|c| c.values.iter().all(|v| v.is_finite())), "numbers");
    Ok(read)
}

/// `base × value`, rounded half up, as the bonuses change a whole-number stat: `fild` the
/// base, `fmul` the value, `fadd` 0.5 (`DAT_00824ad0`), `_ftol` of the unrounded sum
/// (`FUN_00669b64`, e.g. 00669c0a to 00669c19; armour `FUN_0066a00d` 0066a01b).
#[allow(clippy::cast_precision_loss, reason = "a whole stat, exact in a float")]
fn share(base: f32, value: f32) -> f32 {
    assert!(base.is_finite() && value.is_finite(), "numbers in");
    let step = (X87::load(base) * value + 0.5f32).truncate() as f32;
    assert!(step.is_finite(), "a number");
    assert!(value != 0.0 || step == 0.0 || base >= 1.0, "nothing from nothing");
    step
}

/// `current + max(base × value, least)` for a stat the original keeps as a float: the
/// product stays on the stack, is compared with `least` (1.0, `DAT_008254dc`) and added to
/// the current value, and only the sum is stored (00669c9e to 00669cc1, 00669cec). No
/// rounding to a whole number.
fn grown(current: f32, base: f32, value: f32, least: Option<f32>) -> f32 {
    assert!(current.is_finite() && base.is_finite() && value.is_finite(), "numbers in");
    let step = X87::load(base) * value;
    let step = match least {
        Some(least) if step < least => X87::load(least),
        _ => step,
    };
    let sum = (X87::load(current) + step).store();
    assert!(sum.is_finite(), "a number");
    assert!(least.is_none_or(|l| l < 0.0 || sum >= current), "a floor never lowers it");
    sum
}

/// Slot 2's hit points (`FUN_00638c1b`): the step `base × value` stored as a float, added to
/// the current maximum, stored, and rounded with `fistp` (ties to even), at least 1.
fn grown_hit_points(current: u32, base: u32, value: f32) -> u32 {
    assert!(value.is_finite(), "a number");
    let step = (X87::load_double(f64::from(base)) * value).store();
    let sum = (X87::load_double(f64::from(current)) + step).store();
    let rounded = crate::scalar::round_ties_even(sum.clamp(1.0, 1.0e9)).max(1);
    assert!(rounded >= 1, "at least a hit point");
    u32::try_from(rounded).expect("positive")
}

/// Slot 2's factor for the living units (`FUN_00638c1b`, 00638c27 to 00638c4d): the old
/// maximum and the base loaded with `fild`, `base × value + old`, divided by the old maximum
/// on the stack, and only the quotient stored as a float.
fn hit_point_factor(old: u32, base: u32, value: f32) -> f32 {
    assert!(value.is_finite(), "a number");
    let old = X87::load_double(f64::from(old));
    let factor = ((X87::load_double(f64::from(base)) * value + old) / old).store();
    assert!(!factor.is_finite() || factor >= 0.0 || value < 0.0, "grows for a gain");
    assert!(base > 0 || factor == 1.0 || !factor.is_finite(), "nothing from no base");
    factor
}

/// A unit's hit points under `factor` (`EEHitPointUpgrader::Apply` 00638cbf): `fild` the hit
/// points, `fmul` the factor, store as a float, round with `fistp` (ties to even), and at
/// least 1. A product beyond `i32` (an old maximum of 0 makes the factor infinite) rounds to
/// the integer indefinite, which is not above 1, so 1.
fn upgraded_hit_points(hit_points: u32, factor: f32) -> u32 {
    let product = (X87::load_double(f64::from(hit_points)) * factor).store();
    let rounded = X87::load(product).round();
    let kept = if rounded > 1 { rounded } else { 1 };
    assert!(kept >= 1, "at least a hit point");
    assert!(hit_points > 0, "only living units are upgraded");
    u32::try_from(kept).expect("positive")
}

/// A price or time cut of `cut` cut again by a power of `value` (stats 23 and 15, 00669f76 to
/// 00669f7f): the original keeps what is left, the multiplier at `stats+0x90` or `+0x94`, and
/// `(1 − value) × left` stays on the stack until it is stored. The port keeps one less what is
/// left, which loses nothing while at least half is left.
fn cut_again(cut: f32, value: f32) -> f32 {
    assert!((0.0..=1.0).contains(&cut), "a share");
    let left = ((X87::load(1.0) - value) * (1.0 - cut)).store().clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&left), "a share is left");
    1.0 - left
}

/// Slot 7's flight time added: the base's share, rounded half up, at least a millisecond
/// (`FUN_00669b64`).
fn flight_share(base: u32, value: f32) -> u32 {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "milliseconds, clamped"
    )]
    let more = share(base as f32, value).clamp(1.0, 1.0e9) as u32;
    assert!(more >= 1, "at least a millisecond");
    assert!(more <= 1_000_000_000, "a bounded flight time");
    more
}

/// The gather slots a civilization slot from 9 to 14, or 17, shortens for a class of
/// `unit_class` (the slots: wood, stone, gold, iron, owned food, unowned food, other food).
fn gather_slots(slot: u32, unit_class: i32) -> &'static [usize] {
    let slots: &[usize] = match slot {
        9 if unit_class == FISHING_BOAT => &[],
        9 => &[4, 5],
        17 if unit_class == FISHING_BOAT => &[4],
        17 => &[],
        10 => &[0],
        11 => &[2],
        12 => &[6],
        13 => &[1],
        _ => &[3],
    };
    assert!(slots.iter().all(|s| *s < crate::classes::GATHER_SLOTS), "gather slots");
    assert!(
        slot != 17 || unit_class == FISHING_BOAT || slots.is_empty(),
        "17 is for fishing boats"
    );
    slots
}

impl crate::world::World<'_> {
    /// Gives player `player` its civilization's powers (`FUN_00669ade`, `FUN_00669b64`): for
    /// each, every class in its category's unit set has the slot's stat changed by its base
    /// times the slot's value: whole-number stats rounded half up, hit points to even, and the
    /// float stats (attack, range, sight, speed, area effect) not rounded at all, as
    /// `FUN_00669b64` keeps them. Ported: 1 attack (at least 1), 2 hit points,
    /// 3 reload, 4 armours, 5 range and sight (each at least 1), 6 speed, 7 flight time (at
    /// least 1 ms), 8 area effect, 9 to 14 and 17 gather times (9 skipping fishing boats, 17
    /// only them), 15 the time to make it and 23 its price (each multiplied by `1 − v`), 18
    /// repair, 19 aura reach, and 16, 20 and 21 the player's conversion susceptibility,
    /// elevation bonus and population cap (once). Returns the classes changed (and the
    /// population bonuses given).
    pub fn apply_civilization(
        &mut self,
        player: u8,
        powers: impl Iterator<Item = Power>,
        categories: &[Category],
    ) -> u32 {
        let mut changed = 0u32;
        for power in powers.take(POWERS_MAX) {
            let Some(category) =
                usize::try_from(power.category).ok().and_then(|c| categories.get(c))
            else {
                continue;
            };
            let Some(value) =
                power.slot.checked_sub(1).and_then(|s| category.values.get(s as usize)).copied()
            else {
                continue;
            };
            if power.slot == CONVERSION_SLOT || power.slot == ELEVATION_SLOT {
                // Player factors, once a power (`notes/economy.md` 6.1).
                let slot = usize::from(player);
                if power.slot == CONVERSION_SLOT {
                    self.conversion_susceptibility[slot] *= value;
                } else {
                    self.elevation_bonus[slot] += value;
                }
                assert!(self.conversion_susceptibility[slot].is_finite(), "a factor");
                changed += 1;
                continue;
            }
            if power.slot == POPULATION_SLOT {
                // A share of the cap, once (`+0xb1c += trunc(cap × v + 0.5)`, `notes/economy.md`
                // 6.1): `fild`, `fmul`, `fadd` 0.5 and `_ftol` of the unrounded sum (00669f4a).
                let cap = self.power_population_cap(player);
                assert!(cap <= 200_000, "a cap of the lobby's order");
                let share = X87::load_double(f64::from(cap)) * value + 0.5f32;
                let add = share.truncate().clamp(-100_000, 100_000);
                let bonus = &mut self.population_bonus[usize::from(player)];
                *bonus = bonus.saturating_add(add);
                changed += 1;
                continue;
            }
            let classes = u16::try_from(self.rules.classes.len()).unwrap_or(u16::MAX);
            for class in 0..classes {
                let in_set =
                    category.unit_set > 0 && self.rules.catalog.in_set(category.unit_set, class);
                if !in_set || !self.rules.classes[usize::from(class)].present {
                    continue;
                }
                changed += u32::from(self.bonus(player, class, (power.slot, value)));
            }
        }
        assert!(
            changed
                <= u32::try_from(POWERS_MAX).expect("small")
                    * u32::try_from(self.rules.classes.len()).unwrap_or(u32::MAX)
        );
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(changed == 0 || !categories.is_empty(), "changes come from categories");
        changed
    }

    /// One bonus slot on one class for one player; whether the slot is ported.
    fn bonus(&mut self, player: u8, class: u16, (slot, value): (u32, f32)) -> bool {
        let base = self.rules.classes[usize::from(class)];
        let current = *self.kind(player, class);
        let mut next = current;
        // A hit point power is scaled by the game variant (`EECBProcessUpgrade`'s slot 1,
        // 0066a078): the variant's factor for the class plus 1.0 (`DAT_008254dc`) times the
        // value, stored as the float argument. No other slot asks the variant.
        let value = if slot == HIT_POINT_SLOT {
            ((X87::load(self.variant_set_factor(class)) + 1.0) * value).store()
        } else {
            value
        };
        let time = |now: u32, base: u32| -> u32 {
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "milliseconds"
            )]
            let made = (now as f32 - share(base as f32, value)).max(0.0) as u32;
            made
        };
        match slot {
            // A class with no attack of its own gains none (00669b64, case 1).
            1 if base.attack == 0.0 => {}
            1 => next.attack = grown(current.attack, base.attack, value, Some(1.0)),
            HIT_POINT_SLOT => {
                let grown = grown_hit_points(current.hit_points, base.hit_points, value);
                next.hit_points = grown.max(current.hit_points);
            }
            3 => {
                next.reload_milliseconds =
                    time(current.reload_milliseconds, base.reload_milliseconds);
            }
            4 => {
                for (armor, base_armor) in next.armor.iter_mut().zip(base.armor) {
                    // At least 1 of each, whatever the base (0066a00d: `cmp eax, 1`, `jge`).
                    *armor += share(base_armor, value).max(1.0);
                }
            }
            5 => {
                next.range = grown(current.range, base.range, value, Some(1.0));
                next.line_of_sight =
                    grown(current.line_of_sight, base.line_of_sight, value, Some(1.0));
            }
            6 => {
                let speed = grown(current.maximum_velocity, base.maximum_velocity, value, None);
                crate::classes::set_speed(&mut next, &base, speed);
            }
            7 => {
                let more = flight_share(base.flight_milliseconds, value);
                next.flight_milliseconds = next.flight_milliseconds.saturating_add(more);
            }
            8 => next.area_effect = grown(current.area_effect, base.area_effect, value, None),
            18 => next.repair_rate += share(base.repair_rate, value).max(1.0),
            9..=14 | 17 => {
                let slots = gather_slots(slot, current.unit_class);
                for s in slots {
                    next.gather_milliseconds[*s] =
                        time(current.gather_milliseconds[*s], base.gather_milliseconds[*s]);
                }
            }
            // Stat 0x13 (00669ed7): the class's `+0x428` times the value, at least 1.0
            // (`DAT_008254dc`), added to `stats+0x84` on the stack and stored.
            19 => next.reach.0 = grown(current.reach.0, base.reach.0, value, Some(1.0)),
            15 => next.time_cut = cut_again(current.time_cut, value),
            23 => next.cost_cut = cut_again(current.cost_cut, value),
            _ => return false,
        }
        assert_eq!(next.present, current.present, "bonuses never make or remove a class");
        assert!(next.attack >= current.attack, "bonuses never weaken attack");
        assert!(next.hit_points >= current.hit_points, "nor hit points");
        assert!(next.maximum_velocity >= current.maximum_velocity, "nor speed");
        assert!(next.range >= current.range, "nor range");
        assert!(next.flight_milliseconds >= current.flight_milliseconds, "nor flight time");
        assert!((0.0..=1.0).contains(&next.time_cut), "a share of the time");
        assert!((0.0..=1.0).contains(&next.cost_cut), "a share of the price");
        assert!(next.reload_milliseconds <= current.reload_milliseconds, "times only shrink");
        if slot == HIT_POINT_SLOT {
            // The living units take the upgrader's factor (00638cbf), not replace_class's
            // share, so the class is stored with its old maximum and then raised.
            let raised = next.hit_points;
            next.hit_points = current.hit_points;
            self.replace_class(player, class, current, next);
            self.stats_mut(player, class).hit_points = raised;
            if base.hit_points > 0 {
                let factor = hit_point_factor(current.hit_points, base.hit_points, value);
                self.upgrade_hit_points(player, class, factor);
            }
            return true;
        }
        self.replace_class(player, class, current, next);
        true
    }

    /// The population cap a population power takes its share of (00669f60): the player's
    /// slot 31. A person's is its own cap. A computer player's (004311b9) is its population
    /// target `+0xccc`, which its constructor leaves 0 and only the minute's pass of its think
    /// (0042f7a5) fills; slot 31 fills it itself only for a player whose Active toggle is off.
    /// The first think picks the nation (0043d3ab, called at 0043f9a4) before that pass
    /// (0043fa98), so a computer player's nation adds nothing to its cap
    /// ([`World::population_cap`]).
    fn power_population_cap(&self, player: u8) -> u32 {
        let cap = self.population_cap(player).unwrap_or(0);
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(cap == 0 || self.base_population_cap(player).is_some(), "a cap under a limit");
        cap
    }

    /// `EEHitPointUpgrader` (vtable 00833b38) over `player`'s units (`EEForEachUnitOf`
    /// 00630944, from 00638c1b outside a load): each unit of `class` with hit points that is
    /// not a foundation waiting to begin (unit slot 22, `+0x345`) has its hit points times
    /// the factor, rounded to even and at least 1, set (`SetHitPoints` 00616f30). They are
    /// not held to the new maximum.
    fn upgrade_hit_points(&mut self, player: u8, class: u16, factor: f32) {
        let mut upgraded = 0u32;
        for index in 0..self.unit_count {
            let unit = &mut self.units[crate::map::index(index)];
            let waiting = crate::sight::waiting_to_begin(unit);
            let listed = unit.alive && !unit.deleted && unit.owner == player;
            if !listed || unit.class != class || unit.hit_points == 0 || waiting {
                continue;
            }
            unit.hit_points = upgraded_hit_points(unit.hit_points, factor);
            upgraded += 1;
        }
        assert!(upgraded <= self.unit_count, "each unit once");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Civilization, CivilizationError, Power};
    use std::vec::Vec;

    /// A file of a five-letter name and two powers reads back; a code splits into its category
    /// and slot; a short file or bytes after the last power are errors.
    #[test]
    fn civilizations_read_their_powers() {
        let mut file = Vec::new();
        file.extend_from_slice(&5u32.to_le_bytes());
        file.extend_from_slice(b"Abcde");
        file.extend_from_slice(&2u32.to_le_bytes());
        for code in [0x15u32, 24 << 6 | 12] {
            file.extend_from_slice(&code.to_le_bytes());
        }
        let civ = Civilization::parse(&file).unwrap();
        assert_eq!(civ.name, b"Abcde");
        let powers: Vec<Power> = civ.powers().collect();
        assert_eq!(powers, [Power { category: 0, slot: 21 }, Power { category: 24, slot: 12 }]);
        // Only the low word names a power, as 00669a6a masks it.
        assert_eq!(Power::of(0x0001_0000 | 24 << 6 | 12), Power { category: 24, slot: 12 });
        assert_eq!(Civilization::parse(&file[..file.len() - 1]), Err(CivilizationError::Truncated));
        file.push(0);
        assert_eq!(Civilization::parse(&file), Err(CivilizationError::Malformed));
    }

    /// Three records, the middle one empty (index 0) as the shipped record 13 is: the two kept
    /// become categories 0 and 1 in file order (`FUN_00669263` appends), with each slot's value
    /// and base cost and the record's cost per pick; nothing is kept at the empty record's index.
    #[test]
    fn categories_are_the_kept_records_in_order() {
        let bytes = db::generated::dbcivilization::RECORD_BYTES as usize;
        let mut file = Vec::new();
        file.extend_from_slice(&3u32.to_le_bytes());
        for (index, unit_set) in [(5i32, 17i32), (0, 0), (9, 39)] {
            let mut record = std::vec![0u8; bytes];
            record[4..8].copy_from_slice(&index.to_le_bytes());
            record[0x70..0x74].copy_from_slice(&(index / 2).to_le_bytes());
            record[0x74..0x78].copy_from_slice(&unit_set.to_le_bytes());
            record[0xd0..0xd4].copy_from_slice(&0.2f32.to_le_bytes()); // slot 12's value
            record[0xd4..0xd8].copy_from_slice(&0.35f32.to_le_bytes()); // and its cost
            file.extend_from_slice(&record);
        }
        let mut categories = [super::Category::default(); 4];
        assert_eq!(super::load_categories(&file, &mut categories), Ok(2));
        assert_eq!([categories[0].unit_set, categories[1].unit_set], [17, 39]);
        assert_eq!(
            [categories[0].cost_increase_per_pick, categories[1].cost_increase_per_pick],
            [2, 4]
        );
        assert_eq!((categories[1].values[11], categories[1].costs[11]), (0.2, 0.35));
        assert_eq!(categories[2], super::Category::default(), "nothing past the kept records");
    }

    /// A power in a category whose unit set holds the fighter: an attack bonus of 0.5 lifts
    /// player 1's fighters from 10 to 15 (10 x 0.5) and leaves player 2's.
    #[test]
    fn powers_raise_their_categories_classes() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut set = [0u64; crate::effects::SET_WORDS];
        set[0] = 1 << 1;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS], set];
        let mut world = fixture.world(2);
        let mut categories = [super::Category::default(); 2];
        categories[1].unit_set = 1;
        categories[1].values[0] = 0.5;
        let powers = [Power { category: 1, slot: 1 }];
        assert_eq!(world.apply_civilization(1, powers.into_iter(), &categories), 1);
        assert_eq!(world.kind(1, 1).attack, 15.0, "raised");
        assert_eq!(world.kind(2, 1).attack, 10.0, "another player's untouched");
        assert_eq!(world.kind(1, 2).attack, 10.0, "a class outside the set untouched");
        // A price cut of a half (slot 23) and a time cut of a quarter (slot 15).
        categories[1].values[22] = 0.5;
        categories[1].values[14] = 0.25;
        let cuts = [Power { category: 1, slot: 23 }, Power { category: 1, slot: 15 }];
        assert_eq!(world.apply_civilization(1, cuts.into_iter(), &categories), 2);
        let costs = [0, 0, 30, 0, 0, 60, 0];
        let tech = crate::techs::Tech { costs, ..crate::techs::Tech::default() };
        assert_eq!(world.price(1, 1, &tech), [0, 0, 15, 0, 0, 30, 0], "half price");
        assert_eq!(world.price(2, 1, &tech), costs, "another player pays in full");
        assert_eq!(world.kind(1, 1).time_cut, 0.25, "a quarter less time");
    }

    /// Two price or time powers on one class (stats 23 and 15, 00669f76 to 00669f7f), against the
    /// stack's arithmetic done by hand in doubles: a tenth off twice leaves 0x3f4f5c29, where
    /// rounding `1 − 0.1` before the second product leaves 0x3f4f5c28; a tenth and then three
    /// tenths leave 0x3f2147ae. One power is exact.
    #[test]
    fn stacked_cuts_multiply_unrounded() {
        for (first, second, left) in [
            (0.1f32, 0.1f32, 0x3f4f_5c29u32),
            (0.1, 0.3, 0x3f21_47ae),
            (0.05, 0.1, 0x3f5a_e147),
            (0.2, 0.1, 0x3f38_51ec),
            (0.0, 0.2, 0x3f4c_cccd),
        ] {
            let cut = super::cut_again(super::cut_again(0.0, first), second);
            assert_eq!((1.0 - cut).to_bits(), left, "{first} then {second}");
        }
    }

    /// Slot 4 adds at least 1 to each of the six armours, whatever the base (0066a00d): bases of
    /// 0, 2 and 10 with 0.2 gain 1, 1 (0.4 and 0.5 truncate to 0) and 2. Slot 1 gives a class
    /// with no attack of its own none (00669b64, case 1), where one with 2 gains the least, 1.
    #[test]
    fn armour_powers_give_at_least_one_and_the_unarmed_gain_no_attack() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].armor = [0.0, 2.0, 10.0, 0.0, 2.0, 10.0];
        fixture.classes[1].attack = 2.0;
        fixture.classes[2].attack = 0.0;
        let mut set = [0u64; crate::effects::SET_WORDS];
        set[0] = 1 << 1 | 1 << 2;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS], set];
        let mut world = fixture.world(9);
        let mut categories = [super::Category { unit_set: 1, ..super::Category::default() }];
        (categories[0].values[0], categories[0].values[3]) = (0.2, 0.2);
        let powers = [1, 4].map(|slot| Power { category: 0, slot });
        world.apply_civilization(1, powers.into_iter(), &categories);
        assert_eq!(world.kind(1, 1).armor, [1.0, 3.0, 12.0, 1.0, 3.0, 12.0]);
        assert_eq!((world.kind(1, 1).attack, world.kind(1, 2).attack), (3.0, 0.0));
        assert_eq!(world.kind(0, 1).armor[0], 0.0, "another player's as they were");
    }

    /// Slot 21 worth a quarter, a limit of 100 between two players: a person's cap of 50 gains
    /// 13 (12.5 and a half, truncated). A computer player whose population target is not
    /// computed yet, as on the first think that picks its nation, gains nothing (slot 31,
    /// 004311b9, answers `+0xccc`, still 0); one with a target of 16 gains 4; with Ignore on,
    /// its own cap of 50 then counts.
    #[test]
    fn a_population_power_takes_its_share_of_slot_31() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        world.set_population_limit(100);
        let made = crate::create_game::Constructed { look_ms: 0, replenish_ms: 0 };
        world.computer_state.constructed[1] = Some(made);
        let mut categories = [super::Category { unit_set: 1, ..super::Category::default() }];
        categories[0].values[20] = 0.25;
        let power = Power { category: 0, slot: super::POPULATION_SLOT };
        let given = |world: &mut crate::world::World<'_>, player: u8| {
            world.population_bonus = [0; crate::world::PLAYER_COUNT_MAX];
            world.apply_civilization(player, core::iter::once(power), &categories);
            world.population_bonus[usize::from(player)]
        };
        assert_eq!(given(&mut world, 2), 13, "a person's own cap");
        assert_eq!(given(&mut world, 1), 0, "no target yet");
        world.set_population_target(1, Some(16));
        assert_eq!(given(&mut world, 1), 4, "a quarter of the target");
        world.ai_toggles[1] |= crate::world::AI_IGNORE;
        assert_eq!(given(&mut world, 1), 13, "its own cap");
    }

    /// Slot 2 worth 0.25 on a class of 100 hit points: the maximum becomes 125 and each living
    /// unit of player 1 takes the factor (100 × 0.25 + 100) / 100 = 1.25 rounded to even
    /// (00638cbf), not held to the maximum: 33 becomes 41 (41.25, where the old share rounded
    /// up to 42), 2 stays 2 (2.5 to even) and 6 becomes 8 (7.5). Another player's unit and a
    /// foundation waiting at 1 hit point keep theirs.
    #[test]
    fn hit_point_powers_scale_units_as_the_upgrader() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.classes[1].hit_points = 100;
        let mut set = [0u64; crate::effects::SET_WORDS];
        set[0] = 1 << 1;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS], set];
        let mut world = fixture.world(9);
        let units = [33, 2, 6].map(|hp| world.spawn(1, 1, 5.5, 5.5, Some(hp)).unwrap());
        let other = world.spawn(2, 1, 7.5, 7.5, Some(33)).unwrap();
        let mut categories = [super::Category { unit_set: 1, ..super::Category::default() }];
        categories[0].values[1] = 0.25;
        let power = Power { category: 0, slot: 2 };
        assert_eq!(world.apply_civilization(1, core::iter::once(power), &categories), 1);
        assert_eq!(world.kind(1, 1).hit_points, 125, "the maximum raised");
        let health = |id| world.units().iter().find(|u| u.id == id).unwrap().hit_points;
        assert_eq!(units.map(health), [41, 2, 8]);
        assert_eq!(health(other), 33, "another player's unit untouched");
        assert_eq!(super::upgraded_hit_points(40, f32::INFINITY), 1, "the indefinite integer");
        assert_eq!(super::hit_point_factor(100, 100, 0.25), 1.25);
    }

    /// The bonus conversions follow `FUN_00669b64`: a whole stat's step is `_ftol` of the
    /// unrounded `base × v + 0.5` (5 × 0.7f + 0.5 is 3.99999994, so 3, where the float sum
    /// rounded to 4 first; 10 × 0.5 gives 5 either way); a float stat keeps its unrounded step
    /// (7 × 0.25 adds 1.75, not 2); hit points round the stored sum to even (100 + 2.5 is 102).
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the old rule, for comparison")]
    fn bonuses_convert_as_the_original() {
        let half_up = |base: f32, value: f32| (base * value + 0.5) as i64;
        assert_eq!(super::share(5.0, 0.7), 3.0, "the stack's sum truncated");
        assert_eq!(half_up(5.0, 0.7), 4, "the float sum rounded first");
        assert_eq!(super::share(10.0, 0.5), 5.0);
        assert_eq!(half_up(10.0, 0.5), 5, "agreeing");
        assert_eq!(super::grown(7.0, 7.0, 0.25, Some(1.0)), 8.75, "no whole-number step");
        assert_eq!(super::grown(7.0, 2.0, 0.25, Some(1.0)), 8.0, "at least one");
        assert_eq!(super::grown_hit_points(100, 5, 0.5), 102, "102.5 to even");
        assert_eq!(super::grown_hit_points(100, 10, 0.5), 105, "a whole step");
        assert_eq!(100 + half_up(5.0, 0.5), 103, "the old step rounded up");
    }
}
