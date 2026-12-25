//! The cinematic camera: zoom mode 3 and the camera keys a scenario's camera effects build
//! (`notes/rendering.md` 9.7, `notes/triggers.md` "The cinematic camera").
//!
//! A camera effect (player kind 1, `FUN_005b007c`) builds camera keys: a point the camera
//! stands on (a unit's focus point, or an area's centre), an orientation (looking at another
//! unit, along a camera object's facing, or level at the zoom's pitch), and an offset along the
//! view. The camera glides from where it is to each key (`SetTargetKey_0051e79c`,
//! `UpdateFrame_0051ee75`): the point and the offset lerped, the orientation slerped, at a
//! pace set by the key's seconds and the distance to go. This module holds those rules; the
//! app finds the units and the ground.

use crate::scene::{Camera, FIELD_OF_VIEW_DEGREES, Lens, Reach};
use rts_engine::scalar::{atan2, cos, sin, sqrt};

/// Zoom mode 3's offset at the farthest zoom (`0082c708`); the nearest is 0 (`0082c6e8`): the
/// camera stands on the point it keys, and backs off along its view as the zoom grows.
pub const OFFSET_FAR: f32 = -42.0;
/// How much of the offset raises a unit's focus point in mode 3 (`0082c734`): backing off 42
/// raises the camera 4.2.
pub const RAISE_PER_OFFSET: f32 = -0.1;
/// Mode 3's pitch at zoom 1 (`0091327c`, −35°); at zoom 0 it is level (`00913280`).
pub const PITCH_FAR_DEGREES: f32 = -35.0;
/// How high above the ground a unit's focus point stands when the unit has no model
/// (`CameraFocusPointOfUnit_0051d890`: `008254e8`); a modelled unit's is a point of its model.
pub const FOCUS_HEIGHT: f32 = 0.3;
/// The least height of the camera above the ground in mode 3 (`0082c6d0`), at the eye and at a
/// point just past the front plane (`FUN_0051cc45`).
pub const CLEARANCE: f32 = 0.1;
/// The distance a key's rate covers in a second (`0082c6c8`, `0082c6cc`): a key of `s`
/// seconds moves the camera `15 / s` units a second.
pub const DISTANCE_PER_RATE: f32 = 15.0;
/// The fastest a key moves, as a share of its glide per second per rate (`0082c6c4`): a key of
/// `s` seconds takes at least `s / 2.5`.
pub const PACE_PER_RATE_MAX: f32 = 2.5;
/// Below this a key's point or offset is reached at once (`00827ac4`).
pub const SNAP: f32 = 0.001;
/// How far ahead of the eye the ground is also cleared (`FUN_0051cc45`: the front plane, 0.1,
/// plus 1).
pub const AHEAD: f32 = 1.1;
/// The lowest a free eye stands (`DAT_0082c6d4`, 0.4: also the height the camera's point is
/// kept above the ground in play, [`crate::scene::LOOK_HEIGHT`]).
pub const FREE_FLOOR: f32 = 0.4;
const _: () = assert!(OFFSET_FAR == Reach::CINEMATIC.offset_far, "one offset");
const _: () = assert!(OFFSET_FAR < 0.0 && RAISE_PER_OFFSET < 0.0 && PITCH_FAR_DEGREES < 0.0);
const _: () = assert!(DISTANCE_PER_RATE > 0.0 && PACE_PER_RATE_MAX > 0.0 && SNAP > 0.0);

/// The zoom an effect's `+0x118` asks for: none when it is 0, else `(value − 1) × 0.02 − 1`
/// (`FUN_005b007c`; `0083079c` is 0.02), so 51 is 0, 41 is −0.2 and 54 is 0.06.
pub fn effect_zoom(value: u32) -> Option<f32> {
    if value == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss, reason = "a word the editor keeps small")]
    let zoom = (value.min(1 << 20) - 1) as f32 * 0.02 - 1.0;
    assert!(zoom >= -1.0, "a zoom from −1 up");
    assert!(zoom.is_finite(), "a number");
    assert!(value != 51 || zoom.abs() < 1.0e-5, "51 is zoom 0");
    Some(zoom)
}

