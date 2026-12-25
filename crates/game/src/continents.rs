//! The land and water areas of the map (`EEAIContinentManager`, 00917bc8;
//! `notes/movement.md` 2.1.1): every tile on the map labelled with the connected area it
//! belongs to, as the continent manager's map analysis labels it (`FUN_00426a47` →
//! `FUN_00423452`), the areas' kinds, sizes and bounds, and which areas touch
//! (`FUN_004235f0`).
//!
//! The analysis runs when a map is made or loaded, before the first tick, from the tiles'
//! classes and the map's shape alone: units play no part, so nothing in play changes it. The
//! port runs it in `World::new` and again on [`crate::world::World::analyze_map`] after a tool
//! or a test repaints classes. The labels live in the tiles (`rts_engine::map::Tile::area`)
//! and the records here; both are derived from the map, so neither is saved nor hashed.
//!
//! How the original labels (each claim in the notes): it scans the tiles from the last
//! column down, and each row from the last down; a tile on the map with no label seeds a flood
//! (an A* search with no reachable goal, `EEAIAStarContinentGoal`). The seed picks the flood's
//! kind (`FUN_00419b8a`): an edge-line tile makes an edge area, deep water (class 1) water,
//! a cliff (class 9) a cliff area, anything else land, shallow water included. Land and water
//! floods step diagonally only past an accepted side tile (the machine's corner rule, set for
//! them, `FUN_00429f27`); cliff and edge floods step diagonally freely. Each flood's tiles take
//! the next id, from 1.
//!
//! **Hills** (`FUN_00423c9d`, `EEAIAStarHillGoal`): after the areas, the same scan seeds a
//! flood from every tile not yet in a hill, outside water areas, that is not a cliff and stands
//! above elevation level 3 (its lowest corner over half the height scale, floored); the flood
//! takes the connected tiles of the seed's area that pass the same test, diagonals freely, and
//! they become a hill with the next id, from 1. Only the computer players read hills.

use crate::map::{Map, TILE_CLASS_CLIFF, TILE_CLASS_DEEP_WATER};
use rts_engine::scalar::X87;

/// Area kinds (`EEAIContinent+0xd8`, the goal's `+0x50`).
pub const LAND: u8 = 1;
pub const WATER: u8 = 2;
pub const CLIFF: u8 = 3;
pub const EDGE: u8 = 4;

/// Areas a map may hold, ids `1..AREAS_MAX`. Past them the game stops: the original's vector
/// grows, its ids wrap at 65 536.
pub const AREAS_MAX: usize = 1024;
/// Pairs of touching areas the table holds, past which the game stops (the original keeps an
/// id × id matrix).
pub const PAIRS_MAX: usize = 2048;
/// Hills a map may hold, ids `1..HILLS_MAX`. Past them the game stops. A Huge random map for ten
/// players had more than 255.
pub const HILLS_MAX: usize = 4096;
/// A hill's tiles stand above this elevation level (`FUN_0041aeac`: `3 < level`).
const HILL_LEVEL_ABOVE: i32 = 3;
/// The level's rounding margin (`_DAT_00825f50`, the `f32` nearest 1e-5).
const LEVEL_MARGIN: f32 = 1e-5;
const _: () = assert!(AREAS_MAX <= 1 << 10, "the forests' codes keep an area's id in ten bits");
const _: () = assert!(AREAS_MAX <= PAIRS_MAX, "room for each area's own pair");

/// The eight neighbours in the flood machine's order: N, W, E, S, then NW, NE, SE, SW, each
/// diagonal with the two sides its corner rule asks for (indexes into the first four).
const SIDES: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];
const CORNERS: [((i32, i32), usize, usize); 4] =
    [((-1, -1), 0, 1), ((1, -1), 0, 2), ((1, 1), 2, 3), ((-1, 1), 3, 1)];

