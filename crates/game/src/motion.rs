//! A scripted unit's movement along its waypoints, as `EEPMLand::UpdateMovement` moves it
//! (`notes/movement.md` 1.3 to 1.6): turn toward the waypoint under an angular controller,
//! speed up or slow down under a speed controller, step along the facing, and say when the
//! waypoint is reached. Explicit Euler at the tick's `dt`; speeds in tiles per second, angles
//! in radians. Yaw 0 faces +y, and a positive yaw turns toward −x.
//!
//! A class without an acceleration or an angular speed in the data moves as before turning was
//! ported: at top speed, facing its way at once. A land unit climbing a slope brakes down to
//! the speed its class's slope sensitivity allows; the ground's tilt is not otherwise kept (the
//! port has no unit height). Soft collision follows the move (`crate::collision`); ships
//! collide, and helicopters and airplanes fly, by their own models (`crate::physics`).

use crate::physics::{Model, Step};
use crate::scalar::{X87, atan2, cos, sin};
use crate::units::ORDER_STOPPED;
use crate::world::World;

use crate::time::Step as TimeStep;

/// The standard step's `dt`, for the tests.
#[cfg(test)]
const DT: f32 = TimeStep::STANDARD.seconds;
const PI: f32 = core::f32::consts::PI;
/// Distances below this count as zero (`DAT_00825508`).
pub(crate) const NEAR: f32 = 0.05;
/// Speeds below this stop (`EEPhysicsModel::virtual_8`).
const STOPPED: f32 = 0.005;
/// A whole turn (`DAT_00828018`), twice the engine's π exactly.
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
/// Stopping distances below this are none (`DAT_00827ac0`).
pub(crate) const STOPPING_MIN: f32 = f32::from_bits(0x38d1_b717);
/// How far ahead a sharp turn looks at most, half a tile (`DAT_00824ad0`).
const TURN_REACH: f32 = 0.5;
/// Six over π, the slope's share of the slowing per radian (`DAT_0082d008`).
pub(crate) const SIX_OVER_PI: f32 = f32::from_bits(0x3ff4_7645);

const _: () = assert!(TWO_PI == 2.0 * PI, "the doubling is exact");
const _: () = assert!(STOPPING_MIN > 0.0);

/// What the speed controller does this tick (`EEPhysicsModel::virtual_9`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Throttle {
    Hold,
    Accelerate,
    Decelerate,
}

/// The heading error wrapped into `[-π, π]` by one turn either way, as the original wraps it.
/// Only errors are wrapped: the yaw a turn comes to goes to `SetOrientationYPR` as summed, even
/// past a half turn (005484cd, 00548a30, 0054b24c), and is kept so, since the wrapped angle
/// picks another sine entry for about 6 in 10,000 of those (`notes/movement.md` 1.3).
pub(crate) fn wrap(angle: f32) -> f32 {
    assert!(angle.is_finite());
    let wrapped = if angle > PI {
        angle - 2.0 * PI
    } else if angle < -PI {
        angle + 2.0 * PI
    } else {
        angle
    };
    assert!(wrapped.is_finite());
    wrapped
}

/// The heading error from `current` to `desired` (`Turn_00548266` without its facing flag,
/// 005482a8): the difference on the stack, wrapped by one turn either way, stored once. An
/// order's facing can be any number of turns away: one is taken off, as the original does, and
/// the unit goes on turning after the rest.
pub(crate) fn heading_error(current: f32, desired: f32) -> f32 {
    assert!(current.is_finite() && desired.is_finite(), "headings are finite");
    let error = wrapped(X87::load(desired) - current);
    let near = current.abs().max(desired.abs()) <= PI;
    assert!(!near || error.abs() <= PI, "within half a turn of the engine's π");
    error
}

/// An unrounded heading difference wrapped into `[−π, π]` by one turn, compared unrounded and
/// stored once, as `Turn_00548266` wraps the error (005482ae, 00548318).
pub(crate) fn wrapped(difference: X87) -> f32 {
    assert!(difference.double().is_finite(), "a difference of headings");
    let wrapped = if difference < -PI {
        difference + TWO_PI
    } else if difference > PI {
        difference - TWO_PI
    } else {
        difference
    };
    let error = wrapped.store();
    assert!(error.is_finite());
    error
}

/// The distance a unit covers braking from `speed` at `acceleration` to zero
/// (`EEPhysicsModel::virtual_9` 00548645), the discrete sum of the braking steps: with
/// `k = (1/a)·ticks·speed` stored, `((k + 1)·k·0.5)·(dt·dt)·a` on the stack, stored, and none
/// when the unrounded value is under 1e-4. `1/a` is the class's stored reciprocal (`+0xc4`).
fn stopping(speed: f32, acceleration: f32, step: &TimeStep) -> f32 {
    let (dt, ticks_per_second) = (step.seconds, step.ticks_per_second);
    assert!(speed >= 0.0 && acceleration > 0.0, "a moving class's speed and acceleration");
    let ticks = (X87::load(1.0 / acceleration) * ticks_per_second * speed).store();
    let distance = (X87::load(ticks) + 1.0) * ticks * 0.5 * (X87::load(dt) * dt) * acceleration;
    assert!(ticks >= 0.0 && distance >= 0.0, "braking takes time and distance");
    if distance >= STOPPING_MIN { distance.store() } else { 0.0 }
}

/// [`stopping`] as a helicopter takes it (`EEPMHelicopter::GetSpeedChange` 0054cb74): the same
/// sum with `k` left on the stack, and the floor tested on the stored distance.
fn hover_stopping(speed: f32, acceleration: f32, step: &TimeStep) -> f32 {
    let (dt, ticks_per_second) = (step.seconds, step.ticks_per_second);
    assert!(speed >= 0.0 && acceleration > 0.0, "a moving class's speed and acceleration");
    let ticks = X87::load(1.0 / acceleration) * ticks_per_second * speed;
    let distance = (ticks + 1.0) * ticks * 0.5 * (X87::load(dt) * dt) * acceleration;
    let stored = distance.store();
    assert!(stored >= 0.0 && stored.is_finite(), "braking takes distance");
    if stored < STOPPING_MIN { 0.0 } else { stored }
}

/// The angle a unit turns through braking its yaw `rate` at `acceleration` to zero
/// (`EEPhysicsModel::virtual_10` 0054880e): the same sum as [`stopping`], `k` stored from the
/// class's stored reciprocal (`+0xc8`), the rest unrounded and never floored, for the caller
/// to compare with the error.
pub(crate) fn turn_stopping(rate: f32, acceleration: f32, step: &TimeStep) -> X87 {
    let (dt, ticks_per_second) = (step.seconds, step.ticks_per_second);
    assert!(rate.is_finite() && acceleration > 0.0, "a turning class's rate and acceleration");
    let ticks = (X87::load(1.0 / acceleration) * ticks_per_second * rate.abs()).store();
    let tail = X87::load(acceleration) * (X87::load(dt) * dt);
    let angle = (X87::load(ticks) + 1.0) * ticks * 0.5 * tail;
    assert!(angle >= 0.0, "an angle to brake through");
    angle
}

/// The yaw rate after one tick of the turn controller (`Turn_00548266` 005483f4): accelerating,
/// `a·dt` added toward the error's side and held only on that side to the top rate; braking,
/// `a·dt` taken off toward zero, zero once it would cross. Returned unrounded.
fn turn_rate(
    rate: f32,
    (acceleration, top): (f32, f32),
    (accelerate, error): (bool, f32),
    dt: f32,
) -> X87 {
    assert!(rate.is_finite() && top >= 0.0, "a turning class");
    let change = X87::load(acceleration) * dt;
    let next = if accelerate && error >= 0.0 {
        let faster = change + rate;
        if faster > top { X87::load(top) } else { faster }
    } else if accelerate {
        let faster = rate - change;
        if faster < -top { X87::load(-top) } else { faster }
    } else if rate >= 0.0 {
        let slower = rate - change;
        if slower >= 0.0 { slower } else { X87::load(0.0) }
    } else {
        let slower = change + rate;
        if slower <= 0.0 { slower } else { X87::load(0.0) }
    };
    assert!(next.double().is_finite(), "a rate");
    assert!(accelerate || next.abs() <= X87::load(rate).abs(), "braking never speeds the turn");
    next
}

