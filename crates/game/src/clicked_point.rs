//! The exact point of a click an order names (`EEMSetRallyGoal` 0x66, `EEMSetAirportCommand`
//! 0x80 and `EEMAttackGround` 0x9f, two `f32` at `+0x10` and `+0x14`) **[sure, read from the
//! code of 004be00d, 004bd8c9, 004b35b1, 0066326e and 00403cf1]**.
//!
//! The panel's aims send the ground point under the cursor as it is (`FUN_0066326e`, the
//! terrain's hit; a tile's centre only where the ray misses the ground), and `Execute` makes the
//! goal at that point (`EEUGLocation_00614ce6`, `EEUGAttackGround`), so units walk to it and
//! shells fall on it, not on the middle of its tile. A right click's rally (`IssueRightClickOrder`
//! 00403cf1) sends the centre itself.
//!
//! The port's actions name the tile. One whose message holds another point than the tile's
//! centre comes after an [`crate::command::Action::ClickPoint`] of the same player with the
//! coordinates' bits; the order takes the point when it lies on its tile ([`World::clicked`]).
//! The point lasts until the player's next or the end of the tick's commands, so it is never
//! saved or hashed: every peer runs both in one tick.

use crate::world::{PLAYER_COUNT_MAX, World};

/// Each player's clicked point, the coordinates' bits.
pub(crate) type Clicks = [Option<(u32, u32)>; PLAYER_COUNT_MAX];

pub(crate) const NONE: Clicks = [None; PLAYER_COUNT_MAX];

/// The tile of the point whose coordinates have the bits `x` and `y`; `None` for one no map
/// holds (a negative or huge coordinate, or none at all).
pub fn tile_of((x, y): (u32, u32)) -> Option<(u16, u16)> {
    let (x, y) = (f32::from_bits(x), f32::from_bits(y));
    let held = |v: f32| v.is_finite() && (0.0..65_536.0).contains(&v);
    if !held(x) || !held(y) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let tile = (x as u16, y as u16);
    assert!(f32::from(tile.0) <= x, "x within its tile");
    assert!(f32::from(tile.1) <= y, "y within its tile");
    Some(tile)
}

/// Whether a click at the point needs telling: its tile's centre is what the tile's order
/// already means.
pub fn off_centre((x, y): (u32, u32)) -> bool {
    let Some(tile) = tile_of((x, y)) else { return false };
    let centre = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
    let off = (centre.0.to_bits(), centre.1.to_bits()) != (x, y);
    assert!(centre.0 > 0.0 && centre.1 > 0.0, "a tile's centre");
    assert!(off || f32::from_bits(x) == centre.0, "the centre itself");
    off
}

impl World<'_> {
    /// Player `player` clicked at the point with the bits `x` and `y`, which its next order may
    /// name.
    pub(crate) fn order_click_point(&mut self, player: u8, (x, y): (u32, u32)) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player's slot");
        let known = tile_of((x, y)).is_some();
        self.clicks[usize::from(player)] = known.then_some((x, y));
        assert!(known || self.clicks[usize::from(player)].is_none(), "no point off every map");
    }

    /// The point `player` clicked on `tile`, when its last click was there.
    pub(crate) fn clicked(&self, player: u8, tile: (u16, u16)) -> Option<(u32, u32)> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player's slot");
        let point = self.clicks[usize::from(player)].filter(|at| tile_of(*at) == Some(tile));
        assert!(point.is_none_or(|at| tile_of(at).is_some()), "a point on a map");
        point
    }
}

#[cfg(test)]
mod tests {
    use super::{off_centre, tile_of};

    /// A point's tile is its floor; points no map holds have none, and only a point other than
    /// its tile's centre needs telling.
    #[test]
    fn a_point_lies_on_its_tile() {
        let bits = |x: f32, y: f32| (x.to_bits(), y.to_bits());
        assert_eq!(tile_of(bits(12.75, 30.0)), Some((12, 30)));
        assert_eq!(tile_of(bits(-0.25, 30.0)), None);
        assert_eq!(tile_of(bits(1.0, f32::NAN)), None);
        assert!(!off_centre(bits(12.5, 30.5)), "the centre");
        assert!(off_centre(bits(12.5, 30.25)));
        assert!(!off_centre(bits(f32::INFINITY, 1.0)), "nothing to tell");
    }
}
