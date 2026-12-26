//! Which physics model moves a class, and the static collision rules of the models other than
//! land (`notes/movement.md` 6). The original keeps one model object per class family and
//! picks it in the unit class factory from the class's `unit_class`; land movement lives in
//! `crate::motion` and `crate::units`, which these rules leave untouched.
//!
//! - **Naval** (`EEPMNaval`): the land step without terrain height or tilt, and its own
//!   collision (`EEPMNaval::ResolveStaticCollision` 00550300): the same tile test and slides as
//!   land, but a refused first tile off the grid undoes the step without sliding, a waypoint is
//!   abandoned only when an object blocks its tile, and every step that is not abandoned adds a
//!   third of the tick to the blocked time.
//! - **Helicopter** (`EEPMHelicopter`): no tile test at all while moving (its collision slot is
//!   the base model's, which only keeps the point on the map), and it settles exactly on a
//!   waypoint once within 0.05 tiles. Altitude, pitch and the hover bob change only height and
//!   orientation, which the port does not keep.
//! - **Airplane** (`EEPMAirplane`, `notes/movement.md` 6.2): never brakes, turns toward its
//!   waypoint unless it lies inside a turning circle, when it turns away at no more than 20° a
//!   second; no collision; a waypoint is reached within half a tile; and its waypoints lie on the
//!   straight line to the goal, a turning diameter apart, instead of along a tile search.
//!   The port takes an airplane to be level at its cruise altitude.

use crate::classes::Class;
use crate::motion::{Throttle, heading_error, unrounded_heading};
use crate::scalar::{X87, atan2, cos, sin};
use crate::units::Unit;
use crate::world::World;

/// The physics model a class moves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Land,
    Naval,
    Helicopter,
    Airplane,
}

/// The `unit_class` value on the airplane model (`DAT_00919bd4`, vtable 0082cf4c). Class 28 is
/// built as an airplane class too, but on the air animal model (`DAT_00919bf8`).
const AIRPLANE: [i32; 1] = [3];
/// The air animals' unit class (`EEUCAirAnimal`, the birds). Its class is built as an airplane
/// class on the air animal model (`DAT_00919bf8`, vtable 0082cbf8), whose slots are the
/// airplane's but for the step (slot 1, `EEPMAirAnimal::UpdateMovement` 0054a5ae), the yaw (slot
/// 7, 00550f41) and the speed change (slot 9, 0054a8f6); the port keeps it on [`Model::Land`]
/// for every rule but its flight ([`airborne`]).
pub(crate) const AIR_ANIMAL: i32 = 28;

/// Whether units of `unit_class` fly as airplanes do, along straight flights at a cruise
/// altitude with no collisions: the airplanes and the air animals.
pub fn airborne(unit_class: i32) -> bool {
    model(unit_class) == Model::Airplane || unit_class == AIR_ANIMAL
}
/// The fastest an airplane turns away from a target it cannot reach, in radians per second
/// (`DAT_0082d070`, 20° a second; `EEPMAirplane::UpdateYaw` 0054b132).
const TURN_AWAY_RATE_MAX: f32 = 0.349_065_87;
const _: () = assert!(TURN_AWAY_RATE_MAX > 0.0 && TURN_AWAY_RATE_MAX < 1.0);
/// The standard step's `dt`, for the tests.
#[cfg(test)]
const DT: f32 = crate::time::Step::STANDARD.seconds;
/// Distances below this count as zero (`DAT_00825508`).
const NEAR: f32 = 0.05;

/// Which way an airplane steers this tick (`FUN_005fd12f`, the order at `u+0x268`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bank {
    /// Order 5: turn toward the target under the base turn controller.
    Toward,
    /// Order 1: the yaw rate grows, a turn toward −x, away from a target on the right.
    Left,
    /// Order 0: the yaw rate falls, away from a target on the left.
    Right,
}

/// The `unit_class` values whose classes the factory builds on the naval model
/// (`EEUnitClass_cpp_0062188d`, physics singleton `DAT_00919be0`): naval, naval priest, naval
/// transport (`EEUCTransport` with index 4), naval building and naval citizen.
const NAVAL: [i32; 5] = [4, 14, 18, 21, 22];
/// The `unit_class` values on the helicopter model (`DAT_00919bd8`): helicopter, helicopter
/// transport (`EEUCTransport` with index 2) and helicopter priest.
const HELICOPTER: [i32; 3] = [7, 17, 26];
/// The `unit_class` values on the building model (`DAT_00919bf0`, vtable 0082ccc0): the
/// buildings 2 and 19, the gate (25) and the fortress (`EEUCTransport` with index 8, 29). The
/// other building class, 24, is on the land model (`EEUnitClass_cpp_0062188d`).
const STANDING: [i32; 4] = [2, 19, 25, 29];
/// The share of the tick a naval step adds to the blocked time (`DAT_0082d0b0`): 50 ms adds
/// 16.5.
const NAVAL_BLOCKED_SHARE: f32 = 0.33;
const _: () = assert!(NAVAL_BLOCKED_SHARE < 1.0, "a ship's step counts less than a slide");

/// The model a class of `unit_class` moves by; land for every other class.
pub fn model(unit_class: i32) -> Model {
    if NAVAL.contains(&unit_class) {
        Model::Naval
    } else if HELICOPTER.contains(&unit_class) {
        Model::Helicopter
    } else if AIRPLANE.contains(&unit_class) {
        Model::Airplane
    } else {
        Model::Land
    }
}

/// Whether units of `unit_class` are on the building model (`EEPMBuilding`), whose step, turn,
/// stop and turn to a facing (slots 1, 4, 19, 20, 17 and 2) all do nothing (0054a4c7): only its
/// collapse (slot 12) moves it. So a tower never turns at what it shoots.
pub(crate) fn stands(unit_class: i32) -> bool {
    let stands = STANDING.contains(&unit_class);
    assert!(!stands || model(unit_class) == Model::Land, "no ship and no aircraft");
    assert!(!stands || !airborne(unit_class), "a building on the ground");
    stands
}

/// Where a naval step ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    /// At this point: the step, a slide, the step undone, or a slide onto no tile.
    At(f32, f32),
    /// An object blocks the next waypoint's tile: the waypoint is given up, and the point the
    /// collision had reached is moved back by the step (`GE3DPoint::operator-=` at 00550510),
    /// where the ship then stands.
    GivenUp(f32, f32),
}

impl Step {
    /// The point the ship is moved to, whether or not it gave its waypoint up.
    pub(crate) fn point(self) -> (f32, f32) {
        let (Self::At(x, y) | Self::GivenUp(x, y)) = self;
        assert!(x.is_finite() && y.is_finite(), "a point");
        (x, y)
    }
}

/// What one try of the naval static collision found at a point (00550300's loop body).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tried {
    /// No tile under the point.
    Off,
    /// The tile lets the ship in.
    In,
    /// The tile refuses it; the last object looked at on it, if the objects were read.
    Refused(Option<u32>),
}

