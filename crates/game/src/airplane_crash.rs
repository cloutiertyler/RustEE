//! An airplane's crash and its stop (`notes/movement.md` 6.2, read with the disassembly).
//!
//! - **The Dying entry** (`EEUCAirplane::EnterAction` 005fbba0, case 6000): physics action 2,
//!   the death animation (4), `StopMoving` (its waypoints go), the roll angle `+0x220` set to
//!   the roll the airplane showed (`GetShownRoll` 0055108f of its yaw rate), and the rates
//!   `+0x17c..+0x184` set to (yaw rate, pitch rate, yaw rate): the roll rate starts at the yaw
//!   rate. Its transformation still holds what its last flight step committed: its yaw, the
//!   pitch it showed (`GetShownPitch` 0054b4ea) and that roll.
//! - **The crash** (`EEPMAirplane::UpdateCrash` 0054b540, slot 12, every tick physics action 2
//!   runs). A carrier airplane takes its low body scale first (`crate::airplane::low_scale`).
//!   The yaw is read back from the transformation's forward axis (`UMArcTan2(−f.x, f.y)`,
//!   stored) and the pitch (`UMArcCos(−f.z) − π/2`, on the stack). Above sea level: the pitch
//!   rate falls by the angular acceleration (stored, held at the top angular rate down), the
//!   pitch is that rate's step added to the pitch read back, at least −72° (`DAT_0082d080`,
//!   compared unrounded); the roll rate grows four times the angular acceleration
//!   (`DAT_00825988`) the way the yaw rate turns, held within four times the top angular rate,
//!   and the roll takes its step; the yaw rate stays. The orientation is set to those angles,
//!   the speed grows by the acceleration to at most the stats' top speed, and the airplane
//!   steps along its pitched facing, keeping its place, not its height, when the new point is
//!   off the map's tiles. Reaching sea level it starts animation 5. At or below sea level it
//!   instead sinks half a tile a second, its orientation straight down. Once below the lowest
//!   corner of its tile (`RTSTile+0x10`), its speed is 0.
//! - **The end.** The airplane's DyingAnimationFinished (condition 6000 of
//!   `EEUCAirplane::EvaluateCondition` 005fe2d8) holds when its speed (`+0x238`) is exactly 0,
//!   not when an animation ends; ResourcesRotting's entry (0061ad41) then sets physics action 6
//!   and the crash stops.
//! - **The stop** (`EEPMAirplane::UpdateStop` 0054bc24, physics actions 3 and 4, which Idle
//!   sets): the low scale, the yaw rate decays by the angular acceleration to 0, the pitch and
//!   roll rates become 0, and the speed falls by the acceleration to 0, held to the top speed
//!   (`GetMaxSpeed` 0046123f). It builds the step along its new yaw in a second transformation
//!   but commits the first, a copy of the one it held (`SnapUnitToFreeTileOrCommitTransformation
//!   _0063854f` is passed `ebp−0xbc`, the stepped one is at `ebp−0x7c`), so an idle airplane
//!   slows where it is and does not turn. (Its carry along a carrier, `FUN_0054ba1e`, holds only
//!   in Taxi and Brake, which fly.)
//!
//! The crash's roll and roll rate are kept in the first two waypoint heights, which a dying
//! airplane has no other use for (its waypoints are gone) and which saves and the checksum
//! keep; the pitch is the transformation's (`Unit::attitude`). The crash and splash effects
//! (`class+0x378`, `+0x394`) and the sound are presentation **[port]**.

use crate::behavior::physics::Physics;
use crate::flight::floor_tile;
use crate::scalar::{HALF_PI, X87, atan2, cos, sin};
use crate::units::Unit;
use crate::world::World;

/// The crash's roll rate grows, and is held, at four times the class's angular rates
/// (`DAT_00825988`).
const ROLL_FACTOR: f32 = 4.0;
/// The steepest pitch of the crash's dive (`DAT_0082d080`, −72°, as the binary holds it).
const DIVE_MAX: f32 = f32::from_bits(0xbfa0_d97c);
/// An airplane at or below sea level sinks this many tiles a second (`DAT_00824ad0`).
const SINK: f32 = 0.5;
/// Where the crash keeps the roll angle (`+0x220`) and the roll rate (`+0x184`).
const ROLL: usize = 0;
const ROLL_RATE: usize = 1;
const _: () = assert!(DIVE_MAX < 0.0 && DIVE_MAX > crate::crash::DIVE && ROLL_FACTOR > 1.0);
const _: () = assert!(ROLL != ROLL_RATE && ROLL_RATE < crate::units::WAYPOINTS_MAX);

