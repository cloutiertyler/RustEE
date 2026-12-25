//! The path areas (`EEAIPathArea`, 0x88 bytes; `notes/movement.md` 2.1.5): the continent
//! manager's records of the connected tiles of one area, path kind and key, which the
//! sub-sectors point to (`EEAIPathSubSector+0x4e`), which carry the water and land groups, and
//! which the sector upkeep keeps one tile at a time.
//!
//! **Made** with the sub-sectors (`FUN_004240d3`, from `FUN_00427d42`): the scan runs `x` from
//! the last column down and, in each, `y` from the last row down; a tile of an area with no path
//! area seeds a flood of its classification (`EEAIAStarPathAreaGoal::AcceptTile_0041b9c9`, the
//! port's code in `crate::subsectors`), with the corner rule for every kind but cliffs, forest,
//! the edge, buildings, walls and gates. `CreatePathArea_0041b470` gives each the next id (the
//! goal's `+0x90`, from 1; the manager keeps the next at `+0x10c`), its area (`+0x78`), kind
//! (`+0x7c`), its tiles (a point set, counted at `+0x1c`) and, for a building, the unit
//! standing there (`+0x80`, else -1).
//!
//! **Asked** (`EEAIContinentManager::GetRegionAtPoint_00425f16`): the path area of a tile's
//! sub-sector, unless the sub-sector is being cut again (`+0x5c`) or has none; then the one
//! whose point set holds the tile, found through the continent's list while the upkeep moves
//! tiles (`+0x100` = 2, `FUN_0042186b`) and through the sector's list otherwise
//! (`FUN_0042e63f`). Both lists hold every path area with tiles there, so the port keeps the
//! point sets as a label on each tile (`Tile::path_area`) and reads it instead.
//!
//! **Kept** (`FUN_00426abd`, from the sector upkeep `FUN_004278c3`): a tile the recut found in
//! a path area of another kind than its new sub-sector's moves to a path area of its kind
//! now standing (`FUN_00422934`): joining the neighbours' path areas of that kind and area
//! (merging them into the largest), or one alone, or a new one, whose groups come from its
//! neighbours (`FUN_00425219`). A path area left with no tile is freed, its id kept for reuse,
//! and the sub-sectors pointing to it point to where its tile went.
//!
//! Like the sub-sectors these are derived: neither saved nor hashed, and built afresh on a load.

use crate::subsectors::{kind, tile_index};
use crate::world::World;

/// Path area records a world holds, ids `1..PATH_AREAS_MAX`, past which the game stops: each
/// holds one sub-sector at least, so as many as there are of those.
pub const PATH_AREAS_MAX: usize = crate::subsectors::SUB_SECTORS_MAX;
/// The key of a path area that is no building's (`FUN_0041c4c4` sets `+0x80` to -1).
pub const NO_KEY: i32 = -1;
/// The eight neighbours in the order the upkeep lists them (`FUN_00426abd`, `FUN_00425219`):
/// the column to the west from north to south, then the tile's own column, then the east's.
const LISTED: [(i32, i32); 8] =
    [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)];
/// The groups' modes (`FUN_00425219`'s first argument): ships' water, and land.
pub(crate) const WATER_GROUPS: u8 = 1;
pub(crate) const LAND_GROUPS: u8 = 2;
/// Deep and shallow water's tile classes.
const DEEP: u8 = crate::map::TILE_CLASS_DEEP_WATER;
const SHALLOW: u8 = 10;

const _: () = assert!(PATH_AREAS_MAX <= u16::MAX as usize + 1, "ids are 16 bits");

/// One path area: its area (`+0x78`), kind (`+0x7c`), key (`+0x80`, the building's slot for
/// kind 12, else [`NO_KEY`]), its water and land groups (`+0x84`, `+0x86`), its tiles (the
/// point set's count) and the box they lie in (port-only, to find them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathArea {
    pub area: u16,
    pub kind: u8,
    pub key: i32,
    pub groups: (u16, u16),
    pub tiles: u32,
    /// The box of every tile it has held, as its point set's array spans them: it never
    /// shrinks.
    pub(crate) bounds: (u16, u16, u16, u16),
    live: bool,
}

