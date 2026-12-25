//! A group's own route (`notes/movement.md` 4.1.7): at the end of a move, the group's members
//! are clustered, each cluster asks the sub-sector graph for one route from its first member to
//! the move's goal, and the route's sub-sectors become auto waypoints pushed in front of every
//! member's goal, each at the member's slot of the formation laid out there again.
//!
//! **Asking** (`EEActiveGroup::RequestClusterPaths_005db4b8`, slot 16; slot 17 passes every
//! member): the goal's point floored to a tile; the members clustered by
//! `MakeClusters_005f70a3(members, out, 10, 1)`; then from the last cluster to the first,
//! `EEGroup::RequestPath_005f670a` with the cluster's first member's tile. `IssueMoveGoals`
//! asks for every member after the goals, or, on a shifted move with a member that had no
//! goal, for the members given fresh goals (005dcdc5..005dce0a).
//!
//! **Clusters** (`MakeClusters_005f70a3`, the distance squared to 100): the members from the
//! last. A building (class slot 21) joins the list of its tile's area id (`GetTileAreaId_00412f4c`
//! through `FUN_0041e111`, 0 off the map), a flier (class flag `+0x5d4` bit 0) its own lists'
//! one (types 3 and 2); any other takes its class's allowance (slot 10, the 17 bytes of
//! `EEUnitClass::BuildTileAllowanceTable` 0061e60c, [`crate::routes::allowance`]) and joins the
//! first type-1 cluster from the last with the same bytes whose box (top, left, right, bottom
//! tiles) holds its tile (`FUN_0040ddc6`), or whose centre (`FUN_0045f734`, each half truncated)
//! or nearest corner (`FUN_005f82b4`: (left, bottom), (left, top), (right, bottom), (right,
//! top), a strictly nearer one taking it) lies within the distance (`FUN_00409914`, at most),
//! growing the box (`FUN_004164ef`); else it starts one at its tile. The type-1 clusters come
//! first in the order made, then the buildings' lists, then the fliers', each by area id. A
//! type 2 or 3 cluster keeps a zeroed allowance, so its query enters nothing: it ends at once,
//! with no route unless the goal shares the start's sub-sector.
//!
//! **The request** (`RequestPath_005f670a`): the cluster's member ids, last first, kept with a
//! route query (`QueueRouteQuery_004a15e7`, [`World::group_route_query`]: no unit, the owner,
//! the two tiles, the cluster's allowance, slice 15, the usual cap), numbered by the path
//! manager's counter (`+0xd0`). Done at once (`+0x4c`), it is handed on (slot 14) there and
//! then; else it waits in the group's map by its number, and the owner's upkeep
//! (`EEActiveGroup::RemoveInvalidUnits` 005df36c, `MoveAlongFoundPaths_005f7699`) hands each one
//! done on, in that order. Done, the request holds the route's sub-sectors' tiles (`+0x3c`,
//! `+0x40`), start first (`CreateAutoWaypointGoals_004a26e3` with no unit).
//!
//! **Handing on** (`EEGroup::BuildRegionWaypoints_005f6809`, slot 14): the ids, from the last,
//! that name a living unit, not frozen, on the map and still in the group (`+0x3c`, `+0x33b`,
//! `+0x14`, slot 3). With at least two tiles in the route and a member, every tile but the first and last is
//! a waypoint, its sub-sector's tile plus 0.5 at height 0; at each, the formation's centre goes
//! there and it is laid out again (slot 2) over those members, and each member from the last
//! takes the last slot (popped while more than one is left): the slot's point when its floored
//! tile is on the map in the waypoint's region (`GetRegionAtPoint_00425f16`'s `+0x7a`), else
//! the waypoint. The formation's centre is put back after. Then each member from the last gets
//! its waypoints (`EEGroup::AssignMemberGoals_005edf6b`); with no route, an empty list.
//!
//! **A member's waypoints** (`AssignMemberGoals_005edf6b`): nothing for a member dead, held or
//! off the map. A location goal (or a heal goal, one by its class) at the head gets path mode 3 (so no longer capped); an attack
//! the player did not order takes the waypoints behind it, and only with another goal queued;
//! a head goal of another kind takes them only in Idle (5000). Queue 0 must hold a goal whose
//! last is not itself an auto waypoint. With two waypoints or more, up to three at the start
//! whose sector is within one of the unit's (`FUN_00425fd4`, squared distance below 2) are
//! skipped, and the rest, from the last, become auto-waypoint location goals (`+0x32`, the
//! head's `+0x1c`, path mode 0) pushed in front (or in at place 1, behind the attack, before any
//! that wait there already). With none pushed in front, a location head goal not on the unit's tile, nor at the end of its
//! path, takes path mode 4; then (or with waypoints) the unit enters PrepareToMove (8000).
//!
//! The port keeps the waypoints as the unit's auto-waypoint chain (`crate::routes::Chain`) with
//! exact points.
//!
//! **A member leaving** ([`World::leave_cluster_request`]): its id goes from the request, which
//! is cancelled with its search once it names nobody.
//!
//! Bounds **[port]**, none of them the original's, so past any the game stops: [`REQUESTS_MAX`]
//! requests at once with [`POOL_MAX`] members between them, [`ROUTE_MAX`] tiles a route,
//! [`LIST_MAX`] waypoints a member. A request waiting at a save is lost, as the graph searches are.

use crate::active_groups::NO_GROUP;
use crate::behavior::{Goal, Point, Target, action};
use crate::routes::CHAIN_MAX;
use crate::subsectors::KINDS;
use crate::world::World;

/// Requests waiting at once **[port]**. One order can ask for a cluster a member
/// (`crate::group_move::MEMBERS_MAX`), and eight armies' long routes wait side by side; the most
/// seen is 8. The original's map takes any number, so one more stops the game, as do one member
/// more than [`POOL_MAX`] and one tile more than [`ROUTE_MAX`].
pub const REQUESTS_MAX: usize = 1280;
/// The members' ids all the waiting requests keep together **[port]**: eight players' whole
/// populations. A list a request would make the table, and the world with it, 8 MB. The most
/// seen is 20.
pub const POOL_MAX: usize = 8 * MEMBERS_MAX;
/// The tiles a request's route keeps **[port]**; the most seen is 20.
pub const ROUTE_MAX: usize = 256;
/// The most members of a group.
const MEMBERS_MAX: usize = crate::group_move::MEMBERS_MAX;
/// The waypoints kept for one member **[port]**: one more stops the game. The most seen is 17,
/// and a unit's own longest route 39.
pub const LIST_MAX: usize = 3 + CHAIN_MAX;
/// `MakeClusters`'s distance (10), squared since its fourth argument is set.
const CLUSTER_DISTANCE_SQUARED: i32 = 100;
/// The leading waypoints a member may skip (`AssignMemberGoals`: while the count is below 3).
const SKIPPED_MAX: u32 = 3;

const _: () = assert!(ROUTE_MAX <= u16::MAX as usize);
const _: () = assert!(MEMBERS_MAX <= u16::MAX as usize);
const _: () = assert!(REQUESTS_MAX >= MEMBERS_MAX, "an order of lone members");

/// One request (`QueueRouteQuery_004a15e7`'s 0x50 bytes with `EEGroup`'s wrapper, 0x34): its
/// number (0 for a free entry), its player, its group (a slot plus one; [`NO_GROUP`] once the
/// group ended), whether its search is done, where its members' ids (last first,
/// [`Requests::members`]) lie, and the route's tiles, start first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub(crate) id: u32,
    pub(crate) player: u8,
    pub(crate) group: u16,
    pub(crate) done: bool,
    pub(crate) member_first: u32,
    pub(crate) member_count: u16,
    pub(crate) route: [(u16, u16); ROUTE_MAX],
    pub(crate) route_length: u16,
}

impl Request {
    pub const FREE: Request = Request {
        id: 0,
        player: 0,
        group: NO_GROUP,
        done: false,
        member_first: 0,
        member_count: 0,
        route: [(0, 0); ROUTE_MAX],
        route_length: 0,
    };
}

/// The requests waiting, the end of the entries in use (every entry from it on is free, so
/// that nothing walks them), and the path manager's counter (`+0xd0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Requests {
    entries: [Request; REQUESTS_MAX],
    end: u16,
    /// The requests' members, a stretch each, up to `pool_used`; a freed request's stretch
    /// stays until the pool is packed.
    pool: [u32; POOL_MAX],
    pool_used: u32,
    pub(crate) next_id: u32,
}

impl Requests {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Requests = Requests {
        entries: [Request::FREE; REQUESTS_MAX],
        end: 0,
        pool: [0; POOL_MAX],
        pool_used: 0,
        next_id: 1,
    };

    /// The entries in use, with the free ones between them.
    pub(crate) fn held(&self) -> &[Request] {
        &self.entries[..usize::from(self.end)]
    }

    /// [`Requests::held`], to change.
    pub(crate) fn held_mut(&mut self) -> &mut [Request] {
        &mut self.entries[..usize::from(self.end)]
    }

