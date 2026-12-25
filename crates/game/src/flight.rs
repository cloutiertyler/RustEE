//! Flying units' height and attitude (`notes/movement.md` 6.2, 6.3, 6.5): the cruise altitude a
//! flier climbs or descends to, the pitch it takes doing so, the hover bob of a helicopter, and
//! the step along its full three-dimensional facing, so that a climb shortens its ground step.
//!
//! - **Cruise altitude** (`u+0x210`). A helicopter's is the highest terrain vertex under the
//!   tiles of the line from where it is to its next waypoint, plus its class's flight height,
//!   held to `[flight height, 12]` (`EEUCHelicopter::GetAltitudeAt` 0060440d; the transport and
//!   the priest take only the ceiling, 00604ec0 and 0060499f). It is set when
//!   the helicopter is made (`EEUCHelicopter::InitializeUnit` 006047ce, which also lifts it
//!   there) and again whenever a flier with a waypoint changes tile (`MoveToPoint_005f0252`,
//!   `CommitTransformation_005f043b`).
//! - **The helicopter's step** (`EEPMHelicopter::UpdateMovement` 0054c19d): the bob taken out,
//!   the 3D distance to the waypoint at the cruise altitude, the pitch toward it
//!   (`acos(−(altitude − z)/d) − π/2`) under the pitch controller (`EEPhysicsModel::UpdatePitch`
//!   005480a2), yaw and speed as on land, the step along the pitched facing, and the bob put
//!   back (`EEPMHelicopter::ApplyHoverBob` 0054c45c).

use crate::classes::Class;
use crate::motion::{NEAR, heading_error, turn_stopping};
use crate::scalar::{HALF_PI, PI, X87, atan2, cos, sin};
use crate::time::Step as TimeStep;
use crate::units::Unit;
use crate::world::World;
use db::generated::dbobjects::Row;

/// The unit classes whose class objects have the flying bit (`class+0x5d4 & 1`): airplanes
/// (3), helicopters (7), helicopter transports (17), helicopter priests (26) and the air
/// animals (28). Only their cruise altitude follows them from tile to tile.
pub const FLYING_UNIT_CLASSES: [i32; 5] = [3, 7, 17, 26, 28];
/// The air animals' unit class (`EEUCAirAnimal`).
const AIR_ANIMAL: i32 = 28;
const _: () = assert!(FLYING_UNIT_CLASSES[4] == AIR_ANIMAL, "air animals fly");
/// The highest cruise altitude a helicopter takes (`DAT_00831688`, 12).
const HOVER_CEILING: f32 = 12.0;
/// The unit classes whose altitude has no floor at the flight height: the helicopter transport
/// (17, 00604ec0) and the helicopter priest (26, 0060499f). Their ceilings, `DAT_00831690` and
/// `DAT_0083168c`, are 12 as the helicopter's is.
const UNFLOORED_HELICOPTERS: [i32; 2] = [17, 26];
const _: () = assert!(UNFLOORED_HELICOPTERS[0] == FLYING_UNIT_CLASSES[2]);
const _: () = assert!(UNFLOORED_HELICOPTERS[1] == FLYING_UNIT_CLASSES[3]);
/// The bob's phase on a unit reset without its draw (`EEComplexUnit::Reset` 005ecd26: 2π);
/// units made in play draw theirs (`World::draw_bob_phase`).
pub const BOB_PHASE_START: f32 = f32::from_bits(0x40c9_0fdb);
/// One turn (`DAT_00828018`), which a drawn phase spans.
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
const _: () = assert!(HOVER_CEILING > 0.0 && TWO_PI > PI);

/// The flight figures of a class.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Build {
    /// The height above the ground it flies at (`class+0x418`).
    pub height: f32,
    /// How far it bobs (`class+0x48c`): a ship's hull and a helicopter sink by up to this.
    pub bob: f32,
    /// How far it banks in a turn (`class+0x454`), shown only.
    pub bank: f32,
    /// How far a ship's hull pitches as it bobs, radians (`class+0x490`: dbobjects
    /// `bob_pitch_degrees` times one degree).
    pub bob_pitch: f32,
    /// Whether a helicopter shows a pitch with its speed and a roll with its turn (`class+0x5f3`
    /// and `+0x5f4`, dbobjects `tilts_with_terrain_pitch` and `tilts_with_terrain_roll`).
    pub tilts_pitch: bool,
    pub tilts_roll: bool,
}

/// One degree in radians as the class build multiplies by it (`DAT_00830798`).
const DEGREE: f32 = f32::from_bits(0x3c8e_fa35);

impl Build {
    /// A record's flight figures; a figure that is not finite reads as 0.
    pub fn of(row: &Row<'_>) -> Self {
        let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
        let build = Self {
            height: finite(row.altitude_acceleration_threshold()),
            bob: finite(row.bob_height()),
            bank: finite(row.bank_factor()),
            bob_pitch: finite(row.bob_pitch_degrees() * DEGREE),
            tilts_pitch: row.tilts_with_terrain_pitch(),
            tilts_roll: row.tilts_with_terrain_roll(),
        };
        assert!(build.height.is_finite() && build.bob.is_finite(), "finite figures");
        assert!(build.bank.is_finite(), "finite figures");
        build
    }
}

/// A flier's attitude: what the original keeps at `u+0x18c` (pitch), `u+0x180` (pitch rate),
/// `u+0x210` (cruise altitude) and `u+0x220` (bob phase).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Attitude {
    pub pitch: f32,
    pub pitch_rate: f32,
    pub altitude: f32,
    pub bob_phase: f32,
}

impl Attitude {
    /// Whether any of it is set: the checksum and saves skip a unit's attitude otherwise, so
    /// that games without fliers keep theirs.
    pub fn is_set(&self) -> bool {
        let fields = [self.pitch, self.pitch_rate, self.altitude, self.bob_phase];
        fields.iter().any(|value| value.to_bits() != 0)
    }

    /// Its four words, in the order saves and the checksum take them.
    pub fn words(&self) -> [u32; 4] {
        let words = [
            self.pitch.to_bits(),
            self.pitch_rate.to_bits(),
            self.altitude.to_bits(),
            self.bob_phase.to_bits(),
        ];
        assert_eq!(f32::from_bits(words[2]).to_bits(), self.altitude.to_bits());
        words
    }

