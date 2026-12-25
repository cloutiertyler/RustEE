//! Ships' path smoothing (`FUN_006291a0`, `notes/movement.md` 2.5.2): the class path hook of
//! ships and naval transports (`EEUCNaval`, `EEUCNavalTransport` slot 3, 006072cc), which drops
//! waypoints of a full search's path in open water.
//!
//! The original walks the path from the goal (its vector's first point) toward the start,
//! keeping the goal and the start. Each point between is kept when it is among the first four,
//! when four in a row were dropped before it, or, for a ship whose head goal attacks a unit
//! (type 2), when it lies more than the ship's range (stats `+0x9c`) of points from the start's
//! end. Otherwise its tile's cell of the unit region table (`crate::regions`, three tiles a
//! side) must be empty or off the table, and the four cells two tiles away diagonally empty and
//! on it; a point that fails is kept. One that passes is dropped at once when nothing was
//! dropped since the last kept point and it shares that point's row or column. Else the tiles
//! between the last kept point and it (`RasterizeTileLine` without the ends, thin, from the
//! second listed) must each be passable to the ship (`IsTilePassableForUnit_0062c7c8`), and, for
//! each of them and then for the point itself, the two tiles beside the last kept point one
//! octant either side of the direction to it (`AngleToOctant_0062f451`, `EETurnDirection`,
//! `OffsetPointInDirection_00632f42`) too; any that is not keeps the point, and otherwise it is
//! dropped.
//!
//! A quirk, kept: a point kept without the cell test (the first four, the attack's) makes the
//! last kept point the last one the cell test looked at, which is the map's corner `(0, 0)`
//! before any was looked at.

use crate::behavior::Target;
use crate::behavior::flee::{octant_toward, offset_in_octant, turn_octant};
use crate::regions::REGION_TILES;
use crate::world::World;

/// Points from the goal kept whatever the water around them.
const FIRST_KEPT: u32 = 4;
/// Points dropped in a row, past which the next is kept.
const DROPPED_MAX: u32 = 3;
/// How far the four cells tested beside a point's lie, in tiles each way.
const BESIDE: i32 = 2;
/// The most tiles a line between two points of one path lists.
const LINE_TILES_MAX: usize = rts_engine::tile_line::tiles_max(512) as usize;

const _: () = assert!(FIRST_KEPT == 4 && DROPPED_MAX == 3, "the original's constants");

