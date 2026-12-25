//! The environment manager (`EEEnvironmentManager`, `notes/weather.md`): the weather's storms
//! and the clouds' drift, run every 5 s of game time while the weather is on.
//!
//! The weather is on in a single-player game whose Weather Effects option is set, and wherever
//! a trigger turns it on (game kind 6). Its update draws from the synchronized generator: one
//! draw for the chance of a new storm, a second when that chance comes up, and one more when
//! the drift has reached its rest. The retail build never makes a storm: the only call of the
//! storm's constructor is the environment's `Restore` (00524223), with kind 0, which never
//! spawns a storm unit, and the new-storm branch of the update (00524554, disassembled) draws
//! and looks up the hurricane's graphic but builds nothing. So the storms' route search and
//! state machine (`EEEMStorm`, 00523211 to 00523cf6) never run, and the port keeps no storms.

use crate::scalar::X87;
use crate::world::World;

/// The most storms the manager lets stand (`+0x4c`, set by the constructor 00523ffc and never
/// saved).
pub const STORMS_MAX: u32 = 3;
/// How often the update runs, in game milliseconds at speed 1 (`+0x54`, 5,000 from the
/// constructor and in every campaign file).
pub const INTERVAL_MILLISECONDS: u32 = 5000;
/// The longest interval the port takes from a file; the original takes any word.
pub const INTERVAL_MILLISECONDS_MAX: u32 = 1_000_000;

/// The drift's range when it is drawn anew (`DAT_0082c764`, `DAT_0082c768`): 1/800,000 and
/// 1/700,000. The low end is also the constructor's drift and rest.
const DRIFT_LOW: f32 = f32::from_bits(0x35a7_c5ac);
const DRIFT_HIGH: f32 = f32::from_bits(0x35bf_bd57);
/// The drift step's bounds (`DAT_0082c7f0` 1e-8 and `DAT_0082c760` 1/750,000, the
/// constructor's step).
const STEP_MIN: f32 = f32::from_bits(0x322b_cc77);
const STEP_MAX: f32 = f32::from_bits(0x35b2_f4fc);
/// The share of the drift's distance from its rest that one update moves (`DAT_0082c7f8`, a
/// double: 1/15, so the drift glides back over fifteen updates).
const STEP_SHARE: f64 = f64::from_bits(0x3fb1_1111_1111_1111);
/// The new-storm roll (00524554): a draw in `[1e-4, 1]` (`DAT_00827ac0`) at most 0.2
/// (`DAT_008254ec`) would start one.
const STORM_ROLL_LOW: f32 = f32::from_bits(0x38d1_b717);
const STORM_CHANCE: f32 = f32::from_bits(0x3e4c_cccd);

const _: () = assert!(DRIFT_LOW < DRIFT_HIGH);
const _: () = assert!(STEP_MIN < STEP_MAX);
const _: () = assert!(STORM_ROLL_LOW < STORM_CHANCE);
const _: () = assert!(INTERVAL_MILLISECONDS <= INTERVAL_MILLISECONDS_MAX);
// The port keeps no storms, as the retail build makes none, so the update's test for a new
// one, the count below the maximum, always holds.
const _: () = assert!(0 < STORMS_MAX);

/// The manager's state that play reads or changes, by its offsets in `EEEnvironmentManager`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Environment {
    /// `+0x30`: a state word the update clears from 2 to 0; nothing else in the retail build
    /// writes it, and it is 0 in every campaign file **[gap: its meaning]**.
    pub state: u32,
    /// `+0x34`: the clouds' drift, which the frame reads to scroll them
    /// (`PrepareRenderFrame_0050130d` adds the frame's milliseconds times it to the offset at
    /// `0x009125bc`, which only `ScrollCloudTexture_00508a49` reads, and writes back).
    pub drift: f32,
    /// `+0x38`: the drift's rest, which it glides back to; no retail code changes it.
    pub rest: f32,
    /// `+0x3c`: how far the drift moves toward its rest each update.
    pub step: f32,
    /// `+0x48`: the game clock at which the update next runs.
    pub next: u32,
    /// `+0x54`: the update's interval at speed 1, in milliseconds.
    pub interval: u32,
    /// `+0x58`: the weather's setting as `SetEnabled` (005244a9) stores it, a byte; the update
    /// runs only when it is exactly 1 (`cmp byte [ecx+0x58], 1` at 00547f2e). Never saved by
    /// the original.
    pub enabled: u8,
}

