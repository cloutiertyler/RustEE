//! The original's trigonometry: the Low-Level Engine's `UMCos` (`lle` 1007df28), `UMArcCos`
//! (1007dcc4) and `UMArcTan2` (1007debb), with their tables.
//!
//! The game never calls the C runtime's trigonometry; every sine, cosine and angle in the
//! simulation goes through these. `UMCos` reads a table of 16385 cosines over `[0, π]`;
//! `UMArcCos` a table of 32769 arc cosines over `[0, 1]`, with a short series near 1. The DLL
//! carries both tables as initialized data (`.data` 0x100d9130 and 0x100e9134), and their values
//! say how they were made: each entry is an `f32` result printed with six decimals (`%f`) and
//! compiled back as a literal. Exactly:
//!
//! - cosine entry `i`: the angle `f32(i · π_f32) / 16384` (the division by a power of two is
//!   exact), its cosine in double rounded to `f32`, then to six decimals, then to `f32`;
//! - arc cosine entry `i`: `acos(i / 32768)` in double rounded to `f32`, then to six decimals,
//!   then to `f32`.
//!
//! Six decimals rounds half away from zero, as the C runtime of the time printed an exact tie
//! (entry 32767 of the arc cosines is `f32` 1/128, printed `0.007813`). A zero prints as `+0`.
//! The tables are computed here at compile time from that construction, with a double-precision
//! cosine and arc sine good to a few units in the last place, far inside the `f32` rounding
//! that follows; the tests check every entry against the platform's functions, and against the
//! user's `Low-Level Engine.dll` when it is in `binaries/`.
//!
//! The lookups keep the original's x87 order ([`crate::scalar::X87`]): `UMCos` reduces the
//! angle on the stack and stores `5215.189·|x|` to `f32` before `fistp` rounds it to the index;
//! `UMArcTan2` divides by a double square root and stores the quotient as `UMArcCos`'s argument.

use crate::scalar::{HALF_PI, PI, X87, sqrt_double};

/// Cosine table entries: `[0, π]` in 16384 steps.
const COS_COUNT: usize = 16_385;
/// Arc cosine table entries: `[0, 1]` in 32768 steps.
const ARC_COS_COUNT: usize = 32_769;
/// `16384/π` to `f32` (`lle` 0x10096744): radians to a cosine index.
const COS_SCALE: f32 = 5_215.189;
/// Arguments to the arc cosine to an index (`lle` 0x10096758).
const ARC_COS_SCALE: f32 = 32_768.0;
/// Above this the arc cosine is a series, not the table (`lle` 0x10096754).
const ARC_COS_TABLE_MAX: f32 = 0.9995;
/// The series' coefficients (`lle` 0x10096748, 0x1009674c, 0x10096750).
const THIRD: f32 = 0.333_333_34;
const FIFTH: f32 = 0.2;
const SEVENTH: f32 = 0.142_857_15;
/// The turns `cos` reduces at most. The simulation's angles are within a turn or two, but an
/// order carries any facing, and `UMCos` (`lle` 1007df28) takes off a turn at a time for as
/// long as it needs.
const TURN_COUNT_MAX: u32 = 1 << 16;
/// The largest angle either way that `cos` takes: within [`TURN_COUNT_MAX`] turns.
pub const ANGLE_MAX: f32 = 400_000.0;

const _: () = assert!(ANGLE_MAX < core::f32::consts::TAU * TURN_COUNT_MAX as f32);

const _: () = assert!(COS_SCALE.to_bits() == 0x45a2_f983);
const _: () = assert!(ARC_COS_TABLE_MAX.to_bits() == 0x3f7f_df3b);
const _: () = assert!(THIRD.to_bits() == 0x3eaa_aaab && FIFTH.to_bits() == 0x3e4c_cccd);
const _: () = assert!(SEVENTH.to_bits() == 0x3e12_4925);

/// The original's cosine table.
#[allow(long_running_const_eval, reason = "about a million steps, once, at compile time")]
static COS: [f32; COS_COUNT] = cos_table();
/// The original's arc cosine table.
#[allow(long_running_const_eval, reason = "about two million steps, once, at compile time")]
static ARC_COS: [f32; ARC_COS_COUNT] = arc_cos_table();

