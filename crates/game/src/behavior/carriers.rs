//! A carrier's airplanes leaving its deck and landing on it (`notes/actions.md` 11.1,
//! `notes/combat.md` 2.5.3): the launch, the take-off, the climb off the bow and the landing,
//! read from the disassembly of
//! `LaunchNextAirplane` (`FUN_0060147b`), `EEUCAirplane::LayCarrierTakeoff_005fcec6` and
//! `FUN_005fb29a`.
//!
//! - **The deck** **[sure]**. A carrier's deck points are its weapon mounts (`graphic+0x114 +
//!   4·animation`, the tags named `weapon_mount`) of its current animation (`+0x260`): mount 0
//!   is where an airplane stands to take off and mount 2 where its run ends. Each is the tag at
//!   the *airplane's* frame (`+0x178`, passed to `EETagPoint::GetPoint` 004d4ec4 against the
//!   carrier's models) through the carrier's transformation (`+0x130`) with its rotation times
//!   the carrier's stats' scale (`stats+0x98`, `FUN_004daa16`, each product stored). With no
//!   mounts in the animation, a deck point is the carrier's position at height 1.
//! - **The launch** (`FUN_0060147b`, a host whose class `+0x28` is not 1): the airplane takes
//!   the carrier's yaw (`GETransformation::ConvertToOrientation`, then `SetOrientationYPR(yaw,
//!   0, 0)`) at deck point 0, or without mounts at the carrier's tile plus half its size at the
//!   tile's lowest corner, and its body scale (`+0x174`) becomes its stats' scale times
//!   `z·0.5 / flight height + 0.5`, on the stack and stored once.
//! - **The take-off** (Takeoff's entry, case 1000, for an airplane whose class `+0x28` is not
//!   1; `005fcec6` with the action 1000): the airplane stops (`StopMoving` 005e9770), is put at
//!   deck point 0 and committed, and takes the body scale of its height there: the stats' scale
//!   times `z / flight height · 0.5 + 0.5` below the flight height (on the stack, stored once),
//!   whole at or above it, with no test of the air traffic kind and no branch below the ground
//!   (`notes/combat.md` 2.5.3). Then `FUN_005fb29a` stops it again and lays one waypoint, deck
//!   point 2 at its own height (`AddFlightWaypoint_0061d72c` asked to fall back). The entry
//!   then fills the flight time and takes the cruise altitude, as for an airport.
//! - **The climb** (ContinueToTaxi's entry, case 0x3eb, for an airplane of air traffic kind 2
//!   with its clearance `+0x336` set; `005fcec6` with any other action): stopped, the point 10
//!   ahead (`(0, 10, 0)`, `0x41200000`) of deck point 2 along the carrier's unscaled
//!   transformation moved to that point, at 0.7 of the flight height (`DAT_00825538`, the
//!   product stored), then the straight flight from it to the goal
//!   (`PlanFlightToGoalTarget_005fb8e7`). The entry goes on as Taxi's (physics action 0, not
//!   arrived); the reached waypoint is not popped.
//!
//! - **The landing** (Land and RecalculateLanding, cases 0x3f3 and 0x3fb, and Brake, 0x3f6:
//!   `FUN_005fcaa8`; AirtrafficControllerMoved, `FUN_005fe1ee`; `AirplaneHasLanded_0054352e`):
//!   the way in behind deck point 0 along the carrier, the deck and the carrier; under Brake the
//!   run to deck point 2 at the carrier's yaw; a landing laid again when the deck has moved more
//!   than 1 from the goal's point (`notes/actions.md` 11.1).
//! - **The carry** (`AirplaneMoveWithBase_0054b25a`, asked by `FUN_0054ba1e` at the start of the
//!   airplane's step 0054aa2b, read from the disassembly): an airplane of air traffic kind 2
//!   with its clearance, in Taxi or Brake, whose waypoint is no longer deck point 2 (at the
//!   carrier's frame, compared exactly), its carrier having moved, is put back on the deck: at
//!   the deck's start plus the run's length less what was left of it, along the carrier, with
//!   the carrier's orientation as `ConvertToOrientation` reads it back from the carrier's
//!   transformation (0054bbf9, into `+0x188..+0x190`): the yaw through the tables, and the pitch
//!   of the hull's bob, from both of which its step starts (0054ab56). Its run is laid again to
//!   deck point 2 at its own frame (`FUN_005fb29a`). On a new tile the commit takes the cruise
//!   altitude afresh before that, toward the old waypoint (005f043b). Without mounts nothing is
//!   done.
//!
//! **[port]**: the kind tests ask for kind 2 (the data's carriers and their airplanes) where the
//! original asks for anything but 1, since every airport and airplane in the data is of kind 1
//! or 2 and the tests' fixtures leave it 0; a frame past the carrier's model's last takes its
//! last (the original reads past the model's frames); a mount missing from an animation with
//! fewer than three takes the carrier's position at height 1; flights are laid on tiles, as
//! every flight in the port is (`crate::physics`).

use super::Target;
use super::aircraft::flight;
use crate::airplane::CARRIER_TRAFFIC;
use crate::flight_path::FlightPath;
use crate::scalar::X87;
use crate::turrets::apply;
use crate::units::Unit;
use crate::world::World;
use core::cmp::Ordering;
use rts_engine::transformation::convert_to_orientation;

/// The deck's mount an airplane takes off from, and the one its run ends at.
const DECK_START: u32 = 0;
const DECK_END: u32 = 2;
/// A deck point's height without the carrier's mounts (`fld1`).
const BARE_DECK_HEIGHT: f32 = 1.0;
/// How far past the deck's end the climb point lies along the carrier (`0x41200000`).
const CLIMB_AHEAD: f32 = 10.0;
/// The climb point's share of the flight height (`DAT_00825538`).
const CLIMB_SHARE: f32 = f32::from_bits(0x3f33_3333);
/// `DAT_00824ad0`.
const HALF: f32 = 0.5;
/// The rotation entries `FUN_004daa16` scales (the translation column is left).
const ROTATION: [usize; 9] = [0, 1, 2, 4, 5, 6, 8, 9, 10];

const _: () = assert!(CLIMB_SHARE > 0.69 && CLIMB_SHARE < 0.71);
const _: () = assert!(DECK_START < DECK_END);

/// An airplane's body scale as a carrier's launch sets it (`FUN_0060147b`): the stats' scale
/// times `z·0.5 / height + 0.5`, on the stack and stored once.
fn launch_scale(stats_scale: f32, flight_height: f32, z: f32) -> f32 {
    let scale = ((X87::load(z) * HALF / flight_height + HALF) * stats_scale).store();
    assert!(flight_height != 0.0 || !scale.is_finite() || z == 0.0, "a share of a height");
    let level = z == 0.0 && flight_height != 0.0;
    assert!(!level || scale.to_bits() == (stats_scale * HALF).to_bits(), "half on the water");
    scale
}

