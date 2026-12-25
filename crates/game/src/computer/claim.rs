//! A won fighter claimed by an attack group (`notes/computer_players.md` 5.2.17 and 5.2.21):
//! the conversion pass (`FUN_00483114`, step 3) first offers a fighter won from another player
//! to the attack commander (`AnyAttackGroupMatchesMobileUnit_0046f4c1` → `FUN_00450dc2` →
//! `ScoreForUnit` 00453cf1), and pools it (`AddNewUnitToPool` 00483c59) only when no group takes
//! it.
//!
//! - **The screen** (0046f4c1): a unit of a citizen's (unit class 6) or a fishing boat's (22)
//!   class, or of a building's (class slot 21), is taken by nobody.
//! - **The groups** (00450dc2): each from the last, until one takes it.
//! - **One group** (00453cf1): the unit's sub-group type (`FUN_00455986`); each sub-group of that
//!   type (`+0x1d4`) from the last, its position asked unforced (slot 16 with 0, so up to 5 s
//!   old, `groups::locate`), and the squared distance from the unit's position (`+0x13c`,
//!   `+0x14c`) to that tile (`FUN_004446ae`, `fisub` and products on the x87 stack) compared
//!   unrounded below 324 (`DAT_008275bc`, 18 tiles) puts the sub-group in a multimap keyed by
//!   the distance stored as `f32` (an equal key after those it holds). The map's order is
//!   `greater` (`FUN_00408f25` sends a key above a node's left, the order the targets' scores
//!   use), so its first, the farthest within reach and among equals the one met first, takes the
//!   unit through slot 1 (`AddUnit` 0045973a).
//! - **`AddUnit`**: a unit already a member only has slot 96 run; otherwise a member record is made
//!   (`FUN_00455331`) and its slot 18 draws its personality (`RandomizePersonality` 00463340,
//!   [`draw_personality`]), slot 83 marks the formation, and a unit not inside a container
//!   (`+0x1d8`) is ordered to the next leg's point when the sub-group falls back (3004) with one
//!   set, else to the sub-group's position (slot 16 unforced), the tile's centre, with action
//!   8000 (slot 57); slot 96 follows (`RefreshDerivedState` 0045d7bb: slot 81 only for a point
//!   `+0xe8` off the map, as a new sub-group's is, whose first unit is so ordered twice
//!   ([`refresh`]); slot 83 again, which finds the members in order and marked; slots 19, 20,
//!   102 and 103, caches of the members that the port reads from them when asked).
//!
//! The type is the original's ([`sub_group_type`]); the port makes sub-groups of types 0 to 2,
//! 5 and 6 ([`groups::place_of`]), so a unit of types 3, 4, 7 or 8 finds none, as it would find
//! none in a group the original made without one. A sub-group holds at most
//! [`groups::MEMBERS_MAX`] units, more than any player has **[port]**. The port's stand-in: of the
//! personality the member keeps the courage (`+0x60`) and the boldness (`+0x64`), which the
//! casters (`prophets`) and the land routes' weights (`land_route`) read. The other two
//! (`+0x68`, `+0x6c`) are drawn, for the generator, and dropped: in the original only the draw
//! that sets them and the saved game touch them, and no decision reads them **[sure: every
//! access to the member's record, 2026-12-25]**.

use super::groups::{self, GROUPS_MAX, MEMBERS_MAX, Member, SUBS};
use crate::scalar::X87;
use crate::world::World;

/// The squared distance under which a sub-group may take the unit (`DAT_008275bc`, 324.0f).
const CLAIM_SQUARED: f64 = 324.0;
/// The unit classes never claimed: citizens and fishing boats.
const UNCLAIMED_KINDS: [i32; 2] = [6, crate::units::FISHING_BOAT_CLASS];
const _: () = assert!(CLAIM_SQUARED == 18.0 * 18.0, "eighteen tiles");

