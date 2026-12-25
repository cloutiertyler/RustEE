//! Deterministic arithmetic on `f32`, and the original's x87 stack.
//!
//! IEEE 754 requires addition, subtraction, multiplication, division and square root to be
//! correctly rounded, and every 64-bit target Rust supports implements the first four that
//! way, without fusing or reordering them. So simulation code may use those freely. Square
//! root is also correctly rounded in hardware, but core has no `sqrt` (it lives in `std`, over
//! the platform's math library), so [`sqrt`] and [`sqrt_double`] compute it exactly from
//! integer and `f64` arithmetic: the same result on every machine.
//!
//! The original computed on the x87 stack at 53 bits and rounded to `f32` only where it stored
//! (`notes/parity.md` 8). One `f32` operation between two stores is exactly the original's;
//! where the original chains operations on the stack, the port writes the chain with [`X87`],
//! whose only way back to `f32` is an explicit [`X87::store`] at the original's store.
//! Trigonometry is the original's own, from tables ([`crate::trig`]).

/// The correctly rounded square root of a finite, non-negative `value`.
///
/// Newton's method in `f64` from an estimate that halves the exponent gives a root far more
/// precise than `f32` needs; rounded to `f32`, it is then checked exactly against its
/// neighbours. A candidate `m` is the correctly rounded root when the midpoints to its
/// neighbours bracket the root: `lower² <= value <= upper²`. A midpoint of two `f32` values has
/// at most 25 significant bits, so its square has at most 50 and `f64` holds it exactly: the
/// comparisons are exact, and the result is the same on every machine. (An exact tie would
/// need `value` to have 50 significant bits, so ties never occur.)
pub fn sqrt(value: f32) -> f32 {
    assert!(value.is_finite(), "the simulation never holds NaN or infinity");
    assert!(value >= 0.0, "square roots are taken of lengths and areas");
    if value == 0.0 {
        return value;
    }
    let x = f64::from(value);
    // Halving the exponent bits is within a few percent; five steps of Newton's method double
    // the correct digits each time, far past f64's 53 bits.
    let mut y = f64::from_bits((x.to_bits() >> 1) + 0x1ff8_0000_0000_0000);
    for _ in 0..5 {
        y = 0.5 * (y + x / y);
    }
    assert!(y.is_finite() && y > 0.0, "Newton's method stays on positive roots");
    #[allow(clippy::cast_possible_truncation, reason = "rounded to nearest, then checked")]
    let mut root = y as f32;
    assert!(root > 0.0, "a positive candidate");
    for _ in 0..4 {
        let below = f64::from(f32::from_bits(root.to_bits() - 1));
        let above = f64::from(f32::from_bits(root.to_bits() + 1));
        let (lower, upper) = ((f64::from(root) + below) * 0.5, (f64::from(root) + above) * 0.5);
        if lower * lower > x {
            root = f32::from_bits(root.to_bits() - 1);
        } else if upper * upper < x {
            root = f32::from_bits(root.to_bits() + 1);
        } else {
            break;
        }
    }
    assert!(root.is_finite() && root > 0.0, "a positive root");
    assert!(
        root.to_bits() > 1 && f64::from(root) * f64::from(root) <= x * 1.000_001,
        "the root squared is the value"
    );
    root
}

/// The reference the fast [`sqrt`] is tested against: the digit-by-digit (restoring) square
/// root of the significand, as in the classic `fdlibm` method, one result bit per step, then
/// round to nearest even from the remainder.
#[cfg(test)]
fn sqrt_digits(value: f32) -> f32 {
    assert!(value.is_finite(), "the simulation never holds NaN or infinity");
    assert!(value >= 0.0, "square roots are taken of lengths and areas");
    if value == 0.0 {
        return value;
    }
    let bits = value.to_bits();
    // Unbiased exponent and a significand with its leading one made explicit.
    let (mut exponent, mut significand) = match bits >> 23 {
        0 => normalize_subnormal(bits),
        biased => {
            (i32::try_from(biased).expect("8 bits") - 127, (bits & 0x007f_ffff) | 0x0080_0000)
        }
    };
    // Make the exponent even, so it halves exactly.
    if exponent & 1 != 0 {
        significand <<= 1;
    }
    exponent >>= 1;
    significand <<= 1;
    let (mut root, mut partial, mut bit) = (0u32, 0u32, 0x0100_0000u32);
    for _ in 0..25 {
        let trial = partial + bit;
        if trial <= significand {
            partial = trial + bit;
            significand -= trial;
            root += bit;
        }
        significand <<= 1;
        bit >>= 1;
    }
    assert_eq!(bit, 0, "25 steps produce 24 bits and a rounding bit");
    // A nonzero remainder means the root lies strictly between two values: round to even.
    if significand != 0 {
        root += root & 1;
    }
    let biased = i32::try_from(root >> 1).expect("25 bits") + 0x3f00_0000 + (exponent << 23);
    let result = f32::from_bits(u32::try_from(biased).expect("positive for positive input"));
    assert!(result.is_finite() && result > 0.0);
    result
}

