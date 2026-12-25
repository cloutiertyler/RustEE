//! Where a sound in the world is heard: its volume and pan from where it lands on the screen
//! (`FUN_0062ecd1`, which every unit class's `GetSoundParameters` calls; `notes/sound.md` 3).
//!
//! A sound on a tile the local player does not see right now is silent. Otherwise it pans once
//! it is more than a quarter of the screen's half-width off centre, fades once it is off the
//! screen (silent a quarter of the half-width out; not when it is within 5 units of the
//! camera itself), and fades with depth beyond 27 units (gone at 35) or behind the camera.
//! The original's top-down view is orthographic, which reports a depth of 1 for every point,
//! so only the pan and the edge fades act there; normal play's perspective view fades what lies
//! far up the screen too.

/// The pan stays 0 within this share of the half-width either side of centre **[sure]**.
pub const PAN_DEAD_ZONE: f32 = 0.25;
/// The pan's growth beyond the dead zone per half-width: `DAT_00942540`, which a static
/// initializer (file offset 0x2285ad) sets to `1 / (1 - 0.25)` **[sure]**, so the pan is full
/// at the screen's edge.
pub const PAN_SLOPE: f32 = 1.0 / (1.0 - PAN_DEAD_ZONE);
/// Within this squared distance of the camera (`DAT_00918328`, its eye), a sound never fades at the edges
/// **[sure]** (`DAT_00833ac4`).
pub const NEAR_SQUARED: f32 = 25.0;
/// How far past the screen's edge the fade reaches silence, in half-widths (`DAT_00833abc`).
pub const EDGE_REACH: f32 = 0.25;
/// The fade per half-width beyond the screen's edge: `DAT_0094253c`, which a static
/// initializer sets to `1 / 0.25` **[sure]**, so a sound falls silent a quarter of the
/// half-width off screen.
pub const EDGE_SLOPE: f32 = 1.0 / EDGE_REACH;
/// Depth at which the far fade starts and where it reaches silence **[sure]**.
pub const FAR_START: f32 = 27.0;
pub const FAR_END: f32 = 35.0;
/// How far behind the camera a sound is still heard **[sure]**, fading by `BEHIND_SLOPE` a
/// unit (`DAT_00942538`, which a static initializer sets to `1 / 4` **[sure]**: silent there).
pub const BEHIND: f32 = 4.0;
pub const BEHIND_SLOPE: f32 = 1.0 / BEHIND;

const _: () = assert!(FAR_START < FAR_END);
const _: () = assert!(PAN_DEAD_ZONE < 1.0);

/// Where a sound's point lands in the view: `x` across the screen (−1 left edge to 1 right),
/// `y` up it (−`half_height` to `half_height`), its depth, its squared distance from the
/// camera, and whether the local player sees its tile now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewed {
    pub x: f32,
    pub y: f32,
    pub half_height: f32,
    pub depth: f32,
    pub distance_squared: f32,
    pub visible: bool,
}

/// A placed sound's volume (0 to 1) and pan (−1 left to 1 right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub volume: f32,
    pub pan: f32,
}

/// The pan for a point `x` across the screen; a point behind the camera pans mirrored.
fn pan_of(x: f32, depth: f32) -> f32 {
    let across = if depth < 0.0 { -x } else { x };
    let beyond = (across.abs() - PAN_DEAD_ZONE).max(0.0) * PAN_SLOPE;
    let pan = (beyond * across.signum()).clamp(-1.0, 1.0);
    assert!((-1.0..=1.0).contains(&pan), "a pan in range");
    assert!(across.abs() > PAN_DEAD_ZONE || pan == 0.0, "centred within the dead zone");
    pan
}

/// The fade at the screen's edges: 1 on screen, falling by [`EDGE_SLOPE`] per half-width off
/// it, the lower of the two axes.
fn edge_fade(viewed: &Viewed) -> f32 {
    let fade = |at: f32, edge: f32| 1.0 - (at.abs() - edge).max(0.0) * EDGE_SLOPE;
    let faded = fade(viewed.x, 1.0).min(fade(viewed.y, viewed.half_height));
    assert!(faded <= 1.0, "never louder than on screen");
    assert!(viewed.half_height > 0.0, "a screen with height");
    faded
}

/// The fade with depth: full to [`FAR_START`], silent by [`FAR_END`]; behind the camera, full
/// at 0 and silent by [`BEHIND`].
fn depth_fade(depth: f32) -> f32 {
    let faded = if depth >= FAR_START {
        (FAR_END - depth) / (FAR_END - FAR_START)
    } else if depth >= 0.0 {
        1.0
    } else if -depth <= BEHIND {
        1.0 - BEHIND_SLOPE * -depth
    } else {
        0.0
    };
    assert!(faded <= 1.0, "never louder than near");
    assert!(depth < FAR_END || faded <= 0.0, "silent past the far end");
    faded
}

