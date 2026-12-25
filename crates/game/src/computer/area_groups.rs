//! The area groups (`notes/computer_players.md` 5.2.27): every fighter the personnel takes in,
//! and every one a loaded game's restart finds pooled (`crate::computer_restart`), guards its
//! area in a group until an attack's rally takes it in.
//!
//! - [`place`] (`FUN_00482425`): the tests, the AI active and the player still in, no transport
//!   kind, a class with the land flag in no area group yet.
//! - [`join`] (`FUN_00450e07`): the groups of the unit's area from the last, else a new one.
//! - [`refresh`] (`UpdateAllGroups` 004514a5) and [`recount_area`] (`CountUnitsByArea`
//!   00456154): at a loaded game's set-up and start, each area group's area becomes the one most
//!   of its units stand in.
//! - [`offer`] (`FUN_00453e10`): a sub-group of the unit's type with fewer than ten units takes it
//!   (`AddUnit` 0045973a); else a hostile player is drawn for the group (`+0x48`, the unit's
//!   owner when nobody is hostile), a new sub-group
//!   takes the unit, its destination is drawn and it takes the task (slot 5's draws). A loaded
//!   game's restart draws it too (NeoEE's draws as it starts two campaign scenarios); neoee-10's
//!   log has no such draw because its computer player had no enemy.
//!
//! A group's vector is its sub-groups in the order they were made (`groups::vector`), as many as
//! its units fill (`groups::places_of`). A storm called up by a computer player's prophet (types 7 and 8: the Hurricane and the Anti Matter Storm) moves and
//! is of a fighting unit class, so `IsMobileMilitaryUnit_004707d8` hands it over like any other
//! unit made, and a group takes it for as long as it lasts (NeoEE, mixed game 1114, tick 30570).
//!
//! The destination ([`destination`]):
//!
//! - A sub-group of a type other than land (0) and the helicopters' (5 and 8) goes to a random
//!   point of the unit's area (the record's slot 8, `EEAIArea::GetRandomPoint` 004115b4).
//! - Otherwise one fraction, compared unrounded: under 0.65 (`DAT_00825500`), the player's towns;
//!   at or over it the choke points of the area (`FUN_00425834`), and the towns when it has none.
//! - **The towns** are sorted by area and then by size (`+0x70`, `+0x78`, `FUN_004590ab`, the
//!   library's sort) and walked from the last: so the largest of the unit's area, a random point
//!   of it (`EETown::GetRandomPoint` 004a6da1).
//! - **The choke points**: one of the four nearest the unit (`guard_lists::near_choke`), a
//!   random tile of it.
//! - With no town of the area, the area's random point as for the other types.
//!
//! The task's location names what its point was drawn from (its kind and `+0xc`,
//! [`super::location_object`]): the town, whose going ends the task at its next re-test. The
//! choke points and the areas stand all game, so the port names neither.

use super::groups::{self, GROUPS_MAX, Group, Head, Mission};
use super::location_object::LocationObject;
use super::towns::{self, POINTS_MAX, TOWNS_MAX, Town};
use super::{claim, guard_lists};
use crate::world::World;

/// The chance of a town (`DAT_00825500`, 0.65f).
const TOWN_CHANCE: f32 = 0.65;

/// Units an existing sub-group holds at most to be offered another (00453f0f: `< 10`).
const FILL_MAX: u32 = 10;

/// Whether unit `id` is of a transport's kind (`FUN_00404b37`), which `FUN_00482a7a` refuses.
pub(super) fn carries(world: &World<'_>, id: u32) -> bool {
    let kind = world.unit(id).map(|u| world.class_of(u).unit_class);
    let carries = kind.is_some_and(|k| super::personnel::TRANSPORT_KINDS.contains(&k));
    assert!(super::personnel::TRANSPORT_KINDS.len() == 4, "the four kinds");
    assert!(!carries || kind.is_some(), "a unit's kind");
    carries
}

/// `FUN_00482425` for `player`'s unit `id` in play: once the computer players have started, as
/// the port's stand-in for the running game's flag (0x918e97). The personnel's busy byte
/// (`+0x34`) guards a re-entry the port's calls never make. Returns whether a group took it. A
/// unit its tests turn away goes into the personnel's set `+0x1c` (`FUN_00505007`,
/// `World::pend`); one handed to `FUN_00450e07` does not, whether a group takes it or not.
pub(crate) fn place(world: &mut World<'_>, player: u8, id: u32) -> bool {
    assert!(player != 0, "the world has no personnel");
    let state = &world.computer_state;
    if state.players[usize::from(player)].is_none() {
        return false;
    }
    if !state.started {
        world.pend(player, id);
        return false;
    }
    let taken = place_pooled(world, player, id);
    assert!(!taken || groups::guards_area(world, player, id), "in a group of its area");
    taken
}

