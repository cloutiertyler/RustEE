//! The storage a world borrows: its map's tiles, heights and sight, the path searches' grids,
//! the units with everything beside them, and each player's copy of the classes.

use game::classes::{CLASS_COUNT_MAX, Class};
use game::units::{MoreUnits, UNIT_COUNT_MAX, UNITS_AT_FIRST, Unit};
use game::world::PLAYER_COUNT_MAX;
use rts_engine::map::{Tile, counts};

/// The players every map keeps sight for: the world and sixteen, whoever plays.
pub const SIGHT_PLAYERS: u32 = 17;
/// The path searches' heap, in entries.
const HEAP_ENTRIES: usize = 1 << 16;
/// The stack [`on_a_large_stack`]'s thread builds on, in bytes: address space, of which only what
/// the tables touch becomes memory. The largest of them is 67 MB (2026-12-25).
const STACK_BYTES: usize = 512 << 20;

const _: () = assert!(SIGHT_PLAYERS as usize == PLAYER_COUNT_MAX, "a sight a slot");

/// The storage, sized for one map.
pub struct Arena {
    tiles: Vec<Tile>,
    heights: Vec<f32>,
    sight: Vec<u16>,
    grids: [Vec<u32>; 3],
    state: Vec<u8>,
    heap: Vec<(u32, u32, u32)>,
    parked: Vec<rts_engine::path::Parked>,
    units: Vec<Unit>,
    more: LargerTable,
    hot: Vec<game::lookup::Hot>,
    cells: Vec<u32>,
    contacts: Vec<game::contacts::Node>,
    sub_sectors: Vec<game::subsectors::SubSector>,
    route_nodes: Vec<game::routes::Node>,
    /// The world's largest tables, reset by every world built (`game::world_tables`).
    tables: Box<game::world_tables::Tables>,
    /// The path manager's tables, boxed apart from the others.
    path_tables: Box<game::world_tables::PathTables>,
    group_tables: Box<game::world_tables::GroupTables>,
    tasks: Vec<game::world_tables::Task>,
    marks: Vec<game::units::OlderMark>,
    tried: Vec<u32>,
    stats: Vec<Class>,
    herds: Vec<game::herds::Herd>,
}

/// The unit table of a game that has used every slot of its first one ([`MoreUnits`]); empty
/// until then, and again for the next world.
#[derive(Default)]
struct LargerTable(Vec<Unit>);

impl std::fmt::Debug for LargerTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LargerTable").field(&self.0.len()).finish()
    }
}

impl MoreUnits for LargerTable {
    fn more(&mut self, units: &[Unit]) -> &mut [Unit] {
        assert!(self.0.is_empty(), "taken once a world");
        assert!(units.len() < UNIT_COUNT_MAX as usize, "a larger table");
        self.0 = Vec::with_capacity(UNIT_COUNT_MAX as usize);
        self.0.extend_from_slice(units);
        self.0.resize(UNIT_COUNT_MAX as usize, Unit::default());
        &mut self.0
    }
}

impl std::fmt::Debug for Arena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Arena").field("tiles", &self.tiles.len()).finish_non_exhaustive()
    }
}

/// The arena lent out in the parts a map, a world and its herds borrow.
pub struct Lent<'a> {
    pub map: rts_engine::map::Storage<'a>,
    pub path: rts_engine::path::Storage<'a>,
    pub units: game::units::Storage<'a>,
    pub stats: &'a mut [Class],
    pub herds: &'a mut [game::herds::Herd],
}

impl std::fmt::Debug for Lent<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lent").field("stats", &self.stats.len()).finish_non_exhaustive()
    }
}

/// Runs `build` on a thread with room for the world's tables, which a debug build passes by
/// value through several frames, more than a main thread's stack spares.
fn on_a_large_stack<T: Send + 'static>(build: fn() -> Box<T>) -> Box<T> {
    assert!(size_of::<T>() < STACK_BYTES / 4, "room for a few copies");
    assert!(size_of::<T>() > 0, "something to build");
    let thread = std::thread::Builder::new().stack_size(STACK_BYTES).spawn(build);
    thread.expect("a thread starts").join().expect("the tables are built")
}

