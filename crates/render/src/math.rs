//! Matrices and projections as the original builds them (`notes/rendering.md` 9).
//!
//! Matrices are 4 × 4 for column vectors, translation in the fourth column, stored row by row:
//! `m[row * 4 + column]`. The engine's world is z-up and its camera looks along +y; the
//! [`SWAP`] matrix turns that into the y-up, z-forward camera space the projections expect.

/// A 4 × 4 matrix for column vectors, row by row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix(pub [f32; 16]);

/// The identity.
pub const IDENTITY: Matrix =
    Matrix([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

/// Swaps y and z, between the engine's camera and the projection (9.1).
pub const SWAP: Matrix =
    Matrix([1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

impl Matrix {
    /// `self × other`: `other` applies first.
    pub fn then_after(&self, other: &Matrix) -> Matrix {
        let (a, b) = (&self.0, &other.0);
        let mut out = [0.0f32; 16];
        for row in 0..4 {
            for column in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += a[row * 4 + k] * b[k * 4 + column];
                }
                out[row * 4 + column] = sum;
            }
        }
        assert!(out.iter().all(|v| v.is_finite() || a.iter().chain(b).any(|x| !x.is_finite())));
        assert!(*self != IDENTITY || out == other.0, "the identity changes nothing");
        Matrix(out)
    }

    /// The matrix applied to the point `(x, y, z, 1)`.
    pub fn apply(&self, point: [f32; 3]) -> [f32; 4] {
        let m = &self.0;
        let mut out = [0.0f32; 4];
        for (row, value) in out.iter_mut().enumerate() {
            *value = m[row * 4] * point[0]
                + m[row * 4 + 1] * point[1]
                + m[row * 4 + 2] * point[2]
                + m[row * 4 + 3];
        }
        // No assertion: this runs twice a vertex (`tests::finite_matrices_keep_points_finite`).
        out
    }

    /// The matrix's upper 3 × 3 applied to the direction `direction`: rotation and scale, no
    /// translation, as Direct3D carries normals and light directions into camera space.
    pub fn rotate(&self, direction: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        // No assertion, as in [`Matrix::apply`]: this runs once a lit vertex.
        core::array::from_fn(|row| {
            m[row * 4] * direction[0]
                + m[row * 4 + 1] * direction[1]
                + m[row * 4 + 2] * direction[2]
        })
    }

    /// A translation.
    pub fn translation(x: f32, y: f32, z: f32) -> Matrix {
        let mut m = IDENTITY;
        (m.0[3], m.0[7], m.0[11]) = (x, y, z);
        assert!(m.0[15] == 1.0);
        assert_eq!((m.0[3], m.0[7], m.0[11]), (x, y, z));
        m
    }
}

/// The perspective projection (`GEViewport::ComputePerspectiveMatrix` 10048c53): the field of
/// view is horizontal; x scales by `1 / tan(fov/2)`, y by `aspect / tan(fov/2)`; depth maps
/// `front..rear` to `0..1`; w is the camera-space z. `inverse_tan` is `1 / tan(fov/2)`.
pub fn perspective(inverse_tan: f32, aspect: f32, front: f32, rear: f32) -> Matrix {
    assert!(rear > front && front > 0.0, "a depth range in front of the camera");
    assert!(inverse_tan > 0.0 && aspect > 0.0);
    let q = rear / (rear - front);
    let matrix = Matrix([
        inverse_tan,
        0.0,
        0.0,
        0.0,
        0.0,
        aspect * inverse_tan,
        0.0,
        0.0,
        0.0,
        0.0,
        q,
        -front * q,
        0.0,
        0.0,
        1.0,
        0.0,
    ]);
    assert!(matrix.0[14] == 1.0, "w is the camera depth");
    matrix
}

/// The orthographic projection (`ComputeOrthographicMatrix` 10048a6f): x scales by
/// `2 / width`, y by that over the view's height-to-width ratio, depth `(z − front) / (rear −
/// front)`, w = 1.
pub fn orthographic(width: f32, height_ratio: f32, front: f32, rear: f32) -> Matrix {
    assert!(width > 0.0 && height_ratio > 0.0 && rear > front);
    let x = 2.0 / width;
    let span = rear - front;
    let matrix = Matrix([
        x,
        0.0,
        0.0,
        0.0,
        0.0,
        x / height_ratio,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0 / span,
        -front / span,
        0.0,
        0.0,
        0.0,
        1.0,
    ]);
    assert!(matrix.0[15] == 1.0, "w stays 1");
    matrix
}

/// The sine of `angle` (radians, within two turns of zero), for a backend that moves vertices by
/// a wave (`command::Ground`): `no_std` has no `sin`, so the angle is brought into `[−π/2, π/2]`
/// and a Taylor polynomial, exact there to a few units in the last place, does the rest.
pub fn sin(angle: f32) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI, TAU};
    assert!(angle.is_finite(), "an angle");
    assert!(angle.abs() <= 2.0 * TAU + 1.0e-3, "within two turns, the bound on the steps below");
    let mut x = angle;
    // At most two steps each way bring it into a turn around zero.
    for _ in 0..2 {
        if x > PI {
            x -= TAU;
        } else if x < -PI {
            x += TAU;
        }
    }
    // sin(π − x) = sin x folds the outer quarters in.
    if x > FRAC_PI_2 {
        x = PI - x;
    } else if x < -FRAC_PI_2 {
        x = -PI - x;
    }
    let x2 = x * x;
    let series = x2 / 156.0 - 1.0;
    let series = series * x2 / 110.0 + 1.0;
    let series = series * x2 / 72.0 - 1.0;
    let series = series * x2 / 42.0 + 1.0;
    let series = series * x2 / 20.0 - 1.0;
    let series = series * x2 / 6.0 + 1.0;
    let value = (x * series).clamp(-1.0, 1.0);
    assert!(x.abs() <= FRAC_PI_2 + 1.0e-5, "folded into the quarter the series is good for");
    assert!(value.abs() <= 1.0, "a sine");
    value
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{IDENTITY, Matrix, SWAP, perspective};

    /// The sine matches its known values and stays within a few millionths of them across two
    /// turns either way.
    #[test]
    fn the_sine_is_close() {
        use core::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};
        assert_eq!(super::sin(0.0), 0.0);
        assert!((super::sin(FRAC_PI_2) - 1.0).abs() < 1.0e-6);
        assert!((super::sin(FRAC_PI_6) - 0.5).abs() < 1.0e-6);
        assert!((super::sin(-PI - FRAC_PI_2) - 1.0).abs() < 1.0e-6, "wrapped");
        for step in -1200..=1200 {
            let angle = step as f32 * 0.01;
            let exact = f64::from(angle).sin();
            assert!((f64::from(super::sin(angle)) - exact).abs() < 4.0e-6, "at {angle}");
        }
    }

    /// Over many matrices, points and directions of the size a scene has, the results are
    /// finite, and the identity moves and turns nothing: what [`Matrix::apply`] and
    /// [`Matrix::rotate`] no longer check a vertex at a time.
    #[test]
    fn finite_matrices_keep_points_finite() {
        let mut state = 0x2545_f491u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 8_388_608.0 - 1.0
        };
        for _ in 0..2_000 {
            let m = Matrix(core::array::from_fn(|_| next() * 1.0e4));
            let point: [f32; 3] = core::array::from_fn(|_| next() * 1.0e4);
            assert!(m.apply(point).iter().all(|v| v.is_finite()), "{m:?} {point:?}");
            assert!(m.rotate(point).iter().all(|v| v.is_finite()), "{m:?} {point:?}");
            assert_eq!(IDENTITY.apply(point), [point[0], point[1], point[2], 1.0]);
            assert_eq!(IDENTITY.rotate(point), point);
        }
    }

    /// The swap is its own inverse; composing applies right to left; a perspective projection
    /// maps the front plane to depth 0 and the rear plane to depth 1.
    #[test]
    fn matrices_compose_and_project() {
        assert_eq!(SWAP.then_after(&SWAP), IDENTITY);
        let moved = Matrix::translation(1.0, 2.0, 3.0);
        assert_eq!(IDENTITY.then_after(&moved).apply([0.0, 0.0, 0.0]), [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(SWAP.apply([1.0, 2.0, 3.0]), [1.0, 3.0, 2.0, 1.0]);
        let p = perspective(1.0, 1.0, 1.0, 10.0);
        let near = p.apply([0.0, 0.0, 1.0]);
        let far = p.apply([0.0, 0.0, 10.0]);
        assert!((near[2] / near[3]).abs() < 1.0e-6);
        assert!((far[2] / far[3] - 1.0).abs() < 1.0e-6);
        assert_eq!(moved.rotate([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0], "directions do not move");
        assert_eq!(SWAP.rotate([1.0, 2.0, 3.0]), [1.0, 3.0, 2.0]);
    }
}