/// One area (`EEAIContinent`): its kind, its tile count (`+0x1c`) and the box of its tiles,
/// `(x_min, y_min, x_max, y_max)` inclusive (`EEAIArea::UpdateBounds`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub kind: u8,
    pub tiles: u32,
    pub bounds: (u16, u16, u16, u16),
}

/// One hill (`EEAIHill`, kind 7 at `+0x64`): the area it lies in (`+0x68`), its tile count
/// and the box of its tiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hill {
    pub area: u16,
    pub tiles: u32,
    pub bounds: (u16, u16, u16, u16),
}

/// The continent manager's areas: records by id (index 0 unused), the totals of water tiles
/// (`+0x11c`) and of all others (`+0x120`), the touching pairs, sorted, and the hills by id
/// (`+0x90`).
#[derive(Clone, Debug, PartialEq)]
pub struct Continents {
    areas: [Area; AREAS_MAX],
    count: u16,
    hills: [Hill; HILLS_MAX],
    hill_count: u16,
    pub water_tiles: u32,
    pub other_tiles: u32,
    pairs: [(u16, u16); PAIRS_MAX],
    pair_count: u32,
}

impl Continents {
    /// What decides later play (`crate::world::fields`): the areas, hills and pairs up to their
    /// counts, and the totals.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Continents {
            areas,
            count,
            hills,
            hill_count,
            water_tiles,
            other_tiles,
            pairs,
            pair_count,
        } = self;
        assert!(usize::from(*count) < areas.len(), "ids of the table");
        assert!(usize::from(*hill_count) < hills.len(), "ids of the table");
        let used = (&areas[..=usize::from(*count)], &hills[..=usize::from(*hill_count)]);
        (used, &pairs[..crate::map::index(*pair_count)], (water_tiles, other_tiles))
    }

    #[allow(clippy::large_stack_arrays, reason = "built once, in the caller's tables")]
    pub const EMPTY: Continents = Continents {
        areas: [Area { kind: 0, tiles: 0, bounds: (0, 0, 0, 0) }; AREAS_MAX],
        count: 0,
        hills: [Hill { area: 0, tiles: 0, bounds: (0, 0, 0, 0) }; HILLS_MAX],
        hill_count: 0,
        water_tiles: 0,
        other_tiles: 0,
        pairs: [(0, 0); PAIRS_MAX],
        pair_count: 0,
    };

    /// Areas labelled, ids `1..=count()`.
    pub fn count(&self) -> u16 {
        assert!(usize::from(self.count) < AREAS_MAX, "within the table");
        self.count
    }

    /// The area `id`, `None` for 0 or an id never given.
    pub fn area(&self, id: u16) -> Option<&Area> {
        let found = (id != 0 && id <= self.count).then(|| &self.areas[usize::from(id)]);
        assert!(found.is_none_or(|a| a.tiles > 0), "a labelled area has tiles");
        found
    }

    /// Hills labelled, ids `1..=hill_count()`.
    pub fn hill_count(&self) -> u16 {
        assert!(usize::from(self.hill_count) < HILLS_MAX, "within the table");
        self.hill_count
    }

    /// The hill `id`, `None` for 0 or an id never given.
    pub fn hill(&self, id: u16) -> Option<&Hill> {
        let found = (id != 0 && id <= self.hill_count).then(|| &self.hills[usize::from(id)]);
        assert!(found.is_none_or(|h| h.tiles > 0 && h.area != 0), "a hill has tiles");
        found
    }

    /// Whether areas `a` and `b` touch (the matrix at `+0xfc`): an area touches itself; two
    /// areas touch when a tile of one lies west of or north of a tile of the other (the side
    /// neighbours `x − 1` and `y − 1`) and neither tile is an edge area's.
    pub fn adjacent(&self, a: u16, b: u16) -> bool {
        let key = (a.min(b), a.max(b));
        let pairs = &self.pairs[..crate::map::index(self.pair_count)];
        let found = pairs.binary_search(&key).is_ok();
        assert!(!found || key.0 != 0, "no pair names area 0");
        found
    }

    /// The areas touching area `area`, itself among them, in the order their readers meet them,
    /// the lowest id first: `CollectAdjacentIds` (00425541, and 0042559f, which leaves the area
    /// itself out) pushes the ids from the last down, and its callers walk that list from its
    /// back.
    pub fn touching(&self, area: u16) -> impl Iterator<Item = u16> + '_ {
        assert!(area != 0, "an area");
        assert!(area <= self.count, "a labelled one");
        (1..=self.count).filter(move |id| self.adjacent(area, *id))
    }

    /// Labels `map` and rebuilds the records (`FUN_00423452`, `FUN_004235f0`). `queue` is
    /// scratch of at least the map's tiles (the path storage's cost grid serves).
    pub fn build(&mut self, map: &mut Map<'_>, queue: &mut [u32]) {
        let side = map.side();
        assert!(queue.len() >= crate::map::index(side * side), "a queue for the largest flood");
        map.clear_areas();
        self.count = 0;
        self.water_tiles = 0;
        self.other_tiles = 0;
        self.pair_count = 0;
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                if map.tile(x, y).is_some() && map.area(x, y) == 0 {
                    self.flood(map, queue, (x, y));
                }
            }
        }
        self.link(map);
        self.build_hills(map, queue);
        assert!(usize::from(self.count) < AREAS_MAX, "ids within the table");
        assert!(self.count > 0 || side == 0, "a map has an area");
    }

    /// The hills (`FUN_00423c9d`), scanned as the areas are: a tile of a land, cliff or edge
    /// area, in no hill yet, that [`hill_tile`] takes, seeds a flood of the tiles of its area
    /// that it takes too, all eight neighbours tried (the hill machine leaves the corner rule
    /// off).
    fn build_hills(&mut self, map: &mut Map<'_>, queue: &mut [u32]) {
        let side = map.side();
        map.clear_hills();
        self.hill_count = 0;
        for x in (0..side).rev() {
            for y in (0..side).rev() {
                let area = map.area(x, y);
                let land = self.area(area).is_some_and(|a| a.kind != WATER);
                if land && map.hill(x, y) == 0 && hill_tile(map, x, y) {
                    self.flood_hill(map, queue, (x, y), area);
                }
            }
        }
        assert!(usize::from(self.hill_count) < HILLS_MAX, "ids within the table");
        assert!(self.hill_count == 0 || self.count > 0, "a hill lies in an area");
    }

    /// One hill from `seed`, in area `area` (`RunSearch_00429a67`, `CollectTiles`,
    /// `CreateHill`).
    fn flood_hill(&mut self, map: &mut Map<'_>, queue: &mut [u32], seed: (u32, u32), area: u16) {
        let side = map.side();
        crate::room::place("hills", usize::from(self.hill_count), HILLS_MAX - 1);
        self.hill_count += 1;
        let id = self.hill_count;
        let mut record = Area { bounds: (u16::MAX, u16::MAX, 0, 0), ..Area::default() };
        map.set_hill(seed.0, seed.1, id);
        queue[0] = seed.1 * side + seed.0;
        let (mut head, mut tail) = (0usize, 1usize);
        for _ in 0..side * side {
            if head == tail {
                break;
            }
            let k = queue[head];
            head += 1;
            let (tx, ty) = (k % side, k / side);
            grow(&mut record, tx, ty);
            for (dx, dy) in SIDES.into_iter().chain(CORNERS.map(|(step, _, _)| step)) {
                let (nx, ny) = (tx.wrapping_add_signed(dx), ty.wrapping_add_signed(dy));
                let takes = map.area(nx, ny) == area && map.hill(nx, ny) == 0;
                if takes && hill_tile(map, nx, ny) {
                    map.set_hill(nx, ny, id);
                    queue[tail] = ny * side + nx;
                    tail += 1;
                }
            }
        }
        assert_eq!(head, tail, "the flood ran to its end");
        let (tiles, bounds) = (record.tiles, record.bounds);
        self.hills[usize::from(id)] = Hill { area, tiles, bounds };
        assert!(record.tiles >= 1, "the seed is its own hill");
    }

    /// One flood from `seed`, its kind picked by the seed (`FUN_00419b8a` with no kind yet).
    fn flood(&mut self, map: &mut Map<'_>, queue: &mut [u32], (x, y): (u32, u32)) {
        let side = map.side();
        let kind = seed_kind(map, x, y);
        crate::room::place("areas of the map", usize::from(self.count), AREAS_MAX - 1);
        self.count += 1;
        let id = self.count;
        // Land and water floods keep the corner rule (the machine's `+0x1c`); the seed's test
        // in `FUN_00423452` clears it for a cliff tile or an edge line.
        let corner_rule = kind == LAND || kind == WATER;
        let mut record = Area { kind, tiles: 0, bounds: (u16::MAX, u16::MAX, 0, 0) };
        map.set_area(x, y, id);
        queue[0] = y * side + x;
        let (mut head, mut tail) = (0usize, 1usize);
        for _ in 0..side * side {
            if head == tail {
                break;
            }
            let k = queue[head];
            head += 1;
            let (tx, ty) = (k % side, k / side);
            grow(&mut record, tx, ty);
            let mut open = [false; 4];
            for (at, (dx, dy)) in SIDES.into_iter().enumerate() {
                open[at] = accepts(map, kind, tx, ty, dx, dy);
            }
            for (at, (dx, dy)) in SIDES.into_iter().enumerate() {
                if open[at] {
                    tail = enqueue(map, queue, tail, (tx, ty), (dx, dy), id);
                }
            }
            for ((dx, dy), first, second) in CORNERS {
                let allowed = !corner_rule || open[first] || open[second];
                if allowed && accepts(map, kind, tx, ty, dx, dy) {
                    tail = enqueue(map, queue, tail, (tx, ty), (dx, dy), id);
                }
            }
        }
        assert_eq!(head, tail, "the flood ran to its end");
        if kind == WATER {
            self.water_tiles += record.tiles;
        } else {
            self.other_tiles += record.tiles;
        }
        self.areas[usize::from(id)] = record;
        assert!(record.tiles >= 1, "the seed is its own area");
    }

    /// The touching pairs (`FUN_004235f0`'s first pass): each labelled tile's area with itself,
    /// and, unless the tile is an edge area's, with the different, labelled, non-edge areas of
    /// its neighbours at `x − 1` and `y − 1`.
    fn link(&mut self, map: &Map<'_>) {
        let side = map.side();
        for x in 0..side {
            for y in 0..side {
                let a = map.area(x, y);
                if a == 0 {
                    continue;
                }
                self.pair(a, a);
                if self.areas[usize::from(a)].kind == EDGE {
                    continue;
                }
                for (nx, ny) in [(x.wrapping_sub(1), y), (x, y.wrapping_sub(1))] {
                    let b = map.area(nx, ny);
                    let other = b != a && b != 0;
                    if other && self.areas[usize::from(b)].kind != EDGE {
                        self.pair(a, b);
                    }
                }
            }
        }
        assert!(self.pair_count as usize <= PAIRS_MAX, "within the table");
    }

    /// Notes that `a` and `b` touch, keeping the pairs sorted and unique.
    fn pair(&mut self, a: u16, b: u16) {
        let key = (a.min(b), a.max(b));
        let count = crate::map::index(self.pair_count);
        assert!(count <= self.pairs.len(), "a count within the list");
        let Err(at) = self.pairs[..count].binary_search(&key) else { return };
        crate::room::place("pairs of areas", count, PAIRS_MAX);
        self.pairs.copy_within(at..count, at + 1);
        self.pairs[at] = key;
        self.pair_count += 1;
        assert!(self.pairs[..=count].is_sorted(), "kept sorted");
    }
}

