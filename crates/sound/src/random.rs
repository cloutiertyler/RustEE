//! The sound managers' own random numbers: `URandom` (lle:10002117) with the constants the
//! original's `SESoundManager`, `EEAmbientSoundManager` and `EEMusicManager` constructors store
//! (multiplier 0x343fd, increment 0x269ec3, modulus 2³¹, `notes/sound.md` 4) **[sure]**. A draw
//! is the new state over the modulus, as a float. The ambient and music managers seed it from
//! the clock; it never touches the simulation's synchronized generator, so sound cannot change
//! a checksum.

const MULTIPLIER: u32 = 0x343fd;
const INCREMENT: u32 = 0x0026_9ec3;
const MASK: u32 = 0x7fff_ffff;
/// The modulus, 2³¹, as the divisor of a draw.
const MODULUS: f64 = 2_147_483_648.0;

/// A generator for presentation only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Random {
    state: u32,
}

impl Random {
    pub fn new(seed: u32) -> Random {
        let random = Random { state: seed & MASK };
        assert!(random.state <= MASK, "within the modulus");
        assert_eq!(random.state, seed & MASK, "seeded as given");
        random
    }

    /// The next draw in `[0, 1]` (`URandom::Generate`): the state over the modulus, divided
    /// exactly and rounded once to a float, so a state within half a float's step of the
    /// modulus gives 1.
    pub fn unit(&mut self) -> f32 {
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT) & MASK;
        #[allow(clippy::cast_possible_truncation, reason = "the draw is a float")]
        let share = (f64::from(self.state) / MODULUS) as f32;
        assert!((0.0..=1.0).contains(&share), "a share of the modulus");
        assert!(self.state <= MASK, "within the modulus");
        share
    }

    /// A draw in `[low, high]` (`FUN_0051a9a3`, `URandom::Generate(float, float)`):
    /// `(high − low) × draw + low`, rounded to a float once.
    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        assert!(low <= high, "an ordered range");
        let draw = f64::from(self.unit());
        #[allow(clippy::cast_possible_truncation, reason = "the result is a float")]
        let drawn = ((f64::from(high) - f64::from(low)) * draw + f64::from(low)) as f32;
        assert!(drawn >= low, "not below the range");
        assert!(drawn <= high, "not above the range");
        drawn
    }

    /// A whole number in `[low, high]` (`FUN_0051a9bd`): the draw times the `high + 1 − low`
    /// numbers, plus `low`, truncated; the one draw reaching `high + 1` gives `high`.
    pub fn whole_between(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "an ordered range");
        let draw = f64::from(self.unit());
        let count = f64::from(high) + 1.0 - f64::from(low);
        #[allow(clippy::cast_possible_truncation, reason = "within low..=high + 1")]
        let drawn = (draw * count + f64::from(low)) as i32;
        let drawn = if drawn == high.saturating_add(1) { high } else { drawn };
        assert!(drawn >= low, "not below the range");
        assert!(drawn <= high, "not above the range");
        drawn
    }

    /// A whole number in `[0, count)`.
    pub fn below(&mut self, count: u32) -> u32 {
        assert!(count > 0, "a range with members");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "below count")]
        let drawn = ((f64::from(self.unit()) * f64::from(count)) as u32).min(count - 1);
        assert!(drawn < count, "inside the range");
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::Random;

    /// The generator's first states from seed 1 are the constants' own arithmetic, and a draw
    /// is the state over 2³¹: 0x343fd + 0x269ec3 = 0x29e2c0 the first time. The ranged draws
    /// scale the same draw: a range's ends hold, and the whole-number draw of a full draw is
    /// pulled back to the range's top.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the draws are floats")]
    fn draws_follow_the_constants() {
        let mut random = Random::new(1);
        let first = random.unit();
        assert_eq!(first, (f64::from(0x0029_e2c0u32) / 2_147_483_648.0) as f32);
        let mut again = Random::new(1);
        assert_eq!(again.between(2.0, 4.0), 2.0 + 2.0 * first, "the same draw, scaled");
        let mut whole = Random::new(1);
        let expected = 100 + (f64::from(first) * 10_001.0) as i32;
        assert_eq!(whole.whole_between(100, 10_100), expected, "truncated, from the low end");
        // 0x343fd × 0x67bd_c4ec + 0x269ec3 is 0x7fff_ffff modulo 2³¹: a draw that rounds to 1.
        let mut top = Random::new(0x67bd_c4ec);
        let mut copy = top;
        assert_eq!(top.unit(), 1.0, "the top state rounds to one");
        assert_eq!(copy.whole_between(3, 9), 9, "and a whole draw of it is the top");
    }
}
