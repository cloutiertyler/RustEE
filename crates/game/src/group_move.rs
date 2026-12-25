//! The player's move order as the original runs it on a selection (`notes/movement.md` 4.1,
//! `notes/actions.md` 5.2): `EEMPathTo::Execute` (004b9d7b) splits the selection into up to
//! four active groups by how they move, and `EEActiveGroup::IssueMoveGoals_005db641` lays each
//! group out in its formation round the goal and gives every member a location goal at its own
//! slot, an exact point at the move's height.
//!
//! The command arrives as one [`Action::GroupMove`](crate::command::Action::GroupMove) per
//! selected unit, in the selection's order, each carrying the move: the first starts the list
//! ([`FIRST`]), the last runs the move ([`LAST`]). The list lives only while its tick's commands
//! apply, keyed by tick and player as the smart farmers' list is, so it is never saved.
//!
//! **Execute** (004b9d7b, read from the code): the goal's height is its tile's lowest corner,
//! held at 0 from below. For each kind 1 to 4 in turn (`UnitMatchesMovementGroupKind_005dd2d8`:
//! 1 flies, class flag `+0x5d4` bit 0; 2 the flag's bit 1 or the class's slot 21; 3 on water
//! and not unit class 10; 4 unit class 10 on water), the selection's units of that kind in the
//! world with hit points make a group (`BuildFromSelection_005dd18b`), whose speed is its
//! members' average top speed (stats `+0xac`) held to twice its slowest's (005dce49). An empty
//! group is dropped. The group keeps its members that accept commands, have hit points and can
//! move (`FUN_005dee09`: speed above 0, or object 0x42), empties their build queues
//! (`ResetUnitsPaths` 005dd27c) and issues the goals; then, if any member is left, one member is
//! drawn for the acknowledgement (`FUN_005531c2(0, n − 1)`, a synchronized draw).
//!
//! **IssueMoveGoals** (005db641, read in the disassembly): the formation's centre is the goal's
//! point and its facing the message's yaw; its layout (slot 1, `EEFormation::virtual_1`, through
//! `LayoutPositions`) gives one slot per member, member `i` in slot `i`. Unless the group keeps
//! formation speed (`+0xb6`, the message's formation byte) with every member's inner sphere
//! (`class+0x474`) under 1 and the group's speed above 0.5, the slots are paired with the
//! members afresh, one of two ways:
//!
//! - when the goal lies in the box round the members, or within the box's longer side of it
//!   (`FUN_005dfafc`, `RectangleContainsPoint_005df4bd`): the members, sorted by top speed
//!   (`class+0x430`) up, then inner sphere down, then by index (up when at least half the members
//!   stand on the goal's +y side, `FUN_0062d460` against π/2, else down; comparator 005e0641),
//!   each take the nearest slot left (3D squared distance, from the last slot down, strictly
//!   nearer), which is then removed;
//! - otherwise, slots and members are each sorted by a key along the move (`|x·b + y·a| +
//!   |−0.1·a·x + 0.1·b·y|`, `a` and `b` from the line between the members' centre and the
//!   slots', as the code has them) and paired in order.
//!
//! The box's nearest point is the original's (`FUN_005dfafc`): the nearest corner, then along
//! each of its two edges the foot of the goal (normalized directions, unclamped) or, behind the
//! corner, the nearer end; its squared distance, stored, is weighed against the longer side's
//! square.
//!
//! Each member then takes a location goal at its slot (`EEUGLocation`, player-initiated),
//! appended behind its goal when the order was shift-queued and it has one, else replacing its
//! queue: marked routed (`+0x1d`), so it asks for no sub-sector route, and with path mode 1
//! (`+0x34`), so its first full tile search is capped at 15 expansions, and entering
//! PrepareToMove, or Takeoff for an airplane in Idle.
//!
//! Execute first moves the point onto the edge of a building it falls on: the first unit listed
//! on its tile, newest first, that covers more than one tile and does not let the selection's
//! first unit pass sends it to the centre of its footprint's edge tile nearest that unit
//! (`NearestFootprintTile_0061680d`); the height is that tile's. A kind is the class's flags
//! (`+0x5d4`, set by unit class) or, for kind 2, its slot 21, true for the building classes
//! only (2, 19, 24, 25, 29, read from their vtables), so a unit of class 15, say, moves with no
//! group.
//!
//! A point whose tile is not on the map (`MapGetTile_004039ac`) first goes to the centre of the
//! tile `GETerrainMesh::GetClosestTile` gives ([`crate::closest_tile`]). Airplanes held by an
//! airport or carrier take the move's point as their goal and leave the group, which their
//! airport launches them on; an Airport (object 0x42) takes its slot as its three commands
//! and AirportOpen; a carrier (unit kind 15) sends its planes to a slot on land and moves to
//! one on water. After the goals every Airport leaves the group, so only the rest count for
//! the acknowledgement draw; then the group asks for its own route
//! ([`crate::cluster_paths`]), for every member, or on a shifted move for those that had no
//! goal of their own. The
//! selection's formation object lasts from move to move ([`crate::formation_objects`]), and
//! each kind's group lays out with it for as long as it lasts, so a wedge's arms drift in the
//! last bit as the original's do; change formation (0x78) and the saved groups' create and
//! select (0x83, 0x84) are the world's own actions ([`Action::GroupFormation`]).
//!
//! The groups take the selection in its sorted order ([`crate::selection_order`],
//! `SortGroupUnitsIfDirty_005f95d3`); the leader is read before the sort.
//!
//! Each kind's group lasts after the order with its members and their shared rates
//! ([`crate::active_groups`]); the speed IssueMoveGoals tests is the group's once the immobile
//! and the held airplanes left. Each member keeps its slot (`+0x298`, `Unit::formation_slot`)
//! and its lane (`+0x2dc`, `Unit::lane`).
//!
//! Each member's goal keeps its slot's facing (`+0x2c`, from the slot's `+0x10` at 005dc8d5): the
//! formation's in the lines and wedges, toward or away from the centre in the circles.
//!
//! Simplifications, each named here: that facing is
//! required when the message's facing byte (18, the template goal's `+0x31`, which
//! IssueMoveGoals copies into every member's) is set ([`FACING_REQUIRED`]); its no-engage byte
//! (17, `+0x30`) is clear ([`ENGAGE`]) for a move that may fight on the way, which the member's
//! goal and a held airplane's launch goals copy (`Facing::engage`). Held units other than airplanes do not join; the
//! port keeps one goal queue where the held airplanes and the Airport have two and three.

use crate::active_groups::{NEVER_GROUPED, NO_GROUP};
use crate::behavior::{Goal, Point, Target, action};
use crate::command::{Action, Queued};
use crate::physical::distance_squared;
use crate::scalar::X87;
use crate::world::World;

/// The units one box selects at most: its message packs no more (`FUN_004bd15a`).
pub const BOX_MAX: usize = 63;
/// The most units a selection holds, and the most members one move takes. The original's vectors
/// have no bound: each Shift box adds up to [`BOX_MAX`] units, `AddUnitsToSelection_00554887` and
/// `EESelectedGroup::AddUnit` 005f9329 test no count, and `BuildFromSelection_005dd18b` walks
/// them all. Here twenty boxes **[port]**: a whole population at the largest limit a game sets
/// (1,200). Past it the game stops.
pub const MEMBERS_MAX: usize = 20 * BOX_MAX;
/// The settings byte: the formation (`CreateFormation_004d7cfc` 0 to 7) in the low bits.
pub const FORMATION: u8 = 0x07;
/// Shift-queued (the message's byte 19, the group's `+0xb5`).
pub const QUEUED: u8 = 0x08;
/// The message's formation byte (byte 20, goal `+0x33`): the group keeps formation speed.
pub const KEEP_FORMATION: u8 = 0x10;
/// The selection's first unit: the list starts afresh.
pub const FIRST: u8 = 0x20;
/// The selection's last unit: the move runs.
pub const LAST: u8 = 0x40;
/// Right angle (`DAT_00831414`): members within it of +y from the goal count.
const RIGHT_ANGLE: f32 = f32::from_bits(0x3fc9_0fdb);
/// The inner sphere under which a formation keeping its speed is not re-paired
/// (`DAT_0083140c`).
pub(crate) const SMALL: f32 = 1.0;
/// The group speed above which it is not re-paired (`DAT_00831410`).
pub(crate) const BRISK: f32 = 0.5;
/// The key's cross weights (`DAT_00827810` 0.1, `DAT_0082c734` −0.1).
const CROSS: f32 = f32::from_bits(0x3dcc_cccd);
const CROSS_NEGATIVE: f32 = f32::from_bits(0xbdcc_cccd);
/// Lateral offset of an even line's first pair, per spacing (`DAT_0082ab5c`).
const EVEN_START: f32 = -0.5;
/// The object whose members stay without speed (`FUN_005dee09`).
const STAYS: u16 = 0x42;
/// Unit class 10: under water.
const SUBMERGED: i32 = 10;
/// Unit class 3: airplanes (`class+0x4b4`).
const AIRPLANE: i32 = 3;

const _: () = assert!(MEMBERS_MAX >= 1200, "a whole population");
const _: () = assert!(MEMBERS_MAX < u16::MAX as usize, "a count fits two bytes");
const _: () = assert!(FORMATION & (QUEUED | KEEP_FORMATION | FIRST | LAST) == 0, "distinct bits");

/// The selection's formation was made anew (`EEMChangeFormation::Execute` 004b49bc makes a
/// fresh object through `CreateFormation_004d7cfc` on every message) since its last move.
pub const FRESH_FORMATION: u8 = 0x80;
/// Unit kind 15 (`class+0x4cc`): the carriers (objects 126 and 127 in the user's data).
const CARRIER_KIND: i32 = 15;

const _: () = assert!(FRESH_FORMATION & (FORMATION | QUEUED | KEEP_FORMATION | FIRST | LAST) == 0);

/// The largest facing either way a move's message may carry, in radians.
pub const YAW_MAX: f32 = rts_engine::trig::ANGLE_MAX;
/// The message's facing byte (byte 18, the location goal's `+0x31`): each member must turn to
/// its slot's facing on arrival (`crate::behavior::unit_facing`). Above the settings byte, so
/// the settings are a `u16`.
pub const FACING_REQUIRED: u16 = 0x100;

/// The message's no-engage byte (17, the location goal's `+0x30`) is clear: the members may
/// attack what they meet on the way (AttackMoveEnabled, `notes/actions.md`). Set when the byte
/// is 0, so settings without it are the usual no-engage move.
pub const ENGAGE: u16 = 0x200;

const _: () = assert!(FACING_REQUIRED > u8::MAX as u16, "above every byte flag");
const _: () = assert!(ENGAGE > u8::MAX as u16 && ENGAGE & FACING_REQUIRED == 0, "its own bit");

/// The group goal was not the player's (its `+0x1c` clear): the goal `EEMUnloadTransport::Execute`
/// (004bf756) gives a group whose point its transports refuse, which `IssueMoveGoals_005db641`
/// copies into every member's goal (`crate::group_unload`). Never on the wire.
pub(crate) const NOT_PLAYER: u16 = 0x400;

const _: () = assert!(NOT_PLAYER & (ENGAGE | FACING_REQUIRED) == 0 && NOT_PLAYER > u8::MAX as u16);

/// How a member's location goal is made: whether the player ordered it (`+0x1c`) and whether
/// its path mode is 1 (`+0x34`, the first full search capped, [`crate::units::Unit::capped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) player: bool,
    pub(crate) capped: bool,
}

impl Made {
    /// A move's member goal (005dc8b2): the player's unless the group goal was not, capped.
    pub(crate) fn of_move(settings: u16) -> Made {
        let made = Made { player: settings & NOT_PLAYER == 0, capped: true };
        assert!(made.capped, "a move's member goal keeps path mode 1");
        assert_eq!(made.player, settings & NOT_PLAYER == 0, "the group goal's own");
        made
    }
}

/// Whether the settings `settings` carry the byte flag `flag`.
fn has(settings: u16, flag: u8) -> bool {
    assert_eq!(flag.count_ones(), 1, "one flag");
    let set = settings & u16::from(flag) != 0;
    assert!(!set || settings != 0, "a flag of the settings");
    set
}

/// The formation the settings `settings` carry (their low bits).
fn formation_of(settings: u16) -> u8 {
    let formation = u8::try_from(settings & u16::from(FORMATION)).expect("three bits");
    assert!(formation <= FORMATION, "one of the eight");
    assert_eq!(u16::from(formation), settings & 7, "the low bits");
    formation
}

/// A shifted move's flag and its pace.
type Shift = (bool, u16);

/// A wedge's two arms as its constructor makes them (`FUN_004d7f8c`): left, then right.
pub(crate) fn wedge_arms(formation: u8) -> ([f32; 2], [f32; 2]) {
    assert!(matches!(formation, 4 | 5), "a wedge");
    let (left, right, _, _) = wedge_shape(formation);
    assert!(left[0] < 0.0 && right[0] > 0.0, "one arm each side");
    (left, right)
}

/// The players' moves as the world keeps them: the members listed so far this tick (never
/// saved, as the list is spent by its last unit's command), the formation objects
/// ([`crate::formation_objects`]), and the groups that last after the order
/// ([`crate::active_groups`]); the last two saved.
#[derive(Clone, Copy, Debug)]
pub struct Moves {
    pub(crate) listed: Members,
    pub(crate) formations: crate::formation_objects::Objects,
    pub(crate) groups: crate::active_groups::Groups,
    /// The groups' route requests waiting (`crate::cluster_paths`); not saved, as the graph
    /// searches are not.
    pub(crate) requests: crate::cluster_paths::Requests,
    /// Each player's selection in the original's order, with its dirty flag
    /// (`crate::selection_order`).
    pub(crate) selected: crate::selection_order::Selected,
    /// The unit each player views instead of a selection (`crate::viewed`).
    pub(crate) viewed: crate::viewed::Viewed,
    /// The free farms a smart-farmers order shares out among its members within one tick
    /// (`crate::behavior::farms::SmartFarms`); never saved or hashed, since it lives only from
    /// one command to the next of the same tick.
    pub(crate) farms: crate::behavior::farms::SmartFarms,
    /// The saved groups of the file the world was loaded from (`crate::saved_selections`).
    pub(crate) loaded_groups: crate::saved_selections::LoadedGroups,
}

