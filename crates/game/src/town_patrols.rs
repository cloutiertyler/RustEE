//! A town's patrol points kept up in play (`notes/actions.md` 5.4): a building its owner gains
//! outside a load with the joins on (`EEPlayer::OnUnitGained` 00555ce7, the loading flag
//! `DAT_00918e98` down and `DAT_00918e94`'s fourth byte up) joins its towns
//! (`AddBuildingToTowns_00554f11`, `crate::town_list`), and the town that takes it syncs its
//! patrol group to its hull (`EETown::BuildPatrolGroup_004a6817` →
//! `EEPPatrolGroup::SyncToTiles_00552c98`); a building lost resyncs the towns that held it
//! (`EETown::RemoveHullTile` 004a7111) **[sure for the steps]**:
//!
//! - **Merged towns** lose their points: each is erased from its group, killed `(1, 0, 0)` and
//!   queued for delete (`FUN_0055fd76`). The player's units whose head goal patrols
//!   such a group patrol the keeper's; every other goal on it keeps it, with no point left
//!   ([`World::patrols_join_keeper`]).
//! - **A sync** first kills and queues for delete each point whose tile is no vertex, then gives
//!   each vertex with no point one (`AddPoint_00552616` → `CreatePoint_00552947`, three draws,
//!   `World::make_town_point`) in the hull's order, with its owner's next id; then the points
//!   are put in that order and the loop closed.
//!
//! **A point killed in the flush that made it stays in the checksum for good** **[sure]**. At a
//! tick's end (00545c8f) the world places the units queued so far
//! (`RTSWorld::FlushQueuedPlacements` 0053b8ac) before each player adds its new units and then
//! deletes its queued ones. When two buildings of one flush join a town in turn, the second can
//! drop a point the first made: the point leaves its player's list (`DeleteQueuedUnits` 0055f947)
//! while it still waits in the world's queue, whose reference keeps it, and the next flush lists
//! it on the world's list with no test that it is still valid (`RelistUnitsAfterRestore_005313d6`).
//! Nothing takes it off again, so its term, no hit points and its tile, stays
//! (`Patrols::retired_term`), and so does its place on its tile's list, where whoever walks the
//! list still meets it (`World::apart_on`). A granary's farms do it, eight added at once: in live game 001 five
//! of the nine points they made. It counts from that next flush, not from the one that dropped
//! it: a replant order flushes itself, so the end of its own tick lists what it dropped, but a
//! gate's five parts, added at a tick's end ([`World::build_gate`]), leave theirs waiting a whole
//! tick (live game n2, tick 7904). Until then the table keeps it (`TownPoint::dropped`).
//!
//! The port keeps the towns' points in `crate::start`'s table, a group's points being its
//! owner's points on its town's tiles, where its hull's vertices lie. A deleted point leaves the
//! table at once, where the original's leaves its player's list at the tick's end: the
//! checksum is taken after both. Its place on its tile's list it keeps until that end in both
//! (`TownLists::leaving_points`; `DeleteQueuedUnits` 0055f947), for what turns later in the tick
//! counts it there. The port's patrol goals hold a copy of a town's group
//! (`crate::patrol`); each sync carries the copies to the group as it stands
//! ([`World::follow_town_group`]), as the original's goals hold the group itself.

use crate::behavior::Target;
use crate::patrol::{GROUPS_MAX, Group, LostPoint, Point, nearest};
use crate::start::{TOWN_POINTS_MAX, TownPoint};
use crate::town_list::VERTICES_MAX;
use crate::world::World;

/// The slots of the port's copies of the groups of the towns merged into another
/// ([`World::empty_merged_group`]).
pub(crate) type Merged = [bool; GROUPS_MAX];

