//! The light through the day (`notes/rendering.md` 6): the frame's setup
//! (`PrepareRenderFrame_0050130d`, whenever the time of day `EEWorld + 0xb74` has changed since
//! the last frame) reads four tables of seventeen keys a sixteenth of a day apart, at `time × 16`
//! (`0082c358`), mixing the key below and the next (at most key 16) as `key × (1 − f) + next × f`:
//!
//! - the sun's colour (`008d2ba8` into `00912558`, copied to `00912570`): orange at dawn and
//!   dusk, white by day, a pale violet at the turns of the night and a moonlit blue by night;
//! - the sun's intensity (`008d2b4c` into `009125a4`): 1 by day, 0 at the turns, 0.9 by night;
//! - the terrain's ambient intensity (`008d2b08` into `009125a8`, `FUN_005049d6`);
//! - the units' ambient intensity (`008d2ac4` into `009125a0`, `SetLightingPresetUnits_00504ba4`).
//!
//! The way the sun's light goes (`sun_travel`) is the world's: `EEWorld::SetSunAngle` (00531292,
//! run wherever the sun's position is set) turns west, `(-1, 0, 0)`, about y by the position as a
//! fraction of a turn, then about x by 0.2 π and about z by a quarter of π, and keeps it at
//! `EEWorld+0x98c` (the global `00918c8c`) and its opposite, turned alike, at `+0x980`
//! (`00918c80`). The frame's setup takes the second from 0.5625 to 0.9375 of the day, when the
//! sun is under the ground and its opposite, the moon, above it, and the first otherwise, into
//! `008d2a70`, the direction of every preset's light.
//!
//! The ambient colour itself (`008d2b98`) does not change; each pass scales it by its intensity,
//! and the sun's colour by the sun's (both times the brightness `008a7f68`, 1). The tables are
//! filled by a static initializer the decompiler skipped (00500379), read from the user's
//! `Empire Earth.exe`. The x87 mixes them in extended precision and stores single, which the port
//! does in `f64`: two equal keys give the key back exactly.

use rts_engine::scalar::X87;
use rts_engine::trig;

/// The first and last time of day lit by the moon (`0082c360`, `0082c35c`).
const NIGHT: (f32, f32) = (0.5625, 0.9375);
/// A whole turn (`00828018`), the turns about x (`0082c844`, 0.2 π) and about z (`0082b668`, a
/// quarter of π) that tilt the sun's path, and the quarter turn that makes a sine a cosine
/// (`10094818` of `Low-Level Engine.dll`).
const TURN: f32 = f32::from_bits(0x40c9_0fdb);
const TILT: f32 = f32::from_bits(0x3f20_d97c);
const HEADING: f32 = f32::from_bits(0x3f49_0fdb);
const QUARTER: f32 = f32::from_bits(0x3fc9_0fdb);
const _: () = assert!(TURN.to_bits() == (QUARTER * 4.0).to_bits() && TILT < HEADING);
const _: () = assert!(QUARTER.to_bits() == (HEADING * 2.0).to_bits());

/// The sun's colour by key.
pub const SUN_COLOUR_KEYS: [[f32; 3]; 17] = {
    const TURN: [f32; 3] = [1.0, 0.4, 0.0];
    const DAY: [f32; 3] = [1.0, 1.0, 1.0];
    const DUSK: [f32; 3] = [0.775, 0.475, 0.5];
    const NIGHT: [f32; 3] = [0.549, 0.549, 1.0];
    [
        TURN, DAY, DAY, DAY, DAY, DAY, DAY, DAY, TURN, DUSK, NIGHT, NIGHT, NIGHT, NIGHT, NIGHT,
        DUSK, TURN,
    ]
};
/// The sun's intensity by key.
pub const SUN_INTENSITY_KEYS: [f32; 17] =
    [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.9, 0.9, 0.9, 0.9, 0.9, 0.0, 1.0];