impl Moves {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Moves = Moves {
        listed: Members::EMPTY,
        formations: crate::formation_objects::Objects::EMPTY,
        groups: crate::active_groups::Groups::EMPTY,
        requests: crate::cluster_paths::Requests::EMPTY,
        selected: crate::selection_order::Selected::EMPTY,
        viewed: crate::viewed::Viewed::EMPTY,
        farms: crate::behavior::farms::SmartFarms::EMPTY,
        loaded_groups: crate::saved_selections::LoadedGroups::EMPTY,
    };
}

/// The members listed so far this tick for one player's move.
#[derive(Clone, Copy, Debug)]
pub struct Members {
    tick: u32,
    player: u8,
    count: u16,
    units: [u32; MEMBERS_MAX],
}

impl Members {
    pub const EMPTY: Members =
        Members { tick: u32::MAX, player: u8::MAX, count: 0, units: [0; MEMBERS_MAX] };

    /// Lists `unit` as one more member. The game stops past [`MEMBERS_MAX`].
    fn push(&mut self, unit: u32) {
        let at = crate::room::place("members of an order", usize::from(self.count), MEMBERS_MAX);
        self.units[at] = unit;
        self.count += 1;
        assert_eq!(self.units().last(), Some(&unit), "at the end");
    }

    /// What decides later play (`crate::world::fields`) at tick `now`: the members listed in
    /// it. A list of an earlier tick is spent, and the next unit listed starts it afresh.
    pub(crate) fn decides(&self, now: u32) -> impl core::fmt::Debug + PartialEq + '_ {
        let Members { tick, player, count, units: _ } = self;
        let units = self.units();
        assert_eq!(units.len(), usize::from(*count), "every member");
        assert!(*tick == u32::MAX || *tick <= now, "no list of a later tick");
        (*tick == now).then_some((player, units))
    }

    /// The members listed, in the selection's order.
    pub(crate) fn units(&self) -> &[u32] {
        assert!(usize::from(self.count) <= MEMBERS_MAX, "a bounded list");
        assert!(self.count == 0 || self.player != u8::MAX, "a listed player");
        &self.units[..usize::from(self.count)]
    }
}

/// One slot of a layout: its point, the facing its member's goal takes (the layouts' slot
/// `+0x10`), and the index in the group of the member it holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Slot {
    pub(crate) point: [f32; 3],
    pub(crate) facing: f32,
    pub(crate) member: Option<usize>,
}

/// The row counter's period (`EEFLine` `+0x70`): the constructor stores its last argument plus
/// one, and all four line constructors (004d7ee6, 004d7c56, 004d7ca9, 004d7f39) pass 5.
const LINE_PERIOD: usize = 6;

/// A line formation's shape (`EEFLine::EEFLine_004d78e8` and its four constructors): spacing
/// (`DAT_0082abd8`, `0082ab70`, `0082ab88`, `0082abf0`: 1, 1, 2, 1.5), alternate rows' shift
/// (the next word: 0, 0, 0, 0.75), slots a row (5, 10, 5, 5), and the row counter's period.
fn line_shape(formation: u8) -> (f32, f32, usize, usize) {
    let shape = match formation {
        1 => (1.0, 0.0, 10, LINE_PERIOD),
        2 => (2.0, 0.0, 5, LINE_PERIOD),
        3 => (1.5, 0.75, 5, LINE_PERIOD),
        _ => (1.0, 0.0, 5, LINE_PERIOD),
    };
    assert!(shape.0 > 0.0 && shape.2 > 0, "a line with room");
    assert!(shape.2 <= 10, "at most ten a row");
    shape
}

/// The lateral offsets of a row (`EEFLine` `+0x60`): odd widths 0, then −s and s outward;
/// even widths −s/2 and s/2 outward.
fn lateral_table(spacing: f32, width: usize) -> [f32; 10] {
    let mut table = [0.0f32; 10];
    let odd = width % 2 == 1;
    let mut at = usize::from(odd);
    let mut offset = if odd { 0.0 } else { spacing * EVEN_START };
    while at + 1 < width + usize::from(!odd) && at < width {
        offset += spacing;
        table[at] = -offset;
        table[at + 1] = offset;
        at += 2;
    }
    assert!(width > 10 || table[width..].iter().all(|v| *v == 0.0), "only the row is filled");
    assert!(!odd || table[0] == 0.0, "an odd row's middle first");
    table
}

/// The return to base's message type (`EEMReturnToBase`, 0x90). Its `Execute` (004bc0f7) walks
/// the sender's selection in order and sends each airplane to the base, so its members are
/// carried as one message and applied as their plain orders, with nothing run on the list.
pub const RETURN_TO_BASE: u8 = 0x90;

/// The plain action a member of order `order` stands for (`Action::Member`'s `a`, `b`); none
/// for an order not carried this way.
pub fn member(order: u8, unit: u32, (a, b): (u32, u32)) -> Option<Action> {
    let plain = match order {
        // `a` the base, `b` the shift flag.
        RETURN_TO_BASE => match b {
            0 => Action::ReturnToBase { unit, airport: a },
            1 => Action::Queue { unit, order: Queued::ReturnToBase { airport: a } },
            _ => return None,
        },
        crate::group_unload::UNLOAD => {
            let (Ok(x), Ok(y)) = (u16::try_from(a), u16::try_from(b)) else { return None };
            Action::Unload { transport: unit, x, y }
        }
        // The selection's load (`crate::group_load`): `a` the transport, `b` 0. The transport
        // is a member too, as it is in the selection, and the load leaves it out.
        crate::group_load::LOAD if b == 0 => Action::Load { unit, transport: a },
        crate::group_load::GARRISON if b == 0 => Action::Garrison { unit, container: a },
        _ => return crate::selection_orders::member(order, unit, (a, b)),
    };
    let own = plain.queued().map_or(plain, |(queued, _)| queued).ordered_unit() == Some(unit);
    assert!(own || (order == crate::group_load::LOAD && a == unit), "the member's own order");
    assert!(!matches!(plain, Action::Member { .. }), "one level");
    Some(plain)
}

/// `plain` as a member of its order on the selection, with `marks`; none for an action that
/// is not carried this way ([`member`]'s inverse).
pub fn member_of(plain: Action, marks: u8) -> Option<Action> {
    let (order, unit, a, b) = match plain {
        // The Patrol and the Replant Farms buttons' orders have no plain form: their members
        // name them already.
        Action::Member {
            order: order @ (crate::selection_orders::PATROL | crate::selection_orders::REPLANT),
            unit,
            a,
            b,
            ..
        } => {
            assert_eq!(marks & !(FIRST | LAST), 0, "only the marks");
            return Some(Action::Member { order, unit, a, b, marks });
        }
        Action::Unload { transport, x, y } => {
            (crate::group_unload::UNLOAD, transport, u32::from(x), u32::from(y))
        }
        Action::Garrison { unit, container } => (crate::group_load::GARRISON, unit, container, 0),
        Action::ReturnToBase { unit, airport } => (RETURN_TO_BASE, unit, airport, 0),
        Action::Queue { unit, order: Queued::ReturnToBase { airport } } => {
            (RETURN_TO_BASE, unit, airport, 1)
        }
        _ => crate::selection_orders::fields(plain)?,
    };
    assert_eq!(marks & !(FIRST | LAST), 0, "only the marks");
    // Smart farmers' first flag is the run's to set, so only its member is the inverse.
    let back = member(order, unit, (a, b));
    assert!(back == Some(plain) || crate::selection_orders::runs_on_list(order), "the inverse");
    Some(Action::Member { order, unit, a, b, marks })
}

impl crate::units::Unit {
    /// Where the original has the unit stand: a held one at (−10000, −10000), its height kept
    /// ([`World::place_seen`]).
    pub(crate) fn place_seen(&self) -> [f32; 3] {
        assert!(self.z.is_finite(), "a height");
        if self.held {
            [crate::missiles::OFF_MAP, crate::missiles::OFF_MAP, self.z]
        } else {
            [self.x, self.y, self.z]
        }
    }
}

