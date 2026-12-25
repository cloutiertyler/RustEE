//! Damage, as the original computes a hit (`EEUnitClass_cpp_0061de61`; `notes/combat.md`).
//!
//! `m = family[target family][attacker ammo type] × to_hit[target combat type][attacker combat
//! type]`; nothing happens when the attack or `m` is not positive. Otherwise
//! `raw = m × attack − armor[attacker combat type]`, the elevation factor moves it by at least
//! one point, it is rounded ties-to-even with a minimum of 1, and a hit on a friendly unit does
//! nothing unless ordered, then a tenth, rounded up. There is no randomness.
//!
//! The original keeps `m` in an 80-bit register; here every step is `f32`, so peers agree
//! with each other, if not always to the last bit with the original.

use crate::classes::{COMBAT_TYPE_COUNT, Class};
use crate::scalar::{X87, ceiling, round_ties_even};
use db::generated::{dbfamily, dbweapontohit, dbworld};

/// Columns of the family table: the ammo types an attack can carry.
pub const AMMO_TYPE_COUNT: usize = 68;
/// Rows of the family table; the loader accepts at most 57, the data has 55.
pub const FAMILY_COUNT_MAX: usize = 57;
/// The map's height scale, 1/√6, which the elevation thresholds are multiples of.
pub const HEIGHT_SCALE: f32 = 0.408_248_28;
/// `dbworld` rows holding the elevation rule's constants.
const WORLD_HIGH_GROUND_HEIGHT: u32 = 53;
const WORLD_LOW_GROUND_HEIGHT: u32 = 54;
const WORLD_HIGH_GROUND_FACTOR: u32 = 55;
const WORLD_LOW_GROUND_FACTOR: u32 = 56;
/// `dbworld` row 80: what a wonder's price grows by for each epoch the player stands past the
/// wonder's own (`EETechTreeNode::GetCost` 005be8b4; 0.1 in the user's install).
const WORLD_WONDER_EPOCH_FACTOR: u32 = 80;
/// `dbworld` row 74: how far a Lighthouse (wonder power 3) sees water, in tiles (the slot 15
/// and 26 calls of `FUN_005129ce` and `FUN_00511b5b`; 70.0 in the user's install).
const WORLD_LIGHTHOUSE_SIGHT: u32 = 74;
/// `dbworld` row 78: how far a flier may stand from its tile's centre off the map before it
/// heads back (`DAT_00917bb8 + 0x888`, LocationWayOffMap and `FUN_006220e8`).
const WORLD_WAY_OFF_MAP: u32 = 78;
/// `dbworld` row 79: the squared distance between two units' centres above which the larger may
/// trample the smaller (`DAT_00917bb8 + 0x8a4`, copied to `DAT_008abc70` at 0054809a; 0.4 in the
/// user's install).
const WORLD_TRAMPLE_SQUARED: u32 = 79;
/// `dbworld` rows the wonders' powers read (`ArrayElementAt_Stride28_0048e829` gives a row's
/// address): row 35's float, a spreading conversion's reach in tiles (`ConvertTarget` 006000c6,
/// `FUN_0048e829(0x23)`); row 50's float, the hit points power's share of the base (005564fb);
/// and the healing power's row 37 integer (its points), row 51 float (its factor) and row 52
/// integer (its epochs), read at 0055cab2..0055cb49 (`crate::wonders`).
const WORLD_SPREAD_RADIUS: u32 = 35;
const WORLD_HIT_POINT_SHARE: u32 = 50;
const WORLD_HEALING_POINTS: u32 = 37;
const WORLD_HEALING_FACTOR: u32 = 51;
const WORLD_HEALING_EPOCHS: u32 = 52;
/// `dbworld` row 22's integer: the gatherers a computer player sends to one site (read through
/// `FUN_0048e829(0x16)` by `AssignGatherers` 0048a554 and the food search 0048bba8; 6 in the
/// user's install).
const WORLD_GATHERERS_PER_SITE: u32 = 22;
/// A hit on a friendly unit, when ordered, does this fraction (`DAT_00832090`).
const FRIENDLY_FRACTION: f32 = 0.1;

/// The difficulty handicap on the family multiplier, by who attacks whom (`FUN_004d5f2c`):
/// human against computer or the reverse, at easy or hard; otherwise none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handicap {
    None,
    /// × 0.714
    Weaker,
    /// × 1.4
    Stronger,
}

