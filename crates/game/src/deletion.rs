//! Whether a player may delete a unit: its byte `+0x334` (`notes/calamities.md` 5.1), which
//! `FUN_005ec2c3` returns for `EEMKillUnit::Execute` (004b7ed0) before its test of the last
//! citizen trainer, so a unit whose byte is 0 is not deleted.
//!
//! - **Its class** gives it the byte (`class+0x613`, `dbobjects` 0x248) as it is made
//!   (`EEComplexUnit::Initialize` 005ed24b): 0 for the volcano, ambient props, flares and path
//!   points in the user's data.
//! - **Fire and plague** clear it as they infect a unit (`EEFireFunctor::Infect` 004af994, the
//!   plague's 004afc69) and again on each tick's damage (`EEFireFunctor::ApplyDamage` 004af915,
//!   the plague's 004afc20), and set it back to the class's own as they let the unit go
//!   (their release, slot 11, 004afa3a, from the contagion's update when the unit has no hit
//!   points or its destructor at the calamity's end, `ContagionReleaseInfected_004aee1a`): a
//!   burning or sick unit cannot be deleted to stop the spread.
//! - **The hurricane** clears its storm's every tick once the storm is made
//!   (`EECCHurricane::Update` 004ab020).
//! - **Triggers**: freezing a unit clears it and thawing gives back the class's own
//!   (`EESMEffect::FreezeObject_005af0bb`); ordering objects to an object or an area gives back
//!   the class's own (`OrderObjectToObject_005b1f5b`, `ObjectToObject_005b32cb`).

use crate::world::World;

impl World<'_> {
    /// Unit `index` held from deletion (its byte cleared) when `held`, else given its class's
    /// own byte back.
    pub(crate) fn hold_from_deletion(&mut self, index: u32, held: bool) {
        assert!(index < self.unit_count, "a unit of the table");
        let class = self.units[crate::map::index(index)].class;
        let own = self.rules.classes[usize::from(class)].undeletable;
        let unit = &mut self.units[crate::map::index(index)];
        unit.undeletable = held || own;
        assert!(!held || unit.undeletable, "held means kept");
        assert!(held || unit.undeletable == own, "let go means its class's own");
    }

    /// Unit `id`, when it is in the table, held from deletion or let go (as
    /// [`World::hold_from_deletion`]).
    pub(crate) fn hold_id_from_deletion(&mut self, id: u32, held: bool) {
        let Some(index) = self.index_of(id) else { return };
        self.hold_from_deletion(index, held);
        assert_eq!(self.units[crate::map::index(index)].id, id, "the unit asked for");
    }
}

#[cfg(test)]
mod tests {
    use crate::world::tests::Fixture;

    /// A unit held from deletion is not deleted by its player's command, and one let go is;
    /// a class whose byte is 0 keeps its units even when let go.
    #[test]
    fn a_held_unit_is_not_deleted() {
        let mut fixture = Fixture::new();
        fixture.classes[2].undeletable = true;
        let mut world = fixture.world(1);
        let held = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let prop = world.spawn(1, 2, 6.5, 3.5, None).unwrap();
        assert!(world.unit(prop).unwrap().undeletable, "its class's byte");
        let index = world.index_of(held).unwrap();
        world.hold_from_deletion(index, true);
        let delete = |world: &mut crate::world::World<'_>, unit: u32| world.order_delete(1, unit);
        delete(&mut world, held);
        assert!(world.unit(held).unwrap().alive, "held");
        world.hold_from_deletion(index, false);
        delete(&mut world, held);
        assert!(!world.unit(held).is_some_and(|u| u.alive), "let go, deleted");
        world.hold_id_from_deletion(prop, false);
        delete(&mut world, prop);
        assert!(world.unit(prop).unwrap().alive, "its class keeps it");
    }
}
