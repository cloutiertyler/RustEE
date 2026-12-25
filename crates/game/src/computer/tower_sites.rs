//! The tower search's island pass and keep-out (`FindTowerSite` 00466ed4, `IsKeepOutTile`
//! 00465508; `notes/computer_players.md` 3.3.10).
//!
//! - **The keep-out** **[sure]**: a tile is kept out when one of the player's towers of the
//!   epoch (`FUN_0046d2b1`, every one standing, finished or not) lies within a squared
//!   distance (`IntPointSquaredDistance <= d²`, `FUN_0048d795`) of it. The island pass takes
//!   `d = 1.5 × range` (`DAT_00827584` = 1.5 in the user's `Empire Earth.exe`), the centers'
//!   pass (`FindBuildingSpot` 004874f6, the tower case) `d = attribute 95's third × range`
//!   (`+0xc70`, 0.99); the range is the player's stats for the type (`+0x9c`).
//! - **The island pass** **[sure for the flow]**, only on an island map (`+0x181730` bit 0):
//!   the player's towns (`player+0x7cc`, `EETown`) with a continent (`+0x70`), each paired
//!   with its continent's record (`0x917c04[id]`), the pairs sorted by the squared distance
//!   from the base (`+0x12c`) to the continent's centroid (`StdSort_Stride8_004696b2` with
//!   `FUN_00465008`, disassembled: `*pair + 0x44`, the record's hull centroid) **[sure]**; for
//!   each, its continent's tile list (`+0x68`, the shore tiles, `y` ascending then `x`
//!   descending) sorted by squared distance to the town's own centroid (`town+0x44`;
//!   `StdSort_Stride8_0046935a` with `FUN_00608d31`) **[sure]**, and for each tile not kept
//!   out, the rings of radius 1 and then 2 around it in `ListSquareRingTiles` order: the
//!   first tile the type may stand on (its tile-class byte) whose footprint passes
//!   `CanPlaceBuildingOnRect` (0062e940: each tile on the map with its four neighbours, a
//!   class the type enters, flat unless it builds on slopes, no unit that stays over it) is
//!   the site. Both sorts are the library's (`crate::stl_sort`), so towns on one continent
//!   keep the town list's order.
//!
//! The towns are `computer::towns`' (rebuilt from the buildings, its stand-ins marked there),
//! and the centroids are the port's hulls' ([`rts_engine::points::Hull::centroid`]).

use super::Computer;
use super::towns::{POINTS_MAX, TOWNS_MAX, Town};
use crate::placement_test::Placer;
use crate::scalar::X87;
use crate::world::World;

/// The columns a continent's hull spans at most (the largest map's side).
const COLUMNS_MAX: usize = 512;
/// The last column a hull reads.
const COLUMN_LAST: u16 = 511;
const _: () = assert!(COLUMN_LAST as usize + 1 == COLUMNS_MAX, "the columns from 0");
/// The island pass's keep-out factor on the range (`DAT_00827584`).
const ISLAND_KEEP_OUT: f32 = 1.5;

/// The squared keep-out of the island and gates passes for a tower of `range`: (range × 1.5) ×
/// (range × 1.5), the two products multiplied on the x87 stack and stored once
/// (00467001..00467018).
pub(super) fn island_keep_out(range: f32) -> f32 {
    let reach = X87::load(range) * ISLAND_KEEP_OUT;
    let squared = (reach * reach).store();
    assert!(range.is_finite(), "a range");
    assert!(squared >= 0.0, "a square");
    squared
}

/// `IsKeepOutTile` (00465508): one of `player`'s towers of the epoch (`tower`) lies within
/// `squared` of `tile`, by whole tiles.
pub(super) fn kept_out(
    world: &World<'_>,
    (player, tower): (u8, u16),
    tile: (u32, u32),
    squared: f32,
) -> bool {
    let near = tower_near(world, (player, tower), (i64::from(tile.0), i64::from(tile.1)), squared);
    assert!(!near || tower != 0, "a tower's class");
    assert!(!near || player != 0, "the world has no towers");
    near
}

/// [`kept_out`] for a tile that may lie off the grid.
pub(super) fn tower_near(
    world: &World<'_>,
    (player, tower): (u8, u16),
    (x, y): (i64, i64),
    squared: f32,
) -> bool {
    let near = world.listed_classes(player).filter(|(class, _)| *class == tower).any(|(_, u)| {
        let at = world.anchor(u);
        let (ux, uy) = (i64::from(at.0), i64::from(at.1));
        let d = (ux - x) * (ux - x) + (uy - y) * (uy - y);
        #[allow(
            clippy::cast_precision_loss,
            reason = "a small squared distance, as the original's"
        )]
        let near = d as f32 <= squared;
        near
    });
    assert!(squared >= 0.0, "a squared distance");
    assert!(player != 0, "the world has no towers");
    near
}