/// `UMCos`: the cosine of `angle` from the table. The angle is brought into `[-π, π]` by whole
/// turns on the stack, made non-negative, scaled and stored to `f32`, and rounded to the index.
pub fn cos(angle: f32) -> f32 {
    let turn = PI + PI;
    let mut reduced = X87::load(angle);
    for _ in 0..TURN_COUNT_MAX {
        if reduced >= -PI {
            break;
        }
        reduced = reduced + turn;
    }
    for _ in 0..TURN_COUNT_MAX {
        if reduced <= PI {
            break;
        }
        reduced = reduced - turn;
    }
    if reduced < 0.0 {
        reduced = -reduced;
    }
    let index = X87::load((COS_SCALE * reduced).store()).round();
    COS[usize::try_from(index).expect("π scales to 16384")]
}

/// `UMArcCos`: the angle in `[0, π]` whose cosine is `value`, held to `[-1, 1]`. Returned on
/// the stack, unrounded, as the original returns it: the series and `π − x` are not stored.
pub fn arc_cos(value: f32) -> X87 {
    if value > 0.0 {
        return arc_cos_positive(value);
    }
    if value < 0.0 {
        let held = if value < -1.0 { -1.0 } else { value };
        let angle = PI - arc_cos_positive(-held);
        return angle;
    }
    X87::load(HALF_PI)
}

/// `UMArcCos` for a positive `value`: the table below 0.9995; above, `atan(t)` with
/// `t = sqrt(1 − v²)/v` from the series `t − t³/3 + t⁵/5 − t⁷/7`, in the original's order of
/// loads and stores; 0 from 1 on.
fn arc_cos_positive(value: f32) -> X87 {
    if value < ARC_COS_TABLE_MAX {
        let index = X87::load(value * ARC_COS_SCALE).round();
        return X87::load(ARC_COS[usize::try_from(index).expect("below 0.9995 · 32768")]);
    }
    if value >= 1.0 {
        return X87::load(0.0);
    }
    let x = X87::load(value);
    let root = X87::load_double((1.0 - x * x).double()).sqrt();
    let t = root / value;
    let t2 = (t * t).store();
    let t1 = t.store();
    let cubed = t * t2;
    let partial = (t1 - THIRD * cubed).store();
    let fifth = cubed * t2;
    FIFTH * fifth + partial - t2 * fifth * SEVENTH
}

/// `UMArcTan2(y, x)`: the angle of `(x, y)`, `acos(x / sqrt(x² + y²))` with the sign of `y`;
/// ±π/2 when `x` is 0 (π/2 for the origin). Returned unrounded.
pub fn arc_tan2(y: f32, x: f32) -> X87 {
    assert!(x.is_finite() && y.is_finite(), "a finite direction");
    if x == 0.0 {
        return X87::load(if y < 0.0 { -HALF_PI } else { HALF_PI });
    }
    let length = X87::load_double((X87::load(y) * y + X87::load(x) * x).double()).sqrt();
    let angle = arc_cos((x / length).store());
    assert!((0.0..=f64::from(PI)).contains(&angle.double()), "an arc cosine");
    if y < 0.0 { -angle } else { angle }
}

/// `UMArcTan` (`lle` 1007dda4): `atan(value)` from the series `x − x³/3 + x⁵/5 − x⁷/7` on
/// `(0, 1)`, `π/2 − atan(1/x)` above 1 and `atan(−1/x) − π/2` below −1 (the reciprocal
/// stored), odd between; exactly ±π/4 at ±1. Returned unrounded. The series is the original's,
/// coarse near 1 (0.7238 for `atan(1 − ε)`), and is kept so.
pub fn arc_tan(value: f32) -> X87 {
    assert!(value.is_finite(), "a finite tangent");
    let angle = if value > 1.0 {
        HALF_PI - arc_tan_series((1.0 / X87::load(value)).store())
    } else if value < -1.0 {
        arc_tan_series((-1.0 / X87::load(value)).store()) - HALF_PI
    } else if value == 1.0 || value == -1.0 {
        X87::load(QUARTER_PI.copysign(value))
    } else if value < 0.0 {
        -arc_tan_series(-value)
    } else if value > 0.0 {
        arc_tan_series(value)
    } else {
        X87::load(0.0)
    };
    assert!(angle.abs() <= HALF_PI, "an angle within a quarter turn");
    angle
}

