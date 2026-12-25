//! The path manager (`EEPathManager`, `notes/movement.md` 2.5): a unit's path request, the
//! queue of unfinished tile searches run a slice at a time, the per-tick budget, delivery, and
//! the history of recent requests.
//!
//! A request (`RequestUnitPath_004a1aff`) first runs a small search to completion in a box
//! around the unit (`BoundedLocalPathSearch_004a24e1`) and gives the unit that path at once;
//! when it reaches the goal, that is all. Otherwise a full search from where the small one ended
//! runs its first slice of 15 expansions, and if unfinished joins the back of the queue. Each
//! tick, before the units move (`EEPhysics::Update` 00546c63), the queue's front search runs
//! a slice, its slice cap growing by one up to 32 each turn, until 32 expansions are spent
//! (`ProcessPathQueue_004a3f1a`); a finished one is delivered then, ticks after the request
//! (`InstallDeliveredPath_004a2b29`): appended to the
//! waypoints left when short, or else searched again from where the unit has got to as far as
//! its tenth tile and joined (`RunBoundedPath`, `JoinPaths`). A unit that runs out of
//! waypoints while its search waits finishes it at once
//! (`EEComplexUnit::FinishPendingPathRequest` 005eb119). Every ten seconds the requests a unit
//! repeats are counted, and every thirty a unit that kept asking for one goal has its requests
//! dropped.
//!
//! A request PrepareToMove makes for a goal not yet routed asks the sub-sector graph first
//! (`crate::routes`); each tick the graph queue runs before the tile queue, and the graph's
//! upkeep after them (`crate::subsectors`).

use crate::units::Unit;
use crate::world::World;
use rts_engine::path::{self, Outcome, Progress, Search, Sliced};

/// Requests waiting at once. The original's queue is a `std::deque` with no limit
/// (`RequestUnitPath_004a1aff` and `ProcessPathQueue_004a3f1a` push onto its back,
/// `FUN_00402314`), but a unit has one request at most: each request first drops the unit's
/// waiting one (`RemoveUnitRequests_004a35aa`), and so does its death
/// (`EEComplexUnit::Kill` 005ed43f). So the queue never holds more than the units alive
/// at once, many times fewer than this; past it the game stops.
pub const REQUESTS_MAX: usize = 1 << 16;
/// Requests remembered at once. The original's history is a deque with no limit (`AddHistory`
/// 004a0b53), which the ten-second scan empties, so it holds the requests of ten
/// seconds and a tick at most, 201 ticks. Only a computer player's units are remembered,
/// and only their full path requests: `cargo battle`'s 1,200 units at war peak at 755 in its
/// first 30 seconds. This holds 87 times that, 326 requests every tick for all 201 ticks; past
/// it the oldest is forgotten (port-only, never reached).
pub const HISTORY_MAX: usize = 1 << 16;
/// [`Manager::queued`] for a slot with no request waiting.
const NOT_QUEUED: u32 = u32::MAX;
const _: () = assert!(REQUESTS_MAX.is_power_of_two(), "a ring indexed by a mask");
/// Expansions the queue may spend in a tick (`0x20`).
const TICK_BUDGET: u32 = 32;
/// A queued search's first slice (`0xf`), and the cap its slices grow to (`0x20`).
const FIRST_SLICE: u32 = 15;
const SLICE_MAX: u32 = 32;
/// The bounded search's radius from the queue's length alone (`BoundedLocalPathSearch_004a24e1`,
/// 004a25ce): the length plus 4 up to ten searches waiting, 14 then, and 11 past ten.
const RADIUS_QUEUE_MAX: u32 = 10;
const RADIUS_CROWDED: u32 = 11;

/// The part of the bounded search's radius that the `waiting` tile searches give.
fn queue_radius(waiting: u32) -> u32 {
    let radius = if waiting > RADIUS_QUEUE_MAX { RADIUS_CROWDED } else { waiting + 4 };
    assert!(radius >= 4, "the box always has room to search");
    assert!(radius <= RADIUS_QUEUE_MAX + 4, "a small box");
    radius
}
/// The duplicate scan's period and how far back it counts (`0x157c` ms), and the sweep's period.
const SCAN_MILLISECONDS: u32 = 10_000;
const HISTORY_MILLISECONDS: u32 = 5_500;

/// How far a request's time may fall below the one before it: none but in a game loaded past
/// 2^24 ms, whose whole-millisecond clock a file rebuilds from the `f32` sum alone, so it may
/// start below the clock the newest requests were stamped with by less than the `f32`'s spacing
/// there (`rts_engine::time::Clock::at`; `Manager::newer_from`).
fn slack(entry: Entry) -> u32 {
    let spacing = entry.milliseconds >> 23;
    assert!(spacing < 1 << 9, "a clock under 2^32 ms");
    let slack = spacing + 1;
    assert!(slack > spacing, "at least a millisecond");
    slack
}
const SWEEP_MILLISECONDS: u32 = 30_000;
/// How far back a graph search looks for the same request (`ComputeGraphSearchCap_004a0ce8`).
const GRAPH_HISTORY_MILLISECONDS: u32 = 4_000;
/// The tiles a path has at most **[port]**: the original keeps every one (`PushPathWaypoints`
/// 005ee4e6 pushes them on a deque), so one more stops the game. The most a search has given is
/// 369, in eighty recorded games and four of one to three hours with eight players.
pub(crate) const PATH_TILES: usize = 2048;
const _: () = assert!(PATH_TILES > crate::units::WAYPOINTS_MAX + REPLAN_TILES as usize);
/// The delivery's re-plan (`InstallDeliveredPath_004a2b29`): it searches again to the tenth
/// tile of a path (or its last, when shorter), within 26 tiles of the unit, 50 expansions at
/// most (`RunBoundedPath`, `+0xa4 = 0x32`); paths under five tiles whose unit stands beside
/// its next waypoint are appended without it.
const REPLAN_TILES: u32 = 10;
const REPLAN_BOX: u32 = 26;
const REPLAN_CAP: u32 = 50;
const REPLAN_LENGTH_MIN: u32 = 5;
/// A straight step's cost, which `EEAIBPGModifierEnemyIsAttackableByUnit` charges for any step.
const STRAIGHT_STEP: u32 = 10;
/// Repeated (unit, goal) requests the ten-second scan has counted that the thirty-second sweep
/// keeps at once: the original's map has no limit, but each pair was asked twice in a scan's
/// window of the history, so three scans add no more than the history holds, and past this a
/// new pair is dropped (port-only, never reached). Then the count past which the sweep gives
/// up on a unit's requests (`EveryThirtySeconds_004a3e19`: more than 7).
pub const REPEATS_MAX: usize = HISTORY_MAX;
const REPEATS_GIVE_UP: u32 = 7;

/// A finished slice: how it ended, where, the path start first (its first `length` tiles of
/// `total`), and its expansions.
struct Found {
    outcome: Outcome,
    end: (u32, u32),
    tiles: [(u32, u32); PATH_TILES],
    length: u32,
    total: u32,
    expansions: u32,
    /// The bounded goal's `+0x2d` (`rts_engine::path::Progress::Done`).
    settled: bool,
}

impl Found {
    fn tiles(&self) -> &[(u32, u32)] {
        let tiles = &self.tiles[..crate::map::index(self.length)];
        assert!(self.length >= 1 && self.length <= self.total, "a path holds its start");
        assert!(tiles.len() <= PATH_TILES);
        tiles
    }
}

/// A path being put together for a unit, start first.
#[derive(Clone, Copy)]
struct Route {
    tiles: [(u32, u32); PATH_TILES],
    length: u32,
}

impl Route {
    fn new() -> Route {
        Route { tiles: [(0, 0); PATH_TILES], length: 0 }
    }

    /// Adds `tile` at the end.
    fn push(&mut self, tile: (u32, u32)) {
        let at = crate::map::index(self.length);
        assert!(at < PATH_TILES, "a path is full: {at} tiles, {PATH_TILES} fit");
        self.tiles[at] = tile;
        self.length += 1;
        assert!(self.length > 0, "a tile more");
    }

    fn tiles(&self) -> &[(u32, u32)] {
        let tiles = &self.tiles[..crate::map::index(self.length)];
        assert!(tiles.len() <= PATH_TILES);
        tiles
    }
}

/// `EEPathManager::MergeWaypoints` 004a2034: joins a local path onto the waypoints a unit has
/// left. `path` holds `length` tiles, start first; `waypoints` the unit's waypoints left,
/// nearest first. From the farthest waypoint toward the nearest, those whose tile is not on the
/// path are gathered, until one is; then the gathered ones follow the path's end, the one
/// beside the meeting point first. When no waypoint lies on the path, it is left alone.
/// Returns the path's new length; past `path.len()` tiles the rest are dropped (port-only).
/// `points` holds the point of each of the path's tiles, and `ahead` of each waypoint: a
/// waypoint joined brings its own point, its height with it (12 bytes copied, 004a21f7).
/// Its only caller is `EEUnitClass::RepathAroundObstacle`'s local merge (006225e7,
/// `crate::behavior::repath`). The order is the code's **[sure, read 2026-12-03]**: the
/// waypoints are read by index through `FUN_005f193f` (the deque's start `+0xc` plus the
/// index, so index 0 is the front, the next waypoint), from the count less one down; each one
/// on no path tile (floored coordinates compared) is pushed on a local vector (`FUN_00412aca`)
/// until one is on the path; then that vector is walked from its back, pushing each onto the
/// path's own vector (`ecx = esi`, 004a21f7), so the waypoint after the meeting point comes
/// first and the farthest last.
pub fn merge_waypoints(
    (path, points): (&mut [(u32, u32)], &mut [[f32; 3]]),
    length: u32,
    (waypoints, ahead): (&[(u16, u16)], &[[f32; 3]]),
) -> u32 {
    let mut length = crate::map::index(length);
    assert_eq!((path.len(), waypoints.len()), (points.len(), ahead.len()), "a point each");
    assert!(length <= path.len(), "a path within its storage");
    let on_path = |tile: (u16, u16)| {
        let tile = (u32::from(tile.0), u32::from(tile.1));
        path[..length].iter().rev().any(|t| *t == tile)
    };
    let Some(meet) = waypoints.iter().rposition(|w| on_path(*w)) else {
        return u32::try_from(length).expect("small");
    };
    for ((x, y), point) in waypoints[meet + 1..].iter().zip(&ahead[meet + 1..]) {
        assert!(length < path.len(), "a path is full: {length} tiles, {} fit", path.len());
        (path[length], points[length]) = ((u32::from(*x), u32::from(*y)), *point);
        length += 1;
    }
    assert!(meet < waypoints.len(), "a waypoint on the path");
    u32::try_from(length).expect("small")
}

/// The centre of `tile` at height 0, the point a search gives it.
#[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
fn tile_centre((x, y): (u32, u32)) -> [f32; 3] {
    let point = [x as f32 + 0.5, y as f32 + 0.5, 0.0];
    assert!(x < 1 << 16 && y < 1 << 16, "a tile of the map");
    assert!(point[0] > 0.0 && point[1] > 0.0, "a centre");
    point
}

/// How many times the ten-second scans found a unit asking for one goal more than once
/// (`EEPathManager` `+0x40`, a map of unit to goal to count).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Repeat {
    pub unit: u32,
    pub goal: (u16, u16),
    pub count: u32,
}

/// A queued tile search (`EEPathManagerNode`): whose it is, its slice cap, the turns it has
/// had (`+0x30`) and the search itself, which holds its goal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub unit: u32,
    /// The unit's slot in the unit table when it asked, for [`Manager::queued`] (the port's:
    /// a unit keeps its slot while its id lives).
    pub slot: u32,
    pub slice_cap: u32,
    pub turns: u32,
    pub search: Sliced,
}

/// The waiting requests, front first: the ring's two runs.
#[derive(Clone, Copy, Debug)]
pub struct Waiting<'m> {
    front: &'m [Request],
    back: &'m [Request],
}

impl<'m> Waiting<'m> {
    pub fn len(&self) -> usize {
        self.front.len() + self.back.len()
    }

    pub fn is_empty(&self) -> bool {
        self.front.is_empty() && self.back.is_empty()
    }

    /// The requests in order, front first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &'m Request> + 'm {
        self.front.iter().chain(self.back.iter())
    }

    /// The request `at` places from the front.
    pub fn get(&self, at: usize) -> Option<&'m Request> {
        let front = self.front.len();
        if at < front { self.front.get(at) } else { self.back.get(at - front) }
    }
}

impl PartialEq for Waiting<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

/// One remembered request (`AddHistory` 004a0b53): the unit, its goal, and the game time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub unit: u32,
    pub goal: (u16, u16),
    pub milliseconds: u32,
}

/// The path manager's state: the queue (`+0x5c..+0x6c`), the history (`+0x48..+0x58`, newest
/// first), the two periodic timers (`+0xc0`, `+0xc4`) and the parked tiles in use.
#[derive(Debug)]
pub struct Manager {
    /// A ring: the front is at `head`, the rest follow it round.
    queue: [Request; REQUESTS_MAX],
    head: u32,
    length: u32,
    /// For each unit slot, the id of the unit whose request waits from it, or [`NOT_QUEUED`]:
    /// an index that answers `IsUnitPathQueued` without walking the queue. Derived from the
    /// queue, neither saved nor hashed.
    queued: [u32; crate::units::UNIT_COUNT_MAX as usize],
    /// Oldest first, in time order: a request is added at the end.
    history: [Entry; HISTORY_MAX],
    history_length: u32,
    /// The ten-second scan's pairs: scratch, neither saved nor hashed.
    window: [Repeat; HISTORY_MAX],
    /// The units a load found waiting for a search, and their goals, in the order saved, which
    /// ask again from the last: scratch, filled by the loaders, neither saved nor hashed.
    pub(crate) loaded: [(u32, (u16, u16)); REQUESTS_MAX],
    pub(crate) scan_at: u32,
    pub(crate) sweep_at: u32,
    parked_used: u32,
    /// The repeated requests, ordered by unit then goal, as the original's maps iterate.
    repeats: [Repeat; REPEATS_MAX],
    repeats_length: u32,
    /// The units this tick's sweep handed to their players (slot 43), in the order handed:
    /// the computer players take them in the same tick (`crate::computer`), so it is neither
    /// saved nor hashed.
    handed: [u32; HANDED_MAX],
    handed_length: u32,
    /// The full search's cap PrepareToMove asks for in place of `FUN_004a0e2f`'s
    /// (`RequestUnitPath_004a1aff`'s `param_5`, 15 for a group move's goal on its first
    /// request: [`GROUP_FIRST_CAP`]); set only while that one request runs, so neither saved
    /// nor hashed.
    pub(crate) fixed_cap: Option<u32>,
    /// Set while `FindLocalPath_004a1e11` runs its search (`World::find_local_path`), whose goal
    /// has `+0xa2` set; neither saved nor hashed.
    local: bool,
    /// The next slice's bounded goal modifier that moves its goal, by the square of the range
    /// (`EEAIBPGModifierEnemyIsAttackableByUnit`, [`World::bounded_reach_end`]).
    reach: Option<f32>,
    /// The modifier the next slice's search was asked with ([`Asked`]); set only while that one
    /// search runs, so neither saved nor hashed.
    pub(crate) asked: Asked,
    /// The searching unit's avoided tiles, sorted (`Unit::avoid`, `crate::behavior::repath`),
    /// expanded for each slice: scratch, neither saved nor hashed.
    avoided: [(u16, u16); AVOID_TILES_MAX],
}

