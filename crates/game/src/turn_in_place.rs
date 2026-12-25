//! A land unit or a ship turning in place (physics action 1, `EEPMLand::TurnTowardTarget`
//! 0054da82 and `EEPMNaval::TurnTowardTarget` 0054ee13, read with the disassembly; the two are
//! the same code but for the static collision and the ship's bob).
//!
//! - **The aim** is an attack goal's (`EEUGAttackUnit`, cast at 0089fd98) target's position
//!   (`+0x30 → +0x30`, the transformation's `+0x13c` and `+0x14c`; a simple target's tile
//!   centre for land, the goal's own point for a ship), or a heal goal's (`EEUGHealUnit`,
//!   008abe38) healee's (`+0x38`, `FUN_004a9a9e`), or else whatever the goal's own point is
//!   (goal slot 10, `+0x28`: a location's point, the ground's tile centre, a build, gather or
//!   boarding goal's standing point, `crate::behavior::points`).
//! - **The turn**: the unit's graphic (unit slot 21) is asked for its turret count
//!   (`FUN_0040dd91`, the size of the graphic's turret list `+4`, as `EEComplexUnit::virtual_25`
//!   005ed737 sizes the turret angles with). A unit with turrets lets them aim and only decays
//!   its yaw rate (`DecayAngularVelocity_00548920`), whatever the aim; one without turns toward
//!   the aim through the model's yaw controller (slot 7, `+0x1c`, with its turn-only flag). Both
//!   start from the yaw read back from the transformation ([`World::held_heading`]).
//! - **The speed** always brakes, `speed − (1·dt)·accel` on the stack, 0 below 0
//!   (`crate::facing::brake`), and the unit drifts on along its new facing through its static
//!   collision (slot 21: `game::land_collision`, 0054dd11, or `ResolveStaticCollision` 00550300,
//!   [`World::naval_coast`]), even at no speed. When the collision refuses, the original sets
//!   the same yaw again (with the ground's tilt, for a land class that takes it) before it
//!   commits, so the commit is the turned facing either way.
//!
//! The ship's bob that ends it is [`World::hull_bob`], run by the caller.

use crate::behavior::Target;
use crate::physics::Model;
use crate::units::Unit;
use crate::world::World;