/// Whether tile `(x, y)` may be a hill's (`FUN_0041aeac`): on the map, not a cliff, and above
/// elevation level 3, the level being its lowest corner over half the map's height scale, plus
/// a margin, floored (`fistp`, then one less when that rounded up), on the x87 stack.
fn hill_tile(map: &Map<'_>, x: u32, y: u32) -> bool {
    let Some(tile) = map.tile(x, y) else { return false };
    let unit = X87::load(crate::combat::HEIGHT_SCALE) * X87::load(0.5);
    let value = X87::load(map.lowest(x, y)) / unit + X87::load(LEVEL_MARGIN);
    let rounded = value.round();
    let level = if value < X87::load_double(f64::from(rounded)) { rounded - 1 } else { rounded };
    assert!(level <= rounded, "a floor");
    assert!(value.double().is_finite(), "heights are finite");
    tile.class != TILE_CLASS_CLIFF && level > HILL_LEVEL_ABOVE
}

/// The kind a seed tile gives its flood (`FUN_00419b8a` with kind 0).
fn seed_kind(map: &Map<'_>, x: u32, y: u32) -> u8 {
    let class = map.tile(x, y).expect("a seed on the map").class;
    let kind = if map.edge_line(x, y) {
        EDGE
    } else if class == TILE_CLASS_DEEP_WATER {
        WATER
    } else if class == TILE_CLASS_CLIFF {
        CLIFF
    } else {
        LAND
    };
    assert!((LAND..=EDGE).contains(&kind), "one of the four kinds");
    kind
}

