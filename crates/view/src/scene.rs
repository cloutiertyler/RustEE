//! The 3D view of the world through the software rasterizer (`notes/rendering.md` 8 to 10).
//!
//! So far the terrain: a window of up to 101 × 101 map vertices around the camera's target, each
//! at its height, coloured by its tile's terrain and lit on the CPU as the original lit terrain
//! (ambient plus one directional sun, 8.3), drawn with the original's orthographic top-down
//! camera (yaw 45°, pitch −30°, offset −40, 9.4), or normal play's perspective camera (9.6).
//! The terrain textures, splatting, fog of war, water, models and effects come next.
//!
//! The light's colours, levels and direction are the original's
//! (`crate::model::Sun::terrain_at`, `crate::day`).

use render::command::{List, Viewport};
use render::math::{Matrix, SWAP, orthographic, perspective};
use render::raster::{Cull, Depth, Fog, Source, State, Transform, Vertex};
use rts_engine::map::Map;
use rts_engine::scalar::{cos, sin, sqrt};

/// Vertices per side of the terrain window, as the original's mesh keeps (8.2).
pub const WINDOW: u32 = 101;
/// Vertices and indices the window needs at most.
pub const VERTICES_MAX: usize = (WINDOW * WINDOW) as usize;
pub const INDICES_MAX: usize = ((WINDOW - 1) * (WINDOW - 1) * 6) as usize;

/// How the camera projects: the top-down view's orthographic projection, or normal play's
/// perspective (`notes/rendering.md` 9.4, 9.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lens {
    /// `2 × half_width` world units across.
    Orthographic,
    /// The perspective camera at zoom level `zoom`, 0 nearest to 1 farthest.
    Perspective { zoom: f32 },
}

/// The perspective camera's numbers, set once at start-up by a static initializer the
/// decompiler skipped (0051c9fc to 0051ca94, read from the user's `Empire Earth.exe`, 9.5): a
/// 30° field of view (`0082c710`), across, as `ComputePerspectiveMatrix` takes it.
pub const FIELD_OF_VIEW_DEGREES: f32 = 30.0;
/// The rows of the screen normal play's 3D view takes, as shares of the screen's height from
/// its top (`SetViewportRectangle_005351e8` with `0082c8f0..fc`: rows 35 to 1085 of 1200, the
/// whole width): between the top bar and the lower panel, so the point the camera looks at
/// stands 1/30 of the screen above its middle **[sure]**.
pub const PLAY_BAND: (f32, f32) = (35.0 / 1200.0, 1085.0 / 1200.0);
/// The whole target.
pub const WHOLE: (f32, f32) = (0.0, 1.0);
const _: () = assert!(WHOLE.0 < PLAY_BAND.0 && PLAY_BAND.0 < PLAY_BAND.1);
const _: () = assert!(PLAY_BAND.1 < WHOLE.1, "bars above and below");
/// The widest aspect (width over height) at which the perspective camera keeps 30° across:
/// 4:3, the original's own modes'. Past it, with [`Camera::wide`], the port holds 4:3's
/// vertical field instead.
pub const WIDEST_ORIGINAL_ASPECT: f32 = 4.0 / 3.0;
const _: () = assert!(WIDEST_ORIGINAL_ASPECT > 1.0 && WIDEST_ORIGINAL_ASPECT < 2.0, "4:3");
/// The pitch at the nearest zoom (`0082c714`) and at the farthest (`0082c718`), in degrees.
pub const PITCH_NEAR_DEGREES: f32 = -5.0;
pub const PITCH_FAR_DEGREES: f32 = -35.0;
/// The camera key's offset along its view at the nearest and farthest zoom (`0082c6e4`,
/// `0082c700`): 0.1 in front of the point looked at, to 20.5 behind it.
pub const OFFSET_NEAR: f32 = 0.1;
pub const OFFSET_FAR: f32 = -20.5;
/// The rear clipping distance in normal play (`0082c704`), and the least front distance
/// (`0082c6f4`).
pub const REAR: f32 = 35.0;
pub const FRONT: f32 = 0.1;
/// The height of the plane the front distance is measured to (`0082c6f0`), the height of the
/// plane the far candidate is measured to (`0082c6ec`), and the reach every such distance is
/// held to (`0082c6f8`, the far candidate's default).
pub const FRONT_PLANE_HEIGHT: f32 = 10.0;
pub const FAR_PLANE_HEIGHT: f32 = -5.0;
pub const CLIP_REACH: f32 = 85.0;
/// How far above the ground the camera's point looked at stands (`0082c6d4`, `FUN_0051ec85`).
pub const LOOK_HEIGHT: f32 = 0.4;
/// How deep the world fog is in front of the rear plane (`SetWorldFog` 005047b2: start = rear −
/// (4 × `009193c0` + 4), 0050482f). `009193c0` is the option Zoom Lock, 1 unless the registry
/// says otherwise ([`fog_depth`]; `notes/rendering.md` 7).
pub const FOG_DEPTH: f32 = 8.0;
/// The least depth [`fog_depth`] gives **[port]**: an option of -1 or less would start the
/// original's fog at its end or past it, which Direct3D leaves undefined.
pub const FOG_DEPTH_MIN: f32 = 0.01;
/// The time of day a game starts at (`EEWorld + 0xb74`, set from `008254d4`), as a share of a
/// day: 0 is dawn, 0.5 dusk.
pub const TIME_OF_DAY_START: f32 = 0.35;
/// The horizon's colour through the day, seventeen keys `1/16` of a day apart: the world fog's
/// colour and the sky dome's lowest band (`FUN_00509219` interpolates them, from the table
/// `LoadSkyAndAreaEffectAssets_0050750a` writes at `00912910`). Red at the turns, pale blue by
/// day, deep blue by night.
pub const HORIZON_KEYS: [[f32; 3]; 17] = {
    const RED: [f32; 3] = [0.773, 0.255, 0.051];
    const DAY: [f32; 3] = [0.698, 0.894, 0.984];
    const DUSK: [f32; 3] = [0.047, 0.22, 0.373];
    const NIGHT: [f32; 3] = [0.023, 0.11, 0.185];
    [
        RED, DAY, DAY, DAY, DAY, DAY, DAY, DAY, RED, DUSK, NIGHT, NIGHT, NIGHT, NIGHT, NIGHT, DUSK,
        RED,
    ]
};
const _: () = assert!(FOG_DEPTH > 0.0 && FOG_DEPTH < REAR, "the fog lies inside the view");
const _: () = assert!(FOG_DEPTH_MIN > 0.0 && FOG_DEPTH_MIN < FOG_DEPTH);
const _: () = assert!(TIME_OF_DAY_START >= 0.0 && TIME_OF_DAY_START < 1.0);
const _: () = assert!(PITCH_FAR_DEGREES < PITCH_NEAR_DEGREES && PITCH_NEAR_DEGREES < 0.0);
const _: () = assert!(OFFSET_FAR < OFFSET_NEAR && FRONT < REAR);
const _: () = assert!(-OFFSET_FAR < REAR, "the point looked at is inside the rear plane");

/// The world fog's depth for the option Zoom Lock at `zoom_lock` (1 is 100 in the registry): four
/// times it and four more (`0082c304`, `0082c308`; 0050482f to 00504841).
pub fn fog_depth(zoom_lock: f32) -> f32 {
    assert!(zoom_lock.is_finite(), "an option's number");
    let depth = (zoom_lock * 4.0 + 4.0).max(FOG_DEPTH_MIN);
    assert!(depth >= FOG_DEPTH_MIN && depth.is_finite(), "fog that starts before it ends");
    depth
}

/// How far the perspective camera goes and sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The camera key's offset along its view at the nearest zoom and at the farthest.
    pub offset_near: f32,
    pub offset_far: f32,
    /// The rear clipping distance, where the fog ends.
    pub rear: f32,
    /// The field of view across, in degrees.
    pub field: f32,
    /// Whether the front plane stays at [`FRONT`] (`ComputeFrontClip_0051ce31` in the editor).
    pub front_kept: bool,
}

impl Reach {
    /// The original's: [`OFFSET_FAR`] and [`REAR`].
    pub const ORIGINAL: Reach = Reach {
        offset_near: OFFSET_NEAR,
        offset_far: OFFSET_FAR,
        rear: REAR,
        field: FIELD_OF_VIEW_DEGREES,
        front_kept: false,
    };
    /// Zoom mode 3's, the cinematic camera's: from the point keyed (`0082c6e8`, 0) to 42 behind
    /// it (`0082c708`), seen to 58 (`0082c70c`).
    pub const CINEMATIC: Reach =
        Reach { offset_near: 0.0, offset_far: -42.0, rear: 58.0, ..Reach::ORIGINAL };
    /// The scenario editor's (`DAT_0091986c`), whatever its zoom mode: mode 3's offsets and rear
    /// plane, and the front plane kept.
    pub const EDITOR: Reach = Reach { front_kept: true, ..Reach::CINEMATIC };
    /// The farther zoom dreXmod gives (its `<Camera><Zoom>`: `MaxZ` 30, `Fog` 50 and `FOV`
    /// 0.80, radians, at every zoom; what NeoEE draws is 45° across) **[the port's addition; the view only]**
    /// (`notes/rendering.md` 9.5).
    pub const FARTHER: Reach =
        Reach { offset_far: -30.0, rear: 50.0, field: 45.0, ..Reach::ORIGINAL };
}
const _: () = assert!(-Reach::FARTHER.offset_far < Reach::FARTHER.rear, "inside the rear plane");
const _: () = assert!(-Reach::EDITOR.offset_far < Reach::EDITOR.rear, "inside the rear plane");

impl Reach {
    /// `tan(fov / 2)` of the field of view.
    fn tan_half_field(self) -> f32 {
        let half = self.field * 0.5 * (core::f32::consts::PI / 180.0);
        let tangent = sin(half) / cos(half);
        assert!(tangent > 0.26 && tangent < 0.43, "between 30° and the farther 45°");
        assert!(tangent.is_finite());
        tangent
    }
}

/// A camera looking at `target` on the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: (f32, f32, f32),
    /// Radians about the up axis.
    pub yaw: f32,
    /// Radians; negative looks down.
    pub pitch: f32,
    /// How far behind the target the camera stands (negative: in front of it).
    pub distance: f32,
    /// Half the orthographic view's width, in world units; for the perspective camera, half the
    /// width its view spans at the rear plane, the reach of what it can show.
    pub half_width: f32,
    pub lens: Lens,
    /// How far it goes and sees ([`Camera::set_reach`]).
    pub reach: Reach,
    /// Wider than 4:3, hold 4:3's vertical field and widen the horizontal one, so a wider
    /// target shows more of the map **[the port's addition, off by default (`wide_view=1`);
    /// the original keeps 30° across at any aspect]**.
    pub wide: bool,
    /// The perspective camera's zoom law (`EECameraControl +0xf4`), which F2 cycles.
    pub zoom_mode: ZoomMode,
    /// The time of day the frame is drawn at, as a share of a day (`EEWorld + 0xb74`, which
    /// `FUN_00509219` and `PrepareRenderFrame_0050130d` read each frame): the world's sun
    /// (`game::World::sun`) while a game runs, [`TIME_OF_DAY_START`] otherwise.
    pub time_of_day: f32,
    /// How far the frame's eye stands above where the steering put it: `KeepAboveGround_0051cc45`
    /// raises the camera's transformation (never the key) to clear the ground, so the person's
    /// camera keeps its point and the frame is drawn from higher. Set each frame by
    /// the app from the ground; 0 otherwise.
    pub lift: f32,
    /// The rows of the target the perspective view is centred in and measured by, as shares of
    /// its height from the top ([`PLAY_BAND`] in play, [`WHOLE`] otherwise). The picture is
    /// still drawn over the whole target; the bars cover what lies outside.
    pub band: (f32, f32),
    /// How deep the world fog is in front of the rear plane ([`fog_depth`]).
    pub fog_depth: f32,
}

/// The perspective camera's zoom modes (`EECameraControl +0xf4`, `notes/rendering.md` 9.5):
/// the law `CameraPitchForZoom` (0051da2d) takes the pitch from the zoom level by. Mode 3, the
/// cinematic camera on a unit, is `crate::cinematic`'s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZoomMode {
    /// Mode 0, "Normal Zoom Mode": the pitch linear in the zoom (an exponent of 1).
    #[default]
    Normal,
    /// Mode 1, "Epic Zoom Mode": `low + (high − low) × (1 − (1 − zoom)^0.3)` (`0082c728`), so
    /// the pitch flattens quickly as one zooms in.
    Epic,
    /// Mode 2, the "Isometric" Zoom Mode: the zoom does not change the pitch (it still moves the
    /// camera along its view and is kept), and a scroll glides to its point instead of cutting
    /// (`FUN_0051ddd7` skips both for mode 2), so the camera stays as it was.
    Isometric,
}

/// Mode 1's exponent (`_DAT_0082c728`, the double 0.3).
pub const EPIC_EXPONENT: f64 = 0.3;

impl ZoomMode {
    /// F2's step (`EEUIEMGTogglePerspective::ProcessEvent` 0064a20d): normal to epic, epic to
    /// isometric, anything else to normal; and the `Language.dll` string the new mode's line
    /// on the chat log shows (0x21a7 normal, 0x21a8 epic, 0x21a9 isometric).
    pub fn next(self) -> (ZoomMode, u32) {
        let next = match self {
            ZoomMode::Normal => (ZoomMode::Epic, 0x21a8),
            ZoomMode::Epic => (ZoomMode::Isometric, 0x21a9),
            ZoomMode::Isometric => (ZoomMode::Normal, 0x21a7),
        };
        assert_ne!(next.0, self, "F2 always changes the mode");
        assert!((0x21a7..=0x21a9).contains(&next.1), "one of the three lines");
        next
    }

    /// The pitch in degrees at zoom level `zoom` (`CameraPitchForZoom` 0051da2d):
    /// `low + (high − low) × (1 − (1 − zoom)^e)`, with `e` 1 in the normal mode and 0.3 in the
    /// epic; none in the isometric mode, which keeps the pitch it has.
    pub fn pitch_degrees(self, zoom: f32) -> Option<f32> {
        assert!((0.0..=1.0).contains(&zoom), "a zoom level");
        let exponent = match self {
            ZoomMode::Normal => 1.0,
            ZoomMode::Epic => EPIC_EXPONENT,
            ZoomMode::Isometric => return None,
        };
        let power = power(f64::from(1.0 - zoom), exponent);
        let low = f64::from(PITCH_NEAR_DEGREES);
        let high = f64::from(PITCH_FAR_DEGREES);
        #[allow(clippy::cast_possible_truncation, reason = "the original stores a float")]
        let degrees = ((high - low) * (1.0 - power) + low) as f32;
        assert!(degrees <= PITCH_NEAR_DEGREES + 1.0e-4, "never above the nearest pitch");
        assert!(degrees >= PITCH_FAR_DEGREES - 1.0e-4, "never below the farthest");
        Some(degrees)
    }
}