impl World<'_> {
    /// Where a ship's step from where it stands to `to` ends ([`World::naval_step_along`]), the
    /// step taken as `to` less the position, stored.
    pub(crate) fn naval_step(&mut self, index: u32, to: (f32, f32), next: (u16, u16)) -> Step {
        let unit = self.units()[crate::map::index(index)];
        assert!(to.0.is_finite() && to.1.is_finite(), "a stepped point");
        let step = (to.0 - unit.x, to.1 - unit.y);
        self.naval_step_along(index, step, to, next)
    }

    /// Where a ship's step `step` to its stepped point `to` ends, toward the waypoint tile
    /// `next` (a tile no map has for none) (`EEPMNaval::ResolveStaticCollision` 00550300; a sea
    /// animal's and a submarine's, `EEPMSubmergedNaval::ResolveStaticCollision` 005521a8, is the
    /// same code but for the blocked time). The point is edited in place, as the land
    /// collision's is (`crate::land_collision`), each sum stored:
    ///
    /// 1. no tile under the stepped point: it is undone, `to − step`;
    /// 2. a tile that lets the ship in: the point stands, then goes through the base slot's
    ///    clip to the map's diamond (00549ff3, `crate::edge_clip`);
    /// 3. refused, with an object looked at (the last read on any try, `local_30`, never reset)
    ///    and the refused tile the next waypoint's: that object is the waypoint's blocker, the
    ///    order code `+0x330` becomes 2 and the point is moved back by the step;
    /// 4. else it slides: `x − dx`, then `x + dx, y − dy`, then `x − dx` once more, the third
    ///    taken without a try; a slide onto no tile ends the walk there, the ship at that point.
    ///
    /// So a ship can come to stand off the map's diamond, on no tile: in a tick long enough to
    /// step it over the edge lines (a slow host's few ticks a second, [`World::long_step`]) it is
    /// refused beyond them and slides along `y` past the edge, and the commit keeps that point
    /// (`CommitTransformation_005f043b`, `EEUnit::SetTile` 00616f9d: the coordinates kept, the
    /// tile `+0x14` null). The original tests nothing there: from off the map each step onto no
    /// tile is undone, and one onto a tile that lets it in brings it back.
    ///
    /// Every outcome but a give-up adds a third of the tick (the whole tick under water) to the
    /// blocked time.
    pub(crate) fn naval_step_along(
        &mut self,
        index: u32,
        step: (f32, f32),
        to: (f32, f32),
        next: (u16, u16),
    ) -> Step {
        let unit = self.units()[crate::map::index(index)];
        let unit_class = self.class_of(&unit).unit_class;
        let submerged = crate::submerged::submerged(unit_class);
        assert!(model(unit_class) == Model::Naval || submerged, "ships and sea animals only");
        assert!(step.0.is_finite() && step.1.is_finite(), "a step");
        let undo =
            |(x, y): (f32, f32)| ((X87::load(x) - step.0).store(), (X87::load(y) - step.1).store());
        let waypoint = (u32::from(next.0), u32::from(next.1));
        let mut point = to;
        let mut looked = None;
        let mut outcome = None;
        for attempt in 0..3u32 {
            let tile = match self.naval_try(&unit, point) {
                Tried::Off if attempt == 0 => {
                    let (x, y) = undo(point);
                    outcome = Some(Step::At(x, y));
                    break;
                }
                Tried::Off => break,
                Tried::In => {
                    let ([x, y, _], _) = crate::edge_clip::clip(
                        self.map(),
                        [point.0, point.1, unit.z],
                        [step.0, step.1, 0.0],
                    );
                    outcome = Some(Step::At(x, y));
                    break;
                }
                Tried::Refused(object) => {
                    looked = object.or(looked);
                    self.grid_tile(point).expect("a refused tile is on the grid")
                }
            };
            if let Some(blocker) = looked.filter(|_| tile == waypoint) {
                self.name_blocker(index, Some(blocker));
                self.unit_mut(index).order_code = crate::units::ORDER_GIVEN_UP;
                let (x, y) = undo(point);
                outcome = Some(Step::GivenUp(x, y));
                break;
            }
            point = match attempt {
                1 => ((X87::load(point.0) + step.0).store(), (X87::load(point.1) - step.1).store()),
                _ => ((X87::load(point.0) - step.0).store(), point.1),
            };
        }
        // Slid three times, or onto no tile: the ship is left at the last slide.
        let outcome = outcome.unwrap_or(Step::At(point.0, point.1));
        if let Step::At(..) = outcome {
            let tick = X87::load(self.time_step().milliseconds);
            let share = if submerged { tick } else { tick * NAVAL_BLOCKED_SHARE };
            let unit = self.unit_mut(index);
            unit.blocked_ms = (share + unit.blocked_ms).store();
            assert!(unit.blocked_ms > 0.0, "a step counts");
        }
        outcome
    }

    /// One try of a ship's static collision at `point`: off the grid, let in (its own tile
    /// always), or refused. The tile's objects are read only once its class, the edge lines and
    /// the ship's water mode allow it (00550300 tests the depth byte `tile+0x14` against
    /// `u+0x2e0` before the walk); the walk stops at the first object that refuses the ship, so
    /// the one looked at last is that one, or the tile's last when a diagonal's corners refuse.
    fn naval_try(&self, unit: &Unit, point: (f32, f32)) -> Tried {
        let Some(tile) = self.grid_tile(point) else { return Tried::Off };
        if self.may_step(unit, point) {
            return Tried::In;
        }
        let class = self.class_of(unit);
        let open =
            self.map().passable(tile.0, tile.1, &class.passes) && self.water_allows(unit, tile);
        let object = if open { self.static_blocker(unit, tile) } else { None };
        assert!(tile != unit.tile(), "the unit's own tile always lets it in");
        assert!(object.is_none() || open, "only an open tile's objects are read");
        Tried::Refused(object)
    }

    /// Where an airplane's step to `to` ends, or a flier's in the port's unscripted mover (a
    /// scripted helicopter's goes through `World::hover_clip`): anywhere, whatever the terrain
    /// or the objects there. An airplane or air animal flies off the map too (`FUN_0063854f`,
    /// `crate::off_map`); a helicopter here stays where it is when the point is off the map
    /// **[port: where the unscripted mover holds it is not traced]**.
    pub(crate) fn airborne_step(&self, index: u32, to: (f32, f32)) -> (f32, f32) {
        let unit = self.units()[crate::map::index(index)];
        let unit_class = self.class_of(&unit).unit_class;
        let flies = model(unit_class) == Model::Helicopter || airborne(unit_class);
        assert!(flies, "fliers only");
        let free = airborne(unit_class) || self.grid_tile(to).is_some();
        let point = if free { to } else { (unit.x, unit.y) };
        assert!(point.0.is_finite() && point.1.is_finite(), "a position");
        point
    }

    /// The on-map tile under a point, `None` off the grid or outside the map's diamond.
    pub(crate) fn grid_tile(&self, (x, y): (f32, f32)) -> Option<(u32, u32)> {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let side = self.map().side();
        let inside = x >= 0.0 && y >= 0.0 && x < side as f32 && y < side as f32;
        if !inside {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked")]
        let tile = (x as u32, y as u32);
        assert!(tile.0 < side && tile.1 < side, "on the grid");
        self.map().tile(tile.0, tile.1).map(|_| tile)
    }

    /// One tick of an airplane's flight toward its next waypoint (`EEPMAirplane::UpdateMovement`
    /// 0054aa2b): the 3D distance to the waypoint at the cruise altitude, put on it within
    /// 0.05; steer, pitch toward the altitude (`crate::airplane`), speed up, step along the full
    /// facing with no collision, never below the ground while descending; take the cruise
    /// altitude afresh on a new tile. True when the waypoint is reached, within half a tile
    /// measured flat.
    pub(crate) fn fly_step(&mut self, index: u32) -> bool {
        // A carrier airplane first takes the scale its height gives (`crate::airplane`).
        self.shrink_while_low(index);
        self.take_kept_orientation(index);
        let mut unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        assert!(airborne(class.unit_class), "airplanes and air animals only");
        assert!(unit.waypoints_left() > 0, "a waypoint to fly to");
        let (tx, ty) = unit.waypoint_point(usize::from(unit.waypoint_next));
        let target = (tx, ty, unit.attitude.altitude);
        // `GE3DPoint::DistanceTo` at the cruise altitude: a double root returned unrounded,
        // stored as the distance and compared unrounded with 0.05.
        let root = crate::flight::distance((unit.x, unit.y, unit.z), target);
        let mut distance = root.store();
        let stood = unit.tile();
        if root < NEAR {
            // Only the step starts there; the unit moves once, when it commits (0054ae1c).
            distance = 0.0;
            (unit.x, unit.y, unit.z) = target;
        }
        // The step starts from the kept orientation, set on the transformation and read back
        // (0054ab10); put on its waypoint, it turns toward `UMArcTan2(−0, 0)`, π/2.
        let heading = unrounded_heading(unit.yaw, unit.attitude.pitch);
        let error = heading_error(heading.store(), atan2(-(target.0 - unit.x), target.1 - unit.y));
        let (yaw, yaw_rate, bank) =
            self.flight_turn(&unit, &class, (target.0, target.1), (heading, error));
        let time = *self.time_step();
        let dt = time.seconds;
        let turning = self.rates_of(&unit).turning();
        let (pitch, pitch_rate) =
            crate::airplane::airplane_pitch(&unit, turning, (unit.z, target.2), (distance, &time));
        // A turn away hands the speed no error (0054b132).
        let error = if bank == Bank::Toward { error } else { 0.0 };
        let last = unit.waypoints_left() == 1;
        let speed = self.flight_speed(index, (error, yaw_rate), (distance, last));
        let ahead = crate::flight::forward_step((unit.x, unit.y, unit.z), (yaw, pitch), speed, dt);
        let (x, y) = self.airborne_step(index, (ahead.0, ahead.1));
        let (sx, sy) = (x - unit.x, y - unit.y);
        // Nothing pushes an airplane: it moves its own step or not at all (to within the
        // rounding of positions hundreds of tiles out).
        assert!(sx.abs() <= speed * dt + 1.0e-3, "no farther along x");
        assert!(sy.abs() <= speed * dt + 1.0e-3, "no farther along y");
        let z = if (x, y) == (ahead.0, ahead.1) { ahead.2 } else { unit.z };
        let z = self.descent_floor(&unit, (x, y), z);
        self.relocate(index, x, y);
        let on_map = self.units()[crate::map::index(index)].off_map.is_none();
        // Class slot 34 (`IsAtWaypoint`: the airplane's 005fd338, the air animal's 005fae5a).
        let kinds = (class.unit_class == AIR_ANIMAL, class.air_traffic_kind);
        let arrived = crate::behavior::air_animals::at_flight_waypoint(
            &unit,
            kinds,
            distance,
            ((x, y), (target.0, target.1)),
        );
        let flown = self.unit_mut(index);
        (flown.yaw, flown.yaw_rate, flown.speed) = (yaw, yaw_rate, speed);
        (flown.z, flown.attitude.pitch, flown.attitude.pitch_rate) = (z, pitch, pitch_rate);
        // Only the commit on the map takes a new cruise altitude on a new tile
        // (`CommitTransformation_005f043b`; `crate::off_map`).
        if on_map && self.units()[crate::map::index(index)].tile() != stood {
            self.refresh_airplane_cruise(index, bank);
        }
        assert!(speed >= 0.0 && speed.is_finite(), "a speed");
        // A rate from a group with a higher top, or from before one's end, may stay above.
        let most = turning.1.max(class.maximum_angular_velocity).max(unit.yaw_rate.abs());
        assert!(yaw_rate.abs() <= most + 1.0e-6, "within its rates");
        arrived
    }

    /// The height an airplane's step leaves it at (0054ad6f): while it descends (`Descend`,
    /// `ContinueToDescend`), never below the ground at its new point (`GETerrainMesh::GetMeshZ`,
    /// 0 off the map). The air animal's step has no such floor (0054a5ae).
    fn descent_floor(&self, unit: &Unit, (x, y): (f32, f32), z: f32) -> f32 {
        use crate::behavior::aircraft::flight::{CONTINUE_TO_DESCEND, DESCEND};
        let bird = self.class_of(unit).unit_class == AIR_ANIMAL;
        if bird || (unit.action != DESCEND && unit.action != CONTINUE_TO_DESCEND) {
            return z;
        }
        let tile = (crate::flight::floor_tile(x), crate::flight::floor_tile(y));
        let on_map = self.map().tile(tile.0, tile.1).is_some();
        let ground = if on_map { self.map().height_at(x, y).unwrap_or(0.0) } else { 0.0 };
        let floored = if z < ground { ground } else { z };
        assert!(floored >= z, "only ever raised");
        assert!(floored.is_finite(), "a height");
        floored
    }

    /// The airplane's new yaw and yaw rate (`EEPMAirplane::UpdateYaw` 0054b132) from the
    /// `heading` read back from its transformation, with the `error` to the point it makes for:
    /// toward it under the base turn controller at the class's full angular speed, or away from
    /// it at no more than `TURN_AWAY_RATE_MAX` (except while facing an enemy). A class without
    /// an angular speed faces the target at once **[port]**.
    fn flight_turn(
        &self,
        unit: &Unit,
        class: &Class,
        target: (f32, f32),
        (heading, error): (X87, f32),
    ) -> (f32, f32, Bank) {
        assert!(error.is_finite(), "positions and facings are finite");
        assert!(target.0.is_finite() && target.1.is_finite(), "a point to make for");
        if class.maximum_angular_velocity <= 0.0 {
            let there = (unit.x, unit.y) == target;
            let turned = if there { heading.store() } else { heading.store() + error };
            return (turned, 0.0, Bank::Toward);
        }
        // A scripted flier steers by the order its update kept (`crate::flight_order`); an
        // unscripted one asks the steering each tick.
        let bank = if unit.action == 0 {
            steering(&self.placement(unit), class, [target.0, target.1, unit.z])
        } else {
            crate::flight_order::stored(unit.bank)
        };
        let (yaw, rate) = if bank == Bank::Toward {
            self.turn_at_yaw(unit, heading.store(), error)
        } else {
            bank_turn(unit, class, (bank, heading), self.time_step().seconds)
        };
        (yaw, rate, bank)
    }

    /// One tick of an airplane's flight with no waypoint ahead (`EEPMAirplane::UpdateMovement`
    /// 0054aa2b with none): it never stops. It makes for the point one tile along the held
    /// facing, at the cruise altitude (0054ab3c), by its order as toward a waypoint, so circling
    /// it turns one way and otherwise it flies on.
    pub(crate) fn free_flight(&mut self, index: u32) {
        self.shrink_while_low(index);
        self.take_kept_orientation(index);
        let unit = self.units()[crate::map::index(index)];
        // The orientation's forward column added to the position, each entry stored.
        let ahead = crate::flight::forward_step(
            (unit.x, unit.y, unit.z),
            (unit.yaw, unit.attitude.pitch),
            1.0,
            1.0,
        );
        let target = (ahead.0, ahead.1, unit.attitude.altitude);
        let heading = unrounded_heading(unit.yaw, unit.attitude.pitch);
        let error = heading_error(heading.store(), atan2(-(target.0 - unit.x), target.1 - unit.y));
        assert!(error.abs() < 0.1, "the point lies straight ahead");
        self.flight_on(index, target, (heading, error), (sin(unit.attitude.pitch), false));
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same airplane");
    }

    /// One tick of an airplane turning toward its target (`EEPMAirplane::TurnTowardTarget`
    /// 0054ae53, physics action 1): it flies on, making for `aim`, an attack's target at the
    /// cruise altitude, or the point five tiles along the facing it shows at its own height
    /// (`DAT_0082d06c`). Unlike its flight it starts from the orientation it shows, and its turn
    /// takes the class's facing offset and backward facing (the facing flag, 0054afdf).
    pub(crate) fn turning_flight(&mut self, index: u32, aim: Option<(f32, f32)>) {
        self.shrink_while_low(index);
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let shown = crate::flight::shown_attitude(&unit, &class).0;
        // An airplane that stands by its file's axes (`crate::file_axes`) starts from those: the
        // turn copies the whole transformation (0054ae62) and reads all three from the copy.
        let filed = unit.file_rows();
        let target = match aim {
            Some((x, y)) => (x, y, unit.attitude.altitude),
            None => {
                let along = match filed {
                    Some(rows) => (rows[1] * 5.0, rows[5] * 5.0),
                    None => {
                        let along = crate::flight::forward_offset((unit.yaw, shown), 5.0, 1.0);
                        (along.0, along.1)
                    }
                };
                (unit.x + along.0, unit.y + along.1, unit.z)
            }
        };
        let (heading, up) = match filed {
            Some(rows) => (rts_engine::trig::arc_tan2(-rows[1], rows[5]), rows[9]),
            None => (unrounded_heading(unit.yaw, shown), sin(shown)),
        };
        let desired = atan2(-(target.0 - unit.x), target.1 - unit.y);
        let error = crate::facing::turning_error(&class, heading.store(), desired);
        assert!(error.is_finite(), "an angle");
        self.flight_on(index, target, (heading, error), (up, true));
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same airplane");
    }

    /// The common step of [`World::free_flight`] and [`World::turning_flight`]: the yaw toward
    /// `target`, the pitch read back from the forward column's height `up`,
    /// the speed, along the new facing. One `turning`
    /// toward its target may have a waypoint left, whose distance then caps its speed.
    fn flight_on(
        &mut self,
        index: u32,
        target: (f32, f32, f32),
        turn: (X87, f32),
        (up, turning): (f32, bool),
    ) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        assert!(airborne(class.unit_class), "airplanes and air animals only");
        let time = *self.time_step();
        let dt = time.seconds;
        let (yaw, yaw_rate, order) = self.flight_turn(&unit, &class, (target.0, target.1), turn);
        let reach = crate::flight::distance((unit.x, unit.y, unit.z), target);
        let turn_rates = self.rates_of(&unit).turning();
        let (pitch, pitch_rate) = crate::airplane::airplane_pitch_from(
            (up, unit.attitude.pitch_rate),
            turn_rates,
            (unit.z, target.2),
            (reach.store(), &time),
        );
        let error = if order == Bank::Toward { turn.1 } else { 0.0 };
        let last = turning && unit.waypoints_left() == 1;
        let speed = self.flight_speed(index, (error, yaw_rate), (reach.store(), last));
        let ahead = crate::flight::forward_step((unit.x, unit.y, unit.z), (yaw, pitch), speed, dt);
        let (x, y) = self.airborne_step(index, (ahead.0, ahead.1));
        let z = if (x, y) == (ahead.0, ahead.1) { ahead.2 } else { unit.z };
        let z = self.descent_floor(&unit, (x, y), z);
        self.relocate(index, x, y);
        let on_map = self.units()[crate::map::index(index)].off_map.is_none();
        let flown = self.unit_mut(index);
        // It writes the orientation with the transformation (`+0x188`, 0054ae53): what a turn
        // toward a target, which starts from the facing shown, left apart is gone.
        flown.kept_yaw = None;
        (flown.yaw, flown.yaw_rate, flown.speed) = (yaw, yaw_rate, speed);
        (flown.z, flown.attitude.pitch, flown.attitude.pitch_rate) = (z, pitch, pitch_rate);
        if on_map && self.units()[crate::map::index(index)].tile() != unit.tile() {
            self.refresh_airplane_cruise(index, order);
        }
        assert!(speed >= 0.0 && speed.is_finite(), "a speed");
        // A rate from a group with a higher top, or from before one's end, may stay above.
        let most = turn_rates.1.max(class.maximum_angular_velocity).max(unit.yaw_rate.abs());
        assert!(yaw_rate.abs() <= most + 1.0e-6, "within its rates");
    }
}

