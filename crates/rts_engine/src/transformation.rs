//! The Low-Level Engine's transformations and quaternions (`GETransformation`, `GEQuaternion`),
//! in the original's x87 order, for what the simulation turns in three dimensions: a missile's
//! orientation, slerped toward its target each update (`notes/combat.md` 2.5.1).
//!
//! A transformation is kept as its top three rows, the translation fourth in each
//! (`GETransformation` `+0x00..+0x2c`; the fourth row is always `(0, 0, 0, 1)`). Every function
//! here was read in the disassembly of the user's `Low-Level Engine.dll`: each entry a sum of
//! products on the stack at 53 bits ([`crate::scalar::X87`]), in the order of the instructions,
//! stored to `f32` once. The sines and cosines are the engine's tables ([`crate::trig`]), a sine
//! being `UMCos` of π/2 less the angle, stored.

use crate::scalar::{HALF_PI, X87};
use crate::trig::{arc_cos, arc_tan2, cos};

/// A transformation's top three rows, the translation fourth in each.
pub type Rows = [f32; 12];

/// The identity (`GETransformation::GETransformation` 100466c8).
pub const IDENTITY: Rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
/// Below this length `GEVector::Normalize` leaves a vector as zero (`lle` 0x100944dc).
const LENGTH_MIN: f32 = f32::from_bits(0x38d1_b717);
/// Slerp's threshold on `1 − cos θ` below which it interpolates linearly (`lle` 0x10096550, a
/// double holding the `f32` 0.001).
const LINEAR_BELOW: f64 = 0.001f32 as f64;

const _: () = assert!(LINEAR_BELOW > 0.001 && LINEAR_BELOW < 0.001_000_000_1);
const _: () = assert!(LENGTH_MIN.to_bits() == 0x38d1_b717);

/// The sine as the engine takes it: `UMCos` of `π/2 − angle` on the stack, stored.
fn sine_of(angle: X87) -> f32 {
    let value = cos((X87::load(HALF_PI) - angle).store());
    assert!((-1.0..=1.0).contains(&value), "a sine");
    value
}

/// `GETransformation::SetOrientationYPR` (100472d3): the rotation of `yaw`, `pitch` and `roll`
/// into `rows`, its translation kept. With `nsp = −sp` and `nsy = −sy` stored, `f1 = nsp·nsy`
/// kept on the stack and `f5 = nsp·cy` stored: `m00 = f1·sr + cr·cy`, `m01 = cp·nsy`,
/// `m02 = f1·cr + (−sr)·cy`, `m10 = f5·sr + cr·sy`, `m11 = cp·cy`, `m12 = f5·cr + (−sr)·sy`,
/// `m20 = sr·cp`, `m21 = sp`, `m22 = cr·cp`.
pub fn set_orientation_ypr(rows: &mut Rows, yaw: f32, pitch: f32, roll: f32) {
    let (cy, sy) = (cos(yaw), sine_of(X87::load(yaw)));
    let (cp, sp) = (cos(pitch), sine_of(X87::load(pitch)));
    let (cr, sr) = (cos(roll), sine_of(X87::load(roll)));
    let (nsy, nsp) = (-sy, -sp);
    let f1 = X87::load(nsp) * nsy;
    let f5 = (X87::load(nsp) * cy).store();
    rows[0] = (f1 * sr + X87::load(cr) * cy).store();
    rows[1] = (X87::load(cp) * nsy).store();
    rows[2] = (f1 * cr + X87::load(-sr) * cy).store();
    rows[4] = (X87::load(f5) * sr + X87::load(cr) * sy).store();
    rows[5] = (X87::load(cp) * cy).store();
    rows[6] = (X87::load(f5) * cr + X87::load(-sr) * sy).store();
    rows[8] = (X87::load(sr) * cp).store();
    rows[9] = sp;
    rows[10] = (X87::load(cr) * cp).store();
    assert!(rows.iter().all(|v| v.is_finite()), "a finite rotation");
    assert!(rows[9].abs() <= 1.0, "a sine in the middle of the third row");
}

