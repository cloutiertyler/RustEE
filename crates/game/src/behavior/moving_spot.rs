//! Where a unit stands beside a target that can move (`FUN_0063234d`, `notes/combat.md`
//! 2.1.2): the free-spot step of a hand-to-hand attacker's destination (`FUN_00632cf4`) and of
//! a gatherer's at a resource that moves (`FindResourceApproachPoint_0063286b`), for a target
//! whose stats move (`stats+0xac` above 0).
//!
//! 1. The centre: the target's position (its slot `+0x5c`); for a target at no hit points with
//!    a model, its dead aim point instead (`graphic+0x164`, the attack tag at the last frame of
//!    its graphic's animation 5, `Table::attack_at`), its x and y times its scale (`+0x174`),
//!    each stored, through its transformation.
//! 2. Eight points round it, from `a` and `b` half the unit's and the target's inner spheres
//!    (`class+0x474 · 0.5`, each stored) and `s = b + a`, stored: north `(x, (b + a) + y)`,
//!    east `(s + x, y)`, south `(x, (y − b) − a)` and west `((x − b) − a, y)` (the sums
//!    on the stack), then the corners `(s + x, s + y)`, `(s + x, y − s)`, `(x − s, y − s)` and
//!    `(x − s, s + y)`, not drawn in by the diagonal, each stored.
//! 3. Sorted by the squared distance from the unit, `dx² + dy²` on the stack and stored
//!    (`FUN_005ffec0`), with the library's insertion sort (`FUN_0063a48b` below 17 elements:
//!    strictly less moves a point forward, so ties keep their order).
//! 4. The units round the centre (`FUN_0063603b`): those on the tiles of the disk of radius
//!    `s + 2` (stored, `DAT_00825784`) round it (`FUN_00635288`), whose position lies within
//!    that radius (`GE2DPoint::DistanceToSquared` against its square).
//! 5. The first point, in that order, whose tile (each coordinate truncated, `_ftol`) the unit
//!    may stand on (`IsTilePassableForUnit_0062c7c8`) and that no unit round the centre takes:
//!    a tree (`class+0x619`) whose tile is the point's (each coordinate floored), or a unit with
//!    hit points whose class blocks (`+0x600`) or is a path obstacle (`+0x606`) and lies close,
//!    `((r' + r)·0.5)² > 0.1·r + d²` on the stack (`DAT_00833adc`), `r` the unit's inner
//!    sphere, `r'` the other's, `d²` the squared distance from its position to the point.
//!
//! None found, the original answers false and leaves its centre, height and all, in the caller's
//! point (00632829), and the caller gives the target up as for a target that cannot move, then
//! goes on toward that point (`crate::behavior::melee`). The group test of each point (`FUN_005df185`, with the
//! unit's group `+0x1c8`) is asked but its answer is not used, so the port does not ask it.

use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Half a sphere (`DAT_00824ad0`).
const HALF: f32 = 0.5;
/// What the reach of the units round the centre adds to `s` (`DAT_00825784`).
const REACH: f32 = 2.0;
/// The room test's allowance per unit of the mover's radius (`DAT_00833adc`, 0.1 as `f32`).
const ALLOWANCE: f32 = 0.1;
/// The most units round the centre a search keeps.
const NEAR_MAX: usize = crate::lookup::TILE_UNITS_MAX;
/// The points round the centre.
const POINTS: usize = 8;

const _: () = assert!(HALF == 0.5 && REACH == 2.0 && ALLOWANCE > 0.0);
const _: () = assert!(NEAR_MAX >= crate::lookup::TILE_UNITS_MAX);

