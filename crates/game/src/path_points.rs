//! Patrol points as objects an order can name and a selection can hold (`notes/actions.md` 5.4,
//! `notes/network_messages.md` 8.4).
//!
//! The original's points are complex units of object 223 (`PathPoint`); the port keeps them as
//! tiles in their groups (`crate::patrol`) and in the towns' table (`crate::start`), each with
//! the id and the checksum term its unit has (`crate::reserved_ids`). This module answers for a
//! point by that id, as the unit table answers for a unit: whose it is, where it stands, which
//! group holds it, and the unit it would be where the selection's sort compares two of them
//! ([`World::selection_unit`]).
//!
//! Three orders read a point of the selection or select one **[sure]**:
//! - select patrol group (0x74, `EEMSelectPatrolGroup::Execute` 004bcb72 →
//!   `EEPPatrolGroup::Select` 00552c5f) selects every point of the named point's group;
//! - add patrol point (0x72, 004b2f61) led by a point puts the new one right after it
//!   (`InsertPointAfter_005528d3`), and with nothing selected starts a group of its own;
//! - patrol (0x73, 004ba255) led by a point adds a point at the target's tile to its group.

use crate::behavior::Target;
use crate::patrol::Point;
use crate::start::{PATH_POINT, TOWN_POINTS_MAX, TownPoint};
use crate::town_list::VERTICES_MAX;
use crate::units::Unit;
use crate::world::World;

/// A patrol point: its owner (the point's own, `+0x18`), its tile, and whether its hit point
/// is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathPoint {
    pub owner: u8,
    pub tile: (u16, u16),
    pub killed: bool,
}

