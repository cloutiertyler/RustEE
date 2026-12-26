//! Airplanes' height (`notes/movement.md` 6.2): the heights their flight plans give each
//! waypoint, the cruise altitude they climb or descend to, and the pitch they take doing so.
//!
//! - **A waypoint's height** (`AddFlightWaypoint_0061d72c`). A flight plan asks for a height
//!   above the ground: the flight height (`class+0x418`) along the straight line, 0.75 of it at
//!   a takeoff's climb point, 0.5 and 0.15 of it on a landing's glide, and 0.1 on the runway.
//!   The waypoint keeps the lowest corner of the tile under it (`RTSTile+0x10`) plus that
//!   height, or the height alone over a tile whose lowest corner is below sea level.
//! - **The cruise altitude** (`EEUCAirplane::GetAltitudeAt` 005fb3b7) toward a point: the
//!   point's height above its tile's lowest corner (its whole height over the sea) is added to
//!   every vertex of the tiles in the way, and the highest sum, or the point's own height when
//!   that is higher, held to at most 12 (`DAT_00831650`), is the altitude. With no lower bound:
//!   a runway waypoint brings the airplane down to it. The tiles in the way depend on the
//!   steering order (`u+0x268`): turning toward the point, the tile line from the airplane's
//!   tile to the point's (`RasterizeTileLine_0063379d`, as the helicopter's); turning away
//!   (orders 0 and 1), every tile within the turning radius plus 2 (`DAT_00831658`) of the
//!   turning circle's centre (`FUN_00635288`), the radius `speed / angular speed` to the side
//!   the circle lies on in the airplane's shown frame.
//! - **The pitch** (`EEPhysicsModel::GetTargetPitch` 005481a6, which the airplane keeps): the
//!   current pitch is read back from the orientation, `UMArcCos(−sin pitch) − π/2`; at the
//!   waypoint it is kept with no rate, else the pitch controller (`UpdatePitch` 005480a2, as the
//!   helicopter's, `crate::flight`) steers it toward `UMArcCos(−(altitude − z)/d) − π/2`.
//!
//! The cruise altitude is set by the flight entries that lay a plan (Takeoff, HoldingPattern,
//! Land and RecalculateLanding, toward the top waypoint; Circle, around the airplane itself) and
//! afresh whenever the airplane, with a waypoint, changes tile (`MoveToPoint_005f0252`,
//! `CommitTransformation_005f043b`).

use crate::flight::floor_tile;
use crate::physics::Bank;
use crate::scalar::{HALF_PI, X87, sin};
use crate::units::Unit;
use crate::world::World;

/// The highest cruise altitude an airplane takes (`DAT_00831650`).
pub(crate) const CEILING: f32 = 12.0;
/// How far past its turning radius an airplane turning away looks for high ground
/// (`DAT_00831658`).
const TURN_MARGIN: f32 = 2.0;
/// The height of a takeoff's and a landing's waypoints on the runway (`DAT_0083165c`, 0.1).
pub(crate) const RUNWAY_HEIGHT: f32 = f32::from_bits(0x3dcc_cccd);
/// A takeoff's climb point's share of the flight height (`DAT_008257b0`).
pub(crate) const CLIMB_SHARE: f32 = 0.75;
/// A landing's glide point's share of the flight height (`DAT_00824ad0`).
pub(crate) const GLIDE_SHARE: f32 = 0.5;
/// A landing's approach point's share of the flight height (`DAT_00825504`, 0.15).
pub(crate) const APPROACH_SHARE: f32 = f32::from_bits(0x3e19_999a);

/// The widest disk the port looks over in a turn **[port: the original's has no bound]**.
const RADIUS_MAX: f32 = 256.0;

const _: () = assert!(CEILING > TURN_MARGIN && RUNWAY_HEIGHT > 0.0 && RUNWAY_HEIGHT < 0.11);
const _: () = assert!(APPROACH_SHARE < GLIDE_SHARE && GLIDE_SHARE < CLIMB_SHARE);

