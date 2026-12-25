//! Sea animals swimming (`notes/movement.md` 6.4): the step of the sea animal's physics model
//! (`EEPMSeaAnimal`, vtable 0082cc5c), read from the disassembly. The sharks and dolphins (unit
//! class 27) swim their waypoints in three dimensions at the heights their class gives each
//! point (`EEUCSeaAnimal::SetPathHeights_006083b2`, `crate::path_hooks`), with no collision.
//!
//! **The step** (`EEPMSeaAnimal::UpdateMovement` 00550ab2, slot 1, run by physics action 0
//! whether or not a waypoint is left):
//!
//! 1. The transformation is set from the orientation kept (`+0x188`: yaw, pitch, roll 0).
//! 2. With no waypoint, the target is one tile along its forward column at the cruise height
//!    (`+0x210`), and the distance the 3D distance to it. Otherwise the target is the next
//!    waypoint at its height, the distance `GE3DPoint::DistanceTo` (stored, compared unrounded
//!    with 0.05); within it the unit stands on the waypoint for the step and the distance is 0.
//! 3. The yaw: slot 7 (`00550f41`) with the steering order `+0x268`, which no sea animal's code
//!    changes from the 5 every unit starts with (`005ed086`), so the base turn controller
//!    (`UpdateYaw` 005484d9) from the heading read back through the pitch.
//! 4. The pitch: slot 5 (`GetTargetPitch` 005481a6), as an airplane's (`crate::airplane`).
//! 5. The rates (`+0x17c`) and the orientation (`+0x188`) are kept, the speed taken (slot 8,
//!    [`World::swim_speed`]) and set, and the unit moved by `speed·dt` along its pitched forward
//!    column, committed on the map or off it (`0063854f`, `crate::off_map`).
//! 6. The transformation shows the shown pitch (slot 22, 00551039: the pitch, as no sea animal
//!    is ever in an airplane's descent) and roll (slot 23, `GetShownRoll` 0055108f), which the
//!    view reads (`crate::flight::shown_attitude`).
//! 7. Arrival (`+0x33f`) is the class's slot 34 (006089fc, shared with the submarines): stopped
//!    (order code 8), or within 0.05 of the waypoint, or within the collision radius (`+0x244`)
//!    when on the waypoint's tile with another waypoint after it or a location goal leading on
//!    ([`crate::motion::leads_on`]); the distance is the one measured before the step and the
//!    tile the one committed.
//! 8. Rising through the surface from above it (the height before the step above 0, after at
//!    or below it) leaves graphic effect 13 at the point on the water (`FUN_004fb842`): a
//!    splash, for the view **[gap: not shown]**.
//!
//! **The speed** (`EEPMSeaAnimal::UpdateSpeed` 00550e0e, `GetSpeedChange` 0055110b): the base
//! controller's choice and change (`crate::motion`), with the top speed and acceleration each
//! doubled, or more, by depth: in the choice, with two waypoints or more, when the next waypoint
//! is above the surface by `(h − z)·1.15`, else when the unit is above 0.015 by
//! `(z − 1.15)·1.05`; in the change, only when the waypoint is above the surface and the unit
//! below 0.3, by `(h − z)·1.15`. A factor of 1 or less counts as 1, and the scale is twice it.
//! The stopping distance takes the unscaled reciprocal of the acceleration and the scaled
//! acceleration. A class slowed by slopes (`class+0x488` below 1) samples the ground along the
//! forward column of the transformation it holds, the last step's with its shown pitch (or the
//! level one a stop or turn left), not along the facing the step has just found.

use crate::motion::{Throttle, leads_on, speed_change, turn_throttle};
use crate::scalar::{X87, atan2};
use crate::units::Unit;
use crate::world::World;