    /// The attitude of `words`, `None` when one is not finite.
    pub fn from_words(words: [u32; 4]) -> Option<Self> {
        let [pitch, pitch_rate, altitude, bob_phase] = words.map(f32::from_bits);
        let finite = [pitch, pitch_rate, altitude, bob_phase].iter().all(|v| v.is_finite());
        finite.then_some(Self { pitch, pitch_rate, altitude, bob_phase })
    }
}

/// Whether a class of `unit_class` has the flying bit.
pub fn flies(unit_class: i32) -> bool {
    let flying = FLYING_UNIT_CLASSES.contains(&unit_class);
    assert!(!flying || unit_class > 0, "the flying kinds are positive");
    flying
}

/// The tile under a coordinate, as the original floors it (`ROUND`, then one less when the
/// rounding went up); negative coordinates wrap as its unsigned tiles do.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "the original's own")]
pub(crate) fn floor_tile(at: f32) -> u32 {
    assert!(at.is_finite(), "a coordinate");
    let rounded = crate::scalar::round_ties_even(at);
    let tile = if at < rounded as f32 { rounded - 1 } else { rounded };
    assert!(tile as f32 <= at, "at or below the coordinate");
    tile as u32
}

/// The longest major length a flier's altitude line spans in play: the largest map side, which no
/// line between two tiles of a map reaches (a tile just off the grid wraps as the original's
/// unsigned tiles do, reading back as a small negative).
const LINE_MAJOR_MAX: u32 = crate::map::SIDE_MAX;
/// The most tiles such a line lists.
const LINE_TILES_MAX: usize = rts_engine::tile_line::tiles_max(LINE_MAJOR_MAX) as usize;
/// The longest line walked at all. In a very long tick (the fastest speed at a rate of one tick
/// a second) an airplane's step alone is longer than a map.
const LONG_MAJOR_MAX: u32 = 8 * crate::map::SIDE_MAX;
/// The most tiles such a line lists.
const LONG_TILES_MAX: usize = rts_engine::tile_line::tiles_max(LONG_MAJOR_MAX) as usize;

/// The tiles of the line from tile `from` to tile `to` with its ends and corner tiles
/// (`RasterizeTileLine_0063379d` with arguments 5 and 6 set and clear,
/// `rts_engine::tile_line`), passed to `visit` from `from` toward `to`. The tiles are the
/// original's unsigned ones; the line's arithmetic reads them as signed, as the original's
/// does, and gives them back as they were. The original's list grows without a bound; a line over
/// [`LONG_MAJOR_MAX`] lists only its two ends here **[port]**.
pub(crate) fn line_tiles(from: (u32, u32), to: (u32, u32), visit: &mut impl FnMut((u32, u32))) {
    #[allow(clippy::cast_possible_wrap, reason = "the original's arithmetic on its tiles")]
    let signed = |(x, y): (u32, u32)| (x as i32, y as i32);
    let (start, end) = (signed(from), signed(to));
    let major = (end.0.wrapping_sub(start.0).unsigned_abs())
        .max(end.1.wrapping_sub(start.1).unsigned_abs());
    if major > LONG_MAJOR_MAX {
        visit(from);
        visit(to);
    } else if major > LINE_MAJOR_MAX {
        list_line::<LONG_TILES_MAX>(start, end, visit);
    } else {
        list_line::<LINE_TILES_MAX>(start, end, visit);
    }
}

/// The line's tiles through a list of room `ROOM`, a frame of its own so that only a long line
/// pays for the long list.
#[inline(never)]
fn list_line<const ROOM: usize>(
    start: (i32, i32),
    end: (i32, i32),
    visit: &mut impl FnMut((u32, u32)),
) {
    let mut tiles = [(0i32, 0i32); ROOM];
    let count = rts_engine::tile_line::tile_line(start, end, true, false, &mut tiles);
    assert!(count >= 2, "both ends listed");
    assert!(crate::map::index(count) <= ROOM, "room for the line");
    #[allow(clippy::cast_sign_loss, reason = "back to the original's unsigned tiles")]
    for &(x, y) in &tiles[..crate::map::index(count)] {
        visit((x as u32, y as u32));
    }
}

