//! The fixed-point arithmetic of TrueType instructions: distances in 26.6 pixels, unit vectors
//! in 2.14, every division and product rounded to the nearest, halves away from zero.

/// One whole pixel in 26.6.
pub const PIXEL: i32 = 64;
/// One in 2.14.
pub const ONE: i32 = 0x4000;

/// `value` held to 32 bits: a wild program's distances stop at the ends instead of wrapping.
pub fn narrow(value: i64) -> i32 {
    let held = value.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    i32::try_from(held).unwrap_or(0)
}

/// `a × b ÷ c` to the nearest, halves away from zero; the largest value when `c` is 0.
pub fn scaled(a: i32, b: i32, c: i32) -> i32 {
    let product = i64::from(a) * i64::from(b);
    if c == 0 {
        return if product < 0 { i32::MIN } else { i32::MAX };
    }
    let (size, divisor) = (product.unsigned_abs(), u64::from(c.unsigned_abs()));
    let whole = i64::try_from((size + divisor / 2) / divisor).unwrap_or(i64::MAX);
    let negative = (product < 0) != (c < 0);
    narrow(if negative { -whole } else { whole })
}

/// `units` in font units at `size` (26.6) over the `em`, halves going up, as Windows scales
/// points: -7.5 is -7.
pub fn scaled_up(units: i32, size: i32, em: i32) -> i32 {
    assert!(em > 0, "a font's em");
    let product = i64::from(units) * i64::from(size);
    narrow((product + i64::from(em / 2)).div_euclid(i64::from(em)))
}

/// `a × b ÷ c` with the half added before the division cuts towards zero, whatever the sign:
/// right for what is positive, up to one less for what is negative. Windows moves points across
/// and follows them so, and its glyphs show it.
pub fn scaled_cut(a: i32, b: i32, c: i32) -> i32 {
    assert!(c != 0, "a divisor");
    let half = i64::from(c.unsigned_abs() / 2);
    narrow((i64::from(a) * i64::from(b) + half) / i64::from(c))
}

/// A distance in 26.6 along a vector in 2.14, in 26.6: each part rounded alone, halves up.
pub fn along(distance: [i32; 2], vector: [i32; 2]) -> i32 {
    let part =
        |n: usize| (i64::from(distance[n]) * i64::from(vector[n]) + i64::from(ONE / 2)) >> 14;
    narrow(part(0) + part(1))
}

/// `from` subtracted from `to`.
pub fn between(from: [i32; 2], to: [i32; 2]) -> [i32; 2] {
    [to[0].saturating_sub(from[0]), to[1].saturating_sub(from[1])]
}

/// The unit vector along `(x, y)`, in 2.14; along x for a vector without length, as Windows
/// leaves it.
pub fn unit(x: i32, y: i32) -> [i32; 2] {
    if x == 0 && y == 0 {
        return [ONE, 0];
    }
    let square = |v: i32| u128::from(v.unsigned_abs()) * u128::from(v.unsigned_abs());
    // The length with 32 more bits than the parts have.
    let length = ((square(x) + square(y)) << 64).isqrt();
    let part = |v: i32| {
        let size = ((u128::from(v.unsigned_abs()) << 46) + length / 2) / length;
        let size = i32::try_from(size).unwrap_or(ONE).min(ONE);
        if v < 0 { -size } else { size }
    };
    let made = [part(x), part(y)];
    assert!(made[0].abs() <= ONE && made[1].abs() <= ONE, "a unit vector's parts");
    assert!(made != [0, 0], "a direction");
    made
}

/// How a distance is rounded (the round state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    ToHalfGrid,
    ToGrid,
    ToDoubleGrid,
    DownToGrid,
    UpToGrid,
    Off,
    /// `SROUND` and `S45ROUND`: the period, phase and threshold they gave.
    Super {
        period: i32,
        phase: i32,
        threshold: i32,
    },
}

