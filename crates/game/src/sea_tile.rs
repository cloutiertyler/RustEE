//! The tile a ship's placement ghost stands on (`EEUCNavalCitizen::LocationToTile` 00606d58,
//! the unit class's slot 2), read from the disassembly (606d58..606df9) and the engine's
//! `GE3DLine::SolveForZ` (`lle` 10025c91).
//!
//! The placement ghost (`FUN_005f4dda`, the editor's and the game's) calls its class's slot 2
//! with the ghost's point after the placeable test, giving the slot the ghost's tile
//! (`+0x284`, `+0x288`) to write; then a tile off the map leaves the ghost unplaceable. Every
//! class but the naval ones keeps the tile (slot 2 is `ret 0xc`, 0060564f). Ships, naval
//! transports, naval buildings (carriers) and fishing boats (unit classes 4, 18, 21 and 22:
//! vtables 008333e8, 008328c8, 00832da8 and 00833228, which the factory
//! `EEUnitClass_cpp_0062188d` stores) answer the tile at sea level along a line through the
//! point:
//!
//! 1. A line is copied from the static at `0x0091835c` (a point, then a direction at
//!    `0x00918368`), and its point is replaced by the ghost's point.
//! 2. `SolveForZ(0, t, hit)` meets sea level: with the direction's z not 0,
//!    `t = (0 − z) / dz` on the stack, stored, then `hit.x = x + dx · t` with the unrounded
//!    `t` and `hit.y = y + dy · t` with the stored one (10025c9f..10025cd2). With a level
//!    direction it fails and leaves `hit` at its zeros.
//! 3. Each of `hit.x`, `hit.y` is floored: `fistp` to nearest, then one less when the integer
//!    is above the value.
//!
//! The static line is the world's camera ray: the world is the static object at `0x00918300`
//! (`RTSWorld`, whose methods are called with that `this`), and its line at `+0x5c` is written
//! by `RTSWorld::SetCamera` (0053b945): the camera's position (`+0x5c..+0x64`), then its
//! forward vector, the camera transformation applied to `(0, 1, 0)`, from which it also
//! derives the camera's yaw and pitch (`+0xc4`, `+0xc8`). Its other readers are
//! `EEUCAmbient::GetTileOnRay_005fe9ee`, `EEUCSubmergedNaval::GetTileOnRay_0060864e`,
//! `EEScenarioManager::UpdateCameraPan_005a4f23` and the overview picture (004ff8d4). So a
//! naval ghost stands on the tile where the line from the ghost's point along the camera's view
//! meets sea level: under a camera looking down at a slant, a ghost on high ground is carried
//! forward along the view to the sea. This is the interface's choice, sent in the command, so
//! it never reaches the simulation; the port's ghosts do not call it yet **[gap: the app's
//! ghost needs the camera's forward vector]**.

use crate::scalar::X87;

/// The unit classes (`class+0x4b4`) whose slot 2 is this one: naval (4), naval transport
/// (18), naval building (21) and naval citizen (22).
pub const SEA_TILE_CLASSES: [i32; 4] = [4, 18, 21, 22];

/// Whether a class of `unit_class` places its ghost at sea level ([`location_to_tile`]).
pub fn places_at_sea_level(unit_class: i32) -> bool {
    let naval = SEA_TILE_CLASSES.contains(&unit_class);
    assert!(!naval || unit_class >= 4, "the naval classes");
    assert!(!naval || unit_class <= 22, "the naval classes");
    naval
}

/// `GE3DLine::SolveForZ(0)` of the line through `point` along `direction`: where it meets
/// sea level, `None` for a level line (the direction's z exactly 0, `fcom` with 0).
pub fn sea_level_hit(point: [f32; 3], direction: [f32; 3]) -> Option<[f32; 2]> {
    if direction[2] == 0.0 {
        return None;
    }
    let t = (X87::load(0.0) - point[2]) / direction[2];
    let stored = t.store();
    let x = (X87::load(direction[0]) * t + point[0]).store();
    let y = (X87::load(direction[1]) * stored + point[1]).store();
    assert!(direction[2] != 0.0, "a line that meets the level");
    assert!(point[2] != 0.0 || stored == 0.0 || stored.is_nan(), "on the level, t is 0");
    Some([x, y])
}

