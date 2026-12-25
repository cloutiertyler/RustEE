//! The computer players' transport sub-groups (types 3 and 4, `EECPASGSeaTransport` and
//! `EECPASGAirTransport`; `notes/computer_players.md` 5.2.26): the carriers a land sub-group
//! crosses with, kept as a sub-group of its group with a personnel request of its own, linked
//! both ways (land's `+0x23c`, the transport's `+0x1e8`), and the two machines that run them.
//!
//! - The sea's: `UpdateState` 0044fb92 ([`next`]), `SetState` 0044fa00 ([`enter`]) and its
//!   conditions 004502cd. 0 → 1000 without ships, waiting for the request; 1001 rallies them;
//!   with passengers 2001 moves to the task's location, 8000 boards, 8001 sails, 8002 lets go,
//!   and with nobody to carry 1002 disbands. 9003 shifts a ship beached where nobody can board.
//! - The air's: 004455ef, 00445457 and 004458f1: the same without the rally (1000 → 0) and the
//!   beaching, through 4001.
//! - `FindTransport` (0045656e, from slot 146 0044c1ec): the transport made when a land
//!   sub-group's route crosses water ([`Computers::find_transport`]).
//!
//! The sea request would carry the water area between the crossing's points (00425a1c), but
//! never does: slot 146 reads the points before slot 97 sets them, and planning a route (slot
//! 80, 00446ca1) has cleared the last ones.

use super::attack_group::{EXPIRY_MS, EXPIRY_WINNING_MS};
use super::formation::{Placing, face_leg};
use super::groups::{
    self, AGROUND, BOARD, DISBAND, GATHER, HOLD, Head, IDLE, KIND_ATTACK, LANDED, LEG, MARCH,
    NAVAL, RALLY, RELANDING, SAILING, SUBS, Slot, Step, SubGroup, View,
};
use super::intelligence::LAND;
use super::land_route::Crossing;
use super::landing;
use super::selector::{self, Buildable, Criteria, Given, Strategy};
use super::{Computer, Computers};
use crate::behavior::flee::{octant_toward, offset_in_octant, turn_octant};
use crate::transport::Ferry;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The sub-group types (`FUN_00455986`): the sea transport's and the air transport's.
pub(super) const BY_SEA: u8 = 3;
pub(super) const BY_AIR: u8 = 4;
/// How far the passengers are (`+0x1f0`).
pub(super) const BOARDING: u8 = 1;
pub(super) const UNLOADING: u8 = 2;
/// The transport kind of helicopters (`transport::KINDS`, unit class 17).
pub(super) const HELICOPTERS: usize = 1;
const _: () = assert!(crate::transport::KINDS[HELICOPTERS] == 17, "air transports carry");
/// How long after its update a transport updates again, and after entering 9003.
const INTERVAL_MS: u32 = 2000;
const AGROUND_MS: u32 = 5000;
/// The half side of the box 9003 draws a tile from (`FUN_0041da0d(5, 1)`).
const SHIFT_TILES: u16 = 5;
/// The last epoch without air transports (`FindTransport`: `10 < epoch`).
const LAST_SEA_EPOCH: u8 = 10;
const AIRPORT: u16 = 0x42;
const DOCK: u16 = 0x24;

/// The entries wholly a transport's own (the others go on to the sea's and the air's).
pub(super) const OWN: [u16; 8] = [DISBAND, LEG, BOARD, SAILING, LANDED, RELANDING, AGROUND, GATHER];

/// How long until a transport sub-group in `state` updates again.
pub(super) fn interval(state: u16) -> u32 {
    let wait = if state == AGROUND { AGROUND_MS } else { INTERVAL_MS };
    assert!(wait >= INTERVAL_MS, "two seconds at least");
    assert!(wait <= AGROUND_MS, "five at most");
    wait
}

/// A copy of the sub-group `sub` crosses with ([`partner_view`]), for a caller that changes the
/// world while it asks it.
pub(super) fn partner(world: &World<'_>, step: &Step, sub: &SubGroup) -> Option<SubGroup> {
    let count = partner_view(world, step, sub)?.members.len();
    let other = world.groups.sub((step.player, step.slot, usize::from(sub.partner) - 1));
    assert_eq!(other.members.len(), count, "every member");
    assert!(other.partner != 0, "it names this one");
    Some(other)
}

/// The sub-group `sub`, at `step.at`, crosses with: the transport of a land sub-group, or the
/// passengers of a transport. Either side letting go ends the link for both
/// (`ReleaseCarrier` 00450c80, `ReleaseTransport` 00447079), so it holds only while each names
/// the other.
pub(super) fn partner_view<'w>(
    world: &'w World<'_>,
    step: &Step,
    sub: &SubGroup,
) -> Option<View<'w>> {
    let at = usize::from(sub.partner.checked_sub(1)?);
    assert!(at < SUBS && at != step.at, "another place");
    let other = world.groups.view((step.player, step.slot, at));
    let linked = usize::from(other.partner) == step.at + 1
        && (other.carrier == 0) != (sub.carrier == 0)
        && other.occupied();
    assert!(!linked || other.partner != sub.partner, "each names the other");
    linked.then_some(other)
}

/// Puts `sub`'s partner back as `other`, changed.
fn keep(world: &mut World<'_>, step: &Step, sub: &SubGroup, other: &SubGroup) {
    let at = usize::from(sub.partner) - 1;
    assert!(at < SUBS && at != step.at, "another place");
    assert!(other.occupied(), "a partner with units or a request");
    world.groups.put((step.player, step.slot, at), other);
}