/// The sub-group types of the land (0), the sea (1) and the air (2).
pub(super) const LAND_TYPE: u8 = 0;
const SEA_TYPE: u8 = 1;
const AIR_TYPE: u8 = 2;
/// The helicopters' (5) and the Anti Matter Storm's (8), both land sub-groups underneath.
pub(super) const HELICOPTER_TYPE: u8 = 5;
pub(super) const STORM_TYPE: u8 = 8;
/// The type no sub-group takes (`FUN_00455986`'s default, 100).
pub(super) const NO_TYPE: u8 = 100;
/// The limited units' kind (`+0x4cc` 0x1b), the submarines' unit class (10), and the two objects
/// typed apart (0xb6 at sea, 0x294 in the air).
const LIMITED_KIND: i32 = 0x1b;
const SUBMARINE_CLASS: i32 = 10;
/// The submarines' type of sub-group (`EECPASGSubmarine`).
pub(super) const SUBMARINES_TYPE: u8 = 6;
const SEA_OBJECT: u16 = 0xb6;
const AIR_OBJECT: u16 = 0x294;
/// The helicopters' unit classes, whose class slot 23 (`+0x5c`) answers yes: of the class
/// vtables the factory (`EEUnitClass_cpp_0062188d`) stores, those of unit classes 7 and 26
/// hold 004b129c (`mov al, 1`); 16, 17, 18 and 29 hold 006264ed (the flier bit), which the
/// air classes' earlier test (`FUN_00404b37`) keeps from being asked; every other 004b129f (0).
pub(super) const HELICOPTER_CLASSES: [i32; 2] = [7, 26];

/// `GetSubGroupKindForClass_00455986` (`notes/computer_players.md` 5.2.18) on the class flags
/// `+0x5d4` of `class`, object `object`: the land bit (2), or the limited units' kind, is 0;
/// else on water object 0xb6 is 7, a transport 3, a submarine 6 and any other ship 1; else in
/// the air object 0x294 is 8, a transport 4, a helicopter 5 and any other flier 2; anything
/// else 100.
pub(crate) fn sub_group_type(class: &crate::classes::Class, object: u16) -> u8 {
    let ground = crate::can_path::on_land(class.unit_class, object);
    let transport = crate::transport::KINDS.contains(&class.unit_class);
    let type_ = if ground || class.unit_kind == LIMITED_KIND {
        LAND_TYPE
    } else if crate::collision::on_water(class.unit_class) {
        match object {
            SEA_OBJECT => 7,
            _ if transport => 3,
            _ if class.unit_class == SUBMARINE_CLASS => SUBMARINES_TYPE,
            _ => SEA_TYPE,
        }
    } else if crate::flight::flies(class.unit_class) {
        match object {
            AIR_OBJECT => 8,
            _ if transport => 4,
            _ if HELICOPTER_CLASSES.contains(&class.unit_class) => 5,
            _ => AIR_TYPE,
        }
    } else {
        NO_TYPE
    };
    assert!(type_ <= 8 || type_ == NO_TYPE, "a type the switches know");
    assert!(type_ != LAND_TYPE || ground || class.unit_kind == LIMITED_KIND, "land walks");
    type_
}

/// `AnyAttackGroupMatchesMobileUnit_0046f4c1` for unit `id`, now `player`'s: whether one of the
/// player's attack groups took it.
pub(crate) fn claim(world: &mut World<'_>, player: u8, id: u32) -> bool {
    let Some(unit) = world.unit(id).copied() else { return false };
    let class = world.kind(unit.owner, unit.class);
    if UNCLAIMED_KINDS.contains(&class.unit_class) || crate::units::is_building(class) {
        return false;
    }
    let Some(place) = groups::place_of(sub_group_type(class, unit.class)) else { return false };
    let now = world.now_milliseconds();
    for slot in (0..GROUPS_MAX).rev() {
        if world.groups.group(player, slot).mission.is_none() {
            continue;
        }
        if let Some(place) = farthest_in_reach(world, (player, slot), place, (now, &unit)) {
            add_unit(world, (player, slot, place), &unit, now);
            assert!(unit.owner == player, "a unit of the player's");
            return true;
        }
    }
    assert!(place < SUBS && groups::own_place(place) == place, "a type's own place");
    false
}