impl World<'_> {
    /// A helicopter's cruise altitude toward `point` (`EEUCHelicopter::GetAltitudeAt` 0060440d):
    /// from the point's own height, the highest of every vertex of each tile on the line from the
    /// unit's tile to the point's (`RasterizeTileLine_0063379d` with its ends and corners) plus
    /// the flight height, each sum stored, then held to at most 12 and at least the flight height.
    /// The helicopter transport's (`EEUCHelicopterTransport::GetAltitudeAt` 00604ec0) and the
    /// helicopter priest's (`EEUCHelicopterPriest::GetAltitudeAt` 0060499f) are the same line
    /// with only the ceiling (`DAT_00831690` and `DAT_0083168c`, both 12, read from the binary)
    /// and no floor: over a sea bed below 0 they fly lower than their flight height.
    pub(crate) fn hover_altitude(&self, unit: &Unit, point: (f32, f32, f32)) -> f32 {
        let height = self.class_of(unit).flight.height;
        let from = (floor_tile(unit.x), floor_tile(unit.y));
        let to = (floor_tile(point.0), floor_tile(point.1));
        let mut count = 0u32;
        let mut highest = point.2;
        line_tiles(from, to, &mut |(x, y)| {
            count += 1;
            if self.map().tile(x, y).is_none() {
                return;
            }
            for corner in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                let vertex = self.map().vertex_height(corner.0, corner.1).unwrap_or(0.0);
                let lifted = vertex + height;
                if highest < lifted {
                    highest = lifted;
                }
            }
        });
        let mut altitude = highest;
        if HOVER_CEILING <= altitude {
            altitude = HOVER_CEILING;
        }
        let floored = !UNFLOORED_HELICOPTERS.contains(&self.class_of(unit).unit_class);
        if floored && altitude <= height {
            altitude = height;
        }
        assert!(count > 0, "a line has its end tiles");
        assert!(altitude.is_finite(), "an altitude");
        altitude
    }

    /// A new helicopter rises to its cruise altitude over its own tile
    /// (`EEUCHelicopter::InitializeUnit` 006047ce, the helicopter transport's 00605277 and the
    /// helicopter priest's 00604d8c): its height and its cruise altitude both become that.
    pub(crate) fn lift_helicopter(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(crate::physics::model(self.class_of(&unit).unit_class) == Helicopter);
        let altitude = self.hover_altitude(&unit, (unit.x, unit.y, unit.z));
        let lifted = self.unit_mut(index);
        lifted.z = altitude;
        lifted.attitude.altitude = altitude;
        if lifted.attitude.bob_phase == 0.0 {
            lifted.attitude.bob_phase = BOB_PHASE_START;
        }
        assert!(altitude >= 0.0 || altitude.is_finite(), "an altitude");
    }

    /// A flier that changed tile with a waypoint ahead takes its cruise altitude toward that
    /// waypoint afresh (`MoveToPoint_005f0252`, `CommitTransformation_005f043b`: class slot 9,
    /// `GetAltitudeAt`), the waypoint's own height with it (`GetTopWaypoint_005ec69d` gives
    /// its three words): over a sea bed below 0 that holds a helicopter transport up.
    pub(crate) fn refresh_cruise(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        if unit.held || !flies(class.unit_class) || unit.waypoints_left() == 0 {
            return;
        }
        // Airplanes and air animals take theirs in their own step, steering by its order
        // (`crate::airplane`; an air animal's, `EEUCAirAnimal::GetAltitudeAt` 005fa4d4, is the
        // airplane's to the constant: the ceiling 12, `DAT_00831640`, and the margin 2,
        // `DAT_00831644`, read from the binary).
        if crate::physics::airborne(class.unit_class) {
            return;
        }
        assert!(crate::physics::model(class.unit_class) == Helicopter, "the rest hover");
        // The waypoint's point: a tile's centre, or the flight's exact end (`crate::hover`).
        let next = usize::from(unit.waypoint_next);
        let (px, py) = unit.waypoint_point(next);
        let altitude = self.hover_altitude(&unit, (px, py, unit.waypoint_heights[next]));
        self.unit_mut(index).attitude.altitude = altitude;
        assert!(altitude <= HOVER_CEILING, "at most the ceiling");
    }

    /// One tick of a helicopter's flight toward its next waypoint
    /// (`EEPMHelicopter::UpdateMovement` 0054c19d). Unlike a land unit's or a ship's step it runs
    /// with no waypoint left too (0054c2b5): the point it makes for is then where it is, so it
    /// brakes and drifts on along its facing, turning toward `UMArcTan2(−0, 0)`, π/2, and
    /// levelling, as in the ticks between its last waypoint and the action that stops it.
    pub(crate) fn hover_step(&mut self, index: u32) {
        self.bob(index, false);
        let mut unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        assert!(crate::physics::model(class.unit_class) == Helicopter, "helicopters only");
        let left = unit.waypoints_left();
        let target = if left > 0 {
            let (px, py) = unit.waypoint_point(usize::from(unit.waypoint_next));
            (px, py, unit.attitude.altitude)
        } else {
            (unit.x, unit.y, unit.z)
        };
        let heading = self.hover_heading(index);
        let root = distance((unit.x, unit.y, unit.z), target);
        let mut distance = root.store();
        let mut aim = 0.0;
        if root >= NEAR {
            aim = target_pitch((target.2, unit.z), distance);
        } else {
            // Within 0.05 the step starts from the waypoint, at the cruise altitude; the unit
            // itself moves once, when the step commits (0054c42a).
            distance = 0.0;
            (unit.x, unit.y, unit.z) = target;
        }
        let (dx, dy) = (target.0 - unit.x, target.1 - unit.y);
        // The getters' rates, a formation's while it keeps one (`crate::active_groups`).
        let turning = self.rates_of(&unit).turning();
        let instant = class.acceleration <= 0.0 || class.maximum_angular_velocity <= 0.0;
        // The yaw starts from the transformation's own (slot 7, `UpdateYaw` 005484d9, reads
        // `unit+0x130` at 00548545), which a stop may have turned on from the kept `+0x188`, and
        // the pitch from the kept `+0x18c`; put on its waypoint, it turns toward
        // `UMArcTan2(−0, 0)`, π/2 (0054c2ea).
        let error = heading_error(heading, atan2(-dx, dy));
        let (yaw, yaw_rate) = if instant {
            (if distance > 0.0 { heading + error } else { heading }, 0.0)
        } else {
            self.turn_at_yaw(&unit, heading, error)
        };
        let held = (unit.attitude.pitch, unit.attitude.pitch_rate);
        let time = *self.time_step();
        let (pitch, pitch_rate) =
            if instant { (aim, 0.0) } else { pitch_turn(held, turning, aim, &time) };
        let last = left < 2;
        let speed = if instant {
            self.top_speed_of(&unit).min(distance / time.seconds)
        } else {
            self.throttle(index, (error, yaw_rate), distance, last)
        };
        // The arrival reads the tile the unit still stands on (0054c425, before the commit).
        let arrived = self.hover_arrival(index, distance);
        let along = forward_offset((yaw, pitch), speed, time.seconds);
        let (x, y, z) = self.hover_clip((unit.x, unit.y, unit.z), along);
        // The tile's commit refreshes the cruise altitude from the new position.
        self.relocate(index, x, y);
        let flown = self.unit_mut(index);
        (flown.yaw, flown.yaw_rate, flown.speed, flown.arrived) = (yaw, yaw_rate, speed, arrived);
        flown.kept_yaw = None;
        (flown.z, flown.attitude.pitch, flown.attitude.pitch_rate) = (z, pitch, pitch_rate);
        // A scripted helicopter keeps its speed and coasts to a stop in its next physics
        // action (`EEPMHelicopter::UpdateStop`, `crate::hover`); an unscripted one stops here.
        if arrived && last && unit.action == 0 {
            flown.speed = 0.0;
        }
        self.bob(index, true);
        assert!(speed >= 0.0 && speed.is_finite(), "a speed");
        assert!(z.is_finite() && pitch.is_finite(), "a height and a pitch");
    }

    /// A new complex unit's bob phase (`EEComplexUnit::Reset` 005ece5a with its draw, as
    /// `Initialize_005ed24b` asks): the synchronized generator's fraction times 2π
    /// (`DAT_00828018`), on the stack, stored. Ships and helicopters bob from it; every other
    /// unit only makes the draw.
    pub(crate) fn draw_bob_phase(&mut self) -> f32 {
        // The quotient is multiplied unstored (`fmul dword` right after the call, 005ece60).
        let fraction = self.random_quotient();
        let phase = (fraction * TWO_PI).store();
        assert!((0.0..=TWO_PI).contains(&phase), "within a turn");
        assert!(fraction != 0.0f32 || phase == 0.0, "none from none");
        phase
    }

    /// The hover bob (`EEPMHelicopter::ApplyHoverBob` 0054c45c and its inverse
    /// `RemoveHoverBob` 0054d136): with `f = (sin(phase) + 1)·0.5`, the height loses
    /// `bob height · f`, after the phase has moved by the tick's milliseconds times π/2000 and
    /// wrapped past π (`crate::hull::bob_moved`); taking it out adds the same at the unmoved
    /// phase. Each new height is the sum on the stack, stored.
    pub(crate) fn bob(&mut self, index: u32, apply: bool) {
        let unit = self.units()[crate::map::index(index)];
        let amplitude = self.class_of(&unit).flight.bob;
        let held = unit.attitude.bob_phase;
        let (phase, sine) = if apply {
            crate::hull::bob_moved(held, self.time_step().milliseconds)
        } else {
            (held, sin(held))
        };
        let sink = X87::load(amplitude) * (X87::load(sine) + 1.0) * 0.5;
        let z = if apply { X87::load(unit.z) - sink } else { X87::load(unit.z) + sink };
        let bobbed = self.unit_mut(index);
        (bobbed.z, bobbed.attitude.bob_phase) = (z.store(), phase);
        // A new helicopter's phase is 2π until its first bob moves and wraps it.
        assert!(!apply || phase <= PI, "the phase wraps past π");
        assert!(bobbed.z.is_finite(), "a height");
    }
}

