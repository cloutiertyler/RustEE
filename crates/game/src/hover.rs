//! A helicopter's turn toward its target and its stop (`notes/movement.md` 6.3), the model's
//! slots 4 and 19, which its physics actions 1, 3 and 4 run (`RunPhysicsAction` 00549f82).
//! Its flight is `crate::flight`'s, its crash `crate::crash`'s.
//!
//! - **The turn** (`EEPMHelicopter::TurnTowardTarget` 0054c51d, physics action 1): the hover
//!   bob out, then the yaw by the turn controller toward the goal's point (taken at the cruise
//!   altitude), the pitch by the pitch controller toward level, the speed braked by the class's
//!   acceleration for the tick, the step along the pitched facing through the base collision
//!   (`ResolveStaticCollision` 00549ff3), the arrival test on the 3D distance to that point, and
//!   the bob back. The held yaw and pitch (`+0x188`, `+0x18c`) are the new ones.
//! - **The stop** (`EEPMHelicopter::UpdateStop` 0054d36e, physics actions 3 and 4: slot 13,
//!   `DispatchStationaryOrMoving_005488d1`, sends the helicopter model to slot 19 even at rest).
//!   At rest (speed and yaw rate 0) it levels: the yaw read back from its transformation, pitch
//!   and roll 0. Moving, the yaw rate decays (`DecayAngularVelocity_00548920`, from the yaw read
//!   back), the pitch rate steers toward level from the held pitch, the speed falls by the
//!   acceleration for the tick and is held to the top speed, and the helicopter coasts along the
//!   pitched facing. The stop stores the yaw and pitch rates but **not** the held yaw and pitch
//!   (read from the disassembly, 0054d4a4 to 0054d4be): only the transformation turns, so the
//!   next tick's pitch starts again from the pitch held before the stop **[sure]**.
//!
//! - **Collisions** (`EEPhysicsModel::ResolveCollisions` 00549e61 with the model's slots 14 and
//!   3). Helicopters have collisions on (their classes answer yes to slot 23,
//!   `EEComplexUnit::Initialize_005ed24b`), so they keep contact lists of each other
//!   (`FindContacts_005e8f0e` matches slot 23), which only open the collision step. Their
//!   `ResolveContacts` (0054d1dc) does not walk the list: it scans the tiles round the
//!   helicopter as `FindContacts` does (x outer, y inner, each tile's objects newest first) and
//!   gives the base pair push (slot 15, `virtual_15` 00549179, `crate::collision`) against each
//!   other helicopter there with collisions on and hit points; the pair push always answers no
//!   (`xor al, al` at 005498bd), so the scan never stops early. Their `ApplyPush` (0054c861)
//!   moves the helicopter by its push, scaled, floored at 0.02 and held to the larger of
//!   `0.005 / dt` and its own speed, onto a tile its class may enter, with no object test, and
//!   counts the tick as blocked.
//!
//! The port's yaw is the transformation's; the kept yaw a stop leaves behind is
//! `Unit::kept_yaw`, which only the turn to a facing starts from ([`kept_heading`]): the step
//! and the turn read the transformation's (005484d9), through the orientation the helicopter
//! shows (`crate::flight::shown_attitude`), which a stop leaves in `Unit::held_tilt`. What
//! changes the speed or the yaw rate outside a step leaves the transformation as the step
//! committed it, so it is held there too ([`World::hold_shown`]): the pair push that ends a
//! flight on its last waypoint (`SetSpeed(0)` in `virtual_15` 00549179), and `ApplyPush`, whose
//! `MoveToPoint_005f0252` writes the position alone.
//!
//! A trained helicopter's own orientation is 0, whatever way it comes out facing: `Reset` copies
//! the cleared rates over it (005ed17e), and `CreateUnit` (0061eb9d, the class's slot 13, which
//! `UpdateProduction_00624df8` calls at 006250bf) never writes it, where `CreateUnitAtTile`
//! (0061ed60) writes the π it turns a unit to (0061ef36). So the first turn to a facing of one
//! that has not flown starts from 0.
//!
//! - **The turn to a facing** (`EEPMHelicopter::TurnToFacing` 0054d5f5, physics action 5,
//!   which TurnToUnitFacing sets): nothing under a goal other than a location, the stop under
//!   a location goal while moving; at rest it turns the held yaw toward the goal's facing
//!   (`Turn_00548266` without the facing flag) and levels the pitch
//!   (`crate::behavior::unit_facing`). Under it a push on a helicopter whose
//!   inner sphere is at least 1 zeroes its rates (`ApplyPush` 0054ca15).

use crate::behavior::physics::Physics;
use crate::crash::{block_yaw, held_block};
use crate::flight::{distance, forward_offset, kept_heading, pitch_turn, shown_attitude};
use crate::flight_path::FlightPath;
use crate::motion::{NEAR, heading_error, land_arrival};
use crate::physics::Model;
use crate::scalar::{X87, atan2};
use crate::world::World;