/// `GETransformation::ConvertToOrientation` (10046adc): the yaw `UMArcTan2(m10, m00)`, the pitch
/// `UMArcCos(−m21) − π/2` and the roll `UMArcTan2(m20, m00)` of a rotation, each stored. Through
/// the tables they are seldom the angles the rotation was made of.
pub fn convert_to_orientation(rows: &Rows) -> (f32, f32, f32) {
    let yaw = arc_tan2(rows[4], rows[0]).store();
    let pitch = (arc_cos(-rows[9]) - HALF_PI).store();
    let roll = arc_tan2(rows[8], rows[0]).store();
    assert!(yaw.is_finite() && roll.is_finite(), "angles");
    assert!(pitch.abs() <= HALF_PI + 1.0e-5, "within a quarter turn");
    (yaw, pitch, roll)
}

/// `GETransformation::Apply` of a transformation (100468a9): `this` after `other`. Each entry
/// is `(b2c·a_r2 + b1c·a_r1) + b0c·a_r0` on the stack, plus `a_r3` for the translation, stored.
pub fn compose(this: &Rows, other: &Rows) -> Rows {
    let mut out = [0.0f32; 12];
    for row in 0..3 {
        let a = |c: usize| this[row * 4 + c];
        for column in 0..4 {
            let b = |r: usize| other[r * 4 + column];
            let sum = X87::load(b(2)) * a(2) + X87::load(b(1)) * a(1) + X87::load(b(0)) * a(0);
            out[row * 4 + column] = if column == 3 { (sum + a(3)).store() } else { sum.store() };
        }
    }
    assert!(out.iter().all(|v| v.is_finite()), "a finite transformation");
    assert!(other != &IDENTITY || out == *this, "after the identity, the same");
    out
}

/// `GETransformation::Apply` of a vector (10004b0e): `x' = (z·m02 + y·m01) + x·m00`,
/// `y' = (x·m10 + z·m12) + y·m11`, `z' = (x·m20 + z·m22) + y·m21`, each stored.
pub fn apply_vector(rows: &Rows, v: [f32; 3]) -> [f32; 3] {
    let x = X87::load(v[2]) * rows[2] + X87::load(v[1]) * rows[1] + X87::load(v[0]) * rows[0];
    let y = X87::load(v[0]) * rows[4] + X87::load(v[2]) * rows[6] + X87::load(v[1]) * rows[5];
    let z = X87::load(v[0]) * rows[8] + X87::load(v[2]) * rows[10] + X87::load(v[1]) * rows[9];
    let out = [x.store(), y.store(), z.store()];
    assert!(out.iter().all(|c| c.is_finite()), "a finite vector");
    out
}

/// `GETransformation::Translate` (10004e7a): the vector added to the translation.
pub fn translate(rows: &mut Rows, v: [f32; 3]) {
    // `fadd` of the translation into the vector's entry: an addition, either order.
    rows[3] += v[0];
    rows[7] += v[1];
    rows[11] += v[2];
    assert!(rows[3].is_finite() && rows[7].is_finite(), "a finite place");
    assert!(rows[11].is_finite(), "a finite height");
}

/// The translation, the transformation's place.
pub fn position(rows: &Rows) -> [f32; 3] {
    let at = [rows[3], rows[7], rows[11]];
    assert!(at.iter().all(|v| v.is_finite()), "a finite place");
    at
}

/// `GETransformation::Normalize` (10046d43): each column of the rotation divided by its length,
/// `1/sqrt((a·a + b·b) + d·d)` kept on the stack and multiplied into each entry, stored.
pub fn normalize_columns(rows: &mut Rows) {
    for column in 0..3 {
        let (a, b, d) = (rows[column], rows[4 + column], rows[8 + column]);
        let squared = X87::load(a) * a + X87::load(b) * b + X87::load(d) * d;
        let inverse = 1.0 / squared.sqrt();
        rows[column] = (inverse * a).store();
        rows[4 + column] = (inverse * b).store();
        rows[8 + column] = (inverse * d).store();
    }
    assert!(rows.iter().all(|v| v.is_finite()), "a rotation of nonzero columns");
    assert!(rows[0].abs() <= 1.0 && rows[5].abs() <= 1.0, "unit columns");
}

