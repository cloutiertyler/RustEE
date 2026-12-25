//! The minimap's view outline: the four points `EEMiniMap` keeps for the lines the minimap
//! joins (`MiniMapComputeViewQuad_00515611`, the lines `EEUIMiniMap::CopyData` 0065df8a sets).
//!
//! The outline is not the ground the camera really shows. The original takes the camera's
//! viewport (the rows between the bars, `scene::PLAY_BAND`) and rebuilds its transformation: the yaw of the view's forward axis
//! (`UMArcTan2(-x, y)`), a pitch of −30° whatever the zoom's (`DAT_0082c5c4`), no roll, and the
//! eye no lower than 5 (`DAT_0082c59c`). The rays through the viewport's four corners are then
//! met with sea level, height 0 (`ScreenPointToGround_00515921`), and the points carried onto
//! the minimap's 128-pixel texture. The near edge keeps its width, and each side is cut to that
//! width or to 32 of the texture's pixels, whichever is more (`DAT_0082c5a0`), measured from the
//! near corner, so the outline changes its size with the eye's height alone.

use crate::minimap_cells::Placement;
use crate::scene::Camera;
use rts_engine::scalar::sqrt;

/// The outline's pitch (`DAT_0082c5c4`, −0.5235988).
const PITCH: f32 = -core::f32::consts::FRAC_PI_6;
/// The least height the outline's eye stands at (`DAT_0082c59c`).
const EYE_LEAST: f32 = 5.0;
/// The least length the sides may reach, in the texture's pixels (`DAT_0082c5a0`).
const SIDE_LEAST: f32 = 32.0;

/// The outline's corners on the minimap's texture (its pixels, from its top left): the near
/// left, the far left, the far right and the near right (`+4`, `+0x14`, `+0x1c`, `+0xc`), in the
/// order the four lines join them; `None` when a ray through a corner never comes down.
pub fn corners(
    camera: &Camera,
    (width, height): (u32, u32),
    placement: &Placement,
) -> Option<[(f32, f32); 4]> {
    assert!(width > 0 && height > 0, "a frame with pixels");
    let mut eye = camera.eye();
    eye[2] = eye[2].max(EYE_LEAST);
    let mut tilted = *camera;
    tilted.pitch = PITCH;
    tilted.lift = 0.0;
    tilted.set_eye(eye);
    let projector = tilted.projector(width, height);
    #[allow(clippy::cast_precision_loss, reason = "a frame's pixels")]
    let (right, bottom) = (width as f32, height as f32);
    let on_map = |corner: (f32, f32)| {
        projector.ground_point(corner, 0.0, f32::MAX).map(|p| placement.pixel.apply(p))
    };
    let (top, bottom) = (bottom * tilted.band.0, bottom * tilted.band.1);
    let near_left = on_map((0.0, bottom))?;
    let near_right = on_map((right, bottom))?;
    let reach = distance(near_left, near_right).max(SIDE_LEAST);
    let far_left = held(near_left, on_map((0.0, top))?, reach);
    let far_right = held(near_right, on_map((right, top))?, reach);
    let found = [near_left, far_left, far_right, near_right];
    assert!(found.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "points of the texture");
    assert!(distance(near_left, far_left) <= reach * 1.001, "a side no longer than its reach");
    Some(found)
}

/// `to`, or the point `reach` from `from` towards it when it lies farther.
fn held(from: (f32, f32), to: (f32, f32), reach: f32) -> (f32, f32) {
    assert!(reach >= SIDE_LEAST, "a side's reach");
    let length = distance(from, to);
    if length <= reach {
        return to;
    }
    let share = reach / length;
    assert!(share < 1.0, "only a longer side is cut");
    (from.0 + (to.0 - from.0) * share, from.1 + (to.1 - from.1) * share)
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (x, y) = (a.0 - b.0, a.1 - b.1);
    sqrt(x * x + y * y)
}

#[cfg(test)]
mod tests {
    use super::{corners, distance, held};
    use crate::minimap_cells::Placement;
    use crate::scene::Camera;

    /// The outline from the farthest zoom: worked by hand from the eye's height, with the pitch
    /// at −30° and the field 30° across, the near and far rays 30° ± 11.36° below level at 4:3.
    /// A map of 50 by 50 gives 127 / (50 √2) texture pixels a tile.
    #[test]
    fn the_outline_is_the_view_at_thirty_degrees() {
        let placement = Placement::new(50, 50);
        let camera = Camera::perspective((50.0, 50.0), 0.0, 1.0);
        let found = corners(&camera, (800, 600), &placement).expect("all four come down");
        let [near_left, far_left, far_right, near_right] = found;
        let eye = f64::from(camera.eye()[2]);
        let (sine, cosine) = (0.5f64, 0.75f64.sqrt());
        let half = 15.0f64.to_radians().tan();
        let down = half * 0.75;
        // Along the ray (x, 1, y) in the camera's axes, the height falls by `sine - y cosine`.
        let scale = 127.0 / (50.0 * 2.0f64.sqrt());
        let near = 2.0 * half * eye / (sine + down * cosine) * scale;
        let got = f64::from(distance(near_left, near_right));
        assert!((got - near).abs() < 0.01, "the near edge: {got} for {near}");
        let reach = near.max(32.0);
        for (a, b) in [(near_left, far_left), (near_right, far_right)] {
            assert!(f64::from(distance(a, b)) <= reach + 0.01, "a side is held to {reach}");
        }
        assert!(distance(far_left, far_right) > distance(near_left, near_right), "widening");
    }

    /// The zoom's pitch does not reach the outline: at the nearest zoom, level with the ground,
    /// the eye is raised to 5 and all four corners still come down.
    #[test]
    fn the_nearest_zoom_still_outlines_the_ground() {
        let placement = Placement::new(50, 50);
        let camera = Camera::perspective((50.0, 50.0), 0.0, 0.0);
        assert!(camera.eye()[2] < 5.0, "a low eye");
        let found = corners(&camera, (800, 600), &placement).expect("all four come down");
        let mut raised = camera;
        let mut eye = raised.eye();
        eye[2] = 5.0;
        raised.set_eye(eye);
        let same = corners(&raised, (800, 600), &placement).unwrap();
        for (a, b) in found.iter().zip(same) {
            assert!(distance(*a, b) < 0.01, "the same outline from a height of 5");
        }
        assert!(distance(found[0], found[3]) > 1.0, "an outline of some width");
    }

    /// A side longer than the reach ends on its line at the reach; a shorter one is left.
    #[test]
    fn a_side_is_cut_to_its_reach() {
        assert_eq!(held((1.0, 1.0), (1.0, 101.0), 40.0), (1.0, 41.0));
        assert_eq!(held((1.0, 1.0), (1.0, 31.0), 40.0), (1.0, 31.0));
    }
}
