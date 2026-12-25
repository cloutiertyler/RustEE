//! The map's unit region table and the circle search over it (`notes/world.md` 3.3.2), so that
//! searches the original runs through `FindUnitsInCircle_00635f39` meet units in its order.
//!
//! **The table.** The map keeps, at `map+0x181724`, a table of cells of [`REGION_TILES`] tiles a
//! side (`FUN_005139e8(map, 3)`), stored column by column: cell `(cx, cy)` is entry
//! `rows · cx + cy`. Each cell holds a vector of units in the order they entered it. A class's
//! slot 32 (`006211ec`) appends a unit to the cell of its anchor tile (`u+0x1c`, `u+0x20`,
//! divided by 3) and slot 36 (`00622544`) erases it, keeping the others' order (a linear find,
//! then `vector::erase`). A unit without a node on the world's list (`u+8` 0) is never listed:
//! one still queued, and every simple unit (ambient objects and resources, `EEUnit`), for the
//! cell holds the complex unit at `u+0x30`, which it has not. Nor are units of objects 260 and
//! 223 that are no buildings (0046efcf, asked by `006211ec`; the buildings' 006368f4 does not
//! ask). `EEUnit::SetTile` (00616f9d), when the tile changes,
//! erases the unit from its old cell and appends it to its new one, except that a unit of
//! tile size below 2 (`class+0x58c`) staying in the same cell on the map keeps its place.
//! Moving off the map (garrisoned, carried, killed, removed) erases it.
//!
//! **The port.** As with the tile lists (`crate::contacts`), the port keeps no vectors: each
//! unit carries the stamp of its last entry, [`Unit::regioned`] (0 when not listed), and a
//! cell's vector is its units by ascending stamp. The stamps are saved; each cell's units are
//! also chained in that order (`crate::region_cells`), derived from the stamps, so a search
//! walks only the cells it covers.
//!
//! **The search** (`FUN_0063a57f` through `FUN_00635f39`): the tile rectangle
//! `floor(x − r) ..= ceil(x + r)` by `floor(y − r) ..= ceil(y + r)`, its corners divided by 3
//! (truncating), cells with x outer and y inner, and each cell's vector from its last entry to
//! its first; a unit is kept when its anchor tile is in the rectangle and its position's
//! squared distance (`GE2DPoint::DistanceToSquared`, unrounded) is at most `r²` stored as a
//! float. Callers then walk the list as the original does, often backwards.

use crate::units::Unit;
use crate::world::World;
use rts_engine::scalar::X87;

/// Tiles along a side of a region cell (`FUN_005139e8(map, 3)`, `EEMap` 0x181724).
pub const REGION_TILES: i32 = 3;
/// The most units a search hands back **[port: the original's vector grows]**. A soldier's or
/// a computer player's search met as many as 1,288 units in the games players saved, and a
/// search that stops short loses the units of its last cells.
pub(crate) const FOUND_MAX: usize = 4096;

const _: () = assert!(REGION_TILES > 1, "cells hold several tiles");

/// The tile numbered `tile` (`y · 512 + x`, `crate::contacts::anchor`) as `(x, y)`.
fn tile_xy(tile: u32) -> (i32, i32) {
    assert!(tile < 512 * 512, "a tile of the largest map");
    let xy = (i32::try_from(tile % 512).expect("small"), i32::try_from(tile / 512).expect("small"));
    assert!(xy.0 >= 0 && xy.1 >= 0, "tiles count up from the corner");
    xy
}

/// `floor` and `ceil` as `FUN_00635f39` takes them: the value rounded to nearest, then
/// stepped once toward the side asked for. The subtraction and addition are exact in double.
#[allow(clippy::cast_possible_truncation, reason = "positions on a map under 512 tiles")]
fn bounds(at: f32, radius: f32) -> (i32, i32) {
    let low = f64::from(at) - f64::from(radius);
    let high = f64::from(at) + f64::from(radius);
    let mut floor = X87::load_double(low).round();
    if low < f64::from(floor) {
        floor -= 1;
    }
    let mut ceil = X87::load_double(high).round();
    if f64::from(ceil) < high {
        ceil += 1;
    }
    assert!(floor <= ceil, "low before high");
    assert!(f64::from(floor) <= low && f64::from(ceil) >= high, "the rectangle holds the circle");
    (floor, ceil)
}