/// A subnormal's exponent and significand, shifted until its leading one sits at bit 23.
#[cfg(test)]
fn normalize_subnormal(bits: u32) -> (i32, u32) {
    assert_eq!(bits >> 23, 0, "subnormals have a zero exponent field");
    assert_ne!(bits, 0, "zero is handled before");
    let shift = bits.leading_zeros() - 8;
    let significand = bits << shift;
    assert_eq!(significand >> 23, 1);
    (-126 - i32::try_from(shift).expect("small"), significand)
}

/// `value` rounded to the nearest integer, ties to even, as the original's x87 rounding does.
/// Values beyond `i32`'s range saturate; NaN is a caller's bug.
#[allow(clippy::cast_possible_truncation, reason = "saturating by design; checked below")]
pub fn round_ties_even(value: f32) -> i32 {
    if value.abs() >= 8_388_608.0 {
        // At or past 2^23 every f32 is already an integer.
        return value as i32;
    }
    let whole = value as i32; // Truncates toward zero.
    let fraction = value - whole as f32; // Exact: both are within 2^23.
    let step = if value < 0.0 { -1 } else { 1 };
    let away = fraction.abs() > 0.5 || (fraction.abs() == 0.5 && whole % 2 != 0);
    if away { whole + step } else { whole }
}

/// The smallest integer at or above a non-negative `value` below 2^23.
#[allow(clippy::cast_possible_truncation, reason = "range checked")]
pub fn ceiling(value: f32) -> i32 {
    assert!((0.0..8_388_608.0).contains(&value));
    let whole = value as i32;
    let ceiling = if (whole as f32) < value { whole + 1 } else { whole };
    assert!(ceiling as f32 >= value && (ceiling as f32) - value < 1.0);
    ceiling
}

/// π, to `f32` precision: the engine's constant (`lle` 0x1009653c), `0x40490fdb`.
pub const PI: f32 = core::f32::consts::PI;
/// π/2, to `f32` precision (`lle` 0x10094818).
pub const HALF_PI: f32 = core::f32::consts::FRAC_PI_2;

const _: () = assert!(PI.to_bits() == 0x4049_0fdb && HALF_PI.to_bits() == 0x3fc9_0fdb);

/// The cosine of `angle` (radians), as the original takes it: `UMCos`, a table lookup
/// ([`crate::trig::cos`]).
pub fn cos(angle: f32) -> f32 {
    crate::trig::cos(angle)
}

/// The sine of `angle` (radians), as the original takes it: `UMCos(π/2 − angle)`, the form
/// `GETransformation::SetOrientationYPR` (`lle` 100472d3) and its callers use, the difference
/// stored to `f32` as the argument.
pub fn sin(angle: f32) -> f32 {
    crate::trig::cos(HALF_PI - angle)
}

/// The angle of `(x, y)` from the x axis, in `[-π, π]`, as the original takes it: `UMArcTan2`
/// ([`crate::trig::arc_tan2`]), stored to `f32`. `atan2(0, 0)` is π/2, as there.
pub fn atan2(y: f32, x: f32) -> f32 {
    let angle = crate::trig::arc_tan2(y, x).store();
    assert!(angle.abs() <= PI, "within half a turn");
    assert!(y >= 0.0 || angle <= 0.0, "below the x axis, the angle is negative");
    angle
}