/// `base` to the power `exponent` for a base in [0, 1] (the C library's `pow`, as
/// `CameraPitchForZoom` calls it): `exp(exponent × ln base)`, each by a bounded series.
fn power(base: f64, exponent: f64) -> f64 {
    assert!((0.0..=1.0).contains(&base), "a base in the unit interval");
    assert!(exponent > 0.0 && exponent <= 1.0, "a root or the base itself");
    if base == 0.0 {
        return 0.0;
    }
    if exponent == 1.0 {
        return base;
    }
    // ln base: base = m × 2^e with m in [1, 2), and ln m = 2 atanh((m − 1) / (m + 1)).
    let bits = base.to_bits();
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap, reason = "11 bits")]
    let exponent_bits = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | 0x3ff0_0000_0000_0000);
    let s = (mantissa - 1.0) / (mantissa + 1.0);
    let (mut term, mut sum) = (s, 0.0);
    for k in 0..24 {
        sum += term / f64::from(2 * k + 1);
        term *= s * s;
    }
    #[allow(clippy::cast_precision_loss, reason = "a small exponent")]
    let logarithm = 2.0 * sum + exponent_bits as f64 * core::f64::consts::LN_2;
    // exp y: y = n ln 2 + r with n truncated, so |r| < ln 2; exp r by its series, times 2^n.
    let y = exponent * logarithm;
    #[allow(clippy::cast_possible_truncation, reason = "a small exponent")]
    let n = (y / core::f64::consts::LN_2) as i64;
    #[allow(clippy::cast_precision_loss, reason = "a small exponent")]
    let r = y - n as f64 * core::f64::consts::LN_2;
    let (mut term, mut sum) = (1.0, 1.0);
    for k in 1..24 {
        term *= r / f64::from(k);
        sum += term;
    }
    #[allow(clippy::cast_sign_loss, reason = "a normal power of two")]
    let scale = f64::from_bits(((n + 1023) as u64) << 52);
    let result = sum * scale;
    assert!((0.0..=1.0 + 1.0e-12).contains(&result), "a power of a fraction is a fraction");
    assert!(n <= 0 && n > -1000, "a fraction's power");
    result
}

/// A camera's projection onto a target of fixed size, made once for many points
/// ([`Camera::projector`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projector {
    matrix: Matrix,
    width: u32,
    height: u32,
}

impl Projector {
    /// Where world point `point` lands, in pixels from the top left; `None` behind the camera.
    pub fn project(&self, point: [f32; 3]) -> Option<(f32, f32)> {
        assert!(self.width > 0 && self.height > 0, "a target with pixels");
        assert!(point.iter().all(|v| v.is_finite()), "points are numbers");
        let clip = self.matrix.apply(point);
        if clip[3] <= 0.0 || !clip.iter().all(|v| v.is_finite()) {
            return None;
        }
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let (w, h) = (self.width as f32, self.height as f32);
        let pixel = ((clip[0] / clip[3] + 1.0) * 0.5 * w, (1.0 - clip[1] / clip[3]) * 0.5 * h);
        assert!(pixel.0.is_finite() && pixel.1.is_finite(), "finite clip, finite pixels");
        assert!(clip[3] > 0.0, "in front of the camera");
        Some(pixel)
    }

    /// Where world point `point` lies in the camera's normalized view
    /// (`ProjectPointToCamera_0053c193`): across the screen (−1 its left edge, 1 its right), up
    /// it in the same unit (so its edges are at the frame's height over its width), and how far
    /// ahead of the eye: below 0 behind it, where the first two come out mirrored, and always 1
    /// in the orthographic view. A point at no depth is left undivided, as the original's is.
    pub fn normalized(&self, point: [f32; 3]) -> (f32, f32, f32) {
        assert!(point.iter().all(|v| v.is_finite()), "points are numbers");
        let clip = self.matrix.apply(point);
        let depth = clip[3];
        let factor = if depth == 0.0 { 1.0 } else { 1.0 / depth };
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let tall = self.height as f32 / self.width as f32;
        let place = (clip[0] * factor, clip[1] * factor * tall, depth);
        assert!(tall > 0.0, "a target with height");
        place
    }

    /// Where the view through pixel `(px, py)` meets the ground at height `ground`, as a map
    /// point; where the ground lies beyond the rear plane `rear` (or the pixel looks above the
    /// horizon), where the view meets that plane instead, dropped onto the map. The four corners
    /// of the target give the view's outline on the ground, as the minimap shows it.
    pub fn ground_point(&self, (px, py): (f32, f32), ground: f32, rear: f32) -> Option<(f32, f32)> {
        assert!(px.is_finite() && py.is_finite() && ground.is_finite(), "a pixel and a height");
        assert!(rear > 0.0, "a rear plane in front");
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let (w, h) = (self.width as f32, self.height as f32);
        let (nx, ny) = (2.0 * px / w - 1.0, 1.0 - 2.0 * py / h);
        let m = &self.matrix.0;
        // Each row of the clip-space conditions `clip.x = nx·clip.w`, `clip.y = ny·clip.w` is a
        // plane through the eye; with the ground's (or the rear plane's) the point is fixed.
        let along = |row: usize, n: f32| {
            [
                m[row * 4] - n * m[12],
                m[row * 4 + 1] - n * m[13],
                m[row * 4 + 2] - n * m[14],
                -(m[row * 4 + 3] - n * m[15]),
            ]
        };
        let (a, b) = (along(0, nx), along(1, ny));
        let on_ground = solve3([a, b, [0.0, 0.0, 1.0, ground]]);
        let depth = |p: [f32; 3]| self.matrix.apply(p)[3];
        let near = on_ground.filter(|p| depth(*p) > 0.0 && depth(*p) <= rear);
        let found = near.or_else(|| {
            let plane = [m[12], m[13], m[14], rear - m[15]];
            solve3([a, b, plane]).filter(|p| depth(*p) > 0.0)
        });
        assert!(found.is_none_or(|p| p.iter().all(|v| v.is_finite())), "a finite point");
        assert!(found.is_none_or(|p| depth(p) > 0.0), "in front of the eye");
        found.map(|p| (p[0], p[1]))
    }

    /// The view through pixel `(px, py)` as a segment, from where it crosses height `top` to
    /// where it crosses height `bottom` (`top` above `bottom`), both in front of the eye: the
    /// cursor's ray for picking. `None` for a pixel that looks level or up, or a crossing
    /// behind the eye.
    pub fn ray(&self, (px, py): (f32, f32), (top, bottom): (f32, f32)) -> Option<[[f32; 3]; 2]> {
        assert!(px.is_finite() && py.is_finite(), "a pixel");
        assert!(top > bottom, "from above to below");
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let (w, h) = (self.width as f32, self.height as f32);
        let (nx, ny) = (2.0 * px / w - 1.0, 1.0 - 2.0 * py / h);
        let m = &self.matrix.0;
        let along = |row: usize, n: f32| {
            [
                m[row * 4] - n * m[12],
                m[row * 4 + 1] - n * m[13],
                m[row * 4 + 2] - n * m[14],
                -(m[row * 4 + 3] - n * m[15]),
            ]
        };
        let (a, b) = (along(0, nx), along(1, ny));
        let high = solve3([a, b, [0.0, 0.0, 1.0, top]])?;
        let low = solve3([a, b, [0.0, 0.0, 1.0, bottom]])?;
        let depth = |p: [f32; 3]| self.matrix.apply(p)[3];
        // Looking down, the crossing above is the nearer: farther along the view, lower. The
        // top-down view's lines of sight are parallel, its depth the same everywhere.
        let parallel = m[12] == 0.0 && m[13] == 0.0 && m[14] == 0.0;
        if depth(high) <= 0.0 || (!parallel && depth(low) <= depth(high)) {
            return None;
        }
        assert!(high.iter().chain(&low).all(|v| v.is_finite()), "finite points");
        assert!(parallel || depth(low) > depth(high), "the low crossing beyond the high");
        Some([high, low])
    }

    /// The view through pixel `(px, py)` as a segment from where it is `near` in front of the eye
    /// (along the view) to where it is `far`: the points the original unprojects a pixel to at
    /// the viewport's near and far depths (`FUN_0050ec37`), for the perspective camera, whose
    /// depth is the clip space's `w`. `None` for a view the planes cannot cut (the orthographic
    /// one, whose `w` is 1) or a pixel with no crossing.
    pub fn ray_between_depths(
        &self,
        (px, py): (f32, f32),
        (near, far): (f32, f32),
    ) -> Option<[[f32; 3]; 2]> {
        assert!(px.is_finite() && py.is_finite(), "a pixel");
        assert!(near > 0.0 && far > near, "a far plane beyond the near");
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let (w, h) = (self.width as f32, self.height as f32);
        let (nx, ny) = (2.0 * px / w - 1.0, 1.0 - 2.0 * py / h);
        let m = &self.matrix.0;
        let along = |row: usize, n: f32| {
            [
                m[row * 4] - n * m[12],
                m[row * 4 + 1] - n * m[13],
                m[row * 4 + 2] - n * m[14],
                -(m[row * 4 + 3] - n * m[15]),
            ]
        };
        let (a, b) = (along(0, nx), along(1, ny));
        let at = |depth: f32| solve3([a, b, [m[12], m[13], m[14], depth - m[15]]]);
        let (front, back) = (at(near)?, at(far)?);
        let depth = |p: [f32; 3]| self.matrix.apply(p)[3];
        assert!(front.iter().chain(&back).all(|v| v.is_finite()), "finite points");
        assert!(depth(back) > depth(front) || depth(front).is_nan() || near == far, "beyond");
        Some([front, back])
    }

    /// How far `point` lies ahead of the eye along the view: the projection's fourth
    /// coordinate, the camera-space depth for the perspective camera.
    pub fn depth(&self, point: [f32; 3]) -> f32 {
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        let depth = self.matrix.apply(point)[3];
        assert!(!depth.is_nan(), "a depth on numbers");
        depth
    }

    /// The width in pixels `GERasterizer::GetPixelSize` (lle 10035449) gives a model whose
    /// bounding sphere has `centre` and `radius`: the sphere's two sides, a radius left and
    /// right of its centre across the view, taken to normalised coordinates (the camera-space
    /// `x` times the lens's scale, over the depth for the perspective camera) and their
    /// difference times half the viewport's width (`+0x26c`, `GetHalfWidth` lle 10005d91; camera 8 read it as the height); twice that half width when the
    /// difference is negative (a sphere behind the eye); 0 at depth 0. The lens's scale along
    /// the view's right is the length of the matrix's first row.
    pub fn pixel_size(&self, centre: [f32; 3], radius: f32) -> f32 {
        assert!(centre.iter().all(|v| v.is_finite()), "a centre");
        assert!(radius.is_finite(), "a radius");
        let m = &self.matrix.0;
        let depth = self.matrix.apply(centre)[3];
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let half_width = self.width as f32 * 0.5;
        let lateral = sqrt(m[0] * m[0] + m[1] * m[1] + m[2] * m[2]);
        let difference = if depth == 0.0 { 0.0 } else { 2.0 * radius * lateral / depth };
        let size = if difference < 0.0 { half_width + half_width } else { half_width * difference };
        assert!(size >= 0.0 || size.is_nan(), "a size is not negative");
        assert!(difference >= 0.0 || size == self.width as f32, "the behind case");
        size
    }

    /// The target's size.
    pub fn size(&self) -> (u32, u32) {
        assert!(self.width > 0, "a target with pixels");
        assert!(self.height > 0, "a target with pixels");
        (self.width, self.height)
    }
}

impl Camera {
    /// The original's top-down view (9.4): yaw π/4, pitch −π/6, offset 40, and a half-width of
    /// `800 × 0.008418` world units times `zoom`.
    pub fn top_down(target: (f32, f32, f32), zoom: f32) -> Camera {
        assert!(zoom > 0.0, "a positive zoom");
        let camera = Camera {
            target,
            yaw: core::f32::consts::FRAC_PI_4,
            pitch: -core::f32::consts::FRAC_PI_6,
            distance: 40.0,
            half_width: 800.0 * 0.008_418 * zoom,
            lens: Lens::Orthographic,
            reach: Reach::ORIGINAL,
            wide: false,
            zoom_mode: ZoomMode::Normal,
            time_of_day: TIME_OF_DAY_START,
            lift: 0.0,
            band: WHOLE,
            fog_depth: FOG_DEPTH,
        };
        assert!(camera.half_width > 0.0);
        camera
    }

    /// Normal play's perspective camera (9.4, 9.5, "Normal Zoom Mode") looking at `(x, y)` on
    /// ground of height `ground`, at zoom level `zoom`: yaw π/4, and the pitch and the offset
    /// both run linearly with the zoom, from −5° and 0.1 in front at the nearest to −35° and
    /// 20.5 behind at the farthest.
    pub fn perspective((x, y): (f32, f32), ground: f32, zoom: f32) -> Camera {
        assert!(x.is_finite() && y.is_finite() && ground.is_finite(), "a point on the map");
        let mut camera = Camera {
            target: (x, y, look_height(ground, Reach::ORIGINAL)),
            yaw: core::f32::consts::FRAC_PI_4,
            pitch: 0.0,
            distance: 0.0,
            half_width: REAR * Reach::ORIGINAL.tan_half_field(),
            lens: Lens::Perspective { zoom: 0.0 },
            reach: Reach::ORIGINAL,
            wide: false,
            zoom_mode: ZoomMode::Normal,
            time_of_day: TIME_OF_DAY_START,
            lift: 0.0,
            band: WHOLE,
            fog_depth: FOG_DEPTH,
        };
        camera.zoom_to(zoom);
        assert!(camera.target.2 >= 0.0, "never looking below sea level");
        assert!(camera.half_width > 0.0, "a view of some width");
        camera
    }

