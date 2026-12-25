//! A unit's attack timer and a bomber's rounds, kept as the original keeps them
//! (`notes/combat.md` 2.2 and 2.9).
//!
//! - **The attack timer** (`u+0x2a0`, signed milliseconds). `EEComplexUnit::Reset` (005ecd26)
//!   starts it at the owner's reload for the class (stats `+0x138`). Each update takes the
//!   step's whole milliseconds off a positive timer, held at 0 (`CountDownAttackTimer_005fe95c`,
//!   `DAT_00919774+0xa4`); a timer of 0 or below never counts. A shot
//!   (`UnitFireWeaponOnce_0061e11c`) restarts it at the reload when it is 0 and the reload is
//!   not, and in high mode (stats `+0x15c` and `u+0x342`) grows it, running or new, to
//!   `ROUND(timer × 1.5f)` (`DAT_00827584`, the product stored as an `f32`). An attack's start
//!   (`EEUGAttackUnit::EnterAction` 0060b26f) sets it to the reload when the swing does not
//!   release at once. A unit passing to another player (`EEComplexUnit::CopyFrom` 005e979b)
//!   keeps its share of the old reload: `ROUND(new × (timer / old))`, each step stored as an
//!   `f32`.
//! - **The rounds** (`u+0x2e4`, unsigned). `Reset` clears them, and
//!   `EEUnitClass::InitializeUnit` (0062113b) gives a made unit its class's (`class+0x5a0`,
//!   `dbobjects` 0x214). A class that spends them (`class+0x5e8`, `dbobjects` 0x218: the
//!   bombers) takes one a shot at the end of `UnitFireWeaponOnce`; from one round or none, the
//!   shot leaves none and ends the flight (`u+0x28c` to 0), so the bomber turns for home. The
//!   rounds are filled again with the flight time as an airplane takes off from an airport
//!   (`EEUCAirplane::EnterAction` 005fbba0 case 1000) and as a trigger launches a flier
//!   (`CreateObjectUnits_005acd49`, `OrderObjectToObject_005b1f5b`), and `CopyFrom` copies them.
//!   An airplane (unit class 3) still holding rounds that damage leaves exactly 1 hit point
//!   loses its flight time (`TakeDamage` 006172bc; a trigger's hit points, `FUN_00616f30`, do
//!   not).

use crate::scalar::X87;
use crate::world::World;

/// `DAT_00827584`: how much longer a reload runs in high mode.
const HIGH_FACTOR: f32 = 1.5;
/// `DAT_008265b4`: a percentage's hundredth.
const HUNDREDTH: f32 = 0.01;
/// The unit class of airplanes (`class+0x4b4` 3), which a last hit point grounds.
const AIRPLANE_CLASS: i32 = 3;

/// A timer of `milliseconds` grown by half in high mode (`UnitFireWeaponOnce_0061e11c`): the
/// product stored as an `f32`, then `fistp` (ties to even, the integer indefinite outside
/// `i32`).
pub(crate) fn high_reload(milliseconds: i32) -> i32 {
    let product = (X87::load_double(f64::from(milliseconds)) * HIGH_FACTOR).store();
    let grown = X87::load(product).round();
    assert!(milliseconds < 0 || grown >= milliseconds || grown == i32::MIN, "never shorter");
    assert!(milliseconds != 0 || grown == 0, "nothing stays nothing");
    grown
}

/// A timer of `timer` milliseconds against a reload of `old`, carried to a reload of `new`
/// (`EEComplexUnit::CopyFrom` 005e979b): `timer / old` stored as an `f32`, times `new` stored
/// again, then `fistp`. A reload of 0 makes the share not a number, and the timer the integer
/// indefinite, as the original's does.
pub(crate) fn carried_reload(timer: i32, old: u32, new: u32) -> i32 {
    let share = (X87::load_double(f64::from(timer)) / X87::load_double(f64::from(old))).store();
    let scaled = (X87::load_double(f64::from(new)) * share).store();
    let carried = X87::load(scaled).round();
    assert!(old != 0 || carried == i32::MIN, "a share of nothing");
    assert!(
        i64::from(timer) != i64::from(old)
            || old == 0
            || new >= 1 << 24
            || i64::from(carried) == i64::from(new),
        "a whole reload stays whole"
    );
    carried
}

