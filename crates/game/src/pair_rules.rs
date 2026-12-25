//! What the contact walk and the overlap push ask of a pair before and beside the push
//! (`notes/movement.md` 3.2): which contacts are passed over, and a hand-to-hand attacker's
//! slide round a comrade already fighting.
//!
//! **The exemptions** (`EEPhysicsModel::ResolveContacts` 005498c4, read in the disassembly). The
//! walk keeps one answer, true at its start, and each contact may change it before it is asked:
//!
//! - A contact that is a worker (`+0x347`, set by `Initialize_005ed24b` for unit classes 6 and
//!   22: citizens and fishing boats) whose head goal gathers (type 6) or builds (type 4) meets
//!   only a worker whose head goal is of the same type on the same resource (`+0x38`) or site
//!   (`+0x3c`). So everyone walks through citizens at work, but for those they share it with.
//! - A gate's part (unit class 25) meets others in Closed (15001) only.
//! - Any other contact leaves the answer as the contacts before it made it: a soldier listed
//!   after a working citizen is passed over too.
//!
//! **The slide** (`EEPhysicsModel::ApplyOverlapPush` 00549179, 00549353 to 0054963b). `A`, of a
//! hand-to-hand class (`+0x61a`), moving to attack a unit, meets `B` of the same collision
//! radius and not its enemy, which attacks a unit and waits to strike again (`+0x2a0` not 0).
//! When `A`'s goal's point (slot 10) lies within a squared distance of `2r + 4` of `A`, and `A`
//! moves toward `B` at all, `A`'s push loses its whole velocity, along the facing read back from
//! its right axis, and its velocity's part toward `B` once more. So `A` stands off, and backs
//! away, while `B` fights.
//!
//! **Trampling** (00549778 to 005498b3, the push's last rule). `A`, moving, takes a hit point a
//! tick from a smaller enemy `B` of one tile that stands still and that it overlaps, when their
//! centres are further apart than the root of `dbworld` row 79 (0.4) and a blow of `A`'s would do
//! `B` more than 1 ([`crate::combat::Tables::tramples`]). It waits on bit 1 of `DAT_00918e7c`,
//! the world's word `+0xb7c`, which the world's constructor sets to 15 (0052cf0a): on in every
//! game. Only a debug message changes it (`FUN_004bf54b`).

use crate::behavior::gates::GATE_CLASS;
use crate::behavior::{Target, gate};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;
use rts_engine::transformation::{
    IDENTITY, Rows, apply_vector, normalize_vector, set_orientation_ypr,
};

/// The unit classes whose units are workers (`u+0x347`): citizens and fishing boats.
pub(crate) const WORKERS: [i32; 2] = [6, 22];
/// What the goal's squared distance may pass twice the radius by (`DAT_00825988`).
const SLIDE_REACH: f32 = 4.0;

const _: () = assert!(WORKERS[0] != GATE_CLASS && WORKERS[1] != GATE_CLASS);
const _: () = assert!(SLIDE_REACH > 0.0);

/// What a worker's head goal works on: the two goal types the walk compares, and their target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    /// Gather (type 6) and its resource (`+0x38`).
    Resource(Option<u32>),
    /// Build or repair (type 4) and its site (`+0x3c`).
    Site(u32),
}

/// What `unit`'s head goal (`+0x1f0`) works on; none while an auto waypoint heads its queue.
fn work(unit: &Unit) -> Option<Work> {
    let work = match unit.goal.target {
        Target::Gather { resource, .. } => Some(Work::Resource(resource)),
        Target::Build { site, .. } => Some(Work::Site(site)),
        _ => None,
    };
    let heads = work.is_some() && unit.chain.head(&unit.goal).is_none();
    assert!(!heads || unit.goal.is_some(), "a goal to work on");
    if heads { work } else { None }
}

/// The answer the walk carries from contact to contact (`[ebp-1]` of 005498c4).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    meets: bool,
}

impl Walk {
    pub(crate) fn new() -> Walk {
        let walk = Walk { meets: true };
        assert!(walk.meets, "the first contact is met");
        walk
    }

    /// Whether `unit` meets its next contact `other`, after what they are changes the answer.
    pub(crate) fn meets(&mut self, world: &World<'_>, unit: &Unit, other: &Unit) -> bool {
        let unit_class = |of: &Unit| world.rules.classes[usize::from(of.class)].unit_class;
        let class = unit_class(other);
        if WORKERS.contains(&class) {
            if let Some(theirs) = work(other) {
                let worker = WORKERS.contains(&unit_class(unit));
                self.meets = worker && work(unit) == Some(theirs);
            }
        } else if class == GATE_CLASS {
            self.meets = other.action == gate::CLOSED;
        }
        self.meets
    }
}

