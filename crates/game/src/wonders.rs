//! The wonders' powers (`notes/players.md` 4.1): what holding a wonder gives its player.
//!
//! A wonder's class names a power (`dbobjects+0x34c`, `class+0x5b4`) and, for two of them, a
//! unit set (`+0x350`, `class+0x5b8`). `EEPlayer::RegisterGainedUnit` (0055542d) counts the
//! wonders a player gains by class (`player+0x7fc`, a map from class to count), and the first of
//! a class grants its power (`FUN_005564fb`); `UnregisterLostUnit` (00559fb9) counts them down,
//! and the last one lost takes the power back (`FUN_005598d5`). The powers:
//!
//! 1. Conversions spread (`player+0xb3d`): a priest's conversion converts every eligible unit
//!    the priest's player sees near the target (`ConvertTarget` 006000c6, [`World::spread`]).
//! 2. Hit points: every class of the set gains `(factor + 1) × dbworld row 50` of its base hit
//!    points (`ApplyCivilizationHitPoints_00638c1b`), the player's units rescaled; the loss
//!    takes the same away.
//! 3. Sight: the wonder stamps sight over `dbworld` row 74 (`crate::sight`).
//! 4. Population: the team population bonus, withdrawn (`FUN_00530d4b`) and applied again
//!    (`ApplyTeamPopulationBonus` 0052d3fe) around the list's change (`crate::team_bonus`).
//! 5. Shared sight: every player its owner is at war with lends it its buildings' footprints
//!    (`AddSightSharer` 005545e3, [`World::lent_sight`]).
//! 6. Healing (`player+0xb42`, the set at `+0x9c8`, the countdown `+0xa40`): every 10 s
//!    (`DAT_0082d128`) the player's units of the set heal (`EEPlayer::UpdateUpkeep` 0055c802).
//!
//! The port grants a power as the wonder is listed (`World::register_wonder`, as its owner gains
//! it and `RegisterGainedUnit` stamps it, or a file's load, `World::register_loaded_wonders`)
//! and takes it back as the wonder dies; the count by class is derived from the listed wonders
//! rather than kept.

use crate::world::{PLAYER_COUNT_MAX, World};

/// The powers the port runs, by `class+0x5b4`.
pub const SPREAD: u8 = 1;
pub const HIT_POINTS: u8 = 2;
pub const SIGHT: u8 = 3;
pub const POPULATION: u8 = 4;
pub const SHARED_SIGHT: u8 = 5;
pub const HEALING: u8 = 6;
/// The healing power's period in milliseconds (`DAT_0082d128`, 10000.0).
pub const HEALING_MILLISECONDS: u32 = 10_000;
// The power's constants are `dbworld` rows (`crate::combat::Tables`): a spreading
// conversion's reach (row 35, 0.78 in the user's data), the hit points share (row 50, 2.0) and
// the healing's points, factor and epochs (rows 37, 51 and 52: 9, 0.5 and 1). In the user's data
// the Tower of Babylon spreads conversions, the Ishtar Gates raise set 101's hit points, the
// Temple of Zeus heals set 54, the Coliseum gives population, the two Lighthouses sight and the
// Library of Alexandria and the radar wonder shared sight.

const _: () = assert!(HEALING_MILLISECONDS % crate::time::TICK_MILLISECONDS == 0);

/// A player's powers from its wonders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Powers {
    /// Conversions spread (`player+0xb3d`).
    pub spread: bool,
    /// The healing power's unit set (`+0x9c8`), 0 when it is not held (`+0xb42` clear).
    pub heal_set: i32,
    /// The milliseconds left before the next healing (`+0xa40`).
    pub heal_milliseconds: u32,
    /// How many entries of powers 3, 4 and 5 the power list (`+0x8ec`) holds: one per wonder
    /// class held, so two classes of one power make two entries.
    pub listed: [u8; 3],
}

/// The bytes of [`Powers::bytes`].
pub const POWERS_BYTES: usize = 12;

impl Powers {
    /// The state as bytes, for the save and the checksum.
    pub fn bytes(&self) -> [u8; POWERS_BYTES] {
        let mut out = [0u8; POWERS_BYTES];
        out[0] = u8::from(self.spread);
        out[1..5].copy_from_slice(&self.heal_set.to_le_bytes());
        out[5..9].copy_from_slice(&self.heal_milliseconds.to_le_bytes());
        out[9..].copy_from_slice(&self.listed);
        assert!(self.heal_milliseconds <= HEALING_MILLISECONDS, "within a period");
        assert!(out[0] <= 1, "a flag");
        out
    }

