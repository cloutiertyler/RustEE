//! A land sub-group and its transport (`EECPASGLand`'s slots 119 to 146; the other side is
//! `computer::transport_group`; `notes/computer_players.md` 5.2.26): the states it boards,
//! rides and lands in (004491dd, [`next`] and [`enter`]), who goes into which ship (slots 130
//! and 131, 00448cde and 0044ac8e), where the ships let them out (slot 137 00447184: 134 by sea
//! 0044b87d, 132 by air 0044b30d, and 145 0044b11b for ships in danger), the unloading itself
//! (00445a0f), the split that leaves behind whoever cannot come (slot 37, 00447c73), and the
//! combat manager's cover for the landing (`FUN_0046ff24`, [`super::respond::cover_landing`]):
//! above easy each time the party sets out for it (2006's entry), and at any difficulty when a
//! landing from the sea turns out to have an enemy's wall on it.

use super::groups::{
    self, ABOARD, BOARD, CARRIED, FORMATION_ASHORE, HELD_UP, IDLE, LOADING, MEMBERS_MAX, REGROUP,
    SHEDDING, STRAGGLING, Step, SubGroup, USED_MAX,
};
use super::transport_group::{
    self as transports, BY_AIR, BY_SEA, HELICOPTERS, UNLOADING, with_partner,
};
use crate::behavior::Target;
use crate::behavior::loads::First;
use crate::continents::{CLIFF, EDGE, LAND as LAND_AREA, WATER};
use crate::transport::Ferry;
use crate::units::Unit;
use crate::unload_approach::Tiles;
use crate::world::World;

/// How long a landing a ship refused is not tried again (`FUN_00446bb6`).
const USED_MS: u32 = 30_000;
/// The half side of the box a ship that cannot unload moves about in.
const LOITER_TILES: u16 = 7;
/// The share of transports in danger that sends them elsewhere (`DAT_008257b0`), and the chance
/// kept for a landing already chosen to be chosen again (`DAT_008254f0`).
const DANGER: f32 = 0.75;
const RECHOOSE: f32 = 0.1;
/// The action a laden ship with a goal still counts as at rest in (0x1389).
const RESTING: u16 = 5001;
/// How far from the task's area, squared, a landing is no longer chosen again (0x24).
const NEAR_SQUARED: i64 = 36;
/// The chance of landing at an enemy's farm (0044b30d), and the tries at a random tile.
const FARM_CHANCE: f32 = 0.2;
const TRIES: usize = 16;
/// Bodies of water two areas share (port-only bound).
const BODIES_MAX: usize = 128;

/// Whether the unit a group's record names rides in somebody (`+0x1d8`). One a Time Warp holds
/// off the map does not: it left for no container. One made anew this tick
/// does not: until the tick's end the record names the old unit, whose place in the container
/// the new one took (`ReplaceContainedUnit_005f09bb`, from `CopyFrom` 005e979b, sets the old
/// one's `+0x1d8` to 0 at 005f0a40). So a party upgraded at sea is ashore for that tick, and a
/// ship told to unload it lets it go and draws its waiting point (NeoEE, deathmatch 1121, tick
/// 6,476).
pub(super) fn contained(unit: &Unit) -> bool {
    let carried = matches!(unit.ferry, Ferry::Carried { .. });
    assert!(!carried || unit.held, "a passenger is off the map");
    assert!(unit.owner != u8::MAX, "a player's");
    carried && !groups::still_old(unit)
}

/// Slot 123 (00447a2a): the members inside a container that lists them (0044e4e0), whichever it
/// is: a ship that is no longer the party's transport's, or never was, counts as its own do.
pub(super) fn aboard(world: &World<'_>, land: &SubGroup) -> usize {
    let members = land.members.iter().filter_map(|m| world.unit(m.id));
    let count = members.filter(|u| contained(u)).count();
    assert!(count <= land.members.len(), "members only");
    assert!(land.carrier == 0, "passengers");
    count
}

/// How many ride in a transport group's member `ship` (`FUN_0042e347` of its record's unit). None
/// in one made anew this tick ([`groups::made_anew`]): the record names the old ship until the
/// tick's end, and the new one took every passenger over (`FUN_00638b72`, from `CopyFrom`
/// 005e979b).
pub(super) fn carried(world: &World<'_>, ship: u32) -> u32 {
    let count = if groups::made_anew(world, ship) { 0 } else { world.aboard(ship).0 };
    assert!(count <= world.aboard(ship).0, "no more than the port's one unit holds");
    assert!(count == 0 || world.unit(ship).is_some(), "aboard a ship that is there");
    count
}

/// Condition 4000: every member aboard.
pub(super) fn all_aboard(world: &World<'_>, land: &SubGroup) -> bool {
    let all = land.count() > 0 && aboard(world, land) == land.members.len();
    assert!(land.carrier == 0, "passengers");
    assert!(!all || !land.members.is_empty(), "somebody rides");
    all
}

/// Slot 125 (00447ab9): the room the members that carry nobody need in a carrier of transport
/// kind `kind`.
pub(super) fn population(world: &World<'_>, land: &SubGroup, kind: usize) -> u32 {
    let members = land.members.iter().filter_map(|m| world.unit(m.id));
    let room = members
        .filter(|u| world.class_of(u).transport_capacity == 0 && world.class_of(u).fits[kind])
        .map(|u| world.kind(u.owner, u.class).population)
        .sum();
    assert!(kind < crate::transport::KINDS.len(), "a transport kind");
    assert!(room == 0 || land.count() > 0, "members only");
    room
}

/// Slot 129's count (slot 124, 00447a72): the members a transport of type `carrier` cannot
/// take.
pub(super) fn uncarriable(world: &World<'_>, player: u8, land: &SubGroup, carrier: u8) -> usize {
    let (_, count) = refused_by(world, player, land, carrier);
    assert!(carrier == BY_AIR || carrier == BY_SEA, "a transport's type");
    assert!(count <= land.members.len(), "members only");
    count
}

/// Slot 129 (00448b9a): the available members ashore, from the back, that a transport of type
/// `carrier` cannot take: carriers, a class its kind does not fit, and those standing where it
/// cannot fetch them, a ship from water, a cliff, an edge or no area, a flier from water or no
/// area.
fn refused_by(
    world: &World<'_>,
    player: u8,
    land: &SubGroup,
    carrier: u8,
) -> ([u32; MEMBERS_MAX], usize) {
    let by_air = carrier == BY_AIR;
    let kind = if by_air { HELICOPTERS } else { groups::NAVAL };
    let (mut ids, all) = ashore(world, land, Some(player));
    let mut count = 0usize;
    for at in 0..all {
        let Some(unit) = world.unit(ids[at]) else { continue };
        let class = world.class_of(unit);
        let area = world.continents().area(world.record_at(signed(groups::tile_of(unit))));
        let reached = area.is_some_and(|a| match a.kind {
            WATER => false,
            CLIFF | EDGE => by_air,
            _ => true,
        });
        if class.transport_capacity > 0 || !class.fits[kind] || !reached {
            ids[count] = ids[at];
            count += 1;
        }
    }
    assert!(count <= all, "of those ashore");
    assert!(carrier == BY_AIR || carrier == BY_SEA, "a transport's type");
    (ids, count)
}

/// Slot 128 (00448b46): the members in no container, from the back; with `ready` only those of
/// that player available for orders, as slots 129, 131 and 139 ask.
fn ashore(world: &World<'_>, land: &SubGroup, ready: Option<u8>) -> ([u32; MEMBERS_MAX], usize) {
    let mut ids = [0u32; MEMBERS_MAX];
    let mut count = 0usize;
    for member in land.members.iter().rev() {
        let available = ready.is_none_or(|player| groups::ready(world, player, member));
        if available && world.unit(member.id).is_some_and(|u| !contained(u)) {
            ids[count] = member.id;
            count += 1;
        }
    }
    assert!(count <= land.members.len(), "members only");
    assert!(land.carrier == 0, "land's");
    (ids, count)
}

/// Who goes into which ship, and who is left.
struct Pack {
    /// Passengers in the order they are taken, with their ship's place among the ships.
    taken: [(u32, u16); MEMBERS_MAX],
    count: usize,
    left: [u32; MEMBERS_MAX],
    left_count: usize,
}

/// Whom a walk over a land sub-group's members packs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Packed {
    /// Slot 131's: the members that can take orders.
    Ready,
    /// Slot 128's (00448b46), for slots 127 and 130: every one in no container.
    Ashore,
}

/// The walk slots 127, 130 and 131 share over the members in no container: those the first
/// ship's class test refuses (class slot 63, 0060a1fe) are left first, from the last member;
/// each ship in turn then takes passengers, from the first member, until the next would pass its
/// capacity, whoever rides already counted (00448929: the capacity less the room left); the rest
/// are left after the refused, from the first.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
fn pack(world: &World<'_>, player: u8, land: &SubGroup, ships: &[u32], whom: Packed) -> Pack {
    let mut pack =
        Pack { taken: [(0, 0); MEMBERS_MAX], count: 0, left: [0; MEMBERS_MAX], left_count: 0 };
    let Some(host) = ships.first().and_then(|s| world.index_of(*s)) else { return pack };
    let aboard = |at: usize| ships.get(at).map_or(0, |id| world.aboard(*id).1);
    let members = &land.members[..];
    let asked = |member: &groups::Member| match whom {
        Packed::Ready => groups::ready(world, player, member),
        Packed::Ashore => world.unit(member.id).is_some_and(|u| !contained(u)),
    };
    // The class test asks nothing of the unit's life (0060a1fe), so slot 128's walk keeps room
    // for a dead member, which never comes aboard.
    let refused = |index: u32| index == host || !world.takes_ashore(host, index);
    for member in members.iter().rev().filter(|m| asked(m)) {
        if world.index_of(member.id).is_some_and(refused) {
            pack.left[pack.left_count] = member.id;
            pack.left_count += 1;
        }
    }
    let (mut ship, mut filled) = (0usize, aboard(0));
    for member in members.iter().filter(|m| asked(m)) {
        let Some(index) = world.index_of(member.id).filter(|i| !refused(*i)) else { continue };
        let unit = &world.units()[crate::map::index(index)];
        let need = world.kind(unit.owner, unit.class).population;
        let capacity =
            |id: u32| world.unit(id).map_or(0, |s| world.kind(s.owner, s.class).transport_capacity);
        while ship < ships.len() && filled + need > capacity(ships[ship]) {
            (ship, filled) = (ship + 1, aboard(ship + 1));
        }
        if ship < ships.len() {
            filled += need;
            pack.taken[pack.count] = (member.id, u16::try_from(ship).expect("a bounded fleet"));
            pack.count += 1;
        } else {
            pack.left[pack.left_count] = member.id;
            pack.left_count += 1;
        }
    }
    assert!(pack.count + pack.left_count <= land.members.len(), "each member once");
    assert!(ship <= ships.len(), "a ship or none left");
    pack
}

