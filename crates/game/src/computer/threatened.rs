//! The most threatened town (`EECPDefenseCommander::FindMostThreatenedTown` 004761b8;
//! `notes/computer_players.md` 5.4), read in the decompilation, for the town guard
//! (`computer::defense`), the guard post (`computer::groups`) and the aid to allies
//! (`computer::aid`).
//!
//! **The towns** (`FUN_00478c6e`) **[sure]**: the owner's town list walked from the back, each
//! town whose area (`+0x70`) is the filter's, or every town with filter 0, pushed in that order;
//! so the list starts with the last town. It is then sorted by size (`+0x78`), largest first
//! (`FUN_004788ef`: up to 16 towns an insertion sort with a strict comparison,
//! `FUN_0047933a`, which keeps equals in their order; past 16 the library's `std::sort`,
//! `FUN_00478e00` with its depth budget, partition `FUN_00479446` and heap sort
//! `FUN_004793cb`/`FUN_00479405`, then the closing insertion `FUN_00478ed3`, as
//! [`crate::stl_sort`] ports it, so equal sizes fall where the original's leave them).
//!
//! **The walk** **[sure]**: from the sorted list's back, so the smallest town first. A town the
//! commander's map (`+4`, keyed by town id) holds a task for gives its task's stored threat
//! (`+0x24`). Any other has its threat measured afresh (`ComputeTownThreat` 004759ce), which
//! also writes the leading player into the function's one variable, so the leader returned is
//! the last fresh measure's, whichever town wins; and when the owner is not the commander's
//! player and the commander's player is not at war with it, the town is recorded. A town
//! strictly more threatened than the best so far (from 0) is kept.
//!
//! **The result** **[sure]**: the town kept, its threat (a threat below `DAT_00824e64`, 0.0, is
//! 0); with none, the first town recorded (the smallest untasked town of an ally) with threat 0;
//! else nothing, and the task's leader (`+0x38`) is then not written.
//!
//! The commander's tasks are the packages (`computer::aid`), each found by its town's id.

use super::towns::{POINTS_MAX, TOWNS_MAX, Town};
use crate::world::World;

/// The threat floor (`DAT_00824e64`).
const THREAT_FLOOR: f32 = 0.0;
const _: () = assert!(TOWNS_MAX <= u8::MAX as usize + 1 && THREAT_FLOOR == 0.0);

/// The town chosen: its index among the towns filled, its threat, and the leading player of the
/// last threat measured afresh (0 for none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Threatened {
    pub index: usize,
    pub threat: f32,
    pub leader: u8,
}

/// `FindMostThreatenedTown` (004761b8) as `commander` asks it of `owner`'s towns in `area` (0
/// for any), each measured within `radius_squared`. Fills `towns` and `points` with `owner`'s
/// towns ([`super::towns::towns_with_points`]) and returns how many, with the town chosen.
pub(super) fn most_threatened_town(
    world: &World<'_>,
    (commander, owner): (u8, u8),
    (area, radius_squared): (u16, f32),
    towns: &mut [Town; TOWNS_MAX],
    points: &mut [(i32, i32); POINTS_MAX],
) -> (usize, Option<Threatened>) {
    let count = super::towns::towns_with_points(world, owner, towns, points);
    let mut order = [0u8; TOWNS_MAX];
    let listed = collect(&towns[..count], area, &mut order);
    largest_first(&towns[..count], &mut order[..listed]);
    let tasked = tasked(world, (commander, owner), &towns[..count]);
    let ally = owner != commander && !world.at_war(commander, owner);
    let mut best: Option<(usize, f32)> = None;
    let mut recorded = None;
    let mut leader = 0u8;
    for at in order[..listed].iter().rev().map(|at| usize::from(*at)) {
        let threat = if let Some(stored) = tasked[at] {
            stored
        } else {
            let shape = (&towns[at], &points[..]);
            let found = super::town_threat::town_threat(
                world,
                (commander, owner),
                shape,
                radius_squared,
                false,
            );
            leader = found.leader;
            if ally && recorded.is_none() {
                recorded = Some(at);
            }
            found.threat
        };
        if threat > best.map_or(0.0, |(_, t)| t) {
            best = Some((at, threat));
        }
    }
    let chosen = match (best, recorded) {
        (Some((index, threat)), _) => {
            let threat = if threat < THREAT_FLOOR { 0.0 } else { threat };
            Some(Threatened { index, threat, leader })
        }
        (None, Some(index)) => Some(Threatened { index, threat: 0.0, leader }),
        (None, None) => None,
    };
    assert!(listed <= count, "the towns filtered");
    assert!(chosen.is_none_or(|c| c.index < count), "one of the towns");
    (count, chosen)
}

/// `FUN_00478c6e`: the indexes of the towns in `area` (any with 0), from the list's back.
fn collect(towns: &[Town], area: u16, order: &mut [u8; TOWNS_MAX]) -> usize {
    let mut listed = 0usize;
    for (at, town) in towns.iter().enumerate().rev() {
        if area == 0 || town.area == area {
            order[listed] = u8::try_from(at).expect("a bounded list");
            listed += 1;
        }
    }
    assert!(towns.len() <= TOWNS_MAX, "a bounded list");
    assert!(listed <= towns.len(), "each town once");
    listed
}