/// Mode 3's pitch at zoom `zoom`, in radians (`CameraPitchForZoom` 0051da2d): from level at 0
/// toward −35° at 1 as `1 − √(1 − |zoom|)`, and for a negative zoom the same angle upward.
pub fn pitch(zoom: f32) -> f32 {
    assert!(zoom.is_finite(), "a zoom");
    let along = 1.0 - sqrt((1.0 - zoom.abs()).max(0.0));
    let degrees = PITCH_FAR_DEGREES * along;
    let signed = if zoom < 0.0 { -degrees } else { degrees };
    let radians = signed * (core::f32::consts::PI / 180.0);
    assert!(radians.abs() <= -PITCH_FAR_DEGREES.to_radians() + 1.0e-5, "within ±35°");
    assert!(zoom < 0.0 || radians <= 0.0, "a positive zoom looks down");
    assert!(zoom > 0.0 || radians >= 0.0, "a negative zoom looks up");
    radians
}

/// Mode 3's offset along the view at zoom `zoom`: `0 + (−42 − 0) × zoom`, a negative zoom
/// counting as 0 (`BuildZoomKey_0051ddd7`).
pub fn offset(zoom: f32) -> f32 {
    assert!(zoom.is_finite(), "a zoom");
    let offset = OFFSET_FAR * zoom.clamp(0.0, 1.0);
    assert!(offset <= 0.0, "behind the point keyed, or on it");
    assert!(offset >= OFFSET_FAR, "no farther than the farthest");
    assert!(zoom > 0.0 || offset == 0.0, "no positive zoom, no offset");
    offset
}

/// Where and how the cinematic camera stands: the point it keys (`focus`), its yaw and pitch
/// (the port's conventions, `Camera`), and its offset along the view (negative behind).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub focus: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub offset: f32,
}

impl Pose {
    /// The pose of a camera as it stands: its target and angles, its distance as the offset.
    pub fn of(camera: &Camera) -> Pose {
        let (x, y, z) = camera.target;
        let (yaw, pitch, offset) = (camera.yaw, camera.pitch, -camera.distance);
        let pose = Pose { focus: [x, y, z], yaw, pitch, offset };
        assert!(pose.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(pose.offset.is_finite() && pose.yaw.is_finite(), "angles and offset");
        assert_eq!(pose.offset, -camera.distance, "the distance behind is the offset");
        pose
    }

    /// The pose at `focus` looking toward `at` (`BuildZoomKey_0051ddd7`: yaw `atan2(−dx, dy)`,
    /// pitch `acos(−dz) − π/2` of the unit direction), with `offset`.
    pub fn aimed(focus: [f32; 3], at: [f32; 3], offset: f32) -> Pose {
        assert!(focus.iter().chain(&at).all(|v| v.is_finite()), "points on numbers");
        let (dx, dy, dz) = (at[0] - focus[0], at[1] - focus[1], at[2] - focus[2]);
        let across = sqrt(dx * dx + dy * dy);
        let pose = Pose { focus, yaw: atan2(-dx, dy), pitch: atan2(dz, across), offset };
        assert!(pose.pitch.abs() <= core::f32::consts::FRAC_PI_2 + 1.0e-5, "up to straight");
        assert!(dz >= 0.0 || pose.pitch <= 0.0, "a point below is looked down at");
        assert!(pose.yaw.abs() <= core::f32::consts::PI + 1.0e-5, "a yaw within a turn");
        pose
    }

    /// The perspective camera this pose is, at zoom level `zoom` for the person's steering.
    pub fn camera(&self, zoom: f32) -> Camera {
        assert!(self.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(self.yaw.is_finite() && self.pitch.is_finite(), "angles on numbers");
        let half = FIELD_OF_VIEW_DEGREES * 0.5 * (core::f32::consts::PI / 180.0);
        let camera = Camera {
            target: (self.focus[0], self.focus[1], self.focus[2]),
            yaw: self.yaw,
            pitch: self.pitch,
            distance: -self.offset,
            half_width: Reach::CINEMATIC.rear * sin(half) / cos(half),
            lens: Lens::Perspective { zoom: zoom.clamp(0.0, 1.0) },
            reach: Reach::CINEMATIC,
            wide: false,
            zoom_mode: crate::scene::ZoomMode::Normal,
            time_of_day: crate::scene::TIME_OF_DAY_START,
            lift: 0.0,
            band: crate::scene::WHOLE,
            fog_depth: crate::scene::FOG_DEPTH,
        };
        assert!(camera.half_width > 0.0, "a view of some width");
        assert_eq!(camera.distance, -self.offset, "the offset stands it back");
        camera
    }

    /// The camera's forward direction, a unit vector: toward +y at yaw 0, turned toward −x by
    /// the yaw, raised by the pitch.
    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy, sp, cp) = (sin(self.yaw), cos(self.yaw), sin(self.pitch), cos(self.pitch));
        let forward = [-sy * cp, cy * cp, sp];
        let length = forward.iter().map(|v| v * v).sum::<f32>();
        assert!((length - 1.0).abs() < 1.0e-3, "a unit vector");
        assert!(forward[2] * self.pitch >= 0.0, "up with a raised pitch");
        assert!(forward.iter().all(|v| v.abs() <= 1.0 + 1.0e-5), "a unit vector's parts");
        forward
    }