/// The objects slot 32 leaves out of the table (`006211ec`, through 0046efcf).
const UNLISTED_OBJECTS: [u16; 2] = [0x104, 0xdf];

/// Whether units of `class`, object `object`, enter the region table once in the world: only
/// complex ones, and none of [`UNLISTED_OBJECTS`] but a building.
pub(crate) fn enters(class: &crate::classes::Class, object: u16) -> bool {
    let complex = crate::units::is_complex(class, object);
    let building = crate::units::is_building(class);
    assert!(!building || complex, "every building is complex");
    let enters = complex && (building || !UNLISTED_OBJECTS.contains(&object));
    assert!(complex || !enters, "a simple unit is in no cell");
    enters
}

impl World<'_> {
    /// Unit `index`'s region entry after a change of tile from `before` (a tile number, or
    /// `crate::contacts::END` off the map) to its hot record's (`EEUnit::SetTile` 00616f9d):
    /// none for a unit the table leaves out ([`enters`]), erased off the map, kept when a unit
    /// of tile size below 2 stays in its cell, else appended to its new cell with the next
    /// stamp.
    pub(crate) fn region_moved(&mut self, index: u32, before: u32) {
        let after = self.hot[crate::map::index(index)].tile;
        let end = crate::contacts::END;
        let unit = &self.units[crate::map::index(index)];
        let stamp = unit.regioned;
        let class = &self.rules.classes[usize::from(unit.class)];
        let (small, listed) = (class.tile_size < 2, enters(class, unit.class));
        let same_cell = before != end && after != end && {
            let ((bx, by), (ax, ay)) = (tile_xy(before), tile_xy(after));
            bx / REGION_TILES == ax / REGION_TILES && by / REGION_TILES == ay / REGION_TILES
        };
        if after == end || !listed {
            self.units[crate::map::index(index)].regioned = 0;
        } else if !(small && same_cell && unit.regioned != 0) {
            self.contacts.regions += 1;
            self.units[crate::map::index(index)].regioned = self.contacts.regions;
        }
        self.region_chain_moved(index, stamp);
        let regioned = self.units[crate::map::index(index)].regioned;
        assert!((after != end && listed) || regioned == 0, "off the map or left out: no stamp");
        assert!(regioned <= self.contacts.regions, "a stamp given");
    }

    /// The units `FindUnitsInCircle_00635f39` lists for the circle of radius `radius` about
    /// `centre`, in its order (the module's notes), written to `found`; returns how many. Dead
    /// units still listed are included: callers test what they need.
    pub(crate) fn units_in_circle(
        &self,
        centre: (f32, f32),
        radius: f32,
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        assert!(radius >= 0.0 && radius.is_finite(), "a radius");
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a centre");
        let ((left, right), (bottom, top)) = (bounds(centre.0, radius), bounds(centre.1, radius));
        let squared = X87::load(radius * radius);
        let mut wide = false;
        let mut keep = |_, unit: &Unit, (x, y): (i32, i32)| {
            let inside = (left..=right).contains(&x) && (bottom..=top).contains(&y);
            let (dx, dy) = (X87::load(unit.x) - centre.0, X87::load(unit.y) - centre.1);
            let kept = inside && dx * dx + dy * dy <= squared;
            wide |= kept && self.rules.classes[usize::from(unit.class)].tile_size > 1;
            kept
        };
        let mut count = self.region_listed((left, right), (bottom, top), &mut keep, found);
        // `FindUnitsInCircle` passes 1 as `FUN_0063a57f`'s fourth argument, so a unit wider
        // than a tile taken sorts the list by unit id and drops the duplicates a building
        // listed in each cell of its footprint makes (its slot 32, 006368f4).
        if wide {
            count = sort_by_id(self.units, &mut found[..count]);
        }
        assert!(count <= FOUND_MAX, "a bounded search");
        assert!(found[..count].iter().all(|i| self.units[crate::map::index(*i)].regioned != 0));
        count
    }

    /// The units `QueryUnitsInSquare_0046996e` lists for the tiles `low ..= high` (inclusive
    /// on both axes), in its order, written to `found`; returns how many. As the circle
    /// search, without the distance test: cells x outer, y inner, each from its last entry
    /// back, a unit kept when its anchor tile lies in the tiles. When one of them is wider than
    /// a tile, the original then sorts the list by unit id and drops duplicates
    /// (`VectorSortUniqueErase_00411bd1`, [`sort_by_id`]).
    pub(crate) fn units_in_square(
        &self,
        low: (i32, i32),
        high: (i32, i32),
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        assert!(low.0 <= high.0 && low.1 <= high.1, "low before high");
        assert!(high.0 - low.0 <= 64 && high.1 - low.1 <= 64, "a bounded square");
        self.units_in_box((low.0, high.0), (low.1, high.1), &mut |_, _| true, found)
    }

    /// [`World::units_in_square`] with the units replaced this tick too, for a search whose reader
    /// asks no hit points: the kill leaves a unit in its cells until the tick's end
    /// ([`World::replaced_still_filed`]). Each entry is a slot, or for one replaced the table's
    /// count and its place among those; [`World::filed_unit`] reads either.
    pub(crate) fn filed_in_square(
        &self,
        low: (i32, i32),
        high: (i32, i32),
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        let mut count = self.units_in_square(low, high, found);
        let alive = count;
        for (place, (_, (x, y), _)) in (0u32..).zip(self.replaced_still_filed()) {
            let inside = (low.0..=high.0).contains(&x) && (low.1..=high.1).contains(&y);
            if inside {
                let entry = self.unit_count + place;
                crate::room::push("units a search found", found, &mut count, entry);
            }
        }
        if count > alive {
            let wide = |at: &u32| {
                let unit = self.filed_unit(*at).0;
                self.rules.classes[usize::from(unit.class)].tile_size > 1
            };
            // One wider than a tile sorts them all by id; else cells x outer and y inner, each
            // from its last entry back.
            if found[..count].iter().any(wide) {
                found[..count].sort_unstable_by_key(|at| self.filed_unit(*at).0.id);
            } else {
                found[..count].sort_unstable_by_key(|at| {
                    let (unit, (x, y)) = self.filed_unit(*at);
                    (x / REGION_TILES, y / REGION_TILES, core::cmp::Reverse(unit.regioned))
                });
            }
        }
        assert!(count <= FOUND_MAX, "a bounded search");
        assert!(alive <= count, "those replaced as well");
        count
    }

    /// The unit an entry of [`World::filed_in_square`] stands for, and its anchor tile.
    pub(crate) fn filed_unit(&self, entry: u32) -> (Unit, (i32, i32)) {
        if let Some(place) = entry.checked_sub(self.unit_count) {
            let mut filed = self.replaced_still_filed();
            let (unit, tile, _) = filed.nth(crate::map::index(place)).expect("one listed");
            assert!(!unit.alive, "replaced");
            return (unit, tile);
        }
        let unit = self.units[crate::map::index(entry)];
        let (x, y) = self.anchor(&unit);
        let small = |value: u32| i32::try_from(value).expect("a tile");
        assert!(unit.regioned != 0, "in a cell");
        (unit, (small(x), small(y)))
    }

    /// The units `QueryUnitsAroundPoint_00636262` lists around `point` within `radius`, in
    /// its order, written to `found`; returns how many. See [`around_point_tiles`] for the
    /// tiles; no distance test follows, so the query is a square.
    pub(crate) fn units_around_point(
        &self,
        point: (f32, f32),
        radius: f32,
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        assert!(radius.is_finite(), "a radius");
        let Some((low, high)) = around_point_tiles(point, radius) else { return 0 };
        // A radius of 0 at a tile's edge leaves the square empty: the query's loops run none.
        if high.0 < low.0 {
            return 0;
        }
        let count = self.units_in_square(low, high, found);
        assert!(count <= FOUND_MAX, "a bounded search");
        assert!(low.0 <= high.0 && low.1 <= high.1, "a square");
        count
    }
}

