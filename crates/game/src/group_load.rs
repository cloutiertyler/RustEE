//! The load order as the original runs it on a list of passengers (`EEMLoadTransport::Execute`
//! 004b9446, `notes/movement.md` 5.2 and 5.2.3), read from the disassembly of 004b9446,
//! 0060a1fe, 00613080, 00613277, 00613d6c, 00614939, 00608d6b, 00605699 and 004ea51e
//! **[sure]**.
//!
//! The message names a transport and either one passenger or −1, the sender's selection less
//! the transport, in the selection's order (slot 5, no sort). The selection's load arrives as
//! one [`Action::Member`](crate::command::Action::Member) of order [`LOAD`] per selected unit,
//! the first and last marked, and the last runs the order on the list; a named passenger is
//! a list of one.
//!
//! 1. **The transport** must be alive with hit points and of a transport kind
//!    (`IsTransportContainerKind_00404b37`, unit classes 16, 17, 18, 29); the sender's
//!    selection must have a leader (`GetGroupLeader_004039d7`), a named passenger's too
//!    (`World::apply`).
//! 2. **The split** (class slot 63, 0060a1fe): in the list's order, a unit on the map, neither
//!    dead nor dying, in no container, on a tile that is not deep water (class 1) and that the
//!    transport may take (slot 60, [`World::transport_takes`]) stays; any other goes, in order,
//!    to the rest.
//! 3. **The load.** With none to carry, the rest walk to the transport's tile. Otherwise, a
//!    transport whose order goal (`+0x1ec`) is already a load goal adds the list to the goal's
//!    set as it is (`AddLoadUnits_00613277`, each not yet in it appended); any other takes a new
//!    load goal (`FUN_0061487f`), whose constructor (00613080) sorts the list in place by unit id
//!    (`FinalInsertionSort_Stride4_00613d6c`, `InsertionSortByField24_0047f666`: `u+0x24`),
//!    drops repeats (`std::unique`) and makes it the set, then asks the class for the two
//!    rendezvous tiles from the set (`ComputeRendezvousPoint` 00614939, [`World::meeting_tiles`])
//!    and the reach. The transport enters PrepareToMove, or PickedUpLoadableUnits when its top
//!    speed is at or below 0 (`_DAT_00824e64`). Each listed passenger, in the list's (now sorted)
//!    order, takes a clone of the goal and PrepareToMove. The rest walk to the passengers' tile.
//! 4. **The rest** (004b9671..004b9772): for each movement kind 1 to 4, a new group of the rest
//!    of that kind (`UnitMatchesMovementGroupKind_005dd2d8`) with its own short line, keeping the
//!    members that can move (`KeepMobileUnitsInGroup_005dee09`); with any left, the player's
//!    location goal at the tile's corner, no-engage, facing 0 not required
//!    (`EEUGLocation_00614ce6(point, 1, 1, 0, 0, 0, 0)`), keeping no formation
//!    (`SetGoal_005dd436(goal, 0)`), action 8000, dispatched (`DispatchGoal` 005dd463). No draw.
//!
//! The player's slot 35 with the transport (`+0x8c`, the acknowledgement) is the interface's.
//! The goal's reach (`ComputeLoadRange` 006148d4) is made from the set's first passenger and
//! kept on the goal (`Target::Load`'s `reach`).

use crate::behavior::Target;
use crate::behavior::loads::First;
use crate::command::Action;
use crate::group_move::{FIRST, LAST, MEMBERS_MAX};
use crate::map::TILE_CLASS_DEEP_WATER;
use crate::selection_orders::Group;
use crate::transport::{Ferry, KINDS};
use crate::world::World;

/// The plague's bit among a unit's affliction bits ([`World::afflictions`]), the one that keeps
/// it off a transport (0060a27d).
const PLAGUE: u32 = 1;

/// The load's message type (`EEMLoadTransport`, 0x67): its members carry the transport.
pub const LOAD: u8 = 0x67;
/// The garrison's message type (`EEMLoadGarrison`, 0x7b): its members carry the building.
pub const GARRISON: u8 = 0x7b;

/// `plain` as a member of the selection's load (`Action::Member` of order [`LOAD`]), with
/// `marks`; none for any other action. Only the decoder of the selection's message makes them:
/// a load naming its passenger is a message of its own (`Action::Load`), which
/// `crate::group_move::member_of` leaves plain.
pub fn load_member(plain: Action, marks: u8) -> Option<Action> {
    let Action::Load { unit, transport } = plain else { return None };
    let member = Action::Member { order: LOAD, unit, a: transport, b: 0, marks };
    assert_eq!(marks & !(FIRST | LAST), 0, "only the marks");
    assert_eq!(crate::group_move::member(LOAD, unit, (transport, 0)), Some(plain), "the inverse");
    Some(member)
}

/// A load of `members` (ids) whose list was split ([`World::split_load`]): the indices the
/// transport may take and the rest, each in the list's order.
struct Split {
    carry: [u32; MEMBERS_MAX],
    carried: usize,
    rest: [u32; MEMBERS_MAX],
    resting: usize,
}