/// π/4 to `f32` (`lle` 0x1009675c).
const QUARTER_PI: f32 = core::f32::consts::FRAC_PI_4;

/// `UMArcTan`'s series for `x` in `(0, 1)`, in its order: `x²` and `x³` stored, the rest on
/// the stack.
fn arc_tan_series(x: f32) -> X87 {
    assert!(x > 0.0 && x < 1.0, "the series' range");
    let square = X87::load(x) * x;
    let x2 = square.store();
    let x3 = (square * x).store();
    let partial = x - X87::load(THIRD) * x3;
    let x5 = X87::load(x2) * x3;
    let angle = FIFTH * x5 + partial - x2 * x5 * SEVENTH;
    assert!(angle > 0.0 && angle < 0.73, "below the series' value at 1");
    angle
}

/// The cosine table, built as the original's was (module documentation).
#[allow(clippy::large_stack_arrays, reason = "evaluated at compile time into a static")]
const fn cos_table() -> [f32; COS_COUNT] {
    let mut table = [0.0f32; COS_COUNT];
    let mut index = 0;
    while index < COS_COUNT {
        #[allow(clippy::cast_precision_loss, reason = "below 2^15")]
        let angle = (index as f32 * PI) / 16_384.0;
        table[index] = six_decimals(to_single(cos_double(angle as f64)));
        index += 1;
    }
    assert!(table[0] == 1.0 && table[COS_COUNT - 1] == -1.0, "from 1 at 0 to −1 at π");
    table
}

/// The arc cosine table, built as the original's was (module documentation).
#[allow(clippy::large_stack_arrays, reason = "evaluated at compile time into a static")]
const fn arc_cos_table() -> [f32; ARC_COS_COUNT] {
    let mut table = [0.0f32; ARC_COS_COUNT];
    let mut index = 0;
    while index < ARC_COS_COUNT {
        #[allow(clippy::cast_precision_loss, reason = "below 2^16")]
        let value = index as f64 / 32_768.0;
        table[index] = six_decimals(to_single(arc_cos_double(value)));
        index += 1;
    }
    assert!(table[0].to_bits() == 0x3fc9_0fd8, "1.570796 at 0");
    assert!(table[ARC_COS_COUNT - 1] == 0.0, "0 at 1");
    table
}

/// A double rounded to the nearest `f32`.
#[allow(clippy::cast_possible_truncation, reason = "rounding is the point")]
const fn to_single(value: f64) -> f32 {
    assert!(value >= -1.0 && value <= 2.0, "a cosine or an arc cosine of the tables");
    let single = value as f32;
    assert!(single >= -1.0 && single <= 2.0, "rounding keeps it in range");
    single
}

/// `value` printed with six decimals, half away from zero, and read back as the nearest `f32`.
/// `value · 10⁶` is exact in a double (24 and 14 significant bits), so the decimal is exact;
/// the nearest `f32` to it is found from a candidate and its neighbours' midpoints, whose
/// products with 10⁶ are exact too.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "below 2^22")]
#[allow(clippy::cast_precision_loss, reason = "below 2^22")]
const fn six_decimals(value: f32) -> f32 {
    let scaled = (value as f64 * 1.0e6).abs();
    let decimal = (scaled + 0.5) as u32;
    if decimal == 0 {
        return 0.0;
    }
    let exact = decimal as f64;
    let mut single = (exact / 1.0e6) as f32;
    let mut step = 0;
    while step < 4 {
        let bits = single.to_bits();
        let below = (single as f64 + f32::from_bits(bits - 1) as f64) * 0.5;
        let above = (single as f64 + f32::from_bits(bits + 1) as f64) * 0.5;
        if below * 1.0e6 > exact {
            single = f32::from_bits(bits - 1);
        } else if above * 1.0e6 < exact {
            single = f32::from_bits(bits + 1);
        } else {
            break;
        }
        step += 1;
    }
    assert!(step < 4, "the candidate is within an ulp");
    assert!(single > 0.0 && single <= 2.0, "a positive table value");
    if value < 0.0 { -single } else { single }
}

