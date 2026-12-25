//! The target player's regions an attack sub-group may go for (`FUN_0047d258`, with the
//! scores `FUN_0047d5c4`), read in the decompilation and the disassembly of the user's
//! `Empire Earth.exe` (2026-11-28) **[sure for the flow and both orders]**.
//!
//! `BestInfluenceRegionToAttack` (00455ecf) asks the intelligence file its computer player keeps
//! on the target (`FUN_0045590b`: the file `+0x44` the target, `+0x48` the asker) for the list:
//!
//! 1. The target's units are walked in its list's order (`player+0x450`, linked through
//!    `+0x0c`; [`World::owner_list`]), the dead not yet deleted included. A complex unit
//!    (`+0x30` not null) on the map (tile x not −10000) that is a building (class slot 21,
//!    `vtable+0x54`) is listed with a score of 0. Until the first is found every such unit is
//!    kept apart, so with no building at all the list is every complex unit on the map, taken
//!    from that store's back: the reverse of the list's order. A path point (object 223) and a
//!    projectile are complex units on that list, so a player whose towns are gone still has
//!    the regions of its patrol points, which nothing destroys.
//! 2. The list (eight-byte pairs) goes through the library `std::sort` (0047e608, with
//!    0047ed9e, 0047edc7 and 0047ee9f) on the units' influence-grid cells, tile over nine
//!    (`FUN_0047f922` and `FUN_00417aa4`: `a` before `b` when its cell's y is less, or equal
//!    with its x greater), and `std::unique` (0047e6c8: `FUN_0047eed3`, `FUN_0047ef66`, equal
//!    when the cells are, `FUN_0047ef0f`) with the erase (005dfa66) keeps the first unit of
//!    each cell. So one region per cell.
//! 3. Each region, from the back, scores the target's influence (`FUN_0047d5c4(x, y, 2)`): its
//!    cell and the sixteen cells two away on the square round it (`FUN_00633338`, the ring;
//!    `FUN_004120ab` puts the cell itself in front), each the target's own entry
//!    (`FUN_0048082c`, 0 off the grid). When both players have a town and their largest towns'
//!    continents (`+0x70`) differ (`FUN_0047e5be`: the town of greatest size `+0x78`, scanning
//!    the player's town list from the back, a tie keeping the later), a region whose tile's
//!    area (`GetTileAreaId_00412f4c`) is the asker's largest town's continent adds the target's
//!    largest town's size when that is above 0.
//! 4. The list goes through `std::sort` again (0047e734, with 0047efb5, 0047efde, 0047f0b6) on
//!    `FUN_0042dc21`: when exactly one of the two units' unit class (`class+0x4b4`) is 19, the
//!    answer is "before" whichever is asked, which is no strict weak order; with both 19 the
//!    lower score goes first, with neither the higher. Each region (`FUN_0047c859`) is then
//!    the unit's tile, appended in that order (`FUN_00444007`).
//!
//! **No address is compared.** Both sorts compare cells, classes and scores only, and the unique
//! compares cells, so the result is a function of the list's order alone, which the port keeps.
//! (An earlier reading took these sorts to order the pairs by their unit pointers.) The units
//! themselves live in a pool (`UMemoryPool<EEComplexUnit>`, 500 to a block, at most 40 blocks,
//! made at the game's start, `FUN_005ea0d9(500, 40)` and `FUN_005f22dc`; taken by
//! `FUN_005f21f1` from a stack of free indexes that hands out the highest first, given back by
//! `FUN_005f20fb` on top), so where a sort elsewhere does compare unit addresses, they fall with
//! creation within a block and a freed slot is the next one taken; but when a unit is given back
//! depends on its last reference's release (`FUN_004fcad3`, slot 13 `FUN_005ed71e`), which the
//! port does not model. None of that reaches this list.
//!
//! The original's vector has no bound. The port gathers up to [`GATHERED_MAX`] units and keeps up
//! to [`ENTRIES_MAX`] cells of them; past either the game stops.

use crate::computer::towns::{self, Town};
use crate::stl_sort;
use crate::world::World;

/// The regions a list keeps at most, one a cell: every cell of the largest map.
pub const ENTRIES_MAX: usize = super::respond::CELLS_MAX;
/// The units it is made from at most: a player's buildings, every piece of its walls among them.
/// Past them the game stops. A late ten-player game had 446 for one player.
const GATHERED_MAX: usize = 8192;
const _: () = assert!(size_of::<Region>() * ENTRIES_MAX <= 65_536, "on the stack");
/// The unit class that `FUN_0042dc21` sorts apart (`class+0x4b4` 0x13, an `EEUCBuilding`).
const SORTED_APART: i32 = 19;
/// The ring's distance in cells (`FUN_0047d5c4`'s `2`).
const RING: i64 = 2;