impl World<'_> {
    /// The patrol point whose unit id is `id`: a point of a live group, or a town's. None for
    /// an id no point the port keeps took.
    pub fn path_point(&self, id: u32) -> Option<PathPoint> {
        if id == 0 || self.unit(id).is_some() {
            return None;
        }
        let owner = u8::try_from(id >> 24).expect("the id's top byte");
        let town = self.town_points().iter().find(|p| p.id == id && !p.dropped());
        if let Some(point) = town {
            return Some(PathPoint { owner, tile: point.tile, killed: point.killed });
        }
        let point = self
            .patrols
            .live()
            .find_map(|(.., points)| points.iter().find(|point| point.id == id))?;
        assert!(self.on_side(point.tile), "a point on the map");
        Some(PathPoint { owner, tile: point.tile, killed: point.killed })
    }

    /// The bits of the height a patrol point made on `tile` now stands at: the ground's mesh at
    /// the tile's centre, where `CreatePoint_00552947` makes its unit. The unit is never moved
    /// or updated again, and a patrol's destination (`EEUGPatrol`'s slot 2, 0061572c) is its
    /// position, this height included, whatever the ground becomes.
    pub(crate) fn path_point_height(&self, tile: (u16, u16)) -> u32 {
        let centre = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        let height = self.map().height_at(centre.0, centre.1).unwrap_or(0.0);
        assert!(height.is_finite(), "a height");
        assert!(centre.0 > 0.0 && centre.1 > 0.0, "a tile's centre");
        height.to_bits()
    }

    /// Calls `visit` with the id of each point of the group that holds point `id` (`+0x1c4`), in
    /// the group's order, and returns how many: 0 when no group does. As `World::point_group`
    /// finds it, but without giving a town's group a slot.
    #[allow(clippy::large_stack_arrays, reason = "one town's points, on the way")]
    pub fn path_point_group(&self, id: u32, visit: &mut dyn FnMut(u32)) -> usize {
        let Some(point) = self.path_point(id) else { return 0 };
        let mut live = self.patrols.live();
        if let Some((.., held)) = live.find(|(.., points)| points.iter().any(|p| p.id == id)) {
            held.iter().for_each(|point| visit(point.id));
            assert!(!held.is_empty(), "a group with points");
            return held.len();
        }
        let of = |p: &&TownPoint| p.id == id && p.owner == point.owner;
        let mut points = [Point::FREE; VERTICES_MAX];
        let town = self.town_points().iter().find(of);
        let Some(group) = town.and_then(|t| self.town_group_of_point(t, &mut points)) else {
            return 0;
        };
        let count = usize::from(group.count);
        points[..count].iter().for_each(|point| visit(point.id));
        assert!(count > 0, "a group with points");
        count
    }

    /// Unit `id` as the selection's orders and its sort see it: the table's, or, for a patrol
    /// point, the path point its unit is (object 223, its tile's centre, its hit point).
    pub(crate) fn selection_unit(&self, id: u32) -> Option<Unit> {
        if let Some(unit) = self.unit(id) {
            return Some(*unit);
        }
        let point = self.path_point(id)?;
        let unit = Unit {
            id,
            owner: point.owner,
            class: PATH_POINT,
            hit_points: u32::from(!point.killed),
            alive: true,
            x: f32::from(point.tile.0) + 0.5,
            y: f32::from(point.tile.1) + 0.5,
            ..Unit::default()
        };
        assert_eq!(unit.id, id, "the point asked for");
        assert_eq!(unit.tile(), (u32::from(point.tile.0), u32::from(point.tile.1)));
        Some(unit)
    }

    /// `AddPoint_00552616` on group `slot` for `player`, or, with `after`, the point of that
    /// index, `InsertPointAfter_005528d3`, which tests no loop to close: the new point takes
    /// its place right after it, and every goal past it keeps its own point (the original's
    /// goals hold the points themselves). A town group's point joins the town's table too,
    /// where the checksum counts it, until the town's next sync deletes it
    /// (`SyncToTiles_00552c98`). Returns whether the tile is on the map: nothing else refuses a
    /// point, for the original's group grows by each (`CreatePoint_00552947`). A full store stops
    /// the game (`crate::patrol::POINTS_MAX`).
    pub(crate) fn put_patrol_point(
        &mut self,
        (player, slot): (u8, u8),
        tile: (u16, u16),
        after: Option<u16>,
    ) -> bool {
        if !self.on_side(tile) {
            return false;
        }
        let before = self.patrols[usize::from(slot)];
        let room = self.town_points().len() < TOWN_POINTS_MAX;
        assert!(!before.town || room, "room for a town's point");
        let added = self.add_listed_patrol_point(slot, tile, (player, after));
        let now = self.patrols[usize::from(slot)];
        let Some((list_place, idle)) = added else {
            assert!(now.closed && now.count == before.count, "the loop closed");
            return true;
        };
        let at = after.map_or(before.count, |a| a + 1);
        if at < before.count {
            self.shift_patrol_goals(slot, at);
        }
        if now.town {
            let count = usize::from(self.patrols.town.count);
            let made = self.patrols.points(slot)[usize::from(at)];
            let (owner, id, height, listed) = (player, made.id, made.height, made.listed);
            let group = now.town_group;
            let point =
                TownPoint { owner, tile, id, height, listed, list_place, group, ..TownPoint::NONE };
            let (animation, carried_milliseconds) = (idle.animation, idle.hold);
            self.patrols.town.points[count] =
                TownPoint { animation, carried_milliseconds, ..point };
            self.patrols.town.count += 1;
            assert!(animation == 7 || animation == 8, "a town's point is in an idle");
            assert_eq!(id >> 24, u32::from(player), "the point of the player who ordered it");
        }
        assert_eq!(
            self.patrols.points(slot)[usize::from(at)].tile,
            tile,
            "the new point in its place"
        );
        assert_eq!(now.count, before.count + 1, "one more");
        true
    }

    /// Every patrol goal on group `slot` at or past point `at`, where a point was just put,
    /// names the same point as before, one further on.
    fn shift_patrol_goals(&mut self, slot: u8, at: u16) {
        let count = self.patrols[usize::from(slot)].count;
        let shift = |target: &mut Target| match target {
            Target::Patrol { group, point, .. } if *group == slot && *point >= at => *point += 1,
            _ => {}
        };
        for index in 0..self.unit_count {
            let unit = &mut self.units[crate::map::index(index)];
            if !unit.alive {
                continue;
            }
            shift(&mut unit.goal.target);
            shift(&mut unit.chain.order.target);
            for goal in self.goals_queued_mut(index) {
                shift(&mut goal.target);
            }
        }
        assert!(at < count, "a point of the group");
        assert!(self.patrols[usize::from(slot)].live, "a live group");
    }

    /// Whether `tile` is inside the map's square.
    pub(crate) fn on_side(&self, tile: (u16, u16)) -> bool {
        let side = self.map().side();
        let inside = u32::from(tile.0) < side && u32::from(tile.1) < side;
        assert!(side > 0, "a map");
        assert!(!inside || u32::from(tile.0.max(tile.1)) < side, "both axes");
        inside
    }
}

#[cfg(test)]
mod tests;
