//! The checks that stand in for assertions in the functions asked most often.
//!
//! The one-line readers the tick is made of ([`World::unit_at`], [`World::kind`],
//! [`World::map`], `Unit::tile` and the others `metrics-hot.tsv` lists) ran 4.5 million
//! assertions a tick in a large battle, a third of its time (`notes/platform.md` 7.6). What
//! they asserted is asserted here instead: what holds for the world as a whole once a tick
//! ([`World::check_readers`]), what holds for each unit and class with the other whole-table
//! checks every 16th tick ([`World::check_reader_tables`]). What is true of the unit classes'
//! numbers whatever the world holds is a test below.

use crate::units::UNIT_COUNT_MAX;
use crate::upgrades::QUEUE_MAX;
use crate::world::{PLAYER_COUNT_MAX, World};

impl World<'_> {
    /// Asserts what the hot readers rely on of the world as a whole; a few comparisons, asked
    /// as each tick's update starts.
    pub(crate) fn check_readers(&self) {
        assert!(crate::map::index(self.unit_count) <= self.units.len(), "the table holds them");
        assert!(self.unit_count <= UNIT_COUNT_MAX, "a bounded table");
        let classes = self.rules.classes.len();
        assert_eq!(self.stats.len(), PLAYER_COUNT_MAX * classes, "a copy per player slot");
        assert_eq!(self.sight_off >> PLAYER_COUNT_MAX, 0, "a bit a slot");
        assert!(self.step.milliseconds > 0.0 && self.step.seconds > 0.0, "time runs forward");
        assert!((0..60_000).contains(&self.step.milliseconds_rounded), "under a minute");
        self.map.check_shape();
    }

    /// Asserts what the hot readers rely on of each class and living unit; walks both tables.
    pub(crate) fn check_reader_tables(&self) {
        let rules = self.rules.classes.iter().cycle();
        for (class, base) in self.stats.iter().zip(rules) {
            let (own, loaded) = (class.inner_collision_sphere, base.inner_collision_sphere);
            assert_eq!(own.to_bits(), loaded.to_bits(), "no tech changes a collision radius");
            let (top, turn) = (class.maximum_velocity, class.maximum_angular_velocity);
            assert!(top.is_finite() && top >= 0.0, "a class's top speed");
            assert!(turn.is_finite(), "a class's turn rate");
            assert!(usize::from(class.upgrade_queued) <= QUEUE_MAX, "a bounded queue");
        }
        for (_, unit) in self.kept_units().filter(|(_, u)| u.alive) {
            assert!(crate::map::index(unit.id >> 24) < PLAYER_COUNT_MAX, "a player's unit");
            assert!(self.class_of(unit).present, "a living unit's class is in the rules");
            assert!(unit.x.is_finite() && unit.y.is_finite(), "a place");
            assert!(unit.speed >= 0.0 && unit.speed.is_finite(), "a speed");
            assert!(unit.waypoint_next <= unit.waypoint_count || unit.waypoint_count == 0);
            let top = self.top_speed_of(unit);
            assert!(top.is_finite() && top >= 0.0, "its group's pace only slows it");
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::collision::{layer, on_water};
    use crate::physics::{Model, airborne, model};
    use crate::submerged::submerged;
    use crate::swimming::swims;

    /// What the class readers asserted on every call, for every unit class number the game
    /// has (0 to 0x1d) and some it has not: each class moves by one model, only the moving
    /// kinds fly, swim or dive, and what is under water is on water.
    #[test]
    fn every_unit_class_is_of_one_kind() {
        for class in (-2..=64).chain([i32::MIN, i32::MAX]) {
            let moves = model(class);
            assert!(moves == Model::Land || class > 0, "the moving kinds are positive");
            assert!(!airborne(class) || class > 0, "fliers are positive");
            assert!(moves != Model::Helicopter || !airborne(class), "helicopters hover");
            assert!(moves != Model::Airplane || airborne(class), "airplanes fly");
            assert!(!swims(class) || moves == Model::Land, "a sea animal keeps the land model");
            assert!(!submerged(class) || on_water(class), "under water is on water");
            assert!(!submerged(class) || !airborne(class), "nothing under water flies");
            assert!(layer(class) < 8, "three bits");
            assert!(layer(class) & 2 == 0 || layer(class) & 1 != 0, "submerged is on water");
            assert_eq!(layer(class) & 4 != 0, moves == Model::Helicopter, "the flying bit");
            for size in [0, 1, 16, u32::MAX] {
                assert!((1..=16).contains(&crate::contacts::footprint(class, size)));
            }
        }
    }

    /// Buildings and simple objects are told by their unit class, and object 0xdf is complex
    /// whatever its class.
    #[test]
    fn buildings_and_simple_objects_are_told_apart() {
        for unit_class in 0..=0x1d {
            let class = crate::classes::Class { unit_class, ..crate::classes::Class::default() };
            assert!(!crate::units::is_building(&class) || unit_class >= 2, "not a resource");
            assert!(crate::units::is_complex(&class, 0xdf), "object 0xdf is always complex");
            let simple = !crate::units::is_complex(&class, 0);
            assert!(!simple || unit_class <= 1, "only ambients and resources are simple");
        }
    }
}