    /// `request`'s members, last first.
    pub(crate) fn members(&self, request: &Request) -> &[u32] {
        let first = crate::map::index(request.member_first);
        let members = &self.pool[first..first + usize::from(request.member_count)];
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        assert!(members.is_empty() || first < crate::map::index(self.pool_used), "in use");
        members
    }

    /// Puts `request` with the members `ids` in the first free entry and answers its place.
    pub(crate) fn put(&mut self, request: Request, ids: &[u32]) -> usize {
        assert!(request.id != 0, "a request's number");
        assert!(ids.len() <= MEMBERS_MAX, "a bounded group");
        let free = self.held().iter().position(|r| r.id == 0).unwrap_or(usize::from(self.end));
        assert!(free < REQUESTS_MAX, "the group requests are full: {free}, {REQUESTS_MAX} fit");
        if crate::map::index(self.pool_used) + ids.len() > POOL_MAX {
            self.pack();
        }
        let first = crate::map::index(self.pool_used);
        assert!(
            first + ids.len() <= POOL_MAX,
            "the group requests' members are full: {first} held, {} more, {POOL_MAX} fit",
            ids.len()
        );
        self.pool[first..first + ids.len()].copy_from_slice(ids);
        let count = u16::try_from(ids.len()).expect("a bounded group");
        assert_eq!(self.entries[free].id, 0, "a free entry");
        self.entries[free] =
            Request { member_first: self.pool_used, member_count: count, ..request };
        self.pool_used += u32::from(count);
        self.end = self.end.max(u16::try_from(free + 1).expect("a bounded table"));
        free
    }

    /// Packs the waiting requests' members together, dropping the freed ones'.
    #[allow(clippy::large_stack_arrays, reason = "a full pool alone packs, no allocation")]
    fn pack(&mut self) {
        let from = self.pool;
        let mut used = 0;
        for request in &mut self.entries[..usize::from(self.end)] {
            if request.id == 0 {
                continue;
            }
            let (first, count) =
                (crate::map::index(request.member_first), usize::from(request.member_count));
            self.pool[used..used + count].copy_from_slice(&from[first..first + count]);
            request.member_first = u32::try_from(used).expect("a bounded pool");
            used += count;
        }
        assert!(used <= crate::map::index(self.pool_used), "packing only drops");
        self.pool_used = u32::try_from(used).expect("a bounded pool");
        assert!(crate::map::index(self.pool_used) <= POOL_MAX, "bounded");
    }

    /// Takes `id` from the members of the request at `at`, the later ones moving up.
    fn drop_member(&mut self, at: usize, id: u32) {
        let request = &mut self.entries[at];
        let (first, count) =
            (crate::map::index(request.member_first), usize::from(request.member_count));
        let members = &mut self.pool[first..first + count];
        let place = members.iter().position(|m| *m == id).expect("a member");
        members.copy_within(place + 1.., place);
        request.member_count -= 1;
        assert_eq!(usize::from(request.member_count), count - 1, "one fewer");
    }

    /// Draws the end back over the free entries before it.
    pub(crate) fn trim(&mut self) {
        let last = self.held().iter().rposition(|r| r.id != 0).map_or(0, |at| at + 1);
        self.end = u16::try_from(last).expect("a bounded table");
        assert!(self.held().last().is_none_or(|r| r.id != 0), "ends with one in use");
        assert!(usize::from(self.end) <= REQUESTS_MAX, "bounded");
    }

    /// What decides later play (`crate::world::fields`): the requests waiting, each at its
    /// place with its members and route up to their counts, and the counter.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        // The end follows from the entries, and where the pool keeps a list decides nothing.
        let Requests { entries: _, end: _, pool: _, pool_used: _, next_id } = self;
        let entries = self.held();
        let waiting = entries.iter().enumerate().filter(|(_, request)| request.id != 0);
        assert!(*next_id > 0, "0 numbers no request");
        assert!(entries.iter().all(|r| usize::from(r.member_count) <= MEMBERS_MAX), "bounded");
        let held = waiting.map(|(at, request)| {
            let Request {
                id,
                player,
                group,
                done,
                member_first: _,
                member_count: _,
                route,
                route_length,
            } = request;
            let members = self.members(request);
            let route = &route[..usize::from(*route_length)];
            (at, (id, player, group, done), members, route)
        });
        (next_id, crate::digest::Each(held))
    }
}

/// One cluster (`FUN_005f849a`'s 0x40 bytes): its type (`+0x3c`), its allowance (`+0x14`), its
/// area id (`+0x38`, types 2 and 3) and box (`+0x28..+0x34`: top, left, right, bottom).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cluster {
    kind: u8,
    kinds: [bool; KINDS],
    area: u16,
    bounds: [i32; 4],
}

/// The clusters of a member list: each cluster, and for each member in the walk's order (from
/// the last) its cluster.
struct Clusters {
    clusters: [Cluster; MEMBERS_MAX],
    count: usize,
    walked: [u32; MEMBERS_MAX],
    of: [u16; MEMBERS_MAX],
    walked_count: usize,
}

/// Whether tile `p` lies in the box or near it (005f7385..005f7483).
fn near_box(bounds: [i32; 4], p: (i32, i32)) -> bool {
    let [top, left, right, bottom] = bounds;
    let inside = !(p.0 < left || right < p.0 || p.1 < bottom || top < p.1);
    if inside {
        return true;
    }
    let squared = |a: (i32, i32)| (a.0 - p.0) * (a.0 - p.0) + (a.1 - p.1) * (a.1 - p.1);
    let centre = ((right - left) / 2 + left, (top - bottom) / 2 + bottom);
    if squared(centre) <= CLUSTER_DISTANCE_SQUARED {
        return true;
    }
    let corners = [(left, bottom), (left, top), (right, bottom), (right, top)];
    let mut nearest = corners[0];
    for corner in &corners[1..] {
        if squared(*corner) < squared(nearest) {
            nearest = *corner;
        }
    }
    assert!(left <= right && bottom <= top, "a box");
    squared(nearest) <= CLUSTER_DISTANCE_SQUARED
}

/// Whether a unit class clusters by area as a building (class slot 21, true for the vtables of
/// unit classes 2, 19, 24, 25 and 29) or as a flier (class flag `+0x5d4` bit 0).
fn mapped(unit_class: i32) -> (bool, bool) {
    let building = matches!(unit_class, 2 | 19 | 24 | 25 | 29);
    let flies = !building && crate::animation::AIR_CLASSES.contains(&unit_class);
    assert!(!(building && flies), "one list");
    assert!(!flies || crate::animation::AIR_CLASSES.contains(&unit_class));
    (building, flies)
}

/// The tile of a member off the map (`+0x1c`, `+0x20` after `TakeUnitOffMap_005ef8a8`).
const OFF_MAP_TILE: (i32, i32) = (-10_000, -10_000);

/// A tile coordinate floored from a float (`ROUND`, then one less when above).
fn floor(value: f32) -> i32 {
    let floored = crate::closest_tile::floor(value);
    assert!(floored <= i64::from(i32::MAX) && floored >= i64::from(i32::MIN), "a tile");
    i32::try_from(floored).expect("checked")
}

