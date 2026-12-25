//! The path sub-sector graph (`EEAIContinentManager`, 00917bc8; `notes/movement.md` 2.1.2):
//! the map cut into square sectors, each sector into sub-sectors (connected tiles of one path
//! kind), the links between touching sub-sectors, and the upkeep that cuts a sector again when
//! a building, wall or gate changes what stands on its tiles. The search over the graph and the
//! auto-paths it gives units are `crate::routes`.
//!
//! **Path kinds.** Every tile of a land or water area (`crate::continents`) has a kind
//! (`EEAIAStarPathAreaGoal`, `FUN_0041b9c9`): land 1, shallow water 7 (8 and 9 by the tile's
//! signed byte, the shore value written first, `FUN_00426577`), forest 4 (a tree stands on
//! it), a building 12, a wall 13 and a gate 14 (whatever blocking object stands on it, keyed by
//! the object, or by its owner for walls); water 2 (10 and 11 by the same byte), cliffs 3 and
//! the map's edge 6. Tiles of one area, kind and key make a path area (`FUN_004240d3`,
//! `crate::path_areas`), which each sub-sector points to.
//!
//! **Sub-sectors** (`SetAutoWaypointLookahead_0042434f`, `EEAIAStarPathSectorGoal::AcceptTile`
//! 0041eae7, `CreateSubSector` 0041e990): scanning every tile from the last column down and each
//! column from the last row down, a tile with an area and no sub-sector seeds a flood over the
//! tiles of its sector with its classification; its tiles become a sub-sector with the next
//! serial (reusing the last freed first, `FUN_00425e8d`) and a centre (the tiles' mean, or the
//! tile nearest it, `U2DSparseArrayPointContainer::ComputeCenterPoint`). Then every tile links
//! its sub-sector with the different sub-sectors west, north and on the two upper diagonals
//! (`FUN_004246e8`, `LinkSubSectors` 00423255); a diagonal link whose two corner tiles both
//! belong to third sub-sectors is kept only past one of them (a corner record), unless the two
//! also touch by a side.
//!
//! **Upkeep** (`FUN_004288a7`, `FUN_00422db6`, `EEPathManager::UpdateRegions` 004a3641,
//! `FUN_004278c3`): a blocking unit or gate that dies, a building finished or a unit gained
//! queues the sectors under its footprint; the path manager then cuts one queued sector again
//! every 100 ms once the delay has passed and no graph search waits: its sub-sectors are removed
//! (`FUN_0042809d`), its tiles flooded again as they stand, and linked, and the tiles found in a
//! path area of another kind moved (`FUN_00426abd`, `crate::path_areas`).
//!
//! **Groups** (`FUN_00423e3f`): every path area is numbered into a water group ships share and a
//! land group, by floods over the tiles, kept on the path area records.
//!
//! Everything here is derived from the map and the units, as the original rebuilds it on
//! `EEWorld::SetUpGame`: it is neither saved nor hashed, and a load builds it afresh.

use crate::world::World;
use rts_engine::scalar::X87;

/// Sub-sector serials a world holds, `1..SUB_SECTORS_MAX` (port-only bound; the original's
/// serials are 16 bits).
pub const SUB_SECTORS_MAX: usize = 16384;
/// Neighbours and corner records a sub-sector keeps. The original keeps both in growing
/// containers, so past them the game stops.
/// A town's land sub-sector touches every house of its sector: Priests and Prophets' city
/// holds one with 90 neighbours and 23 corner records. A dropped link is one way only (the
/// other side keeps it), and a route query walks the side it pops, so the old bound of 24 left
/// that city's land unreachable from the west: the Prophet's route failed and he stood still
/// (`notes/private/campaigns.md` 5.1).
///
/// A sector is at most 21 tiles a side, so a sub-sector's neighbours lie in the 23 by 23 round
/// it. Those of a tile each stand apart, or they were one, so at most one in four of its tiles is
/// another: 144. A corner record is kept for a neighbour met at a corner alone, which few are:
/// the most seen were 23.
pub const NEIGHBOURS_MAX: usize = 192;
pub const CORNERS_MAX: usize = 64;
/// Sectors across the largest map (512 tiles over the smallest side, 7).
pub const SECTORS_ACROSS_MAX: u32 = 74;
const SECTOR_WORDS: usize = (SECTORS_ACROSS_MAX * SECTORS_ACROSS_MAX).div_ceil(64) as usize;
/// The path kinds a unit's allowance table covers (`EEUnitClass::BuildTileAllowanceTable`
/// 0061e60c fills 17).
pub const KINDS: usize = 17;
/// The unit class (`+0x4b4`) of trees, mines and bushes, which stand without hit points.
const RESOURCE_CLASS: i32 = 1;
/// The free list's end.
const NONE: u16 = 0;
const _: () = assert!(SUB_SECTORS_MAX <= u16::MAX as usize + 1, "serials are 16 bits");
const _: () = assert!(512_u32.div_ceil(7) == SECTORS_ACROSS_MAX, "the widest grid");

/// The path kinds (`EEAIPathArea+0x7c`, the sub-sector's `+0x54`).
pub mod kind {
    pub const LAND: u8 = 1;
    pub const WATER: u8 = 2;
    pub const CLIFF: u8 = 3;
    pub const FOREST: u8 = 4;
    pub const EDGE: u8 = 6;
    pub const SHALLOW: u8 = 7;
    pub const BUILDING: u8 = 12;
    pub const WALL: u8 = 13;
    pub const GATE: u8 = 14;
}

/// The extra sub-sectors a diagonal link passes between (`EEAIPathSubSector+0x8`, keyed by the
/// neighbour's serial): the link may be crossed only past one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corner {
    pub neighbour: u16,
    pub sides: (u16, u16),
}

/// One sub-sector (`EEAIPathSubSector`): its area (`+0x4c`), path kind (`+0x54`) and key (the
/// blocking unit's slot or the wall owner; the port's stand-in for its path area `+0x4e`), its
/// sector (`+0x44`), centre (`+0x3c`), tile count, neighbours (`+0x30`, in link order) and
/// corner records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubSector {
    pub area: u16,
    pub kind: u8,
    pub key: u16,
    pub sector: (u16, u16),
    pub center: (u16, u16),
    pub tiles: u32,
    /// Its path area (`+0x4e`, `crate::path_areas`), 0 for none.
    pub path_area: u16,
    neighbours: [u16; NEIGHBOURS_MAX],
    neighbour_count: u8,
    corners: [Corner; CORNERS_MAX],
    corner_count: u8,
    /// The next free serial below this one on the free list, while free.
    next_free: u16,
    live: bool,
}

impl SubSector {
    /// What decides later play: the record with its neighbours and corners up to their counts,
    /// or, free, the next free one.
    fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let SubSector {
            area,
            kind,
            key,
            sector,
            center,
            tiles,
            path_area,
            neighbours,
            neighbour_count,
            corners,
            corner_count,
            next_free,
            live,
        } = self;
        assert!(usize::from(*neighbour_count) <= NEIGHBOURS_MAX, "bounded links");
        assert!(usize::from(*corner_count) <= CORNERS_MAX, "bounded corners");
        let neighbours = &neighbours[..usize::from(*neighbour_count)];
        let corners = &corners[..usize::from(*corner_count)];
        let record = (area, kind, key, sector, center, tiles, path_area, neighbours, corners);
        (live.then_some(record), (!live).then_some(next_free))
    }
}

impl Default for SubSector {
    fn default() -> SubSector {
        SubSector {
            area: 0,
            kind: 0,
            key: 0,
            sector: (0, 0),
            center: (0, 0),
            tiles: 0,
            path_area: 0,
            neighbours: [0; NEIGHBOURS_MAX],
            neighbour_count: 0,
            corners: [Corner::default(); CORNERS_MAX],
            corner_count: 0,
            next_free: NONE,
            live: false,
        }
    }
}

impl SubSector {
    /// Its neighbours, in the order they were linked.
    pub fn neighbours(&self) -> &[u16] {
        let neighbours = &self.neighbours[..usize::from(self.neighbour_count)];
        assert!(neighbours.len() <= NEIGHBOURS_MAX);
        assert!(neighbours.iter().all(|n| *n != NONE), "no empty neighbour");
        neighbours
    }

    /// Its corner records.
    pub fn corners(&self) -> &[Corner] {
        let corners = &self.corners[..usize::from(self.corner_count)];
        assert!(corners.len() <= CORNERS_MAX);
        assert!(corners.iter().all(|c| c.neighbour != NONE), "keyed by a neighbour");
        corners
    }

    pub fn live(&self) -> bool {
        assert!(self.live || self.neighbour_count == 0, "a free record has no links");
        assert!(self.live || self.corner_count == 0, "and no corners");
        self.live
    }
}

/// The graph: the sub-sectors by serial (caller storage), the sector grid, the serial counter
/// (`+0x10e`) and free list (`+0xc0`), the auto-waypoint lookahead (`DAT_00917dc8`), the
/// sectors waiting to be cut again (`+0x14`), and the upkeep's flag and time (path manager
/// `+0xd8`, `+0xd4`).
#[derive(Debug, PartialEq)]
pub struct Graph<'a> {
    records: &'a mut [SubSector],
    pub(crate) built: bool,
    pub sector_side: u32,
    pub across: u32,
    count: u16,
    free: u16,
    pub lookahead: u32,
    /// The last water and land group numbered (`+0x118`, `+0x114`).
    pub group_counts: (u16, u16),
    pending: [u64; SECTOR_WORDS],
    pub(crate) upkeep: bool,
    pub(crate) upkeep_at: u32,
    /// The sector being cut again, whose new sub-sectors are flagged (`+0x5c`) so that their
    /// tiles' path areas are found by tile (`crate::path_areas`), and the tiles its floods found
    /// in a path area of another kind (the sub-sector goal's `+0x3c`), in the order found.
    pub(crate) recutting: Option<(u32, u32, u32, u32)>,
    changed: [u32; SECTOR_TILES_MAX],
    changed_count: u16,
}