/// The goal modifier a bounded search is asked with, where it is not the one its unit's class
/// gives it. `FindBoundedPath_004a189c` makes the sea modifier for mode 2 alone (004a1932), and
/// `PathTileDistanceToPoint_00635924` asks with mode 11 for any class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The unit's own: the sea's for a class that enters deep water, else none.
    #[default]
    Own,
    /// None, whatever the class: the default prices (004125dd), which take the goal's tile
    /// whoever rests on it, and the default passability (0041d36a), which asks no water mode.
    Nothing,
    /// `EEAIBPGModifierWallsDoNotBlock`: walls let the unit by, and a step costs 10 or 14.
    Walls,
}

/// The full search's cap on a group move goal's first path request: PrepareToMove (006222a8)
/// pushes 15 when the location goal's path mode (`+0x34`) is 1, and RequestUnitPath hands a
/// cap above 0 to the tile machine (slot `0x24`) as it is.
pub const GROUP_FIRST_CAP: u32 = 15;

/// Units one sweep hands to their players: each a unit of the repeats.
const HANDED_MAX: usize = REPEATS_MAX;
/// The local search's box, each way from its start, and its expansions (`FindLocalPath_004a1e11`
/// from RepathAroundObstacle with 0x32).
const LOCAL_REACH: u32 = 50;
use crate::behavior::repath::AVOID_TILES_MAX;

impl Default for Manager {
    #[allow(clippy::large_stack_arrays, reason = "built once, with the world's tables")]
    fn default() -> Manager {
        Manager {
            queue: [Request::default(); REQUESTS_MAX],
            head: 0,
            length: 0,
            queued: [NOT_QUEUED; crate::units::UNIT_COUNT_MAX as usize],
            history: [Entry::default(); HISTORY_MAX],
            history_length: 0,
            window: [Repeat::default(); HISTORY_MAX],
            loaded: [(0, (0, 0)); REQUESTS_MAX],
            scan_at: 0,
            sweep_at: 0,
            parked_used: 0,
            repeats: [Repeat::default(); REPEATS_MAX],
            repeats_length: 0,
            handed: [0; HANDED_MAX],
            handed_length: 0,
            fixed_cap: None,
            local: false,
            reach: None,
            asked: Asked::Own,
            avoided: [(0, 0); AVOID_TILES_MAX],
        }
    }
}

impl Manager {
    /// What decides later play (`crate::world::fields`): the queue, history, repeats and handed
    /// units up to their lengths, the timers, the parked tiles in use and the marks one request
    /// or slice sets for itself. What lies past a length is left from earlier entries and never
    /// read; the index of the queued units follows from the queue, and the rest is scratch.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Manager {
            queue: _,
            head: _,
            length: _,
            queued: _,
            history: _,
            history_length: _,
            window: _,
            loaded: _,
            scan_at,
            sweep_at,
            parked_used,
            repeats: _,
            repeats_length: _,
            handed: _,
            handed_length: _,
            fixed_cap,
            local,
            reach,
            asked,
            avoided: _,
        } = self;
        let lists = (self.queue(), self.history(), self.repeats(), self.handed());
        assert_eq!(lists.0.len(), crate::map::index(self.length), "the whole queue");
        assert!(lists.3.len() <= HANDED_MAX, "a bounded list");
        (lists, (scan_at, sweep_at, parked_used), (fixed_cap, local, reach, asked))
    }

    /// The parked tiles the waiting searches hold.
    pub(crate) fn parked_used(&self) -> u32 {
        assert!(crate::map::index(self.length) <= REQUESTS_MAX, "a bounded queue");
        self.parked_used
    }

    /// The queued requests, front first.
    pub fn queue(&self) -> Waiting<'_> {
        let (head, length) = (crate::map::index(self.head), crate::map::index(self.length));
        assert!(head < REQUESTS_MAX && length <= REQUESTS_MAX, "a ring within its storage");
        let end = head + length;
        let waiting = if end <= REQUESTS_MAX {
            Waiting { front: &self.queue[head..end], back: &[] }
        } else {
            Waiting { front: &self.queue[head..], back: &self.queue[..end - REQUESTS_MAX] }
        };
        assert_eq!(waiting.len(), length, "every request once");
        waiting
    }

    /// Where the request `at` places from the front lies in the ring.
    fn place(&self, at: usize) -> usize {
        assert!(at < crate::map::index(self.length), "a queued request");
        (crate::map::index(self.head) + at) & (REQUESTS_MAX - 1)
    }

    /// The remembered requests, oldest first (the original's deque holds them newest first).
    pub fn history(&self) -> &[Entry] {
        let history = &self.history[..crate::map::index(self.history_length)];
        assert!(history.len() <= HISTORY_MAX);
        let (first, last) = (history.first(), history.last());
        assert!(first.zip(last).is_none_or(|(f, l)| f.milliseconds <= l.milliseconds + slack(*l)));
        history
    }

    /// The unit's queued request's place in the queue, from the front (`FindPath_004a1db8`).
    fn find(&self, unit: u32) -> Option<usize> {
        let found = self.queue().iter().position(|r| r.unit == unit);
        assert!(found.is_none_or(|at| at < crate::map::index(self.length)), "a place in it");
        assert!(found.is_none_or(|at| self.queue[self.place(at)].unit == unit), "its own");
        found
    }

    /// Whether unit `id`, in slot `slot` while it lives, has a request waiting, from the index.
    fn queued_at(&self, slot: u32, id: u32) -> bool {
        assert_ne!(id, NOT_QUEUED, "an id the index can hold");
        self.queued[crate::map::index(slot)] == id
    }

    /// With no search waiting, no tile is parked: the next search parks from the start. Where
    /// tiles park changes no search, but a save restores none, so play keeps none either.
    fn release_parked_when_idle(&mut self) {
        if self.length == 0 {
            self.parked_used = 0;
        }
        assert!(self.length > 0 || self.parked_used == 0);
    }

    /// Takes the request `at` places from the front out of the queue, the rest keeping their
    /// order: the front by moving the head, any other by closing the gap behind it.
    fn take(&mut self, at: usize) -> Request {
        let length = crate::map::index(self.length);
        assert!(at < length, "a queued request");
        let taken = self.queue[self.place(at)];
        if at == 0 {
            let head = (crate::map::index(self.head) + 1) & (REQUESTS_MAX - 1);
            self.head = u32::try_from(head).expect("within the ring");
        } else {
            for next in at + 1..length {
                self.queue[self.place(next - 1)] = self.queue[self.place(next)];
            }
        }
        self.length -= 1;
        let slot = crate::map::index(taken.slot);
        if self.queued[slot] == taken.unit {
            self.queued[slot] = NOT_QUEUED;
        }
        assert!(crate::map::index(self.length) < REQUESTS_MAX);
        assert_ne!(self.queued[slot], taken.unit, "the index forgets it");
        taken
    }

    fn push_back(&mut self, request: Request) {
        assert!(
            crate::map::index(self.length) < REQUESTS_MAX,
            "the path requests are full: {REQUESTS_MAX} fit"
        );
        assert!(!self.queued_at(request.slot, request.unit), "one request a unit");
        let at =
            (crate::map::index(self.head) + crate::map::index(self.length)) & (REQUESTS_MAX - 1);
        self.queue[at] = request;
        self.length += 1;
        self.queued[crate::map::index(request.slot)] = request.unit;
    }

    /// Remembers a request (`AddHistory` 004a0b53), at the end of a deque the original does not
    /// bound: only the ten-second scan empties it. The most seen is 1,338.
    pub(crate) fn remember(&mut self, entry: Entry) {
        let length = crate::map::index(self.history_length);
        assert!(length < HISTORY_MAX, "the path history is full: {length}, {HISTORY_MAX} fit");
        self.history_length += 1;
        let at = length;
        assert!(
            at == 0 || self.history[at - 1].milliseconds <= entry.milliseconds + slack(entry),
            "in order, but for a loaded clock's rounding"
        );
        self.history[at] = entry;
        assert!(crate::map::index(self.history_length) <= HISTORY_MAX);
    }

    /// The repeated requests the scans have counted since the last sweep, by unit then goal.
    pub fn repeats(&self) -> &[Repeat] {
        let repeats = &self.repeats[..crate::map::index(self.repeats_length)];
        assert!(repeats.len() <= REPEATS_MAX);
        assert!(repeats.windows(2).all(|w| (w[0].unit, w[0].goal) < (w[1].unit, w[1].goal)));
        repeats
    }

    /// The units this tick's thirty-second sweep handed to their players, in order.
    pub fn handed(&self) -> &[u32] {
        let handed = &self.handed[..crate::map::index(self.handed_length)];
        assert!(handed.len() <= REPEATS_MAX);
        assert!(crate::map::index(self.handed_length) <= HANDED_MAX, "a bounded list");
        handed
    }

    /// Puts the manager back as [`Manager::default`] makes it, in place, so no copy of its
    /// queue passes through the stack. What lies past each length is never read, so only the
    /// lengths and the scalars are reset.
    pub(crate) fn reset(&mut self) {
        let Manager {
            queue: _,
            head,
            length,
            queued,
            history: _,
            history_length,
            window: _,
            loaded: _,
            scan_at,
            sweep_at,
            parked_used,
            repeats: _,
            repeats_length,
            handed: _,
            handed_length,
            fixed_cap,
            local,
            reach,
            asked,
            avoided: _,
        } = self;
        (*head, *length, *history_length, *repeats_length, *handed_length) = (0, 0, 0, 0, 0);
        queued.fill(NOT_QUEUED);
        (*scan_at, *sweep_at, *parked_used) = (0, 0, 0);
        (*fixed_cap, *local, *reach, *asked) = (None, false, None, Asked::Own);
        assert!(self.queue().is_empty() && self.history().is_empty(), "nothing waits");
        assert!(self.repeats().is_empty() && self.handed().is_empty(), "nothing counted");
    }

    /// Starts restoring what a save holds: the timers, with no history, repeats or queue, as
    /// the original's queue is after a load (its requests are made again,
    /// `ReissuePendingPaths`); [`Manager::restore_history`] and [`Manager::restore_repeat`]
    /// then put back the rest.
    pub(crate) fn restore(&mut self, (scan_at, sweep_at): (u32, u32)) {
        self.reset();
        (self.scan_at, self.sweep_at) = (scan_at, sweep_at);
        assert_eq!(self.length, 0);
        assert_eq!(self.history_length, 0);
    }

    /// Puts back the remembered request `at` places from the oldest, the reader giving them
    /// newest first: the newest sets the history's length.
    pub(crate) fn restore_history(&mut self, at: usize, entry: Entry) {
        assert!(at < HISTORY_MAX, "the reader refuses longer histories");
        if self.history_length == 0 {
            self.history_length = u32::try_from(at + 1).expect("small");
        }
        assert!(at < crate::map::index(self.history_length), "newest first");
        self.history[at] = entry;
    }

    /// Puts back a repeated request, the reader giving them in order.
    pub(crate) fn restore_repeat(&mut self, repeat: Repeat) {
        let at = crate::map::index(self.repeats_length);
        assert!(at < REPEATS_MAX, "the reader refuses more repeats");
        assert!(
            at == 0
                || (self.repeats[at - 1].unit, self.repeats[at - 1].goal)
                    < (repeat.unit, repeat.goal)
        );
        self.repeats[at] = repeat;
        self.repeats_length += 1;
    }

    /// The ten-second scan (`ScanDuplicateRequests_004a3a54`): over the requests of the last
    /// 5.5 seconds each (unit, goal) pair is counted, and then the whole history is forgotten
    /// (004a3e05, which every way through reaches), so a worker's next request is a new one to
    /// [`Manager::graph_search_cap`] however soon it comes. Every pair
    /// asked more than once goes into the repeats: a pair already there counts one more,
    /// a new one starts at its count in this window. The original counts in a list it searches
    /// for each request; the port sorts the window's pairs instead. Only the order of a list
    /// that ends in a map keyed by the pair differs, so the counts are the same.
    fn scan(&mut self, now: u32) {
        // ORIGINAL BUG: under 5.5 s the cutoff is now, so no request is counted (004a3a54).
        let cutoff = if now > HISTORY_MILLISECONDS { now - HISTORY_MILLISECONDS } else { now };
        let length = crate::map::index(self.history_length);
        let from = Self::newer_from(&self.history[..length], cutoff);
        let recent = length - from;
        for (slot, entry) in self.window.iter_mut().zip(&self.history[from..length]) {
            *slot = Repeat { unit: entry.unit, goal: entry.goal, count: 1 };
        }
        let window = &mut self.window[..recent];
        window.sort_unstable_by_key(|r| (r.unit, r.goal));
        let mut distinct = 0usize;
        for at in 0..recent {
            let pair = (window[at].unit, window[at].goal);
            if distinct > 0 && (window[distinct - 1].unit, window[distinct - 1].goal) == pair {
                window[distinct - 1].count += 1;
            } else {
                window[distinct] = window[at];
                distinct += 1;
            }
        }
        self.history_length = 0;
        self.count_repeats(distinct);
        assert!(distinct <= recent, "a window of the history");
        assert!(crate::map::index(self.repeats_length) <= REPEATS_MAX);
    }

    /// Counts the window's first `distinct` pairs, in (unit, goal) order, into the repeats, kept
    /// in that order: a pair there already counts one more, a new one asked more than once is
    /// merged in. The original's map takes any number, so past `REPEATS_MAX` the game stops.
    fn count_repeats(&mut self, distinct: usize) {
        let length = crate::map::index(self.repeats_length);
        let key = |r: &Repeat| (r.unit, r.goal);
        let mut fresh = 0usize;
        for at in 0..distinct {
            let repeat = self.window[at];
            if repeat.count < 2 {
                continue;
            }
            match self.repeats[..length].binary_search_by_key(&key(&repeat), key) {
                Ok(found) => self.repeats[found].count += 1,
                Err(_) => {
                    self.window[fresh] = repeat;
                    fresh += 1;
                }
            }
        }
        // Merged from the back, so neither list needs room of its own.
        assert!(
            length + fresh <= REPEATS_MAX,
            "the repeated requests are full: {length} held, {fresh} more, {REPEATS_MAX} fit"
        );
        let added = fresh;
        let (mut old, mut new) = (length, added);
        for place in (0..length + added).rev() {
            if new == 0 {
                break;
            }
            if old > 0 && key(&self.repeats[old - 1]) > key(&self.window[new - 1]) {
                self.repeats[place] = self.repeats[old - 1];
                old -= 1;
            } else {
                self.repeats[place] = self.window[new - 1];
                new -= 1;
            }
        }
        self.repeats_length = u32::try_from(length + added).expect("small");
        assert!(fresh <= distinct, "new pairs of the window");
        assert!(crate::map::index(self.repeats_length) <= REPEATS_MAX);
    }

    /// The thirty-second sweep's choice (`EveryThirtySeconds_004a3e19`): the units, in order,
    /// with a goal asked for more than seven times, into the handed list; the repeats are then
    /// cleared. Returns how many.
    fn sweep(&mut self) -> usize {
        let mut count = 0usize;
        for at in 0..crate::map::index(self.repeats_length) {
            let repeat = self.repeats[at];
            let listed = count > 0 && self.handed[count - 1] == repeat.unit;
            if repeat.count > REPEATS_GIVE_UP && !listed {
                self.handed[count] = repeat.unit;
                count += 1;
            }
        }
        self.repeats_length = 0;
        assert!(count <= HANDED_MAX);
        assert!(self.handed[..count].windows(2).all(|w| w[0] < w[1]), "the map's order");
        count
    }

    /// Where the requests newer than `cutoff` begin, as the original finds them: walking from
    /// the newest (`ScanDuplicateRequests_004a3a54` over its deque) to the first no newer than
    /// `cutoff`, which ends the walk. The times are in order but for a game loaded past 2^24 ms,
    /// whose whole-millisecond clock a file rebuilds from the `f32` alone, a little below the
    /// one the newest requests were stamped with (`rts_engine::time::Clock::at`).
    fn newer_from(history: &[Entry], cutoff: u32) -> usize {
        let from = history.iter().rposition(|e| e.milliseconds <= cutoff).map_or(0, |at| at + 1);
        assert!(from <= history.len(), "inside the history");
        assert!(history[from..].iter().all(|e| e.milliseconds > cutoff), "only newer ones");
        from
    }

    /// A subsector-graph search's expansion cap (`ComputeGraphSearchCap_004a0ce8`): the
    /// distance in tiles (truncated) times 250 under 16 tiles, 75 up to 80, 90 up to 160 and
    /// 110 beyond; at most 40 when the goal's subsector is of a kind the search may not enter
    /// (`limited`; always, for a unit's search: `World::route_query`); and 3 when the unit is
    /// `watched` (its player's `+0x9b4` and its own `+0x347`) and its newest request of the last
    /// four seconds was to this same goal.
    pub fn graph_search_cap(
        &self,
        now: u32,
        request: Entry,
        distance: u32,
        flags: (bool, bool),
    ) -> u32 {
        let (limited, watched) = flags;
        let mut per_tile = match distance {
            0..16 => 250,
            16..81 => 75,
            81..161 => 90,
            _ => 110,
        };
        if limited && per_tile > 39 {
            per_tile = 40;
        }
        let since =
            if now > GRAPH_HISTORY_MILLISECONDS { now - GRAPH_HISTORY_MILLISECONDS } else { now };
        if watched {
            let recent = self.history().iter().rev().take_while(|e| e.milliseconds >= since);
            if recent
                .into_iter()
                .find(|e| e.unit == request.unit)
                .is_some_and(|e| e.goal == request.goal)
            {
                per_tile = 3;
            }
        }
        assert!((3..=250).contains(&per_tile));
        distance * per_tile
    }
}

