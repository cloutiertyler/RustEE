//! Routes over the sub-sector graph and the auto-paths they give units (`notes/movement.md`
//! 2.1.2, `crate::subsectors`).
//!
//! **The query** (`SubsectorGraphRouteQuery_004a1681`, from `RequestUnitPath_004a1aff` when
//! `EEUnitClass::PrepareToMove` asks for a goal not yet routed): an A* over sub-sectors from the
//! unit's to the goal's, each node placed at its sector's column and row, the estimate ten times
//! the Manhattan distance in sectors, each step 1 within a sector, 10 along a row or column and
//! 14 across (`GetEdgeCost` 0041e584). A neighbour is entered when the unit's allowance table
//! (`EEUnitClass::BuildTileAllowanceTable` 0061e60c) takes its kind, or it is a gate the unit
//! may pass (`FUN_0042e9de`), and, for a link with corner records, when one of the corners'
//! kinds is allowed (`AcceptNeighbor` 0041e5b6, `HasPassableLink` 0041e5fa). The goal is its
//! sub-sector, or a neighbour of it within a sector when the goal's own kind is not allowed
//! (`IsGoalNode` 0041e3c0). The open list is the graph storage's (`EEAIAStarGraphStorage`): a
//! sorted list fed from 27 hash buckets fifteen at a time, so equal costs pop as the original's.
//! A first slice runs at once; an unfinished search waits in the graph queue, run before the
//! tile queue each tick with the same budget (`ProcessGraphQueue_004a399b`).
//!
//! **The auto-path** (`CreateAutoWaypointGoals_004a26e3`): a found route, goal end first, puts
//! a location goal at the centre of each of its sub-sectors but the start and the one after it
//! in front of the unit's goal, nearest first, and the unit prepares to move to the first. The
//! port keeps them as the unit's auto-waypoint chain ([`Chain`]), which the goal's destination
//! follows while it is the goal routed. `ShouldMoveToNextAutoWaypoint` (9016) lets the unit
//! move on before the tile path ends, and `GetNextAutoWaypoint` (8021) drops the first.

use crate::behavior::Point;
use crate::far_waypoints::{BLOCK, Block, Far};
use crate::subsectors::{KINDS, SUB_SECTORS_MAX, SubSector, kind};
use crate::world::World;

/// Graph searches waiting at once **[port]**. The original's deque grows (004a1681 pushes on it by
/// `FUN_00402314`), so one more stops the game: run to its end at once, as it was, it would come
/// before those ahead of it. An attack ordered to a whole selection asks once a unit, so there is
/// room for one of every unit a lobby's players can have, 4,000 together, twice over. The most seen
/// waiting in a played game is 180; every unit of eight armies of 500 sent across a large map at
/// once, 3,387, which stopped the game when this was 2,048.
pub const ROUTES_MAX: usize = 8192;
/// Nodes one search may open. The original's search has no bound: with no freed node to take
/// again, 0041a3fd asks `operator new` for one. This is a size no map exceeds, not a rule: a
/// search holds at most one node a sub-sector (serials run from 1, so one fewer than
/// [`SUB_SECTORS_MAX`]) and the fresh one a search with none left ends at. With 1,024 a long
/// game's searches left neighbours out (LAN game 491, 149 times).
pub const NODES_MAX: usize = SUB_SECTORS_MAX;
/// Nodes all waiting searches hold together **[port]**. A new search opens some tens in its first
/// slice, and the queue's turn, 32 pops a tick for all of them, adds few more: the 3,387 above held
/// 199,020 at most, 59 each. Without room for one more, once packed, the game stops, as above.
const WAITING_NODES: usize = 508_928;
/// The node pool a world needs: the running search's nodes, then the waiting ones'.
pub const POOL_NODES: usize = NODES_MAX + WAITING_NODES;
const _: () = assert!(WAITING_NODES > NODES_MAX, "room for the longest search to wait");
/// The auto waypoints a unit keeps beside it: the widest map is 63 sectors across, so a route
/// straight across it fits. A walk interrupted again and again gathers more, and the farthest
/// of them lie in `crate::far_waypoints`.
pub const CHAIN_MAX: usize = 64;
/// The unit of a group's route search, which has none.
pub const NO_UNIT: u32 = u32::MAX;
/// The graph storage's hash buckets (`EEAIAStarGraphStorage+0x34`, 0x1b).
const BUCKETS: usize = 27;
/// How many nodes the open list's sorted part takes from the buckets at once.
const REFILL: usize = 15;
/// A query's first slice (`+0x84 = 0xf`) and the cap queued slices grow to.
const FIRST_SLICE: u32 = 15;
const SLICE_MAX: u32 = 32;
const TICK_BUDGET: u32 = 32;
const NIL: u16 = u16::MAX;
const OPEN: u8 = 4;
const CLOSED: u8 = 8;
const _: () = assert!(NODES_MAX < NIL as usize, "node indexes below the nil");
const _: () = assert!(CHAIN_MAX <= u8::MAX as usize);
const _: () = assert!(CHAIN_MAX <= u64::BITS as usize, "a bit a waypoint");

/// One graph node (`EEAIAStarGraphStorage`'s 0x28-byte record): the sub-sector, its parent,
/// the list links, the cost so far (`+0x18`), the estimate (`+0x1c`), their sum (`+0x14`) and
/// its sector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    serial: u16,
    parent: u16,
    prev: u16,
    next: u16,
    total: u32,
    cost: u32,
    estimate: u32,
    sector: (u16, u16),
    state: u8,
}

impl Default for Node {
    fn default() -> Node {
        Node {
            serial: 0,
            parent: NIL,
            prev: NIL,
            next: NIL,
            total: 0,
            cost: 0,
            estimate: 0,
            sector: (0, 0),
            state: 0,
        }
    }
}

/// A unit's auto waypoints, the first to walk to last, the goal they lead to (`order`, behind
/// them in the original's goal queue), and the goal last routed (its target's words with the
/// moving parts left out; whether a goal was routed is the goal's own, `Goal::routed`). While the chain is walked, the unit's goal is a
/// location goal at its first waypoint, as the original's head goal is. A computer's attack
/// goal takes its waypoints `behind` it instead: they wait between the attack, still the head,
/// and the goal kept behind it (`Unit::kept`), which becomes their order once the attack is
/// done. A sub-sector route's waypoints are their tiles' centres; a group's
/// (`crate::cluster_paths`) are exact points (`points`, [`Point::Centre`] for the others).
///
/// The points are kept as their words beside a bit a waypoint (`exact`), not as [`Point`]s: the
/// unit record every tick reads holds this. A second bit a waypoint (`engages`) is its goal's
/// no-engage byte (`+0x30`) clear, set when it is made: a route's waypoint engages when the goal
/// routed is a location goal that does (004a276b), a group's unless that goal is a location goal
/// that does not (005ee21d), so a group's behind an attack do and a route's do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chain {
    pub tiles: [(u16, u16); CHAIN_MAX],
    points: [[u32; 3]; CHAIN_MAX],
    exact: u64,
    engages: u64,
    pub count: u8,
    /// The waypoints farther than those here, once there are more than fit
    /// (`crate::far_waypoints`).
    pub far: Far,
    pub routed: Option<(u8, u32, u32)>,
    pub order: crate::behavior::Goal,
    pub behind: bool,
}

/// Whether the auto waypoints a route makes for a goal at `target` let the unit fight on the way
/// (`CreateAutoWaypointGoals_004a26e3`): a location goal's own byte, and a heal goal's too, the
/// one other class cast to `EEUGLocation` there, for `EEUGHealUnit` derives from it and leaves
/// the no-engage byte (`+0x30`) clear (00612a8a). So a healer may fight on its way to a patient,
/// though its heal goal is no location goal (`+5` 15) to `IsAttackMovePending`.
fn waypoints_engage(target: &crate::behavior::Target) -> bool {
    use crate::behavior::Target;
    let engages = match target {
        Target::Location { facing, .. } => facing.engage,
        Target::Heal { .. } => true,
        _ => false,
    };
    assert!(!engages || !matches!(target, Target::None), "a goal to walk to");
    assert!(!engages || !matches!(target, Target::Unit { .. }), "an attack's do not");
    engages
}

/// For tests: `unit` walks to one auto waypoint at `tile` first, its goal its order behind it.
#[cfg(test)]
pub(crate) fn put_behind_waypoint(unit: &mut crate::units::Unit, tile: (u16, u16)) {
    let order = unit.goal;
    unit.chain = Chain { count: 1, routed: Some(route_key(&order.target)), order, ..unit.chain };
    let engages = waypoints_engage(&order.target);
    unit.chain.put(0, tile, Point::Centre, engages);
    unit.goal.target = unit.chain.target(0);
    assert_eq!(unit.order_goal(), order, "the order waits behind");
    assert_eq!(unit.chain.head(&unit.goal), Some(tile), "the waypoint leads");
}

impl Default for Chain {
    fn default() -> Chain {
        Chain {
            tiles: [(0, 0); CHAIN_MAX],
            points: [[0; 3]; CHAIN_MAX],
            exact: 0,
            engages: 0,
            count: 0,
            far: Far::default(),
            routed: None,
            order: crate::behavior::Goal::default(),
            behind: false,
        }
    }
}

impl Chain {
    /// A chain of `count` waypoints a save names next, for the route `routed`.
    pub(crate) fn read(count: u8, routed: Option<(u8, u32, u32)>) -> Chain {
        assert!(usize::from(count) <= CHAIN_MAX, "the reader refused a longer one");
        assert!(count == 0 || routed.is_some(), "no waypoints without a route");
        Chain { count, routed, ..Chain::default() }
    }

    /// How many waypoints the walk has, those put away with them.
    pub fn waypoints(&self) -> usize {
        assert!(usize::from(self.count) <= CHAIN_MAX, "a bounded chain");
        assert!(self.far.is_empty() || self.count > 0, "the nearest are here");
        usize::from(self.count) + self.far.len()
    }

    /// The chain's farthest [`BLOCK`] waypoints as a block of `crate::far_waypoints`.
    pub(crate) fn first_block(&self) -> Block {
        assert!(usize::from(self.count) >= BLOCK, "as many at least");
        let mut block = Block::EMPTY;
        block.tiles.copy_from_slice(&self.tiles[..BLOCK]);
        block.points.copy_from_slice(&self.points[..BLOCK]);
        let low = |bits: u64| u32::try_from(bits & u64::from(u32::MAX)).expect("masked");
        (block.exact, block.engages) = (low(self.exact), low(self.engages));
        assert_eq!(block.tiles[..], self.tiles[..BLOCK], "copied");
        block
    }

    /// Takes a full chain's farthest [`BLOCK`] waypoints out of it, for the caller to put away.
    pub(crate) fn shed(&mut self) -> Block {
        assert_eq!(usize::from(self.count), CHAIN_MAX, "a full chain");
        let block = self.first_block();
        self.tiles.copy_within(BLOCK.., 0);
        self.points.copy_within(BLOCK.., 0);
        self.tiles[CHAIN_MAX - BLOCK..].fill((0, 0));
        self.points[CHAIN_MAX - BLOCK..].fill([0; 3]);
        (self.exact, self.engages) = (self.exact >> BLOCK, self.engages >> BLOCK);
        self.count -= u8::try_from(BLOCK).expect("a byte");
        assert!(self.count > 0, "the nearest stay");
        block
    }

    /// Puts `block`'s waypoints back behind the chain's.
    pub(crate) fn regain(&mut self, block: &Block) {
        let held = usize::from(self.count);
        assert!(held + BLOCK <= CHAIN_MAX, "room for a block");
        self.tiles.copy_within(..held, BLOCK);
        self.points.copy_within(..held, BLOCK);
        self.tiles[..BLOCK].copy_from_slice(&block.tiles);
        self.points[..BLOCK].copy_from_slice(&block.points);
        self.exact = self.exact << BLOCK | u64::from(block.exact);
        self.engages = self.engages << BLOCK | u64::from(block.engages);
        self.count += u8::try_from(BLOCK).expect("a byte");
        assert_eq!(usize::from(self.count), held + BLOCK, "a block more");
    }

    /// The point of auto waypoint `at`.
    pub fn point(&self, at: usize) -> Point {
        assert!(at < CHAIN_MAX, "a place of the chain");
        let [x, y, z] = self.points[at];
        let exact = self.exact >> at & 1 == 1;
        assert!(exact || [x, y, z] == [0; 3], "a centre keeps no words");
        if exact { Point::Exact { x, y, z } } else { Point::Centre }
    }

    /// Whether auto waypoint `at`'s goal lets the unit fight on the way (`+0x30` clear).
    pub fn engages(&self, at: usize) -> bool {
        assert!(at < CHAIN_MAX, "a place of the chain");
        let engages = self.engages >> at & 1 == 1;
        assert!(!engages || self.engages != 0, "its bit");
        engages
    }

    /// Whether any goal of the walk, a waypoint's or the order's, is a location goal that lets
    /// the unit fight on the way.
    pub(crate) fn any_engages(&self) -> bool {
        assert!(usize::from(self.count) <= CHAIN_MAX);
        let order = matches!(self.order.target,
            crate::behavior::Target::Location { facing, .. } if facing.engage);
        // The bits past the count are clear ([`Chain::pass`], [`Chain::clear_waypoints`]).
        assert!(self.count as usize == CHAIN_MAX || self.engages >> self.count == 0, "clear");
        order || self.engages != 0
    }

    /// Puts auto waypoint `at` on `tile` at `point`, its goal one that `engages` or not.
    pub(crate) fn put(&mut self, at: usize, tile: (u16, u16), point: Point, engages: bool) {
        assert!(at < CHAIN_MAX, "a place of the chain");
        self.tiles[at] = tile;
        self.engages = self.engages & !(1 << at) | u64::from(engages) << at;
        self.exact &= !(1 << at);
        self.points[at] = [0; 3];
        if let Point::Exact { x, y, z } = point {
            self.exact |= 1 << at;
            self.points[at] = [x, y, z];
        }
        assert!(self.point(at) == point, "kept");
    }

    /// The location goal's target at auto waypoint `at`.
    pub fn target(&self, at: usize) -> crate::behavior::Target {
        assert!(at < usize::from(self.count), "a waypoint held");
        let (x, y) = self.tiles[at];
        let point = self.point(at);
        let facing = crate::behavior::Facing::NONE.with_engage(self.engages(at));
        let target = crate::behavior::Target::Location { x, y, point, facing };
        assert!(at < CHAIN_MAX);
        target
    }

    /// Empties the chain's waypoints. The goal they led to goes with them: a chain without
    /// waypoints leads nowhere, and an original's file, whose queue holds no such goal, could
    /// not keep it.
    pub(crate) fn clear_waypoints(&mut self) {
        (self.count, self.far) = (0, Far::default());
        self.order = crate::behavior::Goal::default();
        self.tiles = [(0, 0); CHAIN_MAX];
        (self.points, self.exact, self.engages) = ([[0; 3]; CHAIN_MAX], 0, 0);
        assert!(self.tiles().is_empty());
    }

    /// The next auto waypoint, while `goal` is the location goal at it.
    pub fn head(&self, goal: &crate::behavior::Goal) -> Option<(u16, u16)> {
        let at = usize::from(self.count).wrapping_sub(1);
        let head = (self.count > 0 && !self.behind).then(|| self.tiles[at]);
        let head = head.filter(|_| goal.target == self.target(at) && self.order.is_some());
        assert!(usize::from(self.count) <= CHAIN_MAX);
        assert!(head.is_none() || self.routed.is_some());
        head
    }

