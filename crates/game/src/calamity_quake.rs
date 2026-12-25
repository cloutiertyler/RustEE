//! The earthquake's cracks and camera shake as the simulation keeps them (`EECCEarthquake`,
//! `notes/calamities.md` 4.2): each comes from synchronized draws, so every peer makes them, and
//! the world keeps what they drew for the view to show.
//!
//! - **The cracks** (`EECCEarthquake::LayCracks_004aa0af`, laid once as the first shock arrives):
//!   a transformation made fresh (the identity), the step `2π / count` stored; for each crack,
//!   a draw for its length, `(draw − 0.5) + R` on the stack and stored (`R` the first graphic's
//!   radius, the class's `+0x48`), and a draw for its turn, `(draw × 0.5 − 0.25) × step + step`
//!   on the stack, by which the transformation is rotated (`GETransformation::Rotate`, composed
//!   before the turns so far, so the cracks fan round the point); `(0, length, 0)` through it is
//!   the crack's reach, and the crack runs from the quake's point to the point plus that reach
//!   (`EECCEarthquake::CreateCrack` 004aa2c9, the first graphic sent between them,
//!   `FUN_004fbc68`).
//! - **The shake** (`EECCEarthquake::ShakeCamera_004aa52e`, every `Update` from the cast, before
//!   or after the first shock): its accumulator (the instance's `+0x5c`, 0 from `Reset`
//!   004a7d2d) takes the tick in seconds (`ms × 0.001`, stored); once past the period
//!   (`+0x4c`, `1 / record 0xc0` stored: 1/20 s) the period comes off once and one draw gives
//!   the shake's direction, `draw × 2π − π` stored. At 50 ms ticks the first tick is exactly one
//!   period, not past it, so the first shake comes on the second tick and one each tick after.
//!   The camera's offset from the direction (its strength from the camera's distance) is the
//!   view's (`notes/calamities.md` 4.2).
//!
//! **[gap]** `FUN_004fbc68` returns its graphic's slot `0x30`, and LayCracks stops at the first
//! crack whose graphic answers nonzero; the port lays every crack, as the draws were measured.

use crate::calamity::{Calamity, Class};
use crate::scalar::X87;
use crate::world::World;

/// The most cracks an earthquake keeps for the view (the user's data lays 6); the draws are
/// made for every crack its class has.
pub const CRACKS_MAX: usize = 16;
/// The original's 2π (`DAT_00828018`) and π (`DAT_00828020`).
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
const PI: f32 = f32::from_bits(0x4049_0fdb);
/// The length draw's offset and the turn draw's scale (0.5, `DAT_00824ad0`) and offset (0.25,
/// `DAT_00825450`).
const HALF: f32 = 0.5;
const QUARTER: f32 = 0.25;
/// No shake drawn yet.
pub const NEVER: u32 = u32::MAX;

const _: () = assert!(CRACKS_MAX <= u8::MAX as usize, "a count fits a byte");
const _: () = assert!(TWO_PI == core::f32::consts::TAU && PI == core::f32::consts::PI);

/// What an earthquake keeps of its draws for the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quake {
    /// Each crack's far end; it starts at the quake's point.
    pub cracks: [(f32, f32); CRACKS_MAX],
    pub crack_count: u8,
    /// The shake's accumulator in seconds (`+0x5c`).
    pub shake: f32,
    /// The last shake's direction in radians, and the calamity's elapsed milliseconds when it
    /// was drawn ([`NEVER`] before the first).
    pub angle: f32,
    pub shaken_at: u32,
}

impl Quake {
    /// Before the cast's first tick: no cracks, no shake.
    pub const NONE: Quake = Quake {
        cracks: [(0.0, 0.0); CRACKS_MAX],
        crack_count: 0,
        shake: 0.0,
        angle: 0.0,
        shaken_at: NEVER,
    };

    /// The cracks laid, each from the quake's point to its far end.
    pub fn cracks(&self) -> &[(f32, f32)] {
        assert!(usize::from(self.crack_count) <= CRACKS_MAX, "a bounded list");
        assert!(self.shake >= 0.0, "the accumulator only gains and loses a period below it");
        &self.cracks[..usize::from(self.crack_count)]
    }
}

/// The shake's period in seconds from its record's shakes a second (0xc0): `1 / n` stored, as
/// `EECCEarthquake::InitializeFromData` (004aa312) keeps it in `+0x4c`; none for no shakes.
pub fn shake_period(shakes_per_second: i32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a record's small count")]
    let period = if shakes_per_second == 0 {
        f32::INFINITY
    } else {
        (X87::load(1.0) / shakes_per_second as f32).store()
    };
    assert!(!period.is_nan(), "a period");
    assert!(shakes_per_second != 0 || period.is_infinite(), "no shakes, never");
    period
}

