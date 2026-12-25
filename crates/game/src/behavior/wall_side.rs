//! The side of a wall a hand-to-hand attacker stands on (`FUN_00632a8b`, `notes/combat.md`
//! 2.1.2): the melee free spot round a target that does not move (`FUN_00632cf4`) keeps only
//! the standing tiles on the attacker's side of the target's wall, so a soldier never picks a
//! spot behind the wall it hits.
//!
//! The wall is a vertical plane (`GE3DPlane::Define`, `lle` 10025ce0) through two points and a
//! third 10 above the second (`DAT_00825ad0`):
//!
//! - a gate's part (unit class 25): the positions (`+0x13c`, `+0x14c`, `+0x15c`) of the gate's
//!   part 0 (`FUN_006030ea`, the one before its chain's last) and of its chain's last
//!   (`FUN_0060310e`), both from the chain's head;
//! - a wall piece (`class+0x612`): the target's tile joined to its owner's wall of its class
//!   (`FUN_00631d51`, `crate::wall_lines`); with more than three tiles, the first and the last
//!   as floats at height 0. A shorter wall filters nothing;
//! - anything else filters nothing.
//!
//! Each listed tile (its corner as a float, height 0) stays when it lies on the same side as
//! the attacker's position: `GE3DPlane::IsPointOnOrAbovePlane` (`lle` 10025ec8), the offset
//! from the plane's first point dotted with its normal on the x87 stack, at or above 0.

use crate::physical::cross;
use crate::scalar::X87;
use crate::turrets::normalized3;
use crate::units::Unit;
use crate::wall_lines::Line;
use crate::world::World;

/// The third point's rise above the second (`DAT_00825ad0`, 10.0).
const RISE: f32 = 10.0;
/// A gate's unit class (`class+0x4b4` 0x19).
const GATE_CLASS: i32 = 25;
/// A wall must hold more tiles than this to have a side.
const WALL_TILES_MIN: u32 = 3;

/// A plane: its first point and its normal (`GE3DPlane`, `+0` and `+0xc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plane {
    point: [f32; 3],
    normal: [f32; 3],
}

impl Plane {
    /// `GE3DPlane::Define` (`lle` 10025ce0): through `a`, `b` and `c`, its normal
    /// `(b − c) × (a − b)` (`GEVector::CrossProduct` 100019d0), normalized (10001a71); each
    /// difference stored.
    pub(crate) fn define(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Plane {
        let difference =
            |p: [f32; 3], q: [f32; 3]| [0, 1, 2].map(|k| (X87::load(p[k]) - q[k]).store());
        let along = difference(a, b);
        let up = difference(b, c);
        let normal = normalized3(cross(up, along));
        assert!(normal.iter().all(|v| v.abs() <= 1.0 + 1.0e-6), "a unit normal or none");
        assert!(a.iter().all(|v| v.is_finite()), "a point of the world");
        Plane { point: a, normal }
    }

    /// `GE3DPlane::IsPointOnOrAbovePlane` (`lle` 10025ec8): `0 <= (p − a)·n`, the three
    /// products summed in order on the stack.
    pub(crate) fn on_or_above(&self, p: [f32; 3]) -> bool {
        let term = |k: usize| (X87::load(p[k]) - self.point[k]) * self.normal[k];
        let dot = term(0) + term(1) + term(2);
        assert!(p.iter().all(|v| v.is_finite()), "a point of the world");
        assert!(!dot.double().is_nan(), "finite points and normal");
        dot >= 0.0
    }
}

impl World<'_> {
    /// The wall plane `FUN_00632a8b` filters by for a hand-to-hand attacker of unit `target`,
    /// or `None` when it filters nothing.
    pub(crate) fn wall_side(&self, target: u32) -> Option<Plane> {
        let aimed = self.units()[crate::map::index(target)];
        let gate = self.class_of(&aimed).unit_class == GATE_CLASS;
        let (first, last) = if gate {
            let head = self.chain_head(target);
            let first = self.units()[crate::map::index(self.gate_part(head, 0)?)];
            let last = self.units()[crate::map::index(self.chain_last(head))];
            ([first.x, first.y, first.z], [last.x, last.y, last.z])
        } else {
            if !self.rules.catalog.in_set(crate::repair_sites::WALL_SET, aimed.class) {
                return None;
            }
            self.wall_ends(&aimed)?
        };
        let above = [last[0], last[1], (X87::load(last[2]) + RISE).store()];
        let plane = Plane::define(first, last, above);
        assert!(plane.normal[2] == 0.0, "a vertical plane");
        assert!(gate || (first[2] == 0.0 && last[2] == 0.0), "a wall's ends at height 0");
        Some(plane)
    }