/// An airplane's body scale as the carrier's take-off sets it (`005fcec6`): below the flight
/// height the stats' scale times `z / height · 0.5 + 0.5`, on the stack and stored once; whole
/// at or above it. Unlike the flight's (`crate::airplane::low_scale`), no branch below 0.
fn takeoff_scale(stats_scale: f32, flight_height: f32, z: f32) -> f32 {
    let scale = if z < flight_height {
        ((X87::load(z) / flight_height * HALF + HALF) * stats_scale).store()
    } else {
        stats_scale
    };
    assert!(z < flight_height || scale.to_bits() == stats_scale.to_bits(), "whole above");
    assert!(!scale.is_nan() || z.is_nan() || stats_scale.is_nan(), "a scale");
    scale
}

/// Where an airplane at `place`, rolling toward the deck's `old` end, stands on a deck that
/// moved to `(start, end)` (0054b25a, `EEPMAirplane::OrientOnCarrier` 0054bb4d): as far along
/// the carrier's unscaled rotation from the deck's start as the run's length less what was left
/// of it (each distance `GE3DPoint::DistanceTo`, the first stored, the difference stored).
fn carried(
    rows: &[f32; 12],
    (start, end): ([f32; 3], [f32; 3]),
    (old, place): ([f32; 3], [f32; 3]),
) -> [f32; 3] {
    let of = |p: [f32; 3]| (p[0], p[1], p[2]);
    let left = crate::flight::distance(of(place), of(old)).store();
    let run = (crate::flight::distance(of(start), of(end)) - left).store();
    let mut placed = *rows;
    (placed[3], placed[7], placed[11]) = (start[0], start[1], start[2]);
    let point = apply(&placed, [0.0, run, 0.0], true);
    assert!(left >= 0.0, "a distance");
    assert!(point.iter().all(|v| v.is_finite()), "a place on the deck");
    point
}