impl World<'_> {
    /// One tick of movement toward the unit's next waypoint (physics action 0).
    pub(crate) fn steer(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        // A sea animal swims whether or not a waypoint is left (`RunPhysicsAction` 00549f82
        // runs slot 1 with no test; `crate::swimming`).
        if crate::swimming::swims(class.unit_class) {
            self.swim_step(index);
            return;
        }
        // A step asks nothing of the arrival flag (`RunPhysicsAction` 00549f82 runs slot 1 for
        // physics action 0 as it is); only a unit no script drives stops by it **[port]**.
        let model = crate::physics::model(class.unit_class);
        // A helicopter's step runs with no waypoint left too (0054c2b5; `crate::flight`).
        let hovers = model == Model::Helicopter && unit.action != 0;
        if (unit.arrived && unit.action == 0) || (unit.waypoints_left() == 0 && !hovers) {
            return;
        }
        // A submarine walks by the submerged naval model (`crate::submerged`).
        if class.unit_class == crate::submerged::SUBMARINE {
            self.submarine_step(index);
            return;
        }
        // An air animal flies its waypoints as an airplane does (`EEPMAirAnimal::UpdateMovement`
        // 0054a5ae).
        if crate::physics::airborne(class.unit_class) {
            let arrived = self.fly_step(index);
            self.unit_mut(index).arrived = arrived;
            return;
        }
        // Helicopters climb and descend to their cruise altitude (`crate::flight`).
        if model == Model::Helicopter {
            self.hover_step(index);
            return;
        }
        let (wx, wy) = unit.waypoints[usize::from(unit.waypoint_next)];
        // The waypoint's point: its tile's centre, or the goal's exact point once snapped.
        let (tx, ty) = unit.waypoint_point(usize::from(unit.waypoint_next));
        let (dx, dy) = (tx - unit.x, ty - unit.y);
        let root = waypoint_distance((unit.x, unit.y), (tx, ty));
        let mut distance = root.store();
        if root < NEAR {
            distance = 0.0;
        }
        // The rates are the getters' (`crate::active_groups`): a formation's, or the unit's.
        let rates = self.rates_of(&unit);
        let instant = rates.acceleration <= 0.0 || rates.max_angular_velocity <= 0.0;
        // The turn starts from the facing read back from the transformation, not the yaw last
        // set (`FUN_005484d9`), and the new yaw is that plus the step.
        let facing = crate::units::Unit { yaw: self.held_heading(&unit), ..unit };
        // The turn takes the way to the point itself, whatever the distance was counted as:
        // within 0.05, and past the point, it still turns to it (0054d8b6).
        let error = heading_error(facing.yaw, atan2(-dx, dy));
        assert!(error.is_finite(), "positions and facings are finite");
        let (yaw, yaw_rate) =
            if instant { (facing.yaw + error, 0.0) } else { self.turn(&facing, error) };
        let last = unit.waypoints_left() == 1;
        let speed = if instant {
            rates.max_velocity.min(distance / self.time_step().seconds)
        } else {
            // The turn has stored its new rate on the unit (`+0x17c`, 0054d863) before the
            // speed controller runs, and hands it the error measured before the turn
            // (`Turn_00548266` stores the wrapped error at 005484bf, not what is left of it).
            self.throttle(index, (error, yaw_rate), distance, last)
        };
        // The arrival test (class slot 34, called at 0054da55) reads the distance measured
        // before the step and the tile the unit stood on, which the step commits only after
        // it (`FUN_005f043b`).
        let on_tile = unit.tile() == (u32::from(wx), u32::from(wy));
        let step = crate::physics::step_components(yaw, speed, self.time_step().seconds);
        let (nx, ny) = (unit.x + step.0, unit.y + step.1);
        let abandoned = self.place(index, model, (step, (nx, ny)), (wx, wy));
        assert!(!abandoned || model == Model::Naval, "only ships give waypoints up");
        // The test reads the order code as the step's static collision left it (class slot 21 at
        // 0054d975 on land, 0054ec7f at sea, before slot 34), and answers at once only for 8: a
        // waypoint given up in this step (code 2, `SetWaypointBlocker`) is not reached, though a
        // neighbour on it had stopped the unit there the tick before.
        let order_code = self.units()[crate::map::index(index)].order_code;
        let at = (distance, on_tile, last);
        let arrived = (order_code == ORDER_STOPPED && !abandoned)
            || step_arrival(&unit, (class.unit_class, class.inner_collision_sphere, model), at);
        let unit = self.unit_mut(index);
        (unit.yaw, unit.yaw_rate, unit.speed, unit.arrived) = (yaw, yaw_rate, speed, arrived);
        if abandoned {
            unit.order_code = crate::units::ORDER_GIVEN_UP;
        }
        // A scripted unit keeps its speed on arrival and coasts to a stop in its next physics
        // action (`EEPMLand::UpdateStop`, [`World::coast`]); an unscripted one stops here.
        if arrived && last && unit.action == 0 {
            unit.speed = 0.0;
        }
        // A ship's step ends in its hull bob (`EEPMNaval::UpdateMovement` 0054eb00, slot 2).
        if model == Model::Naval {
            self.commit_level(index);
            self.hull_bob(index);
        }
        assert!(speed >= 0.0 && speed.is_finite());
    }

    /// One tick of a land unit standing or stopping (physics actions 3 and 4,
    /// `EEPMLand::UpdateStop` 0054de35): the yaw rate decays toward zero
    /// (`DecayAngularVelocity_00548920`), the speed falls by `accel·dt` to no less than 0 and no
    /// more than the top speed, both computed on the stack and stored once, and unless both are
    /// then zero the unit turns by the rate and coasts along its facing. A unit arriving at its
    /// goal still moving drifts on (neoee-15: 0.0006 tiles after 0x02000018 went Idle).
    ///
    /// A ship stops the same way (`EEPMNaval::UpdateStop` 00550008: the speed's fall is
    /// `speed − accel·dt` with no factor of 1 and no test of a positive speed first, which gives
    /// the same value) but moves through its static collision ([`World::naval_coast`]); its hull
    /// bob follows in the physics action.
    pub(crate) fn coast(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        // Most units stand still: they leave before the unit is copied.
        if unit.speed == 0.0 && unit.yaw_rate == 0.0 {
            self.remove_bob(index);
            return;
        }
        let unit = *unit;
        let rates = self.rates_of(&unit);
        let dt = self.time_step().seconds;
        let (accel, top) = (rates.acceleration, rates.max_velocity);
        let (turn_accel, turn_top) = (rates.angular_acceleration, rates.max_angular_velocity);
        assert!(unit.speed >= 0.0 && unit.speed.is_finite(), "a speed");
        let rate = if unit.yaw_rate > 0.0 {
            let slower = X87::load(unit.yaw_rate) - X87::load(turn_accel) * dt;
            let slower = if slower < 0.0 { 0.0 } else { slower.store() };
            slower.min(turn_top)
        } else if unit.yaw_rate < 0.0 {
            let slower = X87::load(turn_accel) * dt + unit.yaw_rate;
            let slower = if slower > 0.0 { 0.0 } else { slower.store() };
            slower.max(-turn_top)
        } else {
            0.0
        };
        // From the yaw read back (`DecayAngularVelocity_00548920`), through the tilt it holds.
        let yaw = (X87::load(rate) * dt + self.held_heading(&unit)).store();
        let speed = if unit.speed <= 0.0 {
            0.0
        } else {
            let slower = X87::load(unit.speed) - X87::load(accel) * 1.0 * dt;
            let slower = if slower < 0.0 { 0.0 } else { slower.store() };
            slower.min(top)
        };
        {
            let unit = self.unit_mut(index);
            (unit.speed, unit.yaw_rate) = (speed, rate);
        }
        if speed == 0.0 && rate == 0.0 {
            self.remove_bob(index);
            return;
        }
        let step = crate::physics::step_components(yaw, speed, dt);
        let (x, y) = (unit.x + step.0, unit.y + step.1);
        // A sea animal's stop moves through its model's slot 21 as a ship's does
        // (`crate::submerged`).
        let unit_class = self.class_of(&unit).unit_class;
        if crate::physics::model(unit_class) == Model::Naval
            || crate::submerged::submerged(unit_class)
        {
            self.naval_coast(index, step, (x, y));
        } else {
            // `EEPMLand::UpdateStop` (0054de35) moves through slot 21 as the step does.
            let next = if unit.waypoints_left() > 0 {
                unit.waypoints[usize::from(unit.waypoint_next)]
            } else {
                (u16::MAX, u16::MAX)
            };
            let (x, y) = self.land_step(index, step, (x, y), next);
            self.relocate_on_grid(index, (x, y));
        }
        self.unit_mut(index).yaw = yaw;
        self.commit_level(index);
        assert!(speed <= unit.speed, "stopping never speeds up");
        assert!(rate.abs() <= unit.yaw_rate.abs(), "the turn only slows");
    }

    /// A stopping or turning ship's move to `to` (`EEPMNaval::UpdateStop`'s and
    /// `EEPMNaval::TurnTowardTarget`'s call of class slot 21,
    /// `EEPMNaval::ResolveStaticCollision` 00550300): there, slid, or the step undone; an
    /// object on its next waypoint's tile gives the waypoint up (`SetWaypointBlocker`, order
    /// code 2) and the ship is moved back by the step. With no waypoint (`GetTopWaypoint_005ec69d` answers 7) no
    /// tile is given up. A sea animal's stop and turn move the same way through its own slot 21
    /// (`EEPMSubmergedNaval::ResolveStaticCollision` 005521a8, `crate::submerged`).
    pub(crate) fn naval_coast(&mut self, index: u32, step: (f32, f32), to: (f32, f32)) {
        let unit = self.units()[crate::map::index(index)];
        let unit_class = self.class_of(&unit).unit_class;
        let naval = crate::physics::model(unit_class) == Model::Naval;
        assert!(naval || crate::submerged::submerged(unit_class), "a ship or submerged unit");
        // A tile no map has stands for "no waypoint": nothing can block it.
        let next = if unit.waypoints_left() > 0 {
            unit.waypoints[usize::from(unit.waypoint_next)]
        } else {
            (u16::MAX, u16::MAX)
        };
        let stepped = self.naval_step_along(index, step, to, next);
        assert!(
            matches!(stepped, Step::At(..)) || unit.waypoints_left() > 0,
            "only a waypoint is given up"
        );
        self.relocate_on_grid(index, stepped.point());
    }

    /// Moves the unit by `step` to its stepped point `(x, y)` as its model allows, toward the
    /// waypoint tile `next`; true when a ship gave that waypoint up. A land unit's static
    /// collision ([`World::land_step`]) gives a waypoint up by its order code alone.
    fn place(
        &mut self,
        index: u32,
        model: Model,
        (step, (x, y)): ((f32, f32), (f32, f32)),
        next: (u16, u16),
    ) -> bool {
        assert!(self.map().side() >= 1);
        assert!(x.is_finite() && y.is_finite(), "a stepped point");
        match model {
            Model::Land => {
                let point = self.land_step(index, step, (x, y), next);
                self.relocate_on_grid(index, point);
                false
            }
            // A ship given up its waypoint is still moved, back by the step (00550510); a slide
            // onto no tile leaves it where it stands, as the land step's does.
            Model::Naval => {
                let stepped = self.naval_step_along(index, step, (x, y), next);
                self.relocate_on_grid(index, stepped.point());
                matches!(stepped, Step::GivenUp(..))
            }
            Model::Helicopter | Model::Airplane => {
                let (x, y) = self.airborne_step(index, (x, y));
                self.relocate(index, x, y);
                assert_eq!(self.units()[crate::map::index(index)].y, y, "flew there");
                false
            }
        }
    }

    /// The turn controller (`Turn_00548266`) on the stored heading `error`: keep turning
    /// faster while the stopping angle is short of the error, else brake the turn. The step is
    /// the unrounded rate times `dt`, stored, but compared unrounded with the error and cut to
    /// it when past it on the error's side (a zero error cuts nothing). Returns the new yaw,
    /// the stored step plus the yaw, and the rate stored. A class without an angular acceleration
    /// keeps its rate, as the original's infinite stopping angle does.
    pub(crate) fn turn(&self, unit: &crate::units::Unit, error: f32) -> (f32, f32) {
        self.turn_at_yaw(unit, unit.yaw, error)
    }

    /// [`World::turn`] from the yaw `yaw` in place of `unit`'s own (the heading read back
    /// from its transformation), so a caller need not copy the unit to change it.
    pub(crate) fn turn_at_yaw(
        &self,
        unit: &crate::units::Unit,
        yaw: f32,
        error: f32,
    ) -> (f32, f32) {
        let rates = self.rates_of(unit);
        let (accel, top) = (rates.angular_acceleration, rates.max_angular_velocity);
        // A formation with a member that cannot turn (an iceberg) shares a top rate of 0
        // (`ComputeGroupSpeed` 005dce49), which `Turn_00548266` holds every rate to untested.
        assert!(top >= 0.0 && accel >= 0.0, "turning classes turn");
        let time = *self.time_step();
        let accelerate = accel > 0.0 && turn_stopping(unit.yaw_rate, accel, &time) < error.abs();
        let rate = turn_rate(unit.yaw_rate, (accel, top), (accelerate, error), time.seconds);
        let unrounded = rate * time.seconds;
        let mut step = unrounded.store();
        if (error < 0.0 && unrounded < error) || (error > 0.0 && unrounded > error) {
            step = error;
        }
        // A rate left above this unit's top (its group's, a moment ago or as it was saved) is
        // held only on the side it turns to, so it may stay above it on the other.
        let most = top.max(unit.yaw_rate.abs());
        assert!(rate.abs() <= most || !accelerate, "accelerating stops at the top rate");
        assert!(error == 0.0 || step.abs() <= error.abs() || step * error < 0.0, "not past it");
        (step + yaw, rate.store())
    }

    /// The speed controller (`EEPhysicsModel::virtual_8` and `virtual_9`): accelerate, hold or
    /// brake, slowing for a sharp turn and to stop on the last waypoint, from the heading
    /// `error` before this tick's turn and the yaw `rate` after it. Returns the new speed.
    pub(crate) fn throttle(
        &self,
        index: u32,
        (error, rate): (f32, f32),
        distance: f32,
        last: bool,
    ) -> f32 {
        let unit = self.units()[crate::map::index(index)];
        let rates = self.rates_of(&unit);
        let (accel, top, speed) = (rates.acceleration, rates.max_velocity, unit.speed);
        assert!(accel > 0.0 && speed >= 0.0);
        let throttle = self.speed_choice(index, (error, rate), distance, last);
        let dt = self.time_step().seconds;
        let next = speed_change(throttle, (speed, accel), (top, distance), last, dt);
        assert!(next >= 0.0 && next <= top.max(speed) + 1.0e-3);
        next
    }

    /// The choice [`World::throttle`] makes (`EEPhysicsModel::GetSpeedChange` 00548645, the
    /// helicopter's 0054cb74), which an airplane takes while it taxies (0054b3df). `last` when
    /// fewer than two waypoints are left: the path still to go is then `distance`.
    pub(crate) fn speed_choice(
        &self,
        index: u32,
        (error, rate): (f32, f32),
        distance: f32,
        last: bool,
    ) -> Throttle {
        let unit = self.units()[crate::map::index(index)];
        let rates = self.rates_of(&unit);
        let (accel, top, speed) = (rates.acceleration, rates.max_velocity, unit.speed);
        assert!(accel > 0.0 && speed >= 0.0, "a moving class's speed and acceleration");
        assert!(distance >= 0.0 && error.is_finite(), "a way to go");
        let time = *self.time_step();
        // A helicopter's own slot 9 turns and brakes by its own sums and reads no slope.
        let hovers = crate::physics::model(self.class_of(&unit).unit_class) == Model::Helicopter;
        let mut throttle = if error.abs() <= PI / 4.0 {
            Throttle::Accelerate
        } else if hovers {
            displacement_throttle(distance, rate, (speed, accel), time.seconds)
        } else {
            turn_throttle(distance, rate, (speed, accel), time.seconds)
        };
        let brake = if hovers {
            hover_stopping(speed, accel, &time)
        } else {
            stopping(speed, accel, &time)
        };
        if self.remaining(index, distance, last) <= brake {
            throttle = Throttle::Decelerate;
        }
        if !hovers && self.slowed_by_slope(&unit, top) {
            throttle = Throttle::Decelerate;
        }
        throttle
    }

    /// Whether a unit climbing a slope goes faster than the slope allows
    /// (`EEPhysicsModel::GetSpeedChange` 00548645, the slot 9 of land units, ships and
    /// submarines, and a taxiing airplane's choice): for a class whose slope sensitivity is below 1, the climb's angle times
    /// `6/π`, held to `[0, 1]` (none downhill), takes that share of the sensitivity off its top
    /// speed `top`. The climb is sampled along the forward axis of the transformation the unit
    /// holds (`TerrainTiltAngleAlongY_0051216a` of `+0x130`), so a unit tilted with the ground,
    /// or a bobbing ship, samples a little nearer than a level one.
    fn slowed_by_slope(&self, unit: &crate::units::Unit, top: f32) -> bool {
        let class = self.class_of(unit);
        let sensitivity = class.slope_sensitivity;
        if sensitivity >= 1.0 {
            return false;
        }
        let model = crate::physics::model(class.unit_class);
        assert!(model != Model::Helicopter, "the base model's slot 9");
        // 005487af: the climb times 6/π on the stack, stored; the unrounded value is tested
        // against 0 and the stored one against 1; the allowed speed stays on the stack.
        let unrounded = self.climb(unit) * SIX_OVER_PI;
        let stored = unrounded.store();
        let factor = if unrounded < 0.0 {
            0.0
        } else if stored > 1.0 {
            1.0
        } else {
            stored
        };
        let allowed = X87::load(top) * (1.0 - X87::load(factor) * sensitivity);
        assert!((0.0..=1.0).contains(&factor), "a share of the slowing");
        assert!(allowed <= top && allowed >= 0.0, "a slope only slows");
        allowed < unit.speed
    }

    /// The angle the ground climbs along the forward axis of the transformation the unit holds
    /// (`TerrainTiltAngleAlongY_0051216a`, [`World::placement`]): for a level unit,
    /// from the heights 0.65 tiles behind and ahead, `UMArcCos((ahead − behind)·(−1/1.3)) − π/2`
    /// (the product stored as the argument, the difference returned unrounded for the caller),
    /// which is `asin((ahead − behind)/1.3)`, positive uphill.
    pub(crate) fn climb(&self, unit: &crate::units::Unit) -> X87 {
        let rows = self.placement(unit);
        assert!(rows[3] == unit.x && rows[7] == unit.y, "at the unit");
        self.climb_along([rows[3], rows[7], rows[11]], [rows[1], rows[5], rows[9]])
    }

    /// [`World::climb`] for a transformation at `(x, y)` turned to `yaw`, stored as the
    /// scenario editor's placement stores it (`EESEAPlaceUnit::Execute` 005994ef, the pitch a
    /// class with `class+0x5f3` is placed with).
    pub fn ground_climb(&self, at: (f32, f32), yaw: f32) -> f32 {
        let climb = self.climb_at(at, yaw).store();
        assert!(climb.is_finite(), "a pitch");
        assert!(climb.abs() <= PI / 2.0 + 1.0e-5, "at most upright");
        climb
    }

    /// The climb from `(x, y)` along `yaw`'s forward axis, unrounded.
    fn climb_at(&self, at: (f32, f32), yaw: f32) -> X87 {
        let ground = self.ground_under([at.0, at.1, 0.0]);
        self.climb_along([at.0, at.1, ground], [-sin(yaw), cos(yaw), 0.0])
    }

    /// The climb from `point` along a transformation's forward column `forward` (its entries as
    /// stored), unrounded: `TerrainTiltAngleAlongY_0051216a` samples the forward axis times 0.65
    /// either way ([`World::ground_either_way`]), so a pitched transformation samples nearer.
    pub(crate) fn climb_along(&self, point: [f32; 3], forward: [f32; 3]) -> X87 {
        /// `DAT_0082c560`.
        const SLOPE_SCALE: f32 = f32::from_bits(0xbf44_ec4f);
        let (ahead, behind) = self.ground_either_way(point, forward);
        let cosine = ((X87::load(ahead) - behind) * SLOPE_SCALE).store();
        let angle = rts_engine::trig::arc_cos(cosine) - crate::scalar::HALF_PI;
        let rise = ahead - behind;
        assert!(angle.abs() <= PI / 2.0 + 1.0e-5, "a climb is at most upright");
        assert!(rise >= 0.0 || angle <= 0.0, "downhill is negative");
        angle
    }

    /// The ground's heights 0.65 tiles from `point` along `axis` and against it
    /// (`TerrainTiltAngleAlongY_0051216a`, `TerrainTiltAngleAlongX_00512257`), each stored. A
    /// sample that no tile of the map lies under keeps the height of the point it was made for
    /// (`PointWithTerrainHeight_004c0201` asks the row of the map's diamond before the mesh), so
    /// the map's edge slopes nothing, though the mesh has corners past it.
    pub(crate) fn ground_either_way(&self, point: [f32; 3], axis: [f32; 3]) -> (f32, f32) {
        const REACH: f32 = 0.65;
        let largest = axis.iter().fold(0.0f32, |most, entry| most.max(entry.abs()));
        assert!(largest <= crate::models::AXIS_MAX, "a unit column's entries");
        let sample = |reach: f32| {
            let mut at = point;
            for (value, entry) in at.iter_mut().zip(axis) {
                *value += entry * reach;
            }
            self.ground_under(at)
        };
        let (along, against) = (sample(REACH), sample(-REACH));
        assert!(along.is_finite() && against.is_finite(), "heights");
        (along, against)
    }

    /// The path still to walk as `EEPhysicsModel::virtual_9` takes it (00548769): on the last
    /// waypoint the distance to it; otherwise `GetRemainingPathLength_005ec655`
    /// ([`crate::units::Unit::remaining_path_length`]), with no distance added.
    pub(crate) fn remaining(&self, index: u32, distance: f32, last: bool) -> f32 {
        let unit = self.units()[crate::map::index(index)];
        if last {
            return distance;
        }
        assert!(unit.waypoints_left() > 1, "not the last waypoint");
        let length = unit.remaining_path_length();
        assert!(length.is_finite(), "a length");
        length
    }
}

