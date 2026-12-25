//! Each player's unit list (`player+0x450`, `notes/units.md` 2.2), in the original's order.
//!
//! The original keeps every unit a player owns, simple and complex, on one doubly linked list
//! (head `+0x450`, tail `+0x454`, linked through the unit's `+0x0c` and `+0x10`) and in 128
//! buckets by id (`player+0x38 + 8·(id & 0x7f)`: the bucket's first unit and its count).
//! `FUN_0055fb66` adds a unit: to an empty list as its only member; as the first of an empty
//! bucket at the list's tail; into a bucket already holding units right after the bucket's
//! first (`FUN_00628d0a`), so a bucket's units stay together. `EEPlayer::DeleteQueuedUnits`
//! (0055f947) takes a unit out: the head and tail step past it, the bucket's count falls, and
//! when it was the bucket's first the next unit in the list becomes the first. Searches that
//! walk a player's units (a gatherer's drop site, `FindDropSite_005ff597`; the herds a player's
//! animals form, `EEPlayer::AssignHerds` 005560c3) walk this list from its head, so ties go to
//! the unit earlier in it.
//!
//! The order is history, not a function of the units: it depends on which unit was first into
//! a bucket and on which buckets emptied and filled again. So the port keeps the list as the
//! original does, linked through [`Unit::list_next`] and [`Unit::list_previous`], with each
//! player's head, tail and buckets here, and saves it ([`World::owner_list_order`]).
//!
//! **When a unit joins.** A unit made between ticks (a scenario's, a saved game's, the start's)
//! is added at once, in the order made: the loader reads each player's units bucket by bucket
//! and adds each as it reads it (`FUN_0055fc01`), which this reproduces. A unit made while a
//! tick runs is added at the tick's end, every player in index order adding its own in the
//! order it made them (`RTSPlayer::AddPendingUnits` 0055f8bb, `crate::active`).
//!
//! **Path points.** The original's patrol and town points are PathPoint units (object 0xdf),
//! which `AddUnit` lists as any other unit, though the active list refuses them
//! (`crate::active`). The port keeps them outside the unit table (`crate::reserved_ids`), so
//! each is a node of its own here ([`ListedPoint`], numbered from [`POINT_NODE`]), linked into
//! its owner's list as its unit would be: made between ticks it joins at once, made while a
//! tick runs at the tick's end with the units, and a deleted one (a town's merged or resynced
//! points, `crate::town_patrols`) leaves at the tick's deletions. [`World::owner_list`]
//! gives unit slots only, as nearly every search the original makes over a list passes the
//! points by; the few that a point answers walk [`World::owner_nodes`] (a player's regions,
//! `crate::computer::attack_regions`) or [`World::owner_list_ids`].
//!
//! **Projectiles.** A projectile is a unit of its launcher's owner too: listed when it is made
//! and taken off when it is deleted, after what is left of it has rotted (`crate::remains`). The
//! port keeps each as a node of its own here, as it does a path point. While it stood there no
//! more its bucket would count as filled, and the next unit of that bucket would join after its
//! first and not at the tail.
//!
//! **A rebuilt unit.** `ChangeUnitOwner_00638670` and `ReplaceUnitWithClass_0062f192` build a
//! new unit with the owner's next serial (`ReplaceUnitForNewOwner_0062f2e5`), which joins the
//! owner's list at the tick's end, and queue the old one for deletion. The port keeps one unit,
//! which takes the new id (`crate::rebuilt`) and joins in its bucket at the tick's end as a unit
//! made then does. The old one is listed until the deletions that follow, so a stand-in keeps
//! its place and bucket till then ([`World::list_replaced`]).

use crate::lookup::NONE;
use crate::units::{UNIT_COUNT_MAX, Unit};
use crate::world::{PLAYER_COUNT_MAX, World};

/// The buckets of a player's list (`id & 0x7f`).
pub(crate) const BUCKETS: usize = 128;
/// Units made or rebuilt in one tick, and the path points, that wait for its end to join their
/// lists: every unit a tick may rebuild ([`crate::unit_swaps::SWAPS_MAX`]) and as many made. Past
/// it the game stops.
const PENDING_MAX: usize = 2 * crate::unit_swaps::SWAPS_MAX;
/// [`Unit::list_bucket`] of a unit on no list.
pub(crate) const UNLISTED: u8 = 0;

/// The first node number of a path point (see the module's note): entry `node - POINT_NODE`
/// of [`OwnerLists::points`]. Unit slots lie below it.
pub(crate) const POINT_NODE: u32 = 1 << 30;
/// The path points and projectiles listed at once **[port: the original's list links any
/// number]**: every one that can have a place on the world's list (`crate::unit_list`), but for
/// the shots struck in the tick. Past it the game stops.
const POINTS_KEPT_MAX: usize = crate::unit_list::POINT_PLACES + 4096;
/// The units replaced in one tick that a stand-in is listed for ([`World::list_replaced`]), in
/// the entries past the points', so that neither takes the other's room: every unit a tick may
/// replace. Past it the game stops.
const STAND_INS_MAX: usize = crate::unit_swaps::SWAPS_MAX;
/// The entries of the points' table.
pub(crate) const POINTS_LISTED_MAX: usize = POINTS_KEPT_MAX + STAND_INS_MAX;

const _: () = assert!(BUCKETS.is_power_of_two() && BUCKETS < 255, "a bucket fits a byte");
const _: () = assert!(PENDING_MAX <= UNIT_COUNT_MAX as usize);
const _: () = assert!(UNIT_COUNT_MAX < POINT_NODE, "unit slots lie below the points");
const _: () = assert!(POINTS_LISTED_MAX < (u32::MAX - POINT_NODE) as usize, "nodes fit a word");

/// A path point on its owner's list (see the module's note): its id, links and bucket as a
/// unit's (`+0x24`, `+0x0c`, `+0x10`). `used` marks an entry in use; `queued` one deleted,
/// waiting for the tick's deletions to leave the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListedPoint {
    pub(crate) id: u32,
    pub(crate) owner: u8,
    pub(crate) bucket: u8,
    pub(crate) used: bool,
    pub(crate) queued: bool,
    /// Whether it stands in for a unit replaced this tick ([`World::list_replaced`]).
    stand_in: bool,
    next: u32,
    previous: u32,
}

impl ListedPoint {
    pub(crate) const FREE: Self = Self {
        id: 0,
        owner: 0,
        bucket: UNLISTED,
        used: false,
        queued: false,
        stand_in: false,
        next: NONE,
        previous: NONE,
    };
}

/// One player's list: its ends, its length, and each bucket's first unit and count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct List {
    head: u32,
    tail: u32,
    length: u32,
    first: [u32; BUCKETS],
    count: [u32; BUCKETS],
}

impl List {
    const EMPTY: Self =
        Self { head: NONE, tail: NONE, length: 0, first: [NONE; BUCKETS], count: [0; BUCKETS] };
}

