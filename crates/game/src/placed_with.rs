//! What stands round a building while it is being placed, for the view **[sure, read from the
//! code]**: the ghosts `ShowPlacementGhost_005f4608` makes after the building's own, where
//! `UpdatePlacementGhosts_005f4dda` puts them each frame.
//!
//! - An Airport (object 0x42) has three runway pieces (`DAT_00941c60`, object 0xf0): piece `k`
//!   stands `k` times its class's size from the Airport's tile along the layout its runway
//!   would take there (`FacingTowardMapCentre_00600e64` of the footprint's corner: 0 +y, 1 −y,
//!   2 +x, 3 −x), and the Airport itself turns to it (0, π, −π/2, π/2; the pieces are not
//!   turned). One of the four that may not stand where it is clears the placeable flag
//!   (`+0x330`) of them all, so the click places nothing.
//! - A granary (objects 0x34 and 0x2ba) has the farms of its squares (`DAT_00941948`, the Farm,
//!   0x2a): `max(size, 3)² − 1` of them on `EEGetSlotTile`'s tiles round its tile
//!   (`EEGhostUnit::SetFarmSlotTile` 005f4d1c), which show where farms may go. Each has its own
//!   flag; none counts for the granary.
//!
//! Tiles here are the cursor's, as the original's ghosts keep them (`+0x284`): the building
//! stands centred on it, its footprint's corner half its size below. Nothing in the simulation
//! reads this.

use crate::runway_ground::AIRPORT;
use crate::runway_pieces::{RUNWAY_PIECE, RUNWAY_PIECES};
use crate::units::{FARM, GRANARIES};
use crate::world::World;

/// The most ghosts a building brings: a granary's eight farms.
pub const GHOSTS_MAX: usize = 8;

/// A building's ghosts besides its own: the class they all are, the tile each is centred on
/// (it may lie off the map), how many, and whether the building needs them all placeable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beside {
    pub class: u16,
    pub tiles: [(i32, i32); GHOSTS_MAX],
    pub count: u32,
    pub needed: bool,
}

impl World<'_> {
    /// The ghosts shown besides that of a building of `class` centred on `tile`, and the yaw
    /// its own takes; none besides for any other class than an Airport or a granary.
    pub fn placed_with(&self, class: u16, (x, y): (u16, u16)) -> (Option<Beside>, f32) {
        use core::f32::consts::{FRAC_PI_2, PI};
        let side = self.map.side();
        let size = |class: u16| self.class(class).map_or(1, |c| c.tile_size.clamp(1, 16));
        let mut beside =
            Beside { class: FARM, tiles: [(0, 0); GHOSTS_MAX], count: 0, needed: false };
        let at = (i32::from(x), i32::from(y));
        let mut yaw = 0.0;
        if class == AIRPORT {
            let half = size(class) / 2;
            let corner = (u32::from(x).saturating_sub(half), u32::from(y).saturating_sub(half));
            let layout = crate::behavior::airports::runway_layout(side, corner);
            let (step, turned) =
                [((0, 1), 0.0), ((0, -1), PI), ((1, 0), -FRAC_PI_2), ((-1, 0), FRAC_PI_2)]
                    [usize::from(layout)];
            let along = i32::try_from(size(RUNWAY_PIECE)).expect("at most 16");
            (beside.class, beside.count, beside.needed) = (RUNWAY_PIECE, RUNWAY_PIECES, true);
            for (tile, k) in
                beside.tiles.iter_mut().zip(1..=i32::try_from(RUNWAY_PIECES).expect("three"))
            {
                *tile = (at.0 + step.0 * along * k, at.1 + step.1 * along * k);
            }
            yaw = turned;
        } else if GRANARIES.contains(&class) {
            beside.count = u32::try_from(GHOSTS_MAX).expect("eight");
            for (tile, off) in beside.tiles.iter_mut().zip(crate::behavior::farms::FARM_SQUARES) {
                *tile = (at.0 + off.0, at.1 + off.1);
            }
        }
        let found = (beside.count > 0 && self.class(beside.class).is_some()).then_some(beside);
        assert!(u32::from(x) < side.max(1) || found.is_none_or(|b| b.count > 0), "a tile");
        assert!(found.is_none_or(|b| crate::map::index(b.count) <= GHOSTS_MAX), "bounded");
        (found, yaw)
    }
}

#[cfg(test)]
mod tests {
    use super::{AIRPORT, FARM, GRANARIES, RUNWAY_PIECE};
    use crate::world::tests::Fixture;

    /// On a 24-tile map an Airport of two tiles at (9, 13) runs +x, where the one made in play
    /// lays its pieces: three ghosts two tiles apart, needed, the Airport a quarter turn back. A
    /// granary has its eight farm squares; a town center nothing.
    #[test]
    fn airports_bring_their_runway_and_granaries_their_farms() {
        let mut fixture = Fixture::sized(12);
        fixture.classes.resize(usize::from(RUNWAY_PIECE) + 1, fixture.classes[4]);
        for class in [AIRPORT, RUNWAY_PIECE] {
            fixture.classes[usize::from(class)].tile_size = 2;
        }
        let world = fixture.world(3);
        let (beside, yaw) = world.placed_with(AIRPORT, (9, 13));
        let beside = beside.expect("a runway");
        assert_eq!((beside.class, beside.count, beside.needed), (RUNWAY_PIECE, 3, true));
        assert_eq!(beside.tiles[..3], [(11, 13), (13, 13), (15, 13)]);
        assert!((yaw + core::f32::consts::FRAC_PI_2).abs() < 1e-6, "turned to +x");
        let (beside, yaw) = world.placed_with(GRANARIES[0], (9, 13));
        let beside = beside.expect("farms");
        assert_eq!((beside.class, beside.count, beside.needed), (FARM, 8, false));
        assert_eq!((beside.tiles[0], beside.tiles[7]), ((7, 15), (11, 11)));
        assert!(yaw == 0.0);
        assert_eq!(world.placed_with(4, (9, 13)), (None, 0.0));
    }
}