/// `CanPlaceBuildingOnRect` (0062e940) for a `size` square at `corner`, by `player` (the
/// computer's `+0x138`): the placement test (`crate::placement_test`) on each tile, x outer.
pub(super) fn rect_placeable(
    world: &World<'_>,
    (player, class): (u8, u16),
    corner: (u32, u32),
    size: u32,
) -> bool {
    assert!((1..=18).contains(&size), "a footprint, grown by a tile each side at most");
    let side = world.map().side();
    if corner.0 >= side || corner.1 >= side {
        return false;
    }
    let at = (i32::try_from(corner.0).expect("on the map"), i32::try_from(corner.1).expect("on"));
    let size = i32::try_from(size).expect("a footprint");
    // The area of the player's selection only refuses more tiles, and finding it asks every unit
    // whether it is selected; a search tries hundreds of tiles and most are refused without it.
    let anywhere = Placer { player: Some(player), explores: player != 0, continent: None };
    if !world.can_place_rect(&anywhere, class, at, (size, size)) {
        return false;
    }
    let placer = world.placer(Some(player), false);
    assert!(placer.player == anywhere.player, "the computer places");
    assert!(placer.explores == anywhere.explores, "the same test but for the area");
    placer.continent.is_none() || world.can_place_rect(&placer, class, at, (size, size))
}

impl super::Computers<'_> {
    /// The island pass of `FindTowerSite` (00466ed4) for a `class` tower of `size`: `None` off
    /// an island map or with no site on any town's continent.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(super) fn island_tower_site(
        &self,
        computer: &Computer,
        world: &World<'_>,
        (class, tower): (u16, u16),
    ) -> Option<(u16, u16)> {
        if !self.island_map() {
            return None;
        }
        let player = computer.player;
        let size = world.rules.classes.get(usize::from(class))?.tile_size.clamp(1, 16);
        let range = world.kind(player, class).range;
        let squared = island_keep_out(range);
        let base = (
            i32::try_from(computer.base.0).unwrap_or(i32::MAX),
            i32::try_from(computer.base.1).unwrap_or(i32::MAX),
        );
        let mut towns = [Town::default(); TOWNS_MAX];
        let mut points = [(0i32, 0i32); POINTS_MAX];
        let count = super::towns::towns_with_points(world, player, &mut towns, &mut points);
        // (the town's continent, the continent's centroid, the town) for each town with a
        // continent, in the town list's order.
        let mut pairs = [(0u16, (0i32, 0i32), 0usize); TOWNS_MAX];
        let mut listed = 0usize;
        for (t, town) in towns[..count].iter().enumerate().filter(|(_, town)| town.area != 0) {
            pairs[listed] = (town.area, continent_centroid(world, town.area), t);
            listed += 1;
        }
        crate::stl_sort::sort(&mut pairs[..listed], &|a, b| {
            squared_between(base, a.1) < squared_between(base, b.1)
        });
        for &(continent, _, t) in &pairs[..listed] {
            let town = super::towns::hull(&towns[t], &points).centroid();
            if let Some(site) =
                continent_site(world, (player, class, tower), (town, continent), (size, squared))
            {
                return Some(site);
            }
        }
        assert!(listed <= count, "a pair a town at most");
        assert!(size >= 1, "a footprint");
        None
    }
}

/// `IntPointSquaredDistance` (00409914) between two points.
fn squared_between(a: (i32, i32), b: (i32, i32)) -> i64 {
    let squared = rts_engine::points::squared(a, b);
    assert!(squared >= 0, "a square");
    assert!(squared > 0 || a == b, "zero only at the point");
    squared
}

