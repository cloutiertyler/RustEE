//! Tile pathfinding, as the original's tile A* (`TileAStarSearch_004a5428`;
//! `notes/movement.md`, 2.2 and 2.3).
//!
//! Integer costs, 10 for a straight step and 14 for a diagonal ([`step_cost`]), to which a sliced
//! search's caller may add the game's own per-step terms (the move cost of
//! `notes/movement.md` 2.4, `FUN_004a64b5`); the heuristic is the Manhattan
//! distance times 10, which overestimates diagonals, so paths lean greedy rather than shortest,
//! as in the original. Neighbors are tried N, W, E, S, NW, NE, SE, SW; a diagonal only when one
//! of its two side tiles is passable. Closed tiles can be reopened. The goal is reached at the
//! goal tile, or, when the goal itself is impassable, at a tile straight beside it. A search
//! stops after a number of expansions proportional to the distance; then, or when the goal is
//! unreachable, the path ends at the passable visited tile nearest the goal.
//!
//! The open and closed sets are the original's `EEAIAStarStorage`, node for node: a 15-node
//! sorted "fast list" fed from 53 hash buckets of open nodes, and 53 buckets of closed nodes,
//! each bucket a list with its newest node first. Which node comes off first among equal costs
//! depends on that structure alone, so it is kept exactly: the node records live in the
//! caller's [`Storage::parked`], one segment a search, linked by indices within the segment so
//! a segment can be moved between slices.
//!
//! No allocation: the caller provides [`Storage`] once. A generation stamp per tile makes each
//! search start clean without clearing the grid.

use crate::scalar::sqrt;

const STRAIGHT: u32 = 10;
const DIAGONAL: u32 = 14;

/// The base cost of a step from tile `from` to tile `to` (the first lines of every move cost,
/// `DefaultUnitMoveCost_0041cfff` and the sea modifiers): 10 when the step keeps a coordinate,
/// else 14.
pub fn step_cost(from: (u32, u32), to: (u32, u32)) -> u32 {
    assert!(from != to, "a step moves");
    assert!(from.0.abs_diff(to.0) <= 1 && from.1.abs_diff(to.1) <= 1, "to a neighbour");
    if from.0 == to.0 || from.1 == to.1 { STRAIGHT } else { DIAGONAL }
}
/// The four straight neighbours in the original's order: N, W, E, S.
const STRAIGHTS: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];
/// The diagonals in the original's order, NW, NE, SE, SW, each with the two straight
/// neighbours (indexes into [`STRAIGHTS`]) of which one must be passable.
const DIAGONALS: [((i32, i32), (usize, usize)); 4] =
    [((-1, -1), (0, 1)), ((1, -1), (0, 2)), ((1, 1), (2, 3)), ((-1, 1), (3, 1))];
/// Records one expansion can add: a node and a cached tile per neighbour.
const NODES_PER_EXPANSION: u32 = 16;
/// The storage's bucket count (`+0x44 = 0x35`, set by `EEAIAStarStorage`'s constructor
/// 0041f77f) and the fast list's refill (`PopBestNode_00420030`'s array of 15).
const BUCKETS: usize = 53;
const REFILL: usize = 15;
/// No node: the end of a list, or a node without a parent.
const NONE: u32 = u32::MAX;
/// A tile's state in [`Storage::state`]: the storage's flag bits, open (4) or closed (8), and
/// the search's passability cache, passable (1) or blocked (2) (`GetCachedTilePassability_004a5ef5`).
const OPEN: u8 = 4;
const CLOSED: u8 = 8;
const LISTED: u8 = OPEN | CLOSED;
const CACHED_PASSABLE: u8 = 1;
const CACHED_BLOCKED: u8 = 2;
const CACHED: u8 = CACHED_PASSABLE | CACHED_BLOCKED;
/// Where a node is listed ([`Parked::set`]).
const SET_NONE: u32 = 0;
const SET_FAST: u32 = 1;
const SET_BUCKET: u32 = 2;
const SET_CLOSED: u32 = 3;
/// A record that is no node but a tile of the passability cache, its answer in `g` (1
/// passable, 0 blocked), so a suspended search keeps what it has tested.
const SET_CACHE: u32 = 4;
/// Records at the start of each segment that keep its lists' heads between slices: seven words
/// a record, for the fast list's head and tail and the two bucket tables.
pub const HEADER: u32 = 16;
const HEADER_WORDS: usize = 2 + 2 * BUCKETS;
const _: () = assert!(HEADER_WORDS <= HEADER as usize * 7);

/// Caller-provided storage: per-tile arrays of `side²` entries and the node records of every
/// search, suspended or running.
#[derive(Debug)]
pub struct Storage<'a> {
    pub stamp: &'a mut [u32],
    /// The index of the tile's node in the running search's segment, while it is open or
    /// closed (the original walks its lists for it, `FindOpen` 0041f981, `FindClosed`
    /// 0041f92c; a tile has one node at most, so the answer is the same).
    pub cost: &'a mut [u32],
    /// Unused since the open list became the original's; kept so callers need not change.
    pub parent: &'a mut [u32],
    pub state: &'a mut [u8],
    /// Unused since the open list became the original's; kept so callers need not change.
    pub heap: &'a mut [(u32, u32, u32)],
    /// Every search's node records, one segment each ([`Sliced`]); its length bounds how many
    /// nodes all the searches together hold.
    pub parked: &'a mut [Parked],
}

impl Storage<'_> {
    /// Storage of no tiles, to stand in while a caller lends the real one to a search.
    pub fn vacant() -> Self {
        let vacant = Storage {
            stamp: &mut [],
            cost: &mut [],
            parent: &mut [],
            state: &mut [],
            heap: &mut [],
            parked: &mut [],
        };
        assert!(vacant.stamp.is_empty() && vacant.parked.is_empty());
        vacant
    }
}

/// One node of a search (the original's 32-byte A* node, `AllocateAStarNode_0041fa30`): its
/// tile (`y × side + x`), its parent and list neighbours as indices within the search's
/// segment ([`NONE`] for none), its cost so far `g` and total `f` (`g` plus the heuristic),
/// and the list it is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parked {
    pub tile: u32,
    pub parent: u32,
    pub next: u32,
    pub prev: u32,
    pub g: u32,
    pub f: u32,
    pub set: u32,
}

/// Node records a game's storage holds: room for many long searches suspended at once. The
/// original keeps each queued machine's nodes on its own, as many as it needs, so a search that
/// finds no room for another stops the game: ended where it got, it would part from the original
/// without a word. The most in use in eighty recorded games and four of one to three hours was
/// 36,550.
pub const PARKED_TILES: u32 = 1 << 20;

/// The heads of a search's lists (the storage's `+0x24` fast list head, `+0x28` its tail,
/// `+0x18` the open buckets and `+0x14` the closed ones), as node indices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lists {
    fast_head: u32,
    fast_tail: u32,
    open: [u32; BUCKETS],
    closed: [u32; BUCKETS],
}

impl Default for Lists {
    fn default() -> Self {
        Lists { fast_head: NONE, fast_tail: NONE, open: [NONE; BUCKETS], closed: [NONE; BUCKETS] }
    }
}

/// A list of the storage.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Fast,
    Open(usize),
    Closed(usize),
}

/// A search run a slice at a time, as the original's queued tile machines are (`EEPathManager`,
/// `notes/movement.md` 2.5): its ends, the box it keeps to, its expansion cap, how far it has
/// got, and where its nodes lie in [`Storage::parked`] (its first [`HEADER`] records holding
/// its lists' heads between slices).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sliced {
    pub start: (u32, u32),
    pub goal: (u32, u32),
    /// The tiles it may enter, `(x_min, y_min, x_max, y_max)` inclusive.
    pub bounds: (u32, u32, u32, u32),
    /// Expansions it may make in all (the machine's "Tile Cap", `+0x90`).
    pub cap: u32,
    /// Nodes taken off the open list so far (the machine's `+0x10`).
    pub expansions: u32,
    /// The bounded goal's flag (`EEAIAStarBoundedPathGoal::Prepare` 00412948 sets the goal's
    /// `+0x2a`, the machine's `+0x96`): a failed search ends on the first node nearest the
    /// goal, passable or not.
    pub bounded: bool,
    /// Its segment of [`Storage::parked`]; `count` is 0 before the first slice.
    pub first: u32,
    pub count: u32,
}

/// `EEAIBPGModifierEnemyIsAttackableByUnit` (vtable 00825c54) on a bounded goal: after the
/// goal test has decided on each node taken off the open list, `IsGoalNode` (0041230d) calls
/// its `CheckNode` (00413df4), which compares the node's tile with the goal's reference point
/// (the goal's `+0x84`), and when the two `int` squares summed (`FUN_0041210d`, in the x87) are
/// at most `range_squared` (the modifier's `+0x28`, an `f32`), moves both the reference point
/// and the point the goal test aims at (the goal's `+0xc`) to the node. The heuristic and a
/// failed search's nearest node keep the first goal (the machine's `+4`/`+8`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub range_squared: f32,
    /// The goal's `+0x84`: (0, 0) at the start of every search, as the goal's constructor
    /// and its `Reset` (0041221f, through `FUN_00412e80` and `FUN_0041d60c` on its sub-object
    /// at `+0x30`) leave it, and only `CheckNode` writes it.
    pub reference: (u32, u32),
    /// The goal's `+0xc` once moved (none while it is the goal): the point the goal test and
    /// `SearchDone` measure from.
    pub aim: Option<(u32, u32)>,
}

/// How a slice left its search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Not finished: its nodes are kept. `expansions` is what the slice adds to the path
    /// manager's budget (the machine's `+0x18`).
    Suspended { expansions: u32 },
    /// Finished: the path is written, start first, `length` tiles (its first ones when the
    /// whole path, `total` tiles, is longer than the buffer), ending on `end`. `settled` is
    /// the bounded goal's `+0x2d` ([`Search::settled`]).
    Done {
        expansions: u32,
        length: u32,
        total: u32,
        outcome: Outcome,
        end: (u32, u32),
        settled: bool,
    },
}

impl Sliced {
    /// A search from `start` to `goal` inside `bounds`, of at most `cap` expansions.
    pub fn new(
        start: (u32, u32),
        goal: (u32, u32),
        bounds: (u32, u32, u32, u32),
        cap: u32,
    ) -> Sliced {
        assert!(bounds.0 <= start.0 && start.0 <= bounds.2, "the start is inside the box");
        assert!(bounds.1 <= start.1 && start.1 <= bounds.3, "the start is inside the box");
        assert!(cap >= 1, "a search expands at least its start");
        Sliced { start, goal, bounds, cap, ..Sliced::default() }
    }

