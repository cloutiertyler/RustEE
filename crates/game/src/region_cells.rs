//! The region table's cells as chains (`crate::regions`): each cell's listed units in the order
//! they entered it, so a search of one cell walks only that cell's units.
//!
//! The port keeps the region table as stamps (`Unit::regioned`, ascending with each entry), and
//! a cell's vector is its units by ascending stamp. Finding them by stamp alone meant scanning
//! every unit the spatial grid holds near the cell and sorting them, which a projectile's step
//! (`FindReplacementTargetNearOldTarget_0061f6a4`, `crate::struck`) did over 21 by 21 tiles on
//! every update of every shot in flight. This index is derived from the stamps and kept in step
//! by `World::region_moved`, the one place a stamp is given or taken: a cell's first slot and
//! last slot, and each slot's next in its cell and the cell it is in. A new stamp is the largest given, so a unit
//! entering a cell goes to the chain's end, and the chain stays in ascending stamp order, the
//! original's vector order. It is never saved: a loaded world rebuilds it from the stamps
//! (`World::rebuild_lookups`), and `World::check_lookups` holds it to them.
//!
//! **Wide buildings.** A building's slot 32 (`AddUnitToGridCells_006368f4`, the five building
//! classes') appends it to every cell its footprint touches, `u+0x1c ..= u+0x1c + size − 1` and
//! the same in y, where any other class enters its anchor tile's cell alone (`006211ec`); slot 36
//! (006377b0) takes it out of each. One visit enters a building everywhere at once, so one stamp
//! orders it in every cell. A chain is therefore made of nodes: a slot's own, in its anchor's
//! cell, and for each further cell one of [`SPREAD_MAX`] spare nodes **[port: the original's
//! vectors grow]**. The target scan (`crate::behavior`), the ships' path smoothing and step
//! prices and the test of a place's neighbours look at every cell; the searches of
//! `crate::regions` keep a unit by its anchor tile and drop repeats, so they take a building
//! from its anchor's cell; the computer player's tests of whole cells
//! (`World::any_in_region_cells`) meet it in each.

use crate::units::UNIT_COUNT_MAX;
use crate::world::World;
use rts_engine::map::SIDE_MAX;

/// Region cells along a side of the largest map.
const SIDE: u32 = SIDE_MAX.div_ceil(crate::regions::REGION_TILES.unsigned_abs());
/// [`SIDE`] as the searches count cells.
#[allow(clippy::cast_possible_wrap, reason = "171 cells")]
pub(crate) const SIDE_CELLS: i32 = SIDE as i32;
/// Region cells on the largest map.
const CELL_COUNT: usize = (SIDE * SIDE) as usize;
/// A chain's end, and an empty cell's first slot.
pub(crate) const NONE: u32 = u32::MAX;
const SLOTS: usize = UNIT_COUNT_MAX as usize;

const _: () = assert!(SIDE * crate::regions::REGION_TILES.unsigned_abs() >= SIDE_MAX);
/// Spare nodes for the cells a wide building touches beyond its anchor's: more than twice the
/// cells of the largest map.
const SPREAD_MAX: usize = 1 << 16;
const NODES: usize = SLOTS + SPREAD_MAX;
/// The widest footprint a building has, in tiles.
const FOOTPRINT_MAX: i32 = 16;

const _: () = assert!(UNIT_COUNT_MAX < NONE, "no slot is the end");
const _: () = assert!(SPREAD_MAX > 2 * CELL_COUNT && NODES < NONE as usize);

/// The chains (see the module's note), in the caller's tables (`crate::world_tables`).
#[derive(Debug)]
pub struct Cells {
    first: [u32; CELL_COUNT],
    last: [u32; CELL_COUNT],
    /// By node: the node after it in its cell, and its cell.
    next: [u32; NODES],
    cell: [u32; NODES],
    /// By node: the same unit's next spare node; for a spare one not in use, the next such.
    more: [u32; NODES],
    /// By spare node: the unit's slot.
    slots: [u32; SPREAD_MAX],
    /// The first spare node given back, and how many were ever taken.
    free: u32,
    taken: u32,
}