/// The yaw and yaw rate of an airplane turning away (`EEPMAirplane::UpdateYaw` 0054b132, orders
/// 0 and 1): the rate steps by the angular acceleration, up for `Left` and down for `Right`,
/// held on that side only to the class's angular speed and, except while facing an enemy, 20°
/// a second. In the original's x87 order (0054b207): `a·dt` and the new rate on the stack, the
/// rate stored, and the yaw `rate·dt + heading` from the unrounded rate and the unrounded
/// `heading` read back from the transformation, stored once.
fn bank_turn(unit: &Unit, class: &Class, (bank, heading): (Bank, X87), dt: f32) -> (f32, f32) {
    // An air animal turns away at its full angular speed, in any action (00550f41).
    let facing = unit.action == crate::behavior::action::FACE_ENEMY_UNIT;
    let top = if facing || class.unit_class == AIR_ANIMAL {
        class.maximum_angular_velocity
    } else {
        class.maximum_angular_velocity.min(TURN_AWAY_RATE_MAX)
    };
    let change = X87::load(class.angular_acceleration.max(0.0)) * dt;
    let rate = match bank {
        Bank::Left => {
            let faster = change + unit.yaw_rate;
            if faster > top { X87::load(top) } else { faster }
        }
        Bank::Right => {
            let faster = unit.yaw_rate - change;
            if faster < -top { X87::load(-top) } else { faster }
        }
        Bank::Toward => unreachable!("a turn away has a side"),
    };
    let held = class.maximum_angular_velocity;
    assert!(rate.abs() <= held || rate.abs() <= unit.yaw_rate.abs(), "within the class's own");
    assert!(top <= class.maximum_angular_velocity, "never above the class's own");
    ((rate * dt + heading).store(), rate.store())
}

