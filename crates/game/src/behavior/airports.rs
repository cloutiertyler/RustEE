//! Airports and their air traffic control (`EEAirTrafficControl`, `notes/actions.md` 11.1): an
//! airplane whose flight time has run out asks its airport for a landing, circles, lands along
//! the runway and is held inside; an airport launches the airplanes it holds that have
//! somewhere to go, one at a time, along the runway. The player's commands for its airports
//! (`EEMSetAirportCommand`, `EEMClearAirportCommands`) and Scramble (`EEMScrambleAircraft`)
//! give the airplanes their goals.
//!
//! A runway runs from its airport toward the map's centre, along one of the four axes
//! ([`runway_layout`], the airport's `+0x26c`).
//!
//! Simplified: taxiing, descending and braking fly the airplane model; the landing approach
//! starts seven tiles out, without the glide point before it; an airport keeps one command per
//! kind of airplane (the timed commands' minute ends nothing in the original either,
//! `notes/actions.md` 11.1). An airport that follows its script launches through the script's
//! three actions (`crate::behavior::launches`); one that does not launches from its update.

use super::aircraft::flight;
use super::{Goal, Target};
use crate::air_queues::{PLACES_MAX, Place};
use crate::combat::Handicap;
use crate::flight_path::FlightPath;
use crate::transport::Ferry;
use crate::units::Unit;
use crate::world::World;

/// An airport's queues (`crate::air_queues`).
pub mod traffic {
    #[cfg(test)]
    pub const NONE: u8 = 0;
    pub const LANDING: u8 = 1;
    pub const TAKEOFF: u8 = 2;
}

/// Tiles along the runway: the end of the ground run, and where a takeoff leaves the ground and
/// a landing starts its descent (`DAT_00825ac4` = 3, `DAT_00831660` = 7; `FUN_005fdfb4`,
/// `FUN_005fd69d`).
const RUNWAY_TILES_F: f32 = 3.0;
const APPROACH_TILES_F: f32 = 7.0;
/// Where HoldingPattern flies, from its airport's tile's corner (`DAT_00827584`).
const OVER_AIRPORT: f32 = 1.5;
/// A landing's glide: the step `1.5·r` (`DAT_00827584`), the slope 30° (`DAT_00831654`,
/// `0x3f060a92`), and the reach of the detour test `2.5·r` (`DAT_00827940`).
pub(super) const GLIDE_STEP: f32 = 1.5;
pub(super) const GLIDE_SLOPE: f32 = f32::from_bits(0x3f06_0a92);
pub(super) const DETOUR_REACH: f32 = 2.5;

/// Airports with room one search lists (`ListAirportsWithRoomByDistance_005431ad`).
const LISTED_MAX: usize = 256;
/// The kinds of `Unit::sorties`, by the airplane's family (`class+0x4c4`): 5 fighters, 20
/// bombers, any other the rest (`virtual_55` 00600a5c).
pub(super) const FIGHTER_FAMILY: i32 = 5;
/// The airplanes' unit class (`class+0x4b4`).
const AIRPLANE: i32 = 3;
const BOMBER_FAMILY: i32 = 20;
/// The third family `ClearQueuedAirplanes_00542bc2` knows (its kind 3, goal queue 3).
const OTHER_FAMILY: i32 = 42;
/// The family table's column an airport's fighter commands (8, 14) test a target's family in
/// (`EEMSetAirportCommand::Execute` 004bd8c9: `local_10` is 12 for them, else 0).
const FIGHTER_COLUMN: i32 = 12;

impl World<'_> {
    /// Whether the unit is a finished, living airport of its owner's air traffic control
    /// (`FUN_005428b2` joins it when built and unfrozen).
    pub(crate) fn serves_air_traffic(&self, unit: &Unit) -> bool {
        let serves = unit.alive
            && !unit.foundation
            && !unit.frozen
            && !unit.held
            && unit.registered != crate::air_controls::LEFT
            && self.class_of(unit).airport;
        // One a change of owner left with none serves until its owner's upkeep (0054401a).
        assert!(!serves || unit.hit_points > 0 || unit.spent(), "a serving airport stands");
        assert!(!serves || self.class_of(unit).airport, "only airports serve");
        serves
    }

    /// Whether the unit is among the airports of its owner's air traffic control: one that
    /// serves, or a carrier that sank since its owner's upkeep. `EEComplexUnit::Kill` (005ed43f)
    /// takes an Airport (object 0x42) out as it dies, and no other class: a carrier (0x7e, 0x7f)
    /// stays, its room and its queues with it, until the control's next update finds it without
    /// hit points (0054401a). Nothing that walks the control's airports asks if they stand. One
    /// that leaves is among them until its landings are sent on
    /// ([`World::unregister_airport`]).
    pub(crate) fn in_air_control(&self, unit: &Unit) -> bool {
        let joined = unit.registered != 0 && unit.registered != crate::air_controls::LEFT;
        let sunk = !unit.alive && joined && !unit.frozen && self.leaves_at_upkeep(unit);
        assert!(!sunk || !self.serves_air_traffic(unit), "a sunk carrier serves nobody");
        assert!(!sunk || self.class_of(unit).airport, "a carrier is an airport");
        sunk || self.serves_air_traffic(unit) || self.air_queues.leaving == Some(unit.id)
    }

    /// Whether the unit, once dead, leaves its air traffic control only at its owner's upkeep:
    /// a carrier does ([`World::in_air_control`]).
    pub(crate) fn leaves_at_upkeep(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit);
        let carrier = class.airport && class.air_traffic_kind == crate::airplane::CARRIER_TRAFFIC;
        assert!(!carrier || class.airport, "a carrier is an airport");
        assert!(!carrier || class.air_traffic_kind != 0, "with a control");
        carrier
    }

    /// The airport `id` refers to, by index, if it is still in its air traffic control.
    pub(crate) fn airport_index(&self, id: Option<u32>) -> Option<u32> {
        let index = id.and_then(|id| self.index_of(id))?;
        let airport = self.units()[crate::map::index(index)];
        let serving = self.in_air_control(&airport);
        let leaving = self.air_queues.leaving == Some(airport.id);
        assert!(!serving || leaving || airport.alive || airport.registered != 0, "there yet");
        assert!(id == Some(airport.id), "the index found is the airport's");
        serving.then_some(index)
    }

    /// The airplane's own airport (`u+0x1d4`), by index, while it stands. A trigger's freeze only
    /// takes an airport out of its air traffic control (`Freeze_005f01cf`, `UnregisterAirport`
    /// 00543a92), which clears nobody's `+0x1d4`: AirportDestroyed (005fe2d8) then still answers
    /// no, and the entries that read the airport straight off the airplane (005fbba0) still use
    /// it. Only the queues ask whether it serves ([`World::airport_index`]).
    pub(crate) fn own_airport(&self, unit: &Unit) -> Option<u32> {
        let index = unit.airport.and_then(|id| self.index_of(id))?;
        let airport = &self.units()[crate::map::index(index)];
        let stands = airport.alive && airport.hit_points > 0 && self.class_of(airport).airport;
        // A sunk carrier is still in its control until the upkeep ([`World::in_air_control`]), and
        // its airplanes may ask before that.
        // So is one that a change of owner left with none.
        let serves = self.serves_air_traffic(airport);
        assert!(stands || airport.spent() || !serves, "one that serves stands");
        assert!(unit.airport == Some(airport.id), "the index found is the airport's");
        stands.then_some(index)
    }

    /// A player's two air traffic controls' totals together, for the checksum: their airports'
    /// room (`ATC+0x18`, the sum of `class+0x54c`) and their airplanes' size (`ATC+0x1c`, the
    /// sum of `class+0x558`), with what a file's words had besides (`crate::traffic_load`). Each
    /// control's own are [`World::air_traffic_totals`].
    fn air_totals(&self, player: u8) -> (i64, i64) {
        let (mut room, mut used) = (0u32, 0u32);
        for (_, unit) in self.owned_units(player) {
            let class = self.kind(unit.owner, unit.class);
            if self.in_air_control(unit) {
                room = room.saturating_add(class.transport_capacity);
            } else if unit.alive
                && crate::physics::model(class.unit_class) == crate::physics::Model::Airplane
            {
                used = used.saturating_add(class.population);
            }
        }
        assert!(room <= 1_000_000 && used <= 1_000_000, "bounded by the unit count");
        assert!(room == 0 || self.airports().any(|(_, u)| self.in_air_control(u)), "airports");
        let [more_room, more_used] = self.air_loaded.both(player);
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        (i64::from(room) + more_room, i64::from(used) + more_used)
    }

    /// The airport's room for one more airplane to land (`FreeLandingRoom` 005429be): its free
    /// room less what the airplanes queued to land there and not among its occupants (`+0x6c`)
    /// will take, the dead not yet dropped too, plus what those queued to take off and still
    /// among them will give back.
    fn landing_room(&self, airport: u32) -> i64 {
        let host = self.units()[crate::map::index(airport)];
        // The room left (`+0x2a4`) is below 0 in an airport boarded past its room.
        let capacity = self.kind(host.owner, host.class).transport_capacity;
        let mut room = i64::from(capacity) - i64::from(self.aboard(host.id).1);
        let (mut landing, mut leaving) = (0i64, 0i64);
        for place in self.air_queues.all().iter().filter(|p| p.airport == host.id) {
            let Some(plane) = self.queued_slot(place.airplane) else { continue };
            let unit = &self.units()[crate::map::index(plane)];
            let size = i64::from(self.kind(unit.owner, unit.class).population);
            let inside = unit.ferry == (Ferry::Carried { transport: host.id });
            if place.queue == traffic::LANDING && !inside {
                landing += size;
            } else if place.queue == traffic::TAKEOFF && inside {
                leaving += size;
            }
        }
        room = room - landing + leaving;
        assert!(landing >= 0 && leaving >= 0, "sizes are counts");
        assert!(host.alive || self.in_air_control(&host), "an airport of the control");
        assert!(room <= i64::from(capacity) + leaving, "landings only take room");
        room
    }

    /// The slot of the airplane a place names: one made anew this tick answers to its old id
    /// until the tick's end (`crate::swap_log`). None for one deleted.
    pub(crate) fn queued_slot(&self, id: u32) -> Option<u32> {
        let renamed = || self.queued_unit_swaps().iter().find(|(old, _)| *old == id);
        let found = self.index_of(id).or_else(|| self.index_of(renamed()?.1));
        assert!(found.is_none_or(|at| at < self.unit_count), "a slot of the table");
        assert!(found.is_some() || self.index_of(id).is_none(), "only one deleted is not found");
        found
    }

    /// Airplane `index` leaves both queues of airport `id`, its clearance gone if it was in one
    /// (`EEAirTrafficControl::RemoveFromQueues` 00543b07, `AirportEntryRemoveAirplane_00542d4e`).
    /// It keeps its places at every other airport.
    pub(crate) fn leave_airport(&mut self, index: u32, id: u32) {
        let plane = self.units()[crate::map::index(index)].id;
        if self.air_queues.retain(|p| p.airport != id || p.airplane != plane) > 0 {
            self.unit_mut(index).cleared = false;
        }
        assert!(self.air_queues.queue(id, traffic::LANDING).all(|p| p != plane), "out");
        assert!(self.air_queues.queue(id, traffic::TAKEOFF).all(|p| p != plane), "of both");
    }

    /// The airplane's request to land at `airport` or take off from it
    /// (`EEAirTrafficControl::Request` 005428fb): refused when the airport is not of the
    /// airplane's own control (its owner's, of its kind, [`crate::air_controls`]) or, to land,
    /// when that control's airplanes outgrow its airports. Then it leaves this airport's queues,
    /// and no other's; to land it is refused still when the airport's landing room has no place
    /// for it. Granted, it joins the back of the airport's queue, not yet cleared; one that
    /// lands has the airport for its own, as every caller sees to.
    pub(crate) fn request(&mut self, index: u32, airport: u32, kind: u8) -> bool {
        assert!(kind == traffic::LANDING || kind == traffic::TAKEOFF, "a queue");
        let unit = self.units()[crate::map::index(index)];
        let class = *self.kind(unit.owner, unit.class);
        let (room, used) = self.air_traffic_totals(unit.owner, class.air_traffic_kind);
        let lands = kind == traffic::LANDING;
        let host = self.units()[crate::map::index(airport)];
        if !self.same_control(&unit, &host) || (lands && used > room) {
            return false;
        }
        self.leave_airport(index, host.id);
        if lands && self.landing_room(airport) < i64::from(class.population) {
            return false;
        }
        let place = Place { airport: host.id, airplane: unit.id, queue: kind };
        if !self.air_queues.push(place) {
            return false;
        }
        let flier = self.unit_mut(index);
        flier.cleared = false;
        if lands {
            flier.airport = Some(host.id);
        }
        assert_eq!(self.air_queues.queue(host.id, kind).last(), Some(unit.id), "at the back");
        true
    }

    /// The airplane leaves every queue it stands in, its clearance gone.
    pub(crate) fn leave_traffic(&mut self, index: u32) {
        let id = self.units()[crate::map::index(index)].id;
        self.air_queues.retain(|p| p.airplane != id);
        self.unit_mut(index).cleared = false;
        assert!(self.air_queues.all().iter().all(|p| p.airplane != id), "out");
        assert!(!self.units()[crate::map::index(index)].cleared, "no clearance");
    }

    /// The queue the airplane `id` took its first place in, [`traffic::NONE`] without one.
    #[cfg(test)]
    pub(crate) fn traffic_of(&self, id: u32) -> u8 {
        let place = self.air_queues.all().iter().find(|p| p.airplane == id);
        place.map_or(traffic::NONE, |p| p.queue)
    }

    /// `EEAirTrafficControl::ClearQueuedAirplanes_00542bc2` for unit `index`: when it is an
    /// airport its owner's air traffic control lists, the airplanes waiting in its takeoff
    /// queue that are still Idle (5000) leave it, their clearance gone, and the airport's choice
    /// (`+0x294`) with them; with `kind`, only the fighters (0), the bombers (1) or the
    /// airplanes of family 42 (2). True when any left.
    pub(crate) fn clear_queued_airplanes(&mut self, index: u32, kind: Option<usize>) -> bool {
        let host = self.units()[crate::map::index(index)];
        if !self.serves_air_traffic(&host) {
            return false;
        }
        let families = [FIGHTER_FAMILY, BOMBER_FAMILY, OTHER_FAMILY];
        let (mut n, mut any) = (0usize, false);
        for _ in 0..PLACES_MAX {
            let Some(id) = self.air_queues.queue(host.id, traffic::TAKEOFF).nth(n) else { break };
            let plane = self.queued_slot(id);
            let idle = plane.filter(|at| {
                let plane = &self.units()[crate::map::index(*at)];
                let wanted = kind.is_none_or(|k| self.class_of(plane).family == families[k]);
                wanted && plane.action == super::action::IDLE
            });
            let Some(at) = idle else {
                n += 1;
                continue;
            };
            self.air_queues.erase(host.id, traffic::TAKEOFF, n);
            self.unit_mut(at).cleared = false;
            if host.launch == Some(id) {
                self.unit_mut(index).launch = None;
            }
            any = true;
        }
        assert!(kind.is_none_or(|k| k < families.len()), "a kind of airplane");
        assert!(!any || host.alive, "a serving airport's");
        any
    }

    /// The nearest airport of the airplane's own control with room for it, other than `except`
    /// (`NearestAirportWithRoom` 00543f92); none when the control's airplanes outgrow its
    /// airports.
    fn nearest_airport(&self, index: u32, except: Option<u32>) -> Option<u32> {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.kind(unit.owner, unit.class);
        let (room, used) = self.air_traffic_totals(unit.owner, class.air_traffic_kind);
        if used > room {
            return None;
        }
        let found = self.nearest_with_room(&unit, class.population, unit.tile(), except);
        assert!(found.is_none_or(|at| Some(at) != except), "never the excluded one");
        assert!(used <= room, "checked above");
        found
    }

    /// `ListAirportsWithRoomByDistance_005431ad` and the pick its callers make
    /// ([`first_with_room`]): of the serving airports of `plane`'s control other than `except`,
    /// nearest to `from`, the first with room for `size`.
    fn nearest_with_room(
        &self,
        plane: &Unit,
        size: u32,
        from: (u32, u32),
        except: Option<u32>,
    ) -> Option<u32> {
        let (listed, count) = self.airports_with_room(plane, from, except);
        let best = first_with_room(&listed[..count], size);
        assert!(best.is_none_or(|at| Some(at) != except), "never the excluded one");
        assert!(best.is_none_or(|at| self.units()[crate::map::index(at)].owner == plane.owner));
        best
    }

    /// `ListAirportsWithRoomByDistance_005431ad`: the serving airports of `plane`'s control
    /// ([`World::same_control`]) other than `except` whose landing room is above zero, by their
    /// squared tile distance from `from`, each airport at its low corner
    /// (`TileDistanceSquared_00545a2a` reads `+0x1c` and `+0x20`). The original lists them in the order they joined
    /// ([`World::joined_place`]) and sorts the list by distance with the library's `std::sort`
    /// (`FUN_00544cbf`, `crate::stl_sort`): up to sixteen tied airports keep that order, past
    /// sixteen the partition may move them **[sure]**. The game stops past [`LISTED_MAX`].
    fn airports_with_room(
        &self,
        plane: &Unit,
        (x, y): (u32, u32),
        except: Option<u32>,
    ) -> ([Listed; LISTED_MAX], usize) {
        let mut listed = [Listed::default(); LISTED_MAX];
        let mut count = 0usize;
        for (at, airport) in self.airports() {
            let usable = airport.owner == plane.owner
                && Some(at) != except
                && self.in_air_control(airport)
                && self.same_control(plane, airport);
            if !usable {
                continue;
            }
            let free = self.landing_room(at);
            if free > 0 {
                let (ax, ay) = self.anchor(airport);
                let distance = ax.abs_diff(x).pow(2) + ay.abs_diff(y).pow(2);
                let entry = (at, distance, free, World::joined_place((at, airport)));
                crate::room::push("airports with room", &mut listed, &mut count, entry);
            }
        }
        // Each joined at a place of its own, so this order has no ties for the sort to keep.
        listed[..count].sort_unstable_by_key(|entry| entry.3);
        crate::stl_sort::sort(&mut listed[..count], &|a, b| a.1 < b.1);
        assert!(count <= LISTED_MAX, "a bounded list");
        assert!(listed[..count].iter().all(|entry| entry.2 > 0), "with room");
        (listed, count)
    }

    /// The airplane crashes: it dies where it is, as by damage (the class's slot 24 with 1). It
    /// keeps its places until each queue's own update drops the dead. One a change of owner left
    /// with no hit points flies on: that slot does nothing to it (005ed46b).
    pub(super) fn crash(&mut self, index: u32) {
        let flier = &self.units()[crate::map::index(index)];
        assert!(flier.alive, "only the living crash");
        if flier.spent() {
            return;
        }
        self.unit_mut(index).hit_points = 0;
        self.kill(index);
        assert!(!self.units()[crate::map::index(index)].alive, "it died");
        assert_eq!(self.units()[crate::map::index(index)].hit_points, 0, "of it");
    }

    /// RequestLanding's entry (case 0x3fd): ask its airport for a landing; refused (or with
    /// none), ask the nearest other airport with room once; with none, crash.
    pub(crate) fn request_landing(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        // The entry ends by forgetting the contact point (`+0x214`, 005fc283), as Circle's does.
        self.unit_mut(index).contact = None;
        let current = self.airport_index(unit.airport);
        if current.is_some_and(|airport| self.request(index, airport, traffic::LANDING)) {
            return;
        }
        let other = self.nearest_airport(index, current);
        if !other.is_some_and(|airport| self.request(index, airport, traffic::LANDING)) {
            self.crash(index);
            return;
        }
        let after = self.units()[crate::map::index(index)];
        let id = after.airport.expect("at an airport");
        let last = self.air_queues.queue(id, traffic::LANDING).last();
        assert_eq!(last, Some(after.id), "queued to land");
        assert!(!after.cleared, "not yet cleared");
    }

    /// HoldingPattern's entry (case 0x3f2): with no airport, its control's first (or crash with
    /// none); then fly straight at the airport and draw the way to circle there.
    pub(super) fn holding_pattern(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let kind = self.class_of(&unit).air_traffic_kind;
        let current = self.own_airport(&unit).or_else(|| self.first_airport(unit.owner, kind));
        let Some(airport) = current else { return self.crash(index) };
        let host = self.units()[crate::map::index(airport)];
        self.unit_mut(index).airport = Some(host.id);
        self.stop(index);
        // To the airport's tile (`+0x1c`, `+0x20`, its low corner) plus 1.5 (`DAT_00827584`): its
        // own point for a footprint of 3, a tile past a carrier's.
        let corner = host.corner(self.class_of(&host).tile_size.max(1));
        #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
        let (x, y) = (corner.0 as f32 + OVER_AIRPORT, corner.1 as f32 + OVER_AIRPORT);
        self.plan_flight(index, [x, y, self.class_of(&unit).flight.height]);
        let right = self.random_quotient() < 0.5f32;
        let flier = self.unit_mut(index);
        flier.bank = if right { 1 } else { 2 };
        assert!(flier.waypoint_count > 0, "a flight to the airport");
        assert_eq!(flier.airport, Some(host.id), "its airport");
        assert!(flier.bank == 1 || flier.bank == 2, "a way to circle");
        // The cruise altitude toward the airport round the drawn way's circle (005fc1f2).
        let order = if right { crate::physics::Bank::Right } else { crate::physics::Bank::Left };
        self.refresh_airplane_cruise(index, order);
    }

    /// EmergencyTakeoff's entry (case 0x3f8): its airport is gone; with at least four
    /// waypoints left and another airport with room, ask that one for a landing, else crash.
    pub(super) fn emergency_takeoff(&mut self, index: u32) -> Option<u16> {
        let unit = self.units()[crate::map::index(index)];
        let other = self.nearest_airport(index, None);
        let Some(airport) = other.filter(|_| unit.waypoints_left() >= 4) else {
            self.crash(index);
            return None;
        };
        let id = self.units()[crate::map::index(airport)].id;
        self.unit_mut(index).airport = Some(id);
        assert!(self.units()[crate::map::index(index)].alive, "still flying");
        assert_eq!(self.units()[crate::map::index(index)].airport, Some(id));
        Some(flight::REQUEST_LANDING)
    }
}

