//! The terrain's colour noise (`notes/rendering.md` 8.2.1): a 64 × 64 periodic diamond-square
//! fractal, as the engine's `U2DFractal` builds it (`ComputeFractal` 1005f6da,
//! `GenerateFractalValue` 1005f96e) for `GETerrainMesh` (side 64, initial value 0, roughness 10.5
//! at 10096560, seeded from the map).
//!
//! The grid wraps. Cell (0, 0) starts at the initial value. At each level, with step `s` from
//! the side down to 2 and half-step `h`, a diamond pass gives each square's centre a value from
//! the mean of its four corners, then a square pass gives each square's two near edge midpoints
//! values from the means of their four neighbours. Rows go outermost, columns within. A value
//! is `(r − 2 r u) × s / side + mean`, `u` the next `URandom` draw and `r` the roughness, clamped
//! to `[0, 1]`. The original sums and scales in the x87's wider precision and stores `f32`; the
//! port sums in `f64` and rounds at the same places **[likely bit-exact; not compared]**.
//! The algorithm lives in `random_map::fractal`, which random maps share.

/// The fractal's side, a power of two.
pub const SIDE: usize = 64;
const _: () = assert!(SIDE.is_power_of_two());

/// The terrain mesh's roughness (the constant at 10096560).
pub const ROUGHNESS: f32 = 10.5;

/// A 64 × 64 grid of values in `[0, 1]`, indexed `x × 64 + y`: the engine's `U2DFractal`
/// (`random_map::fractal`) at the terrain mesh's side.
#[derive(Clone, Debug, PartialEq)]
pub struct Fractal {
    values: [f32; SIDE * SIDE],
}

impl Fractal {
    /// The fractal from `seed`, with initial value `initial` and roughness `roughness`.
    pub fn new(initial: f32, roughness: f32, seed: u32) -> Fractal {
        let mut made = Fractal { values: [0.0; SIDE * SIDE] };
        random_map::fractal::compute(SIDE, (initial, roughness), seed, &mut made.values);
        assert!(made.values[0] == initial || initial.is_nan(), "the first cell keeps its value");
        assert!(made.values.iter().all(|x| (0.0..=1.0).contains(x) || x.is_nan()));
        assert!(
            roughness == 0.0 || made.values.iter().any(|v| *v != initial),
            "a rough grid varies"
        );
        made
    }

    /// The value at `(x, y)`, the grid repeating every 64 in both directions.
    pub fn at(&self, x: u32, y: u32) -> f32 {
        let (a, b) = (x as usize % SIDE, y as usize % SIDE);
        let found = self.values[a * SIDE + b];
        assert!(a < SIDE && b < SIDE);
        assert!(a * SIDE + b < SIDE * SIDE, "inside the grid");
        assert!((0.0..=1.0).contains(&found) || found.is_nan(), "values are fractions");
        found
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Fractal, ROUGHNESS};

    /// One seed gives one grid, another seed another; every value is in `[0, 1]`; the grid
    /// repeats every 64; and the terrain's roughness spreads values over the whole range.
    #[test]
    fn the_fractal_is_seeded_and_bounded() {
        let (a, b) = (Fractal::new(0.0, ROUGHNESS, 7), Fractal::new(0.0, ROUGHNESS, 7));
        assert_eq!(a, b, "one seed, one grid");
        assert_ne!(a, Fractal::new(0.0, ROUGHNESS, 8), "seeds matter");
        assert_eq!(a.at(3, 5), a.at(3 + 64, 5 + 128), "periodic");
        let all: std::vec::Vec<f32> = (0..64u32)
            .flat_map(|x| (0..64u32).map(move |y| (x, y)))
            .map(|(x, y)| a.at(x, y))
            .collect();
        assert!(all.iter().all(|v| (0.0..=1.0).contains(v)));
        let (low, high) =
            (all.iter().filter(|v| **v < 0.25).count(), all.iter().filter(|v| **v > 0.75).count());
        assert!(low > 100 && high > 100, "spread: {low} low, {high} high");
        assert_eq!(a.at(0, 0), 0.0, "the first cell keeps the initial value");
    }
}
