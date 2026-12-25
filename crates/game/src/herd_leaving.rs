//! A herd leaving the map (`notes/herds.md` 5.1): state 10 of `EEHerd` (`+0xc4`), which a herd
//! enters when it takes a startled animal (`FUN_0049c882` on the unit's `+0x344`): the eagles a
//! tree's gathering makes (`crate::forest_areas`).
//!
//! **The state** (`FUN_0049f83d`, from `EEPlayer::UpdateTimedEvents_0049e158`, every second):
//! each member from the back is placed by its position (`+0x13c`, `+0x14c`, floored). Off the
//! map it is counted and passed over. On the map, it is passed over when a location goal of its
//! queue (`EEUGLocation`, a `__RTDynamicCast` from `EEUnitGoal`, walked from the back) aims off
//! the map (the goal's point `+0x20`, `+0x24`, floored). Otherwise it is sent off: the edge areas
//! (the continent manager's areas of kind 4, gathered from the last, `FUN_00426168` with 4) give
//! one by a draw (`FUN_0063323f(0, n − 1)` on the synchronized generator, made only when there is
//! one), the area a random point (`EEAIArea::GetRandomPoint` 004115b4, its draws), and the square
//! ten tiles round that point (`InflateRect_0041da0d(10, 0)`, unclamped) its first corner off the
//! map, in the order low x low y, high x low y, high x high y, low x high y; with none, or no edge
//! area, the point (−10000, −10000). The member takes a location goal at that tile's centre
//! (`FUN_00614c86` with a height of 0) and PrepareToMove (`IssueUnitGoalAndAction_0049de9d` with
//! 8000). When every member is off the map the herd turns to state 11, whose units the player's
//! upkeep kills (`KillHerdUnits` 00557535, [`World::kill_herd_units`]); the eagles fly off the
//! map as the original's do (`crate::off_map`). The herd is next due a second later.
//!
//! **The port** holds a goal's tile to the map (the path request holds it there as the
//! original's does) and keeps the point exact, off the map or not, so a goal aiming off the map
//! is still known as one.

use crate::behavior::{Facing, Goal, Point, Target};
use crate::continents::EDGE;
use crate::world::World;

/// The herd state of leaving the map (`+0xc4`).
pub const LEAVING: u8 = 10;
/// How far round the edge area's point the corners lie (`InflateRect_0041da0d(10, 0)`).
const REACH: i32 = 10;
/// The tile a member is sent to when no corner lies off the map (`0049fb5f`).
const NOWHERE: i32 = -10_000;
/// The milliseconds the state waits before the herd is next due (`0049fc07`).
const DUE_AFTER: u32 = 1000;

const _: () = assert!(REACH > 0 && NOWHERE < -REACH, "the fallback lies far off the map");