/// An airport's layouts (`+0x26c`): the way its runway runs from it.
pub(crate) mod layout {
    pub const NORTH: u8 = 0;
    pub const SOUTH: u8 = 1;
    pub const EAST: u8 = 2;
    pub const WEST: u8 = 3;
}

/// The bounds of the layouts' arcs (`DAT_0082b668` π/4, `DAT_0082c5c0` −π/4, `DAT_0082d0c8`
/// −3π/4, `DAT_0082d0d0` 3π/4).
const QUARTER: f32 = f32::from_bits(0x3f49_0fdb);
const THREE_QUARTERS: f32 = f32::from_bits(0x4016_cbe4);

const _: () = assert!(QUARTER.to_bits() == (core::f32::consts::FRAC_PI_4).to_bits());

/// `FacingTowardMapCentre_00600e64`: the layout of an airport anchored on tile `(x, y)` of a map
/// `side` tiles across, its runway running toward the map's centre. The centre `side · 0.5` less
/// the tile, as a level vector, normalized (`GEVector::Normalize`); then `UMArcTan2(−vx, vy)`,
/// unrounded, against the quarter turns: within π/4 of 0 +y ([`layout::NORTH`]), from −3π/4
/// to −π/4 +x ([`layout::EAST`]), from π/4 to 3π/4 −x ([`layout::WEST`]), else −y
/// ([`layout::SOUTH`]). The centre tile itself (both at `side / 2`) is +x. Read from the
/// binary (00600e64..00600f4b): the subtraction from the centre, the normalization through
/// the vector's address, and the comparisons in this order.
pub(crate) fn runway_layout(side: u32, (x, y): (u32, u32)) -> u8 {
    assert!(side > 0 && side <= 512, "a map");
    let half = side / 2;
    if x == half && y == half {
        return layout::EAST;
    }
    #[allow(clippy::cast_precision_loss, reason = "a map under 512 tiles: exact")]
    let (centre, x, y) = ((side as f32) * 0.5, x as f32, y as f32);
    let (vx, vy) = crate::turrets::normalized(centre - x, centre - y);
    // Finite, so the original's `!(a > b)` tests are ranges; unrounded, as `fcom` compares.
    let angle = rts_engine::trig::arc_tan2(-vx, vy).double();
    let (quarter, three) = (f64::from(QUARTER), f64::from(THREE_QUARTERS));
    let found = if (-quarter..=quarter).contains(&angle) {
        layout::NORTH
    } else if (-three..=-quarter).contains(&angle) {
        layout::EAST
    } else if (quarter..=three).contains(&angle) {
        layout::WEST
    } else {
        layout::SOUTH
    };
    assert!(found <= layout::WEST, "one of four layouts");
    assert!(x < 512.0 && y < 512.0, "a tile of the map");
    found
}

/// The yaw an Airport is turned to for its layout as it is made (`EEUCBuilding::InitializeUnit`
/// 0060135e): along its runway, 0, π, −π/2 or π/2.
pub(crate) fn layout_yaw(found: u8) -> f32 {
    use core::f32::consts::{FRAC_PI_2, PI};
    assert!(found <= layout::WEST, "one of four layouts");
    let yaw = match found {
        layout::NORTH => 0.0,
        layout::SOUTH => PI,
        layout::EAST => -FRAC_PI_2,
        _ => FRAC_PI_2,
    };
    assert!(yaw.abs() <= PI, "a half turn at most");
    yaw
}

impl World<'_> {
    /// The map's side and an airport's layout, from its footprint's corner (`+0x26c`, set when
    /// it is made: `EEUCBuilding::InitializeUnit` 0060135e through `FUN_00600f4c`).
    pub(crate) fn runway(&self, airport: &Unit) -> (u32, u8) {
        let side = self.map().side();
        let ((x, y), _) = self.footprint(airport);
        let anchor = (x.unsigned_abs(), y.unsigned_abs());
        let found = runway_layout(side, anchor);
        assert!(found <= layout::WEST);
        assert!(anchor.0 < side && anchor.1 < side, "an airport on the map");
        (side, found)
    }

    /// For the view: unit `airport`'s runway layout when it is an Airport (object 0x42) on the
    /// map, as [`World::runway`] reads it: 0 toward +y, 1 −y, 2 +x, 3 −x. Read only; nothing
    /// in the simulation calls it.
    pub fn runway_layout(&self, airport: &Unit) -> Option<u8> {
        let side = self.map().side();
        let on_map = airport.x >= 0.0 && airport.y >= 0.0;
        #[allow(clippy::cast_precision_loss, reason = "a map under 512 tiles")]
        let inside = on_map && airport.x < side as f32 && airport.y < side as f32;
        if airport.class != crate::runway_ground::AIRPORT || !inside || airport.held {
            return None;
        }
        let (_, found) = self.runway(airport);
        assert!(found <= layout::WEST, "one of four");
        assert_eq!(airport.class, crate::runway_ground::AIRPORT, "an airport's");
        Some(found)
    }
}