/// Runs `act` on `sub`'s partner with `step` standing at its place; whether there is one.
pub(super) fn with_partner(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    act: impl FnOnce(&mut World<'_>, &mut Step, &mut SubGroup, &mut SubGroup),
) -> bool {
    let Some(mut other) = partner(world, step, sub) else { return false };
    let own = (step.type_, step.at);
    let at = usize::from(sub.partner) - 1;
    (step.type_, step.at) = (groups::type_of(at, other.carrier), at);
    act(world, step, sub, &mut other);
    (step.type_, step.at) = own;
    if sub.partner != 0 {
        keep(world, step, sub, &other);
    } else {
        // Let go meanwhile: the other side names nobody either.
        other.partner = 0;
        world.groups.put((step.player, step.slot, at), &other);
    }
    assert_eq!((step.type_, step.at), own, "back at its own place");
    assert!(at < SUBS, "a place in the group");
    true
}

/// Condition 4005: a land sub-group's transport with units or a request.
pub(super) fn attached(world: &World<'_>, step: &Step, sub: &SubGroup) -> bool {
    let transport = partner_view(world, step, sub).filter(|t| manned(world, step.player, t));
    assert!(sub.carrier == 0, "asked of land");
    assert!(transport.as_ref().is_none_or(|t| t.carrier != 0), "a transport");
    transport.is_some()
}

/// Whether transport `sub` has a unit that can take orders, or no unit and a request (0044c6db at
/// 4005): slot 24 (`CountAvailableUnits` 0045b1f7) leaves out one that stands by and one whose
/// unit has no hit points, as a ship's an upgrade replaces has none until the tick's end, so a
/// party waiting for it lets it go (NeoEE, deathmatch game 1121, tick 5566). One in an Airport
/// counts, so this isn't [`groups::ready`].
pub(super) fn manned(world: &World<'_>, player: u8, sub: &View<'_>) -> bool {
    assert!(sub.carrier != 0, "a transport");
    assert!(sub.requested || sub.slots.is_empty(), "slots in a request");
    if sub.count() == 0 {
        return sub.requested;
    }
    sub.members.iter().any(|member| {
        let unit = world.unit(member.id).filter(|u| u.owner == player && u.hit_points > 0);
        !member.standby && unit.is_some_and(|u| !groups::made_anew(world, u.id))
    })
}

/// A transport's available members, from the back (slot 121's and slot 9's walk).
pub(super) fn ships(
    world: &World<'_>,
    player: u8,
    transport: &SubGroup,
) -> ([u32; groups::MEMBERS_MAX], usize) {
    let mut found = [0u32; groups::MEMBERS_MAX];
    let mut count = 0usize;
    for member in transport.members.iter().rev() {
        if groups::ready(world, player, member) {
            found[count] = member.id;
            count += 1;
        }
    }
    assert!(count <= transport.members.len(), "members only");
    assert!(transport.carrier != 0, "a transport");
    (found, count)
}

/// The machine of the transport at `step.at`: the next state.
pub(super) fn next(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> u16 {
    let by_sea = sub.carrier == BY_SEA;
    let passengers = partner(world, step, sub);
    // Conditions 1002 and 4003: the partner has units. 3009: nobody to carry, or done.
    let waited = passengers.as_ref().is_some_and(|p| p.count() > 0);
    let done = passengers.is_none() || sub.count() == 0 || (sub.active && sub.kind == KIND_ATTACK);
    let state = sub.state;
    let next = match state {
        IDLE if sub.count() == 0 => GATHER,
        IDLE if done => DISBAND,
        IDLE if waited => {
            if by_sea {
                LEG
            } else {
                HOLD
            }
        }
        IDLE => {
            step.again = true;
            IDLE
        }
        // 1021 → 1002; 1000 → 1001, the air's straight to 0.
        GATHER => match groups::gather(sub) {
            RALLY if !by_sea => IDLE,
            next => next,
        },
        RALLY if sub.count() > 0 => IDLE,
        RALLY | MARCH => MARCH,
        LEG | HOLD if !waited => DISBAND,
        LEG | HOLD => BOARD,
        BOARD if !waited => IDLE,
        BOARD if passengers.as_ref().is_some_and(|p| landing::all_aboard(world, p)) => SAILING,
        BOARD if by_sea && beached(world, step.player, sub) => AGROUND,
        SAILING | RELANDING if !waited => IDLE,
        // Condition 4002 (the sea's 004502cd and the air's 004458f1, disassembled): nobody to
        // carry, or once unloading none of the passengers inside a transport (land's slot 123,
        // [`landing::aboard`]).
        SAILING | RELANDING
            if sub.passage == UNLOADING
                && passengers.as_ref().is_none_or(|p| landing::aboard(world, p) == 0) =>
        {
            LANDED
        }
        LANDED if done => DISBAND,
        AGROUND if waited => BOARD,
        BOARD | SAILING | RELANDING => state,
        _ => IDLE,
    };
    assert!(sub.carrier == BY_SEA || sub.carrier == BY_AIR, "a transport's machine");
    assert!(![SAILING, BOARD].contains(&next) || waited, "passengers to carry");
    next
}

/// Condition 5005 (004500dc): an available ship at rest, its order goal a load, with a living
/// passenger of that load on the map within a tile on each axis, that can stand on neither tile
/// beside the ship an eighth turn either side of the way to it (`FUN_0045049e`,
/// `EETurnDirection`, `IsTilePassableForUnit_0062c7c8` for the passenger). Neither is frozen
/// (`+0x33b`). The passengers are the load goal's set (`+0x28`), which keeps one sent elsewhere.
fn beached(world: &World<'_>, player: u8, sub: &SubGroup) -> bool {
    let (ships, count) = ships(world, player, sub);
    let stuck = ships[..count].iter().filter_map(|id| world.unit(*id)).any(|ship| {
        ship.hit_points > 0
            && !ship.frozen
            && loading(ship)
            && ship.waypoints_left() == 0
            && world.kept_units().any(|(_, unit)| {
                World::member(unit, ship.id, false)
                    && unit.alive
                    && unit.hit_points > 0
                    && !unit.held
                    && !unit.frozen
                    && shut_out(world, ship, unit)
            })
    });
    assert!(!stuck || count > 0, "a ship of ours");
    assert!(sub.carrier == BY_SEA, "only ships beach");
    stuck
}

/// Whether the ship's order (`+0x1ec`) is a load (type 7): the goal its script holds, or an
/// unscripted one's move to its passengers.
fn loading(ship: &crate::units::Unit) -> bool {
    let goal = matches!(ship.order_goal().target, crate::behavior::Target::Load { .. });
    let loads = goal || ship.ferry == Ferry::Meeting;
    assert!(ship.hit_points > 0, "a living ship");
    loads
}

/// Whether passenger `unit`, within a tile of `ship`, can stand on neither tile beside the ship
/// an eighth turn either side of the way to it.
fn shut_out(world: &World<'_>, ship: &crate::units::Unit, unit: &crate::units::Unit) -> bool {
    let (from, to) = (tile_of(ship), tile_of(unit));
    if (from.0 - to.0).abs() > 1 || (from.1 - to.1).abs() > 1 {
        return false;
    }
    let way = octant_toward(from, to);
    let open = |back: bool| {
        let (x, y) = offset_in_octant(from, turn_octant(way, 1, back), 1);
        let tile = u32::try_from(x).ok().zip(u32::try_from(y).ok());
        tile.is_some_and(|tile| world.may_stand(unit, tile))
    };
    assert!(way < 8, "an octant");
    assert!(ship.id != unit.id, "a passenger");
    !open(false) && !open(true)
}

/// A unit's tile, signed.
fn tile_of(unit: &crate::units::Unit) -> (i32, i32) {
    let (x, y) = unit.tile();
    let tile = (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"));
    assert!(tile.0 >= 0 && tile.1 >= 0, "on the map");
    assert!(!unit.held, "outside every container");
    tile
}

/// A transport state's entry. Those its own tables leave to the sea's and the air's
/// (0044f201, 00442cf5) are `groups::enter`'s.
pub(super) fn enter(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup, state: u16) {
    assert!(sub.carrier == BY_SEA || sub.carrier == BY_AIR, "a transport's entries");
    match state {
        DISBAND => {
            // Slot 71 (0045df96): march to the point, else the first town.
            groups::march_to_point(world, step, sub);
            // By sea its party is let go at once (0044f9ec). By air (0044553b) only the posted
            // order that deletes it does so (`ShutDown` 00444e8f), once the rest of the group has
            // updated: a party whose turn comes first still has its ships, and may start to load
            // (NeoEE, fleet game 482, tick 29,660).
            if sub.carrier == BY_AIR {
                ground(world, step, sub);
            } else {
                release_carrier(world, step, sub);
            }
        }
        // 2001 (slots 92 and 84): to the task's location, in no formation.
        LEG => {
            sub.leg = sub.location;
            step.orders += face_leg(world, (step.player, step.now), sub, Placing::Ferry);
        }
        BOARD => board(world, step, sub),
        // By air nothing is entered (00445457): land gets there by its own machine.
        SAILING if sub.carrier == BY_AIR => {}
        SAILING => {
            with_partner(world, step, sub, |world, step, sub, land| {
                if land.state != groups::ABOARD {
                    land.state = groups::ABOARD;
                    landing::ride(world, step, land, sub);
                }
            });
        }
        LANDED => {
            release_carrier(world, step, sub);
            station(world, step, sub);
            groups::march_to_point(world, step, sub);
            // Assigned again (00445509, 0044fb6a), for one with nobody to march.
            (sub.location, sub.object) = (sub.point, sub.point_object);
            (sub.kind, sub.active) = (KIND_ATTACK, true);
        }
        AGROUND => {
            let (x, y) = groups::position(world, step.now, sub, true);
            let tile = tile_near(world, (x, y), SHIFT_TILES);
            sub.leg = tile;
            step.orders += face_leg(world, (step.player, step.now), sub, Placing::Ferry);
        }
        _ => {}
    }
    assert!(sub.state == state, "the state entered");
}

/// `ReleaseCarrier` (00450c80): the transport lets its passengers go, and the land sub-group,
/// while it still names the transport, lets it go too (`ReleaseTransport` 00447079), its
/// crossing and landing forgotten.
fn release_carrier(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let _ = with_partner(world, step, sub, |_, _, sub, land| {
        groups::release_transport(land);
        sub.partner = 0;
    });
    sub.partner = 0;
    assert!(sub.carrier != 0, "a transport lets go");
    assert!(partner_view(world, step, sub).is_none(), "nobody carried");
}

/// The air transport's slot 88 (00445363): each available unit of a class with a flight time
/// (`class+0x534`), from the back, has none left, unless something holds it, and its goals
/// emptied. The base's slot 88 then posts the order that deletes the sub-group.
fn ground(world: &mut World<'_>, step: &Step, sub: &SubGroup) {
    for member in sub.members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        let unit = world.units()[crate::map::index(index)];
        if groups::ready(world, step.player, member)
            && world.class_of(&unit).flight_milliseconds > 0
        {
            if !landing::contained(&unit) {
                world.unit_mut(index).flight_milliseconds = 0;
            }
            world.clear_goals(index);
        }
    }
    assert!(sub.carrier == BY_AIR, "fliers");
    assert!(sub.state == DISBAND, "as it disbands");
}

/// A tile of the box `radius` tiles round `centre`, y drawn before x. Only the box's low side is
/// cut to the map (`FUN_0041da0d` with 1), so near the high edges the tile may lie off it.
pub(super) fn tile_near(world: &mut World<'_>, centre: (u16, u16), radius: u16) -> (u16, u16) {
    let mut draw = |at: u16| {
        let (low, high) = (at.saturating_sub(radius), at.saturating_add(radius));
        u16::try_from(world.random_integer(low.into(), high.into())).expect("a tile")
    };
    let y = draw(centre.1);
    let x = draw(centre.0);
    assert!(x.abs_diff(centre.0) <= radius && y.abs_diff(centre.1) <= radius, "in the box");
    assert!(radius > 0, "a box");
    (x, y)
}

/// State 8000's entry (slot 121, 00445554): the available ships, from the back, take the
/// partner's units aboard (land's slot 131), and the passengers are boarding.
fn board(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let boarding = with_partner(world, step, sub, |world, step, sub, land| {
        landing::board(world, step, land, sub);
    });
    if boarding {
        sub.passage = BOARDING;
    }
    assert!(sub.state == BOARD, "boarding");
    assert!(!boarding || sub.partner != 0, "a partner kept");
}

/// Mixin slot 5 (00445838): with passengers still in no container, boards again (`SetState`
/// 8000) from whatever state it was in. Called on the transport at `step.at`.
pub(super) fn board_again(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    land: &mut SubGroup,
) {
    assert!(sub.carrier != 0 && land.carrier == 0, "a transport and its passengers");
    let ashore =
        land.members.iter().any(|m| world.unit(m.id).is_some_and(|u| !landing::contained(u)));
    if sub.count() > 0 && ashore {
        sub.state = BOARD;
        landing::board(world, step, land, sub);
        sub.passage = BOARDING;
    }
    assert!(sub.passage <= UNLOADING, "a passage");
}

/// The end of the transports' slot 76 (00450401): a ship lost while its passengers board has each
/// available ship left take them aboard anew ([`board_again`], mixin slot 5). The game paused or
/// loading (`DAT_00918e99`, `DAT_00918e98`) asks nothing; no unit dies in a paused port. The
/// split posted for whoever finds no room (0044ac8e, slot 31) waits in the group's queue for its
/// next update, whose own orders run after it.
pub(super) fn ship_lost(world: &mut World<'_>, player: u8, (slot, at): (usize, usize)) {
    // `DAT_00918e98`: a ship the load strands leaves its group with nobody taken aboard anew.
    if world.recording.loading {
        return;
    }
    let transport = world.groups.view((player, slot, at));
    if transport.carrier == 0 || transport.passage != BOARDING || transport.partner == 0 {
        return;
    }
    let transport = world.groups.sub((player, slot, at));
    let place = usize::from(transport.partner) - 1;
    let land = world.groups.sub((player, slot, place));
    let linked = usize::from(land.partner) == at + 1;
    let (_, left) = ships(world, player, &transport);
    for _ in 0..left {
        let passengers = land.members.iter();
        let ashore = passengers.filter_map(|m| world.unit(m.id)).any(|u| !landing::contained(u));
        if linked && ashore {
            let head = world.groups.head_mut((player, slot, at));
            head.expect("a transport with ships").state = BOARD;
            let (orders, left, loaded) = landing::take_aboard(world, player, &land, &transport);
            // Given through `OrderUnit` (0045cbea), whose count the next member to choose a
            // target in the same think waits by (0046371e).
            (0..orders).for_each(|_| world.groups.count_order(player));
            if left {
                world.groups.post((player, slot, place), groups::Posted::Split);
            }
            // BoardTransport marks its passengers boarding (`+0x240`).
            if loaded {
                let head = world.groups.head_mut((player, slot, place));
                head.expect("passengers ashore").boarding = 1;
            }
        }
    }
    assert!(groups::is_ferry(at), "a transport's place");
    assert!(left <= transport.members.len(), "members only");
}

/// Slot 34 of the two transports: a point to wait at once the passengers are down. By sea
/// (0044f807): a point off one of the player's Docks ([`wait_off`]). By air (00444fbd), with a coin for whether allies count:
/// the player and its allies, from the last (`+0x888` is walked from its back), scrambled by one
/// draw, the first's towns by another, and a random point of the first town.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn station(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    if sub.carrier == BY_SEA {
        let first = sub.members.iter().find_map(|m| world.unit(m.id));
        let Some(class) = first.map(|u| u.class) else { return };
        if let Some(point) = wait_off(world, (step.player, DOCK), class) {
            sub.point = point;
        }
        return;
    }
    let allied = world.random_integer(0, 1) == 1;
    let (mut players, count) = hosts(world, step.player, allied);
    let seed = scramble_seed(world);
    super::aid::scramble(&mut players[..count], seed);
    let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
    let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
    let found = super::towns::towns_with_points(world, players[0], &mut towns, &mut points);
    if found == 0 {
        return;
    }
    let mut order = [0u8; super::towns::TOWNS_MAX];
    for (at, place) in order[..found].iter_mut().enumerate() {
        *place = u8::try_from(at).expect("few towns");
    }
    let seed = scramble_seed(world);
    super::aid::scramble(&mut order[..found], seed);
    let (x, y) = super::towns::random_point(world, &towns[usize::from(order[0])], &points);
    if let (Ok(x), Ok(y), true) = (u16::try_from(x), u16::try_from(y), (x, y) != (0, 0)) {
        sub.point = (x, y);
    }
    assert!(count <= PLAYER_COUNT_MAX, "players in the game");
}

