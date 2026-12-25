//! The parting of a computer player's sea sub-group (`EECPASGSea`, and the submarines', which
//! keep its methods): the ships that stand on another water body leave at the rally (slot 85,
//! 0044e878), and the submarines leave the other ships at the dispatch (condition 1020,
//! slot 91 0044f0c2 over slot 119 0044e836). Both post the group's order of kind 2
//! (`SplitSubGroup` 00456e92), whose list is the sea's slot 37 (0045082a).
//!
//! `[port]`: a group keeps a few places for the ships that leave, where the original pushes as
//! many sub-groups as it is asked for; while all are taken, nobody leaves, and that is counted
//! (`groups::store::Refused`). `SplitSubGroup` types the new sub-group by the class of the first
//! unit that leaves, so parted submarines are a submarines' sub-group, in a place of theirs.
//!
//! The sea transports keep slots 85 and 37 as well. Their parted ships are a transport's
//! sub-group again (`GetSubGroupKindForClass` 00455986: type 3) in a free place of the ferries',
//! linked to no land sub-group, so it disbands by its own machine (0 → 8002); the land sub-group
//! keeps the ships that stay.

use super::groups::{self, IDLE, MEMBERS_MAX, SUBS, Step, SubGroup};
use super::intelligence::SEA;
use super::transport_group::BY_SEA;
use crate::world::World;

/// The unit kind of the submarines (`class+0x4cc`, dbobjects 0x224; in the user's data the U
/// Boat, the Nautilus and the Hammerhead).
const SUBMARINE_KIND: i32 = 21;

/// Slot 119 (0044e836): how many members are submarines.
fn submarines(world: &World<'_>, sub: &SubGroup) -> usize {
    let members = sub.members.iter();
    let count = members.filter_map(|m| world.unit(m.id)).filter(|u| dives(world, u)).count();
    assert!(count <= sub.members.len(), "members only");
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    count
}

fn dives(world: &World<'_>, unit: &crate::units::Unit) -> bool {
    world.class_of(unit).unit_kind == SUBMARINE_KIND
}

/// Condition 1020 for the sea (slot 91, 0044f0c2): some of the members are submarines, not
/// all. The submarines' own answers no (00651420).
pub(super) fn mixed(world: &mut World<'_>, step: &Step, sub: &SubGroup) -> bool {
    assert!(step.type_ == SEA, "the sea machine");
    if groups::is_submarine(step.at) || sub.carrier != 0 {
        return false;
    }
    let count = submarines(world, sub);
    let some = count != 0 && count != sub.members.len();
    assert!(!some || sub.count() > 1, "one ship is of one kind");
    some
}

/// The first free place for the ships that leave `sub`, of the type of the first of them
/// (`SplitSubGroup` 00456e92 asks `GetSubGroupKindForClass` 00455986 about it): the
/// submarines' or the ships' (`groups::places_of`). None free stops the game
/// **[port: the original has no bound]**.
fn free_split(world: &World<'_>, step: &Step, sub: &SubGroup) -> usize {
    let (ids, count) = leaving(world, sub);
    let first = ids[..count].first().and_then(|id| world.unit(*id));
    let type_ = first.map(|u| super::claim::sub_group_type(world.class_of(u), u.class));
    let submarines = type_ == Some(super::claim::SUBMARINES_TYPE);
    let type_ = if submarines { super::claim::SUBMARINES_TYPE } else { 1 };
    let free = |at: &usize| !world.groups.view((step.player, step.slot, *at)).occupied();
    let place = groups::places_of(type_).skip(1).find(|at| *at != step.at && free(at));
    let place = place.expect("room for every sub-group of a type");
    assert!(step.at < SUBS, "a place in the group");
    assert!(groups::is_split(place), "a pushed one's");
    place
}

/// The members of one water body: the body and how many stand on it.
type Bucket = (u16, usize);