impl World<'_> {
    /// One tick of a helicopter's physics action other than its flight and its crash: the turn
    /// (1), the stop (3 and 4) or the turn to a facing (5). True when the helicopter model ran
    /// it; false for any other model or action, which the caller runs.
    pub(crate) fn hover_physics(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        if crate::physics::model(self.class_of(&unit).unit_class) != Model::Helicopter {
            return false;
        }
        match unit.physics {
            Physics::Turn => self.hover_turn(index),
            Physics::Stand | Physics::Stop => self.hover_stop(index),
            Physics::TurnToFacing => self.hover_turn_to_facing(index),
            Physics::Walk | Physics::Crash | Physics::Hold => return false,
        }
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same unit");
        assert!(unit.alive, "the living turn and stop");
        true
    }

    /// `EEPMHelicopter::TurnToFacing` (0054d5f5, physics action 5): under a goal other than a
    /// location (its first test, the goal's cast to `EEUGLocation`) nothing; under a location
    /// goal, still moving (`+0x238` not 0), the stop (slot 19); at rest the held yaw turned
    /// toward the goal's facing (`+0x2c`) by `Turn_00548266`, the pitch levelled by its turn
    /// (slot 6) and the roll rate cleared, then the bob (slot 2). The yaw is read back through
    /// the kept orientation, set on the transformation first ([`kept_heading`]).
    fn hover_turn_to_facing(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert_eq!(unit.physics, Physics::TurnToFacing, "physics action 5");
        let Some(facing) = crate::behavior::unit_facing::location_facing(&unit) else { return };
        if unit.speed != 0.0 {
            self.hover_stop(index);
            return;
        }
        self.bob(index, false);
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let time = *self.time_step();
        let rates = self.rates_of(&unit);
        let instant = class.acceleration <= 0.0 || class.maximum_angular_velocity <= 0.0;
        let held = (unit.attitude.pitch, unit.attitude.pitch_rate);
        let (pitch, pitch_rate) =
            if instant { (0.0, 0.0) } else { pitch_turn(held, rates.turning(), 0.0, &time) };
        let heading = kept_heading(&unit);
        let (yaw, yaw_rate) = self.turn_from(&unit, heading, facing.yaw());
        let turned = self.unit_mut(index);
        (turned.yaw, turned.yaw_rate) = (yaw, yaw_rate);
        (turned.attitude.pitch, turned.attitude.pitch_rate) = (pitch, pitch_rate);
        (turned.kept_yaw, turned.held_tilt, turned.file_axes) = (None, None, None);
        self.bob(index, true);
        assert!(yaw.is_finite() && pitch.is_finite(), "a turn");
    }

    /// The yaw a helicopter's transformation holds, read back from its forward axis
    /// (`UMArcTan2(−m01, m11)`, as `UpdateYaw` 005484d9 and `DecayAngularVelocity_00548920` read
    /// it) through the orientation it showed at the end of its last tick.
    pub(crate) fn hover_heading(&self, index: u32) -> f32 {
        let unit = self.units()[crate::map::index(index)];
        let (pitch, roll) = shown_attitude(&unit, self.class_of(&unit));
        let heading = block_yaw(held_block(unit.yaw, pitch, roll));
        assert!(heading.is_finite(), "a heading");
        assert!(heading.abs() <= crate::scalar::PI + 1.0e-5, "within half a turn");
        heading
    }

    /// One tick of a helicopter turning toward its target (`EEPMHelicopter::TurnTowardTarget`
    /// 0054c51d); see the module's description. Its aim is the land turn's ([`World::turn_aim`]):
    /// an attack's target, a cast's point, a healee, else the goal's own point (slot 10).
    fn hover_turn(&mut self, index: u32) {
        self.bob(index, false);
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let time = *self.time_step();
        // A simple target is aimed at by its tile's centre, as a land unit aims (0054c62f).
        let (tx, ty) = self.turn_aim(&unit, Model::Land).unwrap_or((unit.x, unit.y));
        let target = (tx, ty, unit.attitude.altitude);
        // `GE3DPoint::DistanceTo` from the position, stored (0054c6c8); only the arrival reads it.
        let away = distance((unit.x, unit.y, unit.z), target).store();
        let (dx, dy) = (tx - unit.x, ty - unit.y);
        let rates = self.rates_of(&unit);
        let instant = class.acceleration <= 0.0 || class.maximum_angular_velocity <= 0.0;
        // Slot 7 (`UpdateYaw` 005484d9) reads the yaw of the unit's transformation (00548545),
        // which a stop may have turned on, not the kept one's; toward π/2 when there is no way
        // to the point.
        let heading = self.hover_heading(index);
        let error = heading_error(heading, atan2(-dx, dy));
        let (yaw, yaw_rate) = if instant {
            (if dx != 0.0 || dy != 0.0 { heading + error } else { heading }, 0.0)
        } else {
            self.turn_at_yaw(&unit, heading, error)
        };
        let held = (unit.attitude.pitch, unit.attitude.pitch_rate);
        let (pitch, pitch_rate) =
            if instant { (0.0, 0.0) } else { pitch_turn(held, rates.turning(), 0.0, &time) };
        // The speed less `dt·a`, on the stack, stored; none below 0 (0054c764), no top.
        let speed = crate::facing::brake(unit.speed, rates.acceleration, time.seconds);
        let along = forward_offset((yaw, pitch), speed, time.seconds);
        let (x, y, z) = self.hover_clip((unit.x, unit.y, unit.z), along);
        // The arrival reads the tile it stood on: the step commits after it (0054c83c).
        let arrived = self.hover_arrival(index, away);
        self.relocate(index, x, y);
        let turned = self.unit_mut(index);
        (turned.yaw, turned.yaw_rate, turned.speed, turned.arrived) =
            (yaw, yaw_rate, speed, arrived);
        (turned.z, turned.attitude.pitch, turned.attitude.pitch_rate) = (z, pitch, pitch_rate);
        turned.kept_yaw = None;
        self.bob(index, true);
        assert!(speed <= unit.speed || unit.speed < 0.0, "turning never speeds up");
        assert!(z.is_finite() && pitch.is_finite(), "a height and a pitch");
    }

    /// The class's arrival test (`EEUnitClass::virtual_34` 006213d8) at `away` from the point a
    /// helicopter flies or turns toward: arrived when its order code says it was stopped, else the
    /// land rule on the next waypoint. With no waypoint `GetTopWaypoint_005ec69d` leaves the
    /// point at the map's origin, and only a goal that leads on lets it arrive (0062145b), as
    /// close as the land rule asks.
    pub(crate) fn hover_arrival(&self, index: u32, away: f32) -> bool {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let left = unit.waypoints_left();
        if unit.order_code == crate::units::ORDER_STOPPED {
            return true;
        }
        let leads = crate::motion::leads_on(&unit, true);
        if left == 0 && !leads {
            return false;
        }
        let (wx, wy) =
            if left == 0 { (0, 0) } else { unit.waypoints[usize::from(unit.waypoint_next)] };
        let on_tile = unit.tile() == (u32::from(wx), u32::from(wy));
        let radius = self.class_of(&unit).inner_collision_sphere;
        let strict = left == 1 && !leads;
        let arrived = land_arrival(away, on_tile, strict, radius);
        assert!(!arrived || away <= radius.max(NEAR), "near enough");
        arrived
    }

    /// One tick of a helicopter standing or stopping (`EEPMHelicopter::UpdateStop` 0054d36e);
    /// see the module's description.
    fn hover_stop(&mut self, index: u32) {
        self.bob(index, false);
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let time = *self.time_step();
        let heading = self.hover_heading(index);
        // The stop writes only the transformation: the kept yaw stays what it was.
        let kept = unit.kept_yaw.unwrap_or(unit.yaw);
        self.unit_mut(index).kept_yaw = Some(kept);
        if unit.speed == 0.0 && unit.yaw_rate == 0.0 {
            // At rest it levels on the yaw read back (0054d3b6 to 0054d411); its held angles and
            // pitch rate stay.
            let level = self.unit_mut(index);
            (level.yaw, level.held_tilt, level.file_axes) = (heading, None, None);
            self.bob(index, true);
            assert!(heading.is_finite(), "a heading");
            return;
        }
        // The getters' rates, a formation's while it keeps one (`crate::active_groups`).
        let rates = self.rates_of(&unit);
        let (accel, top) = rates.turning();
        let (yaw, yaw_rate) =
            crate::turrets::decayed_from(heading, unit.yaw_rate, accel, top, time.seconds);
        let instant = class.acceleration <= 0.0 || top <= 0.0;
        let held = (unit.attitude.pitch, unit.attitude.pitch_rate);
        let (pitch, pitch_rate) =
            if instant { (0.0, 0.0) } else { pitch_turn(held, rates.turning(), 0.0, &time) };
        // The speed less `dt·a`, none below 0, then held to the top speed (0054d50e to 0054d540).
        let braked = crate::facing::brake(unit.speed, rates.acceleration, time.seconds);
        let speed = braked.min(self.top_speed_of(&unit));
        let along = forward_offset((yaw, pitch), speed, time.seconds);
        let (x, y, z) = self.hover_clip((unit.x, unit.y, unit.z), along);
        self.relocate(index, x, y);
        let stopped = self.unit_mut(index);
        (stopped.yaw, stopped.yaw_rate, stopped.speed) = (yaw, yaw_rate, speed);
        (stopped.z, stopped.attitude.pitch_rate) = (z, pitch_rate);
        // It shows the pitch it turned to (0054d5b2, slots 22 and 23), which it does not keep.
        let mut showing = *stopped;
        showing.attitude.pitch = pitch;
        self.unit_mut(index).held_tilt = Some(shown_attitude(&showing, &class));
        self.bob(index, true);
        assert!(speed <= unit.speed, "stopping never speeds up");
        assert!(yaw_rate.abs() <= unit.yaw_rate.abs() || yaw_rate.abs() <= top, "the turn slows");
    }
}

/// A push component sum under this is none (`DAT_0082d084`).
const PUSH_FLOOR: f32 = f32::from_bits(0x3ca3_d70a);
/// The least distance a push may move a helicopter in a tick (`DAT_0082d088`).
const CAP_FLOOR: f32 = f32::from_bits(0x3ba3_d70a);
const _: () = assert!(CAP_FLOOR < PUSH_FLOOR && PUSH_FLOOR < 0.03, "0.005 and 0.02");

/// A helicopter's push for the tick (`EEPMHelicopter::ApplyPush` 0054c861, read from the
/// disassembly): `x·scale` kept on the stack and `y·scale` stored, each sign `+1` above 0 and
/// `−1` otherwise; none when their sizes sum under [`PUSH_FLOOR`] or are both 0; the larger held
/// to `cap` and the other in proportion (`cap / larger · smaller`, the `x` share kept on the
/// stack, the `y` share stored). Returns the signed speeds, `x` unrounded.
pub(crate) fn hover_push_step(push: (f32, f32), scale: u32, cap: f32) -> Option<(X87, f32)> {
    assert!(cap > 0.0 && cap.is_finite(), "a speed cap");
    let scale = X87::load_double(f64::from(scale)).store();
    let x = X87::load(push.0) * scale;
    let y = (X87::load(push.1) * scale).store();
    let signs = (if x > 0.0 { 1.0f32 } else { -1.0 }, if y > 0.0 { 1.0f32 } else { -1.0 });
    let (ax, ay) = (x.abs(), y.abs());
    if X87::load(ay) + ax < PUSH_FLOOR || (ax == 0.0 && ay == 0.0) {
        return None;
    }
    let (vx, vy) = if ax > cap || ay > cap {
        if ax <= X87::load(ay) {
            (X87::load(cap) / ay * ax, cap)
        } else {
            (X87::load(cap), (X87::load(cap) / ax * ay).store())
        }
    } else {
        (ax, ay)
    };
    assert!(vx.double() <= ax.double().max(f64::from(cap)) && vy <= ay.max(cap), "held");
    assert!(vx >= 0.0 && vy >= 0.0, "magnitudes");
    Some((vx * signs.0, signs.1 * vy))
}

/// The class's inner collision sphere (`class+0x474`) from which a push in physics action 5
/// zeroes the yaw, pitch and roll rates (`DAT_0082d08c`, 1.0; the land push's, `DAT_0082cbe4`
/// against the unit's `+0x244`, is 1.0 as well).
pub(crate) const RATES_RESET_RADIUS: f32 = 1.0;

/// MovePreparationComplete (`crate::behavior` condition 8000).
const MOVE_PREPARATION_COMPLETE: u16 = 8000;

/// The share of its range a helicopter stops short of its target at (`DAT_00825530`, 0.9).
const RANGE_SHARE: f32 = f32::from_bits(0x3f66_6666);

