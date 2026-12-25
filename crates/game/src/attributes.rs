//! Unit attributes a scenario trigger changes (object effect kind 8, `FUN_005b8823`;
//! `notes/trigger_object_effects.md` 1): hit points, the garrison count and mana so far.

use crate::scalar::X87;
use crate::world::World;

/// The attributes the port changes, all the original has (8 does nothing there): 0 hit points,
/// 1 to 6 the resource carried or held, 7 an airplane's flight time left, 9 the garrison count,
/// 10 the rounds, 11 the animation's hold, 12 the attack timer, 13 the body's scale, 14 mana, 15 the
/// rot timer, 16 the finished byte, 17 to 19 the unit's marks.
pub const PORTED: [u32; 19] = [
    HIT_POINTS, 1, 2, 3, 4, 5, 6, FLIGHT, GARRISON, AMMUNITION, HOLD, RELOAD, SCALE, MANA, ROT,
    FINISHED, 17, 18, 19,
];
/// Unit attribute 10, the rounds (`u+0x2e4`, `crate::ammunition`).
pub(crate) const AMMUNITION: u32 = 10;
/// Unit attribute 7, the flight time left (`u+0x28c`), and 15, the rot timer (`u+0x2a8`).
const FLIGHT: u32 = 7;
const ROT: u32 = 15;
/// Unit attribute 12, the attack timer (`u+0x2a0`), and 11, the animation's hold (`u+0x337`).
const RELOAD: u32 = 12;
const HOLD: u32 = 11;
/// Unit attribute 16, the finished byte (`u+0x340`, `crate::construction_finished`).
const FINISHED: u32 = 16;
/// The first of the three marks' attributes (`notes/trigger_object_effects.md` 1).
pub const FIRST_MARK: u32 = 17;
/// The resource type each of attributes 2 to 6 carries: stone, gold, wood, food, iron (the
/// effect's 005b8c05 and the test's `FUN_005b6fa0` cases 2 to 6 agree).
pub(crate) const LOAD_TYPES: [u8; 5] = [4, 5, 3, 2, 6];
/// The class attributes the port changes (object kind 12, `FUN_005b80ff`): 20 to 25 the
/// armours, 26 reload time, 27 attack, 28 the build work period, 29 flight time, 30 hero morale,
/// 32 repair rate, 33 maximum hit points, 34 carry capacity, 35 healing points, 36 range (the
/// derived `+0xc0` it also refreshes is not modelled), 37 line of sight, 38 maximum speed, 39
/// maximum mana, 40 whether the class's animals roam, 41 the model-height share.
pub const PORTED_CLASS: [u32; 21] = [
    20,
    21,
    22,
    23,
    24,
    25,
    26,
    27,
    28,
    29,
    30,
    32,
    33,
    34,
    35,
    36,
    37,
    38,
    39,
    HERDS_ROAM,
    MARKER_HEIGHT,
];
/// Class attribute 40, stats `+0x160`, and 41, stats `+0xf8` (`FUN_005b80ff`).
const HERDS_ROAM: u32 = 40;
const MARKER_HEIGHT: u32 = 41;
/// The armours' order in the class attributes (shock, arrow, pierce, gun, laser, missile), as
/// slots of `Class::armor`.
const CLASS_ARMOR_SLOTS: [usize; 6] = [0, 1, 2, 3, 4, 5];
const HIT_POINTS: u32 = 0;
const GARRISON: u32 = 9;
const SCALE: u32 = 13;
const MANA: u32 = 14;
/// The least scale attribute 13 leaves (`DAT_00827ac4`, 0.001 as an `f32`).
const SCALE_MIN: f32 = 0.001;
/// A percentage's hundredth (`DAT_008265b4`, 0.01 as an `f32`).
const HUNDREDTH: f32 = 0.01;
/// A plain change of top speed counts in twentieths of a tile a second (`DAT_00828574`), and
/// leaves at least this speed (`DAT_00827ac0`).
const SPEED_STEP: f32 = 0.05;
const SPEED_MIN: f32 = 0.0001;
/// The milliseconds in a second as attribute 7 counts them (`DAT_008307c4`, 999.99994).
const SECOND: f32 = 999.999_94;
const _: () = assert!(SECOND.to_bits() == 0x4479_ffff, "the constant's bits");

