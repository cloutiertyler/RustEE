//! The scenario editor's camera turns, which act only in the "Isometric" zoom mode inside the
//! editor (`DAT_00918dc4 == 2` and the editor flag `DAT_0091986c`): Rotate (the backquote key
//! held, `EEUIERotateCamera::ProcessEvent` 005d5e71, `EECameraControl::Rotate` 0051dcbe),
//! Revolve (`EEUIERevolveCamera::ProcessEvent` 005d5dd9, `EECameraControl::Revolve` 0051db63)
//! and the return to the home rotation (Home, `EEUIEReturnToHomeRotation::ProcessEvent`
//! 0058ca2a through `SetTargetFirstOrientation_0051ea3e` and
//! `SetTargetSecondOrientation_0051eaf7`). The original keeps the camera as two orientations
//! and a key; the port's camera keeps a yaw and a pitch, so the turns are those two angles
//! **[port]**.

use view::scene::{Camera, ZoomMode};

/// The turn a unit of the mouse's movement makes, in radians (`_DAT_00831130`: π/360, half a
/// degree).
pub const TURN_PER_UNIT: f32 = 0.008_726_646;
/// The home rotation's yaw and pitch (`_DAT_0082f6b8`, π/4, and `_DAT_0082f6bc`, −35 degrees).
pub const HOME_YAW: f32 = core::f32::consts::FRAC_PI_4;
pub const HOME_PITCH: f32 = -0.610_865_24;
const _: () = assert!(TURN_PER_UNIT > 0.0 && HOME_PITCH < 0.0 && HOME_YAW > 0.0);

/// Whether a turn takes effect: in the isometric zoom mode, inside the scenario editor.
pub fn acts(camera: &Camera, in_editor: bool) -> bool {
    let acts = in_editor && camera.zoom_mode == ZoomMode::Isometric;
    assert!(!acts || camera.zoom_mode == ZoomMode::Isometric, "only the isometric mode");
    acts
}

/// The angles Rotate turns by for the mouse's movement `(x, y)`: each times
/// [`TURN_PER_UNIT`], both negated while the zoom level is the first, 0 (005d5e71 compares
/// `DAT_00918db0` with 0.0).
pub fn rotate_angles((x, y): (i32, i32), zoom: f32) -> (f32, f32) {
    #[allow(clippy::cast_precision_loss, reason = "a mouse's movement")]
    let (across, down) = (x as f32 * TURN_PER_UNIT, y as f32 * TURN_PER_UNIT);
    let angles = if zoom == 0.0 { (-across, -down) } else { (across, down) };
    assert!(angles.0.is_finite() && angles.1.is_finite(), "angles");
    assert!(zoom != 0.0 || (angles.0 == -across && angles.1 == -down), "negated at the first");
    angles
}

/// The angles Revolve turns by for the mouse's movement `(x, y)`: each negated, times
/// [`TURN_PER_UNIT`] (005d5dd9).
#[allow(dead_code, reason = "Revolve's binding is not read")]
pub fn revolve_angles((x, y): (i32, i32)) -> (f32, f32) {
    #[allow(clippy::cast_precision_loss, reason = "a mouse's movement")]
    let angles = (-(x as f32) * TURN_PER_UNIT, -(y as f32) * TURN_PER_UNIT);
    assert!(angles.0.is_finite() && angles.1.is_finite(), "angles");
    assert!(x == 0 || angles.0 * x as f32 <= 0.0, "against the movement");
    angles
}

/// Rotate: the camera turns where it stands, looking along its new direction **[likely: the
/// eye keeps its place and the point looked at moves]**. Returns whether it turned.
pub fn rotate(camera: &mut Camera, movement: (i32, i32), (zoom, in_editor): (f32, bool)) -> bool {
    if !acts(camera, in_editor) {
        return false;
    }
    let eye = camera.eye();
    let (yaw, pitch) = rotate_angles(movement, zoom);
    camera.yaw += yaw;
    camera.pitch += pitch;
    camera.set_eye(eye);
    assert!(camera.yaw.is_finite() && camera.pitch.is_finite(), "a camera turned by numbers");
    true
}

/// Revolve: the camera turns about the point it looks at. Returns whether it turned.
#[allow(dead_code, reason = "Revolve's binding is not read")]
pub fn revolve(camera: &mut Camera, movement: (i32, i32), in_editor: bool) -> bool {
    if !acts(camera, in_editor) {
        return false;
    }
    let target = camera.target;
    let (yaw, pitch) = revolve_angles(movement);
    camera.yaw += yaw;
    camera.pitch += pitch;
    assert_eq!(camera.target, target, "the point looked at stays");
    assert!(camera.yaw.is_finite() && camera.pitch.is_finite(), "a camera turned by numbers");
    true
}