/// `FUN_004788ef` over the collected towns: by size, largest first (`FUN_0047933a`'s strict
/// comparison), through the library's sort: up to 16 an insertion sort that keeps equals in
/// order, past 16 the partitioning sort, which need not.
fn largest_first(towns: &[Town], order: &mut [u8]) {
    let size = |at: u8| towns[usize::from(at)].size;
    crate::stl_sort::sort(order, &|a: &u8, b: &u8| size(*a) > size(*b));
    assert!(order.windows(2).all(|w| size(w[0]) >= size(w[1])), "largest first");
    assert!(order.len() <= TOWNS_MAX, "a bounded list");
}

/// The stored threat of each town the commander holds a task (a package) for, by town index.
pub(super) fn tasked(
    world: &World<'_>,
    (commander, owner): (u8, u8),
    towns: &[Town],
) -> [Option<f32>; TOWNS_MAX] {
    let mut stored = [None; TOWNS_MAX];
    for package in world.aid[usize::from(commander)].iter().filter(|p| p.ally == owner) {
        if let Some(at) = super::aid::place_among(towns, package) {
            stored[at] = Some(package.threat);
        }
    }
    assert!(owner != 0, "the world has no towns");
    assert!(towns.len() <= TOWNS_MAX, "a bounded list");
    stored
}

#[cfg(test)]
mod tests {
    use super::{Town, collect, largest_first, most_threatened_town};
    use crate::computer::aid::Package;
    use crate::computer::towns::{POINTS_MAX, TOWNS_MAX};
    use crate::world::tests::Fixture;

    /// `FUN_00478c6e` and `FUN_004788ef`: sizes 5, 3 and 5 in the list's order are collected
    /// from the back (2, 1, 0) and sorted largest first with equals kept (2, 0, 1), so the walk
    /// from the back meets town 1, then town 0 before town 2: of two equal threats, the earlier
    /// town of the list wins. An area filter keeps its towns only.
    #[test]
    fn towns_are_collected_from_the_back_and_sorted_stably() {
        let town = |size, area| Town { size, area, ..Town::default() };
        let towns = [town(5, 1), town(3, 2), town(5, 1)];
        let mut order = [0u8; TOWNS_MAX];
        let listed = collect(&towns, 0, &mut order);
        assert_eq!(&order[..listed], &[2, 1, 0]);
        largest_first(&towns, &mut order[..listed]);
        assert_eq!(&order[..listed], &[2, 0, 1]);
        let listed = collect(&towns, 2, &mut order);
        assert_eq!(&order[..listed], &[1], "the area's town only");
    }

    /// `FUN_004788ef` past 16 towns: seventeen towns, sizes 1 to 17 in the list's order but
    /// town 16 at size 1, are sorted as the library's partitioning sort leaves them
    /// (`crate::stl_sort`), largest first; the two towns of size 1 are not kept in their
    /// collected order (16 before 0), as an insertion sort would keep them.
    #[test]
    fn past_sixteen_towns_the_library_sort() {
        let mut towns = [Town::default(); 17];
        for (at, town) in towns.iter_mut().enumerate() {
            town.size = u32::try_from(at).unwrap() + 1;
        }
        towns[16].size = 1;
        let mut order = [0u8; TOWNS_MAX];
        let listed = collect(&towns, 0, &mut order);
        assert_eq!(listed, 17);
        largest_first(&towns, &mut order[..listed]);
        let size = |at: &u8| towns[usize::from(*at)].size;
        assert!(order[..listed].windows(2).all(|w| size(&w[0]) >= size(&w[1])), "largest first");
        assert_eq!(&order[15..listed], &[0u8, 16], "the ties as the library leaves them");
    }

    /// `FindMostThreatenedTown` for an ally's towns with no enemy near: player 2's two town
    /// centers of equal size, at (40, 40) and then (24, 24), are measured afresh at 0 and
    /// recorded; walked from the back of a list collected from the back, the first town of the
    /// list comes first, so it comes back with threat 0. A package at the other town with a
    /// stored threat of 0.5 is not measured again and wins. For the player's own towns nothing
    /// is recorded: none.
    #[test]
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    fn stored_threats_and_the_ally_fallback() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes[4].threat_value = 4;
        let mut world = fixture.world(7);
        world.set_war(1, 2, false);
        world.set_war(2, 1, false);
        world.spawn(2, 4, 40.5, 40.5, None).unwrap();
        world.spawn(2, 4, 24.5, 24.5, None).unwrap();
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        let (count, chosen) =
            most_threatened_town(&world, (1, 2), (0, 900.0), &mut towns, &mut points);
        assert_eq!(count, 2, "two towns");
        let chosen = chosen.expect("an ally's town recorded");
        assert_eq!(chosen.threat, 0.0, "nobody threatens it");
        assert_eq!(chosen.index, 0, "the list's first");
        world.aid[1][0] = Package { ally: 2, town: (24, 24), threat: 0.5, ..Package::default() };
        let (_, chosen) = most_threatened_town(&world, (1, 2), (0, 900.0), &mut towns, &mut points);
        let chosen = chosen.expect("the tasked town");
        assert_eq!((chosen.index, chosen.threat), (1, 0.5), "its stored threat");
        let (_, chosen) = most_threatened_town(&world, (2, 2), (0, 900.0), &mut towns, &mut points);
        assert!(chosen.is_none(), "our own calm towns give nothing");
    }
}