impl Default for PathArea {
    fn default() -> PathArea {
        PathArea {
            area: 0,
            kind: 0,
            key: NO_KEY,
            groups: (0, 0),
            tiles: 0,
            bounds: (u16::MAX, u16::MAX, 0, 0),
            live: false,
        }
    }
}

impl PathArea {
    pub fn live(&self) -> bool {
        assert!(self.live || self.tiles == 0, "a freed path area has no tiles");
        assert!(!self.live || self.kind != 0, "a live one has a kind");
        self.live
    }

    /// The group of `mode`.
    pub fn group(&self, mode: u8) -> u16 {
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "a group mode");
        if mode == WATER_GROUPS { self.groups.0 } else { self.groups.1 }
    }

    fn widen(&mut self, (x, y): (u16, u16)) {
        self.bounds = (
            self.bounds.0.min(x),
            self.bounds.1.min(y),
            self.bounds.2.max(x),
            self.bounds.3.max(y),
        );
        assert!(self.bounds.0 <= self.bounds.2 && self.bounds.1 <= self.bounds.3);
    }
}

/// The path areas by id (the manager's table `+0x80`), the next id (`+0x10c`) and the freed
/// ids waiting for reuse (`+0xd0`, the last freed taken first, `FUN_00425ece`).
#[derive(Debug, PartialEq, Eq)]
pub struct PathAreas {
    records: [PathArea; PATH_AREAS_MAX],
    next: u16,
    free: [u16; PATH_AREAS_MAX],
    free_count: u16,
}

impl PathAreas {
    /// One more record than it holds, for `crate::world::fields`' tests.
    #[cfg(test)]
    pub(crate) fn mark_one(&mut self) {
        let _ = self.take();
    }

    /// What decides later play (`crate::world::fields`): the records up to the last id given,
    /// and the freed ids in the order they are taken.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let PathAreas { records, next, free, free_count } = self;
        let used = &records[..usize::from(*next)];
        let freed = &free[..usize::from(*free_count)];
        assert!(*next > 0, "id 0 is none");
        assert!(freed.len() < records.len(), "ids of the table");
        (used, freed)
    }

    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: PathAreas = PathAreas {
        records: [PathArea {
            area: 0,
            kind: 0,
            key: NO_KEY,
            groups: (0, 0),
            tiles: 0,
            bounds: (u16::MAX, u16::MAX, 0, 0),
            live: false,
        }; PATH_AREAS_MAX],
        next: 1,
        free: [0; PATH_AREAS_MAX],
        free_count: 0,
    };

    /// The live path area `id`.
    pub fn get(&self, id: u16) -> Option<&PathArea> {
        let found = self.records.get(usize::from(id)).filter(|r| id != 0 && r.live);
        assert!(found.is_none_or(|r| r.tiles > 0), "a live path area has tiles");
        found
    }

    /// The next id the counter gives (`+0x10c`).
    pub fn next(&self) -> u16 {
        assert!(self.next >= 1, "ids start at 1");
        self.next
    }

    pub(crate) fn clear(&mut self) {
        let used = usize::from(self.next).min(PATH_AREAS_MAX);
        self.records[..used].fill(PathArea::default());
        self.next = 1;
        self.free_count = 0;
        assert!(self.records.iter().all(|r| !r.live), "cleared");
    }

    /// An id for a new path area (`FUN_00425ece`): the last freed, else the counter's.
    fn take(&mut self) -> u16 {
        let id = if self.free_count > 0 {
            self.free_count -= 1;
            self.free[usize::from(self.free_count)]
        } else {
            crate::room::place("path areas", usize::from(self.next), PATH_AREAS_MAX);
            self.next += 1;
            self.next - 1
        };
        assert!(!self.records[usize::from(id)].live, "a free record");
        assert!(id != 0, "ids start at 1");
        id
    }

    /// Sets the group of `mode` of the live path area `id`.
    pub(crate) fn set_group(&mut self, id: u16, mode: u8, number: u16) {
        let record = &mut self.records[usize::from(id)];
        assert!(record.live, "a live path area");
        if mode == WATER_GROUPS {
            record.groups.0 = number;
        } else {
            record.groups.1 = number;
        }
        assert_eq!(record.group(mode), number, "set");
    }

    /// Frees `id` (`FUN_0041c5c9` pushes it on the free list) once it holds no tile.
    fn release(&mut self, id: u16) {
        assert_eq!(self.records[usize::from(id)].tiles, 0, "an empty path area");
        self.records[usize::from(id)] = PathArea::default();
        assert!(usize::from(self.free_count) < PATH_AREAS_MAX, "an id once");
        self.free[usize::from(self.free_count)] = id;
        self.free_count += 1;
    }
}

