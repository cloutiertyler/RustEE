//! The placement ghosts that test more than their footprint's tiles
//! (`UpdatePlacementGhostValidity_005f4189`, which hands three kinds of class to tests of their
//! own before the plain one of `crate::placement_test`) **[sure, read from the code and the
//! disassembly]**:
//!
//! - **A Dock or a Navy Yard** (objects 0x24 and 0x41, 005f3e48): besides every footprint tile,
//!   the ring of tiles one wide round the footprint, its corners too, must hold at least three
//!   tiles of land: on the map, and neither deep water (tile class 1), shallow water (10) nor
//!   cliff (9). The ring's side is half the footprint (005f4c8b: rounded up for an odd side,
//!   `n / 2 + 0.5` for an even one) to either side of the tile under the mouse, each edge
//!   truncated. With less land the whole footprint shows as refused. Only the ghost asks this:
//!   a Build command's `Execute` (004b3d85) tests its one tile, so it is the person's own game
//!   that keeps a dock on a shore.
//! - **The Volcano's object** (0x16e, 005f436f): the cast's own test on every footprint tile
//!   ([`crate::calamity_sites`]), no tile on the map's edge lines, and none under a calamity
//!   immunity that refuses the person (`TileInAreaEffect_00663cba`, kind 3). The plain test is
//!   not asked, so the ground may slope and trees may stand.
//! - **Unit class 0x18** (005f4064): a tile whose object is in the class's overlap set. The
//!   only class of the kind in the game's data, "Steel Mill 4", is not in the game, so the port
//!   has no such ghost.

use crate::world::World;
use rts_engine::map::{TILE_CLASS_CLIFF, TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER};

/// The Dock and the Navy Yard (`class+0x4b8`).
const SHORE_OBJECTS: [u16; 2] = [0x24, 0x41];
/// The land tiles a dock's ring must hold (005f3fed: above 2).
const LAND_TILES: u32 = 3;
/// The Volcano's object.
pub const VOLCANO_OBJECT: u16 = 0x16e;

impl World<'_> {
    /// Whether the ring round a `class` building with the mouse on `tile` touches enough land
    /// (005f3e48); true for every class but the docks.
    pub fn shore_ghost_fits(&self, class: u16, tile: (i32, i32)) -> bool {
        if !SHORE_OBJECTS.contains(&class) {
            return true;
        }
        let Some(size) = self.class(class).map(|c| c.tile_size) else { return false };
        // Twice the ring's reach: `n + 1`, for an odd side and an even one alike, and 2 for a
        // side below 2.
        let reach = i32::try_from(size.clamp(1, 16)).expect("small") + 1;
        // `_ftol` truncates toward zero, as the division does.
        let edges = |at: i32| ((2 * at - reach) / 2, (2 * at + reach) / 2);
        let ((low_x, high_x), (low_y, high_y)) = (edges(tile.0), edges(tile.1));
        let mut land = 0;
        for x in low_x..=high_x {
            for y in low_y..=high_y {
                let ring = x == low_x || x == high_x || y == low_y || y == high_y;
                land += u32::from(ring && self.dry_tile((x, y)));
            }
        }
        assert!(high_x - low_x <= reach && high_y - low_y <= reach, "a ring round the footprint");
        assert!(land <= 4 * 18, "a ring's tiles");
        land >= LAND_TILES
    }

    /// Whether `(x, y)` is a tile of the map that is neither water nor cliff.
    fn dry_tile(&self, (x, y): (i32, i32)) -> bool {
        let wet = [TILE_CLASS_DEEP_WATER, TILE_CLASS_SHALLOW_WATER, TILE_CLASS_CLIFF];
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return false };
        let land = self.map().tile(x, y).is_some_and(|t| !wet.contains(&t.class));
        assert!(!land || x < self.map().side(), "a tile of the map");
        assert!(!land || y < self.map().side(), "a tile of the map");
        land
    }

    /// Whether the Volcano's ghost is placeable for `player` with its footprint's low corner at
    /// `corner` (005f436f).
    pub fn volcano_ghost_fits(&self, player: u8, corner: (u16, u16)) -> bool {
        let Some(size) = self.class(VOLCANO_OBJECT).map(|c| c.tile_size) else { return false };
        let size = u16::try_from(size.clamp(1, 16)).expect("small");
        for x in corner.0..corner.0.saturating_add(size) {
            for y in corner.1..corner.1.saturating_add(size) {
                let fits = self.volcano_tile_fits((u32::from(x), u32::from(y)), player)
                    && !self.immune_at((x, y), player);
                if !fits {
                    return false;
                }
            }
        }
        assert!(size >= 1, "a footprint");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        true
    }
}

#[cfg(test)]
mod tests {
    //! The ghosts' own tests, on fixture worlds.
    use crate::world::tests::Fixture;

    /// A two-tile Dock on open water is refused, as is one with two tiles of land in its ring
    /// of twelve; with three it stands. Another class asks nothing of the ring.
    #[test]
    fn a_dock_wants_three_tiles_of_land_round_it() {
        // Water but for a spit of land of `length` tiles from (14, 18) along x.
        let on_shore = |length: u16, class: u16| {
            let mut fixture = Fixture::sized(16);
            let dock = crate::classes::Class { present: true, tile_size: 2, ..fixture.classes[4] };
            fixture.classes.resize(0x42, crate::classes::Class::default());
            fixture.classes[0x24] = dock;
            let mut world = fixture.world(2);
            let side = world.map().side();
            for x in 0..side {
                for y in 0..side {
                    let spit = y == 18 && (14..14 + u32::from(length)).contains(&x);
                    if world.map().tile(x, y).is_some() && !spit {
                        world.map.set_class(x, y, super::TILE_CLASS_DEEP_WATER);
                    }
                }
            }
            // The mouse on (16, 17): the footprint (15, 16) to (16, 17), the ring (14, 15) to
            // (17, 18).
            world.shore_ghost_fits(class, (16, 17))
        };
        assert!(!on_shore(0, 0x24), "open water");
        assert!(!on_shore(2, 0x24), "two tiles of land");
        assert!(on_shore(3, 0x24), "three");
        assert!(on_shore(0, 4), "another building");
    }

    /// The Volcano's ghost: refused where a footprint tile is off the map and where a unit that
    /// stays stands in it, though not for a tree.
    #[test]
    fn a_volcano_s_ghost_takes_the_cast_s_test() {
        let mut fixture = Fixture::sized(16);
        let object = usize::from(super::VOLCANO_OBJECT);
        let volcano = crate::classes::Class { present: true, tile_size: 6, ..fixture.classes[4] };
        fixture.classes.resize(object + 1, crate::classes::Class::default());
        fixture.classes[object] = volcano;
        let mut world = fixture.world(3);
        assert!(world.volcano_ghost_fits(1, (13, 13)), "open ground");
        assert!(!world.volcano_ghost_fits(1, (0, 0)), "off the map");
        let building = world.spawn(1, 4, 15.5, 15.5, None).unwrap();
        assert!(!world.volcano_ghost_fits(1, (13, 13)), "a building");
        assert!(world.unit(building).is_some(), "it stands");
        assert!(world.volcano_ghost_fits(1, (17, 13)), "open ground beside it");
    }
}
