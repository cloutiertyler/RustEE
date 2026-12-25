//! Debris: what a building leaves on its ground as it dies (`notes/units.md` 5.4).
//!
//! The class's Dying entry (`EEUnitClass::PlayDeathEffects_00620122`, class slot 48, from
//! `EEUnitClass::EnterAction` 0061ad41 case 6000) begins by making a unit of the class's debris
//! class (`class+0x404`, `dbobjects+0x328`) when it has one and the dying unit stands on a tile
//! (`u+0x14`). Sixty-four building classes have one: 30 leave object 361, "Amb - Debris 1x", 26
//! object 362, "Debris 2x", and 8 object 364, "Debris 3x", of one, two and three tiles.
//!
//! - **One** unit, through the debris class's slot 12 (`CreateUnitAtTile` 0061ed60) with the
//!   dying unit's own tile (`u+0x1c`, `u+0x20`), the low corner of its footprint, so a debris
//!   smaller than its building lies in that corner. It is the world's (the player of index 0,
//!   `*DAT_00918374 + 0x45c`), whoever owned the building.
//! - It is a **simple** unit: the debris classes are of unit class 0, whose units the factory
//!   makes by `NewSimpleUnit_00616776`, so it draws nothing from the synchronized generator
//!   (`EEComplexUnit::Reset` 005ecd26 is the one that draws), is not on the world's list that
//!   the checksum walks, and is never active (`crate::active`).
//! - Like every unit made in a tick it waits for the tick's end, where the world's player adds
//!   it (`RTSPlayer::AddPendingUnits` 0055f8bb) and gives it its **next serial**, so it moves
//!   the ids of whatever the world makes later (a calf, a fish). It joins that player's list
//!   and count (`player+0x460`) and its tiles' lists; its population is 0 and no statistic
//!   counts its unit class (`FUN_0055dd66`).
//! - It blocks nobody, and its class is never in a building's way (`class+0x5fb`).
//! - No timer runs on it, and a blow only empties its hit points ([`World::fell`]). A building
//!   placed over it deletes it (`crate::cleared_ground`), as does a scenario's kill or removal,
//!   or a cheat.
//!
//! Only a kill that plays its death leaves debris: one that goes straight to Dead (disbanded,
//! replaced, converted, a scenario's removal) never enters Dying.

use crate::world::World;

/// The player debris belongs to: the world.
const WORLD: u8 = 0;