/// Whether the unit is an airplane (unit class 3, the airplane physics model).
pub(crate) fn is_airplane(world: &World<'_>, unit: &Unit) -> bool {
    let unit_class = world.class_of(unit).unit_class;
    let airplane = crate::physics::model(unit_class) == crate::physics::Model::Airplane;
    assert!(!airplane || unit_class == 3, "the airplanes' unit class");
    assert!(!airplane || crate::flight::flies(unit_class), "an airplane flies");
    airplane
}

/// Whether `unit` dies by the airplane's crash: an airplane, or an air animal, whose model
/// (vtable 0082cbf8) calls the airplane's crash in slot 12 (0054aa07 → `UpdateCrash` 0054b540)
/// and whose Dying entry (`EEUCAirAnimal::EnterAction` 005fa9f2, case 6000) and
/// DyingAnimationFinished (`EEUCAirAnimal::EvaluateCondition` 005faefd: speed exactly 0) are the
/// airplane's. A dying bird therefore falls as a shot-down airplane does.
pub(crate) fn crashes_as_airplane(world: &World<'_>, unit: &Unit) -> bool {
    let unit_class = world.class_of(unit).unit_class;
    let crashes = unit_class == crate::physics::AIR_ANIMAL || is_airplane(world, unit);
    assert!(!crashes || crate::flight::flies(unit_class), "a flier");
    assert!(
        !crashes || crate::physics::model(unit_class) != crate::physics::Model::Helicopter,
        "not the helicopter's crash"
    );
    crashes
}

/// The forward axis of `SetOrientationYPR(yaw, pitch, roll)` (`lle` 100472d3): `cos(pitch) ·
/// −sin(yaw)` and `cos(pitch) · cos(yaw)`, each stored, and `sin(pitch)`; the roll does not
/// reach it. `Apply` (10004b0e) of `(0, 1, 0)` adds only zeros to them.
fn forward(yaw: f32, pitch: f32) -> (f32, f32, f32) {
    let level = cos(pitch);
    let axis = (level * -sin(yaw), level * cos(yaw), sin(pitch));
    assert!(axis.0.abs() <= 1.0 && axis.1.abs() <= 1.0, "a rotation's column");
    assert!(axis.2.abs() <= 1.0, "a rotation's column");
    assert!(pitch != 0.0 || axis.2 == 0.0, "level, no climb");
    axis
}

/// The crash's yaw read back from the forward axis (`UMArcTan2(−f.x, f.y)`, stored) and its
/// pitch (`UMArcCos(−f.z) − π/2`, left on the stack).
pub(crate) fn read_back(yaw: f32, pitch: f32) -> (f32, X87) {
    let (x, y, z) = forward(yaw, pitch);
    let yaw = atan2(-x, y);
    let pitch = rts_engine::trig::arc_cos(-z) - HALF_PI;
    assert!(yaw.abs() <= crate::scalar::PI, "within half a turn");
    assert!(z.abs() <= 1.0, "a sine");
    assert!(pitch.double().abs() <= f64::from(HALF_PI) + 1.0e-6, "within a quarter turn");
    (yaw, pitch)
}

/// The crash's new pitch rate and pitch (0054b6e1): the rate less `angular acceleration · dt`,
/// stored, held at `−top`; the pitch `rate · dt` plus the pitch read back, stored, compared
/// unrounded with −72° and held there.
pub(crate) fn dive(
    pitch_rate: f32,
    read: X87,
    (acceleration, top): (f32, f32),
    dt: f32,
) -> (f32, f32) {
    let mut rate = (X87::load(pitch_rate) - X87::load(acceleration) * dt).store();
    if rate < -top {
        rate = -top;
    }
    let sum = X87::load(rate) * dt + read;
    let pitch = if sum < X87::load(DIVE_MAX) { DIVE_MAX } else { sum.store() };
    assert!(pitch >= DIVE_MAX, "no steeper than the dive");
    assert!(rate <= pitch_rate || rate == -top, "the dive only lowers the rate");
    assert!(rate >= -top || -top > pitch_rate, "held at the top rate");
    (rate, pitch)
}