/// The point one tick's step along `yaw` at `speed` from `(x, y)`, as the movers take it
/// (`EEPMLand::UpdateMovement` 0054d93a, `EEPMAirplane::UpdateMovement` 0054acf3): `speed·dt`
/// stored, then each component the transformation's entry times that step, stored, then added.
#[cfg(test)]
pub(crate) fn step_along(x: f32, y: f32, yaw: f32, speed: f32, dt: f32) -> (f32, f32) {
    let (dx, dy) = step_components(yaw, speed, dt);
    let point = (x + dx, y + dy);
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    point
}

/// The step [`step_along`] adds, each component stored: what a static collision subtracts
/// again to undo or slide it (`EEPMLand::ResolveStaticCollision` 0054e275's `param_2`).
pub(crate) fn step_components(yaw: f32, speed: f32, dt: f32) -> (f32, f32) {
    assert!(speed.is_finite(), "a speed");
    assert!(dt.is_finite() && dt >= 0.0, "a tick");
    let step = speed * dt;
    (-sin(yaw) * step, cos(yaw) * step)
}

/// A tile as a waypoint.
pub(crate) fn waypoint((x, y): (u32, u32)) -> (u16, u16) {
    let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
    assert!(u32::from(tile.0) == x && u32::from(tile.1) == y, "lossless");
    tile
}

/// Which way an airplane whose transformation is `body` steers toward `aim` (`FUN_005fd12f`). In
/// its own frame (+y ahead, +x to the right), a target within one turning radius `r = speed /
/// angular speed` of the right or left turning circle's centre `(±r, 0)`, or of `(0, −r)` behind,
/// cannot be reached by turning toward it, so the airplane turns away from the side it is on;
/// any other target it turns toward.
///
/// The frame is the body's whole one, pitched and rolled as it flies (`World::placement`), and
/// the aim is taken into it with its height, which is dropped only there: a plane banked over a
/// target far below it sees the target shifted to its side.
///
/// In the original's x87 order: the radius is stored, and its square, of the unrounded quotient
/// (005fd1b0), is stored; the target is taken into
/// the airplane's frame by the inverse of its transformation (`GETransformation::MakeInverse`,
/// `lle` 10046bc0: the rotation transposed, its translation the negated position through it,
/// each component stored), applied as a point (`Apply`, 10004ab4: each component a sum of
/// products on the stack, stored); each squared distance (`GE3DPoint::DistanceToSquared`,
/// 10001dac) is compared unrounded.
pub(crate) fn steering(body: &crate::turrets::Rows, class: &Class, aim: [f32; 3]) -> Bank {
    assert!(class.maximum_angular_velocity > 0.0, "a class that turns");
    let quotient = X87::load(class.maximum_velocity) / class.maximum_angular_velocity;
    let radius = quotient.store();
    assert!(radius.is_finite(), "a turning radius");
    assert!(radius >= 0.0, "a turning radius is a length");
    let squared = (quotient * quotient).store();
    // The inverse's first two rows are the body's x and y columns. `Apply` sums the first row
    // from its last product, `(z·c + y·b) + x·a`, the second `(x·a + z·c) + y·b`.
    let (across, along) = ([body[0], body[4], body[8]], [body[1], body[5], body[9]]);
    let first = |p: [f32; 3]| {
        X87::load(p[2]) * across[2] + X87::load(p[1]) * across[1] + X87::load(p[0]) * across[0]
    };
    let second = |p: [f32; 3]| {
        X87::load(p[0]) * along[0] + X87::load(p[2]) * along[2] + X87::load(p[1]) * along[1]
    };
    let origin = [-body[3], -body[7], -body[11]];
    let (along_x, along_y) = (first(origin).store(), second(origin).store());
    let right = (first(aim) + along_x).store();
    let ahead = (second(aim) + along_y).store();
    let within = |(cx, cy): (f32, f32)| {
        let (dx, dy) = (X87::load(cx) - right, X87::load(cy) - ahead);
        dx * dx + dy * dy <= squared
    };
    let trapped = within((0.0, -radius)) || within((radius, 0.0)) || within((-radius, 0.0));
    if !trapped {
        Bank::Toward
    } else if right >= 0.0 {
        Bank::Left
    } else {
        Bank::Right
    }
}

/// The share of its top speed an airplane lands at (`DAT_008257b0`).
const LANDING_SHARE: f32 = 0.75;
/// The waypoints left at most for an airplane to hold its landing speed (0054b41f, 0054b43e):
/// one that lands on a carrier, and any other.
const CARRIER_LANDING_WAYPOINTS: u32 = 3;
const LANDING_WAYPOINTS: u32 = 6;