/// `PointTowardUnit_006335d6` (read from the disassembly): from `aim`, `range · 0.9` (on the
/// stack) along the offset toward `at` (each difference stored, normalized by
/// `GEVector::Normalize`); the x and y steps stored, the z step unrounded, each sum stored.
fn point_toward(at: (f32, f32, f32), aim: [f32; 3], range: f32) -> [f32; 3] {
    let offset = [
        (X87::load(at.0) - aim[0]).store(),
        (X87::load(at.1) - aim[1]).store(),
        (X87::load(at.2) - aim[2]).store(),
    ];
    let unit = crate::turrets::normalized3(offset);
    let share = X87::load(range) * RANGE_SHARE;
    let (dx, dy, dz) =
        ((share * unit[0]).store(), (X87::load(unit[1]) * share).store(), share * unit[2]);
    let point = [
        (X87::load(aim[0]) + dx).store(),
        (X87::load(aim[1]) + dy).store(),
        (X87::load(aim[2]) + dz).store(),
    ];
    assert!(point.iter().all(|v| v.is_finite()), "a point");
    assert!(range < 0.0 || dx.abs() <= range, "within its range");
    point
}

impl World<'_> {
    /// PrepareToMove's entry for a helicopter, a helicopter transport or a helicopter priest
    /// (`EEUCHelicopter::EnterAction` 0060462a, the transport's 0060510f and
    /// `EEUCHelicopterPriest::EnterAction` 00604bbe, case 8000), which replaces the base's
    /// (`EEUnitClass::PrepareToMove` 006222a8): no attempt limit or count, no contact recorded,
    /// no path search. Its physics action becomes 6, which moves nothing (`RunPhysicsAction` 00549f82
    /// runs only the collision step for it); it stops (`StopMoving` 005e9770); it takes the
    /// destination of its goal ([`World::hover_destination`]) and lays the straight flight there
    /// (`PlanStraightFlight_00621277`, as an airplane's); and it starts its flying
    /// animation (13). True when the unit is on the helicopter model and this ran.
    pub(crate) fn hover_prepare(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        if crate::physics::model(self.class_of(&unit).unit_class) != Model::Helicopter {
            return false;
        }
        let destination = self.hover_destination(index);
        self.stop(index);
        self.unit_mut(index).physics = Physics::Hold;
        if let Some(to) = destination {
            // The flight's points to the exact destination, each at the flight height
            // (`PlanStraightFlight_00621277`, `crate::flight_path`); a flight too short to
            // interpolate is its end alone at the end's own height.
            let mut path = FlightPath::EMPTY;
            path.straight(self, &unit, ([unit.x, unit.y, unit.z], to), false);
            self.lay_flight(index, &path);
        }
        self.start_animation(index, crate::animation::WALK, false);
        let after = self.units()[crate::map::index(index)];
        assert!(destination.is_some() || after.waypoints_left() == 0, "no flight without a place");
        assert_eq!(after.physics, Physics::Hold, "physics action 6");
        true
    }

    /// After a helicopter's Idle entry and whatever it activated (`EEUCHelicopter::EnterAction`
    /// 0060462a, the transport's 0060510f and the priest's 00604bbe, case 5000: the base entry
    /// 0061ad41, then `StartAnimation(13, −1, 0)`): its flying animation, over whatever the
    /// entries started.
    pub(crate) fn hover_idle_after(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let helicopter =
            crate::physics::model(self.class_of(&unit).unit_class) == Model::Helicopter;
        if !helicopter || !unit.alive {
            return;
        }
        self.start_animation(index, crate::animation::WALK, false);
        assert_eq!(self.units()[crate::map::index(index)].animation, crate::animation::WALK);
        assert!(self.units()[crate::map::index(index)].alive, "a living flier");
    }

    /// A helicopter's Stop (the three entries' case 10006): physics action 4, which
    /// [`World::set_physics`] sets, and the flying animation (13); nothing else, not even the
    /// waypoints' stop. True when the unit is a helicopter entering Stop.
    pub(crate) fn hover_stop_entry(&mut self, index: u32, entered: u16) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let helicopter =
            crate::physics::model(self.class_of(&unit).unit_class) == Model::Helicopter;
        if entered != crate::behavior::action::STOP || !helicopter {
            return false;
        }
        self.start_animation(index, crate::animation::WALK, false);
        assert_eq!(self.units()[crate::map::index(index)].animation, crate::animation::WALK);
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "entered in place");
        true
    }

    /// Where a helicopter's PrepareToMove flies (`00604bbe` from 00604c7e, read from the
    /// disassembly), by its goal's kind:
    ///
    /// - an attack (2) on a target on the map, living or dead: the point at 0.9 of its range from
    ///   the target's aim point toward the helicopter (`GetAimPoint_00633413`,
    ///   `PointTowardUnit_006335d6`);
    /// - a cast (11): its destination (slot 2), then `CalamityCastPoint_0063366b`'s point
    ///   ([`World::cast_flight_point`]);
    /// - a heal (15): its point (slot 10, `00612c20`: the healee's position);
    /// - any other: its destination (slot 2), a location goal's exact point
    ///   ([`World::destination_point`]).
    fn hover_destination(&mut self, index: u32) -> Option<[f32; 3]> {
        let unit = self.units()[crate::map::index(index)];
        match unit.goal.target {
            crate::behavior::Target::Unit { .. } => {
                if let Some(target) = self.target_body(&unit) {
                    let aim = self.struck_point(&target);
                    let range = self.class_of(&unit).range;
                    return Some(point_toward((unit.x, unit.y, unit.z), aim, range));
                }
            }
            crate::behavior::Target::Cast { .. } => {
                // Slot 2 is asked first, which claims its point (`crate::group_claims`).
                let _ = self.goal_destination(index);
                if let Some(point) = self.cast_flight_point(&unit) {
                    return Some(point);
                }
            }
            crate::behavior::Target::Heal { id, .. } => {
                if let Some(healee) = self.unit(id).filter(|healee| healee.alive) {
                    return Some([healee.x, healee.y, healee.z]);
                }
            }
            _ => {}
        }
        let tile = self.goal_destination(index)?;
        assert!(tile.0 < self.map().side() && tile.1 < self.map().side(), "on the map");
        let unit = self.units()[crate::map::index(index)];
        let ((x, y), height) = self.destination_point(&unit, tile);
        // An exploration's height is the flight height (the entries' type 10).
        let height = match unit.goal.target {
            crate::behavior::Target::Explore { .. } => self.class_of(&unit).flight.height,
            _ => height.unwrap_or(0.0),
        };
        assert!(x.is_finite() && y.is_finite() && height.is_finite(), "a point");
        Some([x, y, height])
    }

    /// `CalamityCastPoint_0063366b` (read from the disassembly): the cast's aim (its target
    /// unit's position, else its tile's centre at the ground's height, `FUN_0051200b`), moved
    /// toward the caster by 0.9 of the power's range as its class holds it (`+0x1c`, the
    /// rounded range, loaded through `fild`), along the normalized offset: the same arithmetic
    /// as `PointTowardUnit_006335d6`. `None` when the goal names no power the port has, or a
    /// target unit that is gone, for which the goal's destination stands.
    fn cast_flight_point(&self, unit: &crate::units::Unit) -> Option<[f32; 3]> {
        let crate::behavior::Target::Cast { target, x, y, power } = unit.goal.target else {
            return None;
        };
        let class = self.calamity_class(power)?;
        let aim = if target == crate::behavior::casts::NO_TARGET {
            let centre = (f32::from(x) + 0.5, f32::from(y) + 0.5);
            let ground = self.map().height_at(centre.0, centre.1)?;
            [centre.0, centre.1, ground]
        } else {
            let aimed = self.unit(target).filter(|t| t.alive && !t.held)?;
            [aimed.x, aimed.y, aimed.z]
        };
        let rounded = crate::scalar::round_ties_even(class.range.clamp(0.0, 100_000.0));
        #[allow(clippy::cast_precision_loss, reason = "a range of at most 100,000 tiles")]
        let range = rounded as f32;
        let point = point_toward((unit.x, unit.y, unit.z), aim, range);
        assert!(range >= 0.0, "a range");
        assert!(point[0].is_finite() && point[1].is_finite(), "a point");
        Some(point)
    }

    /// The conditions a helicopter's class answers before the base switch (`FUN_00604852`,
    /// slot 39 of `EEUCHelicopter` and `EEUCHelicopterTransport`, and
    /// `EEUCHelicopterPriest::EvaluateCondition` 00604e10): MovePreparationComplete holds
    /// with a waypoint left (`+0x8c > 0`), without the base's "path received" (`+0x33e`,
    /// 0061bd08), which the port's paths, installed whole when they arrive, imply anyway. Their
    /// DyingAnimationFinished is the crash's end (`crate::crash`). `None` for any other
    /// condition or unit.
    pub(crate) fn hover_condition(&self, unit: &crate::units::Unit, id: u16) -> Option<bool> {
        let model = crate::physics::model(self.class_of(unit).unit_class);
        if model != Model::Helicopter || id != MOVE_PREPARATION_COMPLETE {
            return None;
        }
        let holds = unit.waypoints_left() > 0;
        assert!(unit.alive, "a living helicopter's script");
        assert!(holds || unit.waypoint_next >= unit.waypoint_count, "none left");
        Some(holds)
    }

    /// A helicopter's contacts (`EEPMHelicopter::ResolveContacts` 0054d1dc): the other
    /// helicopters listed on the tiles round it, met as the module's description says, each
    /// given the pair push.
    pub(crate) fn hover_contacts(&mut self, index: u32) {
        let own = self.hot[crate::map::index(index)];
        assert!(own.radius > 0.0 && (own.layer & 4) != 0, "a colliding helicopter");
        assert!(self.units()[crate::map::index(index)].alive, "a crash skips the collision step");
        let met = self.scan_round(index, (own.reach, 4), Self::hover_pair);
        assert!(met <= self.unit_count, "each neighbour once");
        assert_eq!(self.hot[crate::map::index(index)], own, "contacts move nobody");
    }

    /// The colliding units of the layer bits `layer` listed on the tiles round unit `index`
    /// within `reach` of it, scanned as `FindContacts_005e8f0e` scans (x outer, y inner, the
    /// tiles floored from the position less and plus the reach, each tile's objects newest
    /// first), each given to `visit`, which answers whether the scan ends there. Returns how many
    /// were visited.
    pub(crate) fn scan_round(
        &mut self,
        index: u32,
        (reach, layer): (f32, u8),
        visit: fn(&mut Self, u32, u32) -> bool,
    ) -> u32 {
        let own = self.hot[crate::map::index(index)];
        assert!(reach >= 0.5 && layer != 0, "a reach and a layer");
        #[allow(clippy::cast_possible_wrap, reason = "the original's unsigned tiles read signed")]
        let floor = |v: f32| -> i64 { i64::from(crate::flight::floor_tile(v) as i32) };
        let (x0, x1) = (floor(own.x - reach), floor(own.x + reach));
        let (y0, y1) = (floor(own.y - reach), floor(own.y + reach));
        // A unit's place in the scan: its tile's, then the newest listed first.
        let key = move |at: u32, theirs: &crate::lookup::Hot, listed: u32| -> Option<(i64, u32)> {
            let (tx, ty) = (i64::from(theirs.tile % 512), i64::from(theirs.tile / 512));
            let inside = (x0..=x1).contains(&tx) && (y0..=y1).contains(&ty);
            // A unit made in this tick is on no tile's list until its end
            // (`World::place_queued_units`).
            let wanted =
                at != index && listed != 0 && theirs.radius > 0.0 && (theirs.layer & layer) != 0;
            (wanted && inside && theirs.tile != crate::contacts::END)
                .then(|| ((tx - x0) * (y1 - y0 + 1) + (ty - y0), u32::MAX - listed))
        };
        #[allow(clippy::cast_precision_loss, reason = "tiles under 512")]
        let rectangle = ((x0 as f32, y0 as f32), ((x1 + 1) as f32, (y1 + 1) as f32));
        let mut found = [0u32; crate::lookup::NEAR_MAX];
        let units = &*self.units;
        let listed = |at: u32| units[crate::map::index(at)].listed;
        let near =
            self.near((rectangle, rectangle), &mut found, |at, h| key(at, h, listed(at)).is_some());
        let mut visited = 0u32;
        if let Some(count) = near {
            let hot = &*self.hot;
            found[..count]
                .sort_unstable_by_key(|at| key(*at, &hot[crate::map::index(*at)], listed(*at)));
            for other in found.into_iter().take(count) {
                visited += 1;
                if visit(self, index, other) {
                    break;
                }
            }
        } else {
            // The grid's query overflowed: the whole table, a key at a time, in the same order.
            let mut last: Option<(i64, u32)> = None;
            for _ in 0..self.unit_count {
                let mut best: Option<((i64, u32), u32)> = None;
                for at in 0..self.unit_count {
                    let listed = self.units[crate::map::index(at)].listed;
                    let Some(k) = key(at, &self.hot[crate::map::index(at)], listed) else {
                        continue;
                    };
                    if last.is_some_and(|l| k <= l) || best.is_some_and(|(b, _)| k >= b) {
                        continue;
                    }
                    best = Some((k, at));
                }
                let Some((k, at)) = best else { break };
                last = Some(k);
                visited += 1;
                if visit(self, index, at) {
                    break;
                }
            }
        }
        assert!(visited <= self.unit_count, "each neighbour once");
        assert!(x0 <= x1 && y0 <= y1, "a square of tiles");
        visited
    }

    /// One neighbour of a helicopter's scan: the pair push when it has collisions on and hit
    /// points (0054d2ef to 0054d32f). The pair push always answers no (`xor al, al` at
    /// 005498bd), so the scan never ends early.
    fn hover_pair(&mut self, index: u32, other: u32) -> bool {
        assert!(crate::map::index(other) < self.units.len(), "a unit slot");
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        assert_ne!(index, other, "a neighbour is another slot");
        let neighbour = self.units[crate::map::index(other)];
        if !self.collides(&neighbour) || neighbour.hit_points == 0 {
            return false;
        }
        self.overlap(index, other);
        assert!(neighbour.id != self.units[crate::map::index(index)].id, "another unit");
        false
    }

    /// Keeps the pitch and roll unit `index` shows, a helicopter's, before its speed or its yaw
    /// rate changes without a step: its transformation (`+0x130`) is written only by the commits
    /// of its physics actions, from the speed and the rate they end with (0054c3e4 to 0054c448).
    pub(crate) fn hold_shown(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        if crate::physics::model(class.unit_class) != Model::Helicopter || !unit.alive {
            return;
        }
        let shown = shown_attitude(&unit, &class);
        self.unit_mut(index).held_tilt = Some(shown);
        assert!(shown.0.is_finite() && shown.1.is_finite(), "an attitude");
        assert!(unit.held_tilt.is_none_or(|held| held == shown), "what it held stays");
    }

    /// Moves a helicopter by its push for the tick (`EEPMHelicopter::ApplyPush` 0054c861; see
    /// the module's description) and clears the push. The cap is `0.005 / dt` unrounded, or the
    /// helicopter's speed when that is more, stored; the step is `dt · sign · speed` plus the
    /// position, each axis stored once; the transformation keeps its turn. The tile test is `IsTilePassableForUnit_0062c7c8`'s
    /// for a class answering yes to slot 23: on the map, off its edge lines, a tile class the
    /// class may enter. A move keeps the height and adds the tick to the blocked time.
    pub(crate) fn hover_push(&mut self, index: u32, scale: u32) {
        let unit = self.units()[crate::map::index(index)];
        let dt = self.time_step().seconds;
        let floor = X87::load(CAP_FLOOR) / dt;
        let cap = if X87::load(unit.speed) > floor { unit.speed } else { floor.store() };
        let step = hover_push_step(unit.push, scale, cap);
        self.unit_mut(index).push = (0.0, 0.0);
        let Some((vx, vy)) = step else { return };
        let x = (X87::load(dt) * vx + unit.x).store();
        let y = (X87::load(dt) * vy + unit.y).store();
        let tile = (crate::flight::floor_tile(x), crate::flight::floor_tile(y));
        let passes = self.class_of(&unit).passes;
        if !self.map().passable(tile.0, tile.1, &passes) {
            return;
        }
        self.hold_shown(index);
        let held = self.units()[crate::map::index(index)];
        self.relocate(index, x, y);
        let pushed = self.unit_mut(index);
        (pushed.held_tilt, pushed.file_axes) = (held.held_tilt, held.file_axes);
        let tick = self.time_step().milliseconds;
        let large = self.class_of(&unit).inner_collision_sphere >= RATES_RESET_RADIUS;
        let moved = self.unit_mut(index);
        moved.z = unit.z;
        // Turning to a facing, a large helicopter's rates are zeroed (0054ca15).
        if moved.physics == Physics::TurnToFacing && large {
            (moved.yaw_rate, moved.attitude.pitch_rate) = (0.0, 0.0);
        }
        moved.add_blocked(tick);
        assert!(moved.blocked_ms > 0.0, "a push counts as blocked time");
        assert_eq!(moved.push, (0.0, 0.0), "the push is spent");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Physics;
    use crate::behavior::Target;
    use crate::flight_path::FlightPath;
    use crate::world::World;
    use std::vec;

    /// A world with a helicopter class (unit class 7) flying at height 3, and one helicopter of
    /// it at (8.5, 8.5), its index returned.
    fn hovering() -> (crate::world::tests::Fixture, u16) {
        hovering_on(crate::world::tests::Fixture::new())
    }

    /// [`hovering`]'s class added to `fixture`.
    fn hovering_on(
        mut fixture: crate::world::tests::Fixture,
    ) -> (crate::world::tests::Fixture, u16) {
        let helicopter = crate::classes::Class {
            unit_class: 7,
            maximum_velocity: 1.5,
            acceleration: 1.0,
            angular_acceleration: 2.0,
            maximum_angular_velocity: 1.5,
            flight: crate::flight::Build { height: 3.0, bob: 0.2, ..Default::default() },
            ..fixture.classes[1]
        };
        fixture.classes.push(helicopter);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture, class)
    }

    /// A new helicopter idles in its flying animation, so a Stop, which enters Idle again
    /// (`ResetToIdle_005f0c73`, `SetAction_005efcf0` with no test of the action it is in), draws
    /// an idle's two numbers, and every later Stop the same.
    #[test]
    fn a_stop_draws_for_an_idle_helicopter() {
        use crate::command::{Action, Command};
        let delaying = || {
            let (mut fixture, class) = hovering();
            let animations = &mut fixture.classes[usize::from(class)].animations;
            animations[usize::from(crate::animation::IDLE)].loop_delay_milliseconds = 1000;
            animations[usize::from(crate::animation::IDLE_ALTERNATE)].loop_delay_milliseconds =
                1000;
            (fixture, class)
        };
        let ((mut first, class), (mut second, _)) = (delaying(), delaying());
        // Scripted, so that a Stop resets it: a script of two actions.
        (
            first.classes[usize::from(class)].behavior_group,
            second.classes[usize::from(class)].behavior_group,
        ) = (1, 1);
        let (mut actions, mut transitions, mut conditions) =
            ([tai::Action::default(); 4], [tai::Transition::default(); 4], [0u16; 4]);
        let (mut none_a, mut none_t, mut none_c) =
            ([tai::Action::default(); 4], [tai::Transition::default(); 4], [0u16; 4]);
        let empty = tai::Storage {
            actions: &mut none_a,
            transitions: &mut none_t,
            conditions: &mut none_c,
        };
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let tables = [
            tai::load(b"", &mut |_| None, empty).unwrap(),
            tai::load(b"Idle { } PrepareToMove { AlwaysTrue true(Idle) }", &mut |_| None, storage)
                .unwrap(),
        ];
        let stances = [crate::behavior::Stance::default()];
        let (mut stopped, mut left) = (first.world(5), second.world(5));
        for world in [&mut stopped, &mut left] {
            world.set_behaviors(crate::behavior::Behaviors { tables: &tables, stances: &stances });
        }
        let made = |world: &mut World| {
            world.spawn_counted(1, class, (8.5, 8.5), None, (true, true)).unwrap()
        };
        let (flier, _) = (made(&mut stopped), made(&mut left));
        let animation = stopped.unit(flier).unwrap().animation;
        assert_eq!(animation, crate::animation::WALK, "flying from the start");
        for turn in 0..3 {
            let action = Action::Stop { unit: flier };
            stopped.submit(Command { tick: turn, player: 1, sequence: turn, action }).unwrap();
            stopped.step();
            left.step();
        }
        let unit = stopped.unit(flier).unwrap();
        assert_eq!(unit.animation, crate::animation::WALK, "still flying");
        let mut extra = crate::random::Random::with_state(left.random_state());
        for _ in 0..6 {
            extra.quotient();
        }
        assert_eq!(stopped.random_state(), extra.state(), "two draws a Stop");
    }

    /// A helicopter in a group keeping formation stops and levels by the group's rates, not its
    /// class's (`0054a4ca`, `0054a504` in `EEPMHelicopter::UpdateStop` 0054d36e): at half the
    /// acceleration it keeps more of its speed, and its pitch rate starts half as fast.
    #[test]
    fn a_stopping_helicopter_takes_its_formations_rates() {
        use crate::active_groups::{Group, Rates};
        let stopped = |kept: bool| {
            let (mut fixture, class) = hovering();
            let mut world = fixture.world(5);
            let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let rates = Rates {
                max_velocity: 1.5,
                acceleration: 0.5,
                max_angular_velocity: 1.5,
                angular_acceleration: 1.0,
            };
            world.moves.groups.slots[0] =
                Group { player: 1, keep: kept, count: 1, next_rank: 1, rates, ..Group::EMPTY };
            let unit = world.unit_mut(index);
            (unit.group, unit.speed, unit.physics, unit.action) = (1, 1.2, Physics::Stop, 1);
            unit.attitude.pitch = 0.5;
            assert!(world.hover_physics(index), "the helicopter model stops");
            let after = world.unit(id).unwrap();
            (after.speed, after.attitude.pitch_rate)
        };
        let dt = crate::units::TICK_SECONDS;
        assert_eq!(stopped(false).0, crate::facing::brake(1.2, 1.0, dt), "its class's");
        assert_eq!(stopped(true).0, crate::facing::brake(1.2, 0.5, dt), "the formation's");
        assert_eq!(stopped(true).1 * 2.0, stopped(false).1, "half the pitch rate");
        assert!(stopped(true).1 < 0.0, "toward level");
    }

    /// A helicopter still walking (physics action 0) with its last waypoint gone, as it is
    /// between GetNextMoveWaypoint and the action that stops it, brakes, turns toward π/2 and
    /// drifts on along its new facing (0054c2b5 to 0054c42a: the point it makes for is where it
    /// is), where a land unit stands still.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the x87's stores, as f64 to f32")]
    fn a_helicopter_without_a_waypoint_brakes_and_drifts() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = world.unit_mut(index);
        (unit.speed, unit.physics, unit.arrived) = (1.2, Physics::Walk, true);
        unit.action = crate::behavior::action::GET_NEXT_MOVE_WAYPOINT;
        let heading = f64::from(world.hover_heading(index));
        world.physics_action(index);
        let after = *world.unit(id).unwrap();
        let dt = f64::from(crate::units::TICK_SECONDS);
        // From rest the turn speeds up by the class's 2 a second a second for the tick.
        let rate = 2.0 * dt;
        assert_eq!(after.yaw_rate, rate as f32, "turning left, toward π/2");
        assert_eq!(after.yaw, (f64::from((rate * dt) as f32) + heading) as f32);
        let speed = (f64::from(1.2f32) - dt) as f32;
        assert_eq!(after.speed, speed, "braked by its acceleration");
        let step = (f64::from(speed) * dt) as f32;
        let side = -crate::scalar::sin(after.yaw);
        let ahead = crate::scalar::cos(after.yaw);
        assert_eq!(after.x, 8.5 + (f64::from(side) * f64::from(step)) as f32);
        assert_eq!(after.y, 8.5 + (f64::from(ahead) * f64::from(step)) as f32);
        assert!(!after.arrived, "no waypoint is reached");
    }

    /// A helicopter within 0.05 of its waypoint starts its step from it without being moved
    /// there first: over a tile edge from it and stepping back, it has not changed tile, so its
    /// blocked time runs on (0054c29c edits the step's own point; the commit is 0054c42a's).
    #[test]
    fn a_helicopter_near_its_waypoint_moves_once() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 7.99, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut path = FlightPath::EMPTY;
        path.add(&world, (8.02, 8.5), 3.0, true);
        world.lay_flight(index, &path);
        let unit = world.unit_mut(index);
        (unit.speed, unit.physics, unit.blocked_ms) = (1.5, Physics::Walk, 100.0);
        (unit.yaw, unit.action) = (crate::scalar::HALF_PI, crate::behavior::action::ADVANCE);
        (unit.z, unit.attitude.altitude, unit.attitude.bob_phase) = (3.0, 3.0, -LEAST_BOB);
        assert_eq!(unit.waypoint_point(0), (8.02, 8.5), "its exact point");
        world.physics_action(index);
        let after = *world.unit(id).unwrap();
        assert!(after.arrived, "within 0.05");
        assert!(after.x > 7.94 && after.x < 7.96, "from the waypoint, a step back: {}", after.x);
        assert_eq!((after.tile(), after.blocked_ms), ((7, 8), 100.0), "the tile it stood on");
    }

    /// The bob's phase at which it sinks least: `sin` is −1 there, so the height is its own.
    const LEAST_BOB: f32 = crate::scalar::HALF_PI;

    /// A helicopter stopping from speed coasts on along its facing, slowing by its acceleration
    /// each tick, its yaw rate decaying, its pitch rate steering toward level while its held
    /// pitch stays where it was (the stop stores no pitch); at rest it stays put and its bob
    /// still moves.
    #[test]
    fn a_stopping_helicopter_coasts_and_keeps_its_held_pitch() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        {
            let unit = world.unit_mut(index);
            (unit.speed, unit.yaw_rate, unit.physics, unit.action) = (1.2, 0.5, Physics::Stop, 1);
            unit.attitude.pitch = 0.1;
        }
        let start = *world.unit(id).unwrap();
        assert!(world.hover_physics(index), "the helicopter model stops");
        let after = *world.unit(id).unwrap();
        assert!(after.speed < start.speed && after.speed > 1.1, "slowed by a·dt");
        assert!(after.yaw_rate < start.yaw_rate && after.yaw_rate > 0.0, "the turn decays");
        assert!(after.y > start.y, "it coasts along its facing");
        assert_eq!(after.attitude.pitch, 0.1, "the held pitch stays");
        assert!(after.attitude.pitch_rate < 0.0, "the pitch rate steers toward level");
        assert_ne!(after.attitude.bob_phase, start.attitude.bob_phase, "the bob moves on");
        for _ in 0..200 {
            world.hover_physics(index);
        }
        let rested = *world.unit(id).unwrap();
        assert_eq!((rested.speed, rested.yaw_rate), (0.0, 0.0), "at rest");
        world.hover_physics(index);
        let still = *world.unit(id).unwrap();
        assert_eq!((still.x, still.y), (rested.x, rested.y), "at rest it stays put");
        assert_ne!(still.attitude.bob_phase, rested.attitude.bob_phase, "and bobs");
    }

    /// CompletedUnitFacing (00614f52) sets a helicopter's transformation to its goal's facing
    /// and leaves the orientation it keeps, from which the same tick's turn goes on (0054d699):
    /// the facing it snapped to is gone by the tick's end. The numbers are the original's, from
    /// the emulator's fleet game 3 (01000006, ticks 3883 and 3884, 75 ms each): the goal's
    /// facing 0x40068dee, the forward axis's x and the yaw rate before and after.
    #[test]
    fn a_completed_facing_does_not_outlast_the_ticks_turn() {
        let (mut fixture, class) = hovering();
        let kind = &mut fixture.classes[usize::from(class)];
        kind.angular_acceleration = core::f32::consts::FRAC_PI_6;
        let mut world = fixture.world(5);
        world.set_speed(1.5);
        assert!((world.time_step().seconds - 0.075).abs() < 1.0e-6, "the recorded tick");
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let facing = crate::behavior::Facing::new(f32::from_bits(0x4006_8dee), true);
        let place = Target::Location { x: 8, y: 8, point: crate::behavior::Point::Centre, facing };
        let unit = world.unit_mut(index);
        unit.goal.target = place;
        (unit.yaw, unit.yaw_rate) = (2.119_002, f32::from_bits(0xbe49_0fdc));
        (unit.physics, unit.speed) = (Physics::TurnToFacing, 0.0);
        assert!(world.completed_unit_facing(index), "within a degree");
        assert_eq!(world.unit(id).unwrap().yaw, facing.yaw(), "the transformation snapped");
        assert!(world.hover_physics(index));
        let turned = *world.unit(id).unwrap();
        assert_eq!(turned.yaw_rate.to_bits(), 0xbe20_d97d, "the original's rate");
        let shown = -crate::scalar::sin(turned.yaw);
        assert!((shown - f32::from_bits(0xbf5c_0810)).abs() < 1.0e-5, "its facing: {shown}");
        assert_eq!((turned.kept_yaw, turned.held_tilt), (None, None), "one orientation again");
    }

    /// A helicopter just trained comes out facing π and keeps the orientation 0 that `Reset` gave
    /// it (005ed17e), standing or not. Sent to a place no path leads to, it turns to the goal's
    /// facing, 0, from that one: it is there after one tick, at rest, as in NeoEE (edge battle 12
    /// of `cargo oracle`, 010000d1, tick 5304: the identity and a yaw rate of 0).
    #[test]
    fn a_trained_helicopter_turns_to_a_facing_from_zero() {
        let (mut fixture, hovers) = hovering();
        let class = 2u16;
        let made = fixture.classes[usize::from(hovers)];
        let kind = &mut fixture.classes[2];
        (kind.unit_class, kind.flight) = (made.unit_class, made.flight);
        (kind.maximum_velocity, kind.acceleration) = (made.maximum_velocity, made.acceleration);
        (kind.angular_acceleration, kind.maximum_angular_velocity) =
            (made.angular_acceleration, made.maximum_angular_velocity);
        let mut world = fixture.world(5);
        let hall = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
        assert!(world.place_beside(world.index_of(hall).unwrap(), class), "let out");
        let made = *world.units().last().unwrap();
        assert_eq!((made.class, made.yaw), (class, core::f32::consts::PI), "facing π");
        let index = world.index_of(made.id).unwrap();
        world.unit_mut(index).physics = Physics::Stand;
        assert!(world.hover_physics(index));
        let stood = *world.unit(made.id).unwrap();
        assert!(stood.yaw.abs() > 3.0, "standing, it faces as it came out: {}", stood.yaw);
        let goal = Target::location(8, 8);
        world.unit_mut(index).goal = crate::behavior::Goal { target: goal, ..Default::default() };
        world.unit_mut(index).physics = Physics::TurnToFacing;
        assert!(world.hover_physics(index));
        let turned = *world.unit(made.id).unwrap();
        assert_eq!((turned.yaw, turned.yaw_rate), (0.0, 0.0), "there at once");
        assert_eq!(turned.kept_yaw, None, "one orientation again");
    }

    /// A stop turns the helicopter but not the orientation it keeps: the next turn still starts
    /// from the yaw the stop left it showing (005484d9 reads the transformation), and then
    /// keeps its own.
    #[test]
    fn a_turn_goes_on_from_the_yaw_a_stop_left() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        {
            let unit = world.unit_mut(index);
            (unit.speed, unit.yaw_rate, unit.physics, unit.action) = (1.2, 0.5, Physics::Stop, 1);
        }
        let before = *world.unit(id).unwrap();
        assert!(world.hover_physics(index));
        let stopped = *world.unit(id).unwrap();
        assert!(stopped.yaw != before.yaw, "the stop turned it");
        assert_eq!(super::kept_heading(&stopped), super::kept_heading(&before), "kept");
        let shown = world.hover_heading(index);
        assert!((shown - stopped.yaw).abs() < 0.01, "the yaw it shows");
        // The kept yaw put a radian away: the turn starts by the one shown, not by it.
        let turning = world.unit_mut(index);
        (turning.physics, turning.yaw_rate) = (Physics::Turn, 0.0);
        turning.kept_yaw = Some(stopped.yaw - 1.0);
        assert!(world.hover_physics(index));
        let turned = *world.unit(id).unwrap();
        assert!((turned.yaw - stopped.yaw).abs() < 0.2, "on from there: {}", turned.yaw);
        assert_eq!(turned.kept_yaw, None, "the turn keeps what it shows");
    }

    /// A helicopter turning toward a ground target off its left turns that way, brakes, drifts
    /// on along its facing as it brakes, levels its pitch, and takes the new held pitch.
    #[test]
    fn a_turning_helicopter_turns_brakes_and_drifts() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        {
            let unit = world.unit_mut(index);
            (unit.speed, unit.physics, unit.action) = (1.0, Physics::Turn, 1);
            unit.goal = crate::behavior::Goal {
                target: Target::Ground { x: 2, y: 8, point: crate::behavior::Point::Centre },
                ..Default::default()
            };
            unit.attitude.pitch = 0.2;
        }
        let start = *world.unit(id).unwrap();
        assert!(world.hover_physics(index));
        let after = *world.unit(id).unwrap();
        assert!(after.yaw > start.yaw, "toward the west, a turn to the left: {}", after.yaw);
        assert!(after.speed < start.speed, "braked");
        assert!(after.y > start.y, "drifting on along its facing");
        assert!(after.attitude.pitch < 0.2, "levelling, and the pitch is held");
        assert!(!after.arrived, "no waypoint, not arrived");
    }

    /// Land units are not the helicopter model's: the caller runs their physics.
    #[test]
    fn land_units_are_left_to_the_caller() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).physics = Physics::Stop;
        assert!(!world.hover_physics(index), "not a helicopter");
    }

    /// Two helicopters with collisions on a tenth of a tile apart: the first's scan pushes the
    /// second away, east, and the second's own collision step then moves it by that push,
    /// counting the tick as blocked; a soldier beside them is in neither's layer and is left
    /// alone. The push step keeps `x` unrounded and is floored and capped.
    #[test]
    fn helicopters_push_each_other_apart() {
        let (mut fixture, class) = hovering();
        let flier = &mut fixture.classes[usize::from(class)];
        (flier.path_obstacle, flier.inner_collision_sphere) = (true, 0.5);
        let soldier = &mut fixture.classes[1];
        (soldier.path_obstacle, soldier.inner_collision_sphere) = (true, 0.5);
        let mut world = fixture.world(5);
        let first = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let second = world.spawn(1, class, 8.6, 8.5, None).unwrap();
        let bystander = world.spawn(1, 1, 8.5, 8.4, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        {
            let unit = world.unit_mut(a);
            (unit.speed, unit.action, unit.physics) = (0.5, 1, Physics::Stop);
        }
        world.collide(a, 1);
        let pushed = world.unit(second).unwrap().push;
        assert!(pushed.0 > 0.0, "pushed east, away from the first: {pushed:?}");
        assert_eq!(world.unit(bystander).unwrap().push, (0.0, 0.0), "another layer");
        world.collide(b, 1);
        let moved = *world.unit(second).unwrap();
        assert!(moved.x > 8.6, "moved by its push: {}", moved.x);
        assert!(moved.blocked_ms > 0.0, "a push counts as blocked");
        assert_eq!(moved.push, (0.0, 0.0), "spent");
        assert_eq!(super::hover_push_step((0.01, 0.005), 1, 1.0), None, "under the floor");
        let (x, y) = super::hover_push_step((-4.0, 2.0), 1, 1.0).unwrap();
        assert_eq!((x.store(), y), (-1.0, 0.5), "held to the cap, in proportion");
    }

    /// A helicopter stopped on its last waypoint by one beside it keeps the pitch and roll its
    /// step committed: `virtual_15` (00549179) only sets the speed to 0, and the push that
    /// follows writes the position alone (`MoveToPoint_005f0252`), where a step at speed 0
    /// would show it level. In helicopter battle 23, tick 932, NeoEE's 0x01000025 stands so at
    /// speed 0 pitched by 0.0029, and a helicopter attacking it flies to a point 0.9 of its
    /// range from its aim point, which turns with it.
    #[test]
    fn a_stopped_or_pushed_helicopter_keeps_the_attitude_of_its_step() {
        let (mut fixture, class) = hovering();
        let flier = &mut fixture.classes[usize::from(class)];
        (flier.path_obstacle, flier.inner_collision_sphere) = (true, 0.5);
        flier.flight.tilts_pitch = true;
        (flier.flight.tilts_roll, flier.flight.bank) = (true, 0.5);
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        world.spawn(1, class, 8.6, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut path = FlightPath::EMPTY;
        path.add(&world, (8.6, 8.5), 3.0, true);
        world.lay_flight(index, &path);
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw_rate, unit.action) = (0.75, 0.75, 1);
        (unit.attitude.pitch, unit.physics) = (0.1, Physics::TurnToFacing);
        let rows = |world: &World<'_>| {
            let unit = world.unit(id).unwrap();
            let rows = world.transformation(unit);
            [0, 1, 2, 4, 5, 6, 8, 9, 10].map(|at| rows[at].to_bits())
        };
        let flown = rows(&world);
        assert_ne!(f32::from_bits(flown[7]), 0.0, "pitched by half its top speed");
        assert_ne!(f32::from_bits(flown[6]), 0.0, "and rolled by its turn");
        world.collide(index, 1);
        assert_eq!(world.unit(id).unwrap().speed, 0.0, "stopped by its neighbour");
        assert_eq!(rows(&world), flown, "its transformation is the step's");
        world.unit_mut(index).push = (1.0, 0.0);
        world.hover_push(index, 1);
        let pushed = *world.unit(id).unwrap();
        assert!(pushed.x > 8.5, "pushed: {}", pushed.x);
        assert_eq!(rows(&world), flown, "the push writes the position alone");
        world.unit_mut(index).physics = Physics::Stop;
        world.unit_mut(index).yaw_rate = 0.0;
        assert!(world.hover_physics(index), "its own stop commits another");
        assert_eq!(f32::from_bits(rows(&world)[7]), 0.0, "level at rest");
    }

    /// A crashing helicopter that falls onto another tile is found in contact by a helicopter
    /// near it, which wakes that one's collision step: the push it still held moves it. Before
    /// it leaves its tile the wreck is in no list.
    #[test]
    fn a_crashing_helicopter_wakes_its_neighbour() {
        let (mut fixture, class) = hovering();
        let flier = &mut fixture.classes[usize::from(class)];
        (flier.path_obstacle, flier.inner_collision_sphere) = (true, 0.5);
        let mut world = fixture.world(5);
        let wreck = world.spawn(1, class, 8.9, 8.3, None).unwrap();
        let other = world.spawn(1, class, 9.5, 7.6, None).unwrap();
        let (a, b) = (world.index_of(wreck).unwrap(), world.index_of(other).unwrap());
        world.unit_mut(a).hit_points = 0;
        world.kill(a);
        assert!(world.unit(wreck).unwrap().crashing(), "it falls");
        {
            let unit = world.unit_mut(b);
            (unit.yaw_rate, unit.push) = (0.5, (1.0, -0.8));
        }
        assert_eq!(world.contacts_listed(b).count(), 0, "the dead leave the lists");
        world.collide(b, 1);
        assert_eq!(world.unit(other).unwrap().x, 9.5, "no contact, no step");
        world.relocate(a, 9.1, 8.3);
        assert!(world.contacts_listed(b).eq([a]), "the wreck came onto another tile");
        world.collide(b, 1);
        let moved = *world.unit(other).unwrap();
        assert!(moved.x > 9.5 && moved.y < 7.6, "the push it held: {} {}", moved.x, moved.y);
        assert!(moved.blocked_ms > 0.0 && moved.push == (0.0, 0.0), "spent, and counted");
        assert_eq!(world.unit(wreck).unwrap().push, (0.0, 0.0), "none for the wreck");
    }

    /// A helicopter's MovePreparationComplete holds while it has a waypoint left and not
    /// otherwise; the helicopter answers no other condition, and a soldier answers none.
    #[test]
    fn a_helicopter_is_prepared_with_a_waypoint() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let soldier = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let unit = *world.unit(id).unwrap();
        assert_eq!(world.hover_condition(&unit, super::MOVE_PREPARATION_COMPLETE), Some(false));
        let planned = world.unit_mut(index);
        (planned.waypoints[0], planned.waypoint_count, planned.waypoint_next) = ((9, 12), 1, 0);
        let unit = *world.unit(id).unwrap();
        assert_eq!(world.hover_condition(&unit, super::MOVE_PREPARATION_COMPLETE), Some(true));
        assert_eq!(world.hover_condition(&unit, 9006), None, "the base answers the rest");
        let soldier = *world.unit(soldier).unwrap();
        assert_eq!(world.hover_condition(&soldier, super::MOVE_PREPARATION_COMPLETE), None);
    }

    /// A helicopter's PrepareToMove against a unit 10 tiles east lays a straight flight, not a
    /// path, ending 0.9 of its range (3) short of the target's aim point on its own side, and
    /// holds (physics action 6); to a place it flies to the place's tile; a soldier is left to
    /// the base entry.
    #[test]
    fn a_helicopter_prepares_a_straight_flight() {
        let (mut fixture, class) = hovering_on(crate::world::tests::Fixture::sized(32));
        fixture.classes[usize::from(class)].range = 3.0;
        fixture.players = 3;
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 24.5, 32.5, None).unwrap();
        let target = world.spawn(2, 1, 34.5, 32.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = Target::Unit { id: target, tile: (34, 32) };
        world.unit_mut(index).goal = crate::behavior::Goal { target: goal, ..Default::default() };
        assert!(world.hover_prepare(index), "the helicopter's own entry");
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.physics, Physics::Hold, "physics action 6");
        let last = unit.waypoints[usize::from(unit.waypoint_count) - 1];
        // 2.7 short in three dimensions, from the target's aim point to the helicopter at 3 up.
        assert!((31..=32).contains(&last.0) && last.1 == 32, "short of the target: {last:?}");
        assert!(unit.waypoint_count > 1, "points along the straight line");
        let place = Target::location(28, 38);
        world.unit_mut(index).goal = crate::behavior::Goal { target: place, ..Default::default() };
        assert!(world.hover_prepare(index));
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.waypoints[usize::from(unit.waypoint_count) - 1], (28, 38), "the place");
        let soldier = world.index_of(target).unwrap();
        assert!(!world.hover_prepare(soldier), "the base entry's");
    }

    /// A helicopter's own entry takes PrepareToMove before the base's attempt limit (0060462a,
    /// case 8000, against 0061ad41's): with its goal tried more than the limit it flies on,
    /// where a soldier gives the goal up for Idle.
    #[test]
    fn a_helicopter_never_gives_a_goal_up_for_its_attempts() {
        let (mut fixture, class) = hovering_on(crate::world::tests::Fixture::sized(32));
        let mut world = fixture.world(5);
        let prepared = [class, 1].map(|class| {
            let id = world.spawn(1, class, 30.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::location(28, 36);
            let unit = world.unit_mut(index);
            unit.goal = crate::behavior::Goal { target, player: true, attempts: 0 };
            unit.goal.try_again(9);
            world.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
            let unit = world.unit(id).unwrap();
            (unit.action, unit.waypoints_left() > 0)
        });
        assert_eq!(prepared[0], (crate::behavior::action::PREPARE_TO_MOVE, true), "it flies");
        assert_ne!(prepared[1].0, crate::behavior::action::PREPARE_TO_MOVE, "the soldier stops");
    }

    /// The flight ends on the destination's exact point, not its tile's centre (the original's
    /// waypoints are points, `AddFlightWaypoint_0061d72c`): against a unit, the point 0.9 of
    /// the range short of its aim point; for a location goal, its exact point; for a cast at a
    /// tile, `CalamityCastPoint_0063366b`'s point, 0.9 of the power's rounded range (4) from the
    /// tile's centre toward the helicopter; for a heal, the healee's position.
    #[test]
    fn a_helicopter_flies_to_the_exact_point() {
        let (mut fixture, class) = hovering_on(crate::world::tests::Fixture::sized(48));
        fixture.classes[usize::from(class)].range = 3.0;
        fixture.players = 3;
        fixture.calamities =
            vec![crate::calamity::Class { kind: 1, range: 3.6, ..Default::default() }];
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 24.5, 30.5, None).unwrap();
        let target = world.spawn(2, 1, 34.25, 32.75, None).unwrap();
        let index = world.index_of(id).unwrap();
        let last = |world: &World<'_>| {
            let unit = *world.unit(id).unwrap();
            assert!(unit.waypoint_count > 0, "a flight");
            unit.waypoint_point(usize::from(unit.waypoint_count) - 1)
        };
        let set = |world: &mut World<'_>, target: Target| {
            world.unit_mut(index).goal = crate::behavior::Goal { target, ..Default::default() };
            assert!(world.hover_prepare(index), "the helicopter's own entry");
        };
        let at = |world: &World<'_>| {
            let unit = world.unit(id).unwrap();
            (unit.x, unit.y, unit.z)
        };
        set(&mut world, Target::Unit { id: target, tile: (34, 32) });
        let aim = world.struck_point(world.unit(target).unwrap());
        let expected = super::point_toward(at(&world), aim, 3.0);
        assert_eq!(last(&world), (expected[0], expected[1]), "short of the target");
        let exact = crate::behavior::Point::exact(28.25, 38.75, 0.0);
        set(
            &mut world,
            Target::Location { x: 28, y: 38, point: exact, facing: crate::behavior::Facing::NONE },
        );
        assert_eq!(last(&world), (28.25, 38.75), "the location's point");
        let cast =
            Target::Cast { target: crate::behavior::casts::NO_TARGET, x: 34, y: 32, power: 0 };
        set(&mut world, cast);
        let ground = world.map().height_at(34.5, 32.5).unwrap();
        let expected = super::point_toward(at(&world), [34.5, 32.5, ground], 4.0);
        assert_eq!(last(&world), (expected[0], expected[1]), "the cast's point");
        assert!(expected[0] < 34.5 && expected[0] > 30.0, "toward the helicopter");
        set(&mut world, Target::Heal { id: target, elapsed: 0, place: [0; 3] });
        assert_eq!(last(&world), (34.25, 32.75), "the healee's position");
    }

    /// A helicopter's flight drops a point whose tile lies on an edge line of the diamond, its
    /// end included (`FUN_005e8bac` with its argument 0), where an airplane's keeps it.
    #[test]
    fn a_helicopter_flight_skips_the_edge_lines() {
        let (mut fixture, class) = hovering_on(crate::world::tests::Fixture::sized(32));
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 16.5, 16.5, None).unwrap();
        let side = world.map().side();
        let edge = (0..side)
            .flat_map(|x| (0..side).map(move |y| (x, y)))
            .find(|&(x, y)| world.map().tile(x, y).is_some() && world.map().edge_line(x, y));
        let Some(edge) = edge else { return };
        let unit = *world.unit(id).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let end = (edge.0 as f32 + 0.5, edge.1 as f32 + 0.5);
        let flown = |nearest: bool| {
            let mut path = FlightPath::EMPTY;
            let line = ([unit.x, unit.y, unit.z], [end.0, end.1, 0.0]);
            path.straight(&world, &unit, line, nearest);
            let tiles = path.points().iter().map(|p| world.grid_tile((p[0], p[1])).unwrap());
            tiles.map(crate::physics::waypoint).collect::<vec::Vec<_>>()
        };
        let on_edge = |&(x, y): &(u16, u16)| world.map().edge_line(x.into(), y.into());
        assert!(!flown(false).iter().any(on_edge), "no edge tile");
        assert!(flown(true).last().is_some_and(on_edge), "an airplane's flight keeps its end");
    }

    /// TurnToUnitFacing sets physics action 5 under a goal other than a location; the
    /// helicopter's TurnToFacing then turns nothing, and under a location goal while moving it
    /// stops (slot 19), as under a heal goal, whose class is a location's. A location goal whose facing is met keeps the last physics action; one
    /// short of it turns at rest.
    #[test]
    fn a_helicopter_turns_to_its_facing() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let other = world.spawn(1, 1, 9.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let heal = Target::Heal { id: other, elapsed: 0, place: [0; 3] };
        world.unit_mut(index).goal = crate::behavior::Goal { target: heal, ..Default::default() };
        let turn = crate::behavior::action::TURN_TO_UNIT_FACING;
        (world.unit_mut(index).action, world.unit_mut(index).speed) = (turn, 0.5);
        world.set_physics(index, turn);
        assert_eq!(world.unit(id).unwrap().physics, Physics::TurnToFacing, "physics action 5");
        let before = *world.unit(id).unwrap();
        assert!(world.hover_physics(index), "the helicopter's own");
        let after = *world.unit(id).unwrap();
        assert!(after.speed < before.speed, "a heal goal is a location by its class: it stops");
        let ground = Target::Ground { x: 12, y: 8, point: crate::behavior::Point::Centre };
        world.unit_mut(index).goal = crate::behavior::Goal { target: ground, ..Default::default() };
        let before = after;
        assert!(world.hover_physics(index), "the helicopter's own");
        let after = *world.unit(id).unwrap();
        assert_eq!((after.x, after.y, after.speed), (before.x, before.y, before.speed));
        let place = Target::location(12, 8);
        world.unit_mut(index).goal = crate::behavior::Goal { target: place, ..Default::default() };
        assert!(world.hover_physics(index));
        assert!(world.unit(id).unwrap().speed < 0.5, "it stops");
        // Facing the goal's facing (0) within a degree, the facing is met.
        (world.unit_mut(index).physics, world.unit_mut(index).yaw) = (Physics::Hold, 0.01);
        world.set_physics(index, turn);
        assert_eq!(world.unit(id).unwrap().physics, Physics::Hold, "the facing is met");
        assert_eq!(world.unit(id).unwrap().yaw, 0.0, "and snapped to");
        // Short of a required facing, at rest, it turns toward it.
        let facing = crate::behavior::Facing::new(1.0, true);
        let place = Target::Location { x: 12, y: 8, point: crate::behavior::Point::Centre, facing };
        world.unit_mut(index).goal = crate::behavior::Goal { target: place, ..Default::default() };
        (world.unit_mut(index).speed, world.unit_mut(index).yaw_rate) = (0.0, 0.0);
        world.set_physics(index, turn);
        assert_eq!(world.unit(id).unwrap().physics, Physics::TurnToFacing, "physics action 5");
        assert!(world.hover_physics(index));
        let turned = world.unit(id).unwrap().yaw;
        assert!(turned > 0.0 && turned < 1.0, "toward the facing: {turned}");
    }

    /// The point toward the helicopter keeps the original's stores: 0.9 of the range along the
    /// normalized offset from the aim point, in three dimensions.
    #[test]
    fn the_point_toward_the_unit_is_short_of_the_range() {
        let point = super::point_toward((0.0, 0.0, 4.0), [8.0, 0.0, 1.0], 5.0);
        let length = ((point[0] - 8.0).powi(2) + (point[2] - 1.0).powi(2)).sqrt();
        assert!((length - 4.5).abs() < 1.0e-5, "0.9 of the range: {length}");
        assert!(point[0] < 8.0 && point[2] > 1.0, "toward the unit, up to it");
        assert_eq!(point[1], 0.0, "on the line");
    }

    /// A helicopter sent to the centre of its own tile flies no line: its end alone, which the
    /// entry leaves at height 0 (the ground's) under a location goal and puts at the flight
    /// height (3) under an explore goal (type 10, class `+0x418`).
    #[test]
    fn a_short_flight_ends_at_the_goal_s_own_height() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let ground = world.flight_waypoint_height((8, 8), 0.0);
        world.unit_mut(index).goal =
            crate::behavior::Goal { target: Target::location(8, 8), ..Default::default() };
        assert!(world.hover_prepare(index));
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.waypoint_count, unit.waypoints[0]), (1, (8, 8)), "its end alone");
        assert_eq!(unit.waypoint_heights[0], ground, "at the end's height, 0");
        let explore = Target::explore((8, 8));
        world.unit_mut(index).goal =
            crate::behavior::Goal { target: explore, ..Default::default() };
        assert!(world.hover_prepare(index));
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.waypoint_count, 1, "its end alone");
        assert_eq!(unit.waypoint_heights[0], ground + 3.0, "at the flight height");
    }

    /// A helicopter entering Idle plays its flying animation (13) after the base entry's idle
    /// pick, and entering Stop (10006) stops (physics action 4) and flies (13); a soldier's
    /// Idle keeps its idle animation.
    #[test]
    fn a_helicopter_idles_and_stops_flying() {
        let (mut fixture, class) = hovering();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let soldier = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.enter(index, crate::behavior::action::IDLE);
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.animation, crate::animation::WALK, "flying in Idle");
        assert_eq!(unit.physics, Physics::Stand, "Idle stands");
        world.enter(index, crate::behavior::action::STOP);
        let unit = *world.unit(id).unwrap();
        assert_eq!((unit.action, unit.physics), (10006, Physics::Stop), "physics action 4");
        assert_eq!(unit.animation, crate::animation::WALK);
        let walker = world.index_of(soldier).unwrap();
        world.enter(walker, crate::behavior::action::IDLE);
        let soldier = *world.unit(soldier).unwrap();
        assert_ne!(soldier.animation, crate::animation::WALK, "the base's idle");
    }
}
