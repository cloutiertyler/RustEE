//! `CanPathToUnit_0062d696`: whether a unit can come within its range of a target, by a short
//! bounded search toward the target whose goal moves to the first node in range
//! (`notes/movement.md` 2.5.3). EnemyUnitReachable (5005) asks it.

use crate::transport::Ferry;
use crate::units::Unit;
use crate::world::World;

/// The floor of the squared range (`_DAT_00825784`, `f32` 2.0).
const RANGE_SQUARED_MIN: f32 = 2.0;
/// The search's expansion cap at most (0062d88a).
const CAP_MAX: i64 = 35;
/// The unit classes with `class+0x5d4` bit 1 (`EEUnitClass::EEUnitClass` 0061c35b): 5, 6, 13,
/// 16 and 23, and class 2 for the guard towers (`+0x61e`: objects 47 and 461 to 466) and object
/// 67. Bit 2 is the classes on water (`crate::collision::on_water`).
const GROUND_BIT_CLASSES: [i32; 5] = [5, 6, 13, 16, 23];
const GROUND_BIT_OBJECT: u16 = 67;

/// Whether a class has `class+0x5d4` bit 1, the land's.
pub(crate) fn on_land(unit_class: i32, object: u16) -> bool {
    let tower = unit_class == 2
        && (crate::repair_sites::GUARD_TOWERS.contains(&object) || object == GROUND_BIT_OBJECT);
    let land = GROUND_BIT_CLASSES.contains(&unit_class) || tower;
    assert!(!(land && crate::collision::on_water(unit_class)), "land or water");
    assert!(!(land && crate::flight::flies(unit_class)), "land or air");
    land
}

/// Whether a class has `class+0x5d4` bit 1 or bit 2, which a search must find a way for.
pub(crate) fn moves_by_path(unit_class: i32, object: u16) -> bool {
    let moves = on_land(unit_class, object) || crate::collision::on_water(unit_class);
    assert!(!moves || unit_class >= 2, "never an ambient object or class 0 or 1");
    assert!(!(moves && crate::flight::flies(unit_class)), "a flier needs no path");
    moves
}

/// The box `(x_min, y_min, x_max, y_max)` of the search: the unit's tile and the target's
/// (`FUN_004164ef`), widened by `reach` each way, low sides held at 0 and high ones at
/// `side - 1` (0062d82b..0062d873). A box with equal sides is rebuilt round the start, `cap + 1`
/// each way (`FindBoundedPath_004a189c`).
fn search_box(
    (unit, target): ((i64, i64), (i64, i64)),
    reach: i64,
    cap: i64,
    side: u32,
) -> (u32, u32, u32, u32) {
    let last = i64::from(side) - 1;
    let low = |v: i64| v.max(0);
    let high = |v: i64| v.min(last);
    let mut bounds = (
        low(unit.0.min(target.0) - reach),
        low(unit.1.min(target.1) - reach),
        high(unit.0.max(target.0) + reach),
        high(unit.1.max(target.1) + reach),
    );
    if bounds.0 == bounds.2 || bounds.1 == bounds.3 {
        let wide = cap + 1;
        bounds = (low(unit.0 - wide), low(unit.1 - wide), high(unit.0 + wide), high(unit.1 + wide));
    }
    let tile = |v: i64| u32::try_from(v).expect("held to the map");
    let made = (tile(bounds.0), tile(bounds.1), tile(bounds.2), tile(bounds.3));
    assert!(made.0 <= made.2 && made.1 <= made.3, "a box");
    assert!(made.2 < side && made.3 < side, "on the map");
    made
}