impl World<'_> {
    /// `MakeClusters_005f70a3(members, out, 10, joining)` over the units at `members`
    /// (indices). With `joining` clear (the fourth argument 0, 005f7385), a member joins the
    /// last type-1 cluster of its allowance wherever that cluster stands.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn make_clusters(&self, members: &[u32], joining: bool) -> Clusters {
        let mut out = Clusters {
            clusters: [Cluster::default(); MEMBERS_MAX],
            count: 0,
            walked: [0; MEMBERS_MAX],
            of: [0; MEMBERS_MAX],
            walked_count: 0,
        };
        // The buildings' and fliers' lists by area id: which area, which type, in key order.
        let mut lists = [(0u16, 0u8); MEMBERS_MAX];
        let mut list_count = 0;
        let mut list_of = [None; MEMBERS_MAX];
        for (walk, &index) in members.iter().rev().enumerate() {
            let unit = self.units()[crate::map::index(index)];
            let class = self.class_of(&unit);
            let tile = unit.tile();
            out.walked[walk] = index;
            let (building, flies) = mapped(class.unit_class);
            if building || flies {
                let key = (self.area_at(tile), if building { 3 } else { 2 });
                let at = lists[..list_count].iter().position(|l| *l == key).unwrap_or_else(|| {
                    lists[list_count] = key;
                    list_count += 1;
                    list_count - 1
                });
                list_of[walk] = Some(at);
                continue;
            }
            let gate_family = self.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
            let kinds = crate::routes::allowance(self.kind(unit.owner, unit.class), gate_family);
            let p = if unit.held {
                OFF_MAP_TILE
            } else {
                (i32::try_from(tile.0).expect("a tile"), i32::try_from(tile.1).expect("a tile"))
            };
            let joined = (0..out.count).rev().find(|at| {
                let cluster = &out.clusters[*at];
                cluster.kinds == kinds && (!joining || near_box(cluster.bounds, p))
            });
            let at = joined.unwrap_or_else(|| {
                out.clusters[out.count] =
                    Cluster { kind: 1, kinds, area: 0, bounds: [p.1, p.0, p.0, p.1] };
                out.count += 1;
                out.count - 1
            });
            let bounds = &mut out.clusters[at].bounds;
            *bounds =
                [bounds[0].max(p.1), bounds[1].min(p.0), bounds[2].max(p.0), bounds[3].min(p.1)];
            out.of[walk] = u16::try_from(at).expect("a bounded group");
        }
        out.walked_count = members.len();
        // The maps' clusters after the type-1 ones: the buildings' (3), then the fliers' (2),
        // each by area id.
        for kind in [3u8, 2] {
            let mut keyed = [(0u16, 0usize); MEMBERS_MAX];
            let mut keyed_count = 0;
            for (at, list) in lists[..list_count].iter().enumerate() {
                if list.1 == kind {
                    keyed[keyed_count] = (list.0, at);
                    keyed_count += 1;
                }
            }
            keyed[..keyed_count].sort_unstable();
            for &(area, list) in &keyed[..keyed_count] {
                let cluster = out.count;
                out.clusters[cluster] = Cluster { kind, area, ..Cluster::default() };
                out.count += 1;
                for (of, listed) in out.of.iter_mut().zip(&list_of[..members.len()]) {
                    if *listed == Some(list) {
                        *of = u16::try_from(cluster).expect("a bounded group");
                    }
                }
            }
        }
        assert!(out.count <= members.len(), "a cluster has a member");
        assert!(out.walked_count <= MEMBERS_MAX, "a bounded group");
        out
    }

    /// `MakeClusters_005f70a3(units, out, 0, 0)` as the computer players call it (slot 91
    /// `0045ccc3`, slot 37 `0045bfc9`): no box, so the clusters are the members' allowances (and
    /// a building's or flier's area). Both copy the members from the last (0045c31b, a vector
    /// pushed at its back) and the walk starts from the copy's last, so the first member comes
    /// first and its cluster is number 0. For each of `members` (unit indices) its cluster, in
    /// the order the clusters are made, and their count.
    pub(crate) fn clusters_by_allowance(&self, members: &[u32]) -> ([u16; MEMBERS_MAX], usize) {
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
        let mut copied = [0u32; MEMBERS_MAX];
        for (copy, member) in copied.iter_mut().zip(members.iter().rev()) {
            *copy = *member;
        }
        let clusters = self.make_clusters(&copied[..members.len()], false);
        let of = clusters.of;
        assert!(clusters.count <= members.len(), "a cluster a member at most");
        assert!(members.is_empty() || clusters.count > 0, "a member makes a cluster");
        assert!(of[..members.len()].iter().all(|c| usize::from(*c) < clusters.count), "made");
        (of, clusters.count)
    }

    /// `RequestClusterPaths_005db4b8` for group `slot`'s `members` (indices) toward the move's
    /// `goal` point.
    pub(crate) fn request_cluster_paths(&mut self, slot: u16, members: &[u32], goal: (f32, f32)) {
        if members.is_empty() || slot == NO_GROUP {
            return;
        }
        let (gx, gy) = (floor(goal.0), floor(goal.1));
        // The query brings the goal onto the map as it does the start (004a668a), so a move onto
        // a target aboard a transport, at (-10000, -10000), leads to the map's edge toward it.
        // Still off the map, there is no sub-sector to lead to **[port]**.
        let Some(goal_tile) = crate::closest_tile::snapped(self.map(), (gx.into(), gy.into()))
        else {
            return;
        };
        let player = self.moves.groups.slots[usize::from(slot - 1)].player;
        let clusters = self.make_clusters(members, true);
        for cluster in (0..clusters.count).rev() {
            let mut ids = [0u32; MEMBERS_MAX];
            let mut count = 0;
            for walk in (0..clusters.walked_count).rev() {
                if usize::from(clusters.of[walk]) == cluster {
                    ids[count] = self.units()[crate::map::index(clusters.walked[walk])].id;
                    count += 1;
                }
            }
            // The first member's tile: the walk's first of the cluster, the ids' last.
            let first = self.index_of(ids[count - 1]).expect("a member");
            let first = self.units()[crate::map::index(first)];
            // The query brings the start onto the map (`SnapPointToMapTile_004a668a` in
            // `SubsectorGraphRouteQuery` 004a1715), so off the map it is the map's tile nearest
            // (−10000, −10000).
            let start = if first.held {
                let far = (OFF_MAP_TILE.0.into(), OFF_MAP_TILE.1.into());
                crate::closest_tile::snapped(self.map(), far)
            } else {
                Some(first.tile())
            };
            // Still off the map, there is no sub-sector to start from **[port]**.
            let Some(start) = start else { continue };
            let kinds = clusters.clusters[cluster].kinds;
            self.request_group_path((player, slot), &ids[..count], (start, goal_tile), kinds);
        }
        assert!(clusters.count <= members.len(), "a cluster a member at most");
        assert!(members.len() <= MEMBERS_MAX, "a bounded group");
    }

    /// `EEGroup::RequestPath_005f670a`: a request for the cluster `ids` (last first), its query
    /// queued, handed on at once when done.
    fn request_group_path(
        &mut self,
        (player, slot): (u8, u16),
        ids: &[u32],
        tiles: ((u32, u32), (u32, u32)),
        kinds: [bool; KINDS],
    ) {
        let id = self.moves.requests.next_id;
        let request = Request { id, player, group: slot, ..Request::FREE };
        let free = self.moves.requests.put(request, ids);
        self.moves.requests.next_id = id.wrapping_add(1).max(1);
        let waits = self.group_route_query((player, id), tiles, kinds);
        if waits.is_none() {
            self.moves.requests.held_mut()[free] = Request::FREE;
            return;
        }
        let entry = self.moves.requests.held()[free];
        assert_eq!(entry.id, id, "the request stays in its entry");
        if entry.done {
            self.moves.requests.held_mut()[free] = Request::FREE;
            self.build_region_waypoints(&entry, ids);
        }
        assert!(waits == Some(false) || !entry.done, "a waiting search is not done");
    }

    /// A finished group search's route (`route`, goal end first) into its request.
    pub(crate) fn deliver_cluster_route(&mut self, id: u32, route: &[u16]) {
        let Some(at) = self.moves.requests.held().iter().position(|r| r.id == id) else {
            return;
        };
        let mut tiles = [(0u16, 0u16); ROUTE_MAX];
        let mut length = 0;
        assert!(
            route.len() <= ROUTE_MAX,
            "a group's route is full: {} tiles, {ROUTE_MAX} fit",
            route.len()
        );
        for serial in route.iter().rev() {
            tiles[length] = self.graph.get(*serial).expect("a route's sub-sector").center;
            length += 1;
        }
        let request = &mut self.moves.requests.held_mut()[at];
        request.route = tiles;
        request.route_length = u16::try_from(length).expect("a bounded route");
        request.done = true;
        assert!(length <= route.len(), "the route's tiles");
        assert!(request.done, "done");
    }

    /// `EEGroup::FindPathRequest` 005f6627: group `slot`'s first request by number (its map's
    /// order) whose members hold unit `id`, as its number and whether its search is done.
    pub(crate) fn group_path_request(&self, slot: u16, id: u32) -> Option<(u32, bool)> {
        assert!(slot != NO_GROUP, "a group's slot");
        let found = self
            .moves
            .requests
            .held()
            .iter()
            .filter(|r| r.id != 0 && r.group == slot)
            .filter(|r| self.moves.requests.members(r).contains(&id))
            .min_by_key(|r| r.id)
            .map(|r| (r.id, r.done));
        assert!(found.is_none_or(|(number, _)| number != 0), "a live request's number");
        found
    }

    /// Unit `id` has left group `slot` (`EEActiveGroup::RemoveUnit` 005df0fc, its last step):
    /// its id goes from the group's first request naming it (`FUN_005e14bf`), and a request
    /// left with no member is cancelled (`EEGroup::CancelPathRequest` 005f6e52, 005f6409 ->
    /// `EEGroupPathRequest::Cancel` 005f6180), its search with it, so that the search takes no
    /// more of the path manager's slices.
    pub(crate) fn leave_cluster_request(&mut self, slot: u16, id: u32) {
        let Some((number, _)) = self.group_path_request(slot, id) else { return };
        let requests = &mut self.moves.requests;
        let at = requests.held().iter().position(|r| r.id == number).expect("just found");
        requests.drop_member(at, id);
        if requests.held()[at].member_count == 0 {
            requests.held_mut()[at] = Request::FREE;
            self.cancel_group_route(number);
        }
        let left = &self.moves.requests.held()[at];
        assert!(left.id == number || left.id == 0, "the same entry");
        assert!(left.member_count > 0 || !self.group_route_queued(number), "cancelled");
    }

    /// Whether `request` names a unit the world has no more: one replaced since its owner's last
    /// upkeep, whose new unit has a number of its own.
    pub(crate) fn names_replaced(&self, request: &Request) -> bool {
        assert!(request.id != 0, "a live request");
        let members = self.moves.requests.members(request);
        assert!(members.iter().all(|id| *id != crate::routes::NO_UNIT), "units");
        members.iter().any(|id| self.index_of(*id).is_none())
    }

    /// Player `player`'s units replaced since its last upkeep leave their groups' requests in
    /// this one: a replacement (`ReplaceUnitWithClass_0062f192`, `ChangeUnitOwner_00638670`)
    /// kills the old unit, which stays in its group until `RemoveInvalidUnits` 005df36c takes it
    /// out (`EEActiveGroup::RemoveUnit` 005df0fc), and a request left with no member is
    /// cancelled then, its search with it. The path manager's turn comes before the upkeep, so
    /// the search may take one more slice. The port's new unit left the group as it was made,
    /// under its new number, so the old one's is that of no unit. An id a request names after
    /// one that already let it go stays there in the original **[port: dropped here]**.
    pub(crate) fn replaced_leave_cluster_requests(&mut self, player: u8) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        for at in 0..self.moves.requests.held().len() {
            let request = self.moves.requests.held()[at];
            if request.id == 0 || request.player != player || self.group_waits(request.group) {
                continue;
            }
            for place in (0..usize::from(request.member_count)).rev() {
                let id = self.moves.requests.members(&self.moves.requests.held()[at])[place];
                if self.index_of(id).is_none() {
                    self.moves.requests.drop_member(at, id);
                }
            }
            if request.member_count > 0 && self.moves.requests.held()[at].member_count == 0 {
                self.moves.requests.held_mut()[at] = Request::FREE;
                self.cancel_group_route(request.id);
                assert!(!self.group_route_queued(request.id), "cancelled");
            }
        }
    }

    /// A group ended: its requests run on, dropped when done, until the tick's end
    /// ([`World::finish_groups`]).
    pub(crate) fn orphan_cluster_requests(&mut self, slot: u16) {
        for request in self.moves.requests.held_mut() {
            if request.id != 0 && request.group == slot {
                request.group = NO_GROUP;
            }
        }
        assert!(slot != NO_GROUP, "a group's slot");
        assert!(self.moves.requests.held().iter().all(|r| r.id == 0 || r.group != slot));
    }

    /// Player `player`'s done requests handed on in its upkeep, by number
    /// (`MoveAlongFoundPaths_005f7699`); an ended group's dropped.
    pub(crate) fn hand_found_cluster_paths_of(&mut self, player: usize) {
        for _ in 0..REQUESTS_MAX {
            let found = self
                .moves
                .requests
                .held()
                .iter()
                .enumerate()
                .filter(|(_, r)| r.id != 0 && r.done && usize::from(r.player) == player)
                .filter(|(_, r)| !self.group_waits(r.group));
            let Some((at, _)) = found.min_by_key(|(_, r)| r.id) else { break };
            let request = self.moves.requests.held()[at];
            let mut ids = [0u32; MEMBERS_MAX];
            let ids = &mut ids[..usize::from(request.member_count)];
            ids.copy_from_slice(self.moves.requests.members(&request));
            self.moves.requests.held_mut()[at] = Request::FREE;
            if request.group != NO_GROUP {
                self.build_region_waypoints(&request, ids);
            }
        }
        let entries = self.moves.requests.held();
        let left = |r: &Request| r.id != 0 && r.done && usize::from(r.player) == player;
        assert!(
            !entries.iter().any(|r| left(r) && !self.group_waits(r.group)),
            "the player's all handed on"
        );
        assert!(player < crate::world::PLAYER_COUNT_MAX, "a player slot");
    }

    /// Whether group `slot` was made in this tick and so is not in its player's list yet
    /// ([`crate::active_groups::Group::waiting`]).
    fn group_waits(&self, slot: u16) -> bool {
        if slot == NO_GROUP {
            return false;
        }
        let group = &self.moves.groups.slots[usize::from(slot - 1)];
        assert!(group.count > 0 || !group.waiting, "a free slot waits for nothing");
        group.waiting
    }
}