/// One listed unit: its node of its owner's list (a unit's slot), its tile, whether its unit
/// class is [`SORTED_APART`], and its score.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub slot: u32,
    pub tile: (u16, u16),
    pub apart: bool,
    pub score: i32,
}

impl Region {
    /// The region's tile.
    pub fn tile(&self) -> (u32, u32) {
        (u32::from(self.tile.0), u32::from(self.tile.1))
    }

    /// The influence-grid cell of the region's tile.
    fn cell(&self) -> (u32, u32) {
        super::influence::cell_of(self.tile())
    }
}

/// `FUN_0047d258`: `target`'s regions as `asker`'s intelligence file lists them, into `regions`
/// in the original's order; returns how many.
pub fn list(
    world: &World<'_>,
    asker: u8,
    target: u8,
    regions: &mut [Region; ENTRIES_MAX],
) -> usize {
    let (gathered, count) = cells(world, target, regions);
    let bonus = continent_bonus(world, asker, target);
    for region in regions[..count].iter_mut().rev() {
        region.score = score(world, target, region.tile());
        if let Some((continent, size)) = bonus
            && world.area_at(region.tile()) == continent
            && size > 0
        {
            region.score = region.score.wrapping_add(i32::try_from(size).unwrap_or(i32::MAX));
        }
    }
    stl_sort::sort_any_order(&mut regions[..count], &score_before);
    assert!(count <= gathered, "the unique only drops");
    assert!(count > 0 || gathered == 0, "a listed unit leaves a region");
    count
}

/// Steps 1 to 3: the units of `target`'s, sorted by cell and one kept a cell, into `regions`.
/// Returns how many units there were and how many regions they leave.
#[inline(never)]
fn cells(world: &World<'_>, target: u8, regions: &mut [Region; ENTRIES_MAX]) -> (usize, usize) {
    #[allow(clippy::large_stack_arrays, reason = "128 KB, given back before the scores are read")]
    let mut units = [Region::default(); GATHERED_MAX];
    let gathered = gather(world, target, &mut units);
    stl_sort::sort(&mut units[..gathered], &|a: &Region, b: &Region| {
        cell_before(a.cell(), b.cell())
    });
    let count = unique(&mut units[..gathered]);
    assert!(count <= ENTRIES_MAX, "the regions to attack are full: {count}, {ENTRIES_MAX} fit");
    regions[..count].copy_from_slice(&units[..count]);
    (gathered, count)
}

/// Step 1: the buildings on the map, else every complex unit on the map from the back.
fn gather(world: &World<'_>, target: u8, regions: &mut [Region; GATHERED_MAX]) -> usize {
    let mut count = 0usize;
    let mut building_found = false;
    for node in world.owner_nodes(target) {
        let (region, building) = match world.listed_point(node) {
            // ORIGINAL BUG: what is no unit to attack makes a region too (0047d2e1 asks only
            // for a complex unit on the map).
            Some(point) => (point_region(world, node, point.id), false),
            None => unit_region(world, node),
        };
        let Some(region) = region else { continue };
        if building && !building_found {
            building_found = true;
            count = 0;
        }
        if building || !building_found {
            crate::room::push("units to attack", &mut regions[..], &mut count, region);
        }
    }
    if !building_found {
        regions[..count].reverse();
    }
    assert!(count <= GATHERED_MAX, "a bounded list");
    assert!(!building_found || count > 0, "a building found is listed");
    count
}

/// The region of the unit in `slot`, none for a simple or a held one, and whether it is a
/// building.
fn unit_region(world: &World<'_>, slot: u32) -> (Option<Region>, bool) {
    let unit = &world.units()[crate::map::index(slot)];
    let class = world.class_of(unit);
    if unit.held || !crate::units::is_complex(class, unit.class) {
        return (None, false);
    }
    let (x, y) = world.anchor(unit);
    let tile = (u16::try_from(x).unwrap_or(u16::MAX), u16::try_from(y).unwrap_or(u16::MAX));
    let region = Region { slot, tile, apart: class.unit_class == SORTED_APART, score: 0 };
    assert_eq!(region.score, 0, "scored once the cells are unique");
    (Some(region), crate::units::is_building(class))
}

/// The region of the path point or projectile `id`, whose node of the list is `node`; none for
/// one already deleted, or for the old unit a rebuilt one leaves till the tick's end **[port]**.
fn point_region(world: &World<'_>, node: u32, id: u32) -> Option<Region> {
    let tile = if let Some(point) = world.path_point(id) {
        point.tile
    } else {
        let (_, _, (x, y)) = world.projectile_listed(id)?;
        (u16::try_from(x).ok()?, u16::try_from(y).ok()?)
    };
    assert!(
        crate::units::names_unit(id) && world.unit(id).is_none(),
        "a point's or a projectile's id"
    );
    assert!(world.listed_point(node).is_some_and(|p| p.id == id), "its node");
    Some(Region { slot: node, tile, apart: false, score: 0 })
}