impl World<'_> {
    /// The path manager's state.
    pub fn paths(&self) -> &Manager {
        self.paths
    }

    /// Whether unit `id` has a tile search waiting (the inverse of `IsUnitPathQueued_004a151c`,
    /// which answers 0 when it has).
    /// A living unit is answered from the index; an id no unit holds now, whose request may
    /// still wait, from the queue itself.
    pub fn path_queued(&self, id: u32) -> bool {
        let queued = match self.index_of(id) {
            Some(slot) => self.paths.queued_at(slot, id),
            None => self.paths.find(id).is_some(),
        };
        assert!(crate::map::index(self.paths.length) <= REQUESTS_MAX);
        queued
    }

    /// The goal of unit `id`'s waiting search (`GetPathGoal` 004a156e).
    pub fn path_goal(&self, id: u32) -> Option<(u16, u16)> {
        let goal = self.path_queued(id).then(|| self.paths.find(id)).flatten().map(|at| {
            let (x, y) = self.paths.queue[self.paths.place(at)].search.goal;
            (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"))
        });
        assert_eq!(goal.is_some(), self.path_queued(id), "the index and the queue agree");
        goal
    }

    /// Drops both searches of unit `id`, the graph's and the tiles'
    /// (`RemoveUnitRequests_004a35aa` with its flag set, as Idle without a goal 0061ad41,
    /// PrepareToMove on the goal's point 006222a8, a death 005ed43f and the sweep 004a3e19 ask):
    /// a graph search left waiting would send the unit off along its route later.
    pub(crate) fn remove_all_requests(&mut self, id: u32) {
        self.cancel_routes(id);
        self.remove_path_requests(id);
        assert!(!self.route_queued(id), "no graph search waits");
        assert!(!self.path_queued(id), "no tile search waits");
    }

    /// Drops unit `id`'s waiting tile search (`RemoveUnitRequests_004a35aa` with its flag clear,
    /// as a new request asks: the graph search stays). Its parked tiles are left for the next
    /// packing.
    pub(crate) fn remove_path_requests(&mut self, id: u32) {
        if let Some(at) = self.path_queued(id).then(|| self.paths.find(id)).flatten() {
            let taken = self.paths.take(at);
            assert_eq!(taken.unit, id);
            self.paths.release_parked_when_idle();
        }
        assert!(!self.path_queued(id), "nothing left for the unit");
    }

    /// A unit's path request (`RequestUnitPath_004a1aff`, as `EEUnitClass::PrepareToMove`
    /// 006222a8 makes it): remembered, its waiting search dropped, then the bounded search,
    /// then, unless that reached the goal, a full search from where it ended, its first slice
    /// now and the rest queued. True when the unit has a waypoint to walk to.
    pub(crate) fn request_path(&mut self, index: u32, goal: (u32, u32)) -> bool {
        assert!(goal.0 < self.map.side() && goal.1 < self.map.side(), "a goal on the map");
        // The graph query first, when PrepareToMove asked for it (`RequestGraphPath_004a164f`).
        // A route that gives the unit auto waypoints sends it to the first at once (its
        // `SetAction(8000)`); one still waiting leaves the unit only the bounded search.
        let mut route_waits = false;
        let asked = goal;
        // A goal in a corner of the grid outside the map's diamond takes the map's nearest tile
        // (`SnapPointToMapTile_004a668a`); a unit stands on the map, so its own needs none.
        let on_map = crate::closest_tile::snapped(&self.map, (goal.0.into(), goal.1.into()));
        let mut goal = on_map.unwrap_or(goal);
        if core::mem::take(&mut self.routes.routing) {
            route_waits = self.route_query(index, goal);
            let unit = self.units[crate::map::index(index)];
            if let Some(head) = unit.chain.head(&unit.goal).filter(|_| !route_waits) {
                // Whatever action the request was made in, the waypoints put the unit back in
                // PrepareToMove (004a2914): a hand-to-hand attacker whose destination gave its
                // target up is in CheckRange by now (`World::take_new_target`), and goes on along
                // them at once (live game q1, tick 8005).
                self.units[crate::map::index(index)].action =
                    crate::behavior::action::PREPARE_TO_MOVE;
                // The nested PrepareToMove counts the auto waypoint goal's first attempt.
                self.units[crate::map::index(index)].goal.attempts = 1;
                let head = (u32::from(head.0), u32::from(head.1));
                // It asks that goal's own destination first (`SetAction(8000)` in 004a26e3, slot
                // 52, then slot 2 006283f8), which claims the auto waypoint in the unit's group
                // in place of the point its order claimed a moment before
                // (`ClaimPoint_005df33d` from 00628414).
                let unit = self.units[crate::map::index(index)];
                let ((x, y), height) = self.destination_point(&unit, head);
                self.claim_point(index, (x, y, height.unwrap_or(0.0)));
                if self.request_path(index, head) {
                    return true;
                }
                // With no waypoints from it, this request goes on, re-aimed at the head
                // auto waypoint's point truncated (004a1bc2..004a1bdb: `+0x32` set on the
                // location goal at `+0x1f0`, its `+0x20` and `+0x24` through `_ftol`).
                goal = head;
            } else if unit.waypoints_left() > 0 {
                return true;
            }
        }
        let unit = self.units[crate::map::index(index)];
        // The history keeps the goal asked for, not a re-aimed one (`AddHistory` is given the
        // caller's point, 004a1c48).
        let goal16 = (u16::try_from(asked.0).expect("map"), u16::try_from(asked.1).expect("map"));
        let now = self.now_milliseconds();
        // Only a request of a player that is not human is remembered (004a1c19..004a1c48: not
        // when the owner answers `IsHuman`, slot 0x74, with a slot `+0x45c` other than 0, nor for
        // a unit busy for its computer, `+0x341`, or chained, `+0x1cc`, which no mover is).
        if !self.is_human(unit.owner) && !self.held_by_computer(unit.owner, unit.id) {
            self.paths.remember(Entry { unit: unit.id, goal: goal16, milliseconds: now });
        }
        self.remove_path_requests(unit.id);
        let (reached, end) = self.bounded_search(index, goal);
        if reached || route_waits {
            return self.units[crate::map::index(index)].waypoints_left() > 0;
        }
        // The full search starts where the bounded path ends, or, when the unit keeps only its
        // first tiles, where its kept waypoints end, so that the found path follows them.
        let after = self.units[crate::map::index(index)];
        let end = match after.waypoints_left() {
            0 => end,
            _ => {
                let (x, y) = self.last_tile(&after).expect("waypoints left");
                (u32::from(x), u32::from(y))
            }
        };
        let side = self.map.side();
        // `FUN_004a0e2f`: 40 a tile when the unit's class may not enter both land (class 0)
        // and deep water (class 1) and its ends lie in different areas.
        let passes = self.kind(unit.owner, unit.class).passes;
        let crosses = passes[0] && passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)];
        let cap = if let Some(cap) = self.paths.fixed_cap.take() {
            cap
        } else if !crosses && self.area_at(end) != self.area_at(goal) {
            path::expansion_cap_across(end, goal)
        } else {
            path::expansion_cap(end, goal)
        };
        let search = Sliced::new(end, goal, (0, 0, side - 1, side - 1), cap);
        let request =
            Request { unit: unit.id, slot: index, slice_cap: FIRST_SLICE, turns: 0, search };
        // The unit's own request was dropped above, so there is room for it.
        assert!(crate::map::index(self.paths.length) < REQUESTS_MAX, "one request a unit");
        if let Some(waiting) = self.run_slice(request, FIRST_SLICE) {
            self.paths.push_back(Request { turns: 1, ..waiting });
        }
        let back = self.paths.queue().iter().next_back().copied();
        let waits = self.path_queued(unit.id);
        assert!(!waits || back.is_some_and(|r| r.unit == unit.id && r.turns == 1), "at the back");
        self.units[crate::map::index(index)].waypoints_left() > 0
    }

    /// Whether unit `index`'s class finds a path from `start` to `goal` inside `bounds` within
    /// `cap` expansions (`EEPathManager::FindBoundedPath_004a189c` on the manager's bounded
    /// machine, run at once, the path not delivered): the path's first point, its end, is the
    /// goal (00635924 tests the point, not how the search ended). So a search ended beside an
    /// impassable goal has not reached it, and one whose end is the goal has, though the goal is
    /// impassable (a start blocked since) or the search stopped at its cap.
    pub(crate) fn path_reaches(
        &mut self,
        index: u32,
        (start, goal): ((u32, u32), (u32, u32)),
        bounds: (u32, u32, u32, u32),
        cap: u32,
    ) -> bool {
        let id = self.units[crate::map::index(index)].id;
        let search = Sliced::new(start, goal, bounds, cap).bounded();
        let request = Request { unit: id, search, ..Request::default() };
        let Err(found) = self.run_unlimited(request) else {
            unreachable!("an unlimited slice finishes")
        };
        assert!(found.length >= 1, "a path holds its start");
        assert!(cap >= 1, "a search expands its start");
        found.end == goal
    }

    /// The bounded machine run to completion for unit `index` from `start` toward `goal` inside
    /// `bounds` within `cap` expansions, with `EEAIBPGModifierEnemyIsAttackableByUnit`
    /// (`FindBoundedPath_004a189c` as `CanPathToUnit_0062d696` calls it, mode 11): the goal
    /// moves to a node within `range_squared` of its reference point ([`path::Reach`]), and
    /// every step costs 10. Returns the tile the path ends on (its first point, the original's
    /// path being goal first). Nothing is delivered to the unit.
    pub(crate) fn bounded_reach_end(
        &mut self,
        index: u32,
        (start, goal): ((u32, u32), (u32, u32)),
        bounds: (u32, u32, u32, u32),
        (cap, range_squared): (u32, f32),
    ) -> (u32, u32) {
        let id = self.units[crate::map::index(index)].id;
        let search = Sliced::new(start, goal, bounds, cap).bounded();
        let request = Request { unit: id, search, ..Request::default() };
        self.paths.reach = Some(range_squared);
        let Err(found) = self.run_unlimited(request) else {
            unreachable!("an unlimited slice finishes")
        };
        assert!(self.paths.reach.is_none(), "taken by the search");
        assert!(found.length >= 1, "a path holds its start");
        assert!(found.tiles()[0] == start, "start first");
        found.end
    }

    /// `EEPathManager::FindLocalPath_004a1e11`, from RepathAroundObstacle: the bounded machine
    /// run to completion from `start` to `goal` inside 50 tiles of the start each way (clipped
    /// to the map), 50 expansions at most, its goal's `+0xa2` set for the search (the sea
    /// modifier then takes no footprint radius and no ring's price; the machine's
    /// slot 1 clears it after), the sea modifier when the class is on water (`class+0x5d4` bit
    /// 2). A search that reached its goal, on it or straight beside a closed one, gives its path,
    /// start first, into `out`; so does one that failed with its nearest tile on the goal: the
    /// test is of the machine's own goal (`+0x4`, 004a1fb2), which only the failed search's end
    /// overwrites (004a6105, 004a617f). Returns the path's length, 0 otherwise. Nothing is
    /// delivered to the unit.
    pub(crate) fn find_local_path(
        &mut self,
        index: u32,
        start: (u32, u32),
        goal: (u32, u32),
        out: &mut [(u32, u32); PATH_TILES],
    ) -> u32 {
        let last = self.map.side() - 1;
        let low = |v: u32| v.saturating_sub(LOCAL_REACH);
        let bounds = (
            low(start.0),
            low(start.1),
            (start.0 + LOCAL_REACH).min(last),
            (start.1 + LOCAL_REACH).min(last),
        );
        let search = Sliced::new(start, goal, bounds, LOCAL_REACH).bounded();
        let request =
            Request { unit: self.units[crate::map::index(index)].id, search, ..Request::default() };
        self.paths.local = true;
        let done = self.run_unlimited(request);
        self.paths.local = false;
        let Err(found) = done else { unreachable!("an unlimited slice finishes") };
        assert!(found.length >= 1, "a path holds its start");
        if found.outcome != Outcome::Reached && found.end != goal {
            return 0;
        }
        out[..found.tiles().len()].copy_from_slice(found.tiles());
        assert!(found.tiles()[0] == start, "start first");
        found.length
    }

    /// The bounded search (`BoundedLocalPathSearch_004a24e1`), run to completion and delivered
    /// at once: in a box around the unit, of `r` expansions, `r` being [`queue_radius`] plus the
    /// Manhattan distance to the goal (a twentieth of it past 20); the box reaches `r + 1` tiles
    /// each way. Returns the bounded machine's `+0xad` (set when the search ended beside the
    /// goal, or ran out of open nodes: [`World::finish_now`]) and where it ended.
    fn bounded_search(&mut self, index: u32, goal: (u32, u32)) -> (bool, (u32, u32)) {
        let start = self.units[crate::map::index(index)].tile();
        let manhattan = start.0.abs_diff(goal.0) + start.1.abs_diff(goal.1);
        let distance = if manhattan > 20 { manhattan / 20 } else { manhattan };
        let radius = queue_radius(self.paths.length) + distance;
        let last = self.map.side() - 1;
        let low = |v: u32| v.saturating_sub(radius + 1);
        let bounds = (
            low(start.0),
            low(start.1),
            (start.0 + radius + 1).min(last),
            (start.1 + radius + 1).min(last),
        );
        let search = Sliced::new(start, goal, bounds, radius).bounded();
        let request =
            Request { unit: self.units[crate::map::index(index)].id, search, ..Request::default() };
        let (settled, end) = self.finish_now(index, request, false);
        assert!(end.0 < self.map.side() && end.1 < self.map.side(), "an end on the map");
        assert!(radius >= 4, "the box always has room to search");
        (settled, end)
    }

    /// Runs `request`'s search to its end now and delivers it to unit `index`
    /// (`DeliverPath_004a327e`): a full search's path is installed, and so is a bounded one
    /// whose goal's `+0x2d` (`+0xad` on the bounded machine) is set; any other bounded path
    /// replaces the unit's waypoints (the plain branch; the unit has just stopped). Returns
    /// that flag, which ends a unit's request (`BoundedLocalPathSearch_004a24e1`), and where
    /// the path ends.
    fn finish_now(&mut self, index: u32, request: Request, full: bool) -> (bool, (u32, u32)) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let Err(found) = self.run_unlimited(request) else {
            unreachable!("an unlimited slice finishes")
        };
        assert!(!full || !found.settled, "only the bounded goal sets the flag");
        if full || found.settled {
            self.install(index, &found);
        } else {
            self.place_path(index, found.tiles(), found.end);
        }
        assert!(found.length >= 1);
        (found.settled, found.end)
    }

    #[allow(clippy::result_large_err, reason = "no allocation: a finished slice returns its path")]
    fn run_unlimited(&mut self, request: Request) -> Result<(Request, u32), Found> {
        let done = self.slice_request(request, u32::MAX);
        assert!(done.is_err(), "an unlimited slice finishes");
        assert!(request.search.cap >= 1);
        done
    }

    /// Runs a slice of `request` and delivers it to its unit when it finishes; returns it
    /// when it is still waiting.
    fn run_slice(&mut self, request: Request, slice_cap: u32) -> Option<Request> {
        match self.slice_request(request, slice_cap) {
            Ok((waiting, _)) => Some(waiting),
            Err(found) => {
                let index = self.index_of(request.unit);
                if let Some(index) = index {
                    self.install(index, &found);
                }
                assert!(found.length >= 1, "a path holds its start");
                None
            }
        }
    }

    /// One slice of `request`'s search, its parked tiles placed at the end of those in use
    /// first (packing every waiting search's when there is not room for a slice). `Ok` with
    /// the request when it waits on; `Err` with the outcome, end and path when it is done.
    #[allow(clippy::result_large_err, reason = "no allocation: a finished slice returns its path")]
    fn slice_request(
        &mut self,
        mut request: Request,
        slice_cap: u32,
    ) -> Result<(Request, u32), Found> {
        assert!(request.search.cap >= request.search.expansions, "a search within its cap");
        let unit = self.unit(request.unit).copied();
        let reach = self.paths.reach.take();
        let asked = core::mem::take(&mut self.paths.asked);
        let left = request.search.cap - request.search.expansions;
        let room = Search::heap_entries(slice_cap.min(left).min(1 << 16));
        let free = u32::try_from(self.path.parked.len()).expect("small") - self.paths.parked_used;
        let used = &mut self.paths.parked_used;
        // The search's own records go to the end first, unless they lie there, and the slice's
        // nodes after them, so there must be room for both.
        let s = &request.search;
        let copied = if s.first + s.count == *used { 0 } else { s.count };
        if free < room + copied || !path::move_to_end(self.path.parked, &mut request.search, used) {
            self.pack_parked(&mut request);
        }
        let class =
            unit.map(|u| (self.class_of(&u).passes, self.class_of(&u).passes_trees, u.water_mode));
        // The steps' prices read the world as the slice runs (`FUN_004a64b5`, `crate::move_costs`),
        // so the search runs on the storage taken out of the world for the slice.
        let mut mover =
            self.index_of(request.unit).map(|at| self.step_mover(at, request.search.goal));
        if let (true, Some(mover), Some(unit)) = (self.paths.local, mover.as_mut(), unit.as_ref()) {
            mover.search_locally(crate::collision::on_water(self.class_of(unit).unit_class));
        }
        if let (Asked::Nothing, Some(mover)) = (asked, mover.as_mut()) {
            mover.rule = crate::move_costs::Rule::Default;
        }
        // The unit's avoided tiles are blocked in its search's passability cache from the start
        // (the goal's slot 4, `0041d412`); the goal test and the partial end do not see them.
        let side_now = self.map.side();
        let avoided = match unit.as_ref().filter(|u| u.avoid.is_set()) {
            Some(unit) => unit.avoid.tiles(side_now, &mut self.paths.avoided),
            None => 0,
        };
        // A ship's search also starts with the ships standing against it blocked
        // (`crate::ship_blockers`); a suspended one has them in its cache already.
        let avoided = match &mover {
            Some(mover) if request.search.count == 0 => {
                let mut tiles = self.paths.avoided;
                let asked = (request.search.goal, self.paths.local);
                let count = self.add_ship_blockers(mover.index, asked, &mut tiles, avoided);
                self.paths.avoided = tiles;
                count
            }
            _ => avoided,
        };
        let mut storage = core::mem::replace(&mut self.path, path::Storage::vacant());
        let mut used = self.paths.parked_used;
        let (map, side) = (&self.map, self.map.side());
        // A ship's sea modifiers also test the tile's byte against its water mode, read as the
        // slice runs (`EEAIPathGoalModifierSea::IsTilePassable` 004135b5, `crate::water`).
        // A gate part on the tile is asked whether it lets the unit through (`crate::chains`).
        let passable = |x: u32, y: u32| {
            class.is_some_and(|(passes, trees, water)| {
                if asked == Asked::Walls {
                    return map.passable(x, y, &passes)
                        && unit.as_ref().is_some_and(|u| self.open_but_for_walls(u, (x, y)));
                }
                map.passable(x, y, &passes)
                    && !map.blocked(x, y, trees)
                    && (asked == Asked::Nothing
                        || water == crate::water::ANYWHERE
                        || crate::water::allows(water, map.value(x, y)))
                    && (!map.gated(x, y) || self.gate_lets_through(unit.as_ref(), (x, y)))
            })
        };
        // `EEAIBPGModifierEnemyIsAttackableByUnit::GetMoveCost` (00413e65), the only modifier
        // that moves its goal, prices every step at 10, diagonals too.
        let flat = reach.is_some();
        // The world holds still while the slice runs, so each tile's terms are priced once.
        self.memo.begin();
        let price = |from: (u32, u32), to: (u32, u32)| match &mover {
            _ if flat => STRAIGHT_STEP,
            // `EEAIBPGModifierWallsDoNotBlock` keeps the base's `GetMoveCost` (004148b9).
            _ if asked == Asked::Walls => path::step_cost(from, to),
            Some(mover) => self.step_price_in_slice(mover, (from, to), self.memo),
            None => path::step_cost(from, to),
        };
        let generation = self.searches + 1;
        let mut tiles = [(0u32, 0u32); PATH_TILES];
        let blocked = &self.paths.avoided[..avoided];
        let search = Search::new(side, generation, &mut storage).blocking(blocked);
        let mut search = match reach {
            Some(range_squared) => search.reaching(range_squared),
            None => search,
        };
        let progress = search.slice(
            &mut request.search,
            &mut used,
            (&passable, &price),
            slice_cap,
            &mut tiles,
        );
        self.path = storage;
        (self.searches, self.paths.parked_used) = (generation, used);
        assert!(crate::map::index(self.paths.parked_used) <= self.path.parked.len());
        match progress {
            Progress::Suspended { expansions } => Ok((request, expansions)),
            Progress::Done { length, total, outcome, end, expansions, settled } => {
                self.paths.release_parked_when_idle();
                assert_eq!(length, total, "a path is full: {PATH_TILES} tiles fit");
                Err(Found { outcome, end, tiles, length, total, expansions, settled })
            }
        }
    }

    /// `EEAIBPGModifierWallsDoNotBlock::IsTilePassable`'s objects (00413f4b): each listed on the
    /// tile a wall (class `+0x612`) or one that lets the unit by (slot 18).
    fn open_but_for_walls(&self, mover: &Unit, tile: (u32, u32)) -> bool {
        let mut listed = crate::lookup::tile_units();
        let on = self.listed_on(tile, &mut listed);
        let open = listed[..on].iter().all(|at| {
            let class = self.units[crate::map::index(*at)].class;
            self.rules.catalog.in_set(crate::repair_sites::WALL_SET, class)
                || self.lets_by(*at, Some(mover))
        });
        assert!(on <= listed.len(), "a bounded list");
        assert!(open || on > 0, "open ground is open");
        open
    }

    /// Packs the parked tiles of the waiting searches and of `request` down in the order they
    /// lie, then moves `request`'s to the end so it can grow. Segments lie in queue order (a
    /// slice moves its search's to the end as the search goes to the back of the queue), and
    /// `request`'s lies where it was taken from. When even packed there is no room to move it,
    /// its search starts again from its start (port-only, like the bound on parked tiles).
    fn pack_parked(&mut self, request: &mut Request) {
        let length = crate::map::index(self.paths.length);
        let first = request.search.first;
        let place = self.paths.queue().iter().position(|w| w.search.first > first);
        let place = place.unwrap_or(length);
        let mut cursor = 0u32;
        for at in 0..=length {
            if at == place && request.search.count > 0 {
                path::pack(self.path.parked, &mut request.search, &mut cursor);
            }
            if at < length {
                let ring = self.paths.place(at);
                path::pack(self.path.parked, &mut self.paths.queue[ring].search, &mut cursor);
            }
        }
        if request.search.count == 0 {
            request.search.first = cursor;
        }
        self.paths.parked_used = cursor;
        let parked = &mut *self.path.parked;
        assert!(
            path::move_to_end(parked, &mut request.search, &mut self.paths.parked_used),
            "the searches' storage is full: {cursor} records packed, {} to move",
            request.search.count
        );
        let end = request.search.first + request.search.count;
        assert_eq!(end, self.paths.parked_used, "the request's segment is last");
        assert!(crate::map::index(self.paths.parked_used) <= self.path.parked.len());
    }
}