impl World<'_> {
    /// The debris dying unit `index` leaves, when its class has any and it stands on the map.
    pub(crate) fn leave_debris(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive, "only the dying leave debris");
        let class = *self.class_of(&unit);
        let debris = self.rules.classes.get(usize::from(class.debris)).filter(|c| c.present);
        let Some(debris) = debris.filter(|_| class.debris != 0 && !unit.held) else { return };
        let size = class.tile_size.clamp(1, 16);
        let (x, y) = unit.corner(size);
        #[allow(clippy::cast_precision_loss, reason = "a tile of a map at most 512 wide")]
        let centre = |low: u32| low as f32 + debris.tile_size.clamp(1, 16) as f32 * 0.5;
        let place = (centre(x), centre(y));
        let before = (self.unit_count, self.random_state());
        // Its footprint off the map: none **[port]**.
        let made = self.spawn_made(WORLD, class.debris, place).is_ok();
        assert_eq!(self.unit_count, before.0 + u32::from(made), "one unit at most");
        let complex = crate::units::is_complex(debris, class.debris);
        assert!(complex || self.random_state() == before.1, "a simple unit draws nothing");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::classes::Class;
    use crate::parity::OriginalCounters;
    use crate::units::Killed;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// The building's and the debris's classes in the fixture.
    const HOUSE: u16 = 4;
    const DEBRIS: u16 = 5;
    const COUNTERS: OriginalCounters =
        OriginalCounters { messages: 0, physics_ticks_loaded: 0, ticks_run_loaded: 0 };

    /// The fixture with its three-tile building leaving a two-tile debris: an ambient object
    /// of one hit point that is not inert, as object 361 is not.
    fn fixture(leaves: bool) -> Fixture {
        let mut fixture = Fixture::new();
        let debris = Class {
            present: true,
            hit_points: 1,
            tile_size: 2,
            never_in_the_way: true,
            ..Class::default()
        };
        fixture.classes.push(debris);
        fixture.classes[usize::from(HOUSE)].debris = if leaves { DEBRIS } else { 0 };
        fixture
    }

    fn kill(world: &mut World<'_>, id: u32, how: Killed) {
        let index = world.index_of(id).unwrap();
        world.remove_as(index, how);
    }

    fn debris(world: &World<'_>) -> std::vec::Vec<crate::units::Unit> {
        world.units().iter().filter(|u| u.class == DEBRIS).copied().collect()
    }

    /// `PlayDeathEffects_00620122`'s first step: the building's kill makes one debris unit, the
    /// world's, at full health, on the building's own tile (its footprint's low corner, so the
    /// two-tile debris covers the corner of the three tiles), with no draw from the
    /// synchronized generator and the world's next serial. It is one more in the world's list,
    /// is in no statistic or population, and stops nobody from building there.
    #[test]
    fn a_dying_building_leaves_one_debris_on_its_tile() {
        let mut fixture = fixture(true);
        let mut world = fixture.world(1);
        let tree = world.spawn(0, 3, 4.5, 4.5, None).unwrap();
        let house = world.spawn(1, HOUSE, 6.5, 6.5, None).unwrap();
        world.step();
        let drawn = world.random_state();
        let (listed, mine) = (world.player_unit_count(0), world.player_unit_count(1));
        let statistics = world.player(0).unwrap().statistics;
        kill(&mut world, house, Killed::Dying);
        assert_eq!(world.random_state(), drawn, "a simple unit draws nothing");
        let made = debris(&world);
        assert_eq!(made.len(), 1, "one");
        assert_eq!((made[0].owner, made[0].id), (0, tree + 1), "the world's next serial");
        assert_eq!((made[0].alive, made[0].hit_points), (true, 1), "at full health");
        assert_eq!((made[0].x, made[0].y), (6.0, 6.0), "two tiles from the corner (5, 5)");
        assert_eq!(made[0].corner(2), world.unit(house).unwrap().corner(3), "the same low tile");
        assert_eq!(world.player_unit_count(0), listed + 1, "listed as the world's");
        assert_eq!(world.player_unit_count(1), mine, "the body is still its owner's");
        let after = world.player(0).unwrap().statistics;
        assert!((0..=23).all(|s| after.last(s) == statistics.last(s)), "no statistic");
        let next = world.spawn(0, 3, 5.5, 3.5, None).unwrap();
        assert_eq!(next, tree + 2, "what the world makes next comes after it");
    }

    /// Made in a tick (here by its owner's delete order), the debris waits for the tick's end, where
    /// its player adds it (`AddPendingUnits` 0055f8bb), and is on its tiles afterwards. It
    /// never joins the active list, not even at the start's rebuild, and no original checksum
    /// counts it: two worlds, with and without the debris class, agree tick by tick while the
    /// building sinks and after it is gone, when the debris still lies there.
    #[test]
    fn debris_is_never_active_nor_in_the_checksum() {
        let mut runs = std::vec::Vec::new();
        for leaves in [true, false] {
            let mut fixture = fixture(leaves);
            fixture.players = 3;
            let mut world = fixture.world(1);
            let house = world.spawn(2, HOUSE, 6.5, 6.5, None).unwrap();
            let action = crate::command::Action::Delete { unit: house };
            let tick = world.tick();
            world.submit(crate::command::Command { tick, player: 2, sequence: 0, action }).unwrap();
            let mut sums = std::vec::Vec::new();
            for _ in 0..600 {
                world.step();
                sums.push(world.original_checksum(COUNTERS));
                assert!(world.active_units().all(|i| world.units()[i as usize].class != DEBRIS));
            }
            let gone = world.unit(house).is_none_or(|u| u.deleted);
            assert!(gone, "sunk, rotted and deleted: {:?}", world.unit(house));
            let made = debris(&world);
            assert_eq!(made.len(), usize::from(leaves), "the debris remains");
            assert!(made.iter().all(|d| d.alive && !d.deleted && d.listed != 0), "on its tiles");
            world.order_start_list();
            assert!(world.active_units().all(|i| world.units()[i as usize].class != DEBRIS));
            runs.push(sums);
        }
        assert_eq!(runs[0], runs[1], "debris adds nothing to the checksum");
    }

    /// Only the Dying entry leaves debris: a building removed, replaced or converted goes
    /// straight to Dead and leaves none; nor does one off the map, or one whose class has none.
    #[test]
    fn only_an_animated_death_on_the_map_leaves_debris() {
        let mut fixture = fixture(true);
        let mut world = fixture.world(1);
        for how in [Killed::Gone, Killed::Replaced, Killed::Converted] {
            let house = world.spawn(1, HOUSE, 6.5, 6.5, None).unwrap();
            kill(&mut world, house, how);
            assert_eq!(world.unit(house).unwrap().corpse, 0, "no body");
            assert!(debris(&world).is_empty(), "{how:?} leaves none");
        }
        let held = world.spawn(1, HOUSE, 6.5, 6.5, None).unwrap();
        let index = world.index_of(held).unwrap();
        world.unit_mut(index).held = true;
        kill(&mut world, held, Killed::Dying);
        let fighter = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        kill(&mut world, fighter, Killed::Dying);
        assert!(debris(&world).is_empty(), "off the map, or with no debris class");
    }

    /// A blow only empties the debris's hit points (`EEUnit::TakeDamage` 006172bc): it stands
    /// for good, as a felled object. A scenario's kill deletes it at the tick's end. A save
    /// keeps both, and the loaded world plays on the same.
    #[test]
    fn debris_stays_until_a_scenario_takes_it_and_is_saved() {
        let mut fixture = fixture(true);
        let mut world = fixture.world(1);
        for y in [4.5, 7.5] {
            let house = world.spawn(1, HOUSE, 5.5, y, None).unwrap();
            kill(&mut world, house, Killed::Dying);
        }
        let [struck, whole] = [0, 1].map(|i| debris(&world)[i].id);
        let index = world.index_of(struck).unwrap();
        world.wound(index, 5, 0);
        for _ in 0..3 {
            world.step();
        }
        let found = *world.unit(struck).expect("not deleted");
        assert_eq!((found.alive, found.hit_points, found.corpse), (false, 0, 0));
        assert!(world.felled(&found), "it stands as it did");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut other = self::fixture(true);
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for world in [&mut world, &mut loaded] {
            assert_eq!(debris(world).iter().filter(|d| !d.deleted).count(), 2, "both kept");
            kill(world, whole, Killed::Dying);
            world.step();
            assert!(world.unit(whole).is_none_or(|u| u.deleted), "a scenario's kill deletes it");
            assert!(world.unit(struck).is_some_and(|u| !u.deleted), "the struck one stays");
        }
        crate::digest::assert_alike(&loaded, &world);
    }
}