/// The centroid of continent `area`'s hull (`EEAIContinent+0x44`): the hull over each column's
/// lowest and highest tile (`EEAIArea::AddPoint` 00411242 with `GetOnlyExtremeEdgePoints`),
/// its vertex mean ([`rts_engine::points::Hull::centroid`]).
pub(crate) fn continent_centroid(world: &World<'_>, area: u16) -> (i32, i32) {
    let Some(record) = world.continents().area(area) else { return (0, 0) };
    let (x_min, y_min, x_max, y_max) = record.bounds;
    let mut extremes = [(0i32, 0i32); 2 * COLUMNS_MAX];
    let mut count = 0usize;
    for x in x_min..=x_max.min(COLUMN_LAST) {
        let mut low_high: Option<(u16, u16)> = None;
        for y in y_min..=y_max {
            if world.area_at((u32::from(x), u32::from(y))) == area {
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
    let centroid = rts_engine::points::Hull::of(&set, &mut vertices).centroid();
    assert!(count > 0, "an area has tiles");
    assert!(count <= 2 * COLUMNS_MAX, "two a column");
    centroid
}

/// One town's part of the island pass: its continent's tile list (`EEAIContinent+0x68`, the
/// shore tiles `BuildShoreLists_004235f0` gives it, `y` ascending then `x` descending) sorted
/// nearest the town's centroid first (`StdSort_Stride8_0046935a` with `FUN_00608d31`), each
/// not kept out tried with the rings of radius 1 and 2 around it.
fn continent_site(
    world: &World<'_>,
    (player, class, tower): (u8, u16, u16),
    (town, continent): ((i32, i32), u16),
    (size, squared): (u32, f32),
) -> Option<(u16, u16)> {
    let mut tiles = crate::unload_approach::Tiles::new();
    world.tiles_of_body(continent, 0, &mut tiles);
    let count = crate::map::index(tiles.count);
    crate::stl_sort::sort(&mut tiles.tiles[..count], &|a, b| {
        squared_between(town, *a) < squared_between(town, *b)
    });
    let kind = &world.rules.classes[usize::from(class)];
    let side = i64::from(world.map().side());
    for &(x, y) in &tiles.tiles[..count] {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { continue };
        if kept_out(world, (player, tower), (x, y), squared) {
            continue;
        }
        for ring in 1..3u32 {
            for step in 0..8 * ring {
                let (dx, dy) = super::build::square_ring(ring, step);
                let (rx, ry) = (i64::from(x) + dx, i64::from(y) + dy);
                if !(0..side).contains(&rx) || !(0..side).contains(&ry) {
                    continue;
                }
                let (Ok(rx), Ok(ry)) = (u32::try_from(rx), u32::try_from(ry)) else { continue };
                let enters =
                    world.map().tile(rx, ry).is_some_and(|t| kind.passes[usize::from(t.class)]);
                if enters && rect_placeable(world, (player, class), (rx, ry), size) {
                    return Some((u16::try_from(rx).ok()?, u16::try_from(ry).ok()?));
                }
            }
        }
    }
    assert!(count <= crate::unload_approach::CANDIDATES_MAX as usize, "bounded");
    assert!(continent != 0, "a continent");
    None
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const TOWN_CENTER: u16 = 0x23;
    const TOWER: u16 = 0x2f;
    const ROSTER: Roster = Roster {
        citizen: 2,
        town_center: TOWN_CENTER,
        house: None,
        barracks: None,
        soldiers: [None; 4],
    };

    /// All land, a Town Center (0x23) at the middle and a Tower (0x2f) of range 4, one tile
    /// across.
    fn land() -> Fixture {
        let mut fixture = Fixture::sized(24);
        fixture.classes.resize(0x30, crate::classes::Class::default());
        let hall = fixture.classes[4];
        fixture.classes[usize::from(TOWN_CENTER)] = hall;
        let mut land = [true; crate::map::TILE_CLASS_COUNT];
        land[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        land[usize::from(crate::map::TILE_CLASS_SHALLOW_WATER)] = false;
        fixture.classes[usize::from(TOWER)] =
            crate::classes::Class { tile_size: 1, range: 4.0, passes: land, ..hall };
        fixture
    }

    /// The island pass (`FindTowerSite` 00466ed4): on an island map whose columns below 20 are
    /// deep water, the town's continent's list holds only its shore, so the first Tower goes
    /// beside the shore tile nearest the town's centroid ((20, 24) for a Town Center at
    /// (30, 24)), on land; a second, with the first standing, around a listed tile more than
    /// 1.5 × range (6 tiles) from it (`IsKeepOutTile` 00465508). With no water the list is
    /// empty and the pass finds nothing, as it does off an island map. Two runs agree.
    #[test]
    fn island_towers_stand_by_the_shore() {
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut runs = Vec::new();
        for _ in 0..2 {
            let mut fixture = land();
            let mut world = fixture.world(3);
            // The first think explores the whole map for a computer player
            // (`MarkAllTilesExplored`).
            (1..4).for_each(|p| world.set_sees_all(p, true));
            world.analyze_map();
            world.spawn(1, TOWN_CENTER, 30.5, 24.5, None).unwrap();
            let mut computers =
                Computers::new(&world, 1 << 1, &attributes, ROSTER, Difficulty::Medium);
            let computer = computers.computer(&world, 1);
            let none = computers.island_tower_site(&computer, &world, (TOWER, TOWER));
            assert_eq!(none, None, "not an island map");
            computers.set_map_characteristics(1);
            let none = computers.island_tower_site(&computer, &world, (TOWER, TOWER));
            assert_eq!(none, None, "no shore, no list");
            let side = world.map().side();
            for x in 0..20 {
                for y in 0..side {
                    world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
                }
            }
            world.analyze_map();
            let first = computers.island_tower_site(&computer, &world, (TOWER, TOWER));
            let first = first.expect("room by the shore");
            assert!((20..=21).contains(&first.0), "on land, beside the shore: {first:?}");
            assert!(first.1.abs_diff(24) <= 1, "level with the town: {first:?}");
            let (fx, fy) = (f32::from(first.0) + 0.5, f32::from(first.1) + 0.5);
            world.spawn(1, TOWER, fx, fy, None).unwrap();
            let tile = (u32::from(first.0), u32::from(first.1));
            assert!(super::kept_out(&world, (1, TOWER), tile, 36.0), "its own tile");
            let second = computers.island_tower_site(&computer, &world, (TOWER, TOWER));
            let second = second.expect("room for a second");
            assert!(second.0 >= 20, "on land");
            let dy = i64::from(second.1) - i64::from(first.1);
            assert!(dy * dy > 9, "along the shore, away from the first: {second:?}");
            runs.push((first, second, world.checksum()));
        }
        assert_eq!(runs[0], runs[1], "the same game twice");
    }
}
