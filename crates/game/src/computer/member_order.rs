//! Slot 83 of the attack sub-groups (`FUN_0045aa2f`, read in the disassembly, and the member
//! record's constructor 00461551; `notes/computer_players.md` 5.2.22), run by `AddUnit`
//! (0045973a), each `EnterState1001` (the rally, 0045bd56), the split's new sub-group
//! (`FUN_00447724`) and slot 96 (`RefreshDerivedState` 0045d7bb), which every member's removal
//! and the request's making run too:
//!
//! - **The order.** The members are sorted (`FUN_0046043c`, MSVC's `std::sort` with a comparator
//!   on the record's `+0x7c`, highest first). Up to 16 members it is the library's insertion
//!   sort (`FUN_00460a7a`), which keeps equals in the order they stood; a longer list is
//!   partitioned first, which moves them (`crate::stl_sort`). The key is the record's priority (`+0x7c`, set as it
//!   is made): the class's AI threat value (`class+0x540`) times a multiplier, 1 (76 for the
//!   limited units, kind `+0x4cc` 0x1b), plus 3 for kind 0x14, 5 for the `+0x61f` trait and 2
//!   for a range (stats `+0x9c`) above 3.0 (`DAT_00825ac4`). So the list is always in priority
//!   order, the later of equals after the earlier: a removal keeps it so.
//! - **How often** **[sure, the emulator's game 50001]**. Slot 96 runs slot 83 whatever changed,
//!   so a list of more than sixteen equals is turned about at every one: a unit added sorts
//!   twice (`AddUnit`'s own and its slot 96) and one asked for again once; a removal twice
//!   (`RemoveUnitById` 0045d814 and `RemoveUnit` 0045ef36); a split twice on each side; a rally
//!   twice (0045bd56), and a third time for land, sea and helicopters (00447b87, 0044e878,
//!   0044658c), the air's request twice (004426cc). The port sorted once at each and only
//!   marked after a removal, so its twenty guns had other members marked and rings.
//! - **The flags.** The first `⌈n · 0.25⌉` members (`DAT_00825450`, the product stored as `f32`
//!   and rounded up through `fistp`), when that is above 0 and below `n`, get `+0x80` set
//!   (0045aaf6..0045ab18, disassembled): nothing clears it, so a member once among the first
//!   quarter keeps it while its record lasts. The formation's unit list (`+0x84`,
//!   `FUN_004504fd`) is refilled too. Their reader is the attack formation
//!   (`EECPAttackFormation::AnalyzeUnits` 00451db0, [`super::formation`]), which rings a marked
//!   member that is hurt with the heroes.
//! - **`+0x1e1`**, the sea's search flag ([`super::enemies_near`]): set with no members; else
//!   whether a member, from the last, whose unit is held, deals damage to family 44 (the family
//!   table as read, `DAT_008d200c`'s row `+0xb0`, at its class's ammunition `+0x4c8`): the walk
//!   stops at the first that does.
//!
//! The key is kept in the member (`Member::priority`), set at its first sort, which is the
//! record's making: `AddUnit` and the split run slot 83 at once. The `+0x61f` trait is a class with
//! powers (`Class::casts_powers`).

use super::groups::{FEW_MEMBERS, MEMBERS_MAX, Member, SubGroup};
use crate::world::World;

/// The limited units' kind (`+0x4cc` 0x1b), whose multiplier starts at 76 (0x4c).
const LIMITED_KIND: i32 = 0x1b;
const LIMITED_MULTIPLIER: u32 = 0x4c;
/// The kind (`+0x4cc` 0x14) whose multiplier gains 3.
const RAISED_KIND: i32 = 0x14;
const RAISED_BY: u32 = 3;
/// A class with powers (`+0x61f`) gains 5.
const CASTER_BY: u32 = 5;
/// A range above this (`DAT_00825ac4`, 3.0) gains 2.
const LONG_RANGE: f32 = 3.0;
const LONG_RANGE_BY: u32 = 2;
/// The family whose damage sets `+0x1e1` (the table's row `+0xb0`).
const WALL_FAMILY: i32 = 0xb0 / 4;
const _: () = assert!(WALL_FAMILY == 44, "row 44");
/// The buildings' (`DAT_008d200c`'s pointer at `+0xc`).
const BUILDING_FAMILY: i32 = 0xc / 4;
const _: () = assert!(LIMITED_MULTIPLIER > RAISED_BY + LONG_RANGE_BY + 5, "heroes lead");
/// Slot 83 marks the first quarter (`DAT_00825450`, 0.25); a product of a count this small is
/// exact, so the `f32` and its rounding up are the integer quotient rounded up.
const QUARTERS: usize = 4;
/// The most runs of slot 83 one event makes: a rally's.
const RUNS_MAX: u32 = 3;
const _: () = assert!(MEMBERS_MAX * QUARTERS < 1 << 24, "the product is exact in an f32");