impl World<'_> {
    /// Whether `unit`'s class flies from carriers (air traffic kind 2, `class+0x28`).
    pub(crate) fn carrier_based(&self, unit: &Unit) -> bool {
        let kind = self.class_of(unit).air_traffic_kind;
        assert!((0..=15).contains(&kind), "a kind the classes clamp");
        kind == CARRIER_TRAFFIC
    }

    /// Whether `carrier`'s current animation has weapon mounts, its deck's points.
    fn has_deck(&self, carrier: &Unit) -> bool {
        let count = self.graphic_of(carrier).map_or(0, |(table, graphic, _)| {
            table.mount_count(graphic, crate::models::model_animation(carrier))
        });
        assert!(count as usize <= crate::models::MOUNTS_PER_ANIMATION_MAX, "a bounded count");
        count > 0
    }

    /// Deck point `which` of `carrier` at an airplane's frame `frame` (the module's first
    /// item): the mount through the carrier's transformation scaled by its stats' scale; the
    /// carrier's position at height 1 without one.
    fn deck_point(&self, carrier: &Unit, frame: u16, which: u32) -> [f32; 3] {
        let mounted = self.graphic_of(carrier).and_then(|(table, graphic, _)| {
            let animation = crate::models::model_animation(carrier);
            let local = table.mount(graphic, animation, which, u32::from(frame))?;
            let scale = self.class_of(carrier).model_scale;
            let mut scaled = self.placement(carrier);
            for k in ROTATION {
                scaled[k] = (X87::load(scaled[k]) * scale).store();
            }
            Some(apply(&scaled, local, true))
        });
        let point = mounted.unwrap_or([carrier.x, carrier.y, BARE_DECK_HEIGHT]);
        assert!(point.iter().all(|v| v.is_finite()), "a deck point");
        assert!(which <= DECK_END, "one of the deck's points");
        point
    }

    /// The launch's placing of airplane `index` on carrier `host` (`FUN_0060147b`, the
    /// module's second item): its yaw and point, its body scale set.
    pub(super) fn deck_launch(&mut self, host: &Unit, index: u32) -> (f32, [f32; 3]) {
        let plane = self.units()[crate::map::index(index)];
        let point = if self.has_deck(host) {
            self.deck_point(host, plane.frame, DECK_START)
        } else {
            let half = X87::load_double(f64::from(self.class_of(host).tile_size)) * HALF;
            let (x, y) = self.anchor(host);
            let at = |tile: u32| (X87::load_double(f64::from(tile)) + half).store();
            [at(x), at(y), self.map().lowest(x, y)]
        };
        let class = *self.class_of(&plane);
        let scale = launch_scale(class.model_scale, class.flight.height, point[2]);
        self.unit_mut(index).scale = scale;
        assert!(point.iter().all(|v| v.is_finite()), "a point on the carrier");
        assert!(host.alive, "a carrier that launches");
        (convert_to_orientation(&self.placement(host)).0, point)
    }

    /// Takeoff's entry for airplane `index` on carrier `carrier` (the module's third item).
    pub(super) fn carrier_takeoff(&mut self, index: u32, carrier: u32) {
        let host = self.units()[crate::map::index(carrier)];
        let plane = self.units()[crate::map::index(index)];
        let start = self.deck_point(&host, plane.frame, DECK_START);
        let end = self.deck_point(&host, plane.frame, DECK_END);
        self.stop(index);
        let class = *self.class_of(&plane);
        let scale = takeoff_scale(class.model_scale, class.flight.height, start[2]);
        let flier = self.unit_mut(index);
        (flier.x, flier.y, flier.z, flier.scale) = (start[0], start[1], start[2], scale);
        self.moved(index);
        // `FUN_005fb29a`: stopped again, the run to the deck's end.
        self.lay_deck_run(index, end);
        let full = self.kind(plane.owner, plane.class).flight_milliseconds;
        let flier = self.unit_mut(index);
        (flier.airport, flier.flight_milliseconds, flier.bank) = (Some(host.id), full, 0);
        // Rearmed with the flight time (005fbba0, `crate::ammunition`).
        self.fill_ammunition(index);
        assert_eq!(self.units()[crate::map::index(index)].z, start[2], "on the deck");
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
    }

    /// Airplane `index`'s run to the deck's end (`FUN_005fb29a`, and Brake's): stopped, with
    /// one waypoint at the point itself (`AddFlightWaypoint_0061d72c`).
    fn lay_deck_run(&mut self, index: u32, end: [f32; 3]) {
        self.stop(index);
        let mut path = FlightPath::EMPTY;
        path.add(self, (end[0], end[1]), end[2], true);
        self.lay_flight(index, &path);
        let flier = self.unit_mut(index);
        assert_eq!(path.points().len(), 1, "one waypoint, the deck's end");
        assert!(flier.waypoints_left() == 1, "ahead of the airplane");
    }

    /// A carrier's airplane rolling on its deck (Taxi 1002 or Brake 1014, cleared) is carried
    /// along before its step when its carrier has moved (the module's item on the carry).
    pub(super) fn carry_on_deck(&mut self, index: u32) {
        let plane = self.units()[crate::map::index(index)];
        let rolls = matches!(plane.action, flight::TAXI | flight::BRAKE) && plane.cleared;
        if !rolls || !self.carrier_based(&plane) || plane.waypoints_left() == 0 {
            return;
        }
        let Some(at) = plane.airport.and_then(|id| self.index_of(id)) else { return };
        let host = self.units()[crate::map::index(at)];
        if !self.has_deck(&host) {
            return;
        }
        let end = self.deck_point(&host, host.frame, DECK_END);
        let next = usize::from(plane.waypoint_next);
        let (x, y) = plane.waypoint_point(next);
        let old = [x, y, plane.waypoint_heights[next]];
        if old == end {
            return;
        }
        let start = self.deck_point(&host, host.frame, DECK_START);
        let rows = self.placement(&host);
        let place = carried(&rows, (start, end), (old, [plane.x, plane.y, plane.z]));
        self.commit_on_deck(index, place, &rows);
        let run = self.deck_point(&host, plane.frame, DECK_END);
        self.lay_deck_run(index, run);
        assert!(self.units()[crate::map::index(index)].alive, "carried along alive");
        assert!(place[2].is_finite(), "on the deck");
    }

    /// Airplane `index` stands at `place` on the deck, facing with its carrier's transformation
    /// `rows` (0054bb4d): the commit (`CommitTransformation_005f043b`, through 0063854f) takes the
    /// cruise altitude afresh on a new tile of the map, toward the waypoint still laid, the deck's
    /// end before its carrier moved. The run laid next changes no altitude (`PushWaypoint`
    /// 005e8bac), so the step that follows climbs or dips toward this one.
    fn commit_on_deck(&mut self, index: u32, place: [f32; 3], rows: &[f32; 12]) {
        let stood = self.units()[crate::map::index(index)].tile();
        // However far that is: nothing compares it with where the airplane stood (0054bb4d), and
        // one whose carrier sailed on while it was not carried is brought back all at once.
        self.relocate_far(index, place[0], place[1]);
        self.unit_mut(index).z = place[2];
        self.face_with_deck(index, rows);
        let plane = self.units()[crate::map::index(index)];
        if plane.off_map.is_none() && plane.tile() != stood {
            self.refresh_airplane_cruise(index, crate::flight_order::stored(plane.bank));
        }
        assert!(plane.waypoints_left() > 0, "the old run still laid");
        assert!(plane.alive, "a living airplane");
    }

    /// Airplane `index` takes the orientation of its carrier's transformation `rows`, as
    /// `ConvertToOrientation` reads it back (0054bbf9, into `+0x188..+0x190`, the transformation
    /// committed with it): the yaw through the tables, seldom the carrier's own to the last bit,
    /// and the pitch of the hull's bob, both of which its next step starts from (0054ab56). The
    /// step leaves no roll (0054acae) and reads only the forward axis, which a roll does not
    /// reach, so none is kept.
    fn face_with_deck(&mut self, index: u32, rows: &[f32; 12]) {
        let (yaw, pitch, _) = convert_to_orientation(rows);
        let flier = self.unit_mut(index);
        (flier.yaw, flier.attitude.pitch) = (yaw, pitch);
        assert!(yaw.is_finite(), "a facing");
        assert!(pitch.abs() < 1.6, "no steeper than straight up");
    }

    /// Whether a Stop for unit `id` now would close the original. `EEMStopActiveGroup::Execute`
    /// (004bf2d7) empties an airplane's goals and lets its take-off go on, and the take-off plans
    /// its flight to the goal at the queue's front without asking whether there is one
    /// (`PlanFlightToGoalTarget_005fb8e7`, a read through null at 005fba34):
    ///
    /// - an airport's airplane in Takeoff (1000), whose entry the Stop runs again (005fbba0);
    /// - a carrier's, from Takeoff along its whole deck run (Taxi, 1002), as ContinueToTaxi
    ///   (1003) lays the climb at the deck's end (`005fcec6`), and in ContinueToTaxi itself.
    ///
    /// Helicopters never plan such a flight. A question for a person's click, before it is sent
    /// (`app::main`): the simulation never asks, and nothing here is changed.
    pub fn stop_closes_the_original(&self, id: u32) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        let class = self.class_of(unit);
        let airplane = crate::physics::model(class.unit_class) == crate::physics::Model::Airplane;
        let deck = self.carrier_based(unit) && unit.cleared;
        let leaves = match unit.action {
            flight::TAKEOFF => true,
            flight::TAXI | flight::CONTINUE_TO_TAXI => deck,
            _ => false,
        };
        let closes = airplane && unit.alive && !unit.held && leaves;
        assert!(!closes || airplane, "helicopters and birds never");
        assert!(!closes || !unit.held, "out of its airport");
        closes
    }

    /// ContinueToTaxi's entry for airplane `index` (the module's fourth item): with air traffic
    /// kind 2, its clearance and its carrier still standing, the climb off the bow, and `true`;
    /// otherwise nothing, and `false` (the entry pops the reached waypoint as for any other).
    pub(super) fn carrier_climb(&mut self, index: u32) -> bool {
        let plane = self.units()[crate::map::index(index)];
        if !self.carrier_based(&plane) || !plane.cleared {
            return false;
        }
        let host = plane.airport.and_then(|id| self.index_of(id));
        let Some(host) = host.map(|at| self.units()[crate::map::index(at)]) else { return false };
        if !host.alive {
            return false;
        }
        let end = self.deck_point(&host, plane.frame, DECK_END);
        let mut rows = self.placement(&host);
        (rows[3], rows[7], rows[11]) = (end[0], end[1], end[2]);
        let climb = apply(&rows, [0.0, CLIMB_AHEAD, 0.0], true);
        self.stop(index);
        let height = self.class_of(&plane).flight.height;
        let mut path = FlightPath::EMPTY;
        path.add(self, (climb[0], climb[1]), (X87::load(height) * CLIMB_SHARE).store(), true);
        let bound = self.pick_takeoff(index);
        if let Some(aim) = self.takeoff_aim(&bound) {
            path.straight(self, &plane, (climb, aim), true);
        }
        self.lay_flight(index, &path);
        let flier = self.unit_mut(index);
        (flier.arrived, flier.bank) = (false, 0);
        assert!(!path.points().is_empty(), "the climb point at least");
        assert!(plane.cleared, "a cleared airplane climbs");
        true
    }
}