/// Whether a flood of `kind` takes the tile at `(x + dx, y + dy)` (`FUN_00419b8a`): land takes
/// any class but deep water and cliffs, water only deep water, a cliff area only cliffs, all
/// three off the edge lines; an edge area takes only edge-line tiles.
fn accepts(map: &Map<'_>, kind: u8, x: u32, y: u32, dx: i32, dy: i32) -> bool {
    let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
        return false;
    };
    let Some(tile) = map.tile(nx, ny) else { return false };
    let edge = map.edge_line(nx, ny);
    let class_fits = match kind {
        LAND => tile.class != TILE_CLASS_DEEP_WATER && tile.class != TILE_CLASS_CLIFF,
        WATER => tile.class == TILE_CLASS_DEEP_WATER,
        CLIFF => tile.class == TILE_CLASS_CLIFF,
        _ => true,
    };
    assert!((LAND..=EDGE).contains(&kind), "a flood's kind");
    class_fits && edge == (kind == EDGE)
}

/// Labels the neighbour at `(x + dx, y + dy)` with `id` and queues it when it has no label
/// yet; returns the queue's new tail.
fn enqueue(
    map: &mut Map<'_>,
    queue: &mut [u32],
    tail: usize,
    (x, y): (u32, u32),
    (dx, dy): (i32, i32),
    id: u16,
) -> usize {
    let (nx, ny) = (x.wrapping_add_signed(dx), y.wrapping_add_signed(dy));
    if map.area(nx, ny) != 0 {
        return tail;
    }
    let side = map.side();
    map.set_area(nx, ny, id);
    queue[tail] = ny * side + nx;
    assert!(tail < crate::map::index(side * side), "each tile queued once");
    tail + 1
}