/// The terrain's ambient intensity by key.
pub const TERRAIN_AMBIENT_KEYS: [f32; 17] =
    [0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.7, 0.3, 0.3, 0.3, 0.3, 0.3, 0.7, 0.5];
/// The units' ambient intensity by key.
pub const UNIT_AMBIENT_KEYS: [f32; 17] =
    [0.7, 0.6, 0.6, 0.6, 0.6, 0.6, 0.6, 0.6, 0.6, 0.7, 0.7, 0.6, 0.6, 0.6, 0.6, 0.7, 0.7];

/// How finely the terrain's light follows the day: a 1024th of a day, about 0.6 game seconds
/// while the day cycles. **[The port's: the original relights the terrain on the CPU each frame
/// the time has moved (`PrepareRenderFrame_0050130d`); the port bakes the light into retained
/// meshes, so it relights them only when the time crosses a step. Within a step the light moves
/// by at most a 64th of the difference between two keys, under 4 of 255 in any channel.]**
pub const TERRAIN_STEPS: f32 = 1024.0;

/// The time of day the terrain is lit at for time `time`: `time` down to its [`TERRAIN_STEPS`]
/// step, so the software and GPU paths light it alike.
pub fn terrain_time(time: f32) -> f32 {
    assert!(time.is_finite(), "a time of day");
    let stepped = floor_small(time * TERRAIN_STEPS) / TERRAIN_STEPS;
    assert!(stepped <= time, "never ahead of the day");
    assert!(time - stepped < 1.0 / TERRAIN_STEPS + 1.0e-6, "within a step");
    stepped
}

/// `floor` without `std`: the whole part toward minus infinity, for the small values of a day.
fn floor_small(value: f32) -> f32 {
    assert!(value.abs() < 1.0e7, "a small value");
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = value as i32 as f32;
    if whole > value { whole - 1.0 } else { whole }
}

/// The light at one time of day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub sun_colour: [f32; 3],
    pub sun_intensity: f32,
    pub terrain_ambient: f32,
    pub unit_ambient: f32,
}

/// The key below `time × 16` (the time wrapped to a day), the next, and the share of the next.
fn keys(time: f32) -> (usize, usize, f64) {
    assert!(time.is_finite(), "a time of day");
    let day = f64::from(time);
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "small")]
    let whole = day as i64 as f64;
    let whole = if whole > day { whole - 1.0 } else { whole };
    let place = (day - whole) * 16.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 16")]
    let low = (place as usize).min(16);
    let high = (low + 1).min(16);
    #[allow(clippy::cast_precision_loss, reason = "a key number")]
    let share = place - low as f64;
    assert!((0.0..=1.0).contains(&share), "between two keys");
    assert!(low <= high && high <= 16, "keys of the tables");
    (low, high, share)
}

/// `key × (1 − share) + next × share` in extended precision, stored single.
#[allow(clippy::cast_possible_truncation, reason = "stored single, as the game stores it")]
fn mix(key: f32, next: f32, share: f64) -> f32 {
    (f64::from(key) * (1.0 - share) + f64::from(next) * share) as f32
}

/// The light at time of day `time`.
pub fn daylight(time: f32) -> Daylight {
    let (low, high, share) = keys(time);
    let colour = |k: usize| mix(SUN_COLOUR_KEYS[low][k], SUN_COLOUR_KEYS[high][k], share);
    let light = Daylight {
        sun_colour: [colour(0), colour(1), colour(2)],
        sun_intensity: mix(SUN_INTENSITY_KEYS[low], SUN_INTENSITY_KEYS[high], share),
        terrain_ambient: mix(TERRAIN_AMBIENT_KEYS[low], TERRAIN_AMBIENT_KEYS[high], share),
        unit_ambient: mix(UNIT_AMBIENT_KEYS[low], UNIT_AMBIENT_KEYS[high], share),
    };
    assert!(light.sun_colour.iter().all(|c| (0.0..=1.0).contains(c)), "a colour");
    assert!((0.0..=1.0).contains(&light.sun_intensity), "an intensity");
    light
}

