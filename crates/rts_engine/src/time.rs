//! Simulation time: whole ticks, and the physics step that says how much game time each covers.
//!
//! A physics tick lasts `1000 · speed / rate` game milliseconds ([`Step`]): the original derives
//! it from the rate each communications tick sets and the game speed, so it is 50 ms only at
//! rate 20 and speed 1.0, the port's default ([`Step::STANDARD`]). The game clock ([`Clock`])
//! sums the steps in `f32`, as the original does.
//!
//! The databases give durations in milliseconds (build times, reload times, effect lifetimes),
//! and the units' timers count them down by the step's milliseconds, not in ticks.

pub const TICK_MILLISECONDS: u32 = 50;
pub const TICKS_PER_SECOND: u32 = 1000 / TICK_MILLISECONDS;
/// The longest game the simulation accepts: about 99 days. Ticks are `u32` and never wrap.
pub const TICK_MAX: u32 = u32::MAX / 2;

const _: () = assert!(1000 % TICK_MILLISECONDS == 0);
const _: () = assert!(TICKS_PER_SECOND * TICK_MILLISECONDS == 1000);

/// A duration in milliseconds as whole ticks, rounding up so nothing finishes early.
pub fn ticks_from_milliseconds(milliseconds: u32) -> u32 {
    let ticks = milliseconds.div_ceil(TICK_MILLISECONDS);
    assert!(u64::from(ticks) * u64::from(TICK_MILLISECONDS) >= u64::from(milliseconds));
    assert!(
        ticks == 0 || u64::from(ticks - 1) * u64::from(TICK_MILLISECONDS) < u64::from(milliseconds)
    );
    ticks
}

/// The whole physics ticks a second the port runs at by default, and the game speed 1.0: with
/// them a physics tick is exactly [`TICK_MILLISECONDS`] of game time.
pub const RATE_STANDARD: u32 = 20;
/// The game speed of the lobby's first setting (`dbworld` row 0x51's first value).
pub const SPEED_STANDARD: f32 = 1.0;
/// The fewest and most whole ticks a second a step accepts: a communications tick's rate byte
/// gives at most 255, and 0 would divide by zero in the original.
pub const RATE_MIN: u32 = 1;
pub const RATE_MAX: u32 = 255;
/// The slowest and fastest game speeds a step accepts. Start Cinematic sets 0.1 to 25.6, the
/// lobby 1.0 to 2.5, and the keypad steps within `dbworld` row 43 (0.5 to 2.5).
pub const SPEED_MIN: f32 = 0.05;
pub const SPEED_MAX: f32 = 32.0;

/// The physics step: how much game time one physics tick covers, as `EEPhysics::SetTimeStep`
/// (005476c1) derives it from the whole ticks a second (`RTSPhysics+0x58`) and the game speed
/// (`DAT_009183c0`). Every mover integrates with [`Step::seconds`]; timers count down by
/// [`Step::milliseconds`] or [`Step::milliseconds_rounded`] (`notes/world.md` 6.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// Whole physics ticks a real second (`+0x58`).
    pub rate: u32,
    /// The game speed (`DAT_009183c0`).
    pub speed: f32,
    /// Physics ticks a game second, `rate / speed` (`+0x88`).
    pub ticks_per_second: f32,
    /// Game seconds a physics tick, its reciprocal (`+0x8c`): every mover's `dt`.
    pub seconds: f32,
    /// Game milliseconds a physics tick (`+0x98`): the game clock's step.
    pub milliseconds: f32,
    /// The same rounded to the nearest whole millisecond, ties to even (`+0xa4`): the step of
    /// the units' integer timers.
    pub milliseconds_rounded: i32,
}

impl Step {
    /// The port's default: 20 ticks a second at speed 1.0, a step of exactly 50 ms.
    pub const STANDARD: Step = Step {
        rate: RATE_STANDARD,
        speed: SPEED_STANDARD,
        ticks_per_second: 20.0,
        seconds: 0.05,
        milliseconds: 50.0,
        milliseconds_rounded: 50,
    };