impl World<'_> {
    /// Changes `attribute` of unit `index` by `operation` (0 add, 1 subtract, else set) with
    /// `value`, or with `value` percent of the attribute's maximum (rounded to nearest) when
    /// `percent`; results are floored at 0. Hit points under 1 remove the unit (a resource's
    /// amount is zeroed first); there is no cap at the maximum. The garrison count only changes
    /// a building with room, stays within it, and a full count upgrades the building. Mana has
    /// no cap.
    pub(crate) fn change_attribute(
        &mut self,
        index: u32,
        attribute: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) {
        let unit = self.units[crate::map::index(index)];
        let kind = self.kind(unit.owner, unit.class);
        if (1..=6).contains(&attribute) {
            self.change_load(index, attribute, (operation, value), percent);
            return;
        }
        if (FIRST_MARK..FIRST_MARK + 3).contains(&attribute) {
            self.change_mark(index, attribute - FIRST_MARK, (operation, value));
            return;
        }
        if attribute == SCALE {
            self.change_scale(index, (operation, value), percent);
            return;
        }
        // The finished byte takes the raw value, whatever the operation (005b8823).
        if attribute == FINISHED {
            if crate::units::is_complex(self.class_of(&unit), unit.class) {
                self.set_construction_finished(index, value != 0);
            }
            return;
        }
        // The animation starts again from the frame it is on, held or not by the raw value.
        if attribute == HOLD {
            if crate::units::is_complex(self.class_of(&unit), unit.class) {
                self.restart_animation(index, value != 0);
            }
            return;
        }
        if matches!(attribute, FLIGHT | ROT | RELOAD) {
            self.change_timer(index, attribute, (operation, value), percent);
            return;
        }
        if attribute == AMMUNITION {
            self.change_ammunition(index, (operation, value), percent);
            return;
        }
        // Hit points change only on a unit that still has some (005b8823 asks `0 < u+0x3c`): a
        // body or a felled tree a trigger lists keeps its none.
        if attribute == HIT_POINTS && unit.hit_points == 0 {
            return;
        }
        let (maximum, current) = match attribute {
            HIT_POINTS => (kind.hit_points, unit.hit_points),
            GARRISON if kind.garrison_capacity > 0 => (kind.garrison_capacity, unit.garrison),
            MANA => (kind.mana_maximum, unit.mana),
            _ => return,
        };
        #[allow(clippy::cast_precision_loss, reason = "game values")]
        let amount = if percent {
            u32::try_from(
                crate::scalar::round_ties_even(maximum as f32 * value as f32 * 0.01).max(0),
            )
            .expect("not negative")
        } else {
            value
        };
        assert!(
            !percent || amount <= maximum.saturating_mul(value.max(1)),
            "a share of the maximum"
        );
        let changed = match operation {
            0 => current.saturating_add(amount),
            1 => current.saturating_sub(amount),
            _ => amount,
        };
        assert!(operation <= 1 || changed == amount, "any other operation sets");
        match attribute {
            HIT_POINTS if changed < 1 => {
                if kind.resource_type > 0 {
                    self.units[crate::map::index(index)].amount = 0;
                }
                self.remove_as(index, crate::units::Killed::Gone);
            }
            HIT_POINTS => self.units[crate::map::index(index)].hit_points = changed,
            GARRISON => self.change_garrison(index, changed.min(maximum)),
            _ => self.units[crate::map::index(index)].mana = changed,
        }
        assert!(PORTED.contains(&attribute), "only ported attributes change");
        let after = self.units[crate::map::index(index)];
        assert!(
            attribute != HIT_POINTS || !after.alive || after.hit_points >= 1,
            "alive with health"
        );
        assert!(attribute != GARRISON || self.units[crate::map::index(index)].garrison <= maximum);
    }

    /// Changes the body's scale of unit `index` (attribute 13, `FUN_005b8823`, read from the
    /// binary at 005b8eab): the amount is `value` as a signed integer, or as a percentage, the
    /// class's model scale (`class+0x42c`) times it times 0.01; `operation` 0 adds it, 1 takes
    /// it away, any other sets it, all on the x87; a result not above 0 becomes 0.001, then it
    /// is stored as an `f32`. A simple unit, with no body, keeps none.
    fn change_scale(&mut self, index: u32, (operation, value): (u32, u32), percent: bool) {
        let unit = self.units[crate::map::index(index)];
        let class = &self.rules.classes[usize::from(unit.class)];
        if !crate::units::is_complex(class, unit.class) {
            return;
        }
        let whole = X87::load_double(f64::from(i32::from_ne_bytes(value.to_ne_bytes())));
        let amount = if percent { X87::load(class.model_scale) * whole * HUNDREDTH } else { whole };
        let changed = match operation {
            0 => amount + unit.scale,
            1 => X87::load(unit.scale) - amount,
            _ => amount,
        };
        let scale = if changed > 0.0 { changed.store() } else { SCALE_MIN };
        self.units[crate::map::index(index)].scale = scale;
        assert!(scale > 0.0 || scale.is_nan(), "a scale above 0");
        assert!(operation <= 1 || percent || changed.store() == scale || changed <= 0.0);
    }

    /// Changes a timer of unit `index` (`FUN_005b8823`, read from the binary at 005b8b15,
    /// 005b8d0e and 005b8df5), for a unit with a body only: 7 the flight time left in milliseconds
    /// (`u+0x28c`), whose plain value is seconds (`_ftol(v × 999.99994 + 0.5)`) and whose
    /// percentage is of the stats' flight time (`+0x130`); 15 the rot timer (`u+0x2a8`), whose
    /// percentage is of the class's rot time (`class+0x548`); 12 the attack timer (`u+0x2a0`),
    /// whose percentage is of the stats' reload time (`+0x138`). A percentage is the base times
    /// the value (both whole, on the x87) times 0.01, stored as an `f32` and rounded to nearest
    /// (`fistp`). `operation` 0 adds, 1 subtracts, any other sets, in signed 32-bit arithmetic,
    /// and a negative result becomes 0.
    fn change_timer(
        &mut self,
        index: u32,
        attribute: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) {
        let unit = self.units[crate::map::index(index)];
        let class = &self.rules.classes[usize::from(unit.class)];
        if !crate::units::is_complex(class, unit.class) {
            return;
        }
        let signed = i32::from_ne_bytes(value.to_ne_bytes());
        let stats = self.kind(unit.owner, unit.class);
        let base = match attribute {
            FLIGHT => i32::try_from(stats.flight_milliseconds).unwrap_or(i32::MAX),
            RELOAD => i32::try_from(stats.reload_milliseconds).unwrap_or(i32::MAX),
            _ => class.rot_milliseconds,
        };
        let amount = if percent {
            let share = X87::load_double(f64::from(base) * f64::from(signed)) * HUNDREDTH;
            X87::load(share.store()).round()
        } else if attribute == FLIGHT {
            (X87::load_double(f64::from(signed)) * SECOND + 0.5f32).truncate()
        } else {
            signed
        };
        let current = match attribute {
            FLIGHT => i32::try_from(unit.flight_milliseconds).unwrap_or(i32::MAX),
            RELOAD => unit.reload_milliseconds,
            _ => unit.rot,
        };
        let changed = match operation {
            0 => amount.wrapping_add(current),
            1 => current.wrapping_sub(amount),
            _ => amount,
        }
        .max(0);
        let unit = &mut self.units[crate::map::index(index)];
        match attribute {
            FLIGHT => unit.flight_milliseconds = changed.unsigned_abs(),
            RELOAD => unit.reload_milliseconds = changed,
            _ => unit.rot = changed,
        }
        assert!(changed >= 0, "a timer is not negative");
        assert!(matches!(attribute, FLIGHT | ROT | RELOAD), "the three timers");
    }

    /// Changes mark `slot` of unit `index` (attributes 17 to 19, `FUN_005b8823`): `operation` 0
    /// adds, 1 subtracts, any other sets, in signed 32-bit arithmetic, and a negative result
    /// becomes 0. A percentage is not applied to the marks.
    fn change_mark(&mut self, index: u32, slot: u32, (operation, value): (u32, u32)) {
        assert!(crate::map::index(slot) < crate::units::MARKS, "one of the marks");
        let mark = &mut self.units[crate::map::index(index)].marks[crate::map::index(slot)];
        let signed = |word: u32| i32::from_ne_bytes(word.to_ne_bytes());
        let (current, amount) = (signed(*mark), signed(value));
        let changed = match operation {
            0 => current.wrapping_add(amount),
            1 => current.wrapping_sub(amount),
            _ => amount,
        };
        *mark = u32::try_from(changed.max(0)).expect("not negative");
        assert!(signed(*mark) >= 0, "marks are never negative");
        assert!(operation <= 1 || *mark == u32::try_from(amount.max(0)).expect("not negative"));
    }

    /// Changes class attribute `attribute` of `owner`'s `class` (object kind 12,
    /// `FUN_005b80ff`; `notes/trigger_object_effects.md` 1): `operation` 0 adds, any other
    /// subtracts (there is no set), `value` or `value` percent of the class's base (rounded to
    /// nearest). Returns the amount the original's copy of the change holds
    /// (`SetUnitClassAttribute_005b80ff`'s `+0x14c`): the value, or the whole number a
    /// percentage came to, which for the flight time is milliseconds where a plain value is
    /// seconds and for the speed is units where a plain value is twentieths, as the original
    /// writes them; `None` when nothing changed. Results floor at 0 (maximum hit points at 1). An armour becomes `current −
    /// base + change`, as the original writes it (`fsubrs` at 005b8240). Speed's plain value
    /// counts in 0.05 steps, floored at 0.0001, and a percentage of it is added as it is, only
    /// its record being whole ([`changed_speed`]). Line of sight re-runs the class's units' sight.
    pub(crate) fn change_class_attribute(
        &mut self,
        (owner, class): (u8, u16),
        attribute: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) -> Option<u32> {
        if usize::from(class) >= self.rules.classes.len() || !PORTED_CLASS.contains(&attribute) {
            return None;
        }
        assert!(PORTED_CLASS.contains(&attribute), "only ported attributes change");
        if matches!(attribute, HERDS_ROAM | MARKER_HEIGHT) {
            self.change_class_flag((owner, class), attribute, (operation, value), percent);
            let flag = attribute == HERDS_ROAM && percent;
            let above = i32::from_ne_bytes(value.to_ne_bytes()) > 0;
            return Some(if flag { u32::from(above) } else { value });
        }
        let base = self.rules.classes[usize::from(class)];
        let sign = if operation == 0 { 1.0f32 } else { -1.0 };
        #[allow(clippy::cast_precision_loss, reason = "game values")]
        let delta = |of: f32| {
            let amount = if percent {
                crate::scalar::round_ties_even(hundredths(of, value)) as f32
            } else {
                value as f32
            };
            sign * amount
        };
        let flight = flight_change(base.flight_milliseconds, (sign, value), percent);
        let units = attribute == 37;
        if units {
            self.class_sight(owner, class, false);
        }
        if attribute == 38 {
            self.hold_class_attitudes(owner, class);
        }
        assert!(base.present || base.hit_points == 0, "a class of the rules");
        let stats = self.stats_mut(owner, class);
        #[allow(clippy::cast_precision_loss, reason = "game values")]
        let change = |of: u32| delta(of as f32);
        match attribute {
            20..=25 => {
                let slot = CLASS_ARMOR_SLOTS[usize::try_from(attribute - 20).expect("small")];
                let current = stats.armor[slot];
                stats.armor[slot] = (current - base.armor[slot] + delta(base.armor[slot])).max(0.0);
            }
            26 => {
                stats.reload_milliseconds =
                    whole(stats.reload_milliseconds, change(base.reload_milliseconds));
            }
            27 => stats.attack = (stats.attack + delta(base.attack)).max(0.0),
            30 => stats.hero_morale = (stats.hero_morale + delta(base.hero_morale)).max(0.0),
            36 => stats.range = (stats.range + delta(base.range)).max(0.0),
            28 => stats.work_rate = (stats.work_rate + delta(base.work_rate)).max(0.0),
            29 => {
                stats.flight_milliseconds = stats.flight_milliseconds.saturating_add_signed(flight)
            }
            35 => stats.healing_points = whole(stats.healing_points, change(base.healing_points)),
            32 => stats.repair_rate = (stats.repair_rate + delta(base.repair_rate)).max(0.0),
            33 => stats.hit_points = whole(stats.hit_points, change(base.hit_points)).max(1),
            34 => {
                stats.carry_capacity = (stats.carry_capacity + delta(base.carry_capacity)).max(0.0)
            }
            37 => stats.line_of_sight = (stats.line_of_sight + delta(base.line_of_sight)).max(0.0),
            38 => {
                let of = percent.then_some(base.maximum_velocity);
                let speed = changed_speed(stats.maximum_velocity, of, (operation, value));
                crate::classes::set_speed(stats, &base, speed);
            }
            _ => stats.mana_maximum = whole(stats.mana_maximum, change(base.mana_maximum)),
        }
        if units {
            self.class_sight(owner, class, true);
        }
        assert!(!units || attribute == 37, "only sight re-runs sight");
        let after = self.kind(owner, class);
        assert!(after.hit_points >= 1, "a class keeps a hit point");
        assert!(after.range.is_finite(), "a range");
        assert!(after.armor.iter().all(|a| *a >= 0.0), "armours are not negative");
        Some(if percent { share_of(&base, attribute, value) } else { value })
    }

    /// Class attributes 40 and 41 (`FUN_005b80ff`, read from the binary at 005b86e8..005b8793),
    /// in signed 32-bit arithmetic, `operation` 0 adding and any other subtracting:
    ///
    /// - 40: the roaming flag (stats `+0x160`) counts as 0 or 1, the value is added (a
    ///   percentage counts as 1 when above 0, else 0), and the flag is whether the sum is above
    ///   0. Then every herd of `owner` of the class's animal kind (`FUN_00556ae2`: the herd's
    ///   kind `+0xbc` the record's `+0x3c`, `EEAnimal::Find` 004cfad2 by the class's object)
    ///   takes the flag as active (`+0xf9`).
    /// - 41: the share (stats `+0xf8`) times 100.0 on the x87, truncated (`_ftol` 0053ba92), plus
    ///   the value, held at 0 below, times 0.01 and stored; a percentage is ignored.
    fn change_class_flag(
        &mut self,
        (owner, class): (u8, u16),
        attribute: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) {
        assert!(matches!(attribute, HERDS_ROAM | MARKER_HEIGHT), "the flag and the share");
        let signed = i32::from_ne_bytes(value.to_ne_bytes());
        let amount =
            if attribute == HERDS_ROAM && percent { i32::from(signed > 0) } else { signed };
        let amount = if operation == 0 { amount } else { amount.wrapping_neg() };
        let stats = self.stats_mut(owner, class);
        if attribute == MARKER_HEIGHT {
            let cents = (X87::load(stats.marker_height) * 100.0f32).truncate();
            let changed = amount.wrapping_add(cents).max(0);
            let share = X87::load_double(f64::from(changed)) * HUNDREDTH;
            stats.marker_height = share.store();
            assert!(stats.marker_height >= 0.0, "a share is not negative");
            return;
        }
        let roams = amount.wrapping_add(i32::from(!stats.herds_still)).max(0) > 0;
        stats.herds_still = !roams;
        let kind = self.animals.of_object(class).map(|a| a.index);
        let count = usize::from(self.herds.count);
        for herd in self.herds.herds[..count].iter_mut() {
            if herd.owner == owner && kind == Some(i32::from(herd.kind)) {
                herd.active = roams;
            }
        }
        assert_eq!(self.kind(owner, class).herds_still, !roams, "the flag as computed");
        assert!(count <= self.herds.herds.len(), "the herds in use");
    }

    /// Every living unit of `owner`'s `class` stops seeing (`see` false) or sees again: those on
    /// the player's list (`+0x450`; upgrades 0055c12f, triggers 005b85cf). One made this tick is
    /// not on it yet, and sees nothing until it is (`crate::sight`).
    pub(crate) fn class_sight(&mut self, owner: u8, class: u16, see: bool) {
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let listed = unit.alive && !unit.held && unit.owner == owner && unit.class == class;
            if listed && !self.waits_to_be_added(index) {
                self.sight(index, see);
            }
        }
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        assert!(usize::from(owner) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Attributes 1 to 6: the resource the unit carries, its amount and type (stone, gold,
    /// wood, food, iron for 2 to 6), a percentage being of its carry capacity. A unit gathering
    /// (`GatherResource` 4004) a different type is left alone. Attribute 1 is stone too: for a
    /// unit not gathering it first draws a type from 2 to 6 (one synchronized draw), which the
    /// stone then replaces, and for one that gathers it draws nothing (disassembly
    /// 005b8c05..005b8c66). The original's words (`u+0x40`, `u+0x38`) are a resource's amount
    /// left and type as much as a gatherer's load, so a tree or a mine takes both (`Unit::amount`,
    /// [`World::resource_type_of`]), what its gatherers then find, and a building the type it
    /// accepts (`BuildingAcceptsResource` 005e911a).
    fn change_load(
        &mut self,
        index: u32,
        attribute: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) {
        let unit = self.units[crate::map::index(index)];
        assert!((1..=6).contains(&attribute), "a resource attribute");
        // A trigger object can list a body or a felled tree, whose load changes too (005b8823 asks
        // nothing of its hit points here); never a deleted unit.
        assert!(!unit.deleted, "a listed unit is still on the map");
        let gathering = unit.action == crate::behavior::citizen::GATHER_RESOURCE;
        let load_type = if attribute == 1 {
            if !gathering {
                let drawn = self.random_integer(2, 6);
                assert!((2..=6).contains(&drawn), "a type nothing keeps");
            }
            4
        } else {
            LOAD_TYPES[usize::try_from(attribute - 2).expect("2 to 6")]
        };
        if gathering && unit.load_type != load_type {
            return;
        }
        let capacity = self.kind(unit.owner, unit.class).carry_capacity;
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped"
        )]
        let amount = if percent {
            crate::scalar::round_ties_even(capacity * value as f32 * 0.01).max(0) as u32
        } else {
            value
        };
        let resource = self.class_of(&unit).carry_capacity <= 0.0;
        let held = if resource { unit.amount } else { unit.load };
        let changed = match operation {
            0 => held.saturating_add(amount),
            1 => held.saturating_sub(amount),
            _ => amount,
        };
        assert!(operation != 0 || changed >= held, "adding never lowers");
        if resource {
            assert!(!gathering, "a resource gathers nothing");
            self.units[crate::map::index(index)].amount = changed;
            self.give_resource_type(index, load_type);
            return;
        }
        let carried = &mut self.units[crate::map::index(index)];
        (carried.load, carried.load_type) = (changed, load_type);
        assert!((2..=6).contains(&load_type), "a resource type");
        assert_eq!(self.units[crate::map::index(index)].load, changed, "the load set");
    }

    /// Sets a garrison's count (attribute 9 of `SetUnitAttribute_005b8823`). Full, the building
    /// takes a load-garrison goal behind those it has and enters WaitForGarrisonCost (12008):
    /// at its next turn the goal's count is met, unless its next tier is not to be had, and it
    /// becomes that tier (`notes/garrisons.md` 4). One raised from its ruin the tick before holds
    /// the ruin's goal still, which raises the ruin once more (`World::raise_fallen`). Hit points
    /// are not asked (005b8823): a body still lying takes the goal and the action too, and is
    /// raised by it (`World::fallen_garrison_turn`). An unscripted one becomes its next tier at
    /// once **[port]**.
    fn change_garrison(&mut self, index: u32, count: u32) {
        use crate::behavior::Goal;
        use crate::behavior::garrisons::container::WAIT_FOR_GARRISON_COST;
        let unit = self.units[crate::map::index(index)];
        let capacity = self.kind(unit.owner, unit.class).garrison_capacity;
        assert!(count <= capacity, "clamped to the room");
        assert!(capacity > 0, "only a garrison has a count");
        self.units[crate::map::index(index)].garrison = count;
        // One queued for delete already takes no turn more.
        let gone = !unit.alive && unit.corpse == 0;
        if count == capacity && !gone {
            let goal = Goal { target: self.garrison_target(&unit), player: false, attempts: 0 };
            if !unit.alive {
                self.lay_waiting(index, goal, true);
            } else if unit.action != 0 {
                self.append_goal(index, goal);
                self.enter(index, WAIT_FOR_GARRISON_COST);
            } else if let (Some(next), _) = self.garrison_upgrade(unit.owner, unit.class) {
                self.upgrade_garrison(index, next);
            }
        }
        assert_eq!(self.units[crate::map::index(index)].garrison, count, "the count set");
    }
}

