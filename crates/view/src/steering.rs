//! How the person steers the camera: the original's zoom steps and scrolling speeds
//! (`notes/rendering.md` 9.5), as pure rules the app applies each frame.
//!
//! The original keeps one zoom level from 0 (nearest) to 1 (farthest; a camera reset returns to
//! it) and scales every scroll by `(zoom + 0.5) × (setting + 0.5)`, where the setting is the
//! options form's slider over 100. The edge scroll moves only with the cursor on the screen's
//! outermost pixel, once every 25 ms.

use rts_engine::scalar::cos;

/// The zoom a camera reset sets (`FUN_0051e790` passes 1 to the zoom setter `FUN_0051f2f3`).
pub const ZOOM_RESET: f32 = 1.0;
/// One notch of the wheel changes the zoom by this (`EEUIEWheelZoom::ProcessEvent` 005d9417,
/// the constant at 00825508).
pub const ZOOM_WHEEL_STEP: f32 = 0.05;
/// The edge scroll's step per poll before the zoom and setting factors (`EEAScroll::Execute`
/// 004050fc, the constant at 00825090), in world units.
pub const EDGE_STEP: f32 = 0.25;
/// The edge scroll polls this often (`EEAScroll`'s constructor 0040509d, `TMPoll(0x19)`).
pub const EDGE_POLL_MILLISECONDS: u32 = 25;
/// The keyboard scroll's step per event (`EEUIEKeyboardScroll::ProcessEvent` 005c9070, the
/// constant at 00830b84).
pub const KEY_STEP: f32 = 0.05;
/// The grab scroll's step per pixel of mouse travel (`EEUIEGrabScroll::ProcessEvent` 005c8f00,
/// the constant at 00830b88).
pub const GRAB_STEP: f32 = 0.07;
/// The options form's sliders are read as a hundredth of their value (the constant at
/// 008265b4). The side scroll's slider (`dbuicontrols` 218) runs 150 to 600 and starts at 200;
/// the grab scroll's (444), which the keys share, runs 4 to 100 and starts at 50
/// (`notes/interface.md` 10). This is the grab scroll's start.
pub const SETTING_DEFAULT: f32 = 0.5;
/// The side (edge) scroll's setting at its slider's start: 200 over 100.
pub const SIDE_SETTING_DEFAULT: f32 = 2.0;
/// The largest setting a slider gives: the side scroll's 600 over 100.
pub const SETTING_MAX: f32 = 6.0;

const _: () = assert!(ZOOM_WHEEL_STEP > 0.0 && ZOOM_WHEEL_STEP < 1.0, "a step within the range");
const _: () = assert!(EDGE_POLL_MILLISECONDS > 0, "a poll with a period");

/// The zoom after `notches` turns of the wheel: forward (positive) comes nearer, clamped to
/// 0 to 1.
pub fn zoom_by_wheel(zoom: f32, notches: i32) -> f32 {
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    assert!(notches.unsigned_abs() <= 1000, "a plausible turn");
    #[allow(clippy::cast_precision_loss, reason = "a few notches")]
    let after = (zoom - notches as f32 * ZOOM_WHEEL_STEP).clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&after), "still a zoom level");
    assert!(notches != 0 || after == zoom, "no turn, no change");
    after
}

/// The zoom after one zoom hot key event (`EEUIEHotKeyZoom::ProcessEvent` 005c913c): a step of
/// `0.0035 + 0.0065 × cos(π/2 × (1 − zoom))`, the cosine clamped to 0 to 1, so the step grows
/// from 0.0035 when nearest to 0.01 when farthest; `inward` comes nearer. Clamped to 0 to 1.
pub fn zoom_by_key(zoom: f32, inward: bool) -> f32 {
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    let half_pi = core::f32::consts::FRAC_PI_2;
    let shape = cos(half_pi - zoom * half_pi).clamp(0.0, 1.0);
    let step = shape * 0.0065 + 0.0035;
    let after = if inward { zoom - step } else { zoom + step }.clamp(0.0, 1.0);
    assert!((0.0035..=0.0101).contains(&step), "the step's range");
    assert!(inward || after >= zoom, "outward never comes nearer");
    assert!(!inward || after <= zoom, "inward never goes farther");
    after
}

