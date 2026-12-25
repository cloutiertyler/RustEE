//! The resource manager's forests and its wood site (`EECPResourceManager`,
//! `notes/computer_players.md` 3.2.2), read in the decompilation.
//!
//! **The list** (`+0x74`, made by `RefreshResourceSites_0048b778` at the resource manager's first
//! update, again when a loaded game's first update runs, `+0x187` cleared by `RestoreAfterLoad`
//! 0048c977, and from `RefreshResourceCenters` 0043d74b): the id (`+0x82`) of every forest in the
//! continent manager's table (`+0x70`), in index order, freed ones passed over; then, when the
//! base is a point (not -10000), the list sorted by the library sort (`FUN_0048d4e9`) with the
//! comparator `FUN_00489dca`: the squared distance (`FUN_00409914`, integers) from the base to
//! each forest's nearest hull point (`EEAIArea::GetClosestHullPoint` 004113e2: the base itself
//! when the hull holds it, else the hull's nearest boundary point), the nearer first.
//!
//! **The wood site** (`FindWoodGatherSite_0048c060(requested, citizen)`): nothing without a
//! base. The list is walked in order; a forest still standing, and on the citizen's land when a
//! citizen is given (`+0x80` against `FUN_0041e111`), gives its tile nearest the base (the point
//! container's `GetClosestPoint`: the tile itself when held, else the least squared distance,
//! columns from the last and rows rising, the earliest among equals) and the first object of
//! resource type 3 on that tile's list. A forest of one tile is asked only while fewer than 8
//! gatherers are requested. The first forest that gives a tree wins. Nothing asks how many
//! gather there, or what wood is left.
//!
//! Like the forests the list is derived: not saved nor hashed, and made again after a load as the
//! original's first update makes it. The hull's nearest boundary point is
//! `crate::herds::closest_on_hull`, the original's own (0041553f, with each edge's projection
//! 00415461 rounded as the original rounds it). The list holds [`FORESTS_LISTED_MAX`] forests,
//! where the original's has no bound **[port]**.

use super::Computer;
use crate::world::World;

/// Forests a player's list holds (port-only bound; the rest are left off, the farthest ids).
pub const FORESTS_LISTED_MAX: usize = 1024;
/// A tree's resource type (`class+0x568`).
const WOOD: i32 = 3;
/// Gatherers asked for below which a forest of one tile is taken (`param_2 < 8`).
const ONE_TILE_REQUESTED_MAX: u32 = 8;
/// The columns one forest's hull is built from: a tile's lowest and highest each (port-only
/// bound, the largest map's side).
const COLUMNS_MAX: usize = 512;

/// A player's forest list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forests {
    ids: [u16; FORESTS_LISTED_MAX],
    count: u16,
    /// Made since the game started or was loaded (`+0x187`'s share for the list).
    pub listed: bool,
}

impl Default for Forests {
    fn default() -> Forests {
        let forests = Forests { ids: [0; FORESTS_LISTED_MAX], count: 0, listed: false };
        assert!(forests.ids().is_empty(), "none listed");
        assert!(!forests.listed, "not made");
        forests
    }
}

impl Forests {
    /// What decides later play (`crate::world::fields`): the ids listed, and whether they were.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Forests { ids: _, count, listed } = self;
        let ids = self.ids();
        assert_eq!(ids.len(), usize::from(*count), "every forest listed");
        assert!(ids.len() <= FORESTS_LISTED_MAX, "bounded");
        (ids, listed)
    }

    /// The forests in the list's order.
    pub fn ids(&self) -> &[u16] {
        assert!(usize::from(self.count) <= FORESTS_LISTED_MAX, "bounded");
        &self.ids[..usize::from(self.count)]
    }

    /// `RefreshResourceSites_0048b778`'s forest half: every live forest by id, then, with the
    /// base on the map, sorted by the squared distance from `base` to its nearest hull point.
    pub fn list(&mut self, world: &World<'_>, base: Option<(i32, i32)>) {
        self.count = 0;
        let table = world.forests();
        for id in 1..=table.count() {
            if table.get(id).is_some() {
                let held = usize::from(self.count);
                self.ids[crate::room::place("forests listed", held, FORESTS_LISTED_MAX)] = id;
                self.count += 1;
            }
        }
        if let Some(base) = base {
            let mut keys = [0i64; FORESTS_LISTED_MAX];
            let count = usize::from(self.count);
            for (key, id) in keys.iter_mut().zip(&self.ids[..count]) {
                *key = rts_engine::points::squared(hull_point(world, *id, base), base);
            }
            // The sort compares ids through their forests; the keys go with them.
            let mut pairs = [(0u16, 0i64); FORESTS_LISTED_MAX];
            for (pair, (id, key)) in pairs.iter_mut().zip(self.ids.iter().zip(&keys)) {
                *pair = (*id, *key);
            }
            crate::stl_sort::sort(&mut pairs[..count], &|a, b| a.1 < b.1);
            for (id, pair) in self.ids.iter_mut().zip(&pairs[..count]) {
                *id = pair.0;
            }
        }
        self.listed = true;
        assert!(usize::from(self.count) <= FORESTS_LISTED_MAX, "bounded");
        assert!(self.ids().iter().all(|id| *id != 0), "forest ids from 1");
    }
}

