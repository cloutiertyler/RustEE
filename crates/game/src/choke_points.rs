//! The choke points (`EEAIChokePoint`, 0x80 bytes; `notes/computer_players.md` 3.3.16): open
//! land squeezed between two different obstacles (water, the map's edge, forests), which the
//! continent manager finds once, right after the path areas and the forests (`FUN_00427d42` →
//! `FUN_0042340f`), and which the computer players' placement test keeps buildings out of.
//!
//! **The grids** (`FUN_00420844` with `FUN_00420a98`, cached once in `DAT_008cf568`) **[sure]**:
//! every tile of the `N × N` grid gets a value and a label. A tile off the map is an obstacle
//! (value 54) labelled −1; a tile of an area that is neither land nor cliffs (water, the edge)
//! is an obstacle labelled with its area's serial (`+0x60`, its id); a land or cliff tile with
//! nothing of resource kind wood in its object list (`FUN_0042ca21`) is open, value 0 and label
//! 0; one with a tree is an obstacle labelled with its forest's serial, 0 for a forest under 7
//! tiles, and its area's serial when no forest holds it (`FUN_00425cc3`).
//!
//! **The smoothing** (`FUN_00420711`, `EEAIChokeSmooth` 00420554) **[sure]**: `n − 1` passes,
//! `n` 4, 5, 6 or 7 as the map's height (`+0x1816f4`) is under 43, 59, 106 or not. Each pass
//! starts its output from the obstacles (54) and, for every open cell off the grid's border
//! (`x` from 1, and in each `y` from 1), sums the previous pass's values over the 3 × 3 block,
//! the previous pass's obstacles left out but on the first pass; the cell takes the truncated
//! mean (0 when nothing was summed). Within the block, a neighbour with a value not 0 hands its
//! label on (the last such one is kept), and when that label and the cell's are both not 0 and
//! the neighbour was marked by an earlier pass or the labels differ, the cell is marked. An
//! unlabelled cell with a sum not 0 takes the kept label at once, so later cells of the pass
//! see it. So labels spread from the obstacles into the open land, and a cell is marked where
//! two spreads meet.
//!
//! **The floods** (`FUN_00420946`, the goal `EEAIAStarChokePointGoal` 00414dfd..004151cc on the
//! search machine 00420b76..004213e9) **[sure]**: the scan runs `x` from `N − 1` down and, in
//! each, `y` from `N − 1` down; a marked open cell in no choke point yet seeds a flood over the
//! marked open cells, every diagonal allowed (the machine's corner flag `+0x1c` stays clear).
//! The machine keeps a stack (`FUN_0042047c` pushes on `+0x20`, `FUN_004204cd` pops it): each
//! cell popped tests its sides N, W, E, S, pushing the accepted new ones in that order, then
//! the diagonals NW, NE, SE, SW, and goes to the front of the closed list (`FUN_0041a092`).
//! Each accepted cell's label goes into a vector, sorted and made unique (`FUN_00416995`,
//! `FUN_00415102`, `FUN_004d043b`). `FUN_00414f0c` makes the choke point: the id (the goal's
//! `+0x68`, from 1), its points in the closed list's order, so the first is the last cell
//! expanded, whose area becomes the choke point's (`+0x7c`), and the labels (`+0x6c`). In id
//! order each takes the next serial (`DAT_00917ccc`) and is filed (`AddChokePoint` 00422d7b:
//! the table `+0xa0` by id, its id on its area's continent's list `+0x7c`).
//!
//! **The pruning** (`FUN_00427dff`) **[sure]**: the edge areas (kind 4) are listed; each choke
//! point from the last id that comes within one tile of an edge area (slot 7, 0041143b: the
//! least squared distance from one of the area's points to the nearest point of the other's
//! hull, 1 or less) counts, over its labels' records (`FUN_004111f6`, by serial: an area or a
//! forest; −1 finds none), every edge area other than the record that comes within one tile of
//! the record's hull. A choke point with a count above 0 and at least its label count less one
//! is taken out of the serial map and the table (its id stays on the continent's list, which
//! skips it) and deleted: a gap between the edge and obstacles that touch the edge is no choke.
//!
//! **Asked** (`GetChokePointAt_004257c2`): the continent at the tile, when land (`+0xd8` 1),
//! walks its choke point ids from the last and answers the first whose hull and points hold
//! the tile. As choke points never share a tile, the port keeps the id on the tile
//! (`Tile::choke`) and asks the record's area and life.
//!
//! Like the other map analysis records these are derived: neither saved nor hashed, and built
//! afresh with the sub-sectors. The original's serials matter only as distinct labels; the port
//! gives an area its id and a forest the serial after the areas', hills' and path areas'
//! (`FUN_004240d3`), as the original does.

use crate::continents::{CLIFF, EDGE, LAND};
use crate::world::World;
use rts_engine::points::{Hull, Sorted, squared};

