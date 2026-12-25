//! The storm's own random numbers (xorshift64*), so that a seed gives the same storm on every
//! machine.

#![cfg(test)]

#[derive(Clone, Debug)]
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        // Spread, so that seeds beside each other give storms apart; never the fixed point 0.
        let mixed = (seed ^ 0x9e37_79b9_7f4a_7c15).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        Random((mixed ^ mixed >> 31) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// A number from 0 to one less than `count`.
    pub fn below(&mut self, count: u32) -> u32 {
        assert!(count > 0, "something to choose from");
        u32::try_from(((self.next() >> 32) * u64::from(count)) >> 32).expect("below a u32")
    }

    /// A number from `low` to `high`, both possible.
    pub fn between(&mut self, low: i32, high: i32) -> i32 {
        assert!(low <= high, "a range");
        low + i32::try_from(self.below((high - low).unsigned_abs() + 1)).expect("in the range")
    }

    /// True `percent` times in a hundred.
    pub fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(u32::try_from(from.len()).expect("a short list")) as usize]
    }
}