/// The transport's living ships in the order slots 127 and 130 fill them, the last first.
fn fleet(world: &World<'_>, transport: &SubGroup) -> ([u32; MEMBERS_MAX], usize) {
    let mut ids = [0u32; MEMBERS_MAX];
    let mut count = 0usize;
    for member in transport.members.iter().rev() {
        if world.unit(member.id).is_some_and(|u| u.alive && u.hit_points > 0) {
            ids[count] = member.id;
            count += 1;
        }
    }
    assert!(count <= transport.members.len(), "members only");
    assert!(transport.carrier != 0, "a transport");
    (ids, count)
}

/// Whether `unit`'s order (`+0x1ec`) is a transport's load goal, which conditions 4009 (cast at
/// 004488a2) and slot 139 (00447f1e) ask of a passenger: the clone it holds, also once its ship
/// has dropped the load and let its set go (`crate::behavior::loads`), and not a garrison's. One
/// whose script has no passenger actions holds none, and is bound for the ship instead **[port]**.
fn ordered_aboard(world: &World<'_>, unit: &Unit) -> bool {
    let order = unit.order_goal().target;
    let clone = matches!(order, Target::Board { garrison: false, .. } | Target::Load { .. });
    let walks = !world.has_passenger_actions(unit) && matches!(unit.ferry, Ferry::Boarding { .. });
    assert!(!walks || !unit.held, "a passenger still ashore");
    assert!(unit.owner != u8::MAX, "a player's");
    clone || walks
}

/// Condition 4009 (slot 127, 00448667): a packed member and its ship both without waypoints,
/// the member's order no load goal ([`ordered_aboard`]): its load was lost, or never given. A
/// member that still holds the goal of a ship gone idle has not lost it: it asks how its ship is
/// doing and goes idle itself (mixed games 5013, tick 9581, and 310, tick 11845). Both must also
/// have had their path (`+0x33e`), a byte the constructor (005ecd26) sets and nothing clears.
fn lost_load(world: &World<'_>, player: u8, land: &SubGroup, transport: &SubGroup) -> bool {
    let (ships, count) = fleet(world, transport);
    let pack = pack(world, player, land, &ships[..count], Packed::Ashore);
    let lost = pack.taken[..pack.count].iter().any(|(id, ship)| {
        let host = world.unit(ships[usize::from(*ship)]);
        let unit = world.unit(*id);
        host.is_some_and(|u| u.waypoints_left() == 0)
            && unit.is_some_and(|u| u.waypoints_left() == 0 && !ordered_aboard(world, u))
    });
    assert!(!lost || pack.count > 0, "a packed member");
    assert!(pack.count <= MEMBERS_MAX, "bounded");
    lost
}

/// Slot 131 (`BoardTransport` 0044ac8e): the transport's available ships take the available
/// members packed into them, the last packed ship first, each with a new load goal, whatever it
/// was doing, whose copies its passengers take; whoever is left walks to the first ship's
/// meeting point, or to its tile when nobody goes into it, aiming at the tile's corner
/// (0044b01e), and a split is posted for them.
/// A load goal given marks the land sub-group boarding (`+0x240` = 1).
pub(super) fn board(
    world: &mut World<'_>,
    step: &mut Step,
    land: &mut SubGroup,
    transport: &SubGroup,
) {
    let (orders, left, loaded) = take_aboard(world, step.player, land, transport);
    if loaded {
        land.boarding = 1;
    }
    step.orders += orders;
    if left {
        let land = usize::from(transport.partner) - 1;
        world.groups.post((step.player, step.slot, land), groups::Posted::Split);
    }
    assert!(orders > 0 || !left, "whoever is left is sent");
    assert!(land.carrier == 0, "passengers");
}

/// [`board`]'s orders for `player`: how many were given, whether somebody is left ashore, and
/// whether a ship took passengers (0044ac8e's answer, `local_9`).
pub(super) fn take_aboard(
    world: &mut World<'_>,
    player: u8,
    land: &SubGroup,
    transport: &SubGroup,
) -> (u32, bool, bool) {
    let (mut ships, count) = transports::ships(world, player, transport);
    let mut orders = 0u32;
    let mut loaded = false;
    if count == 0 {
        return (0, false, false);
    }
    // The list is walked from its back, and was filled from the members' back.
    ships[..count].reverse();
    let pack = pack(world, player, land, &ships[..count], Packed::Ready);
    let mut meeting = None;
    // The first ship is tried even with nobody to take.
    let packed = pack.taken[..pack.count].last().map_or(1, |(_, ship)| usize::from(*ship) + 1);
    for at in (0..packed).rev() {
        let mut ids = [0u32; MEMBERS_MAX];
        let mut listed = 0usize;
        for (id, ship) in &pack.taken[..pack.count] {
            if usize::from(*ship) == at {
                ids[listed] = *id;
                listed += 1;
            }
        }
        let side = if listed > 0 {
            loaded = true;
            orders += u32::try_from(listed + 1).expect("bounded");
            world.load_list(player, &ids[..listed], ships[at], First::Anew)
        } else {
            None
        };
        // The load goal's tile for its passengers (`+0x5c`); an empty ship is met where it is.
        meeting = side.or_else(|| world.unit(ships[at]).map(groups::tile_of));
    }
    for id in &pack.left[..pack.left_count] {
        if let Some((x, y)) = meeting {
            let goal = ([f32::from(x), f32::from(y), 0.0], crate::behavior::Facing::NONE);
            super::formation::order_point(world, player, *id, goal);
            orders += 1;
        }
    }
    assert!(packed <= count, "the ships asked");
    assert!(land.carrier == 0, "passengers");
    (orders, pack.left_count > 0, loaded)
}

/// The land machine's states with a transport (004491dd).
pub(super) fn next(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    threatened: bool,
) -> u16 {
    let transport = transports::partner(world, step, sub);
    // Condition 4005: one with units or a request; its ships lost, its removal waits.
    let boards =
        transport.as_ref().is_some_and(|t| transports::manned(world, step.player, &t.view()));
    let riding = aboard(world, sub);
    let all = sub.count() > 0 && riding == sub.members.len();
    let state = sub.state;
    let next = match state {
        // Condition 4005 failing.
        BOARD | LOADING | HELD_UP if !boards => IDLE,
        // Condition 4008: the ships are here, or no request holds them up.
        BOARD if transport.as_ref().is_some_and(ready) => LOADING,
        BOARD if threatened => HELD_UP,
        BOARD if groups::active(world, step, sub) => BOARD,
        BOARD => IDLE,
        LOADING => loading(
            world,
            step,
            sub,
            (transport.as_ref().expect("just tested"), riding, threatened),
        ),
        REGROUP => regroup(world, step, sub, (transport.as_ref(), riding)),
        HELD_UP if !threatened => LOADING,
        HELD_UP if !groups::active(world, step, sub) => IDLE,
        HELD_UP => {
            let lost = lost_load(world, step.player, sub, transport.as_ref().expect("just tested"));
            if lost { LOADING } else { HELD_UP }
        }
        ABOARD if riding == 0 => IDLE,
        // Conditions 4010 and 5001.
        ABOARD if choose(world, step, sub) || stalled(world, step, sub) => STRAGGLING,
        ABOARD if all => ABOARD,
        ABOARD => SHEDDING,
        STRAGGLING => straggling(sub, riding),
        // Condition 5003, the units' position off the map, never holds (see `groups::plan_route`).
        CARRIED => IDLE,
        SHEDDING if riding > 0 => ABOARD,
        _ => IDLE,
    };
    if next == IDLE && riding == 0 && [ABOARD, STRAGGLING, SHEDDING].contains(&state) {
        world.groups.count_landed(step.player);
    }
    assert!(sub.carrier == 0, "land's machine");
    assert!(next != LOADING || transport.is_some(), "a transport to load");
    next
}

/// State 2007 (00449a89): with everyone aboard (4000) the ride again, else 0 with nobody aboard
/// (4002), else those ashore are left. 4000 comes first and compares the counts alone
/// (0044c98e), so a party that has lost its last member rides once more, and that entry has the
/// landing covered again.
fn straggling(sub: &SubGroup, riding: usize) -> u16 {
    assert!(riding <= sub.members.len(), "members only");
    assert!(sub.state == STRAGGLING, "stragglers");
    match riding {
        _ if riding == sub.members.len() => ABOARD,
        0 => IDLE,
        _ => SHEDDING,
    }
}

/// Condition 4008 (the transport's slot 4).
fn ready(transport: &SubGroup) -> bool {
    assert!(transport.carrier != 0, "a transport");
    groups::request_filled(&transport.view())
}

/// State 1007 (0044940b to 00449497): with neither the task (1002) nor anyone aboard (4004), 0 is
/// entered, which lets the transport go, and entered again, as no transport is left; with none
/// (4005), or one whose type can take nobody (5004), 0; else those left load again.
fn regroup(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    (transport, riding): (Option<&SubGroup>, usize),
) -> u16 {
    assert!(sub.state == REGROUP, "regrouping");
    assert!(riding <= sub.members.len(), "members only");
    if !groups::active(world, step, sub) && riding == 0 {
        groups::enter(world, step, sub, IDLE);
        step.again = true;
        return IDLE;
    }
    let boards = transport.filter(|t| transports::manned(world, step.player, &t.view()));
    let takes = boards
        .is_some_and(|t| uncarriable(world, step.player, sub, t.carrier) != sub.members.len());
    if takes { LOADING } else { IDLE }
}

/// State 2005: back to 0 with neither the task (1002) nor anyone aboard (4004); to 1007, which
/// splits them off, when the ships have no room for somebody ashore (4007 failing, 00449526, its
/// 0x3ef in EBX pushed at 00449bae); away (2006) when they hold everyone (4000); a lost load is
/// given again (4009); enemies hold it up.
fn loading(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    (transport, riding, threatened): (&SubGroup, usize, bool),
) -> u16 {
    if !groups::active(world, step, sub) && riding == 0 {
        return IDLE;
    }
    let (ships, count) = fleet(world, transport);
    let left = pack(world, step.player, sub, &ships[..count], Packed::Ashore).left_count;
    if left > 0 {
        return REGROUP;
    }
    // Nobody at all is everybody aboard: 4000 compares the counts alone (0044c98e).
    if riding == sub.members.len() {
        return ABOARD;
    }
    if lost_load(world, step.player, sub, transport) {
        step.again = true;
        return LOADING;
    }
    assert!(riding <= sub.members.len(), "members only");
    assert!(sub.state == LOADING, "loading");
    if threatened { HELD_UP } else { LOADING }
}

/// The entries of 2005 (slot 135, 0044c1dc: the transport boards again), 2006 ([`ride`]) and
/// 9002 (formation 11 and slot 31: whoever is ashore splits off).
pub(super) fn enter(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    match sub.state {
        LOADING => {
            with_partner(world, step, sub, |world, step, land, transport| {
                transports::board_again(world, step, transport, land);
            });
        }
        ABOARD => {
            world.groups.count_ride(step.player, false);
            let _ = with_partner(world, step, sub, ride);
        }
        _ => {
            world.groups.count_ride(step.player, true);
            sub.formation = FORMATION_ASHORE;
            world.groups.post((step.player, step.slot, step.at), groups::Posted::Split);
        }
    }
    assert!([LOADING, ABOARD, SHEDDING].contains(&sub.state), "an entry of these");
    assert!(sub.carrier == 0, "land's");
}