/// Takes tile `(x, y)` into `record`'s count and box.
fn grow(record: &mut Area, x: u32, y: u32) {
    let (x, y) = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
    let (x_min, y_min, x_max, y_max) = record.bounds;
    record.bounds = (x_min.min(x), y_min.min(y), x_max.max(x), y_max.max(y));
    record.tiles += 1;
    assert!(record.bounds.0 <= record.bounds.2, "a box");
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{CLIFF, Continents, EDGE, LAND, WATER};
    use crate::map::{Map, Storage, TILE_CLASS_CLIFF, TILE_CLASS_DEEP_WATER, counts};
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    /// A flat `half`×`half` land map with `paint(x, y)` giving a tile's class.
    fn labelled(half: u32, paint: &dyn Fn(u32, u32) -> Option<u8>) -> (Vec<u16>, Box<Continents>) {
        let (tiles, vertices, seen) = counts(2 * half, 1);
        let mut tile_storage = vec![crate::map::Tile::default(); tiles as usize];
        let mut heights = vec![0.0; vertices as usize];
        let mut visibility = vec![0; seen as usize];
        let storage = Storage {
            tiles: &mut tile_storage,
            heights: &mut heights,
            visibility: &mut visibility,
        };
        let mut map = Map::flat(half, half, 1, 0, storage).unwrap();
        let side = map.side();
        for y in 0..side {
            for x in 0..side {
                if let (Some(class), Some(_)) = (paint(x, y), map.tile(x, y)) {
                    assert!(map.set_class(x, y, class));
                }
            }
        }
        let mut queue = vec![0u32; tiles as usize];
        let mut continents = Box::new(Continents::EMPTY);
        continents.build(&mut map, &mut queue);
        let labels = (0..side * side).map(|k| map.area(k % side, k / side)).collect();
        (labels, continents)
    }

    /// A 32 by 32 map (64-tile grid) split by a column of deep water at x = 32 and holding a
    /// cliff block: the edge lines are labelled first (the scan starts from the last column),
    /// the two banks are different land areas that both touch the water, the cliff is its own
    /// area inside the east bank, every tile on the map is labelled, and the kinds and tile
    /// totals add up. A second build gives the same labels.
    #[test]
    fn floods_split_land_water_cliffs_and_edges() {
        let paint = |x: u32, y: u32| match (x, y) {
            (32, _) => Some(TILE_CLASS_DEEP_WATER),
            (40..=42, 30..=32) => Some(TILE_CLASS_CLIFF),
            _ => None,
        };
        let (labels, areas) = labelled(32, &paint);
        let at = |x: u32, y: u32| labels[(y * 64 + x) as usize];
        let (west, east, water, cliff) = (at(20, 32), at(45, 32), at(32, 32), at(41, 31));
        assert_eq!(areas.area(west).unwrap().kind, LAND);
        assert_eq!(areas.area(east).unwrap().kind, LAND);
        assert_ne!(west, east, "the water splits the land");
        assert_eq!(areas.area(water).unwrap().kind, WATER);
        assert_eq!(areas.area(cliff).unwrap().kind, CLIFF);
        assert_eq!(areas.area(cliff).unwrap().tiles, 9);
        assert_eq!(areas.area(cliff).unwrap().bounds, (40, 30, 42, 32));
        assert!(areas.adjacent(west, water) && areas.adjacent(water, east));
        assert!(areas.adjacent(east, cliff) && !areas.adjacent(west, east));
        assert_eq!(areas.area(at(63, 32)).unwrap().kind, EDGE, "the east corner's edge line");
        assert!(east < west, "the scan starts from the last column");
        let on_map = u32::try_from(labels.iter().filter(|l| **l != 0).count()).unwrap();
        assert_eq!(areas.water_tiles + areas.other_tiles, on_map, "every tile counted once");
        let (again, _) = labelled(32, &paint);
        assert_eq!(labels, again, "one map, one labelling");
    }

    /// Land touching only at a corner: two land tiles meeting diagonally inside a block of
    /// water are two areas (the corner rule), while two cliff tiles meeting so are one.
    #[test]
    fn the_corner_rule_holds_for_land_but_not_cliffs() {
        let water = |x: u32, y: u32| match (x, y) {
            (30, 30) | (31, 31) => None,
            (29..=32, 29..=32) => Some(TILE_CLASS_DEEP_WATER),
            _ => None,
        };
        let (labels, areas) = labelled(32, &water);
        let at = |x: u32, y: u32| labels[(y * 64 + x) as usize];
        assert_ne!(at(30, 30), at(31, 31), "land cut at the corner");
        assert_eq!(areas.area(at(30, 30)).unwrap().tiles, 1);
        assert_eq!(areas.area(at(31, 31)).unwrap().tiles, 1);
        assert_eq!(at(31, 30), at(30, 31), "water steps past land only by a side");
        let cliffs = |x: u32, y: u32| match (x, y) {
            (30, 30) | (31, 31) => Some(TILE_CLASS_CLIFF),
            _ => None,
        };
        let (labels, areas) = labelled(32, &cliffs);
        let at = |x: u32, y: u32| labels[(y * 64 + x) as usize];
        assert_eq!(at(30, 30), at(31, 31), "cliffs step diagonally");
        assert_eq!(areas.area(at(30, 30)).unwrap().tiles, 2);
    }

    /// Hills: on a flat 64-tile map, the vertices of a block raised to level 5 (2.5 height
    /// scales) make the 4 by 4 tiles whose four corners are all raised one hill, and a second
    /// block a second; a raised tile painted as a cliff stays out of its hill, and tiles at level
    /// 3 make none. Ids follow the scan, from the last column. A second build agrees.
    #[test]
    fn raised_ground_makes_hills() {
        let build = || {
            let (tiles, vertices, seen) = counts(64, 1);
            let mut tile_storage = vec![crate::map::Tile::default(); tiles as usize];
            let mut heights = vec![0.0; vertices as usize];
            let mut visibility = vec![0; seen as usize];
            let storage = Storage {
                tiles: &mut tile_storage,
                heights: &mut heights,
                visibility: &mut visibility,
            };
            let mut map = Map::flat(32, 32, 1, 0, storage).unwrap();
            let raise = |map: &mut Map<'_>, (x0, y0): (u32, u32), level: f32| {
                for (x, y) in (x0..x0 + 5).flat_map(|x| (y0..y0 + 5).map(move |y| (x, y))) {
                    let height = level * 0.5 * crate::combat::HEIGHT_SCALE;
                    assert!(map.restore_height(y * 65 + x, height));
                }
            };
            raise(&mut map, (20, 30), 5.0);
            raise(&mut map, (40, 30), 5.0);
            raise(&mut map, (30, 40), 3.0);
            assert!(map.set_class(41, 31, TILE_CLASS_CLIFF));
            let mut queue = vec![0u32; tiles as usize];
            let mut continents = Box::new(Continents::EMPTY);
            continents.build(&mut map, &mut queue);
            let hills: Vec<u16> = (0..64 * 64).map(|k| map.hill(k % 64, k / 64)).collect();
            (hills, continents)
        };
        let (hills, continents) = build();
        let at = |x: u32, y: u32| hills[(y * 64 + x) as usize];
        assert_eq!(continents.hill_count(), 2);
        assert_eq!((at(42, 32), at(22, 32)), (1, 2), "the scan starts from the last column");
        let (first, second) = (continents.hill(1).unwrap(), continents.hill(2).unwrap());
        assert_eq!((first.tiles, first.bounds), (15, (40, 30, 43, 33)), "less the cliff");
        assert_eq!((second.tiles, second.bounds), (16, (20, 30, 23, 33)));
        assert_eq!(at(41, 31), 0, "a cliff is no hill's");
        assert_eq!(at(32, 42), 0, "level 3 is not above 3");
        assert_eq!(at(24, 32), 0, "a tile with a corner down");
        assert_eq!(build().0, hills, "one map, one set of hills");
    }

    /// A map with more hills than the table holds stops the game: one labelled as no hill would
    /// give a computer player's group fewer posts to draw among than the original's.
    #[test]
    #[should_panic(expected = "the hills are full: 4095, 4095 fit")]
    fn a_hill_past_the_last_place_stops_the_game() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(1);
        world.continents.hill_count = u16::try_from(super::HILLS_MAX - 1).unwrap();
        world.continents.flood_hill(&mut { world.map }, &mut [0; 144], (1, 1), 1);
    }
}