impl World<'_> {
    /// The path areas (`crate::path_areas`).
    pub fn path_areas(&self) -> &PathAreas {
        assert!(self.path_areas.next() >= 1, "ids start at 1");
        self.path_areas
    }

    /// The path area of tile `(x, y)` (`GetRegionAtPoint_00425f16`), 0 off the grid or for
    /// none: its sub-sector's, unless that sector is being cut again or it has none; then the
    /// one holding the tile.
    pub fn path_area_at(&self, (x, y): (u32, u32)) -> u16 {
        let side = self.map.side();
        if x >= side || y >= side {
            return 0;
        }
        let serial = self.map.sub_sector(x, y);
        let recut = self
            .graph
            .recutting
            .is_some_and(|(x0, y0, x1, y1)| (x0..=x1).contains(&x) && (y0..=y1).contains(&y));
        if serial != 0 && !recut {
            let through = self.graph.get(serial).map_or(0, |s| s.path_area);
            if self.path_areas.get(through).is_some() {
                return through;
            }
        }
        let held = self.map.path_area(x, y);
        let found = if self.path_areas.get(held).is_some() { held } else { 0 };
        assert!(found == 0 || self.map.area(x, y) != 0, "a path area lies in an area");
        found
    }

    /// The box path area `id`'s tiles lie in now, sides included: `(x0, y0, x1, y1)`, the box of
    /// the original's hull (`EEAIArea+0x34..+0x40`), which it makes again from the extreme
    /// points at every tile added or taken. The port's own record only widens, so each side is
    /// walked in to the first tile. `None` for no path area.
    pub(crate) fn path_area_box(&self, id: u16) -> Option<(u16, u16, u16, u16)> {
        let (x0, y0, x1, y1) = self.path_areas.get(id).filter(|a| a.tiles > 0)?.bounds;
        let holds = |x: u16, y: u16| self.map.path_area(u32::from(x), u32::from(y)) == id;
        let column = |x: &u16| (y0..=y1).any(|y| holds(*x, y));
        let low_x = (x0..=x1).find(column)?;
        let high_x = (low_x..=x1).rev().find(column)?;
        let row = |y: &u16| (low_x..=high_x).any(|x| holds(x, *y));
        let low_y = (y0..=y1).find(row)?;
        let high_y = (low_y..=y1).rev().find(row)?;
        assert!(low_x <= high_x && low_y <= high_y, "a box of a tile at least");
        assert!(x0 <= low_x && high_x <= x1, "inside the box kept");
        Some((low_x, low_y, high_x, high_y))
    }

    /// The path area of a tile given as signed coordinates, 0 off the grid.
    fn path_area_signed(&self, (x, y): (i64, i64)) -> u16 {
        match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) => self.path_area_at((x, y)),
            _ => 0,
        }
    }

    /// The groups of tile `(x, y)`'s path area, `(0, 0)` for none.
    pub fn path_area_groups(&self, tile: (u32, u32)) -> (u16, u16) {
        let id = self.path_area_at(tile);
        let groups = self.path_areas.get(id).map_or((0, 0), |a| a.groups);
        assert!(id != 0 || groups == (0, 0), "no path area, no groups");
        groups
    }

    /// Makes the path areas from the classification `crate::subsectors` wrote into the path
    /// storage's `parent` grid (`FUN_004240d3`, see the module's notes). The storage's `cost`
    /// grid holds each flood's queue.
    pub(crate) fn build_path_areas(&mut self) {
        let side = self.map.side();
        self.path_areas.clear();
        self.map.clear_path_areas();
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                let code = self.path.parent[tile_index(side, x, y)];
                if code == 0 || self.map.path_area(x, y) != 0 {
                    continue;
                }
                let id = self.path_areas.take();
                let kind = crate::subsectors::kind_of(code);
                let key =
                    if kind == kind::BUILDING { crate::subsectors::key_of(code) } else { NO_KEY };
                self.path_areas.records[usize::from(id)] = PathArea {
                    area: crate::subsectors::area_of(code),
                    kind,
                    key,
                    live: true,
                    ..PathArea::default()
                };
                self.flood_path_area((x, y), code, id);
            }
        }
        assert!(usize::from(self.path_areas.next) <= PATH_AREAS_MAX);
    }

    /// Labels the tiles of `code` joined to `seed` with path area `id`: every side, and a
    /// corner past an accepted side unless the kind takes every corner.
    fn flood_path_area(&mut self, seed: (u32, u32), code: u32, id: u16) {
        let side = self.map.side();
        let rule = !matches!(crate::subsectors::kind_of(code), 3 | 4 | 6 | 12..=14);
        let accepts = |world: &World<'_>, (x, y): (u32, u32)| {
            x < side && y < side && world.path.parent[tile_index(side, x, y)] == code
        };
        self.label_path_area(seed, id);
        self.path.cost[0] = seed.1 * side + seed.0;
        let (mut head, mut tail) = (0usize, 1usize);
        for _ in 0..side * side {
            if head == tail {
                break;
            }
            let k = self.path.cost[head];
            head += 1;
            let (tx, ty) = (k % side, k / side);
            let step =
                |(dx, dy): (i32, i32)| (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
            let open = crate::subsectors::SIDES.map(|offset| accepts(self, step(offset)));
            let mut next = [None; 8];
            for (at, offset) in crate::subsectors::SIDES.into_iter().enumerate() {
                next[at] = open[at].then(|| step(offset));
            }
            for (at, (offset, first, second)) in
                crate::subsectors::DIAGONALS.into_iter().enumerate()
            {
                let tried = !rule || open[first] || open[second];
                next[4 + at] = (tried && accepts(self, step(offset))).then(|| step(offset));
            }
            for (nx, ny) in next.into_iter().flatten() {
                if self.map.path_area(nx, ny) == 0 {
                    self.label_path_area((nx, ny), id);
                    self.path.cost[tail] = ny * side + nx;
                    tail += 1;
                }
            }
        }
        assert_eq!(head, tail, "the map bounds the flood");
        assert!(tail >= 1, "the seed at least");
    }

    /// Puts tile `(x, y)` in path area `id`'s point set.
    fn label_path_area(&mut self, (x, y): (u32, u32), id: u16) {
        self.map.set_path_area(x, y, id);
        let record = &mut self.path_areas.records[usize::from(id)];
        record.tiles += 1;
        record.widen((to16(x), to16(y)));
        assert!(record.live, "a live path area takes tiles");
    }

    /// The path kind a tile's standing gives it now (`FUN_00422934`), from the recut's
    /// classification in the path storage's `parent` grid: as the sub-sector flood's, but a tree
    /// tile is forest only while a tree on it has wood left, else the kind of its ground.
    fn standing_kind(&self, (x, y): (u32, u32)) -> (u8, i32) {
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        let side = self.map.side();
        let code = self.path.parent[tile_index(side, x, y)];
        if code == 0 {
            return (0, NO_KEY);
        }
        let found = crate::subsectors::kind_of(code);
        let standing = if found == kind::FOREST && !self.tree_with_wood_on((x, y)) {
            (crate::subsectors::kind_of(self.base_code(x, y)), NO_KEY)
        } else if found == kind::BUILDING {
            (found, crate::subsectors::key_of(code))
        } else {
            (found, NO_KEY)
        };
        assert!(standing.0 != 0, "a classified tile has a kind");
        standing
    }

    /// One tile moved to the path area of the kind standing on it now (`FUN_00426abd`, see
    /// the module's notes), from the recut of the sector holding it.
    pub(crate) fn retile_path_area(&mut self, tile: (u32, u32)) {
        let old = self.path_area_at(tile);
        let Some(before) = self.path_areas.get(old).copied() else { return };
        let (new_kind, new_key) = self.standing_kind(tile);
        if before.kind == new_kind {
            return;
        }
        let area = self.area_at(tile);
        let (cx, cy) = (i64::from(tile.0), i64::from(tile.1));
        let mut listed = [((0i64, 0i64), 0u16); 8];
        let mut count = 0usize;
        for (dx, dy) in LISTED {
            let point = (cx + i64::from(dx), cy + i64::from(dy));
            let id = self.path_area_signed(point);
            if id != 0 {
                listed[count] = (point, id);
                count += 1;
            }
        }
        let mut alone = 0u16;
        let mut joined = [0u16; 8];
        let mut joined_count = 0usize;
        if count == 1 {
            let found = self.path_areas.records[usize::from(listed[0].1)];
            if found.kind == new_kind && found.area == area {
                alone = listed[0].1;
            }
        } else {
            let mut taking = true;
            for &(point, id) in listed[..count].iter().rev() {
                let found = self.path_areas.records[usize::from(id)];
                if found.kind != new_kind || found.area != before.area {
                    continue;
                }
                // The original asks the key of the path area the tile leaves, not the
                // neighbour's.
                if new_kind == kind::BUILDING {
                    taking = before.key == new_key;
                }
                if !taking {
                    continue;
                }
                let diagonal = point.0 != cx && point.1 != cy;
                if diagonal && corners_asked(new_kind) {
                    let corner = |p: (i64, i64)| {
                        let id = self.path_area_signed(p);
                        self.path_areas.get(id).is_some_and(|a| a.kind == new_kind)
                    };
                    if !(corner((point.0, cy)) && corner((cx, point.1))) {
                        taking = false;
                        continue;
                    }
                }
                taking = true;
                joined[joined_count] = id;
                joined_count += 1;
            }
        }
        let joined = unique_by_id(&mut joined[..joined_count]);
        let target = if joined.is_empty() {
            if alone != 0 {
                self.move_tile(tile, old, alone);
                alone
            } else {
                let Some(made) = self.make_path_area(tile, area, new_kind, new_key) else {
                    return;
                };
                self.move_tile(tile, old, made);
                made
            }
        } else {
            self.merge_path_areas(tile, old, joined)
        };
        if self.path_areas.records[usize::from(old)].tiles == 0 {
            self.free_path_area(old, target);
        }
        assert!(self.map.path_area(tile.0, tile.1) == target, "the tile moved");
    }

    /// A new path area for `tile` (`FUN_00426abd`'s `operator_new(0x88)` branch): the next id,
    /// the tile's area, its kind and key, and its groups from the neighbours or the counters.
    fn make_path_area(&mut self, tile: (u32, u32), area: u16, kind: u8, key: i32) -> Option<u16> {
        assert!(tile.0 < self.map.side() && tile.1 < self.map.side(), "a tile of the grid");
        let id = self.path_areas.take();
        let class = self.map.tile(tile.0, tile.1).map_or(0, |t| t.class);
        let mut groups = (0, 0);
        // Deep water takes a water group only; forest takes none; other land a land group, and
        // shallow water's kinds ships cross a water group too.
        let ships = class == DEEP
            || (class == SHALLOW && (kind == kind::WATER || (7..=12).contains(&kind)));
        if class != DEEP && kind != kind::FOREST {
            groups.1 = self.neighbour_group(LAND_GROUPS, tile, kind);
            if groups.1 == 0 {
                groups.1 = self.graph.group_counts.1;
                self.graph.group_counts.1 = self.graph.group_counts.1.wrapping_add(1);
            }
        }
        if ships {
            groups.0 = self.neighbour_group(WATER_GROUPS, tile, kind);
            if groups.0 == 0 {
                groups.0 = self.graph.group_counts.0;
                self.graph.group_counts.0 = self.graph.group_counts.0.wrapping_add(1);
            }
        }
        let key = if kind == kind::BUILDING { key } else { NO_KEY };
        self.path_areas.records[usize::from(id)] =
            PathArea { area, kind, key, groups, live: true, ..PathArea::default() };
        self.serial_given(crate::record_serials::Named::PathArea(id));
        assert!(self.path_areas.records[usize::from(id)].live);
        Some(id)
    }

    /// The group a new path area at `tile` takes from its neighbours (`FUN_00425219`), 0 when
    /// none gives one: for land, the first neighbour from the last listed with a path area of
    /// another kind than water, cliffs, forest and the edge, or of `kind` itself; for water, on
    /// a deep or shallow tile, the first deep or shallow neighbour with a path area.
    pub(crate) fn neighbour_group(&self, mode: u8, tile: (u32, u32), kind: u8) -> u16 {
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "one of the two modes");
        let (cx, cy) = (i64::from(tile.0), i64::from(tile.1));
        let water = |x: i64, y: i64| {
            let at = (u32::try_from(x), u32::try_from(y));
            let class = at.0.ok().zip(at.1.ok()).and_then(|(x, y)| self.map.tile(x, y));
            class.is_some_and(|t| t.class == DEEP || t.class == SHALLOW)
        };
        if mode == WATER_GROUPS && !water(cx, cy) {
            return 0;
        }
        for (dx, dy) in LISTED.iter().rev() {
            let (x, y) = (cx + i64::from(*dx), cy + i64::from(*dy));
            let on = u32::try_from(x).ok().zip(u32::try_from(y).ok());
            if on.and_then(|(x, y)| self.map.tile(x, y)).is_none() {
                continue;
            }
            let Some(found) = self.path_areas.get(self.path_area_signed((x, y))) else {
                continue;
            };
            if mode == WATER_GROUPS {
                if water(x, y) {
                    return found.groups.0;
                }
            } else if found.kind != kind::WATER
                && (found.kind == kind || !matches!(found.kind, 3 | 4 | 6))
            {
                return found.groups.1;
            }
        }
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "a group mode");
        0
    }

    /// Moves `tile` from path area `from` to `to`.
    fn move_tile(&mut self, (x, y): (u32, u32), from: u16, to: u16) {
        assert_eq!(self.map.path_area(x, y), from, "the tile's own");
        self.path_areas.records[usize::from(from)].tiles -= 1;
        self.label_path_area((x, y), to);
        assert!(from != to, "two path areas");
    }

    /// The tile joins the largest of the path areas `joined` (sorted by id, the highest first
    /// among equals), and the others' tiles with it; they are freed, lowest id first. Returns
    /// the path area kept.
    fn merge_path_areas(&mut self, tile: (u32, u32), old: u16, joined: &[u16]) -> u16 {
        assert!(!joined.is_empty(), "something to merge");
        let mut kept = 0u16;
        for &id in joined.iter().rev() {
            let tiles = self.path_areas.records[usize::from(id)].tiles;
            if kept == 0 || self.path_areas.records[usize::from(kept)].tiles < tiles {
                kept = id;
            }
        }
        self.move_tile(tile, old, kept);
        for &id in joined.iter().rev().filter(|id| **id != kept) {
            self.absorb(kept, id);
        }
        for &id in joined.iter().filter(|id| **id != kept) {
            self.free_path_area(id, kept);
        }
        assert!(kept != 0, "one kept");
        kept
    }

    /// Moves every tile of path area `from` to `into`, by its box.
    fn absorb(&mut self, into: u16, from: u16) {
        assert!(into != from, "a path area absorbs another");
        let record = self.path_areas.records[usize::from(from)];
        let (x0, y0, x1, y1) = record.bounds;
        let mut moved = 0u32;
        for x in u32::from(x0)..=u32::from(x1) {
            for y in u32::from(y0)..=u32::from(y1) {
                if self.map.path_area(x, y) == from {
                    self.label_path_area((x, y), into);
                    moved += 1;
                }
            }
        }
        assert_eq!(moved, record.tiles, "every tile lies in its box");
        self.path_areas.records[usize::from(from)].tiles = 0;
    }

    /// Frees the emptied path area `id`; the sub-sectors pointing to it point to `heir`.
    fn free_path_area(&mut self, id: u16, heir: u16) {
        assert!(id != heir, "a path area is not its own heir");
        assert_eq!(self.path_areas.records[usize::from(id)].tiles, 0, "only an emptied one");
        self.graph.retarget_path_area(id, heir);
        self.path_areas.release(id);
        assert!(self.path_areas.get(id).is_none(), "freed");
    }
}

