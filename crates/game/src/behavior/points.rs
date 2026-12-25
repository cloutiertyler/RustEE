//! The points a goal answers with (`notes/movement.md` 1.7): its raw point (goal slot 10), which
//! `SnapLastWaypoint` (005ee3d2) aims the last leg at, and its destination (slot 2), which
//! PrepareToMove compares with the unit's position (`EEUnitClass::PrepareToMove` 006222a8).
//!
//! Slot 10 by goal type, read in the disassembly of the user's `Empire Earth.exe` (vtables
//! 00831e64, 00831968, 008319f0, 00831b80):
//!
//! - **Location (1), attack (2), build or repair (4)**: `0060aaf0`, the goal's `+0x20..+0x28`.
//!   A location goal holds its point there; a build goal holds the standing point its
//!   GetDestination found (`EEUGBuildRepair::GetDestination` 0060bec0 stores it through
//!   `FUN_0060e268`, height 0); an attack goal holds the approach point its GetDestination
//!   (0060af05) stores through slot 31 (`0060b9e8`).
//! - **Gather (6)**: `00610545`, the point its GetDestination stored (`+0x2c..+0x34`), except
//!   with `+0x40` (resource mode) and no resource, or without it and no storage, where a waiting
//!   goal (`+0x41`) answers its waiting spot (`+0x20`). So a waiting goal that holds a storage
//!   answers the point its last other mode stored, and one without answers the spot, the point
//!   `FindWaitingSpot` fitted the citizen at.
//!
//! The port keeps a build or gather goal's standing point, and an attack goal's lead or approach
//! point (`FUN_0062c963`, `FUN_0062cf6a`, `crate::behavior::ranged`), as [`Unit::approach`]
//! (`crate::behavior::approach`), so those goals snap to it. A
//! passenger's rendezvous point (`006136e4`, `+0x44..+0x4c`) is its [`Unit::approach`] as well,
//! with its height in `Unit::lead_height` (`World::passenger_destination`).
//!
//! The destination's height: the player's move (`EEMPathTo::Execute` 004b9d7b) gives its
//! point the tile's lowest corner (`RTSTile+0x10`), held at 0 from below, so a unit stands
//! exactly on such a goal only at that height; the port gives it as an exact point. The goals
//! the port makes at a tile's centre ([`Point::Centre`]) are those the original makes from two
//! coordinates, at height 0 (`FUN_00614c86`, `FUN_00614ce6`: a step off a site 005edb09, the
//! computer players' sub-groups 0045af48 and 0045d5e9). A patrol's leg takes its point unit's
//! own place, its tile's centre on the ground's mesh (0061572c asks the unit, class slot 23).
//! An exact point keeps its height (the herds' wander points 0, the wolves' circle their
//! centre's, a group move's slots the move's), which the exact test compares; a standing point's
//! is 0, and an attack goal's the one its branch wrote (`Unit::lead_height`).

use super::{Mode, Point, Target, action};
use crate::units::Unit;
use crate::world::World;

/// The goal's raw point (slot 10) when it lies off its tile's centre: a location goal's exact
/// point, or a build, gather or attack goal's point. `None` for every other goal, whose point
/// is its tile's centre, the waypoint already there.
pub(crate) fn raw_point(unit: &Unit) -> Option<(f32, f32)> {
    let point = match unit.goal.target {
        Target::Location { point: point @ Point::Exact { .. }, x, y, .. } => Some(point.at((x, y))),
        // A waiting goal (`+0x40` clear) answers its stored point while it holds a storage,
        // else its waiting spot (`00610545`, read in the disassembly).
        Target::Gather { mode: Mode::Waiting, storage: Some(_), .. } => unit.approach,
        Target::Gather { mode: Mode::Waiting, .. } => unit.spot.map(|(x, y, _)| (x, y)),
        Target::Gather { .. } | Target::Build { .. } | Target::Unit { .. } => unit.approach,
        // A live passenger's point (`006136e4`, `+0x44`; `crate::behavior::loads`).
        Target::Board { .. } => unit.approach,
        _ => None,
    };
    assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
    assert!(point.is_none() || unit.goal.is_some(), "only a goal has a point");
    point
}

