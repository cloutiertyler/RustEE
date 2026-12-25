//! Turning to face a target before firing (`notes/combat.md` 2.2 and 2.7, `notes/movement.md`
//! 1.5). An attacking unit turns in place toward its target at its class's turn rate
//! (`EEPMLand::TurnTowardTarget` 0054da82, physics action 1), and its script fires only once the
//! target lies inside its firing arc (`IsPointInsideFiringArc_0061fcaf`): EnemyUnitInsideFiringArch
//! and LocationInsideFiringArch within half the arc, FacingEnemyUnit within 2.5°.
//!
//! The facing every test and turn uses is the unit's yaw plus its class's yaw offset
//! (`class+0x458`); a class that may face backward (`class+0x5f5`) also accepts, and turns to,
//! that facing rotated by π when it is nearer. A class without an angular speed or angular
//! acceleration in the data turns at once, as it walks (`crate::motion`).

use crate::classes::Class;
use crate::motion::wrap;
use crate::scalar::{X87, atan2};
use crate::turrets::{Rows, apply, level, normalized};
use crate::units::Unit;
use crate::world::World;

const PI: f32 = core::f32::consts::PI;
/// A whole turn (`DAT_00828018`).
const TWO_PI: f32 = core::f32::consts::TAU;
/// A firing arc of a whole turn fires all round (`DAT_00828018`, 2π).
const ALL_ROUND: f32 = core::f32::consts::TAU;
/// The arc the class build gives a record whose arc is 0 (`0061c646`: `0x3eb2b8c3`, 20°).
pub const FIRING_ARC_DEFAULT: f32 = f32::from_bits(0x3eb2_b8c3);
/// How near the facing must be for FacingEnemyUnit (`DAT_0083208c`: `0x3d32b8c3`, 2.5°).
pub const FACING_TOLERANCE: f32 = f32::from_bits(0x3d32_b8c3);

const _: () = assert!(FIRING_ARC_DEFAULT > FACING_TOLERANCE);
const _: () = assert!(FIRING_ARC_DEFAULT < PI);

/// A record's firing arc as the class build keeps it: 0 becomes 20°; a value that is not a
/// finite positive angle is read as 0 too.
pub fn firing_arc(radians: f32) -> f32 {
    let arc = if radians.is_finite() && radians > 0.0 { radians } else { FIRING_ARC_DEFAULT };
    assert!(arc > 0.0 && arc.is_finite());
    assert!(arc == radians || arc == FIRING_ARC_DEFAULT, "kept or defaulted");
    arc
}

/// The heading error a unit facing `yaw` turns through toward the heading `desired`
/// (`EEPhysicsModel::Turn_00548266` with its facing flag): from the facing with the class's
/// offset, or from the backward facing when the class allows it and that is nearer. Both are
/// wrapped into `[−π, π]` once, in the original's x87 order (005482e1 to 005483ce): the facing
/// is stored, tested unrounded and wrapped from the stored value, and kept on the stack; the
/// error is that difference wrapped and stored once; the backward error is stored, then wrapped
/// by an unrounded test below and a stored test above, and stored again.
pub fn turning_error(class: &Class, yaw: f32, desired: f32) -> f32 {
    assert!(yaw.is_finite() && desired.is_finite(), "headings are finite");
    let sum = X87::load(class.facing_yaw_offset) + yaw;
    let stored = X87::load(sum.store());
    let facing = if sum > PI {
        stored - TWO_PI
    } else if stored < -PI {
        stored + TWO_PI
    } else {
        stored
    };
    let mut error = crate::motion::wrapped(X87::load(desired) - facing);
    if class.can_face_backward {
        let turned = facing + PI;
        let turned = if turned > PI {
            turned - TWO_PI
        } else if turned < -PI {
            turned + TWO_PI
        } else {
            turned
        };
        let difference = X87::load(desired) - turned;
        let stored = difference.store();
        let backward = if difference < -PI {
            (X87::load(stored) + TWO_PI).store()
        } else if stored > PI {
            (X87::load(stored) - TWO_PI).store()
        } else {
            stored
        };
        if backward.abs() < error.abs() {
            error = backward;
        }
    }
    assert!(error.abs() <= PI + 1.0e-4, "wrapped");
    assert!(!class.can_face_backward || error.abs() <= PI / 2.0 + 1.0e-4, "the nearer facing");
    error
}

