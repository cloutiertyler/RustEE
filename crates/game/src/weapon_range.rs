//! Whether a unit's weapon reaches its target (`UnitInWeaponRange_005f0ce8`, condition 2013;
//! `notes/combat.md` 2.2), as the original tests it once the world has the models.
//!
//! With the stats' range `r` (`stats+0x9c`) not 0 and the target's hit points above 0:
//!
//! - a hand-to-hand class (`class+0x61a`) asks the melee reach (`FUN_00631935`,
//!   `World::melee_reaches`);
//! - a class with no projectile, or one whose projectile is not an arrow or shell (unit class
//!   9) nor a bomb (11), fires a direct weapon (`DirectWeaponInRange_00631444`): the squared
//!   flat distance from its position to the target's aim point, stored, at most `r²` (stored);
//!   for a building (class slot `+0x54`), less the square of half its inner sphere
//!   (`class+0x474 · 0.5`), compared on the stack (006314b1 to 006314c0);
//! - an arrow, shell or bomb (`ProjectileWeaponCanHit_0063189c`): the same distance, unrounded,
//!   at most `(c + r)²` on the stack, `c` the unit's collision radius (`+0x244`, the inner
//!   sphere in the port); then each weapon mount of its animation in turn, from the one
//!   `+0x2e8` names, until one has an arc: the trajectory (`SolveProjectileTrajectory_0062cbb3`)
//!   from the mount's muzzle (`FUN_00630a9e`, `World::muzzle`) to the aim point. The mount
//!   tested last stays in `+0x2e8`, so the next shot leaves from the mount that found the arc,
//!   or from the one before the first tried when none did.
//!
//! After either test (for a lobbed weapon, after each mount's arc) the original asks for a
//! clear line of fire (`FUN_00637f5a`, `crate::line_of_fire`) unless the class shoots over
//! obstacles (`class+0x5e9`) or may shoot high (`stats+0x15c`). Without the models the
//! port keeps its stand-in, centre to centre with both outer spheres (`World::within`)
//! **[port]**.

use crate::scalar::X87;
use crate::units::{Unit, is_building};
use crate::world::World;

/// The unit class of arrows and shells (`class+0x4b4` 9).
const ARROW_KIND: i32 = 9;
/// The unit class of bombs (`class+0x4b4` 0xb).
const BOMB_KIND: i32 = 11;
/// Half the target's inner sphere is a building's allowance (`DAT_00824ad0`).
const HALF: f32 = 0.5;

/// How a class's weapon is tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weapon {
    Melee,
    Direct,
    Lobbed,
}

/// The squared flat distance from `from` to `to`, `(0 + dy²) + dx²` unrounded, as
/// `GE3DPoint::DistanceToSquared` returns it with both heights 0
/// (`SquaredDistanceToAimPoint_00633541`).
pub(crate) fn flat_squared(from: (f32, f32), to: (f32, f32)) -> X87 {
    let (dx, dy) = (X87::load(to.0) - from.0, X87::load(to.1) - from.1);
    let squared = X87::load(0.0) + dy * dy + dx * dx;
    assert!(squared >= 0.0, "a square");
    assert!(squared.double().is_finite(), "positions on the map");
    squared
}

/// `DirectWeaponInRange_00631444`'s distance test: `squared` stored, against `range²` stored; for
/// a building target less `(sphere · 0.5)²` first, that half, its square and the difference all
/// on the stack to the compare (006314b1 to 006314c0).
pub(crate) fn direct_reaches(squared: X87, range: f32, building: Option<f32>) -> bool {
    assert!(range.is_finite(), "a range");
    let limit = (X87::load(range) * range).store();
    let mut distance = X87::load(squared.store());
    if let Some(sphere) = building {
        let half = X87::load(sphere) * HALF;
        distance = -(half * half) + distance;
    }
    assert!(limit >= 0.0, "a square");
    distance <= limit
}

/// The lobbed weapons' first test (005f0ce8): `squared` against `(collision + range)²` on the
/// stack.
pub(crate) fn lobbed_reaches(squared: X87, collision: f32, range: f32) -> bool {
    assert!(collision >= 0.0 && range > 0.0, "a radius and a range");
    let reach = X87::load(collision) + range;
    let holds = squared <= reach * reach;
    assert!(reach >= 0.0, "a reach");
    holds
}

/// The order `005f0ce8` tries `count` mounts in from mount `start`: `start`, then each next one
/// (wrapping) until `start` comes round again; one mount when `count` is 1 or less.
pub(crate) fn next_tried(start: u32, current: u32, count: u32) -> Option<u32> {
    assert!(count <= 1 || current < count, "a mount of the animation");
    if count <= 1 {
        return None;
    }
    let next = (current + 1) % count;
    assert!(next < count, "wrapped");
    (next != start).then_some(next)
}