/// The sea animals' unit class (`EEUCSeaAnimal`, vtable 00832354; `EEPMSeaAnimal`).
pub(crate) const SEA_ANIMAL: i32 = 27;
/// Within this a waypoint is reached, and stood on for the step (`DAT_00825508`).
const NEAR: f32 = 0.05;
/// The choice's depth factors (`DAT_00826c90` 1.15, `DAT_0082b490` 1.05), the height a unit
/// with no waypoint above the surface must pass for the second (`DAT_0082d0d8`, 0.015), and the
/// height under which the change scales (`DAT_008254e8`, 0.3).
const DEPTH_SCALE: f32 = f32::from_bits(0x3f93_3333);
const HIGH_SCALE: f32 = f32::from_bits(0x3f86_6666);
const HIGH_FROM: f32 = f32::from_bits(0x3c75_c28f);
const CHANGE_BELOW: f32 = f32::from_bits(0x3e99_999a);
/// The heading error past which the speed controller slows for the turn (`DAT_0082c5c0`,
/// `DAT_0082b668`: ∓π/4).
const SHARP: f32 = f32::from_bits(0x3f49_0fdb);
/// The turn's displacement reaches at most this far (`DAT_00824ad0`).
const HALF: f32 = 0.5;

const _: () = assert!(DEPTH_SCALE > 1.0 && HIGH_SCALE > 1.0, "factors that grow");
const _: () = assert!(HIGH_FROM > 0.0 && CHANGE_BELOW > HIGH_FROM, "heights above the surface");
const _: () = assert!(SHARP > 0.78 && SHARP < 0.79, "a quarter of π");

/// Whether units of `unit_class` swim as sea animals do.
pub(crate) fn swims(unit_class: i32) -> bool {
    unit_class == SEA_ANIMAL
}

/// The depth scale (twice the factor, the factor at least 1) applied to `(top, accel)`, each
/// product on the stack and stored; `factor` the unrounded factor, or `None` for no scaling.
fn scaled((top, accel): (f32, f32), factor: Option<X87>) -> (f32, f32) {
    let Some(factor) = factor else { return (top, accel) };
    let factor = if factor > 1.0 { factor } else { X87::load(1.0) };
    let twice = factor + factor;
    let scaled = ((twice * top).store(), (twice * accel).store());
    assert!(scaled.0 >= top || top < 0.0, "never slower");
    assert!(scaled.1 >= accel || accel < 0.0, "never slower to speed up");
    scaled
}

/// The braking distance as `GetSpeedChange` (0055110b) takes it: `k = (1/a)·ticks·speed`
/// stored from the unscaled reciprocal `inverse`, then `((k + 1)·k·0.5)·(dt·dt)·a` on the stack
/// with the scaled `accel`, stored, and none when the unrounded value is under 1e-4.
fn stopping(speed: f32, (inverse, accel): (f32, f32), step: &crate::time::Step) -> f32 {
    assert!(speed >= 0.0 && accel > 0.0, "a moving class's speed and acceleration");
    let ticks = (X87::load(inverse) * step.ticks_per_second * speed).store();
    let dt = step.seconds;
    let distance = (X87::load(ticks) + 1.0) * ticks * HALF * (X87::load(dt) * dt) * accel;
    assert!(ticks >= 0.0 && distance >= 0.0, "braking takes time and distance");
    if distance >= crate::motion::STOPPING_MIN { distance.store() } else { 0.0 }
}