/// A value on the original's x87 stack.
///
/// The original's simulation thread runs the FPU at 53-bit precision with round to nearest
/// (`RTSPhysics::Main` 005532fb sets `_PC_53` and restores it after every message;
/// `notes/parity.md` 8.1). Every `fadd`, `fsub`, `fmul`, `fdiv` and `fsqrt` on the stack is
/// then exactly an IEEE `f64` operation, and a value becomes `f32` only where the compiled code
/// stores it with `fstp dword`. An `X87` is such a value from its first load ([`X87::load`])
/// until that store ([`X87::store`]), the only way back to `f32`. A function the original
/// returns in `ST0` returns an `X87`, and its caller decides whether to store it.
///
/// Arithmetic follows the original's expression order, operand by operand: write `a * b + c`
/// only where the instructions do `fld a`, `fmul b`, `fadd c`. An `f32` operand is a memory
/// operand (`fmul dword`), loaded exactly. Comparisons are of the unrounded values, as `fcom`
/// compares them. A single operation between two stores gives the same bits as the `f32`
/// operation (53 >= 2·24 + 2), so `X87` is needed only where the original chains operations.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct X87(f64);

impl X87 {
    /// `fld dword`: an `f32` onto the stack, exactly.
    pub const fn load(value: f32) -> Self {
        Self(value as f64)
    }

    /// `fld qword`, or an integer loaded by `fild`: a double onto the stack, exactly.
    pub const fn load_double(value: f64) -> Self {
        Self(value)
    }

    /// `fstp dword`: the value rounded to the nearest `f32`, ties to even.
    #[allow(clippy::cast_possible_truncation, reason = "the store rounds, as fstp dword does")]
    pub const fn store(self) -> f32 {
        self.0 as f32
    }

    /// `fstp qword`: the value as a double, exactly.
    pub const fn double(self) -> f64 {
        self.0
    }

    /// `fsqrt`, or `msvcrt` `sqrt` (00683738) on a double: the correctly rounded root.
    #[must_use]
    pub const fn sqrt(self) -> Self {
        Self(sqrt_double(self.0))
    }

    /// `fabs`.
    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// The original's `(int)` conversion, `_ftol` (0053ba92): `fistp qword` under round to
    /// nearest, then corrected toward zero, so the unrounded value is truncated; the result is
    /// the low 32 bits of the 64-bit integer, so it wraps outside `i32`, and a value beyond
    /// `i64` (the integer indefinite) or NaN gives 0. Rust's `as i32` saturates instead.
    #[allow(clippy::cast_possible_truncation, reason = "wraps as the original's eax does")]
    pub fn truncate(self) -> i32 {
        let bound = 9.223_372_036_854_776e18; // 2^63, exactly
        let whole = if self.0.is_nan() || self.0.abs() >= bound { 0 } else { self.0 as i64 };
        assert!(whole == 0 || (whole as f64).abs() <= self.0.abs(), "toward zero");
        assert!((self.0 - whole as f64).abs() < 1.0 || whole == 0, "within one of the value");
        whole as i32
    }

    /// Ghidra's `ROUND`, `fistp dword` under the thread's round to nearest: ties to even, and
    /// the integer indefinite `0x80000000` outside `i32` or for NaN.
    #[allow(clippy::cast_possible_truncation, reason = "range checked")]
    pub fn round(self) -> i32 {
        let value = self.0;
        if value.is_nan() || !(-2_147_483_648.5..2_147_483_647.5).contains(&value) {
            return i32::MIN;
        }
        let whole = value as i64; // Toward zero, then to nearest with ties to even.
        let fraction = value - whole as f64; // Exact: |value| < 2^31.
        let step = if value < 0.0 { -1 } else { 1 };
        let away = fraction.abs() > 0.5 || (fraction.abs() == 0.5 && whole % 2 != 0);
        let rounded = if away { whole + step } else { whole };
        rounded as i32
    }
}