impl World<'_> {
    /// `FUN_0049f83d` on herd `at`: every member from the back off the map is counted, one with
    /// a goal off the map waits, and any other is sent toward a corner past an edge area's
    /// random point. Every member off the map turns the herd to state 11. Returns the wait.
    pub(crate) fn herd_leaves_map(&mut self, at: usize) -> u32 {
        let count = usize::from(self.herds.herds[at].member_count);
        let mut off = 0usize;
        for m in (0..count).rev() {
            let id = self.herds.herds[at].members[m].id;
            let Some(index) = self.index_of(id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            if !self.tile_on_map(floor(unit.x), floor(unit.y)) {
                off += 1;
                continue;
            }
            if self.aims_off_map(index) {
                continue;
            }
            let tile = self.leaving_tile();
            self.send_off_map(index, tile);
        }
        if off == count {
            self.herds.herds[at].mode = crate::herds::KILLED;
        }
        assert!(off <= count, "a member counted once");
        assert!(at < usize::from(self.herds.count), "the herd stays");
        DUE_AFTER
    }

    /// `KillHerdUnits` (00557535) on herd `at`, in state 11: a copy of its members is walked
    /// from the back, each killed through its slot 0x60 with no flags (`EEUnit::Kill(0, 0, 0)`,
    /// no body, as [`World::strand`] kills), which takes it out of the herd (and the herd away
    /// once its point set is empty, `EEPlayer::RemoveUnitFromHerd` 00559cfa). Returns how many
    /// died.
    pub(crate) fn kill_herd_units(&mut self, at: usize) -> u32 {
        let herd = self.herds.herds[at];
        assert_eq!(herd.mode, crate::herds::KILLED, "a herd gone off the map");
        let mut killed = 0u32;
        for member in herd.members[..usize::from(herd.member_count)].iter().rev() {
            if self.strand(member.id) {
                killed += 1;
            }
        }
        assert!(killed <= u32::from(herd.member_count), "a member dies once");
        killed
    }

    /// Whether tile `(x, y)` is on the map (`FUN_004039ac`: the grid's cell, null off the
    /// square and for the square's cells outside the map's diamond).
    fn tile_on_map(&self, x: i32, y: i32) -> bool {
        let on = self.map_tile((x, y)).is_some();
        assert!(!on || x >= 0, "on the map is not negative");
        assert!(!on || y >= 0, "on the map is not negative");
        on
    }

    /// Whether a location goal of unit `index`'s queue aims off the map.
    fn aims_off_map(&self, index: u32) -> bool {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        let unit = &self.units()[crate::map::index(index)];
        let off = |goal: &Goal| match goal.target {
            Target::Location { x, y, point, .. } => {
                let (px, py) = point.at((x, y));
                !self.tile_on_map(floor(px), floor(py))
            }
            _ => false,
        };
        let queued = self.goals_queued(unit);
        let aims = off(&unit.goal) || queued.iter().rev().any(off);
        assert!(queued.len() <= crate::goal_queues::QUEUED_MAX, "a bounded queue");
        aims
    }

    /// The tile a leaving member is sent to: the first corner off the map of the square round a
    /// random point of an edge area drawn among them, else (−10000, −10000).
    fn leaving_tile(&mut self) -> (i32, i32) {
        let mut edges = [0u16; crate::continents::AREAS_MAX];
        let mut edge_count = 0usize;
        for id in (1..=self.continents().count()).rev() {
            if self.continents().area(id).is_some_and(|a| a.kind == EDGE) {
                edges[edge_count] = id;
                edge_count += 1;
            }
        }
        if edge_count == 0 {
            return (NOWHERE, NOWHERE);
        }
        let last = u32::try_from(edge_count - 1).expect("a bounded list");
        let area = edges[crate::map::index(self.random_integer(0, last))];
        let (x, y) = crate::computer::towns::area_random_point(self, area);
        let corners = [
            (x - REACH, y - REACH),
            (x + REACH, y - REACH),
            (x + REACH, y + REACH),
            (x - REACH, y + REACH),
        ];
        let found = corners.into_iter().find(|&(cx, cy)| !self.tile_on_map(cx, cy));
        assert!(edge_count <= crate::continents::AREAS_MAX, "a bounded list");
        assert!(area != 0, "an area record");
        found.unwrap_or((NOWHERE, NOWHERE))
    }

    /// Unit `index` takes a location goal at the centre of `tile` and PrepareToMove
    /// ([`World::issue_herd_goal`]). The goal's tile is held to the map **[port: the
    /// original's goal keeps the point alone]**.
    fn send_off_map(&mut self, index: u32, (x, y): (i32, i32)) {
        // `fild`, `fadd 0.5`, `fstp`: exact in `f32` for every tile it can be.
        let point = Point::exact(x as f32 + 0.5, y as f32 + 0.5, 0.0);
        let side = i32::try_from(self.map().side()).expect("a small map");
        let held = |v: i32| u16::try_from(v.clamp(0, side - 1)).expect("on the map");
        let target = Target::Location { x: held(x), y: held(y), point, facing: Facing::NONE };
        let _ = self.issue_herd_goal(index, target, crate::behavior::action::PREPARE_TO_MOVE);
        assert!(side > 0, "a map");
        assert!(x <= side + REACH, "past the map by a corner at most");
    }
}