impl Arena {
    /// Storage for a square map `side` tiles across.
    pub fn new(side: u32) -> Arena {
        assert!(side > 0, "a map with tiles");
        let (tiles, vertices, sight) = counts(side, SIGHT_PLAYERS);
        let grid = (side * side) as usize;
        let units = UNIT_COUNT_MAX as usize;
        let sub_sectors = game::subsectors::SUB_SECTORS_MAX;
        let arena = Arena {
            tiles: vec![Tile::default(); tiles as usize],
            heights: vec![0.0; vertices as usize],
            sight: vec![0; sight as usize],
            grids: [vec![0; grid], vec![0; grid], vec![0; grid]],
            state: vec![0; grid],
            heap: vec![(0, 0, 0); HEAP_ENTRIES],
            parked: vec![
                rts_engine::path::Parked::default();
                rts_engine::path::PARKED_TILES as usize
            ],
            units: vec![Unit::default(); UNITS_AT_FIRST as usize],
            more: LargerTable::default(),
            hot: vec![game::lookup::Hot::default(); units],
            cells: vec![0; game::lookup::CHAIN_COUNT],
            contacts: vec![game::contacts::Node::default(); game::contacts::nodes(units)],
            sub_sectors: vec![game::subsectors::SubSector::default(); sub_sectors],
            route_nodes: vec![game::routes::Node::default(); game::routes::POOL_NODES],
            tables: on_a_large_stack(|| Box::new(game::world_tables::Tables::new())),
            path_tables: on_a_large_stack(|| Box::new(game::world_tables::PathTables::new())),
            group_tables: on_a_large_stack(|| Box::new(game::world_tables::GroupTables::new())),
            tasks: vec![game::world_tables::Task::default(); game::world_tables::TASKS_MAX],
            marks: vec![game::units::OlderMark::default(); game::units::OLDER_MARKS_MAX],
            tried: vec![0; game::units::TRIED_WORDS],
            stats: vec![Class::default(); PLAYER_COUNT_MAX * CLASS_COUNT_MAX],
            herds: vec![game::herds::Herd::EMPTY; game::herds::HERDS_MAX],
        };
        assert_eq!(arena.tiles.len(), grid, "a tile a place");
        assert!(arena.hot.len() > arena.units.len(), "hot records for the larger table too");
        arena
    }

    /// Whether the storage is sized for a map `side` tiles across.
    pub fn fits(&self, side: u32) -> bool {
        let (tiles, vertices, _) = counts(side, SIGHT_PLAYERS);
        let fits = tiles as usize == self.tiles.len() && vertices as usize == self.heights.len();
        assert!(!self.tiles.is_empty(), "sized for some map");
        assert!(!fits || side > 0, "a map with tiles");
        fits
    }

    /// The storage, lent in its parts.
    pub fn lend(&mut self) -> Lent<'_> {
        assert_eq!(self.hot.len(), UNIT_COUNT_MAX as usize, "a hot record per unit slot");
        // A last game's larger table is given back: the next starts as any other.
        self.more = LargerTable::default();
        assert_eq!(self.cells.len(), game::lookup::CHAIN_COUNT, "a head per grid chain");
        let [stamp, cost, parent] = &mut self.grids;
        Lent {
            map: rts_engine::map::Storage {
                tiles: &mut self.tiles,
                heights: &mut self.heights,
                visibility: &mut self.sight,
            },
            path: rts_engine::path::Storage {
                stamp,
                cost,
                parent,
                state: &mut self.state,
                heap: &mut self.heap,
                parked: &mut self.parked,
            },
            units: game::units::Storage {
                units: &mut self.units,
                more: Some(&mut self.more),
                hot: &mut self.hot,
                cells: &mut self.cells,
                contacts: &mut self.contacts,
                sub_sectors: &mut self.sub_sectors,
                route_nodes: &mut self.route_nodes,
                tables: &mut self.tables,
                path_tables: &mut self.path_tables,
                group_tables: &mut self.group_tables,
                tasks: &mut self.tasks,
                marks: &mut self.marks,
                tried: &mut self.tried,
            },
            stats: &mut self.stats,
            herds: &mut self.herds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An arena is made on a thread with a stack of 1 MB, less than any main thread's: what is
    /// larger is made on the heap, or by a thread of its own. The tasks' room alone is 6 MB, so
    /// a copy of it on this stack would end the test.
    #[test]
    fn an_arena_needs_little_stack() {
        let thread = std::thread::Builder::new().stack_size(1 << 20);
        let made = thread.spawn(|| {
            let mut arena = Arena::new(16);
            arena.lend().units.tasks.len()
        });
        let tasks = made.expect("a thread starts").join().expect("an arena");
        assert_eq!(tasks, game::world_tables::TASKS_MAX, "room for every task");
        assert!(tasks * size_of::<game::world_tables::Task>() > 1 << 20, "past the stack");
    }
}
