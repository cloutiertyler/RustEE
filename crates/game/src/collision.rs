//! Soft collision between units (`notes/movement.md` 3.2): units whose circles overlap push
//! each other apart, a little each tick, after they move.
//!
//! Each unit's collision step (`EEPhysicsModel::ResolveCollisions` 00549e61) runs after its
//! own update. A unit with no contacts and no blocked time, or stopped with no push, does
//! nothing. Otherwise it resolves each unit in its contact list (`crate::contacts`, newest
//! first, as `ResolveContacts` 005498c4 walks it) as a pair (`EEPhysicsModel::virtual_15`
//! 00549179), adding a push velocity to the neighbour (or, when it is the smaller one, only a
//! nudge that wakes the neighbour's own step), and to itself when the neighbour stands still;
//! then it moves by its own push (`EEPhysicsModel::ApplyPush` 00549a08), onto a tile it may
//! enter, and clears it. So pushes given by units that update earlier take effect in the same
//! tick, the others in the next, and every push sums in the original's order.
//!
//! Two large units (both radii at least 1) whose neighbour can move take the head-on rule
//! instead (`crate::head_on`). Citizens at work and gates are passed over, and a hand-to-hand
//! attacker slides off a comrade in its fight (`crate::pair_rules`).

use crate::behavior::physics::Physics;
use crate::scalar::X87;
use crate::units::{Order, Unit};
use crate::world::World;

/// The standard step's `dt`, for the tests.
#[cfg(test)]
const DT: f32 = crate::time::Step::STANDARD.seconds;
/// A push component under this is none (`DAT_0082cbd8`), and the nudge a smaller unit gives a
/// larger one.
pub(crate) const NUDGE: f32 = 0.001;
/// A scaled push whose components sum under this is dropped (`DAT_0082cbd4`).
const PUSH_FLOOR: f32 = 0.02;
/// A moving push whose speeds sum at or under this leaves the animation as if it had not
/// moved (`DAT_0082cbdc`, 0.03, `ApplyPush` 00549a08).
const WALK_FLOOR: f32 = f32::from_bits(0x3cf5_c28f);
/// The least distance a push may move a unit in a tick (`DAT_0082cbe0`): it caps the push
/// speed at `max(top speed, CAP_FLOOR / dt)`.
pub(crate) const CAP_FLOOR: f32 = 0.005;
/// The squared offsets two units at the same point take (`DAT_008254f0`), so they part along
/// the diagonal.
const COINCIDENT: f32 = 0.1;
/// Units per step of the push scale (`DAT_008abc80`): with more living units, pushes grow.
pub(crate) const UNITS_PER_SCALE: u32 = 2000;
/// Two units of at least this collision radius take the head-on rule (`DAT_0082cbe4`).
const LARGE: f32 = 1.0;
/// An attacker pushes its target this much as hard (`DAT_00825450`).
const TARGET_SHARE: f32 = 0.25;
/// The unit classes on water (`class+0x5d4` bit 2, which `EEUnitClass::EEUnitClass` sets for
/// them), and those under it (10 and 27, `FindContacts_005e8f0e`).
const WATER_CLASSES: [i32; 8] = [4, 8, 10, 14, 18, 21, 22, 27];
const SUBMERGED_CLASSES: [i32; 2] = [10, 27];

const _: () = assert!(NUDGE < PUSH_FLOOR, "a nudge alone never moves a unit");
const _: () = assert!(PUSH_FLOOR < WALK_FLOOR, "a push may move a unit that does not walk");
const _: () = assert!(TARGET_SHARE > 0.0 && TARGET_SHARE < 1.0);

/// The push scale for `living` units (`UpdateActiveUnits_00547aad`): one per 2000 units,
/// rounded up, at least 1.
pub(crate) fn push_scale(living: u32) -> u32 {
    let scale = living.div_ceil(UNITS_PER_SCALE).max(1);
    assert!(scale >= 1);
    assert!(scale <= crate::units::UNIT_COUNT_MAX / UNITS_PER_SCALE + 1);
    scale
}

/// The half side of the square of tiles a unit finds contacts in (`FindContacts_005e8f0e`):
/// half its collision radius, the whole radius from 1 up, at least half a tile.
pub(crate) fn reach(radius: f32) -> f32 {
    assert!(radius.is_finite() && radius >= 0.0, "a collision radius");
    let doubled = if radius >= 1.0 { radius + radius } else { radius };
    let reach = (doubled * 0.5).max(0.5);
    assert!(reach >= 0.5);
    reach
}

/// Whether units of `unit_class` are on water (`class+0x5d4` bit 2): ships, which take a water
/// mode (`crate::water`).
pub(crate) fn on_water(unit_class: i32) -> bool {
    let water = WATER_CLASSES.contains(&unit_class);
    assert!(!SUBMERGED_CLASSES.contains(&unit_class) || water, "under water is on water");
    assert!(unit_class >= 0 || !water, "a class id");
    water
}

/// A class's layer (`WATER_CLASSES`, `SUBMERGED_CLASSES`): bit 0 on water, bit 1 under it,
/// bit 2 a helicopter (class slot 23, which the helicopters' classes answer yes and the rest
/// no: `004b129c` for the helicopter and the helicopter priest, the flying bit `006264ed` for
/// the helicopter transport, `004b129f` for the airplane).
pub(crate) fn layer(unit_class: i32) -> u8 {
    let (water, submerged) =
        (WATER_CLASSES.contains(&unit_class), SUBMERGED_CLASSES.contains(&unit_class));
    let flies = crate::physics::model(unit_class) == crate::physics::Model::Helicopter;
    u8::from(water) | u8::from(submerged) << 1 | u8::from(flies) << 2
}

/// The unit classes of projectiles (`class+0x620`, which `EEUnitClass::EEUnitClass` 0061c35b sets
/// for 9, 11, 12 and 20), and the object (`class+0x4b8`) whose units keep no collisions.
const PROJECTILE_CLASSES: [i32; 4] = [9, 11, 12, 20];
const NO_COLLISIONS_OBJECT: u16 = 0x104;

/// Whether a unit of object `object` and class `class` has its collisions on (`u+0x2d8`,
/// `Initialize_005ed24b` 005ed2c4): its class is a path obstacle (`class+0x606`), flies only as a
/// helicopter does (the flying bit `class+0x5d4` with slot 23 answering yes), is no projectile's
/// (`class+0x620`), and is not object 0x104. Only a complex unit has the word: a simple one (a
/// mine, a tree, a bush: object `+0x30` null) is passed over by `FindContacts_005e8f0e`, so it
/// pushes nobody who walks past.
pub(crate) fn collisions_on(class: &crate::classes::Class, object: u16) -> bool {
    class.path_obstacle
        && crate::units::is_complex(class, object)
        && collides_by_model(class.unit_class)
        && !PROJECTILE_CLASSES.contains(&class.unit_class)
        && object != NO_COLLISIONS_OBJECT
}