/// How the attacker stands toward the target's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stance {
    Enemy,
    /// Its own or an ally's unit, attacked without an explicit order: no damage.
    Friendly,
    /// Its own or an ally's unit, explicitly ordered: a tenth of the damage, rounded up.
    FriendlyOrdered,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tables {
    /// `[target combat type][attacker combat type]`, as fractions.
    weapon_to_hit: [[f32; COMBAT_TYPE_COUNT]; COMBAT_TYPE_COUNT],
    /// `[target family][attacker ammo type]`, as fractions.
    family: [[f32; AMMO_TYPE_COUNT]; FAMILY_COUNT_MAX],
    families: u32,
    high_ground_height: f32,
    low_ground_height: f32,
    high_ground_factor: f32,
    low_ground_factor: f32,
    /// A wonder's price grows by this share of itself per epoch past its own (`dbworld` 80).
    pub(crate) wonder_epoch_factor: f32,
    /// How far a Lighthouse sees water, in tiles (`dbworld` 74).
    pub(crate) lighthouse_sight: f32,
    /// How far a flier off the map may stand from its tile's centre (`dbworld` 78).
    pub(crate) way_off_map: f32,
    /// The squared distance above which a unit may trample another (`dbworld` 79).
    pub(crate) trample_squared: f32,
    /// The wonders' powers: a spreading conversion's reach (`dbworld` 35), the hit points
    /// share (50), and the healing's points (37), factor (51) and epochs (52).
    pub spread_radius: f32,
    pub hit_point_share: f32,
    pub healing_points: i32,
    pub healing_factor: f32,
    pub healing_epochs: i32,
    /// The gatherers a computer player sends to one site (`dbworld` 22).
    pub gatherers_per_site: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    Table(db::Error),
    /// The tables don't have the shape the rules need.
    Shape,
}

impl Tables {
    /// Reads the weapon-to-hit, family and world tables (whole files).
    pub fn load(weapon_to_hit: &[u8], family: &[u8], world: &[u8]) -> Result<Tables, TableError> {
        let mut tables = Tables {
            weapon_to_hit: [[0.0; COMBAT_TYPE_COUNT]; COMBAT_TYPE_COUNT],
            family: [[0.0; AMMO_TYPE_COUNT]; FAMILY_COUNT_MAX],
            families: 0,
            high_ground_height: 0.0,
            low_ground_height: 0.0,
            high_ground_factor: 1.0,
            low_ground_factor: 1.0,
            wonder_epoch_factor: 0.0,
            lighthouse_sight: 0.0,
            way_off_map: 0.0,
            trample_squared: 0.0,
            spread_radius: 0.0,
            hit_point_share: 0.0,
            healing_points: 0,
            healing_factor: 0.0,
            healing_epochs: 1,
            gatherers_per_site: 0,
        };
        let table = db::Table::parse(weapon_to_hit, dbweapontohit::RECORD_BYTES)
            .map_err(TableError::Table)?;
        if crate::map::index(table.count()) != COMBAT_TYPE_COUNT {
            return Err(TableError::Shape);
        }
        assert_eq!(crate::map::index(table.count()), COMBAT_TYPE_COUNT);
        for row in 0..table.count() {
            let record =
                dbweapontohit::Row::new(table.record(row).expect("in range")).expect("sized");
            let percents = [
                record.to_hit_percent_from_shock(),
                record.to_hit_percent_from_arrow(),
                record.to_hit_percent_from_pierce(),
                record.to_hit_percent_from_gun(),
                record.to_hit_percent_from_laser(),
                record.to_hit_percent_from_missile(),
            ];
            tables.weapon_to_hit[crate::map::index(row)] = percents.map(fraction);
        }
        tables.load_families(family)?;
        tables.load_elevation(world)?;
        assert!(tables.families > 0);
        assert!(tables.weapon_to_hit.iter().flatten().all(|w| w.is_finite()));
        Ok(tables)
    }