/// The member record's priority for `id` (`+0x7c`, 00461551); 0 when the unit is gone.
pub(super) fn priority(world: &World<'_>, id: u32) -> u32 {
    let Some(unit) = world.unit(id) else { return 0 };
    let base = &world.rules.classes[usize::from(unit.class)];
    let stats = world.class_of(unit);
    let mut multiplier = if base.unit_kind == LIMITED_KIND { LIMITED_MULTIPLIER } else { 1 };
    if base.unit_kind == RAISED_KIND {
        multiplier += RAISED_BY;
    }
    if base.casts_powers {
        multiplier += CASTER_BY;
    }
    if stats.range > LONG_RANGE {
        multiplier += LONG_RANGE_BY;
    }
    let priority = base.threat_value.wrapping_mul(multiplier);
    assert!(multiplier >= 1, "at least the value itself");
    let most = LIMITED_MULTIPLIER + RAISED_BY + CASTER_BY + LONG_RANGE_BY;
    assert!(multiplier <= most, "a bounded multiplier");
    priority
}

/// Slot 83's order: `sub`'s members by priority, highest first, equals kept in the order they
/// stood in a sub-group of sixteen or fewer and left where the library's sort leaves them in a
/// longer one (`FUN_00460a7a`, `crate::stl_sort`).
///
/// Slot 96 goes on to slot 20, the members' mask ([`super::land_route::keep_mask`]).
pub(super) fn sort(world: &World<'_>, sub: &mut SubGroup) {
    if sub.members.len() <= FEW_MEMBERS {
        sort_within::<FEW_MEMBERS>(world, sub);
    } else {
        sort_within::<MEMBERS_MAX>(world, sub);
    }
    super::land_route::keep_mask(world, sub);
}

/// [`sort`] of a sub-group of at most `ROOM` members: its working room is filled at every call,
/// and a call is made for each unit that joins or leaves.
#[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
#[inline(never)]
fn sort_within<const ROOM: usize>(world: &World<'_>, sub: &mut SubGroup) {
    let count = sub.members.len();
    assert!(count <= ROOM, "room for each member");
    let mut keyed = [(0u32, Member::EMPTY); ROOM];
    for (entry, member) in keyed.iter_mut().zip(sub.members.iter_mut()) {
        if member.priority == Member::UNSET {
            member.priority = priority(world, member.id);
        }
        *entry = (member.priority, *member);
    }
    crate::stl_sort::sort(&mut keyed[..count], &|a, b| a.0 > b.0);
    for (member, entry) in sub.members.iter_mut().zip(&keyed) {
        *member = entry.1;
    }
    assert!(keyed[..count].windows(2).all(|w| w[0].0 >= w[1].0), "highest first");
    assert_eq!(sub.members.len(), count, "each member once");
    mark(sub);
}

/// `times` runs of slot 83 one after another. Each sorts afresh, and the library's sort moves
/// equals about in a list of more than sixteen (twenty alike come out in reverse), so how often
/// the original runs it decides both the order and who is among the first quarter at one time or
/// another, which is what the marks keep. A shorter list is the same after one run as after any.
pub(super) fn sort_again(world: &World<'_>, sub: &mut SubGroup, times: u32) {
    assert!((1..=RUNS_MAX).contains(&times), "a caller's runs");
    let count = sub.members.len();
    let runs = if count > crate::stl_sort::SORT_MAX { times } else { 1 };
    for _ in 0..runs {
        sort(world, sub);
    }
    assert_eq!(sub.members.len(), count, "each member once");
}

/// Slot 83's flags (0045aaab..0045ab18): `k`, `n · 0.25` stored and rounded up, which for the
/// counts a sub-group holds is `⌈n / 4⌉`; when `0 < k < n` the first `k` members are marked
/// (`+0x80`). A mark is never cleared.
fn mark(sub: &mut SubGroup) {
    let count = sub.members.len();
    let first = count.div_ceil(QUARTERS);
    if first > 0 && first < count {
        for member in &mut sub.members[..first] {
            member.marked = true;
        }
    }
    assert!(count <= MEMBERS_MAX, "a bounded sub-group");
    assert!(first == 0 || first >= count || sub.members[0].marked, "the first is marked");
}

/// Slot 83's `+0x1e1`: true with no members; else whether a member, from the last, whose unit is
/// held damages family 44 (`DAT_008d200c` as read at its class's ammunition).
pub(super) fn hits_walls(world: &World<'_>, sub: &SubGroup) -> bool {
    sub.count() == 0 || damages(world, sub, WALL_FAMILY)
}

/// The submarines' slot 121 (0045073e, disassembled; `+0x1e4`, which slot 96 refreshes and
/// slot 12 clears): whether a member, from the last, damages family 3 (the buildings'); false
/// with no members.
pub(super) fn hits_buildings(world: &World<'_>, sub: &SubGroup) -> bool {
    let hits = damages(world, sub, BUILDING_FAMILY);
    assert!(sub.count() > 0 || !hits, "nobody damages nothing");
    hits
}

