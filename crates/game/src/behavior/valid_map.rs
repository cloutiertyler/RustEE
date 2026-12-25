//! Fliers off the map coming back (`Generic Air Movement.tai`'s Circle:
//! `allof(LocationOffMap, LocationWayOffMap) true(MoveToValidMapLocation)`).
//!
//! An airplane or an air animal may fly on past the map's edge (`crate::off_map`), standing for
//! its lists on the map's nearest tile. The base condition switch (`EEUnitClass::
//! EvaluateCondition` 0061b677) answers LocationOffMap (5027, case 0x13a3) when its position's
//! floored tile is none of the map's (the row table's span), and LocationWayOffMap (5028, case
//! 0x13a4) when its position lies further than `dbworld` row 78 (7 in the user's install) from
//! its tile's centre at its cruise altitude (`GETransformation::DistanceTo`, the double root
//! unrounded). MoveToValidMapLocation's entry (8022, `EnterAction` 0061ad41 through
//! `FUN_006220e8`) then, with no head goal, stops it and pushes a location goal at that tile's
//! centre (`EEUGLocation(point, 0, 1)`), at its cruise altitude for a flying class
//! (`class+0x5fd`) or the tile's height; with one, it places the flier, facing the tile's
//! centre, at the distance one less than row 78 from it on its own side, level, and commits it
//! there (`FUN_0063854f`). The script then goes to PrepareToMove.

use super::{Facing, Goal, Point, Target};
use crate::units::Unit;
use crate::world::World;

impl World<'_> {
    /// LocationOffMap (5027): the position's floored tile, as the original floors it into
    /// unsigned tiles, is none of the map's.
    pub(super) fn position_off_map(&self, unit: &Unit) -> bool {
        assert!(unit.x.is_finite() && unit.y.is_finite(), "a position");
        let tile = (crate::flight::floor_tile(unit.x), crate::flight::floor_tile(unit.y));
        let off = self.map().tile(tile.0, tile.1).is_none();
        // A carrier just made anew keeps the tile it was made on (`crate::eviction`).
        let ship = self.class_of(unit).unit_class == crate::units::NAVAL_BUILDING_CLASS;
        assert!(off || ship || unit.off_map.is_none(), "a flier on the map has no stand-in tile");
        off
    }

    /// LocationWayOffMap (5028): the distance from the unit's tile's centre at its cruise
    /// altitude (`u+0x210`) to its position is above `dbworld` row 78.
    pub(super) fn way_off_map(&self, unit: &Unit) -> bool {
        let reach = self.rules.combat.way_off_map;
        let distance = crate::flight::distance(
            tile_centre(unit, unit.attitude.altitude),
            (unit.x, unit.y, unit.z),
        );
        assert!(reach >= 0.0, "a distance");
        assert!(distance >= 0.0, "a length");
        distance > reach
    }

    /// MoveToValidMapLocation's entry (`FUN_006220e8`).
    pub(super) fn move_to_valid_map_location(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive, "the living come back");
        if unit.goal.is_some() {
            self.pull_toward_map(index);
            return;
        }
        // Physics action 0 (`u+0x264`), then `StopMoving` 005e9770.
        self.unit_mut(index).physics = super::physics::Physics::Walk;
        self.stop(index);
        let (x, y) = unit.tile();
        let height = if crate::flight::flies(self.class_of(&unit).unit_class) {
            unit.attitude.altitude
        } else {
            self.map().lowest(x, y)
        };
        let (px, py, pz) = tile_centre(&unit, height);
        let target = Target::Location {
            x: u16::try_from(x).expect("a tile of the map"),
            y: u16::try_from(y).expect("a tile of the map"),
            point: Point::exact(px, py, pz),
            facing: Facing::NONE,
        };
        self.push_goal(index, Goal { target, player: false, attempts: 0 }, false);
        let after = self.units()[crate::map::index(index)];
        assert_eq!(after.goal.target, target, "the walk back heads queue 0");
        assert_eq!(after.waypoint_count, 0, "stopped");
    }

    /// The head-goal branch: a transformation at the tile's centre (at the unit's height),
    /// turned to face it from the unit (`UMArcTan2(−dx, dy)`, `SetOrientationYPR(yaw, 0, 0)`),
    /// applied to `(0, 1 − row 78, 0)`; the unit takes that yaw, level, and the point.
    fn pull_toward_map(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let (cx, cy, z) = tile_centre(&unit, unit.z);
        let yaw = rts_engine::trig::arc_tan2(-(cx - unit.x), cy - unit.y).store();
        let mut rows = crate::turrets::level(yaw, (cx, cy));
        rows[11] = z;
        let along = (crate::scalar::X87::load(1.0) - self.rules.combat.way_off_map).store();
        let [x, y, _] = crate::turrets::apply(&rows, [0.0, along, 0.0], true);
        let pulled = self.unit_mut(index);
        pulled.yaw = yaw;
        pulled.attitude.pitch = 0.0;
        self.relocate(index, x, y);
        let after = self.units()[crate::map::index(index)];
        assert!(after.x.is_finite() && after.y.is_finite(), "a position");
        assert!(after.yaw.is_finite(), "a facing");
    }
}

