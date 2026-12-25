//! Attack groups and their sub-groups (`EECPAttackGroup`, `EECPAttackSubGroup`, the per-unit
//! records `EECPAttackSubGroupUnit`, and the land, sea and air state machines `EECPASGLand`,
//! `EECPASGSea`, `EECPASGAir`; `notes/computer_players.md` 5.2.1 and 5.2.2), kept in the world
//! so they are saved and checksummed.
//!
//! A group splits its units by movement type into a sea, a land and an air sub-group. Each
//! sub-group carries its task (`EECPAGTask` at `+0xfc`): a kind, a mode, an active flag, a point
//! to march on and a location. An attack's task comes from the launcher inactive, so the
//! sub-group takes kind 8 with the attack's point and becomes active (`virtual_5`, 00459b93);
//! a town's defence comes active with kind 1 and mode 2 (`004753a9`).
//!
//! Each update (`UpdateState`: land 004491dd every 2.5 s, air 00442dba every 3 s, sea 0044ed11
//! at every think) first scans for enemies around the units when its scan time has come
//! (`virtual_36`, 0045be53) or drops those no longer hostile (`virtual_112`, 0045ef78), then
//! runs each unit's own update on its 1 s deadline (`virtual_111`, 0045f154, and the unit's
//! `UpdateState` 004637de), then tests its conditions (`CheckCondition` 0045e888, land
//! 0044c6db) and moves between states (`SetState` 0045e6d1, land 00448f51): 0 dispatches the
//! mission, 6007 marches on the point and disbands there (1002), 6002 and 6008 hold a defence
//! at its location with random waits, 3000 fights while enemy fighters are listed and 3004
//! falls back to the player's nearest town (allies' towns are never taken, as read).
//!
//! An attack's land and sea sub-groups start empty, their units held in the sub-group's
//! personnel request (`EECPPersonnelRequest` at `+0x188`, made by slot 2, 00459980, from the
//! group's classes and the units at hand). State 0 without units goes to 1000, which waits for
//! the request to fill (condition 1000, slot 4, 00459aad) and then rallies (1001): the entry
//! (`EnterState1001`, 0045bd56) takes the request's units in and regroups them on the centre of
//! their rectangle (slot 81, 0045ad9b) with a 30 s deadline, and 1001 returns to 0 once every
//! unit has arrived or the deadline passed (condition 1001, slot 3, 00459add).
//!
//! A launched attack's land and sea sub-groups start with no task (slot 5 is not called for
//! an inactive one); after the rally (slot 81 writes its centre to the point `+0xe8`) they enter
//! state 0, whose entry gives land the last of the target player's buildings it can reach as a
//! kind 2 region (`FUN_00454485`, `BestInfluenceRegionToAttack` 00455ecf). Condition 1018
//! (slot 72) then holds for every active land task whose point or units stand in a sub-sector
//! (`computer::sectors`), so land goes 0 → 1004 → 2000, plans its route (one leg, or a leg to
//! the coast and a crossing by ship), takes and walks its legs (2003, 2001) and, across water,
//! has a transport sub-group found (slot 146, `computer::transport_group`), boards it (8000,
//! 2005) and rides to the landing (2006, `computer::landing`), then plans again from the far shore; at the region it holds (10000) until slot 113
//! finds the region done, and takes the next. Condition 1020 (slot 91) draws once in the first
//! update of 1001 and may end the rally early (5.2.5).
//!
//! Stand-ins and gaps are marked where they stand: the route query's and its legs' in
//! `computer::land_route`, the target scores' in `computer::targeting`.
//!
//! Each task handed over through slot 5 draws the sub-group's aggressiveness (`Aggressiveness`,
//! slot 82), as every task the original builds carries none of its own.

use super::intelligence::{AIR, LAND, MOVEMENTS, SEA};
use super::land_route::LEGS_MAX;
use super::location_object::LocationObject;
use super::task_target::GoneTarget;
use super::{Computer, Computers, Difficulty};
use crate::scalar::X87;
use crate::world::{PLAYER_COUNT_MAX, World};
use core::f32::consts::{FRAC_PI_2 as HALF_PI, PI, TAU};

pub(super) mod beside;
pub(super) mod load;
pub(crate) mod older;
pub mod store;

use store::Places;
pub use store::{At, List, View};

/// Groups one player keeps at once. The original keeps any number: an attack's, and every defence
/// group sent to a town, which outlives the package that sent it (`computer::aid`). The user's
/// saved games hold up to 39 (`scenario`'s `users_computer_records`).
///
/// A player with this many has them past any game seen, and a new one stops the game
/// ([`free_slot`]) **[port: the original has no bound]**.
pub const GROUPS_MAX: usize = 160;
/// Units one sub-group holds, and slots its personnel request does. The original's lists grow; the
/// port's hold the most a lobby game's can come to ([`longest_request`]), with a few left for the
/// priests, prophets and heroes that join past the size. The saved games hold up to 130 and 409.
/// A request's units all join at its rally, so they are the same.
pub const MEMBERS_MAX: usize = 3840;
pub const SLOTS_MAX: usize = MEMBERS_MAX;
/// The members a sub-group's walks hold beside it in small room; the few with more take the whole
/// room, which is filled at every call.
pub(super) const FEW_MEMBERS: usize = 128;
const _: () = assert!(FEW_MEMBERS < MEMBERS_MAX, "fewer");
/// The most a lobby's population limit can be (NeoEE's `dbworld` row 26; the base game's is 1200).
const LOBBY_LIMIT_MAX: usize = 4000;
const _: () = assert!(longest_request(LOBBY_LIMIT_MAX / 2) < MEMBERS_MAX, "a game of two");

/// The most classes one attack asks for, all of one type, of a computer player whose even share
/// of the population limit is `share` (`ComputeGroupSize_00495569`). Its own cap is the share, a
/// fifth more with the team's population wonder (0052d3fe) and the tech's five; on hard its target
/// is up to 1.4 of that (0042f7a5, attribute 98), of which it keeps up to 0.45 as citizens. While
/// an enemy team holds the wonders to win, the military's room is 0.95 of the own cap (0047049e)
/// and an attack on such a wonder lets every citizen but five go for as much room again. The size is
/// the least of the enemy's strength and this.
const fn longest_request(share: usize) -> usize {
    assert!(share > 0, "a player in the game");
    let own = share + share / 5 + 5;
    let citizens = (own * 14 / 10 * 45 + 50) / 100;
    let room = (own * 95).div_ceil(100);
    assert!(citizens > 5, "more than it keeps");
    room + citizens - 5
}
/// Enemies one of a sub-group's two lists holds: all one search hands back
/// ([`crate::regions::FOUND_MAX`]), so a list never leaves out one that was found; a search that
/// comes back full may have stopped short, and stops the game. The
/// original keeps the whole query (00448011), and from 40 and 80 on scans less often (0045be53).
/// The members' box grown by twenty tiles can cover most of a late game's enemies: at 255 a
/// deathmatch lost the best target off the query's front, and the choice with it.
pub const ENEMIES_MAX: usize = crate::regions::FOUND_MAX;
/// The enemies of each list among a head's words, which a save always holds; those past them
/// follow the route's, as many as the counts say ([`View::far_enemies`]).
const NEAR_ENEMIES: usize = 32;
const _: () = assert!(NEAR_ENEMIES < ENEMIES_MAX, "some follow");
/// The sub-group states ported (`+0x74`): idle (the mission's dispatch), disband (posts the
/// group order of kind 1 that removes the sub-group), fight, fall back, hold a defence, march,
/// and pick a new point.
pub const IDLE: u16 = 0;
/// Waiting for the personnel request to fill (1000), and rallying its units (1001).
pub const GATHER: u16 = 1000;
pub const RALLY: u16 = 1001;
pub const DISBAND: u16 = 1002;
pub const FIGHT: u16 = 3000;
pub const RETREAT: u16 = 3004;
pub const APPROACH: u16 = 6002;
pub const MARCH: u16 = 6007;
pub const REPOINT: u16 = 6008;
/// Going after the task's target unit (6006, kinds 7 and 12): the entry (slot 100,
/// `ArmRetargetWait` 0045ec4e) draws the retarget wait, re-reads the location from the target
/// and sends the units there; land leaves it for 3000 on enemy fighters, for 0 when the target
/// is gone (the re-test, slot 117) and for 1004 on condition 1018.
pub const PURSUE: u16 = 6006;
/// The air's hold (4001, `EECPASGAir::SetState` 00442cf5, slot 123 004427cb): an active task
/// not yet dispatched waits here, its units sent to the task's location; it returns to 0 once
/// the task's re-test (condition 1002) fails.
pub const HOLD: u16 = 4001;
/// The states a saved sub-group may hold (a disbanding one is freed in its update).
const STATES: [u16; 30] = [
    IDLE, GATHER, RALLY, FIGHT, RETREAT, APPROACH, MARCH, REPOINT, ROUTE, ARRIVE, CROSS, LEG,
    NEXT_LEG, FERRY, ABOARD, BOARD, HOLD, PURSUE, BREACH, LOADING, STRAGGLING, HELD_UP, CARRIED,
    SHEDDING, SAILING, LANDED, RELANDING, AGROUND, PARTING, REGROUP,
];
/// The sea's 1006: its submarines asked to leave the other ships (condition 1020, slot 31's orders
/// of kinds 2 and 7), until the group runs the orders at the end of the same update.
pub const PARTING: u16 = 1006;
/// The legs to a task point (land, 004491dd; `notes/computer_players.md` 5.2.6): condition 1018
/// leads from 0 to 1004, which with an active task and units plans the route (2000; the sea's
/// stand-in uses the same number to move straight there). The route's legs are walked (2003 takes
/// the next, 2001 walks it), and a route over water needs a transport: 2004 waits for one, 8000
/// boards it and 2006 rides it to the landing.
pub const CROSS: u16 = 1004;
pub const ROUTE: u16 = 2000;
pub const LEG: u16 = 2001;
pub const NEXT_LEG: u16 = 2003;
/// Breaking through the wall, gate or building in the way (2002, `computer::breach`): entered
/// from 2001 when the point `+0x234` is found (condition 1007, slot 122).
pub const BREACH: u16 = 2002;
pub const FERRY: u16 = 2004;
pub const ABOARD: u16 = 2006;
pub const BOARD: u16 = 8000;
/// Boarding's other states (land, 004491dd; `computer::landing`): its passengers loading (2005),
/// some of them left ashore as the rest ride (2007), and held up by enemies (3003); every unit
/// in somebody's container with no transport of its own (9001, which nothing reaches), and letting those still ashore
/// go (9002).
pub const LOADING: u16 = 2005;
pub const STRAGGLING: u16 = 2007;
pub const HELD_UP: u16 = 3003;
/// Land's 1007: whoever the ships have no room for splits off (slot 31 with 0), and at the next
/// update those left load again (2005).
pub const REGROUP: u16 = 1007;
pub const CARRIED: u16 = 9001;
pub const SHEDDING: u16 = 9002;
/// A transport sub-group's states (`computer::transport_group`): under way to the landing with
/// its passengers (8001), their landing done (8002), sent to another landing by its passengers
/// (8003), and shifting off a shore nobody can board from (9003).
pub const SAILING: u16 = 8001;
pub const LANDED: u16 = 8002;
pub const RELANDING: u16 = 8003;
pub const AGROUND: u16 = 9003;
/// While planning its route, a land sub-group updates every half second (`local_8 = 500`).
pub const ROUTE_MS: u32 = 500;
/// Landing points a land sub-group keeps as used (`+0x1e8`). Until the transport is let go
/// ([`release_transport`]), which empties it, the original's vector only grows: `FUN_00447118`
/// erases an entry only when the same landing is chosen again past its time, and
/// `IsUnusedLandingPoint` (0044a9c5) passes over every entry, past its time or not, so no choice
/// gives a listed tile again and each refusal (00446bb6) of a new landing adds one. A list fills
/// when a sub-group is refused at every tile its choices give: in the games played, the
/// edge-line tiles of the map's edge area, which the air's random point (0044b30d) draws and
/// every transport refuses (0060a15b); those are at most two sides of the largest map. The
/// bound holds them and as many more; past it the game stops **[port]**.
pub const USED_MAX: usize = 2 * rts_engine::map::SIDE_MAX as usize + 128;
/// Those among a head's words, which a save always holds; the rest follow the route's far tiles.
const NEAR_USED: usize = 8;
const _: () = assert!(NEAR_USED < USED_MAX, "some follow");
/// The transport kind of ships (`transport::KINDS[2]`, unit class 18).
pub(super) const NAVAL: usize = 2;
/// At the task point (10000, entered by the kind 2 dispatch, slot 105): its entry moves the
/// units there unless within ten tiles (slot 32, 0045bbb7); land has no case for it, so the
/// next update returns to 0 (004492b1).
pub const ARRIVE: u16 = 10000;
/// The rally's deadline (`SetState(1001)`: `+0x1c4` = now + 30000).
pub const RALLY_MS: u32 = 30_000;
/// The formation modes (`+0x1cc`): split by clusters (9, slot 91's switch), and tried (10).
pub const FORMATION_CLUSTERS: u8 = 9;
pub const FORMATION_TRIED: u8 = 10;
/// Split by what the transport cannot carry (1, slot 146) and by who is ashore (11, state 9002).
pub const FORMATION_UNCARRIED: u8 = 1;
pub const FORMATION_ASHORE: u8 = 11;
/// The formations a sub-group may hold, 0 for none.
const FORMATIONS: [u8; 5] =
    [0, FORMATION_UNCARRIED, FORMATION_CLUSTERS, FORMATION_TRIED, FORMATION_ASHORE];
/// A rallying unit whose path has fewer waypoints than this has arrived (00459add: `u+0x8c`).
const ARRIVED_WAYPOINTS: u32 = 11;
/// A unit's states (`EECPAttackSubGroupUnit +0x58`, `SetState` 00463688, `UpdateState`
/// 004637de): none; pulling back to its sub-group (105); attacking a listed enemy (300); off the
/// map (700); and looking (800), which moves on to 300 or, when the last search found nothing,
/// to 105.
pub const UNIT_IDLE: u16 = 0;
pub const UNIT_PULL_BACK: u16 = 105;
pub const UNIT_ATTACK: u16 = 300;
pub const UNIT_AWAY: u16 = 700;
pub const UNIT_LOOK: u16 = 800;
/// A caster pulling back (`computer::prophets`).
pub const UNIT_RETREAT: u16 = 905;
/// The sick walking up to an enemy to infect, and the healthy running from a sick one
/// (`computer::afflicted`).
pub const UNIT_INFECT: u16 = 301;
pub const UNIT_SHUN: u16 = 901;
const UNIT_STATES: [u16; 8] = [
    UNIT_IDLE,
    UNIT_PULL_BACK,
    UNIT_ATTACK,
    UNIT_INFECT,
    UNIT_AWAY,
    UNIT_LOOK,
    UNIT_SHUN,
    UNIT_RETREAT,
];
/// What state 800's entry decides (`+0x5c`): nothing yet, pull back (1) or attack (2).
const OUTCOME_PULL_BACK: u8 = 1;
const OUTCOME_ATTACK: u8 = 2;
/// Task kinds (`+0x124`): a town's defence and an attack.
pub const KIND_DEFEND: u8 = 1;
pub const KIND_ATTACK: u8 = 8;
/// The answer to an attack (`RespondToAttack` 0047111d) and a wonder's defence
/// (`DefendWonder_0047283e`): both hold their location as kind 1 does, since every test and
/// dispatch that reads the kind takes 1, 10 and 11 alike (the dispatch 0045e4f9, the re-test
/// 0045f1a3 through slot 115, the machines' arms to 6002), but the attack response lists its
/// own kind apart (`FUN_00473a53`).
pub const KIND_RESPOND: u8 = 10;
pub const KIND_DEFEND_WONDER: u8 = 11;
/// Tasks at a unit (`+0x118`): a target a trigger or the launcher's wonder branch names (7) and
/// an enemy's wonder (`AttackEnemyWonder_00472427`, 12). The dispatch (slot 108) and the
/// re-test (slot 117) take both alike; only condition 3003 (sea 10000 → 6006) is kind 7's own.
pub const KIND_TARGET: u8 = 7;
pub const KIND_WONDER: u8 = 12;

/// Whether a task of `kind` goes after its target unit (kinds 7 and 12, state 6006).
pub fn pursues(kind: u8) -> bool {
    let pursuing = matches!(kind, KIND_TARGET | KIND_WONDER);
    assert!(!pursuing || !holds(kind), "a pursuit is no defence");
    assert!(!pursuing || kind != KIND_ATTACK, "a pursuit is no march");
    pursuing
}
/// The retarget wait slot 100 draws (`FUN_005531c2(15000, 70000)`, into `+0x1b4`).
const RETARGET_MS: (u32, u32) = (15_000, 70_000);

/// Whether a task of `kind` holds its location (kinds 1, 10 and 11).
pub fn holds(kind: u8) -> bool {
    let holding = matches!(kind, KIND_DEFEND | KIND_RESPOND | KIND_DEFEND_WONDER);
    assert!(!holding || kind != KIND_ATTACK, "an attack marches");
    assert!(!holding || kind != KIND_REGION, "a region is held at 10000");
    holding
}
/// The kind an attack's land and sea sub-groups take on entering state 0 after the rally: an
/// enemy region to march on (`FUN_00454485`).
pub const KIND_REGION: u8 = 2;
/// The defence's mode (`+0x128`), which lets condition 3010 re-point it when its wait is over.
pub(super) const MODE_DEFEND: u8 = 2;
/// What a sub-group's post was taken from (`+0x1d8`).
pub const POST_NONE: u8 = 0;
pub const POST_AREA: u8 = 1;
pub const POST_REGION: u8 = 2;
pub const POST_TOWN: u8 = 3;
/// The first of the guard post's four chances, attribute 70 (the rest follow).
const GUARD_ATTRIBUTES: usize = 70;
/// The air's choke point and town chances (its slots 42 and 45, 004447d4 and 004447ef: the
/// player's `+0xbf4` and `+0xc24`, which `Initialize` 00431697 copies from attributes 77 and
/// 78), and the chance its and the helicopters' slot 44 (004447e8) answer, which always ignores
/// the area.
const AIR_GUARD_ATTRIBUTES: [usize; 2] = [77, 78];
const FLYING_ANYWHERE: f32 = 1.0;
/// The attribute whose first value is the choke point post's trim (`+0xd94`, `DAT_008d0d60`).
const CHOKE_TRIM_ATTRIBUTE: usize = 86;
/// The guard post's chance of a post on its area's list (`DAT_008254d4`, 0.35).
const AREA_POST_CHANCE: f32 = 0.35;
/// The guard post's chances for a sub-group tagged as all forest walkers (tag 4,
/// `DAT_008254fc`, 0.8) and all cliff walkers (tag 3, `DAT_008254d8`, 0.45).
const FOREST_POST_CHANCE: f32 = 0.8;
const CLIFF_POST_CHANCE: f32 = 0.45;
/// How long after its update each sub-group updates again, by movement type (sea, land, air).
pub const INTERVAL_MS: [u32; MOVEMENTS] = [0, 2500, 3000];
/// The orders a think gives before it leaves the rest of its groups for the next, and the time
/// between the commander's clean-ups (004516c6, 0045113f).
const ORDERS_MAX: u32 = 35;
const SWEEP_MS: u32 = 45_000;
/// A unit's own update comes every second (`+0x70` = now + 1000).
pub const MEMBER_MS: u32 = 1000;
/// The scan's radius in tiles around the units (`+0x198`, 13, at most 20).
pub(super) const SCAN_RADIUS: i32 = 13;
/// Within this squared distance in tiles a point is reached (condition 1003, slot 106: < 65).
const REACH_SQUARED: i64 = 64;
/// Within this squared distance the sea has reached a point its ships cannot enter (0044eb47).
const SEA_REACH_SQUARED: i64 = 900;
/// Within this squared distance a town is near (`virtual_73`: 0x24).
const TOWN_SQUARED: i64 = 36;
/// Above this top speed a unit settles with two waypoints ahead, not six (`DAT_00827610`).
const SETTLED_SPEED: f32 = 13.0;
/// The tile of a unit off the map (`+0x1c`).
const OFF_MAP: i32 = -10_000;
/// A target farther than this, squared, from the sub-group has it re-pointed (slot 55: 100).
const DRIFT_SQUARED: f32 = 100.0;
/// Words one member, one sub-group and one group save as.
const MEMBER_WORDS: usize = 9;
/// The bit of a group's counts that says its members carry their priority (version 282).
const PRIORITY_BIT: u32 = 31;
const HEADER_WORDS: usize = ROUTE_AT + NEAR_LEGS;
/// The route's tiles among a head's words, which a save always holds; those past them follow the
/// head, as many as [`Head::far_route`] has.
const NEAR_LEGS: usize = 32;
const _: () = assert!(NEAR_LEGS < LEGS_MAX, "some follow");
/// The crossing's words: the partner, the carrier, the passage and the push's number; the far
/// point; the used landings' count; then the used landings, a point and its time each.
const CROSSING_AT: usize = 14;
const USED_AT: usize = CROSSING_AT + 3;
/// The word after the crossing: the retarget wait (`+0x1b4`); then the route query's state (the
/// tiles found, done, held: its id is the path manager's counter, which no save keeps), and
/// the route's tiles or legs.
const RETARGET_AT: usize = USED_AT + 2 * NEAR_USED;
const FOUND_AT: usize = RETARGET_AT + 1;
/// Where in that word the count of the route's far tiles begins.
const FAR_BIT: u32 = 16;
const ROUTE_AT: usize = FOUND_AT + 1;
/// The mark that a gone target's words follow, a spare bit of [`Head::flags`].
const GONE_MARK: u32 = 1 << 31;
/// The mark over the same word that the point's object ([`Head::point_object`]) follows those.
const POINT_OBJECT_MARK: u32 = 1 << 30;
const HEAD_WORDS: usize = OBJECT_AT + 2;
/// A slot's words: the unit, then the class with the ordered mark above it.
const SLOT_WORDS: usize = 2;
/// Where a sub-group's enemies begin among its head's words, then its request's expiry.
const ENEMIES_AT: usize = HEADER_WORDS;
const EXPIRY_AT: usize = ENEMIES_AT + NEAR_ENEMIES;
/// The position's cache (5.2.19): the point, its expiry and the box's corners.
const CACHE_AT: usize = EXPIRY_AT + 1;
/// The second enemy list (`+0x40`), then its count.
const STRUCTURES_AT: usize = CACHE_AT + 4;
/// The breach point and its check time.
const BREACH_AT: usize = STRUCTURES_AT + NEAR_ENEMIES + 1;
/// The near enemies' crowding counts and the list's makeup, a byte each ([`SubGroup::crowds`]).
/// When one passes a byte, [`WIDE_MARK`] is set over the second list's count and the high bytes
/// follow the far enemies, laid out the same ([`View::wide_counts`]).
const CROWDS_AT: usize = BREACH_AT + 2;
const CROWD_WORDS: usize = (NEAR_ENEMIES + super::analyzers::MAKEUP) / 4;
const _: () = assert!((NEAR_ENEMIES + super::analyzers::MAKEUP) % 4 == 0, "whole words");
const WIDE_MARK: u32 = 1 << 31;
/// The sub-group's id.
const ID_AT: usize = CROWDS_AT + CROWD_WORDS;
/// The task location's object ([`LocationObject`]), two words.
const OBJECT_AT: usize = ID_AT + 1;
/// Where a sub-group's word holds how many members and how many slots follow its head, above
/// its place in the group.
const MEMBERS_BIT: u32 = 8;
const SLOTS_BIT: u32 = 20;
/// What stands for the place in that word when it does not fit there below this: the place
/// follows in a word of its own.
const FAR_PLACE: usize = (1 << MEMBERS_BIT) - 1;
const _: () = assert!(MORE < FAR_PLACE, "every place an older save names is in the word");
const _: () = assert!(MEMBERS_MAX < 1 << (SLOTS_BIT - MEMBERS_BIT), "the members below the slots");
const _: () = assert!(SLOTS_MAX < 1 << (u32::BITS - SLOTS_BIT), "the slots on top");
/// A group's sub-groups, by place: one of each type the group's switch makes (`FUN_00455a2f`:
/// land 0, sea 1, air 2, the helicopters 5 and the submarines 6), then those pushed to the back
/// of its vector, each type's in a range of its own: what a sub-group splits off (land's at the
/// rally, slot 85, at condition 1020 and round its crossings; the sea's at the rally and at 1020,
/// `computer::sea_split`), an area group's next of a type ([`super::area_groups`]), and the
/// transports. The original pushes as many as it makes. An area group makes another of a type when
/// every one it has holds ten ([`super::area_groups`]), so a player at its own limit of units
/// (some 2,400 of a two-player game's 4,000), all of one type in one area, comes to about 240:
/// each type has places for [`TYPE_PLACES`]. The saved games hold up to 17 of a type in a group
/// (land's; 2 at most of the others', and 5 transports).
pub const SUBS: usize =
    MORE + 5 * TYPE_PLACES - (AIR_SPLIT - SPLIT) - (FERRIES - AIR_SPLIT) - OWN.len()
        + 2 * MORE_STORMS
        + 2;
/// The places of each type of fighting sub-group but the storms', past which the game stops
/// **[port: the original has no bound]**.
pub(super) const TYPE_PLACES: usize = 256;
/// The storms' beyond their first: a prophet's storm lasts eighty seconds, so 160 of a kind at
/// once are past any game.
const MORE_STORMS: usize = 15;
/// The helicopters' sub-group (`EECPASGHelicopter`, type 5): a land sub-group with its own
/// search, route and reach (`notes/computer_players.md` 5.2.25).
pub const HELICOPTER: usize = MOVEMENTS;
/// The submarines' (`EECPASGSubmarine`, type 6): a sea sub-group with its own search.
pub const SUBMARINE: usize = MOVEMENTS + 1;
/// The types' own places, in the order `AttackGroupCreatePersonnelRequests` (00454c70) makes
/// the sub-groups (land 0, sea 1, air 2, 5, 6).
pub const OWN: [usize; 5] = [LAND, SEA, AIR, HELICOPTER, SUBMARINE];
const _: () = assert!(LAND < OWN.len() && SEA < OWN.len() && AIR < OWN.len());
/// Where the pushed land sub-groups' places begin, the sea's, the air's, the helicopters' and
/// the submarines'.
pub const SPLIT: usize = OWN.len();
pub const SEA_SPLIT: usize = SPLIT + 24;
const AIR_SPLIT: usize = SEA_SPLIT + 8;
const HELICOPTER_SPLIT: usize = AIR_SPLIT + 8;
const SUBMARINE_SPLIT: usize = HELICOPTER_SPLIT + 4;
/// The hurricanes' place (`EECPASGSea`, type 7): the sea's machine, in the last of the sea's
/// range. A storm its player's prophet called up is a fighter made like any other, so an area
/// group takes it in for the eighty seconds it lasts ([`super::area_groups`]).
pub const HURRICANE: usize = AIR_SPLIT - 1;
/// The Anti Matter Storms' (type 8): the helicopters' machine (`00446535`), as above.
pub const STORM: usize = SUBMARINE_SPLIT - 1;
const _: () = assert!(HURRICANE > SEA_SPLIT && STORM > HELICOPTER_SPLIT, "places left to both");
/// The transport sub-groups' places (types 3 and 4, `computer::transport_group`): one for each
/// land sub-group crossing, and one for each transport it let go that is not yet removed. NeoEE
/// keeps those too: letting go (00447079, 00450c80) only ends the link, and a transport whose ship
/// is still to come waits five minutes for it, while the land sub-group plans its route again,
/// and asks for another, every ten seconds or so. A group on Small Islands (hunt seed 7052, tick
/// 37,094) held twelve, all the room there was, when NeoEE made it a thirteenth. One land
/// sub-group can so have about thirty waiting, and several cross at once: this is as many as a
/// place in a byte leaves. They are the last places, so more of them move no other's and those
/// an older save names stay the same.
pub const FERRIES: usize = SUBMARINE_SPLIT + 4;
pub const FERRIES_MAX: usize = 200;
/// Where the places that a byte does not hold begin, after the transports': more of each type's,
/// so that those before keep their numbers and an older save its words.
const MORE: usize = FERRIES + FERRIES_MAX;
const MORE_SEA: usize = MORE + TYPE_PLACES - 1 - (SEA_SPLIT - SPLIT);
const MORE_AIR: usize = MORE_SEA + TYPE_PLACES - 1 - (HURRICANE - SEA_SPLIT);
const MORE_HELICOPTERS: usize = MORE_AIR + TYPE_PLACES - 1 - (HELICOPTER_SPLIT - AIR_SPLIT);
const MORE_SUBMARINES: usize = MORE_HELICOPTERS + TYPE_PLACES - 1 - (STORM - HELICOPTER_SPLIT);
const MORE_HURRICANES: usize = MORE_SUBMARINES + TYPE_PLACES - 1 - (FERRIES - SUBMARINE_SPLIT);
const MORE_ANTI_MATTER: usize = MORE_HURRICANES + MORE_STORMS;
const _: () = assert!(SUBS == MORE_ANTI_MATTER + MORE_STORMS, "the last places");
const _: () = assert!(INTERVAL_MS[SEA] == 0 && INTERVAL_MS[LAND] == 2500);
const _: () = assert!(ENEMIES_MAX <= u16::MAX as usize, "a count fits a half word");
const _: () = assert!(SLOTS_MAX <= MEMBERS_MAX, "a whole request joins at once");
const _: () = assert!(SCAN_RADIUS > 0 && SCAN_RADIUS <= 20, "the scan's cap");
const _: () = assert!(REACH_SQUARED == 8 * 8 && TOWN_SQUARED == 6 * 6, "eight and six tiles");
const _: () = assert!(crate::transport::KINDS[NAVAL] == 18, "ships carry");
/// The bits a transport's kind (3 or 4) and its passage (at most 2) take of their bytes among the
/// crossing's words ([`Head::crossing_words`]).
const CARRIER_BITS: u32 = 3;
const PASSAGE_BITS: u32 = 2;
const PARTNER_BITS: u32 = 16 - CARRIER_BITS;
const _: () = assert!(store::KEPT_MAX < 1 << (16 - PASSAGE_BITS), "a push's number");
const _: () = assert!(super::transport_group::BY_AIR < 1 << CARRIER_BITS, "a kind in its bits");
const _: () = assert!(SUBS < 1 << PARTNER_BITS && USED_MAX < u16::MAX as usize, "a place, a count");
const _: () = assert!(GROUPS_MAX < 255, "a slot in a byte");
/// The orders waiting at once in the queues of all of a player's groups ([`store::Queue`])
/// **[port: the original's queues grow, and past this the game stops]**: the removal of every
/// sub-group a player keeps, which waits once however often it is posted, and as many splits
/// besides. A blow that empties every sub-group of a player's one area at once comes to about 240
/// with 2,400 units, ten to each.
pub(super) const POSTED_MAX: usize = 1024;
const _: () = assert!(POSTED_MAX >= 2 * store::KEPT_MAX, "each one's removal and a split");
const _: () = assert!(POSTED_MAX < 1 << (PRIORITY_BIT - POSTED_BIT), "a count in its bits");
/// Where the count of the waiting orders begins, above the sub-groups', in a group's words.
const POSTED_BIT: u32 = 16;

/// What a group is for: an attack or a town's defence (aid).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mission {
    Attack,
    Defend,
    /// A group of an area made from the personnel a loaded game's restart hands over
    /// (`FUN_00450e07`, `computer_restart`): its land sub-group guards a town of its own.
    Personnel,
}

/// One unit of a sub-group (`EECPAttackSubGroupUnit`): its state, when it next updates, when
/// it re-picks its target, the target (`+0x48`), what state 800 decided (`+0x5c`) and whether
/// its last search found nothing (`+0x74` = -1), and whether slot 83 has ever counted it among
/// the sub-group's first quarter (`+0x80`, never cleared; `computer::member_order`), and whether
/// it stands by (`+0x82`, [`stand_by`]), taking no order and making no update of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: u32,
    pub state: u16,
    pub outcome: u8,
    pub missed: bool,
    pub marked: bool,
    pub standby: bool,
    pub due_ms: u32,
    pub retarget_ms: u32,
    pub target: Option<u32>,
    /// Two of its personality's values (`RandomizePersonality` 00463340): its courage (`+0x60`)
    /// and its boldness (`+0x64`), which the casters read (`computer::prophets`).
    pub courage: Share,
    pub boldness: Share,
    /// A caster's analyzers the next retreat test passes over (their `+0x34`), a bit per power
    /// of its class.
    pub skips: u16,
    /// Its priority (`+0x7c`), set as the record is made (00461551) and kept: slot 83's key
    /// ([`super::member_order::priority`]); [`Member::UNSET`] until the first sort.
    pub priority: u32,
}

/// A personality's value, `0..=1`, by its bits; 0.5 until drawn (the record's constructor).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share(u32);

impl Default for Share {
    fn default() -> Share {
        assert!(Share::HALF.value() > 0.0, "above nothing");
        assert!(Share::HALF.value() < 1.0, "below everything");
        Share::HALF
    }
}

impl Share {
    const HALF: Share = Share(0.5f32.to_bits());

    pub(crate) fn of(value: f32) -> Share {
        assert!((0.0..=1.0).contains(&value), "a share");
        let share = Share(value.to_bits());
        assert_eq!(share.value().to_bits(), value.to_bits(), "the same value back");
        share
    }

    pub(crate) fn value(self) -> f32 {
        let value = f32::from_bits(self.0);
        assert!(value <= 1.0, "a share");
        assert!(value >= 0.0, "a share");
        value
    }
}

impl Default for Member {
    fn default() -> Member {
        Member::EMPTY
    }
}

impl Member {
    /// A record as its constructor leaves it, of no unit yet.
    pub(crate) const EMPTY: Member = Member {
        id: 0,
        state: UNIT_IDLE,
        outcome: 0,
        missed: false,
        marked: false,
        standby: false,
        due_ms: 0,
        retarget_ms: 0,
        target: None,
        courage: Share::HALF,
        boldness: Share::HALF,
        skips: 0,
        priority: Member::UNSET,
    };

    /// The priority of a record slot 83 has not keyed yet.
    pub(crate) const UNSET: u32 = u32::MAX;

    fn words(&self) -> [u32; MEMBER_WORDS] {
        let state = u32::from(self.state)
            | u32::from(self.outcome) << 16
            | u32::from(self.missed) << 24
            | u32::from(self.marked) << 25
            | u32::from(self.standby) << 26;
        let words = [
            self.id,
            state,
            self.due_ms,
            self.retarget_ms,
            self.target.unwrap_or(u32::MAX),
            self.courage.0,
            self.boldness.0,
            u32::from(self.skips),
            self.priority,
        ];
        assert_eq!(words[4] == u32::MAX, self.target.is_none(), "a target or none");
        assert!(self.target != Some(self.id), "nobody attacks itself");
        assert!(UNIT_STATES.contains(&self.state), "a unit state");
        assert!(self.outcome <= OUTCOME_ATTACK, "an outcome");
        words
    }

    /// A member from its words: [`MEMBER_WORDS`] of them, or one fewer as saves before version
    /// 282 wrote it, its priority left unset.
    fn from_words(words: &[u32]) -> Option<Member> {
        assert!(words.len() + 1 >= MEMBER_WORDS, "one member's words");
        assert!(words.len() <= MEMBER_WORDS, "one member's words");
        let state = u16::try_from(words[1] & 0xffff).expect("masked");
        let outcome = u8::try_from(words[1] >> 16 & 0xff).expect("masked");
        let (missed, marked) = (words[1] >> 24 & 1, words[1] >> 25 & 1);
        let standby = words[1] >> 26;
        let target = (words[4] != u32::MAX).then_some(words[4]);
        let known = UNIT_STATES.contains(&state) && outcome <= OUTCOME_ATTACK && standby <= 1;
        let shares = words[5..7].iter().all(|w| (0.0..=1.0).contains(&f32::from_bits(*w)));
        // An idle Bomber may aim at its task's target (`computer::air_members`).
        if !known || !shares || target == Some(words[0]) {
            return None;
        }
        let member = Member {
            id: words[0],
            state,
            outcome,
            missed: missed == 1,
            marked: marked == 1,
            standby: standby == 1,
            due_ms: words[2],
            retarget_ms: words[3],
            target,
            courage: Share(words[5]),
            boldness: Share(words[6]),
            skips: u16::try_from(words[7]).ok()?,
            priority: words.get(8).copied().unwrap_or(Member::UNSET),
        };
        assert!(member.target != Some(member.id), "nobody attacks itself");
        assert_eq!(member.words()[..words.len()], words[..], "the same words back");
        Some(member)
    }
}

/// A sub-group's aggressiveness (`+0x19c`), which the route planner's weights carry (entry 4,
/// `ComputeRouteWeights` 0045b045). It is always a whole number of tenths, 1 to 10, so the port
/// keeps the tenths; the constructor (00459478) starts it at 0.5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aggressiveness(pub(super) u8);

impl Default for Aggressiveness {
    fn default() -> Aggressiveness {
        Aggressiveness(5)
    }
}

impl Aggressiveness {
    /// The value as the original stores it: the tenths `fild`'d and multiplied by 0.1f
    /// (`DAT_00827810`) into one `f32`.
    pub fn value(self) -> f32 {
        let value = f32::from(self.0) * 0.1;
        assert!((1..=10).contains(&self.0), "a whole number of tenths");
        assert!(value > 0.0 && value <= 1.0, "within the clamp");
        value
    }

    /// `RandomizeAggressiveness` (slot 82, 0045af8c): one fraction picks the range of a second
    /// draw, `U(8, 11)` at or under 0.42 (`DAT_00827814`), `U(1, 10)` under 0.75 (`DAT_008257b0`)
    /// and `U(1, 3)` above, in tenths; the clamp to 0.01..1.0 makes 11 tenths 1.0 and leaves the
    /// rest, never under one tenth.
    pub(crate) fn randomize(world: &mut World<'_>) -> Aggressiveness {
        let drawn = world.random_quotient();
        let tenths = if drawn <= 0.42f32 {
            world.random_integer(8, 11)
        } else if drawn < 0.75f32 {
            world.random_integer(1, 10)
        } else {
            world.random_integer(1, 3)
        };
        let tenths = u8::try_from(tenths.min(10)).expect("at most ten");
        assert!((1..=10).contains(&tenths), "a whole number of tenths");
        assert!(drawn <= 0.42 || tenths <= 10, "the clamp");
        Aggressiveness(tenths)
    }
}

/// One slot of a personnel request (`FUN_00481caa`'s `{unit, class, area, ordered}`): the unit
/// that fills it, 0 while it is open; and, of an open one, the class it waits for and whether a
/// unit was ordered for it from the unit manager (its byte `+0xc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub unit: u32,
    pub class: u16,
    pub ordered: bool,
}

impl Slot {
    /// A slot waiting for class 0.
    pub(crate) const OPEN: Slot = Slot { unit: 0, class: 0, ordered: false };

    /// An open slot waiting for `class`.
    pub(crate) fn of_class(class: u16) -> Slot {
        let slot = Slot { class, ..Slot::OPEN };
        assert_eq!(slot.unit, 0, "open");
        assert!(!slot.ordered, "nothing ordered yet");
        slot
    }

    /// A slot filled by `unit`.
    pub(crate) fn filled(unit: u32) -> Slot {
        assert!(unit != 0, "a unit");
        Slot { unit, ..Slot::OPEN }
    }
}

impl Default for Slot {
    fn default() -> Slot {
        Slot::OPEN
    }
}

/// One sub-group: its own fields, its members and its request's slots. It reads and writes as
/// its [`Head`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubGroup {
    pub head: Head,
    /// Its units (`+0x54`).
    pub members: List<Member, MEMBERS_MAX>,
    /// The personnel request's slots (`+0x188`), in the request's order.
    pub slots: List<Slot, SLOTS_MAX>,
    /// The enemies listed (`FindEnemiesNear`, `computer::enemies_near`): the first list
    /// (`+0x30`, its count [`Head::enemy_count`]) and the second (`+0x40`, its count
    /// [`Head::structure_count`]: wall pieces, towers, gates and wonders), zero past the counts.
    pub enemies: [u32; ENEMIES_MAX],
    pub structures: [u32; ENEMIES_MAX],
    /// Of each of `enemies`, how many others of the list stood within `sqrt(1.8)` tiles at the
    /// last scan (the entry's `+0xc`, `CountEnemyCrowding` 0045eae7): `computer::analyzers`
    /// reads it.
    pub crowds: [u16; ENEMIES_MAX],
    /// The landings found wanting, with when each may be tried again (`+0x1e8`,
    /// `FUN_00446bb6`), as many as [`Head::used_count`]; zero past it.
    pub used: [((u16, u16), u32); USED_MAX],
    /// When it was copied out of the store, to follow what is lost since ([`store::Seen`]).
    pub(crate) seen: store::Seen,
}

impl SubGroup {
    /// One with nothing.
    pub(crate) const EMPTY: SubGroup = SubGroup {
        head: Head::EMPTY,
        members: List::blank(Member::EMPTY),
        slots: List::blank(Slot::OPEN),
        enemies: [0; ENEMIES_MAX],
        structures: [0; ENEMIES_MAX],
        crowds: [0; ENEMIES_MAX],
        used: [((0, 0), 0); USED_MAX],
        seen: store::Seen::NEVER,
    };

    /// Puts its members in the order of `listed` and marks those marked there, when both list the
    /// same units: how slot 83 left them as one of them went.
    fn order_as(&mut self, listed: &[Member]) {
        let count = self.members.len();
        if count != listed.len() {
            return;
        }
        for (at, wanted) in listed.iter().enumerate() {
            let Some(found) = self.members[at..].iter().position(|m| m.id == wanted.id) else {
                return;
            };
            self.members[at..=at + found].rotate_right(1);
            self.members[at].marked |= wanted.marked;
        }
        assert!(self.members.iter().zip(listed).all(|(m, l)| m.id == l.id), "in its order");
        assert_eq!(self.members.len(), count, "nobody lost");
    }
}

impl Default for SubGroup {
    fn default() -> SubGroup {
        SubGroup::EMPTY
    }
}

impl core::ops::Deref for SubGroup {
    type Target = Head;
    fn deref(&self) -> &Head {
        &self.head
    }
}

impl core::ops::DerefMut for SubGroup {
    fn deref_mut(&mut self) -> &mut Head {
        &mut self.head
    }
}

impl From<Head> for SubGroup {
    fn from(head: Head) -> SubGroup {
        SubGroup { head, ..SubGroup::default() }
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
impl SubGroup {
    /// One of `head` with `count` blank members.
    pub(crate) fn crew(head: Head, count: usize) -> SubGroup {
        let mut sub = SubGroup::from(head);
        sub.resize(count);
        sub
    }

    /// Keeps its first `count` members, blank ones after them where it has fewer.
    pub(crate) fn resize(&mut self, count: usize) {
        while self.members.len() > count {
            self.members.remove(self.members.len() - 1);
        }
        while self.members.len() < count {
            assert!(self.members.push(Member::default()), "room");
        }
    }

    /// One of `head` with `ids` as members, in order.
    pub(crate) fn manned(head: Head, ids: &[u32]) -> SubGroup {
        let mut sub = SubGroup::from(head);
        for id in ids {
            assert!(sub.members.push(Member { id: *id, ..Member::default() }), "room");
        }
        sub
    }

    /// One of `head` with a request of open slots for `open`, each ordered, and after them the
    /// slots of the units `held`, as they join.
    pub(crate) fn asking(head: Head, held: &[u32], open: &[u16]) -> SubGroup {
        let mut sub = SubGroup::from(Head { requested: true, ..head });
        for class in open {
            assert!(sub.slots.push(Slot { ordered: true, ..Slot::of_class(*class) }), "room");
        }
        for id in held.iter().rev() {
            assert!(sub.slots.push(Slot::filled(*id)), "room");
        }
        sub
    }

    pub(crate) fn held_list(&self) -> std::vec::Vec<u32> {
        self.view().held_list()
    }

    pub(crate) fn open_list(&self) -> std::vec::Vec<u16> {
        self.view().open_list()
    }
}

/// What the filled share (`+0x24`) of a personnel request says where its slots and its count do
/// not: once it has no slot left, or lapsed with a count too high ([`Head::surplus`]). It is a
/// field, worked out where the slots change and not where it is read, so it depends on what
/// changed them last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Emptied {
    /// 0.0: asked with no slot (004815d4), or its open slots taken off with their class's orders
    /// (`RemoveEmptySlotsOfClass` 00481b26, whose average of no slots is 0, 00484d5a).
    #[default]
    Unfilled,
    /// 1.0: its last unit released (`ReleaseUnit` 0048206e).
    Filled,
    /// 1.0: its slots closed as it lapsed (`CloseUnfilledSlots` 0048199a), and struck off the
    /// personnel's list (0048294d), so that nothing works the share out again. Its sub-group
    /// still holds it.
    Struck,
    /// 1.0, with slots left: it lapsed (0048199a) while its count was too high. The next change
    /// works the share out from the count again.
    Closed,
}

impl Emptied {
    /// Its bits in a saved head's word 8, 9 and 10.
    fn word(self) -> u32 {
        let word = match self {
            Self::Unfilled => 0,
            Self::Filled => 1,
            Self::Struck => 2,
            Self::Closed => 3,
        };
        assert!(word <= 3, "it keeps clear of the surplus, from bit 11");
        word
    }

    fn from_word(word: u32) -> Self {
        assert!(word <= 3, "the reader masks its two bits");
        let ways = [Self::Unfilled, Self::Filled, Self::Struck, Self::Closed];
        let read = ways[crate::map::index(word)];
        assert_eq!(read.word(), word, "the same word back");
        read
    }
}

/// A sub-group's own fields: its state and task, its timers and the enemies it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub state: u16,
    pub enemy_count: u16,
    /// The task's kind, mode and active flag (`+0x124`, `+0x128`, `+0x12c`).
    pub kind: u8,
    pub mode: u8,
    pub active: bool,
    /// When it next updates (`+0x1a8`), next scans (`+0x1a4`), and its retarget wait (`+0x1bc`).
    pub next_ms: u32,
    pub scan_ms: u32,
    pub wait_ms: u32,
    /// The point it marches on (`+0xe8`) and the task's location (`+0x104`), in tiles.
    pub point: (u16, u16),
    pub location: (u16, u16),
    /// The object the point's location names (`+0xf0`, `+0xf4`, `+0xf8`), which goes with it
    /// wherever the point becomes the task's location (`Assign` 0047c8b7). Nothing in play names
    /// one, writing the point's tile alone (0045aebf, 00442647, 0045e00d, 004451aa, 0044f923), so
    /// it is none until a game is loaded: the repair (0045db69) then gives the point the AI area
    /// at its tile (0047c6cc), which stays whatever tile the point takes after it.
    pub point_object: LocationObject,
    /// The object the location names (`+0x10c`, `computer::location_object`): a town for a
    /// town's defence, else none.
    pub object: LocationObject,
    /// The task's target unit (`+0x118`).
    pub target: Option<u32>,
    /// The last of that target, once it is deleted (`computer::task_target`).
    pub gone: Option<GoneTarget>,
    /// The task's own player (`+0x11c`), when it is not its group's: an area's sub-group is
    /// made with a hostile player drawn for it alone (00453e10), whichever the others drew, and
    /// a task from outside (an attack's answer 0047111d, a wonder's, a listed one) brings its own.
    pub enemy: Option<u8>,
    /// How many structures its second list holds ([`SubGroup::structures`]).
    pub structure_count: u16,
    /// Whether it holds a personnel request (`+0x188`), whose slots are [`SubGroup::slots`].
    pub requested: bool,
    /// The filled share of that request once it has no slot left ([`Emptied`]).
    pub emptied: Emptied,
    /// How far that request's count of units (`+0x38`) stands above the units it holds: a load
    /// counts every slot with a unit (004820f0) and then erases those of a unit it has met, out
    /// of the slots alone (0048379f), so the count keeps them. Every other change moves the count
    /// with the slots. The share is the count over the slots, so such a request is full with
    /// this many slots still open, and past full once they are filled ([`View::share_is_whole`]).
    pub surplus: u16,
    /// The request's place in the personnel's list of requests (`+0x14`, in the order they
    /// were made): the personnel's count when it was made (`computer::personnel`).
    pub sequence: u16,
    /// When the request lapses (`+0x34`; `notes/computer_players.md` 5.2.15).
    pub expiry_ms: u32,
    /// Where the request asks its units (`computer::attack_group::request_place`): its town
    /// (`+0x2c`), set when it is made at a town and then to our own town nearest its tile
    /// (`RefreshHomeTown` 00481c6b, at each fill and after a load); its area (`+0x28`), when
    /// made in one; and its tile (`+0x18`), the town's centre. The lapse cancels the units
    /// ordered for the town and area (`CloseUnfilledSlots` 0048199a).
    pub home: u32,
    pub asked_area: u16,
    pub asked_at: (u16, u16),
    /// The rally's deadline (`+0x1c4`).
    pub rally_ms: u32,
    /// The formation mode (`+0x1cc`): 10 once state 1001 has tried slot 91.
    pub formation: u8,
    /// Splits made (`+0x1c8`): raised on both sub-groups when one splits, which closes slot
    /// 91's gate to them.
    pub splits: u8,
    /// The route (5.2.6): planned (`+0x194`'s query done and read by slot 95), the legs left
    /// (`+0x70`, the first `legs` of `route`) and the next one's point (`+0xd0`, `taken` once
    /// 2003 has taken it), and whether it crosses water.
    pub routed: bool,
    pub legs: u16,
    /// The route query (`+0x194`, `crate::computer::land_route`): its request's id (0 for
    /// none), whether it is done (`+0x4c`), and the tiles it found (the first `found` of
    /// `route`, until slot 95 reads them into legs).
    pub query: u32,
    pub done: bool,
    pub found: u16,
    pub route: [(u16, u16); LEGS_MAX],
    pub leg: (u16, u16),
    pub taken: bool,
    pub crossing: bool,
    /// Its id (`+0x1a0`), by which the packages list it (`computer::aid`): from the combat
    /// manager's counter (`+0x5c`), taken as it is made (00459478); 0 for a free place.
    pub id: u32,
    /// Standing by (`+0x1df`, [`stand_by`]): the units a split moves out take its mark.
    pub standby: bool,
    /// Land that once found no air transport to be had (`+0x248`, 0045656e): its route weights
    /// (slot 21) no longer count who fits a helicopter. Never cleared, nor given to a split.
    pub grounded: bool,
    /// The landing point (`+0x20c`), the first point beyond the water (`+0x22c`), (0, 0) for
    /// none, and the landings found wanting with when each may be tried again (`+0x1e8`,
    /// `FUN_00446bb6`).
    pub landing: (u16, u16),
    pub far: (u16, u16),
    /// How many landings it found wanting ([`SubGroup::used`]).
    pub used_count: u16,
    /// The sub-group it crosses with, as its place in the group and one (0 for none): a land
    /// sub-group's transport (`+0x23c`), a transport's passengers (`+0x1e8`). The link holds
    /// only while both name each other ([`super::transport_group::partner`]).
    pub partner: u16,
    /// A transport sub-group's type (3 by sea, 4 by air), 0 for a fighting one, and how far its
    /// passengers are (`+0x1f0`: 1 boarding, 2 unloading).
    pub carrier: u8,
    pub passage: u8,
    /// A land sub-group's boarding (`+0x240`): 1 once `BoardTransport` (0044ac8e) has given a
    /// load goal, 2 once it has entered 2006 with its transport; never cleared but by the
    /// constructor, so a later transport finds it as it was.
    pub boarding: u8,
    /// When it was pushed to the back of the group's vector: the later, the larger.
    pub ordinal: u16,
    /// Its aggressiveness (`+0x19c`), drawn afresh each time it takes a task.
    pub aggressiveness: Aggressiveness,
    /// What its post was taken from (`+0x1d8`): 0 none, 1 an area, 2 an enemy region, 3 a
    /// threatened town (`FUN_00454485`, `ChooseGuardPost_004769f7`). The region search runs
    /// only from 0 and 2.
    pub post: u8,
    /// The pursuit's retarget wait (`+0x1b4`, drawn by state 6006's entry): the sea's kind 7
    /// and 12 re-test (slot 117, 0044f403) reads it.
    pub retarget_ms: u32,
    /// The position's cache (`GetPosition`, slot 16; `notes/computer_players.md` 5.2.19): the
    /// point last answered (`+0x178`), when a recompute is next allowed unforced (`+0x1c0`), and
    /// the box of the members' tiles the last recompute found (`+0x74..+0x80`), which the scan
    /// reads.
    pub cached: (u16, u16),
    pub cache_ms: u32,
    pub low: (u16, u16),
    pub high: (u16, u16),
    /// The land's breach point (`+0x234`, slot 122, `computer::breach`), (0, 0) for none, and
    /// when condition 5007 next searches (`+0x244`).
    pub breach: (u16, u16),
    pub breach_ms: u32,
    /// The kinds of ground its members passed when their mask was last made (`+0x164`,
    /// [`super::land_route::mask`]), a bit a kind: 0 as made and as loaded. Only a sub-group with
    /// nobody left reads it, so no save keeps it, and all who load one begin alike.
    pub passed: u32,
    /// What the enemy list held at the last scan (`+0x130`, `TallyEnemyComposition` 00459a68):
    /// `computer::analyzers` reads it.
    pub makeup: [u16; super::analyzers::MAKEUP],
    /// How far past [`SCAN_RADIUS`] its scan reaches, in tiles (`+0x198` less 13): only the
    /// air's taking in of its request widens it ([`widen`]).
    pub farther: u8,
    /// Whether one of them then carried a calamity's mark (the makeup's `+0x2c`).
    pub afflicted: bool,
}

impl Head {
    /// A free place's: no task, no request, nothing listed.
    pub(crate) const EMPTY: Head = Head {
        state: 0,
        enemy_count: 0,
        kind: 0,
        mode: 0,
        active: false,
        next_ms: 0,
        scan_ms: 0,
        wait_ms: 0,
        point: (0, 0),
        location: (0, 0),
        point_object: LocationObject::None,
        object: LocationObject::None,
        target: None,
        gone: None,
        enemy: None,
        structure_count: 0,
        requested: false,
        emptied: Emptied::Unfilled,
        surplus: 0,
        sequence: 0,
        expiry_ms: 0,
        home: 0,
        asked_area: 0,
        asked_at: (0, 0),
        rally_ms: 0,
        formation: 0,
        splits: 0,
        routed: false,
        legs: 0,
        query: 0,
        done: false,
        found: 0,
        route: [(0, 0); LEGS_MAX],
        leg: (0, 0),
        taken: false,
        crossing: false,
        id: 0,
        standby: false,
        grounded: false,
        landing: (0, 0),
        far: (0, 0),
        used_count: 0,
        partner: 0,
        carrier: 0,
        passage: 0,
        boarding: 0,
        ordinal: 0,
        aggressiveness: Aggressiveness(5),
        post: 0,
        retarget_ms: 0,
        cached: (0, 0),
        cache_ms: 0,
        low: (0, 0),
        high: (0, 0),
        breach: (0, 0),
        breach_ms: 0,
        passed: 0,
        makeup: [0; super::analyzers::MAKEUP],
        farther: 0,
        afflicted: false,
    };
}

impl Default for Head {
    fn default() -> Head {
        Head::EMPTY
    }
}

impl Head {
    /// Its words, with the first [`NEAR_ENEMIES`] of the `lists`: the enemies, the structures
    /// and the enemies' crowds; and the first [`NEAR_USED`] of the landings `used`.
    fn words(
        &self,
        (enemies, structures, crowds): (&[u32], &[u32], &[u16]),
        used: &[((u16, u16), u32)],
    ) -> [u32; HEAD_WORDS] {
        let mut words = [0u32; HEAD_WORDS];
        // The count's low byte lies on top, its high byte below it.
        let [low, high] = self.enemy_count.to_le_bytes();
        words[0] = u32::from(self.state) | u32::from(low) << 24 | u32::from(high) << 16;
        words[1] = u32::from(self.kind)
            | u32::from(self.mode) << 8
            | u32::from(self.active) << 16
            | u32::from(self.post) << 24;
        words[2..5].copy_from_slice(&[self.next_ms, self.scan_ms, self.wait_ms]);
        words[5] = pack(self.point);
        words[6] = pack(self.location);
        words[7] = self.target.unwrap_or(u32::MAX);
        words[8] = u32::from(self.asked_kept())
            | self.enemy.map_or(0, |enemy| u32::from(enemy) + 1) << 1
            | u32::from(self.requested) << 8
            | self.emptied.word() << 9
            | (u32::from(self.surplus) & 0x1f) << 11
            | u32::from(self.sequence) << 16;
        words[9] = u32::from(self.formation)
            | u32::from(self.aggressiveness.0) << 8
            | u32::from(self.splits) << 16
            | u32::from(self.surplus) >> 5 << 24;
        words[10] = self.rally_ms;
        words[11] = pack(self.leg);
        words[12] = pack(self.landing);
        words[13] = self.flags() | if self.gone_kept().is_some() { GONE_MARK } else { 0 };
        words[13] |= if self.point_object_kept().is_some() { POINT_OBJECT_MARK } else { 0 };
        words[CROSSING_AT..RETARGET_AT].copy_from_slice(&self.crossing_words(used));
        words[RETARGET_AT] = self.retarget_ms;
        // The count's low byte, and its high bits over the flags.
        let [low, high] = self.found.to_le_bytes();
        words[FOUND_AT] = u32::from(low)
            | u32::from(self.done) << 8
            | u32::from(self.query != 0) << 9
            | u32::from(high) << 10;
        let far = u32::try_from(self.far_route().len()).expect("bounded");
        words[FOUND_AT] |= far << FAR_BIT;
        for (word, tile) in words[ROUTE_AT..HEADER_WORDS].iter_mut().zip(self.route) {
            *word = pack(tile);
        }
        for (word, id) in words[ENEMIES_AT..EXPIRY_AT].iter_mut().zip(enemies) {
            *word = *id;
        }
        words[EXPIRY_AT] = self.expiry_ms;
        words[CACHE_AT] = pack(self.cached);
        words[CACHE_AT + 1] = self.cache_ms;
        words[CACHE_AT + 2] = pack(self.low);
        words[CACHE_AT + 3] = pack(self.high);
        let listed = words[STRUCTURES_AT..STRUCTURES_AT + NEAR_ENEMIES].iter_mut();
        listed.zip(structures).for_each(|(word, id)| *word = *id);
        let [low, high] = self.structure_count.to_le_bytes();
        words[STRUCTURES_AT + NEAR_ENEMIES] = u32::from_le_bytes([low, self.farther, high, 0]);
        words[BREACH_AT] = pack(self.breach);
        words[BREACH_AT + 1] = self.breach_ms;
        let [counts, wide] = self.count_words(crowds);
        words[CROWDS_AT..ID_AT].copy_from_slice(&counts);
        if wide != [0; CROWD_WORDS] {
            words[STRUCTURES_AT + NEAR_ENEMIES] |= WIDE_MARK;
        }
        words[ID_AT] = self.id;
        words[OBJECT_AT..OBJECT_AT + 2].copy_from_slice(&self.object.words());
        assert!(usize::from(self.enemy_count) <= ENEMIES_MAX, "a bounded list");
        assert!(usize::from(self.legs) <= LEGS_MAX, "bounded legs");
        assert!(usize::from(self.found) <= LEGS_MAX, "a bounded route");
        assert!(usize::from(self.surplus) <= SLOTS_MAX, "slots erased");
        words
    }

    /// The near `crowds` and the makeup: their low bytes' words, then their high bytes'.
    fn count_words(&self, crowds: &[u16]) -> [[u32; CROWD_WORDS]; 2] {
        let mut words = [[0u32; CROWD_WORDS]; 2];
        let crowds = (0..).zip(crowds.iter().take(NEAR_ENEMIES));
        for (at, count) in crowds.chain((NEAR_ENEMIES..).zip(&self.makeup)) {
            for (half, byte) in words.iter_mut().zip(count.to_le_bytes()) {
                half[at / 4] |= u32::from(byte) << (at % 4 * 8);
            }
        }
        assert!(self.makeup.iter().all(|c| usize::from(*c) <= ENEMIES_MAX), "a tally of a list");
        assert!(NEAR_ENEMIES + self.makeup.len() == 4 * CROWD_WORDS, "every count");
        words
    }

    /// The last of its target, when that is gone, whose words then follow its request's place in
    /// a save and the checksum (marked over its route's flags, as the place is).
    fn gone_kept(&self) -> Option<GoneTarget> {
        let gone = self.gone.filter(|gone| self.target == Some(gone.id));
        assert!(gone.is_none() || self.target.is_some(), "a target's");
        assert!(self.gone.is_some() || gone.is_none(), "one kept");
        gone
    }

    /// The object its point names, when it names one, whose words follow the gone target's.
    fn point_object_kept(&self) -> Option<LocationObject> {
        let kept = Some(self.point_object).filter(|object| *object != LocationObject::None);
        assert!(kept.is_none_or(|object| object.words() != [0, 0]), "words that name one");
        assert_eq!(kept.is_none(), self.point_object == LocationObject::None, "none left out");
        kept
    }

    /// Whether its request names a place ([`Head::home`]), whose three words then follow its
    /// head in a save and the checksum (marked by the low bit of its request's word, so a
    /// sub-group with none reads and hashes as before).
    fn asked_kept(&self) -> bool {
        self.home != 0 || self.asked_area != 0 || self.asked_at != (0, 0)
    }

    /// The request's place as words: its town, its area and its tile; none when it names none.
    fn asked_words(&self) -> impl Iterator<Item = u32> + Clone + use<> {
        let words = [self.home, u32::from(self.asked_area), pack(self.asked_at)];
        let count = if self.asked_kept() { words.len() } else { 0 };
        assert!(count == 0 || words != [0, 0, 0], "a place named");
        words.into_iter().take(count)
    }

    /// The route's tiles past the [`NEAR_LEGS`] first, up to the last that is not (0, 0).
    fn far_route(&self) -> &[(u16, u16)] {
        let far = &self.route[NEAR_LEGS..];
        let count = far.iter().rposition(|tile| *tile != (0, 0)).map_or(0, |last| last + 1);
        assert!(count <= LEGS_MAX - NEAR_LEGS, "within the route");
        assert!(count == 0 || far[count - 1] != (0, 0), "a tile at its end");
        &far[..count]
    }

    /// Its route's flags and counts as one word: whether it is routed, the legs (their count's
    /// high bits under its low byte), whether the
    /// leg is taken, whether it crosses water, whether it stands by, whether it is grounded and
    /// whether its last scan saw the sick.
    fn flags(&self) -> u32 {
        let [low, high] = self.legs.to_le_bytes();
        let flags = u32::from(self.routed)
            | u32::from(high) << 1
            | u32::from(low) << 8
            | u32::from(self.taken) << 16
            | u32::from(self.crossing) << 17
            | u32::from(self.standby) << 18
            | u32::from(self.grounded) << 19
            | u32::from(self.afflicted) << 20
            | u32::from(self.boarding) << 21;
        assert_eq!(flags & 0xff80_00f0, 0, "the spare bits clear");
        assert!(self.boarding <= 2, "a boarding's phase");
        assert!(usize::from(self.legs) <= LEGS_MAX, "a bounded route");
        flags
    }

    /// The crossing's words (from [`CROSSING_AT`]) with the first of the landings `used`, and
    /// back.
    fn crossing_words(&self, used: &[((u16, u16), u32)]) -> [u32; RETARGET_AT - CROSSING_AT] {
        let mut words = [0u32; RETARGET_AT - CROSSING_AT];
        // The carrier takes three bits of its byte and the passage two: above them lie the high
        // bits of the partner and of the push's number, which a byte once held whole.
        let [partner, partner_high] = self.partner.to_le_bytes();
        let [ordinal, ordinal_high] = self.ordinal.to_le_bytes();
        assert!(ordinal_high < 1 << (8 - PASSAGE_BITS), "a number below the store's bound");
        words[0] = u32::from_le_bytes([
            partner,
            self.carrier | partner_high << CARRIER_BITS,
            self.passage | ordinal_high << PASSAGE_BITS,
            ordinal,
        ]);
        words[1] = pack(self.far);
        words[2] = u32::from(self.used_count);
        for (pair, (tile, until)) in words[3..].chunks_exact_mut(2).zip(used) {
            (pair[0], pair[1]) = (pack(*tile), *until);
        }
        assert!(usize::from(self.partner) <= SUBS, "a place and one");
        assert!(usize::from(self.used_count) <= USED_MAX, "a bounded list");
        let count = usize::from(self.used_count);
        assert!(used.len() == count || used.len() == NEAR_USED.min(count), "the list or its head");
        words
    }

    /// Takes the crossing's words back; whether they can be.
    fn take_crossing(&mut self, words: &[u32]) -> bool {
        assert_eq!(words.len(), RETARGET_AT - CROSSING_AT, "the crossing's words");
        let [partner, carrier, passage, ordinal] = words[0].to_le_bytes();
        let partner = u16::from_le_bytes([partner, carrier >> CARRIER_BITS]);
        let ordinal = u16::from_le_bytes([ordinal, passage >> PASSAGE_BITS]);
        let carrier = carrier & ((1 << CARRIER_BITS) - 1);
        let passage = passage & ((1 << PASSAGE_BITS) - 1);
        let known = usize::from(partner) <= SUBS && [0, 3, 4].contains(&carrier) && passage <= 2;
        if !known || words[2] as usize > USED_MAX {
            return false;
        }
        (self.partner, self.carrier, self.passage, self.ordinal) =
            (partner, carrier, passage, ordinal);
        (self.far, self.used_count) =
            (unpack(words[1]), u16::try_from(words[2]).expect("within the bound"));
        assert!(usize::from(self.used_count) <= USED_MAX, "a bounded list");
        assert!(self.partner == partner, "taken");
        true
    }

    /// A sub-group from its head's words, the lists' near enemies with it and no member or slot
    /// yet, or `None` for one no game makes.
    fn from_words(words: &[u32; HEAD_WORDS]) -> Option<SubGroup> {
        let byte = |word: u32, shift: u32| u8::try_from(word >> shift & 0xff).expect("masked");
        let state = u16::try_from(words[0] & 0xffff).expect("masked");
        let enemy_count = u16::from_le_bytes([byte(words[0], 24), byte(words[0], 16)]);
        let (kind, mode, active) = (byte(words[1], 0), byte(words[1], 8), words[1] >> 16 & 0xff);
        let post = byte(words[1], 24);
        let known = STATES.contains(&state)
            && (holds(kind) || pursues(kind) || [0, KIND_REGION, KIND_ATTACK].contains(&kind));
        let bounded = usize::from(enemy_count) <= ENEMIES_MAX;
        // The request, from save version 330 how one with no slot left was emptied, and from 347
        // its count's surplus, five bits here and the rest atop word 9.
        let (requested, sequence) = (words[8] >> 8 & 1, words[8] >> 16);
        let emptied = Emptied::from_word(words[8] >> 9 & 3);
        let surplus = u16::try_from(words[8] >> 11 & 0x1f | words[9] >> 24 << 5).expect("13 bits");
        let counted = usize::from(surplus) <= SLOTS_MAX && (surplus == 0 || requested == 1);
        if !counted || emptied == Emptied::Closed && surplus == 0 {
            return None;
        }
        let enemy = byte(words[8], 0) >> 1;
        let formation = Some(byte(words[9], 0)).filter(|f| FORMATIONS.contains(f));
        let tenths = byte(words[9], 8);
        let aggressiveness = (1..=10).contains(&tenths).then_some(tenths);
        if usize::from(enemy) > PLAYER_COUNT_MAX {
            return None;
        }
        if !known || !bounded || mode > 3 || active > 1 || post > POST_TOWN {
            return None;
        }
        let aggressiveness = Aggressiveness(aggressiveness?);
        let flags = words[13];
        let legs = u16::from_le_bytes([byte(flags, 8), byte(flags, 0) >> 1 & 7]);
        let found = u16::from_le_bytes([byte(words[FOUND_AT], 0), byte(words[FOUND_AT], 10)]);
        let (done, asked) = (words[FOUND_AT] >> 8 & 1, words[FOUND_AT] >> 9 & 1);
        // The boarding's phase is at bits 21 and 22, 0 to 2.
        if flags & 0xff80_00f0 != 0
            || flags >> 21 & 3 == 3
            || usize::from(legs) > LEGS_MAX
            || usize::from(found) > LEGS_MAX
            || words[FOUND_AT] >> 13 != 0
            || (done == 1 && asked == 0)
        {
            return None;
        }
        let mut route = [(0u16, 0u16); LEGS_MAX];
        for (tile, word) in route.iter_mut().zip(&words[ROUTE_AT..HEADER_WORDS]) {
            *tile = unpack(*word);
        }
        let mut head = Head {
            state,
            enemy_count,
            kind,
            mode,
            active: active == 1,
            next_ms: words[2],
            scan_ms: words[3],
            wait_ms: words[4],
            point: unpack(words[5]),
            location: unpack(words[6]),
            target: (words[7] != u32::MAX).then_some(words[7]),
            enemy: enemy.checked_sub(1),
            requested: requested == 1,
            emptied,
            surplus,
            sequence: u16::try_from(sequence).expect("shifted"),
            expiry_ms: words[EXPIRY_AT],
            rally_ms: words[10],
            formation: formation?,
            splits: byte(words[9], 16),
            routed: flags & 1 == 1,
            legs,
            query: if asked == 1 { super::land_route::LOADED } else { 0 },
            done: done == 1,
            found,
            route,
            leg: unpack(words[11]),
            taken: flags >> 16 & 1 == 1,
            crossing: flags >> 17 & 1 == 1,
            standby: flags >> 18 & 1 == 1,
            grounded: flags >> 19 & 1 == 1,
            afflicted: flags >> 20 & 1 == 1,
            boarding: u8::try_from(flags >> 21 & 3).expect("masked"),
            landing: unpack(words[12]),
            aggressiveness,
            post,
            retarget_ms: words[RETARGET_AT],
            ..Head::EMPTY
        };
        if !head.take_crossing(&words[CROSSING_AT..RETARGET_AT]) {
            return None;
        }
        (head.cached, head.cache_ms, head.low, head.high) = cache_of(words);
        (head.structure_count, head.farther) = structure_counts(words)?;
        (head.breach, head.breach_ms) = (unpack(words[BREACH_AT]), words[BREACH_AT + 1]);
        head.id = words[ID_AT];
        head.object = LocationObject::from_words([words[OBJECT_AT], words[OBJECT_AT + 1]])?;
        assert!(STATES.contains(&head.state), "a state a save holds");
        let mut sub = SubGroup::from(head);
        let near_used = usize::from(sub.used_count).min(NEAR_USED);
        let pairs = words[USED_AT..RETARGET_AT].chunks_exact(2);
        for (entry, pair) in sub.used[..near_used].iter_mut().zip(pairs) {
            *entry = (unpack(pair[0]), pair[1]);
        }
        sub.enemies[..NEAR_ENEMIES].copy_from_slice(&words[ENEMIES_AT..EXPIRY_AT]);
        let near = &words[STRUCTURES_AT..STRUCTURES_AT + NEAR_ENEMIES];
        sub.structures[..NEAR_ENEMIES].copy_from_slice(near);
        sub.read_counts(&words[CROWDS_AT..ID_AT], 0);
        // Bits no field keeps are no game's.
        let lists = (&sub.enemies[..], &sub.structures[..], &sub.crowds[..]);
        let same = sub.head.words(lists, &sub.used[..near_used]) == *words;
        same.then_some(sub)
    }
}

/// Used landings past the [`NEAR_USED`] first, a point and its time each.
fn far_used(used: &[((u16, u16), u32)]) -> impl Iterator<Item = u32> + Clone + '_ {
    let far = used.get(NEAR_USED..).unwrap_or(&[]);
    assert!(far.len() <= USED_MAX - NEAR_USED, "within the list");
    assert!(far.is_empty() || used.len() > NEAR_USED, "those past the near");
    far.iter().flat_map(|(tile, until)| [pack(*tile), *until])
}

impl SubGroup {
    /// The landings used (`+0x1e8`).
    pub(crate) fn used(&self) -> &[((u16, u16), u32)] {
        assert!(usize::from(self.used_count) <= USED_MAX, "a bounded list");
        assert!(self.used.len() == USED_MAX, "a full array behind");
        &self.used[..usize::from(self.used_count)]
    }

    /// The scan's counts, the crowding and the makeup, a byte each from `words`: the low
    /// (`half` 0) or the high (1).
    fn read_counts(&mut self, words: &[u32], half: u32) {
        assert!(half < 2, "a half word's byte");
        assert_eq!(words.len(), CROWD_WORDS, "the last words of a sub-group");
        let crowds = self.crowds[..NEAR_ENEMIES].iter_mut();
        for (at, held) in crowds.chain(&mut self.head.makeup).enumerate() {
            let shift = u32::try_from(at % 4 * 8).expect("small");
            *held |= u16::try_from(words[at / 4] >> shift & 0xff).expect("masked") << (8 * half);
        }
        assert!(NEAR_ENEMIES + self.makeup.len() == 4 * CROWD_WORDS, "every byte read");
    }

    /// The listed enemies: the first list (`+0x30`).
    pub(crate) fn listed(&self) -> &[u32] {
        assert!(self.enemies.len() == ENEMIES_MAX, "a full list behind");
        assert!(usize::from(self.enemy_count) <= ENEMIES_MAX, "a bounded list");
        &self.enemies[..usize::from(self.enemy_count)]
    }

    /// The second list (`+0x40`): wall pieces, towers, gates and wonders.
    pub(crate) fn structures_listed(&self) -> &[u32] {
        assert!(self.structures.len() == ENEMIES_MAX, "a full list behind");
        assert!(usize::from(self.structure_count) <= ENEMIES_MAX, "a bounded list");
        &self.structures[..usize::from(self.structure_count)]
    }
}

/// A tile, `(x, y)`.
type Tile = (u16, u16);

/// How long a saved sub-group's second enemy list is (the word after its near ones, from
/// [`STRUCTURES_AT`]) and how far past the plain radius it scans; `None` for a count past the
/// list.
fn structure_counts(words: &[u32]) -> Option<(u16, u8)> {
    assert_eq!(words.len(), HEAD_WORDS, "one sub-group's words");
    let [low, farther, high, rest] = words[STRUCTURES_AT + NEAR_ENEMIES].to_le_bytes();
    let count = u16::from_le_bytes([low, high]);
    if usize::from(count) > ENEMIES_MAX || rest != 0 {
        return None;
    }
    assert!(usize::from(count) <= ENEMIES_MAX, "a bounded list");
    Some((count, farther))
}

/// A saved sub-group's position cache (the words from [`CACHE_AT`]): the point, its expiry and
/// the box's corners.
fn cache_of(words: &[u32]) -> (Tile, u32, Tile, Tile) {
    assert_eq!(words.len(), HEAD_WORDS, "one sub-group's words");
    let cache = &words[CACHE_AT..STRUCTURES_AT];
    let (low, high) = (unpack(cache[2]), unpack(cache[3]));
    assert_eq!(cache.len(), 4, "four words");
    (unpack(cache[0]), cache[1], low, high)
}

/// A tile as one word, and back.
fn pack((x, y): (u16, u16)) -> u32 {
    let word = u32::from(x) << 16 | u32::from(y);
    assert_eq!(unpack(word), (x, y), "the same tile back");
    assert_eq!(word >> 16, u32::from(x), "x above");
    word
}

fn unpack(word: u32) -> (u16, u16) {
    let tile = (
        u16::try_from(word >> 16).expect("shifted"),
        u16::try_from(word & 0xffff).expect("masked"),
    );
    assert_eq!(u32::from(tile.0) << 16 | u32::from(tile.1), word, "the same word back");
    assert_eq!(u32::from(tile.1), word & 0xffff, "y below");
    tile
}

/// One group (`EECPAttackGroup`): its mission, the player it is against, the point it goes for
/// (the first target's tile, or the town it defends) and where its sub-groups are kept
/// ([`store::Groups`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub mission: Option<Mission>,
    pub enemy: u8,
    /// The area it was made for (`+0x68`, a personnel group's); 0 for an attack's or a
    /// defence's. A group with an area takes no enemy region (`BestInfluenceRegionToAttack`
    /// 00455ecf returns at once) and guards its area at worst.
    pub area: u16,
    pub point: (u16, u16),
    /// Which of the player's sub-groups stands at each place, one more than its number in the
    /// store; 0 for a free place.
    pub(crate) places: Places,
    /// Whether its vector was found empty as its update removed an emptied sub-group (`+0x6a`,
    /// `FUN_00455790`): the commander's clean-up deletes it (`FUN_004518a2`). A group emptied
    /// since its last update is kept until it has had its turn.
    pub finished: bool,
}

impl Default for Group {
    fn default() -> Group {
        Group::EMPTY
    }
}

impl Group {
    /// A free slot.
    pub(crate) const EMPTY: Group = Group {
        mission: None,
        enemy: 0,
        area: 0,
        point: (0, 0),
        places: Places::EMPTY,
        finished: false,
    };

    /// A group's own two words, before its sub-groups'.
    fn words(&self) -> [u32; 2] {
        let mission = match self.mission {
            None => 0u32,
            Some(Mission::Attack) => 1,
            Some(Mission::Defend) => 2,
            Some(Mission::Personnel) => 3,
        };
        let first = mission
            | u32::from(self.finished) << 7
            | u32::from(self.enemy) << 8
            | u32::from(self.area) << 16;
        assert_eq!(first & 0x7f, mission, "the mission first");
        assert!(mission != 0 || *self == Group::EMPTY, "a free slot holds nothing");
        assert!(usize::from(self.enemy) < PLAYER_COUNT_MAX, "a player slot");
        [first, pack(self.point)]
    }

    /// A group from its two words, with no sub-group yet; `None` for a mission or a player no
    /// group holds.
    fn from_words(words: [u32; 2]) -> Option<Group> {
        let mission = match words[0] & 0x7f {
            0 => None,
            1 => Some(Mission::Attack),
            2 => Some(Mission::Defend),
            3 => Some(Mission::Personnel),
            _ => return None,
        };
        let enemy = u8::try_from(words[0] >> 8 & 0xff).expect("masked");
        let area = u16::try_from(words[0] >> 16).expect("shifted");
        let finished = words[0] >> 7 & 1 == 1;
        let point = unpack(words[1]);
        let group = Group { mission, enemy, area, point, finished, ..Group::EMPTY };
        if usize::from(enemy) >= PLAYER_COUNT_MAX || mission.is_none() && group != Group::EMPTY {
            return None;
        }
        assert_eq!(group.words(), words, "the same words back");
        assert!(group.places.is_empty(), "no sub-group yet");
        Some(group)
    }
}

impl Slot {
    fn words(self) -> [u32; SLOT_WORDS] {
        let words = [self.unit, u32::from(self.class) | u32::from(self.ordered) << 16];
        assert!(self.unit == 0 || words[1] == 0, "a filled slot waits for nothing");
        assert!(words[1] >> 17 == 0, "a class and a mark");
        words
    }

    /// A slot from its words, or `None` for one no request holds.
    fn from_words([unit, rest]: [u32; SLOT_WORDS]) -> Option<Slot> {
        if rest >> 17 != 0 || unit != 0 && rest != 0 {
            return None;
        }
        let class = u16::try_from(rest & 0xffff).expect("masked");
        let slot = Slot { unit, class, ordered: rest >> 16 == 1 };
        assert_eq!(slot.words(), [unit, rest], "the same words back");
        Some(slot)
    }
}

impl<'a> View<'a> {
    /// Whether a save and the checksum take it: a place that holds neither a sub-group nor
    /// anything left of one is the same as a free one.
    fn told(&self) -> bool {
        let told = self.occupied() || *self.head != Head::EMPTY;
        assert!(told || self.members.is_empty(), "nobody left out");
        assert!(told || self.slots.is_empty(), "no request left out");
        told
    }

    /// Its enemies past the [`NEAR_ENEMIES`] first, each followed by its crowd, then its
    /// structures past them.
    fn far_enemies(self) -> impl Iterator<Item = u32> + Clone + use<'a> {
        let enemies = self.enemies.iter().zip(self.crowds).skip(NEAR_ENEMIES);
        let structures = self.structures.iter().skip(NEAR_ENEMIES);
        assert!(self.enemies.len() == self.crowds.len(), "a crowd an enemy");
        assert!(self.enemies.len() == usize::from(self.enemy_count), "as many as it counts");
        let enemies = enemies.flat_map(|(id, crowd)| [*id, u32::from(*crowd)]);
        enemies.chain(structures.copied())
    }

    /// The high bytes of its near crowds and its makeup, when one passes a byte.
    fn wide_counts(self) -> impl Iterator<Item = u32> + Clone + use<'a> {
        let [_, wide] = self.head.count_words(self.crowds);
        let any = wide != [0; CROWD_WORDS];
        assert!(self.crowds.len() <= ENEMIES_MAX, "a bounded list");
        assert!(any || self.head.makeup.iter().all(|c| *c < 256), "none left out");
        any.then_some(wide).into_iter().flatten()
    }

    /// Its words at `place` of its group: the place with how many members and slots follow, its
    /// head's with the far tiles and enemies, the members' and the slots'.
    fn words(self, place: usize) -> impl Iterator<Item = u32> + Clone + use<'a> {
        let word = |count: usize| u32::try_from(count).expect("bounded");
        assert!(place < SUBS && self.members.len() <= MEMBERS_MAX, "a sub-group's bounds");
        assert!(self.slots.len() <= SLOTS_MAX, "a request's bound");
        let far = (place >= FAR_PLACE).then(|| word(place));
        let first = word(place.min(FAR_PLACE))
            | word(self.members.len()) << MEMBERS_BIT
            | word(self.slots.len()) << SLOTS_BIT;
        core::iter::once(first)
            .chain(far)
            .chain(self.head.words((self.enemies, self.structures, self.crowds), self.used))
            .chain(self.head.asked_words())
            .chain(self.head.gone_kept().into_iter().flat_map(GoneTarget::words))
            .chain(self.head.point_object_kept().into_iter().flat_map(LocationObject::words))
            .chain(self.head.far_route().iter().map(|tile| pack(*tile)))
            .chain(far_used(self.used))
            .chain(self.far_enemies())
            .chain(self.wide_counts())
            .chain(self.members.iter().flat_map(Member::words))
            .chain(self.slots.iter().flat_map(|slot| slot.words()))
    }
}

/// What a group read from a save adds to its player's pools.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Room {
    pub(crate) subs: usize,
    pub(crate) members: usize,
    pub(crate) slots: usize,
    pub(crate) used: usize,
    pub(crate) orders: usize,
}

impl Room {
    /// Both together; `None` past what one player keeps, which no save holds.
    pub(crate) fn and(self, other: Room) -> Option<Room> {
        let all = Room {
            subs: self.subs + other.subs,
            members: self.members + other.members,
            slots: self.slots + other.slots,
            used: self.used + other.used,
            orders: self.orders + other.orders,
        };
        let fits = all.subs <= store::KEPT_MAX
            && all.members <= store::MEMBER_POOL
            && all.slots <= store::SLOT_POOL
            && all.used <= store::USED_POOL
            && all.orders <= POSTED_MAX;
        assert!(all.subs >= self.subs, "a sum");
        assert!(all.members >= self.members, "a sum");
        fits.then_some(all)
    }
}

/// `N` words of `next`.
fn taken<const N: usize, E>(next: &mut impl FnMut() -> Result<u32, E>) -> Result<[u32; N], E> {
    const { assert!(N > 0 && N < 1024, "a record's words") };
    let mut words = [0u32; N];
    for word in &mut words {
        *word = next()?;
    }
    Ok(words)
}

impl store::Groups {
    /// Group `slot`'s fields and its sub-groups' as words, in the order the save and the
    /// checksum take them: its own two, how many sub-groups follow and how many orders wait, those
    /// orders, then each sub-group ([`View::words`]).
    pub fn words(&self, player: u8, slot: usize) -> impl Iterator<Item = u32> + Clone + '_ {
        let group = self.group(player, slot);
        let subs = group.places.iter().map(move |place| (place, self.view((player, slot, place))));
        let subs = subs.filter(|(_, sub)| sub.told());
        let count = u32::try_from(subs.clone().count()).expect("a few places");
        assert!(count == 0 || group.mission.is_some(), "a free slot holds nothing");
        assert!(slot < GROUPS_MAX, "a slot");
        let waiting = u32::try_from(self.posted(player, slot).count()).expect("bounded");
        let waiting = waiting << POSTED_BIT;
        let own = group.words().into_iter().chain([count | waiting | 1 << PRIORITY_BIT]);
        let posted = self.posted(player, slot);
        // The place's high byte lies above the order.
        let own = own.chain(posted.map(|(place, order)| {
            let [low, high] = place.to_le_bytes();
            u32::from(low) | order.word() << 8 | u32::from(high) << 16
        }));
        own.chain(subs.flat_map(|(place, sub)| sub.words(place)))
    }

    /// Group `slot` from its words, put there when `write`: the room it takes, or `None` for one
    /// no game makes.
    pub(crate) fn take_words<E>(
        &mut self,
        (player, slot): (u8, usize),
        next: &mut impl FnMut() -> Result<u32, E>,
        write: bool,
    ) -> Result<Option<Room>, E> {
        let Some(group) = Group::from_words(taken(next)?) else { return Ok(None) };
        let counts = next()?;
        let keyed = counts >> PRIORITY_BIT == 1;
        let counts = counts & !(1 << PRIORITY_BIT);
        let (count, waiting) =
            (counts as usize & ((1 << POSTED_BIT) - 1), (counts >> POSTED_BIT) as usize);
        if group.mission.is_none() && counts > 0 || count > SUBS || waiting > POSTED_MAX {
            return Ok(None);
        }
        if write {
            self.begin(player, slot, group);
        }
        // A removal waits once ([`store::Queue::post`]).
        let mut removals = [0u64; SUBS.div_ceil(64)];
        for _ in 0..waiting {
            let [low, order, high, rest] = next()?.to_le_bytes();
            let place = u16::from_le_bytes([low, high]);
            let order = Posted::of(order).filter(|_| usize::from(place) < SUBS && rest == 0);
            let Some(order) = order else { return Ok(None) };
            let (word, bit) = (usize::from(place / 64), 1u64 << (place % 64));
            if order == Posted::Remove && removals[word] & bit != 0 {
                return Ok(None);
            }
            removals[word] |= if order == Posted::Remove { bit } else { 0 };
            if write {
                self.post((player, slot, place.into()), order);
            }
        }
        let (mut room, mut after) =
            (Room { subs: count, orders: waiting, ..Room::default() }, 0usize);
        for _ in 0..count {
            let Some((place, sub)) = SubGroup::read(next, keyed)? else { return Ok(None) };
            if place < after || !sub.view().told() {
                return Ok(None);
            }
            after = place + 1;
            room.members += sub.members.len();
            room.slots += sub.slots.len();
            room.used += sub.used().len();
            if write {
                self.put((player, slot, place), &sub);
            }
        }
        assert!(!write || self.group(player, slot).point == group.point, "the point read");
        assert!(usize::from(group.enemy) < PLAYER_COUNT_MAX, "a player slot");
        Ok(Some(room))
    }
}

impl SubGroup {
    /// It, to read.
    pub fn view(&self) -> View<'_> {
        let (enemies, crowds) = (self.listed(), &self.crowds[..usize::from(self.enemy_count)]);
        let structures = self.structures_listed();
        View {
            head: &self.head,
            members: &self.members,
            slots: &self.slots,
            enemies,
            crowds,
            structures,
            used: self.used(),
        }
    }

    /// How many members it has.
    pub fn count(&self) -> u32 {
        self.view().count()
    }

    /// Whether it holds anyone: units, units in its request, or slots open there.
    pub(crate) fn occupied(&self) -> bool {
        self.view().occupied()
    }

    pub(crate) fn open_count(&self) -> u32 {
        self.view().open_count()
    }

    /// The units held in the request, from its last slot to its first.
    pub(crate) fn held(&self) -> impl DoubleEndedIterator<Item = u32> + Clone + use<'_> {
        self.view().held()
    }

    pub(crate) fn held_count(&self) -> u32 {
        self.view().held_count()
    }

    /// Whether a save of it reads back, as every sub-group play makes does: all but the mask no
    /// save keeps (`Head::passed`).
    fn known(&self) -> bool {
        let mut words = self.view().words(0);
        let read = Self::read(&mut || words.next().ok_or(()), true);
        let known = read.is_ok_and(|read| {
            read.is_some_and(|(place, mut sub)| {
                sub.head.passed = self.passed;
                place == 0 && sub == *self
            })
        });
        assert!(!known || words.next().is_none(), "every word read");
        assert!(!known || self.requested || self.slots.is_empty(), "slots in a request");
        known
    }

    /// The next sub-group of `next`'s words ([`View::words`]) and its place in the group, or
    /// `None` for one no game makes.
    fn read<E>(
        next: &mut impl FnMut() -> Result<u32, E>,
        keyed: bool,
    ) -> Result<Option<(usize, SubGroup)>, E> {
        let first = next()?;
        let mut place = first as usize & ((1 << MEMBERS_BIT) - 1);
        if place == FAR_PLACE {
            place = next()? as usize;
            if place < FAR_PLACE {
                return Ok(None);
            }
        }
        let count = (first >> MEMBERS_BIT) as usize & ((1 << (SLOTS_BIT - MEMBERS_BIT)) - 1);
        let slots = (first >> SLOTS_BIT) as usize;
        if place >= SUBS || count > MEMBERS_MAX || slots > SLOTS_MAX {
            return Ok(None);
        }
        let mut words = taken(next)?;
        // The request's place follows the head when its mark is set.
        let asked = words[8] & 1 == 1;
        words[8] &= !1;
        let gone = words[13] & GONE_MARK != 0;
        let named = words[13] & POINT_OBJECT_MARK != 0;
        words[13] &= !(GONE_MARK | POINT_OBJECT_MARK);
        let far = (words[FOUND_AT] >> FAR_BIT) as usize;
        words[FOUND_AT] &= (1 << FAR_BIT) - 1;
        if far > LEGS_MAX - NEAR_LEGS {
            return Ok(None);
        }
        let wide = words[STRUCTURES_AT + NEAR_ENEMIES] & WIDE_MARK != 0;
        words[STRUCTURES_AT + NEAR_ENEMIES] &= !WIDE_MARK;
        let Some(mut sub) = Head::from_words(&words) else { return Ok(None) };
        if asked {
            let [home, area, tile] = taken(next)?;
            let Ok(area) = u16::try_from(area) else { return Ok(None) };
            (sub.home, sub.asked_area, sub.asked_at) = (home, area, unpack(tile));
            if !sub.asked_kept() {
                return Ok(None);
            }
        }
        if gone {
            let words = taken(next)?;
            let Some(target) = sub.target else { return Ok(None) };
            sub.gone = Some(GoneTarget::from_words(target, words));
        }
        if named {
            let Some(object) = LocationObject::from_words(taken(next)?) else { return Ok(None) };
            sub.point_object = object;
            if object == LocationObject::None {
                return Ok(None);
            }
        }
        for tile in &mut sub.route[NEAR_LEGS..NEAR_LEGS + far] {
            *tile = unpack(next()?);
        }
        if sub.far_route().len() != far {
            return Ok(None);
        }
        for at in NEAR_USED..usize::from(sub.used_count) {
            sub.used[at] = (unpack(next()?), next()?);
        }
        for at in NEAR_ENEMIES..usize::from(sub.enemy_count) {
            let (id, crowd) = (next()?, next()?);
            // The others of the list the scan made, which may have been longer.
            let crowd = u16::try_from(crowd).ok().filter(|c| usize::from(*c) < ENEMIES_MAX);
            let Some(crowd) = crowd else { return Ok(None) };
            (sub.enemies[at], sub.crowds[at]) = (id, crowd);
        }
        for at in NEAR_ENEMIES..usize::from(sub.structure_count) {
            sub.structures[at] = next()?;
        }
        if wide {
            let high: [u32; CROWD_WORDS] = taken(next)?;
            sub.read_counts(&high, 1);
            let mut tallied = sub.makeup.iter().chain(&sub.crowds[..NEAR_ENEMIES]);
            let known = tallied.all(|c| usize::from(*c) <= ENEMIES_MAX);
            if high == [0; CROWD_WORDS] || !known {
                return Ok(None);
            }
        }
        for _ in 0..count {
            let length = if keyed { MEMBER_WORDS } else { MEMBER_WORDS - 1 };
            let mut words = [0u32; MEMBER_WORDS];
            for word in &mut words[..length] {
                *word = next()?;
            }
            let Some(member) = Member::from_words(&words[..length]) else { return Ok(None) };
            sub.members.push(member);
        }
        for _ in 0..slots {
            let Some(slot) = Slot::from_words(taken(next)?) else { return Ok(None) };
            sub.slots.push(slot);
        }
        if !sub.requested && slots > 0 || !sub.occupied() && sub.state != IDLE {
            return Ok(None);
        }
        assert_eq!((sub.members.len(), sub.slots.len()), (count, slots), "all of them");
        assert!(sub.members.iter().all(|m| UNIT_STATES.contains(&m.state)), "a member's states");
        Ok(Some((place, sub)))
    }
}

/// How `player`'s groups stand ([`World::groups_told`]): the groups and those finished, the
/// sub-groups, their members, the units their requests hold, the fighters inside another unit,
/// those in no group, request or pool, inside or out, the sub-groups with neither units nor a request,
/// the units the personnel's pool has at hand, the longest list of used landings, and how many
/// sub-groups stand in each state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    pub groups: u32,
    pub finished: u32,
    pub subs: u32,
    pub members: u32,
    pub held: u32,
    pub aboard: u32,
    pub loose: u32,
    pub empty: u32,
    pub pooled: u32,
    pub landings: u32,
    pub states: [(u16, u32); 32],
}

impl Default for Told {
    fn default() -> Told {
        const { assert!(STATES.len() < 32, "a count a state") };
        const { assert!(GROUPS_MAX > 0, "a slot") };
        Told {
            groups: 0,
            finished: 0,
            subs: 0,
            members: 0,
            held: 0,
            aboard: 0,
            loose: 0,
            empty: 0,
            pooled: 0,
            landings: 0,
            states: [(0, 0); 32],
        }
    }
}

/// Where a computer player's fighter stands among its groups, for a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// A member of an attack or defence group, or held by its request.
    Group,
    /// A member of an area group alone.
    Area,
    /// Only at hand in the personnel's pool.
    Pool,
    /// Nowhere.
    Nobody,
}

impl World<'_> {
    /// The state of `player`'s sub-group that has `id`, as a member or held, and the member's
    /// own state (`None` for one held); `None` outside every sub-group. For a report.
    pub fn fighter_states(&self, player: u8, id: u32) -> Option<(u16, Option<u16>)> {
        assert!(player != 0, "a computer player's");
        assert!(crate::units::names_unit(id), "a unit");
        let (_, sub) = self.groups.views(player).find(|(_, s)| s.has_member(id) || s.holds(id))?;
        let member = sub.members.iter().find(|m| m.id == id).map(|m| m.state);
        Some((sub.state, member))
    }

    /// Where `player`'s fighter `id` stands among its groups, aboard something or not,
    /// and its unit class; `None` for a unit that does not fight or cannot move.
    pub fn fighter_place(&self, player: u8, id: u32) -> Option<(Place, i32)> {
        assert!(player != 0, "a computer player's");
        let unit = self.unit(id).filter(|u| u.alive && u.owner == player)?;
        let class = self.class_of(unit);
        if !super::respond::combat_class(class, unit.class) || class.maximum_velocity <= 0.0 {
            return None;
        }
        let pool = self.personnel[usize::from(player)].entries();
        let place = if grouped(self, player, id) {
            Place::Group
        } else if guards_area(self, player, id) {
            Place::Area
        } else if pool.iter().any(|(_, pooled)| *pooled == id) {
            Place::Pool
        } else {
            Place::Nobody
        };
        assert!(id != 0, "a unit");
        Some((place, class.unit_class))
    }

    /// What `player`'s landing parties did so far ([`store::Landed`]), for a report.
    pub fn landed(&self, player: u8) -> store::Landed {
        self.groups.landed(player)
    }

    /// What the port's bounds kept `player`'s groups from taking (`groups::store`), for a report.
    pub fn groups_refused(&self, player: u8) -> store::Refused {
        self.groups.refused(player)
    }

    /// All that the port's bounds kept every player's groups from taking, for a log to notice.
    pub fn groups_left_out(&self) -> u32 {
        let players = 0..u8::try_from(PLAYER_COUNT_MAX).expect("few players");
        let left = players.map(|player| self.groups.refused(player).total());
        left.fold(0, u32::saturating_add)
    }

    /// Which of the slots of `player`'s groups are on an attack: one is made when its slot turns.
    pub fn attacks_under_way(&self, player: u8) -> [bool; GROUPS_MAX] {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let groups = self.groups.of(player);
        assert!(groups.len() == GROUPS_MAX, "a slot each");
        core::array::from_fn(|slot| groups[slot].mission == Some(Mission::Attack))
    }

    /// `player`'s groups as they stand, for a report.
    pub fn groups_told(&self, player: u8) -> Told {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let pooled = self.personnel[usize::from(player)].entries().len();
        let pooled = u32::try_from(pooled).expect("a bounded pool");
        let mut told = Told { pooled, ..Told::default() };
        for group in self.groups.of(player) {
            told.groups += u32::from(group.mission.is_some());
            told.finished += u32::from(group.finished);
        }
        for (_, sub) in self.groups.views(player) {
            told.subs += 1;
            told.members += sub.count();
            told.held += sub.held_count();
            told.empty += u32::from(sub.count() == 0 && !sub.requested);
            told.landings = told.landings.max(u32::from(sub.used_count));
            let state = told.states.iter_mut().find(|s| s.1 == 0 || s.0 == sub.state);
            if let Some(state) = state {
                *state = (sub.state, state.1 + 1);
            }
        }
        let pool = self.personnel[usize::from(player)].entries();
        for unit in self.units().iter().filter(|u| u.alive && u.owner == player) {
            if !super::personnel::mobile_fighter(self, player, unit.id) {
                continue;
            }
            let placed = grouped(self, player, unit.id) || guards_area(self, player, unit.id);
            let placed = placed || pool.iter().any(|(_, id)| *id == unit.id);
            let holder = match unit.ferry {
                crate::transport::Ferry::Carried { transport } => transport,
                _ => unit.container,
            };
            let aboard = holder != 0;
            told.aboard += u32::from(aboard);
            told.loose += u32::from(!placed);
        }
        assert!(told.finished <= told.groups, "groups only");
        told
    }
}

/// The slot `player`'s next group takes: after the last kept, since the commander's list is in
/// the order its groups were made and every walk of it reads that order. The think closes the
/// slots up first, so past the last there is no room for one in its order: the game stops
/// ([`GROUPS_MAX`]), a group finished and not yet cleared away being one the original keeps too.
pub(super) fn free_slot(world: &World<'_>, player: u8) -> usize {
    let groups = world.groups.of(player);
    let after = groups.iter().rposition(|g| g.mission.is_some()).map_or(0, |last| last + 1);
    assert!(after < GROUPS_MAX, "room for every group a player keeps");
    assert!(!world.groups.stands(player, after), "a free slot");
    after
}

/// Moves `player`'s group in `slot` behind every group after it, which keep their order, and
/// returns its new slot: the commander's list takes a new attack group at its back once it is
/// whole (0045102e and 004510c8, after `GatherUnits` 00456077), behind an area group its units
/// at hand joined meanwhile, which went on the list first (00450f19).
pub(super) fn to_back(world: &mut World<'_>, player: u8, slot: usize) -> usize {
    assert!(world.groups.group(player, slot).mission.is_some(), "a group");
    let mut at = slot;
    while at + 1 < GROUPS_MAX && world.groups.group(player, at + 1).mission.is_some() {
        world.groups.swap(player, at, at + 1);
        at += 1;
    }
    assert!((slot..GROUPS_MAX).contains(&at), "no further forward");
    at
}

/// `player`'s sub-group of `id` (`FUN_004512f3`, which walks the commander's groups): its
/// group's slot and its place there.
pub(super) fn find_sub(world: &World<'_>, player: u8, id: u32) -> Option<(usize, usize)> {
    let held = || world.groups.views(player).filter(|(_, sub)| sub.id == id && sub.occupied());
    let found = if id == 0 { None } else { held().next().map(|(at, _)| at) };
    assert!(found.is_none() || id != 0, "a real id");
    assert!(found.is_none_or(|(slot, at)| slot < GROUPS_MAX && at < SUBS), "a place");
    found
}

/// Whether the group at `at` in the think's walk is updated: while orders are left, or within
/// the first `quota` groups.
fn has_turn(orders: u32, at: usize, quota: usize) -> bool {
    let turn = orders < ORDERS_MAX || at < quota;
    assert!(turn || at >= quota, "the share has its turn");
    assert!(at < GROUPS_MAX && quota <= GROUPS_MAX, "a group of the queue");
    turn
}

/// The commander's clean-up (`DeleteFinishedGroups` 0045113f): `player`'s finished groups go,
/// the others closing up. A group is finished (`FUN_004518a2`) when its vector was found empty
/// at its update ([`Group::finished`]) or is empty now, as a loaded group's is whose sub-groups
/// the load's repair all dropped.
fn clear_finished(world: &mut World<'_>, player: u8) {
    for slot in 0..GROUPS_MAX {
        let group = world.groups.group(player, slot);
        let bare = group.mission.is_some() && !world.groups.stands(player, slot);
        if group.finished || bare {
            world.groups.clear(player, slot);
        }
    }
    close_up(world, player);
    let groups = world.groups.of(player);
    assert!(groups.iter().all(|g| !g.finished), "none finished");
    assert!(groups.iter().all(|g| g.mission.is_some() || *g == Group::EMPTY), "free ones empty");
}

impl Step<'_> {
    /// The orders of this think (the commander's `+0x2c`, which `OrderUnit` 0045cbea, the route
    /// queries and the targets' path tests count): the step's and those the world counted for
    /// it where no step is at hand ([`Groups::count_order`]).
    fn given(&self, world: &World<'_>) -> u32 {
        assert!(self.player != 0, "the world gives no orders");
        self.orders.saturating_add(world.groups.ordered(self.player))
    }
}

/// The group at the front of `player`'s queue, just updated, goes to its back (004516c6: pushed
/// there and popped), behind any group its own update made, which is on the queue already.
fn turn_queue(world: &mut World<'_>, player: u8) {
    let standing = world.groups.of(player).iter().take_while(|g| g.mission.is_some()).count();
    world.groups.rotate_left(player, standing, usize::from(standing > 0));
    assert!(standing <= GROUPS_MAX, "the player's groups");
    assert!(player != 0, "the world has no groups");
}

/// Moves `player`'s groups down over the slots of those freed, keeping their order.
fn close_up(world: &mut World<'_>, player: u8) {
    let mut kept = 0usize;
    for slot in 0..GROUPS_MAX {
        if world.groups.group(player, slot).mission.is_some() {
            world.groups.swap(player, kept, slot);
            kept += 1;
        }
    }
    let groups = world.groups.of(player);
    assert!(groups[..kept].iter().all(|g| g.mission.is_some()), "packed");
    assert!(groups[kept..].iter().all(|g| g.mission.is_none()), "the free ones after");
}

/// Whether `id` belongs to one of `player`'s attack or defence groups, as a member or in a
/// request. A member of an area group alone is still at hand: the personnel's pool keeps it, and
/// an attack's request takes it from there ([`super::area_groups`]).
pub(crate) fn grouped(world: &World<'_>, player: u8, id: u32) -> bool {
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    let asked = world.groups.views(player).filter(|((slot, _), _)| {
        let group = world.groups.group(player, *slot);
        group.mission.is_some() && group.area == 0
    });
    let mut asked = asked.map(|(_, sub)| sub);
    let found = asked.any(|sub| sub.has_member(id) || sub.holds(id));
    assert!(player != 0 || !found, "the world has no groups");
    found
}

/// Whether one of `player`'s area groups (`+0x68` set) has `id` as a member (`FUN_00451391`:
/// each sub-group's slot 35, 0045bc50, walks its members alone, so a transport that fills an
/// area group's request does not count).
pub(crate) fn guards_area(world: &World<'_>, player: u8, id: u32) -> bool {
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    member_of(world, player, id, true)
}

/// Whether any of `player`'s groups, an area's or not, has `id` as a member (`FUN_0045125d`).
pub(crate) fn in_a_group(world: &World<'_>, player: u8, id: u32) -> bool {
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    member_of(world, player, id, false)
}

/// The group and place of the sub-group that has `id` as a member, as `FUN_0045125d` finds it:
/// the last of `player`'s groups first, and of a group (`FUN_00455834`) the last sub-group of
/// its vector first.
pub(super) fn found_in(world: &World<'_>, player: u8, id: u32) -> Option<(usize, usize)> {
    let found = (0..GROUPS_MAX).rev().find_map(|slot| {
        let (order, count) = world.groups.vector(player, slot);
        let has = |at: &&usize| world.groups.view((player, slot, **at)).has_member(id);
        order[..count].iter().rev().find(has).map(|at| (slot, *at))
    });
    assert!(player != 0 || found.is_none(), "the world has no groups");
    assert!(found.is_none_or(|(slot, _)| world.groups.stands(player, slot)), "one that stands");
    found
}

/// Whether one of `player`'s groups, of the area groups alone with `areas`, has the member `id`.
fn member_of(world: &World<'_>, player: u8, id: u32, areas: bool) -> bool {
    let mut asked = world.groups.views(player).filter(|((slot, _), _)| {
        let group = world.groups.group(player, *slot);
        group.mission.is_some() && (!areas || group.area != 0)
    });
    let found = asked.any(|(_, sub)| sub.has_member(id));
    assert!(player != 0 || !found, "the world has no groups");
    assert!(!found || id != 0, "a unit");
    found
}

/// The sub-group a unit of `player` joins: its class's movement type when it fights (sea and
/// air by the selector's types, land the land fighters and the roster's soldiers); `None` for
/// units that do not fight.
#[cfg(test)]
pub(super) fn movement_of(
    computers: &Computers<'_>,
    world: &World<'_>,
    unit: &crate::units::Unit,
) -> Option<usize> {
    let class = world.class_of(unit);
    let typed = super::selector::type_of(class).filter(|_| class.attack > 0.0);
    let soldier = computers.roster.soldiers.contains(&Some(unit.class));
    let land = super::military::fighter(world, unit, computers.roster.citizen) || soldier;
    let movement = match typed {
        Some(t) if t != LAND => Some(t),
        _ if land => Some(LAND),
        _ => None,
    };
    assert!(movement.is_none_or(|m| m < MOVEMENTS), "one of three");
    assert!(movement.is_none_or(|m| m == LAND) || class.attack > 0.0, "ships and planes fight");
    assert!(unit.class != computers.roster.citizen || movement != Some(LAND) || soldier);
    movement
}

/// Whether `unit`'s own goal is to attack `target`: the head goal (`+0x1f0`, type 2, its target
/// `+0x30`), the auto waypoint of a path it walks first included, as the danger tests (00463b77,
/// 0040deda) and the target score (00463173) read it; a unit no script drives goes by its order
/// **[port]**.
pub(super) fn aims_at(unit: &crate::units::Unit, target: u32) -> bool {
    let goal = unit.goal.target;
    let by_goal = matches!(goal, crate::behavior::Target::Unit { id, .. } if id == target);
    let by_order = unit.action == 0 && unit.order == crate::units::Order::Attack { target };
    assert!(target != unit.id || !by_goal, "nobody attacks itself");
    assert!(!by_order || unit.action == 0, "no script");
    by_goal || by_order
}

/// Squared distance in whole tiles (`IntPointSquaredDistance`).
fn tiles_squared(a: (u16, u16), b: (u16, u16)) -> i64 {
    let (dx, dy) = (i64::from(a.0) - i64::from(b.0), i64::from(a.1) - i64::from(b.1));
    let squared = dx * dx + dy * dy;
    assert!(squared >= 0, "a square");
    assert!(squared <= 2 * i64::from(u16::MAX).pow(2), "two coordinates");
    squared
}

/// A unit's tile as a pair of `u16`.
pub(super) fn tile_of(unit: &crate::units::Unit) -> (u16, u16) {
    let (x, y) = unit.tile();
    let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
    assert!(u32::from(tile.0) <= x && u32::from(tile.1) <= y, "never past the unit");
    assert!(x > u32::from(u16::MAX) || u32::from(tile.0) == x, "exact on a map");
    tile
}

/// Where `unit` stands for its sub-group: its holder's tile when one holds it (`+0x1d8`: a
/// transport, a Fortress, an Airport or a carrier), else its own, as each keeps it (`+0x1c`,
/// `+0x20`, [`World::anchor`]).
pub(super) fn standing_tile(world: &World<'_>, unit: &crate::units::Unit) -> (u16, u16) {
    let holder = match unit.ferry {
        crate::transport::Ferry::Carried { transport } => world.unit(transport),
        _ => None,
    };
    let (x, y) = world.anchor(holder.unwrap_or(unit));
    assert!(holder.is_none_or(|h| h.id != unit.id), "nobody holds itself");
    let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
    assert!(u32::from(tile.0) <= x && u32::from(tile.1) <= y, "exact on a map");
    tile
}

/// The area `unit` itself stands in (`GetAIAreaOfUnit_0042c49a`, `FUN_004262b5`): 0 for one off
/// the map, whose tile (`+0x1c`) is then -10000: inside something, or where a Time Warp has taken
/// it, though the port keeps the place it left.
pub(super) fn own_area(world: &World<'_>, unit: &crate::units::Unit) -> u16 {
    let area = if unit.held { 0 } else { world.area_at(world.anchor(unit)) };
    assert!(area == 0 || !unit.held, "no area off the map");
    assert!(area <= world.continents.count(), "a labelled area");
    area
}

/// The area `unit` stands in, or its holder when one holds it (`+0x1d8`), by [`own_area`]: 0 for
/// one a Time Warp has taken, which nothing holds.
pub(super) fn standing_area(world: &World<'_>, unit: &crate::units::Unit) -> u16 {
    let holder = match unit.ferry {
        crate::transport::Ferry::Carried { transport } => world.unit(transport),
        _ => None,
    };
    assert!(holder.is_none_or(|h| h.id != unit.id), "nobody holds itself");
    let area = own_area(world, holder.unwrap_or(unit));
    assert!(area == 0 || holder.is_some() || !unit.held, "on the map, or its holder is");
    area
}

/// A unit that can take orders: alive with hit points, ours and on the map (`IsUnavailable`
/// 004447a1 false; `OrderUnit` 0045cbea asks for the hit points too, and a priest or prophet won
/// over as it died can stand with none). One made anew this tick ([`made_anew`]) is not: the
/// original's record still names the old, dead unit.
pub(super) fn available(world: &World<'_>, player: u8, id: u32) -> bool {
    let ready =
        world.unit(id).is_some_and(|u| u.alive && u.hit_points > 0 && u.owner == player && !u.held)
            && !made_anew(world, id);
    assert!(player != 0, "the world has no groups");
    assert!(!ready || world.unit(id).is_some(), "a unit");
    ready
}

/// Whether `id` was made anew this tick from a unit an upgrade replaced (`crate::rebuilt`). The
/// port names the new unit in the group's record at once; the original's names the old one, dead
/// and with no hit points, until the queued swaps at the tick's end (`QueueUnitSwap`, from
/// `ReplaceUnitWithClass_0062f192`).
pub(super) fn made_anew(world: &World<'_>, id: u32) -> bool {
    let unit = world.unit(id);
    let anew = unit.is_some_and(still_old);
    assert!(!anew || unit.is_some_and(|u| u.id == id), "found by its new id");
    assert!(!anew || id != 0, "a new id is never the first");
    anew
}

/// Whether a sub-group's walk over its members passes over `id` (0045f180): its unit has no hit
/// points left, as the record of one made anew this tick still says ([`made_anew`]). A unit can
/// be out of hit points before its `Kill` takes it out of its group.
fn without_hit_points(world: &World<'_>, id: u32) -> bool {
    let unit = world.unit(id);
    let spent = unit.is_some_and(|u| u.hit_points == 0) || made_anew(world, id);
    assert!(!spent || unit.is_some(), "a unit of the world");
    assert!(spent || unit.is_none_or(|u| u.hit_points > 0), "one with some is asked");
    spent
}

/// The class and hit points a sub-group's record of member `id` answers with: the unit's own, or
/// for one made anew this tick ([`made_anew`]) the old unit's, its old class and no hit points.
pub(super) fn recorded(world: &World<'_>, id: u32) -> Option<(u16, u32)> {
    let unit = world.unit(id)?;
    assert!(unit.id == id, "found by its id");
    if !still_old(unit) {
        return Some((unit.class, unit.hit_points));
    }
    let class = world.unit_swaps.class_before(id).unwrap_or(unit.class);
    assert!(usize::from(class) < world.rules.classes.len(), "a class of the rules");
    Some((class, 0))
}

/// The waypoints ahead (`+0x8c`) of the unit that a sub-group's record names for `unit`: none
/// for the old one of a unit made anew this tick, whose `Kill` (005ed43f) stopped it
/// (`StopMoving` 005e9770), though the new one walks on along the path it was given.
pub(super) fn recorded_waypoints(unit: &crate::units::Unit) -> u32 {
    let old = still_old(unit);
    let left = if old { 0 } else { unit.waypoints_left() };
    assert!(!old || left == 0, "the dead walk nowhere");
    assert!(left <= unit.waypoints_left(), "no more than the unit's");
    left
}

/// Whether a group's record still names the unit that `unit` replaced ([`made_anew`]): until its
/// swap, also once its player has added it early for a foundation placed in the same tick
/// (`World::place_foundation`; NeoEE, deathmatch 1121, tick 6,476).
pub(super) fn still_old(unit: &crate::units::Unit) -> bool {
    let old = unit.rebuilt || unit.swap_waits;
    assert!(old || !unit.rebuilt, "a rebuilt one waits");
    assert!(unit.owner != u8::MAX, "a player's");
    old
}

/// A member that can take orders (`IsUnavailable` 004447a1 false): its record does not stand by
/// (`+0x82`) and its unit is [`available`].
pub(super) fn ready(world: &World<'_>, player: u8, member: &Member) -> bool {
    let ready = !member.standby && available(world, player, member.id);
    assert!(player != 0, "the world has no groups");
    assert!(!ready || !member.standby, "one standing by takes no order");
    ready
}

/// `player`'s groups against `other` stand by (slot 22 of `EEComputerPlayer`, 0043033e, through
/// `FUN_0046fd01` and `FUN_004510f2` to `FUN_00454b90` with its flag 0): the diplomacy trigger
/// effect asks it (`EESMEffect::Execute`, 005ae5cd) after it has made `player` an ally of or
/// neutral to `other`. In every sub-group of every group whose enemy (`+0x48`) is `other`, slot 9
/// (0045a01e, disassembled) sets the byte `+0x1df` and the byte `+0x82` of each member whose unit
/// has hit points. Nothing read clears them but a land sub-group's way onto its sea transport, so
/// those units wait where they are until they leave their sub-group; units that join later are not
/// marked.
pub(crate) fn stand_by(world: &mut World<'_>, player: u8, other: u8) {
    assert!(player != other, "nobody stands by against itself");
    for slot in 0..GROUPS_MAX {
        let group = *world.groups.group(player, slot);
        let attacks = matches!(group.mission, Some(Mission::Attack | Mission::Defend));
        if !attacks || group.enemy != other {
            continue;
        }
        for place in group.places.iter() {
            let at = (player, slot, place);
            if !world.groups.view(at).occupied() {
                continue;
            }
            let mut sub = world.groups.sub(at);
            sub.standby = true;
            for member in sub.members.iter_mut() {
                let stands = world.unit(member.id).is_some();
                member.standby |= stands && !without_hit_points(world, member.id);
            }
            world.groups.put(at, &sub);
        }
        let mut subs = group.places.iter().map(|place| world.groups.view((player, slot, place)));
        assert!(subs.all(|s| s.standby == s.occupied()), "all of it stands by");
    }
    // 004510f2 ends in the clean-up, with its own time as the time it runs at, so the next one
    // comes 45 s after it would have.
    clear_finished(world, player);
    if let Some(computer) = &mut world.computer_state.players[usize::from(player)] {
        computer.sweep_ms = computer.sweep_ms.saturating_add(SWEEP_MS);
    }
}

/// The route query a sub-group still waits for, 0 for none.
fn awaited(head: &Head) -> u32 {
    let waits = !head.done && head.query != super::land_route::LOADED;
    let waiting = if waits { head.query } else { 0 };
    assert!(waiting == 0 || !head.done, "a finished one is only let go");
    assert!(waiting != super::land_route::LOADED || waiting == 0, "a query of this game");
    waiting
}

/// The attack commander lets `id` go as it dies or is handed over (`RemoveUnit` 00451684, and
/// alone `FUN_00472037`): every group from the last, until one answers ([`remove_unit`]). Only
/// members are looked at; the requests let it go through the personnel
/// ([`super::personnel::release_requests`]). Returns whether a group answered.
pub(crate) fn drop_member(world: &mut World<'_>, player: u8, id: u32) -> bool {
    let held = (0..GROUPS_MAX).rev().any(|slot| remove_unit(world, (player, slot), id));
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    assert!(id != 0, "a unit");
    held
}

/// The area groups let `id` go (`FUN_004717e1` → `RemoveUnitFromActiveGroups` 00451557: the
/// groups with `+0x68` set, from the last, until one answers). Returns whether one did.
pub(crate) fn leave_area(world: &mut World<'_>, player: u8, id: u32) -> bool {
    let held = (0..GROUPS_MAX).rev().any(|slot| {
        world.groups.group(player, slot).area != 0 && remove_unit(world, (player, slot), id)
    });
    assert!(id != 0, "a unit");
    assert!(player != 0, "the world has no groups");
    held
}

/// `EECPAttackGroup::RemoveUnit` (004570e5) on `player`'s group `slot`: each sub-group from the
/// back of its vector runs slot 76, which takes the unit's last record out (`RemoveUnitById`
/// 0045d814). One left with nobody posts its own removal (kind 1), which waits for the group's
/// next update, and ends the walk with yes; with somebody left the walk goes on, so a unit
/// pooled twice (`computer::personnel`) leaves two of them, and the answer is the last one's
/// asked, the first of the vector.
fn remove_unit(world: &mut World<'_>, (player, slot): (u8, usize), id: u32) -> bool {
    if world.groups.group(player, slot).mission.is_none() {
        return false;
    }
    let (order, places) = world.groups.vector(player, slot);
    let mut answer = false;
    for place in order[..places].iter().rev().copied() {
        let at = (player, slot, place);
        answer = world.groups.view(at).has_member(id);
        if !answer {
            continue;
        }
        let mut sub = world.groups.sub(at);
        // An air transports' sub-group keeps the air's slots 81 and 102 (vtable 00826818).
        let air = type_of(place, sub.carrier) == AIR;
        let member = sub.members.iter().rposition(|m| m.id == id).expect("just found");
        let before = sub.point;
        sub.members.remove(member);
        // Slot 98 (0045d814) and then slot 76 itself (0045ef36) run slot 96 while anybody is
        // left: the point, the order and the marks, and the air's draws.
        if sub.count() > 0 {
            super::claim::gather_lost(world, world.now_milliseconds(), (player, air), &mut sub);
        }
        super::member_order::sort_again(world, &mut sub, 2);
        world.groups.put(at, &sub);
        world.groups.note_lost(at, (id, true), before);
        if sub.count() == 0 {
            world.groups.post(at, Posted::Remove);
            break;
        }
        if air {
            super::air_orders::refresh(world, &sub);
            super::air_orders::refresh(world, &sub);
        }
        if sub.carrier != 0 {
            super::transport_group::ship_lost(world, player, (slot, place));
        }
    }
    assert!(id != 0, "a unit");
    assert!(places <= SUBS, "each place once");
    answer
}

/// How long a recomputed position stands for callers that do not force it (`+0x1c0` = now +
/// 0x1388).
pub const POSITION_MS: u32 = 5000;

/// The sub-group's position (`GetPosition`, slot 16, 0045a524; the sea's thunk 0044e7b7 calls it
/// alike), answered through `+0x178` (`notes/computer_players.md` 5.2.19). With no members, or
/// unforced while the expiry `+0x1c0` is after `now`, the cached point is answered when it is
/// not (0, 0), and otherwise the point `+0xe8`, which is cached and becomes the box. Otherwise it
/// recomputes: the members are listed from the back, the available ones first
/// (`IsUnavailable_004447a1`: a unit with no hit points, one an upgrade replaced this tick among
/// them, [`made_anew`]; the per-unit flag `+0x82` is not kept),
/// every member when none is; each stands where its holder stands ([`standing_tile`]). Their tiles'
/// bounding box (`+0x74..+0x80`, `FUN_004164ef`) gives a centre, `(high − low) / 2 + low`
/// (`RectangleCenter_0045f734`), and the position is the listed tile nearest it: the list's back
/// (the first member) to begin with, then the others from the second member on, a strictly nearer
/// one replacing it and one on the centre ending the walk; the expiry becomes `now` + 5 s. With
/// nobody listed, the point `+0xe8`, cached and the box, the expiry left. Returns the tile and
/// whether it came from the members or the cache (the original's answer byte, which slot 51 tests).
pub(super) fn locate(
    world: &World<'_>,
    now: u32,
    sub: &mut SubGroup,
    force: bool,
) -> ((u16, u16), bool) {
    locate_head(world, now, (&mut sub.head, &sub.members), force)
}

/// [`locate`] of a sub-group by its fields and its members, where they stand.
fn locate_head(
    world: &World<'_>,
    now: u32,
    (sub, members): (&mut Head, &[Member]),
    force: bool,
) -> ((u16, u16), bool) {
    if members.is_empty() || (!force && sub.cache_ms > now) {
        if sub.cached != (0, 0) {
            return (sub.cached, true);
        }
        (sub.cached, sub.low, sub.high) = (sub.point, sub.point, sub.point);
        return (sub.point, false);
    }
    if members.len() <= FEW_MEMBERS {
        locate_within::<FEW_MEMBERS>(world, now, (sub, members))
    } else {
        locate_within::<MEMBERS_MAX>(world, now, (sub, members))
    }
}

/// [`locate`]'s walk over at most `ROOM` members.
#[inline(never)]
fn locate_within<const ROOM: usize>(
    world: &World<'_>,
    now: u32,
    (sub, members): (&mut Head, &[Member]),
) -> ((u16, u16), bool) {
    assert!(members.len() <= ROOM, "room for each member");
    let mut tiles = [(0u16, 0u16); ROOM];
    let mut listed = 0usize;
    for pass in 0..2 {
        if listed > 0 {
            break;
        }
        for member in members.iter().rev() {
            let Some(unit) = world.unit(member.id) else { continue };
            // `IsUnavailable` (004447a1) asks for the hit points, not for a body.
            if pass == 0 && (member.standby || unit.hit_points == 0 || still_old(unit)) {
                continue;
            }
            tiles[listed] = standing_tile(world, unit);
            listed += 1;
        }
    }
    if listed == 0 {
        (sub.cached, sub.low, sub.high) = (sub.point, sub.point, sub.point);
        return (sub.point, false);
    }
    let (mut low, mut high) = (tiles[0], tiles[0]);
    for (x, y) in &tiles[1..listed] {
        (low, high) = ((low.0.min(*x), low.1.min(*y)), (high.0.max(*x), high.1.max(*y)));
    }
    let centre = ((high.0 - low.0) / 2 + low.0, (high.1 - low.1) / 2 + low.1);
    let mut best = tiles[listed - 1];
    let mut best_squared = tiles_squared(best, centre);
    if best_squared != 0 {
        for tile in tiles[..listed - 1].iter().rev() {
            let squared = tiles_squared(*tile, centre);
            if squared < best_squared {
                (best, best_squared) = (*tile, squared);
                if *tile == centre {
                    break;
                }
            }
        }
    }
    (sub.cached, sub.cache_ms, sub.low, sub.high) =
        (best, now.saturating_add(POSITION_MS), low, high);
    assert!(listed <= members.len(), "only members");
    assert!((low.0..=high.0).contains(&centre.0) && (low.1..=high.1).contains(&centre.1));
    assert!((low.0..=high.0).contains(&best.0) && (low.1..=high.1).contains(&best.1));
    (best, true)
}

/// [`locate`]'s tile alone: slot 18 (`GetPositionPoint` 0045c904) and every caller that reads
/// only the point.
pub(super) fn position(world: &World<'_>, now: u32, sub: &mut SubGroup, force: bool) -> (u16, u16) {
    let (tile, _) = locate(world, now, sub, force);
    assert!(sub.cached == tile, "the answer is cached");
    assert!(sub.low.0 <= sub.high.0 && sub.low.1 <= sub.high.1, "a box");
    tile
}

/// The first step of slot 96 (`RefreshDerivedState` 0045d7bb) for the air, whose slot 81
/// (00442628) only stores: a march point (`+0xe8`) where `MapGetTileAtPoint` (0040dd00) finds no
/// tile, as a new sub-group's (0, 0), becomes where the units stand. That asks the position
/// unforced, so it starts the cache's five seconds: the port, which began them a think later,
/// saw airplanes reach their post at another think than NeoEE (oracle seed 50004, tick 7741).
pub(super) fn gather_off_map(world: &World<'_>, now: u32, sub: &mut SubGroup) {
    let off = !on_map(world, sub.point);
    if off {
        sub.point = position(world, now, sub, false);
    }
    assert!(off || on_map(world, sub.point), "a point on the map stays");
    assert!(!off || sub.cached == sub.point, "the position, cached");
}

/// The position of the sub-group at `place` in `player`'s group `slot`, unforced, its cache
/// written back (for the callers that walk the groups from outside an update).
pub(super) fn position_at(
    world: &mut World<'_>,
    now: u32,
    (player, slot, place): (u8, usize, usize),
) -> (u16, u16) {
    let sub = world.groups.view((player, slot, place));
    let mut head = *sub.head;
    let (tile, _) = locate_head(world, now, (&mut head, sub.members), false);
    if let Some(kept) = world.groups.head_mut((player, slot, place)) {
        *kept = head;
    }
    assert!(slot < GROUPS_MAX && place < SUBS, "a sub-group");
    assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
    tile
}

/// The computer player whose groups are updating, for what a sub-group's update asks of its
/// other managers at once: the transport's request and the combat manager's answer.
pub(super) struct Manager<'a> {
    pub(super) computers: &'a Computers<'a>,
    pub(super) computer: &'a mut Computer,
}

/// Everything one sub-group's update needs to know about its player.
pub(super) struct Step<'a> {
    /// The player itself; `None` outside the groups' update, where no crossing is decided.
    pub(super) manager: Option<Manager<'a>>,
    pub(super) player: u8,
    pub(super) type_: usize,
    pub(super) now: u32,
    /// Players in the game (`DAT_009183cc`), the world's slot included and a file's slots that
    /// nobody plays left out: the groups' turns (004516c6), the time to the next scan
    /// (0045be53) and to a unit's next target (00463688) go by it.
    pub(super) players: u32,
    /// Orders given this think by the step's own functions, part of the commander's count
    /// `+0x2c` ([`Self::given`] is the whole).
    pub(super) orders: u32,
    pub(super) attacked_once: bool,
    pub(super) hard: bool,
    /// A deathmatch, whose sub-groups never count as far from home.
    pub(super) deathmatch: bool,
    /// The difficulty is above easy (`+0xba4` non-zero), which widens slot 91's draw.
    pub(super) above_easy: bool,
    /// The place in the group of the sub-group updating (its type, or [`SPLIT`]).
    pub(super) at: usize,
    /// The group's player (the task's `+0x11c`, as the port takes it) and the targeting rows.
    pub(super) enemy: u8,
    /// The group's point (the attack's target as the launcher chose it).
    pub(super) target: (u16, u16),
    pub(super) rows: [super::targeting::Row; super::targeting::ROWS],
    /// The machine called `SetState` with the state it already holds, which runs the entry
    /// again: state 0's fall-through when the task's re-test (condition 1002) fails (land
    /// 004491dd at 004492b4, sea 0044ed11 at 0044f090, air 00442dba at 00443018).
    pub(super) again: bool,
    /// The crossing a land sub-group has just read into its route, whose transport slot 146
    /// finds (`transport_group::find_transport`) as soon as its update ends: nothing in between
    /// draws or reads what it decides.
    pub(super) crossing: Option<super::land_route::Crossing>,
    /// The group's slot among the player's.
    pub(super) slot: usize,
    /// The group's area (`+0x68`), and the guard post's chances, attributes 70 to 73's thirds
    /// as the player copies them (`+0xbf8`, `+0xbf0`, `+0xbfc`, `+0xc28`; slots 42 to 45).
    pub(super) area: u16,
    pub(super) guard: [f32; 4],
    /// The air's own of slots 42 and 45.
    pub(super) air_guard: [f32; 2],
    /// The choke point post's trim (`+0xd94`, attribute 86's first).
    pub(super) choke_trim: i32,
}

impl Computers<'_> {
    /// Makes a group in a free slot of `player`'s, its units split by movement type, each
    /// sub-group with units taking the mission's task (`virtual_5`, 00459b93) in state 0 and
    /// updating at the next think. `None` when every slot is taken or nobody fights. For the
    /// tests, which need a group without a selection's draws; the game makes them through
    /// `computer::attack_group`.
    #[cfg(test)]
    pub(super) fn form_group(
        &self,
        world: &mut World<'_>,
        player: u8,
        (mission, enemy, point, _target): (Mission, u8, (u16, u16), Option<u32>),
        units: &[u32],
    ) -> Option<usize> {
        let slot = free_slot(world, player);
        let group = Group { mission: Some(mission), enemy, point, ..Group::default() };
        // On the heap: a list for every place takes megabytes of a test's stack.
        let mut subs: std::vec::Vec<Option<SubGroup>> = (0..FERRIES).map(|_| None).collect();
        for id in units {
            let Some(unit) = world.unit(*id) else { continue };
            // Priests, prophets and heroes the joins put in the list walk with the land units.
            let caster = super::casters::caster(world, unit.class).then_some(LAND);
            let Some(type_) = movement_of(self, world, unit).or(caster) else { continue };
            let class = world.kind(unit.owner, unit.class);
            let own = place_of(super::claim::sub_group_type(class, unit.class));
            let sub = subs[own.unwrap_or(type_)].get_or_insert_default();
            let room = sub.members.len() + sub.slots.len() < MEMBERS_MAX;
            if !room || grouped(world, player, *id) {
                continue;
            }
            if mission == Mission::Attack {
                // Slot 2 (00459980): the units at hand go into the sub-group's personnel
                // request, which the rally (1001) takes them from, or the air's state 0.
                sub.slots.insert(0, Slot::filled(*id));
                sub.requested = true;
            } else {
                sub.members.push(Member { id: *id, ..Member::default() });
                // Taken in, its area group lets it go, as at a rally.
                leave_area(world, player, *id);
            }
        }
        if subs.iter().flatten().all(|s| !s.occupied()) {
            return None;
        }
        // The members in priority order, as slot 83 keeps them.
        for sub in subs.iter_mut().flatten() {
            super::member_order::sort(world, sub);
        }
        // The requests join the personnel's list in the order the sub-groups are made.
        for place in OWN {
            if let Some(sub) = subs[place].as_mut().filter(|s| s.requested) {
                sub.sequence = world.personnel[usize::from(player)].next_request();
            }
        }
        for place in OWN {
            if let Some(sub) = subs[place].as_mut().filter(|s| s.occupied()) {
                sub.id = world.personnel[usize::from(player)].next_sub_group();
                take_task(world, sub, mission, point, type_at(place));
            }
        }
        if mission == Mission::Defend {
            // Stand-in: nothing read moves an air or sea defence still far from its town (their
            // state 0 dispatches only within eight tiles), so its units are sent there as slot
            // 81 would; land travels there through condition 1018 and its legs.
            for (_, sub) in subs.iter().enumerate().filter(|(t, _)| type_at(*t) != LAND) {
                for member in sub.iter().flat_map(|s| &s.members) {
                    if world.owned_unfrozen(player, member.id).is_some() {
                        world.order_move(player, member.id, point);
                    }
                }
            }
        }
        world.groups.begin(player, slot, group);
        for (place, sub) in subs.iter().enumerate() {
            if let Some(sub) = sub {
                assert!(sub.state == IDLE, "fresh");
                world.groups.put((player, slot, place), sub);
            }
        }
        assert!(world.groups.members(player, slot) as usize <= units.len(), "each unit once");
        assert!(slot < GROUPS_MAX, "a slot");
        Some(slot)
    }

    /// The attack commander's update (`EECPAttackCommander::Update` 004516c6, read in the
    /// disassembly; `notes/computer_players.md` 5.4.6). Its groups are a queue: each in turn is
    /// updated at the front (`Update` 0045717d) and put at the back, behind any group its update
    /// made (a landing's cover, `RespondToAttack`), which so goes first or early at the next
    /// think, and the think stops once it has given [`ORDERS_MAX`] orders, though never before
    /// the groups' share of one player (their count over the players') have had their turn.
    /// Stopped early, the queue is left turned, so the groups left out go first at the next
    /// think. Then, every 45 s, or at once for a player that is out or has no unit, the finished
    /// groups are cleared away (0045113f). The orders are counted afresh at each think.
    pub(super) fn update_groups(&self, computer: &mut Computer, world: &mut World<'_>, now: u32) {
        let player = computer.player;
        assert!(player != 0, "the world has no groups");
        let mut step = self.group_step(computer, world, now);
        step.manager = Some(Manager { computers: self, computer });
        close_up(world, player);
        let count = world.groups.of(player).iter().filter(|g| g.mission.is_some()).count();
        let quota = count / usize::try_from(step.players.max(1)).expect("a few players");
        world.groups.start_orders(player);
        let mut turned = 0usize;
        while turned < count && has_turn(step.given(world), turned, quota) {
            self.update_group(world, &mut step, 0);
            turn_queue(world, player);
            turned += 1;
        }
        // Out (`+0x467`, 00451749): defeated, resigned or decided.
        let out = world.player(player).is_none() || world.out(player);
        // The player's list empty (`+0x450`): its dead stay on it until they are deleted.
        let bare = world.owner_list_empty(player);
        if out || bare || computer.sweep_ms < now {
            clear_finished(world, player);
            computer.sweep_ms = now.saturating_add(SWEEP_MS);
        }
        let groups = world.groups.of(player);
        assert!(groups.iter().all(|g| g.mission.is_some() || *g == Group::EMPTY), "freed");
        assert!(turned <= count && turned >= quota, "each player's share at least");
    }

    /// One group's update (`EECPAttackGroup::Update` 0045717d): its due sub-groups from the
    /// back of its vector, a crossing's transport asked for as each one wants it, then the
    /// orders posted, those waiting since before the update first ([`run_posted`]).
    fn update_group(&self, world: &mut World<'_>, step: &mut Step, slot: usize) {
        let player = step.player;
        let group = world.groups.group(player, slot);
        assert!(group.mission.is_some(), "a group of the queue");
        (step.enemy, step.target, step.area) = (group.enemy, group.point, group.area);
        step.slot = slot;
        let (order, count) = world.groups.vector(player, slot);
        for at in order[..count].iter().rev().copied() {
            let carrier = world.groups.view((player, slot, at)).carrier;
            (step.type_, step.at) = (type_of(at, carrier), at);
            step.enemy = task_enemy(world, (player, slot, at));
            self.update_sub(world, step, (slot, at));
            if let Some(crossing) = step.crossing.take() {
                super::transport_group::find_transport(world, step, crossing);
            }
            // Entering 1002 posts the removal (slot 88, 0045cc81): the others of the group
            // update before its units go back.
            if world.groups.view((player, slot, at)).state == DISBAND {
                world.groups.post((player, slot, at), Posted::Remove);
            }
        }
        run_posted(world, step, slot);
        let state = |at: usize| world.groups.view((player, slot, at)).state;
        let mut places = world.groups.group(player, slot).places.iter();
        assert!(places.all(|at| state(at) != DISBAND), "a disbanded sub-group is gone");
        assert!(world.groups.posted(player, slot).next().is_none(), "every order run");
        // Its sub-groups removed (the order of kind 1, `FUN_00455790`), a group with none left is
        // finished.
        let bare = !world.groups.stands(player, slot);
        world.groups.group_mut(player, slot).finished |= bare;
        assert!(step.crossing.is_none(), "every crossing asked for");
    }

    /// Condition 1002 run from outside the update (slot 77, `0045f1a3`, with the game time):
    /// the sub-group of `type_` in group `slot` re-tests its task by kind, which may end it or
    /// draw a new wait. Returns whether the task is still active. `at` is the sub-group's place
    /// in the group (its movement type, or [`SPLIT`]).
    pub(super) fn retest_task(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        (slot, at): (usize, usize),
        now: u32,
    ) -> bool {
        let player = computer.player;
        let mut step = self.group_step(computer, world, now);
        let group = world.groups.group(player, slot);
        (step.enemy, step.target, step.area, step.type_, step.at) =
            (task_enemy(world, (player, slot, at)), group.point, group.area, type_at(at), at);
        let mut sub = world.groups.sub((player, slot, at));
        let holding = active(world, &step, &mut sub);
        world.groups.put((player, slot, at), &sub);
        assert_eq!(holding, sub.active, "the byte stored");
        assert!(slot < GROUPS_MAX && at < SUBS, "a sub-group");
        holding
    }

    /// Slot 63 (`MoveToLocation`) run from outside the update, on `tile`: the sub-group at `at`
    /// in group `slot` marches there ([`move_to`]).
    pub(super) fn send_sub(
        &self,
        computer: &Computer,
        world: &mut World<'_>,
        (slot, at): (usize, usize),
        (tile, now): ((u16, u16), u32),
    ) {
        let player = computer.player;
        let mut step = self.group_step(computer, world, now);
        (step.type_, step.at) = (type_at(at), at);
        let mut sub = world.groups.sub((player, slot, at));
        move_to(world, &mut step, &mut sub, tile);
        world.groups.put((player, slot, at), &sub);
        assert!(sub.occupied(), "somebody sent");
        // [`move_to`] says which leg a tile off the map gives.
        assert!(step.type_ == AIR || sub.taken == on_map(world, sub.leg), "the leg's point");
    }

    /// The step a sub-group's update, or a re-test from outside it, reads its player from.
    fn group_step<'s>(&self, computer: &Computer, world: &World<'_>, now: u32) -> Step<'s> {
        let player = computer.player;
        let step = Step {
            manager: None,
            player,
            type_: LAND,
            now,
            players: u32::from(world.players_in_use()),
            orders: 0,
            attacked_once: computer.attacked_once,
            hard: self.difficulty == Difficulty::Hard,
            deathmatch: self.deathmatch,
            above_easy: self.difficulty != Difficulty::Easy,
            at: LAND,
            enemy: 0,
            target: (0, 0),
            rows: self.targeting,
            again: false,
            crossing: None,
            slot: 0,
            area: 0,
            guard: core::array::from_fn(|at| self.attributes[GUARD_ATTRIBUTES + at].third),
            air_guard: AIR_GUARD_ATTRIBUTES.map(|at| self.attributes[at].third),
            choke_trim: self.attributes[CHOKE_TRIM_ATTRIBUTE].first,
        };
        assert!(player != 0, "the world has no groups");
        assert!(step.crossing.is_none() && !step.again, "a fresh step");
        step
    }

    /// One sub-group's `UpdateState`, when its time has come: the scan or the prune of its
    /// enemies, its units' own updates, then its state machine. Nobody is taken out here: a unit
    /// leaves in the call that kills it or hands it over ([`drop_member`]), a load's strandings
    /// too. A body that is still a member, from a second place in the personnel, takes no orders
    /// (`notes/computer_players.md` 1.6). One that its own order kills is taken out of the copy
    /// worked on too ([`store::Groups::follow`]).
    fn update_sub(&self, world: &mut World<'_>, step: &mut Step, (slot, at): (usize, usize)) {
        let (player, now) = (step.player, step.now);
        // Most wait for their time: they need no copy.
        let waiting = world.groups.view((player, slot, at));
        assert!(waiting.occupied(), "a sub-group of the vector");
        if now < waiting.next_ms {
            return;
        }
        let mut sub = world.groups.sub((player, slot, at));
        // One left with nobody is updated like any other while its removal waits (004571dc asks
        // only the time `+0x1a8`).
        // Land in 2002 scans at every update (004491dd: `state != 0x7d2`).
        let due = now >= sub.scan_ms || (step.type_ == LAND && sub.state == BREACH);
        if sub.count() > 0 && due && ![RETREAT, ABOARD].contains(&sub.state) {
            scan(world, step, &mut sub);
        } else if sub.carrier == 0 {
            // A transport sub-group only scans (0044fb92).
            drop_enemies(world, step, &mut sub);
        }
        update_members(world, step, &mut sub);
        world.groups.follow((player, slot, at), &mut sub);
        step.again = false;
        let before = sub.state;
        let next = match step.type_ {
            _ if sub.carrier != 0 => super::transport_group::next(world, step, &mut sub),
            LAND => land(world, step, &mut sub),
            AIR => air(world, step, &mut sub),
            _ => sea(world, step, &mut sub),
        };
        assert!(!step.again || next == sub.state, "only the same state is entered again");
        if next != sub.state || step.again {
            enter(world, step, &mut sub, next);
            world.groups.follow((player, slot, at), &mut sub);
        }
        sub.next_ms = now.saturating_add(interval(step.type_, before, &sub));
        world.groups.put((player, slot, at), &sub);
        assert!(sub.occupied(), "still there: an order alone removes it");
        // A sub-group with units may hold no task outside 0 and 1001: a split made at the
        // rally starts in state 0 without its entry, so enemy fighters take it to 3000 with
        // kind 0 (seen in a game, 2026-12-14). Only an active task always has a kind.
        assert!(!sub.active || sub.kind != 0, "an active task has a kind");
    }
}

/// How long after an update that began in state `before` the sub-group's next one comes
/// (`+0x1a8`). Land's half second is set in the branch of state 2000 itself (00449855), so it
/// follows the state the update began in, whatever 2000 went to, and the update that enters 2000
/// from 1004 still waits the full interval.
fn interval(type_: usize, before: u16, sub: &SubGroup) -> u32 {
    let wait = if sub.carrier != 0 {
        super::transport_group::interval(sub.state)
    } else if type_ == LAND && before == ROUTE {
        ROUTE_MS
    } else {
        INTERVAL_MS[type_]
    };
    assert!(type_ < MOVEMENTS, "a movement type");
    assert!(wait > 0 || type_ == SEA, "only the sea updates at every think");
    wait
}

/// `FUN_004511ce` (`CleanUpAttackGroups_0046fcf9`): every attack group of `player`'s deleted,
/// from the last, each shutting its sub-groups down from the last (`EECPAttackGroup`'s
/// destructor 00453c8d, slot 12 of each, [`shut_down`]).
pub(super) fn clean_up(world: &mut World<'_>, player: u8) {
    assert!(player != 0, "the world has no groups");
    for slot in (0..GROUPS_MAX).rev() {
        if world.groups.group(player, slot).mission.is_none() {
            continue;
        }
        // The query goes first (0045a1b0), then the units.
        let gone = Gone::of(world, player, slot);
        world.groups.clear(player, slot);
        for part in gone.parts[..gone.count].iter().rev() {
            if part.waiting != 0 {
                world.cancel_group_route(part.waiting);
            }
            let members = usize::from(part.members);
            let held = &gone.ids[usize::from(part.first)..members];
            shut_down(world, player, (held, &gone.ids[members..usize::from(part.end)]));
        }
    }
    let left = world.groups.of(player);
    assert!(left.iter().all(|g| g.mission.is_none()), "none left");
}

/// A deleted group's units, sub-group by sub-group: copied out before the group goes, since its
/// units go back one at a time to a world that no longer has it. Together they are no more than
/// the player's pools hold, so they lie packed in one list rather than in a whole one each.
struct Gone {
    ids: [u32; store::SLOT_POOL + store::MEMBER_POOL],
    parts: [Part; store::KEPT_MAX],
    count: usize,
}

/// One sub-group's part of [`Gone`]: where its held units begin, where its members do and where
/// they end, and the route query it waits on.
#[derive(Clone, Copy, Default)]
struct Part {
    first: u16,
    members: u16,
    end: u16,
    waiting: u32,
}

const _: () = assert!(store::SLOT_POOL + store::MEMBER_POOL <= u16::MAX as usize, "a half word");

impl Gone {
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn of(world: &World<'_>, player: u8, slot: usize) -> Gone {
        let ids = [0; store::SLOT_POOL + store::MEMBER_POOL];
        let mut gone = Gone { ids, parts: [Part::default(); store::KEPT_MAX], count: 0 };
        let mut end = 0usize;
        for place in world.groups.group(player, slot).places.iter() {
            let sub = world.groups.view((player, slot, place));
            if !sub.occupied() {
                continue;
            }
            let first = end;
            for id in sub.held() {
                gone.ids[end] = id;
                end += 1;
            }
            let members = end;
            for member in sub.members {
                gone.ids[end] = member.id;
                end += 1;
            }
            let [first, members, end] =
                [first, members, end].map(|at| u16::try_from(at).expect("within the pools"));
            let waiting = awaited(sub.head);
            gone.parts[gone.count] = Part { first, members, end, waiting };
            gone.count += 1;
        }
        assert!(end <= gone.ids.len(), "within the pools");
        assert!(gone.parts[..gone.count].iter().all(|p| p.first <= p.members), "packed");
        gone
    }
}

/// What a disbanding sub-group hands back to the personnel (`FUN_0045b4fb`): the units its
/// request held, from its last slot, then its members.
#[derive(Default)]
struct Released {
    held: List<u32, SLOTS_MAX>,
    members: List<u32, MEMBERS_MAX>,
}

impl Released {
    fn of(sub: View<'_>) -> Self {
        let mut released = Self::default();
        for id in sub.held() {
            released.held.push(id);
        }
        for member in sub.members {
            released.members.push(member.id);
        }
        assert_eq!(released.held.len(), sub.held().count(), "every held unit");
        assert_eq!(released.members.len(), sub.members.len(), "every member");
        released
    }

    /// The request's deletion (`FUN_00481857`: from the last, each unit alive with hit points
    /// back through `AddNewUnitToPool` 00483c59), then the members from the first
    /// (`FUN_00483a4d`): the disband lists them from the back (0045b55e) and walks its list from
    /// the back again (0045b63d), as the request's deletion does its slots, which
    /// [`Released::held`] lists.
    ///
    /// A disbanding area group's members go to a group of their area again (`FUN_00450e07`), a
    /// transport's kind alone to the personnel as the others' do.
    fn hand_back(&self, world: &mut World<'_>, (player, area): (u8, u16)) {
        for id in self.held.iter().rev().copied() {
            if held_stands(world, id) {
                world.add_to_personnel(player, id);
            }
        }
        for id in self.members.iter().copied() {
            if area != 0 && !super::area_groups::carries(world, id) {
                let _ = super::area_groups::join(world, player, id);
            } else {
                let _ = world.return_to_personnel(player, id);
            }
        }
        assert!(player != 0, "the world has no personnel");
    }
}

/// Whether unit `id`, held by a request that is deleted, goes back to the personnel: with hit
/// points (00481857, `+0x3c`). The slot of one made anew this tick still names the old unit,
/// which has none, so it goes nowhere, and the swaps find no entry to put the new one in: it is
/// in no pool from then on (`EECPPersonnel::ReplaceUnits_00483114`).
fn held_stands(world: &World<'_>, id: u32) -> bool {
    let stands = world.unit(id).is_some_and(|u| u.alive) && !without_hit_points(world, id);
    assert!(id != 0, "a unit of a slot");
    assert!(!stands || world.unit(id).is_some_and(|u| u.hit_points > 0), "one that lives");
    stands
}

/// A deleted sub-group's hand-back (`ShutDown`, slot 12, 0045a1b0, after land's and the
/// transports' own let their partner go): first slot 66 (`ReleaseAllUnits` 0045eba5), each
/// member from the back letting its target go (slot 8, 0045a012, `ClearTarget` 00406d8f on its
/// record) and its unit going back to the personnel (`FUN_00483a4d`), an area group's too; then
/// the request's deletion (`FUN_00482908` → `FUN_00481857`), each held unit alive with hit points
/// from the last. The disband's order ([`Released::hand_back`]) is the other way round.
fn shut_down(world: &mut World<'_>, player: u8, (held, members): (&[u32], &[u32])) {
    for id in members.iter().rev().copied() {
        let _ = world.return_to_personnel(player, id);
    }
    for id in held.iter().rev().copied() {
        if held_stands(world, id) {
            world.add_to_personnel(player, id);
        }
    }
    assert!(player != 0, "the world has no personnel");
    assert!(held.len() <= SLOTS_MAX && members.len() <= MEMBERS_MAX, "one sub-group's");
}

/// The task a sub-group starts with. A launched attack's task is inactive, so
/// `AttackGroupCreatePersonnelRequests` (00454c70) never hands it over (slot 60, 0045eb9b, is
/// the active byte; slot 5 runs only when it is set): land and sea keep the default, kind 0,
/// inactive, and are given an enemy region on entering state 0 after their rally (`region`).
/// The air sub-group's starts inactive too, and takes its post (`ChooseSubGroupPost_004543bc`,
/// [`air_post`]) when state 0 is entered. Its point stays (0, 0), not the attack's, until its
/// first members' position fills it ([`gather_off_map`]). A defence's
/// task (`004753a9`) is kind 1, mode 2, active, at the town. All start in state 0. An active
/// task is taken through slot 5 (`TakeTask` 00459b93), which draws the aggressiveness
/// (`take_aggressiveness`).
pub(super) fn take_task(
    world: &mut World<'_>,
    sub: &mut SubGroup,
    mission: Mission,
    point: (u16, u16),
    type_: usize,
) {
    assert!(sub.occupied(), "a sub-group with units, or a request of them");
    let (kind, mode, active, march, location) = match mission {
        Mission::Attack => (0, 0, false, (0, 0), (0, 0)),
        Mission::Defend => (KIND_DEFEND, MODE_DEFEND, true, (0, 0), point),
        Mission::Personnel => (KIND_DEFEND, 0, true, point, point),
    };
    (sub.kind, sub.mode, sub.active) = (kind, mode, active);
    (sub.point, sub.location, sub.target) = (march, location, None);
    (sub.point_object, sub.object) = (LocationObject::None, LocationObject::None);
    (sub.state, sub.next_ms, sub.scan_ms, sub.wait_ms) = (IDLE, 0, 0, 0);
    if active {
        take_aggressiveness(world, type_, sub);
    }
    assert!(sub.kind != KIND_DEFEND || sub.mode == MODE_DEFEND, "a defence's mode");
    assert!(sub.active || sub.kind == 0, "an inactive task is the default");
    assert!(sub.listed().is_empty(), "nothing listed yet");
}

/// An area group's task, which `FUN_00453e10` hands a new sub-group through slot 5: kind 1 at the
/// location already set, mode 0, active, its post none.
pub(super) fn take_guard(world: &mut World<'_>, sub: &mut SubGroup, type_: usize) {
    assert!(sub.count() > 0, "a sub-group with its unit");
    (sub.kind, sub.mode, sub.active, sub.post) = (KIND_DEFEND, 0, true, POST_NONE);
    take_aggressiveness(world, type_, sub);
    assert!(sub.state == IDLE && sub.active, "idle at its task");
}

/// Slot 5 once the task is copied in (`TakeTask` 00459b93, read in the disassembly, and land's
/// override 00446c51). Land outside 2006 first lets an attached transport go (slot 121). The
/// task's player (`+0x11c`) is fixed up when it names the world's slot (index 0): it becomes
/// the group's task's player (`FUN_00461319` on the group `+0x18c`, its task's `+0x48`); the
/// port keeps a single player per group, the group's enemy, which every sub-group task reads, so
/// the fix-up holds by construction. An inactive task becomes kind 8, active, at the point
/// (`+0xe4` copied into `+0x100`); the callers make it so. The aggressiveness is the task's own
/// (`+0x120`) when not zero, else drawn (slot 82): every task the port hands over is built with
/// the constructor's zero (`EECPAGTask` 00441fb3; the town defence 004753a9 and the region
/// `FUN_00454485` never set it), so the draw is always made. Last, with members and outside 2006,
/// `SetState(0)`, whose entry, the task being active now, does nothing more.
fn take_aggressiveness(world: &mut World<'_>, type_: usize, sub: &mut SubGroup) {
    if type_ == LAND && sub.state != ABOARD {
        release_transport(sub);
    }
    let before = world.random_state();
    sub.aggressiveness = Aggressiveness::randomize(world);
    if sub.count() > 0 && sub.state != ABOARD {
        sub.state = IDLE;
    }
    assert_ne!(world.random_state(), before, "drawn from the generator");
    assert!(sub.aggressiveness.value() <= 1.0, "within the clamp");
    assert!(type_ != LAND || sub.state == ABOARD || sub.partner == 0, "let go");
}

/// A task taken in state 0 replaces the last one whole: the original fills a fresh `EECPAGTask`
/// (00441fb3: mode 0, no target, a location naming nothing) and slot 5 (00459b93) copies every
/// field of it (004421fd), so neither the mode nor the target of the task before is left. A
/// caller whose task names an object or a target sets it after.
fn assign(sub: &mut SubGroup, (kind, mode): (u8, u8), location: (u16, u16), enemy: Option<u8>) {
    (sub.kind, sub.mode, sub.active, sub.location) = (kind, mode, true, location);
    sub.enemy = enemy;
    (sub.object, sub.target) = (LocationObject::None, None);
    assert!(kind != 0, "an active task has a kind");
    assert!(mode <= 3, "a mode a task takes");
}

/// The group's player (`+0x48`), whom its posts are chosen against (0045590b, 0045468b).
pub(super) fn group_player(world: &World<'_>, step: &Step) -> u8 {
    let enemy = world.groups.group(step.player, step.slot).enemy;
    assert!(usize::from(enemy) < PLAYER_COUNT_MAX, "a player slot");
    assert!(step.player != 0, "the world has no groups");
    enemy
}

/// The player of a post's task: the group's (`+0x48`, which 00454485, 004543bc and 0045462a
/// write in the task they hand over, whichever player the last task was against). `None` says
/// that ([`Head::enemy`]), but an area's group is given another player with each new sub-group,
/// so there the player it has now is kept with the task. So it is with a sub-group just made,
/// whose constructor (00459478, at 00459681) names the group's player in its blank task.
pub(super) fn posted_player(world: &World<'_>, step: &Step) -> Option<u8> {
    let group = world.groups.group(step.player, step.slot);
    assert!(usize::from(group.enemy) < PLAYER_COUNT_MAX, "a player slot");
    assert!(step.player != 0, "the world has no groups");
    (group.area != 0).then_some(group.enemy)
}

/// The task a land or sea sub-group takes on entering state 0 with units and no active task
/// (`ChooseSubGroupPostByKind_004564fb`; land `FUN_00454485`, read in the decompilation
/// 2026-11-27). Land, while its post (`+0x1d8`) is none or a region, asks
/// `BestInfluenceRegionToAttack` (00455ecf), which answers nothing at once for a group of an
/// area (`+0x68`, a personnel group's): the target player's regions (`FUN_0045590b`,
/// `FUN_0047d258`: one building per influence cell, sorted by the target's influence round
/// it, `computer::attack_regions`), each scoring the same constant
/// (`FUN_0042dd02`), so the last that the sub-group can reach (slot 50, `CanReachLocation`
/// 004482be: the units' own area, or any area when a unit fits a ship) becomes the task, kind 2,
/// active, its post a region; it is re-tested at once (slot 77) and, holding, kept. Otherwise the
/// post becomes none and the guard post is chosen ([`guard_post`], with its draws); failing that,
/// a group of an area guards a random point of its area (slot 8 of its record, kind 1); failing
/// that, kind 8 at the sub-group's point. The sea takes its own post ([`sea_post`]).
///
/// Each hand-over is slot 5, which draws the aggressiveness (`take_aggressiveness`): land calls
/// it with the region before the re-test and again with the final task at the end, so twice when
/// a region is found and once when none is; the sea post calls it once, at its end.
fn region(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) {
    assert!(sub.count() > 0 && !sub.active, "units and no task");
    assert!(step.type_ != AIR, "the air takes its post elsewhere");
    if step.type_ == SEA {
        sea_post(world, step, sub);
        return;
    }
    // The position is asked first (slot 18, 004544b4), which may refresh its cache.
    let _ = position(world, step.now, sub, false);
    let mut held = false;
    if sub.post == POST_NONE || sub.post == POST_REGION {
        let found = if step.area == 0 { reachable_region(world, step, sub) } else { None };
        sub.routed = false;
        if let Some(location) = found {
            sub.post = POST_REGION;
            assign(sub, (KIND_REGION, 0), location, posted_player(world, step));
            take_aggressiveness(world, step.type_, sub);
            held = region_holds(world, step.now, sub);
        }
        if !held {
            sub.post = POST_NONE;
        }
    }
    if !held {
        sub.active = false;
        if !guard_post(world, step, sub) && step.area != 0 {
            let point = super::towns::area_random_point(world, step.area);
            if let Some(tile) = grid_tile(point, world.map().side()) {
                assign(sub, (KIND_DEFEND, 0), tile, posted_player(world, step));
                sub.object = LocationObject::Area { id: step.area };
            }
        }
    }
    if !sub.active {
        let (point, object) = post_point(world, step.now, sub);
        assign(sub, (KIND_ATTACK, 0), point, posted_player(world, step));
        sub.object = object;
    }
    take_aggressiveness(world, step.type_, sub);
    assert!(sub.active, "a task taken");
    assert!(
        [KIND_REGION, KIND_ATTACK, KIND_TARGET].contains(&sub.kind) || holds(sub.kind),
        "a region, a post, a listed target or the point"
    );
}

/// The place land holds with no other post (00454485, its end): its own point, with the object
/// that names (004545b3), or where `MapGetTileAtPoint` (0040dd00) finds no tile there, where the
/// units stand (slot 18), unforced and bare (0047c4bd). The sea's and the air's do not ask.
fn post_point(world: &World<'_>, now: u32, sub: &mut SubGroup) -> ((u16, u16), LocationObject) {
    let off = !on_map(world, sub.point);
    let place = if off {
        (position(world, now, sub, false), LocationObject::None)
    } else {
        (sub.point, sub.point_object)
    };
    assert!(sub.count() > 0, "units to post");
    assert!(off || place.0 == sub.point, "its own");
    place
}

/// The sea's post (`ChooseSeaGuardPost_0045462a`, [`super::sea_post::choose`]): a ship of the
/// target player's to go after (kind 7), a task from the combat manager's list, or a water
/// area's point to hold (kind 1), mode 0; else kind 8 at the sub-group's point. The post kind
/// is left as it was; slot 5 draws the aggressiveness once.
fn sea_post(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) {
    use super::sea_post::Post;
    assert!(step.type_ == SEA, "the sea's post");
    // The position is asked first (slot 18, unforced), which may refresh its cache.
    let _ = position(world, step.now, sub, false);
    let area = most_common_area(world, &sub.members);
    match super::sea_post::choose(world, (step.player, group_player(world, step)), area) {
        Some(Post::Ship { tile, ship }) => {
            assign(sub, (KIND_TARGET, 0), tile, posted_player(world, step));
            sub.target = Some(ship);
        }
        Some(Post::Listed(chosen)) => {
            // The sea leaves the listed task's own player (0046f289, 004702da) as it was copied
            // in; the world's slot becomes the group's (`TakeTask` 00459b93).
            let own = chosen.task.enemy;
            let enemy = if own == 0 { posted_player(world, step) } else { Some(own) };
            take_listed(sub, chosen, enemy);
        }
        Some(Post::Area { tile, id }) => {
            assign(sub, (KIND_DEFEND, 0), tile, posted_player(world, step));
            sub.object = LocationObject::Area { id };
        }
        None => {
            // The point's location whole (00454afb).
            let (point, object) = (sub.point, sub.point_object);
            assign(sub, (KIND_ATTACK, 0), point, posted_player(world, step));
            sub.object = object;
        }
    }
    take_aggressiveness(world, SEA, sub);
    assert!(sub.active, "a task taken");
}

/// The air's post (`ChooseSubGroupPost_004543bc`, read in the decompilation): the strike
/// region (`FUN_00455d09`, [`super::air_strike::region`]) as kind 2, active; else the guard
/// post ([`guard_post`], with its draws); else kind 8 at the sub-group's point (`+0xe4`). The
/// post kind (`+0x1d8`) is not set here. The task is taken through slot 5, which draws the
/// aggressiveness once.
fn air_post(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) {
    assert!(sub.count() > 0 && !sub.active, "units and no task");
    assert!(step.type_ == AIR, "the air's post");
    sub.routed = false;
    let _ = position(world, step.now, sub, false);
    // The regions are the group's player's, the influence asked the last task's (00443904).
    let sides = (step.player, group_player(world, step), step.enemy);
    if let Some(tile) = super::air_strike::region(world, sides, sub) {
        assign(sub, (KIND_REGION, 0), tile, posted_player(world, step));
    } else {
        let _ = guard_post(world, step, sub);
    }
    if !sub.active {
        // The point's location whole (00454447).
        let (point, object) = (sub.point, sub.point_object);
        assign(sub, (KIND_ATTACK, 0), point, posted_player(world, step));
        sub.object = object;
    }
    take_aggressiveness(world, AIR, sub);
}

/// The air's and the sea's slot 113 (00443d3b, disassembled; the vtables 00826610, 00826f10,
/// 008270f8 and 00827318 all hold it): the task player's influence at the location's cell is not
/// zero (`InfluenceValueAtPoint_004446ef`). Their kind 2 re-test, and condition 3011's negation.
fn player_present(world: &World<'_>, step: &Step, sub: &SubGroup) -> bool {
    let location = (u32::from(sub.location.0), u32::from(sub.location.1));
    let cell = super::influence::cell_of(location);
    let present = super::influence::player_at(world, step.enemy, cell) != 0;
    assert!(step.type_ == AIR || step.type_ == SEA, "land keeps the base's");
    assert!(sub.location.0 < u16::MAX && sub.location.1 < u16::MAX, "a tile");
    present
}

/// `EECPDefenseCommander::ChooseGuardPost_004769f7` for a land sub-group (read in the
/// decompilation and disassembly 2026-11-27): a chain of draws, each tried while no post is
/// taken, every task it makes kind 1 and active. Returns whether it took one.
///
/// 1. A fraction against attribute 71's third (slot 44): under it, the town search below ignores
///    the area. The sub-group's most common area (slot 46) is the area the rest search.
/// 2. With tasks on the combat manager's list (`+0x14`, `computer::tasks`, which only Modify AI
///    Military Target fills), a fraction against `0.05 n + 0.5`, never below 0.9, for a task in
///    the area (`ChooseRandomTaskInRegion_00470160`, with no area when step 1 passed: nothing,
///    and no draw), a rectangle area's counted by its land or water as the type asks
///    ([`grounds`]); taken, it is the post, its kind and mode the task's, at its target's tile or
///    a random point of its rectangle area, which the post then names,
///    and the post kind (`+0x1d8`) is left as it was. A task of kind 7 goes after its target
///    (state 6006, which only the sea's state 0 and a held route's dispatch enter).
/// 3. The sub-group's movement tags ([`movement_tags`]: 4, every member walks forests, a
///    fraction against 0.8; 3, every member walks cliffs, against 0.45), each draw made when its
///    tag is there: passed, a forest of the area, or an area touching it, near the sub-group's
///    position (slot 18, unforced, asked before the first step) is the post
///    ([`super::guard_lists`], with its draws), mode 1.
/// 4. A fraction against 0.35 for a hill of the area near the position, the same way; and one
///    against attribute 70's third (slot 42) for a choke point when the map has any
///    ([`super::guard_lists::choke_post`], with its draws), mode 1.
/// 5. A fraction against attribute 73's third (slot 45) for the most threatened town
///    (`FindMostThreatenedTown`, the area as a filter unless step 1 passed; [`threatened_town`],
///    simplified): a random point of that town, mode 1. The town's post kind 3 is written and
///    then overwritten with 1 at the end (00477556), as every post but a listed task's is.
/// 6. With still none, one more fraction, unused (and slot 43, which reads attribute 72's third
///    and does nothing).
/// 7. Then the area's record (`DAT_00917c08`): a random point of its tiles (slot 8,
///    `EEAIArea::GetRandomPoint` 004115b4), its post an area.
fn guard_post(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    use super::guard_lists::List;
    let [chokepoints, anywhere, _, towns] = match (step.type_, step.at) {
        (AIR, _) => [step.air_guard[0], FLYING_ANYWHERE, 0.0, step.air_guard[1]],
        (_, at) if is_helicopter(at) => [step.guard[0], FLYING_ANYWHERE, 0.0, step.guard[3]],
        _ => step.guard,
    };
    let ignore_area = world.random_fraction() < anywhere;
    let area = most_common_area(world, &sub.members);
    let position = position(world, step.now, sub, false);
    let position = (i32::from(position.0), i32::from(position.1));
    let listed = world.tasks.of(step.player).len();
    if listed > 0 {
        let chance = super::tasks::chance(u32::try_from(listed).expect("bounded"));
        if world.random_quotient() < chance {
            let filter = (if ignore_area { 0 } else { area }, grounds(step.type_, step.at));
            if let Some(chosen) = super::tasks::choose_in_area(world, step.player, filter) {
                // The group's player is stored over the listed task's (00476c49, before the
                // answer is looked at); the sea's own chooser has no such store.
                take_listed(sub, chosen, posted_player(world, step));
                return true;
            }
        }
    }
    // The movement tags (`+0x20`): each kind's draw is made when the tag is there.
    let (forest, cliff) = movement_tags(world, sub);
    let (mut post, mut from) = (None, List::Forests);
    if forest && world.random_quotient() < FOREST_POST_CHANCE {
        post = super::guard_lists::post(world, from, area, position);
    }
    if post.is_none() && cliff && world.random_quotient() < CLIFF_POST_CHANCE {
        from = List::Touching;
        post = super::guard_lists::post(world, from, area, position);
    }
    if post.is_none() && world.random_quotient() < AREA_POST_CHANCE {
        from = List::Hills;
        post = super::guard_lists::post(world, from, area, position);
    }
    if let Some((point, id)) = post {
        let tile = grid_tile(point, world.map().side()).expect("a tile of the object");
        assign(sub, (KIND_DEFEND, 1), tile, posted_player(world, step));
        // The location names what it stands on (kinds 3, 10 and 7).
        sub.object = LocationObject::listed(from, id);
        sub.post = POST_AREA;
        return true;
    }
    // The choke point and town draws are stored before they are compared (`fstp dword`).
    let choke = world.random_fraction() < chokepoints;
    if choke && world.choke_points().count() > 0 {
        let flags = (step.area != 0, ignore_area, step.choke_trim);
        if let Some((point, id)) = super::guard_lists::choke_post(world, area, position, flags) {
            let tile = grid_tile(point, world.map().side()).expect("a tile of the choke point");
            assign(sub, (KIND_DEFEND, 1), tile, posted_player(world, step));
            sub.object = LocationObject::Choke { id };
            sub.post = POST_AREA;
            return true;
        }
    }
    if world.random_fraction() < towns {
        let filter = if ignore_area { 0 } else { area };
        if let Some((tile, town)) = threatened_town(world, step, filter) {
            assign(sub, (KIND_DEFEND, 1), tile, posted_player(world, step));
            // The location names the town (kind 5, its `+0x60`).
            sub.object = LocationObject::town(step.player, town.id);
            sub.post = POST_AREA;
            super::aid::file(world, step.player, &town, sub.id);
            return true;
        }
    }
    let _unused = world.random_fraction();
    if area == 0 || world.continents().area(area).is_none() {
        return false;
    }
    let point = super::towns::area_random_point(world, area);
    let Some(tile) = grid_tile(point, world.map().side()) else { return false };
    assign(sub, (KIND_DEFEND, 0), tile, posted_player(world, step));
    // The area is named too (kind 1, 0047754a), so a later 6008 draws another point of it.
    sub.object = LocationObject::Area { id: area };
    sub.post = POST_AREA;
    assert!(sub.active, "a post taken");
    assert!(sub.kind == KIND_DEFEND, "a guard post is kind 1");
    true
}

/// The sub-group's movement tags (slot 103, `TagMovementTypes` 0045e148, read in the
/// decompilation): of its members, from the last, how many have their class's allowance table
/// (slot 10, [`crate::routes::allowance`]) passing forest (kind 4) and cliffs (kind 3); tag 4 is
/// pushed when every member passes forest, then tag 3 when every member passes cliffs, so an
/// empty sub-group has both. As `(forest, cliff)`. The original caches them when its derived
/// state is refreshed (slot 96); the port reads them from the members when the guard post asks
/// **[port: no cache]**. A member the world no longer holds passes neither.
fn movement_tags(world: &World<'_>, sub: &SubGroup) -> (bool, bool) {
    let (mut forest, mut cliff) = (0u32, 0u32);
    for member in sub.members.iter().rev() {
        let Some(unit) = world.unit(member.id) else { continue };
        let gate_family = world.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        let kinds = crate::routes::allowance(world.kind(unit.owner, unit.class), gate_family);
        forest += u32::from(kinds[usize::from(crate::subsectors::kind::FOREST)]);
        cliff += u32::from(kinds[usize::from(crate::subsectors::kind::CLIFF)]);
    }
    let count = sub.count();
    assert!(forest <= count && cliff <= count, "members only");
    (forest == count, cliff == count)
}

/// A task handed to a sub-group from outside its group (slot 5, `TakeTask` 00459b93): a
/// wonder's (`computer::wonder_response`), the launcher's at a wonder (`computer::military`) or
/// an attack's answer (`computer::respond`). The task is copied in whole, active: kinds 1, 10
/// and 11 hold their location as a defence; kind 2, a scenario's attack on a place, marches on
/// it; kinds 7 and 12 go after their target (state 6006, see [`dispatch`]). The point
/// (`+0xe4`) is the sub-group's own, left as it was, and so are the legs left of its last route
/// (`+0x60`): slot 5 and the posts' choosers clear neither them nor the next point (`+0xd0`), only
/// the next route query does (0044bc57). The aggressiveness is drawn as for every task.
pub(super) fn take_given_task(
    world: &mut World<'_>,
    sub: &mut SubGroup,
    type_: usize,
    (kind, mode): (u8, u8),
    (tile, target, enemy): ((u16, u16), Option<u32>, u8),
) {
    assert!(holds(kind) || pursues(kind) || kind == KIND_REGION, "the kinds handed over");
    (sub.kind, sub.mode, sub.location) = (kind, mode, tile);
    // The task's player comes with it; the world's slot becomes the group's (00459bc9).
    sub.enemy = (enemy != 0).then_some(enemy);
    sub.object = LocationObject::None;
    (sub.active, sub.target) = (true, target);
    sub.routed = false;
    take_aggressiveness(world, type_, sub);
    assert!(sub.active, "a task taken");
    assert!(sub.target == target, "at the target");
}

/// The grounds a listed task may count by for a sub-group's type (`+0x1d4`, 00476bd8..00476bf4):
/// land's (0) are the land's tiles, the sea's (1), its transports' (3) and the submarines' (6)
/// the water's, and the rest, which fly, take both.
fn grounds(type_: usize, at: usize) -> super::tasks::Grounds {
    use super::tasks::Grounds;
    let grounds = match type_ {
        _ if is_helicopter(at) => Grounds::BOTH,
        LAND => Grounds::LAND,
        SEA => Grounds::WATER,
        _ => Grounds::BOTH,
    };
    assert!(grounds.land || grounds.water, "somewhere");
    assert!(type_ < MOVEMENTS, "one of three");
    grounds
}

/// A task from the combat manager's list as the guard post's, copied in: kind 1 holds the tile;
/// kind 7 goes after its target (state 6006). `enemy` is the player the task names then, which
/// the caller's chooser decides.
fn take_listed(sub: &mut SubGroup, chosen: super::tasks::Chosen, enemy: Option<u8>) {
    let super::tasks::Chosen { task, tile } = chosen;
    let kind = if task.kind == super::tasks::KIND_TARGET { KIND_TARGET } else { KIND_DEFEND };
    assign(sub, (kind, task.mode), tile, enemy);
    sub.target = task.target;
    // The location goes with the task: a rectangle area's names it, a target's names nothing
    // (0047c4bd over 0047045d).
    if let (None, Some(super::tasks::Place::Rectangle(id))) = (task.target, task.place) {
        sub.object = LocationObject::Rectangle { id };
    }
    assert!(sub.active, "a post taken");
    assert!(holds(sub.kind) || sub.target.is_some(), "kind 7 aims at a unit");
}

/// The area most of the sub-group's units stand in (slot 46, `GetMostCommonArea` 0045c5f0): a
/// count per area id, each unit where it stands ([`standing_area`]), units in
/// area 0 left out, the first of the most counted in id order.
pub(super) fn most_common_area(world: &World<'_>, members: &[Member]) -> u16 {
    if members.len() <= FEW_MEMBERS {
        most_common_within::<FEW_MEMBERS>(world, members)
    } else {
        most_common_within::<MEMBERS_MAX>(world, members)
    }
}

/// [`most_common_area`] of at most `ROOM` members.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
#[inline(never)]
fn most_common_within<const ROOM: usize>(world: &World<'_>, members: &[Member]) -> u16 {
    assert!(members.len() <= ROOM, "room for each member");
    let mut counts = [(0u16, 0u32); ROOM];
    let mut listed = 0usize;
    for member in members {
        let Some(unit) = world.unit(member.id) else { continue };
        let area = standing_area(world, unit);
        if area == 0 {
            continue;
        }
        match counts[..listed].iter_mut().find(|(a, _)| *a == area) {
            Some(entry) => entry.1 += 1,
            None => {
                counts[listed] = (area, 1);
                listed += 1;
            }
        }
    }
    counts[..listed].sort_unstable_by_key(|(a, _)| *a);
    let mut best = (0u16, 0u32);
    for (area, count) in &counts[..listed] {
        if *count > best.1 {
            best = (*area, *count);
        }
    }
    assert!(listed <= members.len(), "a count per member at most");
    assert!(best.0 != 0 || listed == 0, "an area when any unit stands in one");
    best.0
}

/// `FindMostThreatenedTown` (004761b8, [`super::threatened`]) as the guard post asks it: of the
/// player's own towns in `area` (any with 0), measured within the difficulty's radius (15, 30
/// or 55 tiles), and a random point of the town chosen (`EETown::GetRandomPoint` 004a6da1).
/// With the town, by which its package is found; `None` when no town is threatened.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn threatened_town(
    world: &mut World<'_>,
    step: &Step,
    area: u16,
) -> Option<((u16, u16), super::towns::Town)> {
    let radius: f32 = if step.hard {
        55.0
    } else if step.above_easy {
        30.0
    } else {
        15.0
    };
    let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
    let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
    let (count, chosen) = super::threatened::most_threatened_town(
        world,
        (step.player, step.player),
        (area, radius * radius),
        &mut towns,
        &mut points,
    );
    let at = chosen?.index;
    let point = super::towns::random_point(world, &towns[at], &points);
    assert!(at < count, "one of the towns");
    assert!(radius > 0.0, "a radius");
    let tile = grid_tile(point, world.map().side())?;
    Some((tile, towns[at]))
}

/// The last of the target player's regions (`super::attack_regions::list`, `FUN_0047d258`, in
/// its order) that the sub-group can reach (slot 50, [`super::land_reach::reaches`]). The
/// helicopters reach any of them (their slot 50 answers yes, 006751fd).
fn reachable_region(world: &World<'_>, step: &Step, sub: &SubGroup) -> Option<(u16, u16)> {
    let flies = is_helicopter(step.at);
    #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
    let mut regions =
        [super::attack_regions::Region::default(); super::attack_regions::ENTRIES_MAX];
    let theirs = group_player(world, step);
    let count = super::attack_regions::list(world, step.player, theirs, &mut regions);
    let mut tiles = regions[..count].iter().rev().map(|r| r.tile);
    let found =
        tiles.find(|tile| flies || super::land_reach::reaches(world, step.player, sub, *tile));
    assert!(found.is_none() || count > 0, "a region of those listed");
    assert!(sub.count() > 0, "units to reach it");
    found
}

/// The class passes of the sub-group's first unit, standing for its area kind.
fn lead_passes(world: &World<'_>, sub: &SubGroup) -> Option<[bool; crate::map::TILE_CLASS_COUNT]> {
    let lead = sub.members.iter().find_map(|m| world.unit(m.id));
    let passes = lead.map(|u| world.class_of(u).passes);
    assert!(passes.is_none() || sub.count() > 0, "a lead among the units");
    passes
}

/// Condition 1018 (slot 72, 0045e617, disassembled): an active task, unless the sub-sectors of
/// its point and of the units' position are both null (unequal sub-sectors hold it; equal ones
/// hold it when both exist, `FUN_0047c5c6`).
fn far_task(world: &World<'_>, now: u32, sub: &mut SubGroup) -> bool {
    if !sub.active {
        return false;
    }
    let there = super::sectors::sub_sector(world, sub.location);
    let here = super::sectors::sub_sector(world, position(world, now, sub, false));
    let far = there != here || there != 0;
    assert!(sub.active, "an active task");
    assert!(far || there == 0, "only two nulls fail");
    far
}

/// Slot 113 (0045f234), kind 2's re-test, condition 3011's negation: the task holds while enemy
/// fighters are listed or the units still stand more than eight tiles away in another
/// sub-sector. Disassembled (2026-11-28): the presence test first (the task player's influence
/// at the location's cell, `InfluenceGridValueAt_00414bcb`, or, when its intelligence file's
/// `+0x6c` is clear, summed over the cells two round it, `EEInfluenceTable::SumValue`
/// 004a0389); present or not, the same test follows, but an absent enemy also ends the task when
/// its point is off the map (`IsPointOnMap_0044e547`). No influence lies off the map
/// (`InfluenceGridValueAt_00414bcb` finds no cell there, and the sum is not asked), so such a
/// point always ends it, and elsewhere the presence decides nothing. Last, members (`+0x54`) numbering `+0xa8` would
/// end it, but `+0xa8` is the sub-group's unit tallies' (`+0x84`) field `+0x24`, which their
/// reset (`FUN_004504c1`, from the constructor 00459525 and from every refresh, `FUN_004504fd`
/// at 0045abb7) sets to 0 and nothing else writes (the tally `FUN_00450554` adds to `+0x10` to
/// `+0x3c` but not `+0x24`; no other write to `+0xa8` or through `+0x84` in the code): with
/// members it never matches, so it ends nothing **[sure as searched]**.
fn region_holds(world: &World<'_>, now: u32, sub: &mut SubGroup) -> bool {
    if !on_map(world, sub.location) {
        return false;
    }
    if sub.enemy_count > 0 {
        return true;
    }
    let here = position(world, now, sub, false);
    if tiles_squared(here, sub.location) <= REACH_SQUARED {
        return false;
    }
    let apart =
        super::sectors::sub_sector(world, here) != super::sectors::sub_sector(world, sub.location);
    assert!(tiles_squared(here, sub.location) > REACH_SQUARED, "far");
    apart
}

/// State 2000's entry (slot 80, 00446ca1): from the units' position to the task's point, the
/// route query (slot 94, 0044bc57, `land_route::query`) with the route weights (slot 21) and
/// the members' mask (slot 20); state 2000 waits for it (condition 1004) and reads its route
/// into legs (slots 95 and 97). An attached transport is let go first (slot 121). The original
/// would ride (2006) or wait (9001) instead were the position off the map (x -10000), but slot 16
/// (0045a524) takes a unit inside another at its holder's tile and one off the map at its floored
/// floats, so it never answers that and neither is entered from here.
fn plan_route(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    release_transport(sub);
    if lead_passes(world, sub).is_none() {
        return;
    }
    // Slot 21 takes entry 3 from slot 22 and entry 2 from slot 15, in that order; the
    // helicopters' slot 21 (00444f6c) zeroes every weight and draws nothing.
    let measures = (!is_helicopter(step.at)).then(|| {
        let aggressiveness = measure(world, sub, Measure::Aggressiveness);
        (aggressiveness, measure(world, sub, Measure::Willingness))
    });
    // Slot 53 (0045c904), unforced: a position up to five seconds old starts the route.
    let (start, target) = (position(world, step.now, sub, false), sub.location);
    (sub.routed, sub.taken, sub.leg) = (false, false, target);
    let ends = (step.player, Some(step.enemy));
    super::land_route::query(world, sub, ends, (start, target), measures);
    // 0044bc57 and 004466bb count the query with the commander's orders (`+0x2c`).
    step.orders += 1;
    assert!(!sub.routed && sub.legs == 0, "the legs cleared for the query");
    assert_eq!(step.type_, LAND, "land plans routes");
}

/// State 2000's condition 1004 and slot 95 (0045d663): the query's route read into legs, slot
/// 97 cutting them at a water crossing, whose transport slot 146 (0044c1ec) then looks for
/// ([`super::transport_group`]).
fn read_route(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let crossing = super::land_route::read(world, sub, (step.player, is_helicopter(step.at)));
    sub.routed = true;
    if let Some(crossing) = crossing {
        sub.crossing = true;
        step.crossing = Some(crossing);
    }
    assert!(sub.routed, "read");
    assert!(step.crossing.is_none() || sub.crossing, "a crossing to make");
}

/// The unit sets the measures count (`dbunitset` 96 WallCrushers, 97 GateCrushers, 98
/// GateOpeners), looked up by position in the game's unit sets (`DAT_00917574`).
const WALL_CRUSHERS: i32 = 96;
const GATE_CRUSHERS: i32 = 97;
const GATE_OPENERS: i32 = 98;
const _: () = assert!(WALL_CRUSHERS + 1 == GATE_CRUSHERS && GATE_CRUSHERS + 1 == GATE_OPENERS);

/// Which of the two share measures the route weights take.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Measure {
    /// Slot 22 (`ComputeAggressiveness_0045b064`): aircraft and wall crushers are special;
    /// with none, one fraction keeps the share under 0.5 (`DAT_008275f0`).
    Aggressiveness,
    /// Slot 15 (`ComputeWillingness_0045a2da`, disassembled): aircraft, gate crushers and wall
    /// crushers are special, and a gate opener makes every unit special; with none, one fraction
    /// keeps the share under 0.65 (`DAT_00827600`).
    Willingness,
}

/// One of the two measures: the share of the members that are not special. With no members it
/// is 1.0. An active task in mode 3 or of kind 10 (and, for willingness, a share of zero)
/// takes the share as it is; otherwise no special member draws a fraction, at or over the
/// measure's bound replaced by `U(0.15, 1.0)` (`DAT_008275f8`/`DAT_008275fc`, the same for
/// both), and special members lower the share by 0.15 each (`DAT_008275f4`, `DAT_00827604`),
/// to no less than 0.01 (`DAT_0082780c`).
fn measure(world: &mut World<'_>, sub: &SubGroup, measure: Measure) -> f32 {
    let count = sub.members.len();
    if count == 0 {
        return 1.0;
    }
    let catalog = &world.rules.catalog;
    let mut special = 0u32;
    for member in sub.members[..count].iter().rev() {
        let Some(unit) = world.unit(member.id) else { continue };
        if crate::animation::AIR_CLASSES.contains(&world.class_of(unit).unit_class) {
            special += 1;
            continue;
        }
        // GateCrushers counts only when its record lists something (`FUN_0042e394` in
        // `ComputeWillingness_0045a2da`): a listless set holds every object, and the user's
        // 97 lists none (it only includes 96).
        let gates = measure == Measure::Willingness
            && !catalog.lists_nothing(GATE_CRUSHERS)
            && catalog.in_set(GATE_CRUSHERS, unit.class);
        if gates || catalog.in_set(WALL_CRUSHERS, unit.class) {
            special += 1;
        }
        if measure == Measure::Willingness && catalog.in_set(GATE_OPENERS, unit.class) {
            special = sub.count();
            break;
        }
    }
    // The share stays on the x87 stack (`fild` of the count, `fsub` of the special count kept
    // as an f32, `fidiv` of the count), less `0.15 × special` there too, and is stored to f32
    // once by the caller (`ComputeRouteWeights`, 004473b3 and 004473bb); only the draw's path
    // reads the f32 copy (`fst`, 0045a48b and 0045b140).
    #[allow(clippy::cast_precision_loss, reason = "at most sixteen members")]
    let special_f32 = special as f32;
    let members = X87::load_double(f64::from(sub.count()));
    let share = (members - special_f32) / members;
    let (bound, held) = match measure {
        Measure::Aggressiveness => (0.5, false),
        Measure::Willingness => (0.65, share == 0.0f32),
    };
    let fixed = sub.active && (sub.mode == 3 || sub.kind == KIND_TEN || held);
    let value = if fixed {
        share.store()
    } else if special == 0 {
        let copy = share.store();
        if world.random_quotient() < bound { copy } else { world.random_range(0.15, 1.0) }
    } else {
        let lowered = share - X87::load(0.15) * special_f32;
        if lowered >= 0.01f32 { lowered.store() } else { 0.01 }
    };
    assert!(special <= sub.count(), "members only");
    assert!((0.0..=1.0).contains(&value), "a fraction");
    value
}

/// Task kind 10, which the measures leave undrawn (unread; the port never gives it).
const KIND_TEN: u8 = 10;

/// State 2003's entry (land `SetState`): the breach point `+0x234` and the next leg's point are
/// cleared (`FUN_0044e535`) and, with legs left, the next leg taken from the route
/// (`FUN_0044cd5e`, `FUN_0044caaf`).
fn take_leg(sub: &mut SubGroup) {
    let before = sub.legs;
    // The breach point goes first (`+0x234 = 0`).
    (sub.breach, sub.leg) = ((0, 0), (0, 0));
    sub.taken = sub.legs > 0;
    if sub.taken {
        let legs = usize::from(sub.legs);
        sub.leg = sub.route[0];
        sub.route.copy_within(1..legs, 0);
        sub.route[legs - 1] = (0, 0);
        sub.legs -= 1;
    }
    assert!(sub.legs < before || before == 0, "a leg taken");
    assert_eq!(sub.taken, before > 0, "taken when one was left");
}

/// Slot 105 (`CanDispatchKind2`: the base's 0045e25a, which sea keeps, and land's 0044c4e9,
/// read in the decompilation), past the kind, the active byte, the route query and the legs:
/// the units' position (slot 18) within eight tiles of the task's location (squared below
/// 0x41), or the sub-group waiting for a transport (2004), for land only with no landing point
/// (`+0x22c`, `+0x230`); then the task player's influence at the location's cell
/// (`InfluenceValueAtPoint_004446ef`, the player `+0x11c`'s entry, `GetTaskPlayer` 004447b7)
/// is not zero, and the location's tile area (`GetTileAreaId_00412f4c`) is the units' most
/// common one (slot 46). So a region its enemy has left, or one across water from the units,
/// is not arrived at.
fn at_location(world: &World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    let near = tiles_squared(position(world, step.now, sub, false), sub.location) <= REACH_SQUARED;
    let waiting = sub.state == FERRY && (step.type_ != LAND || sub.far == (0, 0));
    if !near && !waiting {
        return false;
    }
    let location = (u32::from(sub.location.0), u32::from(sub.location.1));
    let cell = super::influence::cell_of(location);
    if super::influence::player_at(world, step.enemy, cell) == 0 {
        return false;
    }
    let area = world.area_at(location);
    assert!(sub.location.0 < u16::MAX, "a tile");
    area == most_common_area(world, &sub.members)
}

/// The player the task of the sub-group at `place` names (`+0x11c`): its own, else its group's.
fn task_enemy(world: &World<'_>, place: (u8, usize, usize)) -> u8 {
    let own = world.groups.view(place).enemy;
    let enemy = own.unwrap_or(world.groups.group(place.0, place.1).enemy);
    assert!(usize::from(enemy) < PLAYER_COUNT_MAX, "a player slot");
    assert!(own.is_none_or(|own| own == enemy), "its own first");
    enemy
}

/// The scan (`virtual_36`, `ScanForEnemies` 0045be53, read in the decompilation): both lists
/// emptied (slot 14), then the position (slot 16 unforced, 0045be88), whose box the search
/// grows: the last recompute's, up to 5 s old. When it answers the point (0), nothing is
/// searched; otherwise `FindEnemiesNear` (slot 86, [`super::enemies_near`]) fills the lists.
/// The next scan is `players` × 0.5 s on while fighting (3000), now while breaking through
/// (2002), else `players` × 1.5 s, and
/// later still by the lists' total (`+0x30` and `+0x40`): 30 to 39 add 5 s; 40 or more add 8 s,
/// or 19 s when 80 or more with at least five in the first list.
fn scan(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) {
    (sub.enemies, sub.enemy_count) = ([0; ENEMIES_MAX], 0);
    (sub.structures, sub.structure_count) = ([0; ENEMIES_MAX], 0);
    let (_, answered) = locate(world, step.now, sub, false);
    let mut total = 0usize;
    if answered {
        let query = super::enemies_near::Query {
            player: step.player,
            enemy: step.enemy,
            type_: step.type_,
            search: match step.at {
                at if is_helicopter(at) => super::enemies_near::Search::Helicopter,
                at if is_submarine(at) => super::enemies_near::Search::Submarine {
                    buildings: super::member_order::hits_buildings(world, sub),
                },
                _ => super::enemies_near::Search::Movement,
            },
            hard: step.hard,
            mode: sub.mode,
            target: sub.target,
            walls: step.type_ == SEA && super::member_order::hits_walls(world, sub),
            above_easy: step.above_easy,
            point: if step.type_ == LAND { sub.breach } else { (0, 0) },
            breaching: step.type_ == LAND && sub.state == BREACH,
            boarding: None,
        };
        let boarding = boarding_near(world, step, sub);
        let query = super::enemies_near::Query {
            boarding: boarding
                .as_ref()
                .map(|(near, _, _)| super::enemies_near::Boarding { near: *near }),
            ..query
        };
        let lists =
            super::enemies_near::Lists { first: &mut sub.enemies, second: &mut sub.structures };
        let radius = SCAN_RADIUS + i32::from(sub.head.farther);
        let (first, second, measured) =
            super::enemies_near::find(world, query, (sub.head.low, sub.head.high, radius), lists);
        // The distance asked (slot 28) asked both positions (slot 16, unforced).
        if let Some((_, own, transport)) = boarding.as_ref().filter(|_| measured) {
            (sub.cached, sub.cache_ms, sub.low, sub.high) =
                (own.cached, own.cache_ms, own.low, own.high);
            let at = usize::from(sub.partner) - 1;
            let kept = world.groups.head_mut((step.player, step.slot, at));
            *kept.expect("the transport just asked") = *transport;
        }
        // At most one entry a unit in each list: with fewer in both than a search can hand back,
        // it was not full. One that was may have stopped short, and the game stops.
        rts_engine::room::place("enemies near", first + second, ENEMIES_MAX);
        sub.enemy_count = u16::try_from(first).expect("bounded");
        sub.structure_count = u16::try_from(second).expect("bounded");
        total = first + second;
    }
    sub.crowds = if minds_crowds(world, sub) {
        super::analyzers::crowds(world, sub.listed())
    } else {
        [0; ENEMIES_MAX]
    };
    sub.makeup = super::analyzers::makeup(world, sub.listed());
    sub.afflicted = sub.listed().iter().any(|id| world.afflictions(*id) != 0);
    let mut next = match sub.state {
        FIGHT => step.now.saturating_add(step.players * 500),
        // 2002 scans at every update, its time now itself (0045bf31).
        BREACH => step.now,
        _ => step.now.saturating_add(step.players * 1500),
    };
    if total > 29 {
        next = next.saturating_add(if total < 40 {
            5000
        } else if total < 80 || sub.enemy_count < 5 {
            8000
        } else {
            19_000
        });
    }
    sub.scan_ms = next;
    if sub.enemy_count > 0 {
        keep_attackable(world, sub);
    }
    assert!(usize::from(sub.enemy_count) <= ENEMIES_MAX, "a bounded list");
    assert!(sub.listed().iter().all(|id| world.unit(*id).is_some()), "listed units exist");
    assert!(sub.scan_ms > step.now || sub.state == BREACH || step.now == u32::MAX, "ahead");
}

/// The land's boarding test before its scan (00445c85): a land sub-group
/// boarding (`+0x240` 1) with a transport ([`super::transport_group::partner`]) whose request
/// is filled (condition 1000, slot 4, [`request_filled`]) measures, for any enemy that reaches
/// the test, the squared distance between the two positions (slot 28, 0045b7bc: each through
/// slot 16 unforced, zero for the same tile) against 100.0. Whether they are near, and both
/// sub-groups' fields as those positions leave their caches, which the scan keeps only if an enemy
/// asked.
fn boarding_near(world: &World<'_>, step: &Step, sub: &SubGroup) -> Option<(bool, Head, Head)> {
    if step.type_ != LAND || sub.carrier != 0 || sub.boarding != 1 {
        return None;
    }
    let transport = super::transport_group::partner_view(world, step, sub)?;
    if !request_filled(&transport) {
        return None;
    }
    let (mut own, mut ferry) = (sub.head, *transport.head);
    let (theirs, _) = locate_head(world, step.now, (&mut ferry, transport.members), false);
    let (ours, _) = locate_head(world, step.now, (&mut own, &sub.members), false);
    // `FUN_0041210d` of the two tiles, as a float; 0.0 for the same tile.
    #[allow(clippy::cast_precision_loss, reason = "a squared distance in tiles")]
    let squared = if theirs == ours { 0.0 } else { tiles_squared(theirs, ours) as f32 };
    let near = squared < 100.0;
    assert!(transport.carrier != 0, "a transport");
    assert!(own.id == sub.id, "the same sub-group");
    Some((near, own, ferry))
}

/// Condition 1000 (slot 4, 00459aad, which the transports keep): units, or no request, or the
/// request's share exactly 1.0 ([`View::share_is_whole`]).
pub(super) fn request_filled(sub: &View<'_>) -> bool {
    let filled = sub.count() > 0 || !sub.requested || sub.share_is_whole();
    assert!(filled || sub.requested, "only a request waits");
    filled
}

/// Whether the scan counts the enemies' crowding (`+0x1e0`, `UpdateSpecialUnitFlag` 0045ac36,
/// set when the sub-group's derived state is refreshed): some member casts powers (a tech of
/// kind 5 among its class's) or has a splash over one tile.
fn minds_crowds(world: &World<'_>, sub: &SubGroup) -> bool {
    let mut members = sub.members.iter().filter_map(|m| world.unit(m.id));
    let minds = members.any(|unit| {
        let class = world.kind(unit.owner, unit.class);
        assert!(class.present, "a unit's class");
        class.casts_powers || class.area_effect > 1.0
    });
    assert!(!minds || sub.count() > 0, "a member minds");
    minds
}

/// Slot 93 (0045d45c), the scan's last step: from the first list's last enemy, one that no
/// member, asked from the last, can attack (its slot 11, `CanAttackTarget` 00463b0d) is dropped.
fn keep_attackable(world: &mut World<'_>, sub: &mut SubGroup) {
    let count = usize::from(sub.enemy_count);
    assert!(count > 0 && count <= ENEMIES_MAX, "a list to walk");
    let mut kept = [false; ENEMIES_MAX];
    for at in (0..count).rev() {
        let mut members = sub.members.iter().rev();
        kept[at] = members.any(|m| super::breach::can_attack(world, m, sub.enemies[at]));
    }
    let mut left = 0usize;
    for (at, kept) in kept[..count].iter().enumerate() {
        if *kept {
            // An entry carries its crowd count with it.
            (sub.enemies[left], sub.crowds[left]) = (sub.enemies[at], sub.crowds[at]);
            left += 1;
        }
    }
    sub.enemies[left..].fill(0);
    sub.crowds[left..].fill(0);
    sub.enemy_count = u16::try_from(left).expect("bounded");
    assert!(left <= count, "a list only shrinks");
    assert!(sub.enemies[left..].iter().all(|e| *e == 0), "nothing past the count");
}

/// Whether `unit` is an enemy of `player` a group can meet (0045ef78): with hit points, on the map
/// (its tile not -10000), and of an owner the war table names, the world's among them: an animal
/// on the attack is listed by the scan and stays listed.
fn hostile(world: &World<'_>, player: u8, unit: &crate::units::Unit) -> bool {
    let standing = unit.alive && unit.hit_points > 0 && !unit.held;
    let enemy = standing && unit.owner != player && world.at_war(player, unit.owner);
    assert!(!enemy || unit.owner != player, "nobody is its own enemy");
    assert!(player != 0, "the world has no groups");
    enemy
}

/// Whether a listed `unit` stays in sight (`DropStaleEnemies` 0045ef78): the test the scan listed
/// it by (`IsUnitVisibleToPlayer_00631b64` with 1), so any tile of a building's footprint will do,
/// and one seen at its edge is not dropped between scans. On hard (`+0xba4` 2) only a cloaked and
/// hidden unit (`+0x339` and `+0x33a`) is put to it.
fn seen(world: &World<'_>, step: &Step, unit: &crate::units::Unit) -> bool {
    let tested = !step.hard || (unit.cloaked && unit.hidden);
    let sees = !tested || crate::triggers::conditions::visible_to(world, unit, step.player, true);
    assert!(step.player != 0, "a player looks");
    assert!(tested || sees, "hard sees everything else");
    sees
}

/// Between scans (`virtual_112`, `DropStaleEnemies` 0045ef78): from both lists, the enemies
/// that died, left the map, stopped being hostile or fell out of sight are dropped, the others
/// kept in order.
fn drop_enemies(world: &World<'_>, step: &Step, sub: &mut SubGroup) {
    let keep = |id: u32| {
        world.unit(id).is_some_and(|u| hostile(world, step.player, u) && seen(world, step, u))
    };
    let (before, structures_before) = (sub.enemy_count, sub.structure_count);
    let (listed, crowds) = (sub.enemies, sub.crowds);
    sub.head.enemy_count = retain(&mut sub.enemies, before, keep);
    sub.head.structure_count = retain(&mut sub.structures, structures_before, keep);
    // The kept entries keep their counts, the dropped ones' included in them.
    let mut from = 0usize;
    sub.crowds = [0; ENEMIES_MAX];
    for at in 0..usize::from(sub.enemy_count) {
        while listed[from] != sub.enemies[at] {
            from += 1;
        }
        sub.crowds[at] = crowds[from];
    }
    assert!(sub.enemy_count <= before, "dropping only removes");
    assert!(sub.structure_count <= structures_before, "dropping only removes");
    assert!(sub.listed().iter().all(|id| world.unit(*id).is_some()), "listed units exist");
}

/// The first `count` of `list` that `keep` takes, in order, the rest zeroed; their count.
fn retain(list: &mut [u32; ENEMIES_MAX], count: u16, keep: impl Fn(u32) -> bool) -> u16 {
    let mut kept = 0usize;
    for at in 0..usize::from(count) {
        let id = list[at];
        if keep(id) {
            list[kept] = id;
            kept += 1;
        }
    }
    list[kept..].fill(0);
    assert!(kept <= usize::from(count), "only removes");
    assert!(usize::from(count) <= ENEMIES_MAX, "a bounded list");
    u16::try_from(kept).expect("bounded")
}

/// How many enemies are listed (slot 25; condition 1008 and the units' condition 3 ask for more
/// than none), whatever they are, a building as much as a soldier: the first list's (0045b1c9,
/// disassembled), and for the sea's types both lists' (0044e80b, disassembled).
pub(super) fn listed_count(type_: usize, sub: &SubGroup) -> usize {
    let second = if type_ == SEA { usize::from(sub.structure_count) } else { 0 };
    let count = usize::from(sub.enemy_count) + second;
    assert!(type_ < MOVEMENTS, "a movement type");
    assert!(count <= 2 * ENEMIES_MAX, "bounded lists");
    count
}

/// Each unit's own update when its second has come (`virtual_111`, 0045f154; the unit's
/// `UpdateState`, 004637de), from the back. A unit off the map is put in 700 and waits there to
/// come back; otherwise, with no enemy fighters listed (condition 3) it returns to 0, and with
/// them it moves from 0 to 800, from 800 to 300 or 105 as 800's entry decided, stays in 300
/// while its target stands (re-entering when its retarget time passes) and looks again (800)
/// when it falls, and in 105 pulls back again while in danger, returning to 0 once its path is
/// short. A caster in 300 or 905 goes by its own update (`prophets::update`). The calamities'
/// escapes (301 and 901) are `computer::afflicted`'s; condition 904 is the casters' alone.
///
/// The walk passes over a member whose unit has no hit points, its time left as it was
/// ([`without_hit_points`]). One that an upgrade replaced earlier in the tick is such a unit: the
/// new one goes on with its orders, and the member is updated at the sub-group's next update.
fn update_members(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let threatened = listed_count(step.type_, sub) > 0;
    for at in (0..sub.members.len()).rev() {
        let mut member = sub.members[at];
        if member.standby || member.due_ms > step.now || without_hit_points(world, member.id) {
            continue;
        }
        // An airplane's record has its own states 0 and 700.
        let airplane = world.unit(member.id).and_then(|u| super::air_members::airplane(world, u));
        if let Some(airplane) = airplane
            && super::air_members::update(world, step, sub, &mut member, airplane)
        {
            member.due_ms = step.now.saturating_add(MEMBER_MS);
            sub.members[at] = member;
            continue;
        }
        let away = world.unit(member.id).is_none_or(|u| u.held);
        if away && member.state != UNIT_AWAY {
            member.state = UNIT_AWAY;
        }
        let role = world.unit(member.id).and_then(|u| super::prophets::role(world, u));
        if let Some(role) = role.filter(|_| [UNIT_ATTACK, UNIT_RETREAT].contains(&member.state)) {
            super::prophets::update(world, step, sub, &mut member, role);
            sub.members[at] = member;
            continue;
        }
        let next = member_state(world, step, sub, &member, (away, threatened));
        if let Some(state) = next {
            enter_member(world, step, sub, &mut member, state);
        }
        member.due_ms = step.now.saturating_add(MEMBER_MS);
        sub.members[at] = member;
    }
    let members = &sub.members;
    // A caster's own states, and what it enters from them, leave its second alone.
    assert!(
        members.iter().all(|m| {
            let passed = m.standby || without_hit_points(world, m.id);
            passed || m.due_ms > step.now || m.state != UNIT_AWAY
        }),
        "waits"
    );
    assert!(members.iter().all(|m| m.target != Some(m.id)), "nobody attacks itself");
}

/// What an ordinary member's state turns to (`UpdateState` 004637de), `None` to stay: `away` for
/// a unit off the map, `threatened` with enemies listed.
fn member_state(
    world: &mut World<'_>,
    step: &Step,
    sub: &SubGroup,
    member: &Member,
    (away, threatened): (bool, bool),
) -> Option<u16> {
    let escape = match member.state {
        UNIT_ATTACK | UNIT_INFECT | UNIT_SHUN if threatened && !away => {
            let held = (member.id, member.state, member.target);
            super::afflicted::next_state(world, sub, held)
        }
        _ => None,
    };
    let next = match member.state {
        UNIT_AWAY if away => None,
        UNIT_AWAY => Some(UNIT_IDLE),
        _ if !threatened => (member.state != UNIT_IDLE).then_some(UNIT_IDLE),
        UNIT_IDLE => Some(UNIT_LOOK),
        UNIT_LOOK => match member.outcome {
            OUTCOME_PULL_BACK => Some(UNIT_PULL_BACK),
            OUTCOME_ATTACK => Some(UNIT_ATTACK),
            _ => None,
        },
        _ if escape.is_some() => escape,
        UNIT_ATTACK if !standing(world, member.target) => Some(UNIT_LOOK),
        UNIT_ATTACK => (step.now >= member.retarget_ms).then_some(UNIT_ATTACK),
        UNIT_PULL_BACK if in_danger(world, sub, member.id) => Some(UNIT_PULL_BACK),
        UNIT_PULL_BACK => short_path(world, member.id).then_some(UNIT_IDLE),
        _ => None,
    };
    assert!(next != Some(UNIT_AWAY), "entered by the caller alone");
    assert!(threatened || next.is_none_or(|s| s == UNIT_IDLE), "0 with nobody about");
    next
}

/// Condition 1: the unit's target exists and has hit points.
pub(super) fn standing(world: &World<'_>, target: Option<u32>) -> bool {
    let stands = target.and_then(|t| world.unit(t)).is_some_and(|u| u.alive && u.hit_points > 0);
    assert!(!stands || target.is_some(), "a target");
    assert!(target != Some(u32::MAX), "a real id");
    stands
}

/// Condition 6 (`IsInDanger`, slot 12, 00463b77): below a quarter of its hit points, with a last
/// attacker (`u+0x1dc`) or an enemy of the first list, whatever it is, attacking it.
pub(super) fn in_danger(world: &World<'_>, sub: &SubGroup, id: u32) -> bool {
    let Some(unit) = world.unit(id) else { return false };
    let full = world.class_of(unit).hit_points;
    #[allow(clippy::cast_precision_loss, reason = "hit points, exact in f32")]
    let share = if full == 0 { 1.0 } else { unit.hit_points as f32 / full as f32 };
    let hunted = || sub.listed().iter().any(|e| world.unit(*e).is_some_and(|u| aims_at(u, id)));
    let danger = share < 0.25 && (unit.attacker.is_some() || hunted());
    assert!(!danger || share < 0.25, "hurt");
    assert!(share >= 0.0, "a share");
    danger
}

/// Condition 900: the unit's path has fewer than three waypoints (`u+0x8c`).
pub(super) fn short_path(world: &World<'_>, id: u32) -> bool {
    let short = world.unit(id).is_none_or(|u| u.waypoints_left() < 3);
    assert!(short || world.unit(id).is_some(), "a unit with a path");
    assert!(id != u32::MAX, "a real id");
    short
}

/// A unit's state entry (`SetState`, 00463688): 0 lets its target go; 800 lets it go too, with
/// its retarget time, and decides between attacking and pulling back (back when the last search
/// found nothing: the target it then tests, 004637b8, is the one just let go, so always gone);
/// 300 picks a target and draws the retarget time; 301 walks up to an enemy to infect; 105 pulls
/// back, and 901 looks for shelter first.
pub(super) fn enter_member(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    member: &mut Member,
    state: u16,
) {
    member.state = state;
    match state {
        UNIT_IDLE => {
            clear_target(member);
            member.outcome = 0;
        }
        UNIT_LOOK => {
            clear_target(member);
            member.outcome = if member.missed {
                member.missed = false;
                OUTCOME_PULL_BACK
            } else {
                OUTCOME_ATTACK
            };
        }
        UNIT_ATTACK
            if world.unit(member.id).is_some_and(|u| super::prophets::role(world, u).is_some()) =>
        {
            super::prophets::enter_attack(world, step, sub, member);
        }
        UNIT_ATTACK => attack(world, step, sub, member),
        UNIT_INFECT => {
            if let Some(target) = super::afflicted::hunt(world, step, sub, member.id) {
                member.target = Some(target);
            }
        }
        UNIT_SHUN => {
            let unit = world.unit(member.id).copied();
            let walks = |u: &crate::units::Unit| super::air_members::airplane(world, u).is_none();
            let walker = unit.filter(walks);
            if !walker.is_some_and(|u| super::afflicted::shelter(world, step, sub, &u)) {
                pull_back(world, step, sub, member.id);
            }
        }
        UNIT_PULL_BACK | UNIT_RETREAT => pull_back(world, step, sub, member.id),
        _ => {}
    }
    assert_eq!(member.state, state, "the state entered");
    assert!(state != UNIT_LOOK || member.outcome != 0, "800 decides");
}

/// The unit `unit`'s goals attack: its order's target (`+0x1ec`, type 2), else the last goal of
/// its queue's (`FUN_0055f56e` on `+0x94`: the deque's end), as 0046286f and 0046441c read them;
/// a unit no script drives goes by its order **[port]**.
fn attacked(world: &World<'_>, unit: &crate::units::Unit) -> Option<u32> {
    use crate::behavior::Target;
    let at = |target: Target| match target {
        Target::Unit { id, .. } => Some(id),
        _ => None,
    };
    let order = unit.order_goal();
    let last = world.goals_queued(unit).last().copied();
    let by_goal = at(order.target).or_else(|| last.and_then(|goal| at(goal.target)));
    let by_order = match unit.order {
        crate::units::Order::Attack { target } if unit.action == 0 => Some(target),
        _ => None,
    };
    let attacked = by_goal.or(by_order);
    assert!(attacked != Some(unit.id), "nobody attacks itself");
    assert!(by_goal.is_none() || order.is_some(), "a queue has an order");
    attacked
}

/// Whether the target a member holds is still one to compare others with (slot 22, 0046441c,
/// which `FindBestTarget` asks first and lets the target go on a no): it has hit points, belongs
/// to a player at war with the sub-group's, stands on the map, and the unit is under an attack
/// goal, whatever that is on. So a unit whose attack ended holds nothing, and the margin a held
/// target has over a better one is gone. An airplane's always does (004afa88, `return 1`).
fn keeps_target(
    world: &World<'_>,
    player: u8,
    unit: &crate::units::Unit,
    target: Option<u32>,
) -> bool {
    if target.is_none() || super::air_members::airplane(world, unit).is_some() {
        return true;
    }
    let stands = target.and_then(|t| world.unit(t)).is_some_and(|t| hostile(world, player, t));
    let keeps = stands && attacked(world, unit).is_some();
    assert!(!keeps || target != Some(unit.id), "nobody attacks itself");
    assert!(player != 0, "the world has no groups");
    keeps
}

/// What `UpdateTarget` takes `unit` to attack already, so that the same target is no new order:
/// [`attacked`], but for a Priest's record, whose own slot 5 (00409afe) asks the order alone
/// (`+0x1ec`) and never the queue's last goal. So a Priest walking to the spot it can reach its
/// target from is given the attack again at each retarget, which drops the walk.
fn ordered_at(world: &World<'_>, unit: &crate::units::Unit) -> Option<u32> {
    use crate::behavior::Target;
    let priest = super::targeting::priest(world, unit);
    let ordered = match unit.order_goal().target {
        Target::Unit { id, .. } if priest => Some(id),
        _ if priest => None,
        _ => attacked(world, unit),
    };
    assert!(ordered.is_none() || attacked(world, unit).is_some(), "an attack of its goals");
    assert!(ordered != Some(unit.id), "nobody attacks itself");
    ordered
}

/// `ClearTarget` (00406d8f): `member` lets its target go, and the time it chooses again at with it.
fn clear_target(member: &mut Member) {
    (member.target, member.retarget_ms) = (None, 0);
}

/// `UpdateTarget` (slot 5, 0046286f) through `FindBestTarget` (`crate::computer::reach`). A new
/// target is an order; with nothing found the unit keeps the target it had.
pub(super) fn update_target(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &SubGroup,
    member: &mut Member,
) {
    let Some(unit) = world.unit(member.id).copied() else { return };
    if !super::air_members::looks(world, &unit) {
        return;
    }
    let scorer = super::targeting::Scorer {
        rows: &step.rows,
        enemy: Some(step.enemy),
        members: sub.count(),
        fighters: u32::from(sub.enemy_count),
        breach: (step.type_ == LAND && sub.state == BREACH).then_some(sub.breach),
        wonder: sub.active
            && sub.target.and_then(|t| world.unit(t)).is_some_and(|t| world.is_wonder(t)),
    };
    let lists = (sub.listed(), sub.structures_listed());
    if !keeps_target(world, step.player, &unit, member.target) {
        clear_target(member);
    }
    let (found, tests) = super::reach::find_best(world, scorer, lists, &unit, member.target);
    // The manager's count of path tests (`+0x2c`, 004625d6), one a test.
    step.orders += tests;
    let spot = found.and_then(|f| f.1);
    let best = found.map(|f| f.0);
    member.missed = best.is_none();
    // A Priest's record keeps only a target it may convert (slot 4, 00409acd), and orders only
    // with its class's action 2004 (slot 5, 00409afe).
    let best = best.filter(|target| super::targeting::priest_takes(world, &unit, *target));
    if let Some(target) = best {
        if super::air_members::committed(world, &unit, member.target) {
            // A Bomber on its run keeps the target it has (00406b25).
        } else if member.target != Some(target) || ordered_at(world, &unit) != Some(target) {
            // The chosen target is recorded first (0046286f), its holder only by the order.
            member.target = Some(target);
            order_unit_attack(world, step, member, (target, spot));
        } else {
            member.target = Some(target);
        }
    }
    assert!(member.target != Some(member.id), "nobody attacks itself");
    let listed = |t: u32| sub.listed().contains(&t) || sub.structures_listed().contains(&t);
    assert!(best.is_none_or(listed), "a listed enemy");
}

/// State 300's entry: `UpdateTarget`, then the retarget time, now + U(4000, 8000) + (the think's
/// orders + 5 a player) × 100 ms, or U(2000, 4000) for a unit of kind 10.
fn attack(world: &mut World<'_>, step: &mut Step, sub: &SubGroup, member: &mut Member) {
    let Some(unit) = world.unit(member.id).copied() else { return };
    update_target(world, step, sub, member);
    member.retarget_ms = if world.class_of(&unit).unit_kind == super::targeting::KIND_QUICK {
        step.now.saturating_add(world.random_integer(2000, 4000))
    } else {
        let wait = world.random_integer(4000, 8000);
        let spread = (step.given(world) + step.players * 5).saturating_mul(100);
        step.now.saturating_add(wait).saturating_add(spread)
    };
    assert!(member.retarget_ms > step.now, "a retarget ahead");
    assert!(member.target != Some(member.id), "nobody attacks itself");
}

/// Whether the unit `id` converts and `target` is of a class the world may hold
/// (`class+0x609`), which 00459ca3 does not order a converter at.
fn refused(world: &World<'_>, id: u32, target: u32) -> bool {
    let class_of = |id: u32| world.unit(id).map(|u| world.class_of(u));
    let converts = class_of(id).is_some_and(|c| c.conversion_chance > 0.0);
    let refused = converts && class_of(target).is_some_and(|c| c.world_placeable);
    assert!(!refused || converts, "only a converter refuses");
    assert!(id != target, "nobody attacks itself");
    refused
}

/// `OrderUnitAttack` (slot 7 of the sub-group, 00459ca3, called by `UpdateTarget` 0046286f with
/// the member, its new target and the point `FindBestTarget` left): nothing for a member that is
/// unavailable (`IsUnavailable_004447a1`: standing by, or its unit without hit points), which
/// keeps the target it had; else a target aboard a container
/// (`+0x1d8`, here a transport's passenger) is replaced by its container, which becomes the
/// member's target; then the attack goal with action 2016, or
/// 2004 (`ConvertEnemyUnit`) for a class with a conversion chance (`class+0x484`, which
/// `World::order_attack` chooses the same way). A converter is not ordered at a target the
/// editor lets the world place (`class+0x609`: animals, resources), though it keeps it as its
/// target. With a firing spot, which `FindBestTarget` leaves for a target in another sub-sector
/// it reaches only from there, a location goal to the spot goes before the attack (00459dc6,
/// [`super::order_unit`]), given through `OrderUnit` too, so counted as a second order. Land's own slot 7 (00446c80,
/// disassembled) does nothing at all for a unit inside another, not even recording the target;
/// the helicopters' (00446578) is the base's.
/// The air's own slot 7 is [`super::air_orders::attack`].
pub(super) fn order_unit_attack(
    world: &mut World<'_>,
    step: &mut Step,
    member: &mut Member,
    (target, spot): (u32, Option<(u16, u16)>),
) {
    if member.standby || world.unit(member.id).is_none_or(|u| u.hit_points == 0) {
        return;
    }
    let inside = world.unit(member.id).is_some_and(super::landing::contained);
    if inside && step.type_ == LAND && !is_helicopter(step.at) {
        return;
    }
    let holder = world.unit(target).and_then(|t| match (t.held, t.ferry) {
        (true, crate::transport::Ferry::Carried { transport }) => Some(transport),
        _ => None,
    });
    let target = holder.unwrap_or(target);
    member.target = Some(target);
    if step.type_ == AIR {
        super::air_orders::attack(world, step.player, member, target);
    } else if ready(world, step.player, member) && !refused(world, member.id, target) {
        let given = super::order_unit::attack(world, (step.player, member.id), target);
        if let Some(spot) = spot {
            let spot = (spot, crate::behavior::Point::Centre);
            let given = super::order_unit::walk(world, (step.player, member.id), spot, true);
            step.orders += u32::from(given);
        }
        step.orders += u32::from(given);
    }
    assert_eq!(member.target, Some(target), "the target recorded");
    assert!(target != member.id, "nobody attacks itself");
}

/// State 105's entry (`PullBack`, slot 7, 00462981). A unit 20 tiles or more from its
/// sub-group's cluster point (slot 10 with 0, [`super::cluster_point`]) aims two tiles towards
/// it and looks for a step through the flee search (`flee`), ordered to the exact point found (a
/// location goal, action 8000). Then, whether or not a step was ordered, the unit's class slot
/// 16 runs on it (FleeDanger, `World::flee_danger_now`: a run from the nearest unit attacking
/// it, or Idle, which takes up the step again), unless the unit refused the step (0045cbea: it is
/// frozen), which ends the pull-back; and a unit left in Idle (action 5000) steps
/// away from the nearest enemy of the first list through the same search. An airplane's record
/// has nothing here (005248d4).
fn pull_back(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup, id: u32) {
    let Some(unit) = world.unit(id).copied() else { return };
    if super::air_members::airplane(world, &unit).is_some() {
        return;
    }
    let point = super::cluster_point::cluster_point(world, sub);
    let here = tile_of(&unit);
    if here != point && tiles_squared(here, point) >= 401 {
        let aim = (f32::from(point.0) + 0.5, f32::from(point.1) + 0.5);
        let angle = angle_to_point((unit.x, unit.y), aim);
        let ahead = (
            rts_engine::scalar::cos(angle) * 2.0 + unit.x,
            rts_engine::scalar::cos(HALF_PI - angle) * 2.0 + unit.y,
        );
        // A step the unit refuses, frozen say, ends it: slot 16 is not run (00462f68, 004630fb).
        if flee(world, &unit, ahead).is_some_and(|found| !order_step(world, step, id, found)) {
            return;
        }
    }
    let Some(index) = world.index_of(id) else { return };
    // A unit with no script has no actions to enter **[port]**: at rest means no order.
    let scripted = world.units()[crate::map::index(index)].action != 0;
    if scripted {
        world.flee_danger_now(index);
    }
    let unit = world.units()[crate::map::index(index)];
    let idle = if scripted {
        unit.action == crate::behavior::action::IDLE
    } else {
        unit.order == crate::units::Order::Idle
    };
    if !idle {
        return;
    }
    // From the list's last, `UnitSquaredDistance2D` on the stack against the least stored; the
    // original takes 0.0 as "none yet", so an enemy on the unit's spot is passed over.
    let mut nearest: Option<(f32, (f32, f32))> = None;
    for enemy in sub.listed().iter().rev() {
        let Some(other) = world.unit(*enemy) else { continue };
        let squared = super::analyzers::squared(other, &unit);
        if nearest.is_none_or(|(best, _)| best == 0.0 || squared < best) {
            nearest = Some((squared.store(), (other.x, other.y)));
        }
    }
    let Some((_, from)) = nearest else { return };
    if let Some(found) = flee(world, &unit, from) {
        let _ = order_step(world, step, id, found);
    }
    assert!(idle, "only a unit at rest flees");
    assert!(sub.listed().len() <= ENEMIES_MAX, "a bounded list");
}

/// A pull-back's step: a location goal at the exact point the flee search found
/// (`FUN_00614d47(point, 1, 1, ...)`, its height 0), given through the combat manager with
/// action 8000. The goal keeps the raw point, up to a tile past the map's low edges
/// (`EEUGLocation_00614d47` copies it): the path goes to the map's tile nearest the point's floor
/// (PrepareToMove 006222a8, 004a668a). A path leaves the edge tiles out, so it ends at the centre
/// of the tile inside, and never at the point (005ee3d2 finds the floors differ). Returns whether
/// the unit took it (`OrderUnit` 0045cbea).
pub(super) fn order_step(
    world: &mut World<'_>,
    step: &mut Step,
    id: u32,
    (x, y): (f32, f32),
) -> bool {
    use crate::closest_tile::floor;
    assert!(x > -1.0 && y > -1.0, "under a tile past the edge at most");
    let nearest = crate::closest_tile::snapped(world.map(), (floor(x), floor(y)));
    let Some((tx, ty)) = nearest else { return false };
    let tile = (u16::try_from(tx).expect("a map's"), u16::try_from(ty).expect("a map's"));
    let point = crate::behavior::Point::exact(x, y, 0.0);
    let given = super::order_unit::walk(world, (step.player, id), (tile, point), false);
    step.orders += u32::from(given);
    assert!(tx < world.map().side() && ty < world.map().side(), "on the map");
    given
}

/// `TurnAngleRandomly_00637b76`: `angle` turned by `U(-bound, bound)` hundredths of a turn, on
/// the stack with the draw unrounded, and wrapped into [-π, π] (an angle already there turns by
/// under one whole turn).
pub(super) fn turn_randomly(world: &mut World<'_>, angle: f32, bound: f32) -> f32 {
    use rts_engine::scalar::X87;
    assert!((-PI..=PI).contains(&angle), "a wrapped angle");
    assert!(bound > 0.0 && bound < 50.0, "under half a turn");
    let turned: X87 = world.random_range_unrounded(-bound, bound) * 0.01f32 * TAU + angle;
    let wrapped = if turned > PI {
        turned - TAU
    } else if turned < -PI {
        turned + TAU
    } else {
        turned
    };
    let wrapped = wrapped.store();
    assert!((-PI..=PI).contains(&wrapped), "wrapped");
    wrapped
}

/// The point `distance` from `from` along `angle`, as the original steps: `(cos a, cos(π/2 - a))`,
/// each product and sum on the stack and stored once.
pub(super) fn along(angle: f32, distance: f32, from: (f32, f32)) -> (f32, f32) {
    use rts_engine::scalar::{X87, cos};
    let x = (X87::load(cos(angle)) * distance + from.0).store();
    let y = (X87::load(cos(HALF_PI - angle)) * distance + from.1).store();
    assert!(x.is_finite() && y.is_finite(), "a point");
    assert!(distance > 0.0, "a step");
    (x, y)
}

/// The flee search (`FindFleePoint_005ec141`, disassembled; its `this` is the unit): the angle
/// from `from` to the unit (`angle_to_point`), turned by `U(-18, 18)` hundredths of a turn
/// ([`turn_randomly`]), then up to 12 tries at a distance `U(3, 8)` along it, the first that the
/// screen accepts. The screen
/// (`EEFleeFromLocationScreenCheckPathAreaID`, 00463114) takes a point on the map in the unit's
/// own area body (`GetAreaBodyId_00425f9f`: the path area's
/// water group for a ship, its land group for any other, [`World::path_area_groups`]).
pub(super) fn flee(
    world: &mut World<'_>,
    unit: &crate::units::Unit,
    from: (f32, f32),
) -> Option<(f32, f32)> {
    const TRIES: u32 = 12;
    let angle = angle_to_point(from, (unit.x, unit.y));
    let angle = turn_randomly(world, angle, 18.0);
    let ship = crate::collision::on_water(world.class_of(unit).unit_class);
    let body = |world: &World<'_>, tile: (u32, u32)| {
        let (water, land) = world.path_area_groups(tile);
        if ship { water } else { land }
    };
    let home = body(world, unit.tile());
    let side = world.map().side();
    for _ in 0..TRIES {
        let distance = world.random_range(3.0, 8.0);
        let (x, y) = along(angle, distance, (unit.x, unit.y));
        if screened((x, y), side).is_some_and(|tile| body(world, tile) == home) {
            return Some((x, y));
        }
    }
    assert!((-PI..=PI).contains(&angle), "a wrapped angle");
    assert!(side > 0, "a map");
    None
}

/// The tile the flee search's screen (00463114) looks at for a point: each coordinate truncated
/// toward zero (`_ftol`, 0053ba92) and compared unsigned with the side, so a point under a tile
/// past the map's low edges is still tile 0's.
fn screened((x, y): (f32, f32), side: u32) -> Option<(u32, u32)> {
    use rts_engine::scalar::X87;
    assert!(x.is_finite() && y.is_finite(), "a point");
    let tile = (X87::load(x).truncate(), X87::load(y).truncate());
    let tile = (u32::try_from(tile.0).ok()?, u32::try_from(tile.1).ok()?);
    let inside = tile.0 < side && tile.1 < side;
    assert!(!inside || (x > -1.0 && y > -1.0), "under a tile past the edge at most");
    inside.then_some(tile)
}

/// The engine's angle from `a` towards `b` (`AngleToPoint`, 0062d528, disassembled):
/// `UMArcTan2(a.x - b.x, b.y - a.y)`, yaw 0 facing +y. Taken with `(cos, cos(π/2 - ·))` as x and
/// y, it points a quarter turn clockwise of `b - a`; the pull-back's two uses cancel it.
pub(super) fn angle_to_point(a: (f32, f32), b: (f32, f32)) -> f32 {
    let angle = rts_engine::scalar::atan2(a.0 - b.0, b.1 - a.1);
    assert!(angle.is_finite(), "an angle");
    assert!((-PI..=PI).contains(&angle), "within a half turn either way");
    angle
}

/// Sends every available unit of the sub-group to `tile` (`OrderUnit` with action 8000), from
/// the last member to the first, as both callers walk them (slot 81, 0045ad9b, and slot 71,
/// 0045df96).
pub(super) fn move_all(world: &mut World<'_>, step: &mut Step, sub: &SubGroup, tile: (u16, u16)) {
    let mut sent = 0u32;
    for member in sub.members.iter().rev() {
        if step.type_ == AIR {
            let _ = super::air_orders::march(world, step.player, member, tile);
        } else if ready(world, step.player, member) {
            let middle = (tile, crate::behavior::Point::Centre);
            let given = super::order_unit::walk(world, (step.player, member.id), middle, false);
            sent += u32::from(given);
        }
    }
    step.orders += sent;
    assert!(step.orders >= sent, "the think counts them");
    assert!(sent <= sub.count(), "members only");
}

/// Slot 63 (`MoveToLocation`) on the task's location ([`move_to`]).
fn move_to_location(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    move_to(world, step, sub, sub.location);
}

/// Slot 63 to `tile`, a location the caller builds (`EECPILocation` 0047c4bd) rather than the
/// task's own. Land and sea (`MoveToLocation` 0045d53b; land's 0044b101 lets an attached
/// transport go first, slot 121, `ReleaseTransport` 00447079) copy the location into the leg's
/// point (`+0xcc`) and run slot 92, which places the units in formation
/// ([`super::formation`]); the air sends each unit itself, out of its Airport if it is in one
/// ([`super::air_orders::send`]).
///
/// State 2003's condition 1005 asks only whether the leg's point is on the map, so one sent
/// from outside while it waits there with no leg left (an aid package's post, 00480eff) walks
/// to that point (2001) as to a leg taken from its route.
fn move_to(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup, tile: (u16, u16)) {
    if step.type_ == AIR {
        super::air_orders::send(world, step.player, sub, tile);
        return;
    }
    if step.type_ == LAND {
        release_transport(sub);
    }
    sub.leg = tile;
    let placing = placing(step);
    step.orders += super::formation::face_leg(world, (step.player, step.now), sub, placing);
    sub.taken = on_map(world, sub.leg);
    assert!(sub.partner == 0 || step.type_ != LAND, "a land sub-group let them go");
    // Slot 92 takes another point for (0, 0) and for one off the map, as a random point of an
    // area at the map's edge may be.
    let kept = tile != (0, 0) && on_map(world, tile);
    assert!(!kept || sub.leg == tile, "the leg's point");
}

/// Whose slot 84 places the units of the sub-group updating, a land or a sea one.
fn placing(step: &Step) -> super::formation::Placing {
    assert!(step.type_ != AIR, "the air flies in no formation");
    assert!(step.type_ == SEA || step.type_ == LAND, "a body of units");
    if step.type_ == SEA { super::formation::Placing::Sea } else { super::formation::Placing::Land }
}

/// 4001's entry (slot 123, 004427cb): every unit is to choose its target again at its next update
/// (`+0x78` is now), so that one attacking when its sub-group is held is sent to the task's
/// location and then attacks again; then an active task's units go to its location. The air
/// transports' (004451e5) moves only for tasks they never have.
fn hold(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    assert!(step.type_ == AIR, "the air alone holds");
    for at in 0..sub.members.len() {
        sub.members[at].retarget_ms = step.now;
    }
    if sub.active {
        move_to_location(world, step, sub);
    }
    assert!(sub.members.iter().all(|m| m.retarget_ms == step.now), "each chooses again");
}

/// Slot 79 (`MoveToLocationIfNotAdjacent`, 00459c62): the units' position (slot 18) against the
/// task's location (`+0x100`); unless adjacent (`EECPILocation::IsAdjacentTo` 0047c59b: both
/// coordinates within one tile), slot 63 moves them there.
fn move_if_not_adjacent(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let here = position(world, step.now, sub, false);
    let adjacent = here.0.abs_diff(sub.location.0) < 2 && here.1.abs_diff(sub.location.1) < 2;
    if !adjacent {
        move_to_location(world, step, sub);
    }
    assert!(adjacent || here != sub.location, "a tile is adjacent to itself");
}

/// The air's slot 124 (00442b2b), run by 0's entry: with the task inactive, each unit, from the
/// back, lets its target go (`ClearTarget`) and, unless a request was held as the state was
/// entered (`held`; slot 85 has taken it in by now), is sent home
/// ([`super::air_orders::ground`]).
fn release_targets(world: &mut World<'_>, sub: &mut SubGroup, held: bool) {
    assert!(!sub.requested, "slot 85 took it in");
    if sub.active {
        return;
    }
    for member in sub.members.iter_mut().rev() {
        clear_target(member);
    }
    if !held {
        super::air_orders::ground(world, sub);
    }
    assert!(sub.members.iter().all(|m| m.target.is_none()), "every target let go");
}

/// The air's slot 85 (`EnterState1001` 004426cc): the base's without the rally. The scan's
/// radius becomes the farthest of itself and the joining units' reaches ([`widen`]), the
/// request's units join and it is released, and slot 96 makes slot 102's draws.
/// Its first call of slot 96 finds a new sub-group's point off the map ([`gather_off_map`]).
fn reinforce(world: &mut World<'_>, now: u32, sub: &mut SubGroup) {
    assert!(sub.requested, "a request to take in");
    for slot in 0..sub.slots.len() {
        let Some(unit) = world.unit(sub.slots[slot].unit) else { continue };
        sub.farther = widen(sub.farther, world.class_of(unit).line_of_sight);
    }
    join_request(world, sub);
    // Slot 96 after the request's end (004427bf).
    gather_off_map(world, now, sub);
    super::member_order::sort_again(world, sub, 1);
    super::land_route::renew_mask(world, sub);
    super::air_orders::refresh(world, sub);
    assert!(!sub.requested && sub.slots.is_empty(), "the request released");
}

/// How far past [`SCAN_RADIUS`] a scan `farther` reaches once a unit seeing `sight` tiles has
/// joined: two and a half times its sight (`DAT_00827940`), kept when more and truncated.
fn widen(farther: u8, sight: f32) -> u8 {
    let radius = SCAN_RADIUS + i32::from(farther);
    let reach = X87::load(sight * 2.5f32).truncate();
    let widened = u8::try_from(reach.max(radius) - SCAN_RADIUS).unwrap_or(u8::MAX);
    assert!(reach <= radius || widened > farther || widened == u8::MAX, "a farther reach widens");
    assert!(widened >= farther, "it only widens");
    widened
}

/// The land machine (`EECPASGLand::UpdateState`, 004491dd) over the states ported.
fn land(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> u16 {
    assert!(sub.occupied(), "a sub-group with units, or a request of them");
    let threatened = listed_count(step.type_, sub) > 0;
    let state = sub.state;
    let next = match state {
        // Condition 1015: no units, so wait for the request (1000), then rally (1001).
        IDLE if sub.count() == 0 => GATHER,
        GATHER => gather(sub),
        RALLY if sub.count() == 0 => MARCH,
        // Condition 1020: units, and slot 91 switched the formation; the rally ends at once.
        RALLY if switch_formation(world, step, sub) => IDLE,
        RALLY => {
            // Failing, the mode becomes 10 so slot 91 is tried no more.
            sub.formation = FORMATION_TRIED;
            if arrived(world, step, sub) { IDLE } else { RALLY }
        }
        IDLE if threatened => FIGHT,
        // Condition 1018 (slot 72): an active task whose point or units stand in a sub-sector.
        IDLE if far_task(world, step.now, sub) => CROSS,
        // Condition 3009: an active attack marches.
        IDLE if sub.active && sub.kind == KIND_ATTACK => MARCH,
        // Condition 1002 holding runs the dispatch (slot 110), which sets a state or none;
        // failing, `SetState(0)` runs state 0's entry again (004492b4), which takes a new task.
        IDLE => {
            if active(world, step, sub) {
                land_dispatch(world, step, sub).unwrap_or(IDLE)
            } else {
                step.again = true;
                IDLE
            }
        }
        // 1004: conditions 1002 (the task re-tested) and 1013 (units) plan the route.
        CROSS if active(world, step, sub) && sub.count() > 0 => ROUTE,
        CROSS => IDLE,
        ROUTE => route_state(world, step, sub, threatened),
        NEXT_LEG => next_leg_state(world, step, sub, threatened),
        LEG => leg_state(world, step, sub, threatened),
        BREACH => breach_state(world, step, sub),
        FERRY if super::transport_group::attached(world, step, sub) => BOARD,
        FERRY => ferry_state(world, step, sub, threatened),
        BOARD | LOADING | REGROUP | ABOARD | STRAGGLING | HELD_UP | CARRIED | SHEDDING => {
            super::landing::next(world, step, sub, threatened)
        }
        FIGHT if threatened && far_from_home(world, step, sub) => RETREAT,
        FIGHT if threatened => FIGHT,
        FIGHT => IDLE,
        RETREAT if settled(world, sub) => IDLE,
        RETREAT => RETREAT,
        APPROACH if threatened => FIGHT,
        APPROACH if !active(world, step, sub) => IDLE,
        APPROACH if repoint(world, step, sub) => REPOINT,
        APPROACH => APPROACH,
        MARCH if reached(world, step.now, sub, false) => DISBAND,
        MARCH if threatened => FIGHT,
        MARCH => MARCH,
        REPOINT if active(world, step, sub) => APPROACH,
        // 10000: enemy fighters → 3000; condition 3011 (slot 113 false: the region is done) → 0.
        ARRIVE if threatened => FIGHT,
        ARRIVE if !region_holds(world, step.now, sub) => IDLE,
        ARRIVE => ARRIVE,
        // 6006: enemy fighters → 3000; condition 3004 (false in the base) would re-enter; the
        // re-test failing → 0; condition 1018 → 1004; else it stays.
        PURSUE if threatened => FIGHT,
        PURSUE if !active(world, step, sub) => IDLE,
        PURSUE if far_task(world, step.now, sub) => CROSS,
        PURSUE => PURSUE,
        _ => IDLE,
    };
    assert!(next != RETREAT || step.type_ == LAND, "only land retreats here");
    assert!(STATES.contains(&next) || next == DISBAND, "a state the port runs");
    assert!(next != FIGHT || threatened, "a fight needs enemies");
    next
}

/// State 2000, half a second after each of its own updates: an attached transport boards (condition
/// 4005 → 8000); an inactive task returns to 0; a planned route (condition 1004: the query done,
/// then slot 95's walk, which looks for a transport when the route crosses water, slot 146) takes
/// its first leg (2003); enemy fighters fight; else it waits.
fn route_state(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    threatened: bool,
) -> u16 {
    let next = if super::transport_group::attached(world, step, sub) {
        BOARD
    } else if !active(world, step, sub) {
        IDLE
    } else if sub.routed || super::land_route::done(sub) {
        if !sub.routed {
            read_route(world, step, sub);
        }
        NEXT_LEG
    } else {
        if super::land_route::missing(sub) {
            // Condition 1004 with no query turns the task inactive.
            sub.active = false;
        }
        if threatened { FIGHT } else { ROUTE }
    };
    assert!(next != BOARD || sub.partner != 0, "a transport to board");
    assert_eq!(step.type_, LAND, "land plans routes");
    next
}

/// State 2004 without a transport (004491dd): the dispatch; enemy fighters fight; the task is
/// re-tested (condition 1002), and whatever it answers the sub-group returns to 0.
fn ferry_state(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    threatened: bool,
) -> u16 {
    if let Some(state) = land_dispatch(world, step, sub) {
        return state;
    }
    if threatened {
        return FIGHT;
    }
    let _ = active(world, step, sub);
    assert_eq!(step.type_, LAND, "land waits for transports");
    assert!(sub.state == FERRY, "waiting");
    IDLE
}

/// Land's slot 110 (0044c6b7): the base's dispatch, which lets an attached transport go (slot
/// 121) once it sets a state.
fn land_dispatch(world: &World<'_>, step: &Step, sub: &mut SubGroup) -> Option<u16> {
    let state = dispatch(world, step, sub);
    if state.is_some() {
        release_transport(sub);
    }
    assert_eq!(step.type_, LAND, "land's own");
    assert!(state.is_none() || sub.partner == 0, "let go");
    state
}

/// State 2003 (004491dd): the dispatch first; enemy fighters fight; with the task active, a
/// leg taken on the map is walked (condition 1005 → 2001), an attack marches (3009 → 6007), and
/// otherwise a transport is wanted (2004); an inactive task returns to 0.
fn next_leg_state(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    threatened: bool,
) -> u16 {
    if let Some(state) = land_dispatch(world, step, sub) {
        return state;
    }
    let next = if threatened {
        FIGHT
    } else if !active(world, step, sub) {
        IDLE
    } else if sub.taken {
        LEG
    } else if sub.kind == KIND_ATTACK {
        MARCH
    } else {
        FERRY
    };
    assert!(next != LEG || sub.taken, "a leg to walk");
    assert_eq!(step.type_, LAND, "land walks legs");
    next
}

/// State 2001 (004491dd): the dispatch first; enemy fighters fight; with the task active, units
/// mostly at rest (condition 5006) with a breach point found (condition 1007, slot 122) break
/// through (2002); else settled units (condition 1006) break through when slot 122, asked again,
/// finds the point, or take the next leg (2003); an attack marches, else they keep walking; an
/// inactive task returns to 0.
fn leg_state(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup, threatened: bool) -> u16 {
    if let Some(state) = land_dispatch(world, step, sub) {
        return state;
    }
    let ends = (step.player, step.enemy);
    let next = if threatened {
        FIGHT
    } else if !active(world, step, sub) {
        IDLE
    } else if super::breach::mostly_idle(world, sub)
        && super::breach::plan((world, &mut step.orders), step.now, sub, ends)
    {
        BREACH
    } else if settled(world, sub) {
        if super::breach::plan((world, &mut step.orders), step.now, sub, ends) {
            BREACH
        } else {
            NEXT_LEG
        }
    } else if sub.kind == KIND_ATTACK {
        MARCH
    } else {
        LEG
    };
    assert!(next != MARCH || sub.kind == KIND_ATTACK, "attacks march");
    assert_eq!(step.type_, LAND, "land walks legs");
    next
}

/// State 2002 (004491dd): slot 122 asked again (condition 1007) must find the point, else back
/// to 0; then the dispatch; then the point must still be worth attacking (condition 5002,
/// [`super::breach::closest_reachable`]) and on the way (condition 5007,
/// [`super::breach::still_on_route`]) to stay, else 0. Its entry does nothing.
fn breach_state(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> u16 {
    let ends = (step.player, step.enemy);
    if !super::breach::plan((world, &mut step.orders), step.now, sub, ends) {
        return IDLE;
    }
    if let Some(state) = land_dispatch(world, step, sub) {
        return state;
    }
    let stays = super::breach::closest_reachable(world, step.now, sub)
        && super::breach::still_on_route((world, &mut step.orders), step.now, sub, ends);
    assert_eq!(step.type_, LAND, "only land breaks through");
    assert!(!stays || sub.breach != (0, 0), "a point to break through");
    if stays { BREACH } else { IDLE }
}

/// Slot 121 (`ReleaseTransport` 00447079): lets the transport go, which ends the link on both
/// sides, and forgets the landings refused (slot 119, 0044706e, asked first, with a transport or
/// without), the crossing and its landing (`FUN_004470d5`). The next crossing may land where a
/// ship of this one could not.
pub(super) fn release_transport(sub: &mut SubGroup) {
    let refused = usize::from(sub.used_count);
    sub.used[..refused].fill(((0, 0), 0));
    sub.used_count = 0;
    (sub.partner, sub.crossing, sub.landing, sub.far) = (0, false, (0, 0), (0, 0));
    assert!(sub.carrier == 0, "a fighting sub-group lets go");
    assert!(!sub.crossing, "no crossing");
}

/// The air machine (`EECPASGAir::UpdateState`, 00442dba, every 3 s), read again in the
/// decompilation and the disassembly. 0: no units (condition 1015) → 1000; the dispatch (slot
/// 110) enters its state; condition 3009 (an active kind 8, or no units) → 1002; condition 1002
/// (slot 77, the task's re-test, `EECPASGAir::CheckCondition` 00443cd9) → 4001; else 0 again.
/// 1000: condition 1021 → 1002, condition 1000 → 0. 4001: the dispatch; condition 1002 holds it;
/// else 0. 6002: enemy fighters (1008) → 3000; the re-test failing → 0; condition 3010 → 6008.
/// 6008: the re-test → 6002, else 0. 10000: condition 3011 → 0. 1002, 3000 and 6007 have no
/// exit, so an air attack marches until its units are gone and a fight never ends by itself.
/// 6006 (kinds 7 and 12): the re-test failing → 0; condition 1018 → 4001; else it stays. State
/// 1006 is not entered by the port.
fn air(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> u16 {
    assert!(sub.occupied(), "a sub-group with units, or a request of them");
    let threatened = listed_count(step.type_, sub) > 0;
    let state = sub.state;
    let next = match state {
        IDLE if sub.count() == 0 => GATHER,
        IDLE => match dispatch(world, step, sub) {
            Some(state) => state,
            None if sub.active && sub.kind == KIND_ATTACK => DISBAND,
            None if active(world, step, sub) => HOLD,
            // `SetState(0)` again (00443018): the entry lets the targets go once more.
            None => {
                step.again = true;
                IDLE
            }
        },
        GATHER if sub.requested && sub.slots.is_empty() => DISBAND,
        GATHER if request_filled(&sub.view()) => IDLE,
        HOLD => match dispatch(world, step, sub) {
            Some(state) => state,
            None if active(world, step, sub) => HOLD,
            None => IDLE,
        },
        APPROACH if threatened => FIGHT,
        APPROACH if !active(world, step, sub) => IDLE,
        APPROACH if repoint(world, step, sub) => REPOINT,
        REPOINT if active(world, step, sub) => APPROACH,
        REPOINT => IDLE,
        // 6006: condition 3004 (false in the base) would re-enter; the re-test failing → 0;
        // condition 1018 → 4001; else it stays.
        PURSUE if !active(world, step, sub) => IDLE,
        PURSUE if far_task(world, step.now, sub) => HOLD,
        // 10000: condition 3011, the negation of the air's slot 113 (00443d3b), → 0.
        ARRIVE if !player_present(world, step, sub) => IDLE,
        state => state,
    };
    assert!(next != RETREAT, "air never falls back");
    assert!(STATES.contains(&next) || next == DISBAND, "a state the port runs");
    assert!(step.type_ == AIR, "the air machine");
    next
}

/// What a defence's re-test draws by type.
struct Holding {
    /// The fraction at or under which a defence at its first mode stays.
    chance: f32,
    /// The modes that fraction decides for; any other stays.
    drawn: [u8; 2],
    /// The next wait.
    wait: (u32, u32),
    /// Whether the world's units count as an enemy's near a kind 10 task (`FUN_004a0651`'s
    /// flag).
    world: bool,
}

impl Holding {
    /// The base's (`IsKind1TaskActive` 0045f4f5), the sea's (0044f23e) and the air's
    /// (00443d6c).
    fn of(type_: usize) -> Self {
        let holding = match type_ {
            AIR => Self { chance: 0.65, drawn: [1, 1], wait: (15_000, 180_000), world: false },
            SEA => Self { chance: 0.35, drawn: [0, 1], wait: SEA_WAIT_MS, world: false },
            _ => Self { chance: 0.5, drawn: [0, 1], wait: (10_000, 120_000), world: true },
        };
        assert!(holding.wait.0 < holding.wait.1, "a range");
        assert!(holding.chance > 0.0 && holding.chance < 1.0, "a fraction");
        holding
    }
}

/// Whether a defence past its wait goes on (slot 115), with a new wait if so. Kind 10 holds
/// while an enemy's units stand in the influence cells up to two away from its point; kind 11
/// while the wonder stands, its wait drawn first; the rest by one fraction, or by their mode
/// alone once it is drawn.
fn defence_holds(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    if step.now <= sub.wait_ms {
        return true;
    }
    let holding = Holding::of(step.type_);
    let (low, high) = holding.wait;
    let holds = match sub.kind {
        KIND_RESPOND => {
            let side = world.map().side();
            let (x, y) = (u32::from(sub.location.0), u32::from(sub.location.1));
            if x >= side || y >= side {
                return false;
            }
            let (first, last) = super::influence::box_round((x, y));
            let asker = (step.player, holding.world);
            super::influence::hostile_in_box(world, asker, first, last) > 0
        }
        KIND_DEFEND_WONDER => {
            let wait = world.random_integer(low, high);
            sub.wait_ms = step.now.saturating_add(wait);
            return sub.target.and_then(|t| world.unit(t)).is_some_and(|u| u.hit_points > 0);
        }
        _ => {
            let drawn = world.random_quotient();
            drawn <= holding.chance || !holding.drawn.contains(&sub.mode)
        }
    };
    if holds {
        let wait = world.random_integer(low, high);
        sub.wait_ms = step.now.saturating_add(wait);
    }
    assert!(!holds || sub.wait_ms > step.now || step.now == u32::MAX, "a fresh wait");
    assert!(holds || sub.kind != KIND_DEFEND_WONDER, "answered above");
    holds
}

/// The sea's re-test waits (`FUN_005531c2(5000, 35000)`).
const SEA_WAIT_MS: (u32, u32) = (5000, 35_000);

/// The sea machine (`EECPASGSea::UpdateState`, 0044ed11, read again in the decompilation).
/// 0: no units (1015) → 1000; condition 1020 (the sea's slot 91, `0044f0c2`: some of the ships
/// submarines but not all, [`super::sea_split::mixed`]) → 1006, which the group's order of kind 7
/// takes back to 0 once the submarines have left; the dispatch (slot 110); then an active task by
/// its kind, before any enemy is looked at: 1, 10 and 11 → 6002, 2 → 10000, 8 → 6007, 4 → 6003, 5 →
/// 6005, 7 and 12 → 6006 (the port gives kinds 1, 2, 7, 8, 10, 11 and 12); then enemy fighters
/// (1008) → 3000; 3009 → 6007; condition 1002 holds it; failing, `SetState(0)` again (0044f090),
/// whose entry takes a new task. 10000: fighters → 3000; condition 3007 (an active kind 1, 10 or
/// 11) → 6002; 3003 (an active kind 7 with a target, 0045e888) → 6006; 3011 (slot 113 false: the
/// region done) → 0; else it stays. 6006: fighters → 3000; the re-test (the sea's slot 117) holds
/// it, else 0. 3000: fighters → the dispatch, else 0. 6002, 6007, 1000 and 1001 as land's, without
/// 1020; every other state returns to 0.
fn sea(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> u16 {
    assert!(sub.occupied(), "a sub-group with units, or a request of them");
    let threatened = listed_count(step.type_, sub) > 0;
    let state = sub.state;
    let next = match state {
        IDLE if sub.count() == 0 => GATHER,
        IDLE if super::sea_split::mixed(world, step, sub) => PARTING,
        GATHER => gather(sub),
        RALLY if sub.count() == 0 => MARCH,
        RALLY if arrived(world, step, sub) => IDLE,
        RALLY => RALLY,
        IDLE => match dispatch(world, step, sub) {
            Some(state) => state,
            None if sub.active && holds(sub.kind) => APPROACH,
            None if sub.active && sub.kind == KIND_REGION => ARRIVE,
            None if sub.active && sub.kind == KIND_ATTACK => MARCH,
            None if sub.active && pursues(sub.kind) => PURSUE,
            None if threatened => FIGHT,
            None if active(world, step, sub) => IDLE,
            None => {
                step.again = true;
                IDLE
            }
        },
        FIGHT if threatened => dispatch(world, step, sub).unwrap_or(FIGHT),
        APPROACH if threatened => FIGHT,
        APPROACH if !active(world, step, sub) => IDLE,
        APPROACH if repoint(world, step, sub) => REPOINT,
        APPROACH => APPROACH,
        MARCH if reached(world, step.now, sub, true) => DISBAND,
        MARCH if threatened => FIGHT,
        MARCH => MARCH,
        ARRIVE if threatened => FIGHT,
        ARRIVE if sub.active && holds(sub.kind) => APPROACH,
        // Condition 3003 (0045e888): an active kind 7 with a target unit.
        ARRIVE if sub.active && sub.kind == KIND_TARGET && sub.target.is_some() => PURSUE,
        ARRIVE if !player_present(world, step, sub) => IDLE,
        ARRIVE => ARRIVE,
        // 6006: enemy fighters → 3000; 3004 (false) would re-enter; the re-test holds it,
        // failing → 0.
        PURSUE if threatened => FIGHT,
        PURSUE if active(world, step, sub) => PURSUE,
        _ => IDLE,
    };
    assert!(next != RETREAT, "the sea never falls back");
    assert!(STATES.contains(&next) || next == DISBAND, "a state the port runs");
    assert!(step.type_ == SEA, "the sea machine");
    next
}

/// State 1000 (land 004491dd, sea 0044ed11): a request left empty disbands (condition 1021:
/// `+0x188` set and its slot list empty, 0045e9a1); else condition 1000 (slot 4, 00459aad:
/// units, no request, or the request's filled share `+0x24` equal to 1.0) rallies. The share
/// is the count of units over the slots (`FUN_00484d5a`), so it is 1.0 when no slot
/// is open and one is filled, but for a count a load left too high ([`Head::surplus`]).
pub(super) fn gather(sub: &SubGroup) -> u16 {
    let empty = sub.requested && sub.slots.is_empty();
    let full = request_filled(&sub.view());
    let next = if empty {
        DISBAND
    } else if full {
        RALLY
    } else {
        GATHER
    };
    assert_eq!(sub.state, GATHER, "gathering");
    let open = sub.open_count();
    assert!(next != RALLY || sub.count() > 0 || open <= sub.surplus.into(), "a full request");
    next
}

/// An order a sub-group posts to its group (`EECPAGOrder`, its kind at `+0x2c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Posted {
    /// Kind 1: the sub-group is removed ([`remove_sub`]).
    Remove,
    /// Kind 2 alone: a split (the sea's parting, land's shedding).
    Split,
    /// Slot 91's switch: kind 2, the drawn split, then kind 7.
    Switch,
}

impl Posted {
    /// The order as a save has it, and back.
    fn word(self) -> u32 {
        let word = match self {
            Posted::Remove => 0,
            Posted::Split => 1,
            Posted::Switch => 2,
        };
        assert!(word < 3, "one of three");
        assert!(u8::try_from(word).ok().and_then(Posted::of) == Some(self), "the same back");
        word
    }

    fn of(byte: u8) -> Option<Posted> {
        let order = match byte {
            0 => Some(Posted::Remove),
            1 => Some(Posted::Split),
            2 => Some(Posted::Switch),
            _ => None,
        };
        assert!(order.is_some() || byte > 2, "every order known");
        assert!(order.is_none() || byte <= 2, "no other");
        order
    }
}

/// The order of kind 1 (`RemoveSubGroup` 00455790): the sub-group at place `at` of group `slot`,
/// in whatever state, leaves the group's vector, disbands (slot 26, 0045b4fb: its units handed
/// back, [`Released::hand_back`]; the air's first empties its airplanes' goals, 0044265a), then
/// shuts down (slot 12, 0045a1b0), which lets its partner go (land's `ReleaseTransport` 00447079,
/// the transports' `ReleaseCarrier` 00450c80) and cancels the route query it still waited for.
pub(super) fn remove_sub(world: &mut World<'_>, step: &mut Step, (slot, at): (usize, usize)) {
    let player = step.player;
    let mut sub = world.groups.sub((player, slot, at));
    assert!(sub.occupied(), "one still there");
    let partner = usize::from(sub.partner).checked_sub(1).map(|place| (player, slot, place));
    if let Some(other) = partner.filter(|p| usize::from(world.groups.view(*p).partner) == at + 1) {
        world.groups.edit(other, |other| {
            if other.carrier == 0 {
                release_transport(other);
            }
            other.partner = 0;
        });
    }
    world.groups.remove((player, slot, at));
    let type_ = type_of(at, sub.carrier);
    if type_ == AIR {
        super::air_orders::disband(world, &sub);
    }
    // A request it still holds closes its open slots first, their units' orders cancelled
    // (0045b534, `CloseUnfilledSlots` 0048199a).
    if let Some(manager) = step.manager.as_mut().filter(|_| sub.requested) {
        manager.computers.close_open_slots(manager.computer, world, &sub);
    }
    Released::of(sub.view()).hand_back(world, (player, step.area));
    super::land_route::release(world, &mut sub);
    assert!(sub.query == 0, "no search left behind");
}

/// Group `slot`'s orders in the order they were posted (`FUN_004562c0`): at each place, slot
/// 91's switch (kind 2, the drawn split, then kind 7, [`split`]) or a split alone (kind 2: the
/// sea's parting, land's shedding), or the removal (kind 1), which cancels what else the
/// sub-group posted (00455790).
fn run_posted(world: &mut World<'_>, step: &mut Step, slot: usize) {
    let player = step.player;
    // Running an order posts none but a removed sub-group's units' way out of an area group's.
    for _ in 0..2 * POSTED_MAX {
        let Some((at, order)) = world.groups.next_posted(player, slot) else { break };
        if !world.groups.view((player, slot, at)).occupied() {
            continue;
        }
        step.enemy = task_enemy(world, (player, slot, at));
        if order == Posted::Remove {
            remove_sub(world, step, (slot, at));
            world.groups.cancel_posted((player, slot, at));
            continue;
        }
        if order == Posted::Switch {
            let mut sub = world.groups.sub((player, slot, at));
            let made = split(world, player, &mut sub);
            world.groups.put((player, slot, at), &sub);
            if let Some(made) = made {
                settle(world, (step.player, slot), made);
            }
            continue;
        }
        let carrier = world.groups.view((player, slot, at)).carrier;
        if type_of(at, carrier) == SEA {
            super::sea_split::part(world, step, at);
        } else {
            super::landing::shed(world, step, at);
        }
    }
    assert!(slot < GROUPS_MAX, "a group");
    assert!(world.groups.posted(player, slot).next().is_none(), "every order run");
}

/// The movement type of the sub-group at place `at` of a group, `carrier` its transport type.
pub(super) fn type_of(at: usize, carrier: u8) -> usize {
    let type_ = match carrier {
        0 => type_at(at),
        super::transport_group::BY_SEA => SEA,
        _ => AIR,
    };
    assert!((carrier != 0) == is_ferry(at) || carrier == 0, "transports in their places");
    assert!(type_ < MOVEMENTS, "a movement type");
    type_
}

impl store::Groups {
    /// The places taken in the order of the group's vector: those made with the group in the order
    /// of their types (`FUN_00454c70`: the sea's transports 3 and the air's 4 between the air's and
    /// the helicopters'), then those pushed to its back, oldest first. An area group's sub-groups
    /// are each pushed as its first unit comes (`FUN_00453e10`).
    pub(super) fn vector(&self, player: u8, slot: usize) -> ([usize; store::KEPT_MAX], usize) {
        let mut order = [0usize; store::KEPT_MAX];
        // By the number, the rank and the place.
        let mut keys = [(0u16, 0u8, 0u16); store::KEPT_MAX];
        let mut count = 0usize;
        // The free places are most of them, and nothing stands there to look at.
        for at in self.group(player, slot).places.iter() {
            let sub = self.view((player, slot, at));
            if sub.occupied() {
                let rank = match at {
                    LAND => 0,
                    SEA => 1,
                    AIR => 2,
                    _ if is_ferry(at) => 3,
                    HELICOPTER => 4,
                    SUBMARINE => 5,
                    _ => 6,
                };
                keys[count] = (sub.ordinal, rank, u16::try_from(at).expect("a place"));
                count += 1;
            }
        }
        keys[..count].sort_unstable();
        for (at, (_, _, place)) in order.iter_mut().zip(&keys[..count]) {
            *at = usize::from(*place);
        }
        assert!(count <= store::KEPT_MAX, "each sub-group once");
        assert!(self.group(player, slot).mission.is_some() || count == 0, "a group's");
        (order, count)
    }

    /// Whether any sub-group of group `slot` stands in its vector.
    pub(super) fn stands(&self, player: u8, slot: usize) -> bool {
        let mut taken = self.group(player, slot).places.iter();
        let stands = taken.any(|at| self.view((player, slot, at)).occupied());
        assert!(slot < GROUPS_MAX, "a slot");
        assert!(!stands || self.group(player, slot).mission.is_some(), "a group's");
        stands
    }

    /// Pushes `sub` to the back of the vector of `player`'s group `slot`, at place `at`, which is
    /// free: the others keep their order, numbered afresh from 1 so the numbers never run out, and
    /// it comes after them.
    pub(super) fn push(&mut self, (player, slot, at): At, mut sub: SubGroup) {
        assert!(!self.view((player, slot, at)).occupied(), "a free place");
        self.remove((player, slot, at));
        let (order, count) = self.vector(player, slot);
        for (rank, place) in order[..count].iter().enumerate() {
            let head = self.head_mut((player, slot, *place)).expect("an occupied place");
            head.ordinal = u16::try_from(rank + 1).expect("a few places");
        }
        sub.ordinal = u16::try_from(count + 1).expect("a few places");
        self.put((player, slot, at), &sub);
        assert!(count < store::KEPT_MAX, "room for it");
        assert!(!sub.occupied() || self.vector(player, slot).0[count] == at, "at the back");
    }
}

/// Whether `at` is a place for a fighting sub-group pushed to the back of the group's vector.
pub(super) fn is_split(at: usize) -> bool {
    assert!(at < SUBS, "a place in the group");
    let split = (SPLIT..FERRIES).contains(&at) || at >= MORE;
    assert!(!split || !OWN.contains(&at), "no type's own");
    split
}

/// Whether `at` is a place of a transports' sub-group (types 3 and 4).
pub(super) fn is_ferry(at: usize) -> bool {
    assert!(at < SUBS, "a place in the group");
    (FERRIES..MORE).contains(&at)
}

/// Whether `at` is a place of a helicopters' sub-group (type 5), whose machine the Anti Matter
/// Storms' (8) share, or of a submarines' (type 6).
pub(super) fn is_helicopter(at: usize) -> bool {
    assert!(at < SUBS, "a place in the group");
    at == HELICOPTER
        || (HELICOPTER_SPLIT..SUBMARINE_SPLIT).contains(&at)
        || (MORE_HELICOPTERS..MORE_SUBMARINES).contains(&at)
        || at >= MORE_ANTI_MATTER
}

pub(super) fn is_submarine(at: usize) -> bool {
    assert!(at < SUBS, "a place in the group");
    at == SUBMARINE
        || (SUBMARINE_SPLIT..FERRIES).contains(&at)
        || (MORE_SUBMARINES..MORE_HURRICANES).contains(&at)
}

/// Whether `at` is the place of a hurricanes' sub-group (type 7) or an Anti Matter Storms' (8).
pub(super) fn is_storm(at: usize) -> bool {
    assert!(at < SUBS, "a place in the group");
    let storm = at == HURRICANE || at == STORM || at >= MORE_HURRICANES;
    assert!(!storm || is_split(at), "in the ranges of pushed places");
    storm
}

/// The own place of the type of the fighting sub-group at `at`: a pushed one's is its type's.
pub(super) fn own_place(at: usize) -> usize {
    let own = match at {
        HURRICANE | MORE_HURRICANES..MORE_ANTI_MATTER => HURRICANE,
        STORM | MORE_ANTI_MATTER.. => STORM,
        _ if is_helicopter(at) => HELICOPTER,
        _ if is_submarine(at) => SUBMARINE,
        _ => type_at(at),
    };
    assert!(OWN.contains(&own) || is_storm(own), "a type's own place");
    assert!(is_split(at) || is_ferry(at) || own == at, "its own is itself");
    own
}

/// The places of type `type_`'s sub-groups, in the order they are taken: its own, then those
/// pushed ones take, those past a byte last; the transports' (3 and 4) share theirs.
pub(super) fn places_of(type_: u8) -> impl Iterator<Item = usize> + Clone {
    let (pushed, more) = match type_ {
        0 => (SPLIT..SEA_SPLIT, MORE..MORE_SEA),
        1 => (SEA_SPLIT..HURRICANE, MORE_SEA..MORE_AIR),
        2 => (AIR_SPLIT..HELICOPTER_SPLIT, MORE_AIR..MORE_HELICOPTERS),
        3 | 4 => (FERRIES..MORE, 0..0),
        5 => (HELICOPTER_SPLIT..STORM, MORE_HELICOPTERS..MORE_SUBMARINES),
        6 => (SUBMARINE_SPLIT..FERRIES, MORE_SUBMARINES..MORE_HURRICANES),
        7 => (0..0, MORE_HURRICANES..MORE_ANTI_MATTER),
        8 => (0..0, MORE_ANTI_MATTER..SUBS),
        _ => (0..0, 0..0),
    };
    assert!(more.end <= SUBS, "places in the group");
    assert!(pushed.is_empty() || pushed.start >= SPLIT, "behind the types' own");
    place_of(type_).into_iter().chain(pushed).chain(more)
}

/// The movement type of the fighting sub-group at place `at` of a group, whose machine it runs:
/// its own, land for the helicopters, the sea for the submarines.
pub(super) fn type_at(at: usize) -> usize {
    let type_ = match at {
        LAND | HELICOPTER | SPLIT..SEA_SPLIT | HELICOPTER_SPLIT..SUBMARINE_SPLIT => LAND,
        MORE..MORE_SEA | MORE_HELICOPTERS..MORE_SUBMARINES | MORE_ANTI_MATTER.. => LAND,
        AIR | AIR_SPLIT..HELICOPTER_SPLIT | MORE_AIR..MORE_HELICOPTERS => AIR,
        // A transport's is its carrier's ([`type_of`]); asked by place alone, not land.
        _ => SEA,
    };
    assert!(at < SUBS, "a place in the group");
    assert!(type_ < MOVEMENTS, "a movement type");
    type_
}

/// The place of a sub-group of type `type_` (`GetSubGroupKindForClass_00455986`,
/// [`super::claim::sub_group_type`]): `None` for the transports (3 and 4), whose units the port
/// keeps in the land sub-group they carry.
pub(super) fn place_of(type_: u8) -> Option<usize> {
    let place = match type_ {
        0 => Some(LAND),
        1 => Some(SEA),
        2 => Some(AIR),
        5 => Some(HELICOPTER),
        6 => Some(SUBMARINE),
        7 => Some(HURRICANE),
        8 => Some(STORM),
        _ => None,
    };
    assert!(place.is_none_or(|p| own_place(p) == p), "a split is made, not joined");
    assert!(place.is_some() || type_ > 2, "the three movement types have places");
    place
}

/// Slot 91 (`0045ccc3`) for land, condition 1020's test; a helicopter sub-group's answers no
/// (00651420). Gated on no split yet (`+0x1c8`), more
/// than two units, a mode other than 10 and the group's area (`+0x68`) clear. The units are
/// clustered (`FUN_005f70a3(units, out, 0, 0)`), which with any unit yields a cluster, so one
/// fraction is drawn: at most 0.35, or 0.65 above easy, switches to mode 9 and posts the group
/// orders of kinds 2 (the split) and 7 (`SetState(0)`).
fn switch_formation(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) -> bool {
    let kept = sub.members.len() <= 2 || step.area != 0;
    if is_helicopter(step.at) || kept || sub.formation == FORMATION_TRIED || sub.splits != 0 {
        return false;
    }
    let drawn = world.random_quotient();
    let bound = if step.above_easy { 0.65f32 } else { 0.35 };
    let switched = drawn <= bound;
    if switched {
        sub.formation = FORMATION_CLUSTERS;
        world.groups.post((step.player, step.slot, step.at), Posted::Switch);
    }
    assert!(step.type_ == LAND, "only land tests 1020 in its rally");
    assert!(!switched || sub.count() > 2, "more than two units");
    switched
}

/// The base's slot 37 (0045bfc9): whoever leaves a sub-group of two or more. The coin `U(0, 2)`
/// is drawn first and, in mode 9, the units are clustered again from the last
/// (`FUN_005f70a3(units, out, 0, 0)`: by allowance, wherever they stand), a cluster of two or
/// more drawn (`FUN_004605b6`); in any other mode the port gives, those of the first half of the
/// members outside every container, from its last.
pub(super) fn drawn_half(
    world: &mut World<'_>,
    player: u8,
    sub: &SubGroup,
) -> ([u32; MEMBERS_MAX], usize) {
    let _coin = world.random_integer(0, 2);
    let mut ids = [0u32; MEMBERS_MAX];
    let mut taken = 0;
    let members = &sub.members[..];
    if sub.formation != FORMATION_CLUSTERS {
        for member in members[..members.len() / 2].iter().rev() {
            if world.unit(member.id).is_some_and(|u| !super::landing::contained(u)) {
                ids[taken] = member.id;
                taken += 1;
            }
        }
        assert!(taken <= members.len() / 2, "half at most");
        return (ids, taken);
    }
    let mut indices = [0u32; MEMBERS_MAX];
    let mut count = 0;
    for member in members {
        if let Some(index) = world.index_of(member.id) {
            indices[count] = index;
            count += 1;
        }
    }
    // The clusters are made of as many units as one order moves **[port]**: more than one
    // player's share of the largest population that eight play with.
    let most = crate::group_move::MEMBERS_MAX;
    assert!(count <= most, "a sub-group of {count} units of player {player} to split: {most} fit");
    let (of, clusters) = world.clusters_by_allowance(&indices[..count]);
    if clusters < 2 {
        return (ids, 0);
    }
    let last = u32::try_from(clusters - 1).expect("a bounded group");
    let chosen = u16::try_from(world.random_integer(0, last)).expect("a drawn cluster");
    for (index, cluster) in indices[..count].iter().zip(&of[..count]) {
        if *cluster == chosen {
            ids[taken] = world.units()[crate::map::index(*index)].id;
            taken += 1;
        }
    }
    assert!(taken > 0 && taken < count, "a cluster of some but not all");
    (ids, taken)
}

/// Land's 1001 (00447b87) after the base's: whether the order of kind 2 is posted, the members
/// outside every container standing on more than one area (slot 29, `BucketUnitsByArea`
/// 0045b826 with 1): one a Time Warp has taken stands on none, which is an area apart
/// (`GetUnitTileAreaId_0041e111`). The helicopters' 1001 (0044658c) posts nothing.
pub(super) fn on_several_areas(world: &World<'_>, sub: &SubGroup) -> bool {
    let members = sub.members.iter().filter_map(|m| world.unit(m.id));
    let outside = members.filter(|u| !super::landing::contained(u));
    let mut areas = outside.map(|u| own_area(world, u));
    let first = areas.next();
    let several = areas.any(|area| Some(area) != first);
    assert!(!several || sub.count() > 1, "two members");
    several
}

/// Pushes a split-off land sub-group to the back of group `slot` of `player`. A group with every
/// place taken stops the game **[port: the original has no bound]**.
pub(super) fn settle(world: &mut World<'_>, (player, slot): (u8, usize), mut made: SubGroup) {
    assert!(made.count() > 0, "somebody left");
    assert!(made.carrier == 0, "a fighting sub-group");
    made.id = world.personnel[usize::from(player)].next_sub_group();
    let mut places = places_of(0).skip(1).map(|at| (player, slot, at));
    let at = places.find(|at| !world.groups.view(*at).occupied());
    world.groups.push(at.expect("room for every sub-group of a type"), made);
}

/// The group's order of kind 2 (`FUN_00456e92`) and then of kind 7, run after its sub-groups'
/// updates. With fewer than two units the task turns inactive. Otherwise land's slot 37
/// (00447c73: no ships attached, mode not 11, so the base 0045bfc9, [`drawn_half`]) in mode 9
/// lists a drawn cluster, whose units split off into a new land sub-group ([`split_off`]), which is
/// returned for the back of the group. Kind 7 sets state 0, where the sub-group already stands.
fn split(world: &mut World<'_>, player: u8, sub: &mut SubGroup) -> Option<SubGroup> {
    let mut made = None;
    if sub.count() < 2 {
        sub.active = false;
    } else {
        let (ids, count) = drawn_half(world, player, sub);
        if count > 0 {
            made = Some(split_off(world, sub, &ids[..count]));
        }
    }
    sub.state = IDLE;
    assert!(sub.formation == FORMATION_CLUSTERS, "mode 9 asked for the split");
    assert!(made.as_ref().is_none_or(|m| m.count() > 0), "a split holds units");
    assert!(made.as_ref().is_none_or(|m| m.splits == sub.splits), "one more split on both");
    made
}

/// The new land sub-group of a split (`FUN_00446ad5`, then `CopySettingsTo` 00447724 from
/// `sub`, then `RemoveUnits` 0045d927 on `sub`) holding `ids`, the drawn cluster's units in
/// the walk's order. Copied: the task (kind, mode, active, location, target), the points
/// (`+0xcc`, `+0xe4`: the leg and the march point), the aggressiveness `+0x19c`, the post
/// `+0x1d8` and the rally's deadline `+0x1c4`; zeroed by the copy or left as constructed: the
/// state (0), the timers `+0x1a4`, `+0x1a8`, `+0x1bc` (so it updates at the group's next
/// update), the request `+0x188`, the formation mode `+0x1cc`, the route and the ships. The
/// split count `+0x1c8` is raised on `sub` and copied; with ships attached to `sub` the new
/// task is inactive. The units become members from the list's last (`FUN_00455331`, whose
/// record's constructor 00461551 draws the personality, `RandomizePersonality` 00463340) and
/// leave `sub` from the list's last, the rest keeping their order. Slot 96 on both then runs
/// slot 81 only for a point off the map, which a rallied sub-group's is not, and slot 83's
/// marks; its other slots (19, 20, 102, 103) are caches the port reads from the members
/// when asked.
pub(super) fn split_off(world: &mut World<'_>, sub: &mut SubGroup, ids: &[u32]) -> SubGroup {
    sub.splits = sub.splits.saturating_add(1);
    let mut made = SubGroup::from(Head {
        kind: sub.kind,
        mode: sub.mode,
        active: sub.active && sub.partner == 0,
        point: sub.point,
        point_object: sub.point_object,
        location: sub.location,
        object: sub.object,
        target: sub.target,
        gone: sub.gone,
        enemy: sub.enemy,
        rally_ms: sub.rally_ms,
        leg: sub.leg,
        aggressiveness: sub.aggressiveness,
        post: sub.post,
        splits: sub.splits,
        // The position's cache (`+0x178`, `+0x17c`) and the box (`+0x74..+0x80`) are copied,
        // the expiry `+0x1c0` zeroed (`CopySettingsTo` 0045b382), so the new sub-group's first
        // unforced position recomputes.
        cached: sub.cached,
        low: sub.low,
        high: sub.high,
        // Copied with its records' bytes (00447984, 0045b407).
        standby: sub.standby,
        // Land's copy (00447724): the crossing's far point and landing, with no transport.
        far: sub.far,
        landing: sub.landing,
        ..Head::EMPTY
    });
    for id in ids.iter().rev() {
        let mut member = Member { id: *id, standby: sub.standby, ..Member::default() };
        if let Some(unit) = world.unit(*id).copied() {
            super::claim::draw_personality(world, &unit, &mut member);
        }
        made.members.push(member);
    }
    // Slot 83 on the new sub-group (`CopySettingsTo` 0045b231, land's 00447724), then its slot 96.
    super::member_order::sort_again(world, &mut made, 2);
    let before = sub.members.len();
    // Each listed unit, from the last, loses its first record alone (0045d927): a unit pooled
    // twice (`computer::personnel`) is twice a member, and its other record stays.
    for id in ids.iter().rev() {
        if let Some(at) = sub.members.iter().position(|m| m.id == *id) {
            sub.members.remove(at);
        }
    }
    // `RemoveUnits` ends in slot 96, and the copy runs it again, on those left.
    super::member_order::sort_again(world, sub, 2);
    assert_eq!(made.members.len(), ids.len(), "every unit of the cluster");
    assert_eq!(sub.members.len() + ids.len(), before, "moved, not lost");
    made
}

/// Condition 1001 (slot 3, 00459add): every unit has arrived ([`has_arrived`]), or the rally's
/// deadline has passed.
fn arrived(world: &World<'_>, step: &Step, sub: &SubGroup) -> bool {
    let mut count = 0u32;
    let sector = super::sectors::sector_of(world, sub.point);
    for member in &sub.members {
        let Some(unit) = world.unit(member.id) else { continue };
        count += u32::from(has_arrived(world, sector, unit));
    }
    let all = count == sub.count() || step.now > sub.rally_ms;
    assert!(count <= sub.count(), "members only");
    assert!(all || sub.count() > 0, "nobody is all of nobody");
    all
}

/// Whether a rallying unit has arrived (00459b1b to 00459b51): in the rally point's `sector`
/// (`FUN_004612ce` against `FUN_00425fd4`, `sectors::sector_of`; off the grid both are none and
/// equal, and a unit off the map, its tile -10000, is in none), at action 5000, or with fewer
/// than 11 waypoints left. A unit on a long path of any other kind, such as one chasing an enemy,
/// has not, though no order moves it.
fn has_arrived(world: &World<'_>, sector: Option<(u32, u32)>, unit: &crate::units::Unit) -> bool {
    let own = if unit.held { None } else { super::sectors::sector_of(world, tile_of(unit)) };
    let near = own == sector;
    let idle = unit.action == crate::behavior::action::IDLE;
    let arrived = near || idle || recorded_waypoints(unit) < ARRIVED_WAYPOINTS;
    assert!(arrived || unit.waypoints_left() > 0, "a path ahead");
    assert!(arrived || unit.action != crate::behavior::action::IDLE, "on its way");
    arrived
}

/// State 1001's entry (`EnterState1001`, 0045bd56, then slot 81, 0045ad9b): the request's units
/// join from its back (the at-hand units in the order they were given) and the request is
/// released, each member drawing its personality; the rally point is the sub-group's position
/// (with the map's corner or off the map, the first unit's tile), every available unit moves to
/// it, and the deadline is 30 s on. The point becomes the sub-group's point (`+0xe8`), the point
/// it later marches on (`notes/computer_players.md` 5.2.3).
fn rally(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    join_request(world, sub);
    sub.point = rally_point(world, step.now, sub);
    move_all(world, step, sub, sub.point);
    // Slot 96 comes after the orders (0045be47).
    super::member_order::sort_again(world, sub, 1);
    super::land_route::renew_mask(world, sub);
    sub.rally_ms = step.now.saturating_add(RALLY_MS);
    assert!(!sub.requested && sub.slots.is_empty(), "the request released");
    assert!(sub.rally_ms >= step.now, "a deadline ahead");
}

/// Slot 85: the request's units become members, from its last slot to its first
/// ([`SubGroup::earlier`]), and the request is released.
pub(super) fn join_request(world: &mut World<'_>, sub: &mut SubGroup) {
    let slots = core::mem::take(&mut sub.slots);
    for id in slots.iter().rev().map(|s| s.unit).filter(|id| *id != 0) {
        let mut member = Member { id, ..Member::default() };
        // Its slot of the request released (00482028), its area group lets it go.
        if let Some(owner) = world.unit(id).map(|u| u.owner).filter(|o| *o != 0) {
            leave_area(world, owner, id);
        }
        // Each record made (`FUN_00455331`) runs its slot 18, `RandomizePersonality`.
        if let Some(unit) = world.unit(id).copied() {
            super::claim::draw_personality(world, &unit, &mut member);
        }
        sub.members.push(member);
    }
    // The request is released (`FUN_00482908`) with any slot still open: it is erased from the
    // personnel's list and gives back the units it holds (`FUN_00481857`), none by now; the
    // units ordered for its open slots stay ordered, and are pooled as they come.
    (sub.requested, sub.emptied, sub.surplus) = (false, Emptied::Unfilled, 0);
    (sub.home, sub.asked_area, sub.asked_at) = (0, 0, (0, 0));
    // Slot 83 before slot 81 (0045bd56): the members in priority order.
    super::member_order::sort(world, sub);
    assert!(!sub.requested && sub.slots.is_empty(), "the request released");
}

/// Slot 81's point (`GatherAtPosition` 0045ad9b, disassembled 2026-12-03): the sub-group's
/// position (slot 16 unforced, 0045ade3: the member nearest its box's centre, or the cache), its
/// whole tiles; on the map's corner or off it, the first unit's tile, or that of its container
/// (`+0x1d8`, 0045ae4c), as each keeps it (`+0x1c`). The -10000 of a unit a Time Warp has taken is
/// the place it left here **[port]**.
pub(super) fn rally_point(world: &World<'_>, now: u32, sub: &mut SubGroup) -> (u16, u16) {
    let centre = position(world, now, sub, false);
    let on_map = world.map().tile(u32::from(centre.0), u32::from(centre.1)).is_some();
    let first = sub.members.iter().find_map(|m| world.unit(m.id));
    let point = match first {
        Some(unit) if !on_map || centre == (0, 0) => standing_tile(world, unit),
        _ => centre,
    };
    assert!(sub.count() > 0 || point == centre, "the position without members");
    point
}

/// The mission's dispatch (`virtual_110`, 0045edf6): kind 1 holds its location (6002) when
/// slot 106 (`CanDispatchKind1`, 0045e4f9) allows it: an active task, not fighting, no route
/// query pending ([`awaits_route`]), no legs left (`+0x70`), and either within eight tiles of
/// the location and not holding already, or waiting for a transport (2004) wherever it stands;
/// kind 8 marches while active; kind 2 arrives by slot 105 (0045e25a, land's 0044c4e9), with the
/// same test of the query; kinds 7 and 12 go after their target (6006) when slot 108
/// (`IsFarFromTaskTarget`, 0045e59c) finds it moved off the location. Slot 108 has the query's
/// test the other way round (0045e5cb: it leaves with no when `FUN_0044e57e` says yes), so it
/// passes only while a query that is done is still held: a sub-group with no route of its own,
/// as the air and the sea never have one, is not sent to 6006 from here however far its target
/// went.
fn dispatch(world: &World<'_>, step: &Step, sub: &mut SubGroup) -> Option<u16> {
    let kind = sub.kind;
    let state = match kind {
        kind if holds(kind)
            && sub.active
            && sub.state != FIGHT
            && sub.legs == 0
            && !awaits_route(sub) =>
        {
            let near =
                tiles_squared(position(world, step.now, sub, false), sub.location) <= REACH_SQUARED;
            let holds = if near { sub.state != APPROACH } else { sub.state == FERRY };
            holds.then_some(APPROACH)
        }
        KIND_ATTACK if sub.active => Some(MARCH),
        // Kinds 7 and 12 (slot 108): a done query still held, no legs left and the target
        // moved off the location.
        kind if pursues(kind)
            && sub.active
            && super::land_route::done(sub)
            && sub.legs == 0
            && target_moved(world, sub) =>
        {
            Some(PURSUE)
        }
        // Kind 2 (slot 105): no query pending, no legs left and at the point, 10000.
        KIND_REGION
            if sub.active
                && !awaits_route(sub)
                && sub.legs == 0
                && at_location(world, step, sub) =>
        {
            Some(ARRIVE)
        }
        _ => None,
    };
    assert!(state.is_none() || sub.active, "only an active task dispatches");
    assert!(state != Some(MARCH) || sub.kind == KIND_ATTACK, "attacks march");
    assert!(state != Some(APPROACH) || holds(sub.kind), "defences hold");
    assert!(state != Some(PURSUE) || pursues(sub.kind), "pursuits pursue");
    state
}

/// Whether a route query is asked and not done (`+0x194` set and its `+0x4c` not:
/// `FUN_0044e57e` answers yes, as it does with none asked). A query a load lost counts as none.
fn awaits_route(sub: &SubGroup) -> bool {
    let waits = !super::land_route::missing(sub) && !super::land_route::done(sub);
    assert!(!waits || sub.query != 0, "a query waited for");
    assert!(!waits || !sub.done, "not done yet");
    waits
}

/// Slot 108's test past the task and the query (`IsFarFromTaskTarget` 0045e59c, read in the disassembly):
/// the target's tile (`+0x1c`, `+0x20`, read raw: -10000 for a unit off the map, the port's
/// `task_target::OFF_MAP`, and (0, 0) for none) is (0, 0), or lies eight tiles or more from the task's location (the squared
/// distance at least 0x40). A target placed on the location at the hand-over is not far until
/// it moves.
fn target_moved(world: &World<'_>, sub: &SubGroup) -> bool {
    let Some(tile) = super::task_target::aimed(world, sub).map(|aimed| aimed.tile) else {
        return true;
    };
    let moved = tile == (0, 0) || tiles_squared(sub.location, tile) >= REACH_SQUARED;
    assert!(sub.target.is_some(), "a unit to be at");
    assert!(moved || tiles_squared(sub.location, tile) < 64, "within eight tiles");
    moved
}

/// Condition 1002 (`virtual_77`, 0045f1a3): an active task re-tests itself by kind; a
/// defence's test (`virtual_115`, 0045f4f5), once it stands at its location and its wait is
/// over, draws: at or under 0.5, or in a mode other than 0 and 1, it stays active and waits
/// again U(10, 120) s.
pub(super) fn active(world: &mut World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    if sub.active && sub.kind == KIND_REGION {
        // Kind 2's test is slot 113: the base's (0045f234), which land keeps, or the air's and
        // the sea's (00443d3b), the task player still present at the location.
        sub.active = if step.type_ == LAND {
            region_holds(world, step.now, sub)
        } else {
            player_present(world, step, sub)
        };
        return sub.active;
    }
    if sub.active && pursues(sub.kind) {
        sub.active = target_lives(world, step, sub);
        return sub.active;
    }
    if !sub.active || !holds(sub.kind) {
        return sub.active;
    }
    let own = step.type_ == AIR || step.type_ == SEA;
    // Land's (0045f4f5) first ends a task whose location names an object that is gone
    // (`+0x10c`, `FUN_004111f6`); the sea's and the air's own tests do not look.
    let named = sub.object != LocationObject::None;
    if !own && named && !super::location_object::stands(world, sub.object) {
        sub.active = false;
        return false;
    }
    // Land's then wants the sub-group there: slot 51 on the location (0045c821), its
    // sub-sector or within eight tiles.
    let there = own || {
        let tile = sub.location;
        stands_at(world, step.now, (sub, false), tile)
    };
    if there {
        sub.active = defence_holds(world, step, sub);
    }
    assert!(!sub.active || sub.wait_ms >= step.now || !there, "a fresh wait");
    assert!(sub.mode <= 3, "a mode a task takes");
    assert!(holds(sub.kind), "a defence");
    sub.active
}

/// Slot 117, the re-test of kinds 7 and 12, read in the disassembly: the base's (0045f6f5,
/// which land and air keep) holds while the target unit (`+0x118`) has hit points (`+0x3c`
/// above 0); the sea's (0044f403) also wants mode 3, or else the retarget wait (`+0x1b4`)
/// passed (`setb`: the wait below the time).
fn target_lives(world: &World<'_>, step: &Step, sub: &SubGroup) -> bool {
    let lives = super::task_target::aimed(world, sub).is_some_and(|aimed| aimed.lives);
    let holds = lives && (step.type_ != SEA || sub.mode == 3 || sub.retarget_ms < step.now);
    assert!(pursues(sub.kind), "a pursuit's test");
    assert!(!holds || sub.target.is_some(), "a target to live");
    holds
}

/// Slot 40 (`GetUnitsCenter` 0045c4fe): the middle of the box of the members' tiles
/// (`ComputeUnitListBounds_0062c8a6`), truncated; (0, 0) with no member. A member off the map
/// keeps the tile -10000 (`+0x1c`), which the box takes as it is.
fn units_centre(world: &World<'_>, sub: &SubGroup) -> (i32, i32) {
    let mut bounds: Option<[i32; 4]> = None;
    for member in &sub.members {
        let Some(unit) = world.unit(member.id) else { continue };
        let (x, y) = if unit.held {
            (OFF_MAP, OFF_MAP)
        } else {
            let (x, y) = unit.tile();
            (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"))
        };
        let [left, top, right, bottom] = bounds.unwrap_or([x, y, x, y]);
        bounds = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
    }
    let [left, top, right, bottom] = bounds.unwrap_or_default();
    let middle = ((left + right) / 2, (top + bottom) / 2);
    assert!(middle.0 >= left && middle.0 <= right, "inside the box");
    assert!(middle.1 >= top && middle.1 <= bottom, "inside the box");
    middle
}

/// Condition 3010 (`virtual_55`, 0045c9ce): an active task re-points when its target unit has
/// drifted ten tiles from the sub-group, or, without one, in mode 2 once its wait is over.
fn repoint(world: &World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    if !sub.active {
        return false;
    }
    let due = match super::task_target::aimed(world, sub) {
        Some(target) => {
            // `UnitDistanceSquaredToTile_004446ae`: to the tile's corner, on the stack to the
            // comparison.
            let (x, y) = units_centre(world, sub);
            let dx = X87::load(target.place.0) - X87::load_double(f64::from(x));
            let dy = X87::load(target.place.1) - X87::load_double(f64::from(y));
            dx * dx + dy * dy > DRIFT_SQUARED
        }
        None => sub.mode == MODE_DEFEND && step.now > sub.wait_ms,
    };
    assert!(sub.active, "an active task");
    assert!(!due || sub.target.is_some() || sub.mode == MODE_DEFEND, "a reason to re-point");
    due
}

/// Condition 1003 (`virtual_51` on the point, 0045c821): the sub-group stands in the point's
/// sub-sector or within eight tiles of it, or where no sub-sector lies, or in a sub-sector
/// linked to the point's with every unit settled.
fn reached(world: &World<'_>, now: u32, sub: &mut SubGroup, sea: bool) -> bool {
    if sub.count() == 0 {
        // With no units the condition holds at once (0045e888).
        return true;
    }
    let point = sub.point;
    let near = stands_at(world, now, (sub, sea), point);
    assert!(sub.point == point, "the point stays");
    assert!(sub.count() > 0, "units to stand there");
    near
}

/// Slot 51 (0045c821) on `tile`: the units' position within eight tiles of it, or in its
/// sub-sector, or where no sub-sector lies; or, in another sub-sector and farther, one whose
/// neighbour list (`+0x30`, `PointerListContains` 0041e7c3) holds the tile's sub-sector, with
/// every unit settled (slot 48, [`settled`]).
///
/// The sea's (0044eb47) goes on where that says no: it stands at a point where no sub-sector
/// lies, and, within thirty tiles, at one its ships cannot enter (its sub-sector's kind not
/// among the first member's, slot 20's mask 0045ad2f), as on the land of a coast.
fn stands_at(
    world: &World<'_>,
    now: u32,
    (sub, sea): (&mut SubGroup, bool),
    tile: (u16, u16),
) -> bool {
    let (here, found) = locate(world, now, sub, false);
    if !found {
        return false;
    }
    let close = tiles_squared(here, tile) <= REACH_SQUARED;
    let near = close || {
        let there = super::sectors::sub_sector(world, here);
        let point = super::sectors::sub_sector(world, tile);
        let linked = || {
            let there = u16::try_from(there).ok().and_then(|t| world.graph.get(t));
            let point = u16::try_from(point).ok();
            there.zip(point).is_some_and(|(t, p)| t.neighbours().contains(&p))
        };
        if there == 0 || there == point {
            return true;
        }
        if linked() {
            return settled(world, sub);
        }
        sea && beyond_ships(world, sub, point, tiles_squared(here, tile))
    };
    assert!(close || here != tile, "a tile it stands on is close");
    near
}

/// The end of the sea's slot 51 (0044eb47) for a point in sub-sector `point` (0 for none),
/// `squared` tiles off and in no sub-sector beside the ships' own.
fn beyond_ships(world: &World<'_>, sub: &SubGroup, point: u32, squared: i64) -> bool {
    let place = u16::try_from(point).ok().filter(|p| *p != 0);
    let Some(place) = place.and_then(|p| world.graph.get(p)) else { return true };
    let lead = sub.members.iter().find_map(|m| world.unit(m.id));
    let enters = lead.is_none_or(|unit| {
        let gate_family = world.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
        let kinds = crate::routes::allowance(world.kind(unit.owner, unit.class), gate_family);
        kinds[usize::from(place.kind)]
    });
    assert!(squared > REACH_SQUARED, "far from it");
    assert!(sub.count() > 0 || lead.is_none(), "a lead among the units");
    !enters && squared <= SEA_REACH_SQUARED
}

/// Condition 1006 for land (`AreUnitsSettled`, slot 48, 0045c762): every member counts as
/// settled, which one does with fewer than seven waypoints ahead of it (`+0x8c`; three for one
/// whose top speed is above 13, `DAT_00827610`), or in Idle (5000) or an action from 9001 to
/// 9005. A unit inside something stands on no path, so it counts by its waypoints, and one made
/// anew this tick as the old unit does, which has none ([`recorded_waypoints`]).
fn settled(world: &World<'_>, sub: &SubGroup) -> bool {
    let ids = sub.members.iter().map(|m| m.id);
    let all = ids.filter_map(|id| world.unit(id)).all(|unit| {
        let few = if world.top_speed_of(unit) > SETTLED_SPEED { 3 } else { 7 };
        recorded_waypoints(unit) < few
            || unit.action == crate::behavior::action::IDLE
            || (9001..=9005).contains(&unit.action)
    });
    // Nobody is settled: the original's count of none equals the members' (0045c762).
    assert!(all || sub.count() > 0, "somebody under way");
    all
}

/// Condition 1023 (`IsFarFromHome`, slot 73, 0045e325, read in the disassembly): before the
/// player's first attack, not on hard, not in a deathmatch and not under the Ignore toggle
/// (`+0xf02`), a sub-group with members whose task is idle, or neither in mode 3 nor of kinds
/// 10 to 12, is far from home when no town of its player's or an ally's lies within six tiles
/// of it, a defeated ally's too, by the town `FindNearestOwnTown` finds (0055691a, the ally's
/// own here) and that town's nearest point; a point inside a town's hull is at home.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn far_from_home(world: &World<'_>, step: &Step, sub: &mut SubGroup) -> bool {
    let task = !sub.active || (sub.mode != 3 && ![10, 11, 12].contains(&sub.kind));
    let ignore = world.ai_toggles[usize::from(step.player)] & crate::world::AI_IGNORE != 0;
    let passes = step.attacked_once || step.hard || step.deathmatch || ignore;
    if passes || !task || sub.enemy_count == 0 {
        return false;
    }
    let here = position(world, step.now, sub, false);
    let here = (i32::from(here.0), i32::from(here.1));
    let mut players = [0u8; PLAYER_COUNT_MAX];
    let count = world.allies_of(step.player, &mut players);
    let mut near = false;
    for player in core::iter::once(step.player).chain(players[..count].iter().copied()) {
        let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
        let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
        let count = super::towns::towns_with_points(world, player, &mut towns, &mut points);
        let town = super::towns::nearest_own_town(&towns[..count], &points, here);
        near |= town.is_some_and(|(_, at)| rts_engine::points::squared(at, here) <= TOWN_SQUARED);
    }
    assert!(count < PLAYER_COUNT_MAX, "others only");
    assert!(!step.attacked_once, "only before the first attack");
    assert!(!step.hard, "never on hard");
    !near
}

/// A state's entry (`SetState`, base 0045e6d1 and land 00448f51).
pub(super) fn enter(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup, state: u16) {
    sub.state = state;
    if sub.carrier != 0 {
        super::transport_group::enter(world, step, sub, state);
        if super::transport_group::OWN.contains(&state) {
            return;
        }
    }
    match state {
        // Land checks condition 1023 on entering a fight and falls back at once.
        FIGHT if step.type_ == LAND && far_from_home(world, step, sub) => {
            enter(world, step, sub, RETREAT);
        }
        RALLY => {
            rally(world, step, sub);
            // The sea's (0044e878) posts an order of kind 2 for ships on several bodies.
            let splits = match step.type_ {
                SEA => super::sea_split::apart(world, sub),
                LAND => !is_helicopter(step.at) && on_several_areas(world, sub),
                _ => false,
            };
            if splits {
                world.groups.post((step.player, step.slot, step.at), Posted::Split);
            }
            // Land's, the sea's and the helicopters' own ends in slot 96 once more.
            if step.type_ != AIR {
                super::member_order::sort_again(world, sub, 1);
            }
        }
        // Slot 31 with 1 (0045bb4c): the orders of kinds 2 and 7.
        PARTING | REGROUP => world.groups.post((step.player, step.slot, step.at), Posted::Split),
        // Land's 0 (00448f51) first lets an attached transport go (slot 121,
        // `ReleaseTransport` 00447079); then, as the base's (0045e6d1), units and no active
        // task take an enemy region (`FUN_004564fb`).
        IDLE if step.type_ == LAND => {
            // Only with one: a split keeps what it was given of its first crossing.
            if sub.partner != 0 {
                release_transport(sub);
            }
            if !sub.active && sub.count() > 0 {
                region(world, step, sub);
                step.enemy = sub.enemy.unwrap_or_else(|| group_player(world, step));
            }
        }
        IDLE if !sub.active && sub.count() > 0 && step.type_ != AIR => {
            region(world, step, sub);
            step.enemy = sub.enemy.unwrap_or_else(|| group_player(world, step));
        }
        // The air's 0 (00442cf5): units and no active task take the post (`FUN_004564fb` →
        // `ChooseSubGroupPost_004543bc`); then slot 124 (00442b2b) takes a request in, so after
        // the post, and lets every unit's target go while the task is inactive. The air
        // transport's (0044525d) also keeps where they stand as its point (00442628).
        IDLE if step.type_ == AIR => {
            if !sub.active && sub.count() > 0 {
                air_post(world, step, sub);
                step.enemy = sub.enemy.unwrap_or_else(|| group_player(world, step));
            }
            let held = sub.requested;
            if held {
                reinforce(world, step.now, sub);
                if sub.carrier != 0 {
                    sub.point = position(world, step.now, sub, false);
                }
            }
            release_targets(world, sub, held);
        }
        HOLD => hold(world, step, sub),
        // The air's 1002 (slot 88, 00442c2a); the order that removes it is posted after its update.
        DISBAND if step.type_ == AIR => super::air_orders::send_home(world, step.player, sub),
        // The air's 10000 (slot 79, 00459c62).
        ARRIVE if step.type_ == AIR => move_if_not_adjacent(world, step, sub),
        ROUTE => plan_route(world, step, sub),
        NEXT_LEG => take_leg(sub),
        // Slot 92 (`ClampLocationToMap` 0045d347): the leg's point, the units in formation.
        LEG => {
            let placing = placing(step);
            step.orders += super::formation::face_leg(world, (step.player, step.now), sub, placing);
        }
        // 8000's entry scans at once (slot 36 with 1).
        BOARD if sub.count() > 0 => scan(world, step, sub),
        LOADING | ABOARD | SHEDDING => super::landing::enter(world, step, sub),
        // Slot 32 (0045bbb7) with 0: unless within ten tiles, slot 63 on the location.
        ARRIVE => {
            if tiles_squared(position(world, step.now, sub, false), sub.location) > 100 {
                move_to_location(world, step, sub);
            }
        }
        RETREAT => retreat(world, step, sub),
        APPROACH => approach(world, step, sub),
        MARCH => march(world, step, sub),
        PURSUE => pursue(world, step, sub),
        REPOINT => {
            refresh_location(world, step.now, sub);
            move_to_location(world, step, sub);
        }
        _ => {}
    }
    let passed = [RETREAT, ABOARD, CARRIED].contains(&sub.state);
    assert!(sub.state == state || passed, "the state entered");
    assert!(sub.state != FIGHT || step.type_ != LAND || !far_from_home(world, step, sub));
}

/// Slot 11 (`RefreshLocationFromObject` 0045a11d), state 6008's entry before the move: an
/// active task whose location names an object still standing takes a random point of it (slot
/// 8, its draws); on the map (`MapGetTileAtPoint` 0040dd00) the point becomes the location
/// and the wait `+0x1bc` now + `U(6000, 35000)`. A location naming nothing, as the answer to an
/// attack, draws nothing and keeps its wait ([`super::location_object`]).
fn refresh_location(world: &mut World<'_>, now: u32, sub: &mut SubGroup) {
    if !sub.active {
        return;
    }
    let Some(point) = super::location_object::random_point(world, sub.object) else { return };
    let Some(tile) = grid_tile(point, world.map().side()) else { return };
    sub.location = tile;
    let wait = world.random_integer(6000, 35_000);
    sub.wait_ms = now.saturating_add(wait);
    assert!(sub.object != LocationObject::None, "only a named object moves the location");
    assert!(sub.wait_ms >= now, "a fresh wait");
}

/// State 3004's entry (`RetreatToNearestTown`, slot 6, 00459de3, read in the disassembly, then
/// slot 14). The units' position (slot 16, flag 0) and the area record there
/// (`GetAreaRecordAtTile` 0041c537) are taken first; then the player's town by
/// `FindNearestOwnTown` (0055691a, [`super::towns::nearest_own_town`]), which goes into a map
/// by squared distance to the point it found unless the town's area holds the position
/// (`FUN_0040dd2e`: inside its hull and on one of its tiles). The loop over the ally list
/// (`player+0x888`) that follows calls `FindNearestOwnTown` again with ECX still the player's
/// own (00459f06..00459f1e), so it only re-adds the same town: **allies' towns are never
/// taken** (an original bug, kept). The map's first town's slot 8 (`EETown::GetRandomPoint`
/// 004a6da1, [`super::towns::random_point`]) gives a point; on the grid (`MapGetTile`
/// 004039ac) it becomes the task's location and the units move there (slot 63). With no
/// entry, or the point off the grid, the task turns inactive (`+0x12c`) and, when there is an
/// area record, the units move to its slot 8 (`EEAIArea::GetRandomPoint` 004115b4 over the
/// area's tiles) through a location built for the call, the task's own left as it was. The
/// listed enemies are forgotten. The air's slot 6 does nothing (`DoNothing_005248d4`); only
/// land enters 3004.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn retreat(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let here = position(world, step.now, sub, false);
    let record = world.area_at((u32::from(here.0), u32::from(here.1)));
    let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
    let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
    let count = super::towns::towns_with_points(world, step.player, &mut towns, &mut points);
    let position = (i32::from(here.0), i32::from(here.1));
    let entry = super::towns::nearest_own_town(&towns[..count], &points, position)
        .filter(|(t, _)| !super::towns::area_contains(&towns[*t], &points, position));
    let side = world.map().side();
    let mut moved = false;
    if let Some((t, _)) = entry {
        let point = super::towns::random_point(world, &towns[t], &points);
        // A cell the square holds outside the map's diamond has no tile either.
        if let Some(tile) = grid_tile(point, side).filter(|t| on_map(world, *t)) {
            sub.location = tile;
            sub.object = LocationObject::None;
            move_to_location(world, step, sub);
            moved = true;
        }
    }
    if !moved {
        sub.active = false;
        if record != 0 {
            let point = super::towns::area_random_point(world, record);
            let tile = grid_tile(point, side).expect("an area's tile is on the grid");
            move_to(world, step, sub, tile);
        }
    }
    (sub.enemies, sub.enemy_count) = ([0; ENEMIES_MAX], 0);
    (sub.structures, sub.structure_count) = ([0; ENEMIES_MAX], 0);
    assert!(sub.listed().is_empty(), "the lists cleared");
    assert_eq!(sub.state, RETREAT, "falling back");
    assert!(step.type_ == LAND, "only land falls back");
}

/// Whether the map has `tile` (`MapGetTile` 004039ac, `FUN_0040dd00`: the grid's cell, null
/// for the cells of the square outside the map's diamond).
pub(super) fn on_map(world: &World<'_>, tile: (u16, u16)) -> bool {
    let (x, y) = (u32::from(tile.0), u32::from(tile.1));
    let found = world.map().tile(x, y);
    assert!(found.is_none() || x < world.map().side(), "a tile of the square");
    assert!(found.is_none() || y < world.map().side(), "a tile of the square");
    found.is_some()
}

/// `point` as a tile's number when it lies on the square of `side` tiles.
fn grid_tile(point: (i32, i32), side: u32) -> Option<(u16, u16)> {
    let x = u32::try_from(point.0).ok().filter(|x| *x < side)?;
    let y = u32::try_from(point.1).ok().filter(|y| *y < side)?;
    let tile = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
    assert!(u32::from(tile.0) < side, "on the grid");
    assert!(u32::from(tile.1) < side, "on the grid");
    Some(tile)
}

/// State 6002's entry (`virtual_87`, 0045e672): a sub-group not beside its location moves
/// there and waits U(10, 120) s before it may re-point.
fn approach(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let beside = tiles_squared(position(world, step.now, sub, false), sub.location) <= 2;
    if !beside {
        // Slot 63 (`+0xfc`) on the location.
        move_to_location(world, step, sub);
        let wait = world.random_integer(10_000, 120_000);
        sub.wait_ms = step.now.saturating_add(wait);
    }
    assert!(beside || sub.wait_ms > step.now, "a wait drawn");
    assert_eq!(sub.state, APPROACH, "holding");
}

/// State 6006's entry (slot 100, `ArmRetargetWait` 0045ec4e, which land, sea and air keep):
/// the retarget wait `+0x1b4` = now + U(15, 70) s, drawn first; then, with a target, the task's
/// location becomes the target's tile, a building's its footprint's low corner, or its holder's
/// when it is inside one ([`standing_tile`]), or no tile at all for one off the map that nobody
/// holds; and when the location lies on the map (`FUN_0040dd00`) the units are sent there (slot
/// 63).
fn pursue(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    let wait = world.random_integer(RETARGET_MS.0, RETARGET_MS.1);
    sub.retarget_ms = step.now.saturating_add(wait);
    // The sea's target may be a projectile (`super::sea_post`), and one that is gone still says
    // where it was last (`super::task_target`).
    if let Some(aimed) = super::task_target::aimed(world, sub) {
        (sub.location, sub.object) = (aimed.stands, LocationObject::None);
        let off = aimed.stands == super::task_target::OFF_MAP;
        assert!(!off || !on_map(world, sub.location), "nobody goes off the map");
    }
    if on_map(world, sub.location) {
        move_to_location(world, step, sub);
    }
    assert!(sub.retarget_ms >= step.now, "a wait ahead");
    assert_eq!(sub.state, PURSUE, "pursuing");
}

/// State 6007's entry (`virtual_71`, 0045df96): every available unit marches on the point;
/// with no point, on the player's first town, and with no town nowhere.
fn march(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    march_to_point(world, step, sub);
    assert_eq!(sub.state, MARCH, "marching");
}

/// Slot 71 (0045df96, its last call read in the disassembly): with no point, nothing for a
/// sub-group with no member or a player with no town, else the point becomes the centre of the
/// first town of the player's list (`player+0x7d0`'s first, its `+0x44`, `+0x48`); then the
/// available units go to the point from the last ([`move_all`]), and the point is assigned to
/// the task's location (`Assign` 0047c8b7 of `+0xe4` into `+0x100`), the object it names with it
/// ([`Head::point_object`]).
pub(super) fn march_to_point(world: &mut World<'_>, step: &mut Step, sub: &mut SubGroup) {
    if sub.point == (0, 0) {
        if sub.count() == 0 {
            return;
        }
        let mut towns = [super::towns::Town::default(); super::towns::TOWNS_MAX];
        let count = super::towns::towns(world, step.player, &mut towns);
        let Some(first) = towns[..count].first() else { return };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
        let centre = (first.centre.0.max(0.0) as u16, first.centre.1.max(0.0) as u16);
        sub.point = centre;
    }
    move_all(world, step, sub, sub.point);
    (sub.location, sub.object) = (sub.point, sub.point_object);
    assert!(sub.location == sub.point, "the task's location is the point");
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Head, store::Groups};

    /// State 6006's entry for `sub`, for the target's own tests: the orders it gave.
    pub(in crate::computer) fn pursued(
        world: &mut crate::world::World<'_>,
        sub: &mut SubGroup,
    ) -> u32 {
        let mut step = step(super::LAND, 1000);
        sub.state = super::PURSUE;
        super::pursue(world, &mut step, sub);
        step.orders
    }
    extern crate std;
    use super::{
        APPROACH, Aggressiveness, FIGHT, Group, KIND_ATTACK, KIND_DEFEND, Member, Mission, Step,
        SubGroup, UNIT_ATTACK,
    };

    /// A disbanding sub-group's members go back to the pool in their own order (0045b4fb walks a
    /// list made from the back from its back): NeoEE took the first of two ships so handed back
    /// for the next landing (mixed game 314, tick 6,987).
    #[test]
    fn a_disbanding_group_hands_its_members_back_from_the_first() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let ids = [4.5, 6.5, 8.5].map(|x| world.spawn(1, 1, x, 5.5, None).unwrap());
        let mut sub = SubGroup::default();
        for id in ids {
            sub.members.push(Member { id, ..Member::default() });
        }
        super::Released::of(sub.view()).hand_back(&mut world, (1, 0));
        let pooled = world.personnel[1].entries();
        assert_eq!(pooled, ids.map(|id| (1, id)), "in the members' order");
        assert_eq!(world.take_from_personnel(1, 1), Some(ids[0]), "the first");
    }

    /// Of 22 equals two are gone, the 4th and the last: the last leaves first and the 21 left
    /// are sorted twice, six marked at each end, then the other and the 20 left are sorted
    /// twice again: 11 marks stay, where one pair of runs for both would leave 10.
    #[test]
    fn units_gone_together_leave_one_at_a_time() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(22);
        let mut sub = SubGroup::default();
        for at in 0..22u8 {
            let (x, y) = (f32::from(at % 5) + 4.5, f32::from(at / 5) + 4.5);
            let owner = if at == 3 || at == 21 { 2 } else { 1 };
            let id = world.spawn(owner, 1, x, y, None).unwrap();
            sub.members.push(Member { id, priority: 7, ..Member::default() });
        }
        let gone = [sub.members[21].id, sub.members[3].id];
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.make((1, 0), group, &std::vec![(super::LAND, sub)]);
        for id in gone {
            assert!(super::drop_member(&mut world, 1, id), "a member");
        }
        let sub = world.groups.sub((1, 0, super::LAND));
        assert_eq!(sub.members.len(), 20, "both gone");
        let marked = sub.members.iter().filter(|m| m.marked).count();
        assert_eq!(marked, 11, "each length marks its own quarters");
    }

    /// State 6008's entry (slot 11, 0045a11d) re-reads only a location that names an object
    /// still standing: an active defence at a bare point (the response to an attack) or naming
    /// a town that is gone draws nothing and keeps its wait, where the port once drew
    /// `U(6, 35)` s for every active task. The land re-test (0045f4f5) ends a defence whose town
    /// is gone, before it looks at where the sub-group stands.
    #[test]
    fn a_location_naming_nothing_is_not_reread() {
        use super::super::location_object::LocationObject;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        for object in [LocationObject::None, LocationObject::Town { owner: 1, id: 9 }] {
            let mut sub = SubGroup::from(Head {
                kind: super::KIND_RESPOND,
                mode: 2,
                active: true,
                location: (20, 20),
                object,
                wait_ms: 700,
                ..Head::EMPTY
            });
            let before = world.random_state();
            super::refresh_location(&mut world, 5000, &mut sub);
            assert_eq!(world.random_state(), before, "no draw");
            assert_eq!((sub.wait_ms, sub.location), (700, (20, 20)), "the wait and place kept");
        }
        let mut sub = SubGroup::from(Head {
            kind: KIND_DEFEND,
            mode: 2,
            active: true,
            object: LocationObject::Town { owner: 1, id: 9 },
            ..Head::EMPTY
        });
        let step = step(super::LAND, 1000);
        assert!(!super::active(&mut world, &step, &mut sub), "the town is gone");
        assert!(!sub.active, "the task ends");
    }

    /// A guard post in a forest (`ChooseGuardPost_004769f7`, location kind 3) names it: while the
    /// forest stands, slot 115 (0045f4f5) looks at the wait and draws; once its last tile has lost
    /// its tree the forest is freed (004285c6), and the test ends the task before the wait, with
    /// no draw (NeoEE, fleet game 384, tick 6,826). A load takes the forest again from the tile
    /// (0047c6cc), whatever its number is by then.
    #[test]
    fn a_post_in_a_forest_ends_with_the_forest() {
        use super::super::location_object::{LocationObject, reread};
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = crate::forest_areas::tests::woods(&mut fixture);
        let trees = crate::forest_areas::tests::plant(&mut world, &[(14, 14), (20, 16)]);
        let post = |id| {
            SubGroup::from(Head {
                kind: KIND_DEFEND,
                mode: 1,
                active: true,
                location: (14, 14),
                object: LocationObject::Forest { id },
                ..Head::EMPTY
            })
        };
        let step = step(super::LAND, 1000);
        assert!(super::active(&mut world, &step, &mut post(2)), "the forest stands");
        let named = LocationObject::Forest { id: 9 };
        assert_eq!(reread(&world, named, (14, 14)), LocationObject::Forest { id: 2 });
        assert_eq!(reread(&world, named, (16, 16)), LocationObject::None, "no forest there");
        let index = world.index_of(trees[0]).unwrap();
        world.unit_mut(index).amount = 0;
        world.tree_used_up(index);
        let mut sub = post(2);
        let before = world.random_state();
        assert!(!super::active(&mut world, &step, &mut sub), "the forest is gone");
        assert!(!sub.active, "the task ends");
        assert_eq!(world.random_state(), before, "no draw");
        assert_eq!(reread(&world, named, (14, 14)), LocationObject::None);
    }

    /// A location naming an area (a scenario's order on a place, kind 1) is re-read at 6008: a
    /// random point of the area (`EEAIArea::GetRandomPoint` 004115b4, its draws) becomes the
    /// location and the wait now + `U(6000, 35000)`; the area never goes, so the defence holds.
    #[test]
    fn a_location_naming_an_area_is_reread() {
        use super::super::location_object::LocationObject;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.analyze_map();
        let area = world.area_at((20, 20));
        assert_ne!(area, 0, "land");
        let mut sub = SubGroup::from(Head {
            kind: KIND_DEFEND,
            mode: 2,
            active: true,
            location: (20, 20),
            object: LocationObject::Area { id: area },
            wait_ms: 700,
            ..Head::EMPTY
        });
        let before = world.random_state();
        super::refresh_location(&mut world, 5000, &mut sub);
        assert_ne!(world.random_state(), before, "drawn");
        assert!((11_000..=40_000).contains(&sub.wait_ms), "a fresh wait: {}", sub.wait_ms);
        let (x, y) = sub.location;
        assert_eq!(world.area_at((u32::from(x), u32::from(y))), area, "a point of the area");
        assert_eq!(sub.object, LocationObject::Area { id: area }, "still named");
    }

    /// Slot 71 (0045df96): with no point and no member it does nothing at all; with a point it
    /// sends the members there and assigns the point to the task's location, naming what the point
    /// does: nothing, until a load names its area.
    #[test]
    fn marching_assigns_the_point_to_the_location() {
        use super::super::location_object::LocationObject;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        let mut step = step(super::LAND, 1000);
        let mut idle = SubGroup::from(Head { location: (9, 9), ..Head::EMPTY });
        super::march_to_point(&mut world, &mut step, &mut idle);
        assert_eq!((idle.point, idle.location), ((0, 0), (9, 9)), "nothing without members");
        let id = world.spawn(1, 1, 28.5, 32.5, None).unwrap();
        let mut sub = SubGroup::crew(
            Head {
                point: (20, 12),
                location: (9, 9),
                object: LocationObject::Town { owner: 1, id: 4 },
                ..Head::EMPTY
            },
            1,
        );
        sub.members[0].id = id;
        super::march_to_point(&mut world, &mut step, &mut sub);
        assert_eq!((sub.location, sub.object), ((20, 12), LocationObject::None), "the point");
        assert_eq!(step.orders, 1, "the member sent");
        sub.point_object = LocationObject::Area { id: 3 };
        super::march_to_point(&mut world, &mut step, &mut sub);
        assert_eq!(sub.object, LocationObject::Area { id: 3 }, "the point's own");
        // A split takes the point with it (0045e0f7).
        let split = super::split_off(&mut world, &mut sub, &[id]);
        assert_eq!(split.point_object, LocationObject::Area { id: 3 }, "and the split's");
    }

    /// Condition 1008 counts what is listed, whatever it is: the first list for land and the air
    /// (0045b1c9), both lists for the sea (0044e80b).
    #[test]
    fn the_sea_counts_both_lists() {
        use super::{AIR, LAND, SEA, listed_count};
        let sub = SubGroup::from(Head { enemy_count: 1, structure_count: 2, ..Head::EMPTY });
        assert_eq!([LAND, AIR, SEA].map(|type_| listed_count(type_, &sub)), [1, 1, 3]);
        let sub = SubGroup::from(Head { structure_count: 2, ..Head::EMPTY });
        assert_eq!([LAND, AIR, SEA].map(|type_| listed_count(type_, &sub)), [0, 0, 2]);
    }

    /// The danger tests read the head goal (`+0x1f0`): a unit whose goal is on another is aiming
    /// at it, and at nobody else; one standing idle aims at nobody.
    #[test]
    fn aiming_goes_by_the_head_goal() {
        use super::aims_at;
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let one = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let mut unit = *world.unit(one).unwrap();
        assert!(!aims_at(&unit, 77), "idle");
        unit.goal.target = crate::behavior::Target::Unit { id: 77, tile: (9, 9) };
        assert!(aims_at(&unit, 77) && !aims_at(&unit, 78), "its goal is on 77 alone");
        unit.goal.target = crate::behavior::Target::None;
        (unit.action, unit.order) = (0, crate::units::Order::Attack { target: 78 });
        assert!(aims_at(&unit, 78) && !aims_at(&unit, 77), "no script drives it");
    }

    /// The pull-back (`notes/computer_players.md` 5.2.4) on a 64-tile map: a soldier on tile 60,
    /// 21 tiles east of the three's cluster point (the truncated mean of tiles 28, 29 and 60,
    /// 39), steps 3 to 8 tiles back towards it through the flee search; a soldier standing idle
    /// beside its companions, with player 2's soldier two tiles north listed, steps 3 to 8 tiles
    /// off along the quarter-turned bearing the search takes (west, not south). The same draws
    /// twice.
    #[test]
    fn pulling_back_steps_towards_the_group_or_from_a_fighter() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(5);
            world.set_war(1, 2, true);
            let ids = [(28.5f32, 32.5f32), (29.5, 32.5), (60.5, 32.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            let enemy = world.spawn(2, 1, 28.5, 34.5, None).unwrap();
            let mut sub = SubGroup::crew(Head { enemy_count: 1, ..Head::EMPTY }, 3);
            for (member, id) in sub.members.iter_mut().zip(ids) {
                member.id = id;
            }
            sub.enemies[0] = enemy;
            let mut step = Step {
                manager: None,
                player: 1,
                type_: super::LAND,
                now: 1000,
                players: 3,
                orders: 0,
                attacked_once: true,
                hard: false,
                deathmatch: false,
                above_easy: true,
                at: super::LAND,
                enemy: 2,
                target: (0, 0),
                rows: super::super::targeting::SHIPPED,
                again: false,
                crossing: None,
                slot: 0,
                area: 0,
                guard: [0.68, 0.1, 0.25, 0.65],
                air_guard: [0.0; 2],
                choke_trim: 3,
            };
            super::pull_back(&mut world, &mut step, &mut sub, ids[2]);
            let far = world.unit(ids[2]).unwrap().order;
            let crate::units::Order::Move { goal } = far else { panic!("{far:?}") };
            assert!((52..=59).contains(&goal.0) && goal.1.abs_diff(32) <= 8, "back west: {goal:?}");
            super::pull_back(&mut world, &mut step, &mut sub, ids[0]);
            let near = world.unit(ids[0]).unwrap().order;
            let crate::units::Order::Move { goal: away } = near else { panic!("{near:?}") };
            assert!((20..=28).contains(&away.0) && away.1.abs_diff(32) <= 8, "west: {away:?}");
            assert_eq!(step.orders, 2, "two orders counted");
            runs.push((goal, away, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same draws twice");
    }

    /// The flee search's screen (00463114) truncates before it compares: a point less than a tile
    /// under 0 is on tile 0, one a whole tile under or at the side is off the map.
    #[test]
    fn a_flee_point_just_past_the_low_edge_is_on_tile_zero() {
        assert_eq!(super::screened((-0.4, 12.7), 64), Some((0, 12)));
        assert_eq!(super::screened((5.2, -0.99), 64), Some((5, 0)));
        assert_eq!(super::screened((-1.0, 12.7), 64), None, "a whole tile past");
        assert_eq!(super::screened((63.9, 63.9), 64), Some((63, 63)));
        assert_eq!(super::screened((64.0, 3.0), 64), None, "the side");
    }

    /// `PullBack` (00462981) on scripted units: after its step it runs the class's slot 16 on
    /// the unit (FleeDanger), so a soldier 25 tiles east of its group with player 2's soldier
    /// four tiles north attacking it ends up running south from that attacker, not stepping
    /// west; one at rest by its group with nobody attacking it goes Idle there and then steps
    /// off from the listed enemy to the exact point the flee search found.
    #[test]
    fn pulling_back_runs_from_an_attacker_after_its_step() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let ids = [(28.5f32, 32.5f32), (29.5, 32.5), (53.5, 32.5)]
            .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
        let enemy = world.spawn(2, 1, 53.5, 36.5, None).unwrap();
        for id in ids {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).action = crate::behavior::action::IDLE;
        }
        let attacker = world.index_of(enemy).unwrap();
        let aimed = crate::behavior::Target::Unit { id: ids[2], tile: (53, 32) };
        world.unit_mut(attacker).goal =
            crate::behavior::Goal { target: aimed, ..Default::default() };
        let mut sub = SubGroup::crew(Head { enemy_count: 1, ..Head::EMPTY }, 3);
        for (member, id) in sub.members.iter_mut().zip(ids) {
            member.id = id;
        }
        sub.enemies[0] = enemy;
        let mut step = step(super::LAND, 1000);
        super::pull_back(&mut world, &mut step, &mut sub, ids[2]);
        let ran = world.unit(ids[2]).unwrap();
        assert_eq!(ran.action, crate::behavior::action::PREPARE_TO_MOVE, "on its way");
        let crate::behavior::Target::Location { x, y, .. } = ran.goal.target else {
            panic!("a location goal: {:?}", ran.goal)
        };
        assert!(y < 32 && x.abs_diff(53) <= 8, "south, away from the attacker: {x}, {y}");
        world.unit_mut(attacker).goal = crate::behavior::Goal::default();
        super::pull_back(&mut world, &mut step, &mut sub, ids[0]);
        let off = world.unit(ids[0]).unwrap();
        let crate::behavior::Target::Location { point, .. } = off.goal.target else {
            panic!("a location goal: {:?}", off.goal)
        };
        assert!(point != crate::behavior::Point::Centre, "the exact point, not the centre");
    }

    /// A frozen member far from its sub-group, with an enemy attacking it (00462981): the flee
    /// search draws its turn and its distances, `OrderUnit` refuses the step (0045cbea, `+0x33b`),
    /// and the pull-back ends there (00462f6a jumps to 004630fb), so neither the run from the
    /// attacker (slot 16, 00462f79) nor its draws are made. Thawed, the unit runs.
    #[test]
    fn a_frozen_member_far_off_ends_its_pull_back_at_the_refused_step() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 6.0;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let ids = [10.5, 11.5, 53.5].map(|x| world.spawn(1, 1, x, 32.5, None).unwrap());
        let enemy = world.spawn(2, 1, 53.5, 36.5, None).unwrap();
        let (index, attacker) = (world.index_of(ids[2]).unwrap(), world.index_of(enemy).unwrap());
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        let aimed = crate::behavior::Target::Unit { id: ids[2], tile: (53, 32) };
        world.unit_mut(attacker).goal =
            crate::behavior::Goal { target: aimed, ..Default::default() };
        let mut sub = SubGroup::crew(Head { enemy_count: 1, ..Head::EMPTY }, 3);
        for (member, id) in sub.members.iter_mut().zip(ids) {
            member.id = id;
        }
        sub.enemies[0] = enemy;
        let mut step = step(super::LAND, 1000);
        // What the search alone leaves the generator at.
        let before = world.random_state();
        let unit = *world.unit(ids[2]).unwrap();
        let point = crate::computer::cluster_point::cluster_point(&world, &sub);
        let aim = (f32::from(point.0) + 0.5, f32::from(point.1) + 0.5);
        let angle = super::angle_to_point((unit.x, unit.y), aim);
        let quarter = core::f32::consts::FRAC_PI_2 - angle;
        let ahead = (
            rts_engine::scalar::cos(angle) * 2.0 + unit.x,
            rts_engine::scalar::cos(quarter) * 2.0 + unit.y,
        );
        assert!(super::flee(&mut world, &unit, ahead).is_some(), "a step to refuse");
        let searched = world.random_state();
        assert_ne!(before, searched, "the search draws");
        world.random = rts_engine::random::Random::with_state(before);
        world.unit_mut(index).frozen = true;
        super::pull_back(&mut world, &mut step, &mut sub, ids[2]);
        assert_eq!(world.random_state(), searched, "the search's draws and no more");
        let still = world.unit(ids[2]).unwrap();
        assert_eq!(still.action, crate::behavior::action::IDLE, "its action left alone");
        assert!(!still.goal.is_some(), "and no goal given");
        assert_eq!(step.orders, 0, "nothing counted");
        world.unit_mut(index).frozen = false;
        super::pull_back(&mut world, &mut step, &mut sub, ids[2]);
        let ran = world.unit(ids[2]).unwrap();
        assert_eq!(ran.action, crate::behavior::action::PREPARE_TO_MOVE, "thawed, it runs");
        assert_eq!(step.orders, 1, "the step counted");
    }

    /// A step to a point under a tile past the map's low edge (006222a8, 004a668a, 005ee3d2): the
    /// goal keeps the raw point for the map's nearest tile, and the path, which leaves the edge
    /// tiles out, ends at the centre of the tile inside. One off the edge ends at the point.
    #[test]
    fn a_step_past_the_low_edge_keeps_its_raw_point() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.classes[1].unit_class = 5;
        let mut world = fixture.world(2);
        let id = world.spawn(1, 1, 4.5, 32.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        for (x, tile, end) in [(-0.4f32, 0, (1.5f32, 32.5f32)), (2.2, 2, (2.2, 32.7))] {
            world.unit_mut(index).action = crate::behavior::action::IDLE;
            let given = super::order_step(&mut world, &mut step(super::LAND, 1000), id, (x, 32.7));
            assert!(given, "a unit at rest takes it");
            let unit = *world.unit(id).unwrap();
            let crate::behavior::Target::Location { x: tx, y: ty, point, .. } = unit.goal.target
            else {
                panic!("a location goal: {:?}", unit.goal)
            };
            assert_eq!((tx, ty), (tile, 32), "the map's nearest tile");
            assert_eq!(point, crate::behavior::Point::exact(x, 32.7, 0.0), "the raw point");
            let last = usize::from(unit.waypoint_count) - 1;
            assert_eq!(unit.waypoint_point(last), end, "the last waypoint for {x}");
        }
    }

    /// `OrderUnit` (0045cbea) counts an order with the think's only past its tests, one of which
    /// is the frozen flag (`+0x33b`): so an attack, with its firing spot, a pull-back's step and a
    /// march count nothing for a frozen member, though its target is recorded; and one each, two
    /// with a spot, once it has thawed.
    #[test]
    fn a_frozen_member_counts_no_order() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 24.5, 28.5, None).unwrap();
        let enemy = world.spawn(2, 1, 30.5, 28.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        let mut member = Member { id, ..Member::default() };
        let mut sub = SubGroup::default();
        sub.members.push(member);
        for (frozen, orders) in [(true, 0), (false, 4)] {
            world.unit_mut(index).frozen = frozen;
            let mut step = step(super::LAND, 1000);
            super::order_unit_attack(&mut world, &mut step, &mut member, (enemy, Some((26, 28))));
            assert_eq!(member.target, Some(enemy), "recorded either way");
            let given = super::order_step(&mut world, &mut step, id, (22.2, 28.7));
            assert_eq!(given, !frozen, "refused while frozen");
            super::move_all(&mut world, &mut step, &sub, (20, 28));
            assert_eq!(step.orders, orders, "counted for frozen {frozen}");
        }
    }

    /// A step for `player` in the sub-group of `type_` at `now`.
    pub(in crate::computer) fn step<'s>(type_: usize, now: u32) -> Step<'s> {
        Step {
            manager: None,
            player: 1,
            type_,
            now,
            players: 3,
            orders: 0,
            attacked_once: true,
            hard: false,
            deathmatch: false,
            above_easy: true,
            at: super::LAND,
            enemy: 2,
            target: (0, 0),
            rows: super::super::targeting::SHIPPED,
            again: false,
            crossing: None,
            slot: 0,
            area: 0,
            guard: [0.68, 0.1, 0.25, 0.65],
            air_guard: [0.0; 2],
            choke_trim: 3,
        }
    }

    /// The air machine (`EECPASGAir::UpdateState` 00442dba, `notes/computer_players.md` 5.2.7)
    /// on a 64-tile map: an air defence (kind 1, mode 2) far from its town is not dispatched,
    /// so its re-test (slot 115) draws a fraction and, mode 2 keeping it, a wait of 15 to 180 s,
    /// and it holds (4001), sending its two units to the town; from 4001, standing at the town,
    /// the dispatch holds it there (6002). The 10000 entry (slot 79) moves only when the units
    /// are not adjacent to the location. The same draws twice.
    #[test]
    fn air_defences_hold_then_dispatch() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(9);
            let ids = [(30.5f32, 32.5f32), (31.5, 32.5)]
                .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
            let mut sub = SubGroup::crew(
                Head {
                    kind: KIND_DEFEND,
                    mode: 2,
                    active: true,
                    location: (40, 36),
                    ..Head::EMPTY
                },
                2,
            );
            for (member, id) in sub.members.iter_mut().zip(ids) {
                member.id = id;
            }
            let mut step = step(super::AIR, 5000);
            let before = world.random_state();
            assert_eq!(super::air(&mut world, &mut step, &mut sub), super::HOLD, "held");
            assert_ne!(world.random_state(), before, "the re-test drew");
            assert!((20_000..=185_000).contains(&sub.wait_ms), "a wait of 15 to 180 s");
            // One in the middle of an attack chooses its target again at its next update
            // (004427ee), rather than when its own time comes.
            let first = sub.members[0];
            let held = Member {
                state: UNIT_ATTACK,
                retarget_ms: step.now + 4000,
                target: Some(ids[1]),
                ..first
            };
            assert_eq!(super::member_state(&mut world, &step, &sub, &held, (false, true)), None);
            sub.members[0] = held;
            super::enter(&mut world, &mut step, &mut sub, super::HOLD);
            let held = sub.members[0];
            assert_eq!(
                super::member_state(&mut world, &step, &sub, &held, (false, true)),
                Some(UNIT_ATTACK)
            );
            sub.members[0] = first;
            for id in ids {
                let order = world.unit(id).unwrap().order;
                assert_eq!(order, crate::units::Order::Move { goal: (40, 36) }, "to the town");
            }
            assert_eq!(step.orders, 0, "the air's orders are not counted");
            // Within its wait the test holds without a draw.
            let held = world.random_state();
            assert_eq!(super::air(&mut world, &mut step, &mut sub), super::HOLD, "still held");
            assert_eq!(world.random_state(), held, "no draw within the wait");
            sub.location = (31, 33);
            assert_eq!(super::air(&mut world, &mut step, &mut sub), APPROACH, "dispatched");
            // Adjacent: no move; two tiles off: a move.
            let goals =
                |world: &crate::world::World<'_>| ids.map(|id| world.unit(id).unwrap().order);
            super::move_if_not_adjacent(&mut world, &mut step, &mut sub);
            let stay = crate::units::Order::Move { goal: (40, 36) };
            assert_eq!(goals(&world), [stay; 2], "adjacent stays");
            sub.location = (33, 32);
            super::move_if_not_adjacent(&mut world, &mut step, &mut sub);
            let moved = crate::units::Order::Move { goal: (33, 32) };
            assert_eq!(goals(&world), [moved; 2], "two tiles off moves");
            runs.push((sub.wait_ms, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same draws twice");
    }

    /// Far from home (0045e325): a sub-group with an enemy listed, beside an ally's town and far
    /// from its own player's, is at home, and still is once that ally is defeated, whose town
    /// stands; at war with it, it is far. In mixed game 309's branch 2 computer player 4's three
    /// fighters fought on in defeated player 1's town at tick 10,561, where the port fell back.
    #[test]
    fn a_defeated_allys_town_is_still_home() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 4;
        let mut world = fixture.world(3);
        world.spawn(1, 4, 10.5, 32.5, None).unwrap();
        world.spawn(3, 4, 38.5, 32.5, None).unwrap();
        let enemy = world.spawn(2, 1, 43.5, 32.5, None).unwrap();
        let id = world.spawn(1, 1, 41.5, 32.5, None).unwrap();
        let mut far = |peace: bool, defeated: bool| {
            world.set_war(1, 3, !peace);
            world.set_war(3, 1, !peace);
            world.player_state_mut(3).defeated = defeated;
            let head = Head { kind: KIND_DEFEND, mode: 2, active: true, ..Head::EMPTY };
            let mut sub = SubGroup::crew(head, 1);
            (sub.members[0].id, sub.enemies[0], sub.enemy_count) = (id, enemy, 1);
            // Only before the player's first attack is home asked for.
            let step = Step { attacked_once: false, ..step(super::LAND, 1000) };
            super::far_from_home(&world, &step, &mut sub)
        };
        assert!(!far(true, false), "an ally's town is near");
        assert!(!far(true, true), "a defeated ally's too");
        assert!(far(false, true), "an enemy's is none");
    }

    /// The retreat (`RetreatToNearestTown` 00459de3): an ally's town nearer than the player's own
    /// is not taken, as the original re-asks its own player in the ally loop; the units fall back
    /// to a random point of their own town (one building, so its tile, after two box draws).
    /// Beside the building, but not on its tile, they fall back again. Standing on the
    /// building's tile, the town's area holds them: the task turns inactive and the units go to
    /// a random tile of the land they stand on. The same draws twice.
    #[test]
    fn retreats_take_only_the_players_own_towns() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 4;
            let mut world = fixture.world(3);
            world.spawn(1, 4, 22.5, 32.5, None).unwrap();
            world.spawn(3, 4, 38.5, 32.5, None).unwrap();
            world.set_war(1, 3, false);
            world.set_war(3, 1, false);
            assert!(!world.at_war(1, 3), "player 3 is an ally");
            let id = world.spawn(1, 1, 41.5, 32.5, None).unwrap();
            let mut sub = SubGroup::crew(
                Head {
                    kind: KIND_DEFEND,
                    mode: 2,
                    active: true,
                    state: super::RETREAT,
                    ..Head::EMPTY
                },
                1,
            );
            sub.members[0].id = id;
            let mut step = step(super::LAND, 1000);
            let before = world.random_state();
            super::retreat(&mut world, &mut step, &mut sub);
            assert_ne!(world.random_state(), before, "the town's box is drawn in");
            assert_eq!(sub.location, (22, 32), "the player's own town");
            let order = world.unit(id).unwrap().order;
            assert_eq!(order, crate::units::Order::Move { goal: (22, 32) }, "falls back home");
            assert!(sub.active, "still active");
            // Each new member is asked after the cached position has lapsed (5.2.19).
            sub.members[0].id = world.spawn(1, 1, 23.5, 32.5, None).unwrap();
            step.now += super::POSITION_MS;
            super::retreat(&mut world, &mut step, &mut sub);
            assert!(sub.active, "beside the town is not in its area");
            let home = world.spawn(1, 1, 22.5, 32.5, None).unwrap();
            sub.members[0].id = home;
            step.now += super::POSITION_MS;
            super::retreat(&mut world, &mut step, &mut sub);
            assert!(!sub.active, "on its tile: the task ends");
            assert_eq!(sub.location, (22, 32), "the task's location is left");
            let crate::units::Order::Move { goal } = world.unit(home).unwrap().order else {
                panic!("the units move to a point of their area");
            };
            let area = world.area_at((22, 32));
            assert_eq!(world.area_at((u32::from(goal.0), u32::from(goal.1))), area, "same land");
            runs.push((goal, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// Entering idle (00463775) lets the target and its retarget time go together, as
    /// `ClearTarget` (00406d8f) does wherever it is called, so a save holds 0 for both.
    #[test]
    fn an_idle_member_has_no_retarget_time() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let unit = world.spawn(1, 1, 14.5, 16.5, None).unwrap();
        let mut step = step(super::LAND, 1000);
        let mut sub = SubGroup::default();
        let mut member = Member {
            id: unit,
            state: UNIT_ATTACK,
            target: Some(9),
            retarget_ms: 9000,
            outcome: super::OUTCOME_ATTACK,
            ..Member::default()
        };
        super::enter_member(&mut world, &mut step, &mut sub, &mut member, super::UNIT_IDLE);
        assert_eq!((member.target, member.retarget_ms), (None, 0), "let go");
        assert_eq!(member.outcome, 0, "and nothing decided");
    }

    /// 800's entry (004637ab) lets go of a target that still stands, as a hero's in danger
    /// does, and its retarget time, then pulls back after a search that found nothing, once,
    /// and attacks otherwise.
    #[test]
    fn looking_again_lets_a_living_target_go() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let unit = world.spawn(1, 1, 14.5, 16.5, None).unwrap();
        let enemy = world.spawn(2, 1, 16.5, 16.5, None).unwrap();
        assert!(super::standing(&world, Some(enemy)), "alive");
        let mut step = step(super::LAND, 1000);
        let mut sub = SubGroup::default();
        for (missed, outcome) in [(true, super::OUTCOME_PULL_BACK), (false, super::OUTCOME_ATTACK)]
        {
            let mut member = Member {
                id: unit,
                state: UNIT_ATTACK,
                target: Some(enemy),
                retarget_ms: 9000,
                missed,
                ..Member::default()
            };
            super::enter_member(&mut world, &mut step, &mut sub, &mut member, super::UNIT_LOOK);
            assert_eq!((member.target, member.retarget_ms), (None, 0), "let go");
            assert_eq!((member.outcome, member.missed), (outcome, false), "decided, once");
        }
    }

    /// A member whose ship an upgrade replaced this tick is passed over (0045f154: its record
    /// names the dead one until the tick's end), keeping its state, its times and its unit's
    /// orders, and drawing nothing; at the next update it goes on (mixed game 5019, tick 11551).
    #[test]
    fn a_member_made_anew_this_tick_waits_for_the_next_update() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let unit = world.spawn(1, 1, 14.5, 16.5, None).unwrap();
        let enemy = world.spawn(2, 1, 16.5, 16.5, None).unwrap();
        let mut step = step(super::LAND, 1000);
        let mut sub = SubGroup::default();
        (sub.enemies[0], sub.enemy_count) = (enemy, 1);
        sub.members.push(Member {
            id: unit,
            state: UNIT_ATTACK,
            target: Some(enemy),
            retarget_ms: 500,
            ..Member::default()
        });
        let index = world.index_of(unit).unwrap();
        let before = (sub.members[0], world.random_state());
        world.unit_mut(index).rebuilt = true;
        assert!(!super::available(&world, 1, unit), "no orders for the dead one");
        super::update_members(&mut world, &mut step, &mut sub);
        assert!((sub.members[0], world.random_state()) == before, "untouched");
        // The position asks the living members alone, while one lives.
        let other = world.spawn(1, 1, 12.5, 15.5, None).unwrap();
        sub.members.push(Member { id: other, ..Member::default() });
        assert_eq!(super::position(&world, step.now, &mut sub, true), (12, 15), "the living one's");
        sub.members.remove(1);
        assert_eq!(super::position(&world, step.now, &mut sub, true), (14, 16), "with none, all");
        world.unit_mut(index).rebuilt = false;
        assert!(super::available(&world, 1, unit), "the new one takes orders");
        super::update_members(&mut world, &mut step, &mut sub);
        assert!(sub.members[0].retarget_ms > step.now, "chosen again");
        assert_ne!(world.random_state(), before.1, "with its draw");
    }

    /// A request deleted in the tick that made one of its held units anew hands back the others
    /// alone (00481857 asks the old unit's hit points): the new one is in no pool, then or after.
    #[test]
    fn a_held_unit_made_anew_this_tick_is_not_handed_back() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let held = [12.5, 14.5].map(|x| world.spawn(1, 1, x, 16.5, None).unwrap());
        let index = world.index_of(held[0]).unwrap();
        world.unit_mut(index).rebuilt = true;
        super::shut_down(&mut world, 1, (&held, &[]));
        let pooled = |world: &crate::world::World<'_>| world.personnel[1].entries().to_vec();
        assert_eq!(pooled(&world), [(1, held[1])], "the other alone");
        world.unit_mut(index).rebuilt = false;
        super::shut_down(&mut world, 1, (&held[..1], &[]));
        assert_eq!(pooled(&world).len(), 2, "at another time it is");
    }

    /// A member whose unit has no hit points left is passed over (0045f180), though it is still in
    /// its sub-group: its state, its times and the generator stay as they were. The one before it
    /// in the list is updated as ever.
    #[test]
    fn a_member_without_hit_points_is_passed_over() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let [first, spent] = [14.5, 12.5].map(|x| world.spawn(1, 1, x, 16.5, None).unwrap());
        let enemy = world.spawn(2, 1, 16.5, 16.5, None).unwrap();
        let mut step = step(super::LAND, 1000);
        let mut sub = SubGroup::default();
        (sub.enemies[0], sub.enemy_count) = (enemy, 1);
        for id in [first, spent] {
            let (state, target) = (UNIT_ATTACK, Some(enemy));
            sub.members.push(Member { id, state, target, retarget_ms: 500, ..Member::default() });
        }
        let index = world.index_of(spent).unwrap();
        let points = core::mem::take(&mut world.unit_mut(index).hit_points);
        let before = sub.members[1];
        super::update_members(&mut world, &mut step, &mut sub);
        assert!(sub.members[1] == before, "untouched");
        assert!(sub.members[0].retarget_ms > step.now, "the other one chose again");
        let drawn = world.random_state();
        super::update_members(&mut world, &mut step, &mut sub);
        assert_eq!(world.random_state(), drawn, "nobody else is due");
        world.unit_mut(index).hit_points = points;
        super::update_members(&mut world, &mut step, &mut sub);
        assert!(sub.members[1].retarget_ms > step.now, "with hit points it chooses again");
        assert_ne!(world.random_state(), drawn, "with its draw");
    }

    /// The sea's post asks the units' position before it draws (0045462a), so a cache that has
    /// run out is filled then and stands five seconds.
    #[test]
    fn the_sea_post_refreshes_the_position() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let mut sea = SubGroup::manned(Head::EMPTY, &[id]);
        (sea.cached, sea.cache_ms) = ((5, 5), 900);
        let step = step(super::SEA, 1000);
        super::sea_post(&mut world, &step, &mut sea);
        assert!(sea.active, "a post");
        assert_eq!((sea.cached, sea.cache_ms), ((30, 32), 6000), "asked now");
    }

    /// A listed task taken as a post names the group's player on land, where
    /// `ChooseGuardPost_004769f7` stores it over the task's own (00476c49), and the task's own at
    /// sea, where 0045462a does not. (The air's post always ignores the area, so takes
    /// none.)
    #[test]
    fn a_listed_task_is_against_the_groups_player_but_at_sea() {
        for (type_, named) in [(super::LAND, None), (super::SEA, Some(3))] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 4;
            let mut world = fixture.world(3);
            world.set_war(1, 3, true);
            let id = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
            let theirs = world.spawn(3, 1, 28.5, 32.5, None).unwrap();
            assert!(super::super::tasks::add(&mut world, 1, (Some(theirs), None)));
            let mission = Some(Mission::Attack);
            world.groups.begin(1, 0, Group { mission, enemy: 2, ..Group::default() });
            let step = step(type_, 1000);
            // Nine tries in ten take the listed task; the draws are the world's.
            let taken = (0..64).find_map(|_| {
                let mut sub = SubGroup::manned(Head::EMPTY, &[id]);
                if type_ == super::SEA {
                    super::sea_post(&mut world, &step, &mut sub);
                } else {
                    let _ = super::guard_post(&mut world, &step, &mut sub);
                }
                (sub.target == Some(theirs)).then_some(sub.enemy)
            });
            assert_eq!(taken, Some(named), "the listed task's post, type {type_}");
        }
    }

    /// The guard post's area (`ChooseGuardPost_004769f7` at 0047754a) is named by its location
    /// (kind 1), so slot 11 (0045a11d) at a later 6008 draws a point of it and the wait
    /// `U(6000, 35000)`: NeoEE's party game 7036 takes such a post at tick 7,786 and draws at
    /// tick 28,726. A flat map has no other post to take.
    #[test]
    fn a_guard_post_in_the_open_names_its_area() {
        use super::super::location_object::LocationObject;
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.analyze_map();
        let id = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let area = world.area_at((30, 32));
        assert_ne!(area, 0, "land");
        world.groups.begin(1, 0, Group { mission: Some(Mission::Attack), ..Group::default() });
        let mut sub = SubGroup::manned(Head::EMPTY, &[id]);
        assert!(super::guard_post(&mut world, &step(super::LAND, 1000), &mut sub), "posted");
        assert_eq!((sub.kind, sub.mode, sub.post), (KIND_DEFEND, 0, super::POST_AREA));
        assert_eq!(sub.object, LocationObject::Area { id: area }, "named");
        let before = world.random_state();
        super::refresh_location(&mut world, 5000, &mut sub);
        assert_ne!(world.random_state(), before, "a point and a wait drawn");
        assert!((11_000..=40_000).contains(&sub.wait_ms), "a fresh wait");
        let (x, y) = sub.location;
        assert_eq!(world.area_at((u32::from(x), u32::from(y))), area, "a point of the area");
    }

    /// `OrderUnitAttack` (00459ca3): a target aboard a transport is replaced by the transport,
    /// which the member records and attacks.
    #[test]
    fn attacks_on_a_passenger_go_to_its_carrier() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let unit = world.spawn(1, 1, 14.5, 16.5, None).unwrap();
        let carrier = world.spawn(2, 1, 16.5, 16.5, None).unwrap();
        let passenger = world.spawn(2, 1, 17.5, 16.5, None).unwrap();
        let index = world.index_of(passenger).unwrap();
        let aboard = world.unit_mut(index);
        (aboard.held, aboard.ferry) =
            (true, crate::transport::Ferry::Carried { transport: carrier });
        let mut member = Member { id: unit, state: UNIT_ATTACK, ..Member::default() };
        let mut step = step(super::LAND, 1000);
        super::order_unit_attack(&mut world, &mut step, &mut member, (passenger, None));
        assert_eq!(member.target, Some(carrier), "the carrier recorded");
        let order = world.unit(unit).unwrap().order;
        assert_eq!(order, crate::units::Order::Attack { target: carrier }, "the carrier attacked");
        assert_eq!(step.orders, 1, "one order");
        // Standing by it is unavailable (004447a1), so the order neither records nor gives.
        (member.standby, member.target) = (true, None);
        super::order_unit_attack(&mut world, &mut step, &mut member, (passenger, None));
        assert_eq!((member.target, step.orders), (None, 1), "nothing recorded or ordered");
        // With a firing spot, two orders (0045cbea counts each).
        member.standby = false;
        let spot = Some((15, 16));
        super::order_unit_attack(&mut world, &mut step, &mut member, (carrier, spot));
        assert_eq!((member.target, step.orders), (Some(carrier), 3), "the attack and the spot");
        // Land's unit inside another is left as it is (00446c80); a ship's records the target.
        member.target = None;
        let index = world.index_of(unit).unwrap();
        let inside = world.unit_mut(index);
        (inside.held, inside.ferry) =
            (true, crate::transport::Ferry::Carried { transport: passenger });
        super::order_unit_attack(&mut world, &mut step, &mut member, (carrier, None));
        assert_eq!((member.target, step.orders), (None, 3), "nothing for a passenger");
        // One a Time Warp has taken is inside nobody: the target is recorded, no order given.
        world.unit_mut(index).ferry = crate::transport::Ferry::None;
        super::order_unit_attack(&mut world, &mut step, &mut member, (carrier, None));
        assert_eq!((member.target, step.orders), (Some(carrier), 3), "recorded for one held");
        member.target = None;
        (step.type_, step.at) = (super::SEA, super::SEA);
        super::order_unit_attack(&mut world, &mut step, &mut member, (carrier, None));
        assert_eq!((member.target, step.orders), (Some(carrier), 3), "recorded, not ordered");
    }

    /// The air's state 0 takes its request in (00442cf5's slot 124, 00442b2b, then slot 85,
    /// 004426cc): the unit's personality drawn, then slot 102's draws; the targets go, but with
    /// a request held nobody's flight time ends. Entered again without one, it does.
    #[test]
    fn the_air_takes_its_request_in_at_state_0() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 2;
        fixture.classes[1].flight_milliseconds = 30_000;
        let mut world = fixture.world(3);
        let flier = world.spawn(1, 1, 6.5, 7.5, None).unwrap();
        let index = world.index_of(flier).unwrap();
        world.unit_mut(index).flight_milliseconds = 9000;
        let mut air = SubGroup::from(Head { state: super::GATHER, ..Head::EMPTY });
        air.requested = true;
        air.slots.push(super::Slot::filled(flier));
        let mut step = step(super::AIR, 1000);
        assert_eq!(super::air(&mut world, &mut step, &mut air), super::IDLE, "a full request");
        let before = world.random;
        let unit = *world.unit(flier).unwrap();
        let mut drawn = Member { id: flier, ..Member::default() };
        crate::computer::claim::draw_personality(&mut world, &unit, &mut drawn);
        drawn.priority = crate::computer::member_order::priority(&world, flier);
        let mut joined = SubGroup::crew(Head::EMPTY, 1);
        joined.members[0] = drawn;
        crate::computer::air_orders::refresh(&mut world, &joined);
        let after = world.random_state();
        world.random = before;
        super::enter(&mut world, &mut step, &mut air, super::IDLE);
        assert_eq!(world.random_state(), after, "the record's draws, then the air's");
        assert_eq!((air.count(), air.requested, air.held_count()), (1, false, 0), "taken in");
        assert_eq!(air.members[0], drawn, "with the personality drawn");
        assert_eq!(air.point, (6, 7), "slot 96 finds its point off the map");
        assert_eq!((air.cached, air.cache_ms), ((6, 7), 1000 + super::POSITION_MS), "asked now");
        assert_eq!(world.unit(flier).unwrap().flight_milliseconds, 9000, "not sent home");
        super::release_targets(&mut world, &mut air, false);
        assert_eq!(world.unit(flier).unwrap().flight_milliseconds, 0, "sent home");
    }

    /// `sub` on a route across water, with a leg left, a transport and a landing refused.
    fn routed(sub: SubGroup) -> SubGroup {
        let (leg, landing, far) = ((9, 9), (12, 9), (13, 9));
        let crossed = SubGroup {
            head: Head {
                routed: true,
                legs: 1,
                leg,
                taken: true,
                crossing: true,
                landing,
                ..sub.head
            },
            ..sub.clone()
        };
        let mut used = [((0, 0), 0); super::USED_MAX];
        used[0] = ((12, 8), 31_000);
        let partner = u16::try_from(super::FERRIES + 1).unwrap();
        SubGroup {
            used,
            head: Head { far, used_count: 1, partner, ordinal: 2, passage: 1, ..crossed.head },
            ..crossed.clone()
        }
    }

    /// A land sub-group's used landings (`+0x1e8`) are a list as long as the original's grows to
    /// in a game: a full one, [`super::USED_MAX`] entries, is kept by the store and read back from
    /// its words whole, the first eight in the head and the rest after the route.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "one sub-group, in a test")]
    fn a_full_list_of_used_landings_is_kept_and_read_back() {
        let mut land = routed(SubGroup::manned(Head { kind: KIND_ATTACK, ..Head::EMPTY }, &[7]));
        for (n, entry) in land.used.iter_mut().enumerate() {
            let n = u32::try_from(n).unwrap();
            let tile = (u16::try_from(n % 400 + 1).unwrap(), u16::try_from(n / 400 + 1).unwrap());
            *entry = (tile, 40_000 + n);
        }
        land.used_count = u16::try_from(super::USED_MAX).unwrap();
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let words = round_trip(group, &[(super::LAND, land.clone())]);
        let (read_back, refused) = land_of(&words).expect("a group's words");
        assert_eq!(read_back.used(), land.used(), "every landing, in order");
        assert_eq!(refused, super::store::Refused::default(), "nothing refused");
    }

    /// The land sub-group `words` read as and what found no room, `None` for no group's words.
    // Its groups in a frame of its own, as below.
    #[inline(never)]
    fn land_of(words: &[u32]) -> Option<(SubGroup, super::store::Refused)> {
        let mut groups = Groups::new();
        let known = read(&mut groups, words, true);
        known.then(|| (groups.sub((1, 0, super::LAND)), groups.refused(1)))
    }

    /// A request's place (its town, area and tile, `Head::home`) follows its head only when it
    /// names one, marked in its request's word: one with a town reads back its town and tile
    /// (the round trip), and a mark with three blank words after it is refused.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "one sub-group, in a test")]
    fn a_request_s_place_follows_its_head() {
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let head = Head { kind: KIND_ATTACK, requested: true, ..Head::EMPTY };
        let placed = Head { home: 141, asked_at: (30, 44), ..head };
        let words = round_trip(group, &[(super::LAND, SubGroup::manned(placed, &[7]))]);
        let after = HEAD_AT + super::HEAD_WORDS;
        assert_eq!(words[HEAD_AT + 8] & 1, 1, "marked");
        assert_eq!(words[after..after + 3], [141, 0, super::pack((30, 44))], "its place");
        let mut blank = words.clone();
        blank[after..after + 3].fill(0);
        assert!(refused(&blank), "a mark names a place");
    }

    /// A group with every transport it has room for (`FERRIES_MAX`) reads back from its words. A
    /// save made when there was room for 48 names them by the same numbers, from 53 to 100.
    #[test]
    fn a_full_group_of_transports_survives_its_words() {
        use super::{FERRIES, FERRIES_MAX, MORE};
        use crate::computer::transport_group::BY_SEA;
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let waiting = Head { carrier: BY_SEA, requested: true, ..Head::EMPTY };
        let subs: std::vec::Vec<(usize, SubGroup)> =
            (FERRIES..MORE).map(|place| (place, SubGroup::from(waiting))).collect();
        let words = round_trip(group, &subs);
        assert_eq!(words[2] & 0xff, u32::try_from(FERRIES_MAX).unwrap(), "every one of them");
        let older = round_trip(group, &subs[..48]);
        let length = (older.len() - 3) / 48;
        let places: std::vec::Vec<u32> = older[3..].chunks(length).map(|sub| sub[0]).collect();
        assert_eq!(places, (53..=100).collect::<std::vec::Vec<u32>>(), "the same numbers");
    }

    /// The places past a byte read back from their words, with a partner and a push's number as far
    /// and an order waiting: the first and the last of every type's, a land one and the transport
    /// it crosses with. A place that fits a byte is still a byte, as every older save wrote it, and
    /// the word that follows a far one names no near one.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "one sub-group, in a test")]
    fn places_past_a_byte_survive_their_words() {
        use super::{FAR_PLACE, FERRIES, MORE, Posted, SUBS, places_of};
        use crate::computer::transport_group::BY_SEA;
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let far = MORE + 60;
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        let head = |id: u32| Head { id, requested: true, ordinal: 511, ..Head::EMPTY };
        let ferry = Head { carrier: BY_SEA, passage: 2, partner: named(far), ..head(1) };
        let crossing = Head { partner: named(SUBS - 1), ..head(2) };
        let mut subs = std::vec::Vec::new();
        subs.push((FERRIES, SubGroup::from(ferry)));
        subs.push((far, SubGroup::from(crossing)));
        for kind in [0, 1, 2, 5, 6, 7, 8] {
            let last = places_of(kind).last().expect("some places");
            subs.push((last, SubGroup::from(Head { partner: named(MORE), ..head(3) })));
        }
        subs.sort_by_key(|(place, _)| *place);
        let words = round_trip(group, &subs);
        assert_eq!(words[2] & 0xff, 9, "each of them");
        let near = round_trip(group, &[(MORE, SubGroup::from(head(2)))]);
        assert_eq!(near[3] & 0xff, u32::try_from(MORE).unwrap(), "in the word itself");
        let mut wrong = round_trip(group, &[(FAR_PLACE, SubGroup::from(head(2)))]);
        assert_eq!((wrong[3] & 0xff, wrong[4]), (255, 255), "in a word of its own");
        wrong[4] = 254;
        assert!(refused(&wrong), "a place that a byte holds");
        let orders = [(SUBS - 1, Posted::Remove), (FERRIES, Posted::Split)];
        let words = round_trip_waiting(group, &subs, &orders);
        let last = u32::try_from(SUBS - 1).unwrap().to_le_bytes();
        let removal = u32::from_le_bytes([last[0], 0, last[1], 0]) | Posted::Remove.word() << 8;
        assert_eq!(words[3], removal, "the first order, its place about its kind");
    }

    /// The walks over the members give a sub-group longer than their small room, and longer than
    /// the 512 the port held before 2026-12-23, what they give a short one of the same units: its
    /// position and box, asked where it is kept too, the area most stand in, and slot 83's order.
    #[test]
    fn a_long_sub_group_walks_as_a_short_one() {
        use super::{FEW_MEMBERS, locate, most_common_area, position_at};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(11);
        let spots = [(28.5, 32.5), (33.5, 29.5), (30.5, 36.5), (36.5, 31.5), (32.5, 32.5)];
        let ids = spots.map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
        let kept = [600, FEW_MEMBERS, ids.len()].map(|count| {
            let listed: std::vec::Vec<u32> = ids.iter().copied().cycle().take(count).collect();
            let mut sub = SubGroup::manned(Head { id: 9, ..Head::EMPTY }, &listed);
            crate::computer::member_order::sort(&world, &mut sub);
            assert_eq!(sub.members.len(), count, "each member kept");
            assert!(sub.members.iter().all(|m| ids.contains(&m.id)), "the same units");
            sub.members = super::List::of(&SubGroup::manned(Head::EMPTY, &listed).members);
            let area = most_common_area(&world, &sub.members);
            world.groups.begin(1, 0, Group { mission: Some(Mission::Attack), ..Group::default() });
            world.groups.put((1, 0, super::LAND), &sub);
            let found = locate(&world, 50, &mut sub, true);
            assert_eq!(position_at(&mut world, 50, (1, 0, super::LAND)), found.0, "in place");
            let asked = world.groups.sub((1, 0, super::LAND));
            assert!(asked == sub, "the cache and the box written where it is kept");
            (found, sub.low, sub.high, area)
        });
        assert_eq!(kept[0], kept[2], "six hundred as five");
        assert_eq!(kept[1], kept[2], "as many as the small room");
        assert!(kept[0].0.1, "found from the members");
    }

    /// A sub-group with as many members and slots as it has room for reads back from its words,
    /// their counts where a shorter one's have always been, and none of them is refused.
    #[test]
    fn a_full_sub_group_survives_its_words() {
        use super::{MEMBERS_MAX, SLOTS_MAX, Slot, longest_request};
        // Eight seats at NeoEE's highest limit; the room before 2026-12-23 was 512.
        assert_eq!(longest_request(500), 951);
        let ids: std::vec::Vec<u32> = (1..).take(MEMBERS_MAX).collect();
        let mut sub = SubGroup::manned(Head { requested: true, ..Head::EMPTY }, &ids);
        for class in (1..).take(SLOTS_MAX) {
            assert!(sub.slots.push(Slot::of_class(class)), "room");
        }
        assert!(!sub.slots.push(Slot::of_class(1)), "no more");
        sub.slots = super::List::of(&sub.slots);
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let words = round_trip(group, &std::vec![(super::LAND, sub)]);
        assert_eq!(words[3] >> 8 & 0xfff, u32::try_from(MEMBERS_MAX).unwrap(), "each member");
        assert_eq!(words[3] >> 20, u32::try_from(SLOTS_MAX).unwrap(), "each slot");
    }

    /// The words of `group` with `subs`, which must read back as the same group.
    fn round_trip(group: Group, subs: &[(usize, SubGroup)]) -> std::vec::Vec<u32> {
        round_trip_waiting(group, subs, &[])
    }

    /// [`round_trip`] with `orders` waiting in its queue, each by the sub-group's place.
    // Its groups in a frame of its own: a test's would otherwise hold those of every call.
    #[inline(never)]
    fn round_trip_waiting(
        group: Group,
        subs: &[(usize, SubGroup)],
        orders: &[(usize, super::Posted)],
    ) -> std::vec::Vec<u32> {
        with_room(|| {
            // One at a time: a pair is built apart and then copied, twice the stack.
            let mut made = Groups::new();
            let mut back = Groups::new();
            made.make((1, 0), group, subs);
            orders.iter().for_each(|(place, order)| made.post((1, 0, *place), *order));
            let words: std::vec::Vec<u32> = made.words(1, 0).collect();
            assert!(read(&mut back, &words, true), "words of a group");
            assert!(back.posted(1, 0).eq(made.posted(1, 0)), "the orders waiting");
            assert!(back == made, "the same group back");
            assert!(back.words(1, 0).eq(words.iter().copied()), "and the same words");
            words
        })
    }

    /// Runs `act` on a thread with room for every player's groups several times over: a debug build
    /// passes them by value through more than one frame, and a test's own thread holds few.
    fn with_room<R: Send>(act: impl FnOnce() -> R + Send) -> R {
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(192 << 20);
            thread.spawn_scoped(scope, act).unwrap().join().unwrap()
        })
    }

    /// Whether `words` are a group's, all of them; it is put in `groups` when `write`.
    fn read(groups: &mut Groups, words: &[u32], write: bool) -> bool {
        let mut words = words.iter().copied();
        let room = groups.take_words((1, 0), &mut || words.next().ok_or(()), write);
        room.is_ok_and(|room| room.is_some()) && words.next().is_none()
    }

    /// The groups `words` make, read back.
    // Its groups in a frame of its own, and handed over on the heap: a test's frame would
    // otherwise hold them beside its world's.
    #[inline(never)]
    fn read_back(words: &[u32]) -> std::boxed::Box<Groups> {
        with_room(|| {
            let mut back = std::boxed::Box::new(Groups::new());
            assert!(read(&mut back, words, true), "read back");
            back
        })
    }

    /// Whether `words` are no group's.
    // Its groups in a frame of its own: a test's would otherwise hold those of every call.
    #[inline(never)]
    fn refused(words: &[u32]) -> bool {
        with_room(|| !read(&mut Groups::new(), words, false))
    }

    /// Where the head of the first sub-group begins among a group's words.
    const HEAD_AT: usize = 4;

    /// Lists of more than 32 enemies and structures (00448011 keeps the whole query) are kept
    /// whole by a save, each enemy with its crowd, and those that fit take the words they always
    /// did; cut short, or with a crowd no list makes, they are refused. So are lists and counts
    /// past a byte, whose near counts' high bytes follow, and none when there is nothing in them.
    #[test]
    fn long_enemy_lists_survive_their_words() {
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let of = |enemies: u16, structures: u16| {
            let head = Head { enemy_count: enemies, structure_count: structures, ..Head::EMPTY };
            let mut sub = SubGroup::manned(head, &[7]);
            for at in 0..usize::from(enemies) {
                (sub.enemies[at], sub.crowds[at]) = (u32::try_from(100 + at).unwrap(), 3);
            }
            for at in 0..usize::from(structures) {
                sub.structures[at] = u32::try_from(900 + at).unwrap();
            }
            sub
        };
        let short = round_trip(group, &std::vec![(super::LAND, of(32, 32))]);
        let long = round_trip(group, &std::vec![(super::LAND, of(255, 40))]);
        assert_eq!(long.len(), short.len() + 2 * 223 + 8, "what is past 32 alone follows");
        // Lists that fitted before version 309 keep every word: the count on top, nothing in the
        // bytes that now take a longer one's, no mark.
        let state = u32::from(Head::EMPTY.state);
        let second = HEAD_AT + super::STRUCTURES_AT + super::NEAR_ENEMIES;
        assert_eq!((long[HEAD_AT], long[second]), (255 << 24 | state, 40), "as version 307");
        assert!(refused(&long[..long.len() - 1]), "cut short");
        let mut bad = long.clone();
        bad[HEAD_AT + super::HEAD_WORDS + 1] = 5000;
        assert!(refused(&bad), "more others than a list holds");
        let longer = round_trip(group, &std::vec![(super::LAND, of(700, 300))]);
        assert_eq!(longer.len(), short.len() + 2 * 668 + 268, "every one of them");
        let mut wide = of(700, 300);
        (wide.crowds[1], wide.crowds[40], wide.makeup[2]) = (300, 299, 650);
        let wide = round_trip(group, &std::vec![(super::LAND, wide)]);
        assert_eq!(wide.len(), longer.len() + super::CROWD_WORDS, "the high bytes after");
        let mut bad = wide.clone();
        let high = HEAD_AT + super::HEAD_WORDS + 2 * 668 + 268;
        bad[high..high + super::CROWD_WORDS].fill(0);
        assert!(refused(&bad), "marked wide with nothing in it");
    }

    /// A route of more than 32 legs (0045d663's vector has no bound) is kept whole by a save,
    /// and the words of one that fits are as long as ever; one that claims more tiles than it
    /// has is refused.
    #[test]
    fn a_long_route_survives_its_words() {
        let length = |legs: u16| {
            // A route found and not yet read counts its tiles as its legs are counted.
            let asked = super::super::land_route::LOADED;
            let mut head = Head { legs, query: asked, done: true, found: legs, ..Head::EMPTY };
            for (tile, x) in head.route.iter_mut().zip(1..=legs) {
                *tile = (x, 2 * x);
            }
            let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
            let subs = std::vec![(super::LAND, SubGroup::manned(head, &[7]))];
            let mut words = round_trip(group, &subs);
            let back = read_back(&words);
            let view = back.view((1, 0, super::LAND));
            assert_eq!(view.route, head.route, "{legs} legs back");
            assert_eq!((view.legs, view.found), (legs, legs), "their counts");
            let length = words.len();
            let at = words.iter().position(|w| *w == 33 << 16 | 66);
            if let Some(at) = at {
                words[at + usize::from(legs) - 33] = 0;
                assert!(refused(&words), "a last tile that is none");
            }
            length
        };
        assert_eq!(length(0), length(32), "the first ones always there");
        assert_eq!((length(33), length(100)), (length(32) + 1, length(32) + 68), "then each");
        let most = super::LEGS_MAX;
        let counted = [256, 1023, most].map(|legs| length(u16::try_from(legs).unwrap()));
        assert_eq!(counted, [256, 1023, most].map(|legs| length(32) + legs - 32), "past a byte");
    }

    /// A group survives its words; a state, a unit state or a mission no group holds is
    /// refused.
    #[test]
    fn groups_round_trip() {
        let first = Member {
            id: 7,
            state: UNIT_ATTACK,
            due_ms: 4000,
            retarget_ms: 9000,
            target: Some(3),
            ..Member::default()
        };
        let looking = Member { id: 11, state: super::UNIT_LOOK, outcome: 1, missed: true, ..first };
        let members = [first, Member { id: 9, ..Member::default() }, looking];
        let mut enemies = [0u32; super::ENEMIES_MAX];
        enemies[0] = 3;
        let land = SubGroup {
            head: Head {
                state: FIGHT,
                enemy_count: 1,
                kind: KIND_ATTACK,
                active: true,
                next_ms: 3500,
                scan_ms: 4500,
                point: (4, 5),
                location: (4, 5),
                ..Head::EMPTY
            },
            enemies,
            members: super::List::of(&members),
            ..SubGroup::default()
        };
        let mut land = routed(land);
        land.aggressiveness = Aggressiveness(7);
        let mut air = land.clone();
        air.members = super::List::of(&members[..1]);
        (air.state, air.kind, air.mode) = (APPROACH, KIND_DEFEND, 2);
        (air.crossing, air.landing, air.far) = (false, (0, 0), (0, 0));
        (air.partner, air.passage) = (0, 0);
        let sea = Head { state: super::GATHER, rally_ms: 31_000, formation: 10, ..land.head };
        let mut sea = SubGroup::asking(sea, &[21, 22], &[]);
        // Open slots among the filled ones, one of them not yet ordered.
        sea.slots.insert(1, super::Slot::of_class(5));
        sea.slots.push(super::Slot { ordered: true, ..super::Slot::of_class(6) });
        let group = Group {
            mission: Some(Mission::Attack),
            enemy: 2,
            point: (6, 6),
            finished: true,
            ..Group::default()
        };
        let mut split = land.clone();
        split.splits = 1;
        let kinds = [&sea, &land, &air, &split, &land, &sea, &land, &sea];
        let subs: std::vec::Vec<_> = kinds.into_iter().cloned().enumerate().collect();
        let words = round_trip(group, &subs);
        // The sea's comes first, with no member and four slots; land's after it.
        let land = HEAD_AT + super::HEAD_WORDS + 4 * super::SLOT_WORDS + 1;
        let bad = |at: usize, word: u32| {
            let mut bad = words.clone();
            bad[at] = word;
            refused(&bad)
        };
        assert!(!bad(land, words[land]), "land's head there");
        assert!(bad(land, 1003), "an unknown state");
        assert!(bad(land + super::HEAD_WORDS + 1, 801), "an unknown unit state");
        assert!(bad(land + super::HEAD_WORDS + 1, 3 << 16), "an unknown outcome");
        assert!(bad(0, 4), "an unknown mission");
        assert!(bad(0, 0x80), "a free slot finished");
        assert!(bad(HEAD_AT + 8, 0), "slots without a request");
        assert!(bad(2, 9), "more sub-groups than the words hold");
        assert!(bad(HEAD_AT - 1, words[HEAD_AT - 1] | 7), "places out of order");
        assert!(refused(&words[..words.len() - 1]), "cut short");
    }

    /// The drift is measured from the middle of the members' box (slot 40, 0045c4fe), not from a
    /// member's tile, and settling (slot 48, 0045c762) allows six waypoints ahead, or two for a
    /// unit faster than 13.
    #[test]
    fn drift_and_settling_read_the_members() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(1);
        let first = world.spawn(1, 1, 24.5, 34.5, None).unwrap();
        let second = world.spawn(1, 1, 35.5, 38.5, None).unwrap();
        let mut sub = SubGroup::crew(Head { active: true, ..Head::EMPTY }, 2);
        sub.members[0] = Member { id: first, ..Member::default() };
        sub.members[1] = Member { id: second, ..Member::default() };
        assert_eq!(super::units_centre(&world, &sub), (29, 36), "truncated");
        assert!(super::settled(&world, &sub), "standing");
        let index = world.index_of(second).unwrap();
        (world.unit_mut(index).waypoint_count, world.unit_mut(index).waypoint_next) = (6, 0);
        assert!(super::settled(&world, &sub), "six ahead");
        world.unit_mut(index).waypoint_count = 7;
        assert!(!super::settled(&world, &sub), "seven ahead");
        // Made anew this tick, the record still names the old unit, which its kill stopped (sea
        // game 842, tick 4,782).
        world.unit_mut(index).rebuilt = true;
        assert!(super::settled(&world, &sub), "the old one has none ahead");
        world.unit_mut(index).rebuilt = false;
        world.unit_mut(index).action = 9003;
        assert!(super::settled(&world, &sub), "an action that counts");
        world.unit_mut(index).held = true;
        let off = ((super::OFF_MAP + 24) / 2, (super::OFF_MAP + 34) / 2);
        assert_eq!(super::units_centre(&world, &sub), off, "off the map");
    }

    /// A rallying unit has arrived in the point's sector, at Idle, or with fewer than 11
    /// waypoints left (00459add), and by nothing else: one on a long path with an attack for a
    /// goal keeps the rally waiting, as one with a place to go does.
    #[test]
    fn a_rally_waits_for_a_unit_on_a_long_chase() {
        use crate::behavior::{Goal, Target, action};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 24.5, 34.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let own = crate::computer::sectors::sector_of(&world, (24, 34));
        let far = crate::computer::sectors::sector_of(&world, (50, 34));
        assert!(own.is_some() && far.is_some() && own != far, "two sectors");
        let unit = world.unit_mut(index);
        unit.goal = Goal { target: Target::None, player: false, attempts: 0 };
        (unit.action, unit.waypoint_count, unit.waypoint_next) = (action::ADVANCE, 11, 0);
        let asked = |world: &crate::world::World<'_>, sector| {
            super::has_arrived(world, sector, world.unit(id).unwrap())
        };
        assert!(!asked(&world, far), "eleven ahead, whatever its goal");
        assert!(asked(&world, own), "in the sector");
        world.unit_mut(index).held = true;
        assert!(!asked(&world, own), "off the map, in no sector (005ef8a8, 00425fd4)");
        world.unit_mut(index).held = false;
        world.unit_mut(index).waypoint_count = 10;
        assert!(asked(&world, far), "ten ahead");
        world.unit_mut(index).waypoint_count = 11;
        world.unit_mut(index).action = action::IDLE;
        assert!(asked(&world, far), "at Idle");
    }

    /// A sub-group that lost every member while a request for more stands (`emptied` frees it
    /// only with no slot left either) is still asked whether it has settled and whether it has
    /// reached its point: with no unit to disagree, `settled` holds and `reached` asks only
    /// the position (a long game reached this with the checks that wanted a member).
    #[test]
    fn a_sub_group_with_no_member_is_still_asked_where_it_stands() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let world = fixture.world(1);
        let mut sub = SubGroup::default();
        assert_eq!(sub.count(), 0, "nobody");
        assert!(super::settled(&world, &sub), "no unit is unsettled");
        let _ = super::reached(&world, 0, &mut sub, false);
        let _ = super::reached(&world, 0, &mut sub, true);
        assert_eq!(sub.count(), 0, "still nobody");
    }

    /// A request's surplus, every way its share can stand and the object its point names go
    /// through the words of a save; a closed one that counts none too many, or a surplus of no
    /// request, is no game's.
    #[test]
    fn a_surplus_and_a_named_point_read_back() {
        use super::Emptied;
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let named = super::LocationObject::Area { id: 7 };
        for surplus in [1, 31, 32, u16::try_from(super::SLOTS_MAX).unwrap()] {
            for emptied in [Emptied::Unfilled, Emptied::Closed] {
                let head = Head {
                    id: 3,
                    surplus,
                    emptied,
                    point_object: named,
                    state: super::GATHER,
                    ..Head::EMPTY
                };
                let head = Head { aggressiveness: Aggressiveness(5), ..head };
                let sub = SubGroup::asking(head, &[9, 8], &[]);
                let words = round_trip(group, &std::vec![(super::LAND, sub)]);
                let request = HEAD_AT + 8;
                let mut none = words.clone();
                none[request] &= !(0x1f << 11);
                none[request + 1] &= !(0xff << 24);
                assert_eq!(refused(&none), emptied == Emptied::Closed, "closed by nothing");
            }
        }
    }

    /// An order can kill the unit it is given to, an airplane with nowhere to land, in the middle
    /// of its sub-group's own update (a campaign's, at tick 5). The unit leaves at once, and the
    /// copy the update works on lets it go too, there and as it is put back: its last record as a
    /// member, or its slot, and no one else's; a point off the map becomes where the others stand.
    /// A copy put back with nobody lost since stays as it is, a dead member and all.
    #[test]
    fn a_unit_its_own_order_kills_is_gone_from_the_update() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let ids = [24.5, 26.5, 28.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let twice = [ids[0], ids[1], ids[2], ids[1]];
        let subs = std::vec![(super::LAND, SubGroup::manned(Head::EMPTY, &twice))];
        world.groups.make((1, 0), group, &subs);
        let at = (1, 0, super::LAND);
        let mut sub = world.groups.sub(at);
        assert!(super::drop_member(&mut world, 1, ids[1]), "lost while it is updated");
        let left = |sub: &SubGroup| sub.members.iter().map(|m| m.id).collect::<std::vec::Vec<_>>();
        assert_eq!(left(&sub).len(), 4, "the copy has not heard");
        sub.wait_ms = 77;
        world.groups.put(at, &sub);
        let kept = world.groups.sub(at);
        assert_eq!(
            (left(&kept), kept.wait_ms),
            (std::vec![ids[0], ids[1], ids[2]], 77),
            "one record"
        );
        assert!(super::on_map(&world, kept.point), "slot 81's point");
        world.groups.follow(at, &mut sub);
        assert!(sub == kept, "the copy as it was put back");
        let index = world.index_of(ids[0]).unwrap();
        world.unit_mut(index).alive = false;
        world.groups.put(at, &sub);
        assert_eq!(world.groups.view(at).count(), 3, "nobody lost since");
        let asking = SubGroup::asking(Head { id: 4, ..Head::EMPTY }, &ids, &[]);
        world.groups.put((1, 0, super::SEA), &asking);
        let copy = world.groups.sub((1, 0, super::SEA));
        assert!(crate::computer::personnel::release_requests(&mut world, 1, ids[2]), "let go");
        world.groups.put((1, 0, super::SEA), &copy);
        assert_eq!(world.groups.view((1, 0, super::SEA)).held_list(), ids[..2], "its slot too");
    }

    /// The orders waiting are kept for each group in the order they came (`FUN_004562c0`), with
    /// room for the removal and a split of every sub-group a player keeps, and they follow their
    /// group when the queue turns, two slots change places or a group before it goes.
    #[test]
    fn the_orders_waiting_follow_their_group() {
        use super::Posted;
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let world = fixture.world(1);
        let groups = &mut *world.groups;
        for slot in 0..4 {
            groups.begin(1, slot, Group { mission: Some(Mission::Attack), ..Group::default() });
        }
        for place in 0..super::store::KEPT_MAX {
            groups.post((1, 1 + place % 3, place), Posted::Split);
            groups.post((1, 1 + place % 3, place), Posted::Remove);
            groups.post((1, 1 + place % 3, place), Posted::Remove);
        }
        let of = |third: usize| {
            let places = (0..super::store::KEPT_MAX).filter(move |place| place % 3 == third);
            places.flat_map(|place| {
                let place = u16::try_from(place).unwrap();
                [(place, Posted::Split), (place, Posted::Remove)]
            })
        };
        assert!((0..3).all(|third| groups.posted(1, 1 + third).eq(of(third))), "each group's");
        groups.rotate_left(1, 4, 1);
        assert!((0..3).all(|third| groups.posted(1, third).eq(of(third))), "turned");
        groups.swap(1, 0, 3);
        assert!(groups.posted(1, 3).eq(of(0)) && groups.posted(1, 0).next().is_none(), "moved");
        groups.clear(1, 1);
        assert!(groups.posted(1, 1).next().is_none(), "gone with its group");
        assert_eq!(groups.next_posted(1, 2), Some((2, Posted::Split)), "the first");
        groups.cancel_posted((1, 2, 2));
        assert!(groups.posted(1, 2).eq(of(2).skip(2)), "the rest of it cancelled");
        assert!(groups.posted(1, 3).eq(of(0)), "no other's");
    }

    /// The commander's budget and its clean-up (004516c6): past 35 orders only the first share
    /// of the groups has a turn, and an empty group stays in the queue, a new one going
    /// after it, until its update finds it finished and then the 45 s are over or the player's
    /// list is empty, which a body not yet deleted keeps it from being.
    #[test]
    fn finished_groups_wait_for_the_clean_up() {
        use crate::computer::{Attribute, Computers, Difficulty, Roster};
        assert!(super::has_turn(34, 5, 2) && super::has_turn(90, 1, 2), "orders left, or a share");
        assert!(!super::has_turn(35, 2, 2), "the rest go first at the next think");
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let only = world.spawn(1, 1, 15.5, 15.5, None).unwrap();
        world.ensure_sub_sectors();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let finished = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        for slot in 0..super::GROUPS_MAX {
            assert_eq!(super::free_slot(&world, 1), slot, "after the last, finished or not");
            world.groups.begin(1, slot, finished);
        }
        computer.sweep_ms = 10_000;
        computers.update_groups(&mut computer, &mut world, 10_000);
        assert!(world.groups.of(1).iter().all(|g| g.mission.is_some() && g.finished), "not yet");
        computers.update_groups(&mut computer, &mut world, 10_001);
        assert!(world.groups.of(1).iter().all(|g| g.mission.is_none()), "cleared away");
        assert_eq!(computer.sweep_ms, 55_001, "45 s on");
        world.groups.begin(1, 0, finished);
        let index = world.index_of(only).unwrap();
        world.unit_mut(index).alive = false;
        computers.update_groups(&mut computer, &mut world, 10_002);
        assert!(world.groups.group(1, 0).mission.is_some(), "its body still listed");
        world.list_remove(index);
        computers.update_groups(&mut computer, &mut world, 10_003);
        assert!(world.groups.group(1, 0).mission.is_none(), "at once with nothing listed");
        // Empty and not yet updated, as after a load: the clean-up takes it too.
        world.groups.begin(1, 0, Group { finished: false, ..finished });
        super::clear_finished(&mut world, 1);
        assert!(world.groups.group(1, 0).mission.is_none(), "no sub-group");
    }

    /// The commander's queue turns one group at a time (004516c6), so a group the update of one
    /// of three makes waits in front of its maker once the round is over: made by the first, it
    /// is the front of the next think; made by the second, it comes after the first alone.
    #[test]
    fn a_group_made_in_an_update_goes_before_its_maker() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let group = |enemy| Group { mission: Some(Mission::Attack), enemy, ..Group::default() };
        for (maker, order) in [(0, [9, 1, 2, 3]), (1, [1, 9, 2, 3]), (2, [1, 2, 9, 3])] {
            for enemy in 1..=3u8 {
                world.groups.begin(1, usize::from(enemy) - 1, group(enemy));
            }
            for turn in 0..3 {
                if turn == maker {
                    let slot = super::free_slot(&world, 1);
                    world.groups.begin(1, slot, group(9));
                }
                super::turn_queue(&mut world, 1);
            }
            let found = [0, 1, 2, 3].map(|slot| world.groups.group(1, slot).enemy);
            assert_eq!(found, order, "made by the turn {maker}");
            (0..4).for_each(|slot| world.groups.clear(1, slot));
        }
    }

    /// A sub-group's step counts the players in use (`DAT_009183cc`), not the slots a file's
    /// world keeps. Seen 2026-12-22 against the original in a saved game of nine players and
    /// seventeen slots, where the port's units chose again 4 s late.
    #[test]
    fn a_step_counts_the_players_in_use() {
        use crate::computer::{Attribute, Computers, Difficulty, Roster};
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 4;
        let mut world = fixture.world(1);
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let computer = computers.computer(&world, 1);
        assert_eq!(computers.group_step(&computer, &world, 0).players, 4, "every slot");
        world.set_players_in_use(3);
        assert_eq!(computers.group_step(&computer, &world, 0).players, 3, "those in use");
        // A post is against the group's player, kept with the task where an area's group may be
        // given another; so a task from outside is not remembered past it.
        let mut step = computers.group_step(&computer, &world, 0);
        step.slot = 0;
        let mission = Some(Mission::Attack);
        world.groups.begin(1, 0, Group { mission, enemy: 2, ..Group::default() });
        let mut sub = SubGroup::EMPTY;
        sub.enemy = Some(3);
        let theirs = super::posted_player(&world, &step);
        super::assign(&mut sub, (super::KIND_REGION, 0), (5, 5), theirs);
        assert_eq!(sub.enemy, None, "the group's");
        world.groups.group_mut(1, 0).area = 7;
        assert_eq!(super::posted_player(&world, &step), Some(2), "an area's as it is now");
    }

    /// A member standing with no hit points, as a priest won over at its death can, takes no order
    /// (004447a1, 0045cbea), and the position leaves it out while another can answer (0045a524);
    /// alone, it is taken.
    #[test]
    fn a_member_standing_with_no_hit_points_takes_no_order() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(4);
        let spent = world.spawn(1, 1, 14.5, 16.5, None).unwrap();
        let other = world.spawn(1, 1, 12.5, 15.5, None).unwrap();
        assert!(super::available(&world, 1, spent), "with hit points");
        let index = world.index_of(spent).unwrap();
        world.unit_mut(index).hit_points = 0;
        assert!(world.unit(spent).unwrap().alive, "it stands");
        assert!(!super::available(&world, 1, spent), "no order");
        let mut sub = SubGroup::default();
        sub.members.push(Member { id: spent, ..Member::default() });
        assert_eq!(super::position(&world, 1000, &mut sub, true), (14, 16), "with none, all");
        sub.members.push(Member { id: other, ..Member::default() });
        assert_eq!(super::position(&world, 1000, &mut sub, true), (12, 15), "the other's alone");
    }

    /// The diplomacy trigger effect's answer (slot 22, 0043033e, to slot 9, 0045a01e): the groups
    /// against the player made an ally stand by, their living members marked, and other groups do
    /// not. A member standing by takes no order, the position leaves it out while another can
    /// answer (and takes it when none can), and its own update and timer stop. The marks survive
    /// the words.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn groups_against_a_new_ally_stand_by() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 4;
        let mut world = fixture.world(1);
        let near = world.spawn(1, 1, 15.5, 15.5, None).unwrap();
        let far = world.spawn(1, 1, 22.5, 15.5, None).unwrap();
        let land = SubGroup::manned(Head { point: (3, 3), ..Head::EMPTY }, &[near]);
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.make((1, 0), group, &[(super::LAND, land)]);
        let other = SubGroup::manned(Head { point: (4, 4), ..Head::EMPTY }, &[far]);
        world.groups.make((1, 1), Group { enemy: 3, ..group }, &[(super::LAND, other)]);
        let before = *world.groups.group(1, 1);
        // Its clean-up takes a group with no sub-group (0045113f, from 004510f2).
        world.groups.begin(1, 2, Group { enemy: 3, ..group });
        super::stand_by(&mut world, 1, 2);
        assert_eq!(*world.groups.group(1, 1), before, "another war goes on");
        assert!(world.groups.group(1, 2).mission.is_none(), "nothing in it");
        let mut sub = world.groups.sub((1, 0, super::LAND));
        assert!(sub.standby && sub.members[0].standby, "standing by");
        assert!(!world.groups.sub((1, 0, super::AIR)).standby, "nobody there to stand by");
        let words: std::vec::Vec<u32> = world.groups.words(1, 0).collect();
        let back = read_back(&words);
        assert_eq!(back.sub((1, 0, super::LAND)), sub, "the marks are saved");
        assert!(!super::ready(&world, 1, &sub.members[0]), "no order");
        // With every member standing by, the second pass lists them all.
        assert_eq!(super::locate(&world, 0, &mut sub, true), ((15, 15), true), "nobody else");
        sub.members.push(Member { id: far, ..Member::default() });
        assert!(super::ready(&world, 1, &sub.members[1]), "a later member takes orders");
        assert_eq!(super::locate(&world, 0, &mut sub, true), ((22, 15), true), "it answers alone");
    }

    /// The places of the sub-group types (`GetSubGroupKindForClass_00455986`): 0, 1, 2, 5 and 6
    /// have one, the transports (3, 4) and the weather objects (7, 8) one each; the helicopters run
    /// land's machine and the submarines the sea's. The types' places hold
    /// every place of a group between them once, each of its type's machine.
    #[test]
    fn every_type_has_its_place_and_machine() {
        use super::{AIR, HELICOPTER, SEA, SUBMARINE, place_of, places_of, type_at};
        let places = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 100].map(place_of);
        let (land, sea, air) = (Some(super::LAND), Some(SEA), Some(AIR));
        let (helicopter, submarine) = (Some(HELICOPTER), Some(SUBMARINE));
        let storms = (Some(super::HURRICANE), Some(super::STORM));
        let wanted = [land, sea, air, None, None, helicopter, submarine, storms.0, storms.1, None];
        assert_eq!(places, wanted);
        assert_eq!((type_at(HELICOPTER), type_at(SUBMARINE)), (super::LAND, SEA));
        let mut seen = [0u8; super::SUBS];
        let machines = [(0, super::LAND), (1, SEA), (2, AIR), (5, super::LAND), (6, SEA)];
        for (kind, machine) in machines.into_iter().chain([(7, SEA), (8, super::LAND)]) {
            for place in places_of(kind) {
                seen[place] += 1;
                assert_eq!(type_at(place), machine, "place {place} of type {kind}");
                assert!(!super::is_ferry(place), "place {place}");
                assert_eq!(super::is_helicopter(place), [5, 8].contains(&kind), "place {place}");
                assert_eq!(super::is_storm(place), kind >= 7, "place {place}");
                assert_eq!(super::is_submarine(place), kind == 6, "place {place}");
            }
        }
        for place in places_of(3) {
            assert!(super::is_ferry(place), "place {place}");
            seen[place] += 1;
        }
        let counts = [0u8, 1, 2, 5, 6, 7, 8].map(|kind| places_of(kind).count());
        let (most, storms) = (super::TYPE_PLACES, 1 + super::MORE_STORMS);
        assert_eq!(counts, [most, most, most, most, most, storms, storms], "as many of each");
        assert_eq!(seen, [1; super::SUBS], "each once");
    }

    /// A sub-group that disbands stands in 1002 until the group's other sub-groups have updated
    /// (slot 88 posts the order of kind 1, 0045cc81; `RemoveSubGroup` 00455790 runs it): a unit
    /// it hands back fills the open slot of another's request only then. Its route query is
    /// cancelled with it (0045a1b0), as it is when its last unit dies.
    #[test]
    fn a_disbanding_sub_group_goes_once_the_others_updated() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        let id = world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let going = SubGroup::manned(Head { state: super::DISBAND, ..Head::EMPTY }, &[id]);
        let gathering = Head { state: super::GATHER, expiry_ms: u32::MAX, ..Head::EMPTY };
        let waiting = SubGroup::asking(gathering, &[], &[1]);
        let subs = std::vec![(super::SPLIT, going), (super::LAND, waiting)];
        world.groups.make((1, 0), group, &subs);
        let mut step = step(super::LAND, 1000);
        super::run_posted(&mut world, &mut step, 0);
        assert_eq!(world.groups.view((1, 0, super::SPLIT)).count(), 1, "still there");
        world.groups.post((1, 0, super::SPLIT), super::Posted::Remove);
        super::run_posted(&mut world, &mut step, 0);
        assert!(!world.groups.view((1, 0, super::SPLIT)).occupied(), "removed");
        let held = world.groups.view((1, 0, super::LAND)).held_list();
        assert_eq!(held, [id], "its unit fills the open slot");
    }

    /// A disbanded area group's members join their area's groups again from the first
    /// (`Disband` 0045b4fb): the new sub-group is made for the first, whose tile is its point
    /// and where the others are sent. In the oracle's mixed game 311 (tick 11,137) the port
    /// went from the last, so its javelins gathered elsewhere and one was missed by an arrow.
    #[test]
    fn a_disbanded_guards_members_join_again_from_the_first() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        world.analyze_map();
        let ids = [22.5, 28.5, 34.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
        let area = world.area_at((22, 30));
        assert!(area != 0, "land");
        let going = SubGroup::manned(Head::EMPTY, &ids);
        super::Released::of(going.view()).hand_back(&mut world, (1, area));
        let sub = world.groups.sub((1, 0, super::LAND));
        let order: std::vec::Vec<u32> = sub.members.iter().map(|m| m.id).collect();
        assert_eq!(order, ids, "in the order they stood");
        assert_eq!(sub.point, (22, 30), "the first one's tile");
    }

    /// A unit's death empties its sub-group, which stands in the vector until its group's next
    /// update runs the order it posted (`RemoveUnit` 004570e5, `FUN_004562c0`); the order and
    /// the sub-group are saved between. The removal lets its transport go (00447079) and cancels
    /// the splits still waiting (00455790).
    #[test]
    fn an_emptied_sub_group_waits_for_its_removal() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        let id = world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let partner = |place: usize| u16::try_from(place + 1).unwrap();
        let head = Head { id: 5, partner: partner(super::FERRIES), ..Head::EMPTY };
        let sea = Head {
            id: 6,
            partner: partner(super::LAND),
            carrier: crate::computer::transport_group::BY_SEA,
            requested: true,
            ..Head::EMPTY
        };
        let subs = std::vec![
            (super::LAND, SubGroup::manned(head, &[id])),
            (super::FERRIES, SubGroup::from(sea)),
        ];
        world.groups.make((1, 0), group, &subs);
        assert!(super::drop_member(&mut world, 1, id), "held");
        assert!(!super::drop_member(&mut world, 1, id), "once");
        let at = (1, 0, super::LAND);
        assert!(world.groups.view(at).occupied(), "still in the vector");
        world.groups.post(at, super::Posted::Split);
        world.groups.post(at, super::Posted::Remove);
        let place = u16::try_from(super::LAND).unwrap();
        let waiting = [(place, super::Posted::Remove), (place, super::Posted::Split)];
        assert!(world.groups.posted(1, 0).eq(waiting), "one removal, then the split");
        let words: std::vec::Vec<u32> = world.groups.words(1, 0).collect();
        let back = read_back(&words);
        assert!(back.posted(1, 0).eq(waiting), "the orders are saved");
        assert!(back.view(at).occupied(), "and the sub-group");
        let mut step = step(super::LAND, 1000);
        super::run_posted(&mut world, &mut step, 0);
        assert!(!world.groups.view(at).occupied(), "removed");
        assert_eq!(world.groups.view((1, 0, super::FERRIES)).partner, 0, "its transport let go");
        assert!(world.groups.posted(1, 0).next().is_none(), "the split cancelled");
    }

    /// An air transports' sub-group has the air's slot 102 (00443952, in vtable 00826818), which a
    /// member's leaving runs twice while another is left (0045d814, 0045ef36); the sea transports'
    /// has the empty one. In a game against NeoEE (powers seed 905, tick 14,952) a Chinook fell and
    /// the port's group drew nothing.
    #[test]
    fn an_air_transport_leaving_draws_as_the_air_does() {
        use crate::computer::transport_group::{BY_AIR, BY_SEA};
        let left = |place: usize, carrier: u8, by_hand: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let ids = [30.5, 32.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
            let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
            world.groups.begin(1, 1, group);
            let sub = SubGroup::manned(Head { carrier, point: (30, 30), ..Head::EMPTY }, &ids);
            world.groups.put((1, 1, place), &sub);
            let before = world.random_state();
            if by_hand {
                let rest = SubGroup::manned(Head::EMPTY, &ids[..1]);
                crate::computer::air_orders::refresh(&mut world, &rest);
                crate::computer::air_orders::refresh(&mut world, &rest);
            } else {
                assert!(super::drop_member(&mut world, 1, ids[1]), "held");
                assert_eq!(world.groups.view((1, 1, place)).count(), 1, "one left");
            }
            (before, world.random_state())
        };
        let (_, drawn) = left(super::FERRIES, BY_AIR, true);
        assert_eq!(left(super::FERRIES, BY_AIR, false).1, drawn, "slot 102 twice");
        let (before, after) = left(super::FERRIES, BY_SEA, false);
        assert_eq!(after, before, "nothing drawn by sea");
    }

    /// A unit two sub-groups of a group hold leaves from the back (004570e5): the last loses it
    /// first, and while units are left there the walk goes on; one that empties ends it.
    #[test]
    fn a_unit_leaves_from_the_back_of_the_vector() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        let ids = [26.5f32, 27.5].map(|x| world.spawn(1, 1, x, 26.5, None).unwrap());
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let head = |id| Head { id, ..Head::EMPTY };
        for (last, left) in [(&ids[..], 0), (&ids[..1], 1)] {
            let subs = std::vec![
                (super::LAND, SubGroup::manned(head(1), &ids[..1])),
                (super::SPLIT, SubGroup::manned(head(2), last)),
            ];
            world.groups.make((1, 0), group, &subs);
            assert!(super::drop_member(&mut world, 1, ids[0]), "held");
            assert_eq!(world.groups.view((1, 0, super::LAND)).count(), left, "the first");
            let rest = u32::try_from(last.len()).unwrap() - 1;
            assert_eq!(world.groups.view((1, 0, super::SPLIT)).count(), rest, "the last");
            world.groups.clear(1, 0);
        }
    }

    /// Every type's machine takes a sub-group with nobody in every state its update can find it
    /// in while its removal waits (004571dc asks only the time): none panics, and the next
    /// group update has removed it.
    #[test]
    fn every_state_is_updated_with_nobody() {
        use crate::computer::{Attribute, Computers, Difficulty, Roster};
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.analyze_map();
        world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        world.spawn(2, 1, 30.5, 26.5, None).unwrap();
        world.ensure_sub_sectors();
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        let places = [super::LAND, super::SEA, super::AIR, super::HELICOPTER, super::SUBMARINE];
        let mut now = 10_000;
        for state in super::STATES {
            for place in places {
                // The air's machine (00442dba) never falls back.
                if place == super::AIR && state == super::RETREAT {
                    continue;
                }
                for active in [false, true] {
                    let head = Head { id: 3, state, active, point: (20, 20), ..Head::EMPTY };
                    let head = Head { kind: KIND_ATTACK, location: (20, 20), ..head };
                    world.groups.begin(1, 0, group);
                    world.groups.put((1, 0, place), &SubGroup::from(head));
                    world.groups.post((1, 0, place), super::Posted::Remove);
                    now += 1000;
                    computers.update_groups(&mut computer, &mut world, now);
                    let view = world.groups.view((1, 0, place));
                    assert!(!view.occupied(), "state {state} at {place}");
                    world.groups.clear(1, 0);
                }
            }
        }
    }

    /// Land whose attack has no task and whose post is off the map is given where its units
    /// stand (00454485, where `MapGetTileAtPoint` 0040dd00 finds no tile).
    #[test]
    fn a_post_off_the_map_gives_way_to_the_units_place() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        let id = world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        for (point, wanted) in [((0, 0), (26, 26)), ((30, 28), (30, 28))] {
            assert_eq!(super::on_map(&world, point), point != (0, 0), "the corner lies outside");
            let named = super::LocationObject::Area { id: 2 };
            let head = Head { point, point_object: named, ..Head::EMPTY };
            let mut sub = SubGroup::manned(head, &[id]);
            let object = if point == wanted { named } else { super::LocationObject::None };
            assert_eq!(super::post_point(&world, 1000, &mut sub), (wanted, object));
        }
    }

    /// Two land sub-groups that switched their formation in one update both run their split
    /// and kind 7, in the order they posted (the port once kept only the last switch): each is
    /// back in state 0, and each drew its coin.
    #[test]
    fn every_switch_posted_splits() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut draws = |posted: &[usize]| {
            let mut world = fixture.world(9);
            let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
            world.groups.begin(1, 0, group);
            for (place, y) in [(super::LAND, 26.5), (super::SPLIT, 36.5)] {
                let (formation, state) = (super::FORMATION_CLUSTERS, super::RALLY);
                let mut sub =
                    SubGroup::crew(Head { active: true, formation, state, ..Head::EMPTY }, 4);
                for (at, member) in sub.members[..4].iter_mut().enumerate() {
                    let x = 26.5 + f32::from(u8::try_from(at).unwrap());
                    member.id = world.spawn(1, 1, x, y, None).unwrap();
                }
                world.groups.put((1, 0, place), &sub);
            }
            let mut step = step(super::LAND, 1000);
            for place in posted {
                world.groups.post((1, 0, *place), super::Posted::Switch);
            }
            super::run_posted(&mut world, &mut step, 0);
            let subs = world.groups.subs(1, 0);
            ([subs[super::LAND].state, subs[super::SPLIT].state], world.random_state())
        };
        let both = draws(&[super::SPLIT, super::LAND]);
        let one = draws(&[super::SPLIT]);
        assert_eq!(both.0, [super::IDLE, super::IDLE], "both back in state 0");
        assert_eq!(one.0, [super::RALLY, super::IDLE], "one alone");
        assert_ne!(both.1, one.1, "a coin each");
    }

    /// Slot 46 (0045c5f0) counts a held unit where its holder stands (`+0x1d8`), not at its
    /// own tile, here off the map's diamond, which lies in no area; nor where the unit before it
    /// in a chain stands (`+0x1cc`), which holds nothing.
    #[test]
    fn a_held_unit_counts_in_its_containers_area() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(9);
        world.analyze_map();
        let holder = world.spawn(1, 1, 26.5, 32.5, None).unwrap();
        let held = world.spawn(1, 1, 27.5, 32.5, None).unwrap();
        let index = world.index_of(held).unwrap();
        world.unit_mut(index).off_map = Some((0, 0));
        let area = world.area_at((26, 32));
        assert!(area != 0 && world.area_at((0, 0)) == 0, "land, and no area at the corner");
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0] = Member { id: held, ..Member::default() };
        world.unit_mut(index).container = holder;
        assert_eq!(super::most_common_area(&world, &sub.members), 0, "its own");
        world.unit_mut(index).ferry = crate::transport::Ferry::Carried { transport: holder };
        assert_eq!(super::most_common_area(&world, &sub.members), area, "its holder's");
        world.unit_mut(index).off_map = None;
        world.unit_mut(index).ferry = crate::transport::Ferry::default();
        assert_eq!(super::most_common_area(&world, &sub.members), area, "on the map again");
        world.unit_mut(index).held = true;
        assert_eq!(super::most_common_area(&world, &sub.members), 0, "a Time Warp took it");
    }

    /// A member in a Fortress of three tiles and a pursued building stand on the footprint's low
    /// corner (`+0x1c`; `GetPosition` 0045a524, `ArmRetargetWait` 0045ec4e), not its middle.
    #[test]
    fn a_held_member_and_a_pursued_building_stand_on_low_corners() {
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(9);
        let fortress = world.spawn(1, 4, 40.5, 48.5, None).unwrap();
        let held = world.spawn(1, 1, 44.5, 48.5, None).unwrap();
        let index = world.index_of(held).unwrap();
        world.unit_mut(index).ferry = crate::transport::Ferry::Carried { transport: fortress };
        let mut sub = SubGroup::manned(Head::EMPTY, &[held]);
        assert_eq!(super::position(&world, 1000, &mut sub, true), (39, 47), "the corner");
        let pursued = world.spawn(2, 4, 55.5, 48.5, None).unwrap();
        (sub.target, sub.state) = (Some(pursued), super::PURSUE);
        super::pursue(&mut world, &mut step(super::LAND, 1000), &mut sub);
        assert_eq!(sub.location, (54, 47), "the target's corner");
    }

    /// A task's target is a counted reference (00442246), so a shell chosen in flight is pursued
    /// to the tile it struck on once it is deleted (0045ec4e), not to where it was when chosen:
    /// NeoEE sent five warships 3 tiles west of the port's so (mixed game 5022, tick 4,306). Its
    /// tile also says whether it moved off the location (0045e59c), and with no hit points left
    /// it holds no task (0044f403). The last of it goes through a save.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "one sub-group, in a test")]
    fn a_shell_gone_since_is_pursued_to_its_last_tile() {
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[1].unit_class = 5;
        fixture.classes[1].range = 14.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].hit_points = 1;
        let mut world = fixture.world(9);
        let member = world.spawn(1, 1, 40.5, 40.5, None).unwrap();
        let ids = [40.5, 52.5].map(|x| world.spawn(2, 1, x, 48.5, None).unwrap());
        world.set_war(1, 2, true);
        let at = ids.map(|id| world.index_of(id).unwrap());
        world.strike(at[0], at[1]);
        let shell = world.shots()[0].id;
        let chosen = world.shot_tile(&world.shots()[0]);
        let chosen = (u16::try_from(chosen.0).unwrap(), u16::try_from(chosen.1).unwrap());
        let head = Head {
            kind: super::KIND_TARGET,
            mode: 3,
            active: true,
            target: Some(shell),
            location: chosen,
            ..Head::EMPTY
        };
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.make((1, 0), group, &[(super::LAND, SubGroup::manned(head, &[member]))]);
        let mut sub = world.groups.sub((1, 0, super::LAND));
        assert!(!super::target_moved(&world, &sub), "where it was chosen");
        assert!(super::target_lives(&world, &step(super::LAND, 1000), &sub), "in flight");
        for _ in 0..200 {
            world.step();
            if world.projectile_listed(shell).is_none() {
                break;
            }
        }
        assert!(world.projectile_listed(shell).is_none(), "deleted");
        assert!(world.groups.sub((1, 0, super::LAND)).gone.is_some(), "its last kept");
        sub = world.groups.sub((1, 0, super::LAND));
        assert!(super::target_moved(&world, &sub), "eight tiles or more");
        assert!(!super::target_lives(&world, &step(super::LAND, 1000), &sub), "struck");
        let last = sub.gone.unwrap().tile;
        sub.state = super::PURSUE;
        assert_eq!(last, (52, 48), "where it struck");
        round_trip(group, &[(super::LAND, sub.clone())]);
        super::pursue(&mut world, &mut step(super::LAND, 1000), &mut sub);
        assert_eq!(sub.location, last, "sent to its last tile");
        // A target of another id is not the one gone.
        sub.target = Some(member);
        super::pursue(&mut world, &mut step(super::LAND, 1000), &mut sub);
        assert_eq!(sub.location, (40, 40), "the new target's tile");
    }

    /// The route's start is the position's cache while it stands (00446ca1 asks slot 53,
    /// 0045c904, which does not force): its expiry is left alone, and only one run out is
    /// filled again.
    #[test]
    fn a_route_starts_from_the_cached_position() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(9);
        let id = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        world.ensure_sub_sectors();
        for (expiry, left) in [(4000, ((24, 20), 4000)), (900, ((20, 20), 6000))] {
            let head = Head {
                active: true,
                kind: super::KIND_REGION,
                location: (40, 40),
                cached: (24, 20),
                cache_ms: expiry,
                ..Head::EMPTY
            };
            let mut sub = SubGroup::manned(head, &[id]);
            let mut step = step(super::LAND, 1000);
            super::plan_route(&mut world, &mut step, &mut sub);
            assert_eq!((sub.cached, sub.cache_ms), left, "expiring at {expiry}");
            assert_eq!(step.orders, 1, "the query is one of the think's orders");
        }
    }

    /// Slot 81 with no position but the map's corner takes the first unit's tile, and for one
    /// inside another its container's (0045ae4c, 0045ae81): not the place it boarded at.
    #[test]
    fn a_rally_of_passengers_is_at_their_ship() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(1);
        let (rider, ship) = (
            world.spawn(1, 1, 24.5, 34.5, None).unwrap(),
            world.spawn(1, 1, 40.5, 30.5, None).unwrap(),
        );
        let head = Head { active: true, cache_ms: 5000, ..Head::EMPTY };
        let asked = |world: &crate::world::World<'_>| {
            let mut sub = SubGroup::manned(head, &[rider]);
            assert_eq!((sub.point, sub.cached), ((0, 0), (0, 0)), "nowhere yet");
            super::rally_point(world, 1000, &mut sub)
        };
        assert_eq!(asked(&world), (24, 34), "its own tile");
        let index = world.index_of(rider).unwrap();
        let unit = world.unit_mut(index);
        (unit.held, unit.ferry) = (true, crate::transport::Ferry::Carried { transport: ship });
        assert_eq!(asked(&world), (40, 30), "its ship's");
    }

    /// A helicopter sub-group's route entry (slot 21, 00444f6c) draws nothing where land's draws
    /// its two measures, and its rally never switches formation (slot 91 answers no), where
    /// land's draws its fraction.
    #[test]
    fn helicopters_plan_and_rally_without_draws() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(9);
        let ids = [0u16, 1, 2].map(|i| world.spawn(1, 1, 20.5 + f32::from(i), 20.5, None).unwrap());
        world.ensure_sub_sectors();
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.begin(1, 0, group);
        let fresh = SubGroup::manned(
            Head { active: true, kind: super::KIND_REGION, location: (40, 40), ..Head::EMPTY },
            &ids,
        );
        for (at, draws) in [(super::HELICOPTER, false), (super::LAND, true)] {
            let mut step = step(super::LAND, 1000);
            step.at = at;
            let mut sub = fresh.clone();
            let before = world.random_state();
            super::plan_route(&mut world, &mut step, &mut sub);
            assert_eq!(world.random_state() != before, draws, "the route's measures at {at}");
            let before = world.random_state();
            let switched = super::switch_formation(&mut world, &mut step, &mut sub);
            assert_eq!(world.random_state() != before, draws, "the switch at {at}");
            assert!(draws || !switched, "never for helicopters");
        }
    }

    /// A sub-group's aggressiveness survives its words; none, or more than ten tenths, is
    /// refused.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn aggressiveness_round_trips() {
        let land =
            SubGroup::manned(Head { aggressiveness: Aggressiveness(7), ..Head::EMPTY }, &[7]);
        let group =
            Group { mission: Some(Mission::Attack), enemy: 2, point: (6, 6), ..Group::default() };
        let words = round_trip(group, &[(super::LAND, land)]);
        for tenths in [0u32, 11] {
            let mut bad = words.clone();
            let at = HEAD_AT + 9;
            bad[at] = bad[at] & 0xff | tenths << 8;
            assert!(refused(&bad), "an aggressiveness of {tenths} tenths");
        }
    }

    /// The aggressiveness (`RandomizeAggressiveness` 0045af8c) over 400 draws from one seed:
    /// always a whole number of tenths from 1 to 10, each of the three ranges taken (at or
    /// under 0.42 `U(8, 11)`, then `U(1, 10)` under 0.75, else `U(1, 3)`), checked against the
    /// same draws made by hand from a second world on the same seed; 11 tenths clamps to 10.
    #[test]
    fn aggressiveness_draws_whole_tenths() {
        let (mut first, mut second) =
            (crate::world::tests::Fixture::sized(16), crate::world::tests::Fixture::sized(16));
        let (mut drawn, mut by_hand) = (first.world(9), second.world(9));
        let mut ranges = [0u32; 3];
        for _ in 0..400 {
            let value = Aggressiveness::randomize(&mut drawn);
            let fraction = by_hand.random_quotient();
            let (range, tenths) = if fraction <= 0.42f32 {
                (0, by_hand.random_integer(8, 11))
            } else if fraction < 0.75f32 {
                (1, by_hand.random_integer(1, 10))
            } else {
                (2, by_hand.random_integer(1, 3))
            };
            ranges[range] += 1;
            assert_eq!(u32::from(value.0), tenths.min(10), "the same tenths");
            assert!(value.value() > 0.0 && value.value() <= 1.0, "within the clamp");
            assert_eq!(drawn.random_state(), by_hand.random_state(), "two draws each");
        }
        assert!(ranges.iter().all(|r| *r > 0), "every range taken: {ranges:?}");
        assert_eq!(Aggressiveness::default().value(), 0.5, "the constructor's 0.5");
    }

    /// The route weights' two measures (slots 22 and 15): three plain soldiers count nothing
    /// special and draw one fraction each (and `U(0.15, 1.0)` at or over the bound); with an
    /// aircraft (unit class 3) and a wall crusher (`dbunitset` 96) among four, both lower the
    /// share 0.5 by 0.15 a special member, drawing nothing; a gate opener (set 98) makes every
    /// unit special for willingness only, which an active task then takes as 0 without a draw
    /// and an inactive one floors at 0.01. The share less the special members' part is kept in
    /// extended precision and rounded once. The same twice.
    #[test]
    fn route_measures_count_special_members() {
        use super::{Measure, measure};
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(16);
            fixture.players = 2;
            let soldier = fixture.classes[1];
            fixture.classes.resize(8, soldier);
            fixture.classes[5] = crate::classes::Class { unit_class: 3, ..soldier };
            let mut sets = std::vec![[0u64; crate::effects::SET_WORDS]; 99];
            (sets[96][0], sets[98][0]) = (1 << 6, 1 << 7);
            fixture.sets = sets;
            let mut world = fixture.world(4);
            let ids = [1u16, 1, 1, 5, 6, 7].map(|class| world.spawn(1, class, 8.5, 16.5, None));
            let ids = ids.map(|id| id.unwrap());
            let sub = |members: &[u32], active: bool| {
                SubGroup::manned(Head { active, kind: super::KIND_REGION, ..Head::EMPTY }, members)
            };
            let plain = sub(&ids[..3], false);
            let before = world.random_state();
            let value = measure(&mut world, &plain, Measure::Aggressiveness);
            assert!(value == 1.0 || (0.15..=1.0).contains(&value), "a drawn share: {value}");
            assert_ne!(world.random_state(), before, "drawn");
            let mixed = sub(&[ids[0], ids[1], ids[3], ids[4]], false);
            let before = world.random_state();
            let aggressive = measure(&mut world, &mixed, Measure::Aggressiveness);
            let willing = measure(&mut world, &mixed, Measure::Willingness);
            assert!((aggressive - 0.2).abs() < 1.0e-6, "two special of four: {aggressive}");
            assert_eq!(aggressive, willing, "the same two special");
            // Five members, two special: 0.6 − 0.3 on the x87 stack, stored once (0.29999998),
            // not the f32 steps' 0.30000001.
            let five = sub(&[ids[0], ids[1], ids[2], ids[3], ids[4]], false);
            let exact = measure(&mut world, &five, Measure::Aggressiveness);
            assert_eq!(exact.to_bits(), 0.299_999_98f32.to_bits(), "stored once: {exact}");
            assert_eq!(measure(&mut world, &five, Measure::Willingness), exact, "slot 15 too");
            assert_eq!(world.random_state(), before, "no draw with special members");
            let opened = sub(&[ids[0], ids[1], ids[5]], true);
            assert_eq!(measure(&mut world, &opened, Measure::Willingness), 0.0, "all special");
            let idle = SubGroup { head: Head { active: false, ..opened.head }, ..opened.clone() };
            assert_eq!(measure(&mut world, &idle, Measure::Willingness), 0.01, "floored");
            assert_eq!(world.random_state(), before, "still no draw");
            let open_aggressive = measure(&mut world, &idle, Measure::Aggressiveness);
            assert_ne!(world.random_state(), before, "openers are not special for slot 22");
            runs.push((value, aggressive, open_aggressive, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// Slot 5's draw: a town defence's active task draws the aggressiveness (two draws), an
    /// attack's inactive land task keeps the constructor's 0.5 and draws nothing. The same twice.
    #[test]
    fn an_active_task_draws_its_aggressiveness() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(16);
            fixture.players = 2;
            let mut world = fixture.world(11);
            let id = world.spawn(1, 1, 8.5, 16.5, None).unwrap();
            let mut sub = SubGroup::crew(Head::EMPTY, 1);
            sub.members[0].id = id;
            let before = world.random_state();
            let mut attack = sub.clone();
            super::take_task(&mut world, &mut attack, Mission::Attack, (5, 5), super::LAND);
            assert_eq!(attack.aggressiveness.value(), 0.5, "inactive: the constructor's");
            assert_eq!(world.random_state(), before, "no slot 5, no draw");
            let mut defence = sub;
            super::take_task(&mut world, &mut defence, Mission::Defend, (5, 5), super::LAND);
            assert!(defence.active && world.random_state() != before, "slot 5 drew");
            runs.push((defence.aggressiveness, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// A sub-group on a route across water survives its words; an unknown route flag or
    /// transport type, or more refused landings than a sub-group keeps, are refused.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn routes_round_trip() {
        let head =
            Head { state: super::BOARD, kind: super::KIND_REGION, active: true, ..Head::EMPTY };
        let land = routed(SubGroup::manned(head, &[7]));
        let group =
            Group { mission: Some(Mission::Attack), enemy: 2, point: (6, 6), ..Group::default() };
        let words = round_trip(group, &[(super::LAND, land)]);
        let mut bad = words.clone();
        bad[HEAD_AT + 13] |= 1 << 4;
        assert!(refused(&bad), "an unknown route flag");
        for phase in 0..=3 {
            let mut boarding = words.clone();
            boarding[HEAD_AT + 13] |= phase << 21;
            let kept = land_of(&boarding).map(|(land, _)| u32::from(land.boarding));
            assert_eq!(kept, Some(phase).filter(|p| *p <= 2), "a boarding's phase, 0 to 2");
        }
        for (word, held) in [(0, true), (1, true), (2, true), (3, false), (4, false)] {
            let mut emptied = words.clone();
            emptied[HEAD_AT + 8] |= word << 9;
            let kept = land_of(&emptied).map(|(land, _)| land.emptied.word());
            assert_eq!(kept, held.then_some(word), "how a request was emptied");
        }
        let mut bad = words.clone();
        bad[HEAD_AT + 13] |= 7 << 24;
        assert!(refused(&bad), "an unknown word above the flags");
        let mut bad = words.clone();
        bad[HEAD_AT + super::CROSSING_AT] |= 2 << 8;
        assert!(refused(&bad), "an unknown transport type");
        let mut bad = words.clone();
        bad[HEAD_AT + super::USED_AT - 1] = 9;
        assert!(refused(&bad), "more landings than a sub-group keeps");
    }
}

#[cfg(test)]
mod machine_tests {
    extern crate std;
    use super::{
        ABOARD, ARRIVE, FIGHT, Head, IDLE, KIND_ATTACK, KIND_REGION, LAND, MARCH, SEA, SubGroup,
    };
    use crate::world::World;

    /// A sub-group with `ids` as members, in order.
    fn with_members(ids: &[u32]) -> SubGroup {
        SubGroup::manned(Head::EMPTY, ids)
    }

    /// The scan keeps only the enemies some member can attack (slot 93, 0045d45c), each with
    /// its crowd count: a class without a combat type cannot be damaged.
    #[test]
    fn a_scan_keeps_what_the_members_can_attack() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].combat_type = None;
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let stone = world.spawn(2, 4, 36.5, 30.5, None).unwrap();
        let enemy = world.spawn(2, 1, 33.5, 33.5, None).unwrap();
        let mut sub = with_members(&[id]);
        (sub.enemies[0], sub.enemies[1], sub.enemy_count) = (stone, enemy, 2);
        (sub.crowds[0], sub.crowds[1]) = (3, 5);
        super::keep_attackable(&mut world, &mut sub);
        assert_eq!(sub.listed(), [enemy], "the one a member can hurt");
        assert_eq!(sub.crowds[..2], [5, 0], "its count moved with it");
    }

    /// `GetPosition` (slot 16, 0045a524) on a 32-tile map: three members at (28, 30), (38, 30)
    /// and (32, 32) have the rectangle centre (33, 31); the walk starts at the first member
    /// (26 away) and takes the third (2 away). Two members equally far keep the first. With no
    /// members the point `+0xe8` stands.
    #[test]
    fn positions_take_the_member_nearest_the_rectangle_centre() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let a = world.spawn(1, 1, 28.5, 30.5, None).unwrap();
        let b = world.spawn(1, 1, 38.5, 30.5, None).unwrap();
        let c = world.spawn(1, 1, 32.5, 32.5, None).unwrap();
        let at = |world: &World<'_>, ids: &[u32]| {
            super::position(world, 0, &mut with_members(ids), false)
        };
        assert_eq!(at(&world, &[a, b, c]), (32, 32), "nearest");
        assert_eq!(at(&world, &[a, b]), (28, 30), "a tie: first");
        assert_eq!(at(&world, &[b, a]), (38, 30), "a tie: first");
        let mut none = SubGroup::from(Head { point: (7, 9), ..Head::EMPTY });
        assert_eq!(
            super::position(&world, 0, &mut none, true),
            (7, 9),
            "the point without members"
        );
    }

    /// `GetPosition`'s cache (5.2.19) on a 32-tile map: a recompute at 1 s holds until 6 s for
    /// callers that do not force it, a forced call recomputes at once, and with no members the
    /// cached point stands even forced; the box is the members' tiles. A sub-group whose
    /// members are all gone answers its point, cached, and slot 51 (`stands_at`) is false on it.
    #[test]
    fn positions_are_cached_for_five_seconds() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let a = world.spawn(1, 1, 28.5, 30.5, None).unwrap();
        let b = world.spawn(1, 1, 32.5, 32.5, None).unwrap();
        let mut sub = with_members(&[a, b]);
        sub.point = (3, 4);
        assert_eq!(super::locate(&world, 1000, &mut sub, false), ((28, 30), true), "recomputed");
        assert_eq!((sub.low, sub.high, sub.cache_ms), ((28, 30), (32, 32), 6000), "the box");
        let index = world.index_of(a).unwrap();
        world.unit_mut(index).x = 38.5;
        world.moved(index);
        assert_eq!(super::position(&world, 5999, &mut sub, false), (28, 30), "still cached");
        assert_eq!(super::position(&world, 6000, &mut sub, false), (38, 30), "expired");
        sub.cache_ms = 9000;
        let index = world.index_of(b).unwrap();
        world.unit_mut(index).x = 37.5;
        world.moved(index);
        assert_eq!(super::position(&world, 6000, &mut sub, true), (37, 32), "forced");
        let members = core::mem::take(&mut sub.members);
        assert_eq!(super::position(&world, 99_000, &mut sub, true), (37, 32), "no members");
        sub.cached = (0, 0);
        assert_eq!(super::locate(&world, 99_000, &mut sub, true), ((3, 4), false), "the point");
        assert_eq!((sub.cached, sub.low, sub.high), ((3, 4), (3, 4), (3, 4)), "cached and boxed");
        sub.members = members;
        sub.cached = (0, 0);
        assert!(!super::stands_at(&world, 1000, (&mut sub, false), (3, 4)), "the point answers 0");
        assert_eq!(sub.cached, (3, 4), "the point taken");
        assert!(
            super::stands_at(&world, 1000, (&mut sub, false), (3, 4)),
            "then cached, answering 1"
        );
    }

    /// State 0's fall-through (air 00442dba at 00443018): an air sub-group in 0 with no task is
    /// set to 0 again, and the entry runs once more and takes its post (`ChooseSubGroupPost_
    /// 004543bc`), so its task is active and slot 124 lets no target go. Land's entry (00448f51)
    /// lets its ships go first; slot 5 (`TakeTask` 00459b93, land's 00446c51) lets them go
    /// outside 2006 and keeps them aboard, and draws the aggressiveness the same way twice.
    #[test]
    fn idle_sub_groups_enter_state_zero_again() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
            let enemy = world.spawn(2, 1, 33.5, 32.5, None).unwrap();
            let mut air = with_members(&[id]);
            air.members[0].target = Some(enemy);
            let mut step = super::tests::step(super::AIR, 1000);
            let next = super::air(&mut world, &mut step, &mut air);
            assert_eq!(next, IDLE, "no task: 0");
            assert!(step.again, "entered again");
            super::enter(&mut world, &mut step, &mut air, next);
            assert!(air.active, "a post taken");
            assert_eq!(air.members[0].target, Some(enemy), "an active task keeps the targets");
            let mut land = with_members(&[id]);
            (land.partner, land.active, land.kind) = (8, true, KIND_ATTACK);
            let mut step = super::tests::step(LAND, 1000);
            super::enter(&mut world, &mut step, &mut land, IDLE);
            assert_eq!(land.partner, 0, "the transport let go on entering 0");
            (land.partner, land.state) = (8, ABOARD);
            super::take_aggressiveness(&mut world, LAND, &mut land);
            assert_eq!((land.partner, land.state), (8, ABOARD), "kept aboard");
            land.state = FIGHT;
            super::take_aggressiveness(&mut world, LAND, &mut land);
            assert_eq!((land.partner, land.state), (0, IDLE), "let go, then 0");
            runs.push((land.aggressiveness, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same draws twice");
    }

    /// The sea's state 0 (0044ed11): an active kind 2 task goes to 10000 by its kind before
    /// any enemy is looked at, so a listed fighter does not turn it to 3000; 10000's entry
    /// (slot 32) sends units farther than ten tiles to the location. In 10000 the fighter turns
    /// it to 3000, and with none listed, it stays while the target player has influence in the region's
    /// cell (slot 113, 00443d3b) and condition 3011 returns it to 0 once it has none. A kind 8 task marches.
    #[test]
    fn sea_tasks_go_by_kind_before_enemies() {
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(48);
            fixture.players = 3;
            fixture.classes[1].threat_value = 3;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 40.5, 48.5, None).unwrap();
            let enemy = world.spawn(2, 1, 42.5, 48.5, None).unwrap();
            let mut sea = with_members(&[id]);
            (sea.active, sea.kind, sea.location) = (true, KIND_REGION, (70, 48));
            (sea.enemies[0], sea.enemy_count) = (enemy, 1);
            let mut step = super::tests::step(SEA, 1000);
            let next = super::sea(&mut world, &mut step, &mut sea);
            assert_eq!(next, ARRIVE, "kind 2 before the fighter");
            super::enter(&mut world, &mut step, &mut sea, next);
            let order = world.unit(id).unwrap().order;
            assert_eq!(order, crate::units::Order::Move { goal: (70, 48) }, "to the region");
            assert_eq!(super::sea(&mut world, &mut step, &mut sea), FIGHT, "the fighter");
            sea.enemy_count = 0;
            sea.location = (41, 49);
            let holds = super::sea(&mut world, &mut step, &mut sea);
            assert_eq!(holds, ARRIVE, "at the region, its player still there");
            assert!(super::active(&mut world, &step, &mut sea), "the re-test alike");
            let index = world.index_of(enemy).unwrap();
            (world.unit_mut(index).x, world.unit_mut(index).y) = (62.5, 62.5);
            world.moved(index);
            assert_eq!(super::sea(&mut world, &mut step, &mut sea), IDLE, "the region done");
            let mut probe = sea.clone();
            assert!(!super::active(&mut world, &step, &mut probe), "the re-test alike");
            sea.state = IDLE;
            sea.kind = KIND_ATTACK;
            assert_eq!(super::sea(&mut world, &mut step, &mut sea), MARCH, "kind 8 marches");
            runs.push(world.random_state());
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// A unit pooled twice is twice a member, and a split takes one record of it for each time
    /// the cluster lists it (`RemoveUnits` 0045d927 stops at the first), the first one; listed
    /// twice, it leaves no record behind.
    #[test]
    fn a_split_takes_one_record_of_a_unit_held_twice() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(3);
        let [a, b] = [28.5, 30.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
        let ids = |s: &SubGroup| -> std::vec::Vec<u32> { s.members.iter().map(|m| m.id).collect() };
        let mut sub = with_members(&[a, b, a]);
        let made = super::split_off(&mut world, &mut sub, &[a]);
        assert_eq!((ids(&sub), ids(&made)), (std::vec![b, a], std::vec![a]), "the first gone");
        let mut sub = with_members(&[a, b, a]);
        let made = super::split_off(&mut world, &mut sub, &[a, a]);
        assert_eq!((ids(&sub), made.members.len()), (std::vec![b], 2), "both gone");
    }

    /// The split of mode 9 (slot 37's base 0045bfc9, `FUN_00456e92`, `CopySettingsTo`
    /// 00447724, `RemoveUnits` 0045d927): two fighters and one of a class that may not enter
    /// forest make two clusters by allowance (`MakeClusters_005f70a3(units, out, 0, 0)`, the
    /// first walked first), so after the coin `U(0, 2)` the draw `U(0, 1)` picks one, whose
    /// units leave in a new sub-group, from the cluster's last, each drawing its personality,
    /// with the task, the points and the aggressiveness, both counting the split. Units of one
    /// allowance make one cluster: the coin alone, nothing split.
    #[test]
    fn mode_nine_splits_a_drawn_cluster_off() {
        let ids = |s: &SubGroup| -> std::vec::Vec<u32> { s.members.iter().map(|m| m.id).collect() };
        for (seed, mixed) in (1..9u32).map(|s| (s, true)).chain([(4, false)]) {
            let fixture = || {
                let mut fixture = crate::world::tests::Fixture::sized(32);
                let class = crate::classes::Class {
                    passes_trees: !fixture.classes[1].passes_trees,
                    ..fixture.classes[1]
                };
                fixture.classes.push(class);
                fixture
            };
            let other = u16::try_from(fixture().classes.len() - 1).unwrap();
            let place = |world: &mut World<'_>| {
                let a = world.spawn(1, 1, 28.5, 30.5, None).unwrap();
                let b = world.spawn(1, if mixed { other } else { 1 }, 29.5, 30.5, None).unwrap();
                let c = world.spawn(1, 1, 38.5, 30.5, None).unwrap();
                [a, b, c]
            };
            let (mut first, mut second) = (fixture(), fixture());
            let (mut world, mut expected) = (first.world(seed), second.world(seed));
            let [a, b, c] = place(&mut world);
            let _ = place(&mut expected);
            let mut sub = with_members(&[a, b, c]);
            (sub.kind, sub.active, sub.point, sub.location) = (KIND_ATTACK, true, (5, 6), (7, 8));
            sub.formation = super::FORMATION_CLUSTERS;
            let _coin = expected.random_integer(0, 2);
            let split = super::split(&mut world, 1, &mut sub);
            if !mixed {
                assert!(split.is_none(), "one cluster");
                assert_eq!(world.random_state(), expected.random_state(), "the coin alone");
                assert_eq!((sub.count(), sub.splits), (3, 0), "nothing split");
                continue;
            }
            let chosen = expected.random_integer(0, 1);
            let made = split.expect("two clusters");
            let (left, gone): (&[u32], &[u32]) =
                if chosen == 0 { (&[b], &[c, a]) } else { (&[a, c], &[b]) };
            // Each new member's record draws its personality, in the order they join.
            for id in gone {
                let unit = *expected.unit(*id).unwrap();
                let mut record = super::Member { id: unit.id, ..super::Member::default() };
                super::super::claim::draw_personality(&mut expected, &unit, &mut record);
            }
            assert_eq!(world.random_state(), expected.random_state(), "the draws");
            assert_eq!(ids(&sub), left, "the rest keep their order");
            assert_eq!(ids(&made), gone, "from the cluster's last");
            assert_eq!((made.kind, made.active, made.point), (KIND_ATTACK, true, (5, 6)));
            assert_eq!((made.location, made.state, made.next_ms), ((7, 8), IDLE, 0));
            assert_eq!((sub.splits, made.splits, made.formation), (1, 1, 0), "split once");
        }
    }

    /// The sea's own re-test (0044f23e) on a 48-tile map: before its wait a task holds with no
    /// draw; a wonder's defence (kind 11) draws its wait first and holds while the wonder
    /// stands; an answer (kind 10) ends with no enemy influence round its location and holds,
    /// drawing a wait of 5 to 35 s, with an enemy fighter there; a defence in mode 2 always
    /// holds after its fraction. The same draws twice.
    #[test]
    fn the_sea_re_tests_its_defences_itself() {
        use super::{KIND_DEFEND_WONDER, KIND_RESPOND};
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(48);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 40.5, 48.5, None).unwrap();
            let wonder = world.spawn(1, 1, 44.5, 48.5, None).unwrap();
            let mut sea = with_members(&[id]);
            (sea.active, sea.kind, sea.mode, sea.location) = (true, KIND_RESPOND, 2, (60, 48));
            (sea.wait_ms, sea.target) = (5000, Some(wonder));
            let step = super::tests::step(SEA, 1000);
            let before = world.random_state();
            assert!(super::active(&mut world, &step, &mut sea), "waiting: it holds");
            assert_eq!(world.random_state(), before, "no draw");
            let step = super::tests::step(SEA, 6000);
            let mut probe = sea.clone();
            assert!(!super::active(&mut world, &step, &mut probe), "nobody there");
            let enemy = world.spawn(2, 1, 61.5, 48.5, None).unwrap();
            world.set_war(1, 2, true);
            assert!(super::active(&mut world, &step, &mut sea), "an enemy round the location");
            assert!((11_000..=41_000).contains(&sea.wait_ms), "a wait of 5 to 35 s");
            (sea.kind, sea.wait_ms) = (KIND_DEFEND_WONDER, 0);
            assert!(super::active(&mut world, &step, &mut sea), "the wonder stands");
            assert!(sea.wait_ms >= 11_000, "the wait drawn first");
            (sea.kind, sea.wait_ms) = (super::KIND_DEFEND, 0);
            assert!(super::active(&mut world, &step, &mut sea), "mode 2 holds");
            runs.push((sea.wait_ms, enemy, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// Slot 105 (`CanDispatchKind2`, 0045e25a / 0044c4e9) on a 48-tile map: a land sub-group
    /// within eight tiles of its region arrives (10000) only while the task's player (the
    /// step's enemy, 2) has influence in the location's nine-tile cell; with its only unit
    /// moved two cells off, or with no threat value, the region is not arrived at; and far off
    /// it is not arrived at either, unless it waits for a transport with no landing point.
    #[test]
    fn a_region_is_reached_while_its_enemy_is_there() {
        use super::{ARRIVE, FERRY, KIND_REGION};
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        fixture.classes[1].threat_value = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 40.5, 40.5, None).unwrap();
        let enemy = world.spawn(2, 1, 44.5, 40.5, None).unwrap();
        let mut land = with_members(&[id]);
        (land.active, land.kind, land.location) = (true, KIND_REGION, (42, 40));
        let step = super::tests::step(LAND, 1000);
        assert_eq!(super::dispatch(&world, &step, &mut land), Some(ARRIVE), "the enemy is there");
        (land.query, land.done) = (7, false);
        assert_eq!(super::dispatch(&world, &step, &mut land), None, "its route is pending");
        land.kind = super::KIND_DEFEND;
        assert_eq!(super::dispatch(&world, &step, &mut land), None, "a defence's too");
        (land.query, land.kind) = (0, KIND_REGION);
        let index = world.index_of(enemy).unwrap();
        (world.unit_mut(index).x, world.unit_mut(index).y) = (62.5, 62.5);
        world.moved(index);
        assert_eq!(super::dispatch(&world, &step, &mut land), None, "its cell is empty now");
        (world.unit_mut(index).x, world.unit_mut(index).y) = (44.5, 40.5);
        world.moved(index);
        land.location = (60, 40);
        let index = world.index_of(enemy).unwrap();
        world.unit_mut(index).x = 61.5;
        world.moved(index);
        assert_eq!(super::dispatch(&world, &step, &mut land), None, "too far to arrive");
        land.state = FERRY;
        assert_eq!(super::dispatch(&world, &step, &mut land), Some(ARRIVE), "waiting: arrived");
        land.far = (5, 5);
        assert_eq!(super::dispatch(&world, &step, &mut land), None, "a landing is wanted first");
    }

    /// A sub-group in 2003 with no leg left, sent to a point from outside (slot 63, 0045d53b,
    /// which writes the leg's point `+0xcc`): condition 1005 (that point on the map) then holds
    /// and it walks there (2001), where one not sent waits for a transport (2004).
    #[test]
    fn a_sub_group_sent_from_outside_has_a_leg_to_walk() {
        use super::{FERRY, KIND_DEFEND, LEG, NEXT_LEG};
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 20.5, 40.5, None).unwrap();
        let mut land = with_members(&[id]);
        (land.active, land.kind, land.mode) = (true, KIND_DEFEND, 1);
        (land.location, land.state, land.wait_ms) = ((44, 40), NEXT_LEG, 90_000);
        super::take_leg(&mut land);
        assert_eq!((land.taken, land.leg), (false, (0, 0)), "none left");
        let mut step = super::tests::step(LAND, 1000);
        assert_eq!(super::next_leg_state(&mut world, &mut step, &mut land, false), FERRY);
        super::move_to(&mut world, &mut step, &mut land, (40, 40));
        assert_eq!(land.leg, (40, 40), "the leg's point");
        assert_eq!(super::next_leg_state(&mut world, &mut step, &mut land, false), LEG);
    }

    /// Sent to a tile off the map's diamond, as an area at its edge may draw one, a sub-group
    /// takes the point `+0xe8` instead, and sent to (0, 0) the task's location (slot 92,
    /// 0045d347). The game stopped here, as if the leg had to be the tile sent to (generated
    /// game 2098, tick 18,720).
    #[test]
    fn a_sub_group_sent_off_the_map_takes_another_point() {
        for (tile, taken) in [((1, 1), (30, 40)), ((0, 0), (44, 40)), ((40, 40), (40, 40))] {
            let mut fixture = crate::world::tests::Fixture::sized(48);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 20.5, 40.5, None).unwrap();
            let mut land = with_members(&[id]);
            (land.active, land.kind, land.mode) = (true, super::KIND_DEFEND, 1);
            (land.location, land.point) = ((44, 40), (30, 40));
            let mut step = super::tests::step(LAND, 1000);
            assert_eq!(super::on_map(&world, tile), tile == (40, 40), "the case");
            super::move_to(&mut world, &mut step, &mut land, tile);
            assert_eq!((land.leg, land.taken), (taken, true), "sent to {tile:?}");
        }
    }

    /// State 6006 (`notes/computer_players.md` 5.2.12) on a 48-tile map: a kind 12 task whose
    /// wonder stands on its location is not dispatched (slot 108: under eight tiles off); a
    /// kind 7 task whose target stands ten tiles off its location is only while a done route
    /// query is held (0045e59c), to 6006, whose entry
    /// (slot 100) draws a wait of 15 to 70 s, moves the location onto the target's tile and
    /// sends the unit there. The land machine holds 6006 while the target lives and returns to
    /// 0 once it is dead (slot 117). The sea's re-test also wants mode 3 or the wait passed, and
    /// the sea's 10000 turns to 6006 on an active kind 7 (condition 3003). The same twice.
    #[test]
    fn pursuits_follow_their_target() {
        use super::{KIND_TARGET, KIND_WONDER, PURSUE};
        let mut runs = std::vec::Vec::new();
        for _ in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(48);
            fixture.players = 3;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 40.5, 48.5, None).unwrap();
            let target = world.spawn(2, 1, 55.5, 48.5, None).unwrap();
            let mut land = with_members(&[id]);
            (land.active, land.kind, land.target, land.location) =
                (true, KIND_WONDER, Some(target), (55, 48));
            let mut step = super::tests::step(LAND, 1000);
            assert_eq!(
                super::dispatch(&world, &step, &mut land),
                None,
                "the wonder on its location"
            );
            (land.kind, land.location) = (KIND_TARGET, (45, 48));
            let unrouted = super::dispatch(&world, &step, &mut land);
            assert_eq!(unrouted, None, "no route held, no pursuit");
            (land.query, land.done) = (7, false);
            let pending = super::dispatch(&world, &step, &mut land);
            assert_eq!(pending, None, "nor with one pending");
            land.done = true;
            let moved = super::dispatch(&world, &step, &mut land);
            assert_eq!(moved, Some(PURSUE), "the target moved off");
            (land.query, land.done) = (0, false);
            super::enter(&mut world, &mut step, &mut land, PURSUE);
            assert!((16_000..=71_000).contains(&land.retarget_ms), "a wait of 15 to 70 s");
            assert_eq!(land.location, (55, 48), "the location on the target");
            let order = world.unit(id).unwrap().order;
            assert_eq!(order, crate::units::Order::Move { goal: (55, 48) }, "sent after it");
            assert!(super::active(&mut world, &step, &mut land), "the target lives");
            let index = world.index_of(target).unwrap();
            world.unit_mut(index).hit_points = 0;
            let next = super::land(&mut world, &mut step, &mut land);
            assert_eq!((next, land.active), (IDLE, false), "the target gone: 0");
            world.unit_mut(index).hit_points = 10;
            let mut sea = land.clone();
            (sea.active, sea.mode, sea.retarget_ms, sea.state) = (true, 0, 5000, PURSUE);
            let step = super::tests::step(SEA, 1000);
            assert!(!super::target_lives(&world, &step, &sea), "the sea waits out its wait");
            sea.mode = 3;
            assert!(super::target_lives(&world, &step, &sea), "mode 3 holds");
            sea.state = ARRIVE;
            let mut step = super::tests::step(SEA, 1000);
            assert_eq!(super::sea(&mut world, &mut step, &mut sea), PURSUE, "condition 3003");
            runs.push((land.retarget_ms, world.random_state()));
        }
        assert_eq!(runs[0], runs[1], "the same twice");
    }

    /// Condition 3010 (0045c9ce) compares the squared distance as it stands on the stack: a
    /// target ten tiles and 1/8192 off has drifted, where a distance rounded to 32 bits would be
    /// 100 exactly; one ten tiles off has not.
    #[test]
    fn a_target_s_drift_is_not_rounded() {
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 40.5, 48.5, None).unwrap();
        let target = world.spawn(2, 1, 50.0, 48.0, None).unwrap();
        let mut land = with_members(&[id]);
        (land.active, land.kind, land.target) = (true, super::KIND_TARGET, Some(target));
        let step = super::tests::step(LAND, 1000);
        assert!(!super::repoint(&world, &step, &mut land), "ten tiles");
        let index = world.index_of(target).unwrap();
        world.unit_mut(index).y = 48.0 + 1.0 / 8192.0;
        assert!(100.0f32 + (1.0f32 / 8192.0).powi(2) == 100.0, "lost in 32 bits");
        assert!(super::repoint(&world, &step, &mut land), "and a little");
    }

    /// A pursued building's location is the tile it keeps (`+0x1c`, 0045ed23): the low corner
    /// of its footprint, not the tile under its middle.
    #[test]
    fn a_pursuit_goes_to_a_building_s_low_corner() {
        let mut fixture = crate::world::tests::Fixture::sized(48);
        fixture.players = 3;
        (fixture.classes[4].unit_class, fixture.classes[4].tile_size) = (2, 4);
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 40.5, 48.5, None).unwrap();
        let hall = world.spawn(2, 4, 56.0, 48.0, None).unwrap();
        let mut land = with_members(&[id]);
        (land.active, land.kind, land.target) = (true, super::KIND_TARGET, Some(hall));
        let mut step = super::tests::step(LAND, 1000);
        super::enter(&mut world, &mut step, &mut land, super::PURSUE);
        assert_eq!(land.location, (54, 46), "two tiles before its middle each way");
    }

    /// Land's next update (004491dd, the store at 00449855): half a second after one that began in
    /// 2000, whichever state it left for, and two and a half after the one that entered 2000. The
    /// other movement types keep their own interval there.
    #[test]
    fn the_half_second_follows_the_state_before() {
        use super::{CROSS, NEXT_LEG, ROUTE, interval};
        let sub = |state| SubGroup::manned(Head { state, ..Head::EMPTY }, &[1]);
        for state in [ROUTE, NEXT_LEG, FIGHT, IDLE] {
            assert_eq!(interval(LAND, ROUTE, &sub(state)), 500, "began in 2000");
        }
        assert_eq!(interval(LAND, CROSS, &sub(ROUTE)), 2500, "entering 2000");
        assert_eq!(interval(LAND, NEXT_LEG, &sub(super::LEG)), 2500, "walking");
        assert_eq!(interval(SEA, ROUTE, &sub(ROUTE)), super::INTERVAL_MS[SEA], "land's alone");
    }

    /// A post taken in state 0 is a fresh task (`EECPAGTask` 00441fb3, copied whole by 00459b93):
    /// a town defence in mode 2 with a target, once ended, leaves neither to the task after it.
    /// The map has no hill, choke point or town, so the guard post (004769f7) comes to the area's
    /// point, whose branch sets no mode, or to kind 8, and both are mode 0.
    #[test]
    fn a_new_post_keeps_nothing_of_the_last_task() {
        for seed in 1..9u32 {
            for type_ in [LAND, SEA, super::AIR] {
                let mut fixture = crate::world::tests::Fixture::sized(32);
                fixture.players = 3;
                let mut world = fixture.world(seed);
                let id = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
                let mut sub = with_members(&[id]);
                (sub.kind, sub.mode, sub.active) = (super::KIND_DEFEND, super::MODE_DEFEND, false);
                (sub.target, sub.post) = (Some(id), super::POST_TOWN);
                let mut step = super::tests::step(type_, 1000);
                super::enter(&mut world, &mut step, &mut sub, IDLE);
                assert!(sub.active, "a post taken");
                assert_eq!((sub.mode, sub.target), (0, None), "the last task's gone");
            }
        }
    }

    /// Slot 22 of a member's record (0046441c): a target is held against a better one only while
    /// the unit is under an attack goal and the target is an enemy's on the map. With its goals
    /// gone the member takes the nearer enemy; with nothing to find it holds nobody.
    #[test]
    fn a_target_is_held_only_under_an_attack() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
        let enemy = world.spawn(2, 1, 33.5, 30.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        let keeps = |world: &World<'_>, target| {
            super::keeps_target(world, 1, world.unit(me).unwrap(), Some(target))
        };
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        assert!(!keeps(&world, enemy), "no goal: let go");
        world.unit_mut(index).goal.target =
            crate::behavior::Target::Unit { id: 99, tile: (40, 40) };
        assert!(keeps(&world, enemy), "any attack goal holds it");
        crate::routes::put_behind_waypoint(world.unit_mut(index), (31, 30));
        assert!(keeps(&world, enemy), "its order is the attack behind the waypoint");
        world.set_war(1, 2, false);
        assert!(!keeps(&world, enemy), "at peace");
        world.set_war(1, 2, true);
        let at = world.index_of(enemy).unwrap();
        world.unit_mut(at).hit_points = 0;
        assert!(!keeps(&world, enemy), "dead");
        // Nothing listed: the member's own target goes with its attack.
        world.unit_mut(at).hit_points = 10;
        world.unit_mut(index).chain = crate::routes::Chain::default();
        world.unit_mut(index).goal = crate::behavior::Goal::default();
        let sub = with_members(&[me]);
        let mut member = super::Member { id: me, target: Some(enemy), ..super::Member::default() };
        let mut step = super::tests::step(LAND, 1000);
        super::update_target(&mut world, &mut step, &sub, &mut member);
        assert_eq!((member.target, member.missed), (None, true), "let go, nothing found");
    }

    /// What a retarget compares with the enemy chosen again: a fighter walking to its firing
    /// spot already attacks through its queue's last goal (0046286f), and a Priest there does not
    /// (00409afe), so it is ordered anew; with the attack at the head, behind an auto waypoint
    /// or not, neither is.
    #[test]
    fn a_priest_on_its_way_to_a_spot_is_ordered_again() {
        use crate::behavior::{Goal, Target};
        for (kind, waits) in [(1, true), (13, false)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            fixture.classes[1].unit_class = kind;
            let mut world = fixture.world(3);
            let me = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
            let index = world.index_of(me).unwrap();
            let attack = Target::Unit { id: 99, tile: (28, 28) };
            world.unit_mut(index).goal = Goal { target: attack, ..Goal::default() };
            let ordered = |world: &World<'_>| super::ordered_at(world, world.unit(me).unwrap());
            assert_eq!(ordered(&world), Some(99), "the head");
            crate::routes::put_behind_waypoint(world.unit_mut(index), (21, 20));
            assert_eq!(ordered(&world), Some(99), "its order, behind a waypoint");
            world.unit_mut(index).chain = crate::routes::Chain::default();
            world.unit_mut(index).goal = Goal { target: attack, ..Goal::default() };
            let facing = crate::behavior::Facing::NONE;
            let point = crate::behavior::Point::Centre;
            let spot = Target::Location { x: 24, y: 24, point, facing };
            world.push_goal(index, Goal { target: spot, ..Goal::default() }, true);
            assert_eq!(ordered(&world).is_some(), waits, "kind {kind}: the attack waits");
        }
    }

    /// Between scans (0045ef78) a listed enemy's building stays listed while any tile of its
    /// footprint is in sight (00631b64), though the tile it stands on is not; out of sight
    /// altogether it goes, and on hard it stays.
    #[test]
    fn a_building_seen_at_its_edge_stays_listed() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        // The town centre covers tiles 39 to 41; the fighter sees three tiles.
        let building = world.spawn(2, 4, 40.5, 30.5, None).unwrap();
        world.set_war(1, 2, true);
        let mut sub = with_members(&[]);
        (sub.enemies[0], sub.enemy_count) = (building, 1);
        let mut step = super::tests::step(LAND, 1000);
        let kept = |world: &World<'_>, step: &super::Step| {
            let mut sub = sub.clone();
            super::drop_enemies(world, step, &mut sub);
            sub.enemy_count
        };
        assert_eq!(kept(&world, &step), 0, "nobody sees it");
        step.hard = true;
        assert_eq!(kept(&world, &step), 1, "hard asks nothing");
        step.hard = false;
        let _ = world.spawn(1, 1, 36.5, 30.5, None).unwrap();
        assert!(world.map().visibility(1, 39, 30) >= 2, "its edge is seen");
        assert!(world.map().visibility(1, 40, 30) < 2, "its own tile is not");
        assert_eq!(kept(&world, &step), 1, "still listed");
    }

    /// The movement tags (`TagMovementTypes` 0045e148): an empty sub-group has both; two
    /// soldiers that walk forests (the class's `passes_trees`) and not cliffs are tagged forest
    /// only; a third soldier that walks neither drops the forest tag.
    #[test]
    fn movement_tags_need_every_member() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 2;
        fixture.classes[1].passes_trees = true;
        // Tile class 9 is cliffs (`crate::routes::allowance`).
        fixture.classes[1].passes[9] = false;
        let mut other = fixture.classes[1];
        other.passes_trees = false;
        fixture.classes.push(other);
        let mut world = fixture.world(7);
        let mut sub = SubGroup::default();
        assert_eq!(super::movement_tags(&world, &sub), (true, true), "empty: both");
        for x in [30.5, 31.5] {
            let id = world.spawn(1, 1, x, 30.5, None).unwrap();
            sub.members.push(super::Member { id, ..super::Member::default() });
        }
        assert_eq!(super::movement_tags(&world, &sub), (true, false), "forest walkers");
        let id = world.spawn(1, 5, 32.5, 30.5, None).unwrap();
        sub.members.push(super::Member { id, ..super::Member::default() });
        assert_eq!(super::movement_tags(&world, &sub), (false, false), "one does not");
    }
}