    /// The first and last tiles of the wall through wall piece `piece`'s tile, as floats at
    /// height 0, when it holds more than three.
    fn wall_ends(&self, piece: &Unit) -> Option<([f32; 3], [f32; 3])> {
        let (x, y) = piece.tile();
        let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
        let mut wall = Line::EMPTY;
        self.wall_through(tile, (piece.owner, piece.class), &mut wall);
        if wall.count <= WALL_TILES_MIN {
            return None;
        }
        let tiles = wall.tiles();
        let point = |(x, y): (i32, i32)| {
            #[allow(clippy::cast_precision_loss, reason = "`fild` of a tile, exact")]
            let point = [x as f32, y as f32, 0.0];
            point
        };
        let ends = (point(tiles[0]), point(tiles[tiles.len() - 1]));
        assert!(tiles.len() > 3, "a wall with a side");
        Some(ends)
    }

    /// The listed tiles on `unit`'s side of `plane` kept, in order (`FUN_00632a8b`'s loop,
    /// each erase closing the gap): each tile's corner at height 0 against the side of the
    /// unit's position.
    pub(crate) fn keep_side(plane: &Plane, unit: &Unit, tiles: &mut super::approach::Tiles) {
        let side = plane.on_or_above([unit.x, unit.y, unit.z]);
        let before = tiles.tiles().len();
        tiles.retain(|(x, y)| {
            #[allow(clippy::cast_precision_loss, reason = "`fild` of a tile, exact")]
            let corner = [x as f32, y as f32, 0.0];
            plane.on_or_above(corner) == side
        });
        assert!(tiles.tiles().len() <= before, "only erased");
        assert!(unit.alive, "a living attacker");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall along x through (2, 5) and (9, 5): the normal is level and unit, and points on
    /// each side answer by the sign of their offset in y; a point on the plane is above it.
    #[test]
    fn a_wall_plane_splits_the_ground() {
        let plane = Plane::define([2.0, 5.0, 0.0], [9.0, 5.0, 0.0], [9.0, 5.0, 10.0]);
        assert_eq!(plane.normal[2], 0.0, "vertical");
        assert!((plane.normal[0].abs() + plane.normal[1].abs() - 1.0).abs() < 1.0e-6);
        let north = plane.on_or_above([4.0, 7.0, 0.0]);
        let south = plane.on_or_above([4.0, 3.0, 0.0]);
        assert_ne!(north, south, "the two sides differ");
        assert!(plane.on_or_above([6.0, 5.0, 3.0]), "on the plane counts as above");
        // `(b − c) × (a − b)` with `a − b = (−7, 0, 0)` and `b − c = (0, 0, −10)`:
        // `(0·0 − 0·(−10), (−7)·(−10) − 0·0, 0·0 − (−7)·0)` = `(0, 70, 0)`, so +y is above.
        assert!(north && !south, "the normal points toward +y");
    }

    /// The side test needs no particular orientation: swapping the wall's ends flips which
    /// side is above, but two points on one side still agree.
    #[test]
    fn swapped_ends_keep_sides_together() {
        let one = Plane::define([2.0, 5.0, 0.0], [9.0, 5.0, 0.0], [9.0, 5.0, 10.0]);
        let other = Plane::define([9.0, 5.0, 0.0], [2.0, 5.0, 0.0], [2.0, 5.0, 10.0]);
        for p in [[0.0, 8.0, 0.0], [20.0, 1.0, 0.0], [3.5, 4.9, 0.0]] {
            assert_ne!(one.on_or_above(p), other.on_or_above(p), "flipped");
        }
    }
}