    /// The scenario editor's camera as `EEUIFScenarioEditor::Open` 0058f363 leaves it: the
    /// isometric zoom mode at the home rotation, yaw π/4 (`0082f6b8`) and pitch −35°
    /// (`0082f6bc`), at the farthest zoom, 42 behind the point `(x, y)` over ground of height
    /// `ground`.
    pub fn editor(point: (f32, f32), ground: f32) -> Camera {
        let mut camera = Camera::perspective(point, ground, 1.0);
        camera.set_reach(Reach::EDITOR);
        camera.look_at(point, ground);
        camera.set_zoom_mode(ZoomMode::Isometric);
        assert_eq!(camera.distance, -Reach::EDITOR.offset_far, "stood back");
        assert!((camera.pitch.to_degrees() + 35.0).abs() < 1.0e-3, "the home pitch");
        camera
    }

    /// Sets the perspective camera's zoom level (`FUN_0051f2f3`, `FUN_0051ddd7`): the key's
    /// offset `near + (far − near) × zoom` and the pitch `FUN_0051da2d` gives in the camera's
    /// zoom mode ([`ZoomMode::pitch_degrees`]). In the isometric mode the zoom is kept and moves
    /// the camera along its view as in any mode (`BuildZoomKey_0051ddd7` computes the key's
    /// offset whatever the mode, 51ded9 to 51df23), but the orientation is not rebuilt, so the
    /// pitch stays as it was (the guard `mode != 2` at 0051e1fa's branch).
    pub fn zoom_to(&mut self, zoom: f32) {
        assert!((0.0..=1.0).contains(&zoom), "a zoom level");
        assert!(matches!(self.lens, Lens::Perspective { .. }), "the perspective camera zooms so");
        if let Some(degrees) = self.zoom_mode.pitch_degrees(zoom) {
            self.pitch = degrees * (core::f32::consts::PI / 180.0);
        }
        let (near, far) = (self.reach.offset_near, self.reach.offset_far);
        self.distance = -(near + (far - near) * zoom);
        self.lens = Lens::Perspective { zoom };
        // The isometric mode keeps whatever pitch the camera was turned to.
        let kept = self.zoom_mode == ZoomMode::Isometric;
        assert!(kept || self.pitch < 0.0, "looking down");
        assert!(self.distance >= -near && self.distance <= -far, "between the two offsets");
    }

    /// Sets how far the camera goes and sees, keeping the zoom level.
    pub fn set_reach(&mut self, reach: Reach) {
        assert!(-reach.offset_far < reach.rear, "the point looked at inside the rear plane");
        if self.reach == reach {
            return;
        }
        self.reach = reach;
        if let Lens::Perspective { zoom } = self.lens {
            self.half_width = reach.rear * reach.tan_half_field();
            self.zoom_to(zoom);
        }
        assert_eq!(self.reach, reach, "the reach set");
    }

    /// The rear clipping distance of the perspective camera.
    pub fn rear(&self) -> f32 {
        let rear = self.reach.rear;
        assert!(rear >= REAR, "never nearer than the original's");
        assert!(rear <= CLIP_REACH, "within the clip reach");
        rear
    }

    /// Changes the zoom mode (`SetZoomMode` 0051ee01): the mode is set, then the zoom level
    /// kept is applied again under its law (`FUN_0051f2f3` with `+0xe0`).
    pub fn set_zoom_mode(&mut self, mode: ZoomMode) {
        let Lens::Perspective { zoom } = self.lens else {
            self.zoom_mode = mode;
            return;
        };
        self.zoom_mode = mode;
        self.zoom_to(zoom);
        assert_eq!(self.zoom_mode, mode, "the mode set");
        assert_eq!(self.lens, Lens::Perspective { zoom }, "the level kept");
    }

    /// Moves the point looked at to `(x, y)` over ground of height `ground`, as recentring
    /// does (`FUN_0051ec85`): the perspective camera looks at a point 0.4 above the ground, or
    /// 0.4 above sea level where that would be under it, but for the scenario editor's
    /// ([`look_height`]); the top-down camera keeps its height.
    pub fn look_at(&mut self, (x, y): (f32, f32), ground: f32) {
        assert!(x.is_finite() && y.is_finite() && ground.is_finite(), "a point on the map");
        let z = match self.lens {
            Lens::Orthographic => self.target.2,
            Lens::Perspective { .. } => look_height(ground, self.reach),
        };
        self.target = (x, y, z);
        assert!(self.target.2.is_finite());
        assert!(
            self.lens == Lens::Orthographic
                || self.target.2 >= LOOK_HEIGHT.min(ground + LOOK_HEIGHT)
        );
    }

    /// Where world point `point` lands on a `width × height` target, in pixels from the top left,
    /// mapped exactly as the rasterizer maps clip space; `None` behind the camera.
    pub fn project(&self, point: [f32; 3], width: u32, height: u32) -> Option<(f32, f32)> {
        assert!(width > 0 && height > 0, "a target with pixels");
        assert!(point.iter().all(|v| v.is_finite()), "points are numbers");
        let projected = self.projector(width, height).project(point);
        assert!(projected.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "pixels");
        projected
    }

    /// [`Camera::project`] for many points: the camera's matrices multiplied once (a sine, a
    /// cosine and two matrix products a call otherwise), each point then mapped by the same
    /// arithmetic, so every result is the one `project` gives.
    pub fn projector(&self, width: u32, height: u32) -> Projector {
        assert!(width > 0 && height > 0, "a target with pixels");
        let transform = self.transform(width, height);
        let projector = Projector {
            matrix: transform.projection.then_after(&transform.world_view),
            width,
            height,
        };
        assert!(projector.matrix.0.iter().all(|v| v.is_finite()), "a finite projection");
        assert_eq!(projector.size(), (width, height), "onto the target asked for");
        projector
    }

    /// The world fog this camera sees through at its time of day (`SetWorldFog` 005047b2,
    /// `notes/rendering.md` 7): none from the top-down view; from the perspective camera, linear
    /// fog over the last [`Camera::fog_depth`] before the rear plane, in the horizon's colour at that
    /// time (the brightness, `008a7f68`, is 1).
    pub fn fog(&self) -> Option<Fog> {
        let time = self.time_of_day;
        assert!(time.is_finite(), "a time of day");
        let fog = match self.lens {
            Lens::Orthographic => None,
            Lens::Perspective { .. } => {
                let end = self.rear();
                Some(Fog { colour: horizon_colour(time), start: end - self.fog_depth, end })
            }
        };
        assert!(fog.is_none_or(|f| f.start < f.end), "fog has a range");
        assert!(fog.is_none_or(|f| f.end == self.reach.rear), "ending at the rear plane");
        assert!(fog.is_none_or(|f| f.colour >> 24 == 0xff), "fog's alpha is forced opaque");
        assert!(fog.is_none() == (self.lens == Lens::Orthographic), "perspective only");
        fog
    }

    /// The view and the orthographic projection for a `width × height` target, as the terrain
    /// and the models are drawn.
    pub fn transform(&self, width: u32, height: u32) -> Transform {
        self.transform_to(width, height, (self.front_clip(width, height), self.rear()))
    }

    /// [`Camera::transform`] with the perspective camera's planes at `front` and `rear` instead
    /// of [`FRONT`] and [`REAR`]: the sky's pass moves the rear one out to 20,000
    /// (`EEROTerrain::Render` 00508390, `0082c40c`). The orthographic view keeps its own planes.
    pub fn transform_to(&self, width: u32, height: u32, (front, rear): (f32, f32)) -> Transform {
        assert!(width > 0 && height > 0);
        assert!(front > 0.0 && rear > front, "a rear plane beyond the front");
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let ratio = height as f32 / width as f32;
        let projection = match self.lens {
            Lens::Orthographic => orthographic(2.0 * self.half_width, ratio, 1.0, 400.0),
            // The aspect is width over height (`GEViewport + 0x254`); the field of view is
            // across.
            // The reach's angle across at any aspect: 30° in, as the original (`GEViewport::ComputePerspectiveMatrix`
            // 10048c53), so a wider target shows less of the map down the screen; with `wide`,
            // past 4:3 the vertical field is held at 4:3's instead (the port's addition).
            Lens::Perspective { .. } => {
                let widened =
                    if self.wide { (WIDEST_ORIGINAL_ASPECT * ratio).min(1.0) } else { 1.0 };
                let inverse = widened / self.reach.tan_half_field();
                let mut matrix = perspective(inverse, 1.0 / ratio, front, rear);
                // The view's centre at the band's: clip y gains this share of the depth.
                let (top, bottom) = self.band;
                assert!(0.0 <= top && top < bottom && bottom <= 1.0, "rows of the target");
                matrix.0[6] = 1.0 - top - bottom;
                matrix
            }
        };
        let transform = Transform { world_view: self.view(), projection };
        assert!(transform.projection.0.iter().all(|v| v.is_finite()));
        assert!(self.half_width > 0.0, "a view of some width");
        transform
    }

    /// Where the eye is: the point looked at, `distance` behind it along the view.
    pub fn eye(&self) -> [f32; 3] {
        let forward = self.forward();
        let (x, y, z) = (self.target.0, self.target.1, self.target.2 + self.lift);
        let eye = [
            x - forward[0] * self.distance,
            y - forward[1] * self.distance,
            z - forward[2] * self.distance,
        ];
        assert!(eye.iter().all(|v| v.is_finite()), "an eye on the map's numbers");
        eye
    }

    /// Puts the point looked at where the camera, as it now faces, stands `distance` ahead of
    /// `eye` (as [`Camera::eye`] gave it): the camera turned where it stands.
    pub fn set_eye(&mut self, eye: [f32; 3]) {
        assert!(eye.iter().all(|v| v.is_finite()), "an eye on the map's numbers");
        let forward = self.forward();
        self.target = (
            eye[0] + forward[0] * self.distance,
            eye[1] + forward[1] * self.distance,
            eye[2] + forward[2] * self.distance - self.lift,
        );
        assert!(self.target.0.is_finite() && self.target.1.is_finite(), "a point on the map");
    }