/// Whether a member, from the last, whose unit is held damages `family` (`DAT_008d200c` as
/// read, at its class's ammunition).
fn damages(world: &World<'_>, sub: &SubGroup, family: i32) -> bool {
    let count = sub.members.len();
    let none = crate::combat::Handicap::None;
    let mut walked = 0usize;
    let mut hits = false;
    for member in sub.members[..count].iter().rev() {
        walked += 1;
        if let Some(unit) = world.unit(member.id) {
            let ammo = world.rules.classes[usize::from(unit.class)].ammo_type;
            hits = world.rules.combat.family_fraction(family, ammo, none) != 0.0;
        }
        if hits {
            break;
        }
    }
    assert!(walked <= count, "members only");
    assert!(hits || walked == count, "every member walked before answering no");
    hits
}

#[cfg(test)]
mod tests {
    use super::{hits_walls, priority, sort};
    use crate::computer::groups::{Member, SubGroup};
    use crate::world::tests::Fixture;

    /// Slot 83's order: class 1 (threat value 2, range 4, so × 3: 6), class 2 (threat value 4,
    /// range 1: 4) and class 3 (threat value 1, the limited kind 0x1b: × 76, 76), joined as
    /// 2, 1, 2, 3, sort as 3, 1, 2, 2, the two of class 2 in the order they joined. With
    /// the even family table every member damages walls, and with no members the flag is set.
    #[test]
    fn members_sort_by_priority_keeping_equals_in_order() {
        let mut fixture = Fixture::new();
        fixture.players = 2;
        (fixture.classes[1].threat_value, fixture.classes[1].range) = (2, 4.0);
        (fixture.classes[2].threat_value, fixture.classes[2].range) = (4, 1.0);
        (fixture.classes[3].threat_value, fixture.classes[3].unit_kind) = (1, 0x1b);
        let mut world = fixture.world(5);
        let ids: [u32; 4] = core::array::from_fn(|at| {
            let class = [2u16, 1, 2, 3][at];
            #[allow(clippy::cast_precision_loss, reason = "a small index")]
            let x = 4.5 + at as f32;
            world.spawn(1, class, x, 4.5, None).unwrap()
        });
        assert_eq!(ids.map(|id| priority(&world, id)), [4, 6, 4, 76]);
        let mut sub = SubGroup::default();
        assert!(hits_walls(&world, &sub), "set with no members");
        for id in ids {
            sub.members.push(Member { id, ..Member::default() });
        }
        sort(&world, &mut sub);
        let order: [u32; 4] = core::array::from_fn(|at| sub.members[at].id);
        assert_eq!(order, [ids[3], ids[1], ids[0], ids[2]]);
        assert!(hits_walls(&world, &sub), "the even table damages family 44");
        assert_eq!(priority(&world, u32::MAX), 0, "a gone unit's key");
    }

    /// Slot 83's marks (0045aaab..0045ab18): the first `⌈n / 4⌉` when that is above 0 and
    /// below `n`, never cleared: one member none, two the first, five the first two; a mark
    /// stays when its member later stands past the first quarter.
    #[test]
    fn the_first_quarter_is_marked_and_stays_marked() {
        use super::mark;
        let mut sub = SubGroup::default();
        let marks = |sub: &SubGroup| {
            core::array::from_fn::<_, 5, _>(|at| sub.members.get(at).is_some_and(|m| m.marked))
        };
        sub.resize(1);
        mark(&mut sub);
        assert!(!sub.members[0].marked, "k = n marks none");
        sub.resize(2);
        mark(&mut sub);
        assert_eq!(marks(&sub)[..3], [true, false, false]);
        sub.resize(5);
        sub.members.swap(0, 4);
        mark(&mut sub);
        assert_eq!(marks(&sub)[..5], [true, true, false, false, true], "the old mark stays");
    }

    /// Twenty equals are turned about by every run of slot 83, as the original's twenty guns
    /// were (game 50001): two runs give the order back, with the first quarter of both orders
    /// marked. Sixteen stay as they stand, only their first quarter marked.
    #[test]
    fn runs_over_a_long_list_of_equals_mark_both_ends() {
        use super::sort_again;
        let mut fixture = Fixture::new();
        let world = fixture.world(1);
        for (count, runs, both) in [(20u32, 2, true), (20, 1, false), (16, 2, false)] {
            let mut sub = SubGroup::default();
            for id in 1..=count {
                sub.members.push(Member { id, priority: 7, ..Member::default() });
            }
            sort_again(&world, &mut sub, runs);
            let turned = count == 20 && runs == 1;
            let first = if turned { count } else { 1 };
            assert_eq!(sub.members[0].id, first, "{count} members, {runs} runs");
            let marked = sub.members.iter().filter(|m| m.marked).count();
            let quarter = count.div_ceil(4) as usize;
            assert_eq!(marked, if both { 2 * quarter } else { quarter }, "{count}, {runs} runs");
        }
    }
}