/// The rest of `FUN_00482425`, which the loaded game's restart runs too.
pub(crate) fn place_pooled(world: &mut World<'_>, player: u8, id: u32) -> bool {
    assert!(player != 0, "the world has no personnel");
    if !world.ai_toggle(player, crate::world::AI_ACTIVE) || carries(world, id) {
        world.pend(player, id);
        return false;
    }
    // Only a class with the land flag (`class+0x5d4` bit 1) is asked for in the area groups
    // (`FUN_00470652`, disassembled: `al` is cleared first and left so for any other class). A
    // ship or a flier handed back while it still guards its area joins again: its own sub-group
    // only refreshes (`AddUnit` 0045973a), and another makes it a member of both.
    let land = world
        .unit(id)
        .is_some_and(|u| crate::can_path::on_land(world.class_of(u).unit_class, u.class));
    if land && groups::guards_area(world, player, id) {
        world.pend(player, id);
        return false;
    }
    let taken = join(world, player, id);
    assert!(!taken || groups::guards_area(world, player, id), "in a group of its area");
    taken
}

/// `FUN_00450e07`: unit `id` into a group of the area it stands in, or its holder does: the
/// last group of the area with a sub-group takes it, and with none a new group of the area is made
/// for it. Units past [`groups::GROUPS_MAX`] groups stop the game **[port]**.
pub(super) fn join(world: &mut World<'_>, player: u8, id: u32) -> bool {
    // It asks no more of the unit, so a dead one joins the area where it fell.
    let Some(unit) = world.unit(id).copied().filter(|u| u.owner == player) else {
        return false;
    };
    // Where its holder stands when one holds it (`+0x1d8`, 00450e07): a new airplane is inside its
    // Airport, off the map itself, and joins the Airport's area. One a Time Warp has taken off the
    // map stands in no area, and no group takes it (`GetAIAreaOfUnit_0042c49a`).
    let area = groups::standing_area(world, &unit);
    let type_ = claim::sub_group_type(world.class_of(&unit), unit.class);
    if groups::place_of(type_).is_none() || area == 0 || world.out(player) {
        return false;
    }
    for slot in (0..GROUPS_MAX).rev() {
        let group = world.groups.group(player, slot);
        if group.area == area && world.groups.stands(player, slot) {
            offer(world, (player, slot), &unit, type_);
            return true;
        }
    }
    let slot = groups::free_slot(world, player);
    world.groups.begin(
        player,
        slot,
        Group { mission: Some(Mission::Personnel), area, ..Group::default() },
    );
    offer(world, (player, slot), &unit, type_);
    assert!(world.groups.members(player, slot) == 1, "a new group's first unit");
    true
}

/// `FUN_00453e10`: `unit`, of sub-group type `type_`, into group `slot`: the last sub-group of
/// its type in the group's vector with fewer than ten units takes it (`AddUnit` 0045973a);
/// otherwise the group's enemy is drawn (`PickRandomHostilePlayer` 0047d99a, the world's player
/// with none), a new sub-group pushed to the back of the vector takes the unit, and its
/// destination is drawn and its task taken, kind 1, mode 0, active. Always answers 1. A type past
/// [`groups::TYPE_PLACES`] sub-groups stops the game **[port: the original's vector grows]**.
fn offer(world: &mut World<'_>, (player, slot): (u8, usize), unit: &crate::units::Unit, type_: u8) {
    let now = world.now_milliseconds();
    let mut places = groups::places_of(type_);
    let view = |at: usize| world.groups.view((player, slot, at));
    let (order, count) = world.groups.vector(player, slot);
    let open = order[..count]
        .iter()
        .rev()
        .copied()
        .find(|at| view(*at).count() < FILL_MAX && places.clone().any(|p| p == *at));
    if let Some(at) = open {
        claim::add_unit(world, (player, slot, at), unit, now);
        return;
    }
    let at = places.find(|at| !view(*at).occupied());
    let at = at.expect("a place for every sub-group of a type");
    // At a loaded game's restart too, before the computer players start: the file's stances
    // stand by then. With nobody hostile the pick draws nothing and returns the world's player
    // (`DAT_00918374`), never null, so the original's fallback to the unit's owner (`+0x18`) is
    // never taken.
    let enemy = super::defense::random_hostile(world, player);
    let id = world.personnel[usize::from(player)].next_sub_group();
    world.groups.group_mut(player, slot).enemy = enemy;
    world.groups.push((player, slot, at), Head { id, ..Head::EMPTY }.into());
    claim::add_unit(world, (player, slot, at), unit, now);
    let tile = own_tile(unit);
    let area = world.groups.group(player, slot).area;
    let ((x, y), object) = destination(world, (player, type_), (area, tile));
    let location = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
    let mut sub = world.groups.sub((player, slot, at));
    // The first unit's refresh (slot 96, 0045d7bb) found the point `+0xe8` off the map and took
    // the units' position for it (slot 81, `claim::refresh`): so the position's five seconds
    // started there, and an airplane in its Airport stands at the Airport's tile until they are
    // over.
    (sub.location, sub.object) = (location, object);
    // The player drawn is this task's alone: the area's other sub-groups keep theirs.
    sub.enemy = Some(enemy);
    groups::take_guard(world, &mut sub, groups::type_at(at));
    world.groups.group_mut(player, slot).point = location;
    world.groups.put((player, slot, at), &sub);
    assert!(sub.count() == 1 && sub.active, "one unit and a task");
    assert!(area != 0, "an area's group");
}