/// The crash's new roll rate and roll (0054b722): four times the angular acceleration times
/// `dt` (on the stack) added to the rate while the yaw rate is not negative, held at four times
/// the top rate (stored), else taken from it and held at its negative; the roll is the
/// unrounded rate's step added, stored, and the rate stored.
pub(crate) fn roll(
    (roll, roll_rate): (f32, f32),
    yaw_rate: f32,
    (acceleration, top): (f32, f32),
    dt: f32,
) -> (f32, f32) {
    let change = X87::load(acceleration) * ROLL_FACTOR * dt;
    let cap = (X87::load(top) * ROLL_FACTOR).store();
    let rate = if yaw_rate >= 0.0 {
        let faster = change + roll_rate;
        if faster > X87::load(cap) { X87::load(cap) } else { faster }
    } else {
        let faster = X87::load(roll_rate) - change;
        if faster >= X87::load(-cap) { faster } else { X87::load(-cap) }
    };
    let angle = (rate * dt + roll).store();
    let rate = rate.store();
    assert!(rate.abs() <= cap.abs() || rate.abs() <= roll_rate.abs(), "held");
    assert!(angle.is_finite(), "a roll");
    assert!(dt > 0.0 && acceleration >= 0.0, "a step and an acceleration");
    (angle, rate)
}

/// The stop's new yaw rate (0054bd5d): toward 0 by `angular acceleration · dt`, stored, and 0
/// once it would pass it.
pub(crate) fn stop_yaw_rate(rate: f32, acceleration: f32, dt: f32) -> f32 {
    let change = X87::load(acceleration) * dt;
    let next = if rate < 0.0 {
        let slower = change + rate;
        if slower > X87::load(0.0) { 0.0 } else { slower.store() }
    } else if rate > 0.0 {
        let slower = X87::load(rate) - change;
        if slower >= X87::load(0.0) { slower.store() } else { 0.0 }
    } else {
        0.0
    };
    assert!(next.abs() <= rate.abs(), "it only slows");
    assert!(next == 0.0 || next.signum() == rate.signum(), "never past 0");
    assert!(rate != 0.0 || next == 0.0, "at rest it stays");
    next
}

/// The roll a crashing airplane's transformation holds (`+0x220` while it falls, 0 once it
/// sinks).
pub(crate) fn crash_roll(unit: &Unit) -> f32 {
    assert!(!unit.alive && unit.physics == Physics::Crash, "a crashing body");
    let roll = unit.waypoint_heights[ROLL];
    assert!(roll.is_finite(), "a roll");
    assert!(unit.waypoint_count == 0, "a crash has no waypoints");
    roll
}

/// The roll and the roll rate of `unit`'s crash as a record holds them (`+0x220`, `+0x184`).
/// `None` for a unit that does not crash as an airplane.
pub(crate) fn roll_words(world: &World<'_>, unit: &Unit) -> Option<(f32, f32)> {
    if unit.physics != Physics::Crash || unit.alive || !crashes_as_airplane(world, unit) {
        return None;
    }
    let rate = unit.waypoint_heights[ROLL_RATE];
    assert!(rate.is_finite(), "a roll rate");
    assert!(unit.waypoints_left() == 0, "a crash has no waypoints");
    Some((crash_roll(unit), rate))
}

/// How many half steps of the sine's table to each side of an angle read back the one that made
/// an axis is looked for.
const PITCH_STEPS: u8 = 12;