/// `GETransformation::SetOrientationYPR` (`lle` 100472d3): the rotation for a yaw about z, a
/// pitch about x and a roll about y, the sines as cosines of what is left of a quarter turn,
/// all from the engine's table.
fn orientation(yaw: f32, pitch: f32, roll: f32) -> [[f32; 3]; 3] {
    let sine = |angle: f32| X87::load(trig::cos((X87::load(QUARTER) - angle).store()));
    let cosine = |angle: f32| X87::load(trig::cos(angle));
    let (cy, sy, cp, sp) = (cosine(yaw), sine(yaw), cosine(pitch), sine(pitch));
    let (cr, sr) = (cosine(roll), sine(roll));
    let (a, b) = (-sp * -sy, -sp * cy);
    let rows = [
        [(cr * cy + a * sr).store(), (cp * -sy).store(), (-sr * cy + a * cr).store()],
        [(cr * sy + b * sr).store(), (cp * cy).store(), (-sr * sy + b * cr).store()],
        [(sr * cp).store(), sp.store(), (cr * cp).store()],
    ];
    assert!(rows.iter().flatten().all(|v| v.abs() <= 1.001), "a rotation");
    rows
}

/// `GETransformation::Apply` to a direction (`lle` 10004b0e).
fn turned(rows: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    let out = rows.map(|r| {
        (X87::load(v[0]) * r[0] + X87::load(v[1]) * r[1] + X87::load(v[2]) * r[2]).store()
    });
    assert!(out.iter().all(|c| c.is_finite()), "a direction");
    out
}

/// The direction the sun's light (by night the moon's) travels at time of day `time`
/// (`EEWorld::SetSunAngle` 00531292 and the frame's choice between its two): down, its length 1.
pub fn sun_travel(time: f32) -> [f32; 3] {
    assert!(time.is_finite(), "a time of day");
    let day = turned(&orientation(0.0, 0.0, (X87::load(time) * TURN).store()), [-1.0, 0.0, 0.0]);
    let night = (NIGHT.0..=NIGHT.1).contains(&time);
    let from = if night { day.map(|c| -c) } else { day };
    let tilted = turned(&orientation(0.0, TILT, 0.0), from);
    let travel = turned(&orientation(HEADING, 0.0, 0.0), tilted);
    let square: f32 = travel.iter().map(|c| c * c).sum();
    assert!((square - 1.0).abs() < 1.0e-3, "a unit direction");
    travel
}

#[cfg(test)]
mod tests {
    use super::daylight;
    use super::{NIGHT, sun_travel};
    use crate::model::{Sun, TERRAIN_AMBIENT, UNIT_AMBIENT};
    use crate::scene::TIME_OF_DAY_START;

    /// At the start's 0.35 (between keys 5 and 6, both day) the light is the constants the port
    /// drew with: a white sun at 1, ambient 0.6 for the units and 0.5 for the terrain, exactly.
    /// Halfway into the night's turn (key 9) the sun is out and the terrain's ambient is 0.7;
    /// at midnight the sun is moonlight, 0.9 of (0.549, 0.549, 1).
    #[test]
    fn the_light_follows_the_day() {
        let day = daylight(TIME_OF_DAY_START);
        assert_eq!(day.sun_colour, [1.0; 3]);
        assert_eq!((day.sun_intensity, day.unit_ambient), (1.0, UNIT_AMBIENT));
        assert_eq!(day.terrain_ambient, TERRAIN_AMBIENT);
        let units = Sun::units_at(TIME_OF_DAY_START);
        for axis in 0..3 {
            let off = (units.toward[axis] - Sun::UNITS.toward[axis]).abs();
            assert!(off < 1.0e-4, "the constant direction is the start's: {:?}", units.toward);
        }
        assert_eq!(Sun { toward: Sun::UNITS.toward, ..units }, Sun::UNITS);
        let terrain = Sun::terrain_at(TIME_OF_DAY_START);
        assert_eq!(Sun { toward: Sun::TERRAIN.toward, ..terrain }, Sun::TERRAIN);
        let turn = daylight(9.0 / 16.0);
        assert_eq!((turn.sun_intensity, turn.terrain_ambient), (0.0, 0.7));
        assert_eq!(turn.sun_colour, [0.775, 0.475, 0.5]);
        let midnight = Sun::units_at(0.75);
        assert_eq!(midnight.direct, [0.549 * 0.9, 0.549 * 0.9, 0.9]);
        let dawn = daylight(1.0 / 32.0);
        assert_eq!(dawn.sun_colour, [1.0, 0.7, 0.5], "halfway from orange to white");
        assert_eq!(daylight(1.0), daylight(0.0), "a day wraps");
    }