impl World<'_> {
    /// The height a flight plan gives a waypoint on `tile` asked `height` above the ground
    /// (`AddFlightWaypoint_0061d72c`): the tile's lowest corner plus the height, the sum stored,
    /// unless that corner is below sea level, when the height alone. A tile off the map answers
    /// with the corner of the map's nearest (`RTSMap::TileAtPosition_005185ca`).
    pub(crate) fn flight_waypoint_height(&self, tile: (u32, u32), height: f32) -> f32 {
        assert!(height.is_finite(), "a height");
        let on_map = crate::closest_tile::snapped(self.map(), (tile.0.into(), tile.1.into()));
        let lowest = on_map.map(|tile| self.map().lowest(tile.0, tile.1));
        let z = match lowest {
            Some(lowest) if lowest >= 0.0 => lowest + height,
            _ => height,
        };
        assert!(z.is_finite(), "a height");
        z
    }

    /// An airplane's cruise altitude toward `point` (`EEUCAirplane::GetAltitudeAt` 005fb3b7),
    /// steering by `order`; see the module's description.
    pub(crate) fn airplane_altitude(
        &self,
        unit: &Unit,
        point: (f32, f32, f32),
        order: Bank,
    ) -> f32 {
        let at = (floor_tile(point.0), floor_tile(point.1));
        let mut above = point.2;
        if self.map().tile(at.0, at.1).is_some() {
            let lowest = self.map().lowest(at.0, at.1);
            if 0.0 <= lowest {
                above = point.2 - lowest;
            }
        }
        let mut highest = point.2;
        let mut visit = |(x, y): (u32, u32)| {
            if self.map().tile(x, y).is_none() {
                return;
            }
            for corner in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                let lifted = self.map().vertex_height(corner.0, corner.1).unwrap_or(0.0) + above;
                if highest < lifted {
                    highest = lifted;
                }
            }
        };
        let turns = self.class_of(unit).maximum_angular_velocity > 0.0;
        if order == Bank::Toward || !turns {
            let from = (floor_tile(unit.x), floor_tile(unit.y));
            crate::flight::line_tiles(from, at, &mut visit);
        } else {
            let (centre, radius) = self.turning_circle(unit, order);
            // Tiles off the grid wrap as the original's unsigned tiles do, off the map.
            crate::triggers::tile_disk(centre, radius, &mut |(x, y)| {
                #[allow(clippy::cast_sign_loss, reason = "the original's unsigned tiles")]
                visit((x as u32, y as u32));
            });
        }
        let altitude = if CEILING < highest { CEILING } else { highest };
        assert!(altitude.is_finite(), "an altitude");
        assert!(altitude <= CEILING, "at most the ceiling");
        altitude
    }

    /// The circle an airplane turning away (`order` 0 or 1) flies round, and how far round its
    /// centre the cruise altitude looks (005fb4b2): the radius `r` is the top speed over the
    /// angular speed, stored; the centre is the position plus the shown orientation's x column
    /// times `r`, to the right for order 0 (`Bank::Right`) and the left for order 1, each part
    /// stored; the reach is `2 + r`.
    fn turning_circle(&self, unit: &Unit, order: Bank) -> ((f32, f32), f32) {
        let class = self.class_of(unit);
        assert!(order != Bank::Toward, "a turn away");
        assert!(class.maximum_angular_velocity > 0.0, "a class that turns");
        let radius = class.maximum_velocity / class.maximum_angular_velocity;
        let side = if order == Bank::Left { -radius } else { radius };
        let (pitch, roll) = crate::flight::shown_attitude(unit, class);
        let rows = crate::models::oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z]);
        let column = (rows[0], rows[4]);
        let centre = (
            unit.x + (X87::load(column.0) * side).store(),
            unit.y + (X87::load(column.1) * side).store(),
        );
        let reach = TURN_MARGIN + radius;
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a centre");
        assert!(reach >= TURN_MARGIN, "past the margin");
        // The data's radii are a few tiles; the bound keeps the disk's square finite.
        (centre, reach.min(RADIUS_MAX))
    }

    /// Takes airplane `index`'s cruise altitude afresh toward its top waypoint, steering by
    /// `order`, when it has one (`MoveToPoint_005f0252`, `CommitTransformation_005f043b`, and
    /// the flight entries that lay a plan).
    pub(crate) fn refresh_airplane_cruise(&mut self, index: u32, order: Bank) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if unit.held || unit.waypoints_left() == 0 {
            return;
        }
        let next = usize::from(unit.waypoint_next);
        let (x, y) = unit.waypoint_point(next);
        let point = (x, y, unit.waypoint_heights[next]);
        let altitude = self.airplane_altitude(&unit, point, order);
        self.unit_mut(index).attitude.altitude = altitude;
        assert!(altitude <= CEILING, "at most the ceiling");
    }

    /// Circle's entry (`EEUCAirplane::EnterAction` 005fbba0, case 0x3f0): the cruise altitude
    /// over the airplane's own position, round the circle its drawn way turns. One held off the
    /// map (a Time Warp's) stands at (-10000, -10000) in the original, over no tile, and takes
    /// its own height (005fc0f8).
    pub(crate) fn circle_cruise(&mut self, index: u32, order: Bank) {
        let mut unit = self.units()[crate::map::index(index)];
        if unit.held {
            (unit.x, unit.y) = (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP);
        }
        assert!(order != Bank::Toward, "a circle turns one way");
        let altitude = self.airplane_altitude(&unit, (unit.x, unit.y, unit.z), order);
        self.unit_mut(index).attitude.altitude = altitude;
        assert!(altitude <= CEILING, "at most the ceiling");
    }

    /// The first step of an airplane's flight (`EEPMAirplane::UpdateMovement` 0054aa2b and
    /// `TurnTowardTarget` 0054ae53): a carrier airplane (air traffic kind 2) takes the body
    /// scale its height before the step gives ([`low_scale`]); any other keeps its own.
    pub(crate) fn shrink_while_low(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        if class.air_traffic_kind != CARRIER_TRAFFIC {
            return;
        }
        let scale = low_scale(class.model_scale, class.flight.height, unit.z);
        self.unit_mut(index).scale = scale;
        assert!(scale <= class.model_scale || class.model_scale < 0.0, "never grown");
        assert!(!scale.is_nan() || unit.z.is_nan(), "a scale");
    }
}