/// The chains as [`Cells::decides`] compares them: which slots each cell lists, in order. The
/// nodes' own numbers depend on the order of entry and are left out.
#[derive(Clone, Copy)]
struct Chains<'t>(&'t Cells);

impl<'t> Chains<'t> {
    /// Every listing cell's number and its slots, one cell after the other.
    fn words(self) -> impl Iterator<Item = u32> + 't {
        let cells = self.0;
        let listing = (0u32..).take(CELL_COUNT).filter(|cell| cells.first(*cell) != NONE);
        listing.flat_map(move |cell| {
            let after = |node: &u32| Some(cells.next(*node)).filter(|next| *next != NONE);
            let nodes = core::iter::successors(Some(cells.first(cell)), after);
            core::iter::once(NONE - cell).chain(nodes.map(|node| cells.slot(node)))
        })
    }
}

impl core::fmt::Debug for Chains<'_> {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let hash = self.words().fold(0xcbf2_9ce4_8422_2325u64, |hash, word| {
            let mixed = (hash ^ u64::from(word)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            mixed ^ mixed >> 29
        });
        write!(out, "chains {hash:016x}")
    }
}

impl PartialEq for Chains<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.words().eq(other.words())
    }
}

impl Cells {
    /// Every cell empty.
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    pub(crate) const EMPTY: Cells = Cells {
        first: [NONE; CELL_COUNT],
        last: [NONE; CELL_COUNT],
        next: [NONE; NODES],
        cell: [NONE; NODES],
        more: [NONE; NODES],
        slots: [NONE; SPREAD_MAX],
        free: NONE,
        taken: 0,
    };

