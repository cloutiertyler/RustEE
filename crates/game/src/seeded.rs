//! A small seeded generator for the property tests of the simulation's modules: one seed makes
//! one sequence, byte for byte, so a failing case replays (the helper
//! `crates/lockstep/src/fuzz.rs` makes for the network modules). Test support only.

#![allow(dead_code, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

/// A xorshift64* generator.
pub(crate) struct Seeded(u64);

impl Seeded {
    pub(crate) fn new(seed: u64) -> Seeded {
        // A zero state would stay zero.
        Seeded(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number below `limit`, which is not zero.
    pub(crate) fn below(&mut self, limit: u32) -> u32 {
        assert!(limit > 0, "a limit");
        u32::try_from(self.next() >> 33).unwrap() % limit
    }

    /// A value in `low..high`, as a float on a sixteenth of a unit.
    pub(crate) fn float(&mut self, low: f32, high: f32) -> f32 {
        let steps = ((high - low) * 16.0) as u32;
        low + self.below(steps.max(1)) as f32 / 16.0
    }
}