/// The tiles `QueryUnitsAroundPoint_00636262` hands `QueryUnitsInSquare_0046996e`, as
/// `(low, high)` corners, inclusive: with `t` the point's tile (each coordinate rounded to
/// nearest, then stepped down when above it) and `r` the radius rounded to nearest (ties to
/// even, `fistp`), `t − r ..= t + r` when the point lies strictly inside the middle half of its
/// tile on both axes (`DAT_00825450` 0.25 and `DAT_008257b0` 0.75, the fractions stored as
/// floats), else `t − r ..= t + r − 1`. A negative `r` lists nothing (`None`).
pub(crate) fn around_point_tiles(
    point: (f32, f32),
    radius: f32,
) -> Option<((i32, i32), (i32, i32))> {
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    assert!(radius.is_finite(), "a radius");
    let floor = |value: f32| {
        let mut whole = X87::load(value).round();
        if X87::load_double(f64::from(whole)) > X87::load(value) {
            whole -= 1;
        }
        whole
    };
    let tile = (floor(point.0), floor(point.1));
    let fraction_x = (X87::load(point.0) - X87::load_double(f64::from(tile.0))).store();
    let fraction_y = (X87::load(point.1) - X87::load_double(f64::from(tile.1))).store();
    let reach = X87::load(radius).round();
    let middle = |fraction: f32| fraction > AROUND_MIDDLE_LOW && fraction < AROUND_MIDDLE_HIGH;
    let high = if middle(fraction_x) && middle(fraction_y) { reach } else { reach - 1 };
    if reach < 0 {
        return None;
    }
    assert!(high >= reach - 1 && high <= reach, "one less at most");
    Some(((tile.0 - reach, tile.1 - reach), (tile.0 + high, tile.1 + high)))
}