/// Attribute 29's change of flight time in milliseconds, signed by the operation: `value`
/// percent of the base, rounded to nearest, or a plain value in seconds, `round(v × 999.99994 +
/// A whole-number stat changed by `change`, clamped to what a stat can hold.
fn whole(current: u32, change: f32) -> u32 {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped"
    )]
    let changed = (current as f32 + change).clamp(0.0, 1.0e9) as u32;
    assert!(changed <= 1_000_000_000, "clamped into range");
    assert!(change != 0.0 || changed == current || current > 1 << 24, "no change, no change");
    changed
}

/// `value` percent of `base`'s class attribute `attribute`, to the nearest whole number.
fn share_of(base: &crate::classes::Class, attribute: u32, value: u32) -> u32 {
    #[allow(clippy::cast_precision_loss, reason = "game values")]
    let whole = |of: u32| of as f32;
    let of = match attribute {
        20..=25 => base.armor[CLASS_ARMOR_SLOTS[usize::try_from(attribute - 20).expect("small")]],
        26 => whole(base.reload_milliseconds),
        27 => base.attack,
        28 => base.work_rate,
        29 => whole(base.flight_milliseconds),
        30 => base.hero_morale,
        32 => base.repair_rate,
        33 => whole(base.hit_points),
        34 => base.carry_capacity,
        35 => whole(base.healing_points),
        36 => base.range,
        37 => base.line_of_sight,
        38 => base.maximum_velocity,
        _ => whole(base.mana_maximum),
    };
    let share = crate::scalar::round_ties_even(hundredths(of, value));
    assert!(PORTED_CLASS.contains(&attribute), "a class attribute");
    assert!(of.is_finite(), "a rule's value");
    u32::from_ne_bytes(share.to_ne_bytes())
}