    /// Where the eye is: the focus, moved by the offset along the view.
    pub fn eye(&self) -> [f32; 3] {
        let forward = self.forward();
        let eye = core::array::from_fn(|i| self.focus[i] + forward[i] * self.offset);
        assert!(eye.iter().all(|v: &f32| v.is_finite()), "a point on numbers");
        assert!(self.offset != 0.0 || eye == self.focus, "no offset, the eye on the focus");
        let rising = self.offset > 0.0 || self.pitch < 0.0;
        assert!(rising || eye[2] <= self.focus[2] + 1.0e-4, "backed off a level view, no higher");
        eye
    }

    /// The pose raised as `KeepAboveGround_0051cc45` raises the eye (the camera's transformation
    /// before it is stood back, tested at 51cc45 to 51ce2b): `ground` gives the ground's height
    /// at a point, `None` off the map (a tile past its row's span or the rows). In order:
    /// 1. the eye's height is raised to the ground under it plus [`CLEARANCE`] (0.1 in mode 3,
    ///    `0082c6d0`), or off the map to the clearance itself;
    /// 2. the point [`AHEAD`] along the view (the viewport's front distance plus 1, taken as the
    ///    nearest it can be) on the map, when its ground is higher than the eye is now, raises
    ///    the eye to that ground plus the clearance;
    /// 3. with `free` (no unit followed or looked at, not in the editor, not locked by a path),
    ///    the eye is at least [`FREE_FLOOR`] (0.4, `0082c6d4`) high.
    pub fn cleared(self, ground: impl Fn(f32, f32) -> Option<f32>, free: bool) -> Pose {
        self.cleared_by(ground, free, CLEARANCE)
    }

    /// [`Pose::cleared`] with the clearance of the camera's zoom mode: [`CLEARANCE`] in mode 3,
    /// [`FREE_FLOOR`] (`0082c6d4`, 0.4) in any other, which is normal play's.
    pub fn cleared_by(
        self,
        ground: impl Fn(f32, f32) -> Option<f32>,
        free: bool,
        clearance: f32,
    ) -> Pose {
        assert!(clearance == CLEARANCE || clearance == FREE_FLOOR, "a mode's clearance");
        let eye = self.eye();
        let forward = self.forward();
        let mut height = eye[2];
        match ground(eye[0], eye[1]) {
            Some(under) if height < under + clearance => height = under + clearance,
            None if height < clearance => height = clearance,
            _ => {}
        }
        let ahead = [eye[0] + forward[0] * AHEAD, eye[1] + forward[1] * AHEAD];
        if let Some(there) = ground(ahead[0], ahead[1]) {
            if height < there {
                height = there + clearance;
            }
        }
        if free && height < FREE_FLOOR {
            height = FREE_FLOOR;
        }
        let lift = height - eye[2];
        let mut cleared = self;
        cleared.focus[2] += lift;
        assert!(lift >= 0.0 && lift.is_finite(), "raised, never lowered");
        assert!(cleared.yaw == self.yaw && cleared.pitch == self.pitch, "only raised, not turned");
        assert!(!free || cleared.eye()[2] >= FREE_FLOOR - 1.0e-3, "a free eye is off the floor");
        cleared
    }
}