    /// Whether the chain's waypoints wait at `goal`, one of the goal queue behind its head: their
    /// first, or the attack they wait behind. A laid waypoint is another walk's
    /// (`crate::laid_waypoints`), even at the same place.
    pub(crate) fn leads_from(&self, goal: &crate::behavior::Goal) -> bool {
        let first = !goal.auto() && self.head(goal).is_some();
        let leads = first || (self.behind && self.count > 0 && self.routed(&goal.target));
        assert!(!leads || self.count > 0, "waypoints to lead along");
        assert!(!leads || goal.is_some(), "a goal to wait at");
        leads
    }

    /// Whether `target` has been routed already.
    pub fn routed(&self, target: &crate::behavior::Target) -> bool {
        let routed = self.routed == Some(route_key(target));
        assert!(usize::from(self.count) <= CHAIN_MAX);
        assert!(!routed || self.routed.is_some());
        routed
    }

    /// The goal at `from` now names `into`, the unit that replaced its own (`crate::unit_swaps`):
    /// it is the same goal, so what it was routed to is still its.
    pub(crate) fn rerouted(
        &mut self,
        from: &crate::behavior::Target,
        into: &crate::behavior::Target,
    ) {
        if self.routed(from) {
            self.routed = Some(route_key(into));
            assert!(self.routed(into), "routed still");
        }
        assert!(usize::from(self.count) <= CHAIN_MAX);
    }

    /// The goal after the first auto waypoint: the next auto waypoint's location goal, or the
    /// order the chain leads to once none is left. Drops the first waypoint.
    pub(crate) fn pass(&mut self) -> crate::behavior::Goal {
        assert!(self.count > 0, "a waypoint to pass");
        assert!(self.count > 1 || self.far.is_empty(), "the next is here (`bring_back`)");
        self.count -= 1;
        // The passed tile is cleared: nothing reads past the count, and a save keeps only the
        // tiles up to it.
        self.put(usize::from(self.count), (0, 0), Point::Centre, false);
        let next = if self.count > 0 {
            let target = self.target(usize::from(self.count) - 1);
            crate::behavior::Goal { target, player: self.order.player, attempts: 0 }
        } else {
            core::mem::take(&mut self.order)
        };
        assert!(next.is_some(), "a goal follows");
        next
    }

    /// Whether waypoints wait behind `goal`, the attack they were routed for, with `kept` to
    /// lead to.
    pub fn waits_behind(&self, goal: &crate::behavior::Goal, kept: &crate::behavior::Goal) -> bool {
        let waits = self.behind && self.count > 0 && kept.is_some() && self.routed(&goal.target);
        assert!(!waits || matches!(goal.target, crate::behavior::Target::Unit { .. }));
        assert!(usize::from(self.count) <= CHAIN_MAX);
        waits
    }

    /// The attack done, the waiting waypoints come to the head: their order is the goal that
    /// was kept, and the first waypoint's location goal is returned for the head.
    pub(crate) fn come_forward(&mut self, kept: crate::behavior::Goal) -> crate::behavior::Goal {
        assert!(self.behind && self.count > 0, "waypoints waiting");
        assert!(kept.is_some(), "a goal to lead to");
        (self.behind, self.order) = (false, kept);
        let target = self.target(usize::from(self.count) - 1);
        // The waypoints' goals copied the attack's `+0x1c`, clear for an attack they wait behind.
        crate::behavior::Goal { target, player: false, attempts: 0 }
    }

    /// The waypoints, the first to walk to last.
    pub fn tiles(&self) -> &[(u16, u16)] {
        let tiles = &self.tiles[..usize::from(self.count)];
        assert!(tiles.len() <= CHAIN_MAX);
        tiles
    }
}

/// The identity of a goal for routing: its target's words, without the tile an attack goal
/// updates, an exploration's window or a healer's clock.
pub fn route_key(target: &crate::behavior::Target) -> (u8, u32, u32) {
    let (tag, first, second) = target.words();
    let key = match tag {
        2 | 6 | 8 => (tag, first, 0),
        _ => (tag, first, second),
    };
    assert!(key.0 == tag, "the same kind of goal");
    assert!(key.1 == first);
    key
}

/// One graph search (`EEAIAStarGraphMachine` with its storage and goal): whose, toward which
/// tile, its nodes in the pool, the open list's sorted part and buckets, the closed
/// list, the allowance table, and its counters (`+0x10` pops, the slice cap `+0x84`, the cap
/// `+0x88`, the turns `+0x30`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    pub unit: u32,
    /// A group's route query (`QueueRouteQuery_004a15e7`, `crate::cluster_paths`): its request
    /// id (path manager `+0xd0`); 0 for a unit's, whose `unit` it is keyed by. A group's search
    /// has no unit ([`NO_UNIT`]).
    pub request: u32,
    /// The wall planner's query (`EEAIGPGModifierComputerPlayerWallPlanner`, whose acceptance
    /// 00414870 asks `IsSegmentPassable` 00414780 of a gate): never queued.
    planner: bool,
    /// A land attack sub-group's route planner (`crate::computer::land_route`), whose step
    /// cost and acceptance replace the search's own (`FUN_004a65bc`, `FUN_004a65e4`).
    land: Option<crate::computer::land_route::Planner>,
    pub goal: (u16, u16),
    /// Where its nodes start among the waiting searches' ([`WAITING_NODES`]), while it waits.
    first: u32,
    target: u16,
    target_sector: (u16, u16),
    kinds: [bool; KINDS],
    player: u8,
    /// Whether its steps avoid `player`'s enemies (the modifier PrepareToMove gives a computer
    /// player's citizens, `crate::enemy_avoidance`).
    avoid: bool,
    sorted: (u16, u16),
    buckets: [u16; BUCKETS],
    closed: u16,
    nodes: u16,
    pops: u32,
    pub slice_cap: u32,
    cap: u32,
    pub turns: u32,
}

/// How a slice left a search.
enum Slice {
    Suspended(u32),
    /// Done: the final node (`NIL` for none) and the expansions of the slice.
    Done(u16, u32),
}

/// The graph queue (path manager `+0x70..+0x80`), front first, and the flag PrepareToMove
/// raises for the path request it makes when its goal is not routed yet.
#[derive(Clone, Copy, Debug)]
pub struct Queue {
    searches: [Search; ROUTES_MAX],
    length: u32,
    /// The first place past the waiting searches' nodes; those taken out leave holes below it
    /// until [`World::pack_waiting_nodes`].
    top: u32,
    pub(crate) routing: bool,
}

impl Search {
    /// A search with no nodes, its first slice's cap set.
    const EMPTY: Search = Search {
        unit: 0,
        request: 0,
        planner: false,
        land: None,
        goal: (0, 0),
        first: 0,
        target: 0,
        target_sector: (0, 0),
        kinds: [false; KINDS],
        player: 0,
        avoid: false,
        sorted: (NIL, NIL),
        buckets: [NIL; BUCKETS],
        closed: NIL,
        nodes: 0,
        pops: 0,
        slice_cap: FIRST_SLICE,
        cap: 0,
        turns: 0,
    };
}

impl Default for Queue {
    #[allow(clippy::large_stack_arrays, reason = "built once, by the caller, for every world")]
    fn default() -> Queue {
        Queue { searches: [Search::EMPTY; ROUTES_MAX], length: 0, top: 0, routing: false }
    }
}

#[cfg(test)]
impl Node {
    /// A node of sub-sector `serial`, told from the others by it.
    pub(crate) fn numbered(serial: u16) -> Node {
        Node { serial, ..Node::default() }
    }
}

impl Queue {
    /// Empties the queue in place, so no copy of it passes through the stack.
    pub(crate) fn reset(&mut self) {
        self.searches.fill(Search::EMPTY);
        (self.length, self.top, self.routing) = (0, 0, false);
        assert!(self.searches().is_empty(), "nothing waits");
    }

    /// What decides later play (`crate::world::fields`): the searches waiting, up to their
    /// count, and the flag.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Queue { searches: _, length, top: _, routing } = self;
        let waiting = self.searches();
        assert!(waiting.len() <= ROUTES_MAX, "a bounded queue");
        assert_eq!(waiting.len(), crate::map::index(*length), "every search waiting");
        (waiting, routing)
    }

    /// A search waits, for a test of what counts only while one does.
    #[cfg(test)]
    pub(crate) fn wait(&mut self) {
        self.length += 1;
    }

    pub fn searches(&self) -> &[Search] {
        let searches = &self.searches[..crate::map::index(self.length)];
        assert!(searches.len() <= ROUTES_MAX);
        assert!(crate::map::index(self.top) <= WAITING_NODES, "within the pool");
        searches
    }

    /// The unit's waiting search's place (`HasAutoPath` 004a14ce).
    fn find(&self, unit: u32) -> Option<usize> {
        self.find_key(unit, 0)
    }

    /// The waiting search of `unit`, or of a group's request `request` (with no unit).
    fn find_key(&self, unit: u32, request: u32) -> Option<usize> {
        let found = self.searches().iter().position(|s| s.unit == unit && s.request == request);
        assert!(found.is_none_or(|at| at < ROUTES_MAX));
        assert!(found.is_none_or(|at| self.searches[at].unit == unit));
        found
    }

    fn take(&mut self, at: usize) -> Search {
        let length = crate::map::index(self.length);
        assert!(at < length, "a waiting search");
        let taken = self.searches[at];
        self.searches.copy_within(at + 1..length, at);
        self.length -= 1;
        if self.length == 0 {
            self.top = 0;
        }
        taken
    }

    fn push_back(&mut self, search: Search) {
        assert!(crate::map::index(self.length) < ROUTES_MAX, "the waiting searches are full");
        assert!(self.find_key(search.unit, search.request).is_none(), "one search a unit");
        self.searches[crate::map::index(self.length)] = search;
        self.length += 1;
    }
}

/// The kinds a class may enter (`EEUnitClass::BuildTileAllowanceTable` 0061e60c): every kind
/// for a flier; else land from tile class 0, cliffs from class 9, shallow water 7..9 from class
/// 10, forest for a class that passes trees, and gates (14) for the classes of `dbunitset` 98
/// (`gate_family`, `FamilySetContains_0052bfa4` on the class's id). A class passing deep water
/// takes water 2 and, by its movement kind (`+0x4e8`), the shore kinds: 10 and 8 (a shore
/// tile) unless it is 1 or 2, 11 and 9 (beside one) unless it is 2, the shallow ones only when
/// it passes shallow water too.
pub fn allowance(class: &crate::classes::Class, gate_family: bool) -> [bool; KINDS] {
    let mut kinds = [false; KINDS];
    if class.can_fly {
        return [true; KINDS];
    }
    let shallow = class.passes[usize::from(TILE_CLASS_SHALLOW)];
    kinds[usize::from(kind::LAND)] = class.passes[0];
    kinds[usize::from(kind::CLIFF)] = class.passes[usize::from(TILE_CLASS_CLIFF)];
    for k in [kind::SHALLOW, 8, 9] {
        kinds[usize::from(k)] = shallow;
    }
    if class.passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] {
        let (near, far) = (matches!(class.movement_kind, 1 | 2), class.movement_kind == 2);
        kinds[usize::from(kind::WATER)] = true;
        (kinds[10], kinds[8]) = (!near, shallow && !near);
        (kinds[11], kinds[9]) = (!far, shallow && !far);
    }
    kinds[usize::from(kind::FOREST)] = class.passes_trees;
    kinds[usize::from(kind::GATE)] = gate_family;
    assert!(!kinds[usize::from(kind::BUILDING)] && !kinds[usize::from(kind::WALL)]);
    kinds
}

/// The unit set whose classes may pass gates (`dbunitset` 98, `0x62`).
pub const GATE_SET: i32 = 98;

const TILE_CLASS_SHALLOW: u8 = 10;
const TILE_CLASS_CLIFF: u8 = 9;

/// The step cost between two sectors (`GetEdgeCost` 0041e584).
fn edge_cost(a: (u16, u16), b: (u16, u16)) -> u32 {
    let cost = if a == b {
        1
    } else if a.0 == b.0 || a.1 == b.1 {
        10
    } else {
        14
    };
    assert!(cost <= 14);
    cost
}

/// Ten times the Manhattan distance between two sectors.
fn estimate(a: (u16, u16), b: (u16, u16)) -> u32 {
    let distance = u32::from(a.0.abs_diff(b.0)) + u32::from(a.1.abs_diff(b.1));
    assert!(distance <= 2 * u32::from(u16::MAX));
    distance * 10
}

/// The bucket of a sector (`HashCoordinatePair_0041a380`, `x · 16 + y` modulo 27).
fn bucket(sector: (u16, u16)) -> usize {
    let mut hash = u32::from(sector.0) * 16 + u32::from(sector.1);
    let high = hash & 0xf000_0000;
    if high != 0 {
        hash ^= high >> 24;
    }
    let at = crate::map::index(hash) % BUCKETS;
    assert!(at < BUCKETS);
    at
}

/// The open and closed lists of the running search over its nodes, the pool's first.
struct Lists<'n> {
    nodes: &'n mut [Node],
    search: Search,
}