impl World<'_> {
    /// One tick of a sea animal's swim (module docs, `EEPMSeaAnimal::UpdateMovement` 00550ab2).
    pub(crate) fn swim_step(&mut self, index: u32) {
        // The transformation is set from the kept orientation, which a stop or turn left
        // (`crate::submerged`).
        let held = self.units()[crate::map::index(index)];
        // The slope is sampled along the transformation the unit still holds (`+0x130`, read at
        // 0055130b's call of `TerrainTiltAngleAlongY_0051216a`), which the step commits last.
        let sloped = self.class_of(&held).slope_sensitivity < 1.0;
        let climb = sloped.then(|| self.climb(&held));
        if let Some(kept) = held.kept_yaw {
            let unit = self.unit_mut(index);
            (unit.yaw, unit.kept_yaw) = (kept, None);
        }
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        assert!(swims(class.unit_class), "sea animals only");
        assert!(unit.alive, "the living swim");
        let time = *self.time_step();
        let (target, distance, from) = self.swim_target(&unit);
        // The turn reads the heading back through the pitch it was kept with (005484d9).
        let facing =
            Unit { yaw: crate::motion::pitched_heading(unit.yaw, unit.attitude.pitch), ..unit };
        let (dx, dy) = (target.0 - from.0, target.1 - from.1);
        // Put on its waypoint, it turns toward `UMArcTan2(−0, 0)`, π/2, as the original does.
        let error = crate::motion::heading_error(facing.yaw, atan2(-dx, dy));
        let rates = self.rates_of(&unit);
        let instant = rates.angular_acceleration <= 0.0 || rates.max_angular_velocity <= 0.0;
        let (yaw, yaw_rate) =
            if instant { (facing.yaw + error, 0.0) } else { self.turn(&facing, error) };
        let (pitch, pitch_rate) = crate::airplane::airplane_pitch(
            &unit,
            rates.turning(),
            (from.2, target.2),
            (distance, &time),
        );
        {
            let kept = self.unit_mut(index);
            (kept.yaw_rate, kept.attitude.pitch_rate) = (yaw_rate, pitch_rate);
            (kept.yaw, kept.attitude.pitch) = (yaw, pitch);
        }
        let speed = self.swim_speed(index, (distance, error), climb);
        let ahead = crate::flight::forward_step(from, (yaw, pitch), speed, time.seconds);
        // Past the map's edge it keeps the point it swam to, on the map's nearest tile
        // (`0063854f`, `crate::off_map`).
        let z = ahead.2;
        self.relocate(index, ahead.0, ahead.1);
        let after = self.units()[crate::map::index(index)];
        let arrived = swim_arrival(&after, distance, target);
        let swum = self.unit_mut(index);
        (swum.yaw, swum.speed, swum.z, swum.arrived) = (yaw, speed, z, arrived);
        assert!(speed >= 0.0 && speed.is_finite(), "a speed");
        assert!(z.is_finite(), "a height");
    }

    /// The step's target, the distance to it (stored) and the point the step starts from: the
    /// next waypoint at its height, stood on within 0.05; with none, a tile along the forward
    /// column (`SetOrientationYPR(yaw, pitch, 0)`'s, each entry stored) at the cruise height.
    fn swim_target(&self, unit: &Unit) -> ((f32, f32, f32), f32, (f32, f32, f32)) {
        let at = (unit.x, unit.y, unit.z);
        if unit.waypoints_left() == 0 {
            let column = crate::flight::forward_offset((unit.yaw, unit.attitude.pitch), 1.0, 1.0);
            let target = (at.0 + column.0, at.1 + column.1, unit.attitude.altitude);
            let distance = crate::flight::distance(at, target).store();
            assert!(distance >= 0.0, "a length");
            return (target, distance, at);
        }
        let next = usize::from(unit.waypoint_next);
        let (tx, ty) = unit.waypoint_point(next);
        let target = (tx, ty, unit.waypoint_heights[next]);
        let root = crate::flight::distance(at, target);
        let (distance, from) = if root < NEAR { (0.0, target) } else { (root.store(), at) };
        assert!(distance >= 0.0 && distance.is_finite(), "a length");
        assert!(from.2.is_finite(), "a height");
        (target, distance, from)
    }

    /// The sea animal's new speed (`EEPMSeaAnimal::UpdateSpeed` 00550e0e with its choice,
    /// `GetSpeedChange` 0055110b; module docs), from the stored `distance` to the target and the
    /// heading `error` before the turn, the new yaw rate already kept; `climb` is the slope
    /// along the transformation held before the step, for a class slopes slow.
    fn swim_speed(&self, index: u32, (distance, error): (f32, f32), climb: Option<X87>) -> f32 {
        let unit = self.units()[crate::map::index(index)];
        let rates = self.rates_of(&unit);
        let time = *self.time_step();
        let left = unit.waypoints_left();
        let ahead = (left > 1).then(|| unit.waypoint_heights[usize::from(unit.waypoint_next)]);
        // The choice's scale (0055115a..005511ec).
        let choice = ahead.and_then(|h| {
            if h > 0.0 {
                Some((X87::load(h) - unit.z) * DEPTH_SCALE)
            } else if unit.z > HIGH_FROM {
                Some((X87::load(unit.z) - DEPTH_SCALE) * HIGH_SCALE)
            } else {
                None
            }
        });
        let (top, accel) = scaled((rates.max_velocity, rates.acceleration), choice);
        let throttle = self.swim_throttle(&unit, (top, accel), (distance, error), climb);
        // The change's own scale (00550e53..00550ecb).
        let change = ahead
            .filter(|h| *h > 0.0 && unit.z < CHANGE_BELOW)
            .map(|h| (X87::load(h) - unit.z) * DEPTH_SCALE);
        let (top, accel) = scaled((rates.max_velocity, rates.acceleration), change);
        let next =
            speed_change(throttle, (unit.speed, accel), (top, distance), left == 1, time.seconds);
        assert!(next >= 0.0 && next.is_finite(), "a speed");
        assert!(next <= top.max(unit.speed), "never past the top speed");
        next
    }

    /// `GetSpeedChange` (0055110b) on the scaled `(top, accel)`: slow for a sharp turn, brake to
    /// stop within the path left, and brake when a slope allows less than the speed.
    fn swim_throttle(
        &self,
        unit: &Unit,
        (top, accel): (f32, f32),
        (distance, error): (f32, f32),
        climb: Option<X87>,
    ) -> Throttle {
        let left = unit.waypoints_left();
        let time = *self.time_step();
        let speed = unit.speed;
        assert!(accel > 0.0 && speed >= 0.0, "a moving class");
        let mut throttle = if !(-SHARP..=SHARP).contains(&error) {
            turn_throttle(distance, unit.yaw_rate, (speed, accel), time.seconds)
        } else {
            Throttle::Accelerate
        };
        let remaining = if left < 2 { distance } else { unit.remaining_path_length() };
        let inverse = 1.0 / self.rates_of(unit).acceleration;
        if remaining <= stopping(speed, (inverse, accel), &time) {
            throttle = Throttle::Decelerate;
        }
        let sensitivity = self.class_of(unit).slope_sensitivity;
        if let Some(climb) = climb {
            let unrounded = climb * crate::motion::SIX_OVER_PI;
            let factor = if unrounded < 0.0 {
                X87::load(0.0)
            } else if unrounded > 1.0 {
                X87::load(1.0)
            } else {
                unrounded
            };
            let allowed = (X87::load(1.0) - factor * sensitivity) * top;
            if allowed < speed {
                throttle = Throttle::Decelerate;
            }
        }
        assert!(remaining >= 0.0, "a length left");
        assert!(sensitivity.is_finite(), "a class's sensitivity");
        throttle
    }
}