/// Whether `point` lies within `limit` of the facing of a unit whose transformation is `body`
/// (`IsPointInsideFiringArc_0061fcaf`): always when the unit stands on the point or fires all
/// round; else when the angle to the point is at most `limit`, or, for a class that may face
/// backward, when the angle's distance from π (stored) is. The angle is the arc cosine of the
/// normalized direction to the point times the facing, the forward axis turned by the class's
/// offset and then by the body, its height dropped and normalized: their product held to
/// `[−1, 1]` and stored, its arc cosine on the stack (0061fd7d to 0061fed7, as
/// `crate::turrets` takes each turret's).
fn within(class: &Class, body: &Rows, point: (f32, f32), limit: f32) -> bool {
    let from = (body[3], body[7]);
    if point == from || class.firing_arc == ALL_ROUND {
        return true;
    }
    assert!(limit > 0.0 && limit.is_finite(), "a limit");
    let to =
        normalized((X87::load(point.0) - from.0).store(), (X87::load(point.1) - from.1).store());
    let forward = apply(&level(class.facing_yaw_offset, (0.0, 0.0)), [0.0, 1.0, 0.0], false);
    let turned = apply(body, forward, false);
    let facing = normalized(turned[0], turned[1]);
    let dot = X87::load(0.0) * 0.0 + X87::load(facing.1) * to.1 + X87::load(to.0) * facing.0;
    let held = if dot > 1.0 {
        1.0
    } else if dot < -1.0 {
        -1.0
    } else {
        dot.store()
    };
    let angle = rts_engine::trig::arc_cos(held).abs();
    assert!(angle <= PI, "an angle between two directions");
    angle <= limit || (class.can_face_backward && (angle - PI).abs().store() <= limit)
}

/// Whether `point` is inside the firing arc of a unit whose transformation is `body`: within
/// half the arc (EnemyUnitInsideFiringArch, LocationInsideFiringArch).
pub(crate) fn inside_arc(class: &Class, body: &Rows, point: (f32, f32)) -> bool {
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    let arc = firing_arc(class.firing_arc);
    let inside = within(class, body, point, arc * 0.5);
    assert!(!within(class, body, point, FACING_TOLERANCE) || inside || arc < 0.088);
    inside
}

/// Whether a unit whose transformation is `body` faces `point`: within 2.5° (FacingEnemyUnit).
pub(crate) fn facing(class: &Class, body: &Rows, point: (f32, f32)) -> bool {
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    let faces = within(class, body, point, FACING_TOLERANCE);
    assert!(!faces || inside_arc(class, body, point) || class.firing_arc < 0.088);
    faces
}

/// The speed after a tick of braking in place (`TurnTowardTarget` 0054dca6): `(1·dt)·a` on the
/// stack, taken from the speed, stored, and 0 when the unrounded result is below 0.
pub(crate) fn brake(speed: f32, acceleration: f32, dt: f32) -> f32 {
    assert!(speed.is_finite() && acceleration.is_finite(), "a speed and an acceleration");
    let braked = speed - X87::load(1.0) * dt * acceleration;
    let stored = if braked < 0.0 { 0.0 } else { braked.store() };
    assert!(stored >= 0.0, "never backward");
    stored
}

/// Whether the class turns at once rather than under its turn controller.
fn turns_at_once(class: &Class) -> bool {
    let at_once = class.maximum_angular_velocity <= 0.0 || class.angular_acceleration <= 0.0;
    assert!(at_once || class.maximum_angular_velocity > 0.0);
    assert!(class.angular_acceleration.is_finite(), "a finite turn rate");
    at_once
}