/// `UpdateAllGroups` (004514a5, by `FUN_004716bc` from the AI's slot 55 at the set-up and the
/// start of a loaded game): each of `player`'s groups from the last runs its slot 2
/// ([`recount_area`]).
pub(crate) fn refresh(world: &mut World<'_>, player: u8) {
    assert!(player != 0, "the world has no groups");
    for slot in (0..GROUPS_MAX).rev() {
        if world.groups.group(player, slot).mission.is_some() {
            recount_area(world, (player, slot));
        }
    }
    let groups = world.groups.of(player);
    assert!(groups.iter().all(|g| g.mission.is_some() || g.area == 0), "free slots have none");
}

/// Every sub-group whose location names a forest or a choke point takes it again from its
/// tile, as slot 65 does for a loaded game (`location_object::reread`): a load floods both
/// afresh, so the numbers they had in the saved game no longer name them.
pub(crate) fn take_forests_again(world: &mut World<'_>) {
    use super::location_object::{LocationObject, reread};
    let players = u8::try_from(crate::world::PLAYER_COUNT_MAX).expect("a few players");
    for player in 1..players {
        for slot in 0..GROUPS_MAX {
            for at in world.groups.group(player, slot).places.iter() {
                let sub = world.groups.view((player, slot, at));
                let (object, location) = (sub.object, sub.location);
                use LocationObject::{Choke, Forest};
                if !matches!(object, Forest { .. } | Choke { .. }) {
                    continue;
                }
                let again = reread(world, object, location);
                if let Some(head) = world.groups.head_mut((player, slot, at)) {
                    head.object = again;
                }
                assert!(!matches!(again, LocationObject::Town { .. }), "its kind or nothing");
            }
        }
    }
    assert!(world.graph.built, "the forests stand flooded");
}

/// `EECPAttackGroup` slot 2 (`CountUnitsByArea` 00456154): each sub-group from the back runs its
/// slot 65 (`ApplyObjectLocation` 0045d624: a location naming an object takes it again from its
/// tile, `location_object::reread`), in every group; then an area group's area becomes
/// the one where most of its units stand, by its sub-groups: each sub-group's units counted in
/// its most common area (slot 46, `groups::most_common_area`; none for a sub-group whose units
/// stand in no area), the first area of the most units in id order, or 0 when no sub-group
/// stands in one. No draws.
fn recount_area(world: &mut World<'_>, (player, slot): (u8, usize)) {
    let (order, count) = world.groups.vector(player, slot);
    for at in order[..count].iter().rev() {
        let sub = world.groups.view((player, slot, *at));
        let object = super::location_object::reread(world, sub.object, sub.location);
        // The point's was taken from its tile as the file was read (0045db69), when the areas
        // stood as they do now; the port knows which only here (`groups::load`). A point named by
        // nothing stays so: only a load names one.
        let of_point = super::location_object::reread(world, sub.point_object, sub.point);
        // A free place of a group walked by place has no location to take again.
        if let Some(head) = world.groups.head_mut((player, slot, *at)) {
            (head.object, head.point_object) = (object, of_point);
        }
    }
    let group = world.groups.group(player, slot);
    if group.area == 0 {
        return;
    }
    let mut counts = [(0u16, 0u32); groups::store::KEPT_MAX];
    let mut listed = 0usize;
    for at in order[..count].iter().rev() {
        let sub = world.groups.view((player, slot, *at));
        let area = groups::most_common_area(world, sub.members);
        if area == 0 {
            continue;
        }
        let units = sub.count();
        match counts[..listed].iter_mut().find(|(a, _)| *a == area) {
            Some(entry) => entry.1 += units,
            None => {
                counts[listed] = (area, units);
                listed += 1;
            }
        }
    }
    counts[..listed].sort_unstable_by_key(|(a, _)| *a);
    let mut best = (0u16, 0u32);
    for (area, units) in &counts[..listed] {
        if best.0 == 0 || *units > best.1 {
            best = (*area, *units);
        }
    }
    world.groups.group_mut(player, slot).area = best.0;
    assert!(listed <= counts.len(), "an area a sub-group at most");
    assert!(best.0 != 0 || listed == 0, "an area when a sub-group stands in one");
}

/// The tile of `unit`'s own that the choke points are measured from (`+0x1c`, `+0x20`, read at
/// 00453e10's start, where the area is its holder's, `+0x1d8`): off the map while something holds
/// it, as a new one still inside the building that trained it, so those nearest the map's corner
/// come first (deathmatch 174, tick 8,341).
fn own_tile(unit: &crate::units::Unit) -> (i32, i32) {
    let off = crate::unit_list::OFF_MAP;
    let (x, y) = unit.tile();
    let on = (i32::try_from(x).unwrap_or(0), i32::try_from(y).unwrap_or(0));
    let tile = if unit.held { (off, off) } else { on };
    assert!(on.0 >= 0 && on.1 >= 0, "a tile of the grid");
    assert!(unit.held == (tile.0 == off), "off the map exactly when held");
    tile
}

