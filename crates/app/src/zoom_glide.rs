//! The zoom's glide (`notes/rendering.md` 9.5): a change of zoom level keys the camera's new
//! pitch and offset over 0.3 seconds rather than taking them at once, as the wheel and the zoom
//! keys do through `EECameraControl::SetZoom` (0051f2f3): `BuildZoomKey_0051ddd7` with the
//! seconds `_DAT_008254e8` (0.3) and no cut, paced by `SetTargetKey_0051e79c`
//! (`view::cinematic::Glide`: 15 over the offset's change times the rate, at most 2.5 times
//! it). A scroll cuts to the key: `EECameraControl::Scroll` (0051e2e6) sets the camera's
//! orientation for the zoom and its cut flag (`+0xfc`), so a glide under way ends there. In the
//! isometric zoom mode the zoom changes nothing (`BuildZoomKey` skips mode 2).
//!
//! Simplified: the glide carries the pitch and the offset alone, the point looked at following
//! the steering as it goes **[port: the original's key carries the point too, which a scroll
//! cuts]**.

use view::cinematic::{Glide, Key, Pose};
use view::scene::{Camera, Lens, ZoomMode};

/// The zoom key's seconds (`_DAT_008254e8`, read from the user's `Empire Earth.exe`).
pub const SECONDS: f32 = 0.3;

/// The seconds of the key a scroll builds in the isometric mode (`EECameraControl::Scroll`
/// 0051e2e6: the key's seconds field is 1.0, `local_78`), whose pace `SetTargetKey_0051e79c`
/// takes from the distance to go.
pub const SCROLL_SECONDS: f32 = 1.0;

/// The camera's glide toward its zoom key, if one is under way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ZoomGlide {
    glide: Option<Glide>,
}

impl ZoomGlide {
    /// After the frame's steering, which left `camera` at its key's pitch and offset: with the
    /// zoom changed since `shown` (the camera as last drawn), the camera glides there from what
    /// was shown, `seconds` of this frame on; a move of the point looked at cuts to the key,
    /// except in the isometric mode, where `Scroll` builds its key without the cut flag and the
    /// point glides too (a scroll's key takes [`SCROLL_SECONDS`], a zoom's [`SECONDS`]).
    /// While a unit is followed (`followed`) a zoom cuts: the frame's update rebuilds the key
    /// round the unit (`UpdateFrame_0051ee75`), and `SetTargetKey_0051e79c` then paces it by the
    /// distance to the unit alone, at least 15 tiles a second and with no cap, which the camera,
    /// already on the unit, covers within the frame.
    pub fn follow(
        &mut self,
        camera: &mut Camera,
        shown: &Camera,
        (seconds, followed): (f32, bool),
    ) {
        assert!(seconds >= 0.0 && seconds.is_finite(), "time runs forward");
        let isometric = camera.zoom_mode == ZoomMode::Isometric;
        let moved = camera.target != shown.target;
        let gliding = !followed
            && matches!(camera.lens, Lens::Perspective { .. })
            && camera.yaw == shown.yaw
            && (!moved || isometric);
        if !gliding {
            self.glide = None;
            return;
        }
        // The point glides only in the isometric mode: elsewhere it is the same at both ends. A
        // frame with no scroll keeps the point a glide under way is heading for.
        let point =
            |c: &Camera| if isometric { [c.target.0, c.target.1, c.target.2] } else { [0.0; 3] };
        let heading = self.glide.map_or(point(shown), |g| g.target().focus);
        let focus = if isometric && !moved { heading } else { point(camera) };
        let key = Pose { focus, ..Pose::of(camera) };
        let pose = |c: &Camera| Pose { focus: point(c), ..Pose::of(c) };
        let rekey = match self.glide {
            Some(glide) => glide.target() != key,
            None => pose(shown) != key,
        };
        if rekey {
            let mut glide = self.glide.unwrap_or_else(|| Glide::still(pose(shown)));
            let seconds = if moved && isometric { SCROLL_SECONDS } else { SECONDS };
            glide.toward(Key { pose: key, seconds });
            self.glide = Some(glide);
        }
        let Some(glide) = self.glide.as_mut() else { return };
        glide.advance(seconds);
        let now = glide.pose();
        camera.distance = -now.offset;
        if !isometric {
            // The isometric mode's pitch is the camera's own, left as it is (a slerp of two equal
            // orientations would only add rounding).
            camera.pitch = now.pitch;
        }
        if isometric {
            camera.target = (now.focus[0], now.focus[1], now.focus[2]);
        }
        if glide.arrived() {
            self.glide = None;
        }
        assert!(isometric || camera.pitch < 0.0, "looking down");
        assert!(camera.distance.is_finite(), "an offset on numbers");
    }