/// The players whose towns an air transport may wait at: `player`, then with `allied` its
/// allies still in the game (`+0x467` clear, 0044507c) that have a town, from the last of their
/// list (`+0x888`).
fn hosts(world: &World<'_>, player: u8, allied: bool) -> ([u8; PLAYER_COUNT_MAX], usize) {
    let mut players = [0u8; PLAYER_COUNT_MAX];
    players[0] = player;
    let mut count = 1usize;
    let mut list = [0u8; PLAYER_COUNT_MAX];
    let listed = if allied { world.allies_of(player, &mut list) } else { 0 };
    for ally in list[..listed].iter().rev().filter(|a| !world.out(**a)) {
        let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
        if super::towns::towns(world, *ally, &mut towns) > 0 {
            players[count] = *ally;
            count += 1;
        }
    }
    assert!(!list[..listed].contains(&player), "others only");
    assert!(count <= listed + 1, "each once");
    (players, count)
}

/// Where ships of `class` wait (0044f807): the player's buildings of `dock` scrambled by one
/// draw, and the tile of the way out of the first, `None` without a Dock or a way. No rally is
/// asked for (`FindExitPointAroundFootprint_0062d91e`'s fourth argument is 0), so the search
/// goes on from the building's own kept angle; it may be a fallen Dock not yet deleted.
pub(crate) fn wait_off(
    world: &mut World<'_>,
    (player, dock): (u8, u16),
    class: u16,
) -> Option<(u16, u16)> {
    let mut docks = [0u32; DOCKS_MAX];
    let count = record(world, (player, dock), &mut docks);
    if count == 0 {
        return None;
    }
    let seed = scramble_seed(world);
    super::aid::scramble(&mut docks[..count], seed);
    let ((x, y), _) = world.exit_round(docks[0], class, None)?;
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert!(count <= DOCKS_MAX, "a bounded list");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
    Some((x.max(0.0) as u16, y.max(0.0) as u16))
}