/// The centre of the tile the unit stands on (`u+0x1c`, `u+0x20`, each plus 0.5 and stored), at
/// `height`.
#[allow(clippy::cast_precision_loss, reason = "tiles of a map at most 512 wide")]
fn tile_centre(unit: &Unit, height: f32) -> (f32, f32, f32) {
    let (x, y) = unit.tile();
    let centre = (x as f32 + 0.5, y as f32 + 0.5, height);
    assert!(centre.0 > 0.0 && centre.1 > 0.0, "a tile's centre");
    assert!(height.is_finite(), "a height");
    centre
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// An airplane off the map's corner (`crate::off_map`) answers LocationOffMap at once and
    /// LocationWayOffMap only past `dbworld` row 78 from its stand-in tile's centre (7 in the
    /// even tables); MoveToValidMapLocation with no goal then stops it and heads queue 0 with a
    /// location goal at that centre, at its cruise altitude. On the map neither condition
    /// holds.
    #[test]
    fn a_flier_far_off_the_map_heads_back() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let column = world.map().side() / 2;
        let row = (0..world.map().side()).find(|&y| world.map().tile(column, y).is_some()).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let start = (column as f32 + 0.5, row as f32 + 0.5);
        let id = world.spawn(1, 1, start.0, start.1, None).unwrap();
        let index = world.index_of(id).unwrap();
        let height = world.units()[index as usize].z;
        world.unit_mut(index).attitude.altitude = height;
        let unit = world.units()[index as usize];
        assert!(!world.position_off_map(&unit), "on the map");
        assert!(!world.way_off_map(&unit), "at its tile's centre");
        world.relocate(index, start.0, start.1 - 3.0);
        let near = world.units()[index as usize];
        assert!(world.position_off_map(&near), "past the edge");
        assert!(!world.way_off_map(&near), "within 7 of the edge tile");
        world.relocate(index, start.0, start.1 - 9.0);
        let far = world.units()[index as usize];
        assert!(world.position_off_map(&far) && world.way_off_map(&far), "far past it");
        world.unit_mut(index).attitude.altitude = height + 4.0;
        let tile = world.units()[index as usize].tile();
        world.move_to_valid_map_location(index);
        let back = world.units()[index as usize];
        let crate::behavior::Target::Location { x, y, point, .. } = back.goal.target else {
            panic!("a location goal")
        };
        assert_eq!((u32::from(x), u32::from(y)), tile, "the stand-in tile");
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let centre =
            crate::behavior::Point::exact(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5, height + 4.0);
        assert_eq!(point, centre, "its centre at the cruise altitude");
        assert!(!back.goal.player, "not the player's");
        assert_eq!(back.waypoint_count, 0, "stopped");
    }

    /// With a head goal the flier is set down facing its tile's centre, six (7 − 1) from it on
    /// its own side, and keeps its goal.
    #[test]
    fn a_flier_with_a_goal_is_pulled_back() {
        let mut fixture = Fixture::sized(16);
        fixture.classes[1].unit_class = crate::physics::AIR_ANIMAL;
        let mut world = fixture.world(2);
        let column = world.map().side() / 2;
        let row = (0..world.map().side()).find(|&y| world.map().tile(column, y).is_some()).unwrap();
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let start = (column as f32 + 0.5, row as f32 + 0.5);
        let id = world.spawn(1, 1, start.0, start.1, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.relocate(index, start.0, start.1 - 9.0);
        let tile = world.units()[index as usize].tile();
        let goal =
            crate::behavior::Target::Ground { x: 1, y: 1, point: crate::behavior::Point::Centre };
        world.unit_mut(index).goal = crate::behavior::Goal { target: goal, ..Default::default() };
        world.move_to_valid_map_location(index);
        let pulled = world.units()[index as usize];
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let centre = (tile.0 as f32 + 0.5, tile.1 as f32 + 0.5);
        let (dx, dy) = (pulled.x - centre.0, pulled.y - centre.1);
        assert!(((dx * dx + dy * dy).sqrt() - 6.0).abs() < 1e-4, "six from the centre");
        assert!(dy < 0.0, "on its own side, below the edge row");
        assert_eq!(pulled.goal.target, goal, "the goal kept");
    }
}