/// Choke point records a world holds, ids `1..CHOKE_POINTS_MAX` past which
/// the game stops.
pub const CHOKE_POINTS_MAX: usize = 1024;
/// The labels a record keeps , past which the game stops. A choke point of a game against NeoEE had 28.
pub const LABELS_MAX: usize = 128;
/// An obstacle's value (`0x36`).
const OBSTACLE: u32 = 0x36;
/// A forest under this many tiles labels its trees 0 (`FUN_00420a98`: `+0x1c < 7`).
const FOREST_TILES_MIN: u32 = 7;
/// The label of a tile off the map (`FUN_00420a98`: no tile, −1).
const OFF_MAP: i32 = -1;
/// The squared distance within which two records touch (`FUN_00427dff`: `cmp eax, 1; jle`).
const TOUCH_SQUARED: i64 = 1;
/// The edge tiles the pruning keeps: four sides of the largest grid, twice over.
const EDGE_TILES_MAX: usize = 8 * rts_engine::map::SIDE_MAX as usize;
/// A hull's points: each column's lowest and highest, and the chain's scratch.
const EXTREMES_MAX: usize = 2 * rts_engine::map::SIDE_MAX as usize + 1;

/// The scratch word of each cell during the analysis (the path storage's `cost` grid): the
/// label in the low 16 bits (`0xffff` for −1), two value fields of 6 bits, the marks of the
/// earlier passes and of this one, the obstacle bit and the tree bit.
const LABEL_BITS: u32 = 0xffff;
const VALUE_SHIFT: [u32; 2] = [16, 22];
const VALUE_BITS: u32 = 0x3f;
const MARKED: u32 = 1 << 28;
const MARKED_NOW: u32 = 1 << 29;
const BLOCKED: u32 = 1 << 30;
const TREE: u32 = 1 << 31;
const _: () = assert!(OBSTACLE <= VALUE_BITS, "values fit their field");
const _: () = assert!(VALUE_SHIFT[1] + 6 <= 28, "the value fields sit below the flags");
const _: () = assert!(CHOKE_POINTS_MAX <= u16::MAX as usize, "ids are 16 bits");

/// The eight neighbours in the machine's order: the sides N, W, E, S, then NW, NE, SE, SW.
const NEIGHBOURS: [(i32, i32); 8] =
    [(0, -1), (-1, 0), (1, 0), (0, 1), (-1, -1), (1, -1), (1, 1), (-1, 1)];

/// One choke point (`EEAIChokePoint`): its area (`+0x7c`), its tile count, the box of its
/// tiles `(x_min, y_min, x_max, y_max)`, its first point (the last cell its flood expanded),
/// the sorted labels of its tiles (`+0x6c`) and whether the pruning left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChokePoint {
    pub area: u16,
    pub tiles: u32,
    pub bounds: [u16; 4],
    pub first: (u16, u16),
    labels: [i32; LABELS_MAX],
    label_count: u8,
    live: bool,
}

impl ChokePoint {
    const EMPTY: ChokePoint = ChokePoint {
        area: 0,
        tiles: 0,
        bounds: [u16::MAX, u16::MAX, 0, 0],
        first: (0, 0),
        labels: [0; LABELS_MAX],
        label_count: 0,
        live: false,
    };

    /// The labels of its tiles, ascending.
    pub fn labels(&self) -> &[i32] {
        let labels = &self.labels[..usize::from(self.label_count)];
        assert!(labels.windows(2).all(|w| w[0] < w[1]), "sorted and distinct");
        assert!(!self.live || self.tiles > 0, "a live choke point has tiles");
        labels
    }

    pub fn live(&self) -> bool {
        assert!(!self.live || self.tiles > 0, "a live choke point has tiles");
        assert!(!self.live || self.area != 0, "a live choke point lies in an area");
        self.live
    }
}

/// The choke points by id (the manager's table `+0xa0`) and the last id given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChokePoints {
    records: [ChokePoint; CHOKE_POINTS_MAX],
    count: u16,
}

impl ChokePoints {
    /// One more record than it holds, for `crate::world::fields`' tests.
    #[cfg(test)]
    pub(crate) fn mark_one(&mut self) {
        self.count += 1;
    }