impl Round {
    /// The state `SROUND` (or `S45ROUND` when `diagonal`) sets from its operand.
    pub fn decode(selector: i32, diagonal: bool) -> Round {
        let grid = if diagonal { 0x2d41 } else { 0x4000 };
        let period = match selector & 0xc0 {
            0x00 => grid / 2,
            0x40 => grid,
            0x80 => grid * 2,
            _ => grid,
        };
        let phase = period * ((selector >> 4) & 3) / 4;
        let step = selector & 15;
        let threshold = if step == 0 { period - 1 } else { (step - 4) * period / 8 };
        let made =
            Round::Super { period: period >> 8, phase: phase >> 8, threshold: threshold >> 8 };
        assert!(period >> 8 > 0, "a period to round to");
        assert!(phase < period, "a phase inside it");
        made
    }

    /// `distance` rounded; a rounded distance never changes sign.
    pub fn apply(self, distance: i32) -> i32 {
        let size = i64::from(distance).abs();
        let pixel = i64::from(PIXEL);
        let rounded = match self {
            Round::Off => size,
            Round::ToGrid => (size + pixel / 2) / pixel * pixel,
            Round::ToHalfGrid => size / pixel * pixel + pixel / 2,
            Round::ToDoubleGrid => (size + pixel / 4) / (pixel / 2) * (pixel / 2),
            Round::DownToGrid => size / pixel * pixel,
            Round::UpToGrid => (size + pixel - 1) / pixel * pixel,
            Round::Super { period, phase, threshold } => {
                let (period, phase) = (i64::from(period.max(1)), i64::from(phase));
                let moved = size - phase + i64::from(threshold);
                let made = moved.div_euclid(period) * period + phase;
                if made < 0 { phase } else { made }
            }
        };
        assert!(rounded >= 0, "the sign is kept");
        narrow(if distance < 0 { -rounded } else { rounded })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Products and quotients round to the nearest, halves away from zero on both sides, and a
    /// division by zero gives the end of the range.
    #[test]
    fn rounding_is_symmetric() {
        assert_eq!((scaled(3, 1, 2), scaled(-3, 1, 2), scaled(3, 1, -2)), (2, -2, -2));
        assert_eq!(scaled(1, 1, 0), i32::MAX);
        assert_eq!(scaled(-1, 1, 0), i32::MIN);
        assert_eq!(scaled(i32::MAX, i32::MAX, 1), i32::MAX);
        assert_eq!(along([64, 10], [ONE, 0]), 64);
        assert_eq!(along([-1, 0], [ONE / 2, 0]), 0, "a half goes up");
        assert_eq!((scaled_up(-5, 3, 2), scaled_up(5, 3, 2)), (-7, 8));
        assert_eq!((scaled_cut(-7, 10, 10), scaled_cut(7, 10, 10)), (-6, 7));
    }

    /// Unit vectors have length one in 2.14, whatever the size of what they come from.
    #[test]
    fn vectors_are_normalized() {
        assert_eq!(unit(5, 0), [ONE, 0]);
        assert_eq!(unit(0, -3), [0, -ONE]);
        assert_eq!(unit(1, 1), [11585, 11585]);
        assert_eq!(unit(-30_000, 40_000), [-9830, 13107]);
        assert_eq!(unit(0, 0), [ONE, 0]);
    }

    /// Each round state, on both sides of zero: 1.25 pixels.
    #[test]
    fn states_round_as_named() {
        let all = [
            (Round::ToGrid, 64),
            (Round::ToHalfGrid, 96),
            (Round::ToDoubleGrid, 96),
            (Round::DownToGrid, 64),
            (Round::UpToGrid, 128),
            (Round::Off, 80),
        ];
        for (state, expected) in all {
            assert_eq!(state.apply(80), expected, "{state:?}");
            assert_eq!(state.apply(-80), -expected, "{state:?}");
        }
        // SROUND 0x48: period a pixel, no phase, threshold half a pixel: round to grid.
        let grid = Round::decode(0x48, false);
        assert_eq!(grid, Round::Super { period: 64, phase: 0, threshold: 32 });
        assert_eq!((grid.apply(95), grid.apply(96)), (64, 128));
    }
}