/// The x87 operators. Each is one IEEE `f64` operation, as the stack does it at 53 bits; an
/// `f32` on either side is a memory operand loaded exactly (`fmul dword`, `fsubr dword`).
macro_rules! x87_operators {
    ($($trait:ident $method:ident $operator:tt),*) => {$(
        impl core::ops::$trait for X87 {
            type Output = X87;
            fn $method(self, other: X87) -> X87 { X87(self.0 $operator other.0) }
        }
        impl core::ops::$trait<f32> for X87 {
            type Output = X87;
            fn $method(self, other: f32) -> X87 { X87(self.0 $operator f64::from(other)) }
        }
        impl core::ops::$trait<X87> for f32 {
            type Output = X87;
            fn $method(self, other: X87) -> X87 { X87(f64::from(self) $operator other.0) }
        }
    )*};
}
x87_operators!(Add add +, Sub sub -, Mul mul *, Div div /);

impl core::ops::Neg for X87 {
    type Output = X87;
    /// `fchs`.
    fn neg(self) -> X87 {
        X87(-self.0)
    }
}

impl PartialEq<f32> for X87 {
    fn eq(&self, other: &f32) -> bool {
        self.0 == f64::from(*other)
    }
}

impl PartialOrd<f32> for X87 {
    /// `fcom dword`: the unrounded value against an `f32`, exactly.
    fn partial_cmp(&self, other: &f32) -> Option<core::cmp::Ordering> {
        self.0.partial_cmp(&f64::from(*other))
    }
}

/// The integer square root of `widened`, a double's significand (2^52 to 2^54) widened by
/// 2^54: the significand's root times 2^27, estimated within a few units by Newton's method for
/// the reciprocal root, which only multiplies (the magic constant's first guess is within a few
/// percent, and each of four steps squares the error, past the double's 53 bits), then stepped
/// while it is too large or too small. `u128::isqrt` took the root by 128-bit divisions, a
/// library call each.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a positive root")]
#[allow(clippy::cast_precision_loss, reason = "only the estimate is rounded")]
const fn integer_root(widened: u128) -> u128 {
    assert!(widened >> 106 != 0 && widened >> 110 == 0, "a widened significand");
    assert!(widened & ((1 << 54) - 1) == 0, "a significand times 2^54");
    let significand = (widened >> 54) as u64 as f64;
    let mut reciprocal = f64::from_bits(0x5fe6_eb50_c7b5_37a9 - (significand.to_bits() >> 1));
    let mut step = 0;
    while step < 4 {
        reciprocal *= 1.5 - 0.5 * significand * reciprocal * reciprocal;
        step += 1;
    }
    let mut root = (significand * reciprocal * 134_217_728.0) as u64 as u128;
    // A few units at most; the bound is far past it.
    let mut correction = 0;
    while correction < 64 {
        if root * root > widened {
            root -= 1;
        } else if (root + 1) * (root + 1) <= widened {
            root += 1;
        } else {
            break;
        }
        correction += 1;
    }
    assert!(root * root <= widened, "not above the root");
    assert!((root + 1) * (root + 1) > widened, "not below it");
    root
}

/// The correctly rounded square root of a finite, non-negative double, as `fsqrt` gives it at
/// 53 bits. The significand, its exponent made even, is widened by 2^54 and its integer root
/// taken exactly; that root carries 54 bits, the last one the rounding bit, and the remainder
/// says whether anything lies below it. Round to nearest, ties to even.
#[allow(clippy::cast_possible_truncation, reason = "widths checked by the assertions")]
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss, reason = "an 11-bit exponent")]
pub const fn sqrt_double(value: f64) -> f64 {
    assert!(value.is_finite(), "the simulation never holds NaN or infinity");
    assert!(value >= 0.0, "square roots are taken of lengths and areas");
    if value == 0.0 {
        return value;
    }
    let bits = value.to_bits();
    let biased = (bits >> 52) as i32;
    assert!(biased > 0, "no subnormal reaches a square root in the simulation");
    let mut significand = (bits & ((1 << 52) - 1)) | (1 << 52);
    let mut exponent = biased - 1075; // value = significand · 2^exponent
    if exponent & 1 != 0 {
        significand <<= 1;
        exponent -= 1;
    }
    let widened = (significand as u128) << 54;
    let root = integer_root(widened);
    assert!(root >> 53 == 1, "54 bits: 53 and the rounding bit");
    let mut kept = (root >> 1) as u64;
    if root & 1 == 1 && (root * root != widened || kept & 1 == 1) {
        kept += 1;
    }
    // The root is kept · 2^(exponent/2 − 26); both factors are exact doubles.
    let scale = exponent / 2 - 26 + 1023;
    assert!(scale > 0 && scale < 2047, "a normal power of two");
    let result = kept as f64 * f64::from_bits((scale as u64) << 52);
    assert!(result > 0.0, "a positive root");
    result
}

