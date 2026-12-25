//! An area's centre tile (`EESMArea::GetCenterTile` 005aa061), where a flare at the area goes
//! (player effect 11, `effects.rs`).
//!
//! The first time it is asked the area works its centre out and keeps it for good (`+0x54`,
//! `+0x58`, -10000 until then), so a region's centre stays where its continent or town stood
//! then:
//!
//! - **A rectangle** (kind 0): the rectangle's centre as floats (the import on `+0x34`), each
//!   made whole by `_ftol`.
//! - **A region** (kind 1): the continent record of the anchor's tile (`FUN_00412f4c` on the
//!   continent manager, `DAT_00917bc8`), its centre (`EEAIContinentManager::GetContinentCenter`
//!   00425be4: the record's `+0x44`, `+0x48`, the origin when the tile has none).
//! - **Towns** (kind 2 and above): the first town whose kept hull holds the anchor
//!   (`FUN_0040dda4`), walking the players from the last down to 1 and each one's towns from
//!   the last, gives its centre (`+0x44`, `+0x48`); with none, the anchor.

use super::Triggers;
use crate::world::World;

impl Triggers<'_> {
    /// Area `index`'s centre tile (`GetCenterTile` 005aa061), worked out once and kept.
    pub(crate) fn centre_tile(&mut self, index: u32, world: &World<'_>) -> (i32, i32) {
        let area = self.storage.areas[crate::map::index(index)];
        if let Some(kept) = area.centre {
            return kept;
        }
        let centre = match area.kind {
            0 => rectangle_centre(&area),
            1 => {
                let tile = (area.anchor_x, area.anchor_y);
                let continent = match (u32::try_from(tile.0), u32::try_from(tile.1)) {
                    (Ok(x), Ok(y)) if x < world.map().side() && y < world.map().side() => {
                        world.area_at((x, y))
                    }
                    _ => 0,
                };
                crate::computer::tower_sites::continent_centroid(world, continent)
            }
            _ => town_centre(world, (area.anchor_x, area.anchor_y)),
        };
        self.storage.areas[crate::map::index(index)].centre = Some(centre);
        assert_eq!(self.storage.areas[crate::map::index(index)].centre, Some(centre), "kept");
        assert!(area.kind != 0 || rectangle_centre(&area) == centre, "a rectangle's is fixed");
        centre
    }
}

/// A rectangle's centre, each coordinate the mean of its bounds truncated toward zero, as the
/// float centre `_ftol` makes whole.
fn rectangle_centre(area: &super::Area) -> (i32, i32) {
    let mean = |low: i32, high: i32| (i64::from(low) + i64::from(high)) / 2;
    let x = i32::try_from(mean(area.x_min, area.x_max)).expect("between the bounds");
    let y = i32::try_from(mean(area.y_min, area.y_max)).expect("between the bounds");
    assert!(x >= area.x_min.min(area.x_max) && x <= area.x_min.max(area.x_max), "inside");
    assert!(y >= area.y_min.min(area.y_max) && y <= area.y_min.max(area.y_max), "inside");
    (x, y)
}

/// The centre of the first town holding `anchor` (players from the last down to 1, towns from
/// the last), or the anchor.
fn town_centre(world: &World<'_>, anchor: (i32, i32)) -> (i32, i32) {
    for player in (1..world.player_count()).rev() {
        for t in (0..world.town_list(player).towns().len()).rev() {
            if world.town_hull_holds(player, t, anchor) {
                let centre = world.town_list(player).towns()[t].centre;
                assert!(world.town_list(player).towns()[t].vertices > 0, "a hull holds it");
                return centre;
            }
        }
    }
    assert!(world.player_count() >= 1, "the world's slot at least");
    anchor
}
