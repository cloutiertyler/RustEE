//! Derived indexes over the unit table: an id-to-slot table and a spatial grid. Neither is
//! saved or hashed: both are functions of the units (their ids and positions), rebuilt when a
//! game is loaded ([`World::rebuild_lookups`]), and kept in a canonical order (ascending slot)
//! so a rebuilt index is the same as one kept up through play.
//!
//! **Ids.** A unit's id hashes to one of [`ID_BUCKETS`] buckets; each bucket chains its units
//! through [`Unit::id_next`] in ascending slot order. A unit whose id an earlier slot already
//! holds is left out, so a lookup finds the first slot with the id, as the linear search it
//! replaces did.
//!
//! **Positions.** The map is cut into square cells of [`CELL_TILES`] tiles; each cell chains
//! the units standing in it through [`Hot::cell_next`], in ascending slot order, every unit
//! in the table included (dead and held ones too: callers filter as they did). A query for a
//! rectangle hands back the slots of every unit in the cells it touches, ascending, so callers
//! visit neighbours in the order a walk over the whole table would.
//!
//! **Hot fields.** Beside the unit table the world keeps a [`Hot`] record per slot, a copy of
//! what the grid walk and the collision search read for every neighbour (position, the chain
//! link, the class's collision radius, reach and layer), packed into a few words so a
//! neighbour costs a cache line rather than the whole unit. The unit table stays the truth:
//! the records are refreshed with the grid.
//!
//! Every write to a unit's position or class goes through [`World::moved`], and the tick ends
//! with [`World::check_lookups`] asserting that every unit's cell is its position's and its
//! hot record its own.

use crate::units::Unit;
use crate::world::World;

/// No unit: the end of a chain.
pub(crate) const NONE: u32 = u32::MAX;
/// Buckets of the id table (a power of two).
pub const ID_BUCKETS: usize = 4096;
/// Tiles along a side of a grid cell, as a shift.
const CELL_SHIFT: u32 = 1;
pub const CELL_TILES: u32 = 1 << CELL_SHIFT;
/// Cells along a side of the largest map, and cells in all.
const CELLS_PER_SIDE_MAX: u32 = crate::map::SIDE_MAX / CELL_TILES;
const CELLS: u32 = CELLS_PER_SIDE_MAX * CELLS_PER_SIDE_MAX;
pub const CELL_COUNT_MAX: usize = CELLS as usize;
/// Chains in the grid: a chain per cell for small units, then one per cell for large ones.
pub const CHAIN_COUNT: usize = 2 * CELL_COUNT_MAX;
/// A class whose collision radius is above this is large ([`World::key_of`]): its contacts
/// reach farther, so only searches that need it look that far for large units.
pub(crate) const LARGE_RADIUS: f32 = 1.0;
/// The most slots a query hands back; a query that finds more says so, and the caller walks
/// the whole table instead.
pub(crate) const NEAR_MAX: usize = 512;
/// The units one tile lists at most **[port]**: the original's list has no end (`notes/world.md`
/// 3.3.1). Nothing keeps fliers off each other's tile, and one past the map's edge is listed on
/// the nearest tile of it, so every unit of a lobby's 4,000 may be on one: that, twice over.
pub(crate) const TILE_UNITS_MAX: usize = 8192;
/// Room for one tile's list.
#[allow(clippy::large_stack_arrays, reason = "32 KB, and what asks many tiles a tick does without")]
pub(crate) const fn tile_units() -> [u32; TILE_UNITS_MAX] {
    [0; TILE_UNITS_MAX]
}
/// The tiles a query reaches past its rectangle, far more than rounding ever moves a position.
const MARGIN: f32 = 0.25;

const _: () = assert!(ID_BUCKETS.is_power_of_two());
const _: () = assert!(crate::map::SIDE_MAX % CELL_TILES == 0, "whole cells cover the map");
const _: () = assert!(NEAR_MAX <= crate::units::UNIT_COUNT_MAX as usize);
const _: () = assert!(NEAR_MAX <= TILE_UNITS_MAX);