/// `A`'s push after its slide from `B` (005494e4 to 0054963b): `push` less the velocity of
/// `speed` along the yaw read back from `rows`' right axis (`UMArcTan2(m10, m00)`), less the
/// velocity's part along `toward`, the unit vector from `A` to `B`. `None` when `A` does not
/// move toward `B`. The velocity along the forward axis and its projection are in the original's
/// order: each component stored, the sum on the stack, compared so and then stored.
fn slid(push: (f32, f32), speed: f32, rows: &Rows, toward: [f32; 3]) -> Option<(f32, f32)> {
    assert!(speed > 0.0 && speed.is_finite(), "a moving unit");
    let forward = normalize_vector(apply_vector(rows, [0.0, 1.0, 0.0]));
    let velocity = forward.map(|part| speed * part);
    let closing = X87::load(velocity[2]) * toward[2]
        + X87::load(velocity[1]) * toward[1]
        + X87::load(toward[0]) * velocity[0];
    if closing <= 0.0 {
        return None;
    }
    let mut level = IDENTITY;
    set_orientation_ypr(&mut level, rts_engine::trig::arc_tan2(rows[4], rows[0]).store(), 0.0, 0.0);
    let along = apply_vector(&level, [0.0, speed, 0.0]);
    let halted = (push.0 - along[0], push.1 - along[1]);
    let squared = X87::load(toward[2]) * toward[2]
        + X87::load(toward[1]) * toward[1]
        + X87::load(toward[0]) * toward[0];
    let share = X87::load(closing.store()) / squared;
    let back = |push: f32, toward: f32| (X87::load(push) - X87::load(toward) * share).store();
    let slid = (back(halted.0, toward[0]), back(halted.1, toward[1]));
    assert!(slid.0.is_finite() && slid.1.is_finite(), "a push");
    Some(slid)
}

