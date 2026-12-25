//! The game speed and the physics step (`notes/world.md` 6.5).
//!
//! The original has no fixed tick. Each physics tick covers `1000 · speed / rate` game
//! milliseconds, where `rate` is the whole ticks a second the host's communications tick sets
//! (`RTSPhysics::SetRate` 00553663) and `speed` the game speed `DAT_009183c0`. Both feed
//! `EEPhysics::SetTimeStep` (005476c1), which every rate and every speed change calls. The
//! speed is set by:
//!
//! - a new game from the lobby: the speed setting 0 to 3 through `dbworld` rows 0x51 and 0x52
//!   (`EEGameState::CreateGame_0052599b`), for random maps;
//! - a scenario or saved game: its world chunk's speed (`EEPWorldHelper::CopyToGameState`
//!   0053fe1f), which `EEWorld::SetUpGame` copies in, whatever the lobby said;
//! - in play: the `GameSpeed` message (0x5f, `EEMGameSpeed` slot 10 at 004b6bd4) from the
//!   keypad, a Start Cinematic effect, and the cinematic's end, which puts the speed back.
//!
//! The port keeps the step and the game clock in the world ([`World::time_step`],
//! [`World::now_milliseconds`]); at the default rate 20 and speed 1.0 a tick is exactly 50 ms.

use crate::time::{Clock, Step};
use crate::world::World;

/// The game speed of a lobby speed setting (`EEGameState::CreateGame_0052599b`): setting 0
/// takes `dbworld` row 0x51's first value, 1 its second, 2 row 0x52's first and 3 its second;
/// any other setting falls to row 0x51's second, as the original's switch does. In the user's
/// data that is 1.0, 1.5, 2.0 and 2.5. `rows` holds rows 0x51 and 0x52's two values each.
pub fn speed_of_setting(setting: u32, rows: [[f32; 2]; 2]) -> f32 {
    let speed = match setting {
        0 => rows[0][0],
        2 => rows[1][0],
        3 => rows[1][1],
        _ => rows[0][1],
    };
    assert!(rows.iter().flatten().all(|value| value.is_finite()), "speeds from the table");
    assert!(speed.is_finite());
    speed
}

/// The speeds `dbworld` holds: the keypad's range (row 43: the slowest and fastest) and step
/// (row 44), and the lobby's four settings (rows 0x51 and 0x52, [`speed_of_setting`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedTable {
    pub keypad_range: (f32, f32),
    pub keypad_step: f32,
    pub lobby: [[f32; 2]; 2],
}

impl SpeedTable {
    /// The user's data's values, for a game without the table: 0.5 to 2.5 by 0.5, and the
    /// lobby's 1.0, 1.5, 2.0 and 2.5.
    pub const DEFAULT: SpeedTable =
        SpeedTable { keypad_range: (0.5, 2.5), keypad_step: 0.5, lobby: [[1.0, 1.5], [2.0, 2.5]] };

    /// Reads the rows from `dbworld.dat`'s bytes; a row the file lacks keeps the default's.
    pub fn read(world: &[u8]) -> Result<SpeedTable, crate::effects::CatalogError> {
        use db::generated::dbworld::{RECORD_BYTES, Row};
        let table =
            db::Table::parse(world, RECORD_BYTES).map_err(crate::effects::CatalogError::Table)?;
        let pair = |position: u32, default: (f32, f32)| {
            table
                .record(position)
                .and_then(Row::new)
                .map(|r| (r.float_value(), r.second_float_value()))
                .filter(|(a, b)| a.is_finite() && b.is_finite())
                .unwrap_or(default)
        };
        let fallback = SpeedTable::DEFAULT;
        let keypad_range = pair(43, fallback.keypad_range);
        let keypad_step = pair(44, (fallback.keypad_step, 0.0)).0;
        let (slow, normal) = pair(0x51, (fallback.lobby[0][0], fallback.lobby[0][1]));
        let (fast, fastest) = pair(0x52, (fallback.lobby[1][0], fallback.lobby[1][1]));
        let read =
            SpeedTable { keypad_range, keypad_step, lobby: [[slow, normal], [fast, fastest]] };
        assert!(read.keypad_step.is_finite() && read.keypad_range.0.is_finite());
        assert!(read.lobby.iter().flatten().all(|v| v.is_finite()), "numbers");
        Ok(read)
    }