/// The point's band inside its tile that widens [`around_point_tiles`] by one tile on the high
/// side (`DAT_00825450`, `DAT_008257b0`, read from the user's `Empire Earth.exe`).
const AROUND_MIDDLE_LOW: f32 = 0.25;
const AROUND_MIDDLE_HIGH: f32 = 0.75;
const _: () = assert!(AROUND_MIDDLE_LOW < AROUND_MIDDLE_HIGH, "a band");

/// Puts the units a search listed, some wider than a tile, in the original's order, each once
/// (`VectorSortUniqueErase_00411bd1`): by unit id (`+0x24`), lowest first, unsigned. Its sort
/// compares that field in each of its parts (0047f666 and 00613f77 the insertion sort, 0047f772
/// the partition's median), never the units' addresses. Returns how many are left.
pub(crate) fn sort_by_id(units: &[Unit], found: &mut [u32]) -> usize {
    let id = |index: u32| units[crate::map::index(index)].id;
    found.sort_unstable_by_key(|index| id(*index));
    let mut kept = 0usize;
    for at in 0..found.len() {
        if kept == 0 || found[kept - 1] != found[at] {
            found[kept] = found[at];
            kept += 1;
        }
    }
    assert!(kept <= found.len(), "repeats dropped");
    assert!(found[..kept].windows(2).all(|w| id(w[0]) <= id(w[1])), "by id");
    kept
}

impl World<'_> {
    /// The units `FUN_0063a1ac` lists for the tile box `x.0 ..= x.1` by `y.0 ..= y.1` that
    /// `accept` takes (its filter's slot 1), in its order: the box's corners divided by 3,
    /// cells x outer and y inner, each from its last entry back to its first, a unit tested
    /// when its anchor tile lies in the box. When a unit wider than a tile was taken, the list
    /// is sorted by unit id and deduplicated (`VectorSortUniqueErase_00411bd1`, [`sort_by_id`],
    /// asked for by every caller the port has).
    /// `accept` must be pure: the port tests before it orders.
    pub(crate) fn units_in_box(
        &self,
        x: (i32, i32),
        y: (i32, i32),
        accept: &mut dyn FnMut(u32, &Unit) -> bool,
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        self.units_in_box_listed(x, y, accept, found, true)
    }

    /// [`World::units_in_box`], sorted when a wide unit was taken only with `unique` (the
    /// searches' fourth argument; `FUN_0049fd8e`'s herd callers pass 0, so the table's order
    /// stands).
    pub(crate) fn units_in_box_listed(
        &self,
        x: (i32, i32),
        y: (i32, i32),
        accept: &mut dyn FnMut(u32, &Unit) -> bool,
        found: &mut [u32; FOUND_MAX],
        unique: bool,
    ) -> usize {
        assert!(x.0 <= x.1 && y.0 <= y.1, "a box");
        let mut wide = false;
        let mut keep = |index, unit: &Unit, (tx, ty): (i32, i32)| {
            let inside = (x.0..=x.1).contains(&tx) && (y.0..=y.1).contains(&ty);
            let kept = inside && accept(index, unit);
            wide |= kept && self.rules.classes[usize::from(unit.class)].tile_size > 1;
            kept
        };
        let mut count = self.region_listed(x, y, &mut keep, found);
        if wide && unique {
            count = sort_by_id(self.units, &mut found[..count]);
        }
        assert!(count <= FOUND_MAX, "a bounded search");
        assert!(found[..count].iter().all(|i| self.units[crate::map::index(*i)].regioned != 0));
        count
    }
}