    /// Tables where every weapon hits every target at full strength on level terms: for tests
    /// and the simulator, which have no game data.
    pub fn even() -> Tables {
        let tables = Tables {
            weapon_to_hit: [[1.0; COMBAT_TYPE_COUNT]; COMBAT_TYPE_COUNT],
            family: [[1.0; AMMO_TYPE_COUNT]; FAMILY_COUNT_MAX],
            families: u32::try_from(FAMILY_COUNT_MAX).expect("small"),
            high_ground_height: 2.0 * HEIGHT_SCALE,
            low_ground_height: HEIGHT_SCALE,
            high_ground_factor: 1.5,
            low_ground_factor: 0.8,
            wonder_epoch_factor: 0.1,
            lighthouse_sight: 70.0,
            way_off_map: 7.0,
            trample_squared: 0.4,
            spread_radius: 0.78,
            hit_point_share: 2.0,
            healing_points: 9,
            healing_factor: 0.5,
            healing_epochs: 1,
            gatherers_per_site: 6,
        };
        assert!(tables.families > 0);
        assert!(tables.wonder_epoch_factor > 0.0, "the shipped growth");
        tables
    }

    fn load_families(&mut self, family: &[u8]) -> Result<(), TableError> {
        let table = db::Table::parse(family, dbfamily::RECORD_BYTES).map_err(TableError::Table)?;
        if crate::map::index(table.count()) > FAMILY_COUNT_MAX {
            return Err(TableError::Shape);
        }
        for row in 0..table.count() {
            let bytes = table.record(row).expect("in range");
            // The 68 percents sit back to back from 0x6c, as the loader reads them.
            for column in 0..AMMO_TYPE_COUNT {
                let offset = 0x6c + 4 * u32::try_from(column).expect("small");
                let percent = bytes.i32_at(offset).ok_or(TableError::Shape)?;
                self.family[crate::map::index(row)][column] = fraction(percent);
            }
        }
        self.families = table.count();
        assert!(self.family.iter().flatten().all(|f| f.is_finite()));
        assert!(crate::map::index(self.families) <= FAMILY_COUNT_MAX);
        Ok(())
    }

    fn load_elevation(&mut self, world: &[u8]) -> Result<(), TableError> {
        let table = db::Table::parse(world, dbworld::RECORD_BYTES).map_err(TableError::Table)?;
        let value = |row: u32| -> Result<f32, TableError> {
            let record = table.record(row).ok_or(TableError::Shape)?;
            let value = dbworld::Row::new(record).expect("sized").float_value();
            if value.is_finite() && value >= 0.0 { Ok(value) } else { Err(TableError::Shape) }
        };
        self.high_ground_height = value(WORLD_HIGH_GROUND_HEIGHT)? * HEIGHT_SCALE;
        self.low_ground_height = value(WORLD_LOW_GROUND_HEIGHT)? * HEIGHT_SCALE;
        self.high_ground_factor = value(WORLD_HIGH_GROUND_FACTOR)?;
        self.low_ground_factor = value(WORLD_LOW_GROUND_FACTOR)?;
        self.wonder_epoch_factor = value(WORLD_WONDER_EPOCH_FACTOR)?;
        self.lighthouse_sight = value(WORLD_LIGHTHOUSE_SIGHT)?;
        self.way_off_map = value(WORLD_WAY_OFF_MAP)?;
        self.trample_squared = value(WORLD_TRAMPLE_SQUARED)?;
        self.load_wonder_rows(&table)?;
        assert!(self.high_ground_height.is_finite() && self.low_ground_height.is_finite());
        assert!(self.high_ground_factor >= 0.0 && self.low_ground_factor >= 0.0);
        assert!(self.wonder_epoch_factor >= 0.0, "a wonder never grows cheaper");
        assert!(self.lighthouse_sight >= 0.0, "a reach");
        assert!(self.way_off_map >= 0.0, "a distance");
        assert!(self.trample_squared >= 0.0, "a squared distance");
        Ok(())
    }