/// Whether `point` lies on `tile` (its coordinates floored).
fn lies_on(point: (f32, f32), tile: (u32, u32)) -> bool {
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    let at = (super::approach::floor(point.0), super::approach::floor(point.1));
    let on = i64::from(at.0) == i64::from(tile.0) && i64::from(at.1) == i64::from(tile.1);
    assert!(!on || (point.0 >= 0.0 && point.1 >= 0.0), "tiles count from 0");
    on
}

impl World<'_> {
    /// The head goal's own point (slot 10, `0060aaf0`), as [`raw_point`]; a build goal that no
    /// search has given a standing point answers the one it was made with
    /// ([`World::build_made_point`]), for 0060bec0 then hands the site's position to its caller
    /// and leaves the goal's `+0x20` alone. A large site's lies on its tile's corner.
    pub(crate) fn goal_raw_point(&self, unit: &Unit) -> Option<(f32, f32)> {
        let made = match unit.goal.target {
            Target::Build { site, .. } => {
                self.unit_or_replaced(site).map(|site| self.build_made_point(&site))
            }
            _ => None,
        };
        let point = raw_point(unit).or(made);
        assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
        assert!(point.is_none() || unit.goal.is_some(), "only a goal has a point");
        point
    }

    /// The point `SnapLastWaypoint` (005ee3d2) pushes for `unit`'s head goal, its three floats:
    /// the raw point with the height the goal keeps there. `None` for a goal at its tile's
    /// centre, which the waypoint already is **[port: at height 0, which the computer players'
    /// own walks are made with; a player's move is always an exact point]**.
    pub(crate) fn snapped_point(&self, unit: &Unit) -> Option<[f32; 3]> {
        let point = match (self.goal_raw_point(unit), unit.goal.target) {
            (Some((x, y)), target) => {
                let height = match target {
                    Target::Location { point, .. } => point.height().unwrap_or(0.0),
                    Target::Gather { mode: Mode::Waiting, storage: None, .. } => {
                        unit.spot.map_or(0.0, |(_, _, z)| z)
                    }
                    // The three floats their GetDestination stored.
                    Target::Unit { .. } | Target::Gather { .. } | Target::Board { .. } => {
                        unit.lead_height.unwrap_or(0.0)
                    }
                    // A build's stored at 0 (`FUN_0060e268`).
                    _ => 0.0,
                };
                Some([x, y, height])
            }
            // A transport's own goal keeps its rendezvous tile's centre on the ground
            // (006132b4, `EEMap::TileCentrePosition_0051200b`).
            (None, Target::Load { x, y, .. }) => {
                let mut centre = [0.0f32; 3];
                self.tile_centre((i32::from(x), i32::from(y)), &mut centre).then_some(centre)
            }
            _ => None,
        };
        assert!(point.is_none_or(|p| p.iter().all(|v| v.is_finite())), "a point");
        assert!(point.is_none() || unit.goal.is_some(), "only a goal has a point");
        point
    }

    /// The point PrepareToMove finds the unit already on (`EEUnitClass::PrepareToMove`
    /// 006222a8: the position's three floats against the destination's), for a goal leading to
    /// tile `destination`: a location goal's point, a build or gather goal's standing point, a
    /// ground attack's own place or point, else the tile's centre; and its height, when the port
    /// knows it (a location goal's: 0 at its tile's centre, else the exact point's).
    pub(crate) fn destination_point(
        &self,
        unit: &Unit,
        destination: (u32, u32),
    ) -> ((f32, f32), Option<f32>) {
        #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
        let centre = (destination.0 as f32 + 0.5, destination.1 as f32 + 0.5);
        let point = match unit.goal.target {
            // Made from two coordinates (`FUN_00614c86`, `FUN_00614ce6`), at height 0.
            Target::Location { point: Point::Centre, x, y, .. } => {
                (Point::Centre.at((x, y)), Some(0.0))
            }
            Target::Location { point, x, y, .. } => (point.at((x, y)), point.height()),
            // GetDestination (0060f76d) gives the spot's three floats in waiting mode.
            Target::Gather { mode: Mode::Waiting, .. } if unit.spot.is_some() => {
                unit.spot.map_or((centre, None), |(x, y, z)| ((x, y), Some(z)))
            }
            Target::Gather { mode: Mode::Waiting, .. } => (centre, None),
            // An attack's three floats as its branch wrote them (`Unit::lead_height`).
            Target::Unit { .. } => (unit.approach.unwrap_or(centre), unit.lead_height),
            // The unit's own place when the ground point is in range, else that point, each with
            // its height (`EEUGAttackGround::GetDestination` 0060a8eb).
            Target::Ground { x, y, point } => match unit.approach {
                Some(own) if own == (unit.x, unit.y) => (own, Some(unit.z)),
                Some(own) => (own, Some(self.ground_goal_point((x, y), point)[2])),
                None => (centre, None),
            },
            // With neither a resource nor a drop site, the unit's own tile's corner (0060f934).
            Target::Gather { resource, storage, mode }
                if !(mode == Mode::Resource
                    && resource.is_some_and(|r| self.unit(r).is_some()))
                    && storage.is_none_or(|s| self.unit_or_replaced(s).is_none()) =>
            {
                let corner = (centre.0 - 0.5, centre.1 - 0.5);
                (corner, Some(self.map().lowest(destination.0, destination.1)))
            }
            // The room test (`FUN_0062bfca`) writes x and y only into PrepareToMove's blank
            // buffer, so a standing point is at height 0: a worker on it, on ground above 0, is
            // not on it and plans again. Only a moving resource's own position brings one
            // (`Unit::lead_height`).
            Target::Gather { .. } => {
                (unit.approach.unwrap_or(centre), Some(unit.lead_height.unwrap_or(0.0)))
            }
            Target::Build { .. } => match unit.approach {
                // A build goal that found no point keeps the last, but leads to its site.
                Some(point) if lies_on(point, destination) => (point, Some(0.0)),
                _ => (centre, None),
            },
            // A live passenger's three floats (006132b4, `crate::behavior::loads`): its own place
            // when already in reach, so it plans nothing; a free spot on the ground; a standing
            // point or the rendezvous tile's centre at height 0.
            Target::Board { .. } if unit.approach.is_some() => {
                (unit.approach.unwrap_or(centre), unit.lead_height)
            }
            // The patrol point's unit's position (0061572c), at the height it was made at
            // (`World::path_point_height`).
            Target::Patrol { group, point, lost, .. } => {
                (centre, Some(self.patrol_point_height((group, point), lost)))
            }
            // An exploration's place (0060f336, `EEMap::TileCentrePosition_0051200b`): its
            // centre on the ground's mesh, or, off the map, the caller's zeroed point.
            Target::Explore { x, y, .. } => {
                let mut point = [0.0; 3];
                self.tile_centre((i32::from(x), i32::from(y)), &mut point);
                ((point[0], point[1]), Some(point[2]))
            }
            // A tile's centre on the ground's mesh: the unload goal's water point (00615aa4,
            // `EEMap::TileCentrePosition_0051200b`), and the rendezvous tile of a container's
            // own load goal (006132b4).
            Target::Unload { .. } | Target::Load { .. } | Target::Garrison { .. } => {
                (centre, self.map().height_at(centre.0, centre.1))
            }
            // The healee's own position (00612c20), wherever it is (`Unit::place_seen`), and what
            // a cast leads to (0060e605).
            Target::Heal { id, .. } => self.unit_or_replaced(id).map_or((centre, None), |healee| {
                let [x, y, z] = healee.place_seen();
                ((x, y), Some(z))
            }),
            Target::Cast { .. } => {
                self.cast_stand_point(unit).map_or((centre, None), |[x, y, z]| ((x, y), Some(z)))
            }
            _ => (centre, None),
        };
        assert!(point.0.0.is_finite() && point.0.1.is_finite(), "a point");
        assert!(point.1.is_none_or(f32::is_finite), "a height");
        point
    }

    /// Whether `unit` stands exactly on the point PrepareToMove compares
    /// ([`World::destination_point`]), its height included when known.
    pub(crate) fn on_destination_point(&self, unit: &Unit, destination: (u32, u32)) -> bool {
        let ((x, y), height) = self.destination_point(unit, destination);
        #[allow(clippy::float_cmp, reason = "the original compares the floats exactly")]
        let on = unit.x == x && unit.y == y && height.is_none_or(|z| unit.z == z);
        assert!(!on || (unit.x == x && unit.y == y), "on the point's x and y");
        assert!(x.is_finite() && y.is_finite(), "a point");
        on
    }

    /// A location goal coming to the head of the queue again (`EEUGLocation::Activate`
    /// 0061529e, goal slot 21): the action it starts. A unit standing exactly on the goal's
    /// point goes Idle, or turns to the goal's facing when it requires one (`+0x31`); any other
    /// prepares to move, its target scan due at once when the goal may fight on the way
    /// (`+0x30` clear). An airplane (unit class 3) always just prepares to move.
    pub(super) fn activate_location(&mut self, index: u32) -> u16 {
        const AIRPLANE: i32 = 3;
        let unit = self.units()[crate::map::index(index)];
        let Target::Location { x, y, facing, .. } = unit.goal.target else {
            unreachable!("a location goal")
        };
        if self.class_of(&unit).unit_class == AIRPLANE {
            return action::PREPARE_TO_MOVE;
        }
        if self.on_destination_point(&unit, (u32::from(x), u32::from(y))) {
            return if facing.required { action::TURN_TO_UNIT_FACING } else { action::IDLE };
        }
        if facing.engage {
            self.unit_mut(index).scan_milliseconds = 0;
        }
        let after = &self.units()[crate::map::index(index)];
        assert!(!facing.engage || after.scan_milliseconds == 0, "the scan comes at once");
        assert_eq!(after.goal, unit.goal, "the goal as it was");
        action::PREPARE_TO_MOVE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::Goal;

    /// The raw point: a location goal's exact point, a gather or build goal's standing point,
    /// an attack goal's point, and nothing for a tile's centre or a waiting gatherer.
    #[test]
    fn a_goal_answers_its_raw_point() {
        let mut unit = Unit::default();
        let goal = |target| Goal { target, player: false, attempts: 0 };
        unit.goal = goal(Target::location(3, 4));
        assert_eq!(raw_point(&unit), None, "a centre");
        unit.goal = goal(Target::Location {
            x: 3,
            y: 4,
            point: Point::exact(3.25, 4.75, 0.0),
            facing: crate::behavior::Facing::NONE,
        });
        assert_eq!(raw_point(&unit), Some((3.25, 4.75)), "an exact point");
        unit.approach = Some((5.2, 6.8));
        unit.goal = goal(Target::build(7, false, 4));
        assert_eq!(raw_point(&unit), Some((5.2, 6.8)), "a standing point");
        let gather = |mode| Target::Gather { resource: Some(1), storage: None, mode };
        unit.goal = goal(gather(Mode::Resource));
        assert_eq!(raw_point(&unit), Some((5.2, 6.8)), "a gatherer's standing point");
        unit.goal = goal(gather(Mode::Waiting));
        assert_eq!(raw_point(&unit), None, "a waiting spot");
        unit.goal = goal(Target::Unit { id: 9, tile: (5, 6) });
        assert_eq!(raw_point(&unit), Some((5.2, 6.8)), "an attack's point");
        unit.approach = None;
        assert_eq!(raw_point(&unit), None, "an attack led to its target's tile");
    }

    /// `EEUGLocation::Activate`: on the point, Idle, or the turn when the facing is required;
    /// off it, PrepareToMove, the scan's countdown cleared only for a goal that may fight.
    #[test]
    fn a_location_goal_activates_by_where_the_unit_stands() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let mut activate = |(x, y), facing| {
            let target = Target::Location { x, y, point: Point::Centre, facing };
            let unit = world.unit_mut(index);
            unit.goal = Goal { target, player: true, attempts: 0 };
            unit.scan_milliseconds = 700;
            let action = world.activate_location(index);
            (action, world.units()[crate::map::index(index)].scan_milliseconds)
        };
        let none = crate::behavior::Facing::NONE;
        assert_eq!(activate((5, 6), none.with_engage(true)), (action::IDLE, 700));
        let faced = crate::behavior::Facing::new(1.0, true);
        assert_eq!(activate((5, 6), faced), (action::TURN_TO_UNIT_FACING, 700));
        assert_eq!(activate((8, 6), none), (action::PREPARE_TO_MOVE, 700));
        assert_eq!(activate((8, 6), none.with_engage(true)), (action::PREPARE_TO_MOVE, 0));
    }

    /// A passenger's last waypoint takes all three floats of its point (`006136e4`), a transport's
    /// its rendezvous tile's centre on the ground (006132b4): the length measures the climb, and
    /// the longer way of two equal units decides which slows (00548e58).
    #[test]
    fn a_load_goals_point_keeps_its_height() {
        let mut fixture = crate::world::tests::Fixture::new();
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| y as f32 * 0.25);
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let at = crate::map::index(world.index_of(id).unwrap());
        let aboard = Target::Board {
            container: 9,
            x: 5,
            y: 8,
            garrison: false,
            own: crate::behavior::OwnSet::LISTED,
        };
        world.units[at].goal = Goal { target: aboard, player: true, attempts: 0 };
        (world.units[at].approach, world.units[at].lead_height) = (Some((5.25, 8.5)), Some(2.125));
        assert_eq!(world.snapped_point(&world.units[at]), Some([5.25, 8.5, 2.125]));
        let load = Target::Load { x: 5, y: 8, passenger: (5, 9), reach: 7 };
        world.units[at].goal.target = load;
        let ground = world.map().height_at(5.5, 8.5).unwrap();
        assert!(ground > 1.0, "raised ground: {ground}");
        assert_eq!(world.snapped_point(&world.units[at]), Some([5.5, 8.5, ground]));
    }

    /// PrepareToMove's exact test: a unit on its centre goal's point at the tile's height is
    /// there; raised off it, or on a tile's centre while its standing point lies elsewhere, it
    /// is not.
    #[test]
    fn the_exact_test_compares_the_height() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let at = crate::map::index(world.index_of(id).unwrap());
        world.units[at].goal = Goal { target: Target::location(5, 6), player: true, attempts: 0 };
        let unit = world.units[at];
        assert_eq!(world.destination_point(&unit, (5, 6)), ((5.5, 6.5), Some(0.0)));
        assert!(world.on_destination_point(&unit, (5, 6)), "on the point at its height");
        world.units[at].z = 0.25;
        assert!(!world.on_destination_point(&world.units[at], (5, 6)), "above it");
        world.units[at].z = 0.0;
        world.units[at].goal.target = Target::build(1, false, 4);
        world.units[at].approach = Some((5.25, 6.5));
        assert!(!world.on_destination_point(&world.units[at], (5, 6)), "off the standing point");
        // A standing point is at height 0 (`FUN_0062bfca` writes x and y only), so a worker on
        // it is there only on ground at 0.
        world.units[at].approach = Some((5.5, 6.5));
        assert!(world.on_destination_point(&world.units[at], (5, 6)), "on it at 0");
        assert!(!world.on_destination_point(&world.units[at], (7, 6)), "led to its site");
        world.units[at].z = 0.25;
        assert!(!world.on_destination_point(&world.units[at], (5, 6)), "on higher ground");
        // An attack's point keeps the height its branch wrote: its own place, or a spot's 0.
        world.units[at].goal.target = Target::Unit { id: 9, tile: (7, 6) };
        world.units[at].lead_height = Some(0.25);
        assert!(world.on_destination_point(&world.units[at], (5, 6)), "in reach already");
        world.units[at].lead_height = Some(0.0);
        assert!(!world.on_destination_point(&world.units[at], (5, 6)), "a spot at 0");
        // A ground attack in range leads to the unit's own place, off its tile's centre too.
        (world.units[at].x, world.units[at].approach) = (5.25, Some((5.25, 6.5)));
        world.units[at].goal.target = Target::Ground { x: 9, y: 6, point: Point::Centre };
        assert!(world.on_destination_point(&world.units[at], (5, 6)), "in range already");
        (world.units[at].x, world.units[at].z) = (5.5, 0.0);
        // An exact point compares its own height: the unit at 0 is on a point at 0, not on the
        // same point raised.
        let exact = |z| Target::Location {
            x: 5,
            y: 6,
            point: Point::exact(5.5, 6.5, z),
            facing: crate::behavior::Facing::NONE,
        };
        world.units[at].goal.target = exact(0.0);
        assert!(world.on_destination_point(&world.units[at], (5, 6)), "on the point's height");
        world.units[at].goal.target = exact(0.5);
        assert!(!world.on_destination_point(&world.units[at], (5, 6)), "below the point");
        // The waypoint its path ends on takes the point with its height, an attack's lead too.
        assert_eq!(world.snapped_point(&world.units[at]), Some([5.5, 6.5, 0.5]));
        world.units[at].goal.target = Target::location(5, 6);
        assert_eq!(world.snapped_point(&world.units[at]), None, "the waypoint as it is");
    }
}