/// The cumulative lengths (`+0xc`) `PushWaypoint` (005e8bac, read in the disassembly) gives a
/// path's waypoints as `PushPathWaypoints` (005ee4e6) pushes them onto the back of an emptied
/// deque, nearest first. The first's is its 3D distance from where the unit stands (z the
/// unit's height; a path point's is 0, an airplane's waypoint its height):
/// `(dz² + dy²) + dx²` on the stack, stored as a double, its root stored (5e8e58). Each later
/// one's is the back's plus the segment between them, `(dz² + dy²) + dx²` stored as a double,
/// its root stored, then the sum stored (5e8de6). So the back's length is the whole path from
/// where the unit stood. The port keeps at most `WAYPOINTS_MAX` waypoints, so its back is that
/// many tiles out **[port]**.
pub(crate) fn path_lengths(unit: &crate::units::Unit) -> [f32; crate::units::WAYPOINTS_MAX] {
    let count = usize::from(unit.waypoint_count);
    assert!(count <= crate::units::WAYPOINTS_MAX, "a path that fits");
    assert!(unit.x.is_finite() && unit.z.is_finite(), "a unit on the map");
    // Each waypoint's point: a tile's centre, or the goal's exact point once snapped.
    let point = |at: usize| {
        let (x, y) = unit.waypoint_point(at);
        (x, y, unit.waypoint_heights[at])
    };
    let mut lengths = [0.0f32; crate::units::WAYPOINTS_MAX];
    if count == 0 {
        return lengths;
    }
    let (x, y, z) = point(0);
    let (dx, dy, dz) = (X87::load(x) - unit.x, X87::load(y) - unit.y, X87::load(z) - unit.z);
    lengths[0] = (dz * dz + dy * dy + dx * dx).sqrt().store();
    for at in 1..count {
        let ((ax, ay, az), (bx, by, bz)) = (point(at), point(at - 1));
        let (dx, dy, dz) = (X87::load(ax) - bx, X87::load(ay) - by, X87::load(az) - bz);
        let segment = (dz * dz + dy * dy + dx * dx).sqrt().store();
        lengths[at] = (X87::load(lengths[at - 1]) + segment).store();
    }
    assert!(lengths[..count].iter().all(|l| *l >= 0.0), "lengths");
    assert!(lengths[..count].is_sorted(), "cumulative lengths grow along the path");
    lengths
}