    /// The wonders' rows of `dbworld` (`FUN_0048e829`). A negative float or count, or no epochs
    /// to divide by, is refused: the healing divides the epoch by row 52.
    fn load_wonder_rows(&mut self, table: &db::Table<'_>) -> Result<(), TableError> {
        let row = |at: u32| -> Result<dbworld::Row<'_>, TableError> {
            let record = table.record(at).ok_or(TableError::Shape)?;
            Ok(dbworld::Row::new(record).expect("sized"))
        };
        let float = |at: u32| -> Result<f32, TableError> {
            let value = row(at)?.float_value();
            if value.is_finite() && value >= 0.0 { Ok(value) } else { Err(TableError::Shape) }
        };
        self.spread_radius = float(WORLD_SPREAD_RADIUS)?;
        self.hit_point_share = float(WORLD_HIT_POINT_SHARE)?;
        self.healing_factor = float(WORLD_HEALING_FACTOR)?;
        self.healing_points = row(WORLD_HEALING_POINTS)?.integer_value();
        self.healing_epochs = row(WORLD_HEALING_EPOCHS)?.integer_value();
        if self.healing_points < 0 || self.healing_epochs < 1 {
            return Err(TableError::Shape);
        }
        let gatherers = row(WORLD_GATHERERS_PER_SITE)?.integer_value();
        self.gatherers_per_site = u32::try_from(gatherers).map_err(|_| TableError::Shape)?;
        assert!(self.spread_radius >= 0.0 && self.hit_point_share >= 0.0, "a reach and a share");
        assert!(self.healing_epochs >= 1, "a divisor");
        Ok(())
    }

    /// The elevation factor for an attacker `height_difference` above its target
    /// (`EEUnitClass_cpp_0061e500`). It applies only to land attackers hitting ground targets;
    /// callers pass `ground` accordingly. The difference stays on the stack and is compared
    /// unrounded (0061e5b7..0061e5fa): one a hair under a threshold does not round onto it.
    pub fn elevation(&self, height_difference: X87, ground: bool, bonus: f32) -> f32 {
        assert!(bonus.is_finite(), "a bonus");
        assert!(height_difference.double().is_finite());
        let factor = if !ground {
            1.0
        } else if height_difference >= self.high_ground_height {
            // `dbworld` row 55 plus the attacker's owner's bonus (`player+0xa3c`).
            (self.high_ground_factor + bonus).max(0.0)
        } else if height_difference <= -self.low_ground_height {
            self.low_ground_factor
        } else {
            1.0
        };
        assert!(factor.is_finite() && factor >= 0.0);
        factor
    }

    /// The damage of one hit by `attacker` on `target`.
    pub fn damage(
        &self,
        attacker: &Class,
        target: &Class,
        elevation: f32,
        handicap: Handicap,
        stance: Stance,
    ) -> u32 {
        assert!(attacker.present && target.present);
        assert!(elevation.is_finite() && elevation >= 0.0);
        let Some(shifted) = self.unrounded(attacker, target, elevation, handicap) else {
            return 0;
        };
        let hit = u32::try_from(round_ties_even(shifted).max(1)).expect("at least 1");
        assert!(hit >= 1, "a hit that lands does at least one point");
        let dealt = match stance {
            Stance::Enemy => hit,
            Stance::Friendly => 0,
            Stance::FriendlyOrdered => friendly(hit),
        };
        assert!(dealt <= hit);
        dealt
    }

    /// The splash damage `attacker` does to a unit of its own player, `share` of the hit
    /// before rounding (`friendly_splash_factor`), at least 1 (`EEUnitClass_cpp_0061dae6`).
    pub fn own_splash(&self, attacker: &Class, target: &Class, elevation: f32, share: f32) -> u32 {
        assert!(attacker.present && target.present);
        assert!(share > 0.0 && share.is_finite(), "only a positive share reaches its own");
        let Some(shifted) = self.unrounded(attacker, target, elevation, Handicap::None) else {
            return 0;
        };
        let rounded = round_ties_even(share * shifted).clamp(1, 1_000_000);
        let hit = u32::try_from(rounded).expect("clamped to a positive range");
        assert!(hit >= 1, "a splash that lands does at least one point");
        hit
    }

    /// `m × attack − armor` moved by the elevation factor (`notes/combat.md` 1.4, steps 4 to
    /// 6), before rounding; `None` when the hit does nothing at all.
    fn unrounded(
        &self,
        attacker: &Class,
        target: &Class,
        elevation: f32,
        handicap: Handicap,
    ) -> Option<f32> {
        assert!(elevation.is_finite() && elevation >= 0.0);
        let (Some(weapon), Some(defense)) = (attacker.combat_type, target.combat_type) else {
            return None;
        };
        let family = self.family_fraction(target.family, attacker.ammo_type, handicap);
        let to_hit = self.weapon_to_hit[usize::from(defense)][usize::from(weapon)];
        let armor = target.armor[usize::from(weapon)];
        let raw = raw_hit(family, to_hit, attacker.attack, armor)?;
        let shifted = if elevation > 1.0 {
            max(raw + 1.0, elevation * raw)
        } else if elevation < 1.0 {
            min(raw - 1.0, elevation * raw)
        } else {
            raw
        };
        assert!(shifted.is_finite(), "finite tables and stats give a finite hit");
        assert!(elevation <= 1.0 || shifted >= raw, "high ground never weakens a hit");
        assert!(elevation >= 1.0 || shifted <= raw, "low ground never strengthens one");
        Some(shifted)
    }

    /// Whether `attacker`'s weight hurts `target` as it rolls over it (00549802 to 0054989c): the
    /// family factor times the to-hit, stored, and, when that is positive, the attack less the
    /// armour rounded to an integer, stored; their product must pass 1. It is only asked: the
    /// damage a trampled unit takes is 1.
    pub(crate) fn tramples(&self, attacker: &Class, target: &Class, handicap: Handicap) -> bool {
        assert!(attacker.present && target.present, "classes in use");
        let (Some(weapon), Some(defense)) = (attacker.combat_type, target.combat_type) else {
            return false;
        };
        let family = self.family_fraction(target.family, attacker.ammo_type, handicap);
        let to_hit = self.weapon_to_hit[usize::from(defense)][usize::from(weapon)];
        let factor = (X87::load(family) * to_hit).store();
        assert!(factor.is_finite(), "finite tables");
        if factor <= 0.0 {
            return false;
        }
        let armor = round_ties_even(target.armor[usize::from(weapon)]);
        let left = (X87::load(attacker.attack) - armor as f32).store();
        X87::load(factor) * left > 1.0
    }

    pub(crate) fn family_fraction(&self, family: i32, ammo_type: i32, handicap: Handicap) -> f32 {
        let row = usize::try_from(family).ok().filter(|r| *r < crate::map::index(self.families));
        let column = usize::try_from(ammo_type).ok().filter(|c| *c < AMMO_TYPE_COUNT);
        let Some((row, column)) = row.zip(column) else { return 0.0 };
        assert!(row < FAMILY_COUNT_MAX && column < AMMO_TYPE_COUNT);
        let base = self.family[row][column];
        let scaled = match handicap {
            Handicap::None => base,
            Handicap::Weaker => base * 0.714,
            Handicap::Stronger => base * 1.4,
        };
        assert!(scaled.is_finite());
        scaled
    }
}