/// State 2006's entry: a landing chosen when there is none or a ship just refused it (00447118),
/// the combat manager's ships and aircraft called to it above easy (`+0xba4`, `FUN_0046ff24` at
/// 00448f51), the ships sent to unload there, and the boarding over (`+0x240` 2, 00449164). A
/// ship that sails takes its passengers through the same entry (0044fadc, slot 59), so its
/// riders land with their scans whole.
pub(super) fn ride(
    world: &mut World<'_>,
    step: &mut Step,
    land: &mut SubGroup,
    transport: &mut SubGroup,
) {
    if land.landing == (0, 0) || refused(land, step.now) {
        let _ = find_landing(world, step, land, transport);
    }
    if step.above_easy {
        cover(world, step, land, transport);
    }
    // With no landing found the ships are still told to unload, at the map's corner.
    unload(world, step, land, transport);
    land.boarding = 2;
    assert!(land.carrier == 0 && transport.carrier != 0, "passengers and ships");
    assert!(land.state == ABOARD, "riding");
}

/// `FUN_0046ff24` for the landing as it stands. The original's sub-groups are objects, which the
/// answer sees as they are by now: it may make a group of the units at hand, and those of a party
/// just aboard (2006, set before the entry runs) are none (00495a9f). So both sides of the
/// crossing, which the update holds copies of, go back to their places first and are read again
/// after (NeoEE, mixed game 5013, tick 3711).
fn cover(world: &mut World<'_>, step: &mut Step, land: &mut SubGroup, transport: &mut SubGroup) {
    let Some(manager) = step.manager.as_mut() else { return };
    assert!(land.carrier == 0 && transport.carrier != 0, "a landing party aboard a transport");
    assert!(land.partner != 0 && transport.partner != 0, "which name each other");
    let of = |partner: u16| (step.player, step.slot, usize::from(partner) - 1);
    let (land_at, transport_at) = (of(transport.partner), of(land.partner));
    world.groups.put(land_at, land);
    world.groups.put(transport_at, transport);
    let by_air = transport.carrier == BY_AIR;
    super::respond::cover_landing(world, manager, (land.landing, by_air));
    *land = world.groups.sub(land_at);
    *transport = world.groups.sub(transport_at);
}

/// Whether the landing was refused within its time (00447118); one whose time is over is
/// forgotten.
fn refused(land: &mut SubGroup, now: u32) -> bool {
    let count = usize::from(land.used_count);
    let Some(at) = land.used().iter().position(|(tile, _)| *tile == land.landing) else {
        return false;
    };
    if now < land.used[at].1 {
        return true;
    }
    land.used.copy_within(at + 1..count, at);
    land.used[count - 1] = ((0, 0), 0);
    land.used_count -= 1;
    assert!(usize::from(land.used_count) < count, "forgotten");
    assert!(count <= USED_MAX, "a bounded list");
    false
}

/// `FUN_00446bb6`: the landing is refused for thirty seconds, its entry's time renewed or a new
/// entry pushed at the back. The game stops past [`USED_MAX`].
fn refuse(land: &mut SubGroup, now: u32) {
    let until = now.saturating_add(USED_MS);
    let count = usize::from(land.used_count);
    assert!(count <= USED_MAX, "a bounded list");
    if let Some(at) = land.used().iter().position(|(tile, _)| *tile == land.landing) {
        land.used[at].1 = until;
        return;
    }
    crate::room::place("landings refused", count, USED_MAX);
    land.used[count] = (land.landing, until);
    land.used_count += 1;
    assert!(usize::from(land.used_count) <= USED_MAX, "a bounded list");
    assert!(land.used().last() == Some(&(land.landing, until)), "kept at the back");
}

/// The transport's unloading at the landing (mixin slot 9, 00445a0f): each member, standing by
/// or not, from the back, with somebody aboard and able to unload where its goal would goes to;
/// the landing is refused for the other laden ones. Those and the empty go to the corner of a
/// random tile of the box round it, the last listed first, y drawn first. The orders are
/// `OrderUnit`'s (0045cbea), which a unit off the map or frozen refuses, its tile drawn; the
/// air's (00442ad8) counts none among the think's orders. One made anew this tick is empty to it
/// ([`carried`]) and, its record's unit dead, takes no order, its tile drawn.
fn unload(world: &mut World<'_>, step: &mut Step, land: &mut SubGroup, transport: &mut SubGroup) {
    let point = land.landing;
    let counted = u32::from(transport.carrier == BY_SEA);
    let mut idle = [0u32; MEMBERS_MAX];
    let mut idle_count = 0usize;
    for member in transport.members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        if carried(world, member.id) > 0 {
            let approach = world.unload_point(index, signed(point));
            if world.accepts(index, approach.point) {
                let unit = world.units()[crate::map::index(index)];
                if unit.hit_points > 0 && !contained(&unit) && !unit.frozen {
                    world.push_unload(index, approach);
                    step.orders += counted;
                }
                continue;
            }
            refuse(land, step.now);
            let point = approach.point;
            let tile = (
                u32::try_from(point.0).unwrap_or(u32::MAX),
                u32::try_from(point.1).unwrap_or(u32::MAX),
            );
            let why = world.unload_refusal(index, tile);
            let wide = |(x, y): (u16, u16)| (u32::from(x), u32::from(y));
            let last = [tile, wide(land.far), wide(land.location)];
            world.groups.count_refused(step.player, (land.used_count, why), last);
        }
        idle[idle_count] = member.id;
        idle_count += 1;
    }
    for ship in idle[..idle_count].iter().rev() {
        let (x, y) = transports::tile_near(world, point, LOITER_TILES);
        let goal = ([f32::from(x), f32::from(y), 0.0], crate::behavior::Facing::NONE);
        let anew = groups::made_anew(world, *ship);
        let takes = |u: &Unit| u.hit_points > 0 && !contained(u) && !u.frozen && !anew;
        if world.unit(*ship).is_some_and(takes) {
            super::formation::order_point(world, step.player, *ship, goal);
            step.orders += counted;
        }
    }
    transport.passage = UNLOADING;
    assert!(idle_count <= transport.members.len(), "ships only");
    assert!(u32::from(point.0) < world.map().side(), "a tile of the map");
}

/// Slot 137 for the land sub-group at `step.at` with its transport: condition 4010, and the end
/// of slot 97 once a crossing has its transport. Whether the landing changed.
pub(super) fn choose(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> bool {
    let mut changed = false;
    with_partner(world, step, sub, |world, step, land, transport| {
        changed = find_landing(world, step, land, transport);
    });
    assert!(sub.carrier == 0, "land's");
    assert!(!changed || sub.partner != 0, "with its transport");
    changed
}

/// Condition 5001 (0044c9b2): a member of the transport, standing by or not, that carries
/// somebody and has no waypoint left, with no goal or in action 5001, has the landing cleared and
/// chosen again.
fn stalled(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> bool {
    let mut found = false;
    with_partner(world, step, sub, |world, step, land, transport| {
        let members = &transport.members[..];
        found = members.iter().filter_map(|m| world.unit(m.id)).any(|u| {
            let rests = !u.goal.is_some() || u.action == RESTING;
            rests && u.waypoints_left() == 0 && carried(world, u.id) > 0
        });
        if found {
            land.landing = (0, 0);
            let _ = find_landing(world, step, land, transport);
        }
    });
    assert!(sub.state == ABOARD, "riding");
    assert!(!found || sub.partner != 0, "with its transport");
    found
}

/// Slot 137 (00447184): the landing by the transport's type; whether it changed.
fn find_landing(
    world: &mut World<'_>,
    step: &mut Step,
    land: &mut SubGroup,
    transport: &mut SubGroup,
) -> bool {
    let before = land.landing;
    if transport.carrier == BY_SEA {
        by_sea(world, step, land, transport);
    } else {
        by_air(world, step, land);
    }
    assert!(land.landing != (0, 0) || before == (0, 0) || !land.active, "not lost");
    assert!(transport.carrier != 0, "a transport");
    land.landing != before
}

/// Slot 134 (0044b87d): the landing from the sea. One chosen before stands unless the ships are
/// in danger (then slot 145), or, with no far point and a draw of at most 0.1, the task's area
/// is at hand. The units' position is asked unforced (0044b924), so its cache may answer.
/// Chosen anew, it is the tile of the shore nearest the far point between the area
/// to land in (slot 138) and the units' own (slot 141), else the area's nearest tile; a tile
/// taken (slot 142) gives the task up for a random land area's tile.
fn by_sea(world: &mut World<'_>, step: &mut Step, land: &mut SubGroup, transport: &mut SubGroup) {
    let (here, known) = groups::locate(world, step.now, land, false);
    let here = signed(here);
    let own = groups::most_common_area(world, &land.members);
    let goal = world.area_at((land.location.0.into(), land.location.1.into()));
    if !known {
        land.landing = land.point;
        return;
    }
    if land.landing != (0, 0) {
        if land.far != (0, 0) || world.random_quotient() > RECHOOSE {
            let danger = if land.state == ABOARD {
                transports::danger(world, transport)
            } else {
                members_in_danger(world, land)
            };
            if danger >= DANGER {
                reland(world, step, land, transport);
                return;
            }
            if !laden_at_rest(world, transport) {
                return;
            }
        } else if goal != 0
            && squared(nearest(world, goal, here), here) > NEAR_SQUARED
            && !laden_at_rest(world, transport)
        {
            return;
        }
    }
    let area = landing_area(world, land, (own, goal));
    if area == 0 {
        return;
    }
    let far = signed(land.far);
    let chosen = shore(world, land, (area, own), (far, far)).unwrap_or_else(|| {
        let from = if own == goal { signed(land.location) } else { here };
        nearest(world, area, from)
    });
    land.landing = unsigned(chosen);
    if !unused(world, land, chosen) {
        if walled(world, step.player, land.landing) {
            cover(world, step, land, transport);
        }
        give_up(world, land);
    }
    assert!(land.carrier == 0, "land's");
}

/// Slot 17 of a land sub-group (004471d1) outside 2006, where the transport's stands for it:
/// the share of its members in danger (the base's 0045abc1), each by its own slot 12.
fn members_in_danger(world: &World<'_>, land: &SubGroup) -> f32 {
    let members = &land.members[..];
    let endangered =
        members.iter().filter(|m| super::prophets::endangered(world, land, m.id)).count();
    if endangered == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_precision_loss, reason = "a bounded sub-group's members")]
    let share = endangered as f32 / land.count() as f32;
    assert!(land.state != ABOARD, "the transport's danger while riding");
    assert!(share > 0.0 && share <= 1.0, "a share");
    share
}

