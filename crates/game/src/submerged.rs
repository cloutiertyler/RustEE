//! The submerged naval model's stop, turns, contacts and push (`EEPMSubmergedNaval`, vtable
//! 0082cd00's code; `notes/movement.md` 6.6), read from the disassembly. The submarines (unit
//! class 10) are built on it, and the sea animals' model (`EEPMSeaAnimal`, vtable 0082cc5c, unit
//! class 27) reaches the same code through one-call thunks for its slots 3 (the push, 005517f3),
//! 4 (the turn toward a target, 005515ac), 14 (the contacts, 00551fdc), 19 (the stop, 00551cee),
//! 20 (the turn to a facing, 00551ec9) and 21 (the static collision, 005521a8). Its slot 13 is the
//! base's (`DispatchStationaryOrMoving_005488d1`), whose bob at rest is the sea animal's empty
//! slot 2, so standing at rest does nothing.
//!
//! - **The stop** (00551cee) is the ship's (`EEPMNaval::UpdateStop` 00550008, `World::coast`)
//!   without the settling at rest and the hull's bob: the rates become (decayed yaw rate, 0, 0),
//!   so the pitch rate is cleared whenever it runs; the speed falls by the acceleration for the
//!   tick; and unless both are then 0 the unit drifts along its new yaw through its slot 21.
//! - **The turn toward a target** (005515ac) is the ship's (0054ee13, `crate::turn_in_place`)
//!   without the bob: the rates become (yaw rate, 0, 0).
//! - **The turn to a facing** (00551ec9) is the ship's (005501e0) without the bob: at rest under
//!   a location goal the rates become (turn rate, 0, 0).
//! - **The static collision** (005521a8) is the ship's (`World::naval_step_along`) but for the
//!   blocked time, which takes the whole tick, and the height, which it keeps (under physics
//!   action 0 it steps the height, `StepSubmergedHeight_0062a4b8`: the submarine's walk,
//!   [`World::submarine_step`]).
//!
//! Each of the stop (when it moves), the turns and the facing turn commits a transformation set
//! with `SetOrientationYPR(yaw, 0, 0)` and leaves the orientation the swim keeps (`+0x188`), from
//! which the next swim step starts again (`Unit::kept_yaw`; `crate::swimming`).
//!
//! Their sinking as they die (slot 12, 00551af6) is `crate::sinking`.
//!
//! - **The contacts** (00551fdc) do not walk the contact list: the tiles round the unit, its
//!   class's inner sphere (`class+0x474`) doubled from 1 up, halved, at least half a tile, are
//!   scanned as `FindContacts_005e8f0e` scans them, and each submarine or sea animal there with
//!   collisions on and hit points is met by the pair push (slot 15, 00549179) or, when both
//!   classes' spheres are at least 1, the head-on rule (slot 16, 00548a3c, `crate::head_on`),
//!   whose true answer ends the scan.
//! - **The push** (005517f3) is the helicopter's arithmetic (`crate::hover`, read from the
//!   disassembly: the scaled `x` kept on the stack, `y` stored) on a cap of the top speed or
//!   `0.005 / dt` stored, whichever is more; the point must be a tile the unit may stand on, a
//!   diagonal step with an open side (`IsTilePassableForUnit_0062c7c8`). A move keeps the height,
//!   zeroes the rates of a unit of radius 1 or more turning to a facing, adds the tick to the
//!   blocked time, then steps the height (`StepSubmergedHeight_0062a4b8`): 0.005 down while the
//!   ground under the unit's turned line lies below it, to no deeper than its class's flight
//!   height below the surface (`class+0x418`), else 0.005 up to no higher than −0.4. The ground
//!   (`FUN_0062a199`) starts from the mesh's height at the point; then for each tile of the
//!   line (`ListUnitFootprintTiles_0063305a` with 1: the class's sphere plus 1, both ends and
//!   the corners) the higher of it and the tile's two left corners, or 0 for a tile off the
//!   mesh, and last the last tile's two right corners the same way.