/// Unit classes (`class+0x4b4`) that stand on the ground for the elevation rule: buildings,
/// land units, citizens, land priests, transports, heroes, mines, gates and fortresses
/// (`EEUnitClass_cpp_0061e500`).
const GROUND_KINDS: [i32; 11] = [2, 5, 6, 13, 15, 16, 19, 23, 24, 25, 29];
/// The attackers it applies to: land units and land citizens. A projectile, bomb, missile or
/// torpedo answers with its launcher's class, which the port always passes.
const HIGH_GROUND_KINDS: [i32; 2] = [5, 6];

/// Whether the elevation rule applies to an attacker of unit class `attacker` hitting a target
/// of unit class `target` (`EEUnitClass_cpp_0061e500`, `notes/combat.md` 1.5).
pub fn elevation_applies(attacker: i32, target: i32) -> bool {
    let applies = HIGH_GROUND_KINDS.contains(&attacker) && GROUND_KINDS.contains(&target);
    assert!(!applies || attacker == 5 || attacker == 6, "only land units and citizens");
    assert!(!applies || target >= 2, "never an ambient object or a resource");
    applies
}

/// An integer percent as a fraction, as the loaders compute it (`percent × 0.01f`).
fn fraction(percent: i32) -> f32 {
    let value = percent as f32 * 0.01;
    assert!(value.is_finite());
    value
}

fn max(a: f32, b: f32) -> f32 {
    assert!(!a.is_nan() && !b.is_nan());
    let larger = if a >= b { a } else { b };
    assert!(larger >= a && larger >= b);
    larger
}

fn min(a: f32, b: f32) -> f32 {
    assert!(!a.is_nan() && !b.is_nan());
    if a <= b { a } else { b }
}

/// What a friend takes of a `hit` from an attacker in a herd (0061e074): a tenth, stored, rounded
/// up.
#[allow(clippy::cast_precision_loss, reason = "a hit far under 2^24")]
pub(crate) fn friendly(hit: u32) -> u32 {
    let dealt = u32::try_from(ceiling(hit as f32 * FRIENDLY_FRACTION)).expect("non-negative");
    assert!(dealt <= hit, "a share");
    assert!(dealt > 0 || hit == 0, "at least a point");
    dealt
}