/// Whether a ship of `transport` stands idle (its goal 5000) with somebody aboard and no search
/// for its path waiting (`IsUnitPathQueued` 004a151c, which answers 0 for a waiting one, and
/// `HasAutoPath` 004a14ce): it has nowhere to go, so 0044b87d chooses the landing again.
fn laden_at_rest(world: &World<'_>, transport: &SubGroup) -> bool {
    let ships = &transport.members[..];
    let found = ships.iter().filter_map(|m| world.unit(m.id)).any(|ship| {
        ship.action == crate::behavior::action::IDLE
            && carried(world, ship.id) > 0
            && !world.path_queued(ship.id)
            && !world.route_queued(ship.id)
    });
    assert!(transport.carrier != 0, "a transport");
    assert!(!found || transport.count() > 0, "one of its ships");
    found
}

/// Whether `unit` is on `tile`'s list: a building is listed on every tile of its footprint
/// (`AddBuildingFootprintToTiles_00636b26`), from its low corner; any other unit on its own.
fn listed_on(world: &World<'_>, unit: &Unit, tile: (u32, u32)) -> bool {
    let class = world.class_of(unit);
    let side = u32::from(crate::contacts::footprint(class.unit_class, class.tile_size)).max(1);
    let (x, y) = unit.corner(side);
    let covers = (x..x + side).contains(&tile.0) && (y..y + side).contains(&tile.1);
    let listed = unit.listed != 0 && covers;
    assert!(side <= 16, "a footprint");
    assert!(side > 1 || covers == (unit.tile() == tile), "its own tile");
    listed
}

/// Whether a wall piece (class `+0x612`) of a player that `player` is at war with stands on
/// `tile` (0044b87d's walk of the tile's list), standing or fallen and not yet deleted, one
/// replaced this tick among them ([`World::replaced_on`]).
fn walled(world: &World<'_>, player: u8, tile: (u16, u16)) -> bool {
    let tile = (u32::from(tile.0), u32::from(tile.1));
    let enemy_wall = |unit: &Unit| {
        unit.owner != player && world.is_wall_piece(unit.class) && world.at_war(player, unit.owner)
    };
    let found = world
        .kept_units()
        .any(|(_, unit)| !unit.held && listed_on(world, unit, tile) && enemy_wall(unit))
        || world.replaced_on(tile).any(|old| enemy_wall(&old));
    assert!(player != 0, "the world lands nowhere");
    assert!(tile.0 < world.map().side() || !found, "on the map");
    found
}

/// Slot 138 (00447227): the area to land in: the task's when the units' most common one is it
/// and land, else the land area nearest the far point, or the location without one.
fn landing_area(world: &World<'_>, land: &SubGroup, (own, goal): (u16, u16)) -> u16 {
    let is_land = |id: u16| world.continents().area(id).is_none_or(|a| a.kind == LAND_AREA);
    if own == goal && is_land(own) {
        return goal;
    }
    let point = signed(if land.far == (0, 0) { land.location } else { land.far });
    let record = world.record_at(point);
    if record == 0 || world.continents().area(record).is_some_and(|a| a.kind == LAND_AREA) {
        return record;
    }
    // `FUN_004258f9`: the nearest tile of the land areas touching it, the lowest id's of two as
    // near (`Continents::touching`).
    let mut best: Option<((i32, i32), i64)> = None;
    for id in world.continents().touching(record) {
        if world.continents().area(id).is_none_or(|a| a.kind != LAND_AREA) {
            continue;
        }
        let tile = nearest(world, id, point);
        let distance = squared(tile, point);
        if best.is_none_or(|(_, least)| distance < least) {
            best = Some((tile, distance));
        }
    }
    let chosen = best.map_or(record, |(tile, _)| world.record_at(tile));
    assert!(chosen != 0, "an area's tile");
    assert!(best.is_none() || chosen != record, "a land area beside");
    chosen
}

/// Slot 141 (00448943): of `area`'s tiles on the body of water at `reference` (or, at no body,
/// on those both areas hold; with none of those either, next to the area `beside`), the nearest to the point no unit stands on and no ship
/// refused: the list sorted farthest first and taken from its back. The distance is to
/// `reference`, or to `own` when both areas are one.
fn shore(
    world: &World<'_>,
    land: &SubGroup,
    (area, beside): (u16, u16),
    (reference, own): ((i32, i32), (i32, i32)),
) -> Option<(i32, i32)> {
    if area == 0 || beside == 0 {
        return None;
    }
    let mut tiles = Tiles::new();
    let body = world.body_at(reference, true);
    if body == 0 {
        let mut bodies = [0u16; BODIES_MAX];
        let count = world.shared_bodies((area, beside), &mut bodies);
        if count == 0 {
            world.tiles_next_to(area, beside, &mut tiles);
        } else {
            world.tiles_of_bodies(area, &bodies[..count], &mut tiles);
        }
    } else {
        world.tiles_of_body(area, body, &mut tiles);
    }
    let from = if area == beside { own } else { reference };
    let found = first_unused(world, land, &mut tiles, from);
    assert!(found.is_none_or(|t| t.0 >= 0 && t.1 >= 0), "on the map");
    assert!(tiles.as_slice().len() >= usize::from(found.is_some()), "a listed tile");
    found
}

/// The listed tile nearest `from` that is free (the library's sort, farthest first, walked from
/// the back).
fn first_unused(
    world: &World<'_>,
    land: &SubGroup,
    tiles: &mut Tiles,
    from: (i32, i32),
) -> Option<(i32, i32)> {
    let count = tiles.as_slice().len();
    crate::stl_sort::sort(&mut tiles.tiles[..count], &|a, b| squared(*a, from) > squared(*b, from));
    let found = tiles.as_slice().iter().rev().copied().find(|tile| unused(world, land, *tile));
    assert!(count > 0 || found.is_none(), "a listed tile");
    assert!(count <= tiles.tiles.len(), "a bounded list");
    found
}

/// Slot 142 (`IsUnusedLandingPoint` 0044a9c5): a tile of the map neither deep water nor cliff,
/// with no unit on it that blocks or is an obstacle, a body not yet deleted among them and one
/// replaced this tick (the walk asks nothing of hit points), and not among the landings refused.
fn unused(world: &World<'_>, land: &SubGroup, tile: (i32, i32)) -> bool {
    let (Ok(x), Ok(y)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { return false };
    let Some(ground) = world.map().tile(x, y) else { return false };
    let barred = [crate::map::TILE_CLASS_DEEP_WATER, crate::map::TILE_CLASS_CLIFF];
    let bars = |unit: &Unit| {
        let class = world.class_of(unit);
        class.blocks || class.path_obstacle
    };
    let free = !barred.contains(&ground.class)
        && land.used().iter().all(|(used, _)| signed(*used) != tile)
        && !world
            .kept_units()
            .any(|(_, unit)| !unit.held && bars(unit) && listed_on(world, unit, (x, y)))
        && !world.replaced_on((x, y)).any(|old| bars(&old));
    assert!(!free || ground.class != crate::map::TILE_CLASS_CLIFF, "no cliff");
    assert!(x < world.map().side(), "on the map");
    free
}

/// The task given up at a landing taken: inactive, its location a random tile of a random land
/// area (`PickRandomContinent` 00426168 with 1, then its slot 8), or the point without one; and
/// the landing that new location (0044bc13 by sea, 0044b82c by air), not the tile taken.
fn give_up(world: &mut World<'_>, land: &mut SubGroup) {
    land.active = false;
    land.object = super::location_object::LocationObject::None;
    let Some(chosen) = random_land(world) else {
        // The point's location whole (0044b80e, 0044bbf8).
        (land.location, land.landing) = (land.point, land.point);
        land.object = land.point_object;
        return;
    };
    land.location = unsigned(super::towns::area_random_point(world, chosen));
    land.landing = land.location;
    assert!(!land.active, "given up");
    assert!(chosen != 0, "an area of the map");
}

/// `PickRandomContinent` (00426168) with 1: one of the land areas by a draw, listed from the
/// last; `None`, with no draw, on a map without any.
pub(super) fn random_land(world: &mut World<'_>) -> Option<u16> {
    let is_land = |world: &World<'_>, id: u16| {
        world.continents().area(id).is_some_and(|a| a.kind == LAND_AREA)
    };
    let last = world.continents().count();
    let count = (1..=last).filter(|id| is_land(world, *id)).count();
    let drawn = world.random_integer(0, u32::try_from(count.checked_sub(1)?).expect("bounded"));
    let chosen = (1..=last).rev().filter(|id| is_land(world, *id)).nth(drawn as usize);
    assert!(chosen.is_some(), "a drawn area");
    assert!(count <= usize::from(last), "areas of the map");
    chosen
}

/// Slot 132 (0044b30d): the landing from the air, chosen when there is none or it is taken (the
/// units' position asked unforced, 0044b3f1): two
/// ways in a shuffled order, each with a draw: at the enemy's farm in the task's area when the
/// draw is at most 0.2, and a random free tile of the area; else its free tile nearest the
/// units, else its nearest tile; that one taken too, the task is given up.
fn by_air(world: &mut World<'_>, step: &Step, land: &mut SubGroup) {
    let standing = land.landing != (0, 0) && unused(world, land, signed(land.landing));
    let (here, known) = groups::locate(world, step.now, land, false);
    let here = signed(here);
    let area = world.record_at(signed(land.location));
    let Some(record) = world.continents().area(area).copied() else { return };
    if standing || !known {
        return;
    }
    let mut ways = [true, false];
    super::selector::shuffle(world, &mut ways);
    for farm in ways.iter().rev().copied() {
        let drawn = world.random_fraction();
        let found = if !farm {
            if record.kind == WATER { None } else { random_free(world, land, area) }
        } else if drawn <= FARM_CHANCE {
            enemy_farm(world, step.enemy, area)
        } else {
            None
        };
        if let Some(tile) = found {
            land.landing = unsigned(tile);
            return;
        }
    }
    let mut tiles = Tiles::new();
    world.tiles_next_to(area, 0, &mut tiles);
    tiles.tiles[..crate::map::index(tiles.count)].reverse();
    let chosen =
        first_unused(world, land, &mut tiles, here).unwrap_or_else(|| nearest(world, area, here));
    land.landing = unsigned(chosen);
    if !unused(world, land, chosen) {
        give_up(world, land);
    }
    assert!(land.landing != (0, 0) || chosen == (0, 0), "a landing");
    assert!(record.tiles > 0, "an area with tiles");
}

/// Up to sixteen random tiles of `area` until one is free.
fn random_free(world: &mut World<'_>, land: &SubGroup, area: u16) -> Option<(i32, i32)> {
    for _ in 0..TRIES {
        let tile = super::towns::area_random_point(world, area);
        if unused(world, land, tile) {
            return Some(tile);
        }
    }
    assert!(area != 0, "an area");
    assert!(land.carrier == 0, "land's");
    None
}