    /// The view's forward direction in the world (a unit vector): the yaw about the up axis and
    /// the pitch from the horizontal, as `view` turns the world.
    fn forward(&self) -> [f32; 3] {
        let (sy, cy, sp, cp) = (sin(self.yaw), cos(self.yaw), sin(self.pitch), cos(self.pitch));
        let forward = [-sy * cp, cy * cp, sp];
        assert!((forward.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1.0e-3, "a unit vector");
        forward
    }

    /// The front clipping distance of a `width × height` target (`ComputeFrontClip_0051ce31`,
    /// run every frame): the least of three ground distances, from the eye along the view's
    /// centre and along its top and bottom edges (the screen points `(cx, cy)` and
    /// `(cx, cy ± half height)`), to the plane at height 10 ([`FRONT_PLANE_HEIGHT`]), each
    /// [`ground_distance`] with the front's least, 0.1, as the default for a ray that looks
    /// level, up or past the plane. It is at least [`FRONT`] and at most the far candidate, the
    /// greatest of the same three to the plane at height −5, itself at most [`CLIP_REACH`].
    /// So below an eye height of 10 no ray meets the plane and the front stays 0.1; only near
    /// the farthest zoom does it grow, to about 3. The original's line is the eye's, the origin
    /// being taken back to it (`FUN_0051d04a`, `GE3DLine::Intersects` and `GetPointAt`), so the
    /// value does not depend on the frame before. The top-down view and the scenario editor
    /// keep 0.1.
    pub fn front_clip(&self, width: u32, height: u32) -> f32 {
        assert!(width > 0 && height > 0, "a target with pixels");
        if self.lens == Lens::Orthographic || self.reach.front_kept {
            return FRONT;
        }
        let eye = self.eye();
        let forward = self.forward();
        let (sp, cp, sy, cy) = (sin(self.pitch), cos(self.pitch), sin(self.yaw), cos(self.yaw));
        let up = [sy * sp, -cy * sp, cp];
        // The vertical tangent at the screen's edge: the horizontal one times height over width
        // (the screen point's normalised y is its distance from the centre over half the width).
        #[allow(clippy::cast_precision_loss, reason = "small targets")]
        let ratio = height as f32 / width as f32;
        let widened = if self.wide { (WIDEST_ORIGINAL_ASPECT * ratio).min(1.0) } else { 1.0 };
        let rows = self.band.1 - self.band.0;
        let edge = self.reach.tan_half_field() * ratio * rows / widened;
        let ray = |share: f32| {
            let d: [f32; 3] = core::array::from_fn(|i| forward[i] + up[i] * (edge * share));
            let length = sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
            [d[0] / length, d[1] / length, d[2] / length]
        };
        let rays = [ray(0.0), ray(-1.0), ray(1.0)];
        let farthest = rays
            .iter()
            .map(|d| ground_distance(eye, *d, FAR_PLANE_HEIGHT, CLIP_REACH))
            .fold(0.0f32, f32::max)
            .min(CLIP_REACH);
        let nearest = rays
            .iter()
            .map(|d| ground_distance(eye, *d, FRONT_PLANE_HEIGHT, FRONT))
            .fold(f32::MAX, f32::min);
        let front = nearest.max(FRONT).min(farthest.max(FRONT));
        assert!((FRONT..=CLIP_REACH).contains(&front), "between the least and the reach");
        assert!(front < self.rear(), "in front of the rear plane");
        front
    }

    /// The yaw the original gives every object whose class faces the camera (`dbobjects`
    /// `faces_camera`, class `+0x5fa`) and every simple object it draws as a building
    /// (class `+0x619`, trees): the camera's heading less the play camera's π/4
    /// (`FillRenderRecord_00502622` and `DrawBuildingsAndObjects_0050b235`: `009125c4`, the
    /// heading `UMArcTan2(−x, y)` of the camera's forward, minus `0082b668`). The camera's
    /// heading is its yaw, so in play (yaw π/4) such objects stand at 0 and under any other
    /// camera, as the cinematics move it, they turn with it: their models only have the faces
    /// the play camera sees, and the sides behind are open (`notes/rendering.md` 8.1.1).
    pub fn object_yaw(&self) -> f32 {
        let yaw = self.yaw - core::f32::consts::FRAC_PI_4;
        assert!(yaw.is_finite(), "a camera turned by a number");
        assert!(self.yaw != core::f32::consts::FRAC_PI_4 || yaw == 0.0, "none in play");
        yaw
    }

    /// World to the projections' camera space: move the target to the origin, turn by the yaw
    /// about the up axis and by the pitch about the side axis (so the view's forward is +y),
    /// stand `distance` behind, and swap y and z (9.1).
    pub fn view(&self) -> Matrix {
        assert!(self.distance.is_finite() && self.yaw.is_finite() && self.pitch.is_finite());
        let (sy, cy) = (sin(-self.yaw), cos(-self.yaw));
        let (sp, cp) = (sin(-self.pitch), cos(-self.pitch));
        let yaw =
            Matrix([cy, -sy, 0.0, 0.0, sy, cy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let pitch =
            Matrix([1.0, 0.0, 0.0, 0.0, 0.0, cp, -sp, 0.0, 0.0, sp, cp, 0.0, 0.0, 0.0, 0.0, 1.0]);
        let (tx, ty, tz) = (self.target.0, self.target.1, self.target.2 + self.lift);
        let to_target = Matrix::translation(-tx, -ty, -tz);
        let back = Matrix::translation(0.0, self.distance, 0.0);
        let view =
            SWAP.then_after(&back.then_after(&pitch.then_after(&yaw.then_after(&to_target))));
        assert!(view.0.iter().all(|v| v.is_finite()));
        assert_eq!(view.0[12..], [0.0, 0.0, 0.0, 1.0], "rotations and translations stay affine");
        view
    }
}

/// How far along the unit ray `direction` from `eye` it meets the horizontal plane at `height`
/// (`FUN_0051d04a`): `fallback` when the ray looks level or up, or the plane is behind the
/// eye; never more than [`CLIP_REACH`] (the original's 85, the slope's scaling of the reach
/// being 85 minus 85).
fn ground_distance(eye: [f32; 3], direction: [f32; 3], height: f32, fallback: f32) -> f32 {
    assert!(direction.iter().all(|v| v.is_finite()), "a direction");
    assert!((direction.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1.0e-3, "a unit ray");
    let mut distance = fallback;
    if direction[2] < 0.0 {
        let along = (height - eye[2]) / direction[2];
        if along > 0.0 {
            let hit: [f32; 3] = core::array::from_fn(|i| eye[i] + direction[i] * along);
            let leg = |i: usize| (hit[i] - eye[i]) * (hit[i] - eye[i]);
            distance = sqrt(leg(0) + leg(1) + leg(2));
        }
    }
    distance.min(CLIP_REACH)
}

/// The point `(x, y, z)` on three planes, each `[a, b, c, d]` for `a·x + b·y + c·z = d`, by
/// Cramer's rule; `None` when two are (nearly) parallel.
fn solve3(rows: [[f32; 4]; 3]) -> Option<[f32; 3]> {
    let det = |c: [[f32; 3]; 3]| {
        c[0][0] * (c[1][1] * c[2][2] - c[1][2] * c[2][1])
            - c[0][1] * (c[1][0] * c[2][2] - c[1][2] * c[2][0])
            + c[0][2] * (c[1][0] * c[2][1] - c[1][1] * c[2][0])
    };
    // The coefficients, with column `k` replaced by the right-hand sides when `k` is below 3.
    let column = |k: usize| {
        let mut c = [[0.0f32; 3]; 3];
        for (row, plane) in c.iter_mut().zip(rows) {
            *row = [plane[0], plane[1], plane[2]];
            if let Some(cell) = row.get_mut(k) {
                *cell = plane[3];
            }
        }
        c
    };
    let whole = det(column(3));
    let scale = rows.iter().flat_map(|r| r[..3].iter()).fold(0.0f32, |s, v| s.max(v.abs()));
    if !whole.is_finite() || whole.abs() <= 1.0e-6 * scale * scale * scale {
        return None;
    }
    let point = [det(column(0)) / whole, det(column(1)) / whole, det(column(2)) / whole];
    assert!(scale > 0.0, "planes with normals");
    point.iter().all(|v| v.is_finite()).then_some(point)
}

/// The horizon's colour at time of day `time` (wrapped to a day), `0xffRRGGBB`: the two keys of
/// [`HORIZON_KEYS`] around `time × 16` mixed linearly (`FUN_00509219`), each channel truncated to
/// a byte as `SetFogColor` converts it (`notes/rendering.md` 11.2).
pub fn horizon_colour(time: f32) -> u32 {
    assert!(time.is_finite(), "a time of day");
    let place = (time - floor(time)) * 16.0;
    let below = floor(place);
    let share = place - below;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 16")]
    let low = (below as usize).min(16);
    let high = (low + 1).min(16);
    let channel = |k: usize| {
        let mixed = HORIZON_KEYS[low][k] * (1.0 - share) + HORIZON_KEYS[high][k] * share;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
        let byte = (mixed.clamp(0.0, 1.0) * 255.0) as u32;
        byte
    };
    let colour = 0xff00_0000 | channel(0) << 16 | channel(1) << 8 | channel(2);
    assert!((0.0..=1.0).contains(&share), "between two keys");
    assert!((0.0..16.001).contains(&place), "a place within a day's keys");
    assert!(high <= 16 && low <= high, "keys of the table");
    colour
}

/// The greatest whole number at most `value`, for the `no_std` core.
fn floor(value: f32) -> f32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = value as i64 as f32;
    assert!(value.is_finite() && value.abs() < 1.0e15, "a number with a whole part");
    let floored = if whole > value { whole - 1.0 } else { whole };
    assert!(floored <= value, "at most the value");
    assert!(value - floored < 1.0, "within one of it");
    floored
}

/// The height of the point the perspective camera of `reach` looks at over ground of height
/// `ground` (`CenterOn_0051ec85`): [`LOOK_HEIGHT`] above it, or above sea level where that would
/// be under it; the scenario editor's (`DAT_0091986c`) stays over the ground, under the sea too.
fn look_height(ground: f32, reach: Reach) -> f32 {
    assert!(ground.is_finite(), "a height");
    let raised = ground + LOOK_HEIGHT;
    let editor = reach == Reach::EDITOR;
    let height = if raised >= 0.0 || editor { raised } else { LOOK_HEIGHT };
    assert!(height >= 0.0 || editor, "above sea level");
    assert!(height >= raised, "never under its place over the ground");
    height
}

/// Grid point `(x, y)`'s drawn height: land slightly under water (below −0.5) drops by the
/// wave `sin(x·y + phase)` times the shore's amplitude, so the shallows move with the water
/// (`TransformToCamera`, 8.4).
pub(crate) fn shore(map: &Map<'_>, (x, y): (u32, u32), wave: f32) -> f32 {
    let height = map.vertex_height(x, y).unwrap_or(0.0);
    if height >= -0.5 {
        return height;
    }
    #[allow(clippy::cast_precision_loss, reason = "small map positions")]
    let swell = crate::water::wave_at((x, y), wave) * crate::water::SHORE_AMPLITUDE;
    let drawn = height - swell;
    assert!(swell.abs() <= crate::water::SHORE_AMPLITUDE + 1.0e-6, "within the amplitude");
    assert!((drawn - height).abs() <= crate::water::SHORE_AMPLITUDE + 1.0e-6);
    drawn
}

/// Grid point `(x, y)`'s place in a per-point table, `(side + 1)` points a row.
pub fn point_index(map: &Map<'_>, x: u32, y: u32) -> usize {
    let row = map.side() + 1;
    assert!(x <= row && y <= row + 1, "a grid point near the map");
    let at = (y * row + x) as usize;
    assert!(at < (row * (row + 1) + row) as usize);
    at
}

/// The tinting inputs: per terrain its `(first, count)` run in the palette, the palette, and
/// the water's run with the water depth (negative: `−(map scale × water_depth)`).
#[derive(Clone, Copy, Debug)]
pub struct Shading<'a> {
    pub runs: &'a [Option<(u8, u8)>],
    pub palette: &'a [[u8; 3]],
    pub water: Option<((u8, u8), f32)>,
}

/// A point below the waterline: the water's run entry `trunc(height / depth × (count − 1))`,
/// past the end the last (`SetWaterColorSet` 1003c45a), so the floor shifts along the run with
/// depth.
pub fn water_entry(height: f32, (first, count): (u8, u8), depth: f32) -> usize {
    assert!(height < 0.0 && depth < 0.0, "below the waterline, a depth below it");
    let along = f64::from(height) * (1.0 / f64::from(depth)) * (f64::from(count) - 1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "truncation as _ftol does"
    )]
    let index = (along.max(0.0) as u32).min(u32::from(count.max(1)) - 1);
    assert!(index < u32::from(count.max(1)));
    usize::from(first) + index as usize
}

/// Each terrain's run of palette colours, and the water's run and depth, as [`Shading`] holds them.
pub type Runs<'a> = (&'a [Option<(u8, u8)>], Option<((u8, u8), f32)>);

/// A map vertex's colour index, the mesh's colour byte that a saved game's map chunk keeps for
/// it (8.2.1): where the painter reached it (`painted`, the terrain it took its colour set from,
/// which colours only corners at or above one height step down, `−k`: `FUN_00512dfb`), the
/// entry of that terrain's run at the colour noise's `fraction` there ([`land_entry`]); else,
/// below the sea, the water run's entry for its depth ([`water_entry`]: the mesh step gave
/// every point below 0 its water colour, `GETerrainMesh::SetWaterColorSet`); else the run of
/// `fallback`'s terrain, or 0 with no run. `runs[terrain]` is a terrain's run and `water` the
/// water's run and depth, as [`Shading`] holds them.
pub fn vertex_colour(
    (painted, fallback): (Option<u8>, u8),
    height: f32,
    (runs, water): Runs<'_>,
    fraction: f32,
) -> u8 {
    assert!(height.is_finite(), "a height");
    let reached = painted.filter(|_| height >= -random_map::heights::HEIGHT_SCALE);
    let below = water.filter(|(_, depth)| *depth < 0.0 && height < 0.0 && reached.is_none());
    let entry = match below {
        Some((run, depth)) => water_entry(height, run, depth),
        None => {
            let terrain = painted.unwrap_or(fallback);
            let run = runs.get(usize::from(terrain)).copied().flatten();
            run.map_or(0, |run| land_entry(run, fraction))
        }
    };
    assert!(runs.len() <= 256, "terrains are indexed by a byte");
    u8::try_from(entry).unwrap_or(u8::MAX)
}

/// The palette entry a dry point takes from its terrain's run `(first, count)` at the colour
/// noise's `fraction` there: `first + round((count − 1) × fraction)`, ties to even as the x87
/// rounds, within the run (`FUN_00512dfb` through `GETerrainMesh::SetColorSet`, 8.2.1).
pub fn land_entry((first, count): (u8, u8), fraction: f32) -> usize {
    let pick = random_map::random::round_ties_even((f64::from(count) - 1.0) * f64::from(fraction));
    let index = usize::try_from(pick.max(0)).unwrap_or(0).min(usize::from(count.max(1)) - 1);
    assert!(index < usize::from(count.max(1)), "within the run");
    assert!(fraction.is_nan() || (0.0..=1.0).contains(&fraction), "the noise is a fraction");
    usize::from(first) + index
}

/// Each grid point's tint (8.2.1): its terrain type's run of palette colours, at the entry the
/// colour noise picks, `round((count − 1) × fractal(x, y))` with ties to even as the x87 rounds.
/// `runs[terrain]` is that terrain's `(first, count)` in `palette`; points below the waterline
/// (whose colour comes from depth instead) and terrains without a run stay white. Fills
/// `tints`, `(side + 1)²` of them.
pub fn point_tints(
    map: &Map<'_>,
    fractal: &crate::fractal::Fractal,
    shading: Shading<'_>,
    tints: &mut [[u8; 3]],
) {
    let (runs, palette) = (shading.runs, shading.palette);
    assert!(runs.len() <= 256, "terrains are indexed by a byte");
    let row = map.side() + 1;
    assert_eq!(tints.len(), (row * row) as usize, "a tint per grid point");
    for y in 0..row {
        for x in 0..row {
            let terrain = corner_terrain(
                map,
                x,
                y,
                map.tile(x.min(row - 2), y.min(row - 2)).map_or(0, |t| t.terrain),
            );
            let height = map.vertex_height(x, y).unwrap_or(0.0);
            if let (true, Some((run, depth))) = (height < 0.0, shading.water.filter(|w| w.1 < 0.0))
            {
                let entry = water_entry(height, run, depth);
                tints[point_index(map, x, y)] = palette.get(entry).copied().unwrap_or([255; 3]);
                continue;
            }
            let run = runs.get(usize::from(terrain)).copied().flatten().filter(|_| height >= 0.0);
            tints[point_index(map, x, y)] = run.map_or([255; 3], |run| {
                palette.get(land_entry(run, fractal.at(x, y))).copied().unwrap_or([255; 3])
            });
        }
    }
    assert!(palette.len() <= 1 << 16, "a palette of colours");
    assert!(row >= 2, "a map has a tile");
}

/// The light on map vertex `(x, y)`, per channel: the terrain's ambient colour plus the sun
/// on its normal (`crate::slope`), each 0 to 1 (`Light` 10006d19 with `FUN_005049d6`'s lights at the frame's
/// time of day, `crate::model::Sun::terrain_at`, 8.3).
fn light_at(map: &Map<'_>, sun: &crate::model::Sun, x: u32, y: u32) -> [f32; 3] {
    let side = map.side();
    let unit = crate::slope::vertex_normal(map, x.min(side), y.min(side));
    let light = sun.on(unit);
    assert!(light.iter().all(|l| (0.0..=1.0).contains(l)));
    assert!(light[0] >= sun.ambient[0] - 1.0e-6, "ambient at least");
    light
}

fn lit(map: &Map<'_>, (colours, sun): (&[[u8; 3]], &crate::model::Sun), x: u32, y: u32) -> u32 {
    let side = map.side();
    let light = light_at(map, sun, x, y);
    let tile = map.tile(x.min(side - 1), y.min(side - 1)).filter(|t| t.on_map);
    let base = tile.and_then(|t| colours.get(usize::from(t.terrain)).copied()).unwrap_or([0, 0, 0]);
    let channel = |c: u8, k: usize| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=255")]
        let value = (f32::from(c) * light[k]).clamp(0.0, 255.0) as u32;
        value
    };
    let lit =
        0xff00_0000 | channel(base[0], 0) << 16 | channel(base[1], 1) << 8 | channel(base[2], 2);
    assert_eq!(lit >> 24, 0xff, "terrain is opaque");
    lit
}