    /// What decides later play (`crate::world::fields`): the records up to the last one given,
    /// free ones among them, which the next takes in turn.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let ChokePoints { records, count } = self;
        let used = &records[..=usize::from(*count)];
        assert!(used.len() <= records.len(), "ids of the table");
        assert!(!used[0].live, "id 0 is none");
        used
    }

    #[allow(clippy::large_stack_arrays, reason = "the world's one table, made once")]
    pub const EMPTY: ChokePoints =
        ChokePoints { records: [ChokePoint::EMPTY; CHOKE_POINTS_MAX], count: 0 };

    /// The live choke point `id`.
    pub fn get(&self, id: u16) -> Option<&ChokePoint> {
        let found = self.records.get(usize::from(id)).filter(|c| id != 0 && c.live());
        assert!(found.is_none_or(|c| c.tiles > 0), "a live choke point has tiles");
        assert!(id <= self.count || found.is_none(), "ids given so far");
        found
    }

    /// The highest id given since the last build (pruned ones included).
    pub fn count(&self) -> u16 {
        assert!(usize::from(self.count) < CHOKE_POINTS_MAX, "ids stay under the bound");
        self.count
    }

    /// Puts the table back as [`ChokePoints::EMPTY`], in place, whatever it held.
    pub(crate) fn reset(&mut self) {
        self.records.fill(ChokePoint::EMPTY);
        self.count = 0;
        assert!(self.records.iter().all(|c| !c.live), "cleared");
    }

    fn clear(&mut self) {
        let used = usize::from(self.count) + 1;
        self.records[..used].fill(ChokePoint::EMPTY);
        self.count = 0;
        assert!(self.records.iter().all(|c| !c.live), "cleared");
    }
}

/// The number of passes `FUN_0042340f` asks for, by the map's height (`+0x1816f4`).
pub fn passes(height: u32) -> u32 {
    let passes = match height {
        ..43 => 4,
        43..59 => 5,
        59..106 => 6,
        _ => 7,
    };
    assert!((4..=7).contains(&passes), "four to seven");
    assert!(height >= 106 || passes < 7, "the largest only for the largest maps");
    passes
}

/// A label as the scratch word keeps it.
fn pack_label(label: i32) -> u32 {
    let packed =
        if label == OFF_MAP { LABEL_BITS } else { u32::try_from(label).expect("a serial") };
    assert!(packed <= LABEL_BITS, "a label fits 16 bits");
    assert!(label != OFF_MAP || packed == LABEL_BITS, "−1 is all ones");
    packed
}

/// A label from the scratch word.
fn unpack_label(word: u32) -> i32 {
    let bits = word & LABEL_BITS;
    let label = if bits == LABEL_BITS { OFF_MAP } else { i32::try_from(bits).expect("16 bits") };
    assert!(label >= OFF_MAP, "a serial or −1");
    assert!(label < 0x1_0000, "16 bits");
    label
}

/// A cell's value in field `field` (0 or 1): an obstacle's is always 54.
fn value(word: u32, field: usize) -> u32 {
    assert!(field < 2, "two fields");
    if word & BLOCKED != 0 {
        return OBSTACLE;
    }
    let value = word >> VALUE_SHIFT[field] & VALUE_BITS;
    assert!(value <= OBSTACLE, "a mean of values up to 54");
    value
}

/// `word` with field `field` set to `value`.
fn with_value(word: u32, field: usize, value: u32) -> u32 {
    assert!(field < 2 && value <= OBSTACLE, "a field and a value");
    let cleared = word & !(VALUE_BITS << VALUE_SHIFT[field]);
    let set = cleared | value << VALUE_SHIFT[field];
    assert_eq!(set >> VALUE_SHIFT[field] & VALUE_BITS, value, "stored");
    set
}

/// The labels' serials (`+0x60`) as the analysis numbers them: areas from 1, then hills, path
/// areas and forests (`FUN_00423452`, `FUN_00423c9d`, `FUN_004240d3`).
#[derive(Clone, Copy, Debug)]
struct Serials {
    areas: i32,
    forests_after: i32,
    forests: i32,
}

impl Serials {
    fn forest(&self, id: u16) -> i32 {
        assert!(id != 0 && i32::from(id) <= self.forests, "a forest's id");
        let serial = self.forests_after + i32::from(id);
        assert!(serial > self.areas, "after the areas'");
        serial
    }