impl World<'_> {
    /// The path manager's tick (`Update_004a396b`), before the units move: with a search
    /// waiting, the queue's turn (`ProcessPathQueue_004a3f1a`). The graph queue is never
    /// filled and no regions are kept, so their halves do nothing.
    pub(crate) fn update_paths(&mut self) {
        assert!(
            crate::map::index(self.paths.length) <= REQUESTS_MAX,
            "a queue within its capacity"
        );
        self.ensure_sub_sectors();
        self.paths.handed_length = 0;
        if !self.routes().searches().is_empty() {
            self.process_route_queue();
        }
        if self.paths.length > 0 {
            self.process_path_queue();
        }
        let graph_waiting = !self.routes().searches().is_empty();
        self.update_regions(graph_waiting);
        assert!(crate::map::index(self.paths.length) <= REQUESTS_MAX);
    }

    /// The queue's turn: the front search runs a slice and, unfinished, goes to the back with
    /// its slice cap one larger (up to 32), until the slices have spent 32 expansions or the
    /// queue is empty; a finished one is delivered. Dying drops a unit's request at once
    /// (`EEComplexUnit::Kill` 005ed43f); one whose unit is gone otherwise is dropped here. Then the two timers: every ten
    /// seconds the history is trimmed, every thirty the duplicate sweep would run.
    fn process_path_queue(&mut self) {
        assert!(
            crate::map::index(self.paths.length) <= REQUESTS_MAX,
            "a queue within its capacity"
        );
        let now = self.now_milliseconds();
        let mut spent = 0u32;
        for _ in 0..REQUESTS_MAX * crate::map::index(TICK_BUDGET) {
            if self.paths.length == 0 || spent >= TICK_BUDGET {
                break;
            }
            let request = self.paths.take(0);
            if self.unit(request.unit).is_none_or(|u| !u.alive) {
                self.paths.release_parked_when_idle();
                continue;
            }
            let request = Request { turns: request.turns + 1, ..request };
            // Each slice adds the machine's `+0x18`: one less than the nodes it expanded.
            match self.slice_request(request, request.slice_cap) {
                Ok((waiting, expansions)) => {
                    spent += expansions;
                    let slice_cap = (waiting.slice_cap + 1).min(SLICE_MAX);
                    self.paths.push_back(Request { slice_cap, ..waiting });
                }
                Err(found) => {
                    spent += found.expansions;
                    if let Some(index) = self.index_of(request.unit) {
                        self.install(index, &found);
                    }
                }
            }
        }
        if self.paths.scan_at <= now {
            self.paths.scan(now);
            self.paths.scan_at = now + SCAN_MILLISECONDS;
        }
        if self.paths.sweep_at <= now {
            self.sweep_repeats();
            self.paths.sweep_at = now + SWEEP_MILLISECONDS;
        }
        assert!(self.paths.scan_at > now && self.paths.sweep_at > now, "both timers set ahead");
    }

    /// Finishes unit `index`'s waiting searches now and delivers them (`CompletePath` 004a1015):
    /// its graph search first (`CancelAutoPath`, which may ask for a new tile path), then its
    /// tile search.
    pub(crate) fn complete_path(&mut self, index: u32) {
        let id = self.units[crate::map::index(index)].id;
        if !self.routes().searches().is_empty() {
            self.complete_route(id);
        }
        if !self.path_queued(id) {
            return;
        }
        let at = self.paths.find(id).expect("the index and the queue agree");
        let request = self.paths.take(at);
        let (settled, _) = self.finish_now(index, request, true);
        assert!(!settled, "a full search leaves the flag clear");
        assert!(!self.path_queued(id), "the request is gone");
    }

    /// Hands `units` to their players as a sweep of this tick does.
    #[cfg(test)]
    pub(crate) fn hand_for_test(&mut self, units: &[u32]) {
        assert!(units.len() <= HANDED_MAX, "a sweep's units");
        self.paths.handed[..units.len()].copy_from_slice(units);
        self.paths.handed_length = u32::try_from(units.len()).expect("a few");
        assert_eq!(self.paths.handed(), units, "in the order given");
    }

    /// The thirty-second sweep (`EveryThirtySeconds_004a3e19`): each unit the scans found
    /// asking for one goal more than seven times, the highest id first, has its requests
    /// dropped and is handed to its player (slot 43: nothing for a human player; a computer
    /// player lists it, 0043f4ed, which `crate::computer` does from [`Manager::handed`]).
    /// Neither asks whether the unit lives.
    fn sweep_repeats(&mut self) {
        assert_eq!(self.paths.handed_length, 0, "a sweep a tick");
        let count = self.paths.sweep();
        // Handed on from the highest id down, each the lookup still finds (0053b889): a dead unit
        // whose body is not off the world yet is handed over again like a living one.
        self.paths.handed[..count].reverse();
        let mut kept = 0usize;
        for at in 0..count {
            let id = self.paths.handed[at];
            if self.unit(id).is_some() {
                self.remove_all_requests(id);
                self.paths.handed[kept] = id;
                kept += 1;
            }
        }
        self.paths.handed_length = u32::try_from(kept).expect("small");
        assert!(self.paths.repeats().is_empty(), "the sweep clears the repeats");
        assert!(kept <= count && count <= HANDED_MAX);
    }

    /// `EEComplexUnit::FinishPendingPathRequest` 005eb119: a unit in a group whose first
    /// request holding it (`EEGroup::FindPathRequest` 005f6627) is not done has that request's
    /// search finished now (`CompleteAutoPath` 004a0f98: the route goes to the request, to be
    /// handed on in its owner's upkeep); then, with fewer than three waypoints left, the unit's
    /// own waiting searches are finished now (`CompletePath` 004a1015).
    pub(crate) fn finish_pending_path(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        if unit.group != crate::active_groups::NO_GROUP {
            if let Some((request, false)) = self.group_path_request(unit.group, unit.id) {
                self.complete_group_route(request);
                assert!(!self.group_route_queued(request), "the group's search is finished");
            }
        }
        if unit.waypoints_left() < 3 {
            self.complete_path(index);
        }
        assert!(unit.waypoints_left() >= 3 || !self.path_queued(unit.id));
    }

    /// A path delivered to unit `index` empties its avoided tiles (`+0x194`,
    /// `VectorEraseAll_00412f8f`): `InstallDeliveredPath_004a2b29` before anything else
    /// (004a2ba9), so the search again from where the unit has got to avoids none;
    /// `FUN_004a32c0` with the waypoints pushed (004a3312); and `BoundedLocalPathSearch_004a24e1`
    /// again after its delivery (004a26c0). So the tiles a repath lists are avoided by its own
    /// local search, which delivers nothing, and by the next search that delivers, no later one.
    fn forget_avoided(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.unit_mut(index).avoid = crate::behavior::repath::Avoid::default();
        assert!(!self.units[crate::map::index(index)].avoid.is_set(), "none left");
    }

    /// Lays a path on unit `index` in place of its waypoints (`PushPathWaypoints` 005ee4e6
    /// after `StopMoving`): the path's start is skipped when it is the unit's own tile and
    /// the path has more than one tile. Each tile is pushed unforced (`PushWaypoint` 005e8bac
    /// with 0), which refuses a tile on one of the map's four edge lines
    /// (`rts_engine::map::Map::edge_line`). The unit keeps every one
    /// ([`crate::unit_paths`]). Between the two, the unit's class sees the path
    /// (slot 3, `crate::path_hooks`), `full` for a full search's delivery; the start's test
    /// reads the path as delivered, before it. `kept` are the points of the path's first tiles,
    /// the unit's own waypoints an appended path goes behind (`AppendWaypoints` 004a239f
    /// copies the points themselves, their heights with them); every other point is its tile's
    /// centre at height 0, as a search gives it.
    fn push_path(&mut self, index: u32, tiles: &[(u32, u32)], (kept, full): (&[[f32; 3]], bool)) {
        let skip =
            usize::from(tiles.len() > 1 && tiles[0] == self.units[crate::map::index(index)].tile());
        let mut hooked = [(0u32, 0u32); PATH_TILES];
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut points = [[0.0f32; 3]; PATH_TILES];
        let count = tiles.len();
        assert!(count <= PATH_TILES, "a path is full: {count} tiles, {PATH_TILES} fit");
        hooked[..count].copy_from_slice(&tiles[..count]);
        for (at, point) in points[..count].iter_mut().enumerate() {
            *point = kept.get(at).copied().unwrap_or_else(|| tile_centre(tiles[at]));
        }
        let count = self.class_path_hook(index, &mut hooked[..count], &mut points, full);
        let mut pushed = [(0u16, 0u16); PATH_TILES];
        let mut kept = 0;
        let from = skip.min(count);
        for (at, (x, y)) in (from..count).zip(&hooked[from..count]) {
            if !self.map.edge_line(*x, *y) {
                let tile = (
                    u16::try_from(*x).expect("on the map"),
                    u16::try_from(*y).expect("on the map"),
                );
                // Never past `at`: the points close up in place.
                points[kept] = points[at];
                (pushed[kept], kept) = (tile, kept + 1);
            }
        }
        self.lay_points(index, &pushed[..kept], &points[..kept]);
        let unit = &self.units[crate::map::index(index)];
        assert_eq!(crate::map::index(unit.waypoints_left()), kept, "whole");
        assert!(unit.waypoint_next == 0, "from its start");
    }

    /// `FUN_004a32c0`, `DeliverPath`'s plain branch, which the bounded search's delivery
    /// amounts to (the unit stopped when it asked): the path replaces the unit's waypoints.
    ///
    /// Unlike `InstallDeliveredPath_004a2b29`, this branch does not call the head goal's
    /// `CheckPathReachesTarget` (slot 18, 00611065): its calls are the waypoint setter, the
    /// snap and a vector's release, nothing through `+0x1f0`. A bounded path ends where its
    /// bound does, so judging it would send every gatherer with a far target Idle before the
    /// full search arrives (a fishing boat on its way to its Dock, `notes/private/campaigns.md`).
    fn place_path(&mut self, index: u32, tiles: &[(u32, u32)], end: (u32, u32)) {
        self.forget_avoided(index);
        assert!(!tiles.is_empty(), "a path holds its start");
        let remembered = self.units[crate::map::index(index)].short_path;
        self.push_path(index, tiles, (&[], false));
        self.snap_last_waypoint(index);
        assert!(self.units[crate::map::index(index)].short_path == remembered, "not judged");
        assert!(end.0 < self.map.side() && end.1 < self.map.side());
    }

    /// A unit's waypoints left, nearest first.
    fn waypoints_of(&self, index: u32) -> Route {
        let unit = &self.units[crate::map::index(index)];
        let mut route = Route::new();
        let mut tiles = [(0u16, 0u16); PATH_TILES];
        for (x, y) in self.tiles_ahead(unit, &mut tiles) {
            route.push((u32::from(*x), u32::from(*y)));
        }
        assert_eq!(route.length, unit.waypoints_left());
        assert!(route.tiles().iter().all(|t| t.0 < self.map.side() && t.1 < self.map.side()));
        route
    }

    /// `EEComplexUnit::StopMoving` (005e9770): no waypoints left, and the blocked time
    /// (`+0x248`) counted afresh.
    pub(crate) fn stop_waypoints(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = &mut self.units[crate::map::index(index)];
        unit.pop_waypoints();
        assert_eq!(unit.waypoints_left(), 0);
    }

    /// `AppendWaypoints` 004a239f then `PushPathWaypoints`: the unit's waypoints left come first
    /// (its last dropped when the path starts on it), each at its own point, then the path.
    ///
    /// `AppendWaypoints` asks `TrimPath` (004a2214) first, meant to cut a path that passes over
    /// the unit's own tile, but it never cuts: it compares the path point's y, a tile's centre
    /// (the goal's offset `+0x68`, 0.5, 0041d643), with the unit's whole tile y (004a230d..
    /// 004a2318), and then takes the floor of that comparison's answer, 0. So a path back over
    /// the unit is walked whole, or searched again ([`World::replan`]).
    fn append_and_push(&mut self, index: u32, path: &Route, total: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        assert!(path.length <= total.max(1), "a path holds at most its total");
        let unit = self.units[crate::map::index(index)];
        #[allow(clippy::large_stack_arrays, reason = "one path's, 32 KB at most")]
        let mut points = [[0.0f32; 3]; PATH_TILES];
        let mut own = self.points_ahead(&unit, &mut points);
        let mut route = self.waypoints_of(index);
        let starts_on_last = route.length > 0
            && path.length > 0
            && route.tiles[crate::map::index(route.length - 1)] == path.tiles[0];
        if starts_on_last {
            route.length -= 1;
            own = &own[..own.len() - 1];
        }
        assert_eq!(crate::map::index(route.length), own.len(), "a point for each kept");
        path.tiles().iter().for_each(|tile| route.push(*tile));
        assert!(crate::map::index(route.length) <= PATH_TILES);
        // `AppendWaypoints` stops the unit (004a24d6) before the longer path is laid.
        self.stop_waypoints(index);
        self.push_path(index, route.tiles(), (own, true));
    }

    /// `InstallDeliveredPath_004a2b29`, by which every finished full search reaches its unit,
    /// start first (its call of `TrimPath` 004a2214 cuts nothing, [`World::append_and_push`]): a
    /// unit with no waypoints left, or beside its next waypoint with a path under five tiles, has
    /// the path appended;
    /// otherwise the path's first ten tiles are searched again from where the unit stands
    /// (`RunBoundedPath`) and that search joined onto the rest (`JoinPaths`), or, failing
    /// that, the path appended.
    fn install(&mut self, index: u32, found: &Found) {
        assert!(found.length >= 1, "a found path holds its start");
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        self.forget_avoided(index);
        let mut path = Route::new();
        found.tiles().iter().for_each(|tile| path.push(*tile));
        let total = found.total;
        if self.replan_needed(index, total) {
            self.replan(index, &path, total);
        } else {
            self.append_and_push(index, &path, total);
        }
        self.snap_last_waypoint(index);
        self.check_path_reaches(index, found.end);
        assert!(total >= path.length, "the route keeps the path's first tiles");
    }

    /// `EEComplexUnit::SnapLastWaypoint` (005ee3d2, read in the disassembly), the end of both
    /// deliveries: when the unit has waypoints and a head goal of type 1, 2, 4, 6, 7 or 12, and
    /// its last waypoint (`+0x7c`'s back, the path's end: the unit walks from the front) lies
    /// on the tile of the goal's point (slot 10, the raw point, not the formation's), that
    /// waypoint is popped and the point pushed in its place, its length measured again from
    /// the waypoint before it or, with none, from the unit. So every path that ends on the
    /// goal's tile ends on the exact point, however long.
    /// The point comes with its height ([`World::snapped_point`]), which the length measures:
    /// the remaining length decides when a walker brakes.
    fn snap_last_waypoint(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        // An auto waypoint's location goal is a head goal like another: a group's waypoint is an
        // exact point (NeoEE, fleet game 207, tick 7912), a route's its tile's centre.
        let Some(point) = self.snapped_point(&unit) else { return };
        let [px, py, _] = point;
        if unit.waypoints_left() == 0 {
            return;
        }
        // The deque's back (`FUN_0059842d`): the farthest waypoint, the path's end. The front
        // is the one walked to (`FUN_005ec69d`), popped when reached (`PopReachedWaypoint`
        // 005edcf4 through 005f3751), so the back is pushed last (`PushPathWaypoints`).
        let (wx, wy) = self.last_tile(&unit).expect("waypoints left");
        if (floor(px), floor(py)) != (i64::from(wx), i64::from(wy)) {
            return;
        }
        self.move_path_end(index, point);
        let unit = &self.units[crate::map::index(index)];
        assert_eq!(self.last_tile(unit), Some((wx, wy)), "the last waypoint is the point");
        assert!(unit.waypoints_left() > 0, "the waypoint replaced, not removed");
    }

    /// Whether the delivery searches the path's start again: the unit has waypoints left and
    /// the path has five tiles or more, or its next waypoint is not beside it.
    fn replan_needed(&self, index: u32, total: u32) -> bool {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = &self.units[crate::map::index(index)];
        assert!(index < self.unit_count, "a unit slot");
        if unit.waypoints_left() == 0 || total == 0 {
            return false;
        }
        let (x, y) = unit.waypoints[usize::from(unit.waypoint_next)];
        let (ux, uy) = unit.tile();
        let beside = u32::from(x).abs_diff(ux) < 2 && u32::from(y).abs_diff(uy) < 2;
        assert!(unit.waypoints_left() > 0);
        total >= REPLAN_LENGTH_MIN || !beside
    }

    /// The re-plan: a bounded search of 50 expansions from the unit's tile to the path's
    /// tenth tile (or last) inside 26 tiles of the unit (`RunBoundedPath` 004a3757). Reached,
    /// its path is joined to the rest of the found path (`JoinPaths` 004a37a7) and replaces
    /// the unit's waypoints. Otherwise, when where it stopped is one of the found path's last
    /// ten tiles, it is joined there instead, twice over when it had ended beside its target
    /// (below); failing both, the found path is appended.
    fn replan(&mut self, index: u32, path: &Route, total: u32) {
        assert!(total >= 1, "a path to replan holds a tile");
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        let target_at = total.min(REPLAN_TILES) - 1;
        let target = path.tiles[crate::map::index(target_at)];
        let (ux, uy) = unit.tile();
        let last = self.map.side() - 1;
        let low = |v: u32| v.saturating_sub(REPLAN_BOX);
        let bounds = (low(ux), low(uy), (ux + REPLAN_BOX).min(last), (uy + REPLAN_BOX).min(last));
        let search = Sliced::new((ux, uy), target, bounds, REPLAN_CAP).bounded();
        let request = Request { unit: unit.id, search, ..Request::default() };
        let Err(bounded) = self.run_unlimited(request) else { unreachable!("finished") };
        let end = bounded.tiles()[crate::map::index(bounded.length - 1)];
        let join_at = if bounded.outcome == Outcome::Reached && end == target {
            Some(target_at)
        } else {
            // The found path's last ten tiles, from the farthest from the goal.
            let first = total - total.min(REPLAN_TILES);
            (first..total).find(|at| path.tiles().get(crate::map::index(*at)) == Some(&end))
        };
        let Some(join_at) = join_at else {
            self.append_and_push(index, path, total);
            return;
        };
        // A search ended beside its target counts as found (`RunBoundedPath`'s answer is the
        // machine's `+0xa8`, the failure flag, clear), so its path is copied to be joined at the
        // target (004a2f55); that join refused, the fallback copies it again (004a2fa9) into the
        // vector that still holds it, and `JoinPaths` appends both. The original's bug, kept:
        // the unit walks to where the search ended, turns back for its start, and walks it again.
        let twice = bounded.outcome == Outcome::Reached && end != target;
        let mut joined = Route::new();
        for _ in 0..=u32::from(twice) {
            bounded.tiles().iter().for_each(|tile| joined.push(*tile));
        }
        let rest = path.tiles().get(crate::map::index(join_at) + 1..).unwrap_or(&[]);
        rest.iter().for_each(|tile| joined.push(*tile));
        self.stop_waypoints(index);
        self.push_path(index, joined.tiles(), (&[], true));
        assert!(joined.length >= 1, "the bounded path holds the unit's tile");
    }

    /// After a load, each unit that had a search waiting stops and asks again, the last saved
    /// first (`ReissuePendingPaths_004a3136` from `EEWorld::SetUpGame` 0052e7c8): the original
    /// saves each unit's waiting goal (`EEComplexUnit::Save` 005e6c29, `GetPathGoal`) rather
    /// than its search. The units and goals are the first `count` of [`Manager::loaded`].
    pub(crate) fn reissue_paths(&mut self, count: usize) {
        assert!(count <= REQUESTS_MAX, "the reader refuses more");
        self.count_blockers();
        for at in (0..count).rev() {
            let (id, (x, y)) = self.paths.loaded[at];
            let Some(index) = self.index_of(id) else { continue };
            let unit = &mut self.units[crate::map::index(index)];
            (unit.waypoint_count, unit.waypoint_next) = (0, 0);
            self.request_path(index, (u32::from(x), u32::from(y)));
        }
        assert!(count <= self.paths.loaded.len());
    }

    /// The units with a search waiting and its goal, in the order the original saves its units
    /// (`RTSPlayer::SaveUnits` 0055fe79), which is the order they ask again in, from the last:
    /// player by player, each one's 128 buckets in turn, a bucket's first unit and then the rest
    /// of it from the last back (so that loading, which puts each behind the first, gives the
    /// same list).
    pub(crate) fn pending_paths(&self, visit: &mut dyn FnMut(u32, (u16, u16))) -> u32 {
        let mut count = 0u32;
        for player in 0..crate::world::PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a player slot");
            let waits = |index: u32| self.path_queued(self.units[crate::map::index(index)].id);
            count += self.owner_list_saved(player, &waits, &mut |index| {
                let id = self.units[crate::map::index(index)].id;
                visit(id, self.path_goal(id).expect("a search waits"));
            });
        }
        assert!(count <= self.paths.length, "one request a unit");
        count
    }

    /// Folds the path manager into `digest`: the timers, the history, the repeated requests,
    /// then each waiting search's unit, goal, slice cap, turns, cap and expansions so far.
    pub(crate) fn hash_paths(&self, digest: u64) -> u64 {
        let fold = |hash: u64, word: u32| {
            word.to_le_bytes()
                .iter()
                .fold(hash, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
        };
        let mut hash = fold(fold(digest, self.paths.scan_at), self.paths.sweep_at);
        for entry in self.paths.history().iter().rev() {
            let goal = u32::from(entry.goal.0) | u32::from(entry.goal.1) << 16;
            hash = fold(fold(fold(hash, entry.unit), goal), entry.milliseconds);
        }
        for repeat in self.paths.repeats() {
            let goal = u32::from(repeat.goal.0) | u32::from(repeat.goal.1) << 16;
            hash = fold(fold(fold(hash, repeat.unit), goal), repeat.count);
        }
        for request in self.paths.queue().iter() {
            let goal = request.search.goal.0 | request.search.goal.1 << 16;
            for word in [request.unit, goal, request.slice_cap, request.turns] {
                hash = fold(hash, word);
            }
            hash = fold(fold(hash, request.search.cap), request.search.expansions);
        }
        // The computer players' lists of units given up on, once any unit is listed: a world
        // whose sweeps hand nobody over hashes as before.
        if !self.swept.entries().is_empty() {
            self.swept.visit(&mut |word| hash = fold(hash, word));
        }
        assert!(self.paths.history().len() <= HISTORY_MAX);
        hash
    }
}

