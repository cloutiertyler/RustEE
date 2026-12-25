//! A computer player's attack groups from the original's saved game
//! (`notes/computer_players.md` 1.6): `LoadAttackGroups_004513d3`, each group's
//! `EECPAttackGroup::Load` (00455a2f) with its task (`EECPAGTask::Load` 0044203e), its sub-groups
//! (`EECPAttackSubGroup::Load` 0045cfea, `EECPASGLand` 0044aa6b, the transports'
//! `EECPASGTransport::Load` 00450bf5) and their members (`EECPAttackSubGroupUnit::Load`
//! 00463d6d), with the personnel requests they hold (`EECPPersonnelRequest::Load_00481d95`), and
//! the repair passes the load runs once every unit exists: the group's
//! (`EECPAttackGroup::RepairPointers` 004563d1) and each sub-group's
//! (`EECPAttackSubGroup::RepairPointers` 0045da13).
//!
//! Where each field goes, read in the loaders and, for the destinations Ghidra lost, the
//! disassembly (0045d08d..0045d146, 0044aaa5..0044ab53):
//!
//! - the group: its task's kind (`+0x28`) and player (`+0x20`) give the mission and the enemy, its
//!   location's point the group's point, `+0x68` the area;
//! - a sub-group: the legs (`+0x60`, a tile and a word each, front first), the members' box
//!   (`+0x74`), the next leg's point (the base at `+0xcc`, so `+0xd0`), the point it marches on
//!   (the base at `+0xe4`, so `+0xe8`), its task (`+0xfc`: target `+0x118`, kind `+0x124`, mode
//!   `+0x128`, active `+0x12c`, location `+0x104`), its request's id (`+0x188`), `+0x198` (the
//!   scan's reach), the aggressiveness (`+0x19c`), its id (`+0x1a0`), the timers (`+0x1a4` scan,
//!   `+0x1a8` next, `+0x1b4` retarget, `+0x1bc` wait), the splits (`+0x1c8`), the state
//!   (`+0x1d0`), the standby byte (`+0x1df`), the post (`+0x1d8`) and the formation (`+0x1cc`);
//!   a land one's landing (the base at `+0x20c`), its transport (`+0x23c`, by id), its boarding
//!   (`+0x240`), the shore beyond the water (`+0x22c`) and the landings tried (`+0x1e8`); a
//!   transport's passengers (`+0x1e8`, by id) and how far they are (`+0x1f0`);
//! - a member: its unit (`+0x44`), target (`+0x48`), state (`+0x58`), outcome (`+0x5c`), courage
//!   (`+0x60`), boldness (`+0x64`), retarget time (`+0x78`), and the bytes `+0x80` (marked) and
//!   `+0x82` (standby).
//!
//! The sub-group's state is saved; its route query (`+0x194`) is not. A land one's record has a
//! byte for a query still waiting, and with members saved the load puts such a sub-group in state
//! 1004, which plans the route again (0044aa6b, [`planned_again`]). One saved in state 2000 with
//! its query done and not yet read finds none, and condition 1004 turns its task inactive
//! (`land_route::missing`); the legs it had read are saved and walked on. A member's
//! update time (`+0x70`) and the rally deadline (`+0x1c4`) are not saved: the member updates at
//! once, and a sub-group in state 1001 with no deadline gets one 10 s on (0045da13). The repair
//! drops members whose unit is gone; with the group's task naming no player (`+0x48` null) every
//! sub-group goes, otherwise those with no units and no request.
//!
//! Each sub-group with a member left ends its repair in slot 96 (0045dbd9), whose slot 102 draws
//! for the air's (00443952): [`World::count_repair_draws`] counts them before the towns' points
//! draw, and [`World::draw_repair`] makes them in each player's turn.
//!
//! The orders a group had posted and not yet run (`FUN_00441d0b`: its sub-group by id at `+0x1c`,
//! the kind at `+0x2c`) wait in its queue again ([`posted`]): a removal (kind 1), a split (kind
//! 2), and a split followed by kind 7 for the same sub-group, slot 91's switch. One for a
//! sub-group the repair dropped, or of another kind, is passed over.
//!
//! The task location's object is kept as the file names it (a town or an AI area, and the area at
//! its tile for a location naming nothing, `saved_object`) for the restart to take again from its
//! tile; the group's task and the other locations' objects
//! are not. Not kept, since nothing reads them once the file is loaded (`notes/computer_players.md`
//! 1.6): the group's own task (its kind, target and object; its mark `+0x6a` is kept, as
//! [`Group::finished`]) and `+0x60`, a sub-group's `+0x1ac`, `+0x1b0`, `+0x1b8` and
//! `+0x1dc..+0x1de`, and a member's `+0x50`, `+0x68`, `+0x6c` and `+0x81`. A sub-group's type
//! (`+0x1d4`) is its place's and a member's kind (`+0x54`) its unit's
//! (`computer::prophets::record_kind`). A sub-group past the port's bounds, or in a state, of a
//! kind or in a formation no code of the original's enters, is left out and counted, its units in
//! the pool **[port]**.

use super::super::land_route::LEGS_MAX;
use super::super::location_object::LocationObject;
use super::super::respond::fighting_kind;
use super::store::Groups;
use super::{
    Aggressiveness, CROSS, GROUPS_MAX, Group, KIND_ATTACK, Member, Mission, Posted, RALLY,
    SLOTS_MAX, SUBS, Share, Slot, SubGroup, UNIT_STATES,
};
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::computer_fields::{
    AttackGroup, GroupBase, GroupOrder, Member as SavedMember, Request, RequestItem,
    SubGroup as SavedSub,
};
use scenario::persist::Field as _;

/// The location kinds a saved base names (`LocationObject`).
const LOCATION_NOTHING: i32 = 0;
const LOCATION_AREA: i32 = 1;
const LOCATION_CHOKE: i32 = 2;
const LOCATION_FOREST: i32 = 3;
const LOCATION_HILL: i32 = 7;
const LOCATION_RECTANGLE: i32 = 8;
const LOCATION_CLIFF: i32 = 10;
const LOCATION_TOWN: i32 = 5;
/// The rally deadline the repair gives a sub-group rallying with none (0045da13).
const RALLY_AGAIN_MS: u32 = 10_000;
/// The scan's reach the port counts past (`+0x198` less this, `SubGroup::farther`).
const SCAN_BASE: i32 = 13;
/// The largest outcome a member holds (attack).
const OUTCOME_MAX: i32 = 2;