impl World<'_> {
    /// Lists `unit` as a member of `player`'s order on its selection this tick, afresh on
    /// [`FIRST`]; with [`LAST`], the whole list, spent.
    pub(crate) fn list_member(&mut self, player: u8, unit: u32, marks: u8) -> Option<Members> {
        let tick = self.tick();
        let list = &mut self.moves.listed;
        if marks & FIRST != 0 || (list.tick, list.player) != (tick, player) {
            *list = Members { tick, player, ..Members::EMPTY };
        }
        list.push(unit);
        if marks & LAST == 0 {
            return None;
        }
        let members = *list;
        self.moves.listed.count = 0;
        assert_eq!(self.moves.listed.count, 0, "the list is spent");
        assert!(members.count >= 1, "this member at least");
        Some(members)
    }

    /// A member of an order on the selection (`Action::Member`), its plain order already
    /// applied: listed, and with [`LAST`] the order's acknowledgement on the list. An unload
    /// member has no plain order (the world applies none): its last runs the unload on the
    /// list (`crate::group_unload`).
    pub(crate) fn order_member(
        &mut self,
        player: u8,
        (order, unit): (u8, u32),
        (a, b): (u32, u32),
        marks: u8,
    ) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let tick = self.tick();
        let list = &mut self.moves.listed;
        if marks & FIRST != 0 || (list.tick, list.player) != (tick, player) {
            *list = Members { tick, player, ..Members::EMPTY };
        }
        list.push(unit);
        if marks & LAST == 0 {
            return;
        }
        let members = *list;
        self.moves.listed.count = 0;
        let units = &members.units[..usize::from(members.count)];
        if order == crate::group_unload::UNLOAD {
            // The unload runs once on the whole list, as its `Execute` does on the selection.
            self.order_group_unload(player, units, (a, b));
        } else if order == crate::group_load::LOAD {
            // So does the load, on the list of ids.
            self.order_load_list(player, units, a);
        } else if order == crate::group_load::GARRISON {
            // Its loaders go in, then the others walk there together.
            self.order_garrison_list(player, units, a);
            self.walk_to_garrison(player, units, a);
        } else if order == RETURN_TO_BASE {
            // The return to base is its members' plain orders, already applied.
        } else {
            unreachable!("run by `World::order_listed_member`");
        }
        assert_eq!(self.moves.listed.count, 0, "the list is spent");
        assert!(members.count >= 1, "this member at least");
    }

    /// The formation of `player`'s selection's formation object (`+0x34`); none made yet, the
    /// short line **[port]**.
    pub(crate) fn selection_formation(&self, player: u8) -> u8 {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let objects = &self.moves.formations;
        let held = objects.selection[usize::from(player)];
        let object = objects.objects.get(usize::from(held)).filter(|o| o.used());
        let formation = object.map_or(0, |o| o.formation).min(FORMATION);
        assert!(formation <= FORMATION, "a formation the rings know");
        formation
    }

    /// One member of a player's move (`Action::GroupMove`): listed, and with [`LAST`] the move
    /// runs on the list at `point` (two floats' bits), facing `yaw`.
    pub(crate) fn order_group_member(
        &mut self,
        player: u8,
        unit: u32,
        (x, y, yaw): (u32, u32, u32),
        settings: impl Into<u16>,
    ) {
        let settings = settings.into();
        let tick = self.tick();
        let list = &mut self.moves.listed;
        if has(settings, FIRST) || (list.tick, list.player) != (tick, player) {
            *list = Members { tick, player, ..Members::EMPTY };
        }
        list.push(unit);
        assert!(usize::from(list.count) <= MEMBERS_MAX, "a bounded list");
        if !has(settings, LAST) {
            return;
        }
        let members = *list;
        self.moves.listed.count = 0;
        let point = (f32::from_bits(x), f32::from_bits(y));
        let units = &members.units[..usize::from(members.count)];
        self.order_group_move(player, units, point, (f32::from_bits(yaw), settings));
        assert_eq!(self.moves.listed.count, 0, "the list is spent");
    }

    /// `EEMPathTo::Execute` (004b9d7b) on `units`: each kind's group in turn, then its draw.
    fn order_group_move(
        &mut self,
        player: u8,
        units: &[u32],
        (x, y): (f32, f32),
        (yaw, settings): (f32, u16),
    ) {
        let finite = x.is_finite() && y.is_finite() && yaw.is_finite();
        if !finite || usize::from(player) >= crate::world::PLAYER_COUNT_MAX {
            return;
        }
        // The selection's first unit (`FUN_004039d7`), before the groups sort it; with none,
        // Execute does nothing. The groups take the selection in its sorted order
        // (`crate::selection_order`).
        let mut ordered = [0u32; MEMBERS_MAX];
        let (count, leader) = self.selection_order(player, units, &mut ordered);
        let Some(first) = leader.and_then(|id| self.unit(id)).copied() else { return };
        let units = &ordered[..count];
        let Some((x, y)) = self.point_on_map((x, y)) else { return };
        let ((x, y), tile) = self.point_off_footprint(&first, (x, y));
        let lowest = self.map().lowest(tile.0, tile.1);
        // `fcomp` against 0 (`DAT_00824e64`): below it, 0.
        let height = if lowest < 0.0 { 0.0 } else { lowest };
        let fresh = has(settings, FRESH_FORMATION);
        let selection =
            self.moves.formations.take(usize::from(player), formation_of(settings), fresh);
        for kind in 1..=4 {
            let mut group = [0u32; MEMBERS_MAX];
            let mut count = 0;
            for &id in units {
                let Some(index) = self.walks_or_held(player, id) else { continue };
                let unit = self.units()[crate::map::index(index)];
                // `MoveUnitIntoGroup_005db455` refuses object 0x182 a place in the group.
                if unit.hit_points > 0 && unit.class != NEVER_GROUPED && self.of_kind(index, kind) {
                    group[count] = index;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            // The group lasts after the order (`crate::active_groups`), its goal keeping
            // formation with the message's byte (`SetGoal_005dd436`).
            // Each kind's group takes the selection's formation object (`EEGroup::SetFormation`
            // 005f707b in `BuildFromSelection_005dd18b`).
            if let Some(slot) = self.group_build(player, &group[..count]) {
                let location = crate::active_groups::LOCATION_GOAL;
                self.group_set_goal(slot, location, has(settings, KEEP_FORMATION));
                self.moves.formations.groups[usize::from(slot - 1)] = selection;
            }
            let count = self.keep_mobile(&mut group[..count]);
            group[..count].iter().for_each(|&index| self.clear_builds(index));
            let point = [x, y, height];
            let left = self.issue_move_goals(player, &mut group[..count], point, (yaw, settings));
            if left > 0 {
                // The acknowledgement's member (`FUN_005531c2`), a synchronized draw.
                let high = u32::try_from(left - 1).expect("a bounded group");
                let _ = self.random_integer(0, high);
            }
        }
        assert!(units.len() <= MEMBERS_MAX, "a bounded selection");
        assert!(height >= 0.0, "held at 0 from below");
    }

    /// Execute's point (004b9e65..004b9f47): the units listed on the point's tile, newest first;
    /// the first that covers more than one tile (`class+0x58c` above 1) and does not let the
    /// selection's first unit pass (unit slot 18) moves the point to the centre of its
    /// footprint's edge tile nearest that unit (`NearestFootprintTile_0061680d`). Returns the
    /// point and its tile, whose lowest corner is the move's height.
    pub(crate) fn point_off_footprint(
        &self,
        first: &crate::units::Unit,
        (x, y): (f32, f32),
    ) -> Moved {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let tile = (x as u32, y as u32);
        let mut listed = crate::lookup::tile_units();
        let count = self.listed_on(tile, &mut listed);
        for &at in &listed[..count] {
            let other = self.units()[crate::map::index(at)];
            let size = self.class_of(&other).tile_size;
            if size <= 1 || self.lets_pass(&other, first) {
                continue;
            }
            // One held off the map stands at (−10000, −10000): the lowest corner is nearest.
            let from = if first.held { (0, 0) } else { self.anchor_tile(first) };
            let near = nearest_footprint_tile(from, self.anchor_tile(&other), size);
            let side = self.map().side();
            if near.0 < side && near.1 < side {
                #[allow(clippy::cast_precision_loss, reason = "tiles of a map")]
                let point = (near.0 as f32 + 0.5, near.1 as f32 + 0.5);
                return (point, near);
            }
        }
        assert!(count <= listed.len(), "a bounded list");
        assert!(x > -1.0 && y > -1.0, "a point that truncates to the map");
        ((x, y), tile)
    }

    /// Execute's point on the map (004b9df3..004b9e5f): kept when its tile (each coordinate
    /// truncated, `_ftol`) is a tile of the map (`MapGetTile_004039ac`); else the centre of the
    /// tile `GETerrainMesh::GetClosestTile` gives for that tile's centre
    /// (`RTSMap::TileAtPosition_005185ca`, [`crate::closest_tile`]). None when even that lies
    /// off the map, where the original would read a tile that is not there **[port]**.
    fn point_on_map(&self, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let map = self.map();
        let (tx, ty) = (ftol(x), ftol(y));
        let tile = |x: i64, y: i64| {
            let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
            map.tile(x, y).map(|_| (x, y))
        };
        if tile(i64::from(tx), i64::from(ty)).is_some() {
            return Some((x, y));
        }
        #[allow(clippy::cast_precision_loss, reason = "`fild` of the truncated tile")]
        let centre = ((tx as f32 + 0.5), (ty as f32 + 0.5));
        let (cx, cy) = crate::closest_tile::closest_tile(map, centre);
        let (cx, cy) = tile(cx, cy)?;
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let point = (cx as f32 + 0.5, cy as f32 + 0.5);
        assert!(map.tile(cx, cy).is_some(), "a tile of the map");
        assert!(point.0 >= 0.5 && point.1 >= 0.5, "a centre");
        Some(point)
    }

    /// A unit's tile (`+0x1c`, `+0x20`): its footprint's low corner.
    pub(crate) fn anchor_tile(&self, unit: &crate::units::Unit) -> (u32, u32) {
        let class = self.class_of(unit);
        let side = crate::contacts::footprint(class.unit_class, class.tile_size);
        let corner = unit.corner(u32::from(side));
        assert!(side >= 1, "a footprint");
        assert!(corner.0 < 512 && corner.1 < 512, "a tile");
        corner
    }

    /// A unit of the selection that joins a move's group (`BuildFromSelection_005dd18b`: in
    /// the world, `+0x2b`): one of the player's that takes orders ([`World::owned`]), or one
    /// of its airplanes held by an airport or carrier, which the move launches. Other held
    /// units (aboard a transport, garrisoned) are left out, though the original's group takes
    /// them too, since they stay in the world: the orders by group ask
    /// [`World::walks_or_held`] instead.
    pub(crate) fn selectable(&self, player: u8, id: u32) -> Option<u32> {
        if let Some(index) = self.owned(player, id) {
            return Some(index);
        }
        let index = self.index_of(id)?;
        let unit = self.units()[crate::map::index(index)];
        let usable = unit.alive && unit.hit_points > 0 && unit.owner == player && unit.id == id;
        let airplane = usable && self.held_airplane(index);
        assert!(!airplane || unit.held, "held, which `owned` refused");
        assert!(!airplane || unit.owner == player, "the player's own");
        airplane.then_some(index)
    }

    /// A unit that walks with a move's or a load's group: one the player may order, or one
    /// held off the map, which keeps its place in the world (`+0x2b`) and its commands
    /// (`+0x335`), so `KeepMobileUnitsInGroup_005dee09` keeps it. It takes its goal and enters
    /// PrepareToMove, whose request finds it at (−10000, −10000) and asks for no path
    /// (`RequestUnitPath` 004a1b38..004a1b4f), and waits there until it is let out (emulator
    /// game r8, tick 8904: a load ordered again with its soldiers aboard). A held helicopter,
    /// whose own entry lays its flight from where it stands, is left out **[port]**.
    pub(crate) fn walks_or_held(&self, player: u8, id: u32) -> Option<u32> {
        self.selectable(player, id).or_else(|| self.reached(player, id))
    }

    /// A member of a group that `DispatchGoal` (005dd463) gives its order: one the player may
    /// order ([`World::owned`]), or one held off the map that does not fly. The dispatch asks
    /// no member where it is, so a soldier aboard a transport takes an attack's goal too, and
    /// counts among its target's attackers (landing game x1, tick 10,906: NeoEE's machine
    /// gunners aboard stand in InitialAttackState, and the mortars and tanks split off to walk
    /// in PrepareToMove). It does nothing there until it is let out.
    pub(crate) fn reached(&self, player: u8, id: u32) -> Option<u32> {
        if let Some(index) = self.owned(player, id) {
            return Some(index);
        }
        let index = self.index_of(id)?;
        let unit = self.units()[crate::map::index(index)];
        // Off the map or on it, one with no hit points takes no order ([`World::owned`]).
        let own = unit.alive && unit.hit_points > 0 && unit.owner == player;
        let flies = crate::animation::AIR_CLASSES.contains(&self.class_of(&unit).unit_class);
        assert!(!own || unit.held, "only the held are refused");
        assert_eq!(unit.id, id, "the unit named");
        (own && !flies).then_some(index)
    }

    /// Where the group sees member `index` stand (`+0x13c`, `+0x14c`, `+0x15c`): a unit off the
    /// map stands at (−10000, −10000) at its last height (`TakeUnitOffMap_005ef8a8`), which the
    /// port keeps where its holder stands.
    pub(crate) fn place_seen(&self, index: u32) -> [f32; 3] {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.x.is_finite() && unit.y.is_finite(), "a place");
        unit.place_seen()
    }

    /// Whether unit `index` moves as kind `kind` (`UnitMatchesMovementGroupKind_005dd2d8`).
    pub(crate) fn of_kind(&self, index: u32, kind: u8) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class_of(&unit);
        let air = crate::animation::AIR_CLASSES.contains(&class.unit_class);
        let water = crate::collision::on_water(class.unit_class);
        // Bit 1 (`EEUnitClass::EEUnitClass` 0061c35b: unit classes 5, 6, 13, 16 and 23, and some
        // of class 2) or the class object's slot 21, which only `EEUCBuilding` (classes 2 and
        // 19, vtable 008335a8), the gate (25, 00832518) and the vtables of classes 24 and 29
        // (008325fc, 008327c0) answer true (`004b129c`; the rest `004b129f`, false). Class 2 is
        // a building either way.
        let land = matches!(class.unit_class, 5 | 6 | 13 | 16 | 23 | 2 | 19 | 24 | 25 | 29);
        let matches = match kind {
            1 => air,
            2 => land,
            3 => water && class.unit_class != SUBMERGED,
            4 => water && class.unit_class == SUBMERGED,
            _ => false,
        };
        assert!((1..=4).contains(&kind), "four kinds");
        assert!(!(matches && kind == 1) || !water, "nothing both flies and floats");
        matches
    }

    /// The group's speed (`EEActiveGroup::virtual_19` 005dce49): the members' top speeds
    /// (stats `+0xac`) summed and stored one by one, over the count, held to the slowest's
    /// times the factor when that is lower.
    fn group_speed(&self, group: &[u32]) -> f32 {
        let (mut sum, mut slowest) = (0.0f32, f32::MAX);
        for &index in group {
            let unit = self.units()[crate::map::index(index)];
            let speed = self.class_of(&unit).maximum_velocity;
            sum += speed;
            if speed < slowest {
                slowest = speed;
            }
        }
        #[allow(clippy::cast_precision_loss, reason = "a bounded group")]
        let mut average = sum / group.len() as f32;
        let held = (X87::load(slowest) * crate::formation::GROUP_SPEED_FACTOR).store();
        if held < average {
            average = held;
        }
        assert!(!group.is_empty(), "a group with members");
        assert!(!average.is_nan(), "a speed");
        average
    }

    /// Keeps the members that can move (`FUN_005dee09`), in order; returns how many.
    pub(crate) fn keep_mobile(&mut self, group: &mut [u32]) -> usize {
        let mut kept = 0;
        for at in 0..group.len() {
            let unit = self.units()[crate::map::index(group[at])];
            let still = self.class_of(&unit).maximum_velocity == 0.0 && unit.class != STAYS;
            if unit.hit_points >= 1 && !unit.deaf && !still {
                group[kept] = group[at];
                kept += 1;
            } else {
                // Slot 10 (`EEActiveGroup::RemoveUnit` 005df0fc), the rates computed again.
                self.group_leave(group[at]);
            }
        }
        assert!(kept <= group.len(), "a subset");
        assert!(group[..kept].iter().all(|i| self.units()[crate::map::index(*i)].alive));
        kept
    }

    /// `IssueMoveGoals_005db641` for a location goal at `point`: the layout, the pairing, and a
    /// goal at each member's slot. Returns how many members the group keeps.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    pub(crate) fn issue_move_goals(
        &mut self,
        player: u8,
        group: &mut [u32],
        point: [f32; 3],
        (yaw, settings): (f32, u16),
    ) -> usize {
        let queued = has(settings, QUEUED);
        // Airplanes held by an airport or carrier (`u+0x1d8`, the port's `Ferry::Carried`)
        // take their launch goals and leave the group (slot 0x28). An airplane in the air that
        // belongs to an airport (`u+0x1d4`) stays in the group.
        let mut count = 0;
        for at in 0..group.len() {
            if self.held_airplane(group[at]) {
                self.launch_held_as(group[at], point, (queued, settings & ENGAGE != 0), true);
                self.group_leave(group[at]);
            } else {
                group[count] = group[at];
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        let group = &group[..count];
        // The group's speed as it stands now (`+0x70`), its members those left.
        let (speed, lasting) = self.move_speed(group);
        let slot = self.units()[crate::map::index(group[0])].group;
        let mut slots = [Slot::default(); MEMBERS_MAX];
        // The group's formation object (the selection's when no group lasts **[port]**),
        // centred on the goal and turned to the message's yaw (`SetOrientationYPR`).
        let object = if lasting {
            self.moves.formations.groups[usize::from(slot - 1)]
        } else {
            self.moves.formations.of_selection(usize::from(player))
        };
        self.moves.formations.objects[usize::from(object)].yaw = yaw;
        self.layout(object, group, (point, yaw), &mut slots[..count]);
        let keeps = has(settings, KEEP_FORMATION);
        if !(keeps && self.largest_inner(group) < SMALL && speed > BRISK) {
            self.pair(group, point, &mut slots[..count]);
        }
        // A lasting group shares its rates ([`World::rates_of`]); without one, the pace.
        let pace = if keeps && !lasting { pace_of(speed) } else { 0 };
        let made = Made::of_move(settings);
        let (mut leaving, mut left) = ([0u32; MEMBERS_MAX], 0);
        let (mut fresh_list, mut fresh_count) = ([0u32; MEMBERS_MAX], 0);
        for (at, slot) in slots[..count].iter().enumerate() {
            let Some(member) = slot.member else { continue };
            let index = group[member];
            let unit = self.unit_mut(index);
            unit.lane = lane(at, count);
            unit.formation_slot = Some(u16::try_from(at).expect("a bounded group"));
            let unit = *unit;
            // 005dc912..005dc95b: a shifted move's member with no head goal takes a fresh one
            // and goes on the list the group's route is asked for (`ebp-0xf4`); every Airport
            // goes on the list that leaves the group afterwards (`ebp-0x114`, 005dccc5).
            if queued && !unit.goal.is_some() {
                fresh_list[fresh_count] = index;
                fresh_count += 1;
            }
            if unit.class == crate::runway_ground::AIRPORT {
                leaving[left] = index;
                left += 1;
            }
            // An earlier member's goal may have ended this one: a computer player's Airport site,
            // left by its builder (`crate::computer::abandoned`), when a trigger moves both. The
            // loop asks for no life: the dead takes its goal too, but its entry leaves it in its
            // dying action (005efcf0), so it does nothing, and it goes with the Airports or at
            // the group's upkeep (`RemoveInvalidUnits_005df36c`).
            if !unit.alive {
                assert_eq!(unit.hit_points, 0, "ended within this order");
                continue;
            }
            // The member's goal takes its slot's facing (the layouts' slot `+0x10`) and the
            // message goal's `+0x31`, its facing byte, as IssueMoveGoals copies it into each
            // member's constructor.
            let facing = crate::behavior::Facing::new(slot.facing, settings & FACING_REQUIRED != 0)
                .with_engage(settings & ENGAGE != 0);
            if self.base_class(index).unit_kind == CARRIER_KIND {
                self.send_carrier(player, index, (slot.point, facing), (queued, pace), made);
            } else if unit.class == crate::runway_ground::AIRPORT {
                self.send_airport(index, slot.point, queued);
            } else {
                self.send_member(player, index, (slot.point, facing), (queued, pace), made);
            }
        }
        // 005dcd60: the listed members leave, in the order listed.
        leaving[..left].iter().for_each(|&index| self.group_leave(index));
        // 005dcdc5: the group's own route (`crate::cluster_paths`), for every member (slot 17)
        // or, shifted, for the fresh ones when there are any (slot 16).
        if lasting && self.moves.groups.slots[usize::from(slot - 1)].count > 0 {
            let goal = (point[0], point[1]);
            if !queued {
                let (members, members_count) = self.group_members(slot);
                self.request_cluster_paths(slot, &members[..members_count], goal);
            } else if fresh_count > 0 {
                self.request_cluster_paths(slot, &fresh_list[..fresh_count], goal);
            }
        }
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(left <= count, "only members leave");
        // Execute counts the members the group still holds (slot 6); a member that went Idle
        // on its goal has left it too. Then Execute rings their goals
        // (`crate::order_markers`), which neither draws nor changes the simulation.
        self.ring_moved(player, (group, &leaving[..left]), (slot, lasting), formation_of(settings));
        if lasting {
            usize::from(self.moves.groups.slots[usize::from(slot - 1)].count)
        } else {
            count - left
        }
    }

    /// A move's rings (`crate::order_markers`) on its group's members: the lasting group's, in
    /// the order they joined, or those of `group` that did not leave.
    fn ring_moved(
        &mut self,
        player: u8,
        (group, leaving): (&[u32], &[u32]),
        (slot, lasting): (u16, bool),
        formation: u8,
    ) {
        let (mut members, mut held) = ([0u32; MEMBERS_MAX], 0);
        if lasting {
            (members, held) = self.group_members(slot);
        } else {
            for &index in group.iter().filter(|index| !leaving.contains(index)) {
                members[held] = index;
                held += 1;
            }
        }
        let order = crate::order_markers::Order {
            record: crate::order_markers::MOVE,
            target: None,
            player,
            queue: 0,
        };
        self.show_order_markers(&members[..held], formation, order);
        assert!(held <= MEMBERS_MAX, "a bounded group");
        assert!(lasting || held <= group.len(), "only the members that stayed");
        assert!(members[..held].iter().all(|&index| index < self.unit_count), "units of the table");
        assert!(leaving.len() <= group.len(), "only members leave");
    }

    /// The speed of the group `group` belongs to (`+0x70`, [`crate::active_groups`]) and
    /// whether it lasts; with no group (the table full **[port]**), its members' speed computed
    /// as `ComputeGroupSpeed` (005dce49) would.
    pub(crate) fn move_speed(&self, group: &[u32]) -> (f32, bool) {
        let first = self.units()[crate::map::index(group[0])];
        if first.group != NO_GROUP {
            let lasting = &self.moves.groups.slots[usize::from(first.group - 1)];
            assert!(lasting.count > 0, "a member's group has members");
            return (lasting.rates.max_velocity, true);
        }
        let speed = self.group_speed(group);
        assert!(!group.is_empty(), "members");
        assert!(!speed.is_nan(), "a speed");
        (speed, false)
    }

    /// Whether member `index` is an airplane held by an airport or carrier (005db6c4: unit
    /// class 3 with a container, `u+0x1d8`).
    pub(crate) fn held_airplane(&self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
        let held = carried && self.class_of(&unit).unit_class == AIRPLANE;
        assert!(!held || unit.alive, "a member lives");
        assert!(!carried || unit.held, "a passenger is held off the map");
        held
    }

    /// A held airplane's launch goals (005db6c4..005db8e2): unless the move is shifted and the
    /// airplane has a head goal, its goal queues 0 and 1 are emptied (`ClearGoalQueue_005e9664`)
    /// and each takes a player's location goal at the move's own point (`EEUGLocation` with
    /// the goal's `+0x1c` and its no-engage byte `+0x30`), which its airport launches it on
    /// (`crate::behavior::launches`); shifted behind a head goal, the goal is appended to
    /// both. Then queue 1's timer is started or extended by 1 ms
    /// (`StartOrExtendTimer_005f5b43`, [`crate::queue_one`]).
    /// The goals' player-initiated byte (`+0x1c`) is `player`: a move's are, the heal order's
    /// are not (`DispatchGoal` 005dd463, group action 0x3e81: `EEUGLocation(point, 0, 1, …)`).
    pub(crate) fn launch_held_as(
        &mut self,
        index: u32,
        point: [f32; 3],
        (queued, engage): (bool, bool),
        player: bool,
    ) {
        let tile = goal_tile(self.map(), point);
        let exact = Point::exact(point[0], point[1], point[2]);
        let target = Target::Location {
            x: tile.0,
            y: tile.1,
            point: exact,
            facing: crate::behavior::Facing::NONE.with_engage(engage),
        };
        let goal = Goal { target, player, attempts: 0 };
        let unit = self.units()[crate::map::index(index)];
        if queued && unit.goal.is_some() {
            self.append_goal(index, goal);
            self.queue_one_append(index, goal);
        } else {
            self.unit_mut(index).goal = goal;
            self.goals_clear(index);
            self.queue_one_clear(index);
            self.unit_mut(index).queue_one = goal;
        }
        self.queue_one_timer(index, crate::queue_one::MOVE_MILLISECONDS);
        assert!(
            self.queue_one_held(&self.units()[crate::map::index(index)]),
            "queue 1 holds a goal"
        );
        let after = self.units()[crate::map::index(index)];
        assert!(after.held, "still inside until launched");
        assert!(after.goal.is_some(), "somewhere to go");
    }

    /// An Airport's goals (object 0x42, 005dcaa8..005dcc1f): its three goal queues each take a
    /// copy of the slot's location goal, as [`World::airport_commands`] gives an attack's.
    fn send_airport(&mut self, index: u32, point: [f32; 3], queued: bool) {
        let tile = goal_tile(self.map(), point);
        let exact = Point::exact(point[0], point[1], point[2]);
        let target = Target::Location {
            x: tile.0,
            y: tile.1,
            point: exact,
            facing: crate::behavior::Facing::NONE,
        };
        let goal = Goal { target, player: true, attempts: 0 };
        self.airport_commands(index, goal, queued);
        assert!(u32::from(tile.0) < self.map().side(), "a goal on the map");
        assert!(goal.player, "the player's own");
    }

    /// A carrier's goals (unit kind 15, 005dc969..005dca9f): when the slot's tile is on the
    /// map with its lowest corner at or above 0 (`+0x10`), land, the goal is its airplanes'
    /// (goal queue 1, the port's first sortie), replacing it, and the carrier enters
    /// AirportOpen (13000); shifted, it is appended, and the carrier enters AirportOpen only
    /// when the queue was empty. Otherwise the carrier moves there itself as any member does
    /// (queue 0 and PrepareToMove; shifted, appended, entering PrepareToMove when the queue
    /// was empty, which is the plain member's test).
    fn send_carrier(
        &mut self,
        player: u8,
        index: u32,
        (point, facing): ([f32; 3], crate::behavior::Facing),
        (queued, pace): Shift,
        made: Made,
    ) {
        let side = self.map().side();
        let floor = crate::closest_tile::floor;
        let (x, y) = (floor(point[0]), floor(point[1]));
        let on_map = (0..i64::from(side)).contains(&x) && (0..i64::from(side)).contains(&y);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let land = on_map
            && self.map().tile(x as u32, y as u32).is_some()
            && self.map().lowest(x as u32, y as u32) >= 0.0;
        if !land {
            self.send_member(player, index, (point, facing), (queued, pace), made);
            return;
        }
        let tile = goal_tile(self.map(), point);
        let exact = Point::exact(point[0], point[1], point[2]);
        let target = Target::Location { x: tile.0, y: tile.1, point: exact, facing };
        let goal = Goal { target, player: made.player, attempts: 0 };
        self.carrier_command(index, goal, queued);
        assert!(self.units()[crate::map::index(index)].sorties[0].is_some(), "the planes' goal");
        assert!(land, "only a goal on land is the planes'");
    }

    /// The largest inner collision sphere (`class+0x474`) among the members, from 0.
    pub(crate) fn largest_inner(&self, group: &[u32]) -> f32 {
        let mut largest = 0.0f32;
        for &index in group {
            let sphere = self.base_class(index).inner_collision_sphere;
            if sphere >= largest {
                largest = sphere;
            }
        }
        assert!(largest >= 0.0, "from 0");
        assert!(!group.is_empty(), "members");
        largest
    }

    /// The class itself (`unit+0x2c`), not the player's upgraded stats.
    fn base_class(&self, index: u32) -> &crate::classes::Class {
        let unit = self.units()[crate::map::index(index)];
        let class = self.class(unit.class).expect("a placed unit's class is in the table");
        assert_eq!(class.unit_class, self.class_of(&unit).unit_class, "the same kind");
        assert!(unit.alive, "a member lives");
        class
    }

    /// Formation object `object`'s slots round `centre` facing `yaw`
    /// (`EEFormation::virtual_1`): member `i` in slot `i` for the lines and wedges, the circles
    /// from the last member.
    pub(crate) fn layout(
        &mut self,
        object: u16,
        group: &[u32],
        (centre, yaw): ([f32; 3], f32),
        out: &mut [Slot],
    ) {
        assert_eq!(group.len(), out.len(), "a slot a member");
        let mut largest = 0.0f32;
        for &index in group {
            let sphere = self.base_class(index).outer_collision_sphere;
            if sphere > largest {
                largest = sphere;
            }
        }
        let made = &mut self.moves.formations.objects[usize::from(object)];
        assert!(made.used(), "a live formation object");
        let formation = made.formation;
        match formation {
            4 | 5 => wedge(formation, (centre, yaw), largest, &mut made.arms, out),
            6 | 7 => circle(formation, centre, largest, out),
            _ => line(formation, (centre, yaw), largest, out),
        }
        assert!(out.iter().all(|s| s.point.iter().all(|v| v.is_finite())), "finite slots");
    }

    /// Pairs the slots with the members afresh (the two ways of the module's notes).
    pub(crate) fn pair(&self, group: &[u32], goal: [f32; 3], slots: &mut [Slot]) {
        let n = group.len();
        #[allow(clippy::cast_precision_loss, reason = "a bounded group")]
        let count = n as f32;
        // The slots' centre, each sum stored.
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for slot in slots.iter() {
            sx += slot.point[0];
            sy += slot.point[1];
        }
        let slot_centre = (sx / count, sy / count);
        // The members' box (`FUN_00453baf`: top, left, right, bottom) and centre.
        let [x, y, _] = self.place_seen(group[0]);
        let mut bounds = [y, x, x, y];
        let (mut mx, mut my) = (0.0f32, 0.0f32);
        for &index in group {
            let [x, y, _] = self.place_seen(index);
            bounds = [bounds[0].max(y), bounds[1].min(x), bounds[2].max(x), bounds[3].min(y)];
            mx += x;
            my += y;
        }
        let member_centre = (mx / count, my / count);
        // 005dbe6c..005dbefb: the squared distance from the box's nearest point stored, the
        // height stored, the width kept on the stack against it, the longer stored.
        let to = (goal[0], goal[1]);
        let near = squared_2d(nearest_on_box(bounds, to), to).store();
        let height = (X87::load(bounds[0]) - bounds[3]).store();
        let width = X87::load(bounds[2]) - bounds[1];
        let longer = if width > height { width.store() } else { height };
        // `RectangleContainsPoint_005df4bd`: outside only when beyond an edge.
        let inside =
            !(to.0 < bounds[1] || bounds[2] < to.0 || to.1 < bounds[3] || bounds[0] < to.1);
        if inside || (X87::load(longer) * longer) >= near {
            self.pair_nearest(group, goal, slots);
        } else {
            self.pair_along(group, (slot_centre, member_centre), slots);
        }
        assert!(slots.iter().filter(|s| s.member.is_some()).count() <= n, "a member a slot");
        assert!(count > 0.0, "members");
    }
}

impl World<'_> {
    /// The nearest-slot pairing (005dc364..005dc6b5): the members sorted by the comparator
    /// 005e0641, each taking the nearest slot left.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn pair_nearest(&self, group: &[u32], goal: [f32; 3], slots: &mut [Slot]) {
        let n = group.len();
        // From the last member down, those on the goal's +y side (`FUN_0062d460` ≤ π/2).
        let on_side = group.iter().rev().filter(|&&i| self.toward_y(i, goal)).count();
        let up = on_side >= n / 2;
        let mut order = [((0.0f32, 0.0f32, 0i32), 0usize); MEMBERS_MAX];
        for (i, &index) in group.iter().enumerate() {
            let class = self.base_class(index);
            let rank = i32::try_from(i).expect("a bounded group");
            let key = (
                class.maximum_velocity,
                -class.inner_collision_sphere,
                if up { rank } else { -rank },
            );
            order[i] = (key, i);
        }
        crate::behavior::approach::sort(&mut order[..n]);
        let mut free = [0usize; MEMBERS_MAX];
        let mut free_count = slots.len();
        for (k, f) in free[..free_count].iter_mut().enumerate() {
            *f = k;
        }
        for &(_, member) in &order[..n] {
            let at = self.place_seen(group[member]);
            let (mut best, mut pick) = (f32::MAX, None);
            for e in (0..free_count).rev() {
                let squared = distance_squared(at, slots[free[e]].point);
                if squared < best || pick.is_none() {
                    best = squared.store();
                    pick = Some(e);
                }
            }
            let Some(e) = pick else { break };
            slots[free[e]].member = Some(member);
            free.copy_within(e + 1..free_count, e);
            free_count -= 1;
        }
        assert!(free_count + n >= slots.len(), "a slot taken per member at most");
        assert!(n <= MEMBERS_MAX, "a bounded group");
    }

    /// Whether member `index` stands within a right angle of +y from `goal` (`FUN_0062d460`:
    /// the angle between `(0, 1, 0)` and the normalized `position − goal`, by `UMArcCos` of
    /// their dot product held to [−1, 1], which is the normalized y).
    fn toward_y(&self, index: u32, goal: [f32; 3]) -> bool {
        let [x, y, _] = self.place_seen(index);
        let dx = (X87::load(x) - goal[0]).store();
        let dy = (X87::load(y) - goal[1]).store();
        let (_, ny) = crate::turrets::normalized(dx, dy);
        let dot = ny.clamp(-1.0, 1.0);
        let angle = rts_engine::trig::arc_cos(dot).abs();
        // `ja` skips only an angle above: equal, below or unordered counts.
        let toward = angle.partial_cmp(&RIGHT_ANGLE) != Some(core::cmp::Ordering::Greater);
        assert!(angle.double() >= 0.0, "an absolute angle");
        assert!((-1.0..=1.0).contains(&dot), "held to a cosine");
        toward
    }

    /// The pairing along the move (005dbf01..005dc35f): slots and members sorted by the key and
    /// paired in order.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn pair_along(
        &self,
        group: &[u32],
        (slot_centre, member_centre): ((f32, f32), (f32, f32)),
        slots: &mut [Slot],
    ) {
        let ddx = (X87::load(slot_centre.0) - member_centre.0).store();
        let ddy = X87::load(member_centre.1) - slot_centre.1;
        let a_stack = X87::load(ddx) / (ddy.abs() + X87::load(ddx).abs());
        let a = a_stack.store();
        let b = (ddy / (a_stack.abs() + ddy.abs())).store();
        let weights =
            (a, b, (X87::load(b) * CROSS).store(), (X87::load(a) * CROSS_NEGATIVE).store());
        let mut by_slot = [(0.0f32, 0usize); MEMBERS_MAX];
        for (k, slot) in slots.iter().enumerate() {
            by_slot[k] = (key(weights, slot.point[0], slot.point[1]), k);
        }
        let mut by_member = [(0.0f32, 0usize); MEMBERS_MAX];
        for (i, &index) in group.iter().enumerate() {
            let [x, y, _] = self.place_seen(index);
            by_member[i] = (key(weights, x, y), i);
        }
        let count = slots.len();
        crate::behavior::approach::sort(&mut by_slot[..count]);
        crate::behavior::approach::sort(&mut by_member[..group.len()]);
        for j in 0..count.min(group.len()) {
            slots[by_slot[j].1].member = Some(by_member[j].1);
        }
        assert_eq!(count, group.len(), "a slot a member");
        assert!(
            by_slot[..count]
                .windows(2)
                .all(|w| w[1].0 >= w[0].0 || w[0].0.is_nan() || w[1].0.is_nan()),
            "in key order"
        );
    }

    /// A member's goal at its slot (005dc6d8..005dcd60): a player's location goal at the slot's
    /// exact point (`FUN_00614d47(point, +0x1c, +0x30, +0x31, facing, 0, 1)`), appended behind
    /// the member's goal when the move was shift-queued and it has one (its path mode `+0x34`
    /// then 0), else replacing the queue: marked routed (`+0x1d` 1, so PrepareToMove asks for
    /// no sub-sector route, `crate::routes`), its path mode left at 1 (the first full search
    /// capped, [`crate::paths::GROUP_FIRST_CAP`]), and the member entering PrepareToMove (8000),
    /// or Takeoff (1000) for an airplane in Idle (`u+0x1e8`'s id 5000). Replacing is
    /// `AdvanceGoalQueue(0)`, `ClearGoalQueue(0)`, `PushUnitGoal` (005dccee..005dcd03): the
    /// goal behind the head is activated before it is thrown away, so a citizen's next
    /// gather or an explorer's next place makes its draws and path request.
    pub(crate) fn send_member(
        &mut self,
        player: u8,
        index: u32,
        (point, facing): ([f32; 3], crate::behavior::Facing),
        (queued, pace): (bool, u16),
        made: Made,
    ) {
        let unit = self.units()[crate::map::index(index)];
        let appends = queued && unit.action != 0 && unit.goal.is_some();
        if !appends {
            // A new order ends the member's errand with a transport and sets its pace.
            self.drop_errand(player, unit.id);
            self.set_pace(player, unit.id, pace);
        }
        let tile = goal_tile(self.map(), point);
        if unit.action == 0 {
            self.order_move_queued(player, unit.id, tile, queued);
            return;
        }
        let exact = Point::exact(point[0], point[1], point[2]);
        let target = Target::Location { x: tile.0, y: tile.1, point: exact, facing };
        if !appends {
            self.advance_and_activate(index);
        }
        // The action is read after the advance (005dcd2b).
        let unit = self.units()[crate::map::index(index)];
        if self.give_order(index, Goal { target, player: made.player, attempts: 0 }, queued) {
            self.mark_fresh(index, target, made.capped);
            let airplane = self.class_of(&unit).unit_class == AIRPLANE;
            let next = if airplane && unit.action == action::IDLE {
                crate::behavior::aircraft::flight::TAKEOFF
            } else {
                action::PREPARE_TO_MOVE
            };
            self.enter(index, next);
        }
        let now = self.units()[crate::map::index(index)];
        assert!(!now.alive || now.goal.is_some(), "the member holds a goal");
        assert!(appends || now.queued.is_empty(), "a fresh order stands alone");
    }

    /// A fresh member goal's two marks (005dc945 and the constructor's last argument): routed
    /// (`+0x1d`, `Goal::routed`), with no auto waypoints, and
    /// its path mode 1 ([`crate::units::Unit::capped`]) when `capped`, else 0 (no cap).
    pub(crate) fn mark_fresh(&mut self, index: u32, target: Target, capped: bool) {
        let unit = self.unit_mut(index);
        assert!(unit.goal.target == target, "the goal just given");
        unit.goal.mark_routed();
        unit.chain.routed = Some(crate::routes::route_key(&target));
        unit.chain.behind = false;
        unit.chain.clear_waypoints();
        unit.capped = if capped { target.point_words() } else { None };
        assert!(unit.chain.routed(&target), "routed");
        assert!(!capped || unit.capped.is_some(), "a group goal's point is exact");
    }
}

