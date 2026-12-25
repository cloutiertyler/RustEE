//! The priests' and the fliers' sound parameters (`notes/sound.md`, class slot 11, `GetSoundParameters`): the
//! volume, pan and pitch a unit's sound plays at. Every class starts from the base's
//! (`EEUnitClass::GetSoundParameters` 0061e737: the placement rule at the unit's position,
//! `ComputeSoundVolumePanPitch_0062ecd1`, pitch 1), and the priests' and fliers' classes go on:
//!
//! - **The land priest** (`EEUCLandPriest::GetSoundParameters` 00605605, unit class 13): with a
//!   body, silent unless the person sees the unit itself (`IsUnitVisibleToLocalPlayer_0051f96f`:
//!   `IsUnitVisibleToPlayer_00631b64` with whole-map sight counting, so a cloaked enemy and a
//!   unit off the map are not heard, and a wide unit is heard when any tile of its footprint is
//!   seen).
//! - **The helicopter priest** (`EEUCHelicopterPriest::GetSoundParameters` 00604b73, unit class
//!   26, `EEUCBasicPriest` on the helicopter model): first the Doppler pitch (`FUN_0062d22b`,
//!   [`doppler`]), then the same silence for a unit the person does not see.
//! - **The airplane, the air animal, the helicopter and the helicopter transport**
//!   (`EEUCAirplane` 005fb688, `EEUCAirAnimal` 005fa7a5, and 006045f8 for the helicopters): the
//!   Doppler pitch alone, the first two with the same formula written out in them.
//!
//! The view plays a unit's sound where the original asks its class: a death's
//! (`EEUnit::Kill` 00616c31, slot 11 then `SESoundManager::Play`). The world is only read.

/// The unit classes of the land priest and the helicopter priest (`EEUnitClass_cpp_0062188d`).
pub const LAND_PRIEST: i32 = 13;
pub const HELICOPTER_PRIEST: i32 = 26;
/// The Doppler's factor on the speed (`DAT_00828574`, 0.05: tiles a second over the speed of
/// sound) and its square (`DAT_00831648`, 0.0025), read from the user's `Empire Earth.exe`.
const SPEED_SHARE: f32 = 0.05;
const SPEED_SHARE_SQUARED: f32 = 0.0025;
/// A vector whose every part lies within this of 0 is left as zero rather than normalized
/// (`DAT_0082b140`, `DAT_00827ac0`).
const NEAR_ZERO: f32 = 1.0e-4;

/// `v` normalized, or zero when every part lies within [`NEAR_ZERO`] of 0 (`FUN_0062d22b`'s
/// tests before `GEVector::Normalize`, which leaves a vector shorter than its least as zero).
fn direction(v: [f32; 3]) -> [f32; 3] {
    if v.iter().all(|p| (-NEAR_ZERO..=NEAR_ZERO).contains(p)) {
        return [0.0; 3];
    }
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length < f32::from_bits(0x38d1_b717) {
        return [0.0; 3];
    }
    let unit = [v[0] / length, v[1] / length, v[2] / length];
    assert!(unit.iter().all(|p| p.is_finite()), "a direction");
    assert!(length > 0.0, "a length to divide by");
    unit
}

/// The Doppler pitch (`FUN_0062d22b`) of a unit at `at` moving at `speed` tiles a second along
/// its `yaw` and shown `pitch` (its orientation's forward axis, `(0, speed, 0)` through
/// `GETransformation::Apply`: `(−cos pitch sin yaw, cos pitch cos yaw, sin pitch)`), heard from `listener`: with `c` the cosine between
/// the way to the listener and the way it moves, and `s = 0.05 × speed`,
/// `√(1 − 0.0025 × speed²) / (1 − s × (s + c) / (1 − s × c))`. `None` (pitch 1) when the volume is
/// 0 or the unit stands still, as the original leaves the pitch then, or for a speed past the
/// formula's reach.
pub fn doppler(
    volume: f32,
    speed: f32,
    ((yaw, pitch), at): ((f32, f32), [f32; 3]),
    listener: [f32; 3],
) -> Option<f32> {
    if volume <= 0.0 || speed <= 0.0 {
        return None;
    }
    let toward = direction([listener[0] - at[0], listener[1] - at[1], listener[2] - at[2]]);
    let level = pitch.cos() * speed;
    let moving = direction([-yaw.sin() * level, yaw.cos() * level, pitch.sin() * speed]);
    let c = toward[0] * moving[0] + toward[1] * moving[1] + toward[2] * moving[2];
    let s = speed * SPEED_SHARE;
    let root = f64::from(1.0 - speed * speed * SPEED_SHARE_SQUARED).sqrt();
    #[allow(clippy::cast_possible_truncation, reason = "stored as the original's float")]
    let pitch = root as f32 / (1.0 - (s + c) / (1.0 - s * c) * s);
    assert!((-1.01..=1.01).contains(&c), "a cosine");
    assert!(s > 0.0, "a moving unit");
    (pitch.is_finite() && pitch > 0.0).then_some(pitch)
}