/// π/2 in two parts for an exact reduction: 33 bits, and the rest (`fdlibm`'s `pio2_1`).
const HALF_PI_HIGH: f64 = 1.570_796_326_734_125_6;
const HALF_PI_LOW: f64 = 6.077_100_506_506_192e-11;
const HALF_PI_DOUBLE: f64 = core::f64::consts::FRAC_PI_2;

/// The cosine of `angle` in `[0, 3.2]` to a few units in the last place of a double: reduce by
/// quarter turns to `[-π/4, π/4]`, then the Taylor series.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0, 1 or 2")]
const fn cos_double(angle: f64) -> f64 {
    assert!(angle >= 0.0 && angle < 3.2, "the table's range");
    let quarters = (angle / HALF_PI_DOUBLE + 0.5) as u32;
    let reduced = (angle - quarters as f64 * HALF_PI_HIGH) - quarters as f64 * HALF_PI_LOW;
    let value = match quarters {
        0 => cos_series(reduced),
        1 => -sin_series(reduced),
        _ => -cos_series(reduced),
    };
    assert!(value >= -1.0 && value <= 1.0, "a cosine");
    value
}

/// `cos(x)` for `|x| <= π/4`: Taylor terms through `x²⁶`, far below a double's last place.
const fn cos_series(x: f64) -> f64 {
    assert!(x >= -0.786 && x <= 0.786, "reduced to a quarter turn around 0");
    let square = x * x;
    let mut term = 13;
    let mut sum = 1.0;
    while term > 0 {
        let n = (2 * term) as f64;
        sum = 1.0 - square / (n * (n - 1.0)) * sum;
        term -= 1;
    }
    assert!(sum >= 0.7 && sum <= 1.0, "cos on [−π/4, π/4]");
    sum
}

/// `sin(x)` for `|x| <= π/4`: Taylor terms through `x²⁷`.
const fn sin_series(x: f64) -> f64 {
    assert!(x >= -0.786 && x <= 0.786, "reduced to a quarter turn around 0");
    let square = x * x;
    let mut term = 13;
    let mut sum = 1.0;
    while term > 0 {
        let n = (2 * term + 1) as f64;
        sum = 1.0 - square / (n * (n - 1.0)) * sum;
        term -= 1;
    }
    assert!(sum > 0.89 && sum <= 1.0, "sin(x)/x on [−π/4, π/4]");
    x * sum
}

/// `acos(value)` for `value` in `[0, 1]`: `π/2 − asin(v)` up to one half, `2·asin(√((1 − v)/2))`
/// above, so the series always runs on at most one half.
const fn arc_cos_double(value: f64) -> f64 {
    assert!(value >= 0.0 && value <= 1.0, "the table's range");
    let angle = if value <= 0.5 {
        HALF_PI_DOUBLE - arc_sin_series(value)
    } else {
        2.0 * arc_sin_series(sqrt_double((1.0 - value) * 0.5))
    };
    assert!(angle >= 0.0 && angle <= HALF_PI_DOUBLE, "an arc cosine of a non-negative value");
    angle
}