/// Whether units of `unit_class` take part in soft collision by their model: on the ground or
/// water, or a helicopter (`EEComplexUnit::Initialize_005ed24b` turns collisions on for a
/// flying class only when it answers yes to slot 23); airplanes and air animals keep none.
fn collides_by_model(unit_class: i32) -> bool {
    let model = crate::physics::model(unit_class);
    matches!(
        model,
        crate::physics::Model::Land
            | crate::physics::Model::Naval
            | crate::physics::Model::Helicopter
    ) && !crate::physics::airborne(unit_class)
}

/// Whether a unit is moving, for the rules that treat stopped units apart: a scripted unit by
/// its speed and turn, one following orders while it has waypoints ahead (it keeps no speed).
fn moving(unit: &Unit) -> bool {
    if unit.action != 0 {
        unit.speed != 0.0 || unit.yaw_rate != 0.0
    } else {
        unit.waypoints_left() > 0
    }
}

/// Whether a neighbour stands still for the push back (`+0x238` 0 at 00549706, whatever it
/// turns); one following orders while it has no waypoint ahead.
pub(crate) fn standing(unit: &Unit) -> bool {
    let still = if unit.action != 0 { unit.speed == 0.0 } else { !moving(unit) };
    assert!(unit.speed.is_finite(), "a speed");
    assert!(still || unit.speed > 0.0 || unit.action == 0, "a unit under way has a speed");
    still
}

/// The pair push of a unit at `mine` from a neighbour at `theirs`, for radii `own` and
/// `other` (`virtual_15`): nothing beyond half their summed radii; inside, the squared
/// overlap times `own / other`, shared between the axes by their squared offsets, pointing
/// the neighbour away. The caller ensures both radii are positive.
///
/// In the original's x87 order (00549179 to 0054926a): `dx` stays on the stack and `dy` is
/// stored; `dx²` is never stored, `dy²` is; the reach, its square and the sum of squares are
/// compared unrounded; the sum, the share, the depth (`(reach² − sum)·(own/other)`, one store)
/// and each component are stored, the `y` component as `(1 − share)·depth` in one.
fn pair_push(mine: (f32, f32), theirs: (f32, f32), own: f32, other: f32) -> Option<(f32, f32)> {
    let dx = X87::load(mine.0) - theirs.0;
    let dy = mine.1 - theirs.1;
    let reach = (X87::load(own) + other) * 0.5;
    let reach_squared = reach * reach;
    let mut x_squared = dx * dx;
    let mut y_squared = (X87::load(dy) * dy).store();
    if X87::load(dy) * dy + x_squared > reach_squared {
        return None;
    }
    if x_squared == 0.0 && y_squared == 0.0 {
        (x_squared, y_squared) = (X87::load(COINCIDENT), COINCIDENT);
    }
    let squared = (y_squared + x_squared).store();
    let share = (x_squared / squared).store();
    let depth = ((reach_squared - squared) * (X87::load(own) / other)).store();
    let px = if dx >= 0.0 { -(depth * share) } else { depth * share };
    let y_part = ((1.0 - X87::load(share)) * depth).store();
    let py = if dy >= 0.0 { -y_part } else { y_part };
    Some((px, py))
}

/// The push applied for a tick, `push` scaled by `scale`, as speeds along x and y
/// (`ApplyPush` 00549a5a); `None` when its components sum under the floor. In the original's
/// x87 order: `x·scale` stored, `y·scale` left on the stack (its sign read there), the floor
/// tested on the unrounded sum of the magnitudes; the larger held to `cap` and the other in
/// proportion, `cap / larger` unrounded times the other, stored; an uncapped `y` stored.
fn push_step(push: (f32, f32), scale: u32, cap: f32) -> Option<(f32, f32)> {
    assert!(cap > 0.0 && cap.is_finite(), "a speed cap");
    let scale = X87::load_double(f64::from(scale));
    let (x, y) = ((X87::load(push.0) * scale).store(), X87::load(push.1) * scale);
    let signs = (if x > 0.0 { 1.0 } else { -1.0 }, if y > 0.0 { 1.0 } else { -1.0 });
    let (ax, ay) = (x.abs(), y.abs());
    if ay + ax < PUSH_FLOOR {
        return None;
    }
    let (vx, vy) = if ax > cap || ay > cap {
        if ay >= ax {
            ((X87::load(cap) / ay * ax).store(), cap)
        } else {
            (cap, (X87::load(cap) / ax * ay).store())
        }
    } else {
        (ax, ay.store())
    };
    assert!(vx <= cap && vy <= cap, "held to the cap");
    assert!(vx >= 0.0 && vy >= 0.0, "magnitudes");
    Some((signs.0 * vx, signs.1 * vy))
}

/// Whether a neighbour at `at`, of collision radius `radius`, stands within half that radius
/// of the point `waypoint` (005492e6): half the radius stored, squared on the stack, against
/// the squared distance `GE2DPoint::DistanceToSquared` (`lle` 10001bff) leaves there.
fn within_half(waypoint: (f32, f32), at: (f32, f32), radius: f32) -> bool {
    assert!(radius > 0.0, "a colliding neighbour");
    let (dx, dy) = (X87::load(waypoint.0) - at.0, X87::load(waypoint.1) - at.1);
    let half = radius * 0.5;
    assert!(dx.double().is_finite() && dy.double().is_finite(), "points on the map");
    dx * dx + dy * dy < X87::load(half) * half
}

/// Where a push of speeds `(vx, vy)` takes a unit at `(x, y)` in a tick (00549b4b): `dt` times
/// the speed plus the position on the stack, stored once.
fn pushed_to((x, y): (f32, f32), (vx, vy): (f32, f32), dt: f32) -> (f32, f32) {
    let to = ((X87::load(dt) * vx + x).store(), (X87::load(dt) * vy + y).store());
    assert!(to.0.is_finite() && to.1.is_finite(), "a point");
    // A tick's worth, give or take the store's rounding at the position's scale.
    assert!((to.0 - x).abs() <= vx.abs() * dt + 2.0 * f32::EPSILON * x.abs().max(1.0));
    to
}