/// Where a modelled unit stands in three dimensions and which way it looks, from its
/// transformation (`unit + 0x30` → `+0x130`): what `CameraFocusPointOfUnit_0051d890` and
/// `UnitViewOrientation_0051d95f` read for a unit with a graphic. A camera object (class 359)
/// keeps the height and tilt the scenario's author gave it, which its saved transformation holds
/// and the simulation does not, so the cinematic camera reads it from the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The transformation's translation: the point the camera stands on.
    pub point: [f32; 3],
    /// The yaw and pitch of its forward axis (+y), in the port's conventions (`Pose`).
    pub yaw: f32,
    pub pitch: f32,
    /// The rows of its turn (the upper left 3 × 3), which carry a point of the unit's model.
    pub turn: [[f32; 3]; 3],
}

impl Placement {
    /// The placement a saved transformation gives (column vectors stored row by row, as
    /// `scenario::players::Unit::transform`): its translation, and its second column as the
    /// direction looked along. `None` when the numbers are not a place and a direction.
    pub fn of_transform(transform: &[f32; 16]) -> Option<Placement> {
        let point = [transform[3], transform[7], transform[11]];
        let forward = [transform[1], transform[5], transform[9]];
        let length = sqrt(forward.iter().map(|v| v * v).sum::<f32>());
        let numbers = point.iter().chain(&forward).all(|v| v.is_finite());
        if !numbers || length < 1.0e-3 || point[0] < 0.0 || point[1] < 0.0 {
            return None;
        }
        let across = sqrt(forward[0] * forward[0] + forward[1] * forward[1]);
        let yaw = atan2(-forward[0], forward[1]);
        let turn = core::array::from_fn(|r| core::array::from_fn(|c| transform[r * 4 + c]));
        if turn.iter().flatten().any(|v: &f32| !v.is_finite()) {
            return None;
        }
        let placement = Placement { point, yaw, pitch: atan2(forward[2], across), turn };
        assert!(across <= length + 1.0e-5, "the level part of a direction is no longer than it");
        assert!(forward[2] * placement.pitch >= 0.0, "tilted up only when looking up");
        assert!(placement.pitch.abs() <= core::f32::consts::FRAC_PI_2 + 1.0e-5, "up to straight");
        assert!(placement.yaw.abs() <= core::f32::consts::PI + 1.0e-5, "a yaw within a turn");
        assert!(placement.point.iter().all(|v| v.is_finite()), "a point on numbers");
        Some(placement)
    }

    /// The world point of `within`, a point of the unit's model, carried through the
    /// transformation (`CameraFocusPointOfUnit_0051d890`).
    pub fn carried(&self, within: [f32; 3]) -> [f32; 3] {
        assert!(within.iter().all(|v| v.is_finite()), "a point on numbers");
        let point = core::array::from_fn(|r| {
            self.point[r] + (0..3).map(|c| self.turn[r][c] * within[c]).sum::<f32>()
        });
        assert!(within != [0.0; 3] || point == self.point, "the origin stands on the placement");
        point
    }

    /// The pose looking along this placement from its point, turned down further by mode 3's
    /// pitch at the zoom, `pitch` (`UnitViewOrientation_0051d95f` composes the unit's
    /// orientation with `SetOrientationYPR(0, pitch, 0)`; with no roll, the pitches add).
    pub fn pose(&self, pitch: f32, offset: f32) -> Pose {
        assert!(pitch.is_finite() && offset.is_finite(), "angles and an offset on numbers");
        let limit = core::f32::consts::FRAC_PI_2 - 1.0e-3;
        let pose = Pose {
            focus: self.point,
            yaw: self.yaw,
            pitch: (self.pitch + pitch).clamp(-limit, limit),
            offset,
        };
        assert!(pose.pitch.abs() < core::f32::consts::FRAC_PI_2, "short of straight");
        assert_eq!(pose.focus, self.point, "standing on the placement");
        assert!(pose.yaw == self.yaw && pose.offset == offset, "turned as placed, backed off");
        pose
    }
}