use crate::behavior::physics::Physics;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The sphere from which two submerged units take the head-on rule (`DAT_0082d0e4`).
const LARGE: f32 = 1.0;
/// The submarines' unit class, built on the submerged naval model (`DAT_00919be4`).
pub(crate) const SUBMARINE: i32 = 10;

/// The height step of a push (`DAT_00833af0`, and `DAT_00833af4` its negation), the highest
/// it rises to (`DAT_00833aec`), and what the turned line adds to the sphere (`DAT_00833af8`).
const HEIGHT_STEP: f32 = f32::from_bits(0x3ba3_d70a);
const HEIGHT_CEILING: f32 = f32::from_bits(0xbecc_cccd);
const LINE_WIDENING: f32 = 1.0;
/// Within this a waypoint is reached (`DAT_00825508`).
const NEAR: f32 = 0.05;

const _: () = assert!(LARGE > 0.0, "a sphere");
const _: () = assert!(HEIGHT_STEP > 0.0049 && HEIGHT_STEP < 0.0051, "0.005");
const _: () = assert!(HEIGHT_CEILING < 0.0, "below the surface");

/// Whether units of `unit_class` stop, turn, collide and are pushed by the submerged naval
/// model's code: the submarines and the sea animals.
pub(crate) fn submerged(unit_class: i32) -> bool {
    unit_class == SUBMARINE || crate::swimming::swims(unit_class)
}

impl World<'_> {
    /// A submarine's or sea animal's physics action other than its walk or swim (the module's
    /// description): true when it was handled here.
    pub(crate) fn sea_physics(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let unit_class = self.class_of(&unit).unit_class;
        if !submerged(unit_class) {
            return false;
        }
        // Only a sea animal keeps an orientation apart from its transformation.
        let kept = crate::swimming::swims(unit_class).then(|| unit.kept_yaw.unwrap_or(unit.yaw));
        match unit.physics {
            Physics::Walk | Physics::Crash | Physics::Hold => return false,
            Physics::Turn => {
                self.turn_in_place(index);
                self.level(index, kept);
            }
            // Slot 13: at rest the empty bob, else the stop.
            Physics::Stand if unit.speed == 0.0 && unit.yaw_rate == 0.0 => {}
            Physics::Stand | Physics::Stop => self.sea_stop(index, kept),
            // Nothing under a goal other than a location.
            Physics::TurnToFacing
                if crate::behavior::unit_facing::location_facing(&unit).is_none() => {}
            Physics::TurnToFacing if unit.speed != 0.0 => self.sea_stop(index, kept),
            Physics::TurnToFacing => {
                self.turn_to_goal_facing(index);
                self.level(index, kept);
            }
        }
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same unit");
        assert!(unit.alive, "the living stop and turn");
        true
    }

    /// The stop (00551cee): the ship's coast without its bob, the pitch rate cleared, and the
    /// transformation levelled when it moved.
    fn sea_stop(&mut self, index: u32, kept: Option<f32>) {
        self.unit_mut(index).attitude.pitch_rate = 0.0;
        self.coast(index);
        let after = self.units()[crate::map::index(index)];
        // `coast` leaves both 0 exactly when it commits nothing.
        if after.speed != 0.0 || after.yaw_rate != 0.0 {
            self.unit_mut(index).kept_yaw = kept;
        }
        assert_eq!(after.attitude.pitch_rate, 0.0, "rates of (yaw, 0, 0)");
        assert!(after.speed >= 0.0, "stopping never reverses");
    }

    /// A committed turn: the rates (yaw rate, 0, 0) and the transformation levelled, the kept
    /// yaw `kept` left for the next swim step.
    fn level(&mut self, index: u32, kept: Option<f32>) {
        assert!(kept.is_none_or(f32::is_finite), "a kept yaw");
        let unit = self.unit_mut(index);
        unit.attitude.pitch_rate = 0.0;
        unit.kept_yaw = kept;
        assert!(unit.yaw.is_finite(), "a turned yaw");
    }

    /// A submarine's or sea animal's contacts (`EEPMSubmergedNaval::ResolveContacts` 00551fdc;
    /// the module's description).
    pub(crate) fn submerged_contacts(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        assert!(submerged(class.unit_class), "submarines and sea animals only");
        let reach = crate::collision::reach(class.inner_collision_sphere);
        let own = self.hot[crate::map::index(index)];
        let visited = self.scan_round(index, (reach, 2), Self::submerged_pair);
        assert!(visited <= self.unit_count, "each neighbour once");
        assert_eq!(self.hot[crate::map::index(index)].tile, own.tile, "contacts move nobody");
    }

    /// One neighbour of a submerged scan (00552100 to 00552176): skipped without collisions
    /// or hit points; the head-on rule when both classes' spheres are at least 1, else the pair
    /// push, which always answers no. True ends the scan.
    fn submerged_pair(&mut self, index: u32, other: u32) -> bool {
        let neighbour = self.units[crate::map::index(other)];
        assert_ne!(index, other, "a neighbour is another slot");
        if !self.collides(&neighbour) || neighbour.hit_points == 0 {
            return false;
        }
        assert!(submerged(self.class_of(&neighbour).unit_class), "the layer under water");
        let own = self.class_of(&self.units[crate::map::index(index)]).inner_collision_sphere;
        let theirs = self.class_of(&neighbour).inner_collision_sphere;
        // A calf's radius is scaled below its class's (`SetSizeFactor` 005f0133); the head-on
        // rule asks for both radii at least 1 **[port: no submerged class has calves]**.
        let radii =
            (self.hot[crate::map::index(index)].radius, self.hot[crate::map::index(other)].radius);
        if own >= LARGE && theirs >= LARGE && radii.0 >= LARGE && radii.1 >= LARGE {
            return self.head_on(index, other);
        }
        self.overlap(index, other);
        false
    }
}