/// Crack `n`'s length and turn from its two draws (`LayCracks_004aa0af`), `radius` the class's
/// `+0x48` and `step` its stored `2π / count`. Each draw is used as `URandom::Generate` leaves it
/// on the stack, unstored (`fsub` at 004aa13e, `fmul` at 004aa164), and only the result stored.
fn crack_draws((length_draw, turn_draw): (X87, X87), radius: f32, step: f32) -> (f32, f32) {
    let length = ((length_draw - HALF) + radius).store();
    let turn = ((turn_draw * HALF - QUARTER) * step + step).store();
    assert!(length.is_finite() && turn.is_finite(), "finite draws");
    assert!(turn >= 0.0, "a turn forward: three quarters of a step at least");
    (length, turn)
}

impl World<'_> {
    /// Lays `calamity`'s cracks (`LayCracks_004aa0af`): two draws each, in order, and each
    /// crack's far end kept.
    pub(crate) fn lay_cracks(&mut self, calamity: &mut Calamity, class: &Class) {
        let count = class.cracks.min(64);
        if count == 0 {
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "at most 64")]
        let step = (X87::load(TWO_PI) / count as f32).store();
        let mut orientation = [[1.0f32, 0.0], [0.0, 1.0]];
        let mut kept = 0;
        for _ in 0..count {
            let length_draw = self.random_quotient();
            let turn_draw = self.random_quotient();
            let (length, turn) = crack_draws((length_draw, turn_draw), class.radius, step);
            orientation = crate::stalking::rotate(orientation, turn);
            // `Apply` of (0, length, 0), as the circle's members are placed.
            let reach_x = (X87::load(length) * orientation[0][1]).store();
            let reach_y = (X87::load(length) * orientation[1][1]).store();
            if kept < CRACKS_MAX {
                calamity.quake.cracks[kept] = (calamity.x + reach_x, calamity.y + reach_y);
                kept += 1;
            }
        }
        calamity.quake.crack_count = u8::try_from(kept).expect("bounded");
        assert!(kept <= CRACKS_MAX, "a bounded list");
        assert!(kept == CRACKS_MAX || kept == crate::map::index(count), "every crack kept");
    }

    /// One tick of `calamity`'s shake (`ShakeCamera_004aa52e`): the tick's `seconds` into its
    /// accumulator, the sum on the stack, and a draw for its direction when it passes the
    /// period, which comes off before the rest is stored.
    pub(crate) fn quake_shake(&mut self, calamity: &mut Calamity, class: &Class, seconds: f32) {
        let mut shake = X87::load(calamity.quake.shake) + seconds;
        if shake > class.shake_period {
            shake = shake - class.shake_period;
            // The draw is used unstored, as `URandom::Generate` leaves it (`fmul` at 004aa56d).
            let drawn = self.random_quotient();
            calamity.quake.angle = (drawn * TWO_PI - PI).store();
            calamity.quake.shaken_at = calamity.elapsed_milliseconds();
        }
        calamity.quake.shake = shake.store();
        assert!(calamity.quake.angle.abs() <= PI, "a direction");
        assert!(calamity.quake.shake.is_finite(), "a bounded accumulator");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    /// A crack's draws (`LayCracks_004aa0af`): the length is the radius give or take half a
    /// tile, the turn three quarters to five quarters of the step; a draw of 0.5 for both is
    /// the radius and exactly one step.
    #[test]
    fn a_crack_is_the_radius_long_and_a_step_round() {
        let step = (X87::load(TWO_PI) / 6.0).store();
        let (half, none) = (X87::load(0.5), X87::load(0.0));
        assert_eq!(crack_draws((half, half), 7.0, step), (7.0, step));
        let (short, least) = crack_draws((none, none), 7.0, step);
        assert_eq!(short, 6.5);
        assert_eq!(least, (X87::load(-QUARTER) * step + step).store());
        assert!(least < step && least > 0.7 * step, "three quarters of a step");
    }

    /// Six cracks take twelve draws, each a length then a turn, and fan out round the point:
    /// each within half a tile of the radius from it, each turned further than the last.
    #[test]
    fn cracks_take_two_draws_each_and_fan_round_the_point() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let class = Class { cracks: 6, radius: 7.0, ..Class::default() };
        let mut quake = Calamity { x: 20.5, y: 20.5, ..Calamity::default() };
        let mut expected = world.random;
        let draws: std::vec::Vec<f32> = (0..12).map(|_| expected.generate()).collect();
        world.lay_cracks(&mut quake, &class);
        assert_eq!(world.random, expected, "twelve draws");
        assert_eq!(quake.quake.cracks().len(), 6);
        let mut last = -1.0f32;
        for (n, &(x, y)) in quake.quake.cracks().iter().enumerate() {
            let (dx, dy) = (x - 20.5, y - 20.5);
            let length = (dx * dx + dy * dy).sqrt();
            let drawn = draws[2 * n] - 0.5 + 7.0;
            assert!((length - drawn).abs() < 1.0e-3, "crack {n}: {length} against {drawn}");
            // The reach is `(0, length)` turned: its angle from +y, counterclockwise.
            let mut angle = (-dx).atan2(dy);
            if angle < last {
                angle += core::f32::consts::TAU;
            }
            assert!(angle > last, "crack {n} turned further");
            last = angle;
        }
    }

    /// The shake's accumulator gains 0.05 s a tick: the first tick is exactly the period, not
    /// past it, so it draws nothing; every later tick draws once, the direction kept.
    #[test]
    fn the_shake_draws_from_the_second_tick() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let class = Class { shake_period: shake_period(20), ..Class::default() };
        let mut quake = Calamity::default();
        let before = world.random;
        quake.elapsed = 50.0;
        world.quake_shake(&mut quake, &class, 0.05);
        assert_eq!(world.random, before, "no draw on the first tick");
        assert_eq!(quake.quake.shaken_at, NEVER);
        for tick in 2..5u32 {
            let mut expected = world.random;
            let drawn = expected.quotient();
            quake.advance(50.0);
            world.quake_shake(&mut quake, &class, 0.05);
            assert_eq!(world.random, expected, "one draw on tick {tick}");
            assert_eq!(quake.quake.shaken_at, 50 * tick);
            assert_eq!(quake.quake.angle, (drawn * TWO_PI - PI).store());
        }
    }

    /// The shake's period is `1 / n` stored, and none without shakes.
    #[test]
    fn the_shake_period_is_a_twentieth() {
        assert_eq!(shake_period(20), 0.05);
        assert_eq!(shake_period(20).to_bits(), 0.05f32.to_bits());
        assert!(shake_period(0).is_infinite());
    }

    /// The crack and shake draws are used as `URandom::Generate` leaves them, unstored: over the
    /// generator's states from one seed, find a state where rounding the draw to `f32` first
    /// would give another length, turn or angle, and check the world gives the unstored one.
    #[test]
    fn quake_draws_are_used_unstored() {
        use rts_engine::random::Random;
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let step = (X87::load(TWO_PI) / 1.0).store();
        let class = Class { cracks: 1, radius: 7.0, shake_period: 0.01, ..Class::default() };
        // One crack's far end from its two draws, as `lay_cracks` places it.
        let end = |draws: (X87, X87)| {
            let (length, turn) = crack_draws(draws, 7.0, step);
            let turned = crate::stalking::rotate([[1.0, 0.0], [0.0, 1.0]], turn);
            let reach = (X87::load(length) * turned[0][1], X87::load(length) * turned[1][1]);
            (20.5 + reach.0.store(), 20.5 + reach.1.store())
        };
        let mut probe = Random::with_state(world.random.state());
        let (mut cracks_split, mut shake_split) = (false, false);
        for _ in 0..65_536 {
            let state = probe.state();
            let (mut stored, mut unstored) = (probe, probe);
            let pair = (stored.generate(), stored.generate());
            let rounded = end((X87::load(pair.0), X87::load(pair.1)));
            let exact = end((unstored.quotient(), unstored.quotient()));
            if !cracks_split && rounded != exact {
                cracks_split = true;
                world.random = Random::with_state(state);
                let mut quake = Calamity { x: 20.5, y: 20.5, ..Calamity::default() };
                world.lay_cracks(&mut quake, &class);
                assert_eq!(quake.quake.cracks()[0], exact, "the unstored draws' crack");
            }
            let mut one = probe;
            let angle_rounded = (X87::load(one.generate()) * TWO_PI - PI).store();
            let mut two = probe;
            let angle_exact = (two.quotient() * TWO_PI - PI).store();
            if !shake_split && angle_rounded != angle_exact {
                shake_split = true;
                world.random = Random::with_state(state);
                let mut quake = Calamity::default();
                world.quake_shake(&mut quake, &class, 0.05);
                assert_eq!(quake.quake.angle, angle_exact, "the unstored angle");
                assert_ne!(quake.quake.angle, angle_rounded, "not the stored one");
            }
            probe.next_in_series();
        }
        assert!(cracks_split && shake_split, "the search found both cases");
    }
}