impl World<'_> {
    /// One step off unit `index`'s attack timer (`CountDownAttackTimer_005fe95c`): a positive
    /// timer loses the step's whole milliseconds, held at 0. A scenario may start a unit with
    /// any timer its file holds (`crate::restore`), so the countdown takes it as it is.
    pub(crate) fn count_down_reload(&mut self, index: u32) {
        let before = self.units[crate::map::index(index)].reload_milliseconds;
        if before <= 0 {
            return;
        }
        let left = (before - self.step_milliseconds_signed()).max(0);
        self.units[crate::map::index(index)].reload_milliseconds = left;
        assert!(left <= before, "a countdown never grows");
        assert!(left >= 0, "held at 0");
    }

    /// The attack timer as a shot starts it (`UnitFireWeaponOnce_0061e11c`): the owner's reload
    /// for the class when the timer is 0, grown by half in high mode.
    pub(crate) fn start_reload(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        let (reload, high) = (class.reload_milliseconds, unit.high && class.shoots_high);
        let mut timer = unit.reload_milliseconds;
        if timer == 0 && reload != 0 {
            timer = i32::try_from(reload).unwrap_or(i32::MAX);
        }
        if high {
            timer = high_reload(timer);
        }
        self.units[crate::map::index(index)].reload_milliseconds = timer;
        assert!(timer != 0 || reload == 0 || unit.reload_milliseconds != 0, "a shot reloads");
        assert!(high || unit.reload_milliseconds != 0 || timer >= 0, "the reload, not below");
    }

    /// The attack timer an attack's start sets when its swing does not release at once
    /// (`EEUGAttackUnit::EnterAction` 0060b26f): the owner's reload for the class.
    pub(crate) fn reload_in_full(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let reload = self.class_of(&unit).reload_milliseconds;
        let timer = i32::try_from(reload).unwrap_or(i32::MAX);
        self.units[crate::map::index(index)].reload_milliseconds = timer;
        assert!(timer >= 0, "a reload is not negative");
        assert!(unit.alive, "the living attack");
    }

    /// A shot's last step (`UnitFireWeaponOnce_0061e11c`): a class that spends rounds takes one
    /// from unit `index`; from one or none, it has none and its flight ends.
    pub(crate) fn spend_ammunition(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        if !self.class_of(&unit).spends_ammunition {
            return;
        }
        let spent = &mut self.units[crate::map::index(index)];
        if unit.ammunition < 2 {
            spent.ammunition = 0;
            spent.flight_milliseconds = 0;
        } else {
            spent.ammunition = unit.ammunition - 1;
        }
        let after = self.units[crate::map::index(index)];
        assert!(after.ammunition < unit.ammunition || unit.ammunition == 0, "a round spent");
        assert!(after.ammunition > 0 || after.flight_milliseconds == 0, "empty, it turns home");
    }

    /// Unit `index`'s rounds filled from its class (`class+0x5a0`), as an airplane takes off
    /// from an airport or a trigger launches it.
    pub(crate) fn fill_ammunition(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let rounds = self.rules.classes[usize::from(unit.class)].ammunition;
        self.units[crate::map::index(index)].ammunition = rounds;
        assert_eq!(self.units[crate::map::index(index)].ammunition, rounds, "its class's");
        assert!(unit.alive || unit.held, "a unit of the world");
    }

    /// A flier that a trigger orders while it idles (`OrderObjectToObject_005b1f5b`: a complex
    /// unit whose class flies, `class+0x5d4` bit 0, in action 5000) takes its full flight time
    /// (stats `+0x130`) and its class's rounds first.
    pub(crate) fn rearm_idle_flier(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        let flier = crate::flight::flies(class.unit_class)
            && crate::units::is_complex(class, unit.class)
            && unit.action == crate::behavior::action::IDLE;
        if !flier {
            return;
        }
        let flight = class.flight_milliseconds;
        self.units[crate::map::index(index)].flight_milliseconds = flight;
        self.fill_ammunition(index);
        assert_eq!(self.units[crate::map::index(index)].flight_milliseconds, flight, "refuelled");
        assert!(unit.alive, "the living are ordered");
    }

    /// Unit attribute 10 changed by a trigger (`SetUnitAttribute_005b8823`, read from the
    /// binary at 005b89cb): a complex unit's rounds take `value`, signed, or as a percentage the
    /// class's rounds times it times 0.01 (`fild`, `fimul`, `fmul`, stored as an `f32`, then
    /// `fistp`); `operation` 0 adds it, 1 takes it away, any other sets it, as integers that
    /// wrap; a result below 0 is 0.
    pub(crate) fn change_ammunition(
        &mut self,
        index: u32,
        (operation, value): (u32, u32),
        percent: bool,
    ) {
        let unit = self.units[crate::map::index(index)];
        let class = &self.rules.classes[usize::from(unit.class)];
        if !crate::units::is_complex(class, unit.class) {
            return;
        }
        let signed = i32::from_ne_bytes(value.to_ne_bytes());
        let amount = if percent {
            let rounds = X87::load_double(f64::from(class.ammunition));
            X87::load((rounds * X87::load_double(f64::from(signed)) * HUNDREDTH).store()).round()
        } else {
            signed
        };
        let current = i32::from_ne_bytes(unit.ammunition.to_ne_bytes());
        let changed = match operation {
            0 => amount.wrapping_add(current),
            1 => current.wrapping_sub(amount),
            _ => amount,
        }
        .max(0);
        self.units[crate::map::index(index)].ammunition = changed.unsigned_abs();
        assert!(changed >= 0, "never below none");
        assert!(operation <= 1 || changed == amount.max(0), "any other operation sets");
    }

    /// Damage leaving unit `index` `hit_points` (`TakeDamage` 006172bc): an airplane holding
    /// rounds and still flying that is left exactly 1 loses its flight time.
    pub(crate) fn damaged_to(&mut self, index: u32, hit_points: u32) {
        let unit = self.units[crate::map::index(index)];
        let airplane = self.class_of(&unit).unit_class == AIRPLANE_CLASS;
        if airplane && unit.ammunition != 0 && hit_points == 1 && unit.flight_milliseconds != 0 {
            self.units[crate::map::index(index)].flight_milliseconds = 0;
        }
        let after = self.units[crate::map::index(index)];
        assert!(
            hit_points != 1 || !airplane || unit.ammunition == 0 || after.flight_milliseconds == 0
        );
        assert!(after.ammunition == unit.ammunition, "the rounds stay");
    }

    /// Unit `index`'s attack timer carried from the reload of class `from.1` for player
    /// `from.0` to that of `to.1` for `to.0`, as a unit rebuilt for another owner or class
    /// takes it (`EEComplexUnit::CopyFrom` 005e979b, from `ReplaceUnitForNewOwner_0062f2e5`).
    /// Outside a tick (a file's load and the start's set-up) the unit keeps the timer its file
    /// gave it, as the original restores those units as they were saved (`crate::rebuilt`).
    pub(crate) fn carry_reload(&mut self, index: u32, from: (u8, u16), to: (u8, u16)) {
        if !self.added.ticking {
            return;
        }
        let before = self.kind(from.0, from.1).reload_milliseconds;
        let after = self.kind(to.0, to.1).reload_milliseconds;
        let timer = self.units[crate::map::index(index)].reload_milliseconds;
        let carried = carried_reload(timer, before, after);
        self.units[crate::map::index(index)].reload_milliseconds = carried;
        assert!(before != 0 || carried == i32::MIN, "no reload to share");
        assert!(
            before != after || before == 0 || timer.unsigned_abs() >= 1 << 24 || carried == timer
        );
    }
}