use crate::physics::Model::Helicopter;

/// `GE3DPoint::DistanceTo` (`lle` 10001d73) from `from` to `to`: each difference on the stack,
/// the squares summed x, then y, then z, and the double root returned unrounded.
pub(crate) fn distance(from: (f32, f32, f32), to: (f32, f32, f32)) -> X87 {
    let (dx, dy, dz) =
        (X87::load(from.0) - to.0, X87::load(from.1) - to.1, X87::load(from.2) - to.2);
    let root = (dx * dx + dy * dy + dz * dz).sqrt();
    assert!(root >= 0.0, "a length");
    assert!(root.double().is_finite(), "points on the map");
    root
}

/// The pitch toward a point at height `target_z` from height `z`, `distance` (stored) away:
/// `UMArcCos` of the negated quotient `−((target_z − z)/distance)`, the difference and the
/// quotient on the stack, stored as its argument, less π/2, stored (0054c2b4, 00548212).
pub(crate) fn target_pitch((target_z, z): (f32, f32), distance: f32) -> f32 {
    assert!(distance > 0.0, "a point apart");
    let cosine = (-((X87::load(target_z) - z) / distance)).store().clamp(-1.0, 1.0);
    let pitch = (rts_engine::trig::arc_cos(cosine) - HALF_PI).store();
    assert!(pitch.abs() <= HALF_PI + 1.0e-5, "at most straight up or down");
    assert!(target_z <= z || pitch >= 0.0, "nose up to climb");
    pitch
}

/// The pitch controller (`EEPhysicsModel::UpdatePitch` 005480a2): the error `aim − pitch`
/// stored; the turn's stopping test (`UpdateTurn` 0054880e) on the pitch rate decides between
/// speeding the rate toward the error, held to the top angular speed, and braking it by the
/// error's side to no further than 0; the new pitch is the rate times `dt` plus the old,
/// stored. Returns the new pitch and its rate, from the `current` pitch and its `rate`, with the
/// angular acceleration and top speed its getters answer ([`Rates::turning`]: the group's while
/// a formation keeps, `0054a504` and `0054a4e7`).
///
/// [`Rates::turning`]: crate::active_groups::Rates::turning
pub(crate) fn pitch_turn(
    (current, rate): (f32, f32),
    (accel, top): (f32, f32),
    aim: f32,
    step: &TimeStep,
) -> (f32, f32) {
    let dt = step.seconds;
    assert!(top >= 0.0 && accel > 0.0, "a turning class");
    let error = aim - current;
    let accelerate = turn_stopping(rate, accel, step) < error.abs();
    let change = X87::load(accel) * dt;
    let next = match (accelerate, error >= 0.0) {
        (true, true) => {
            let faster = change + rate;
            if faster > top { X87::load(top) } else { faster }
        }
        (true, false) => {
            let faster = X87::load(rate) - change;
            if faster < -top { X87::load(-top) } else { faster }
        }
        (false, true) => {
            let slower = X87::load(rate) - change;
            if slower >= 0.0 { slower } else { X87::load(0.0) }
        }
        (false, false) => {
            let slower = change + rate;
            if slower <= 0.0 { slower } else { X87::load(0.0) }
        }
    };
    let pitch = (next * dt + current).store();
    assert!(next.abs() <= top || next.abs() <= X87::load(rate).abs(), "within its rate");
    assert!(pitch.is_finite(), "a pitch");
    (pitch, next.store())
}