/// `EEUCSubmergedNaval::IsAtWaypoint` (006089fc), the sea animals' slot 34: stopped, or within
/// 0.05 of the waypoint `target`, or within the collision radius when on its tile with another
/// waypoint after it or a location goal leading on. With no waypoint the original's point is
/// (0, 0, 0), whose tile only a unit in the corner stands on.
pub(crate) fn swim_arrival(unit: &Unit, distance: f32, target: (f32, f32, f32)) -> bool {
    assert!(distance >= 0.0, "a distance");
    if unit.order_code == crate::units::ORDER_STOPPED {
        return true;
    }
    let left = unit.waypoints_left();
    let point = if left == 0 { (0.0, 0.0) } else { (target.0, target.1) };
    let tile = (crate::flight::floor_tile(point.0), crate::flight::floor_tile(point.1));
    let (x, y) = unit.tile();
    let on_tile = i64::from(x) == i64::from(tile.0) && i64::from(y) == i64::from(tile.1);
    let leads = left > 1 || leads_on(unit, false);
    let reach = if on_tile && leads { unit.collision_radius } else { NEAR };
    assert!(reach >= 0.0, "a radius");
    distance <= reach
}

#[cfg(test)]
mod tests {
    //! A sea animal laid on the fixture's map with waypoints at chosen heights, stepped once,
    //! and its speed, place and arrival compared with what 00550ab2, 00550e0e, 0055110b and
    //! 006089fc compute.
    use super::*;
    use crate::world::tests::Fixture;