/// The facing of a unit whose yaw was set to `yaw`, as the movement reads it back
/// (`FUN_005484d9`): the forward axis `(0, 1, 0)` through `SetOrientationYPR(yaw, 0, 0)`'s
/// transformation is `(−UMSin(yaw), UMCos(yaw))`, exactly, and its heading is
/// `UMArcTan2(−x, y)`. Through the engine's tables this is not always the yaw itself, so a unit
/// walking straight at its waypoint still meets a small error some ticks and turns by it
/// (neoee-20's dump: 0x02000019's yaw rate −0.61 at tick 110 on a straight leg).
pub(crate) fn heading(yaw: f32) -> f32 {
    assert!(yaw.is_finite(), "a facing");
    let (x, y) = (-sin(yaw), cos(yaw));
    let heading = atan2(-x, y);
    assert!(heading.abs() <= PI + 1.0e-5, "a heading within half a turn");
    heading
}

/// [`heading`] through a transformation pitched by `pitch` (`SetOrientationYPR(yaw, pitch,
/// roll)`): the forward axis's x and y are `UMCos(pitch)·(−UMSin(yaw))` and
/// `UMCos(pitch)·UMCos(yaw)`, each stored in the matrix, and the roll touches neither. With no
/// pitch it is [`heading`] exactly.
pub(crate) fn pitched_heading(yaw: f32, pitch: f32) -> f32 {
    let heading = unrounded_heading(yaw, pitch).store();
    assert!(heading.abs() <= PI + 1.0e-5, "a heading within half a turn");
    assert!(pitch != 0.0 || heading == self::heading(yaw), "level, the plain read back");
    heading
}

/// [`pitched_heading`] as `UMArcTan2` returns it, on the stack: an airplane banking adds its
/// step to it before any store (`EEPMAirplane::UpdateYaw` 0054b24c).
pub(crate) fn unrounded_heading(yaw: f32, pitch: f32) -> X87 {
    assert!(yaw.is_finite() && pitch.is_finite(), "a facing and a pitch");
    let lean = cos(pitch);
    let x = (X87::load(lean) * -sin(yaw)).store();
    let y = (X87::load(lean) * cos(yaw)).store();
    let heading = rts_engine::trig::arc_tan2(-x, y);
    assert!(heading.abs() <= PI, "a heading within half a turn");
    heading
}

impl World<'_> {
    /// The yaw `unit`'s transformation (`+0x130`) holds, read back as the movement reads it
    /// (`UpdateYaw` 005484d9, `DecayAngularVelocity_00548920`: `UMArcTan2(−m01, m11)`), through
    /// the pitch it was committed with: the ground's for a class that tilts with it (`class+0x5f3`,
    /// sampled along the level facing at its point, as `EEPMLand::UpdateMovement` 0054d9ea and
    /// `UpdateStop` 0054e07f sample it, [`World::land_tilt`]), the hull's bob for a ship
    /// (`crate::hull`), none otherwise ([`World::placement`]). The walk, the stop and the turn
    /// to a facing start from it.
    /// A file's transformation that the tables' sine and cosine never made (the editor writes
    /// such ones) reads back a heading of its own, kept until the unit's is written again
    /// ([`World::read_heading`]).
    pub(crate) fn held_heading(&self, unit: &crate::units::Unit) -> f32 {
        if let Some(heading) = unit.kept_yaw.filter(|_| self.reads_back(unit)) {
            assert!(heading.is_finite(), "a file's heading");
            return heading;
        }
        let heading = self.unrounded_held_heading(unit).store();
        assert!(heading.is_finite(), "a heading");
        heading
    }

    /// The heading `unit`'s transformation reads back, on the stack: of the axes it stands by
    /// (`crate::file_axes`), whose pitch may be none its class takes, else of its yaw through
    /// [`World::held_pitch`].
    pub(crate) fn unrounded_held_heading(&self, unit: &crate::units::Unit) -> X87 {
        let heading = match unit.file_rows() {
            Some(rows) => rts_engine::trig::arc_tan2(-rows[1], rows[5]),
            None => unrounded_heading(unit.yaw, self.held_pitch(unit)),
        };
        assert!(heading.abs() <= PI, "a heading within half a turn");
        assert!(unit.yaw.is_finite(), "a yaw");
        heading
    }

    /// Whether `unit` is of a model whose steps read the heading back from the transformation
    /// alone: a walker's, a ship's and a submarine's. A flier's and a sea animal's keep an
    /// orientation apart (`Unit::kept_yaw`).
    pub(crate) fn reads_back(&self, unit: &crate::units::Unit) -> bool {
        let kind = self.class_of(unit).unit_class;
        let model = crate::physics::model(kind);
        let land = matches!(model, Model::Land | Model::Naval);
        land && !crate::swimming::swims(kind) && !crate::physics::airborne(kind)
    }

    /// The transformation of the unit at `index` is written again: its file's axes
    /// (`crate::file_axes`), and the heading a walker or a ship read back from them
    /// ([`World::held_heading`]), are gone with it.
    pub(crate) fn forget_heading(&mut self, index: u32) {
        self.unit_mut(index).file_axes = None;
        if self.reads_back(&self.units()[crate::map::index(index)]) {
            self.unit_mut(index).kept_yaw = None;
        }
    }

    /// The pitch [`World::held_heading`] reads through, for a unit that stands by no axes of a
    /// file's or of a trigger's.
    pub(crate) fn held_pitch(&self, unit: &crate::units::Unit) -> f32 {
        let class = self.class_of(unit);
        let pitch =
            match crate::physics::model(class.unit_class) {
                // A sea animal's transformation holds the pitch it swims at, none once a stop or
                // turn has levelled it (`crate::submerged`).
                Model::Land if crate::swimming::swims(class.unit_class) => {
                    if unit.kept_yaw.is_some() { 0.0 } else { unit.attitude.pitch }
                }
                // A submarine's transformation is always level (`crate::submerged`).
                Model::Land if class.unit_class == crate::submerged::SUBMARINE => 0.0,
                Model::Land if crate::models::leans(class).0 => match unit.held_tilt {
                    Some((pitch, _)) => pitch,
                    None => self.ground_climb((unit.x, unit.y), unit.yaw),
                },
                Model::Naval if !class.tilts.0 && !class.tilts.1 => unit.attitude.pitch,
                // A helicopter reads its own attitude back (`crate::hover`).
                _ => 0.0,
            };
        assert!(pitch.is_finite(), "a pitch");
        pitch
    }
}