/// The eight points round `centre` for half spheres `a` (the unit's) and `b` (the target's),
/// in the original's order (`FUN_0063234d`).
pub(crate) fn points_round((x, y): (f32, f32), a: f32, b: f32) -> [(f32, f32); POINTS] {
    let exact = X87::load(b) + a;
    let s = exact.store();
    let east = (X87::load(s) + x).store();
    let north = (s + X87::load(y)).store();
    let below = (X87::load(y) - s).store();
    let west = (X87::load(x) - s).store();
    let points = [
        (x, (exact + y).store()),
        (east, y),
        (x, ((X87::load(y) - b) - a).store()),
        (((X87::load(x) - b) - a).store(), y),
        (east, north),
        (east, below),
        (west, below),
        (west, north),
    ];
    assert!(points.iter().all(|p| p.0.is_finite() && p.1.is_finite()), "points on the map");
    assert!(s >= 0.0, "spheres are never negative");
    points
}

/// The library's insertion sort by `keys` (`FUN_0063bb08`): each element moves forward past
/// those whose key is strictly greater, so ties keep their order.
pub(crate) fn insertion_sort(points: &mut [(f32, f32); POINTS], keys: &mut [f32; POINTS]) {
    for i in 1..POINTS {
        let (point, key) = (points[i], keys[i]);
        let mut at = i;
        while at > 0 && key < keys[at - 1] {
            points[at] = points[at - 1];
            keys[at] = keys[at - 1];
            at -= 1;
        }
        points[at] = point;
        keys[at] = key;
    }
    assert!(keys.windows(2).all(|w| w[0] <= w[1]), "sorted");
    assert!(keys.iter().all(|k| *k >= 0.0), "squares");
}