impl<'a> Graph<'a> {
    /// An empty graph over `records`, which must hold [`SUB_SECTORS_MAX`] records.
    pub fn new(records: &'a mut [SubSector]) -> Graph<'a> {
        assert_eq!(records.len(), SUB_SECTORS_MAX, "a record per serial");
        records.fill(SubSector::default());
        assert!(records.iter().all(|r| !r.live), "cleared");
        Graph {
            records,
            built: false,
            sector_side: 7,
            across: 0,
            count: 0,
            free: NONE,
            lookahead: 8,
            group_counts: (0, 0),
            pending: [0; SECTOR_WORDS],
            upkeep: false,
            upkeep_at: 0,
            recutting: None,
            changed: [0; SECTOR_TILES_MAX],
            changed_count: 0,
        }
    }

    /// What decides later play (`crate::world::fields`): the records in use with their links and
    /// corners, the free ones in their order, the sectors waiting to be cut and the counters.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Graph {
            records,
            built,
            sector_side,
            across,
            count,
            free,
            lookahead,
            group_counts,
            pending,
            upkeep,
            upkeep_at,
            recutting,
            changed,
            changed_count,
        } = self;
        let used = records.iter().take(usize::from(*count) + 1).map(SubSector::decides);
        assert!(usize::from(*count) < records.len(), "a record a serial");
        assert!(usize::from(*changed_count) <= changed.len(), "a bounded list");
        let changed = &changed[..usize::from(*changed_count)];
        let shape = (built, sector_side, across, count, free, lookahead, group_counts);
        let work = (pending, upkeep, upkeep_at, recutting, changed);
        (shape, work, crate::digest::Each(used))
    }

    /// Points every sub-sector of path area `gone` to `heir` (`FUN_00426abd`, walking the
    /// table `+0x60` from the last).
    pub(crate) fn retarget_path_area(&mut self, gone: u16, heir: u16) {
        assert!(gone != heir, "two path areas");
        for record in self.records[..=usize::from(self.count)].iter_mut().rev() {
            if record.live && record.path_area == gone {
                record.path_area = heir;
            }
        }
        assert!(self.records.iter().all(|r| !r.live || r.path_area != gone), "none left");
    }

    /// The live sub-sector `serial`.
    pub fn get(&self, serial: u16) -> Option<&SubSector> {
        let found = self.records.get(usize::from(serial)).filter(|r| serial != NONE && r.live);
        assert!(found.is_none_or(|r| r.tiles > 0), "a live sub-sector has tiles");
        found
    }

    /// The highest serial given so far.
    pub fn count(&self) -> u16 {
        assert!(usize::from(self.count) < SUB_SECTORS_MAX, "within the table");
        self.count
    }

    /// The sector's serial (`EEAIPathSector+0x48`), from 1, column-major.
    pub fn sector_serial(&self, (column, row): (u16, u16)) -> u32 {
        assert!(u32::from(column) < self.across && u32::from(row) < self.across, "a sector");
        u32::from(column) * self.across + u32::from(row) + 1
    }

    /// The sector holding tile `(x, y)` (`FUN_00425fd4`).
    pub fn sector_of(&self, (x, y): (u32, u32)) -> (u16, u16) {
        let side = self.sector_side;
        let sector = (to16(x / side), to16(y / side));
        assert!(u32::from(sector.0) < self.across && u32::from(sector.1) < self.across);
        sector
    }

    /// The tiles of sector `(column, row)`, `(x_min, y_min, x_max, y_max)` inclusive.
    pub(crate) fn bounds(&self, (column, row): (u16, u16), map_side: u32) -> (u32, u32, u32, u32) {
        let side = self.sector_side;
        let (x, y) = (u32::from(column) * side, u32::from(row) * side);
        let bounds = (x, y, (x + side - 1).min(map_side - 1), (y + side - 1).min(map_side - 1));
        assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "a sector holds tiles");
        bounds
    }

    /// A serial for a new sub-sector: the last one freed, else the next (`FUN_00425e8d`).
    fn take_serial(&mut self) -> u16 {
        let serial = if self.free != NONE {
            let serial = self.free;
            self.free = self.records[usize::from(serial)].next_free;
            serial
        } else {
            crate::room::place("sub-sectors", usize::from(self.count), SUB_SECTORS_MAX - 1);
            self.count += 1;
            self.count
        };
        assert!(!self.records[usize::from(serial)].live, "a free record");
        assert!(serial != NONE);
        serial
    }

    /// Whether `a` lists `b` as a neighbour.
    fn linked(&self, a: u16, b: u16) -> bool {
        assert!(usize::from(a) < self.records.len(), "a slot of the list");
        let linked = self.records[usize::from(a)].neighbours().contains(&b);
        assert!(a != NONE && b != NONE, "two sub-sectors");
        linked
    }

    fn push_neighbour(&mut self, a: u16, b: u16) {
        assert!(usize::from(a) < self.records.len(), "a slot of the list");
        assert!(a != b, "a sub-sector is not its own neighbour");
        let record = &mut self.records[usize::from(a)];
        let at = usize::from(record.neighbour_count);
        crate::room::place("neighbours of a sub-sector", at, NEIGHBOURS_MAX);
        record.neighbours[at] = b;
        record.neighbour_count += 1;
        assert!(usize::from(record.neighbour_count) <= NEIGHBOURS_MAX);
    }

    fn push_corner(&mut self, a: u16, corner: Corner) {
        assert!(usize::from(a) < self.records.len(), "a slot of the list");
        assert!(corner.neighbour != a, "a corner keyed by another sub-sector");
        let record = &mut self.records[usize::from(a)];
        let at = usize::from(record.corner_count);
        crate::room::place("corners of a sub-sector", at, CORNERS_MAX);
        record.corners[at] = corner;
        record.corner_count += 1;
        assert!(corner.neighbour != NONE, "keyed by a neighbour");
    }

    /// Drops `a`'s corner records keyed by `b` (`EEAIPathSubSector::RemoveLinks`).
    fn drop_corners(&mut self, a: u16, b: u16) {
        assert!(usize::from(a) < self.records.len(), "a slot of the list");
        assert!(a != NONE, "a sub-sector's records");
        let record = &mut self.records[usize::from(a)];
        let count = usize::from(record.corner_count);
        assert!(a != b, "a corner list is pruned of a different sub-sector");
        let mut kept = 0usize;
        for at in 0..count {
            if record.corners[at].neighbour != b {
                record.corners[kept] = record.corners[at];
                kept += 1;
            }
        }
        record.corner_count = u8::try_from(kept).expect("a few");
        assert!(record.corners().iter().all(|c| c.neighbour != b), "dropped");
    }

    /// Links `a` with `b` (`EEAIContinentManager::LinkSubSectors` 00423255): a side link (or a
    /// diagonal one with an open corner) drops any corner records between them; a diagonal
    /// past two third sub-sectors records them, unless the two are linked already.
    fn link(&mut self, a: u16, b: u16, corners: Option<(u16, u16)>) {
        assert!(a != b && a != NONE && b != NONE, "two different sub-sectors");
        match corners {
            None => {
                if self.records[usize::from(a)].corners().iter().any(|c| c.neighbour == b) {
                    self.drop_corners(a, b);
                    self.drop_corners(b, a);
                }
            }
            Some(sides) => {
                if !self.linked(a, b) {
                    self.push_corner(a, Corner { neighbour: b, sides });
                }
                if !self.linked(b, a) {
                    self.push_corner(b, Corner { neighbour: a, sides });
                }
            }
        }
        if !self.linked(a, b) {
            self.push_neighbour(a, b);
        }
        if !self.linked(b, a) {
            self.push_neighbour(b, a);
        }
    }

    /// Removes `gone` from `from`'s neighbours and every corner record of `from` naming it
    /// (`EEAIPathSubSector::RemoveNeighbor` 0042eb94).
    fn unlink(&mut self, from: u16, gone: u16) {
        assert!(usize::from(from) < self.records.len(), "a slot of the list");
        let record = &mut self.records[usize::from(from)];
        let count = usize::from(record.corner_count);
        assert!(from != gone, "a sub-sector is not its own neighbour");
        let mut kept = 0usize;
        for at in 0..count {
            let c = record.corners[at];
            if c.neighbour != gone && c.sides.0 != gone && c.sides.1 != gone {
                record.corners[kept] = c;
                kept += 1;
            }
        }
        record.corner_count = u8::try_from(kept).expect("a few");
        let neighbours = usize::from(record.neighbour_count);
        if let Some(at) = record.neighbours[..neighbours].iter().position(|n| *n == gone) {
            record.neighbours.copy_within(at + 1..neighbours, at);
            record.neighbour_count -= 1;
        }
        assert!(!record.neighbours[..usize::from(record.neighbour_count)].contains(&gone));
    }

    /// Takes the lowest queued sector (the tree at `+0x14` iterates in serial order).
    fn take_pending(&mut self) -> Option<(u16, u16)> {
        let word = self.pending.iter().position(|w| *w != 0)?;
        let bit = self.pending[word].trailing_zeros();
        self.pending[word] &= !(1 << bit);
        let serial = u32::try_from(word).expect("small") * 64 + bit;
        assert!(serial < self.across * self.across, "a sector of the grid");
        let sector = (to16(serial / self.across), to16(serial % self.across));
        assert_eq!(self.sector_serial(sector), serial + 1);
        Some(sector)
    }

    fn pending_left(&self) -> bool {
        let left = self.pending.iter().any(|w| *w != 0);
        assert!(self.pending.len() == SECTOR_WORDS);
        assert!(left || self.pending.iter().all(|w| *w == 0));
        left
    }
}

/// The auto-waypoint lookahead by the map's height (`map+0x1816f4`; `DAT_00917dc8`, set beside
/// the sector side in `SetAutoWaypointLookahead_0042434f`): 8, 10, 12, 14, 16 or 18 waypoints,
/// 14 again from 221.
pub fn lookahead(height: u32) -> u32 {
    let lookahead = match height {
        0..43 => 8,
        43..59 => 10,
        59..76 => 12,
        106..161 => 16,
        161..221 => 18,
        _ => 14,
    };
    assert!((8..=18).contains(&lookahead), "a lookahead");
    assert!(lookahead % 2 == 0, "even");
    lookahead
}

/// A tile's classification packed into one word, 0 for none: the path kind in the low four
/// bits, the area above it (10 bits), and the key above that (16 bits).
pub(crate) fn code(kind: u8, area: u16, key: u16) -> u32 {
    assert!(kind > 0 && kind < 16, "a kind of four bits");
    assert!(area > 0 && usize::from(area) < crate::continents::AREAS_MAX, "a labelled area");
    u32::from(kind) | u32::from(area) << 4 | u32::from(key) << 14
}

/// The kind of a code.
pub(crate) fn kind_of(code: u32) -> u8 {
    assert!(code != 0, "a classified tile");
    u8::try_from(code & 0xf).expect("four bits")
}

/// The area of a code.
pub(crate) fn area_of(code: u32) -> u16 {
    let area = u16::try_from(code >> 4 & 0x3ff).expect("ten bits");
    assert!(code == 0 || area != 0, "a classified tile lies in an area");
    area
}

/// The key of a code: the blocking unit's slot, or the wall's owner.
pub(crate) fn key_of(code: u32) -> i32 {
    let key = i32::try_from(code >> 14).expect("sixteen bits");
    assert!(key <= i32::from(u16::MAX), "sixteen bits");
    key
}

/// Whether a flood of `kind` keeps the corner rule (`AcceptTile` clears the machine's `+0x1c`
/// for kinds 3, 5, 6 and 12 to 14).
fn corner_rule(kind: u8) -> bool {
    let free = matches!(kind, 3 | 5 | 6 | 12..=14);
    assert!(kind > 0 && usize::from(kind) < KINDS, "a path kind");
    !free
}

/// `FUN_100609ab`'s mean of `count` points in the order given: each coordinate divided by the
/// count (an `f32`) on the stack and added to an `f32` sum stored each time, each sum then
/// truncated (`_ftol`). Six tiles in column 7 sum to 6.9999995, so their mean column is 6.
fn float_mean(points: impl Iterator<Item = (u32, u32)>, count: u32) -> (u32, u32) {
    assert!(count > 0, "points to average");
    #[allow(clippy::cast_precision_loss, reason = "a sector's tiles, exact")]
    let tiles = count as f32;
    let mut sum = (0.0f32, 0.0f32);
    for (x, y) in points.take(crate::map::index(count)) {
        let along = |value: u32| X87::load_double(f64::from(value)) / tiles;
        sum = ((along(x) + sum.0).store(), (along(y) + sum.1).store());
    }
    let mean = (X87::load(sum.0).truncate(), X87::load(sum.1).truncate());
    assert!(mean.0 >= 0 && mean.1 >= 0, "on the map");
    let whole = |value: i32| u32::try_from(value).expect("on the map");
    (whole(mean.0), whole(mean.1))
}

fn to16(value: u32) -> u16 {
    u16::try_from(value).expect("within the map")
}

/// The eight neighbours in the flood machine's order: N, W, E, S, then the diagonals with the
/// sides their corner rule asks for (as `crate::continents`).
pub(crate) const SIDES: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];
pub(crate) const DIAGONALS: [((i32, i32), usize, usize); 4] =
    [((-1, -1), 0, 1), ((1, -1), 0, 2), ((1, 1), 2, 3), ((-1, 1), 3, 1)];