/// A camera key: a pose and the seconds its glide is paced by, 0 a cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub pose: Pose,
    pub seconds: f32,
}

/// The camera moving between keys: from where it stood to the key, `t` of the way there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glide {
    from: Pose,
    to: Pose,
    t: f32,
    /// The share of the glide covered a second.
    pace: f32,
    cut: bool,
}

impl Glide {
    /// A camera standing at `pose`.
    pub fn still(pose: Pose) -> Glide {
        let glide = Glide { from: pose, to: pose, t: 1.0, pace: 0.0, cut: false };
        assert!(glide.arrived(), "standing where it is");
        assert_eq!(glide.pose(), pose, "at its pose");
        assert!(!glide.cutting(), "no cut waits");
        glide
    }

    /// The key the camera is going to (the target fields `+0x6c..+0x80` a new key starts from).
    pub fn target(&self) -> Pose {
        assert!(self.to.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(self.to.offset.is_finite(), "an offset");
        assert!((0.0..=1.0).contains(&self.t), "a share of the way");
        self.to
    }

    /// Whether a cut waits for the next [`Glide::advance`] (`+0xfc`).
    pub fn cutting(&self) -> bool {
        assert!(!self.cut || self.t == 0.0, "a cut waits at the start");
        assert!(self.pace >= 0.0, "never backward");
        self.cut
    }

    /// Whether the camera has reached its key.
    pub fn arrived(&self) -> bool {
        assert!((0.0..=1.0).contains(&self.t), "a share of the way");
        assert!(self.pace >= 0.0, "never backward");
        self.t >= 1.0
    }

    /// Where the camera stands now: the focus and the offset lerped, the orientation slerped
    /// (`InterpolateCamera_0051d2f2`) **[simplified: the slerped orientation's roll is dropped,
    /// the port's camera having none]**.
    pub fn pose(&self) -> Pose {
        let t = self.t;
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let turned = Quaternion::of(self.from).slerp(Quaternion::of(self.to), t);
        let (yaw, pitch) = turned.yaw_pitch();
        let focus = core::array::from_fn(|i| lerp(self.from.focus[i], self.to.focus[i]));
        let pose = Pose { focus, yaw, pitch, offset: lerp(self.from.offset, self.to.offset) };
        let pose = if t >= 1.0 { self.to } else { pose };
        assert!(pose.focus.iter().all(|v| v.is_finite()), "a point on numbers");
        assert!(t < 1.0 || pose == self.to, "at the key once there");
        pose
    }

    /// Makes `key` the camera's target from where it stands now (`SetTargetKey_0051e79c`): a
    /// key of 0 seconds is a cut; otherwise its pace is the least of `15 / seconds` over the
    /// offset's change and over the point's, and `2.5 / seconds`, a change under
    /// [`SNAP`] taken at once.
    pub fn toward(&mut self, key: Key) {
        assert!(key.seconds >= 0.0 && key.seconds.is_finite(), "seconds of a key");
        let mut from = self.pose();
        let rate = if key.seconds > 0.0 { 1.0 / key.seconds } else { 0.0 };
        let offset_change = (from.offset - key.pose.offset).abs();
        let point_change = distance(from.focus, key.pose.focus);
        let mut pace = 0.0;
        if offset_change > SNAP {
            pace = DISTANCE_PER_RATE * rate / offset_change;
        } else {
            from.offset = key.pose.offset;
        }
        if point_change > SNAP {
            let by_point = DISTANCE_PER_RATE * rate / point_change;
            if (by_point > 0.0 && by_point < pace) || pace == 0.0 {
                pace = by_point;
            }
        } else {
            from.focus = key.pose.focus;
        }
        if pace == 0.0 || pace > PACE_PER_RATE_MAX * rate {
            pace = PACE_PER_RATE_MAX * rate;
        }
        *self = Glide { from, to: key.pose, t: 0.0, pace, cut: key.seconds == 0.0 };
        assert!(self.pace >= 0.0 && self.pace.is_finite(), "a pace forward");
        assert!(self.cut || self.pace > 0.0, "a key of some seconds moves");
        assert!(self.pace <= PACE_PER_RATE_MAX * rate + 1.0e-6, "no faster than the most");
        assert_eq!(self.t, 0.0, "a new key starts at its beginning");
    }

    /// Moves the camera on by `seconds` of time: a cut arrives at once.
    pub fn advance(&mut self, seconds: f32) {
        assert!(seconds >= 0.0 && seconds.is_finite(), "time runs forward");
        self.t = if self.cut { 1.0 } else { (self.t + seconds * self.pace).min(1.0) };
        self.cut = false;
        assert!((0.0..=1.0).contains(&self.t), "a share of the way");
        assert!(!self.cut, "a cut is taken once");
        assert!(self.t > 0.0 || seconds == 0.0 || self.pace == 0.0, "time moves it");
    }
}

/// The distance between two points.
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let squared: f32 = (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum();
    let length = sqrt(squared);
    assert!(length >= 0.0 && length.is_finite(), "a length");
    assert!(squared != 0.0 || length == 0.0, "no length between a point and itself");
    length
}

/// An orientation as a unit quaternion `(w, x, y, z)`, for the slerp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Quaternion([f32; 4]);

impl Quaternion {
    /// The yaw about the up axis after the pitch about the side axis, as `Pose` turns.
    fn of(pose: Pose) -> Quaternion {
        let (sz, cz) = (sin(pose.yaw * 0.5), cos(pose.yaw * 0.5));
        let (sx, cx) = (sin(pose.pitch * 0.5), cos(pose.pitch * 0.5));
        let q = Quaternion([cz * cx, cz * sx, sz * sx, sz * cx]);
        assert!((q.dot(q) - 1.0).abs() < 1.0e-3, "a unit quaternion");
        assert!(q.0.iter().all(|v| v.is_finite()), "on numbers");
        assert!(pose.pitch != 0.0 || (q.0[1] == 0.0 && q.0[2] == 0.0), "level: a turn about up");
        q
    }