    /// The record a label names (`FUN_004111f6`): an area or a forest, none for −1 or 0.
    fn record(&self, label: i32) -> Record {
        let record = if (1..=self.areas).contains(&label) {
            Record::Area(u16::try_from(label).expect("an area id"))
        } else if (self.forests_after + 1..=self.forests_after + self.forests).contains(&label) {
            Record::Forest(u16::try_from(label - self.forests_after).expect("a forest id"))
        } else {
            Record::None
        };
        assert!(label > 0 || record == Record::None, "−1 and 0 name nothing");
        assert!(self.forests_after >= self.areas, "forests follow the areas");
        record
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Record {
    None,
    Area(u16),
    Forest(u16),
}

impl World<'_> {
    /// The choke points (`crate::choke_points`).
    pub fn choke_points(&self) -> &ChokePoints {
        assert!(self.choke_points.count() == 0 || self.graph.built, "built with the sub-sectors");
        assert!(usize::from(self.choke_points.count()) < CHOKE_POINTS_MAX, "bounded");
        self.choke_points
    }

    /// `GetChokePointAt_004257c2`: the choke point holding `tile` when the tile's area is land,
    /// 0 for none.
    pub fn choke_point_at(&self, (x, y): (u32, u32)) -> u16 {
        let area = self.area_at((x, y));
        let land = self.continents.area(area).is_some_and(|a| a.kind == LAND);
        let id = self.map.choke(x, y);
        let found = land && self.choke_points.get(id).is_some_and(|c| c.area == area);
        assert!(id == 0 || area != 0, "a choke point lies in an area");
        assert!(!found || id != 0, "found by its label");
        if found { id } else { 0 }
    }

    /// The centroid of choke point `id`'s hull (`+0x44`, `U2DPolygon::ComputeCentroid`
    /// 004161b8 over the hull of each column's lowest and highest tile), `None` for a choke
    /// point the pruning took out or never made.
    pub fn choke_point_centroid(&self, id: u16) -> Option<(i32, i32)> {
        let record = *self.choke_points.get(id)?;
        let mut points = [(0i32, 0i32); EXTREMES_MAX];
        let count = self.extremes(record.bounds, &|w, x, y| w.map.choke(x, y) == id, &mut points);
        let mut vertices = [(0i32, 0i32); EXTREMES_MAX];
        let centroid = Hull::of(&Sorted::new(&points[..count]), &mut vertices).centroid();
        assert!(count > 0, "a live choke point has tiles");
        assert!(i32::from(record.bounds[0]) - 1 <= centroid.0, "about inside its box");
        Some(centroid)
    }

    /// The analysis (`FUN_0042340f`; see the module's notes), run when the sub-sectors are
    /// built, after the forests. The path storage's `cost` grid holds each cell's word and its
    /// `parent` grid the floods' stack and the edge tiles.
    pub(crate) fn build_choke_points(&mut self) {
        let side = self.map.side();
        self.choke_points.clear();
        self.map.clear_chokes();
        let cells = crate::map::index(side * side);
        assert!(self.path.cost.len() >= cells, "a word a cell");
        assert!(self.path.parent.len() >= cells, "a stack entry a cell");
        let serials = Serials {
            areas: i32::from(self.continents.count()),
            forests_after: i32::from(self.continents.count())
                + i32::from(self.continents.hill_count())
                + i32::from(self.path_areas.next().saturating_sub(1)),
            forests: i32::from(self.forests.count()),
        };
        self.label_cells(&serials);
        let passes = passes(self.map.dimensions().1);
        for pass in 1..passes {
            self.smooth(pass, pass == 1);
        }
        self.flood_choke_points();
        self.prune_choke_points(&serials);
    }

    /// The cells' words (`FUN_00420844`): the trees first, then each cell's obstacle bit and
    /// label, with both value fields 0.
    fn label_cells(&mut self, serials: &Serials) {
        let side = self.map.side();
        let cells = crate::map::index(side * side);
        self.path.cost[..cells].fill(0);
        // `FUN_0042ca21`: anything of resource kind wood in the tile's object list. The port
        // asks the units standing as the path kinds do (`crate::subsectors`).
        for index in 0..self.unit_count {
            let unit = self.units[crate::map::index(index)];
            let class = self.kind(unit.owner, unit.class);
            let standing = !unit.held && (unit.alive || class.resource_type > 0);
            if class.resource_type != 3 || !standing {
                continue;
            }
            let size = class.tile_size.clamp(1, 16);
            let corner = unit.corner(size);
            for x in corner.0..(corner.0 + size).min(side) {
                for y in corner.1..(corner.1 + size).min(side) {
                    self.path.cost[crate::map::index(x * side + y)] |= TREE;
                }
            }
        }
        for x in 0..side {
            for y in 0..side {
                let at = crate::map::index(x * side + y);
                let (blocked, label) = self.cell_label(serials, (x, y), self.path.cost[at] & TREE);
                self.path.cost[at] |= pack_label(label) | if blocked { BLOCKED } else { 0 };
            }
        }
        assert!(self.path.cost[..cells].iter().all(|w| w & (MARKED | MARKED_NOW) == 0));
        assert!(side == 0 || self.path.cost[0] & BLOCKED != 0, "the corner is never open land");
    }

    /// `FUN_00420a98` for tile `(x, y)`: whether it is an obstacle, and its label.
    fn cell_label(&self, serials: &Serials, (x, y): (u32, u32), tree: u32) -> (bool, i32) {
        if self.map.tile(x, y).is_none() {
            return (true, OFF_MAP);
        }
        let area = self.area_at((x, y));
        let Some(record) = self.continents.area(area) else {
            // The original reads a null continent here; the port takes the tile as a nameless
            // obstacle **[port]**.
            return (true, 0);
        };
        if record.kind != LAND && record.kind != CLIFF {
            return (true, i32::from(area));
        }
        if tree == 0 {
            return (false, 0);
        }
        let label = match self.forests.get(self.map.forest(x, y)) {
            None => i32::from(area),
            Some(forest) if forest.tiles < FOREST_TILES_MIN => 0,
            Some(_) => serials.forest(self.map.forest(x, y)),
        };
        assert!(label >= 0, "a serial or 0");
        assert!(area != 0, "an area's tile");
        (true, label)
    }

    /// One pass of `EEAIChokeSmooth` (00420554): `pass` picks the fields (odd passes read the
    /// first and write the second); `first` counts the obstacles in every block.
    fn smooth(&mut self, pass: u32, first: bool) {
        let side = self.map.side();
        let cells = crate::map::index(side * side);
        let (read, write) = if pass % 2 == 1 { (0, 1) } else { (1, 0) };
        // The marks this pass makes start as the earlier passes' (`_Dst` copied from
        // `DAT_008cf570`), and are read only after it.
        for word in &mut self.path.cost[..cells] {
            *word = if *word & MARKED != 0 { *word | MARKED_NOW } else { *word & !MARKED_NOW };
        }
        let mut kept = 0u32;
        for x in 1..side.saturating_sub(1) {
            for y in 1..side - 1 {
                let at = crate::map::index(x * side + y);
                let word = self.path.cost[at];
                if word & BLOCKED != 0 {
                    continue;
                }
                let (mut sum, mut count, mut marked) = (0u32, 0u32, false);
                for nx in x - 1..=x + 1 {
                    for ny in y - 1..=y + 1 {
                        let next = self.path.cost[crate::map::index(nx * side + ny)];
                        let v = value(next, read);
                        if v == OBSTACLE && !first {
                            continue;
                        }
                        sum += v;
                        count += 1;
                        if v == 0 {
                            continue;
                        }
                        kept = next & LABEL_BITS;
                        let own = self.path.cost[at] & LABEL_BITS;
                        if kept != 0 && own != 0 && (next & MARKED != 0 || kept != own) {
                            marked = true;
                        }
                    }
                }
                let mut word = self.path.cost[at];
                if marked {
                    word |= MARKED_NOW;
                }
                if sum != 0 && word & LABEL_BITS == 0 {
                    word |= kept;
                }
                let mean = sum.checked_div(count).unwrap_or(0);
                self.path.cost[at] = with_value(word, write, mean);
            }
        }
        for word in &mut self.path.cost[..cells] {
            *word = if *word & MARKED_NOW != 0 { *word | MARKED } else { *word };
        }
        assert!(self.path.cost[..cells].iter().all(|w| w & MARKED_NOW == 0 || w & MARKED != 0));
        assert!(pass >= 1, "passes count from 1");
    }

    /// Whether the flood takes cell `(x, y)` (`FUN_0041506c`): on the grid, marked and open.
    fn choke_cell(&self, (x, y): (i64, i64)) -> bool {
        let side = i64::from(self.map.side());
        if !(0..side).contains(&x) || !(0..side).contains(&y) {
            return false;
        }
        let word = self.path.cost[usize::try_from(x * side + y).expect("on the grid")];
        let taken = word & MARKED != 0 && word & BLOCKED == 0;
        assert!(!taken || unpack_label(word) != 0, "a marked cell has a label");
        assert!(x < side && y < side, "a cell of the grid");
        taken
    }

    /// The floods' scan (`FUN_00420946`): one choke point for each group of marked open cells.
    fn flood_choke_points(&mut self) {
        let side = self.map.side();
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                let (sx, sy) = (i64::from(x), i64::from(y));
                if !self.choke_cell((sx, sy)) || self.map.choke(x, y) != 0 {
                    continue;
                }
                let held = usize::from(self.choke_points.count);
                crate::room::place("choke points", held, CHOKE_POINTS_MAX - 1);
                self.choke_points.count += 1;
                let id = self.choke_points.count;
                self.flood_choke_point((x, y), id);
            }
        }
        assert!(usize::from(self.choke_points.count) < CHOKE_POINTS_MAX, "bounded");
        assert!(side == 0 || self.map.choke(0, 0) == 0, "the corner is never a choke point");
    }

    /// One flood from `seed` (`FUN_00420c5f`, `FUN_00414e7b`, `FUN_00414f0c`), its cells
    /// labelled `id`, its record made.
    fn flood_choke_point(&mut self, seed: (u32, u32), id: u16) {
        let side = self.map.side();
        let cells = side * side;
        let mut record = ChokePoint { live: true, ..ChokePoint::EMPTY };
        let mut labels = [0i32; LABELS_MAX];
        let mut label_count = 0usize;
        let mut take = |world: &mut World<'_>, (x, y): (u32, u32), top: usize| -> usize {
            world.map.set_choke(x, y, id);
            world.path.parent[top] = x * side + y;
            let label = unpack_label(world.path.cost[crate::map::index(x * side + y)]);
            match labels[..label_count].binary_search(&label) {
                Ok(_) => {}
                Err(at) => {
                    crate::room::place("labels of a choke point", label_count, LABELS_MAX);
                    labels.copy_within(at..label_count, at + 1);
                    labels[at] = label;
                    label_count += 1;
                }
            }
            top + 1
        };
        let mut top = take(self, seed, 0);
        let mut last = seed;
        for _ in 0..cells {
            if top == 0 {
                break;
            }
            top -= 1;
            let k = self.path.parent[top];
            let (x, y) = (k / side, k % side);
            last = (x, y);
            record.tiles += 1;
            let (bx, by) = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
            let b = record.bounds;
            record.bounds = [b[0].min(bx), b[1].min(by), b[2].max(bx), b[3].max(by)];
            for (dx, dy) in NEIGHBOURS {
                let next = (i64::from(x) + i64::from(dx), i64::from(y) + i64::from(dy));
                if !self.choke_cell(next) {
                    continue;
                }
                let tile = (u32::try_from(next.0).expect("on"), u32::try_from(next.1).expect("on"));
                if self.map.choke(tile.0, tile.1) == 0 {
                    top = take(self, tile, top);
                }
            }
        }
        assert_eq!(top, 0, "every cell is pushed once");
        record.first =
            (u16::try_from(last.0).expect("a tile"), u16::try_from(last.1).expect("a tile"));
        record.area = self.area_at(last);
        record.labels = labels;
        record.label_count = u8::try_from(label_count).expect("bounded");
        assert!(record.tiles > 0 && record.area != 0, "a choke point of land");
        self.choke_points.records[usize::from(id)] = record;
    }
}