impl World<'_> {
    /// Whether `accept` takes any unit the region cells holding the tiles `low ..= high` list
    /// (`SortUniqueUnitsInRect` 00469440 through 0046a644: the corners divided by 3, truncating,
    /// the low cell held at 0). Unlike the searches above it asks nothing of a unit's own tile:
    /// every unit of every cell is listed, a building in each cell its footprint touches though
    /// its anchor lies outside them all, and a dead unit until it is deleted.
    pub(crate) fn any_in_region_cells(
        &self,
        low: (i32, i32),
        high: (i32, i32),
        accept: impl Fn(&Unit) -> bool,
    ) -> bool {
        assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
        let last = crate::region_cells::SIDE_CELLS - 1;
        let span =
            |low: i32, high: i32| (low / REGION_TILES).max(0)..=(high / REGION_TILES).min(last);
        for cell_x in span(low.0, high.0) {
            for cell_y in span(low.1, high.1) {
                let cell = crate::region_cells::Cells::at(cell_x, cell_y).expect("clamped");
                let mut at = self.region_cells.first(cell);
                for _ in 0..self.unit_count {
                    if at == crate::region_cells::NONE {
                        break;
                    }
                    let slot = self.region_cells.slot(at);
                    if accept(&self.units[crate::map::index(slot)]) {
                        return true;
                    }
                    at = self.region_cells.next(at);
                }
                assert!(at == crate::region_cells::NONE, "a unit once a cell");
            }
        }
        // One replaced this tick is dead in its cells still, its new unit in none.
        let touches = |from: i32, over: i32, (low, high): (i32, i32)| {
            from / REGION_TILES <= high / REGION_TILES
                && (from + over) / REGION_TILES >= (low / REGION_TILES).max(0)
        };
        self.replaced_still_filed().any(|(unit, (x, y), over)| {
            touches(x, over, (low.0, high.0)) && touches(y, over, (low.1, high.1)) && accept(&unit)
        })
    }

    /// The units of the region cells holding the tiles `x.0 ..= x.1` by `y.0 ..= y.1` (the
    /// corners divided by 3, truncating) that `keep` keeps, in the searches' order: cells x
    /// outer and y inner, each from its last entry back to its first (`crate::region_cells`),
    /// written to `found`; returns how many. `keep` sees each unit's slot, the unit and its
    /// anchor tile, and must be pure: the port tests a cell's units first to last, then turns
    /// the cell's kept units round. The game stops past [`FOUND_MAX`], for the original's vector
    /// grows.
    fn region_listed(
        &self,
        x: (i32, i32),
        y: (i32, i32),
        keep: &mut Keep<'_>,
        found: &mut [u32; FOUND_MAX],
    ) -> usize {
        assert!(x.0 <= x.1 && y.0 <= y.1, "a box");
        let mut count = 0usize;
        if x.1 < 0 || y.1 < 0 {
            return 0;
        }
        let ((x0, x1), (y0, y1)) = (cell_span(x), cell_span(y));
        for cell_x in x0..=x1 {
            for cell_y in y0..=y1 {
                let cell = crate::region_cells::Cells::at(cell_x, cell_y).expect("clamped");
                let start = count;
                let mut at = self.region_cells.first(cell);
                for _ in 0..self.unit_count {
                    if at == crate::region_cells::NONE {
                        break;
                    }
                    // A wide building is taken from its anchor's cell alone: the repeats the
                    // original lists from its other cells it then drops (`sort_by_id`).
                    if self.region_cells.slot(at) != at {
                        at = self.region_cells.next(at);
                        continue;
                    }
                    // A chained unit stands on a tile of the map (`World::check_region_cells`).
                    let tile = self.hot[crate::map::index(at)].tile;
                    #[allow(clippy::cast_possible_wrap, reason = "a tile under 512 · 512")]
                    let tile = ((tile % 512) as i32, (tile / 512) as i32);
                    if keep(at, &self.units[crate::map::index(at)], tile) {
                        crate::room::push("units a search found", found, &mut count, at);
                    }
                    at = self.region_cells.next(at);
                }
                found[start..count].reverse();
            }
        }
        assert!(count <= FOUND_MAX, "a bounded search");
        count
    }
}