/// A member's waypoints as `BuildRegionWaypoints` hands them on.
#[derive(Clone, Copy)]
struct List {
    points: [[f32; 3]; LIST_MAX],
    count: u32,
}

impl List {
    const EMPTY: List = List { points: [[0.0; 3]; LIST_MAX], count: 0 };

    fn push(&mut self, point: [f32; 3]) {
        let at = crate::map::index(self.count);
        assert!(at < LIST_MAX, "a member's waypoints are full: {at}, {LIST_MAX} fit");
        self.points[at] = point;
        self.count += 1;
        assert!(self.count > 0, "a point pushed");
    }

    fn kept(&self) -> &[[f32; 3]] {
        let kept = &self.points[..crate::map::index(self.count)];
        assert!(kept.len() <= LIST_MAX);
        kept
    }
}

impl World<'_> {
    /// `EEGroup::BuildRegionWaypoints_005f6809` (slot 14) on a done request, its members `ids`
    /// last first.
    #[allow(clippy::large_stack_arrays, reason = "one hand-on's lists, a group's at most")]
    fn build_region_waypoints(&mut self, request: &Request, ids: &[u32]) {
        let mut members = [0u32; MEMBERS_MAX];
        let mut count = 0;
        for &id in ids.iter().rev() {
            let Some(index) = self.index_of(id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            // A frozen member takes no place in the formation laid out (`+0x33b`).
            let moves = unit.hit_points > 0 && !unit.frozen && !unit.held;
            if unit.alive && moves && unit.group == request.group {
                members[count] = index;
                count += 1;
            }
        }
        let members = &members[..count];
        let mut lists = [List::EMPTY; MEMBERS_MAX];
        let length = usize::from(request.route_length);
        if length >= 2 && !members.is_empty() {
            for &tile in &request.route[1..length - 1] {
                let waypoint = self.region_waypoint(tile);
                self.lay_waypoint(request, members, waypoint, &mut lists[..count]);
            }
        }
        for at in (0..count).rev() {
            self.assign_member_goals(members[at], &lists[at]);
        }
        assert!(count <= MEMBERS_MAX, "a bounded group");
        assert!(length <= ROUTE_MAX, "a bounded route");
    }

    /// A route tile's waypoint: its sub-sector's tile (`+0x3c`, `+0x40`) plus 0.5, at height 0.
    fn region_waypoint(&self, (x, y): (u16, u16)) -> [f32; 3] {
        let serial = self.sub_sector_at((u32::from(x), u32::from(y)));
        // A route's tiles are sub-sectors' own, so one lies there **[port: else the tile]**.
        let (cx, cy) = self.graph.get(serial).filter(|_| serial != 0).map_or((x, y), |s| s.center);
        let point = [f32::from(cx) + 0.5, f32::from(cy) + 0.5, 0.0];
        assert!(point[0] > 0.0 && point[1] > 0.0, "a tile's centre");
        point
    }

    /// One waypoint of `BuildRegionWaypoints`: the formation laid out there (slot 2) over the
    /// members, and each member's point pushed onto its list.
    #[allow(clippy::large_stack_arrays, reason = "a selection's at most, no allocation")]
    fn lay_waypoint(
        &mut self,
        request: &Request,
        members: &[u32],
        waypoint: [f32; 3],
        lists: &mut [List],
    ) {
        // The group's own formation object, with the facing its last move gave it.
        assert!(request.group != NO_GROUP, "a live group's request");
        let object = self.moves.formations.groups[usize::from(request.group - 1)];
        let mut slots = [crate::group_move::Slot::default(); MEMBERS_MAX];
        let slots = &mut slots[..members.len()];
        if object == crate::formation_objects::NO_OBJECT {
            // A group the table had no room for keeps none **[port]**.
            slots.iter_mut().for_each(|s| s.point = waypoint);
        } else {
            let yaw = self.moves.formations.objects[usize::from(object)].yaw;
            self.layout(object, members, (waypoint, yaw), slots);
        }
        let side = self.map().side();
        let tile = |p: [f32; 3]| (floor(p[0]), floor(p[1]));
        let (wx, wy) = tile(waypoint);
        let region = self.region_at((wx, wy));
        for at in (0..members.len()).rev() {
            let point = slots[at].point;
            let (sx, sy) = tile(point);
            let on_map = u32::try_from(sx).is_ok_and(|x| x < side)
                && u32::try_from(sy).is_ok_and(|y| y < side);
            let kept = if on_map && self.region_at((sx, sy)) == region { point } else { waypoint };
            lists[at].push(kept);
        }
        assert_eq!(members.len(), lists.len(), "a list a member");
        assert!(waypoint.iter().all(|v| v.is_finite()), "a waypoint");
    }

    /// `AssignMemberGoals_005edf6b` for unit `index` with its waypoints `list`. A unit with no
    /// hit points, frozen (`+0x33b`) or with no action takes nothing (its first test).
    fn assign_member_goals(&mut self, index: u32, list: &List) {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        if !unit.alive || unit.hit_points < 1 || unit.frozen || unit.held || unit.action == 0 {
            return;
        }
        assert!(!unit.frozen && unit.hit_points >= 1, "a living, unfrozen unit");
        let goal = unit.goal;
        // The cast at 005edfc6 takes a heal goal too (`crate::behavior::unit_facing`).
        let location = matches!(goal.target, Target::Location { .. } | Target::Heal { .. });
        let behind = matches!(goal.target, Target::Unit { .. }) && !goal.player;
        if location && unit.capped.is_some() && unit.capped == goal.target.point_words() {
            // Path mode 3.
            self.unit_mut(index).capped = None;
        }
        let other = !location && !matches!(goal.target, Target::Unit { .. });
        if !goal.is_some() || (other && unit.action != action::IDLE) {
            return;
        }
        if behind && unit.queued.is_empty() {
            return;
        }
        let mut kept = [[0.0f32; 3]; LIST_MAX];
        let mut kept_count = 0;
        if list.count >= 2 {
            let here = self.graph.sector_of(unit.tile());
            let mut skipping = true;
            let mut skipped = 0;
            for point in list.kept() {
                if skipping {
                    let tile = (floor(point[0]).max(0), floor(point[1]).max(0));
                    let tile = (tile.0.unsigned_abs(), tile.1.unsigned_abs());
                    let there = self.graph.sector_of(tile);
                    let dx = i32::from(there.0) - i32::from(here.0);
                    let dy = i32::from(there.1) - i32::from(here.1);
                    if skipped < SKIPPED_MAX && dx * dx + dy * dy < 2 {
                        skipped += 1;
                        continue;
                    }
                    skipping = false;
                }
                kept[kept_count] = *point;
                kept_count += 1;
            }
        }
        let pushed = self.push_group_waypoints(index, &kept[..kept_count], behind);
        if !pushed && !self.prepares_again(index) {
            return;
        }
        self.enter(index, action::PREPARE_TO_MOVE);
        assert!(kept_count <= LIST_MAX, "a bounded list");
    }

    /// With no waypoint pushed in front: whether a location head goal sends the unit to
    /// PrepareToMove again (not on the unit's tile, nor its path's end), taking path mode 4.
    fn prepares_again(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let (px, py) = match unit.goal.target {
            Target::Location { x, y, point, .. } => point.at((x, y)),
            // Where the patient stood when the goal was made (`EEUGHealUnit_00612a8a`).
            Target::Heal { place: [x, y, _], .. } => (f32::from_bits(x), f32::from_bits(y)),
            _ => return false,
        };
        let goal_tile = (floor(px), floor(py));
        let (ux, uy) = unit.tile();
        let here = (i32::try_from(ux).expect("a tile"), i32::try_from(uy).expect("a tile"));
        if goal_tile == here {
            return false;
        }
        if let Some(end) = self.last_tile(&unit) {
            if (i32::from(end.0), i32::from(end.1)) == goal_tile {
                return false;
            }
        }
        if unit.capped == unit.goal.target.point_words() {
            self.unit_mut(index).capped = None;
        }
        assert!(goal_tile != here, "away from the goal");
        assert!(unit.goal.is_some(), "a goal");
        true
    }

    /// The kept waypoints (first to walk first) as auto-waypoint location goals at their exact
    /// points (`+0x32`, the head's `+0x1c`): in front of the head goal, or behind an attack the
    /// player did not order. Returns whether any went in front.
    pub(crate) fn push_group_waypoints(
        &mut self,
        index: u32,
        kept: &[[f32; 3]],
        behind: bool,
    ) -> bool {
        if kept.is_empty() {
            return false;
        }
        if behind {
            self.interrupted_waits_behind(index);
        }
        let unit = self.units()[crate::map::index(index)];
        let goal = unit.goal;
        let walking = unit.chain.head(&goal).is_some();
        // Waypoints already waiting behind the attack stay behind the new ones, which go in at
        // place 1 of the queue (`InsertGoal_005f5b65`).
        let front = self.goal_front(&unit);
        let waiting = behind && unit.chain.waits_behind(&goal, &front);
        if !walking && !waiting {
            // An older walk's waypoints that still wait make room for these.
            self.lay_waypoints_down(index);
        }
        let mut chain = self.units()[crate::map::index(index)].chain;
        if !walking && !waiting {
            chain.clear_waypoints();
            chain.behind = behind;
            // The head goes behind the first pushed with its tries counted from 0 again
            // (`PushUnitGoal_005f05bd` with keep, its slot 23), an attack's sidesteps with them
            // (0060ba00). A walk's order, already behind a waypoint, is not the head.
            let mut order = goal;
            order.start_over();
            if let (false, Target::Unit { id, .. }) = (behind, goal.target) {
                self.sidesteps_dropped(index, id);
            }
            chain.order = if behind { Goal::default() } else { order };
            if behind || chain.routed.is_none() {
                // The chain's waypoints lead to a routed goal **[port: the original's head
                // goal keeps its `+0x1d` as it was]**.
                chain.routed = Some(crate::routes::route_key(&goal.target));
            }
        }
        // Each engages unless the head is a location goal that does not (005ee21d): the flag
        // passed is clear for any other head, unlike a route's (004a26e3).
        let engages = !matches!(goal.target, Target::Location { facing, .. } if !facing.engage);
        // The first to walk is the chain's last: push from the last kept, the nearest last.
        for point in kept.iter().rev() {
            let tile = crate::group_move::goal_tile(&self.map, *point);
            let point = Point::exact(point[0], point[1], point[2]);
            self.waypoint_push(&mut chain, (tile, point, engages));
        }
        let front = !behind && chain.count > 0;
        if front {
            let target = chain.target(usize::from(chain.count) - 1);
            let unit = self.unit_mut(index);
            unit.goal = Goal { target, player: goal.player, attempts: 0 };
            // The first goes in by `PushUnitGoal_005f05bd` (005edf6b), which ends high mode;
            // those behind an attack are inserted (`InsertGoal_005f5b65`) and do not.
            unit.high = false;
        }
        self.unit_mut(index).chain = chain;
        let now = self.units()[crate::map::index(index)];
        assert!(!front || now.chain.head(&now.goal).is_some(), "a waypoint heads the queue");
        assert!(usize::from(now.chain.count) <= CHAIN_MAX);
        front
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "small seeded test values"
)]
mod tests {
    extern crate std;
    use super::*;
    use crate::group_move::{FIRST, LAST};
    use crate::world::tests::Fixture;