/// The return to the home rotation: the first orientation the identity and the second the home
/// yaw and pitch. Returns whether it turned.
pub fn return_to_home(camera: &mut Camera, in_editor: bool) -> bool {
    if !acts(camera, in_editor) {
        return false;
    }
    camera.yaw = HOME_YAW;
    camera.pitch = HOME_PITCH;
    assert_eq!((camera.yaw, camera.pitch), (HOME_YAW, HOME_PITCH), "home");
    true
}

/// A frame's keys for the editor's camera: F2 steps the zoom mode (`EEUIEMGTogglePerspective`),
/// Home (DirectInput 0xc7, pressed) returns to the home rotation, and the backquote (0x29) held
/// rotates by the mouse's movement since `last` (`EEUIERotateCamera`, held). Returns whether
/// the camera turned.
pub fn drive(
    camera: &mut Camera,
    (events, held, mouse): (&[platform::Event], &[u16], (i32, i32)),
    last: &mut (i32, i32),
) -> bool {
    let mut turned = false;
    for event in events {
        match *event {
            platform::Event::KeyDown(key) if platform::scan_code(key) == Some(0x3c) => {
                let (mode, _) = camera.zoom_mode.next();
                camera.set_zoom_mode(mode);
            }
            platform::Event::KeyDown(platform::KEY_HOME) => {
                turned |= return_to_home(camera, true);
            }
            _ => {}
        }
    }
    let rotating = held.iter().any(|k| platform::scan_code(*k) == Some(0x29));
    if rotating && *last != (-1, -1) && mouse != (-1, -1) {
        let movement = (mouse.0 - last.0, mouse.1 - last.1);
        turned |= rotate(camera, movement, (crate::scene::zoom_of(camera), true));
    }
    *last = mouse;
    assert!(*last == mouse, "the mouse remembered");
    turned
}

#[cfg(test)]
mod tests {
    use super::*;

    fn isometric() -> Camera {
        let mut camera = Camera::top_down((10.0, 20.0, 0.0), 1.0);
        camera.set_zoom_mode(ZoomMode::Isometric);
        camera
    }

    /// The turns act only in the editor's isometric mode (`DAT_00918dc4 == 2`, `DAT_0091986c`).
    #[test]
    fn the_turns_act_only_in_the_editors_isometric_mode() {
        let mut normal = Camera::top_down((10.0, 20.0, 0.0), 1.0);
        let before = (normal.yaw, normal.pitch);
        assert!(!rotate(&mut normal, (5, 5), (0.5, true)));
        assert!(!revolve(&mut normal, (5, 5), true));
        assert!(!return_to_home(&mut normal, true));
        let mut outside = isometric();
        assert!(!revolve(&mut outside, (5, 5), false));
        assert_eq!((normal.yaw, normal.pitch), before, "unturned");
    }

    /// Rotate turns by the movement times π/360, both negated at the first zoom level; Revolve
    /// by the negated movement.
    #[test]
    fn the_angles_are_the_movement_times_half_a_degree() {
        let (x, y) = rotate_angles((10, -4), 0.5);
        assert!(
            (x - 10.0 * TURN_PER_UNIT).abs() < 1.0e-7 && (y + 4.0 * TURN_PER_UNIT).abs() < 1.0e-7
        );
        assert_eq!(rotate_angles((10, -4), 0.0), (-x, -y), "negated at the first level");
        assert_eq!(revolve_angles((10, -4)), (-x, -y));
        assert!((TURN_PER_UNIT - core::f32::consts::PI / 360.0).abs() < 1.0e-7);
    }

    /// Revolve keeps the point looked at; Rotate keeps the eye; Home sets yaw 45 and pitch −35.
    #[test]
    fn revolve_keeps_the_point_rotate_keeps_the_eye_and_home_sets_the_angles() {
        let mut camera = isometric();
        assert!(revolve(&mut camera, (20, 10), true));
        assert_eq!(camera.target, (10.0, 20.0, 0.0));
        assert!(camera.yaw < core::f32::consts::FRAC_PI_4, "turned against the movement");
        let eye = camera.eye();
        assert!(rotate(&mut camera, (20, 10), (0.5, true)));
        let after = camera.eye();
        assert!(eye.iter().zip(after).all(|(a, b)| (a - b).abs() < 1.0e-3), "the eye stays");
        assert!(return_to_home(&mut camera, true));
        assert_eq!((camera.yaw, camera.pitch), (HOME_YAW, HOME_PITCH));
        assert!((HOME_PITCH.to_degrees() + 35.0).abs() < 1.0e-3);
    }
}