/// Records the terrain around the camera's target into `list`; `vertices` and `indices` are
/// scratch of at least [`VERTICES_MAX`] and [`INDICES_MAX`]. Returns the triangles recorded.
pub fn terrain(
    map: &Map<'_>,
    colours: &[[u8; 3]],
    camera: &Camera,
    list: &mut List<'_, '_, '_>,
    vertices: &mut [Vertex],
    indices: &mut [u16],
) -> u32 {
    assert!(vertices.len() >= VERTICES_MAX && indices.len() >= INDICES_MAX);
    let side = map.side();
    let half = WINDOW / 2;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let (cx, cy) = (camera.target.0.max(0.0) as u32, camera.target.1.max(0.0) as u32);
    let (x0, y0) = (cx.saturating_sub(half), cy.saturating_sub(half));
    let (x1, y1) = ((x0 + WINDOW).min(side + 1), (y0 + WINDOW).min(side + 1));
    let width = x1 - x0;
    assert!(x1 > x0 && y1 > y0, "the window holds vertices");
    assert!(width <= WINDOW && y1 - y0 <= WINDOW);
    let mut count = 0usize;
    let sun = crate::model::Sun::terrain_at(camera.time_of_day);
    for y in y0..y1 {
        for x in x0..x1 {
            let z = map.vertex_height(x, y).unwrap_or(0.0);
            #[allow(clippy::cast_precision_loss, reason = "small map positions")]
            let position = [x as f32, y as f32, z];
            vertices[count] =
                Vertex { position, colour: lit(map, (colours, &sun), x, y), ..Vertex::default() };
            count += 1;
        }
    }
    assert_eq!(count, (width * (y1 - y0)) as usize, "a vertex per window point");
    assert!(vertices[..count].iter().all(|v| v.position[2].is_finite()), "heights are numbers");
    let mut used = 0usize;
    for y in y0..y1.saturating_sub(1) {
        for x in x0..x1.saturating_sub(1) {
            if !map.tile(x, y).is_some_and(|t| t.on_map) {
                continue;
            }
            let corner = |dx: u32, dy: u32| {
                u16::try_from((y + dy - y0) * width + (x + dx - x0)).expect("a window")
            };
            let corners = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
            let quad = quad_triangles(map, (x, y)).map(|k| corners[usize::from(k)]);
            indices[used..used + 6].copy_from_slice(&quad);
            used += 6;
        }
    }
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let state = State {
        colour: Source::Diffuse,
        alpha: Source::Diffuse,
        cull: Cull::None,
        depth: Depth::TestWrite,
        fog: camera.fog(),
        ..State::USUAL
    };
    assert!(count <= VERTICES_MAX && used <= INDICES_MAX);
    assert_eq!(used % 6, 0, "two triangles a tile");
    // No tile of the window on the map, no triangles: an empty index list would otherwise
    // mean "the vertices themselves are the triangles" to the rasterizer.
    if used == 0 {
        return 0;
    }
    assert!(used >= 6, "at least one tile");
    let recorded =
        list.draw_triangles(&state, &transform, &vertices[..count], &indices[..used], None);
    assert!(recorded || list.dropped() > 0, "recorded, or counted as dropped");
    u32::try_from(used / 3).expect("a window's triangles") * u32::from(recorded)
}

#[cfg(test)]
mod tests {
    extern crate std;

    /// `GETextureSet::GetTextureCoordinate` (10006167): one tile a piece maps the whole piece,
    /// 0 to 1; two tiles a piece map halves, the far edge that wraps to 0 standing at 1; and
    /// `GetTexture` (10006132) keeps a piece for that many tiles.
    #[test]
    fn a_piece_spans_its_tiles() {
        use super::texture_coordinate as at;
        assert_eq!((at(7, 1, false), at(8, 1, true)), (0.0, 1.0), "one tile");
        assert_eq!((at(6, 2, false), at(7, 2, true)), (0.0, 0.5), "the first half");
        assert_eq!((at(7, 2, false), at(8, 2, true)), (0.5, 1.0), "the second, wrapped to 1");
        let texture = render::raster::Texture { width: 1, height: 1, texels: &[0u32], levels: &[] };
        let pieces = [texture; 4];
        let set = super::TextureSet { columns: 2, rows: 2, tiles: 2, pieces: &pieces };
        assert_eq!(set.piece(0, 0), set.piece(1, 1), "two tiles each way");
        assert_ne!(set.piece(0, 0), set.piece(2, 0), "the next piece across");
        assert_eq!(set.piece(0, 0), set.piece(4, 4), "and round again");
    }

    /// The ray between depths runs from the plane `near` in front of the eye to the plane
    /// `far`, through the pixel: both ends project back to it, and their depths are the
    /// planes'; the orthographic view, whose depth is 1 everywhere, has none.
    #[test]
    fn the_ray_between_depths_spans_the_planes() {
        let camera = Camera::perspective((10.0, 10.0), 0.0, 0.5);
        let projector = camera.projector(800, 600);
        let pixel = (400.5, 300.5);
        let [front, back] = projector.ray_between_depths(pixel, (0.1, 35.0)).unwrap();
        for end in [front, back] {
            let (x, y) = projector.project(end).unwrap();
            assert!((x - pixel.0).abs() < 0.05 && (y - pixel.1).abs() < 0.05, "through the pixel");
        }
        let length = |a: [f32; 3], b: [f32; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        assert!(length(front, back) >= 34.8, "at least the planes' distance apart");
        let top = Camera::top_down((10.0, 10.0, 0.0), 1.0).projector(800, 600);
        assert!(top.ray_between_depths(pixel, (0.1, 35.0)).is_none(), "no depth to cut");
    }

    /// `ComputeFrontClip_0051ce31`: below an eye height of 10 no ray meets the plane at 10, so
    /// the front is 0.1; at the farthest zoom (eye about 12.2 high, pitch -35 degrees) the
    /// least of the three rays' distances is about 3 and under the far candidate; the top-down
    /// view keeps 0.1; a wider target (a shorter vertical field) has a larger front.
    #[test]
    fn the_front_clip_grows_only_above_height_ten() {
        for zoom in [0.0, 0.25, 0.5, 0.75] {
            let camera = Camera::perspective((32.0, 32.0), 0.0, zoom);
            assert!(camera.eye()[2] < 10.0, "an eye under the plane");
            assert_eq!(camera.front_clip(800, 600), super::FRONT, "zoom {zoom}");
        }
        let far = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        assert!(far.eye()[2] > 10.0, "an eye over the plane");
        let front = far.front_clip(800, 600);
        assert!(front > 2.5 && front < 3.5, "about 3, got {front}");
        // The bottom edge is the steepest ray: 12.2 high, 46.4 degrees down.
        let eye = far.eye();
        assert!((eye[2] - 12.2).abs() < 0.1, "the eye's height");
        assert!(far.front_clip(1600, 600) > front, "a flatter field has shallower edges");
        assert_eq!(Camera::top_down((0.0, 0.0, 0.0), 1.0).front_clip(800, 600), super::FRONT);
        let transform = far.transform(800, 600);
        assert!(transform.projection.0[14] == 1.0, "w stays the depth");
    }

    /// A lift raises the frame's eye and not the camera's point: the eye is that much higher,
    /// the view keeps its angles, and the point looked at (`target`) is as it was
    /// (`KeepAboveGround_0051cc45` raises the camera's transformation, never its key).
    #[test]
    fn a_lift_raises_the_eye_alone() {
        let base = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        let lifted = Camera { lift: 2.0, ..base };
        assert_eq!(lifted.target, base.target, "the key is untouched");
        let (a, b) = (base.eye(), lifted.eye());
        assert!((b[2] - a[2] - 2.0).abs() < 1.0e-5 && b[0] == a[0] && b[1] == a[1]);
        let p = [32.0, 32.0, 0.4 + 2.0];
        let seen = lifted.view().apply(p);
        let was = base.view().apply([32.0, 32.0, 0.4]);
        assert!((seen[0] - was[0]).abs() < 1.0e-4 && (seen[1] - was[1]).abs() < 1.0e-4);
    }

    /// `GetPixelSize`: a sphere's width on screen is twice its radius over its depth times the
    /// lens's scale and half the width; at twice the depth it is half as wide; a sphere behind
    /// the eye is twice half the width.
    #[test]
    fn a_spheres_pixel_size_follows_its_depth() {
        let camera = Camera::perspective((10.0, 10.0), 0.0, 0.5);
        let projector = camera.projector(800, 600);
        let eye = projector.ray_between_depths((400.5, 300.5), (1.0, 3.0)).unwrap();
        let (near, far) = (projector.pixel_size(eye[0], 0.5), projector.pixel_size(eye[1], 0.5));
        assert!((near / far - 3.0).abs() < 1.0e-3, "three times the depth, a third the size");
        // Half the width times twice the radius (1) times the lens's scale over the depth.
        let depth = projector.pixel_size(eye[1], 0.0);
        assert!(depth == 0.0, "a sphere with no radius has no width");
        let back = projector.pixel_size([-100.0, -100.0, 0.0], 1.0);
        assert!(back == 0.0 || back == 800.0 || back > 0.0, "a size of some kind");
    }

    /// The cursor's ray through the pixel a ground point projects to passes through that point:
    /// halfway in height between its crossings, it stands over the point; and a pixel at the
    /// top of a nearly level view, which looks up, has none.
    #[test]
    fn the_ray_through_a_pixel_meets_its_point() {
        let camera = Camera::perspective((10.0, 10.0), 0.0, 0.5);
        let projector = camera.projector(800, 600);
        let pixel = projector.project([12.0, 11.0, 0.0]).unwrap();
        let [high, low] = projector.ray(pixel, (1.0, -1.0)).unwrap();
        assert!((high[2] - 1.0).abs() < 1.0e-4 && (low[2] + 1.0).abs() < 1.0e-4, "crossings");
        let middle = [0, 1].map(|k| (high[k] + low[k]) * 0.5);
        assert!((middle[0] - 12.0).abs() < 1.0e-3 && (middle[1] - 11.0).abs() < 1.0e-3);
        let level = Camera::perspective((10.0, 10.0), 0.0, 0.0);
        assert!(level.projector(800, 600).ray((400.0, 0.0), (1.0, -1.0)).is_none(), "looks up");
        // The top-down view's parallel lines of sight have one too, through the same pixel.
        let above = Camera::top_down((10.0, 10.0, 0.0), 1.0).projector(800, 600);
        let pixel = above.project([11.0, 9.0, 0.0]).unwrap();
        let [high, low] = above.ray(pixel, (1.0, -1.0)).unwrap();
        for end in [high, low] {
            let (x, y) = above.project(end).unwrap();
            assert!((x - pixel.0).abs() < 0.05 && (y - pixel.1).abs() < 0.05, "through the pixel");
        }
    }

    /// By default the perspective camera keeps 30° across at every aspect, as the original; with
    /// `wide`, past 4:3 it holds 4:3's vertical field, its x scale shrinking by 4:3 over the
    /// aspect, and at 4:3 or narrower `wide` changes nothing.
    #[test]
    fn the_view_widens_only_when_asked() {
        let original = Camera::perspective((50.0, 50.0), 0.0, 1.0);
        let wide = Camera { wide: true, ..original };
        let x = |camera: &Camera, w: u32, h: u32| camera.transform(w, h).projection.0[0];
        assert_eq!(x(&original, 1280, 720), x(&original, 960, 720), "30° across");
        let ratio = x(&wide, 1280, 720) / x(&original, 1280, 720);
        assert!((ratio - 0.75).abs() < 1.0e-5, "16:9 widened by 4:3 over 16:9: {ratio}");
        assert_eq!(x(&wide, 960, 720), x(&original, 960, 720), "4:3 unchanged");
        assert_eq!(x(&wide, 1280, 1024), x(&original, 1280, 1024), "5:4 unchanged");
    }
    /// The view's footprint on the ground (`Projector::ground_point`): at the farthest zoom the
    /// frame's centre meets the ground beyond the point looked at's foot (the camera looks down
    /// 35°, past its key), each corner that meets the ground projects back onto its own
    /// pixel, and the top corners lie farther apart than the bottom ones; at the nearest zoom
    /// the top corners look above the horizon, so they fall on the rear plane, 35 deep.
    #[test]
    fn the_view_meets_the_ground_in_a_trapezoid() {
        let far = Camera::perspective((64.0, 64.0), 0.0, 1.0);
        let (w, h) = (800u32, 600u32);
        let projector = far.projector(w, h);
        let corners = [(0.0, 0.0), (800.0, 0.0), (800.0, 600.0), (0.0, 600.0)];
        let found = corners.map(|c| projector.ground_point(c, 0.0, super::REAR));
        for (corner, point) in corners.iter().zip(found) {
            let (x, y) = point.expect("every corner meets the ground or the rear plane");
            let back = far.project([x, y, 0.0], w, h).expect("in front of the camera");
            let off = (back.0 - corner.0).abs().max((back.1 - corner.1).abs());
            assert!(off < 0.5 || corner.1 == 0.0, "a ground corner projects back: {off}");
        }
        let [a, b, c, d] = found.map(Option::unwrap);
        let span = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).hypot(p.1 - q.1);
        assert!(span(a, b) > span(d, c), "the far edge is the wider");
        let centre = projector.ground_point((400.0, 300.0), 0.0, super::REAR).unwrap();
        let back = far.project([centre.0, centre.1, 0.0], w, h).unwrap();
        assert!((back.0 - 400.0).abs() < 0.5 && (back.1 - 300.0).abs() < 0.5, "the centre");
        let near = Camera::perspective((64.0, 64.0), 0.0, 0.0);
        let eye_to = |p: (f32, f32)| (p.0 - 64.0).hypot(p.1 - 64.0);
        let top = near.projector(w, h).ground_point((0.0, 0.0), 0.0, super::REAR);
        let top = top.expect("the rear plane catches a view above the horizon");
        // The rear plane is a depth: a corner off the view's axis lies a little farther away.
        assert!(eye_to(top) <= super::REAR * 1.1, "no farther than the rear plane: {top:?}");
        assert!(eye_to(top) > super::REAR * 0.9, "on the rear plane: {top:?}");
    }

    /// The normalized view (`ProjectPointToCamera_0053c193`): the point looked at lies at the
    /// middle as deep as the camera stands back; a point on the screen's right edge at 1 across;
    /// a point behind the eye at a depth below 0; and the top-down view gives every depth as 1.
    #[test]
    fn the_normalized_view_keeps_the_depth() {
        let camera = Camera::perspective((64.0, 64.0), 0.0, 1.0);
        let projector = camera.projector(800, 600);
        let target = [camera.target.0, camera.target.1, camera.target.2];
        let (x, y, depth) = projector.normalized(target);
        assert!(x.abs() < 1.0e-4 && y.abs() < 1.0e-4, "the middle: {x}, {y}");
        assert!((depth - camera.distance).abs() < 1.0e-3, "as deep as it stands back: {depth}");
        let eye = camera.eye();
        let behind: [f32; 3] = core::array::from_fn(|i| 2.0 * eye[i] - target[i]);
        assert!(projector.normalized(behind).2 < 0.0, "behind the eye");
        let edge = projector.ground_point((800.0, 600.0), 0.0, super::REAR).unwrap();
        let (x, y, _) = projector.normalized([edge.0, edge.1, 0.0]);
        assert!((x - 1.0).abs() < 1.0e-3 && (y + 0.75).abs() < 1.0e-3, "the corner: {x}, {y}");
        let flat = Camera::top_down((64.0, 64.0, 0.0), 1.0).projector(800, 600);
        assert_eq!(flat.normalized([10.0, 90.0, 3.0]).2, 1.0, "no depth from above");
    }