/// `GEVector::Normalize` (10001a71): the vector over its length, the double root of
/// `(x·x + y·y) + z·z` (`GetMagnitude`); a length within [`LENGTH_MIN`] of 0 leaves the zero
/// vector.
pub fn normalize_vector(v: [f32; 3]) -> [f32; 3] {
    let squared = X87::load(v[0]) * v[0] + X87::load(v[1]) * v[1] + X87::load(v[2]) * v[2];
    let length = squared.sqrt();
    let near = f64::from(LENGTH_MIN);
    if (-near..=near).contains(&length.double()) {
        return [0.0; 3];
    }
    let inverse = 1.0 / length;
    let out = [(inverse * v[0]).store(), (inverse * v[1]).store(), (inverse * v[2]).store()];
    assert!(out.iter().all(|c| c.abs() <= 1.0 + 1.0e-6), "a unit vector");
    out
}

/// A unit quaternion `(x, y, z, w)` (`GEQuaternion`, `+0x0..+0xc`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quaternion {
    /// `GEQuaternion::Normalize` (10034ea9): over the double root of `((x·x + y·y) + z·z) + w·w`,
    /// its reciprocal kept on the stack and multiplied into `w`, `x`, `y`, `z`, stored.
    #[must_use]
    pub fn normalized(self) -> Quaternion {
        let Quaternion { x, y, z, w } = self;
        let squared = X87::load(x) * x + X87::load(y) * y + X87::load(z) * z + X87::load(w) * w;
        let inverse = 1.0 / squared.sqrt();
        let out = Quaternion {
            x: (inverse * x).store(),
            y: (inverse * y).store(),
            z: (inverse * z).store(),
            w: (inverse * w).store(),
        };
        assert!(squared > 0.0, "a quaternion of some length");
        assert!(out.w.abs() <= 1.0 + 1.0e-6, "a unit quaternion");
        out
    }

    /// `GEQuaternion::ConvertFrom` (10034bf8): the rotation of `rows` as a quaternion. With the
    /// trace `(m00 + m22) + m11` above 0: `s = sqrt(trace + 1)`, `w = s·0.5`, `r = 0.5/s` kept,
    /// `x = (m12 − m21)·r`, `y = (m20 − m02)·r`, `z = (m01 − m10)·r`. Otherwise from the largest
    /// diagonal entry `i` (the first of a tie), `j` and `k` after it in turn:
    /// `s = sqrt((m_ii − (m_kk + m_jj)) + 1)`, `q_i = s·0.5`, `r = 0.5/s` unless `s` is 0,
    /// `w = (m_jk − m_kj)·r`, `q_j = (m_ji + m_ij)·r`, `q_k = (m_ki + m_ik)·r`. Then `x`, `y`
    /// and `z` are negated, and the whole normalized.
    pub fn from_rows(rows: &Rows) -> Quaternion {
        let m = |r: usize, c: usize| rows[r * 4 + c];
        let trace = X87::load(m(0, 0)) + m(2, 2) + m(1, 1);
        let mut q = [0.0f32; 4];
        if trace > 0.0 {
            let s = (trace + 1.0).sqrt();
            q[3] = (s * 0.5).store();
            let r = 0.5 / s;
            q[0] = ((X87::load(m(1, 2)) - m(2, 1)) * r).store();
            q[1] = ((X87::load(m(2, 0)) - m(0, 2)) * r).store();
            q[2] = ((X87::load(m(0, 1)) - m(1, 0)) * r).store();
        } else {
            const NEXT: [usize; 3] = [1, 2, 0];
            let mut i = usize::from(m(0, 0) < m(1, 1));
            if m(i, i) < m(2, 2) {
                i = 2;
            }
            let (j, k) = (NEXT[i], NEXT[NEXT[i]]);
            let s = (X87::load(m(i, i)) - (X87::load(m(k, k)) + m(j, j)) + 1.0).sqrt();
            q[i] = (s * 0.5).store();
            let r = if s == 0.0 { s } else { 0.5 / s };
            q[3] = ((X87::load(m(j, k)) - m(k, j)) * r).store();
            q[j] = ((X87::load(m(j, i)) + m(i, j)) * r).store();
            q[k] = ((X87::load(m(k, i)) + m(i, k)) * r).store();
        }
        let negated = Quaternion { x: -q[0], y: -q[1], z: -q[2], w: q[3] };
        let out = negated.normalized();
        assert!(out.w.is_finite() && out.x.is_finite(), "a finite quaternion");
        out
    }

    /// `GEQuaternion::ConvertTo` (10034d96): the rotation of the quaternion (normalized first)
    /// into a transformation at the origin, then its columns normalized. With `x2 = 2x`,
    /// `y2 = 2y` stored and `z2 = 2z` kept: `xx = x·x2`, `xy = y2·x`, `xz = z2·x`, `yy = y·y2`,
    /// `yz = z2·y`, `zz = z·z2`, `wx = w·x2`, `wy = w·y2` stored and `wz = z2·w` kept; the
    /// rows `(1 − (zz + yy), xy − wz, wy + xz)`, `(wz + xy, 1 − (zz + xx), yz − wx)`,
    /// `(xz − wy, wx + yz, 1 − (yy + xx))`.
    pub fn to_rows(self) -> Rows {
        let Quaternion { x, y, z, w } = self.normalized();
        let x2 = (X87::load(x) * 2.0).store();
        let y2 = (X87::load(y) * 2.0).store();
        let z2 = X87::load(2.0) * z;
        let stored = |a: f32, b: f32| (X87::load(a) * b).store();
        let (xx, xy, xz) = (stored(x, x2), stored(y2, x), (z2 * x).store());
        let (yy, yz, zz) = (stored(y, y2), (z2 * y).store(), (X87::load(z) * z2).store());
        let (wx, wy, wz) = (stored(w, x2), stored(w, y2), z2 * w);
        let one = X87::load(1.0);
        let mut rows = [0.0f32; 12];
        rows[0] = (one - (X87::load(zz) + yy)).store();
        rows[1] = (X87::load(xy) - wz).store();
        rows[2] = (X87::load(wy) + xz).store();
        rows[4] = (wz + xy).store();
        rows[5] = (one - (X87::load(zz) + xx)).store();
        rows[6] = (X87::load(yz) - wx).store();
        rows[8] = (X87::load(xz) - wy).store();
        rows[9] = (X87::load(wx) + yz).store();
        rows[10] = (one - (X87::load(yy) + xx)).store();
        normalize_columns(&mut rows);
        assert_eq!((rows[3], rows[7], rows[11]), (0.0, 0.0, 0.0), "at the origin");
        rows
    }

    /// `GEQuaternion::Slerp` (10034f05): from `self` toward `other` by `t`. The cosine
    /// `((b.z·a.z + b.y·a.y) + b.x·a.x) + a.w·b.w` on the stack; below 0, it and `other` are
    /// negated. When `1 − cos` is at most 0.001 the weights are `1 − t` and `t`; otherwise, `θ`
    /// the arc cosine of the cosine stored, kept as a double, and `sin θ` the engine's: the
    /// weights `sin((1 − t)·θ)/sin θ` and `sin(t·θ)/sin θ`, each sine `UMCos` of π/2 less the
    /// angle. Each entry `a·w0 + c·w1`, stored.
    #[must_use]
    pub fn slerp(self, other: Quaternion, t: f32) -> Quaternion {
        let a = self;
        let dot = X87::load(other.z) * a.z
            + X87::load(other.y) * a.y
            + X87::load(other.x) * a.x
            + X87::load(a.w) * other.w;
        let (dot, c) = if dot >= 0.0 {
            (dot, other)
        } else {
            let c = Quaternion { x: -other.x, y: -other.y, z: -other.z, w: -other.w };
            (-dot, c)
        };
        let (first, second) = if (1.0 - dot).double() <= LINEAR_BELOW {
            (1.0 - X87::load(t), X87::load(t))
        } else {
            let theta = arc_cos(dot.store());
            let sine = X87::load(sine_of(theta));
            let first = X87::load(sine_of((1.0 - X87::load(t)) * theta)) / sine;
            let second = X87::load(sine_of(X87::load(t) * theta)) / sine;
            (first, second)
        };
        let out = Quaternion {
            x: (X87::load(a.x) * first + X87::load(c.x) * second).store(),
            y: (X87::load(c.y) * second + X87::load(a.y) * first).store(),
            z: (X87::load(c.z) * second + X87::load(a.z) * first).store(),
            w: (X87::load(a.w) * first + X87::load(c.w) * second).store(),
        };
        assert!(dot >= 0.0, "the shorter way round");
        assert!(out.w.is_finite() && out.x.is_finite(), "a finite quaternion");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The angles read back from a rotation are those it was made of, to the tables' step: the
    /// yaw from the first column, the pitch with its sign from the third row's middle, and for a
    /// level rotation past a quarter turn, where `m00` is negative, a roll of half a turn.
    #[test]
    fn a_rotation_gives_its_angles_back() {
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, 1.0, -0.2, 0.0);
        let (yaw, pitch, roll) = convert_to_orientation(&rows);
        assert!((yaw - 1.0).abs() < 1.0e-3 && (pitch + 0.2).abs() < 1.0e-3, "{yaw} {pitch}");
        assert_eq!(roll, 0.0, "no roll");
        set_orientation_ypr(&mut rows, 2.5, 0.0, 0.0);
        let (yaw, pitch, roll) = convert_to_orientation(&rows);
        assert!((yaw - 2.5).abs() < 1.0e-3 && pitch.abs() < 1.0e-3, "{yaw} {pitch}");
        assert!((roll.abs() - 2.0 * HALF_PI).abs() < 1.0e-3, "half a turn: {roll}");
    }

    /// A turn about the vertical by 90° is `(0, 0, ±√½, √½)` and back: the trace branch, the
    /// table's `cos(π/2)` of 0 making the rows exact, and the round trip giving them again.
    #[test]
    fn a_quarter_turn_round_trips() {
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, HALF_PI, 0.0, 0.0);
        assert_eq!(&rows[..3], &[0.0, -1.0, 0.0], "the first row of a quarter turn");
        assert_eq!(&rows[4..7], &[1.0, 0.0, 0.0], "the second");
        let q = Quaternion::from_rows(&rows);
        let half = core::f32::consts::FRAC_1_SQRT_2;
        assert!((q.w - half).abs() < 1.0e-6 && q.x == 0.0 && q.y == 0.0, "{q:?}");
        assert!((q.z.abs() - half).abs() < 1.0e-6, "{q:?}");
        let back = q.to_rows();
        assert!(back.iter().zip(&rows).all(|(a, b)| (a - b).abs() < 1.0e-6), "{back:?}");
    }

    /// A half turn has a trace of −1: the largest-diagonal branch (here `m22`, `i = 2`) gives
    /// `(0, 0, ±1, 0)` and converts back to the half turn.
    #[test]
    fn a_half_turn_takes_the_diagonal_branch() {
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, crate::scalar::PI, 0.0, 0.0);
        let q = Quaternion::from_rows(&rows);
        assert_eq!((q.x, q.y, q.w.abs() < 1.0e-6), (0.0, 0.0, true), "{q:?}");
        assert_eq!(q.z.abs(), 1.0, "{q:?}");
        let back = q.to_rows();
        assert!((back[0] + 1.0).abs() < 1.0e-6 && (back[5] + 1.0).abs() < 1.0e-6, "{back:?}");
    }

    /// Slerp's weights: at `t = 0` the start, at `t = 1` the end (both through the arc branch,
    /// whose `sin θ/sin θ` is exactly 1), half way the bisector; between two nearly equal
    /// quaternions (`1 − cos ≤ 0.001`) the linear branch; and an end on the far side is taken
    /// negated, the shorter way.
    #[test]
    fn slerp_follows_the_shorter_arc() {
        let start = Quaternion { w: 1.0, ..Quaternion::default() };
        let half = core::f32::consts::FRAC_1_SQRT_2;
        let end = Quaternion { z: half, w: half, ..Quaternion::default() };
        assert_eq!(start.slerp(end, 0.0), start);
        let whole = start.slerp(end, 1.0);
        assert!((whole.z - half).abs() < 1.0e-6 && (whole.w - half).abs() < 1.0e-6);
        let middle = start.slerp(end, 0.5);
        let eighth = core::f32::consts::FRAC_PI_8;
        assert!((middle.z - cos(HALF_PI - eighth)).abs() < 1.0e-3, "{middle:?}");
        let near = Quaternion { z: 0.01, w: 0.999_95, ..Quaternion::default() };
        let linear = start.slerp(near, 0.5);
        assert_eq!(linear.z, (X87::load(0.0) * 0.5 + X87::load(0.01) * 0.5).store());
        let far = Quaternion { z: -half, w: -half, ..Quaternion::default() };
        let shorter = start.slerp(far, 1.0);
        assert!((shorter.w - half).abs() < 1.0e-6, "the far end negated: {shorter:?}");
    }

    /// Composing with a pitch about the x axis (`SetOrientationYPR(0, p, 0)`) turns the forward
    /// axis up: `(0, 1, 0)` becomes `(0, cos p, sin p)` through the vector Apply, and the
    /// translation stays the first transformation's.
    #[test]
    fn a_pitch_turns_the_forward_axis_up() {
        let mut first = IDENTITY;
        first[3] = 5.0;
        first[7] = 6.0;
        let mut pitch = IDENTITY;
        set_orientation_ypr(&mut pitch, 0.0, 0.5, 0.0);
        let both = compose(&first, &pitch);
        let forward = apply_vector(&both, [0.0, 1.0, 0.0]);
        assert_eq!(forward, [0.0, cos(0.5), sine_of(X87::load(0.5))]);
        assert_eq!(position(&both), [5.0, 6.0, 0.0]);
        let mut moved = both;
        translate(&mut moved, forward);
        assert_eq!(moved[7], forward[1] + 6.0);
        assert_eq!(normalize_vector([0.0, 0.0, 0.0]), [0.0; 3], "zero stays zero");
        assert_eq!(normalize_vector([3.0, 0.0, 4.0]), [0.6, 0.0, 0.8]);
    }

    /// A xorshift generator for the seeded tests: one seed, one sequence.
    struct Seeded(u64);

    impl Seeded {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        /// A value in `[-limit, limit]` on a thousandth.
        fn angle(&mut self, limit: f32) -> f32 {
            let steps = (self.next() >> 40) % 2001;
            (steps as f32 / 1000.0 - 1.0) * limit
        }
    }

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    /// Seeded yaw, pitch and roll make rotations whose rows and columns are unit and apart (the
    /// engine's cosine table is good to about 2e-4), whose rows convert to a unit quaternion
    /// and back to the same rotation, and whose translation is untouched.
    #[test]
    fn seeded_rotations_are_orthonormal_and_round_trip_through_a_quaternion() {
        let mut rng = Seeded(11);
        for case in 0..200 {
            let mut rows = IDENTITY;
            rows[3] = 4.0;
            let (yaw, pitch, roll) = (rng.angle(3.1), rng.angle(1.5), rng.angle(3.1));
            set_orientation_ypr(&mut rows, yaw, pitch, roll);
            assert_eq!((rows[3], rows[7], rows[11]), (4.0, 0.0, 0.0), "translation kept");
            let row = |r: usize| [rows[r * 4], rows[r * 4 + 1], rows[r * 4 + 2]];
            for a in 0..3 {
                assert!((dot(row(a), row(a)) - 1.0).abs() < 2.0e-3, "case {case}: row {a}");
                for b in a + 1..3 {
                    assert!(dot(row(a), row(b)).abs() < 2.0e-3, "case {case}: rows {a} {b}");
                }
            }
            let q = Quaternion::from_rows(&rows);
            let norm = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
            assert!((norm - 1.0).abs() < 1.0e-5, "case {case}: unit {q:?}");
            let back = q.to_rows();
            for (n, (a, b)) in back.iter().zip(&rows).enumerate() {
                let want = if n % 4 == 3 { 0.0 } else { *b };
                assert!((a - want).abs() < 4.0e-3, "case {case} entry {n}: {a} {want}");
            }
        }
    }

    /// Seeded slerps between unit quaternions: `t = 0` gives the start, `t = 1` the end (negated
    /// when it was on the far side), every weighted result is a unit quaternion within the
    /// table's error, and the angle to the start grows with `t`.
    #[test]
    fn seeded_slerps_stay_on_the_sphere_and_run_from_start_to_end() {
        let mut rng = Seeded(21);
        for case in 0..200 {
            let mut random = || {
                Quaternion {
                    x: rng.angle(1.0),
                    y: rng.angle(1.0),
                    z: rng.angle(1.0),
                    w: rng.angle(1.0) + 0.001,
                }
                .normalized()
            };
            let (a, b) = (random(), random());
            let close = |p: Quaternion, q: Quaternion| {
                (p.x - q.x)
                    .abs()
                    .max((p.y - q.y).abs())
                    .max((p.z - q.z).abs())
                    .max((p.w - q.w).abs())
            };
            let same_side = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w >= 0.0;
            let end = if same_side { b } else { Quaternion { x: -b.x, y: -b.y, z: -b.z, w: -b.w } };
            let skip = (1.0 - (a.x * end.x + a.y * end.y + a.z * end.z + a.w * end.w)) <= 0.001;
            assert!(close(a.slerp(b, 0.0), a) < 3.0e-3, "case {case}: start");
            assert!(close(a.slerp(b, 1.0), end) < 3.0e-3, "case {case}: end");
            let mut before = 1.0f32;
            for step in 1..=8 {
                let t = step as f32 / 8.0;
                let at = a.slerp(b, t);
                let norm = at.x * at.x + at.y * at.y + at.z * at.z + at.w * at.w;
                assert!((norm - 1.0).abs() < if skip { 0.02 } else { 4.0e-3 }, "case {case} {t}");
                let cosine = at.x * a.x + at.y * a.y + at.z * a.z + at.w * a.w;
                assert!(cosine <= before + 2.0e-3, "case {case}: the angle grows at {t}");
                before = cosine;
            }
        }
    }

    /// `GEVector::Normalize`: a seeded vector comes out unit length (to the `f32` stores) and in
    /// the same direction; one shorter than the threshold becomes zero.
    #[test]
    fn seeded_vectors_normalize_to_unit_length() {
        let mut rng = Seeded(31);
        for case in 0..200 {
            let v = [rng.angle(50.0), rng.angle(50.0), rng.angle(50.0)];
            let length = dot(v, v).sqrt();
            let n = normalize_vector(v);
            if length < 1.0e-3 {
                continue;
            }
            assert!((dot(n, n) - 1.0).abs() < 1.0e-5, "case {case}: {n:?}");
            assert!(dot(n, v) > 0.0, "case {case}: the same way");
        }
        assert_eq!(normalize_vector([1.0e-5, 0.0, 0.0]), [0.0; 3]);
    }
}