impl World<'_> {
    /// `FUN_0063234d` for `unit` beside the moving `target`: the first of the eight points round
    /// it that the unit may take, or `None`.
    pub(crate) fn moving_spot(&self, unit: &Unit, target: &Unit) -> Option<(f32, f32)> {
        let own = self.class_of(unit).inner_collision_sphere;
        let other = self.class_of(target).inner_collision_sphere;
        let centre = self.spot_centre(target);
        let (a, b) = ((X87::load(own) * HALF).store(), (X87::load(other) * HALF).store());
        let mut points = points_round(centre, a, b);
        let mut keys = points.map(|p| super::search::squared_to((unit.x, unit.y), p));
        insertion_sort(&mut points, &mut keys);
        let radius = ((X87::load(b) + a).store() + X87::load(REACH)).store();
        let mut near = crate::lookup::tile_units();
        let count = self.units_round(centre, radius, &mut near);
        let near = &near[..count];
        let found = points.iter().copied().find(|&point| {
            let tile = (X87::load(point.0).truncate(), X87::load(point.1).truncate());
            let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else {
                return false;
            };
            self.may_stand(unit, (x, y)) && near.iter().all(|&at| self.leaves_spot(unit, at, point))
        });
        assert!(count <= NEAR_MAX, "a bounded list");
        assert!(found.is_none_or(|p| points.contains(&p)), "one of the points");
        found
    }

    /// The centre of `FUN_0063234d`'s points: `target`'s position, or at no hit points its dead
    /// aim point through its transformation, when it has a model. The gather reach measures a
    /// complex resource from the same point (`GatherDistanceWithinReach` 00631634, 00631777),
    /// so a carcass is reached where its model lies.
    pub(super) fn spot_centre(&self, target: &Unit) -> (f32, f32) {
        let [x, y, _] = self.spot_centre_raised(target);
        assert!(x.is_finite() && y.is_finite(), "a point");
        (x, y)
    }

    /// [`World::spot_centre`] with its height: what `FUN_0063234d` leaves in its caller's point
    /// when no point round the target is free (00632829 to 0063283a, all three floats).
    pub(super) fn spot_centre_raised(&self, target: &Unit) -> [f32; 3] {
        if target.hit_points >= 1 {
            return [target.x, target.y, target.z];
        }
        let point = self.lying_place(target);
        assert!(target.hit_points < 1, "only a dead target's");
        point
    }

    /// The point a worker turns to of a small target (`FUN_005f0b9c`), and where a dead one is
    /// reached: the `attack` tag at the last frame of animation 5 (`graphic+0x164`), x and y
    /// times the target's scale, through its transformation; its position when it has no model
    /// (a simple unit has no transformation, `+0x30`, and is never asked for one).
    pub(crate) fn lying_point(&self, target: &Unit) -> (f32, f32) {
        let [x, y, _] = self.lying_place(target);
        assert!(x.is_finite() && y.is_finite(), "a point");
        (x, y)
    }

    /// [`World::lying_point`] with its height. A unit deleted, but named by a goal still, has a
    /// model only while some unit's class shows its graphic: the last such unit's deletion
    /// releases the graphic, whose base model (`+0x26c`, which 0063234d, 00631634, 00631777 and
    /// 005f0b9c test) goes with it (`ReleaseUnitGraphicsMedia_004d343b`, 004d35bd;
    /// [`World::graphic_of`]), and the target is then where it stood (party game 8001, tick
    /// 34,047: a queued gather of an animal long eaten came up after the last of its kind was
    /// deleted).
    fn lying_place(&self, target: &Unit) -> [f32; 3] {
        let complex = crate::units::is_complex(self.class_of(target), target.class);
        let shown = complex.then(|| self.graphic_of(target)).flatten();
        let modelled = shown.filter(|(table, graphic, _)| {
            table.graphic(*graphic).is_some_and(|g| g.base != crate::models::NONE)
        });
        let Some((table, graphic, _)) = modelled else {
            return [target.x, target.y, target.z];
        };
        let class = self.class_of(target);
        let frame = u32::from(class.animations[usize::from(crate::animation::DECAY)].end);
        let tag = table.attack_at(graphic, frame).unwrap_or([0.0; 3]);
        // The body's own scale (`+0x174`), which a herd's young have below their class's.
        let scale = target.scale;
        let local =
            [(X87::load(tag[0]) * scale).store(), (X87::load(tag[1]) * scale).store(), tag[2]];
        let point = crate::turrets::apply(&self.placement(target), local, true);
        assert!(point[0].is_finite() && point[1].is_finite(), "a point");
        assert!(complex, "a complex unit's transformation");
        point
    }

    /// The units round `centre` (`FUN_0063603b`): listed on a tile of its disk of `radius`
    /// (`FUN_00635288`), positioned within `radius`; written to `out`, returns how many.
    fn units_round(&self, centre: (f32, f32), radius: f32, out: &mut [u32; NEAR_MAX]) -> usize {
        let limit = (X87::load(radius) * radius).store();
        let mut count = 0usize;
        let side = self.map().side();
        crate::triggers::placement::tile_disk(centre, radius, &mut |(x, y)| {
            let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return };
            if x >= side || y >= side {
                return;
            }
            let mut listed = crate::lookup::tile_units();
            let on = self.listed_on((x, y), &mut listed);
            for &at in &listed[..on] {
                let unit = &self.units()[crate::map::index(at)];
                let dy = X87::load(unit.y) - centre.1;
                let dx = X87::load(unit.x) - centre.0;
                let far = dy * dy + dx * dx > X87::load(limit);
                if !far && !out[..count].contains(&at) {
                    crate::room::push("units round a spot", out, &mut count, at);
                }
            }
        });
        assert!(count <= out.len(), "a bounded list");
        assert!(limit >= 0.0, "a square");
        count
    }

    /// Whether the unit at slot `at` leaves `point` to `unit` (`FUN_0063234d`'s inner test).
    fn leaves_spot(&self, unit: &Unit, at: u32, point: (f32, f32)) -> bool {
        let other = &self.units()[crate::map::index(at)];
        let class = self.class_of(other);
        if class.resource_type == 3 {
            let floor = (super::approach::floor(point.0), super::approach::floor(point.1));
            let (x, y) = other.tile();
            if i64::from(x) == i64::from(floor.0) && i64::from(y) == i64::from(floor.1) {
                return false;
            }
        }
        if other.hit_points == 0 || !(class.blocks || class.path_obstacle) {
            return true;
        }
        let radius = self.class_of(unit).inner_collision_sphere;
        let dx = X87::load(other.x) - point.0;
        let dy = X87::load(other.y) - point.1;
        let reach = (X87::load(class.inner_collision_sphere) + radius) * HALF;
        let close = reach * reach > X87::load(ALLOWANCE) * radius + (dx * dx + dy * dy);
        assert!(other.hit_points > 0, "a living blocker");
        assert!(radius >= 0.0, "a sphere");
        !close
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::models::{ANIMATIONS, Graphic, NONE, Table};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A model file of one triangle and one tag, `attack`, at `points`, one a frame.
    pub(crate) fn tagged(points: &[[f32; 3]]) -> Vec<u8> {
        tags(points, points.len())
    }

    /// The same of `frames` frames, each with an equal share of `points` in turn, a tag a point.
    pub(crate) fn tags(points: &[[f32; 3]], frames: usize) -> Vec<u8> {
        let each = points.len() / frames;
        assert_eq!(each * frames, points.len(), "whole frames");
        let mut out = Vec::from(*b"SSMF\x02\0\0\0");
        let words = |out: &mut Vec<u8>, values: &[u32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let floats = |out: &mut Vec<u8>, values: &[f32]| {
            values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        };
        let string = |out: &mut Vec<u8>, text: &[u8]| {
            out.extend_from_slice(&u32::try_from(text.len()).unwrap().to_le_bytes());
            out.extend_from_slice(text);
        };
        // Triangles, vertices, tags, materials, frames, children, levels of detail.
        let (tags, count) = (u32::try_from(each).unwrap(), u32::try_from(frames).unwrap());
        words(&mut out, &[1, 3, tags, 1, count, 0, 1]);
        string(&mut out, b"Root\0");
        floats(&mut out, &[0.0; 3]);
        words(&mut out, &[1, 0, 1, 2]);
        string(&mut out, b"Skin\0");
        words(&mut out, &[7, 0, 1, 0, 0]);
        string(&mut out, b"tex.sst\0");
        (0..each).for_each(|_| string(&mut out, b"attack\0"));
        for frame in points.chunks(each) {
            floats(&mut out, &[0.5]);
            floats(&mut out, &[0.0; 24]);
            frame.iter().for_each(|point| floats(&mut out, point));
            let mut identity = [0.0f32; 16];
            (0..4).for_each(|i| identity[5 * i] = 1.0);
            floats(&mut out, &identity);
            floats(&mut out, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        }
        out
    }

    /// A worker turns to the point a small target's model is struck at as it lies (its attack
    /// tag at animation 5's last frame, at the target's scale and facing: `FUN_005f0b9c`), not
    /// to its position: a fallen goat's is beside its feet. One without a model is faced where
    /// it stands. The scale is the body's (`+0x174`), half its class's here, as a herd's young
    /// have less than theirs.
    #[test]
    fn a_worker_faces_where_the_carcass_lies() {
        let file = tagged(&[[0.0; 3], [0.5, 0.25, 0.0]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let mut animations = [NONE; ANIMATIONS];
        animations[usize::from(crate::animation::DECAY)] = 0;
        let graphics = [Graphic { base: 0, animations, ..Graphic::default() }];
        let table = Table::new(&models, &graphics, &[]);
        let faced = |modelled: bool| {
            let mut fixture = Fixture::sized(32);
            let goat = &mut fixture.classes[1];
            (goat.graphic, goat.model_scale, goat.tile_size) = (0, 4.0, 1);
            goat.animations[usize::from(crate::animation::DECAY)].end = 1;
            let mut world = fixture.world(7);
            if modelled {
                world.set_models(&table);
            }
            let target = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
            let worker = world.spawn(1, 2, 20.5, 19.5, None).unwrap();
            let (target, worker) =
                (world.index_of(target).unwrap(), world.index_of(worker).unwrap());
            (world.unit_mut(target).yaw, world.unit_mut(target).scale) = (0.0, 2.0);
            let spot = world.lying_point(&world.units()[crate::map::index(target)]);
            world.face_unit(worker, target);
            (spot, world.units()[crate::map::index(worker)].yaw)
        };
        let (bare, modelled) = (faced(false), faced(true));
        assert_eq!(bare.0, (20.5, 20.5), "no model: where it stands");
        assert_eq!(modelled.0, (21.5, 21.0), "the tag at the body's scale, not its class's");
        assert_ne!(bare.1, modelled.1, "another facing");
    }

    /// The points come in the original's order, the sides at `b + a` and the corners at `s`
    /// along both axes, and the sort keeps ties in that order.
    #[test]
    fn the_points_and_their_order() {
        let points = points_round((10.0, 20.0), 0.25, 0.5);
        assert_eq!(
            points,
            [
                (10.0, 20.75),
                (10.75, 20.0),
                (10.0, 19.25),
                (9.25, 20.0),
                (10.75, 20.75),
                (10.75, 19.25),
                (9.25, 19.25),
                (9.25, 20.75),
            ]
        );
        let mut sorted = points;
        let mut keys = sorted.map(|p| crate::behavior::search::squared_to((10.0, 18.0), p));
        insertion_sort(&mut sorted, &mut keys);
        // South first, then the two southern corners in their order, east and west tied, north,
        // and the two northern corners.
        assert_eq!(sorted[0], (10.0, 19.25));
        assert_eq!(sorted[1..3], [(10.75, 19.25), (9.25, 19.25)]);
        assert_eq!(sorted[3..5], [(10.75, 20.0), (9.25, 20.0)]);
        assert_eq!(sorted[5], (10.0, 20.75));
        assert_eq!(sorted[6..], [(10.75, 20.75), (9.25, 20.75)]);
    }

    /// A fighter beside a moving fighter takes the point nearest it; with a third fighter
    /// standing there, the next.
    #[test]
    fn the_nearest_free_point_is_taken() {
        let mut fixture = Fixture::new();
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        let mut world = fixture.world(3);
        let attacker = world.spawn(0, 1, 2.5, 5.5, None).unwrap();
        let target = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let unit = *world.unit(attacker).unwrap();
        let aimed = *world.unit(target).unwrap();
        assert_eq!(world.moving_spot(&unit, &aimed), Some((6.0, 5.5)));
        world.spawn(1, 1, 6.0, 5.5, None).unwrap();
        let spot = world.moving_spot(&unit, &aimed).unwrap();
        assert!(spot != (6.0, 5.5), "the taken point is passed over");
        assert!(spot.0 < 6.5, "a point on the attacker's side: {spot:?}");
    }

    /// Two animals of one kind are deleted, and a gather still names the first: while the second
    /// is left, its class's media reference keeps their graphic, and the first is reached where
    /// its carcass lay; the second deleted, the graphic's base model goes with the reference
    /// (`UnitClassReleaseMediaReference_00628285`, 004d343b), and it is reached where it stood.
    /// An animal of the kind made later loads the graphic again.
    #[test]
    fn a_deleted_animal_lies_where_it_stood_once_its_graphic_is_released() {
        let file = tagged(&[[0.0; 3], [0.5, 0.25, 0.0]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let mut animations = [NONE; ANIMATIONS];
        animations[usize::from(crate::animation::DECAY)] = 0;
        let graphics = [Graphic { base: 0, animations, ..Graphic::default() }];
        let table = Table::new(&models, &graphics, &[]);
        let mut fixture = Fixture::sized(32);
        // Every other class shows no graphic of the table.
        fixture.classes.iter_mut().for_each(|class| class.graphic = 9);
        let goat = &mut fixture.classes[1];
        (goat.graphic, goat.model_scale, goat.tile_size) = (0, 2.0, 1);
        goat.animations[usize::from(crate::animation::DECAY)].end = 1;
        let mut world = fixture.world(7);
        world.set_models(&table);
        let first = world.spawn(0, 1, 20.5, 20.5, None).unwrap();
        let second = world.spawn(0, 1, 16.5, 16.5, None).unwrap();
        let first = world.index_of(first).unwrap();
        (world.unit_mut(first).yaw, world.unit_mut(first).scale) = (0.0, 2.0);
        let delete = |world: &mut World<'_>, index: u32| {
            let unit = world.unit_mut(index);
            (unit.alive, unit.hit_points, unit.corpse) = (false, 0, 0);
            world.delete_queued();
            assert!(world.units()[crate::map::index(index)].deleted, "deleted");
        };
        let lies = |world: &World<'_>| world.spot_centre(&world.units()[crate::map::index(first)]);
        delete(&mut world, first);
        assert_eq!(lies(&world), (21.5, 21.0), "the second keeps the graphic loaded");
        let second = world.index_of(second).unwrap();
        delete(&mut world, second);
        assert_eq!(lies(&world), (20.5, 20.5), "released with the last: where it stood");
        world.spawn(0, 1, 16.5, 20.5, None).unwrap();
        assert_eq!(lies(&world), (21.5, 21.0), "loaded again");
    }

    /// The aim point of a deleted unit (`GetAimPoint_00633413`): the graphic's aim tag (`+0x158`)
    /// times the body's scale through its transformation, while another of its class keeps the
    /// graphic loaded; once the last is deleted `+0x26c` is null, and the point is the centre of
    /// the tile it keeps (`+0x1c`, `+0x20`; a building's low corner), at the tile's height
    /// (006334fa). A deleted unit laid as a foundation shows its class's own graphic
    /// (`Invalidate` 005e91c3 clears `+0x345`).
    #[test]
    fn a_deleted_unit_is_aimed_at_on_its_tile_once_its_graphic_is_released() {
        use crate::map::index;
        let file = tagged(&[[0.0; 3]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let attack = Some([0.5, 0.25, 1.0]);
        let graphics = [Graphic { base: 0, attack, ..Graphic::default() }];
        let table = Table::new(&models, &graphics, &[]);
        let mut fixture = Fixture::sized(32);
        fixture.classes.iter_mut().for_each(|class| class.graphic = 9);
        let house = &mut fixture.classes[1];
        (house.graphic, house.model_scale, house.tile_size) = (0, 2.0, 3);
        let mut world = fixture.world(7);
        world.set_models(&table);
        let first = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let second = world.spawn(0, 1, 16.5, 20.5, None).unwrap();
        let [first, second] = [first, second].map(|id| world.index_of(id).unwrap());
        let unit = world.unit_mut(first);
        (unit.yaw, unit.scale, unit.foundation, unit.begun) = (0.0, 2.0, true, false);
        let aimed = |world: &World<'_>| world.struck_point(&world.units()[index(first)]);
        let delete = |world: &mut World<'_>, at: u32| {
            let unit = world.unit_mut(at);
            (unit.alive, unit.hit_points, unit.corpse) = (false, 0, 0);
            world.delete_queued();
            assert!(world.units()[index(at)].deleted, "deleted");
        };
        delete(&mut world, first);
        let tagged = aimed(&world);
        assert_eq!((tagged[0], tagged[1]), (21.5, 21.0), "another player's house keeps it");
        delete(&mut world, second);
        let lowest = world.map().lowest(19, 19);
        assert_eq!(aimed(&world), [19.5, 19.5, lowest], "the low corner's tile");
    }

    /// A gatherer that can stand nowhere round a resource that moves keeps the resource's own
    /// position with its height (00632829 to 0063283a), and leads to its tile.
    #[test]
    fn a_moving_resource_with_no_spot_gives_its_position_and_height() {
        use crate::behavior::{Goal, Mode, Target};
        let mut fixture = Fixture::new();
        fixture.classes[3].maximum_velocity = 1.0;
        fixture.classes[2].passes = [false; crate::map::TILE_CLASS_COUNT];
        let mut world = fixture.world(1);
        let animal = world.spawn(0, 3, 9.25, 6.75, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 7.5, None).unwrap();
        let at = world.index_of(animal).unwrap();
        world.unit_mut(at).z = 0.75;
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather { resource: Some(animal), storage: None, mode: Mode::Resource };
        world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        assert_eq!(world.goal_destination(index), Some((9, 6)), "its tile");
        let unit = world.units()[index as usize];
        assert_eq!(unit.approach, Some((9.25, 6.75)), "its position");
        assert_eq!(unit.lead_height, Some(0.75), "with its height");
    }
}