#[cfg(test)]
mod tests {
    /// The fast square root equals the digit-by-digit reference bit for bit: on four million
    /// values spread over every positive finite f32, the smallest values, every perfect square
    /// up to 2^24 and both sides of every power of two.
    #[test]
    fn fast_sqrt_matches_the_digits() {
        let same = |bits: u32| {
            let value = f32::from_bits(bits);
            assert_eq!(
                sqrt(value).to_bits(),
                sqrt_digits(value).to_bits(),
                "sqrt({value:e}) = bits {bits:#x}"
            );
        };
        let finite = 0x7f80_0000u32;
        (1..finite).step_by(509).for_each(same);
        (1..1 << 16).for_each(same);
        (1..=4096u32).for_each(|n| same(((n * n) as f32).to_bits()));
        for exponent in 1..255u32 {
            let power = exponent << 23;
            (power - 3..power + 4).filter(|b| *b < finite).for_each(same);
        }
        same(finite - 1);
    }

    extern crate std;
    use super::*;

    /// Hardware square root is correctly rounded by IEEE 754, so `sqrt` must match it bit for
    /// bit. This checks every 997th positive finite value, about 2.2 million, including every
    /// subnormal range and both ends.
    #[test]
    fn matches_the_correctly_rounded_root() {
        let mut checked = 0u32;
        let mut bits = 1u32;
        while bits < 0x7f80_0000 {
            let value = f32::from_bits(bits);
            assert_eq!(sqrt(value).to_bits(), f32::sqrt(value).to_bits(), "{value:e}");
            checked += 1;
            bits = bits.saturating_add(997);
        }
        for value in [0.0f32, 1.0, 2.0, 4.0, 0.25, f32::MIN_POSITIVE, f32::MAX, 1e-45] {
            assert_eq!(sqrt(value).to_bits(), f32::sqrt(value).to_bits());
        }
        assert!(checked > 2_000_000);
    }

    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "comparing against std's rounding")]
    fn rounds_ties_to_even_like_the_hardware() {
        for value in [0.5f32, 1.5, 2.5, -0.5, -1.5, -2.5, 2.4999998, 7.5, 6.4, 16.8, -3.7, 1e9] {
            assert_eq!(round_ties_even(value), value.round_ties_even() as i32, "{value}");
        }
        let mut bits = 0u32;
        while bits < 0x4b00_0000 {
            let value = f32::from_bits(bits);
            assert_eq!(round_ties_even(value), value.round_ties_even() as i32, "{value:e}");
            assert_eq!(round_ties_even(-value), (-value).round_ties_even() as i32);
            bits += 4099;
        }
        assert_eq!(ceiling(1.2), 2);
        assert_eq!(ceiling(3.0), 3);
    }

    /// The table trigonometry stays within the tables' step (π/16384 in angle) of the
    /// platform's over a sweep of angles and directions. (The platform is a reference for
    /// accuracy only.)
    #[test]
    fn trigonometry_is_the_tables() {
        let mut angle = -20.0f32;
        while angle < 20.0 {
            assert!((sin(angle) - angle.sin()).abs() < 2.0e-4, "sin {angle}");
            assert!((cos(angle) - angle.cos()).abs() < 2.0e-4, "cos {angle}");
            angle += 0.0137;
        }
        let mut turn = 0.0f32;
        while turn < 7.0 {
            for radius in [0.001f32, 1.0, 37.5] {
                let (x, y) = (radius * turn.cos(), radius * turn.sin());
                let error = (atan2(y, x) - y.atan2(x)).abs();
                assert!(error < 1.0e-3 || (error - 2.0 * PI).abs() < 1.0e-3, "atan2 {y} {x}");
            }
            turn += 0.0091;
        }
        assert_eq!(atan2(0.0, 0.0), HALF_PI, "the original's origin");
        assert_eq!(atan2(0.0, 1.0), 0.0);
        assert_eq!(sin(0.0), 0.0);
    }

    /// `X87` chains round once, at the store: `0.1 + 0.2 + 1.1` in `f32` and on the stack
    /// differ in the last bit, and each single operation equals the `f32` one.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_stack_rounds_at_the_store() {
        let (a, b, c) = (0.1f32, 0.2f32, 1.1f32);
        let chained = (X87::load(a) + b + c).store();
        assert_ne!(chained.to_bits(), (a + b + c).to_bits());
        assert_eq!(chained, ((f64::from(a) + f64::from(b)) + f64::from(c)) as f32);
        let mut bits = 0x3c00_0000u32;
        while bits < 0x4400_0000 {
            let (x, y) = (f32::from_bits(bits), f32::from_bits(bits ^ 0x0055_5555));
            assert_eq!((X87::load(x) * y).store(), x * y);
            assert_eq!((X87::load(x) + y).store(), x + y);
            assert_eq!((x / X87::load(y)).store(), x / y);
            assert_eq!(X87::load(x).sqrt().store(), sqrt(x));
            bits += 40_009;
        }
    }

    /// The integer root by estimate and steps equals `u128::isqrt` over a sweep of widened
    /// significands, both ends and some whose widened value is a perfect square included.
    #[test]
    fn integer_root_matches_isqrt() {
        let widened = |significand: u64| u128::from(significand) << 54;
        let (low, high) = (1u64 << 52, (1u64 << 54) - 1);
        let mut at = low;
        while at < high {
            assert_eq!(integer_root(widened(at)), widened(at).isqrt(), "{at}");
            at += 0x0000_0012_3456_789b;
        }
        // Squares and their neighbours: the significands whose widened value is a square.
        for significand in [low, low + 1, 1 << 53, (1 << 53) + 1, 9 << 50, 25 << 49, high] {
            assert_eq!(integer_root(widened(significand)), widened(significand).isqrt());
        }
    }

    /// The double root equals the platform's correctly rounded one, over a sweep of doubles.
    #[test]
    fn double_root_is_correctly_rounded() {
        let mut bits = 0x0010_0000_0000_0000u64;
        while bits < 0x7fe0_0000_0000_0000 {
            let value = f64::from_bits(bits);
            assert_eq!(sqrt_double(value).to_bits(), value.sqrt().to_bits(), "{value:e}");
            bits += 0x0000_1234_5678_9abd;
        }
        for value in [1.0f64, 2.0, 0.25, 1.0e-300, 4.0e300, 0.000_000_1] {
            assert_eq!(sqrt_double(value).to_bits(), value.sqrt().to_bits());
        }
    }

    /// `_ftol` truncates the unrounded value and wraps outside `i32`; `ROUND` rounds ties to
    /// even and gives the integer indefinite outside `i32`.
    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn conversions_follow_the_runtime() {
        assert_eq!(X87::load(2.75).truncate(), 2);
        assert_eq!(X87::load(-2.75).truncate(), -2);
        assert_eq!(X87::load_double(2.999_999_999_9).truncate(), 2, "not rounded to f32 first");
        assert_eq!(X87::load_double(3.0e9).truncate(), 3_000_000_000u32 as i32, "wraps");
        assert_eq!(X87::load_double(1.0e20).truncate(), 0, "the indefinite's low word");
        assert_eq!(X87::load(2.5).round(), 2);
        assert_eq!(X87::load(3.5).round(), 4);
        assert_eq!(X87::load(-2.5).round(), -2);
        assert_eq!(X87::load_double(3.0e9).round(), i32::MIN);
    }

    /// Every positive finite `f32`, about 2.1 billion. Run with
    /// `cargo test --release -p sim -- --ignored`.
    #[test]
    #[ignore = "exhaustive; takes about a minute in release"]
    fn matches_the_correctly_rounded_root_everywhere() {
        for bits in 1..0x7f80_0000u32 {
            let value = f32::from_bits(bits);
            assert_eq!(sqrt(value).to_bits(), f32::sqrt(value).to_bits(), "{value:e}");
        }
    }
}