impl World<'_> {
    /// A submarine's or sea animal's push for the tick (`EEPMSubmergedNaval::ApplyPush`
    /// 005517f3; the module's description), the push cleared either way.
    pub(crate) fn apply_submerged_push(&mut self, index: u32, scale: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(submerged(self.class_of(&unit).unit_class), "submarines and sea animals only");
        let dt = self.time_step().seconds;
        let floor = (X87::load(crate::collision::CAP_FLOOR) / dt).store();
        let top = self.top_speed_of(&unit);
        let cap = if top > floor { top } else { floor };
        let step = crate::hover::hover_push_step(unit.push, scale, cap);
        self.unit_mut(index).push = (0.0, 0.0);
        let Some((vx, vy)) = step else { return };
        let x = (X87::load(dt) * vx + unit.x).store();
        let y = (X87::load(dt) * vy + unit.y).store();
        #[allow(clippy::cast_precision_loss, reason = "a side under 512")]
        let side = self.map().side() as f32;
        if !(x < side && y < side) || !self.may_push(&unit, (x, y)) {
            return;
        }
        let tick = self.time_step().milliseconds;
        self.relocate(index, x, y);
        let large = unit.collision_radius >= crate::hover::RATES_RESET_RADIUS;
        let moved = self.unit_mut(index);
        moved.z = unit.z;
        if moved.physics == Physics::TurnToFacing && large {
            (moved.yaw_rate, moved.attitude.pitch_rate) = (0.0, 0.0);
        }
        moved.add_blocked(tick);
        let moved = self.units()[crate::map::index(index)];
        let ground = self.submerged_ground(&moved, (x, y));
        let depth = -self.class_of(&moved).flight.height;
        let z = stepped_height(moved.z, ground, depth);
        self.unit_mut(index).z = z;
        assert!(moved.blocked_ms >= tick, "a push counts as blocked time");
        assert!(z.is_finite(), "a height");
    }

    /// The highest ground for a submerged unit's height step at `(x, y)` (`FUN_0062a199`; the
    /// module's description): the mesh's height there, then the corners along the unit's own
    /// turned line, from where its transformation stands.
    pub(crate) fn submerged_ground(&self, unit: &Unit, (x, y): (f32, f32)) -> f32 {
        let class = self.class_of(unit);
        assert!(class.tile_size < 2, "a one-tile class's line");
        let map = self.map();
        let side = map.side();
        let radius = (X87::load(class.inner_collision_sphere) + LINE_WIDENING).store();
        // The line is the unit's committed transformation's: a sea animal's pitch unless a
        // stop or turn levelled it, none for a submarine.
        let swims = crate::swimming::swims(class.unit_class);
        let pitch = if swims && unit.kept_yaw.is_none() { unit.attitude.pitch } else { 0.0 };
        let at = [unit.x, unit.y, unit.z];
        let (from, to) = crate::behavior::repath::turned_line(at, (unit.yaw, pitch), radius);
        let mut line = [(0i32, 0i32); crate::behavior::repath::LINE_TILES_MAX];
        let count = rts_engine::tile_line::tile_line(from, to, true, false, &mut line);
        let vertex = |x: u32, y: u32| map.vertex_height(x, y).unwrap_or(0.0);
        // The tile rows are the mesh's whole rows: a tile is on them when both parts are under
        // the side, read unsigned.
        #[allow(clippy::cast_sign_loss, reason = "the original's unsigned tests")]
        let corners = |(tx, ty): (i32, i32), right: u32, ground: f32| -> f32 {
            let (column, row) = ((tx as u32).wrapping_add(right), ty as u32);
            if row >= side || column >= side {
                return 0.0;
            }
            let low = vertex(column, row);
            let ground = if ground <= low { low } else { ground };
            let high = vertex(column, row + 1);
            if high < ground { ground } else { high }
        };
        let mut ground = map.height_at(x, y).unwrap_or(0.0);
        for &tile in &line[..crate::map::index(count)] {
            ground = corners(tile, 0, ground);
        }
        assert!(count >= 1, "a line has its ends");
        ground = corners(line[crate::map::index(count) - 1], 1, ground);
        assert!(ground.is_finite(), "a height");
        ground
    }
}