    /// The same search for the bounded goal ([`Sliced::bounded`]).
    pub fn bounded(self) -> Sliced {
        assert!(self.count == 0, "set before the first slice");
        assert!(!self.bounded);
        Sliced { bounded: true, ..self }
    }

    fn inside(&self, (x, y): (u32, u32)) -> bool {
        assert!(self.bounds.0 <= self.bounds.2 && self.bounds.1 <= self.bounds.3, "a box");
        (self.bounds.0..=self.bounds.2).contains(&x) && (self.bounds.1..=self.bounds.3).contains(&y)
    }
}

/// Moves the segment of `sliced` to `*used`, the end of the records in use, so a slice can add
/// to it; false when it does not fit. Segments before it stay where they are. The records link
/// one another by indices within the segment, so they move as they are.
pub fn move_to_end(parked: &mut [Parked], sliced: &mut Sliced, used: &mut u32) -> bool {
    assert!(sliced.first + sliced.count <= *used, "a segment in use");
    assert!(crate::map::index(*used) <= parked.len());
    if sliced.first + sliced.count == *used {
        return true;
    }
    if crate::map::index(*used + sliced.count) > parked.len() {
        return false;
    }
    let (from, to) = (crate::map::index(sliced.first), crate::map::index(*used));
    parked.copy_within(from..from + crate::map::index(sliced.count), to);
    sliced.first = *used;
    *used += sliced.count;
    true
}

/// Moves the segment of `sliced` down to `*cursor` and advances the cursor past it: called on
/// every live search in the order their segments lie, it packs the records together.
pub fn pack(parked: &mut [Parked], sliced: &mut Sliced, cursor: &mut u32) {
    assert!(sliced.count == 0 || sliced.first >= *cursor, "segments are packed in order");
    assert!(crate::map::index(sliced.first + sliced.count) <= parked.len());
    if sliced.count > 0 {
        let from = crate::map::index(sliced.first);
        parked
            .copy_within(from..from + crate::map::index(sliced.count), crate::map::index(*cursor));
    }
    sliced.first = *cursor;
    *cursor += sliced.count;
}

/// How a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The path ends at the goal, or beside an impassable goal.
    Reached,
    /// The search failed (the goal's `+0x28`, the machine's `+0x94`, set by `SearchDone`
    /// 0041cc0f): the open list ran out, the expansion cap was reached, or the node reached
    /// stands on an impassable tile. The path ends where `SelectPartialPathEnd_004a5d16` says.
    Partial,
}

/// The original's expansion cap (`FUN_004a0e2f`): the straight-line distance, rounded down,
/// times 375 under 16 tiles, 140 up to 80, 145 beyond.
#[allow(clippy::cast_possible_truncation, reason = "a distance under 2 × 512 tiles")]
pub fn expansion_cap(start: (u32, u32), goal: (u32, u32)) -> u32 {
    let dx = start.0.abs_diff(goal.0) as f32;
    let dy = start.1.abs_diff(goal.1) as f32;
    let distance = sqrt(dx * dx + dy * dy) as u32;
    let per_tile = if distance < 16 {
        375
    } else if distance <= 80 {
        140
    } else {
        145
    };
    let cap = distance.max(1) * per_tile;
    assert!((140..=1024 * 145).contains(&cap));
    cap
}

/// The expansion cap when the unit cannot cross water and its ends lie in different areas
/// (`FUN_004a0e2f`): 40 a tile of the same distance, since the goal is out of reach anyway.
#[allow(clippy::cast_possible_truncation, reason = "a distance under 2 × 512 tiles")]
pub fn expansion_cap_across(start: (u32, u32), goal: (u32, u32)) -> u32 {
    let dx = start.0.abs_diff(goal.0) as f32;
    let dy = start.1.abs_diff(goal.1) as f32;
    let distance = sqrt(dx * dx + dy * dy) as u32;
    let across = distance.max(1) * 40;
    assert!(across < expansion_cap(start, goal), "fewer expansions than within one area");
    assert!(across >= 40, "at least one tile's worth");
    across
}

/// A sliced search's price of a step between two neighbouring tiles.
pub type StepCost<'c> = dyn Fn((u32, u32), (u32, u32)) -> u32 + 'c;

#[derive(Debug)]
/// A search over a `side`×`side` grid of tiles, where `passable(x, y)` says whether the unit
/// may stand on a tile.
pub struct Search<'s, 'a> {
    side: u32,
    generation: u32,
    storage: &'s mut Storage<'a>,
    /// The running search's lists, read from its segment's header for a slice, and its
    /// segment.
    lists: Lists,
    first: u32,
    count: u32,
    /// Tiles a new search's cache holds blocked from its start ([`Search::blocking`]).
    blocked: &'s [(u16, u16)],
    /// The bounded goal's modifier that moves the goal ([`Search::reaching`]), when it has one.
    reach: Option<Reach>,
    /// Whether the running search is the bounded machine's, whose storage keeps its closed
    /// nodes on one list ([`Search::bucket_of`]).
    one_closed_list: bool,
}

/// How a slice's loop stopped.
enum Stop {
    /// Its slice cap was spent: the search waits for another slice.
    Suspended,
    /// The search is over: `SearchDone` decides whether it failed. `node` is the node taken
    /// off the open list at the goal, or none (the open list ran out, or the cap was reached).
    Done { node: Option<u32> },
}

impl<'s, 'a> Search<'s, 'a> {
    /// `generation` must differ from every earlier search's over this storage (a counter).
    pub fn new(side: u32, generation: u32, storage: &'s mut Storage<'a>) -> Search<'s, 'a> {
        let tiles = crate::map::index(side * side);
        assert!((2..=crate::map::SIDE_MAX).contains(&side));
        assert!(storage.stamp.len() == tiles && storage.cost.len() == tiles);
        assert!(storage.state.len() == tiles, "a state a tile");
        assert!(generation != 0, "zero is the stamp of a never-visited tile");
        Search {
            side,
            generation,
            storage,
            lists: Lists::default(),
            first: 0,
            count: 0,
            blocked: &[],
            reach: None,
            one_closed_list: false,
        }
    }

    /// The same search with the bounded goal's modifier that moves its goal ([`Reach`]),
    /// `range_squared` its `+0x28`. Such a search must run in one slice, as the original's
    /// bounded machine runs, so the moving goal lives in the search alone.
    pub fn reaching(self, range_squared: f32) -> Search<'s, 'a> {
        assert!(self.reach.is_none(), "set once");
        assert!(range_squared >= 0.0, "a square");
        let reach = Reach { range_squared, reference: (0, 0), aim: None };
        Search { reach: Some(reach), ..self }
    }

    /// Where the goal test aimed when the search ended, for a search with a [`Reach`].
    pub fn aim(&self) -> Option<(u32, u32)> {
        let aim = self.reach.and_then(|reach| reach.aim);
        assert!(aim.is_none_or(|(x, y)| x < self.side && y < self.side), "on the grid");
        aim
    }

    /// The point the goal test aims at: the goal, unless a [`Reach`] has moved it.
    fn aim_of(&self, sliced: &Sliced) -> (u32, u32) {
        let aim = self.reach.and_then(|reach| reach.aim).unwrap_or(sliced.goal);
        assert!(self.reach.is_none() || sliced.bounded, "only a bounded goal moves");
        assert!(aim.0 < self.side && aim.1 < self.side, "an aim on the grid");
        aim
    }

    /// `CheckNode` (00413df4) on the node at `tile` ([`Reach`]).
    fn check_node(&mut self, tile: (u32, u32)) {
        assert!(tile.0 < self.side && tile.1 < self.side, "a node on the grid");
        let Some(reach) = self.reach.as_mut() else { return };
        let (dx, dy) = (
            i64::from(tile.0) - i64::from(reach.reference.0),
            i64::from(tile.1) - i64::from(reach.reference.1),
        );
        // Two `int` squares, each exact, summed in the x87: exact in an `f64` for map tiles.
        #[allow(clippy::cast_precision_loss, reason = "squares of map distances, exact")]
        let squared = (dx * dx) as f64 + (dy * dy) as f64;
        if squared <= f64::from(reach.range_squared) {
            (reach.reference, reach.aim) = (tile, Some(tile));
        }
        assert!(squared >= 0.0, "a square");
    }

    /// The same search with `tiles` marked blocked in a new search's passability cache before
    /// its start is seeded (the goal's slot 4, `UnmarkStoredTiles_0041d412`, through
    /// `EEAIAStarStorage::MarkTile` 0042034e with 0): its neighbour tests never enter them,
    /// though the goal test and the partial end, which ask afresh, see them as they are. Tiles
    /// off the grid are skipped, as `MarkTile` skips them.
    pub fn blocking(self, tiles: &'s [(u16, u16)]) -> Search<'s, 'a> {
        assert!(self.count == 0, "set before a slice");
        assert!(self.blocked.is_empty(), "set once");
        Search { blocked: tiles, ..self }
    }

    /// Finds a path from `start` to `goal`, writing its tiles, start first, into `path`, and
    /// returns how many and how the search ended. A path longer than `path` is truncated to
    /// its first tiles (the unit repaths when it gets there).
    pub fn find(
        &mut self,
        start: (u32, u32),
        goal: (u32, u32),
        passable: &dyn Fn(u32, u32) -> bool,
        path: &mut [(u32, u32)],
    ) -> (u32, Outcome) {
        let (length, outcome, end) = self.find_ending(start, goal, passable, path);
        assert!(end.0 < self.side && end.1 < self.side, "an end on the map");
        assert!(length >= 1);
        (length, outcome)
    }

