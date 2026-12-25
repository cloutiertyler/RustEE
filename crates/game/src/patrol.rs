//! Patrols (`notes/actions.md` 5.4): a player's patrol group is an ordered chain of points, open
//! or closed into a loop, and a unit with a patrol goal (`EEUGPatrol`, goal type 9) walks from
//! point to point along it. GetNextPatrolPoint (8020) picks the next point: an open chain is
//! walked end to end and back, a closed loop round in one direction, and a single point once.
//!
//! Deviation: the original's points are units of database object 223 (`PathPoint`) that the
//! group holds. The port keeps each point as a tile in the group itself. Units would need class
//! 223 in every rule set (the test fixtures have no such class), and every point would take a
//! unit id and a unit slot, shifting the ids of the units spawned after it. Where the original
//! asks a point unit for its position, the port reads the tile. Each point keeps its unit's id,
//! and the Delete command takes its hit point (`crate::reserved_ids`); it is never removed,
//! since a killed point is never activated to die further. The original's groups outlive every
//! goal (each point holds a counted reference to its group), so a group no unit patrols stays
//! for its points to be selected; the port releases such groups only when its table is full.
//!
//! A town's points made at the start are `crate::start`'s; a town's group copied here follows
//! its town's syncs in play (`crate::town_patrols`). Selecting points, and the orders a selected
//! point leads, are `crate::path_points`'; the add patrol point's and the Patrol button's
//! groups and draws are `crate::selection_orders`'.

use crate::behavior::{Target, action};
use crate::reserved_ids::MadeIdle;
use crate::town_list::VERTICES_MAX;
use crate::world::World;

/// The most patrol groups alive at once **[port: the original makes one an order and has no
/// bound]**: past it the game stops, so there are as many as a goal's byte can name.
pub const GROUPS_MAX: usize = 254;
/// The most points the groups hold together **[port: the original's vector (`+0x0c`) has no
/// bound]**: one group may have them all, since each click of an add patrol point order is one
/// more (004b2f61). Past it the game stops. A group's points are free again when it goes, unlike
/// the places its orders take on the world's list ([`crate::unit_list::POINT_PLACES`]).
pub const POINTS_MAX: usize = 8192;
/// The action that picks the next patrol point.
pub const GET_NEXT_PATROL_POINT: u16 = 8020;
/// The conditions patrol goals answer.
pub const GOAL_IS_PATROL: u16 = 9013;
pub const NEXT_PATROL_POINT_RETRIEVED: u16 = 8010;

// Under a byte's most by one, so that counting the slots in a byte never steps past its end.
const _: () = assert!(GROUPS_MAX < u8::MAX as usize, "a group's index fits a byte");
const _: () = assert!(POINTS_MAX <= 1 << 13, "a point's index fits its goal's words");
const _: () = assert!(VERTICES_MAX <= POINTS_MAX, "a town's hull fits");

/// The players' patrol groups, indexed by patrol goals, and the towns' points the start made
/// (`crate::start`). Indexing reaches the groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patrols {
    pub(crate) table: Table,
    pub(crate) town: crate::start::TownPoints,
    /// The checksum terms of the points of the groups the port has released: the original's
    /// points hold their group and live on (`crate::reserved_ids`). And those of the town points
    /// killed in the flush that made them (`crate::town_patrols`).
    pub(crate) retired_term: u32,
}

/// The groups and their points, which lie in one store in the slots' order: each group's
/// together, in its own order, and nothing past the last. So a group is as long as it needs to
/// be, and two tables of the same groups are equal however they came to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    groups: [Group; GROUPS_MAX],
    /// Where each group's points start: the points of the slots before it.
    starts: [u16; GROUPS_MAX],
    points: [Point; POINTS_MAX],
    count: u16,
}

/// A point of a group: its tile, the id its PathPoint unit took, and the bits of the height it
/// was made at (its unit's `+0x15c`): the point never moves, so ground levelled under it later
/// leaves it where it was ([`World::path_point_height`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub tile: (u16, u16),
    pub id: u32,
    pub height: u32,
    /// When it was listed on its tile, as [`crate::start::TownPoint::listed`] says; the original
    /// lists one made in a tick at its end, after the units that came to the tile in that tick
    /// **[port: before them]**.
    pub(crate) listed: u32,
    /// The idle it was made in, for the day a town takes the patrol over
    /// (`crate::town_patrols`). Of a player's own patrol only: a town's are in its table
    /// ([`crate::start::TownPoint`]), and here the first idle.
    pub(crate) idle: MadeIdle,
    /// Whether it was killed: it has no hit points then but stays in its group, since it is
    /// never activated to play its death (`crate::reserved_ids`).
    pub killed: bool,
}

impl Point {
    /// A place of the store that holds no point.
    pub(crate) const FREE: Point =
        Point { tile: (0, 0), id: 0, height: 0, listed: 0, idle: MadeIdle::FIRST, killed: false };
}