    /// Whether a glide is under way.
    #[cfg(test)]
    pub fn gliding(&self) -> bool {
        let gliding = self.glide.is_some();
        assert!(self.glide.is_none_or(|g| !g.arrived()), "an arrived glide is dropped");
        gliding
    }
}

#[cfg(test)]
mod tests {
    use super::ZoomGlide;
    use view::scene::Camera;

    /// A notch of the wheel at the farthest zoom (1 to 0.95) moves the offset by about 1.02, so
    /// the pace is the most, 2.5 over 0.3 s, and the glide takes 0.12 s: half way at 0.06 s, the
    /// key at 0.12 s; a scroll in the middle of it cuts to the key.
    #[test]
    fn a_zoom_glides_to_its_key_and_a_scroll_cuts() {
        let shown = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        let mut camera = shown;
        camera.zoom_to(0.95);
        let key = (camera.pitch, camera.distance);
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.06, false));
        assert!(glide.gliding(), "under way");
        let half = (shown.distance + key.1) * 0.5;
        assert!((camera.distance - half).abs() < 1.0e-3, "half way: {}", camera.distance);
        let mid = camera;
        let mut next = mid;
        next.zoom_to(0.95);
        glide.follow(&mut next, &mid, (0.07, false));
        assert_eq!((next.pitch, next.distance), key, "at the key");
        assert!(!glide.gliding(), "done");
        let mut again = next;
        again.zoom_to(0.9);
        glide.follow(&mut again, &next, (0.01, false));
        assert!(glide.gliding(), "a new key");
        let mut scrolled = again;
        scrolled.zoom_to(0.9);
        scrolled.target.0 += 1.0;
        glide.follow(&mut scrolled, &again, (0.01, false));
        assert!(!glide.gliding(), "a scroll cuts");
        assert_eq!(scrolled.distance, Camera::perspective((11.0, 10.0), 0.0, 0.9).distance);
    }

    /// A zoom while the camera follows a unit is taken at once.
    #[test]
    fn a_zoom_while_following_cuts() {
        let shown = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        let mut camera = shown;
        camera.zoom_to(0.5);
        let key = camera;
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.01, true));
        assert!(!glide.gliding(), "nothing to glide");
        assert_eq!(camera, key, "at the key");
    }

    /// The key's seconds are 0.3 (`_DAT_008254e8`).
    #[test]
    fn the_key_takes_three_tenths_of_a_second() {
        assert_eq!(super::SECONDS, 0.3);
    }

    /// With no zoom change since the last frame nothing glides and the camera is left alone.
    #[test]
    fn an_unchanged_zoom_does_not_glide() {
        let shown = Camera::perspective((10.0, 10.0), 0.0, 0.5);
        let mut camera = shown;
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.016, false));
        assert!(!glide.gliding());
        assert_eq!(camera, shown);
    }

    /// The top-down camera takes its key at once, with no glide.
    #[test]
    fn the_orthographic_camera_does_not_glide() {
        let shown = Camera::top_down((10.0, 10.0, 0.0), 1.0);
        let mut camera = Camera::top_down((10.0, 10.0, 0.0), 2.0);
        let wanted = camera;
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.016, false));
        assert!(!glide.gliding(), "orthographic");
        assert_eq!(camera, wanted);
    }

    /// In the isometric mode a zoom glides the offset and leaves the pitch alone
    /// (`BuildZoomKey_0051ddd7` keys the offset in every mode and skips the orientation in
    /// mode 2), and a scroll does not cut: its key (1 second, no cut flag) glides the point too,
    /// the point still short of its key a frame later, and a frame with no scroll keeps going.
    #[test]
    fn the_isometric_mode_glides_the_offset_and_the_scrolled_point() {
        let mut shown = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        shown.set_zoom_mode(view::scene::ZoomMode::Isometric);
        let mut camera = shown;
        camera.zoom_to(0.5);
        assert_eq!(camera.pitch, shown.pitch, "the isometric zoom keeps the pitch");
        let key = camera.distance;
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.05, false));
        assert!(glide.gliding(), "the zoom glides");
        assert!(camera.distance < shown.distance && camera.distance > key, "part of the way");
        assert_eq!(camera.pitch, shown.pitch, "the pitch stays");
        // A scroll in the same mode: the point's key is not a cut.
        let mid = camera;
        let mut scrolled = mid;
        scrolled.zoom_to(0.5); // each frame's steering keys the zoom's offset again
        scrolled.target.0 += 0.25;
        glide.follow(&mut scrolled, &mid, (0.01, false));
        assert!(glide.gliding(), "a scroll glides in the isometric mode");
        assert!(scrolled.target.0 > mid.target.0 && scrolled.target.0 < mid.target.0 + 0.25);
        // No input the next frame: the point goes on toward its key.
        let before = scrolled;
        let mut idle = before;
        idle.zoom_to(0.5);
        glide.follow(&mut idle, &before, (0.05, false));
        assert!(idle.target.0 > before.target.0, "still gliding: {:?}", idle.target);
        let mut last = idle;
        for _ in 0..200 {
            let mut next = last;
            next.zoom_to(0.5);
            glide.follow(&mut next, &last, (0.05, false));
            last = next;
            if !glide.gliding() {
                break;
            }
        }
        assert!(!glide.gliding(), "it arrives");
        assert!((last.target.0 - (mid.target.0 + 0.25)).abs() < 1.0e-4, "at the scrolled point");
        assert_eq!(last.distance, key, "at the zoom's offset");
    }

    /// A turn of the camera (yaw) cuts to the key as a scroll does, and the glide under way is
    /// dropped.
    #[test]
    fn a_turn_cuts_to_the_key() {
        let shown = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        let mut camera = shown;
        camera.zoom_to(0.8);
        let mut glide = ZoomGlide::default();
        glide.follow(&mut camera, &shown, (0.01, false));
        assert!(glide.gliding());
        let mid = camera;
        let mut turned = mid;
        turned.zoom_to(0.8);
        turned.yaw += 0.5;
        let wanted = turned;
        glide.follow(&mut turned, &mid, (0.01, false));
        assert!(!glide.gliding());
        assert_eq!(turned, wanted, "taken at once");
    }

    /// A zoom a glide is already heading for is not re-keyed: the same key frame after frame
    /// reaches it in the same time as one key (0.12 s for a notch at the farthest zoom).
    #[test]
    fn the_same_key_each_frame_arrives_when_one_key_would() {
        let shown = Camera::perspective((10.0, 10.0), 0.0, 1.0);
        let mut target = shown;
        target.zoom_to(0.95);
        let key = (target.pitch, target.distance);
        let mut glide = ZoomGlide::default();
        let mut last = shown;
        let mut frames = 0;
        loop {
            let mut camera = target;
            glide.follow(&mut camera, &last, (0.02, false));
            last = camera;
            frames += 1;
            if !glide.gliding() {
                break;
            }
            assert!(frames < 20, "it arrives");
        }
        assert_eq!((last.pitch, last.distance), key);
        assert!((5..=7).contains(&frames), "about 0.12 s in 0.02 s frames: {frames}");
    }
}