impl World<'_> {
    /// `CanPathToUnit_0062d696` for unit `index` and target `target` (indices): false for a
    /// target off the map; true for a class whose speed (`class+0x430`) is 0, or that has
    /// neither `class+0x5d4` bit 1 nor bit 2, or when the two positions lie within `R` (the
    /// square of the unit's range, stats `+0x9c`, stored as an `f32` and held to at least 2;
    /// `UnitSquaredDistance2D_00406d5e`: y then x, unrounded); false when either is held by
    /// another (`+0x1d8`). Otherwise the bounded search
    /// ([`World::bounded_reach_end`]) from the unit's tile toward the target's (for a
    /// footprint above one tile, its edge tile nearest the unit, `NearestFootprintTile_0061680d`)
    /// in [`search_box`], `r` the ceiling of the larger of `R` and the line of sight (stats
    /// `+0xa4`) and the box widened by `2r`, of a cap of twice the larger of `2r` and the
    /// tiles' integer squared distance, at most 35; the answer is whether the path's end lies
    /// within `R` of the target's tile (an `int` square against the `f32`). Returns it with that
    /// end (the out point, `(0, 0)` unless a search ran).
    pub(crate) fn can_path_to_unit(&mut self, index: u32, target: u32) -> (bool, (u32, u32)) {
        let other = self.units()[crate::map::index(target)];
        assert!(index != target, "a unit asks about another");
        let found = self.can_path_to_body(index, &other);
        assert!(found.0 || self.units()[crate::map::index(index)].id != other.id, "another");
        found
    }

    /// [`World::can_path_to_unit`] to `other` as it stands or lies, in the table or not
    /// ([`World::body_named`]).
    pub(crate) fn can_path_to_body(&mut self, index: u32, other: &Unit) -> (bool, (u32, u32)) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive && unit.id != other.id, "a living unit asks about another");
        if other.held {
            return (false, (0, 0));
        }
        let stats = self.class_of(&unit);
        let (range, sight) = (stats.range, stats.line_of_sight);
        let base = &self.rules.classes[usize::from(unit.class)];
        let (speed, unit_class, object) = (base.maximum_velocity, base.unit_class, unit.class);
        // `fld`, `fmul st(1)`, `fstp dword`: the square stored.
        let squared = range * range;
        let held = if squared >= RANGE_SQUARED_MIN { squared } else { RANGE_SQUARED_MIN };
        let still = speed == 0.0 || speed.is_nan();
        let beyond = near(&unit, other) > held;
        if still || !moves_by_path(unit_class, object) || !beyond {
            return (true, (0, 0));
        }
        if carried(&unit) || carried(other) {
            return (false, (0, 0));
        }
        let target_tile = self.target_tile(&unit, other);
        let longer = if sight > held { sight } else { held };
        let reach = 2 * i64::from(crate::scalar::ceiling(longer.clamp(0.0, 1.0e6)));
        let start = unit.tile();
        let ends = ((i64::from(start.0), i64::from(start.1)), target_tile);
        let (dx, dy) = (ends.0.0 - ends.1.0, ends.0.1 - ends.1.1);
        let cap = ((dx * dx + dy * dy).max(reach) * 2).min(CAP_MAX);
        let side = self.map().side();
        let bounds = search_box(ends, reach, cap, side);
        let goal = (
            u32::try_from(target_tile.0.clamp(0, i64::from(side) - 1)).expect("clamped"),
            u32::try_from(target_tile.1.clamp(0, i64::from(side) - 1)).expect("clamped"),
        );
        let cap = u32::try_from(cap).expect("at most 35");
        let end = self.bounded_reach_end(index, (start, goal), bounds, (cap, squared));
        let (ex, ey) = (i64::from(end.0) - target_tile.0, i64::from(end.1) - target_tile.1);
        #[allow(clippy::cast_precision_loss, reason = "`fild` of a small square, exact")]
        let apart = (ex * ex + ey * ey) as f64;
        assert!(cap >= 1, "a search expands its start");
        assert!(end.0 < side && end.1 < side, "an end on the map");
        let outside = apart > f64::from(held);
        (!outside, end)
    }

    /// The target's tile, or for a footprint above one tile its edge tile nearest the unit's
    /// (`NearestFootprintTile_0061680d`).
    fn target_tile(&self, unit: &Unit, other: &Unit) -> (i64, i64) {
        let size = self.rules.classes[usize::from(other.class)].tile_size;
        let tile = if size > 1 {
            crate::computer::targeting::nearest_footprint_tile(self, other, unit.tile())
        } else {
            let (x, y) = other.tile();
            (i64::from(x), i64::from(y))
        };
        assert!(tile.0 >= 0 && tile.1 >= 0, "on the grid");
        assert!(size >= 1 || tile == (i64::from(other.tile().0), i64::from(other.tile().1)));
        tile
    }
}

/// `UnitSquaredDistance2D_00406d5e` of `unit` from `other`: `(Δy² + Δx²)` on the stack.
pub(crate) fn near(unit: &Unit, other: &Unit) -> rts_engine::scalar::X87 {
    use rts_engine::scalar::X87;
    let (dy, dx) = (X87::load(unit.y) - other.y, X87::load(unit.x) - other.x);
    let squared = dy * dy + dx * dx;
    assert!(squared >= 0.0 || squared.double().is_nan(), "a square");
    squared
}

/// Whether `unit` is held by another (`+0x1d8`): a passenger, a garrison, a parked airplane.
pub(crate) fn carried(unit: &Unit) -> bool {
    matches!(unit.ferry, Ferry::Carried { .. })
}

#[cfg(test)]
mod tests;
