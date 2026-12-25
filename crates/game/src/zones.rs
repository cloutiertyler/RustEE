//! The connectivity zones (`EEAIContinentManager`, `notes/movement.md` 2.1.4): whether a tile
//! lies where a unit can go (`IsTileInUnitZone_004256be`) and whether two units can meet
//! (`EEComplexUnit::InSameZone_005ecad0`), asked of the land and water areas
//! (`crate::continents`) and the path areas' water groups (`crate::subsectors`).
//!
//! **A tile in a unit's zone** (`IsTileInUnitZone_004256be`) **[sure]**: the unit's tile and the
//! tile must both lie on the grid. When the unit's tile and the tile are in the same area
//! (`FUN_0042c49a`, `GetTileAreaId_00412f4c` with `FUN_0042c48a`; two tiles of no area count as
//! one), yes. Otherwise a simple unit (no complex part, `+0x30`) says no; a complex one asks its
//! class's movement bits (`class+0x5d4`): on water (bit 2), yes when the water group of its
//! own tiles (`FUN_005ecb38`: the first of its footprint's tiles whose path area has one,
//! `FUN_00635629`) is the tile's (`FUN_00425f9f` with 1: the path area's `+0x84`) and not 0;
//! flying (bit 0) yes; anything else no.
//!
//! **Two units in one zone** (`InSameZone_005ecad0`) **[sure]**: the other unit's tile in this
//! one's zone, else, when both stand in an area, whether the two areas touch (the matrix
//! `DAT_00917cc4`, `FUN_004235f0`).

use crate::units::Unit;
use crate::world::World;

impl World<'_> {
    /// Whether tile `(x, y)` lies in `unit`'s zone (`IsTileInUnitZone_004256be`).
    pub(crate) fn tile_in_unit_zone(&self, unit: &Unit, (x, y): (u32, u32)) -> bool {
        let side = self.map.side();
        let own = self.anchor(unit);
        if own.0 >= side || own.1 >= side || x >= side || y >= side {
            return false;
        }
        if self.area_at(own) == self.area_at((x, y)) {
            return true;
        }
        let class = self.class_of(unit);
        if !crate::units::is_complex(class, unit.class) {
            return false;
        }
        let inside = if crate::collision::on_water(class.unit_class) {
            let own = self.unit_water_group(unit);
            let (x, y) = (i32::try_from(x).expect("on"), i32::try_from(y).expect("on"));
            own != 0 && own == self.body_at((x, y), true)
        } else {
            crate::flight::flies(class.unit_class)
        };
        assert!(own.0 < side && own.1 < side, "on the grid");
        inside
    }

    /// Whether `other` stands in `unit`'s zone or in an area touching its own
    /// (`InSameZone_005ecad0`). One indoors or aboard stands at (-10000, -10000), off the grid:
    /// it is in no zone and on no area (004256be, 0042c49a).
    pub(crate) fn in_same_zone(&self, unit: &Unit, other: &Unit) -> bool {
        if unit.held || other.held {
            return false;
        }
        if self.tile_in_unit_zone(unit, self.anchor(other)) {
            return true;
        }
        let (own, theirs) = (self.unit_area(unit), self.unit_area(other));
        let touching = own != 0 && theirs != 0 && self.continents.adjacent(own, theirs);
        assert!(!touching || own != 0, "touching areas are areas");
        touching
    }

    /// The area under a unit's tile, 0 off the grid or for none (`FUN_0042c49a`).
    pub(crate) fn unit_area(&self, unit: &Unit) -> u16 {
        let side = self.map.side();
        let tile = self.anchor(unit);
        let area = if tile.0 < side && tile.1 < side { self.area_at(tile) } else { 0 };
        assert!(area <= self.continents.count(), "a labelled area");
        area
    }

    /// A unit's water group (`FUN_005ecb38`): the first of its footprint's tiles whose path area
    /// has one, 0 for none, in the order `ListFootprintTiles_00635629` lists them: x outer from
    /// the anchor `+0x1c`, y inner from `+0x20` **[sure]**. A gate's chain and the class
    /// `0x42` footprints it lists otherwise never ask: only a ship and a dock do.
    pub(crate) fn unit_water_group(&self, unit: &Unit) -> u16 {
        let ((cx, cy), size) = self.footprint(unit);
        let side = i64::from(self.map.side());
        for (x, y) in footprint_order((i64::from(cx), i64::from(cy)), i64::from(size)) {
            if x < 0 || y < 0 || x >= side || y >= side {
                continue;
            }
            let tile = (i32::try_from(x).expect("on"), i32::try_from(y).expect("on"));
            let group = self.body_at(tile, true);
            if group != 0 {
                return group;
            }
        }
        assert!(size >= 1, "a footprint");
        0
    }
}