/// The air traffic kind of the carriers and the airplanes they hold (`class+0x28`), whose bodies
/// shrink while low.
pub(crate) const CARRIER_TRAFFIC: i32 = 2;

/// A carrier airplane's body scale (`+0x174`) at height `z`, as the airplane's movements set it
/// before they step (0054aa2b, 0054ae53, the crash 0054b540 and the stop 0054bc24): below its
/// flight height (`class+0x418`) the stats' scale (`stats+0x98`) times `z / height · 0.5 + 0.5`
/// (`DAT_00824ad0`), on the stack and stored once, or times 0.5 below 0; at or above it, the
/// stats' scale whole. So a carrier fighter on its deck is drawn and struck at half its size.
pub(crate) fn low_scale(stats_scale: f32, flight_height: f32, z: f32) -> f32 {
    let scale = if z < flight_height {
        if 0.0 <= z {
            ((X87::load(z) / flight_height * 0.5 + 0.5) * stats_scale).store()
        } else {
            (X87::load(stats_scale) * 0.5).store()
        }
    } else {
        stats_scale
    };
    assert!(
        z < flight_height || z.is_nan() || scale.to_bits() == stats_scale.to_bits(),
        "whole above"
    );
    assert!(!(z < 0.0 && z < flight_height) || scale == stats_scale * 0.5, "half below the ground");
    scale
}

/// An airplane's new pitch and pitch rate (`EEPhysicsModel::GetTargetPitch` 005481a6): the
/// current pitch read back from the orientation's forward column (`UMArcCos(−sin pitch) − π/2`,
/// stored); `distance` 0 keeps it with no rate; otherwise the pitch controller, at `step`, steers
/// it toward the pitch at the point `target_z` high `distance` away from height `z`, with the
/// `turning` rates its getters answer (`Rates::turning`).
pub(crate) fn airplane_pitch(
    unit: &Unit,
    turning: (f32, f32),
    (z, target_z): (f32, f32),
    (distance, step): (f32, &crate::time::Step),
) -> (f32, f32) {
    let stands = (sin(unit.attitude.pitch), unit.attitude.pitch_rate);
    airplane_pitch_from(stands, turning, (z, target_z), (distance, step))
}