    /// The fixture with a sea animal class (top speed 2, acceleration 1, turning 1 a second).
    fn sea() -> (Fixture, u16) {
        let mut fixture = Fixture::sized(20);
        let mut class = fixture.classes[1];
        class.unit_class = SEA_ANIMAL;
        (class.maximum_velocity, class.acceleration) = (2.0, 1.0);
        (class.angular_acceleration, class.maximum_angular_velocity) = (4.0, 1.0);
        class.slope_sensitivity = 1.0;
        fixture.classes.push(class);
        let sea = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture, sea)
    }

    /// A shark of class `sea` at (20.5, 20.5) facing +y at height `z`, with `path` at `heights`.
    fn shark(world: &mut World<'_>, sea: u16, z: f32, path: &[(u16, u16)], heights: &[f32]) -> u32 {
        let id = world.spawn(0, sea, 20.5, 20.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.yaw, unit.z, unit.speed, unit.yaw_rate) = (0.0, z, 0.0, 0.0);
        unit.waypoints[..path.len()].copy_from_slice(path);
        unit.waypoint_heights[..heights.len()].copy_from_slice(heights);
        (unit.waypoint_count, unit.waypoint_next) = (u8::try_from(path.len()).unwrap(), 0);
        unit.waypoint_lengths = crate::motion::path_lengths(unit);
        index
    }

    /// Straight ahead at its own depth, from rest: the base controller speeds up by `a·dt`, the
    /// step is that times `dt` along +y, and the height and pitch stay. Toward waypoints above
    /// the surface from 0.5 below it, both the choice and the change scale the acceleration by
    /// twice `(0.5 + 0.5)·1.15`, and the swim climbs.
    #[test]
    fn a_shark_swims_at_its_depth_and_faster_toward_the_surface() {
        let (mut fixture, sea) = sea();
        let mut world = fixture.world(3);
        let index = shark(&mut world, sea, -0.5, &[(20, 23), (20, 24)], &[-0.5, -0.5]);
        let dt = world.time_step().seconds;
        world.swim_step(index);
        let swum = world.units()[index as usize];
        let speed = (X87::load(dt) * 1.0 + 0.0).store();
        assert_eq!(swum.speed, speed, "a·dt from rest");
        assert_eq!(swum.y, 20.5 + speed * dt, "along +y");
        assert_eq!((swum.x, swum.z, swum.attitude.pitch), (20.5, -0.5, 0.0), "level");
        assert!(!swum.arrived, "three tiles off");
        let index = shark(&mut world, sea, -0.5, &[(20, 23), (20, 24)], &[0.5, 0.5]);
        world.swim_step(index);
        let swum = world.units()[index as usize];
        let factor = (X87::load(0.5) - -0.5) * DEPTH_SCALE;
        let accel = ((factor + factor) * 1.0).store();
        assert_eq!(swum.speed, (X87::load(dt) * accel + 0.0).store(), "twice 1.15 times");
        assert!((swum.speed - 0.115).abs() < 1.0e-6, "{}", swum.speed);
        assert!(swum.attitude.pitch > 0.0 && swum.z > -0.5, "climbing: {swum:?}");
    }

    /// The depth scales (0055110b, 00550e0e): none below 1, twice the factor past it.
    #[test]
    fn the_depth_scale_is_twice_a_factor_of_at_least_one() {
        assert_eq!(scaled((2.0, 1.0), None), (2.0, 1.0), "no scaling");
        assert_eq!(scaled((2.0, 1.0), Some(X87::load(0.25))), (4.0, 2.0), "at least 1");
        assert_eq!(scaled((2.0, 1.0), Some(X87::load(1.5))), (6.0, 3.0), "twice 1.5");
    }

    /// 006089fc: within 0.05 of the waypoint; within the collision radius on its tile with a
    /// waypoint after it, not on the last; and stopped, whatever the distance.
    #[test]
    fn a_shark_arrives_near_or_within_its_radius_on_the_tile() {
        let (mut fixture, sea) = sea();
        let mut world = fixture.world(3);
        let index = shark(&mut world, sea, -0.5, &[(20, 20), (20, 21)], &[-0.5, -0.5]);
        let mut unit = world.units()[index as usize];
        unit.collision_radius = 0.4;
        let target = (20.5, 20.5, -0.5);
        assert!(swim_arrival(&unit, 0.04, target), "within 0.05");
        assert!(swim_arrival(&unit, 0.3, target), "within the radius, more to come");
        assert!(!swim_arrival(&unit, 0.45, target), "past the radius");
        unit.waypoint_count = 1;
        assert!(!swim_arrival(&unit, 0.3, target), "the last waypoint is strict");
        unit.order_code = crate::units::ORDER_STOPPED;
        assert!(swim_arrival(&unit, 5.0, target), "stopped");
    }

    /// The slope that slows a swim is the one along the transformation the animal still holds
    /// (0055110b reads `+0x130`, which 00550ab2 commits last): on ground rising along +y and a
    /// class of sensitivity 0.5, a shark whose swim turns back from facing down the slope is not
    /// slowed though its step faces no less uphill, and one held level facing up it is, whatever
    /// yaw its swim keeps.
    #[test]
    fn a_shark_is_slowed_by_the_slope_it_held() {
        let (mut fixture, sea) = sea();
        fixture.classes[usize::from(sea)].slope_sensitivity = 0.5;
        let mut world = fixture.world(3);
        let row = world.map().side() + 1;
        for at in 0..row * row {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let height = (at / row) as f32 * 0.5;
            assert!(world.map_mut().restore_height(at, height));
        }
        let swim = |world: &mut World<'_>, shown: f32, kept: f32| {
            let index = shark(world, sea, -0.5, &[(20, 23), (20, 24)], &[-0.5, -0.5]);
            let unit = world.unit_mut(index);
            (unit.speed, unit.yaw, unit.kept_yaw) = (1.8, shown, Some(kept));
            world.swim_step(index);
            world.units()[index as usize].speed
        };
        let up = swim(&mut world, 0.0, crate::scalar::PI);
        let down = swim(&mut world, crate::scalar::PI, 0.0);
        assert!(up < 1.8, "held facing up the slope it slows: {up}");
        assert!(down > 1.8, "held facing down it, it does not: {down}");
    }

    /// A shark with no waypoint beside the map's edge swims on past it (`0063854f`): it keeps the
    /// point and stands on the map's nearest tile, and its stop out there leaves it in place.
    #[test]
    fn a_shark_swims_off_the_map() {
        let (mut fixture, sea) = sea();
        let mut world = fixture.world(3);
        let side = world.map().side();
        let row = (0..side).rev().find(|&y| world.map().tile(20, y).is_some()).unwrap();
        let index = shark(&mut world, sea, -0.5, &[], &[]);
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let edge = row as f32 + 0.99;
        world.relocate(index, 20.5, edge);
        let unit = world.unit_mut(index);
        (unit.speed, unit.attitude.altitude) = (2.0, -0.5);
        world.swim_step(index);
        let swum = world.units()[index as usize];
        assert!(swum.y > edge + 0.01, "past the edge: {swum:?}");
        let tile = swum.off_map.expect("off the map");
        assert!(world.map().tile(u32::from(tile.0), u32::from(tile.1)).is_some(), "on it");
        world.unit_mut(index).physics = crate::behavior::physics::Physics::Stop;
        assert!(world.sea_physics(index), "the stop");
        let stopped = world.units()[index as usize];
        assert_eq!((stopped.x, stopped.y), (swum.x, swum.y), "no tile lets it drift");
    }

    /// With no waypoint the swim goes on along its facing toward the cruise height (00550bd6).
    #[test]
    fn a_shark_with_no_waypoint_swims_on() {
        let (mut fixture, sea) = sea();
        let mut world = fixture.world(3);
        let index = shark(&mut world, sea, -0.5, &[], &[]);
        world.unit_mut(index).attitude.altitude = -0.5;
        world.swim_step(index);
        let swum = world.units()[index as usize];
        assert!(swum.speed > 0.0 && swum.y > 20.5, "on along +y: {swum:?}");
        assert_eq!(swum.x, 20.5, "straight");
    }
}
