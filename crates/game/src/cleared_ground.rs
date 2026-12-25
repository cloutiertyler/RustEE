//! The scenery a building clears as it is placed (`AddUnitToGridCells_006368f4`, the building
//! classes' slot 32, and `DeleteFlaggedUnitsInRect_0062f363`).
//!
//! As a new building or foundation is set on the map outside a load (`DAT_00918e98` clear), every
//! ambient object (`EEUCAmbient`, unit class 0) listed on its footprint is killed with no death
//! played and queued for delete: the bushes, flowers, logs and rocks under it, and the debris
//! an older building left there. Two kinds stay: an object its class says may not be deleted
//! (`class+0x613`, `dbobjects` 0x248: the Guyots, shipwrecks, hot springs and lamps of the
//! user's data) and the path point (object 0xdf). The search goes down the building's chain, so
//! a gate clears the ground of each of its parts. The two aircraft carriers (objects 0x7e and
//! 0x7f) clear nothing.
//!
//! The port does it where a unit made in the tick is listed on its tiles
//! (`World::place_queued_units`, the original's `FlushQueuedPlacements` 0053b8ac): at once for
//! a foundation (`CreateBuildingFoundation_0062ef8a`, `World::place_foundation`), at the tick's
//! end for the rest. What was queued is deleted at the tick's end either way. A generated
//! map's starting buildings clear theirs as they are made (`World::start_agreed`): the ambient
//! objects are there already, and that start is no load.

use crate::world::World;

/// The unit class of ambient objects.
const AMBIENT: i32 = 0;

/// The aircraft carriers, which clear nothing.
const CARRIERS: [u16; 2] = [0x7e, 0x7f];

/// The path point, of an ambient's unit class, never cleared.
const KEPT: u16 = 0xdf;

impl World<'_> {
    /// Unit `index`, just listed on its tiles, clears the scenery from its ground and its
    /// chain's when it is a building.
    pub(crate) fn clear_ground(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units[crate::map::index(index)];
        let building = crate::units::is_building(self.class_of(&unit));
        if !building || unit.held || CARRIERS.contains(&unit.class) || self.recording.loading {
            return;
        }
        let mut at = Some(index);
        for _ in 0..=crate::chains::CHAIN_MAX {
            let Some(part) = at else { break };
            self.clear_scenery_under(part);
            at = self.chain_next(part);
        }
        assert!(at.is_none(), "the whole chain");
        let after = &self.units[crate::map::index(index)];
        assert_eq!(after.alive, unit.alive, "the building itself stands");
    }

    /// The scenery on the footprint of unit `index` killed and queued for delete.
    fn clear_scenery_under(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        if unit.held || unit.deleted {
            return;
        }
        let size = self.class_of(&unit).tile_size;
        assert!(size <= 16, "a footprint of at most 16");
        let (x0, y0) = unit.corner(size.max(1));
        for x in x0..x0 + size {
            for y in y0..y0 + size {
                let mut listed = crate::lookup::tile_units();
                let count = self.listed_on((x, y), &mut listed);
                for &found in &listed[..count] {
                    self.clear_scenery(found);
                }
            }
        }
        assert!(!self.units[crate::map::index(index)].deleted, "only scenery goes");
    }

    /// Unit `index` killed with no body and left for the tick's deletions, when it is scenery a
    /// building clears. One already struck to no hit points ([`World::felled`]) goes too.
    fn clear_scenery(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        let class = self.class_of(&unit);
        if class.unit_class != AMBIENT || unit.class == KEPT || class.undeletable {
            return;
        }
        self.units[crate::map::index(index)].amount = 0;
        if unit.alive {
            self.remove_as(index, crate::units::Killed::Gone);
        }
        self.units[crate::map::index(index)].action = crate::death::DEAD;
        let gone = &self.units[crate::map::index(index)];
        assert!(!gone.alive, "killed");
        assert!(!self.felled(gone), "deleted at the tick's end");
    }
}

#[cfg(test)]
mod tests {
    use crate::classes::Class;
    use crate::world::tests::Fixture;

    const HOUSE: u16 = 4;
    const BUSH: u16 = 5;
    const SHIPWRECK: u16 = 6;

    /// The fixture with a bush and a shipwreck, the second never deleted.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::new();
        let bush = Class {
            present: true,
            hit_points: 1,
            tile_size: 1,
            never_in_the_way: true,
            ..Class::default()
        };
        fixture.classes.push(bush);
        fixture.classes.push(Class { undeletable: true, ..bush });
        fixture
    }

    /// A building placed in a tick deletes the bushes on its three-tile footprint by the
    /// tick's end, a felled one too; a bush beside it, a shipwreck under it and a person's
    /// unit there stay.
    #[test]
    fn a_new_building_clears_the_scenery_under_it() {
        let mut fixture = fixture();
        assert_eq!(fixture.classes.len(), usize::from(SHIPWRECK) + 1, "the fixture's classes");
        let mut world = fixture.world(1);
        let under = world.spawn(0, BUSH, 6.5, 6.5, None).unwrap();
        let felled = world.spawn(0, BUSH, 7.5, 7.5, None).unwrap();
        let beside = world.spawn(0, BUSH, 8.5, 6.5, None).unwrap();
        let wreck = world.spawn(0, SHIPWRECK, 5.5, 5.5, None).unwrap();
        let person = world.spawn(1, 1, 5.5, 7.5, None).unwrap();
        let at = world.index_of(felled).unwrap();
        world.unit_mut(at).hit_points = 0;
        world.fell(at);
        world.step();
        assert!(world.unit(felled).is_some_and(|u| !u.deleted), "it stands, felled");
        world.added.ticking = true;
        let house = world.spawn_foundation(1, HOUSE, (6.5, 6.5)).unwrap();
        world.place_queued_units();
        world.added.ticking = false;
        world.delete_queued();
        let there = |id: u32| world.unit(id).is_some_and(|u| !u.deleted);
        assert!(!there(under), "cleared");
        assert!(!there(felled), "cleared though felled");
        assert!(there(beside) && there(wreck) && there(person) && there(house), "kept");
    }

    /// Scenery placed on a building's ground before play stays: a load clears nothing.
    #[test]
    fn a_load_clears_nothing() {
        let mut fixture = fixture();
        let mut world = fixture.world(1);
        let bush = world.spawn(0, BUSH, 6.5, 6.5, None).unwrap();
        world.spawn(1, HOUSE, 6.5, 6.5, None).unwrap();
        world.step();
        assert!(world.unit(bush).is_some_and(|u| u.alive && !u.deleted));
    }
}