/// The last listed of `enemy`'s farms in `area` (0044b30d: object 0x2a, `class+0x4b8`, of the
/// units `FUN_0047d1c0` collects: the player's list from its head, those with hit points on a
/// tile of the map in the area). A farm not yet built is one too.
fn enemy_farm(world: &World<'_>, enemy: u8, area: u16) -> Option<(i32, i32)> {
    let units = world.units();
    // The object's tile (`+0x1c`, `+0x20`), its footprint's low corner.
    let at = |u: &Unit| world.anchor(u);
    let listed = world.owner_list(enemy).map(|at| &units[crate::map::index(at)]);
    let found = listed
        .filter(|u| u.alive && u.hit_points > 0 && !u.held && u.class == crate::units::FARM)
        .filter(|u| world.area_at(at(u)) == area)
        .last();
    assert!(area != 0, "an area");
    assert!(found.is_none_or(|u| u.owner == enemy), "the enemy's");
    let (x, y) = at(found?);
    Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?))
}

/// Slot 145 (0044b11b): ships in danger put in at the nearest shore: of the area they are over
/// when it is land, else of the land areas touching it, the nearest free tile to the ships, the
/// lowest id's of two as near; the
/// transport then waits in 8003. In its own area the list is sorted from the map's corner, the
/// point slot 141 is given being still empty (the original's slip, kept).
fn reland(world: &mut World<'_>, step: &Step, land: &mut SubGroup, transport: &mut SubGroup) {
    let (here, known) = groups::locate(world, step.now, transport, true);
    let here = signed(here);
    let over = world.record_at(here);
    let Some(record) = world.continents().area(over).copied().filter(|_| known) else { return };
    let mut best: Option<((i32, i32), i64)> = None;
    if record.kind == LAND_AREA {
        best = shore(world, land, (over, over), (here, (0, 0))).map(|tile| (tile, 0));
    } else {
        for id in world.continents().touching(over) {
            if world.continents().area(id).is_none_or(|a| a.kind != LAND_AREA) {
                continue;
            }
            let Some(tile) = shore(world, land, (id, over), (here, here)) else { continue };
            let distance = squared(tile, here);
            if best.is_none_or(|(_, least)| distance < least) {
                best = Some((tile, distance));
            }
        }
    }
    if let Some((tile, _)) = best {
        land.landing = unsigned(tile);
        transport.state = groups::RELANDING;
    }
    assert!(best.is_none() || transport.state == groups::RELANDING, "sent elsewhere");
    assert!(transport.carrier == BY_SEA, "the sea's");
}

/// An area's slot 5 (00411423, `GetClosestPoint`): its tile nearest `point`, the point itself
/// when it lies there; columns from the last, rows from the first.
fn nearest(world: &World<'_>, id: u16, point: (i32, i32)) -> (i32, i32) {
    if world.record_at(point) == id {
        return point;
    }
    let Some(area) = world.continents().area(id) else { return point };
    let (x_low, y_low, x_high, y_high) = area.bounds;
    let mut best: Option<((i32, i32), i64)> = None;
    for x in (x_low..=x_high).rev() {
        for y in y_low..=y_high {
            if world.map().area(x.into(), y.into()) != id {
                continue;
            }
            let tile = (i32::from(x), i32::from(y));
            let distance = squared(tile, point);
            if best.is_none_or(|(_, least)| distance < least) {
                best = Some((tile, distance));
            }
        }
    }
    assert!(best.is_some() || area.tiles == 0, "an area has tiles");
    assert!(x_low <= x_high && y_low <= y_high, "a box");
    best.map_or(point, |(tile, _)| tile)
}

/// The order of kind 2 (`SplitSubGroup` 00456e92, slot 37 00447c73) of the land sub-group at
/// place `at`: alone, its task turns inactive; else those ashore (formation 11), those its
/// transport's type cannot take while it has no ships, or those its ships have no room for; with
/// none of them and no ships at hand, the base's half ([`groups::drawn_half`], with its draws).
/// Never all: the list's last stays. They become a land sub-group of their own
/// ([`groups::settle`]).
pub(super) fn shed(world: &mut World<'_>, step: &mut Step, at: usize) {
    let player = step.player;
    let mut sub = world.groups.sub((player, step.slot, at));
    if sub.count() < 2 {
        sub.active = false;
        world.groups.put((player, step.slot, at), &sub);
        return;
    }
    (step.type_, step.at) = (super::intelligence::LAND, at);
    let (mut ids, mut count) = shed_ids(world, step, &sub);
    let ships = transports::partner_view(world, step, &sub).is_some_and(|t| t.count() > 0);
    if count == 0 && !ships {
        (ids, count) = groups::drawn_half(world, player, &sub);
    }
    if count == sub.members.len() {
        // `FUN_00457537`: one stays.
        count -= 1;
        ids[count] = 0;
    }
    if count == 0 {
        return;
    }
    let made = groups::split_off(world, &mut sub, &ids[..count]);
    world.groups.put((player, step.slot, at), &sub);
    groups::settle(world, (player, step.slot), made);
    assert!(sub.count() > 0, "somebody stays");
    assert!(sub.carrier == 0, "land splits");
}

/// Slot 139 (00447dec): of the members that can take orders, those neither aboard somebody nor
/// ordered aboard already ([`ordered_aboard`]) that the class of `host`, the transport's first
/// member, refuses (class slot 63), from the last; nobody in a sub-group of one.
fn refused_first(
    world: &World<'_>,
    player: u8,
    sub: &SubGroup,
    host: u32,
) -> ([u32; MEMBERS_MAX], usize) {
    let mut ids = [0u32; MEMBERS_MAX];
    let mut count = 0usize;
    let Some(host) = world.index_of(host).filter(|_| sub.count() > 1) else { return (ids, 0) };
    for member in sub.members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        let unit = &world.units()[crate::map::index(index)];
        let bound = contained(unit) || ordered_aboard(world, unit);
        let asked = groups::ready(world, player, member) && !bound && index != host;
        if asked && !world.loadable_now(host, index) {
            ids[count] = member.id;
            count += 1;
        }
    }
    assert!(count <= sub.members.len(), "members only");
    assert!(ids[..count].iter().all(|id| *id != 0), "units, by their ids");
    assert!(ids[count..].iter().all(|id| *id == 0), "nobody past the count");
    assert!(sub.carrier == 0, "passengers");
    (ids, count)
}

/// Whom a split takes (slot 37's list, 00447c73): those ashore once landed (formation 11);
/// before its ships are at hand, whoever their type cannot take (slot 129); with them, whoever
/// the first ship's class test refuses ([`refused_first`]), else whoever the ships have no room
/// for (slot 130).
fn shed_ids(world: &World<'_>, step: &Step, sub: &SubGroup) -> ([u32; MEMBERS_MAX], usize) {
    let transport = transports::partner(world, step, sub);
    assert!(step.player != 0, "a player's");
    assert!(sub.carrier == 0, "land splits");
    if sub.formation == FORMATION_ASHORE {
        return ashore(world, sub, None);
    }
    let Some(transport) = transport else { return ([0; MEMBERS_MAX], 0) };
    if transport.count() == 0 {
        return refused_by(world, step.player, sub, transport.carrier);
    }
    let refused = refused_first(world, step.player, sub, transport.members[0].id);
    if refused.1 > 0 {
        return refused;
    }
    let (ships, fleet_count) = fleet(world, &transport);
    let pack = pack(world, step.player, sub, &ships[..fleet_count], Packed::Ashore);
    (pack.left, pack.left_count)
}

/// The squared distance between two tiles.
fn squared(a: (i32, i32), b: (i32, i32)) -> i64 {
    let distance = rts_engine::points::squared(a, b);
    assert!(distance >= 0, "a square");
    assert!(distance > 0 || a == b, "none only on the same tile");
    distance
}

fn signed((x, y): (u16, u16)) -> (i32, i32) {
    let tile = (i32::from(x), i32::from(y));
    assert!(tile.0 >= 0 && tile.1 >= 0, "a tile");
    assert_eq!(unsigned(tile), (x, y), "the same tile back");
    tile
}

fn unsigned((x, y): (i32, i32)) -> (u16, u16) {
    let tile = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
    assert!(i32::from(tile.0) == x, "the same column");
    assert!(i32::from(tile.1) == y, "the same row");
    tile
}

#[cfg(test)]
mod tests {
    use super::groups::Member;
    use super::{Packed, SubGroup, board, fleet, pack};
    use crate::computer::groups::Head;
    use crate::transport::tests::{loaded, with_transport};

    /// `FUN_00446bb6` pushes a new landing at the back and renews a known one's time, and the
    /// list only grows (0044a9c5 passes over every entry, past its time or not): it fills to
    /// [`super::USED_MAX`] keeping every tile, and the next new one stops the game.
    /// `FUN_00447118` erases the chosen landing's entry once its time is over.
    #[test]
    #[should_panic(expected = "the landings refused are full: 1152, 1152 fit")]
    fn the_used_landings_fill_without_making_way() {
        let mut land = SubGroup::from(Head::EMPTY);
        let tile =
            |n: usize| (u16::try_from(n % 400 + 1).unwrap(), u16::try_from(n / 400 + 1).unwrap());
        for n in 0..super::USED_MAX {
            land.landing = tile(n);
            super::refuse(&mut land, 1000);
        }
        assert_eq!(usize::from(land.used_count), super::USED_MAX, "full");
        let kept = land.used().iter().enumerate();
        assert!(kept.clone().all(|(n, (t, _))| *t == tile(n)), "every tile, in order");
        assert!(kept.clone().all(|(_, (_, until))| *until == 31_000), "for thirty seconds");
        land.landing = tile(3);
        super::refuse(&mut land, 5000);
        assert_eq!(land.used[3], (tile(3), 35_000), "its time renewed in place");
        assert!(super::refused(&mut land, 34_999), "within its time");
        assert!(!super::refused(&mut land, 35_000), "past it, forgotten");
        assert_eq!(usize::from(land.used_count), super::USED_MAX - 1, "one fewer");
        assert!(land.used().iter().all(|(t, _)| *t != tile(3)), "that one gone");
        assert_eq!(land.used[4].0, tile(5), "the rest moved up");
        for n in [3, super::USED_MAX] {
            land.landing = tile(n);
            super::refuse(&mut land, 40_000);
        }
    }

    /// A party's landing is refused and its transport let go: `ReleaseTransport` (00447079)
    /// empties the refused list first (its slot 119, 0044706e, clears the vector at `+0x1e4`), so
    /// on the next crossing the tile is free again and the task isn't given up there. Until then
    /// the entry bars the tile, though its time is long over (0044a9c5 asks no time).
    #[test]
    fn a_released_transports_refused_landings_are_forgotten() {
        let mut fixture = fixture();
        fixture.players = 3;
        let world = fixture.world(3);
        let mut land = sub_group(&[], 0);
        (land.partner, land.landing) = (2, (3, 3));
        assert!(super::unused(&world, &land, (3, 3)), "a tile to land on");
        super::refuse(&mut land, 1_000);
        assert!(!super::unused(&world, &land, (3, 3)), "refused");
        super::groups::release_transport(&mut land);
        assert_eq!((land.partner, land.landing), (0, (0, 0)), "the crossing over");
        assert_eq!((land.used().len(), land.used[0]), (0, ((0, 0), 0)), "none refused");
        assert!(super::unused(&world, &land, (3, 3)), "free for the next crossing");
    }