/// `ROUND` then one less when it rounded up (`fistp`, `fild`, `fcomp`, `dec`): the floor the
/// original takes of a position.
fn floor(value: f32) -> i32 {
    assert!(value.is_finite(), "a position");
    let rounded = crate::scalar::round_ties_even(value);
    let floored = if f64::from(rounded) > f64::from(value) { rounded - 1 } else { rounded };
    assert!(f64::from(floored) <= f64::from(value), "rounded down");
    floored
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
    use super::floor;

    /// The floor of a position, as `ROUND` and the decrement give it, below zero too.
    #[test]
    fn positions_floor_toward_minus_infinity() {
        assert_eq!(floor(3.5), 3);
        assert_eq!(floor(3.0), 3);
        assert_eq!(floor(-0.5), -1);
        assert_eq!(floor(-9999.5), -10_000);
    }

    /// The herd's state: while any member is on the map it stays 10 and waits a second; with
    /// every member off the map (`FUN_004039ac`)
    /// it turns to 11, whose units the upkeep kills with no body (`KillHerdUnits` 00557535).
    /// A unit no script drives takes no goal **[gap in `issue_herd_goal`]**, so the sending
    /// itself is not seen here.
    #[test]
    fn the_herd_ends_when_every_member_is_off_the_map() {
        crate::herds::tests::with_deer(|world| {
            let ids = [(3.5, 3.5), (4.5, 3.5)].map(|(x, y)| world.spawn(0, 5, x, y, None).unwrap());
            world.assign_herds(0);
            world.herds.herds[0].mode = super::LEAVING;
            assert_eq!(world.herd_leaves_map(0), 1000, "a second");
            assert_eq!(world.herds().all()[0].mode, super::LEAVING, "both still on the map");
            let first = world.index_of(ids[0]).unwrap();
            world.units[first as usize].x = 300.5;
            world.herd_leaves_map(0);
            assert_eq!(world.herds().all()[0].mode, super::LEAVING, "one off is not all off");
            let second = world.index_of(ids[1]).unwrap();
            world.units[second as usize].y = 400.5;
            assert_eq!(world.herd_leaves_map(0), 1000, "a second");
            assert_eq!(world.herds().all()[0].mode, crate::herds::KILLED, "all off");
            // Back on the grid for the killing, whose sight bookkeeping needs a tile.
            world.units[first as usize].x = 3.5;
            world.units[second as usize].y = 3.5;
            assert_eq!(world.kill_herd_units(0), 2, "both die");
        });
    }

    /// A cell of the square outside the map's diamond holds no tile (`FUN_004039ac` answers the
    /// grid's null), so it is off the map: a goal there lies off it, an edge area's point near
    /// the diamond's side finds its corner there rather than fall back to (−10000, −10000), and
    /// a member flying over it is counted off.
    #[test]
    fn the_square_outside_the_diamond_is_off_the_map() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let side = i32::try_from(world.map().side()).unwrap();
        let middle = side / 2;
        assert!(world.tile_on_map(middle, middle), "the middle");
        for corner in [(0, 0), (side - 1, 0), (side - 1, side - 1), (0, side - 1)] {
            assert!(!world.tile_on_map(corner.0, corner.1), "a cell without a tile: {corner:?}");
        }
        assert!(!world.tile_on_map(-1, middle) && !world.tile_on_map(middle, side), "the square");
        let place = middle as f32 + 0.5;
        let id = world.spawn(1, 1, place, place, None).unwrap();
        let index = world.index_of(id).unwrap();
        let goal = |x: f32, y: f32| {
            let (point, facing) = (super::Point::exact(x, y, 0.0), super::Facing::NONE);
            super::Target::Location { x: 0, y: 0, point, facing }
        };
        world.unit_mut(index).goal.target = goal(0.5, 0.5);
        assert!(world.aims_off_map(index), "toward the square's corner");
        world.unit_mut(index).goal.target = goal(place, place);
        assert!(!world.aims_off_map(index), "toward the middle");
    }

    /// The floor agrees with `f32::floor` for every sixteenth of a unit from -40 to 40, the
    /// ties at a half included, on seeded values.
    #[test]
    fn seeded_positions_floor_as_floor_does() {
        let mut rng = crate::seeded::Seeded::new(77);
        for _ in 0..500 {
            let value = rng.float(-40.0, 40.0);
            assert_eq!(floor(value), value.floor() as i32, "{value}");
        }
    }
}
