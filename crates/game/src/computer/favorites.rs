//! The favourite units a trigger names for a computer player (Set Favorite Units, AI effect
//! kind 6, `TriggerEffectSetFavoriteUnits_005b152a`; `notes/computer_players.md` 6).
//!
//! The effect writes the same three fields the player's own picks fill (`+0xba8` land, `+0xbac`
//! sea, `+0xbb0` air, 4.4), each only when the class named passes its test, so a named
//! favourite stands until the next epoch draws that one again. The tests ask nothing of the
//! class's tech: one the player cannot train yet is kept, and passed over where favourites are
//! chosen.

use super::new_epoch::Drawn;
use crate::classes::Class;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The soldiers' unit class.
const SOLDIER: i32 = 5;

/// The unit classes a land favourite is never of (`class+0x4b4`, the switch in 005b152a):
/// those below 5, 9 to 12, 14, 17 to 22, 24 and 25.
fn never_land(unit_class: i32) -> bool {
    let never = matches!(unit_class, ..5 | 9..=12 | 14 | 17..=22 | 24 | 25);
    assert!(never || unit_class >= 5, "the soldiers' class and past it");
    assert!(unit_class != SOLDIER || !never, "a soldier is a land unit");
    never
}

/// Whether units of `class` fly (`class+0x5d4` bit 0), airplanes and helicopters alike, and
/// whether as helicopters (class slot 23).
fn flies(class: &Class) -> (bool, bool) {
    let hovers = crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter;
    let flies = hovers || crate::physics::airborne(class.unit_class);
    assert!(flies || !hovers, "a helicopter flies");
    (flies, hovers)
}

/// Whether `class` may be named the favourite of each type: land, sea and air.
fn accepted(class: &Class) -> [bool; 3] {
    let (flies, hovers) = flies(class);
    let building = crate::units::is_building(class);
    let afloat = crate::collision::on_water(class.unit_class);
    // The projectiles' classes (`class+0x620`) are never favourites.
    let moves = class.present
        && class.maximum_velocity > 0.0
        && !crate::cloak::UNDETECTING_UNIT_CLASSES.contains(&class.unit_class);
    let land = moves && !afloat && (!flies || hovers) && !building && !never_land(class.unit_class);
    // The attack is asked for (`class+0x510`), not the hit points.
    let sea = moves && afloat && class.attack > 0.0;
    let air = moves && flies && !building && class.attack > 0.0;
    assert!(!(land && sea), "on land or on water");
    assert!(!(sea && air), "afloat or in the air");
    [land, sea, air]
}

impl World<'_> {
    /// Names the favourites of computer player `player`: the land, sea and air classes, each
    /// kept as it was when the class named is none or not of the type.
    pub(crate) fn name_favorites(&mut self, player: u8, named: [u32; 3]) {
        let slot = usize::from(player);
        assert!(player != 0 && slot < PLAYER_COUNT_MAX, "a computer player");
        let mut accept = [None; 3];
        for (at, id) in named.into_iter().enumerate() {
            let class = u16::try_from(id).ok().filter(|c| {
                self.rules.classes.get(usize::from(*c)).is_some_and(|k| accepted(k)[at])
            });
            accept[at] = class;
        }
        let [land, sea, air] = accept;
        if let Some(computer) = self.computer_state.players[slot].as_mut() {
            computer.favorite = land.or(computer.favorite);
            computer.sea_favorite = sea.or(computer.sea_favorite);
            computer.air_favorite = air.or(computer.air_favorite);
            assert!(land.is_none() || computer.favorite == land, "named");
        } else if accept.iter().any(Option::is_some) {
            // Before the computer players' first step, they wait with the load's picks.
            let epoch = self.player(player).map_or(0, |p| p.epoch);
            let waiting =
                self.computer_state.drawn[slot].unwrap_or(Drawn { epoch, ..Drawn::default() });
            let (land, sea, air) =
                (land.or(waiting.land), sea.or(waiting.sea), air.or(waiting.air));
            self.computer_state.drawn[slot] = Some(Drawn { land, sea, air, ..waiting });
        }
    }

    /// Computer player `player`'s land, sea and air favourites.
    pub(crate) fn favorites(&self, player: u8) -> [Option<u16>; 3] {
        let slot = usize::from(player);
        assert!(slot < PLAYER_COUNT_MAX, "a slot");
        let playing = self.computer_state.players[slot]
            .as_ref()
            .map(|c| [c.favorite, c.sea_favorite, c.air_favorite]);
        let waiting = self.computer_state.drawn[slot].map(|d| [d.land, d.sea, d.air]);
        let found = playing.or(waiting).unwrap_or_default();
        assert!(found.iter().flatten().all(|c| usize::from(*c) < self.rules.classes.len()));
        found
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::world::tests::Fixture;

    /// Each field takes only a class of its own type that moves; one that does not pass, or
    /// none named, leaves the favourite as it was.
    #[test]
    fn a_favorite_is_kept_unless_one_of_its_type_is_named() {
        let mut fixture = Fixture::new();
        // A soldier, a warship, and a building.
        (fixture.classes[1].unit_class, fixture.classes[1].maximum_velocity) = (5, 1.0);
        (fixture.classes[2].unit_class, fixture.classes[2].maximum_velocity) = (6, 1.0);
        (fixture.classes[3].unit_class, fixture.classes[3].maximum_velocity) = (2, 0.0);
        let water = (1..32).find(|c| crate::collision::on_water(*c)).expect("a ship class");
        fixture.classes[2].unit_class = water;
        (fixture.classes[2].hit_points, fixture.classes[2].attack) = (10, 1.0);
        // A sheet of ice: afloat, moving and with hit points, but no attack (the shipped
        // class 706, which a campaign trigger names).
        fixture.classes[4] = crate::classes::Class { attack: 0.0, ..fixture.classes[2] };
        let mut world = fixture.world(1);
        world.name_favorites(1, [2, 1, 1]);
        assert_eq!(world.favorites(1), [None; 3], "none of its type");
        world.name_favorites(1, [1, 2, 0]);
        assert_eq!(world.favorites(1), [Some(1), Some(2), None], "a soldier and a ship");
        world.name_favorites(1, [0, 4, 4]);
        assert_eq!(world.favorites(1), [Some(1), Some(2), None], "ice attacks nobody");
        world.name_favorites(1, [3, 0, 3]);
        assert_eq!(world.favorites(1), [Some(1), Some(2), None], "a building moves nothing");
        world.name_favorites(1, [9000, 9000, 9000]);
        assert_eq!(world.favorites(1), [Some(1), Some(2), None], "no such class");
    }

    /// The unit classes the land test lets through, as its switch reads: 5 to 8, 13, 15, 16, 23
    /// and from 26.
    #[test]
    fn the_land_test_passes_the_switchs_classes() {
        let passed: std::vec::Vec<i32> = (0..30).filter(|c| !super::never_land(*c)).collect();
        assert_eq!(passed, [5, 6, 7, 8, 13, 15, 16, 23, 26, 27, 28, 29]);
        assert!(super::never_land(-1), "no class");
    }
}