/// A unit's hot fields (see the module's notes): kept in step with the unit table by
/// [`World::moved`], never saved or hashed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hot {
    /// The unit's position, as [`Unit::x`] and [`Unit::y`].
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// The next slot in the unit's grid chain.
    pub(crate) cell_next: u32,
    /// Its class's collision radius when the class takes part in soft collision (a path
    /// obstacle on the ground or water, with a positive radius), else 0; and then its contact
    /// reach and its layer (`crate::collision`).
    pub(crate) radius: f32,
    pub(crate) reach: f32,
    pub(crate) layer: u8,
    /// The tile it is listed on (`crate::contacts`): its footprint's low corner, numbered
    /// `y · 512 + x`, or `crate::contacts::END` off the map; and the footprint's side.
    pub(crate) footprint: u8,
    pub(crate) tile: u32,
}

const _: () = assert!(size_of::<Hot>() <= 32, "a neighbour in half a cache line");

/// The derived indexes a world keeps in itself: each id bucket's first slot, and how many times
/// a unit has changed chain (wrapping), so a walk over a query's units sees whether one moved
/// under it. Each grid chain's first slot is in caller-provided storage
/// (`crate::units::Storage::cells`, [`CHAIN_COUNT`] long).
#[derive(Clone, Copy, Debug)]
pub struct Lookups {
    pub(crate) id_heads: [u32; ID_BUCKETS],
    pub(crate) cell_changes: u32,
}

impl Lookups {
    /// What decides later play (`crate::world::fields`): the id buckets. The changes' count,
    /// wrapping, is only compared with itself within a query.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Lookups { id_heads, cell_changes: _ } = self;
        assert_eq!(id_heads.len(), ID_BUCKETS, "every bucket");
        assert!(
            id_heads.iter().all(|head| *head == NONE || *head < crate::units::UNIT_COUNT_MAX),
            "slots"
        );
        crate::digest::Packed(id_heads, |head: &u32| [u64::from(*head)])
    }

    /// No unit indexed. The world holds it in place, as it holds its other tables.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Lookups = Lookups { id_heads: [NONE; ID_BUCKETS], cell_changes: 0 };
}

/// The bucket of `id`: a multiplicative hash, so serials of one player spread over buckets.
fn bucket(id: u32) -> usize {
    let hashed = id.wrapping_mul(0x9e37_79b1) >> (u32::BITS - ID_BUCKETS.trailing_zeros());
    assert!(hashed >> ID_BUCKETS.trailing_zeros() == 0, "the hash's top bits");
    let bucket = crate::map::index(hashed);
    assert!(bucket < ID_BUCKETS);
    bucket
}

/// The cell coordinate of a position along one axis, clamped to the map's cells (positions
/// off the map, as held units' are, fall in an edge cell).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn cell_axis(at: f32, cells: u32) -> u32 {
    // A negative or NaN position converts to 0; a huge one saturates.
    ((at.max(0.0) as u32) >> CELL_SHIFT).min(cells - 1)
}

