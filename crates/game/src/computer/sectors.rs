//! The continent manager's sectors and sub-sectors as the computer players read them
//! (`EEAIContinentManager`, 00917bc8; `notes/computer_players.md` 5.2.6).
//!
//! The map is cut into square sectors whose side depends on the map's height (built at
//! 0042436c..004243e9: 7, 10, 12, 15, 19 or 21 tiles; 7 again from 221 tiles, as read). The
//! sub-sector at a tile (`GetSubsectorAtTile_0042c52f`) is the path sub-sector the game cut it
//! into (`crate::subsectors`), 0 off the map or where no area lies.

use crate::world::World;

/// The widest sector (21 tiles) and the tiles one holds.
pub const SECTOR_SIDE_MAX: u32 = 21;
const SECTOR_TILES_MAX: usize = (SECTOR_SIDE_MAX * SECTOR_SIDE_MAX) as usize;
const _: () = assert!(SECTOR_TILES_MAX == 441, "21 squared");

/// The sector side for a map of `height` (00424391..004243e9): below 43 tiles 7, below 59 10,
/// below 76 12, below 106 15, below 161 19, below 221 21, and 7 from 221 on (the last branch
/// leaves the initial 7) **[sure]**. The height is the diamond's own (`map+0x1816f4`, read at
/// 0042439a), half the grid's side on a square map; the sectors then cover the whole grid
/// (`FUN_0042e485` divides `+0x1816fc`).
pub fn sector_side(height: u32) -> u32 {
    let sector = match height {
        0..43 => 7,
        43..59 => 10,
        59..76 => 12,
        76..106 => 15,
        106..161 => 19,
        161..221 => 21,
        _ => 7,
    };
    assert!(sector <= SECTOR_SIDE_MAX, "within the widest");
    assert!(sector >= 7, "at least seven");
    sector
}

/// The sector holding `tile` (`FUN_00425fd4`): its column and row, `None` off the grid.
pub fn sector_of(world: &World<'_>, (x, y): (u16, u16)) -> Option<(u32, u32)> {
    let side = world.map().side();
    let sector = sector_side(world.map().dimensions().1);
    let (x, y) = (u32::from(x), u32::from(y));
    let found = (x < side && y < side).then_some((x / sector, y / sector));
    assert!(found.is_none_or(|(c, r)| c * sector < side && r * sector < side), "on the grid");
    assert!(sector > 0, "a sector side");
    found
}

/// The sub-sector of `tile` (`GetSubsectorAtTile_0042c52f`): the path sub-sector's serial, 0
/// off the map or where no area lies. The graph is built before the first tick's computers.
pub fn sub_sector(world: &World<'_>, tile: (u16, u16)) -> u32 {
    let (x, y) = (u32::from(tile.0), u32::from(tile.1));
    let side = world.map().side();
    let serial = if x < side && y < side { world.sub_sector_at((x, y)) } else { 0 };
    assert!(serial == 0 || world.area_at((x, y)) != 0, "a sub-sector lies in an area");
    assert!(x < side || serial == 0, "off the grid, none");
    u32::from(serial)
}

#[cfg(test)]
mod tests {
    use rts_engine::map::TILE_CLASS_DEEP_WATER;

    /// The sector sides as read for each band of map sizes, 7 again past 220.
    #[test]
    fn sector_sides_follow_the_map_size() {
        let sides = [(42, 7), (43, 10), (58, 10), (59, 12), (75, 12), (76, 15), (105, 15)];
        for (side, sector) in sides.into_iter().chain([(106, 19), (160, 19), (161, 21)]) {
            assert_eq!(super::sector_side(side), sector, "{side}");
        }
        assert_eq!(super::sector_side(220), 21);
        assert_eq!(super::sector_side(221), 7, "the last branch keeps the initial 7");
    }

    /// On a 32 by 32 map (a grid of 64) split by a column of deep water at x = 30: tiles on one side share a
    /// sub-sector only within a sector and the water has its own.
    #[test]
    fn sub_sectors_split_at_water() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        fixture.players = 2;
        let mut world = fixture.world(1);
        for y in 0..64 {
            if world.map().tile(30, y).is_some() {
                assert!(world.map_mut().set_class(30, y, TILE_CLASS_DEEP_WATER));
            }
        }
        world.analyze_map();
        world.ensure_sub_sectors();
        let side = super::sector_side(world.map().dimensions().1);
        assert_eq!(world.map().dimensions().1, 32, "a 32 by 32 map on a grid of 64");
        assert_eq!(side, 7, "by the map's height, not the grid's side");
        let a = super::sub_sector(&world, (23, 29));
        assert_ne!(a, 0, "land");
        assert_eq!(a, super::sub_sector(&world, (26, 33)), "one sector, one set");
        assert_ne!(a, super::sub_sector(&world, (20, 29)), "the next sector");
        let water = super::sub_sector(&world, (30, 29));
        assert!(water != 0 && water != a, "the water's own");
    }
}