/// Why a saved sub-group was not kept, an index each into [`Placed::why`]: a state, kind or mode
/// out of range, an aggressiveness of no whole tenths, a split count, a post or formation, a
/// request past the port's bounds, a boarding or a transport the port has no value for, no place
/// left, and the port's own checks of a sub-group failing.
const WHY_STATE: usize = 0;
const WHY_KIND: usize = 1;
const WHY_AGGRESSIVENESS: usize = 2;
const WHY_SPLITS: usize = 3;
const WHY_POST: usize = 4;
const WHY_REQUEST: usize = 5;
const WHY_BOARDING: usize = 6;
const WHY_TRANSPORT: usize = 7;
const WHY_PLACE: usize = 8;
const WHY_CHECK: usize = 9;
pub(crate) const WHYS: usize = 10;

/// Whether the port's own checks of a saved sub-group (`SubGroup::known`) take `sub`.
fn checks(sub: &SubGroup) -> bool {
    assert!(sub.occupied(), "an empty one is the repair's to drop");
    let checked = sub.known();
    assert!(sub.partner == 0, "linked after");
    assert!(!checked || sub.requested || sub.slots.is_empty(), "slots in a request");
    checked
}

/// What a load did with a player's groups, for the tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) groups: u32,
    pub(crate) subs: u32,
    pub(crate) dropped: u32,
    pub(crate) why: [u32; WHYS],
}

/// A tile from a saved point, (0, 0) for one off the port's tiles (the original's -10000).
fn tile([x, y]: [i32; 2]) -> (u16, u16) {
    match (u16::try_from(x), u16::try_from(y)) {
        (Ok(x), Ok(y)) => (x, y),
        _ => (0, 0),
    }
}

/// The object a saved location names (`EECPILocation +0xc`, its base's word, kind and owner:
/// `FUN_0047c5f9`): a town of its owner's (kind 5), an AI area (kind 1, or 10 for its cliffs), a
/// choke point (2), a forest (3) or a hill (7); none for any other kind or a word out of range.
/// The file's ids are not the port's, whose towns a load numbers afresh, but the restart's slot 65
/// takes the object again from the tile before it is read (`area_groups::refresh`,
/// `location_object::reread`), which only a named object is. So the id of a hill or a cliff's area,
/// one of a count over every AI area there, is taken as 1 until then.
///
/// A location naming nothing (kind 0) takes the AI area at its tile as the original loads it: the
/// sub-group's repair (0045da13) runs its task's (004420da), whose `RepairPointers` (0047c676)
/// is `RefreshArea` (0047c6cc), where kinds 0 and 1 are one case. So the answer to an attack,
/// a bare point in play, draws a point of that area at each 6008 once the game was loaded. It is
/// an area here, id 1, until the restart finds the tile's or none.
///
/// So is one that named a forest or a choke point: that repair runs as the file is read, when the
/// map has its areas and hills but neither forests nor choke points, which the set-up floods
/// later (00427d42). The search finds none and the kind becomes 0 with the id kept, so slot 65
/// takes the tile's area. The post then outlives its forest (NeoEE's own files and the port's, at
/// 0047c743 and 0047c750: none found in any of them).
///
/// And so is one that named a rectangle area (kind 8): the load frees them before it reads the
/// file (`FUN_00426a47`), and the set-up makes them again last of all, so the repair's search
/// (0047c6cc's case 8) finds none.
fn saved_object(base: &GroupBase) -> LocationObject {
    let owner = u8::try_from(base.tail).ok().filter(|o| usize::from(*o) < PLAYER_COUNT_MAX);
    let object = match (base.signed, owner) {
        (LOCATION_TOWN, Some(owner)) => LocationObject::town(owner, base.word),
        (LOCATION_AREA, _) => u16::try_from(base.word)
            .ok()
            .filter(|id| *id != 0)
            .map_or(LocationObject::None, |id| LocationObject::Area { id }),
        (LOCATION_FOREST | LOCATION_CHOKE | LOCATION_RECTANGLE, _) if base.word != 0 => {
            LocationObject::Area { id: 1 }
        }
        (LOCATION_HILL, _) if base.word != 0 => LocationObject::Hill { id: 1 },
        (LOCATION_CLIFF, _) if base.word != 0 => LocationObject::Cliff { id: 1 },
        (LOCATION_NOTHING, _) => LocationObject::Area { id: 1 },
        _ => LocationObject::None,
    };
    let kinds = [
        LOCATION_NOTHING,
        LOCATION_AREA,
        LOCATION_CHOKE,
        LOCATION_FOREST,
        LOCATION_TOWN,
        LOCATION_HILL,
        LOCATION_RECTANGLE,
        LOCATION_CLIFF,
    ];
    assert!(kinds.contains(&base.signed) || object == LocationObject::None, "a kind that names");
    let nothing = base.signed == LOCATION_NOTHING;
    assert!(base.word != 0 || nothing || object == LocationObject::None, "an object by its id");
    object
}

/// The point of a saved base (`FUN_0047c5f9`: its point is the base's `+4`).
fn point(base: &GroupBase) -> (u16, u16) {
    tile(base.tile)
}

/// The place a saved sub-group of `kind` takes in a group whose places `taken` are used: the
/// first free of its type's places, in the order the original pushes them; `None` past them or
/// for a kind the port keeps no place for.
fn place_for(kind: i32, taken: &[bool; SUBS]) -> Option<usize> {
    let mut places = u8::try_from(kind).into_iter().flat_map(super::places_of);
    let place = places.find(|p| !taken[*p]);
    assert!(place.is_none_or(|p| p < SUBS), "a place in the group");
    assert!(place.is_none_or(|p| !taken[p]), "a free one");
    place
}

