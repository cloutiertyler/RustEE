//! The engine's `U2DFractal` (`Low-Level Engine.dll`: `ComputeFractal` 1005f6da,
//! `GenerateFractalValue` 1005f96e; `notes/rendering.md` 8.2.1): a periodic diamond-square grid
//! of side `N`, a power of two, from `URandom`. The terrain's colour noise uses it at side 64;
//! random maps paint their terrain with one the size of the working grid
//! (`notes/random_maps.md` 5.10).
//!
//! The grid wraps. Cell (0, 0) starts at the initial value. At each level, with step `s` from
//! the side down to 2 and half-step `h`, a diamond pass gives each square's centre a value from
//! the mean of its four corners, then a square pass gives each square's two near edge midpoints
//! values from the means of their four neighbours. Rows go outermost, columns within. A value
//! is `(r − 2 r u) × s / N + mean`, `u` the next draw and `r` the roughness, clamped to `[0, 1]`.
//! The original sums and scales in the x87's wider precision and stores `f32`; the port sums in
//! `f64` and rounds at the same places **[likely bit-exact; not compared]**.

use crate::random::Random;

/// The largest side a fractal may have.
pub const SIDE_MAX: usize = 1024;
/// Levels a fractal has at most: log2 of [`SIDE_MAX`].
const LEVELS_MAX: u32 = 10;
const _: () = assert!(1 << LEVELS_MAX == SIDE_MAX);

/// A new value from the mean of its neighbours (`GenerateFractalValue`).
fn value(random: &mut Random, roughness: f32, scale: f32, mean: f32) -> f32 {
    // `URandom::Generate`'s quotient as the divide leaves it, unstored (`lle` 1005f974).
    let u = random.fraction();
    assert!((0.0..=1.0).contains(&u), "a draw is a fraction");
    assert!(scale > 0.0 && scale <= 1.0, "a level's scale is at most the whole grid");
    let (r, s, m) = (f64::from(roughness), f64::from(scale), f64::from(mean));
    #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original stores it")]
    let raw = ((r - (r + r) * u) * s + m) as f32;
    let clamped = raw.clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&clamped) || raw.is_nan());
    clamped
}

/// The mean of four values, summed in order, as the original passes it (an `f32`).
fn mean(values: [f32; 4]) -> f32 {
    let sum = values.iter().fold(0.0f64, |sum, v| sum + f64::from(*v));
    #[allow(clippy::cast_possible_truncation, reason = "passed as f32")]
    let mean = (sum * 0.25) as f32;
    assert!(mean.is_finite() || values.iter().any(|v| !v.is_finite()));
    let (low, high) = values.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    assert!(mean >= low - 1.0e-6 && mean <= high + 1.0e-6, "a mean lies between its values");
    mean
}

/// Fills `values` (`side × side`, indexed `x × side + y`) with the fractal from `seed`, initial
/// value `initial` and roughness `roughness`.
pub fn compute(side: usize, (initial, roughness): (f32, f32), seed: u32, values: &mut [f32]) {
    assert!(side.is_power_of_two() && side <= SIDE_MAX, "a power of two within bounds");
    assert_eq!(values.len(), side * side, "a value per cell");
    // The engine sets the state word to the seed itself (`local_50[0] = seed`).
    let mut random = Random::with_state(seed);
    values.fill(0.0);
    values[0] = initial;
    let at = |c: usize, r: usize| c * side + r;
    let mut step = side;
    for _ in 0..LEVELS_MAX {
        if step <= 1 {
            break;
        }
        let h = step / 2;
        #[allow(clippy::cast_precision_loss, reason = "small powers of two")]
        let scale = step as f32 / side as f32;
        for r in (0..side).step_by(step) {
            for c in (0..side).step_by(step) {
                let (c2, r2) = ((c + step) % side, (r + step) % side);
                let m = mean([
                    values[at(c, r)],
                    values[at(c2, r)],
                    values[at(c, r2)],
                    values[at(c2, r2)],
                ]);
                values[at(c + h, r + h)] = value(&mut random, roughness, scale, m);
            }
        }
        for r in (0..side).step_by(step) {
            for c in (0..side).step_by(step) {
                let (c2, r2) = ((c + step) % side, (r + step) % side);
                let (c_back, r_back) = ((c + side - h) % side, (r + side - h) % side);
                let m = mean([
                    values[at(c_back, r + h)],
                    values[at(c, r2)],
                    values[at(c + h, r + h)],
                    values[at(c, r)],
                ]);
                values[at(c, r + h)] = value(&mut random, roughness, scale, m);
                let m = mean([
                    values[at(c + h, r_back)],
                    values[at(c2, r)],
                    values[at(c, r)],
                    values[at(c + h, r + h)],
                ]);
                values[at(c + h, r)] = value(&mut random, roughness, scale, m);
            }
        }
        step /= 2;
    }
    assert_eq!(step.min(1), 1, "every level ran");
    assert!(
        side == 1 || random != Random::with_state(seed),
        "every level past the first cell drew"
    );
    assert!(values[0] == initial || initial.is_nan(), "the first cell keeps the initial value");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::compute;
    use std::vec;

    /// One seed gives one grid and another another; every value is a fraction; the first cell
    /// keeps the initial value; and a side of 1 is just that value.
    #[test]
    fn the_fractal_is_seeded_and_bounded() {
        let (mut a, mut b, mut c) = (vec![0.0f32; 256], vec![0.0f32; 256], vec![0.0f32; 256]);
        compute(16, (0.5, 2.0), 7, &mut a);
        compute(16, (0.5, 2.0), 7, &mut b);
        compute(16, (0.5, 2.0), 8, &mut c);
        assert_eq!(a, b, "one seed, one grid");
        assert_ne!(a, c, "seeds matter");
        assert!(a.iter().all(|v| (0.0..=1.0).contains(v)));
        assert_eq!(a[0], 0.5);
        let mut one = [0.0f32; 1];
        compute(1, (0.25, 2.0), 7, &mut one);
        assert_eq!(one, [0.25]);
    }
}