/// `LocationToTile` (00606d58) of a ghost at `point` with the static line's `direction`: the
/// floors of where the line meets sea level, `(0, 0)` when it does not.
pub fn location_to_tile(point: [f32; 3], direction: [f32; 3]) -> (i32, i32) {
    let [x, y] = sea_level_hit(point, direction).unwrap_or([0.0, 0.0]);
    let tile = (floor(x), floor(y));
    assert!(!x.is_finite() || x.abs() >= 2.0e9 || tile.0 as f32 <= x, "at or below x");
    assert!(!y.is_finite() || y.abs() >= 2.0e9 || tile.1 as f32 <= y, "at or below y");
    tile
}

/// `fistp` to nearest, then one less when the integer lies above the value (`fild`, `fcomp`,
/// `jbe` past the `dec`).
fn floor(value: f32) -> i32 {
    let near = crate::scalar::round_ties_even(value);
    #[allow(clippy::cast_precision_loss, reason = "fild of the integer, compared unrounded")]
    let above = f64::from(near) > f64::from(value);
    let floored = if above { near - 1 } else { near };
    assert!(floored <= near, "never above the nearest");
    assert!(near - floored <= 1, "one step at most");
    floored
}

#[cfg(test)]
mod tests {
    use super::{location_to_tile, places_at_sea_level, sea_level_hit};

    /// A point above the sea carried down a slanted line lands where `t = −z / dz` puts it, and
    /// the tile is its floor: from (10.25, 20.5, 2) along (0.5, 1, −1) the line meets the sea
    /// at (11.25, 22.5), tile (11, 22); a point already at sea level keeps its own floor.
    #[test]
    fn a_line_meets_the_sea_and_floors() {
        let direction = [0.5, 1.0, -1.0];
        assert_eq!(sea_level_hit([10.25, 20.5, 2.0], direction), Some([11.25, 22.5]));
        assert_eq!(location_to_tile([10.25, 20.5, 2.0], direction), (11, 22));
        assert_eq!(location_to_tile([7.75, 3.5, 0.0], direction), (7, 3), "on the sea");
    }

    /// Negative values floor down, not toward zero, and a whole value stays: the `fistp` to
    /// nearest with its correction.
    #[test]
    fn negatives_floor_down() {
        let down = [0.0, 0.0, -1.0];
        assert_eq!(location_to_tile([-0.5, -2.25, 0.0], down), (-1, -3));
        assert_eq!(location_to_tile([-2.0, 3.0, 0.0], down), (-2, 3), "whole values stay");
        assert_eq!(location_to_tile([2.5, 3.5, 0.0], down), (2, 3), "ties to even corrected");
    }

    /// A level line never meets the sea: `SolveForZ` fails and the zeros the slot set before
    /// stand, tile (0, 0), as a camera looking level would give every naval ghost.
    #[test]
    fn a_level_line_gives_the_origin() {
        assert_eq!(sea_level_hit([5.5, 6.5, 1.0], [1.0, 0.0, 0.0]), None);
        assert_eq!(location_to_tile([5.5, 6.5, 1.0], [0.0; 3]), (0, 0));
        assert!(places_at_sea_level(22) && places_at_sea_level(4), "fishing boats and ships");
        assert!(!places_at_sea_level(14) && !places_at_sea_level(6), "naval priests keep theirs");
    }

    /// The x takes the unrounded `t`, the y the stored one: with `t` a third, 1.74 along both
    /// axes lands at 0.58 on x (0.57999998) and one bit above on y (0.58000004).
    #[test]
    fn x_takes_the_unrounded_parameter() {
        let (point, direction) = ([0.0f32, 0.0, 1.0], [1.74f32, 1.74, -3.0]);
        let [x, y] = sea_level_hit(point, direction).unwrap();
        assert_eq!(x.to_bits(), 0x3f14_7ae1, "the stack's t");
        assert_eq!(y.to_bits(), 0x3f14_7ae2, "the stored t");
        assert_ne!(x, y, "the two roundings differ");
    }
}