    /// The terrain is lit at the time's 1024th of a day: the start's 0.35 steps down to
    /// 358/1024, still between two day keys, so its light is unchanged; a time on a step is its
    /// own; a sixteenth of a day past dusk (key 9) the terrain's ambient is the key's 0.7, as the
    /// units' is, so the two lights move together.
    #[test]
    fn the_terrain_follows_the_day_in_steps() {
        assert_eq!(super::terrain_time(TIME_OF_DAY_START), 358.0 / 1024.0);
        assert_eq!(super::terrain_time(0.5), 0.5, "a step is its own");
        assert_eq!(super::terrain_time(0.0), 0.0);
        let turn = Sun::terrain_at(9.0 / 16.0);
        assert_eq!(turn.direct, [0.0; 3], "the sun is out at the night's turn");
        assert!(turn.ambient[0] > Sun::TERRAIN.ambient[0], "a brighter ambient, 0.7 not 0.5");
        assert_eq!(turn.ambient, Sun::units_at(9.0 / 16.0).ambient, "0.7 for both");
    }

    /// A camera carries its time of day: the start's by default, and its fog follows it, the
    /// horizon's red at dusk.
    #[test]
    fn the_camera_sees_at_its_time() {
        let mut camera = crate::scene::Camera::perspective((32.0, 32.0), 0.0, 1.0);
        assert_eq!(camera.time_of_day, TIME_OF_DAY_START);
        assert_eq!(camera.fog().map(|f| f.colour), Some(0xffb1_e3fa), "the day's pale blue");
        camera.time_of_day = 0.5;
        assert_eq!(camera.fog().map(|f| f.colour), Some(0xffc5_410d), "dusk's red");
    }

    /// Checks `EEWorld::SetSunAngle` (00531292): at the start's 0.35 the turns worked by hand,
    /// (-1, 0, 0) to (0.588, 0, -0.809) about y, to (0.588, 0.476, -0.655) about x and to
    /// (0.079, 0.752, -0.655) about z; at noon, 0.25, straight down tilted; and by night the
    /// moon's light travels as the sun's did half a day before.
    #[test]
    fn the_suns_light_turns_with_the_day() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 5.0e-4);
        let start = sun_travel(TIME_OF_DAY_START);
        assert!(near(start, [0.079_38, 0.751_88, -0.654_51]), "{start:?}");
        assert!(near(sun_travel(0.25), [-0.415_63, 0.415_63, -0.809_02]), "noon");
        let moon = sun_travel(0.75);
        assert!(near(moon, sun_travel(0.25)), "midnight's moon is noon's sun: {moon:?}");
    }

    /// The light comes from above while the sun or the moon is well up, and the choice between
    /// them is the frame setup's: both ends of 0.5625 to 0.9375 are the moon's.
    #[test]
    fn the_moon_takes_over_at_night() {
        for step in 1u8..16 {
            let time = f32::from(step) / 16.0;
            if step != 8 {
                assert!(sun_travel(time)[2] < -0.1, "from above at {time}");
            }
        }
        let before = sun_travel(f32::from_bits(NIGHT.0.to_bits() - 1));
        assert!(before[2] > 0.0, "the sun still, under the ground");
        assert!(sun_travel(f32::from_bits(NIGHT.1.to_bits() + 1))[2] > 0.0, "and again");
    }
}