impl World<'_> {
    /// Whether a unit takes part in soft collision: alive on the map, built, of a class with
    /// collisions on (`u+0x2d8`), on the ground or water (aircraft keep their own rules), and
    /// not a foundation still to begin (unit slot 22, `u+0x345`, `FindContacts_005e8f0e`): a
    /// site whose construction has begun pushes as a finished building does.
    pub(crate) fn collides(&self, unit: &Unit) -> bool {
        if !unit.alive || unit.held || crate::sight::waiting_to_begin(unit) {
            return false;
        }
        let class = self.class_of(unit);
        assert!(unit.x.is_finite() && unit.y.is_finite(), "a unit on the map");
        assert!(class.inner_collision_sphere.is_finite(), "classes load finite radii");
        let collides = collisions_on(class, unit.class) && class.inner_collision_sphere > 0.0;
        assert!(!collides || class.present, "only classes in use collide");
        collides
    }

    /// Unit `index`'s collision step, after its update (`ResolveCollisions` 00549e61), with
    /// pushes scaled by `scale` ([`push_scale`]).
    pub(crate) fn collide(&mut self, index: u32, scale: u32) {
        // Read in place: every unit not standing still comes here every tick, and most leave
        // at once.
        let unit = &self.units()[crate::map::index(index)];
        if !self.collides(unit) {
            // A living unit whose collisions are off (`u+0x2d8` clear) still sheds its blocked
            // time here (00549e95 to 00549f6e).
            let off = !collisions_on(self.class_of(unit), unit.class);
            if unit.alive && !unit.held && off && unit.blocked_ms != 0.0 {
                self.unit_mut(index).blocked_ms = 0.0;
            }
            return;
        }
        // No contacts and no blocked time: nothing to do (`ResolveCollisions` reads the list's
        // count, `u+0xc8`).
        let alone = self.contacts.nodes[crate::map::index(index)].next == crate::contacts::END;
        if alone && unit.blocked_ms == 0.0 {
            return;
        }
        let class = self.class_of(unit);
        // The building model's slots 18 and 3 do nothing (`EEPMBuilding`'s vtable 0082ccc0 holds
        // 006048ab, a bare return), so whatever presses on a building leaves it as it is, its
        // animation too **[sure: NeoEE never came to 00549e61 for one; mixed game 5013]**.
        if crate::physics::stands(class.unit_class) {
            return;
        }
        let pushed = unit.push.0.abs() >= NUDGE || unit.push.1.abs() >= NUDGE;
        // A hand-to-hand class (`class+0x61a`) whose head goal (`+0x1f0`) is an attack resolves
        // its contacts standing still too (00549f07).
        let fighting = class.melee && attacking(unit);
        if !moving(unit) && !(class.maximum_velocity > 0.0 && pushed) && !fighting {
            // A stopped unit with no push sheds its blocked time, and an idler that was
            // pushed into a walk stands again.
            self.unit_mut(index).blocked_ms = 0.0;
            self.pushed_animation(index, false);
            return;
        }
        // A helicopter meets its neighbours by its own model's slots 14 and 3 (`crate::hover`).
        if crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter {
            self.hover_contacts(index);
            self.hover_push(index, scale);
        } else if crate::submerged::submerged(class.unit_class) {
            // A submarine or sea animal by the submerged naval model's (`crate::submerged`).
            self.submerged_contacts(index);
            self.apply_submerged_push(index, scale);
        } else {
            self.resolve_contacts(index);
            self.apply_push(index, scale);
        }
        let after = &self.units()[crate::map::index(index)];
        assert_eq!(after.push, (0.0, 0.0), "a push is spent");
        assert!(after.alive, "pushes harm nobody");
    }

    /// The hot record of `unit` (`crate::lookup::Hot`), its chain link left unset: its
    /// position, and its collision radius (`+0x244`, `Unit::collision_radius`), reach and layer
    /// when its class collides. The reach is the class's inner sphere's (`class+0x474`), not the
    /// unit's own radius: `FindContacts_005e8f0e` reads the square it searches from the class,
    /// so a young animal, whose radius grows with it (`crate::herds`), searches as far as a
    /// grown one.
    pub(crate) fn hot_of(&self, unit: &Unit) -> crate::lookup::Hot {
        let class = self.class_of(unit);
        let on = collisions_on(class, unit.class);
        // A class that collides (`World::collides`) collides at the unit's own radius.
        let radius = if class.inner_collision_sphere > 0.0 { unit.collision_radius } else { 0.0 };
        // As [`World::collides`] asks of the class; a radius it would reject as not finite
        // takes no part either.
        let takes_part = on && radius > 0.0 && radius.is_finite();
        let (radius, reach) =
            if takes_part { (radius, reach(class.inner_collision_sphere)) } else { (0.0, 0.0) };
        let base = &self.rules.classes[usize::from(unit.class)];
        let footprint = crate::contacts::footprint(base.unit_class, base.tile_size);
        crate::lookup::Hot {
            x: unit.x,
            y: unit.y,
            cell_next: crate::lookup::NONE,
            radius,
            reach,
            layer: layer(class.unit_class),
            footprint,
            tile: crate::contacts::anchor(unit, footprint, self.map.side()),
        }
    }

    /// Resolves unit `index` against each unit in its contact list, newest first
    /// (`ResolveContacts` 005498c4, `crate::contacts`), so its pushes sum in the original's
    /// order. A pair farther apart than their circles reach does nothing ([`pair_push`]).
    fn resolve_contacts(&mut self, index: u32) {
        let own = self.hot[crate::map::index(index)];
        assert!(own.radius > 0.0, "only a colliding unit resolves contacts");
        let mut at = self.contacts.nodes[crate::map::index(index)].next;
        let mut visited = 0u32;
        let mut walk = crate::pair_rules::Walk::new();
        // Pairs push, stop and trample: a trampled neighbour that dies leaves this list, its node
        // read before. Nothing else changes it until the unit moves by its push. Two units
        // of radius at least 1 whose neighbour can move take the head-on rule
        // (`crate::head_on`; ships their own, `EEPMNaval::ResolveHeadOnCollision` 0054f84c); a
        // true answer from it ends the walk. Helicopters have their own walk (`crate::hover`).
        let model =
            crate::physics::model(self.class_of(&self.units[crate::map::index(index)]).unit_class);
        let land = matches!(model, crate::physics::Model::Land | crate::physics::Model::Naval);
        while at != crate::contacts::END && crate::map::index(visited) < self.contacts.nodes.len() {
            let node = self.contacts.nodes[crate::map::index(at)];
            if node.unit == crate::contacts::END {
                // The trampling of a chained unit killed its chain's head, next on the list.
                break;
            }
            let theirs = self.hot[crate::map::index(node.unit)].radius;
            let large = land && own.radius >= LARGE && theirs >= LARGE;
            // Counted before a head-on answer can end the walk at its first contact.
            visited += 1;
            let units = &self.units;
            let (unit, other) =
                (&units[crate::map::index(index)], &units[crate::map::index(node.unit)]);
            if !walk.meets(self, unit, other) {
                at = node.next;
                continue;
            }
            if large && self.mobile(node.unit) {
                if self.head_on(index, node.unit) {
                    break;
                }
            } else {
                self.overlap(index, node.unit);
            }
            at = node.next;
        }
        assert!(at == crate::contacts::END || visited > 0, "every contact resolved or ended");
        assert_eq!(self.hot[crate::map::index(index)], own, "contacts move nobody");
    }

    /// Whether unit `index` can move: a positive top speed, its group's pace held
    /// (`GetMaxSpeed_0046123f`, as `ResolveContacts` asks of each contact).
    fn mobile(&self, index: u32) -> bool {
        let unit = &self.units[crate::map::index(index)];
        let top = self.top_speed_of(unit);
        top > 0.0
    }

    /// One pair (`virtual_15` 00549179): unit `index` against neighbour `other`.
    pub(crate) fn overlap(&mut self, index: u32, other: u32) {
        let (mine, theirs) =
            (self.hot[crate::map::index(index)], self.hot[crate::map::index(other)]);
        let (own, their_radius) = (mine.radius, theirs.radius);
        // Both were listed colliding; no assertion here, on the per-contact path.
        if their_radius <= 0.0 {
            return;
        }
        let Some((px, py)) = pair_push((mine.x, mine.y), (theirs.x, theirs.y), own, their_radius)
        else {
            return;
        };
        let unit = &self.units[crate::map::index(index)];
        if unit.waypoints_left() == 1 {
            self.yield_last_waypoint(index, (theirs.x, theirs.y), their_radius);
        }
        // The neighbour's top speed, not the unit's (`mov ecx, edi` at 0054933d and 00549722).
        let mobile = self.mobile(other);
        let unit = &self.units[crate::map::index(index)];
        let neighbour = &self.units[crate::map::index(other)];
        let (target, still) = (attacks(unit, neighbour.id), standing(neighbour));
        // Measured after the yield, which may have stopped the unit.
        let slid = if own == their_radius && mobile { self.slide_push(index, other) } else { None };
        if let Some(push) = slid {
            self.units[crate::map::index(index)].push = push;
        }
        let pushed = &mut self.units[crate::map::index(other)].push;
        if own < their_radius || !mobile {
            // The larger or immovable neighbour's own collision step is only woken.
            if pushed.0.abs() < NUDGE && pushed.1.abs() < NUDGE {
                *pushed = (NUDGE, NUDGE);
            }
        } else {
            let share = if target { TARGET_SHARE } else { 1.0 };
            (pushed.0, pushed.1) = (pushed.0 + px * share, pushed.1 + py * share);
        }
        // A larger or immovable neighbour standing still pushes back, twice as hard.
        if still && (their_radius > own || !mobile) {
            let own_push = &mut self.units[crate::map::index(index)].push;
            (own_push.0, own_push.1) = (own_push.0 - (px + px), own_push.1 - (py + py));
        }
        if self.tramples(index, other) {
            // `TakeDamage(A, 1, A's player, 1)` (slot 0x70, 005498b0): one hit point, whatever
            // the blow would do, and no kill for `A`'s counter.
            let attacker = self.units[crate::map::index(index)].id;
            self.wound(other, 1, attacker);
        }
    }

    /// A unit on its last waypoint stops there when the neighbour at `(x, y)`, of collision
    /// radius `radius`, stands within half that radius of it (`virtual_15`: speed 0, order
    /// code 8, which the next arrival test counts as arrived).
    fn yield_last_waypoint(&mut self, index: u32, (x, y): (f32, f32), radius: f32) {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.waypoints_left(), 1, "on the last waypoint");
        let (wx, wy) = unit.waypoints[usize::from(unit.waypoint_next)];
        if !within_half(unit.waypoint_point(usize::from(unit.waypoint_next)), (x, y), radius) {
            return;
        }
        // A helicopter's transformation stays as its step committed it.
        self.hold_shown(index);
        let unit = self.unit_mut(index);
        unit.speed = 0.0;
        if unit.action != 0 {
            // Only the order code: the arrival flag `+0x33f` is the arrival test's
            // (`FUN_006213d8`, true on order code 8), which `EEPMLand::UpdateMovement` runs in
            // the next physics action, after that tick's transitions (neoee-22, tick 188).
            unit.order_code = crate::units::ORDER_STOPPED;
        } else {
            // A unit on orders passes the waypoint; a move whose goal it was ends there.
            self.next_waypoint(index);
            let unit = self.unit_mut(index);
            if unit.order == (Order::Move { goal: (wx, wy) }) {
                unit.order = Order::Idle;
            }
        }
        assert_eq!(self.units()[crate::map::index(index)].speed, 0.0, "stopped");
    }

    /// Moves unit `index` by its push for the tick (`ApplyPush` 00549a08), when the tile it
    /// lands on may be entered, and clears the push. A move adds the tick to its blocked time.
    fn apply_push(&mut self, index: u32, scale: u32) {
        // Read in place, before the push is cleared: every pushed unit comes here every tick.
        let unit = &self.units[crate::map::index(index)];
        let cap = self.top_speed_of(unit).max(CAP_FLOOR / self.time_step().seconds);
        let step = push_step(unit.push, scale, cap);
        let large = unit.collision_radius >= crate::hover::RATES_RESET_RADIUS;
        #[allow(clippy::cast_precision_loss, reason = "a side under 512")]
        let side = self.map().side() as f32;
        let seconds = self.time_step().seconds;
        let tick = self.time_step().milliseconds;
        // A push moves a ship, a submarine or a helicopter but not its height
        // (`MoveToPoint_005f0252`); a land unit is then aligned to the ground it was pushed to
        // (`AlignToGround_005ee7d7`, 00549dc6): its height, its tilt, sampled along the tilt it
        // had, and its yaw read back from its transformation. The blocked time
        // is read first and put back after the move's tile change cleared it, or, when it was
        // 0 and the push changes the tile, seeded from the second stamp plus a tick (00549b8e,
        // `EEPMNaval::ApplyPush` 0054f05e the same).
        let landing = step.map(|speeds| (speeds, pushed_to((unit.x, unit.y), speeds, seconds)));
        let allowed =
            landing.filter(|(_, (x, y))| *x < side && *y < side && self.may_push(unit, (*x, *y)));
        let moving = allowed.map(|(speeds, at)| (speeds, at, blocked_kept(unit, at, tick)));
        let (z, class) = (unit.z, self.class_of(unit));
        let aligned = crate::physics::model(class.unit_class) == crate::physics::Model::Land
            && !crate::submerged::submerged(class.unit_class)
            && !crate::physics::airborne(class.unit_class);
        let (tilts, held) = (crate::models::leans(class), aligned.then(|| self.placement(unit)));
        let axes = unit.file_axes;
        self.unit_mut(index).push = (0.0, 0.0);
        let Some((speeds, (x, y), kept)) = moving else {
            self.pushed_animation(index, false);
            return;
        };
        self.relocate(index, x, y);
        let aligned = held.map(|rows| self.aligned(&rows, (x, y), tilts));
        let moved = self.unit_mut(index);
        if let Some((yaw, pitch, roll)) = aligned {
            moved.yaw = yaw;
            moved.held_tilt = (tilts.0 || tilts.1).then_some((pitch, roll));
        } else {
            // Only the place is written.
            (moved.z, moved.file_axes) = (z, axes);
        }
        moved.blocked_ms = kept;
        // Turning to a facing (physics action 5), a unit whose collision radius (`+0x244`) is
        // at least 1 has its rates zeroed (00549c8d).
        if moved.physics == Physics::TurnToFacing && large {
            (moved.yaw_rate, moved.attitude.pitch_rate) = (0.0, 0.0);
        }
        moved.add_blocked(tick);
        // The animation follows a move only under a physics action other than walking (0) and
        // the facing turn (5), and counts as one only past the walk floor (00549a08).
        let physics = moved.physics;
        if !matches!(physics, Physics::Walk | Physics::TurnToFacing) {
            self.pushed_animation(index, walks_on(speeds));
        }
        let moved = &self.units[crate::map::index(index)];
        assert!(moved.blocked_ms > 0.0, "a push counts as blocked time");
        assert!(speeds.0.abs() <= cap && speeds.1.abs() <= cap, "capped");
    }
}