impl Lists<'_> {
    fn node(&mut self, at: u16) -> &mut Node {
        assert!(at != NIL && at < self.search.nodes, "a node of the search");
        &mut self.nodes[usize::from(at)]
    }

    /// The node holding `serial` in `state`, if any (`FUN_004a6575`, `FUN_004a658f`).
    fn find(&self, serial: u16, state: u8) -> Option<u16> {
        let nodes = &self.nodes[..usize::from(self.search.nodes)];
        let found = nodes.iter().position(|n| n.serial == serial && n.state == state);
        assert!(found.is_none_or(|at| at < nodes.len()));
        found.map(|at| u16::try_from(at).expect("small"))
    }

    /// A new node. The game stops past [`NODES_MAX`].
    fn alloc(&mut self, serial: u16, sector: (u16, u16)) -> u16 {
        assert!(serial != 0, "a live sub-sector's node");
        let at = self.search.nodes;
        crate::room::place("nodes of a route search", usize::from(at), self.nodes.len());
        self.nodes[usize::from(at)] = Node { serial, sector, ..Node::default() };
        self.search.nodes += 1;
        assert!(usize::from(self.search.nodes) <= NODES_MAX);
        at
    }

    /// A node off every list made anew for the same sub-sector: the original frees it to the
    /// head of a list of free nodes (`FUN_0041a2b8`) and takes the next from that head
    /// (`FUN_0041a3fd`), so the closed node a cheaper step replaces comes back as the new one,
    /// and the nodes reached through it go on leading back through it.
    fn renew(&mut self, at: u16) -> u16 {
        let Node { serial, sector, state, .. } = *self.node(at);
        assert_eq!(state, 0, "off the lists");
        assert!(serial != 0, "a live sub-sector's node");
        *self.node(at) = Node { serial, sector, ..Node::default() };
        at
    }

    /// Puts `at` in front of `before` in the sorted part.
    fn insert_before(&mut self, at: u16, before: u16) {
        assert!(at != NIL && before != NIL, "two nodes of the pool");
        assert!(at != before, "a node goes in front of another");
        let prev = self.node(before).prev;
        self.node(at).next = before;
        self.node(at).prev = prev;
        self.node(before).prev = at;
        if prev == NIL {
            self.search.sorted.0 = at;
        } else {
            self.node(prev).next = at;
        }
        assert_eq!(self.node(at).next, before);
        assert_eq!(self.node(before).prev, at);
    }

    /// The first node of the sorted part costing at least `total`.
    fn first_not_below(&mut self, total: u32) -> Option<u16> {
        let mut at = self.search.sorted.0;
        assert!(at == NIL || self.node(at).prev == NIL, "the sorted part's head has no prev");
        for _ in 0..NODES_MAX {
            if at == NIL {
                return None;
            }
            if total <= self.node(at).total {
                assert_eq!(self.node(at).state, OPEN, "the sorted part holds open nodes");
                return Some(at);
            }
            at = self.node(at).next;
        }
        unreachable!("a list of the search's nodes")
    }

    fn push_bucket(&mut self, at: u16) {
        let slot = bucket(self.node(at).sector);
        let head = self.search.buckets[slot];
        if head != NIL {
            self.node(head).prev = at;
        }
        self.node(at).next = head;
        self.node(at).prev = NIL;
        self.search.buckets[slot] = at;
        assert_eq!(self.search.buckets[slot], at);
    }

    /// `AddOpen` 0041a2d7: into the sorted part when it holds a node costing as much or more
    /// at its tail, before the first such; else at the head of its bucket.
    fn add_open(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let total = self.node(at).total;
        let tail = self.search.sorted.1;
        let placed = tail != NIL && total <= self.node(tail).total;
        if placed {
            let before = self.first_not_below(total).expect("the tail costs as much");
            self.insert_before(at, before);
        } else {
            self.push_bucket(at);
        }
        self.node(at).state = OPEN;
        assert!(!placed || self.search.sorted.0 != NIL);
    }

    /// `InsertSorted` 0041aca8: into the sorted part before the first costing as much or more,
    /// else at its end.
    fn insert_sorted(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let total = self.node(at).total;
        if self.search.sorted.0 == NIL {
            self.search.sorted = (at, at);
            let node = self.node(at);
            (node.prev, node.next) = (NIL, NIL);
            return;
        }
        match self.first_not_below(total) {
            Some(before) => self.insert_before(at, before),
            None => {
                let tail = self.search.sorted.1;
                self.node(tail).next = at;
                let node = self.node(at);
                (node.prev, node.next) = (tail, NIL);
                self.search.sorted.1 = at;
            }
        }
        assert!(self.search.sorted.1 != NIL);
    }

    /// Unlinks `at` from its bucket.
    fn unlink_bucket(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        if prev == NIL {
            let slot = bucket(self.node(at).sector);
            assert_eq!(self.search.buckets[slot], at, "the bucket's head");
            self.search.buckets[slot] = next;
        } else {
            self.node(prev).next = next;
        }
        if next != NIL {
            self.node(next).prev = prev;
        }
        let node = self.node(at);
        (node.prev, node.next) = (NIL, NIL);
    }

    /// `RemoveBestOpen` 0041aa52: the sorted part's head; when it is empty, the fifteen
    /// cheapest of the buckets (scanned from the last, each from its head, the newest kept on a
    /// tie for the worst place, the earliest worst replaced) are moved into it first, the last
    /// gathered first.
    fn remove_best(&mut self) -> Option<u16> {
        assert!(
            (self.search.sorted.0 == NIL) == (self.search.sorted.1 == NIL),
            "both ends or none"
        );
        if self.search.sorted.0 == NIL {
            self.refill();
        }
        let at = self.search.sorted.0;
        if at == NIL {
            return None;
        }
        let next = self.node(at).next;
        self.search.sorted.0 = next;
        if next == NIL {
            self.search.sorted.1 = NIL;
        } else {
            self.node(next).prev = NIL;
        }
        assert!(self.search.sorted.0 != at, "taken off the sorted part");
        let node = self.node(at);
        (node.prev, node.next, node.state) = (NIL, NIL, 0);
        Some(at)
    }

    fn refill(&mut self) {
        let mut picked = [NIL; REFILL];
        let (mut count, mut worst) = (0usize, 0usize);
        for slot in (0..BUCKETS).rev() {
            let mut at = self.search.buckets[slot];
            for _ in 0..NODES_MAX {
                if at == NIL {
                    break;
                }
                let total = self.node(at).total;
                if count < REFILL {
                    if count > 0 && self.node(picked[worst]).total <= total {
                        worst = count;
                    }
                    picked[count] = at;
                    count += 1;
                } else if total < self.node(picked[worst]).total {
                    picked[worst] = at;
                    worst = 0;
                    for i in 1..REFILL {
                        if self.node(picked[worst]).total < self.node(picked[i]).total {
                            worst = i;
                        }
                    }
                }
                at = self.node(at).next;
            }
        }
        for at in picked[..count].iter().rev().copied() {
            self.unlink_bucket(at);
            self.insert_sorted(at);
        }
        assert!(count <= REFILL);
    }

    /// `UpdateOpen` 0041a6ba: an open node whose cost fell moves into the sorted part before the
    /// first costing as much or more when the tail costs that much, else to its bucket's head.
    fn update_open(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        let slot = bucket(self.node(at).sector);
        if prev == NIL {
            if self.search.buckets[slot] == at {
                self.search.buckets[slot] = next;
            } else if self.search.sorted.0 == at {
                self.search.sorted.0 = next;
            }
            if next != NIL {
                self.node(next).prev = NIL;
            }
        } else {
            self.node(prev).next = next;
            if next != NIL {
                self.node(next).prev = prev;
            }
        }
        if self.search.sorted.1 == at {
            self.search.sorted.1 = prev;
        }
        let node = self.node(at);
        (node.prev, node.next) = (NIL, NIL);
        let total = node.total;
        let tail = self.search.sorted.1;
        if self.search.sorted.0 != NIL && tail != NIL && total <= self.node(tail).total {
            let before = self.first_not_below(total).expect("the tail costs as much");
            self.insert_before(at, before);
        } else {
            self.push_bucket(at);
        }
        assert_eq!(self.node(at).state, OPEN);
    }

    fn add_closed(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let head = self.search.closed;
        assert!(head != at, "a node is closed once");
        if head != NIL {
            self.node(head).prev = at;
        }
        let node = self.node(at);
        (node.next, node.prev, node.state) = (head, NIL, CLOSED);
        self.search.closed = at;
        assert_eq!(self.node(at).state, CLOSED);
    }

    /// The search's end (`EEAIAStarPathGraphGoal::SearchDone` 0041e318, then the tail of
    /// `FUN_004a5807`): the node the goal test took, unless the search failed (the goal's
    /// `+0x30`, the machine's `+0x94`). It fails with no node (the open list empty, or the cap
    /// reached, which leaves none current), or when the node is not the target's sub-sector
    /// (a neighbour taken for a goal of a kind not allowed) and the pops have reached the cap.
    /// A failed search closes its node and ends at the stored node nearest the target
    /// (`AStarGraphTakeOrSeedStart_004a5f68`), whose parents make the route.
    fn search_done(&mut self, at: Option<u16>) -> u16 {
        let failed = match at {
            None => true,
            Some(at) => {
                let found = self.node(at).serial == self.search.target;
                !found && self.search.cap <= self.search.pops
            }
        };
        let Some(at) = at.filter(|_| !failed) else {
            if let Some(at) = at {
                self.add_closed(at);
            }
            let end = self.nearest_end();
            assert!(end == NIL || self.node(end).serial != 0, "a node of a sub-sector");
            return end;
        };
        assert!(!failed, "a found node ends the search");
        at
    }

    /// `AStarGraphTakeOrSeedStart_004a5f68` with `AStarGraphTakeCheapestNode_004a6380`: the
    /// open node nearest the target (`RemoveNearestOpen` 0041a8be: the sorted part from its
    /// head, then the second list `+0x10`, which nothing fills, then the buckets from the last,
    /// each from its head) and the closed one nearest (`RemoveNearestClosed` 0041a7ac: the
    /// closed list `+0xc` from its head, then the closed buckets `+4`, which `AddClosed`
    /// 0041a28c never fills), each by the Manhattan distance in sectors, the first strictly
    /// nearer kept. The closed one ends the route when its total (`+0x14`) is strictly lower,
    /// else the open one. With neither, a fresh node at the start (cost 0, estimate and total
    /// 1, no parent). The other node goes back to its list in the original; as the search is
    /// over, nothing reads it again.
    fn nearest_end(&mut self) -> u16 {
        let target = self.search.target_sector;
        let distance = |node: &Node| {
            u32::from(node.sector.0.abs_diff(target.0))
                + u32::from(node.sector.1.abs_diff(target.1))
        };
        let mut heads = [NIL; BUCKETS + 1];
        heads[0] = self.search.sorted.0;
        for (slot, head) in heads[1..].iter_mut().zip(self.search.buckets.iter().rev()) {
            *slot = *head;
        }
        let open = self.nearest_in(&heads, distance);
        let closed = self.nearest_in(&[self.search.closed], distance);
        let end = match (open, closed) {
            (Some(open), Some(closed)) => {
                if self.node(open).total > self.node(closed).total {
                    closed
                } else {
                    open
                }
            }
            (Some(at), None) | (None, Some(at)) => at,
            (None, None) => self.fresh_start(),
        };
        assert!(end == NIL || end < self.search.nodes, "a node of the search");
        assert!(open.is_some() || closed.is_some() || end == NIL || self.node(end).total == 1);
        end
    }

    /// The node nearest by `distance` over the lists starting at `heads`, in order, each
    /// walked from its head; the first strictly nearer replaces.
    fn nearest_in(&mut self, heads: &[u16], distance: impl Fn(&Node) -> u32) -> Option<u16> {
        let mut best: Option<(u16, u32)> = None;
        for head in heads {
            let mut at = *head;
            for _ in 0..NODES_MAX {
                if at == NIL {
                    break;
                }
                let node = *self.node(at);
                let d = distance(&node);
                if best.is_none_or(|(_, nearest)| d < nearest) {
                    best = Some((at, d));
                }
                at = node.next;
            }
            assert!(at == NIL, "a list of the search's nodes");
        }
        assert!(best.is_none_or(|(at, _)| at < self.search.nodes));
        best.map(|(at, _)| at)
    }

    /// A failed search's fresh start node (`FUN_0041a3fd` at the machine's start, `+0x68`,
    /// `+0x6c`, `+0xb4`): the seed's sub-sector, the search's first node; `NIL` when the
    /// nodes are full, which no map reaches ([`NODES_MAX`]).
    fn fresh_start(&mut self) -> u16 {
        assert!(self.search.nodes > 0, "the seed was made");
        let seed = *self.node(0);
        let at = self.alloc(seed.serial, seed.sector);
        let node = self.node(at);
        (node.cost, node.estimate, node.total) = (0, 1, 1);
        assert_eq!(self.node(at).parent, NIL, "no parent");
        at
    }

    fn remove_closed(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        assert_eq!(self.node(at).state, CLOSED, "a closed node");
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        if prev == NIL {
            self.search.closed = next;
        } else {
            self.node(prev).next = next;
        }
        if next != NIL {
            self.node(next).prev = prev;
        }
        assert!(self.search.closed != at, "off the closed list");
        let node = self.node(at);
        (node.prev, node.next, node.state) = (NIL, NIL, 0);
    }
}

