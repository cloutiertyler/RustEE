//! Whether a bomb dropped now would land on the target (`EEUCAirplane::BombWouldHitTarget`
//! 005fc749; `notes/combat.md` 2.9): UnitInWeaponRange (2013) of an airplane whose projectile
//! is a bomb, while it holds all its class's rounds (`crate::ammunition`).
//!
//! Only an airplane under an attack goal on a unit (`EEUGAttackUnit`) asks; under any other
//! goal the answer is no. The bomb starts at the weapon mount's muzzle (`World::muzzle`) and
//! keeps the airplane's course, as its release does (`EEUCBomb::InitializeFlight` 00600888):
//! the forward axis through the airplane's transformation, its climb taken as 0, at the stats'
//! launch speed (`+0xc0`). The later of the two times it crosses the aim point's height
//! (`GetAimPoint_00633413`) gives the place it falls to, and the bomb would hit when that place
//! is within the stats' splash radius (`+0xa0`) of the aim point:
//!
//! - the radius is halved for an airplane on its last round whose target moves (its speed
//!   `+0x238` more than a ten-thousandth either way), when the radius is above half a tile, so
//!   a single large bomb is dropped closer to a moving target;
//! - otherwise it is a quarter of a tile for an airplane on its last round, and for a class
//!   with no splash.

use crate::scalar::{HALF_PI, X87};
use crate::units::Unit;
use crate::world::World;
use rts_engine::transformation::apply_vector;
use rts_engine::trig;

/// The speeds between which a target stands still (`DAT_0082b140`, `DAT_00827ac0`).
const STILL: f32 = 1.0e-4;
/// A last bomb's share of its splash against a moving target, and the radius above which it is
/// taken; also the half of `½·g·t²` (`DAT_00824ad0`).
const HALF: f32 = 0.5;
/// The radius of a last bomb, and of one with no splash.
const CLOSE: f32 = 0.25;
/// The quadratic formula's four (`DAT_00825988`).
const FOUR: f32 = 4.0;

const _: () = assert!(CLOSE < HALF && STILL > 0.0);

/// How near the aim point the bomb must fall: from the stats' `splash` radius, whether the
/// airplane is on its `last` round, and the target's `speed`.
fn allowed_miss(splash: f32, last: bool, speed: f32) -> f32 {
    assert!(splash >= 0.0, "a radius");
    assert!(!speed.is_nan(), "a speed");
    let moving = !(-STILL..=STILL).contains(&speed);
    if last {
        if moving && splash > HALF { splash * HALF } else { CLOSE }
    } else if splash == 0.0 {
        CLOSE
    } else {
        splash
    }
}

/// When a bomb let go with `down` (tiles a second, downward) passes `rise` above the place it
/// left, falling at twice `half_gravity`: the later root of `½·g·t² + down·t + rise = 0`, each
/// step as 005fc749 stores it. `None` for a height it never reaches.
fn fall_time(down: X87, rise: X87, half_gravity: f32) -> Option<f32> {
    assert!(half_gravity > 0.0, "a bomb falls");
    let discriminant = down * down - rise * half_gravity * FOUR;
    if discriminant < 0.0 {
        return None;
    }
    let root = discriminant.sqrt().store();
    let down = down.store();
    let divisor = half_gravity + half_gravity;
    let later = (X87::load(root) - down) / divisor;
    let earlier = ((-X87::load(down)) - root) / divisor;
    let earlier = earlier.store();
    let time = if later > earlier { later.store() } else { earlier };
    assert!(time >= earlier, "the later root");
    Some(time)
}