    fn dot(self, other: Quaternion) -> f32 {
        let dot = (0..4).map(|i| self.0[i] * other.0[i]).sum::<f32>();
        assert!(dot.is_finite(), "a number");
        assert!(dot.abs() <= 1.0 + 1.0e-2, "units' dot within one");
        assert!(other.0.iter().all(|v| v.is_finite()), "the other on numbers");
        dot
    }

    /// The shorter arc from `self` to `other`, `t` of the way.
    fn slerp(self, other: Quaternion, t: f32) -> Quaternion {
        assert!((0.0..=1.0).contains(&t), "a share of the way");
        assert!(self.0.iter().all(|v| v.is_finite()), "from numbers");
        let mut dot = self.dot(other);
        let mut other = other;
        if dot < 0.0 {
            other = Quaternion(other.0.map(|v| -v));
            dot = -dot;
        }
        let (a, b) = if dot > 0.9995 {
            (1.0 - t, t)
        } else {
            let angle = atan2(sqrt((1.0 - dot * dot).max(0.0)), dot);
            let s = sin(angle);
            (sin((1.0 - t) * angle) / s, sin(t * angle) / s)
        };
        let mixed: [f32; 4] = core::array::from_fn(|i| self.0[i] * a + other.0[i] * b);
        let length = sqrt(mixed.iter().map(|v| v * v).sum::<f32>()).max(1.0e-6);
        let q = Quaternion(mixed.map(|v| v / length));
        assert!((q.dot(q) - 1.0).abs() < 1.0e-3, "a unit quaternion");
        q
    }

    /// The yaw and pitch of the direction this orientation looks along.
    fn yaw_pitch(self) -> (f32, f32) {
        let [w, x, y, z] = self.0;
        // The local forward (0, 1, 0) turned: the rotation matrix's second column.
        let forward = [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)];
        let across = sqrt(forward[0] * forward[0] + forward[1] * forward[1]);
        let (yaw, pitch) = (atan2(-forward[0], forward[1]), atan2(forward[2], across));
        assert!(yaw.is_finite() && pitch.is_finite(), "angles on numbers");
        assert!(pitch.abs() <= core::f32::consts::FRAC_PI_2 + 1.0e-5, "up to straight");
        assert!(yaw.abs() <= core::f32::consts::PI + 1.0e-5, "a yaw within a turn");
        (yaw, pitch)
    }
}