    /// Four fighters, two on either side of a strip of water: the rally asks for a split (00447b87),
    /// whose half is the first two members by order, not by island, after the one coin `U(0, 2)`
    /// and the two new records' personalities; all on one side ask for nothing.
    #[test]
    fn a_rally_over_two_islands_halves_the_group() {
        use crate::computer::groups::{FORMATION_TRIED, SPLIT, tests::step};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(4);
        for x in 30..34 {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.ensure_sub_sectors();
        let ids = [20.5f32, 40.5, 21.5, 41.5].map(|x| world.spawn(1, 1, x, 32.5, None).unwrap());
        let of =
            |ids: &[u32]| SubGroup::manned(Head { formation: FORMATION_TRIED, ..Head::EMPTY }, ids);
        assert!(super::groups::on_several_areas(&world, &of(&ids)), "two islands");
        assert!(!super::groups::on_several_areas(&world, &of(&[ids[0], ids[2]])), "one");
        let mut step = step(crate::computer::intelligence::LAND, 1000);
        (step.player, step.slot) = (1, 0);
        let land = crate::computer::intelligence::LAND;
        world.groups.group_mut(1, 0).mission = Some(super::groups::Mission::Attack);
        world.groups.put((1, 0, land), &of(&ids));
        super::shed(&mut world, &mut step, land);
        let members = |world: &crate::world::World<'_>, at: usize| {
            let sub = world.groups.sub((1, 0, at));
            (sub.count(), [0, 1].map(|at| sub.members.get(at).map_or(0, |m| m.id)))
        };
        assert_eq!(members(&world, land), (2, [ids[2], ids[3]]), "the later half stays");
        let (count, mut left) = members(&world, SPLIT);
        left.sort_unstable();
        assert_eq!((count, left), (2, [ids[0], ids[1]]), "one of each island leaves");
        super::shed(&mut world, &mut step, land);
        assert_eq!(members(&world, SPLIT + 1), (1, [ids[2], 0]), "the second place");
        // One a Time Warp has taken stands on none, apart from the other, and leaves with its
        // half; one in a container is passed over (NeoEE, deathmatch 1154, tick 24,830).
        let away = world.index_of(ids[0]).unwrap();
        world.unit_mut(away).held = true;
        let pair = of(&[ids[0], ids[2]]);
        assert!(super::groups::on_several_areas(&world, &pair), "off the map is apart");
        assert_eq!(super::groups::drawn_half(&mut world, 1, &pair).1, 1, "it leaves");
        world.unit_mut(away).ferry = crate::transport::Ferry::Carried { transport: ids[3] };
        assert!(!super::groups::on_several_areas(&world, &pair), "aboard, it is not asked");
        assert_eq!(super::groups::drawn_half(&mut world, 1, &pair).1, 0, "and stays");
    }

    /// A landing taken gives the task up: inactive, a tile of the only land its location, and
    /// its landing that tile too, not the one taken. On a map with no land both are the
    /// sub-group's point, with nothing drawn.
    #[test]
    fn a_task_given_up_lands_at_its_new_location() {
        for land_from in [40, 64] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let mut world = fixture.world(4);
            for x in 0..land_from {
                for y in 0..world.map().side() {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            let mut land = SubGroup::from(Head { active: true, point: (3, 4), ..Head::EMPTY });
            (land.landing, land.location) = ((10, 10), (11, 11));
            let before = world.random.state();
            super::give_up(&mut world, &mut land);
            assert!(!land.active, "given up");
            assert_eq!(land.landing, land.location, "where the task goes now");
            if land_from == 64 {
                assert_eq!((land.landing, world.random.state()), ((3, 4), before), "no land");
            } else {
                assert!(u32::from(land.landing.0) >= land_from, "on the land");
            }
        }
    }

    /// A ship with room for two already carries two of three fighters; the third is packed
    /// into the second ship, not the full one (it waited ashore for good when a ship's fill
    /// began at nothing). With the full ship alone it is left, and the landing party splits.
    #[test]
    fn a_straggler_boards_the_ship_with_room() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (full, riders) = loaded(&mut world);
        assert_eq!(world.aboard(full), (2, 2), "the first ship full");
        let empty = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let mut land = SubGroup::default();
        for id in riders {
            land.members.push(Member { id, ..Member::default() });
        }
        let late = riders.into_iter().find(|r| !world.unit(*r).unwrap().held).unwrap();
        let both = pack(&world, 1, &land, &[full, empty], Packed::Ready);
        assert_eq!(&both.taken[..both.count], &[(late, 1)], "into the second ship");
        assert_eq!(both.left_count, 0, "nobody left");
        let alone = pack(&world, 1, &land, &[full], Packed::Ready);
        assert_eq!((alone.count, alone.left_count), (0, 1), "no room");
        assert_eq!(alone.left[0], late, "the straggler left");
    }