    /// What decides later play (`crate::world::fields`): every chain, in its order.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        assert_eq!(self.first.len(), self.last.len(), "a chain a cell");
        assert_eq!(self.next.len(), self.cell.len(), "a link a node");
        Chains(self)
    }

    /// Empties every cell, in place.
    pub(crate) fn reset(&mut self) {
        self.first.fill(NONE);
        self.last.fill(NONE);
        self.next.fill(NONE);
        self.cell.fill(NONE);
        self.more.fill(NONE);
        self.slots.fill(NONE);
        (self.free, self.taken) = (NONE, 0);
        assert!(self.first.iter().all(|f| *f == NONE), "every cell empty");
    }

    /// The cell holding tile `tile` (`y · 512 + x`): `(x / 3, y / 3)`.
    pub(crate) fn of_tile(tile: u32) -> u32 {
        assert!(tile < SIDE_MAX * SIDE_MAX, "a tile of the largest map");
        let side = crate::regions::REGION_TILES.unsigned_abs();
        let cell = (tile / SIDE_MAX / side) * SIDE + tile % SIDE_MAX / side;
        assert!((cell as usize) < CELL_COUNT, "a cell of the table");
        cell
    }

    /// The cell `(x, y)` in cells, `None` off the largest map.
    pub(crate) fn at(x: i32, y: i32) -> Option<u32> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        (x < SIDE && y < SIDE).then_some(y * SIDE + x)
    }

    /// The first node of cell `cell`'s chain, or [`NONE`]; [`Cells::slot`] gives its unit.
    pub(crate) fn first(&self, cell: u32) -> u32 {
        self.first[cell as usize]
    }

    /// The node after `node` in its cell's chain, or [`NONE`].
    pub(crate) fn next(&self, node: u32) -> u32 {
        self.next[node as usize]
    }

    /// The slot of the unit `node` lists.
    pub(crate) fn slot(&self, node: u32) -> u32 {
        match (node as usize).checked_sub(SLOTS) {
            None => node,
            Some(spare) => self.slots[spare],
        }
    }

    /// A spare node for unit `slot`, linked to its others. The game stops when every one is taken.
    fn spread(&mut self, slot: u32) -> u32 {
        let node = if self.free != NONE {
            let node = self.free;
            self.free = self.more[node as usize];
            node
        } else {
            crate::room::place("cells wide buildings touch", self.taken as usize, SPREAD_MAX);
            self.taken += 1;
            UNIT_COUNT_MAX + self.taken - 1
        };
        assert_eq!(self.cell[node as usize], NONE, "in no chain");
        self.slots[node as usize - SLOTS] = slot;
        self.more[node as usize] = self.more[slot as usize];
        self.more[slot as usize] = node;
        node
    }

    /// Takes unit `slot` out of every cell that lists it, keeping the others' order.
    fn leave(&mut self, slot: u32) {
        assert!((slot as usize) < SLOTS, "a unit's slot");
        self.remove(slot);
        let mut node = core::mem::replace(&mut self.more[slot as usize], NONE);
        for _ in 0..SPREAD_MAX {
            if node == NONE {
                break;
            }
            self.remove(node);
            let after = core::mem::replace(&mut self.more[node as usize], self.free);
            self.slots[node as usize - SLOTS] = NONE;
            self.free = node;
            node = after;
        }
        assert_eq!(node, NONE, "every node given back");
    }

    /// Puts node `slot` at the end of cell `cell`'s chain: the newest entry.
    fn append(&mut self, cell: u32, slot: u32) {
        assert_eq!(self.cell[slot as usize], NONE, "in no chain");
        assert_ne!(self.last[cell as usize], slot, "not already last");
        match self.last[cell as usize] {
            NONE => self.first[cell as usize] = slot,
            last => self.next[last as usize] = slot,
        }
        self.last[cell as usize] = slot;
        self.cell[slot as usize] = cell;
    }

    /// Takes node `slot` out of its cell's chain, keeping the others' order.
    fn remove(&mut self, slot: u32) {
        let cell = self.cell[slot as usize];
        assert_ne!(cell, NONE, "in a chain");
        let after = self.next[slot as usize];
        let mut previous = NONE;
        let mut at = self.first[cell as usize];
        for _ in 0..NODES {
            if at == slot || at == NONE {
                break;
            }
            previous = at;
            at = self.next[at as usize];
        }
        assert_eq!(at, slot, "the slot is in its cell's chain");
        match previous {
            NONE => self.first[cell as usize] = after,
            previous => self.next[previous as usize] = after,
        }
        if self.last[cell as usize] == slot {
            self.last[cell as usize] = previous;
        }
        self.next[slot as usize] = NONE;
        self.cell[slot as usize] = NONE;
    }

    /// Puts node `slot`, of stamp `stamp`, in cell `cell`'s chain after every slot of a lower stamp
    /// (`stamps` gives a slot's), as a loaded world's units are rebuilt in slot order.
    fn insert(&mut self, cell: u32, slot: u32, stamp: u32, stamps: impl Fn(u32) -> u32) {
        let mut previous = NONE;
        let mut at = self.first[cell as usize];
        for _ in 0..NODES {
            if at == NONE || stamps(self.slot(at)) > stamp {
                break;
            }
            previous = at;
            at = self.next[at as usize];
        }
        self.next[slot as usize] = at;
        match previous {
            NONE => self.first[cell as usize] = slot,
            previous => self.next[previous as usize] = slot,
        }
        if at == NONE {
            self.last[cell as usize] = slot;
        }
        self.cell[slot as usize] = cell;
        assert!(previous == NONE || stamps(self.slot(previous)) <= stamp, "after the lower stamps");
    }
}

/// A run of cells along each axis, inclusive: `(x, y)`.
pub(crate) type Span = ((i32, i32), (i32, i32));

/// Calls `visit` with each cell of `span` on the largest map but `anchor`, x outer and y inner.
fn each_spread((x, y): Span, anchor: u32, visit: &mut dyn FnMut(u32)) {
    assert!(x.0 <= x.1 && y.0 <= y.1, "a run");
    assert!(x.1 - x.0 <= FOOTPRINT_MAX && y.1 - y.0 <= FOOTPRINT_MAX, "a footprint");
    for cell_x in x.0..=x.1 {
        for cell_y in y.0..=y.1 {
            if let Some(cell) = Cells::at(cell_x, cell_y).filter(|cell| *cell != anchor) {
                visit(cell);
            }
        }
    }
}