impl World<'_> {
    /// The graph queue.
    pub fn routes(&self) -> &Queue {
        self.routes
    }

    /// Whether unit `id` has a graph search waiting (`HasAutoPath` 004a14ce).
    pub fn route_queued(&self, id: u32) -> bool {
        let queued = self.routes.find(id).is_some();
        assert!(crate::map::index(self.routes.length) <= ROUTES_MAX);
        queued
    }

    /// Drops unit `id`'s waiting graph search (`CancelAutoPaths` 004a3492).
    pub(crate) fn cancel_routes(&mut self, id: u32) {
        if let Some(at) = self.routes.find(id) {
            let taken = self.routes.take(at);
            assert_eq!(taken.unit, id);
        }
        assert!(!self.route_queued(id));
    }

    /// Finishes unit `id`'s waiting graph search now (`EEPathManager::CancelAutoPath` 004a0f1b,
    /// as `CompletePath` 004a1015 calls it first): with no slice limit, delivered as the queue
    /// delivers it (`ReissueTilePathToAutoWaypoint_004a2a4c`), then dropped.
    pub(crate) fn complete_route(&mut self, id: u32) {
        let Some(at) = self.routes.find(id) else { return };
        let search = self.routes.take(at);
        self.lend_nodes(&search);
        let (waits, _) = self.route_slice(Search { slice_cap: u32::MAX, ..search }, false);
        assert!(!waits, "an unlimited slice finishes");
        assert!(!self.route_queued(id), "dropped");
    }

    /// Whether a unit of `player` may pass `sub`, a gate's sub-sector (`FUN_0042e9de`). Its
    /// tiles are walked by their index in its point list (`U2DSparseArrayPointContainer::
    /// operator[]`, lle 10060443: the columns rising, each column's runs rising), from the
    /// last index down: the columns falling, each column's rows falling. Each tile's part is
    /// the first gate part (unit class 0x19) on its list, newest first, or the tile before's
    /// when it has none, an empty list included. No part yet, or a part at no hit points, lets
    /// the unit through; a post (`EEUCGate::IsSidePart` 00414bea) refuses and the
    /// walk goes on; any other part refuses when it is Closed (0x3a99) and either locked
    /// (`+0x33c`) or another player's whose stance toward `player` is hostile (`+0x9e4`), and
    /// passes otherwise. With every tile refused, the gate refuses.
    pub(crate) fn gate_passes(&self, sub: &SubSector, player: u8) -> bool {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        // Not always a gate's: the graph is cut again up to 100 ms and more after a gate rises on a
        // wall, and `TileHasTargetBuilding` 00448564 asks of any sub-sector whose tile holds one.
        assert!(usize::from(sub.kind) < KINDS, "a kind of sub-sector");
        let centre = (u32::from(sub.center.0), u32::from(sub.center.1));
        let serial = self.map().sub_sector(centre.0, centre.1);
        let (x0, y0, x1, y1) = self.graph.bounds(sub.sector, self.map().side());
        let mut listed = crate::lookup::tile_units();
        let mut part: Option<u32> = None;
        for x in (x0..=x1).rev() {
            for y in (y0..=y1).rev() {
                if self.map().sub_sector(x, y) != serial {
                    continue;
                }
                let count = self.listed_on((x, y), &mut listed);
                let first = listed[..count].iter().copied().find(|at| {
                    let unit = self.units()[crate::map::index(*at)];
                    self.class_of(&unit).unit_class == crate::behavior::gates::GATE_CLASS
                });
                part = first.or(part);
                let Some(at) = part else { return true };
                let gate = self.units()[crate::map::index(at)];
                if gate.hit_points < 1 {
                    return true;
                }
                if self.gate_post(at) {
                    continue;
                }
                let closed = gate.action == crate::behavior::gates::gate::CLOSED;
                let hostile = gate.owner != player && self.at_war(gate.owner, player);
                if !(closed && (hostile || gate.locked)) {
                    return true;
                }
            }
        }
        assert!(serial != 0, "the centre is one of its tiles");
        false
    }

    /// Whether a search may step from `from` into `into` (`AcceptNeighbor` 0041e5b6).
    fn enters(&self, search: &Search, into: &SubSector, from: u16) -> bool {
        if let Some(planner) = &search.land {
            return self.planner_enters(planner, &search.kinds, into, from);
        }
        let gate = |sub: &SubSector| {
            if search.planner {
                self.planner_gate_passes(sub, search.player)
            } else {
                self.gate_passes(sub, search.player)
            }
        };
        let allowed =
            search.kinds[usize::from(into.kind)] || (into.kind == kind::GATE && gate(into));
        if !allowed {
            return false;
        }
        let mut corners = into.corners().iter().filter(|c| c.neighbour == from).peekable();
        if corners.peek().is_none() {
            return true;
        }
        let passes =
            |serial: u16| self.graph.get(serial).is_some_and(|s| search.kinds[usize::from(s.kind)]);
        let open = corners.any(|c| passes(c.sides.0) || passes(c.sides.1));
        assert!(allowed);
        open
    }

    /// Whether node `at` ends the search (`IsGoalNode` 0041e3c0).
    fn is_goal(&self, lists: &mut Lists<'_>, at: Option<u16>) -> bool {
        let Some(at) = at else { return true };
        let node = *lists.node(at);
        let search = lists.search;
        if node.serial == search.target {
            return true;
        }
        let near = node.sector.0.abs_diff(search.target_sector.0) < 2
            && node.sector.1.abs_diff(search.target_sector.1) < 2;
        let goal = self.graph.get(search.target);
        let touches = goal.is_some()
            && self.graph.get(node.serial).is_some_and(|s| s.neighbours().contains(&search.target));
        let ends = near && touches && goal.is_some_and(|g| !search.kinds[usize::from(g.kind)]);
        assert!(node.serial != 0);
        ends
    }

    /// Relaxes the step from node `from` to sub-sector `into` (`FUN_004a5fd0`).
    fn relax(&self, lists: &mut Lists<'_>, from: u16, into: u16) {
        let Some(sub) = self.graph.get(into) else { return };
        let sector = sub.sector;
        let from_node = *lists.node(from);
        let step = match &lists.search.land {
            Some(planner) => self.planner_edge_cost(planner, from_node.serial, sub),
            None if lists.search.avoid => self.avoiding_step_cost(
                lists.search.player,
                edge_cost(from_node.sector, sector),
                sub,
            ),
            None => edge_cost(from_node.sector, sector),
        };
        let cost = from_node.cost + step;
        let open = lists.find(into, OPEN);
        if open.is_some_and(|o| cost >= lists.node(o).cost) {
            return;
        }
        let closed = lists.find(into, CLOSED);
        if let Some(closed) = closed {
            if lists.node(closed).cost <= cost {
                return;
            }
            lists.remove_closed(closed);
        }
        assert!(open.is_none() || closed.is_none(), "one node a sub-sector");
        match open {
            None => {
                let at = match closed {
                    Some(closed) => lists.renew(closed),
                    None => lists.alloc(into, sector),
                };
                let guess = estimate(sector, lists.search.target_sector);
                let node = lists.node(at);
                (node.parent, node.cost, node.estimate, node.total) =
                    (from, cost, guess, guess + cost);
                lists.add_open(at);
            }
            Some(at) => {
                let node = lists.node(at);
                node.parent = from;
                node.cost = cost;
                if node.total != node.estimate + cost {
                    node.total = node.estimate + cost;
                    lists.update_open(at);
                }
            }
        }
        assert!(cost > from_node.cost, "a step costs");
    }

    /// One slice of a search (`FUN_004a5807`): pops and expands until the goal, the slice cap
    /// (`+0x84`, past which it suspends) or the cap (`+0x88`, past which it fails).
    fn slice(&self, lists: &mut Lists<'_>) -> Slice {
        lists.search.pops += 1;
        let mut at = lists.remove_best();
        // A pop takes a node the search was given, but a closed node is taken again when a cheaper
        // way reaches it (`renew`, as the planner's influence costs allow), so the pops are
        // bounded by the search's cap, which ends it (`+0x88`), not by its nodes.
        let left = lists.search.cap.saturating_sub(lists.search.pops);
        let bound = left.max(u32::try_from(NODES_MAX).expect("small")).saturating_add(1);
        for slice_pops in 0..bound {
            if self.is_goal(lists, at) {
                return Slice::Done(lists.search_done(at), slice_pops);
            }
            let current = at.expect("not the goal, so a node");
            assert_eq!(lists.node(current).state, 0, "a popped node is neither open nor closed");
            let serial = lists.node(current).serial;
            let sub = *self.graph.get(serial).expect("a live sub-sector");
            for neighbour in sub.neighbours().iter().rev() {
                if let Some(into) = self.graph.get(*neighbour) {
                    if self.enters(&lists.search, into, serial) {
                        self.relax(lists, current, *neighbour);
                    }
                }
            }
            lists.add_closed(current);
            if lists.search.slice_cap <= slice_pops {
                return Slice::Suspended(slice_pops);
            }
            if lists.search.cap <= lists.search.pops {
                return Slice::Done(lists.search_done(None), slice_pops);
            }
            lists.search.pops += 1;
            at = lists.remove_best();
        }
        unreachable!("the pops are bounded by the search's cap")
    }

    /// The route of a finished search, goal end first (`GetFirstPathNode`, `GetNextPathNode`).
    fn route_of(lists: &mut Lists<'_>, end: u16, out: &mut [u16; NODES_MAX]) -> usize {
        let mut count = 0usize;
        let mut at = end;
        while at != NIL {
            crate::room::push("steps of a route", out, &mut count, lists.node(at).serial);
            at = lists.node(at).parent;
        }
        assert!(count <= NODES_MAX);
        count
    }

    /// Unit `index`'s goal queue 0 is emptied (`ClearGoalQueue_005e9664`): its auto waypoints are
    /// goals of that queue and go with the rest. Left behind, they made a later order to the last
    /// one's own tile look like a waypoint, which asks for no route of its own (`Chain::head`).
    pub(crate) fn waypoints_emptied(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let chain = &mut self.units[crate::map::index(index)].chain;
        if chain.count > 0 {
            chain.clear_waypoints();
        }
        assert!(chain.count == 0 && !chain.order.is_some(), "none left");
    }

    /// The graph query of a path request (`SubsectorGraphRouteQuery_004a1681`): the unit's
    /// waiting query is dropped, a new one seeded and given its first slice. Finished, it makes
    /// the unit's auto-path; otherwise it waits. Returns whether it waits.
    pub(crate) fn route_query(&mut self, index: u32, goal: (u32, u32)) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.ensure_sub_sectors();
        assert!(goal.0 < self.map.side() && goal.1 < self.map.side(), "a goal on the map");
        let unit = self.units[crate::map::index(index)];
        self.cancel_routes(unit.id);
        let start_tile = unit.tile();
        let (start, target) = (self.sub_sector_at(start_tile), self.sub_sector_at(goal));
        if start == 0 || target == 0 {
            return false;
        }
        let gate_family = self.rules.catalog.in_set(GATE_SET, unit.class);
        let kinds = allowance(self.kind(unit.owner, unit.class), gate_family);
        let start_sub = *self.graph.get(start).expect("live");
        let target_sub = *self.graph.get(target).expect("live");
        let now = self.now_milliseconds();
        let goal16 = (to16(goal.0), to16(goal.1));
        let entry = crate::paths::Entry { unit: unit.id, goal: goal16, milliseconds: now };
        assert!(start_sub.live() && target_sub.live(), "both ends live");
        let distance = tile_distance(start_tile, goal);
        // The cap asks the machine's allowance table of the goal's sub-sector (`FUN_004a0ce8`),
        // but a unit's query has just had that table cleared (`FUN_0041e6b0`, called at
        // 004a16e7) and fills it only as the search begins, after the cap: only a group's
        // request copies its own before (`FUN_004a6426`). So every unit's search is limited,
        // whatever the goal stands on.
        let limited = true;
        // A computer player's worker (`player+0x9b4`, `u+0x347`) asking again for its last goal
        // gets the short cap.
        let worker = crate::pair_rules::WORKERS.contains(&self.class_of(&unit).unit_class);
        let watched = worker && self.is_computer(unit.owner);
        let cap = self.paths.graph_search_cap(now, entry, distance, (limited, watched));
        let search = Search {
            unit: unit.id,
            goal: goal16,
            target,
            target_sector: target_sub.sector,
            kinds,
            player: unit.owner,
            // Only PrepareToMove asks for a unit's graph query, and it gives the modifier
            // whenever the player asks for it (006222a8).
            avoid: self.avoids_enemies(&unit),
            cap,
            ..Search::EMPTY
        };
        self.seed_route(search, start, &start_sub, &target_sub)
    }

    /// A group's route query (`QueueRouteQuery_004a15e7`: `SubsectorGraphRouteQuery_004a1681`
    /// with no unit, the request `request`, the owner's gates, and the cluster's allowance
    /// `kinds`, from the requirement the request copied, `FUN_004a6426`): seeded and given its
    /// first slice as a unit's is, its cap from the same distances (`FUN_004a0ce8`, the unit's
    /// history never matching). Each end off the map comes to the nearest tile of it first
    /// (`FUN_004a668a`). None when either tile has no sub-sector **[port: the original reads the
    /// null record]**; else whether it waits.
    pub(crate) fn group_route_query(
        &mut self,
        (owner, request): (u8, u32),
        (start_tile, goal): ((u32, u32), (u32, u32)),
        kinds: [bool; KINDS],
    ) -> Option<bool> {
        let wide = |(x, y): (u32, u32)| (i64::from(x), i64::from(y));
        self.group_query((owner, request), (wide(start_tile), wide(goal)), kinds, None)
    }

    /// A land attack sub-group's route query (slot 94 0044bc57's `QueueRouteQuery_004a15e7`):
    /// a group's query run by the land route `planner`, its route delivered to the sub-group
    /// holding `request` (`crate::computer::land_route`). An end off the map is the original's
    /// tile, (-10000, -10000), which says on which side of the map its nearest tile lies.
    pub(crate) fn land_route_query(
        &mut self,
        (owner, request): (u8, u32),
        tiles: ((i64, i64), (i64, i64)),
        kinds: [bool; KINDS],
        planner: crate::computer::land_route::Planner,
    ) -> Option<bool> {
        let waits = self.group_query((owner, request), tiles, kinds, Some(planner));
        assert!(request != 0, "a request's id");
        waits
    }

    /// Whether the group request `request` has a search waiting.
    pub(crate) fn group_route_queued(&self, request: u32) -> bool {
        let queued = request != 0 && self.routes.find_key(NO_UNIT, request).is_some();
        assert!(crate::map::index(self.routes.length) <= ROUTES_MAX);
        queued
    }

    /// Drops the group request `request`'s waiting search
    /// (`EEPathManager::CancelAutoPathRequest`).
    pub(crate) fn cancel_group_route(&mut self, request: u32) {
        assert!(request != 0, "a request's id");
        if let Some(at) = self.routes.find_key(NO_UNIT, request) {
            let taken = self.routes.take(at);
            assert_eq!(taken.request, request);
        }
        assert!(!self.group_route_queued(request), "dropped");
    }

    /// Finishes the group request `request`'s waiting search now
    /// (`EEPathManager::CompleteAutoPath` 004a0f98, as `FinishPendingPathRequest` 005eb119 asks
    /// it for a unit's group): with no slice limit, delivered to the request as the queue
    /// delivers it (`ReissueTilePathToAutoWaypoint_004a2a4c` with no unit), then dropped
    /// (`CancelAutoPathRequest` 004a351e). Nothing when no search waits under that number.
    pub(crate) fn complete_group_route(&mut self, request: u32) {
        assert!(request != 0, "a request's id");
        let Some(at) = self.routes.find_key(NO_UNIT, request) else { return };
        let search = self.routes.take(at);
        self.lend_nodes(&search);
        assert_eq!(search.request, request, "the search found by its number");
        let (waits, _) = self.route_slice(Search { slice_cap: u32::MAX, ..search }, false);
        assert!(!waits, "an unlimited slice finishes");
        assert!(!self.group_route_queued(request), "dropped");
    }

    /// A group's query, with the land route planner when `land` is given.
    fn group_query(
        &mut self,
        (owner, request): (u8, u32),
        (from, to): ((i64, i64), (i64, i64)),
        kinds: [bool; KINDS],
        land: Option<crate::computer::land_route::Planner>,
    ) -> Option<bool> {
        assert!(request != 0, "a request's id");
        self.ensure_sub_sectors();
        let start_tile = crate::closest_tile::snapped(self.map(), from)?;
        let goal = crate::closest_tile::snapped(self.map(), to)?;
        let (start, target) = (self.sub_sector_at(start_tile), self.sub_sector_at(goal));
        if start == 0 || target == 0 {
            return None;
        }
        let start_sub = *self.graph.get(start).expect("live");
        let target_sub = *self.graph.get(target).expect("live");
        let now = self.now_milliseconds();
        let goal16 = (to16(goal.0), to16(goal.1));
        let entry = crate::paths::Entry { unit: NO_UNIT, goal: goal16, milliseconds: now };
        let distance = tile_distance(start_tile, goal);
        // The cap reads the goal's sub-sector (`FUN_004a0ce8` looks up its last argument, the
        // goal, which its history test also compares), not the start's.
        let limited = !kinds[usize::from(target_sub.kind)];
        let cap = self.paths.graph_search_cap(now, entry, distance, (limited, false));
        let search = Search {
            unit: NO_UNIT,
            request,
            land: land.map(|planner| planner.starting_at(start)),
            goal: goal16,
            target,
            target_sector: target_sub.sector,
            kinds,
            player: owner,
            cap,
            ..Search::EMPTY
        };
        Some(self.seed_route(search, start, &start_sub, &target_sub))
    }

    /// The wall planner's gate test (`IsSegmentPassable` 00414780) for `player`: on the gate
    /// sub-sector's tile, the first gate part listed (unit class 0x19); none, or one at no hit
    /// points, passes; else it passes when it is ours or its owner is not at war with us, it is
    /// no post (`EEUCGate::IsSidePart` 00414bea) and it is not locked (`+0x33c`). Whether it is
    /// open does not matter.
    fn planner_gate_passes(&self, sub: &SubSector, player: u8) -> bool {
        let Some(gate) = self.units().get(crate::map::index(u32::from(sub.key))) else {
            return true;
        };
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(gate.tile(), &mut listed);
        let part = listed[..on].iter().copied().find(|at| {
            let unit = self.units()[crate::map::index(*at)];
            self.class_of(&unit).unit_class == crate::behavior::gates::GATE_CLASS
        });
        let Some(at) = part else { return true };
        let part = self.units()[crate::map::index(at)];
        if part.hit_points < 1 {
            return true;
        }
        let friendly = part.owner == player || !self.at_war(part.owner, player);
        assert!(sub.kind == kind::GATE, "a gate's sub-sector");
        assert!(part.hit_points >= 1, "a standing part");
        friendly && !self.gate_post(at) && !part.locked
    }

    /// The wall planner's route query (`Replan` 004982ac → `QueueRouteQuery_004a15e7` →
    /// `SubsectorGraphRouteQuery_004a1681`, `crate::computer::wall_route`): no unit, `player`'s,
    /// from `start` (the hostile unit's tile, brought onto the map as every query's ends are,
    /// `SnapPointToMapTile_004a668a`) to `goal` (our building's), with the Citizen
    /// class's allowance (`DAT_009418a0[32]`, slot 0x28) and the planner's gate test, the cap
    /// from the distances (`FUN_004a0ce8`: limited when the goal's sub-sector is of a kind not
    /// allowed, as its disassembly reads the third argument), and no slice cap (the last
    /// argument set keeps the reset `0xffffffff`), so it runs to its end now. Writes the route's
    /// sub-sector centres into `out`, the start's first (`CreateAutoWaypointGoals_004a26e3` with
    /// no unit), and returns how many: a failed search's route ends at the node nearest the goal
    /// (`Lists::search_done`); none when a tile has no sub-sector **[port: the original reads the
    /// null record]**.
    pub(crate) fn planner_route(
        &mut self,
        player: u8,
        (start_tile, goal): ((i32, i32), (u32, u32)),
        out: &mut [(u16, u16)],
    ) -> usize {
        self.ensure_sub_sectors();
        let start_tile = (i64::from(start_tile.0), i64::from(start_tile.1));
        let Some(start_tile) = crate::closest_tile::snapped(self.map(), start_tile) else {
            return 0;
        };
        let (start, target) = (self.sub_sector_at(start_tile), self.sub_sector_at(goal));
        let citizen = self.rules.classes.get(usize::from(crate::units::CITIZEN));
        let (Some(citizen), true, true) = (citizen, start != 0, target != 0) else { return 0 };
        let gate_family = self.rules.catalog.in_set(GATE_SET, crate::units::CITIZEN);
        let kinds = allowance(citizen, gate_family);
        let start_sub = *self.graph.get(start).expect("live");
        let target_sub = *self.graph.get(target).expect("live");
        let now = self.now_milliseconds();
        let goal16 = (to16(goal.0), to16(goal.1));
        let entry = crate::paths::Entry { unit: NO_UNIT, goal: goal16, milliseconds: now };
        let distance = tile_distance(start_tile, goal);
        let limited = !kinds[usize::from(target_sub.kind)];
        let cap = self.paths.graph_search_cap(now, entry, distance, (limited, false));
        let search = Search {
            unit: NO_UNIT,
            planner: true,
            goal: goal16,
            target,
            target_sector: target_sub.sector,
            kinds,
            player,
            cap,
            slice_cap: u32::MAX,
            ..Search::EMPTY
        };
        let pool = core::mem::take(&mut self.route_nodes);
        #[allow(clippy::large_stack_arrays, reason = "32 KB, one search at a time")]
        let mut route = [0u16; NODES_MAX];
        let length = {
            let mut lists = Lists { nodes: &mut pool[..NODES_MAX], search };
            let seed = lists.alloc(start, start_sub.sector);
            let guess = estimate(start_sub.sector, target_sub.sector);
            let node = lists.node(seed);
            (node.cost, node.estimate, node.total) = (0, guess, guess);
            lists.add_open(seed);
            assert_eq!(lists.node(seed).state, OPEN, "the seed is open");
            match self.slice(&mut lists) {
                Slice::Done(end, _) if end != NIL => Self::route_of(&mut lists, end, &mut route),
                Slice::Done(..) => 0,
                Slice::Suspended(_) => unreachable!("an unlimited slice finishes"),
            }
        };
        self.route_nodes = pool;
        // The route is goal end first; the request lists it from the start.
        assert!(length <= out.len(), "a route for walls is full: {length}, {} fit", out.len());
        for (slot, serial) in out.iter_mut().zip(route[..length].iter().rev()) {
            *slot = self.graph.get(*serial).expect("a route's sub-sector").center;
        }
        assert!(length <= NODES_MAX, "a bounded route");
        length
    }

    /// Numbers a route query's request (the path manager's `+0xd0`, `QueueRouteQuery_004a15e7`),
    /// and returns the number, never the one a loaded land route keeps.
    pub(crate) fn number_route_query(&mut self) -> u32 {
        let mut id = self.moves.requests.next_id;
        if id == crate::computer::land_route::LOADED {
            id = 1;
        }
        self.moves.requests.next_id = id.wrapping_add(1).max(1);
        assert!(id != 0, "a request's number");
        assert!(self.moves.requests.next_id != 0, "numbers from 1");
        id
    }

    /// A breach search (`QueueRouteQuery_004a15e7` through a land sub-group's slot 33,
    /// 0045bc05, from `PlanRouteAcrossSubsectors` 00449c96 and `PlanSubsectorRoute` 0044a450;
    /// `crate::computer::breach`): no unit, `player`'s, from `start` to `goal` with the members'
    /// allowance `kinds` and the breach `planner`, or an explorer's (`crate::behavior::explore`),
    /// which has none; the cap given (10 or 12 pops, so the distance
    /// cap `FUN_004a0ce8` is not asked) and no slice cap (the last argument 1 keeps the reset
    /// `0xffffffff`), so it runs to its end now and is never queued. Writes the route's
    /// sub-sector centres into `out`, the start's first, and returns how many (a failed search's
    /// route ends at the node nearest the goal, `Lists::search_done`, as the original's does, so
    /// the walk reads it too); `None` when either tile has no sub-sector **[port: the original reads the null
    /// record]**. The search's machine is the path manager's type 1 (every other query asks for
    /// type 2), which nothing in the search reads **[likely]**.
    pub(crate) fn bounded_route(
        &mut self,
        (player, cap): (u8, u32),
        (start_tile, goal): ((u32, u32), (u32, u32)),
        (kinds, planner): ([bool; KINDS], Option<crate::computer::land_route::Planner>),
        out: &mut [(u16, u16)],
    ) -> Option<usize> {
        assert!(cap > 0, "a cap of pops");
        self.ensure_sub_sectors();
        let (start, target) = (self.sub_sector_at(start_tile), self.sub_sector_at(goal));
        if start == 0 || target == 0 {
            return None;
        }
        let start_sub = *self.graph.get(start).expect("live");
        let target_sub = *self.graph.get(target).expect("live");
        let search = Search {
            unit: NO_UNIT,
            land: planner.map(|planner| planner.starting_at(start)),
            goal: (to16(goal.0), to16(goal.1)),
            target,
            target_sector: target_sub.sector,
            kinds,
            player,
            cap,
            slice_cap: u32::MAX,
            ..Search::EMPTY
        };
        let pool = core::mem::take(&mut self.route_nodes);
        #[allow(clippy::large_stack_arrays, reason = "32 KB, one search at a time")]
        let mut route = [0u16; NODES_MAX];
        let length = {
            let mut lists = Lists { nodes: &mut pool[..NODES_MAX], search };
            let seed = lists.alloc(start, start_sub.sector);
            let guess = estimate(start_sub.sector, target_sub.sector);
            let node = lists.node(seed);
            (node.cost, node.estimate, node.total) = (0, guess, guess);
            lists.add_open(seed);
            match self.slice(&mut lists) {
                Slice::Done(end, _) if end != NIL => Self::route_of(&mut lists, end, &mut route),
                Slice::Done(..) => 0,
                Slice::Suspended(_) => unreachable!("an unlimited slice finishes"),
            }
        };
        self.route_nodes = pool;
        // The route is goal end first; the request lists it from the start.
        assert!(length <= out.len(), "a land route is full: {length}, {} fit", out.len());
        for (slot, serial) in out.iter_mut().zip(route[..length].iter().rev()) {
            *slot = self.graph.get(*serial).expect("a route's sub-sector").center;
        }
        assert!(length <= NODES_MAX, "a bounded route");
        Some(length)
    }

    /// Seeds `search` at sub-sector `start` and runs its first slice; true when it waits.
    fn seed_route(
        &mut self,
        search: Search,
        start: u16,
        start_sub: &SubSector,
        target_sub: &SubSector,
    ) -> bool {
        assert!(start != 0, "a start sub-sector");
        assert!(start_sub.live() && target_sub.live(), "live ends");
        let seeded = {
            let nodes = &mut self.route_nodes[..NODES_MAX];
            let mut lists = Lists { nodes, search };
            let seed = lists.alloc(start, start_sub.sector);
            let guess = estimate(start_sub.sector, target_sub.sector);
            let node = lists.node(seed);
            (node.cost, node.estimate, node.total) = (0, guess, guess);
            lists.add_open(seed);
            lists.search
        };
        self.run_route(seeded, true)
    }

    /// Runs a slice of `search` and delivers or queues it; true when it waits. `fresh` is the
    /// request's own query, whose auto-path is made inside the request.
    fn run_route(&mut self, search: Search, fresh: bool) -> bool {
        let (waits, spent) = self.route_slice(search, fresh);
        assert!(spent <= search.slice_cap.saturating_add(1), "a slice's pops");
        waits
    }

    /// Runs one slice of `search`; returns whether it waits now, and its pops. A finished
    /// search makes its auto-path (`ReissueTilePathToAutoWaypoint_004a2a4c` for a queued one);
    /// an unfinished one goes to the back of the queue.
    fn route_slice(&mut self, search: Search, fresh: bool) -> (bool, u32) {
        // The pool is lent apart from the world the slice reads, and given back after.
        let pool = core::mem::take(&mut self.route_nodes);
        let mut lists = Lists { nodes: &mut pool[..NODES_MAX], search };
        let outcome = self.slice(&mut lists);
        #[allow(clippy::large_stack_arrays, reason = "32 KB, one search at a time")]
        let mut route = [0u16; NODES_MAX];
        let (length, spent, waits) = match outcome {
            Slice::Suspended(spent) => (0, spent, true),
            Slice::Done(end, spent) if end != NIL => {
                (Self::route_of(&mut lists, end, &mut route), spent, false)
            }
            Slice::Done(_, spent) => (0, spent, false),
        };
        let search = lists.search;
        self.route_nodes = pool;
        if search.request != 0 {
            // A group's search waits as a unit's does; done, its route goes to the request.
            if waits {
                self.queue_waiting(search);
            } else if search.land.is_some() {
                self.deliver_land_route(search.request, &route[..length], fresh);
            } else {
                self.deliver_cluster_route(search.request, &route[..length]);
            }
            return (waits, spent);
        }
        let Some(index) = self.index_of(search.unit) else { return (false, spent) };
        if waits {
            self.queue_waiting(search);
            return (true, spent);
        }
        let pushed = self.make_auto_path(index, &route[..length]);
        if !fresh {
            self.reissue_to_auto_waypoint(index, pushed);
        }
        assert!(length <= NODES_MAX);
        (false, spent)
    }

    /// Puts the search that ran, unfinished, at the back of the queue, its nodes after the
    /// others waiting.
    fn queue_waiting(&mut self, search: Search) {
        let count = usize::from(search.nodes);
        if crate::map::index(self.routes.top) + count > WAITING_NODES {
            self.pack_waiting_nodes();
        }
        let first = self.routes.top;
        let to = NODES_MAX + crate::map::index(first);
        assert!(
            crate::map::index(self.routes.length) < ROUTES_MAX && to + count <= POOL_NODES,
            "the waiting searches are full: {} of {ROUTES_MAX}, {first} of {WAITING_NODES} nodes, \
             {count} more",
            self.routes.length
        );
        self.route_nodes.copy_within(..count, to);
        self.routes.top += u32::from(search.nodes);
        self.routes.push_back(Search { first, turns: search.turns + 1, ..search });
        assert_eq!(self.route_nodes[0], self.route_nodes[to], "its nodes moved");
    }

    /// Brings a search taken from the queue its nodes, to run again.
    fn lend_nodes(&mut self, search: &Search) {
        let from = NODES_MAX + crate::map::index(search.first);
        let count = usize::from(search.nodes);
        assert!(count > 0, "a waiting search's nodes");
        assert!(from + count <= POOL_NODES, "within the pool");
        self.route_nodes.copy_within(from..from + count, 0);
    }

    /// Closes the holes among the waiting searches' nodes, in the order they lie. The queue's
    /// order, which decides play, stays.
    fn pack_waiting_nodes(&mut self) {
        let length = crate::map::index(self.routes.length);
        let mut order = [0u16; ROUTES_MAX];
        for (slot, at) in order[..length].iter_mut().zip(0u16..) {
            *slot = at;
        }
        order[..length].sort_unstable_by_key(|at| self.routes.searches[usize::from(*at)].first);
        let mut top = 0u32;
        for at in &order[..length] {
            let search = &mut self.routes.searches[usize::from(*at)];
            let from = NODES_MAX + crate::map::index(search.first);
            assert!(top <= search.first, "nodes only move down");
            let to = NODES_MAX + crate::map::index(top);
            self.route_nodes.copy_within(from..from + usize::from(search.nodes), to);
            search.first = top;
            top += u32::from(search.nodes);
        }
        assert!(top <= self.routes.top, "no longer than before");
        self.routes.top = top;
    }

    /// The graph queue's turn (`ProcessGraphQueue_004a399b`): the front search runs a slice;
    /// finished, it is delivered, else its slice cap grows by one up to 32 and it goes to the
    /// back; until 32 pops are spent.
    pub(crate) fn process_route_queue(&mut self) {
        let mut spent = 0u32;
        for _ in 0..ROUTES_MAX * 64 {
            if self.routes.length == 0 || spent >= TICK_BUDGET {
                break;
            }
            let search = self.routes.take(0);
            self.lend_nodes(&search);
            let slice_cap = search.slice_cap;
            let (waits, pops) = self.route_slice(search, false);
            spent += pops;
            if waits {
                let at = self.routes.find_key(search.unit, search.request).expect("queued again");
                let grown = if slice_cap < SLICE_MAX { slice_cap + 1 } else { slice_cap };
                self.routes.searches[at].slice_cap = grown;
            }
        }
        assert!(crate::map::index(self.routes.length) <= ROUTES_MAX);
    }

    /// A route's auto-path (`CreateAutoWaypointGoals_004a26e3`): the head goal is marked routed;
    /// the centres of the route's sub-sectors but its last two (the start and the next) become
    /// auto waypoints, the start side first to walk. An attack goal the player did not order
    /// (`EEUGAttackUnit` with `+0x1c` clear) takes them behind it, and only with a goal kept
    /// behind it (the queue holds two); any other goal takes them in front, unless the queue's
    /// last goal is an auto waypoint (`FUN_0055f56e` at 004a27be, the deque's back): not the
    /// waypoints of a walk, which its order is behind. So a route that waited in the queue while
    /// its unit set off along other waypoints goes in front of those. Returns whether waypoints
    /// were put in front.
    fn make_auto_path(&mut self, index: u32, route: &[u16]) -> bool {
        let unit = self.units[crate::map::index(index)];
        let goal = unit.goal;
        if !goal.is_some() {
            return false;
        }
        let behind = matches!(goal.target, crate::behavior::Target::Unit { .. }) && !goal.player;
        let walking = unit.chain.head(&goal).is_some();
        let queue = self.goals_queued(&unit);
        let room = if behind {
            !queue.is_empty()
        } else {
            !queue.last().is_some_and(crate::behavior::Goal::auto)
        };
        let made = room && route.len() > 2;
        // The head is routed whatever it gets (`+0x1d`, the head's own).
        self.units[crate::map::index(index)].goal.mark_routed();
        let goal = self.units[crate::map::index(index)].goal;
        let joins = made && behind && self.interrupted_waits_behind(index);
        if made && !walking && !joins {
            // An older walk's waypoints that still wait make room for these.
            self.lay_waypoints_down(index);
        }
        let mut chain = self.units[crate::map::index(index)].chain;
        // Waypoints waiting behind this very attack stay when the route adds none: a remade unit's
        // clone of the attack is not routed yet, and asks again (005e979b, 006283ab).
        // Asked only when it adds none: laying the older ones down moves the unit's queue, and
        // `unit` still says where it was.
        let waits =
            || self.chain_waits(&unit) || chain.waits_behind(&goal, &self.goal_front(&unit));
        if !walking && !joins && (made || !waits()) {
            // A fresh route replaces waypoints that lead to nothing any more.
            (chain.routed, chain.behind) = (Some(route_key(&goal.target)), false);
            chain.clear_waypoints();
        }
        if made {
            let ahead = &route[..route.len() - 2];
            // Each takes the head's no-engage byte, set for a head that is no location goal
            // (004a276b).
            let engages = waypoints_engage(&goal.target);
            for serial in ahead {
                let center = self.graph.get(*serial).expect("a route's sub-sector").center;
                self.waypoint_push(&mut chain, (center, Point::Centre, engages));
            }
            chain.behind = behind;
            // Put back behind waypoints, the order starts its tries over (the goal's slot 23).
            // A walk's order stays as it is, tries and all, behind the waypoints it had.
            let mut order = goal;
            order.start_over();
            if !walking {
                if let (false, crate::behavior::Target::Unit { id, .. }) = (behind, order.target) {
                    self.sidesteps_dropped(index, id);
                }
                chain.order = if behind { crate::behavior::Goal::default() } else { order };
            }
        }
        if made && !behind {
            let target = chain.target(usize::from(chain.count) - 1);
            let unit = &mut self.units[crate::map::index(index)];
            unit.goal = crate::behavior::Goal { target, player: goal.player, attempts: 0 };
            // The first goes in as any new head goal does (`PushUnitGoal_005f05bd`), which ends
            // high mode; those behind an attack are inserted (`InsertGoal_005f5b65`) and do not.
            unit.high = false;
        }
        self.units[crate::map::index(index)].chain = chain;
        let unit = self.units[crate::map::index(index)];
        assert!(!made || behind || chain.head(&unit.goal).is_some(), "an auto waypoint ahead");
        assert!(
            !made || !behind || chain.waits_behind(&unit.goal, &self.goal_front(&unit)),
            "waiting"
        );
        made && !behind
    }

    /// Whether the unit's auto waypoints still wait in its goal queue: the first of them, or the
    /// attack they wait behind, interrupted by the goal now at the head.
    pub(crate) fn chain_waits(&self, unit: &crate::units::Unit) -> bool {
        let chain = &unit.chain;
        let waits =
            chain.count > 0 && self.goals_queued(unit).iter().any(|goal| chain.leads_from(goal));
        assert!(usize::from(chain.count) <= CHAIN_MAX);
        assert!(!waits || !unit.queued.is_empty(), "in the queue");
        waits
    }

    /// Before auto waypoints go in at place 1 of unit `index`'s goal queue, behind an attack:
    /// when the goal there is the first waypoint of a walk the attack interrupted, the walk's
    /// waypoints become ones waiting behind the attack and the goal they lead to the goal kept,
    /// so the new ones go in front of them (`InsertGoal_005f5b65`). Returns whether they did.
    pub(crate) fn interrupted_waits_behind(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let front = self.goal_front(&unit);
        if front.auto() {
            return self.laid_wait_behind(index);
        }
        if !front.is_some() || unit.chain.head(&front).is_none() {
            return false;
        }
        assert!(unit.chain.order.is_some(), "a walk leads to a goal");
        self.goal_queued_set(index, 0, unit.chain.order);
        let chain = &mut self.units[crate::map::index(index)].chain;
        chain.order = crate::behavior::Goal::default();
        (chain.behind, chain.routed) = (true, Some(route_key(&unit.goal.target)));
        let unit = self.units[crate::map::index(index)];
        assert!(unit.chain.waits_behind(&unit.goal, &self.goal_front(&unit)), "waiting");
        true
    }

    /// A queued route delivered (`ReissueTilePathToAutoWaypoint_004a2a4c`): a scripted unit
    /// given an auto-path prepares to move to its first waypoint (`SetAction(8000)`), then, as
    /// its head goal is an auto waypoint, stops and asks for a path there again.
    fn reissue_to_auto_waypoint(&mut self, index: u32, pushed: bool) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        if !unit.alive || unit.action == 0 {
            return;
        }
        if pushed {
            self.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
        }
        let unit = self.units[crate::map::index(index)];
        if let Some(head) = unit.chain.head(&unit.goal) {
            if unit.alive && !unit.held {
                self.stop(index);
                self.request_path(index, (u32::from(head.0), u32::from(head.1)));
            }
        }
        assert!(self.units[crate::map::index(index)].action != 0 || !unit.alive);
    }

    /// ShouldMoveToNextAutoWaypoint (9016, `EEComplexUnit::ShouldMoveToNextAutoWaypoint`
    /// 005f0844): the unit walks to an auto waypoint, no tile or graph search of its waits, and
    /// it has at most the lookahead's waypoints left, or at most twice that (for a class on water,
    /// class `+0x5d4` bit 2, [`water_waypoint_limit`]) with its path ending within a sector of the
    /// one it stands in: the squared distance between the sectors (`+0x40`) of its last
    /// waypoint's tile and of its own tile (`FUN_004612ce` on `+0x1c`, `+0x20`, read in the
    /// disassembly at 005f08d7 and 005f09a2) under 2.
    pub(crate) fn should_move_to_next_auto_waypoint(&self, index: u32) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        if unit.chain.head(&unit.goal).is_none() {
            return false;
        }
        if self.path_queued(unit.id) || self.route_queued(unit.id) || !self.graph.built {
            return false;
        }
        let left = unit.waypoints_left();
        let lookahead = self.graph.lookahead;
        if left <= lookahead {
            return true;
        }
        let water =
            crate::behavior::approach::BIT_TWO_CLASSES.contains(&self.class_of(&unit).unit_class);
        let limit = if water { water_waypoint_limit(unit.lane, lookahead) } else { 2 * lookahead };
        if left > limit {
            return false;
        }
        let end = self.last_tile(&unit).expect("more than the lookahead left");
        let end = self.graph.sector_of((u32::from(end.0), u32::from(end.1)));
        let aim = self.graph.sector_of(unit.tile());
        let (dx, dy) = (u32::from(end.0.abs_diff(aim.0)), u32::from(end.1.abs_diff(aim.1)));
        assert!(unit.waypoint_count > 0, "waypoints left");
        dx * dx + dy * dy < 2
    }

    /// Advances the goal queue past the unit's auto waypoint at its head (GetNextAutoWaypoint
    /// 8021 and the goal queue's advance, `FUN_005eae25`): the next auto waypoint's location
    /// goal, or the goal the chain leads to, becomes the goal. True when one was passed.
    pub(crate) fn pass_auto_waypoint(&mut self, index: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        if unit.chain.head(&unit.goal).is_none() {
            return false;
        }
        let mut chain = unit.chain;
        self.bring_back(&mut chain);
        let unit = &mut self.units[crate::map::index(index)];
        unit.chain = chain;
        unit.goal = unit.chain.pass();
        assert!(unit.goal.is_some(), "a goal follows an auto waypoint");
        assert!(usize::from(unit.chain.count) < CHAIN_MAX);
        self.take_waypoints_up(index);
        true
    }

    /// `EEComplexUnit::SkipAutoWaypointGoals` (005ee965) with 0: every auto waypoint at the
    /// head of goal queue 0 is popped, so the goal they lead to heads it. Its activation is
    /// [`World::reach_order`]'s.
    pub(crate) fn skip_auto_waypoints(&mut self, index: u32) {
        // A laid run may follow the chain's, with a goal of the queue each.
        for _ in 0..CHAIN_MAX + crate::goal_queues::QUEUED_MAX {
            let chain = &mut self.units[crate::map::index(index)].chain;
            if !chain.behind {
                chain.far = Far::default();
            }
            if !self.pass_auto_waypoint(index) {
                break;
            }
        }
        let unit = self.units[crate::map::index(index)];
        assert!(unit.chain.head(&unit.goal).is_none(), "no auto waypoint heads the queue");
        assert!(usize::from(unit.chain.count) <= CHAIN_MAX);
    }
}