impl Table {
    /// No groups.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Table = Table {
        groups: [Group::EMPTY; GROUPS_MAX],
        starts: [0; GROUPS_MAX],
        points: [Point::FREE; POINTS_MAX],
        count: 0,
    };

    /// Where the points of the group in slot `slot` lie in the store.
    fn range(&self, slot: u8) -> core::ops::Range<usize> {
        let slot = usize::from(slot);
        let from = usize::from(self.starts[slot]);
        let to = from + usize::from(self.groups[slot].count);
        let next = self.starts.get(slot + 1).copied().unwrap_or(self.count);
        assert_eq!(to, usize::from(next), "the next group's points follow");
        assert!(self.groups[slot].live || from == to, "a free slot holds no points");
        from..to
    }

    /// The points of the group in slot `slot`, in order.
    pub fn points(&self, slot: u8) -> &[Point] {
        &self.points[self.range(slot)]
    }

    pub(crate) fn points_mut(&mut self, slot: u8) -> &mut [Point] {
        let range = self.range(slot);
        &mut self.points[range]
    }

    /// The live groups, each with its slot and its points.
    pub(crate) fn live(&self) -> impl Iterator<Item = (u8, &Group, &[Point])> + '_ {
        let slots = (0u8..).zip(&self.groups).filter(|(_, group)| group.live);
        slots.map(|(slot, group)| (slot, group, self.points(slot)))
    }

    /// Adds a point at `tile` to the group in slot `slot` (`FUN_00552616`) and returns true; a
    /// click on the group's first point closes the loop, adds nothing and returns false.
    pub(crate) fn add(&mut self, slot: u8, tile: (u16, u16)) -> bool {
        assert!(self.groups[usize::from(slot)].live, "points go into a live group");
        if self.points(slot).first().is_some_and(|first| first.tile == tile) {
            self.groups[usize::from(slot)].closed = true;
            return false;
        }
        self.insert(slot, self.groups[usize::from(slot)].count, tile);
        assert!(self.points(slot).last().is_some_and(|p| p.tile == tile), "at the end");
        true
    }

    /// Puts a point at `tile` in place `at` of the group in slot `slot`, the points from there on
    /// moving one further (`CreatePoint_00552947`'s vector insert).
    pub(crate) fn insert(&mut self, slot: u8, at: u16, tile: (u16, u16)) {
        self.make_room(slot, at, 1);
        let point = &mut self.points_mut(slot)[usize::from(at)];
        *point = Point { tile, ..Point::FREE };
        assert!(self.groups[usize::from(slot)].count > at, "in its place");
    }

    /// Makes room for `many` points from place `at` of the group in slot `slot` on.
    fn make_room(&mut self, slot: u8, at: u16, many: usize) {
        let range = self.range(slot);
        let (held, total) = (range.len(), usize::from(self.count));
        assert!(self.groups[usize::from(slot)].live, "points go into a live group");
        assert!(usize::from(at) <= held, "among the points or after the last");
        assert!(
            total + many <= POINTS_MAX,
            "the patrol groups' points are full: {total} of {POINTS_MAX}, {held} of them in group \
             {slot}, and {many} more"
        );
        let place = range.start + usize::from(at);
        self.points.copy_within(place..total, place + many);
        let many = u16::try_from(many).expect("at most POINTS_MAX");
        self.starts[usize::from(slot) + 1..].iter_mut().for_each(|start| *start += many);
        self.groups[usize::from(slot)].count += many;
        self.count += many;
    }

    /// Slot `slot` holds `group` with `points` from now on, whatever it held.
    pub(crate) fn put(&mut self, slot: u8, group: Group, points: &[Point]) {
        assert!(group.live || points.is_empty(), "a free slot holds no points");
        let (range, total) = (self.range(slot), usize::from(self.count));
        self.points.copy_within(range.end..total, range.start);
        self.points[total - range.len()..total].fill(Point::FREE);
        let many = u16::try_from(range.len()).expect("at most POINTS_MAX");
        self.starts[usize::from(slot) + 1..].iter_mut().for_each(|start| *start -= many);
        self.count -= many;
        self.groups[usize::from(slot)] = Group { count: 0, ..group };
        if !points.is_empty() {
            self.make_room(slot, 0, points.len());
            self.points_mut(slot).copy_from_slice(points);
        }
        assert_eq!(self.points(slot).len(), points.len(), "every point");
    }

    /// Frees slot `slot`.
    pub(crate) fn free(&mut self, slot: u8) {
        self.put(slot, Group::EMPTY, &[]);
        assert!(!self.groups[usize::from(slot)].live, "free");
    }

    /// The point a patrol goal's clone starts from (`EEUGPatrol::Clone` 00615588): the one before
    /// the goal's own, or before the one nearest a deleted point it still holds (`IndexOfPoint`
    /// 005527ca). A unit rebuilt on its walk so goes to the same point once more when it gets
    /// there. Before an open chain's first point the clone has none (`unset`), so the unit goes to
    /// the first once it is there, a lone one too (NeoEE, rich game 3009, tick 20477). **[port:
    /// asked meanwhile where it goes, the original reads through none (0061572c); the port
    /// says the first.]** A group with no point left gives the clone none either; the port keeps
    /// the deleted one.
    pub(crate) fn clone_point(
        &self,
        slot: u8,
        point: u16,
        (lost, unset): (Option<LostPoint>, bool),
    ) -> (u16, Option<LostPoint>, bool) {
        let group = &self.groups[usize::from(slot)];
        if group.count == 0 {
            assert!(lost.is_some(), "only a deleted point is left of an empty group");
            return (0, lost, true);
        }
        let at = lost.map_or(point, |held| nearest(self.points(slot), held.wide()));
        // The one before none is the first.
        let before = if unset { Some(0) } else { group.previous(at) };
        let from = before.unwrap_or(at);
        assert!(at < group.count, "a point of the group");
        assert!(from < group.count, "a point of the group");
        (from, None, before.is_none())
    }
}