#[cfg(test)]
impl World<'_> {
    /// Unit `id`'s attack timer run out, for tests of what follows a first shot: a unit is made
    /// with a full one.
    pub(crate) fn reloaded(&mut self, id: u32) {
        let index = self.index_of(id).expect("a unit of the world");
        self.units[crate::map::index(index)].reload_milliseconds = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{carried_reload, high_reload};
    use crate::world::tests::Fixture;

    /// High mode grows a timer by half, rounding ties to even as `fistp` does: 1250 ms is
    /// 1875, 25 ms left is 37.5 and so 38, 15 ms is 22.5 and so 22, where counting whole ticks
    /// rounded up made two ticks of the half tick left; nothing stays nothing.
    #[test]
    fn high_mode_rounds_ties_to_even() {
        assert_eq!(high_reload(1250), 1875);
        assert_eq!(high_reload(25), 38);
        assert_eq!(high_reload(15), 22);
        assert_eq!(high_reload(0), 0);
        assert_eq!(high_reload(i32::MAX), i32::MIN, "the integer indefinite");
    }

    /// A converted unit keeps its share of the reload: half of 1000 ms under a reload of
    /// 1500 is 750; a whole one stays whole; with no reload the share is not a number and the
    /// timer the integer indefinite.
    #[test]
    fn a_converted_timer_keeps_its_share() {
        assert_eq!(carried_reload(500, 1000, 1500), 750);
        assert_eq!(carried_reload(1000, 1000, 800), 800);
        assert_eq!(carried_reload(1, 3, 3), 1, "a third stored, then three of it");
        assert_eq!(carried_reload(0, 0, 500), i32::MIN);
    }

    /// The timer counts down by the step's 50 ms and stops at 0; a negative one never moves.
    /// A shot starts it at the reload, which then runs 1000 ms, 20 updates.
    #[test]
    fn the_timer_counts_milliseconds() {
        let mut fixture = Fixture::new();
        fixture.classes[1].reload_milliseconds = 1000;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 5.5, 5.5, None).unwrap();
        assert_eq!(world.units[0].reload_milliseconds, 1000, "made with a full timer");
        world.units[0].reload_milliseconds = 70;
        world.count_down_reload(0);
        assert_eq!(world.units[0].reload_milliseconds, 20);
        world.count_down_reload(0);
        assert_eq!(world.units[0].reload_milliseconds, 0, "held at 0");
        world.units[0].reload_milliseconds = -5;
        world.count_down_reload(0);
        assert_eq!(world.units[0].reload_milliseconds, -5, "a negative timer stays");
        world.units[0].reload_milliseconds = 0;
        world.start_reload(0);
        assert_eq!(world.units[0].reload_milliseconds, 1000);
        world.start_reload(0);
        assert_eq!(world.units[0].reload_milliseconds, 1000, "a running timer is not restarted");
    }

    /// A bomber of 3 rounds spends one a shot; its last round empties it and ends its flight.
    /// A class that does not spend rounds keeps them. Filling gives back the class's.
    #[test]
    fn bombers_spend_their_rounds() {
        let mut fixture = Fixture::new();
        fixture.classes[1].ammunition = 3;
        fixture.classes[1].spends_ammunition = true;
        fixture.classes[2].ammunition = 4;
        let mut world = fixture.world(1);
        world.spawn(0, 1, 5.5, 5.5, None).unwrap();
        world.spawn(0, 2, 6.5, 6.5, None).unwrap();
        assert_eq!(world.units[0].ammunition, 3, "made with its class's rounds");
        world.units[0].flight_milliseconds = 9000;
        world.spend_ammunition(0);
        world.spend_ammunition(0);
        assert_eq!(world.units[0].ammunition, 1);
        assert_eq!(world.units[0].flight_milliseconds, 9000, "still flying");
        world.spend_ammunition(0);
        assert_eq!(world.units[0].ammunition, 0);
        assert_eq!(world.units[0].flight_milliseconds, 0, "turned for home");
        world.spend_ammunition(1);
        assert_eq!(world.units[1].ammunition, 4, "a class that does not spend them");
        world.fill_ammunition(0);
        assert_eq!(world.units[0].ammunition, 3);
    }
}