/// Docks a station is chosen among: port-only, the original's vector grows, and far past any
/// game. A computer player files Docks nobody builds, so a long game passes 32: one had 34. Which
/// Dock comes first out of the scramble turns on how many are listed, so none may be left out.
const DOCKS_MAX: usize = 1024;

/// `player`'s buildings of `class`, foundations and the bodies not yet deleted too, as unit indexes
/// in its list's order (`CountPlayerObjectsOfClass_006363cd`).
fn record(world: &World<'_>, (player, class): (u8, u16), out: &mut [u32; DOCKS_MAX]) -> usize {
    let mut count = 0usize;
    for (listed, unit) in world.listed_classes(player) {
        if listed == class {
            assert!(count < DOCKS_MAX, "every one is listed");
            out[count] = world.index_of(unit.id).expect("a unit of the table");
            count += 1;
        }
    }
    assert!(count <= DOCKS_MAX, "bounded");
    assert!(player != 0, "a player's");
    count
}

/// `ScrambleCandidates`' second argument (0040cfc7), as every slot 34 makes it: `NextInSeries`
/// over its range, rounded, so 0 or 1 however long the list is (004450ef to 0044511c).
pub(super) fn scramble_seed(world: &mut World<'_>) -> u32 {
    let drawn = world.random_fraction();
    let seed = u32::try_from(crate::scalar::round_ties_even(drawn)).expect("0 or 1");
    assert!((0.0..=1.0).contains(&drawn), "a fraction");
    assert!(seed <= 1, "one of two scrambles");
    seed
}

/// Slot 17 of a transport (00444ea6): the share of its members in danger (the unit's slot 12,
/// 0040deda), at least 0.75 when one of them carries somebody; 0 in 8003.
pub(super) fn danger(world: &World<'_>, transport: &SubGroup) -> f32 {
    const LADEN: f32 = 0.75;
    let (mut endangered, mut laden) = (0u32, 0u32);
    for member in transport.members.iter().rev() {
        if in_danger(world, transport, member.id) {
            endangered += 1;
            laden += landing::carried(world, member.id);
        }
    }
    if transport.state == RELANDING || endangered == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, reason = "a bounded sub-group's members")]
    let share = endangered as f32 / transport.count() as f32;
    assert!(share > 0.0 && share <= 1.0, "a share");
    assert!(endangered <= transport.count(), "members only");
    if laden > 0 { share.max(LADEN) } else { share }
}

/// A transport's danger (0040deda): hurt at all (its hit points over its full ones, divided as
/// whole numbers, under 0.85), and attacked by somebody or a listed enemy's target.
fn in_danger(world: &World<'_>, sub: &SubGroup, id: u32) -> bool {
    let Some(unit) = world.unit(id) else { return false };
    let hurt = unit.hit_points < world.class_of(unit).hit_points;
    let hunted =
        || sub.listed().iter().filter_map(|e| world.unit(*e)).any(|e| groups::aims_at(e, id));
    assert!(unit.id == id, "the unit asked for");
    assert!(sub.carrier != 0, "a transport's unit");
    hurt && (unit.attacker.is_some() || hunted())
}