/// The distance to the waypoint as `EEPMLand::UpdateMovement` takes it (0054d862): the
/// differences, squares and sum on the stack, stored as a double, and its root in double,
/// returned unrounded: the caller stores it as the distance but compares the unrounded root
/// with 0.05.
pub(crate) fn waypoint_distance((x, y): (f32, f32), (tx, ty): (f32, f32)) -> X87 {
    let (dx, dy) = (X87::load(tx) - x, X87::load(ty) - y);
    let root = X87::load_double((dx * dx + dy * dy).double()).sqrt();
    assert!(root >= 0.0, "a length");
    assert!(root.double().is_finite(), "positions on the map");
    root
}

/// What the speed controller does in a sharp turn (`EEPhysicsModel::virtual_9` 005486f6), from
/// the turning displacement `((min(d, 0.5)·0.5)·rate)·dt` kept on the stack: brake when the
/// tick's step `speed·dt` covers it, hold when one more tick's acceleration would, else speed up.
pub(crate) fn turn_throttle(
    distance: f32,
    yaw_rate: f32,
    (speed, accel): (f32, f32),
    dt: f32,
) -> Throttle {
    assert!(distance >= 0.0, "a distance");
    let near = if distance > TURN_REACH { TURN_REACH } else { distance };
    assert!(near <= TURN_REACH, "held to half a tile");
    displacement_throttle(near, yaw_rate, (speed, accel), dt)
}

/// [`turn_throttle`]'s choice for the turning displacement of `near` tiles, which a helicopter
/// takes whole (`EEPMHelicopter::GetSpeedChange` 0054cbef): the farther its waypoint, the wider
/// its turn, so it speeds up into a turn a land unit brakes for.
fn displacement_throttle(
    near: f32,
    yaw_rate: f32,
    (speed, accel): (f32, f32),
    dt: f32,
) -> Throttle {
    assert!(near >= 0.0 && speed >= 0.0, "a distance and a speed");
    assert!(yaw_rate.is_finite() && accel > 0.0, "a turning, moving class");
    let turning = (X87::load(near) * 0.5 * yaw_rate * dt).abs();
    if X87::load(speed) * dt >= turning {
        Throttle::Decelerate
    } else if (X87::load(accel) * dt + speed) * dt >= turning {
        Throttle::Hold
    } else {
        Throttle::Accelerate
    }
}

/// The speed after `throttle` (`EEPhysicsModel::UpdateSpeed` 0054858e), returned by the
/// original on the stack and stored once by its caller (0054d92c). Accelerating, `dt·a + v`
/// unrounded is held to the top speed and, on the last waypoint, to the distance itself (the
/// original compares with the distance, not the distance over a tick); braking,
/// `v − (1·dt)·a` stops below 0.005.
pub(crate) fn speed_change(
    throttle: Throttle,
    (speed, accel): (f32, f32),
    (top, distance): (f32, f32),
    last: bool,
    dt: f32,
) -> f32 {
    assert!(speed >= 0.0 && accel > 0.0, "a moving class's speed and acceleration");
    let next = match throttle {
        Throttle::Hold => speed,
        Throttle::Accelerate => {
            let faster = X87::load(dt) * accel + speed;
            if faster > top {
                top
            } else if last && faster > distance {
                distance
            } else {
                faster.store()
            }
        }
        Throttle::Decelerate => {
            let slower = speed - X87::load(1.0) * dt * accel;
            if slower < STOPPED { 0.0 } else { slower.store() }
        }
    };
    assert!(next >= 0.0 && next <= top.max(speed), "never past the top speed");
    next
}

/// Whether the arrival tests let `unit`'s last waypoint be reached as an earlier one is
/// (`EEUnitClass::IsAtWaypoint` 006213d8, `EEUCNaval::IsAtWaypoint` 00606578, read
/// 2026-11-28): its goal queue 0 (`GetGoalQueue_005f3473(0)`, count `+0x10`) holds two goals or
/// more and its head goal (`+0x1f0`) is a location (type 1), or, for the land test (`explore`),
/// the head is an exploration (type 10). The queue holds the head, the goals queued behind it
/// and, while they lead, the auto waypoints' goals and the order they lead to; so a unit
/// walking to an auto waypoint, or to a location with more orders behind it, does not have to
/// stop on the point. The earlier reading took the count for a group's.
pub(crate) fn leads_on(unit: &crate::units::Unit, explore: bool) -> bool {
    use crate::behavior::Target;
    let chained = unit.chain.head(&unit.goal).is_some()
        || (unit.chain.behind && unit.chain.count > 0 && unit.chain.order.is_some());
    let two = unit.goal.is_some() && (chained || !unit.queued.is_empty());
    let location = matches!(unit.goal.target, Target::Location { .. });
    let exploring = explore && matches!(unit.goal.target, Target::Explore { .. });
    assert!(!location || unit.goal.is_some(), "a location is a goal");
    assert!(!exploring || unit.goal.is_some(), "an exploration is a goal");
    (two && location) || exploring
}

/// Whether `unit`, `distance` from its waypoint before the step and on that waypoint's tile or
/// not, has reached it, by its class's own test (slot 34); `last` for its last waypoint. A
/// fishing boat (unit class 22, vtable 00833228) sails on the naval model but keeps the land
/// test 006213d8, with its exception for a unit exploring: until 2026-12-22 the port gave it the
/// ships' (NeoEE, work game 87010, tick 8481).
fn step_arrival(
    unit: &crate::units::Unit,
    (unit_class, radius, model): (i32, f32, Model),
    (distance, on_tile, last): (f32, bool, bool),
) -> bool {
    assert!(distance.is_finite(), "a distance");
    assert!(!last || unit.waypoints_left() == 1, "one waypoint left");
    if model != Model::Naval || unit_class == crate::units::FISHING_BOAT_CLASS {
        let strict = last && !leads_on(unit, true);
        return land_arrival(distance, on_tile, strict, radius);
    }
    let strict = last && !leads_on(unit, false);
    match unit_class {
        NAVAL_TRANSPORT => transport_arrival(distance, on_tile, strict, radius),
        NAVAL_BUILDING => carrier_arrival(distance, on_tile),
        _ => naval_arrival(distance, on_tile, strict, radius),
    }
}

/// Whether a ship `left` tiles from its waypoint has reached it (`EEUCNaval::IsAtWaypoint`
/// 00606578): within 0.05, or on the waypoint's tile within its collision radius (the inner
/// sphere, `+0x244`), except that under the last waypoint's rule (`last`, [`leads_on`]
/// false) a radius under 2 needs the 0.05.
fn naval_arrival(left: f32, on_tile: bool, last: bool, radius: f32) -> bool {
    assert!(left.is_finite() && left >= 0.0, "a distance");
    assert!(radius.is_finite() && radius >= 0.0, "a collision radius");
    if left <= NEAR {
        return true;
    }
    on_tile && !(last && radius < 2.0) && left <= radius
}

/// The naval transports' unit class (`class+0x4b4` 0x12), whose class object is an
/// `EEUCNavalTransport` with its own arrival test.
const NAVAL_TRANSPORT: i32 = 0x12;

/// Whether a naval transport `left` tiles from its waypoint has reached it
/// (`EEUCNavalTransport::IsAtWaypoint` 00607830): on the waypoint's tile, unless under the last
/// waypoint's rule (`last`, [`leads_on`] false), within its collision radius (the inner sphere,
/// `+0x244`), and nothing nearer counts there; anywhere else, or under the last waypoint's rule,
/// within 0.05. Unlike another ship's, a large radius gives no exception on the last waypoint.
fn transport_arrival(left: f32, on_tile: bool, last: bool, radius: f32) -> bool {
    assert!(left.is_finite() && left >= 0.0, "a distance");
    assert!(radius.is_finite() && radius >= 0.0, "a collision radius");
    if on_tile && !last {
        return left <= radius;
    }
    left <= NEAR
}

/// The naval buildings' unit class (`class+0x4b4` 0x15), the aircraft carriers.
pub(crate) const NAVAL_BUILDING: i32 = 0x15;

/// Whether a carrier `left` tiles from its waypoint has reached it
/// (`EEUCNavalBuilding::IsAtWaypoint` 00606c39): within 0.05, or anywhere on the waypoint's
/// tile, the last waypoint's included.
fn carrier_arrival(left: f32, on_tile: bool) -> bool {
    assert!(left.is_finite(), "a distance");
    assert!(left >= 0.0, "a distance");
    on_tile || left <= NEAR
}

/// Whether a land unit `distance` from its waypoint before the step has reached it
/// (`EEUnitClass::virtual_34` 006213d8): under the last waypoint's rule (`last`: the last
/// waypoint, [`leads_on`] false), within 0.05 (the distance is 0 below that); otherwise
/// within its inner collision sphere on the waypoint's tile, or else within 0.05 when still
/// within the sphere. Beyond the sphere it has not, however near.
pub(crate) fn land_arrival(distance: f32, on_tile: bool, last: bool, radius: f32) -> bool {
    assert!(distance.is_finite() && distance >= 0.0, "a distance");
    assert!(radius.is_finite() && radius >= 0.0, "a collision radius");
    if last {
        return distance < NEAR;
    }
    distance <= radius && (on_tile || distance < NEAR)
}

/// A top speed held to a group's pace (hundredths of a tile a second; 0 for none): the group's
/// members move at its shared speed (`notes/movement.md` 4.2).
pub(crate) fn paced(top: f32, pace: u16) -> f32 {
    if pace == 0 { top } else { top.min(f32::from(pace) / 100.0) }
}

#[cfg(test)]
mod tests {
    use super::waypoint_distance;
    use super::{
        DT, Throttle, TimeStep, carrier_arrival, displacement_throttle, land_arrival, leads_on,
        naval_arrival, path_lengths, speed_change, step_arrival, transport_arrival,
    };
    use super::{
        PI, TWO_PI, heading_error, stopping, turn_rate, turn_stopping, turn_throttle, wrap,
    };
    use crate::physics::Model;
    use crate::scalar::sqrt;

