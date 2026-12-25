//! The wall planner's route (`notes/computer_players.md` 3.3.1): the route query `Replan`
//! (004982ac) makes from the hostile unit to our building, the route's water test (004992da),
//! and the tiles `FindLine` (004985c9) joins its points with, each pair by a bounded tile
//! search with the planner's Pather modifier (`FindBoundedPath_004a189c`).
//!
//! **The query** (`QueueRouteQuery_004a15e7` → `SubsectorGraphRouteQuery_004a1681`, read from
//! the decompilation and the disassembly): no unit; the Citizen class's allowance
//! (`DAT_009418a0[32]`'s slot 0x28, `EEUnitClass::BuildTileAllowanceTable` 0061e60c, with the
//! gate family of unit set 98); the planner's modifier
//! (`EEAIGPGModifierComputerPlayerWallPlanner`, vtable 00825ce0: the plain step costs 0041e584
//! and the acceptance 00414870, whose gate test is `IsSegmentPassable` 00414780); the usual cap
//! (`ComputeGraphSearchCap_004a0ce8`); and its last argument set, so the slice cap keeps the
//! machine's reset value, `0xffffffff` (`ResetFields_0041e791`): the search runs to its end at
//! once (`crate::routes::World::planner_route`). Done, the request holds the centres of the
//! route's sub-sectors, the hostile end first (`CreateAutoWaypointGoals_004a26e3` with no
//! unit), and is marked done (`+0x4c`), so the manager's next think finds it ready.
//!
//! **The water test** (`FUN_004992da`): the sub-sector of the route's last centre and that of
//! our building's tile must be the same, or the first must list the second among its
//! neighbours (`PointerListContains_0041e7c3`); and no link between them
//! (`EEAIPathSubSector::GetLinks` 0042e988) may have a gate's sub-sector (kind 14) on either
//! side. A route that fails it drops the pair.
//!
//! **The joined route** (`FindLine` 004985c9, read in the disassembly at 004985c9..004988bc):
//! the centres reversed, so our end first, the first replaced by our building's tile and the
//! last by the hostile unit's; then for each consecutive pair `p`, `q` a bounded path from `q`
//! to `p` (the manager's `FindBoundedPath_004a189c(building, map, q, p, box, out, 1, 50,
//! Pather, 0)`), listed `p`'s end first, appended whole to the route (`+0x34`) and its last tile
//! (`q`, the next pair's goal) dropped (`PointVectorPopBack_0044ca3a`).
//!
//! **The bounded search** (`EEAIAStarMachine` at the path manager's `+0xbc`, its expansion loop
//! `FUN_004a59c4`, storage `EEAIAStarStorage`, goal `EEAIAStarBoundedPathGoal`): the box is the
//! one `p` and `q` span (`ExtendRectToPoint_004164ef`), or, when they share a row or column,
//! the square 51 tiles round `q`, held to the grid; 50 expansions at most; the corner rule on
//! (`PrepareBoundedMachine` 004a0ebc). A tile is open in the box when it is on the diamond and
//! the Pather lets it (`EEAIGPGModifierComputerPlayerWallPather::IsTilePassable` 004148e1):
//! not on the diamond's edge lines, shallow water or a tile class our building's class passes,
//! and every object listed on it a tree or one that lets the building by (slot 18,
//! `RefusesPassage_005ec317`). Steps cost 10 and 14 (004148b9); the estimate is ten times the
//! Manhattan distance. The open list is the storage's: a sorted part fed fifteen at a time from
//! 53 hash buckets (`FUN_00420030`, `FUN_0041f876`, `FUN_0041fc4e`), so equal costs pop as the
//! original's. A search that ends at its 50th pop or later, even on the goal, or whose open list
//! runs dry, takes the node nearest the goal (Manhattan, open list then closed, the first found;
//! of the two the lower total, the closed one only when strictly lower: `FUN_004a63c7`), as its
//! goal allows partial paths (`+0x2a`, set by `FUN_00412948`).

use crate::world::World;

/// The most expansions a planner's bounded path makes (`FindBoundedPath`'s `0x32`).
pub const PATHER_CAP: u32 = 50;
/// Nodes one bounded search makes at most: the start, eight a pop and the fallback's fresh
/// one, past the cap's 50 pops.
const NODES_MAX: usize = 512;
/// The storage's hash buckets (`+0x44 = 0x35`) and its sorted part's refill.
const BUCKETS: usize = 53;
const REFILL: usize = 15;
const NIL: u16 = u16::MAX;
const OPEN: u8 = 4;
const CLOSED: u8 = 8;
/// The tiles a bounded path lists at most: one a node.
pub const PATH_MAX: usize = NODES_MAX;
/// Neighbours in the original's order: N, W, E, S, then NW, NE, SE, SW (`FUN_004a59c4`).
const STRAIGHT: [(i32, i32); 4] = [(0, -1), (-1, 0), (1, 0), (0, 1)];
const _: () = assert!(1 + 8 * PATHER_CAP as usize + 2 < NODES_MAX && NODES_MAX < NIL as usize);

