//! The object a calamity makes: the hurricane's storm (`SpawnStormUnit_004aad83`) and the
//! volcano's volcano (`EECCVolcano::SpawnVolcano_004ad9c5`), through `CreateCalamityUnit_004a9492`
//! and the class's slot 13 (`EEUnitClass::CreateUnit` 0061eb9d).
//!
//! - **Where.** Both hand the factory the calamity's point less half the object's width on
//!   each axis (class `+0x58c` × 0.5), and `EEComplexUnit::Initialize_005ed24b` then moves an
//!   object wider than a tile by half its width less half a tile. So whatever its width, the
//!   object stands half a tile left of and below the point: the storm on its tile's low corner,
//!   and the volcano, six tiles wide, on the middle of its even footprint.
//! - **How high.** The storm at the height the calamity's `Begin` kept (`+0x64`,
//!   `crate::calamity_begin`), which its own physics then changes. The anti-matter storm is a
//!   helicopter: the factory's last step, slot 30 (`EEUCHelicopter::InitializeUnit` 006047ce,
//!   called at 0061eccb), lifts it from there to its cruise altitude before it first moves. The
//!   hurricane, a ship, keeps the height. The volcano stands 0.9 below that height
//!   (`DAT_00825530`), and, a building its factory neither levels for nor settles
//!   (`EEUCBuilding::CreateUnit` 00600d11, `FlattenGroundUnderBuilding_0061d80b`), a thousandth
//!   higher again (`DAT_00831668`). It stays there, at the top of the mountain, and its lava
//!   is thrown from there.
//! - **Facing.** Slot 13 takes the transformation as it is handed, the identity: yaw 0, where
//!   a unit made on a tile faces π (`crate::factory`).
//! - **Finished.** Both then call `SetConstructionFinished_005eff65(1, 0, 1)`
//!   (`World::gain_finished`).

use crate::calamity::{Calamity, Class, KIND_VOLCANO};
use crate::world::World;

/// How far left of and below its calamity's point an object stands.
const HALF_TILE: f32 = 0.5;
/// How far below the calamity's height the volcano is made (`DAT_00825530`).
const VOLCANO_DROP: f32 = 0.9;
/// How far a building is lifted as it is made (`DAT_00831668`).
const PLACED_LIFT: f32 = 0.001;
const _: () = assert!(VOLCANO_DROP > PLACED_LIFT && PLACED_LIFT > 0.0, "below the height");

impl World<'_> {
    /// Makes the object of `class` for `calamity`, finished; see the module's description.
    /// Returns its id, or `u32::MAX` when it could not be made.
    pub(crate) fn make_calamity_object(&mut self, calamity: &Calamity, class: &Class) -> u32 {
        assert!(calamity.height.is_finite(), "a height");
        let at = (calamity.x - HALF_TILE, calamity.y - HALF_TILE);
        let object = u16::try_from(class.object).ok();
        let made = object.and_then(|o| self.spawn_made(calamity.player, o, at).ok());
        let Some(id) = made else { return u32::MAX };
        let index = self.index_of(id).expect("just made");
        let z = if class.kind == KIND_VOLCANO {
            (calamity.height - VOLCANO_DROP) + PLACED_LIFT
        } else {
            calamity.height
        };
        let unit = self.unit_mut(index);
        (unit.z, unit.yaw) = (z, 0.0);
        // `CreateUnit` keeps no tilt of the ground's in the unit's own pitch and roll, as
        // `CreateUnitAtTile` (0061ed60) does: a storm made on a slope starts level.
        (unit.attitude.pitch, unit.held_tilt) = (0.0, None);
        // The altitude is taken anew, since it is never less than the height handed over
        // (`GetAltitudeAt` 0060440d). Left at the calamity's height, the storm stood farther
        // from its waypoint and sped up a tick too soon (NeoEE, party game 7015, tick 22617).
        let model = crate::physics::model(
            self.class_of(&self.units()[crate::map::index(index)]).unit_class,
        );
        if model == crate::physics::Model::Helicopter {
            self.lift_helicopter(index);
        }
        self.gain_finished(id);
        assert!(id != u32::MAX, "a unit's id");
        assert_eq!(self.units()[crate::map::index(index)].owner, calamity.player, "the caster's");
        id
    }
}

#[cfg(test)]
mod tests {
    use crate::calamity::{Calamity, Class, KIND_HURRICANE};
    use crate::world::tests::Fixture;

    /// A storm of a helicopter's class is made at its cruise altitude, not at the calamity's
    /// height (`InitializeUnit` 006047ce after the factory places it): three tiles over flat
    /// ground, or the calamity's height where that is more. One of another class keeps the
    /// calamity's height.
    #[test]
    fn a_flying_storm_is_made_at_its_cruise_altitude() {
        let class = Class { kind: KIND_HURRICANE, object: 1, ..Class::default() };
        for (unit_class, height, expected) in [(7, 2.0, 3.0), (7, 5.0, 5.0), (4, 2.0, 2.0)] {
            let mut fixture = Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            fixture.classes[1].flight.height = 3.0;
            let mut world = fixture.world(3);
            let calamity = Calamity { player: 1, x: 5.5, y: 5.5, height, ..Calamity::default() };
            let storm = world.make_calamity_object(&calamity, &class);
            let made = world.unit(storm).expect("made");
            assert_eq!(made.z, expected, "class {unit_class} from height {height}");
            let cruise = if unit_class == 7 { expected } else { 0.0 };
            assert_eq!(made.attitude.altitude, cruise, "class {unit_class}, its cruise altitude");
        }
    }

    /// A storm of a helicopter's class made on a slope starts level, though its class tilts with
    /// the ground: `CreateUnit` (0061eb9d) gives the unit no pitch of the ground's, where the
    /// editor's and a map's `CreateUnitAtTile` does. The pitch it flew off with stayed in every
    /// height after it (NeoEE, party game 7015, from tick 22,617).
    #[test]
    fn a_flying_storm_is_made_level_on_a_slope() {
        let class = Class { kind: KIND_HURRICANE, object: 1, ..Class::default() };
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 7;
        fixture.classes[1].tilts = (true, true);
        fixture.classes[1].flight.height = 3.0;
        let mut world = fixture.world(3);
        let side = world.map().side();
        for at in (0..=side).flat_map(|y| (0..=side).map(move |x| (x, y))) {
            let height = if at.0 + at.1 > 10 { 1.0 } else { 0.0 };
            assert!(world.map_mut().restore_height(at.1 * (side + 1) + at.0, height));
        }
        let placed = world.spawn_made(1, 1, (5.0, 5.0)).expect("placed as a map places it");
        assert_ne!(world.unit(placed).expect("made").attitude.pitch, 0.0, "the ground tilts");
        let calamity = Calamity { player: 1, x: 5.5, y: 5.5, height: 2.0, ..Calamity::default() };
        let storm = world.make_calamity_object(&calamity, &class);
        let made = world.unit(storm).expect("made");
        assert_eq!((made.attitude.pitch, made.held_tilt), (0.0, None), "level");
    }
}