    /// [`Search::find`], also returning the tile the whole path ends on, which a truncated
    /// path does not reach. The search runs at once over the whole map with the base step
    /// costs, its nodes from the start of [`Storage::parked`], which no suspended search may
    /// be holding.
    pub fn find_ending(
        &mut self,
        start: (u32, u32),
        goal: (u32, u32),
        passable: &dyn Fn(u32, u32) -> bool,
        path: &mut [(u32, u32)],
    ) -> (u32, Outcome, (u32, u32)) {
        assert!(
            start.0 < self.side && start.1 < self.side && goal.0 < self.side && goal.1 < self.side
        );
        assert!(!path.is_empty());
        let whole = (0, 0, self.side - 1, self.side - 1);
        let mut sliced = Sliced::new(start, goal, whole, expansion_cap(start, goal));
        let mut used = 0;
        let costs = (passable, &step_cost as &StepCost<'_>);
        let Progress::Done { length, outcome, end, .. } =
            self.slice(&mut sliced, &mut used, costs, u32::MAX, path)
        else {
            unreachable!("an unlimited slice finishes")
        };
        assert_eq!(used, 0, "the nodes are released");
        (length, outcome, end)
    }

    /// Runs one slice of `sliced` (`TileAStarSearch_004a5428`): it takes nodes off the open
    /// list until one reaches the goal, the list runs out, the cap is reached, or the slice
    /// has expanded `slice_cap + 1` nodes (the machine's `+0x8c`, compared with `+0x18` after
    /// each expansion; `u32::MAX` for none). Its segment must end at `*used`
    /// ([`move_to_end`]); nodes it adds go there. A search that is done writes its path into
    /// `path` and releases its segment.
    /// `cost(from, to)` prices each step, never below [`step_cost`].
    pub fn slice(
        &mut self,
        sliced: &mut Sliced,
        used: &mut u32,
        (passable, cost): (&dyn Fn(u32, u32) -> bool, &StepCost<'_>),
        slice_cap: u32,
        path: &mut [(u32, u32)],
    ) -> Progress {
        assert!(sliced.first + sliced.count == *used, "the segment is at the end");
        assert!(!path.is_empty());
        assert!(self.reach.is_none() || (sliced.count == 0 && slice_cap == u32::MAX), "at once");
        let bounds = Sliced { ..*sliced };
        let inside = |x: u32, y: u32| bounds.inside((x, y)) && passable(x, y);
        (self.first, self.count) = (sliced.first, sliced.count);
        self.one_closed_list = sliced.bounded;
        if sliced.count > 0 {
            self.load_lists();
            self.unpark();
        } else {
            self.lists = Lists::default();
            self.reserve_header();
            self.seed(sliced, &inside);
        }
        let (stop, spent) = self.run(sliced, (&inside, cost), slice_cap);
        self.store_lists();
        sliced.count = self.count;
        *used = sliced.first + sliced.count;
        let Stop::Done { node } = stop else {
            return Progress::Suspended { expansions: spent };
        };
        let settled = self.settled(sliced, node);
        let (end, outcome) = self.finish(sliced, node, &inside);
        let (length, total) = self.write_path(end, sliced.start, path);
        assert!(crate::map::index(length) <= path.len(), "the path fits the caller's buffer");
        (*used, sliced.count) = (sliced.first, 0);
        let end = end.map_or(sliced.start, |at| self.xy(self.node(at).tile));
        Progress::Done { expansions: spent, length, total, outcome, end, settled }
    }

    /// The first slice's start node (`AStarSeedStartNodeManhattan_004a53b0`): cost 0, its
    /// estimate to the goal, into the open list.
    fn seed(&mut self, sliced: &Sliced, inside: &dyn Fn(u32, u32) -> bool) {
        for (x, y) in self.blocked {
            let (x, y) = (u32::from(*x), u32::from(*y));
            if x < self.side && y < self.side {
                self.cache(self.tile((x, y)), false);
            }
        }
        // The start's passability is asked first, through the cache, and the answer dropped.
        let _ = self.cached(sliced.start.0, sliced.start.1, inside);
        let start = self.tile(sliced.start);
        let node = self.alloc(start);
        let f = self.heuristic(sliced.start, sliced.goal);
        (self.node_mut(node).g, self.node_mut(node).f) = (0, f);
        self.insert_open(node);
        assert_eq!(self.lookup(start, OPEN), Some(node), "the start is open");
        let blocked = u32::try_from(self.blocked.len()).expect("a short list");
        assert!(self.count <= HEADER + 2 + blocked, "the start follows its cached tiles");
    }

    /// The search loop. Returns how it stopped and the slice's count of expansions after the
    /// first (`+0x18`), which is what the path manager adds to its budget.
    fn run(
        &mut self,
        sliced: &mut Sliced,
        (inside, cost): (&dyn Fn(u32, u32) -> bool, &StepCost<'_>),
        slice_cap: u32,
    ) -> (Stop, u32) {
        // A slice that spends its count on the cap's last expansion suspends first, and the
        // next one expands once more before the cap ends it, as the original's checks run.
        assert!(sliced.expansions <= sliced.cap, "a search that is not done");
        assert!(self.count > HEADER, "the start is listed");
        sliced.expansions += 1;
        let mut node = self.pop();
        for spent in 0..=sliced.cap {
            let done = node.is_none_or(|at| self.reached(at, self.aim_of(sliced), inside));
            if let Some(at) = node {
                self.check_node(self.xy(self.node(at).tile));
            }
            let Some(at) = node.filter(|_| !done) else {
                return (Stop::Done { node }, spent);
            };
            self.expand(at, sliced.goal, (inside, cost));
            self.add_closed(at);
            if spent >= slice_cap {
                return (Stop::Suspended, spent);
            }
            if sliced.expansions >= sliced.cap {
                return (Stop::Done { node: None }, spent);
            }
            sliced.expansions += 1;
            node = self.pop();
        }
        unreachable!("the cap ends the search first")
    }

    /// The goal's `+0x2d` after `SearchDone` (00412274 for the bounded goal, 0041cc0f for the
    /// tile goal): copied from the goal's `+0x2a`, which only the bounded goal sets
    /// (`EEAIAStarBoundedPathGoal::Prepare` 00412948), when the search ended on a node within
    /// a tile of the goal (each way) or with no node and nothing left open. A search the cap
    /// ended with nodes still open leaves it clear. Read before the partial end takes nodes
    /// off the lists. On the bounded machine it is `+0xad`, which ends a unit's request
    /// without a full search and has its path installed (`DeliverPath_004a327e`).
    fn settled(&self, sliced: &Sliced, node: Option<u32>) -> bool {
        let near = node.is_some_and(|at| {
            let (x, y) = self.xy(self.node(at).tile);
            let aim = self.aim_of(sliced);
            x.abs_diff(aim.0) <= 1 && y.abs_diff(aim.1) <= 1
        });
        let dry = node.is_none() && self.open_empty();
        assert!(!(near && dry), "a node or none");
        assert!(node.is_none() || near, "a search ends on a node only at the goal");
        sliced.bounded && (near || dry)
    }

    /// Whether no node is open: the fast list and every open bucket empty (`SearchDone`'s
    /// test of the storage's `+0x24`, `+0x20` and `+0x18`).
    fn open_empty(&self) -> bool {
        assert!(self.count >= HEADER, "a segment with its lists");
        let empty = self.lists.fast_head == NONE && self.lists.open.iter().all(|h| *h == NONE);
        assert!(!empty || self.lists.fast_tail == NONE, "an empty fast list has no tail");
        empty
    }

    /// `SearchDone` (0041cc0f) and what follows it: the search failed when no node reached
    /// the goal, when the node that did stands on an impassable tile, or when it came off
    /// the open list as the cap's last; then the node goes to the closed list and
    /// `SelectPartialPathEnd_004a5d16` picks the end. Returns the end node (none for the
    /// start node the original makes when nothing is left) and the outcome.
    fn finish(
        &mut self,
        sliced: &Sliced,
        node: Option<u32>,
        inside: &dyn Fn(u32, u32) -> bool,
    ) -> (Option<u32>, Outcome) {
        let failed = node.is_none_or(|at| {
            let (x, y) = self.xy(self.node(at).tile);
            !inside(x, y) || sliced.expansions >= sliced.cap
        });
        if !failed {
            assert!(node.is_some(), "a search that did not fail reached the goal");
            return (node, Outcome::Reached);
        }
        if let Some(at) = node {
            self.add_closed(at);
        }
        let end = self.partial_end(sliced, inside);
        assert!(end.is_none_or(|at| self.node(at).set == SET_NONE), "taken off its list");
        (end, Outcome::Partial)
    }

    /// `SelectPartialPathEnd_004a5d16`: takes the nearest node (`AStarTakeLowestNode_004a6339`)
    /// until one stands on a passable tile, dropping the others; for the bounded goal the
    /// first, passable or not. None when the lists run out (the original then ends on a new
    /// node at the start).
    fn partial_end(&mut self, sliced: &Sliced, inside: &dyn Fn(u32, u32) -> bool) -> Option<u32> {
        assert!(self.count >= HEADER, "a segment with its header");
        assert!(sliced.goal.0 < self.side && sliced.goal.1 < self.side, "a goal on the map");
        for _ in 0..=self.count {
            let node = self.take_nearest(sliced.goal)?;
            let (x, y) = self.xy(self.node(node).tile);
            if sliced.bounded || inside(x, y) {
                return Some(node);
            }
        }
        unreachable!("each pass takes a node off the lists")
    }

    /// `AStarTakeLowestNode_004a6339`: the open node and the closed node nearest the goal
    /// (`RemoveNearestOpen` 0041fe7e, `RemoveNearestClosed` 0041fd53); of the two the one of
    /// lower `f`, the open one on a tie, and the other goes back (the open one by
    /// `InsertOpenNode_0041f876`, the closed one at its bucket's head).
    fn take_nearest(&mut self, goal: (u32, u32)) -> Option<u32> {
        let open = self.nearest(true, goal);
        let closed = self.nearest(false, goal);
        assert!(open.is_none_or(|o| self.node(o).set == SET_NONE), "taken off its list");
        assert!(closed.is_none_or(|c| self.node(c).set == SET_NONE), "taken off its list");
        let (Some(open), Some(closed)) = (open, closed) else { return open.or(closed) };
        if self.node(closed).f < self.node(open).f {
            self.insert_open(open);
            Some(closed)
        } else {
            self.add_closed(closed);
            Some(open)
        }
    }

    /// The node of the open (or closed) lists nearest `goal` by Manhattan distance, the first
    /// found on a tie, taken off its list: the fast list from its head, then the buckets from
    /// the last to the first, each from its head. A bounded search's closed nodes are all in one
    /// ([`Search::bucket_of`]).
    fn nearest(&mut self, open: bool, goal: (u32, u32)) -> Option<u32> {
        let mut best: Option<(u32, u32)> = None;
        // The open side also scans the storage's `+0x20` list between the two, which nothing
        // fills.
        let lists = if open { BUCKETS + 1 } else { BUCKETS };
        for at in 0..lists {
            let list = if !open {
                List::Closed(BUCKETS - 1 - at)
            } else if at == 0 {
                List::Fast
            } else {
                List::Open(BUCKETS - at)
            };
            let mut node = self.head(list);
            for _ in 0..=self.count {
                if node == NONE {
                    break;
                }
                let (x, y) = self.xy(self.node(node).tile);
                let distance = x.abs_diff(goal.0) + y.abs_diff(goal.1);
                if best.is_none_or(|(_, nearest)| distance < nearest) {
                    best = Some((node, distance));
                }
                node = self.node(node).next;
            }
        }
        let node = best.map(|(node, _)| node)?;
        assert!(self.node(node).set != SET_NONE, "found on a list");
        self.unlink(node);
        assert_eq!(self.node(node).set, SET_NONE);
        Some(node)
    }

    /// `PathGoalReached_0041cca8`: the goal tile, or, when the goal is impassable, a tile one
    /// step from it. A diagonal step counts only when the tile one step further out and the
    /// goal itself are passable (the original tests `node + d` and `node − d` for the offset
    /// `d` from the goal, not the corners), so beside an impassable goal it never does.
    fn reached(&self, node: u32, goal: (u32, u32), inside: &dyn Fn(u32, u32) -> bool) -> bool {
        assert!(goal.0 < self.side && goal.1 < self.side, "a goal on the map");
        let at = self.xy(self.node(node).tile);
        let (dx, dy) = (at.0.abs_diff(goal.0), at.1.abs_diff(goal.1));
        if dx > 1 || dy > 1 {
            return false;
        }
        if at == goal {
            return true;
        }
        if inside(goal.0, goal.1) {
            return false;
        }
        if dx == 0 || dy == 0 {
            return true;
        }
        let beyond = self.offset(at, sign(at.0, goal.0), sign(at.1, goal.1));
        let outer = beyond.is_some_and(|(x, y)| inside(x, y));
        assert!(dx == 1 && dy == 1, "a diagonal neighbour of the goal");
        outer && inside(goal.0, goal.1)
    }

    /// Relaxes the neighbours of `node` in the original's order: the four straight ones whose
    /// tile is passable, then each diagonal past a passable straight one, never the parent's
    /// tile (`(0, 0)` for the start, which has none).
    fn expand(
        &mut self,
        node: u32,
        goal: (u32, u32),
        (inside, cost): (&dyn Fn(u32, u32) -> bool, &StepCost<'_>),
    ) {
        let at = self.xy(self.node(node).tile);
        let parent = self.node(node).parent;
        let parent_at = if parent == NONE { (0, 0) } else { self.xy(self.node(parent).tile) };
        assert!(parent == NONE || parent_at != at, "a parent on another tile");
        let passable = STRAIGHTS.map(|(dx, dy)| {
            self.offset(at, dx, dy).filter(|(x, y)| self.cached(*x, *y, inside)).is_some()
        });
        for ((dx, dy), open) in STRAIGHTS.into_iter().zip(passable) {
            let next = self.offset(at, dx, dy).filter(|_| open);
            if let Some(next) = next.filter(|n| *n != parent_at) {
                self.relax(node, next, goal, cost);
            }
        }
        for ((dx, dy), (a, b)) in DIAGONALS {
            let next = self.offset(at, dx, dy).filter(|_| passable[a] || passable[b]);
            let next = next.filter(|n| *n != parent_at && self.cached(n.0, n.1, inside));
            if let Some(next) = next {
                self.relax(node, next, goal, cost);
            }
        }
        assert_eq!(self.node(node).set, SET_NONE, "the node being expanded is on no list");
    }

    /// `RelaxAStarNeighbor_004a5e13`: the step from `node` to `next` prices `g`. An open node
    /// no dearer stays; a closed node no dearer stays, a dearer one is taken off the closed
    /// list and its record made the new open node (the original frees it and at once takes
    /// it back from the free list); an open node made cheaper is moved
    /// (`EEAIAStarStorage::UpdateOpen` 0041fc4e).
    fn relax(&mut self, node: u32, next: (u32, u32), goal: (u32, u32), cost: &StepCost<'_>) {
        let at = self.xy(self.node(node).tile);
        let tile = self.tile(next);
        let (open, closed) = (self.lookup(tile, OPEN), self.lookup(tile, CLOSED));
        // The price walks the units listed on the tile, and most neighbours are listed already
        // and cheap: one the barest step cannot better is left before it is asked. A goal that
        // moves prices every step alike, under a diagonal's base.
        let barest = if self.reach.is_some() { STRAIGHT } else { step_cost(at, next) };
        let least = self.node(node).g + barest;
        if open.is_some_and(|o| least >= self.node(o).g)
            || closed.is_some_and(|c| self.node(c).g <= least)
        {
            return;
        }
        let price = cost(at, next);
        // The game's terms only add to the base cost, but a bounded goal's modifier may price
        // every step alike (`EEAIBPGModifierEnemyIsAttackableByUnit::GetMoveCost` 00413e65: 10).
        assert!(price >= barest, "a step costs at least its base");
        let g = self.node(node).g + price;
        assert!(g < u32::MAX / 2, "costs stay small");
        if open.is_some_and(|o| g >= self.node(o).g) {
            return;
        }
        if closed.is_some_and(|c| self.node(c).g <= g) {
            return;
        }
        let f = g + self.heuristic(next, goal);
        if let Some(open) = open {
            (self.node_mut(open).g, self.node_mut(open).parent) = (g, node);
            if self.node(open).f != f {
                self.node_mut(open).f = f;
                self.update_open(open);
            }
            return;
        }
        let reused = closed.inspect(|c| self.unlink(*c));
        let new = reused.unwrap_or_else(|| self.alloc(tile));
        (self.node_mut(new).parent, self.node_mut(new).g, self.node_mut(new).f) = (node, g, f);
        self.insert_open(new);
    }
}

/// The storage's lists (`EEAIAStarStorage`, `notes/movement.md` 2.3).
impl Search<'_, '_> {
    /// `InsertOpenNode_0041f876`: into the fast list before its first node of no lower `f`
    /// when the list holds a node of no lower `f` than this one, else at the head of its
    /// bucket.
    fn insert_open(&mut self, node: u32) {
        assert_eq!(self.node(node).set, SET_NONE, "on no list yet");
        let tail = self.lists.fast_tail;
        if tail != NONE && self.node(node).f <= self.node(tail).f {
            self.insert_sorted(node);
        } else {
            self.push_head(self.bucket_of(node, true), node);
        }
        self.mark(node, OPEN);
        assert!(matches!(self.node(node).set, SET_FAST | SET_BUCKET), "listed open");
    }

    /// `EEAIAStarStorage::UpdateOpen` (0041fc4e), for a node whose `f` fell: taken off its list
    /// and put back as [`Search::insert_open`] puts a node.
    fn update_open(&mut self, node: u32) {
        assert!(matches!(self.node(node).set, SET_FAST | SET_BUCKET), "an open node");
        self.unlink(node);
        self.insert_open(node);
        assert!(self.lookup(self.node(node).tile, OPEN) == Some(node));
    }

    /// `EEAIAStarStorage::InsertSorted` (00420385): before the fast list's first node whose `f`
    /// is no lower, or at its tail, so among equal `f` the newest comes off first.
    fn insert_sorted(&mut self, node: u32) {
        let f = self.node(node).f;
        let mut at = self.lists.fast_head;
        for _ in 0..=self.count {
            if at == NONE || f <= self.node(at).f {
                break;
            }
            at = self.node(at).next;
        }
        if at == NONE {
            let tail = self.lists.fast_tail;
            (self.node_mut(node).prev, self.node_mut(node).next) = (tail, NONE);
            if tail == NONE {
                self.lists.fast_head = node;
            } else {
                self.node_mut(tail).next = node;
            }
            self.lists.fast_tail = node;
        } else {
            let prev = self.node(at).prev;
            (self.node_mut(node).prev, self.node_mut(node).next) = (prev, at);
            if prev == NONE {
                self.lists.fast_head = node;
            } else {
                self.node_mut(prev).next = node;
            }
            self.node_mut(at).prev = node;
        }
        self.node_mut(node).set = SET_FAST;
        assert!(self.lists.fast_head != NONE && self.lists.fast_tail != NONE);
        assert_eq!(self.node(self.lists.fast_tail).next, NONE, "the tail ends the list");
    }

    /// `EEAIAStarStorage::PopBestNode_00420030`: the fast list's head; when the list is empty
    /// it is first refilled from the buckets. None when no node is open.
    fn pop(&mut self) -> Option<u32> {
        if self.lists.fast_head == NONE {
            self.refill();
        }
        let node = self.lists.fast_head;
        if node == NONE {
            assert!(self.lists.open.iter().all(|head| *head == NONE), "no node is open");
            return None;
        }
        self.unlink(node);
        assert_eq!(self.node(node).set, SET_NONE);
        Some(node)
    }

    /// The fast list's refill: the buckets from the last to the first, each from its head,
    /// keeping 15 nodes; the first 15 are kept as found, the highest `f` among them marked
    /// (the latest found on a tie), and each later node of lower `f` than the mark replaces it,
    /// the mark then moving to the highest `f` (the earliest kept on a tie). The kept nodes go
    /// into the fast list from the last kept to the first, each sorted in.
    fn refill(&mut self) {
        assert_eq!(self.lists.fast_head, NONE, "refilled only when empty");
        assert_eq!(self.lists.fast_tail, NONE, "refilled only when empty");
        let mut kept = [NONE; REFILL];
        let (mut seen, mut filled, mut mark) = (0usize, 0usize, None::<usize>);
        for bucket in (0..BUCKETS).rev() {
            let mut node = self.lists.open[bucket];
            for _ in 0..=self.count {
                if node == NONE {
                    break;
                }
                let f = self.node(node).f;
                if seen < REFILL {
                    if mark.is_none_or(|m| f >= self.node(kept[m]).f) {
                        mark = Some(filled);
                    }
                    (kept[filled], filled) = (node, filled + 1);
                } else if let Some(m) = mark
                    && f < self.node(kept[m]).f
                {
                    kept[m] = node;
                    let mut highest = 0;
                    for at in 1..REFILL {
                        if self.node(kept[at]).f > self.node(kept[highest]).f {
                            highest = at;
                        }
                    }
                    mark = Some(highest);
                }
                seen += 1;
                node = self.node(node).next;
            }
        }
        assert!(filled <= REFILL && (filled == 0) == mark.is_none());
        for &node in kept[..filled].iter().rev() {
            self.unlink(node);
            self.insert_sorted(node);
            self.mark(node, OPEN);
        }
    }

    /// `EEAIAStarStorage::AddClosed` (0041f80b): at the head of its closed bucket, or, for the
    /// bounded machine, `EEAIAStarFastStorage::AddClosed` (0041a092): at the head of the one
    /// closed list.
    fn add_closed(&mut self, node: u32) {
        assert_eq!(self.node(node).set, SET_NONE, "on no list yet");
        self.push_head(self.bucket_of(node, false), node);
        self.mark(node, CLOSED);
        assert_eq!(self.node(node).set, SET_CLOSED);
    }

    /// Puts `node` at the head of bucket list `list`.
    fn push_head(&mut self, list: List, node: u32) {
        let head = self.head(list);
        (self.node_mut(node).prev, self.node_mut(node).next) = (NONE, head);
        if head != NONE {
            self.node_mut(head).prev = node;
        }
        self.set_head(list, node);
        assert_eq!(self.head(list), node, "the new head");
        self.node_mut(node).set =
            if matches!(list, List::Closed(_)) { SET_CLOSED } else { SET_BUCKET };
        assert!(list != List::Fast, "the fast list is kept sorted");
    }

    /// Takes `node` off its list, which then joins its neighbours, and clears its tile's state.
    fn unlink(&mut self, node: u32) {
        let list = match self.node(node).set {
            SET_FAST => List::Fast,
            SET_BUCKET => self.bucket_of(node, true),
            SET_CLOSED => self.bucket_of(node, false),
            _ => unreachable!("a listed node"),
        };
        let Parked { prev, next, tile, .. } = *self.node(node);
        if prev == NONE {
            assert_eq!(self.head(list), node, "a node without a predecessor heads its list");
            self.set_head(list, next);
        } else {
            self.node_mut(prev).next = next;
        }
        if next != NONE {
            self.node_mut(next).prev = prev;
        }
        if list == List::Fast && self.lists.fast_tail == node {
            self.lists.fast_tail = prev;
        }
        let record = self.node_mut(node);
        (record.prev, record.next, record.set) = (NONE, NONE, SET_NONE);
        self.storage.state[crate::map::index(tile)] &= CACHED;
        assert!(self.head(list) != node, "no longer its list's head");
    }

    /// The open (or closed) bucket of `node`'s tile: `(16 x + y) mod 53` (the hash's fold of
    /// its top four bits never applies on a map). The bounded machine's storage,
    /// `EEAIAStarFastStorage`, finds a tile's node through a table by tile (`+0x4c`) and links
    /// every closed node on one list (`+0x1c`), kept here as the first closed bucket. So of
    /// closed nodes equally near the goal, its partial end is the one closed last.
    fn bucket_of(&self, node: u32, open: bool) -> List {
        if !open && self.one_closed_list {
            assert!(self.node(node).tile < self.side * self.side, "a tile of the grid");
            return List::Closed(0);
        }
        let (x, y) = self.xy(self.node(node).tile);
        let hash = x * 16 + y;
        assert!(hash & 0xf000_0000 == 0, "the fold does not apply");
        let bucket = crate::map::index(hash) % BUCKETS;
        assert!(bucket < BUCKETS);
        if open { List::Open(bucket) } else { List::Closed(bucket) }
    }

    fn head(&self, list: List) -> u32 {
        let head = match list {
            List::Fast => self.lists.fast_head,
            List::Open(bucket) => self.lists.open[bucket],
            List::Closed(bucket) => self.lists.closed[bucket],
        };
        assert!(head == NONE || (HEADER..self.count).contains(&head), "a node of the segment");
        assert!(head == NONE || self.node(head).prev == NONE, "a head has no predecessor");
        head
    }

    fn set_head(&mut self, list: List, node: u32) {
        match list {
            List::Fast => self.lists.fast_head = node,
            List::Open(bucket) => self.lists.open[bucket] = node,
            List::Closed(bucket) => self.lists.closed[bucket] = node,
        }
        assert!(node == NONE || (HEADER..self.count).contains(&node), "a node of the segment");
    }

    /// Records `node` as its tile's open (or closed) node.
    fn mark(&mut self, node: u32, state: u8) {
        assert!(self.node(node).set != SET_NONE, "a listed node");
        let tile = self.node(node).tile;
        self.fresh(tile);
        let at = crate::map::index(tile);
        self.storage.state[at] = (self.storage.state[at] & CACHED) | state;
        self.storage.cost[at] = node;
        assert!(state == OPEN || state == CLOSED);
    }

    /// The node `tile` holds in `state`, if any.
    fn lookup(&self, tile: u32, state: u8) -> Option<u32> {
        assert!(tile < self.side * self.side, "a tile on the map");
        let at = crate::map::index(tile);
        let held =
            self.storage.stamp[at] == self.generation && self.storage.state[at] & LISTED == state;
        let node = held.then(|| self.storage.cost[at]);
        assert!(node.is_none_or(|n| self.node(n).tile == tile), "the tile's own node");
        node
    }

    /// Starts `tile`'s state afresh when an earlier search (or slice) left it.
    fn fresh(&mut self, tile: u32) {
        let at = crate::map::index(tile);
        if self.storage.stamp[at] != self.generation {
            (self.storage.stamp[at], self.storage.state[at]) = (self.generation, 0);
        }
    }

    /// `GetCachedTilePassability_004a5ef5`: whether the unit may enter `(x, y)`, asked once a
    /// search: the first answer is kept in the tile's state (and, so a later slice keeps it, in
    /// a record of the segment), and later tests read it, whatever has since changed on the
    /// map. Only the expansion's neighbour tests go through it; the goal test, `SearchDone`
    /// and the partial end ask afresh.
    fn cached(&mut self, x: u32, y: u32, inside: &dyn Fn(u32, u32) -> bool) -> bool {
        assert!(self.count >= HEADER, "a search with its segment");
        let tile = self.tile((x, y));
        self.fresh(tile);
        let at = crate::map::index(tile);
        let state = self.storage.state[at];
        if state & CACHED != 0 {
            assert!(state & CACHED != CACHED, "passable or blocked, not both");
            return state & CACHED_PASSABLE != 0;
        }
        let passable = inside(x, y);
        self.cache(tile, passable);
        passable
    }

    /// Keeps `passable` as `tile`'s answer for the rest of the search: in the tile's state and
    /// in a record of the segment.
    fn cache(&mut self, tile: u32, passable: bool) {
        self.fresh(tile);
        let record = self.alloc(tile);
        assert_eq!(self.node(record).set, SET_NONE, "a fresh record");
        self.node_mut(record).set = SET_CACHE;
        self.node_mut(record).g = u32::from(passable);
        let bit = if passable { CACHED_PASSABLE } else { CACHED_BLOCKED };
        let at = crate::map::index(tile);
        self.storage.state[at] = (self.storage.state[at] & !CACHED) | bit;
        assert!(self.storage.state[at] & CACHED == bit, "one answer");
    }

    /// A new node on `tile` at the end of the segment. The original takes one more from
    /// `operator new`, so with none left here the game stops ([`PARKED_TILES`]).
    fn alloc(&mut self, tile: u32) -> u32 {
        let at = self.first + self.count;
        assert!(
            crate::map::index(at) < self.storage.parked.len(),
            "the searches' storage is full: {at} records, {} of them this search's",
            self.count
        );
        self.storage.parked[crate::map::index(at)] =
            Parked { tile, parent: NONE, next: NONE, prev: NONE, g: 0, f: 0, set: SET_NONE };
        self.count += 1;
        assert!(tile < self.side * self.side);
        assert!(self.count > HEADER, "nodes follow the header");
        self.count - 1
    }

    /// Takes the segment's first [`HEADER`] records for its lists' heads.
    fn reserve_header(&mut self) {
        assert_eq!(self.count, 0, "a fresh segment");
        assert!(
            crate::map::index(self.first + HEADER) <= self.storage.parked.len(),
            "the searches' storage is full: {} records, and a search begins",
            self.first
        );
        self.count = HEADER;
        assert!(self.lists == Lists::default(), "empty lists");
        // Written at once, its spare words too, so the records in use hold nothing left by an
        // earlier search.
        let from = crate::map::index(self.first);
        self.storage.parked[from..from + crate::map::index(HEADER)].fill(Parked::default());
        self.store_lists();
    }

    /// The header's words, in order: the fast list's head and tail, the open buckets, the
    /// closed buckets.
    fn header_word(&mut self, word: usize) -> &mut u32 {
        assert!(word < HEADER_WORDS);
        assert!(self.count >= HEADER, "a segment with its header");
        let record = &mut self.storage.parked[crate::map::index(self.first) + word / 7];
        let fields = [&mut record.tile, &mut record.parent, &mut record.next, &mut record.prev];
        match word % 7 {
            at @ 0..=3 => fields.into_iter().nth(at).expect("four"),
            4 => &mut record.g,
            5 => &mut record.f,
            _ => &mut record.set,
        }
    }

    /// Reads the lists' heads from the segment's header.
    fn load_lists(&mut self) {
        assert!(self.count >= HEADER, "a segment with its header");
        let mut words = [NONE; HEADER_WORDS];
        for (at, word) in words.iter_mut().enumerate() {
            *word = *self.header_word(at);
        }
        self.lists.fast_head = words[0];
        self.lists.fast_tail = words[1];
        self.lists.open.copy_from_slice(&words[2..2 + BUCKETS]);
        self.lists.closed.copy_from_slice(&words[2 + BUCKETS..]);
        assert!((self.lists.fast_head == NONE) == (self.lists.fast_tail == NONE));
    }

    /// Writes the lists' heads into the segment's header.
    fn store_lists(&mut self) {
        let mut words = [NONE; HEADER_WORDS];
        (words[0], words[1]) = (self.lists.fast_head, self.lists.fast_tail);
        words[2..2 + BUCKETS].copy_from_slice(&self.lists.open);
        words[2 + BUCKETS..].copy_from_slice(&self.lists.closed);
        for (at, word) in words.into_iter().enumerate() {
            *self.header_word(at) = word;
        }
        assert!((self.lists.fast_head == NONE) == (self.lists.fast_tail == NONE));
        assert!(self.count >= HEADER, "a segment with its header");
    }

    /// Writes the segment's listed nodes back into the grids under this search's generation.
    fn unpark(&mut self) {
        assert!(self.count >= HEADER, "a segment with its header");
        for node in HEADER..self.count {
            let state = match self.node(node).set {
                SET_FAST | SET_BUCKET => OPEN,
                SET_CLOSED => CLOSED,
                SET_CACHE => {
                    let Parked { tile, g, .. } = *self.node(node);
                    self.fresh(tile);
                    let bit = if g == 0 { CACHED_BLOCKED } else { CACHED_PASSABLE };
                    self.storage.state[crate::map::index(tile)] |= bit;
                    continue;
                }
                _ => continue,
            };
            self.mark(node, state);
        }
        assert!(crate::map::index(self.first + self.count) <= self.storage.parked.len());
    }

    fn node(&self, node: u32) -> &Parked {
        &self.storage.parked[crate::map::index(self.first + node)]
    }

    fn node_mut(&mut self, node: u32) -> &mut Parked {
        &mut self.storage.parked[crate::map::index(self.first + node)]
    }

    /// Writes the path ending on `end` (the start alone for none) into `path`, start first,
    /// keeping its first tiles when it is longer; returns the tiles kept and the whole path's
    /// length.
    fn write_path(
        &self,
        end: Option<u32>,
        start: (u32, u32),
        path: &mut [(u32, u32)],
    ) -> (u32, u32) {
        let Some(end) = end else {
            path[0] = start;
            return (1, 1);
        };
        // Count the chain, then fill from the back; the chain is bounded by the nodes.
        let mut length: u32 = 0;
        let mut node = end;
        for _ in 0..self.count {
            length += 1;
            node = self.node(node).parent;
            if node == NONE {
                break;
            }
        }
        assert!(node == NONE, "the chain ends at the start");
        let kept = length.min(u32::try_from(path.len()).expect("small"));
        assert!(kept >= 1 && kept <= length);
        let (mut node, mut position) = (end, length);
        for _ in 0..length {
            position -= 1;
            if position < kept {
                path[crate::map::index(position)] = self.xy(self.node(node).tile);
            }
            node = self.node(node).parent;
        }
        assert_eq!(position, 0);
        (kept, length)
    }

    fn xy(&self, tile: u32) -> (u32, u32) {
        assert!(tile < self.side * self.side);
        let at = (tile % self.side, tile / self.side);
        assert!(at.1 < self.side, "a row on the map");
        at
    }

    fn tile(&self, at: (u32, u32)) -> u32 {
        assert!(at.0 < self.side && at.1 < self.side);
        let tile = at.1 * self.side + at.0;
        assert!(tile < self.side * self.side);
        tile
    }

    fn offset(&self, at: (u32, u32), dx: i32, dy: i32) -> Option<(u32, u32)> {
        let x = at.0.checked_add_signed(dx).filter(|x| *x < self.side)?;
        assert!(dx.abs() <= 1 && dy.abs() <= 1, "a neighbour's offset");
        let y = at.1.checked_add_signed(dy).filter(|y| *y < self.side)?;
        assert!(x.abs_diff(at.0) <= 1 && y.abs_diff(at.1) <= 1, "neighbors are one step away");
        Some((x, y))
    }

    /// `ManhattanHeuristic_004a648d`: the Manhattan distance times 10.
    fn heuristic(&self, at: (u32, u32), goal: (u32, u32)) -> u32 {
        let manhattan = at.0.abs_diff(goal.0) + at.1.abs_diff(goal.1);
        assert!(manhattan <= 2 * self.side);
        assert_eq!(manhattan == 0, at == goal, "the estimate is zero exactly at the goal");
        manhattan * STRAIGHT
    }

    /// Node records a slice of `cap` expansions may add: the header and the start, eight a
    /// node for the `cap + 1` nodes it expands.
    pub fn heap_entries(cap: u32) -> u32 {
        let entries = (cap + 1) * NODES_PER_EXPANSION + 1 + HEADER;
        assert!(entries > cap);
        assert!(entries > HEADER, "room for a node past the header");
        entries
    }
}

/// The step from `goal` toward `at` along one axis, for a neighbour of the goal: +1 or −1.
fn sign(at: u32, goal: u32) -> i32 {
    assert!(at != goal, "a diagonal neighbour differs on both axes");
    assert!(at.abs_diff(goal) == 1, "a neighbour of the goal");
    if at > goal { 1 } else { -1 }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const SIDE: u32 = 12;
    /// A search's start and goal.
    type Ends = ((u32, u32), (u32, u32));
    /// A sliced search's path, outcome and slices taken.
    type Run = (Vec<(u32, u32)>, Outcome, u32);

    /// Grids for a `SIDE`×`SIDE` map and `parked` node records.
    struct Owned {
        stamp: Vec<u32>,
        cost: Vec<u32>,
        parent: Vec<u32>,
        state: Vec<u8>,
        heap: Vec<(u32, u32, u32)>,
        parked: Vec<Parked>,
    }

    impl Owned {
        fn new(parked: usize) -> Owned {
            let tiles = (SIDE * SIDE) as usize;
            Owned {
                stamp: vec![0; tiles],
                cost: vec![0; tiles],
                parent: vec![0; tiles],
                state: vec![0; tiles],
                heap: Vec::new(),
                parked: vec![Parked::default(); parked],
            }
        }

        fn storage(&mut self) -> Storage<'_> {
            Storage {
                stamp: &mut self.stamp,
                cost: &mut self.cost,
                parent: &mut self.parent,
                state: &mut self.state,
                heap: &mut self.heap,
                parked: &mut self.parked,
            }
        }
    }

    /// Runs one search on a 12×12 grid where `blocked` tiles are impassable.
    fn search(
        blocked: &[(u32, u32)],
        start: (u32, u32),
        goal: (u32, u32),
    ) -> (Vec<(u32, u32)>, Outcome) {
        let mut owned = Owned::new(4096);
        let mut storage = owned.storage();
        let mut search = Search::new(SIDE, 1, &mut storage);
        let passable = |x: u32, y: u32| !blocked.contains(&(x, y));
        let mut path = vec![(0u32, 0u32); 64];
        let (length, outcome) = search.find(start, goal, &passable, &mut path);
        path.truncate(length as usize);
        (path, outcome)
    }

    /// Every step moves to a neighboring passable tile, diagonals only past an open corner.
    fn valid(path: &[(u32, u32)], blocked: &[(u32, u32)]) -> bool {
        path.windows(2).all(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (a.0.abs_diff(b.0), a.1.abs_diff(b.1));
            let corner_open = !blocked.contains(&(b.0, a.1)) || !blocked.contains(&(a.0, b.1));
            dx <= 1
                && dy <= 1
                && dx + dy >= 1
                && !blocked.contains(&b)
                && (dx + dy == 1 || corner_open)
        })
    }

    #[test]
    fn finds_paths_around_walls_and_beside_impassable_goals() {
        let (path, outcome) = search(&[], (1, 1), (8, 1));
        assert_eq!(outcome, Outcome::Reached);
        assert_eq!(path.len(), 8, "a straight line: start plus seven steps");
        // A wall at x = 5 with one gap at y = 9.
        let wall: Vec<(u32, u32)> = (0..SIDE).filter(|y| *y != 9).map(|y| (5, y)).collect();
        let (path, outcome) = search(&wall, (2, 2), (8, 2));
        assert_eq!(outcome, Outcome::Reached);
        assert!(valid(&path, &wall) && path.contains(&(5, 9)));
        // The goal is inside a block: the path ends beside it.
        let block = [(8, 8)];
        let (path, outcome) = search(&block, (2, 8), (8, 8));
        assert_eq!(outcome, Outcome::Reached);
        assert_eq!(*path.last().unwrap(), (7, 8));
        // The goal is walled off by a ring two tiles out: the path ends as close as it can.
        let ring: Vec<(u32, u32)> = (6..11)
            .flat_map(|x| (6..11).map(move |y| (x, y)))
            .filter(|(x, y)| *x == 6 || *x == 10 || *y == 6 || *y == 10)
            .collect();
        let (path, outcome) = search(&ring, (1, 1), (8, 8));
        assert_eq!(outcome, Outcome::Partial);
        assert!(valid(&path, &ring));
        assert_eq!(*path.last().unwrap(), (5, 8), "the nearest outside the ring, first found");
        // Two blocked corners stop a diagonal squeeze.
        let corners = [(4, 5), (5, 4)];
        let (path, _) = search(&corners, (4, 4), (5, 5));
        assert!(valid(&path, &corners));
        assert!(path.len() > 2, "no direct diagonal between two blocked corners");
        // One search, one answer.
        assert_eq!(search(&wall, (2, 2), (8, 2)), search(&wall, (2, 2), (8, 2)));
    }

    /// `PathGoalReached_0041cca8`: beside an impassable goal only a straight neighbour ends
    /// the search; a diagonal one would need the goal itself passable. Coming at a blocked
    /// goal along its diagonal, the path goes on to a tile straight beside it.
    #[test]
    fn an_impassable_goal_is_reached_from_straight_beside_it() {
        let (path, outcome) = search(&[(8, 8)], (4, 4), (8, 8));
        assert_eq!(outcome, Outcome::Reached);
        let end = *path.last().unwrap();
        assert_eq!(end.0.abs_diff(8) + end.1.abs_diff(8), 1, "straight beside: {path:?}");
    }

    /// Runs searches slice by slice, round-robin as the path manager does, each slice of
    /// `slice_cap` (expanding one more node than that), and returns each one's path and
    /// outcome and the slices it took.
    fn sliced(
        blocked: &[(u32, u32)],
        ends: &[Ends],
        slice_cap: u32,
        parked_max: usize,
    ) -> Vec<Run> {
        let mut owned = Owned::new(parked_max);
        let mut storage = owned.storage();
        let passable = |x: u32, y: u32| !blocked.contains(&(x, y));
        let whole = (0, 0, SIDE - 1, SIDE - 1);
        let mut searches: Vec<Sliced> =
            ends.iter().map(|(s, g)| Sliced::new(*s, *g, whole, expansion_cap(*s, *g))).collect();
        let mut results = vec![(Vec::new(), Outcome::Partial, 0u32); ends.len()];
        let (mut queue, mut used, mut generation): (Vec<usize>, u32, u32) =
            ((0..ends.len()).collect(), 0, 0);
        for _ in 0..10_000 {
            let Some(at) = (!queue.is_empty()).then(|| queue.remove(0)) else { break };
            generation += 1;
            assert!(move_to_end(storage.parked, &mut searches[at], &mut used));
            let mut path = vec![(0u32, 0u32); 64];
            let mut search = Search::new(SIDE, generation, &mut storage);
            results[at].2 += 1;
            let costs = (&passable as &dyn Fn(u32, u32) -> bool, &step_cost as &StepCost<'_>);
            let before = searches[at].expansions;
            match search.slice(&mut searches[at], &mut used, costs, slice_cap, &mut path) {
                Progress::Suspended { expansions } => {
                    assert_eq!(expansions, slice_cap, "the slice's count, `+0x18`");
                    assert_eq!(searches[at].expansions - before, slice_cap + 1);
                    queue.push(at);
                }
                Progress::Done { length, outcome, .. } => {
                    path.truncate(length as usize);
                    (results[at].0, results[at].1) = (path, outcome);
                }
            }
        }
        assert!(queue.is_empty(), "every search finished");
        results
    }

    /// Runs a search inside the whole grid to its end at once, bounded when asked, and returns
    /// its outcome and the bounded goal's `+0x2d`.
    fn settled(blocked: &[(u32, u32)], ends: Ends, cap: u32, bounded: bool) -> (Outcome, bool) {
        let mut owned = Owned::new(4096);
        let mut storage = owned.storage();
        let passable = |x: u32, y: u32| !blocked.contains(&(x, y));
        let sliced = Sliced::new(ends.0, ends.1, (0, 0, SIDE - 1, SIDE - 1), cap);
        let mut sliced = if bounded { sliced.bounded() } else { sliced };
        let (mut used, mut path) = (0, vec![(0u32, 0u32); 64]);
        let costs = (&passable as &dyn Fn(u32, u32) -> bool, &step_cost as &StepCost<'_>);
        let mut search = Search::new(SIDE, 1, &mut storage);
        let Progress::Done { outcome, settled, .. } =
            search.slice(&mut sliced, &mut used, costs, u32::MAX, &mut path)
        else {
            unreachable!("an unlimited slice finishes")
        };
        (outcome, settled)
    }

    /// `EEAIAStarBoundedPathGoal::SearchDone` (00412274): the bounded goal's `+0x2d` (the
    /// bounded machine's `+0xad`) is set when the search ends on a node beside the goal, even
    /// the cap's last (which fails the search), and when its open list runs dry, which also
    /// fails it; not when the cap ends it with nodes still open, and never for the tile goal.
    #[test]
    fn the_bounded_goal_settles_beside_the_goal_or_when_nothing_is_open() {
        assert_eq!(settled(&[], ((1, 1), (8, 1)), 100, true), (Outcome::Reached, true));
        assert_eq!(settled(&[], ((1, 1), (8, 1)), 100, false), (Outcome::Reached, false));
        // The goal comes off on the third pop, the cap's last.
        assert_eq!(settled(&[], ((1, 1), (3, 1)), 3, true), (Outcome::Partial, true));
        assert_eq!(settled(&[], ((1, 1), (3, 1)), 2, true), (Outcome::Partial, false));
        // A pen round the start: the open list runs dry.
        let pen: Vec<(u32, u32)> = (1..6)
            .flat_map(|x| (1..6).map(move |y| (x, y)))
            .filter(|(x, y)| *x == 1 || *x == 5 || *y == 1 || *y == 5)
            .collect();
        assert_eq!(settled(&pen, ((3, 3), (9, 9)), 100, true), (Outcome::Partial, true));
        assert_eq!(settled(&pen, ((3, 3), (9, 9)), 100, false), (Outcome::Partial, false));
        assert_eq!(settled(&pen, ((3, 3), (9, 9)), 4, true), (Outcome::Partial, false));
    }

    /// `GetCachedTilePassability_004a5ef5`: a tile's passability is asked once a search and
    /// kept across its slices. A wall down x = 5, met in the first slice, is pulled down before
    /// the second: the search still goes round the three wall tiles it tested, while a search
    /// begun afterwards goes straight through.
    #[test]
    fn a_search_keeps_the_passability_it_first_read() {
        let walled = std::cell::Cell::new(true);
        let passable = |x: u32, _: u32| x != 5 || !walled.get();
        let mut owned = Owned::new(4096);
        let mut storage = owned.storage();
        let whole = (0, 0, SIDE - 1, SIDE - 1);
        let mut sliced = Sliced::new((2, 2), (8, 2), whole, expansion_cap((2, 2), (8, 2)));
        let costs = (&passable as &dyn Fn(u32, u32) -> bool, &step_cost as &StepCost<'_>);
        let (mut used, mut path) = (0, vec![(0u32, 0u32); 64]);
        let first =
            Search::new(SIDE, 1, &mut storage).slice(&mut sliced, &mut used, costs, 2, &mut path);
        assert_eq!(first, Progress::Suspended { expansions: 2 }, "(2, 2) to (4, 2) expanded");
        walled.set(false);
        let mut done = None;
        for generation in 2..100 {
            let mut search = Search::new(SIDE, generation, &mut storage);
            if let Progress::Done { length, outcome, .. } =
                search.slice(&mut sliced, &mut used, costs, 2, &mut path)
            {
                done = Some((length, outcome));
                break;
            }
        }
        let (length, outcome) = done.expect("the search finishes");
        let kept = &path[..length as usize];
        assert_eq!(outcome, Outcome::Reached);
        assert!(!kept.iter().any(|t| t.0 == 5 && (1..=3).contains(&t.1)), "round: {kept:?}");
        assert!(kept.iter().any(|t| t.0 == 5), "across the old wall's line");
        let (straight, _) = search(&[], (2, 2), (8, 2));
        assert!(straight.contains(&(5, 2)), "afresh, straight through");
    }

    /// `EEAIBPGModifierEnemyIsAttackableByUnit::CheckNode` (00413df4): its reference point
    /// starts each search at (0, 0), so a start within the range of the map's corner moves the
    /// goal test's aim onto itself, and then onto each node in range of the last; the search
    /// no longer ends at the goal and the cap ends it on the nearest node, failed. Out of the
    /// corner's range nothing moves, and the search reaches the goal; the steps cost 10 each.
    #[test]
    fn a_node_in_range_of_the_reference_moves_the_goal() {
        let run = |range_squared: f32| {
            let mut owned = Owned::new(4096);
            let mut storage = owned.storage();
            let passable = |_: u32, _: u32| true;
            let flat = |_: (u32, u32), _: (u32, u32)| STRAIGHT;
            let whole = (0, 0, SIDE - 1, SIDE - 1);
            let mut sliced = Sliced::new((1, 1), (9, 9), whole, 35).bounded();
            let (mut used, mut path) = (0, vec![(0u32, 0u32); 64]);
            let costs = (&passable as &dyn Fn(u32, u32) -> bool, &flat as &StepCost<'_>);
            let mut search = Search::new(SIDE, 1, &mut storage).reaching(range_squared);
            let Progress::Done { outcome, end, settled, .. } =
                search.slice(&mut sliced, &mut used, costs, u32::MAX, &mut path)
            else {
                unreachable!("an unlimited slice finishes")
            };
            (outcome, end, settled, search.aim().unwrap_or(sliced.goal))
        };
        let (outcome, end, settled, aim) = run(1.0);
        assert_eq!((outcome, end, settled, aim), (Outcome::Reached, (9, 9), true, (9, 9)));
        let (outcome, _, settled, aim) = run(2.0);
        assert_eq!((outcome, settled), (Outcome::Partial, false), "the cap ended it");
        assert!(aim.0 + aim.1 > 2, "the aim followed the nodes from the start: {aim:?}");
    }

    /// A search run in slices of a few expansions, interleaved with two others, finds the same
    /// path as the search run at once.
    #[test]
    fn sliced_searches_find_the_paths_found_at_once() {
        let wall: Vec<(u32, u32)> = (0..SIDE).filter(|y| *y != 9).map(|y| (5, y)).collect();
        let ends = [((2, 2), (8, 2)), ((1, 10), (10, 1)), ((9, 9), (2, 3))];
        let interleaved = sliced(&wall, &ends, 3, 4096);
        for ((start, goal), (path, outcome, slices)) in ends.iter().zip(&interleaved) {
            assert_eq!((path.clone(), *outcome), search(&wall, *start, *goal), "{start:?}");
            assert!(*slices > 1, "the search took more than one slice");
        }
        assert_eq!(interleaved, sliced(&wall, &ends, 3, 4096), "one schedule, one answer");
        let whole = sliced(&wall, &ends, 1000, 4096);
        assert!(whole.iter().all(|r| r.2 == 1), "a large slice finishes at once");
    }

    /// The base step cost (`DefaultUnitMoveCost_0041cfff`): 10 for a step that keeps a
    /// coordinate, 14 for a diagonal, whichever way it runs.
    #[test]
    fn a_step_costs_ten_straight_and_fourteen_across() {
        assert_eq!(step_cost((5, 5), (6, 5)), 10);
        assert_eq!(step_cost((5, 5), (4, 5)), 10);
        assert_eq!(step_cost((5, 5), (5, 6)), 10);
        assert_eq!(step_cost((5, 5), (5, 4)), 10);
        for to in [(4, 4), (6, 4), (6, 6), (4, 6)] {
            assert_eq!(step_cost((5, 5), to), 14, "{to:?}");
        }
    }

    /// The expansion cap (`FUN_004a0e2f`): the whole-tile distance times 375 below 16 tiles,
    /// 140 from 16 to 80 and 145 past 80, and at least one tile's worth; across water
    /// it is 40 a tile.
    #[test]
    fn the_expansion_cap_steps_with_the_distance() {
        assert_eq!(expansion_cap((0, 0), (0, 0)), 375, "no distance counts as one tile");
        assert_eq!(expansion_cap((0, 0), (3, 4)), 5 * 375);
        assert_eq!(expansion_cap((3, 4), (0, 0)), 5 * 375, "either way round");
        assert_eq!(expansion_cap((0, 0), (10, 10)), 14 * 375, "14.14 rounds down");
        assert_eq!(expansion_cap((0, 0), (15, 0)), 15 * 375);
        assert_eq!(expansion_cap((0, 0), (16, 0)), 16 * 140, "16 is the next band");
        assert_eq!(expansion_cap((0, 0), (12, 12)), 16 * 140, "16.97 is 16");
        assert_eq!(expansion_cap((0, 0), (80, 0)), 80 * 140, "80 is in the middle band");
        assert_eq!(expansion_cap((0, 0), (81, 0)), 81 * 145);
        assert_eq!(expansion_cap_across((0, 0), (0, 0)), 40);
        assert_eq!(expansion_cap_across((0, 0), (3, 4)), 5 * 40);
        assert_eq!(expansion_cap_across((0, 0), (200, 0)), 200 * 40);
    }

    /// A search from a tile to itself is that one tile, reached; to an adjacent tile, two.
    #[test]
    fn a_search_to_where_it_stands_is_one_tile() {
        let (path, outcome) = search(&[], (4, 4), (4, 4));
        assert_eq!((path, outcome), (vec![(4, 4)], Outcome::Reached));
        let (path, outcome) = search(&[], (4, 4), (5, 4));
        assert_eq!((path, outcome), (vec![(4, 4), (5, 4)], Outcome::Reached));
        let (path, outcome) = search(&[], (4, 4), (5, 5));
        assert_eq!((path, outcome), (vec![(4, 4), (5, 5)], Outcome::Reached), "one diagonal");
    }

    /// A path starts at the start and ends at the goal, each step a neighbour, whichever way
    /// the pair is ordered, through an open field and past a wall.
    #[test]
    fn paths_run_start_to_goal_both_ways() {
        let wall: Vec<(u32, u32)> = (2..10).map(|y| (6, y)).collect();
        for (start, goal) in [((1, 1), (10, 10)), ((10, 10), (1, 1)), ((1, 5), (10, 5))] {
            let (path, outcome) = search(&wall, start, goal);
            assert_eq!(outcome, Outcome::Reached, "{start:?} {goal:?}");
            assert_eq!((path[0], *path.last().unwrap()), (start, goal));
            assert!(valid(&path, &wall), "{path:?}");
        }
    }

    /// A caller's buffer shorter than the path gets its first tiles, and `find_ending` still
    /// says where the whole path ends.
    #[test]
    fn a_short_buffer_gets_the_first_tiles_and_the_true_end() {
        let mut owned = Owned::new(4096);
        let mut storage = owned.storage();
        let mut search = Search::new(SIDE, 1, &mut storage);
        let mut path = [(0u32, 0u32); 3];
        let (length, outcome, end) = search.find_ending((1, 1), (10, 1), &|_, _| true, &mut path);
        assert_eq!((length, outcome, end), (3, Outcome::Reached, (10, 1)));
        assert_eq!(path, [(1, 1), (2, 1), (3, 1)], "the first three tiles");
    }

    /// A goal behind a moat the whole map wide (`SelectPartialPathEnd_004a5d16`): the path
    /// ends on the visited passable tile nearest the goal by Manhattan distance. Along the
    /// goal's row that is the moat's edge in that row; from below it, the tile on the edge in
    /// the goal's row too, the only one at distance 4.
    #[test]
    fn an_unreachable_goal_ends_nearest_it() {
        let moat: Vec<(u32, u32)> = (0..SIDE).map(|y| (7, y)).collect();
        let (path, outcome) = search(&moat, (2, 5), (10, 5));
        assert_eq!(outcome, Outcome::Partial);
        assert_eq!(path.last(), Some(&(6, 5)), "four from the goal");
        let (path, outcome) = search(&moat, (2, 8), (10, 2));
        assert_eq!(outcome, Outcome::Partial);
        assert!(valid(&path, &moat));
        assert_eq!(path.last(), Some(&(6, 2)), "four from the goal");
    }

    /// A search with its lists laid out by hand.
    fn with_nodes(
        owned: &mut Owned,
        nodes: &[((u32, u32), u32)],
        check: &dyn Fn(&mut Search<'_, '_>),
    ) {
        let mut storage = owned.storage();
        let mut search = Search::new(SIDE, 1, &mut storage);
        search.reserve_header();
        for (at, f) in nodes {
            let tile = search.tile(*at);
            let node = search.alloc(tile);
            search.node_mut(node).f = *f;
            search.insert_open(node);
        }
        check(&mut search);
    }

    /// The tiles of the nodes `pop` gives, in order.
    fn popped(search: &mut Search<'_, '_>) -> Vec<(u32, u32)> {
        let mut tiles = Vec::new();
        while let Some(node) = search.pop() {
            tiles.push(search.xy(search.node(node).tile));
        }
        tiles
    }

    /// `PopBestNode_00420030`'s refill: with the fast list empty, every node goes to its
    /// bucket (`(16 x + y) mod 53`, the newest at the head) and nodes of equal `f` come off
    /// in the buckets' order, the last bucket first and each from its head. Of more than 15
    /// waiting, the 15 lowest `f` are refilled first, in `f` order.
    #[test]
    fn the_fast_list_is_refilled_from_the_buckets_last_first() {
        let mut owned = Owned::new(96);
        // Buckets 1, 2 and 3, then (0, 0) and (3, 5) both in bucket 0, (3, 5) newer.
        let nodes = [((0, 1), 50), ((0, 2), 50), ((0, 3), 50), ((0, 0), 50), ((3, 5), 50)];
        with_nodes(&mut owned, &nodes, &|search| {
            assert_eq!(popped(search), [(0, 3), (0, 2), (0, 1), (3, 5), (0, 0)]);
        });
        // Twenty nodes in rising buckets (0 to 11, then 16 to 23), `f` falling with the
        // bucket; all come off in `f` order however the refills split them.
        let tile = |i: u32| if i < 12 { (0, i) } else { (1, i - 12) };
        let falling: Vec<((u32, u32), u32)> = (0..20).map(|i| (tile(i), 100 - i)).collect();
        with_nodes(&mut owned, &falling, &|search| {
            let order: Vec<(u32, u32)> = popped(search);
            assert_eq!(order, (0..20).rev().map(tile).collect::<Vec<_>>());
        });
        // Rising with the bucket, the refill's replacement keeps the 15 lowest: the first
        // refill is the first 15, and the next five come after them.
        let rising: Vec<((u32, u32), u32)> = (0..20).map(|i| (tile(i), 100 + i)).collect();
        with_nodes(&mut owned, &rising, &|search| {
            let order: Vec<(u32, u32)> = popped(search);
            assert_eq!(order, (0..20).map(tile).collect::<Vec<_>>());
        });
    }

    /// `InsertOpenNode_0041f876`: a node no dearer than the fast list's tail is sorted into the
    /// fast list before the first node of no lower `f` (so it comes off before equals); a
    /// dearer one waits in its bucket until the fast list empties.
    #[test]
    fn a_node_joins_the_fast_list_only_when_no_dearer_than_its_tail() {
        let mut owned = Owned::new(96);
        with_nodes(&mut owned, &[((1, 1), 30), ((1, 2), 40)], &|search| {
            let first = search.pop().unwrap();
            assert_eq!(search.xy(search.node(first).tile), (1, 1), "the lower f");
            // The fast list holds (1, 2) at 40: 40 joins it ahead, 45 waits in its bucket.
            for (at, f) in [((2, 2), 45), ((2, 1), 40)] {
                let node = search.alloc(search.tile(at));
                search.node_mut(node).f = f;
                search.insert_open(node);
            }
            assert_eq!(search.node(search.lists.fast_head).tile, search.tile((2, 1)));
            assert_eq!(popped(search), [(2, 1), (1, 2), (2, 2)]);
        });
    }

    /// `AStarTakeLowestNode_004a6339`: the open and the closed node nearest the goal, the
    /// first found on a tie of distance; of the two the lower `f`, the open one on a tie, the
    /// other put back.
    #[test]
    fn the_partial_end_is_the_nearest_node_of_lower_f() {
        let mut owned = Owned::new(96);
        let open = [((5, 5), 90), ((5, 6), 70)];
        with_nodes(&mut owned, &open, &|search| {
            let closed = search.alloc(search.tile((6, 5)));
            search.node_mut(closed).f = 80;
            search.add_closed(closed);
            // Goal (7, 5): the closed (6, 5) is nearer than either open node; the nearest open
            // one is (5, 5) (distance 2; (5, 6) is 3). Its f of 90 is above the closed 80.
            let taken = search.take_nearest((7, 5)).unwrap();
            assert_eq!(taken, closed, "the closed node's lower f");
            assert!(search.lookup(search.tile((5, 5)), OPEN).is_some(), "put back");
            // Next the nearest open (5, 5) against no closed node.
            let taken = search.take_nearest((7, 5)).unwrap();
            assert_eq!(search.xy(search.node(taken).tile), (5, 5));
            let taken = search.take_nearest((7, 5)).unwrap();
            assert_eq!(search.xy(search.node(taken).tile), (5, 6));
            assert_eq!(search.take_nearest((7, 5)), None, "nothing left");
        });
    }

    /// Closed nodes equally near the goal: the tile machine takes the one in the last bucket
    /// (`RemoveNearestClosed` 0041fd53 over `EEAIAStarStorage`), the bounded machine the one
    /// closed last, its storage holding them on one list (`EEAIAStarFastStorage::AddClosed`
    /// 0041a092).
    #[test]
    fn the_bounded_machine_ends_on_the_nearest_node_closed_last() {
        for (bounded, expected) in [(false, (3, 4)), (true, (4, 3))] {
            let mut owned = Owned::new(96);
            with_nodes(&mut owned, &[], &|search| {
                search.one_closed_list = bounded;
                // Buckets 52 and 14; both are 5 from the goal.
                for at in [(3, 4), (4, 3)] {
                    let node = search.alloc(search.tile(at));
                    search.node_mut(node).f = 80;
                    search.add_closed(node);
                }
                let taken = search.take_nearest((6, 6)).unwrap();
                assert_eq!(search.xy(search.node(taken).tile), expected);
            });
        }
    }

    /// Two equal paths round a blocked tile, worked by hand from the open list (`notes/movement.md`
    /// 2.3). From (2, 5) to (4, 5) past (3, 5): the start's neighbours cost N 40, W 40, S 40,
    /// NW 54, NE 34, SE 34, SW 54 and all go to buckets, NE (3, 4) to bucket 52 and SE (3, 6)
    /// to bucket 1 (16 · 3 + 6 = 54). The refill scans from bucket 52, so NE is kept first,
    /// inserted last, and pops first; from it the goal costs 28. The path goes north, where a
    /// heap that pops the newest of equals would have gone south (SE is pushed after NE).
    #[test]
    fn equal_paths_follow_the_bucket_order() {
        let (path, outcome) = search(&[(3, 5)], (2, 5), (4, 5));
        assert_eq!(outcome, Outcome::Reached);
        assert_eq!(path, vec![(2, 5), (3, 4), (4, 5)]);
        // One row up, (3, 3) and (3, 5) hash to 51 and 53 % 53 = 0: north again.
        let (path, _) = search(&[(3, 4)], (2, 4), (4, 4));
        assert_eq!(path, vec![(2, 4), (3, 3), (4, 4)]);
        // Mirrored, from (4, 5) to (2, 5): NW (3, 4) in bucket 52, SW (3, 6) in bucket 1.
        let (path, _) = search(&[(3, 5)], (4, 5), (2, 5));
        assert_eq!(path, vec![(4, 5), (3, 4), (2, 5)]);
    }

    /// The start has no parent, and the original compares each neighbour with its parent's
    /// coordinates read as zeros (004a5428), so from (1, 1) the step to (0, 0) is never tried:
    /// the path to (0, 0) goes through N (1, 0) (cost 20, popped before W (0, 1) at 20, its
    /// bucket 16 above W's 1), not diagonally.
    #[test]
    fn the_start_never_steps_to_the_corner_tile() {
        let (path, outcome) = search(&[], (1, 1), (0, 0));
        assert_eq!(outcome, Outcome::Reached);
        assert_eq!(path, vec![(1, 1), (1, 0), (0, 0)]);
        let (path, _) = search(&[], (1, 2), (0, 1));
        assert_eq!(path, vec![(1, 2), (0, 1)], "elsewhere the diagonal is taken");
    }

    /// A search begun as the others' records fill the storage, with room for a part of its
    /// header only: the original's searches keep storage of their own, so the game stops.
    #[test]
    #[should_panic(expected = "the searches' storage is full: 49 records, and a search begins")]
    fn a_search_with_no_room_for_its_header_stops_the_game() {
        full_after(49);
    }

    /// The same with room for its header and a few nodes.
    #[test]
    #[should_panic(expected = "the searches' storage is full: 64 records, 24 of them this")]
    fn a_search_with_no_room_for_a_node_stops_the_game() {
        full_after(40);
    }

    /// A search over open ground in a storage of 64 records, `taken` of them another's.
    fn full_after(taken: u32) {
        let mut owned = Owned::new(64);
        let mut storage = owned.storage();
        let mut search = Search::new(SIDE, 1, &mut storage);
        let mut sliced = Sliced::new((1, 1), (9, 9), (0, 0, SIDE - 1, SIDE - 1), 100);
        sliced.first = taken;
        let (mut used, mut path) = (taken, vec![(0u32, 0u32); 64]);
        let open = |_: u32, _: u32| true;
        let costs = (&open as &dyn Fn(u32, u32) -> bool, &step_cost as &StepCost<'_>);
        let _ = search.slice(&mut sliced, &mut used, costs, 15, &mut path);
    }
}