#[cfg(test)]
mod tests {
    use super::{Glide, Key, Placement, Pose, effect_zoom, offset, pitch};

    fn pose(x: f32, yaw: f32, pitch: f32) -> Pose {
        Pose { focus: [x, 0.0, 1.0], yaw, pitch, offset: 0.0 }
    }

    /// Waterloo's effects' zooms (`+0x118` 51, 41, 52, 54) read as the original's arithmetic
    /// gives them, and mode 3 turns them into pitches and offsets: 0 level on the point, −0.2
    /// looking up 3.7° with no offset, 0.06 looking down 1.06° from 2.52 behind.
    #[test]
    fn the_effects_zooms_become_shots() {
        assert_eq!(effect_zoom(0), None, "0 asks for no zoom");
        let zooms = [51, 41, 52, 54].map(|v| effect_zoom(v).unwrap());
        for (got, want) in zooms.iter().zip([0.0, -0.2, 0.02, 0.06]) {
            assert!((got - want).abs() < 1.0e-5, "{got} for {want}");
        }
        assert_eq!(pitch(0.0), 0.0, "level at zoom 0");
        assert!((pitch(-0.2).to_degrees() - 3.695).abs() < 1.0e-2, "{}", pitch(-0.2));
        assert!((pitch(0.06).to_degrees() + 1.0612).abs() < 1.0e-2, "{}", pitch(0.06));
        assert!((pitch(1.0).to_degrees() + 35.0).abs() < 1.0e-3, "−35° at the farthest");
        assert_eq!(offset(-0.2), 0.0, "a negative zoom stands on the point");
        assert!((offset(0.06) + 2.52).abs() < 1.0e-5, "and 0.06 backs off 2.52");
    }

    /// Mode 3's pitch (`CameraPitchForZoom` 0051da2d, exponent 0.5) at given zooms: level at 0,
    /// −0.35° at Waterloo's 0.02, −4.69° at a quarter, −10.25° half way, −35° at 1, and the
    /// same angles upward for negative zooms. The normal mode's linear law is
    /// `scene::tests::the_pitch_runs_linearly_with_the_zoom`.
    #[test]
    fn mode_3_pitches_by_the_square_root() {
        let table = [(0.0, 0.0), (0.02, -0.3509), (0.25, -4.689), (0.5, -10.251), (1.0, -35.0)];
        for (zoom, degrees) in table {
            assert!((pitch(zoom).to_degrees() - degrees).abs() < 1.0e-2, "{zoom}: {degrees}");
            assert!((pitch(-zoom).to_degrees() + degrees).abs() < 1.0e-2, "−{zoom}: up");
        }
    }

    /// A camera object's saved transformation (Waterloo's first "wellington dolly in" key, unit
    /// 0x38c0) places the camera 5.2 above the ground, yawed 43.5° and tilted 13.3° down: the
    /// height and tilt the opening is shot from, which the port once lost by standing every
    /// key 0.3 over the ground and looking level at zoom 0.
    #[test]
    fn a_camera_object_keeps_its_height_and_tilt() {
        let transform = [
            0.725_569_8,
            -0.669_647_8,
            -0.158_493_5,
            84.5156,
            0.688_148_5,
            0.706_063,
            0.167_112_5,
            149.442_54,
            0.0,
            -0.230_318_8,
            0.973_115_2,
            5.225_179,
            0.0,
            0.0,
            0.0,
            1.0,
        ];
        let placed = Placement::of_transform(&transform).unwrap();
        assert!((placed.point[2] - 5.225).abs() < 1.0e-3, "its height");
        assert!((placed.yaw.to_degrees() - 43.48).abs() < 0.05, "{}", placed.yaw.to_degrees());
        assert!((placed.pitch.to_degrees() + 13.32).abs() < 0.05, "{}", placed.pitch.to_degrees());
        let pose = placed.pose(pitch(0.02), offset(0.02));
        assert!((pose.pitch - placed.pitch - pitch(0.02)).abs() < 1.0e-6, "the zoom's pitch added");
        assert!(pose.eye()[2] > placed.point[2], "backed off and up along a downward view");
        let half_up = placed.carried([0.0, 0.0, 0.5]);
        let up = [half_up[0] - 84.5156, half_up[1] - 149.442_54, half_up[2] - 5.225_179];
        assert!((up[0] + 0.0792).abs() < 1.0e-3 && (up[1] - 0.0836).abs() < 1.0e-3, "{up:?}");
        assert!((up[2] - 0.4866).abs() < 1.0e-3, "a model's point leans with the tilt");
        let flat = [0.0; 16];
        assert_eq!(Placement::of_transform(&flat), None, "no direction, no placement");
    }