/// `GetClosestHullPoint` (004113e2) of forest `id`: `point` when its hull holds it, else the
/// hull's nearest boundary point. The hull is made from each column's lowest and highest tile
/// (`GetOnlyExtremeEdgePoints`), the forest's tiles being the map's labels within its box.
fn hull_point(world: &World<'_>, id: u16, point: (i32, i32)) -> (i32, i32) {
    let Some(forest) = world.forests().get(id) else { return point };
    let [x_min, y_min, x_max, y_max] = forest.bounds;
    let mut extremes = [(0i32, 0i32); 2 * COLUMNS_MAX];
    let mut count = 0usize;
    for x in x_min..=x_max.min(511) {
        let mut low_high: Option<(u16, u16)> = None;
        for y in y_min..=y_max {
            if world.map().forest(u32::from(x), u32::from(y)) == id {
                low_high = Some(low_high.map_or((y, y), |(low, _)| (low, y)));
            }
        }
        let Some((low, high)) = low_high else { continue };
        extremes[count] = (i32::from(x), i32::from(low));
        count += 1;
        if high != low {
            extremes[count] = (i32::from(x), i32::from(high));
            count += 1;
        }
    }
    let set = rts_engine::points::Sorted::new(&extremes[..count]);
    let mut vertices = [(0i32, 0i32); 2 * COLUMNS_MAX + 1];
    let hull = rts_engine::points::Hull::of(&set, &mut vertices);
    let nearest = if hull.contains(point) {
        point
    } else {
        crate::herds::closest_on_hull(hull.vertices(), point)
    };
    assert!(count > 0, "a live forest has a tile");
    assert!(count <= 2 * COLUMNS_MAX, "two a column");
    nearest
}

/// The tile of forest `id` nearest `point` (`GetClosestPoint`, lle 100600ed): `point` when the
/// forest holds it, else the least squared distance, the columns walked from the last and the
/// rows rising, the earliest among equals kept.
fn nearest_tile(world: &World<'_>, id: u16, point: (i32, i32)) -> Option<(u32, u32)> {
    let forest = world.forests().get(id)?;
    let [x_min, y_min, x_max, y_max] = forest.bounds;
    let held = |x: i32, y: i32| {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
        x < world.map().side() && y < world.map().side() && world.map().forest(x, y) == id
    };
    if held(point.0, point.1) {
        return Some((point.0.unsigned_abs(), point.1.unsigned_abs()));
    }
    let mut best: Option<((u32, u32), i64)> = None;
    for x in (x_min..=x_max).rev() {
        for y in y_min..=y_max {
            if world.map().forest(u32::from(x), u32::from(y)) != id {
                continue;
            }
            let squared = rts_engine::points::squared((i32::from(x), i32::from(y)), point);
            if best.is_none_or(|(_, b)| squared < b) {
                best = Some(((u32::from(x), u32::from(y)), squared));
            }
        }
    }
    assert!(best.is_none_or(|(_, d)| d > 0), "not the point, which it does not hold");
    assert!(x_min <= x_max, "a box");
    best.map(|(tile, _)| tile)
}