/// `ScoreForUnit` (00453cf1) on group `slot`: the place of its sub-group of the type kept at
/// `own` (a split is of its land or sea one, parted submarines of theirs) farthest from `unit` within 18 tiles of its
/// position, the multimap's first (`FUN_00408f25` orders by `greater`).
/// A unit won inside another, off the map at -10000 on both axes (`TakeUnitOffMap_005ef8a8`), is in
/// reach of none, though the port keeps the place it left; each position is asked all the same.
fn farthest_in_reach(
    world: &mut World<'_>,
    (player, slot): (u8, usize),
    own: usize,
    (now, unit): (u32, &crate::units::Unit),
) -> Option<usize> {
    let mut best: Option<(f32, usize)> = None;
    let (order, count) = world.groups.vector(player, slot);
    let off = crate::missiles::OFF_MAP;
    let at = if unit.held { (off, off) } else { (unit.x, unit.y) };
    for place in order[..count].iter().rev().copied() {
        let sub = world.groups.view((player, slot, place));
        let split = groups::is_split(place) && groups::own_place(place) == own;
        let of_type = place == own || split;
        if !sub.occupied() || !of_type {
            continue;
        }
        let (x, y) = groups::position_at(world, now, (player, slot, place));
        let dx = X87::load(at.0) - X87::load_double(f64::from(x));
        let dy = X87::load(at.1) - X87::load_double(f64::from(y));
        let squared = dy * dy + dx * dx;
        if squared.double() >= CLAIM_SQUARED {
            continue;
        }
        // The key is the distance stored (`fst dword`); a greater key goes before, a later
        // equal one after.
        let key = squared.store();
        if best.is_none_or(|(held, _)| key > held) {
            best = Some((key, place));
        }
    }
    assert!(best.is_none_or(|(key, _)| f64::from(key) <= CLAIM_SQUARED), "within reach");
    assert!(best.is_none() || !unit.held, "none from off the map");
    assert!(best.is_none_or(|(_, place)| place < SUBS), "a place in the group");
    best.map(|(_, place)| place)
}

/// `AddUnit` (slot 1, 0045973a) of the sub-group at `place` for `unit`.
pub(super) fn add_unit(
    world: &mut World<'_>,
    (player, slot, place): (u8, usize, usize),
    unit: &crate::units::Unit,
    now: u32,
) {
    let sub = world.groups.view((player, slot, place));
    if sub.has_member(unit.id) {
        // One it has already is not added again, but slot 96 runs all the same.
        refresh(world, now, (player, slot, place));
        return;
    }
    assert!(sub.members.len() < MEMBERS_MAX, "room for every unit");
    let mut member = Member { id: unit.id, ..Member::default() };
    draw_personality(world, unit, &mut member);
    // Slot 83 (0045aa2f): the members in priority order before the move.
    let mut sorted = world.groups.sub((player, slot, place));
    sorted.members.push(member);
    super::member_order::sort(world, &mut sorted);
    world.groups.put((player, slot, place), &sorted);
    let carried = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
    if !carried {
        let sub = world.groups.view((player, slot, place));
        let leg = (sub.state == groups::RETREAT && sub.leg != (0, 0)).then_some(sub.leg);
        let goal = match leg {
            Some(leg) => leg,
            None => groups::position_at(world, now, (player, slot, place)),
        };
        let goal = (goal, crate::behavior::Point::Centre);
        let given = super::order_unit::walk(world, (player, unit.id), goal, false);
        // Through `OrderUnit` 0045cbea, which counts it with the think's orders; the air's own
        // slot 57 (00442ad8) counts none.
        if given
            && groups::type_at(place) != super::intelligence::AIR
            && groups::available(world, player, unit.id)
        {
            world.groups.count_order(player);
        }
    } else if crate::flight::flies(world.class_of(unit).unit_class) {
        // A flier inside something (`class+0x5d4` bit 0: an airplane, or a Mech Ares or Apollo
        // aboard a ship, which `dbobjects` lets fly and ride) goes to an active task's
        // location, and without one to a tile near its holder, its draws made (slot 64). Only
        // the air's slot 64 (0044355f) sends it; the others' (`OrderUnitToPoint` 0045d55b)
        // order it through `OrderUnit`, which refuses a unit off the map.
        let sub = world.groups.view((player, slot, place));
        let member = sub.members.iter().find(|m| m.id == unit.id).copied();
        let location = sub.active.then_some(sub.location);
        let goal = location.or_else(|| beside_holder(world, unit));
        if let Some((member, goal)) = member.as_ref().zip(goal)
            && groups::type_at(place) == super::intelligence::AIR
        {
            super::air_orders::send_one(world, player, member, goal);
        }
    }
    // Slot 96 comes last, after the order.
    refresh(world, now, (player, slot, place));
    let sub = world.groups.view((player, slot, place));
    assert!(sub.has_member(unit.id), "a member");
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
}