/// [`airplane_pitch`] from the height `up` of the forward column the airplane stands by (its
/// file's own, `crate::file_axes`, or its pitch's sine), at the pitch rate `pitch_rate`.
pub(crate) fn airplane_pitch_from(
    (up, pitch_rate): (f32, f32),
    turning: (f32, f32),
    (z, target_z): (f32, f32),
    (distance, step): (f32, &crate::time::Step),
) -> (f32, f32) {
    assert!(distance >= 0.0, "a distance");
    assert!(up.is_finite() && pitch_rate.is_finite(), "a pitch to start from");
    let current = (rts_engine::trig::arc_cos(-up) - HALF_PI).store();
    if distance <= 0.0 {
        return (current, 0.0);
    }
    let aim = crate::flight::target_pitch((target_z, z), distance);
    let (pitch, rate) = if turning.0 > 0.0 && turning.1 > 0.0 {
        crate::flight::pitch_turn((current, pitch_rate), turning, aim, step)
    } else {
        (aim, 0.0)
    };
    assert!(pitch.is_finite() && rate.is_finite(), "a pitch and a rate");
    assert!(current.abs() <= HALF_PI + 1.0e-5, "read back within a quarter turn");
    (pitch, rate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::Class;
    use crate::world::tests::Fixture;
    const STEP: crate::time::Step = crate::time::Step::STANDARD;

    /// The fixture with an airplane class (unit class 3) of flight height 1, top speed 2 and
    /// angular speed 1 (a turning radius of 2), and its class index.
    fn airfield() -> (Fixture, u16) {
        let mut fixture = Fixture::new();
        let airplane = Class {
            unit_class: 3,
            maximum_velocity: 2.0,
            acceleration: 1.0,
            angular_acceleration: 4.0,
            maximum_angular_velocity: 1.0,
            flight: crate::flight::Build { height: 1.0, ..crate::flight::Build::default() },
            ..fixture.classes[1]
        };
        fixture.classes.push(airplane);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        (fixture, class)
    }

    /// Raises the vertices of `rows` (every column) to `height`.
    fn ridge(world: &mut World<'_>, rows: core::ops::RangeInclusive<u32>, height: f32) {
        let side = world.map().side();
        for y in rows {
            for x in 0..=side {
                assert!(world.map_mut().restore_height(y * (side + 1) + x, height));
            }
        }
    }

    /// A waypoint keeps its tile's lowest corner plus the height asked for (005fb3b7's
    /// `AddFlightWaypoint_0061d72c`): on flat ground the height itself, on a raised tile the
    /// raise plus it.
    #[test]
    fn waypoint_heights_ride_on_the_ground() {
        let (mut fixture, _) = airfield();
        let mut world = fixture.world(5);
        assert_eq!(world.flight_waypoint_height((4, 4), 1.5), 1.5, "flat");
        ridge(&mut world, 6..=7, 3.0);
        assert_eq!(world.flight_waypoint_height((4, 6), 1.5), 4.5, "on the ridge");
        assert_eq!(world.flight_waypoint_height((4, 5), 1.5), 1.5, "its lowest corner is flat");
    }

    /// The cruise altitude toward a point adds the point's height above its ground to every
    /// vertex on the line, keeps the highest, is held to 12 and has no floor: toward a runway
    /// point 0.1 over flat ground it is 0.1, over a ridge of 3 it is 3.1, over one of 20 it is 12.
    #[test]
    fn the_cruise_altitude_has_a_ceiling_but_no_floor() {
        let (mut fixture, class) = airfield();
        let mut world = fixture.world(5);
        let plane = world.spawn(1, class, 4.5, 2.5, None).unwrap();
        let unit = *world.unit(plane).unwrap();
        let low = world.airplane_altitude(&unit, (4.5, 9.5, RUNWAY_HEIGHT), Bank::Toward);
        assert_eq!(low, RUNWAY_HEIGHT, "down to the runway");
        ridge(&mut world, 6..=7, 3.0);
        let over = world.airplane_altitude(&unit, (4.5, 9.5, RUNWAY_HEIGHT), Bank::Toward);
        assert_eq!(over, 3.0 + RUNWAY_HEIGHT, "over the ridge");
        ridge(&mut world, 6..=7, 20.0);
        let high = world.airplane_altitude(&unit, (4.5, 9.5, RUNWAY_HEIGHT), Bank::Toward);
        assert_eq!(high, CEILING, "held to the ceiling");
    }

    /// Turning away, the cruise altitude looks round the turning circle on the turn's side:
    /// facing +y (its right +x), a ridge of columns well to the right is seen turning right
    /// (order 0) and not turning left (order 1), nor along the line straight ahead.
    #[test]
    fn a_turn_away_looks_round_its_circle() {
        let (mut fixture, class) = airfield();
        let mut world = fixture.world(5);
        let side = world.map().side();
        for x in 10..=11 {
            for y in 0..=side {
                assert!(world.map_mut().restore_height(y * (side + 1) + x, 5.0));
            }
        }
        let plane = world.spawn(1, class, 6.5, 6.5, None).unwrap();
        let unit = *world.unit(plane).unwrap();
        let point = (6.5, 12.5, 1.0);
        assert_eq!(world.airplane_altitude(&unit, point, Bank::Right), 6.0, "the ridge plus 1");
        assert_eq!(world.airplane_altitude(&unit, point, Bank::Left), 1.0, "the left is flat");
        assert_eq!(world.airplane_altitude(&unit, point, Bank::Toward), 1.0, "ahead is flat");
    }

    /// Circle entered off the map takes the airplane's own height: the ridge under where it was
    /// lifted, which one on the map sees, is not under (-10000, -10000).
    #[test]
    fn circling_off_the_map_looks_at_no_tile() {
        let (mut fixture, class) = airfield();
        fixture.classes[usize::from(class)].maximum_angular_velocity = 0.5;
        let mut world = fixture.world(5);
        ridge(&mut world, 6..=7, 3.0);
        let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).z = 2.0;
        world.circle_cruise(index, Bank::Right);
        assert!(world.unit(id).unwrap().attitude.altitude > 2.0, "over the ridge");
        world.unit_mut(index).held = true;
        world.circle_cruise(index, Bank::Right);
        assert_eq!(world.unit(id).unwrap().attitude.altitude, 2.0, "its own height");
    }

    /// An air animal (unit class 28) takes the airplane's cruise altitude along the line to its
    /// waypoint (`EEUCAirAnimal::GetAltitudeAt` 005fa4d4: the same code, its ceiling and margin
    /// also 12 and 2), in its own step as the airplane does, not on the helicopters' tile
    /// change: over a ridge of 3, the ridge plus the waypoint's height above its ground.
    #[test]
    fn an_air_animal_looks_along_its_line() {
        let (mut fixture, _) = airfield();
        let bird = Class { unit_class: 28, ..fixture.classes[1] };
        fixture.classes.push(bird);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(5);
        ridge(&mut world, 6..=7, 3.0);
        let id = world.spawn(0, class, 4.5, 2.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let animal = world.unit_mut(index);
        (animal.waypoints[0], animal.waypoint_count, animal.waypoint_next) = ((4, 9), 1, 0);
        animal.waypoint_heights[0] = 0.5;
        world.refresh_cruise(index);
        assert_eq!(world.unit(id).unwrap().attitude.altitude, 0.0, "not on a tile change");
        world.refresh_airplane_cruise(index, Bank::Toward);
        assert_eq!(world.unit(id).unwrap().attitude.altitude, 3.5, "the ridge plus 0.5");
        world.unit_mut(index).waypoint_count = 0;
        world.unit_mut(index).attitude.altitude = 1.0;
        world.refresh_airplane_cruise(index, Bank::Toward);
        assert_eq!(world.unit(id).unwrap().attitude.altitude, 1.0, "no waypoint, no change");
    }

    /// A unit the class factory makes draws its bob phase once from the synchronized generator
    /// (`EEComplexUnit::Reset` with its draw), `u · 2π`, at tick 0 as later, and then
    /// Idle's two draws (`InitializeUnit`); one restored (a file's) does not draw.
    #[test]
    fn made_units_draw_their_bob_phase() {
        let (mut fixture, class) = airfield();
        let mut world = fixture.world(5);
        let before = world.random_state();
        world.spawn(1, class, 4.5, 4.5, None).unwrap();
        assert_eq!(world.random_state(), before, "restored: no draw");
        let before = world.random_state();
        world.spawn_made(1, class, (5.5, 4.5)).unwrap();
        let mut replay = rts_engine::random::Random::with_state(before);
        let _ = (replay.generate(), replay.generate(), replay.generate());
        assert_eq!(world.random_state(), replay.state(), "three draws");
        // The phase itself, from the same state.
        let mut again = rts_engine::random::Random::with_state(world.random_state());
        let expected = (again.quotient() * core::f32::consts::TAU).store();
        assert_eq!(world.draw_bob_phase(), expected, "the fraction times 2π");
    }

    /// Read back from the orientation, a level airplane's pitch is level, and a climbing one's
    /// is close to what it held, from the engine's tables.
    #[test]
    fn the_pitch_reads_back_from_the_orientation() {
        let level = Unit::default();
        assert_eq!(airplane_pitch(&level, (1.0, 1.0), (3.0, 3.0), (0.0, &STEP)), (0.0, 0.0));
        let mut climbing = Unit::default();
        climbing.attitude.pitch = 0.3;
        let (kept, rate) = airplane_pitch(&climbing, (1.0, 1.0), (3.0, 9.0), (0.0, &STEP));
        assert_eq!(rate, 0.0, "no rate at the waypoint");
        assert!((kept - 0.3).abs() < 1.0e-3, "read back as {kept}");
    }

    /// The first tick of a descent steers by what the airplane showed before it: a bomber that
    /// enters Descend with its nose down goes on showing it so until its next step, and turned
    /// nose up only by that step (0054aa2b, 0054b4ea). The numbers are those of 0300014b in
    /// NeoEE's game 7036, whose glide point lay behind it at the edge of the circle it cannot
    /// reach: nose down as Land leaves it the point is outside and NeoEE turned toward it after
    /// tick 16,822; nose up it would be inside, and the airplane would turn away a tick longer.
    #[test]
    fn a_descent_first_steers_by_the_pitch_last_shown() {
        use crate::behavior::aircraft::flight::{DESCEND, LAND};
        let (mut fixture, class) = airfield();
        let bomber = &mut fixture.classes[usize::from(class)];
        bomber.maximum_velocity = 0.9;
        bomber.maximum_angular_velocity = f32::from_bits(0x3e97_e9d9);
        let mut world = fixture.world(3);
        let id = world.spawn(0, class, 6.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let flier = world.unit_mut(index);
        (flier.x, flier.y) = (f32::from_bits(0x42ba_7ea9), f32::from_bits(0x4315_a5f6));
        (flier.z, flier.yaw) = (f32::from_bits(0x3fd1_a5de), f32::from_bits(0x3d81_de6a));
        flier.yaw_rate = f32::from_bits(0xbcd6_7751);
        flier.attitude.pitch = f32::from_bits(0xbd6e_a0e1);
        (flier.waypoint_next, flier.waypoint_count, flier.exact) = (0, 1, true);
        (flier.waypoint_points[0], flier.waypoint_heights[0]) = ((93.0, 143.609_22), 2.5);
        flier.action = LAND;
        let shown = |world: &World<'_>| {
            let unit = &world.units()[crate::map::index(index)];
            crate::flight::shown_attitude(unit, world.class_of(unit))
        };
        let before = shown(&world);
        assert_eq!(before.0, f32::from_bits(0xbd6e_a0e1), "nose down");
        world.hold_shown_pitch(index, DESCEND);
        world.unit_mut(index).action = DESCEND;
        assert_eq!(shown(&world), before, "still, until it steps");
        let steered = world.units()[crate::map::index(index)];
        assert_eq!(world.steering_order(&steered), Bank::Toward, "as NeoEE turned");
        let stepped = Unit { held_tilt: None, ..steered };
        assert_eq!(shown_pitch_of(&world, &stepped), f32::from_bits(0x3d6e_a0e1), "then nose up");
        assert_eq!(world.steering_order(&stepped), Bank::Right, "by which it would turn away");
        world.hold_shown_pitch(index, DESCEND);
        assert_eq!(shown(&world), before, "no change of action holds nothing new");
    }

    /// A speed upgrade changes the top turn rate the roll is a share of, but an airplane in a
    /// turn stays rolled as its last step left it, and a helicopter pitched and rolled so, until
    /// the next (NeoEE, battle 42 of the airfields after tick 6,906: it turned away where the
    /// port, rolled anew, turned toward). Another player's keeps what it shows anyway.
    #[test]
    fn a_speed_upgrade_rolls_no_airplane_before_its_step() {
        for helicopter in [false, true] {
            let (mut fixture, class) = airfield();
            let flier = &mut fixture.classes[usize::from(class)];
            if helicopter {
                flier.unit_class = 7;
            }
            (flier.maximum_velocity, flier.maximum_angular_velocity) = (1.1, 1.055_924_3);
            (flier.flight.bank, flier.flight.tilts_roll, flier.flight.tilts_pitch) =
                (1.0, true, true);
            let mut world = fixture.world(3);
            let id = world.spawn(1, class, 6.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let at = crate::map::index(index);
            let flier = world.unit_mut(index);
            (flier.speed, flier.yaw_rate, flier.attitude.pitch) = (1.1, 0.959_931_2, 0.2);
            let shown = |world: &World<'_>, held: bool| {
                let mut unit = world.units()[crate::map::index(index)];
                unit.held_tilt = unit.held_tilt.filter(|_| held);
                crate::flight::shown_attitude(&unit, world.class_of(&unit))
            };
            let before = shown(&world, true);
            assert!(before.1 != 0.0, "rolled in its turn");
            world.apply_level(1, class, crate::upgrades::SPEED);
            assert_eq!(shown(&world, true), before, "as its last step left it");
            assert!(shown(&world, false).1 < before.1, "its next is by the new rate");
            // Saved so, its transformation alone tells what it shows.
            let mut matrix = [0.0; 16];
            matrix[..12].copy_from_slice(&world.placement(&world.units()[at]));
            world.unit_mut(index).held_tilt = None;
            world.restore_flown_tilt(index, &matrix);
            let read = shown(&world, true);
            assert!((read.0 - before.0).abs() < 1.0e-3 && (read.1 - before.1).abs() < 1.0e-3);
            world.unit_mut(index).held_tilt = None;
            matrix[..12].copy_from_slice(&world.placement(&world.units()[at]));
            world.restore_flown_tilt(index, &matrix);
            assert_eq!(world.units()[at].held_tilt, None, "nothing held where the rates give it");
        }
    }

    fn shown_pitch_of(world: &World<'_>, unit: &Unit) -> f32 {
        crate::flight::shown_attitude(unit, world.class_of(unit)).0
    }

    /// A carrier airplane's scale (0054aa2b's first step): whole at or above its flight height,
    /// `z / height · 0.5 + 0.5` of the stats' scale below it, half below the ground.
    #[allow(clippy::cast_possible_truncation, reason = "the store to f32")]
    #[test]
    fn a_carrier_airplane_shrinks_while_low() {
        assert_eq!(low_scale(2.0, 1.0, 1.0), 2.0, "at the flight height");
        assert_eq!(low_scale(2.0, 1.0, 3.0), 2.0, "above it");
        assert_eq!(low_scale(2.0, 1.0, 0.5), 1.5, "halfway down");
        assert_eq!(low_scale(2.0, 4.0, 1.0), 1.25, "a quarter of the way up");
        assert_eq!(low_scale(2.0, 1.0, 0.0), 1.0, "on the deck");
        assert_eq!(low_scale(2.0, 1.0, -0.25), 1.0, "below the ground");
        // One rounding at the end, as the x87 stores it: 1.3·(1/3·0.5 + 0.5) in double.
        let once = ((1.0f64 / 3.0 * 0.5 + 0.5) * f64::from(1.3f32)) as f32;
        assert_eq!(low_scale(1.3, 3.0, 1.0), once, "stored once");
    }

    /// A unit made in play takes its class's model scale (`Initialize_005ed24b`); in flight a
    /// carrier airplane (air traffic kind 2) at half its flight height takes three quarters of
    /// it before its step, and an airplane of kind 1 keeps its own.
    #[test]
    fn the_flight_sets_a_carrier_airplanes_scale() {
        let (mut fixture, class) = airfield();
        fixture.classes[usize::from(class)].model_scale = 2.0;
        let carrier =
            Class { air_traffic_kind: CARRIER_TRAFFIC, ..fixture.classes[usize::from(class)] };
        fixture.classes.push(carrier);
        let fighter = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(5);
        let plain = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let carried = world.spawn(1, fighter, 6.5, 4.5, None).unwrap();
        assert_eq!(world.unit(carried).unwrap().scale, 2.0, "its class's scale when made");
        for id in [plain, carried] {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).z = 0.5;
            world.free_flight(index);
        }
        assert_eq!(world.unit(plain).unwrap().scale, 2.0, "kind 1 keeps its own");
        assert_eq!(world.unit(carried).unwrap().scale, 1.5, "kind 2 at half height");
    }

    /// Toward a point above, the pitch rate grows nose up from level.
    #[test]
    fn a_point_above_pitches_the_nose_up() {
        let (pitch, rate) = airplane_pitch(&Unit::default(), (1.0, 1.0), (1.0, 5.0), (4.0, &STEP));
        assert!(rate > 0.0 && pitch > 0.0, "nose up: {pitch}, {rate}");
        assert_eq!(rate, (X87::load(1.0) * STEP.seconds).store());
    }
}