impl World<'_> {
    /// How `unit`'s class fires: hand to hand, a direct weapon, or a lobbed projectile.
    pub(crate) fn weapon_of(&self, unit: &Unit) -> Weapon {
        let class = self.class_of(unit);
        if class.melee {
            return Weapon::Melee;
        }
        let shell = usize::try_from(class.projectile)
            .ok()
            .filter(|p| *p > 0)
            .and_then(|p| self.rules.classes.get(p));
        let lobbed = shell.is_some_and(|s| s.unit_class == ARROW_KIND || s.unit_class == BOMB_KIND);
        assert!(!class.melee, "a ranged class");
        assert!(shell.is_none_or(|s| s.unit_class >= 0), "a projectile's kind");
        if lobbed { Weapon::Lobbed } else { Weapon::Direct }
    }

    /// UnitInWeaponRange (`UnitInWeaponRange_005f0ce8`) for unit `index` and the unit at
    /// `target`, with the models; `None` without them, for the caller's stand-in. May move the
    /// unit's weapon mount (`+0x2e8`).
    pub(crate) fn unit_in_weapon_range(&mut self, index: u32, target: u32) -> Option<bool> {
        self.models?;
        let unit = self.units()[crate::map::index(index)];
        let aimed = self.units()[crate::map::index(target)];
        let range = self.class_of(&unit).range;
        if range == 0.0 || aimed.hit_points == 0 {
            return Some(false);
        }
        let aim = self.struck_point(&aimed);
        let squared = flat_squared((unit.x, unit.y), (aim[0], aim[1]));
        let reaches = match self.weapon_of(&unit) {
            Weapon::Melee => self.melee_reaches(&unit, &aimed),
            Weapon::Direct => {
                let target_class = self.class_of(&aimed);
                let building =
                    is_building(target_class).then_some(target_class.inner_collision_sphere);
                direct_reaches(squared, range, building) && self.fire_clear(&unit, &aimed)
            }
            Weapon::Lobbed => {
                let collision = unit.collision_radius;
                lobbed_reaches(squared, collision, range)
                    && self.some_mount_reaches(index, target, aim)
            }
        };
        assert!(!unit.deleted, "still in the world");
        assert!(range.abs() > 0.0, "a weapon with a range");
        Some(reaches)
    }

    /// `005f0ce8`'s walk over unit `index`'s mounts: each tried by
    /// `ProjectileWeaponCanHit_0063189c` against `aim`, the last tried left as its mount.
    fn some_mount_reaches(&mut self, index: u32, target: u32, aim: [f32; 3]) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let count = self.mount_count(&unit);
        let start = u32::from(unit.weapon_mount);
        let mut current = start;
        for _ in 0..crate::models::MOUNTS_PER_ANIMATION_MAX {
            let mount = u8::try_from(current).expect("fewer mounts than a byte holds");
            self.units[crate::map::index(index)].weapon_mount = mount;
            if self.mount_reaches(index, target, aim) {
                return true;
            }
            match next_tried(start, current, count) {
                Some(next) => current = next,
                None => return false,
            }
        }
        assert!(count as usize <= crate::models::MOUNTS_PER_ANIMATION_MAX, "a bounded walk");
        false
    }

    /// The line of fire after a range test (`DirectWeaponInRange_00631444`,
    /// `ProjectileWeaponCanHit_0063189c`): clear for a class that shoots over obstacles
    /// (`class+0x5e9`) or may shoot high (`stats+0x15c`), else when `FUN_00637f5a` finds no
    /// block between `unit` and `target`.
    pub(crate) fn fire_clear(&self, unit: &Unit, target: &Unit) -> bool {
        let class = self.class_of(unit);
        if class.ignores_line_of_fire || class.shoots_high {
            return true;
        }
        let found = self.line_of_fire(unit, target);
        assert!(!class.ignores_line_of_fire, "a class that tests the line");
        assert!(!unit.deleted, "still in the world");
        found.is_none_or(|w| !w.blocked)
    }

    /// `ProjectileWeaponCanHit_0063189c` for unit `index` at its current mount: an arc from its
    /// launch point ([`World::weapon_launch_point`]) to `aim`, then a clear line of fire to `target`. A class without a thrown
    /// projectile's speed or weight passes **[port: none ships]**.
    pub(crate) fn mount_reaches(&self, index: u32, target: u32, aim: [f32; 3]) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let Some((speed, gravity, high)) = self.throw(&unit) else { return true };
        let Some(muzzle) = self.weapon_launch_point(&unit) else { return true };
        let distance = crate::motion::waypoint_distance((muzzle[0], muzzle[1]), (aim[0], aim[1]));
        let rise = X87::load(aim[2]) - muzzle[2];
        let arc = crate::shots::launch_angle(gravity, speed, distance, rise, high);
        assert!(speed > 0.0 && gravity > 0.0, "a thrown projectile");
        assert!(muzzle.iter().all(|v| v.is_finite()), "a muzzle");
        arc.is_some() && self.fire_clear(&unit, &self.units()[crate::map::index(target)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    /// The mounts are tried from the current one round to the one before it, and a single
    /// mount once (005f0ce8's loop).
    #[test]
    fn the_mounts_are_tried_round_from_the_current() {
        let mut tried = [0u32; 8];
        let (start, count) = (2u32, 5u32);
        let (mut current, mut n) = (start, 0usize);
        loop {
            tried[n] = current;
            n += 1;
            match next_tried(start, current, count) {
                Some(next) => current = next,
                None => break,
            }
        }
        assert_eq!(tried[..n], [2, 3, 4, 0, 1]);
        assert_eq!(next_tried(0, 0, 1), None);
        assert_eq!(next_tried(0, 0, 0), None);
    }

    /// A direct weapon reaches at the range exactly; a building's half sphere is allowed; a
    /// lobbed weapon adds the collision radius before squaring.
    #[test]
    fn the_distance_tests_follow_the_original() {
        let squared = flat_squared((0.0, 0.0), (3.0, 4.0));
        assert_eq!(squared.store(), 25.0);
        assert!(direct_reaches(squared, 5.0, None));
        assert!(!direct_reaches(squared, 4.9, None));
        // 25 - (2 * 0.5)² = 24 <= 4.9² = 24.01.
        assert!(direct_reaches(squared, 4.9, Some(2.0)));
        assert!(lobbed_reaches(squared, 0.5, 4.5));
        assert!(!lobbed_reaches(squared, 0.4, 4.5));
    }

    /// A building's allowance is taken on the stack (006314b1 to 006314c0, no store before the
    /// compare): with a sphere of 2.1, the squared distance `0x421468f6` less 1.05² is a
    /// millionth over 6², which a store would round to 36 and into range.
    #[test]
    fn a_buildings_allowance_is_not_rounded() {
        let squared = X87::load(f32::from_bits(0x4214_68f6));
        assert!(!direct_reaches(squared, 6.0, Some(2.1)), "a hair out of range");
        let nearer = X87::load(f32::from_bits(0x4214_68f5));
        assert!(direct_reaches(nearer, 6.0, Some(2.1)), "the next one down is in");
    }

    /// How a class fires (`005f0ce8`): a hand-to-hand class is melee whatever it carries, a
    /// class with no projectile or a projectile of another kind is direct, and arrows and
    /// shells (unit class 9) and bombs (11) are lobbed.
    #[test]
    fn a_class_fires_by_its_projectile() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        fixture.classes[1].melee = true;
        fixture.classes[1].projectile = 3;
        fixture.classes[2].projectile = 0;
        fixture.classes[3].unit_class = ARROW_KIND;
        fixture.classes[4].projectile = 3;
        let mut world = fixture.world(1);
        let weapon = |world: &mut World<'_>, class: u16| {
            let id = world.spawn(1, class, 5.5, 5.5, None).unwrap();
            world.weapon_of(world.unit(id).unwrap())
        };
        assert_eq!(weapon(&mut world, 1), Weapon::Melee);
        assert_eq!(weapon(&mut world, 2), Weapon::Direct, "no projectile");
        assert_eq!(weapon(&mut world, 4), Weapon::Lobbed, "an arrow");
    }

    /// The projectile's kind decides: a bomb is lobbed, any other kind is direct.
    #[test]
    fn bombs_are_lobbed_and_other_projectiles_direct() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        fixture.classes[1].projectile = 3;
        fixture.classes[2].projectile = 4;
        fixture.classes[3].unit_class = BOMB_KIND;
        fixture.classes[4].unit_class = 5;
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let second = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
        assert_eq!(world.weapon_of(world.unit(first).unwrap()), Weapon::Lobbed);
        assert_eq!(world.weapon_of(world.unit(second).unwrap()), Weapon::Direct);
    }

    /// Without the models the original's test cannot run, so the port answers `None` and the
    /// caller's stand-in decides (`[port]` in the module's note).
    #[test]
    fn without_models_the_answer_is_left_to_the_stand_in() {
        use crate::world::tests::Fixture;
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let second = world.spawn(2, 1, 6.5, 5.5, None).unwrap();
        assert_eq!(world.unit_in_weapon_range(first, second), None);
    }

    /// The squared distance is the sum of the two squares whichever way it runs.
    #[test]
    fn the_flat_distance_is_symmetric() {
        let there = flat_squared((1.0, 2.0), (4.0, 6.0));
        let back = flat_squared((4.0, 6.0), (1.0, 2.0));
        assert_eq!(there.store(), 25.0);
        assert_eq!(there.store(), back.store());
        assert_eq!(flat_squared((7.0, 7.0), (7.0, 7.0)).store(), 0.0);
    }

    /// The direct test's limit is `range²` stored, and the building's allowance is taken from
    /// the stored distance: a target exactly at the limit is in, one a step past is out, and a
    /// big building brings a far target in.
    #[test]
    fn a_direct_weapon_is_tested_at_its_limit() {
        let at = |distance: f32| flat_squared((0.0, 0.0), (distance, 0.0));
        assert!(direct_reaches(at(10.0), 10.0, None), "exactly at the range");
        assert!(!direct_reaches(at(10.01), 10.0, None), "past it");
        // A building of sphere 8 allows 16 off the squared distance: 11² - 16 = 105 > 100.
        assert!(!direct_reaches(at(11.0), 10.0, Some(8.0)));
        // Sphere 10 allows 25: 11² - 25 = 96 <= 100.
        assert!(direct_reaches(at(11.0), 10.0, Some(10.0)));
    }
}