/// One tick's step along the facing `yaw`, `pitch` at `speed` from `at`
/// (`EEPMHelicopter::UpdateMovement` 0054c34f): the orientation's forward column
/// (`SetOrientationYPR`, `lle` 100472d3: `cos(pitch)·−sin(yaw)`, `cos(pitch)·cos(yaw)`, each
/// stored, and `sin(pitch)`), each times `speed·dt` stored, then added. Level, it is the land
/// step (`crate::physics::step_along`).
pub(crate) fn forward_step(
    at: (f32, f32, f32),
    (yaw, pitch): (f32, f32),
    speed: f32,
    dt: f32,
) -> (f32, f32, f32) {
    let (dx, dy, dz) = forward_offset((yaw, pitch), speed, dt);
    let point = (at.0 + dx, at.1 + dy, at.2 + dz);
    assert!(point.0.is_finite() && point.1.is_finite() && point.2.is_finite(), "a point");
    point
}

/// The step [`forward_step`] adds, each part stored: what the static collision
/// (`crate::edge_clip`) is given with the stepped point.
pub(crate) fn forward_offset((yaw, pitch): (f32, f32), speed: f32, dt: f32) -> (f32, f32, f32) {
    assert!(speed.is_finite() && pitch.is_finite(), "a speed and a pitch");
    let step = speed * dt;
    let level = cos(pitch);
    let (east, north, up) = (level * -sin(yaw), level * cos(yaw), sin(pitch));
    let offset = (east * step, north * step, up * step);
    assert!(offset.0.is_finite() && offset.2.is_finite(), "a step on numbers");
    offset
}

/// The yaw a flier's step or turn starts from: its kept orientation (`+0x188`, `+0x18c`; the
/// kept roll is always 0) set and read back (`UMArcTan2(−m01, m11)`). The kept yaw is the
/// unit's own unless a helicopter's stop turned it apart (`Unit::kept_yaw`, `crate::hover`).
pub(crate) fn kept_heading(unit: &Unit) -> f32 {
    let kept = unit.kept_yaw.unwrap_or(unit.yaw);
    let heading = crate::motion::pitched_heading(kept, unit.attitude.pitch);
    assert!(heading.is_finite(), "a heading");
    assert!(kept.is_finite(), "a kept yaw");
    heading
}

/// The dead band of a shown roll: a turn under a tenth of the top rate shows none
/// (`DAT_0082d078`).
const ROLL_DEAD_BAND: f32 = f32::from_bits(0x3dcc_ccd0);
/// The shown roll's scale past the dead band, 1/0.9 (`DAT_0082d074`).
const ROLL_SCALE: f32 = f32::from_bits(0x3f8e_38e4);
/// The steepest nose-up a descending airplane shows (`DAT_0082d068`, 15°).
const DESCENT_SHOWN_MAX: f32 = f32::from_bits(0x3e86_0a92);

/// The pitch and roll a flier shows (its transformation's, which the model is drawn with), from
/// what its step kept (slots 22 and 23 of its physics model, applied with `SetOrientationYPR`
/// at the end of the step). A helicopter (`EEPMHelicopter::GetShownPitch` 0054cacb and
/// `GetShownRoll` 0054caff) shows its pitch scaled by its speed over its top speed when its
/// class tilts with pitch, and a roll from its yaw rate when it tilts with roll. An airplane
/// (`EEPMAirplane::GetShownPitch` 0054b4ea, `GetShownRoll` 0055108f) shows its pitch, a
/// descent's nose-down shown nose-up to at most 15°, and always the roll. The roll is the yaw
/// rate over the top angular rate, less a tenth toward 0 (none inside it), times 1/0.9 and the
/// class's bank factor, on the stack, stored. A ship shows its hull bob's pitch (`crate::hull`)
/// and no roll. An air animal shows the airplane's: its model's slots 22 and 23 (0054a9df,
/// 0054a9f3) call the airplane's `GetShownPitch` and `GetShownRoll`. Anything else shows level.
pub fn shown_attitude(unit: &Unit, class: &Class) -> (f32, f32) {
    // A sea animal's slots 22 and 23 (00551039, 0055108f) are the airplane's, the descent's
    // cap aside (`DAT_0082d0d4`), which no sea animal's action meets (`crate::swimming`).
    let model = if class.unit_class == crate::physics::AIR_ANIMAL
        || crate::swimming::swims(class.unit_class)
    {
        crate::physics::Model::Airplane
    } else {
        crate::physics::model(class.unit_class)
    };
    // A falling helicopter shows the pitch and roll it died with (`crate::crash`).
    if let Some(held) = unit.fallen_attitude(class) {
        return held;
    }
    if !unit.alive && unit.physics == crate::behavior::physics::Physics::Crash {
        // A crashing airplane or bird shows the crash's pitch and roll
        // (`crate::airplane_crash`).
        if model == crate::physics::Model::Airplane {
            return (unit.attitude.pitch, crate::airplane_crash::crash_roll(unit));
        }
        assert!(model == Helicopter, "only helicopters and airplanes crash");
        return (unit.attitude.pitch, 0.0);
    }
    // A dying ship, submarine or sea animal shows the tip of its sinking (`crate::sinking`).
    if let Some(sunk) = crate::sinking::shown(unit, class) {
        return sunk;
    }
    // An airplane stopping keeps the transformation it last flew with (0054bf25).
    if let Some(held) = unit.held_tilt {
        return held;
    }
    let pitch = match model {
        Helicopter if class.flight.tilts_pitch && class.maximum_velocity != 0.0 => {
            (X87::load(unit.speed) / class.maximum_velocity * unit.attitude.pitch).store()
        }
        crate::physics::Model::Airplane => airplane_shown_pitch(unit),
        // A ship shows its hull's bob (`crate::hull`).
        crate::physics::Model::Naval => unit.attitude.pitch,
        _ => 0.0,
    };
    let rolls = match model {
        Helicopter => class.flight.tilts_roll,
        crate::physics::Model::Airplane => true,
        _ => false,
    };
    let roll = if rolls && class.maximum_angular_velocity != 0.0 {
        let share = X87::load(unit.yaw_rate) / class.maximum_angular_velocity;
        let kept = if unit.yaw_rate >= 0.0 {
            let past = share - ROLL_DEAD_BAND;
            if past >= 0.0 { past } else { X87::load(0.0) }
        } else {
            let past = share + ROLL_DEAD_BAND;
            if past <= 0.0 { past } else { X87::load(0.0) }
        };
        // The helicopter multiplies the bank factor first, the airplane the scale.
        let bank = class.flight.bank;
        let roll = if model == Helicopter {
            X87::load(bank) * kept * ROLL_SCALE
        } else {
            kept * ROLL_SCALE * bank
        };
        roll.store()
    } else {
        0.0
    };
    assert!(pitch.is_finite() && roll.is_finite(), "an attitude");
    assert!(model != Helicopter || class.flight.tilts_roll || roll == 0.0, "untilted, level");
    (pitch, roll)
}