impl World<'_> {
    /// One tick of physics action 1 for a land unit or a ship (`TurnTowardTarget` 0054da82,
    /// 0054ee13): turn (or, with turrets, decay the turn), brake, and drift along the new facing.
    pub(crate) fn turn_in_place(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let unit_class = self.class_of(&unit).unit_class;
        // A submarine or sea animal turns as a ship does (`EEPMSubmergedNaval::TurnTowardTarget` 005515ac,
        // `crate::submerged`): a simple target is aimed at by the goal's own point, and the
        // drift goes through its slot 21.
        let model = if crate::submerged::submerged(unit_class) {
            Model::Naval
        } else {
            crate::physics::model(unit_class)
        };
        assert!(matches!(model, Model::Land | Model::Naval), "a land unit, a ship or sea animal");
        let turrets = !self.turrets_of(&unit).is_empty();
        match self.turn_aim(&unit, model) {
            Some(point) => self.turn_toward(index, point),
            // With turrets the yaw rate decays whatever the aim; the point is not read.
            None if turrets => self.turn_toward(index, (unit.x, unit.y)),
            None => {
                self.remove_bob(index);
                self.unit_mut(index).speed = self.braked_in_place(&unit);
            }
        }
        let turned = self.units()[crate::map::index(index)];
        assert!(turned.speed >= 0.0 || unit.speed < 0.0, "braked toward rest");
        let dt = self.time_step().seconds;
        let step = crate::physics::step_components(turned.yaw, turned.speed, dt);
        let to = (turned.x + step.0, turned.y + step.1);
        if model == Model::Naval {
            self.naval_coast(index, step, to);
        } else {
            // The land model's slot 21 (0054dd11), as the stop's ([`World::coast`]).
            let next = if turned.waypoints_left() > 0 {
                turned.waypoints[usize::from(turned.waypoint_next)]
            } else {
                (u16::MAX, u16::MAX)
            };
            let point = self.land_step(index, step, to, next);
            self.relocate_on_grid(index, point);
        }
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same unit");
    }

    /// The speed after a tick of braking in place (`TurnTowardTarget` 0054dca6, 0054ee13):
    /// `speed − (1·dt)·a` with the acceleration the getter answers
    /// (`GetAcceleration_0054a4ca`: a formation's group's, else the unit's own,
    /// [`World::rates_of`]), 0 below 0 ([`crate::facing::brake`]). A rate with no acceleration,
    /// which the port's walk takes as reaching the top speed at once (`crate::motion`), stops at
    /// once here too **[port: no class of the game's data moves without one; the original would
    /// keep the speed and drift on]**.
    pub(crate) fn braked_in_place(&self, unit: &Unit) -> f32 {
        let acceleration = self.rates_of(unit).acceleration;
        let speed = if acceleration > 0.0 {
            crate::facing::brake(unit.speed, acceleration, self.time_step().seconds)
        } else {
            0.0
        };
        assert!(speed >= 0.0, "never backward");
        assert!(speed <= unit.speed || unit.speed < 0.0, "braking never speeds up");
        speed
    }

    /// The point a unit turning in place aims at. An attack goal's (`EEUGAttackUnit`) target is
    /// read through the goal's pointer with no test that it lives (`+0x30 → +0x30`, the
    /// transformation's `+0x13c` and `+0x14c`): a target that died, or went into a building,
    /// is still aimed at where it is, and so is one deleted since, until the unit gives the goal
    /// up at its next EnemyUnitDestroyed: the goal holds a reference to it, and its removal
    /// (`EEUnit::RemoveFromWorld` 0061637d) only puts its complex part in the pool of those to
    /// be used again (`DeactivateUnit_00530913`), its place in it **[sure, `cargo oracle hunt`,
    /// 2026-12-22; that a unit made in that tick may take the part over is not kept]**. One that its
    /// upgrade replaced earlier in the tick is aimed at too: the goal names the old unit until the
    /// tick's end repoints it ([`World::unit_or_replaced`]; deathmatch 1124, tick 15,212). A simple
    /// target (no complex part, `+0x30` null: a unit the factory makes simple) is aimed at by a
    /// land unit at its tile's centre (0054da82: `+0x1c`, `+0x20` plus 0.5) and by a ship at the
    /// attack goal's own point (0054ee13 falls through to slot 10, the approach point). Else a
    /// cast's or the ground's point ([`World::aim_point`]), else the goal's own point (slot 10): a
    /// location's or a heal's, a patrol's current point, or a build, gather or boarding goal's
    /// standing point ([`crate::behavior::points::raw_point`]), an explore, unload or load
    /// goal's tile centre, or a garrison building's rendezvous. `None` where the port keeps no
    /// point (a gather, build or attack goal with no standing point kept), so the unit only
    /// brakes.
    pub(crate) fn turn_aim(&self, unit: &Unit, model: Model) -> Option<(f32, f32)> {
        let centre = |(x, y): (u32, u32)| {
            let tile = |v: u32| f32::from(u16::try_from(v).expect("on the map"));
            (tile(x) + 0.5, tile(y) + 0.5)
        };
        if let Some(target) = self.goal_target(unit) {
            let found = self.body_named(target)?;
            let point = match (self.made_complex(found.class), model) {
                // The goal is made with its target's tile's centre as its point (0060ad45),
                // which it keeps until its GetDestination stores the approach.
                (false, Model::Naval) => {
                    let made = match unit.goal.target {
                        Target::Unit { tile, .. } => (u32::from(tile.0), u32::from(tile.1)),
                        _ => self.anchor(&found),
                    };
                    crate::behavior::points::raw_point(unit).unwrap_or(centre(made))
                }
                _ => self.target_place(&found),
            };
            assert!(point.0.is_finite() && point.1.is_finite(), "a point");
            return Some(point);
        }
        if let Some(point) = self.aim_point(unit) {
            return Some(point);
        }
        if !unit.goal.is_some() {
            return None;
        }
        let point = match unit.goal.target {
            Target::Location { .. } | Target::Heal { .. } => {
                self.goal_point(unit.goal).map(|p| (p[0], p[1]))
            }
            // The base slot 10 (0061572c) asks the current point for its position; the port's
            // patrol points are tiles (`crate::patrol`), so its centre.
            Target::Patrol { group, point, lost, .. } => {
                Some(centre(self.patrol_point((group, point), lost)))
            }
            // The explore goal's slot 10 (0060f336) and the unload goal's (00615c6f): the
            // centre of the place last picked (`+0x3c`, `+0x40`) or of the unload tile (`+0x34`,
            // `+0x38`), through `TileCentrePosition_0051200b`, which leaves the point at the
            // origin for a tile off the map: a search looks at such tiles and keeps the last.
            Target::Explore { x, y, .. } | Target::Unload { x, y, .. } => {
                let mut point = [0.0; 3];
                self.tile_centre((i32::from(x), i32::from(y)), &mut point);
                Some((point[0], point[1]))
            }
            // A transport's own load goal (slot 10 006136e4, `+0x44`): the point its
            // GetDestination (006132b4) stored, its rendezvous tile's centre (`+0x54`).
            Target::Load { x, y, .. } => Some(centre((u32::from(x), u32::from(y)))),
            // A garrison building's own goal: the point ComputeRendezvousPoint (006141b6) put at
            // `+0x44`, its footprint offset by half its size (`OffsetPointByFootprint` 005ec443).
            Target::Garrison { .. } => Some(self.garrison_rendezvous(unit)),
            _ => self.goal_raw_point(unit),
        }?;
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        Some(point)
    }

    /// A garrison building's rendezvous point (`ComputeRendezvousPoint` 006141b6): the tile it
    /// keeps (`+0x1c`, `+0x20`, its footprint's low corner) offset by half its tile size, or by
    /// one half for a building one tile wide (`OffsetPointByFootprint_005ec443`).
    fn garrison_rendezvous(&self, unit: &Unit) -> (f32, f32) {
        let size = self.class_of(unit).tile_size.clamp(1, 16);
        let (x, y) = if size < 2 { unit.tile() } else { unit.corner(size) };
        let tile = |v: u32| f32::from(u16::try_from(v).expect("on the map"));
        let half =
            if size < 2 { 0.5 } else { f32::from(u8::try_from(size).expect("clamped")) * 0.5 };
        assert!((0.5..=8.0).contains(&half), "half a footprint");
        assert!(x < self.map().side() && y < self.map().side(), "on the map");
        (tile(x) + half, tile(y) + half)
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Physics, Target};

    fn turning_ship(world: &mut crate::world::World<'_>, goal: Goal) -> u32 {
        let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw, unit.action, unit.goal) = (0.0, 0.0, 1, goal);
        unit.physics = Physics::Turn;
        index
    }

    /// A ship under a location goal turns toward the goal's own point (slot 10), which the
    /// land turn never aims at; under no goal it only brakes, its facing kept.
    #[test]
    fn a_ship_turns_toward_its_location() {
        let mut fixture = crate::physics::tests::fleet();
        let class = &mut fixture.classes[5];
        (class.angular_acceleration, class.maximum_angular_velocity) = (8.0, 2.0);
        let mut world = fixture.world(7);
        crate::physics::tests::flood(&mut world, 5..=7);
        let goal = Goal { target: Target::location(9, 6), player: true, attempts: 0 };
        let index = turning_ship(&mut world, goal);
        world.physics_action(index);
        let unit = world.units()[index as usize];
        assert!(unit.yaw != 0.0, "turned toward (9.5, 6.5)");
        assert!(unit.yaw_rate != 0.0, "through the controller");
        let still = turning_ship(&mut world, Goal::default());
        world.physics_action(still);
        let unit = world.units()[still as usize];
        assert_eq!((unit.yaw, unit.yaw_rate, unit.speed), (0.0, 0.0, 0.0), "nothing to turn to");
    }

    /// A ship under an unload, explore or load goal turns toward the goal's own point (slot 10:
    /// 00615c6f, 0060f336, 006136e4), its tile's centre, which the port once did not hold; the
    /// three turn it alike toward the same tile.
    #[test]
    fn a_ship_turns_toward_its_unload_explore_or_load_tile() {
        let mut fixture = crate::physics::tests::fleet();
        let class = &mut fixture.classes[5];
        (class.angular_acceleration, class.maximum_angular_velocity) = (8.0, 2.0);
        let mut world = fixture.world(7);
        crate::physics::tests::flood(&mut world, 5..=7);
        let targets = [
            Target::Unload { x: 9, y: 6, ends: crate::unload_approach::UnloadEnds::both((9, 6)) },
            Target::explore((9, 6)),
            Target::Load { x: 9, y: 6, passenger: (2, 2), reach: 4 },
        ];
        let mut yaws = [0.0f32; 3];
        for (at, target) in targets.into_iter().enumerate() {
            let index = turning_ship(&mut world, Goal { target, player: true, attempts: 0 });
            world.physics_action(index);
            let unit = world.units()[index as usize];
            assert!(unit.yaw != 0.0 && unit.yaw_rate != 0.0, "turned toward (9.5, 6.5)");
            yaws[at] = unit.yaw;
        }
        assert!(yaws[0] == yaws[1] && yaws[1] == yaws[2], "one point for the three");
    }

    /// An explore goal whose search last looked at a tile off the map aims at the origin
    /// (`TileCentrePosition_0051200b` leaves the point as it was): two such tiles in
    /// opposite corners turn a ship alike.
    #[test]
    fn an_explore_tile_off_the_map_is_the_origin() {
        let mut fixture = crate::physics::tests::fleet();
        let class = &mut fixture.classes[5];
        (class.angular_acceleration, class.maximum_angular_velocity) = (8.0, 2.0);
        let mut world = fixture.world(7);
        crate::physics::tests::flood(&mut world, 5..=7);
        let far = u16::try_from(world.map().side() - 1).unwrap();
        let yaws = [(0, 0), (far, far)].map(|tile| {
            assert!(world.map().tile(u32::from(tile.0), u32::from(tile.1)).is_none());
            let goal = Goal { target: Target::explore(tile), player: true, attempts: 0 };
            let index = turning_ship(&mut world, goal);
            world.physics_action(index);
            world.units()[index as usize].yaw
        });
        assert!(yaws[0] != 0.0 && yaws[0] == yaws[1], "one point for both");
    }

    /// A land unit turning in place brakes and drifts on along its new facing through its
    /// static collision (`EEPMLand::TurnTowardTarget` 0054dd11), where the port once kept it
    /// still; with no speed left it stays where it is.
    #[test]
    fn a_turning_land_unit_drifts_on() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let class = &mut fixture.classes[1];
        (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
        (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = Goal { target: Target::location(40, 30), player: true, attempts: 0 };
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw, unit.action, unit.goal) = (0.4, 0.0, 1, goal);
        unit.physics = Physics::Turn;
        world.physics_action(index);
        let unit = world.units()[index as usize];
        assert!(unit.speed < 0.4 && unit.speed > 0.0, "braked");
        assert!(unit.y > 30.5, "drifted along its facing");
        assert!(unit.yaw != 0.0, "turned toward (40.5, 30.5)");
        world.unit_mut(index).speed = 0.0;
        let before = world.units()[index as usize];
        world.physics_action(index);
        let after = world.units()[index as usize];
        assert_eq!((after.x, after.y), (before.x, before.y), "no speed, no drift");
    }

    /// An attacker turns on toward where its deleted target lay, or toward the far point of one
    /// off the map, walking on the spot: the goal holds the unit, whose transformation the
    /// deletion leaves (0054da82, 0061fc51), where the port's facing test once aimed at nothing
    /// and so never started the walk (hunt seed 3, tick 4514).
    #[test]
    fn a_deleted_target_is_still_turned_to() {
        let turned = |state: u8| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let class = &mut fixture.classes[1];
            (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
            let mut world = fixture.world(3);
            let enemy = world.spawn(0, 1, 20.5, 35.5, None).unwrap();
            let target = world.index_of(enemy).unwrap();
            match state {
                0 => {}
                1 => {
                    let gone = world.unit_mut(target);
                    (gone.alive, gone.hit_points, gone.deleted) = (false, 0, true);
                }
                _ => world.unit_mut(target).held = true,
            }
            let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::Unit { id: enemy, tile: (20, 35) };
            let unit = world.unit_mut(index);
            let goal = Goal { target, player: true, attempts: 0 };
            (unit.speed, unit.yaw, unit.action, unit.goal) = (0.0, 0.0, 1, goal);
            unit.physics = Physics::Turn;
            let aim = world.aim_point(&world.units()[index as usize]);
            world.physics_action(index);
            (aim, world.units()[index as usize].yaw)
        };
        let (alive, deleted, held) = (turned(0), turned(1), turned(2));
        assert!(alive.1 > 0.0, "a turn to the left");
        assert_eq!(alive.0, Some((20.5, 35.5)), "where it stands");
        assert_eq!(deleted, alive, "and where it lay");
        assert_eq!(held.0, Some((-10_000.0, -10_000.0)), "off the map");
        assert!(held.1 > 0.0, "a turn all the same");
    }

    /// An attacker whose target an upgrade replaced earlier in the tick turns on toward it as if
    /// nothing had happened: the goal names the old unit until the tick's end (005515ac reads its
    /// place through `goal+0x30`), where the port once found no unit of that id and only braked
    /// (deathmatch 1124, tick 15,212: a submarine whose target ship was upgraded). At the tick's
    /// end the goal names the new unit, and the aim is the same.
    #[test]
    fn a_target_upgraded_this_tick_is_still_turned_to() {
        let turned = |upgraded: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            fixture.classes.resize(6, crate::classes::Class::default());
            let class = &mut fixture.classes[1];
            (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
            (fixture.classes[4], fixture.classes[5]) = (fixture.classes[1], fixture.classes[1]);
            let mut world = fixture.world(3);
            let enemy = world.spawn(2, 4, 20.5, 35.5, None).unwrap();
            let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::Unit { id: enemy, tile: (20, 35) };
            let unit = world.unit_mut(index);
            let goal = Goal { target, player: true, attempts: 0 };
            (unit.speed, unit.yaw, unit.action, unit.goal) = (0.0, 0.0, 1, goal);
            unit.physics = Physics::Turn;
            world.added.ticking = true;
            if upgraded {
                world.convert_units(2, 4, 5);
            }
            assert_eq!(world.index_of(enemy).is_none(), upgraded, "under a new id");
            let body = world.target_body(&world.units()[index as usize]).expect("still named");
            assert_eq!((body.id, body.class, body.alive), (enemy, 4, !upgraded), "the old unit");
            let aim = world.aim_point(&world.units()[index as usize]);
            world.physics_action(index);
            let turned = world.units()[index as usize];
            world.add_pending_units();
            world.added.ticking = false;
            world.apply_unit_swaps();
            let after = world.aim_point(&world.units()[index as usize]);
            assert_eq!(after, aim, "the new unit stands there");
            (aim, turned.yaw, turned.yaw_rate)
        };
        let (kept, upgraded) = (turned(false), turned(true));
        assert_eq!(kept.0, Some((20.5, 35.5)), "where it stands");
        assert!(kept.1 > 0.0 && kept.2 > 0.0, "a turn to the left");
        assert_eq!(upgraded, kept, "the same turn");
    }

    /// A building turns toward nothing (`EEPMBuilding`, whose slot 4 is the bare return
    /// 0054a4c7): a tower attacking keeps its facing and its yaw rate, where the port once
    /// turned it as a land unit, its muzzle with it, so that its shells flew another course
    /// than NeoEE's (hunt seeds 50001 and 10002). The building class 24 is on the land model.
    #[test]
    fn a_tower_keeps_its_facing() {
        for (unit_class, turns) in [(2, false), (19, false), (25, false), (29, false), (24, true)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let class = &mut fixture.classes[1];
            class.unit_class = unit_class;
            (class.angular_acceleration, class.maximum_angular_velocity) = (8.0, 2.0);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let goal = Goal { target: Target::location(40, 30), player: true, attempts: 0 };
            let unit = world.unit_mut(index);
            (unit.speed, unit.yaw, unit.action, unit.goal) = (0.0, 0.0, 1, goal);
            unit.physics = Physics::Turn;
            world.physics_action(index);
            let unit = world.units()[index as usize];
            assert_eq!(unit.yaw != 0.0, turns, "class {unit_class}: its facing");
            assert_eq!(unit.yaw_rate != 0.0, turns, "class {unit_class}: its yaw rate");
        }
    }

    /// A land unit turning toward a simple target (a tree, which the factory makes simple)
    /// aims at the tree's tile centre, as `EEPMLand::TurnTowardTarget` (0054da82) reads a
    /// target with no complex part, not at the tree's own point: the turn equals the one toward
    /// a location goal on that tile, whose point is the same centre.
    #[test]
    fn a_simple_target_is_aimed_at_its_tile_centre() {
        let turned = |attack: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let class = &mut fixture.classes[1];
            (class.acceleration, class.maximum_velocity) = (0.4, 0.4);
            (class.angular_acceleration, class.maximum_angular_velocity) = (12.217_305, 13.962_635);
            let mut world = fixture.world(3);
            let tree = world.spawn(0, 3, 40.2, 30.9, None).unwrap();
            assert!(!world.made_complex(3), "a tree is simple");
            let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = if attack {
                Target::Unit { id: tree, tile: (40, 30) }
            } else {
                Target::location(40, 30)
            };
            let unit = world.unit_mut(index);
            let goal = Goal { target, player: true, attempts: 0 };
            (unit.speed, unit.yaw, unit.action, unit.goal) = (0.4, 0.0, 1, goal);
            unit.physics = Physics::Turn;
            world.physics_action(index);
            let unit = world.units()[index as usize];
            (unit.yaw, unit.x, unit.y)
        };
        let (at_tree, at_centre) = (turned(true), turned(false));
        assert!(at_tree.0 != 0.0, "turned");
        assert_eq!(at_tree, at_centre, "the tile's centre, not the tree's point");
    }

    /// A target deleted while the unit still turns toward it is aimed at where its body lay:
    /// the turn is the one toward the same target alive.
    #[test]
    fn a_deleted_target_is_still_aimed_at() {
        let turned = |deleted: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(3);
            let enemy = world.spawn(0, 1, 33.2, 34.9, None).unwrap();
            let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::Unit { id: enemy, tile: (33, 34) };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            let enemy = world.index_of(enemy).unwrap();
            world.unit_mut(enemy).deleted = deleted;
            world.turn_aim(&world.units()[index as usize], super::Model::Land)
        };
        assert_eq!(turned(false), Some((33.2, 34.9)), "the body's place");
        assert_eq!(turned(true), turned(false), "the same once it is deleted");
    }

    /// An attack goal is made with the centre of its target's kept tile as its point
    /// (`EEUGAttackUnit` 0060ad45: `+0x20`, `+0x24` from the target's `+0x1c`, `+0x20` and a
    /// half): a standing point an earlier goal stored is forgotten when it becomes the head, so a
    /// ship turning at a simple target before it has planned aims at that centre.
    #[test]
    fn a_new_attack_forgets_the_last_point() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let tree = world.spawn(0, 3, 33.5, 33.5, None).unwrap();
        let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).approach = Some((31.5, 32.5));
        let target = Target::Unit { id: tree, tile: (33, 33) };
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.build_head_made(index);
        let unit = world.units()[index as usize];
        assert_eq!(unit.approach, None, "forgotten");
        assert_eq!(world.turn_aim(&unit, super::Model::Naval), Some((33.5, 33.5)), "the centre");
    }

    /// An explorer whose search last looked at a place off the map turns toward the map's
    /// corner: NeoEE's helicopter in battle 15 (tick 1107, UpdateYaw 005484d9) was given the
    /// way (-63.527996, -75.05734) from (63.527996, 75.05734) as its goal held (27, 115), a
    /// place inside the grid but off the map; on the map, the place's centre.
    #[test]
    fn a_place_off_the_map_is_its_corner() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let side = world.map().side();
        assert!(world.map().tile(0, 0).is_none(), "the grid's corner is off the map");
        let mut aim = |place: (u16, u16)| {
            let goal = Goal { target: Target::explore(place), player: true, attempts: 0 };
            world.unit_mut(index).goal = goal;
            let unit = world.units()[index as usize];
            [super::Model::Land, super::Model::Naval].map(|model| world.turn_aim(&unit, model))
        };
        let past = u16::try_from(side).unwrap();
        assert_eq!(aim((33, 34)), [Some((33.5, 34.5)); 2], "its centre");
        assert_eq!(aim((1, 1)), [Some((0.0, 0.0)); 2], "in the grid, off the map");
        assert_eq!(aim((past, 5)), [Some((0.0, 0.0)); 2], "past the grid");
    }
}