/// A point its town has deleted, as a patrol goal still holds it (`EEUGPatrol+0x24`): its tile,
/// and the bits of the height it was made at ([`Point::height`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LostPoint {
    pub tile: (u16, u16),
    pub height: u32,
}

impl LostPoint {
    /// Its tile as the units' are kept.
    fn wide(self) -> (u32, u32) {
        (u32::from(self.tile.0), u32::from(self.tile.1))
    }
}

impl Patrols {
    /// No groups, no points.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Patrols =
        Patrols { table: Table::EMPTY, town: crate::start::TownPoints::EMPTY, retired_term: 0 };

    /// Every point is listed on its tile again, after the unit that took stamp `listed`
    /// (`World::relist_loaded_units`): the towns' and the live groups'.
    pub(crate) fn list_all(&mut self, listed: u32) {
        let count = usize::from(self.town.count);
        for point in &mut self.town.points[..count] {
            point.listed = listed;
        }
        let count_all = usize::from(self.table.count);
        self.table.points[..count_all].iter_mut().for_each(|point| point.listed = listed);
        assert!(self.town.points[..count].iter().all(|p| p.listed == listed), "every town's");
        assert!(count <= crate::start::TOWN_POINTS_MAX, "a bounded table");
    }
}

impl core::ops::Deref for Patrols {
    type Target = Table;
    fn deref(&self) -> &Table {
        &self.table
    }
}

impl core::ops::DerefMut for Patrols {
    fn deref_mut(&mut self) -> &mut Table {
        &mut self.table
    }
}

impl core::ops::Deref for Table {
    type Target = [Group; GROUPS_MAX];
    fn deref(&self) -> &Self::Target {
        &self.groups
    }
}

impl core::ops::DerefMut for Table {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.groups
    }
}

/// A patrol group (`EEPPatrolGroup`): its owner, how many points it has ([`Table::points`]),
/// and whether the chain is a closed loop. `live` marks a slot in use. `town` marks a town's
/// group (`+0x1d`), whose points are the town points the set-up or the start made
/// (`crate::start`), counted there. A town's group is left with no point when the town loses its
/// last building (`SyncToTiles_00552c98` to an empty hull), and the goals on it keep it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub owner: u8,
    /// How many points it has. [`Table`] alone changes it, with the points.
    pub count: u16,
    pub closed: bool,
    pub live: bool,
    pub town: bool,
    /// Which town group it is (`crate::town_list::Town::group`), 0 for a player's own.
    pub(crate) town_group: u32,
}

impl Group {
    /// A free slot.
    pub const EMPTY: Group =
        Group { owner: 0, count: 0, closed: false, live: false, town: false, town_group: 0 };

    /// The group of `player`'s town with the id `town_group`, a loop, with `count` points.
    pub(crate) fn of_town(player: u8, town_group: u32, count: u16) -> Group {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(town_group != 0, "a town's group has an id");
        Group { owner: player, count, closed: true, live: true, town: true, town_group }
    }

    /// Where a goal on this group starts once given: `DispatchGoal` gives each member a clone
    /// (`EEUGPatrol::Clone` 00615588, the goal's slot 4), whose current point is the one before
    /// the goal's (`PreviousPoint` 00552879: the first for a goal with none, none before an
    /// open chain's first).
    pub(crate) fn cloned_at(&self, current: Option<u16>) -> Option<u16> {
        assert!(self.count > 0, "a group with points");
        assert!(current.is_none_or(|c| c < self.count), "a point of the group");
        current.map_or(Some(0), |at| self.previous(at))
    }