impl World<'_> {
    /// The region cells unit `index`, on the map, is listed in: those its footprint touches for
    /// a building (`AddUnitToGridCells_006368f4`: the corner `(+0x1c, +0x20)` and that plus the
    /// size less one, divided by 3, held to the map), else its anchor tile's (`006211ec`).
    pub(crate) fn footprint_cells(&self, index: u32) -> Span {
        let tile = self.hot[crate::map::index(index)].tile;
        let unit = &self.units[crate::map::index(index)];
        assert!(tile < SIDE_MAX * SIDE_MAX, "on the map");
        let size = self.rules.classes[usize::from(unit.class)].tile_size;
        let wide = size > 1 && crate::units::is_building(self.class_of(unit));
        let over =
            if wide { i32::try_from(size).expect("small").min(FOOTPRINT_MAX) - 1 } else { 0 };
        let side = i32::try_from(self.map().side()).expect("a map side");
        let along = |low: u32| {
            let low = i32::try_from(low).expect("a tile of the map");
            let high = (low + over).min(side - 1).max(low);
            (low / crate::regions::REGION_TILES, high / crate::regions::REGION_TILES)
        };
        (along(tile % SIDE_MAX), along(tile / SIDE_MAX))
    }

    /// Unit `index`'s chain after its stamp went from `stamp` to its current one
    /// (`World::region_moved`): it leaves its old cell's chain when the stamp is taken or
    /// renewed, and joins its tile's cell's at the end with a renewed one.
    pub(crate) fn region_chain_moved(&mut self, index: u32, stamp: u32) {
        let now = self.units[crate::map::index(index)].regioned;
        if now == stamp {
            return;
        }
        if stamp != 0 {
            self.region_cells.leave(index);
        }
        if now != 0 {
            let anchor = Cells::of_tile(self.hot[crate::map::index(index)].tile);
            self.region_cells.append(anchor, index);
            let span = self.footprint_cells(index);
            each_spread(span, anchor, &mut |cell| {
                let node = self.region_cells.spread(index);
                self.region_cells.append(cell, node);
            });
        }
        assert!(now == 0 || now > stamp, "a renewed stamp is the newest");
    }

    /// Rebuilds every chain from the units' stamps, as a loaded world needs.
    pub(crate) fn rebuild_region_cells(&mut self) {
        self.region_cells.reset();
        for index in 0..self.unit_count {
            let stamp = self.units[crate::map::index(index)].regioned;
            let tile = self.hot[crate::map::index(index)].tile;
            if stamp == 0 || tile == crate::contacts::END {
                continue;
            }
            let span = self.footprint_cells(index);
            let units = &*self.units;
            let stamps = |slot: u32| units[crate::map::index(slot)].regioned;
            let cells = &mut *self.region_cells;
            cells.insert(Cells::of_tile(tile), index, stamp, stamps);
            each_spread(span, Cells::of_tile(tile), &mut |cell| {
                let node = cells.spread(index);
                cells.insert(cell, node, stamp, stamps);
            });
        }
        self.check_region_cells();
    }

    /// Asserts that the chains hold exactly the listed units, each once in its tile's cell and
    /// elsewhere by spare nodes alone, in ascending stamp order.
    pub(crate) fn check_region_cells(&self) {
        let listed = self.units[..crate::map::index(self.unit_count)]
            .iter()
            .zip(&self.hot[..crate::map::index(self.unit_count)])
            .filter(|(u, h)| u.regioned != 0 && h.tile != crate::contacts::END)
            .count();
        let mut chained = 0usize;
        for cell in 0..CELL_COUNT {
            let mut at = self.region_cells.first[cell];
            let mut stamp = 0;
            for _ in 0..self.unit_count {
                if at == NONE {
                    break;
                }
                let slot = self.region_cells.slot(at);
                let unit = &self.units[crate::map::index(slot)];
                let tile = self.hot[crate::map::index(slot)].tile;
                assert!(tile != crate::contacts::END, "a chained unit stands on a tile");
                let own = Cells::of_tile(tile) as usize == cell;
                assert_eq!(own, at == slot, "its own node in its tile's cell alone");
                assert_eq!(self.region_cells.cell[crate::map::index(at)] as usize, cell);
                assert!(unit.regioned > stamp, "chains ascend by stamp");
                stamp = unit.regioned;
                chained += usize::from(own);
                at = self.region_cells.next[crate::map::index(at)];
            }
            assert_eq!(at, NONE, "a chain ends");
        }
        assert_eq!(chained, listed, "every listed unit is chained once");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A chain keeps its slots in the order they joined; a slot taken from the middle, the
    /// front or the end leaves the others' order; an insertion by stamp goes after the lower
    /// stamps; tiles map to their cells column by column of three.
    #[test]
    fn chains_keep_their_order() {
        let mut cells = std::boxed::Box::new(Cells::EMPTY);
        let walk = |cells: &Cells, cell: u32| {
            let mut slots = std::vec::Vec::new();
            let mut at = cells.first(cell);
            while at != NONE {
                slots.push(at);
                at = cells.next(at);
            }
            slots
        };
        for slot in [4, 2, 9, 7] {
            cells.append(5, slot);
        }
        assert_eq!(walk(&cells, 5), [4, 2, 9, 7]);
        cells.remove(9);
        cells.remove(4);
        assert_eq!(walk(&cells, 5), [2, 7]);
        cells.remove(7);
        cells.append(5, 3);
        assert_eq!(walk(&cells, 5), [2, 3]);
        let stamps = |slot: u32| [0, 0, 10, 30, 0, 0, 20, 0, 0, 0][slot as usize];
        cells.insert(5, 6, 20, stamps);
        assert_eq!(walk(&cells, 5), [2, 6, 3]);
        assert_eq!(walk(&cells, 4), [] as [u32; 0]);
        // Slot 2's spare nodes: listed in two more cells, and gone from all three at once.
        for cell in [4, 8] {
            let node = cells.spread(2);
            cells.append(cell, node);
        }
        assert_eq!(cells.slot(walk(&cells, 4)[0]), 2);
        cells.append(8, 1);
        cells.leave(2);
        assert_eq!(walk(&cells, 4), [] as [u32; 0]);
        assert_eq!((walk(&cells, 5), walk(&cells, 8)), ([6, 3].into(), [1].into()));
        assert!(cells.spread(6) < UNIT_COUNT_MAX + 2, "used again");
        assert_eq!(Cells::of_tile(512 * 7 + 5), 2 * SIDE + 1);
        assert_eq!(Cells::at(1, 2), Some(2 * SIDE + 1));
        assert_eq!(Cells::at(-1, 0), None);
    }

    /// A building three tiles wide is listed in each region cell its footprint touches, newest
    /// there as it enters (`AddUnitToGridCells_006368f4`), an ordinary unit in one; it leaves
    /// them all, and a rebuilt index lists the same.
    #[test]
    fn a_wide_building_is_listed_in_every_cell_it_touches() {
        let mut fixture = crate::world::tests::Fixture::sized(8);
        let mut world = fixture.world(8);
        assert_eq!(world.rules.classes[4].tile_size, 3, "three tiles wide");
        let fighter = world.spawn(1, 1, 6.5, 6.5, Some(1)).expect("room");
        let center = world.spawn(1, 4, 6.5, 9.5, Some(1)).expect("room");
        let fighter = world.index_of(fighter).unwrap();
        let center = world.index_of(center).unwrap();
        assert_eq!(world.footprint_cells(fighter), ((2, 2), (2, 2)));
        // Tiles 5 to 7 by 8 to 10: cells 1 and 2 by 2 and 3.
        assert_eq!(world.footprint_cells(center), ((1, 2), (2, 3)));
        let lists = |world: &World<'_>, x: i32, y: i32| {
            let cells = &*world.region_cells;
            let cell = Cells::at(x, y).expect("a cell");
            let (first, last) = (cells.first(cell), cells.last[cell as usize]);
            (first != NONE).then(|| (cells.slot(first), cells.slot(last)))
        };
        for (x, y) in [(1, 2), (1, 3), (2, 3)] {
            assert_eq!(lists(&world, x, y), Some((center, center)));
        }
        assert_eq!(lists(&world, 2, 2), Some((fighter, center)), "in order of entry");
        world.check_region_cells();
        let before = std::format!("{:?}", world.region_cells.decides());
        world.rebuild_region_cells();
        assert_eq!(std::format!("{:?}", world.region_cells.decides()), before);
        world.region_cells.leave(center);
        assert_eq!(lists(&world, 1, 3), None, "gone from every cell");
        assert_eq!(lists(&world, 2, 2), Some((fighter, fighter)));
    }
}