/// Slot 30 (`BucketUnitsByBody` 0045b9bd) with 1: the members not inside something by their
/// footprint's water body (`GetFootprintAreaBodyId` 005ecb38), each body once, lowest first
/// (a map). With fewer than two members, none.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
fn bodies(world: &World<'_>, sub: &SubGroup) -> ([Bucket; MEMBERS_MAX], usize) {
    let mut buckets = [(0u16, 0usize); MEMBERS_MAX];
    let mut count = 0usize;
    if sub.count() < 2 {
        return (buckets, 0);
    }
    for member in &sub.members {
        let Some(body) = body_of(world, member.id) else { continue };
        if let Some(bucket) = buckets[..count].iter_mut().find(|b| b.0 == body) {
            bucket.1 += 1;
        } else {
            buckets[count] = (body, 1);
            count += 1;
        }
    }
    buckets[..count].sort_unstable();
    assert!(count <= sub.members.len(), "a body a member at most");
    assert!(buckets[..count].iter().all(|b| b.1 > 0), "somebody on each");
    (buckets, count)
}

/// The water body a member outside every container stands on: none, 0, for one a Time Warp has
/// taken off the map (`GetFootprintAreaBodyId_005ecb38`, whose tiles are then none of the map's).
fn body_of(world: &World<'_>, id: u32) -> Option<u16> {
    let unit = world.unit(id).filter(|u| !super::landing::contained(u))?;
    let body = if unit.held { 0 } else { world.unit_water_group(unit) };
    assert!(body == 0 || !unit.held, "no water off the map");
    assert!(!super::landing::contained(unit), "outside");
    Some(body)
}

/// Whether the rally posts the order of kind 2 (0044e878): members on more than one body.
pub(super) fn apart(world: &World<'_>, sub: &SubGroup) -> bool {
    let (_, count) = bodies(world, sub);
    assert!(count <= sub.members.len(), "a body a member at most");
    assert!(sub.count() > 1 || count == 0, "one ship stands together");
    count > 1
}

/// The place for the ships that leave the sub-group at place `at`: the split's, or for a
/// transport's the first free one of the ferries' **[port]**; none while they are taken.
fn place_for(world: &World<'_>, step: &Step, sub: &SubGroup) -> usize {
    let taken = |at: usize| world.groups.view((step.player, step.slot, at)).occupied();
    let place = if sub.carrier == BY_SEA {
        let free = groups::places_of(3).find(|p| *p != step.at && !taken(*p));
        free.expect("a place for every transport of a group")
    } else {
        free_split(world, step, sub)
    };
    assert!(place != step.at, "another's place");
    assert!(groups::is_ferry(place) == (sub.carrier != 0), "of its type");
    place
}

/// The order of kind 2 for the sea or sea transport sub-group at place `at` (`SplitSubGroup`
/// 00456e92): alone, its task turns inactive; else whoever slot 37 lists ([`leaving`]) becomes a
/// sub-group of the same type at the back of the group, a transport's with nobody to carry and
/// its task's activity copied (slot 23 is the base's, 0045b231, not land's). After it, asked for
/// by condition 1020 (state 1006), comes the order of kind 7: state 0 again.
pub(super) fn part(world: &mut World<'_>, step: &mut Step, at: usize) {
    let player = step.player;
    let mut sub = world.groups.sub((player, step.slot, at));
    (step.type_, step.at) = (groups::type_of(at, sub.carrier), at);
    assert!(step.type_ == SEA, "ships");
    if sub.count() < 2 {
        sub.active = false;
    } else {
        let place = place_for(world, step, &sub);
        let (ids, count) = leaving(world, &sub);
        assert!(count < sub.members.len(), "somebody stays");
        if count > 0 {
            let mut made = groups::split_off(world, &mut sub, &ids[..count]);
            (made.carrier, made.active) = (sub.carrier, sub.active);
            made.id = world.personnel[usize::from(player)].next_sub_group();
            world.groups.push((player, step.slot, place), made);
        }
    }
    if sub.state == groups::PARTING {
        groups::enter(world, step, &mut sub, IDLE);
    }
    world.groups.put((player, step.slot, at), &sub);
    assert!(sub.state != groups::PARTING, "parted");
}