    /// The point after `at` (`FUN_0055274c`): past the end, the first point when the loop is
    /// closed or the group has one point, else none.
    fn next(&self, at: u16) -> Option<u16> {
        assert!(at < self.count, "a point of the group");
        let next = if at + 1 < self.count {
            Some(at + 1)
        } else {
            (self.closed || self.count == 1).then_some(0)
        };
        assert!(next.is_none_or(|n| n < self.count), "a point of the group");
        assert!(next.is_some() || !self.closed, "a closed loop always goes on");
        next
    }

    /// The point before `at` (`FUN_00552879`): before the start, the last point when the loop
    /// is closed, else none.
    fn previous(&self, at: u16) -> Option<u16> {
        assert!(at < self.count, "a point of the group");
        let previous = if at > 0 { Some(at - 1) } else { self.closed.then_some(self.count - 1) };
        assert!(previous.is_none_or(|p| p < self.count), "a point of the group");
        assert!(previous.is_some() || !self.closed, "a closed loop always goes back");
        previous
    }
}

/// The point of a group's `points` nearest `tile` (`FUN_005526e3`), the first of equals. A point
/// stands at its tile's centre and the original measures from there to the tile's own whole
/// numbers (004446ae), so of two about as far the one at the lower coordinates is nearer; here in
/// half tiles.
pub(crate) fn nearest(points: &[Point], tile: (u32, u32)) -> u16 {
    assert!(!points.is_empty(), "a group with points");
    let mut best = (0u16, u64::MAX);
    for (at, point) in (0u16..).zip(points) {
        let dx = 2 * (i64::from(point.tile.0) - i64::from(tile.0)) + 1;
        let dy = 2 * (i64::from(point.tile.1) - i64::from(tile.1)) + 1;
        let distance = u64::try_from(dx * dx + dy * dy).expect("a sum of squares");
        if distance < best.1 {
            best = (at, distance);
        }
    }
    assert!(usize::from(best.0) < points.len(), "a point of the group");
    assert!(best.1 != u64::MAX, "some point was measured");
    best.0
}