impl World<'_> {
    /// `OnUnitGained`'s town add for the building at `index`, just gained by its owner. Returns
    /// how many patrol points its towns made.
    pub(crate) fn town_gained(&mut self, index: u32) -> u32 {
        if self.recording.loading || !self.towns_on() {
            return 0;
        }
        let before = self.town_lists.made;
        let took = self.add_building_to_towns(index);
        let made = self.town_lists.made.wrapping_sub(before);
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        assert!(took || made == 0, "points only for a town that took it");
        made
    }

    /// Whether one of `player`'s town points stands on `tile`.
    #[cfg(test)]
    pub(crate) fn town_point_on(&self, player: u8, tile: (i32, i32)) -> bool {
        self.town_group_on(player, &[tile]).is_some()
    }

    /// The group of `player`'s first town point met on `vertices`, each tile's newest first
    /// (`FUN_004a6cb4`: a PathPoint of the town's owner there, with a group). The points of the
    /// player's own patrols are [`World::town_group_met`]'s.
    pub(crate) fn town_group_on(&self, player: u8, vertices: &[(i32, i32)]) -> Option<u32> {
        let on = |tile: (i32, i32)| {
            let here = |p: &&TownPoint| {
                p.owner == player && !p.stray && p.group != 0 && tile_i32(p.tile) == tile
            };
            self.town_points().iter().filter(here).max_by_key(|p| p.listed).map(|p| p.group)
        };
        let group = vertices.iter().find_map(|tile| on(*tile));
        assert!(group != Some(0), "a group has an id");
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        group
    }

    /// The group a town of `player`'s without one finds on its hull's `vertices`
    /// (`FUN_004a6cb4`): that of the first PathPoint met there, each tile's newest first. The
    /// original asks only for the class, the owner and a group, so a point of a patrol the player
    /// ordered counts as a town's does: its group becomes the town's, named `id` if so, and the
    /// town's next sync drops its points off the hull. None when no point stands there. With no
    /// room in the towns' table for the group's points the game stops **[port]**.
    // ORIGINAL BUG: a town takes over a patrol its player laid through a corner of its hull.
    pub(crate) fn town_group_met(
        &mut self,
        player: u8,
        vertices: &[(i32, i32)],
        id: u32,
    ) -> Option<u32> {
        assert!(id != 0, "a town has an id");
        for tile in vertices.iter().copied() {
            let town = |p: &&TownPoint| {
                p.owner == player && !p.stray && p.group != 0 && tile_i32(p.tile) == tile
            };
            let towns = self.town_points().iter().filter(town).map(|p| p.listed).max();
            let own = self.own_patrol_on(player, tile);
            match (towns, own) {
                (None, None) => {}
                (Some(newest), Some((listed, slot))) if listed > newest => {
                    self.town_takes_patrol(slot, id);
                    return Some(id);
                }
                (None, Some((_, slot))) => {
                    self.town_takes_patrol(slot, id);
                    return Some(id);
                }
                (Some(_), _) => return self.town_group_on(player, &[tile]),
            }
        }
        None
    }

    /// The newest point on `tile` of a patrol `player` ordered: when it was listed there, and
    /// its group's slot.
    fn own_patrol_on(&self, player: u8, tile: (i32, i32)) -> Option<(u32, u8)> {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let own = |g: &Group| !g.town && g.owner == player;
        let groups = self.patrols.live().filter(|(_, group, _)| own(group));
        let points = groups.flat_map(|(slot, _, points)| {
            let on = points.iter().filter(|point| tile_i32(point.tile) == tile);
            on.map(move |point| (point.listed, slot))
        });
        let newest = points.max();
        assert!(newest.is_none_or(|(_, slot)| usize::from(slot) < GROUPS_MAX), "a slot");
        newest
    }

    /// The patrol a player ordered in `slot` becomes the group `id` of a town of its
    /// (`town+0x6c`): its points, which the port keeps in the group, join the towns' table with
    /// their ids, heights and places. The goals on it stay on it.
    fn town_takes_patrol(&mut self, slot: u8, id: u32) {
        let group = self.patrols[usize::from(slot)];
        assert!(group.live && !group.town, "a patrol of the player's");
        let count = usize::from(self.patrols.town.count);
        let taken = usize::from(group.count);
        assert!(
            count + taken <= TOWN_POINTS_MAX,
            "the towns' points are full: {count} of {TOWN_POINTS_MAX}, and {taken} of a patrol's"
        );
        for at in 0..taken {
            let point = self.patrols.points(slot)[at];
            let tile = point.tile;
            // Found before the point joins the table, so no two on a tile take one place.
            let list_place = self.patrol_point_place(tile);
            self.patrols.town.points[count + at] = TownPoint {
                owner: group.owner,
                tile,
                id: point.id,
                killed: point.killed,
                height: point.height,
                listed: point.listed,
                list_place,
                group: id,
                // As its unit was made (`CreatePoint_00552947`): it never updates since.
                animation: point.idle.animation,
                carried_milliseconds: point.idle.hold,
                ..TownPoint::NONE
            };
            self.patrols.town.count += 1;
        }
        let group = &mut self.patrols[usize::from(slot)];
        (group.town, group.town_group) = (true, id);
        for point in self.patrols.points_mut(slot) {
            point.idle = Point::FREE.idle;
        }
        assert!(self.town_points().len() == count + taken, "every point");
    }

    /// Whether `player`'s town group `group` has a point on `tile`.
    fn group_point_on(&self, player: u8, group: u32, tile: (i32, i32)) -> bool {
        assert!(group != 0, "a group has an id");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        self.town_points().iter().any(|p| in_group(p, player, group) && tile_i32(p.tile) == tile)
    }

    /// Deletes every point of `player`'s town group `group`.
    pub(crate) fn delete_group_points(&mut self, player: u8, group: u32) {
        self.delete_town_points(player, group, &[]);
        assert!(!self.town_points().iter().any(|p| in_group(p, player, group)), "none left");
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
    }

    /// Syncs `player`'s town group `group` to `vertices`, in the hull's order
    /// (`SyncToTiles_00552c98`). It walks the group's own points (`+0xc`), so another town's
    /// point stays, though it stands on a tile this town holds too, as one merged in can.
    /// Returns how many points were made.
    pub(crate) fn sync_town_points(
        &mut self,
        player: u8,
        group: u32,
        vertices: &[(i32, i32)],
    ) -> u32 {
        self.delete_town_points(player, group, vertices);
        let mut made = 0u32;
        for vertex in vertices.iter().copied() {
            if !self.group_point_on(player, group, vertex) {
                let before = self.town_points().len();
                self.make_town_point(player, vertex);
                if self.town_points().len() > before {
                    self.patrols.town.points[before].group = group;
                    // Before the start no drain runs: the points wait for their ids
                    // (`World::reserve_town_point_serials`).
                    if self.towns_on() {
                        let id = self.take_id(player);
                        self.patrols.town.points[before].id = id;
                    }
                }
                made += 1;
            }
        }
        self.town_lists.made = self.town_lists.made.wrapping_add(made);
        assert!(crate::map::index(made) <= vertices.len(), "a point a vertex at most");
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        made
    }

    /// Every point of `player`'s town group `from`, whose town merges into another, is deleted
    /// (`AddBuildingToTowns_00554f11`, 0055524d to 00555287), and the goals on it keep it so.
    /// Marks the slots of the port's copies of it in `merged` and returns how many there are.
    pub(crate) fn empty_merged_group(&mut self, player: u8, from: u32, merged: &mut Merged) -> u32 {
        self.delete_group_points(player, from);
        let mut copies = 0u32;
        for (slot, merged) in (0u8..).zip(merged) {
            let old = self.patrols[usize::from(slot)];
            if !(old.live && old.town && old.owner == player && old.town_group == from) {
                continue;
            }
            *merged = true;
            copies += 1;
            // A group another merge emptied has no point to lose.
            if old.count > 0 {
                self.replace_town_group(slot, Group::of_town(player, from, 0), &[]);
            }
        }
        assert!(from != 0, "a group has an id");
        assert!(self.town_points().len() <= TOWN_POINTS_MAX, "a bounded table");
        copies
    }

    /// Town `keeper` of `player` has taken the building that merged the towns of the groups
    /// `merged` into it: each of the player's units whose head goal (`+0x1f0`) patrols one of
    /// them patrols the keeper's group from then on, its point as it was (005552fa to 0055538a,
    /// `AssignCountedReferenceAt20_0055d8e5`). No other goal is looked at. So a patrol that
    /// waits behind an attack or behind waypoints, or whose unit has another owner, stays on its
    /// group with no point left, and its unit goes Idle when it comes back to it.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    pub(crate) fn patrols_join_keeper(&mut self, player: u8, keeper: u32, merged: &Merged) {
        assert!(merged.contains(&true), "called with groups");
        let mut points = [Point::FREE; VERTICES_MAX];
        let Some(group) = self.town_group_now(player, keeper, &mut points) else { return };
        let points = &points[..usize::from(group.count)];
        let Some(slot) = self.town_group_slot(group, points) else { return };
        let group = self.patrols[usize::from(slot)];
        for index in 0..self.unit_count {
            let unit = &mut self.units[crate::map::index(index)];
            if !unit.alive || unit.owner != player || unit.chain.head(&unit.goal).is_some() {
                continue;
            }
            let Target::Patrol { group: on, forward, lost: Some(held), unset, .. } =
                unit.goal.target
            else {
                continue;
            };
            if on != slot && merged[usize::from(on)] {
                // Its point is deleted, whatever now stands on the tile (`IndexOfPoint` 005527ca).
                let to = (held.tile.0.into(), held.tile.1.into());
                let point = nearest(self.patrols.points(slot), to);
                unit.goal.target =
                    Target::Patrol { group: slot, point, forward, lost: Some(held), unset };
            }
        }
        assert!(group.count > 0, "the keeper's group has points");
        assert!(group.town, "a town's group");
    }

    /// The group of town point `point` (`+0x1c4`) as the town that holds it has it now, its
    /// points in `out` ([`World::town_group_now`]).
    pub(crate) fn town_group_of_point(
        &self,
        point: &TownPoint,
        out: &mut [Point; VERTICES_MAX],
    ) -> Option<Group> {
        if point.stray || point.group == 0 {
            return None;
        }
        let towns = self.town_list(point.owner).towns();
        let town = towns.iter().find(|t| t.group == point.group)?;
        let group = self.town_group_now(point.owner, town.id, out);
        assert!(group.is_none_or(|g| g.town_group == point.group), "the point's own group");
        assert!(town.id != 0, "a town has an id");
        group
    }

    /// Gives a save of before version 333 its groups' ids: a grouped town's is its own, already
    /// read so ([`crate::town_list`]); a point belongs to the town with it on its hull, else to
    /// the first with it among its tiles, as the port took them then; and a patrol's copy, with
    /// the points an order added to it, is the group of its first point.
    pub(crate) fn name_older_groups(&mut self) {
        let count = usize::from(self.patrols.town.count);
        for at in 0..count {
            let point = self.patrols.town.points[at];
            if !point.stray {
                self.patrols.town.points[at].group =
                    self.town_list(point.owner).group_with(tile_i32(point.tile));
            }
        }
        for slot in 0..u8::try_from(GROUPS_MAX).expect("GROUPS_MAX fits a byte") {
            let copy = self.patrols[usize::from(slot)];
            if !copy.live || !copy.town || copy.count == 0 {
                continue;
            }
            let crate::patrol::Patrols { table, town, .. } = &mut self.patrols;
            let (held, points) = (table.points(slot), &mut town.points[..count]);
            let first = points.iter().find(|p| p.id == held[0].id && p.owner == copy.owner);
            let group = first.map_or(0, |p| p.group);
            for point in points.iter_mut().filter(|p| p.group == 0 && !p.stray) {
                if held.iter().any(|h| h.id == point.id) && point.owner == copy.owner {
                    point.group = group;
                }
            }
            table[usize::from(slot)].town_group = group;
        }
        assert!(count <= TOWN_POINTS_MAX, "a bounded table");
        assert!(self.town_points().iter().all(|p| !p.stray || p.group == 0), "strays have none");
    }

    /// Town `id` of `player`'s patrol group as it stands (`town+0x6c`), its points in `out`: one
    /// on each vertex of its kept hull, in the hull's order, each the owner's town point there,
    /// closed into a loop. `None` when its hull has no vertex, or a vertex with no point.
    pub(crate) fn town_group_now(
        &self,
        player: u8,
        id: u32,
        out: &mut [Point; VERTICES_MAX],
    ) -> Option<Group> {
        let mut vertices = [(0i32, 0i32); VERTICES_MAX];
        let towns = self.town_list(player);
        let town_group = towns.at(id).map_or(0, |t| towns.towns()[t].group);
        let count = towns.vertices_into(id, &mut vertices);
        if town_group == 0 || count == 0 {
            return None;
        }
        for (place, vertex) in out.iter_mut().zip(&vertices[..count]) {
            let on =
                |p: &&TownPoint| in_group(p, player, town_group) && tile_i32(p.tile) == *vertex;
            let TownPoint { tile, id, height, listed, killed, .. } =
                *self.town_points().iter().find(on)?;
            *place = Point { tile, id, height, listed, killed, ..Point::FREE };
        }
        // The world (slot 0) keeps towns too: `OnUnitGained` (00555ce7) adds any player's
        // building in play, and `AddBuildingToTowns_00554f11` tests no owner.
        let count = u16::try_from(count).expect("at most VERTICES_MAX");
        let group = Group::of_town(player, town_group, count);
        assert!(group.count > 0, "a point a vertex");
        Some(group)
    }

    /// The port's copies of one town's group follow it as the original's goals hold the group
    /// itself (`EEUGPatrol+0x20`): every live copy of `group` becomes as it is now, with
    /// `points`, and each patrol goal on it keeps its point where the group still has one on its
    /// tile, else takes the group's point nearest that tile (`IndexOfPoint` 005527ca →
    /// `FUN_005526e3`). Returns how many copies followed.
    pub(crate) fn follow_town_group(&mut self, group: Group, points: &[Point]) -> u32 {
        assert!(group.live && group.town, "a town's live group");
        assert!(group.town_group != 0, "which has an id");
        let mut followed = 0u32;
        for slot in 0..u8::try_from(GROUPS_MAX).expect("GROUPS_MAX fits a byte") {
            let old = self.patrols[usize::from(slot)];
            let same = old.owner == group.owner && old.town_group == group.town_group;
            let changed = old != group || self.patrols.points(slot) != points;
            if old.live && old.town && same && changed {
                self.replace_town_group(slot, group, points);
                followed += 1;
            }
        }
        followed
    }

    /// The town's group in slot `slot` becomes `group` with `points`. Every patrol goal on it
    /// keeps the point its group still has on its tile. A goal whose point is gone still leads
    /// there (`Target::Patrol`'s `lost`), however often the town is synced again, and looks for
    /// the nearest only when it asks for the next point.
    fn replace_town_group(&mut self, slot: u8, group: Group, points: &[Point]) {
        let old = self.patrols[usize::from(slot)];
        assert!(old.live && old.town_group == group.town_group, "one group, then and now");
        for index in 0..self.unit_count {
            let at = crate::map::index(index);
            if !self.units[at].alive {
                continue;
            }
            self.units[at].goal.target = self.repointed(self.units[at].goal.target, slot, points);
            let order = self.units[at].chain.order.target;
            self.units[at].chain.order.target = self.repointed(order, slot, points);
            for goal in 0..self.goals_queued(&self.units[at]).len() {
                let target = self.goals_queued(&self.units[at])[goal].target;
                let target = self.repointed(target, slot, points);
                self.goals_queued_mut(index)[goal].target = target;
            }
        }
        self.patrols.put(slot, group, points);
        assert!(self.patrols[usize::from(slot)].live, "a goal's group is live");
    }

    /// `target` once the group in slot `slot`, which still holds its old points, has `points`
    /// ([`World::replace_town_group`]).
    fn repointed(&self, target: Target, slot: u8, points: &[Point]) -> Target {
        let Target::Patrol { group, point, forward, lost, unset } = target else { return target };
        if group != slot {
            return target;
        }
        // A group that has lost every point leaves its goals the one each lost.
        let held = lost.unwrap_or_else(|| {
            let old = self.patrols.points(slot)[usize::from(point)];
            LostPoint { tile: old.tile, height: old.height }
        });
        // `IndexOfPoint` (005527ca) looks for the point itself first, the nearest standing in
        // only for one the group has lost: a neighbour one tile lower measures as near as the
        // point's own tile ([`nearest`]). One made anew on its tile, at another height, is
        // another point.
        let own = |p: &Point| p.tile == held.tile && p.height == held.height;
        let kept = points.iter().position(own);
        let kept = kept.map(|at| u16::try_from(at).expect("under POINTS_MAX"));
        let to = (u32::from(held.tile.0), u32::from(held.tile.1));
        // A group with no point left has no nearest one.
        let nearest = || if points.is_empty() { 0 } else { nearest(points, to) };
        let point = kept.unwrap_or_else(nearest);
        assert!(points.is_empty() || usize::from(point) < points.len(), "a point of the group");
        Target::Patrol { group, point, forward, lost: kept.is_none().then_some(held), unset }
    }

    /// Deletes the points of `player`'s town group `group` that are not on `keep`; the table
    /// keeps the others in order.
    fn delete_town_points(&mut self, player: u8, group: u32, keep: &[(i32, i32)]) {
        assert!(group != 0, "a group has an id");
        let count = usize::from(self.patrols.town.count);
        let mut kept = 0usize;
        for at in 0..count {
            let point = self.patrols.town.points[at];
            let tile = tile_i32(point.tile);
            let gone = in_group(&point, player, group) && !keep.contains(&tile);
            if gone {
                // Killed and queued for delete (`FUN_0055fd76`): it leaves its owner's list at
                // the tick's deletions (`crate::owner_lists`).
                self.list_point_deleted(point.id);
                // Made since the flush's placements, it waits for the next's, which list it.
                let placed = self.town_lists.flush_serials[usize::from(player)];
                if point.id != 0 && point.id & crate::units::SERIAL_MAX >= placed {
                    self.patrols.town.points[kept] =
                        TownPoint { killed: true, waiting: true, stray: true, ..point };
                    kept += 1;
                } else {
                    if !point.waiting {
                        self.town_lists.point_leaves(TownPoint { killed: true, ..point });
                    }
                    self.listed_point_gone(point.list_place);
                }
            } else {
                self.patrols.town.points[kept] = point;
                kept += 1;
            }
        }
        // Nothing is left past the count, as a load leaves the table.
        self.patrols.town.points[kept..count].fill(TownPoint::default());
        self.patrols.town.count = u16::try_from(kept).expect("at most the count");
        assert!(kept <= count, "points only go");
        assert!(count <= TOWN_POINTS_MAX, "a bounded table");
    }
}