/// `value` percent of `of` as `FUN_005b80ff` stores it (005b8644 to 005b864d, and so for every
/// attribute): the product with the whole value and with 0.01 stays on the stack, one store.
fn hundredths(of: f32, value: u32) -> f32 {
    let share = (X87::load(of) * X87::load_double(f64::from(value)) * HUNDREDTH).store();
    assert!(of.is_finite(), "a rule's value");
    assert!(share.is_finite(), "a share of it");
    share
}

/// The top speed `current` changed by `value` (class attribute 38, 005b8635 to 005b869d):
/// `value` percent of `of`, stored but not made whole, or `value` twentieths of a tile, left on
/// the stack; added for operation 0 and taken away for any other, held to 0.0001 unrounded, and
/// stored once.
fn changed_speed(current: f32, of: Option<f32>, (operation, value): (u32, u32)) -> f32 {
    let step = match of {
        Some(base) => X87::load(hundredths(base, value)),
        None => X87::load_double(f64::from(value)) * SPEED_STEP,
    };
    let changed = if operation == 0 { step } else { -step } + current;
    let speed = if changed >= SPEED_MIN { changed.store() } else { SPEED_MIN };
    assert!(speed >= SPEED_MIN, "held to the least speed");
    assert!(speed.is_finite(), "a speed");
    speed
}