impl World<'_> {
    /// A command from `player` to add a patrol point at `tile` for its unit `unit`
    /// (`EEMAddPatrolPoint`): a unit already patrolling extends its group; any other scripted
    /// unit starts a new one-point group and patrols it. Ignored off the map, for an unscripted
    /// unit, and when every group slot is taken.
    pub(crate) fn order_patrol(&mut self, player: u8, unit: u32, tile: (u16, u16)) {
        let side = self.map().side();
        let Some(index) = self.reached(player, unit) else { return };
        let found = self.units()[crate::map::index(index)];
        if found.action == 0 || u32::from(tile.0) >= side || u32::from(tile.1) >= side {
            return;
        }
        // The goal's own group takes the point, whoever made it: a converted unit still
        // patrols its old owner's.
        if let Target::Patrol { group, .. } = found.goal.target {
            assert!(self.patrols[usize::from(group)].live, "a goal's group is live");
            assert!(self.put_patrol_point((player, group), tile, None), "on the map");
            return;
        }
        let Some(group) = self.new_patrol_group(found.owner) else { return };
        assert!(self.put_patrol_point((player, group), tile, None), "an empty group takes it");
        // `EEUGPatrol(1)` has no current point (00615446); `DispatchGoal` gives it
        // (`crate::dispatch_goal`).
        self.dispatch_patrol(index, group, None);
        assert!(found.action != 0, "a scripted unit patrols");
        assert!(found.alive, "the living patrol");
    }

    /// The patrol group in slot `slot`, if it is live.
    pub fn patrol_group(&self, slot: u8) -> Option<&Group> {
        let group = self.patrols.get(usize::from(slot)).filter(|g| g.live);
        assert!(usize::from(slot) < GROUPS_MAX || group.is_none(), "a slot of the table");
        group
    }

    /// Unit `index` patrols its town (`FindUnitTown_005ecb95` over its owner's towns, the town's
    /// group `+0x6c`, `NearestPatrolPoint_005526e3`, then `EEUGPatrol(group, point, 1)` in a
    /// one-unit active group with action 8013): the town's group, a port group marked `town`
    /// over the town points (`World::town_group_of`), shared by every unit of the town, and the
    /// patrol pushed in place of the head goal from the point nearest the unit. Nothing when the
    /// town has no group (one of a single tile, or none) or no slot is free. Shared by the
    /// set-up's unresolved patrols (`crate::set_up`) and trigger behaviour 4
    /// (`crate::triggers`). Returns whether the unit got the patrol.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    pub(crate) fn patrol_town(&mut self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "the living patrol");
        assert!(unit.action != 0, "a scripted unit keeps a goal");
        // The world (player 0) keeps no towns. Two town buildings on one tile give it once,
        // as a town's tiles are a set (`EETown::AddTile` 004a69e3, `World::town_group_of`).
        if unit.owner == 0 {
            return false;
        }
        let (x, y) = unit.tile();
        let tile = (i32::try_from(x).unwrap_or(i32::MAX), i32::try_from(y).unwrap_or(i32::MAX));
        let mut points = [Point::FREE; VERTICES_MAX];
        let Some(group) = self.town_group_of(unit.owner, tile, &mut points) else { return false };
        let points = &points[..usize::from(group.count)];
        let Some(slot) = self.town_group_slot(group, points) else { return false };
        self.patrol_on(index, slot);
        assert!(self.patrols[usize::from(slot)].town, "a town's group");
        true
    }

    /// The slot of town group `group` with `points` (`World::town_group_of`), taking a free one
    /// the first time; none when no slot is free. A copy an order added a point to is the town's still.
    pub(crate) fn town_group_slot(&mut self, group: Group, points: &[Point]) -> Option<u8> {
        assert!(group.town && group.live, "a town's live group");
        assert_eq!(usize::from(group.count), points.len(), "with its points");
        let same = |g: &Group| g.owner == group.owner && g.town_group == group.town_group;
        let copy = |g: &Group| g.live && g.town && same(g);
        if let Some(slot) = self.patrols.iter().position(copy) {
            let same = self.patrols[slot].count == group.count;
            let slot = u8::try_from(slot).expect("GROUPS_MAX fits a byte");
            if same {
                self.patrols.put(slot, group, points);
            }
            return Some(slot);
        }
        let slot = self.new_patrol_group(group.owner)?;
        self.patrols.put(slot, group, points);
        assert!(self.patrols[usize::from(slot)].live, "taken");
        Some(slot)
    }

    /// Unit `index` takes a patrol on group `slot` (`EEUGPatrol(group, point, 1)` dispatched
    /// in a one-unit active group, action 8013), pushed in place of its head goal from the
    /// point nearest it.
    pub(crate) fn patrol_on(&mut self, index: u32, slot: u8) {
        assert!(self.patrols[usize::from(slot)].live, "a live group");
        // `EEUGPatrol(group, nearest point, 1)` (0061549e), which `DispatchGoal` gives
        // (`crate::dispatch_goal`): the unit walks to the nearest point and on from there.
        let tile = self.units()[crate::map::index(index)].tile();
        let nearest = nearest(self.patrols.points(slot), tile);
        self.dispatch_patrol(index, slot, Some(nearest));
        let after = self.units()[crate::map::index(index)];
        assert!(!after.alive || after.order_goal().is_some(), "on its way");
    }

    /// The group of the patrol point whose unit id is `id` (`+0x1c4` of an `EEPathPoint`,
    /// `notes/actions.md` 5.4): a live group holding it, else the group of the town it is a
    /// point of, which takes a slot then. None for an id no point took.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    pub(crate) fn point_group(&mut self, id: u32) -> Option<u8> {
        if id == 0 {
            return None;
        }
        let mut live = self.patrols.live();
        if let Some((slot, ..)) = live.find(|(.., points)| points.iter().any(|p| p.id == id)) {
            assert!(usize::from(slot) < GROUPS_MAX, "a slot of the table");
            return Some(slot);
        }
        drop(live);
        let point = *self.town_points().iter().find(|p| p.id == id && !p.dropped())?;
        let mut points = [Point::FREE; VERTICES_MAX];
        let group = self.town_group_of_point(&point, &mut points)?;
        let slot = self.town_group_slot(group, &points[..usize::from(group.count)])?;
        assert!(self.patrols[usize::from(slot)].owner == point.owner, "the point's owner's");
        Some(slot)
    }

    /// A free group slot for `owner`; with none left, the groups no unit's goal refers to are
    /// released first **[port: a bounded table, past which the game stops]**.
    pub(crate) fn new_patrol_group(&mut self, owner: u8) -> Option<u8> {
        if self.patrols.iter().all(|g| g.live) {
            self.release_patrol_groups();
        }
        let free = self.patrols.iter().position(|g| !g.live);
        assert!(free.is_some(), "room for a patrol group");
        let free = free?;
        self.patrols[free] = Group { owner, live: true, ..Group::EMPTY };
        assert!(self.patrols[free].live, "taken");
        assert_eq!(self.patrols[free].count, 0, "a new group has no points");
        Some(u8::try_from(free).expect("GROUPS_MAX fits a byte"))
    }

    /// Releases the groups no unit's goal refers to, their points' checksum terms kept
    /// (`Patrols::retired_term`).
    pub(crate) fn release_patrol_groups(&mut self) {
        let mut used = [false; GROUPS_MAX];
        for (_, unit) in self.kept_units().filter(|(_, u)| u.alive) {
            // The goal a chain of auto waypoints leads to waits in the chain (`routes::Chain`),
            // where the original keeps it in the goal queue: it refers to its group too.
            let goals = core::iter::once(&unit.goal).chain(self.goals_queued(unit));
            for goal in goals.chain(core::iter::once(&unit.chain.order)) {
                if let Target::Patrol { group, .. } = goal.target {
                    used[usize::from(group)] = true;
                }
            }
        }
        let mut retired = self.patrols.retired_term;
        for (slot, used) in (0u8..).zip(used) {
            let group = self.patrols[usize::from(slot)];
            if group.live && !used {
                // A town's points stay the town's.
                if !group.town {
                    let term = crate::reserved_ids::points_term(self.patrols.points(slot));
                    retired = retired.wrapping_add(term);
                }
                self.patrols.free(slot);
            }
        }
        self.patrols.retired_term = retired;
        assert!(self.patrols.iter().all(|g| g.live || g.count == 0), "free slots are empty");
        assert!(self.patrols.iter().zip(used).all(|(g, used)| g.live || !used), "goals' kept");
    }

    /// A patrol goal becoming current (`EEUGPatrol` slot 21): its point becomes the group's
    /// point nearest the unit, the attempts start over, and the unit prepares to move there. In
    /// a group with no point left it does nothing (`World::starts_nothing`), but for the goal's
    /// point, which the original drops and the port keeps **[port]**.
    pub(crate) fn activate_patrol(&mut self, index: u32) -> u16 {
        let unit = self.units()[crate::map::index(index)];
        let Target::Patrol { group, forward, .. } = unit.goal.target else {
            unreachable!("only patrol goals are activated");
        };
        if self.patrols[usize::from(group)].count == 0 {
            assert!(self.starts_nothing(index), "no caller enters the action");
            return action::PREPARE_TO_MOVE;
        }
        let nearest = nearest(self.patrols.points(group), unit.tile());
        let goal = &mut self.unit_mut(index).goal;
        goal.target = Target::Patrol { group, point: nearest, forward, lost: None, unset: false };
        goal.start_over();
        assert!(self.patrols[usize::from(group)].live, "a goal's group is live");
        assert!(nearest < self.patrols[usize::from(group)].count, "a point of the group");
        action::PREPARE_TO_MOVE
    }

    /// GetNextPatrolPoint's entry (`EnterAction` 0061573b): the contact is forgotten; a goal with
    /// no current point takes the first; a lone point the unit stands on leads nowhere; else the
    /// next point in the current direction, turning at an open chain's end. With a point, the unit
    /// prepares to move to it at once; a group with none left turns the direction round and leads
    /// nowhere, and the unit goes Idle.
    pub(crate) fn next_patrol_point(&mut self, index: u32) -> Option<u16> {
        self.unit_mut(index).contact = None;
        let unit = self.units()[crate::map::index(index)];
        let Target::Patrol { group, point, forward, lost, unset } = unit.goal.target else {
            return None;
        };
        let chain = self.patrols[usize::from(group)];
        let stands = self.patrol_point((group, point), lost);
        if chain.count == 1 && unit.tile() == stands && !unset {
            return None;
        }
        if chain.count == 0 {
            // Neither `NextPoint` nor `PreviousPoint` finds one, and the flag is turned between.
            let target = Target::Patrol { group, point, forward: !forward, lost, unset };
            self.unit_mut(index).goal.target = target;
            return None;
        }
        // From a point deleted since, the search starts at the nearest the group has now
        // (`IndexOfPoint` 005527ca).
        let point = lost.map_or(point, |held| nearest(self.patrols.points(group), held.wide()));
        let (ahead, behind) = if forward {
            (chain.next(point), chain.previous(point))
        } else {
            (chain.previous(point), chain.next(point))
        };
        let (point, forward) = match (ahead, behind) {
            // `NextPoint` and `PreviousPoint` of no point are the first.
            _ if unset => (0, forward),
            (Some(ahead), _) => (ahead, forward),
            (None, Some(behind)) => (behind, !forward),
            (None, None) => return None,
        };
        let goal = &mut self.unit_mut(index).goal;
        goal.target = Target::Patrol { group, point, forward, lost: None, unset: false };
        goal.start_over();
        assert!(point < chain.count, "a point of the group");
        assert!(self.units()[crate::map::index(index)].contact.is_none(), "the contact cleared");
        Some(action::PREPARE_TO_MOVE)
    }

    /// The conditions a patrol goal answers, `None` for the others.
    pub(crate) fn patrol_condition(&self, unit: &crate::units::Unit, id: u16) -> Option<bool> {
        let answer = match id {
            GOAL_IS_PATROL => matches!(unit.goal.target, Target::Patrol { .. }),
            NEXT_PATROL_POINT_RETRIEVED => unit.waypoints_left() > 0,
            _ => return None,
        };
        assert!(id == GOAL_IS_PATROL || id == NEXT_PATROL_POINT_RETRIEVED, "its own conditions");
        assert!(unit.alive, "asked of the living");
        Some(answer)
    }

    /// The tile of point `point` of group `group`, or of the deleted point the goal still
    /// holds (`lost`, [`Target::Patrol`]): a patrol goal's destination.
    pub(crate) fn patrol_point(
        &self,
        (group, point): (u8, u16),
        lost: Option<LostPoint>,
    ) -> (u32, u32) {
        let chain = &self.patrols[usize::from(group)];
        assert!(chain.live, "a goal's group is live");
        let points = self.patrols.points(group);
        let (x, y) = lost.map_or_else(|| points[usize::from(point)].tile, |held| held.tile);
        assert!(u32::from(x) < self.map().side() && u32::from(y) < self.map().side(), "on the map");
        (u32::from(x), u32::from(y))
    }

    /// The height of the same point: what it was made at (`World::path_point_height`), whether
    /// its group still has it or not.
    pub(crate) fn patrol_point_height(
        &self,
        (group, point): (u8, u16),
        lost: Option<LostPoint>,
    ) -> f32 {
        let chain = &self.patrols[usize::from(group)];
        assert!(point < chain.count || lost.is_some(), "a point of the group, or one it lost");
        let points = self.patrols.points(group);
        let bits = lost.map_or_else(|| points[usize::from(point)].height, |held| held.height);
        let height = f32::from_bits(bits);
        assert!(height.is_finite(), "a height");
        height
    }

    /// Folds the live groups into `digest`, so a world with none hashes as before patrols.
    pub(crate) fn hash_patrols(&self, digest: u64) -> u64 {
        let mut hash = digest;
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let mut live = 0u32;
        for (slot, group, points) in self.patrols.live() {
            live += 1;
            let flags = u8::from(group.closed) | u8::from(group.town) << 1;
            let [count, more] = group.count.to_le_bytes();
            write(&[slot, group.owner, flags, count]);
            // A group of the few points it had before version 347 hashes as it did then.
            if more != 0 {
                write(&[more]);
            }
            for point in points {
                write(&point.tile.0.to_le_bytes());
                write(&point.tile.1.to_le_bytes());
                write(&point.id.to_le_bytes());
                write(&point.height.to_le_bytes());
                write(&point.listed.to_le_bytes());
            }
            // The killed points, a bit each, in words of 64: one at least.
            for word in 0..points.len().div_ceil(64).max(1) {
                let of = points.iter().skip(64 * word).take(64).enumerate();
                let bits = of.fold(0u64, |bits, (at, p)| bits | u64::from(p.killed) << at);
                write(&bits.to_le_bytes());
            }
            write(&group.town_group.to_le_bytes());
        }
        if self.patrols.retired_term != 0 {
            write(&self.patrols.retired_term.to_le_bytes());
        }
        assert!(crate::map::index(live) <= GROUPS_MAX, "a bounded table");
        assert!(live > 0 || self.patrols.retired_term != 0 || hash == digest, "none, no change");
        hash
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// A table with one group of `points`, in slot 0.
    fn group(points: &[(u16, u16)], closed: bool) -> std::boxed::Box<Table> {
        let mut table = std::boxed::Box::new(Table::EMPTY);
        table[0] = Group { live: true, closed, ..Group::EMPTY };
        points.iter().for_each(|point| assert!(table.add(0, *point)));
        table
    }

    /// An open chain turns at both ends, a closed loop wraps both ways, and a lone point is its
    /// own next point only going forward.
    #[test]
    fn chains_turn_and_loops_wrap() {
        let open = group(&[(1, 1), (2, 2), (3, 3)], false)[0];
        assert_eq!((open.next(2), open.previous(0)), (None, None));
        assert_eq!((open.next(0), open.previous(2)), (Some(1), Some(1)));
        let closed = group(&[(1, 1), (2, 2), (3, 3)], true)[0];
        assert_eq!((closed.next(2), closed.previous(0)), (Some(0), Some(2)));
        let lone = group(&[(4, 4)], false)[0];
        assert_eq!((lone.next(0), lone.previous(0)), (Some(0), None));
    }

    /// A soldier standing on its patrol's lone point goes nowhere, but with no current point, as
    /// after an upgrade on the way there, it goes to it once more (0061573b).
    #[test]
    fn a_goal_with_no_current_point_goes_to_the_first_once_more() {
        extern crate std;
        let script = |test: fn(&mut World<'_>)| {
            crate::behavior::tests::with_script_and(0, |_| {}, test);
        };
        script(|world| {
            let soldier = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            world.order_patrol(0, soldier, (4, 6));
            let index = world.index_of(soldier).unwrap();
            assert_eq!(world.next_patrol_point(index), None, "on its lone point");
            let mut goal = world.units()[crate::map::index(index)].goal;
            let Target::Patrol { unset, .. } = &mut goal.target else { panic!("a patrol") };
            assert!(!*unset, "it had the point");
            *unset = true;
            world.unit_mut(index).goal = goal;
            let words = goal.target.words();
            assert_eq!(words.1 & 0x200, 0, "the group's word");
            assert_eq!(words.2 & 0x200, 0x200, "the mark a save keeps");
            assert_eq!(world.next_patrol_point(index), Some(action::PREPARE_TO_MOVE), "again");
            assert_eq!(world.next_patrol_point(index), None, "and only once");
        });
    }

    /// Adding the first point again closes the loop without a point; the nearest point is the
    /// first of equals.
    #[test]
    fn adding_points_closes_and_finds_the_nearest() {
        let mut chain = group(&[(1, 1), (5, 1)], false);
        assert!(!chain.add(0, (1, 1)), "no point made");
        assert!(chain[0].closed);
        assert_eq!([chain.points(0)[0].tile, chain.points(0)[1].tile], [(1, 1), (5, 1)]);
        assert_eq!(chain[0].count, 2);
        assert_eq!(nearest(chain.points(0), (3, 1)), 0, "the first of equals");
        assert_eq!(nearest(chain.points(0), (4, 4)), 1);
        let turned = group(&[(5, 1), (1, 1)], false);
        let near = nearest(turned.points(0), (3, 1));
        assert_eq!(near, 1, "as far in tiles: the lower side is nearer");
    }

    /// Groups grow, take a point in their middle, are replaced and freed in any order, checked
    /// against a list each: every other group keeps its points, and the table equals one that
    /// was given the same groups at once, so nothing of its history is left in it.
    #[test]
    fn the_store_holds_each_group_s_points() {
        let point = |id: u32| Point { tile: (1, 1), id, ..Point::FREE };
        let mut table = std::boxed::Box::new(Table::EMPTY);
        let mut model: [std::vec::Vec<Point>; 4] = Default::default();
        let mut random = rts_engine::random::Random::with_state(5);
        for id in 1..2000u32 {
            let draw = random.next_in_series();
            let slot = u8::try_from(draw % 4).unwrap();
            let held = &mut model[usize::from(slot)];
            let live = Group { live: true, ..Group::EMPTY };
            match draw / 4 % 40 {
                0 => {
                    table.free(slot);
                    held.clear();
                }
                1 => {
                    *held = (0..draw / 160 % 90).map(|at| point(id << 8 | at)).collect();
                    table.put(slot, live, held);
                }
                _ => {
                    if held.is_empty() {
                        table.put(slot, live, &[]);
                    }
                    let at = usize::try_from(draw / 160).unwrap() % (held.len() + 1);
                    table.insert(slot, u16::try_from(at).unwrap(), (1, 1));
                    table.points_mut(slot)[at] = point(id);
                    held.insert(at, point(id));
                }
            }
            for (slot, held) in (0u8..).zip(&model) {
                assert_eq!(table.points(slot), held, "slot {slot} after step {id}");
            }
        }
        assert!(model.iter().any(|held| held.len() > 64), "a long one among them");
        let mut fresh = std::boxed::Box::new(Table::EMPTY);
        for slot in (0u8..4).rev() {
            let held = &model[usize::from(slot)];
            fresh.put(slot, table[usize::from(slot)], held);
        }
        assert!(fresh == table, "the same groups, the same table");
    }

    /// The store of the points holds as many as it says, all in one group if need be, and with
    /// one more the game stops.
    #[test]
    #[should_panic(expected = "the patrol groups' points are full: 8192 of 8192, 8191 of them in")]
    fn a_point_past_the_store_stops_the_game() {
        let mut table = group(&[(9, 9)], false);
        table[7] = Group { live: true, ..Group::EMPTY };
        for at in 1..POINTS_MAX {
            assert!(table.add(7, (u16::try_from(at).unwrap(), 9)), "room");
        }
        assert_eq!(usize::from(table[7].count), POINTS_MAX - 1);
        table.add(7, (0, 0));
    }

    /// A soldier killed on patrol keeps its goal while its body lies; once every slot is taken,
    /// a new group releases the dead one's. A save made then loads, the body as it was.
    #[test]
    fn a_body_whose_patrol_was_released_survives_a_save() {
        extern crate std;
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let soldier = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
                world.order_patrol(0, soldier, (9, 6));
                let index = world.index_of(soldier).unwrap();
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
                let body = world.units()[crate::map::index(index)];
                let Target::Patrol { group, .. } = body.goal.target else {
                    panic!("its goal kept: {:?}", body.goal)
                };
                for _ in 1..GROUPS_MAX {
                    let slot = world.new_patrol_group(0).expect("a free slot");
                    assert!(world.patrols.add(slot, (3, 3)));
                }
                // The table is full, so this one releases every group no living unit patrols.
                let slot = world.new_patrol_group(0).expect("a released slot");
                assert!(world.patrols.add(slot, (3, 3)));
                world.patrols.free(slot);
                assert!(world.patrol_group(group).is_none(), "the dead one's is gone");
                let mut bytes = std::vec![0u8; 1 << 22];
                let length = crate::save::save(world, &mut bytes).unwrap() as usize;
                crate::behavior::tests::with_script_and(
                    0,
                    |_| {},
                    |loaded| {
                        crate::save::load(loaded, &bytes[..length]).unwrap();
                        crate::digest::assert_alike(loaded, world);
                    },
                );
            },
        );
    }
}