/// The tiles of the `size` square from `corner` in `ListFootprintTiles_00635629`'s order: x
/// outer, y inner.
fn footprint_order((cx, cy): (i64, i64), size: i64) -> impl Iterator<Item = (i64, i64)> {
    assert!((0..=16).contains(&size), "a footprint");
    (cx..cx + size).flat_map(move |x| (cy..cy + size).map(move |y| (x, y)))
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// `ListFootprintTiles_00635629` walks x outer from the anchor `+0x1c` and y inner from
    /// `+0x20`, so a water group is taken column by column: (4, 5) comes before (5, 4).
    #[test]
    fn footprints_list_column_by_column() {
        let order: [(i64, i64); 4] = core::array::from_fn({
            let mut tiles = super::footprint_order((4, 4), 2);
            move |_| tiles.next().unwrap()
        });
        assert_eq!(order, [(4, 4), (4, 5), (5, 4), (5, 5)]);
        assert_eq!(super::footprint_order((0, 0), 3).count(), 9, "the whole square");
    }

    /// `IsTileInUnitZone_004256be`: on the default diamond map a land unit's zone holds the tiles
    /// of its own area and not a corner of the grid outside the map (no area), nor a tile off the
    /// grid; a flier's zone holds every tile on the grid. `InSameZone_005ecad0` asks the same of
    /// the other unit's tile.
    #[test]
    fn a_zone_is_the_units_area_or_for_a_flier_the_whole_grid() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let walker = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let walker = *world.unit(walker).unwrap();
        // The same unit as a class with the flying bit.
        let flier = crate::units::Unit { class: 1, ..walker };
        assert!(world.area_at((6, 6)) != 0 && world.area_at((0, 0)) == 0, "a diamond");
        assert!(world.tile_in_unit_zone(&walker, (7, 6)), "its own area");
        assert!(!world.tile_in_unit_zone(&walker, (0, 0)), "no area");
        assert!(world.tile_in_unit_zone(&flier, (0, 0)), "a flier goes anywhere");
        let side = world.map().side();
        assert!(!world.tile_in_unit_zone(&flier, (side, 0)), "off the grid");
        assert!(world.in_same_zone(&walker, &flier), "standing together");
    }

    /// A building's own tile is its low corner (`+0x1c`, `+0x20`; 004256be, 005ecad0): one of
    /// three tiles whose corner lies in no area shares the zone of the tiles of no area, though
    /// the tile under its middle lies on land.
    #[test]
    fn a_buildings_zone_is_its_low_corners() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let hall = world.spawn(1, 4, 6.5, 6.5, None).unwrap();
        let hall = *world.unit(hall).unwrap();
        let side = world.map().side();
        let tiles = (1..side - 1).flat_map(|y| (1..side - 1).map(move |x| (x, y)));
        let (x, y) = tiles
            .clone()
            .find(|&(x, y)| world.area_at((x, y)) != 0 && world.area_at((x - 1, y - 1)) == 0)
            .expect("a diamond's edge");
        #[allow(clippy::cast_precision_loss, reason = "small tiles")]
        let edge = crate::units::Unit { x: x as f32 + 0.5, y: y as f32 + 0.5, ..hall };
        assert_eq!((edge.tile(), world.anchor(&edge)), ((x, y), (x - 1, y - 1)));
        assert_eq!(world.unit_area(&edge), 0, "its corner's area");
        assert!(world.tile_in_unit_zone(&edge, (0, 0)), "a tile of no area");
        assert!(!world.tile_in_unit_zone(&edge, (x, y)), "not its middle's");
        assert!(world.unit_area(&hall) != 0, "one wholly on land");
    }

    /// Over every tile of the grid: a land walker's zone is exactly the tiles of its own area
    /// (the two-tiles-of-no-area case included: two corner tiles share the area 0, so a walker
    /// there would count them), a flier's is every tile, and any tile off the grid, or a unit
    /// standing off it, is in nobody's zone. Two walkers in one zone each hold the other's.
    #[test]
    fn a_walkers_zone_is_its_area_over_the_whole_grid() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let first = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let second = world.spawn(1, 2, 4.5, 7.5, None).unwrap();
        let (first, second) = (*world.unit(first).unwrap(), *world.unit(second).unwrap());
        let flier = crate::units::Unit { class: 1, ..first };
        let side = world.map().side();
        let area = world.area_at(first.tile());
        assert_ne!(area, 0);
        let (mut inside, mut outside) = (0u32, 0u32);
        for y in 0..side {
            for x in 0..side {
                let same = world.area_at((x, y)) == area;
                assert_eq!(world.tile_in_unit_zone(&first, (x, y)), same, "({x}, {y})");
                assert!(world.tile_in_unit_zone(&flier, (x, y)), "a flier at ({x}, {y})");
                if same {
                    inside += 1;
                } else {
                    outside += 1;
                }
            }
        }
        assert!(inside > 0 && outside > 0, "a diamond has both: {inside} in, {outside} out");
        for (x, y) in [(side, 0), (0, side), (side, side), (side + 5, 3), (u32::MAX, 0)] {
            assert!(!world.tile_in_unit_zone(&first, (x, y)), "({x}, {y}) is off the grid");
            assert!(!world.tile_in_unit_zone(&flier, (x, y)), "({x}, {y}) is off for a flier");
        }
        let lost = crate::units::Unit { x: side as f32 + 2.5, ..first };
        assert!(!world.tile_in_unit_zone(&lost, (6, 6)), "a unit off the grid has no zone");
        assert!(world.in_same_zone(&first, &second) && world.in_same_zone(&second, &first));
    }

    /// `EEActiveGroup::DispatchGoal` (005dd463, group action 4004, the gather order's): a
    /// scripted citizen ordered to gather a tree outside its zone takes a location goal at the
    /// tree's anchor tile corner and PrepareToMove instead of the gather goal; a tree in its
    /// zone gets the gather goal and MoveToWaitingArea.
    #[test]
    fn a_resource_outside_the_citizens_zone_becomes_a_location_goal() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        let tree = world.spawn(0, 3, 8.5, 7.5, None).unwrap();
        world.order_gather(1, citizen, tree);
        let unit = world.units()[index as usize];
        assert!(matches!(unit.goal.target, crate::behavior::Target::Gather { .. }), "in its zone");
        assert_eq!(unit.action, crate::behavior::citizen::MOVE_TO_WAITING_AREA);
        // Stood on the grid's corner, outside every area, the citizen's zone holds no tree.
        world.unit_mut(index).x = 0.5;
        world.unit_mut(index).y = 0.5;
        world.order_gather(1, citizen, tree);
        let unit = world.units()[index as usize];
        let point = crate::behavior::Point::exact(8.0, 7.0, 0.0);
        let facing = crate::behavior::Facing::NONE;
        let expected = crate::behavior::Target::Location { x: 8, y: 7, point, facing };
        assert_eq!(unit.goal.target, expected, "the tile's corner, no half added");
        assert_eq!(unit.action, crate::behavior::action::PREPARE_TO_MOVE);
    }

    /// A construct order is not dispatched by zone (`EEMRepairUnit::Execute` 004bb27c puts the
    /// site first in the build queue and sets Idle, with no zone test): a scripted citizen whose
    /// zone does not hold the site's anchor tile, as a Dock's in deep water, takes the site
    /// into its build queue and then a build goal on it, never a location goal at the anchor.
    /// Campaign 9's Dock at (160, 70) on Crete had its two builders walk to its water corner
    /// and stand idle on the shore (`notes/private/campaigns.md` 5.2).
    #[test]
    fn a_site_outside_the_citizens_zone_is_still_built() {
        let mut fixture = Fixture::new();
        // Deep water from column 7 on: the site's anchor (7, 5) lies in the water's area.
        fixture.shape(|x, _| if x >= 7 { -2.0 } else { 1.0 });
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let citizen = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).action = crate::behavior::action::IDLE;
        let site = world.spawn(1, 4, 8.0, 6.0, Some(1)).unwrap();
        let unit = world.units()[index as usize];
        assert!(!world.tile_in_unit_zone(&unit, (7, 5)), "the anchor is outside its zone");
        let action = crate::command::Action::Construct { unit: citizen, target: site };
        world.submit(crate::command::Command { tick: 0, player: 1, sequence: 0, action }).unwrap();
        world.step();
        let unit = world.units()[index as usize];
        let building = matches!(
            unit.goal.target,
            crate::behavior::Target::Build { site: s, .. } if s == site
        );
        assert!(building || world.queues_site(index, site), "{:?}", unit.goal.target);
        assert!(!matches!(unit.goal.target, crate::behavior::Target::Location { .. }));
    }
}
