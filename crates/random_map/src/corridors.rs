//! The plug-in's corridors (`FUN_100137d2`; `notes/random_maps.md` 5.11): every resource and
//! herd animal placed for a record keeps a path to the nearest point its record already holds,
//! by marking a band of cells occupied, so later placements leave the way open.
//!
//! The band is drawn with the engine's `GE2DPoint::InterpolateTo` (`lle` 10025325), which this
//! module also ports: the points from one point toward another at a fixed step along the
//! normalized direction, while the line's parameter is below the end's, then the end itself.

use crate::positions::normalized;
use rts_engine::scalar::X87;

/// Points one interpolated line holds at most: the longest line across the largest map at
/// step 1, with room to spare.
pub const LINE_MAX: usize = 1024;
/// A corridor's width (`DAT_10017240`, 0.75), of which half lies to either side.
pub const WIDTH: f32 = 0.75;
/// The yaw that turns the line's direction square (`DAT_10017140`, `π/2` as an `f32`).
const QUARTER_TURN: f32 = f32::from_bits(0x3fc9_0fdb);

/// `GE2DPoint::InterpolateTo(from, to, step)`: the direction `to − from` (stored) normalized
/// (`GEVector::Normalize`) and scaled by `step`; the end's parameter solved on `x`, or on `y`
/// when the direction has no `x` (`GE3DLine::SolveForX`, `SolveForY`: `(to − from) / d`,
/// stored); then the point at each parameter `0, step, 2·step, …` (each `d · t + from`, stored)
/// while the parameter, summed on the stack from the stored one, is below the end's; then `to`.
/// Equal points give `to` alone. Returns how many points were written to `out`.
pub fn interpolate(from: (f32, f32), to: (f32, f32), step: f32, out: &mut [(f32, f32)]) -> usize {
    assert!(out.len() >= 2, "room for a point and the end");
    assert!(step > 0.0, "a step forward");
    if from == to {
        out[0] = to;
        return 1;
    }
    let delta = ((X87::load(to.0) - from.0).store(), (X87::load(to.1) - from.1).store());
    let unit = normalized(delta);
    let direction = ((X87::load(unit.0) * step).store(), (X87::load(unit.1) * step).store());
    let end = if direction.0 != 0.0 {
        ((X87::load(to.0) - from.0) / direction.0).store()
    } else if direction.1 != 0.0 {
        ((X87::load(to.1) - from.1) / direction.1).store()
    } else {
        0.0
    };
    let mut count = 0usize;
    let mut parameter = X87::load(0.0);
    let mut stored = 0.0f32;
    while parameter < end && count + 1 < out.len() {
        let x = (X87::load(direction.0) * stored + from.0).store();
        let y = (X87::load(direction.1) * stored + from.1).store();
        out[count] = (x, y);
        count += 1;
        // `fadd` then `fst`: the sum compared as it stands, the stored one used next.
        parameter = X87::load(stored) + step;
        stored = parameter.store();
    }
    out[count] = to;
    count += 1;
    assert!(count <= out.len());
    assert!(out[count - 1] == to, "the line ends at its end");
    count
}

/// Marks the corridor from `from` to `to` in `occupied` (`grid × grid`, indexed `y · grid +
/// x`): the direction `to − from` (stored) turned a quarter (`SetOrientationYPR(π/2, 0, 0)` and
/// `Apply`), normalized and scaled by half the width; then, for every point of the line from
/// `from` to `to` at step 1, the line across it from `point + side` to `point − side` at step 1,
/// each point's cell (its floors) marked when it lies in the grid. Returns the cells marked.
pub fn mark(
    occupied: &mut [bool],
    grid: i32,
    (from, to): ((f32, f32), (f32, f32)),
    width: f32,
) -> u32 {
    assert!(grid > 0 && occupied.len() >= usize::try_from(grid * grid).expect("small"));
    assert!(width > 0.0, "a corridor has a width");
    let half = (X87::load(width) * 0.5).store();
    let delta = ((X87::load(to.0) - from.0).store(), (X87::load(to.1) - from.1).store());
    let turned = crate::clumps::turned(QUARTER_TURN, [delta.0, delta.1, 0.0]);
    let unit = normalized((turned[0], turned[1]));
    let side = ((X87::load(unit.0) * half).store(), (X87::load(unit.1) * half).store());
    let mut line = [(0.0f32, 0.0f32); LINE_MAX];
    let mut across = [(0.0f32, 0.0f32); LINE_MAX];
    let length = interpolate(from, to, 1.0, &mut line);
    let mut marked = 0u32;
    for point in &line[..length] {
        let near = ((X87::load(point.0) + side.0).store(), (X87::load(side.1) + point.1).store());
        let far = ((X87::load(point.0) - side.0).store(), (X87::load(point.1) - side.1).store());
        let count = interpolate(near, far, 1.0, &mut across);
        for cell in &across[..count] {
            let (x, y) = (crate::catalog::floor(cell.0), crate::catalog::floor(cell.1));
            if (0..grid).contains(&x) && (0..grid).contains(&y) {
                occupied[usize::try_from(y * grid + x).expect("inside")] = true;
                marked += 1;
            }
        }
    }
    assert!(length >= 1, "a line holds its end");
    assert!(marked <= u32::try_from(LINE_MAX * LINE_MAX).expect("small"));
    marked
}

#[cfg(test)]
mod tests {
    use super::{interpolate, mark};

    /// A line along an axis holds every whole step and then its end; a line of equal points is
    /// its end alone; a diagonal line steps by one along its own direction.
    #[test]
    fn lines_step_toward_their_end() {
        let mut out = [(0.0f32, 0.0f32); 16];
        let count = interpolate((1.0, 2.0), (4.5, 2.0), 1.0, &mut out);
        assert_eq!(&out[..count], &[(1.0, 2.0), (2.0, 2.0), (3.0, 2.0), (4.0, 2.0), (4.5, 2.0)]);
        assert_eq!(interpolate((3.0, 3.0), (3.0, 3.0), 1.0, &mut out), 1);
        assert_eq!(out[0], (3.0, 3.0));
        let count = interpolate((0.0, 0.0), (3.0, 4.0), 1.0, &mut out);
        assert_eq!(count, 6, "five steps of one on a line of length five, then the end");
        assert_eq!(out[count - 1], (3.0, 4.0));
        assert!((out[1].0 - 0.6).abs() < 1.0e-6 && (out[1].1 - 0.8).abs() < 1.0e-6);
    }

    /// A corridor along an axis marks the cells of the line and none far from it; one off the
    /// grid marks nothing.
    #[test]
    fn corridors_mark_a_band() {
        let grid = 16;
        let mut occupied = [false; 256];
        let marked = mark(&mut occupied, grid, ((2.0, 5.0), (9.0, 5.0)), 0.75);
        assert!(marked > 0);
        assert!((2..=9).all(|x| occupied[5 * 16 + x] || occupied[4 * 16 + x]), "along the line");
        assert!(occupied.iter().enumerate().all(|(i, o)| !o || (3..=6).contains(&(i / 16))));
        let mut none = [false; 256];
        assert_eq!(mark(&mut none, grid, ((-40.0, -40.0), (-30.0, -40.0)), 0.75), 0);
    }
}