/// `FindWoodGatherSite_0048c060(requested, citizen)`: the tree the player's forest list gives, see
/// the module's notes. `None` without a base or a tree.
pub(super) fn wood_site(
    world: &World<'_>,
    computer: &Computer,
    (requested, citizen): (u32, Option<u32>),
) -> Option<u32> {
    let base = super::gatherers::base_point(world, computer);
    if base.0 == -10_000 || base.1 == -10_000 {
        return None;
    }
    let land = citizen.and_then(|c| world.unit(c)).map(|c| world.area_at(c.tile()));
    let list = world.gatherers[usize::from(computer.player)].forests;
    for id in list.ids().iter().copied() {
        let Some(forest) = world.forests().get(id) else { continue };
        if land.is_some_and(|land| land != forest.area) {
            continue;
        }
        if forest.tiles == 1 && requested >= ONE_TILE_REQUESTED_MAX {
            continue;
        }
        let Some(tile) = nearest_tile(world, id, base) else { continue };
        let mut listed = crate::lookup::tile_units();
        let on = world.listed_on(tile, &mut listed);
        let tree = listed[..on]
            .iter()
            .map(|at| world.units()[crate::map::index(*at)])
            .find(|u| world.class_of(u).resource_type == WOOD);
        if let Some(tree) = tree {
            assert!(world.class_of(&tree).resource_type == WOOD, "a tree");
            return Some(tree.id);
        }
    }
    assert!(computer.player != 0, "the world gathers nothing");
    None
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const ROSTER: Roster =
        Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };

    /// A 32-tile world whose class 3 is a tree (wood, blocking), and the planted trees' ids.
    fn woods(fixture: &mut Fixture) -> World<'_> {
        *fixture = Fixture::sized(16);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = super::WOOD;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        fixture.classes[2].unit_class = 6;
        fixture.world(1)
    }

    fn plant(world: &mut World<'_>, tiles: &[(u32, u32)]) -> Vec<u32> {
        let ids = tiles
            .iter()
            .map(|(x, y)| world.spawn(0, 3, *x as f32 + 0.5, *y as f32 + 0.5, None).unwrap())
            .collect();
        world.build_sub_sectors();
        ids
    }

    /// The list (`RefreshResourceSites_0048b778`) is every live forest by id, and with a base
    /// sorted nearest first by the squared distance to its hull (`FUN_00489dca`): from base
    /// (19, 11) the lone tree (20, 10) is 2 away, the pair at (10..11, 10) 65, the three at
    /// (20..21, 20..21) 82 and the tree at (10, 20) 162. Without a base the order is by id.
    #[test]
    fn the_list_is_sorted_by_the_hull_distance() {
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        plant(&mut world, &[(10, 10), (11, 10), (20, 10), (20, 20), (21, 20), (20, 21), (10, 20)]);
        let id = |tile| world.forest_at(tile).unwrap();
        let (pair, lone, three, far) = (id((10, 10)), id((20, 10)), id((20, 20)), id((10, 20)));
        let mut list = super::Forests::default();
        assert!(!list.listed);
        list.list(&world, None);
        assert!(list.listed);
        let mut by_id = list.ids().to_vec();
        by_id.sort_unstable();
        assert_eq!(list.ids(), &by_id[..], "by id without a base");
        assert_eq!(by_id.len(), 4);
        list.list(&world, Some((19, 11)));
        assert_eq!(list.ids(), &[lone, pair, three, far], "nearest first");
        list.list(&world, Some((10, 10)));
        assert_eq!(list.ids()[0], pair, "a base inside a hull is no distance away");
        assert_eq!(super::hull_point(&world, pair, (10, 10)), (10, 10));
    }

    /// The wood site (`FindWoodGatherSite_0048c060`): the first listed forest's tile nearest the
    /// base gives its tree; a forest of one tile is passed over when 8 or more gatherers are
    /// requested; without a base there is none.
    #[test]
    fn the_site_is_the_nearest_forests_tree() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut fixture = Fixture::new();
        let mut world = woods(&mut fixture);
        let trees = plant(&mut world, &[(10, 10), (11, 10), (20, 10), (20, 20)]);
        let computers = Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
        let mut computer = computers.computer(&world, 1);
        computer.base = (19, 11);
        let mut list = world.gatherers[1].forests;
        list.list(&world, Some((19, 11)));
        world.gatherers[1].forests = list;
        let site = |world: &World<'_>, computer: &super::Computer, requested| {
            super::wood_site(world, computer, (requested, None))
        };
        assert_eq!(site(&world, &computer, 1), Some(trees[2]), "the lone tree is nearest");
        assert_eq!(site(&world, &computer, 7), Some(trees[2]), "below 8 a lone tree is taken");
        assert_eq!(site(&world, &computer, 8), Some(trees[1]), "at 8 the pair's nearer tile");
        computer.base = (u32::MAX, u32::MAX);
        assert_eq!(site(&world, &computer, 1), None, "no base, no site");
    }

    /// Seeded woods: the list holds every live forest once and its keys never fall; and the tile
    /// the nearest search gives is a tile of the forest at the least squared distance, the base
    /// itself when the forest holds it.
    #[test]
    fn seeded_woods_list_in_order_and_find_the_nearest_tile() {
        for seed in 0..8u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 500);
            let mut fixture = Fixture::new();
            let mut world = woods(&mut fixture);
            let mut tiles = Vec::new();
            for _ in 0..24 {
                let tile = (10 + rng.below(14), 10 + rng.below(14));
                if !tiles.contains(&tile) {
                    tiles.push(tile);
                }
            }
            plant(&mut world, &tiles);
            let base = (8 + rng.below(18) as i32, 8 + rng.below(18) as i32);
            let mut list = super::Forests::default();
            list.list(&world, Some(base));
            let mut seen = list.ids().to_vec();
            seen.sort_unstable();
            assert_eq!(seen, (1..=world.forests().count()).collect::<Vec<_>>(), "seed {seed}");
            let keys: Vec<i64> = list
                .ids()
                .iter()
                .map(|id| rts_engine::points::squared(super::hull_point(&world, *id, base), base))
                .collect();
            assert!(keys.windows(2).all(|w| w[0] <= w[1]), "seed {seed}: {keys:?}");
            for id in list.ids() {
                let (x, y) = super::nearest_tile(&world, *id, base).unwrap();
                assert_eq!(world.forest_at((x, y)), Some(*id), "seed {seed}: a tile of it");
                let best = tiles
                    .iter()
                    .filter(|t| world.forest_at(**t) == Some(*id))
                    .map(|t| rts_engine::points::squared((t.0 as i32, t.1 as i32), base))
                    .min()
                    .unwrap();
                let got = rts_engine::points::squared((x as i32, y as i32), base);
                assert_eq!(got, best, "seed {seed}: the nearest");
            }
        }
    }
}