    /// A fishing boat exploring has reached its last waypoint once on its tile, as a land unit
    /// has (its slot 34 is 006213d8: head goal type 10), where a galley (00606578) sails on to
    /// the point. The place is NeoEE's in work game 87010, tick 8481: 0.443 tiles short, with
    /// an inner sphere of 0.9.
    #[test]
    fn a_fishing_boat_arrives_by_the_land_test() {
        use crate::behavior::{Goal, Target};
        let exploring = crate::units::Unit {
            waypoint_count: 1,
            goal: Goal { target: Target::explore((107, 110)), ..Goal::default() },
            ..Default::default()
        };
        let boat = (crate::units::FISHING_BOAT_CLASS, 0.9, Model::Naval);
        let galley = (4, 0.9, Model::Naval);
        assert!(step_arrival(&exploring, boat, (0.443, true, true)), "on the tile");
        assert!(!step_arrival(&exploring, boat, (0.487, false, true)), "not on it yet");
        assert!(!step_arrival(&exploring, galley, (0.443, true, true)), "a warship");
        let mut moving = exploring;
        moving.goal.target = Target::location(107, 110);
        assert!(!step_arrival(&moving, boat, (0.443, true, true)), "a lone move ends on its point");
        assert!(step_arrival(&moving, boat, (0.0, true, true)), "and there it has arrived");
    }

    /// A yaw turned past a half turn is kept as summed, since its matrix is not always the
    /// wrapped angle's: over 60,000 sums up to 0.3 past ±π the read back ([`heading`]) is always
    /// within the turn, and for some it is not what the wrapped angle reads back as.
    #[test]
    fn a_yaw_past_half_a_turn_is_not_its_wrapped_angle() {
        let mut differing = 0u32;
        for step in 1..30_000u16 {
            for side in [1.0f32, -1.0] {
                let yaw = side * (PI + f32::from(step) * 1.0e-5);
                let (kept, wrapped) = (super::heading(yaw), super::heading(wrap(yaw)));
                assert!((kept - wrapped).abs() < 1.1e-3, "beside it: {yaw}");
                differing += u32::from(kept != wrapped);
            }
        }
        assert!((10..200).contains(&differing), "a few in 10,000: {differing}");
    }