/// One node (`EEAIAStarStorage`'s 32-byte record): its tile, parent, list links, total `f`
/// (`+0xc`), cost so far `g` (`+0x10`), estimate `h` (`+0x14`) and list.
#[derive(Clone, Copy, Debug)]
struct Node {
    tile: (i32, i32),
    parent: u16,
    prev: u16,
    next: u16,
    total: u32,
    cost: u32,
    estimate: u32,
    state: u8,
}

const EMPTY_NODE: Node = Node {
    tile: (0, 0),
    parent: NIL,
    prev: NIL,
    next: NIL,
    total: 0,
    cost: 0,
    estimate: 0,
    state: 0,
};

/// The open and closed lists of one bounded search.
struct Lists {
    nodes: [Node; NODES_MAX],
    count: u16,
    sorted: (u16, u16),
    buckets: [u16; BUCKETS],
    closed: u16,
}

/// The bucket of a tile (`x · 16 + y`, the top nibble folded, modulo 53).
fn bucket((x, y): (i32, i32)) -> usize {
    let mut hash = x.unsigned_abs().wrapping_mul(16).wrapping_add(y.unsigned_abs());
    let high = hash & 0xf000_0000;
    if high != 0 {
        hash = (high >> 24) ^ high;
    }
    let at = crate::map::index(hash) % BUCKETS;
    assert!(at < BUCKETS);
    assert!(at == crate::map::index(hash % 53), "modulo the bucket count");
    at
}

impl Lists {
    fn new() -> Lists {
        Lists {
            nodes: [EMPTY_NODE; NODES_MAX],
            count: 0,
            sorted: (NIL, NIL),
            buckets: [NIL; BUCKETS],
            closed: NIL,
        }
    }

    fn node(&mut self, at: u16) -> &mut Node {
        assert!(at != NIL, "a node, not the end of a list");
        assert!(at < self.count, "a node of the search");
        &mut self.nodes[usize::from(at)]
    }

    /// The node on `tile` in `state` (the storage's node grid and flags, `FUN_004214d6`,
    /// `FUN_004214ae`).
    fn find(&self, tile: (i32, i32), state: u8) -> Option<u16> {
        let nodes = &self.nodes[..usize::from(self.count)];
        let found = nodes.iter().position(|n| n.tile == tile && n.state == state);
        assert!(found.is_none_or(|at| at < nodes.len()));
        found.map(|at| u16::try_from(at).expect("small"))
    }

    /// A new node (`FUN_0041fa30`), of which the cap of 50 leaves room for every one.
    fn alloc(&mut self, tile: (i32, i32)) -> u16 {
        let at = self.count;
        crate::room::place("nodes of a wall's path", usize::from(at), NODES_MAX);
        self.nodes[usize::from(at)] = Node { tile, ..EMPTY_NODE };
        self.count += 1;
        assert!(usize::from(self.count) <= NODES_MAX);
        at
    }

    fn insert_before(&mut self, at: u16, before: u16) {
        assert!(at != NIL && before != NIL, "two nodes of the pool");
        assert!(at != before, "a node goes before another");
        let prev = self.node(before).prev;
        self.node(at).next = before;
        self.node(at).prev = prev;
        self.node(before).prev = at;
        if prev == NIL {
            self.sorted.0 = at;
        } else {
            self.node(prev).next = at;
        }
        assert_eq!(self.node(before).prev, at);
    }

    fn first_not_below(&mut self, total: u32) -> Option<u16> {
        let mut at = self.sorted.0;
        for _ in 0..NODES_MAX {
            if at == NIL {
                assert!(self.sorted.1 == NIL || total > self.node(self.sorted.1).total);
                return None;
            }
            if total <= self.node(at).total {
                return Some(at);
            }
            at = self.node(at).next;
        }
        unreachable!("a list of the search's nodes")
    }

    fn push_bucket(&mut self, at: u16) {
        let slot = bucket(self.node(at).tile);
        let head = self.buckets[slot];
        if head != NIL {
            self.node(head).prev = at;
        }
        self.node(at).next = head;
        self.node(at).prev = NIL;
        self.buckets[slot] = at;
        assert_eq!(self.buckets[slot], at);
    }

    /// `FUN_0041f876`: into the sorted part when its tail costs as much or more, before the
    /// first that does; else at the head of its bucket.
    fn add_open(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let total = self.node(at).total;
        let tail = self.sorted.1;
        let placed = tail != NIL && total <= self.node(tail).total;
        if placed {
            let before = self.first_not_below(total).expect("the tail costs as much");
            self.insert_before(at, before);
        } else {
            self.push_bucket(at);
        }
        self.node(at).state = OPEN;
        assert!(!placed || self.sorted.0 != NIL);
    }