/// The share of the way from the deck up to the flight height a landing's last glide point
/// takes (`DAT_008254e8`, 0.3).
const DECK_GLIDE_SHARE: f32 = f32::from_bits(0x3e99_999a);
/// How far a carrier's landing point may move before its airplanes lay the landing again: the
/// squared distance against 1.0 (`DAT_008254dc`).
const DECK_MOVED_SQUARED: f32 = 1.0;

impl World<'_> {
    /// Land's and RecalculateLanding's entries for a carrier's airplane (cases 0x3f3, 0x3fb with
    /// a class `+0x28` other than 1: `FUN_005fcaa8`, `land` for Land), read from the
    /// disassembly: stopped; with no mounts on the carrier's current animation, nothing more.
    /// Otherwise deck point 0 (the plane's frame, the carrier's transformation scaled) is where
    /// it lands, and the carrier's unscaled transformation moved there (`SetPosition`) lays the
    /// way in: `r` the top speed over the angular speed stored and rounded up, `step = 1.5·r`
    /// stored and `glide = step / UMTan(30°) + step` stored. When `(x − (deck.x − glide))² + (y −
    /// deck.y)²` (`dy²` first, unrounded) is at most `2.5·r`, first the straight flight to the
    /// deck point at 0.7 of the flight height (`DAT_00825538`), which becomes the start. Then,
    /// for Land or an airplane at or above the flight height, the straight flight to `glide`
    /// behind the deck along the carrier (`(0, −glide, 0)` through it) at the flight height.
    /// Then, for Land or an airplane not below `deck.z + (h − deck.z)·0.3` (unrounded), the
    /// point `step` behind at that height (stored). Then the deck point, and the carrier's own
    /// position. A location goal takes the deck point; any other goal gives way to one there, the
    /// goal queue cleared.
    pub(super) fn carrier_landing(&mut self, index: u32, land: bool) {
        let plane = self.units()[crate::map::index(index)];
        let Some(at) = self.own_airport(&plane) else { return self.stop(index) };
        let host = self.units()[crate::map::index(at)];
        self.stop(index);
        if !self.has_deck(&host) {
            return;
        }
        let deck = self.deck_point(&host, plane.frame, DECK_START);
        let mut rows = self.placement(&host);
        (rows[3], rows[7], rows[11]) = (deck[0], deck[1], deck[2]);
        let class = *self.class_of(&plane);
        let quotient =
            class.maximum_velocity / class.maximum_angular_velocity.max(f32::MIN_POSITIVE);
        #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
        let radius = crate::scalar::ceiling(quotient.clamp(0.0, 1.0e6)) as f32;
        let step = (X87::load(radius) * super::airports::GLIDE_STEP).store();
        let slope = X87::load(crate::scalar::sin(super::airports::GLIDE_SLOPE))
            / crate::scalar::cos(super::airports::GLIDE_SLOPE);
        let glide = (X87::load(step) / slope + step).store();
        let dx = X87::load(plane.x) - (X87::load(deck[0]) - glide);
        let dy = X87::load(plane.y) - deck[1];
        let near = dy * dy + dx * dx <= X87::load(radius) * super::airports::DETOUR_REACH;
        let height = class.flight.height;
        let mut path = FlightPath::EMPTY;
        let mut from = [plane.x, plane.y, plane.z];
        if near {
            let over = [deck[0], deck[1], (X87::load(height) * CLIMB_SHARE).store()];
            path.straight(self, &plane, (from, over), true);
            from = over;
        }
        if land || !matches!(height.partial_cmp(&plane.z), Some(Ordering::Greater)) {
            let behind = apply(&rows, [0.0, -glide, 0.0], true);
            path.straight(self, &plane, (from, [behind[0], behind[1], height]), true);
        }
        let low = (X87::load(height) - deck[2]) * DECK_GLIDE_SHARE + deck[2];
        if land || !matches!(low.partial_cmp(&plane.z), Some(Ordering::Greater)) {
            let behind = apply(&rows, [0.0, -step, 0.0], true);
            path.add(self, (behind[0], behind[1]), low.store(), true);
        }
        path.add(self, (deck[0], deck[1]), deck[2], true);
        path.add(self, (host.x, host.y), host.z, true);
        self.lay_flight(index, &path);
        self.land_on_deck(index, deck);
        // Both landing entries end by taking the cruise altitude (005fbf5a to 005fc20e); Brake's
        // does not (005fbc49, 005fc29f), and keeps the altitude it came down by.
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
        assert!(path.points().len() >= 2, "the deck and the carrier at least");
        assert!(glide >= step, "the glide reaches past the step");
    }

    /// Brake's entry for a carrier's airplane (case 0x3f6 with a class `+0x28` of 2:
    /// `FUN_005fcaa8` under Brake): stopped; with mounts, one waypoint at deck point 2, the
    /// airplane takes the carrier's orientation (`ConvertToOrientation` into `+0x188..+0x190`, at
    /// 005fce26), and its goal the deck's end as for a landing. The entry takes no cruise altitude
    /// (005fbc49 goes on to 005fc29f, past the landings' 005fc1f2): the airplane keeps its own.
    pub(super) fn carrier_brake(&mut self, index: u32) {
        let plane = self.units()[crate::map::index(index)];
        let Some(at) = self.own_airport(&plane) else { return self.stop(index) };
        let host = self.units()[crate::map::index(at)];
        self.stop(index);
        if !self.has_deck(&host) {
            return;
        }
        let end = self.deck_point(&host, plane.frame, DECK_END);
        self.lay_deck_run(index, end);
        // Into the orientation it keeps alone (005fce2f): its transformation stays as it flew
        // until the step, and the order of this very tick's turn is chosen before that.
        let (yaw, pitch, _) = convert_to_orientation(&self.placement(&host));
        self.keep_orientation(index, (yaw, pitch));
        self.land_on_deck(index, end);
        assert!(self.units()[crate::map::index(index)].kept_yaw.is_some(), "a facing kept");
    }

    /// The landing's goal (`005fcaa8`'s end): a location goal (`EEUGLocation`, by
    /// `__RTDynamicCast`) takes `point` as its own (`+0x20..+0x28`); any other is replaced by a
    /// location goal there (`FUN_00614d47`), the queue cleared first (`FUN_005e9664(0)`).
    fn land_on_deck(&mut self, index: u32, point: [f32; 3]) {
        let unit = self.units()[crate::map::index(index)];
        let last = self.map().side() - 1;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        let nearest = |at: f32| (at.max(0.0) as u32).min(last);
        let tile = self.grid_tile((point[0], point[1]));
        let (x, y) = tile.unwrap_or((nearest(point[0]), nearest(point[1])));
        let (x, y) = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
        let exact = super::Point::exact(point[0], point[1], point[2]);
        if let Target::Location { facing, .. } = unit.goal.target {
            self.unit_mut(index).goal.target = Target::Location { x, y, point: exact, facing };
        } else {
            self.goals_clear(index);
            self.head_dropped(index);
            let facing = super::Facing::NONE;
            let target = Target::Location { x, y, point: exact, facing };
            self.unit_mut(index).goal = super::Goal { target, player: false, attempts: 0 };
        }
        let goal = self.units()[crate::map::index(index)].goal;
        assert!(matches!(goal.target, Target::Location { .. }), "a location goal");
        assert_eq!(goal.target.point_words().map(|w| w.2), Some(point[2].to_bits()), "its point");
    }

    /// AirtrafficControllerMoved (1007, `EEUCAirplane::EvaluateCondition` 005fe2d8 with
    /// `FUN_005fe1ee`): the airplane's airport is a carrier (class `+0x28` of 2) and its head
    /// goal a location goal whose point lies more than 1 from deck point 0 at the airplane's
    /// frame now (`GE3DPoint::DistanceToSquared`, `(dx² + dy²) + dz²` unrounded, against 1.0);
    /// a goal at a tile's centre has its point at height 0 **[port]**.
    pub(super) fn carrier_moved(&self, unit: &Unit) -> bool {
        let Some(at) = self.own_airport(unit) else { return false };
        let host = self.units()[crate::map::index(at)];
        if self.class_of(&host).air_traffic_kind != CARRIER_TRAFFIC {
            return false;
        }
        let Target::Location { x, y, point, .. } = unit.goal.target else { return false };
        let (gx, gy) = point.at((x, y));
        let gz = point.height().unwrap_or(0.0);
        let deck = self.deck_point(&host, unit.frame, DECK_START);
        let (dx, dy, dz) =
            (X87::load(deck[0]) - gx, X87::load(deck[1]) - gy, X87::load(deck[2]) - gz);
        let squared = dx * dx + dy * dy + dz * dz;
        assert!(squared >= 0.0, "a square");
        assert!(host.alive, "a serving carrier stands");
        squared > DECK_MOVED_SQUARED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An airplane two fifths along its run stays two fifths along when the deck moves and
    /// turns: a deck five long along +y moved to run along −x.
    #[test]
    fn an_airplane_is_carried_along_its_deck() {
        let quarter: [f32; 12] = [0.0, -1.0, 0.0, 9.0, 1.0, 0.0, 0.0, 9.0, 0.0, 0.0, 1.0, 0.0];
        let (start, end) = ([8.0, 4.0, 1.0], [3.0, 4.0, 1.0]);
        let (old, place) = ([2.0, 7.0, 1.0], [2.0, 4.0, 1.0]);
        let carried = carried(&quarter, (start, end), (old, place));
        assert_eq!(carried, [6.0, 4.0, 1.0], "two along the new deck");
    }

    /// The launch's scale halves `z` first; the take-off's divides first: from the
    /// disassembly's `fmul`, `fdivp` (0060147b) and `fdivp`, `fmul` (005fcec6), each summed with
    /// 0.5 and multiplied by the stats' scale on the stack, stored once.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the x87's stores, as f64 to f32")]
    fn the_launch_and_the_takeoff_scale_by_height() {
        let (scale, height) = (1.3f32, 7.0f32);
        let z = 0.9f32;
        let launch = ((f64::from(z) * 0.5 / f64::from(height) + 0.5) * f64::from(scale)) as f32;
        assert_eq!(launch_scale(scale, height, z).to_bits(), launch.to_bits());
        let takeoff = ((f64::from(z) / f64::from(height) * 0.5 + 0.5) * f64::from(scale)) as f32;
        assert_eq!(takeoff_scale(scale, height, z).to_bits(), takeoff.to_bits());
        assert_eq!(takeoff_scale(scale, height, height), scale, "whole at the flight height");
        // Below the ground the take-off still takes the share, which the flight does not.
        let low = ((f64::from(-0.5f32) / f64::from(height) * 0.5 + 0.5) * f64::from(scale)) as f32;
        assert_eq!(takeoff_scale(scale, height, -0.5).to_bits(), low.to_bits());
        assert_eq!(launch_scale(scale, height, 0.0), scale * 0.5, "half on the water");
    }

    /// A carrier (the test airport, air traffic kind 2) and its airplane, without models:
    /// scrambled, the airplane is launched at the carrier's yaw, put by Takeoff at the carrier's
    /// point at height 1 (a deck point with no mounts) at that height's body scale, with one
    /// waypoint, the deck's end, at height 1; once it reaches it, ContinueToTaxi lays the climb
    /// 10 ahead of it along the carrier (off the small map: its nearest tile) at 0.7 of the
    /// flight height, first in the new path.
    #[test]
    fn a_carriers_airplane_takes_off_along_its_deck() {
        use super::super::aircraft::tests::{land_one, until, with_airfield};
        use crate::command::{Action, Command};
        with_airfield(|world| {
            let (plane, carrier) = land_one(world);
            for class in [5u16, 6] {
                world.stats_mut(1, class).air_traffic_kind = CARRIER_TRAFFIC;
            }
            world.stats_mut(1, 5).flight.height = 4.0;
            let host = *world.unit(carrier).unwrap();
            let tile = crate::physics::waypoint(host.tile());
            let action = Action::Scramble { unit: plane, tile };
            world.submit(Command { tick: world.tick(), player: 1, sequence: 0, action }).unwrap();
            let launched = until(world, 10, |w| !w.unit(plane).unwrap().held);
            assert!(launched, "launched from the carrier");
            let unit = *world.unit(plane).unwrap();
            let class = *world.class_of(&unit);
            assert_eq!((unit.x, unit.y, unit.z), (host.x, host.y, BARE_DECK_HEIGHT), "on deck");
            assert_eq!(unit.yaw, host.yaw, "the carrier's yaw");
            let scale = takeoff_scale(class.model_scale, class.flight.height, BARE_DECK_HEIGHT);
            assert_eq!(unit.scale.to_bits(), scale.to_bits(), "the deck's scale");
            assert_eq!(unit.waypoint_count, 1, "the run to the deck's end");
            assert_eq!(unit.waypoints[0], tile, "the deck's end without mounts");
            assert_eq!(unit.airport, Some(carrier), "from its carrier");
            let taxied = until(world, 200, |w| w.unit(plane).unwrap().action != flight::TAKEOFF);
            assert!(taxied, "it runs");
            let climbing =
                until(world, 400, |w| w.unit(plane).unwrap().action == flight::CONTINUE_TO_TAXI);
            assert!(climbing, "it reached the deck's end");
            let unit = *world.unit(plane).unwrap();
            let mut rows = world.placement(&host);
            (rows[3], rows[7], rows[11]) = (host.x, host.y, BARE_DECK_HEIGHT);
            let climb = apply(&rows, [0.0, CLIMB_AHEAD, 0.0], true);
            // Past the test map's edge, where the point stays (`AddFlightWaypoint_0061d72c`).
            assert_eq!(unit.waypoint_points[0], (climb[0], climb[1]), "10 ahead of the carrier");
            assert_eq!(unit.waypoints[0], world.waypoint_tile((climb[0], climb[1])));
            assert!(unit.cleared, "still cleared on the deck");
            // With no goal the climb point is the whole path, at 0.7 of the flight height (the
            // flight back over the carrier starts on the clamped tile and so took it over).
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).goal = super::super::Goal::default();
            assert!(world.carrier_climb(index), "laid again");
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.waypoint_count, 1, "the climb point alone");
            let asked = (X87::load(class.flight.height) * CLIMB_SHARE).store();
            let (x, y) = (u32::from(unit.waypoints[0].0), u32::from(unit.waypoints[0].1));
            assert_eq!(unit.waypoint_heights[0], world.flight_waypoint_height((x, y), asked));
        });
    }

    /// The question a person's Stop asks before it is sent, tick by tick from the launch until the
    /// airplane flies on: of an airport's airplane, yes in Takeoff alone, one tick; of a
    /// carrier's, yes from Takeoff to the deck's end while it is cleared. Never of one inside, one
    /// flying, one that has left its carrier's queue or a unit there is not. Asking changes
    /// nothing.
    #[test]
    fn a_stop_closes_the_original_during_a_takeoff() {
        use super::super::aircraft::tests::{land_one, until, with_airfield};
        use crate::command::{Action, Command};
        for deck in [false, true] {
            with_airfield(|world| {
                let (plane, host) = land_one(world);
                if deck {
                    for class in [5u16, 6] {
                        world.stats_mut(1, class).air_traffic_kind = CARRIER_TRAFFIC;
                    }
                }
                assert!(!world.stop_closes_the_original(plane), "inside");
                assert!(!world.stop_closes_the_original(host), "no airplane");
                assert!(!world.stop_closes_the_original(0x0700_7777), "no unit");
                let tile = crate::physics::waypoint(world.unit(host).unwrap().tile());
                let action = Action::Scramble { unit: plane, tile };
                let command = Command { tick: world.tick(), player: 1, sequence: 0, action };
                world.submit(command).unwrap();
                assert!(until(world, 10, |w| !w.unit(plane).unwrap().held), "launched");
                let (mut took_off, mut taxied, mut climbed) = (0, 0, false);
                for _ in 0..600 {
                    let unit = *world.unit(plane).unwrap();
                    let action = unit.action;
                    if action == flight::FLY {
                        break;
                    }
                    climbed |= action == flight::CONTINUE_TO_TAXI;
                    let before = world.checksum();
                    let closes = world.stop_closes_the_original(plane);
                    assert_eq!(world.checksum(), before, "only asked");
                    let takeoff = action == flight::TAKEOFF;
                    // Once the climb is laid the airplane keeps its clearance for the rest of its
                    // time there, and a Stop lays it again.
                    let runs = deck && (!climbed || unit.cleared);
                    assert_eq!(closes, takeoff || runs, "deck {deck}, action {action}");
                    took_off += u32::from(takeoff);
                    taxied += u32::from(action == flight::TAXI);
                    world.step();
                }
                assert_eq!(took_off, 1, "a tick in Takeoff");
                assert!(taxied >= 1, "a run after it, as long as this small field has: {taxied}");
                assert!(climbed, "and the deck's or the runway's end");
                assert_eq!(world.unit(plane).unwrap().action, flight::FLY, "it flies");
                assert!(!world.stop_closes_the_original(plane), "and may be stopped");
            });
        }
    }

    /// An airplane carried by its deck, or braking on it, takes the yaw and the pitch that
    /// `ConvertToOrientation` reads from the carrier's transformation, not the carrier's yaw
    /// alone (0054bbf9, 005fce26): from a matrix whose entries are all exact, a quarter turn
    /// pitched by the arc cosine of 0 less π/2, and from a bobbing hull's, its pitch. Deathmatch
    /// 1302's F-14 ran its deck level, and its x left NeoEE's after 21,823.
    #[test]
    fn an_airplane_faces_with_its_deck() {
        use super::super::aircraft::tests::{land_one, with_airfield};
        with_airfield(|world| {
            let (plane, _) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let quarter = [0.0, -1.0, 0.0, 9.0, 1.0, 0.0, 0.0, 9.0, 0.0, 0.0, 1.0, 0.0];
            world.unit_mut(index).attitude.pitch = 0.25;
            world.face_with_deck(index, &quarter);
            let unit = world.unit(plane).unwrap();
            assert!((unit.yaw - crate::scalar::HALF_PI).abs() < 1.0e-3, "a quarter turn");
            assert!(unit.attitude.pitch.abs() < 1.0e-3, "level, its own pitch gone");
            let (yaw, bob) = (2.5f32, 0.04f32);
            let rows = crate::models::oriented(yaw, bob, 0.0, [9.0, 9.0, 0.0]);
            world.face_with_deck(index, &rows);
            let unit = world.unit(plane).unwrap();
            let read = crate::scalar::atan2(rows[4], rows[0]);
            assert_eq!(unit.yaw.to_bits(), read.to_bits(), "the yaw read back");
            assert!((unit.attitude.pitch - bob).abs() < 1.0e-3, "the hull's bob");
            assert!(unit.attitude.pitch > 0.0, "of its sign");
        });
    }

    /// Carried onto another tile, an airplane takes its cruise altitude afresh toward the waypoint
    /// it had (005f043b compares the tiles about `SetTile` and asks `EEUCAirplane::GetAltitudeAt`,
    /// 005fb3b7); within its tile it keeps the one it had. On level ground at 0 the altitude
    /// is the waypoint's height. Clash's carrier battle 2: 01000041 dipped on every other step of
    /// its deck from tick 604, where NeoEE's climbed.
    #[test]
    fn a_carry_onto_another_tile_takes_the_altitude() {
        use super::super::aircraft::tests::{land_one, with_airfield};
        with_airfield(|world| {
            let (plane, _) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let unit = world.unit_mut(index);
            (unit.held, unit.x, unit.y) = (false, 5.25, 5.5);
            world.lay_deck_run(index, [9.5, 5.5, 2.5]);
            world.unit_mut(index).attitude.altitude = 9.0;
            let level = crate::models::oriented(0.0, 0.0, 0.0, [5.0, 5.0, 0.0]);
            world.commit_on_deck(index, [5.75, 5.5, 2.0], &level);
            assert_eq!(world.unit(plane).unwrap().attitude.altitude, 9.0, "the same tile");
            world.commit_on_deck(index, [6.25, 5.5, 2.0], &level);
            let unit = world.unit(plane).unwrap();
            assert_eq!(unit.attitude.altitude, 2.5, "the waypoint's height over level ground");
            assert_eq!((unit.x, unit.y, unit.z), (6.25, 5.5, 2.0), "at its place");
        });
    }

    /// PrepareToMove plans nothing for an airport, but a carrier (unit kind 15, 006012e9) asks
    /// for its path like any ship: NeoEE's sailed for a patrol point (fleet game 332, tick 4451)
    /// where the port's stood.
    #[test]
    fn a_carrier_sails_where_an_airport_stands() {
        use super::super::aircraft::tests::{land_one, with_airfield};
        use super::super::{Goal, action};
        for (kind, sails) in [(0, false), (crate::selection_orders::CARRIER_KIND, true)] {
            with_airfield(|world| {
                let (_, carrier) = land_one(world);
                let stats = world.stats_mut(1, 6);
                (stats.unit_kind, stats.maximum_velocity) = (kind, 0.5);
                let index = world.index_of(carrier).unwrap();
                let target = Target::location(9, 9);
                world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
                world.unit_mut(index).action = action::PREPARE_TO_MOVE;
                world.enter(index, action::PREPARE_TO_MOVE);
                let unit = world.unit(carrier).unwrap();
                assert_eq!(unit.waypoints_left() > 0, sails, "unit kind {kind}");
                assert_eq!(unit.goal.tried() > 0, sails, "an attempt is counted with a request");
            });
        }
    }

    /// An airplane on its take-off run whose carrier has gone tiles away is put on the deck where
    /// it now lies, however far (0054bb4d compares the place with none before it): as far along it
    /// as it was, seeing from there, its blocked time kept and started again. In directed battle
    /// 700000 (tick 532) one was brought back over 4 tiles and the port took it for a step.
    #[test]
    fn a_carrier_far_ahead_takes_its_airplane_along() {
        use crate::models::{ANIMATIONS, DEPTH_MAX, Graphic, Mount, Table};
        let points = [[0.0, -2.0, 1.0], [0.0, 0.0, 1.0], [0.0, 2.0, 1.0]];
        let file = super::super::moving_spot::tests::tags(&points, 1);
        let models = [model::Model::parse(&file).unwrap().0];
        let graphic = Graphic {
            base: 0,
            animations: [0; ANIMATIONS],
            mounts: [(0, 3); ANIMATIONS],
            ..Graphic::default()
        };
        let mounts = [0, 1, 2].map(|tag| Mount { path: [0; DEPTH_MAX], depth: 0, tag });
        let table = Table::new(&models, core::slice::from_ref(&graphic), &mounts);
        let mut fixture = crate::world::tests::Fixture::sized(32);
        (fixture.classes[1].unit_class, fixture.classes[1].line_of_sight) = (3, 2.0);
        (fixture.classes[1].air_traffic_kind, fixture.classes[1].graphic) = (CARRIER_TRAFFIC, -1);
        (fixture.classes[2].graphic, fixture.classes[2].model_scale) = (0, 1.0);
        let mut world = fixture.world(3);
        world.set_models(&table);
        // Another player's, so that only the airplane's sight counts for its owner.
        let carrier = world.spawn(0, 2, 32.5, 32.5, None).unwrap();
        let plane = world.spawn(1, 1, 32.5, 31.5, None).unwrap();
        let (at, index) = (world.index_of(carrier).unwrap(), world.index_of(plane).unwrap());
        world.unit_mut(at).yaw = 0.0;
        let host = *world.unit(carrier).unwrap();
        let end = world.deck_point(&host, 0, DECK_END);
        assert_eq!((end[0], end[1]), (32.5, 34.5), "the deck's end, 2 ahead");
        world.unit_mut(index).z = end[2];
        world.lay_deck_run(index, end);
        let flier = world.unit_mut(index);
        (flier.action, flier.cleared, flier.airport) = (flight::TAXI, true, Some(carrier));
        flier.blocked_ms = 75.0;
        // A counter of 1 is ground explored, and 2 or more is seen now.
        let seen = |world: &World<'_>, x: u32, y: u32| world.map().visibility(1, x, y) > 1;
        assert!(seen(&world, 32, 31) && !seen(&world, 38, 36), "it sees from where it stands");
        let ship = world.unit_mut(at);
        (ship.x, ship.y) = (38.5, 37.5);
        world.carry_on_deck(index);
        let carried = *world.unit(plane).unwrap();
        assert_eq!((carried.x, carried.y), (38.5, 36.5), "1 along the deck, as before");
        assert_eq!((carried.blocked_before_ms, carried.blocked_ms), (75.0, 0.0), "SetTile's");
        assert!(!seen(&world, 32, 31) && seen(&world, 38, 36), "and it sees from there");
        let run = carried.waypoint_point(usize::from(carried.waypoint_next));
        assert_eq!(run, (38.5, 39.5), "its run laid again to the deck's end");
    }

    /// A carrier's landing without the models: AirtrafficControllerMoved compares the head
    /// location goal's point with deck point 0 (the carrier's point at height 1 here) by the
    /// squared 3D distance against 1, and only for a carrier; Land stops the airplane and, with
    /// no mounts, lays nothing (`005fcaa8` returns); a carrier's airplane has landed in any
    /// action but Brake (`AirplaneHasLanded_0054352e`).
    #[test]
    fn a_carriers_landing_follows_its_deck() {
        use super::super::aircraft::tests::{land_one, with_airfield};
        with_airfield(|world| {
            let (plane, carrier) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let host = *world.unit(carrier).unwrap();
            let unit = world.unit_mut(index);
            (unit.held, unit.airport) = (false, Some(carrier));
            unit.goal.target = Target::Location {
                x: 0,
                y: 0,
                point: super::super::Point::exact(host.x, host.y, 1.0),
                facing: super::super::Facing::NONE,
            };
            let unit = *world.unit(plane).unwrap();
            assert!(!world.carrier_moved(&unit), "an airport, not a carrier");
            world.stats_mut(1, 6).air_traffic_kind = CARRIER_TRAFFIC;
            assert!(!world.carrier_moved(&unit), "on the deck point");
            let at = world.index_of(carrier).unwrap();
            world.unit_mut(at).x += 0.75;
            assert!(!world.carrier_moved(&unit), "0.75 away is within 1");
            world.unit_mut(at).y += 0.75;
            assert!(world.carrier_moved(&unit), "0.75 on both axes is past 1 squared");
            world.stats_mut(1, 5).air_traffic_kind = CARRIER_TRAFFIC;
            world.unit_mut(index).waypoint_count = 1;
            world.carrier_landing(index, true);
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.order, crate::units::Order::Idle, "stopped");
            assert_eq!(unit.waypoint_count, 0, "no mounts, no landing laid");
            assert!(world.has_landed(&unit), "not braking");
            world.unit_mut(index).action = flight::BRAKE;
            assert!(!world.has_landed(world.unit(plane).unwrap()), "braking on the deck");
        });
    }

    /// Brake's entry gives the airplane its carrier's orientation to step from (005fce2f, into
    /// `+0x188..+0x190`) and leaves its transformation (`+0x130`) as it flew, in which
    /// `ChooseSteeringOrder_005fd12f` measures the deck's end the same tick; the step then sets
    /// the one from the other (0054ab56). Theme 10's battle 19: at tick 3,564 NeoEE's 01000052
    /// braked under a turn away, at 20 degrees a second, and the port's steered toward.
    #[test]
    fn braking_steers_by_the_facing_it_flew_with() {
        with_a_deck(|world, [carrier, plane]| {
            world.unit_mut(carrier).yaw = 1.25;
            world.unit_mut(plane).yaw = 0.5;
            let flew = world.placement(&world.units()[crate::map::index(plane)]);
            world.carrier_brake(plane);
            let unit = world.units()[crate::map::index(plane)];
            assert_eq!(world.placement(&unit), flew, "the transformation stays");
            let deck = world.placement(&world.units()[crate::map::index(carrier)]);
            let kept = convert_to_orientation(&deck);
            assert_eq!(unit.kept_yaw, Some(kept.0), "the carrier's kept");
            world.take_kept_orientation(plane);
            let unit = world.units()[crate::map::index(plane)];
            assert_eq!((unit.yaw, unit.kept_yaw), (kept.0, None), "taken by the step");
            assert_eq!(unit.attitude.pitch, kept.1, "with its pitch");
        });
    }

    /// Runs `body` on a world with a carrier whose graphic has deck mounts and an airplane of
    /// its own braking beside it, at a cruise altitude of 9: their slots.
    fn with_a_deck(body: impl FnOnce(&mut World<'_>, [u32; 2])) {
        use crate::models::{ANIMATIONS, Graphic, Mount, Table};
        let file = super::super::moving_spot::tests::tagged(&[[0.0, 0.5, 2.0]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let (animations, mounts) = ([0; ANIMATIONS], [(0, 3); ANIMATIONS]);
        let graphics = [Graphic { base: 0, animations, mounts, ..Graphic::default() }];
        let mount = [Mount::default(); 3];
        let table = Table::new(&models, &graphics, &mount);
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes.iter_mut().for_each(|class| class.graphic = 9);
        let class = &mut fixture.classes[1];
        (class.graphic, class.model_scale, class.airport) = (0, 2.0, true);
        let mut world = fixture.world(7);
        world.set_models(&table);
        let slots = [(20.5, 20.5), (16.5, 20.5)].map(|(x, y)| {
            let id = world.spawn(1, 1, x, y, None).unwrap();
            world.index_of(id).unwrap()
        });
        let id = world.units()[crate::map::index(slots[0])].id;
        let unit = world.unit_mut(slots[1]);
        (unit.airport, unit.action, unit.attitude.altitude) = (Some(id), flight::BRAKE, 9.0);
        body(&mut world, slots);
    }

    /// Brake's entry lays the run to the deck's end and keeps the cruise altitude the airplane has
    /// (case 0x3f6: 005fbc49, then 005fc29f to the end), where the landings' entries take it
    /// (cases 0x3f3 and 0x3fb: 005fc20e into `+0x210`). Clash's carrier battle 3: 0100007e braked
    /// at another height than NeoEE's from before tick 2,547 and changed tiles a tick apart.
    #[test]
    fn braking_keeps_the_cruise_altitude() {
        with_a_deck(|world, [_, plane]| {
            world.carrier_brake(plane);
            let unit = world.units()[crate::map::index(plane)];
            assert_eq!(unit.waypoints_left(), 1, "the run to the deck's end");
            assert_eq!(unit.attitude.altitude, 9.0, "as it came down");
        });
    }

    /// A sunk carrier's deck: its mounts (the graphic's, `+0x114`) are there while another of
    /// its class keeps the graphic loaded; once the last is deleted there are none, and
    /// 005fb29a, 005fe1ee and 0054ba1e take the carrier's own position at height 1.
    #[test]
    fn a_sunk_carriers_deck_goes_with_its_graphic() {
        use crate::models::{ANIMATIONS, Graphic, Mount, Table};
        let file = super::super::moving_spot::tests::tagged(&[[0.0, 0.5, 2.0]]);
        let models = [model::Model::parse(&file).unwrap().0];
        let (animations, mounts) = ([0; ANIMATIONS], [(0, 1); ANIMATIONS]);
        let graphics = [Graphic { base: 0, animations, mounts, ..Graphic::default() }];
        let mount = [Mount::default()];
        let table = Table::new(&models, &graphics, &mount);
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes.iter_mut().for_each(|class| class.graphic = 9);
        (fixture.classes[1].graphic, fixture.classes[1].model_scale) = (0, 2.0);
        let mut world = fixture.world(7);
        world.set_models(&table);
        let sunk = [(20.5, 20.5), (16.5, 20.5)].map(|(x, y)| {
            let id = world.spawn(1, 1, x, y, None).unwrap();
            world.index_of(id).unwrap()
        });
        world.unit_mut(sunk[0]).yaw = 0.0;
        let decks = sunk.map(|at| {
            let unit = world.unit_mut(at);
            (unit.alive, unit.hit_points, unit.corpse) = (false, 0, 0);
            world.delete_queued();
            let host = world.units()[crate::map::index(sunk[0])];
            assert!(host.deleted, "sunk and gone");
            (world.has_deck(&host), world.deck_point(&host, 0, DECK_START))
        });
        assert_eq!((decks[0].0, decks[0].1[1]), (true, 21.5), "the second keeps the deck");
        assert_eq!(decks[1], (false, [20.5, 20.5, BARE_DECK_HEIGHT]), "gone with the last");
    }
}