/// `F·W·A − R` for family factor `F`, to-hit `W`, attack `A` and armour `R`, as the original
/// computes it on the stack with one store (0061df99 to 0061dfd0): the family factor is
/// returned in `ST0`, the to-hit multiplies it from memory, the product is compared with 0,
/// multiplied by the attack, the armour subtracted, and only then stored. `None` when the
/// attack or the product is not positive.
fn raw_hit(family: f32, to_hit: f32, attack: f32, armor: f32) -> Option<f32> {
    assert!(family.is_finite() && to_hit.is_finite(), "finite tables");
    assert!(attack.is_finite() && armor.is_finite(), "finite stats");
    let multiplier = X87::load(family) * to_hit;
    if attack <= 0.0 || multiplier <= 0.0 {
        return None;
    }
    Some((multiplier * attack - armor).store())
}

#[cfg(test)]
mod tests {
    use super::{HEIGHT_SCALE, Tables, X87, elevation_applies, raw_hit};

    /// The height difference is compared unrounded (`ElevationFactor_0061e500`): a shooter whose
    /// height over its target is under two levels by less than `f32` can hold has no advantage,
    /// though the difference rounded to `f32` is exactly two levels.
    #[test]
    fn a_hair_under_the_high_ground_is_not_the_high_ground() {
        let tables = Tables::even();
        let (high, low) = (2.0 * HEIGHT_SCALE, f32::from_bits(0x3100_0000));
        assert_eq!(high - low, high, "the f32 difference rounds onto the threshold");
        assert_eq!(tables.elevation(X87::load(high) - low, true, 0.0), 1.0, "a hair under");
        assert_eq!(tables.elevation(X87::load(high), true, 0.0), 1.5, "on it");
        let below = X87::load(low) - HEIGHT_SCALE;
        assert_eq!(tables.elevation(below, true, 0.0), 1.0, "a hair above the low ground");
        assert_eq!(tables.elevation(X87::load(-HEIGHT_SCALE), true, 0.0), 0.8, "on the low");
    }

    /// The hit is rounded once, at the store: over a sweep of factors and stats, it always
    /// equals the double computation stored, and for some it differs from three `f32`
    /// roundings, enough to move a hit across a half and change the hit points taken.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn a_hit_rounds_once() {
        let (mut differing, mut crossing) = (0, 0);
        for f in 1..40 {
            for w in 1..30 {
                for a in 1..40u16 {
                    let (family, to_hit) = (f as f32 * 0.07, w as f32 * 0.13);
                    let (attack, armor) = (f32::from(a) * 1.5, 0.7f32);
                    let Some(hit) = raw_hit(family, to_hit, attack, armor) else { continue };
                    let double = f64::from(family) * f64::from(to_hit) * f64::from(attack);
                    assert_eq!(hit, (double - f64::from(armor)) as f32);
                    let single = family * to_hit * attack - armor;
                    differing += u32::from(single != hit);
                    let round = crate::scalar::round_ties_even;
                    crossing += u32::from(round(single) != round(hit));
                }
            }
        }
        assert!(differing > 100, "the stack order shows: {differing}");
        assert!(crossing > 0, "and moves a hit point");
        assert_eq!(raw_hit(1.0, 0.0, 5.0, 0.0), None, "no to-hit, no hit");
    }

    /// The elevation rule's kinds: a land unit or citizen on a ground target only, so an
    /// archer on a hill gains on a soldier or a building but not on a ship or an airplane, and
    /// a ship or a hero on a hill gains nothing.
    #[test]
    fn elevation_applies_to_land_on_ground() {
        assert!(elevation_applies(5, 5), "land on land");
        assert!(elevation_applies(6, 2), "a citizen on a building");
        assert!(elevation_applies(5, 29), "land on a fortress");
        assert!(!elevation_applies(5, 4), "not on a ship");
        assert!(!elevation_applies(5, 3), "not on an airplane");
        assert!(!elevation_applies(4, 5), "not from a ship");
        assert!(!elevation_applies(23, 5), "not from a hero");
        let tables = Tables::even();
        let ground = elevation_applies(5, 5);
        assert_eq!(tables.elevation(X87::load(2.0 * HEIGHT_SCALE), ground, 0.0), 1.5, "uphill");
        assert_eq!(
            tables.elevation(X87::load(2.0 * HEIGHT_SCALE), elevation_applies(4, 5), 0.0),
            1.0
        );
    }
}
