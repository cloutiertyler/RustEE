//! The scenario editor's rotation (`EEUIFSEBRotation`, `EESEARotateUnits::Execute` 0059a63f),
//! applied to a unit in an unpacked players chunk.
//!
//! The editor's rotate button steps through eight facings, 45 degrees apart
//! (`EEUIFSEBRotation::ButtonUp` 0058a2e5 wraps an index 0 to 7; `GetAngle` 0058a3a7 maps it to
//! an angle), and sets each selected complex unit's transformation to a turn about the vertical
//! by that angle (the import it calls with `(angle, 0, 0)`) **[likely: the matrix calls are
//! engine imports not read]**. A complex unit's transformation is row by row with the
//! translation in column 3; the campaign's units turn as `[c, −s; s, c]` in the upper left,
//! which the turn written here matches. The rows' tilt to the ground is not kept: the game seats
//! units on the ground when it loads them **[likely]**. Plain units have no facing.

use crate::Error;
use crate::index;
use crate::players;

/// The editor's facings: `GetAngle`'s angle for each index, in radians.
pub const ANGLES: [f32; 8] = [
    core::f32::consts::FRAC_PI_4,
    0.0,
    -core::f32::consts::FRAC_PI_4,
    -core::f32::consts::FRAC_PI_2,
    -3.0 * core::f32::consts::FRAC_PI_4,
    core::f32::consts::PI,
    3.0 * core::f32::consts::FRAC_PI_4,
    core::f32::consts::FRAC_PI_2,
];

/// Each facing's cosine and sine, so that the crate needs no trigonometry: the angles are
/// multiples of 45 degrees.
pub const TURNS: [(f32, f32); 8] = {
    let half = core::f32::consts::FRAC_1_SQRT_2;
    [
        (half, half),
        (1.0, 0.0),
        (half, -half),
        (0.0, -1.0),
        (-half, -half),
        (-1.0, 0.0),
        (-half, half),
        (0.0, 1.0),
    ]
};
const _: () = assert!(ANGLES.len() == TURNS.len(), "a turn per facing");

/// Turns complex unit `unit_id` to facing `facing` (an index into [`ANGLES`]) in an unpacked
/// players chunk, in place, keeping its translation. Returns whether a complex unit had that
/// id; a facing out of range is refused.
pub fn set_facing(chunk: &mut [u8], unit_id: u32, facing: u32) -> Result<bool, Error> {
    let Some(&turn) = TURNS.get(index(facing)) else { return Err(Error::Malformed) };
    assert!(facing < 8, "one of eight facings");
    assert!(turn.0.abs() <= 1.0 && turn.1.abs() <= 1.0, "a cosine and a sine");
    set_turn(chunk, unit_id, turn)
}

/// Turns complex unit `unit_id` to the yaw whose cosine and sine these are, as [`set_facing`]
/// does for its eight: the editor's right drag turns the selection to any angle
/// (`EESEARotateUnits::Execute` 0059a63f). Returns whether a complex unit had that id.
pub fn set_turn(chunk: &mut [u8], unit_id: u32, (cos, sin): (f32, f32)) -> Result<bool, Error> {
    if !(cos.is_finite() && sin.is_finite()) {
        return Err(Error::Malformed);
    }
    let mut found = None;
    players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && found.is_none() {
            found = Some(u);
        }
    })?;
    let Some(unit) = found else { return Ok(false) };
    let (Some(position_at), Some(transform)) = (unit.position_at, unit.transform) else {
        return Ok(false);
    };
    // The transformation follows the 12 position bytes.
    let start = index(position_at + 12);
    let rows = [cos, -sin, 0.0, transform[3], sin, cos, 0.0, transform[7], 0.0, 0.0, 1.0];
    for (slot, value) in rows.iter().enumerate() {
        chunk[start + slot * 4..start + slot * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    let mut again = None;
    players::read(chunk, &mut |_| {}, &mut |u| {
        if u.unit_id == unit_id && again.is_none() {
            again = u.transform;
        }
    })?;
    let again = again.expect("still complex");
    assert_eq!(again[0].to_bits(), cos.to_bits(), "the turn reads back");
    assert_eq!(again[3].to_bits(), transform[3].to_bits(), "the translation is kept");
    assert_eq!(again[11].to_bits(), transform[11].to_bits(), "and the height");
    Ok(true)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    /// Each facing's cosine and sine are those of its angle, within a float's rounding.
    #[test]
    fn the_turns_are_the_angles() {
        for (angle, (cos, sin)) in ANGLES.iter().zip(TURNS) {
            let (c, s) = (f64::from(*angle).cos(), f64::from(*angle).sin());
            assert!((c - f64::from(cos)).abs() < 1e-6, "cosine of {angle}");
            assert!((s - f64::from(sin)).abs() < 1e-6, "sine of {angle}");
        }
        assert_eq!(set_facing(&mut [], 1, 8), Err(Error::Malformed), "eight facings");
    }
}