/// One scroll step of `base` world units scaled by the zoom (0 to 1) and the slider setting (0
/// to [`SETTING_MAX`]), as every scroll scales it: `(zoom + 0.5) × (setting + 0.5) × base`.
pub fn scroll_step(zoom: f32, setting: f32, base: f32) -> f32 {
    assert!((0.0..=1.0).contains(&zoom), "a zoom level");
    assert!((0.0..=SETTING_MAX).contains(&setting), "a slider's hundredth");
    assert!(base >= 0.0 && base.is_finite(), "a step");
    let step = (zoom + 0.5) * (setting + 0.5) * base;
    assert!(step <= 1.5 * (SETTING_MAX + 0.5) * base, "at most the far zoom's, fast setting's");
    assert!(step >= 0.25 * base, "at least the nearest zoom's and slowest setting's");
    step
}

/// Which way the edge scroll moves with the cursor at `mouse` on a `width × height` screen
/// (`FUN_004051a0`): right `+1` on the last column and left `−1` on the first; forward `+1` on
/// the top row and back `−1` on the bottom one. Anywhere inside, `(0, 0)`.
pub fn edge_directions(mouse: (i32, i32), (width, height): (u32, u32)) -> (i8, i8) {
    assert!(width > 1 && height > 1, "a screen with two edges each way");
    let (last_x, last_y) = (
        i32::try_from(width - 1).unwrap_or(i32::MAX),
        i32::try_from(height - 1).unwrap_or(i32::MAX),
    );
    let right = if mouse.0 <= 0 {
        -1
    } else if mouse.0 >= last_x {
        1
    } else {
        0
    };
    let forward = if mouse.1 <= 0 {
        1
    } else if mouse.1 >= last_y {
        -1
    } else {
        0
    };
    assert!((-1..=1).contains(&right) && (-1..=1).contains(&forward), "unit directions");
    assert!(right == 0 || mouse.0 <= 0 || mouse.0 >= last_x, "only on a side edge");
    assert!(forward == 0 || mouse.1 <= 0 || mouse.1 >= last_y, "only on the top or bottom");
    (right, forward)
}

#[cfg(test)]
mod tests {
    use super::{edge_directions, scroll_step, zoom_by_key, zoom_by_wheel};

    /// The wheel moves the zoom a twentieth a notch, forward nearer, and stops at the ends.
    #[test]
    fn the_wheel_steps_a_twentieth() {
        assert!((zoom_by_wheel(0.5, 1) - 0.45).abs() < 1.0e-6);
        assert!((zoom_by_wheel(0.5, -2) - 0.6).abs() < 1.0e-6);
        assert_eq!(zoom_by_wheel(0.02, 1), 0.0, "clamped nearest");
        assert_eq!(zoom_by_wheel(0.99, -3), 1.0, "clamped farthest");
    }

    /// The zoom keys step 0.0035 when nearest and 0.01 when farthest.
    #[test]
    fn the_zoom_keys_step_more_when_far() {
        assert!((zoom_by_key(0.0, false) - 0.0035).abs() < 1.0e-6, "the nearest step");
        assert!((1.0 - zoom_by_key(1.0, true) - 0.01).abs() < 1.0e-5, "the farthest step");
        assert_eq!(zoom_by_key(0.0, true), 0.0, "never nearer than nearest");
        assert_eq!(zoom_by_key(1.0, false), 1.0, "never farther than farthest");
    }

    /// A scroll at the middle zoom and setting is its base step; the far zoom and fast setting
    /// make it 2.25 times as long, the near zoom and slow setting a quarter.
    #[test]
    fn scrolls_scale_by_zoom_and_setting() {
        assert!((scroll_step(0.5, 0.5, 0.25) - 0.25).abs() < 1.0e-6);
        assert!((scroll_step(1.0, 1.0, 0.25) - 0.5625).abs() < 1.0e-6);
        assert!((scroll_step(0.0, 0.0, 0.25) - 0.0625).abs() < 1.0e-6);
    }

    /// Only the outermost pixels scroll: one pixel in from an edge does not.
    #[test]
    fn only_the_outermost_pixels_scroll() {
        let size = (800, 600);
        assert_eq!(edge_directions((0, 300), size), (-1, 0));
        assert_eq!(edge_directions((799, 300), size), (1, 0));
        assert_eq!(edge_directions((400, 0), size), (0, 1));
        assert_eq!(edge_directions((400, 599), size), (0, -1));
        assert_eq!(edge_directions((0, 599), size), (-1, -1), "a corner scrolls both ways");
        assert_eq!(edge_directions((1, 300), size), (0, 0), "one pixel in");
        assert_eq!(edge_directions((798, 598), size), (0, 0));
    }
}