impl Default for Environment {
    /// The constructor's (00523ffc): the drift at its rest, the low end of its range; the
    /// constructor's step; the first update due at once; off.
    fn default() -> Environment {
        let made = Environment {
            state: 0,
            drift: DRIFT_LOW,
            rest: DRIFT_LOW,
            step: STEP_MAX,
            next: 0,
            interval: INTERVAL_MILLISECONDS,
            enabled: 0,
        };
        assert!(made.valid(), "the constructor's values");
        assert_eq!(made.enabled, 0, "off until a game sets it");
        made
    }
}

impl Environment {
    /// The manager as a scenario or saved game's environment chunk restores it
    /// (`EEEnvironmentManager::Restore` 00524223): the state, the drift, its rest and step, the
    /// next run and the interval; the colours and `+0x50` are drawing's. The weather stays off
    /// until the game sets it. `None` for values the port cannot run: a float not finite, or an
    /// interval past [`INTERVAL_MILLISECONDS_MAX`]. The storms are not restored: the retail
    /// build writes none, and none is in the user's files **[gap: a storm read from a file]**.
    pub fn restored(chunk: &scenario::small::Environment<'_>) -> Option<Environment> {
        let [drift, rest, step] = chunk.values;
        let made = Environment {
            state: chunk.word_30,
            drift,
            rest,
            step,
            next: chunk.word_48,
            interval: chunk.word_54,
            enabled: 0,
        };
        let valid = made.valid();
        assert_eq!(made.enabled, 0, "off until the game sets it");
        valid.then_some(made)
    }

    /// The manager written over `chunk`, the environment chunk the game started from
    /// (`EEEnvironmentManager::Save` 005243ad): the fields [`Environment::restored`] takes; the
    /// storms, the colours and `+0x50` stay as the chunk has them.
    pub fn saved_over<'a>(
        &self,
        chunk: &scenario::small::Environment<'a>,
    ) -> scenario::small::Environment<'a> {
        assert!(self.valid(), "values the update runs on");
        let mut saved = *chunk;
        (saved.word_30, saved.word_48, saved.word_54) = (self.state, self.next, self.interval);
        saved.values = [self.drift, self.rest, self.step];
        let back = Environment::restored(&saved).expect("valid values");
        assert_eq!(Environment { enabled: self.enabled, ..back }, *self, "it restores the same");
        saved
    }

    /// Whether every value is one the update can run on.
    pub fn valid(&self) -> bool {
        let finite = self.drift.is_finite() && self.rest.is_finite() && self.step.is_finite();
        finite && self.interval <= INTERVAL_MILLISECONDS_MAX
    }

    /// The fields as words, in the port's save order.
    pub fn words(&self) -> [u32; 7] {
        assert!(self.valid(), "values the update runs on");
        let words = [
            self.state,
            self.drift.to_bits(),
            self.rest.to_bits(),
            self.step.to_bits(),
            self.next,
            self.interval,
            u32::from(self.enabled),
        ];
        assert!(words[6] <= 0xff, "a byte");
        words
    }

    /// The fields back from [`Environment::words`]; `None` for values a save cannot hold.
    pub fn from_words(words: [u32; 7]) -> Option<Environment> {
        let Ok(enabled) = u8::try_from(words[6]) else {
            return None;
        };
        let made = Environment {
            state: words[0],
            drift: f32::from_bits(words[1]),
            rest: f32::from_bits(words[2]),
            step: f32::from_bits(words[3]),
            next: words[4],
            interval: words[5],
            enabled,
        };
        made.valid().then_some(made)
    }
}