    /// Both landing choices ask the units' position unforced (0044b924, 0044b3f1): a cache still
    /// standing is left as it is, and one run out is filled.
    #[test]
    fn a_landing_asks_the_cached_position() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        world.analyze_map();
        let mut step = crate::computer::groups::tests::step(super::super::intelligence::LAND, 1000);
        for (expiry, left) in [(4000, ((9, 9), 4000)), (900, ((6, 6), 6000))] {
            let head = Head { cached: (9, 9), cache_ms: expiry, location: (7, 7), ..Head::EMPTY };
            let mut transport = SubGroup::from(Head { carrier: super::BY_SEA, ..Head::EMPTY });
            let mut land = SubGroup::manned(head, &[id]);
            super::by_sea(&mut world, &mut step, &mut land, &mut transport);
            assert_eq!((land.cached, land.cache_ms), left, "by sea, expiring at {expiry}");
            let mut land = SubGroup::manned(head, &[id]);
            super::by_air(&mut world, &step, &mut land);
            assert_eq!((land.cached, land.cache_ms), left, "by air, expiring at {expiry}");
        }
    }

    /// Between two shores as far from the ships, the lowest id's is taken, by ships in danger
    /// (0044b11b) and for a task on the water (004258f9): the list of touching areas runs from
    /// the last id down and is walked from its back, and only a nearer tile replaces the one
    /// kept. In NeoEE's hunt seed 10006 the hurt transport 0x060002b5 at (35, 36) turns for
    /// (38, 31) at tick 5607, not for (30, 39), as far off.
    #[test]
    fn of_two_shores_as_near_the_lowest_ids_is_taken() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        for x in 28..=36 {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        let (west, east) = (world.area_at((27, 32)), world.area_at((37, 32)));
        assert!(east != 0 && east < west, "the east labelled first");
        let ship = world.spawn(1, 1, 32.5, 32.5, None).unwrap();
        let step = crate::computer::groups::tests::step(super::super::intelligence::LAND, 1000);
        let mut transport =
            SubGroup::manned(Head { carrier: super::BY_SEA, ..Head::EMPTY }, &[ship]);
        let mut land = SubGroup::from(Head { location: (32, 32), ..Head::EMPTY });
        super::reland(&mut world, &step, &mut land, &mut transport);
        assert_eq!(transport.state, super::groups::RELANDING, "sent to a shore");
        assert_eq!(land.landing, (37, 32), "the lowest id's");
        assert_eq!(super::landing_area(&world, &land, (0, west)), east, "and so the task's area");
    }

    /// Slot 17 before the landing party rides (0045abc1): one of two members under a quarter of
    /// its hit points with an attacker is half of them in danger; unhurt or never attacked,
    /// none.
    #[test]
    fn the_members_danger_is_the_share_hurt_and_attacked() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let ids = [4.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        let land = sub_group(&ids, 0);
        let hurt = crate::map::index(world.index_of(ids[0]).unwrap());
        world.units[hurt].hit_points = 1;
        assert!(super::members_in_danger(&world, &land) == 0.0, "nobody attacked it");
        world.units[hurt].attacker = Some(ids[1]);
        assert!(super::members_in_danger(&world, &land) == 0.5, "one of two");
        world.units[hurt].hit_points = world.class_of(&world.units[hurt]).hit_points;
        assert!(super::members_in_danger(&world, &land) == 0.0, "unhurt");
    }

    /// Condition 4009 (00448667): a member standing with a goal of another kind has lost its
    /// load, one with waypoints left or bound for the ship has not, nor has one whose ship
    /// moves, nor one still holding the load goal of a ship that let it go.
    #[test]
    fn a_load_is_lost_by_a_member_standing_with_another_goal() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let unit = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let place =
            |world: &crate::world::World<'_>, id| crate::map::index(world.index_of(id).unwrap());
        let (host, rider) = (place(&world, ship), place(&world, unit));
        let (land, sea) = (sub_group(&[unit], 0), sub_group(&[ship], super::BY_SEA));
        world.units[rider].order = crate::units::Order::AttackGround { point: (4, 4) };
        assert!(super::lost_load(&world, 1, &land, &sea), "another goal");
        world.units[rider].ferry = super::Ferry::Boarding { transport: ship };
        assert!(!super::lost_load(&world, 1, &land, &sea), "bound for the ship");
        world.units[rider].ferry = super::Ferry::None;
        // The ship dropped its load and let everyone go; the member still holds its clone.
        let held = world.units[rider].goal;
        let board = |garrison| super::Target::Board {
            container: ship,
            x: 5,
            y: 5,
            garrison,
            own: crate::behavior::OwnSet::LISTED,
        };
        world.units[rider].goal.target = board(false);
        assert!(!super::lost_load(&world, 1, &land, &sea), "it still holds the load");
        world.units[rider].goal.target = board(true);
        assert!(super::lost_load(&world, 1, &land, &sea), "a garrison's is another goal");
        world.units[rider].goal = held;
        for moving in [host, rider] {
            world.units[moving].waypoint_count = 1;
            assert!(!super::lost_load(&world, 1, &land, &sea), "one moves");
            world.units[moving].waypoint_count = 0;
        }
        assert!(super::lost_load(&world, 1, &land, &sea), "both at rest again");
    }

    /// Whom a split leaves behind with a ship at hand (slot 139 00447dec, then slot 130): of
    /// four ashore, the one whose class the ship refuses goes alone, though the ship has room
    /// for two only; with nobody refused, the one it cannot hold goes.
    #[test]
    fn a_split_leaves_whom_the_ship_refuses_before_whom_it_cannot_hold() {
        use crate::computer::groups::{FERRIES, tests::step};
        use crate::computer::intelligence::LAND;
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let fighters: [u32; 3] =
            core::array::from_fn(|at| world.spawn(1, 1, 3.5 + at as f32, 4.5, None).unwrap());
        let refused = world.spawn(1, 2, 3.5, 6.5, None).unwrap();
        let party = |ids: &[u32]| {
            let mut sub = SubGroup::default();
            for id in ids {
                sub.members.push(Member { id: *id, ..Member::default() });
            }
            sub
        };
        let mut ferry = party(&[ship]);
        let partner = |place: usize| u16::try_from(place + 1).unwrap();
        (ferry.carrier, ferry.partner) = (super::BY_SEA, partner(LAND));
        world.groups.put((1, 0, FERRIES), &ferry);
        let mut step = step(LAND, 1000);
        (step.slot, step.at) = (0, LAND);
        let [first, second, third] = fighters;
        let mut land = party(&[first, refused, second, third]);
        land.partner = partner(FERRIES);
        let (ids, count) = super::shed_ids(&world, &step, &land);
        assert_eq!(&ids[..count], [refused], "the class the ship refuses");
        let mut land = party(&fighters);
        land.partner = partner(FERRIES);
        let (ids, count) = super::shed_ids(&world, &step, &land);
        assert_eq!(&ids[..count], [third], "no room for the last");
    }

    /// 0044b87d's walk of the ships (0044b9f2 to 0044ba68): a ship idle with somebody aboard has
    /// the landing chosen again; an empty one, or one on its way, does not.
    #[test]
    fn a_laden_ship_with_nowhere_to_go_wants_another_landing() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (full, _) = loaded(&mut world);
        let empty = world.spawn(1, 5, 9.5, 6.5, None).unwrap();
        for id in [full, empty] {
            let at = crate::map::index(world.index_of(id).unwrap());
            world.units[at].action = crate::behavior::action::IDLE;
        }
        assert!(super::laden_at_rest(&world, &sub_group(&[full, empty], super::BY_SEA)));
        assert!(!super::laden_at_rest(&world, &sub_group(&[empty], super::BY_SEA)), "empty");
        let at = crate::map::index(world.index_of(full).unwrap());
        world.units[at].action = crate::behavior::action::IDLE + 1;
        assert!(!super::laden_at_rest(&world, &sub_group(&[full], super::BY_SEA)), "busy");
    }

    /// State 2006's entry (00448f51) tells the ships to unload (0044b5a0) whether or not a
    /// landing was found: with none, at tile (0, 0).
    #[test]
    fn a_ride_unloads_without_a_landing() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let mut land = sub_group(&riders[..2], 0);
        (land.state, land.boarding) = (super::ABOARD, 1);
        let mut transport = sub_group(&[ship], super::BY_SEA);
        let mut step = super::groups::tests::step(crate::computer::intelligence::LAND, 1000);
        super::ride(&mut world, &mut step, &mut land, &mut transport);
        assert_eq!(land.boarding, 2, "the boarding is over, whoever entered the state");
        assert_eq!(land.landing, (0, 0), "an inland map has no landing");
        assert_eq!(transport.passage, super::UNLOADING, "told all the same");
    }

    /// Slot 123 (00447a2a) asks only whether a member is inside a container that lists it: the
    /// party aboard a ship its transport has lost is all aboard, though none of the
    /// transport's own ships carries anybody.
    #[test]
    fn a_ship_of_no_transport_counts_as_aboard() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let empty = world.spawn(1, 5, 9.5, 6.5, None).unwrap();
        assert_eq!((world.aboard(ship).0, world.aboard(empty).0), (2, 0), "one laden");
        let inside = |id: &&u32| super::contained(world.unit(**id).unwrap());
        let ashore = *riders.iter().find(|id| !inside(id)).unwrap();
        let mut riding = riders.iter().filter(inside);
        let party = [*riding.next().unwrap(), *riding.next().unwrap()];
        let land = sub_group(&party, 0);
        assert_eq!(super::aboard(&world, &land), 2, "whoever the ship belongs to");
        assert!(super::all_aboard(&world, &land), "all of them");
        let split = sub_group(&[party[0], ashore], 0);
        assert_eq!(super::aboard(&world, &split), 1, "one ashore");
        assert!(!super::all_aboard(&world, &split), "not all");
    }

    /// Riders an upgrade replaced this tick are in no container to their group: its records name
    /// the old units, whose container link 005f0a40 cleared.
    #[test]
    fn riders_made_anew_this_tick_are_not_aboard() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let inside = |id: &&u32| super::contained(world.unit(**id).unwrap());
        let mut riding = riders.iter().filter(inside);
        let party = [*riding.next().unwrap(), *riding.next().unwrap()];
        assert!(riding.next().is_none(), "two ride");
        let land = sub_group(&party, 0);
        for (anew, left) in [1, 0].into_iter().enumerate() {
            let index = world.index_of(party[anew]).unwrap();
            world.unit_mut(index).rebuilt = true;
            assert_eq!(super::aboard(&world, &land), left, "the old one rides in nobody");
            assert!(!super::all_aboard(&world, &land), "not all");
        }
        assert_eq!(world.aboard(ship).0, 2, "the ship holds the new ones");
        for id in party {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).rebuilt = false;
        }
        assert!(super::all_aboard(&world, &land), "the records name them from the tick's end");
    }

    /// A ship an upgrade replaced this tick, when its party has just come aboard: the group's
    /// record names the old one, dead and empty (00638b72), so the unloading draws it a tile
    /// (00445bc3, 00445bda) and orders nothing (0045cbea), and the landing is not refused. In
    /// NeoEE's mixed game 5070, tick 7,421, that ship stayed idle, and the port's set out.
    #[test]
    fn a_ship_made_anew_this_tick_is_told_nothing() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let index = world.index_of(ship).unwrap();
        let mut land = sub_group(&riders[..2], 0);
        land.landing = (8, 8);
        let mut transport = sub_group(&[ship], super::BY_SEA);
        let mut step = super::groups::tests::step(crate::computer::intelligence::LAND, 1000);
        let before = *world.unit(ship).unwrap();
        assert_eq!(super::carried(&world, ship), 2, "its riders");
        world.unit_mut(index).rebuilt = true;
        assert_eq!(super::carried(&world, ship), 0, "the old one is empty");
        super::unload(&mut world, &mut step, &mut land, &mut transport);
        world.unit_mut(index).rebuilt = false;
        assert!(*world.unit(ship).unwrap() == before, "no goal and no order");
        assert_eq!((step.orders, land.used_count), (0, 0), "none counted, none refused");
        assert_eq!(transport.passage, super::UNLOADING, "told all the same");
        let after = world.random_state();
        // The same world drawing the tile alone ends on the same state.
        let mut fixture = with_transport();
        let mut other = fixture.world(3);
        let _ = loaded(&mut other);
        assert_ne!(other.random_state(), after, "it drew");
        let _ = super::transports::tile_near(&mut other, land.landing, super::LOITER_TILES);
        assert_eq!(other.random_state(), after, "its tile's two draws and no more");
    }

    /// A party whose last member drowned in state 2007 rides again (00449a89: condition 4000
    /// compares 0 with 0), its landing kept; with somebody ashore and nobody aboard it is over.
    #[test]
    fn a_party_with_nobody_left_rides_again() {
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let mut land = sub_group(&riders[..2], 0);
        land.state = super::STRAGGLING;
        let next = [0, 1, 2].map(|riding| super::straggling(&land, riding));
        assert_eq!(next, [super::IDLE, super::SHEDDING, super::ABOARD], "by who is aboard");
        let mut land = sub_group(&[], 0);
        (land.state, land.landing) = (super::STRAGGLING, (4, 4));
        assert_eq!(super::straggling(&land, 0), super::ABOARD, "nobody of nobody");
        land.state = super::ABOARD;
        let mut transport = sub_group(&[ship], super::BY_SEA);
        let mut step = super::groups::tests::step(crate::computer::intelligence::LAND, 1000);
        super::ride(&mut world, &mut step, &mut land, &mut transport);
        assert_eq!((land.landing, land.boarding), ((4, 4), 2), "the landing kept");
    }

    /// The landing's cover sees the party as it is by now: its stored place still says boarding
    /// when the ride begins, but its riders are not at hand for a group the answer makes
    /// (00495a9f: 2006 is passed over), and what the answer finds stored is what the update goes
    /// on with.
    #[test]
    fn a_party_just_aboard_is_not_at_hand_for_its_cover() {
        use crate::computer::groups::{Group, Manager, Mission};
        use crate::computer::intelligence::LAND;
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let mut fixture = with_transport();
        for class in &mut fixture.classes {
            class.ai_attack_use = true;
        }
        let mut world = fixture.world(3);
        let (ship, riders) = loaded(&mut world);
        let (land_at, ship_at) = ((1, 0, LAND), (1, 0, super::groups::FERRIES));
        let group = Group { mission: Some(Mission::Attack), ..Group::default() };
        world.groups.begin(1, 0, group);
        let mut land = sub_group(&riders[..2], 0);
        (land.state, land.post) = (super::LOADING, super::groups::POST_AREA);
        land.partner = u16::try_from(ship_at.2 + 1).unwrap();
        let mut transport = sub_group(&[ship], super::BY_SEA);
        transport.partner = u16::try_from(land_at.2 + 1).unwrap();
        world.groups.put(land_at, &land);
        world.groups.put(ship_at, &transport);
        let at_hand = |world: &crate::world::World<'_>| {
            let units = crate::computer::reuse::defending(world, 1);
            riders[..2].iter().filter(|id| units.all().contains(id)).count()
        };
        assert_eq!(at_hand(&world), 2, "while they board");
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster::default();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.start(&mut world);
        let mut computer = world.computer_state.players[1].expect("a computer player");
        let mut step = super::groups::tests::step(LAND, 1000);
        step.manager = Some(Manager { computers: &computers, computer: &mut computer });
        (land.state, land.landing) = (super::ABOARD, (4, 4));
        super::cover(&mut world, &mut step, &mut land, &mut transport);
        assert_eq!(world.groups.view(land_at).state, super::ABOARD, "seen riding");
        assert_eq!(at_hand(&world), 0, "nobody of the party");
        assert_eq!((land.state, land.landing), (super::ABOARD, (4, 4)), "and it rides on");
        assert_eq!((land.count(), transport.count()), (2, 1), "nobody taken");
    }

    /// A party loading goes back to 0 in the tick an upgrade replaces its only ship, or once that
    /// stands by: condition 4005 counts the units that can take orders (0045b1f7, 004447a1).
    /// With no ship yet and a request for one it waits; once the request's last unit is released
    /// its share is 1.0 (004820e3), so the ships are at hand (4008) and it loads, from 8000 to
    /// 2005 (read from the code; no game compared has shown it).
    #[test]
    fn a_party_lets_a_ship_being_replaced_go() {
        use crate::computer::intelligence::LAND;
        let mut fixture = with_transport();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 8.5, 8.5, None).unwrap();
        let rider = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let (land_at, ship_at) = ((1, 0, LAND), (1, 0, super::groups::FERRIES));
        let mut land = sub_group(&[rider], 0);
        (land.state, land.active, land.kind) = (super::LOADING, true, super::groups::KIND_ATTACK);
        land.partner = u16::try_from(ship_at.2 + 1).unwrap();
        let mut transport = sub_group(&[ship], super::BY_SEA);
        transport.partner = u16::try_from(land_at.2 + 1).unwrap();
        let mut waited = sub_group(&[], super::BY_SEA);
        (waited.partner, waited.requested) = (transport.partner, true);
        let mut standing_by = transport.clone();
        standing_by.members[0].standby = true;
        let index = world.index_of(ship).unwrap();
        for (ships, rebuilt, next) in [
            (&transport, false, super::LOADING),
            (&transport, true, super::IDLE),
            (&standing_by, false, super::IDLE),
            (&waited, false, super::LOADING),
        ] {
            world.unit_mut(index).rebuilt = rebuilt;
            world.groups.put(land_at, &land);
            world.groups.put(ship_at, ships);
            let mut step = super::groups::tests::step(LAND, 1000);
            let mut sub = land.clone();
            let after = super::next(&mut world, &mut step, &mut sub, false);
            assert_eq!(after, next, "replaced: {rebuilt}, ships {}", ships.count());
        }
        land.state = super::BOARD;
        for (emptied, next) in [
            (super::groups::Emptied::Unfilled, super::BOARD),
            (super::groups::Emptied::Filled, super::LOADING),
        ] {
            waited.emptied = emptied;
            world.groups.put(land_at, &land);
            world.groups.put(ship_at, &waited);
            let mut step = super::groups::tests::step(LAND, 1000);
            let mut sub = land.clone();
            let after = super::next(&mut world, &mut step, &mut sub, false);
            assert_eq!(after, next, "a request emptied: {emptied:?}");
        }
    }

    /// A sub-group of `units`, carried by `carrier` (0 for land).
    fn sub_group(units: &[u32], carrier: u8) -> SubGroup {
        let mut sub = SubGroup::from(Head { carrier, ..Head::EMPTY });
        for id in units {
            sub.members.push(Member { id: *id, ..Member::default() });
        }
        sub
    }

    /// The fixture of `with_transport` with class 2 one no transport carries.
    fn fixture() -> crate::world::tests::Fixture {
        let mut fixture = with_transport();
        fixture.classes[2].fits = [false; 4];
        fixture.classes[2].population = 1;
        fixture
    }

    /// A building is on the list of every tile of its footprint, counted from its low corner
    /// (`AddBuildingFootprintToTiles_00636b26`), a walking unit on its own tile's alone.
    #[test]
    fn a_building_is_listed_on_its_whole_footprint() {
        let mut fixture = fixture();
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 4);
        let mut world = fixture.world(3);
        let hall = world.spawn(1, 4, 8.0, 8.0, None).unwrap();
        let walker = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let listed = |id: u32, tile| super::listed_on(&world, world.unit(id).unwrap(), tile);
        assert_eq!(world.anchor(world.unit(hall).unwrap()), (6, 6), "the low corner");
        assert!(listed(hall, (6, 6)) && listed(hall, (9, 9)), "corner to corner");
        assert!(!listed(hall, (5, 6)) && !listed(hall, (6, 10)), "no farther");
        assert!(listed(walker, (3, 3)) && !listed(walker, (4, 3)), "one tile");
    }

    /// The walks of a tile's list ask nothing of hit points: a body bars its tile to a landing
    /// (0044a9c5), and a fallen wall piece still walls it (0044b87d), until each is deleted.
    #[test]
    fn a_body_bars_a_landing_until_it_is_deleted() {
        let mut fixture = fixture();
        fixture.players = 3;
        fixture.classes[1].path_obstacle = true;
        let mut world = fixture.world(3);
        let land = sub_group(&[], 0);
        assert!(super::unused(&world, &land, (3, 3)), "an empty tile");
        let unit = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        assert!(!super::unused(&world, &land, (3, 3)), "one standing");
        let index = world.index_of(unit).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert!(!world.unit(unit).unwrap().alive, "a body");
        assert!(!super::unused(&world, &land, (3, 3)), "its body");
        world.unit_mut(index).deleted = true;
        assert!(super::unused(&world, &land, (3, 3)), "deleted");
    }

    /// One replaced this tick is dead on its tile's list until the tick's end, and the walks ask
    /// nothing of that: it still bars a landing (0044a9c5), and a wall still walls it (0044b87d),
    /// though the new one is on no list yet. At war only.
    #[test]
    fn a_unit_replaced_this_tick_still_bars_a_landing() {
        extern crate std;
        let replaced = |wall: bool| {
            let mut fixture = fixture();
            fixture.players = 3;
            fixture.classes[1].path_obstacle = !wall;
            fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 146];
            fixture.sets[9][0] = u64::from(wall) << 1;
            let mut world = fixture.world(3);
            let land = sub_group(&[], 0);
            let old = world.spawn(2, 1, 3.5, 3.5, None).unwrap();
            world.set_war(1, 2, true);
            world.step();
            world.added.ticking = true;
            world.convert_units(2, 1, 2);
            assert!(world.unit(old).is_none(), "rebuilt under a new id");
            (super::unused(&world, &land, (3, 3)), super::walled(&world, 1, (3, 3)))
        };
        assert_eq!(replaced(false), (false, false), "an obstacle still");
        assert_eq!(replaced(true), (true, true), "a wall still");
    }

    /// A unit made in this tick is on no tile's list until its end (0053b8e7, 0053b8ac), so it
    /// bars no landing yet.
    #[test]
    fn a_unit_made_this_tick_bars_no_landing_yet() {
        let mut fixture = fixture();
        fixture.classes[1].path_obstacle = true;
        let mut world = fixture.world(3);
        let land = sub_group(&[], 0);
        world.added.ticking = true;
        world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        assert!(super::unused(&world, &land, (3, 3)), "not listed in its tick");
        assert_eq!(world.place_queued_units(), 1);
        assert!(!super::unused(&world, &land, (3, 3)), "listed from its end");
    }

    /// The regrouping walks (00448cde, 00448667) fill the ships from the last member of the
    /// transport to the first, so with three fighters and two ships of room two, the last ship
    /// takes two and the first one; a member standing by is packed there (00448b46 asks nothing)
    /// and not when boarding (0044ac8e asks `IsUnavailable`).
    #[test]
    fn regrouping_fills_the_last_ship_first() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let ships = [6.5, 9.5].map(|x| world.spawn(1, 5, x, 6.5, None).unwrap());
        let units = [3.5, 4.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        let (listed, count) = fleet(&world, &sub_group(&ships, super::BY_SEA));
        assert_eq!(&listed[..count], &[ships[1], ships[0]], "from the last");
        let mut land = sub_group(&units, 0);
        land.members[0].standby = true;
        let all = pack(&world, 1, &land, &listed[..count], Packed::Ashore);
        let taken = [(units[0], 0), (units[1], 0), (units[2], 1)];
        assert_eq!(&all.taken[..all.count], &taken, "all three");
        let ready = pack(&world, 1, &land, &listed[..count], Packed::Ready);
        assert_eq!(&ready.taken[..ready.count], &[(units[1], 0), (units[2], 0)], "two ready");
    }

    /// Those the first ship's class refuses are left first, from the last member (0060a1fe),
    /// then those without room, from the first (0044aed2). A split takes the refused alone
    /// while there are any (slot 139, 00447dec, before slot 130).
    #[test]
    fn the_refused_are_left_before_those_without_room() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 6.5, 6.5, None).unwrap();
        let mut spawn = |class, x| world.spawn(1, class, x, 4.5, None).unwrap();
        let [a, b, c, d, e, f] =
            [(2, 3.5), (1, 4.5), (1, 5.5), (2, 6.5), (1, 7.5), (1, 8.5)].map(|(c, x)| spawn(c, x));
        let land = sub_group(&[a, b, c, d, e, f], 0);
        let pack = pack(&world, 1, &land, &[ship], Packed::Ready);
        assert_eq!(&pack.taken[..pack.count], &[(b, 0), (c, 0)], "room for two");
        assert_eq!(&pack.left[..pack.left_count], &[d, a, e, f], "refused, then unfitted");
        let refused = super::refused_first(&world, 1, &land, ship);
        assert_eq!(&refused.0[..refused.1], &[d, a], "the split's, alone");
    }

    /// State 2005 with somebody the ship has no room for goes to 1007, whose entry posts the split,
    /// and the next update from there loads those left (004491dd); with room for all it stays.
    #[test]
    fn those_without_room_split_off_before_the_ride() {
        let mut fixture = fixture();
        // A ship the soldiers may board from the plain they stand on.
        fixture.classes[1].fits[super::groups::NAVAL] = true;
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 9.5, 8.5, None).unwrap();
        let ids = [3.5, 4.5, 5.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        world.groups.group_mut(1, 0).mission = Some(super::groups::Mission::Attack);
        let fleet = sub_group(&[ship], super::BY_SEA);
        let mut step = super::groups::tests::step(crate::computer::intelligence::LAND, 0);
        let mut land = sub_group(&ids, 0);
        (land.state, land.active) = (super::LOADING, true);
        let next = super::loading(&mut world, &mut step, &mut land, (&fleet, 1, false));
        assert_eq!(next, super::REGROUP, "room for two of three");
        super::groups::enter(&mut world, &mut step, &mut land, next);
        let split = [(u16::try_from(step.at).unwrap(), super::groups::Posted::Split)];
        assert!(world.groups.posted(1, 0).eq(split), "a split");
        let after = super::regroup(&mut world, &mut step, &mut land, (Some(&fleet), 1));
        assert_eq!(after, super::LOADING, "those left load");
        assert_eq!(super::regroup(&mut world, &mut step, &mut land, (None, 1)), super::IDLE);
    }

    /// With nobody the ship can take, whoever is left still walks to its tile, aiming at the
    /// tile's corner (0044aeff to 0044b041), and a split is posted.
    #[test]
    fn the_left_walk_to_an_empty_ship() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let ship = world.spawn(1, 5, 9.5, 8.5, None).unwrap();
        let unit = world.spawn(1, 2, 3.5, 4.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        let mut step = super::groups::tests::step(crate::computer::intelligence::LAND, 0);
        world.groups.group_mut(1, 0).mission = Some(super::groups::Mission::Attack);
        let mut fleet = sub_group(&[ship], super::BY_SEA);
        fleet.partner = 1;
        let scripted = crate::behavior::action::IDLE;
        world.units[crate::map::index(index)].action = scripted;
        board(&mut world, &mut step, &mut sub_group(&[unit], 0), &fleet);
        let split = [(0, super::groups::Posted::Split)];
        assert!(world.groups.posted(1, 0).eq(split), "a split");
        assert_eq!(step.orders, 1, "one order");
        let target = world.unit(unit).unwrap().goal.target;
        let crate::behavior::Target::Location { x, y, point, .. } = target else {
            panic!("walking: {target:?}")
        };
        assert_eq!((x, y), (9, 8), "the ship's tile");
        assert_eq!(point, crate::behavior::Point::exact(9.0, 8.0, 0.0), "its corner");
    }
}