/// `FUN_0047f922` with `FUN_00417aa4`: cell `a` goes before `b` when its y is less, or the
/// same with its x greater.
fn cell_before(a: (u32, u32), b: (u32, u32)) -> bool {
    let before = a.1 < b.1 || (a.1 == b.1 && a.0 > b.0);
    assert!(!(before && a == b), "irreflexive");
    assert!(!before || a.1 <= b.1, "never a later row");
    before
}

/// `std::unique` on equal cells: keeps the first of each run, returns how many remain.
fn unique(regions: &mut [Region]) -> usize {
    let length = regions.len();
    if length == 0 {
        return 0;
    }
    let mut kept = 1usize;
    for at in 1..length {
        if regions[at].cell() != regions[kept - 1].cell() {
            regions[kept] = regions[at];
            kept += 1;
        }
    }
    assert!(kept >= 1 && kept <= length, "at least the first, at most all");
    assert!(regions[..kept].windows(2).all(|w| w[0].cell() != w[1].cell()), "runs merged");
    kept
}

/// `FUN_0042dc21`: whether `a` goes before `b`. Exactly one of class 19: always; both: the
/// lower score; neither: the higher.
fn score_before(a: &Region, b: &Region) -> bool {
    if a.apart != b.apart {
        return true;
    }
    if a.apart { b.score > a.score } else { a.score > b.score }
}

/// `FUN_0047d5c4(x, y, 2)`: `target`'s influence in the cell of `tile` and in the sixteen cells
/// two away round it, each asked of the grid ([`super::influence::player_at`], `FUN_0048082c`),
/// so a unit made in this tick, which the grid does not hold until the tick's end, adds nothing.
pub fn score(world: &World<'_>, target: u8, tile: (u32, u32)) -> i32 {
    let centre = super::influence::cell_of(tile);
    let mut sum = 0i32;
    for x in -RING..=RING {
        for y in -RING..=RING {
            if (x, y) != (0, 0) && x.abs().max(y.abs()) != RING {
                continue;
            }
            // A cell before the grid's first is none of its own.
            let at = (i64::from(centre.0) + x, i64::from(centre.1) + y);
            let (Ok(x), Ok(y)) = (u32::try_from(at.0), u32::try_from(at.1)) else { continue };
            let entry = super::influence::player_at(world, target, (x, y));
            sum = sum.wrapping_add(i32::try_from(entry).unwrap_or(i32::MAX));
        }
    }
    assert!(usize::from(target) < crate::world::PLAYER_COUNT_MAX, "a player slot");
    assert!(sum >= 0 || world.units().len() > 1, "threat values are not negative");
    sum
}

/// The two largest towns' test (`FUN_0047e5be` on each player): when both have one and their
/// continents differ, the asker's largest town's continent and the target's largest's size.
fn continent_bonus(world: &World<'_>, asker: u8, target: u8) -> Option<(u16, u32)> {
    let target_town = largest_town(world, target)?;
    let asker_town = largest_town(world, asker)?;
    let bonus =
        (target_town.area != asker_town.area).then_some((asker_town.area, target_town.size));
    assert!(bonus.is_none_or(|(area, _)| area == asker_town.area), "the asker's continent");
    assert!(bonus.is_none() || target_town.area != asker_town.area, "continents that differ");
    bonus
}

/// `FUN_0047e5be`: `player`'s town of greatest size, scanning its towns from the back so that a
/// tie keeps the later one; none without towns. In a started game the towns are the list the world
/// keeps in the original's order (`crate::town_list`).
fn largest_town(world: &World<'_>, player: u8) -> Option<Town> {
    if player == 0 {
        return None;
    }
    let mut list = [Town::default(); towns::TOWNS_MAX];
    let count = towns::towns(world, player, &mut list);
    let mut best: Option<Town> = None;
    for town in list[..count].iter().rev() {
        if best.is_none_or(|b| b.size < town.size) {
            best = Some(*town);
        }
    }
    assert!(count <= towns::TOWNS_MAX, "a bounded list");
    assert!(best.is_some() == (count > 0), "a town when there are towns");
    best
}

#[cfg(test)]
mod tests {
    use super::Region;

    fn region(tile: (u16, u16), apart: bool, score: i32) -> Region {
        Region { slot: u32::from(tile.0), tile, apart, score }
    }