impl World<'_> {
    /// `FUN_006291a0` on unit `index`'s delivered path `tiles` (start first) and their `points`, in
    /// place; returns how many it keeps, at the front.
    pub(crate) fn smooth_ship_path(
        &self,
        index: u32,
        tiles: &mut [(u32, u32)],
        points: &mut [[f32; 3]],
    ) -> usize {
        let count = tiles.len();
        assert!(points.len() >= count, "a point for each tile");
        if count == 0 {
            return 0;
        }
        let unit = self.units()[crate::map::index(index)];
        let range = self.kind(unit.owner, unit.class).range;
        let attacking = matches!(unit.goal.target, Target::Unit { .. });
        // The original's order: the goal first.
        let point = |at: usize| {
            let (x, y) = tiles[count - 1 - at];
            (i32::try_from(x).expect("a tile"), i32::try_from(y).expect("a tile"))
        };
        let mut kept = [false; crate::paths::PATH_TILES];
        assert!(count <= kept.len(), "a delivered path fits");
        let length = u32::try_from(count).expect("a delivered path fits");
        kept[0] = true;
        kept[count - 1] = true;
        let mut last = point(0);
        let mut looked = (0, 0);
        let (mut dropped, mut pending) = (0u32, false);
        for (at, slot) in kept.iter_mut().enumerate().take(count.saturating_sub(1)).skip(1) {
            let place = u32::try_from(at).expect("a short path");
            let early = place <= FIRST_KEPT
                || dropped > DROPPED_MAX
                || (attacking && f64::from(length) - f64::from(range) > f64::from(place));
            let keep = if early {
                true
            } else {
                looked = point(at);
                self.keeps_in_water(index, last, looked, pending)
            };
            if keep {
                *slot = true;
                (dropped, pending, last) = (0, false, looked);
            } else {
                dropped += 1;
                pending = true;
            }
        }
        // Back to the start first, keeping the kept.
        let mut written = 0;
        for at in (0..count).rev() {
            if kept[at] {
                (tiles[written], points[written]) = (tiles[count - 1 - at], points[count - 1 - at]);
                written += 1;
            }
        }
        assert!(written >= count.min(2), "the goal and the start stay");
        assert!(written <= count, "smoothing only drops");
        written
    }

    /// Whether the point `to` stays (the cell and line tests), `pending` when points were
    /// dropped since the last kept, `from`.
    fn keeps_in_water(&self, index: u32, from: (i32, i32), to: (i32, i32), pending: bool) -> bool {
        let cell = |x: i32, y: i32| self.region_cell_empty(x / REGION_TILES, y / REGION_TILES);
        let open = cell(to.0, to.1) != Some(false)
            && [(-BESIDE, -BESIDE), (BESIDE, -BESIDE), (BESIDE, BESIDE), (-BESIDE, BESIDE)]
                .iter()
                .all(|(dx, dy)| cell(to.0 + dx, to.1 + dy) == Some(true));
        if !open {
            return true;
        }
        if !pending && (to.0 == from.0 || to.1 == from.1) {
            return false;
        }
        let unit = &self.units()[crate::map::index(index)];
        let passable = |(x, y): (i32, i32)| {
            u32::try_from(x)
                .ok()
                .zip(u32::try_from(y).ok())
                .is_some_and(|t| self.may_stand(unit, t))
        };
        let beside_blocked = |toward: (i32, i32)| {
            let octant = octant_toward(from, toward);
            !passable(offset_in_octant(from, turn_octant(octant, 1, true), 1))
                || !passable(offset_in_octant(from, turn_octant(octant, 1, false), 1))
        };
        if pending {
            let mut line = [(0i32, 0i32); LINE_TILES_MAX];
            let listed = rts_engine::tile_line::tile_line(from, to, false, true, &mut line);
            for &tile in line.iter().take(crate::map::index(listed)).skip(1) {
                if !passable(tile) || beside_blocked(tile) {
                    return true;
                }
            }
        }
        beside_blocked(to)
    }

    /// Whether region cell `(cx, cy)` lists no unit (`GridCellAt_Stride16_00414c3e`, its vector
    /// empty); `None` off the table, which has `ceil(side / 3)` cells a side.
    pub(crate) fn region_cell_empty(&self, cx: i32, cy: i32) -> Option<bool> {
        let side = i32::try_from(self.map().side()).expect("a map side");
        let cells = (side + REGION_TILES - 1) / REGION_TILES;
        if !(0..cells).contains(&cx) || !(0..cells).contains(&cy) {
            return None;
        }
        // The cell's own chain (`crate::region_cells`) holds exactly its listed units (stamp
        // given, on the map), a wide building in each cell it touches.
        let cell = crate::region_cells::Cells::at(cx, cy).expect("a cell of the largest map");
        // One replaced this tick is dead in its cells still, its new unit in none.
        let touches = |from: i32, over: i32, cell: i32| {
            (from / REGION_TILES..=(from + over) / REGION_TILES).contains(&cell)
        };
        let listed = self.region_cells.first(cell) != crate::region_cells::NONE
            || self
                .replaced_still_filed()
                .any(|(_, (x, y), over)| touches(x, over, cx) && touches(y, over, cy));
        assert!(cells > 0, "a table of cells");
        assert!(cx < cells && cy < cells);
        Some(!listed)
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A region cell holds a unit replaced this tick until the tick's deletions, and the new one
    /// from its end, so the cell is never found empty in between.
    #[test]
    fn a_unit_replaced_this_tick_is_in_its_region_cell() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = 4;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[1];
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 10.5, 13.5, None).unwrap();
        assert_eq!(world.region_cell_empty(3, 4), Some(false), "it stands there");
        world.added.ticking = true;
        world.convert_units(1, 1, 5);
        assert!(world.index_of(id).is_none(), "rebuilt under a new id");
        assert_eq!(world.region_cell_empty(3, 4), Some(false), "the old one, dead");
        assert_eq!(world.region_cell_empty(4, 4), Some(true), "no other cell");
        world.flush_additions();
        assert_eq!(world.region_cell_empty(3, 4), Some(false), "the new one");
    }

    /// A ship (unit class 4) on an open sea, given a straight path of 17 tiles along a row from
    /// its own tile: from the goal, the first five points after it stay (the fifth because the
    /// stale last point, the corner, has no water beside it), the next four go (along the row,
    /// then with a clear way), the tenth stays after four dropped, and so on; the start stays.
    /// A path delivered without the full search's flag is kept whole.
    #[test]
    fn a_ship_drops_waypoints_in_open_water_as_the_original_does() {
        let mut fixture = Fixture::sized(16);
        let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
        let ship = &mut fixture.classes[1];
        ship.unit_class = 4;
        ship.passes = [false; crate::map::TILE_CLASS_COUNT];
        ship.passes[deep] = true;
        let mut world = fixture.world(2);
        for x in 0..32 {
            for y in 0..32 {
                if world.map().tile(x, y).is_some() {
                    assert!(world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER));
                }
            }
        }
        world.analyze_map();
        let id = world.spawn(1, 1, 8.5, 16.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let path: [(u32, u32); 17] =
            core::array::from_fn(|at| (8 + u32::try_from(at).unwrap(), 16));
        let mut tiles = path;
        let kept = world.smooth_ship_path(index, &mut tiles, &mut [[0.0; 3]; 17]);
        let expected = [8, 9, 14, 19, 20, 21, 22, 23, 24].map(|x| (x, 16));
        assert_eq!(tiles[..kept], expected);
        let mut whole = path;
        assert_eq!(
            world.class_path_hook(index, &mut whole, &mut [[0.0; 3]; 64], false),
            17,
            "no flag, no smoothing"
        );
        assert_eq!(whole, path);
        let mut hooked = path;
        assert_eq!(
            world.class_path_hook(index, &mut hooked, &mut [[0.0; 3]; 64], true),
            kept,
            "the hook smooths"
        );
    }
}