impl World<'_> {
    /// One tick of a submarine's walk toward its next waypoint
    /// (`EEPMSubmergedNaval::UpdateMovement` 005513bf, physics action 0, read from the code):
    /// the ship's walk (`EEPMNaval::UpdateMovement` 0054eb00, `World::steer`) from a level
    /// transformation, through the submerged static collision, whose height step physics
    /// action 0 takes, without the hull's bob, and with the class's arrival test (006089fc,
    /// `crate::swimming`), which reads the tile the submarine stood on before the step.
    pub(crate) fn submarine_step(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(self.class_of(&unit).unit_class, SUBMARINE, "submarines only");
        assert!(unit.waypoints_left() > 0, "a waypoint to go to");
        let next = usize::from(unit.waypoint_next);
        let waypoint = unit.waypoints[next];
        let (tx, ty) = unit.waypoint_point(next);
        let root = crate::motion::waypoint_distance((unit.x, unit.y), (tx, ty));
        let distance = if root < NEAR { 0.0 } else { root.store() };
        let rates = self.rates_of(&unit);
        let instant = rates.acceleration <= 0.0 || rates.max_angular_velocity <= 0.0;
        let facing = Unit { yaw: self.held_heading(&unit), ..unit };
        let (dx, dy) = (tx - unit.x, ty - unit.y);
        let error = crate::motion::heading_error(facing.yaw, crate::scalar::atan2(-dx, dy));
        let (yaw, yaw_rate) =
            if instant { (facing.yaw + error, 0.0) } else { self.turn(&facing, error) };
        let last = unit.waypoints_left() == 1;
        let dt = self.time_step().seconds;
        let speed = if instant {
            rates.max_velocity.min(distance / dt)
        } else {
            self.throttle(index, (error, yaw_rate), distance, last)
        };
        let step = crate::physics::step_components(yaw, speed, dt);
        let to = (unit.x + step.0, unit.y + step.1);
        let stepped = self.naval_step_along(index, step, to, waypoint);
        let abandoned = matches!(stepped, crate::physics::Step::GivenUp(..));
        // A slide onto no tile leaves it where it stands (`World::relocate_on_grid`).
        #[allow(clippy::cast_precision_loss, reason = "a map side")]
        let side = self.map().side() as f32;
        let (x, y) = stepped.point();
        let on = x >= 0.0 && y >= 0.0 && x < side && y < side;
        let point = if on { (x, y) } else { (unit.x, unit.y) };
        // The line is read from the transformation not yet committed: the old one.
        let ground = self.submerged_ground(&unit, point);
        let z = stepped_height(unit.z, ground, -self.class_of(&unit).flight.height);
        // The arrival test (slot 34, 0055157f) follows the static collision (slot 21, 0055153e)
        // and reads the order code it left: 2 for a waypoint given up.
        let order_code = if abandoned { crate::units::ORDER_GIVEN_UP } else { unit.order_code };
        let tested = Unit { order_code, ..unit };
        let arrived = crate::swimming::swim_arrival(&tested, distance, (tx, ty, 0.0));
        self.relocate(index, point.0, point.1);
        let moved = self.unit_mut(index);
        (moved.yaw, moved.yaw_rate, moved.speed, moved.z) = (yaw, yaw_rate, speed, z);
        moved.attitude.pitch_rate = 0.0;
        moved.arrived = arrived;
        if abandoned {
            moved.order_code = crate::units::ORDER_GIVEN_UP;
        }
        // An unscripted unit stops on its last waypoint, as `World::steer` stops it.
        if arrived && last && moved.action == 0 {
            moved.speed = 0.0;
        }
        assert!(speed >= 0.0 && speed.is_finite(), "a speed");
        assert!(z.is_finite(), "a height");
    }
}