fn to16(value: u32) -> u16 {
    let narrow = u16::try_from(value).expect("within the map");
    assert_eq!(u32::from(narrow), value, "nothing lost");
    narrow
}

/// The truncated distance between two tiles (`TileDistanceTruncated_00489d4c`).
pub(crate) fn tile_distance(a: (u32, u32), b: (u32, u32)) -> u32 {
    let (dx, dy) = (u64::from(a.0.abs_diff(b.0)), u64::from(a.1.abs_diff(b.1)));
    let squared = dx * dx + dy * dy;
    let mut root = 0u64;
    for bit in (0..16).rev() {
        let trial = root | 1 << bit;
        if trial * trial <= squared {
            root = trial;
        }
    }
    assert!(root * root <= squared && (root + 1) * (root + 1) > squared, "the floor root");
    u32::try_from(root).expect("small")
}

/// The waypoints a unit on water may have left and still move on to its next auto waypoint
/// (005f0948..005f0990): the lookahead, or with a lane `l` (`Unit::lane`) the lookahead times
/// `l / 5` (`DAT_00831484`), both loaded as integers, stored, rounded to nearest and raised by
/// one when the rounding fell below. Either is at most the lookahead, which the first test has
/// already passed, so a ship never moves on early.
#[allow(clippy::cast_precision_loss, reason = "small counts, as fild loads them")]
fn water_waypoint_limit(lane: u8, lookahead: u32) -> u32 {
    if lane == 0 {
        return lookahead;
    }
    let scaled = (crate::scalar::X87::load(f32::from(lane)) / 5.0 * lookahead as f32).store();
    let rounded = crate::scalar::X87::load(scaled).round();
    #[allow(clippy::cast_precision_loss, reason = "a small count")]
    let limit = if (rounded as f32) < scaled { rounded + 1 } else { rounded };
    assert!(limit >= 0, "a count");
    assert!(lane <= 3, "a lane of a group move");
    limit.unsigned_abs()
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Lists, NIL, NODES_MAX, Node, OPEN, Search, bucket};
    use crate::behavior::{Goal, Point, Target};
    use crate::world::World;
    /// A ship's limit (005f0948): the lookahead with no lane, else `l/5` of it rounded up, so
    /// never above the lookahead.
    #[test]
    fn a_ship_moves_on_only_within_the_lookahead() {
        assert_eq!(super::water_waypoint_limit(0, 8), 8);
        assert_eq!(super::water_waypoint_limit(1, 8), 2, "1.6 rounds to 2");
        assert_eq!(super::water_waypoint_limit(2, 8), 4, "3.2 rounds to 3, then up");
        assert_eq!(super::water_waypoint_limit(3, 8), 5, "4.8 rounds to 5");
    }

    /// `CreateAutoWaypointGoals_004a26e3` makes a goal of every sub-sector of a route but its
    /// last two, however many: a route of 62, about the widest map's, gives 60 waypoints, each
    /// kept and passed in turn (the walk's exact points beside them), the order last.
    #[test]
    fn a_route_across_the_widest_map_keeps_every_waypoint() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let id = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let order = Goal { target: Target::location(8, 8), player: true, attempts: 0 };
        world.unit_mut(index).goal = order;
        let serial = world.sub_sector_at((6, 6));
        assert_ne!(serial, 0, "a sub-sector");
        assert!(world.make_auto_path(index, &[serial; 62]), "waypoints in front");
        let mut chain = world.units[crate::map::index(index)].chain;
        assert_eq!(chain.count, 60, "every one but the last two");
        let exact = Point::exact(3.25, 4.75, 1.0);
        chain.put(59, (3, 4), exact, false);
        assert_eq!((chain.point(59), chain.point(58)), (exact, Point::Centre));
        for left in (0..60u8).rev() {
            let next = chain.pass();
            assert_eq!(chain.count, left);
            assert_eq!(next.target == order.target, left == 0, "the order last");
        }
        assert_eq!(chain.point(59), Point::Centre, "cleared as passed");
    }

    /// `FUN_0042e9de` on each part of a closed five-part gate: every part has a sub-sector of
    /// its own; its owner passes every part but a post; an enemy passes no post and no closed
    /// part (the head), only a door, whose action is never Closed; a locked head stops its
    /// owner too, and a part at no hit points lets anyone through.
    #[test]
    fn a_gate_lets_through_by_its_parts() {
        use crate::behavior::gates::{
            gate,
            tests::{gate_at, with_gate},
        };
        with_gate(|world| {
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let parts = gate_at(world, 1, (6, 5));
            world.build_sub_sectors();
            let sub = |world: &World<'_>, part: u32| {
                let unit = *world.unit(part).unwrap();
                let serial = world.sub_sector_at(unit.tile());
                *world.graph.get(serial).unwrap()
            };
            let at = |part: u32| world.index_of(part).unwrap();
            assert_eq!(world.unit(parts[2]).unwrap().action, gate::CLOSED, "the head closed");
            for part in parts {
                let into = sub(world, part);
                assert_eq!(into.kind, super::kind::GATE, "a gate's sub-sector");
                let post = world.gate_post(at(part));
                let closed = world.unit(part).unwrap().action == gate::CLOSED;
                assert_eq!(world.gate_passes(&into, 1), !post, "the owner, post {post}");
                assert_eq!(world.gate_passes(&into, 2), !post && !closed, "an enemy, post {post}");
            }
            let head = parts[2];
            let index = at(head);
            // A gate just risen on a wall, the graph not cut again yet: the same answer.
            let mut stale = sub(world, head);
            stale.kind = super::kind::WALL;
            assert!(world.gate_passes(&stale, 1), "its owner, on the wall's sub-sector");
            assert!(!world.gate_passes(&stale, 2), "an enemy there");
            world.unit_mut(index).locked = true;
            assert!(!world.gate_passes(&sub(world, head), 1), "locked against its owner");
            world.unit_mut(index).hit_points = 0;
            assert!(world.gate_passes(&sub(world, head), 2), "a broken part lets anyone by");
        });
    }

    /// The graph storage's open list: with the sorted part empty, nodes go to their buckets;
    /// the first pop gathers the fifteen cheapest (scanning the buckets from the last, each
    /// from its newest) into the sorted part, and pops come cheapest first, the one gathered
    /// later first among equals; a node added at or below the sorted tail joins the sorted
    /// part before its equals, so it pops first.
    #[test]
    fn the_open_list_pops_as_the_graph_storage_does() {
        let mut nodes = std::vec![Node::default(); NODES_MAX];
        let mut lists = Lists { nodes: &mut nodes, search: Search::EMPTY };
        let sectors = [(0u16, 0u16), (0, 1), (1, 0), (2, 3), (0, 2), (5, 5), (1, 1)];
        let totals = [30u32, 10, 20, 10, 40, 5, 20];
        for (serial, (sector, total)) in (1u16..).zip(sectors.iter().zip(totals)) {
            let at = lists.alloc(serial, *sector);
            lists.node(at).total = total;
            lists.add_open(at);
            assert_eq!(lists.node(at).state, OPEN);
        }
        assert_eq!(lists.search.sorted, (NIL, NIL), "all in buckets");
        let first = lists.remove_best().unwrap();
        assert_eq!(lists.node(first).serial, 6, "the cheapest");
        let late = lists.alloc(8, (3, 3));
        lists.node(late).total = 10;
        lists.add_open(late);
        let order: [u16; 7] = core::array::from_fn(|_| {
            let at = lists.remove_best().unwrap();
            lists.node(at).serial
        });
        // Buckets 0 (0,0), 16 (0,1), 2 (1,0), 8 (2,3), 5 (0,2), 17 (1,1): scanned 17, 16, 8, 5,
        // 2, 0, so the 10s were gathered as 2 then 4 and sorted with 4 before 2.
        assert_eq!(bucket((2, 3)), 8);
        assert_eq!(order, [8, 4, 2, 7, 3, 1, 5]);
        assert!(lists.remove_best().is_none(), "empty");
    }

    /// A closed sub-sector reached again for less (`FUN_004a5fd0`): its node is freed and taken
    /// again at once, so a node reached through it still leads back through it, now by the
    /// cheaper way. The map's sub-sectors stand in a row: the middle one is closed at a cost of
    /// 100 with a child, then reached from its other neighbour for less.
    #[test]
    fn a_closed_node_reached_for_less_keeps_its_children() {
        let mut fixture = crate::world::tests::Fixture::sized(64);
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let across = world.graph.sector_side;
        assert!(2 * across + 1 < world.map.side(), "three sectors across");
        // Along the middle row, the diamond's widest.
        let row = world.map.side() / 2;
        let [a, b, c] = [0, 1, 2].map(|at| world.sub_sector_at((at * across + 1, row)));
        assert!(a != b && b != c && a != 0 && c != 0, "a sub-sector in each");
        let sector = |serial: u16| world.graph.get(serial).unwrap().sector;
        let mut nodes = std::vec![Node::default(); NODES_MAX];
        let search = Search { target: c, target_sector: sector(c), ..Search::EMPTY };
        let mut lists = Lists { nodes: &mut nodes, search };
        let start = lists.alloc(a, sector(a));
        let middle = lists.alloc(b, sector(b));
        (lists.node(middle).cost, lists.node(middle).total) = (100, 110);
        lists.add_closed(middle);
        let child = lists.alloc(c, sector(c));
        lists.node(child).parent = middle;
        let count = lists.search.nodes;
        world.relax(&mut lists, start, b);
        assert_eq!(lists.search.nodes, count, "the same node");
        assert_eq!((lists.node(middle).state, lists.node(middle).parent), (OPEN, start));
        assert!(lists.node(middle).cost < 100, "for less");
        #[allow(clippy::large_stack_arrays, reason = "32 KB, one search at a time")]
        let mut route = [0u16; NODES_MAX];
        assert_eq!(World::route_of(&mut lists, child, &mut route), 3);
        assert_eq!(route[..3], [c, b, a], "back through it");
    }

    /// `SearchDone` 0041e318 and `AStarGraphTakeOrSeedStart_004a5f68`: a search with no node
    /// left fails and ends at the stored node nearest the target sector (the open one from the
    /// sorted part and the buckets, the closed one from the closed list, the first strictly
    /// nearer kept), the closed one only when its total is strictly lower; the target's node
    /// ends it; a neighbour taken as the goal ends it below the cap and fails at it, its node
    /// closed and then the nearest; with no node at all, a fresh one at the seed's sub-sector.
    #[test]
    fn a_failed_graph_search_ends_at_the_nearest_node() {
        let mut nodes = std::vec![Node::default(); NODES_MAX];
        let search = Search { target: 99, target_sector: (10, 10), cap: 8, ..Search::EMPTY };
        let mut lists = Lists { nodes: &mut nodes, search };
        let make = |lists: &mut Lists<'_>, serial: u16, sector: (u16, u16), total, open: bool| {
            let at = lists.alloc(serial, sector);
            lists.node(at).total = total;
            if open {
                lists.add_open(at)
            } else {
                lists.add_closed(at)
            }
            at
        };
        let _seed = make(&mut lists, 1, (0, 0), 50, false);
        let far_open = make(&mut lists, 2, (4, 4), 30, true);
        let near_open = make(&mut lists, 3, (8, 9), 40, true);
        let tie_open = make(&mut lists, 4, (9, 8), 10, true);
        let near_closed = make(&mut lists, 5, (9, 9), 40, false);
        assert!(far_open != near_open, "two nodes");
        // Distance 3 for both open ones: (8, 9) in bucket 2, (9, 8) in bucket 17, scanned
        // first. The closed (9, 9) at 2 costs as much as neither beats: the open one ends it.
        assert!(bucket((9, 8)) > bucket((8, 9)));
        assert_eq!(lists.search_done(None), tie_open, "the open one on equal or lower totals");
        lists.node(near_closed).total = 5;
        assert_eq!(lists.search_done(None), near_closed, "the closed one when strictly lower");
        // A popped node is on no list.
        let target = lists.alloc(99, (10, 10));
        lists.search.pops = 8;
        assert_eq!(lists.search_done(Some(target)), target, "the target ends it at the cap");
        let side = lists.alloc(7, (10, 11));
        lists.node(side).total = 5;
        lists.search.pops = 7;
        assert_eq!(lists.search_done(Some(side)), side, "a neighbour below the cap");
        lists.search.pops = 8;
        assert_eq!(lists.search_done(Some(side)), side, "at the cap, closed and then nearest");
        assert_eq!(lists.node(side).state, super::CLOSED, "closed");
        let mut empty = std::vec![Node::default(); NODES_MAX];
        let mut alone = Lists { nodes: &mut empty, search };
        let seed = alone.alloc(1, (0, 0));
        let fresh = alone.search_done(None);
        assert!(fresh != seed && alone.node(fresh).serial == 1, "a fresh node at the start");
        assert_eq!((alone.node(fresh).total, alone.node(fresh).parent), (1, NIL));
    }

    /// A walk given auto waypoints claims the first of them in its group, not the place its order
    /// leads to: the nested PrepareToMove (004a26e3, `SetAction(8000)`) asks the waypoint's own
    /// goal where it leads (006283f8), and a unit has one claim (005df33d). Seen in NeoEE: a
    /// citizen sent to iron claimed (77.85, 80.15), then its auto waypoint (77.5, 80.5), and so
    /// found its first standing point free when it came to it.
    #[test]
    fn a_walk_to_an_auto_waypoint_claims_the_waypoint() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let mut world = fixture.world(1);
        world.analyze_map();
        world.build_sub_sectors();
        let walker = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let index = world.index_of(walker).unwrap();
        world.group_build(1, &[index]).unwrap();
        world.unit_mut(index).goal =
            Goal { target: Target::location(44, 30), player: true, attempts: 0 };
        world.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
        let unit = *world.unit(walker).unwrap();
        let (x, y) = unit.chain.head(&unit.goal).expect("an auto waypoint heads the queue");
        assert!((x, y) != (44, 30), "short of the order's place");
        let claim = unit.claim.expect("a claim in the group");
        assert_eq!((claim.0, claim.1), (f32::from(x) + 0.5, f32::from(y) + 0.5));
        assert!(!world.claimed(&unit, (44.5, 30.5, 0.0)), "the order's place is free again");
    }

    /// An order to the very tile of a waypoint the unit once walked to is routed like any other
    /// once the queue that held the waypoint was emptied (005e9664 destroys every goal of it,
    /// auto waypoints too). In NeoEE's hunt seed 10010 the ship 0x030000d7, stopped on its way to
    /// the waypoint (21, 55), is sent to (21, 55) at tick 7753 and goes by (16, 53) again.
    #[test]
    fn an_emptied_queue_keeps_no_waypoints() {
        for way in 0..2 {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let (mut world, index) = attacker(&mut fixture, false);
            world.goals_clear(index);
            let place = |x, y| Goal { target: Target::location(x, y), player: true, attempts: 0 };
            world.unit_mut(index).goal = place(44, 30);
            world.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
            let chain = world.units[crate::map::index(index)].chain;
            assert!(chain.count > 1, "waypoints round the wall");
            let last = chain.tiles()[0];
            for _ in 1..chain.count {
                world.advance_goal(index);
            }
            let unit = world.units[crate::map::index(index)];
            assert_eq!(unit.chain.head(&unit.goal), Some(last), "on the way to the last one");
            if way == 0 {
                world.clear_goals(index)
            } else {
                world.idle(index)
            }
            assert_eq!(world.units[crate::map::index(index)].chain.count, 0, "gone with the rest");
            world.unit_mut(index).goal = place(last.0, last.1);
            world.enter(index, crate::behavior::action::PREPARE_TO_MOVE);
            let unit = world.units[crate::map::index(index)];
            assert!(unit.chain.head(&unit.goal).is_some(), "routed round the wall again");
            assert_eq!(unit.chain.order.target, Target::location(last.0, last.1));
            assert!(unit.chain.order.routed(), "as its own order");
        }
    }

    /// A 64-tile map walled by deep water down x = 32, open at y = 58, with a fighter at
    /// (20, 30) whose goal attacks a target at (44, 30) and who keeps a location goal behind it.
    fn attacker(fixture: &mut crate::world::tests::Fixture, player: bool) -> (World<'_>, u32) {
        fixture.players = 3;
        let mut world = fixture.world(5);
        for y in 2..62 {
            if y != 58 && world.map().tile(32, y).is_some() {
                assert!(world.map_mut().set_class(32, y, crate::map::TILE_CLASS_DEEP_WATER));
            }
        }
        world.analyze_map();
        let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let target = world.spawn(2, 1, 44.5, 30.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        let unit = &mut world.units[crate::map::index(index)];
        unit.goal =
            Goal { target: Target::Unit { id: target, tile: (44, 30) }, player, attempts: 0 };
        world.goal_push_front(
            index,
            Goal { target: Target::location(10, 10), player, attempts: 0 },
            None,
        );
        (world, index)
    }

    /// A healer routed to its patient takes waypoints it may fight on the way to, and its heal
    /// goal alone is no such move: in NeoEE's run of the people's game 75013 a hero on its way
    /// met an enemy at tick 3067 and stopped for it.
    #[test]
    fn waypoints_to_a_patient_let_the_healer_fight() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        world.goals_clear(index);
        let target = Target::Heal { id: 99, elapsed: 0, place: [0; 3] };
        world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
        let unit = world.units[crate::map::index(index)];
        assert!(!world.attack_move_pending(&unit), "a heal goal is no location goal");
        world.route_query(index, (44, 30));
        let unit = world.units[crate::map::index(index)];
        assert!(unit.chain.head(&unit.goal).is_some(), "a waypoint leads");
        assert_eq!(unit.chain.order.target, target, "to the patient");
        assert!(world.attack_move_pending(&unit), "it may fight on its way");
    }

    /// `CreateAutoWaypointGoals_004a26e3` gives each waypoint the routed goal's no-engage byte
    /// (004a276b): the waypoints of a move that may fight may too, those of one that may not,
    /// and those behind an attack, may not; and passing one leaves no bit of it.
    #[test]
    fn auto_waypoints_copy_whether_the_move_may_fight() {
        for (engage, attacks) in [(true, false), (false, false), (true, true)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let (mut world, index) = attacker(&mut fixture, false);
            if !attacks {
                world.goals_clear(index);
                let mut target = Target::location(44, 30);
                if let Target::Location { facing, .. } = &mut target {
                    *facing = crate::behavior::Facing::NONE.with_engage(engage);
                }
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
            }
            world.route_query(index, (44, 30));
            let unit = world.units[crate::map::index(index)];
            let mut chain = unit.chain;
            assert!(chain.count > 0, "waypoints round the wall");
            assert_eq!(chain.behind, attacks);
            for at in 0..usize::from(chain.count) {
                assert_eq!(chain.engages(at), engage && !attacks, "waypoint {at}");
            }
            assert_eq!(chain.any_engages(), engage && !attacks);
            assert_eq!(world.attack_move_pending(&unit), engage && !attacks);
            if !attacks {
                assert!(chain.head(&unit.goal).is_some(), "the waypoint leads, its byte and all");
                while chain.count > 0 {
                    chain.pass();
                }
                assert!(!chain.any_engages(), "none left");
            }
        }
    }

    /// A route that finishes while its unit walks along waypoints already goes in front of them:
    /// 004a27be asks whether the queue's last goal is an auto waypoint, and the last is the order
    /// they lead to. In two games against NeoEE (work seeds 404 and 83001) a marching citizen
    /// turned to such a route, back the way it came, where the port's walked on.
    #[test]
    fn a_late_route_goes_in_front_of_the_waypoints_walked() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        world.goals_clear(index);
        let order = Goal { target: Target::location(44, 30), player: true, attempts: 2 };
        world.unit_mut(index).goal = order;
        crate::routes::put_behind_waypoint(world.unit_mut(index), (24, 40));
        let walked = world.units[crate::map::index(index)].goal.target;
        world.route_query(index, (44, 30));
        let unit = world.units[crate::map::index(index)];
        assert!(unit.chain.count > 1, "the route's waypoints round the wall");
        assert!(unit.chain.head(&unit.goal).is_some(), "the route's first leads");
        assert_ne!(unit.goal.target, walked, "in front of the one walked to");
        assert_eq!(unit.chain.target(0), walked, "which stays the last before the order");
        assert_eq!(unit.chain.order, order, "and the order behind it, its tries kept");
        assert!(unit.goal.player, "each keeps whose order it is");
    }

    /// A route goes in front of a walk's waypoints however many wait (party game 7019, tick
    /// 14,617: an explorer with 64 waiting kept them and walked on by the old ones, where NeoEE's
    /// took the route): after it the unit walks all its new ones, then the 64, then the order.
    #[test]
    fn a_route_goes_in_front_of_a_full_chain() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        world.goals_clear(index);
        let at = crate::map::index(index);
        let order = Goal { target: Target::location(44, 30), player: true, attempts: 2 };
        world.unit_mut(index).goal = order;
        crate::routes::put_behind_waypoint(world.unit_mut(index), (44, 31));
        let mut chain = world.units[at].chain;
        for n in 1..64u16 {
            world.waypoint_push(&mut chain, ((40, n % 60), Point::Centre, false));
        }
        let head = Goal { target: chain.target(63), player: true, attempts: 0 };
        (world.unit_mut(index).chain, world.unit_mut(index).goal) = (chain, head);
        let walked = head.target;
        world.route_query(index, (44, 30));
        let unit = world.units[at];
        let added = unit.chain.waypoints() - 64;
        assert!(added > 0, "the route's waypoints round the wall");
        assert_eq!(unit.goal.target, world.waypoint_target(&unit.chain, 0), "its first leads");
        assert_ne!(unit.goal.target, walked, "in front of the one walked to");
        for _ in 0..added {
            assert!(world.pass_auto_waypoint(index));
        }
        assert_eq!(world.units[at].goal.target, walked, "then the one it walked to");
        for _ in 0..64 {
            assert!(world.pass_auto_waypoint(index));
        }
        assert_eq!(world.units[at].goal, order, "the order last");
        assert!(!world.pass_auto_waypoint(index), "none left");
    }

    /// `CreateAutoWaypointGoals_004a26e3` for attacks: a computer's attack goal (`+0x1c` clear)
    /// routed round the wall keeps the head and takes its auto waypoints behind it; done, the
    /// first comes to the head and the chain leads to the goal kept. A player's attack takes
    /// them in front, the attack becoming their order. Two runs agree.
    #[test]
    fn attack_goals_take_auto_waypoints() {
        let run = |player: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let (mut world, index) = attacker(&mut fixture, player);
            let mut attack = world.units[crate::map::index(index)].goal;
            world.unit_mut(index).high = true;
            assert!(!world.route_query(index, (44, 30)), "a short route finishes at once");
            attack.mark_routed();
            let unit = world.units[crate::map::index(index)];
            assert!(unit.chain.count > 0, "waypoints round the wall");
            assert_eq!(unit.high, !player, "a waypoint pushed in front ends high mode (005f072d)");
            assert!(unit.chain.routed(&attack.target), "the attack routed");
            if player {
                assert_eq!(unit.chain.order, attack, "in front, leading to the attack");
                assert!(unit.chain.head(&unit.goal).is_some());
            } else {
                assert_eq!(unit.goal, attack, "the attack stays the head");
                assert!(
                    unit.chain.waits_behind(&unit.goal, &world.goal_front(&unit)),
                    "waiting behind it"
                );
                let mut chain = unit.chain;
                let head = chain.come_forward(world.goal_front(&unit));
                assert!(chain.head(&head).is_some(), "the first waypoint at the head");
                assert_eq!(chain.order, world.goal_front(&unit), "leading to the goal kept");
            }
            (unit.chain, world.checksum())
        };
        for player in [false, true] {
            assert_eq!(run(player), run(player), "one map, one route");
        }
    }

    /// A unit remade by a tech while its attack has auto waypoints waiting behind it keeps them,
    /// and the clone of the attack, not routed yet, asks for a route again: one too short for
    /// waypoints of its own leaves those that wait (NeoEE's sea game 849: ship 0x06000029, remade
    /// as 0x060000aa at tick 5134, keeps seven through a route of two sub-sectors at 5154).
    #[test]
    fn a_short_route_leaves_the_waypoints_behind_the_attack() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        assert!(!world.route_query(index, (44, 30)), "a short route finishes at once");
        let chain = world.units[crate::map::index(index)].chain;
        assert!(chain.count > 0 && chain.behind, "waypoints wait behind the attack");
        let unit = world.unit_mut(index);
        unit.goal = Goal { attempts: 0, ..unit.goal };
        let serial = world.sub_sector_at((20, 30));
        assert!(!world.make_auto_path(index, &[serial; 2]), "none in front");
        let unit = world.units[crate::map::index(index)];
        assert_eq!(unit.chain, chain, "they wait on");
        assert!(unit.goal.routed(), "the clone is routed now");
        assert!(unit.chain.waits_behind(&unit.goal, &world.goal_front(&unit)), "to be walked");
    }

    /// A fresh route's waypoints go behind the attack where an older route's still wait: those
    /// are laid down in the queue first, which may pack the arena and leave the unit's queue
    /// far below where it lay (deathmatch 1167 stopped on reading it at the old place).
    #[test]
    fn older_waypoints_laid_down_may_move_the_queue() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        assert!(!world.route_query(index, (44, 30)), "a short route finishes at once");
        let older = world.units[crate::map::index(index)].chain;
        assert!(older.count > 0 && older.behind, "waypoints wait behind the attack");
        let unit = world.unit_mut(index);
        unit.goal = Goal { attempts: 0, ..unit.goal };
        world.queue_to_the_end(index);
        let before = world.units[crate::map::index(index)].queued;
        let serial = world.sub_sector_at((20, 30));
        assert!(!world.make_auto_path(index, &[serial; 4]), "none in front of an attack");
        let unit = world.units[crate::map::index(index)];
        assert_eq!(
            unit.queued.len(),
            before.len() + u32::from(older.count),
            "goals of the queue now"
        );
        assert_eq!(unit.chain.count, 2, "the route but its last two");
        assert!(unit.chain.waits_behind(&unit.goal, &world.goal_front(&unit)), "to be walked");
    }

    /// A route that gives a unit waypoints in front of its goal puts it in PrepareToMove from any
    /// action (`SetAction(8000)` at 004a2914): asked for by a player's attacker that gave its
    /// target up for another (0062cd12 leaves it in CheckRange), it goes on to the first
    /// waypoint. A computer's attack takes them behind it, and the action stays (the byte at
    /// 004a2904). In live game q1 two horsemen ordered past others at a building stood two ticks
    /// longer than NeoEE's.
    #[test]
    fn a_routes_waypoints_enter_prepare_to_move() {
        use crate::behavior::action;
        for (player, entered) in [(true, action::PREPARE_TO_MOVE), (false, action::CHECK_RANGE)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let (mut world, index) = attacker(&mut fixture, player);
            world.unit_mut(index).action = action::CHECK_RANGE;
            world.routes.routing = true;
            let _ = world.request_path(index, (44, 30));
            let unit = world.units[crate::map::index(index)];
            assert!(unit.chain.count > 0, "waypoints round the wall");
            assert_eq!(unit.chain.head(&unit.goal).is_some(), player, "in front for a player");
            assert_eq!(unit.action, entered);
        }
    }

    /// A walk along auto waypoints interrupted by an attack (`PushUnitGoal_005f05bd` with keep)
    /// goes on to its order once the attack is done: the attack's own route, short or round the
    /// wall, goes in front of the walk's waypoints in the goal queue and takes none away.
    #[test]
    fn an_interrupted_walk_keeps_its_order() {
        for enemy in [(22u16, 30u16), (44, 34)] {
            let mut fixture = crate::world::tests::Fixture::sized(32);
            let (mut world, index) = attacker(&mut fixture, false);
            let Target::Unit { id, .. } = world.units[crate::map::index(index)].goal.target else {
                unreachable!("an attack")
            };
            world.goals_clear(index);
            let order = Target::location(44, 30);
            world.unit_mut(index).goal = Goal { target: order, player: false, attempts: 0 };
            world.route_query(index, (44, 30));
            let walk = world.units[crate::map::index(index)].chain;
            assert!(walk.count > 0 && walk.order.target == order, "waypoints round the wall");
            assert!(walk.order.routed(), "the order is routed");
            let attack = Target::Unit { id, tile: enemy };
            world.push_goal(index, Goal { target: attack, player: false, attempts: 0 }, true);
            world.route_query(index, (u32::from(enemy.0), u32::from(enemy.1)));
            let unit = world.units[crate::map::index(index)];
            assert_eq!(unit.goal.target, attack, "the attack leads");
            assert!(unit.goal.routed(), "and is routed");
            let more = unit.chain.count - walk.count;
            assert_eq!(more > 0, enemy.0 > 32, "its own waypoints only round the wall");
            let mut passed = 0u8;
            for _ in 0..super::CHAIN_MAX {
                world.advance_goal(index);
                let goal = world.units[crate::map::index(index)].goal;
                if goal.target == order {
                    break;
                }
                assert!(matches!(goal.target, Target::Location { .. }), "a waypoint");
                passed += 1;
            }
            let unit = world.units[crate::map::index(index)];
            assert_eq!(unit.goal.target, order, "the order comes up again");
            assert!(unit.goal.routed(), "and asks for no second route");
            assert_eq!(passed, walk.count + more, "after every waypoint");
        }
    }

    /// A computer's attack with nothing kept behind it (one goal queued) takes no waypoints,
    /// though the attack is routed.
    #[test]
    fn a_lone_attack_takes_no_auto_waypoints() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        let (mut world, index) = attacker(&mut fixture, false);
        world.goals_clear(index);
        world.route_query(index, (44, 30));
        let unit = world.units[crate::map::index(index)];
        assert_eq!(unit.chain.count, 0, "no queue to wait in");
        assert!(unit.chain.routed(&unit.goal.target), "routed all the same");
    }

    /// `CancelAutoPath` 004a0f1b through `CompletePath`: a long route on a map of height 221 does not
    /// finish in its first slice and waits in the graph queue; completing the unit's path
    /// finishes it now, gives it its auto waypoints and drops it from the queue. Two runs agree.
    #[test]
    fn completing_a_path_finishes_its_route() {
        let run = || {
            let mut fixture = crate::world::tests::Fixture::sized(221);
            let mut world = fixture.world(3);
            let fighter = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let index = world.index_of(fighter).unwrap();
            let mut goal = Goal { target: Target::location(380, 221), player: true, attempts: 0 };
            world.units[crate::map::index(index)].goal = goal;
            assert!(world.route_query(index, (380, 221)), "a long route waits");
            assert!(world.route_queued(fighter));
            world.complete_path(index);
            let unit = world.units[crate::map::index(index)];
            assert!(!world.route_queued(fighter), "finished and dropped");
            goal.mark_routed();
            assert!(unit.chain.count > 0 && unit.chain.order == goal, "its auto waypoints");
            (unit.chain, world.checksum())
        };
        assert_eq!(run(), run());
    }

    /// `RemoveUnitRequests_004a35aa(u, 1)` drops the graph search too: from Idle with no goal
    /// left (0061ad41), and from PrepareToMove on the goal's very point (006222a8).
    #[test]
    fn a_unit_with_nowhere_to_go_drops_its_route() {
        use crate::behavior::action;
        let mut fixture = crate::world::tests::Fixture::sized(221);
        let mut world = fixture.world(3);
        let fighter = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        let far = Goal { target: Target::location(380, 221), player: true, attempts: 0 };
        world.units[crate::map::index(index)].goal = far;
        assert!(world.route_query(index, (380, 221)), "a long route waits");
        world.goals_clear(index);
        world.enter(index, action::IDLE);
        assert!(!world.units[crate::map::index(index)].goal.is_some(), "no goal");
        assert!(!world.route_queued(fighter), "Idle drops it");

        world.units[crate::map::index(index)].goal = far;
        assert!(world.route_query(index, (380, 221)), "waits again");
        world.units[crate::map::index(index)].goal.target = Target::location(60, 221);
        world.enter(index, action::PREPARE_TO_MOVE);
        let unit = world.units[crate::map::index(index)];
        assert_eq!((unit.goal.attempts, unit.waypoint_count), (0, 0), "there: no request");
        assert!(!world.route_queued(fighter), "PrepareToMove drops it");
    }

    /// `SubsectorGraphRouteQuery_004a1681` puts every unfinished search on the path manager's
    /// deque, however many wait: sixty units asking for a far tile in one tick all wait their
    /// turn, none with its auto waypoints yet, and the queue's 32 expansions a tick finish each
    /// in its time, the first before the last.
    #[test]
    fn a_whole_selections_routes_wait_their_turn() {
        let mut fixture = crate::world::tests::Fixture::sized(221);
        let mut world = fixture.world(3);
        let goal = Goal { target: Target::location(380, 221), player: true, attempts: 0 };
        let mut asked = std::vec::Vec::new();
        for at in 0..60u16 {
            let (x, y) = (f32::from(at % 6) + 56.5, f32::from(at / 6) + 216.5);
            let id = world.spawn(1, 1, x, y, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].goal = goal;
            assert!(world.route_query(index, (380, 221)), "unit {at} waits");
            asked.push((id, index));
        }
        let routed = |world: &World<'_>| {
            let chains = asked.iter().map(|(_, i)| world.units[crate::map::index(*i)].chain.count);
            chains.filter(|c| *c > 0).count()
        };
        assert_eq!(routed(&world), 0, "nobody has auto waypoints in the asking tick");
        assert!(asked.iter().all(|(id, _)| world.route_queued(*id)), "every one queued");
        world.process_route_queue();
        assert!(routed(&world) < 60, "one tick's budget does not finish them all");
        for _ in 0..4000 {
            world.process_route_queue();
        }
        assert_eq!(routed(&world), 60, "each finished in its turn");
        assert!(world.routes.searches().is_empty(), "none left");
    }

    /// A search past a full queue stops the game: the original's deque takes it.
    #[test]
    #[should_panic(expected = "the waiting searches are full: 8192 of 8192")]
    fn a_search_past_a_full_queue_stops_the_game() {
        let mut fixture = crate::world::tests::Fixture::sized(221);
        fixture.make_room(8256);
        let mut world = fixture.world(3);
        let goal = Goal { target: Target::location(380, 221), player: true, attempts: 0 };
        for _ in 0..=super::ROUTES_MAX {
            let id = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.units[crate::map::index(index)].goal = goal;
            assert!(world.route_query(index, (380, 221)), "it waits");
        }
    }

    /// A search opens every sub-sector it can enter, however many: with no freed node the original
    /// asks for a new one (0041a3fd, `operator new`). The target here is an island nobody on foot
    /// reaches, so the search opens all the land of a wide map, far past 1,024 sub-sectors.
    #[test]
    fn a_route_search_opens_every_sub_sector_it_can_enter() {
        use crate::subsectors::{KINDS, kind};
        let mut fixture = crate::world::tests::Fixture::sized(221);
        let mut world = fixture.world(3);
        let island = |x: u32, y: u32| (377..=383).contains(&x) && (218..=224).contains(&y);
        for y in 190..=252 {
            for x in 350..=412 {
                if !island(x, y) && world.map.tile(x, y).is_some() {
                    let water = crate::map::TILE_CLASS_DEEP_WATER;
                    assert!(world.map_mut().set_class(x, y, water));
                }
            }
        }
        world.analyze_map();
        let mut kinds = [false; KINDS];
        kinds[usize::from(kind::LAND)] = true;
        let mut out = [(0u16, 0u16); 64];
        let ends = ((60, 221), (380, 221));
        assert!(world.bounded_route((1, u32::MAX), ends, (kinds, None), &mut out).is_some());
        let opened: std::collections::BTreeSet<u16> =
            world.route_nodes[..NODES_MAX].iter().map(|n| n.serial).filter(|s| *s != 0).collect();
        // Every sub-sector a plain flood from the start enters.
        let search = Search { kinds, player: 1, ..Search::EMPTY };
        let start = world.sub_sector_at(ends.0);
        let mut reached = std::collections::BTreeSet::from([start]);
        let mut left = std::vec![start];
        while let Some(from) = left.pop() {
            for near in world.graph.get(from).unwrap().neighbours() {
                let into = world.graph.get(*near);
                if into.is_some_and(|i| world.enters(&search, i, from)) && reached.insert(*near) {
                    left.push(*near);
                }
            }
        }
        assert!(reached.len() > 1024, "a wide map, {} sub-sectors of land", reached.len());
        assert!(!reached.contains(&world.sub_sector_at(ends.1)), "but the island");
        assert_eq!(opened, reached, "each opened");
    }

    /// Where the waiting searches' nodes lie decides nothing: with the store's end reached they
    /// are packed over the hole a dropped search left, and every route is the one found without.
    #[test]
    fn packing_the_waiting_searches_changes_no_route() {
        let run = |full: bool| {
            let mut fixture = crate::world::tests::Fixture::sized(221);
            let mut world = fixture.world(3);
            let goal = Goal { target: Target::location(380, 221), player: true, attempts: 0 };
            let asked: [(u32, u32); 4] = core::array::from_fn(|at| {
                let y = 200.5 + 12.0 * f32::from(u8::try_from(at).unwrap());
                let id = world.spawn(1, 1, 60.5, y, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.units[crate::map::index(index)].goal = goal;
                assert!(world.route_query(index, (380, 221)), "it waits");
                (id, index)
            });
            world.cancel_routes(asked[0].0);
            assert!(world.routes.searches()[0].first > 0, "a hole in front");
            if full {
                world.routes.top = u32::try_from(super::WAITING_NODES).unwrap();
            }
            world.process_route_queue();
            assert!(crate::map::index(world.routes.top) < super::WAITING_NODES, "packed");
            for _ in 0..400 {
                world.process_route_queue();
            }
            assert!(world.routes.searches().is_empty(), "all done");
            let chains = asked.map(|(_, index)| world.units[crate::map::index(index)].chain);
            assert!(chains[1..].iter().all(|c| c.count > 0), "each routed");
            chains
        };
        assert_eq!(run(true), run(false));
    }

    /// `ComputeGraphSearchCap_004a0ce8`: a computer player's citizen (`player+0x9b4`,
    /// `u+0x347`) asking again within four seconds for the goal it last asked for gets three
    /// expansions a tile; another goal, a soldier of the same player and a person's citizen
    /// get forty a tile, however long the way and though the goal lies on land they may enter:
    /// a unit's allowance table is still clear when the cap reads it (`FUN_0041e6b0`). NeoEE
    /// gave 3 tiles' 120 to two citizens of live game 928, whose searches it so ended.
    #[test]
    fn a_computers_worker_asking_again_gets_a_short_search() {
        let cap = |computer: bool, class: i32, remembered: (u16, u16)| {
            let mut fixture = crate::world::tests::Fixture::sized(221);
            fixture.classes[1].unit_class = class;
            let mut world = fixture.world(3);
            if computer {
                crate::crowding::tests::played_by_computer(&mut world, 1);
            }
            let id = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let entry = crate::paths::Entry { unit: id, goal: remembered, milliseconds: 0 };
            world.paths.remember(entry);
            assert!(world.route_query(index, (380, 221)), "a long route waits");
            world.routes.searches()[0].cap
        };
        let goal = (380, 221);
        let usual = cap(false, 6, goal);
        assert_eq!(usual, 320 * 40, "forty a tile");
        assert_eq!(cap(true, 6, goal), 320 * 3, "three a tile");
        assert_eq!(cap(true, 22, goal), 320 * 3, "a fishing boat's too");
        assert_eq!(cap(true, 6, (9, 9)), usual, "another goal");
        assert_eq!(cap(true, 5, goal), usual, "a soldier");
    }
}