/// A search's test of a unit: its slot, the unit and its anchor tile.
type Keep<'a> = dyn FnMut(u32, &Unit, (i32, i32)) -> bool + 'a;

/// The region cells holding the tiles `low ..= high` along one axis, clamped to the largest
/// map's cells (no unit stands on a tile off it); `high` is not negative.
fn cell_span((low, high): (i32, i32)) -> (i32, i32) {
    assert!(high >= 0 && low <= high, "a span reaching the map");
    let last = crate::region_cells::SIDE_CELLS - 1;
    let span = ((low.max(0) / REGION_TILES).min(last), (high / REGION_TILES).min(last));
    assert!(span.0 <= span.1, "low before high");
    span
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bounds round to nearest and then step outward, as `FUN_00635f39` does.
    #[test]
    fn bounds_floor_and_ceil() {
        assert_eq!(bounds(10.5, 0.78), (9, 12));
        assert_eq!(bounds(10.0, 1.0), (9, 11));
        assert_eq!(bounds(0.25, 0.5), (-1, 1));
    }

    /// `QueryUnitsAroundPoint_00636262`'s square widens on the high side only for a point
    /// strictly inside the middle half of its tile on both axes; the radius rounds to nearest
    /// with ties to even, and a negative one lists nothing.
    #[test]
    fn the_square_around_a_point_follows_its_place_in_the_tile() {
        assert_eq!(around_point_tiles((5.5, 5.5), 2.0), Some(((3, 3), (7, 7))));
        assert_eq!(around_point_tiles((5.0, 5.5), 2.0), Some(((3, 3), (6, 6))));
        assert_eq!(around_point_tiles((5.5, 5.75), 2.0), Some(((3, 3), (6, 6))));
        assert_eq!(around_point_tiles((5.3, 5.7), 2.0), Some(((3, 3), (7, 7))));
        assert_eq!(around_point_tiles((5.5, 5.5), 2.5), Some(((3, 3), (7, 7))));
        assert_eq!(around_point_tiles((5.5, 5.5), 3.5), Some(((1, 1), (9, 9))));
        assert_eq!(around_point_tiles((5.5, 5.5), 0.0), Some(((5, 5), (5, 5))));
        assert_eq!(around_point_tiles((5.0, 5.0), 0.0), Some(((5, 5), (4, 4))));
        assert_eq!(around_point_tiles((5.5, 5.5), -1.0), None);
    }

    /// The circle search sorts as the square does once a unit wider than a tile is met
    /// (`FUN_0063a57f`'s fourth argument is 1 from `FindUnitsInCircle_00635f39`): by unit id,
    /// lowest first; without it the table's order stands.
    #[test]
    fn a_wide_unit_orders_the_circle_by_id() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        (fixture.classes[3].unit_class, fixture.classes[4].unit_class) = (1, 13);
        let mut world = fixture.world(16);
        let fighter = world.spawn(1, 1, 4.5, 4.5, Some(1)).expect("room");
        let tree = world.spawn(0, 3, 5.5, 4.5, Some(1)).expect("room");
        let center = world.spawn(1, 4, 7.5, 7.5, Some(1)).expect("room");
        let other = world.spawn(1, 1, 4.5, 5.5, Some(1)).expect("room");
        let slot = |id: u32| world.index_of(id).expect("a unit");
        assert_eq!(world.units[crate::map::index(slot(tree))].regioned, 0, "a tree in no cell");
        assert!(world.rules.classes[4].tile_size > 1, "the center is wide");
        let mut ids = [other, center, fighter];
        ids.sort_unstable();
        let by_id = ids.map(slot);
        let mut found = [0u32; FOUND_MAX];
        let count = world.units_in_circle((6.0, 6.0), 4.0, &mut found);
        assert_eq!(found[..count], by_id);
        let count = world.units_in_circle((4.5, 4.5), 1.5, &mut found);
        assert_eq!(found[..count], [slot(other), slot(fighter)]);
    }

    /// The table takes complex units alone (006211ec and 006368f4 test `u+8`): no ambient object
    /// (rubble, which stopped missiles until 2026-12-21) and no resource; nor the two objects
    /// 0046efcf names, object 223 being complex though its class be ambient, but for a building.
    #[test]
    fn only_complex_units_enter_the_table() {
        let fixture = crate::world::tests::Fixture::sized(8);
        let class = |unit_class| crate::classes::Class { unit_class, ..fixture.classes[1] };
        assert!(!enters(&class(0), 361) && !enters(&class(1), 12), "rubble and a tree");
        assert!(enters(&class(5), 147) && enters(&class(2), 37), "a soldier and a building");
        assert!(!enters(&class(5), 0x104) && !enters(&class(0), 0xdf), "the objects left out");
        assert!(enters(&class(2), 0x104), "a building is not asked");
    }

    /// Units met in one cell come newest entry first; a unit moving within its cell keeps its
    /// place, one moving to another cell and back comes first; cells go x outer, y inner.
    #[test]
    fn the_search_follows_the_region_table() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        let mut world = fixture.world(16);
        let a = world.spawn(1, 1, 10.5, 10.5, Some(1)).expect("room");
        let b = world.spawn(1, 1, 10.2, 10.6, Some(1)).expect("room");
        let c = world.spawn(1, 1, 9.5, 10.5, Some(1)).expect("room");
        let slot = |world: &World<'_>, id: u32| world.index_of(id).expect("a unit");
        let (a, b, c) = (slot(&world, a), slot(&world, b), slot(&world, c));
        let mut found = [0u32; FOUND_MAX];
        let count = world.units_in_circle((10.0, 10.5), 1.0, &mut found);
        // Cell (3, 3) holds tiles 9 to 11: a, b and c in that order of entry, met newest first.
        assert_eq!(found[..count], [c, b, a]);
        // `a` moves within its cell and keeps its place; `b` leaves the cell and comes back.
        world.units[crate::map::index(a)].x = 11.5;
        world.moved(a);
        world.units[crate::map::index(a)].x = 10.5;
        world.moved(a);
        world.units[crate::map::index(b)].x = 12.2;
        world.moved(b);
        world.units[crate::map::index(b)].x = 10.2;
        world.moved(b);
        let count = world.units_in_circle((10.0, 10.5), 1.0, &mut found);
        assert_eq!(found[..count], [b, c, a]);
        // A unit in the cell to the left, (2, 3), is met before them all.
        let d = world.spawn(1, 1, 8.6, 10.5, Some(1)).expect("room");
        let d = slot(&world, d);
        let count = world.units_in_circle((10.0, 10.5), 1.5, &mut found);
        assert_eq!(found[..count], [d, b, c, a]);
    }

    /// Once a unit wider than a tile is listed, the square's list follows the original's sort
    /// by unit id (00411bd1, its comparison at 0047f689 to 0047f68f); the tree is never listed.
    #[test]
    fn a_wide_unit_orders_the_square_by_id() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        // The town center, three tiles wide, is complex; the tree is simple.
        (fixture.classes[3].unit_class, fixture.classes[4].unit_class) = (1, 13);
        let mut world = fixture.world(16);
        let fighter = world.spawn(1, 1, 4.5, 4.5, Some(1)).expect("room");
        let tree = world.spawn(0, 3, 5.5, 4.5, Some(1)).expect("room");
        let center = world.spawn(1, 4, 7.5, 7.5, Some(1)).expect("room");
        let other = world.spawn(1, 1, 4.5, 5.5, Some(1)).expect("room");
        let slot = |id: u32| world.index_of(id).expect("a unit");
        assert_eq!(world.units[crate::map::index(slot(tree))].regioned, 0, "a tree in no cell");
        let mut ids = [other, center, fighter];
        ids.sort_unstable();
        let by_id = ids.map(slot);
        let mut found = [0u32; FOUND_MAX];
        let count = world.units_in_square((3, 3), (9, 9), &mut found);
        assert_eq!(found[..count], by_id);
        // Without the wide unit the region table's order stands: cell (1, 1), newest first.
        let count = world.units_in_square((3, 3), (6, 6), &mut found);
        assert_eq!(found[..count], [slot(other), slot(fighter)]);
    }
}