/// `asin(x)` for `0 <= x <= 1/2`: `Σ (2n)!/(4ⁿ (n!)² (2n + 1)) x²ⁿ⁺¹`, 40 terms (the last is
/// below 2⁻⁸⁰ of the first).
const fn arc_sin_series(x: f64) -> f64 {
    assert!(x >= 0.0 && x <= 0.5, "the series' range");
    let square = x * x;
    let mut coefficient = 1.0; // (2n)!/(4ⁿ (n!)²)
    let mut power = x;
    let mut sum = 0.0;
    let mut n = 0;
    while n < 40 {
        sum += coefficient * power / (2 * n + 1) as f64;
        coefficient *= (2 * n + 1) as f64 / (2 * n + 2) as f64;
        power *= square;
        n += 1;
    }
    assert!(sum >= x && sum <= x * 1.05, "asin(x) is a little above x up to 1/2");
    sum
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::format;

    /// The platform's construction of a table entry, from `std`'s functions and formatting,
    /// for comparison: six decimals of the `f32`, read back.
    #[allow(clippy::cast_possible_truncation)]
    fn printed(value: f64) -> f32 {
        let single = value as f32;
        // `format!` rounds an exact tie to even; the original's runtime rounds it away.
        let scaled = f64::from(single) * 1.0e6;
        let text = if (scaled.abs().fract() - 0.5).abs() < 1.0e-9 {
            format!("{:.6}", (scaled + scaled.signum() * 0.5).trunc() / 1.0e6)
        } else {
            format!("{single:.6}")
        };
        let parsed: f32 = text.parse().unwrap();
        if parsed == 0.0 { 0.0 } else { parsed }
    }

    /// `UMCos` takes whole turns off whatever it is given: an order's facing of any number of
    /// turns, up to the largest a message may carry, has the cosine of the angle it comes to.
    #[test]
    fn a_cosine_of_many_turns() {
        for turns in [1.0f32, 63.0, 65.0, 150.0] {
            let turned = cos(turns * (PI + PI) + 1.0);
            assert!((turned - cos(1.0)).abs() < 1.0e-3, "{turns}");
            assert!((cos(-turns * (PI + PI) - 1.0) - cos(1.0)).abs() < 1.0e-3, "{turns}");
        }
        for angle in [1.0e3, 3.0e5, ANGLE_MAX] {
            assert!(cos(angle).abs() <= 1.0 && cos(-angle).abs() <= 1.0, "{angle}");
        }
    }

    /// Every entry of both tables equals the construction done with the platform's `cos`,
    /// `acos` and decimal formatting. The platform is a reference for this check only.
    #[test]
    fn tables_match_their_construction() {
        for (index, entry) in COS.iter().enumerate() {
            let angle = (index as f32 * PI) / 16_384.0;
            let expected = printed(f64::from(angle).cos());
            assert_eq!(entry.to_bits(), expected.to_bits(), "cos {index}: {entry} {expected}");
        }
        for (index, entry) in ARC_COS.iter().enumerate() {
            let expected = printed((index as f64 / 32_768.0).acos());
            assert_eq!(entry.to_bits(), expected.to_bits(), "acos {index}: {entry} {expected}");
        }
        assert_eq!(COS[0], 1.0);
        assert_eq!(COS[8192].to_bits(), 0, "a positive zero");
        assert_eq!(COS[16_384], -1.0);
        assert_eq!(ARC_COS[32_767], 0.007_813, "1/128 printed away from zero");
        assert_eq!(ARC_COS[32_768].to_bits(), 0);
    }

    /// Spot values read from the DLL's tables: entries that six decimals of the `f32` (not of
    /// the double) explain, and the coarse steps near 1.
    #[test]
    fn tables_hold_the_original_values() {
        assert_eq!(COS[6], 0.999_999, "cos(6π/16384) printed to six decimals");
        assert_eq!(COS[25], 0.999_988, "the f32 rounds below the double's six decimals");
        assert_eq!(COS[4096].to_bits(), 0x3f35_04f7, "0.707107, not √½");
        assert_eq!(ARC_COS[1], 1.570_766);
        assert_eq!(ARC_COS[19], 1.570_217, "the f32 rounds above the double's six decimals");
        assert_eq!(ARC_COS[16_384].to_bits(), 0x3f86_0a96, "1.047198, not π/3");
    }

    /// The lookups: an index from the stored `f32` product; reduction by whole turns; the
    /// sign and the special cases of the arc tangent, whose origin is π/2 as in the original.
    #[test]
    fn lookups_follow_the_original() {
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(cos(PI), -1.0);
        assert_eq!(cos(-PI), -1.0);
        assert_eq!(cos(HALF_PI).to_bits(), 0, "the table's own zero");
        assert_eq!(cos(1.0), COS[5215]);
        assert_eq!(cos(1.0 + 2.0 * PI), cos(1.0), "a whole turn");
        assert_eq!(cos(-1.0), cos(1.0));
        assert_eq!(arc_tan2(0.0, 0.0), X87::load(HALF_PI));
        assert_eq!(arc_tan2(-1.0, 0.0), X87::load(-HALF_PI));
        assert_eq!(arc_tan2(0.0, 1.0), X87::load(ARC_COS[32_768]));
        assert_eq!(arc_tan2(0.0, -1.0), X87::load(PI), "π − acos(1)");
        assert_eq!(arc_tan2(-1.0, 1.0), -X87::load(ARC_COS[23_170]), "x / √2 · 32768");
        assert_eq!(arc_cos(2.0), X87::load(0.0));
        assert_eq!(arc_cos(-2.0), X87::load(PI));
        assert_eq!(arc_tan(1.0), X87::load(QUARTER_PI));
        assert_eq!(arc_tan(-1.0), X87::load(-QUARTER_PI));
        assert_eq!(arc_tan(0.0), X87::load(0.0));
        assert_eq!(arc_tan(-0.5), -arc_tan(0.5), "odd");
        assert_eq!(arc_tan(4.0), HALF_PI - arc_tan(0.25), "the reciprocal");
        let near_one = arc_tan(0.999_999).double();
        assert!((near_one - 0.7238).abs() < 1.0e-3, "the coarse series: {near_one}");
    }

    /// The arc tangent series stores `x²` and `x³`: for some arguments the `f32` series gives
    /// other bits than the original's order.
    #[test]
    fn the_arc_tangent_keeps_its_stores() {
        let mut differing = 0;
        let mut value = 0.001f32;
        while value < 1.0 {
            let (x2, x3) = (value * value, value * value * value);
            let single = FIFTH * (x2 * x3) + (value - THIRD * x3) - x2 * (x2 * x3) * SEVENTH;
            differing += u32::from(arc_tan(value).store() != single);
            value += 0.000_37;
        }
        assert!(differing > 0, "the stack order shows somewhere");
    }

    /// The series above 0.9995 keeps the original's stores: `t²` and `t` are stored, the rest
    /// is not. It differs from the same series in `f32` and lies within a few millionths of
    /// the true angle.
    #[test]
    fn the_series_keeps_its_stores() {
        let mut value = 0.9995f32;
        let mut differing = 0;
        while value < 1.0 {
            let angle = arc_cos(value);
            let truth = f64::from(value).acos();
            assert!((angle.double() - truth).abs() < 2.0e-6, "acos {value}");
            let t = f32::sqrt(1.0 - value * value) / value;
            let single = FIFTH * (t * t * t * t * t) + (t - THIRD * t * t * t)
                - t * t * (t * t * t * t * t) * SEVENTH;
            differing += u32::from(angle.store() != single);
            value = f32::from_bits(value.to_bits() + 7);
        }
        assert!(differing > 0, "the stack order shows somewhere");
    }

    /// The tables against the user's `Low-Level Engine.dll` (git-ignored `binaries/`), entry
    /// for entry, bit for bit; skipped when the file is absent.
    #[test]
    fn tables_match_the_users_dll() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../binaries/Low-Level Engine.dll");
        let Ok(bytes) = std::fs::read(path) else { return };
        // `.data` starts at 0x100d4000, file offset 0xd4000 (`objdump -h`).
        let read = |address: usize, index: usize| {
            let at = address - 0x100d_4000 + 0xd_4000 + 4 * index;
            f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        for (index, entry) in COS.iter().enumerate() {
            assert_eq!(entry.to_bits(), read(0x100d_9130, index).to_bits(), "cos {index}");
        }
        for (index, entry) in ARC_COS.iter().enumerate() {
            assert_eq!(entry.to_bits(), read(0x100e_9134, index).to_bits(), "acos {index}");
        }
    }
}
