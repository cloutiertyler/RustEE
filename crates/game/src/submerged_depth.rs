//! The height submarines and sea animals are made at (`EEUCSubmergedNaval`, unit class 10, and its
//! derived `EEUCSeaAnimal`, 27, which takes these slots unchanged), read from the disassembly
//! (`notes/movement.md` 6.6).
//!
//! - **The height it is made at.** `CreateUnit` (00608748, slot 13) and `CreateUnitAtTile`
//!   (006087d4, slot 12) raise the point to the mesh (slot 1, `ClampAboveTerrain` 0060860e),
//!   make the unit there, then give it its height with `SnapSubmergedHeight_0062a476`: the
//!   class's flight height below the water (`class+0x418`) when the ground along its turned
//!   line (`FUN_0062a199`, [`World::submerged_ground`]) lies below the raised point, else −0.4
//!   (`DAT_00833aec`). Training makes it from the exit point, whose height is 0: in deep water it
//!   dives at once. `CreateUnitAtTile` starts from the tile's own corner vertex, which the ground
//!   is never below, so a trigger's submarine lies just under the surface; and unlike the base
//!   slot (0061ed60) it adds no half tile, so it stands on the tile's low corner.
//!
//! How they sink as they die is `crate::sinking`. The height a file holds for a unit of any kind
//! is put back here too ([`World::restore_height`]).

use crate::world::World;

/// The height over ground no lower than the point it is made at (`DAT_00833aec`).
const SHALLOW: f32 = f32::from_bits(0xbecc_cccd);

const _: () = assert!(SHALLOW < 0.0, "under the surface");

impl World<'_> {
    /// Gives submerged unit `index`, just made, its height (`SnapSubmergedHeight_0062a476`): the
    /// class's depth when the ground under its line lies below `start`, the height of the point
    /// it was made at, raised to the mesh; else [`SHALLOW`].
    pub(crate) fn settle_submerged(&mut self, index: u32, start: f32) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        assert!(crate::submerged::submerged(class.unit_class), "submarines and sea animals only");
        let mesh = self.map().height_at(unit.x, unit.y).unwrap_or(start);
        // `ClampAboveTerrain_0060860e`.
        let start = if start <= mesh { mesh } else { start };
        let ground = self.submerged_ground(&unit, (unit.x, unit.y));
        let z = if ground < start { -class.flight.height } else { SHALLOW };
        self.unit_mut(index).z = z;
        assert!(z.is_finite(), "a height");
        assert!(z < 0.0 || class.flight.height <= 0.0, "under the surface");
    }

    /// The height unit `id`'s record holds (its transformation's, word 11, which
    /// `EEComplexUnit::Restore` 005e191d puts back whole), kept for a complex unit of any kind:
    /// a submarine's own depth, a building's though a neighbour may have levelled the ground
    /// beside it since, a ship's bob, a flier's altitude. A land unit's too, though the ground
    /// under it lies elsewhere, until it first commits a place of its own: its first turn
    /// (`TurnTowardTarget` 0054da82, whose step takes the ground's height at 0054dd21) or step.
    pub(crate) fn restore_height(&mut self, id: u32, z: f32) {
        let Some(index) = self.index_of(id) else { return };
        let unit = self.units()[crate::map::index(index)];
        let complex = crate::units::is_complex(self.class_of(&unit), unit.class);
        if unit.held || !z.is_finite() || !complex {
            return;
        }
        self.unit_mut(index).z = z;
        assert_eq!(unit.id, id, "the unit asked for");
        assert!(unit.alive, "just placed");
    }
}

#[cfg(test)]
mod tests {
    //! The height a submarine is made at, against the instructions of 0062a476.
    use super::*;
    use crate::submerged::SUBMARINE;
    use crate::world::tests::Fixture;

    /// A fixture whose class 1 is a submarine: top speed 2, turning at 4 and 2, depth 1.5.
    fn fixture(unit_class: i32) -> Fixture {
        let mut fixture = Fixture::sized(16);
        let class = &mut fixture.classes[1];
        (class.unit_class, class.maximum_velocity) = (unit_class, 2.0);
        (class.angular_acceleration, class.maximum_angular_velocity) = (4.0, 2.0);
        class.flight.height = 1.5;
        fixture
    }

    /// Made where the point is above the ground around it dives to its class's depth; made on
    /// the ground, it lies at −0.4; moving it keeps its height.
    #[test]
    fn a_made_submarine_takes_its_depth() {
        let mut fixture = fixture(SUBMARINE);
        let mut world = fixture.world(4);
        let id = world.spawn_made(1, 1, (16.5, 16.5)).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.unit(id).unwrap().z, SHALLOW, "its point raised to the mesh");
        world.settle_submerged(index, 0.5);
        assert_eq!(world.unit(id).unwrap().z, -1.5, "the ground below its point");
        world.settle_submerged(index, -3.0);
        assert_eq!(world.unit(id).unwrap().z, SHALLOW, "raised to the mesh first");
        world.restore_height(id, f32::NAN);
        assert_eq!(world.unit(id).unwrap().z, SHALLOW, "no height to restore");
        world.restore_height(id, -1.0);
        world.relocate(index, 17.5, 16.5);
        assert_eq!(world.unit(id).unwrap().z, -1.0, "a move keeps it");
    }

    /// A land unit a file holds at height 0 over ground at -1.5 stands at 0, and takes the
    /// ground's height as it first turns: NeoEE's 01000026 of a generated battle stood at 0
    /// for 9,350 ms over ground at -0.816, and was there from its first turn on.
    #[test]
    fn a_restored_walker_keeps_its_height_until_it_turns() {
        let mut fixture = fixture(5);
        let mut world = fixture.world(4);
        world.map_mut().set_heights((12, 12), (20, 20), -1.5);
        let id = world.spawn(1, 1, 16.5, 16.5, None).unwrap();
        assert_eq!(world.unit(id).unwrap().z, -1.5, "placed on its ground");
        world.restore_height(id, 0.0);
        (0..5).for_each(|_| world.step());
        assert_eq!(world.unit(id).unwrap().z, 0.0, "as the file holds it while it stands");
        world.turn_in_place(world.index_of(id).unwrap());
        assert_eq!(world.unit(id).unwrap().z, -1.5, "its ground's from its first turn");
    }
}