impl World<'_> {
    /// One tick of turning in place toward `point` (physics action 1, `TurnTowardTarget`): the
    /// turn controller steps the yaw toward the target through the class's offset, and the
    /// speed brakes by the getter's acceleration for the tick ([`World::braked_in_place`]); the
    /// drift along the new facing that follows is [`World::turn_in_place`]'s.
    pub(crate) fn turn_toward(&mut self, index: u32, point: (f32, f32)) {
        // Read in place: the unit and its class are a few hundred bytes each, and every unit
        // turning toward a target comes here every tick.
        let held = &self.units[crate::map::index(index)];
        let class = self.class_of(held);
        // Both the controller (`UpdateYaw` 005484d9) and the decay read the yaw back from the
        // transformation, through the tilt it holds.
        let from = self.held_heading(held);
        let (before, at_once) = (held.speed, turns_at_once(class));
        // The getters' rates, a formation's while it keeps one (`crate::active_groups`).
        let (accel, top) = self.rates_of(held).turning();
        let most = self.most_turn_rate(held);
        let speed = self.braked_in_place(held);
        if !self.turrets_of(held).is_empty() {
            // The turrets aim; the body only coasts out of its turn
            // (`DecayAngularVelocity_00548920` in `TurnTowardTarget` 0054db9f).
            let seconds = self.time_step().seconds;
            let (yaw, yaw_rate) =
                crate::turrets::decayed_from(from, held.yaw_rate, accel, top, seconds);
            let turned = self.unit_mut(index);
            (turned.yaw, turned.yaw_rate, turned.speed) = (yaw, yaw_rate, speed);
            self.commit_level(index);
            assert!(speed <= before || before < 0.0, "turning in place never speeds up");
            return;
        }
        let (dx, dy) = (point.0 - held.x, point.1 - held.y);
        // A unit exactly on the point turns to a quarter turn, what `UMArcTan2` (`lle` 1007debb)
        // answers for no direction: `UpdateYaw` 005484d9 tests nothing first.
        let error = turning_error(class, from, atan2(-dx, dy));
        let (yaw, yaw_rate) =
            if at_once { (from + error, 0.0) } else { self.turn_at_yaw(held, from, error) };
        let turned = self.unit_mut(index);
        (turned.yaw, turned.yaw_rate, turned.speed) = (yaw, yaw_rate, speed);
        self.commit_level(index);
        assert!(speed <= before || before < 0.0, "turning in place never speeds up");
        assert!(!at_once || yaw_rate == 0.0, "turned at once");
        assert!(yaw_rate.abs() <= most + 1.0e-5, "the fastest it may turn");
        // A turn still braking the other way may move away from the target, never past it but in
        // a long step.
        let turned = wrap(yaw - from);
        let away = turned * error <= 0.0 || self.long_step();
        assert!(away || turned.abs() <= error.abs() + 1.0e-4, "never past a target");
    }

    /// Whether `point` is inside `unit`'s firing arc (`IsPointInsideFiringArc_0061fcaf` mode
    /// 1): on its turrets when its graphic has any (`crate::turrets`), else on its facing.
    pub(crate) fn inside_arc(&self, unit: &Unit, point: (f32, f32)) -> bool {
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        if !self.turrets_of(unit).is_empty() {
            return self.turrets_inside_arc(unit, point);
        }
        let inside = inside_arc(self.class_of(unit), &self.placement(unit), point);
        assert!(unit.yaw.is_finite(), "a facing");
        inside
    }

    /// Whether `unit` faces `point` (`IsPointInsideFiringArc_0061fcaf` mode 0, FacingEnemyUnit):
    /// with its turrets when its graphic has any, else with its facing.
    pub(crate) fn faces(&self, unit: &Unit, point: (f32, f32)) -> bool {
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        if !self.turrets_of(unit).is_empty() {
            return self.turrets_facing(unit, point);
        }
        let faces = facing(self.class_of(unit), &self.placement(unit), point);
        assert!(unit.yaw.is_finite(), "a facing");
        faces
    }

    /// The point a unit's attack goal aims at: its target's position, or the ground goal's
    /// tile centre; `None` under any other goal. An attack's target is aimed at where it is
    /// kept ([`World::target_place`]), alive or not, deleted, off the map or
    /// replaced this tick ([`World::unit_or_replaced`]).
    pub(crate) fn aim_point(&self, unit: &Unit) -> Option<(f32, f32)> {
        let point = match unit.goal.target {
            crate::behavior::Target::Unit { .. } => {
                let target = self.goal_target(unit).and_then(|t| self.body_named(t));
                target.map(|t| self.target_place(&t))
            }
            crate::behavior::Target::Ground { x, y, point } => Some(point.plane((x, y))),
            crate::behavior::Target::Cast { .. } => self.cast_point(unit),
            _ => None,
        };
        assert!(point.is_none() || unit.goal.is_some(), "only a goal aims");
        assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()));
        point
    }

    /// Where an attack goal's target is aimed at (`IsUnitFacingTarget_0061fc51`,
    /// `EEPMLand::TurnTowardTarget` 0054da82): the goal holds the unit itself (`+0x30`), so its
    /// transformation is read with no test that it lives. A deleted unit's still says where it
    /// lay (`EEComplexUnit::Invalidate` 005e91c3 leaves `+0x130` alone), and one off the map's
    /// is far away. A bird or an airplane past the map's edge is aimed at where it flies, whose
    /// position may lie below 0 (`FUN_0063854f`, [`crate::off_map`]). A simple unit has no
    /// transformation, and is aimed at its tile's centre.
    pub(crate) fn target_place(&self, target: &Unit) -> (f32, f32) {
        let place = if !self.made_complex(target.class) {
            let (x, y) = crate::physics::waypoint(self.anchor(target));
            (f32::from(x) + 0.5, f32::from(y) + 0.5)
        } else if target.held {
            (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP)
        } else {
            (target.x, target.y)
        };
        assert!(place.0.is_finite() && place.1.is_finite(), "a point");
        let beyond = target.held || target.off_map.is_some();
        assert!(beyond || (place.0 >= 0.0 && place.1 >= 0.0), "on the map");
        place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Braking in place rounds `v − (1·dt)·a` once: it equals the double computation stored,
    /// and differs from the two `f32` roundings for some speeds; below zero it is zero.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn braking_in_place_rounds_once() {
        let dt = crate::units::TICK_SECONDS;
        let mut differing = 0u32;
        for step in 1..3000u16 {
            let (speed, accel) =
                (0.5 + f32::from(step) * 0.000_731, 0.37 + f32::from(step) * 0.0013);
            let expected = (f64::from(speed) - f64::from(dt) * f64::from(accel)) as f32;
            assert_eq!(brake(speed, accel, dt), expected);
            differing += u32::from(expected != speed - accel * dt);
        }
        assert!(differing > 0, "two roundings show somewhere");
        assert_eq!(brake(0.01, 2.0, crate::units::TICK_SECONDS), 0.0, "stopped, not backward");
    }

    fn turner() -> Class {
        Class {
            present: true,
            firing_arc: FIRING_ARC_DEFAULT,
            maximum_angular_velocity: 2.0,
            angular_acceleration: 8.0,
            ..Class::default()
        }
    }

    /// A record's 0 arc reads as 20°, as the class build replaces it; a real arc is kept.
    #[test]
    fn a_zero_arc_is_twenty_degrees() {
        assert_eq!(firing_arc(0.0), FIRING_ARC_DEFAULT);
        assert_eq!(firing_arc(f32::NAN), FIRING_ARC_DEFAULT);
        assert_eq!(firing_arc(1.0), 1.0);
        assert_eq!(FIRING_ARC_DEFAULT.to_bits(), 0x3eb2_b8c3, "the original's constant");
        assert_eq!(FACING_TOLERANCE.to_bits(), 0x3d32_b8c3, "the original's constant");
    }

    /// Yaw 0 faces +y. A point 15° off the facing is inside a 40° arc but not a 20° one, and
    /// not faced; one 2° off is faced; a whole-turn arc and the unit's own point always count.
    #[test]
    fn the_arc_and_the_facing_tolerance() {
        let mut class = turner();
        let off = |degrees: f32| {
            let radians = degrees * PI / 180.0;
            (-crate::scalar::sin(radians), crate::scalar::cos(radians))
        };
        assert!(!inside_arc(&class, &level(0.0, (0.0, 0.0)), off(15.0)), "outside 20°");
        assert!(!facing(&class, &level(0.0, (0.0, 0.0)), off(15.0)));
        assert!(facing(&class, &level(0.0, (0.0, 0.0)), off(2.0)), "within 2.5°");
        assert!(inside_arc(&class, &level(0.0, (0.0, 0.0)), off(-9.0)), "either side");
        assert!(inside_arc(&class, &level(2.0, (1.0, 1.0)), (1.0, 1.0)), "on the point");
        class.firing_arc = 40.0 * PI / 180.0;
        assert!(inside_arc(&class, &level(0.0, (0.0, 0.0)), off(15.0)), "inside 40°");
        class.firing_arc = ALL_ROUND;
        assert!(facing(&class, &level(0.0, (0.0, 0.0)), off(180.0)), "all round");
    }

    /// The yaw offset turns the facing every test uses; a class that may face backward faces a
    /// target behind it, and turns the shorter way to put it behind.
    #[test]
    fn offsets_and_backward_facing() {
        let mut class = turner();
        class.facing_yaw_offset = PI / 2.0;
        // Facing yaw 0 plus π/2 looks along −x.
        assert!(facing(&class, &level(0.0, (0.0, 0.0)), (-1.0, 0.0)), "offset facing");
        assert!(!facing(&class, &level(0.0, (0.0, 0.0)), (0.0, 1.0)), "not the bare yaw");
        assert!((turning_error(&class, 0.0, 0.0) + PI / 2.0).abs() < 1.0e-6, "back to +y");
        class.facing_yaw_offset = 0.0;
        assert!(!facing(&class, &level(0.0, (0.0, 0.0)), (0.0, -1.0)), "behind");
        class.can_face_backward = true;
        assert!(facing(&class, &level(0.0, (0.0, 0.0)), (0.0, -1.0)), "behind, facing backward");
        let error = turning_error(&class, 0.0, 0.75 * PI);
        assert!((error + 0.25 * PI).abs() < 1.0e-5, "a quarter back, not three ahead: {error}");
    }

    /// The turning error keeps the original's stores: the facing (yaw plus offset) is wrapped
    /// from its stored value and kept unrounded, the forward error is stored once, and the
    /// backward one is stored, wrapped and stored again. Each equals that double reference,
    /// and across the wrap the earlier all-`f32` order differs for some headings.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn the_turning_error_keeps_its_stores() {
        let wrap64 = |value: f64, test: f64| {
            if test < -f64::from(PI) {
                value + f64::from(TWO_PI)
            } else if test > f64::from(PI) {
                value - f64::from(TWO_PI)
            } else {
                value
            }
        };
        let mut class = turner();
        (class.facing_yaw_offset, class.can_face_backward) = (0.37, true);
        let mut differing = 0;
        for step in 0..4000u16 {
            let (yaw, desired) =
                (3.0 - f32::from(step) * 0.000_93, -2.9 + f32::from(step) * 0.000_7);
            let sum = f64::from(0.37f32) + f64::from(yaw);
            let stored = f64::from(sum as f32);
            let facing = if sum > f64::from(PI) {
                stored - f64::from(TWO_PI)
            } else {
                wrap64(stored, stored)
            };
            let difference = f64::from(desired) - facing;
            let forward = wrap64(difference, difference) as f32;
            let turned = wrap64(facing + f64::from(PI), facing + f64::from(PI));
            let back = f64::from(desired) - turned;
            let back_stored = f64::from(back as f32);
            let backward = if back < -f64::from(PI) {
                (back_stored + f64::from(TWO_PI)) as f32
            } else {
                wrap64(back_stored, back_stored) as f32
            };
            let expected = if backward.abs() < forward.abs() { backward } else { forward };
            assert_eq!(turning_error(&class, yaw, desired), expected, "{yaw} to {desired}");
            let old_facing = wrap(yaw + 0.37);
            let old = wrap(desired - old_facing);
            let old_back = wrap(desired - wrap(old_facing + PI));
            let old = if old_back.abs() < old.abs() { old_back } else { old };
            differing += u32::from(old != expected);
        }
        assert!(differing > 0, "the stores show somewhere");
    }
}
