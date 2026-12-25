//! The engine's `URandom` (`Low-Level Engine.dll`: `URandom::URandom` 100020cc, `Generate`
//! 10002117, `Generate(lo, hi)` 10002148, `NextInSeries` 10002167, `URandomIntegers::Generate`
//! 10002196; `notes/random_maps.md` 2.3, `notes/parity.md` 5.4): a linear congruential
//! generator modulo 2^31.
//!
//! One of them is the simulation's synchronized generator (`EEPhysics + 0x18`): part of the
//! state, seeded at game start, saved, checksummed, and advanced only by the simulation, so peers
//! that start from one seed draw the same numbers in the same order. Random maps use three more,
//! seeded with the map seed. The range conversions here are the ones the original's callers
//! use; each says which helper it is.

/// 2^31, the generator's modulus and the divisor of its float draws.
const MODULUS: u32 = 1 << 31;
/// The multiplier and increment `URandom::URandom` stores (`0x343fd`, `0x269ec3`).
const MULTIPLIER: u32 = 214_013;
const INCREMENT: u32 = 2_531_011;

const _: () = assert!(MULTIPLIER == 0x343fd && INCREMENT == 0x269ec3);
const _: () = assert!(MULTIPLIER % 4 == 1 && INCREMENT % 2 == 1, "a full-period generator");

/// One `URandom` (or `URandomIntegers`, which draws from the same sequence).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Random {
    state: u32,
}

impl Random {
    /// A generator from `seed`; seed 0 starts at 1, as `URandom::URandom` does.
    pub fn new(seed: u32) -> Random {
        let random = Random { state: if seed == 0 { 1 } else { seed } };
        assert_ne!(random.state, 0);
        assert!(seed == 0 || random.state == seed, "other seeds are used as they are");
        random
    }

    /// A generator whose state word is `state`, exactly: what `EEMStartLoading::Execute`
    /// (004bee57) stores into the synchronized generator at game start, and what a saved game
    /// restores (`RTSPhysics::Restore` 005531fc). Unlike [`Random::new`], 0 stays 0.
    pub fn with_state(state: u32) -> Random {
        let random = Random { state };
        assert_eq!(random.state(), state);
        assert!(random.state == 0 || random == Random::new(state), "new agrees but for zero");
        random
    }