/// The lane (`u+0x2dc`) of the member in slot `at` of `count` (005dc748..005dc771): the slot's
/// index loaded as a 64-bit integer, divided by the count stored as an `f32` (`fild qword`,
/// `fst dword` at 005dbd42), times 4.0 (`DAT_00825988`), truncated (`_ftol`).
#[allow(clippy::cast_precision_loss, reason = "a bounded group")]
pub(crate) fn lane(at: usize, count: usize) -> u8 {
    assert!(at < count && count <= MEMBERS_MAX, "a slot of the group");
    let count = count as f32;
    let lane = (X87::load_double(at as f64) / count * 4.0).truncate();
    assert!((0..4).contains(&lane), "below the count, so below 4");
    u8::try_from(lane).expect("checked")
}

/// `_ftol`: truncation toward 0, and the integer indefinite (`0x80000000`) out of range.
fn ftol(value: f32) -> i32 {
    let limit = 2_147_483_648.0f32;
    let inside = (-limit..limit).contains(&value);
    #[allow(clippy::cast_possible_truncation, reason = "in range")]
    let integer = if inside { value as i32 } else { i32::MIN };
    #[allow(clippy::cast_precision_loss, reason = "a magnitude compared")]
    let toward = (integer as f32).abs() <= value.abs();
    assert!(!inside || toward, "toward 0");
    assert!(inside || integer == i32::MIN, "the integer indefinite");
    integer
}