/// The blocked time a push puts back on `unit` after moving it to `(x, y)` (00549a08, before
/// `MoveToPoint_005f0252`): its own, unless it is 0 and the push takes it to another tile while
/// the second stamp (`+0x24c`) is not, when the second stamp plus `tick`.
fn blocked_kept(unit: &Unit, (x, y): (f32, f32), tick: f32) -> f32 {
    assert!(x >= 0.0 && y >= 0.0, "a point on the map");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    let other_tile = (x as u32, y as u32) != unit.tile();
    let seeded = other_tile && unit.blocked_ms == 0.0 && unit.blocked_before_ms != 0.0;
    let sum = X87::load(unit.blocked_before_ms) + tick;
    let kept = if seeded { sum.store() } else { unit.blocked_ms };
    assert!(!seeded || kept >= tick, "seeded past a tick");
    kept
}

/// Whether a push that moved a unit at `speeds` (the capped speeds, signed) is enough to walk
/// it: the two magnitudes' sum on the stack above `DAT_0082cbdc` (0.03), a floor above the
/// push's own (00549a08); at or under it the push counts as none for the animation.
fn walks_on(speeds: (f32, f32)) -> bool {
    assert!(speeds.0.is_finite() && speeds.1.is_finite(), "capped speeds");
    let walks = X87::load(speeds.1.abs()) + speeds.0.abs() > WALK_FLOOR;
    assert!(!walks || speeds.0 != 0.0 || speeds.1 != 0.0, "a still push walks no one");
    walks
}