/// The pruning's tables: the edge tiles (in the path storage's `parent` grid, each
/// `area << 18 | x << 9 | y`), and for each record how many edge areas touch it, plus one
/// (0 until asked).
struct Pruning {
    edge_tiles: usize,
    areas: [u8; crate::continents::AREAS_MAX],
    forests: [u8; crate::forest_areas::FORESTS_MAX],
}

const _: () = assert!(rts_engine::map::SIDE_MAX <= 1 << 9, "x and y take 9 bits each");
const _: () = assert!(crate::continents::AREAS_MAX <= 1 << 14, "an area takes the rest");

impl World<'_> {
    /// `FUN_00427dff`: the choke points by the map's edge that obstacles touching the edge
    /// close off are deleted (see the module's notes).
    fn prune_choke_points(&mut self, serials: &Serials) {
        let side = self.map.side();
        let mut pruning = Pruning {
            edge_tiles: 0,
            areas: [0; crate::continents::AREAS_MAX],
            forests: [0; crate::forest_areas::FORESTS_MAX],
        };
        for x in 0..side {
            for y in 0..side {
                let area = self.area_at((x, y));
                let edge = self.continents.area(area).is_some_and(|a| a.kind == EDGE);
                if edge {
                    let tile = u32::from(area) << 18 | x << 9 | y;
                    let most = EDGE_TILES_MAX.min(self.path.parent.len());
                    let listed = &mut self.path.parent[..most];
                    crate::room::push("tiles at the edge", listed, &mut pruning.edge_tiles, tile);
                }
            }
        }
        if pruning.edge_tiles == 0 {
            return;
        }
        for id in (1..=self.choke_points.count).rev() {
            let record = self.choke_points.records[usize::from(id)];
            assert!(record.live, "nothing is pruned twice");
            let mut points = [(0i32, 0i32); EXTREMES_MAX];
            let count =
                self.extremes(record.bounds, &|w, x, y| w.map.choke(x, y) == id, &mut points);
            let mut vertices = [(0i32, 0i32); EXTREMES_MAX];
            let hull = Hull::of(&Sorted::new(&points[..count]), &mut vertices);
            if !self.edge_touches(&pruning, None, hull.vertices()) {
                continue;
            }
            let mut touching = 0u32;
            for &label in record.labels() {
                touching += self.touching_edges(&mut pruning, serials.record(label));
            }
            let labels = u32::from(record.label_count);
            if touching > 0 && touching >= labels.wrapping_sub(1) {
                self.choke_points.records[usize::from(id)].live = false;
            }
        }
        assert!(pruning.edge_tiles <= self.path.parent.len(), "the edge tiles fit the grid");
        assert!(usize::from(self.choke_points.count) < CHOKE_POINTS_MAX, "bounded");
    }

    /// Each column's lowest and highest tile of `bounds` that `holds`, sorted, into `points`;
    /// returns how many (the original's hull is built from these, `GetOnlyExtremeEdgePoints`).
    fn extremes(
        &self,
        bounds: [u16; 4],
        holds: &dyn Fn(&World<'_>, u32, u32) -> bool,
        points: &mut [(i32, i32); EXTREMES_MAX],
    ) -> usize {
        let mut count = 0usize;
        for x in u32::from(bounds[0])..=u32::from(bounds[2]) {
            let mut column =
                (u32::from(bounds[1])..=u32::from(bounds[3])).filter(|&y| holds(self, x, y));
            let Some(low) = column.next() else { continue };
            let high = column.last().unwrap_or(low);
            let to = |v: u32| i32::try_from(v).expect("a tile");
            points[count] = (to(x), to(low));
            count += 1;
            if high != low {
                points[count] = (to(x), to(high));
                count += 1;
            }
        }
        assert!(count < EXTREMES_MAX, "two a column and the scratch");
        assert!(bounds[0] <= bounds[2] || count == 0, "an empty box holds nothing");
        count
    }

    /// Slot 7 (`0041143b`) of the edge area `edge` (every edge area for `None`) against a
    /// hull: whether one of the area's tiles lies within one tile of the hull's nearest point.
    fn edge_touches(&self, pruning: &Pruning, edge: Option<u16>, vertices: &[(i32, i32)]) -> bool {
        let edges = &self.path.parent[..pruning.edge_tiles];
        let touches = edges.iter().any(|&packed| {
            let area = u16::try_from(packed >> 18).expect("an area id");
            let point = (
                i32::try_from(packed >> 9 & 0x1ff).expect("x"),
                i32::try_from(packed & 0x1ff).expect("y"),
            );
            let near = crate::herds::closest_on_hull(vertices, point);
            edge.is_none_or(|e| e == area) && squared(point, near) <= TOUCH_SQUARED
        });
        assert!(!vertices.is_empty(), "a hull of a record with tiles");
        assert!(pruning.edge_tiles > 0, "an edge to touch");
        touches
    }

    /// How many edge areas other than `record` come within one tile of its hull (the inner
    /// loop of `FUN_00427dff`), counted once a record.
    fn touching_edges(&self, pruning: &mut Pruning, record: Record) -> u32 {
        let cached = match record {
            Record::None => return 0,
            Record::Area(id) => pruning.areas[usize::from(id)],
            Record::Forest(id) => pruning.forests[usize::from(id)],
        };
        if cached != 0 {
            return u32::from(cached - 1);
        }
        let mut points = [(0i32, 0i32); EXTREMES_MAX];
        let count = match record {
            Record::Area(id) => {
                let b = self.continents.area(id).expect("a labelled area").bounds;
                let holds = move |w: &World<'_>, x: u32, y: u32| w.area_at((x, y)) == id;
                self.extremes([b.0, b.1, b.2, b.3], &holds, &mut points)
            }
            Record::Forest(id) => {
                let b = self.forests.get(id).expect("a forest at the analysis").bounds;
                let holds = move |w: &World<'_>, x: u32, y: u32| w.map.forest(x, y) == id;
                self.extremes(b, &holds, &mut points)
            }
            Record::None => unreachable!("answered above"),
        };
        let mut vertices = [(0i32, 0i32); EXTREMES_MAX];
        let hull = Hull::of(&Sorted::new(&points[..count]), &mut vertices);
        let mut edges = [0u16; 128];
        let mut edge_count = 0usize;
        for &packed in &self.path.parent[..pruning.edge_tiles] {
            let area = u16::try_from(packed >> 18).expect("an area id");
            if !edges[..edge_count].contains(&area) {
                crate::room::push("areas at the edge", &mut edges, &mut edge_count, area);
            }
        }
        let mut touching = 0u8;
        for &edge in &edges[..edge_count] {
            if record != Record::Area(edge)
                && self.edge_touches(pruning, Some(edge), hull.vertices())
            {
                touching += 1;
            }
        }
        match record {
            Record::Area(id) => pruning.areas[usize::from(id)] = touching + 1,
            Record::Forest(id) => pruning.forests[usize::from(id)] = touching + 1,
            Record::None => {}
        }
        assert!(usize::from(touching) <= edge_count, "each edge area once");
        assert!(count > 0, "a record with tiles");
        u32::from(touching)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A 32-tile world whose class 3 is a tree (wood, unit class 1, blocking), with trees on
    /// `tiles` and the map analysed again.
    fn wooded<'a>(fixture: &'a mut Fixture, tiles: &[(u32, u32)]) -> World<'a> {
        *fixture = Fixture::sized(16);
        fixture.classes[3].unit_class = 1;
        fixture.classes[3].resource_type = 3;
        fixture.classes[3].blocks = true;
        fixture.classes[3].resource_amount = 5;
        let mut world = fixture.world(1);
        for (x, y) in tiles {
            #[allow(clippy::cast_precision_loss, reason = "small tiles")]
            world.spawn(0, 3, *x as f32 + 0.5, *y as f32 + 0.5, None).unwrap();
        }
        world.build_sub_sectors();
        world
    }

    /// A block of trees, columns `xs` by rows `ys`.
    fn block(
        xs: core::ops::RangeInclusive<u32>,
        ys: core::ops::RangeInclusive<u32>,
    ) -> Vec<(u32, u32)> {
        xs.flat_map(|x| ys.clone().map(move |y| (x, y))).collect()
    }

    /// `FUN_0042340f`: the passes by the map's height, 4 under 43, 5 under 59, 6 under 106 and 7
    /// past (`iVar1 < 0x4c || iVar1 < 0x6a` is one test).
    #[test]
    fn the_passes_follow_the_maps_height() {
        assert_eq!(
            [42, 43, 58, 59, 75, 76, 105, 106, 255].map(super::passes),
            [4, 5, 5, 6, 6, 6, 6, 7, 7]
        );
    }

    /// The labels' scratch form keeps −1 apart from every serial.
    #[test]
    fn labels_survive_the_scratch_word() {
        for label in [-1, 0, 1, 300, 0xfffe] {
            assert_eq!(super::unpack_label(super::pack_label(label)), label);
        }
    }

    /// Two forests of fifteen trees three columns apart: their labels spread into the gap from
    /// both sides, so after the third pass the two columns where they meet (15 and 16) are
    /// marked and flooded into one choke point of the land, which the placement test's zone
    /// finds; a tree's tile and the open land beyond the forests are in none. With one forest
    /// the gap is no choke point.
    #[test]
    fn a_gap_between_two_forests_is_a_choke_point() {
        let mut fixture = Fixture::new();
        let mut trees = block(12..=14, 13..=17);
        trees.extend(block(18..=20, 13..=17));
        let world = wooded(&mut fixture, &trees);
        let id = world.choke_point_at((15, 15));
        assert_ne!(id, 0, "the gap is a choke point");
        assert_eq!(world.choke_point_at((16, 15)), id, "both columns where the spreads meet");
        assert_eq!(world.choke_point_at((17, 15)), 0, "the column beside the second forest");
        assert_eq!(world.choke_point_at((13, 15)), 0, "a tree's tile is an obstacle");
        let record = world.choke_points().get(id).unwrap();
        assert_eq!(record.area, world.area_at((15, 15)));
        assert_eq!(record.labels().len(), 2, "between the two forests: {:?}", record.labels());
        assert!(record.bounds[0] == 15 && record.bounds[2] == 16, "{:?}", record.bounds);

        let mut fixture = Fixture::new();
        let world = wooded(&mut fixture, &block(12..=14, 13..=17));
        assert_eq!(world.choke_point_at((15, 15)), 0, "one forest makes no gap");
        assert_eq!(world.choke_point_at((16, 15)), 0);
    }

    /// A forest under seven tiles labels its trees 0 (`FUN_00420a98`), so two small groves
    /// make no choke point between them however close they stand.
    #[test]
    fn small_forests_name_no_obstacle() {
        let mut fixture = Fixture::new();
        let mut trees = block(13..=14, 14..=16);
        trees.extend(block(17..=18, 14..=16));
        let world = wooded(&mut fixture, &trees);
        assert_eq!(world.forests().get(1).unwrap().tiles, 6);
        assert_eq!(world.choke_point_at((15, 15)), 0);
        assert_eq!(world.choke_point_at((16, 15)), 0);
    }

    /// A choke point keeps every label its cells have, a hundred here, as the original's vector
    /// does.
    #[test]
    fn a_choke_point_keeps_a_hundred_labels() {
        let mut fixture = Fixture::new();
        let mut world = wooded(&mut fixture, &[]);
        let side = world.map().side();
        world.path.cost.fill(0);
        for (label, (x, y)) in (1i32..).zip(block(11..=20, 11..=20)) {
            let word = super::MARKED | super::pack_label(label);
            world.path.cost[crate::map::index(x * side + y)] = word;
        }
        world.choke_points.count = 1;
        world.flood_choke_point((11, 11), 1);
        let record = world.choke_points().get(1).unwrap();
        assert_eq!(record.tiles, 100, "every marked cell");
        assert_eq!(record.labels(), (1i32..=100).collect::<Vec<_>>(), "in order");
    }

    /// The analysis is a function of the map: built twice, the labels and records agree.
    #[test]
    fn the_analysis_is_repeatable() {
        let mut fixture = Fixture::new();
        let mut trees = block(12..=14, 13..=17);
        trees.extend(block(18..=20, 9..=12));
        let mut world = wooded(&mut fixture, &trees);
        let side = world.map().side();
        let labels = |w: &World<'_>| -> Vec<u16> {
            (0..side)
                .flat_map(|x| (0..side).map(move |y| (x, y)))
                .map(|(x, y)| w.map().choke(x, y))
                .collect()
        };
        let (first, records) = (labels(&world), world.choke_points().clone());
        world.build_sub_sectors();
        assert_eq!(labels(&world), first);
        assert_eq!(*world.choke_points(), records);
    }
}