/// A moved point and its tile.
pub(crate) type Moved = ((f32, f32), (u32, u32));

/// The edge tile of the `size`-square footprint at `corner` nearest `mover`
/// (`NearestFootprintTile_0061680d`): from the corner at the corner's integer squared distance
/// (`FUN_00545a2a`), each edge tile column by column, a strictly nearer one taking it; the
/// interior of each middle column is skipped.
pub(crate) fn nearest_footprint_tile(
    mover: (u32, u32),
    corner: (u32, u32),
    size: u32,
) -> (u32, u32) {
    let squared = |(x, y): (u32, u32)| {
        let (dx, dy) = (i64::from(mover.0) - i64::from(x), i64::from(mover.1) - i64::from(y));
        dx * dx + dy * dy
    };
    let (mut best, mut near) = (squared(corner), corner);
    for x in corner.0..corner.0 + size {
        let mut y = corner.1;
        while y < corner.1 + size {
            if squared((x, y)) < best {
                (best, near) = (squared((x, y)), (x, y));
            }
            if corner.0 < x && x < corner.0 + size - 1 {
                y += size - 2;
            }
            y += 1;
        }
    }
    assert!(near.0 >= corner.0 && near.0 < corner.0 + size.max(1), "on the footprint");
    assert!(near.1 >= corner.1 && near.1 < corner.1 + size.max(1), "on the footprint");
    near
}

/// The key along the move of a point `(x, y)` (005dc02d..005dc0b9): `|y·a + x·b|` stored, plus
/// `|y·(0.1·b) + (−0.1·a)·x|` stored, the sum stored.
fn key((a, b, along, across): (f32, f32, f32, f32), x: f32, y: f32) -> f32 {
    let first = (X87::load(y) * a + X87::load(x) * b).abs().store();
    let second = (X87::load(y) * along + X87::load(across) * x).abs().store();
    let key = (X87::load(second) + first).store();
    assert!(first >= 0.0 || first.is_nan(), "an absolute value");
    assert!(second >= 0.0 || second.is_nan(), "an absolute value");
    key
}

/// The tile a plain goal at `point` plans to: the one its floors name while they lie on the
/// grid (a corner outside the diamond comes to the map with the path request), else the map's
/// tile nearest that one, as the request brings a goal onto the map
/// (`SnapPointToMapTile_004a668a`). Not each coordinate held to the grid by itself: from a goal
/// past one side alone the nearest tile lies along the diagonal.
pub(crate) fn goal_tile(map: &rts_engine::map::Map<'_>, point: [f32; 3]) -> (u16, u16) {
    let side = map.side();
    let floor = crate::closest_tile::floor;
    let at = (floor(point[0]), floor(point[1]));
    let grid = 0..i64::from(side);
    let tile = if grid.contains(&at.0) && grid.contains(&at.1) {
        at
    } else {
        let held = |v: i64| v.clamp(0, i64::from(side) - 1);
        crate::closest_tile::snapped(map, at)
            .map_or((held(at.0), held(at.1)), |(x, y)| (x.into(), y.into()))
    };
    assert!(grid.contains(&tile.0) && grid.contains(&tile.1), "on the grid");
    assert!(side <= rts_engine::map::SIDE_MAX, "a map's side");
    let short = |v: i64| u16::try_from(v).expect("a side below 65536");
    (short(tile.0), short(tile.1))
}

/// The pace of a group keeping formation speed, in hundredths of a tile a second, as
/// [`crate::formation::group_pace`] rounds it; 0 for a group that cannot move.
pub(crate) fn pace_of(speed: f32) -> u16 {
    if speed.is_nan() || speed <= 0.0 {
        return 0;
    }
    assert!(speed > 0.0, "a group that moves");
    let pace = crate::scalar::ceiling((speed * 100.0).clamp(1.0, 65_535.0));
    assert!((1..=65_535).contains(&pace), "a pace in range");
    assert!(speed > 0.0, "a moving group's pace");
    u16::try_from(pace).expect("clamped")
}

/// `Point2DSquaredDistance_005e045c` of `this` from `other`: `(Δy² + Δx²)` on the stack.
fn squared_2d(this: (f32, f32), other: (f32, f32)) -> X87 {
    let (dy, dx) = (X87::load(this.1) - other.1, X87::load(this.0) - other.0);
    let squared = dy * dy + dx * dx;
    assert!(squared.double() >= 0.0 || squared.double().is_nan(), "a square");
    assert!(this.0.is_finite() || this.0.is_nan() || this.0.is_infinite(), "a float");
    squared
}

/// The members' box's point nearest `point` (`FUN_005dfafc`): the corner nearest it
/// (`FUN_005dfdd8`), the point toward it along each of the corner's two edges
/// ([`toward_edge`]), and the second unless the first is strictly nearer. Inside the box this
/// is still a point on an edge's line, which only the containment test makes moot.
fn nearest_on_box(bounds: [f32; 4], point: (f32, f32)) -> (f32, f32) {
    let (corner, first, second) = nearest_corner(bounds, point);
    let along_first = toward_edge(point, corner, first);
    let near_first = squared_2d(along_first, point).store();
    let along_second = toward_edge(point, corner, second);
    let nearest =
        if squared_2d(along_second, point) > near_first { along_first } else { along_second };
    assert!(bounds[1] <= bounds[2] && bounds[3] <= bounds[0], "a box");
    assert!(nearest == along_first || nearest == along_second, "one of the two");
    nearest
}