    /// The cell order of `FUN_00417aa4`: rows up, and within a row x down; the unique then
    /// keeps the first unit of each cell, which the sort's order decides.
    #[test]
    fn cells_sort_rows_up_and_columns_down() {
        assert!(super::cell_before((0, 0), (0, 1)), "a lower row first");
        assert!(super::cell_before((3, 1), (2, 1)), "a greater x first in a row");
        assert!(!super::cell_before((2, 1), (2, 1)), "not before itself");
        let mut regions =
            [region((1, 1), false, 0), region((2, 2), false, 0), region((20, 1), false, 0)];
        crate::stl_sort::sort(&mut regions, &|a: &Region, b: &Region| {
            super::cell_before(a.cell(), b.cell())
        });
        assert_eq!(regions.map(|r| r.tile), [(20, 1), (1, 1), (2, 2)], "cell 2 before cell 0");
        assert_eq!(super::unique(&mut regions), 2, "(1, 1) and (2, 2) share cell (0, 0)");
        assert_eq!(regions[1].tile, (1, 1), "the first of the run kept");
    }

    /// The list on a world: player 2's three buildings in cells (6, 7), (8, 7) and (6, 9), its
    /// soldier (threat 4) in cell (7, 7), so only the region two cells from it, (6, 9), scores.
    /// The cell sort puts (8, 7) before (6, 7) (same row, greater x), and the score sort brings
    /// (6, 9) to the front. A second building in cell (8, 7), listed later, adds no region. With no
    /// building, the soldiers are the regions.
    #[test]
    fn regions_list_one_building_per_cell_best_scored_first() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(5);
        for (x, y) in [(56.5f32, 65.5f32), (74.5, 65.5), (56.5, 83.5), (76.5, 65.5)] {
            world.spawn(2, 4, x, y, None).unwrap();
        }
        world.spawn(2, 1, 65.5, 65.5, None).unwrap();
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut regions = [Region::default(); super::ENTRIES_MAX];
        let count = super::list(&world, 1, 2, &mut regions);
        let cells = core::array::from_fn::<_, 3, _>(|i| (regions[i].cell(), regions[i].score));
        assert_eq!(count, 3, "three cells");
        assert_eq!(cells, [((6, 9), 4), ((8, 7), 0), ((6, 7), 0)], "one a cell, best first");
        assert_eq!(regions[1].slot, 1, "the first of cell (8, 7) in the list's order");
        let count = super::list(&world, 1, 0, &mut regions);
        assert_eq!(count, 0, "the world's slot lists nothing here");
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        let mut world = fixture.world(5);
        world.spawn(2, 1, 65.5, 65.5, None).unwrap();
        world.spawn(2, 1, 56.5, 83.5, None).unwrap();
        let count = super::list(&world, 1, 2, &mut regions);
        assert_eq!(count, 2, "every complex unit when no building stands");
        assert_eq!(
            (regions[0].score, regions[1].score),
            (2, 2),
            "each its own and the other's, two cells away"
        );
    }

    /// A unit made in this tick is in the influence grid only from the tick's end (`listed` 0
    /// until then), so it adds nothing to a region two cells away; once filed it does.
    #[test]
    fn a_unit_not_yet_filed_scores_nothing() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[1].threat_value = 4;
        let mut world = fixture.world(5);
        world.spawn(2, 4, 56.5, 65.5, None).unwrap();
        world.spawn(2, 1, 56.5, 83.5, None).unwrap();
        let soldier = &mut world.units[1];
        let filed = core::mem::take(&mut soldier.listed);
        assert!(filed != 0, "filed as the map was made");
        assert_eq!(super::score(&world, 2, (56, 65)), 0, "not in the grid yet");
        world.units[1].listed = filed;
        assert_eq!(super::score(&world, 2, (56, 65)), 4, "two cells away");
    }

    /// A building's region is the tile it keeps, its footprint's low corner (`SetToUnitTile`
    /// 0047c859 reads `+0x1c`, `+0x20`), not the one under its middle: three tiles a side from
    /// column 53 it lies in the cell that ends there, though its middle is in the next.
    #[test]
    fn a_building_s_region_is_its_low_corner() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(5);
        world.spawn(2, 4, 54.5, 65.5, None).unwrap();
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut regions = [Region::default(); super::ENTRIES_MAX];
        assert_eq!(super::list(&world, 1, 2, &mut regions), 1, "one building");
        assert_eq!((regions[0].tile, regions[0].cell()), ((53, 64), (5, 7)), "its corner");
    }

    /// `FUN_0042dc21`: neither of class 19, the higher score first; both, the lower; one of
    /// each, "before" both ways.
    #[test]
    fn scores_sort_by_class_then_score() {
        let (high, low) = (region((0, 0), false, 9), region((9, 0), false, 2));
        assert!(super::score_before(&high, &low) && !super::score_before(&low, &high));
        let (high, low) = (region((0, 0), true, 9), region((9, 0), true, 2));
        assert!(super::score_before(&low, &high) && !super::score_before(&high, &low));
        let (apart, other) = (region((0, 0), true, 0), region((9, 0), false, 0));
        assert!(super::score_before(&apart, &other) && super::score_before(&other, &apart));
    }
}