/// Slot 96 (`RefreshDerivedState` 0045d7bb) of the sub-group at `place`: slot 81 for a point off
/// the map, slot 83, and the air's draws (slot 102); the port derives its other parts where they
/// are read. The air's slot 81 only stores the point; the others' (`GatherAtPosition` 0045ad9b)
/// also orders every member that can take one there, the last first (0045af65), and each order
/// counts with the think's: a new sub-group's first unit counts twice, its join's order and this
/// one, which sets the retarget times of the same think 100 ms later (0046370e; oracle seed
/// 40004, tick 8,071).
fn refresh(world: &mut World<'_>, now: u32, (player, slot, place): (u8, usize, usize)) {
    assert!(player != 0, "the world has no groups");
    assert!(place < SUBS, "a place in the group");
    let mut sub = world.groups.sub((player, slot, place));
    let air = groups::type_at(place) == super::intelligence::AIR;
    gather_lost(world, now, (player, air), &mut sub);
    // Its slot 83 sorts again, which turns a long list of equals about.
    super::member_order::sort_again(world, &mut sub, 1);
    world.groups.put((player, slot, place), &sub);
    if groups::type_at(place) == super::intelligence::AIR {
        super::air_orders::refresh(world, &sub);
    }
}

/// The first step of slot 96: slot 81 for a point off the map, but while a file loads
/// (`DAT_00918e98`, 0045d7d4). So the area groups a file game's set-up makes keep their points off
/// the map, and the next unit to join one, or to leave it with somebody left, calls every member
/// to where the sub-group stands (a scenario's game at its tick 31).
pub(super) fn gather_lost(
    world: &mut World<'_>,
    now: u32,
    (player, air): (u8, bool),
    sub: &mut groups::SubGroup,
) {
    if world.recording.loading || sub.members.is_empty() {
        return;
    }
    if air {
        groups::gather_off_map(world, now, sub);
    } else if !groups::on_map(world, sub.point) {
        sub.point = groups::rally_point(world, now, sub);
        let goal = (sub.point, crate::behavior::Point::Centre);
        for member in sub.members.iter().rev() {
            if groups::ready(world, player, member)
                && super::order_unit::walk(world, (player, member.id), goal, false)
            {
                world.groups.count_order(player);
            }
        }
    }
    assert!(player != 0, "the world has no groups");
    assert!(!world.recording.loading, "a game under way");
}