/// Slot 37 (0045082a): with members on several bodies, those of the body with the most, the
/// lowest body first of equals, in the members' order; else the submarines, from the last member
/// (all of them but the first when nobody is anything else); with no submarine, the first half of
/// the members, from its last.
fn leaving(world: &World<'_>, sub: &SubGroup) -> ([u32; MEMBERS_MAX], usize) {
    let members = &sub.members[..];
    let mut ids = [0u32; MEMBERS_MAX];
    let mut count = 0usize;
    let mut take = |id: u32| {
        ids[count] = id;
        count += 1;
    };
    let (buckets, body_count) = bodies(world, sub);
    if body_count > 1 {
        let mut best = buckets[0];
        for bucket in &buckets[1..body_count] {
            if bucket.1 > best.1 {
                best = *bucket;
            }
        }
        members.iter().filter(|m| body_of(world, m.id) == Some(best.0)).for_each(|m| take(m.id));
    } else if submarines(world, sub) > 0 {
        let is = |id: u32| world.unit(id).is_some_and(|u| dives(world, u));
        members.iter().rev().filter(|m| is(m.id)).for_each(|m| take(m.id));
    } else {
        members[..members.len() / 2].iter().rev().for_each(|m| take(m.id));
    }
    if count == members.len() && count > 0 {
        // `FUN_00457537`: the list's last stays.
        count -= 1;
        ids[count] = 0;
    }
    assert!(count < members.len().max(1), "somebody stays");
    assert!(members.len() > 1 || count == 0, "nobody leaves one ship");
    (ids, count)
}

#[cfg(test)]
mod tests {
    use super::super::groups::{Member, SubGroup, tests::step};
    use super::{IDLE, apart, leaving, mixed, part};
    use crate::computer::groups::{self, GATHER, Head, PARTING, SUBMARINE};
    use crate::computer::intelligence::SEA;
    use crate::map::TILE_CLASS_DEEP_WATER;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Two lakes, `x` below 28 and from 36 on, and ships: class 5 sails, class 6 dives.
    fn lakes() -> Fixture {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut ship = fixture.classes[1];
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[usize::from(TILE_CLASS_DEEP_WATER)] = true;
        ship.unit_class = 4;
        fixture.classes.push(ship);
        ship.unit_kind = super::SUBMARINE_KIND;
        ship.unit_class = crate::submerged::SUBMARINE;
        fixture.classes.push(ship);
        fixture
    }