/// Every player's list, the path points on them, and the units and points made this tick that
/// wait to join theirs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OwnerLists {
    lists: [List; PLAYER_COUNT_MAX],
    pub(crate) points: [ListedPoint; POINTS_LISTED_MAX],
    /// One past the last entry of `points` in use: derived, so that no walk of the table goes
    /// over its unused end.
    pub(crate) points_end: u32,
    /// Points deleted this tick that wait for its deletions to leave their lists.
    points_queued: u32,
    pending: [u32; PENDING_MAX],
    /// Whether each waiting unit was made this tick (`World::spawn_as`), so the rest of its
    /// `AddUnit` waits too ([`World::added_tail`]), rather than rebuilt, whose own counts are
    /// taken as it is rebuilt.
    pending_made: [bool; PENDING_MAX],
    pub(crate) pending_count: u32,
}

impl OwnerLists {
    /// What decides later play (`crate::world::fields`): each list's ends, length and buckets,
    /// the path points with their links, and what waits to join, none between ticks. The units'
    /// own links are theirs (`Unit::list_next`).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let OwnerLists {
            lists,
            points: _,
            points_end: _,
            points_queued,
            pending,
            pending_made,
            pending_count,
        } = self;
        let waiting = crate::map::index(*pending_count);
        let used = self.entries().iter().enumerate().filter(|(_, point)| point.used);
        assert!(waiting <= PENDING_MAX, "a bounded list");
        assert_eq!(pending.len(), pending_made.len(), "a mark each");
        let pending = (&pending[..waiting], &pending_made[..waiting]);
        (lists, crate::digest::Each(used), points_queued, pending)
    }

    /// The units made this tick that wait for its end to join their lists, on the map or off;
    /// not the path points made in it, which wait in the same queue.
    #[cfg(test)]
    pub(crate) fn made_pending(&self) -> impl Iterator<Item = u32> + '_ {
        let count = crate::map::index(self.pending_count);
        assert!(count <= PENDING_MAX, "within the queue");
        assert_eq!(self.pending.len(), self.pending_made.len(), "a mark each");
        let waiting = self.pending[..count].iter().zip(&self.pending_made[..count]);
        waiting.filter(|(node, made)| **made && **node < POINT_NODE).map(|(node, _)| *node)
    }

    /// The entries of the points' table up to the last in use.
    pub(crate) fn entries(&self) -> &[ListedPoint] {
        let entries = &self.points[..crate::map::index(self.points_end)];
        assert!(entries.last().is_none_or(|last| last.used), "ends with one in use");
        entries
    }

    /// Entry `entry`, free till now, holds `point`.
    fn take_entry(&mut self, entry: usize, point: ListedPoint) {
        assert!(point.used && !self.points[entry].used, "a free entry");
        self.points[entry] = point;
        let end = u32::try_from(entry + 1).expect("a bounded table");
        self.points_end = self.points_end.max(end);
        assert!(crate::map::index(self.points_end) <= POINTS_LISTED_MAX, "in the table");
    }

    /// The units and path points every list holds together.
    pub(crate) fn lists_total(&self) -> u32 {
        let total = self.lists.iter().map(|l| l.length).sum::<u32>();
        assert!(self.lists.iter().all(|l| l.length <= total), "a part of the whole");
        assert!(crate::map::index(total) <= UNIT_COUNT_MAX as usize + POINTS_LISTED_MAX);
        total
    }

    /// No unit listed. The world holds it in place, as it holds its other tables.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Self = Self {
        lists: [List::EMPTY; PLAYER_COUNT_MAX],
        points: [ListedPoint::FREE; POINTS_LISTED_MAX],
        points_end: 0,
        points_queued: 0,
        pending: [NONE; PENDING_MAX],
        pending_made: [false; PENDING_MAX],
        pending_count: 0,
    };
}

/// A walk of one player's list from its head, giving unit slots: path points are passed by.
pub(crate) struct Walk<'w> {
    units: &'w [Unit],
    points: &'w [ListedPoint; POINTS_LISTED_MAX],
    at: u32,
    left: u32,
}

impl Iterator for Walk<'_> {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        while self.at != NONE {
            assert!(self.left > 0, "a list no longer than its length");
            self.left -= 1;
            let node = self.at;
            if node >= POINT_NODE {
                self.at = self.points[point_entry(node)].next;
                continue;
            }
            self.at = self.units[crate::map::index(node)].list_next;
            assert!(self.at == NONE || self.left > 0, "the list ends with its length");
            return Some(node);
        }
        None
    }
}

/// The entry of the points table a point's node names.
fn point_entry(node: u32) -> usize {
    assert!(node >= POINT_NODE, "a point's node");
    let entry = crate::map::index(node - POINT_NODE);
    assert!(entry < POINTS_LISTED_MAX, "an entry of the table");
    entry
}

/// The bucket of a serial (`id & 0x7f`).
fn bucket_of(serial: u32) -> usize {
    let bucket = crate::map::index(serial) & (BUCKETS - 1);
    assert!(bucket < BUCKETS);
    assert_eq!(bucket, crate::map::index(serial % 128), "the id's low seven bits");
    bucket
}