    /// `EEPhysics::SetTimeStep` (005476c1): `fild` the rate, divide by the speed, `fst` the
    /// quotient to `+0x88` and keep it on the stack; `fld1`, divide by it, `fst` to `+0x8c` and
    /// keep it; multiply by 1000.0 (`DAT_008265c4`), `fst` to `+0x98`; then store that once
    /// more and `fistp` the `f32` to `+0xa4`. The stack holds 53 bits (`notes/parity.md` 8.1),
    /// so each `f32` is rounded once from a double that was itself rounded once.
    pub fn new(rate: u32, speed: f32) -> Step {
        assert!((RATE_MIN..=RATE_MAX).contains(&rate), "a rate the original accepts");
        assert!((SPEED_MIN..=SPEED_MAX).contains(&speed), "a speed the game sets");
        let quotient = f64::from(rate) / f64::from(speed);
        let seconds = 1.0 / quotient;
        let milliseconds = seconds * 1000.0;
        #[allow(clippy::cast_possible_truncation, reason = "fst dword rounds to f32")]
        let (ticks_per_second, seconds, milliseconds) =
            (quotient as f32, seconds as f32, milliseconds as f32);
        let milliseconds_rounded = crate::scalar::round_ties_even(milliseconds);
        assert!(milliseconds > 0.0 && seconds > 0.0, "time runs forward");
        assert!(milliseconds_rounded >= 0, "a step of at most seconds");
        Step { rate, speed, ticks_per_second, seconds, milliseconds, milliseconds_rounded }
    }

    /// The same step at another speed, as the speed's listener (`EEWorld` slot 11, 00531d18,
    /// a jump to `SetTimeStep`) recomputes it whenever the speed changes.
    #[must_use]
    pub fn with_speed(self, speed: f32) -> Step {
        let step = Step::new(self.rate, speed);
        assert_eq!(step.rate, self.rate, "the rate is kept");
        step
    }

    /// The same step at another rate, as a communications tick sets it (`RTSPhysics::SetRate`
    /// 00553663, which ends in `SetTimeStep`).
    #[must_use]
    pub fn with_rate(self, rate: u32) -> Step {
        let step = Step::new(rate, self.speed);
        assert_eq!(step.speed.to_bits(), self.speed.to_bits(), "the speed is kept");
        step
    }
}

/// The whole ticks a second a communications tick's rate byte gives (`RTSPhysics::SetRate`
/// 00553663): the tick's length `1.0f / rate` is passed as an `f32`, its reciprocal is stored
/// as an `f32` (`fdiv`, `fstp dword`), and `+0x58` becomes the floor of that, which is `rate - 1` for some rates (7, 13 to
/// 15, 26, 28, 30, ...; `notes/network_messages.md` 6.4).
pub fn whole_rate(rate: u8) -> u32 {
    assert!(rate > 0, "rate 0 divides by zero in the original");
    #[allow(clippy::cast_possible_truncation, reason = "the f32 argument")]
    let length = (1.0 / f64::from(rate)) as f32;
    #[allow(clippy::cast_possible_truncation, reason = "fstp dword")]
    let reciprocal = (1.0 / f64::from(length)) as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "1 to 255")]
    let whole = reciprocal as u32; // Positive, so truncation is the floor.
    assert!(whole <= u32::from(rate), "never more than the byte");
    assert!(whole + 1 >= u32::from(rate), "at most one less");
    whole
}

/// The game clock (`EEPhysics+0x94`): game milliseconds as an `f32`, advanced by the step's
/// `+0x98` before each physics tick, and the integer clock `+0xd0` every timer and stamp reads
/// (`EEPhysics::Update` 00546c63). The integer is `_ftol` of the sum while it is still on the
/// x87 stack (`fadd`, `fst dword` to `+0x94`, `call _ftol`: 00546cd7 to 00546cdb), so where
/// rounding to `f32` lifts the sum onto a whole millisecond the integer is the one before: at
/// rate 44 and speed 1.5 the eleventh tick stores 375.0 and reads 374. A step of a whole
/// number of milliseconds shows it only past 2^24 ms (4.7 hours), where an `f32` skips some.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    milliseconds: f32,
    now: u32,
}

/// The largest clock the simulation accepts: about 46 days, so the integer clock fits a `u32`.
pub const CLOCK_MILLISECONDS_MAX: f32 = 4.0e9;

