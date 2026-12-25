//! The Farms' effects as an original's file lists them.
//!
//! A Farm has its mesh, and so its stalks, only from its effect (`EEE3DFarm`, kind 0x29,
//! `crate::farm_mesh`). `CreateUnitAtTile` 0061ed60 makes one with every Farm made in play, but
//! nothing makes one for a Farm that a file holds: a load has the effects of its effects chunk
//! (`EEEffectManager::Restore` 004fbf64) and no others. So a Farm the chunk does not name keeps
//! its graphic's model and the body scale its record gave it for good, and shots pass where its
//! stalks would stand (**[sure]**: the lab's scenario 120012, whose file lists none: the
//! effect's update 004e76be never ran, and a citizen's shot missed a finished Farm).
//!
//! - **What a save holds** (`EEE3DFarm::Save` 004e7664, code 0x29): the template 67, the sector
//!   of ten tiles, the Farm's id, the effect's, the frame, the footprint, its middle and two
//!   bytes. Each of the 7,104 records in 49 of the user's saves follows from its Farm alone, and
//!   every Farm has one ([`World::farm_effects`]).
//! - **What a load makes of it** (`RepairPointers` 004e75a1): the meshes again from the map, the
//!   stalks when the Farm is finished, the frame and the radius with them (`BuildGroundMesh`,
//!   004e5c6f to 004e5ca9), and the swing from the start. Only the effect's first update gives the
//!   Farm its mesh and its scale (`SetModel` 005f010d), so in the first tick after a load a shot
//!   still meets the graphic's model.

use crate::units::{FARM, Unit};
use crate::world::World;

/// What the record of one Farm's effect is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FarmEffect {
    /// The Farm's id.
    pub unit: u32,
    /// The low tile of its footprint, and its tiles a side.
    pub low: (u32, u32),
    pub tiles: u32,
    /// The height its mesh stands on: the corner's at the low x and the last row of tiles.
    pub height: f32,
    /// The radius of its ground (`+0x70`).
    pub radius: f32,
    /// Whether its stalks still wait to grow (`+0xb5`, 004e764f): while it is being built.
    pub growing: bool,
}

impl World<'_> {
    /// Gives the Farms of a loaded file the effects it lists: those `listed` answers yes to by
    /// id have theirs from the next update on, and the others never. Only before the first
    /// step after a load.
    pub fn restore_farm_effects(&mut self, listed: &dyn Fn(u32) -> bool) {
        let mut at = 0;
        // Each slot once: the walk goes up.
        while let Some(index) = self.marked_from(crate::rosters::Mark::Farm, at) {
            at = index + 1;
            let unit = self.unit_mut(index);
            if unit.class != FARM {
                continue;
            }
            let bare = !listed(unit.id);
            unit.stalks =
                crate::farm_mesh::Sway { taken: true, ended: bare, bare, ..Default::default() };
            assert!(unit.stalks.sound(), "a swing from the start");
            assert!(at > index, "the walk goes up");
        }
    }

    /// Whether `unit` is a Farm with its effect.
    fn has_farm_effect(&self, unit: &Unit) -> bool {
        let has = unit.class == FARM && !unit.held && !unit.stalks.ended;
        assert!(!has || !unit.stalks.bare, "a bare Farm has none");
        assert!(!has || self.unit(unit.id).is_some(), "a unit of the world");
        has
    }

    /// Farm `id`'s effect as a save writes it; `None` for a Farm without one and for any other
    /// unit.
    pub fn farm_effect(&self, id: u32) -> Option<FarmEffect> {
        let farm = *self.unit(id).filter(|unit| self.has_farm_effect(unit))?;
        let tiles = self.class_of(&farm).tile_size;
        if tiles == 0 {
            return None;
        }
        let low = farm.corner(tiles);
        let kept = self.farm_grounds.of(id).map(|kept| kept.ground.corner(0, tiles - 1));
        let height = match kept {
            Some(height) => height,
            None => self.map().vertex_height(low.0, low.1 + tiles - 1)?,
        };
        // The mesh as its updates leave it, though a load or its fall has taken it for now.
        let whole = Unit { stalks: crate::farm_mesh::Sway::default(), ..farm };
        #[allow(clippy::cast_precision_loss, reason = "fild of a small footprint")]
        let size = tiles as f32;
        let shared = self
            .farm_mesh(&whole)
            .map_or(core::f32::consts::FRAC_1_SQRT_2, |mesh| mesh.model().radius(0));
        let growing = farm.foundation;
        let effect = FarmEffect { unit: id, low, tiles, height, radius: shared * size, growing };
        assert!(effect.height.is_finite(), "a height of the map");
        assert!(effect.radius > 0.0, "a ground to stand on");
        Some(effect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::farm_mesh::{Stalks, Sway};
    use crate::world::tests::Fixture;

    /// A Farm its file lists has its graphic's model for the tick after the load and its mesh
    /// from the first update on; one it does not list never has the mesh, keeps the scale of
    /// its record, and is written without an effect; one laid later has its own.
    #[test]
    fn only_a_listed_farm_has_its_stalks() {
        let mut fixture = Fixture::new();
        while fixture.classes.len() <= usize::from(FARM) {
            fixture.classes.push(fixture.classes[1]);
        }
        fixture.classes[usize::from(FARM)].tile_size = 2;
        let mut world = fixture.world(3);
        let mut table = crate::models::Table::new(&[], &[], &[]);
        table.stalks = Some(Stalks { height: 0.3, rows: 3, swing: 0.05, milliseconds: 100.0 });
        world.models = Some(table);
        let listed = world.spawn(0, FARM, 4.0, 4.0, None).unwrap();
        let bare = world.spawn(0, FARM, 8.0, 4.0, None).unwrap();
        world.restore_farm_effects(&|id| id == listed);
        let read = |world: &World<'_>, id: u32| {
            let farm = *world.unit(id).unwrap();
            (world.farm_mesh(&farm).is_some(), world.farm_body_scale(&farm))
        };
        assert_eq!(read(&world, listed), (false, Some(2.0)), "until its first update");
        assert_eq!(read(&world, bare), (false, None), "none to update");
        world.sway_farms();
        world.sway_farms();
        assert_eq!(read(&world, listed), (true, Some(2.0)));
        assert_eq!(read(&world, bare), (false, None), "never");
        let effect = world.farm_effect(listed).unwrap();
        assert_eq!((effect.unit, effect.low, effect.tiles), (listed, (3, 3), 2));
        assert!(
            (effect.radius - core::f32::consts::SQRT_2).abs() < 1.0e-5,
            "flat ground: {effect:?}"
        );
        assert_eq!(world.farm_effect(bare), None);
        let later = world.spawn(0, FARM, 4.0, 8.0, None).unwrap();
        assert_eq!(world.unit(later).unwrap().stalks, Sway::default());
        assert!(world.farm_effect(later).is_some(), "made with the Farm");
    }
}