/// Where a bomb let go at `muzzle` lands at the height of `aim`: its course from `rows` (the
/// airplane's transformation), its `speed` and half its `gravity`. `None` when it never comes
/// to that height.
fn falls_to(
    rows: &rts_engine::transformation::Rows,
    muzzle: [f32; 3],
    aim: [f32; 3],
    (speed, gravity): (f32, f32),
) -> Option<[f32; 3]> {
    assert!(speed.is_finite() && gravity > 0.0, "a bomb's launch");
    let mut forward = apply_vector(rows, [0.0, 1.0, 0.0]);
    if forward[2] > 0.0 {
        forward[2] = 0.0;
    }
    let half_gravity = gravity * HALF;
    let down = -(X87::load(forward[2]) * speed);
    let time = fall_time(down, X87::load(aim[2]) - muzzle[2], half_gravity)?;
    let yaw = trig::arc_tan2(-forward[0], forward[1]).store();
    let pitch = (trig::arc_cos(-forward[2]) - HALF_PI).store();
    let along = (X87::load(trig::cos(pitch)) * time * speed).store();
    let fallen = X87::load(time) * time * gravity * HALF;
    let drop = (X87::load(forward[2]) * time * speed - fallen).store();
    let course = crate::models::oriented(yaw, 0.0, 0.0, muzzle);
    let travel = apply_vector(&course, [0.0, along, drop]);
    let landing = [muzzle[0] + travel[0], muzzle[1] + travel[1], muzzle[2] + travel[2]];
    assert!(forward[2] <= 0.0, "never climbing");
    assert!(landing.iter().all(|v| v.is_finite()), "a place");
    Some(landing)
}

