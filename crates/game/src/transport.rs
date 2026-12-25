//! Transports (`notes/movement.md` 5): ships, helicopters, land transports and the Fortress
//! carrying units. A passenger ordered aboard walks to the rendezvous point and boards when
//! within the transport's reach, while a mobile transport moves to meet it; boarding takes room
//! equal to its population and is refused when there is too little. Aboard, it is held off the
//! map, takes no orders, and goes where the transport goes. Ordered to unload at a point, the
//! transport goes there and, within its unloading reach, sets every passenger it can down where
//! the free-spot search finds room around the point (`crate::free_spot`). A transport that dies takes its passengers with it;
//! a land transport or a Fortress lets them out as a blow takes it to a tenth of its hit points
//! (`crate::unload_all`).
//!
//! Deviations, with the original's reasons in the notes: the load on a list, its set and its
//! rendezvous are `crate::group_load`'s, as the original's (a ship's two tiles
//! `crate::ship_rendezvous`'s); an unscripted transport meets its passengers under a move, not
//! a load goal, and those ordered while it sails go to the same point; boarding measures centre
//! to centre; a carried unit keeps the transport's position, where the original
//! moves it to −10000; a transport that cannot reach its unload point gives up rather than
//! planning again. Which units a transport takes and where it may unload, by its kind's areas,
//! is `crate::transport_rules`. Not ported: the Fortress's rendezvous, capacity upgrades
//! (stat 15), the computer players' transports, and the panel's buttons and sounds. One passenger is let out where its
//! transport stands by `EEMImmediateCargoUnload` (0x95, `order_unload_passenger`).

use crate::classes::Class;
use crate::scalar::X87;
use crate::triggers::to_area::PutBack;
use crate::units::Order;
use crate::world::World;

/// The carrier unit classes (`class+0x4b4`) that transport, in the order of `Class::fits`:
/// land (16), helicopter (17), naval (18) and the Fortress (29) (`CanTransport` 00609095).
pub const KINDS: [i32; 4] = [16, 17, 18, 29];
pub(crate) const LAND: usize = 0;
const HELICOPTER: usize = 1;
const NAVAL: usize = 2;
pub(crate) const FORTRESS: usize = 3;
/// The siege towers (objects 103 and 308), whose unload searches no walls (`FUN_0060a2ed`).
pub(crate) const SIEGE_TOWERS: [u16; 2] = [103, 308];
/// The strings of a passenger kept aboard (slot 58 of the transports' classes: 00601e2c, and
/// `EEUCFortress`'s).
const KEPT_ABOARD: u16 = 0x7c38;
const KEPT_IN_FORTRESS: u16 = 0x7c39;
/// The alert of an unload order whose transport refuses the point (`EEMUnloadTransport::
/// Execute` 004bf756), the unload cursor's too (`UnloadModeMouse_006591fc`).
pub(crate) const UNLOAD_REFUSED: i32 = 0x7c3b;
/// The most occupants a holder lists: a transport's room is at most 1000 population.
pub(crate) const OCCUPANTS_MAX: usize = 1024;
/// The unit set whose holders let one passenger out unchecked (`FUN_005eeeb8`).
const OPEN_UNLOAD_SET: i32 = 99;

const _: () = assert!(OCCUPANTS_MAX >= 1000, "a full transport's passengers");
const _: () = assert!(KINDS.len() == 4, "a fit flag per kind");
const _: () = assert!(LAND < HELICOPTER && HELICOPTER < NAVAL, "kinds in the flags' order");
const _: () = assert!(KINDS[FORTRESS] == 29, "the Fortress is unit class 29");

/// What a unit is doing with a transport.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ferry {
    #[default]
    None,
    /// A passenger on its way to board `transport` (a clone of the `EEUGLoadTransport` goal).
    Boarding { transport: u32 },
    /// A passenger aboard `transport` (`u+0x1d8`), held off the map.
    Carried { transport: u32 },
    /// A transport moving to its rendezvous point to meet passengers.
    Meeting,
    /// A transport going to unload at tile `(x, y)` (`EEUGUnloadTransport`).
    Unloading { x: u16, y: u16 },
}

impl Ferry {
    /// A tag and a word, for saves and the checksum.
    pub fn words(self) -> (u8, u32) {
        let words = match self {
            Ferry::None => (0, 0),
            Ferry::Boarding { transport } => (1, transport),
            Ferry::Carried { transport } => (2, transport),
            Ferry::Meeting => (3, 0),
            Ferry::Unloading { x, y } => (4, u32::from(x) << 16 | u32::from(y)),
        };
        assert!(words.0 <= 4, "a known tag");
        assert!(Ferry::from_words(words.0, words.1) == Some(self), "the words read back");
        words
    }

    /// The state `words` wrote, or none for words it never writes.
    pub fn from_words(tag: u8, word: u32) -> Option<Ferry> {
        let half = |v: u32| u16::try_from(v).ok();
        let ferry = match tag {
            0 if word == 0 => Ferry::None,
            1 => Ferry::Boarding { transport: word },
            2 => Ferry::Carried { transport: word },
            3 if word == 0 => Ferry::Meeting,
            4 => Ferry::Unloading { x: half(word >> 16)?, y: half(word & 0xffff)? },
            _ => return None,
        };
        assert!(tag <= 4, "only the tags written");
        assert!(ferry != Ferry::None || tag == 0, "none is tag 0");
        Some(ferry)
    }
}

/// The transport kind of `class` (an index into `KINDS`), or none when it carries nobody.
pub fn kind_of(class: &Class) -> Option<usize> {
    let kind = KINDS.iter().position(|k| *k == class.unit_class)?;
    let carries = class.transport_capacity > 0;
    assert!(kind < KINDS.len(), "a kind");
    assert!(!carries || class.transport_capacity <= 1000, "a bounded room");
    carries.then_some(kind)
}