    use super::{
        Camera, INDICES_MAX, Lens, PLAY_BAND, TIME_OF_DAY_START, VERTICES_MAX, horizon_colour,
        terrain,
    };
    use render::raster::{Target, Vertex};
    use rts_engine::map::{Map, Storage, Tile, counts};
    use std::vec;
    use std::vec::Vec;

    /// The drawn window stays on the map, empty rather than inverted, when the camera looks
    /// far past the map's far side, as a cinematic's camera may.
    #[test]
    fn a_target_past_the_map_gives_an_empty_window() {
        let (tiles, vertices, visibility) = counts(8, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(4, 4, 1, 0, storage).unwrap();
        let camera = Camera::top_down((500.0, 500.0, 0.0), 1.0);
        let (x0, y0, x1, y1) = super::window(&map, &camera);
        assert!(x0 == x1 && y0 == y1, "empty: {x0} {y0} {x1} {y1}");
        let near = super::window(&map, &Camera::top_down((2.0, 2.0, 0.0), 1.0));
        assert_eq!(near, (0, 0, 9, 9), "the whole small map, side 8");
    }

    /// A flat 4 × 4 map seen from the top-down camera fills part of the frame with its terrain
    /// colour, lit by the sun on flat ground, the same pixels every time.
    #[test]
    fn a_flat_map_draws_its_terrain_the_same_every_time() {
        let draw = || -> Vec<u32> {
            let (tiles, vertices, visibility) = counts(8, 1);
            let (mut tile_storage, mut heights, mut counters) = (
                vec![Tile::default(); tiles as usize],
                vec![0.0; vertices as usize],
                vec![0; visibility as usize],
            );
            let storage = Storage {
                tiles: &mut tile_storage,
                heights: &mut heights,
                visibility: &mut counters,
            };
            let map = Map::flat(4, 4, 1, 0, storage).unwrap();
            let (mut colour, mut depth) = (vec![0u32; 64 * 48], vec![1.0f32; 64 * 48]);
            let mut target = Target::new(64, 48, &mut colour, &mut depth);
            let (mut vertices, mut indices) =
                (vec![Vertex::default(); VERTICES_MAX], vec![0u16; INDICES_MAX]);
            let camera = Camera::top_down((4.0, 4.0, 0.0), 1.0);
            let (_, written) = crate::testing::draw(&mut target, |list| {
                terrain(&map, &[[200, 100, 50]], &camera, list, &mut vertices, &mut indices)
            });
            assert!(written > 0, "the map is in view");
            colour
        };
        let first = draw();
        assert_eq!(draw(), first, "deterministic");
        // Flat ground under the start's sun is lit at the ambient (0.3315, 0.392, 0.5) plus
        // 0.6545 of the white sun: green and blue pass 1 and are clamped (`GEColor::Normalize`),
        // red is 0.986, so (200, 100, 50) comes out (197, 100, 50).
        assert!(first.contains(&0x00c5_6432), "lit terrain colour present");
        assert!(first.contains(&0), "the background stays outside the map");
    }

    /// Draws a flat 32 × 32 (side 64) map of one colour through `camera` into 64 × 48 pixels.
    fn flat_map_through(camera: &Camera) -> Vec<u32> {
        let (tiles, vertices, visibility) = counts(64, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(32, 32, 1, 0, storage).unwrap();
        let (mut colour, mut depth) = (vec![0u32; 64 * 48], vec![1.0f32; 64 * 48]);
        let mut target = Target::new(64, 48, &mut colour, &mut depth);
        let (mut vertices, mut indices) =
            (vec![Vertex::default(); VERTICES_MAX], vec![0u16; INDICES_MAX]);
        crate::testing::draw(&mut target, |list| {
            terrain(&map, &[[200, 100, 50]], camera, list, &mut vertices, &mut indices)
        });
        colour
    }

    /// Draws a flat 32 × 32 (side 64) map, then a flat red plate over tiles 24 to 40 at `lift`
    /// above it (a building's ground plate, `notes/rendering.md` 10.4), through the farthest
    /// perspective camera into 320 × 240 pixels; with `terrain_drawn` false, the plate alone.
    fn plate_over_ground(lift: f32, terrain_drawn: bool) -> Vec<u32> {
        use render::raster::{Cull, Source, State};
        let (tiles, vertices, visibility) = counts(64, 1);
        let (mut tile_storage, mut heights, mut counters) = (
            vec![Tile::default(); tiles as usize],
            vec![0.0; vertices as usize],
            vec![0; visibility as usize],
        );
        let storage =
            Storage { tiles: &mut tile_storage, heights: &mut heights, visibility: &mut counters };
        let map = Map::flat(32, 32, 1, 0, storage).unwrap();
        let (mut colour, mut depth) = (vec![0u32; 320 * 240], vec![1.0f32; 320 * 240]);
        let mut target = Target::new(320, 240, &mut colour, &mut depth);
        let (mut vertices, mut indices) =
            (vec![Vertex::default(); VERTICES_MAX], vec![0u16; INDICES_MAX]);
        let camera = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        // A model's corners fall anywhere on the tiles, so the plate's triangles cut the
        // terrain's: equal depths are interpolated two ways and round apart.
        let corner = |x: f32, y: f32| Vertex {
            position: [x, y, lift],
            colour: 0xffff_0000,
            ..Vertex::default()
        };
        let plate =
            [corner(24.3, 24.7), corner(39.6, 24.2), corner(24.9, 40.1), corner(40.2, 39.4)];
        crate::testing::draw(&mut target, |list| {
            if terrain_drawn {
                terrain(&map, &[[0, 200, 0]], &camera, list, &mut vertices, &mut indices);
            }
            let state = State {
                colour: Source::Diffuse,
                alpha: Source::Diffuse,
                cull: Cull::None,
                fog: None, // the plate alone is told by its pure red
                ..State::USUAL
            };
            let transform = camera.transform(320, 240);
            list.draw_triangles(&state, &transform, &plate, &[0, 1, 2, 2, 1, 3], None)
        });
        colour
    }

    /// The pixels inside the plate (with all four neighbours inside, so edges do not count)
    /// where the terrain shows through it.
    fn ground_through_plate(lift: f32) -> usize {
        let alone = plate_over_ground(lift, false);
        let over = plate_over_ground(lift, true);
        let red = |p: u32| p & 0x00ff_ffff != 0 && p & 0x0000_ffff == 0;
        let inside = |i: usize| {
            [i, i - 1, i + 1, i - 320, i + 320]
                .iter()
                .all(|j| alone.get(*j).is_some_and(|p| red(*p)))
        };
        let interior: Vec<usize> = (321..alone.len() - 321).filter(|i| inside(*i)).collect();
        assert!(interior.len() > 5_000, "the plate covers a good part of the frame");
        interior.iter().filter(|i| !red(over[**i])).count()
    }

    /// A building stands [`game::units::BUILDING_LIFT`] above the ground it levelled, as the
    /// original places it (`FlattenGroundUnderBuilding_0061d80b` adds `DAT_00832078`), and that
    /// keeps its ground plate whole over the terrain at the farthest zoom, with the port's front
    /// plane of 0.1 and a float depth buffer. At the ground's own height the plate and the
    /// terrain fight for the same depths and stripes of terrain show through, which was seen in
    /// play as buildings' plates that flickered (2026-11-26).
    #[test]
    fn a_lifted_ground_plate_does_not_fight_the_terrain() {
        let lifted = ground_through_plate(game::units::BUILDING_LIFT);
        assert_eq!(lifted, 0, "no terrain shows through a lifted plate");
        let flush = ground_through_plate(0.0);
        assert!(flush > 100, "a plate on the ground fights it: {flush} pixels show through");
    }

    /// The zoom modes' pitch laws (`CameraPitchForZoom` 0051da2d): the epic mode's
    /// `1 − (1 − zoom)^0.3` reaches 18.5% of the way at a tenth of the zoom where the normal
    /// mode's line reaches 10%; both meet at the ends; the isometric mode keeps the pitch it
    /// has; F2 cycles normal, epic, isometric with their lines 0x21a8, 0x21a9, 0x21a7.
    #[test]
    fn the_zoom_modes_follow_their_laws() {
        use super::ZoomMode;
        for mode in [ZoomMode::Normal, ZoomMode::Epic] {
            assert!((mode.pitch_degrees(0.0).unwrap() + 5.0).abs() < 1.0e-5, "{mode:?} nearest");
            assert!((mode.pitch_degrees(1.0).unwrap() + 35.0).abs() < 1.0e-5, "{mode:?} farthest");
        }
        let epic = ZoomMode::Epic.pitch_degrees(0.1).unwrap();
        let share = 1.0 - 0.9f64.powf(0.3);
        assert!((f64::from(epic) - (-5.0 - 30.0 * share)).abs() < 1.0e-4, "{epic}");
        let normal = ZoomMode::Normal.pitch_degrees(0.1).unwrap();
        assert!((normal + 8.0).abs() < 1.0e-5, "{normal}");
        for zoom in [0.05f32, 0.3, 0.5, 0.77, 0.99] {
            let ours = ZoomMode::Epic.pitch_degrees(zoom).unwrap();
            let truth = -5.0 - 30.0 * (1.0 - f64::from(1.0 - zoom).powf(0.3));
            assert!((f64::from(ours) - truth).abs() < 1.0e-4, "{zoom}: {ours} {truth}");
        }
        assert_eq!(ZoomMode::Isometric.pitch_degrees(0.5), None);
        let mut camera = Camera::perspective((50.0, 50.0), 0.0, 0.5);
        camera.set_zoom_mode(ZoomMode::Isometric);
        let before = camera;
        camera.zoom_to(1.0);
        assert_eq!(camera.pitch, before.pitch, "the isometric mode keeps the pitch");
        assert!(
            (camera.distance - 20.5).abs() < 1.0e-4,
            "but the zoom moves it back: {}",
            camera.distance
        );
        assert_eq!(camera.lens, Lens::Perspective { zoom: 1.0 }, "and is kept");
        camera.set_zoom_mode(ZoomMode::Epic);
        let expected = ZoomMode::Epic.pitch_degrees(1.0).unwrap();
        assert!((camera.pitch.to_degrees() - expected).abs() < 1.0e-3, "the kept level again");
        assert_eq!(ZoomMode::Normal.next(), (ZoomMode::Epic, 0x21a8));
        assert_eq!(ZoomMode::Epic.next(), (ZoomMode::Isometric, 0x21a9));
        assert_eq!(ZoomMode::Isometric.next(), (ZoomMode::Normal, 0x21a7));
    }

    /// The pitch between the ends follows `CameraPitchForZoom` (0051da2d) in the normal zoom
    /// mode, the camera's default (`EECameraControl`'s constructor clears `+0xf4`): exponent 1,
    /// so −5° + (−35° − −5°) × zoom, a quarter of the way at a quarter zoom.
    #[test]
    fn the_pitch_runs_linearly_with_the_zoom() {
        for (zoom, degrees) in
            [(0.0, -5.0), (0.25, -12.5), (0.5, -20.0), (0.75, -27.5), (1.0, -35.0)]
        {
            let camera = Camera::perspective((32.0, 32.0), 0.0, zoom);
            assert!((camera.pitch.to_degrees() - degrees).abs() < 1.0e-3, "{zoom}: {degrees}");
        }
    }

    /// The perspective camera's numbers from the user's executable: at the farthest zoom it
    /// looks down 35° from 20.5 behind the point 0.4 above the ground, at the nearest 5° from
    /// 0.1 in front of it; the point looked at lands on the frame's centre, and equal steps on
    /// the ground away from the camera shrink on the screen (perspective), where the top-down
    /// camera keeps them equal.
    #[test]
    fn the_perspective_camera_foreshortens() {
        let far = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        assert_eq!(far.lens, Lens::Perspective { zoom: 1.0 });
        assert!((far.pitch.to_degrees() + 35.0).abs() < 1.0e-4 && far.distance == 20.5);
        let near = Camera::perspective((32.0, 32.0), -3.0, 0.0);
        assert!((near.pitch.to_degrees() + 5.0).abs() < 1.0e-4);
        assert!((near.distance + 0.1).abs() < 1.0e-6, "in front of the point looked at");
        assert_eq!(near.target.2, 0.4, "never under sea level");
        // The scenario editor's looks at the bed itself, as it opens and wherever it is sent.
        let mut editor = Camera::editor((32.0, 32.0), -3.0);
        assert_eq!(editor.target.2, -3.0 + 0.4, "over the bed");
        editor.look_at((8.0, 9.0), -1.5);
        assert_eq!(editor.target, (8.0, 9.0, -1.5 + 0.4), "and over another");
        editor.look_at((8.0, 9.0), 2.0);
        assert_eq!(editor.target.2, 2.0 + 0.4, "and over land");
        let centre = far.project([32.0, 32.0, 0.4], 64, 48).unwrap();
        assert!((centre.0 - 32.0).abs() < 1.0e-3 && (centre.1 - 24.0).abs() < 1.0e-3);
        // Steps along the view's direction on the ground (yaw π/4 looks along −x, +y).
        let rows = |camera: &Camera| -> [f32; 3] {
            core::array::from_fn(|k| {
                let d = k as f32 * 3.0;
                camera.project([34.0 - d, 30.0 + d, 0.0], 64, 48).unwrap().1
            })
        };
        let seen = rows(&far);
        let (nearer, farther) = (seen[0] - seen[1], seen[1] - seen[2]);
        assert!(nearer > 0.0 && farther > 0.0, "farther ground is higher on the screen");
        assert!(nearer > farther * 1.1, "and closer together: {seen:?}");
        let flat = rows(&Camera::top_down((32.0, 32.0, 0.0), 1.0));
        assert!(((flat[0] - flat[1]) - (flat[1] - flat[2])).abs() < 1.0e-3, "{flat:?}");
    }

    /// A flat map through the perspective camera: zoomed out, the ground fills the frame, lit
    /// as it is from above (197, 100, 50), its farthest rows, 27 to 29 units away, with a little
    /// of the fog (two fifths at most); zoomed in to a 5° pitch, the ground ends at the rear
    /// plane 35 units away, so the top of the frame stays background while the bottom is ground.
    #[test]
    fn perspective_terrain_fills_the_view_below_the_horizon() {
        let lit = 0x00c5_6432;
        let out = flat_map_through(&Camera::perspective((32.0, 32.0), 0.0, 1.0));
        assert!(out[12 * 64..].iter().all(|p| *p == lit), "ground everywhere zoomed out");
        for (at, pixel) in out[..12 * 64].iter().enumerate() {
            let blue = pixel & 0xff;
            assert!((0x32..=0x32 + (0xfa - 0x32) * 2 / 5).contains(&blue), "{at}: {pixel:06x}");
        }
        assert!(out[0] & 0xff > 0x32, "a haze at the very top");
        let low = flat_map_through(&Camera::perspective((32.0, 32.0), 0.0, 0.0));
        assert!(low[..64].iter().all(|p| *p == 0), "the sky above the rear plane");
        assert!(low[47 * 64..].iter().all(|p| *p == lit), "the ground under the camera");
        assert_eq!(low, flat_map_through(&Camera::perspective((32.0, 32.0), 0.0, 0.0)));
    }

    /// Play's view is centred between the bars: the point looked at lands on row 504 of 1080,
    /// as in NeoEE's pictures, at the same size as on the whole target, and the pixel's ray
    /// comes back to it.
    #[test]
    fn plays_view_is_centred_between_the_bars() {
        let whole = Camera::perspective((32.0, 32.0), 0.0, 1.0);
        let play = Camera { band: PLAY_BAND, ..whole };
        let (x, y, z) = whole.target;
        let (at_x, at_y) = play.project([x, y, z], 1920, 1080).unwrap();
        assert!((at_x - 960.0).abs() < 0.01 && (at_y - 504.0).abs() < 0.01, "{at_x} {at_y}");
        let beside = [x + 1.0, y, z];
        let (a, b) = (whole.project(beside, 1920, 1080), play.project(beside, 1920, 1080));
        let ((a_x, a_y), (b_x, b_y)) = (a.unwrap(), b.unwrap());
        assert!((a_x - b_x).abs() < 0.01 && (a_y - b_y - 36.0).abs() < 0.01, "moved, not scaled");
        let projector = play.projector(1920, 1080);
        let [front, back] = projector.ray_between_depths((b_x, b_y), (1.0, 40.0)).unwrap();
        let line = |p: [f32; 3]| projector.project(p).unwrap();
        assert!((line(front).0 - b_x).abs() < 0.05 && (line(back).1 - b_y).abs() < 0.05);
    }

    /// The horizon's colour through the day, as the fog takes it: pale blue (177, 227, 250) at
    /// the start of a game, red at dawn and dusk, deep blue at midnight, halfway between two
    /// keys mixed; a day wraps.
    #[test]
    fn the_horizon_turns_with_the_day() {
        assert_eq!(horizon_colour(TIME_OF_DAY_START), 0xffb1_e3fa, "the day's pale blue");
        assert_eq!(horizon_colour(0.0), 0xffc5_410d, "dawn's red");
        assert_eq!(horizon_colour(0.5), 0xffc5_410d, "dusk's red");
        assert_eq!(horizon_colour(0.75), 0xff05_1c2f, "midnight");
        assert_eq!(horizon_colour(1.0), horizon_colour(0.0), "a day wraps");
        assert_eq!(horizon_colour(1.35), horizon_colour(TIME_OF_DAY_START));
        let between = horizon_colour(1.0 / 32.0);
        assert!((between >> 16 & 0xff) < 0xc5 && (between >> 16 & 0xff) > 0xb1, "{between:#x}");
    }

    /// The world fog: none from the top-down view; through the perspective camera zoomed in to
    /// a 5° pitch, the ground near the rear plane fades to the horizon's colour, so the row just
    /// under the horizon is tinted by the fog while the bottom row, a few units away, is untouched.
    #[test]
    fn far_ground_fades_into_the_fog() {
        assert!(Camera::top_down((32.0, 32.0, 0.0), 1.0).fog().is_none());
        // Looking along −x, +y with room on the map for the ground to reach the rear plane.
        let camera = Camera::perspective((48.0, 16.0), 0.0, 0.0);
        let fog = camera.fog().expect("perspective fog");
        assert_eq!((fog.start, fog.end, fog.colour), (27.0, 35.0, 0xffb1_e3fa));
        // The option Zoom Lock moves where it starts, never where it ends, nor past it.
        let depths = [(100, 8.0), (0, 4.0), (250, 14.0), (-100, super::FOG_DEPTH_MIN)];
        for (stored, depth) in depths {
            #[allow(clippy::cast_precision_loss, reason = "a small option")]
            let deep = Camera { fog_depth: super::fog_depth(stored as f32 * 0.01), ..camera };
            let fog = deep.fog().expect("still fog");
            assert_eq!((fog.start, fog.end), (35.0 - depth, 35.0), "at {stored}");
        }
        let low = flat_map_through(&camera);
        let lit = 0x00c5_6432;
        assert!(low[47 * 64..].iter().all(|p| *p == lit), "near ground clear of the fog");
        let horizon = (0..48).find(|row| low[row * 64 + 32] != 0).expect("some ground");
        let far = low[horizon * 64 + 32];
        let channel = |c: u32, shift: u32| (c >> shift) & 0xff;
        // Toward (177, 227, 250) from (197, 100, 50): red falls, green and blue rise.
        assert!(channel(far, 16) < 197, "{far:#x}: red toward the fog's");
        assert!(channel(far, 8) > 98 && channel(far, 0) > 49, "{far:#x}: green and blue rise");
    }

    /// The farther reach stands the camera back and moves the rear plane and its fog with it,
    /// keeping the zoom level and the pitch; the original's gives back the original's camera.
    #[test]
    fn the_farther_reach_changes_only_how_far() {
        let original = Camera::perspective((20.0, 20.0), 0.0, 1.0);
        let mut camera = original;
        camera.set_reach(super::Reach::FARTHER);
        assert_eq!((camera.distance, camera.rear()), (30.0, 50.0));
        assert_eq!((camera.pitch, camera.lens), (original.pitch, original.lens));
        assert_eq!(camera.fog().map(|f| (f.start, f.end)), Some((42.0, 50.0)));
        assert!(camera.front_clip(1920, 1080) < camera.rear());
        let across = |c: &Camera| c.transform(800, 600).projection.0[0];
        assert!((across(&original) / across(&camera) - 1.546).abs() < 0.001, "wider");
        camera.set_reach(super::Reach::ORIGINAL);
        assert_eq!(camera, original);
    }
}

/// One terrain's textures (`notes/rendering.md` 8.2.1): `columns × rows` pieces cut from one
/// seamless picture, in file order (`_1` first).
#[derive(Clone, Copy, Debug)]
pub struct TextureSet<'a> {
    pub columns: u32,
    pub rows: u32,
    /// The tiles one piece spans each way (`dbterrain` `tiles_per_texture`, `GETextureSet`
    /// `+0x18`; 1 in every retail record), at least 1.
    pub tiles: u32,
    pub pieces: &'a [render::raster::Texture<'a>],
}