/// The unit a saved target's word names, `None` for -1. The member's repair looks any other word
/// up (00463fae), 0 too: the world's first unit, when it is a complex one. The task's (its slot
/// 2, which Ghidra lost) is taken to do the same **[likely: 0044213e writes -1 for none]**.
fn aimed(world: &World<'_>, word: u32) -> Option<u32> {
    let aimed = Some(word).filter(|id| *id != u32::MAX && (*id != 0 || world.first_unit_complex()));
    assert!(aimed != Some(u32::MAX), "none is no unit");
    assert!(aimed != Some(0) || world.unit(0).is_some(), "the first unit stands");
    aimed
}

/// Whether the unit a saved member or a request's slot names stays in it: the save has the unit,
/// of a class that fights (`FUN_004720bd`, asked by the repairs 0045da13 and 004820f0). The
/// repairs ask neither whether it lives nor whose it is, so a body named there stays
/// (`notes/computer_players.md` 1.6). One the load strands is alive until the whole set-up is done,
/// and leaves in its kill (`World::note_lost_to_attack`). A dead one the file no longer has is
/// erased: the lookup by id finds nothing.
fn stays(world: &World<'_>, player: u8, id: u32) -> bool {
    assert!(player != 0, "the world has no groups");
    let unit = world.unit(id).filter(|u| !u.deleted);
    let stays = unit.is_some_and(|u| fighting_kind(world.class_of(u)));
    assert!(!stays || id != u32::MAX, "none is no unit");
    stays
}

/// A saved member as the port's, `None` for a state or an outcome the port does not keep, or a
/// unit gone or of no fighting class (the sub-group's repair drops it, 0045da13).
fn member(world: &World<'_>, player: u8, saved: &SavedMember) -> Option<Member> {
    let id = saved.words[0];
    if !stays(world, player, id) {
        return None;
    }
    let state = u16::try_from(saved.words_58[0]).ok().filter(|s| UNIT_STATES.contains(s))?;
    let outcome = u8::try_from(saved.words_58[1]).ok().filter(|o| i32::from(*o) <= OUTCOME_MAX)?;
    let target = aimed(world, saved.words[1]);
    let share = |value: f32| (0.0..=1.0).contains(&value).then(|| Share::of(value));
    let [_, boldness, courage, _] = saved.floats;
    let member = Member {
        id,
        state,
        outcome,
        marked: saved.flags[0] != 0,
        standby: saved.flags[2] != 0,
        retarget_ms: saved.words[2],
        target: target.filter(|t| *t != id),
        courage: share(courage)?,
        boldness: share(boldness)?,
        // The record's priority (`+0x7c`) as it was made.
        priority: saved.words[3],
        ..Member::default()
    };
    assert!(member.due_ms == 0, "not saved: it updates at once");
    assert!(member.target != Some(member.id), "nobody attacks itself");
    Some(member)
}