    /// Aiming yaws toward the point in the port's convention (yaw 0 toward +y, positive toward
    /// −x) and pitches by its rise; the eye backs off along that view.
    #[test]
    fn a_pose_aims_and_backs_off() {
        let aimed = Pose::aimed([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0], 0.0);
        assert!((aimed.yaw - core::f32::consts::FRAC_PI_2).abs() < 1.0e-4, "{}", aimed.yaw);
        let down = Pose::aimed([0.0, 0.0, 1.0], [0.0, 1.0, 0.0], -2.0);
        assert!((down.pitch + core::f32::consts::FRAC_PI_4).abs() < 1.0e-4, "45° down");
        let eye = down.eye();
        assert!(eye[1] < 0.0 && eye[2] > 1.0, "behind and above: {eye:?}");
        let lifted = Pose { offset: 0.0, ..down }.cleared(|_, _| Some(5.0), false);
        assert!((lifted.eye()[2] - 5.1).abs() < 1.0e-4, "cleared over high ground");
        // Off the map the clearance alone; a free eye keeps to 0.4; a locked or following one
        // does not.
        let level = Pose { focus: [0.0, 0.0, 0.0], yaw: 0.0, pitch: 0.0, offset: 0.0 };
        assert!((level.cleared(|_, _| None, false).eye()[2] - 0.1).abs() < 1.0e-6, "off the map");
        assert!((level.cleared(|_, _| None, true).eye()[2] - 0.4).abs() < 1.0e-6, "a free eye");
        assert!((level.cleared(|_, _| Some(0.0), true).eye()[2] - 0.4).abs() < 1.0e-6, "on it too");
        // Ground ahead higher than the eye (but under eye + clearance) raises it to that ground
        // plus the clearance; the ground under the eye needs eye < ground + 0.1 first.
        let ahead = level.cleared(|_, y| Some(if y > 0.5 { 0.05 } else { -1.0 }), false);
        assert!((ahead.eye()[2] - 0.15).abs() < 1.0e-5, "the ground ahead: {:?}", ahead.eye());
    }

    /// A cut arrives at once. A key of 10 seconds 3 units away goes at its least time, 4 s
    /// (`10 / 2.5`); one 30 units away at 15 units a second over 10 s, so 20 s. The turn is
    /// slerped: half way between yaw 0 and yaw 90° is 45°.
    #[test]
    fn keys_glide_at_the_originals_pace() {
        let mut glide = Glide::still(pose(0.0, 0.0, 0.0));
        glide.toward(Key { pose: pose(5.0, 1.0, 0.0), seconds: 0.0 });
        glide.advance(0.0);
        assert!(glide.arrived() && glide.pose() == pose(5.0, 1.0, 0.0), "a cut");
        let mut near = Glide::still(pose(0.0, 0.0, 0.0));
        near.toward(Key { pose: pose(3.0, core::f32::consts::FRAC_PI_2, 0.0), seconds: 10.0 });
        near.advance(2.0);
        let half = near.pose();
        assert!((half.focus[0] - 1.5).abs() < 1.0e-4, "half way at 2 s: {half:?}");
        assert!((half.yaw - core::f32::consts::FRAC_PI_4).abs() < 1.0e-3, "turned half way");
        near.advance(2.0);
        assert!(near.arrived(), "there at 4 s");
        let mut far = Glide::still(pose(0.0, 0.0, 0.0));
        far.toward(Key { pose: pose(30.0, 0.0, 0.0), seconds: 10.0 });
        far.advance(19.9);
        assert!(!far.arrived(), "not yet");
        far.advance(0.2);
        assert!(far.arrived(), "after 20 s");
    }
}