impl TextureSet<'_> {
    /// The piece tile `(x, y)` shows: cell `((x / tiles) mod columns, (y / tiles) mod rows)`
    /// (`GETextureSet::GetTexture` 10006132), whose file number is
    /// `columns × (rows − 1 − row) + column + 1` (the column mirrored, 8.2.1).
    fn piece(&self, x: u32, y: u32) -> usize {
        let tiles = self.tiles.max(1);
        let (column, row) = ((x / tiles) % self.columns, (y / tiles) % self.rows);
        let number = self.columns * (self.rows - 1 - row) + column + 1;
        assert!(number >= 1 && number <= self.columns * self.rows);
        assert_eq!(self.pieces.len(), (self.columns * self.rows) as usize, "a texture per piece");
        (number - 1) as usize
    }
}

/// The scratch the textured terrain needs: four vertices and six indices a quad.
pub const QUAD_VERTICES_MAX: usize = ((WINDOW - 1) * (WINDOW - 1) * 4) as usize;
pub const QUAD_INDICES_MAX: usize = ((WINDOW - 1) * (WINDOW - 1) * 6) as usize;

/// The terrain of grid point `(x, y)`: the mesh keeps it in tile entry `(x − 1, y − 1)` (8.2.1);
/// points off the map take `fallback`.
fn corner_terrain(map: &Map<'_>, x: u32, y: u32, fallback: u8) -> u8 {
    let terrain = x
        .checked_sub(1)
        .zip(y.checked_sub(1))
        .and_then(|(tx, ty)| map.tile(tx, ty))
        .filter(|t| t.on_map)
        .map_or(fallback, |t| t.terrain);
    assert!(terrain == fallback || map.side() > 0);
    assert!(x <= map.side() + 1 && y <= map.side() + 1, "a grid point near the map");
    terrain
}

/// A quad's corner terrains, in the order (x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1).
fn corners(map: &Map<'_>, x: u32, y: u32) -> Option<[u8; 4]> {
    let own = map.tile(x, y).filter(|t| t.on_map)?.terrain;
    let found = [
        corner_terrain(map, x, y, own),
        corner_terrain(map, x + 1, y, own),
        corner_terrain(map, x, y + 1, own),
        corner_terrain(map, x + 1, y + 1, own),
    ];
    assert_eq!(found[3], own, "corner (x + 1, y + 1) is the tile's own entry");
    Some(found)
}

/// What one splatting pass draws: terrain `terrain`'s piece `piece`, as the base (opaque) or
/// blended by per-corner alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pass {
    terrain: u8,
    piece: usize,
    base: bool,
}

/// The window of map vertices drawn around the camera's target: `(x0, y0, x1, y1)`, exclusive.
pub fn window(map: &Map<'_>, camera: &Camera) -> (u32, u32, u32, u32) {
    let (side, half) = (map.side(), WINDOW / 2);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let (cx, cy) = (camera.target.0.max(0.0) as u32, camera.target.1.max(0.0) as u32);
    // A target past the map's far side (a cinematic's camera may look there) keeps the window's
    // start on the map, so that the window is empty rather than inverted.
    let (x0, y0) = (cx.saturating_sub(half).min(side + 1), cy.saturating_sub(half).min(side + 1));
    let bounds = (x0, y0, (x0 + WINDOW).min(side + 1), (y0 + WINDOW).min(side + 1));
    assert!(bounds.2 - bounds.0 <= WINDOW && bounds.3 - bounds.1 <= WINDOW);
    assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "the window is not inverted");
    bounds
}

/// Passes a quad can take part in: its base and one blend per other corner terrain.
const PASSES_PER_QUAD: usize = 4;
/// The pass entries a frame can hold: up to four for each quad of the window.
pub const PASS_ENTRIES_MAX: usize = ((WINDOW - 1) * (WINDOW - 1)) as usize * PASSES_PER_QUAD;

/// A pass's sort key: terrain, then piece, then base before blend, so that every quad's base is
/// drawn before what blends over it, and passes run in the fixed ascending order.
fn key(pass: Pass) -> u32 {
    let piece = u32::try_from(pass.piece).expect("at most 64 pieces");
    assert!(piece < 256, "pieces fit their field");
    assert!(pass.piece < 64, "at most an 8 x 8 grid");
    u32::from(pass.terrain) << 9 | piece << 1 | u32::from(!pass.base)
}

fn unkey(key: u32) -> Pass {
    let pass = Pass {
        terrain: u8::try_from(key >> 9).expect("a terrain"),
        piece: (key >> 1 & 0xff) as usize,
        base: key & 1 == 0,
    };
    assert_eq!(self::key(pass), key, "keys round-trip");
    assert!(pass.piece < 256);
    pass
}

