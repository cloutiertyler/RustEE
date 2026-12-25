//! Trigger unit attribute 16, the finished byte (`+0x340`): `SetUnitAttribute_005b8823` calls
//! `SetConstructionFinished_005eff65(value != 0, 1, 1)` on the unit, whatever the operation,
//! with the raw value (`notes/trigger_object_effects.md` 1, `notes/players.md` 9.10)
//! **[sure, read with the decompilation]**.
//!
//! `SetConstructionFinished(finished, pass, report)` walks the unit and every part chained
//! after it (`+0x1d0`). A part already finished, or any part when `finished` is clear, only
//! takes the byte: so a value of 0 makes a finished building a site again, and nothing else
//! changes (its sight stays as it was laid; a later unsight of the site's footprint is held at
//! one by `UnseeTile`, `rts_engine::map`). A part newly finished, with `pass` set: a building
//! takes up its sight (unit slot 0x68), the byte is set, the finished sight is laid (slot
//! 0x3c); then for a part a player owns, its air traffic registration (`FUN_005428b2`, which
//! the port derives from the finished byte), its owner's `OnUnitGained` (00555ce7: a
//! wonder registered, `crate::victory`; the footprint's units pushed off, `crate::eviction`; a finished wall off the repair sites; a
//! computer's resource centers) and a granary's replant (objects 0x34 and 0x2ba, sent as
//! local input). With `report` the owner's class resource reference is taken
//! (`AddClassResourceReference_00558c93`: the graphics loader's reference count, not
//! simulation state). With `finished` set the byte `+0x338` is set too **[gap: not kept]**.
//!
//! The port's other finishes are `World::finish_construction` (a site built up) and
//! `World::gain_finished` (a unit made finished); this is the one that can also unfinish.

use crate::world::World;

/// The parts a chain holds at most: an airport and its runway pieces.
const CHAIN_MAX: u32 = 8;