/// Where the camera stands, the listener of the Doppler (`DAT_00918328`, `DAT_00918338`,
/// `DAT_00918348`, the camera transformation's translation): `distance` behind its target
/// along its yaw and pitch (`view::scene::Camera::view` undone).
pub fn listener(camera: &view::scene::Camera) -> [f32; 3] {
    let (tx, ty, tz) = camera.target;
    let level = camera.distance * camera.pitch.cos();
    let eye = [
        tx + level * camera.yaw.sin(),
        ty - level * camera.yaw.cos(),
        tz - camera.distance * camera.pitch.sin(),
    ];
    assert!(eye.iter().all(|v| v.is_finite()), "a point");
    assert!(camera.distance.is_finite(), "a distance");
    eye
}

/// A unit's sound's mixer volume and pitch after its class's override, from the base's
/// `volume` (the mixer's, `sound::FULL` at full) for `unit` heard by `player` from `listener`:
/// the priests' and fliers' as the module says, any other class's unchanged at pitch 1.
pub fn adjusted(
    world: &game::world::World<'_>,
    unit: &game::units::Unit,
    (player, listener): (u8, [f32; 3]),
    volume: u32,
) -> (u32, f32) {
    let unit_class = world.kind(unit.owner, unit.class).unit_class;
    let flies = game::physics::airborne(unit_class)
        || game::physics::model(unit_class) == game::physics::Model::Helicopter;
    if unit_class != LAND_PRIEST && !flies {
        return (volume, 1.0);
    }
    let pitch = if flies {
        #[allow(clippy::cast_precision_loss, reason = "a mixer volume")]
        let share = volume as f32 / sound::FULL as f32;
        let class = world.kind(unit.owner, unit.class);
        let heading = (unit.yaw, game::flight::shown_attitude(unit, class).0);
        doppler(share, unit.speed, (heading, [unit.x, unit.y, unit.z]), listener).unwrap_or(1.0)
    } else {
        1.0
    };
    let silenced = unit_class == LAND_PRIEST || unit_class == HELICOPTER_PRIEST;
    let heard = if !silenced || world.unit_visible_to(unit, player) { volume } else { 0 };
    assert!(heard <= volume, "only ever quieter");
    assert!(pitch > 0.0, "a pitch");
    (heard, pitch)
}

#[cfg(test)]
mod tests {
    /// A unit coming straight at the listener sounds higher, one going away lower, one moving
    /// across almost unchanged; a still or silent one keeps pitch 1 (no value).
    #[test]
    fn the_doppler_rises_toward_the_listener() {
        let listener = [0.0, 10.0, 0.0];
        let at = [0.0, 0.0, 0.0];
        let toward = super::doppler(1.0, 4.0, ((0.0, 0.0), at), listener).unwrap();
        let away = super::doppler(1.0, 4.0, ((core::f32::consts::PI, 0.0), at), listener).unwrap();
        let across =
            super::doppler(1.0, 4.0, ((core::f32::consts::FRAC_PI_2, 0.0), at), listener).unwrap();
        assert!(toward > 1.0 && away < 1.0, "{toward} {away}");
        assert!((across - (1.0f32 - 0.04).sqrt() / (1.0 - 0.04)).abs() < 1e-3, "{across}");
        let climbing =
            super::doppler(1.0, 4.0, ((0.0, core::f32::consts::FRAC_PI_2), at), listener).unwrap();
        assert!((climbing - across).abs() < 1e-3, "straight up is across too: {climbing}");
        assert_eq!(super::doppler(1.0, 0.0, ((0.0, 0.0), at), listener), None, "still");
        assert_eq!(super::doppler(0.0, 4.0, ((0.0, 0.0), at), listener), None, "silent");
    }

    /// The listener stands behind the target by the distance: straight behind at yaw 0 and
    /// level pitch, above it when looking down.
    #[test]
    fn the_listener_stands_behind_the_target() {
        let mut camera = view::scene::Camera::top_down((10.0, 10.0, 0.0), 1.0);
        camera.yaw = 0.0;
        camera.pitch = 0.0;
        camera.distance = 5.0;
        let eye = super::listener(&camera);
        assert!((eye[0] - 10.0).abs() < 1e-5 && (eye[1] - 5.0).abs() < 1e-5, "{eye:?}");
        camera.pitch = -core::f32::consts::FRAC_PI_2;
        assert!((super::listener(&camera)[2] - 5.0).abs() < 1e-5, "above, looking down");
    }
}