/// The height step after a push (`StepSubmergedHeight_0062a4b8`): from `z`, 0.005 down to no
/// lower than `depth` while `ground` lies below it, else 0.005 up to no higher than −0.4; each
/// sum stored.
fn stepped_height(z: f32, ground: f32, depth: f32) -> f32 {
    let stepped = if ground < z {
        let lower = (X87::load(z) + -HEIGHT_STEP).store();
        if lower < depth { depth } else { lower }
    } else {
        let higher = (X87::load(z) + HEIGHT_STEP).store();
        if HEIGHT_CEILING <= higher { HEIGHT_CEILING } else { higher }
    };
    assert!(stepped.is_finite(), "a height");
    assert!(stepped <= HEIGHT_CEILING || ground < z, "a rise stops at the ceiling");
    stepped
}

#[cfg(test)]
mod tests {
    //! A shark laid on the fixture's water and stopped, turned and scanned, its yaw, rates and
    //! kept orientation compared with what 00551cee, 005515ac, 00551ec9 and 00551fdc leave.
    use super::*;
    use crate::world::tests::Fixture;

    /// A sea animal class (unit class 27) turning at 2 rad/s with 4 rad/s², and one shark of it
    /// at (8.5, 8.5) swimming at `speed` and turning at `rate`, pitched by 0.2; its index.
    fn shark(fixture: &mut Fixture, speed: f32, rate: f32) -> (World<'_>, u32) {
        let class = &mut fixture.classes[1];
        class.unit_class = crate::swimming::SEA_ANIMAL;
        (class.acceleration, class.maximum_velocity) = (1.0, 2.0);
        (class.angular_acceleration, class.maximum_angular_velocity) = (4.0, 2.0);
        let mut world = fixture.world(4);
        let id = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw_rate, unit.yaw) = (speed, rate, 0.3);
        (unit.attitude.pitch, unit.attitude.pitch_rate) = (0.2, 0.1);
        (world, index)
    }

    /// The stop drifts along the decayed yaw, clears the pitch rate and keeps the swim's yaw
    /// for the next step, which starts from it again; its pitch stays the swim's.
    #[test]
    fn a_stopping_shark_levels_its_transformation_and_keeps_its_swim() {
        let mut fixture = Fixture::sized(16);
        let (mut world, index) = shark(&mut fixture, 1.0, 1.0);
        world.unit_mut(index).physics = Physics::Stop;
        assert!(world.sea_physics(index), "a sea animal's stop");
        let after = world.units()[crate::map::index(index)];
        assert_eq!(after.kept_yaw, Some(0.3), "the swim's yaw kept");
        assert_eq!(after.attitude.pitch_rate, 0.0, "rates of (yaw, 0, 0)");
        assert_eq!(after.attitude.pitch, 0.2, "the kept pitch untouched");
        assert!(after.speed < 1.0 && after.yaw_rate < 1.0, "slowing");
        assert!(after.yaw != 0.3, "the transformation turned");
        assert!(after.y > 8.5, "drifted ahead");
    }

    /// Standing at rest is slot 13's empty bob: nothing changes, the pitch rate included; a stop
    /// at rest clears the pitch rate but commits nothing.
    #[test]
    fn a_shark_at_rest_stands_still() {
        let mut fixture = Fixture::sized(16);
        let (mut world, index) = shark(&mut fixture, 0.0, 0.0);
        let before = world.units()[crate::map::index(index)];
        world.unit_mut(index).physics = Physics::Stand;
        assert!(world.sea_physics(index));
        let stood = world.units()[crate::map::index(index)];
        assert_eq!(stood.attitude, before.attitude, "nothing");
        world.unit_mut(index).physics = Physics::Stop;
        assert!(world.sea_physics(index));
        let stopped = world.units()[crate::map::index(index)];
        assert_eq!(stopped.attitude.pitch_rate, 0.0, "slot 19 ran");
        assert_eq!(stopped.kept_yaw, None, "no commit");
        assert_eq!((stopped.x, stopped.y), (before.x, before.y), "no drift");
    }

    /// A shark's stopped transformation reads its yaw back with no pitch, and its next swim
    /// starts from the kept yaw and clears the levelling.
    #[test]
    fn the_next_swim_starts_from_the_kept_yaw() {
        let mut fixture = Fixture::sized(16);
        let (mut world, index) = shark(&mut fixture, 1.0, 1.0);
        world.unit_mut(index).physics = Physics::Stop;
        world.sea_physics(index);
        let stopped = world.units()[crate::map::index(index)];
        let level = crate::motion::pitched_heading(stopped.yaw, 0.0);
        assert_eq!(world.held_heading(&stopped), level, "read back level");
        world.swim_step(index);
        let swum = world.units()[crate::map::index(index)];
        assert_eq!(swum.kept_yaw, None, "the transformation shows the swim again");
        // From 0.3 the turn moves by at most rate·dt toward its target; from the stop's yaw it
        // would start elsewhere.
        assert!((swum.yaw - 0.3).abs() <= 2.0 * 0.05 + 1.0e-4, "from the kept yaw");
    }

    /// The contacts scan meets sea animals and submarines only, and two small sharks push each
    /// other by the pair push.
    #[test]
    fn submerged_contacts_push_sea_animals_apart() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].inner_collision_sphere = 0.4;
        fixture.classes[1].path_obstacle = true;
        let (mut world, index) = shark(&mut fixture, 0.0, 0.0);
        let id = world.spawn(1, 1, 8.7, 8.5, None).unwrap();
        let other = world.index_of(id).unwrap();
        world.submerged_contacts(index);
        let pushed = world.units()[crate::map::index(other)].push;
        assert!(pushed.0 > 0.0, "pushed away along x");
        assert_eq!(world.units()[crate::map::index(index)].push.1, 0.0, "no y offset");
        assert!(submerged(10) && submerged(27) && !submerged(4), "submarines and sea animals");
    }

    /// The height step: down by 0.005 above the ground, held at the class's depth; up by 0.005
    /// at or under it, held at −0.4.
    #[test]
    fn a_push_steps_the_height_toward_the_ground() {
        assert_eq!(stepped_height(-1.0, -3.0, -2.0), (X87::load(-1.0) + -HEIGHT_STEP).store());
        assert_eq!(stepped_height(-1.999, -3.0, -2.0), -2.0, "no deeper than the class's depth");
        assert_eq!(stepped_height(-1.0, -1.0, -2.0), (X87::load(-1.0) + HEIGHT_STEP).store());
        assert_eq!(stepped_height(-0.402, 0.0, -2.0), HEIGHT_CEILING, "no higher than -0.4");
    }

    /// A pushed shark moves by the push, counts the tick as blocked, and takes a height step:
    /// on the fixture's flat ground at 0 it rises to the ceiling.
    #[test]
    fn a_pushed_shark_moves_and_steps_its_height() {
        let mut fixture = Fixture::sized(16);
        let (mut world, index) = shark(&mut fixture, 0.0, 0.0);
        world.unit_mut(index).push = (0.5, 0.0);
        world.unit_mut(index).z = -0.2;
        world.apply_submerged_push(index, 1);
        let pushed = world.units()[crate::map::index(index)];
        assert!(pushed.x > 8.5 && pushed.y == 8.5, "moved along x");
        assert_eq!(pushed.push, (0.0, 0.0), "spent");
        assert_eq!(pushed.z, HEIGHT_CEILING, "held at -0.4 below the surface");
        assert!(pushed.blocked_ms > 0.0, "blocked for the tick");
    }

    /// A submarine (unit class 10) walking from rest straight ahead toward a waypoint three
    /// tiles up: the base controllers speed it up by `a·dt` along +y, its transformation stays
    /// level, its height takes the walk's step (up by 0.005, the flat ground at 0 not below it),
    /// and it is not yet there.
    #[test]
    fn a_submarine_walks_level_and_steps_its_height() {
        let mut fixture = Fixture::sized(16);
        let class = &mut fixture.classes[1];
        class.unit_class = SUBMARINE;
        (class.acceleration, class.maximum_velocity) = (1.0, 2.0);
        (class.angular_acceleration, class.maximum_angular_velocity) = (4.0, 2.0);
        class.flight.height = 2.0;
        let mut world = fixture.world(4);
        let id = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.yaw, unit.z, unit.speed, unit.yaw_rate) = (0.0, -1.0, 0.0, 0.0);
        unit.waypoints[0] = (8, 11);
        (unit.waypoint_count, unit.waypoint_next) = (1, 0);
        unit.waypoint_lengths = crate::motion::path_lengths(unit);
        world.submarine_step(index);
        let walked = world.units()[crate::map::index(index)];
        let dt = world.time_step().seconds;
        assert_eq!(walked.speed, dt, "a·dt from rest");
        assert_eq!(walked.x, 8.5, "straight ahead");
        assert!(walked.y > 8.5, "along +y");
        let risen = (X87::load(-1.0) + HEIGHT_STEP).store();
        assert_eq!(walked.z, risen, "under the ground's level: up by 0.005");
        assert!(!walked.arrived, "three tiles short");
        assert_eq!(walked.kept_yaw, None, "a submarine keeps no orientation apart");
    }
}