    /// The speed the keypad's + (`faster`) or − sends from `speed` (`EEUIEMGChangeGameSpeed`
    /// 0064a2a3): one step up while `step + speed` stays at most the fastest, one down while
    /// the slowest stays at most `speed − step`, else `speed` itself (the message is sent all
    /// the same); the comparisons on the x87, the sum stored as the message's `f32`.
    pub fn keypad_speed(&self, speed: f32, faster: bool) -> f32 {
        let (slowest, fastest) = self.keypad_range;
        let step = self.keypad_step;
        let delta = if faster {
            if f64::from(step) + f64::from(speed) <= f64::from(fastest) { step } else { 0.0 }
        } else if f64::from(slowest) <= f64::from(speed) - f64::from(step) {
            -step
        } else {
            0.0
        };
        #[allow(clippy::cast_possible_truncation, reason = "the message's f32")]
        let sent = (f64::from(speed) + f64::from(delta)) as f32;
        assert!(sent.is_finite(), "a speed");
        assert!(delta == 0.0 || (sent > speed) == faster, "the asked way");
        sent
    }
}

/// The longest step [`World::long_step`] counts as an ordinary one.
const SHORT_STEP_MILLISECONDS: f32 = 130.0;

impl World<'_> {
    /// The physics step: how much game time each tick covers.
    pub fn time_step(&self) -> &Step {
        &self.step
    }

    /// The game speed (`DAT_009183c0`).
    pub fn speed(&self) -> f32 {
        assert!(self.step.speed > 0.0);
        self.step.speed
    }

    /// The game clock (`EEPhysics+0x94`).
    pub fn game_clock(&self) -> Clock {
        assert!(self.clock.milliseconds() >= 0.0);
        self.clock
    }

    /// The integer game clock every timer and stamp reads (`EEPhysics+0xd0`): whole game
    /// milliseconds, the `f32` clock truncated.
    pub fn now_milliseconds(&self) -> u32 {
        let now = self.clock.now();
        // Past 2^24 milliseconds the stored sum skips whole ones, so it is compared as stored.
        #[allow(clippy::cast_precision_loss, reason = "rounded as the stored clock is")]
        let stored = now as f32;
        assert!(stored <= self.clock.milliseconds(), "toward zero");
        now
    }

    /// The tick's whole milliseconds (`EEPhysics+0xa4`), by which the units' integer timers
    /// count: production, gathering, building, scanning, regeneration, animation, healing. The
    /// blocked time and the calamities add the `f32` step itself (`+0x98`,
    /// [`Step::milliseconds`]): a host of the original's grants fractional steps (8.4 ms at rate
    /// 120), where the two drift apart.
    pub fn step_milliseconds(&self) -> u32 {
        u32::try_from(self.step.milliseconds_rounded).expect("a positive step")
    }

    /// Whether this tick covers more game time than the keypad's fastest speed gives at 20 ticks
    /// a second (125 ms), in which the fastest aircraft flies a fifth of a tile. A cinematic's
    /// speed (25.6) does, and so does a slow host's rate of a few ticks a second
    /// (`TuneForSlowCPU`). The original then multiplies by the step all the same: a unit may
    /// cross several tiles at once, and turn past what it turns to.
    pub(crate) fn long_step(&self) -> bool {
        assert!(self.step.milliseconds > 0.0, "time runs forward");
        self.step.milliseconds > SHORT_STEP_MILLISECONDS
    }

    /// [`World::step_milliseconds`] as the signed timers count it. None of them moves in a tick
    /// of less than half a millisecond (a slow cinematic at a host's highest rates).
    pub fn step_milliseconds_signed(&self) -> i32 {
        let step = self.step.milliseconds_rounded;
        assert!((0..60_000).contains(&step), "a step of under a minute");
        step
    }

    /// The area effects' beat for this tick (`UpdateAreaEffectBeat_00547742`): the step's `f32`
    /// milliseconds (`+0x98`) are added to the accumulator `+0x9c`, and once it holds `period`
    /// or more the beat falls and `period` is taken off, once. The accumulator starts at 0 with
    /// the game (`FUN_0054650e`), so at 50 ms the beat falls when the clock is a multiple of the
    /// period, never at time 0.
    pub(crate) fn area_beat_due(&mut self, period: f32) -> bool {
        assert!(period > 0.0, "a period");
        self.area_beat += self.step.milliseconds;
        let due = self.area_beat >= period;
        if due {
            self.area_beat -= period;
        }
        assert!(self.area_beat >= 0.0, "never below nothing");
        assert!(due || self.area_beat < period);
        due
    }

    /// The accumulator a game resumed at the current clock holds when its file does not say:
    /// the clock past its last 2000 ms, as an accumulator started with the clock gives.
    pub(crate) fn area_beat_of_clock(&self) -> f32 {
        let beat = self.clock.milliseconds() % crate::areas::AREA_MILLISECONDS_F32;
        assert!((0.0..crate::areas::AREA_MILLISECONDS_F32).contains(&beat), "a remainder");
        assert!(beat.is_finite());
        beat
    }

    /// Sets the area effects' beat accumulator to a file's (`EEPhysics+0x9c`, restored by
    /// `EEPhysics::Restore` 0054664b). Only before the first step. A value no play reaches
    /// (negative, not finite, or past the clock's range) keeps the one the clock gives
    /// **[port]**.
    pub fn resume_area_beat(&mut self, milliseconds: f32) {
        assert!(self.units().is_empty(), "before any unit is placed");
        let valid = milliseconds.is_finite()
            && (0.0..crate::time::CLOCK_MILLISECONDS_MAX).contains(&milliseconds);
        if valid {
            self.area_beat = milliseconds;
        }
        assert!(self.area_beat >= 0.0 && self.area_beat.is_finite());
    }

    /// The area effects' beat accumulator (`EEPhysics+0x9c`), for a save.
    pub fn area_beat(&self) -> f32 {
        assert!(self.area_beat >= 0.0, "never below nothing");
        assert!(self.area_beat.is_finite());
        self.area_beat
    }

    /// A delay of `milliseconds` at speed 1.0 as the original schedules it at the game's speed:
    /// `ROUND(DAT_009183c0 · milliseconds)`, the product on the x87 (exact in its 64 bits, so
    /// in `f64`) rounded to the nearest, ties to even. The path manager's region upkeep
    /// (`FUN_004a36f3`, 10 000.0) takes its next run this far ahead of the clock, so at speed
    /// 1.5 a 10 s delay is 15 000 game milliseconds: the same real time. The environment's
    /// update (005241c8) stores its product as `f32` first (`crate::environment`).
    pub(crate) fn speed_delay(&self, milliseconds: f32) -> u32 {
        assert!((0.0..=1.0e6).contains(&milliseconds), "a delay");
        let product = f64::from(self.step.speed) * f64::from(milliseconds);
        let rounded = rts_engine::random::round_ties_even(product);
        let delay = u32::try_from(rounded).expect("a positive speed and delay");
        assert!(f64::from(delay) - product <= 0.5 && product - f64::from(delay) <= 0.5);
        delay
    }

    /// Sets the game speed and recomputes the step, as each of the original's speed writers
    /// does through the speed's listener (`EEWorld` slot 11, 00531d18 → `SetTimeStep`).
    pub fn set_speed(&mut self, speed: f32) {
        assert!(speed > 0.0, "a speed divides");
        self.step = self.step.with_speed(speed);
        assert_eq!(self.step.speed.to_bits(), speed.to_bits());
    }

    /// A `GameSpeed` command (0x5f, `EEMGameSpeed::Execute` 004b6bd4): the speed, an `f32`'s
    /// bits, becomes the game's and the step follows. The original takes any value; the port
    /// leaves the speed as it is for one no step takes (zero, negative, not a number, past
    /// [`crate::time::SPEED_MAX`]) **[port]**, since a peer could send it.
    pub(crate) fn order_game_speed(&mut self, speed: u32) {
        let speed = f32::from_bits(speed);
        let before = self.step;
        if (crate::time::SPEED_MIN..=crate::time::SPEED_MAX).contains(&speed) {
            self.set_speed(speed);
        }
        assert!(self.step.speed.to_bits() == speed.to_bits() || self.step == before);
        assert!(self.step.milliseconds > 0.0, "time runs forward");
    }

    /// Sets the whole ticks a second, as a communications tick does (`SetRate` 00553663,
    /// [`crate::time::whole_rate`] of its rate byte).
    pub fn set_rate(&mut self, rate: u32) {
        assert!(rate > 0, "a rate divides");
        self.step = self.step.with_rate(rate);
        assert_eq!(self.step.rate, rate);
    }

    /// Sets the rate a communications tick carries, its byte's whole ticks a second
    /// ([`crate::time::whole_rate`]); a rate of 0, which the original would divide by, counts as 1
    /// **[port]**.
    pub fn set_tick_rate(&mut self, rate: u8) {
        let whole = crate::time::whole_rate(rate.max(1));
        self.set_rate(whole);
        assert!(whole <= u32::from(rate.max(1)), "never more than the byte");
    }

    /// Sets the step and the clock a saved game carries.
    pub(crate) fn load_time(&mut self, step: Step, clock: Clock) {
        assert!(step.milliseconds > 0.0, "a step that advances");
        self.step = step;
        self.clock = clock;
        assert_eq!(self.step, step);
    }

    /// Sets the game clock to the original's (`EEPhysics+0x94` from a saved game's physics
    /// chunk). Only before the first step, like [`World::resume_clock`].
    pub fn resume_game_clock(&mut self, milliseconds: f32) {
        assert!(self.units().is_empty(), "before any unit is placed");
        self.clock = Clock::at(milliseconds);
        self.area_beat = self.area_beat_of_clock();
        assert_eq!(self.clock.milliseconds().to_bits(), milliseconds.to_bits());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keypad steps by 0.5 between 0.5 and 2.5 (`EEUIEMGChangeGameSpeed`), and at either
    /// end sends the speed unchanged; the command makes it the world's on every peer.
    #[test]
    fn the_keypad_steps_within_the_range() {
        let table = SpeedTable::DEFAULT;
        assert_eq!(table.keypad_speed(1.5, true), 2.0);
        assert_eq!(table.keypad_speed(2.5, true), 2.5, "no faster than the fastest");
        assert_eq!(table.keypad_speed(1.0, false), 0.5);
        assert_eq!(table.keypad_speed(0.5, false), 0.5, "no slower than the slowest");
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let speed = table.keypad_speed(world.speed(), true).to_bits();
        let action = crate::command::Action::GameSpeed { speed };
        world.submit(crate::command::Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert_eq!(world.speed(), 1.5, "applied among the tick's commands");
        assert_eq!(world.now_milliseconds(), 75, "and this tick already covers 75 ms");
        let action = crate::command::Action::GameSpeed { speed: 0 };
        world.submit(crate::command::Command { tick: 1, player: 1, sequence: 1, action }).unwrap();
        world.step();
        assert_eq!(world.speed(), 1.5, "a speed no step takes is left alone");
    }

    /// The lobby's four settings read the two rows as `CreateGame` does, and an unknown one
    /// falls to the default.
    #[test]
    fn settings_read_rows_81_and_82() {
        let rows = [[1.0, 1.5], [2.0, 2.5]];
        let speeds = [0, 1, 2, 3, 7].map(|setting| speed_of_setting(setting, rows));
        assert_eq!(speeds, [1.0, 1.5, 2.0, 2.5, 1.5]);
    }

    /// What counts game time follows the speed: at 1.5 a tick moves the sun half as far again
    /// (`EEPhysics+0x8c`), the statistics' clock is the game clock, and the Temple of Zeus's
    /// countdown runs down by the tick's 75 ms (`+0xa4`).
    #[test]
    fn the_sun_the_statistics_and_the_healing_follow_the_speed() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(2);
        let sun_after = |world: &mut World<'_>| {
            world.set_hour(6);
            world.set_day_cycle(true);
            world.step();
            world.sun()
        };
        let standard = sun_after(&mut world);
        world.set_speed(1.5);
        let faster = sun_after(&mut world);
        assert!((faster / standard - 1.5).abs() < 1.0e-5, "{faster} and {standard}");
        assert_eq!(world.game_milliseconds(), 50 + 75, "the game clock");
        world.wonder_powers[1].heal_set = 5;
        world.wonder_powers[1].heal_milliseconds = 200;
        world.step();
        assert_eq!(world.wonder_powers[1].heal_milliseconds, 125, "75 ms off");
    }

    /// A world starts at the standard step; at speed 1.5 each tick advances the game clock
    /// 75 ms, and the 2000 ms beat falls when the clock reaches 2000 after 26 ticks at 75 ms.
    #[test]
    fn the_clock_follows_the_speed() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        assert_eq!(*world.time_step(), Step::STANDARD);
        world.step();
        assert_eq!(world.now_milliseconds(), 50);
        world.set_speed(1.5);
        assert_eq!(world.step_milliseconds(), 75);
        let mut beats = 0;
        for _ in 0..26 {
            let before = world.area_beat();
            world.step();
            beats += u32::from(world.area_beat() < before);
        }
        assert_eq!(world.now_milliseconds(), 2000, "50 + 26 · 75");
        assert_eq!((beats, world.area_beat()), (1, 0.0), "the beat fell at 2000, taking it off");
        world.step();
        assert_eq!(world.area_beat(), 75.0, "and counts on");
        assert_eq!(world.speed_delay(10_000.0), 15_000, "the region upkeep's delay");
        world.set_rate(crate::time::whole_rate(30));
        assert_eq!(world.step_milliseconds(), 52, "1000 · 1.5 / 29, rate 30 losing a tick");
        world.set_speed(1.0);
        assert_eq!(world.step_milliseconds(), 34, "34 ms ticks");
    }
}