impl World<'_> {
    /// Whether unit `index` is an airplane whose projectile is a bomb (`class+0x3fc`'s unit
    /// class 11, `EEUCAirplane::EnterAction` 005fc2d2).
    pub(crate) fn drops_bombs(&self, index: u32) -> bool {
        let class = self.class_of(&self.units()[crate::map::index(index)]);
        let shell = usize::try_from(class.projectile).ok().filter(|at| *at > 0);
        let bomb = shell
            .and_then(|at| self.rules.classes.get(at))
            .is_some_and(|shell| shell.unit_class == crate::ballistic::BOMB_KIND);
        crate::physics::model(class.unit_class) == crate::physics::Model::Airplane && bomb
    }

    /// A bomber enters AttackEnemyUnit (`EEUCAirplane::EnterAction` 005fbba0, case 2001): it
    /// takes no command from here (`+0x335`), and an attack on a unit becomes, at the head of
    /// its goals, an attack on the ground where that unit stands now (its aim point,
    /// `GetAimPoint_00633413`, 005fc2f5..005fc33c), the player's byte kept. So it bombs the
    /// place and follows the unit no more.
    pub(crate) fn settle_bombing(&mut self, index: u32) {
        use crate::behavior::{Goal, Point, Target};
        assert!(self.drops_bombs(index), "a bomber");
        self.unit_mut(index).deaf = true;
        let unit = self.units()[crate::map::index(index)];
        let Target::Unit { .. } = unit.goal.target else { return };
        let Some(aimed) = self.target_body(&unit) else { return };
        let point = self.struck_point(&aimed);
        let (x, y) = crate::group_move::goal_tile(self.map(), point);
        let target = Target::Ground { x, y, point: Point::exact(point[0], point[1], point[2]) };
        let goal = Goal { target, player: unit.goal.player, attempts: 0 };
        self.push_goal(index, goal, false);
        assert!(self.units()[crate::map::index(index)].deaf, "it bombs");
    }

    /// Whether a bomb `unit` dropped now would land near enough its attack goal's target
    /// (`BombWouldHitTarget` 005fc749); `None` without the models, for the caller's stand-in.
    /// Whether the target lives is not asked (`GetAimPoint_00633413` reads the goal's unit), so
    /// one another killed earlier in the tick is still bombed.
    pub(crate) fn bomb_would_hit(&self, unit: &Unit) -> Option<bool> {
        let muzzle = self.muzzle(unit)?;
        let crate::behavior::Target::Unit { .. } = unit.goal.target else {
            return Some(false);
        };
        let Some(target) = self.target_body(unit) else { return Some(false) };
        let aim = self.struck_point(&target);
        let class = self.class_of(unit);
        // A bomb that is not thrown (no speed or no weight) has no arc: it would not hit
        // **[port]**, where the original divides by zero.
        let Some((speed, gravity, _)) = self.throw(unit) else { return Some(false) };
        let miss = allowed_miss(class.area_effect, unit.ammunition == 1, target.speed);
        let placed = self.placement(unit);
        let Some(landing) = falls_to(&placed, muzzle, aim, (speed, gravity)) else {
            return Some(false);
        };
        let squared = crate::physical::distance_squared(landing, aim);
        assert!(miss > 0.0, "some miss is allowed");
        Some(X87::load(miss) * miss >= squared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The allowed miss: the splash as it is, half of it for a last round at a moving target
    /// (only above half a tile), and a quarter of a tile for a last round at a still one or a
    /// class with no splash.
    #[test]
    fn a_last_bomb_must_fall_closer() {
        assert_eq!(allowed_miss(3.0, false, 1.0), 3.0);
        assert_eq!(allowed_miss(3.0, false, 0.0), 3.0);
        assert_eq!(allowed_miss(3.0, true, 1.0), 1.5);
        assert_eq!(allowed_miss(3.0, true, -1.0), 1.5);
        assert_eq!(allowed_miss(3.0, true, 0.0), 0.25);
        assert_eq!(allowed_miss(3.0, true, STILL), 0.25, "at the bound it stands");
        assert_eq!(allowed_miss(0.5, true, 1.0), 0.25, "not above half a tile");
        assert_eq!(allowed_miss(0.0, false, 1.0), 0.25);
    }

    /// Dropped 8 above its target with gravity 4 a bomb falls for two seconds (½·4·2² = 8); let
    /// go diving at 7 a second, for one and a half less; and it never reaches a height above a
    /// course that does not climb.
    #[test]
    fn a_bomb_falls_its_height() {
        let fall = |down: f32, rise: f32| fall_time(X87::load(down), X87::load(rise), 2.0);
        assert_eq!(fall(0.0, -8.0), Some(2.0));
        assert_eq!(fall(6.0, -8.0), Some(1.0), "2 + 6 = 8");
        assert_eq!(fall(0.0, 1.0), None);
        assert_eq!(fall(0.0, 0.0), Some(0.0));
    }

    /// A level airplane at height 8 flying north at 3 a second lands its bomb 6 tiles on; one
    /// nose up lets it go level all the same, at its whole speed; one diving drops it shorter.
    #[test]
    fn a_bomb_keeps_its_droppers_course() {
        let aim = [0.0, 0.0, 0.0];
        let muzzle = [10.0, 10.0, 8.0];
        let from = |pitch: f32| {
            let rows = crate::models::oriented(0.0, pitch, 0.0, muzzle);
            falls_to(&rows, muzzle, aim, (3.0, 4.0)).unwrap()
        };
        let level = from(0.0);
        assert!((level[0] - 10.0).abs() < 1.0e-5);
        assert!((level[1] - 16.0).abs() < 1.0e-4, "{level:?}");
        assert!(level[2].abs() < 1.0e-5, "at the aim point's height");
        let climbing = from(0.3);
        assert!((climbing[1] - 16.0).abs() < 1.0e-4, "never climbing");
        let diving = from(-0.5);
        assert!(diving[1] < 16.0 && diving[1] > 10.0);
        assert!(diving[2].abs() < 1.0e-4);
        // Turned a quarter to the west, the bomb goes the same way along -x.
        let west = crate::models::oriented(HALF_PI, 0.0, 0.0, muzzle);
        let west = falls_to(&west, muzzle, aim, (3.0, 4.0)).unwrap();
        assert!((west[0] - 4.0).abs() < 1.0e-4 && (west[1] - 10.0).abs() < 1.0e-4);
    }
}