impl World<'_> {
    /// An airplane's new speed (the base `UpdateSpeed` 0054858e on [`World::flight_throttle`]'s
    /// choice): speeding up stops at its top speed and, on the last waypoint while still below
    /// the top, at `distance` (the original compares tiles with tiles a second). A class
    /// without an acceleration flies at its top speed **[port]**. The rates are the getters'
    /// (`crate::active_groups`). `turn` is the heading error the turn started from (0 while it
    /// turns away) and the yaw rate it left.
    fn flight_speed(&self, index: u32, turn: (f32, f32), (distance, last): (f32, bool)) -> f32 {
        assert!(distance.is_finite() && distance >= 0.0, "a distance");
        let unit = self.units()[crate::map::index(index)];
        let rates = self.rates_of(&unit);
        let (top, accel) = (rates.max_velocity, rates.acceleration);
        if accel <= 0.0 {
            return top;
        }
        let throttle = self.flight_throttle(index, turn, distance);
        let dt = self.time_step().seconds;
        let speed =
            crate::motion::speed_change(throttle, (unit.speed, accel), (top, distance), last, dt);
        assert!(speed <= top.max(unit.speed), "within the top speed");
        speed
    }

    /// Whether an airplane speeds up, holds or slows this tick (`EEPMAirplane::GetSpeedChange`
    /// 0054b3df, the air animal's 0054a8f6): coming down and braking (actions 1012 to 1015)
    /// with few waypoints left it holds near three quarters of its own top speed plus its
    /// airport's speed (a carrier's way), speeding up at or below it and slowing above;
    /// taxiing, unless it belongs to a carrier, it chooses as a land unit does; else it speeds
    /// up.
    fn flight_throttle(&self, index: u32, turn: (f32, f32), distance: f32) -> Throttle {
        use crate::behavior::aircraft::flight;
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        assert!(airborne(class.unit_class), "airplanes and air animals only");
        let carrier = class.air_traffic_kind == crate::airplane::CARRIER_TRAFFIC;
        let left = unit.waypoints_left();
        let most = if carrier { CARRIER_LANDING_WAYPOINTS } else { LANDING_WAYPOINTS };
        let few = class.unit_class == AIR_ANIMAL || left <= most;
        match unit.action {
            flight::DESCEND..=flight::CONTINUE_TO_BRAKE if few => {
                let base = self.airport_index(unit.airport);
                let way = base.map_or(0.0, |at| self.units()[crate::map::index(at)].speed);
                // On the stack, stored once (0054b3fe).
                let held = (X87::load(class.maximum_velocity) * LANDING_SHARE + way).store();
                assert!(held >= way, "its own way and its airport's");
                if unit.speed <= held { Throttle::Accelerate } else { Throttle::Decelerate }
            }
            flight::TAXI if !carrier => self.speed_choice(index, turn, distance, left < 2),
            _ => Throttle::Accelerate,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::command::{Action, Command};
    use crate::map::{TILE_CLASS_COUNT, TILE_CLASS_DEEP_WATER};
    use crate::motion::wrap;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// The fixture with a ship (class 5) that passes only water and a helicopter (class 6)
    /// that passes everything; the fighter (class 1) is made a land unit that cannot swim.
    pub(crate) fn fleet() -> Fixture {
        let mut fixture = Fixture::new();
        let mut land = [true; TILE_CLASS_COUNT];
        (land[1], land[10]) = (false, false);
        fixture.classes[1].passes = land;
        let mut water = [false; TILE_CLASS_COUNT];
        (water[1], water[10]) = (true, true);
        let ship = Class { unit_class: 4, passes: water, ..fixture.classes[1] };
        let helicopter = Class {
            unit_class: 7,
            passes: [true; TILE_CLASS_COUNT],
            passes_trees: true,
            ..fixture.classes[1]
        };
        fixture.classes.push(ship);
        fixture.classes.push(helicopter);
        assert_eq!(fixture.classes.len(), 7, "ship 5 and helicopter 6");
        fixture
    }

    /// Floods rows `rows` of the map, every tile on the map there, and returns how many.
    pub(crate) fn flood(world: &mut World<'_>, rows: core::ops::RangeInclusive<u32>) -> u32 {
        let mut flooded = 0;
        for y in rows {
            for x in 0..world.map().side() {
                flooded += u32::from(world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER));
            }
        }
        flooded
    }

    fn order(world: &mut World<'_>, unit: u32, goal: (u16, u16)) {
        let tick = world.tick();
        let sequence = unit;
        let action = Action::Move { unit, goal };
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
    }

    /// The models by `unit_class`: ships (including transports and fishing boats) are naval,
    /// helicopters (including transports and priests) fly, everything else walks.
    #[test]
    fn classes_pick_their_models() {
        for kind in [4, 14, 18, 21, 22] {
            assert_eq!(model(kind), Model::Naval, "{kind}");
        }
        for kind in [7, 17, 26] {
            assert_eq!(model(kind), Model::Helicopter, "{kind}");
        }
        assert_eq!(model(3), Model::Airplane, "airplanes");
        for kind in [0, 5, 6, 10, 16, 27, 28, 29] {
            assert_eq!(model(kind), Model::Land, "{kind}");
        }
        assert!(airborne(3) && airborne(AIR_ANIMAL), "the airplanes and the birds fly straight");
        assert!(!airborne(7) && !airborne(5), "helicopters hover, the rest walk");
    }

    /// The fleet with an airplane (class 7) that may land nowhere but ashore, which it never
    /// needs to: top speed `speed`, a turning speed of 1 rad/s.
    fn airfield(speed: f32) -> Fixture {
        let mut fixture = fleet();
        let airplane = Class {
            unit_class: 3,
            maximum_velocity: speed,
            acceleration: 1.0,
            angular_acceleration: 4.0,
            maximum_angular_velocity: 1.0,
            ..fixture.classes[1]
        };
        fixture.classes.push(airplane);
        assert_eq!(fixture.classes.len(), 8, "airplane 7");
        fixture
    }

    /// Coming down and braking (1012 to 1015) an airplane slows above three quarters of its top
    /// speed and speeds up at or below it, with at most 6 waypoints left, a carrier's 3
    /// (0054b41f, 0054b43e); climbing and flying it always speeds up. Taxiing, it brakes for its
    /// stop as a land unit does, but a carrier's speeds up.
    #[test]
    fn airplanes_land_at_three_quarters_of_their_speed() {
        use crate::behavior::aircraft::flight;
        let mut fixture = airfield(2.0);
        let kind = crate::airplane::CARRIER_TRAFFIC;
        let carried = Class { air_traffic_kind: kind, ..fixture.classes[7] };
        fixture.classes.push(carried);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 7, 6.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut choose = |class: u16, action: u16, speed: f32, (left, distance): (u8, f32)| {
            let unit = world.unit_mut(index);
            (unit.class, unit.action, unit.speed) = (class, action, speed);
            (unit.waypoint_count, unit.waypoint_next) = (left, 0);
            world.flight_throttle(index, (0.0, 0.0), distance)
        };
        let (up, down) = (Throttle::Accelerate, Throttle::Decelerate);
        for action in flight::DESCEND..=flight::CONTINUE_TO_BRAKE {
            assert_eq!(choose(7, action, 1.5, (6, 5.0)), up, "{action}: at three quarters");
            assert_eq!(choose(7, action, 1.51, (6, 5.0)), down, "{action}: above it");
            assert_eq!(choose(7, action, 1.51, (0, 5.0)), down, "{action}: none left");
            assert_eq!(choose(7, action, 1.51, (7, 5.0)), up, "{action}: still far");
            assert_eq!(choose(8, action, 1.51, (3, 5.0)), down, "{action}: a carrier's");
            assert_eq!(choose(8, action, 1.51, (4, 5.0)), up, "{action}: a carrier's, far");
        }
        for action in [flight::CLIMB, flight::FLY, flight::LAND, flight::CONTINUE_TO_TAXI] {
            assert_eq!(choose(7, action, 1.9, (1, 5.0)), up, "{action}");
        }
        assert_eq!(choose(7, flight::TAXI, 1.9, (1, 5.0)), up, "five tiles to go");
        assert_eq!(choose(7, flight::TAXI, 1.9, (1, 1.0)), down, "one tile to go");
        assert_eq!(choose(8, flight::TAXI, 1.9, (1, 1.0)), up, "a carrier's");
    }

    /// In the airplane's frame, a target inside the right turning circle makes it turn away
    /// left (order 1), one inside the left circle right (order 0), one just behind away from its
    /// side, and one well ahead or far behind toward it (order 5).
    #[test]
    fn airplanes_turn_away_from_targets_inside_their_turning_circles() {
        let class =
            Class { maximum_velocity: 2.0, maximum_angular_velocity: 1.0, ..Class::default() };
        let unit = Unit { x: 6.0, y: 6.0, ..Unit::default() };
        // Facing +y: the right is +x, the turning radius 2.
        assert_eq!(steer_level(&unit, &class, (8.0, 6.0)), Bank::Left, "inside the right circle");
        assert_eq!(steer_level(&unit, &class, (4.5, 6.5)), Bank::Right, "inside the left circle");
        assert_eq!(steer_level(&unit, &class, (6.5, 4.5)), Bank::Left, "just behind, on the right");
        assert_eq!(steer_level(&unit, &class, (6.0, 10.0)), Bank::Toward, "well ahead");
        assert_eq!(steer_level(&unit, &class, (6.0, 1.0)), Bank::Toward, "far behind");
        // Facing −x (yaw π/2) the right is +y.
        let turned = Unit { yaw: core::f32::consts::FRAC_PI_2, ..unit };
        assert_eq!(steer_level(&turned, &class, (6.0, 8.0)), Bank::Left, "right of −x is +y");
    }

    /// [`steering`] of a level airplane toward a point at its own height.
    fn steer_level(unit: &Unit, class: &Class, (x, y): (f32, f32)) -> Bank {
        let body = crate::models::oriented(unit.yaw, 0.0, 0.0, [unit.x, unit.y, unit.z]);
        steering(&body, class, [x, y, unit.z])
    }

    /// A banked airplane takes a point far below it into its own rolled frame: at `(3, 0)` from
    /// a plane 4 above it, level it lies inside the right turning circle (`r` 2, centre `(2,
    /// 0)`); rolled by a half radian its x is `3·cos r − 4·sin r`, 0.71, or `3·cos r + 4·sin r`,
    /// 4.55 and outside, and rolled by one radian the same point lies to the left. Pitched, the
    /// height moves it ahead or behind the same way.
    #[test]
    fn steering_is_measured_in_the_banked_frame() {
        let class =
            Class { maximum_velocity: 2.0, maximum_angular_velocity: 1.0, ..Class::default() };
        let order = |pitch: f32, roll: f32| {
            let body = crate::models::oriented(0.0, pitch, roll, [6.0, 6.0, 4.0]);
            steering(&body, &class, [9.0, 6.0, 0.0])
        };
        assert_eq!(order(0.0, 0.0), Bank::Left, "level: inside the right circle");
        assert_eq!(order(0.0, 0.5), Bank::Left, "nearer, still on the right");
        assert_eq!(order(0.0, -0.5), Bank::Toward, "outside every circle");
        assert_eq!(order(0.0, 1.0), Bank::Right, "on the left");
        assert_eq!(order(1.0, 0.0), Bank::Toward, "far behind the wings");
    }

    /// The steering keeps the original's stores: the target taken into the airplane's frame
    /// through the inverse transformation (translation stored, each coordinate stored) and the
    /// squared distances compared unrounded with the stored square of the radius. Near a
    /// circle's edge its answer follows that double reference, and the earlier `f32` frame
    /// gives other coordinates for some positions.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the stores do")]
    fn steering_keeps_its_stores() {
        let class =
            Class { maximum_velocity: 2.0, maximum_angular_velocity: 1.0, ..Class::default() };
        let mut differing = 0;
        for step in 0..3000u16 {
            let yaw = f32::from(step) * 0.002_1;
            let unit = Unit { x: 6.3 + f32::from(step) * 1.0e-4, y: 6.7, yaw, ..Unit::default() };
            let (c, s) = (f64::from(cos(yaw)), f64::from(sin(yaw)));
            let (px, py) = (f64::from(unit.x), f64::from(unit.y));
            let along_x = (-py * s + -px * c) as f32;
            let along_y = (-px * -s + -py * c) as f32;
            // A target on the right circle's edge in the airplane's own frame, give or take.
            let (tx, ty) = (unit.x + 4.0 * cos(yaw), unit.y + 4.0 * sin(yaw));
            let (dx, dy) = (f64::from(tx), f64::from(ty));
            let right = ((dy * s + dx * c) + f64::from(along_x)) as f32;
            let ahead = ((dx * -s + dy * c) + f64::from(along_y)) as f32;
            let squared = |(cx, cy): (f64, f64)| {
                (cx - f64::from(right)).powi(2) + (cy - f64::from(ahead)).powi(2) <= 4.0
            };
            let trapped = squared((0.0, -2.0)) || squared((2.0, 0.0)) || squared((-2.0, 0.0));
            let expected = match (trapped, right >= 0.0) {
                (false, _) => Bank::Toward,
                (true, true) => Bank::Left,
                (true, false) => Bank::Right,
            };
            assert_eq!(steer_level(&unit, &class, (tx, ty)), expected, "yaw {yaw}");
            let (fx, fy) = (tx - unit.x, ty - unit.y);
            let old = fx * cos(yaw) + fy * sin(yaw);
            differing += u32::from(old != right);
        }
        assert!(differing > 0, "the frame's stores show somewhere");
    }

    /// Turning away, the rate is held only on the side it turns to (a rate left above the
    /// turn-away limit by a turn toward comes down by one step a tick), and the yaw advances by
    /// the unrounded rate times `dt`, stored once.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn turning_away_holds_one_side() {
        let class = Class {
            maximum_velocity: 2.0,
            maximum_angular_velocity: 1.0,
            angular_acceleration: 4.0,
            ..Class::default()
        };
        let fast = Unit { yaw: 0.3, yaw_rate: 0.9, ..Unit::default() };
        let (yaw, rate) = bank_turn(&fast, &class, (Bank::Right, X87::load(fast.yaw)), DT);
        assert_eq!(rate, 0.7, "down by one step, not held to the limit");
        let unrounded = f64::from(0.9f32) - f64::from(4.0f32) * f64::from(DT);
        assert_eq!(yaw, (unrounded * f64::from(DT) + f64::from(0.3f32)) as f32);
        let (_, held) = bank_turn(&fast, &class, (Bank::Left, X87::load(fast.yaw)), DT);
        assert_eq!(held, TURN_AWAY_RATE_MAX, "held on the side it turns to");
        let mut differing = 0;
        for step in 0..2000u16 {
            let unit = Unit { yaw: f32::from(step) * 0.001_3, yaw_rate: -0.1, ..Unit::default() };
            let (yaw, rate) = bank_turn(&unit, &class, (Bank::Left, X87::load(unit.yaw)), DT);
            let change = f64::from(4.0f32) * f64::from(DT) + f64::from(-0.1f32);
            assert_eq!(yaw, (change * f64::from(DT) + f64::from(unit.yaw)) as f32);
            differing += u32::from(yaw != unit.yaw + rate * DT);
        }
        assert!(differing > 0, "the unrounded rate shows somewhere");
    }

    /// An airplane ordered across a channel flies the straight line over the water and over a
    /// building that stands on it, with no slide or detour, reaches the goal's tile, and two
    /// runs agree tick for tick.
    #[test]
    fn an_airplane_flies_over_water_and_buildings() {
        let run = || {
            let mut fixture = airfield(2.0);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(9);
            flood(&mut world, 5..=7);
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let airplane = world.spawn(1, 7, 5.5, 2.5, None).unwrap();
            order(&mut world, airplane, (5, 10));
            let (mut wet, mut over, mut sums) = (false, false, Vec::new());
            for _ in 0..200 {
                world.step();
                let (x, y) = world.unit(airplane).unwrap().tile();
                assert_eq!(x, 5, "the straight line");
                wet |= world.map().tile(x, y).unwrap().class == TILE_CLASS_DEEP_WATER;
                over |= (x, y) == (5, 5);
                sums.push(world.checksum());
            }
            assert!(wet && over, "over the water and the building");
            let flown = *world.unit(airplane).unwrap();
            assert_eq!(flown.tile(), (5, 10), "arrived");
            assert!(flown.speed > 0.0, "an airplane does not brake to a stop");
            sums
        };
        assert_eq!(run(), run(), "the same checksums every tick");
    }

    /// An airplane ordered to a point inside its right turning circle turns away from it, no
    /// faster than 20° a second, until it can turn back toward it at no more than its class's
    /// angular speed; its yaw never changes faster than that in a tick, and it gets there.
    #[test]
    fn an_airplane_turns_no_tighter_than_its_limit() {
        let mut fixture = airfield(1.0);
        let mut world = fixture.world(5);
        let airplane = world.spawn(1, 7, 6.5, 6.5, None).unwrap();
        let index = world.index_of(airplane).unwrap();
        order(&mut world, airplane, (7, 6));
        let (mut away, mut toward, mut arrived) = (false, false, false);
        for _ in 0..1200 {
            let before = *world.unit(airplane).unwrap();
            let class = world.class_of(&before);
            let bank = steering(&world.placement(&before), class, [7.5, 6.5, before.z]);
            world.step();
            let after = world.units()[crate::map::index(index)];
            assert!(after.yaw_rate.abs() <= 1.0 + 1.0e-6, "the class's angular speed");
            let turned = wrap(after.yaw - before.yaw).abs();
            // The facing is read back through the engine's sine, cosine and arc tangent, whose
            // rounding adds up to about 1e-4 to a step.
            assert!(turned <= 1.0 * crate::units::TICK_SECONDS + 2.0e-4, "per tick");
            if bank == Bank::Toward {
                toward |= after.yaw_rate != 0.0;
            } else {
                assert!(after.yaw_rate.abs() <= TURN_AWAY_RATE_MAX, "turning away");
                away = true;
            }
            if after.tile() == (7, 6) && after.waypoints_left() == 0 {
                arrived = true;
                break;
            }
        }
        assert!(away && toward, "turned away, then back");
        assert!(arrived, "reached the point");
    }

    /// An airplane turning (physics action 1) with no target flies straight on; with one to its
    /// left it turns that way and keeps flying.
    #[test]
    fn a_turning_airplane_makes_for_its_target() {
        let flown = |aim: Option<(f32, f32)>| {
            let mut fixture = Fixture::sized(64);
            let class = &mut fixture.classes[1];
            class.unit_class = 3;
            (class.acceleration, class.maximum_velocity) = (1.0, 2.0);
            (class.angular_acceleration, class.maximum_angular_velocity) = (1.0, 1.0);
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 64.5, 64.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            (world.unit_mut(index).speed, world.unit_mut(index).yaw) = (2.0, 0.0);
            world.turning_flight(index, aim);
            world.units()[crate::map::index(index)]
        };
        let (on, toward) = (flown(None), flown(Some((44.5, 72.5))));
        assert!(on.yaw.abs() < 1.0e-3 && on.y > 64.5, "straight on: {}", on.yaw);
        assert!(toward.yaw > 1.0e-3 && toward.speed > 0.0, "to the left: {}", toward.yaw);
    }

    /// One that stands by its file's axes turns from those (0054ae62 copies the transformation),
    /// not from the facing it is known by, and has its own from then on.
    #[test]
    fn a_turning_airplane_starts_from_its_files_axes() {
        let mut fixture = Fixture::sized(64);
        let class = &mut fixture.classes[1];
        class.unit_class = 3;
        (class.acceleration, class.maximum_velocity) = (1.0, 2.0);
        (class.angular_acceleration, class.maximum_angular_velocity) = (1.0, 1.0);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 64.5, 64.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let flier = world.unit_mut(index);
        (flier.speed, flier.yaw, flier.kept_yaw) = (2.0, 0.7, Some(0.0));
        // A turn of 1.1 on the level.
        let (sine, cosine) = 1.1f32.sin_cos();
        let mut matrix = [0.0f32; 16];
        (matrix[0], matrix[1], matrix[4], matrix[5]) = (cosine, -sine, sine, cosine);
        (matrix[10], matrix[15]) = (1.0, 1.0);
        world.keep_file_axes(index, &matrix);
        assert!(world.unit(id).unwrap().file_rows().is_some(), "by the file's");
        world.turning_flight(index, None);
        let flown = world.unit(id).unwrap();
        assert!((flown.yaw - 1.1).abs() < 2.0e-3, "straight on along them: {}", flown.yaw);
        assert!(flown.x < 64.5 && flown.y > 64.5, "it moved so");
        assert_eq!((flown.kept_yaw, flown.file_axes), (None, None), "one facing now");
    }

    /// An air animal (unit class 28) flies as an airplane does: the straight line over the
    /// water, which the land model would not cross, to the goal's tile; and turning away from a
    /// point inside its turning circle it turns at its class's full angular speed, past the
    /// airplanes' 20° a second (`EEPMAirAnimal` slot 7, 00550f41).
    #[test]
    fn an_air_animal_flies_with_no_turn_away_limit() {
        let mut fixture = airfield(2.0);
        let bird = Class { unit_class: AIR_ANIMAL, ..fixture.classes[7] };
        fixture.classes.push(bird);
        let mut world = fixture.world(9);
        flood(&mut world, 5..=7);
        let eagle = world.spawn(1, 8, 5.5, 2.5, None).unwrap();
        order(&mut world, eagle, (5, 10));
        let mut wet = false;
        for _ in 0..200 {
            world.step();
            let (x, y) = world.unit(eagle).unwrap().tile();
            assert_eq!(x, 5, "the straight line");
            wet |= world.map().tile(x, y).unwrap().class == TILE_CLASS_DEEP_WATER;
        }
        let flown = *world.unit(eagle).unwrap();
        assert!(wet, "over the water: {flown:?}");
        assert_eq!(flown.tile(), (5, 10), "arrived: {flown:?}");
        let turner = world.spawn(1, 8, 2.5, 6.5, None).unwrap();
        order(&mut world, turner, (3, 6));
        let mut fastest = 0.0f32;
        for _ in 0..400 {
            world.step();
            let after = *world.unit(turner).unwrap();
            fastest = fastest.max(after.yaw_rate.abs());
            assert!(after.yaw_rate.abs() <= 1.0 + 1.0e-6, "the class's angular speed");
            assert!(after.speed <= 2.0, "the top speed");
        }
        // At its full rate the bird's turning circle is as tight as the one the point lies in,
        // so it keeps turning away round it, as the original's birds circle.
        assert!(fastest > TURN_AWAY_RATE_MAX, "past the airplanes' limit: {fastest}");
    }

    /// A ship ordered along a channel three rows wide sails to the goal over water only, and
    /// two runs of the same world agree tick for tick.
    #[test]
    fn a_ship_sails_across_water_deterministically() {
        let run = || {
            let mut fixture = fleet();
            let mut world = fixture.world(7);
            assert!(flood(&mut world, 5..=7) >= 15, "a channel");
            let ship = world.spawn(1, 5, 2.5, 6.5, None).unwrap();
            order(&mut world, ship, (9, 6));
            let mut sums = Vec::new();
            for _ in 0..200 {
                world.step();
                let unit = *world.unit(ship).unwrap();
                let (x, y) = unit.tile();
                let class = world.map().tile(x, y).unwrap().class;
                assert_eq!(class, TILE_CLASS_DEEP_WATER, "afloat at ({x}, {y})");
                sums.push(world.checksum());
            }
            assert_eq!(world.unit(ship).unwrap().tile(), (9, 6), "arrived");
            sums
        };
        assert_eq!(run(), run(), "the same checksums every tick");
    }

    /// A stopping ship (physics action 4, `EEPMNaval::UpdateStop` 00550008) coasts as a land
    /// unit does, slowing by `accel·dt` a tick along its facing, but through its static
    /// collision: toward a spit of land it slides along y first and counts the blocked time.
    #[test]
    fn a_stopping_ship_coasts_through_its_collision() {
        let mut fixture = fleet();
        fixture.classes[5].acceleration = 0.1;
        let mut world = fixture.world(7);
        flood(&mut world, 5..=7);
        let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw, unit.yaw_rate) = (0.4, 0.0, 0.0);
        let (accel, dt) = (world.class_of(&world.units()[index as usize]).acceleration, 0.05);
        world.coast(index);
        let unit = world.units()[index as usize];
        assert!(accel > 0.0, "a ship that brakes");
        assert_eq!(unit.speed, 0.4f32 - accel * dt, "slowed by accel·dt");
        assert!(unit.y > 6.5 && unit.x == 4.5, "drifted along its facing");
        assert_eq!(unit.blocked_ms, 16.5, "through the naval step");
        for _ in 0..200 {
            world.coast(index);
        }
        let unit = world.units()[index as usize];
        assert_eq!(unit.speed, 0.0, "stopped");
        let (x, y) = unit.tile();
        assert_eq!(world.map().tile(x, y).unwrap().class, TILE_CLASS_DEEP_WATER, "afloat");
    }

    /// A ship turning in place (physics action 1, `EEPMNaval::TurnTowardTarget` 0054ee13)
    /// drifts on along its facing at its braked speed through its static collision, where a
    /// land unit stays put; with no speed left it still asks the collision, which counts the
    /// blocked time.
    #[test]
    fn a_turning_ship_drifts_on() {
        let mut fixture = fleet();
        fixture.classes[5].acceleration = 0.1;
        let mut world = fixture.world(7);
        flood(&mut world, 5..=7);
        let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let unit = world.unit_mut(index);
        (unit.speed, unit.yaw, unit.action) = (0.4, 0.0, 1);
        unit.physics = crate::behavior::Physics::Turn;
        world.physics_action(index);
        let unit = world.units()[index as usize];
        assert!(unit.speed < 0.4, "braked");
        assert!(unit.y > 6.5, "drifted along its facing");
        assert_eq!(unit.blocked_ms, 16.5, "through the naval step");
        world.unit_mut(index).speed = 0.0;
        let before = world.units()[index as usize];
        world.physics_action(index);
        let after = world.units()[index as usize];
        assert_eq!((after.x, after.y), (before.x, before.y), "no speed, no drift");
        assert_eq!(after.blocked_ms, 33.0, "the collision is still asked");
    }

    /// At a shore, a ship's step slides the original's way: the step into land is refused,
    /// then its y part alone is tried before its x part; and every step not given up adds a
    /// third of the tick (16.5 ms) to the blocked time.
    #[test]
    fn a_ship_slides_along_the_shore() {
        let mut fixture = fleet();
        let mut world = fixture.world(7);
        flood(&mut world, 5..=7);
        assert!(world.map_mut().set_class(5, 7, 0), "a spit of land at (5, 7)");
        let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        // Diagonally onto the spit: the y part alone stays afloat, at (4, 7).
        let step = world.naval_step(index, (5.25, 7.25), (9, 6));
        assert_eq!(step, Step::At(4.5, 7.25), "slid along y first");
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 16.5);
        // Straight into the spit from (4, 7): the y part alone is no move at all, so the ship
        // stays where it is. The move to (4, 7) keeps the 16.5 ms as the second stamp and starts
        // the blocked time again (`EEUnit::SetTile` 00616f9d).
        world.relocate(index, 4.5, 7.5);
        let moved = world.units()[crate::map::index(index)];
        assert_eq!((moved.blocked_ms, moved.blocked_before_ms), (0.0, 16.5), "a new tile");
        let step = world.naval_step(index, (5.25, 7.5), (9, 6));
        assert_eq!(step, Step::At(4.5, 7.5), "stayed");
        // Open water: the step is taken, and still counts.
        let step = world.naval_step(index, (4.5, 6.75), (9, 6));
        assert_eq!(step, Step::At(4.5, 6.75), "afloat");
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 33.0, "two steps on it");
    }

    /// A ship's slide is the stepped point less the step, stored (00550300 edits the point in
    /// place), not where it stood: from x 3.5037 a step of 0.71 into land comes back to
    /// 3.5036998. Slid three times it stays at the last slide, untried.
    #[test]
    fn a_ship_slides_from_its_stepped_point() {
        let mut fixture = fleet();
        let mut world = fixture.world(7);
        flood(&mut world, 5..=7);
        assert!(world.map_mut().set_class(4, 6, 0), "land at (4, 6)");
        let start = 3.503_7_f32;
        let ship = world.spawn(1, 5, start, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let to = (start + 0.71, 6.5);
        let step = world.naval_step_along(index, (0.71, 0.0), to, (9, 6));
        let back = (X87::load(to.0) - 0.71).store();
        assert_ne!(back, start, "the sum and difference round away from the start");
        assert_eq!(step, Step::At(back, 6.5), "slid back to its own tile");
        // Land all round but its own tile, stepping diagonally: x − dx is refused, then
        // x + dx, y − dy, then x − dx is taken untried.
        for (x, y) in [(3, 5), (3, 7), (4, 5), (4, 7)] {
            assert!(world.map_mut().set_class(x, y, 0), "land");
        }
        let to = (4.2, 7.2);
        let step = world.naval_step_along(index, (0.7, 0.7), to, (9, 6));
        let x = (X87::load((X87::load(to.0) - 0.7).store()) + 0.7).store();
        let (x, y) = ((X87::load(x) - 0.7).store(), (X87::load(to.1) - 0.7).store());
        assert_eq!(step, Step::At(x, y), "the third slide");
    }

    /// A long step refused beyond the map's edge slides along `y` onto no tile, and the ship is
    /// left there (00550637's `x − dx` is only the first try's; 00550582 ends the walk). Off the
    /// map its steps onto no tile are undone, and a step onto the water brings it back.
    #[test]
    fn a_ship_slid_off_the_map_steps_back_onto_it() {
        let mut fixture = fleet();
        let mut world = fixture.world(7);
        let side = world.map().side();
        for at in 0..side * side {
            if world.map().tile(at % side, at / side).is_some() {
                assert!(world.map_mut().set_class(at % side, at / side, TILE_CLASS_DEEP_WATER));
            }
        }
        let (across, _) = world.map().dimensions();
        assert!(world.map().tile(0, 0).is_none(), "a diamond");
        // One tile inside the edge line of low sums, and three along it, on land.
        let (x, y) = ((0..across).find(|x| world.map().tile(*x, 5).is_some()).unwrap() + 1, 5);
        assert!(world.map_mut().set_class(x + 3, y - 3, 0), "land");
        let tile = |v: u32| f32::from(u16::try_from(v).unwrap()) + 0.5;
        let (from, to) = ((tile(x), tile(y)), (tile(x + 3), tile(y - 3)));
        let ship = world.spawn(1, 5, from.0, from.1, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let step = world.naval_step_along(index, (3.0, -3.0), to, (u16::MAX, u16::MAX));
        assert_eq!(step, Step::At(from.0, to.1), "slid along y, past the edge");
        assert!(world.grid_tile(step.point()).is_none(), "on no tile");
        world.set_tick_rate(2);
        world.relocate_on_grid(index, step.point());
        let off = world.units()[crate::map::index(index)];
        assert_eq!((off.x, off.y), (from.0, to.1), "left there");
        let step = world.naval_step_along(index, (-1.0, 0.0), (off.x - 1.0, off.y), (0, 0));
        assert_eq!(step, Step::At(off.x, off.y), "undone onto no tile");
        let back = (off.x, off.y + 3.0);
        let step = world.naval_step_along(index, (0.0, 3.0), back, (0, 0));
        assert_eq!(step, Step::At(back.0, back.1), "back onto the water");
    }

    /// An object on the next waypoint's tile gives the waypoint up: the object is the blocker,
    /// the order code 2, and the ship is moved back by the step, with no blocked time.
    #[test]
    fn a_ship_given_up_its_waypoint_steps_back() {
        let mut fixture = fleet();
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(7);
        flood(&mut world, 5..=7);
        let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
        let index = world.index_of(ship).unwrap();
        let hulk = world.spawn(1, 4, 5.5, 6.5, None).unwrap();
        world.map_mut().add_blocker((5, 6), 1, false);
        let step = world.naval_step_along(index, (0.75, 0.0), (5.25, 6.5), (5, 6));
        assert_eq!(step, Step::GivenUp((X87::load(5.25) - 0.75).store(), 6.5));
        let unit = world.units()[crate::map::index(index)];
        assert_eq!((unit.blocker, unit.order_code), (Some(hulk), 2), "named");
        assert_eq!(unit.blocked_ms, 0.0, "a give-up adds no time");
    }

    /// The water mode (`crate::water`) in the naval step: a ship of movement kind 2 starts in
    /// mode 3 and may not step onto a tile beside the shore (byte 10, row 7); standing beside
    /// one, PrepareToMove's mode from its tile (2) lets it along that row but not onto the shore
    /// (byte -10, row 8); standing on the shore, mode 0 lets it anywhere. The modes are hashed,
    /// and two runs of a voyage give the same checksums.
    #[test]
    fn a_ship_keeps_off_the_coast_by_its_water_mode() {
        use crate::water::{ANYWHERE, OFF_COAST, OFF_SHORE};
        let run = || {
            let mut fixture = fleet();
            fixture.classes[5].movement_kind = 2;
            let mut world = fixture.world(7);
            flood(&mut world, 3..=8);
            for x in 0..world.map().side() {
                for (y, value) in [(7, 10), (8, -10)] {
                    if world.map().tile(x, y).is_some() {
                        world.map_mut().set_value(x, y, value);
                    }
                }
            }
            let ship = world.spawn(1, 5, 4.5, 6.5, None).unwrap();
            let index = world.index_of(ship).unwrap();
            let mode = |world: &World<'_>| world.units()[crate::map::index(index)].water_mode;
            assert_eq!(mode(&world), OFF_COAST, "the class's own mode");
            let step = world.naval_step(index, (4.5, 7.25), (9, 6));
            assert_eq!(step, Step::At(4.5, 6.5), "kept off the tile beside the shore");
            let coasting = world.checksum();
            world.relocate(index, 4.5, 7.5);
            world.set_water_mode(index, true);
            assert_eq!(mode(&world), OFF_SHORE, "beside the shore, kind 2 takes mode 2");
            assert_ne!(world.checksum(), coasting, "the mode is hashed");
            assert_eq!(world.naval_step(index, (5.25, 7.5), (9, 6)), Step::At(5.25, 7.5));
            let step = world.naval_step(index, (5.25, 8.25), (9, 6));
            assert_eq!(step, Step::At(5.25, 7.5), "kept off the shore");
            world.relocate(index, 5.5, 8.5);
            world.set_water_mode(index, true);
            assert_eq!(mode(&world), ANYWHERE, "on the shore, anywhere");
            assert_eq!(world.naval_step(index, (6.25, 8.5), (9, 6)), Step::At(6.25, 8.5));
            world.relocate(index, 4.5, 5.5);
            order(&mut world, ship, (9, 5));
            let mut sums = Vec::new();
            for _ in 0..200 {
                world.step();
                sums.push(world.checksum());
            }
            sums
        };
        assert_eq!(run(), run(), "the same checksums every tick");
    }

    /// A walker cannot cross a channel; a helicopter flies over it, and over a building put in
    /// its way after it set out, which a ship or a walker would have to slide around.
    #[test]
    fn a_helicopter_flies_where_walkers_cannot() {
        let run = || {
            let mut fixture = fleet();
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(9);
            flood(&mut world, 5..=7);
            let walker = world.spawn(1, 1, 6.5, 3.5, None).unwrap();
            let flyer = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            order(&mut world, walker, (6, 9));
            order(&mut world, flyer, (5, 9));
            world.step();
            world.step();
            world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let mut over = false;
            for _ in 0..300 {
                world.step();
                let (x, y) = world.unit(flyer).unwrap().tile();
                over |= (4..=6).contains(&x) && (4..=6).contains(&y);
                assert!(world.unit(walker).unwrap().tile().1 < 5, "the walker stays ashore");
            }
            assert!(over, "flew over the building");
            assert_eq!(world.unit(flyer).unwrap().tile(), (5, 9), "across the channel");
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }
}