/// The rotation `GETransformation::SetOrientationYPR` (`lle` 100472d3) makes of `yaw`, `pitch`
/// and `roll`, row by row: with `c`/`s` the engine's cosines and sines (`UMCos`, and `UMCos`
/// of π/2 less the angle), the rows `(cr·cy + sp·sy·sr, −cp·sy, −sr·cy + sp·sy·cr)`,
/// `(cr·sy − sp·cy·sr, cp·cy, −sr·sy − sp·cy·cr)` and `(sr·cp, sp, cr·cp)`. Level, it is the
/// turn about the vertical. For the view: what a flier's model is drawn with.
pub fn orientation(yaw: f32, pitch: f32, roll: f32) -> [f32; 9] {
    let (cy, sy, cp, sp) = (cos(yaw), sin(yaw), cos(pitch), sin(pitch));
    let (cr, sr) = (cos(roll), sin(roll));
    let (lean, back) = (sp * sy, -sp * cy);
    let rows = [
        cr * cy + lean * sr,
        cp * -sy,
        -sr * cy + lean * cr,
        cr * sy + back * sr,
        cp * cy,
        -sr * sy + back * cr,
        sr * cp,
        sp,
        cr * cp,
    ];
    assert!(rows.iter().all(|v| v.is_finite() && v.abs() <= crate::models::AXIS_MAX), "a rotation");
    assert!(pitch != 0.0 || roll != 0.0 || rows[8] == 1.0, "level turns about the vertical");
    rows
}

/// Whether `action` is one an airplane comes down in, showing its nose up (0054b4ea).
fn descends(action: u16) -> bool {
    use crate::behavior::aircraft::flight::{CONTINUE_TO_DESCEND, DESCEND};
    action == DESCEND || action == CONTINUE_TO_DESCEND
}

impl World<'_> {
    /// Unit `index` is about to enter action `next`: what an airplane or air animal shows stays
    /// as its last step left it. The original sets the shown pitch on the transformation at a
    /// step's end alone, by the action of that moment (0054aa2b, 0054b4ea), and the order it
    /// steers by next is measured in that transformation (005fd12f). The port reckons the pitch
    /// from the action where it is asked for, so a change into or out of a descent holds the old
    /// one in `Unit::held_tilt`, which the next step forgets ([`World::relocate`]).
    pub(crate) fn hold_shown_pitch(&mut self, index: u32, next: u16) {
        let unit = &self.units()[crate::map::index(index)];
        if descends(unit.action) != descends(next) && unit.attitude.pitch < 0.0 {
            self.hold_shown_attitude(index);
        }
        assert!(index < self.unit_count, "a unit of the table");
    }

    /// The top speed and turn rate of `owner`'s `class` are about to change (`SetSpeed` 00628051):
    /// each of its aircraft goes on showing the pitch and roll its last step gave it, by the old
    /// rates, until its next step. The original writes them on the transformation at a step's
    /// end alone (0054aa2b, 0054c3e4), and an airplane steers by that one (005fd12f); the port
    /// reckons them from the rates where they are asked for.
    pub(crate) fn hold_class_attitudes(&mut self, owner: u8, class: u16) {
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        let kind = *self.kind(owner, class);
        let flies = crate::physics::airborne(kind.unit_class)
            || crate::physics::model(kind.unit_class) == Helicopter;
        if !flies {
            return;
        }
        for index in 0..self.unit_count {
            let unit = &self.units()[crate::map::index(index)];
            let moves = unit.yaw_rate != 0.0 || unit.speed != 0.0;
            if unit.alive && moves && unit.owner == owner && unit.class == class {
                self.hold_shown_attitude(index);
                self.hold_shown(index);
            }
        }
        assert!(self.kind(owner, class).present == kind.present, "the class is as it was");
    }

    /// What the airplane or air animal at `index` shows is held as it is, until its next step.
    fn hold_shown_attitude(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        if unit.held_tilt.is_some() {
            return;
        }
        let class = *self.class_of(&unit);
        let airplane = crate::physics::model(class.unit_class) == crate::physics::Model::Airplane;
        if !airplane && !crate::physics::airborne(class.unit_class) {
            return;
        }
        let shown = shown_attitude(&unit, &class);
        assert!(shown.0.is_finite() && shown.1.is_finite(), "an attitude");
        self.unit_mut(index).held_tilt = Some(shown);
        assert_eq!(shown_attitude(&Unit { held_tilt: Some(shown), ..unit }, &class), shown);
    }

    /// Airplane `index` keeps the orientation `kept` (a yaw and a pitch, `+0x188` and `+0x18c`)
    /// for its next step to start from, while its transformation stays as its last step left it.
    /// The order it steers by next is measured in that one (005fd161).
    pub(crate) fn keep_orientation(&mut self, index: u32, kept: (f32, f32)) {
        assert!(kept.0.is_finite() && kept.1.is_finite(), "an orientation");
        self.hold_shown_attitude(index);
        let flier = self.unit_mut(index);
        flier.kept_yaw = Some(kept.0);
        flier.attitude.pitch = kept.1;
        assert!(flier.yaw.is_finite(), "the yaw it shows stays");
    }

    /// Airplane `index`'s step sets its transformation to the orientation it keeps (0054ab56).
    pub(crate) fn take_kept_orientation(&mut self, index: u32) {
        let flier = self.unit_mut(index);
        let Some(kept) = flier.kept_yaw.take() else { return };
        (flier.yaw, flier.held_tilt, flier.file_axes) = (kept, None, None);
        assert!(kept.is_finite(), "a yaw");
        assert!(flier.attitude.pitch.is_finite(), "a pitch");
    }
}