/// The original's float-to-tile rounding (`fistp`, then one less when the integer lies above
/// the value): the floor.
fn floor(value: f32) -> i64 {
    assert!(value.is_finite(), "a finite coordinate");
    let rounded = crate::scalar::round_ties_even(value);
    #[allow(clippy::cast_precision_loss, reason = "a coordinate near the map")]
    let floor = if rounded as f32 > value { rounded - 1 } else { rounded };
    #[allow(clippy::cast_precision_loss, reason = "a coordinate near the map")]
    let below = floor as f32 <= value;
    assert!(below, "at or below");
    i64::from(floor)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::{Point, Target};
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    const SIDE: u32 = 64;

    /// A path laid on a unit pushes each tile unforced (`PushWaypoint` 005e8bac with 0): a
    /// tile on one of the diamond's edge lines is left out, the rest kept in order with their
    /// lengths. Two runs agree.
    #[test]
    fn laid_paths_leave_out_edge_line_tiles() {
        let run = || {
            let mut fixture = Fixture::new();
            let mut world = fixture.world(3);
            let side = world.map().side();
            let edge = (0..side)
                .flat_map(|y| (0..side).map(move |x| (x, y)))
                .find(|(x, y)| world.map().tile(*x, *y).is_some() && world.map().edge_line(*x, *y))
                .expect("an edge-line tile on the map");
            let unit = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(unit).unwrap();
            let tiles = [(5, 6), (6, 6), edge, (7, 6)];
            assert!(!world.map().edge_line(6, 6) && !world.map().edge_line(7, 6), "inner tiles");
            world.push_path(index, &tiles, (&[], true));
            let laid = world.units[crate::map::index(index)];
            assert_eq!(laid.waypoints[..usize::from(laid.waypoint_count)], [(6, 6), (7, 6)]);
            assert!(laid.waypoint_lengths[0] < laid.waypoint_lengths[1], "lengths summed forward");
            (laid.waypoint_lengths, world.checksum())
        };
        assert_eq!(run(), run(), "two runs agree");
    }

    /// A save keeps the waiting searches in the order the original saves its units (0055fe79):
    /// player 1's before player 2's although 2's unit was made first, bucket by bucket although
    /// the lower bucket's units were made last, and in a bucket its first unit and then the rest
    /// from the last back. Reissued, the last saved asks first.
    #[test]
    fn waiting_searches_are_saved_by_owner_and_bucket() {
        let mut fixture = walled();
        fixture.players = 3;
        let mut world = walled_world(&mut fixture);
        let mut make = |player: u8, serial: u32, y: f32| {
            let id = u32::from(player) << 24 | serial;
            world.spawn_with_id(player, 1, (20.5, y), None, id).unwrap();
            id
        };
        let other = make(2, 1, 28.5);
        let late = make(1, 130, 29.5);
        let first = make(1, 1, 30.5);
        let second = make(1, 129, 31.5);
        let third = make(1, 257, 32.5);
        for id in [other, late, first, second, third] {
            let index = world.index_of(id).unwrap();
            world.request_path(index, (44, 30));
        }
        let mut out = Vec::new();
        let count = world.pending_paths(&mut |id, goal| out.push((id, goal)));
        let ids: Vec<u32> = out.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [first, second, third, late, other]);
        assert_eq!(count, 5, "each counted");
        assert!(out.iter().all(|(_, goal)| *goal == (44, 30)), "each with its goal");
    }

    /// `DeliverPath`'s plain branch (004a32c0) leaves the gather goal's answer alone: a bounded
    /// path ending five tiles short of the storage does not hold the citizen, while the same
    /// end judged as an installed path's (`InstallDeliveredPath_004a2b29`'s slot 18 call)
    /// does, and a later plain delivery keeps that answer.
    #[test]
    fn a_bounded_path_is_not_judged() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].inner_collision_sphere = 1.5;
        let mut world = fixture.world(1);
        let citizen = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
        let hall = world.spawn(1, 4, 8.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        let target = Target::Gather {
            resource: None,
            storage: Some(hall),
            mode: crate::behavior::Mode::Storage,
        };
        world.unit_mut(index).goal = crate::behavior::Goal { target, player: false, attempts: 0 };
        world.place_path(index, &[(5, 6), (4, 6), (3, 6)], (3, 6));
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(unit.waypoints_left(), 2, "the path placed");
        assert!(!world.path_falls_short(&unit), "a bounded path is not judged");
        world.check_path_reaches(index, (3, 6));
        world.place_path(index, &[(5, 6), (4, 6), (3, 6)], (3, 6));
        let unit = world.units()[crate::map::index(index)];
        assert!(world.path_falls_short(&unit), "the installed path's answer stands");
    }

    /// `SnapLastWaypoint` (005ee3d2): a path whose last waypoint (the deque's back, its end) is
    /// the tile of its location goal's exact point has that waypoint moved to the point, its
    /// length measured from the unit when it is the only one, and the steering aims there; a
    /// longer path ending on that tile ends on the point too, and a goal at a tile's centre
    /// snaps nothing.
    #[test]
    fn the_last_waypoint_on_the_goals_tile_takes_its_point() {
        let mut fixture = Fixture::new();
        // A class that turns at once, so one tick faces it along the steered heading.
        fixture.classes[1].acceleration = 0.0;
        let mut world = fixture.world(3);
        let unit = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(unit).unwrap();
        let at = crate::map::index(index);
        let goal = |x: u16, point| crate::behavior::Goal {
            target: Target::Location { x, y: 6, point, facing: crate::behavior::Facing::NONE },
            player: false,
            attempts: 0,
        };
        world.units[at].goal = goal(6, Point::exact(6.25, 6.75, 0.0));
        world.place_path(index, &[(5, 6), (6, 6)], (6, 6));
        let laid = world.units[at];
        assert_eq!(laid.snapped, Some((0, 6.25, 6.75)), "the one waypoint snapped");
        assert_eq!(laid.waypoint_point(0), (6.25, 6.75));
        let (dx, dy) = (0.75f64, 0.25f64);
        let z = f64::from(laid.z);
        #[allow(clippy::cast_possible_truncation, reason = "stored as the original stores it")]
        let length = (z * z + dy * dy + dx * dx).sqrt() as f32;
        assert_eq!(laid.waypoint_lengths[0], length, "measured from the unit");
        world.units[at].goal = goal(7, Point::exact(7.25, 6.75, 0.0));
        world.place_path(index, &[(5, 6), (6, 6), (7, 6)], (7, 6));
        let laid = world.units[at];
        assert_eq!(laid.snapped, Some((1, 7.25, 6.75)), "the path's end snapped");
        assert_eq!(laid.waypoint_point(0), (6.5, 6.5), "the nearest keeps its centre");
        assert_eq!(laid.waypoint_point(1), (7.25, 6.75), "the path ends on the point");
        world.units[at].goal = goal(6, Point::Centre);
        world.place_path(index, &[(5, 6), (6, 6)], (6, 6));
        assert_eq!(world.units[at].snapped, None, "a centre snaps nothing");
        // A group's auto waypoint, at the point NeoEE gave one of fleet game 207 on its tile.
        let chain = &mut world.units[at].chain;
        (chain.count, chain.order) = (1, goal(9, Point::Centre));
        chain.routed = Some(crate::routes::route_key(&chain.order.target));
        chain.put(0, (6, 6), Point::exact(6.875, 6.5, 0.0), false);
        world.units[at].goal.target = world.units[at].chain.target(0);
        world.place_path(index, &[(5, 6), (6, 6)], (6, 6));
        assert_eq!(world.units[at].snapped, Some((0, 6.875, 6.5)), "an auto waypoint's point");
        world.units[at].chain = crate::routes::Chain::default();
        world.units[at].goal = goal(6, Point::exact(6.25, 6.75, 0.0));
        world.place_path(index, &[(5, 6), (6, 6)], (6, 6));
        world.steer(index);
        let walked = world.units[at];
        let (heading, toward) = (walked.yaw, crate::scalar::atan2(-0.75, 0.25));
        assert!((heading - toward).abs() < 1.0e-4, "toward the point: {heading} {toward}");
    }

    /// A 64-tile map whose tile class 1 fighters (class 1, made fast) cannot cross.
    fn walled() -> Fixture {
        let mut fixture = Fixture::sized(SIDE / 2);
        fixture.classes[1].passes[1] = false;
        fixture.classes[1].maximum_velocity = 4.0;
        fixture
    }

    /// The world on `fixture` with a wall of class-1 tiles down x = 32, open only at y = 58.
    fn walled_world(fixture: &mut Fixture) -> World<'_> {
        let mut world = fixture.world(5);
        for y in 2..SIDE - 2 {
            if y != 58 {
                assert!(world.map.set_class(32, y, 1), "a tile on the map");
            }
        }
        world
    }

    /// Orders a fighter from (20, 30) to (44, 30), across the wall, and plays `ticks` ticks,
    /// recording each tick's checksum and whether the fighter's search still waited.
    fn cross(fixture: &mut Fixture, ticks: u32) -> (Vec<u64>, Vec<bool>, (u32, u32)) {
        let mut world = walled_world(fixture);
        let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let action = Action::Move { unit: fighter, goal: (44, 30) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        let (mut sums, mut waiting) = (Vec::new(), Vec::new());
        for _ in 0..ticks {
            world.step();
            sums.push(world.checksum());
            waiting.push(world.path_queued(fighter));
        }
        (sums, waiting, world.unit(fighter).unwrap().tile())
    }

    /// A move across the wall: the bounded search cannot reach the far side, so the fighter
    /// walks its partial path at once while the full search waits in the queue, which delivers
    /// it ticks later (keeping 16 waypoints, it asks again on the way); the fighter goes round through the gap and arrives. Two runs give
    /// the same checksums tick for tick.
    #[test]
    fn a_long_path_arrives_ticks_after_the_request() {
        let (sums, waiting, end) = cross(&mut walled(), 1200);
        assert!(waiting[0], "the full search waits after the order's tick");
        let delivered = waiting.iter().position(|w| !*w).expect("the search finishes");
        assert!(delivered >= 2, "delivered ticks later: tick {delivered}");
        assert_eq!(end, (44, 30), "the fighter went round the wall");
        assert_eq!(cross(&mut walled(), 1200).0, sums, "one order, one game");
    }

    /// `BoundedLocalPathSearch_004a24e1` returns the bounded machine's `+0xad`, which
    /// `SearchDone` (00412274) also sets when the open list runs dry: a fighter penned in by
    /// class-1 tiles (nine tiles inside, under its cap of ten), ordered out, asks for no full
    /// search (one across the wall, whose cap ends its search, does), and its
    /// bounded path is installed (`DeliverPath_004a327e`), ending on the pen's tile nearest
    /// the goal.
    #[test]
    fn a_penned_unit_asks_for_no_full_search() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        for x in 18..23u32 {
            for y in 28..33u32 {
                if x == 18 || x == 22 || y == 28 || y == 32 {
                    assert!(world.map.set_class(x, y, 1), "a tile on the map");
                }
            }
        }
        let penned = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let free = world.spawn(1, 1, 44.5, 30.5, None).unwrap();
        for (sequence, unit) in [penned, free].into_iter().enumerate() {
            let action = Action::Move { unit, goal: (26, 30) };
            let sequence = u32::try_from(sequence).unwrap();
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        world.step();
        assert!(!world.path_queued(penned), "the pen's search settled the request");
        assert!(world.path_queued(free), "a search the cap ended asks for the full one");
        let unit = world.unit(penned).unwrap();
        let last = unit.waypoints[usize::from(unit.waypoint_count) - 1];
        assert_eq!(last, (21, 30), "the pen's tile nearest the goal");
    }

    /// The queue spends 32 expansions a tick: three searches waiting at once each get turns
    /// in order, their slice caps growing by one a turn, and every request a unit makes is
    /// remembered.
    #[test]
    fn the_queue_takes_turns_within_its_budget() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let fighters: Vec<u32> = [28.5f32, 30.5, 32.5]
            .iter()
            .map(|y| world.spawn(1, 1, 20.5, *y, None).unwrap())
            .collect();
        for (sequence, unit) in (0u32..).zip(&fighters) {
            let action =
                Action::Move { unit: *unit, goal: (44, 30 + u16::try_from(sequence).unwrap()) };
            world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
        }
        world.step();
        let queue: Vec<Request> = world.paths().queue().iter().copied().collect();
        assert_eq!(queue.len(), 3, "each search waits after its first slice");
        assert!(queue.iter().all(|r| r.turns == 1 && r.slice_cap == FIRST_SLICE));
        assert!(queue.iter().all(|r| r.search.expansions == FIRST_SLICE + 1), "16 expanded");
        // A human player's requests are not remembered (`RequestUnitPath_004a1aff`).
        assert!(world.is_human(1), "the fixture's player 1 is human");
        assert!(world.paths().history().is_empty(), "no request remembered");
        world.step();
        let after: Vec<Request> = world.paths().queue().iter().copied().collect();
        // A slice of cap 15 expands 16 nodes and counts 15: 15 then 15 is under 32, so a third
        // slice runs and all three had a turn.
        assert!(after.iter().all(|r| r.turns == 2 && r.slice_cap == FIRST_SLICE + 1));
        let spent: u32 = after.iter().map(|r| r.search.expansions).sum::<u32>() - 3 * 16;
        assert_eq!(spent, 3 * (FIRST_SLICE + 1), "three slices of sixteen");
        assert_eq!(after[0].unit, queue[0].unit, "the same order, round and round");
    }

    /// The original's queue is a deque with no limit (`RequestUnitPath_004a1aff` pushes onto
    /// its back after the first slice): 380 fighters asking at once to cross the wall all wait
    /// after one slice each, in the order they asked, where the port's old queue of 256 ran the
    /// rest to their ends at once.
    #[test]
    fn every_unit_asking_at_once_waits_its_turn() {
        let mut fixture = walled();
        fixture.make_room(512);
        fixture.parked = std::vec![path::Parked::default(); 1 << 20];
        let mut world = walled_world(&mut fixture);
        let mut fighters = Vec::new();
        for y in 22..42u16 {
            for x in 12..31u16 {
                let unit = world.spawn(1, 1, f32::from(x) + 0.5, f32::from(y) + 0.5, None);
                fighters.push(unit.unwrap());
            }
        }
        assert!(fighters.len() > 256, "more than the old bound");
        for id in &fighters {
            let index = world.index_of(*id).unwrap();
            world.request_path(index, (44, 30));
        }
        let queue = world.paths().queue();
        let units: Vec<u32> = queue.iter().map(|r| r.unit).collect();
        assert_eq!(units, fighters, "each waits, in the order asked");
        assert!(queue.iter().all(|r| r.turns == 1 && r.search.expansions == FIRST_SLICE + 1));
    }

    /// Where the waiting searches' records lie changes no search: three fighters crossing the
    /// wall at once walk the same, tick for tick, in storages of many sizes that hold their
    /// searches packed, whatever is left at the end when a search is moved there, as in one
    /// that never fills. A search moved to a tail with room for its records but not for its
    /// next slice's used to end where it had got (mixed game 1115, tick 4169).
    #[test]
    fn a_full_tail_ends_no_waiting_search() {
        let play = |records: usize| {
            let mut fixture = walled();
            fixture.parked = std::vec![path::Parked::default(); records];
            let mut world = walled_world(&mut fixture);
            for (sequence, y) in (0u32..).zip([28, 30, 32u16]) {
                let unit = world.spawn(1, 1, 20.5, f32::from(y) + 0.5, None).unwrap();
                let action = Action::Move { unit, goal: (44, y) };
                world.submit(Command { tick: 0, player: 1, sequence, action }).unwrap();
            }
            let mut sums = Vec::new();
            for _ in 0..160 {
                world.step();
                sums.push(world.checksum());
            }
            sums
        };
        let roomy = play(1 << 20);
        for records in (12_000..13_600).step_by(50) {
            assert!(play(records) == roomy, "{records} records");
        }
    }

    /// The queue is a ring: requests taken from the front and pushed at the back wrap round
    /// its end and keep their order, one taken from the middle closes the gap behind it, and
    /// the index of waiting units follows every push and take.
    #[test]
    fn the_queue_wraps_round_in_order() {
        let mut manager = Manager::default();
        let request = |unit: u32| Request { unit, slot: unit % 7, ..Request::default() };
        for unit in 1..=5 {
            manager.push_back(request(unit));
        }
        // Turn the ring past its end: each front request goes to the back.
        for _ in 0..REQUESTS_MAX + 3 {
            let front = manager.take(0);
            manager.push_back(front);
        }
        // 65,539 turns of five requests leave the ring turned by four.
        let order: Vec<u32> = manager.queue().iter().map(|r| r.unit).collect();
        assert_eq!(order, [5, 1, 2, 3, 4], "turned round, in order");
        assert!(manager.queue().get(1).is_some_and(|r| r.unit == 1));
        assert_eq!(manager.find(2), Some(2));
        let taken = manager.take(1);
        assert_eq!(taken.unit, 1, "the second one");
        let order: Vec<u32> = manager.queue().iter().map(|r| r.unit).collect();
        assert_eq!(order, [5, 2, 3, 4], "the gap closed behind it");
        assert!(!manager.queued_at(1, 1) && manager.queued_at(2, 2), "the index follows");
        assert_eq!(manager.find(1), None);
    }

    /// A unit's death drops its waiting search at once (`EEComplexUnit::Kill` 005ed43f calls
    /// `RemoveUnitRequests_004a35aa`), so the queue is one shorter before its next turn.
    #[test]
    fn a_dying_unit_leaves_the_queue_at_once() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let first = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let second = world.spawn(1, 1, 20.5, 32.5, None).unwrap();
        for id in [first, second] {
            let index = world.index_of(id).unwrap();
            world.request_path(index, (44, 30));
        }
        assert_eq!(world.paths().queue().len(), 2, "both wait");
        let index = world.index_of(first).unwrap();
        world.units[crate::map::index(index)].hit_points = 0;
        world.kill(index);
        assert!(!world.path_queued(first), "its search went with it");
        assert_eq!(world.paths().queue().len(), 1, "the other waits on");
        assert!(world.path_queued(second));
    }

    /// A save taken while a search waits loads into a world where the unit asks again: the
    /// search waits anew from where the unit stands, and two such loads play on alike.
    #[test]
    fn a_waiting_search_is_asked_again_after_a_load() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let action = Action::Move { unit: fighter, goal: (44, 30) };
        world.submit(Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        assert_eq!(world.path_goal(fighter), Some((44, 30)), "waiting at the save");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let (mut first, mut second) = (walled(), walled());
        let (mut a, mut b) = (walled_world(&mut first), walled_world(&mut second));
        crate::save::load(&mut a, &bytes[..length]).unwrap();
        crate::save::load(&mut b, &bytes[..length]).unwrap();
        assert_eq!(a.path_goal(fighter), Some((44, 30)), "asked again");
        assert_eq!(a.paths().queue().get(0).unwrap().turns, 1, "a fresh search, one slice run");
        assert!(a.unit(fighter).unwrap().waypoints_left() > 0, "a bounded path at once");
        // A human's requests leave no history, saved or asked again.
        assert!(world.paths().history().is_empty() && a.paths().history().is_empty());
        for _ in 0..1200 {
            a.step();
            b.step();
            crate::digest::assert_alike(&a, &b);
        }
        assert_eq!(a.unit(fighter).unwrap().tile(), (44, 30), "and it still arrives");
    }

    /// A graph search's cap drops to 3 a tile for a watched unit asking again for the goal it
    /// last asked for, but not once the ten-second scan has run: it forgets every request, the
    /// newest too (`ScanDuplicateRequests_004a3a54` ends at 004a3e05 by emptying the history).
    /// Hunt game 20001: a citizen asked at 367.5 s and again at 370.2 s, the scan at 369.8 s
    /// between them, and NeoEE's search had the full cap.
    #[test]
    fn the_history_caps_graph_searches_until_the_scan_graph_searches() {
        let mut manager = Manager::default();
        for (unit, at) in [(1u32, 100u32), (2, 6_000), (1, 9_000)] {
            manager.remember(Entry { unit, goal: (4, 5), milliseconds: at });
        }
        let request = Entry { unit: 1, goal: (4, 5), milliseconds: 10_000 };
        assert_eq!(manager.graph_search_cap(10_000, request, 20, (false, true)), 60);
        assert_eq!(manager.graph_search_cap(10_000, request, 20, (false, false)), 20 * 75);
        let elsewhere = Entry { goal: (7, 7), ..request };
        assert_eq!(manager.graph_search_cap(10_000, elsewhere, 20, (true, true)), 20 * 40);
        assert_eq!(manager.graph_search_cap(10_000, request, 200, (false, false)), 200 * 110);
        manager.scan(10_000);
        assert!(manager.history().is_empty(), "the scan forgets the newest request too");
        assert_eq!(manager.graph_search_cap(10_000, request, 20, (true, true)), 20 * 40);
    }

    /// A game loaded past 2^24 ms rebuilds its whole-millisecond clock from the file's `f32`,
    /// which can stand a millisecond below the clock its newest requests were stamped with: a
    /// request then is remembered behind them (once this asserted), and the scan, walking from
    /// the newest as the original's does, stops at the first entry no newer than the cutoff, so
    /// an older-stamped one before it still counts.
    #[test]
    fn a_loaded_clock_a_millisecond_back_is_remembered() {
        let mut manager = Manager::default();
        let late = 16_777_293u32;
        for (unit, at) in [(1u32, late - 6_000), (2, late - 5_000), (3, late)] {
            manager.remember(Entry { unit, goal: (4, 5), milliseconds: at });
        }
        manager.remember(Entry { unit: 4, goal: (4, 5), milliseconds: late - 1 });
        assert_eq!(manager.history().len(), 4, "remembered behind the newer one");
        let from = Manager::newer_from(manager.history(), late - 1 + 500 - HISTORY_MILLISECONDS);
        let left: Vec<u32> = manager.history()[from..].iter().map(|e| e.unit).collect();
        assert_eq!(left, [2, 3, 4], "the walk from the newest stops at the first old one");
    }

    /// A found path of `tiles`, start first, with `total` tiles in all.
    fn found(tiles: &[(u32, u32)], total: u32) -> Found {
        let mut found = Found {
            outcome: Outcome::Reached,
            end: *tiles.last().unwrap(),
            tiles: [(0, 0); PATH_TILES],
            length: u32::try_from(tiles.len()).unwrap(),
            total,
            expansions: 0,
            settled: false,
        };
        found.tiles[..tiles.len()].copy_from_slice(tiles);
        found
    }

    /// The fighter at (20, 30) with waypoints east along row 30 to x = 23.
    fn walking(world: &mut World<'_>) -> u32 {
        let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        world.place_path(index, &[(20, 30), (21, 30), (22, 30), (23, 30)], (23, 30));
        assert_eq!(world.unit(fighter).unwrap().waypoints_left(), 3);
        index
    }

    fn waypoints(world: &World<'_>, index: u32) -> Vec<(u16, u16)> {
        let unit = world.units()[crate::map::index(index)];
        unit.waypoints[usize::from(unit.waypoint_next)..usize::from(unit.waypoint_count)].to_vec()
    }

    /// `InstallDeliveredPath`'s re-plan: a long path delivered to a walking unit is searched
    /// again from where the unit stands to its tenth tile, and that search, joined to the
    /// rest, replaces the unit's waypoints; the old waypoints are not kept. A short path
    /// delivered to a unit beside its next waypoint is appended after them instead, its start
    /// dropped where it repeats their last. Either way the unit is stopped first (`StopMoving`
    /// at 004a30da and 004a24d6), so what it was blocked before the path came is forgotten.
    #[test]
    fn a_delivered_path_is_searched_again_near_the_unit() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        // A path from (23, 30) north then east: its tenth tile is (23, 21).
        let mut tiles: Vec<(u32, u32)> = (0..10).map(|k| (23, 30 - k)).collect();
        tiles.extend((24..30).map(|x| (x, 21)));
        world.unit_mut(index).blocked_ms = 375.0;
        world.install(index, &found(&tiles, 16));
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 0.0, "stopped first");
        let path = waypoints(&world, index);
        assert_eq!(path.last(), Some(&(29, 21)), "the rest of the found path");
        assert_eq!(path[path.len() - 7], (23, 21), "joined at the tenth tile");
        assert_ne!(path[0], (21, 30), "searched again from the unit, not appended");
        assert!(
            path.windows(2).all(|w| w[0].0.abs_diff(w[1].0) <= 1 && w[0].1.abs_diff(w[1].1) <= 1)
        );
        // A short path: appended after the waypoints, its start on their last one dropped.
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        world.unit_mut(index).blocked_ms = 375.0;
        world.install(index, &found(&[(23, 30), (24, 30), (25, 30)], 3));
        assert_eq!(world.units()[crate::map::index(index)].blocked_ms, 0.0, "stopped first");
        let expected = [(21, 30), (22, 30), (23, 30), (24, 30), (25, 30)];
        assert_eq!(waypoints(&world, index), expected, "appended");
    }

    /// The found path's tenth tile taken since: the search again from the unit ends beside it,
    /// which counts as found, but does not join there, so the fallback joins it where it ended
    /// with the short path in twice (004a2f55, 004a2fa9). NeoEE laid such a path for a computer
    /// player's tank in emulator game 30004, tick 6519, and turned it round at its first end.
    #[test]
    fn a_short_path_ended_beside_its_target_is_laid_twice() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        world.map.add_blocker((20, 21), 1, false);
        // North from the unit's tile: the tenth tile is the blocked one.
        let tiles: Vec<(u32, u32)> = (0..16).map(|k| (20, 30 - k)).collect();
        world.install(index, &found(&tiles, 16));
        let first = (22..30).rev().map(|y| (20, y));
        let again = (15..31).rev().map(|y| (20, y));
        let expected: Vec<(u32, u32)> = first.chain(again).collect();
        assert_eq!(world.waypoints_of(index).tiles(), expected, "there, back, and on");
    }

    /// `AppendWaypoints` (004a239f) copies the waypoints left as they stand, their points and
    /// heights, before the path: one off its tile's centre (the point an earlier path was
    /// snapped to) stays there when a path that does not start on it is appended, and the
    /// lengths run through it.
    #[test]
    fn an_appended_path_keeps_the_waypoints_points() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        world.move_path_end(index, [23.25, 30.75, 0.5]);
        world.install(index, &found(&[(24, 30), (25, 30)], 2));
        let expected = [(21, 30), (22, 30), (23, 30), (24, 30), (25, 30)];
        assert_eq!(waypoints(&world, index), expected, "appended");
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.waypoint_ahead(&unit, 2), [23.25, 30.75, 0.5], "where it was");
        assert_eq!(world.waypoint_ahead(&unit, 3), [24.5, 30.5, 0.0], "a searched tile's centre");
        let step = crate::unit_paths::segment([24.5, 30.5, 0.0], [23.25, 30.75, 0.5]);
        let lengths = unit.waypoint_lengths;
        assert_eq!(lengths[3], lengths[2] + step, "measured from the point");
        // Starting on the last one's tile, the path's own start takes its place.
        let index = walking(&mut world);
        world.move_path_end(index, [23.25, 30.75, 0.5]);
        world.install(index, &found(&[(23, 30), (24, 30)], 2));
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(world.waypoint_ahead(&unit, 2), [23.5, 30.5, 0.0], "its tile's centre");
    }

    /// `TrimPath` (004a2214) cuts nothing, as it compares a tile centre's y with a whole tile's: a
    /// path that comes back over the unit's own tile is laid whole behind the bounded path when
    /// the search from the unit does not reach its tenth tile, the unit's waypoints kept.
    #[test]
    fn a_path_over_the_unit_is_not_trimmed() {
        let mut fixture = walled();
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        // Back from (23, 30) over the unit's (20, 30): under ten tiles, so searched again from
        // the unit to the end, (17, 30), and joined there: the bounded search alone.
        let tiles: Vec<(u32, u32)> = (0..7).map(|k| (23 - k, 30)).collect();
        world.install(index, &found(&tiles, 7));
        assert_eq!(waypoints(&world, index), [(19, 30), (18, 30), (17, 30)], "searched again");
        // Appended, the path is walked whole: out to (23, 30) and back over (20, 30).
        let mut world = walled_world(&mut fixture);
        let index = walking(&mut world);
        let mut route = Route::new();
        tiles.iter().for_each(|t| route.push(*t));
        world.append_and_push(index, &route, 7);
        let out = [(21, 30), (22, 30), (23, 30)];
        let back = [(22, 30), (21, 30), (20, 30), (19, 30), (18, 30), (17, 30)];
        assert_eq!(waypoints(&world, index), [&out[..], &back[..]].concat(), "laid whole");
    }

    /// The bounded search's radius grows by one for each search waiting, to 14 at ten, and is 11
    /// for more (004a25ce: `cmp edx, 0xa; jle`, else `0xb`).
    #[test]
    fn the_radius_follows_the_queue() {
        assert_eq!([0, 7, 8, 10, 11, 600].map(queue_radius), [4, 11, 12, 14, 11, 11]);
    }

    /// The ten-second scan counts a unit's repeated requests for one goal into the repeats
    /// (a new pair at its count, a known one one more), and the thirty-second sweep picks the
    /// units counted past seven, in id order, then forgets them all.
    #[test]
    fn repeated_requests_are_counted_and_swept() {
        let mut manager = Manager::default();
        for at in 0..3u32 {
            manager.remember(Entry { unit: 9, goal: (4, 5), milliseconds: 6_000 + at });
        }
        manager.remember(Entry { unit: 2, goal: (1, 1), milliseconds: 7_000 });
        manager.remember(Entry { unit: 2, goal: (1, 1), milliseconds: 7_001 });
        manager.remember(Entry { unit: 5, goal: (1, 1), milliseconds: 7_002 });
        manager.scan(10_000);
        let counts: Vec<(u32, u32)> = manager.repeats().iter().map(|r| (r.unit, r.count)).collect();
        assert_eq!(counts, [(2, 2), (9, 3)], "pairs asked more than once, in unit order");
        for _ in 0..5 {
            manager.remember(Entry { unit: 9, goal: (4, 5), milliseconds: 9_000 });
            manager.remember(Entry { unit: 9, goal: (4, 5), milliseconds: 9_000 });
            manager.scan(10_000);
        }
        assert_eq!(manager.repeats()[1].count, 8, "one more a scan");
        assert_eq!(manager.sweep(), 1);
        assert_eq!(manager.handed[0], 9, "only the unit past seven");
        assert!(manager.repeats().is_empty(), "the sweep forgets them");
    }

    /// A human player's fighter ordered again and again across the wall to the same tile is
    /// never counted, as its requests are not remembered (`RequestUnitPath_004a1aff`), so the
    /// sweeps run and hand nothing over; a computer player's is counted and swept
    /// (`a_swept_unit_is_listed_by_its_computer_player`). Two runs agree.
    #[test]
    fn a_human_asking_again_and_again_is_not_counted() {
        let run = || {
            let mut fixture = walled();
            let mut world = walled_world(&mut fixture);
            let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let mut sums = Vec::new();
            for tick in 0..700u32 {
                if tick % 10 == 0 {
                    let action = Action::Move { unit: fighter, goal: (44, 30) };
                    let command = Command { tick, player: 1, sequence: tick, action };
                    world.submit(command).unwrap();
                }
                world.step();
                sums.push(world.checksum());
            }
            (sums, world.paths().repeats().to_vec(), world.paths().sweep_at)
        };
        let (sums, repeats, sweep_at) = run();
        assert!(sweep_at > 30_000, "the sweep ran");
        assert!(repeats.is_empty(), "a human's requests are not counted");
        assert_eq!(run().0, sums, "one order stream, one game");
    }

    /// `MergeWaypoints` 004a2034: a local path from (10, 10) to (12, 12) meets the unit's
    /// waypoints at (12, 12), the second of four; the two beyond follow it, nearest first. A
    /// path meeting none is left alone.
    #[test]
    fn waypoints_beyond_the_meeting_tile_follow_a_local_path() {
        let waypoints = [(11u16, 10u16), (12, 12), (13, 13), (14, 14)];
        let mut path = [(0u32, 0u32); 8];
        path[..3].copy_from_slice(&[(10, 10), (11, 11), (12, 12)]);
        // The last waypoint off its tile's centre: joined, it keeps its point and height.
        let mut ahead = waypoints.map(|(x, y)| [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0]);
        ahead[3] = [14.25, 14.75, 0.5];
        let mut points = [[0.0f32; 3]; 8];
        let own = (&waypoints[..], &ahead[..]);
        assert_eq!(merge_waypoints((&mut path, &mut points), 3, own), 5);
        assert_eq!(path[..5], [(10, 10), (11, 11), (12, 12), (13, 13), (14, 14)]);
        assert_eq!(points[3..5], [[13.5, 13.5, 0.0], [14.25, 14.75, 0.5]], "their own points");
        let mut apart = [(30u32, 30u32), (31, 31), (0, 0)];
        assert_eq!(
            merge_waypoints((&mut apart, &mut points[..3]), 2, own),
            2,
            "no meeting, no merge"
        );
    }

    /// Waypoints past the longest path stop the game: the original's vector takes them.
    #[test]
    #[should_panic(expected = "a path is full: 3 tiles, 3 fit")]
    fn waypoints_past_the_longest_path_stop_the_game() {
        let waypoints = [(11u16, 10u16), (12, 12), (13, 13), (14, 14)];
        let ahead = waypoints.map(|(x, y)| [f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0]);
        let mut full = [(10u32, 10u32), (12, 12), (0, 0)];
        let mut points = [[0.0f32; 3]; 3];
        merge_waypoints((&mut full, &mut points), 2, (&waypoints, &ahead));
    }

    /// The thirty-second sweep's hand-over (slot 43): a computer player's fighter ordered again
    /// and again across the wall is handed to its player at the sweep, and the computer player
    /// lists it (0043f4ed, `+0xb7c`), folding it into its hash. Two runs agree.
    #[test]
    fn a_swept_unit_is_listed_by_its_computer_player() {
        let run = || {
            let mut fixture = walled();
            let mut world = walled_world(&mut fixture);
            let fighter = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let attributes =
                [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
            let roster = crate::computer::Roster {
                citizen: 2,
                town_center: 4,
                house: None,
                barracks: None,
                soldiers: [Some(1), None, None, None],
            };
            let mut computers = crate::computer::Computers::new(
                &world,
                1 << 1,
                &attributes,
                roster,
                crate::computer::Difficulty::Medium,
            );
            let mut handed_at = None;
            for tick in 0..640u32 {
                if tick % 10 == 0 {
                    let action = Action::Move { unit: fighter, goal: (44, 30) };
                    world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
                }
                world.step();
                if world.paths().handed().contains(&fighter) {
                    handed_at = Some(world.tick());
                }
                computers.take_swept_for_test(&mut world);
            }
            // The timers run only on a tick with a search waiting: the first from 30 s on.
            let at = handed_at.expect("handed at the sweep");
            assert!((600..610).contains(&at), "the thirty-second sweep: tick {at}");
            let swept: Vec<u32> = computers.swept_for_test(&world, 1).collect();
            assert_eq!(swept, [fighter], "listed once");
            computers.hash(0)
        };
        assert_eq!(run(), run());
    }

    /// A stuck citizen that dies before the sweep is handed over all the same (004a3e19 only
    /// looks its id up, 0043f4ed asks nothing), and its orders gone with it, it counts one where
    /// it lies (0046fd28), not five at the point it was sent to. Sea game 810, tick 13,161.
    #[test]
    fn a_dead_unit_is_swept_and_counts_where_it_lies() {
        let mut fixture = walled();
        fixture.classes[1].unit_class = 6;
        let mut world = walled_world(&mut fixture);
        let pair = [30.5f32, 28.5].map(|y| world.spawn(1, 1, 20.5, y, None).unwrap());
        let attributes = [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
        let roster = crate::computer::Roster { citizen: 1, town_center: 4, ..Default::default() };
        let medium = crate::computer::Difficulty::Medium;
        let mut computers =
            crate::computer::Computers::new(&world, 1 << 1, &attributes, roster, medium);
        let mut handed = Vec::new();
        for tick in 0..640u32 {
            for (at, unit) in pair.into_iter().enumerate() {
                if tick % 10 == 0 && world.unit(unit).is_some_and(|u| u.alive) {
                    let action = Action::Move { unit, goal: (44, 30) };
                    let sequence = tick + u32::try_from(at).unwrap();
                    world.submit(Command { tick, player: 1, sequence, action }).unwrap();
                }
            }
            if tick == 595 {
                let index = world.index_of(pair[0]).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            }
            world.step();
            if !world.paths().handed().is_empty() {
                handed.extend_from_slice(world.paths().handed());
                let dead = world.unit(pair[0]).expect("not off the world yet");
                assert!(!dead.alive, "dead by the sweep");
                let hit = crate::computer::respond::swept_hit(&world, pair[0]).expect("counted");
                let tile = (u32::from(hit.1.0), u32::from(hit.1.1));
                assert_eq!((hit.0, tile, hit.3), (1, dead.tile(), 1), "one, where it lies");
                computers.take_swept_for_test(&mut world);
                break;
            }
            computers.take_swept_for_test(&mut world);
        }
        assert!(handed.contains(&pair[0]), "the dead one handed over");
        assert!(computers.swept_for_test(&world, 1).eq(handed), "listed as handed");
    }
}