    fn fleet(world: &mut World<'_>, ships: &[(u16, f32)]) -> SubGroup {
        for x in (0..28).chain(36..world.map().side()) {
            for y in 0..world.map().side() {
                world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.ensure_sub_sectors();
        let mut sub = SubGroup::default();
        for (class, x) in ships {
            let y = 30.5 + sub.count() as f32;
            let id = world.spawn(1, *class, *x, y, None).unwrap();
            sub.members.push(Member { id, ..Member::default() });
        }
        sub
    }

    /// Ships on two lakes: the order of kind 2 takes those of the fuller lake, in their order,
    /// into a sub-group of their own; ships of one lake are not asked to part.
    #[test]
    fn ships_of_another_water_leave() {
        let mut fixture = lakes();
        let mut world = fixture.world(5);
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
        let sub = fleet(&mut world, &[(5, 20.5), (5, 40.5), (5, 40.5)]);
        let ids = [0, 1, 2].map(|at| sub.members[at].id);
        assert!(apart(&world, &sub), "two lakes");
        let (list, count) = leaving(&world, &sub);
        assert_eq!(&list[..count], &ids[1..], "the fuller lake's");
        let mut step = step(SEA, 1000);
        (step.player, step.slot, step.at) = (1, 0, SEA);
        world.groups.put(
            (1, 0, SEA),
            &SubGroup {
                head: Head { state: GATHER, active: true, kind: 1, ..sub.head },
                ..sub.clone()
            },
        );
        part(&mut world, &mut step, SEA);
        assert_eq!(
            (
                world.groups.sub((1, 0, SEA)).count(),
                world.groups.sub((1, 0, groups::SEA_SPLIT)).count()
            ),
            (1, 2)
        );
        assert_eq!(world.groups.sub((1, 0, SEA)).members[0].id, ids[0], "the lone ship stays");
        assert!(world.groups.sub((1, 0, SEA)).active, "with its task");
        assert!(!apart(&world, &world.groups.sub((1, 0, groups::SEA_SPLIT))), "together now");
    }

    /// A transport's ships on two lakes: the fuller lake's leave for a transport of their own
    /// with nobody to carry, which disbands; the land sub-group keeps the ship that stays.
    #[test]
    fn transports_of_another_water_leave_and_disband() {
        use crate::computer::groups::{DISBAND, FERRIES, Member as Record};
        use crate::computer::intelligence::LAND;
        use crate::computer::transport_group::{BY_SEA, next};
        let mut fixture = lakes();
        let mut world = fixture.world(5);
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
        let fleet = fleet(&mut world, &[(5, 20.5), (5, 40.5), (5, 40.5)]);
        let soldier = world.spawn(1, 1, 32.5, 30.5, None).unwrap();
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        let mut land = SubGroup::crew(Head { partner: named(FERRIES), ..Head::EMPTY }, 1);
        land.members[0] = Record { id: soldier, ..Record::default() };
        world.groups.put((1, 0, LAND), &land);
        world.groups.put(
            (1, 0, FERRIES),
            &SubGroup {
                head: Head { state: GATHER, carrier: BY_SEA, partner: named(LAND), ..fleet.head },
                ..fleet.clone()
            },
        );
        let mut step = step(SEA, 1000);
        (step.player, step.slot) = (1, 0);
        part(&mut world, &mut step, FERRIES);
        let (stays, mut gone) =
            (world.groups.sub((1, 0, FERRIES)), world.groups.sub((1, 0, FERRIES + 1)));
        assert_eq!((stays.count(), stays.partner, gone.count()), (1, named(LAND), 2));
        assert_eq!((gone.carrier, gone.partner, gone.state), (BY_SEA, 0, IDLE), "carries nobody");
        assert_eq!(world.groups.sub((1, 0, LAND)).partner, named(FERRIES), "land keeps the first");
        step.at = FERRIES + 1;
        assert_eq!(next(&mut world, &mut step, &mut gone), DISBAND, "nobody to carry");
    }

    /// A submarine among other ships leaves them (condition 1020), and the sub-group is back in
    /// state 0; submarines alone, ships alone and the submarines' own sub-group ask for nothing.
    #[test]
    fn submarines_leave_the_other_ships() {
        let mut fixture = lakes();
        let mut world = fixture.world(5);
        world.groups.group_mut(1, 0).mission = Some(groups::Mission::Attack);
        let sub = fleet(&mut world, &[(5, 40.5), (6, 40.5), (5, 40.5)]);
        let diver = sub.members[1].id;
        let mut step = step(SEA, 1000);
        (step.player, step.slot, step.at) = (1, 0, SUBMARINE);
        assert!(!mixed(&mut world, &step, &sub), "slot 91 of the submarines");
        step.at = SEA;
        assert!(mixed(&mut world, &step, &sub), "one of three");
        assert!(!apart(&world, &sub), "one lake");
        let away = world.index_of(sub.members[0].id).unwrap();
        world.unit_mut(away).held = true;
        assert!(apart(&world, &sub), "one a Time Warp has taken is on no water");
        world.unit_mut(away).held = false;
        world.groups.put(
            (1, 0, SEA),
            &SubGroup {
                head: Head { state: PARTING, active: true, kind: 1, ..sub.head },
                ..sub.clone()
            },
        );
        part(&mut world, &mut step, SEA);
        let place = groups::places_of(6).nth(1).expect("a place for parted submarines");
        let (stayed, left) = (world.groups.sub((1, 0, SEA)), world.groups.sub((1, 0, place)));
        assert_eq!((stayed.state, stayed.count()), (IDLE, 2), "state 0 again");
        assert_eq!((left.count(), left.members[0].id), (1, diver), "the submarine left");
        assert!(!mixed(&mut world, &step, &stayed) && !mixed(&mut world, &step, &left), "parted");
        // `SplitSubGroup` (00456e92) makes the first leaver's type: 6, the submarines'.
        assert!(groups::is_submarine(place) && groups::own_place(place) == SUBMARINE);
        assert!(!world.groups.view((1, 0, groups::SEA_SPLIT)).occupied(), "not the ships'");
    }
}