/// The volume and pan of a sound of `volume` (its `dbsounds` share, 0 to 1) at `viewed`.
pub fn place(viewed: &Viewed, volume: f32) -> Placed {
    assert!((0.0..=1.0).contains(&volume), "a sound's volume is a share");
    assert!(viewed.x.is_finite() && viewed.y.is_finite() && viewed.depth.is_finite());
    if !viewed.visible {
        return Placed { volume: 0.0, pan: 0.0 };
    }
    let pan = pan_of(viewed.x, viewed.depth);
    let edges = if viewed.distance_squared > NEAR_SQUARED { edge_fade(viewed) } else { 1.0 };
    let loudness = edges.min(depth_fade(viewed.depth)).clamp(0.0, 1.0);
    let placed = Placed { volume: loudness * volume, pan };
    assert!((0.0..=volume).contains(&placed.volume), "no louder than the sound");
    assert!((-1.0..=1.0).contains(&placed.pan), "a pan in range");
    placed
}

/// A share of full (0 to 1) as the mixer's volume, a fraction of [`crate::FULL`].
pub fn volume_of(share: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=256")]
    let volume = (share.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    assert!(volume <= crate::FULL, "within full");
    assert!(share > 0.0 || volume == 0, "silence stays silent");
    volume
}

/// A pan (−1 to 1) as the mixer's pan, −[`crate::FULL`] to [`crate::FULL`].
pub fn pan_value(pan: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation, reason = "-256..=256")]
    let value = {
        let scaled = pan.clamp(-1.0, 1.0) * 256.0;
        // Rounded half away from zero, by hand: `f32::round` needs `std`.
        if scaled >= 0.0 { (scaled + 0.5) as i32 } else { -((-scaled + 0.5) as i32) }
    };
    assert!(value.unsigned_abs() <= crate::FULL, "within the span");
    assert!(pan != 0.0 || value == 0, "centred stays centred");
    value
}

/// A pitch (a rate factor, 1 the sound's own) as the mixer's, a fraction of
/// [`crate::PITCH_ONE`], rounded and held within [`crate::PITCH_MAX`].
pub fn pitch_value(pitch: f32) -> u32 {
    let most = crate::PITCH_MAX as f32 / crate::PITCH_ONE as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=max")]
    let value = (pitch.clamp(0.0, most) * crate::PITCH_ONE as f32 + 0.5) as u32;
    assert!(value <= crate::PITCH_MAX, "a pitch the mixer steps");
    assert!(pitch != 1.0 || value == crate::PITCH_ONE, "one stays one");
    value
}

#[cfg(test)]
mod tests {
    use super::{Viewed, place};

    fn at(x: f32, y: f32, distance_squared: f32) -> Viewed {
        Viewed { x, y, half_height: 0.75, depth: 1.0, distance_squared, visible: true }
    }

    /// A sound at the centre plays at its own volume, centred; unseen, it is silent; it pans
    /// from a quarter of the half-width out, fully at the edge; off screen it fades out within a
    /// quarter of the half-width (unless near the camera); and with depth it fades
    /// from 27 to 35.
    #[test]
    fn volume_and_pan_by_place() {
        assert_eq!(place(&at(0.0, 0.0, 100.0), 0.5).volume, 0.5, "the sound's own volume");
        let unseen = Viewed { visible: false, ..at(0.0, 0.0, 0.0) };
        assert_eq!(place(&unseen, 1.0).volume, 0.0, "fogged tiles are silent");
        assert_eq!(place(&at(0.2, 0.0, 100.0), 1.0).pan, 0.0, "inside the dead zone");
        assert!((place(&at(0.625, 0.0, 100.0), 1.0).pan - 0.5).abs() < 1.0e-6, "halfway");
        assert_eq!(place(&at(-1.0, 0.0, 100.0), 1.0).pan, -1.0, "hard left at the edge");
        assert!((place(&at(1.125, 0.0, 100.0), 1.0).volume - 0.5).abs() < 1.0e-6, "an eighth off");
        assert_eq!(place(&at(1.25, 0.0, 100.0), 1.0).volume, 0.0, "silent a quarter off");
        assert!((place(&at(0.0, 0.8125, 100.0), 1.0).volume - 0.75).abs() < 1.0e-6, "above");
        assert_eq!(place(&at(1.5, 0.0, 25.0), 1.0).volume, 1.0, "near the camera: no fade");
        let deep = Viewed { depth: 31.0, ..at(0.0, 0.0, 100.0) };
        assert!((place(&deep, 1.0).volume - 0.5).abs() < 1.0e-6, "halfway into the far fade");
        let behind = Viewed { depth: -2.0, ..at(0.5, 0.0, 100.0) };
        let heard = place(&behind, 1.0);
        assert!((heard.volume - 0.5).abs() < 1.0e-6 && heard.pan < 0.0, "behind: mirrored");
        assert_eq!((super::volume_of(1.0), super::pan_value(-1.0)), (256, -256), "fixed point");
    }
}