impl World<'_> {
    /// The sub-sector graph (`crate::subsectors`), built when first needed.
    pub fn sub_sectors(&mut self) -> &Graph<'_> {
        self.ensure_sub_sectors();
        assert!(self.graph.built, "built");
        &self.graph
    }

    /// The sub-sector of tile `(x, y)` (`GetSubsectorAtTile_0042c52f`), 0 for none.
    pub fn sub_sector_at(&self, (x, y): (u32, u32)) -> u16 {
        let serial = self.map.sub_sector(x, y);
        assert!(serial == 0 || self.graph.get(serial).is_some(), "a live sub-sector");
        serial
    }

    /// Builds the graph unless it stands (`FUN_00427d42`'s sub-sector half, run on
    /// `EEWorld::SetUpGame`): the port builds it before the first tick or path request.
    pub(crate) fn ensure_sub_sectors(&mut self) {
        if !self.graph.built {
            self.build_sub_sectors();
        }
        assert!(self.graph.built);
        assert!(self.graph.across > 0, "a grid of sectors");
    }

    /// Cuts the whole map into sectors and sub-sectors and links them.
    pub(crate) fn build_sub_sectors(&mut self) {
        let (side, height) = (self.map.side(), self.map.dimensions().1);
        let records = core::mem::take(&mut self.graph.records);
        self.graph = Graph::new(records);
        self.graph.sector_side = crate::computer::sectors::sector_side(height);
        self.graph.across = side.div_ceil(self.graph.sector_side);
        self.graph.lookahead = lookahead(height);
        self.map.clear_sub_sectors();
        // `FUN_00427d42`: the water tiles' values first, which the path kinds read, then the
        // path areas and sub-sectors, then the land tiles' values.
        self.write_water_values();
        let all = (0, 0, side - 1, side - 1);
        self.classify(all);
        // The path areas' floods make them and the forests before the sectors are cut
        // (`FUN_004240d3`).
        self.build_path_areas();
        self.build_forests(kind::FOREST);
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                if self.map.sub_sector(x, y) == 0 && self.path.parent[tile_index(side, x, y)] != 0 {
                    let sector = self.graph.sector_of((x, y));
                    self.cut((x, y), self.graph.bounds(sector, side));
                }
            }
        }
        self.link_tiles(all);
        self.build_groups(WATER_GROUPS);
        self.build_groups(LAND_GROUPS);
        self.write_land_values();
        // `FUN_0042340f` runs after the path areas and forests; the port runs it last, as it
        // borrows the scratch grids the cut reads.
        self.build_choke_points();
        // The rectangle areas are made last of all (`FUN_00424a53`).
        self.measure_rectangles();
        self.graph.built = true;
        assert!(self.graph.across <= SECTORS_ACROSS_MAX, "a grid the pending bits hold");
        assert!(side == 0 || self.graph.count > 0, "a map has some");
    }

    /// Writes each tile's classification into the path storage's `parent` grid (scratch) for
    /// the tiles of `bounds`: its area's kind, then a tree, wall, gate or other blocking object
    /// standing on it (land only).
    fn classify(&mut self, bounds: (u32, u32, u32, u32)) {
        assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "an ordered box");
        let side = self.map.side();
        let (x0, y0, x1, y1) = bounds;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let code = self.base_code(x, y);
                self.path.parent[tile_index(side, x, y)] = code;
                // The listing stamp of the object that classified the tile, none yet.
                self.path.cost[tile_index(side, x, y)] = 0;
            }
        }
        // Objects standing on land: `FUN_0041b9c9` walks the tile's object list from its head
        // and takes the first blocking object, and the list holds the newest listed first
        // (`EEUnit::SetTile` 00616f9d prepends; every class's add, slot 33, pushes at the head
        // through the tile's slot 6, 00516bc1). So of the objects sharing a tile the one with
        // the latest listing stamp (`Unit::listed`, `crate::contacts`) wins: the scratch grid
        // `cost` keeps the stamp of each tile's object so far, in slot order for equal stamps.
        // A tree makes forest whatever else stands there (`FUN_0042ca21` is asked first).
        for pass in [false, true] {
            for index in 0..self.unit_count {
                self.stamp_object(index, bounds, pass);
            }
        }
        assert!(x1 < side && y1 < side, "bounds on the grid");
    }

    /// A tile's classification from its area alone.
    pub(crate) fn base_code(&self, x: u32, y: u32) -> u32 {
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        let area = self.area_at((x, y));
        if area == 0 {
            return 0;
        }
        let area_kind = self.continents.area(area).expect("a labelled area").kind;
        let class = self.map.tile(x, y).expect("on the map").class;
        // The tile's signed byte (`+0x14`, [`World::write_water_values`]) picks shallow 7, 8 or
        // 9 and water 2, 10 or 11: zero, negative (a shore tile) or positive (beside one).
        let value = self.map.value(x, y);
        let by_value = |zero: u8, negative: u8, positive: u8| match value {
            0 => zero,
            ..0 => negative,
            _ => positive,
        };
        let kind = match area_kind {
            crate::continents::WATER => by_value(kind::WATER, 10, 11),
            crate::continents::CLIFF => kind::CLIFF,
            crate::continents::EDGE => kind::EDGE,
            _ if class == TILE_CLASS_SHALLOW => by_value(kind::SHALLOW, 8, 9),
            _ => kind::LAND,
        };
        assert!(area_kind != 0, "a labelled area has a kind");
        code(kind, area, 0)
    }

    /// The water tiles' signed bytes (`FUN_00426577` with 1, from `FUN_00427d42`): every deep or
    /// shallow tile counts ten for each of its eight neighbours that is a shore tile (in the
    /// list at `+0x1c`, `FUN_0042c4f6`) and ten more for each that is a cliff-bound water tile
    /// (in the list at `+0x2c`, `FUN_00429c4a`, asked only while that list holds one); a shore
    /// tile itself (`FUN_0042c810`) then takes minus ten minus that count; a value other than
    /// zero is written, held to ±120. The values are cleared first, as a loaded map's tiles
    /// start at zero.
    fn write_water_values(&mut self) {
        let side = self.map.side();
        self.map.clear_values();
        self.mark_shores();
        // The mark of a tile in the scratch grid, 0 off the map.
        let mark = |world: &World<'_>, x: i64, y: i64| {
            let inside = (0..i64::from(side)).contains(&x) && (0..i64::from(side)).contains(&y);
            let at = |v: i64| u32::try_from(v).expect("inside the grid");
            if inside { world.path.cost[tile_index(side, at(x), at(y))] } else { 0 }
        };
        let shore = |world: &World<'_>, x: i64, y: i64| {
            let marked = mark(world, x, y);
            marked != 0 && marked != CLIFF_BOUND
        };
        for x in 0..side {
            for y in 0..side {
                let water = self.map.tile(x, y).is_some_and(|t| is_water_class(t.class));
                if !water {
                    continue;
                }
                let (cx, cy) = (i64::from(x), i64::from(y));
                // Shore and cliff-bound neighbours alike count ten.
                let near = NEIGHBOURS.iter().filter(|(dx, dy)| mark(self, cx + dx, cy + dy) != 0);
                let mut value = 10 * i32::try_from(near.count()).expect("eight at most");
                if shore(self, cx, cy) {
                    value = -10 - value;
                }
                if value != 0 {
                    let held = i8::try_from(value.clamp(-120, 120)).expect("held to 120");
                    self.map.set_value(x, y, held);
                }
            }
        }
        assert!(side > 0, "a map");
    }

    /// Marks the continent manager's shore list (`+0x1c`, built by `FUN_004235f0`) in the path
    /// storage's `cost` grid: first each deep or shallow water tile, outside edge areas, with a
    /// neighbour of another class (`FUN_004282b8`: neither water, shallow water nor cliff), 2
    /// when its area is a water area, else 1; then, beside those of water areas, each land
    /// area's tile that is not shallow water, 3 (`FUN_00422fa3`). A water tile whose
    /// neighbours are all water or cliff, one at least a cliff (class 9), goes to the second
    /// list (`+0x2c`, the same function's other push at 004285b7), marked [`CLIFF_BOUND`].
    fn mark_shores(&mut self) {
        let side = self.map.side();
        let cells = crate::map::index(side * side);
        self.path.cost[..cells].fill(0);
        for x in 0..side {
            for y in 0..side {
                let water = self.map.tile(x, y).is_some_and(|t| is_water_class(t.class));
                let kind = self.continents.area(self.area_at((x, y))).map_or(0, |a| a.kind);
                let listed = kind != 0 && kind != crate::continents::EDGE;
                if !water || !listed {
                    continue;
                }
                let (other, cliff) = self.shore_neighbours(x, y);
                if other {
                    let mark = if kind == crate::continents::WATER { 2 } else { 1 };
                    self.path.cost[tile_index(side, x, y)] = mark;
                } else if cliff {
                    self.path.cost[tile_index(side, x, y)] = CLIFF_BOUND;
                }
            }
        }
        for x in 0..side {
            for y in 0..side {
                let kind = self.continents.area(self.area_at((x, y))).map_or(0, |a| a.kind);
                let class = self.map.tile(x, y).map_or(TILE_CLASS_SHALLOW, |t| t.class);
                if kind != crate::continents::LAND || is_water_class(class) {
                    continue;
                }
                let (cx, cy) = (i64::from(x), i64::from(y));
                let beside = NEIGHBOURS.iter().any(|(dx, dy)| {
                    let (nx, ny) = (cx + dx, cy + dy);
                    let inside =
                        (0..i64::from(side)).contains(&nx) && (0..i64::from(side)).contains(&ny);
                    let at = |v: i64| u32::try_from(v).expect("inside the grid");
                    inside && self.path.cost[tile_index(side, at(nx), at(ny))] == 2
                });
                if beside {
                    self.path.cost[tile_index(side, x, y)] = 3;
                }
            }
        }
        assert!(cells <= self.path.cost.len(), "a cell per tile");
    }

    /// What the neighbours of tile `(x, y)` on the map are (`FUN_004282b8`): whether one is of
    /// another class than deep water, shallow water and cliff, and whether one is a cliff.
    /// Neighbours off the map count as neither.
    fn shore_neighbours(&self, x: u32, y: u32) -> (bool, bool) {
        let (cx, cy) = (i64::from(x), i64::from(y));
        let (mut other, mut cliff) = (false, false);
        for (dx, dy) in NEIGHBOURS {
            let (nx, ny) = (u32::try_from(cx + dx), u32::try_from(cy + dy));
            let tile = nx.ok().zip(ny.ok()).and_then(|(nx, ny)| self.map.tile(nx, ny));
            if let Some(tile) = tile {
                cliff |= tile.class == crate::map::TILE_CLASS_CLIFF;
                other |= !is_water_class(tile.class) && tile.class != crate::map::TILE_CLASS_CLIFF;
            }
        }
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        assert!(NEIGHBOURS.len() == 8, "the eight neighbours");
        (other, cliff)
    }

    /// The path-area groups of one mode (`FUN_00423e3f`): scanning from the last column down,
    /// each tile whose path area has no group of this mode yet and may seed one
    /// ([`World::group_seed`]) floods the tiles the continent test of its seed's kind takes
    /// (`FUN_0041b627` with shallow water counted as water), and every
    /// path area it reaches takes the next group number (`FUN_0041b8a6`), the last flood's
    /// winning where two reach one. The path storage's `parent` grid marks each flood's tiles
    /// with its number and `cost` holds its queue.
    fn build_groups(&mut self, mode: u8) {
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "one of the two modes");
        let side = self.map.side();
        let cells = crate::map::index(side * side);
        self.path.parent[..cells].fill(0);
        let mut count = 0u16;
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                if self.group_seed(mode, x, y) && count < u16::MAX {
                    count += 1;
                    self.flood_group(mode, (x, y), count);
                }
            }
        }
        if mode == WATER_GROUPS {
            self.graph.group_counts.0 = count;
        } else {
            self.graph.group_counts.1 = count;
        }
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "one of the two modes");
    }

    /// Whether tile `(x, y)` seeds a group of `mode`: deep or shallow water for the water groups
    /// and anything but deep water for land ones, in a path area other than forest with no
    /// group of the mode yet; a water group's path area must also be water (2, 7 to 11) or a
    /// dock or navy yard standing still (12).
    fn group_seed(&self, mode: u8, x: u32, y: u32) -> bool {
        assert!(mode == WATER_GROUPS || mode == LAND_GROUPS, "one of the two modes");
        let Some(tile) = self.map.tile(x, y) else { return false };
        let water = mode == WATER_GROUPS;
        let class_fits = if water {
            is_water_class(tile.class)
        } else {
            tile.class != crate::map::TILE_CLASS_DEEP_WATER
        };
        let Some(area) = self.path_areas.get(self.map.path_area(x, y)).copied() else {
            return false;
        };
        if !class_fits || area.kind == kind::FOREST || area.group(mode) != 0 {
            return false;
        }
        let seeds = !water || self.navigable(&area);
        assert!(area.kind != 0, "a classified path area");
        seeds
    }

    /// Whether ships may cross a path area of `area`'s kind: water and shallow water, or a dock
    /// or navy yard (object ids 36 and 65) alive and not moving **[likely: the key's object
    /// stands for the first on the tile]**.
    fn navigable(&self, area: &crate::path_areas::PathArea) -> bool {
        let found = match area.kind {
            kind::WATER | 7..=11 => true,
            kind::BUILDING => {
                let slot = usize::try_from(area.key).ok();
                let dock = slot.and_then(|s| self.units.get(s)).filter(|u| {
                    let alive = u.hit_points > 0 && u.waypoints_left() == 0;
                    alive && matches!(u.class, DOCK_CLASS | NAVY_YARD_CLASS)
                });
                dock.is_some()
            }
            _ => false,
        };
        assert!(usize::from(area.kind) < KINDS, "a path kind");
        found
    }

    /// One group flood from `seed` (`RunSearch_00429aea`, `CollectTiles`), numbered `number`. A
    /// corner is tried only past a side the flood takes, unless the seed is of tile class 3 or
    /// on the map's edge lines (the machine's `+0x1c`, set at 00423fe0 to 00424013 and asked at
    /// 0042a78b).
    fn flood_group(&mut self, mode: u8, seed: (u32, u32), number: u16) {
        assert!(seed.0 < self.map.side() && seed.1 < self.map.side(), "a seed on the grid");
        assert!(number != 0, "group 0 marks a tile no flood has reached");
        let side = self.map.side();
        let tile = self.map.tile(seed.0, seed.1).expect("a seed on the map");
        let seed_kind = if self.map.edge_line(seed.0, seed.1) {
            crate::continents::EDGE
        } else if is_water_class(tile.class) {
            crate::continents::WATER
        } else if tile.class == crate::map::TILE_CLASS_CLIFF {
            GROUP_CLIFF
        } else {
            crate::continents::LAND
        };
        let rule = tile.class != GROUP_CORNERS_CLASS && seed_kind != crate::continents::EDGE;
        let mark = u32::from(number);
        self.path.parent[tile_index(side, seed.0, seed.1)] = mark;
        self.path.cost[0] = tile_index32(side, seed.0, seed.1);
        let (mut head, mut tail) = (0usize, 1usize);
        for _ in 0..side * side {
            if head == tail {
                break;
            }
            let k = self.path.cost[head];
            head += 1;
            let (tx, ty) = (k % side, k / side);
            self.join_group(mode, (tx, ty), number);
            let step =
                |(dx, dy): (i32, i32)| (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
            let takes = |world: &World<'_>, (x, y): (u32, u32)| {
                x < side && y < side && world.group_takes(seed_kind, x, y)
            };
            let open = SIDES.map(|offset| takes(self, step(offset)));
            let mut next = [None; 8];
            for (at, offset) in SIDES.into_iter().enumerate() {
                next[at] = open[at].then(|| step(offset));
            }
            for (at, (offset, first, second)) in DIAGONALS.into_iter().enumerate() {
                let tried = !rule || open[first] || open[second];
                next[4 + at] = (tried && takes(self, step(offset))).then(|| step(offset));
            }
            for (nx, ny) in next.into_iter().flatten() {
                if self.path.parent[tile_index(side, nx, ny)] != mark {
                    self.path.parent[tile_index(side, nx, ny)] = mark;
                    self.path.cost[tail] = tile_index32(side, nx, ny);
                    tail += 1;
                }
            }
        }
        assert_eq!(head, tail, "the flood ran to its end");
    }

    /// Whether a group flood of `seed_kind` takes tile `(x, y)` (`FUN_0041b627`, kind set):
    /// land takes any tile but deep water and cliffs without a tree, water deep tiles and
    /// shallow ones ships may cross, both off the edge lines; an edge flood takes the edge
    /// lines; a cliff seed takes only itself.
    fn group_takes(&self, seed_kind: u8, x: u32, y: u32) -> bool {
        let Some(tile) = self.map.tile(x, y) else { return false };
        let edge = self.map.edge_line(x, y);
        let area = self.path_areas.get(self.map.path_area(x, y)).copied();
        let takes = match seed_kind {
            crate::continents::LAND => {
                let dry = tile.class != crate::map::TILE_CLASS_DEEP_WATER
                    && tile.class != crate::map::TILE_CLASS_CLIFF;
                dry && !edge && area.is_none_or(|a| a.kind != kind::FOREST)
            }
            crate::continents::WATER => {
                let deep = tile.class == crate::map::TILE_CLASS_DEEP_WATER;
                let shallow =
                    tile.class == TILE_CLASS_SHALLOW && area.is_none_or(|a| self.navigable(&a));
                (deep || shallow) && !edge
            }
            crate::continents::EDGE => edge,
            _ => false,
        };
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        takes
    }

    /// Gives tile `(x, y)`'s path area group `number` of `mode` (`FUN_0041b8a6`, through
    /// `FUN_0041c55f`).
    fn join_group(&mut self, mode: u8, (x, y): (u32, u32), number: u16) {
        let id = self.map.path_area(x, y);
        if self.path_areas.get(id).is_none() {
            return;
        }
        self.path_areas.set_group(id, mode, number);
        assert_eq!(self.path_areas.get(id).map(|a| a.group(mode)), Some(number), "set");
    }

    /// The land tiles' signed bytes (`FUN_00426577` with 0): every tile neither deep nor shallow
    /// water counts ten for each tree (an object of resource kind 3) on it and on its eight
    /// neighbours (`FUN_00423203`); a value other than zero is written, held to 120. The path
    /// storage's `parent` grid holds each tile's trees meanwhile.
    fn write_land_values(&mut self) {
        let side = self.map.side();
        let cells = crate::map::index(side * side);
        self.path.parent[..cells].fill(0);
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let class = self.kind(unit.owner, unit.class);
            if class.resource_type != 3 || unit.held {
                continue;
            }
            let size = class.tile_size.clamp(1, 16);
            let corner = unit.corner(size);
            for y in corner.1..(corner.1 + size).min(side) {
                for x in corner.0..(corner.0 + size).min(side) {
                    self.path.parent[tile_index(side, x, y)] += 1;
                }
            }
        }
        for x in 0..side {
            for y in 0..side {
                let land = self.map.tile(x, y).is_some_and(|t| !is_water_class(t.class));
                let trees = |dx: i64, dy: i64| {
                    let (nx, ny) = (i64::from(x) + dx, i64::from(y) + dy);
                    let inside =
                        (0..i64::from(side)).contains(&nx) && (0..i64::from(side)).contains(&ny);
                    let at = |v: i64| u32::try_from(v).expect("inside the grid");
                    if inside { self.path.parent[tile_index(side, at(nx), at(ny))] } else { 0 }
                };
                let count: u32 =
                    NEIGHBOURS.iter().map(|(dx, dy)| trees(*dx, *dy)).sum::<u32>() + trees(0, 0);
                if land && count > 0 {
                    let value = i8::try_from((count * 10).min(120)).expect("held to 120");
                    self.map.set_value(x, y, value);
                }
            }
        }
        assert!(cells <= self.path.parent.len(), "a cell per tile");
    }

    /// Stamps unit `index` on the land tiles of its footprint inside `bounds`: trees on the
    /// second pass (`trees`), other blocking objects on the first. The original walks the
    /// tile's object list (`FUN_0042ca21` for the trees), which a felled tree with wood left
    /// is still on and a deleted one is not: the end of the tick takes it off
    /// (`EEPlayer::DeleteQueuedUnits` 0055f947, `EEPlayer::virtual_14` 00559db2, class slot 37),
    /// before the cut its used-up wood asked for. So the ground of a cut wood is land again.
    /// The other objects are those that block or are gates, are no foundation still to begin
    /// (unit slot 22), and have hit points or are of unit class 1 (0041baae..0041bac2): a mine
    /// a citizen has struck its one hit point off still cuts its own sub-sector.
    fn stamp_object(&mut self, index: u32, bounds: (u32, u32, u32, u32), trees: bool) {
        assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "an ordered box");
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        let class = self.kind(unit.owner, unit.class);
        let tree = class.resource_type == 3;
        let gate = class.unit_class == crate::behavior::gates::GATE_CLASS;
        let listed = !unit.held && !unit.deleted;
        let standing = listed && (unit.alive || class.resource_type > 0);
        if tree != trees || !standing || !(class.blocks || gate) || unit.waypoints_left() > 0 {
            return;
        }
        let worn = unit.hit_points < 1 && class.unit_class != RESOURCE_CLASS;
        if !tree && (worn || self.still_to_begin(&unit)) {
            return;
        }
        // One made this tick is on no tile's list before the tick's end (its tile is set without
        // listing it, 005ed24b, and `RTSWorld::FlushQueuedPlacements` 0053b8ac lists it): a
        // gate's pieces are not there yet for the cut that the walls they replace ask for as
        // they fall, which finds open ground.
        if self.waits_to_be_added(index) {
            return;
        }
        let wall = self.rules.catalog.in_set(crate::computer::targeting::WALL_SET, unit.class);
        let (kind, key) = if tree {
            (kind::FOREST, 0)
        } else if gate {
            (kind::GATE, u16::try_from(index).expect("slots are 16 bits"))
        } else if wall {
            (kind::WALL, u16::from(unit.owner))
        } else {
            (kind::BUILDING, u16::try_from(index).expect("slots are 16 bits"))
        };
        let size = class.tile_size.clamp(1, 16);
        let corner = unit.corner(size);
        let side = self.map.side();
        let (x0, y0, x1, y1) = bounds;
        for y in corner.1.max(y0)..(corner.1 + size).min(y1 + 1) {
            for x in corner.0.max(x0)..(corner.0 + size).min(x1 + 1) {
                let at = tile_index(side, x, y);
                let here = self.path.parent[at];
                // A newer object already listed on the tile comes first in its list.
                let newer = !tree && self.path.cost[at] > unit.listed;
                // Every tile of a land area takes forest and buildings, its shallows too whatever
                // their value (kinds 7, 8 and 9: 0041bfaf..0041c00f picks the ground's kind and
                // goes on to the tile's objects), so a Dock at the shore is not open to walkers.
                let land = here != 0 && matches!(kind_of(here), 1 | 4 | 7..=9 | 12..=14);
                if land && !newer {
                    let area = u16::try_from(here >> 4 & 0x3ff).expect("ten bits");
                    self.path.parent[at] = code(kind, area, key);
                    if !tree {
                        self.path.cost[at] = unit.listed;
                    }
                }
            }
        }
        assert!(size >= 1, "a footprint");
    }

    /// One sub-sector: the flood from `seed` over the tiles of `bounds` classified as it is
    /// (`EEAIAStarPathSectorGoal::AcceptTile`), its tiles labelled with a new serial, its
    /// centre found.
    fn cut(&mut self, seed: (u32, u32), bounds: (u32, u32, u32, u32)) {
        let side = self.map.side();
        let seed_code = self.path.parent[tile_index(side, seed.0, seed.1)];
        assert!(seed_code != 0, "a classified seed");
        let serial = self.graph.take_serial();
        // The sub-sector takes the path area at its seed (`+0xac`); a recut also lists each
        // tile it takes whose path area is of another kind (`FUN_0041ec45`).
        let path_area = self.path_area_at(seed);
        let rule = corner_rule(kind_of(seed_code));
        let flood = Flood { seed_code, serial, bounds };
        // The flood machine's storage is a stack (`FUN_0042047c` pushes on `+0x20`,
        // `FUN_004204cd` pops it): the newest tile is expanded first. Its tile test is cached
        // (`FUN_0042baf4`), so the goal sees each tile once, when first tested, and a recut
        // lists a tile then (`FUN_0041ec45`); a tile accepted for the first time is pushed in
        // the same expansion, since it is then neither open nor closed (`FUN_0042b907`).
        self.flood_test(&flood, seed);
        self.path.cost[0] = tile_index32(side, seed.0, seed.1);
        let mut top = 1usize;
        let mut count = 0u32;
        for _ in 0..SECTOR_TILES_MAX {
            if top == 0 {
                break;
            }
            top -= 1;
            let k = self.path.cost[top];
            let (tx, ty) = (k % side, k / side);
            count += 1;
            // The four sides are all tested before any is pushed, in the same order.
            let mut open = [false; 4];
            let mut fresh = [false; 4];
            for (at, (dx, dy)) in SIDES.into_iter().enumerate() {
                let next = (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
                (open[at], fresh[at]) = self.flood_test(&flood, next);
            }
            for (at, (dx, dy)) in SIDES.into_iter().enumerate() {
                if fresh[at] {
                    let next = (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
                    top = self.push_tile(next, top);
                }
            }
            // A diagonal is tested only when the corner rule lets it be (`FUN_0042aa10`).
            for ((dx, dy), first, second) in DIAGONALS {
                if rule && !open[first] && !open[second] {
                    continue;
                }
                let next = (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
                if self.flood_test(&flood, next).1 {
                    top = self.push_tile(next, top);
                }
            }
        }
        assert_eq!(top, 0, "the sector bounds the flood");
        let (x, y) = (seed.0, seed.1);
        let area = u16::try_from(seed_code >> 4 & 0x3ff).expect("ten bits");
        let key = u16::try_from(seed_code >> 14).expect("sixteen bits");
        let center = self.center(serial, self.tiles_mean(serial, count, bounds), bounds);
        self.graph.records[usize::from(serial)] = SubSector {
            area,
            kind: kind_of(seed_code),
            key,
            sector: self.graph.sector_of((x, y)),
            center,
            tiles: count,
            path_area,
            live: true,
            ..SubSector::default()
        };
    }

    /// Lists tile `(x, y)`, taken by a recut's sub-sector of `kind`, when its path area is
    /// missing or of another kind (`FUN_0041ec45`'s end, pushing onto the goal's `+0x3c`).
    fn note_changed(&mut self, (x, y): (u32, u32), kind: u8) {
        assert!(self.graph.recutting.is_some(), "only a recut lists tiles");
        let found = self.path_area_at((x, y));
        let same = self.path_areas().get(found).is_some_and(|a| a.kind == kind);
        let at = usize::from(self.graph.changed_count);
        if !same {
            crate::room::place("tiles a recut changes", at, SECTOR_TILES_MAX);
            self.graph.changed[at] = y * self.map.side() + x;
            self.graph.changed_count += 1;
        }
        assert!(usize::from(self.graph.changed_count) <= SECTOR_TILES_MAX);
    }

    /// The flood's cached tile test (`FUN_0042baf4` over `AcceptTile` 0041eae7): whether tile
    /// `(x, y)` is the flood's, and whether this is its first acceptance, which labels it with
    /// the flood's serial and, in a recut, lists it (`FUN_0041ec45`). A tile once accepted
    /// answers from its label; a rejected one may be tested again, which has no effect.
    fn flood_test(&mut self, flood: &Flood, (x, y): (u32, u32)) -> (bool, bool) {
        let (x0, y0, x1, y1) = flood.bounds;
        assert!(flood.serial != 0, "a flood has a serial");
        assert!(x1 < self.map.side() && y1 < self.map.side(), "a box on the grid");
        if !(x0..=x1).contains(&x) || !(y0..=y1).contains(&y) {
            return (false, false);
        }
        if self.map.sub_sector(x, y) == flood.serial {
            return (true, false);
        }
        let side = self.map.side();
        if self.map.sub_sector(x, y) != 0
            || self.path.parent[tile_index(side, x, y)] != flood.seed_code
        {
            return (false, false);
        }
        self.map.set_sub_sector(x, y, flood.serial);
        if self.graph.recutting.is_some() {
            self.note_changed((x, y), kind_of(flood.seed_code));
        }
        assert_eq!(self.map.sub_sector(x, y), flood.serial);
        (true, true)
    }

    /// Pushes tile `(x, y)` on the flood's stack; returns the new top.
    fn push_tile(&mut self, (x, y): (u32, u32), top: usize) -> usize {
        let side = self.map.side();
        assert!(top < SECTOR_TILES_MAX, "a sector's tiles at most");
        assert!(self.map.sub_sector(x, y) != 0, "only an accepted tile is pushed");
        self.path.cost[top] = tile_index32(side, x, y);
        top + 1
    }

    /// The mean of sub-sector `serial`'s `count` tiles as `U2DSparseArrayPointContainer::
    /// ComputeCenterPoint` (lle 1005fd31, `FUN_100609ab`) takes it: its point list
    /// (`BuildPointList` 1005fc87: the columns from the last down, each column's runs rising)
    /// walked from its last point back, each coordinate divided by the count (an `f32`) and
    /// added to an `f32` sum that is stored each time, then each sum truncated (`_ftol`). So the
    /// columns rise and each column's tiles fall.
    fn tiles_mean(&self, serial: u16, count: u32, bounds: (u32, u32, u32, u32)) -> (u16, u16) {
        assert!(count > 0, "a sub-sector has a tile");
        let (x0, y0, x1, y1) = bounds;
        let tiles = (x0..=x1)
            .flat_map(|x| (y0..=y1).rev().map(move |y| (x, y)))
            .filter(|&(x, y)| self.map.sub_sector(x, y) == serial);
        let mean = float_mean(tiles, count);
        assert!(mean.0 <= x1 && mean.1 <= y1, "within the box");
        (to16(mean.0), to16(mean.1))
    }

    /// The centre of sub-sector `serial` (`UpdateCenterPoint_0042c2d5`): the mean of its tiles
    /// ([`World::tiles_mean`]), when it is one of them; otherwise its tile nearest the mean,
    /// the first in the point list among equals (`FUN_100609ab` walks from the last point back,
    /// a tile at most as far replacing the best): the highest column, then the lowest row.
    fn center(&self, serial: u16, mean: (u16, u16), bounds: (u32, u32, u32, u32)) -> (u16, u16) {
        assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "an ordered box");
        assert!(serial != NONE, "a sub-sector's serial");
        let (mx, my) = (u32::from(mean.0), u32::from(mean.1));
        if self.map.sub_sector(mx, my) == serial {
            return mean;
        }
        let (x0, y0, x1, y1) = bounds;
        let mut best: Option<((u16, u16), u64)> = None;
        // The point list backward: the columns rising, each column's rows falling.
        for x in x0..=x1 {
            for y in (y0..=y1).rev() {
                if self.map.sub_sector(x, y) != serial {
                    continue;
                }
                let (dx, dy) = (u64::from(x.abs_diff(mx)), u64::from(y.abs_diff(my)));
                let squared = dx * dx + dy * dy;
                if best.is_none_or(|(_, b)| squared <= b) {
                    best = Some(((to16(x), to16(y)), squared));
                }
            }
        }
        let (center, _) = best.expect("a sub-sector has a tile");
        assert_eq!(self.map.sub_sector(center.0.into(), center.1.into()), serial);
        center
    }

    /// The tile of sub-sector `serial` nearest `tile` (`U2DSparseArrayPointContainer::
    /// GetClosestPoint` over its tiles, `+0x10`): `tile` itself when it is one of them, else as
    /// [`World::center`] finds the one nearest the mean.
    pub(crate) fn nearest_in(&self, serial: u16, tile: (u16, u16)) -> Option<(u16, u16)> {
        let sector = self.graph.get(serial)?.sector;
        let side = self.map.side();
        assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "a tile of the grid");
        let nearest = self.center(serial, tile, self.graph.bounds(sector, side));
        assert_eq!(self.map.sub_sector(nearest.0.into(), nearest.1.into()), serial, "its own");
        Some(nearest)
    }

    /// Links the sub-sectors of every tile of `bounds` with those west, north and on the two
    /// upper diagonals (`FUN_004246e8`), `x` outer and `y` inner, both rising.
    fn link_tiles(&mut self, bounds: (u32, u32, u32, u32)) {
        assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "an ordered box");
        let side = self.map.side();
        let (x0, y0, x1, y1) = bounds;
        assert!(x1 < side && y1 < side, "bounds on the grid");
        for x in x0..=x1 {
            for y in y0..=y1 {
                let here = self.map.sub_sector(x, y);
                if here != 0 {
                    self.link_tile(here, (x, y));
                }
            }
        }
        assert!(x0 <= x1 && y0 <= y1, "a box");
    }

    fn link_tile(&mut self, here: u16, (x, y): (u32, u32)) {
        assert!(x < self.map.side() && y < self.map.side(), "a tile of the grid");
        let at = |world: &World<'_>, dx: i32, dy: i32| match (
            x.checked_add_signed(dx),
            y.checked_add_signed(dy),
        ) {
            (Some(nx), Some(ny)) => world.map.sub_sector(nx, ny),
            _ => 0,
        };
        for (dx, dy) in [(-1, 0), (0, -1)] {
            let other = at(self, dx, dy);
            if other != here && other != 0 {
                self.graph.link(here, other, None);
            }
        }
        for dx in [-1, 1] {
            let other = at(self, dx, -1);
            if other == here || other == 0 {
                continue;
            }
            // The two corner tiles: beside this one toward the diagonal, and above it.
            let sides = (at(self, dx, 0), at(self, 0, -1));
            let third = |s: u16| s != here && s != other && s != 0;
            let corners = (third(sides.0) && third(sides.1)).then_some(sides);
            self.graph.link(here, other, corners);
        }
        assert!(here != 0, "a sub-sector's tile");
    }

    /// Whether `unit` is a foundation not yet begun (unit slot 22), which the graph passes over;
    /// a simple object's slot always says no.
    fn still_to_begin(&self, unit: &crate::units::Unit) -> bool {
        let complex = crate::units::is_complex(self.class_of(unit), unit.class);
        let waits = complex && crate::sight::waiting_to_begin(unit);
        assert!(!waits || unit.foundation, "only a site waits");
        assert!(complex || !waits, "a simple object never does");
        waits
    }

    /// Queues the sectors under unit `index`'s footprint for the upkeep (`FUN_004288a7`): only a
    /// standing unit whose class blocks or a gate, and no foundation still to begin (its first
    /// test, unit slot 22), once the graph is built; `soon` asks for the
    /// next tick, else the delay after a building is finished (`FUN_004a36f3`).
    pub(crate) fn queue_sub_sectors(&mut self, index: u32, soon: bool) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        let class = self.kind(unit.owner, unit.class);
        let gate = class.unit_class == crate::behavior::gates::GATE_CLASS;
        if !self.graph.built || !(class.blocks || gate) || unit.waypoints_left() > 0 {
            return;
        }
        if self.still_to_begin(&unit) {
            return;
        }
        // Each tile the footprint lists (`ListFootprintTiles_00635629`): a gate's one a part of
        // its chain, and an Airport's its runway's too, which may cross into another sector.
        let side = self.map.side();
        let mut pending = self.graph.pending;
        self.any_footprint_tile(&unit, |(x, y)| {
            if x < side && y < side {
                let bit = self.graph.sector_serial(self.graph.sector_of((x, y))) - 1;
                pending[crate::map::index(bit / 64)] |= 1 << (bit % 64);
            }
            false
        });
        self.graph.pending = pending;
        if !self.graph.upkeep {
            let now = self.now_milliseconds();
            let delay = if soon { 1 } else { self.speed_delay(UPKEEP_DELAY_MILLISECONDS) };
            self.graph.upkeep_at = now + delay;
            self.graph.upkeep = true;
        }
        assert!(self.graph.upkeep, "the upkeep is due");
    }

    /// The last step of a unit's gain (`EEPlayer::OnUnitGained` 00555ce7): the sectors under
    /// unit `index` are queued, for the next tick when it is a gate, else after the delay. The
    /// first request sets the time and later ones only add sectors (`FUN_004a36f3`), so what is
    /// asked first counts: a building made anew for a priest's player, or as another class by a
    /// tech, is gained before the old one is killed, whose own request (`OnUnitKilled` 0055c397)
    /// is for the next tick (hunt game 40005: NeoEE cuts at 11433 after a conversion at 11233,
    /// where the port cut at 11234).
    pub(crate) fn gain_queues_sectors(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.foundation, "only a finished unit is gained");
        let gate = self.class_of(&unit).unit_class == crate::behavior::gates::GATE_CLASS;
        self.queue_sub_sectors(index, gate);
    }

    /// The upkeep's turn (`EEPathManager::UpdateRegions` 004a3641): once due and with no graph
    /// search waiting, one queued sector is cut again; another follows 100 ms later until none
    /// is left.
    pub(crate) fn update_regions(&mut self, graph_waiting: bool) {
        let now = self.now_milliseconds();
        if !self.graph.upkeep || self.graph.upkeep_at > now || graph_waiting {
            return;
        }
        if let Some(sector) = self.graph.take_pending() {
            self.recut(sector);
        }
        if self.graph.pending_left() {
            self.graph.upkeep_at = now + UPKEEP_PERIOD_MILLISECONDS;
        } else {
            self.graph.upkeep = false;
        }
        assert!(self.graph.upkeep == self.graph.pending_left());
    }

    /// Cuts sector `sector` again (`FUN_004278c3`): its sub-sectors removed, their serials
    /// freed in rising order (`FUN_0042809d`), its tiles flooded again as they now stand, and
    /// linked with their neighbours.
    pub(crate) fn recut(&mut self, sector: (u16, u16)) {
        assert!(u32::from(sector.0) < self.map.side() && u32::from(sector.1) < self.map.side());
        let side = self.map.side();
        let bounds = self.graph.bounds(sector, side);
        let (x0, y0, x1, y1) = bounds;
        let mut serials = [0u16; SECTOR_TILES_MAX];
        let mut count = 0usize;
        for x in x0..=x1 {
            for y in y0..=y1 {
                let serial = self.map.sub_sector(x, y);
                if serial != 0 && !serials[..count].contains(&serial) {
                    serials[count] = serial;
                    count += 1;
                }
                if self.map.tile(x, y).is_some() {
                    self.map.set_sub_sector(x, y, 0);
                }
            }
        }
        serials[..count].sort_unstable();
        for serial in serials[..count].iter().copied() {
            self.remove_sub_sector(serial);
        }
        self.graph.recutting = Some(bounds);
        self.graph.changed_count = 0;
        self.classify(bounds);
        for x in (x0..=x1).rev() {
            for y in (y0..=y1).rev() {
                if self.map.sub_sector(x, y) == 0 && self.path.parent[tile_index(side, x, y)] != 0 {
                    self.cut((x, y), bounds);
                }
            }
        }
        // The new sub-sectors link with each other and with the sectors around: every tile of
        // the box and of the ring round it looks west, north and up the two diagonals
        // (`FUN_00424ddd`: from one before the box to one past it, clamped to the map). The
        // column before the box matters: its tiles' up-right diagonals reach into the box, and
        // the corner records of links beside the box name the box's new sub-sectors.
        let link_box = (x0.saturating_sub(1), y0.saturating_sub(1));
        self.link_tiles((link_box.0, link_box.1, (x1 + 1).min(side - 1), (y1 + 1).min(side - 1)));
        self.retile_changed(bounds);
        self.graph.recutting = None;
        assert!(count <= SECTOR_TILES_MAX);
    }

    /// The recut's path area upkeep (`FUN_004278c3` after `FUN_00424ddd`): each tile its floods
    /// listed, from the last, moves to the path area of what stands on it now
    /// (`FUN_00426abd`); then each new sub-sector takes the path area at its centre.
    fn retile_changed(&mut self, (x0, y0, x1, y1): (u32, u32, u32, u32)) {
        let side = self.map.side();
        let listed = self.graph.changed;
        for &cell in listed[..usize::from(self.graph.changed_count)].iter().rev() {
            self.retile_path_area((cell % side, cell / side));
        }
        self.graph.changed_count = 0;
        for x in x0..=x1 {
            for y in y0..=y1 {
                let serial = self.map.sub_sector(x, y);
                let Some(sub) = self.graph.get(serial).copied() else { continue };
                let (cx, cy) = (u32::from(sub.center.0), u32::from(sub.center.1));
                if (cx, cy) != (x, y) {
                    continue;
                }
                let found = self.path_area_at((cx, cy));
                if found != 0 {
                    self.graph.records[usize::from(serial)].path_area = found;
                }
            }
        }
        assert!(x0 <= x1 && y0 <= y1, "a box");
    }

    /// Frees sub-sector `serial`, unlinking it from its neighbours (last first).
    fn remove_sub_sector(&mut self, serial: u16) {
        let record = self.graph.records[usize::from(serial)];
        assert!(record.live, "a live sub-sector");
        for neighbour in record.neighbours().iter().rev() {
            self.graph.unlink(*neighbour, serial);
        }
        self.graph.records[usize::from(serial)] =
            SubSector { next_free: self.graph.free, ..SubSector::default() };
        self.graph.free = serial;
        assert!(!self.graph.records[usize::from(serial)].live);
    }
}