impl World<'_> {
    /// `EEMLoadTransport::Execute` (004b9446) for `player`'s units `listed` (ids, in order) and
    /// its transport `transport`.
    pub(crate) fn order_load_list(&mut self, player: u8, listed: &[u32], transport: u32) {
        let met = self.load_list(player, listed, transport, First::Push);
        assert!(met.is_none() || !listed.is_empty(), "somebody to take");
        assert!(met.is_none_or(|(x, _)| u32::from(x) < self.map().side()), "on the map");
    }

    /// [`World::order_load_list`], and the tile the load goal gives its passengers (`+0x5c`),
    /// when the transport takes any.
    pub(crate) fn load_list(
        &mut self,
        player: u8,
        listed: &[u32],
        transport: u32,
        first: First,
    ) -> Option<(u16, u16)> {
        let host = self.owned(player, transport)?;
        let carrier = self.units()[crate::map::index(host)];
        let kind = self.class_of(&carrier).unit_class;
        if carrier.hit_points < 1 || !KINDS.contains(&kind) || listed.is_empty() {
            return None;
        }
        // A computer player's boarding and its island load make their goals for the units they
        // list, asking the ship nothing of each (0044af68, 0048cd27): the boarding's list was
        // split by the group's first ship alone (0044ac8e, slot 63), whatever ship they go to.
        let mut split = match first {
            First::Anew | First::Clear => self.whole_load(player, host, listed),
            First::Push | First::Advance => self.split_load(player, host, listed),
        };
        let side = (split.carried > 0)
            .then(|| self.load_carried(host, &mut split.carry[..split.carried], first));
        let point = side.map_or(self.kept_tile(&carrier), |(x, y)| (u32::from(x), u32::from(y)));
        self.walk_to_load(player, &split.rest[..split.resting], point);
        assert!(split.carried + split.resting <= listed.len(), "each listed unit once");
        assert!(point.0 < self.map().side() && point.1 < self.map().side(), "a tile of the map");
        side
    }

    /// The trigger effect's order 3 (`OrderObjectToObject_005b1f5b`) for `player`'s units
    /// `members` (indices) at the transport `host`: those it takes board ([`First::Advance`]),
    /// the rest joining `rest`, the effect's list, which the original never empties between its
    /// groups. With any there, the whole group walks to the passengers' meeting tile, or to the
    /// transport's when it takes none: the original calls `Finish` (005dd2aa), which leaves the
    /// members in the group, and adds the rest to it again, so those just sent to board walk
    /// there too and drop their load. Returns whether the transport took any: without, the group
    /// goes on to the effect's walk.
    pub(crate) fn load_toward(
        &mut self,
        player: u8,
        members: &[u32],
        host: u32,
        rest: &mut Group,
    ) -> bool {
        let carrier = self.units()[crate::map::index(host)];
        let kind = self.class_of(&carrier).unit_class;
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        if !KINDS.contains(&kind) {
            return false;
        }
        let mut carried = Group::EMPTY;
        for &index in members.iter().filter(|index| **index != host) {
            if self.loadable_now(host, index) {
                carried.push(index);
            } else {
                rest.push(index);
            }
        }
        let count = carried.count;
        let side = (count > 0)
            .then(|| self.load_carried(host, &mut carried.units[..count], First::Advance));
        let point = side.map_or(self.anchor(&carrier), |(x, y)| (u32::from(x), u32::from(y)));
        if rest.count > 0 {
            let mut walkers = Group::EMPTY;
            for &index in members.iter().filter(|index| !rest.members().contains(index)) {
                walkers.push(index);
            }
            for &index in rest.members() {
                if self.units()[crate::map::index(index)].alive {
                    walkers.push(index);
                }
            }
            let count = walkers.count;
            if count > 0 {
                self.walk_as_one(player, &mut walkers.units[..count], point);
            }
        }
        assert!(count <= members.len(), "only members board");
        side.is_some()
    }

    /// Class slot 63 (0060a1fe) over the list: the units transport `host` may take now and the
    /// rest, each in order. Units not the player's own, and the transport itself, are neither;
    /// those already aboard go to the rest (`+0x1d8` set) and walk with it
    /// ([`World::walks_or_held`]).
    fn split_load(&self, player: u8, host: u32, listed: &[u32]) -> Split {
        let mut split =
            Split { carry: [0; MEMBERS_MAX], carried: 0, rest: [0; MEMBERS_MAX], resting: 0 };
        for &id in listed {
            let Some(index) = self.walks_or_held(player, id) else { continue };
            if index == host {
                continue;
            }
            if self.loadable_now(host, index) {
                split.carry[split.carried] = index;
                split.carried += 1;
            } else {
                split.rest[split.resting] = index;
                split.resting += 1;
            }
        }
        assert!(split.carried + split.resting <= listed.len(), "only the listed units");
        assert!(!split.carry[..split.carried].contains(&host), "not the transport itself");
        split
    }

    /// The list as it is, everybody to carry: a load goal's constructor (00613080) asks nothing
    /// of the units it is given, so one the ship cannot take sets out for it too, and finds that
    /// out there. One in a container has no goal of its own to take in the port and is left out
    /// **[port]**.
    fn whole_load(&self, player: u8, host: u32, listed: &[u32]) -> Split {
        let mut split =
            Split { carry: [0; MEMBERS_MAX], carried: 0, rest: [0; MEMBERS_MAX], resting: 0 };
        for &id in listed {
            let Some(index) = self.owned(player, id).filter(|index| *index != host) else {
                continue;
            };
            let unit = &self.units()[crate::map::index(index)];
            let ashore = matches!(unit.ferry, Ferry::None | Ferry::Boarding { .. });
            if unit.alive && unit.hit_points > 0 && !unit.held && ashore {
                split.carry[split.carried] = index;
                split.carried += 1;
            }
        }
        assert!(split.carried <= listed.len(), "only the listed units");
        assert!(split.resting == 0, "nobody is refused");
        split
    }

    /// Slot 63's test of one unit (0060a1fe): taking commands (`+0x335`: not one a
    /// trigger froze, [`crate::units::Unit::deaf`]), without the plague (bit 0 of its affliction
    /// bits `+0x250`, 0060a27d; bit 4, asked too, is set by no calamity), in no container
    /// (`+0x1d8`), on a tile of the map that is not deep water, and taken by the transport's
    /// slot 60. A famine or a fire keeps nobody ashore (clash game 852, branch 2, tick 16,487: a
    /// citizen given the plague a second before the load walked to the ship with the rest).
    pub(crate) fn loadable_now(&self, host: u32, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let loadable = unit.alive && unit.hit_points > 0 && self.takes_ashore(host, index);
        assert_ne!(host, index, "a transport does not load itself");
        assert!(!loadable || unit.hit_points > 0, "a living passenger");
        loadable
    }

    /// [`World::loadable_now`] as slot 63 asks it, of a unit dead or alive.
    pub(crate) fn takes_ashore(&self, host: u32, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let (x, y) = unit.tile();
        let on_water = self.map().tile(x, y).is_none_or(|t| t.class == TILE_CLASS_DEEP_WATER);
        let contained = !matches!(unit.ferry, Ferry::None | Ferry::Boarding { .. });
        let taken = !unit.held
            && !unit.deaf
            && !contained
            && !on_water
            && self.afflictions(unit.id) & PLAGUE == 0
            && self.can_carry(host, index);
        assert_ne!(host, index, "a transport does not load itself");
        assert!(!taken || !contained, "one ashore");
        taken
    }

    /// The listed passengers `carry` (indices, at least one) join transport `host`'s load: added
    /// to the goal it holds, or, sorted by id and without repeats, the set of a new one. Returns
    /// the passengers' rendezvous tile.
    fn load_carried(&mut self, host: u32, carry: &mut [u32], first: First) -> (u16, u16) {
        assert!(!carry.is_empty(), "someone to carry");
        let carrier = self.units()[crate::map::index(host)];
        let scripted = self.has_container_actions(&carrier);
        let joins = scripted && first != First::Anew;
        if let (true, Target::Load { passenger, .. }) = (joins, carrier.order_goal().target) {
            for &index in carry.iter() {
                self.passenger_joins(index, host, passenger, first);
            }
            return passenger;
        }
        if !scripted && carrier.ferry == Ferry::Meeting {
            let mut side = (0, 0);
            for &index in carry.iter() {
                side = self.meeting_side(index, host);
                self.passenger_joins(index, host, side, first);
            }
            return side;
        }
        let count = sort_unique(self, carry);
        let set = &carry[..count];
        let (own, side) = self.meeting_tiles(host, set);
        if scripted {
            self.unit_mut(host).ferry = Ferry::None;
            // `ComputeLoadRange` (006148d4): from the set's first passenger.
            let reach = self.boarding_reach_squared(host, set[0]);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole")]
            let reach = reach.min(f32::from(u16::MAX)) as u16;
            self.load_goal(host, own, side, (reach, first));
        } else if self.class_of(&carrier).maximum_velocity > 0.0 {
            self.order_move(carrier.owner, carrier.id, own);
            self.unit_mut(host).ferry = Ferry::Meeting;
        }
        for &index in set {
            self.passenger_joins(index, host, side, first);
        }
        assert!(count >= 1 && count <= carry.len(), "the set holds the list");
        assert!(
            set.windows(2).all(|w| self.units()[crate::map::index(w[0])].id
                < self.units()[crate::map::index(w[1])].id),
            "ascending ids"
        );
        side
    }

    /// Passenger `index` takes transport `host`'s load toward tile `side`: a clone of the load
    /// goal when both are scripted, else the port's walk, in the set either way.
    fn passenger_joins(&mut self, index: u32, host: u32, side: (u16, u16), first: First) {
        let (passenger, carrier) =
            (self.units()[crate::map::index(index)], self.units()[crate::map::index(host)]);
        if self.has_container_actions(&carrier) && self.has_passenger_actions(&passenger) {
            self.board_goal(index, (carrier.id, false), side, first);
        } else {
            self.order_move(passenger.owner, passenger.id, side);
            self.unit_mut(index).ferry = Ferry::Boarding { transport: carrier.id };
        }
        let after = self.units()[crate::map::index(index)];
        // A transport's PrepareToMove may already have dropped the goal (a helicopter's own
        // entry, a point it cannot plan to); its passengers then find it lost.
        assert!(after.ferry == Ferry::Boarding { transport: carrier.id }, "in the set");
        assert!(self.units()[crate::map::index(host)].alive, "a living transport");
    }

    /// `ComputeRendezvousPoint` (00614939) for transport `host` and the goal's set `set`
    /// (indices, sorted by id): its class's slot 56, the transport's tile and the passengers'.
    pub(crate) fn meeting_tiles(&mut self, host: u32, set: &[u32]) -> ((u16, u16), (u16, u16)) {
        assert!(!set.is_empty(), "a set to meet");
        let carrier = self.units()[crate::map::index(host)];
        let tiles = match KINDS.iter().position(|k| *k == self.class_of(&carrier).unit_class) {
            // `EEUCNavalTransport::GetRendezvousPoint` 006072e3: from the set's first. The
            // water bodies it reads stand from the game's set-up (`FUN_00427d42`).
            Some(2) => {
                self.ensure_sub_sectors();
                self.ship_rendezvous(set[0], host)
            }
            Some(0) => {
                let tile = self.land_meeting_tile(host, set);
                (tile, tile)
            }
            // `EEUCHelicopterTransport` (00604e75): the nearest passenger's tile.
            Some(1) => {
                let near = self.units()[crate::map::index(set[nearest(self, host, set)])];
                let tile = short_tile(near.tile());
                (tile, tile)
            }
            // The base (00608e30), the Fortress's too: the transport's own tile.
            _ => {
                let tile = short_tile(self.anchor(&carrier));
                (tile, tile)
            }
        };
        assert!(u32::from(tiles.0.0) < self.map().side(), "a tile of the map");
        assert!(u32::from(tiles.1.1) < self.map().side(), "a tile of the map");
        tiles
    }

    /// `EEUCLandTransport::GetRendezvousPoint` (00605699): the tiles on the line from the
    /// transport's tile to the nearest passenger's (`TraceTilesAlongLine_004ea51e`, step 1),
    /// `n` of them; the one at `⌊n · v_t / (v_p + v_t)⌋` (class `+0x430` speeds, the quotient
    /// on the x87 stack, stored, rounded by `fistp` and taken down when above), through
    /// `FindUnloadTile_00608e7f`.
    fn land_meeting_tile(&self, host: u32, set: &[u32]) -> (u16, u16) {
        let carrier = self.units()[crate::map::index(host)];
        let near_index = set[nearest(self, host, set)];
        let near = self.units()[crate::map::index(near_index)];
        let mut line = [(0u32, 0u32); crate::behavior::forests::LINE_TILES_MAX];
        let count = crate::behavior::forests::trace_tiles(carrier.tile(), near.tile(), &mut line);
        // The class object's own speeds (`class+0x430`), not the players' upgraded stats.
        let speed = |class: u16| self.class(class).map_or(0.0, |c| c.maximum_velocity);
        let at = share_of_line(count, speed(carrier.class), speed(near.class));
        let point = short_tile(line[at]);
        let kept = self.land_rendezvous(near_index, host, point);
        assert!(count >= 1 && at < count, "a tile of the line");
        assert!(u32::from(kept.0) < self.map().side(), "a tile of the map");
        kept
    }

    /// An unscripted transport already meeting passengers: where passenger `index` goes, its
    /// move's point (or beside it, for a ship) **[port]**.
    fn meeting_side(&self, index: u32, host: u32) -> (u16, u16) {
        let carrier = self.units()[crate::map::index(host)];
        let tile = self.meeting_tile(&carrier);
        let naval = self.class_of(&carrier).unit_class == KINDS[2];
        let side = if naval { self.shore_side(index, tile) } else { tile };
        assert!(carrier.ferry == Ferry::Meeting, "a transport meeting passengers");
        assert!(u32::from(side.0) < self.map().side(), "a tile of the map");
        side
    }

    /// The tile unit `id` keeps ([`World::kept_tile`]), none for a unit off the map.
    pub fn kept_tile_of(&self, id: u32) -> Option<(u16, u16)> {
        let unit = self.unit(id).filter(|u| !u.held)?;
        let (x, y) = self.kept_tile(unit);
        let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
        assert_eq!((u32::from(tile.0), u32::from(tile.1)), (x, y), "exact");
        assert!(!unit.held, "on the map");
        Some(tile)
    }

    /// The tile `unit` keeps (`+0x1c`, `+0x20`): its footprint's low corner.
    pub(crate) fn kept_tile(&self, unit: &crate::units::Unit) -> (u32, u32) {
        let size = self.class_of(unit).tile_size.clamp(1, 16);
        let tile = unit.corner(size);
        assert!(tile.0 < self.map().side(), "a tile of the map");
        assert!(tile.1 < self.map().side(), "a tile of the map");
        tile
    }

    /// The loaders of `EEMLoadGarrison::Execute` (004b8fef) for `player`'s units `listed` (ids,
    /// in order): those whose class garrisons (`class+0x605`). For a building that holds no
    /// load-garrison goal yet, the new goal's constructor sorts the message's own list by unit
    /// id (00613080), so they take their clones and act in that order; one that holds a goal
    /// adds the list as it is (`AddLoadUnits_00613277`).
    pub(crate) fn order_garrison_list(&mut self, player: u8, listed: &[u32], container: u32) {
        let Some(host) = self.index_of(container) else { return };
        let mut loaders = [0u32; MEMBERS_MAX];
        let mut count = 0;
        for &id in listed {
            let Some(index) = self.owned(player, id).filter(|i| *i != host) else { continue };
            let unit = self.units()[crate::map::index(index)];
            if unit.hit_points > 0 && self.class_of(&unit).can_garrison {
                loaders[count] = index;
                count += 1;
            }
        }
        let holds = self.units()[crate::map::index(host)].goal.target;
        if !matches!(holds, Target::Garrison { .. }) {
            count = sort_unique(self, &mut loaders[..count]);
        }
        for &index in &loaders[..count] {
            let id = self.units()[crate::map::index(index)].id;
            self.drop_errand(player, id);
            self.order_garrison(player, id, container);
        }
        assert!(count <= listed.len(), "each listed unit once");
        assert!(!loaders[..count].contains(&host), "not the building itself");
    }

    /// The rest of `EEMLoadGarrison::Execute` (004b91f9..004b9317, `notes/garrisons.md` 2.1) for
    /// `player`'s units `listed` (ids, in order): those whose class does not garrison
    /// (`class+0x605` clear) walk to the corner of building `container`'s tile, in a group of
    /// each movement kind, as a transport's rest do, whether or not it took the others. Any
    /// living unit on the map with room for a garrison serves: the original asks no owner.
    pub(crate) fn walk_to_garrison(&mut self, player: u8, listed: &[u32], container: u32) {
        let Some(host) = self.index_of(container) else { return };
        let building = self.units()[crate::map::index(host)];
        let room = self.kind(building.owner, building.class).garrison_capacity;
        if !building.alive || building.held || building.hit_points < 1 || room == 0 {
            return;
        }
        let mut rest = [0u32; MEMBERS_MAX];
        let mut resting = 0;
        for &id in listed {
            let found = self.walks_or_held(player, id).filter(|i| *i != host);
            let Some(index) = found else { continue };
            let unit = self.units()[crate::map::index(index)];
            if unit.hit_points > 0 && !self.class_of(&unit).can_garrison {
                rest[resting] = index;
                resting += 1;
            }
        }
        self.walk_to_load(player, &rest[..resting], self.kept_tile(&building));
        assert!(resting <= listed.len(), "each listed unit once");
        assert!(!rest[..resting].contains(&host), "not the building itself");
    }

    /// Step 4: the rest, `rest` (indices), walk to tile `point`'s corner in a group of each
    /// movement kind.
    fn walk_to_load(&mut self, player: u8, rest: &[u32], point: (u32, u32)) {
        for kind in 1..=4 {
            let mut members = [0u32; MEMBERS_MAX];
            let mut count = 0;
            for &index in rest {
                if self.of_kind(index, kind) {
                    members[count] = index;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            self.walk_as_one(player, &mut members[..count], point);
        }
        assert!(rest.len() <= MEMBERS_MAX, "a bounded list");
        assert!(point.0 < self.map().side() && point.1 < self.map().side(), "on the map");
    }

    /// `members` (indices, at least one) as one new group with its own short line, of which
    /// those that can move walk to tile `point`'s corner.
    fn walk_as_one(&mut self, player: u8, members: &mut [u32], point: (u32, u32)) {
        assert!(!members.is_empty(), "a group with members");
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let corner = [point.0 as f32, point.1 as f32, 0.0];
        if let Some(slot) = self.group_build(player, members) {
            let line = self.moves.formations.own_line();
            self.moves.formations.groups[usize::from(slot - 1)] = line;
        }
        let kept = self.keep_mobile(members);
        if kept > 0 {
            let left = self.issue_move_goals(player, &mut members[..kept], corner, (0.0, 0));
            assert!(left <= kept, "only members are left");
        }
    }
}

/// The library sort of the list by unit id (`u+0x24`), then `std::unique`: how many stay.
fn sort_unique(world: &World<'_>, list: &mut [u32]) -> usize {
    let id = |index: u32| world.units()[crate::map::index(index)].id;
    crate::stl_sort::sort(list, &|a, b| id(*a) < id(*b));
    let mut kept = 0;
    for at in 0..list.len() {
        if kept == 0 || id(list[kept - 1]) != id(list[at]) {
            list[kept] = list[at];
            kept += 1;
        }
    }
    assert!(kept >= 1 || list.is_empty(), "one at least of a list");
    assert!(list[..kept].windows(2).all(|w| id(w[0]) < id(w[1])), "ascending, no repeats");
    kept
}

/// Class slot 55 (`PickNearestPassenger_00608d6b`): the position in `set` of the passenger
/// whose tile is nearest the transport's (`IntPointSquaredDistanceFloat_0041210d`), the first
/// of equals.
fn nearest(world: &World<'_>, host: u32, set: &[u32]) -> usize {
    let own = world.anchor(&world.units()[crate::map::index(host)]);
    let squared = |index: u32| {
        let (x, y) = world.units()[crate::map::index(index)].tile();
        let (dx, dy) = (i64::from(x) - i64::from(own.0), i64::from(y) - i64::from(own.1));
        dx * dx + dy * dy
    };
    let mut best = 0;
    for at in 1..set.len() {
        if squared(set[at]) < squared(set[best]) {
            best = at;
        }
    }
    assert!(best < set.len(), "a member of the set");
    assert!(set.iter().all(|i| squared(*i) >= squared(set[best])), "none nearer");
    best
}

/// The index on a line of `count` tiles where a transport of speed `own` meets a passenger of
/// speed `other` (00605699): `count · own / (other + own)` on the x87 stack, stored as `f32`,
/// `fistp` (ties to even) and one less when that is above it. A quotient past the line's last
/// tile (a passenger that does not move) or not a number keeps to the line **[port: the
/// original reads past its vector]**.
pub(crate) fn share_of_line(count: usize, own: f32, other: f32) -> usize {
    assert!(count >= 1, "a line lists its end at least");
    #[allow(clippy::cast_precision_loss, reason = "a bounded line")]
    let share = (rts_engine::scalar::X87::load_double(count as f64) * own
        / (rts_engine::scalar::X87::load(other) + own))
        .store();
    if share.is_nan() || share < 0.0 {
        return 0;
    }
    let rounded = rts_engine::scalar::round_ties_even(share);
    #[allow(clippy::cast_precision_loss, reason = "a small whole number")]
    let floor = if (rounded as f32) > share { rounded - 1 } else { rounded };
    let at = usize::try_from(floor).unwrap_or(0).min(count - 1);
    assert!(at < count, "a tile of the line");
    assert!(share >= 0.0, "a share of the way");
    at
}

/// A tile of the map as the goal's words.
fn short_tile((x, y): (u32, u32)) -> (u16, u16) {
    let tile = (u16::try_from(x).expect("a small map"), u16::try_from(y).expect("a small map"));
    assert!(u32::from(tile.0) == x, "exact");
    assert!(u32::from(tile.1) == y, "exact");
    tile
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Order;
    use crate::world::tests::Fixture;

    /// A land transport (class 5, unit class 16) with room for two, loading within 1.5, that
    /// the fighters (class 1) fit in and the class 2 units do not.
    fn with_transport() -> Fixture {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.unit_class = KINDS[0];
        (transport.transport_capacity, transport.load_range, transport.unload_range) =
            (2, 1.5, 2.0);
        (transport.attack, transport.combat_type, transport.hit_points) = (0.0, None, 100);
        fixture.classes.push(transport);
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture
    }

    /// `units` as the members of one load into `transport`, in order.
    fn load(world: &mut World<'_>, units: &[u32], transport: u32) {
        for (at, &unit) in units.iter().enumerate() {
            let mut marks = 0;
            if at == 0 {
                marks |= FIRST;
            }
            if at + 1 == units.len() {
                marks |= LAST;
            }
            let member = load_member(Action::Load { unit, transport }, marks).unwrap();
            let Action::Member { order, unit, a, b, marks } = member else { unreachable!() };
            world.order_member(1, (order, unit), (a, b), marks);
        }
    }

    /// 00605699's index: `n · v_t / (v_p + v_t)` stored, rounded to even and taken down when
    /// above, so the floor: 10 tiles at equal speeds give 5, a transport twice as fast 6
    /// (6.67, rounded to 7, above), a line of one its only tile, and a passenger that does not
    /// move the line's last tile, where the original reads past its vector.
    #[test]
    fn the_meeting_tile_is_the_speeds_share_of_the_line() {
        assert_eq!(share_of_line(10, 1.0, 1.0), 5);
        assert_eq!(share_of_line(10, 2.0, 1.0), 6);
        assert_eq!(share_of_line(4, 1.0, 1.0), 2);
        assert_eq!(share_of_line(1, 3.0, 1.0), 0);
        assert_eq!(share_of_line(7, 1.0, 0.0), 6);
        assert_eq!(share_of_line(7, 0.0, 0.0), 0, "0 / 0 keeps to the start");
    }

    /// The selection's load (`EEMLoadTransport::Execute` 004b9446 with −1), the transport and
    /// a class 2 unit among the members: nothing happens before the last member; then the three
    /// fighters, sorted into the set, all walk to the one meeting tile, which is on the line
    /// from the transport's tile (6, 6) to the nearest fighter's (5, 4), `[(6, 6), (5, 5),
    /// (5, 4), (5, 4)]`, at index 4 · ½ = 2, (5, 4) (the port's straight-line share gave (6, 5)),
    /// and the transport moves there; the class 2 unit, which it cannot take, walks to the
    /// tile's corner instead. Two runs agree.
    #[test]
    fn the_selection_loads_as_one_set_and_the_rest_walk_to_it() {
        let run = || {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let riders: [u32; 3] = core::array::from_fn(|i| {
                #[allow(clippy::cast_precision_loss, reason = "a small offset")]
                let x = 3.5 + i as f32;
                world.spawn(1, 1, x, 4.5, None).unwrap()
            });
            let walker = world.spawn(1, 2, 3.5, 8.5, None).unwrap();
            let listed = [riders[2], transport, riders[0], walker, riders[1]];
            world.order_member(1, (LOAD, riders[2]), (transport, 0), FIRST);
            assert!(riders.iter().all(|r| world.unit(*r).unwrap().ferry == Ferry::None));
            load(&mut world, &listed, transport);
            for rider in riders {
                let unit = world.unit(rider).unwrap();
                assert_eq!(unit.ferry, Ferry::Boarding { transport }, "in the set");
                assert!(matches!(unit.order, Order::Move { goal: (5, 4) }), "{:?}", unit.order);
            }
            let carrier = world.unit(transport).unwrap();
            assert_eq!(carrier.ferry, Ferry::Meeting, "the transport meets them");
            assert!(matches!(carrier.order, Order::Move { goal: (5, 4) }), "{:?}", carrier.order);
            let rest = world.unit(walker).unwrap();
            assert_eq!(rest.ferry, Ferry::None, "not taken");
            assert!(matches!(rest.order, Order::Move { goal: (5, 4) }), "{:?}", rest.order);
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// A load with nobody the transport may take sends them to the transport's own tile, and a
    /// named passenger is a list of one.
    #[test]
    fn nobody_to_carry_walks_to_the_transport() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let walker = world.spawn(1, 2, 3.5, 8.5, None).unwrap();
        world.order_load_list(1, &[walker], transport);
        let rest = world.unit(walker).unwrap();
        assert!(matches!(rest.order, Order::Move { goal: (6, 6) }), "{:?}", rest.order);
        assert_eq!(world.unit(transport).unwrap().ferry, Ferry::None, "no meeting");
    }

    /// A load that names its passenger does nothing while its sender has nothing selected
    /// (`GetGroupLeader_004039d7` at 004b94d0; mixed game 1102, tick 13,149, a citizen sent to
    /// explore): the unit keeps its order. With any unit of its own selected, the transport it
    /// is, the load goes ahead.
    #[test]
    fn a_named_load_needs_a_selection() {
        use crate::command::{Action, Command};
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let walker = world.spawn(1, 2, 3.5, 8.5, None).unwrap();
        let load = |world: &mut World<'_>| {
            let action = Action::Load { unit: walker, transport };
            world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
            world.unit(walker).unwrap().order
        };
        world.order_move(1, walker, (2, 7));
        let kept = world.unit(walker).unwrap().order;
        assert_eq!(load(&mut world), kept, "nothing selected, nothing ordered");
        world.order_select(1, transport, true);
        let sent = load(&mut world);
        assert!(matches!(sent, Order::Move { goal: (6, 6) }), "to the transport: {sent:?}");
    }

    /// The plague keeps a unit off a transport (0060a27d), whether listed or named: it walks to
    /// the transport's meeting tile with the rest, and the healthy one beside it boards. Once
    /// the calamity has let it go it may board, and a fire's mark keeps nobody ashore.
    #[test]
    fn the_plagued_are_not_taken_aboard() {
        extern crate std;
        use crate::calamity::{Class, KIND_FIRE, KIND_PLAGUE};
        let mut fixture = with_transport();
        let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 1];
        sets[0][0] = 0b10;
        fixture.sets = sets;
        let class = |kind| Class { kind, duration_milliseconds: 300_000, ..Class::default() };
        fixture.calamities = std::vec![class(KIND_PLAGUE), class(KIND_FIRE)];
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let sick = world.spawn(1, 1, 3.5, 4.5, None).unwrap();
        let healthy = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        world.trigger_calamity(0, (3, 4), Some(sick));
        assert_eq!((world.afflictions(sick), world.afflictions(healthy)), (1, 0), "one is sick");
        world.order_load_list(1, &[sick, healthy], transport);
        assert_eq!(world.unit(healthy).unwrap().ferry, Ferry::Boarding { transport });
        assert_eq!(world.unit(sick).unwrap().ferry, Ferry::None, "left with the rest");
        assert!(matches!(world.unit(sick).unwrap().order, Order::Move { .. }), "it walks");
        let index = |world: &World<'_>, id| world.index_of(id).unwrap();
        let host = index(&world, transport);
        assert!(!world.loadable_now(host, index(&world, sick)), "the plague's bit");
        world.calamity_count = 0;
        world.unmark_afflicted(sick, KIND_PLAGUE);
        assert!(world.loadable_now(host, index(&world, sick)), "well again");
        world.trigger_calamity(1, (3, 4), Some(sick));
        assert_eq!(world.afflictions(sick), 4, "on fire");
        assert!(world.loadable_now(host, index(&world, sick)), "a fire keeps nobody ashore");
    }

    /// A unit a trigger froze takes no command (`+0x335` clear, 0060a25f), so it isn't loaded, and
    /// the rest's group leaves it out too (`KeepMobileUnitsInGroup_005dee09`): it stays where it
    /// is without an order while the one beside it boards, and boards once thawed.
    #[test]
    fn a_unit_a_trigger_froze_is_not_loaded() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let [frozen, free] = [3.5, 4.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        let index = world.index_of(frozen).unwrap();
        world.freeze(index, true);
        world.order_load_list(1, &[frozen, free], transport);
        assert_eq!(world.unit(free).unwrap().ferry, Ferry::Boarding { transport });
        let kept = world.unit(frozen).unwrap();
        assert_eq!((kept.ferry, kept.order), (Ferry::None, Order::Idle), "passed over");
        world.freeze(index, false);
        world.order_load_list(1, &[frozen], transport);
        assert_eq!(world.unit(frozen).unwrap().ferry, Ferry::Boarding { transport }, "thawed");
    }

    /// A load ordered again with its soldiers aboard (emulator game r8, tick 8904): slot 63
    /// puts them with the rest, and each takes a location goal beside the transport's tile and
    /// PrepareToMove (8000) though it is off the map, where its request plans no path
    /// (`RequestUnitPath` 004a1b38), as NeoEE's dump shows at 8918. They stay aboard, and let
    /// out they go Idle, which drops the goal.
    #[test]
    fn soldiers_aboard_take_the_rests_goals() {
        use crate::behavior::action::{IDLE, PREPARE_TO_MOVE};
        let tweak = |fixture: &mut Fixture| {
            let made = with_transport();
            fixture.classes.push(*made.classes.last().unwrap());
            fixture.classes[1].fits[0] = true;
            fixture.classes[1].population = 1;
            fixture.classes[1].inner_collision_sphere = 0.5;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let host = world.index_of(transport).unwrap();
            let riders: [u32; 2] = core::array::from_fn(|i| {
                #[allow(clippy::cast_precision_loss, reason = "a small offset")]
                let x = 4.5 + i as f32;
                world.spawn(1, 1, x, 5.5, None).unwrap()
            });
            for rider in riders {
                let index = world.index_of(rider).unwrap();
                world.unit_mut(index).ferry = Ferry::Boarding { transport };
                world.board(index, host);
            }
            world.order_load_list(1, &riders, transport);
            let goals = riders.map(|rider| {
                let unit = world.unit(rider).unwrap();
                assert!(unit.held && unit.ferry == Ferry::Carried { transport }, "still aboard");
                assert_eq!((unit.action, unit.waypoints_left()), (PREPARE_TO_MOVE, 0));
                assert!(unit.queued.is_empty(), "one goal");
                let Target::Location { x, y, .. } = unit.goal.target else { panic!("a place") };
                assert!(x.abs_diff(6) <= 1 && y.abs_diff(6) <= 1, "beside the transport");
                unit.goal.target.point_words()
            });
            assert_ne!(goals[0], goals[1], "each its own place in the line");
            world.unload(host, (8, 7));
            for rider in riders {
                let unit = world.unit(rider).unwrap();
                assert!(!unit.held, "let out");
                assert_eq!((unit.action, unit.goal.is_some()), (IDLE, false), "its goal dropped");
            }
        });
    }

    /// The members round trip: a load's member stands for the plain load, the transport's own
    /// too, and nothing else is a load's member.
    #[test]
    fn load_members_stand_for_the_load() {
        let plain = Action::Load { unit: 7, transport: 9 };
        let member = load_member(plain, FIRST | LAST).unwrap();
        assert_eq!(
            member,
            Action::Member { order: LOAD, unit: 7, a: 9, b: 0, marks: FIRST | LAST }
        );
        let itself = load_member(Action::Load { unit: 9, transport: 9 }, 0);
        assert!(itself.is_some(), "the transport is a member of the selection");
        assert_eq!(load_member(Action::Stop { unit: 7 }, 0), None);
        assert_eq!(crate::group_move::member_of(plain, FIRST), None, "a named load is plain");
    }
}