impl World<'_> {
    /// Cells along a side of this world's map.
    fn cells_per_side(&self) -> u32 {
        self.map.side().div_ceil(CELL_TILES)
    }

    /// Takes unit `index`'s hot record afresh where it stands, for a change that moved nothing
    /// (its collision radius, `World::set_size_factor`): its collisions going on or off relist
    /// it, as a move does.
    pub(crate) fn refresh_hot(&mut self, index: u32) {
        let fresh = self.hot_of(&self.units[crate::map::index(index)]);
        let before = self.hot[crate::map::index(index)];
        self.hot[crate::map::index(index)] = Hot { cell_next: before.cell_next, ..fresh };
        self.anchor_moved(index, (before.tile, before.footprint), (fresh.tile, fresh.footprint));
        if (fresh.radius > 0.0) != (before.radius > 0.0) {
            self.relist(index, before.radius > 0.0);
        }
        assert_eq!(fresh.tile, before.tile, "nothing moved");
        assert!(fresh.radius >= 0.0 && fresh.radius.is_finite(), "a radius");
        assert_eq!(self.hot[crate::map::index(index)].radius.to_bits(), fresh.radius.to_bits());
    }

    /// The chain unit `unit` belongs in: its cell's, for small or large units.
    pub(crate) fn key_of(&self, unit: &Unit) -> u32 {
        let cell = self.cell_at((unit.x, unit.y));
        let radius = self.rules.classes[usize::from(unit.class)].inner_collision_sphere;
        if radius > LARGE_RADIUS { cell + CELLS } else { cell }
    }

    /// The cell a unit at `(x, y)` stands in.
    fn cell_at(&self, (x, y): (f32, f32)) -> u32 {
        let cells = self.cells_per_side();
        cell_axis(y, cells) * cells + cell_axis(x, cells)
    }

    /// The unit a message or a trigger names by `id` (`LookUpObjectById_0053b889` ->
    /// `FindUnitById_0055fafb`, over the players' unit lists): none once it left its player's
    /// list (`EEPlayer::DeleteQueuedUnits` 0055f947). [`World::unit`] still reads such a unit,
    /// as the goals that hold a counted reference to it do in the original.
    pub fn look_up(&self, id: u32) -> Option<&Unit> {
        let found = self.unit(id).filter(|u| !u.deleted);
        assert!(found.is_none_or(|u| u.id == id), "the unit asked for");
        assert!(found.is_none() || self.index_of(id).is_some(), "in the table too");
        found
    }

    /// The slot of the unit with `id`, the first if two share it.
    pub(crate) fn index_of(&self, id: u32) -> Option<u32> {
        assert!(self.unit_count <= crate::units::UNIT_COUNT_MAX, "a bounded table");
        let mut at = self.lookups.id_heads[bucket(id)];
        for _ in 0..=self.unit_count {
            if at == NONE {
                return None;
            }
            let unit = &self.units[crate::map::index(at)];
            if unit.id == id {
                assert!(at < self.unit_count);
                assert!(unit.cell != NONE, "an indexed unit is in the grid too");
                return Some(at);
            }
            at = unit.id_next;
        }
        unreachable!("a chain is no longer than the table")
    }

    /// Adds the newest unit, slot `index`, to the id table and the grid.
    pub(crate) fn index_new(&mut self, index: u32) {
        assert_eq!(index + 1, self.unit_count, "the newest slot");
        let unit = self.units[crate::map::index(index)];
        self.units[crate::map::index(index)].id_next = NONE;
        self.units[crate::map::index(index)].cell = NONE;
        let fresh = self.hot_of(&unit);
        self.hot[crate::map::index(index)] = Hot { cell_next: NONE, ..fresh };
        let end = (crate::contacts::END, 0);
        self.anchor_moved(index, end, (fresh.tile, fresh.footprint));
        if self.index_of(unit.id).is_none() {
            self.link_id(index);
        }
        self.link_cell(index, self.key_of(&unit));
        self.rostered(index);
        assert!(self.index_of(unit.id).is_some(), "found by its id");
        assert!(self.index_of(unit.id).is_some_and(|i| i <= index), "the first with its id");
    }

    /// Unit `index` takes `id` (a unit rebuilt as a new one, `crate::rebuilt`): it leaves its
    /// old id's chain and joins the new one's in slot order, so lookups of the old id no longer
    /// find it.
    pub(crate) fn reid(&mut self, index: u32, id: u32) {
        assert!(index < self.unit_count, "a slot of the table");
        let old = self.units[crate::map::index(index)].id;
        if old == id {
            return;
        }
        if self.index_of(old) == Some(index) {
            let slot = bucket(old);
            let next = self.units[crate::map::index(index)].id_next;
            if self.lookups.id_heads[slot] == index {
                self.lookups.id_heads[slot] = next;
            } else {
                let mut at = self.lookups.id_heads[slot];
                for _ in 0..self.unit_count {
                    let after = self.units[crate::map::index(at)].id_next;
                    if after == index {
                        self.units[crate::map::index(at)].id_next = next;
                        break;
                    }
                    at = after;
                }
            }
        }
        self.units[crate::map::index(index)].id = id;
        self.units[crate::map::index(index)].id_next = NONE;
        if self.index_of(id).is_none() {
            self.link_id_in_order(index);
        }
        assert!(self.index_of(old) != Some(index), "the old id finds it no more");
        assert!(self.index_of(id).is_some(), "found by its new id");
    }

    /// Puts slot `index` into its id's bucket in slot order.
    fn link_id_in_order(&mut self, index: u32) {
        let slot = bucket(self.units[crate::map::index(index)].id);
        let head = self.lookups.id_heads[slot];
        if head == NONE || head > index {
            self.units[crate::map::index(index)].id_next = head;
            self.lookups.id_heads[slot] = index;
            return;
        }
        let mut at = head;
        for _ in 0..self.unit_count {
            let next = self.units[crate::map::index(at)].id_next;
            if next == NONE || next > index {
                break;
            }
            at = next;
        }
        assert!(at < index, "chains ascend");
        self.units[crate::map::index(index)].id_next = self.units[crate::map::index(at)].id_next;
        self.units[crate::map::index(at)].id_next = index;
    }

    /// Appends slot `index`, the highest yet chained, to its id's bucket.
    fn link_id(&mut self, index: u32) {
        assert!(index < self.unit_count, "a slot of the table");
        assert_eq!(self.units[crate::map::index(index)].id_next, NONE, "in no chain yet");
        let slot = bucket(self.units[crate::map::index(index)].id);
        let mut at = self.lookups.id_heads[slot];
        if at == NONE {
            self.lookups.id_heads[slot] = index;
            return;
        }
        for _ in 0..self.unit_count {
            let next = self.units[crate::map::index(at)].id_next;
            if next == NONE {
                break;
            }
            at = next;
        }
        assert!(at < index, "chains ascend");
        assert_ne!(self.units[crate::map::index(at)].id, self.units[crate::map::index(index)].id);
        self.units[crate::map::index(at)].id_next = index;
    }

    /// Puts slot `index` into `cell`'s chain, in slot order.
    fn link_cell(&mut self, index: u32, cell: u32) {
        assert_eq!(self.units[crate::map::index(index)].cell, NONE, "in no cell yet");
        let head = &mut self.cell_heads[crate::map::index(cell)];
        if *head == NONE || *head > index {
            self.hot[crate::map::index(index)].cell_next = *head;
            *head = index;
        } else {
            let mut at = *head;
            for _ in 0..self.unit_count {
                let next = self.hot[crate::map::index(at)].cell_next;
                if next == NONE || next > index {
                    break;
                }
                at = next;
            }
            let next = self.hot[crate::map::index(at)].cell_next;
            assert!(at < index && (next == NONE || next > index), "chains ascend");
            self.hot[crate::map::index(index)].cell_next = next;
            self.hot[crate::map::index(at)].cell_next = index;
        }
        self.units[crate::map::index(index)].cell = cell;
        assert!(crate::map::index(cell) < CHAIN_COUNT, "a chain of the grid");
    }

    /// Takes slot `index` out of its cell's chain.
    fn unlink_cell(&mut self, index: u32) {
        let cell = self.units[crate::map::index(index)].cell;
        assert_ne!(cell, NONE, "in a cell");
        let next = self.hot[crate::map::index(index)].cell_next;
        let head = &mut self.cell_heads[crate::map::index(cell)];
        if *head == index {
            *head = next;
        } else {
            let mut at = *head;
            for _ in 0..self.unit_count {
                let after = self.hot[crate::map::index(at)].cell_next;
                if after == index {
                    break;
                }
                assert!(after != NONE, "the unit is in its cell's chain");
                at = after;
            }
            self.hot[crate::map::index(at)].cell_next = next;
        }
        self.units[crate::map::index(index)].cell = NONE;
        self.hot[crate::map::index(index)].cell_next = NONE;
        assert_ne!(self.cell_heads[crate::map::index(cell)], index, "out of the chain");
    }

    /// Unit `index`'s position or class was just written: its hot record follows, and it
    /// changes cell if it left its own.
    pub(crate) fn moved(&mut self, index: u32) {
        let (x, y) =
            (self.units[crate::map::index(index)].x, self.units[crate::map::index(index)].y);
        // A helicopter, an airplane or an air animal keeps its height wherever it is put
        // (`MoveToPoint_005f0252` keeps z): it flies at its cruise altitude (`crate::flight`,
        // `crate::airplane`). A submarine or sea animal keeps its depth (`crate::submerged`).
        let unit_class = self.class_of(&self.units[crate::map::index(index)]).unit_class;
        let hovers = crate::physics::model(unit_class) == crate::physics::Model::Helicopter
            || crate::physics::airborne(unit_class);
        // So does a submarine or sea animal, which lies at its own depth (`crate::submerged`).
        // A ship's is its bob's, 0 as it is made (`crate::hull`).
        let floats = crate::physics::model(unit_class) == crate::physics::Model::Naval;
        // And a unit off the map: `TakeUnitOffMap_005ef8a8` puts its own height (`+0x15c`) back
        // with the unset place, and nothing writes it until it is set down, so a shot that
        // reaches a passenger measures the ground it left, not the sea bed under its ship.
        let held = self.units[crate::map::index(index)].held;
        // And a building raised from a ruin, sunk and tilted as that lay
        // (`World::fallen_garrison_turn`): nothing sets its transformation again.
        let unit = &self.units[crate::map::index(index)];
        let raised = unit.alive
            && unit.attitude.pitch != 0.0
            && crate::death::tips(unit, self.class_of(unit));
        let submerged = crate::submerged::submerged(unit_class);
        let keeps = held || hovers || floats || submerged || raised;
        if let Some(z) = self.map.height_at(x, y).filter(|_| !keeps) {
            self.units[crate::map::index(index)].z = z;
        }
        let fresh = self.hot_of(&self.units[crate::map::index(index)]);
        let before = self.hot[crate::map::index(index)];
        self.hot[crate::map::index(index)] = Hot { cell_next: before.cell_next, ..fresh };
        self.anchor_moved(index, (before.tile, before.footprint), (fresh.tile, fresh.footprint));
        // A tile change relists the unit and finds its contacts again (`crate::contacts`); so
        // does its collisions going on or off with its class.
        if fresh.tile != before.tile || (fresh.radius > 0.0) != (before.radius > 0.0) {
            self.relist(index, before.radius > 0.0);
        }
        if fresh.tile != before.tile {
            self.refresh_cruise(index);
            self.region_moved(index, before.tile);
        }
        let unit = &self.units[crate::map::index(index)];
        let cell = self.key_of(unit);
        if cell != unit.cell {
            self.unlink_cell(index);
            self.link_cell(index, cell);
            self.lookups.cell_changes = self.lookups.cell_changes.wrapping_add(1);
        }
        // Whoever puts a unit aboard another moves it there, so it joins the set of those inside
        // one here (`crate::rosters`).
        if matches!(
            self.units[crate::map::index(index)].ferry,
            crate::transport::Ferry::Carried { .. }
        ) {
            self.rosters.mark(crate::rosters::Mark::Carried, index);
        }
        // A new tile x resorts it on the world's list (`EEUnit::SetTile` 00616f9d,
        // `crate::unit_list`).
        self.resort_unit(index);
        assert!(index < self.unit_count, "a slot of the table");
        assert_eq!(self.units[crate::map::index(index)].cell, cell, "in its position's cell");
    }

    /// Rebuilds both indexes from the units, as a loaded game needs.
    pub(crate) fn rebuild_lookups(&mut self) {
        self.lookups.id_heads.fill(NONE);
        self.cell_heads.fill(NONE);
        self.anchors.reset();
        self.rosters.reset();
        let count = self.unit_count;
        // Rebuilt as play built it, one slot at a time.
        for index in 0..count {
            self.unit_count = index + 1;
            self.index_new(index);
        }
        assert_eq!(self.unit_count, count);
        self.rebuild_region_cells();
        self.rebuild_upgrading();
        assert!(count == 0 || self.lookups.id_heads.iter().any(|h| *h != NONE), "ids indexed");
        self.check_lookups();
    }

    /// Asserts that every unit stands in its position's cell: a position written without
    /// [`World::moved`] would make neighbour queries miss it.
    pub(crate) fn check_lookups(&self) {
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(
            units.iter().all(|u| u.cell == self.key_of(u)),
            "every position write moves its unit's cell"
        );
        assert!(self.lookups.id_heads.iter().all(|h| *h == NONE || *h < self.unit_count));
        assert!(units.iter().all(|u| u.cell != NONE), "every unit is in a chain");
        assert!(
            units.iter().all(|u| {
                let base = &self.rules.classes[usize::from(u.class)];
                self.kind(u.owner, u.class).unit_class == base.unit_class
            }),
            "upgrades never change a unit's kind"
        );
        let hot = &self.hot[..units.len()];
        assert!(
            units
                .iter()
                .zip(hot)
                .all(|(u, h)| *h == Hot { cell_next: h.cell_next, ..self.hot_of(u) }),
            "every position and class write refreshes its unit's hot record"
        );
        self.check_region_cells();
        self.check_anchors();
        self.check_rosters();
        self.check_reader_tables();
    }

    /// The cells holding the rectangle `low..=high` with a tile's margin (so rounding never
    /// misses a unit), as inclusive ranges of cell columns and rows.
    fn cell_span(&self, (low, high): Rectangle) -> ((u32, u32), (u32, u32)) {
        assert!(low.0 <= high.0 && low.1 <= high.1, "a rectangle");
        let cells = self.cells_per_side();
        let (x0, x1) = (cell_axis(low.0 - MARGIN, cells), cell_axis(high.0 + MARGIN, cells));
        let (y0, y1) = (cell_axis(low.1 - MARGIN, cells), cell_axis(high.1 + MARGIN, cells));
        assert!(x0 <= x1 && y0 <= y1, "positions map to cells in order");
        assert!(x1 < cells && y1 < cells, "cells of the map");
        ((x0, x1), (y0, y1))
    }

    /// The slots of every small unit in the cells that hold `small` and every large one in
    /// those that hold `large` ([`LARGE_RADIUS`]) that `keep` keeps, ascending, written to
    /// `found`; `None` when there are more than `found` holds, and the caller then walks every
    /// slot instead ([`World::near_visits`]): it never goes on as if nobody were near. `keep`
    /// sees each unit's slot
    /// and hot record, and filters before the sort, so callers sort only what they visit.
    pub(crate) fn near(
        &self,
        (small, large): (Rectangle, Rectangle),
        found: &mut [u32],
        keep: impl Fn(u32, &Hot) -> bool,
    ) -> Option<usize> {
        let cells = self.cells_per_side();
        let mut count = 0usize;
        for (rectangle, offset) in [(small, 0u32), (large, CELLS)] {
            let ((x0, x1), (y0, y1)) = self.cell_span(rectangle);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let mut at = self.cell_heads[crate::map::index(offset + y * cells + x)];
                    for _ in 0..self.unit_count {
                        if at == NONE {
                            break;
                        }
                        let unit = &self.hot[crate::map::index(at)];
                        // Only units inside the rectangle and its margin: the cells' corners
                        // beyond it hold nobody the caller wants.
                        let ((low_x, low_y), (high_x, high_y)) = rectangle;
                        let inside = unit.x >= low_x - MARGIN
                            && unit.x <= high_x + MARGIN
                            && unit.y >= low_y - MARGIN
                            && unit.y <= high_y + MARGIN;
                        if inside && keep(at, unit) {
                            if count == found.len() {
                                return None;
                            }
                            found[count] = at;
                            count += 1;
                        }
                        at = unit.cell_next;
                    }
                }
            }
        }
        assert!(count <= found.len(), "the buffer bounds the count");
        found[..count].sort_unstable();
        assert!(found[..count].windows(2).all(|w| w[0] < w[1]), "each unit once");
        assert!(found[..count].iter().all(|at| *at < self.unit_count), "units of the table");
        Some(count)
    }

    /// Whether [`World::each_near`] over `rectangle` visits the unit in slot `at`: its position
    /// inside the rectangle and its margin, or off the map with its clamped cell among the
    /// rectangle's.
    pub(crate) fn near_visits(&self, at: u32, rectangle: Rectangle) -> bool {
        let hot = &self.hot[crate::map::index(at)];
        let ((low_x, low_y), (high_x, high_y)) = rectangle;
        let inside = hot.x >= low_x - MARGIN
            && hot.x <= high_x + MARGIN
            && hot.y >= low_y - MARGIN
            && hot.y <= high_y + MARGIN;
        #[allow(clippy::cast_precision_loss, reason = "a side under 512")]
        let side = self.map.side() as f32;
        let on_map = hot.x >= 0.0 && hot.y >= 0.0 && hot.x < side && hot.y < side;
        if inside || on_map {
            return inside;
        }
        let cells = self.cells_per_side();
        let ((x0, x1), (y0, y1)) = self.cell_span(rectangle);
        let cell = self.units[crate::map::index(at)].cell % CELLS;
        let (x, y) = (cell % cells, cell / cells);
        assert!(x < cells && y < cells, "a cell of this map");
        (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
    }

    /// Calls `visit` with every unit, small or large, standing within `rectangle` and its
    /// margin, in no particular order, for searches whose outcome does not depend on it. The
    /// hot records decide who is near before a unit itself is read: most units of the cells are
    /// not. A unit made in this tick is not visited: the original's searches walk the lists of
    /// the tiles and of the regions' cells, and it is on neither until the tick's end
    /// (`World::place_queued_units`).
    pub(crate) fn each_near(&self, rectangle: Rectangle, visit: &mut dyn FnMut(u32, &Unit)) {
        self.each_near_kept(rectangle, &|_, _| true, &mut |at, unit| {
            if unit.listed != 0 {
                visit(at, unit);
            }
        });
    }

    /// [`World::each_near`] visiting only the units whose hot record `keep` keeps, so the
    /// others' unit records are never read.
    pub(crate) fn each_near_kept(
        &self,
        rectangle: Rectangle,
        keep: &dyn Fn(u32, &Hot) -> bool,
        visit: &mut dyn FnMut(u32, &Unit),
    ) {
        let cells = self.cells_per_side();
        let ((x0, x1), (y0, y1)) = self.cell_span(rectangle);
        let ((low_x, low_y), (high_x, high_y)) = rectangle;
        let (low_x, low_y) = (low_x - MARGIN, low_y - MARGIN);
        let (high_x, high_y) = (high_x + MARGIN, high_y + MARGIN);
        #[allow(clippy::cast_precision_loss, reason = "a side under 512")]
        let side = self.map.side() as f32;
        for offset in [0u32, CELLS] {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let mut at = self.cell_heads[crate::map::index(offset + y * cells + x)];
                    for _ in 0..self.unit_count {
                        if at == NONE {
                            break;
                        }
                        let hot = &self.hot[crate::map::index(at)];
                        let inside =
                            hot.x >= low_x && hot.x <= high_x && hot.y >= low_y && hot.y <= high_y;
                        // A position off the map (a held unit's) is clamped into an edge cell,
                        // and visited as the cells alone visit it.
                        let on_map = hot.x >= 0.0 && hot.y >= 0.0 && hot.x < side && hot.y < side;
                        if (inside || !on_map) && keep(at, hot) {
                            visit(at, &self.units[crate::map::index(at)]);
                        }
                        at = hot.cell_next;
                    }
                }
            }
        }
        assert!(x1 < cells && y1 < cells, "cells of the map");
    }
}

/// A rectangle of positions: its low and high corners.
pub(crate) type Rectangle = ((f32, f32), (f32, f32));

/// The rectangle reaching `reach` tiles either way from `(x, y)`.
pub(crate) fn around((x, y): (f32, f32), reach: f32) -> Rectangle {
    assert!(reach >= 0.0, "a reach");
    let rectangle = ((x - reach, y - reach), (x + reach, y + reach));
    assert!(rectangle.0.0 <= rectangle.1.0 || x.is_nan(), "low before high");
    rectangle
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{bucket, cell_axis};

    /// Ids spread over the buckets, and positions map to their cells, clamped at the edges.
    #[test]
    fn ids_and_positions_map_into_range() {
        let buckets: std::collections::BTreeSet<usize> =
            (0..64u32).map(|serial| bucket(1 << 24 | serial)).collect();
        assert!(buckets.len() > 48, "a player's serials spread");
        assert_eq!((cell_axis(-3.0, 8), cell_axis(f32::NAN, 8)), (0, 0), "low clamps");
        assert_eq!((cell_axis(3.9, 8), cell_axis(4.0, 8)), (1, 2), "cells of two tiles");
        assert_eq!(cell_axis(1.0e9, 8), 7, "high clamps");
    }
}