impl Clock {
    /// A clock at `milliseconds`, as a saved game restores `+0x94`, with `+0xd0` the truncation
    /// of the `f32` read (`EEPhysics::Restore` 0054664b).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
    pub fn at(milliseconds: f32) -> Clock {
        assert!(milliseconds.is_finite(), "a clock that reads");
        assert!((0.0..CLOCK_MILLISECONDS_MAX).contains(&milliseconds), "a time play reaches");
        Clock { milliseconds, now: milliseconds as u32 }
    }

    /// `+0x94`.
    pub fn milliseconds(self) -> f32 {
        assert!(self.milliseconds >= 0.0);
        self.milliseconds
    }

    /// `+0xd0`: the whole milliseconds the last step's sum reached.
    #[allow(clippy::cast_precision_loss, reason = "the rounding is what is compared")]
    pub fn now(self) -> u32 {
        // Rounding keeps order, so the whole milliseconds rounded are at most the sum rounded.
        // Unrounded they can be past it: from 2^24 ms (4.7 hours) an `f32` skips some.
        assert!(self.now as f32 <= self.milliseconds, "toward zero");
        self.now
    }

    /// `+0x94 = +0x98 + +0x94`, one `f32` sum, and `+0xd0` the same sum truncated before it is
    /// rounded. The stack holds 53 bits, as `f64` does.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
    pub fn advance(&mut self, step: &Step) {
        let before = self.milliseconds;
        let sum = f64::from(step.milliseconds) + f64::from(before);
        self.milliseconds = sum as f32;
        self.now = sum as u32;
        assert!(self.milliseconds >= before, "time runs forward");
        assert!(self.milliseconds < CLOCK_MILLISECONDS_MAX, "games end long before");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every speed the original's own controls can give is in the range, at every rate a
    /// communications tick carries: the lobby's settings (1.0 to 2.5 by a half, `CreateGame`
    /// 0052599b, whose switch takes any other setting as the second), the keypad's (0.5 to 2.5),
    /// and a Start Cinematic's 256 (`(n + 1) / 10`, 005ad29b), which a game saved during the
    /// cinematic carries in its file. Each step is `1000 · speed / rate` within a rounding.
    #[test]
    fn every_speed_the_original_sets_makes_a_step() {
        let halves = (1..=5u8).map(|n| f32::from(n) * 0.5);
        let cinematic = (0..=255u8).map(|n| f32::from(n) * 0.1 + 0.1);
        for speed in halves.chain(cinematic) {
            assert!((SPEED_MIN..=SPEED_MAX).contains(&speed), "{speed}");
            for rate in RATE_MIN..=RATE_MAX {
                let step = Step::new(rate, speed);
                let exact = 1000.0 * f64::from(speed) / f64::from(rate);
                let error = (f64::from(step.milliseconds) - exact).abs();
                assert!(error <= exact * 1.0e-6, "{speed} at {rate}");
            }
        }
    }

    /// The standard step is what `SetTimeStep` gives for rate 20 at speed 1.0, bit for bit,
    /// so a game at speed 1.0 runs the same ticks it always did.
    #[test]
    fn the_standard_step_is_set_time_step_at_rate_20_and_speed_1() {
        let step = Step::new(20, 1.0);
        assert_eq!(step, Step::STANDARD);
        assert_eq!(step.seconds.to_bits(), 0.05f32.to_bits());
        assert_eq!(step.milliseconds.to_bits(), 50.0f32.to_bits());
        assert_eq!(f64::from(Step::STANDARD.milliseconds), f64::from(TICK_MILLISECONDS));
    }

    /// Speed 1.5 (the Learning Campaign's world chunk) at rate 20 makes 75 ms ticks; at the
    /// original host's rate 120 (119 whole) the step is not a whole millisecond.
    #[test]
    fn faster_speeds_lengthen_the_step() {
        let step = Step::new(20, 1.5);
        assert_eq!(step.milliseconds_rounded, 75);
        assert!((step.milliseconds - 75.0).abs() < 1.0e-4);
        assert_eq!(step.ticks_per_second.to_bits(), (20.0f32 / 1.5).to_bits());
        let host = Step::new(whole_rate(120), 1.5);
        assert_eq!(host.rate, 119);
        assert_eq!(host.milliseconds_rounded, 13);
        assert_eq!(Step::STANDARD.with_speed(2.0).milliseconds.to_bits(), 100.0f32.to_bits());
        assert_eq!(Step::STANDARD.with_rate(40).with_speed(2.0), Step::new(40, 2.0));
    }

    /// The rates `notes/network_messages.md` 6.4 lists as giving one tick fewer.
    #[test]
    fn some_rates_lose_a_whole_tick() {
        assert_eq!(whole_rate(20), 20);
        assert_eq!(whole_rate(40), 40);
        for rate in [7u8, 13, 14, 15, 26, 28, 30, 52, 56, 60, 63, 95, 104, 105, 112, 117, 119] {
            assert_eq!(whole_rate(rate), u32::from(rate) - 1, "rate {rate}");
        }
        assert_eq!(whole_rate(120), 119);
    }

    /// The clock adds the step as one `f32` sum and reads truncated: at 50 ms it is exact,
    /// at 75.000_002 ms the integer clock lags the sum.
    #[test]
    fn the_clock_sums_in_f32_and_truncates() {
        let mut clock = Clock::default();
        for _ in 0..1000 {
            clock.advance(&Step::STANDARD);
        }
        assert_eq!(clock.now(), 50_000);
        let mut fast = Clock::at(0.0);
        let step = Step::new(30, 1.5);
        assert_eq!(step.rate, 30);
        fast.advance(&step);
        assert_eq!(fast.now(), 50);
        assert_eq!(Clock::at(99.9).now(), 99);
    }

    /// `EEPhysics::Update`'s integer clock comes from the sum before it is rounded. The host's
    /// own rates (44 for a fast machine, `TuneForSlowCPU`) make steps that show it: the values
    /// here are the two instructions' by hand (`fst` and `_ftol` of 340.909.. + 34.0909..).
    /// Steps of whole milliseconds never do, which is why no recording at rate 20 could tell.
    #[test]
    fn the_integer_clock_is_taken_before_the_rounding() {
        let mut clock = Clock::default();
        let step = Step::new(whole_rate(44), 1.5);
        for _ in 0..11 {
            clock.advance(&step);
        }
        assert_eq!((clock.milliseconds().to_bits(), clock.now()), (375.0f32.to_bits(), 374));
        assert_eq!(Clock::at(clock.milliseconds()).now(), 375, "a file holds only the f32");
        for (rate, speed) in [(20, 1.0), (20, 1.5), (20, 2.5), (100, 1.5), (125, 1.0)] {
            let mut clock = Clock::default();
            let step = Step::new(rate, speed);
            for _ in 0..20_000 {
                clock.advance(&step);
                assert_eq!(f64::from(clock.now()), f64::from(clock.milliseconds()), "whole");
            }
        }
    }

    /// Past 2^24 ms an `f32` holds only every other whole millisecond, so the stored clock can
    /// round below the integer one, at any rate whose step is an odd number of milliseconds.
    /// Saved games reach this age.
    #[test]
    fn a_clock_of_hours_rounds_below_its_whole_milliseconds() {
        let step = Step::new(20, 1.5);
        assert_eq!(step.milliseconds.to_bits(), 75.0f32.to_bits());
        let mut clock = Clock::at(16_777_218.0);
        clock.advance(&step);
        assert_eq!(clock.now(), 16_777_293, "the sum on the stack");
        assert_eq!(clock.milliseconds().to_bits(), 16_777_292.0f32.to_bits(), "to even");
        assert_eq!(Clock::at(clock.milliseconds()).now(), 16_777_292, "what a file holds");
    }

    #[test]
    fn durations_round_up_to_whole_ticks() {
        assert_eq!(ticks_from_milliseconds(0), 0);
        assert_eq!(ticks_from_milliseconds(1), 1);
        assert_eq!(ticks_from_milliseconds(50), 1);
        assert_eq!(ticks_from_milliseconds(51), 2);
        assert_eq!(ticks_from_milliseconds(30_000), 600);
    }
}