/// The first free place for a transport in `player`'s group `slot`. `FindTransport` pushes it to
/// the group's vector, which grows (0045656e) **[port: past [`groups::FERRIES_MAX`] the game
/// stops]**.
fn free_ferry(world: &World<'_>, player: u8, slot: usize) -> usize {
    let place = groups::places_of(3).find(|p| !world.groups.view((player, slot, *p)).occupied());
    let place = place.expect("a place for every transport of a group");
    assert!(slot < groups::GROUPS_MAX, "a group");
    assert!(groups::is_ferry(place), "a transport's place");
    place
}

/// Slot 146 (0044c1ec) through `FindTransport` (0045656e) for the land sub-group at
/// `step.at`, whose route crosses water at `crossing`: past epoch 10, with units a
/// helicopter takes and an Airport or the preferred transport a flier, an air transport;
/// else, with water on the map and the crossing's leg on no cliff, a sea transport. Either is
/// `ceil` of the passengers' population over the capacity of the epoch's class, selected as a
/// group's units are (the files' refresh and every draw of it made), asked of the personnel
/// by a request of its own, linked to the land sub-group and pushed to the back of the
/// group's vector. With none to be had, or nobody it can carry, the task turns inactive;
/// members it cannot carry are split off (formation 1 and slot 31). With one, slot 97 keeps the
/// far point and ends by choosing the landing at once (slot 137 at 0044c1bd), while the units
/// are still ashore.
pub(super) fn find_transport(world: &mut World<'_>, step: &mut Step, crossing: Crossing) {
    let Some(manager) = step.manager.take() else { return };
    let player = step.player;
    let (slot, at) = (step.slot, step.at);
    let mut land = world.groups.sub((player, slot, at));
    assert!(land.carrier == 0 && step.type_ == LAND, "a land sub-group crosses");
    let made =
        manager.computers.make_transport(manager.computer, world, step, (&mut land, crossing));
    step.manager = Some(manager);
    let linked = match made {
        Some(mut transport) => {
            let place = free_ferry(world, player, slot);
            transport.partner = u16::try_from(at + 1).expect("a place");
            land.partner = u16::try_from(place + 1).expect("a place");
            land.far = if transport.carrier == BY_SEA { crossing.far_sea } else { crossing.far };
            let carrier = transport.carrier;
            world.groups.push((player, slot, place), transport);
            let refused = landing::uncarriable(world, player, &land, carrier);
            if refused == land.members.len() {
                land.active = false;
            } else if refused > 0 {
                land.formation = groups::FORMATION_UNCARRIED;
                world.groups.post((player, slot, at), groups::Posted::Split);
            }
            true
        }
        None => {
            land.active = false;
            false
        }
    };
    if linked {
        let _ = landing::choose(world, step, &mut land);
    }
    world.groups.put((player, slot, at), &land);
    assert!(step.manager.is_some(), "the player still at hand");
    assert!(slot < groups::GROUPS_MAX && at < SUBS, "its own place");
}

impl Computers<'_> {
    /// The transport `FindTransport` makes for `land`, if it can; not linked yet.
    fn make_transport(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        step: &Step,
        (land, crossing): (&mut SubGroup, Crossing),
    ) -> Option<SubGroup> {
        let player = computer.player;
        let epoch = world.player(player).map_or(0, |p| p.epoch);
        let leg = (i32::from(crossing.water.0), i32::from(crossing.water.1));
        let by_air = landing::population(world, land, HELICOPTERS);
        if epoch > LAST_SEA_EPOCH && by_air > 0 {
            let flies = world.record_size(player, AIRPORT) > 0
                || self
                    .preferred_transport(computer, world)
                    .and_then(|c| world.class(c))
                    .is_some_and(|c| c.unit_class == crate::transport::KINDS[HELICOPTERS]);
            let class = super::training::transport_for(epoch, (false, true));
            if let Some(class) = class.filter(|_| flies) {
                let made = self.ask_transport(computer, world, step, (BY_AIR, class, by_air));
                if made.is_some() {
                    return made;
                }
                land.grounded |= world.class(class).is_some_and(|c| c.transport_capacity > 0);
            }
        }
        let by_sea = landing::population(world, land, NAVAL);
        let cliff = world
            .continents()
            .area(world.record_at(leg))
            .is_some_and(|a| a.kind == crate::continents::CLIFF);
        if by_sea == 0 || selector::tiles(world).0 == 0 || cliff {
            return None;
        }
        let class = super::training::transport_for(epoch, (true, false))?;
        assert!(player == step.player, "the thinking player's");
        assert!(by_sea > 0, "passengers");
        self.ask_transport(computer, world, step, (BY_SEA, class, by_sea))
    }

    /// A transport sub-group for `population` passengers, as many as fill carriers of `class`, the
    /// epoch's, its personnel request made (slot 2, 00444d9c): taken from the pool, else ordered
    /// from the unit manager. The selection asks for a unit class, not for `class`, so each
    /// transport is drawn among those of every epoch the player may still build
    /// ([`Buildable::pick_class`]); when together they hold fewer than the passengers, one more of
    /// the first drawn is added (0045656e's `LoadUnitIdList` of the list's first entry).
    fn ask_transport(
        &self,
        computer: &mut Computer,
        world: &mut World<'_>,
        step: &Step,
        (carrier, class, population): (u8, u16, u32),
    ) -> Option<SubGroup> {
        let player = computer.player;
        let capacity = |world: &World<'_>, class| world.class(class).map(|c| c.transport_capacity);
        let full = capacity(world, class).filter(|c| *c > 0)?;
        let size = population.div_ceil(full);
        // `SelectUnits` (00494f0d) with mission 0, no favorites and a criterion of kind 3 by unit
        // class (`+0x14`): the files' refresh, the size's draw, the shares' and the move's, then
        // a pick a transport, made below: here the criterion names nobody, which lets the preset
        // size stand and adds nothing.
        let drawn = Strategy::of_mission(0);
        let strategy = Strategy { favorites: false, size, criteria: Criteria::Nobody, ..drawn };
        const NONE: Given<'static> = Given { units: &[], point: (0, 0) };
        let mut hand = super::at_hand::AtHand::of(world, player);
        // Against the group's player (`+0x48`, 0045656e's `local_e8`), whomever the task of the
        // sub-group that crosses is against.
        let target = groups::group_player(world, step);
        let named = self.select_group(world, computer, (target, None), (strategy, step.now), &NONE);
        assert!(named.count == 0, "the picks are the transports' own");
        let map = Buildable::of(world, (player, selector::carriers(world, computer)));
        let kind = crate::transport::KINDS[if carrier == BY_AIR { HELICOPTERS } else { NAVAL }];
        let mut picked = [0u16; groups::SLOTS_MAX];
        let (mut count, mut held) = (0usize, 0u32);
        let asked = crate::map::index(size);
        assert!(asked < groups::SLOTS_MAX, "room for every transport");
        for _ in 0..asked {
            // The pool's classes at hand first, with no draw (004929ab, 0042d1ed).
            let of = |id| world.class(id).is_some_and(|c| c.unit_class == kind);
            let pooled = hand.take_first(of);
            let Some(id) = pooled.or_else(|| map.pick_class(world, kind)) else { break };
            picked[count] = id;
            held += capacity(world, id).unwrap_or(0);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        if 0 < held && held < population {
            picked[count] = picked[0];
            count += 1;
        }
        let winning = world.combat.wonders.flags[usize::from(player)].winning;
        let expiry = step.now.saturating_add(if winning { EXPIRY_WINNING_MS } else { EXPIRY_MS });
        // Its blank task is against the group's player of this moment (00459681): an area's group
        // is given another with each new sub-group, and the transport's stays.
        let enemy = groups::posted_player(world, step);
        let head = Head { carrier, requested: true, expiry_ms: expiry, enemy, ..Head::EMPTY };
        let mut sub = SubGroup::from(head);
        for class in &picked[..count] {
            sub.slots.push(Slot::of_class(*class));
        }
        let pool = &mut world.personnel[usize::from(player)];
        (sub.sequence, sub.id) = (pool.next_request(), pool.next_sub_group());
        // No place: the crossing's water is never known here (the module's notes).
        self.order_open_slots(computer, world, &mut sub, (0, 0));
        assert!(sub.occupied(), "a request of someone");
        assert!(count > 0, "passengers need a transport");
        Some(sub)
    }
}