impl World<'_> {
    /// `player`'s units in its list's order, from the head.
    pub(crate) fn owner_list(&self, player: u8) -> Walk<'_> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let list = &self.owner_lists.lists[usize::from(player)];
        let most = crate::map::index(self.unit_count) + POINTS_LISTED_MAX;
        assert!(crate::map::index(list.length) <= most, "a list of units and points");
        assert_eq!(list.head == NONE, list.length == 0, "an empty list has no head");
        assert_eq!(list.tail == NONE, list.length == 0, "an empty list has no tail");
        Walk {
            units: self.units(),
            points: &self.owner_lists.points,
            at: list.head,
            left: list.length,
        }
    }

    /// The ids on `player`'s list in its order, from the head: its units', and those of its path
    /// points and projectiles, which [`World::owner_list`] passes by, for the few walks of the
    /// original's that one of those can answer ([`World::projectile_listed`]).
    pub(crate) fn owner_list_ids(&self, player: u8) -> impl Iterator<Item = u32> + '_ {
        self.owner_nodes(player).map(|node| match self.listed_point(node) {
            Some(point) => point.id,
            None => self.units[crate::map::index(node)].id,
        })
    }

    /// The nodes of `player`'s list in its order, from the head: its units' slots, and the
    /// nodes of its path points and projectiles ([`World::listed_point`]).
    pub(crate) fn owner_nodes(&self, player: u8) -> impl Iterator<Item = u32> + '_ {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let list = &self.owner_lists.lists[usize::from(player)];
        assert_eq!(list.head == NONE, list.length == 0, "an empty list has no head");
        let mut node = list.head;
        (0..list.length).map_while(move |_| {
            if node == NONE {
                return None;
            }
            let here = node;
            node = self.node_links(here).1;
            Some(here)
        })
    }

    /// Whether unit `index` is on its owner's list (`+0x450`) as the original's walks of it
    /// within a tick find it: a unit made this tick is not yet (`RTSPlayer::AddPendingUnits`
    /// 0055f8bb), a dead one still is until the tick's deletions
    /// (`EEPlayer::DeleteQueuedUnits` 0055f947). A unit rebuilt this tick counts, for the old
    /// one it stands for is listed until those deletions **[port: under its new class]**.
    pub(crate) fn on_owner_list(&self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(index)];
        !unit.deleted && (unit.list_bucket != UNLISTED || unit.rebuilt)
    }

    /// Whether `player`'s list is empty (its head `+0x450` null): the units made this tick are not
    /// on it, the dead not yet deleted and the path points are.
    pub(crate) fn owner_list_empty(&self, player: u8) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let list = &self.owner_lists.lists[usize::from(player)];
        assert_eq!(list.head == NONE, list.length == 0, "an empty list has no head");
        list.head == NONE
    }

    /// `player`'s units on its list ([`World::on_owner_list`]), in slot order: for the checks
    /// that ask whether some unit is there (`CountPlayerObjectsOfClass_006363cd` and the like),
    /// to which the list's order is nothing. The dead not yet deleted are among them.
    pub(crate) fn listed_units(&self, player: u8) -> impl Iterator<Item = &Unit> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.owned_units(player).filter(|(index, _)| self.on_owner_list(*index)).map(|(_, u)| u)
    }

    /// What a search of `player`'s list by class finds
    /// (`CountPlayerObjectsOfClass_006363cd`), in the list's order: each unit with the class its
    /// entry answers with, which is all the original asks. The dead not yet deleted are there.
    /// So is a unit replaced this tick, under its old class and for its old owner: the new one
    /// joins only at the tick's end. The unit given for it is the one that stands in its place.
    pub(crate) fn listed_classes(&self, player: u8) -> impl Iterator<Item = (u16, &Unit)> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.owner_nodes(player).filter_map(|node| {
            let Some(entry) = self.listed_point(node) else {
                let unit = &self.units[crate::map::index(node)];
                return (!unit.deleted).then_some((unit.class, unit));
            };
            let (class, now) = self.unit_swaps.replaced(entry.id)?;
            Some((class, self.unit(now)?))
        })
    }

    /// The id of the first of `player`'s list (`+0x450`), whatever it is: a unit, a path point
    /// ([`World::path_point`]) or a projectile. For a unit replaced this tick, the one that
    /// stands in its place.
    pub(crate) fn listed_first(&self, player: u8) -> Option<u32> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let first = self.owner_nodes(player).find_map(|node| match self.listed_point(node) {
            Some(entry) => {
                Some(self.unit_swaps.replaced(entry.id).map_or(entry.id, |(_, now)| now))
            }
            None => {
                let unit = &self.units[crate::map::index(node)];
                (!unit.deleted).then_some(unit.id)
            }
        });
        assert!(first.is_none() || !self.owner_list_empty(player), "one of the list");
        first
    }

    /// `player`'s units its managers have been told of: gained at the end of the tick that made
    /// them (`ChooseRally` 0046e0b9) and not lost yet, which they are as they die
    /// (`CivManagerOnUnitAttacked` 0046e246). One rebuilt this tick is told of at its end.
    pub(crate) fn gained_units(&self, player: u8) -> impl Iterator<Item = &Unit> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.owned_living(player).filter(|u| u.list_bucket != UNLISTED && !u.rebuilt)
    }

    /// `player`'s units in the order `RTSPlayer::SaveUnits` (0055fe79) saves them, path points
    /// passed by ([`World::owner_nodes_saved`]). Each unit `keep` accepts is given to `visit`;
    /// returns how many.
    pub(crate) fn owner_list_saved(
        &self,
        player: u8,
        keep: &dyn Fn(u32) -> bool,
        visit: &mut dyn FnMut(u32),
    ) -> u32 {
        let mut count = 0u32;
        let most = self.owner_nodes_saved(player, &mut |_, node| {
            if node < POINT_NODE && keep(node) {
                visit(node);
                count += 1;
            }
        });
        assert!(count <= most, "each unit once");
        assert!(count <= self.unit_count, "units of the table");
        count
    }

    /// `player`'s list in the order `RTSPlayer::SaveUnits` (0055fe79) saves it: bucket by
    /// bucket, each one's first unit and then the rest of it from the list's last back. Each
    /// node, a unit's slot or a path point's ([`World::listed_point`]), is given to `visit`
    /// with its bucket; returns how many.
    pub(crate) fn owner_nodes_saved(&self, player: u8, visit: &mut dyn FnMut(usize, u32)) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let list = &self.owner_lists.lists[usize::from(player)];
        let mut count = 0u32;
        for bucket in 0..BUCKETS {
            let first = list.first[bucket];
            if list.count[bucket] == 0 {
                continue;
            }
            visit(bucket, first);
            count += 1;
            // From the tail back: each node at most once, as the forward walk.
            let mut node = list.tail;
            for _ in 0..list.length {
                if node == NONE {
                    break;
                }
                let (held, previous) = if node >= POINT_NODE {
                    let point = &self.owner_lists.points[point_entry(node)];
                    (point.bucket, point.previous)
                } else {
                    let unit = &self.units[crate::map::index(node)];
                    (unit.list_bucket, unit.list_previous)
                };
                if usize::from(held) == bucket + 1 && node != first {
                    visit(bucket, node);
                    count += 1;
                }
                node = previous;
            }
        }
        assert!(count <= list.length, "each once");
        count
    }

    /// The path point at `node` of a list, or `None` for a unit's.
    pub(crate) fn listed_point(&self, node: u32) -> Option<&ListedPoint> {
        assert!(node != NONE, "a node of a list");
        let point = (node >= POINT_NODE).then(|| &self.owner_lists.points[point_entry(node)]);
        assert!(point.is_none_or(|p| p.used), "an entry in use");
        point
    }

    /// The unit after `index` in its owner's list, path points passed by: a walk that changes
    /// the world between its units steps by this.
    pub(crate) fn owner_list_after(&self, index: u32) -> Option<u32> {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(index)];
        assert_ne!(unit.list_bucket, UNLISTED, "a unit on a list");
        let mut node = unit.list_next;
        for _ in 0..=POINTS_LISTED_MAX {
            if node == NONE || node < POINT_NODE {
                break;
            }
            node = self.owner_lists.points[point_entry(node)].next;
        }
        assert!(node == NONE || node < self.unit_count, "past every point");
        (node != NONE).then_some(node)
    }

    /// Unit `index`, just made, joins its owner's list with its own id's serial: at once
    /// between ticks, at the tick's end while one runs. Returns whether it waits for the
    /// tick's end, where its `AddUnit` also researches its class's tech ([`World::list_pending`]).
    pub(crate) fn list_made(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let id = self.units[crate::map::index(index)].id;
        assert_eq!(self.units[crate::map::index(index)].list_bucket, UNLISTED, "not yet listed");
        if self.defer_added_research(index) {
            return true;
        }
        self.list_add(index, id & crate::units::SERIAL_MAX);
        false
    }

    /// While a tick runs, unit `index` waits for the tick's end, where its owner's
    /// `AddUnit` (005549d1) lists it and researches its class's tech
    /// ([`World::list_pending`]); a unit already listed only researches there. Between ticks it
    /// waits for nothing and the caller does both at once; with the queue full the game stops. Returns whether it waits.
    pub(crate) fn defer_added_research(&mut self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let lists = &mut self.owner_lists;
        if !self.added.ticking {
            return false;
        }
        let waiting = crate::map::index(lists.pending_count);
        let at = crate::room::place("units a tick adds to their lists", waiting, PENDING_MAX);
        lists.pending[at] = index;
        lists.pending_made[at] = false;
        lists.pending_count += 1;
        assert!(crate::map::index(lists.pending_count) <= PENDING_MAX, "within the queue");
        assert!(index < POINT_NODE, "a unit's node, not a point's");
        true
    }

    /// Whether unit `index` waits for the tick's end to be added to its owner's list
    /// ([`World::list_pending`]). Only units made or rebuilt in the tick wait, so few are read.
    pub(crate) fn research_waits(&self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let lists = &self.owner_lists;
        assert!(crate::map::index(lists.pending_count) <= PENDING_MAX, "within the queue");
        let waiting = &lists.pending[..crate::map::index(lists.pending_count)];
        self.added.ticking && waiting.contains(&index)
    }

    /// The tick's end (`RTSPlayer::AddPendingUnits` 0055f8bb): every player in index order
    /// adds the units it made this tick, in the order it made them, to its list, and each
    /// unit's `EEPlayer::AddUnit` (005549d1) then researches its class's tech when it is
    /// finished (`+0x340`, read now: a site finished during the tick counts), as the tree's
    /// slot 4 does (`World::research_added_at_end`). A unit queued twice (made, then rebuilt
    /// in the same tick) researches twice, the second finding the tech done.
    pub(crate) fn list_pending(&mut self) {
        for player in 0..PLAYER_COUNT_MAX {
            self.list_pending_of(player);
        }
        let count = self.owner_lists.pending_count;
        let most = crate::map::index(self.unit_count) + POINTS_LISTED_MAX;
        assert!(!self.added.ticking || crate::map::index(count) <= most, "units and points");
        self.owner_lists.pending_count = 0;
    }

    /// [`World::list_pending`] for `player` alone, as its slot 1 runs it outside the tick's end
    /// (`CreateBuildingFoundation_0062ef8a`, [`World::place_foundation`]): the other players'
    /// units go on waiting, in the order made.
    pub(crate) fn list_pending_of(&mut self, player: usize) {
        assert!(player < PLAYER_COUNT_MAX, "a player");
        let count = self.owner_lists.pending_count;
        let mut kept = 0u32;
        for at in 0..count {
            let node = self.owner_lists.pending[crate::map::index(at)];
            let made = self.owner_lists.pending_made[crate::map::index(at)];
            let (owner, bucket, id) = self.node_owner_bucket_id(node);
            if usize::from(owner) != player {
                self.owner_lists.pending[crate::map::index(kept)] = node;
                self.owner_lists.pending_made[crate::map::index(kept)] = made;
                kept += 1;
                continue;
            }
            if bucket == UNLISTED {
                self.link_node(owner, node, id & crate::units::SERIAL_MAX);
            }
            if node < POINT_NODE {
                self.research_added_at_end(node);
                if made {
                    self.added_tail(node);
                }
            }
        }
        assert_eq!(self.owner_lists.pending_count, count, "adding a unit queues none");
        self.owner_lists.pending_count = kept;
        assert!(kept <= count && crate::map::index(count) <= PENDING_MAX, "within the queue");
    }

    /// Unit `index`, just made and waiting for the tick's end ([`World::list_made`]), was made
    /// rather than rebuilt: the rest of its `AddUnit` waits with its listing.
    pub(crate) fn pending_was_made(&mut self, index: u32) {
        let lists = &mut self.owner_lists;
        assert!(lists.pending_count > 0, "a unit waits");
        let last = crate::map::index(lists.pending_count - 1);
        assert_eq!(lists.pending[last], index, "the unit just queued");
        lists.pending_made[last] = true;
    }

    /// The tail of `EEPlayer::AddUnit` (005549d1) after the research, for a unit made: the
    /// owner's slot 48 (a computer player's unit manager registers it, `ChooseRally` 0046e0b9,
    /// `crate::computer::records`), then its kind's count (`FUN_0055dd66`, `FUN_0055dbcf`).
    /// Between ticks [`World::spawn_as`] runs it at once; in a tick it waits for the tick's end
    /// with the listing, so the tick's computer players and statistics do not see the unit yet.
    /// A unit killed since it was made is counted, as the original's queued unit is, but not
    /// registered **[port: the original's manager would take a dead unit, which the deletions
    /// at the tick's end then drop]**.
    pub(crate) fn added_tail(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        if unit.alive {
            self.computer_gained(index);
        }
        self.count_kind(&unit);
        assert_eq!(self.units[crate::map::index(index)].id, unit.id, "the same unit");
    }

    /// `FUN_0055fb66`: unit `index` joins its owner's list in the bucket of `serial`.
    pub(crate) fn list_add(&mut self, index: u32, serial: u32) {
        let unit = self.units[crate::map::index(index)];
        assert_eq!(unit.list_bucket, UNLISTED, "on no list yet");
        assert!(!unit.deleted, "a deleted unit is on no list");
        self.link_node(unit.owner, index, serial);
    }

    /// `FUN_0055fb66` for a node, a unit's slot or a point's: it joins `owner`'s list in the
    /// bucket of `serial`, as its only member, at the tail as the first of an empty bucket, or
    /// right behind its bucket's first.
    fn link_node(&mut self, owner: u8, node: u32, serial: u32) {
        assert_eq!(self.node_owner_bucket_id(node).1, UNLISTED, "on no list yet");
        let bucket = bucket_of(serial);
        let list = &mut self.owner_lists.lists[usize::from(owner)];
        let (previous, next) = if list.head == NONE {
            list.head = node;
            list.tail = node;
            (NONE, NONE)
        } else if list.count[bucket] == 0 {
            let tail = list.tail;
            list.tail = node;
            (tail, NONE)
        } else {
            let first = list.first[bucket];
            let next = self.node_links(first).1;
            if next == NONE {
                self.owner_lists.lists[usize::from(owner)].tail = node;
            }
            (first, next)
        };
        let list = &mut self.owner_lists.lists[usize::from(owner)];
        if list.count[bucket] == 0 {
            list.first[bucket] = node;
        }
        list.count[bucket] += 1;
        list.length += 1;
        let length = list.length;
        if previous != NONE {
            let behind = self.node_links(previous).0;
            self.set_node_links(previous, (behind, node));
        }
        if next != NONE {
            let after = self.node_links(next).1;
            self.set_node_links(next, (node, after));
        }
        self.set_node_links(node, (previous, next));
        self.set_node_bucket(node, u8::try_from(bucket + 1).expect("a bucket fits a byte"));
        assert!(
            crate::map::index(length) <= crate::map::index(self.unit_count) + POINTS_LISTED_MAX
        );
        assert!(previous == NONE || previous != node, "never its own neighbour");
        assert!(next == NONE || next != node, "never its own neighbour");
    }

    /// A node's owner, its bucket as [`Unit::list_bucket`] keeps it, and its id.
    fn node_owner_bucket_id(&self, node: u32) -> (u8, u8, u32) {
        if node >= POINT_NODE {
            let point = self.owner_lists.points[point_entry(node)];
            assert!(point.used, "a point in use");
            return (point.owner, point.bucket, point.id);
        }
        assert!(node < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(node)];
        (unit.owner, unit.list_bucket, unit.id)
    }

    /// A node's links: the one before it and the one after it.
    fn node_links(&self, node: u32) -> (u32, u32) {
        if node >= POINT_NODE {
            let point = &self.owner_lists.points[point_entry(node)];
            return (point.previous, point.next);
        }
        assert!(node < self.unit_count, "a unit of the table");
        let unit = &self.units[crate::map::index(node)];
        (unit.list_previous, unit.list_next)
    }

    fn set_node_links(&mut self, node: u32, (previous, next): (u32, u32)) {
        assert!(previous != node && next != node, "never its own neighbour");
        if node >= POINT_NODE {
            let point = &mut self.owner_lists.points[point_entry(node)];
            (point.previous, point.next) = (previous, next);
        } else {
            let unit = &mut self.units[crate::map::index(node)];
            (unit.list_previous, unit.list_next) = (previous, next);
        }
    }

    fn set_node_bucket(&mut self, node: u32, bucket: u8) {
        assert!(usize::from(bucket) <= BUCKETS, "a bucket or none");
        if node >= POINT_NODE {
            self.owner_lists.points[point_entry(node)].bucket = bucket;
        } else {
            self.units[crate::map::index(node)].list_bucket = bucket;
        }
    }

    /// `EEPlayer::DeleteQueuedUnits` (0055f947) for one unit: it leaves its owner's list, the
    /// next unit becoming its bucket's first when it was. A unit on no list is left alone.
    pub(crate) fn list_remove(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        if unit.list_bucket == UNLISTED {
            return;
        }
        self.unlink_node(unit.owner, index);
        assert_eq!(self.units[crate::map::index(index)].list_bucket, UNLISTED);
    }

    /// `EEPlayer::DeleteQueuedUnits` (0055f947) for a listed node of `owner`'s list: the head
    /// and tail step past it, its bucket's count falls, and when it was the bucket's first the
    /// next node in the list becomes the first.
    fn unlink_node(&mut self, owner: u8, node: u32) {
        let (listed_owner, listed_bucket, _) = self.node_owner_bucket_id(node);
        assert_eq!(listed_owner, owner, "on its owner's list");
        assert_ne!(listed_bucket, UNLISTED, "on a list");
        let bucket = usize::from(listed_bucket - 1);
        let (previous, next) = self.node_links(node);
        let list = &mut self.owner_lists.lists[usize::from(owner)];
        assert!(list.count[bucket] > 0 && list.length > 0, "a member of the list");
        if list.head == node {
            list.head = next;
        }
        if list.tail == node {
            list.tail = previous;
        }
        list.count[bucket] -= 1;
        list.length -= 1;
        if list.count[bucket] == 0 {
            list.first[bucket] = NONE;
        } else if list.first[bucket] == node {
            list.first[bucket] = next;
        }
        if previous != NONE {
            let behind = self.node_links(previous).0;
            self.set_node_links(previous, (behind, next));
        }
        if next != NONE {
            let after = self.node_links(next).1;
            self.set_node_links(next, (previous, after));
        }
        self.set_node_links(node, (NONE, NONE));
        self.set_node_bucket(node, UNLISTED);
        let list = &self.owner_lists.lists[usize::from(owner)];
        assert!(list.head != node && list.tail != node, "off the list's ends");
        assert!(list.first[bucket] != node, "no longer its bucket's first");
    }

    /// Unit `index`, rebuilt as a new unit or given to another owner, is off its list. While a
    /// tick runs the old unit stays there until the tick's deletions, after the units made in
    /// the tick have joined (`AddPendingUnits` 0055f8bb, then `DeleteQueuedUnits` 0055f947), so
    /// a stand-in with its id holds its place and its bucket: a new unit of that bucket joins
    /// behind it, not at the tail.
    pub(crate) fn list_replaced(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        if unit.list_bucket == UNLISTED {
            return;
        }
        if !self.added.ticking {
            self.list_remove(index);
            return;
        }
        let node = self.new_stand_in(unit.owner, unit.id);
        let bucket = usize::from(unit.list_bucket - 1);
        let (previous, next) = self.node_links(index);
        let list = &mut self.owner_lists.lists[usize::from(unit.owner)];
        for end in [&mut list.head, &mut list.tail, &mut list.first[bucket]] {
            if *end == index {
                *end = node;
            }
        }
        if previous != NONE {
            let behind = self.node_links(previous).0;
            self.set_node_links(previous, (behind, node));
        }
        if next != NONE {
            let after = self.node_links(next).1;
            self.set_node_links(next, (node, after));
        }
        self.set_node_links(node, (previous, next));
        self.set_node_bucket(node, unit.list_bucket);
        let point = &mut self.owner_lists.points[point_entry(node)];
        (point.queued, point.stand_in) = (true, true);
        self.owner_lists.points_queued += 1;
        self.set_node_links(index, (NONE, NONE));
        self.set_node_bucket(index, UNLISTED);
        let list = &self.owner_lists.lists[usize::from(unit.owner)];
        assert!(list.head != index && list.tail != index, "off the list's ends");
        assert!(list.first[bucket] != index && list.count[bucket] > 0, "its bucket still held");
    }

    /// Hands `visit` every player's list as the save keeps it: per player its length, then
    /// each node from the head with its bucket: a unit's slot, or a path point's node (its
    /// entry from [`POINT_NODE`]) followed by its id.
    pub(crate) fn owner_list_order(&self, visit: &mut dyn FnMut(u32)) {
        assert_eq!(self.owner_lists.pending_count, 0, "saved between ticks");
        for player in 0..PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("small");
            let length = self.owner_lists.lists[usize::from(player)].length;
            visit(length);
            let mut node = self.owner_lists.lists[usize::from(player)].head;
            for _ in 0..length {
                let (_, bucket, id) = self.node_owner_bucket_id(node);
                visit(node);
                visit(u32::from(bucket - 1));
                if node >= POINT_NODE {
                    visit(id);
                }
                node = self.node_links(node).1;
            }
            assert_eq!(node, NONE, "the list ends with its length");
        }
    }

    /// Clears every list, before a load links them again with [`World::list_append`] and
    /// [`World::list_append_point`].
    pub(crate) fn clear_owner_lists(&mut self) {
        self.owner_lists.lists.fill(List::EMPTY);
        self.owner_lists.points.fill(ListedPoint::FREE);
        (self.owner_lists.points_end, self.owner_lists.points_queued) = (0, 0);
        self.owner_lists.pending_count = 0;
        let count = crate::map::index(self.unit_count);
        for unit in &mut self.units[..count] {
            (unit.list_previous, unit.list_next, unit.list_bucket) = (NONE, NONE, UNLISTED);
        }
        assert!(self.owner_lists.lists.iter().all(|l| l.head == NONE));
        assert!(self.owner_lists.lists.iter().all(|l| l.length == 0), "every list empty");
    }

    /// A load puts unit `index` back at the tail of `player`'s list in `bucket`, as the saved
    /// order lists it. Returns false for a unit that cannot be there: another player's, deleted,
    /// or already listed.
    pub(crate) fn list_append(&mut self, player: u8, index: u32, bucket: u32) -> bool {
        let unit = self.units[crate::map::index(index)];
        let bucket = crate::map::index(bucket);
        if unit.owner != player || unit.deleted || unit.list_bucket != UNLISTED || bucket >= BUCKETS
        {
            return false;
        }
        assert!(index < self.unit_count, "a unit of the table");
        let list = &mut self.owner_lists.lists[usize::from(player)];
        let tail = list.tail;
        assert!(tail != index, "not yet at the tail");
        if tail == NONE {
            list.head = index;
        }
        list.tail = index;
        if list.count[bucket] == 0 {
            list.first[bucket] = index;
        }
        list.count[bucket] += 1;
        list.length += 1;
        assert!(list.count[bucket] <= list.length, "a bucket within its list");
        if tail != NONE {
            let behind = self.node_links(tail).0;
            self.set_node_links(tail, (behind, index));
        }
        let unit = &mut self.units[crate::map::index(index)];
        (unit.list_previous, unit.list_next) = (tail, NONE);
        unit.list_bucket = u8::try_from(bucket + 1).expect("a bucket fits a byte");
        assert_ne!(self.units[crate::map::index(index)].list_bucket, UNLISTED);
        true
    }

    /// A free entry of the points table for a path point or projectile of `owner`'s with `id`, in
    /// use but on no list yet. With none left the game stops: one left off its owner's list would
    /// part the game from the original's in silence.
    fn new_point_node(&mut self, owner: u8, id: u32) -> u32 {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let lists = &mut self.owner_lists;
        let entry = lists.points[..POINTS_KEPT_MAX].iter().position(|p| !p.used);
        assert!(
            entry.is_some(),
            "the lists' path points and projectiles are full: {POINTS_KEPT_MAX}, and one of \
             player {owner}'s more"
        );
        let entry = entry.expect("asserted above");
        lists.take_entry(entry, ListedPoint { id, owner, used: true, ..ListedPoint::FREE });
        let node = POINT_NODE + u32::try_from(entry).expect("a bounded table");
        assert_eq!(point_entry(node), entry, "the entry the node names");
        node
    }

    /// A free entry for the stand-in of a unit of `owner`'s that had `id`. With none left the game
    /// stops.
    fn new_stand_in(&mut self, owner: u8, id: u32) -> u32 {
        assert!(usize::from(owner) < PLAYER_COUNT_MAX, "a player slot");
        let lists = &mut self.owner_lists;
        let free = lists.points[POINTS_KEPT_MAX..].iter().position(|p| !p.used);
        let taken = free.unwrap_or(STAND_INS_MAX);
        let entry =
            POINTS_KEPT_MAX + crate::room::place("units a tick replaced", taken, STAND_INS_MAX);
        lists.take_entry(entry, ListedPoint { id, owner, used: true, ..ListedPoint::FREE });
        POINT_NODE + u32::try_from(entry).expect("a bounded table")
    }

    /// A path point of `owner`'s with `id` was made (`CreatePoint_00552947`, whose unit
    /// `AddUnit` lists): it joins `owner`'s list in its id's bucket, at once between ticks and
    /// at the tick's end, among the units, while one runs.
    pub(crate) fn list_point_made(&mut self, owner: u8, id: u32) {
        assert_eq!(id >> 24, u32::from(owner), "an id carries its owner");
        let node = self.new_point_node(owner, id);
        let lists = &mut self.owner_lists;
        if self.added.ticking {
            let waiting = crate::map::index(lists.pending_count);
            let at = crate::room::place("units a tick adds to their lists", waiting, PENDING_MAX);
            lists.pending[at] = node;
            lists.pending_count += 1;
            return;
        }
        self.link_node(owner, node, id & crate::units::SERIAL_MAX);
        assert_ne!(self.node_owner_bucket_id(node).1, UNLISTED, "listed at once");
    }

    /// The path point with `id` was deleted (killed and queued for delete, `FUN_0055fd76`): it
    /// leaves its list at the tick's deletions ([`World::delete_queued_points`]).
    pub(crate) fn list_point_deleted(&mut self, id: u32) {
        assert!(crate::map::index(id >> 24) < PLAYER_COUNT_MAX, "an id carries its owner");
        let lists = &mut self.owner_lists;
        let found = lists.entries().iter().position(|p| p.used && !p.queued && p.id == id);
        if let Some(entry) = found {
            lists.points[entry].queued = true;
            lists.points_queued += 1;
        }
        assert!(crate::map::index(lists.points_queued) <= POINTS_LISTED_MAX, "each once");
    }

    /// The tick's deletions for the path points (`EEPlayer::DeleteQueuedUnits` 0055f947): each
    /// one deleted leaves its list, and its entry is free again.
    pub(crate) fn delete_queued_points(&mut self) {
        // And their tiles' lists with it.
        self.town_lists.points_left();
        if self.owner_lists.points_queued == 0 {
            return;
        }
        for entry in 0..self.owner_lists.entries().len() {
            let point = self.owner_lists.points[entry];
            if !point.used || !point.queued {
                continue;
            }
            let node = POINT_NODE + u32::try_from(entry).expect("a bounded table");
            if point.bucket != UNLISTED {
                self.unlink_node(point.owner, node);
            } else {
                // Made during a flush, it waited for the next: deleted first, it never joins.
                self.drop_pending(node);
            }
            self.owner_lists.points[entry] = ListedPoint::FREE;
        }
        let lists = &mut self.owner_lists;
        lists.points_queued = 0;
        let end = lists.points[..crate::map::index(lists.points_end)].iter().rposition(|p| p.used);
        lists.points_end = end.map_or(0, |last| u32::try_from(last + 1).expect("bounded"));
        assert!(lists.entries().iter().all(|p| !p.queued), "every deleted one gone");
    }

    /// Takes `node` out of the nodes waiting for the tick's end, keeping the others' order.
    fn drop_pending(&mut self, node: u32) {
        let lists = &mut self.owner_lists;
        let count = crate::map::index(lists.pending_count);
        let Some(at) = lists.pending[..count].iter().position(|n| *n == node) else { return };
        lists.pending.copy_within(at + 1..count, at);
        lists.pending_count -= 1;
        let left = crate::map::index(lists.pending_count);
        assert!(!lists.pending[..left].contains(&node), "each node waits once");
        assert_eq!(left + 1, count, "one node taken out");
    }

    /// How many of `player`'s path points are on its list or waiting to join it; the stand-ins
    /// of units replaced this tick are not among them, the units themselves being counted.
    pub(crate) fn listed_point_count(&self, player: u8) -> u32 {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let points = self.owner_lists.entries().iter();
        let points = points.filter(|p| p.used && !p.stand_in && p.owner == player);
        let count = u32::try_from(points.count()).expect("a bounded table");
        assert!(crate::map::index(count) <= POINTS_LISTED_MAX, "a bounded table");
        count
    }

    /// A load puts the path point of `node`, with `id`, back at the tail of `player`'s list in
    /// `bucket`, as the saved order lists it, in the entry it had. Returns false when it cannot
    /// be there: an id of another player's, a bucket or entry out of range, or an entry taken.
    pub(crate) fn list_append_point(
        &mut self,
        player: u8,
        node: u32,
        (id, bucket): (u32, u32),
    ) -> bool {
        let bucket = crate::map::index(bucket);
        let entry = crate::map::index(node.wrapping_sub(POINT_NODE));
        if id >> 24 != u32::from(player) || bucket >= BUCKETS || node < POINT_NODE {
            return false;
        }
        if entry >= POINTS_LISTED_MAX || self.owner_lists.points[entry].used {
            return false;
        }
        let point = ListedPoint { id, owner: player, used: true, ..ListedPoint::FREE };
        self.owner_lists.take_entry(entry, point);
        let list = &mut self.owner_lists.lists[usize::from(player)];
        let tail = list.tail;
        if tail == NONE {
            list.head = node;
        }
        list.tail = node;
        if list.count[bucket] == 0 {
            list.first[bucket] = node;
        }
        list.count[bucket] += 1;
        list.length += 1;
        assert!(list.count[bucket] <= list.length, "a bucket within its list");
        if tail != NONE {
            let behind = self.node_links(tail).0;
            self.set_node_links(tail, (behind, node));
        }
        self.set_node_links(node, (tail, NONE));
        self.set_node_bucket(node, u8::try_from(bucket + 1).expect("a bucket fits a byte"));
        assert_eq!(self.owner_lists.lists[usize::from(player)].tail, node, "at the tail");
        true
    }

    /// Whether every list holds what a load must give back: each living or undeleted unit on
    /// its owner's list once, each path point in use on its owner's, each bucket's nodes
    /// together behind its first.
    pub(crate) fn owner_lists_hold(&self) -> bool {
        let listed = self.units().iter().filter(|u| u.list_bucket != UNLISTED).count();
        let undeleted = self.units().iter().filter(|u| !u.deleted).count();
        let points = self.owner_lists.entries().iter().filter(|p| p.used).count();
        let points_listed = self.owner_lists.entries().iter().filter(|p| p.bucket != UNLISTED);
        let mut length = 0usize;
        for (player, list) in (0u8..).zip(&self.owner_lists.lists) {
            let mut last = [NONE; BUCKETS];
            let mut node = list.head;
            for _ in 0..list.length {
                let (owner, bucket, _) = self.node_owner_bucket_id(node);
                if owner != player || bucket == UNLISTED {
                    return false;
                }
                let bucket = usize::from(bucket - 1);
                let (previous, next) = self.node_links(node);
                let together = if last[bucket] == NONE {
                    list.first[bucket] == node
                } else {
                    previous == last[bucket]
                };
                if !together {
                    return false;
                }
                last[bucket] = node;
                length += 1;
                node = next;
            }
            if node != NONE {
                return false;
            }
        }
        assert!(listed <= crate::map::index(self.unit_count), "each slot once at most");
        assert!(points <= POINTS_LISTED_MAX, "a bounded table");
        listed == undeleted && points_listed.count() == points && length == listed + points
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
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Ids go to buckets by their low seven bits (`FUN_0055fb66`): units 0, 1 and 128 of a
    /// player put 128 right behind 0, its bucket's first, ahead of 1 at the tail; a unit taken
    /// out (0055f947) that was its bucket's first leaves the next of its bucket first, so 256
    /// goes behind 128; and a bucket emptied and filled again goes to the tail.
    #[test]
    fn a_bucket_keeps_its_units_together() {
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(1);
        let spawn = |world: &mut crate::world::World<'_>, serial: u32| {
            let id = 1 << 24 | serial;
            world.spawn_with_id(1, 1, (16.5, 16.5), None, id).unwrap();
            world.index_of(id).unwrap()
        };
        let first = spawn(&mut world, 0);
        let second = spawn(&mut world, 1);
        let third = spawn(&mut world, 128);
        let order = |world: &crate::world::World<'_>| world.owner_list(1).collect::<Vec<_>>();
        assert_eq!(order(&world), [first, third, second], "behind its bucket's first");
        world.list_remove(first);
        let fourth = spawn(&mut world, 256);
        assert_eq!(order(&world), [third, fourth, second], "the next one first now");
        world.list_remove(second);
        let fifth = spawn(&mut world, 129);
        assert_eq!(order(&world), [third, fourth, fifth], "an emptied bucket at the tail");
        world.list_remove(third);
        world.list_remove(fourth);
        world.list_remove(fifth);
        assert_eq!(order(&world).len(), 0, "an empty list");
        let sixth = spawn(&mut world, 2);
        assert_eq!(order(&world), [sixth], "a list begun again");
        assert!(world.owner_list(0).next().is_none(), "the world's own list is apart");
    }

    /// A path point is listed as its PathPoint unit would be (`AddUnit` 005549d1 →
    /// `FUN_0055fb66`): point 1 holds bucket 1, so the unit with serial 129 goes right behind
    /// it rather than at the tail; walks pass the point by, and the player's count includes it.
    /// Deleted, it leaves at the tick's deletions (0055f947) and the unit behind it becomes the
    /// bucket's first, so serial 257 goes behind that unit. A save keeps the point in its place.
    #[test]
    fn path_points_hold_their_buckets() {
        let mut fixture = Fixture::sized(16);
        let mut world = fixture.world(1);
        let spawn = |world: &mut crate::world::World<'_>, serial: u32| {
            let id = 1 << 24 | serial;
            world.spawn_with_id(1, 1, (16.5, 16.5), None, id).unwrap();
            world.index_of(id).unwrap()
        };
        let first = spawn(&mut world, 0);
        world.list_point_made(1, 1 << 24 | 1);
        let second = spawn(&mut world, 2);
        let third = spawn(&mut world, 129);
        let order = |world: &crate::world::World<'_>| world.owner_list(1).collect::<Vec<_>>();
        assert_eq!(order(&world), [first, third, second], "behind the point");
        let after = [first, third, second].map(|index| world.owner_list_after(index));
        assert_eq!(after, [Some(third), Some(second), None], "the next unit, past the point");
        assert_eq!(world.player_unit_count(1), 4, "the point counted");
        assert!(world.owner_lists_hold());
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = Fixture::sized(16);
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        let mut saved = Vec::new();
        world.owner_list_order(&mut |word| saved.push(word));
        let mut restored = Vec::new();
        loaded.owner_list_order(&mut |word| restored.push(word));
        assert_eq!(restored, saved, "the point kept its place");
        world.list_point_deleted(1 << 24 | 1);
        assert_eq!(order(&world), [first, third, second], "still listed until the deletions");
        world.delete_queued_points();
        let fourth = spawn(&mut world, 257);
        assert_eq!(order(&world), [first, third, fourth, second], "behind the new first");
        assert_eq!(world.player_unit_count(1), 4, "the point gone");
        assert!(world.owner_lists_hold());
    }

    /// A unit made while a tick runs joins its list at the tick's end, players in index
    /// order (`RTSPlayer::AddPendingUnits` 0055f8bb); one made between ticks joins at once.
    #[test]
    fn units_made_in_a_tick_join_at_its_end() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let before = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        assert_eq!(world.owner_list(1).count(), 1, "at once between ticks");
        world.added.ticking = true;
        let made = world.spawn(1, 1, 17.5, 16.5, None).unwrap();
        assert_eq!(world.owner_list(1).count(), 1, "waiting for the tick's end");
        world.list_pending();
        world.added.ticking = false;
        let order = world.owner_list(1).map(|s| world.units()[s as usize].id).collect::<Vec<_>>();
        assert_eq!(order, [before, made]);
        assert!(world.owner_lists_hold());
    }

    /// What a check within a tick finds: on the list (`+0x450`), a unit made in the tick only
    /// from its end (0055f8bb) and a dead one until it is deleted (0055f947); told of by the
    /// managers, neither (0046e0b9, 0046e246).
    #[test]
    fn checks_in_a_tick_find_the_list_as_it_began() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let dying = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        let living = world.spawn(1, 1, 18.5, 16.5, None).unwrap();
        world.added.ticking = true;
        let made = world.spawn(1, 1, 20.5, 16.5, None).unwrap();
        let fallen = world.index_of(dying).unwrap();
        world.unit_mut(fallen).hit_points = 0;
        world.kill(fallen);
        let listed = |world: &crate::world::World<'_>| {
            world.listed_units(1).map(|u| u.id).collect::<Vec<_>>()
        };
        let gained = |world: &crate::world::World<'_>| {
            world.gained_units(1).map(|u| u.id).collect::<Vec<_>>()
        };
        assert_eq!(listed(&world), [dying, living], "the dead, not the new");
        assert_eq!(gained(&world), [living], "neither");
        world.list_pending();
        world.added.ticking = false;
        assert_eq!(listed(&world), [dying, living, made], "joined at the tick's end");
        assert_eq!(gained(&world), [living, made], "and told of");
        let slot = world.index_of(living).unwrap();
        world.list_remove(slot);
        world.unit_mut(slot).deleted = true;
        assert_eq!(listed(&world), [dying, made], "a deleted unit is off it");
    }

    /// A unit made between ticks is counted in its kind's row at once; one made in a tick only
    /// at the tick's end, with its listing (`AddPendingUnits` 0055f8bb running `AddUnit`).
    #[test]
    fn a_unit_made_in_a_tick_is_counted_at_its_end() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[1].maximum_velocity = 1.0;
        let mut world = fixture.world(1);
        let movers = |world: &crate::world::World<'_>| {
            world.player(1).unwrap().statistics.last(crate::statistics::MOVERS)
        };
        let start = movers(&world);
        world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        assert_eq!(movers(&world), start + 1, "at once between ticks");
        world.added.ticking = true;
        world.spawn(1, 1, 17.5, 16.5, None).unwrap();
        assert_eq!(movers(&world), start + 1, "waiting for the tick's end");
        world.list_pending();
        world.added.ticking = false;
        assert_eq!(movers(&world), start + 2, "counted with its listing");
    }

    /// Seeded adds and removals over three players with serials that collide in buckets,
    /// against a plain-vector model of `FUN_0055fb66` and 0055f947: an add goes to the tail
    /// when its bucket is empty and else right behind the earliest unit of its bucket, a removal
    /// takes the unit out. Every list matches the model, walked forward and back, each bucket's
    /// units stay together, and a save and load gives the same lists.
    #[test]
    fn seeded_lists_match_a_model_and_survive_a_save() {
        for seed in 0..8u64 {
            let mut rng = crate::seeded::Seeded::new(seed + 300);
            let (mut fixture, mut second) = (Fixture::sized(16), Fixture::sized(16));
            fixture.players = 3;
            second.players = 3;
            let mut world = fixture.world(1);
            // Per player: the model's list of (slot, bucket), and the serials in use.
            let removals = seed % 2 == 0;
            let mut model: [Vec<(u32, u32)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            let mut used: Vec<(u8, u32)> = Vec::new();
            for step in 0..90 {
                let player = u8::try_from(rng.below(3)).unwrap();
                if !removals || rng.below(3) != 0 || model[usize::from(player)].is_empty() {
                    let serial = rng.below(6) * 128 + rng.below(4);
                    if used.contains(&(player, serial)) {
                        continue;
                    }
                    used.push((player, serial));
                    let id = u32::from(player) << 24 | serial;
                    if world.spawn_with_id(player, 1, (16.5, 16.5), None, id).is_err() {
                        continue;
                    }
                    let slot = world.index_of(id).unwrap();
                    let list = &mut model[usize::from(player)];
                    let bucket = serial & 0x7f;
                    match list.iter().position(|(_, b)| *b == bucket) {
                        Some(at) => list.insert(at + 1, (slot, bucket)),
                        None => list.push((slot, bucket)),
                    }
                } else {
                    let list = &mut model[usize::from(player)];
                    let (slot, _) = list.remove(rng.below(list.len() as u32) as usize);
                    world.list_remove(slot);
                    assert_eq!(world.units()[slot as usize].list_bucket, 0, "off any list");
                    world.units[slot as usize].deleted = true;
                }
                for p in 0..3u8 {
                    let walked = world.owner_list(p).collect::<Vec<_>>();
                    let slots = model[usize::from(p)].iter().map(|(s, _)| *s).collect::<Vec<_>>();
                    assert_eq!(walked, slots, "seed {seed} step {step} player {p}");
                    let mut back = Vec::new();
                    let mut at = walked.last().copied();
                    while let Some(slot) = at {
                        back.push(slot);
                        let previous = world.units()[slot as usize].list_previous;
                        at = (previous != crate::lookup::NONE).then_some(previous);
                    }
                    back.reverse();
                    assert_eq!(back, walked, "the links agree both ways");
                }
                assert!(world.owner_lists_hold(), "seed {seed} step {step}");
            }
            if removals {
                continue;
            }
            let mut order = Vec::new();
            world.owner_list_order(&mut |word| order.push(word));
            let mut bytes = std::vec![0u8; 1 << 20];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut loaded = second.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            let mut again = Vec::new();
            loaded.owner_list_order(&mut |word| again.push(word));
            assert_eq!(again, order, "seed {seed}: the lists come back as saved");
        }
    }

    /// A unit handed to another owner (`World::set_owner`, here outside a tick) leaves its list
    /// and joins the new owner's in the bucket of the serial given, behind that bucket's first.
    #[test]
    fn a_handed_over_unit_joins_the_new_owners_bucket() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mut spawn = |owner: u8, serial: u32| {
            let id = u32::from(owner) << 24 | serial;
            world.spawn_with_id(owner, 1, (16.5, 16.5), None, id).unwrap();
            world.index_of(id).unwrap()
        };
        let mine = spawn(1, 5);
        let theirs = spawn(2, 7);
        let other = spawn(2, 7 + 128);
        world.list_remove(mine);
        world.units[mine as usize].owner = 2;
        world.list_add(mine, 7 + 256);
        assert_eq!(world.owner_list(1).count(), 0, "gone from the old list");
        assert_eq!(world.owner_list(2).collect::<Vec<_>>(), [theirs, mine, other]);
        assert!(world.owner_lists_hold());
    }
}