    /// The state from [`Powers::bytes`]; `None` for bytes no state gives.
    pub fn from_bytes(bytes: [u8; POWERS_BYTES]) -> Option<Powers> {
        let spread = match bytes[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let heal_set = i32::from_le_bytes(bytes[1..5].try_into().expect("four"));
        let heal_milliseconds = u32::from_le_bytes(bytes[5..9].try_into().expect("four"));
        let listed: [u8; 3] = bytes[9..].try_into().expect("three");
        if heal_milliseconds > HEALING_MILLISECONDS || heal_set < 0 {
            return None;
        }
        let powers = Powers { spread, heal_set, heal_milliseconds, listed };
        assert_eq!(powers.bytes(), bytes, "a round trip");
        Some(powers)
    }
}

impl World<'_> {
    /// The stamped wonders of `class` that `owner` holds, `RegisterGainedUnit`'s count.
    fn wonders_held_of(&self, owner: u8, class: u16) -> u32 {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let held = self.units[..crate::map::index(self.unit_count)]
            .iter()
            .filter(|u| u.alive && u.owner == owner && u.class == class && u.wonder_listed)
            .count();
        assert!(held <= crate::map::index(self.unit_count), "units of the table");
        u32::try_from(held).expect("bounded by the table")
    }

    /// Wonder `index` has just been stamped (`RegisterGainedUnit` 0055542d): the first of its
    /// class its owner holds grants the class's power (`FUN_005564fb`).
    pub(crate) fn wonder_gained(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.wonder_listed, "a listed wonder");
        if self.wonders_held_of(unit.owner, unit.class) == 1 {
            self.wonder_power(unit.owner, unit.class, true);
        }
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// Wonder `index`, stamped, is lost (`UnregisterLostUnit` 00559fb9), its stamp already
    /// cleared: the last of its class takes the power back (`FUN_005598d5`).
    pub(crate) fn wonder_lost(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.wonder_listed, "unlisted first");
        if self.wonders_held_of(unit.owner, unit.class) == 0 {
            self.wonder_power(unit.owner, unit.class, false);
        }
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// Before unit `index`, given by `previous` to its owner now, is gained by that owner
    /// (`ChangeUnitOwner_00638670` builds and gains the new unit, then kills the old one): a
    /// listed wonder's stamp is cleared, so that the gain registers the new unit
    /// ([`World::register_wonder`]). One given to the player who holds it keeps its stamp until
    /// [`World::wonder_changed_hands`]. Returns whether it was listed.
    pub(crate) fn unlist_handed_wonder(&mut self, index: u32, previous: u8) -> bool {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.alive, "the new unit lives");
        assert!(usize::from(previous) < PLAYER_COUNT_MAX, "a player slot");
        let listed = unit.wonder_listed;
        if listed && unit.owner != previous {
            (unit.wonder_since, unit.wonder_listed) = (0, false);
        }
        listed
    }

    /// The old unit of wonder `index`, which `previous` held, dies after its new owner gained
    /// the new one: `previous` unregisters it (`EEPlayer::OnUnitKilled` 0055c397 ->
    /// `UnregisterLostUnit` 00559fb9: statistic 16 lowered, the last of its class taking the
    /// power back).
    ///
    /// A trigger may give a unit to the player who holds it already: neither the effect
    /// (`FUN_005acc11`) nor `ChangeUnitOwner_00638670` compares the two. The new unit is then
    /// registered while the old one still counts, so statistic 16 rises and falls, the stamp is
    /// fresh, the others are told again, and the class's power, held throughout, stays.
    pub(crate) fn wonder_changed_hands(&mut self, index: u32, previous: u8) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.alive, "the new unit lives");
        if unit.owner == previous {
            let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
            self.units[crate::map::index(index)].wonder_since = now;
            self.raise_statistic(previous, crate::statistics::WONDERS, 1);
            if self.post_wonder_notice(unit.id) {
                let _ = self.answer_wonders();
            }
        }
        self.lower_statistic(previous, crate::statistics::WONDERS, 1);
        if self.wonders_held_of(previous, unit.class) == 0 {
            self.wonder_power(previous, unit.class, false);
        }
        let listed = self.units[crate::map::index(index)].wonder_listed;
        let gained = !unit.foundation && crate::units::is_building(self.class_of(&unit));
        assert!(listed || !gained, "registered by its owner as it was gained");
    }

    /// Grants (`FUN_005564fb`) or takes back (`FUN_005598d5`) the power of wonder class `class`
    /// for `owner`.
    fn wonder_power(&mut self, owner: u8, class: u16, granted: bool) {
        let kind = *self.class(class).expect("a wonder's class");
        let powers = &mut self.wonder_powers[usize::from(owner)];
        match kind.wonder_power {
            SPREAD => powers.spread = granted,
            HEALING if granted => {
                // `+0xb42` set, the countdown full, the set from `class+0x5b8`.
                powers.heal_set = kind.healable_set.max(0);
                powers.heal_milliseconds = HEALING_MILLISECONDS;
            }
            HEALING => powers.heal_set = 0,
            HIT_POINTS => self.raise_hit_points(owner, kind.healable_set, granted),
            SIGHT => {
                let listed = &mut powers.listed[0];
                *listed = if granted { listed.saturating_add(1) } else { listed.saturating_sub(1) };
            }
            POPULATION => {
                // `FUN_00530d4b` withdraws the team bonus, the list changes, and
                // `ApplyTeamPopulationBonus_0052d3fe` applies it again (`crate::team_bonus`).
                self.withdraw_team_bonus(self.population_holders());
                let listed = &mut self.wonder_powers[usize::from(owner)].listed[1];
                *listed = if granted { listed.saturating_add(1) } else { listed.saturating_sub(1) };
                self.apply_team_bonus(self.population_holders());
            }
            SHARED_SIGHT => self.lend_sight(owner, granted),
            _ => {}
        }
        assert!(kind.wonder_power <= 6, "a power the data names");
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// The players whose power list holds power 4, a bit each.
    pub(crate) fn population_holders(&self) -> u32 {
        let mut holders = 0u32;
        for (player, powers) in (0u32..).zip(&self.wonder_powers) {
            if powers.listed[1] > 0 {
                holders |= 1 << player;
            }
        }
        assert!(holders >> PLAYER_COUNT_MAX == 0, "only slots hold powers");
        assert!(holders & 1 == 0 || self.wonder_powers[0].listed[1] > 0, "as listed");
        holders
    }

    /// Power 5 (`FUN_005564fb`, `FUN_005598d5`): every other present player `owner` is at
    /// war with (`owner+0x9e4 + 4·i` is 1) lends `owner` its buildings' footprints
    /// (`AddSightSharer` 005545e3 on that player with `owner`, which withdraws the player's
    /// buildings' sight, appends `owner` to its list `+0x824` and restores it); the loss
    /// erases one entry each (`RemoveSightSharer` 00559472). The port counts the entries
    /// ([`Powers::listed`]) and derives the lenders from the stances ([`World::lent_sight`]),
    /// withdrawing and restoring each lender's buildings around its own change, a lender at a
    /// time.
    fn lend_sight(&mut self, owner: u8, granted: bool) {
        let own = self.players[usize::from(owner)];
        let mut lenders = 0u32;
        for other in 1..PLAYER_COUNT_MAX {
            if other != usize::from(owner)
                && self.players[other].present
                && own.enemies >> other & 1 == 1
            {
                lenders |= 1 << other;
            }
        }
        let was = self.wonder_powers[usize::from(owner)].listed[2];
        let now = if granted { was.saturating_add(1) } else { was.saturating_sub(1) };
        // The one count stands for every lender's list, so each lender's buildings are
        // withdrawn with the count as it was and restored with the new.
        for lender in crate::sharing::each_player(lenders) {
            self.wonder_powers[usize::from(owner)].listed[2] = was;
            self.relending(lender, &mut |world| {
                world.wonder_powers[usize::from(owner)].listed[2] = now;
            });
        }
        self.wonder_powers[usize::from(owner)].listed[2] = now;
        assert!(now.abs_diff(was) <= 1, "one wonder's worth");
        assert!(!granted || now > 0, "granted, it is listed");
        assert_eq!(lenders & 1, 0, "the world's slot lends nothing");
        assert_eq!(lenders >> owner & 1, 0, "a player lends itself nothing");
    }

    /// The players that see `unit`'s footprint beside its owner and the owner's allies, with how
    /// many times (the owner's list `+0x824`, read by the sight stamp `FUN_005ea210` for a
    /// building, class slot 21): each player holding power 5 that is at war with the owner,
    /// once per entry. Empty for units that are not buildings and for the world's slot.
    pub(crate) fn lent_sight(&self, unit: &crate::units::Unit) -> [u8; PLAYER_COUNT_MAX] {
        let mut lent = [0u8; PLAYER_COUNT_MAX];
        let lender = usize::from(unit.owner);
        if lender == 0 || !crate::units::is_building(self.class_of(unit)) {
            return lent;
        }
        for (receiver, count) in lent.iter_mut().enumerate().skip(1) {
            let player = &self.players[receiver];
            if receiver != lender && player.present && player.enemies >> lender & 1 == 1 {
                *count = self.wonder_powers[receiver].listed[2];
            }
        }
        assert_eq!(lent[0], 0, "the world's slot sees nothing lent");
        assert_eq!(lent[lender], 0, "an owner is not lent its own sight");
        lent
    }

    /// Power 2: each of `owner`'s classes in `set` gains (or loses) `(f + 1) × row 50` of its
    /// base hit points (`ApplyCivilizationHitPoints_00638c1b`), `f` the game variant's factor
    /// for the class (`FUN_0040f834`; Tournament's −0.5, −0.7, −0.4, else 0): `fld f`, `fadd`
    /// 1.0 (`DAT_008254dc`), `fmul` row 50, stored as the float argument (00556772).
    fn raise_hit_points(&mut self, owner: u8, set: i32, granted: bool) {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        use crate::scalar::X87;
        let classes = u16::try_from(self.rules.classes.len()).expect("under CLASS_COUNT_MAX");
        for class in 0..classes {
            if self.rules.catalog.in_set(set, class) {
                let factor = self.variant_set_factor(class);
                let share = ((X87::load(factor) + 1.0) * self.rules.combat.hit_point_share).store();
                // The loss runs the same with the value negated (`FUN_005598d5`).
                let value = if granted { share } else { -share };
                self.apply_hit_points(owner, class, value, true);
            }
        }
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
    }

    /// `ApplyCivilizationHitPoints_00638c1b` for `owner`'s copy of `class`: with a base above
    /// 0, the maximum becomes `round(base × value + maximum)`, at least 1, and every living unit
    /// of the class (not a foundation not yet begun, unit slot 22) is scaled by the ratio
    /// `(base × value + maximum) / maximum` stored as a float, rounded, at least 1; both sums
    /// are stored as an `f32` before they are rounded (00638c84, 00638d10); no unit while
    /// a file loads (`DAT_00918e98`), when `units` is false.
    pub(crate) fn apply_hit_points(&mut self, owner: u8, class: u16, value: f32, units: bool) {
        use crate::scalar::X87;
        let base = self.rules.classes[usize::from(class)].hit_points;
        let current = self.kind(owner, class).hit_points;
        if base == 0 || current == 0 {
            return;
        }
        let (base_x, current_x) =
            (X87::load_double(f64::from(base)), X87::load_double(f64::from(current)));
        let ratio = ((base_x * X87::load(value) + current_x) / current_x).store();
        let step = (base_x * X87::load(value)).store();
        let rounded = |value: X87| X87::load(value.store()).round().max(1);
        let maximum = u32::try_from(rounded(X87::load(step) + current_x)).expect("positive");
        self.stats_mut(owner, class).hit_points = maximum;
        let walked = if units { self.unit_count } else { 0 };
        for index in 0..walked {
            let unit = self.units[crate::map::index(index)];
            // Slot 22's byte `+0x345`, not the hit points: a begun site beaten to 1 counts.
            let waiting = crate::sight::waiting_to_begin(&unit);
            if unit.owner != owner || unit.class != class || unit.hit_points == 0 || waiting {
                continue;
            }
            let scaled = rounded(X87::load_double(f64::from(unit.hit_points)) * X87::load(ratio));
            self.units[crate::map::index(index)].hit_points =
                u32::try_from(scaled).expect("positive");
        }
        assert!(maximum >= 1, "at least a hit point");
        assert_eq!(self.kind(owner, class).hit_points, maximum, "the new maximum");
    }

    /// Power 6 for `owner`, last in its upkeep (`EEPlayer::UpdateUpkeep` 0055c802): the
    /// countdown runs down by the tick's whole game milliseconds (`EEPhysics+0xa4`), and once at or below 0 each of the player's units of the
    /// set with hit points heals by `row 37 + floor((epoch / row 52) × row 51 × row 37)`, up to
    /// its maximum, and the countdown starts again at 10 s.
    pub(crate) fn wonder_healing_of(&mut self, owner: u8) {
        let powers = self.wonder_powers[usize::from(owner)];
        if powers.heal_set == 0 {
            return;
        }
        let left = powers.heal_milliseconds.saturating_sub(self.step_milliseconds());
        if left > 0 {
            self.wonder_powers[usize::from(owner)].heal_milliseconds = left;
            return;
        }
        let points = self.healing_points(owner);
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let in_set = self.rules.catalog.in_set(powers.heal_set, unit.class);
            if unit.owner != owner || !in_set || unit.hit_points == 0 || !unit.alive {
                continue;
            }
            // The walk is of the player's list, which a unit made or rebuilt this tick has not
            // joined.
            if self.waits_to_be_added(index) {
                continue;
            }
            let maximum = self.class_of(&unit).hit_points;
            // One above its maximum comes down to it: `min(hit points + points, maximum)` is
            // set whatever it was (0055cb79 to 0055cb89).
            let healed = unit.hit_points.saturating_add(points).min(maximum);
            self.units[crate::map::index(index)].hit_points = healed;
        }
        self.wonder_powers[usize::from(owner)].heal_milliseconds = HEALING_MILLISECONDS;
        assert!(self.wonder_powers.iter().all(|p| p.heal_milliseconds <= HEALING_MILLISECONDS));
        assert!(self.wonder_powers.iter().all(|p| p.heal_set >= 0), "sets are positions");
    }

    /// The healing power's points for `owner` (0055cab2 to 0055cb49, from the disassembly):
    /// `fild (epoch / row 52)`, `fmul` row 51, `fimul` row 37, floored (`FUN_0053ba92`), plus
    /// row 37.
    fn healing_points(&self, owner: u8) -> u32 {
        use crate::scalar::X87;
        let epoch = i32::from(self.players[usize::from(owner)].epoch);
        let combat = &self.rules.combat;
        let (base, epochs) = (combat.healing_points, combat.healing_epochs);
        assert!(epochs >= 1 && base >= 0, "checked as the table loaded");
        let share = X87::load_double(f64::from(epoch / epochs))
            * X87::load(combat.healing_factor)
            * X87::load_double(f64::from(base));
        let rounded = share.round();
        let floored =
            if share < X87::load_double(f64::from(rounded)) { rounded - 1 } else { rounded };
        let points = u32::try_from(floored.saturating_add(base)).unwrap_or(0);
        assert!(epoch >= 0, "an epoch");
        points
    }

    /// Group conversion (`ConvertTarget` 006000c6): with the priest's player holding power 1,
    /// every unit within row 35's reach of the converted unit `converted` that the priest's
    /// player sees (its tile counted at least 2, or the whole map seen: `FUN_0044e46e`) and
    /// that the priest may convert (slot 55, [`World::convertible`], judged before the cost is
    /// paid) converts too, without a draw. The circle is the original's
    /// (`FindUnitsInCircle_00635f39` over the region table, [`World::units_in_circle`]), walked
    /// from its end, so the converted units take their new ids in its order.
    pub(crate) fn spread_conversion(&mut self, priest_index: u32, converted: u32) {
        let priest = self.units[crate::map::index(priest_index)];
        if !self.wonder_powers[usize::from(priest.owner)].spread {
            return;
        }
        let Some(centre) = self.unit(converted).map(|u| (u.x, u.y)) else { return };
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_circle(centre, self.rules.combat.spread_radius, &mut found);
        for at in found[..count].iter().rev() {
            let target = self.units[crate::map::index(*at)];
            let (x, y) = self.anchor(&target);
            let seen = self.map().visibility(u32::from(priest.owner), x, y) >= 2
                || self.sees_all(priest.owner);
            if target.alive && !target.held && seen && self.convertible(&priest, &target) {
                self.convert(*at, priest.owner);
            }
        }
        assert!(count <= found.len(), "a bounded circle");
        assert!(self.units[crate::map::index(priest_index)].alive, "the priest stands");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state round-trips through its bytes, and bytes no state gives are refused.
    #[test]
    fn powers_round_trip() {
        let powers =
            Powers { spread: true, heal_set: 74, heal_milliseconds: 9950, listed: [1, 0, 2] };
        assert_eq!(Powers::from_bytes(powers.bytes()), Some(powers));
        let mut bad = powers.bytes();
        bad[0] = 2;
        assert_eq!(Powers::from_bytes(bad), None, "a flag is 0 or 1");
        let long = Powers { heal_milliseconds: HEALING_MILLISECONDS + 1, ..powers };
        let mut bytes = [0u8; POWERS_BYTES];
        bytes[5..9].copy_from_slice(&long.heal_milliseconds.to_le_bytes());
        assert_eq!(Powers::from_bytes(bytes), None, "past a period");
    }

    /// A fixture whose town center (class 4) is a wonder (its tech of kind 4) with power `power` over
    /// the citizens (class 2, in set 5).
    fn wonder_fixture(power: u8) -> crate::world::tests::Fixture {
        wonder_fixture_sized(power, crate::world::tests::Fixture::new())
    }

    /// [`wonder_fixture`] on the map of `fixture`.
    fn wonder_fixture_sized(
        power: u8,
        mut fixture: crate::world::tests::Fixture,
    ) -> crate::world::tests::Fixture {
        extern crate std;
        fixture.players = 3;
        crate::victory::wonder_tests::make_wonder(&mut fixture, 4);
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 6];
        sets[5][0] = 1 << 2;
        fixture.sets = sets;
        fixture.classes[4].wonder_power = power;
        fixture.classes[4].healable_set = 5;
        fixture
    }

    /// The healing power (6) is granted as the wonder is stamped, heals the player's units of
    /// the set every 10 s (200 ticks) by the power's points up to their maximum, not a tick
    /// before, and is taken back with the wonder.
    #[test]
    fn a_healing_wonder_heals_every_ten_seconds() {
        let mut fixture = wonder_fixture(HEALING);
        let mut world = fixture.world(8);
        let wonder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let citizen = world.spawn(1, 2, 3.5, 3.5, Some(10)).unwrap();
        let fighter = world.spawn(1, 1, 8.5, 6.5, Some(10)).unwrap();
        world.step();
        assert_eq!(world.wonder_powers[1].heal_set, 5, "granted with the stamp");
        let points = world.healing_points(1);
        let ticks = HEALING_MILLISECONDS / crate::time::TICK_MILLISECONDS;
        for _ in 0..ticks - 1 {
            world.step();
        }
        assert_eq!(world.unit(citizen).unwrap().hit_points, 10, "not a tick early");
        world.step();
        assert_eq!(world.unit(citizen).unwrap().hit_points, (10 + points).min(50), "healed");
        assert_eq!(world.unit(fighter).unwrap().hit_points, 10, "outside the set");
        let index = world.index_of(wonder).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert_eq!(world.wonder_powers[1].heal_set, 0, "taken back with the last wonder");
    }

    /// The healing sets `min(hit points + points, maximum)` whatever the unit had (0055cb79):
    /// one above its maximum comes down to it. A unit made this tick, not on the player's list
    /// yet, is passed over.
    #[test]
    fn healing_holds_to_the_maximum_and_the_list() {
        let mut fixture = wonder_fixture(HEALING);
        let mut world = fixture.world(8);
        let above = world.spawn(1, 2, 3.5, 3.5, None).unwrap();
        let at = crate::map::index(world.index_of(above).unwrap());
        world.units[at].hit_points = 51;
        world.added.ticking = true;
        let made = world.spawn(1, 2, 6.5, 3.5, Some(10)).unwrap();
        world.wonder_powers[1].heal_set = 5;
        world.wonder_powers[1].heal_milliseconds = 0;
        world.wonder_healing_of(1);
        assert_eq!(world.unit(above).unwrap().hit_points, 50, "held to the maximum");
        assert_eq!(world.unit(made).unwrap().hit_points, 10, "not on the list yet");
    }

    /// Halves in `ApplyCivilizationHitPoints_00638c1b`: with a tenth more, 15 and 35 of 50 come
    /// to 16.5 and 38.5, halves once stored as an `f32` (00638d10), so 16 and 38; with 0.15 of a
    /// base of 50 more, a maximum of 55 comes to 62.5 (00638c84), so 62.
    #[test]
    fn hit_points_that_come_to_a_half_go_to_the_even_number() {
        let mut fixture = wonder_fixture(HIT_POINTS);
        let mut world = fixture.world(8);
        let units = [(3.5, 15), (6.5, 35)]
            .map(|(x, health)| world.spawn(1, 2, x, 3.5, Some(health)).unwrap());
        world.apply_hit_points(1, 2, 0.1, true);
        assert_eq!(world.kind(1, 2).hit_points, 55);
        assert_eq!(units.map(|id| world.unit(id).unwrap().hit_points), [16, 38]);
        world.apply_hit_points(1, 2, 0.15, false);
        assert_eq!(world.kind(1, 2).hit_points, 62);
    }

    /// The hit point power passes over a site waiting to begin, by its flag (`+0x345`, unit slot
    /// 22 in 00638cbf) and not by its hit points: a begun site beaten down to 1 is scaled.
    #[test]
    fn a_begun_site_at_one_hit_point_is_scaled() {
        let mut fixture = wonder_fixture(HIT_POINTS);
        let mut world = fixture.world(8);
        let sites = [3.5, 6.5].map(|x| world.spawn(1, 2, x, 3.5, Some(1)).unwrap());
        for (id, begun) in sites.iter().zip([false, true]) {
            let at = crate::map::index(world.index_of(*id).unwrap());
            (world.units[at].foundation, world.units[at].begun) = (true, begun);
        }
        world.apply_hit_points(1, 2, 2.0, true);
        assert_eq!(sites.map(|id| world.unit(id).unwrap().hit_points), [1, 3]);
    }

    /// A wonder given to another player (`ChangeUnitOwner_00638670`) is unregistered from the
    /// old owner as its old unit dies (`UnregisterLostUnit` 00559fb9: statistic 16 lowered, the
    /// power taken back) and registered by the new owner (`RegisterGainedUnit` 0055542d: a
    /// fresh stamp, statistic 16 raised, the power granted).
    #[test]
    fn a_wonder_changes_hands() {
        let mut fixture = wonder_fixture(HEALING);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(8);
        let wonder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.step();
        let wonders = |world: &World<'_>, player| {
            world.player(player).unwrap().statistics.last(crate::statistics::WONDERS)
        };
        assert_eq!((wonders(&world, 1), world.wonder_powers[1].heal_set), (1, 5), "player 1's");
        let index = world.index_of(wonder).unwrap();
        world.set_owner(index, 2);
        assert_eq!((wonders(&world, 1), world.wonder_powers[1].heal_set), (0, 0), "lost");
        assert_eq!((wonders(&world, 2), world.wonder_powers[2].heal_set), (1, 5), "gained");
        let unit = world.units[crate::map::index(index)];
        assert!(unit.wonder_listed && unit.wonder_since > 0, "stamped for player 2 at once");
        world.step();
        assert_eq!((wonders(&world, 2), world.wonder_powers[2].heal_set), (1, 5), "once only");
    }

    /// A wonder given to the player who holds it (a trigger's change of owner to the same
    /// player, which neither `FUN_005acc11` nor `ChangeUnitOwner_00638670` refuses) is
    /// registered anew before its old unit dies: the statistic ends as it was, having risen to
    /// two, the stamp is fresh, and the power is never taken back.
    #[test]
    fn a_wonder_given_to_its_own_holder_is_registered_anew() {
        let mut fixture = wonder_fixture(HEALING);
        let mut world = fixture.world(8);
        let wonder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.step();
        let wonders = |world: &World<'_>| {
            world.player(1).unwrap().statistics.last(crate::statistics::WONDERS)
        };
        assert_eq!((wonders(&world), world.wonder_powers[1].heal_set), (1, 5), "held");
        let index = world.index_of(wonder).unwrap();
        let stamped = world.units[crate::map::index(index)].wonder_since;
        world.wonder_powers[1].heal_milliseconds = 50;
        world.step();
        world.wonder_powers[1].heal_milliseconds = 50;
        world.set_owner(index, 1);
        let unit = world.units[crate::map::index(index)];
        assert!(unit.wonder_listed && unit.owner == 1, "still player 1's");
        assert!(unit.wonder_since > stamped, "stamped again");
        assert_eq!((wonders(&world), world.wonder_powers[1].heal_set), (1, 5), "held throughout");
        let highest = world.player(1).unwrap().statistics.highest;
        assert_eq!(highest[usize::from(crate::statistics::WONDERS)], 2, "two for a moment");
        assert_eq!(world.wonder_powers[1].heal_milliseconds, 50, "the power not granted anew");
    }

    /// The hit points power (2) raises the set's classes' maximum by a share of the base and
    /// scales the living units; losing the wonder takes it away again.
    #[test]
    fn a_hit_point_wonder_raises_the_set() {
        let mut fixture = wonder_fixture(HIT_POINTS);
        let mut world = fixture.world(8);
        let wonder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        let citizen = world.spawn(1, 2, 3.5, 3.5, Some(25)).unwrap();
        world.step();
        let raised = world.kind(1, 2).hit_points;
        assert!(raised > 50, "raised: {raised}");
        assert_eq!(world.kind(2, 2).hit_points, 50, "only the holder's");
        let scaled = world.unit(citizen).unwrap().hit_points;
        assert_eq!(scaled * 2, raised, "half health stays half");
        let index = world.index_of(wonder).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert_eq!(world.kind(1, 2).hit_points, 50, "taken back");
    }

    /// With the spreading power (1), a certain conversion takes every eligible enemy the
    /// priest's player sees within reach of the target along, paying the cost once; without
    /// it, only the target converts.
    #[test]
    fn conversions_spread_with_the_power() {
        for power in [SPREAD, 0] {
            let mut fixture = wonder_fixture(power);
            fixture.classes[1].conversion_chance = 1.0;
            fixture.classes[1].unit_class = 13;
            fixture.classes[1].mana_maximum = 100;
            let mut world = fixture.world(10);
            world.set_war(1, 2, true);
            world.set_sees_all(1, true);
            world.spawn(1, 4, 4.5, 8.5, None).unwrap();
            let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let target = world.spawn(2, 2, 6.5, 5.5, None).unwrap();
            let near = world.spawn(2, 2, 7.0, 5.8, None).unwrap();
            let far = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
            world.step();
            assert_eq!(world.wonder_powers[1].spread, power == SPREAD);
            let (p, t) = (world.index_of(priest).unwrap(), world.index_of(target).unwrap());
            world.units[crate::map::index(p)].mana = 100;
            assert!(world.draw_conversion(p, t).is_some(), "a certain conversion");
            assert!(!world.unit(target).unwrap().alive, "the target converted");
            assert_eq!(!world.unit(near).unwrap().alive, power == SPREAD, "the near one with it");
            assert!(world.unit(far).unwrap().alive, "out of reach");
            assert_eq!(world.unit(priest).unwrap().mana, 50, "the cost paid once");
        }
    }

    /// With the shared-sight power (5), each enemy's buildings lend their footprint to the
    /// wonder's owner (slot 15's tail, 005ea2fc to 005ea50e): player 1 sees the tile of a far
    /// enemy building while it holds the wonder and is at war, and stops seeing it (the tile left
    /// explored) with peace and with the loss. It never sees the disk round the building (battle
    /// 3, tick 3952: a gun could not be sent at a soldier who stood beside his own tower).
    #[test]
    fn enemy_buildings_lend_their_sight_with_the_power() {
        let sized = crate::world::tests::Fixture::sized(16);
        let mut fixture = wonder_fixture_sized(SHARED_SIGHT, sized);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].line_of_sight = 4.0;
        // The enemy's building is the town center but not a wonder (its tech is none), whose
        // footprint every player would see.
        fixture.classes[3] = fixture.classes[4];
        (fixture.classes[3].tech_id, fixture.classes[3].wonder_power) = (0, 0);
        let mut world = fixture.world(12);
        world.set_war(1, 2, true);
        world.spawn(2, 3, 21.5, 21.5, None).unwrap();
        let seen = |world: &World<'_>| world.map().visibility(1, 21, 21);
        // 0 unexplored, 1 explored, 2 and up seen.
        assert_eq!(seen(&world), 0, "player 1 does not see so far");
        let wonder = world.spawn(1, 4, 10.5, 10.5, None).unwrap();
        world.step();
        assert_eq!(world.wonder_powers[1].listed[2], 1, "granted with the stamp");
        let lent = seen(&world);
        assert_eq!(lent, 2, "the enemy building's footprint lent, once an entry");
        assert_eq!(world.map().visibility(1, 23, 21), 0, "nothing of the disk beside it");
        assert_eq!(world.map().visibility(2, 23, 21), 2, "which its own player sees");
        world.set_war(1, 2, false);
        assert_eq!(seen(&world), 1, "peace takes the loan back, the tile explored");
        world.set_war(1, 2, true);
        assert_eq!(seen(&world), lent, "war lends again");
        let index = world.index_of(wonder).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert_eq!(world.wonder_powers[1].listed[2], 0, "taken back");
        assert_eq!(seen(&world), 1, "and the sight with it");
    }

    /// A wonder's footprint is seen by every player and again by each one's allies
    /// (005ea210's tail), so its count is what the alliances were when it was last laid. Players
    /// 1 and 2 ally after it stood, which moves only their own units' sight, and leaves player
    /// 1's count of player 3's wonder at one sight. A stance of player 3's that player 1 does not
    /// answer lays nothing again (0055b9a7 and 0055ba9d skip to 0055bb3b), whoever holds wonder
    /// power 5; peace made mutual does, and then player 1 counts it for player 2 and for
    /// player 3 too (fleet 512's ticks 11,771 to 21,762).
    #[test]
    fn a_stance_not_answered_lays_no_wonder_again() {
        let mut fixture = wonder_fixture(SPREAD);
        (fixture.classes[4].unit_class, fixture.classes[4].line_of_sight) = (2, 4.0);
        fixture.players = 4;
        let mut world = fixture.world(8);
        for (a, b) in [(1, 2), (2, 1), (1, 3), (3, 1), (2, 3), (3, 2)] {
            world.set_war(a, b, true);
        }
        world.spawn(3, 4, 5.5, 5.5, None).unwrap();
        world.step();
        // Player 2 holds the power whose lending once made every stance change lay all again.
        world.wonder_powers[2].listed[2] = 1;
        let count = |world: &World<'_>| world.map().visibility(1, 5, 5);
        assert_eq!(count(&world), 2, "one sight: 1 is explored alone");
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        assert_eq!(count(&world), 2, "the allies' own units see no wonder of player 3's");
        world.set_war(3, 1, false);
        assert_eq!(count(&world), 2, "peace not answered");
        world.set_war(3, 1, true);
        assert_eq!(count(&world), 2, "nor war");
        world.set_war(3, 1, false);
        world.set_war(1, 3, false);
        assert!(count(&world) > 3, "an alliance lays it with the allies of now");
    }

    /// Group conversion converts the circle's units from its end: of two eligible enemies
    /// beside the target, in one region cell, the one that entered the cell first is converted
    /// first and so takes the lower new serial, whatever their slots.
    #[test]
    fn group_conversion_follows_the_region_table() {
        let mut fixture = wonder_fixture(SPREAD);
        fixture.classes[1].conversion_chance = 1.0;
        fixture.classes[1].unit_class = 13;
        fixture.classes[1].mana_maximum = 100;
        let mut world = fixture.world(10);
        world.set_war(1, 2, true);
        world.set_sees_all(1, true);
        world.spawn(1, 4, 4.5, 8.5, None).unwrap();
        let priest = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let target = world.spawn(2, 2, 6.5, 7.5, None).unwrap();
        // `late` takes the lower slot but enters cell (2, 2) last, by walking out and back.
        let late = world.spawn(2, 2, 6.8, 7.0, None).unwrap();
        world.spawn(2, 2, 7.0, 7.6, None).unwrap();
        let at = world.index_of(late).unwrap();
        world.units[crate::map::index(at)].x = 9.8;
        world.moved(at);
        world.units[crate::map::index(at)].x = 6.8;
        world.moved(at);
        world.step();
        let (p, t) = (world.index_of(priest).unwrap(), world.index_of(target).unwrap());
        world.units[crate::map::index(p)].mana = 100;
        let converted = world.draw_conversion(p, t).expect("a certain conversion");
        let new_id = |world: &World<'_>, x: f32, y: f32| {
            let unit = world.units().iter().find(|u| {
                u.alive && u.owner == 1 && (u.x - x).abs() < 1e-6 && (u.y - y).abs() < 1e-6
            });
            unit.expect("converted").id
        };
        let (late_id, early_id) = (new_id(&world, 6.8, 7.0), new_id(&world, 7.0, 7.6));
        assert!(converted < early_id && early_id < late_id, "the target, then early, then late");
    }

    /// With the population power (4), gaining the Coliseum withdraws and applies the team
    /// bonus: on a limit of 300 among three players (a share of 100), the holder gains 20 and
    /// its enemy loses 20; losing the wonder takes both back.
    #[test]
    fn the_population_power_moves_the_team_bonus() {
        let mut fixture = wonder_fixture(POPULATION);
        fixture.players = 4;
        let mut world = fixture.world(2);
        world.set_population_limit(300);
        for (a, b, war) in [(1, 2, false), (2, 1, false), (1, 3, true), (3, 1, true)] {
            world.set_war(a, b, war);
        }
        world.set_war(2, 3, true);
        world.set_war(3, 2, true);
        let before = world.population_bonus;
        let wonder = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        world.step();
        assert_eq!(world.population_holders(), 0b10, "granted with the stamp");
        assert_eq!(world.population_bonus[1..4], [20, 20, -20]);
        let index = world.index_of(wonder).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert_eq!(world.population_holders(), 0, "taken back");
        assert_eq!(world.population_bonus, before, "and the bonus with it");
    }
}