/// The upkeep's delay after a building is finished (`FUN_004a36f3`): `ROUND(DAT_009183c0 ×
/// _DAT_00827c60)` game milliseconds, the game speed times 10 000.0 (read from the binary;
/// `World::speed_delay`) **[sure]**; and its period between sectors.
const UPKEEP_DELAY_MILLISECONDS: f32 = 10_000.0;
const UPKEEP_PERIOD_MILLISECONDS: u32 = 100;
/// The tiles of the widest sector.
pub(crate) const SECTOR_TILES_MAX: usize = (crate::computer::sectors::SECTOR_SIDE_MAX
    * crate::computer::sectors::SECTOR_SIDE_MAX)
    as usize;
/// Shallow water's tile class.
const TILE_CLASS_SHALLOW: u8 = 10;
/// The tile class whose group flood takes every corner (`cmp [edx+4], 3` at 00423fe0).
const GROUP_CORNERS_CLASS: u8 = 3;
/// The scratch mark of a water tile in the continent manager's second list (`+0x2c`): its
/// neighbours water or cliff, one a cliff (`FUN_004282b8`). Apart from the shore marks 1 to 3.
const CLIFF_BOUND: u32 = 4;
// The two group modes (`FUN_00423e3f`'s argument): ships' water, then land.
use crate::path_areas::{LAND_GROUPS, WATER_GROUPS};
/// The continent test's kind for a cliff seed (`FUN_0041b627` gives class 9 kind 9).
const GROUP_CLIFF: u8 = 9;
/// The dock and the navy yard (`dbobjects` 36 and 65, object ids `0x24` and `0x41`).
const DOCK_CLASS: u16 = 36;
const NAVY_YARD_CLASS: u16 = 65;