/// Whether a diagonal neighbour of `kind` joins only past two corners of that kind: every kind
/// but cliffs, the edge (and 5), buildings, walls and gates.
fn corners_asked(kind: u8) -> bool {
    let free = matches!(kind, 3 | 5 | 6 | 12..=14);
    assert!(kind != 0, "a path kind");
    !free
}

/// Sorts `ids` (`FUN_00429c92` by `+0x7a`) and drops repeats (`FUN_00429d4d`); returns the
/// distinct ones.
fn unique_by_id(ids: &mut [u16]) -> &[u16] {
    ids.sort_unstable();
    let mut count = 0usize;
    for at in 0..ids.len() {
        if count == 0 || ids[count - 1] != ids[at] {
            ids[count] = ids[at];
            count += 1;
        }
    }
    assert!(count <= ids.len());
    assert!(ids[..count].windows(2).all(|w| w[0] < w[1]), "sorted and distinct");
    &ids[..count]
}

fn to16(value: u32) -> u16 {
    let narrow = u16::try_from(value).expect("within the map");
    assert_eq!(u32::from(narrow), value, "nothing lost");
    narrow
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{NO_KEY, unique_by_id};
    use crate::subsectors::kind;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Every tile with an area lies in one live path area of that area, and the live path
    /// areas' counts add up to those tiles.
    fn check_point_sets(world: &World<'_>) -> Vec<u16> {
        let side = world.map().side();
        let mut labels = Vec::new();
        let (mut counted, mut tiles) = (0u32, 0u32);
        for k in 0..side * side {
            let (x, y) = (k % side, k / side);
            let id = world.map().path_area(x, y);
            labels.push(id);
            if world.area_at((x, y)) == 0 {
                assert_eq!(id, 0, "no area, no path area");
                continue;
            }
            tiles += 1;
            let found = world.path_areas().get(id).expect("a live path area");
            assert_eq!(found.area, world.area_at((x, y)), "in its own area");
        }
        for id in 1..world.path_areas().next() {
            counted += world.path_areas().get(id).map_or(0, |a| a.tiles);
        }
        assert_eq!(counted, tiles, "each tile in one point set");
        labels
    }

    /// `FUN_00429c92` then `FUN_00429d4d`: sorted by id, repeats dropped.
    #[test]
    fn neighbours_are_sorted_by_id_and_made_unique() {
        let mut ids = [9, 3, 9, 1, 3];
        assert_eq!(unique_by_id(&mut ids), &[1, 3, 9]);
        assert!(unique_by_id(&mut []).is_empty());
    }

    /// On the default map every tile off the edge lines is land: one path area of kind 1 holds
    /// them all, with a land group and no water group, and every land sub-sector points to it.
    #[test]
    fn the_land_is_one_path_area_that_every_sub_sector_points_to() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        world.step();
        let labels = check_point_sets(&world);
        let id = world.path_area_at((30, 30));
        let land = *world.path_areas().get(id).unwrap();
        assert_eq!((land.kind, land.key), (kind::LAND, NO_KEY));
        assert!(land.groups.1 != 0 && land.groups.0 == 0, "a land group only");
        let side = world.map().side();
        for (k, label) in labels.iter().enumerate() {
            let k = u32::try_from(k).unwrap();
            let found = world.path_areas().get(*label);
            if found.is_some_and(|a| a.kind == kind::LAND) {
                assert_eq!(*label, id, "one land path area at {:?}", (k % side, k / side));
            }
        }
        for serial in 1..=world.graph.count() {
            if let Some(sub) = world.graph.get(serial).filter(|s| s.kind == kind::LAND) {
                assert_eq!(sub.path_area, id, "the sub-sector's path area");
            }
        }
    }

    /// A building raised after the map is analysed: its sector's recut lists its nine tiles,
    /// land in a building's sub-sector, and `FUN_00426abd` moves each to a path area of kind 12
    /// of its own, since the key it compares is the land's (-1), not the neighbour's; each takes
    /// the land group from its neighbours. The tiles' region is their sub-sector's, the path
    /// area at its centre. Killed, its tiles go back to land path areas with that group. Two
    /// runs agree.
    #[test]
    fn the_upkeep_moves_a_buildings_tiles_between_path_areas() {
        let run = || {
            let mut fixture = Fixture::sized(32);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(5);
            world.step();
            let land = world.path_area_at((20, 20));
            let group = world.path_areas().get(land).unwrap().groups;
            let building = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
            for _ in 0..201 {
                world.step();
            }
            let slot = i32::try_from(world.index_of(building).unwrap()).unwrap();
            let footprint: Vec<_> = (29..32).flat_map(|x| (29..32).map(move |y| (x, y))).collect();
            let mut ids: Vec<u16> =
                footprint.iter().map(|(x, y)| world.map().path_area(*x, *y)).collect();
            for id in &ids {
                let found = world.path_areas().get(*id).unwrap();
                assert_eq!((found.kind, found.key, found.tiles), (kind::BUILDING, slot, 1));
                assert_eq!(found.groups, group, "the land's group");
            }
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), 9, "a path area a tile");
            let sub = *world.graph.get(world.sub_sector_at((30, 30))).unwrap();
            assert_eq!(sub.path_area, world.map().path_area(30, 30), "its centre's");
            assert!(footprint.iter().all(|t| world.path_area_at(*t) == sub.path_area), "region");
            let built = check_point_sets(&world);
            let index = world.index_of(building).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            world.step();
            for tile in &footprint {
                let found = *world.path_areas().get(world.path_area_at(*tile)).unwrap();
                assert_eq!((found.kind, found.groups), (kind::LAND, group), "land again");
            }
            (built, check_point_sets(&world), world.path_areas().next())
        };
        assert_eq!(run(), run());
    }

    /// The recut lists a building's tiles in the flood machine's order: a stack from the seed
    /// (`FUN_0042047c`, `FUN_004204cd`), each tile listed when first tested, the sides N, W,
    /// E, S tested before the diagonals NW, NE, SE, SW (`FUN_0042aa10`). From the seed
    /// (31, 31): (31, 31), (31, 30), (30, 31), (30, 30) from the seed; then, expanding (30, 30)
    /// from the top of the stack, (30, 29), (29, 30), (29, 29), (31, 29), (29, 31). The upkeep
    /// runs from the last, so (29, 31) takes the first new id and (31, 31) the ninth. A queue
    /// flood would list (31, 29) fifth. Removed, the building leaves land path areas only.
    #[test]
    fn the_recut_lists_tiles_in_the_flood_machines_order() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(5);
        world.step();
        let first = world.path_areas().next();
        let building = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        for _ in 0..201 {
            world.step();
        }
        let listed = [(31, 31), (31, 30), (30, 31), (30, 30), (30, 29), (29, 30), (29, 29)];
        let listed = [&listed[..], &[(31, 29), (29, 31)]].concat();
        for (at, (x, y)) in listed.iter().enumerate() {
            let id = first + 8 - u16::try_from(at).unwrap();
            assert_eq!(world.map().path_area(*x, *y), id, "tile {:?}", (x, y));
        }
        let index = world.index_of(building).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        world.step();
        for (x, y) in listed {
            let standing = world.path_areas().get(world.map().path_area(x, y)).unwrap();
            assert_eq!(standing.kind, kind::LAND, "land again at {x}, {y}");
        }
        // A tile whose corner rule turns every neighbour away starts a land path area of its
        // own, with one of the ids just freed (`FUN_00426abd`): two of the nine do here.
        let kept = (first..first + 9).filter(|id| world.path_areas().get(*id).is_some()).count();
        assert_eq!(kept, 2, "the rest of the building's nine ids are free");
        check_point_sets(&world);
    }

    /// Seeded buildings raised and razed at random places, the upkeep run after each batch:
    /// every tile with an area stays in exactly one live path area of its own area, the live
    /// path areas' counts add up to those tiles, a freed id is handed out again before the
    /// counter moves (`FUN_00425ece`), and two runs of one seed give the same labels.
    #[test]
    fn seeded_buildings_keep_the_point_sets_whole() {
        let run = |seed: u64| {
            let mut rng = crate::seeded::Seeded::new(seed + 900);
            let mut fixture = Fixture::sized(32);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(5);
            world.step();
            let mut standing = Vec::new();
            let mut labels = Vec::new();
            for round in 0..3 {
                for _ in 0..3 {
                    let at = (22.5 + 5.0 * rng.below(6) as f32, 22.5 + 5.0 * rng.below(6) as f32);
                    if let Ok(id) = world.spawn(1, 4, at.0, at.1, None) {
                        standing.push(id);
                    }
                }
                for _ in 0..201 {
                    world.step();
                }
                labels.push(check_point_sets(&world));
                let next = world.path_areas().next();
                while let Some(id) = standing.pop().filter(|_| rng.below(3) != 0) {
                    let index = world.index_of(id).unwrap();
                    world.units[crate::map::index(index)].hit_points = 0;
                    world.kill(index);
                }
                for _ in 0..201 {
                    world.step();
                }
                labels.push(check_point_sets(&world));
                assert!(world.path_areas().next() >= next, "round {round}: ids only reuse");
            }
            labels
        };
        for seed in 0..3 {
            assert_eq!(run(seed), run(seed), "seed {seed}: repeatable");
        }
    }
}