impl World<'_> {
    /// How many units ride in the transport `transport`, and the population they take.
    pub fn aboard(&self, transport: u32) -> (u32, u32) {
        let (mut count, mut population) = (0u32, 0u32);
        for (_, unit) in self.marked(crate::rosters::Mark::Carried) {
            if unit.ferry == (Ferry::Carried { transport }) {
                count += 1;
                population =
                    population.saturating_add(self.kind(unit.owner, unit.class).population);
            }
        }
        assert!(count <= self.unit_count, "a passenger is a unit");
        assert!(count > 0 || population == 0, "no room taken without passengers");
        (count, population)
    }

    /// The room left in transport `index`, in population (`u+0x2a4`): its class's capacity
    /// less what its passengers take.
    pub fn room(&self, index: u32) -> u32 {
        let unit = self.units[crate::map::index(index)];
        let capacity = self.kind(unit.owner, unit.class).transport_capacity;
        let (_, taken) = self.aboard(unit.id);
        let room = capacity.saturating_sub(taken);
        assert!(room <= capacity, "room within the capacity");
        assert!(capacity <= 1000, "a bounded capacity");
        room
    }

    /// Whether transport `host` may carry unit `index` (class slot 60,
    /// `World::transport_takes`): the host is a transport, the unit's class fits its kind, the
    /// kind's area rule holds, and the unit carries nobody itself.
    pub(crate) fn can_carry(&self, host: u32, index: u32) -> bool {
        let passenger = self.units[crate::map::index(index)];
        let takes = self.transport_takes(host, index);
        let empty = self.aboard(passenger.id).0 == 0;
        assert_ne!(host, index, "a transport does not carry itself");
        assert!(
            !takes || kind_of(self.class_of(&self.units[crate::map::index(host)])).is_some(),
            "a transport takes"
        );
        takes && empty
    }

    /// Where an unscripted transport already meeting passengers is bound: the tile of its move
    /// (the rendezvous its load goal would hold, `EEUGLoadTransport`, which a passenger added
    /// to the goal, `AddLoadUnits_00613277`, takes with its clone), or where it stands once
    /// there, so every passenger walks to the one point. Before, a later passenger was sent where
    /// the transport stood when ordered, short of the point it was still sailing to, and waited
    /// there, out of reach, for good (`notes/computer_players.md` 5.2.10).
    pub(crate) fn meeting_tile(&self, carrier: &crate::units::Unit) -> (u16, u16) {
        let bound = match (carrier.order, carrier.goal.target) {
            (Order::Move { goal: (x, y) }, _)
            | (_, crate::behavior::Target::Location { x, y, .. }) => {
                Some((f32::from(x) + 0.5, f32::from(y) + 0.5))
            }
            _ => None,
        };
        let point = bound.unwrap_or((carrier.x, carrier.y));
        assert!(carrier.ferry == Ferry::Meeting, "a transport meeting passengers");
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "on the map");
        self.tile_at(point)
    }

    /// The tile a later passenger of an unscripted ship already meeting walks to, beside the
    /// ship's point `water`: the tile itself when the passenger may stand on it (shallows), else
    /// the tile beside it the passenger may stand on nearest the passenger, the first in ring
    /// order on a tie, else `water` **[port: the original's ship holds a load goal whose
    /// passengers' tile every passenger takes, `crate::ship_rendezvous`; an unscripted ship
    /// keeps only its move]**.
    pub(crate) fn shore_side(&self, index: u32, water: (u16, u16)) -> (u16, u16) {
        let passenger = self.units[crate::map::index(index)];
        let passes = self.kind(passenger.owner, passenger.class).passes;
        let (wx, wy) = (u32::from(water.0), u32::from(water.1));
        if self.map.passable(wx, wy, &passes) {
            return water;
        }
        let mut best: Option<((u16, u16), f32)> = None;
        for (dx, dy) in [(-1i64, -1i64), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
        {
            let (Ok(x), Ok(y)) =
                (u32::try_from(i64::from(wx) + dx), u32::try_from(i64::from(wy) + dy))
            else {
                continue;
            };
            if x >= self.map.side() || y >= self.map.side() || !self.map.passable(x, y, &passes) {
                continue;
            }
            #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
            let (ex, ey) = (x as f32 + 0.5 - passenger.x, y as f32 + 0.5 - passenger.y);
            let squared = ex * ex + ey * ey;
            if best.is_none_or(|(_, b)| squared < b) {
                best = Some((
                    (
                        u16::try_from(x).ok().unwrap_or(water.0),
                        u16::try_from(y).ok().unwrap_or(water.1),
                    ),
                    squared,
                ));
            }
        }
        let side = best.map_or(water, |(tile, _)| tile);
        assert!(side.0.abs_diff(water.0) <= 1 && side.1.abs_diff(water.1) <= 1, "beside it");
        assert!(passenger.alive, "a living passenger");
        side
    }

    /// The tile under a point on the map.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
    fn tile_at(&self, (x, y): (f32, f32)) -> (u16, u16) {
        let side = self.map.side();
        assert!(x >= 0.0 && y >= 0.0, "on the map");
        let tile = ((x as u32).min(side - 1), (y as u32).min(side - 1));
        assert!(tile.0 < side && tile.1 < side, "a tile of the map");
        (u16::try_from(tile.0).expect("small map"), u16::try_from(tile.1).expect("small map"))
    }

    /// A command from `player` for its transport `transport` alone to unload at tile `(x, y)`
    /// (the port's own order, for the computer players, the triggers and the port's protocol;
    /// the original's message orders the whole selection, `crate::group_unload`): a transport
    /// with passengers goes there to unload, as one member of the original's group would
    /// ([`World::unload_goal`]); anything else just moves there.
    pub(crate) fn order_unload(&mut self, player: u8, transport: u32, (x, y): (u16, u16)) {
        let side = self.map.side();
        let Some(host) = self.owned(player, transport) else { return };
        if u32::from(x) >= side
            || u32::from(y) >= side
            || self.map.tile(x.into(), y.into()).is_none()
        {
            return;
        }
        let carrying = self.loaded_transport(host);
        if !self.unload_goal(player, host, (x, y), false) {
            // A transport with occupants refusing the point lists an alert for the sender at
            // the point (`MinimapFlare_0055eda6` kind 2, 0x7c3b).
            if carrying {
                let _ =
                    self.raise_alert_event(player, (i32::from(x), i32::from(y)), UNLOAD_REFUSED);
            }
            self.order_move(player, transport, (x, y));
        }
        assert!(u32::from(x) < side && u32::from(y) < side, "on the map");
        assert!(self.units[crate::map::index(host)].alive, "the living unload");
    }

    /// Whether unit `host` is a transport (`IsTransportContainerKind_00404b37`: unit classes
    /// 16, 17, 18 and 29) with somebody aboard (`TerrainObjectListCount_0042e347`, its
    /// occupant list).
    pub(crate) fn loaded_transport(&self, host: u32) -> bool {
        let unit = self.units[crate::map::index(host)];
        let class = self.class_of(&unit).unit_class;
        let loaded = KINDS.contains(&class) && self.aboard(unit.id).0 > 0;
        assert!(unit.alive || !loaded, "the dead carry nobody");
        assert!(!loaded || !unit.held, "a carried unit carries nobody");
        assert!(!loaded || KINDS.contains(&class), "a transport");
        loaded
    }

    /// The point an unload goal for `host` at tile `(x, y)` holds (`EEUGUnloadTransport` 00615a1f):
    /// while the transport has occupants and its class accepts the point (slot 61,
    /// `ComputeApproachPoints_00615cf5` asking `CanUnloadAtPoint_00615cbc` first), the point
    /// its class's slot 57 gives: the land transport's and the helicopter's (00608e52) the
    /// point itself, the Fortress's (00601dd6) the Fortress's own tile, so it lets its
    /// passengers out around itself, the ship's (00607410) its shore approach
    /// (`crate::unload_approach`); else the tile as given. Activation (00615e6a) asks again for
    /// a computer player's transport whose first occupant is a citizen or a fishing boat, in
    /// the same tick, which gives the same points.
    pub(crate) fn unload_point(
        &mut self,
        host: u32,
        target: (i32, i32),
    ) -> crate::unload_approach::Approach {
        let unchanged =
            crate::unload_approach::Approach { water: target, shore: target, point: target };
        let on_map = u32::try_from(target.0).ok().zip(u32::try_from(target.1).ok());
        let accepted = on_map.is_some_and(|tile| self.transport_unloads_at(host, tile));
        if !accepted || self.aboard(self.units[crate::map::index(host)].id).0 == 0 {
            return unchanged;
        }
        let approach = self.approach_from(host, target, (0, 0));
        assert!(accepted, "only an accepted point is approached");
        assert!(self.units[crate::map::index(host)].alive, "a living transport");
        assert!(approach.point.0 > -(1 << 20) && approach.point.1 > -(1 << 20), "a bounded point");
        approach
    }

    /// `ComputeApproachPoints_00615cf5` for an unload goal of transport `host` whose point has
    /// been set to `target` and whose shore tile (`+0x2c`) holds `shore` from before: with the
    /// point accepted, the class's slot 57; refused, the goal as it was.
    pub(crate) fn approach_from(
        &mut self,
        host: u32,
        target: (i32, i32),
        shore: (i32, i32),
    ) -> crate::unload_approach::Approach {
        let unchanged = crate::unload_approach::Approach { water: target, shore, point: target };
        let on_map = u32::try_from(target.0).ok().zip(u32::try_from(target.1).ok());
        if !on_map.is_some_and(|tile| self.transport_unloads_at(host, tile)) {
            return unchanged;
        }
        let approach = match kind_of(self.class_of(&self.units[crate::map::index(host)])) {
            Some(FORTRESS) => {
                let own = self.holder_tile(&self.units[crate::map::index(host)]);
                crate::unload_approach::Approach { water: own, shore: own, point: own }
            }
            Some(NAVAL) => self.naval_approach(host, target, shore),
            _ => crate::unload_approach::Approach { shore: target, ..unchanged },
        };
        assert!(self.units[crate::map::index(host)].alive, "a living transport");
        assert!(approach.point.0 > -(1 << 20) && approach.point.1 > -(1 << 20), "a bounded point");
        approach
    }

    /// Gives transport `host` of `player` an unload goal at tile `(x, y)` when it has
    /// passengers and its class accepts the goal's point ([`World::unload_point`], then
    /// `CanUnloadAtPoint_00615cbc` on the point the goal holds): a scripted transport holds the
    /// goal (`EEUGUnloadTransport`, the port's `Target::Unload`), which its activation (00615e6a)
    /// starts in PrepareToMove, and its script walks it there and unloads
    /// (`crate::behavior::unloads`); an unscripted one walks there as the port's own
    /// `Ferry::Unloading`. A group's goal is `routed` (`+0x1d`) before it is pushed and the
    /// transport enters PrepareToMove (005dc945, then 005dcd03). Returns whether it took the
    /// goal; refused, it is left as it was.
    pub(crate) fn unload_goal(
        &mut self,
        player: u8,
        host: u32,
        tile: (u16, u16),
        routed: bool,
    ) -> bool {
        let Some((point, approach)) = self.unload_accepted(host, tile) else { return false };
        let transport = self.units[crate::map::index(host)].id;
        if self.units[crate::map::index(host)].action == 0 {
            self.order_move(player, transport, point);
            let carrier = &mut self.units[crate::map::index(host)];
            carrier.ferry = Ferry::Unloading { x: point.0, y: point.1 };
            return true;
        }
        // `AdvanceGoalQueue(0)` before the queue is emptied (`IssueMoveGoals_005db641` 005dccee),
        // as a plain move's: a ship on its way along auto waypoints wakes the next one, which
        // asks its path and so empties the tiles avoided since the last repath, and the path to
        // unload goes over them (islands game 8605, tick 6,848).
        self.advance_and_activate(host);
        let carrier = &mut self.units[crate::map::index(host)];
        // The goal replaces a load goal the transport held (a meeting).
        carrier.ferry = Ferry::None;
        self.clear_builds(host);
        let target =
            crate::behavior::Target::Unload { x: point.0, y: point.1, ends: approach.ends() };
        let order = crate::behavior::Goal { target, player: true, attempts: 0 };
        if self.give_order(host, order, false) {
            if routed {
                self.mark_fresh(host, target, false);
            }
            self.enter(host, crate::behavior::action::PREPARE_TO_MOVE);
        }
        assert!(self.units[crate::map::index(host)].alive, "the living unload");
        assert!(u32::from(point.0) < self.map.side(), "on the map");
        assert!(u32::from(point.1) < self.map.side(), "on the map");
        true
    }

    /// The tile an unload goal for `host` at tile `(x, y)` holds, with its approach, when
    /// `host` is a loaded transport whose class accepts it ([`World::unload_goal`]).
    fn unload_accepted(
        &mut self,
        host: u32,
        (x, y): (u16, u16),
    ) -> Option<((u16, u16), crate::unload_approach::Approach)> {
        if !self.loaded_transport(host) {
            return None;
        }
        let approach = self.unload_point(host, (i32::from(x), i32::from(y)));
        let side = i32::try_from(self.map.side()).expect("small map");
        let on_map = (0..side).contains(&approach.point.0) && (0..side).contains(&approach.point.1);
        if !on_map {
            return None;
        }
        let point = (
            u16::try_from(approach.point.0).expect("on the map"),
            u16::try_from(approach.point.1).expect("on the map"),
        );
        assert!(u32::from(point.0) < self.map.side(), "on the map");
        assert!(u32::from(point.1) < self.map.side(), "on the map");
        self.transport_unloads_at(host, (u32::from(point.0), u32::from(point.1)))
            .then_some((point, approach))
    }

    /// A trigger's unload order for `host` at tile `tile` (005b3dde..005b3ed9): a loaded
    /// transport its class lets unload there takes the unload goal, any other member a location
    /// goal at the tile's corner, with no alert for a refusal. Either goal is given as a cast is
    /// ([`World::advance_and_push`]), so what was queued farther back waits behind it, and
    /// PrepareToMove is entered. An unscripted member is ordered as a player's is **[port]**.
    pub(crate) fn trigger_unload(&mut self, host: u32, tile: (u16, u16)) {
        use crate::behavior::{Facing, Goal, Point, Target, action};
        let unit = self.units[crate::map::index(host)];
        assert!(unit.alive, "a living member");
        if unit.action == 0 {
            return self.order_unload(unit.owner, unit.id, tile);
        }
        let target = match self.unload_accepted(host, tile) {
            Some((point, approach)) => {
                Target::Unload { x: point.0, y: point.1, ends: approach.ends() }
            }
            None => Target::Location {
                x: tile.0,
                y: tile.1,
                point: Point::exact(f32::from(tile.0), f32::from(tile.1), 0.0),
                facing: Facing::NONE,
            },
        };
        self.advance_and_push(host, Goal { target, player: true, attempts: 0 });
        // The goal replaces a load, a boarding or a garrison the member was on.
        let member = &mut self.units[crate::map::index(host)];
        if !matches!(member.ferry, Ferry::Carried { .. }) {
            member.ferry = Ferry::None;
        }
        member.garrison_into = None;
        self.enter(host, action::PREPARE_TO_MOVE);
        assert!(u32::from(tile.0) < self.map.side(), "on the map");
    }

    /// A command to set passenger `unit` down from `transport` where the transport stands
    /// (`EEMImmediateCargoUnload::Execute` 004b77fa, the icon bar's click on a passenger). The
    /// message names both units and the original checks no sender, so neither does this: the
    /// holder must exist with hit points left and carry the passenger (`FUN_0044e4e0`), and
    /// `FUN_005eeeb8` then asks the transport's class whether it may let it out (slot 59: yes
    /// for land, naval and helicopter transports; the Fortress only while its owner's
    /// population with the passenger stays within the cap, 00601e40) and places it on a free
    /// tile around the holder's own within `round(unload_range)`; with no tile it stays aboard.
    /// A refusal lists an alert for the holder's owner at the holder's tile
    /// (`MinimapFlare_0055eda6` with the class's string, slot 58: 0x7c38, the Fortress's
    /// 0x7c39; `crate::player_events`).
    /// A holder that is not a transport is left alone: the original has a branch for one (its
    /// reach is `stats+0x9c`), but the message's one sender, the icon bar (006446e0), asks for
    /// a transport first.
    pub(crate) fn order_unload_passenger(&mut self, transport: u32, unit: u32) {
        let (Some(host), Some(index)) = (self.index_of(transport), self.index_of(unit)) else {
            return;
        };
        let (carrier, passenger) =
            (self.units[crate::map::index(host)], self.units[crate::map::index(index)]);
        let aboard = passenger.held && passenger.ferry == (Ferry::Carried { transport });
        if !carrier.alive || carrier.hit_points == 0 || !passenger.alive || !aboard {
            return;
        }
        let Some(kind) = kind_of(self.kind(carrier.owner, carrier.class)) else { return };
        if !self.try_unload_occupant(host, index) {
            self.alert_kept_aboard(host, kind);
        }
        assert!(self.units[crate::map::index(host)].alive, "the holder lives on");
    }

    /// `FUN_005eeeb8` (`TryUnloadOccupant`) on transport `host` for its passenger `index`: the
    /// class's slot 59 may refuse (a Fortress past its owner's cap), else the passenger is set
    /// down on a free tile round the holder's within `round(unload_range)`; whether it left.
    /// A refusal raises no alert here: the callers that tell of one do (004b77fa).
    pub(crate) fn try_unload_occupant(&mut self, host: u32, index: u32) -> bool {
        let (carrier, passenger) =
            (self.units[crate::map::index(host)], self.units[crate::map::index(index)]);
        assert!(passenger.ferry == (Ferry::Carried { transport: carrier.id }), "aboard");
        assert!(passenger.held && passenger.alive, "a living passenger aboard");
        let class = self.kind(carrier.owner, carrier.class);
        let Some(kind) = kind_of(class) else { return false };
        if kind == FORTRESS && !self.fortress_lets_out(carrier.owner, &passenger) {
            return false;
        }
        // `FUN_005eeeb8`: around the holder's own tile and footprint, unchecked for a holder
        // in unit set 99 (`FamilySetContains_0052bfa4` on `FUN_00492969(99)`), an area
        // touching the holder's allowed for a holder on water.
        let search = crate::free_spot::Search {
            center: self.holder_tile(&carrier),
            size: class.tile_size.clamp(1, 16).try_into().expect("small"),
            rings: unload_rings(class.unload_range),
            unchecked: self.rules.catalog.in_set(OPEN_UNLOAD_SET, carrier.class),
            own_tile: true,
            related: crate::collision::on_water(class.unit_class),
        };
        let Some(point) = self.free_spot(&passenger, search) else { return false };
        self.disembark(index, point, None);
        assert!(!self.units[crate::map::index(index)].held, "set down");
        assert!(search.rings <= crate::free_spot::RINGS_MAX, "a bounded search");
        true
    }

    /// The alert of a passenger the transport at `host`, of transport kind `kind`, keeps
    /// aboard (004b77fa): for the holder's owner at its tile, with its class's string (slot 58:
    /// `EEUCFortress` 0x7c39, the other transports 0x7c38).
    fn alert_kept_aboard(&mut self, host: u32, kind: usize) {
        let string = if kind == FORTRESS { KEPT_IN_FORTRESS } else { KEPT_ABOARD };
        assert!(self.units[crate::map::index(host)].alive, "a living holder");
        assert!(kind < KINDS.len(), "a transport kind");
        self.alert_at_holder(host, i32::from(string));
    }

    /// An alert with `string` for the owner of the holder at `host`, at its tile. Listed only:
    /// the app tells the person of a refusal it watched (`icon_bar::Unloading`).
    pub(crate) fn alert_at_holder(&mut self, host: u32, string: i32) {
        let carrier = self.units[crate::map::index(host)];
        assert!(carrier.alive, "a living holder");
        assert!(string == crate::player_events::NO_STRING || string > 0, "a string or none");
        let _ = self.raise_alert_event(carrier.owner, self.holder_tile(&carrier), string);
    }

    /// The tile holder `carrier` keeps (`RTSUnit+0x1c`, `+0x20`): a Fortress, as every building,
    /// its footprint's low corner; one that moves, the tile under it
    /// (`CommitTransformation_005f043b`).
    fn holder_tile(&self, carrier: &crate::units::Unit) -> (i32, i32) {
        let fortress = kind_of(self.class_of(carrier)) == Some(FORTRESS);
        let tile = if fortress { self.footprint(carrier).0 } else { tile_of(carrier.tile()) };
        assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
        assert!(fortress || tile == tile_of(carrier.tile()), "under it");
        tile
    }

    /// Whether a Fortress of `owner` lets `passenger` out (`EEUCFortress` slot 59, 00601e40):
    /// the owner's population as the last count left it (`+0xb10` alone, 00556e11 asked with no
    /// extras: not the units made this tick; a unit in a Fortress counts for none) with the
    /// passenger's added stays within its cap; a game without a cap always does.
    fn fortress_lets_out(&self, owner: u8, passenger: &crate::units::Unit) -> bool {
        let population = self.kind(passenger.owner, passenger.class).population;
        let used = i64::from(self.population_added(owner)) + i64::from(population);
        let lets = self.population_cap(owner).is_none_or(|cap| used <= i64::from(cap));
        assert!(passenger.alive, "a passenger lives");
        assert!(passenger.held, "a passenger aboard");
        lets
    }

    /// Ends what unit `unit` of `player` was doing with a transport, before a new order: a
    /// passenger stops boarding, a transport stops meeting or unloading. Carried units take no
    /// orders, so they stay aboard. The transport it was bound for goes on waiting for it unless
    /// the order empties its goals ([`World::still_awaited`]).
    pub(crate) fn drop_errand(&mut self, player: u8, unit: u32) {
        let Some(index) = self.owned(player, unit) else { return };
        // One aboard keeps its place there, whatever it is told (`World::reached`).
        self.still_awaited(index);
        let found = &mut self.units[crate::map::index(index)];
        assert!(!matches!(found.ferry, Ferry::Carried { .. }), "the carried take no orders");
        found.ferry = Ferry::None;
        assert_eq!(found.ferry, Ferry::None, "dropped");
        assert!(found.alive && !found.held, "an owned unit takes orders");
    }

    /// In a living unit's own turn in the tick, as the original's loading and unloading
    /// actions run in the unit's update: a passenger within reach boards, a transport carries
    /// its passengers along, stops meeting when nobody is left to come, and unloads within
    /// reach of its unload point.
    pub(crate) fn ferry_turn(&mut self, index: u32) {
        let unit = &self.units[crate::map::index(index)];
        assert!(unit.alive, "only the living ferry");
        assert!(!unit.held, "the carried are off the active list");
        // Most units neither carry nor ride: they leave before the unit is copied.
        if unit.ferry == Ferry::None && self.kind(unit.owner, unit.class).transport_capacity == 0 {
            return;
        }
        let unit = *unit;
        if self.kind(unit.owner, unit.class).transport_capacity > 0 {
            self.carry(index);
        }
        match unit.ferry {
            Ferry::None | Ferry::Carried { .. } => {}
            // One whose script has the passenger actions boards by them alone (`TryLoadUnit`
            // 00614a6e, from LoadIntoContainer): walking an auto waypoint with its load behind
            // it, or about another order, it passes within reach and walks on.
            Ferry::Boarding { .. } if self.has_passenger_actions(&unit) => {}
            Ferry::Boarding { transport } => self.update_boarding(index, transport),
            Ferry::Meeting => self.update_meeting(index),
            Ferry::Unloading { x, y } => self.update_unloading(index, (x, y)),
        }
    }

    /// Transport `host`'s passengers, off the map and off the active list, take its place.
    fn carry(&mut self, host: u32) {
        let carrier = self.units[crate::map::index(host)];
        assert!(self.kind(carrier.owner, carrier.class).transport_capacity > 0, "a transport");
        let id = carrier.id;
        let mut at = 0;
        // Every transport on the map does this every tick (`crate::rosters`).
        while let Some(index) = self.marked_from(crate::rosters::Mark::Carried, at) {
            at = index + 1;
            if self.units[crate::map::index(index)].ferry == (Ferry::Carried { transport: id }) {
                self.follow(index, id);
            }
        }
        assert!(self.units[crate::map::index(host)].alive, "the living carry");
    }

    /// A passenger bound for `transport` boards it once within reach; it gives up when the
    /// transport is gone, held, or another player's.
    fn update_boarding(&mut self, index: u32, transport: u32) {
        let unit = self.units[crate::map::index(index)];
        let host = self.index_of(transport).filter(|h| {
            let carrier = &self.units[crate::map::index(*h)];
            carrier.alive && !carrier.held && carrier.owner == unit.owner
        });
        let Some(host) = host else {
            self.units[crate::map::index(index)].ferry = Ferry::None;
            return;
        };
        let carrier = self.units[crate::map::index(host)];
        let (dx, dy) = (unit.x - carrier.x, unit.y - carrier.y);
        if dx * dx + dy * dy <= self.boarding_reach_squared(host, index) {
            self.board(index, host);
        }
        assert!(carrier.alive && carrier.owner == unit.owner, "a living own transport");
        assert!(unit.alive, "only the living board");
    }

    /// The squared reach within which passenger `index` boards transport `host`
    /// (`EEUGLoadTransport::ComputeLoadRange` 006148d4): the transport's boarding reach plus
    /// half the passenger's inner collision sphere, squared and rounded up to a whole number.
    pub(crate) fn boarding_reach_squared(&self, host: u32, index: u32) -> f32 {
        let (carrier, passenger) =
            (self.units[crate::map::index(host)], self.units[crate::map::index(index)]);
        let half = self.kind(passenger.owner, passenger.class).inner_collision_sphere * 0.5;
        // The sum stays on the stack (00614910); its square is stored, then rounded up.
        let reach = X87::load(self.kind(carrier.owner, carrier.class).load_range) + half;
        let exact = (reach * reach).store();
        #[allow(clippy::cast_precision_loss, reason = "a small whole number")]
        let squared = crate::scalar::ceiling(exact) as f32;
        assert!(squared >= exact, "rounded up");
        assert!(squared.is_finite() && squared >= 0.0, "a reach");
        squared
    }

    /// Passenger `index` reaches transport `host` (`EEUGLoadTransport::TryLoadUnit` 00614a6e,
    /// `LoadOccupant_005e8715`): with room for its population it goes aboard, off the map;
    /// without, it goes idle outside. Either way it enters Idle with its goals as they are
    /// (`SetAction(5000)`, class slot 29), whose entry takes the load goal off its queue and
    /// activates the next, so an order queued behind the load is taken up at once by a
    /// passenger turned away; a citizen or a fishing boat aboard with goals behind its load
    /// keeps them all ([`World::idle_keeps_goals`]).
    pub(crate) fn board(&mut self, index: u32, host: u32) {
        let (passenger, carrier) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(host)]);
        let population = self.kind(passenger.owner, passenger.class).population;
        let room = self.room(host);
        // Out of the container goal's set first (`RemoveFromContainerGoalSet_00613a4c`): the
        // port's set is the passengers bound for the transport and those it still awaits
        // (`crate::behavior::loads`), so both go. One still awaited after boarding stayed in the
        // set aboard, and the transport's load goal loaded it a second time, taking no room.
        //
        // `TryLoadUnit` asks the transport's head goal alone (`+0x1f0`, 00614aad): one that sails
        // for an auto waypoint, its load goal behind it, keeps the passenger in the set aboard,
        // and goes on waiting for it (NeoEE, fleet game 334, tick 6451).
        let bound = passenger.ferry == Ferry::Boarding { transport: carrier.id }
            || passenger.awaited_by.holds(carrier.id);
        let headed = matches!(carrier.goal.target, crate::behavior::Target::Load { .. });
        let kept = (bound && !headed && self.holds_load(carrier.id)).then_some(carrier.id);
        let leaving = &mut self.units[crate::map::index(index)];
        leaving.ferry = Ferry::None;
        // Only the set of the transport it boards: another that waits for it waits on.
        match kept {
            Some(id) => self.awaited_add(index, id),
            None => leaving.awaited_by.remove(carrier.id),
        }
        // `LoadOccupant` refuses one with less than 1 hit point too (005e8715), which a change of
        // owner may leave standing.
        if room < population || passenger.spent() {
            self.go_idle(index);
            return;
        }
        // Appended to the occupant list (`+0x6c`): after every passenger already aboard.
        let last = self.last_boarded(carrier.id);
        let aboard = &mut self.units[crate::map::index(index)];
        (aboard.boarded, aboard.ferry) = (last + 1, Ferry::Carried { transport: carrier.id });
        self.rosters.mark(crate::rosters::Mark::Carried, index);
        self.take_off_map(index, (carrier.x, carrier.y));
        // Loading anybody (`LoadOccupant` answering anything but 7, its no) sounds at the holder.
        self.note_noise(crate::noises::BOARDED, (carrier.x, carrier.y));
        assert!(room >= population, "room for the passenger");
        assert_eq!(self.room(host), room - population, "the passenger takes its room");
        assert!(self.units[crate::map::index(index)].held, "aboard is off the map");
    }

    /// `TakeUnitOffMap_005ef8a8` for passenger `index`, whose holder (`u+0x1d8`) is set
    /// already, or a citizen a garrison takes (`FUN_005e8830`): it stops, its sight goes, it leaves the active list at the next tick's start
    /// (the port keeps it where its holder stands, `at`, for the original's -10000); then, with
    /// a goal, Idle's entry runs with the goals as they are, and its speed is zeroed. A goal
    /// that entry activates plans no path, its unit off the map (`RequestUnitPath_004a1aff`,
    /// `World::plan_to`). The original leaves a cast of tech 0x77c (Teleport) to go on; no
    /// passenger boards with one at its head.
    pub(crate) fn take_off_map(&mut self, index: u32, at: (f32, f32)) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.held, "on the map until now");
        assert!(unit.alive, "the living are taken off");
        self.stop(index);
        self.lean_kept(index);
        self.mark_off_map(index);
        self.sight(index, false);
        self.request_leave(index);
        let aboard = &mut self.units[crate::map::index(index)];
        (aboard.held, aboard.kept_tile) = (true, None);
        (aboard.x, aboard.y) = at;
        self.leaves_selections(index);
        self.moved(index);
        if unit.action == 0 || unit.goal.is_some() {
            self.go_idle(index);
        }
        self.units[crate::map::index(index)].speed = 0.0;
    }

    /// A unit taken off the map forgets its last move (`MarkUnitOffMap_005331a9`, after
    /// `StopMoving`): its order code (`+0x330`) and its time blocked (`+0x248`). So a unit that
    /// stopped at or gave up its last waypoint comes back down with neither. Its collision tile
    /// (`+0x1a4`) the port finds from where it stands.
    ///
    /// The move off the map that follows (`MoveToVector_005f033a` to -10000, 005ef95d) is a change
    /// of tile, which keeps the time blocked, 0 by now, as the second stamp (`+0x24c`,
    /// `EEUnit::SetTile` 00616f9d): a push that takes it to another tile once it is down again
    /// adds nothing from before it boarded.
    pub(crate) fn mark_off_map(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        (unit.order_code, unit.blocked_ms, unit.blocked_before_ms) = (0, 0.0, 0.0);
        assert_eq!(unit.waypoints_left(), 0, "stopped first");
        assert!(unit.alive, "the living are taken off");
    }

    /// `SetAction(5000)` and the class's entry (slot 29): a scripted unit's goals are Idle's
    /// entry's to advance; an unscripted one, with no queue, drops its order.
    pub(crate) fn go_idle(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        if unit.action == 0 {
            self.idle(index);
        } else {
            self.enter(index, crate::behavior::action::IDLE);
        }
        assert!(self.units[crate::map::index(index)].alive, "the living go idle");
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the same unit");
    }

    /// A unit drops its goals, order and path, and a scripted one goes Idle (5000).
    pub(crate) fn idle(&mut self, index: u32) {
        if self.units[crate::map::index(index)].action != 0 {
            self.goals_leave(index);
            self.head_dropped(index);
            self.waypoints_emptied(index);
            self.units[crate::map::index(index)].goal = crate::behavior::Goal::default();
            self.goals_clear(index);
            self.enter(index, crate::behavior::action::IDLE);
        }
        self.stop(index);
        let unit = self.units[crate::map::index(index)];
        assert_eq!(unit.order, Order::Idle, "no order");
        assert!(unit.goal == crate::behavior::Goal::default(), "no goal");
    }

    /// A carried unit goes where its transport goes.
    fn follow(&mut self, index: u32, transport: u32) {
        let Some(host) = self.index_of(transport) else { return };
        let carrier = self.units[crate::map::index(host)];
        let unit = &mut self.units[crate::map::index(index)];
        assert!(unit.held, "a carried unit is off the map");
        assert!(carrier.alive, "the dead carry nobody");
        assert_ne!(index, host, "a unit does not ride in itself");
        (unit.x, unit.y) = (carrier.x, carrier.y);
        self.moved(index);
    }

    /// A transport meeting passengers stops once nobody is coming aboard any more (the script's
    /// NoMoreLoadableUnitsToPickUp).
    fn update_meeting(&mut self, index: u32) {
        let id = self.units[crate::map::index(index)].id;
        let coming =
            self.kept_units().any(|(_, u)| u.alive && u.ferry == Ferry::Boarding { transport: id });
        if !coming {
            self.idle(index);
            self.units[crate::map::index(index)].ferry = Ferry::None;
        }
        let unit = self.units[crate::map::index(index)];
        assert!(coming || unit.ferry == Ferry::None, "done meeting");
        assert!(unit.alive, "only the living meet");
    }

    /// A transport going to unload unloads within its unloading reach of the point
    /// (ContainerInRange, then UnloadTransport); it gives up when it has stopped short or has
    /// nobody aboard.
    fn update_unloading(&mut self, index: u32, (x, y): (u16, u16)) {
        let unit = self.units[crate::map::index(index)];
        let reach = self.kind(unit.owner, unit.class).unload_range;
        let loaded = self.aboard(unit.id).0 > 0;
        let walking = matches!(unit.order, Order::Move { .. }) || unit.goal.is_some();
        // Without the unit AI's scripts no goal keeps the two points: they are the order's again.
        let ends = self.unload_point(index, (i32::from(x), i32::from(y))).ends();
        if self.unload_in_range(index, (x, y), ends) {
            self.unload_at_point(index, (x, y));
            self.idle(index);
        } else if loaded && walking {
            return;
        }
        self.units[crate::map::index(index)].ferry = Ferry::None;
        assert!(reach >= 0.0, "a reach");
        assert!(reach.is_finite(), "a finite reach");
        assert_eq!(self.units[crate::map::index(index)].ferry, Ferry::None, "done");
    }

    /// The unload goal's ContainerInRange (12002, `EEUGUnloadTransport::EvaluateCondition`
    /// 00615fc4) for transport `index` unloading at tile `(x, y)`: the point within reach
    /// (`PointInUnloadRange_00615c87`: the transport's tile to the point, whole tiles squared in
    /// integers, against the goal's `unload_range²` stored as a float, `+0x3c`), somebody
    /// aboard (`FUN_0042e347`), and the class's reach test of the first occupant
    /// (`FUN_006092f3`) with the goal's two approach points and the transport itself, asked in
    /// that order.
    pub(crate) fn unload_in_range(
        &mut self,
        index: u32,
        (x, y): (u16, u16),
        ends: crate::unload_approach::UnloadEnds,
    ) -> bool {
        let unit = self.units[crate::map::index(index)];
        let reach = self.kind(unit.owner, unit.class).unload_range;
        let (tile_x, tile_y) = self.holder_tile(&unit);
        let (dx, dy) = (i64::from(tile_x) - i64::from(x), i64::from(tile_y) - i64::from(y));
        #[allow(clippy::cast_precision_loss, reason = "tile distances are small")]
        let squared = (dx * dx) as f64 + (dy * dy) as f64;
        let reach_squared = reach * reach;
        if squared > f64::from(reach_squared) || self.aboard(unit.id).0 == 0 {
            return false;
        }
        let [water, shore] = ends.points();
        let point = (i32::from(x), i32::from(y));
        let reaches = self.first_occupant(unit.id).is_some_and(|occupant| {
            self.unload_reach((index, false), occupant, (water, shore, point))
        });
        assert!(unit.alive, "a living transport asks");
        assert!(reach_squared >= 0.0, "a squared reach");
        reaches
    }

    /// The unload goal's work (`UnloadAtPoint_006160b2`): the passengers are set down around the
    /// point, and when the holder's occupant count changed it sounds `dbsounds` 0x184 at the
    /// holder (`FUN_0042e347` before and after). The view hears it (`crate::noises`).
    pub(crate) fn unload_at_point(&mut self, host: u32, at: (u16, u16)) {
        let carrier = self.units[crate::map::index(host)];
        let before = self.aboard(carrier.id).0;
        self.unload(host, at);
        let after = self.aboard(carrier.id).0;
        assert!(after <= before, "unloading only lowers the count");
        if after != before {
            self.note_noise(crate::noises::UNLOADED, (carrier.x, carrier.y));
        }
    }

    /// Transport `host` sets its passengers down, facing π, around tile `(x, y)` (`FUN_005eeae8`,
    /// `EEComplexUnit::UnloadOccupant_005eed30`), from the last boarded
    /// to the first, each at the point the free-spot search finds within the unloading reach
    /// (`crate::free_spot`, from ring 0, each tile's room measured
    /// from itself, unchecked for the siege towers, objects 103 and 308: `FUN_0060a2ed`); one
    /// with no room stays aboard. Those set down first are listed on their tiles, so the later
    /// ones make room for them.
    pub(crate) fn unload(&mut self, host: u32, (x, y): (u16, u16)) {
        let carrier = self.units[crate::map::index(host)];
        let holder = self.kind(carrier.owner, carrier.class);
        let kind = kind_of(holder);
        // A holder that is no transport lets out within its stats' range (`+0x9c`).
        let reach = if kind.is_some() { holder.unload_range } else { holder.range };
        let search = crate::free_spot::Search {
            center: (i32::from(x), i32::from(y)),
            size: 1,
            rings: unload_rings(reach),
            unchecked: SIEGE_TOWERS.contains(&carrier.class),
            own_tile: true,
            related: false,
        };
        let (occupants, count) = self.occupants(carrier.id);
        let (mut placed, mut kept) = (0u32, 0u32);
        for &(_, index) in occupants[..count].iter().rev() {
            let unit = self.units[crate::map::index(index)];
            // The class's slot 59, asked of each in turn: a Fortress lets out no more than its
            // owner's cap has room for.
            let lets = kind != Some(FORTRESS) || self.fortress_lets_out(carrier.owner, &unit);
            let Some(point) = lets.then(|| self.free_spot(&unit, search)).flatten() else {
                kept += 1;
                continue;
            };
            self.disembark(index, point, None);
            placed += 1;
        }
        // Occupants still aboard list an alert for the holder's owner at its tile, with its
        // class's string for a transport kind, else none (`FUN_005eeae8`'s end: slot 58,
        // `MinimapFlare_0055eda6` kind 2).
        if kept > 0 {
            match kind {
                Some(kind) => self.alert_kept_aboard(host, kind),
                None => self.alert_at_holder(host, crate::player_events::NO_STRING),
            }
        }
        assert_eq!(placed + kept, u32::try_from(count).expect("bounded"), "each passenger once");
        assert!(carrier.alive, "the living unload");
        assert!(search.rings <= crate::free_spot::RINGS_MAX, "a bounded search");
    }

    /// Carried unit `index` is unloaded from its transport onto `point`, as a trigger brings it
    /// back (`UnloadOccupantById_005ef068` on its holder, then `UnloadOccupant_005eed30`).
    /// `back` is what the trigger writes there besides the point.
    pub(crate) fn unload_occupant(&mut self, index: u32, point: (f32, f32), back: PutBack) {
        let unit = self.units[crate::map::index(index)];
        let Ferry::Carried { transport } = unit.ferry else {
            panic!("only a carried unit is unloaded");
        };
        assert!(unit.alive, "the living are unloaded");
        let before = self.aboard(transport).0;
        self.disembark(index, point, Some(back));
        assert_eq!(self.aboard(transport).0 + 1, before, "one fewer aboard");
    }

    /// The living passengers of holder `id` as its occupant list holds them (`+0x70`, in
    /// boarding order), each with its place and unit slot, and how many.
    pub(crate) fn occupants(&self, id: u32) -> ([(u32, u32); OCCUPANTS_MAX], usize) {
        let mut occupants = [(0u32, 0u32); OCCUPANTS_MAX];
        let mut count = 0usize;
        for (index, unit) in self.marked(crate::rosters::Mark::Carried) {
            let aboard = unit.alive && unit.ferry == (Ferry::Carried { transport: id });
            if aboard {
                let entry = (unit.boarded, index);
                crate::room::push("units aboard", &mut occupants, &mut count, entry);
            }
        }
        occupants[..count].sort_unstable_by_key(|(place, _)| *place);
        assert!(occupants[..count].windows(2).all(|w| w[0].0 < w[1].0), "one place a passenger");
        assert!(count <= crate::map::index(self.unit_count), "a passenger is a unit");
        (occupants, count)
    }

    /// Passenger `index` leaves its transport onto `point` (`UnloadOccupant_005eed30`): back on
    /// the map, seeing, its room given back, and Idle entered again, which takes the goal at its
    /// head off the queue and activates the next. The holder (`u+0x1d8`) is let go after that,
    /// so a person's citizen or fishing boat with goals queued behind its load still keeps them
    /// all and stands idle with the load at its head **[sure: the original's own]**; a computer
    /// player's is let go first, and goes on to the next. A computer player's flier is not sent
    /// Idle at all. One set down by the free-spot search (no `back`) is tilted afresh with the
    /// ground and takes that search's facing, π (`FUN_0062e201` unsorted, written
    /// whole by `CommitTransformation_005f043b`) and its height, the ground's at the point
    /// (`PointWithTerrainHeight_004c0201`, 0062e54b), whatever the unit is: a mech that flies
    /// climbs from there to its cruise altitude. A trigger's takes what the trigger writes, `back`
    /// (005b32cb), before it goes Idle.
    fn disembark(&mut self, index: u32, point: (f32, f32), back: Option<PutBack>) {
        let unit = self.units[crate::map::index(index)];
        assert!(unit.held, "only the carried disembark");
        let unit_class = self.class_of(&unit).unit_class;
        let human = self.is_human(unit.owner);
        let worker = unit_class == crate::units::CITIZEN_CLASS
            || unit_class == crate::units::FISHING_BOAT_CLASS;
        self.forget_heading(index);
        let landed = &mut self.units[crate::map::index(index)];
        (landed.held, landed.held_tilt) = (false, None);
        (landed.x, landed.y) = point;
        if back.is_none() {
            landed.yaw = crate::exit_spot::PLAIN_YAW;
        }
        self.moved(index);
        if let Some(back) = back {
            self.put_back(index, back);
        } else {
            let ground = self.ground_or_level(point.0, point.1).store();
            self.units[crate::map::index(index)].z = ground;
        }
        // Back on the map, it joins the active list at the back, at the next tick's start.
        self.request_join(index);
        self.sight(index, true);
        if !human && worker {
            self.units[crate::map::index(index)].ferry = Ferry::None;
        }
        // `class+0x5d4` bit 0: the classes that fly.
        if human || !crate::animation::AIR_CLASSES.contains(&unit_class) {
            self.go_idle(index);
        }
        let landed = &mut self.units[crate::map::index(index)];
        (landed.ferry, landed.boarded) = (Ferry::None, 0);
        let landed = self.units[crate::map::index(index)];
        assert!(!landed.held && (landed.x, landed.y) == point, "at the point");
    }

    /// Transport `index` is dying: its passengers die with it, the last to board first, leaving
    /// no bodies (`EEComplexUnit::KillOccupants_005eb000` takes the back of the list, `+0x74`
    /// less four, `FUN_0055ce7d`, until it is empty). Each is killed with no flags, so it explodes if its class
    /// does, at the transport's point, and then counts as lost to its owner, which that kill
    /// does not record itself. Nobody is credited with the kill.
    pub(crate) fn sink(&mut self, index: u32) {
        let carrier = self.units[crate::map::index(index)];
        let id = carrier.id;
        assert!(!carrier.alive, "a dead transport");
        let (occupants, count) = self.occupants(id);
        for &(_, at) in occupants[..count].iter().rev() {
            if !self.units[crate::map::index(at)].alive {
                continue;
            }
            self.units[crate::map::index(at)].hit_points = 0;
            // A passenger carries nobody (`can_carry`), so its death stops here.
            self.kill_alone_as(at, crate::units::Killed::Gone);
            self.count_loss(at);
        }
        let class = self.class_of(&self.units[crate::map::index(index)]);
        assert!(class.transport_capacity > 0, "only a transport sinks");
        assert_eq!(self.aboard(id).0, 0, "nobody left aboard");
    }
}