    /// The box test of `MakeClusters` (005f7385..005f7483): inside; the centre (each half
    /// truncated) within 10 tiles; or the nearest corner within 10, at most, not beyond.
    #[test]
    fn a_member_joins_a_box_it_is_in_or_near() {
        let bounds = [10, 0, 4, 6];
        assert!(near_box(bounds, (2, 8)), "inside");
        assert!(near_box(bounds, (2, 18)), "the centre (2, 8) at 10");
        assert!(near_box(bounds, (10, 18)), "the corner (4, 10) at 6 and 8");
        assert!(!near_box(bounds, (12, 18)), "the corner at 8 and 8");
        assert!(near_box([5, 5, 5, 5], (15, 5)), "a lone tile, 10 away");
        assert!(!near_box([5, 5, 5, 5], (16, 5)), "11 away");
    }

    /// A 64-tile map walled by deep water down x = 32, open only at y = 58.
    fn walled(fixture: &mut Fixture) {
        let mut sized = Fixture::sized(32);
        sized.classes[1] = fixture.classes[1];
        sized.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        sized.classes[1].maximum_velocity = 4.0;
        *fixture = sized;
    }

    /// A move across the wall gives the group a route of its own (`RequestClusterPaths`
    /// 005db4b8): both fighters cluster together, the route's sub-sectors become waypoints
    /// at their formation slots (exact points at height 0) in front of each one's slot goal,
    /// which waits as the chain's order.
    #[test]
    fn a_group_move_hands_its_members_waypoints_along_its_route() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            for y in 2..62 {
                if y != 37 && world.map().tile(32, y).is_some() {
                    assert!(world.map_mut().set_class(32, y, crate::map::TILE_CLASS_DEEP_WATER));
                }
            }
            world.analyze_map();
            let a = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let b = world.spawn(1, 1, 21.5, 30.5, None).unwrap();
            let point = (44.5f32.to_bits(), 30.5f32.to_bits(), 0);
            world.order_group_member(1, a, point, FIRST);
            world.order_group_member(1, b, point, LAST);
            for id in [a, b] {
                let unit = *world.unit(id).unwrap();
                assert!(unit.chain.count >= 2, "waypoints down to the gap: {:?}", unit.chain);
                assert!(unit.chain.head(&unit.goal).is_some(), "a waypoint leads");
                let Target::Location { point, facing, .. } = unit.goal.target else {
                    panic!("a move")
                };
                assert_eq!(point.height(), Some(0.0), "an exact point at height 0");
                let Target::Location { x, facing: slot, .. } = unit.chain.order.target else {
                    panic!("a slot")
                };
                assert_eq!(facing.engage, slot.engage, "the slot goal's no-engage byte");
                assert!(x >= 42, "the slot goal waits: {:?}", unit.chain.order);
                let tiles = unit.chain.tiles();
                assert!(tiles.iter().any(|(_, y)| *y >= 35), "down to the gap: {tiles:?}");
            }
            assert!(world.moves.requests.held().iter().all(|r| r.id == 0), "handed on at once");
        });
    }

    /// A healer its group gives no waypoints compares with where its patient stood when the heal
    /// goal was made (`EEUGHealUnit_00612a8a` copies the point; `AssignMemberGoals_005edf6b`
    /// reads it at 005ee2fc and 005ee316): on that tile it goes on as it is, though the patient has walked
    /// off, and off it it prepares again, though the patient has come to its own tile.
    #[test]
    fn a_healer_compares_with_where_its_patient_stood() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let healer = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let patient = world.spawn(1, 1, 24.5, 30.5, None).unwrap();
            let [index, at] = [healer, patient].map(|id| world.index_of(id).unwrap());
            let made = Target::heal(world.unit(patient).unwrap());
            world.unit_mut(index).goal = Goal { target: made, player: true, attempts: 0 };
            world.unit_mut(at).x = 20.6;
            assert!(world.prepares_again(index), "it stood four tiles off");
            let near = Target::heal(world.unit(patient).unwrap());
            world.unit_mut(index).goal.target = near;
            world.unit_mut(at).x = 24.5;
            assert!(!world.prepares_again(index), "it stood on the healer's tile");
        });
    }

    /// A group's waypoints put in front of an archer's goal end its high mode, as every goal
    /// pushed to the head does (`PushUnitGoal_005f05bd` at 005f072d, called by
    /// `AssignMemberGoals_005edf6b`); those inserted behind a computer's attack
    /// (`InsertGoal_005f5b65`) leave it. In mixed game 104 an archer sent round a wall came back
    /// to its target still shooting high, its reload half as long again as NeoEE's.
    #[test]
    fn a_groups_waypoint_in_front_ends_high_mode() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let archer = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let index = world.index_of(archer).unwrap();
            for behind in [true, false] {
                let target = Target::location(28, 30);
                let unit = world.unit_mut(index);
                unit.goal = Goal { target, player: true, attempts: 0 };
                unit.high = true;
                let pushed = world.push_group_waypoints(index, &[[24.5, 32.5, 0.0]], behind);
                assert_eq!(pushed, !behind);
                assert_eq!(world.units()[crate::map::index(index)].high, behind);
            }
        });
    }

    /// A goal that a group's waypoints go in front of starts its tries over, as
    /// `PushUnitGoal_005f05bd` with keep has it (slot 23), so it may be tried again when it
    /// comes up; a second list pushed on the walk leaves the count it has since. In battle 5157
    /// (tick 4844) a carrier's old goal came up with four tries and sent it to Idle, out of the
    /// group of the move just ordered.
    #[test]
    fn a_goal_behind_a_groups_waypoints_starts_its_tries_over() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let id = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let mut goal = Goal { target: Target::location(44, 30), player: true, attempts: 0 };
            goal.try_again(4);
            world.unit_mut(index).goal = goal;
            assert!(world.push_group_waypoints(index, &[[24.5, 32.5, 0.0]], false));
            let chain = |world: &World<'_>| world.units()[crate::map::index(index)].chain;
            assert_eq!(chain(world).order.target, goal.target, "it waits behind");
            assert_eq!(chain(world).order.tried(), 0, "with none of its tries");
            world.unit_mut(index).chain.order.try_again(2);
            assert!(world.push_group_waypoints(index, &[[22.5, 31.5, 0.0]], false));
            assert_eq!(chain(world).order.tried(), 2, "not the head now");
        });
    }

    /// The table's entries: a request takes the first free one, more wait than an order can ask
    /// for (`QueueRouteQuery_004a15e7`'s list has no bound), and the end draws back over the free
    /// ones only.
    #[test]
    fn many_requests_wait_and_the_end_follows_them() {
        let mut requests = std::boxed::Box::new(Requests::EMPTY);
        let request = |id: u32| Request { id, player: 1, group: 1, ..Request::FREE };
        for at in 0..REQUESTS_MAX {
            assert_eq!(requests.put(request(at as u32 + 1), &[at as u32]), at, "in order");
        }
        requests.held_mut()[70] = Request::FREE;
        requests.trim();
        assert_eq!(requests.held().len(), REQUESTS_MAX, "a hole does not end it");
        assert_eq!(requests.put(request(9999), &[1]), 70, "the first free entry");
        requests.held_mut()[100..].fill(Request::FREE);
        requests.trim();
        assert_eq!(requests.held().len(), 100, "drawn back");
    }

    /// A request past a full table stops the game: the original's map takes it.
    #[test]
    #[should_panic(expected = "the group requests are full: 1280, 1280 fit")]
    fn a_request_past_a_full_table_stops_the_game() {
        let mut requests = std::boxed::Box::new(Requests::EMPTY);
        for id in 1..=REQUESTS_MAX as u32 + 1 {
            requests.put(Request { id, player: 1, group: 1, ..Request::FREE }, &[id]);
        }
    }

    /// So does a waypoint past a member's most.
    #[test]
    #[should_panic(expected = "a member's waypoints are full: 67, 67 fit")]
    fn a_waypoint_past_a_members_most_stops_the_game() {
        let mut list = List::EMPTY;
        for _ in 0..=LIST_MAX {
            list.push([1.5, 1.5, 0.0]);
        }
    }

    /// So do members past what those waiting leave room for.
    #[test]
    #[should_panic(expected = "members are full: 10080 held, 1 more, 10080 fit")]
    fn members_past_a_full_pool_stop_the_game() {
        let mut requests = std::boxed::Box::new(Requests::EMPTY);
        let whole = std::vec![7u32; MEMBERS_MAX];
        let request = |id: u32| Request { id, player: 1, group: 1, ..Request::FREE };
        for id in 1..=8 {
            requests.put(request(id), &whole);
        }
        requests.put(request(9), &[7]);
    }

    /// Requests come and go until their members fill the pool many times over: it packs, and
    /// every request waiting keeps its own members in order.
    #[test]
    fn the_members_pool_packs_when_it_fills() {
        let mut requests = std::boxed::Box::new(Requests::EMPTY);
        let request = |id: u32| Request { id, player: 1, group: 1, ..Request::FREE };
        let ids = |id: u32, count: u32| (0..count).map(|n| id * 10_000 + n).collect();
        let kept: std::vec::Vec<u32> = ids(1, 300);
        assert_eq!(requests.put(request(1), &kept), 0);
        for id in 2..100 {
            let members: std::vec::Vec<u32> = ids(id, 1_000);
            assert_eq!(requests.put(request(id), &members), 1, "room again, {id}");
            requests.drop_member(1, members[500]);
            let (first, second) = (requests.held()[0], requests.held()[1]);
            assert_eq!(requests.members(&first), kept, "the waiting one's own");
            let left = requests.members(&second);
            assert_eq!((left.len(), left[499], left[500]), (999, members[499], members[501]));
            requests.held_mut()[1] = Request::FREE;
        }
    }

    /// A member leaving its group leaves the group's request, and the last one to leave cancels
    /// it with its search (`EEActiveGroup::RemoveUnit` 005df0fc).
    #[test]
    fn the_last_member_to_leave_cancels_the_request() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let a = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let b = world.spawn(1, 1, 21.5, 30.5, None).unwrap();
            let point = (25.5f32.to_bits(), 30.5f32.to_bits(), 0);
            world.order_group_member(1, a, point, FIRST);
            world.order_group_member(1, b, point, LAST);
            let (first, second) = (world.index_of(a).unwrap(), world.index_of(b).unwrap());
            let slot = world.units()[first as usize].group;
            assert!(slot != NO_GROUP && slot == world.units()[second as usize].group, "a group");
            let request = Request { id: 9, player: 1, group: slot, ..Request::FREE };
            let at = world.moves.requests.put(request, &[b, a]);
            world.group_leave(second);
            assert_eq!(world.group_path_request(slot, a), Some((9, false)), "a still waits");
            assert_eq!(world.group_path_request(slot, b), None, "b has left it");
            let left = world.moves.requests.held()[at];
            assert_eq!(world.moves.requests.members(&left), [a], "moved up");
            world.group_leave(first);
            assert_eq!(world.moves.requests.held()[at], Request::FREE, "cancelled");
        });
    }

    /// A group's order puts it on its player's waiting list (`+0x844`, 004b9fbf), which joins
    /// the list its upkeep walks at the tick's end (00554584), so a route found in the tick of
    /// the order is handed on in the next tick's upkeep, not in the same one's. NeoEE, run on the
    /// fleets' game 1, finds one in tick 2925 (004a2a4c) and hands it on in tick 2926
    /// (005f6809).
    #[test]
    fn a_route_found_in_the_orders_own_tick_is_handed_on_in_the_next() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let a = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let point = (25.5f32.to_bits(), 30.5f32.to_bits(), 0);
            world.step();
            world.order_group_member(1, a, point, FIRST | LAST);
            let slot = world.unit(a).unwrap().group;
            assert!(slot != NO_GROUP, "a group");
            let request = Request { id: 9, player: 1, group: slot, done: true, ..Request::FREE };
            let at = world.moves.requests.put(request, &[a]);
            let request = world.moves.requests.held()[at];
            world.step();
            assert_eq!(world.moves.requests.held()[at], request, "its group waits this tick");
            world.step();
            assert!(world.moves.requests.held().iter().all(|r| r.id != 9), "handed on");
        });
    }

    /// A group sent at a target aboard a transport has the point (-10000, -10000) to go to, and
    /// asks for a route there like any other: the query brings its goal onto the map
    /// (`SubsectorGraphRouteQuery` 004a1756), to the edge tile toward the point, as it would be
    /// asked for that tile (landings s1 and x2, where the port asked for none).
    #[test]
    fn a_goal_off_the_map_is_routed_to_its_edge() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            let a = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let index = world.index_of(a).unwrap();
            world.order_group_member(1, a, (25.5f32.to_bits(), 30.5f32.to_bits(), 0), FIRST | LAST);
            let slot = world.unit(a).unwrap().group;
            let edge = crate::closest_tile::snapped(world.map(), (-10_000, -10_000)).unwrap();
            let mut asked = |goal: (f32, f32)| {
                let before = world.moves.requests.next_id;
                world.request_cluster_paths(slot, &[index], goal);
                assert_eq!(world.moves.requests.next_id, before + 1, "a request of its own");
                world.unit(a).unwrap().chain
            };
            let far = asked((-10_000.0, -10_000.0));
            let near = asked((edge.0 as f32 + 0.5, edge.1 as f32 + 0.5));
            assert_eq!(far, near, "the same route");
        });
    }

    /// `BuildRegionWaypoints` (005f6809) leaves a frozen member (`+0x33b`) out of the formation
    /// it lays out at a waypoint. The first of the two stands on the waypoint itself either way,
    /// so the second is watched: with the first frozen it has the waypoint, as alone, and with
    /// the first walking its place beside it.
    #[test]
    fn a_frozen_member_takes_no_place_in_the_waypoints_layout() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            world.ensure_sub_sectors();
            let a = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let b = world.spawn(1, 1, 21.5, 30.5, None).unwrap();
            let point = (25.5f32.to_bits(), 30.5f32.to_bits(), 0);
            world.order_group_member(1, a, point, FIRST);
            world.order_group_member(1, b, point, LAST);
            let (first, second) = (world.index_of(a).unwrap(), world.index_of(b).unwrap());
            let group = world.units()[first as usize].group;
            assert!(group != NO_GROUP && group == world.units()[second as usize].group, "a group");
            let mut request = Request { id: 9, player: 1, group, ..Request::FREE };
            // Two waypoints between the ends, for one alone is not handed on (005edf6b).
            request.route[..4].copy_from_slice(&[(20, 30), (20, 50), (27, 54), (33, 58)]);
            request.route_length = 4;
            let goal = Goal { target: Target::location(44, 30), player: true, attempts: 0 };
            let mut point = |frozen: bool, alone: bool| {
                for index in [first, second] {
                    let unit = world.unit_mut(index);
                    (unit.goal, unit.chain) = (goal, crate::routes::Chain::default());
                }
                world.unit_mut(first).frozen = frozen;
                let ids = [b, a];
                world.build_region_waypoints(&request, &ids[..if alone { 1 } else { 2 }]);
                let Target::Location { point, .. } = world.units()[second as usize].goal.target
                else {
                    panic!("a waypoint")
                };
                assert!(point.height() == Some(0.0), "an exact point: {point:?}");
                point
            };
            let (frozen, alone, together) =
                (point(true, false), point(false, true), point(false, false));
            assert_eq!(frozen, alone, "as if the frozen one were not there");
            assert_ne!(together, alone, "two stand side by side");
        });
    }

    /// `AssignMemberGoals_005edf6b` returns at once for a frozen unit (`+0x33b`, its first
    /// test with the hit points and the action): two identical units under one move goal are
    /// handed the same far waypoints, and only the unfrozen one takes them.
    #[test]
    fn a_frozen_member_takes_no_waypoints() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            for y in 2..62 {
                if y != 58 && world.map().tile(32, y).is_some() {
                    assert!(world.map_mut().set_class(32, y, crate::map::TILE_CLASS_DEEP_WATER));
                }
            }
            world.analyze_map();
            world.ensure_sub_sectors();
            let mut list = List::EMPTY;
            for (x, y) in [(26.5f32, 56.5f32), (33.5, 57.5), (38.5, 50.5)] {
                list.push([x, y, 0.0]);
            }
            let goal = Goal { target: Target::location(44, 30), player: true, attempts: 0 };
            let mut chains = [0u8; 2];
            for (at, frozen) in [false, true].into_iter().enumerate() {
                let id = world.spawn(1, 1, 20.5 + at as f32, 30.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                let unit = world.unit_mut(index);
                (unit.goal, unit.frozen) = (goal, frozen);
                assert_ne!(unit.action, 0, "a scripted unit has an action");
                world.assign_member_goals(index, &list);
                chains[at] = world.units()[index as usize].chain.count;
            }
            assert!(chains[0] > 0, "the unfrozen one takes waypoints");
            assert_eq!(chains[1], 0, "the frozen one none");
        });
    }

    /// Waypoints go in at place 1 of the queue behind an attack the player did not order, so a
    /// second list comes before the first that still waits; nothing is taken when no goal waits
    /// behind the attack.
    #[test]
    fn waypoints_behind_an_attack_go_in_before_those_waiting() {
        crate::behavior::tests::with_script_and(0, walled, |world| {
            world.analyze_map();
            world.ensure_sub_sectors();
            let enemy = world.spawn(0, 1, 42.5, 36.5, None).unwrap();
            let id = world.spawn(1, 1, 20.5, 30.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let goal = |target, player| Goal { target, player, attempts: 0 };
            world.unit_mut(index).goal = goal(Target::Unit { id: enemy, tile: (42, 36) }, false);
            let list = |points: [(f32, f32); 2]| {
                let mut list = List::EMPTY;
                for (x, y) in points {
                    list.push([x, y, 0.0]);
                }
                list
            };
            let (first, second) =
                (list([(40.5, 40.5), (44.5, 40.5)]), list([(30.5, 50.5), (20.5, 40.5)]));
            let chain = |world: &World<'_>| world.units()[crate::map::index(index)].chain;
            world.assign_member_goals(index, &first);
            assert_eq!(chain(world).count, 0, "the attack alone");
            world.goal_push_back(index, goal(Target::location(45, 45), false), None);
            world.assign_member_goals(index, &first);
            assert_eq!(chain(world).tiles(), [(44, 40), (40, 40)], "the first to walk last");
            world.assign_member_goals(index, &second);
            let now = chain(world);
            assert_eq!(now.tiles(), [(44, 40), (40, 40), (20, 40), (30, 50)], "the new first");
            assert!(now.behind, "still behind the attack");
            let head = world.units()[crate::map::index(index)].goal;
            assert!(matches!(head.target, Target::Unit { .. }), "which still leads");
        });
    }

    /// Seeded groups of soldiers of three classes whose allowances differ (one stays off deep
    /// water, one passes it, one passes it and not the shallows), scattered over the map:
    /// without a box (`clusters_by_allowance`) a cluster is a class's allowance and the clusters
    /// are numbered in the order of their first members; with the box
    /// (`make_clusters` joining) a cluster holds only members of its allowance, its box is
    /// exactly their span (top and right the largest, left and bottom the smallest), and every
    /// member is in one cluster.
    #[test]
    fn seeded_groups_cluster_by_allowance_and_by_the_box() {
        for seed in 0..12u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 1000);
            let mut fixture = Fixture::sized(32);
            let base = fixture.classes[1];
            let deep = usize::from(crate::map::TILE_CLASS_DEEP_WATER);
            let mut swimmer = base;
            swimmer.passes[deep] = !base.passes[deep];
            let mut other = swimmer;
            other.passes[10] = !swimmer.passes[10];
            let first_new = fixture.classes.len() as u16;
            fixture.classes.push(swimmer);
            fixture.classes.push(other);
            let mut world = fixture.world(5);
            let classes = [1u16, first_new, first_new + 1];
            let mut members = std::vec::Vec::new();
            for _ in 0..(3 + rng.below(8)) {
                let class = classes[rng.below(3) as usize];
                let at = (22.5 + rng.below(22) as f32, 22.5 + rng.below(22) as f32);
                members.push(world.spawn(1, class, at.0, at.1, None).unwrap());
            }
            let indices: std::vec::Vec<u32> =
                members.iter().map(|id| world.index_of(*id).unwrap()).collect();
            let allowance_of = |world: &World<'_>, index: u32| {
                let unit = world.units()[crate::map::index(index)];
                let gate = world.rules.catalog.in_set(crate::routes::GATE_SET, unit.class);
                crate::routes::allowance(world.kind(unit.owner, unit.class), gate)
            };
            let (of, count) = world.clusters_by_allowance(&indices);
            let mut seen: std::vec::Vec<[bool; KINDS]> = std::vec::Vec::new();
            for index in &indices {
                let kinds = allowance_of(&world, *index);
                if !seen.contains(&kinds) {
                    seen.push(kinds);
                }
            }
            assert_eq!(count, seen.len(), "seed {seed}: a cluster for each allowance");
            for (at, index) in indices.iter().enumerate() {
                let kinds = allowance_of(&world, *index);
                let number = seen.iter().position(|k| *k == kinds).unwrap();
                assert_eq!(usize::from(of[at]), number, "seed {seed}: the first member's is 0");
            }
            let clusters = world.make_clusters(&indices, true);
            assert_eq!(clusters.walked_count, indices.len());
            for number in 0..clusters.count {
                let cluster = clusters.clusters[number];
                let held: std::vec::Vec<(i32, i32)> = (0..clusters.walked_count)
                    .filter(|walk| usize::from(clusters.of[*walk]) == number)
                    .map(|walk| {
                        let index = clusters.walked[walk];
                        let tile = world.units()[crate::map::index(index)].tile();
                        assert_eq!(allowance_of(&world, index), cluster.kinds, "seed {seed}");
                        (tile.0 as i32, tile.1 as i32)
                    })
                    .collect();
                assert!(!held.is_empty(), "seed {seed}: a cluster has a member");
                let span = [
                    held.iter().map(|t| t.1).max().unwrap(),
                    held.iter().map(|t| t.0).min().unwrap(),
                    held.iter().map(|t| t.0).max().unwrap(),
                    held.iter().map(|t| t.1).min().unwrap(),
                ];
                assert_eq!(cluster.bounds, span, "seed {seed}: the box is the members' span");
            }
            let total: usize = (0..clusters.count)
                .map(|n| {
                    (0..clusters.walked_count).filter(|w| usize::from(clusters.of[*w]) == n).count()
                })
                .sum();
            assert_eq!(total, indices.len(), "seed {seed}: each member in one cluster");
        }
    }

    /// A unit upgraded or given away in a tick while its group's search waits: the old unit's
    /// place in the request, and with the last one the search, go in its owner's next upkeep
    /// (`RemoveInvalidUnits` 005df36c → `CancelAutoPathRequest` 004a351e), neither at the
    /// replacement nor at the tick's end, whether the group ends with it or lives on. A request
    /// that still names a unit of the group goes on waiting. NeoEE's save 2146 cancels citizen
    /// 03008e99's so at tick 114,719.
    #[test]
    fn a_replaced_members_request_is_cancelled_in_the_next_upkeep() {
        for (given, others, named) in
            [(false, true, false), (false, false, false), (true, true, false), (false, true, true)]
        {
            let mut fixture = Fixture::sized(221);
            let mut world = fixture.world(3);
            let old = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let other = world.spawn(1, 4, 61.5, 221.5, None).unwrap();
            // The new owner has a unit already, so that the one given takes a number past 0.
            world.spawn(0, 1, 70.5, 221.5, None).unwrap();
            let [index, second] = [old, other].map(|id| world.index_of(id).unwrap());
            let members = if others { &[index, second][..] } else { &[index][..] };
            let slot = world.group_build(1, members).unwrap();
            world.finish_groups();
            let kinds = crate::routes::allowance(world.kind(1, 1), false);
            let id = world.moves.requests.next_id;
            world.moves.requests.next_id += 1;
            let request = Request { id, player: 1, group: slot, ..Request::FREE };
            let ids = if named { &[other, old][..] } else { &[old][..] };
            assert_eq!(world.moves.requests.put(request, ids), 0);
            let waits = world.group_route_query((1, id), ((60, 221), (380, 221)), kinds);
            assert_eq!(waits, Some(true), "a long route waits");
            world.added.ticking = true;
            if given {
                world.set_owner(index, 0);
            } else {
                world.convert_units(1, 1, 2);
            }
            world.added.ticking = false;
            let new = world.units()[crate::map::index(index)];
            assert!(new.id != old && new.group == NO_GROUP, "a new unit, in no group");
            assert!(world.group_route_queued(id), "still waiting");
            world.finish_groups();
            assert!(world.group_route_queued(id), "past the tick's end");
            world.update_groups_of(1);
            assert_eq!(world.group_route_queued(id), named, "gone in the upkeep if nobody's");
            let left = world.moves.requests.held()[0];
            assert_eq!(left.id, if named { id } else { 0 });
            assert!(!named || world.moves.requests.members(&left) == [other], "the other's alone");
            world.finish_groups();
            assert_eq!(world.group_route_queued(id), named, "a live group's request stays");
        }
    }

    /// A game saved between a unit's replacement and its owner's next upkeep, while its group's
    /// search still waits for the unit replaced: the save holds neither the request nor the
    /// search, as NeoEE's holds no group's, so the game loaded has nothing to cancel. Both
    /// games, the one saved and the one loaded, go on, the first cancelling in its next tick.
    #[test]
    fn a_game_saved_before_a_replaced_member_leaves_goes_on() {
        for (given, others, named) in
            [(false, true, false), (false, false, false), (true, true, false), (false, true, true)]
        {
            let (mut first, mut second) = (Fixture::sized(221), Fixture::sized(221));
            let mut world = first.world(3);
            let old = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let other = world.spawn(1, 4, 61.5, 221.5, None).unwrap();
            // The new owner has a unit already, so that the one given takes a number past 0.
            world.spawn(0, 1, 70.5, 221.5, None).unwrap();
            world.step();
            let [index, second_index] = [old, other].map(|id| world.index_of(id).unwrap());
            let id = world.moves.requests.next_id;
            // Grouped and replaced where a tick's players run, after the units' turns, in which
            // one with nothing to do leaves its group; then the tick ends.
            world.step_with(&mut |world| {
                if world.unit(old).is_none() {
                    return;
                }
                let members = if others { &[index, second_index][..] } else { &[index][..] };
                let slot = world.group_build(1, members).unwrap();
                let kinds = crate::routes::allowance(world.kind(1, 1), false);
                world.moves.requests.next_id += 1;
                let request = Request { id, player: 1, group: slot, ..Request::FREE };
                let ids = if named { &[other, old][..] } else { &[old][..] };
                assert_eq!(world.moves.requests.put(request, ids), 0);
                let waits = world.group_route_query((1, id), ((60, 221), (380, 221)), kinds);
                assert_eq!(waits, Some(true), "a long route waits");
                if given {
                    world.set_owner(index, 0);
                } else {
                    world.convert_units(1, 1, 2);
                }
            });
            assert!(world.unit(old).is_none(), "replaced");
            assert!(world.names_replaced(&world.moves.requests.held()[0]), "still named");
            assert!(world.group_route_queued(id), "still waiting between the ticks");
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut loaded = second.world(3);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.checksum(), world.checksum(), "the same world");
            assert!(loaded.moves.requests.held().is_empty(), "no request loaded");
            assert!(!loaded.group_route_queued(id), "nor its search");
            world.step();
            if !named {
                assert!(!world.group_route_queued(id), "cancelled in the next upkeep");
                assert!(world.moves.requests.held().iter().all(|r| r.id != id), "and gone");
            }
            loaded.step();
            for _ in 0..40 {
                world.step();
                loaded.step();
            }
            assert_eq!(loaded.tick(), world.tick(), "both went on");
        }
    }

    /// `FinishPendingPathRequest` 005eb119's group half: a fighter in a group whose request
    /// holding it waits on a long route (a map of height 221, 64 sectors across) has that search finished now
    /// (`CompleteAutoPath` 004a0f98): the request is done with its route and its search gone
    /// from the graph queue (`CancelAutoPathRequest` 004a351e). A unit the request does not
    /// hold, or one in no group, leaves it waiting. Two runs agree.
    #[test]
    fn finishing_a_members_path_finishes_its_groups_request() {
        let run = |member: bool, grouped: bool| {
            let mut fixture = Fixture::sized(221);
            let mut world = fixture.world(3);
            let fighter = world.spawn(1, 1, 60.5, 221.5, None).unwrap();
            let other = world.spawn(1, 1, 61.5, 221.5, None).unwrap();
            let index = world.index_of(fighter).unwrap();
            world.unit_mut(index).group = if grouped { 1 } else { NO_GROUP };
            let kinds = crate::routes::allowance(world.kind(1, 1), false);
            let id = world.moves.requests.next_id;
            world.moves.requests.next_id += 1;
            let request = Request { id, player: 1, group: 1, ..Request::FREE };
            let ids = [if member { fighter } else { other }];
            assert_eq!(world.moves.requests.put(request, &ids), 0);
            let waits = world.group_route_query((1, id), ((60, 221), (380, 221)), kinds);
            assert_eq!(waits, Some(true), "a long route waits");
            world.finish_pending_path(index);
            let entry = world.moves.requests.held()[0];
            let finished = member && grouped;
            assert_eq!(entry.done, finished, "done only through a member in the group");
            assert_eq!(world.group_route_queued(id), !finished, "its search gone when done");
            assert!(!finished || entry.route_length >= 2, "a route along the map");
            (entry.route_length, world.checksum())
        };
        for (member, grouped) in [(true, true), (false, true), (true, false)] {
            assert_eq!(run(member, grouped), run(member, grouped), "two runs agree");
        }
    }
}