impl World<'_> {
    /// Takeoff's entry (case 1000, `EEUCAirplane::EnterAction` 005fbba0). With an airport
    /// (`u+0x1d4`, which LaunchNextAirplane sets), the run along its layout (`takeoff_along`).
    /// With none, the player's air traffic control's airports (registered: finished, not frozen)
    /// decide: with none it crashes; held, it takes the one holding it if that is registered,
    /// else the first; then it runs along its own facing (`FUN_005fa38d`, `takeoff_ahead`).
    /// One still without an airport ends there, its flight time not filled. The first is
    /// the one that joined first ([`World::first_airport`]). A carrier's airplane (air traffic kind 2) with an airport takes off along its
    /// deck instead (`005fcec6`, `crate::behavior::carriers`).
    pub(super) fn takeoff(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if let Some(airport) = self.own_airport(&unit) {
            if self.carrier_based(&unit) {
                return self.carrier_takeoff(index, airport);
            }
            return self.takeoff_along(index, airport);
        }
        let kind = self.class_of(&unit).air_traffic_kind;
        let Some(first) = self.first_airport(unit.owner, kind) else {
            return self.crash(index);
        };
        let first = self.units()[crate::map::index(first)].id;
        let airport = match unit.ferry {
            Ferry::Carried { transport } => self.airport_index(Some(transport)).map(|_| transport),
            _ => Some(first),
        };
        let airport = airport.filter(|&id| self.unit(id).is_some_and(|u| u.owner == unit.owner));
        self.unit_mut(index).airport = airport;
        self.takeoff_ahead(index);
        self.unit_mut(index).bank = 0;
        if airport.is_none() {
            return;
        }
        let full = self.kind(unit.owner, unit.class).flight_milliseconds;
        self.unit_mut(index).flight_milliseconds = full;
        // And its rounds (005fbba0, `crate::ammunition`).
        self.fill_ammunition(index);
        assert_eq!(self.units()[crate::map::index(index)].airport, airport, "its airport set");
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
    }

    /// The takeoff with no runway (`EEUCAirplane::LayTakeoffRun_005fa38d`): stopped, the ground
    /// run to the point 3 tiles ahead along its own facing (`(0, 3, 0)` through its
    /// transformation) at the height of the ground under the airplane (its tile's lowest
    /// corner, `u+0x14 → +0x10`), the climb to the point 7 ahead at 0.75 of the flight height,
    /// that ground height added when the share is below it; both points ask
    /// `AddFlightWaypoint_0061d72c` to fall back to the map's nearest tile, which adds the
    /// height of the point's own tile again. Then the straight flight from the climb point to
    /// the goal at the flight height (`PlanFlightToGoalTarget_005fb8e7`). The air traffic
    /// control the player keeps for the airplane's kind (`player+0x9c8`) always exists in the
    /// port. Before that flight the yaw, pitch and roll are read back from the transformation
    /// into `u+0x188..+0x190`, which its first step starts from (0054aa2b, 0054a5ae); the port
    /// keeps the yaw and the pitch, for the roll reaches neither of the step's (its forward
    /// column has none). The points are not level: the forward column is
    /// `cos(pitch)·(−sin yaw, cos yaw)`, each entry stored (`crate::models::oriented`). The
    /// transformation holds what the airplane last showed in flight, or, at rest since it was
    /// made, the ground's pitch and roll at its point along the yaw it was made with
    /// (`CreateUnitAtTile` 0061ed60, `dbobjects` `tilts_with_terrain_pitch` set on every unit
    /// class 3 class; [`World::ground_tilt`]): Idle leaves both. A scenario's has the axes its
    /// file gives it (`crate::file_axes`), whose sines and cosines are no table's: its first
    /// point is theirs too.
    pub(super) fn takeoff_ahead(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        // At rest since it was made, it stands as `CreateUnitAtTile` tilted it.
        let made = unit.attitude.pitch == 0.0 && unit.held_tilt.is_none() && unit.speed == 0.0;
        let class = self.class_of(&unit);
        let (pitch, roll) = if made {
            self.ground_tilt(&unit, class.tilts)
        } else {
            crate::flight::shown_attitude(&unit, class)
        };
        let made_of = crate::models::oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z]);
        // One the scenario editor turned stands by its file's own axes until its first step.
        let filed = unit.file_rows();
        let rows = filed.unwrap_or(made_of);
        let (forward_x, forward_y) = (rows[1], rows[5]);
        // GETransformation's point product: 3 or 7 times the forward column plus the position,
        // summed on the stack and stored.
        let ahead = |along: f32| {
            let x = (crate::scalar::X87::load(forward_x) * along + unit.x).store();
            let y = (crate::scalar::X87::load(forward_y) * along + unit.y).store();
            (x, y)
        };
        let (x, y) = unit.tile();
        let ground = self.map().lowest(x, y);
        let shared = self.class_of(&unit).flight.height * crate::airplane::CLIMB_SHARE;
        let climb_height = if shared < ground { ground + shared } else { shared };
        let mut path = FlightPath::EMPTY;
        path.add(self, ahead(RUNWAY_TILES_F), ground, true);
        let climb = ahead(APPROACH_TILES_F);
        path.add(self, climb, climb_height, true);
        // The orientation it keeps is read back from the transformation, whose first column the
        // roll leans (`ConvertToOrientation`, `lle` 10046adc).
        let nose = rts_engine::trig::arc_cos(-rows[9]) - crate::scalar::HALF_PI;
        let flier = self.unit_mut(index);
        let read = crate::scalar::atan2(rows[4], rows[0]);
        flier.attitude.pitch = nose.store();
        // Written over whatever it kept (005fa4ac): a scenario's airplane, whose record keeps 0
        // however it stands, starts its run from the way it stands. The transformation stays, so
        // one that stands by its file's axes keeps them, with the yaw they are known by, and the
        // orientation apart from it.
        if filed.is_some() {
            flier.kept_yaw = Some(read);
        } else {
            (flier.yaw, flier.kept_yaw) = (read, None);
        }
        let bound = self.pick_takeoff(index);
        if let Some(aim) = self.takeoff_aim(&bound) {
            path.straight(self, &unit, ([climb.0, climb.1, climb_height], aim), true);
        }
        self.stop(index);
        self.lay_flight(index, &path);
        assert!(path.points().len() >= 2, "the ground run and the climb");
        assert!(climb_height >= shared, "never below the share");
    }

    /// The takeoff along airport `airport`'s runway (the layouts' `FUN_005fdfb4` +y,
    /// `FUN_005fe072` −y, `FUN_005fdef6` +x, `FUN_005fe130` −x): from the airplane's own point
    /// along its airport's layout, the ground run 3 out at the runway's height and the climb 7
    /// out at 0.75 of the flight height (each sum stored, a point off the map adding nothing),
    /// then the straight flight from the climb point to the goal's destination at the flight
    /// height; the flight time is filled from its stats, here only.
    fn takeoff_along(&mut self, index: u32, airport: u32) {
        let unit = self.units()[crate::map::index(index)];
        let host = self.units()[crate::map::index(airport)];
        let (_, layout) = self.runway(&host);
        let out = |along: f32| match layout {
            layout::NORTH => (unit.x, unit.y + along),
            layout::SOUTH => (unit.x, unit.y - along),
            layout::EAST => (unit.x + along, unit.y),
            _ => (unit.x - along, unit.y),
        };
        let height = self.class_of(&unit).flight.height;
        let mut path = FlightPath::EMPTY;
        path.add(self, out(RUNWAY_TILES_F), crate::airplane::RUNWAY_HEIGHT, false);
        let climb = out(APPROACH_TILES_F);
        let climb_height = height * crate::airplane::CLIMB_SHARE;
        path.add(self, climb, climb_height, false);
        let bound = self.pick_takeoff(index);
        if let Some(aim) = self.takeoff_aim(&bound) {
            path.straight(self, &unit, ([climb.0, climb.1, climb_height], aim), true);
        }
        let full = self.kind(unit.owner, unit.class).flight_milliseconds;
        self.stop(index);
        self.lay_flight(index, &path);
        let flier = self.unit_mut(index);
        (flier.airport, flier.flight_milliseconds, flier.bank) = (Some(host.id), full, 0);
        assert_eq!(flier.flight_milliseconds, full, "refuelled at takeoff");
        self.fill_ammunition(index);
        // The entry ends by taking the cruise altitude toward the ground run (005fc1f2).
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
    }

    /// Land's and RecalculateLanding's entry (cases 0x3f3, 0x3fb; the layouts' `FUN_005fd69d`
    /// +y, `FUN_005fd966` −y, `FUN_005fd3d6` +x, `FUN_005fdc2e` −x): the glide (`glide_path`),
    /// the airport's own place becoming the goal (an exploration waits behind it), and the cruise
    /// altitude
    /// toward the first waypoint.
    pub(super) fn land_at_airport(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some(airport) = self.own_airport(&unit) else { return };
        let host = self.units()[crate::map::index(airport)];
        let (_, layout) = self.runway(&host);
        let path = self.glide_path(&unit, &host, layout);
        let (x, y) = host.tile();
        let (tile_x, tile_y) = crate::physics::waypoint((x, y));
        // The goal's point is the airport's own at its tile's lowest corner (005fd5e2..005fd664
        // and the siblings'), not the tile's centre: the last step's order steers by it once no
        // waypoint is left (`World::steering_order`).
        let point = super::Point::exact(host.x, host.y, self.map().lowest(x, y));
        let facing = super::Facing::NONE;
        let target = Target::Location { x: tile_x, y: tile_y, point, facing };
        self.stop(index);
        self.lay_flight(index, &path);
        let goal = self.units()[crate::map::index(index)].goal;
        self.goals_clear(index);
        if matches!(goal.target, Target::Explore { .. }) {
            self.goal_push_front(index, goal, None);
        } else {
            self.head_dropped(index);
        }
        self.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        self.refresh_airplane_cruise(index, crate::physics::Bank::Toward);
        let end = path.points().last().map(|end| (end[0], end[1]));
        assert_eq!(end, Some((host.x, host.y)), "it ends on the airport");
    }

    /// A landing's waypoints and their heights above the ground (`FUN_005fd69d` and its three
    /// siblings), along the runway's axis from the airport's point `a` (`u+0x1d4`'s position)
    /// the way `layout` runs, `s` = ±1. With `r` the turning radius `top speed / angular speed`
    /// rounded up, `step = 1.5·r` and `glide = step / tan 30° + step` (`UMTan(DAT_00831654)`):
    /// when the airplane is within `√(2.5·r)` (the original compares a squared distance with
    /// `2.5·r`) of the point `a + 7s − glide` on the axis, it first flies straight to the
    /// approach `a + 7s`; then straight to the glide point `a + 7s ± glide` (`+` on the
    /// positive layouts, whose test point is thus on the far side, and `−` on the negative ones,
    /// whose test point is the glide point itself); both at the flight height. Then
    /// `a + 7s + s·step` at half the flight height, the approach at 0.15 of it, and `a + 3s`,
    /// `a + s` and `a` at 0.1, each skipped off the map.
    fn glide_path(&self, unit: &Unit, host: &Unit, layout: u8) -> FlightPath {
        use crate::airplane::{APPROACH_SHARE, GLIDE_SHARE, RUNWAY_HEIGHT};
        let class = self.class_of(unit);
        let height = class.flight.height;
        let positive = layout == layout::NORTH || layout == layout::EAST;
        let along_y = layout == layout::NORTH || layout == layout::SOUTH;
        let sign = if positive { 1.0f32 } else { -1.0 };
        // Points as (axis, off-axis), turned back into (x, y) at the end.
        let (a, b) = if along_y { (host.y, host.x) } else { (host.x, host.y) };
        let (p, q) = if along_y { (unit.y, unit.x) } else { (unit.x, unit.y) };
        let quotient =
            class.maximum_velocity / class.maximum_angular_velocity.max(f32::MIN_POSITIVE);
        #[allow(clippy::cast_precision_loss, reason = "a few tiles")]
        let radius = crate::scalar::ceiling(quotient.clamp(0.0, 1.0e6)) as f32;
        let approach = a + sign * APPROACH_TILES_F;
        let step = radius * GLIDE_STEP;
        let slope = crate::scalar::X87::load(crate::scalar::sin(GLIDE_SLOPE))
            / crate::scalar::cos(GLIDE_SLOPE);
        let reach = crate::scalar::X87::load(step) / slope + step;
        let (glide, test) = if positive {
            let glide = reach.store();
            (glide + approach, crate::scalar::X87::load(approach) - glide)
        } else {
            let glide = (crate::scalar::X87::load(approach) - reach).store();
            (glide, crate::scalar::X87::load(glide))
        };
        let near = near_glide(p, test, crate::scalar::X87::load(q) - b, radius);
        let point = |axis: f32| if along_y { (b, axis) } else { (axis, b) };
        let high = |axis: f32| [point(axis).0, point(axis).1, height];
        let mut path = FlightPath::EMPTY;
        let mut from = [unit.x, unit.y, unit.z];
        if near {
            path.straight(self, unit, (from, high(approach)), true);
            from = high(approach);
        }
        path.straight(self, unit, (from, high(glide)), true);
        let side = if positive { step + approach } else { approach - step };
        path.add(self, point(side), height * GLIDE_SHARE, false);
        path.add(self, point(approach), height * APPROACH_SHARE, false);
        for out in [RUNWAY_TILES_F, 1.0, 0.0] {
            path.add(self, point(a + sign * out), RUNWAY_HEIGHT, false);
        }
        assert!(!path.points().is_empty(), "the airport at least");
        assert!(radius >= 0.0, "a radius");
        path
    }

    /// `AirplaneHasLanded_0054352e`: an airplane of a class whose air traffic kind (`+0x28`) is
    /// 2 has landed in any action but Brake (0x3f6); any other once Idle (5000).
    pub(super) fn has_landed(&self, unit: &Unit) -> bool {
        let landed = if self.carrier_based(unit) {
            unit.action != flight::BRAKE
        } else {
            unit.action == super::action::IDLE
        };
        assert!(unit.alive, "the living are asked");
        assert!(!landed || unit.action != flight::BRAKE, "never while braking");
        landed
    }

    /// BoardTransport's entry (case 0x3fa; `FUN_00543b07`, `FUN_005e8715`): out of its airport's
    /// queues (and of no other's), and into the airport, full or not (`LoadOccupant_005e8715` with its force
    /// flag, 005fbd4b; a landing is kept while the free room is no lower than minus the
    /// airplane's size, 005440bd): held there, its airport now the
    /// one holding it (`u+0x1d8`), `u+0x1d4` cleared. Taken off the map it goes Idle with its
    /// goals as they are (`World::take_off_map`): the landing's own leaves the queue, and an
    /// exploration waiting behind it comes up, for the airport to launch it on again. Without
    /// a goal (its landing's gone already) that call is skipped (005ef984) and it stays in
    /// BoardTransport inside, drawing nothing: off the active list (`DeactivateUnit` 00530913)
    /// its script never gets to BoardedTransport (NeoEE, fleet game 212, tick 6560).
    pub(super) fn board_airport(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let airport = self.own_airport(&unit);
        if let Some(id) = unit.airport {
            self.leave_airport(index, id);
        }
        self.unit_mut(index).airport = None;
        // Aboard or not, its cruise altitude (`+0x210`) goes back to 0 (005fc2b5).
        self.unit_mut(index).attitude.altitude = 0.0;
        let Some(host) = airport else { return };
        let holder = self.units()[crate::map::index(host)];
        let last = self.last_boarded(holder.id);
        let flier = self.unit_mut(index);
        // Loaded onto the airport's occupant list, behind those already in (`FUN_005e8715`).
        (flier.boarded, flier.ferry) = (last + 1, Ferry::Carried { transport: holder.id });
        self.rosters.mark(crate::rosters::Mark::Carried, index);
        self.take_off_map(index, (holder.x, holder.y));
        // Inside, it takes commands again (`+0x335`, 005fbd58). Nothing there clears its yaw and
        // pitch rates (`+0x17c`, `+0x180`): its next takeoff starts from them.
        self.unit_mut(index).deaf = false;
        assert!(self.units()[crate::map::index(index)].held, "inside the airport");
        assert!(self.aboard(holder.id).0 > 0, "the airport holds it");
        let left = unit.airport.is_none_or(|id| {
            self.air_queues.all().iter().all(|p| p.airport != id || p.airplane != unit.id)
        });
        assert!(left, "out of its airport's queues");
    }
}

/// An airport in a list by distance: its index, the squared distance, its landing room and the
/// place it joined at.
type Listed = (u32, u32, i64, (u32, u32));

/// The first of the airports `listed`, nearest first, with room for `size`.
fn first_with_room(listed: &[Listed], size: u32) -> Option<u32> {
    let found = listed.iter().find(|(_, _, free, _)| *free >= i64::from(size));
    assert!(listed.len() <= LISTED_MAX, "a bounded list");
    assert!(listed.windows(2).all(|pair| pair[0].1 <= pair[1].1), "nearest first");
    found.map(|(at, _, _, _)| *at)
}

/// The share of its flight height an airplane climbs above its airport before its takeoff is
/// over (`DAT_00825508`).
const CLEAR_HEIGHT_SHARE: f32 = 0.05;
/// The squared distance from its carrier past which an airplane's takeoff is over
/// (`DAT_0082acdc`).
const CLEAR_DISTANCE_SQUARED: f32 = 6.0;

/// The share of its flight height, from the ground's zero, below which an airplane still in the
/// takeoff queue of an airport that is lost crashes (`DAT_008254d4`, `DivertLandings` 00543884).
const LOST_HEIGHT_SHARE: f32 = 0.35;

/// Whether airplane `unit` of class `class`, queued to take off from an airport that is lost,
/// is still too low to fly on (`EEAirTrafficControl::DivertLandings` 00543884): its height
/// itself, not above the airport, under `LOST_HEIGHT_SHARE` of its flight height, for an
/// airport's airplane and a carrier's alike. Unlike [`off_runway`], which ends a takeoff.
fn low_at_loss(unit: &Unit, class: &crate::classes::Class) -> bool {
    use crate::scalar::X87;
    assert!(unit.z.is_finite(), "a height");
    assert!(class.flight.height.is_finite(), "a class's flight height");
    X87::load(unit.z) < X87::load(class.flight.height) * LOST_HEIGHT_SHARE
}

/// Whether taking-off airplane `unit` of class `class` has left `airport`'s runway
/// (`AirplaneIsOffRunway_0054356c`): out of the airport and, for an airport's airplane, at
/// least a twentieth of its flight height above the airport (the sum on the stack); for a
/// carrier's (air traffic kind 2), more than √6 from it, the height counted
/// (`GETransformation::DistanceSquaredTo`, compared unrounded).
fn off_runway(unit: &Unit, class: &crate::classes::Class, airport: &Unit) -> bool {
    use crate::scalar::X87;
    assert!(unit.z.is_finite(), "a height");
    assert!(airport.z.is_finite(), "an airport's height");
    let clear = if class.air_traffic_kind == crate::airplane::CARRIER_TRAFFIC {
        let off = |a: f32, b: f32| X87::load(a) - b;
        let (dz, dy, dx) = (off(airport.z, unit.z), off(airport.y, unit.y), off(airport.x, unit.x));
        dx * dx + dy * dy + dz * dz > CLEAR_DISTANCE_SQUARED
    } else {
        let height = X87::load(class.flight.height) * CLEAR_HEIGHT_SHARE + airport.z;
        X87::load(unit.z) >= height
    };
    clear && !unit.held
}