/// The personnel request a sub-group holds (`+0x188`, looked up by id in the personnel's map,
/// 0045da13): each slot a unit (-1 for open), its class, its area and its ordered byte. The port
/// keeps the units held from the last slot to the first, the open slots' classes in order, which
/// of them were ordered, and how many held units fill slots before each open one
/// (`computer::personnel`). `None` for a request past the port's bounds.
fn take_request(
    world: &World<'_>,
    (player, sub): (u8, &mut SubGroup),
    requests: &[(i32, u16, Request<'_>)],
    at: usize,
) -> Option<()> {
    let (_, sequence, request) = &requests[at];
    // The repair (`RepairPointers` 004820f0) leaves a slot saved with none (-1) open and erases
    // one whose unit the save lacks (00482166); either is erased too when its class, or its
    // unit's, is none that fights (`FUN_00472067`).
    let fights = |class: u16| world.class(class).is_some_and(|c| c.present && fighting_kind(c));
    if usize::try_from(request.items.count()).ok()? > SLOTS_MAX {
        return None;
    }
    let mut repeated = 0u16;
    for (slot, item) in request.items.iter().enumerate() {
        let [unit, class, _] = item.words;
        if unit == u32::MAX {
            let Some(class) = u16::try_from(class).ok().filter(|c| fights(*c)) else { continue };
            sub.slots.push(Slot { unit: 0, class, ordered: item.flag != 0 });
        } else if stays(world, player, unit) {
            if met_before(&requests[..=at], slot, unit) {
                repeated += 1;
            } else {
                sub.slots.push(Slot::filled(unit));
            }
        }
    }
    (sub.requested, sub.sequence, sub.expiry_ms) = (true, *sequence, request.tail[1]);
    // The repair works the share out again, 1.0 of no slots (004821e0); and the personnel's, which
    // erased one, 0.0 of none (00484d5a), and of any the count that still holds those it erased
    // (`+0x38`, which 00484195 does not touch).
    if sub.slots.is_empty() && repeated == 0 {
        sub.emptied = super::Emptied::Filled;
    }
    sub.surplus = if sub.slots.is_empty() { 0 } else { repeated };
    // Its place: the town (`+0x2c`), the area (`+0x28`) and the tile (`+0x18`). The repair asks
    // again for our own town nearest the tile (`RefreshHomeTown` 00481c6b, at the end of
    // `RepairPointers` 004820f0), which the player's `Update` rebuilt just before (0043d8ed
    // calls 0055a091 first), so a request made at a town names the town's new id; one with no
    // tile, or with no town found, keeps the file's.
    let at = tile(request.tile);
    let point = (i32::from(at.0), i32::from(at.1));
    let nearest = if at == (0, 0) {
        0
    } else {
        super::super::towns::nearest_own_town_id(world, player, point)
    };
    let filed = u32::from_ne_bytes(request.word.to_ne_bytes());
    sub.home = if nearest == 0 { filed } else { nearest };
    (sub.asked_area, sub.asked_at) = (request.half, at);
    assert!(sub.slots.len() <= SLOTS_MAX, "a bounded request");
    assert!(sub.slots.iter().all(|s| s.unit == 0 || !s.ordered), "a filled slot waits for none");
    Some(())
}

/// Whether the personnel's repair (`RepairPointers` 0048379f) met `unit` before slot `slot` of the
/// last of `requests`: it walks the requests in their order, each one's slots from the back, and
/// erases every slot of a unit it has met, so one pooled twice stays in one request.
fn met_before(requests: &[(i32, u16, Request<'_>)], slot: usize, unit: u32) -> bool {
    assert!(unit != u32::MAX, "a slot with a unit");
    let Some(((_, _, own), before)) = requests.split_last() else { return false };
    let names = |item: RequestItem| item.words[0] == unit;
    assert!(own.items.iter().nth(slot).is_some_and(names), "its own slot");
    before.iter().any(|(_, _, request)| request.items.iter().any(names))
        || own.items.iter().skip(slot + 1).any(names)
}

/// Whether the load plans a land sub-group's route again (the end of `EECPASGLand::Load`
/// 0044aa6b): its query was waiting at the save and its record has members, counted before the
/// repair drops those whose unit is gone. Whatever its state was, it is 1004 then.
fn planned_again(saved: &SavedSub<'_>) -> bool {
    let waiting = saved.land.is_some_and(|land| land.flag != 0);
    let again = waiting && saved.common.members.count() != 0;
    assert!(saved.land.is_none() || saved.transport.is_none(), "land or a transport");
    assert!(!again || saved.land.is_some(), "only a land sub-group plans a route");
    again
}

/// The fields of a saved sub-group the port keeps, over a fresh one; `None` for a state, a
/// kind, a formation or a post the port does not enter.
pub(super) fn sub_group(
    world: &World<'_>,
    (player, now): (u8, u32),
    saved: &SavedSub<'_>,
    requests: &[(i32, u16, Request<'_>)],
) -> Result<SubGroup, usize> {
    let common = &saved.common;
    let task = &common.task;
    let mut sub = SubGroup::default();
    for member in common.members.iter().filter_map(|m| member(world, player, &m)) {
        if !sub.members.push(member) {
            return Err(WHY_REQUEST);
        }
    }
    // `RepairPointers` (0045dbd9) ends in slot 96, whose slot 83 sorts the members.
    crate::computer::member_order::sort_again(world, &mut sub, 1);
    let state = if planned_again(saved) { u32::from(CROSS) } else { common.word_b };
    sub.state = u16::try_from(state).map_err(|_| WHY_STATE)?;
    let kind = u8::try_from(task.signed[0]).map_err(|_| WHY_KIND)?;
    (sub.kind, sub.mode) = (kind, u8::try_from(task.signed[1]).map_err(|_| WHY_KIND)?);
    sub.active = task.flags[0] != 0;
    sub.target = aimed(world, task.words[0]);
    sub.enemy = u8::try_from(task.words[1]).ok().filter(|p| usize::from(*p) < PLAYER_COUNT_MAX);
    sub.location = point(&task.base);
    sub.object = saved_object(&task.base);
    (sub.point, sub.point_object) = (point(&common.bases[1]), saved_object(&common.bases[1]));
    sub.leg = point(&common.bases[0]);
    sub.taken = sub.leg != (0, 0);
    let mut legs = 0usize;
    // As many as the file check lets in (`crate::load_room`), as are the lists below.
    for spot in common.spots.iter() {
        rts_engine::room::push("route's legs", &mut sub.route, &mut legs, tile(spot.tile));
    }
    sub.legs = u16::try_from(legs).expect("bounded");
    let [low_x, low_y, high_x, high_y] = common.rectangle;
    (sub.low, sub.high) = (tile([low_x, low_y]), tile([high_x, high_y]));
    let [id, scan, next, _, _, retarget, _, wait] = common.words;
    (sub.id, sub.scan_ms, sub.next_ms) = (id, scan, next);
    (sub.retarget_ms, sub.wait_ms) = (retarget, wait);
    sub.farther = u8::try_from(common.signed[1].saturating_sub(SCAN_BASE)).unwrap_or(0);
    // Always a whole number of tenths from 1 to 10 (`Aggressiveness`).
    let tenths =
        (1u8..=10).find(|t| Aggressiveness(*t).value().to_bits() == common.float.to_bits());
    sub.aggressiveness = Aggressiveness(tenths.ok_or(WHY_AGGRESSIVENESS)?);
    sub.splits = u8::try_from(common.word_a).map_err(|_| WHY_SPLITS)?;
    sub.standby = common.flags[3] != 0;
    let [post, formation] = common.tail;
    sub.post = u8::try_from(post).map_err(|_| WHY_POST)?;
    sub.formation = u8::try_from(formation).map_err(|_| WHY_POST)?;
    if sub.state == RALLY {
        sub.rally_ms = now.wrapping_add(RALLY_AGAIN_MS);
    }
    // -1 names none (0045ddb0 writes it, the repair 0045da13 asks for it); 0 is the first
    // request the player made.
    let request = requests.iter().position(|r| r.0 == common.signed[0] && common.signed[0] != -1);
    if let Some(at) = request {
        take_request(world, (player, &mut sub), requests, at).ok_or(WHY_REQUEST)?;
    }
    if let Some(land) = saved.land {
        sub.landing = point(&land.bases[1]);
        sub.boarding = u8::try_from(land.signed).ok().filter(|b| *b <= 2).ok_or(WHY_BOARDING)?;
        sub.far = tile(land.tiles[1]);
        let mut used = 0usize;
        for spot in land.spots.iter() {
            let entry = (tile(spot.tile), spot.word);
            rts_engine::room::push("refused landings", &mut sub.used, &mut used, entry);
        }
        sub.used_count = u16::try_from(used).expect("bounded");
    }
    if let Some((_, passage)) = saved.transport {
        sub.carrier = u8::try_from(saved.kind).map_err(|_| WHY_TRANSPORT)?;
        sub.passage = u8::try_from(passage).ok().filter(|p| *p <= 2).ok_or(WHY_TRANSPORT)?;
    }
    assert!(sub.requested || sub.slots.is_empty(), "slots in a request");
    assert!(usize::from(sub.legs) <= LEGS_MAX, "a bounded route");
    assert!(!planned_again(saved) || sub.state == CROSS, "its route planned again");
    Ok(sub)
}

/// Links each land sub-group and its transport by place (`+0x23c`, a transport's `+0x1e8`, by
/// the sub-groups' ids), a link kept only where both name each other.
fn link(groups: &mut Groups, (player, slot): (u8, usize), saved_ids: &[(usize, u32, u32)]) {
    let place_of = |id: u32| saved_ids.iter().find(|(_, own, _)| *own == id && id != 0);
    for (place, own, partner) in saved_ids {
        let Some((other, _, back)) = place_of(*partner) else { continue };
        if back == own {
            let head = groups.head_mut((player, slot, *place)).expect("a sub-group placed");
            head.partner = u16::try_from(other + 1).expect("a place");
        }
    }
    assert!(saved_ids.iter().all(|(place, _, _)| *place < SUBS), "places in the group");
    assert!(saved_ids.len() <= super::store::KEPT_MAX, "each kept");
}

/// The orders kinds as a group's order keeps them (`+0x2c`): the removal, the split, and the
/// `SetState(0)` that follows a switch's split.
const ORDER_REMOVE: i32 = 1;
const ORDER_SPLIT: i32 = 2;
const ORDER_RESET: i32 = 7;

/// The orders group `slot` had posted, in the order posted, back in its queue: each names its
/// sub-group by id (`ids`: the place, the id, the partner). A split with the next order kind 7
/// for the same sub-group is a switch, and takes both.
fn posted(
    groups: &mut Groups,
    (player, slot): (u8, usize),
    orders: impl Iterator<Item = GroupOrder>,
    ids: &[(usize, u32, u32)],
) {
    let mut orders = orders.map(|o| (o.words[0], o.signed[1])).peekable();
    let mut kept = 0usize;
    for _ in 0..super::POSTED_MAX * 2 {
        let Some((id, kind)) = orders.next() else { break };
        let place = ids.iter().find(|(_, own, _)| *own == id && id != 0).map(|(p, _, _)| *p);
        let switch = kind == ORDER_SPLIT && orders.peek() == Some(&(id, ORDER_RESET));
        let order = match kind {
            ORDER_REMOVE => Some(Posted::Remove),
            ORDER_SPLIT if switch => Some(Posted::Switch),
            ORDER_SPLIT => Some(Posted::Split),
            _ => None,
        };
        if switch {
            let _ = orders.next();
        }
        if let (Some(place), Some(order)) = (place, order) {
            // A file may hold more than any game does.
            if groups.post_read((player, slot, place), order) {
                kept += 1;
            } else {
                groups.refuse_order(player);
            }
        }
    }
    assert!(kept <= super::POSTED_MAX * 2, "a bounded walk");
    assert!(groups.posted(player, slot).count() <= kept, "only those kept");
}

/// One saved group as the port's, at `slot`, its sub-groups the port cannot keep left out;
/// with the counts of sub-groups placed and dropped.
fn group(
    world: &mut World<'_>,
    (player, slot, now): (u8, usize, u32),
    saved: &AttackGroup<'_>,
    requests: &[(i32, u16, Request<'_>)],
    why: &mut [u32; WHYS],
) -> (u32, u32) {
    let enemy =
        u8::try_from(saved.task.words[1]).ok().filter(|p| usize::from(*p) < PLAYER_COUNT_MAX);
    // With no player named (`+0x48` null) the repair ends with no area either (004563d1).
    let area = if enemy.is_some() { saved.half } else { 0 };
    let kind = u8::try_from(saved.task.signed[0]).unwrap_or(KIND_ATTACK);
    let mission = if area != 0 {
        Mission::Personnel
    } else if super::holds(kind) {
        Mission::Defend
    } else {
        Mission::Attack
    };
    let made = Group {
        mission: Some(mission),
        enemy: enemy.unwrap_or(0),
        area,
        point: point(&saved.task.base),
        // Marked to go at the commander's clean-up (`+0x6a`).
        finished: saved.flag != 0,
        ..Group::default()
    };
    world.groups.begin(player, slot, made);
    let (mut placed, mut dropped) = (0u32, 0u32);
    let mut taken = [false; SUBS];
    let mut ids = [(0usize, 0u32, 0u32); super::store::KEPT_MAX];
    let mut linked = 0usize;
    // With no player named (`+0x48` null) the repair removes every sub-group.
    let subs = saved.subgroups.iter().filter(|_| enemy.is_some());
    for (ordinal, saved_sub) in (1u16..).zip(subs) {
        let made_sub = sub_group(world, (player, now), &saved_sub, requests);
        // The repair (004563d1) drops a sub-group with no units and no request, whatever its
        // state; a request with no slot left stays, and disbands it at its update.
        if made_sub.as_ref().is_ok_and(|sub| sub.count() == 0 && !sub.requested) {
            continue;
        }
        let place = place_for(saved_sub.kind, &taken).ok_or(WHY_PLACE);
        let (mut sub, place) = match (made_sub, place) {
            (Ok(sub), Ok(place)) if checks(&sub) => (sub, place),
            (Ok(_), Ok(_)) => {
                why[WHY_CHECK] += 1;
                dropped += 1;
                continue;
            }
            (Err(reason), _) | (_, Err(reason)) => {
                // What the port has no room for is counted with what play refuses.
                if [WHY_PLACE, WHY_REQUEST].contains(&reason) {
                    world.groups.refuse_sub(player);
                }
                why[reason] += 1;
                dropped += 1;
                continue;
            }
        };
        sub.ordinal = ordinal;
        // Only an area's sub-groups are against players of their own (`Head::enemy`).
        sub.enemy = sub.enemy.filter(|own| area != 0 || Some(*own) != enemy);
        let partner = match (saved_sub.land, saved_sub.transport) {
            (Some(land), _) => land.word,
            (None, Some((carried, _))) => carried,
            (None, None) => 0,
        };
        // A file may hold more than any game does.
        if !world.groups.fits(player, &sub) {
            world.groups.refuse_sub(player);
            why[WHY_REQUEST] += 1;
            dropped += 1;
            continue;
        }
        ids[linked] = (place, sub.id, partner);
        linked += 1;
        world.groups.put((player, slot, place), &sub);
        taken[place] = true;
        placed += 1;
    }
    link(world.groups, (player, slot), &ids[..linked]);
    posted(world.groups, (player, slot), saved.orders.iter(), &ids[..linked]);
    assert!(placed as usize <= SUBS, "a place each");
    assert!(world.groups.group(player, slot).mission.is_some(), "a group with a mission");
    (placed, dropped)
}

/// The sub-group types with the air's slot 102: the air's own and its transports' (vtable
/// 00826818).
const AIR_KINDS: [i32; 2] = [2, 4];

impl World<'_> {
    /// Counts what each computer player's repair draws as the file loads, for
    /// [`World::draw_repair`]: every sub-group with a member left runs slot 96 at the end of its
    /// own (0045dbd9), whose slot 102 draws for the air's (00443952). The group's repair runs its
    /// sub-groups' before it removes any (00456439, before 0045646d), so one it then drops draws
    /// too, and so does each of a player whose seat a person takes
    /// (`World::replace_seated_computers`, after the repair).
    pub(crate) fn count_repair_draws(&mut self, chunk: &scenario::players_fields::Chunk<'_>) {
        assert!(self.recording.loading, "under the loading flag");
        let mut owed = [0u32; PLAYER_COUNT_MAX];
        for (slot, player) in (0u8..).zip(chunk.players.iter()).take(PLAYER_COUNT_MAX) {
            let Some(saved) = player.computer.as_ref() else { continue };
            for group in saved.combat.groups.iter() {
                owed[usize::from(slot)] += self.group_repair_draws(slot, &group);
            }
        }
        assert!(owed[0] == 0, "the world has no groups");
        self.repair_draws = owed;
    }

    /// What the repair of one of player `slot`'s saved groups draws
    /// ([`World::count_repair_draws`]).
    pub(in crate::computer) fn group_repair_draws(&self, slot: u8, group: &AttackGroup<'_>) -> u32 {
        assert!(usize::from(slot) < PLAYER_COUNT_MAX, "a player");
        let standing = |id: &u32| stays(self, slot, *id);
        let mut draws = 0u32;
        for sub in group.subgroups.iter().filter(|sub| AIR_KINDS.contains(&sub.kind)) {
            let members = || sub.common.members.iter().map(|m| m.words[0]).filter(standing);
            if members().next().is_some() {
                draws += crate::computer::air_orders::draws(self, members());
            }
        }
        assert!(draws != 1, "both ranges or nothing");
        draws
    }

    /// Player `slot`'s repair's draws ([`World::count_repair_draws`]), after its towns' points in
    /// its own turn of `CreatePlayers_0052f327`'s pass (0043d8ed runs 0055a091 and then the
    /// combat manager's repair, 00471980). What they pick nothing reads: only the draws count.
    pub(crate) fn draw_repair(&mut self, slot: u8) {
        assert!(self.recording.loading, "under the loading flag");
        let owed = core::mem::take(&mut self.repair_draws[usize::from(slot)]);
        for _ in 0..owed {
            let _ = self.random_quotient();
        }
        assert!(self.repair_draws[usize::from(slot)] == 0, "once a load");
    }

    /// Computer player `slot`'s attack groups from its saved combat manager, into its free group
    /// slots in the file's order (`LoadAttackGroups_004513d3`), with their requests' order in the
    /// personnel's list kept (`sequence`) and the personnel's counter set past them.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    pub(in crate::computer) fn load_groups(
        &mut self,
        slot: u8,
        combat: &scenario::computer_fields::CombatManager<'_>,
    ) -> Placed {
        let now = self.now_milliseconds();
        let mut requests = [(0i32, 0u16, Request::blank()); super::store::KEPT_MAX];
        let mut count = 0usize;
        for (sequence, request) in (0u16..).zip(combat.requests.iter()) {
            let entry = (request.key, sequence, request);
            rts_engine::room::push("saved requests", &mut requests, &mut count, entry);
        }
        let made_requests = u16::try_from(combat.requests.count()).unwrap_or(u16::MAX);
        self.personnel[usize::from(slot)].set_requests(made_requests);
        let mut placed = Placed::default();
        let mut at = 0usize;
        for saved in combat.groups.iter() {
            rts_engine::room::place("attack groups", at, GROUPS_MAX);
            let (subs, dropped) =
                group(self, (slot, at, now), &saved, &requests[..count], &mut placed.why);
            at += 1;
            placed.groups += 1;
            placed.subs += subs;
            placed.dropped += dropped;
        }
        assert!(at <= GROUPS_MAX, "the port's groups");
        assert!(slot != 0, "the world has no groups");
        placed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario::persist::List;

    /// A loaded sub-group's mask, which the port's words do not keep, does not make the load
    /// drop it.
    #[test]
    fn a_loaded_sub_group_with_a_mask_is_kept() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        let mut sub = SubGroup::default();
        sub.members.push(Member { id, ..Member::default() });
        assert!(checks(&sub), "one with no mask");
        crate::computer::member_order::sort(&world, &mut sub);
        assert!(sub.passed != 0, "a member's mask");
        assert!(checks(&sub), "and one with it");
    }

    /// A saved target's word: -1 is none, and 0 the world's first unit when it is a complex one,
    /// an animal, and none when it is a tree or when there is no such unit (00463fae).
    #[test]
    fn a_saved_target_of_0_is_the_first_unit() {
        for (class, named) in [(1, Some(0)), (3, None)] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].unit_class = 2;
            fixture.classes[3].unit_class = 0;
            let mut world = fixture.world(5);
            assert_eq!(aimed(&world, 0), None, "nobody yet");
            assert_eq!(world.spawn(0, class, 3.5, 3.5, None), Ok(0), "the first unit");
            assert_eq!(aimed(&world, 0), named, "class {class}");
            assert_eq!(aimed(&world, 7), Some(7), "any other word stands");
            assert_eq!(aimed(&world, u32::MAX), None, "the word for none");
        }
    }

    /// A saved location naming nothing names the AI area at its tile once loaded, as the original's
    /// repair makes it (0047c676, 0047c6cc): the area's own after the re-read, none where the
    /// tile has none. So does one that named a choke point (kind 2) or a forest (3), which the
    /// repair looks for before the map has any; a cliff's area (10) stays one; a kind the game has
    /// no object of (4) names nothing.
    #[test]
    fn a_saved_bare_point_takes_the_area_at_its_tile() {
        use crate::computer::location_object::{LocationObject, reread};
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.analyze_map();
        let area = world.record_at((20, 20));
        assert!(area != 0, "a flat map is one area");
        let mut base = GroupBase { tile: [20, 20], word: 0, signed: 0, tail: 0 };
        let object = saved_object(&base);
        assert_eq!(reread(&world, object, (20, 20)), LocationObject::Area { id: area });
        assert_eq!(reread(&world, object, (0, 0)), LocationObject::None, "off the diamond");
        base.word = 9;
        for kind in [2, 3, 8] {
            base.signed = kind;
            let object = saved_object(&base);
            assert_eq!(reread(&world, object, (20, 20)), LocationObject::Area { id: area });
        }
        base.signed = 10;
        let cliff = saved_object(&base);
        assert_eq!(reread(&world, cliff, (20, 20)), LocationObject::Cliff { id: area });
        base.signed = 4;
        assert_eq!(saved_object(&base), LocationObject::None);
    }

    /// A group's saved orders wait in its queue again (`FUN_00441d0b`, kind at `+0x2c`, the
    /// sub-group's id at `+0x1c`, as a user's save holds a removal): a removal, a split and
    /// kind 7 after it for the same sub-group as the switch, and an order for a sub-group the
    /// load dropped, or of a kind the port has no form of, passed over.
    #[test]
    fn a_group_s_saved_orders_wait_again() {
        use super::super::LAND;
        let mut world_fixture = crate::world::tests::Fixture::new();
        world_fixture.players = 2;
        let world = world_fixture.world(3);
        let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.begin(1, 0, group);
        let sub = SubGroup {
            head: super::super::Head { id: 456, ..super::super::Head::EMPTY },
            ..SubGroup::EMPTY
        };
        world.groups.put((1, 0, LAND), &sub);
        let order = |id: u32, kind: i32| {
            let mut order = GroupOrder::blank();
            (order.words, order.signed) = ([id, 0, u32::MAX], [0, kind]);
            order
        };
        let saved = [
            order(456, ORDER_SPLIT),
            order(456, ORDER_RESET),
            order(999, ORDER_REMOVE),
            order(456, 5),
            order(456, ORDER_SPLIT),
            order(456, ORDER_REMOVE),
        ];
        posted(world.groups, (1, 0), saved.into_iter(), &[(LAND, 456, 0)]);
        let queue = world.groups.posted(1, 0);
        let expected = [Posted::Switch, Posted::Split, Posted::Remove]
            .map(|o| (u16::try_from(LAND).unwrap(), o));
        assert!(queue.eq(expected), "in the order posted, the others passed over");
    }

    /// A saved request's slots become the port's: the units held from the last slot to the
    /// first, the open slots' classes in order with their ordered marks, how many held units
    /// fill slots before each open one; a slot whose unit is gone is erased, not opened again
    /// (00482166 to 00482175), and so is one, open or held, of a class that does not fight, a
    /// citizen's here (`FUN_00472067`).
    #[test]
    fn a_saved_request_holds_its_slots_as_the_port_does() {
        const NONE: u32 = u32::MAX;
        let mut world_fixture = crate::world::tests::Fixture::new();
        world_fixture.players = 2;
        // Two more classes that fight.
        world_fixture.classes[3].unit_class = 5;
        world_fixture.classes[4].unit_class = 8;
        let mut world = world_fixture.world(3);
        let a = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let b = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
        let citizen = world.spawn(1, 2, 6.5, 4.5, None).unwrap();
        let item = |unit: u32, class: u32, flag: u8| RequestItem { words: [unit, class, 0], flag };
        let items = [
            item(a, 1, 0),
            item(NONE, 3, 1),
            item(NONE, 2, 0),
            item(b, 1, 0),
            item(NONE, 4, 0),
            item(999, 1, 0),
            item(citizen, 2, 0),
            item(NONE, 999, 0),
        ];
        let mut bytes = [0u8; 13 * 8];
        let mut request = Request::blank();
        request.items = List::encode(&items, &mut bytes).unwrap();
        request.tail = [0, 70_000];
        let mut sub = SubGroup::default();
        let requests = [(4, 4, request), (5, 5, request)];
        assert!(take_request(&world, (1, &mut sub), &requests, 0).is_some(), "taken");
        assert!(sub.held().eq([b, a]), "from the last slot to the first");
        assert!(
            sub.view().open().eq([3, 4]),
            "the open slots, the gone unit's and the citizens' erased"
        );
        let marks = sub.slots.iter().map(|s| (s.unit, s.ordered));
        let expected = [(a, false), (0, true), (b, false), (0, false)];
        assert!(marks.eq(expected), "each slot as it stood");
        assert_eq!((sub.sequence, sub.expiry_ms), (4, 70_000), "its place and expiry");
        // The same again in a later request: its units were met in the first, so its open slots
        // are all it keeps.
        let mut later = SubGroup::default();
        assert!(take_request(&world, (1, &mut later), &requests, 1).is_some(), "taken");
        assert!(later.held_count() == 0 && later.view().open().eq([3, 4]), "each unit once");
        // Twice in one request, the later slot stays (0048379f walks them from the back); a
        // request left with none is not a filled one.
        let twice = [item(a, 1, 0), item(NONE, 3, 0), item(a, 1, 0)];
        let mut bytes = [0u8; 13 * 3];
        request.items = List::encode(&twice, &mut bytes).unwrap();
        let mut once = SubGroup::default();
        assert!(take_request(&world, (1, &mut once), &[(0, 0, request)], 0).is_some(), "taken");
        assert!(once.slots.iter().map(|s| s.unit).eq([0, a]), "the last");
        // The count was taken with both (004820f0), so its share is 1.0 with a slot open.
        assert_eq!(once.surplus, 1, "one counted too many");
        assert!(super::super::request_filled(&once.view()), "two counted of two");
        let mut bytes = [0u8; 13];
        let mut only = Request::blank();
        only.items = List::encode(&twice[..1], &mut bytes).unwrap();
        let mut none = SubGroup::default();
        let requests = [(0, 0, request), (1, 1, only)];
        assert!(take_request(&world, (1, &mut none), &requests, 1).is_some(), "taken");
        assert_eq!(
            (none.slots.len(), none.emptied),
            (0, crate::computer::groups::Emptied::Unfilled)
        );
    }

    /// The repairs ask neither whether a unit lives nor whose it is (0045da13, 004820f0): a body the
    /// file names keeps its slot and its place in its sub-group; one the file no
    /// longer has does not.
    #[test]
    fn a_body_the_file_names_keeps_its_slot_and_its_place() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 2;
        let mut world = fixture.world(3);
        let unit = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        assert!(world.strand_loaded(unit, false), "killed");
        let items = [RequestItem { words: [unit, 1, 0], flag: 0 }];
        let mut bytes = [0u8; 13];
        let mut request = Request::blank();
        request.items = List::encode(&items, &mut bytes).unwrap();
        let load = |world: &World<'_>| {
            let mut sub = SubGroup::default();
            assert!(take_request(world, (1, &mut sub), &[(0, 0, request)], 0).is_some(), "taken");
            let mut saved = SavedMember::blank();
            (saved.words[0], saved.words_58[0]) = (unit, i32::from(UNIT_STATES[0]));
            (sub.held_count(), member(world, 1, &saved).is_some())
        };
        assert_eq!(load(&world), (1, true), "dead, and still there");
        let index = world.index_of(unit).unwrap();
        world.unit_mut(index).deleted = true;
        assert_eq!(load(&world), (0, false), "gone from the game");
    }

    /// The original counts a player's requests from 0 (`EECPPersonnel +0x2c`) and saves -1 for a
    /// sub-group with none (0045ddb0, 0045da13), so key 0 is the first request made. It was read
    /// as none: the request and its open slots were lost, and the next unit made went to a later
    /// one (oracle game 922002 from NeoEE's save at tick 5,700, a warship at tick 484).
    #[test]
    fn a_saved_request_of_key_0_is_the_first_made() {
        let mut world_fixture = crate::world::tests::Fixture::new();
        world_fixture.players = 2;
        let world = world_fixture.world(3);
        let items = [RequestItem { words: [u32::MAX, 1, u32::MAX], flag: 1 }];
        let mut bytes = [0u8; 13];
        let mut request = Request::blank();
        request.items = List::encode(&items, &mut bytes).unwrap();
        let requests = [(0, 0, request), (1, 1, Request::blank())];
        let load = |key: i32| {
            let mut saved = SavedSub::blank();
            saved.common.float = Aggressiveness(5).value();
            saved.common.signed[0] = key;
            let sub = sub_group(&world, (1, 0), &saved, &requests).expect("one the port keeps");
            (sub.requested, sub.sequence, sub.slots.len())
        };
        assert_eq!(load(0), (true, 0, 1), "the first request, its slot open");
        assert_eq!(load(1), (true, 1, 0), "the second, with no slot");
        assert_eq!(load(-1), (false, 0, 0), "none");
    }

    /// The members' repair (0045da13) keeps a fighter and drops a unit of a class that does not
    /// fight, here a citizen, and one the save lacks.
    #[test]
    fn a_saved_member_that_does_not_fight_is_dropped() {
        let mut world_fixture = crate::world::tests::Fixture::new();
        world_fixture.players = 2;
        let mut world = world_fixture.world(3);
        let fighter = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 4.5, None).unwrap();
        let kept = |id: u32| {
            let mut saved = SavedMember::blank();
            saved.words[0] = id;
            saved.words_58[0] = i32::from(UNIT_STATES[0]);
            member(&world, 1, &saved).map(|m| m.id)
        };
        assert_eq!(kept(fighter), Some(fighter), "it fights");
        assert_eq!(kept(citizen), None, "it does not");
        assert_eq!(kept(999), None, "nobody");
    }

    /// A land sub-group saved while its route query waited (the flag 0044c324 writes) comes back
    /// in state 1004 with its task still active, to plan the route again (0044aa6b); with the flag
    /// clear, or with no member in its record, it keeps the state it was saved in.
    #[test]
    fn a_saved_route_still_waiting_is_planned_again() {
        use super::super::ROUTE;
        use scenario::computer_fields::LandPart;
        use scenario::persist::measure;
        let mut world_fixture = crate::world::tests::Fixture::new();
        world_fixture.players = 2;
        let mut world = world_fixture.world(3);
        let unit = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let mut saved_member = SavedMember::blank();
        saved_member.words[0] = unit;
        let mut bytes = [0u8; 256];
        let length = usize::try_from(measure(&saved_member).unwrap()).unwrap();
        let members = List::encode(&[saved_member], &mut bytes[..length]).unwrap();
        let load = |flag: u8, members: List<'_, SavedMember>| {
            let mut saved = SavedSub::blank();
            saved.common.word_b = u32::from(ROUTE);
            saved.common.float = Aggressiveness(5).value();
            (saved.common.members, saved.common.task.flags[0]) = (members, 1);
            saved.land = Some(LandPart { flag, ..LandPart::blank() });
            let sub = sub_group(&world, (1, 0), &saved, &[]).expect("a sub-group the port keeps");
            (sub.state, sub.active, sub.count())
        };
        assert_eq!(load(1, members), (CROSS, true, 1), "planned again");
        assert_eq!(load(0, members), (ROUTE, true, 1), "no query waited");
        assert_eq!(load(1, List::blank()), (ROUTE, true, 0), "nobody to plan for");
    }

    /// The places a group's saved sub-groups take: as many of land's, and of the transports', as
    /// the user's saved games hold in a group (17 and 5), all different, until the type has no
    /// place left; the storms' kinds 7 and 8 have places too.
    #[test]
    fn saved_sub_groups_take_their_types_places() {
        let mut taken = [false; SUBS];
        for (kind, least) in [(0, 17), (4, 5)] {
            let mut count = 0;
            while let Some(place) = place_for(kind, &taken) {
                assert!(!core::mem::replace(&mut taken[place], true), "a free place");
                let carries = crate::computer::groups::is_ferry(place);
                assert_eq!(carries, kind == 4, "of its type");
                count += 1;
            }
            assert!(count >= least, "{count} places for kind {kind}");
        }
        assert!(place_for(3, &taken).is_none(), "the ferries share theirs");
        assert!(place_for(1, &taken).is_some(), "the sea's are its own");
        let storms = (Some(super::super::HURRICANE), Some(super::super::STORM));
        assert_eq!((place_for(7, &taken), place_for(8, &taken)), storms, "one each");
    }
}