    /// Advances and returns the new state, in `0..2^31` (`NextInSeries`).
    pub fn next_in_series(&mut self) -> u32 {
        let before = self.state;
        self.state = self.state.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT) % MODULUS;
        assert!(before == 0 || self.state != before || before >= MODULUS, "the sequence moves");
        assert!(self.state < MODULUS);
        self.state
    }

    /// The next state over 2^31, in `[0, 1)`, as `URandom::Generate` (10002117) returns it:
    /// its last instruction is the `fdivp`, so the quotient leaves in `ST0` unstored, and a
    /// 31-bit state over 2^31 is exact at 53 bits. A caller that compares or computes with it
    /// before any store sees this value (`notes/parity.md` 5.4).
    pub fn quotient(&mut self) -> crate::scalar::X87 {
        let value = crate::scalar::X87::load_double(self.fraction());
        assert!((0.0..1.0).contains(&value.double()), "a fraction");
        assert!(self.state < MODULUS);
        value
    }

    /// [`Random::quotient`] stored as `f32` (`fstp dword` right after the call), for the
    /// callers that store it first. Scaling by a power of two is exact, so rounding the state to
    /// `f32` is the quotient's store; the top 64 states round to 1.0.
    pub fn generate(&mut self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "rounded to f32 as the original stores it")]
        let value = self.next_in_series() as f32 * (1.0 / MODULUS as f32);
        assert!((0.0..=1.0).contains(&value));
        assert!(value < 1.0 || self.state >= MODULUS - 64, "1.0 only by rounding the top states");
        value
    }

    /// `next_in_series() / 2^31` as the scripts' float draws use it, in `[0, 1)`.
    pub fn fraction(&mut self) -> f64 {
        let value = f64::from(self.next_in_series()) / f64::from(MODULUS);
        assert!((0.0..1.0).contains(&value));
        assert!(self.state < MODULUS);
        value
    }

    /// A float between `low` and `high`: `(high - low) · quotient() + low`
    /// (`URandom::Generate(lo, hi)` 10002148, and the game's helpers `FUN_005531a8`,
    /// `FUN_004f8c48`, `FUN_0051a9a3`). As in the original, `high` may be below `low`. The
    /// difference, product and sum are `f64` operations, as the x87 does them at 53 bits, on the
    /// unstored quotient (disassembly 10002148, 005531a8); the caller stores the result as `f32`.
    pub fn range(&mut self, low: f32, high: f32) -> f32 {
        let value = self.range_unrounded(low, high).store();
        assert!(value >= low.min(high) && value <= low.max(high), "inside the range");
        value
    }

    /// [`Random::range`] as the helpers return it, on the x87 stack, for a caller that uses it
    /// before storing it (`FUN_00495569` multiplies it and truncates the product).
    pub fn range_unrounded(&mut self, low: f32, high: f32) -> crate::scalar::X87 {
        assert!(low.is_finite() && high.is_finite(), "finite bounds");
        let drawn = self.fraction();
        let value =
            (crate::scalar::X87::load(high) - low) * crate::scalar::X87::load_double(drawn) + low;
        assert!(value >= low.min(high) && value <= low.max(high), "inside the range");
        value
    }

    /// An integer in `low..=high` (`URandomIntegers::Generate`, `lle` 10002196, disassembled):
    /// `Generate()`'s quotient as it leaves the divide, unstored (exact: a 31-bit state over
    /// 2^31), times the integer `high + 1 − low` (`fimul`), plus `low` (`fiadd`), **stored as
    /// `f32`** (`fstp dword`), then rounded to nearest even (`fistp`), with `high + 1` taken as
    /// `high`. The product and sum are exact in `f64`; only the store rounds, so a sum within
    /// half an `f32` step of a half rounds as the stored `f32` does. The map generators' frontier
    /// picks span thousands, where that store decides about one draw in two thousand.
    pub fn integer(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "a range runs upward");
        assert!(high - low < 1 << 24, "spans stay exact");
        let span = f64::from(high) + 1.0 - f64::from(low);
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original does")]
        let stored = (self.fraction() * span + f64::from(low)) as f32;
        let rounded = round_ties_even(f64::from(stored));
        let drawn = if rounded == high.wrapping_add(1) { high } else { rounded };
        assert!((low..=high).contains(&drawn));
        drawn
    }

    /// An integer in `low..=high` as the game's own helper draws it (`FUN_005531c2`, and its
    /// copies `FUN_004f8c62` and `FUN_0063323f`; disassembly 005531c2): the unstored quotient
    /// times the integer `high + 1 - low` (`fimul`), plus `low` (`fiadd`); the sum is stored as
    /// `f32` before it is rounded to an integer, so a sum within half an `f32` step of a half
    /// rounds as the stored `f32` does.
    pub fn integer_stored(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "a range runs upward");
        assert!(i64::from(high) - i64::from(low) < 1 << 24, "spans stay exact");
        let span = f64::from(high) + 1.0 - f64::from(low);
        #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original does")]
        let stored = (self.fraction() * span + f64::from(low)) as f32;
        let rounded = round_ties_even(f64::from(stored));
        let drawn = if rounded == high.wrapping_add(1) { high } else { rounded };
        assert!((low..=high).contains(&drawn), "in range: {drawn} of {low}..={high}");
        drawn
    }

    /// An integer in `low..=high` as the sparse point sets draw it
    /// (`U2DSparseArrayPointContainer::GetRandomIntegerBetween` 1005fac2, disassembled):
    /// the unstored quotient multiplied by the integer `high + 1 - low` (`fimul`), `low` added
    /// (`fiadd`) and truncated toward zero (`_ftol`, 1006207c), with `high + 1` taken as `high`.
    /// The product and sum are `f64` operations, as the x87 does them at 53 bits.
    #[allow(clippy::cast_possible_truncation, reason = "_ftol truncates toward zero; in range")]
    pub fn integer_truncated(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "a range runs upward");
        assert!(i64::from(high) - i64::from(low) < 1 << 24, "spans stay exact");
        let span = f64::from(high) + 1.0 - f64::from(low);
        let truncated = (self.fraction() * span + f64::from(low)) as i64;
        let drawn = if truncated == i64::from(high) + 1 { high } else { truncated as i32 };
        assert!((low..=high).contains(&drawn), "in range: {drawn} of {low}..={high}");
        drawn
    }

    /// The state word: what saves keep and the original's checksum adds (`URandom::GetSeed`,
    /// which returns the current state, not the starting seed).
    pub fn state(&self) -> u32 {
        self.state
    }
}

/// `value` rounded to the nearest integer, ties to even, as the x87 rounds by default. `value`
/// is small, so truncating it is exact.
pub fn round_ties_even(value: f64) -> i32 {
    assert!(value.abs() < f64::from(1 << 30), "small values only");
    #[allow(clippy::cast_possible_truncation, reason = "checked small above")]
    let truncated = value as i32;
    let floor = if f64::from(truncated) > value { truncated - 1 } else { truncated };
    let fraction = value - f64::from(floor);
    let rounded =
        if fraction > 0.5 || (fraction == 0.5 && floor % 2 != 0) { floor + 1 } else { floor };
    assert!((f64::from(rounded) - value).abs() <= 0.5);
    rounded
}