/// A tile within ten of the one `unit` is carried by (0045973a: its holder's tile grown by 10,
/// never below 0, and at most ten tries), or none.
fn beside_holder(world: &mut World<'_>, unit: &crate::units::Unit) -> Option<(u16, u16)> {
    let crate::transport::Ferry::Carried { transport } = unit.ferry else { return None };
    let holder = world.unit(transport).filter(|h| !h.held)?;
    let (x, y) = holder.corner(world.class_of(holder).tile_size.clamp(1, 16));
    let (x, y) = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
    let area = (((x - 10).max(0), (y - 10).max(0)), (x + 10, y + 10));
    let found = find_location(world, area, 10, |_, _| true);
    assert!(transport != unit.id, "nobody carries itself");
    assert!(found.is_none_or(|(_, row)| i32::from(row) <= y + 10), "in the box");
    found
}

/// `EEFOFindLocation` (00633277): up to `tries` draws of a tile in the box from `low` to `high`,
/// both ends in, its y before its x, until one the map holds a tile at passes `screen`
/// (`EEFOLocationScreenEnsureContinentAndPathOverlay::Screen` 00629111 with its on-map flag,
/// `MapGetTileAtPoint` 0040dd00).
pub(super) fn find_location(
    world: &mut World<'_>,
    (low, high): ((i32, i32), (i32, i32)),
    tries: u32,
    screen: impl Fn(&World<'_>, (u32, u32)) -> bool,
) -> Option<(u16, u16)> {
    assert!(low.0 >= 0 && low.1 >= 0, "clamped to the map's low edges");
    assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
    let side = world.map().side();
    let whole = |v: i32| u32::try_from(v).expect("not negative");
    for _ in 0..tries {
        let y = world.random_integer(whole(low.1), whole(high.1));
        let x = world.random_integer(whole(low.0), whole(high.0));
        // The grid's corners outside the map's diamond hold no tile (0040dd00).
        if world.map().tile(x, y).is_some() && screen(world, (x, y)) {
            assert!(x < side && y < side, "a tile of the grid");
            return Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?));
        }
    }
    None
}

/// `RandomizePersonality` (00463340; `notes/computer_players.md` 5.2.5's "A member's
/// personality"): the member record's draws for `unit`, every one `low + (high − low)·Generate()`
/// (`FUN_005531a8`) but the plain fraction of the melee branch. Four plain draws; then for a
/// class with no attack two more, for a melee class five, for any other three. The record keeps
/// two of the values, its boldness (`+0x64`) and courage (`+0x60`), and more than ten kills
/// (`u+0x332`) add a hundredth each to the courage, up to 1; `+0x68` and `+0x6c`, which nothing
/// the port runs reads, are drawn and dropped.
pub(crate) fn draw_personality(
    world: &mut World<'_>,
    unit: &crate::units::Unit,
    member: &mut Member,
) {
    use super::groups::Share;
    let class = *world.kind(unit.owner, unit.class);
    let before = world.random_state();
    for _ in 0..4 {
        let _ = world.random_range(0.0, 1.0);
    }
    let (courage, boldness);
    if class.attack <= 0.0 {
        boldness = world.random_range(0.5, 1.0);
        let _ = world.random_range(0.0, 1.0);
        courage = 0.0;
    } else if class.melee {
        let _ = world.random_range(0.45, 0.95);
        let _ = world.random_range(0.01, 0.1);
        let (low, high) = if class.casts_powers { (0.05, 0.25) } else { (0.75, 1.0) };
        courage = world.random_range(low, high);
        let eager = world.random_quotient() <= 0.1f32;
        let (low, high) = if eager { (0.65, 1.0) } else { (0.45, 0.95) };
        boldness = world.random_range(low, high);
    } else {
        let splash = class.area_effect != 0.0;
        let _ = if splash { world.random_range(0.69, 1.0) } else { world.random_range(0.35, 0.7) };
        if class.maximum_velocity <= 0.5 {
            boldness = world.random_range(0.05, 0.8);
            courage = world.random_range(0.25, 0.75);
        } else {
            courage = world.random_range(0.5, 1.0);
            let high = if class.maximum_velocity > 0.75 { 1.0 } else { 0.55 };
            boldness = world.random_range(0.35, high);
        }
    }
    (member.courage, member.boldness) = (Share::of(courage), Share::of(boldness));
    if unit.kills > 10 {
        // One store, after the sum (00463654..0046367e, disassembled).
        let raised = X87::load(f32::from(unit.kills)) * 0.1f32 * 0.1f32 + courage;
        member.courage = Share::of(if 1.0 < raised.double() { 1.0 } else { raised.store() });
    }
    assert_ne!(world.random_state(), before, "drawn");
    assert_eq!(unit.id, member.id, "the unit's own record");
}