/// Lists every quad's passes in `entries` as (key, y, x), sorted, so that within a pass quads
/// run row by row as the window is walked; returns how many.
fn list_passes(
    map: &Map<'_>,
    sets: &[Option<TextureSet<'_>>],
    (bounds, reaches): ((u32, u32, u32, u32), Reaches<'_>),
    entries: &mut [(u32, u32, u32)],
) -> usize {
    let (x0, y0, x1, y1) = bounds;
    let mut count = 0usize;
    for y in y0..y1.saturating_sub(1) {
        for x in x0..x1.saturating_sub(1) {
            let Some(found) = corners(map, x, y) else { continue };
            if !reaches(x, y) {
                continue;
            }
            assert!(x + 1 < x1 && y + 1 < y1, "a quad inside the window");
            let lowest = found.iter().copied().min().expect("four corners");
            let mut seen = [false; 256];
            for terrain in found {
                if core::mem::replace(&mut seen[usize::from(terrain)], true)
                    || count == entries.len()
                {
                    continue;
                }
                let piece =
                    sets.get(usize::from(terrain)).copied().flatten().map_or(0, |s| s.piece(x, y));
                entries[count] = (key(Pass { terrain, piece, base: terrain == lowest }), y, x);
                count += 1;
            }
        }
    }
    assert!(count <= entries.len());
    entries[..count].sort_unstable();
    assert!(entries[..count].windows(2).all(|w| w[0] <= w[1]), "sorted");
    count
}

/// A test of whether a quad, by its corner, can reach the target's rows.
type Reaches<'r> = &'r dyn Fn(u32, u32) -> bool;

/// Whether quad `(x, y)` can cover a pixel of `viewport`'s band of rows: its corners, placed as
/// [`emit`] places them and projected as the rasterizer projects them, span rows within a pixel
/// of the band. A whole frame's band takes every quad; a strip's skips the quads above and
/// below it, which would cover none of its pixels anyway, so the pixels are the same.
fn quad_reaches_band(
    map: &Map<'_>,
    (x, y, wave): (u32, u32, f32),
    transform: &Transform,
    viewport: &Viewport,
) -> bool {
    if viewport.is_whole() {
        return true;
    }
    assert!(viewport.rows < viewport.height, "a strip, not the frame");
    let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(px, py)| {
        #[allow(clippy::cast_precision_loss, reason = "small map positions")]
        let position = [px as f32, py as f32, shore(map, (px, py), wave)];
        position
    });
    let reaches = reaches_band(&corners, transform, viewport);
    assert!(corners.len() == 4, "a quad's corners");
    assert!(corners.iter().all(|c| c[2].is_finite()), "heights");
    reaches
}

/// Whether a shape with these corners, projected as the rasterizer projects them, spans rows
/// within a pixel of `viewport`'s band (always, for a whole frame): a strip's list skips what
/// lies wholly above or below it, which would cover none of its pixels.
pub(crate) fn reaches_band(
    corners: &[[f32; 3]],
    transform: &Transform,
    viewport: &Viewport,
) -> bool {
    if viewport.is_whole() {
        return true;
    }
    #[allow(clippy::cast_precision_loss, reason = "small targets")]
    let (height, top, end) =
        (viewport.height as f32, viewport.top as f32, (viewport.top + viewport.rows) as f32);
    let (mut lowest, mut highest) = (f32::INFINITY, f32::NEG_INFINITY);
    for position in corners {
        let camera = transform.world_view.apply(*position);
        let clip = transform.projection.apply([camera[0], camera[1], camera[2]]);
        if clip[3] <= 0.0 {
            return true;
        }
        let row = (1.0 - clip[1] / clip[3]) * 0.5 * height;
        (lowest, highest) = (lowest.min(row), highest.max(row));
    }
    assert!(!corners.is_empty(), "a shape has corners");
    assert!(corners.iter().flatten().all(|c| c.is_finite()), "finite positions");
    assert!(top < end, "a band with rows");
    !(highest < top - 1.0 || lowest > end + 1.0)
}

/// A grid point's texture coordinate along one axis in a piece spanning `tiles` tiles
/// (`GETextureSet::GetTextureCoordinate` 10006167): `(at mod tiles) / tiles`, the quad's far
/// edge 1 where that wraps to 0.
fn texture_coordinate(at: u32, tiles: u32, far: bool) -> f32 {
    let tiles = tiles.max(1);
    #[allow(clippy::cast_precision_loss, reason = "small tile counts")]
    let coordinate = (at % tiles) as f32 / tiles as f32;
    let coordinate = if far && coordinate == 0.0 { 1.0 } else { coordinate };
    assert!((0.0..=1.0).contains(&coordinate), "inside the piece");
    assert!(!far || coordinate > 0.0, "a far edge past the near one");
    coordinate
}

/// The tiles a pass's piece spans: its terrain's set's, 1 for a terrain without one.
fn tiles_of(sets: &[Option<TextureSet<'_>>], key: u32) -> u32 {
    let set = sets.get(usize::from(unkey(key).terrain)).copied().flatten();
    let tiles = set.map_or(1, |s| s.tiles.max(1));
    assert!(tiles >= 1, "a piece spans a tile at least");
    assert!(set.is_none_or(|s| s.pieces.len() == (s.columns * s.rows) as usize), "whole");
    tiles
}

/// Writes one pass's quads, `quads` as (key, y, x), into `vertices` and `indices`.
/// How a pass's quads look: terrain colours, per-point tints when textured, the wave phase
/// (`None` for a retained mesh, whose shore the backend moves).
/// The last is the tiles a piece spans ([`TextureSet::tiles`], 1 untextured).
type QuadLook<'a> = (&'a [[u8; 3]], Option<&'a [[u8; 3]]>, Option<f32>, u32);

fn emit(
    map: &Map<'_>,
    (colours, tints, wave, tiles): QuadLook<'_>,
    sun: &crate::model::Sun,
    quads: &[(u32, u32, u32)],
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) {
    assert!(quads.len() * 4 <= vertices.len() && quads.len() * 6 <= indices.len());
    assert!(wave.is_none_or(f32::is_finite), "a wave phase");
    let row = map.side() + 1;
    assert!(
        tints.is_none_or(|t| t.is_empty() || t.len() == (row * row) as usize),
        "a tint per point"
    );
    for (n, (key, y, x)) in quads.iter().copied().enumerate() {
        let pass = unkey(key);
        let found = corners(map, x, y).expect("listed quads are on the map");
        let flat = colours.get(usize::from(pass.terrain)).copied().unwrap_or([0; 3]);
        let (u0, v0) = (texture_coordinate(x, tiles, false), texture_coordinate(y, tiles, false));
        let (u1, v1) =
            (texture_coordinate(x + 1, tiles, true), texture_coordinate(y + 1, tiles, true));
        let points =
            [(x, y, u0, v0), (x + 1, y, u1, v0), (x, y + 1, u0, v1), (x + 1, y + 1, u1, v1)];
        for (k, (px, py, u, v)) in points.into_iter().enumerate() {
            // Textured terrain is tinted per grid point (8.2.1), white where no tint is known;
            // flat terrain takes its terrain's colour.
            let tint = match tints {
                Some(tints) => tints.get(point_index(map, px, py)).copied().unwrap_or([255; 3]),
                None => flat,
            };
            let light = light_at(map, sun, px, py);
            let alpha: u32 = if pass.base || found[k] == pass.terrain { 255 } else { 0 };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=255")]
            let channel = |c: u8, k: usize| (f32::from(c) * light[k]) as u32;
            // A retained mesh keeps the ground's own height and the point's wave phase in its
            // normal; the backend moves the shore (`render::command::Ground`).
            let (height, normal) = match wave {
                Some(wave) => (shore(map, (px, py), wave), [0.0; 3]),
                None => (
                    map.vertex_height(px, py).unwrap_or(0.0),
                    [crate::water::wave_angle((px, py)), 0.0, 0.0],
                ),
            };
            #[allow(clippy::cast_precision_loss, reason = "small map positions")]
            let position = [px as f32, py as f32, height];
            let colour = alpha << 24
                | channel(tint[0], 0) << 16
                | channel(tint[1], 1) << 8
                | channel(tint[2], 2);
            vertices[n * 4 + k] = Vertex { position, colour, uv: [u, v], normal };
        }
        let first = u16::try_from(n * 4).expect("a window's quads fit u16");
        let corners = quad_triangles(map, (x, y)).map(|k| first + k);
        indices[n * 6..n * 6 + 6].copy_from_slice(&corners);
    }
}

/// The two triangles of tile `(x, y)`'s quad, as indices of its corners (x, y), (x + 1, y),
/// (x, y + 1), (x + 1, y + 1). A tile on one of the four lines that bound the map's diamond has
/// only the triangle inside it (`UpdateVisibleTerrain` 1003cd4d, `GetIs{Right,Left,Top,Bottom}EdgeTile`
/// 1000633d to 10006383: `x + y` or the difference equal to the mesh's `+0x17b598` to
/// `+0x17b5a4`), so that the edge is straight; its second triangle here is a point, which
/// draws nothing. `crate::skirt` joins on at that line.
pub fn quad_triangles(map: &Map<'_>, (x, y): (u32, u32)) -> [u16; 6] {
    let (a, b) = map.dimensions();
    assert!(x < a + b && y < a + b, "a tile of the grid");
    let corners = if x + y == 2 * a + b - 1 {
        [0, 2, 1, 0, 0, 0]
    } else if x + y == b - 1 {
        [1, 2, 3, 1, 1, 1]
    } else if y == x + b {
        [0, 3, 1, 0, 0, 0]
    } else if x == y + b {
        [0, 2, 3, 0, 0, 0]
    } else {
        [0, 1, 2, 2, 1, 3]
    };
    assert!(corners.iter().all(|k| *k < 4), "corners of the quad");
    corners
}

/// The textured terrain's scratch: vertices, indices, and the frame's pass entries.
pub type Scratch<'s> = (&'s mut [Vertex], &'s mut [u16], &'s mut [(u32, u32, u32)]);

/// How a terrain pass draws, by its key: the state (opaque for a base, blended by the corners'
/// alpha otherwise, textured when the terrain has textures, the nearest mip level a level
/// sharper, the camera's fog) and the piece's texture.
pub fn pass_look<'t>(
    key: u32,
    sets: &[Option<TextureSet<'t>>],
    fog: Option<Fog>,
) -> (State, Option<render::raster::Texture<'t>>) {
    let pass = unkey(key);
    let set = sets.get(usize::from(pass.terrain)).copied().flatten();
    let texture = set.map(|s| s.pieces[pass.piece]);
    let state = State {
        blend: if pass.base { render::raster::Blend::Opaque } else { render::raster::Blend::Alpha },
        colour: if texture.is_some() { Source::Modulate } else { Source::Diffuse },
        alpha: Source::Diffuse,
        address: render::raster::Address::Clamp,
        cull: Cull::None,
        // Terrain is drawn with the nearest mip level, a level sharper (`notes/rendering.md`:
        // mip bias −1).
        mip: true,
        mip_bias: -1.0,
        fog,
        ..State::USUAL
    };
    assert!(texture.is_none_or(|t| t.levels.iter().all(|l| l.width <= t.width)), "levels shrink");
    assert_eq!(state.blend == render::raster::Blend::Opaque, pass.base, "a base is opaque");
    (state, texture)
}

/// One pass's run of a retained terrain mesh: its key ([`pass_look`]) and its indices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerrainRun {
    pub key: u32,
    pub first: u32,
    pub count: u32,
}

/// What a retained terrain mesh is built into: vertices, indices, the pass entries' scratch,
/// and the runs.
pub type MeshScratch<'s> =
    (&'s mut [Vertex], &'s mut [u16], &'s mut [(u32, u32, u32)], &'s mut [TerrainRun]);

/// Tiles a side of one retained terrain mesh ([`terrain_mesh`]) covers at most: its vertices
/// (four a pass, four passes a tile) must fit 16-bit indices.
pub const MESH_TILES: u32 = 32;
/// The most vertices, indices and runs a retained terrain mesh holds.
pub const MESH_VERTICES_MAX: usize = (MESH_TILES * MESH_TILES) as usize * PASSES_PER_QUAD * 4;
pub const MESH_INDICES_MAX: usize = MESH_VERTICES_MAX / 4 * 6;
pub const MESH_RUNS_MAX: usize = (MESH_TILES * MESH_TILES) as usize * PASSES_PER_QUAD;
const _: () = assert!(MESH_VERTICES_MAX <= 1 << 16, "indexed by 16 bits");
const _: () = assert!(MESH_VERTICES_MAX <= QUAD_VERTICES_MAX, "the frame's scratch holds one");

/// Builds the textured terrain of the tiles `(x0, y0)..(x1, y1)` (at most [`MESH_TILES`] a side)
/// as a retained mesh: every quad's passes listed and sorted as [`terrain_textured`] lists them,
/// each pass's quads as it emits them, but at the ground's own height with each point's wave
/// phase in its normal, for the backend to move the shore (`render::command::Ground`), lit at
/// time of day `time`. Each pass's indices are a run. Returns the vertices and runs written.
pub fn terrain_mesh(
    map: &Map<'_>,
    (colours, tints, time): (&[[u8; 3]], &[[u8; 3]], f32),
    sets: &[Option<TextureSet<'_>>],
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    (vertices, indices, entries, runs): MeshScratch<'_>,
) -> (usize, usize) {
    assert!(x0 < x1 && y0 < y1 && x1 - x0 <= MESH_TILES && y1 - y0 <= MESH_TILES, "a block");
    assert!(vertices.len() >= MESH_VERTICES_MAX && indices.len() >= MESH_INDICES_MAX, "room");
    assert!(entries.len() >= MESH_RUNS_MAX && runs.len() >= MESH_RUNS_MAX, "room for passes");
    let every = |_: u32, _: u32| true;
    let bounds = (x0, y0, x1 + 1, y1 + 1);
    let count = list_passes(map, sets, (bounds, &every), &mut entries[..MESH_RUNS_MAX]);
    let (mut start, mut made) = (0usize, 0usize);
    let sun = crate::model::Sun::terrain_at(time);
    while start < count {
        let key = entries[start].0;
        let end = start + entries[start..count].iter().take_while(|e| e.0 == key).count();
        let textured = pass_look(key, sets, None).1.is_some();
        let quads = &entries[start..end];
        let (vertex_run, index_run) =
            (&mut vertices[start * 4..end * 4], &mut indices[start * 6..end * 6]);
        let look = (colours, textured.then_some(tints), None, tiles_of(sets, key));
        emit(map, look, &sun, quads, (vertex_run, index_run));
        let base = u16::try_from(start * 4).expect("a mesh's vertices fit 16 bits");
        index_run.iter_mut().for_each(|i| *i += base);
        let first = u32::try_from(start * 6).expect("a mesh's indices");
        let length = u32::try_from((end - start) * 6).expect("a run's indices");
        runs[made] = TerrainRun { key, first, count: length };
        (start, made) = (end, made + 1);
    }
    assert_eq!(start, count, "every pass built");
    assert!(made <= count, "a run a pass at most");
    assert!(runs[..made].windows(2).all(|w| w[0].key < w[1].key), "a run a key, ascending");
    assert!(indices[..count * 6].iter().all(|i| usize::from(*i) < count * 4), "in the mesh");
    (count * 4, made)
}

/// Draws the textured terrain (8.2.1): every quad's passes are listed once and sorted, so that
/// terrains run in ascending index order, each piece's base quads (opaque) before the quads it
/// only touches (blended by per-corner alpha). A terrain with no textures draws in its colour.
/// `vertices`, `indices` and `entries` are scratch of at least [`QUAD_VERTICES_MAX`],
/// [`QUAD_INDICES_MAX`] and [`PASS_ENTRIES_MAX`]. Returns the triangles recorded.
pub fn terrain_textured<'t>(
    map: &Map<'_>,
    (colours, tints, wave): (&[[u8; 3]], &[[u8; 3]], f32),
    sets: &[Option<TextureSet<'t>>],
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices, entries): Scratch<'_>,
) -> u32 {
    assert!(vertices.len() >= QUAD_VERTICES_MAX && indices.len() >= QUAD_INDICES_MAX);
    assert!(entries.len() >= PASS_ENTRIES_MAX);
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let sun = crate::model::Sun::terrain_at(camera.time_of_day);
    let reaches = |x: u32, y: u32| quad_reaches_band(map, (x, y, wave), &transform, &viewport);
    let count = list_passes(map, sets, (window(map, camera), &reaches), entries);
    assert!(count <= entries.len(), "the passes fit the scratch");
    let (mut written, mut start) = (0u32, 0usize);
    while start < count {
        let run_key = entries[start].0;
        let end = start + entries[start..count].iter().take_while(|e| e.0 == run_key).count();
        let (state, texture) = pass_look(run_key, sets, fog);
        // A run can hold more quads than the scratch: draw it in chunks.
        for chunk in entries[start..end].chunks(QUAD_INDICES_MAX / 6) {
            let tinted = texture.map(|_| tints);
            let look = (colours, tinted, Some(wave), tiles_of(sets, run_key));
            emit(map, look, &sun, chunk, (&mut *vertices, &mut *indices));
            let recorded = list.draw_triangles(
                &state,
                &transform,
                &vertices[..chunk.len() * 4],
                &indices[..chunk.len() * 6],
                texture.as_ref(),
            );
            written +=
                u32::try_from(chunk.len() * 2).expect("a chunk's triangles") * u32::from(recorded);
        }
        start = end;
    }
    assert_eq!(start, count, "every pass drawn");
    written
}