#[cfg(test)]
mod tests {
    use super::Random;

    /// The sequence from seed 1 is the Microsoft C runtime's `rand` state sequence modulo 2^31,
    /// a well-known one: 1 → 2745024 → 1210316419 → 415139642.
    #[test]
    fn the_sequence_is_the_known_one() {
        let mut random = Random::new(0);
        assert_eq!(random.next_in_series(), 2_745_024);
        assert_eq!(random.next_in_series(), 1_210_316_419);
        assert_eq!(random.next_in_series(), 415_139_642);
    }

    /// `Generate` returns the exact quotient (its `fdivp` is never stored), which `generate`
    /// rounds to `f32`; the game's integer helper (005531c2) scales the exact one, so over many
    /// states some land on another integer than the rounded quotient would give.
    #[allow(clippy::cast_possible_truncation, reason = "the stores, as the original")]
    #[test]
    fn the_helpers_scale_the_unstored_quotient() {
        let (mut exact, mut stored) = (Random::with_state(12_345), Random::with_state(12_345));
        let quotient = exact.quotient().double();
        let rounded = stored.generate();
        assert_eq!(quotient, f64::from(exact.state()) / f64::from(1u32 << 31));
        assert_ne!(quotient, f64::from(rounded), "this state needs more than 24 bits");
        let mut differ = 0;
        for state in 0..200_000u32 {
            let drawn = Random::with_state(state).integer_stored(0, 7000);
            let mut copy = Random::with_state(state);
            let old = (f64::from(copy.generate()) * 7001.0) as f32;
            let unstored = (Random::with_state(state).fraction() * 7001.0) as f32;
            assert_eq!(drawn, super::round_ties_even(f64::from(unstored)).min(7000));
            differ += u32::from(drawn != super::round_ties_even(f64::from(old)).min(7000));
        }
        assert!(differ > 0, "the rounded quotient picks other integers");
    }

    /// A state stored directly keeps 0 (the constructor would make it 1), and states at or
    /// above 2^31, which the original's message can carry, fold into the modulus on the first
    /// draw.
    #[test]
    fn stored_states_are_kept_as_they_are() {
        let mut zero = Random::with_state(0);
        assert_eq!(zero.state(), 0);
        assert_eq!(zero.next_in_series(), 2_531_011);
        let mut high = Random::with_state(u32::MAX);
        assert!(high.next_in_series() < 1 << 31);
        assert_eq!(Random::with_state(7), Random::new(7));
    }

    /// Ties go to even, on both sides of zero.
    #[test]
    fn rounding_ties_to_even() {
        let cases = [(0.5, 0), (1.5, 2), (2.5, 2), (-0.5, 0), (-1.5, -2), (2.4, 2), (-2.6, -3)];
        for (value, rounded) in cases {
            assert_eq!(super::round_ties_even(value), rounded, "{value}");
        }
    }

    /// Integer draws, both kinds, stay in range and reach both ends over many draws; float
    /// draws stay in their range.
    #[test]
    fn draws_cover_their_range() {
        let mut random = Random::new(12345);
        let (mut seen, mut stored) = ([false; 4], [false; 4]);
        for _ in 0..1000 {
            seen[usize::try_from(random.integer(0, 3)).unwrap()] = true;
            stored[usize::try_from(random.integer_stored(0, 3)).unwrap()] = true;
            let value = random.range(0.75, 1.25);
            assert!((0.75..=1.25).contains(&value));
        }
        assert_eq!(seen, [true; 4]);
        assert_eq!(stored, [true; 4]);
    }

    /// The two integer conversions agree on small spans, where the `f32` store is exact.
    #[test]
    fn the_stored_conversion_matches_on_small_spans() {
        let (mut a, mut b) = (Random::new(99), Random::new(99));
        for _ in 0..1000 {
            assert_eq!(a.integer(-3, 9), b.integer_stored(-3, 9));
        }
    }

    /// The sparse sets' truncating draw covers its range and never returns `high + 1`; on a
    /// one-value span it still draws once, and it truncates where the rounding draw rounds up.
    #[test]
    fn the_truncated_draw_floors() {
        let mut random = Random::new(4321);
        let mut seen = [false; 4];
        for _ in 0..1000 {
            seen[usize::try_from(random.integer_truncated(0, 3)).unwrap()] = true;
        }
        assert_eq!(seen, [true; 4]);
        let before = random.state();
        assert_eq!(random.integer_truncated(5, 5), 5);
        assert_ne!(random.state(), before, "a draw is made");
        // The same state through both conversions: truncation is never above rounding.
        let (mut a, mut b) = (Random::new(77), Random::new(77));
        for _ in 0..1000 {
            assert!(a.integer_truncated(0, 9) <= b.integer(0, 9));
        }
    }
}