#[cfg(test)]
mod tests {
    use super::super::groups::{Group, Mission, SPLIT, SubGroup};
    use super::super::intelligence::{AIR, LAND, SEA};
    use crate::computer::groups::Head;

    /// The search (00633277) draws again for a tile in the corner of the grid outside the map's
    /// diamond, where 0040dd00 finds no tile: a box all outside takes every try and finds none,
    /// and one across the edge only ever gives a tile of the map (oracle seed 40004, tick 4347,
    /// an airplane whose Airport stands near the edge).
    #[test]
    fn a_tile_off_the_maps_diamond_is_drawn_again() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(2);
        assert!(world.map().side() > 4 && world.map().tile(0, 0).is_none(), "a corner");
        let corner = ((0, 0), (1, 1));
        let start = world.random_state();
        assert_eq!(super::find_location(&mut world, corner, 3, |_, _| true), None);
        let after = world.random_state();
        world.random = rts_engine::random::Random::with_state(start);
        for _ in 0..6 {
            let _ = world.random_integer(0, 1);
        }
        assert_eq!(world.random_state(), after, "three tries of two draws");
        for _ in 0..64 {
            let found = super::find_location(&mut world, ((0, 0), (16, 16)), 64, |_, _| true);
            let (x, y) = found.expect("part of the box is on the map");
            assert!(world.map().tile(x.into(), y.into()).is_some(), "a tile of the map");
        }
    }

    /// `AddUnit` (0045973a) given a unit the sub-group already has adds nothing and orders
    /// nothing, but still ends in slot 96 (0045d7bb): the air's slot 102 (00443952) draws, as
    /// it would asked by itself, and the land's leaves the generator alone.
    #[test]
    fn a_member_given_again_still_refreshes_the_air() {
        for place in [LAND, AIR] {
            // The same world twice: one given the member again, one asked for slot 102 alone.
            let states = [true, false].map(|given| {
                let mut fixture = crate::world::tests::Fixture::sized(32);
                fixture.players = 3;
                let mut world = fixture.world(3);
                let id = world.spawn(1, 1, 30.5, 30.5, None).unwrap();
                let group = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
                world.groups.begin(1, 1, group);
                let point = (30, 30);
                let head = Head { kind: 8, active: true, point, ..Head::EMPTY };
                let sub = SubGroup::manned(head, &[id]);
                world.groups.put((1, 1, place), &sub);
                let before = world.random_state();
                let unit = *world.unit(id).unwrap();
                if given {
                    super::add_unit(&mut world, (1, 1, place), &unit, 1000);
                } else {
                    super::super::air_orders::refresh(&mut world, &sub);
                }
                assert_eq!(world.groups.view((1, 1, place)).count(), 1, "added nowhere");
                assert_eq!(world.unit(id).unwrap().order, unit.order, "ordered nowhere");
                (before, world.random_state())
            });
            let [(before, given), (_, drawn)] = states;
            assert_eq!(given != before, place == AIR, "the air's draws alone");
            assert!(place != AIR || given == drawn, "slot 102's, once");
        }
    }

    /// `ScoreForUnit` (00453cf1) and `AddUnit` (0045973a) on a 64-tile map: player 1's group has
    /// a land sub-group at (30, 30), a split land one at (36, 30) and a sea one at (39, 30). A
    /// land unit won at (40.5, 30.5) is taken by the farther land sub-group within 18 tiles,
    /// the land one (squared distance 10.5² + 0.5² = 110.5 against the split's 20.5: the
    /// multimap's order is `greater`), never the sea's; it draws the personality (seven draws
    /// for a ranged fighter) and is sent to that sub-group's position. A unit won 19 tiles from
    /// every one is taken by nobody.
    #[test]
    fn a_won_fighter_joins_the_farthest_sub_group_of_its_type_in_reach() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.groups.begin(
            1,
            1,
            Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() },
        );
        for (place, x) in [(LAND, 30.5), (SPLIT, 36.5), (SEA, 39.5)] {
            let id = world.spawn(1, 1, x, 30.5, None).unwrap();
            let point = (30, 30);
            let head = Head { kind: 8, active: true, point, ..Head::EMPTY };
            let sub = SubGroup::manned(head, &[id]);
            world.groups.put((1, 1, place), &sub);
        }
        let won = world.spawn(1, 1, 40.5, 30.5, None).unwrap();
        let before = world.random_state();
        assert!(super::claim(&mut world, 1, won), "taken");
        assert_ne!(world.random_state(), before, "the personality drawn");
        assert_eq!(world.groups.ordered(1), 1, "sent, which the commander counts");
        let subs = world.groups.subs(1, 1);
        assert_eq!(
            (subs[LAND].count(), subs[LAND].members[1].id),
            (2, won),
            "the land one took it"
        );
        assert_eq!((subs[SPLIT].count(), subs[SEA].count()), (1, 1), "the others did not");
        let order = world.unit(won).unwrap().order;
        assert_eq!(order, crate::units::Order::Move { goal: (30, 30) }, "to the land one");
        assert!(super::claim(&mut world, 1, won), "a member again: taken, nothing added");
        assert_eq!(world.groups.view((1, 1, LAND)).count(), 2, "once");
        assert_eq!(world.groups.ordered(1), 1, "nor ordered again");
        let far = world.spawn(1, 1, 55.5, 30.5, None).unwrap();
        assert!(!super::claim(&mut world, 1, far), "nobody within 18 tiles");
        // One won inside another is off the map (005ef8a8), far from all, wherever it was last.
        let aboard = world.spawn(1, 1, 40.5, 30.5, None).unwrap();
        let index = world.index_of(aboard).unwrap();
        world.unit_mut(index).held = true;
        assert!(!super::claim(&mut world, 1, aboard), "in no reach from off the map");
        world.unit_mut(index).held = false;
        assert!(super::claim(&mut world, 1, aboard), "let out, it is taken");
    }

    /// `FUN_00455986`: the land bit or the limited kind is 0, ships 1 (submarines 6, transports
    /// 3, object 0xb6 7), fliers 2 (helicopters 5, transports 4, object 0x294 8), the rest 100.
    #[test]
    fn sub_group_types_follow_the_class_flags() {
        let class = |unit_class: i32, unit_kind: i32| crate::classes::Class {
            unit_class,
            unit_kind,
            ..crate::classes::Class::default()
        };
        let type_ = |c: &crate::classes::Class, object: u16| super::sub_group_type(c, object);
        assert_eq!(type_(&class(5, 0), 1), 0, "land");
        assert_eq!(type_(&class(9, 0x1b), 1), 0, "a limited unit");
        assert_eq!(type_(&class(14, 0), 1), 1, "a ship");
        assert_eq!(type_(&class(10, 0), 1), 6, "a submarine");
        assert_eq!(type_(&class(18, 0), 1), 3, "a sea transport");
        assert_eq!(type_(&class(14, 0), 0xb6), 7, "object 0xb6");
        assert_eq!(type_(&class(3, 0), 1), 2, "an airplane");
        assert_eq!(type_(&class(7, 0), 1), 5, "a helicopter");
        assert_eq!(type_(&class(17, 0), 1), 4, "an air transport");
        assert_eq!(type_(&class(3, 0), 0x294), 8, "object 0x294");
        assert_eq!(type_(&class(2, 0), 1), super::NO_TYPE, "a building");
    }
}
