//! What a calamity's `Begin` records as it starts (`notes/calamities.md` 4.3, 4.4): the height
//! `+0x64`, which only the hurricane and the volcano set.
//!
//! - **The hurricane** (`EECCHurricane::Begin` 004aad1c) stores its second graphic's radius
//!   (the graphic's `+0x18`, `dbgfxeffects` 0x7c): the storm is made that high
//!   (`SpawnStormUnit_004aad83` hands it as the made unit's height), and a cast from a unit draws
//!   its first graphic from the caster to the point lifted by it.
//! - **The volcano** (`EECCVolcano::Begin` 004ad79f) draws its rising graphic half a tile left
//!   of the point and a tile and a half below it, and stores the highest ground around that
//!   graphic's point (`HighestTerrainHeight_004ad80e`) plus the graphic's radius.
//!
//! The other kinds' `Begin` leave `+0x64` at the 0 `Reset` gave it.

use crate::calamity::{Calamity, Class, KIND_HURRICANE, KIND_VOLCANO};
use crate::world::World;

/// How far the volcano's ground search reaches from its point's tile: `HighestTerrainHeight`
/// takes 4, or 3 when the constant `DAT_008282cc` is below 4.0; it is 3.5 in the user's
/// `Empire Earth.exe`, so always 3.
const GROUND_REACH: i32 = 3;
/// The volcano's rising graphic stands this far left of and below its point (`DAT_00824ad0`
/// 0.5, `DAT_00827584` 1.5).
const RISING_OFFSET: (f32, f32) = (0.5, 1.5);

/// `ROUND` of `value` stepped down when above it: the floor, as the original takes it.
fn floor(value: f32) -> i32 {
    let rounded = rts_engine::scalar::round_ties_even(value.clamp(-1.0e6, 1.0e6));
    #[allow(clippy::cast_precision_loss, reason = "map coordinates, exact in f32")]
    let floor = if value < rounded as f32 { rounded - 1 } else { rounded };
    #[allow(clippy::cast_precision_loss, reason = "map coordinates, exact in f32")]
    let below = floor as f32 <= value.clamp(-1.0e6, 1.0e6);
    assert!(below, "the floor is not above");
    floor
}

impl World<'_> {
    /// `calamity` after its class's `Begin` has recorded its height (`+0x64`): the hurricane's
    /// second graphic's radius, the volcano's highest ground plus its first graphic's radius,
    /// summed in `f32` (`fadd` of two floats, stored); any other kind's unchanged.
    pub(crate) fn begin(&self, mut calamity: Calamity, class: &Class) -> Calamity {
        assert!(class.begin_height.is_finite(), "a graphic's radius");
        calamity.height = match class.kind {
            KIND_HURRICANE => class.begin_height,
            KIND_VOLCANO => {
                let at = (calamity.x - RISING_OFFSET.0, calamity.y - RISING_OFFSET.1);
                self.highest_ground(at) + class.begin_height
            }
            _ => calamity.height,
        };
        assert!(calamity.height.is_finite(), "a height");
        calamity
    }

    /// The highest vertex around `(x, y)` (`HighestTerrainHeight_004ad80e`): for each tile from
    /// three columns before the point's tile to two after it, and from three rows after it down
    /// to two before, the heights of its four corners, the greatest kept (`<=`, so a tie takes
    /// the later); `-f32::MAX` with none. The original reads its terrain rows
    /// unchecked; the port skips vertices off the grid **[port]**, which a volcano's placement
    /// (`crate::calamity_sites`) keeps away from.
    pub(crate) fn highest_ground(&self, (x, y): (f32, f32)) -> f32 {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let (column, row) = (floor(x), floor(y));
        let mut highest = -f32::MAX;
        for tile_y in (row - GROUND_REACH + 1..=row + GROUND_REACH).rev() {
            for tile_x in column - GROUND_REACH..column + GROUND_REACH {
                let corners =
                    [(tile_x, tile_y + 1), (tile_x + 1, tile_y + 1), (tile_x + 1, tile_y)];
                for (vertex_x, vertex_y) in corners.into_iter().chain([(tile_x, tile_y)]) {
                    let (Ok(vertex_x), Ok(vertex_y)) =
                        (u32::try_from(vertex_x), u32::try_from(vertex_y))
                    else {
                        continue;
                    };
                    let Some(height) = self.map.vertex_height(vertex_x, vertex_y) else {
                        continue;
                    };
                    if highest <= height {
                        highest = height;
                    }
                }
            }
        }
        assert!(!highest.is_nan(), "a height or the least float");
        assert!(highest >= -f32::MAX, "never below the start");
        highest
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// The volcano's ground search takes the greatest corner of the tiles three left to two
    /// right and three above to two below the point's tile: a raised vertex just inside the
    /// reach is found, one just outside is not, and the floor of a negative coordinate steps
    /// down.
    #[test]
    fn the_volcano_finds_the_highest_ground_around_it() {
        assert_eq!(super::floor(2.5), 2, "a half rounds to even, already the floor");
        assert_eq!(super::floor(3.5), 3, "a half rounds up to 4, stepped down");
        assert_eq!(super::floor(-0.5), -1, "below zero steps down");
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(1);
        let side = world.map.side();
        assert!(side > 20, "a map with room");
        assert_eq!(world.highest_ground((10.2, 10.7)), 0.0, "a flat map");
        // Vertices 7..=13 across and 8..=14 down are in reach of tile (10, 10).
        let row = side + 1;
        world.map.restore_height(14 * row + 13, 5.0);
        assert_eq!(world.highest_ground((10.2, 10.7)), 5.0, "the far corner is in reach");
        world.map.restore_height(14 * row + 13, 0.0);
        world.map.restore_height(15 * row + 10, 9.0);
        world.map.restore_height(10 * row + 14, 9.0);
        world.map.restore_height(7 * row + 10, 9.0);
        assert_eq!(world.highest_ground((10.2, 10.7)), 0.0, "past the reach on three sides");
        world.map.restore_height(8 * row + 7, 2.0);
        assert_eq!(world.highest_ground((10.2, 10.7)), 2.0, "the near corner is in reach");
    }
}