impl World<'_> {
    /// The environment manager's state (`EEWorld+0xb28`).
    pub fn environment(&self) -> Environment {
        assert!(self.environment.valid(), "values the update runs on");
        assert!(self.environment.interval <= INTERVAL_MILLISECONDS_MAX);
        self.environment
    }

    /// Replaces the manager's state, as a game's environment chunk restores it; the weather
    /// keeps its setting.
    pub fn restore_environment(&mut self, restored: Environment) {
        assert!(restored.valid(), "checked by Environment::restored");
        let enabled = self.environment.enabled;
        self.environment = Environment { enabled, ..restored };
        assert_eq!(self.environment.enabled, enabled, "the setting stays");
    }

    /// Turns the weather on or off (`EEEnvironmentManager::SetEnabled` 005244a9): as a game
    /// loads, on for a single-player game with the Weather Effects option
    /// (`EEWorld` 0052eec4: `DAT_00919465` and not the communications' "more than one player"
    /// `+0x2e`); and by trigger game kind 6 (`EESMEffect::Execute`, the effect's `+0x188`).
    /// Turning it off deletes the storms, of which the port has none; the graphics it loads
    /// or unloads are drawing's.
    pub fn set_weather(&mut self, on: u8) {
        self.environment.enabled = on;
        assert_eq!(self.environment.enabled, on);
        assert!(self.environment.valid());
    }

    /// The environment's turn in the tick, at the end of the wind and sun's
    /// (`EEEnvironmentManager::UpdateIfDue_00547f25`, called at the end of
    /// `UpdateWindAndSun_00547b6b` with the physics' integer clock `+0xd0`): when the weather
    /// is on and the clock has reached the next run, the update (005241c8) runs.
    pub(crate) fn update_environment(&mut self) {
        let now = self.clock.now();
        if self.environment.next <= now && self.environment.enabled == 1 {
            self.run_environment(now);
            assert!(self.environment.next >= now, "the next run is ahead");
        }
        assert!(self.environment.valid());
    }

    /// `EEEnvironmentManager::Update_005241c8`: the storms (00524554), the drift (00524684),
    /// state 2 back to 0, and the next run `ROUND(f32(speed · interval)) + now`: the product
    /// of the speed (`DAT_009183c0`) and the integer interval (`fild`) is stored as `f32` before
    /// `fistp` rounds it, ties to even.
    fn run_environment(&mut self, now: u32) {
        self.storm_roll();
        self.drift_environment();
        if self.environment.state == 2 {
            self.environment.state = 0;
        }
        let interval = X87::load_double(f64::from(self.environment.interval));
        let product = (interval * self.step.speed).store();
        let delay = X87::load(product).round();
        assert!(delay >= 0, "a positive speed and interval");
        self.environment.next = now.wrapping_add(delay.unsigned_abs());
        assert_ne!(self.environment.state, 2, "cleared");
    }

    /// `EEEnvironmentManager::UpdateStorms_00524554` with no storms: every storm would update
    /// and the finished ones go, but there are none (the module's note). Below
    /// [`STORMS_MAX`], a draw in `[1e-4, 1]` (`FUN_005531a8`, unrounded on the x87) at most 0.2
    /// draws once more (`URandom::Generate`, discarded) and looks up graphic 0x54, and that is
    /// all: the disassembly at 00524662 to 0052467a builds no storm.
    fn storm_roll(&mut self) {
        // No storm stands, so the count is always below the maximum.
        let before = self.random_state();
        let roll = self.random_range_unrounded(STORM_ROLL_LOW, 1.0);
        if roll <= STORM_CHANCE {
            let _ = self.random_fraction();
        }
        assert_ne!(self.random_state(), before, "the roll drew");
        assert!(roll >= STORM_ROLL_LOW, "inside the roll's range");
        assert!(roll <= 1.0, "inside the roll's range");
    }

    /// `FUN_00524684`, disassembled: a drift away from its rest moves toward it by its step,
    /// landing on it rather than past it. A drift at its rest draws a new one in
    /// `[DRIFT_LOW, DRIFT_HIGH]` (`FUN_005531a8`), stored as `f32`; unless the unrounded draw
    /// equals the rest, the step becomes `|rest − draw| · 1/15` from the unrounded draw, stored
    /// as `f32` and held within [`STEP_MIN`] and [`STEP_MAX`].
    fn drift_environment(&mut self) {
        let Environment { drift, rest, step, .. } = self.environment;
        if drift != rest {
            // `fst` stores the sum, then `fcomp` compares the unrounded sum with the rest.
            let moved = if drift < rest {
                let sum = X87::load(step) + drift;
                if sum > rest { rest } else { sum.store() }
            } else {
                let difference = X87::load(drift) - step;
                if difference < rest { rest } else { difference.store() }
            };
            self.environment.drift = moved;
            return;
        }
        let drawn = self.random_range_unrounded(DRIFT_LOW, DRIFT_HIGH);
        self.environment.drift = drawn.store();
        if drawn == rest {
            return;
        }
        let distance = rest - drawn;
        let distance = if distance < 0.0 { -distance } else { distance };
        let share = (distance * X87::load_double(STEP_SHARE)).store();
        self.environment.step = share.clamp(STEP_MIN, STEP_MAX);
        assert!(self.environment.step >= STEP_MIN && self.environment.step <= STEP_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The constants are the bytes the original reads: 1/800,000, 1/700,000, 1e-8,
    /// 1/750,000, 1/15, 1e-4 and 0.2.
    #[test]
    fn the_constants_are_the_original_s() {
        assert!((f64::from(DRIFT_LOW) - 1.0 / 800_000.0).abs() < 1e-13);
        assert!((f64::from(DRIFT_HIGH) - 1.0 / 700_000.0).abs() < 1e-13);
        assert!((f64::from(STEP_MIN) - 1e-8).abs() < 1e-15);
        assert!((f64::from(STEP_MAX) - 1.0 / 750_000.0).abs() < 1e-13);
        assert!((STEP_SHARE - 1.0 / 15.0).abs() < 1e-17);
        assert!((STORM_ROLL_LOW - 1e-4).abs() < 1e-11);
        assert_eq!(STORM_CHANCE, 0.2);
    }

    /// The draws an update makes from `random`, as 00524554 and 00524684 make them for a drift
    /// at its rest, and the drift they leave: the storm roll (and one more under 0.2), then the
    /// new drift.
    fn expected_update(random: &mut rts_engine::random::Random, rest: f32) -> (f32, f32) {
        let roll = random.range_unrounded(STORM_ROLL_LOW, 1.0);
        if roll <= STORM_CHANCE {
            let _ = random.generate();
        }
        let drawn = random.range_unrounded(DRIFT_LOW, DRIFT_HIGH);
        let distance = (rest - drawn).abs();
        let step = (distance * X87::load_double(STEP_SHARE)).store().clamp(STEP_MIN, STEP_MAX);
        (drawn.store(), step)
    }

    /// Off, the environment draws nothing. On, the first tick runs the update (its next run is
    /// 0) with the draws of 00524554 and 00524684 after the tick's two, and schedules the next
    /// 5 s on; the ticks before it draw only their own two; at speed 1.5 the interval is 7.5 s
    /// of game time; and a drift away from its rest glides toward it without drawing.
    #[test]
    fn the_update_draws_every_interval_while_the_weather_is_on() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let mut random = rts_engine::random::Random::with_state(world.random_state());
        world.step();
        let _ = (random.generate(), random.generate());
        assert_eq!(world.random_state(), random.state(), "off: the tick's two draws");
        world.set_weather(1);
        world.step();
        let _ = (random.generate(), random.generate());
        let (drift, step) = expected_update(&mut random, DRIFT_LOW);
        assert_eq!(world.random_state(), random.state(), "the update's draws");
        let environment = world.environment();
        assert_eq!(
            (environment.drift, environment.step, environment.rest),
            (drift, step, DRIFT_LOW)
        );
        assert_eq!(environment.next, 100 + 5000, "the clock read 100");
        for _ in 0..99 {
            world.step();
            let _ = (random.generate(), random.generate());
        }
        assert_eq!(world.now_milliseconds(), 5050);
        assert_eq!(world.random_state(), random.state(), "no update before 5100");
        let before = world.environment();
        world.set_speed(1.5);
        world.step();
        let _ = (random.generate(), random.generate());
        expected_update_moving(&mut random);
        assert_eq!(world.random_state(), random.state(), "the roll, and no drift draw");
        let after = world.environment();
        let moved = (X87::load(before.drift) - before.step).store().max(DRIFT_LOW);
        assert_eq!(after.drift, if before.drift > DRIFT_LOW { moved } else { after.drift });
        assert_eq!(after.next, 5125 + 7500, "ROUND(1.5 · 5000) on");
        world.set_weather(0);
        assert_eq!(world.environment().enabled, 0);
    }

    /// The storm roll alone, for a drift away from its rest.
    fn expected_update_moving(random: &mut rts_engine::random::Random) {
        let roll = random.range_unrounded(STORM_ROLL_LOW, 1.0);
        if roll <= STORM_CHANCE {
            let _ = random.generate();
        }
    }

    /// A drift above its rest steps down to it and lands on it; one below steps up; at the rest
    /// a new one is drawn (the drift test of `FUN_00524684`).
    #[test]
    fn the_drift_glides_to_its_rest() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let start = Environment { drift: 3.0, rest: 1.0, step: 1.5, ..Environment::default() };
        world.environment = start;
        world.drift_environment();
        assert_eq!(world.environment.drift, 1.5);
        world.drift_environment();
        assert_eq!(world.environment.drift, 1.0, "lands on the rest, not past it");
        world.environment = Environment { drift: 0.25, ..start };
        world.drift_environment();
        assert_eq!(world.environment.drift, 1.0, "up and onto it");
        let state = world.random_state();
        world.environment = Environment { drift: DRIFT_LOW, rest: DRIFT_LOW, ..start };
        world.drift_environment();
        assert_ne!(world.random_state(), state, "a drift at rest draws");
        let drift = world.environment.drift;
        assert!((DRIFT_LOW..=DRIFT_HIGH).contains(&drift));
        assert!((STEP_MIN..=STEP_MAX).contains(&world.environment.step));
    }

    /// The manager is saved: a world loaded from a save made with the weather on runs on with
    /// the draws of the world it was saved from, and a setting word past a byte is refused.
    #[test]
    fn the_environment_is_saved() {
        extern crate std;
        use crate::world::tests::Fixture;
        let (mut first, mut second) = (Fixture::new(), Fixture::new());
        let mut played = first.world(5);
        played.set_weather(1);
        for _ in 0..3 {
            played.step();
        }
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.environment(), played.environment());
        for _ in 0..120 {
            played.step();
            loaded.step();
        }
        assert_eq!(loaded.random_state(), played.random_state(), "the same draws");
        assert_eq!(loaded.environment(), played.environment());
        // The setting's word, now 0x0100_0001, before the players in use's byte, the computer
        // kinds' and the replaced seats' words, the AI variables and scenario orders, and the formations.
        let tail = crate::save::FORMATION_BYTES + crate::save::tests::ai_tail_bytes();
        bytes[length - tail - 10] = 1;
        let mut refused = Fixture::new();
        let mut refused = refused.world(1);
        assert_eq!(
            crate::save::load(&mut refused, &bytes[..length]),
            Err(crate::save::LoadError::Malformed)
        );
    }

    /// The constructor's manager is valid, off, and survives its words.
    #[test]
    fn the_words_round_trip() {
        let made = Environment::default();
        assert_eq!(Environment::from_words(made.words()), Some(made));
        let on = Environment { enabled: 1, next: 12_345, ..made };
        assert_eq!(Environment::from_words(on.words()), Some(on));
        let mut words = on.words();
        words[6] = 0x100;
        assert_eq!(Environment::from_words(words), None, "a byte");
        words[6] = 1;
        words[1] = f32::NAN.to_bits();
        assert_eq!(Environment::from_words(words), None, "a drift not finite");
    }

    /// The update runs only for a setting of exactly 1 (`cmp byte [ecx+0x58], 1` at 00547f2e):
    /// 2 or 0xff, though set, draws nothing and leaves the next run where it was.
    #[test]
    fn only_a_setting_of_one_runs_the_update() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let mut random = rts_engine::random::Random::with_state(world.random_state());
        for setting in [2u8, 0xff, 0] {
            world.set_weather(setting);
            world.step();
            let _ = (random.generate(), random.generate());
            assert_eq!(world.random_state(), random.state(), "setting {setting}: only the tick");
            assert_eq!(world.environment().next, 0, "never ran");
        }
    }

    /// The update clears state 2 to 0 and leaves any other state (`Update_005241c8`).
    #[test]
    fn the_update_clears_only_state_two() {
        for (state, after) in [(2u32, 0u32), (1, 1), (0, 0), (3, 3)] {
            let mut fixture = crate::world::tests::Fixture::new();
            let mut world = fixture.world(1);
            world.environment = Environment { state, ..Environment::default() };
            world.set_weather(1);
            world.step();
            assert_eq!(world.environment().state, after, "state {state}");
        }
    }

    /// A restored manager replaces every value but keeps the weather's setting, which no
    /// file holds; values the update cannot run on are refused (`valid`).
    #[test]
    fn a_restore_keeps_the_weather_setting_and_refuses_bad_values() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        world.set_weather(1);
        let restored = Environment {
            state: 2,
            drift: 0.5,
            rest: 0.25,
            step: 0.125,
            next: 77,
            interval: 900,
            enabled: 0,
        };
        world.restore_environment(restored);
        let now = world.environment();
        assert_eq!((now.state, now.drift, now.rest, now.step, now.next), (2, 0.5, 0.25, 0.125, 77));
        assert_eq!((now.interval, now.enabled), (900, 1), "the setting stays");
        let valid = |change: fn(&mut Environment)| {
            let mut made = Environment::default();
            change(&mut made);
            made.valid()
        };
        assert!(valid(|e| e.interval = INTERVAL_MILLISECONDS_MAX));
        assert!(!valid(|e| e.interval = INTERVAL_MILLISECONDS_MAX + 1));
        assert!(!valid(|e| e.drift = f32::INFINITY));
        assert!(!valid(|e| e.rest = f32::NAN));
        assert!(!valid(|e| e.step = f32::NEG_INFINITY));
    }
}