    /// `FUN_00420385`: into the sorted part before the first costing as much or more, else at
    /// its end.
    fn insert_sorted(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let total = self.node(at).total;
        if self.sorted.0 == NIL {
            self.sorted = (at, at);
            let node = self.node(at);
            (node.prev, node.next) = (NIL, NIL);
            return;
        }
        match self.first_not_below(total) {
            Some(before) => self.insert_before(at, before),
            None => {
                let tail = self.sorted.1;
                self.node(tail).next = at;
                let node = self.node(at);
                (node.prev, node.next) = (tail, NIL);
                self.sorted.1 = at;
            }
        }
        assert!(self.sorted.1 != NIL);
    }

    fn unlink_bucket(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        if prev == NIL {
            let slot = bucket(self.node(at).tile);
            assert_eq!(self.buckets[slot], at, "the bucket's head");
            self.buckets[slot] = next;
        } else {
            self.node(prev).next = next;
        }
        if next != NIL {
            self.node(next).prev = prev;
        }
        let node = self.node(at);
        (node.prev, node.next) = (NIL, NIL);
    }

    /// Unlinks open node `at` from the sorted part or its bucket.
    fn unlink_open(&mut self, at: u16) {
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        if prev == NIL {
            let slot = bucket(self.node(at).tile);
            if self.buckets[slot] == at {
                self.buckets[slot] = next;
            } else if self.sorted.0 == at {
                self.sorted.0 = next;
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
        if self.sorted.1 == at {
            self.sorted.1 = prev;
        }
        let node = self.node(at);
        (node.prev, node.next, node.state) = (NIL, NIL, 0);
        assert!(self.sorted.0 != at && self.sorted.1 != at, "out of the sorted part");
        assert!(self.buckets.iter().all(|b| *b != at), "out of the buckets");
    }

    /// `FUN_00420030`: the sorted part's head; empty, the fifteen cheapest of the buckets
    /// (scanned from the last, each head to tail) are moved in first, the last gathered first.
    fn remove_best(&mut self) -> Option<u16> {
        if self.sorted.0 == NIL {
            self.refill();
        }
        let at = self.sorted.0;
        if at == NIL {
            return None;
        }
        let next = self.node(at).next;
        self.sorted.0 = next;
        if next == NIL {
            self.sorted.1 = NIL;
        } else {
            self.node(next).prev = NIL;
        }
        let node = self.node(at);
        (node.prev, node.next, node.state) = (NIL, NIL, 0);
        assert!(self.sorted.0 != at, "taken off the head");
        assert!(self.sorted.0 != NIL || self.sorted.1 == NIL, "no tail without a head");
        Some(at)
    }

    fn refill(&mut self) {
        let mut picked = [NIL; REFILL];
        let (mut count, mut worst) = (0usize, 0usize);
        for slot in (0..BUCKETS).rev() {
            let mut at = self.buckets[slot];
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

    /// `FUN_0041fc4e`: an open node whose total changed, taken out and put back as
    /// [`Lists::add_open`] would but only into a sorted part that has a head.
    fn update_open(&mut self, at: u16) {
        assert!(at != NIL, "a node of the pool");
        self.unlink_open(at);
        let total = self.node(at).total;
        let tail = self.sorted.1;
        if self.sorted.0 != NIL && tail != NIL && total <= self.node(tail).total {
            let before = self.first_not_below(total).expect("the tail costs as much");
            self.insert_before(at, before);
        } else {
            self.push_bucket(at);
        }
        self.node(at).state = OPEN;
        assert_eq!(self.node(at).state, OPEN);
    }

    /// `FUN_0041a092`: at the head of the closed list.
    fn add_closed(&mut self, at: u16) {
        let head = self.closed;
        if head != NIL {
            self.node(head).prev = at;
        }
        let node = self.node(at);
        (node.next, node.prev, node.state) = (head, NIL, CLOSED);
        self.closed = at;
        assert_eq!(self.closed, at);
    }

    /// `FUN_0041a0cc`.
    fn remove_closed(&mut self, at: u16) {
        let (prev, next) = (self.node(at).prev, self.node(at).next);
        if prev == NIL {
            self.closed = next;
        } else {
            self.node(prev).next = next;
        }
        if next != NIL {
            self.node(next).prev = prev;
        }
        let node = self.node(at);
        (node.prev, node.next, node.state) = (NIL, NIL, 0);
        assert!(self.closed != at, "off the closed list's head");
        assert!(self.nodes[usize::from(at)].state == 0, "on no list");
    }

    /// The open nodes in the order `FUN_0041fe7e` walks them: the sorted part from its head,
    /// then the buckets from the last, each head to tail.
    fn nearest_open(&mut self, goal: (i32, i32)) -> Option<u16> {
        let mut best: Option<(u16, u32)> = None;
        let mut consider = |lists: &mut Lists, at: u16| {
            let distance = manhattan(lists.node(at).tile, goal);
            if best.is_none_or(|(_, d)| distance < d) {
                best = Some((at, distance));
            }
        };
        let mut at = self.sorted.0;
        for _ in 0..NODES_MAX {
            if at == NIL {
                break;
            }
            consider(self, at);
            at = self.node(at).next;
        }
        for slot in (0..BUCKETS).rev() {
            let mut at = self.buckets[slot];
            for _ in 0..NODES_MAX {
                if at == NIL {
                    break;
                }
                consider(self, at);
                at = self.node(at).next;
            }
        }
        let found = best.map(|(at, _)| at);
        if let Some(at) = found {
            self.unlink_open(at);
        }
        assert!(found.is_none_or(|at| self.nodes[usize::from(at)].state == 0), "taken out");
        found
    }

    /// The closed node nearest the goal, from the list's head (`FUN_0041fd53`).
    fn nearest_closed(&mut self, goal: (i32, i32)) -> Option<u16> {
        let mut best: Option<(u16, u32)> = None;
        let mut at = self.closed;
        for _ in 0..NODES_MAX {
            if at == NIL {
                break;
            }
            let distance = manhattan(self.node(at).tile, goal);
            if best.is_none_or(|(_, d)| distance < d) {
                best = Some((at, distance));
            }
            at = self.node(at).next;
        }
        let found = best.map(|(at, _)| at);
        if let Some(at) = found {
            self.remove_closed(at);
        }
        assert!(found.is_none_or(|at| self.nodes[usize::from(at)].state == 0), "taken out");
        found
    }

    fn open_empty(&self) -> bool {
        let empty = self.sorted.0 == NIL && self.buckets.iter().all(|b| *b == NIL);
        assert!(!empty || self.sorted.1 == NIL, "no tail without a head");
        empty
    }
}

fn manhattan(a: (i32, i32), b: (i32, i32)) -> u32 {
    let distance = a.0.abs_diff(b.0) + a.1.abs_diff(b.1);
    assert!(distance < 1 << 20, "tiles of a map");
    assert!(distance != 0 || a == b, "zero only on the same tile");
    distance
}

/// A bounded search's ends, box (`min_x, min_y, max_x, max_y`, inclusive) and cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounded {
    pub start: (i32, i32),
    pub goal: (i32, i32),
    pub bounds: (i32, i32, i32, i32),
    pub cap: u32,
}

/// The box `FindBoundedPath_004a189c` gives a search from `start` to `goal` with tile cap
/// `cap`: the two's span, or, when they share a row or a column, `cap + 1` tiles round the start
/// each way, the low sides held at 0 and the high at the grid's last tile.
pub fn bounded_box(
    start: (i32, i32),
    goal: (i32, i32),
    cap: u32,
    side: u32,
) -> (i32, i32, i32, i32) {
    let (min_x, max_x) = (start.0.min(goal.0), start.0.max(goal.0));
    let (min_y, max_y) = (start.1.min(goal.1), start.1.max(goal.1));
    let reach = i32::try_from(cap.min(200)).expect("small") + 1;
    let last = i32::try_from(side).expect("a map's side") - 1;
    let bounds = if min_x == max_x || min_y == max_y {
        let low = |v: i32| if v - reach < 1 { 0 } else { v - reach };
        (low(start.0), low(start.1), (start.0 + reach).min(last), (start.1 + reach).min(last))
    } else {
        (min_x, min_y, max_x, max_y)
    };
    assert!(bounds.0 <= bounds.2 && bounds.1 <= bounds.3, "a box");
    bounds
}

/// Runs `search` to its end (`FUN_004a50b4`, `FUN_004a5936`, `FUN_004a59c4` and the bounded
/// goal's `SearchDone` 00412274 and fallback `FUN_004a60ca`) with `open` the passability inside
/// the box (`FUN_00412eb3`), and writes its path into `out`, the end reached first, the start
/// last (`FUN_00412407`). Returns the tiles written.
pub fn bounded_path(
    search: Bounded,
    open: &dyn Fn((i32, i32)) -> bool,
    out: &mut [(i32, i32); PATH_MAX],
) -> usize {
    let (min_x, min_y, max_x, max_y) = search.bounds;
    let inside = |(x, y): (i32, i32)| (min_x..=max_x).contains(&x) && (min_y..=max_y).contains(&y);
    let passable = |tile: (i32, i32)| inside(tile) && open(tile);
    let mut lists = Lists::new();
    let seed = lists.alloc(search.start);
    let guess = manhattan(search.start, search.goal) * 10;
    (lists.node(seed).estimate, lists.node(seed).total) = (guess, guess);
    lists.add_open(seed);
    let mut pops = 1u32;
    let mut current = lists.remove_best();
    for _ in 0..=search.cap {
        if is_goal(&mut lists, current, search.goal, &passable) {
            break;
        }
        let at = current.expect("not done, so a node");
        expand(&mut lists, at, search.goal, &passable);
        lists.add_closed(at);
        if search.cap <= pops {
            current = None;
            break;
        }
        pops += 1;
        current = lists.remove_best();
    }
    let final_node = finish(&mut lists, (current, pops), search, &passable);
    let mut count = 0usize;
    let mut at = final_node;
    while at != NIL {
        crate::room::push("tiles of a wall's path", &mut out[..], &mut count, lists.node(at).tile);
        at = lists.node(at).parent;
    }
    assert!(count >= 1, "a path holds its end");
    assert!(out[count - 1] == search.start || count == 1, "a path from the start");
    count
}

/// `FUN_0041230d`: no node, the goal tile, or a tile beside an impassable goal (diagonally
/// only when the two tiles of the corner rule's test are open).
fn is_goal(
    lists: &mut Lists,
    at: Option<u16>,
    goal: (i32, i32),
    passable: &dyn Fn((i32, i32)) -> bool,
) -> bool {
    let Some(at) = at else { return true };
    let tile = lists.node(at).tile;
    let (dx, dy) = (tile.0 - goal.0, tile.1 - goal.1);
    if dx.abs() > 1 || dy.abs() > 1 {
        return false;
    }
    if tile == goal {
        return true;
    }
    if passable(goal) {
        return false;
    }
    // The corner rule's test as the code makes it: the tile one further from the goal than
    // this one, and the goal (0041239b..004123e4).
    let diagonal = dx.abs() == 1 && dy.abs() == 1;
    let ends =
        !diagonal || (passable((tile.0 + dx, tile.1 + dy)) && passable((tile.0 - dx, tile.1 - dy)));
    assert!(tile != goal);
    assert!(dx != 0 || dy != 0, "beside the goal");
    ends
}

/// Relaxes every open neighbour of node `at` in the original's order, the corner rule on.
fn expand(lists: &mut Lists, at: u16, goal: (i32, i32), passable: &dyn Fn((i32, i32)) -> bool) {
    let node = *lists.node(at);
    let parent = if node.parent == NIL { (0, 0) } else { lists.node(node.parent).tile };
    let (x, y) = node.tile;
    let side = |(dx, dy): (i32, i32)| passable((x + dx, y + dy));
    let [north, west, east, south] = STRAIGHT.map(side);
    let try_step = |lists: &mut Lists, (dx, dy): (i32, i32), test: bool| {
        let to = (x + dx, y + dy);
        if to != parent && test && passable(to) {
            relax(lists, at, to, goal);
        }
    };
    for (offset, open) in STRAIGHT.iter().zip([north, west, east, south]) {
        if open {
            try_step(lists, *offset, true);
        }
    }
    try_step(lists, (-1, -1), north || west);
    try_step(lists, (1, -1), north || east);
    try_step(lists, (1, 1), east || south);
    try_step(lists, (-1, 1), south || west);
    assert!(lists.count >= 1);
    assert!(usize::from(lists.count) <= NODES_MAX, "a bounded search");
}

/// `FUN_004a61de`: the step from node `from` to `to`, at the Pather's 10 or 14.
fn relax(lists: &mut Lists, from: u16, to: (i32, i32), goal: (i32, i32)) {
    let parent = *lists.node(from);
    let step = if parent.tile.0 == to.0 || parent.tile.1 == to.1 { 10 } else { 14 };
    let cost = parent.cost + step;
    let open = lists.find(to, OPEN);
    if open.is_some_and(|o| cost >= lists.node(o).cost) {
        return;
    }
    // A closed node reached more cheaply is taken off the list and freed (`FUN_0041a0cc`,
    // `FUN_0041f863`); the free list gives it straight back for the new open node
    // (`FUN_0041fa30`), so the nodes that name it as their parent follow it.
    let mut freed = None;
    if let Some(closed) = lists.find(to, CLOSED) {
        if lists.node(closed).cost <= cost {
            return;
        }
        lists.remove_closed(closed);
        freed = Some(closed);
    }
    match open {
        None => {
            let at = freed.unwrap_or_else(|| lists.alloc(to));
            *lists.node(at) = Node { tile: to, ..EMPTY_NODE };
            let guess = manhattan(to, goal) * 10;
            let node = lists.node(at);
            (node.parent, node.cost, node.estimate, node.total) = (from, cost, guess, guess + cost);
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
    assert!(cost > parent.cost, "a step costs");
    assert!(step == 10 || step == 14, "the Pather's step costs");
}

/// The end of a search (`SearchDone` 00412274 and the done branch of `FUN_004a59c4`): a node
/// at the goal before the cap's pop is the end; otherwise (the cap reached, the open list dry,
/// or a goal tile closed) the node nearest the goal (`FUN_004a60ca` with partial paths allowed,
/// `FUN_004a63c7`), or, with none, a fresh node at the start.
fn finish(
    lists: &mut Lists,
    (current, pops): (Option<u16>, u32),
    search: Bounded,
    passable: &dyn Fn((i32, i32)) -> bool,
) -> u16 {
    let mut failed = match current {
        None => lists.open_empty(),
        Some(at) => !passable(lists.node(at).tile),
    };
    if !failed {
        failed = search.cap <= pops;
    }
    if !failed {
        return current.expect("a search that did not fail ends on a node");
    }
    if let Some(at) = current {
        lists.add_closed(at);
    }
    let open = lists.nearest_open(search.goal);
    let closed = lists.nearest_closed(search.goal);
    let best = match (open, closed) {
        (Some(o), Some(c)) => {
            if lists.node(c).total < lists.node(o).total {
                lists.add_open(o);
                Some(c)
            } else {
                lists.add_closed(c);
                Some(o)
            }
        }
        (o, c) => o.or(c),
    };
    let end = best.unwrap_or_else(|| {
        let fresh = lists.alloc(search.start);
        let node = lists.node(fresh);
        (node.cost, node.estimate, node.total) = (0, 1, 1);
        fresh
    });
    assert!(end != NIL);
    assert!(failed, "only a failed search falls back");
    end
}

impl World<'_> {
    /// Whether the Pather lets our building `building` (an index) pass tile `(x, y)`
    /// (`IsTilePassable` 004148e1 behind `FUN_00412eb3`'s map test): on the diamond, off its
    /// edge lines, shallow water (tile class 10) or a class the building's class passes, and
    /// each object listed on it a tree (`class+0x619`) or one that lets the building by (slot
    /// 18).
    pub(crate) fn pather_open(&self, building: u32, (x, y): (i32, i32)) -> bool {
        let (Ok(tx), Ok(ty)) = (u32::try_from(x), u32::try_from(y)) else { return false };
        let Some(tile) = self.map().tile(tx, ty) else { return false };
        if self.map().edge_line(tx, ty) {
            return false;
        }
        let mover = self.units()[crate::map::index(building)];
        let class = self.class_of(&mover);
        if tile.class != 10 && !class.passes[usize::from(tile.class)] {
            return false;
        }
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on((tx, ty), &mut listed);
        let lets = listed[..on].iter().all(|at| {
            let unit = self.units()[crate::map::index(*at)];
            self.class_of(&unit).resource_type == 3 || self.lets_by(*at, Some(&mover))
        });
        assert!(on <= listed.len(), "a bounded list");
        assert!(tx < self.map().side() && ty < self.map().side(), "a tile of the grid");
        lets
    }

    /// `FindLine`'s route (004985c9): `centres` (the request's, hostile end first) reversed, its
    /// ends our building's tile and the hostile unit's, each pair joined by a bounded path with
    /// the Pather from the farther to the nearer, the farther's tile dropped. Writes the route
    /// into `out` (at most its length, **[port]**) and returns its length.
    pub(crate) fn joined_route(
        &self,
        building: u32,
        (ours, theirs): ((i32, i32), (i32, i32)),
        centres: &[(u16, u16)],
        out: &mut [(i32, i32)],
    ) -> usize {
        let count = centres.len();
        if count == 0 {
            return 0;
        }
        let point = |at: usize| -> (i32, i32) {
            if at == count - 1 {
                return theirs;
            }
            if at == 0 {
                return ours;
            }
            let (x, y) = centres[count - 1 - at];
            (i32::from(x), i32::from(y))
        };
        let side = self.map().side();
        let mut length = 0usize;
        #[allow(clippy::large_stack_arrays, reason = "a bounded path's tiles, once a step")]
        let mut path = [(0i32, 0i32); PATH_MAX];
        let open = |tile: (i32, i32)| self.pather_open(building, tile);
        for at in 0..count - 1 {
            let (p, q) = (point(at), point(at + 1));
            let bounds = bounded_box(q, p, PATHER_CAP, side);
            // The box spans the points as they are; the search runs between them brought onto the
            // map (`SnapPointToMapTile_004a668a`): a hostile unit inside another is off it.
            let (q, p) = (self.on_the_map(q), self.on_the_map(p));
            let search = Bounded { start: q, goal: p, bounds, cap: PATHER_CAP };
            let tiles = bounded_path(search, &open, &mut path);
            // Appended whole, then the last (the start, `q`) popped.
            for tile in &path[..tiles - 1] {
                crate::room::push("tiles of a wall's route", &mut out[..], &mut length, *tile);
            }
        }
        assert!(length <= out.len(), "a bounded route");
        assert!(count >= 1, "a route of one point joins nothing");
        length
    }

    /// `tile` as a path request's end: the map's nearest tile when it is off the map.
    fn on_the_map(&self, tile: (i32, i32)) -> (i32, i32) {
        let at = (i64::from(tile.0), i64::from(tile.1));
        let found = crate::closest_tile::snapped(self.map(), at).map_or(tile, |(x, y)| {
            (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"))
        });
        let side = i32::try_from(self.map().side()).expect("a map's side");
        assert!(found == tile || (0..side).contains(&found.0), "a column");
        assert!(found == tile || (0..side).contains(&found.1), "a row");
        found
    }

    /// The route's water test (`FUN_004992da`): the sub-sector of the route's last centre (our
    /// end) is our building's or a neighbour of it, and no link between the two has a gate's
    /// sub-sector on either side. An empty route fails **[port: the original reads before the
    /// empty list]**.
    pub(crate) fn route_usable(&self, centres: &[(u16, u16)], building: (u32, u32)) -> bool {
        let Some(&(x, y)) = centres.last() else { return false };
        let end = self.sub_sector_at((u32::from(x), u32::from(y)));
        let ours = self.sub_sector_at(building);
        let (Some(a), Some(b)) = (self.graph.get(end), self.graph.get(ours)) else {
            return false;
        };
        if end != ours && !a.neighbours().contains(&ours) {
            return false;
        }
        let gate = crate::subsectors::kind::GATE;
        let kind = |serial: u16| self.graph.get(serial).map_or(0, |s| s.kind);
        let links = a.corners().iter().filter(|c| c.neighbour == ours);
        let gated = links.into_iter().any(|c| kind(c.sides.0) == gate || kind(c.sides.1) == gate);
        assert!(b.kind <= 16, "a kind of the table");
        assert!(end == ours || a.neighbours().contains(&ours), "neighbours here");
        !gated
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn path(search: Bounded, open: &dyn Fn((i32, i32)) -> bool) -> ([(i32, i32); PATH_MAX], usize) {
        let mut out = [(0, 0); PATH_MAX];
        let count = bounded_path(search, open, &mut out);
        (out, count)
    }

    /// The box `FindBoundedPath_004a189c` gives: the span of two points apart on both axes;
    /// 51 tiles round the start, held to the grid, when they share a row.
    #[test]
    fn the_box_is_the_span_or_the_square_round_the_start() {
        assert_eq!(bounded_box((10, 20), (14, 17), PATHER_CAP, 128), (10, 17, 14, 20));
        assert_eq!(bounded_box((10, 20), (14, 20), PATHER_CAP, 128), (0, 0, 61, 71));
        assert_eq!(bounded_box((100, 51), (100, 90), PATHER_CAP, 128), (49, 0, 127, 102));
    }

    /// A mine at no hit points still closes its tile to the Pather, as a simple object of unit
    /// class 1 does (006167c7: `+0x3c` at 0 lets by only another kind): the wall round it bends.
    /// A spent rock of unit class 0 lets the building by, and so does a tree (004148e1).
    #[test]
    fn a_spent_mine_closes_its_tile() {
        let mut fixture = crate::world::tests::Fixture::sized(32);
        for (class, kind, resource) in [(2usize, 1, 6), (3, 0, 0), (4, 1, 3)] {
            fixture.classes[class].unit_class = kind;
            fixture.classes[class].resource_type = resource;
            fixture.classes[class].blocks = true;
        }
        let mut world = fixture.world(7);
        let building = world.spawn(0, 1, 28.5, 34.5, None).unwrap();
        let building = world.index_of(building).unwrap();
        for (class, x) in [(2u16, 30.0f32), (3, 32.0), (4, 34.0)] {
            let id = world.spawn(0, class, x + 0.5, 30.5, None).unwrap();
            let at = world.index_of(id).unwrap();
            world.step();
            world.unit_mut(at).hit_points = 0;
        }
        assert!(!world.pather_open(building, (30, 30)), "the mine");
        assert!(world.pather_open(building, (32, 30)), "the rock");
        assert!(world.pather_open(building, (34, 30)), "the tree");
        assert!(world.pather_open(building, (30, 31)), "open ground");
    }

    /// On open ground a diagonal step (14 + 40 = 54) beats the straight ones (10 + 50): the
    /// path runs down the diagonal, listed from the goal back to the start.
    #[test]
    fn a_diagonal_path_on_open_ground() {
        let search = Bounded { start: (0, 0), goal: (3, 3), bounds: (0, 0, 3, 3), cap: 50 };
        let (out, count) = path(search, &|_| true);
        assert_eq!(out[..count], [(3, 3), (2, 2), (1, 1), (0, 0)]);
    }

    /// A row's ties: the straight path along it, each step's two diagonals left behind on the
    /// open list as the cheaper straight step pops first.
    #[test]
    fn a_straight_path_along_a_row() {
        let start = (5, 5);
        let bounds = bounded_box(start, (9, 5), 50, 64);
        let search = Bounded { start, goal: (9, 5), bounds, cap: 50 };
        let (out, count) = path(search, &|_| true);
        assert_eq!(out[..count], [(9, 5), (8, 5), (7, 5), (6, 5), (5, 5)]);
    }

    /// A goal that is not open (our building's tile) is reached beside it; a diagonal neighbour
    /// only when the tile beyond it and the goal pass the corner test, so here the straight one.
    #[test]
    fn an_impassable_goal_is_reached_beside_it() {
        let goal = (4, 0);
        let search = Bounded { start: (0, 0), goal, bounds: (0, 0, 4, 4), cap: 50 };
        let (out, count) = path(search, &|t| t != goal);
        assert_eq!(out[..count], [(3, 0), (2, 0), (1, 0), (0, 0)]);
    }

    /// Walled off, the search runs dry and ends on the node nearest the goal by Manhattan
    /// distance (`FUN_004a63c7`); with the cap reached the same.
    #[test]
    fn a_walled_goal_ends_on_the_nearest_tile() {
        let search = Bounded { start: (0, 0), goal: (5, 0), bounds: (0, 0, 5, 2), cap: 50 };
        let (out, count) = path(search, &|t| t.0 != 3);
        assert_eq!(out[0], (2, 0), "the nearest tile before the wall");
        assert_eq!(out[count - 1], (0, 0), "from the start");
        let capped = Bounded { cap: 2, ..search };
        let (out, count) = path(capped, &|_| true);
        assert_eq!(out[count - 1], (0, 0), "from the start");
        assert!(out[0].0 >= 1, "the nearest tile of the two expansions");
    }

    /// Whether the search may step from `from` by `(dx, dy)` on `open` inside the box: straight
    /// onto an open tile, or diagonally onto one when either straight tile beside the corner is
    /// open (`expand`'s corner rule, read from 004a59c4).
    fn legal(open: &dyn Fn((i32, i32)) -> bool, from: (i32, i32), (dx, dy): (i32, i32)) -> bool {
        let to = (from.0 + dx, from.1 + dy);
        if !open(to) {
            return false;
        }
        dx == 0 || dy == 0 || open((from.0 + dx, from.1)) || open((from.0, from.1 + dy))
    }

    /// Seeded walls on a 7 by 6 box (42 tiles, under the 50 pops, so no search stops at its
    /// cap): the path runs from the start, every step one tile away and legal under the corner
    /// rule, on open tiles in the box; it ends on the goal when a flood fill over the same
    /// moves reaches it, else on a reachable tile nearest the goal by Manhattan distance; and
    /// the same search twice gives the same path.
    #[test]
    fn seeded_walls_give_legal_paths_that_reach_what_can_be_reached() {
        for seed in 0..40u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 700);
            let bounds = (2, 3, 8, 8);
            let mut walls = [[false; 16]; 16];
            for row in &mut walls[3..=8] {
                for wall in &mut row[2..=8] {
                    *wall = rng.below(100) < 30;
                }
            }
            let start = (2 + rng.below(7) as i32, 3 + rng.below(6) as i32);
            let goal = (2 + rng.below(7) as i32, 3 + rng.below(6) as i32);
            walls[start.1 as usize][start.0 as usize] = false;
            walls[goal.1 as usize][goal.0 as usize] = false;
            let open = |t: (i32, i32)| {
                (bounds.0..=bounds.2).contains(&t.0)
                    && (bounds.1..=bounds.3).contains(&t.1)
                    && !walls[t.1 as usize][t.0 as usize]
            };
            let search = Bounded { start, goal, bounds, cap: 50 };
            let (out, count) = path(search, &open);
            let (again, again_count) = path(search, &open);
            assert_eq!(out[..count], again[..again_count], "seed {seed}: repeatable");
            assert_eq!(out[count - 1], start, "seed {seed}: from the start");
            for pair in out[..count].windows(2) {
                let (to, from) = (pair[0], pair[1]);
                let step = (to.0 - from.0, to.1 - from.1);
                assert!(step.0.abs() <= 1 && step.1.abs() <= 1 && step != (0, 0), "seed {seed}");
                assert!(legal(&open, from, step), "seed {seed}: {from:?} to {to:?}");
            }
            let mut reached = std::collections::BTreeSet::new();
            let mut stack = std::vec![start];
            reached.insert(start);
            while let Some(from) = stack.pop() {
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        let to = (from.0 + dx, from.1 + dy);
                        if (dx, dy) != (0, 0) && legal(&open, from, (dx, dy)) && reached.insert(to)
                        {
                            stack.push(to);
                        }
                    }
                }
            }
            let nearest = reached.iter().map(|t| manhattan(*t, goal)).min().unwrap();
            assert!(reached.contains(&out[0]), "seed {seed}: ends on a reachable tile");
            assert_eq!(manhattan(out[0], goal), nearest, "seed {seed}: nearest the goal");
            assert_eq!(reached.contains(&goal), out[0] == goal, "seed {seed}: the goal reached");
        }
    }
}