impl World<'_> {
    /// Whether unit `index`, hand to hand and moving to attack, gives way to `other` of its own
    /// radius, a comrade or neutral in its fight and waiting to strike (module docs), and its
    /// push then.
    pub(crate) fn slide_push(&self, index: u32, other: u32) -> Option<(f32, f32)> {
        let (a, b) =
            (&self.units()[crate::map::index(index)], &self.units()[crate::map::index(other)]);
        let fights = |unit: &Unit| {
            matches!(unit.goal.target, Target::Unit { .. }) && unit.chain.head(&unit.goal).is_none()
        };
        let waits = a.speed > 0.0 && b.reload_milliseconds != 0 && fights(b) && fights(a);
        if !waits || !self.class_of(a).melee {
            return None;
        }
        if a.owner != b.owner && self.at_war(a.owner, b.owner) {
            return None;
        }
        // Until its destination is asked the goal keeps the point it was made with, its target's
        // tile's centre (`EEUGAttackUnit` 0060ad45).
        let point = self.head_point(a);
        let near = crate::behavior::repath::distance_squared((a.x, a.y, a.z), point);
        let radius = X87::load(a.collision_radius);
        if radius + a.collision_radius + SLIDE_REACH <= X87::load_double(near) {
            return None;
        }
        let toward = normalize_vector([b.x - a.x, b.y - a.y, b.z - a.z]);
        let slid = slid(a.push, a.speed, &self.placement(a), toward);
        assert!(slid.is_none() || a.alive, "a living unit slides");
        assert!(slid.is_none() || toward != [0.0; 3], "toward a neighbour apart from it");
        slid
    }

    /// Whether unit `index`, overlapping `other`, tramples it (the module's description). The
    /// speeds are read after the last-waypoint stop, which may have halted `index`.
    pub(crate) fn tramples(&self, index: u32, other: u32) -> bool {
        let (a, b) =
            (&self.units()[crate::map::index(index)], &self.units()[crate::map::index(other)]);
        if a.owner == b.owner || !self.at_war(a.owner, b.owner) {
            return false;
        }
        let (mine, theirs) =
            (&self.hot[crate::map::index(index)], &self.hot[crate::map::index(other)]);
        assert!(mine.radius > 0.0 && theirs.radius > 0.0, "an overlapping pair");
        let still = crate::collision::standing(a) || !crate::collision::standing(b);
        if still || theirs.radius >= mine.radius || self.class_of(b).tile_size != 1 {
            return false;
        }
        let (dx, dy) = (X87::load(a.x) - b.x, (X87::load(a.y) - b.y).store());
        let squared = ((X87::load(dy) * dy).store() + dx * dx).store();
        let handicap = self.handicap(a.owner, b.owner);
        assert!(squared >= 0.0, "a squared distance");
        squared > self.rules.combat.trample_squared
            && self.damageable(b.class)
            && self.rules.combat.tramples(self.class_of(a), self.class_of(b), handicap)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Walk, slid};
    use crate::behavior::{Goal, Mode, Target, gate};
    use crate::world::World;

    const WORKER: usize = 2;

    fn fixture() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[WORKER].unit_class = super::WORKERS[0];
        fixture.classes[4].unit_class = super::GATE_CLASS;
        for class in [1, WORKER] {
            fixture.classes[class].path_obstacle = true;
            fixture.classes[class].inner_collision_sphere = 0.5;
            fixture.classes[class].maximum_velocity = 0.6;
        }
        fixture.classes[1].melee = true;
        fixture
    }

    fn gathers(resource: u32) -> Goal {
        let target =
            Target::Gather { resource: Some(resource), storage: None, mode: Mode::Resource };
        Goal { target, ..Goal::default() }
    }

    fn slot(world: &World<'_>, id: u32) -> u32 {
        world.index_of(id).expect("a unit of the world")
    }

    /// A citizen at work meets only citizens on the same resource; the answer lasts over the
    /// soldiers after it until another worker at work or a gate changes it (005498f5 to
    /// 0054999b), and a gate is met in Closed alone.
    #[test]
    fn the_walk_passes_over_citizens_at_work_and_open_gates() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let mut spawn = |class, x| world.spawn(1, class, x, 6.5, None).unwrap();
        let (soldier, other) = (spawn(1, 3.5), spawn(1, 4.5));
        let (digger, mate, idler) = (spawn(2, 5.5), spawn(2, 6.5), spawn(2, 7.5));
        let gate_part = spawn(4, 9.5);
        for (id, resource) in [(digger, 70), (mate, 70)] {
            let index = slot(&world, id);
            world.unit_mut(index).goal = gathers(resource);
        }
        let met = |world: &World<'_>, unit: u32, contacts: &[u32]| {
            let mut walk = Walk::new();
            let unit = world.unit(unit).unwrap();
            contacts
                .iter()
                .map(|id| walk.meets(world, unit, world.unit(*id).unwrap()))
                .collect::<std::vec::Vec<_>>()
        };
        assert_eq!(met(&world, soldier, &[other, idler]), [true, true], "nobody at work");
        assert_eq!(met(&world, soldier, &[other, digger, other]), [true, false, false], "lasts");
        assert_eq!(met(&world, digger, &[mate, other]), [true, true], "the same resource");
        assert_eq!(met(&world, idler, &[digger, idler_stand_in(&world)]), [false, false]);
        let index = slot(&world, mate);
        world.unit_mut(index).goal = gathers(71);
        assert_eq!(met(&world, digger, &[mate]), [false], "another resource");
        let site = Target::Build { site: 70, repair: false, work: Default::default(), class: 3 };
        world.unit_mut(index).goal = Goal { target: site, ..Goal::default() };
        assert_eq!(met(&world, digger, &[mate]), [false], "another kind of work");
        let part = slot(&world, gate_part);
        for (action, meets) in [(gate::OPEN, false), (gate::CLOSED, true), (gate::CLOSING, false)] {
            world.unit_mut(part).action = action;
            assert_eq!(met(&world, soldier, &[digger, gate_part, other]), [false, meets, meets]);
        }
    }

    /// The first soldier: a contact that changes no answer.
    fn idler_stand_in(world: &World<'_>) -> u32 {
        let id = world.units()[0].id;
        assert!(world.unit(id).is_some(), "a unit of the world");
        id
    }

    /// A unit at yaw 0 moving at half a tile a second straight at its neighbour loses its whole
    /// velocity and its part toward the neighbour, the same again; at 60 degrees from its way
    /// half of it, along the line to the neighbour; moving away or across it, nothing.
    #[test]
    fn the_slide_takes_the_way_toward_the_neighbour_twice() {
        let rows = crate::turrets::level(0.0, (6.5, 6.5));
        let (x, y) = slid((0.0, 0.0), 0.5, &rows, [0.0, 1.0, 0.0]).unwrap();
        assert!(x.abs() < 1.0e-6 && (y + 1.0).abs() < 1.0e-6, "({x}, {y})");
        let aside = [0.75f32.sqrt(), 0.5, 0.0];
        let (x, y) = slid((0.1, 0.0), 0.5, &rows, aside).unwrap();
        assert!((x - (0.1 - 0.25 * aside[0])).abs() < 1.0e-6, "x {x}");
        assert!((y + 0.5 + 0.25 * 0.5).abs() < 1.0e-6, "y {y}");
        assert_eq!(slid((0.0, 0.0), 0.5, &rows, [0.0, -1.0, 0.0]), None, "away");
    }

    /// The slide's conditions (00549353 to 0054942f): a hand-to-hand attacker under way near
    /// its point, meeting a comrade that attacks and waits to strike. Not with the comrade
    /// ready, an enemy, its point far off, or itself at rest.
    #[test]
    fn an_attacker_slides_off_a_comrade_waiting_to_strike() {
        let mut fixture = fixture();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let target = world.spawn(2, 1, 6.5, 8.5, None).unwrap();
        let attacker = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let comrade = world.spawn(1, 1, 6.5, 6.9, None).unwrap();
        let goal = Target::Unit { id: target, tile: (6, 8) };
        let (a, b) = (slot(&world, attacker), slot(&world, comrade));
        for index in [a, b] {
            world.unit_mut(index).goal = Goal { target: goal, ..Goal::default() };
        }
        world.unit_mut(a).speed = 0.5;
        world.unit_mut(b).reload_milliseconds = 0;
        world.unit_mut(a).approach = Some((6.5, 7.5));
        assert_eq!(world.slide_push(a, b), None, "the comrade is ready");
        world.unit_mut(b).reload_milliseconds = 400;
        let (x, y) = world.slide_push(a, b).expect("slides");
        assert!(x.abs() < 1.0e-6 && (y + 1.0).abs() < 1.0e-6, "({x}, {y})");
        // Its point 2.3 tiles off: 5.29 is over 2 · 0.5 + 4.
        world.unit_mut(a).approach = Some((6.5, 8.8));
        assert_eq!(world.slide_push(a, b), None, "its point is far");
        world.unit_mut(a).approach = Some((6.5, 7.5));
        world.unit_mut(b).owner = 2;
        world.set_war(1, 2, true);
        assert_eq!(world.slide_push(a, b), None, "an enemy");
        world.set_war(1, 2, false);
        assert!(world.slide_push(a, b).is_some(), "a neutral");
        world.unit_mut(a).speed = 0.0;
        assert_eq!(world.slide_push(a, b), None, "at rest");
    }

    /// Trampling (00549778 to 005498b3): a larger unit under way takes one hit point, whatever
    /// its blow, from an enemy of one tile standing still that it overlaps from far enough. Not
    /// from a neighbour moving, at peace, of its own size, too near its centre (`dbworld` row
    /// 79), of two tiles, or armoured to take no more than 1; nor at rest itself.
    #[test]
    fn a_larger_unit_under_way_tramples_a_standing_enemy() {
        let mut fixture = fixture();
        fixture.players = 3;
        fixture.classes[3] = fixture.classes[1];
        fixture.classes[3].inner_collision_sphere = 1.0;
        fixture.classes[1].tile_size = 1;
        for class in [1, 3] {
            fixture.classes[class].attack = 10.0;
            fixture.classes[class].combat_type = Some(0);
        }
        let mut world = fixture.world(3);
        let tank = world.spawn(1, 3, 6.5, 6.5, None).unwrap();
        let soldier = world.spawn(2, 1, 6.5, 7.2, None).unwrap();
        let (a, b) = (slot(&world, tank), slot(&world, soldier));
        world.set_war(1, 2, true);
        for index in [a, b] {
            world.unit_mut(index).action = crate::behavior::action::ADVANCE;
        }
        assert!(!world.tramples(a, b), "at rest");
        world.unit_mut(a).speed = 0.5;
        assert!(world.tramples(a, b), "under way");
        assert!(!world.tramples(b, a), "the smaller one never does");
        let before = world.unit(soldier).unwrap().hit_points;
        world.overlap(a, b);
        assert_eq!(world.unit(soldier).unwrap().hit_points, before - 1, "one hit point");
        world.unit_mut(b).speed = 0.5;
        assert!(!world.tramples(a, b), "a moving neighbour");
        world.unit_mut(b).speed = 0.0;
        world.set_war(1, 2, false);
        assert!(!world.tramples(a, b), "at peace");
        world.set_war(1, 2, true);
        world.relocate(b, 6.5, 7.1);
        assert!(!world.tramples(a, b), "0.36 is under row 79's 0.4");
        world.relocate(b, 6.5, 7.2);
        assert!(world.tramples(a, b), "back again");
        let class = fixture_class(&world, b);
        let (mut armoured, tables) = (class, crate::combat::Tables::even());
        let even = crate::combat::Handicap::None;
        armoured.armor = [8.6; crate::classes::COMBAT_TYPE_COUNT];
        assert!(!tables.tramples(&class, &armoured, even), "10 less 8.6 rounded to 9 is 1");
        armoured.armor = [8.5; crate::classes::COMBAT_TYPE_COUNT];
        assert!(tables.tramples(&class, &armoured, even), "8.5 rounds to 8");
    }

    /// The class of the unit at `index`, as its owner has it.
    fn fixture_class(world: &World<'_>, index: u32) -> crate::classes::Class {
        let class = *world.class_of(&world.units()[index as usize]);
        assert!(class.present, "a class in use");
        class
    }
}