/// Whether `point` belongs to `player`'s town group `group`.
fn in_group(point: &TownPoint, player: u8, group: u32) -> bool {
    point.owner == player && !point.stray && point.group == group
}

/// A point's tile as the towns' tiles are kept.
fn tile_i32(tile: (u16, u16)) -> (i32, i32) {
    let wide = (i32::from(tile.0), i32::from(tile.1));
    assert!(wide.0 >= 0 && wide.1 >= 0, "a tile of the map");
    assert!(wide.0 <= i32::from(u16::MAX) && wide.1 <= i32::from(u16::MAX), "widened only");
    wide
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::patrol::{Group, Point, nearest};
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// Town `id` of `player`'s group as it stands, with its points.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    fn now(world: &World<'_>, player: u8, id: u32) -> (Group, std::vec::Vec<Point>) {
        let mut points = [Point::FREE; crate::town_list::VERTICES_MAX];
        let group = world.town_group_now(player, id, &mut points).expect("a town's group");
        (group, points[..usize::from(group.count)].to_vec())
    }

    /// A second building in a town gives it a hull of two vertices, so it makes its group: a
    /// point on each, three draws each, with fresh ids. A third outside the line adds one
    /// point; a fourth inside the triangle adds none and draws nothing. A building far off
    /// founds a town of its own, with no points. Losing the third, a hull vertex, deletes its
    /// point; the first's loss leaves one tile, whose point is made again on it.
    #[test]
    fn a_town_makes_and_resyncs_its_points_in_play() {
        let mut fixture = Fixture::sized(32);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        // The town centre as a building of unit class 2, which towns take.
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let spawn = |world: &mut World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 4, x, y, None).unwrap();
            world.index_of(id).unwrap()
        };
        let first = spawn(&mut world, 29.5, 29.5);
        assert_eq!(world.town_gained(first), 0, "a new town");
        assert!(world.town_points().is_empty(), "one building, no hull");
        let second = spawn(&mut world, 33.5, 29.5);
        let state = world.random_state();
        assert_eq!(world.town_gained(second), 2);
        assert_eq!(world.town_points().len(), 2, "a point on each vertex");
        assert_ne!(world.random_state(), state, "the points drew");
        let ids: std::vec::Vec<u32> = world.town_points().iter().map(|p| p.id).collect();
        assert!(ids[0] != ids[1] && ids.iter().all(|i| i >> 24 == 1), "player 1's own ids");
        let third = spawn(&mut world, 31.5, 33.5);
        assert_eq!(world.town_gained(third), 1);
        assert_eq!(world.town_points().len(), 3, "the new vertex");
        let state = world.random_state();
        let inside = spawn(&mut world, 31.5, 30.5);
        assert_eq!(world.town_gained(inside), 0);
        assert_eq!(world.random_state(), state, "no draw");
        assert_eq!(world.town_points().len(), 3);
        let far = spawn(&mut world, 32.5, 52.5);
        assert_eq!(world.town_gained(far), 0);
        assert_eq!(world.town_points().len(), 3, "the first town's points stay");
        assert_eq!(world.town_list(1).towns().len(), 2, "two towns");
        let third_tile = crate::original::tile_of(&world, &world.units()[third as usize], true);
        let inside_tile = crate::original::tile_of(&world, &world.units()[inside as usize], true);
        world.town_lost(third);
        assert!(!world.town_point_on(1, third_tile), "the lost vertex's point goes");
        // Every point stands on the world's list on its tile, and the lost one has left it.
        let mut on_list = std::vec::Vec::new();
        world.unit_list.order(&mut |slot| {
            if crate::unit_list::UnitList::is_projectile(slot) {
                on_list.push(world.unit_list.projectile_tile(slot));
            }
        });
        let tiles = world.town_points().iter().map(|p| super::tile_i32(p.tile));
        let mut tiles: std::vec::Vec<_> = tiles.collect();
        tiles.sort_unstable();
        on_list.sort_unstable();
        assert_eq!(on_list, tiles, "the points there are, and no other");
        assert!(world.town_point_on(1, inside_tile), "the building inside is a vertex now");
        assert_eq!(world.town_points().len(), 3);
        assert_eq!(world.town_list(1).towns()[0].tiles, 3, "three tiles left");
    }

    /// A town that has no group takes the first PathPoint of its owner's on its hull's vertices
    /// with its group, whoever ordered it (004a6cb4 asks for the class 0xdf, the owner and the
    /// group `+0x1c4`): a patrol the player laid through the corner of a town of one building
    /// becomes the town's as the second building gives it a hull, and the sync (00552c98) drops
    /// the points off the hull and closes it. The point on the corner keeps its id, the goals
    /// stay on the group, and every point left has its one place on the world's list. Another
    /// player's patrol there is not looked at.
    #[test]
    fn a_town_takes_the_patrol_laid_on_its_corner() {
        for owner in [1u8, 2] {
            let mut fixture = Fixture::sized(32);
            fixture.players = 3;
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(1);
            world.start_towns();
            let first = world.spawn(1, 4, 29.5, 29.5, None).unwrap();
            let first = world.index_of(first).unwrap();
            assert_eq!(world.town_gained(first), 0, "one building, no hull");
            let corner = crate::original::tile_of(&world, &world.units()[first as usize], true);
            let corner = (u16::try_from(corner.0).unwrap(), u16::try_from(corner.1).unwrap());
            let slot = world.new_patrol_group(owner).unwrap();
            for tile in [(50, 50), corner, (52, 40)] {
                assert!(world.put_patrol_point((owner, slot), tile, None), "laid");
            }
            let laid = world.patrols.points(slot).to_vec();
            let walker = world.spawn(owner, 1, 36.5, 36.5, None).unwrap();
            let walker = world.index_of(walker).unwrap();
            let target = crate::behavior::Target::Patrol {
                group: slot,
                point: 1,
                forward: true,
                lost: None,
                unset: false,
            };
            world.unit_mut(walker).goal =
                crate::behavior::Goal { target, player: true, attempts: 0 };
            let second = world.spawn(1, 4, 33.5, 29.5, None).unwrap();
            let second = world.index_of(second).unwrap();
            let own = owner == 1;
            assert_eq!(world.town_gained(second), if own { 1 } else { 2 }, "the corners without");
            assert_eq!(world.town_points().len(), 2, "a point on each corner");
            let (now, held) = (world.patrols[usize::from(slot)], world.patrols.points(slot));
            assert_eq!(now.town, own, "the town's now");
            assert_eq!(world.town_points()[0].id == laid[1].id, own, "the point laid there");
            if own {
                assert!(now.closed && now.count == 2, "synced to the hull");
                assert!(held.iter().any(|p| p.id == laid[1].id), "with the point laid there");
            } else {
                assert_eq!(held, laid, "left alone");
            }
            let on = world.units()[walker as usize].goal.target;
            let crate::behavior::Target::Patrol { group, point, lost, .. } = on else {
                panic!("on")
            };
            assert_eq!((group, lost), (slot, None), "on the same group, to a point still there");
            assert_eq!(held[usize::from(point)].id, laid[1].id, "the same point");
            let mut tiles: std::vec::Vec<_> =
                world.town_points().iter().map(|p| super::tile_i32(p.tile)).collect();
            if !own {
                tiles.extend(laid.iter().map(|point| super::tile_i32(point.tile)));
            }
            let mut listed = std::vec::Vec::new();
            world.unit_list.order(&mut |at| {
                if crate::unit_list::UnitList::is_projectile(at) {
                    listed.push(world.unit_list.projectile_tile(at));
                }
            });
            tiles.sort_unstable();
            listed.sort_unstable();
            assert_eq!(listed, tiles, "each point left on the list, once");
        }
    }

    /// A town whose hull has twenty-four vertices keeps a group of twenty-four points: the
    /// original's vector of them (`CreatePoint_00552947`) has no bound, and a wide town's hull
    /// passes sixteen. A patrol on it takes them all, and a save brings them back.
    #[test]
    fn a_wide_town_s_group_has_a_point_a_vertex() {
        let with_points = || {
            let mut fixture = Fixture::sized(32);
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
            fixture
        };
        let (mut first, mut second) = (with_points(), with_points());
        let mut world = first.world(1);
        world.start_towns();
        let (mut x, mut y) = (28.5f32, 24.5f32);
        for turn in 0..4 {
            for (dx, dy) in [(1.0, 0.0), (3.0, 1.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0), (1.0, 3.0)]
            {
                let id = world.spawn(1, 4, x, y, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.town_gained(index);
                let (dx, dy) = [(dx, dy), (-dy, dx), (-dx, -dy), (dy, -dx)][turn];
                (x, y) = (x + dx, y + dy);
            }
        }
        assert_eq!((x, y), (28.5, 24.5), "round again");
        let town = world.town_list(1).towns()[0];
        assert_eq!((world.town_list(1).towns().len(), town.vertices), (1, 24));
        let (group, points) = now(&world, 1, town.id);
        assert_eq!(group.count, 24, "a point a vertex");
        let slot = world.town_group_slot(group, &points).expect("a free slot");
        world.patrols.points_mut(slot)[23].killed = true;
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
    }

    /// A point deleted from the middle leaves the others in order and nothing behind them: the
    /// table past its count is empty, as a loaded game's is (`save::compare`).
    #[test]
    fn deleted_points_leave_the_table_s_end_empty() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(1);
        let point = |x: u16, id: u32| crate::start::TownPoint {
            owner: 1,
            tile: (x, 30),
            id,
            group: 7,
            ..Default::default()
        };
        for (at, made) in [point(28, 1), point(30, 2), point(32, 3)].into_iter().enumerate() {
            world.patrols.town.points[at] = made;
        }
        world.patrols.town.count = 3;
        world.delete_town_points(1, 7, &[(28, 30), (32, 30)]);
        assert_eq!(world.town_points(), [point(28, 1), point(32, 3)], "in order");
        let empty = crate::start::TownPoint::default();
        assert!(world.patrols.town.points[2..].iter().all(|p| *p == empty), "nothing left over");
    }

    /// A town keeps the tile of a building gone from a town merged into it, off its hull, and
    /// another town can stand there by then. `SyncToTiles_00552c98` walks its own group's points
    /// (`+0xc`), so the first town's sync leaves the other's point on that tile, as it does when
    /// it gives its own group's up. Party game 7087 parted after tick 16,062: the port, which
    /// knew a group by its town's tiles, deleted it. A save of before version 333 gets the same
    /// groups back.
    #[test]
    fn a_sync_leaves_another_town_s_point_on_a_tile_of_its_own() {
        let mut fixture = Fixture::sized(32);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let spawn = |world: &mut World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 4, x, y, None).unwrap();
            world.town_gained(world.index_of(id).unwrap());
        };
        for (x, y) in [(29.5, 29.5), (33.5, 29.5), (29.5, 52.5), (33.5, 52.5)] {
            spawn(&mut world, x, y);
        }
        let ids: std::vec::Vec<u32> = world.town_list(1).towns().iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 2, "two towns");
        let of = |world: &World<'_>, group: u32| {
            let own = world.town_points().iter().filter(|p| p.group == group);
            own.map(|p| p.id).collect::<std::vec::Vec<_>>()
        };
        let (near, far) = (of(&world, ids[0]), of(&world, ids[1]));
        assert_eq!((near.len(), far.len()), (2, 2), "a group of two points each");
        // The first town holds one of the second's corners among its tiles, off its hull.
        let corner =
            super::tile_i32(world.town_points().iter().find(|p| p.id == far[0]).unwrap().tile);
        assert!(world.town_lists.hold_tile(1, 0, corner), "held too");
        world.town_group_sync(1, 0, true);
        assert_eq!((of(&world, ids[0]), of(&world, ids[1])), (near, far.clone()), "all there");
        let named = world.patrols.town.points;
        for at in 0..4 {
            world.patrols.town.points[at].group = 0;
        }
        world.name_older_groups();
        assert_eq!(world.patrols.town.points[..], named[..], "named as they were");
        world.delete_group_points(1, ids[0]);
        assert_eq!(of(&world, ids[1]), far, "the other town's stay");
        assert_eq!(world.town_points().len(), 2, "and no other");
    }

    /// A building lost leaves its town (`RemoveBuildingFromTowns_00559eca`), whose group syncs
    /// to the hull of the tiles left: the lost corner's point is deleted, and the building
    /// inside, now a corner, gets a point with its draws and a fresh id, which joins its
    /// owner's list while the deleted one leaves it at the tick's deletions.
    #[test]
    fn a_town_resyncs_its_points_as_it_loses_a_building() {
        let mut fixture = Fixture::sized(32);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        let spawn = |world: &mut World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 4, x, y, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.town_gained(index);
            index
        };
        let corner = spawn(&mut world, 29.5, 29.5);
        spawn(&mut world, 37.5, 29.5);
        spawn(&mut world, 33.5, 37.5);
        spawn(&mut world, 33.5, 31.5);
        assert_eq!(world.town_points().len(), 3, "a point on each corner");
        let lost = world.town_points().iter().find(|p| p.tile == (28, 28)).unwrap().id;
        let state = world.random_state();
        world.units[corner as usize].hit_points = 0;
        world.kill(corner);
        assert_ne!(world.random_state(), state, "the new corner's point drew");
        let mut tiles: std::vec::Vec<(u16, u16)> =
            world.town_points().iter().map(|p| p.tile).collect();
        tiles.sort_unstable();
        assert_eq!(tiles, [(32, 30), (32, 36), (36, 28)], "the inner building now a corner");
        assert_eq!(world.player_unit_count(1), 4 + 4 - 1 + 1, "units, points, one queued");
        world.delete_queued_points();
        let listed = world.owner_lists.points.iter().filter(|p| p.used).count();
        assert_eq!(listed, 3, "the lost corner's point left its list");
        assert!(world.owner_lists.points.iter().all(|p| p.id != lost || !p.used));
    }

    /// A point deleted in a tick stays on its tile's list to the tick's end, where its owner's
    /// deletions take it off (`DeleteQueuedUnits` 0055f947): in the mixed game 1115 a farm fell
    /// in tick 15,320, and a pikeman blocked later in that tick still counted the point on the
    /// farm's corner as it chose a side to step to (006225e7).
    #[test]
    fn a_deleted_point_stays_on_its_tile_to_the_tick_s_end() {
        let mut fixture = Fixture::sized(32);
        let point = usize::from(crate::start::PATH_POINT);
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let corners = [(29.5, 29.5), (37.5, 29.5), (33.5, 37.5)];
        let mut ids = [0u32; 3];
        world.step_with(&mut |w| {
            if ids[0] == 0 {
                ids = corners.map(|(x, y)| w.spawn(1, 4, x, y, None).unwrap());
            }
        });
        world.step();
        let spot = (28, 28);
        let tiles: std::vec::Vec<_> = world.town_points().iter().map(|p| p.tile).collect();
        assert!(world.town_point_on(1, (28, 28)), "a point on the corner: {tiles:?}");
        assert_eq!(world.points_on(spot, 0), 1, "listed there");
        let mut left = (0u32, 0u32);
        world.step_with(&mut |w| {
            if let Some(lost) = w.index_of(ids[0]).filter(|i| w.units[*i as usize].alive) {
                w.units[lost as usize].hit_points = 0;
                w.kill(lost);
                left = (w.points_on(spot, 0), u32::from(w.town_point_on(1, (28, 28))));
            }
        });
        assert_eq!(left, (1, 0), "no point of the town's, but still on its tile");
        assert_eq!(world.points_on(spot, 0), 0, "gone with the tick's deletions");
        assert!(world.town_lists.leaving_points().is_empty(), "none kept between ticks");
    }

    /// `EEPlayer::AddUnit` (005549d1) calls slot 48, `OnBuildingCompleted` (0055c315), for each
    /// unit added at the tick's end: a building made during a tick joins its owner's towns
    /// there, not before; one placed between ticks does not (its gain does, `OnUnitGained`).
    #[test]
    fn a_building_added_in_a_tick_joins_its_towns_at_the_end() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        fixture.classes[4].threat_value = 10;
        let mut world = fixture.world(1);
        world.start_towns();
        world.spawn(1, 4, 29.5, 29.5, None).unwrap();
        assert!(world.town_list(1).towns().is_empty(), "placed between ticks: no add");
        let mut during = None;
        world.step_with(&mut |w| {
            w.spawn(1, 4, 32.5, 52.5, None).unwrap();
            during = Some(w.town_list(1).towns().len());
        });
        assert_eq!(during, Some(0), "not while the tick runs");
        let towns = world.town_list(1).towns();
        assert_eq!(towns.len(), 1, "joined at the tick's end");
        assert_eq!((towns[0].tiles, towns[0].size), (1, 10));
    }

    /// `OnBuildingCompleted` (0055c315) asks the unit added whether it waits to begin (slot 22,
    /// `+0x345`): a foundation laid in a tick joins no town and makes no points, so nothing
    /// draws for it; its finishing brings it in (`OnUnitGained` 00555ce7, the port's
    /// `finish_construction`).
    #[test]
    fn a_foundation_laid_in_a_tick_joins_no_town() {
        let mut fixture = Fixture::sized(32);
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let mut laid = None;
        world.step_with(&mut |w| {
            w.spawn(1, 4, 29.5, 29.5, None).unwrap();
            laid = Some(w.spawn_foundation(1, 4, (32.5, 52.5)).unwrap());
        });
        let site = world.index_of(laid.unwrap()).unwrap();
        assert!(crate::sight::waiting_to_begin(&world.units()[site as usize]), "not begun");
        assert_eq!(world.town_list(1).towns().len(), 1, "the standing building's alone");
        world.town_gained(site);
        assert_eq!(world.town_list(1).towns().len(), 2, "finished, it founds its own");
    }

    /// The points a town makes as a building joins it at a tick's end are on their
    /// owner's list in that same tick (`AddPendingUnits` 0055f8bb reads its vector's length each
    /// time round), so nothing waits there after it and a save made then is written and read back
    /// (A Change of Heart's docks and factories panicked it).
    #[test]
    fn a_town_s_points_are_listed_in_the_tick_that_makes_them() {
        let prepare = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        let (mut first, mut second) = (Fixture::sized(32), Fixture::sized(32));
        prepare(&mut first);
        prepare(&mut second);
        let mut world = first.world(1);
        world.start_towns();
        let mut made = 0usize;
        world.step_with(&mut |w| {
            if made == 0 {
                w.spawn(1, 4, 29.5, 29.5, None).unwrap();
                w.spawn(1, 4, 33.5, 29.5, None).unwrap();
            }
            made += 1;
        });
        assert_eq!(world.town_points().len(), 2, "a point on each vertex");
        assert!(!world.units_waiting(), "the points are on their list");
        assert_eq!(world.listed_point_count(1), 2);
        // The world placed the tick's units before the players added theirs (`EEPhysics_cpp`
        // 00545c8f), so neither is on its list, which the checksum sums, until the next tick:
        // NeoEE's dumps of a Settlement's upgrade to a Town Center show its point a tick late.
        assert_eq!(world.town_points_term(), 0, "not on the world's list yet");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        let term = |p: &crate::start::TownPoint| 1 + u32::from(p.tile.0) + u32::from(p.tile.1);
        let expected: u32 = world.town_points().iter().map(term).sum();
        world.step();
        assert_eq!(world.town_points_term(), expected, "placed by the next flush");
    }

    /// A point killed in the flush that made it stays on the world's list, its tile in the
    /// checksum for good from the next flush, which lists it (`RelistUnitsAfterRestore_005313d6`
    /// from 0053b8ac, before the players add theirs), and not from its own; one killed in a later flush leaves with nothing kept. Three buildings
    /// in a row join a town, the last beyond the second, whose point is then no vertex: all in
    /// one tick, as a granary's farms are, or the last a tick later.
    #[test]
    fn a_point_killed_as_it_is_made_stays_in_the_checksum() {
        for together in [true, false] {
            let mut fixture = Fixture::sized(32);
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            (fixture.classes[point].present, fixture.classes[point].hit_points) = (true, 1);
            fixture.classes[4].unit_class = 2;
            let mut world = fixture.world(1);
            world.start_towns();
            let mut step = 0u32;
            for _ in 0..2 {
                world.step_with(&mut |w| {
                    if step == 0 {
                        w.spawn(1, 4, 25.5, 29.5, None).unwrap();
                        w.spawn(1, 4, 29.5, 29.5, None).unwrap();
                    }
                    if step == u32::from(!together) {
                        w.spawn(1, 4, 33.5, 29.5, None).unwrap();
                    }
                    step += 1;
                });
                if step == 1 {
                    assert_eq!(world.patrols.retired_term, 0, "not listed yet");
                    assert!(world.town_lists.dropped_points().is_empty(), "nor in the dump");
                    let waits = world.town_points().iter().filter(|p| p.dropped()).count();
                    assert_eq!(waits, usize::from(together), "it waits, dead");
                    assert_eq!(world.town_points_term(), 0, "as the living ones do");
                }
            }
            let mut tiles: std::vec::Vec<_> = world.town_points().iter().map(|p| p.tile).collect();
            tiles.sort_unstable();
            let [(low, row), (high, _)] = tiles[..] else { panic!("the ends: {tiles:?}") };
            let middle = u32::from(low.midpoint(high)) + u32::from(row);
            let kept = if together { middle } else { 0 };
            assert_eq!(world.patrols.retired_term, kept, "together: {together}");
            assert_eq!(world.town_lists.made, 3, "the middle one was made");
            let dropped = world.town_lists.dropped_points().iter();
            let dropped = dropped.fold(0, |sum, p| sum + u32::from(p.tile.0) + u32::from(p.tile.1));
            assert_eq!(dropped, kept, "and the dump lists it when it stays");
            // Nor does its tile's list lose it: the spot counts as taken, in a loaded game too.
            let spot = (u32::from(low.midpoint(high)), u32::from(row));
            let buildings_apart = world.projectiles_on(spot);
            assert_eq!(world.apart_on(spot), buildings_apart + u32::from(together));
            let mut bytes = std::vec![0u8; 1 << 22];
            let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
            let mut other = Fixture::sized(32);
            other.classes.resize(point + 1, crate::classes::Class::default());
            (other.classes[point].present, other.classes[point].hit_points) = (true, 1);
            other.classes[4].unit_class = 2;
            let mut loaded = other.world(1);
            crate::save::load(&mut loaded, &bytes[..length]).unwrap();
            assert_eq!(loaded.apart_on(spot), world.apart_on(spot), "together: {together}");
            crate::digest::assert_loaded(&loaded, &mut world);
            assert_eq!(world.listed_point_count(1), 2, "and left its owner's list");
        }
    }

    /// The world's own buildings (slot 0) gained in play found a town as any player's do
    /// (`OnUnitGained` 00555ce7 and `AddBuildingToTowns_00554f11` test no owner), and its group
    /// is read like any other: a Warriors from the Sea run panicked here at tick 72,401 on the
    /// port's old belief that the world keeps no towns.
    #[test]
    fn the_world_s_buildings_make_a_town_with_a_group() {
        let tweak = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            world.start_towns();
            let west = world.spawn(0, 4, 5.5, 5.5, None).unwrap();
            let east = world.spawn(0, 4, 8.5, 5.5, None).unwrap();
            world.town_gained(world.index_of(west).unwrap());
            world.town_gained(world.index_of(east).unwrap());
            let towns = world.town_list(0).towns();
            assert_eq!(towns.len(), 1, "one town of the world's");
            let group = now(world, 0, towns[0].id).0;
            assert_eq!((group.owner, group.count), (0, 2), "the world's, a point a building");
        });
    }

    /// A soldier patrolling its town's group (two Town Centers, `CreatePatrolGroupsForUnits`)
    /// sees the group change as the original's goal holds the group itself: a third building
    /// off the line adds a vertex, and the soldier's copy grows to three points with its point
    /// kept by tile; the eastern Town Center's loss deletes its point, and the soldier still
    /// walks to that tile, also after a save. Another building's gain then puts a point nearer
    /// it, and only the next point asked for starts from the nearest (`IndexOfPoint` 005527ca).
    #[test]
    fn a_patrol_follows_its_town_s_group() {
        use crate::behavior::Target;
        let tweak = |fixture: &mut Fixture| {
            let point = usize::from(crate::start::PATH_POINT);
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let west = world.spawn(1, 4, 5.5, 5.5, None).unwrap();
            let east = world.spawn(1, 4, 8.5, 5.5, None).unwrap();
            world.load_towns();
            let chunk: [u8; 0] = [];
            assert_eq!(world.set_up_players(&chunk), 2, "two points");
            world.start_towns();
            let soldier = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            assert!(world.give_town_patrol(index));
            let patrol = |world: &World<'_>| match world.unit(soldier).unwrap().goal {
                crate::behavior::Goal { target: Target::Patrol { group, point, .. }, .. } => {
                    (group, world.patrols.points(group)[usize::from(point)].tile)
                }
                _ => panic!("a patrol"),
            };
            let (slot, east_tile) = patrol(world);
            assert_eq!(world.patrols[usize::from(slot)].count, 2);
            let south = world.spawn(1, 4, 6.5, 8.5, None).unwrap();
            world.town_gained(world.index_of(south).unwrap());
            let id = world.town_list(1).towns()[0].id;
            let (group, points) = now(world, 1, id);
            assert_eq!(group.count, 3, "a third vertex");
            assert_eq!(world.patrols[usize::from(slot)], group, "the copy follows");
            assert_eq!(world.patrols.points(slot), points, "with every point");
            assert_eq!(patrol(world), (slot, east_tile), "its point kept by tile");
            let near = nearest(&points, (u32::from(east_tile.0), u32::from(east_tile.1)));
            let east_height = points[usize::from(near)].height;
            let raised = f32::from_bits(east_height) + 0.75;
            let east_index = world.index_of(east).unwrap();
            world.units[east_index as usize].hit_points = 0;
            world.kill(east_index);
            let chain = world.patrols[usize::from(slot)];
            assert_eq!(chain.count, 2, "the eastern point is gone");
            let west_unit = world.unit(west).unwrap();
            let west_tile = crate::original::tile_of(world, west_unit, true);
            let west_tile =
                (u16::try_from(west_tile.0).unwrap(), u16::try_from(west_tile.1).unwrap());
            assert_eq!(patrol(world), (slot, west_tile), "the nearest left to the eastern tile");
            let lost = |world: &World<'_>| match world.unit(soldier).unwrap().goal {
                crate::behavior::Goal { target: Target::Patrol { point, lost, .. }, .. } => {
                    (point, lost)
                }
                _ => panic!("a patrol"),
            };
            let gone = Some(crate::patrol::LostPoint { tile: east_tile, height: east_height });
            assert_eq!(lost(world).1, gone, "it still walks to the lost point");
            let (x, y) = (i32::from(east_tile.0), i32::from(east_tile.1));
            world.map_mut().set_heights((x - 1, y - 1), (x + 2, y + 2), raised);
            let point = (slot, lost(world).0);
            assert_eq!(world.patrol_point_height(point, gone).to_bits(), east_height, "its own");
            let walks = (u32::from(east_tile.0), u32::from(east_tile.1));
            assert_eq!(world.patrol_point((slot, lost(world).0), gone), walks);
            let north = world.spawn(1, 4, 8.5, 3.5, None).unwrap();
            world.town_gained(world.index_of(north).unwrap());
            assert_eq!(lost(world).1, gone, "also when the town is synced again");
            let group = world.patrols[usize::from(slot)];
            assert_eq!(group.count, 3, "the northern building's vertex");
            let next = (nearest(world.patrols.points(slot), walks) + 1) % group.count;
            assert_eq!(
                world.next_patrol_point(index),
                Some(crate::behavior::action::PREPARE_TO_MOVE)
            );
            assert_eq!(lost(world), (next, None), "on from the nearest, once it asks");
        });
    }

    /// A town that loses its last building syncs its group to an empty hull (004a7111), which
    /// deletes every point (00552c98), and the patrol keeps the empty group: GetNextPatrolPoint
    /// finds neither a next nor a previous point (0055274c, 00552879), turns the direction round
    /// (006157ac) and enters nothing, so NextPatrolPointRetrieved is false and the unit goes
    /// Idle; and Activate (006158db), with no nearest point (005526e3), enters nothing either.
    /// Helicopter battle 29 parted after tick 5,648: the port flew on to the next of the points.
    #[test]
    fn a_patrol_on_a_town_that_lost_its_last_building_leads_nowhere() {
        use crate::behavior::Target;
        let point = usize::from(crate::start::PATH_POINT);
        let tweak = |fixture: &mut Fixture| {
            fixture.classes.resize(point + 1, crate::classes::Class::default());
            fixture.classes[point].present = true;
            fixture.classes[point].hit_points = 1;
            fixture.classes[4].unit_class = 2;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let buildings =
                [(5.5, 5.5), (8.5, 5.5)].map(|(x, y)| world.spawn(1, 4, x, y, None).unwrap());
            world.load_towns();
            let chunk: [u8; 0] = [];
            assert_eq!(world.set_up_players(&chunk), 2, "two points");
            world.start_towns();
            let soldier = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
            let index = world.index_of(soldier).unwrap();
            assert!(world.give_town_patrol(index));
            for building in buildings {
                let at = world.index_of(building).unwrap();
                world.units[at as usize].hit_points = 0;
                world.kill(at);
            }
            assert!(world.town_list(1).towns().is_empty(), "no town left");
            let held = |world: &World<'_>| match world.unit(soldier).unwrap().goal {
                crate::behavior::Goal {
                    target: Target::Patrol { group, point, forward, lost, .. },
                    ..
                } => (group, point, forward, lost.is_some()),
                _ => panic!("a patrol"),
            };
            let (slot, _, forward, _) = held(world);
            let group = world.patrols[usize::from(slot)];
            assert!(group.live && group.count == 0, "the group, with no point");
            assert_eq!(held(world), (slot, 0, forward, true), "it still goes to the lost point");
            assert!(world.starts_nothing(index), "an activation enters nothing");
            assert_eq!(world.next_patrol_point(index), None, "nowhere to go");
            assert_eq!(held(world), (slot, 0, !forward, true), "turned round");
        });
    }

    /// A building between two towns merges the second into the first. Of the units patrolling the
    /// second's group, only the one whose head goal (`+0x1f0`, 0055530f) is the patrol goes over
    /// to the first's (0055d8e5). One that attacks meanwhile, one that walks an automatic
    /// waypoint and one another player owns keep the emptied group, and coming back to it they
    /// start nothing: Activate (006158db) finds no nearest point (005526e3), so the unit goes
    /// Idle. NeoEE, fleet game 516, tick 7,408: the port's unit went back to its patrol.
    #[test]
    fn a_merged_towns_patrol_follows_only_as_the_head_goal() {
        use crate::behavior::{Goal, Target};
        let point = usize::from(crate::start::PATH_POINT);
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture.classes.resize(point + 1, crate::classes::Class::default());
        fixture.classes[point].present = true;
        fixture.classes[point].hit_points = 1;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.start_towns();
        let build = |world: &mut World<'_>, x: f32, y: f32| {
            let id = world.spawn(1, 4, x, y, None).unwrap();
            world.town_gained(world.index_of(id).unwrap());
        };
        for (x, y) in [(18.5, 32.5), (18.5, 36.5), (44.5, 32.5), (44.5, 36.5)] {
            build(&mut world, x, y);
        }
        let ids: std::vec::Vec<u32> = world.town_list(1).towns().iter().map(|t| t.id).collect();
        assert_eq!(ids.len(), 2, "too far apart");
        let (old, points) = now(&world, 1, ids[1]);
        assert_eq!(points.len(), 2, "a line of two");
        // The player's patrols hold the first slots, so the towns' lie past a word's bits.
        for _ in 0..200 {
            let slot = world.new_patrol_group(1).unwrap();
            assert!(world.add_patrol_point(slot, (20, 20), (1, None)));
        }
        let slot = world.town_group_slot(old, &points).unwrap();
        assert_eq!(slot, 200, "after them");
        let goal = |target| Goal { target, player: true, attempts: 0 };
        let patrol =
            Target::Patrol { group: slot, point: 1, forward: true, lost: None, unset: false };
        let [head, fights, walks, other] = [(1u8, 24.5), (1, 26.5), (1, 28.5), (2, 30.5)]
            .map(|(owner, y)| world.spawn(owner, 1, 30.5, y, None).unwrap());
        for id in [head, fights, walks, other] {
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).goal = goal(patrol);
        }
        let index = world.index_of(fights).unwrap();
        world.push_goal(index, goal(Target::Unit { id: other, tile: (30, 30) }), true);
        let index = world.index_of(walks).unwrap();
        let unit = world.unit_mut(index);
        crate::routes::put_behind_waypoint(unit, (29, 29));
        assert!(unit.chain.head(&unit.goal).is_some(), "an automatic waypoint heads its goals");

        build(&mut world, 31.5, 32.5);
        assert_eq!(world.town_list(1).towns().len(), 1, "merged");
        let (kept, keeps) = now(&world, 1, ids[0]);
        let lost =
            Some(crate::patrol::LostPoint { tile: points[1].tile, height: points[1].height });
        let Target::Patrol { group, point, lost: held, .. } = world.unit(head).unwrap().goal.target
        else {
            panic!("a patrol");
        };
        assert_eq!(world.patrols[usize::from(group)], kept, "the head goal goes over");
        let tile = (u32::from(points[1].tile.0), u32::from(points[1].tile.1));
        assert_eq!((point, held), (nearest(&keeps, tile), lost), "on its way to the same tile");
        let empty = Target::Patrol { group: slot, point: 0, forward: true, lost, unset: false };
        assert_eq!(world.patrols[usize::from(slot)].count, 0, "no point left");
        assert_eq!(world.unit(other).unwrap().goal.target, empty, "another player's");
        assert_eq!(world.unit(walks).unwrap().order_goal().target, empty, "behind a waypoint");
        let index = world.index_of(fights).unwrap();
        assert_eq!(world.goals_queued_mut(index)[0].target, empty, "behind an attack");
        world.unit_mut(index).goal = goal(empty);
        assert!(world.starts_nothing(index), "and starts nothing when it is back at it");
    }

    /// A town's group gains a point before the one a patrol walks to, which has a neighbour one
    /// tile lower: 005526e3 measures both the same from the tile (a half each way), so only
    /// `IndexOfPoint`'s search for the point itself (005527ca, `StdFindPointer`) keeps the
    /// patrol's own (hunt seed 88047: (30, 19) taken for (30, 20)).
    #[test]
    fn a_patrol_keeps_its_own_point_beside_a_neighbour() {
        use crate::behavior::Target;
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let soldier = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        let index = world.index_of(soldier).unwrap();
        let points = |tiles: &[(u16, u16)]| -> std::vec::Vec<Point> {
            tiles.iter().map(|tile| Point { tile: *tile, ..Point::FREE }).collect()
        };
        let old = points(&[(8, 5), (8, 6), (4, 4)]);
        let new = points(&[(6, 3), (8, 5), (8, 6), (4, 4)]);
        assert_eq!(nearest(&new, (8, 6)), 1, "the neighbour is as near, and first");
        world.patrols.put(0, Group::of_town(1, 9, 0), &old);
        world.unit_mut(index).goal.target =
            Target::Patrol { group: 0, point: 1, forward: true, lost: None, unset: false };
        assert_eq!(world.follow_town_group(Group::of_town(1, 9, 4), &new), 1, "one copy");
        let held = world.unit(soldier).unwrap().goal.target;
        let own = Target::Patrol { group: 0, point: 2, forward: true, lost: None, unset: false };
        assert_eq!(held, own, "its own point, not lost");
    }
}