impl World<'_> {
    /// `SetConstructionFinished(finished, 1, 1)` on unit `index` and its chained parts, as
    /// trigger attribute 16 asks. Returns how many parts were newly finished.
    pub(crate) fn set_construction_finished(&mut self, index: u32, finished: bool) -> u32 {
        assert!(index < self.unit_count, "a unit of the table");
        let id = self.units[crate::map::index(index)].id;
        let mut gained = 0u32;
        let mut at = Some(index);
        for _ in 0..CHAIN_MAX {
            let Some(part) = at else { break };
            let unit = self.units[crate::map::index(part)];
            // Finishing sets every part's paid byte, built before or not.
            if finished {
                self.units[crate::map::index(part)].unpaid = false;
            }
            if !finished || !unit.foundation {
                self.units[crate::map::index(part)].foundation = !finished;
            } else {
                // Dead or alive: the walk asks only for the byte.
                self.gain_part(part);
                gained += 1;
            }
            at = self.chain_next(part);
        }
        assert!(at.is_none(), "a chain ends within the walk");
        assert_eq!(self.units[crate::map::index(index)].id, id, "the unit stays itself");
        gained
    }

    /// A part newly finished: its sight changed over, the byte set, and its owner's gain.
    pub(crate) fn gain_part(&mut self, part: u32) {
        let unit = self.units[crate::map::index(part)];
        assert!(unit.foundation, "a site");
        if crate::units::is_building(self.class_of(&unit)) {
            self.sight(part, false);
        }
        self.units[crate::map::index(part)].foundation = false;
        self.units[crate::map::index(part)].unpaid = false;
        self.sight(part, true);
        self.gain_queues_sectors(part);
        self.register_wonder(part);
        self.evict_from_footprint(part);
        self.drop_repair_site(part);
        self.town_gained(part);
        self.centers_gained(part);
        self.keeper_gained(part);
        if crate::units::GRANARIES.contains(&unit.class) && self.player(unit.owner).is_some() {
            self.post_replant(unit.id);
        }
        assert!(!self.units[crate::map::index(part)].foundation, "finished");
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// Attribute 16 set to 1 on a three-tile site at (6, 5) with a citizen on it finishes the
    /// site and pushes the citizen off its footprint; set to 0 it makes the building a site
    /// again without moving anything; set to 1 again on a finished building nothing moves.
    #[test]
    fn attribute_16_finishes_and_unfinishes() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
        let citizen = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
        world.step();
        let index = world.index_of(site).unwrap();
        world.change_attribute(index, 16, (2, 1), false);
        assert!(!world.unit(site).unwrap().foundation, "finished");
        assert_eq!(world.unit(citizen).unwrap().tile(), (5, 8), "pushed off");
        world.change_attribute(index, 16, (0, 0), false);
        assert!(world.unit(site).unwrap().foundation, "a site again");
        let moved = world.set_construction_finished(index, false);
        assert_eq!(moved, 0, "nothing is gained by unfinishing");
        assert_eq!(world.set_construction_finished(index, true), 1, "gained again");
        assert_eq!(world.set_construction_finished(index, true), 0, "already finished");
    }

    /// The paid byte (`+0x338`): a Farm laid in play is unpaid, any other site paid; finishing
    /// sets it (`SetConstructionFinished_005eff65`), and unfinishing leaves it set, so the farm
    /// made a site again is not paid for a second time.
    #[test]
    fn finishing_pays_and_unfinishing_keeps_it() {
        let mut fixture = Fixture::new();
        let site = fixture.classes[4];
        fixture.classes.resize(usize::from(crate::units::FARM) + 1, site);
        let mut world = fixture.world(3);
        let farm = world.spawn_foundation(0, crate::units::FARM, (7.5, 6.5)).unwrap();
        let other = world.spawn_foundation(0, 4, (3.5, 3.5)).unwrap();
        assert!(world.unit(farm).unwrap().unpaid, "a farm waits for its first action");
        assert!(!world.unit(other).unwrap().unpaid, "any other site is paid as it is laid");
        let index = world.index_of(farm).unwrap();
        assert_eq!(world.set_construction_finished(index, true), 1, "finished");
        assert!(!world.unit(farm).unwrap().unpaid, "finishing pays");
        world.set_construction_finished(index, false);
        let again = world.unit(farm).unwrap();
        assert!(again.foundation && !again.unpaid, "a site again, still paid");
    }

    /// The walk goes down the chain: a head finished takes every part after it that is a site,
    /// counting those newly finished and leaving one finished already; unfinishing makes every
    /// part a site, whatever it was; a finished byte set on a dead unit's part is not a gain.
    #[test]
    fn the_walk_goes_down_the_chain() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 2;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        let head = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
        let part = world.spawn_foundation(0, 1, (3.5, 6.5)).unwrap();
        let last = world.spawn_foundation(0, 1, (4.5, 9.5)).unwrap();
        let at = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        let (head_at, part_at, last_at) = (at(&world, head), at(&world, part), at(&world, last));
        world.set_container(part_at, Some(head_at));
        world.set_container(last_at, Some(part_at));
        assert_eq!(world.chain_last(head_at), last_at, "a chain of three");
        let sites = |world: &crate::world::World<'_>| {
            [head, part, last].map(|id| world.unit(id).unwrap().foundation)
        };
        assert_eq!(sites(&world), [true; 3]);
        // The middle part finished already: the walk gains the other two.
        world.units[crate::map::index(part_at)].foundation = false;
        assert_eq!(world.set_construction_finished(head_at, true), 2, "head and last");
        assert_eq!(sites(&world), [false; 3], "all finished");
        assert_eq!(world.set_construction_finished(head_at, true), 0, "nothing left to gain");
        assert_eq!(world.set_construction_finished(part_at, false), 0, "unfinishing gains none");
        assert_eq!(sites(&world), [false, true, true], "from the part on: it and the last");
        assert_eq!(world.set_construction_finished(head_at, false), 0);
        assert_eq!(sites(&world), [true; 3], "the whole chain from the head");
    }

    /// A value set again is what it was: finishing, unfinishing and finishing a lone building
    /// over and over gains once each time it was a site, and leaves its footprint's citizen
    /// where the first finish put it (nothing is on the footprint after).
    #[test]
    fn repeated_finishes_gain_once_each_time() {
        let mut fixture = Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(3);
        let site = world.spawn_foundation(0, 4, (7.5, 6.5)).unwrap();
        let citizen = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
        world.step();
        let index = world.index_of(site).unwrap();
        for round in 0..4 {
            assert_eq!(world.set_construction_finished(index, true), 1, "round {round}");
            assert!(!world.unit(site).unwrap().foundation);
            let tile = world.unit(citizen).unwrap().tile();
            assert!(!(6..=8).contains(&tile.0) || !(5..=7).contains(&tile.1), "off: {tile:?}");
            assert_eq!(world.set_construction_finished(index, false), 0);
            assert!(world.unit(site).unwrap().foundation);
        }
    }
}