/// The rings an unload searches: its reach rounded as the FPU rounds (`fistp`), within the
/// search's bound.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded")]
fn unload_rings(reach: f32) -> u32 {
    let rounded = crate::scalar::round_ties_even(reach);
    let rings = (rounded.max(0) as u32).min(crate::free_spot::RINGS_MAX);
    assert!(rings <= crate::free_spot::RINGS_MAX, "a bounded search");
    assert!(rounded >= 0 || rings == 0, "no ring for no reach");
    rings
}

/// A tile as the search's signed coordinates.
fn tile_of((x, y): (u32, u32)) -> (i32, i32) {
    let tile = (i32::try_from(x).expect("a map tile"), i32::try_from(y).expect("a map tile"));
    assert!(tile.0 >= 0 && tile.1 >= 0);
    tile
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::Ferry;
    use crate::command::{Action, Command};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec;

    /// The fixture with a land transport (class 5, unit class 16) carrying two population,
    /// boarding within 1.5 tiles and unloading within 2, that fighters (class 1, population 1)
    /// fit in.
    pub(crate) fn with_transport() -> Fixture {
        let mut fixture = Fixture::new();
        let mut transport = fixture.classes[1];
        transport.unit_class = super::KINDS[0];
        transport.transport_capacity = 2;
        transport.load_range = 1.5;
        transport.unload_range = 2.0;
        transport.attack = 0.0;
        transport.combat_type = None;
        transport.hit_points = 100;
        fixture.classes.push(transport);
        fixture.classes[1].fits[0] = true;
        fixture.classes[1].population = 1;
        // Room for a unit is measured by its radius (`FUN_0062bfca`): none has no room; a
        // path obstacle makes room for itself.
        fixture.classes[1].inner_collision_sphere = 0.5;
        fixture.classes[1].path_obstacle = true;
        fixture
    }

    /// Submits player 1's `action`; a load's passenger is selected, as its sender has it.
    fn order(world: &mut World<'_>, sequence: u32, action: Action) {
        let tick = world.tick();
        if let Action::Load { unit, .. } = action {
            world.order_select(1, unit, true);
        }
        world.submit(Command { tick, player: 1, sequence, action }).unwrap();
    }

    /// A transport and three fighters; each fighter is ordered aboard, and the world runs.
    pub(crate) fn loaded(world: &mut World<'_>) -> (u32, [u32; 3]) {
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let riders: [u32; 3] =
            core::array::from_fn(|i| world.spawn(1, 1, 3.5 + i as f32, 4.5, None).unwrap());
        for (sequence, unit) in (0u32..).zip(riders) {
            order(world, sequence, Action::Load { unit, transport });
        }
        for _ in 0..300 {
            world.step();
        }
        (transport, riders)
    }

    /// A passenger the transport still awaits (its set's second half, `Unit::awaited_by`)
    /// leaves the set as it boards, as `TryLoadUnit` takes it out of the goal's set before
    /// `LoadOccupant`: aboard, it is no longer awaited, so the load goal cannot board it again,
    /// and the room it took stays taken. Refused, it leaves the set too.
    #[test]
    fn a_passenger_leaves_the_set_as_it_boards() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let host = world.index_of(transport).unwrap();
        let riders: [u32; 3] =
            core::array::from_fn(|i| world.spawn(1, 1, 5.5 + i as f32, 5.5, None).unwrap());
        for rider in riders {
            let index = world.index_of(rider).unwrap();
            world.unit_mut(index).awaited_by = Some(transport).into();
            world.board(index, host);
            assert_eq!(world.unit(rider).unwrap().awaited_by, None.into(), "out of the set");
        }
        assert_eq!(world.aboard(transport), (2, 2), "two aboard, the third refused");
        assert_eq!(world.room(host), 0, "full");
        let refused = riders.iter().filter(|r| !world.unit(**r).unwrap().held).count();
        assert_eq!(refused, 1, "one outside");
    }

    /// A transport sailing for an auto waypoint, its load goal second in its queue, keeps a
    /// passenger that boards in the set of that goal (00614aad asks the head, `+0x1f0`; the
    /// clone's slot 19 leaves a passenger aboard alone, 006139a3), so it goes on waiting; one
    /// whose load goal is its head is done with it.
    #[test]
    fn a_passenger_aboard_a_transport_under_way_is_still_awaited() {
        use crate::behavior::{Goal, Target};
        for under_way in [false, true] {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let host = world.index_of(transport).unwrap();
            let rider = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(rider).unwrap();
            let load = Target::Load { x: 8, y: 8, passenger: (7, 8), reach: 11 };
            world.unit_mut(host).goal = Goal { target: load, player: true, attempts: 0 };
            if under_way {
                crate::routes::put_behind_waypoint(world.unit_mut(host), (8, 7));
            }
            let clone = Target::Board {
                container: transport,
                x: 7,
                y: 8,
                garrison: false,
                own: crate::behavior::OwnSet::LISTED,
            };
            let unit = world.unit_mut(index);
            unit.goal = Goal { target: clone, player: true, attempts: 0 };
            (unit.ferry, unit.action) =
                (Ferry::Boarding { transport }, crate::behavior::action::PREPARE_TO_MOVE);
            world.board(index, host);
            let aboard = *world.unit(rider).unwrap();
            assert!(aboard.held && aboard.ferry == Ferry::Carried { transport }, "aboard");
            assert_eq!(aboard.awaited_by, under_way.then_some(transport).into(), "{under_way}");
        }
    }

    /// A passenger whose goals are emptied leaves its transport's set by its load goal's slot
    /// 19 (005e9664 calls every goal's, 00613992), whether the load is at the head or behind the
    /// auto waypoint it walks. The port kept one behind a waypoint in the set, and the transport
    /// waited for it for good (NeoEE, fleet game 91027, tick 8835).
    #[test]
    fn a_passenger_on_a_waypoint_leaves_the_set_as_its_goals_go() {
        use crate::behavior::{Goal, Target};
        for behind in [false, true] {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
            let host = world.index_of(transport).unwrap();
            let rider = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(rider).unwrap();
            let load = Target::Load { x: 8, y: 8, passenger: (7, 8), reach: 11 };
            world.unit_mut(host).goal = Goal { target: load, player: true, attempts: 0 };
            let clone = Target::Board {
                container: transport,
                x: 7,
                y: 8,
                garrison: false,
                own: crate::behavior::OwnSet::LISTED,
            };
            let unit = world.unit_mut(index);
            unit.goal = Goal { target: clone, player: true, attempts: 0 };
            if behind {
                crate::routes::put_behind_waypoint(unit, (4, 4));
                assert!(unit.goal.target != clone, "the waypoint is the head");
            }
            unit.awaited_by = Some(transport).into();
            assert!(world.holds_load(transport), "the transport's load");
            world.garrison_goals_leave(index);
            assert_eq!(world.unit(rider).unwrap().awaited_by, None.into(), "behind {behind}");
        }
    }

    /// A passenger boards under another goal pushed over its load (an attack, say), with the
    /// load's clone queued behind (a campaign script loading robes into Pegasus transports):
    /// boarding takes it off the map, whose Idle advances the queue and brings the clone up.
    /// The original's clone becomes the head and waits there, unrouted, and once the passenger
    /// is let out it is no longer in the container's set (it left it boarding, 00613a4c), so
    /// the load does not take it again. The port passes the goal over at once **[port]**: the
    /// passenger stays aboard in the room it took, not bound for the transport again.
    #[test]
    fn a_load_that_comes_up_aboard_keeps_the_passenger_aboard() {
        use crate::behavior::{Goal, Target};
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let host = world.index_of(transport).unwrap();
        let rider = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(rider).unwrap();
        world.unit_mut(index).awaited_by = Some(transport).into();
        world.board(index, host);
        assert_eq!(world.room(host), 1, "its room taken");
        let load = Target::Board {
            container: transport,
            x: 6,
            y: 6,
            garrison: false,
            own: crate::behavior::OwnSet::LISTED,
        };
        world.unit_mut(index).goal = Goal { target: load, player: true, attempts: 0 };
        let started = world.activate_boarding(index);
        let aboard = *world.unit(rider).unwrap();
        assert_eq!(started, None, "passed over");
        assert!(aboard.held, "aboard");
        assert_eq!(aboard.ferry, Ferry::Carried { transport }, "carried, not bound again");
        assert_eq!(aboard.awaited_by, None.into(), "out of the set");
        assert_eq!(world.aboard(transport), (1, 1), "aboard");
        assert_eq!(world.room(host), 1, "its room still taken");
    }

    /// Three fighters ordered into a transport with room for two: the transport comes to meet
    /// them, two board and are held off the map, and the third is refused and stays outside,
    /// alive and idle.
    #[test]
    fn passengers_board_up_to_the_room() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (transport, riders) = loaded(&mut world);
        assert_eq!(world.aboard(transport), (2, 2), "two aboard, taking two population");
        let index = world.index_of(transport).unwrap();
        assert_eq!(world.room(index), 0, "full");
        let carried = riders.iter().filter(|r| world.unit(**r).unwrap().held).count();
        assert_eq!(carried, 2, "two held");
        let outside: vec::Vec<_> =
            riders.iter().map(|r| *world.unit(*r).unwrap()).filter(|u| !u.held).collect();
        assert_eq!(outside.len(), 1, "one refused");
        assert!(outside[0].alive && outside[0].ferry == Ferry::None, "outside and idle");
        let moved = world.unit(transport).unwrap();
        assert!((moved.x, moved.y) != (6.5, 6.5), "the transport came to meet them");
        assert_eq!(moved.ferry, Ferry::None, "done meeting");
        // Each one taken sounded `dbsounds` 0x183 at the holder (`TryLoadUnit` 00614a6e).
        let loads: vec::Vec<_> =
            world.noises().since(0).filter(|n| n.record == crate::noises::BOARDED).collect();
        assert_eq!(loads.len(), 2, "the refused one silent");
        assert!((loads[1].at().0 - moved.x).abs() < 2.0, "at the transport");
    }

    /// A ship (class 5, unit class 18) on a sea west of the land, and two soldiers inland
    /// ordered aboard in the same tick: the first order sends the ship to the shore water of
    /// the soldier's land nearest the ship and the soldier to the land beside it
    /// (`crate::ship_rendezvous`); the second soldier, ordered
    /// while the ship is still sailing, goes to the same point's land side, not to where the
    /// ship stood, and both board. Two runs agree.
    #[test]
    fn passengers_meet_a_ship_at_its_one_rendezvous() {
        let mut runs = vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = Fixture::sized(24);
            let mut ship = fixture.classes[1];
            ship.unit_class = super::KINDS[super::NAVAL];
            (ship.transport_capacity, ship.load_range, ship.unload_range) = (4, 3.0, 4.0);
            (ship.attack, ship.combat_type, ship.hit_points) = (0.0, None, 100);
            ship.passes = [false; crate::map::TILE_CLASS_COUNT];
            ship.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = true;
            fixture.classes.push(ship);
            fixture.classes[1].fits[super::NAVAL] = true;
            fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
            fixture.classes[1].population = 1;
            let mut world = fixture.world(3);
            let side = world.map().side();
            for x in 0..20 {
                for y in 0..side {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            let ship = world.spawn(1, 5, 12.5, 24.5, None).unwrap();
            let first = world.spawn(1, 1, 24.5, 24.5, None).unwrap();
            let second = world.spawn(1, 1, 26.5, 28.5, None).unwrap();
            order(&mut world, 0, Action::Load { unit: first, transport: ship });
            order(&mut world, 1, Action::Load { unit: second, transport: ship });
            world.step();
            let goal = |id: u32, world: &World<'_>| match world.unit(id).unwrap().order {
                crate::units::Order::Move { goal } => Some(goal),
                _ => None,
            };
            let bound = goal(ship, &world).expect("the ship sails to the rendezvous");
            assert_eq!(world.unit(ship).unwrap().ferry, Ferry::Meeting, "meeting");
            for rider in [first, second] {
                let side = goal(rider, &world).expect("walking to it");
                assert!(side.0.abs_diff(bound.0) <= 1 && side.1.abs_diff(bound.1) <= 1, "beside");
                assert!(side.0 >= 20, "on land");
            }
            for _ in 0..600 {
                world.step();
            }
            assert_eq!(world.aboard(ship), (2, 2), "both aboard");
            assert_eq!(world.unit(ship).unwrap().ferry, Ferry::None, "done meeting");
            runs.push(world.checksum());
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }

    /// Carried units take no orders, follow their transport, and die with it, leaving no
    /// bodies.
    #[test]
    fn passengers_ride_and_sink_with_the_transport() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (transport, riders) = loaded(&mut world);
        let aboard: vec::Vec<u32> =
            riders.iter().copied().filter(|r| world.unit(*r).unwrap().held).collect();
        order(&mut world, 10, Action::Move { unit: transport, goal: (8, 4) });
        order(&mut world, 11, Action::Move { unit: aboard[0], goal: (2, 2) });
        for _ in 0..200 {
            world.step();
        }
        let carrier = *world.unit(transport).unwrap();
        assert_eq!(carrier.tile(), (8, 4), "the transport moved");
        for rider in &aboard {
            let unit = world.unit(*rider).unwrap();
            assert_eq!((unit.x, unit.y), (carrier.x, carrier.y), "riding along");
            assert!(unit.held && unit.alive, "still aboard");
        }
        let index = world.index_of(transport).unwrap();
        let lost = |world: &World<'_>| {
            world.player(1).unwrap().statistics.last(crate::statistics::UNITS_LOST)
        };
        let before = lost(&world);
        world.remove(index);
        for rider in &aboard {
            let unit = world.unit(*rider).unwrap();
            assert!(!unit.alive && unit.corpse == 0, "gone with it, no body");
        }
        // `KillOccupants_005eb000` counts each passenger lost to its owner, and the animated
        // kill the transport itself.
        assert_eq!(lost(&world), before + 3, "the transport and its two passengers lost");
    }

    /// A passenger keeps the height it stood at while it is aboard, wherever its transport
    /// goes (`TakeUnitOffMap_005ef8a8` hands its `+0x15c` back), and takes the ground's again
    /// as it is set down. NeoEE's sea game 858 parted at tick 18,869 on it: an archer's arrow
    /// reached a horseman just boarded, and the port, which had given it the sea bed's height
    /// under the ship, added the high ground's half to the blow.
    #[test]
    fn a_passenger_keeps_its_height_aboard() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let (host, index) = (world.index_of(transport).unwrap(), world.index_of(rider).unwrap());
        world.unit_mut(index).z = 2.5;
        world.board(index, host);
        assert!(world.unit(rider).unwrap().held, "aboard");
        assert_eq!(world.unit(rider).unwrap().z, 2.5, "as it stood");
        order(&mut world, 10, Action::Move { unit: transport, goal: (8, 4) });
        for _ in 0..200 {
            world.step();
        }
        assert_eq!(world.unit(transport).unwrap().tile(), (8, 4), "the transport moved");
        assert_eq!(world.unit(rider).unwrap().z, 2.5, "all the way");
        world.disembark(index, (8.5, 5.5), None);
        assert_eq!(world.unit(rider).unwrap().z, 0.0, "on the flat ground again");
    }

    /// Passengers of an exploding class (the fighters given a bomb, class 6) that sink with
    /// their transport each leave their explosion object at the transport's point, at 0.3
    /// above a flat map's zero (`FUN_006238f3` reads the container's transformation). Two runs
    /// agree.
    #[test]
    fn sinking_passengers_explode_at_their_transport() {
        let run = || {
            let mut fixture = with_transport();
            let bomb =
                crate::classes::Class { unit_class: 11, area_effect: 2.0, ..fixture.classes[1] };
            fixture.classes.push(bomb);
            fixture.classes[1].explosion = 6;
            let mut world = fixture.world(3);
            let (transport, _) = loaded(&mut world);
            assert_eq!(world.aboard(transport), (2, 2), "two aboard");
            let carrier = *world.unit(transport).unwrap();
            let index = world.index_of(transport).unwrap();
            let before = world.shot_count;
            world.remove(index);
            assert_eq!(world.shot_count, before + 2, "a bomb for each passenger");
            for shot in &world.shots[before..world.shot_count] {
                assert_eq!((shot.source.x, shot.source.y), (carrier.x, carrier.y), "there");
                assert_eq!(shot.source.z, 0.3, "raised above the ground's zero");
            }
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// A unit taken off the map, and one killed, forget the stop at the last waypoint and the
    /// time blocked (`MarkUnitOffMap_005331a9`), so one set down again starts afresh.
    /// The one lifted forgets the second stamp too (NeoEE's saves of sea game 1203: the
    /// Short Sword 0x070000d9 lands and is pushed over a tile's edge at tick 17,994, blocked for
    /// that tick alone; the port added 225 ms from before the voyage).
    #[test]
    fn a_unit_off_the_map_forgets_its_last_move() {
        let mut fixture = Fixture::sized(12);
        let mut world = fixture.world(3);
        let ids = [(); 2].map(|()| world.spawn(1, 1, 5.5, 6.5, None).unwrap());
        let [lifted, killed] = ids.map(|id| world.index_of(id).unwrap());
        for index in [lifted, killed] {
            let unit = world.unit_mut(index);
            (unit.order_code, unit.blocked_ms) = (crate::units::ORDER_STOPPED, 450.0);
            unit.blocked_before_ms = 150.0;
        }
        world.lift(lifted);
        let stamp = world.units()[crate::map::index(lifted)].blocked_before_ms;
        assert_eq!(stamp, 0.0, "none from before it was lifted");
        world.set_down_at(lifted, (7.5, 6.5));
        world.remove(killed);
        for id in ids {
            let unit = &world.units()[crate::map::index(world.index_of(id).unwrap())];
            assert_eq!((unit.order_code, unit.blocked_ms), (0, 0.0), "forgotten");
        }
    }

    /// A passenger that dies aboard leaves its transport and gives its room back
    /// (`EEComplexUnit::DropOccupant_005ee9e3`, from `Kill` when `+0x1d8` is set): the transport
    /// with two aboard has room for one more, and a fresh fighter may board. Two runs agree.
    #[test]
    fn a_passenger_dying_aboard_gives_its_room_back() {
        let run = || {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let (transport, riders) = loaded(&mut world);
            let host = world.index_of(transport).unwrap();
            assert_eq!(world.room(host), 0, "full");
            let rider = riders.into_iter().find(|r| world.unit(*r).unwrap().held).unwrap();
            let at = world.index_of(rider).unwrap();
            world.remove(at);
            assert_eq!(world.aboard(transport), (1, 1), "one left aboard");
            assert_eq!(world.room(host), 1, "its room given back");
            let fresh = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            order(&mut world, 20, Action::Load { unit: fresh, transport });
            for _ in 0..200 {
                world.step();
            }
            assert!(world.unit(fresh).unwrap().held, "a fresh fighter boards");
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// Unloading: the transport goes to the point and sets each passenger down at its own point
    /// with room within its unloading reach; it is empty and idle after.
    #[test]
    fn passengers_are_set_down_around_the_point() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (transport, riders) = loaded(&mut world);
        let aboard: vec::Vec<u32> =
            riders.iter().copied().filter(|r| world.unit(*r).unwrap().held).collect();
        assert_eq!(aboard.len(), 2, "two to set down");
        order(&mut world, 10, Action::Unload { transport, x: 8, y: 7 });
        for _ in 0..300 {
            world.step();
        }
        assert_eq!(world.aboard(transport), (0, 0), "empty");
        assert_eq!(world.unit(transport).unwrap().ferry, Ferry::None, "done unloading");
        // The unload sounded `dbsounds` 0x184 at the holder (`UnloadAtPoint_006160b2`), once.
        let sounded =
            world.noises().since(0).filter(|n| n.record == crate::noises::UNLOADED).count();
        assert_eq!(sounded, 1, "the unload sounded once");
        let points: vec::Vec<(f32, f32)> =
            aboard.iter().map(|r| world.unit(*r).unwrap()).map(|u| (u.x, u.y)).collect();
        let tiles: vec::Vec<(u32, u32)> =
            aboard.iter().map(|r| world.unit(*r).unwrap().tile()).collect();
        for rider in &riders {
            let unit = world.unit(*rider).unwrap();
            assert!(unit.alive && !unit.held && unit.ferry == Ferry::None, "back on the map");
        }
        for (at, tile) in tiles.iter().enumerate() {
            assert!(tile.0.abs_diff(8) <= 2 && tile.1.abs_diff(7) <= 2, "within reach");
            assert!(!points[..at].contains(&points[at]), "a point each");
        }
    }

    /// A mech that flies (an Ares, unit class 7) set down from its transport stands on the
    /// ground there, 0.5 high, as the free-spot search's point is (0062e54b), and climbs from
    /// it to its cruise altitude, a flight height above; the port left it at the height it
    /// boarded at (landing of epoch 13, tick 10,969).
    #[test]
    fn a_flying_mech_is_set_down_on_the_ground() {
        let mut fixture = with_transport();
        let mut mech = fixture.classes[1];
        mech.unit_class = 7;
        mech.flight = crate::flight::Build { height: 1.0, ..Default::default() };
        fixture.classes.push(mech);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        let side = world.map().side();
        for vertex in 0..(side + 1) * (side + 1) {
            assert!(world.map_mut().restore_height(vertex, 0.5));
        }
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let rider = world.spawn(1, class, 5.5, 5.5, None).unwrap();
        assert_eq!(world.unit(rider).unwrap().z, 1.5, "it flies as it boards");
        let index = |world: &World<'_>, id| world.index_of(id).unwrap();
        let (host, mech) = (index(&world, transport), index(&world, rider));
        world.board(mech, host);
        assert!(world.unit(rider).unwrap().held, "aboard");
        world.unload(host, (8, 7));
        let landed = *world.unit(rider).unwrap();
        assert!(!landed.held && landed.ferry == Ferry::None, "ashore");
        assert_eq!(landed.z, 0.5, "on the ground");
        assert_eq!(landed.attitude.altitude, 1.5, "its cruise altitude is kept");
    }

    /// Passengers that may stand on no terrain find no room around the point, so both stay
    /// aboard: `UnloadOccupants` (005eeae8, run here directly, since the unload goal's reach
    /// test, `FUN_006092f3`, would find no path for such a passenger and never unload) lists an
    /// alert for the owner at the transport's tile with the transport kinds' string (slot 58,
    /// 0x7c38), once for the unload.
    #[test]
    fn a_passenger_left_aboard_lists_an_alert() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (transport, _) = loaded(&mut world);
        assert_eq!(world.aboard(transport).0, 2, "two aboard");
        world.stats_mut(1, 1).passes = [false; crate::map::TILE_CLASS_COUNT];
        let host = world.index_of(transport).unwrap();
        world.unload(host, (8, 7));
        assert_eq!(world.aboard(transport).0, 2, "both kept aboard");
        let alerts: vec::Vec<_> = world
            .events(1)
            .all()
            .iter()
            .filter(|e| e.kind == crate::player_events::ALERT)
            .map(|e| (e.at, e.string))
            .collect();
        let (x, y) = world.unit(transport).unwrap().tile();
        let at = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
        assert_eq!(alerts, [(at, i32::from(super::KEPT_ABOARD))], "one alert at the transport");
    }

    /// A Fortress of three tiles a side keeps its footprint's low corner (`+0x1c`, `+0x20`), and
    /// its unload point and its search for free ground start there, not at its middle
    /// (00601dd6, `FUN_005eeeb8`): its goal's point is (5, 5) for one centred at (6.5, 6.5), in
    /// reach at no distance.
    #[test]
    fn a_fortress_keeps_its_low_corner() {
        let mut fixture = with_transport();
        fixture.classes[5].unit_class = super::KINDS[super::FORTRESS];
        fixture.classes[5].maximum_velocity = 0.0;
        fixture.classes[5].tile_size = 3;
        fixture.classes[1].fits[super::FORTRESS] = true;
        let mut world = fixture.world(3);
        let fortress = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let host = world.index_of(fortress).unwrap();
        assert_eq!(world.units()[host as usize].tile(), (6, 6), "its middle");
        let carrier = world.units()[host as usize];
        assert_eq!(world.holder_tile(&carrier), (5, 5), "its corner");
        assert_eq!(world.approach_from(host, (7, 7), (0, 0)).point, (5, 5), "its unload point");
    }

    /// One passenger let out (`EEMImmediateCargoUnload`, 0x95): it is set down on a free tile
    /// within the unloading reach of where the transport stands, idle and seen, while the other
    /// stays aboard and the transport does not move. Saved with the command still pending, the
    /// game loads and runs on in step. A passenger the holder does not carry, or a holder that
    /// is no transport, changes nothing.
    /// A Fortress (unit class 29, immobile) holding two fighters, told to unload at a tile
    /// within its reach: its class's slot 57 (00601dd6) makes its own tile the goal's point, so
    /// the passengers come out around the Fortress, not around the clicked tile.
    #[test]
    fn a_fortress_unloads_around_itself() {
        let mut fixture = with_transport();
        fixture.classes[5].unit_class = super::KINDS[super::FORTRESS];
        fixture.classes[5].maximum_velocity = 0.0;
        fixture.classes[1].fits[super::FORTRESS] = true;
        let mut world = fixture.world(3);
        let fortress = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let riders: [u32; 2] =
            core::array::from_fn(|i| world.spawn(1, 1, 5.5 + i as f32, 4.5, None).unwrap());
        for (sequence, unit) in (0u32..).zip(riders) {
            order(&mut world, sequence, Action::Load { unit, transport: fortress });
        }
        for _ in 0..300 {
            world.step();
        }
        assert_eq!(world.aboard(fortress).0, 2, "both inside");
        order(&mut world, 10, Action::Unload { transport: fortress, x: 7, y: 7 });
        world.step();
        assert_eq!(world.aboard(fortress), (0, 0), "let out at once: its own tile is in reach");
        for rider in riders {
            let tile = world.unit(rider).unwrap().tile();
            assert!(tile.0.abs_diff(6) <= 2 && tile.1.abs_diff(6) <= 2, "around the Fortress");
        }
    }

    /// The room a Fortress asks its player's population for before it lets a unit out counts
    /// the units already added (`+0xb10`, 00601e40), not those made this tick.
    #[test]
    fn a_fortress_counts_no_unit_made_this_tick() {
        let mut fixture = with_transport();
        fixture.classes[5].unit_class = super::KINDS[super::FORTRESS];
        (fixture.classes[5].maximum_velocity, fixture.classes[5].population) = (0.0, 0);
        fixture.classes[1].fits[super::FORTRESS] = true;
        fixture.classes[1].population = 1;
        let mut world = fixture.world(3);
        world.set_population_limit(1);
        let fortress = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let rider = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
        order(&mut world, 0, Action::Load { unit: rider, transport: fortress });
        for _ in 0..300 {
            world.step();
        }
        assert_eq!(world.aboard(fortress).0, 1, "inside");
        let inside = *world.unit(rider).unwrap();
        world.added.ticking = true;
        world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        assert_eq!((world.population_used(1), world.population_added(1)), (1, 0), "it waits");
        assert!(world.fortress_lets_out(1, &inside), "unseen");
        world.add_pending_units();
        world.added.ticking = false;
        assert!(!world.fortress_lets_out(1, &inside), "added, it takes the only place");
    }

    #[test]
    fn one_passenger_is_let_out_where_the_transport_stands() {
        let (mut first, mut second) = (with_transport(), with_transport());
        let mut played = first.world(3);
        let (transport, riders) = loaded(&mut played);
        let aboard: vec::Vec<u32> =
            riders.iter().copied().filter(|r| played.unit(*r).unwrap().held).collect();
        let outside = riders.into_iter().find(|r| !played.unit(*r).unwrap().held).unwrap();
        let before = played.checksum();
        for action in [
            Action::UnloadPassenger { transport, unit: outside },
            Action::UnloadPassenger { transport: outside, unit: aboard[0] },
            Action::UnloadPassenger { transport, unit: 0x0100_0999 },
        ] {
            order(&mut played, 30, action);
            played.step();
            assert_eq!(played.aboard(transport).0, 2, "{action:?}");
        }
        assert_ne!(played.checksum(), before, "time passed");
        let stood = *played.unit(transport).unwrap();
        let tick = played.tick() + 2;
        let action = Action::UnloadPassenger { transport, unit: aboard[1] };
        played.submit(Command { tick, player: 1, sequence: 40, action }).unwrap();
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for _ in 0..20 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
        let out = *played.unit(aboard[1]).unwrap();
        assert!(out.alive && !out.held && out.ferry == Ferry::None, "set down");
        let (x, y) = out.tile();
        let (tx, ty) = stood.tile();
        assert!(x.abs_diff(tx) <= 2 && y.abs_diff(ty) <= 2, "within reach of the transport");
        assert!(played.unit(aboard[0]).unwrap().held, "the other stays aboard");
        assert_eq!(played.aboard(transport), (1, 1), "one left");
        assert_eq!(played.unit(transport).unwrap().tile(), stood.tile(), "it did not move");
    }

    /// A game saved with passengers aboard and one still walking runs on, after loading, in
    /// step with the original.
    #[test]
    fn transports_survive_a_save() {
        let (mut first, mut second) = (with_transport(), with_transport());
        let mut played = first.world(7);
        let transport = played.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let near = played.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let far = played.spawn(1, 1, 2.5, 4.5, None).unwrap();
        order(&mut played, 0, Action::Load { unit: near, transport });
        order(&mut played, 1, Action::Load { unit: far, transport });
        for _ in 0..6 {
            played.step();
        }
        assert!(played.unit(near).unwrap().held, "one aboard");
        assert!(matches!(played.unit(far).unwrap().ferry, Ferry::Boarding { .. }), "one coming");
        let mut bytes = vec![0u8; 1 << 20];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &played);
        order(&mut played, 2, Action::Unload { transport, x: 5, y: 3 });
        order(&mut loaded, 2, Action::Unload { transport, x: 5, y: 3 });
        for _ in 0..300 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
        // Two whole tiles short (`PointInUnloadRange_00615c87`, 4 <= 4) is not enough: the
        // reach test (`FUN_006092f3`) asks the first passenger's path from the transport's tile,
        // 2 tiles, squared below the reach squared, 4 < 4 failing; one tile short it unloads.
        assert!(!played.unit(near).unwrap().held, "unloaded");
        assert_eq!(played.unit(transport).unwrap().tile(), (5, 4), "one whole tile short");
    }

    /// Orders that cannot be carried out change nothing: boarding something that is no
    /// transport, a class that does not fit, the transport itself, another player's transport,
    /// and unloading off the map. A loaded transport ordered to unload off the map keeps its
    /// passengers.
    #[test]
    fn bad_transport_orders_are_refused() {
        let mut fixture = with_transport();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let transport = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let other = world.spawn(2, 5, 5.5, 5.5, None).unwrap();
        let fighter = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
        let before = world.checksum();
        for action in [
            Action::Load { unit: fighter, transport: citizen },
            Action::Load { unit: citizen, transport },
            Action::Load { unit: transport, transport },
            Action::Load { unit: fighter, transport: other },
            Action::Load { unit: fighter, transport: 0x0100_0999 },
            Action::Unload { transport, x: 400, y: 2 },
            Action::Unload { transport, x: 0, y: 0 },
        ] {
            order(&mut world, 0, action);
            world.step();
            assert!(world.units().iter().all(|u| u.ferry == Ferry::None), "{action:?}");
        }
        assert_ne!(world.checksum(), before, "time passed");
        assert!(world.units().iter().all(|u| !u.held), "nobody aboard");
    }

    /// The saved words of every state read back, and words never written are refused.
    #[test]
    fn ferry_words_round_trip() {
        for ferry in [
            Ferry::None,
            Ferry::Boarding { transport: 7 },
            Ferry::Carried { transport: 9 },
            Ferry::Meeting,
            Ferry::Unloading { x: 3, y: 65_535 },
        ] {
            let (tag, word) = ferry.words();
            assert_eq!(Ferry::from_words(tag, word), Some(ferry));
        }
        assert_eq!(Ferry::from_words(5, 0), None, "an unknown tag");
        assert_eq!(Ferry::from_words(0, 1), None, "none with a word");
        assert_eq!(Ferry::from_words(3, 1), None, "meeting with a word");
    }
}