/// Whether `unit`'s head goal (`+0x1f0`) is an attack on a unit (kind 2, `EEUGAttackUnit`):
/// an auto waypoint before the attack heads it instead.
fn attacking(unit: &Unit) -> bool {
    let attack = matches!(unit.goal.target, crate::behavior::Target::Unit { .. });
    let head = attack && unit.chain.head(&unit.goal).is_none();
    assert!(!head || unit.goal.is_some(), "a head goal");
    head
}

/// Whether `unit` is attacking the unit `target` (its goal kind 2, `EEUGAttackUnit`, on it).
fn attacks(unit: &Unit, target: u32) -> bool {
    assert_ne!(unit.id, target, "a pair of two units");
    // The head goal (`+0x1f0`): an auto waypoint before the attack is none.
    let scripted = matches!(unit.goal.target, crate::behavior::Target::Unit { id, .. } if id == target)
        && unit.chain.head(&unit.goal).is_none();
    let ordered = unit.action == 0 && unit.order == Order::Attack { target };
    assert!(!(scripted && ordered) || unit.action != 0, "a unit follows a script or orders");
    assert!(!ordered || unit.action == 0, "orders drive only unscripted units");
    scripted || ordered
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{
        DT, blocked_kept, pair_push, push_scale, push_step, pushed_to, reach, walks_on, within_half,
    };

    /// A move to another tile keeps the blocked time as the second stamp and clears it
    /// (`EEUnit::SetTile` 00616f9d); a move within the tile keeps it. A push puts the blocked
    /// time read before its move back (00549a08), or, from 0 onto another tile with a second
    /// stamp, seeds it from the stamp plus a tick.
    #[test]
    fn a_new_tile_clears_the_blocked_time_and_a_push_puts_it_back() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).blocked_ms = 150.0;
        world.relocate(index, 5.9, 5.2);
        assert_eq!(world.units()[index as usize].blocked_ms, 150.0, "the same tile");
        world.relocate(index, 6.1, 5.2);
        let unit = world.units()[index as usize];
        assert_eq!((unit.blocked_ms, unit.blocked_before_ms), (0.0, 150.0), "a new tile");
        assert_eq!(blocked_kept(&unit, (6.2, 5.2), 50.0), 0.0, "the same tile keeps 0");
        assert_eq!(blocked_kept(&unit, (7.0, 5.2), 50.0), 200.0, "seeded from the stamp");
        world.unit_mut(index).blocked_ms = 40.0;
        let unit = world.units()[index as usize];
        assert_eq!(blocked_kept(&unit, (7.0, 5.2), 50.0), 40.0, "its own when not 0");
    }

    /// A push that moves a unit walks its animation only past 0.03 (`DAT_0082cbdc` in
    /// `ApplyPush` 00549a08), above the 0.02 floor under which the push is dropped: a push
    /// of 0.025 moves the unit but leaves it standing; the signs do not count.
    #[test]
    fn a_small_push_moves_without_walking() {
        let small = push_step((0.02, -0.005), 1, 1.0).expect("past the push floor");
        assert!(!walks_on(small), "0.025 moves but does not walk");
        assert!(!walks_on((0.03, 0.0)) && !walks_on((0.0, -0.03)), "0.03 itself does not");
        assert!(walks_on((-0.02, 0.0101)), "past 0.03 walks");
        assert!(walks_on((0.5, 0.0)), "a shove walks");
    }

    /// The pair push keeps the original's stores (`pair_push`): it equals the double
    /// computation stored where the original stores, and for some offsets differs from the
    /// same formula rounded after every `f32` operation.
    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn the_pair_push_keeps_its_stores() {
        let mut differing = 0;
        for step in 1..3000u16 {
            let mine = (5.0 + f32::from(step) * 0.000_13, 5.0 + f32::from(step) * 0.000_29);
            let theirs = (4.67, 4.81);
            let (own, other) = (0.6f32, 0.45f32);
            let Some((px, py)) = pair_push(mine, theirs, own, other) else { continue };
            let (dx, dy) = (f64::from(mine.0) - f64::from(theirs.0), mine.1 - theirs.1);
            let reach = (f64::from(own) + f64::from(other)) * 0.5;
            let y2 = (f64::from(dy) * f64::from(dy)) as f32;
            let sum = (f64::from(y2) + dx * dx) as f32;
            let share = (dx * dx / f64::from(sum)) as f32;
            let ratio = f64::from(own) / f64::from(other);
            let depth = ((reach * reach - f64::from(sum)) * ratio) as f32;
            assert_eq!(px, -(depth * share), "{mine:?}");
            assert_eq!(py, -(((1.0 - f64::from(share)) * f64::from(depth)) as f32));
            let (fx, fy) = (mine.0 - theirs.0, mine.1 - theirs.1);
            let single_sum = fx * fx + fy * fy;
            let single = own / other * (((own + other) * 0.5).powi(2) - single_sum);
            differing += u32::from(single * (fx * fx / single_sum) != depth * share);
        }
        assert!(differing > 0, "the stack order shows somewhere");
    }

    /// Two units of radius 0.5 a tenth of a tile apart along x: the neighbour is pushed away
    /// along x all but a rounding, by the squared overlap; beyond half their radii, nothing.
    #[test]
    fn overlapping_units_push_apart() {
        let (px, py) = pair_push((0.1, 0.0), (0.0, 0.0), 0.5, 0.5).unwrap();
        assert!((px + (0.25 - 0.01)).abs() < 1.0e-6, "away from the unit, along x");
        // The share is the unrounded `dx²` over its stored sum, a hair from 1, so the original
        // leaves a push of about 10⁻⁸ along y.
        assert!(py.abs() < 1.0e-7, "next to nothing along y");
        let (px, _) = pair_push((-0.1, 0.0), (0.0, 0.0), 0.5, 0.5).unwrap();
        assert!(px > 0.0, "the other way round");
        assert!(pair_push((0.6, 0.0), (0.0, 0.0), 0.5, 0.5).is_none(), "out of reach");
        let (px, py) = pair_push((0.0, 0.0), (0.0, 0.0), 0.5, 0.5).unwrap();
        assert!(px < 0.0 && py < 0.0 && px == py, "at one point, along the diagonal");
        let (big, _) = pair_push((0.1, 0.0), (0.0, 0.0), 1.0, 0.5).unwrap();
        assert!(big < px, "a larger unit pushes harder");
    }

    /// The push scale grows by one per 2000 living units; a push is held to the cap and
    /// dropped under the floor.
    #[test]
    fn pushes_are_scaled_capped_and_floored() {
        assert_eq!((push_scale(0), push_scale(2000), push_scale(2001)), (1, 1, 2));
        assert_eq!(push_step((0.01, 0.005), 1, 1.0), None, "under the floor");
        assert_eq!(push_step((-4.0, 2.0), 1, 1.0), Some((-1.0, 0.5)), "held to the cap");
        assert_eq!(push_step((0.5, 0.0), 2, 2.0), Some((1.0, -0.0)), "scaled");
        let (x, _) = pushed_to((3.0, 4.0), (1.0, 0.0), DT);
        assert!((x - 3.05).abs() < 1.0e-6, "a tick's worth");
        assert_eq!((reach(0.3), reach(1.5)), (0.5, 1.5), "half a tile at least");
    }

    /// The last-waypoint stop compares the unrounded squared distance with the unrounded square
    /// of the stored half radius: it always agrees with the double computation, and on the
    /// edge sometimes disagrees with the `f32` sums the port used before.
    #[test]
    fn the_stop_near_a_waypoint_keeps_the_squares_unrounded() {
        let (waypoint, radius) = ((7.5f32, 3.5f32), 0.9f32);
        let mut differing = 0u32;
        for step in 0..20_000u16 {
            let angle = f32::from(step) * 0.000_314;
            let reach = 0.45f32;
            let (cos, sin) = (crate::scalar::cos(angle), crate::scalar::sin(angle));
            let at = (waypoint.0 + reach * cos, waypoint.1 + reach * sin);
            let (dx, dy) =
                (f64::from(waypoint.0) - f64::from(at.0), f64::from(waypoint.1) - f64::from(at.1));
            let half = f64::from(radius * 0.5);
            let near = within_half(waypoint, at, radius);
            assert_eq!(near, dx * dx + dy * dy < half * half, "{at:?}");
            let (fx, fy) = (waypoint.0 - at.0, waypoint.1 - at.1);
            differing += u32::from(near != (fx * fx + fy * fy < radius * 0.5 * (radius * 0.5)));
        }
        assert!(differing > 0, "the f32 sums show on the edge");
    }

    /// The push keeps `ApplyPush`'s stores: the capped share `cap / larger · smaller` unrounded
    /// before its store, and the step `dt · v + position` stored once. Each equals the double
    /// computation stored there; the old order (the quotient stored, the step stored before the
    /// sum) differs for some pushes.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn the_push_keeps_its_stores() {
        let mut differing = 0u32;
        for step in 1..3000u16 {
            let push = (-3.1 - f32::from(step) * 0.000_77, 1.3 + f32::from(step) * 0.000_41);
            let cap = 0.6f32;
            let (vx, vy) = push_step(push, 1, cap).unwrap();
            let share = (f64::from(cap) / f64::from(push.0.abs()) * f64::from(push.1)) as f32;
            assert_eq!((vx, vy), (-cap, share), "{push:?}");
            let at = (10.3f32 + f32::from(step) * 0.001, 7.7f32);
            let to = pushed_to(at, (vx, vy), DT);
            let dt = f64::from(DT);
            assert_eq!(to.1, (dt * f64::from(vy) + f64::from(at.1)) as f32);
            let old = (cap / push.0.abs() * push.1, at.1 + DT * (cap / push.0.abs() * push.1));
            differing += u32::from(old.0 != share || old.1 != to.1);
        }
        assert!(differing > 0, "the old order shows somewhere");
    }

    /// The fixture's fighters with collisions on, a collision radius of half a tile, and an
    /// infantryman's pace (0.6 tiles a second, as the Clubman's).
    fn colliding() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].maximum_velocity = 0.6;
        fixture.classes[1].path_obstacle = true;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture
    }

    /// `FindContacts_005e8f0e` takes the half side of the square it searches from the class's
    /// inner sphere (`class+0x474`), not from the unit's own radius (`+0x244`): a young animal
    /// of a class with a sphere of 1.5, its radius 0.6 while it grows, searches 1.5 tiles round,
    /// where its own radius would give half a tile. Its pushes still use its own radius.
    #[test]
    fn contacts_are_found_as_far_as_the_class_reaches() {
        let mut fixture = colliding();
        fixture.classes[1].inner_collision_sphere = 1.5;
        let mut world = fixture.world(3);
        let young = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(young).unwrap();
        world.unit_mut(index).collision_radius = 0.6;
        let hot = world.hot_of(&world.units()[index as usize]);
        assert_eq!(hot.reach, 1.5, "the class's reach");
        assert_eq!(hot.radius, 0.6, "its own radius");
        assert_eq!(reach(0.6), 0.5, "what its own radius would have given");
    }

    /// A fighter walks along y = 6.5 past another of its player's standing just off its line:
    /// the standing one is shoved further off it and along, a push left pending at a save is
    /// kept by it, and the loaded world plays on to the same checksums.
    #[test]
    fn a_walker_shoves_a_bystander_aside() {
        use crate::command::{Action, Command};
        let (mut fixture, mut copy) = (colliding(), colliding());
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let bystander = world.spawn(1, 1, 6.5, 6.7, None).unwrap();
        let action = Action::Move { unit: walker, goal: (9, 6) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        let mut pending = false;
        let mut bytes = std::vec![0u8; 1 << 20];
        let mut length = 0;
        for _ in 0..240 {
            world.step();
            let held = world.unit(bystander).unwrap().push;
            if !pending && held != (0.0, 0.0) {
                pending = true;
                length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            }
        }
        assert!(pending, "a push waited for the bystander's step");
        let moved = *world.unit(bystander).unwrap();
        assert!(moved.y > 6.8, "pushed off the walker's line: {}", moved.y);
        assert!(moved.x != 6.5, "and along it");
        let mut loaded = copy.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        let mut replayed = colliding();
        let mut again = replayed.world(3);
        again.spawn(1, 1, 3.5, 6.5, None).unwrap();
        again.spawn(1, 1, 6.5, 6.7, None).unwrap();
        again.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        while again.tick() < loaded.tick() {
            again.step();
        }
        crate::digest::assert_alike(&loaded, &again);
        loaded.step();
        again.step();
        crate::digest::assert_alike(&loaded, &again);
    }

    /// A small unit among three larger ones standing still (radius 0.9) is shoved back by each,
    /// twice its pair push, summed in its contact list's order: newest first, the third placed,
    /// the second, the first, as `ResolveContacts` walks it. The positions are ones where `f32`
    /// sums in slot order differ in their last bit, so a changed order fails here.
    #[test]
    fn pushes_sum_in_contact_order() {
        let mut fixture = colliding();
        fixture.classes[2].path_obstacle = true;
        fixture.classes[2].inner_collision_sphere = 0.9;
        let mut world = fixture.world(3);
        let small = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let placed = [(6.9, 6.6), (6.2, 6.8), (6.35, 6.3)];
        let slots = placed.map(|(x, y)| {
            let id = world.spawn(1, 2, x, y, None).unwrap();
            world.index_of(id).unwrap()
        });
        let index = world.index_of(small).unwrap();
        let mut listed = [0u32; 8];
        let count = world.contacts_of(index, &mut listed);
        assert_eq!(listed[..count], [slots[2], slots[1], slots[0]], "newest first");
        let pushes = placed.map(|(x, y)| pair_push((6.5, 6.5), (x, y), 0.5, 0.9).unwrap());
        let sum = |order: [usize; 3]| {
            order.iter().fold((0.0f32, 0.0f32), |(sx, sy), at| {
                let (px, py) = pushes[*at];
                (sx - (px + px), sy - (py + py))
            })
        };
        world.resolve_contacts(index);
        let push = world.unit(small).unwrap().push;
        let bits = |(x, y): (f32, f32)| (x.to_bits(), y.to_bits());
        assert_eq!(bits(push), bits(sum([2, 1, 0])), "summed newest first");
        assert_ne!(bits(push), bits(sum([0, 1, 2])), "slot order would sum otherwise");
    }

    /// A neighbour that cannot move is only woken, however small, and shoves the unit that meets
    /// it back by twice the push: the top speed the push asks is the neighbour's (`mov ecx, edi`
    /// before `GetMaxSpeed` at 0054933f and 00549724). One that can move takes the push and,
    /// smaller, gives none back.
    #[test]
    fn an_immovable_neighbour_shoves_back() {
        for speed in [0.0f32, 0.6] {
            let mut fixture = colliding();
            fixture.classes[2].path_obstacle = true;
            fixture.classes[2].inner_collision_sphere = 0.4;
            fixture.classes[2].maximum_velocity = speed;
            let mut world = fixture.world(3);
            let mover = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let met = world.spawn(1, 2, 6.7, 6.6, None).unwrap();
            let (index, other) = (world.index_of(mover).unwrap(), world.index_of(met).unwrap());
            let (px, py) = pair_push((6.5, 6.5), (6.7, 6.6), 0.5, 0.4).unwrap();
            world.resolve_contacts(index);
            let pushes = (world.units()[index as usize].push, world.units()[other as usize].push);
            if speed == 0.0 {
                assert_eq!(pushes, ((-(px + px), -(py + py)), (0.001, 0.001)), "shoved back");
            } else {
                assert_eq!(pushes, ((0.0, 0.0), (px, py)), "the neighbour gives way");
            }
        }
    }

    /// `ResolveCollisions` (00549e61): a unit standing still with no push resolves no contacts,
    /// unless its class fights hand to hand (`class+0x61a`) and its head goal is an attack
    /// (00549f07), when it shoves the neighbour it overlaps like a walker.
    #[test]
    fn a_standing_melee_attacker_still_shoves() {
        for melee in [false, true] {
            let mut fixture = colliding();
            fixture.classes[1].melee = melee;
            let mut world = fixture.world(3);
            let fighter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 9.5, 6.5, None).unwrap();
            let neighbour = world.spawn(1, 1, 6.8, 6.6, None).unwrap();
            let index = world.index_of(fighter).unwrap();
            let goal = crate::behavior::Target::Unit { id: target, tile: (9, 6) };
            world.unit_mut(index).goal.target = goal;
            world.unit_mut(index).action = 1;
            assert_eq!(world.units()[index as usize].speed, 0.0, "standing");
            world.collide(index, 1);
            let push = world.unit(neighbour).unwrap().push;
            assert_eq!(push != (0.0, 0.0), melee, "only the hand-to-hand fighter shoves");
        }
    }

    /// A building on the building model takes no collision step: `EEPMBuilding`'s slot 18 is a
    /// bare return (vtable 0082ccc0), so an idle one pressed on keeps the animation it plays,
    /// the graphic's 13 among them, where a unit on the land model stands again (7, held) in
    /// `ResolveCollisions` (00549f56).
    #[test]
    fn a_building_pressed_on_keeps_its_animation() {
        use crate::animation::{IDLE, WALK};
        for (unit_class, kept) in [(2, WALK), (19, WALK), (29, WALK), (24, IDLE)] {
            let mut fixture = colliding();
            fixture.classes[2] = fixture.classes[1];
            (fixture.classes[2].unit_class, fixture.classes[2].maximum_velocity) =
                (unit_class, 0.0);
            let mut world = fixture.world(3);
            let hall = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            world.spawn(1, 1, 6.8, 6.6, None).unwrap();
            world.unit_mut(index).action = crate::behavior::action::IDLE;
            world.start_animation(index, WALK, false);
            world.collide(index, 1);
            let after = world.unit(hall).unwrap();
            assert_eq!(after.animation, kept, "unit class {unit_class}");
            assert_eq!(after.animation_held, kept == IDLE, "unit class {unit_class}");
        }
    }

    /// A unit whose collisions are off (`u+0x2d8` clear: no `path_obstacle`) sheds its blocked
    /// time at its collision step (00549e95), as one standing still does.
    #[test]
    fn collisions_off_shed_the_blocked_time() {
        let mut fixture = colliding();
        fixture.classes[1].path_obstacle = false;
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        world.unit_mut(index).blocked_ms = 150.0;
        world.collide(index, 1);
        assert_eq!(world.unit(walker).unwrap().blocked_ms, 0.0, "shed");
    }

    /// `FindContacts_005e8f0e` passes over an object with no complex part (`+0x30` null): a unit
    /// walking up to a mine (unit class 1, a path obstacle with a collision sphere) has no
    /// contact and takes no push, where a building of the same sphere shoves it back.
    #[test]
    fn a_mine_pushes_nobody() {
        for (unit_class, pushes) in [(1, false), (2, true)] {
            let mut fixture = colliding();
            fixture.classes[2].path_obstacle = true;
            fixture.classes[2].inner_collision_sphere = 1.0;
            fixture.classes[2].maximum_velocity = 0.0;
            fixture.classes[2].unit_class = unit_class;
            let mut world = fixture.world(3);
            let met = world.spawn(1, 2, 6.5, 5.5, None).unwrap();
            let walker = world.spawn(1, 1, 6.45, 6.1, None).unwrap();
            let index = world.index_of(walker).unwrap();
            assert_eq!(world.collides(world.unit(met).unwrap()), pushes, "{unit_class}");
            (world.unit_mut(index).action, world.unit_mut(index).speed) = (1, 0.4);
            world.resolve_contacts(index);
            assert_eq!(world.units()[index as usize].push != (0.0, 0.0), pushes, "{unit_class}");
        }
    }

    /// `Initialize_005ed24b` turns collisions off for a projectile's class (`class+0x620`, unit
    /// classes 9, 11, 12 and 20) and for object 0x104, whatever `path_obstacle` says: such a
    /// unit takes no part and sheds its blocked time at its collision step.
    #[test]
    fn projectiles_and_object_0x104_keep_no_collisions() {
        let fixture = colliding();
        for (unit_class, object) in [(9, 1u16), (20, 1), (0, 0x104)] {
            let mut class = fixture.classes[1];
            (class.unit_class, class.path_obstacle) = (unit_class, true);
            assert!(!super::collisions_on(&class, object), "off for {unit_class} {object}");
        }
        let fixture = colliding();
        assert!(super::collisions_on(&fixture.classes[1], 1), "a fighter collides");
    }

    /// A push aligns a land unit to the ground it lands on (`AlignToGround_005ee7d7` from
    /// 00549dd7): its height is the ground's there, and the tilt sampled along the tilt it had,
    /// so on ground that steepens it is not the one a step would give. The tilt is saved with
    /// the game, read by the placement, and forgotten at its next step.
    #[test]
    fn a_pushed_gun_is_set_on_the_ground() {
        let mut fixture = crate::world::tests::Fixture::new();
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| (y * y) as f32 * 0.06);
        fixture.classes[1].tilts = (true, true);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.3, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).push = (0.0, 1.0);
        world.apply_push(index, 1);
        let pushed = world.units()[crate::map::index(index)];
        assert!(pushed.y > 5.3, "it moved");
        assert_eq!(Some(pushed.z), world.map().height_at(pushed.x, pushed.y), "on the ground");
        let (pitch, roll) = pushed.held_tilt.expect("a tilt of its own");
        let stepped = world.ground_tilt(&pushed, (true, true));
        assert!(pitch * stepped.0 > 0.0 && roll.abs() < 1.0e-3, "up the same slope");
        // Sampled along the axis of the tilt it had, which reaches less far over the ground.
        assert!(pitch.abs() < stepped.0.abs(), "{pitch} under a step's {}", stepped.0);
        assert_eq!(world.land_tilt(&pushed), (pitch, roll), "what its placement holds");
        world.relocate(index, pushed.x, pushed.y);
        assert_eq!(world.units()[crate::map::index(index)].held_tilt, None, "until it steps");
    }

    /// `ApplyPush` (00549a08) asks `FUN_0062c7c8` of the landing tile even when it is the unit's
    /// own, where the step (`0054e275`) accepts its own tile at once: on a tile its class may not
    /// enter, a unit may step within it but not be pushed within it.
    #[test]
    fn a_push_asks_even_the_units_own_tile() {
        let mut fixture = colliding();
        fixture.classes[1].passes[1] = false;
        let mut world = fixture.world(3);
        let fighter = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        assert!(world.map.set_class(6, 6, 1), "a tile on the map");
        let unit = *world.unit(fighter).unwrap();
        assert!(world.may_step(&unit, (6.6, 6.6)), "the step keeps its own tile");
        assert!(!world.may_push(&unit, (6.6, 6.6)), "the push asks it");
        assert!(world.may_push(&unit, (5.6, 6.6)), "a tile it may enter");
    }

    /// A push leaves a helicopter's height as it was (`MoveToPoint_005f0252`, 0054c861), and
    /// sets a land unit on the ground (`AlignToGround_005ee7d7`), which the elevation factor
    /// reads.
    #[test]
    fn only_a_flier_keeps_its_height_when_pushed() {
        for (kind, height) in [(7, 2.5), (5, 0.0)] {
            let mut fixture = colliding();
            fixture.classes[1].unit_class = kind;
            pushed_from_a_height(&mut fixture, height);
        }
    }

    /// Pushes a fighter held 2.5 above flat ground, and expects it at `height` after.
    fn pushed_from_a_height(fixture: &mut crate::world::tests::Fixture, height: f32) {
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).z = 2.5;
        world.unit_mut(index).push = (4.0, 0.0);
        world.apply_push(index, 1);
        let pushed = *world.unit(id).unwrap();
        assert!(pushed.x > 6.5, "pushed along x");
        assert_eq!(pushed.z, height, "unit class {}", world.class_of(&pushed).unit_class);
    }

    /// A fighter sent to the tile another stands on stops short of it rather than walking onto
    /// it, and the two come to rest nearly their summed half radii apart; without collisions
    /// it would stand on the other's spot.
    #[test]
    fn a_walker_stops_short_of_an_occupied_goal() {
        use crate::command::{Action, Command};
        let mut fixture = colliding();
        let mut world = fixture.world(3);
        let walker = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let sitter = world.spawn(1, 1, 9.5, 6.5, None).unwrap();
        let action = Action::Move { unit: walker, goal: (9, 6) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        for _ in 0..400 {
            world.step();
        }
        let (a, b) = (*world.unit(walker).unwrap(), *world.unit(sitter).unwrap());
        assert_eq!(a.order, crate::units::Order::Idle, "the move is over");
        let apart = crate::scalar::sqrt((a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y));
        assert!(apart > 0.4, "apart: {apart}");
        // Pushes under the floor may pass back and forth between them, but move nobody.
        for _ in 0..20 {
            world.step();
        }
        let (c, d) = (*world.unit(walker).unwrap(), *world.unit(sitter).unwrap());
        assert_eq!(((a.x, a.y), (b.x, b.y)), ((c.x, c.y), (d.x, d.y)), "at rest");
    }
}