#[cfg(test)]
mod tests {
    use super::{BY_AIR, BY_SEA, DISBAND, DOCKS_MAX, IDLE, SubGroup, hosts, record, scramble_seed};
    use crate::computer::groups::Head;
    use crate::computer::groups::Slot;
    use crate::computer::groups::{self, FERRIES, Member, tests::step};
    use crate::computer::intelligence::{AIR, LAND, SEA};
    use crate::world::tests::Fixture;

    /// A land sub-group standing third after the second has gone asks for a transport: the push
    /// numbers the two left 1 and 2 and the transport 3, and the copy of the land sub-group put
    /// back afterwards, as `find_transport` puts it, keeps its new number. So the transport stands
    /// last and updates first (`Update_0045717d` from the back).
    #[test]
    fn a_transport_stands_behind_those_it_crosses_with() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let world = fixture.world(5);
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
        let waiting = |carrier| SubGroup::from(Head { carrier, requested: true, ..Head::EMPTY });
        let split = groups::SPLIT;
        for at in [SEA, LAND, split] {
            world.groups.push((1, 0, at), waiting(0));
        }
        world.groups.put((1, 0, LAND), &SubGroup::default());
        let mut land = world.groups.sub((1, 0, split));
        assert_eq!(land.ordinal, 3, "the third pushed");
        world.groups.push((1, 0, FERRIES), waiting(BY_SEA));
        land.state = groups::LOADING;
        world.groups.put((1, 0, split), &land);
        let (order, count) = world.groups.vector(1, 0);
        assert_eq!(order[..count], [SEA, split, FERRIES], "its order");
        let kept = world.groups.view((1, 0, split));
        assert_eq!((kept.state, kept.ordinal), (groups::LOADING, 2), "all but the number");
    }

    /// A group with twelve transports finds a place for the thirteenth and those after it, each
    /// standing last in the group's vector (0045656e pushes it): with no place the crossing has no
    /// transport and chooses no landing (Small Islands, hunt seed 7052, tick 37,094).
    #[test]
    fn a_group_keeps_more_than_twelve_transports() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let world = fixture.world(5);
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Defend);
        let waiting = |carrier| SubGroup::from(Head { carrier, requested: true, ..Head::EMPTY });
        world.groups.push((1, 0, LAND), waiting(0));
        for made in 1..=groups::FERRIES_MAX {
            let at = super::free_ferry(&world, 1, 0);
            world.groups.push((1, 0, at), waiting(BY_SEA));
            let (order, count) = world.groups.vector(1, 0);
            assert_eq!((count, order[count - 1]), (made + 1, at), "at the back");
        }
        assert_eq!(world.groups_refused(1), Default::default(), "nothing left out");
    }

    /// A ship that something holds off the map (a calamity's, a displacement) while its ferry
    /// is meeting passengers is still asked whether it loads: the order alone answers
    /// (condition 5005, 004500dc), with no check of where the ship stands.
    #[test]
    fn a_held_ship_is_still_asked_whether_it_loads() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).held = true;
        world.unit_mut(index).ferry = crate::transport::Ferry::Meeting;
        let ship = world.units()[crate::map::index(index)];
        assert!(super::loading(&ship), "a meeting ferry loads, held or not");
        assert!(ship.held, "held");
    }

    /// The air transport's two entries of its own. Its request filled, 0 takes the fliers in
    /// with no post taken (slot 124, 0044525d, after the post's test), so its task stays
    /// inactive and it goes on to fetch its passengers, its point where they stand. 1002
    /// (00445363) ends their flight time and empties their goals, and the land sub-group
    /// forgets the crossing as the transport goes.
    #[test]
    fn an_air_transport_gathers_without_a_post_and_is_grounded_at_the_end() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        fixture.classes[1].flight_milliseconds = 30_000;
        let mut world = fixture.world(3);
        let flier = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        let index = world.index_of(flier).unwrap();
        world.unit_mut(index).flight_milliseconds = 9000;
        let soldier = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        let mut land = SubGroup::crew(Head { partner: named(FERRIES), ..Head::EMPTY }, 1);
        land.members[0] = Member { id: soldier, ..Member::default() };
        (land.crossing, land.far, land.landing) = (true, (9, 9), (8, 8));
        world.groups.put((1, 0, LAND), &land);
        let mut air = SubGroup::from(Head { carrier: BY_AIR, partner: named(LAND), ..Head::EMPTY });
        air.requested = true;
        air.slots.push(Slot::filled(flier));
        world.groups.put((1, 0, FERRIES), &air);
        let mut step = step(AIR, 1000);
        (step.slot, step.at) = (0, FERRIES);
        groups::enter(&mut world, &mut step, &mut air, IDLE);
        assert_eq!((air.count(), air.requested), (1, false), "the request taken in");
        assert!(!air.active && air.kind == 0, "no post");
        assert_eq!(air.point, (6, 7), "where it stands");
        let kept = world.unit(flier).unwrap().flight_milliseconds;
        assert_eq!(kept, 9000, "a request was held, so nobody is sent home");
        groups::enter(&mut world, &mut step, &mut air, DISBAND);
        let grounded = world.unit(flier).unwrap();
        assert_eq!(grounded.flight_milliseconds, 0, "no flight time left");
        assert!(!grounded.goal.is_some(), "no goal");
        let land = world.groups.sub((1, 0, LAND));
        let linked = (named(LAND), named(FERRIES), true);
        assert_eq!((air.partner, land.partner, land.crossing), linked, "by air not yet let go");
        world.groups.put((1, 0, FERRIES), &air);
        groups::remove_sub(&mut world, &mut step, (0, FERRIES));
        let land = world.groups.sub((1, 0, LAND));
        assert_eq!((land.partner, land.crossing), (0, false), "let go as it is deleted");
        assert_eq!((land.far, land.landing), ((0, 0), (0, 0)), "the crossing forgotten");
    }

    /// A transport whose request lapsed disbands with its party still waiting to board. By air
    /// the party, whose turn comes after the transport's in the same update, still names it and
    /// goes on to load (8000 to 2005, NeoEE, fleet game 482, tick 29,660), and lets it go only
    /// when the posted order deletes it (00444e8f); by sea it has been let go already (0044f9ec),
    /// and goes back to 0.
    #[test]
    fn a_party_boarding_a_disbanding_airlift_goes_on_to_load() {
        let mut fixture = crate::transport::tests::with_transport();
        let mut world = fixture.world(3);
        let soldier = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        let mut land = SubGroup::crew(Head { partner: named(FERRIES), ..Head::EMPTY }, 1);
        land.members[0] = Member { id: soldier, ..Member::default() };
        (land.state, land.active, land.kind) = (groups::BOARD, true, groups::KIND_ATTACK);
        for (carrier, type_, after) in [(BY_AIR, AIR, groups::LOADING), (BY_SEA, SEA, IDLE)] {
            world.groups.put((1, 0, LAND), &land);
            let head = Head { carrier, partner: named(LAND), requested: true, ..Head::EMPTY };
            let mut ships = SubGroup::from(head);
            ships.emptied = groups::Emptied::Struck;
            world.groups.put((1, 0, FERRIES), &ships);
            let mut step = step(type_, 1000);
            (step.slot, step.at) = (0, FERRIES);
            groups::enter(&mut world, &mut step, &mut ships, DISBAND);
            world.groups.put((1, 0, FERRIES), &ships);
            let mut party = world.groups.sub((1, 0, LAND));
            (step.type_, step.at) = (LAND, LAND);
            let next = super::landing::next(&mut world, &mut step, &mut party, false);
            assert_eq!(next, after, "by {carrier}");
            groups::remove_sub(&mut world, &mut step, (0, FERRIES));
            assert_eq!(world.groups.sub((1, 0, LAND)).partner, 0, "let go in the end");
        }
    }

    /// A transport is selected against its group's player (`+0x48`, 0045656e), whomever the
    /// task of the sub-group it is for is against: with the group's on player 2 and the task's
    /// on player 3, the files refreshed are those on player 2 and ourselves, whose
    /// anti-aircraft units and towns the shares draw by. No ship can be had here, so none is
    /// asked for.
    #[test]
    fn a_transport_is_chosen_against_the_group_s_player() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = crate::transport::tests::with_transport();
        fixture.players = 4;
        let mut world = fixture.world(3);
        for (player, x) in [(1, 2.5), (2, 5.5), (3, 8.5)] {
            world.spawn(player, 1, x, 6.5, None).unwrap();
        }
        let group = groups::Group {
            mission: Some(groups::Mission::Attack),
            enemy: 2,
            ..groups::Group::default()
        };
        world.groups.begin(1, 0, group);
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let mut step = step(LAND, 40_000);
        step.enemy = 3;
        let made = computers.ask_transport(&mut computer, &mut world, &step, (BY_SEA, 5, 2));
        assert!(made.is_none(), "no ship to be had");
        let refreshed = [1, 2, 3].map(|of| world.intelligence[1][of].next_ms > 40_000);
        assert_eq!(refreshed, [true, true, false], "the group's player, not the task's");
    }

    /// A sub-group's constructor writes its group's player of that moment in the blank task
    /// (00459681). An area's group is given another player with each sub-group its units make
    /// (00453e10), and a transport made before stays against the first (NeoEE, hunt seed 10015,
    /// tick 6,973: an air transport let go found no region its old player held). An attack's
    /// group keeps its player, so there the transport's is the group's.
    #[test]
    fn a_transport_keeps_the_player_its_area_s_group_had() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        for (area, named) in [(1, Some(2)), (0, None)] {
            let mut fixture = crate::transport::tests::with_transport();
            fixture.players = 4;
            fixture.classes[5].unit_class = crate::transport::KINDS[super::NAVAL];
            let mut world = fixture.world(3);
            for (player, x) in [(1, 2.5), (2, 5.5), (3, 8.5)] {
                world.spawn(player, 1, x, 6.5, None).unwrap();
            }
            let ship = world.spawn(1, 5, 10.5, 6.5, None).unwrap();
            world.personnel[1].insert(5, ship);
            let mission =
                if area == 0 { groups::Mission::Attack } else { groups::Mission::Personnel };
            let mission = Some(mission);
            let group = groups::Group { mission, area, enemy: 2, ..groups::Group::default() };
            world.groups.begin(1, 0, group);
            let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
            let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
            let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
            let mut computer = computers.computer(&world, 1);
            let step = step(LAND, 40_000);
            let made = computers.ask_transport(&mut computer, &mut world, &step, (BY_SEA, 5, 2));
            let made = made.expect("the pooled ship is named");
            assert_eq!(made.enemy, named, "the player of the group when it was made");
            assert_eq!(made.slots.len(), 1, "one ship holds the two");
        }
    }

    /// The buildings a sea transport's station is chosen among come in the owner's list's
    /// order, not the order they were made in, a foundation among them (0044f807): serial 128
    /// shares bucket 0, which is ahead of serial 1's.
    #[test]
    fn docks_come_in_the_list_s_order() {
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(3);
        let [first, second, third] = [(0u32, 8.5), (1, 16.5), (128, 24.5)].map(|(serial, x)| {
            let id = 1 << 24 | serial;
            world.spawn_with_id(1, 4, (x, 16.5), None, id).unwrap();
            world.index_of(id).unwrap()
        });
        world.units[crate::map::index(third)].foundation = true;
        let mut docks = [0u32; DOCKS_MAX];
        let count = record(&world, (1, 4), &mut docks);
        assert_eq!(&docks[..count], &[first, third, second], "a bucket holds 0 and 128");
        world.unit_mut(third).hit_points = 0;
        world.kill(third);
        let count = record(&world, (1, 4), &mut docks);
        assert_eq!(&docks[..count], &[first, third, second], "a body is listed yet");
    }

    /// Every Dock is listed, however many (006363cd fills a vector): with 40, the last of the
    /// list too. The port once kept 32, and a station is drawn from the whole list (0044f807).
    #[test]
    fn a_station_is_chosen_among_all_the_docks() {
        extern crate std;
        let mut fixture = Fixture::sized(16);
        // Each Dock on one spot is in contact with every other.
        fixture.make_room(1024);
        let mut world = fixture.world(3);
        let made: std::vec::Vec<u32> = (0..40u32)
            .map(|serial| {
                let id = 1 << 24 | serial;
                world.spawn_with_id(1, 4, (16.5, 16.5), None, id).unwrap();
                world.index_of(id).unwrap()
            })
            .collect();
        let mut docks = [0u32; DOCKS_MAX];
        let count = record(&world, (1, 4), &mut docks);
        assert_eq!(&docks[..count], &made[..], "all forty, in the list's order");
    }

    /// Two transports boarding two fighters, one of them lost: the one left takes both aboard
    /// (00450401), each bound for it at once; with nobody boarding the loss asks for nothing, nor
    /// does it under the loading flag (`DAT_00918e98`), as when a load kills its stranded units.
    #[test]
    fn a_lost_ship_s_passengers_take_the_next() {
        use crate::transport::{Ferry, tests::with_transport};
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        for (passage, loading) in [(super::BOARDING, false), (0, false), (super::BOARDING, true)] {
            let mut fixture = with_transport();
            let mut world = fixture.world(3);
            let hosts = [6.5f32, 9.5].map(|x| world.spawn(1, 5, x, 6.5, None).unwrap());
            let riders = [3.5f32, 4.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
            let member = |id: u32| Member { id, ..Member::default() };
            let mut land = SubGroup::crew(Head { partner: named(FERRIES), ..Head::EMPTY }, 2);
            (land.members[0], land.members[1]) = (member(riders[0]), member(riders[1]));
            let mut sea = SubGroup::crew(Head { carrier: BY_SEA, ..Head::EMPTY }, 2);
            (sea.partner, sea.passage, sea.state) = (named(LAND), passage, super::BOARD);
            (sea.members[0], sea.members[1]) = (member(hosts[0]), member(hosts[1]));
            world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
            world.groups.put((1, 0, LAND), &land);
            world.groups.put((1, 0, FERRIES), &sea);
            world.recording.loading = loading;
            // The answer is that of the sub-group asked last, land's (004570e5).
            assert!(!groups::drop_member(&mut world, 1, hosts[1]), "land holds no ship");
            assert_eq!(world.groups.view((1, 0, FERRIES)).count(), 1, "one ship left");
            let bound = Ferry::Boarding { transport: hosts[0] };
            for rider in riders {
                let aboard = world.unit(rider).unwrap().ferry == bound;
                let asked = passage == super::BOARDING && !loading;
                assert_eq!(aboard, asked, "passage {passage}, loading {loading}");
            }
            // The ship left is called to where the sub-group gathers, then ordered to load, and
            // each passenger to board it; a load calls nobody.
            let given = match (passage, loading) {
                (_, true) => 0,
                (super::BOARDING, false) => 4,
                (_, false) => 1,
            };
            assert_eq!(world.groups.ordered(1), given, "every order is in the commander's count");
        }
    }

    /// A scripted ship, whose order is the load goal itself, with a passenger on the next tile:
    /// beached while both tiles an eighth turn beside the way are closed to the passenger, not
    /// once one is land, nor with a frozen passenger, nor with any other order. One the load's
    /// set still holds counts though it has another goal (mx3v0, tick 9269).
    #[test]
    fn a_ship_by_a_lone_rock_is_beached() {
        use crate::behavior::Target;
        use crate::map::TILE_CLASS_DEEP_WATER;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut ship = fixture.classes[1];
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(TILE_CLASS_DEEP_WATER)] = true;
        (ship.unit_class, ship.transport_capacity) = (crate::transport::KINDS[2], 4);
        fixture.classes.push(ship);
        fixture.classes[1].passes[usize::from(TILE_CLASS_DEEP_WATER)] = false;
        let mut world = fixture.world(3);
        let land = world.map().tile(31, 30).unwrap().class;
        for x in 26..40 {
            for y in 26..36 {
                if (x, y) != (31, 30) {
                    world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER);
                }
            }
        }
        let host = world.spawn(1, 5, 32.5, 30.5, None).unwrap();
        let rider = world.spawn(1, 1, 31.5, 30.5, None).unwrap();
        let (at, index) = (world.index_of(host).unwrap(), world.index_of(rider).unwrap());
        let mut sea = SubGroup::crew(Head { carrier: BY_SEA, ..Head::EMPTY }, 1);
        sea.members[0] = Member { id: host, ..Member::default() };
        world.unit_mut(index).ferry = crate::transport::Ferry::Boarding { transport: host };
        assert!(!super::beached(&world, 1, &sea), "no load ordered");
        world.unit_mut(at).goal.target =
            Target::Load { x: 32, y: 30, passenger: (31, 30), reach: 1 };
        assert!(super::beached(&world, 1, &sea), "the sea on both sides");
        world.unit_mut(index).ferry = crate::transport::Ferry::None;
        assert!(!super::beached(&world, 1, &sea), "nobody waited for");
        world.unit_mut(index).awaited_by = Some(host).into();
        assert!(super::beached(&world, 1, &sea), "one sent elsewhere is waited for still");
        world.unit_mut(index).frozen = true;
        assert!(!super::beached(&world, 1, &sea), "a frozen passenger");
        world.unit_mut(index).frozen = false;
        world.map_mut().set_class(31, 31, land);
        assert!(!super::beached(&world, 1, &sea), "a way round");
    }

    /// The scramble's second argument is 0 or 1 for a list of any length (004450ef), each about
    /// half the time.
    #[test]
    fn a_station_s_scramble_is_one_of_two() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let ones = (0..64).filter(|_| scramble_seed(&mut world) == 1).count();
        assert!((16..48).contains(&ones), "ones: {ones}");
    }

    /// `FUN_0041da0d` with 1 cuts only the low side of the box to the map: by the high corner
    /// the box is whole, its draws over 11 tiles and some off the map, by the low one it is not.
    #[test]
    fn a_shift_is_cut_at_the_low_edges_only() {
        use super::{SHIFT_TILES, tile_near};
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(3);
        let (mut off, mut low) = (0, 0);
        for _ in 0..64 {
            let (x, y) = tile_near(&mut world, (31, 1), SHIFT_TILES);
            assert!((26..=36).contains(&x) && y <= 6, "({x}, {y})");
            off += u32::from(x > 31);
            low += u32::from(y == 0);
        }
        assert!(off > 10 && low > 0, "off the map: {off}, on its edge: {low}");
    }

    /// An air transport waits with its player or an ally that has a town, the allies from the
    /// last of their list (00444fbd); none without the coin, and none out of the game.
    #[test]
    fn allies_host_from_the_last() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 4;
        let mut world = fixture.world(3);
        for (player, x) in [(2, 8.5), (3, 20.5)] {
            world.spawn(player, 4, x, 8.5, None).unwrap();
        }
        for (one, other) in [(1, 2), (2, 1), (1, 3), (3, 1)] {
            world.set_war(one, other, false);
        }
        let (players, count) = hosts(&world, 1, true);
        assert_eq!(&players[..count], &[1, 3, 2], "the last ally first");
        assert_eq!(hosts(&world, 1, false).1, 1, "alone");
        world.player_state_mut(3).defeated = true;
        let (players, count) = hosts(&world, 1, true);
        assert_eq!(&players[..count], &[1, 2], "the defeated ally hosts nobody");
    }
}
