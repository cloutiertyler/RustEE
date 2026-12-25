//! A sub-group's cluster point (`EECPAttackSubGroup::GetUnitsClusterPoint`, slot 10, 0045a065):
//! the mean of the tiles its members stand on, which a unit pulling back (state 105's entry,
//! `PullBack` 00462981) walks towards (`notes/computer_players.md` 5.2.4).
//!
//! The members are walked from the last to the first; each stands where its container stands
//! (`+0x1d8`: a carried unit at its transport's tile), and one whose tile is off the map
//! (`+0x1c` = -10000) is skipped. `FindCalamityClusterPoint_00409065` then sums `x ÷ n` over the
//! list from its back, so from the first member on, storing each sum as an `f32`, and truncates
//! both sums (`_ftol`, 0053ba92). With its flag set it would snap the mean to the nearest listed
//! tile; slot 10's only caller here passes 0, so it never does. With nobody listed the answer is
//! (0, 0), as the original's locals start.

use super::groups::{MEMBERS_MAX, SubGroup, standing_tile};
use crate::scalar::X87;
use crate::world::World;

/// The truncated mean of the members' tiles, (0, 0) with none on the map.
pub(super) fn cluster_point(world: &World<'_>, sub: &SubGroup) -> (u16, u16) {
    let mut tiles = [(0u16, 0u16); MEMBERS_MAX];
    let mut listed = 0usize;
    // Pushed from the last member to the first, as 0045a065 walks them.
    for member in sub.members.iter().rev() {
        let Some(unit) = world.unit(member.id) else { continue };
        let holder = match unit.ferry {
            crate::transport::Ferry::Carried { transport } => world.unit(transport),
            _ => None,
        };
        let stands = holder.unwrap_or(unit);
        if stands.held {
            continue;
        }
        tiles[listed] = standing_tile(world, unit);
        listed += 1;
    }
    if listed == 0 {
        return (0, 0);
    }
    let point = mean(&tiles[..listed]);
    assert!(listed <= sub.members.len(), "members only");
    let side = world.map().side();
    assert!(u32::from(point.0) < side && u32::from(point.1) < side, "on the map");
    point
}

/// `FindCalamityClusterPoint_00409065` with its flag clear: `x ÷ n` added from the list's back
/// to its front, each sum stored, then truncated toward zero.
fn mean(tiles: &[(u16, u16)]) -> (u16, u16) {
    assert!(!tiles.is_empty(), "tiles to average");
    assert!(tiles.len() <= MEMBERS_MAX, "a bounded list");
    let count = f32::from(u16::try_from(tiles.len()).expect("a bounded list"));
    let (mut x, mut y) = (0.0f32, 0.0f32);
    for (tile_x, tile_y) in tiles.iter().rev() {
        x = (X87::load(f32::from(*tile_x)) / count + x).store();
        y = (X87::load(f32::from(*tile_y)) / count + y).store();
    }
    let (x, y) = (X87::load(x).truncate(), X87::load(y).truncate());
    // A mean of tiles lies within their range, so it fits as they do.
    let point = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
    let high = tiles.iter().fold((0u16, 0u16), |h, t| (h.0.max(t.0), h.1.max(t.1)));
    assert!(point.0 <= high.0 && point.1 <= high.1, "within the tiles");
    point
}

#[cfg(test)]
mod tests {
    use super::mean;

    /// The mean is the stored running sum of `x ÷ n`, truncated, not the exact mean rounded:
    /// three tiles at 1, 1 and 2 sum to 1.3333334, which truncates to 1, and ten tiles at 7
    /// sum in `f32` to 6.9999995 (each 0.7 stored), which truncates to 6, as the original's
    /// `_ftol` of its stored sums gives.
    #[test]
    fn truncates_the_stored_sum() {
        assert_eq!(mean(&[(1, 5), (1, 5), (2, 5)]), (1, 5));
        let tens = [(7u16, 7u16); 10];
        let expected = {
            let mut sum = 0.0f32;
            for _ in 0..10 {
                sum += 7.0f32 / 10.0;
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a test")]
            let truncated = sum as u16;
            truncated
        };
        assert_eq!(mean(&tens), (expected, expected));
    }

    /// The order of the sums: from the list's back (the first member, as 0045a065 pushes the
    /// last first) to its front. One tile alone is its own mean.
    #[test]
    fn one_tile_is_its_own_mean() {
        assert_eq!(mean(&[(41, 17)]), (41, 17));
        assert_eq!(mean(&[(0, 0), (10, 20)]), (5, 10));
    }
}