/// `FUN_005dfdd8` on the box (top, left, right, bottom): the corner nearest `point` and its
/// two neighbours, from (left, bottom) on, a corner strictly nearer than the best stored
/// taking it (the last's distance is not stored, as nothing follows).
fn nearest_corner(bounds: [f32; 4], point: (f32, f32)) -> ((f32, f32), (f32, f32), (f32, f32)) {
    let [top, left, right, bottom] = bounds;
    let squared = |corner: (f32, f32)| squared_2d(point, corner);
    let mut found = ((left, bottom), (left, top), (right, bottom));
    let mut best = squared(found.0).store();
    // The other three in turn, each with its two neighbours.
    let others = [
        ((left, top), (right, top), (left, bottom)),
        ((right, bottom), (left, bottom), (right, top)),
        ((right, top), (left, top), (right, bottom)),
    ];
    for other in others {
        let distance = squared(other.0);
        if distance < best {
            best = distance.store();
            found = other;
        }
    }
    assert!(found.0.0 == left || found.0.0 == right, "a corner");
    assert!(found.0.1 == top || found.0.1 == bottom, "a corner");
    found
}

/// The point toward `point` along the edge from `from` to `to` (`FUN_005dffe3`, read in the
/// disassembly): `point` itself when it is either end, `from` when the ends meet; otherwise
/// the cosine between the normalized `point − from` and `to − from` (`GEVector::Normalize`,
/// their heights 0, summed z, y, x), and when it is not below 0, `from` plus the edge's
/// direction times `|point − from|` (a double root) times that cosine stored, unclamped
/// (`FUN_005e04d1`); when it is below 0 (or unordered), the nearer end, `from` unless `to` is
/// strictly nearer.
fn toward_edge(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
    if point == from || point == to {
        return point;
    }
    if from == to {
        return from;
    }
    let difference = |a: (f32, f32), b: (f32, f32)| {
        ((X87::load(a.0) - b.0).store(), (X87::load(a.1) - b.1).store())
    };
    let (ux, uy) = {
        let (x, y) = difference(point, from);
        crate::turrets::normalized(x, y)
    };
    let (vx, vy) = {
        let (x, y) = difference(to, from);
        crate::turrets::normalized(x, y)
    };
    let cosine = (X87::load(0.0) * 0.0 + X87::load(vy) * uy) + X87::load(vx) * ux;
    let toward = if cosine >= 0.0 {
        let cosine = cosine.store();
        // `FUN_005e0c51`: `(Δx² + Δy²)` of `from − point` as a double, its root.
        let (dy, dx) = (X87::load(from.1) - point.1, X87::load(from.0) - point.0);
        let length = X87::load_double((dx * dx + dy * dy).double()).sqrt();
        let scaled = length * cosine;
        ((X87::load(vx) * scaled + from.0).store(), (X87::load(vy) * scaled + from.1).store())
    } else {
        let near_from = squared_2d(point, from).store();
        if squared_2d(point, to) > near_from { from } else { to }
    };
    assert!(from != to, "an edge");
    assert!(point != from && point != to, "off its ends");
    toward
}

/// `GETransformation::Apply` of vector `v` by `SetOrientationYPR(yaw, 0, 0)`'s rows (c, −s, 0),
/// (s, c, 0), (0, 0, 1), each row's sum in the order the code adds it and stored.
fn apply(yaw: f32, v: [f32; 3]) -> [f32; 3] {
    let (c, s) = (crate::scalar::cos(yaw), crate::scalar::sin(yaw));
    let [x, y, z] = v.map(X87::load);
    let turned = [
        ((z * 0.0 + y * -s) + x * c).store(),
        ((x * s + z * 0.0) + y * c).store(),
        ((x * 0.0 + z * 1.0) + y * 0.0).store(),
    ];
    assert!(turned.iter().all(|t| t.is_finite()), "a finite vector");
    assert!(c.abs() <= 1.0 && s.abs() <= 1.0, "table values");
    turned
}

/// `GETransformation::Apply` of `(lateral, depth, 0)` by `SetOrientationYPR(yaw, 0, 0)`, added
/// to `centre`, each sum stored (`EEFLine::LayoutPositions` 004d7b3b..004d7b67).
fn turned(centre: [f32; 3], yaw: f32, offset: (f32, f32)) -> [f32; 3] {
    let [x, y, z] = apply(yaw, [offset.0, offset.1, 0.0]);
    let point = [centre[0] + x, centre[1] + y, centre[2] + z];
    assert!(point.iter().all(|v| v.is_finite()), "a finite slot");
    assert!(z == 0.0, "level");
    point
}

/// `GE3DPoint::operator+=`: each component's sum stored.
fn add(point: &mut [f32; 3], step: [f32; 3]) {
    for (value, by) in point.iter_mut().zip(step) {
        *value += by;
    }
    assert!(point.iter().all(|v| v.is_finite()), "a finite point");
}

/// A wedge's arms and block depth as its constructor leaves them (`FUN_004d7f8c`, read in the
/// disassembly; formation 4 by `FUN_004d7897`: spacing 1, angle π/4, 21 a block; 5 by
/// `FUN_004d7e95`: 1, 1.3962634): the depth `+0x7c` is the block's half width `n · s · 0.5`
/// stored, or, when lower, `s / UMTan(a / 2)` (`UMTan`: `UMCos(π/2 − x) / UMCos(x)` on the
/// stack); the left arm `+0x60` is `(−sin, −cos)` and the right `+0x6c` `(sin, −cos)` of the
/// half angle times the spacing, each stored.
fn wedge_shape(formation: u8) -> ([f32; 2], [f32; 2], f32, usize) {
    let (spacing, angle, block) = match formation {
        4 => (1.0f32, f32::from_bits(0x3f49_0fdb), 21usize),
        _ => (1.0f32, f32::from_bits(0x3fb2_b8c3), 21usize),
    };
    #[allow(clippy::cast_precision_loss, reason = "a block of 21")]
    let mut depth = (X87::load(block as f32) * spacing * 0.5).store();
    let half = (X87::load(angle) * 0.5).store();
    if angle != 0.0 {
        let tangent = X87::load(crate::scalar::sin(half)) / crate::scalar::cos(half);
        let across = X87::load(spacing) / tangent;
        if across < depth {
            depth = across.store();
        }
    }
    let side = (X87::load(crate::scalar::sin(half)) * spacing).store();
    let back = (-(X87::load(crate::scalar::cos(half)) * spacing)).store();
    assert!(depth > 0.0 && side > 0.0, "a wedge with room");
    assert!(back < 0.0, "the arms trail behind the tip");
    ([-side, back], [side, back], depth, block)
}

/// `EEFWedge::LayoutPositions` (004d8079, read from the code): the arms scaled by the largest
/// outer sphere and turned by the facing; each block of `n` starts with its tip at the centre,
/// which after the first block steps back by the sphere times the depth (turned, then added);
/// then pairs, left then right, each arm's point stepping out by its turned arm from the tip,
/// member `i` in slot `i`. The arms are the formation object's (`arms`: left x, y, right x,
/// y), scaled in place and divided back at the end, each stored, so they last to the next
/// layout as the original leaves them. With no sphere (all members' 0) the original divides
/// 0 by 0 and its arms become NaN; the port keeps them. The shipped data cannot reach it: of
/// the 724 `dbobjects` records, those with a top speed and an outer sphere of 0 are the
/// projectiles (unit class 9) and the Furies' bomb (11), which are of no movement kind and join
/// no move's group (`notes/movement.md` 4.1.11).
fn wedge(
    formation: u8,
    (centre, yaw): ([f32; 3], f32),
    largest: f32,
    arms: &mut [f32; 4],
    out: &mut [Slot],
) {
    let (_, _, depth, block) = wedge_shape(formation);
    let kept = *arms;
    for arm in arms.iter_mut() {
        *arm = (X87::load(*arm) * largest).store();
    }
    let (left_step, right_step) =
        (apply(yaw, [arms[0], arms[1], 0.0]), apply(yaw, [arms[2], arms[3], 0.0]));
    if largest == 0.0 {
        *arms = kept;
    } else {
        for arm in arms.iter_mut() {
            *arm = (X87::load(*arm) / largest).store();
        }
    }
    let back = apply(yaw, [0.0, (-(X87::load(largest) * depth)).store(), 0.0]);
    let (mut tip, mut left_at, mut right_at) = (centre, centre, centre);
    let count = out.len();
    let mut i = 0;
    while i < count {
        if i % block == 0 {
            if i != 0 {
                add(&mut tip, back);
            }
            out[i] = Slot { point: tip, facing: yaw, member: Some(i) };
            (left_at, right_at) = (tip, tip);
        } else {
            add(&mut left_at, left_step);
            add(&mut right_at, right_step);
            out[i] = Slot { point: left_at, facing: yaw, member: Some(i) };
            if i + 1 < count {
                i += 1;
                out[i] = Slot { point: right_at, facing: yaw, member: Some(i) };
            }
        }
        i += 1;
    }
    assert!(matches!(formation, 4 | 5), "a wedge");
    assert!(out.iter().enumerate().all(|(k, s)| s.member == Some(k)), "member i in slot i");
}

/// `EEFLine::LayoutPositions` (004d79d9): member `i` in column `i mod width` at the table's
/// offset times the largest outer sphere, plus the stagger on even rows; rows `r` back by
/// `r · spacing · largest` (one product chain, stored), a row skipped after every `gap`.
fn line(formation: u8, (centre, yaw): ([f32; 3], f32), largest: f32, out: &mut [Slot]) {
    let (spacing, stagger, width, gap) = line_shape(formation);
    let table = lateral_table(spacing, width);
    let (mut row, mut depth) = (1usize, 0u32);
    for (i, slot) in out.iter_mut().enumerate() {
        let column = i % width;
        let mut lateral = X87::load(largest) * table[column];
        if row % 2 != 1 {
            lateral = lateral + stagger;
        }
        #[allow(clippy::cast_precision_loss, reason = "a bounded group")]
        let back = (-(X87::load(depth as f32) * spacing * largest)).store();
        let point = turned(centre, yaw, (lateral.store(), back));
        *slot = Slot { point, facing: yaw, member: Some(i) };
        if column == width - 1 {
            row += 1;
            depth += 1;
            if gap != 0 && row % gap == 0 {
                row += 1;
                depth += 1;
            }
        }
    }
    assert!(out.iter().enumerate().all(|(i, s)| s.member == Some(i)), "member i in slot i");
    assert!(largest >= 0.0, "a sphere");
}