impl World<'_> {
    /// Body `index`, read from a record, crashes on from where it was saved: `UpdateCrash`
    /// 0054b540 reads its yaw and pitch from the forward axis of the transformation it holds
    /// (`matrix`), its roll from `+0x220` and its roll rate from `+0x184` (`rolling`). The
    /// orientation's own pitch (`+0x18c`) is the last its flight wrote, and the crash neither
    /// reads nor writes it: read from there, a fighter saved as it dived at 73° flew on level.
    pub(crate) fn restore_airplane_crash(
        &mut self,
        index: u32,
        matrix: &[f32; 16],
        rolling: (f32, f32),
    ) {
        let unit = self.units()[crate::map::index(index)];
        assert!(!unit.alive, "a body");
        let read = matrix[..12].iter().all(|v| v.is_finite());
        let numbers = read && rolling.0.is_finite() && rolling.1.is_finite();
        if unit.physics != Physics::Crash || !crashes_as_airplane(self, &unit) || !numbers {
            return;
        }
        let near = crate::sinking::pitch_read(matrix[9]);
        let mut body = unit;
        body.attitude.pitch = near;
        // Under the sea it lies straight down, unrolled, whatever roll it fell with.
        body.waypoint_heights[ROLL] = if unit.z > 0.0 { rolling.0 } else { 0.0 };
        body.waypoint_heights[ROLL_RATE] = rolling.1;
        // The word is the roll's alone here, so the bob read from it says what a save writes back.
        body.attitude.bob_phase = body.waypoint_heights[ROLL];
        // Several pitches read back as one, so the one that makes the file's axes is looked for.
        let found = (0..=PITCH_STEPS).find_map(|steps| {
            let away = f32::from(steps) * (crate::scalar::PI / 32_768.0);
            [near - away, near + away].into_iter().find_map(|pitch| {
                if sin(pitch).to_bits() != matrix[9].to_bits() {
                    return None;
                }
                let mut pitched = body;
                pitched.attitude.pitch = pitch;
                self.yaw_of_axes(&pitched, matrix).map(|yaw| (yaw, pitch))
            })
        });
        if let Some((yaw, pitch)) = found {
            (body.yaw, body.attitude.pitch) = (yaw, pitch);
        }
        *self.unit_mut(index) = body;
        let body = &self.units()[crate::map::index(index)];
        assert!(body.attitude.pitch.abs() <= HALF_PI + 0.002, "at most upright");
        assert!(roll_words(self, body).is_some(), "it crashes on");
    }

    /// The airplane's Dying entry (005fbba0, case 6000) for unit `index`, which was `before`
    /// as it died: unless it is held, physics action 2 with its waypoints gone, the pitch and
    /// roll it showed held, and the roll rate its yaw rate.
    pub(crate) fn begin_airplane_crash(&mut self, index: u32, before: &Unit) {
        let unit = self.units()[crate::map::index(index)];
        if !crashes_as_airplane(self, &unit) || unit.held {
            return;
        }
        assert!(!unit.alive, "only the dying crash");
        let class = *self.class_of(before);
        let (pitch, roll) = crate::flight::shown_attitude(before, &class);
        let crashing = self.unit_mut(index);
        (crashing.waypoint_count, crashing.waypoint_next) = (0, 0);
        crashing.waypoint_heights = [0.0; crate::units::WAYPOINTS_MAX];
        crashing.waypoint_heights[ROLL] = roll;
        crashing.waypoint_heights[ROLL_RATE] = before.yaw_rate;
        crashing.attitude.pitch = pitch;
        crashing.physics = Physics::Crash;
        assert_eq!(crashing.waypoints_left(), 0, "stopped");
        assert!(crashing.attitude.pitch.is_finite(), "the pitch it showed");
        assert!(crashing.physics == Physics::Crash, "physics action 2");
        assert!(crashing.waypoint_heights[ROLL_RATE] == before.yaw_rate, "rolling as it turned");
    }

    /// One tick of an airplane's crash (`EEPMAirplane::UpdateCrash` 0054b540; see the module's
    /// description).
    pub(crate) fn airplane_crash_step(&mut self, index: u32) {
        self.shrink_while_low(index);
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.physics == Physics::Crash && !unit.alive, "a crashing body");
        let class = *self.class_of(&unit);
        let dt = self.time_step().seconds;
        let from = unit.tile();
        let (x, y, z, tile) = if unit.z > 0.0 {
            let (yaw, read) = read_back(unit.yaw, unit.attitude.pitch);
            let angular = (class.angular_acceleration, class.maximum_angular_velocity);
            let (pitch_rate, pitch) = dive(unit.attitude.pitch_rate, read, angular, dt);
            let rolled = (unit.waypoint_heights[ROLL], unit.waypoint_heights[ROLL_RATE]);
            let (roll, roll_rate) = roll(rolled, unit.yaw_rate, angular, dt);
            let acceleration = self.rates_of(&unit).acceleration;
            let mut speed = (X87::load(acceleration) * dt + unit.speed).store();
            if class.maximum_velocity < speed {
                speed = class.maximum_velocity;
            }
            let ahead =
                crate::flight::forward_step((unit.x, unit.y, unit.z), (yaw, pitch), speed, dt);
            let onto = (floor_tile(ahead.0), floor_tile(ahead.1));
            let on_map = self.map().tile(onto.0, onto.1).is_some();
            let crashing = self.unit_mut(index);
            (crashing.yaw, crashing.speed) = (yaw, speed);
            (crashing.attitude.pitch, crashing.attitude.pitch_rate) = (pitch, pitch_rate);
            crashing.waypoint_heights[ROLL] = roll;
            crashing.waypoint_heights[ROLL_RATE] = roll_rate;
            if ahead.2 <= 0.0 {
                // Reaching sea level it starts the graphic's animation 5 (0054b90e).
                self.start_animation(index, crate::animation::DECAY, false);
            }
            if on_map { (ahead.0, ahead.1, ahead.2, onto) } else { (unit.x, unit.y, ahead.2, from) }
        } else {
            // 0054b95b: straight down, sinking; its place and speed stay.
            let z = (X87::load(unit.z) - X87::load(dt) * SINK).store();
            let crashing = self.unit_mut(index);
            (crashing.yaw, crashing.attitude.pitch) = (0.0, crate::crash::DIVE);
            crashing.waypoint_heights[ROLL] = 0.0;
            (unit.x, unit.y, z, from)
        };
        if (x, y) != (unit.x, unit.y) {
            self.relocate(index, x, y);
        }
        self.unit_mut(index).z = z;
        if z < self.map().lowest(tile.0, tile.1) {
            // 0054b9c4: below its tile's lowest corner it stops, which ends its dying.
            self.unit_mut(index).speed = 0.0;
        }
        let after = self.units()[crate::map::index(index)];
        // A crash still climbs while its pitch is nose up; it never speeds past its top.
        assert!(after.speed <= class.maximum_velocity.max(unit.speed), "held to the top speed");
        assert!(after.speed >= 0.0 && after.z.is_finite(), "a speed and a height");
        assert!(after.attitude.pitch >= crate::crash::DIVE, "no steeper than straight down");
        assert!(after.yaw_rate == unit.yaw_rate, "a crash keeps its yaw rate");
    }

    /// One tick of an idle airplane's stop (`EEPMAirplane::UpdateStop` 0054bc24; see the
    /// module's description): it slows and stops turning where it is. An air animal's model
    /// stops the same way (its slot 19, 0054aa1f, calls this one).
    pub(crate) fn airplane_stop(&mut self, index: u32) {
        self.shrink_while_low(index);
        let unit = self.units()[crate::map::index(index)];
        let airborne = crate::physics::airborne(self.class_of(&unit).unit_class);
        assert!(airborne && unit.alive, "a living airplane or air animal");
        let class = *self.class_of(&unit);
        let dt = self.time_step().seconds;
        let yaw_rate = stop_yaw_rate(unit.yaw_rate, class.angular_acceleration, dt);
        let speed = if unit.speed <= 0.0 {
            0.0
        } else {
            let acceleration = self.rates_of(&unit).acceleration;
            let mut slower = (X87::load(unit.speed) - X87::load(acceleration) * dt).store();
            if slower < 0.0 {
                slower = 0.0;
            }
            let top = self.top_speed_of(&unit);
            if top < slower { top } else { slower }
        };
        assert!(speed >= 0.0, "a speed");
        let held = unit.held_tilt.unwrap_or_else(|| crate::flight::shown_attitude(&unit, &class));
        let stopping = self.unit_mut(index);
        stopping.held_tilt = Some(held);
        (stopping.yaw_rate, stopping.speed, stopping.attitude.pitch_rate) = (yaw_rate, speed, 0.0);
        assert!(speed <= unit.speed || unit.speed < 0.0, "it only slows");
        let after = self.units()[crate::map::index(index)];
        // The stop commits the transformation it held (0054bf25): in place, facing as it did.
        assert!((after.x, after.y, after.yaw) == (unit.x, unit.y, unit.yaw), "in place");
        assert!(yaw_rate.abs() <= unit.yaw_rate.abs(), "it only stops turning");
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    use super::*;
    const DT: f32 = crate::time::Step::STANDARD.seconds;

    /// The dive's arithmetic against the instructions at 0054b6e1, worked in doubles with the
    /// stores rounded (the bits below): the rate `0.3 − 1.7·0.05` stored, the pitch
    /// `rate·0.05 − 0.2123…` from the unrounded read back; a rate past the top is held at it, and
    /// a sum past −72° (compared unrounded) is the binary's −72°.
    #[test]
    fn the_dive_follows_the_instructions() {
        let read = X87::load_double(-0.212_345_678_901_234_5);
        let (rate, pitch) = dive(0.3, read, (1.7, 1.0), DT);
        assert_eq!((rate.to_bits(), pitch.to_bits()), (0x3e5c_28f6, 0xbe4e_6f19));
        let (held, _) = dive(-0.95, read, (1.7, 1.0), DT);
        assert_eq!(held, -1.0, "held at the top angular rate");
        let (_, steepest) = dive(-1.0, X87::load_double(-1.24), (0.0, 1.0), DT);
        assert_eq!(steepest.to_bits(), 0xbfa0_d97c, "no steeper than -72°");
    }

    /// The roll's arithmetic (0054b722): turning right (a yaw rate not negative) the rate grows
    /// by `4·1.3·0.05` from 0.2, turning left it falls by as much, and a rate past four times the
    /// top is held there, the roll taking the held rate's step; bits from the instructions.
    #[test]
    fn the_roll_follows_the_instructions() {
        let right = roll((0.1, 0.2), 0.0, (1.3, 0.9), DT);
        assert_eq!((right.0.to_bits(), right.1.to_bits()), (0x3dfb_e76d, 0x3eeb_851f));
        let left = roll((0.1, 0.2), -0.5, (1.3, 0.9), DT);
        assert_eq!((left.0.to_bits(), left.1.to_bits()), (0x3dc6_a7f0, 0xbd75_c28d));
        let capped = roll((0.1, 3.5), 0.5, (1.3, 0.9), DT);
        assert_eq!((capped.0.to_bits(), capped.1.to_bits()), (0x3e8f_5c29, 0x4066_6666));
    }

    /// The stop's yaw rate (0054bd5d) falls toward 0 by `1.7·0.05` either way, and stops at 0
    /// rather than pass it.
    #[test]
    fn the_stop_brings_the_turn_to_rest() {
        assert_eq!(stop_yaw_rate(0.3, 1.7, DT).to_bits(), 0x3e5c_28f6);
        assert_eq!(stop_yaw_rate(-0.3, 1.7, DT).to_bits(), 0xbe5c_28f6);
        assert_eq!(stop_yaw_rate(0.01, 1.7, DT), 0.0);
        assert_eq!(stop_yaw_rate(-0.01, 1.7, DT), 0.0);
        assert_eq!(stop_yaw_rate(0.0, 1.7, DT), 0.0);
    }

    /// The yaw read back from a level facing is the yaw to the tables' step, and the pitch the
    /// pitch.
    #[test]
    fn the_facing_reads_back() {
        let (yaw, pitch) = read_back(0.7, -0.3);
        assert!((yaw - 0.7).abs() < 1.0e-2, "{yaw}");
        assert!((pitch.store() + 0.3).abs() < 1.0e-2, "{}", pitch.store());
    }

    /// The fixture with an airplane class (unit class 3) and its index.
    fn airfield() -> (crate::world::tests::Fixture, u16) {
        let mut fixture = crate::world::tests::Fixture::new();
        let airplane = crate::classes::Class {
            unit_class: 3,
            maximum_velocity: 2.0,
            acceleration: 1.0,
            angular_acceleration: 1.5,
            maximum_angular_velocity: 1.0,
            flight: crate::flight::Build {
                height: 3.0,
                bank: 0.5,
                ..crate::flight::Build::default()
            },
            ..fixture.classes[1]
        };
        fixture.classes.push(airplane);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture, class)
    }

    /// An airplane shot down at height 3 while turning right: its crash starts with the roll it
    /// showed and the roll rate its yaw rate; it noses down to the dive, rolls faster, speeds up
    /// to its top speed and flies on without turning, until below the flat ground its speed is
    /// 0, which ends its dying: it rots with physics action 6.
    #[test]
    fn an_airplane_dives_rolling_to_the_ground() {
        let (mut fixture, class) = airfield();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let plane = world.unit_mut(index);
        (plane.z, plane.speed, plane.yaw_rate, plane.yaw) = (3.0, 1.0, 0.5, 0.0);
        let alive = *world.unit(id).unwrap();
        let shown = crate::flight::shown_attitude(&alive, world.class_of(&alive));
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let dying = *world.unit(id).unwrap();
        assert_eq!(dying.physics, Physics::Crash, "physics action 2");
        assert_eq!(crash_roll(&dying), shown.1, "the roll it showed");
        assert_eq!(dying.waypoint_heights[ROLL_RATE], 0.5, "the roll rate its yaw rate");
        let mut ticks = 0u32;
        while world.unit(id).unwrap().action == crate::death::DYING && ticks < 400 {
            world.body_turn(index);
            ticks += 1;
        }
        let landed = *world.unit(id).unwrap();
        assert!(ticks > 2 && ticks < 400, "it falls for a while: {ticks} ticks");
        assert!(landed.z < 0.0, "below the flat ground");
        assert_eq!(landed.speed, 0.0, "stopped");
        assert_eq!(landed.physics, Physics::Hold, "rotting holds");
        assert_eq!(landed.action, crate::death::RESOURCES_ROTTING);
        assert!(landed.attitude.pitch < -1.0, "nose down: {}", landed.attitude.pitch);
        assert!(landed.waypoint_heights[ROLL] > shown.1, "rolled on");
        assert!(landed.yaw.abs() < 1.0e-2, "no turn: {}", landed.yaw);
        assert!(landed.y > 9.0 && (landed.x - 8.5).abs() < 0.05, "flew on ahead");
    }

    /// A bird (an air animal, unit class 28) shot at height 3 while turning falls as the
    /// airplane does (`EEUCAirAnimal::EnterAction` 005fa9f2's Dying entry, its model's slot 12
    /// calling `UpdateCrash` 0054b540): physics action 2, the airplane's shown roll and its yaw
    /// rate as the roll rate; it noses down and flies on until below the ground its speed is
    /// 0, which ends its dying (`EEUCAirAnimal::EvaluateCondition` 005faefd).
    #[test]
    fn a_dying_bird_falls_as_an_airplane_does() {
        let (mut fixture, airplane) = airfield();
        let bird =
            crate::classes::Class { unit_class: 28, ..fixture.classes[usize::from(airplane)] };
        fixture.classes.push(bird);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(5);
        let id = world.spawn(0, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let animal = world.unit_mut(index);
        (animal.z, animal.speed, animal.yaw_rate, animal.yaw) = (3.0, 1.0, 0.5, 0.0);
        let alive = *world.unit(id).unwrap();
        let shown = crate::flight::shown_attitude(&alive, world.class_of(&alive));
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let dying = *world.unit(id).unwrap();
        assert_eq!(dying.physics, Physics::Crash, "physics action 2");
        assert_eq!(crash_roll(&dying), shown.1, "the roll it showed");
        assert_eq!(dying.waypoint_heights[ROLL_RATE], 0.5, "the roll rate its yaw rate");
        let mut ticks = 0u32;
        while world.unit(id).unwrap().action == crate::death::DYING && ticks < 400 {
            world.body_turn(index);
            ticks += 1;
        }
        let landed = *world.unit(id).unwrap();
        assert!(ticks > 2 && ticks < 400, "it falls for a while: {ticks} ticks");
        assert!(landed.z < 0.0, "below the flat ground");
        assert_eq!(landed.speed, 0.0, "stopped");
        assert_eq!(landed.action, crate::death::RESOURCES_ROTTING);
        assert!(landed.y > 9.0, "flew on ahead");
    }

    /// An idle airplane (physics action 3) slows and stops turning where it is: its place and
    /// facing stay, its pitch rate is 0, and it keeps the roll it flew with though its turn
    /// decays (0054bf25 commits the transformation loaded), until it flies on.
    #[test]
    fn an_idle_airplane_slows_in_place() {
        let (mut fixture, class) = airfield();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let plane = world.unit_mut(index);
        (plane.z, plane.speed, plane.yaw_rate, plane.yaw) = (3.0, 1.0, 0.5, 0.25);
        plane.attitude.pitch_rate = 0.2;
        // Its last step flew it, so it no longer stands as it was placed.
        plane.held_tilt = None;
        let before = *world.unit(id).unwrap();
        let flown = crate::flight::shown_attitude(&before, world.class_of(&before));
        world.airplane_stop(index);
        let after = *world.unit(id).unwrap();
        let shown = crate::flight::shown_attitude(&after, world.class_of(&after));
        assert!(flown.1 != 0.0, "it was banked");
        assert_eq!(shown, flown, "and stays so");
        assert_eq!(after.speed, (X87::load(1.0) - X87::load(1.0) * DT).store(), "slower");
        assert_eq!(after.yaw_rate, stop_yaw_rate(0.5, 1.5, DT), "turning less");
        assert_eq!(after.attitude.pitch_rate, 0.0);
        assert_eq!((after.x, after.y, after.z, after.yaw), (8.5, 8.5, 3.0, 0.25), "in place");
    }

    /// Seeded rates through the three pure steps: the dive never lowers the pitch rate except
    /// toward its floor, holds it at minus the top rate and the pitch at the dive's limit;
    /// the roll is its own mirror (a left turn is a right turn negated, to the bit) and its
    /// rate stays within four times the top once it started inside; the stop's yaw rate never
    /// grows, never changes sign, mirrors, and reaches 0 within the steps its size needs.
    #[test]
    fn seeded_rates_stay_inside_their_holds() {
        let mut rng = crate::seeded::Seeded::new(1200);
        for case in 0..400 {
            let acceleration = rng.float(0.0, 4.0);
            let top = rng.float(0.25, 3.0);
            let rate = rng.float(-3.0, 3.0);
            let read = X87::load(rng.float(-1.57, 1.57));
            let (new_rate, pitch) = dive(rate, read, (acceleration, top), DT);
            assert!(pitch >= DIVE_MAX, "case {case}");
            assert!(new_rate >= -top || new_rate >= rate, "case {case}: held at the top");
            assert!(new_rate <= rate || new_rate == -top, "case {case}: only lowers");
            let angle = rng.float(-3.0, 3.0);
            let roll_rate = rng.float(-4.0 * top, 4.0 * top);
            let yaw_rate = rng.float(0.0625, 2.0);
            let right = roll((angle, roll_rate), yaw_rate, (acceleration, top), DT);
            let left = roll((-angle, -roll_rate), -yaw_rate, (acceleration, top), DT);
            assert_eq!((right.0, right.1), (-left.0, -left.1), "case {case}: a mirror");
            assert!(right.1.abs() <= 4.0 * top + 1.0e-4, "case {case}: held to four times the top");
            let spin = rng.float(-3.0, 3.0);
            let stopped = stop_yaw_rate(spin, acceleration, DT);
            assert!(stopped.abs() <= spin.abs(), "case {case}");
            assert_eq!(stop_yaw_rate(-spin, acceleration, DT), -stopped, "case {case}: mirror");
            let mut rate = spin;
            let steps =
                if acceleration > 0.0 { (spin.abs() / (acceleration * DT)) as u32 + 2 } else { 0 };
            for _ in 0..steps {
                rate = stop_yaw_rate(rate, acceleration, DT);
            }
            assert!(acceleration == 0.0 || rate == 0.0, "case {case}: {rate} left");
        }
    }

    /// Seeded airplanes shot down at random heights, speeds and turns: each crash begins on
    /// physics action 2 with no waypoints, never exceeds its top speed, never dives steeper
    /// than straight down, and ends (its speed 0, rotting) within 600 ticks; the same seed
    /// gives the same end.
    #[test]
    fn seeded_crashes_end_and_obey_their_holds() {
        let run = |seed: u64| {
            let mut rng = crate::seeded::Seeded::new(seed + 1300);
            let (mut fixture, class) = airfield();
            let mut world = fixture.world(5);
            let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let plane = world.unit_mut(index);
            plane.z = rng.float(0.5, 6.0);
            plane.speed = rng.float(0.0, 2.0);
            plane.yaw_rate = rng.float(-1.0, 1.0);
            plane.yaw = rng.float(-3.0, 3.0);
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let mut ticks = 0u32;
            while world.unit(id).unwrap().action == crate::death::DYING && ticks < 600 {
                world.body_turn(index);
                let now = *world.unit(id).unwrap();
                assert!(now.speed <= 2.0 + 1.0e-4 && now.speed >= 0.0, "seed {seed} tick {ticks}");
                assert!(now.attitude.pitch >= crate::crash::DIVE, "seed {seed} tick {ticks}");
                ticks += 1;
            }
            let end = *world.unit(id).unwrap();
            assert!(ticks < 600, "seed {seed}: it lands");
            assert_eq!(end.speed, 0.0, "seed {seed}");
            (ticks, end.x.to_bits(), end.y.to_bits(), end.z.to_bits())
        };
        for seed in 0..12 {
            assert_eq!(run(seed), run(seed), "seed {seed}: repeatable");
        }
    }
}