/// The milliseconds a class's flight time changes by (attribute 29, 005b8329 to 005b8375):
/// `value` percent of `base`, stored and rounded to nearest, or `value` seconds,
/// `_ftol(value × 999.99994 + 0.5)` on the stack.
fn flight_change(base: u32, (sign, value): (f32, u32), percent: bool) -> i32 {
    let whole = |of: u32| X87::load_double(f64::from(of));
    let amount = if percent {
        X87::load((whole(base) * whole(value) * HUNDREDTH).store()).round()
    } else {
        (whole(value) * SECOND + 0.5f32).truncate()
    };
    assert!(sign == 1.0 || sign == -1.0, "an add or a subtract");
    assert!(amount >= 0, "the amount is a size; the sign says which way");
    if sign < 0.0 { -amount } else { amount }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// Hit points set to 50% are half the maximum, added past it uncapped, and subtracted to
    /// nothing remove the unit; a garrison count set past the room is clamped to it, and is left
    /// alone on a unit without room; mana is added uncapped.
    #[test]
    fn triggers_change_unit_attributes() {
        let mut fixture = Fixture::new();
        fixture.classes[4].garrison_capacity = 5;
        fixture.classes[4].garrison_tech = -1;
        fixture.classes[1].carry_capacity = 10.0;
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let hall = world.spawn(1, 4, 7.5, 7.5, None).unwrap();
        let index = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        let most = world.kind(1, 1).hit_points;
        world.change_attribute(index(&world, fighter), 0, (2, 50), true);
        assert_eq!(world.unit(fighter).unwrap().hit_points, most / 2, "half by percent");
        world.change_attribute(index(&world, fighter), 0, (0, most), false);
        assert!(world.unit(fighter).unwrap().hit_points > most, "no cap at the maximum");
        world.change_attribute(index(&world, hall), 9, (2, 99), false);
        assert_eq!(world.unit(hall).unwrap().garrison, 5, "clamped to the room");
        world.change_attribute(index(&world, fighter), 9, (2, 3), false);
        assert_eq!(world.unit(fighter).unwrap().garrison, 0, "no room, no change");
        world.change_attribute(index(&world, fighter), 14, (0, 40), false);
        assert_eq!(world.unit(fighter).unwrap().mana, 40, "mana added");
        world.change_attribute(index(&world, fighter), 2, (2, 10), false);
        let carried = *world.unit(fighter).unwrap();
        assert_eq!((carried.load, carried.load_type), (10, 4), "ten stone");
        let before = world.save_counters().1;
        world.change_attribute(index(&world, fighter), 1, (0, 5), false);
        let carried = *world.unit(fighter).unwrap();
        assert_eq!((carried.load, carried.load_type), (15, 4), "stone again, after a draw");
        assert_ne!(world.save_counters().1, before, "attribute 1 draws");
        let capacity = world.kind(1, 1).carry_capacity;
        world.change_attribute(index(&world, fighter), 5, (2, 50), true);
        let carried = *world.unit(fighter).unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small load")]
        let half = crate::scalar::round_ties_even(capacity * 0.5).max(0) as u32;
        assert_eq!((carried.load, carried.load_type), (half, 2), "half the capacity in food");
        world.change_attribute(index(&world, fighter), 0, (1, u32::MAX), false);
        assert!(!world.unit(fighter).unwrap().alive, "under one hit point, removed");
    }

    /// A resource's amount is the word attributes 1 to 6 change (`u+0x40`, `FUN_005b8823`):
    /// Cavalry of the Sky sets three trees to 25 wood, to be felled quickly. Set, added and
    /// taken (held at nothing), it is the amount left that changes and never a load.
    #[test]
    fn triggers_change_what_a_resource_holds() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 1;
        fixture.classes[2].resource_type = 3;
        fixture.classes[2].resource_amount = 300;
        fixture.classes[2].carry_capacity = 0.0;
        let mut world = fixture.world(5);
        let tree = world.spawn(0, 2, 3.5, 3.5, None).unwrap();
        let index = world.index_of(tree).unwrap();
        assert_eq!(world.unit(tree).unwrap().amount, 300, "whole");
        for (change, left) in [((2, 25), 25), ((0, 10), 35), ((1, 50), 0), ((2, 100_000), 100_000)]
        {
            world.change_attribute(index, 4, change, false);
            let unit = world.unit(tree).unwrap();
            assert_eq!((unit.amount, unit.load), (left, 0), "the amount, not a load");
        }
    }

    /// Attribute 12, the attack timer (005b8d0e): added, half of the reload time, and taken below
    /// nothing, which leaves 0. Attribute 11 starts the animation again on the frame it is on,
    /// held by any value but 0; one that walks is left alone (005efd6d).
    #[test]
    fn triggers_change_the_attack_timer_and_the_hold() {
        let mut fixture = Fixture::new();
        fixture.classes[1].reload_milliseconds = 3001;
        let mut world = fixture.world(5);
        let fighter = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        for (change, percent, left) in
            [((2, 700), false, 700), ((0, 50), true, 2200), ((1, 9000), false, 0)]
        {
            world.change_attribute(index, 12, change, percent);
            assert_eq!(world.unit(fighter).unwrap().reload_milliseconds, left, "{change:?}");
        }
        let stands = crate::animation::HUNT;
        for (which, value, after) in [(stands, 1, (0, true)), (stands, 0, (0, false))] {
            let unit = world.unit_mut(index);
            (unit.animation, unit.frame, unit.frame_milliseconds) = (which, 4, 30);
            world.change_attribute(index, 11, (0, value), false);
            let unit = world.unit(fighter).unwrap();
            assert_eq!((unit.animation, unit.frame), (which, 4), "where it was");
            assert_eq!((unit.frame_milliseconds, unit.animation_held), after, "from its start");
        }
        world.unit_mut(index).animation = crate::animation::WALK;
        world.unit_mut(index).frame_milliseconds = 30;
        world.change_attribute(index, 11, (0, 1), false);
        let unit = world.unit(fighter).unwrap();
        assert_eq!((unit.frame_milliseconds, unit.animation_held), (30, false), "it walks on");
    }

    /// The type goes with the amount (005b8c5d writes `+0x38` too): a tree given gold is a
    /// resource of gold for what asks the unit, its class keeps its wood, and a save keeps the
    /// gift; given wood again it is a tree like any other. Attribute 1 is stone.
    #[test]
    fn triggers_change_what_a_resource_is() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 1;
        fixture.classes[2].resource_type = 3;
        fixture.classes[2].resource_amount = 300;
        fixture.classes[2].carry_capacity = 0.0;
        let mut world = fixture.world(5);
        let tree = world.spawn(0, 2, 3.5, 3.5, None).unwrap();
        let index = world.index_of(tree).unwrap();
        let kind = |world: &crate::world::World<'_>| {
            world.resource_type_of(world.unit(tree).expect("the tree"))
        };
        assert_eq!(kind(&world), 3, "wood as it is made");
        for (attribute, given) in [(3, 5), (6, 6), (5, 2), (1, 4), (4, 3), (2, 4)] {
            world.change_attribute(index, attribute, (2, 40), false);
            assert_eq!(kind(&world), given, "attribute {attribute}");
            assert_eq!(world.class_of(world.unit(tree).unwrap()).resource_type, 3, "its class's");
        }
        let mut bytes = std::vec![0u8; 1 << 24];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut second = Fixture::new();
        second.classes = fixture.classes.clone();
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!((kind(&loaded), loaded.unit(tree).unwrap().amount), (4, 40), "saved");
    }

    /// A citizen in GatherResource (4004) keeps to its load's type: another type's attribute
    /// leaves it alone, and attribute 1, which is stone for it as for anyone, draws nothing
    /// (005b8c1f jumps past the draw).
    #[test]
    fn a_gathering_citizen_takes_only_its_own_type() {
        let mut fixture = Fixture::new();
        fixture.classes[1].carry_capacity = 10.0;
        let mut world = fixture.world(5);
        let citizen = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        assert!(world.kind(1, 1).carry_capacity > 0.0, "one that carries");
        for (held, attribute, after) in [(4, 1, (9, 4)), (3, 1, (2, 3)), (3, 3, (2, 3))] {
            let unit = world.unit_mut(index);
            unit.action = crate::behavior::citizen::GATHER_RESOURCE;
            (unit.load, unit.load_type) = (2, held);
            let before = world.save_counters().1;
            world.change_attribute(index, attribute, (2, 9), false);
            let unit = world.unit(citizen).unwrap();
            assert_eq!((unit.load, unit.load_type), after, "attribute {attribute} on {held}");
            assert_eq!(world.save_counters().1, before, "no draw");
        }
    }

    /// Class attributes, for one player's copy of a class: attack added by 50% of its base,
    /// maximum hit points subtracted past nothing floor at 1, speed's plain value counts in
    /// 0.05 steps, and an armour twice raised shows the original's `current − base + change`;
    /// the other player's copy is untouched.
    #[test]
    fn triggers_change_class_attributes() {
        let mut fixture = Fixture::new();
        fixture.classes[1].armor[1] = 2.0;
        let mut world = fixture.world(5);
        let base = *world.kind(1, 1);
        world.change_class_attribute((1, 1), 27, (0, 50), true);
        #[allow(clippy::cast_precision_loss, reason = "a small attack")]
        let half = crate::scalar::round_ties_even(base.attack * 0.5) as f32;
        assert_eq!(world.kind(1, 1).attack, base.attack + half, "attack plus half its base");
        world.change_class_attribute((1, 1), 33, (1, 1_000_000), false);
        assert_eq!(world.kind(1, 1).hit_points, 1, "floored at one");
        world.change_class_attribute((1, 1), 38, (0, 2), false);
        assert!(
            (world.kind(1, 1).maximum_velocity - (base.maximum_velocity + 0.1)).abs() < 1e-6,
            "two steps of 0.05"
        );
        world.change_class_attribute((1, 1), 21, (0, 3), false);
        assert_eq!(world.kind(1, 1).armor[1], 3.0, "2 - 2 + 3");
        world.change_class_attribute((1, 1), 21, (0, 3), false);
        assert_eq!(world.kind(1, 1).armor[1], 4.0, "3 - 2 + 3");
        world.change_class_attribute((1, 1), 26, (0, 500), false);
        let reload = world.kind(1, 1);
        assert_eq!(
            reload.reload_milliseconds,
            base.reload_milliseconds + 500,
            "half a second slower"
        );
        world.change_class_attribute((1, 1), 36, (1, 1000), false);
        assert_eq!(world.kind(1, 1).range, 0.0, "range floors at nothing");
        assert_eq!(world.kind(0, 1).attack, base.attack, "another player's copy");
    }

    /// Top speed (attribute 38, 005b8635 to 005b869d), against the stack's arithmetic done by
    /// hand in doubles: 25% of 1.3 adds 0.325 where a whole share would add nothing, a plain 13
    /// on 1.3 and 6 on 0.9 land one step below the sums of rounded products, and taking away
    /// more than there is leaves the constant 0x38d1b717.
    #[test]
    fn a_speed_change_is_stored_once() {
        let mut fixture = Fixture::new();
        fixture.classes[1].maximum_velocity = 1.3;
        let mut world = fixture.world(5);
        let recorded = world.change_class_attribute((1, 1), 38, (0, 25), true);
        assert_eq!(recorded, Some(0), "the record is the whole number nearest 0.325");
        assert_eq!(world.kind(1, 1).maximum_velocity.to_bits(), 0x3fd0_0000, "1.625");
        for (speed, change, bits) in [
            (1.3f32, (0, 13), 0x3ff9_9999u32),
            (0.9, (0, 6), 0x3f99_9999),
            (1.7, (1, 13), 0x3f86_6667),
            (1.3, (1, 200), 0x38d1_b717),
        ] {
            let changed = super::changed_speed(speed, None, change);
            assert_eq!(changed.to_bits(), bits, "{speed} by {change:?}");
        }
    }

    /// Unit attributes 7 and 15 (`FUN_005b8823` at 005b8b15, 005b8df5): three seconds of flight
    /// are 3,000 ms (`_ftol(3 × 999.99994 + 0.5)`), 50% of the stats' 30 s set 15,000 ms, and
    /// subtracting past nothing holds at 0; the rot timer takes 10% of the class's rot time
    /// added to it, and a plain set.
    #[test]
    fn triggers_change_the_flight_and_rot_timers() {
        let mut fixture = Fixture::new();
        fixture.classes[1].flight_milliseconds = 30_000;
        fixture.classes[1].rot_milliseconds = 45_000;
        let mut world = fixture.world(5);
        let unit = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        let flight =
            |world: &crate::world::World<'_>| world.unit(unit).unwrap().flight_milliseconds;
        world.change_attribute(index, 7, (2, 3), false);
        assert_eq!(flight(&world), 3000, "seconds in milliseconds");
        world.change_attribute(index, 7, (2, 50), true);
        assert_eq!(flight(&world), 15_000, "half the stats' flight time");
        world.change_attribute(index, 7, (1, 20), false);
        assert_eq!(flight(&world), 0, "held at nothing");
        world.change_attribute(index, 15, (2, 1234), false);
        assert_eq!(world.unit(unit).unwrap().rot, 1234, "set");
        world.change_attribute(index, 15, (0, 10), true);
        assert_eq!(world.unit(unit).unwrap().rot, 1234 + 4500, "a tenth of the rot time added");
    }

    /// Class attribute 41 (`FUN_005b80ff` at 005b876e): the share, 0.5 at the start, in whole
    /// hundredths (truncated) plus the value, held at 0, times 0.01; a percentage is ignored.
    #[test]
    fn class_attribute_41_counts_the_share_in_hundredths() {
        let mut fixture = Fixture::new();
        fixture.classes[1].marker_height = 0.5;
        let mut world = fixture.world(5);
        world.change_class_attribute((1, 1), 41, (0, 25), true);
        assert_eq!(world.kind(1, 1).marker_height, 0.75, "75 hundredths");
        world.change_class_attribute((1, 1), 41, (1, 1000), false);
        assert_eq!(world.kind(1, 1).marker_height, 0.0, "held at nothing");
        world.change_class_attribute((1, 1), 41, (0, 3), false);
        assert_eq!(world.kind(1, 1).marker_height, 0.03, "3 × 0.01 rounded once");
        assert_eq!(world.kind(2, 1).marker_height, 0.5, "another player's copy");
    }

    /// The work period (28) and healing points (35) change by plain values; flight time (29)
    /// takes a plain value in seconds (10 s is 10 000 ms) or a percentage of its base (50% of
    /// 30 s), and a civilization's slot 7 adds its share of the base, at least a millisecond.
    #[test]
    fn triggers_and_civilizations_change_flight_and_work() {
        let mut fixture = Fixture::new();
        fixture.classes[1].flight_milliseconds = 30_000;
        fixture.classes[1].healing_points = 4;
        fixture.classes[1].work_rate = 1000.0;
        fixture.players = 3;
        let mut fighters = [0u64; crate::effects::SET_WORDS];
        fighters[0] = 1 << 1;
        fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS], fighters];
        let mut world = fixture.world(5);
        world.change_class_attribute((1, 1), 28, (1, 250), false);
        assert_eq!(world.kind(1, 1).work_rate, 750.0, "a quarter second quicker");
        world.change_class_attribute((1, 1), 35, (0, 6), false);
        assert_eq!(world.kind(1, 1).healing_points, 10, "four and six");
        world.change_class_attribute((1, 1), 29, (0, 10), false);
        assert_eq!(world.kind(1, 1).flight_milliseconds, 40_000, "ten seconds more");
        world.change_class_attribute((1, 1), 29, (1, 50), true);
        assert_eq!(world.kind(1, 1).flight_milliseconds, 25_000, "half the base less");
        world.change_class_attribute((1, 1), 29, (1, 1000), false);
        assert_eq!(world.kind(1, 1).flight_milliseconds, 0, "floored at nothing");
        let mut category = crate::civilization::Category {
            unit_set: 1,
            ..crate::civilization::Category::default()
        };
        category.values[6] = 0.1;
        let power = crate::civilization::Power { category: 0, slot: 7 };
        assert_eq!(world.apply_civilization(2, core::iter::once(power), &[category]), 1);
        assert_eq!(world.kind(2, 1).flight_milliseconds, 33_000, "a tenth of 30 s more");
        assert_eq!(world.kind(2, 2).flight_milliseconds, 0, "a class outside the set");
    }

    /// A class's flight time raised twice by the most one effect adds passes 1,000,000 seconds;
    /// a game with an airplane made then is saved and loaded all the same.
    #[test]
    fn a_flight_time_past_every_bound_survives_a_save() {
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        first.classes[1].flight_milliseconds = 30_000;
        second.classes[1].flight_milliseconds = 30_000;
        let mut world = first.world(5);
        for _ in 0..2 {
            world.change_class_attribute((1, 1), 29, (0, 1_000_000), false);
        }
        assert!(world.kind(1, 1).flight_milliseconds > 1_000_000_000, "past the old bound");
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        assert!(world.unit(id).unwrap().flight_milliseconds > 1_000_000_000, "made with it");
        world.step();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
    }
}