/// An airplane's shown pitch (`EEPMAirplane::GetShownPitch` 0054b4ea): its pitch, but nose
/// down while descending (`Descend`, `ContinueToDescend`) it shows nose up, at most 15°.
fn airplane_shown_pitch(unit: &Unit) -> f32 {
    let pitch = unit.attitude.pitch;
    let descending = descends(unit.action);
    let shown = if pitch < 0.0 && descending { (-pitch).min(DESCENT_SHOWN_MAX) } else { pitch };
    assert!(shown.is_finite(), "a pitch");
    assert!(!descending || shown >= 0.0 || pitch >= 0.0, "nose up");
    shown
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    const DT: f32 = TimeStep::STANDARD.seconds;

    /// An altitude line longer than a map is walked whole, as the original's growing list is:
    /// from (62, 111) to 502 tiles off the map's side (an airplane's step in a tick of tens of
    /// seconds) it starts with the tiles a shorter line of the same slope lists. Past eight
    /// maps only the ends are.
    #[test]
    fn a_line_longer_than_a_map_is_walked() {
        let walked = |to: (i32, i32)| {
            let mut tiles = std::vec::Vec::new();
            #[allow(clippy::cast_sign_loss, reason = "the original's unsigned tiles")]
            let end = (to.0 as u32, to.1 as u32);
            line_tiles((62, 111), end, &mut |tile| tiles.push(tile));
            tiles
        };
        let (long, short) = (walked((-538, 111)), walked((-38, 111)));
        assert_eq!((long.len(), short.len()), (601, 101), "a tile a step, and the start");
        assert_eq!(long[..100], short[..100], "the same tiles over the map");
        let sloped = walked((-502, 74));
        assert_eq!((sloped[0], sloped.len()), ((62, 111), 565 + 37), "a corner at each rise");
        assert_eq!(walked((-9000, 111)).len(), 2, "the ends");
    }

    /// Level, the step is the land step to the bit, and it leaves the height alone.
    #[test]
    fn a_level_step_is_the_land_step() {
        for turn in 0..400u16 {
            let yaw = f32::from(turn) * 0.0157 - 3.1;
            let at = (12.3, 40.7, 3.25);
            let (x, y, z) = forward_step(at, (yaw, 0.0), 1.7, DT);
            assert_eq!((x, y), crate::physics::step_along(at.0, at.1, yaw, 1.7, DT), "yaw {yaw}");
            assert_eq!(z, at.2, "level");
        }
    }

    /// Climbing, the ground step shrinks by the cosine of the pitch and the height grows by its
    /// sine, from the engine's tables.
    #[test]
    fn a_climb_trades_ground_for_height() {
        let at = (10.0, 10.0, 1.0);
        let (x, y, z) = forward_step(at, (0.0, 0.5), 2.0, DT);
        assert_eq!(x, at.0, "straight along +y");
        assert_eq!(y, at.1 + cos(0.5) * (2.0 * DT));
        assert_eq!(z, at.2 + sin(0.5) * (2.0 * DT));
        assert!(y - at.1 < 2.0 * DT, "shorter on the ground");
    }

    /// The pitch toward a point level is 0 and toward one above is nose up, as `asin(rise/d)`.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_target_pitch_is_the_climb_angle() {
        assert_eq!(target_pitch((4.0, 4.0), 3.0), 0.0);
        let up = target_pitch((5.0, 4.0), 2.0);
        assert!((up - core::f32::consts::FRAC_PI_6).abs() < 1.0e-3, "30 degrees, not {up}");
        assert!(target_pitch((3.0, 4.0), 2.0) < 0.0, "nose down to descend");
        // The difference is taken on the stack, not rounded first: 1e-8 above 1 stays apart.
        let (high, low) = (1.0f32 + f32::EPSILON, 1.0e-8f32);
        let rounded = target_pitch((high, low), 1.0);
        let cosine = (-((f64::from(high) - f64::from(low)) / 1.0)) as f32;
        let expected = (rts_engine::trig::arc_cos(cosine) - HALF_PI).store();
        assert_eq!(rounded, expected);
    }

    /// The 3D distance sums its squares from z down to x in double precision.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_distance_sums_from_z() {
        let (from, to) = ((1.1f32, 2.3f32, 0.7f32), (9.9f32, -4.1f32, 3.3f32));
        let d = |a: f32, b: f32| f64::from(a) - f64::from(b);
        let (dx, dy, dz) = (d(from.0, to.0), d(from.1, to.1), d(from.2, to.2));
        let expected = (dx * dx + dy * dy + dz * dz).sqrt();
        assert_eq!(distance(from, to).double(), expected);
        assert_eq!(distance(from, from).double(), 0.0);
    }

    /// The pitch controller speeds the rate toward the error, holds it to the angular speed,
    /// and brakes it near the aim without crossing 0; pitch then settles on the aim.
    #[test]
    fn the_pitch_settles_on_its_aim() {
        let turning = (2.0, 1.0);
        let mut unit = Unit::default();
        let aim = 0.4;
        for _ in 0..200 {
            let held = (unit.attitude.pitch, unit.attitude.pitch_rate);
            let (pitch, rate) = pitch_turn(held, turning, aim, &TimeStep::STANDARD);
            assert!(rate.abs() <= 1.0, "held to the angular speed");
            unit.attitude.pitch = pitch;
            unit.attitude.pitch_rate = rate;
        }
        assert!((unit.attitude.pitch - aim).abs() < 0.02, "settled at {}", unit.attitude.pitch);
        assert!(unit.attitude.pitch_rate.abs() < 0.2, "and nearly still");
    }

    /// Taking the bob out and putting it back at the same phase returns the height, and a tick
    /// moves the phase by π/2000 a millisecond, wrapping past π.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_bob_wraps_its_phase() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].flight.bob = 0.1;
        let mut world = fixture.world(3);
        let unit = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        world.unit_mut(index).attitude.bob_phase = BOB_PHASE_START;
        let start = world.units()[crate::map::index(index)].z;
        world.bob(index, true);
        let bobbed = world.units()[crate::map::index(index)];
        let rate = f64::from(f32::from_bits(0x3acd_e32f));
        let sum = f64::from(BOB_PHASE_START) + 50.0 * rate;
        let phase = (sum - f64::from(TWO_PI)) as f32;
        assert_eq!(bobbed.attitude.bob_phase, phase, "wrapped by one turn");
        assert!(bobbed.z < start, "it sinks");
        world.bob(index, false);
        let back = world.units()[crate::map::index(index)].z;
        assert!((back - start).abs() < 1.0e-6, "back where it was");
    }

    /// A helicopter ordered across a ridge (vertices of rows 6 and 7 at height 3, before the
    /// goal on row 9) starts at its
    /// flight height over flat ground, takes a cruise altitude above the ridge once its line to
    /// the waypoint crosses it, climbs nose up with a shorter ground step, and arrives; two runs
    /// give the same checksums tick for tick, and the attitude is in them.
    #[test]
    fn a_helicopter_climbs_over_a_ridge() {
        use crate::command::{Action, Command};
        let run = || {
            let mut fixture = crate::world::tests::Fixture::new();
            let helicopter = Class {
                unit_class: 7,
                passes: [true; crate::map::TILE_CLASS_COUNT],
                passes_trees: true,
                maximum_velocity: 1.0,
                acceleration: 2.0,
                angular_acceleration: 4.0,
                maximum_angular_velocity: 2.0,
                flight: Build { height: 1.0, ..Build::default() },
                ..fixture.classes[1]
            };
            fixture.classes.push(helicopter);
            let class = u16::try_from(fixture.classes.len() - 1).unwrap();
            let mut world = fixture.world(5);
            let side = world.map().side();
            for y in 6..=7 {
                for x in 0..=side {
                    assert!(world.map_mut().restore_height(y * (side + 1) + x, 3.0));
                }
            }
            let flier = world.spawn(1, class, 4.5, 2.5, None).unwrap();
            let start = *world.unit(flier).unwrap();
            assert_eq!((start.z, start.attitude.altitude), (1.0, 1.0), "its flight height");
            let tick = world.tick();
            let action = Action::Move { unit: flier, goal: (4, 9) };
            world.submit(Command { tick, player: 1, sequence: 0, action }).unwrap();
            let (mut climbed, mut sums) = (false, std::vec::Vec::new());
            for _ in 0..400 {
                world.step();
                let unit = *world.unit(flier).unwrap();
                climbed |= unit.attitude.pitch > 0.1 && unit.speed > 0.0;
                sums.push(world.checksum());
            }
            let flown = *world.unit(flier).unwrap();
            assert!(climbed, "nose up over the ridge");
            assert_eq!(flown.tile(), (4, 9), "arrived");
            assert!(flown.z >= 1.0, "still aloft");
            sums
        };
        assert_eq!(run(), run(), "the same checksums every tick");
    }

    /// Over a sea bed 2 below the water a helicopter keeps its flight height (1), as
    /// `EEUCHelicopter::GetAltitudeAt` 0060440d floors it, while a helicopter priest and a
    /// helicopter transport fly at the bed plus that height (-1): their `GetAltitudeAt`
    /// (0060499f, 00604ec0) take only the ceiling. Over a peak of 20 all three hold to 12. With a
    /// waypoint ahead, which carries the flight height, all three rise to it (005f0252).
    #[test]
    fn priests_and_transports_have_no_floor() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut classes = [0u16; 3];
        for (slot, unit_class) in classes.iter_mut().zip([7, 26, 17]) {
            let flier = Class {
                unit_class,
                flight: Build { height: 1.0, ..Build::default() },
                ..fixture.classes[1]
            };
            fixture.classes.push(flier);
            *slot = u16::try_from(fixture.classes.len() - 1).unwrap();
        }
        let mut world = fixture.world(5);
        let side = world.map().side();
        for at in 0..(side + 1) * (side + 1) {
            assert!(world.map_mut().restore_height(at, -2.0));
        }
        let altitudes = classes.map(|class| {
            let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
            let unit = *world.unit(id).unwrap();
            let peak = world.hover_altitude(&unit, (4.5, 4.5, 20.0));
            let index = world.index_of(id).unwrap();
            let mut path = crate::flight_path::FlightPath::EMPTY;
            path.add(&world, (6.5, 4.5), 1.0, false);
            world.lay_flight(index, &path);
            world.refresh_cruise(index);
            assert_eq!(world.units()[index as usize].attitude.altitude, 1.0, "its waypoint's");
            (unit.attitude.altitude, unit.z, peak)
        });
        assert_eq!(altitudes[0], (1.0, 1.0, 12.0), "the helicopter is floored");
        assert_eq!(altitudes[1], (-1.0, -1.0, 12.0), "the priest is not");
        assert_eq!(altitudes[2], (-1.0, -1.0, 12.0), "nor the transport");
    }

    /// Over a sea bed 2 below the water a transport on its way cruises at its waypoint's height,
    /// the flight height (`CommitTransformation_005f043b`: `GetNextWaypoint` 005ec69d, then
    /// `EEUCHelicopterTransport::GetAltitudeAt` 00604ec0 from that point's height), not at the
    /// bed plus it, where it was made.
    #[test]
    fn a_transport_over_the_sea_cruises_at_its_waypoint_s_height() {
        let mut fixture = crate::world::tests::Fixture::new();
        let transport = Class {
            unit_class: 17,
            flight: Build { height: 1.0, ..Build::default() },
            ..fixture.classes[1]
        };
        fixture.classes.push(transport);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(5);
        let side = world.map().side();
        for at in 0..(side + 1) * (side + 1) {
            assert!(world.map_mut().restore_height(at, -2.0));
        }
        let id = world.spawn(1, class, 4.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.unit(id).unwrap().attitude.altitude, -1.0, "made over the bed");
        let mut path = crate::flight_path::FlightPath::EMPTY;
        path.add(&world, (8.5, 4.5), 1.0, false);
        world.lay_flight(index, &path);
        // A tile of water adds nothing to the height (`AddFlightWaypoint_0061d72c`).
        world.unit_mut(index).waypoint_heights[0] = 1.0;
        world.refresh_cruise(index);
        assert_eq!(world.unit(id).unwrap().attitude.altitude, 1.0, "its waypoint's height");
    }
}