impl World<'_> {
    /// The original's air traffic control checksum for one player (`GetChecksum` 005432d3, both
    /// of its controllers, the checksum's bit 0x40): the airports' room and the airplanes'
    /// size, each serving airport's id, and each queued airplane's id plus its request kind (1
    /// to land, 0 to take off). Ids are the port's **[port]**; a sum, so no order counts.
    pub fn air_traffic_checksum(&self, player: u8) -> u32 {
        let (room, used) = self.air_totals(player);
        // The original adds the two signed words in 32 bits, so the sum's low word is taken.
        let [a, b, c, d, ..] = (room + used).to_le_bytes();
        let mut sum = u32::from_le_bytes([a, b, c, d]);
        for (_, unit) in self.airports().filter(|(_, u)| u.owner == player) {
            if self.in_air_control(unit) {
                sum = sum.wrapping_add(unit.id);
            }
        }
        for place in self.air_queues.all() {
            let airport = self.airport_index(Some(place.airport));
            let theirs =
                airport.is_some_and(|at| self.units()[crate::map::index(at)].owner == player);
            if theirs {
                let kind = u32::from(place.queue == traffic::LANDING);
                sum = sum.wrapping_add(place.airplane).wrapping_add(kind);
            }
        }
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(room + used < i64::from(u32::MAX), "bounded totals");
        sum
    }
}

/// Which of an airport's sorties an airplane of `family` takes (`virtual_55` 00600a5c).
pub(super) fn sortie_kind(family: i32) -> usize {
    let kind = match family {
        FIGHTER_FAMILY => 0,
        BOMBER_FAMILY => 1,
        _ => 2,
    };
    assert!(kind < 3, "three kinds");
    assert!(kind != 1 || family == BOMBER_FAMILY, "bombers by family");
    assert!(kind != 0 || family == FIGHTER_FAMILY, "fighters by family");
    kind
}

impl World<'_> {
    /// The airplane's place in its own airport's landing queue (`landing`) or takeoff queue
    /// (that of `u+0x1d4`, whichever others it stands in), counted from 0 at the front
    /// (`EEAirTrafficControl::QueuePosition` 00543472); none when it is not in that queue or its
    /// airport no longer serves.
    pub(crate) fn queue_position(&self, unit: &Unit, landing: bool) -> Option<u32> {
        let kind = if landing { traffic::LANDING } else { traffic::TAKEOFF };
        let airport = unit.airport?;
        self.airport_index(Some(airport))?;
        let position = self.air_queues.queue(airport, kind).position(|id| id == unit.id)?;
        let position = u32::try_from(position).expect("bounded");
        assert!(crate::map::index(position) < PLACES_MAX, "a place of the list");
        assert!(position < self.takeoff_or_landing_length(airport, kind), "in the queue");
        Some(position)
    }

    /// How many airplanes wait in queue `kind` of the airport `id`.
    fn takeoff_or_landing_length(&self, id: u32, kind: u8) -> u32 {
        let length = u32::try_from(self.air_queues.queue(id, kind).count()).expect("bounded");
        assert!(crate::map::index(length) <= PLACES_MAX, "bounded");
        assert!(kind == traffic::LANDING || kind == traffic::TAKEOFF, "a queue");
        length
    }

    /// How many airplanes wait in the airport's takeoff queue
    /// (`EEAirTrafficControl::TakeoffQueueLength` 00543450).
    pub(crate) fn takeoff_queue_length(&self, airport: u32) -> u32 {
        let host = &self.units()[crate::map::index(airport)];
        let length = self.takeoff_or_landing_length(host.id, traffic::TAKEOFF);
        assert!(self.class_of(host).airport || length == 0, "only airports have queues");
        assert!(crate::map::index(length) <= self.air_queues.all().len(), "among all the places");
        length
    }

    #[cfg(test)]
    /// One pass of every air traffic control, before the units update
    /// (`EEAirTrafficControl::Update` 0054401a, from each player's upkeep `FUN_0055c0c5`):
    /// first the queues of airports that no longer serve are emptied (`UnregisterAirport`);
    /// then each serving airport, player by player, kind by kind and in the order they joined
    /// ([`crate::air_controls`]), runs its landing queue and then its takeoff queue: the flag
    /// that would skip the second comes from a stub that answers no (004b6f21).
    pub(crate) fn air_traffic(&mut self) {
        for player in 0..u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("a few slots") {
            self.air_traffic_of(player);
            self.check_air_controls(player);
        }
    }

    /// Player `player`'s air traffic controls in its upkeep (`FUN_0055c0c5`): its lost
    /// airports' queues emptied, its airports registered, then each of its controls' airports
    /// in order.
    pub(crate) fn air_traffic_of(&mut self, player: u8) {
        for _ in 0..PLACES_MAX {
            // An airplane is its airport's control's own, so its owner tells whose the queue is;
            // of one deleted nothing is left to tell, and its place goes with the airport's.
            let lost = self.air_queues.all().iter().find_map(|place| {
                let plane = self.queued_slot(place.airplane);
                let plane = plane.map(|at| self.units()[crate::map::index(at)]);
                let ours = plane.is_none_or(|plane| plane.owner == player);
                let gone = ours && self.airport_index(Some(place.airport)).is_none();
                gone.then(|| (place.airport, plane.map_or((0, 0), |plane| plane.tile())))
            });
            let Some((airport, tile)) = lost else { break };
            assert!(self.airport_index(Some(airport)).is_none(), "it serves no more");
            let before = self.air_queues.all().len();
            self.unregister_airport(airport, tile);
            assert!(self.air_queues.all().len() <= before, "each diverted asks once");
        }
        self.register_airports_of(player);
        let mut last = None;
        for _ in 0..self.unit_count {
            let Some((key, airport)) = self.next_control(last) else { break };
            last = Some(key);
            if key.0 < player {
                continue;
            }
            if key.0 > player {
                break;
            }
            let host = self.units()[crate::map::index(airport)];
            if !host.alive || host.spent() {
                // A carrier that sank leaves in its turn (0054401a), and so does an airport that
                // stands with no hit points.
                self.unregister_airport(host.id, self.anchor(&host));
                self.unit_mut(airport).registered =
                    if host.alive { crate::air_controls::LEFT } else { 0 };
                continue;
            }
            self.update_landing_queue(airport);
            self.update_takeoff_queue(airport);
        }
        // An airplane taken off the map on its way in (`World::lift`, a trigger's or a
        // calamity's) stays in its landing queue, Idle, until the control drops it: one airplane
        // a queue an update, as `FUN_005440bd` returns after each it drops.
    }

    /// An airport that died or froze leaves its air traffic control (`UnregisterAirport`
    /// 00543a92, `DivertLandings` 00543884): its takeoffs still low crash ([`low_at_loss`]),
    /// one inside the airport left to the airport's own end; each of
    /// its landings, front to back, goes to the nearest other airport of its player's with
    /// room for it, measured from the lost airport at `from`, and asks it to land
    /// (RequestLanding), or crashes; every one leaves the lost airport's queues. The airports
    /// are listed once, so each airplane is sent by the room there was before the first went;
    /// one whose airport has filled meanwhile is refused and finds another from where it flies.
    ///
    /// The dead leave its queues first (`AirportEntryPurgeDead_00542eb1`), and its room leaves
    /// the control's total (`ATC+0x18`) before its landings are sent on, though it is still
    /// listed: with the airplanes too many for the room left, each one sent on is refused and
    /// crashes.
    pub(crate) fn unregister_airport(&mut self, id: u32, from: (u32, u32)) {
        let outer = self.air_queues.leaving.replace(id);
        self.drop_dead_places(id);
        self.divert_landings(id, from);
        self.air_queues.leaving = outer;
        assert!(self.air_queues.all().iter().all(|p| p.airport != id), "emptied");
        assert!(outer != Some(id), "it leaves once");
    }

    /// `AirportEntryPurgeDead_00542eb1`: the dead leave the airport's two queues.
    fn drop_dead_places(&mut self, id: u32) {
        for queue in [traffic::LANDING, traffic::TAKEOFF] {
            for _ in 0..PLACES_MAX {
                let mut places = self.air_queues.queue(id, queue);
                let dead = places.position(|plane| {
                    let plane = self.queued_slot(plane);
                    plane.is_none_or(|at| self.units()[crate::map::index(at)].hit_points < 1)
                });
                drop(places);
                let Some(n) = dead else { break };
                self.air_queues.erase(id, queue, n);
            }
        }
        assert!(self.air_queues.leaving == Some(id), "an airport that leaves");
        assert!(self.air_queues.all().len() <= PLACES_MAX, "bounded");
    }

    /// `DivertLandings` 00543884 and the emptying of both queues after it
    /// ([`World::unregister_airport`]).
    fn divert_landings(&mut self, id: u32, from: (u32, u32)) {
        let lost = self.index_of(id).map(|at| self.units()[crate::map::index(at)]);
        let from = lost.map_or(from, |lost| self.anchor(&lost));
        for n in 0..PLACES_MAX {
            let Some(plane) = self.air_queues.queue(id, traffic::TAKEOFF).nth(n) else { break };
            let Some(plane) = self.queued_slot(plane) else { continue };
            let unit = self.units()[crate::map::index(plane)];
            let low = low_at_loss(&unit, self.class_of(&unit));
            if unit.alive && unit.hit_points > 0 && !unit.held && low {
                self.crash(plane);
            }
        }
        // The lost airport itself is never listed (005431ad skips it): one a trigger takes off
        // its area (005b35c1) still stands.
        let first = {
            let mut landings = self.air_queues.queue(id, traffic::LANDING);
            landings.find_map(|plane| self.queued_slot(plane))
        };
        let except = self.index_of(id);
        let (listed, count) = first.map_or(([Listed::default(); LISTED_MAX], 0), |plane| {
            self.airports_with_room(&self.units()[crate::map::index(plane)], from, except)
        });
        for n in 0..PLACES_MAX {
            let Some(plane) = self.air_queues.queue(id, traffic::LANDING).nth(n) else { break };
            let Some(plane) = self.queued_slot(plane) else { continue };
            let unit = self.units()[crate::map::index(plane)];
            if !unit.alive || unit.spent() {
                continue;
            }
            let size = self.kind(unit.owner, unit.class).population;
            let Some(other) = first_with_room(&listed[..count], size) else {
                self.crash(plane);
                continue;
            };
            self.unit_mut(plane).airport = Some(self.units()[crate::map::index(other)].id);
            self.enter(plane, flight::REQUEST_LANDING);
        }
        // Only now does everyone leave its queues, their clearances gone (00542d4e with none
        // named), before the airport leaves the control.
        for _ in 0..PLACES_MAX {
            let place = self.air_queues.all().iter().find(|p| p.airport == id);
            let Some(plane) = place.map(|p| p.airplane) else { break };
            if let Some(at) = self.queued_slot(plane) {
                self.unit_mut(at).cleared = false;
            }
            self.air_queues.retain(|p| p.airport != id || p.airplane != plane);
        }
        assert!(self.air_queues.all().iter().all(|p| p.airport != id), "emptied");
        assert!(from.0 < self.map().side() && from.1 < self.map().side(), "a tile of the map");
    }

    /// The airport's landing queue (`UpdateLandingQueue` 005440bd): front to back, every
    /// airplane is cleared to land, up to the first that is dead or has landed (Idle,
    /// `AirplaneHasLanded_0054352e`), which leaves the queue and ends the walk; one whose
    /// airport's landing room has fallen below minus its size goes to the nearest other
    /// airport with room for it, measured from this one, or crashes.
    ///
    /// One sent elsewhere keeps its place here (`Request` takes it out of the other's queues
    /// alone), and one that leaves keeps its clearance: only the takeoff queue takes it back.
    fn update_landing_queue(&mut self, airport: u32) {
        let host = self.units()[crate::map::index(airport)];
        for n in 0..PLACES_MAX {
            let Some(id) = self.air_queues.queue(host.id, traffic::LANDING).nth(n) else { break };
            // With at least 1 hit point (0054412a), so one standing with none leaves too.
            let living = |at: &u32| {
                let plane = &self.units()[crate::map::index(*at)];
                plane.alive && plane.hit_points > 0
            };
            let Some(plane) = self.queued_slot(id).filter(living) else {
                self.air_queues.erase(host.id, traffic::LANDING, n);
                break;
            };
            self.unit_mut(plane).cleared = true;
            let unit = self.units()[crate::map::index(plane)];
            if self.has_landed(&unit) {
                self.air_queues.erase(host.id, traffic::LANDING, n);
                break;
            }
            let size = self.kind(unit.owner, unit.class).population;
            if self.landing_room(airport) >= -i64::from(size) {
                continue;
            }
            let other = self.nearest_with_room(&unit, size, self.anchor(&host), Some(airport));
            if other.is_some_and(|at| self.request(plane, at, traffic::LANDING)) {
                self.enter(plane, flight::REQUEST_LANDING);
            } else {
                self.crash(plane);
            }
        }
        assert!(self.units()[crate::map::index(airport)].alive, "a serving airport");
        assert!(self.class_of(&host).airport, "an airport's queue");
    }

    /// The airport's takeoff queue (`UpdateTakeoffQueue` 005442cd): only the front airplane is
    /// cleared; it leaves the queue, and its clearance goes, once dead or off this airport's
    /// runway, and the next is looked at.
    fn update_takeoff_queue(&mut self, airport: u32) {
        let id = self.units()[crate::map::index(airport)].id;
        for _ in 0..PLACES_MAX {
            let Some(front) = self.air_queues.queue(id, traffic::TAKEOFF).next() else { break };
            if let Some(plane) = self.queued_slot(front) {
                let unit = self.units()[crate::map::index(plane)];
                let host = self.units()[crate::map::index(airport)];
                // With less than 1 hit point (005442cd), as one a change of owner left may stand.
                let dead = !unit.alive || unit.spent();
                let gone = dead || off_runway(&unit, self.class_of(&unit), &host);
                self.unit_mut(plane).cleared = !gone;
                if !gone {
                    break;
                }
            }
            self.air_queues.erase(id, traffic::TAKEOFF, 0);
        }
        assert!(self.units()[crate::map::index(airport)].alive, "a serving airport");
        assert_eq!(self.units()[crate::map::index(airport)].id, id, "the same");
    }

    /// An airport's launch (`AirplaneAvailableToLaunch`, `WaitForTakeoffClearance`,
    /// `LaunchNextAirplane` `FUN_0060147b`): with its takeoff queue empty, the first airplane
    /// it holds at full health with a goal of its own, or a command of the airport's for its
    /// kind, asks to take off (`Request` with kind 0) and waits inside; once the air traffic
    /// control has cleared it at the front of the queue, it is put on the runway facing along
    /// it and takes off.
    pub(crate) fn launch_airplane(&mut self, airport: u32) {
        let host = self.units()[crate::map::index(airport)];
        assert!(self.serves_air_traffic(&host), "only a serving airport launches");
        let front = self.air_queues.queue(host.id, traffic::TAKEOFF).next();
        if let Some(front) = front.and_then(|id| self.queued_slot(id)) {
            let plane = self.units()[crate::map::index(front)];
            let inside = plane.ferry == (Ferry::Carried { transport: host.id });
            if plane.alive && plane.cleared && inside {
                self.put_on_runway(airport, front);
            }
            return;
        }
        let ready = self.marked(crate::rosters::Mark::Carried).find(|(_, u)| {
            let class = self.kind(u.owner, u.class);
            u.alive
                && u.ferry == (Ferry::Carried { transport: host.id })
                && u.action != 0
                && u.hit_points == class.hit_points
                && (u.goal.is_some() || host.sorties[sortie_kind(class.family)].is_some())
        });
        let Some((index, _)) = ready else { return };
        // Refused when its own kind's control does not list this airport; it is asked again.
        let granted = self.request(index, airport, traffic::TAKEOFF);
        assert_eq!(self.takeoff_queue_length(airport), u32::from(granted), "it alone waits");
    }

    /// `LaunchNextAirplane`'s launch (0060147b): the airplane leaves the airport onto its runway
    /// (`UnloadOccupant_005eed30`), takes its own goals or the airport's commands for its kind,
    /// and takes off.
    pub(super) fn put_on_runway(&mut self, airport: u32, index: u32) {
        let host = self.units()[crate::map::index(airport)];
        let plane = self.units()[crate::map::index(index)];
        // Facing along the runway (`FUN_0060147b`: 0, π, −π/2 or π/2 by the layout), or on a
        // carrier (air traffic kind 2) along its deck (`crate::behavior::carriers`).
        let (yaw, (x, y, z)) = if self.carrier_based(&host) {
            let (yaw, point) = self.deck_launch(&host, index);
            (yaw, (point[0], point[1], point[2]))
        } else {
            let yaw = match self.runway(&host).1 {
                layout::NORTH => 0.0,
                layout::SOUTH => crate::scalar::PI,
                layout::EAST => -crate::scalar::HALF_PI,
                _ => crate::scalar::HALF_PI,
            };
            // The footprint's middle, on the ground of the airport's own tile (`+0x14`'s
            // `+0x10`), whatever height the airplane had inside.
            let corner = self.anchor(&host);
            (yaw, (host.x, host.y, self.map().lowest(corner.0, corner.1)))
        };
        let flier = self.unit_mut(index);
        (flier.held, flier.x, flier.y, flier.z) = (false, x, y, z);
        // Its orientation is set whole, the pitch level (0060147b: the yaw, 0 and 0), its rates
        // as they were.
        (flier.yaw, flier.attitude.pitch, flier.speed) = (yaw, 0.0, 0.0);
        self.moved(index);
        // Back on the map, it joins the active list at the back (`UnloadOccupant_005eed30`),
        // and a person's goes Idle there, which takes the goal at its head off the queue and
        // lets it out of its group; a computer player's flier does not.
        self.request_join(index);
        self.sight(index, true);
        if self.is_human(plane.owner) {
            self.go_idle(index);
        }
        let flier = self.unit_mut(index);
        (flier.ferry, flier.boarded) = (Ferry::None, 0);
        // Only then its goals; with neither a goal nor a command it goes back inside, behind
        // those already in, and out of the queue (`LoadOccupant_005e8715`,
        // `RemoveQueuedAirplane_00542b1e`; `crate::behavior::launch_copies`).
        if !self.take_launch_goals(index, &host) {
            let last = self.last_boarded(host.id);
            let flier = self.unit_mut(index);
            (flier.boarded, flier.ferry) = (last + 1, Ferry::Carried { transport: host.id });
            self.take_off_map(index, (host.x, host.y));
            return self.leave_takeoff_queue(index);
        }
        self.unit_mut(index).airport = Some(host.id);
        self.enter(index, flight::TAKEOFF);
        assert!(!self.units()[crate::map::index(index)].held, "out on the runway");
        assert_eq!(self.aboard(plane.id).0, 0, "it carries nobody");
        assert!(plane.held, "it was held inside");
    }

    /// Airplane `index` leaves the takeoff queue it waits in, its clearance gone
    /// (`EEAirTrafficControl::RemoveQueuedAirplane_00542b1e`).
    fn leave_takeoff_queue(&mut self, index: u32) {
        let id = self.units()[crate::map::index(index)].id;
        let queued = |p: &&Place| p.airplane == id && p.queue == traffic::TAKEOFF;
        if let Some(Place { airport, .. }) = self.air_queues.all().iter().find(queued).copied() {
            let place = self.air_queues.queue(airport, traffic::TAKEOFF).position(|p| p == id);
            self.air_queues.erase(airport, traffic::TAKEOFF, place.expect("found there"));
            self.unit_mut(index).cleared = false;
        }
        assert!(self.air_queues.all().iter().filter(queued).count() == 0, "a launch at a time");
        assert_eq!(self.units()[crate::map::index(index)].id, id, "the same airplane");
    }

    /// Player `player` gives its airport `airport` command `command` at `tile`, on unit
    /// `target` if any (`EEMSetAirportCommand::Execute` 004bd8c9), for fighters (8, 14),
    /// bombers (9, 13), the rest (10, 12), or all three (15): each kind's queue is emptied first
    /// unless `append` (`+0x20`), then the goal joins it (`crate::queue_tails`). Commands 12 to
    /// 15 also start a timer of 60 s on the queue, which nothing asks of an airport: only an
    /// airplane's update ends a queue by its timer (005fe811).
    ///
    /// A named target that is not found gives no command at all. One found becomes an attack
    /// when it is another player's whose owner is at war with the sender (the target owner's
    /// stance, `owner+0x9e4 + 4·sender`), the sender sees it (`IsUnitVisibleToPlayer_00631b64`
    /// with 1, whole-map sight counting), and either the command is 15 or the planes can hurt
    /// it: its class may be targeted (slot 26, not a scenario flare) and the family table's
    /// entry for its family is above 0 in column 12 for the fighters' commands (8, 14), else
    /// column 0. Anything else is a move to the tile. So 15 skips only the damage test.
    pub(crate) fn order_airport_command(
        &mut self,
        player: u8,
        (airport, command, append): (u32, u8, bool),
        tile: (u16, u16),
        target: Option<u32>,
    ) {
        let Some(index) = self.owned(player, airport) else { return };
        let side = self.map().side();
        let on_map = u32::from(tile.0) < side && u32::from(tile.1) < side;
        // Only the Airport (object 0x42) takes it: a carrier selected is passed over (004bda2e).
        let host = self.units()[crate::map::index(index)];
        let carrier = crate::graphical_goals::CARRIERS.contains(&host.class);
        if carrier || !self.class_of(&host).airport || !on_map {
            return;
        }
        let kinds: &[usize] = match command {
            8 | 14 => &[0],
            9 | 13 => &[1],
            10 | 12 => &[2],
            15 => &[2, 1, 0],
            _ => return,
        };
        let found = match target {
            Some(id) => match self.unit(id).copied().filter(|t| t.alive) {
                Some(unit) => Some(unit),
                None => return,
            },
            None => None,
        };
        let enemy = found.filter(|t| self.airport_attacks(player, command, t));
        let target = match enemy {
            // On a gate, at its part nearest the airport (the goal's constructor 0060ad45).
            Some(t) => {
                let part = self.attacked_part(airport, &t);
                let tile = self.attack_tile(self.unit(part).unwrap_or(&t));
                Target::Unit { id: part, tile }
            }
            // The message's point itself (`crate::clicked_point`).
            None => Target::Location {
                x: tile.0,
                y: tile.1,
                point: self.clicked(player, tile).map_or(super::Point::Centre, |(x, y)| {
                    super::Point::exact(f32::from_bits(x), f32::from_bits(y), 0.0)
                }),
                facing: super::Facing::NONE,
            },
        };
        let goal = Goal { target, player: true, attempts: 0 };
        for kind in kinds {
            // `ClearGoalQueue_005e9664` empties the kind's queue and lets its airplanes go.
            if append {
                let _ = self.append_sortie(index, *kind, goal);
            } else {
                self.replace_sorties(index, *kind, goal);
            }
            // Appended or not, a timed command starts its queue's minute anew.
            if command >= 12 {
                self.rally_timer_restart(index, *kind);
            }
        }
        assert!(kinds.len() <= 3, "three kinds at most");
        assert!((8..=15).contains(&command), "a command the airport takes");
        let head = self.units()[crate::map::index(index)].sorties[kinds[0]];
        assert!(head == goal || (append && head.is_some()), "kept");
    }

    /// Whether airport command `command` from `player` attacks `target` rather than moving to
    /// its tile (the test in `EEMSetAirportCommand::Execute` 004bd8c9, before the goal).
    fn airport_attacks(&self, player: u8, command: u8, target: &Unit) -> bool {
        let class = self.class_of(target);
        let hostile = target.owner != player && self.at_war(target.owner, player);
        let seen = hostile && crate::triggers::conditions::visible_to(self, target, player, true);
        let column = if matches!(command, 8 | 14) { FIGHTER_COLUMN } else { 0 };
        let targetable = !self.rules.catalog.in_set(crate::conversion::FLARE_SET, target.class);
        let hurts = targetable
            && self.rules.combat.family_fraction(class.family, column, Handicap::None) > 0.0;
        let attacks = seen && (hurts || command == 15);
        assert!(!attacks || target.owner != player, "never the sender's own");
        assert!(!attacks || !target.held, "a seen target is on the map");
        attacks
    }

    /// Player `player` clears the commands of its unit `unit`
    /// (`EEMClearAirportCommands::Execute` 004b5518, for each selected unit): the Airport's four
    /// goal queues, or a carrier's (objects 0x7e and 0x7f) first two, are emptied, it enters
    /// AirportOpen, and its airplanes waiting Idle leave the takeoff queue; an airplane's queue
    /// 1 is emptied. Any other unit keeps its goals.
    pub(crate) fn order_clear_airport(&mut self, player: u8, unit: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        let found = self.units()[crate::map::index(index)];
        let class = self.class_of(&found);
        if class.unit_class == AIRPLANE {
            return self.queue_one_clear(index);
        }
        if !class.airport {
            return;
        }
        self.clear_goals(index);
        for kind in 0..3 {
            self.replace_sorties(index, kind, Goal::default());
        }
        // And it opens again (`EEMClearAirportCommands::Execute` sets AirportOpen and enters it).
        if self.units()[crate::map::index(index)].action != 0 {
            self.enter(index, super::launches::airport::AIRPORT_OPEN);
        }
        let _ = self.clear_queued_airplanes(index, None);
        let cleared = self.units()[crate::map::index(index)];
        assert!(cleared.sorties.iter().all(|g| !g.is_some()), "no commands left");
        assert!(cleared.alive, "a living airport");
        assert_eq!(cleared.owner, player, "a player clears its own");
    }

    /// Player `player` scrambles its airplane `unit` to `tile` (the airport's own, from the
    /// panel; `EEMScrambleAircraft::Execute` 004bc873): goal queues 0 and 1 are emptied and each
    /// takes a location at the tile's low corner (the message's whole numbers as floats), not
    /// the player's own order and engaging what it meets (`EEUGLocation_00614ce6(tile, 0, 0,
    /// …)`), and queue 1's timer is started or extended by a second (004bc90a). Its airport
    /// launches it on them. The original asks only for an airplane: one that has left its
    /// airport since the button was pressed takes the goal as it flies, its action going on.
    pub(crate) fn order_scramble(&mut self, player: u8, unit: u32, tile: (u16, u16)) {
        let Some(index) = self.index_of(unit) else { return };
        let plane = self.units()[crate::map::index(index)];
        let side = self.map().side();
        let on_map = u32::from(tile.0) < side && u32::from(tile.1) < side;
        let airplane = self.class_of(&plane).unit_class == AIRPLANE;
        if !plane.alive || plane.owner != player || !airplane || !on_map {
            return;
        }
        let point = crate::behavior::Point::exact(f32::from(tile.0), f32::from(tile.1), 0.0);
        let facing = crate::behavior::Facing::NONE.with_engage(true);
        let target = Target::Location { x: tile.0, y: tile.1, point, facing };
        let goal = Goal { target, player: false, attempts: 0 };
        self.clear_goals(index);
        self.queue_one_clear(index);
        self.append_goal(index, goal);
        self.unit_mut(index).queue_one = goal;
        self.queue_one_timer(index, crate::queue_one::SCRAMBLE_MILLISECONDS);
        let after = self.units()[crate::map::index(index)];
        assert!(after.queue_one == goal, "queue 1 holds the move");
        assert_eq!(after.goal, goal, "its goal");
        assert_eq!(after.held, plane.held, "where it was");
    }

    /// Player `player` sends its airplane `unit` back to base at `airport`
    /// (`EEMReturnToBase::Execute` 004bc0f7, applied to each selected unit): an airplane (unit
    /// class 3) with flight time left takes the airport as its own (`SetAirport_005f0755`; the
    /// object is not tested further, so any unit of the world serves), and without `keep` (the
    /// message's flag `+0x14`, Shift) its flight time is cut to 0, so FlightTimeAlarm brings it
    /// down at once. With `keep` it flies on and lands there when its time is up. An airplane
    /// on the ground (no flight time) is left alone.
    pub(crate) fn order_return_to_base(&mut self, player: u8, unit: u32, airport: u32, keep: bool) {
        let Some(index) = self.owned(player, unit) else { return };
        if self.unit(airport).is_none() {
            return;
        }
        let plane = self.units()[crate::map::index(index)];
        if self.class_of(&plane).unit_class != 3 || plane.flight_milliseconds == 0 {
            return;
        }
        let flier = self.unit_mut(index);
        flier.airport = Some(airport);
        if !keep {
            flier.flight_milliseconds = 0;
        }
        let after = self.units()[crate::map::index(index)];
        assert_eq!(after.airport, Some(airport), "its new home");
        assert!(keep || after.flight_milliseconds == 0, "cut short without the flag");
        assert!(!keep || after.flight_milliseconds == plane.flight_milliseconds, "kept with it");
    }
}