    /// The heading error is the double difference wrapped by a turn and stored once: it always
    /// equals that, and across the wrap it differs from the `f32` difference wrapped after.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_heading_error_wraps_once() {
        let mut differing = 0;
        for step in 0..4000u16 {
            let current = -3.1 + f32::from(step) * 0.000_731;
            let desired = 3.0 - f32::from(step) * 0.000_417;
            let difference = f64::from(desired) - f64::from(current);
            let pi = f64::from(core::f32::consts::PI);
            let wrapped = if difference < -pi {
                difference + f64::from(TWO_PI)
            } else if difference > pi {
                difference - f64::from(TWO_PI)
            } else {
                difference
            };
            let error = heading_error(current, desired);
            assert_eq!(error, wrapped as f32, "{current} to {desired}");
            differing += u32::from(error != wrap(desired - current));
        }
        assert!(differing > 0, "two roundings show somewhere");
    }

    /// A facing many turns away loses one turn and no more (`Turn_00548266`).
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "one store, as the original's")]
    fn an_error_of_many_turns_loses_one() {
        assert_eq!(heading_error(0.0, 100.0), (100.0 - f64::from(TWO_PI)) as f32);
        assert_eq!(heading_error(1.0, -100.0), (-101.0 + f64::from(TWO_PI)) as f32);
    }

    /// The turn controller's stopping angle stores `k` and nothing else; the stopping distance
    /// stores `k` and the result. Both equal the double computation stored there, and differ
    /// from the port's earlier `|rate|/a/dt` in `f32` for some rates.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn stopping_keeps_its_stores() {
        let mut differing = 0;
        for step in 1..3000u16 {
            let (rate, accel) = (f32::from(step) * 0.000_93, 0.7 + f32::from(step) * 0.000_61);
            let ticks = (f64::from(1.0 / accel) * 20.0 * f64::from(rate)) as f32;
            let dt = f64::from(DT);
            let angle = (f64::from(ticks) + 1.0) * f64::from(ticks) * 0.5;
            let angle = angle * (f64::from(accel) * (dt * dt));
            assert_eq!(turn_stopping(-rate, accel, &TimeStep::STANDARD).double(), angle);
            let distance = (f64::from(ticks) + 1.0) * f64::from(ticks) * 0.5 * (dt * dt);
            let distance = distance * f64::from(accel);
            let expected = if distance >= 1.0e-4 { distance as f32 } else { 0.0 };
            assert_eq!(stopping(rate, accel, &TimeStep::STANDARD), expected);
            let k = rate / accel / DT;
            let old = DT * DT * accel * k * (k + 1.0) * 0.5;
            differing += u32::from(old >= 1.0e-4 && old != expected);
        }
        assert!(differing > 0, "the old association shows somewhere");
    }

    /// The turn rate after one tick is `a·dt` added or taken off unrounded, held only on the
    /// side it turns to, and braking stops at zero: it equals the double computation for every
    /// case, and the stored rate differs from the `f32` sum for some rates.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_turn_rate_rounds_once() {
        let mut differing = 0;
        for step in 1..3000u16 {
            let (rate, accel) = (-1.3 + f32::from(step) * 0.000_87, 2.3 + f32::from(step) * 0.001);
            let change = f64::from(accel) * f64::from(DT);
            let faster = (change + f64::from(rate)).min(1.0);
            assert_eq!(turn_rate(rate, (accel, 1.0), (true, 0.5), DT).double(), faster);
            let slower = (f64::from(rate) - change).max(-1.0);
            assert_eq!(turn_rate(rate, (accel, 1.0), (true, -0.5), DT).double(), slower);
            let braked = turn_rate(rate, (accel, 1.0), (false, 0.5), DT).store();
            assert!(braked.abs() <= rate.abs() && braked * rate >= 0.0, "toward zero");
            differing += u32::from((faster as f32) != (rate + accel * DT).min(1.0));
        }
        assert!(differing > 0, "two roundings show somewhere");
        let held = turn_rate(-1.5, (4.0, 1.0), (true, 0.5), DT).store();
        assert_eq!(held, -1.3, "held only on the side it turns to");
        // A formation's shared top rate of 0 (an iceberg's among them) holds the rate at 0.
        assert_eq!(turn_rate(0.5, (4.0, 0.0), (true, 0.5), DT).double(), 0.0, "no turn left");
        assert_eq!(turn_rate(-0.5, (4.0, 0.0), (true, -0.5), DT).double(), 0.0, "nor right");
    }

    /// In a sharp turn the speed controller compares the turning displacement unrounded: brake
    /// when this tick's step covers it, hold when the next tick's would, else speed up.
    #[test]
    fn sharp_turns_throttle_on_the_unrounded_displacement() {
        assert_eq!(turn_throttle(2.0, 1.0, (1.0, 1.0), DT), Throttle::Decelerate, "0.0125 < 0.05");
        assert_eq!(
            turn_throttle(2.0, 0.5, (0.1, 2.0), DT),
            Throttle::Hold,
            "0.005 < 0.00625 <= 0.01"
        );
        assert_eq!(turn_throttle(2.0, 9.0, (0.1, 0.5), DT), Throttle::Accelerate);
        // Near the edge the choice follows the unrounded products.
        let rate = 0.666_666_7f32;
        let turning = f64::from(0.3f32) * 0.5 * f64::from(rate) * f64::from(DT);
        let step = f64::from(0.1f32) * f64::from(DT);
        let expected = if step >= turning { Throttle::Decelerate } else { Throttle::Hold };
        assert_eq!(turn_throttle(0.3, rate, (0.1, 0.001), DT), expected);
    }

    /// A helicopter's sharp turn takes the whole distance to its waypoint (0054cbef), where a
    /// land unit takes half a tile at most: turning 0.9 radians a second toward one 4 tiles
    /// off, at one tile a second, it speeds up (0.0525 < 0.09) and a land unit brakes
    /// (0.05 >= 0.01125). Within half a tile both choose alike.
    #[test]
    fn a_helicopter_turns_by_the_whole_distance() {
        let moving = (1.0, 1.0);
        assert_eq!(displacement_throttle(4.0, 0.9, moving, DT), Throttle::Accelerate);
        assert_eq!(turn_throttle(4.0, 0.9, moving, DT), Throttle::Decelerate);
        assert_eq!(displacement_throttle(2.1, 0.975, moving, DT), Throttle::Hold);
        for step in 0..50u8 {
            let near = f32::from(step) * 0.01;
            let choice = displacement_throttle(near, 7.0, (0.8, 0.5), DT);
            assert_eq!(choice, turn_throttle(near, 7.0, (0.8, 0.5), DT));
        }
    }

    /// A helicopter's braking distance (0054cbab) keeps `k` on the stack, so it equals the
    /// double computation with `k` unrounded, which for some speeds the land units' stored
    /// `k` misses; under 1e-4, stored, it is none.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn a_helicopter_brakes_by_the_unstored_steps() {
        let time = &TimeStep::STANDARD;
        let (dt, ticks) = (f64::from(time.seconds), f64::from(time.ticks_per_second));
        let mut differing = 0;
        for step in 1..3000u16 {
            let (speed, accel) = (f32::from(step) * 0.000_731, 0.37 + f32::from(step) * 0.001_3);
            let k = f64::from(1.0 / accel) * ticks * f64::from(speed);
            let distance = ((k + 1.0) * k * 0.5 * (dt * dt) * f64::from(accel)) as f32;
            let expected = if distance < super::STOPPING_MIN { 0.0 } else { distance };
            assert_eq!(super::hover_stopping(speed, accel, time), expected);
            differing += u32::from(expected != stopping(speed, accel, time));
        }
        assert!(differing > 0, "the stored k shows somewhere");
    }

    /// A sample past the map's edge keeps the unit's own height (`PointWithTerrainHeight_004c0201`
    /// asks the diamond's row before the mesh), though the mesh has corners there: on ground
    /// rising half a tile a tile, a unit on the last tile of its column reads the half behind
    /// it alone, `asin(0.325/1.3)`, where one inside the map reads `asin(0.65/1.3)`. In the
    /// emulator's seed 70015 an animal turned away from the edge braked for one tick here alone.
    #[test]
    fn the_ground_past_the_map_s_edge_slopes_nothing() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(3);
        let row = world.map().side() + 1;
        for at in 0..row * row {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let height = (at / row) as f32 * 0.5;
            assert!(world.map_mut().restore_height(at, height));
        }
        let x = 20u32;
        let on_map = |world: &crate::world::World<'_>, y| world.map().tile(x, y).is_some();
        let last = (1..row - 2).rfind(|y| on_map(&world, *y)).expect("a column of the map");
        assert!(last < row - 3 && on_map(&world, last - 4), "the diamond ends the column");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let climb = |y: u32| world.climb_at((x as f32 + 0.5, y as f32 + 0.5), 0.0).store();
        assert!((climb(last - 4) - 0.5f32.asin()).abs() < 1.0e-3, "{}", climb(last - 4));
        assert!((climb(last) - 0.25f32.asin()).abs() < 1.0e-3, "{}", climb(last));
        let across = world.ground_tilt_at((20.5, 16.5), 0.0, (true, true));
        assert!(across.1.abs() < 1.0e-6, "level across the slope: {}", across.1);
    }

    /// A unit tilted with the ground samples its climb along its pitched forward axis: on the
    /// 30 degree slope the heights lie `0.65·cos 30` tiles either way, so it reads
    /// `asin(0.5·cos 30)`, less than the 30 degrees a level unit reads.
    #[test]
    fn a_tilted_unit_samples_its_climb_nearer() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].tilts = (true, false);
        let mut world = fixture.world(3);
        let row = world.map().side() + 1;
        for at in 0..row * row {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let height = (at / row) as f32 * 0.5;
            assert!(world.map_mut().restore_height(at, height));
        }
        let level = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let tilted = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        let climb = |id| world.climb(world.unit(id).unwrap()).store();
        assert!((climb(level) - 0.5f32.asin()).abs() < 1.0e-3, "{}", climb(level));
        assert!((climb(tilted) - 0.433_01f32.asin()).abs() < 1.0e-3, "{}", climb(tilted));
    }

    /// The waypoint distance is the double root of the double sum, stored once: it always
    /// equals that, and for some positions it differs from the `f32` sum and root.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn the_waypoint_distance_rounds_once() {
        let mut differing = 0;
        for step in 0..4000u16 {
            let (x, y) = (3.0 + f32::from(step) * 0.000_37, 7.1 - f32::from(step) * 0.000_53);
            let (tx, ty) = (4.5, 6.5);
            let stored = waypoint_distance((x, y), (tx, ty)).store();
            let (dx, dy) = (f64::from(tx) - f64::from(x), f64::from(ty) - f64::from(y));
            assert_eq!(stored, (dx * dx + dy * dy).sqrt() as f32, "({x}, {y})");
            let (fx, fy) = (tx - x, ty - y);
            differing += u32::from(sqrt(fx * fx + fy * fy) != stored);
        }
        assert!(differing > 0, "the f32 sum shows somewhere");
    }

    /// The speed controller rounds `dt·a + v` and `v − dt·a` once: it equals the double
    /// computation stored, differs from the two `f32` roundings for some speeds, and caps at
    /// the distance itself on the last waypoint, as the original compares them.
    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn the_speed_controller_rounds_once() {
        let mut differing = 0;
        for step in 1..3000u16 {
            let (speed, accel) = (f32::from(step) * 0.000_731, 0.37 + f32::from(step) * 0.001_3);
            let faster =
                speed_change(Throttle::Accelerate, (speed, accel), (100.0, 100.0), false, DT);
            let double = f64::from(DT) * f64::from(accel) + f64::from(speed);
            assert_eq!(faster, double as f32);
            differing += u32::from(faster != speed + accel * DT);
            let slower =
                speed_change(Throttle::Decelerate, (speed + 1.0, accel), (100.0, 1.0), true, DT);
            let double = f64::from(speed + 1.0) - f64::from(DT) * f64::from(accel);
            assert_eq!(slower, if double < 0.005 { 0.0 } else { double as f32 });
        }
        assert!(differing > 0, "two roundings show somewhere");
        let capped = speed_change(Throttle::Accelerate, (1.0, 2.0), (5.0, 0.3), true, DT);
        assert_eq!(capped, 0.3, "the last waypoint caps the speed at the distance");
        assert_eq!(speed_change(Throttle::Hold, (1.25, 2.0), (5.0, 0.3), true, DT), 1.25);
    }

    /// The step is `speed·dt` stored, then the facing times the step: for some speeds and
    /// facings that differs from `(facing · speed) · dt`, the port's earlier association.
    #[test]
    fn the_step_multiplies_the_stored_step() {
        let mut differing = 0;
        for step in 1..2000u16 {
            let (speed, yaw) = (0.3 + f32::from(step) * 0.001_7, f32::from(step) * 0.003_1);
            let (x, y) = crate::physics::step_along(10.25, 20.75, yaw, speed, DT);
            let facing = -crate::scalar::sin(yaw);
            assert_eq!(x, 10.25 + facing * (speed * DT));
            differing += u32::from(x != 10.25 + facing * speed * DT);
            assert_eq!(y, 20.75 + crate::scalar::cos(yaw) * (speed * DT));
        }
        assert!(differing > 0, "the association shows somewhere");
    }

    /// On ground rising half a tile per tile along y, a unit facing +y climbs at 30 degrees
    /// (its sine is 0.65/1.3), so a class of slope sensitivity 0.5 brakes above half its top
    /// speed; facing down the slope, or on a class of sensitivity 1, it does not.
    #[test]
    fn units_slow_climbing_slopes() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].slope_sensitivity = 0.5;
        fixture.classes[2].slope_sensitivity = 1.0;
        let mut world = fixture.world(3);
        let row = world.map().side() + 1;
        for at in 0..row * row {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let height = (at / row) as f32 * 0.5;
            assert!(world.map_mut().restore_height(at, height));
        }
        let climber = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let citizen = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        let index = |world: &crate::world::World<'_>, id| {
            u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap()
        };
        let (a, b) = (index(&world, climber), index(&world, citizen));
        for i in [a, b] {
            world.unit_mut(i).speed = 1.5;
        }
        let up = world.units()[a as usize];
        let climb = world.climb(&up).store();
        assert!((climb - core::f32::consts::PI / 6.0).abs() < 1.0e-3, "30 degrees: {climb}");
        assert!(world.slowed_by_slope(&up, 2.0), "1.5 is over half of 2");
        assert!(!world.slowed_by_slope(&up, 3.0), "1.5 is within half of 3");
        assert!(!world.slowed_by_slope(&world.units()[b as usize], 2.0), "insensitive");
        world.unit_mut(a).yaw = core::f32::consts::PI;
        let down = world.units()[a as usize];
        assert!(world.climb(&down) < 0.0 && !world.slowed_by_slope(&down, 2.0), "downhill");
    }

    /// Child Citizen 0x02000018 in neoee-14 (`notes/parity.md` 7.13): from a standstill at
    /// (68.51178, 62.01147), facing yaw 3.101754, toward its goal on tile (68, 62) behind it,
    /// five ticks of Advance leave it where the original's tick-6 dump has it, (68.507050,
    /// 61.997406) in tile row 61, at 0.1 tiles a second and turning at -3.054327 radians a
    /// second. The speed controller reads the turn's new rate: with the old one the first tick
    /// brakes and the unit is one step behind, still in row 62.
    #[test]
    fn a_child_citizen_walks_as_the_original_dump_says() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        class.inner_collision_sphere = 0.3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 68.511_78, 62.011_47, None).unwrap();
        let index = u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap();
        let unit = world.unit_mut(index);
        unit.yaw = 3.101_754;
        (unit.waypoints[0], unit.waypoint_count, unit.waypoint_next) = ((68, 62), 1, 0);
        for _ in 0..5 {
            world.steer(index);
        }
        let unit = world.units()[index as usize];
        assert!((unit.x - 68.507_05).abs() < 2.0e-6, "x {}", unit.x);
        assert!((unit.y - 61.997_406).abs() < 2.0e-6, "y {}", unit.y);
        assert!((unit.speed - 0.1).abs() < 1.0e-6, "speed {}", unit.speed);
        assert!((unit.yaw_rate + 3.054_327).abs() < 1.0e-5, "rate {}", unit.yaw_rate);
        assert_eq!(unit.tile(), (68, 61), "across into row 61");
    }

    /// Child Citizen 0x02000019 on its straight leg to (67.5, 61.5) in neoee-20 and neoee-21
    /// (`notes/parity.md` 7.15): from where the port has it after tick 109, two ticks take it
    /// across into column 67 at the original's tick-111 dump, (67.009071, 61.561932). The turn
    /// starts from the facing read back through the tables, so each tick meets a small error
    /// and turns by it, the rate alternating as the dumps show it (−0.610865 after tick 110,
    /// −0 after 111); a turn from the yaw itself meets none.
    #[test]
    fn a_child_citizen_turns_from_its_read_back_facing() {
        let mut fixture = crate::world::tests::Fixture::sized(128);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        class.inner_collision_sphere = 0.3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 66.969_38, 61.566_944, None).unwrap();
        let index = u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap();
        let unit = world.unit_mut(index);
        (unit.yaw, unit.yaw_rate, unit.speed) = (-1.696_185_7, -2.666_018_5e-8, 0.4);
        (unit.waypoints[0], unit.waypoints[1]) = ((67, 61), (68, 62));
        (unit.waypoint_count, unit.waypoint_next) = (2, 0);
        unit.waypoint_lengths[..2].copy_from_slice(&[1.4, 2.8]);
        assert_ne!(super::heading(-1.696_277_7), -1.696_277_7, "the tables move a facing");
        world.steer(index);
        let after = world.units()[index as usize];
        assert!((after.yaw_rate + 0.610_865).abs() < 1.0e-5, "rate {}", after.yaw_rate);
        assert_eq!(after.tile(), (66, 61), "still in column 66");
        world.steer(index);
        let unit = world.units()[index as usize];
        assert!((unit.x - 67.009_07).abs() < 4.0e-6, "x {}", unit.x);
        assert!((unit.y - 61.561_93).abs() < 4.0e-6, "y {}", unit.y);
        assert!(unit.yaw_rate.abs() < 1.0e-6, "rate {}", unit.yaw_rate);
        assert_eq!(unit.tile(), (67, 61), "across into column 67");
    }

    /// The yaw read back through a pitched transformation (`UpdateYaw` 005484d9 through a
    /// tilted unit's or a bobbing ship's `+0x130`): with no pitch it is the level read-back
    /// exactly; with a pitch the stored products `cos p·sin y` and `cos p·cos y` keep the
    /// facing (here, through the engine's tables, to the bit for every yaw tried).
    #[test]
    fn a_pitch_moves_the_read_back_facing() {
        for step in 0..2000u16 {
            let yaw = -3.1 + f32::from(step) * 0.0031;
            assert_eq!(super::pitched_heading(yaw, 0.0), super::heading(yaw), "level");
            for pitch in [0.3, -0.7] {
                let pitched = super::pitched_heading(yaw, pitch);
                assert!((pitched - super::heading(yaw)).abs() < 1.0e-5, "the same facing");
            }
        }
    }

    /// A unit that arrived still moving coasts (`EEPMLand::UpdateStop`): from 0.032346 tiles a
    /// second at acceleration 0.4 it drifts one step of 0.012346 · 0.05 along its facing, as
    /// 0x02000018 does after going Idle in neoee-15, then stops where it stands; a unit at rest
    /// does not move at all.
    #[test]
    fn a_unit_coasts_to_a_stop() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 68.493_09, 62.452_39, None).unwrap();
        let index = u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap();
        (world.unit_mut(index).yaw, world.unit_mut(index).speed) = (-0.143_968, 0.032_346);
        world.coast(index);
        let unit = world.units()[index as usize];
        assert!((unit.speed - 0.012_346).abs() < 1.0e-6, "speed {}", unit.speed);
        assert!((unit.y - 62.453).abs() < 2.0e-6, "y {}", unit.y);
        assert!((unit.x - 68.493_18).abs() < 2.0e-6, "x {}", unit.x);
        world.coast(index);
        let stopped = world.units()[index as usize];
        assert_eq!((stopped.speed, stopped.x, stopped.y), (0.0, unit.x, unit.y), "stopped there");
        world.coast(index);
        assert_eq!(world.units()[index as usize].x, unit.x, "at rest it stays");
    }

    /// A unit's last waypoint is taken as an earlier one when its goal queue holds two goals or
    /// more under a location head (here an auto waypoint leading to an attack), or, for land,
    /// under an exploration; a lone location goal keeps the last waypoint's rule.
    #[test]
    fn a_location_with_more_behind_it_leads_on() {
        use crate::behavior::{Facing, Goal, Point, Target};
        let location = Target::Location { x: 4, y: 5, point: Point::Centre, facing: Facing::NONE };
        let mut unit = crate::units::Unit {
            goal: Goal { target: location, ..Goal::default() },
            ..Default::default()
        };
        assert!(!leads_on(&unit, true), "a lone location");
        unit.chain.count = 1;
        unit.chain.tiles[0] = (4, 5);
        unit.chain.routed = Some((2, 7, 0));
        unit.chain.order = Goal { target: Target::Unit { id: 7, tile: (9, 9) }, ..Goal::default() };
        assert!(leads_on(&unit, false), "an auto waypoint with its order behind");
        let explore = Target::explore((1, 1));
        let explorer = crate::units::Unit {
            goal: Goal { target: explore, ..Goal::default() },
            ..Default::default()
        };
        assert!(leads_on(&explorer, true) && !leads_on(&explorer, false), "land only");
    }

    /// A ship reaches a waypoint within 0.05 anywhere, or on its tile within its collision
    /// radius; on the last waypoint a radius under 2 does not count.
    #[test]
    fn ships_arrive_within_their_radius() {
        assert!(naval_arrival(0.04, false, true, 0.5), "close enough anywhere");
        assert!(naval_arrival(0.4, true, false, 0.5), "on the tile, within the radius");
        assert!(!naval_arrival(0.4, false, false, 0.5), "off the tile");
        assert!(!naval_arrival(0.6, true, false, 0.5), "beyond the radius");
        assert!(!naval_arrival(0.4, true, true, 0.5), "the last waypoint wants 0.05");
        assert!(naval_arrival(0.4, true, true, 2.5), "unless the ship is large");
        // `EEUCNavalTransport::IsAtWaypoint` 00607830: the transport's own test.
        assert!(transport_arrival(0.04, false, true, 0.5), "close enough anywhere");
        assert!(transport_arrival(0.4, true, false, 0.5), "on the tile, within the radius");
        assert!(!transport_arrival(0.4, false, false, 0.5), "off the tile");
        assert!(!transport_arrival(0.6, true, false, 0.5), "beyond the radius");
        assert!(!transport_arrival(0.4, true, true, 2.5), "a large transport still wants 0.05");
        assert!(!transport_arrival(0.04, true, false, 0.01), "the radius alone on the tile");
        // `EEUCNavalBuilding::IsAtWaypoint` 00606c39: the carrier's.
        assert!(carrier_arrival(0.7, true), "anywhere on the tile");
        assert!(carrier_arrival(0.05, false), "close enough anywhere");
        assert!(!carrier_arrival(0.06, false), "off the tile");
    }

    /// A land unit a hair short of its waypoint still turns toward it: the distance counts as
    /// 0, but the yaw controller is handed the real points (0054d7ae).
    #[test]
    fn a_unit_almost_there_still_turns() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        let mut world = fixture.world(3);
        // 0.04 east of the centre, facing north: the waypoint lies to the west, the left.
        let id = world.spawn(1, 1, 30.54, 30.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.waypoints[0], unit.waypoint_count, unit.waypoint_next) = ((30, 30), 1, 0);
        (unit.yaw, unit.yaw_rate, unit.arrived) = (0.0, 0.0, false);
        world.steer(index);
        let turned = world.units()[crate::map::index(index)];
        assert!(turned.yaw > 0.0, "turned to the left: {}", turned.yaw);
        assert!(turned.yaw_rate > 0.0, "and keeps the rate");
    }

    /// A land unit reaches its last waypoint only within 0.05 (a zero distance), and one before
    /// it within its collision sphere on its tile, or within 0.05 inside the sphere elsewhere;
    /// past the sphere, however close, it has not.
    #[test]
    fn land_units_arrive_within_their_sphere() {
        assert!(land_arrival(0.0, false, true, 0.5), "the last waypoint, within 0.05");
        assert!(!land_arrival(0.05, true, true, 0.5), "a stored 0.05 is not within it");
        assert!(land_arrival(0.4, true, false, 0.5), "on the tile, within the sphere");
        assert!(!land_arrival(0.4, false, false, 0.5), "off the tile");
        assert!(land_arrival(0.04, false, false, 0.5), "near enough inside the sphere");
        assert!(!land_arrival(0.04, true, false, 0.03), "beyond a tiny sphere");
    }

    /// The cumulative lengths (`PushWaypoint` 005e8bac): the nearest waypoint's is the 3D
    /// distance from where the unit stands, its double root stored, each later one's the one
    /// before's plus the segment's stored root, summed forward to the path's end. Each equals
    /// that double computation; the nearest differs from the `f32` sum and root for some
    /// positions. The remaining length (`GetRemainingPathLength_005ec655`) is the back's less
    /// the length before the front, so it falls by a segment as each waypoint is passed.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn path_lengths_sum_forward_from_the_unit() {
        let mut unit = crate::units::Unit::default();
        let path = [(4u16, 6u16), (5, 7), (6, 7), (7, 8)];
        unit.waypoints[..path.len()].copy_from_slice(&path);
        unit.waypoint_count = 4;
        let root2 = core::f64::consts::SQRT_2 as f32;
        let mut differing = 0u32;
        for step in 0..3000u16 {
            (unit.x, unit.y, unit.z) = (3.1 + f32::from(step) * 0.000_29, 5.3, 0.37);
            let lengths = path_lengths(&unit);
            let (dx, dy) = (4.5 - f64::from(unit.x), 6.5 - f64::from(unit.y));
            let dz = -f64::from(unit.z);
            let near = (dz * dz + dy * dy + dx * dx).sqrt() as f32;
            assert_eq!(lengths[0], near);
            assert_eq!(lengths[1], lengths[0] + root2, "(4, 6) to (5, 7)");
            assert_eq!(lengths[2], lengths[1] + 1.0, "(5, 7) to (6, 7)");
            assert_eq!(lengths[3], lengths[2] + root2, "(6, 7) to (7, 8)");
            let (fx, fy, fz) = (4.5 - unit.x, 6.5 - unit.y, -unit.z);
            differing += u32::from(sqrt(fx * fx + fy * fy + fz * fz) != near);
        }
        assert!(differing > 0, "the f32 sum shows somewhere");
        unit.waypoint_lengths = path_lengths(&unit);
        let lengths = unit.waypoint_lengths;
        assert_eq!(unit.remaining_path_length(), lengths[3], "from where the unit stood");
        unit.pass_waypoint();
        assert_eq!(unit.remaining_path_length(), lengths[3] - lengths[0], "from (4, 6)");
        unit.pass_waypoint();
        unit.pass_waypoint();
        assert_eq!(unit.remaining_path_length(), lengths[3] - lengths[2], "the last segment");
        (unit.waypoint_next, unit.waypoint_base) = (0, 0.25);
        assert_eq!(unit.remaining_path_length(), lengths[3] - 0.25, "a saved front's base");
    }
}