/// The circles (6, 7, `EEFCircle::LayoutPositions` 004d7235, as `crate::stalking::circle`):
/// the ring from the last member, the largest sphere from 0.5, the least radius 0.5. Each member
/// of formation 6 faces the centre and each of 7 away from it (`+0x70` 1 and 2,
/// `FUN_0062d528` at 004d744e), whatever the move's facing; a lone member stands at the centre
/// facing 0.
fn circle(formation: u8, centre: [f32; 3], largest: f32, out: &mut [Slot]) {
    let count = out.len();
    let mut points = [[0.0f32; 3]; MEMBERS_MAX];
    let largest = if largest > 0.5 { largest } else { 0.5 };
    let placed = crate::stalking::circle(centre, (count, largest, 0.5), &mut points[..count]);
    for (k, point) in placed.iter().enumerate() {
        let (from, to) = if formation == 6 { (*point, centre) } else { (centre, *point) };
        let facing =
            if count < 2 { 0.0 } else { crate::scalar::atan2(-(to[0] - from[0]), to[1] - from[1]) };
        out[k] = Slot { point: *point, facing, member: Some(count - 1 - k) };
    }
    assert_eq!(placed.len(), count, "a point a member");
    assert!(matches!(formation, 6 | 7), "a circle");
    assert!(count <= MEMBERS_MAX, "a bounded group");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::Order;

    /// The line's table, read from `EEFLine::EEFLine_004d78e8`: an odd row's middle first, then
    /// left and right outward; an even row from half a spacing out.
    #[test]
    fn rows_fill_from_the_middle_out() {
        assert_eq!(lateral_table(1.0, 5)[..5], [0.0, -1.0, 1.0, -2.0, 2.0]);
        assert_eq!(lateral_table(1.0, 10), [-0.5, 0.5, -1.5, 1.5, -2.5, 2.5, -3.5, 3.5, -4.5, 4.5]);
        assert_eq!(lateral_table(1.5, 5)[..5], [0.0, -1.5, 1.5, -3.0, 3.0]);
    }

    /// The short line facing 0: member 0 on the goal, the first row along x, the sixth member
    /// a row back (−y), and after the sixth row a skipped one; heights are the goal's.
    #[test]
    fn a_short_line_steps_back_and_skips_a_row() {
        let mut out = [Slot::default(); 31];
        line(0, ([10.5, 20.5, 0.25], 0.0), 1.0, &mut out);
        assert_eq!(out[0].point, [10.5, 20.5, 0.25]);
        assert_eq!(out[1].point, [9.5, 20.5, 0.25]);
        assert_eq!(out[4].point, [12.5, 20.5, 0.25]);
        assert_eq!(out[5].point, [10.5, 19.5, 0.25]);
        // Rows 1 to 5 hold members 0 to 24; the row counter skips 6, so row 7 is 6 back.
        assert_eq!(out[25].point[1], 14.5);
        assert_eq!(out[30].point[1], 13.5);
    }

    /// Every line's rows (`EEFLine::LayoutPositions` 004d79d9 with period 6 from each
    /// constructor): a row's first member stands `depth · spacing` back, where the depth skips
    /// one after every fifth row, and rows whose counter (from 1, skipping 6, 12, ...) is even
    /// are shifted by the stagger. Facing 0, so depth is −y and lateral is x.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn every_line_skips_a_row_after_five() {
        // Formation, members a row, spacing, stagger.
        for (formation, width, spacing, stagger) in
            [(0u8, 5usize, 1.0f32, 0.0f32), (1, 10, 1.0, 0.0), (2, 5, 2.0, 0.0), (3, 5, 1.5, 0.75)]
        {
            let mut out = [Slot::default(); MEMBERS_MAX];
            line(formation, ([0.0, 0.0, 0.0], 0.0), 1.0, &mut out);
            // Rows 0 to 11 stand at depths 0..4, 6..10, 12, 13: one skipped after each five.
            let depths = [0.0f32, 1.0, 2.0, 3.0, 4.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0, 13.0];
            // The counter of rows 0 to 11: 1..5, 7..11, 13, 14.
            let counters = [1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 13, 14];
            for (row, (&depth, &counter)) in depths.iter().zip(&counters).enumerate() {
                if (row + 1) * width > MEMBERS_MAX {
                    break;
                }
                let first = out[row * width].point;
                assert_eq!(first[1], -(depth * spacing), "line {formation} row {row}");
                let shift = if counter % 2 == 1 { 0.0 } else { stagger };
                let table = lateral_table(spacing, width);
                assert_eq!(first[0], table[0] + shift, "line {formation} row {row}");
            }
        }
    }

    /// The deep wedge (formation 4, `EEFWedge::LayoutPositions` 004d8079 on `FUN_004d7f8c`'s
    /// shape) facing 0 with a sphere of 1: the tip on the goal, then pairs left and right along
    /// the arms `(∓sin π/8, −cos π/8)`, each a further step out from the last; member 21 starts
    /// the next block 1/tan(π/8) back. The shallow wedge's arms spread wider.
    #[test]
    fn a_wedge_trails_its_arms_from_the_tip() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let mut out = [Slot::default(); 24];
        let (left, right, _, _) = wedge_shape(4);
        let mut arms = [left[0], left[1], right[0], right[1]];
        wedge(4, ([10.0, 20.0, 0.5], 0.0), 1.0, &mut arms, &mut out);
        assert_eq!(arms, [left[0], left[1], right[0], right[1]], "a sphere of 1 leaves them");
        assert_eq!(out[0].point, [10.0, 20.0, 0.5], "the tip on the goal");
        let (side, back) = (0.382_683_4f32, 0.923_879_5f32);
        assert!(near(out[1].point[0], 10.0 - side) && near(out[1].point[1], 20.0 - back));
        assert!(near(out[2].point[0], 10.0 + side) && near(out[2].point[1], 20.0 - back));
        let step = [out[1].point[0] - 10.0, out[1].point[1] - 20.0];
        assert_eq!(out[3].point[0], out[1].point[0] + step[0], "one more step, added");
        assert_eq!(out[3].point[1], out[1].point[1] + step[1]);
        assert!(near(out[21].point[1], 20.0 - 2.414_213_6) && out[21].point[0] == 10.0);
        assert!(out.iter().all(|s| s.point[2] == 0.5), "level at the goal's height");
        let (left, right, depth, block) = wedge_shape(5);
        assert_eq!(block, 21);
        assert!(left[0] < -0.6 && right[0] > 0.6 && left[1] == right[1], "a shallow spread");
        assert!(near(depth, 1.0 / 0.839_099_6), "1 / tan(0.698)");
    }

    /// Three fighters in a row ordered far up the map: nothing happens until the last member's
    /// command; then each walks to its own slot of a short line round the goal (5.5, 8.5) facing
    /// 0, the three slots shared out, and the group's acknowledgement draws once. Another
    /// player's units are not moved and draw nothing.
    #[test]
    fn a_move_sends_each_member_to_its_own_slot() {
        let mut fixture = crate::world::tests::Fixture::new();
        // A whole tile a member, so each slot falls in its own tile.
        fixture.classes[1].outer_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        let ids = [4.5f32, 5.5, 6.5].map(|x| world.spawn(0, 1, x, 6.5, None).unwrap());
        let point = (5.5f32.to_bits(), 8.5f32.to_bits(), 0);
        let state = world.random.state();
        world.order_group_member(0, ids[0], point, FIRST);
        world.order_group_member(0, ids[1], point, 0u8);
        assert_eq!(world.random.state(), state, "the move waits for its last member");
        world.order_group_member(0, ids[2], point, LAST);
        assert_ne!(world.random.state(), state, "one draw for the group");
        let mut tiles = ids.map(|id| match world.unit(id).unwrap().order {
            Order::Move { goal } => goal,
            _ => panic!("a move"),
        });
        tiles.sort_unstable();
        assert_eq!(tiles, [(4, 8), (5, 8), (6, 8)], "a slot each");
        let state = world.random.state();
        world.order_group_member(1, ids[0], point, FIRST | LAST);
        assert_eq!(world.random.state(), state, "not the player's: no group, no draw");
    }

    /// A move onto a building's tile goes to the centre of the building's edge tile nearest the
    /// mover (Execute's loop, `NearestFootprintTile_0061680d`): a town center over tiles 6..9 by
    /// 5..8, a fighter at (2, 6), the move to (7.5, 6.5) aims at (6, 6). The edge walk skips the
    /// middle columns' interior.
    #[test]
    fn a_move_onto_a_building_goes_to_its_nearest_edge_tile() {
        assert_eq!(nearest_footprint_tile((2, 6), (6, 5), 3), (6, 6));
        assert_eq!(nearest_footprint_tile((7, 2), (6, 5), 3), (7, 5));
        assert_eq!(nearest_footprint_tile((7, 6), (6, 5), 3), (6, 6), "the centre is not walked");
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[4].blocks = true;
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(3);
        let fighter = world.spawn(0, 1, 2.5, 6.5, None).unwrap();
        world.spawn(0, 4, 7.5, 6.5, None).unwrap();
        let point = (7.5f32.to_bits(), 6.5f32.to_bits(), 0);
        world.order_group_member(0, fighter, point, FIRST | LAST);
        let goal = match world.unit(fighter).unwrap().order {
            Order::Move { goal } => goal,
            other => panic!("a move: {other:?}"),
        };
        assert_eq!(goal, (6, 6), "the edge tile nearest the fighter");
    }

    /// A fresh member goal is marked routed and keeps path mode 1 (`IssueMoveGoals_005db641`
    /// 005dc945, `FUN_00614d47`'s last argument), which PrepareToMove (006222a8) reads: a
    /// scripted fighter group-moved across a wall of deep water open only to the south asks for
    /// no sub-sector route of its own (its slot goal is marked routed), and its first full
    /// search is capped at 15 expansions; the cap is spent. The group's route
    /// (`crate::cluster_paths`) then puts its waypoints in front, the slot goal waiting as
    /// their order. The plain move from the same place takes a route of its own.
    #[test]
    fn a_group_move_asks_no_route_and_caps_its_first_search() {
        use crate::map::TILE_CLASS_DEEP_WATER;
        let walled = |fixture: &mut crate::world::tests::Fixture| {
            let mut sized = crate::world::tests::Fixture::sized(32);
            sized.classes[1] = fixture.classes[1];
            sized.classes[1].passes[usize::from(TILE_CLASS_DEEP_WATER)] = false;
            sized.classes[1].maximum_velocity = 4.0;
            *fixture = sized;
        };
        let wall = |world: &mut World<'_>| {
            for y in 2..62 {
                if y != 37 && world.map().tile(32, y).is_some() {
                    assert!(world.map_mut().set_class(32, y, TILE_CLASS_DEEP_WATER));
                }
            }
            world.analyze_map();
        };
        crate::behavior::tests::with_script_and(0, walled, |world| {
            wall(world);
            let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let point = (44.5f32.to_bits(), 30.5f32.to_bits(), 0);
            world.order_group_member(1, fighter, point, FIRST | LAST);
            let unit = *world.unit(fighter).unwrap();
            let order = unit.chain.order.target;
            let Target::Location { x, y, point, .. } = order else { panic!("a move") };
            assert_eq!((x, y), (44, 30), "the move's own goal waits behind the waypoints");
            assert_eq!(point.at((x, y)), (44.5, 30.5), "at the slot's exact point");
            assert!(unit.chain.head(&unit.goal).is_some(), "the group's waypoints lead");
            assert!(unit.chain.routed(&order), "marked routed");
            assert_eq!(unit.capped, None, "the cap spent on the first request");
            assert_eq!(world.paths().fixed_cap, None, "only for that request");
        });
        crate::behavior::tests::with_script_and(0, walled, |world| {
            wall(world);
            let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let action = Action::Move { unit: fighter, goal: (44, 30) };
            let command = crate::command::Command { tick: 0, player: 1, sequence: 0, action };
            world.submit(command).unwrap();
            world.step();
            let unit = *world.unit(fighter).unwrap();
            assert!(unit.chain.count > 0, "the plain move is routed");
            assert_ne!(unit.goal.target, Target::location(44, 30), "an auto waypoint leads");
        });
    }

    /// The move's facing byte (18) is the template goal's `+0x31`, which IssueMoveGoals copies
    /// into every member's location goal: with [`FACING_REQUIRED`] the member's goal requires
    /// the formation's facing (the move's yaw), without it the facing is the same but not
    /// required.
    #[test]
    fn a_move_with_its_facing_byte_requires_the_facing() {
        for (settings, required) in [(FACING_REQUIRED, true), (0, false)] {
            crate::behavior::tests::with_script_and(
                0,
                |_| {},
                |world| {
                    let fighter = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                    let yaw = 1.25f32;
                    let point = (6.5f32.to_bits(), 6.5f32.to_bits(), yaw.to_bits());
                    let marks = u16::from(FIRST | LAST);
                    world.order_group_member(1, fighter, point, settings | marks);
                    let unit = *world.unit(fighter).unwrap();
                    let Target::Location { facing, .. } = unit.goal.target else {
                        panic!("a move")
                    };
                    assert_eq!(
                        facing,
                        crate::behavior::Facing::new(yaw, required),
                        "{settings:#x}"
                    );
                },
            );
        }
    }

    /// The return to base (0x90) is carried as members: the base and Shift's flag, each
    /// member's plain order coming back, and no other flag.
    #[test]
    fn a_return_to_base_is_a_member_with_its_shift_flag() {
        let plain = Action::ReturnToBase { unit: 7, airport: 9 };
        let queued = Action::Queue { unit: 7, order: Queued::ReturnToBase { airport: 9 } };
        for (action, b) in [(plain, 0), (queued, 1)] {
            let sent = member_of(action, FIRST | LAST);
            let expected = Action::Member { order: RETURN_TO_BASE, unit: 7, a: 9, b, marks: 0x60 };
            assert_eq!(sent, Some(expected), "{action:?}");
            assert_eq!(member(RETURN_TO_BASE, 7, (9, b)), Some(action), "the inverse");
        }
        assert_eq!(member(RETURN_TO_BASE, 7, (9, 2)), None, "a flag is 0 or 1");
        assert_eq!(FIRST | LAST, 0x60, "the marks");
    }

    /// The move's no-engage byte (17) at 0 is [`ENGAGE`], the template goal's `+0x30` clear,
    /// which IssueMoveGoals copies into every member's location goal (005dc8c8) and a held
    /// airplane's launch goals: the member's goal carries it, a plain move's does not.
    #[test]
    fn a_move_with_no_engage_clear_lets_its_members_fight() {
        for (settings, engage) in [(ENGAGE, true), (0, false)] {
            crate::behavior::tests::with_script_and(
                0,
                |_| {},
                |world| {
                    let fighter = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                    let point = (6.5f32.to_bits(), 6.5f32.to_bits(), 0.5f32.to_bits());
                    let marks = u16::from(FIRST | LAST);
                    world.order_group_member(1, fighter, point, settings | marks);
                    let unit = *world.unit(fighter).unwrap();
                    let Target::Location { facing, .. } = unit.goal.target else {
                        panic!("a move")
                    };
                    assert_eq!(facing.engage, engage, "{settings:#x}");
                    assert!(!facing.required, "the facing byte is its own");
                },
            );
        }
    }

    /// A shifted move (005dc955) puts each member with no goal of its own on the list its
    /// group's route is asked for, not on the list that leaves the group (`ebp-0x114`, only
    /// the Airports, 005dccc5), so a shifted move of idle members keeps its group and draws
    /// once, as the same move unshifted does. Each member goes.
    #[test]
    fn a_shifted_move_of_idle_members_draws_once() {
        for (settings, draws) in [(QUEUED, true), (0, true)] {
            let mut fixture = crate::world::tests::Fixture::new();
            let mut world = fixture.world(3);
            let ids = [4.5f32, 5.5].map(|x| world.spawn(0, 1, x, 6.5, None).unwrap());
            let point = (5.5f32.to_bits(), 8.5f32.to_bits(), 0);
            let state = world.random.state();
            world.order_group_member(0, ids[0], point, FIRST | settings);
            world.order_group_member(0, ids[1], point, LAST | settings);
            assert_eq!(world.random.state() != state, draws, "settings {settings:#x}");
            for id in ids {
                assert!(matches!(world.unit(id).unwrap().order, Order::Move { .. }), "moved");
            }
        }
    }

    /// An Airport's goals (005dcaa8): its three commands (`Unit::sorties`) take the slot's
    /// exact point; shifted, the commands it holds stay. A carrier's goal on land (unit kind
    /// 15, 005dc969) is its planes' (the first command) and the carrier stays where it is.
    #[test]
    fn an_airport_and_a_carrier_take_the_move_as_commands() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.send_airport(index, [5.25, 8.75, 0.0], false);
        let sorties = world.unit(id).unwrap().sorties;
        let Target::Location { x, y, point, .. } = sorties[2].target else { panic!("a location") };
        assert_eq!(((x, y), point.at((x, y))), ((5, 8), (5.25, 8.75)), "the slot's point");
        assert!(sorties.iter().all(|s| *s == sorties[0]), "all three");
        world.send_airport(index, [2.5, 2.5, 0.0], true);
        assert_eq!(world.unit(id).unwrap().sorties, sorties, "shifted: the held ones stay");
        let carrier = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let at = world.index_of(carrier).unwrap();
        world.send_carrier(
            0,
            at,
            ([5.5, 8.5, 0.0], crate::behavior::Facing::NONE),
            (false, 0),
            Made::of_move(0),
        );
        let unit = *world.unit(carrier).unwrap();
        assert!(unit.sorties[0].is_some(), "the planes' goal");
        assert!(matches!(unit.order, Order::Idle), "the carrier itself stays");
    }

    /// A move off the diamond (`MapGetTile_004039ac` none) goes to the centre of the tile
    /// `GetClosestTile` gives for its truncated tile's centre; a point a little below 0
    /// truncates to tile 0 and, on the map there, is kept as it is.
    #[test]
    fn a_move_off_the_map_goes_to_its_closest_tile() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let fighter = world.spawn(0, 1, 5.5, 5.5, None).unwrap();
        let (tx, ty) = crate::closest_tile::closest_tile(world.map(), (-2.5, -0.5));
        let expected = (u16::try_from(tx).unwrap(), u16::try_from(ty).unwrap());
        assert!(world.map().tile(u32::from(expected.0), u32::from(expected.1)).is_some());
        let point = ((-3.5f32).to_bits(), (-1.75f32).to_bits(), 0);
        world.order_group_member(0, fighter, point, FIRST | LAST);
        let Order::Move { goal } = world.unit(fighter).unwrap().order else { panic!("a move") };
        assert_eq!(goal, expected, "the closest tile");
        assert_eq!(ftol(-0.5), 0, "toward 0");
        assert_eq!(ftol(3.0e9), i32::MIN, "the integer indefinite");
    }

    /// The wedge's arms last (`EEFWedge::LayoutPositions` 004d8079 scales them in place and
    /// divides them back): for some sphere the round trip leaves them off in the last bit,
    /// and the next move starts from there; a fresh formation (0x78) or another formation
    /// starts from the constructor again.
    #[test]
    fn a_wedge_keeps_its_arms_from_move_to_move() {
        let mut formations = crate::formation_objects::Objects::EMPTY;
        let object = usize::from(formations.take(1, 4, false));
        let made = formations.objects[object].arms;
        let mut out = [Slot::default(); 5];
        let drifting = (1..400).map(|k| k as f32 * 0.0137).find(|&sphere| {
            let mut arms = made;
            wedge(4, ([10.0, 10.0, 0.0], 0.3), sphere, &mut arms, &mut out);
            arms != made
        });
        let sphere = drifting.expect("some sphere drifts the arms");
        let mut arms = formations.objects[object].arms;
        wedge(4, ([10.0, 10.0, 0.0], 0.3), sphere, &mut arms, &mut out);
        formations.objects[object].arms = arms;
        let object = usize::from(formations.take(1, 4, false));
        assert_eq!(formations.objects[object].arms, arms, "kept for the next move");
        assert_ne!(arms, made, "drifted");
        let object = usize::from(formations.take(1, 4, true));
        assert_eq!(formations.objects[object].arms, made, "made anew");
        formations.take(1, 0, false);
        let object = usize::from(formations.take(1, 4, false));
        assert_eq!(formations.objects[object].arms, made, "another formation in between");
    }

    /// The lanes (005dc748):the slot's index over the count, times 4, truncated: four members
    /// take lanes 0 to 3, three take 0, 1 and 2 (2/3 · 4 = 2.67), and a lone member lane 0.
    #[test]
    fn members_take_lanes_by_their_slot() {
        assert_eq!([0, 1, 2, 3].map(|at| lane(at, 4)), [0, 1, 2, 3]);
        assert_eq!([0, 1, 2].map(|at| lane(at, 3)), [0, 1, 2]);
        assert_eq!(lane(0, 1), 0);
        assert_eq!([0, 5, 6, 9].map(|at| lane(at, 10)), [0, 2, 2, 3]);
    }

    /// The box's nearest point (`FUN_005dfafc`) on the box top 4, left 1, right 3, bottom 2:
    /// beside an edge it is the foot on that edge; off a corner the corner (the two edges'
    /// cosines below 0 give their nearer ends); inside, a point on the nearest corner's edge
    /// line. The edge's foot is unclamped: past the far corner it runs on along the edge.
    #[test]
    fn the_box_measures_from_its_nearest_point() {
        let near =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
        let bounds = [4.0, 1.0, 3.0, 2.0];
        assert_eq!(nearest_corner(bounds, (6.0, 3.0)).0, (3.0, 2.0), "a tie keeps the first");
        assert!(near(nearest_on_box(bounds, (6.0, 3.0)), (3.0, 3.0)), "the right edge's foot");
        assert_eq!(nearest_on_box(bounds, (6.0, 8.0)), (3.0, 4.0), "the top right corner");
        assert!(near(nearest_on_box(bounds, (2.0, -5.0)), (2.0, 2.0)), "the bottom edge's foot");
        assert_eq!(nearest_on_box(bounds, (1.0, 2.0)), (1.0, 2.0), "a corner itself");
        let inside = nearest_on_box(bounds, (2.0, 3.5));
        assert!(near(inside, (2.0, 4.0)), "the top edge's foot from inside: {inside:?}");
        // Along the edge from (3, 2) up to (3, 4): a point up and to the right has its foot
        // there; one beyond the far end is not held to the edge.
        assert!(near(toward_edge((5.0, 4.0), (3.0, 2.0), (3.0, 4.0)), (3.0, 4.0)), "the foot");
        assert_eq!(toward_edge((3.0, 9.0), (3.0, 2.0), (3.0, 4.0)), (3.0, 9.0), "past the end");
        assert_eq!(toward_edge((3.0, 0.0), (3.0, 2.0), (3.0, 4.0)), (3.0, 2.0), "behind: an end");
        assert_eq!(squared_2d((3.0, 3.0), (6.0, 3.0)).double(), 9.0);
    }

    /// The four line constructors (`EEFLine` 004d78e8): formation 1 ten abreast at spacing 1,
    /// 2 five at 2, 3 five at 1.5 staggered by 0.75, and any other (0, and the unnamed) five at
    /// 1; every one skips a row after [`LINE_PERIOD`] rows.
    #[test]
    fn the_line_shapes_are_the_four_constructors() {
        assert_eq!(line_shape(1), (1.0, 0.0, 10, LINE_PERIOD));
        assert_eq!(line_shape(2), (2.0, 0.0, 5, LINE_PERIOD));
        assert_eq!(line_shape(3), (1.5, 0.75, 5, LINE_PERIOD));
        assert_eq!(line_shape(0), (1.0, 0.0, 5, LINE_PERIOD));
        assert_eq!(line_shape(200), (1.0, 0.0, 5, LINE_PERIOD));
    }

    /// A line of formation 3 shifts every even row by the stagger; formation 2 spaces its
    /// members twice the largest sphere apart; a line turned a quarter (yaw pi/2) runs along y.
    #[test]
    fn rows_stagger_and_a_turned_line_runs_along_the_other_axis() {
        let mut out = [Slot::default(); 10];
        line(3, ([10.0, 10.0, 0.0], 0.0), 1.0, &mut out);
        assert_eq!(out[0].point[0], 10.0, "an odd row's middle");
        assert_eq!(out[1].point[0], 8.5);
        assert_eq!(out[5].point[0], 10.0 + 0.75, "the second row's middle is shifted");
        assert_eq!(out[5].point[1], 10.0 - 1.5, "a row back at the spacing");
        let mut wide = [Slot::default(); 3];
        line(2, ([10.0, 10.0, 0.0], 0.0), 1.5, &mut wide);
        assert_eq!(
            wide[2].point[0] - wide[0].point[0],
            3.0,
            "the table's 2 times the sphere 1.5, to one side"
        );
        let mut turned_line = [Slot::default(); 3];
        line(1, ([10.0, 10.0, 0.0], core::f32::consts::FRAC_PI_2), 1.0, &mut turned_line);
        assert!((turned_line[1].point[0] - 10.0).abs() < 1e-4, "no longer along x");
        assert!((turned_line[1].point[1] - 10.0).abs() > 0.4, "along y: {:?}", turned_line[1]);
    }

    /// A goal's tile is its point's floor on the grid, off the diamond too; past the grid it is
    /// the map's nearest. The two past the last row are NeoEE's (mixed game 320, tick 5990, a
    /// hero after an animal that ran off a map of 84 rows): sent to (56.5, 84.6) its path ends
    /// on (48, 76), where the row held to 83 alone would lead to (49, 76).
    #[test]
    fn a_goal_past_the_grid_takes_the_map_s_nearest_tile() {
        let mut fixture = crate::world::tests::Fixture::sized(42);
        let world = fixture.world(1);
        let map = world.map();
        assert_eq!(map.side(), 84);
        assert_eq!(goal_tile(map, [48.9, 40.1, 0.0]), (48, 40));
        assert_eq!(goal_tile(map, [56.500_107, 83.167_88, 2.1]), (56, 83), "on the grid");
        assert_eq!(crate::closest_tile::snapped(map, (56, 83)), Some((49, 76)));
        assert_eq!(goal_tile(map, [56.500_107, 84.617_86, 2.1]), (48, 76));
        for point in [[-3.0, -0.1, 0.0], [f32::NAN, 90.0, 0.0], [1.0e9, -1.0e9, 0.0]] {
            let (x, y) = goal_tile(map, point);
            assert!(x < 84 && y < 84, "on the grid: {point:?}");
        }
    }

    /// A group's pace is its speed in hundredths of a tile a second rounded up, at least 1 and
    /// at most 65,535; a group that cannot move (0, negative or not a number) has none.
    #[test]
    fn the_pace_rounds_up_in_hundredths() {
        assert_eq!(pace_of(1.0), 100);
        assert_eq!(pace_of(1.231), 124);
        assert_eq!(pace_of(0.0001), 1, "at least one");
        assert_eq!(pace_of(1.0e9), 65_535, "at most a u16");
        assert_eq!(pace_of(0.0), 0);
        assert_eq!(pace_of(-1.0), 0);
        assert_eq!(pace_of(f32::NAN), 0);
    }

    /// The nearest edge tile ties go to the first found (column by column, a strictly nearer
    /// one wins), and a footprint of one tile is that tile.
    #[test]
    fn the_nearest_edge_tile_breaks_ties_in_walk_order() {
        assert_eq!(nearest_footprint_tile((9, 9), (4, 4), 1), (4, 4));
        // From straight below the middle, the first column's tile is not nearer than the middle's.
        assert_eq!(nearest_footprint_tile((5, 0), (4, 4), 3), (5, 4));
        // Equidistant from two corners: the corner itself, found first, stays.
        assert_eq!(nearest_footprint_tile((3, 7), (4, 4), 3), (4, 6));
    }

    /// The circle gives member `n - 1 - k` the k-th point, so the last member is first, and
    /// every member of the group is placed once; the least group is one member.
    #[test]
    fn a_circle_places_each_member_once_from_the_last() {
        let mut out = [Slot::default(); 6];
        circle(6, [10.0, 10.0, 0.5], 1.0, &mut out);
        let mut members: [usize; 6] = core::array::from_fn(|k| out[k].member.unwrap());
        assert_eq!(members, [5, 4, 3, 2, 1, 0], "from the last member");
        members.sort_unstable();
        assert_eq!(members, [0, 1, 2, 3, 4, 5]);
        assert!(out.iter().all(|s| s.point[2] == 0.5), "at the goal's height");
        let mut one = [Slot::default(); 1];
        circle(7, [4.0, 4.0, 0.0], 0.1, &mut one);
        assert_eq!(one[0].member, Some(0));
        assert_eq!(one[0].facing, 0.0, "a lone member faces 0");
    }

    /// A circle's members face the centre in formation 6 and away from it in 7
    /// (`EEFCircle::LayoutPositions` 004d744e, `+0x70`), and a move copies each slot's facing into
    /// its member's goal (`IssueMoveGoals_005db641`, 005dc8d5), whatever the move's own is.
    #[test]
    fn a_circles_members_face_its_centre_or_away() {
        for (formation, toward) in [(6u8, 1.0f32), (7, -1.0)] {
            let mut out = [Slot::default(); 4];
            circle(formation, [10.0, 10.0, 0.0], 2.0, &mut out);
            for slot in &out {
                // A facing's direction is (-sin, cos).
                let (sin, cos) = (f64::from(slot.facing).sin(), f64::from(slot.facing).cos());
                let (dx, dy) = (10.0 - slot.point[0], 10.0 - slot.point[1]);
                let along = (f64::from(dx) * -sin + f64::from(dy) * cos) * f64::from(toward);
                let length = f64::from(dx).hypot(f64::from(dy));
                assert!((along - length).abs() < 1e-3, "formation {formation}: {slot:?}");
            }
        }
        crate::behavior::tests::with_script_and(
            0,
            |fixture| fixture.classes[1].outer_collision_sphere = 1.0,
            |world| {
                let ids = [3.5f32, 4.5, 5.5].map(|x| world.spawn(1, 1, x, 3.5, None).unwrap());
                let point = (8.5f32.to_bits(), 8.5f32.to_bits(), 1.25f32.to_bits());
                for (at, id) in ids.iter().enumerate() {
                    let mark = [FIRST, 0, LAST][at];
                    let settings = 7 | FACING_REQUIRED | u16::from(mark);
                    world.order_group_member(1, *id, point, settings);
                }
                for id in ids {
                    let Target::Location { point, facing, .. } =
                        world.unit(id).unwrap().goal.target
                    else {
                        panic!("a move")
                    };
                    let Point::Exact { x, y, .. } = point else { panic!("a slot's point") };
                    let (x, y) = (f32::from_bits(x), f32::from_bits(y));
                    let away = crate::scalar::atan2(-(x - 8.5), y - 8.5);
                    assert_eq!(facing, crate::behavior::Facing::new(away, true), "away");
                }
            },
        );
    }
}