/// The point a new area sub-group of `type_` is sent to for a unit of `player`'s on `tile` in
/// area `area`, and the object its location names (00453e10): the town (kind 5, its
/// `+0x60`, 004541ba), the choke point (kind 2, 004542e0) or the area itself (kind 1).
fn destination(
    world: &mut World<'_>,
    (player, type_): (u8, u8),
    (area, tile): (u16, (i32, i32)),
) -> ((i32, i32), LocationObject) {
    assert!(type_ <= 8, "a sub-group's type");
    assert!(area != 0, "an area record's id");
    let roams = matches!(type_, claim::LAND_TYPE | claim::HELICOPTER_TYPE | claim::STORM_TYPE);
    if roams {
        let towns = world.random_quotient() < TOWN_CHANCE;
        let choke = if towns { None } else { guard_lists::near_choke(world, area, tile) };
        let point = match choke {
            Some(choke) => guard_lists::choke_random_point(world, choke)
                .map(|p| (p, LocationObject::Choke { id: choke })),
            None => town_point(world, player, area),
        };
        if let Some(point) = point {
            return point;
        }
    }
    (towns::area_random_point(world, area), LocationObject::Area { id: area })
}

/// A random point of `player`'s largest town on `area`, and the town; `None`, and no draw, with
/// none there.
#[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
fn town_point(
    world: &mut World<'_>,
    player: u8,
    area: u16,
) -> Option<((i32, i32), LocationObject)> {
    let mut listed = [Town::default(); TOWNS_MAX];
    let mut points = [(0i32, 0i32); POINTS_MAX];
    let count = towns::towns_with_points(world, player, &mut listed, &mut points);
    let sorted = &mut listed[..count];
    crate::stl_sort::sort(sorted, &|a, b| (a.area, a.size) < (b.area, b.size));
    let town = *sorted.iter().rev().find(|t| t.area == area)?;
    let point = towns::random_point(world, &town, &points);
    assert!(town.area == area, "a town of the area");
    assert!(count <= TOWNS_MAX, "a bounded list");
    Some((point, LocationObject::town(player, town.id)))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::claim::LAND_TYPE;
    use super::super::intelligence::LAND;
    use super::groups;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Thirty-one fighters of one area: ten to a sub-group, all in one group, each sub-group
    /// guarding at mode 0 as it was made. They are still at hand; one that leaves comes back to
    /// the last sub-group with room, and one not the player's makes no group.
    #[test]
    fn fighters_guard_their_area_ten_to_a_sub_group() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids: [u32; 31] = core::array::from_fn(|at| {
            let (column, row) = (u8::try_from(at % 16).unwrap(), u8::try_from(at / 16).unwrap());
            world.spawn(1, 1, 22.5 + f32::from(column), 30.5 + f32::from(row), None).unwrap()
        });
        assert!(!super::place(&mut world, 1, ids[0]), "before the players start");
        for id in ids {
            assert!(super::place_pooled(&mut world, 1, id), "taken");
            assert!(!super::place_pooled(&mut world, 1, id), "once");
            assert!(groups::guards_area(&world, 1, id) && !groups::grouped(&world, 1, id));
        }
        let places = [LAND, groups::SPLIT, groups::SPLIT + 1, groups::SPLIT + 2];
        let counts = |world: &World<'_>, slot: usize| {
            places.map(|place| world.groups.view((1, slot, place)).count())
        };
        assert_eq!(counts(&world, 0), [10, 10, 10, 1], "ten to a sub-group");
        assert_eq!(counts(&world, 1), [0; 4], "in one group");
        let first = world.groups.group(1, 0);
        assert_eq!(world.groups.vector(1, 0).0[..4], places, "in the order they were made");
        for place in places {
            let sub = world.groups.sub((1, 0, place));
            assert_eq!((sub.kind, sub.mode, sub.active), (1, 0, true), "its task");
        }
        assert_eq!(first.area, world.area_at((22, 30)), "of the area");
        assert!(groups::leave_area(&mut world, 1, ids[0]), "let go");
        assert!(!groups::leave_area(&mut world, 1, ids[0]), "once");
        assert!(super::place_pooled(&mut world, 1, ids[0]), "taken again");
        assert_eq!(counts(&world, 0), [9, 10, 10, 2], "the last sub-group with room takes it");
        groups::leave_area(&mut world, 1, ids[0]);
        assert!(!groups::guards_area(&world, 1, ids[0]), "let go again");
        let index = world.index_of(ids[0]).unwrap();
        world.unit_mut(index).held = true;
        let drawn = world.random_state();
        assert!(!super::place_pooled(&mut world, 1, ids[0]), "in no area while a warp has it");
        assert_eq!(world.random_state(), drawn, "and nothing is drawn for it");
        assert_eq!(counts(&world, 0), [9, 10, 10, 1], "no group takes it");
        assert!(!super::place_pooled(&mut world, 2, ids[0]), "another's unit");
    }

    /// The first unit of a new sub-group is ordered twice, as it joins (00459880) and by slot 81,
    /// which finds the sub-group's point off the map (0045af65); the next, once. Each order counts
    /// with the think's (oracle seed 40004, tick 8,071). Both stand where the first did.
    #[test]
    fn a_new_sub_groups_first_unit_is_ordered_twice() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids = [24.5, 28.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
        assert_eq!(world.groups.ordered(1), 0, "nobody ordered");
        for (id, ordered) in ids.into_iter().zip([2, 3]) {
            assert!(super::place_pooled(&mut world, 1, id), "taken");
            assert_eq!(world.groups.ordered(1), ordered, "the think's count");
            let order = world.unit(id).unwrap().order;
            assert_eq!(order, crate::units::Order::Move { goal: (24, 30) }, "to the first");
        }
        assert_eq!(world.groups.view((1, 0, LAND)).point, (24, 30), "slot 81's point");
    }

    /// Two gaps between forests: one by the unit, one nearer the map's corner. A unit on the map
    /// has the first gap nearest; one still held inside the building that trained it measures
    /// from (-10,000, -10,000), so the other comes first and the same shuffle gives the other
    /// (00453e10, NeoEE's own distances in deathmatch 174 at tick 8,341).
    #[test]
    #[allow(clippy::cast_precision_loss, reason = "small test tiles")]
    fn a_unit_still_inside_measures_the_choke_points_from_off_the_map() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 3;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        let mut world = fixture.world(1);
        for (left, low) in [(20, 24), (36, 38)] {
            for x in (left..left + 3).chain(left + 6..left + 9) {
                for y in low..low + 5 {
                    world.spawn(0, 3, x as f32 + 0.5, y as f32 + 0.5, None).unwrap();
                }
            }
        }
        let id = world.spawn(1, 1, 39.5, 46.5, None).unwrap();
        world.analyze_map();
        world.build_sub_sectors();
        let gaps = [(23, 26), (39, 40)].map(|at| world.choke_point_at(at));
        assert!(gaps[0] != 0 && gaps[1] != 0 && gaps[0] != gaps[1], "two choke points");
        let area = world.area_at((39, 46));
        let mut unit = *world.unit(id).unwrap();
        assert_eq!(super::own_tile(&unit), (39, 46), "where it stands");
        unit.held = true;
        assert_eq!(super::own_tile(&unit), (-10_000, -10_000), "inside");
        let near = |world: &World<'_>, from: (i32, i32)| {
            gaps.map(|gap| {
                let tile = super::guard_lists::closest_tile(world, gap, from);
                rts_engine::points::squared(tile, from)
            })
        };
        let (on, off) = (near(&world, (39, 46)), near(&world, (-10_000, -10_000)));
        assert!(on[1] < on[0] && off[0] < off[1], "the nearest from each");
        // The shuffle's draws are the same from the same state, so the picks tell the orders.
        let mut listed = [0u16; 2];
        for (from, pick) in [(39, 46), super::own_tile(&unit)].into_iter().zip(&mut listed) {
            let kept = world.random;
            *pick = super::guard_lists::near_choke(&mut world, area, from).expect("one of them");
            world.random = kept;
        }
        assert_ne!(listed[0], listed[1], "the same draw, the other gap");
    }

    /// While a file loads, slot 81 doesn't run (0045d7d4): each unit has its join's order alone
    /// and the sub-group's point stays off the map. In play, the first unit to leave it has slot
    /// 81 find the point and order those left, once (Warriors from the Sea, tick 31).
    #[test]
    fn a_loaded_sub_group_is_called_together_as_a_unit_leaves() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids = [24.5, 26.5, 28.5].map(|x| world.spawn(1, 1, x, 30.5, None).unwrap());
        world.set_loading(true);
        for (id, ordered) in ids.into_iter().zip(1..) {
            assert!(super::place_pooled(&mut world, 1, id), "taken");
            assert_eq!(world.groups.ordered(1), ordered, "its join's order alone");
        }
        assert_eq!(world.groups.view((1, 0, LAND)).point, (0, 0), "no point yet");
        world.set_loading(false);
        assert!(groups::leave_area(&mut world, 1, ids[0]), "let go");
        assert_eq!(world.groups.ordered(1), 5, "the two left are called");
        let point = world.groups.view((1, 0, LAND)).point;
        assert_ne!(point, (0, 0), "slot 81's point");
        for id in &ids[1..] {
            let order = world.unit(*id).unwrap().order;
            assert_eq!(order, crate::units::Order::Move { goal: point }, "to it");
        }
        assert!(groups::leave_area(&mut world, 1, ids[1]), "let go");
        assert_eq!(world.groups.ordered(1), 5, "a point on the map stands");
    }

    /// A Hurricane (object 0xb6) called up beside a ship is a fighter that moves, so it is pooled
    /// and guards the area in a sub-group of its own type (7), which the ship's (1) is not; a
    /// second ship joins the first. An Anti Matter Storm (0x294) flies in one of type 8. Both
    /// set out at once, as NeoEE's did (mixed game 1114, tick 30570).
    #[test]
    fn a_storm_guards_its_area_in_a_sub_group_of_its_own() {
        use super::super::intelligence::SEA;
        let mut fixture = Fixture::sized(32);
        fixture.classes.resize(0x295, crate::classes::Class::default());
        let ship = crate::classes::Class { unit_class: 14, ..fixture.classes[1] };
        (fixture.classes[2], fixture.classes[0xb6]) = (ship, ship);
        fixture.classes[0x294] = crate::classes::Class { unit_class: 7, ..ship };
        let mut world = fixture.world(5);
        world.analyze_map();
        crate::crowding::tests::played_by_computer(&mut world, 1);
        world.computer_state.started = true;
        let made = [(2, SEA, 1), (0xb6, groups::HURRICANE, 1), (2, SEA, 2)];
        for (at, (class, place, count)) in (0u8..).zip(made.into_iter().chain([
            (0x294, groups::STORM, 1), // The storms' own places, one after the other.
        ])) {
            let id = world.spawn(1, class, 24.5 + f32::from(at), 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            if !groups::guards_area(&world, 1, id) {
                assert!(world.personnel_gained(index), "handed on: {class}");
            }
            assert!(groups::guards_area(&world, 1, id), "in a group: {class}");
            let sub = world.groups.view((1, 0, place));
            assert_eq!(sub.count(), count, "class {class}");
            assert!(sub.has_member(id) && sub.active, "guards: {class}");
        }
    }

    /// An airplane its Airport finishes stands off the map inside it, and its owner's slot 48
    /// (0043f702, from `AddUnit` 005549d1) has it all the same: at the tick's end, not before, a
    /// computer player's personnel pools it, and an air sub-group of the Airport's area (`+0x1d8`,
    /// 00450e07) takes it.
    #[test]
    fn a_new_airplane_joins_the_air_of_its_airport_s_area() {
        use super::super::intelligence::AIR;
        let mut fixture = Fixture::sized(32);
        let hall = fixture.classes[4];
        fixture.classes.resize(67, crate::classes::Class::default());
        fixture.classes[66] = crate::classes::Class {
            unit_class: 2,
            airport: true,
            air_traffic_kind: 1,
            transport_capacity: 4,
            ..hall
        };
        fixture.classes[2] = crate::classes::Class {
            unit_class: 3,
            air_traffic_kind: 1,
            population: 1,
            ..fixture.classes[1]
        };
        let mut world = fixture.world(5);
        world.analyze_map();
        let airport = world.spawn(1, 66, 26.5, 32.5, None).unwrap();
        crate::crowding::tests::played_by_computer(&mut world, 1);
        world.computer_state.started = true;
        let index = world.index_of(airport).unwrap();
        world.queue_insert(index, 0, crate::units::Item::Unit(2));
        world.unit_mut(index).production_milliseconds = 1;
        world.added.ticking = true;
        world.count_down_production(index, crate::units::Item::Unit(2));
        let made = *world.units().iter().find(|u| u.class == 2).expect("made");
        let ferry = crate::transport::Ferry::Carried { transport: airport };
        assert!(made.held && made.ferry == ferry, "inside the Airport");
        let pooled =
            |world: &World<'_>| world.personnel[1].entries().iter().any(|(_, id)| *id == made.id);
        assert!(!pooled(&world) && !groups::guards_area(&world, 1, made.id), "waits");
        world.add_pending_units();
        assert!(pooled(&world), "at hand");
        assert!(groups::guards_area(&world, 1, made.id), "in a group of its area");
        assert_eq!(world.groups.view((1, 0, AIR)).count(), 1, "the air's");
        // Its position is asked as it joins: the Airport's tile, kept for five seconds.
        let sub = world.groups.sub((1, 0, AIR));
        let (x, y) = world.anchor(world.unit(airport).unwrap());
        let tile = (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
        assert_eq!((sub.point, sub.cached, sub.low, sub.high), (tile, tile, tile, tile));
        let expiry = world.now_milliseconds() + groups::POSITION_MS;
        assert_eq!(sub.cache_ms, expiry, "five seconds");
        let area = world.area_at((26, 32));
        assert!(area != 0 && world.groups.group(1, 0).area == area, "the Airport's area");
        assert_eq!(world.unit(made.id).unwrap().activation, 0, "not active inside");
    }

    /// A flier handed back while it guards its area joins again (`FUN_00470652` asks the land's
    /// classes alone): with room in its own sub-group that only refreshes, drawing slot 102's
    /// draws; that one full, it is made a member of another too. Let go (`FUN_004570e5`), it
    /// leaves the last of them, and the first as well unless the last is emptied, which ends the
    /// walk. A land unit in its place is refused and draws nothing.
    #[test]
    fn a_flier_handed_back_joins_its_area_again() {
        for (flier, others) in [(true, 1u8), (true, 10), (true, 11), (false, 10)] {
            let mut fixture = Fixture::sized(32);
            if flier {
                fixture.classes[1].unit_class = 3;
            }
            let mut world = fixture.world(7);
            world.analyze_map();
            let ids: [u32; 11] = core::array::from_fn(|at| {
                let x = 26.5 + f32::from(u8::try_from(at).unwrap());
                world.spawn(1, 1, x, 32.5, None).unwrap()
            });
            for id in &ids[..usize::from(others)] {
                assert!(super::place_pooled(&mut world, 1, *id), "taken");
            }
            let held = |world: &World<'_>| {
                world.groups.views(1).filter(|(_, sub)| sub.has_member(ids[0])).count()
            };
            let before = world.random_state();
            assert_eq!(super::place_pooled(&mut world, 1, ids[0]), flier, "only a flier");
            assert_eq!(world.random_state() != before, flier, "drawn for");
            let full = flier && others >= 10;
            assert_eq!(held(&world), if full { 2 } else { 1 }, "{flier} {others}");
            assert!(groups::leave_area(&mut world, 1, ids[0]), "let go");
            // Alone in the last, its leaving empties it and the walk ends there.
            assert_eq!(held(&world), usize::from(flier && others == 10), "{flier} {others}");
        }
    }

    /// A loaded game's restart offers a flier only when no group has it, an area's counting too
    /// (`FUN_00482520` asks `FUN_0045125d`), so one restored in its area group stays in one.
    #[test]
    fn the_restart_leaves_a_grouped_flier_alone() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[1].unit_class = 3;
        let mut world = fixture.world(7);
        world.analyze_map();
        let id = world.spawn(1, 1, 26.5, 32.5, None).unwrap();
        assert!(!groups::in_a_group(&world, 1, id), "in none yet");
        assert!(super::place_pooled(&mut world, 1, id), "taken");
        assert!(groups::in_a_group(&world, 1, id), "an area's counts");
        assert!(!groups::grouped(&world, 1, id), "though it is still at hand");
    }

    /// With nobody hostile the group's enemy is the world's player, not the unit's owner:
    /// `PickRandomHostilePlayer` (0047d99a) returns `DAT_00918374` when its list is empty, so
    /// 00453e10's fallback to the unit's `+0x18` is never taken.
    #[test]
    fn nobody_hostile_makes_the_world_the_enemy() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        for other in 2..world.player_count() {
            world.set_war(1, other, false);
        }
        let id = world.spawn(1, 1, 22.5, 30.5, None).unwrap();
        assert!(super::place_pooled(&mut world, 1, id), "taken");
        assert_eq!(world.groups.group(1, 0).enemy, 0, "the world's player");
    }

    /// Each sub-group of an area's group keeps the hostile player drawn as it was made
    /// (00453e10 builds its task from the draw), though the next one's draw changes the group's:
    /// seed 50004 of the emulator, where a tank whose sub-group came first scored the enemies
    /// about it by the player of the one that came last.
    #[test]
    fn an_areas_sub_groups_keep_their_own_enemies() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[2] = fixture.classes[1];
        fixture.classes[2].unit_class = 3;
        let mut world = fixture.world(7);
        world.analyze_map();
        let mut own = [None; 2];
        for (class, own) in [1, 2].into_iter().zip(&mut own) {
            let id = world.spawn(1, class, 22.5, 30.5, None).unwrap();
            assert!(super::place_pooled(&mut world, 1, id), "taken");
            let (order, count) = world.groups.vector(1, 0);
            *own = world.groups.view((1, 0, order[count - 1])).enemy;
            assert_eq!(*own, Some(world.groups.group(1, 0).enemy), "as drawn");
        }
        let (order, count) = world.groups.vector(1, 0);
        assert_eq!(count, 2, "a sub-group each");
        world.groups.group_mut(1, 0).enemy = 0;
        let kept = [0, 1].map(|at| world.groups.view((1, 0, order[at])).enemy);
        assert_eq!(kept, own, "its own, whatever the group's");
        let head = *world.groups.view((1, 0, order[0])).head;
        assert_eq!(groups::split_off(&mut world, &mut head.into(), &[]).enemy, own[0], "a split's");
    }

    /// A sub-group emptied leaves the vector; the next one made for the type takes the free
    /// place and goes to the back, so the walk from the last finds it first.
    #[test]
    fn a_new_sub_group_goes_to_the_back_of_the_vector() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids: [u32; 12] = core::array::from_fn(|at| {
            let x = 26.5 + f32::from(u8::try_from(at).unwrap());
            world.spawn(1, 1, x, 32.5, None).unwrap()
        });
        for id in &ids[..11] {
            assert!(super::place_pooled(&mut world, 1, *id), "taken");
        }
        for id in &ids[..10] {
            assert!(groups::leave_area(&mut world, 1, *id), "the first sub-group let go");
        }
        // Emptied, it stands at its place until the group's update removes it (004570e5).
        let emptied = world.groups.view((1, 0, LAND));
        assert!(emptied.occupied() && emptied.count() == 0, "its removal waits");
        world.groups.put((1, 0, LAND), &groups::SubGroup::default());
        let (order, count) = world.groups.vector(1, 0);
        assert_eq!(order[..count], [groups::SPLIT]);
        for id in &ids[..9] {
            assert!(super::place_pooled(&mut world, 1, *id), "taken again");
        }
        assert_eq!(world.groups.view((1, 0, groups::SPLIT)).count(), 10, "the last one filled");
        assert!(super::place_pooled(&mut world, 1, ids[11]), "a new sub-group");
        assert_eq!(world.groups.vector(1, 0), {
            let mut order = [0usize; groups::store::KEPT_MAX];
            order[..2].copy_from_slice(&[groups::SPLIT, LAND]);
            (order, 2)
        });
        assert_eq!(world.groups.sub((1, 0, LAND)).members[0].id, ids[11], "at the free place");
        assert!(super::place_pooled(&mut world, 1, ids[9]), "taken");
        assert_eq!(world.groups.view((1, 0, LAND)).count(), 2, "by the back");
    }

    /// An area group holds as many sub-groups of a type as its units fill (00453e10 pushes one to
    /// its vector however long that is): with forty full of land units the next unit starts the
    /// forty-first in the same group, at the back. The port once had places for 25, and the unit
    /// went to another group of the area.
    #[test]
    fn an_area_group_keeps_every_sub_group_its_units_fill() {
        const FULL: usize = 40;
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids: [u32; 11] = core::array::from_fn(|at| {
            let x = 26.5 + f32::from(u8::try_from(at).unwrap());
            world.spawn(1, 1, x, 30.5, None).unwrap()
        });
        assert!(super::place_pooled(&mut world, 1, ids[0]), "the area's group");
        // The full ones are of the same ten units, which nothing here counts.
        for (id, place) in (100u32..).zip(groups::places_of(0).take(FULL)) {
            let full =
                groups::SubGroup::manned(groups::Head { id, ..groups::Head::EMPTY }, &ids[..10]);
            world.groups.remove((1, 0, place));
            world.groups.push((1, 0, place), full);
        }
        assert!(super::place_pooled(&mut world, 1, ids[10]), "taken");
        let (order, count) = world.groups.vector(1, 0);
        assert_eq!(count, FULL + 1, "one more in the group");
        let last = world.groups.view((1, 0, order[FULL]));
        assert!(last.has_member(ids[10]) && last.count() == 1, "at the back");
        assert!(order[FULL] > groups::FERRIES, "past the places of a byte");
        assert!(world.groups.group(1, 1).mission.is_none(), "no other group");
        assert_eq!(world.groups_refused(1), Default::default(), "nothing left out");
    }

    /// The restart's recount: an area group's area becomes the one its units stand in, whatever
    /// it held, with no draw; a group with no area keeps none.
    #[test]
    fn the_restart_recounts_an_area_groups_area() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids: [u32; 3] = core::array::from_fn(|at| {
            let x = 26.5 + f32::from(u8::try_from(at).unwrap());
            world.spawn(1, 1, x, 32.5, None).unwrap()
        });
        for id in ids {
            assert!(super::place_pooled(&mut world, 1, id), "taken");
        }
        let area = world.area_at((26, 32));
        let copy = groups::Group {
            area: 0,
            places: groups::store::Places::EMPTY,
            ..*world.groups.group(1, 0)
        };
        let subs = world.groups.subs(1, 0);
        let subs: std::vec::Vec<_> = subs.iter().cloned().enumerate().collect();
        world.groups.make((1, 1), copy, &subs);
        world.groups.group_mut(1, 0).area = area + 1;
        let state = world.random_state();
        super::refresh(&mut world, 1);
        assert_eq!(world.groups.group(1, 0).area, area, "where its units stand");
        assert_eq!(world.groups.group(1, 1).area, 0, "none for a group without");
        assert_eq!(world.random_state(), state, "no draws");
    }

    /// A new sub-group sent to its player's town names it (00453e10 at 004541ba: kind 5, the
    /// town's `+0x60`), and an airplane's, sent anywhere in the area, does not. Once the town is
    /// gone the land's task ends at its next re-test, with no draw (0045f4f5; NeoEE's party game
    /// 7013, tick 7974, where two towns became one).
    #[test]
    fn a_sub_group_sent_to_a_town_leaves_with_the_town() {
        use super::super::location_object;
        for (type_, seed) in [(LAND_TYPE, 7), (2, 7)] {
            let mut fixture = Fixture::sized(64);
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(seed);
            world.analyze_map();
            world.start_towns();
            let hall = world.spawn(1, 4, 44.5, 64.5, None).unwrap();
            let index = world.index_of(hall).unwrap();
            world.town_gained(index);
            let tile = world.unit(hall).unwrap().tile();
            let town = super::towns::unit_town_id(&world, 1, tile);
            let area = world.area_at(tile);
            assert!(town != 0 && area != 0, "a town of an area");
            let at = (i32::try_from(tile.0).unwrap(), i32::try_from(tile.1).unwrap());
            let (_, object) = super::destination(&mut world, (1, type_), (area, at));
            if type_ != LAND_TYPE {
                assert_eq!(object, super::LocationObject::Area { id: area }, "the area itself");
                continue;
            }
            assert_eq!(object, super::LocationObject::Town { owner: 1, id: town });
            let id = world.spawn(1, 1, 48.5, 60.5, None).unwrap();
            assert!(super::place_pooled(&mut world, 1, id), "taken");
            assert_eq!(world.groups.view((1, 0, LAND)).object, object, "the task's");
            assert!(location_object::stands(&world, object));
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert!(!location_object::stands(&world, object), "gone with its last building");
        }
    }

    /// With no town and no choke point, a land sub-group draws its fraction and then the area's
    /// point; another type (air, 2) goes straight to the area's point, drawing no fraction.
    /// Both are tiles of the unit's area.
    #[test]
    fn a_destination_is_a_tile_of_the_units_area() {
        for seed in 1..17 {
            let drawn = |type_: Option<u8>| {
                let mut fixture = Fixture::sized(32);
                let mut world = fixture.world(seed);
                world.analyze_map();
                let area = world.area_at((20, 20));
                assert_ne!(area, 0, "land");
                let (x, y) = match type_ {
                    Some(type_) => {
                        let sent = super::destination(&mut world, (1, type_), (area, (20, 20)));
                        assert_eq!(sent.1, super::LocationObject::Area { id: area }, "the area");
                        sent.0
                    }
                    None => super::towns::area_random_point(&mut world, area),
                };
                let tile = (u32::try_from(x).unwrap(), u32::try_from(y).unwrap());
                assert_eq!(world.area_at(tile), area, "inside the area");
                ((x, y), world.random_state())
            };
            assert_eq!(drawn(Some(2)), drawn(None), "the area's point alone");
            assert_ne!(drawn(Some(LAND_TYPE)).1, drawn(None).1, "a fraction more");
        }
    }
}