/// Whether a landing airplane at `along` the runway's axis, `off` it, is near enough to the test
/// point `test` to fly to the approach first (`FUN_005fd3d6` at 005fd490 to 005fd4b2, and its
/// three siblings): both differences, their squares and the sum stay on the stack, and so does
/// `2.5·radius`.
fn near_glide(along: f32, test: crate::scalar::X87, off: crate::scalar::X87, radius: f32) -> bool {
    let apart = crate::scalar::X87::load(along) - test;
    let squared = apart * apart + off * off;
    assert!(squared >= 0.0, "a square");
    assert!(radius >= 0.0, "a turning radius");
    squared <= crate::scalar::X87::load(radius) * DETOUR_REACH
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::aircraft::tests::{land_one, spawn_circling, until, with_airfield};
    use super::*;
    use std::vec::Vec;

    /// The landing's near test is made unrounded (005fd490 to 005fd4b2): these four airplanes sit
    /// within a rounding of `√(2.5·r)` of the test point, and the sums done by hand in doubles
    /// fall 1.4e-7, 1.7e-7 and 4.4e-7 inside `2.5·r`, and 3.0e-7 past it, where a difference
    /// rounded to `f32` first falls on the other side each time.
    #[test]
    fn the_near_glide_test_is_unrounded() {
        use crate::scalar::X87;
        for (radius, along, approach, glide, off, near) in [
            (12.0f32, 0xbe63_e64au32, 43.5f32, 0x4244_b529u32, 0.5f32, true),
            (9.0, 0xbfdf_78e9, 30.5, 0x4213_87df, 1.0, true),
            (11.0, 0x3fd2_169b, 41.5, 0x4234_50bb, 0.5, true),
            (10.0, 0xbef6_267f, 35.5, 0x4223_ec4d, 0.0, false),
        ] {
            let test = X87::load(approach) - f32::from_bits(glide);
            let along = f32::from_bits(along);
            assert_eq!(near_glide(along, test, X87::load(off), radius), near, "radius {radius}");
        }
    }

    /// When a takeoff is over (`AirplaneIsOffRunway_0054356c`): a twentieth of the flight height
    /// above the airport for an airport's airplane, inclusive; more than √6 from its carrier for
    /// a carrier's, whatever its height; never while inside.
    #[test]
    fn a_takeoff_ends_above_the_airport_or_off_the_carrier() {
        let mut class = crate::classes::Class::default();
        class.flight.height = 10.0;
        let airport = Unit { x: 5.5, y: 5.5, z: 1.0, ..Unit::default() };
        let at = |x: f32, z: f32| Unit { x, y: 5.5, z, ..Unit::default() };
        assert!(!off_runway(&at(9.5, 1.4), &class, &airport), "far along but low");
        assert!(off_runway(&at(5.5, 1.75), &class, &airport), "high enough");
        assert!(!off_runway(&Unit { held: true, ..at(5.5, 1.75) }, &class, &airport), "inside");
        class.air_traffic_kind = crate::airplane::CARRIER_TRAFFIC;
        assert!(!off_runway(&at(7.5, 1.0), &class, &airport), "4 is within 6");
        assert!(off_runway(&at(8.0, 1.0), &class, &airport), "6.25 is past it");
        assert!(off_runway(&at(7.5, 3.0), &class, &airport), "its height counts");
    }

    /// Return to base (`EEMReturnToBase::Execute` 004bc0f7): an airplane in flight takes the
    /// named airport as its own; plain, its flight time is cut to 0 and it comes down there; with
    /// the flag (`Queued::ReturnToBase`) its time is kept. An airplane with no flight time left
    /// is not touched. Two runs end alike.
    #[test]
    fn return_to_base_sets_the_airport_and_cuts_the_flight() {
        use crate::command::{Action, Command, Queued};
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_airfield(|world| {
                let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let plane = spawn_circling(world, (6.5, 6.5));
                let other = spawn_circling(world, (7.5, 6.5));
                for unit in [plane, other] {
                    let index = world.index_of(unit).unwrap();
                    world.unit_mut(index).flight_milliseconds = 60_000;
                    world.unit_mut(index).airport = None;
                }
                world.step();
                let submit = |world: &mut World<'_>, sequence: u32, action: Action| {
                    let command = Command { tick: world.tick(), player: 1, sequence, action };
                    world.submit(command).unwrap();
                };
                let kept = Queued::ReturnToBase { airport };
                submit(world, 0, Action::Queue { unit: other, order: kept });
                submit(world, 1, Action::ReturnToBase { unit: plane, airport });
                world.step();
                let (cut, held) = (*world.unit(plane).unwrap(), *world.unit(other).unwrap());
                assert_eq!((cut.airport, cut.flight_milliseconds), (Some(airport), 0), "cut");
                assert_eq!(held.airport, Some(airport), "its new home");
                assert!(held.flight_milliseconds > 59_000, "kept: {}", held.flight_milliseconds);
                let landed = until(world, 3_000, |w| w.unit(plane).unwrap().held);
                assert!(landed, "it came down at once");
                assert!(!world.unit(other).unwrap().held, "the other flies on");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// ReturnToBase tests nothing of the unit it is sent to (004bc0f7 finds it by its id alone),
    /// so an airplane sent to itself is its own airport, which is none that takes it: it comes
    /// down at another when its time is up, and the game has a checksum all the while. With the
    /// flag that keeps its flight time, as here, the airplane flies on as its own for long.
    #[test]
    fn an_airplane_sent_to_itself_lands_at_the_airport() {
        use crate::command::{Action, Command, Queued};
        with_airfield(|world| {
            world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 60_000;
            world.step();
            let order = Queued::ReturnToBase { airport: plane };
            let action = Action::Queue { unit: plane, order };
            let command = Command { tick: world.tick(), player: 1, sequence: 0, action };
            world.submit(command).unwrap();
            world.step();
            let sent = *world.unit(plane).unwrap();
            assert_eq!(sent.airport, Some(plane), "its own");
            assert_ne!(world.checksum(), 0, "hashed");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save_game(world, None, &mut bytes).unwrap();
            with_airfield(|loaded| {
                crate::save::load_game(loaded, None, &bytes[..length as usize]).unwrap();
                assert_eq!(loaded.unit(plane).unwrap().airport, Some(plane), "read back");
                assert_eq!(loaded.checksum(), world.checksum(), "one world");
            });
            world.unit_mut(index).flight_milliseconds = 0;
            let landed = until(world, 3_000, |w| w.unit(plane).unwrap().held);
            assert!(landed, "it came down");
        });
    }

    /// The airport command's target test (`EEMSetAirportCommand::Execute` 004bd8c9): command
    /// 15 on a seen enemy whose owner is at war with the sender attacks it; once that owner
    /// makes peace with the sender (whatever the sender's stance), 15 moves to the tile, as
    /// every command does; a named target that is gone gives no command at all.
    #[test]
    fn command_15_attacks_only_a_seen_enemy_at_war() {
        use crate::command::{Action, Command};
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let _watcher = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let enemy = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
            world.step();
            let order = |world: &mut World<'_>, sequence: u32, target: Option<u32>| {
                let (tile, append) = ((2, 2), false);
                let action = Action::AirportCommand { airport, command: 15, tile, target, append };
                world.submit(Command { tick: world.tick(), player: 1, sequence, action }).unwrap();
                world.step();
                world.unit(airport).unwrap().sorties
            };
            let attacks = |s: &Goal| matches!(s.target, Target::Unit { id, .. } if id == enemy);
            assert!(order(world, 0, Some(enemy)).iter().all(attacks), "an attack");
            assert!(order(world, 1, Some(0x0200_7777)).iter().all(attacks), "nothing changed");
            world.set_war(2, 1, false);
            assert!(world.at_war(1, 2), "the sender is still at war");
            let sorties = order(world, 2, Some(enemy));
            let moved = Target::location(2, 2);
            assert!(sorties.iter().all(|s| s.target == moved), "a move: {sorties:?}");
        });
    }

    /// `EEMSetAirportCommand::Execute` (004bda2e) gives the command to the selected Airports
    /// alone (object 0x42): a carrier, which has a runway too, takes none.
    #[test]
    fn a_carrier_takes_no_airport_command() {
        let carrier = crate::graphical_goals::CARRIERS[0];
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes.resize(usize::from(carrier) + 1, crate::classes::Class::default());
        fixture.classes[4].airport = true;
        fixture.classes[usize::from(carrier)] = fixture.classes[4];
        let mut world = fixture.world(1);
        let hosts = [(4, 3.5), (carrier, 9.5)]
            .map(|(class, x)| world.spawn(1, class, x, 5.5, None).unwrap());
        for host in hosts {
            world.order_airport_command(1, (host, 15, false), (2, 2), None);
        }
        let ordered = hosts.map(|h| world.unit(h).unwrap().sorties.iter().all(|s| s.is_some()));
        assert_eq!(ordered, [true, false], "the Airport's airplanes only");
        assert!(world.unit(hosts[1]).unwrap().sorties.iter().all(|s| !s.is_some()), "none");
    }

    /// Stop on an airplane in the air (`EEMStopActiveGroup::Execute`'s branch for unit class
    /// 3): it is not sent Idle, as other units are; flying to a point (PrepareToMove), it takes
    /// a location goal at its own tile instead and flies on. A soldier on the ground stops in
    /// Idle (`ResetToIdle_005f0c73`). Two runs end alike.
    #[test]
    fn a_stopped_airplane_keeps_flying() {
        use crate::command::{Action, Command};
        let mut runs = [(0u64, 0u32); 2];
        for run in &mut runs {
            with_airfield(|world| {
                world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
                let index = world.index_of(plane).unwrap();
                world.unit_mut(index).flight_milliseconds = 60_000;
                world.step();
                let submit = |world: &mut World<'_>, sequence: u32, action: Action| {
                    let command = Command { tick: world.tick(), player: 1, sequence, action };
                    world.submit(command).unwrap();
                };
                submit(world, 0, Action::Move { unit: plane, goal: (9, 9) });
                world.step();
                world.step();
                submit(world, 1, Action::Stop { unit: plane });
                world.step();
                let stopped = *world.unit(plane).unwrap();
                assert_ne!(stopped.action, crate::behavior::action::IDLE, "not grounded by a stop");
                assert!(world.flies(&stopped), "still in the air: {}", stopped.action);
                let Target::Location { x, y, point, .. } = stopped.goal.target else {
                    panic!("a location goal: {:?}", stopped.goal)
                };
                let corner = crate::behavior::Point::exact(f32::from(x), f32::from(y), 0.0);
                assert_eq!(point, corner, "the tile's low corner");
                let (dx, dy) = (i32::from(x) - 9, i32::from(y) - 9);
                assert!(dx != 0 || dy != 0, "not the old point");
                assert!(!stopped.goal.player, "not the player's");
                *run = (world.checksum(), world.random_state());
            });
        }
        assert_eq!(runs[0], runs[1], "the same seed, the same game");
    }

    /// The entries that clear the arrival flag (`+0x33f`) and the ones that leave it, read from
    /// `EEUCAirplane::EnterAction` (005fbba0; its only stores are at 005fbc94 and 005fc2ad):
    /// Descend's clears it, ContinueToDescend's does not (005fbdac). So a Stop given to an
    /// airplane that has just reached a waypoint coming down, which runs ContinueToDescend's
    /// entry again, pops the waypoint and leaves it arrived, and its turn that tick finds the
    /// next waypoint lower and goes to Descend (NeoEE, battle 32 of theme 10, tick 3329).
    #[test]
    fn a_stop_on_the_way_down_leaves_the_waypoint_reached() {
        with_airfield(|world| {
            world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let index = world.index_of(plane).unwrap();
            let flier = world.unit_mut(index);
            (flier.action, flier.arrived, flier.z) = (flight::CONTINUE_TO_DESCEND, true, 2.0);
            (flier.waypoint_count, flier.waypoint_next) = (3, 0);
            flier.waypoints[..3].copy_from_slice(&[(6, 6), (8, 6), (10, 6)]);
            flier.waypoint_heights[..3].copy_from_slice(&[2.0, 1.0, 0.5]);
            world.order_stop(1, plane);
            let stopped = *world.unit(plane).unwrap();
            assert_eq!(stopped.action, flight::CONTINUE_TO_DESCEND, "carrying on");
            assert_eq!((stopped.waypoints_left(), stopped.arrived), (2, true), "one popped");
            assert!(world.condition(index, 9012), "the next is lower: Descend follows");
            world.enter(index, flight::DESCEND);
            assert!(!world.unit(plane).unwrap().arrived, "Descend's entry clears it");
        });
    }

    /// Three airplanes ask the same airport to land, one after another: each joins the back of
    /// the landing queue, so their places are 0, 1 and 2, and the controller's checksum is the
    /// room, the airplanes' size, the airport's id, and each airplane's id plus 1.
    #[test]
    fn the_landing_queue_keeps_the_order_requests_joined_it() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let at = world.index_of(airport).unwrap();
            let planes = [(6.5, 6.5), (7.5, 6.5), (5.5, 6.5)].map(|at| spawn_circling(world, at));
            for plane in [planes[1], planes[2], planes[0]] {
                let index = world.index_of(plane).unwrap();
                assert!(world.request(index, at, traffic::LANDING), "room for each");
            }
            let place = |w: &World<'_>, p: u32| w.queue_position(w.unit(p).unwrap(), true);
            assert_eq!(planes.map(|p| place(world, p)), [Some(2), Some(0), Some(1)]);
            assert_eq!(place(world, airport), None, "the airport is in no queue");
            let tail = world.unit(planes[0]).unwrap();
            assert_eq!(world.queue_position(tail, false), None, "not in the takeoff queue");
            let ids = planes.iter().map(|p| p.wrapping_add(1)).fold(0u32, u32::wrapping_add);
            let sum = (15 + 3u32).wrapping_add(airport).wrapping_add(ids);
            assert_eq!(world.air_traffic_checksum(1), sum);
            assert_eq!(world.air_traffic_checksum(2), 0, "another player's is empty");
            // The out-of-sync dump lists the airport and its landing queue front to back
            // (00542fdb), each request with the airplane's id and 1 for a landing.
            let mut text = std::string::String::new();
            let counters = crate::parity::OriginalCounters::default();
            let mut room = std::vec![0; crate::oos_dump::ROOM_BYTES];
            world.write_out_of_sync_dump(counters, &mut room, &mut text).unwrap();
            let control = "EEAirTrafficControl::DumpOOSInformation - The";
            let airport_line = std::format!("{control} Airport 0 ID is #{airport:08x}");
            assert_eq!(text.lines().filter(|l| *l == airport_line).count(), 1, "{text}");
            for (place, plane) in [planes[1], planes[2], planes[0]].into_iter().enumerate() {
                let line = std::format!(
                    "{control} Landing Request {place} has a unit ID of #{plane:08x} with a \
                     request of 1"
                );
                assert!(text.lines().any(|l| l == line), "{line}");
            }
            world.air_traffic();
            assert!(planes.iter().all(|p| world.unit(*p).unwrap().cleared), "all cleared");
        });
    }

    /// Emptying an airport's goals lets its queued airplanes go (`ClearQueuedAirplanes`
    /// 00542bc2): those waiting to take off that are still Idle leave the queue and the
    /// airport's choice is forgotten; one already rolling stays, as do those coming in. Asked
    /// for one kind only, the others stay too.
    #[test]
    fn a_reset_airport_lets_its_queued_airplanes_go() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let at = world.index_of(airport).unwrap();
            let planes = [(6.5, 6.5), (7.5, 6.5), (5.5, 6.5)].map(|at| spawn_circling(world, at));
            let index = planes.map(|p| world.index_of(p).unwrap());
            let kinds = [traffic::TAKEOFF, traffic::TAKEOFF, traffic::LANDING];
            for (plane, kind) in index.into_iter().zip(kinds) {
                assert!(world.request(plane, at, kind), "room for each");
                world.unit_mut(plane).cleared = true;
            }
            world.unit_mut(index[0]).action = crate::behavior::action::IDLE;
            world.unit_mut(index[2]).action = crate::behavior::action::IDLE;
            world.unit_mut(at).launch = Some(planes[0]);
            let queues = |w: &World<'_>| planes.map(|p| w.traffic_of(p));
            let family = world.class_of(world.unit(planes[0]).unwrap()).family;
            let other = usize::from(family == FIGHTER_FAMILY);
            assert!(!world.clear_queued_airplanes(at, Some(other)), "none of that kind");
            assert_eq!(queues(world), kinds, "they stay");
            world.clear_goals(at);
            assert_eq!(queues(world), [traffic::NONE, traffic::TAKEOFF, traffic::LANDING]);
            assert!(!world.unit(planes[0]).unwrap().cleared, "its clearance gone");
            assert!(world.unit(planes[1]).unwrap().cleared, "the rolling one's kept");
            assert_eq!(world.unit(airport).unwrap().launch, None, "no choice");
        });
    }

    /// The landing queue's walk stops at the first airplane that has landed: it leaves the
    /// queue, and an airplane that joined behind it is not cleared until the next pass.
    #[test]
    fn a_landed_airplane_ends_the_walk_of_the_landing_queue() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let at = world.index_of(airport).unwrap();
            let first = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let second = world.spawn(1, 5, 7.5, 6.5, None).unwrap();
            for plane in [first, second] {
                let index = world.index_of(plane).unwrap();
                assert!(world.request(index, at, traffic::LANDING));
                world.unit_mut(index).action = flight::CIRCLE;
            }
            world.unit_mut(world.index_of(first).unwrap()).action = super::super::action::IDLE;
            world.air_traffic();
            let (front, behind) = (*world.unit(first).unwrap(), *world.unit(second).unwrap());
            assert_eq!(world.traffic_of(front.id), traffic::NONE, "it left");
            assert!(front.cleared, "its clearance kept (005440bd)");
            assert!(
                world.traffic_of(behind.id) == traffic::LANDING && !behind.cleared,
                "not yet looked at"
            );
            world.air_traffic();
            assert!(world.unit(second).unwrap().cleared, "cleared on the next pass");
            assert_eq!(world.queue_position(world.unit(second).unwrap(), true), Some(0));
        });
    }

    /// A unit made: its id and its slot.
    type Made = (u32, u32);

    /// Two airports, and airplanes at `points` flying: the airports' ids and slots, and the
    /// airplanes'.
    fn two_airports<const N: usize>(
        world: &mut World<'_>,
        points: [(f32, f32); N],
    ) -> ([Made; 2], [Made; N]) {
        let both = [(5.5, 3.5), (3.5, 9.5)].map(|(x, y)| world.spawn(1, 6, x, y, None).unwrap());
        let planes = points.map(|(x, y)| world.spawn(1, 5, x, y, None).unwrap());
        let slot = |world: &World<'_>, id| (id, world.index_of(id).unwrap());
        let (both, planes) = (both.map(|id| slot(world, id)), planes.map(|id| slot(world, id)));
        for (_, index) in planes {
            world.unit_mut(index).action = flight::CIRCLE;
        }
        (both, planes)
    }

    /// An airplane sent to another airport as it climbs (`EEMReturnToBase` 004bc180, which only
    /// changes `+0x1d4`) still holds the takeoff queue it left by until it is off that runway,
    /// so the airplane behind it waits. NeoEE, battle 9 of carriers and airports: 01000042,
    /// launched from 0100001a and told at tick 2631 to return to 01000018, still stands first in
    /// 0100001a's queue at ticks 2643 to 2645, and 01000043 behind it waits for its clearance.
    #[test]
    fn a_climbing_airplane_sent_elsewhere_still_holds_its_runway() {
        with_airfield(|world| {
            let ([(first, at), (second, _)], [(ahead, one), (behind, two)]) =
                two_airports(world, [(6.5, 6.5), (7.5, 6.5)]);
            assert!(world.request(one, at, traffic::TAKEOFF));
            assert!(world.request(two, at, traffic::TAKEOFF));
            let ground = world.unit(first).unwrap().z;
            world.unit_mut(one).z = ground;
            world.unit_mut(one).airport = Some(second);
            for _ in 0..3 {
                world.air_traffic();
                assert_eq!(world.takeoff_queue_length(at), 2, "both still there");
                assert!(!world.unit(behind).unwrap().cleared, "it waits");
            }
            assert_eq!(world.queue_position(world.unit(ahead).unwrap(), false), None);
            world.unit_mut(one).z =
                ground + world.class_of(world.unit(ahead).unwrap()).flight.height;
            world.air_traffic();
            assert_eq!(world.takeoff_queue_length(at), 1, "off the runway");
            assert!(world.unit(behind).unwrap().cleared, "the next is cleared in the same pass");
            assert!(!world.unit(ahead).unwrap().cleared, "the first one's is gone (544358)");
        });
    }

    /// One airplane in two airports' queues at once: it takes off from the first and asks the
    /// second to land, which takes it out of the second's queues alone (`Request` 005428fb).
    /// Each queue lets it go by its own rule: the first once it is off that runway, which takes
    /// its clearance with it until the second's next pass; boarding takes it out of the
    /// second's (00543b07).
    #[test]
    fn an_airplane_stands_in_two_airports_queues() {
        with_airfield(|world| {
            let ([(first, at), (second, there)], [(plane, index)]) =
                two_airports(world, [(6.5, 6.5)]);
            assert!(world.request(index, at, traffic::TAKEOFF));
            world.unit_mut(index).z = world.unit(first).unwrap().z;
            world.unit_mut(index).airport = Some(second);
            world.request_landing(index);
            let queued = |w: &World<'_>, id, kind| w.air_queues.queue(id, kind).collect::<Vec<_>>();
            assert_eq!(queued(world, first, traffic::TAKEOFF), [plane], "still at the first");
            assert_eq!(queued(world, second, traffic::LANDING), [plane], "and at the second");
            world.request_landing(index);
            assert_eq!(queued(world, second, traffic::LANDING), [plane], "once in a queue");
            assert_eq!(world.queue_position(world.unit(plane).unwrap(), true), Some(0));
            world.air_traffic();
            assert!(world.unit(plane).unwrap().cleared, "by both");
            let height = world.class_of(world.unit(plane).unwrap()).flight.height;
            world.unit_mut(index).z += height;
            // The first airport joined first, so its pass comes first: the second's clears again.
            world.air_traffic();
            assert!(queued(world, first, traffic::TAKEOFF).is_empty(), "off the runway");
            assert!(world.unit(plane).unwrap().cleared, "cleared by the second after that");
            assert!(world.request(index, at, traffic::LANDING), "a place at each to land");
            world.unit_mut(index).airport = Some(second);
            world.board_airport(index);
            assert!(queued(world, second, traffic::LANDING).is_empty(), "boarded there");
            assert_eq!(queued(world, first, traffic::LANDING), [plane], "until the first's pass");
            assert_eq!(world.units()[crate::map::index(there)].id, second);
            // A place of one that is inside another airport takes room here all the same.
            let size = i64::from(world.class(5).unwrap().population);
            let room = i64::from(world.class(6).unwrap().transport_capacity);
            assert_eq!(world.landing_room(at), room - size);
        });
    }

    /// An airplane that crashes keeps its place in a landing queue, and its room, until the
    /// queue's walk meets it, drops it and ends (005440bd): the one behind is cleared only on
    /// the next pass.
    #[test]
    fn a_crashed_airplane_ends_the_walk_of_the_landing_queue() {
        with_airfield(|world| {
            let ([(first, at), _], [(_, one), (behind, two)]) =
                two_airports(world, [(6.5, 6.5), (7.5, 6.5)]);
            assert!(world.request(one, at, traffic::LANDING));
            assert!(world.request(two, at, traffic::LANDING));
            let room = world.landing_room(at);
            world.crash(one);
            assert_eq!(world.landing_room(at), room, "its room still spoken for");
            world.air_traffic();
            assert!(!world.unit(behind).unwrap().cleared, "not looked at");
            assert_eq!(world.air_queues.queue(first, traffic::LANDING).count(), 1, "dropped");
            world.air_traffic();
            assert!(world.unit(behind).unwrap().cleared, "on the next pass");
        });
    }

    /// Two airplanes on their way in are taken off the map (a trigger's take-off-map, as in the
    /// campaign Supply and Demand): `TakeUnitOffMap` sets each Idle, and the landing queue drops
    /// one a pass, the first on the first pass and the second on the next, held all the while.
    #[test]
    fn airplanes_taken_off_the_map_leave_the_landing_queue_one_a_pass() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let at = world.index_of(airport).unwrap();
            let planes =
                [(6.5, 6.5), (7.5, 6.5)].map(|(x, y)| world.spawn(1, 5, x, y, None).unwrap());
            for plane in planes {
                let index = world.index_of(plane).unwrap();
                assert!(world.request(index, at, traffic::LANDING));
                world.unit_mut(index).action = flight::CIRCLE;
                world.unit_mut(index).goal =
                    Goal { target: Target::location(5, 3), player: false, attempts: 0 };
                world.lift(index);
                let lifted = world.units()[crate::map::index(index)];
                assert!(lifted.held, "away");
                assert_eq!(lifted.action, super::super::action::IDLE, "idle: {lifted:?}");
            }
            world.air_traffic();
            let first = *world.unit(planes[0]).unwrap();
            assert_eq!(world.traffic_of(first.id), traffic::NONE, "the first left");
            assert_eq!(world.traffic_of(planes[1]), traffic::LANDING, "one a pass");
            world.air_traffic();
            assert_eq!(world.traffic_of(planes[1]), traffic::NONE, "the second left");
            assert!(planes.iter().all(|p| world.unit(*p).unwrap().held), "still off the map");
        });
    }

    /// A takeoff is laid from the airplane's own point, not its airport's tile (`FUN_005fdfb4`
    /// and the other layouts): the ground run 3 and the climb 7 out along the layout, each
    /// sum stored, at the runway's height and 0.75 of the flight height above the ground.
    #[test]
    fn a_takeoff_runs_from_the_airplane() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = world.spawn(1, 5, 6.25, 4.75, None).unwrap();
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).airport = Some(airport);
            world.takeoff(index);
            let host = *world.unit(airport).unwrap();
            let (_, layout) = world.runway(&host);
            let out = |along: f32| match layout {
                layout::NORTH => (6.25, 4.75 + along),
                layout::SOUTH => (6.25, 4.75 - along),
                layout::EAST => (6.25 + along, 4.75),
                _ => (6.25 - along, 4.75),
            };
            // A runway's point off the map, or on an edge line of its diamond, adds nothing
            // (`AddFlightWaypoint_0061d72c` asked 0, then `PushWaypoint` 005e8bac).
            let tile = |p: (f32, f32)| {
                let on_map = world.grid_tile(p).filter(|t| !world.map().edge_line(t.0, t.1));
                on_map.map(crate::physics::waypoint)
            };
            let unit = *world.unit(plane).unwrap();
            let laid: Vec<_> =
                (0..usize::from(unit.waypoint_count)).map(|at| unit.waypoints[at]).collect();
            let expected: Vec<_> = [out(3.0), out(7.0)].into_iter().filter_map(tile).collect();
            assert_eq!(laid, expected, "from the airplane's point, layout {layout}");
            let height = world.class_of(&unit).flight.height;
            let climb = (0..laid.len()).find(|&at| Some(laid[at]) == tile(out(7.0)));
            if let Some(at) = climb {
                let asked = height * crate::airplane::CLIMB_SHARE;
                let (x, y) = (u32::from(laid[at].0), u32::from(laid[at].1));
                assert_eq!(unit.waypoint_heights[at], world.flight_waypoint_height((x, y), asked));
            }
        });
    }

    /// A takeoff with no airport (`FUN_005fa38d`): the airplane takes its player's first
    /// registered airport and runs along its own facing, not the runway: facing +x (yaw −π/2),
    /// the ground run 3 tiles and the climb 7 tiles ahead of its point, at the ground's height
    /// and 0.75 of the flight height; its flight time is filled. With no airport at all it
    /// crashes.
    #[test]
    fn a_takeoff_with_no_airport_runs_along_its_facing() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = world.spawn(1, 5, 4.25, 8.75, None).unwrap();
            let index = world.index_of(plane).unwrap();
            let flier = world.unit_mut(index);
            (flier.airport, flier.yaw, flier.flight_milliseconds) =
                (None, -core::f32::consts::FRAC_PI_2, 0);
            world.takeoff(index);
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.airport, Some(airport), "the first registered airport");
            // The points themselves, the second off the map: it stays out there, over the map's
            // nearest tile's ground (`AddFlightWaypoint_0061d72c` asked 1).
            assert_eq!(unit.waypoint_count, 2, "no goal to fly on to");
            let laid = [unit.waypoint_points[0], unit.waypoint_points[1]];
            assert_eq!(laid, [(7.25, 8.75), (11.25, 8.75)], "3 and 7 tiles along +x");
            assert!(world.grid_tile(laid[1]).is_none(), "off the diamond");
            let nearest = world.nearest_tile(laid[1]).unwrap();
            let ground = world.map().lowest(4, 8);
            assert_eq!(unit.waypoint_heights[0], world.flight_waypoint_height((7, 8), ground));
            let share = world.class_of(&unit).flight.height * crate::airplane::CLIMB_SHARE;
            let climb = if share < ground { ground + share } else { share };
            assert_eq!(unit.waypoint_heights[1], world.flight_waypoint_height(nearest, climb));
            let full = world.kind(1, unit.class).flight_milliseconds;
            assert_eq!(unit.flight_milliseconds, full, "filled");
            let index = world.index_of(airport).unwrap();
            world.unit_mut(index).frozen = true;
            let other = world.spawn(1, 5, 4.25, 8.75, None).unwrap();
            let at = world.index_of(other).unwrap();
            world.unit_mut(at).airport = None;
            world.takeoff(at);
            assert!(!world.unit(other).unwrap().alive, "no airport registered: it crashes");
        });
    }

    /// A trigger freezes the airport of an airplane on its way up (The Red Baron's setup, which
    /// sends nine fighters off and freezes their airport at once): the airport leaves its air
    /// traffic control but stands, so AirportDestroyed (005fe2d8) answers no and the airplane
    /// flies on, its airport kept. One whose airport falls while it taxis crashes.
    #[test]
    fn a_frozen_airport_is_not_destroyed() {
        for falls in [false, true] {
            with_airfield(|world| {
                let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let plane = world.spawn(1, 5, 4.25, 8.75, None).unwrap();
                let index = world.index_of(plane).unwrap();
                world.enter(index, flight::TAKEOFF);
                assert_eq!(world.unit(plane).unwrap().airport, Some(airport), "its airport");
                let at = world.index_of(airport).unwrap();
                if falls {
                    world.unit_mut(at).hit_points = 0;
                    world.kill(at);
                } else {
                    world.freeze(at, true);
                }
                assert!(world.airport_index(Some(airport)).is_none(), "it serves nobody");
                for _ in 0..40 {
                    world.step();
                }
                let flown = world.unit(plane).filter(|unit| unit.alive).copied();
                assert_eq!(flown.is_none(), falls, "only a lost airport brings it down");
                if let Some(flown) = flown {
                    assert!(world.flies(&flown), "in flight");
                    assert_eq!(flown.airport, Some(airport), "kept");
                    assert_eq!(world.own_airport(&flown), Some(at), "it stands");
                }
            });
        }
    }

    /// The ground run of a takeoff with no airport follows the transformation's forward
    /// column, pitch included: pitched by π/3, an airplane facing +x reaches half as far,
    /// 1.5 tiles to (5, 8) and 3.5 to (7, 8), where a level one reaches (7, 8) and (11, 8).
    #[test]
    fn a_pitched_takeoff_with_no_airport_runs_shorter() {
        with_airfield(|world| {
            world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let plane = world.spawn(1, 5, 4.25, 8.75, None).unwrap();
            let index = world.index_of(plane).unwrap();
            let flier = world.unit_mut(index);
            (flier.airport, flier.yaw) = (None, -core::f32::consts::FRAC_PI_2);
            flier.attitude.pitch = core::f32::consts::FRAC_PI_3;
            world.takeoff(index);
            let unit = *world.unit(plane).unwrap();
            let laid: Vec<_> =
                (0..usize::from(unit.waypoint_count)).map(|at| unit.waypoints[at]).collect();
            assert_eq!(laid, [(5, 8), (7, 8)], "half of 3 and 7 tiles along +x");
        });
    }

    /// An airplane keeps the turning rates it landed with (`+0x17c`, `+0x180`) through its stay:
    /// the update of the turn it boards in runs no physics off the map (005fe6aa), nor do the
    /// boarding and the launch clear them; the launch levels its pitch (0060147b).
    #[test]
    fn an_airplane_takes_off_with_the_rates_it_landed_with() {
        with_airfield(|world| {
            let (plane, airport) = land_one(world);
            world.step();
            let (index, at) = (world.index_of(plane).unwrap(), world.index_of(airport).unwrap());
            let flier = world.unit_mut(index);
            assert!(flier.held, "inside");
            (flier.attitude.pitch, flier.attitude.pitch_rate, flier.yaw_rate) = (0.2, 0.1, 0.3);
            // The boarding turn's update: a goal waiting behind the landing has been taken up.
            let action = flier.action;
            (flier.action, flier.physics) = (11002, super::super::Physics::Stand);
            world.fly(index);
            let flier = world.unit_mut(index);
            assert_eq!((flier.attitude.pitch, flier.attitude.pitch_rate), (0.2, 0.1), "no stop");
            assert_eq!(flier.yaw_rate, 0.3, "nor of its turn");
            flier.action = action;
            let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
            let target = Target::location(tile.0, tile.1);
            world.unit_mut(at).sorties = [Goal { target, player: true, attempts: 0 }; 3];
            world.put_on_runway(at, index);
            let out = world.units()[index as usize];
            assert!(!out.held, "set out");
            assert_eq!(
                (out.attitude.pitch, out.attitude.pitch_rate, out.yaw_rate),
                (0.0, 0.1, 0.3)
            );
        });
    }

    /// An airport waits to launch: its airplane asks to take off and stays inside; the takeoff
    /// queue's front is cleared by the next pass, and the airplane is launched then, leaving the
    /// queue once off the runway. Two runs give the same checksums, tick by tick.
    #[test]
    fn a_takeoff_waits_inside_for_its_clearance() {
        let run = || {
            let mut sums = Vec::new();
            with_airfield(|world| {
                let (plane, airport) = land_one(world);
                // It leaves the active list at the next tick's start, before it can rejoin.
                world.step();
                let at = world.index_of(airport).unwrap();
                let tile = crate::physics::waypoint(world.unit(airport).unwrap().tile());
                let target = Target::location(tile.0, tile.1);
                // The airport's command, as a person gives it: a goal of the airplane's own would
                // go with the Idle it is set out in (`UnloadOccupant_005eed30`).
                world.unit_mut(at).sorties = [Goal { target, player: true, attempts: 0 }; 3];
                world.launch_airplane(at);
                let unit = *world.unit(plane).unwrap();
                assert!(unit.held && world.traffic_of(plane) == traffic::TAKEOFF && !unit.cleared);
                assert_eq!(world.takeoff_queue_length(at), 1, "it waits in the queue");
                assert_eq!(world.landing_room(at), 15, "its room counts as free");
                world.air_traffic();
                assert!(world.unit(plane).unwrap().cleared, "the front is cleared");
                world.launch_airplane(at);
                assert!(!world.unit(plane).unwrap().held, "launched");
                let gone = until(world, 600, |w| w.traffic_of(plane) == 0);
                assert!(gone, "off the runway, out of the queue");
                assert_eq!(world.takeoff_queue_length(at), 0);
                for _ in 0..100 {
                    world.step();
                    sums.push(world.checksum());
                }
            });
            sums
        };
        assert_eq!(run(), run(), "one trace");
    }

    /// A takeoff keeps the orientation it reads back (005fa38d, `ConvertToOrientation`): level,
    /// the yaw through the tables and no pitch; rolled as it flew, a yaw the roll has leaned,
    /// `atan2(cr·sy − sp·cy·sr, cr·cy + sp·sy·sr)`, and the pitch it showed.
    #[test]
    fn a_takeoff_reads_its_orientation_back() {
        for tilt in [None, Some((0.0, 0.0)), Some((0.3, 0.0)), Some((0.3, 0.4))] {
            with_airfield(|world| {
                let plane = spawn_circling(world, (6.5, 6.5));
                let index = world.index_of(plane).unwrap();
                let flier = world.unit_mut(index);
                (flier.yaw, flier.speed, flier.yaw_rate) = (0.7, 0.0, 0.0);
                (flier.attitude.pitch, flier.held_tilt) = (0.0, tilt);
                // An orientation kept apart, as a scenario's record gives it, is written over.
                flier.kept_yaw = Some(0.0);
                flier.goal = Goal { target: Target::location(9, 9), player: false, attempts: 0 };
                world.takeoff_ahead(index);
                let unit = world.unit(plane).unwrap();
                assert_eq!(unit.kept_yaw, None, "{tilt:?}: one orientation");
                let (pitch, roll) = tilt.unwrap_or((0.0, 0.0));
                let (sy, cy) = 0.7f32.sin_cos();
                let (sp, sr, cr) = (pitch.sin(), roll.sin(), roll.cos());
                let yaw = (cr * sy - sp * cy * sr).atan2(cr * cy + sp * sy * sr);
                assert!((unit.yaw - yaw).abs() < 2.0e-3, "{tilt:?}: {} for {yaw}", unit.yaw);
                assert!((unit.attitude.pitch - pitch).abs() < 2.0e-3, "{tilt:?}");
                if roll == 0.0 {
                    assert!((unit.yaw - 0.7).abs() < 2.0e-3, "not leaned");
                } else {
                    assert!((unit.yaw - 0.7).abs() > 0.05, "leaned");
                }
            });
        }
    }

    /// An airplane that stands by the axes of its file takes off along them (005fa38d reads the
    /// transformation), not along those the tables make of its yaw: the points are 3 and 7 times
    /// the file's forward column out. It keeps the orientation read back from them apart, for its
    /// first step, which writes the transformation and forgets the file's.
    #[test]
    fn a_takeoff_runs_along_the_files_axes() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            let flier = world.unit_mut(index);
            (flier.yaw, flier.speed, flier.yaw_rate) = (0.7, 0.0, 0.0);
            (flier.attitude.pitch, flier.kept_yaw) = (0.0, Some(0.0));
            flier.goal = Goal { target: Target::location(9, 9), player: false, attempts: 0 };
            // A turn of 0.75, which the yaw it is known by is not.
            let (sine, cosine) = 0.75f32.sin_cos();
            let mut matrix = [0.0f32; 16];
            (matrix[0], matrix[1], matrix[4], matrix[5]) = (cosine, -sine, sine, cosine);
            (matrix[10], matrix[15]) = (1.0, 1.0);
            world.keep_file_axes(index, &matrix);
            assert!(world.unit(plane).unwrap().file_rows().is_some(), "by the file's");
            world.takeoff_ahead(index);
            let unit = *world.unit(plane).unwrap();
            let (x, y) = unit.waypoint_points[0];
            assert_eq!((x, y), (6.5 + 3.0 * -sine, 6.5 + 3.0 * cosine), "three tiles along them");
            let kept = unit.kept_yaw.expect("apart");
            assert!((kept - 0.75).abs() < 2.0e-3, "read back from them");
            assert!(unit.file_rows().is_some(), "still as the file has it");
            world.fly_step(index);
            let flown = world.unit(plane).unwrap();
            assert_eq!((flown.kept_yaw, flown.file_axes), (None, None), "its step's own");
            assert!((flown.yaw - 0.75).abs() < 0.2, "from the way it stood");
        });
    }

    /// An exploration launched from an airport is at the map's corner until its airplane takes
    /// off, which picks its place with synchronized draws and goes on in Takeoff (005fb8e7,
    /// 0060ed7f); one that has a place keeps it and draws nothing.
    #[test]
    fn a_launched_exploration_picks_its_place_at_takeoff() {
        for (place, picks) in [((0, 0), true), ((9, 9), false)] {
            with_airfield(|world| {
                let plane = spawn_circling(world, (6.5, 6.5));
                let index = world.index_of(plane).unwrap();
                let flier = world.unit_mut(index);
                flier.goal = Goal { target: Target::explore(place), player: false, attempts: 0 };
                flier.action = flight::TAKEOFF;
                let before = world.random_state();
                world.takeoff_ahead(index);
                let unit = *world.unit(plane).unwrap();
                assert_eq!(before != world.random_state(), picks, "drawn for a place");
                assert_eq!(unit.action, flight::TAKEOFF, "still taking off");
                let Target::Explore { x, y, .. } = unit.goal.target else { panic!() };
                assert_eq!((x, y) != place, picks, "{x} {y}");
            });
        }
    }

    /// An airplane exploring when its flight time runs out keeps the exploration behind its
    /// landing (`BoardTransport`'s load leaves its goals alone): inside the airport it holds it
    /// again, the landing's own goal gone, and the airport launches it on it. A goal of another
    /// kind goes with the landing.
    #[test]
    fn an_exploration_outlives_a_landing() {
        for explores in [true, false] {
            with_airfield(|world| {
                world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let plane = spawn_circling(world, (6.5, 6.5));
                let index = world.index_of(plane).unwrap();
                world.unit_mut(index).flight_milliseconds = 50;
                let target =
                    if explores { Target::explore((9, 9)) } else { Target::location(9, 9) };
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
                assert!(until(world, 3_000, |w| w.unit(plane).unwrap().held), "it lands");
                let unit = *world.unit(plane).unwrap();
                let kept = matches!(unit.goal.target, Target::Explore { .. });
                assert_eq!(kept, explores, "{:?}", unit.goal.target);
                assert_eq!(unit.goal.is_some(), explores, "the landing's goal is done");
                assert!(unit.queued.is_empty() && unit.waypoints_left() == 0, "nothing else");
            });
        }
    }

    /// An airport that dies sends the airplanes queued to land there to its player's other
    /// airport, which they ask to land (RequestLanding); with no other airport they crash.
    #[test]
    fn a_lost_airport_diverts_its_landings() {
        for (other, survives) in [(true, true), (false, false)] {
            with_airfield(|world| {
                let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let spare = other.then(|| world.spawn(1, 6, 7.5, 4.5, None).unwrap());
                let at = world.index_of(airport).unwrap();
                let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
                let index = world.index_of(plane).unwrap();
                world.unit_mut(index).action = flight::CIRCLE;
                assert!(world.request(index, at, traffic::LANDING));
                world.unit_mut(at).hit_points = 0;
                world.kill(at);
                world.air_traffic();
                let unit = *world.unit(plane).unwrap();
                assert_eq!(unit.alive, survives, "{unit:?}");
                if let Some(spare) = spare {
                    assert_eq!(unit.airport, Some(spare), "its new airport");
                    assert_eq!(world.traffic_of(unit.id), traffic::LANDING, "queued there");
                    assert_eq!(world.queue_position(&unit, true), Some(0));
                } else {
                    assert_eq!(world.traffic_of(unit.id), traffic::NONE, "out of every queue");
                }
            });
        }
    }

    /// `DivertLandings` 00543884 lists the airports once: with room for one airplane at the
    /// nearest, both landings of a lost airport are sent there; the second, refused, goes to
    /// the airport nearest to where it flies, not the next nearest to the lost one.
    #[test]
    fn a_lost_airport_s_landings_share_one_list() {
        with_airfield(|world| {
            let lost = world.spawn(1, 6, 3.0, 3.0, None).unwrap();
            let near = world.spawn(1, 6, 5.0, 3.0, None).unwrap();
            let next = world.spawn(1, 6, 3.0, 6.0, None).unwrap();
            let far = world.spawn(1, 6, 7.0, 7.0, None).unwrap();
            let size = world.class(5).unwrap().population;
            let room = world.class(6).unwrap().transport_capacity;
            assert!(size > 0 && room >= 2 * size, "room for two");
            let at = world.index_of(lost).unwrap();
            let host = world.index_of(near).unwrap();
            // All but one airplane's room at the nearest is spoken for.
            while world.landing_room(host) >= i64::from(2 * size) {
                let queued = world.spawn(1, 5, 6.5, 1.5, None).unwrap();
                let index = world.index_of(queued).unwrap();
                world.unit_mut(index).action = flight::CIRCLE;
                assert!(world.request(index, host, traffic::LANDING));
            }
            let planes = [(3.5, 3.5), (6.5, 6.5)].map(|(x, y)| {
                let plane = world.spawn(1, 5, x, y, None).unwrap();
                let index = world.index_of(plane).unwrap();
                world.unit_mut(index).action = flight::CIRCLE;
                assert!(world.request(index, at, traffic::LANDING));
                plane
            });
            // It still stands, as one a trigger takes off its area (005b35c1) does, and is the
            // nearest of all to itself: no landing is sent back to it.
            world.unregister_airport(lost, (2, 2));
            let homes = planes.map(|plane| world.unit(plane).unwrap().airport);
            assert_eq!(homes, [Some(near), Some(far)], "not {next}, the lost one's next");
        });
    }

    /// An airplane boards its airport past its room (`LoadOccupant_005e8715` with the force
    /// flag, 005fbd4b), whose free room then counts below 0; its contact point and cruise
    /// altitude are gone (005fc283, 005fc2b5).
    #[test]
    fn a_landed_airplane_boards_a_full_airport() {
        with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.0, 3.0, None).unwrap();
            let at = world.index_of(airport).unwrap();
            let size = world.class(5).unwrap().population;
            let mut landed = 0u32;
            while world.room(at) >= size {
                let (plane, index) = landing(world, at);
                world.request_landing(index);
                assert_eq!(world.unit(plane).unwrap().contact, None, "forgotten in the request");
                world.board_airport(index);
                assert!(world.unit(plane).unwrap().held, "inside");
                landed += 1;
            }
            assert!(landed > 1, "room for some");
            let (plane, index) = landing(world, at);
            world.unit_mut(index).action = flight::BOARD_TRANSPORT;
            world.board_airport(index);
            let unit = *world.unit(plane).unwrap();
            assert!(!unit.goal.is_some(), "its landing's goal is gone");
            assert_eq!(unit.action, flight::BOARD_TRANSPORT, "so it is not sent Idle (005ef984)");
            assert!(unit.held && unit.boarded > landed, "inside all the same, at the back");
            assert_eq!(unit.attitude.altitude, 0.0, "down");
            assert!(world.landing_room(at) < i64::from(size), "no more room");
        });
    }

    /// A circling airplane of airport `at`: its id and slot.
    fn landing(world: &mut World<'_>, at: u32) -> (u32, u32) {
        let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let index = world.index_of(plane).unwrap();
        let id = world.units()[at as usize].id;
        let flier = world.unit_mut(index);
        (flier.action, flier.contact) = (flight::CIRCLE, Some((1.0, 1.0)));
        (flier.attitude.altitude, flier.airport) = (3.0, Some(id));
        (plane, index)
    }

    /// The nearest airport is told by the low corners of the airports' footprints, not their
    /// middles (`TileDistanceSquared_00545a2a` in 005431ad): from tile 7, one over tiles 3 and 4
    /// and one over tiles 9 and 10 stand as far by their middles, and the second is the nearer
    /// by its corner.
    #[test]
    fn the_nearest_airport_is_by_its_low_corner() {
        with_airfield(|world| {
            let west = world.spawn(1, 6, 4.0, 7.0, None).unwrap();
            let east = world.spawn(1, 6, 10.0, 7.0, None).unwrap();
            let plane = world.spawn(1, 5, 7.5, 7.5, None).unwrap();
            let tile = |id| world.unit(id).unwrap().tile().0;
            assert_eq!(tile(west).abs_diff(7), tile(east).abs_diff(7), "a tie by the middles");
            let index = world.index_of(plane).unwrap();
            let nearest = world.nearest_airport(index, None);
            assert_eq!(nearest, world.index_of(east), "the corner decides");
        });
    }

    /// An airplane in the takeoff queue of an airport that dies crashes under 35 hundredths of
    /// its flight height and flies on from there up, though a twentieth above the airport would
    /// have ended its takeoff (`DivertLandings` 00543884).
    #[test]
    fn a_lost_airport_drops_its_low_takeoffs() {
        for (share, survives) in [(0.2, false), (0.4, true)] {
            with_airfield(|world| {
                let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
                let at = world.index_of(airport).unwrap();
                let plane = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
                let index = world.index_of(plane).unwrap();
                let height = world.class_of(world.unit(plane).unwrap()).flight.height;
                assert!(height > 0.0, "an airplane's class flies");
                assert!(world.request(index, at, traffic::TAKEOFF));
                world.unit_mut(index).z = height * share;
                world.unregister_airport(airport, (5, 3));
                let unit = world.unit(plane).unwrap();
                assert_eq!(unit.alive, survives, "{unit:?}");
                assert_eq!(world.traffic_of(unit.id), traffic::NONE, "out of the queue");
            });
        }
    }

    /// `FacingTowardMapCentre_00600e64` on a 64-tile map, centre 32: an airport west of the
    /// centre runs +x, east −x, south +y, north −y; the centre tile itself is +x; a tile one
    /// below the centre is +y; the four diagonals run along x.
    #[test]
    fn a_runway_runs_toward_the_map_centre() {
        assert_eq!(runway_layout(64, (10, 32)), layout::EAST);
        assert_eq!(runway_layout(64, (50, 32)), layout::WEST);
        assert_eq!(runway_layout(64, (32, 10)), layout::NORTH);
        assert_eq!(runway_layout(64, (32, 50)), layout::SOUTH);
        assert_eq!(runway_layout(64, (32, 32)), layout::EAST, "the centre itself");
        assert_eq!(runway_layout(64, (32, 31)), layout::NORTH);
        assert_eq!(runway_layout(65, (32, 32)), layout::EAST, "32.5 less 32 in both");
        // The diagonals: `UMArcTan2` (the table's arc cosine) of the normalized vector, compared
        // unrounded with the f32 bounds, falls on the side arcs.
        assert_eq!(runway_layout(64, (10, 10)), layout::EAST);
        assert_eq!(runway_layout(64, (10, 54)), layout::EAST);
        assert_eq!(runway_layout(64, (54, 54)), layout::WEST);
        assert_eq!(runway_layout(64, (54, 10)), layout::WEST);
    }
}