/// One sub-sector flood: the classification it takes, its serial and its sector's box.
struct Flood {
    seed_code: u32,
    serial: u16,
    bounds: (u32, u32, u32, u32),
}

/// The eight neighbours of a tile.
const NEIGHBOURS: [(i64, i64); 8] =
    [(-1, 0), (-1, 1), (-1, -1), (1, 0), (1, 1), (1, -1), (0, -1), (0, 1)];

/// Deep (1) or shallow (10) water, which the shore rules treat alike.
fn is_water_class(class: u8) -> bool {
    let water = class == crate::map::TILE_CLASS_DEEP_WATER || class == TILE_CLASS_SHALLOW;
    assert!(usize::from(class) < crate::map::TILE_CLASS_COUNT, "a tile class");
    water
}

pub(crate) fn tile_index(side: u32, x: u32, y: u32) -> usize {
    assert!(x < side && y < side, "a tile of the grid");
    crate::map::index(y * side + x)
}

fn tile_index32(side: u32, x: u32, y: u32) -> u32 {
    assert!(x < side && y < side, "a tile of the grid");
    y * side + x
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{SubSector, kind};
    use crate::map::TILE_CLASS_DEEP_WATER;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A building made while a tick runs is no obstacle to the cut before the tick's end lists it
    /// on its tiles: its ground is still land, and a building's after.
    #[test]
    fn what_a_tick_makes_is_cut_from_its_end_on() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(5);
        world.step();
        let kind_at = |world: &mut World<'_>| {
            world.classify((30, 30, 30, 30));
            let side = world.map.side();
            super::kind_of(world.path.parent[super::tile_index(side, 30, 30)])
        };
        world.added.ticking = true;
        world.spawn(1, 4, 30.5, 30.5, None).unwrap();
        assert_eq!(kind_at(&mut world), kind::LAND, "not on its tile yet");
        world.step();
        assert_eq!(kind_at(&mut world), kind::BUILDING, "listed at the tick's end");
    }

    /// The mean as `FUN_100609ab` sums it in `f32`: six tiles of column 7 (rows 10 to 15) add
    /// 7/6 six times to 6.9999995, which truncates to column 6, not 7; the rows' 12.5 to 12.
    #[test]
    fn a_float_mean_can_fall_a_column_short() {
        let column = (10..16).rev().map(|y| (7, y));
        assert_eq!(super::float_mean(column, 6), (6, 12));
        assert_eq!(super::float_mean([(3, 4)].into_iter(), 1), (3, 4), "one tile");
    }

    /// A 64-tile grid split by deep water down x = 32, open at y = 58.
    fn walled(fixture: &mut Fixture) -> World<'_> {
        let mut world = fixture.world(5);
        for y in 2..62 {
            if y != 58 && world.map().tile(32, y).is_some() {
                assert!(world.map_mut().set_class(32, y, TILE_CLASS_DEEP_WATER));
            }
        }
        world.analyze_map();
        world
    }

    fn labels(world: &mut World<'_>) -> Vec<u16> {
        world.ensure_sub_sectors();
        let side = world.map().side();
        (0..side * side).map(|k| world.sub_sector_at((k % side, k / side))).collect()
    }

    /// On the walled map: every tile of an area has a sub-sector inside its sector and area;
    /// the water's are water and the banks' land; a sub-sector's centre is one of its tiles;
    /// links go both ways and join only sub-sectors that touch; the two banks meet only
    /// through the gap's sector. Two builds give the same labels.
    #[test]
    fn sectors_are_cut_by_area_and_linked_both_ways() {
        let mut fixture = Fixture::sized(32);
        let mut world = walled(&mut fixture);
        let first = labels(&mut world);
        let side = world.map().side();
        let graph = &world.graph;
        assert_eq!((graph.sector_side, graph.across, graph.lookahead), (7, 10, 8));
        for k in 0..side * side {
            let (x, y) = (k % side, k / side);
            let serial = first[k as usize];
            assert_eq!(serial == 0, world.area_at((x, y)) == 0, "labelled where an area is");
            if serial == 0 {
                continue;
            }
            let sub = graph.get(serial).unwrap();
            assert_eq!(sub.sector, graph.sector_of((x, y)), "inside its sector");
            assert_eq!(sub.area, world.area_at((x, y)), "inside its area");
        }
        let water = graph.get(first[(30 * side + 32) as usize]).unwrap();
        assert_eq!(water.kind, 10, "a channel one tile wide is all shore");
        let west = first[(30 * side + 31) as usize];
        assert_eq!(graph.get(west).unwrap().kind, kind::LAND);
        for serial in 1..=graph.count() {
            let Some(sub) = graph.get(serial) else { continue };
            let (cx, cy) = sub.center;
            assert_eq!(first[(u32::from(cy) * side + u32::from(cx)) as usize], serial);
            for n in sub.neighbours() {
                assert!(graph.get(*n).unwrap().neighbours().contains(&serial), "both ways");
            }
        }
        let east = first[(30 * side + 33) as usize];
        assert!(!graph.get(west).unwrap().neighbours().contains(&east), "no land link across");
        world.build_sub_sectors();
        assert_eq!(labels(&mut world), first, "one map, one graph");
    }

    /// Two land sub-sectors meeting at a corner, each corner tile water: the diagonal link is
    /// kept with a corner record naming the two water sub-sectors.
    #[test]
    fn a_diagonal_between_two_other_sub_sectors_keeps_its_corners() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        // A sector boundary at x = 35 | 34 and y = 28 | 27: land (34, 27) and (35, 28) touch
        // diagonally; (35, 27) and (34, 28) are deep water, each in its own sector.
        for (x, y) in [(35, 27), (34, 28), (36, 27), (35, 26), (33, 28), (34, 29)] {
            assert!(world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER));
        }
        world.analyze_map();
        let labels = labels(&mut world);
        let side = world.map().side();
        let at = |x: u32, y: u32| labels[(y * side + x) as usize];
        let (a, b) = (at(34, 27), at(35, 28));
        assert_ne!(a, b, "two sectors");
        let graph = &world.graph;
        let corners: Vec<_> = graph.get(b).unwrap().corners().to_vec();
        assert!(graph.get(b).unwrap().neighbours().contains(&a), "linked");
        assert!(
            corners.iter().any(|c| c.neighbour == a
                && graph.get(c.sides.0).unwrap().kind == 10
                && graph.get(c.sides.1).unwrap().kind == 10),
            "past two water corners: {corners:?}"
        );
    }

    /// Recutting a sector links it as the first build did, from the ring round it
    /// (`FUN_00424ddd`): land at (34, 29) touches the sector at 35..41 by 28..34 only by its
    /// up-right diagonal (35, 28), past two water corners, across a channel of deep water at
    /// x 34..35 for that sector's rows. Recut, the sector's new sub-sector there is linked
    /// again from (34, 29), a tile of the column before the box, with its corner record.
    #[test]
    fn a_recut_sector_is_linked_from_the_column_before_it() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        for y in 28..35 {
            for x in [34, 35] {
                if (x, y) != (34, 29) && (x, y) != (35, 28) {
                    assert!(world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER));
                }
            }
        }
        world.analyze_map();
        let linked = |world: &mut World<'_>| {
            let labels = labels(world);
            let side = world.map().side();
            let (a, b) = (labels[(29 * side + 34) as usize], labels[(28 * side + 35) as usize]);
            let graph = &world.graph;
            let corner = graph.get(b).unwrap().corners().iter().any(|c| c.neighbour == a);
            (graph.get(a).unwrap().neighbours().contains(&b), corner)
        };
        assert_eq!(linked(&mut world), (true, true), "the first build links the diagonal");
        let sector = world.graph.sector_of((35, 28));
        assert_eq!(world.graph.bounds(sector, world.map().side()).0, 35, "the box starts there");
        world.recut(sector);
        assert_eq!(linked(&mut world), (true, true), "and so does the recut");
    }

    /// A land sub-sector among 36 houses of one tile (every other tile of the sector at 60..71,
    /// so no two touch) keeps all 36 house sub-sectors as neighbours, and each house lists it
    /// back: more than the old bound of 24, which dropped the links past it on one side only.
    #[test]
    fn a_sub_sector_keeps_every_neighbour_of_a_crowded_sector() {
        let mut fixture = Fixture::sized(60);
        (fixture.classes[4].blocks, fixture.classes[4].tile_size) = (true, 1);
        let mut world = fixture.world(5);
        world.analyze_map();
        let mut houses = Vec::new();
        for (x, y) in (0..6u16).flat_map(|i| (0..6u16).map(move |j| (61 + 2 * i, 61 + 2 * j))) {
            world.spawn(1, 4, f32::from(x) + 0.5, f32::from(y) + 0.5, None).unwrap();
            houses.push((u32::from(x), u32::from(y)));
        }
        let labels = labels(&mut world);
        let side = world.map().side();
        let at = |(x, y): (u32, u32)| labels[(y * side + x) as usize];
        let land = at((60, 60));
        let graph = &world.graph;
        assert_eq!(graph.get(land).unwrap().kind, kind::LAND);
        for house in &houses {
            let serial = at(*house);
            assert_eq!(graph.get(serial).unwrap().kind, kind::BUILDING, "a house at {house:?}");
            assert!(graph.get(land).unwrap().neighbours().contains(&serial), "{house:?} listed");
            assert!(graph.get(serial).unwrap().neighbours().contains(&land), "and back");
        }
        assert!(graph.get(land).unwrap().neighbours().len() > 36, "the houses and the sectors");
    }

    /// A building raised after the graph stands is cut into its own sub-sector by the upkeep,
    /// ten seconds after it is finished (here, spawned whole); killing it cuts its sector again
    /// on the next tick, back to land. The same steps twice give the same labels.
    #[test]
    fn the_upkeep_cuts_a_sector_again_when_a_building_comes_and_goes() {
        let run = || {
            let mut fixture = Fixture::sized(32);
            fixture.classes[4].blocks = true;
            let mut world = fixture.world(5);
            world.step();
            let tile = (30, 30);
            assert_eq!(world.graph.get(world.sub_sector_at(tile)).unwrap().kind, kind::LAND);
            let building = world.spawn(1, 4, 30.5, 30.5, None).unwrap();
            assert!(world.graph.upkeep, "queued");
            for _ in 0..199 {
                world.step();
            }
            assert_eq!(world.graph.get(world.sub_sector_at(tile)).unwrap().kind, kind::LAND);
            world.step();
            world.step();
            let sub: SubSector = *world.graph.get(world.sub_sector_at(tile)).unwrap();
            assert_eq!((sub.kind, sub.tiles), (kind::BUILDING, 9), "its footprint");
            assert!(!world.graph.upkeep, "done");
            let index = world.index_of(building).unwrap();
            world.units[crate::map::index(index)].hit_points = 0;
            world.kill(index);
            world.step();
            assert_eq!(world.graph.get(world.sub_sector_at(tile)).unwrap().kind, kind::LAND);
            labels(&mut world)
        };
        assert_eq!(run(), run());
    }

    /// A building made anew is gained before the old one is killed, and the first request sets
    /// the time: one a priest turns, one given to another player and one a tech makes another
    /// class are cut again after the delay (NeoEE, hunt game 40005: turned at 11233, cut at
    /// 11433), and one still being built, which nobody gains, at the next tick, by the old
    /// unit's kill.
    #[test]
    fn a_building_made_anew_is_cut_again_after_the_delay() {
        for way in 0..3u8 {
            for begun in [false, true] {
                let mut fixture = Fixture::sized(32);
                fixture.players = 3;
                fixture.classes[4].blocks = true;
                fixture.classes[4].unit_class = 2;
                fixture.classes.push(fixture.classes[4]);
                let class = i32::try_from(fixture.classes.len() - 1).unwrap();
                let mut world = fixture.world(5);
                let id = world.spawn(2, 4, 20.5, 20.5, None).unwrap();
                world.step();
                let index = world.index_of(id).unwrap();
                (world.unit_mut(index).foundation, world.unit_mut(index).begun) = (begun, begun);
                world.build_sub_sectors();
                world.graph.pending = [0; super::SECTOR_WORDS];
                world.graph.upkeep = false;
                world.added.ticking = true;
                match way {
                    0 => assert!(world.convert(index, 1).is_some(), "turned"),
                    1 => world.set_owner(index, 1),
                    _ => assert!(world.convert_units(2, 4, class).is_none(), "no tech of it"),
                }
                assert!(world.graph.upkeep, "way {way}: asked for");
                let delay = world.speed_delay(super::UPKEEP_DELAY_MILLISECONDS);
                let wait = if begun { 1 } else { delay };
                let due = world.now_milliseconds() + wait;
                assert_eq!(world.graph.upkeep_at, due, "way {way}, begun {begun}");
            }
        }
    }

    /// A gate finished, or made another class by a tech, is cut again at the next tick, as
    /// `OnUnitGained` (00555ce7) asks for unit class 25; a wall beside it waits the delay.
    #[test]
    fn a_gate_gained_is_cut_again_at_once() {
        for gate in [false, true] {
            let mut fixture = Fixture::sized(32);
            fixture.classes[4].blocks = true;
            fixture.classes[4].unit_class = if gate { 25 } else { 2 };
            let mut world = fixture.world(5);
            let id = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
            world.build_sub_sectors();
            let index = world.index_of(id).unwrap();
            for finishing in [false, true] {
                world.graph.upkeep = false;
                if finishing {
                    world.unit_mut(index).foundation = true;
                    world.gain_part(index);
                } else {
                    world.gain_queues_sectors(index);
                }
                let delay = world.speed_delay(super::UPKEEP_DELAY_MILLISECONDS);
                let due = world.now_milliseconds() + if gate { 1 } else { delay };
                assert_eq!(world.graph.upkeep_at, due, "gate {gate}, finishing {finishing}");
            }
        }
    }

    /// What `FUN_0041b9c9` asks of a blocking object (0041baa3..0041bac2): a mine without hit
    /// points, struck by the citizen working it, still cuts its own sub-sector, being of unit
    /// class 1; any other object without them does not, nor does a foundation still to begin,
    /// which queues no sector either (`FUN_004288a7`); a begun one does both.
    #[test]
    fn a_struck_mine_stays_in_the_graph_and_an_unbegun_site_stays_out() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(5);
        let object = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let index = world.index_of(object).unwrap();
        let kind_now = |world: &mut World<'_>| {
            world.build_sub_sectors();
            world.graph.get(world.sub_sector_at((20, 20))).unwrap().kind
        };
        assert_eq!(kind_now(&mut world), kind::BUILDING);
        let unit = world.unit_mut(index);
        (unit.hit_points, unit.foundation, unit.begun) = (1, true, false);
        assert_eq!(kind_now(&mut world), kind::LAND, "a site still to begin");
        world.graph.upkeep = false;
        world.queue_sub_sectors(index, true);
        assert!(!world.graph.upkeep, "nothing queued for it");
        world.unit_mut(index).begun = true;
        assert_eq!(kind_now(&mut world), kind::BUILDING, "begun");
        world.queue_sub_sectors(index, true);
        assert!(world.graph.upkeep, "queued");
        let unit = world.unit_mut(index);
        (unit.hit_points, unit.foundation) = (0, false);
        assert_eq!(kind_now(&mut world), kind::LAND, "a building without hit points");
        world.stats_mut(1, 4).unit_class = super::RESOURCE_CLASS;
        assert_eq!(kind_now(&mut world), kind::BUILDING, "a mine without hit points");
    }

    /// An Airport lists its runway's tiles with its own (`ListFootprintTiles_00635629`), so the
    /// sectors its runway alone reaches are cut again too, the lowest first (emulator game 332:
    /// one at (71, 123) runs down over row 119, and NeoEE cuts sector (5, 9) at 377175 ms and
    /// its own (5, 10) at 377325, where the port cut (5, 10) at 377175). A plain building of
    /// its size there queues its own sector alone.
    #[test]
    fn an_airport_queues_the_sectors_its_runway_crosses() {
        let mut fixture = Fixture::sized(64);
        while fixture.classes.len() <= 0x42 {
            fixture.classes.push(fixture.classes[4]);
        }
        let mut world = fixture.world(5);
        world.stats_mut(1, 0x42).blocks = true;
        world.stats_mut(1, 4).blocks = true;
        world.build_sub_sectors();
        let side = world.graph.sector_side;
        // The first row of a sector above the middle, whence the runway runs down.
        let row = 64 / side + 2;
        #[allow(clippy::cast_precision_loss, reason = "a small tile")]
        let edge = (row * side) as f32 + 1.5;
        let queued = |world: &mut World<'_>, class: u16| {
            let id = world.spawn(1, class, 65.5, edge, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.graph.pending = [0; super::SECTOR_WORDS];
            world.queue_sub_sectors(index, true);
            let unit = *world.unit(id).unwrap();
            let sectors: Vec<_> = core::iter::from_fn(|| world.graph.take_pending()).collect();
            (world.runway(&unit).1, sectors)
        };
        let column = u16::try_from(64 / side).unwrap();
        let (_, plain) = queued(&mut world, 4);
        let row = u16::try_from(row).unwrap();
        assert_eq!(plain, [(column, row)], "its own");
        let (layout, sectors) = queued(&mut world, 0x42);
        assert_eq!(layout, crate::behavior::airports::layout::SOUTH, "down to the centre");
        assert_eq!(sectors, [(column, row - 1), (column, row)], "the runway's first");
    }

    /// A building on a shore's shallow tile, whose value is negative (kind 8), makes the tile a
    /// building's as it does on dry land (0041bfdf sets 8, then 0041c0ae sets 12), as the Dock
    /// at (74, 48) of the hunt's game 50005 does in NeoEE at tick 1251.
    #[test]
    fn a_building_takes_the_shallows_it_stands_on() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(5);
        assert!(world.map_mut().set_class(20, 20, super::TILE_CLASS_SHALLOW));
        world.analyze_map();
        world.build_sub_sectors();
        let kind_now =
            |world: &World<'_>| world.graph.get(world.sub_sector_at((20, 20))).unwrap().kind;
        assert_eq!(kind_now(&world), 8, "a shore's shallow tile");
        world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        world.build_sub_sectors();
        assert_eq!(kind_now(&world), kind::BUILDING, "under the building");
    }

    /// Two buildings sharing tiles: `FUN_0041b9c9` takes the first blocking object of a tile's
    /// list, the newest listed, so the shared tiles key the building listed last, whatever its
    /// slot. Listed in slot order, the later slot wins; listed again (as a relisting stamps it),
    /// the earlier slot takes the shared tiles back, and the tiles only it covers stay its own.
    #[test]
    fn a_shared_tile_goes_to_the_object_listed_last() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].blocks = true;
        let mut world = fixture.world(5);
        let first = world.spawn(1, 4, 20.5, 20.5, None).unwrap();
        let second = world.spawn(1, 4, 21.5, 20.5, None).unwrap();
        let (a, b) = (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        assert!(a < b, "slot order");
        let key_at = |world: &World<'_>, tile: (u32, u32)| {
            let sub = world.graph.get(world.sub_sector_at(tile)).unwrap();
            assert_eq!(sub.kind, kind::BUILDING, "a building's tile");
            u32::from(sub.key)
        };
        world.units[crate::map::index(a)].listed = 1;
        world.units[crate::map::index(b)].listed = 2;
        world.build_sub_sectors();
        assert_eq!(key_at(&world, (20, 20)), b, "the later listing");
        assert_eq!(key_at(&world, (19, 20)), a, "only the first covers it");
        world.units[crate::map::index(a)].listed = 3;
        world.build_sub_sectors();
        assert_eq!(key_at(&world, (20, 20)), a, "listed again, first in the list");
        assert_eq!(key_at(&world, (22, 20)), b, "only the second covers it");
    }

    /// A lake of deep water at 30..36 by 30..36, a lone shallow tile at (20, 20) and a tree at
    /// (24, 40): a lake tile on its rim counts the five shore tiles around it (three land tiles
    /// beside it, two rim tiles), -60; the next ring in counts the three rim tiles beside it,
    /// 30; the middle none. Their path kinds are 10, 11 and 2; the lone shallow tile, a shore
    /// tile beside no water-area shore, is -10 and kind 8. The tree gives ten to the nine land
    /// tiles around it. Every land tile is one land group, the lake one water group, and land
    /// tiles have no water group. Two builds agree.
    #[test]
    fn shore_values_pick_path_kinds_and_groups_join_path_areas() {
        let run = || {
            let mut fixture = Fixture::sized(32);
            let mut world = fixture.world(5);
            for (x, y) in (30..36).flat_map(|x| (30..36).map(move |y| (x, y))) {
                assert!(world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER));
            }
            assert!(world.map_mut().set_class(20, 20, 10));
            world.analyze_map();
            world.spawn(0, 3, 24.5, 40.5, None).unwrap();
            let labels = labels(&mut world);
            let side = world.map().side();
            let sub = |x: u32, y: u32| *world.graph.get(labels[(y * side + x) as usize]).unwrap();
            let values = [(30, 33), (31, 33), (33, 33), (20, 20), (24, 40), (25, 41), (26, 40)]
                .map(|(x, y)| world.map().value(x, y));
            assert_eq!(values, [-60, 30, 0, -10, 10, 10, 0]);
            let kinds = [(30, 33), (31, 33), (33, 33), (20, 20)].map(|(x, y)| sub(x, y).kind);
            assert_eq!(kinds, [10, 11, kind::WATER, 8]);
            let groups = |x: u32, y: u32| world.path_area_groups((x, y));
            let (west, east, lake) = (groups(20, 33), groups(45, 33), groups(33, 33));
            assert!(west.1 != 0 && west.1 == east.1, "one land group");
            assert_eq!((west.0, east.0), (0, 0), "no ship crosses land");
            assert!(lake.0 != 0, "the lake's water group");
            assert_eq!(lake.0, groups(30, 33).0, "one water group for the lake");
            (labels, values, world.graph.group_counts)
        };
        assert_eq!(run(), run());
    }

    /// A group's flood passes a corner only beside a side it takes (0042a78b): a tile of land in
    /// a lake's corner with a tree on both its land sides touches the land at three corners
    /// alone, and is a land group of its own; with one tree gone it is the land's. In a hunted
    /// game (seed 20001) such a tile, (75, 83), kept the original's Dock off (74, 81), where the
    /// port laid it.
    #[test]
    fn a_group_passes_no_corner_between_a_tree_and_water() {
        let groups = |trees: &[(u16, u16)]| {
            let mut fixture = Fixture::sized(32);
            fixture.classes[3].unit_class = 1;
            fixture.classes[3].resource_type = 3; // wood
            fixture.classes[3].blocks = true;
            fixture.classes[3].resource_amount = 5;
            let mut world = fixture.world(5);
            for (x, y) in (30..36).flat_map(|x| (30..36).map(move |y| (x, y))) {
                if (x, y) != (30, 30) {
                    assert!(world.map_mut().set_class(x, y, TILE_CLASS_DEEP_WATER));
                }
            }
            world.analyze_map();
            for (x, y) in trees {
                world.spawn(0, 3, f32::from(*x) + 0.5, f32::from(*y) + 0.5, None).unwrap();
            }
            let _ = labels(&mut world);
            [(30, 30), (29, 29), (20, 33)].map(|tile| world.path_area_groups(tile).1)
        };
        let [corner, beside, land] = groups(&[(29, 30), (30, 29)]);
        assert!(corner != 0 && land != 0 && beside == land, "each in a group");
        assert_ne!(corner, land, "no way past the trees' corners");
        let [corner, beside, land] = groups(&[(29, 30)]);
        assert!(corner == land && beside == land, "joined by its open side");
    }

    /// A lake walled by cliffs (`FUN_004282b8`'s second list, `+0x2c`): its edge tiles touch
    /// only water and cliff, so none is a shore tile; each counts ten for each cliff-bound
    /// neighbour (`FUN_00426577`), so the lake's values are all positive, as the original
    /// writes them, where taking the cliffs for land made its edge negative.
    #[test]
    fn a_lake_walled_by_cliffs_has_no_shore() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        for (x, y) in (29..37).flat_map(|x| (29..37).map(move |y| (x, y))) {
            let lake = (30..36).contains(&x) && (30..36).contains(&y);
            let class = if lake { TILE_CLASS_DEEP_WATER } else { crate::map::TILE_CLASS_CLIFF };
            assert!(world.map_mut().set_class(x, y, class));
        }
        world.analyze_map();
        world.spawn(0, 3, 24.5, 40.5, None).unwrap();
        let _ = labels(&mut world);
        let values = [(30, 33), (31, 33), (33, 33), (30, 30), (31, 31)]
            .map(|(x, y)| world.map().value(x, y));
        assert_eq!(values, [20, 30, 0, 20, 50]);
        let lake = (30..36).flat_map(|x| (30..36).map(move |y| (x, y)));
        assert!(lake.clone().all(|(x, y)| world.map().value(x, y) >= 0), "no shore tile");
    }

    /// The allowance table by movement kind (`BuildTileAllowanceTable`): a ship of kind 0 enters
    /// every water kind, of kind 1 not the shore tiles (10, 8), of kind 2 neither the shore nor
    /// the tiles beside it (11, 9); a class of the gate set may pass gates.
    #[test]
    fn the_movement_kind_keeps_ships_off_the_shore() {
        let mut ship = crate::classes::Class::default();
        (ship.passes[1], ship.passes[10]) = (true, true);
        let water = |kind: i32| {
            let class = crate::classes::Class { movement_kind: kind, ..ship };
            let table = crate::routes::allowance(&class, false);
            [2, 7, 8, 9, 10, 11].map(|k| table[k])
        };
        assert_eq!(water(0), [true; 6]);
        assert_eq!(water(1), [true, true, false, true, false, true]);
        assert_eq!(water(2), [true, true, false, false, false, false]);
        let land = crate::classes::Class { passes: [true; 12], ..Default::default() };
        assert!(crate::routes::allowance(&land, true)[usize::from(kind::GATE)]);
        assert!(!crate::routes::allowance(&land, false)[usize::from(kind::GATE)]);
    }
}
