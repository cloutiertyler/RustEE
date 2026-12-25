//! A gatherer setting off for storage stops to build its owner's unfinished Town Centers and
//! Settlements in sight (`EEUGGather::EnterMoveToStorage` 00610a3d, `notes/citizens.md` 4.2).
//!
//! Unless the gather goal's resource is a Farm, the units around the citizen's tile within its
//! line of sight (`FUN_00636262` with the tile as a whole point and the radius rounded to
//! nearest: the tiles `tile − r ..= tile + r − 1` each way, a unit counting when its footprint
//! corner lies in them) are visited last to first. Each Town Center (object 35) or Settlement
//! (43) of the citizen's owner with hit points that is not finished becomes the gather goal's
//! storage, and a new build goal on it (not the player's, `EEUGBuildRepair_0060bad0` with 0)
//! is pushed in front of the citizen's goals with keep. The class's entry is then run again
//! for the current action (slot 29), which the build goal has no MoveToStorage hook for, so it
//! does nothing more; the citizen walks on in MoveToStorage, whose StorageInRange and
//! StorageDestroyed now ask the build goal (neither holds), so it prepares to move to the site
//! and, by ReacquireGoal, comes to repair it. The gather goal ends in storage mode either way.
//!
//! The order is the region table's, sorted again when a unit wider than a tile is among them
//! (`QueryUnitsAroundPoint_00636262`, `World::units_around_point`). It matters with two such
//! sites in sight: the last visited is built first and kept as the storage.

use super::{Goal, Mode, Target};
use crate::units::FARM;
use crate::world::World;

/// The Town Center (`0x23`) and the Settlement (`0x2b`), the drop sites a gatherer builds.
pub(crate) const TOWN_SITES: [u16; 2] = [35, 43];

/// Sites one storage trip may stop for at most **[port: the original's vector has no bound;
/// each diverts a goal into goal queue 0]**.
const DIVERSIONS_MAX: usize = 64;

impl World<'_> {
    /// MoveToStorage's entry for citizen `index` (00610a3d): the diversions above, then the
    /// gather goal's storage mode.
    pub(super) fn enter_move_to_storage(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Gather { resource, storage, .. } = unit.goal.target else { return };
        let farm = resource.and_then(|r| self.unit(r)).is_some_and(|r| r.class == FARM);
        let mut sites = [0u32; DIVERSIONS_MAX];
        let count = if farm { 0 } else { self.unfinished_town_sites(index, &mut sites) };
        let sites = &sites[..count];
        // The last site visited is the storage the gather goal is left with.
        let storage = sites.last().copied().or(storage);
        self.turn_gather(index, Target::Gather { resource, storage, mode: Mode::Storage });
        for &site in sites {
            let target = self.build_target(site);
            self.push_goal(index, Goal { target, player: false, attempts: 0 }, true);
        }
        let after = self.units()[crate::map::index(index)];
        assert!(sites.is_empty() || matches!(after.goal.target, Target::Build { .. }));
        assert!(!farm || sites.is_empty(), "a farmer never diverts");
    }

    /// The owner's unfinished Town Centers and Settlements with hit points whose footprint
    /// corner lies in citizen `index`'s sight square, in the order they are visited (last to
    /// first); returns how many were written to `sites`.
    fn unfinished_town_sites(&self, index: u32, sites: &mut [u32; DIVERSIONS_MAX]) -> usize {
        let unit = self.units()[crate::map::index(index)];
        let sight = self.kind(unit.owner, unit.class).line_of_sight;
        let (x, y) = unit.tile();
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let point = (x as f32, y as f32);
        let mut listed = [0u32; crate::regions::FOUND_MAX];
        let found = self.units_around_point(point, sight, &mut listed);
        let mut count = 0;
        for at in listed[..found].iter().rev() {
            let other = &self.units()[crate::map::index(*at)];
            let site = other.alive
                && !other.held
                && TOWN_SITES.contains(&other.class)
                && other.owner == unit.owner
                && other.hit_points > 0
                && other.foundation;
            if site {
                crate::room::push("town sites in sight", &mut sites[..], &mut count, other.id);
            }
        }
        assert!(count <= DIVERSIONS_MAX, "a bounded list");
        assert!(sites[..count].iter().all(|s| *s != unit.id), "a citizen is no site");
        count
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Mode, Target};

    /// A gatherer entering MoveToStorage with its owner's unfinished Town Center in sight
    /// (four tiles): the Town Center becomes the gather goal's storage, and a build goal on it,
    /// not the player's, is pushed in front with the gather goal kept behind in storage mode
    /// (00610a3d). Another player's foundation, a finished Town Center and one out of sight
    /// are passed over; a farmer never diverts.
    #[test]
    fn a_gatherer_stops_to_build_an_unfinished_town_center() {
        super::super::with_citizen_script(
            |fixture| {
                fixture.classes[2].line_of_sight = 4.0;
                let town = crate::classes::Class { tile_size: 1, ..fixture.classes[4] };
                fixture.classes.resize(36, crate::classes::Class::default());
                fixture.classes[35] = town;
            },
            |world| {
                let foundation = |world: &mut crate::world::World<'_>, owner, (x, y)| {
                    let id = world.spawn(owner, 35, x, y, Some(1)).unwrap();
                    let at = world.index_of(id).unwrap();
                    world.unit_mut(at).foundation = true;
                    id
                };
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let tree = world.spawn(1, 3, 5.5, 4.5, None).unwrap();
                let site = foundation(world, 0, (6.5, 6.5));
                foundation(world, 1, (3.5, 5.5));
                foundation(world, 0, (8.5, 8.5));
                world.spawn(0, 35, 3.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let gather =
                    Target::Gather { resource: Some(tree), storage: None, mode: Mode::Resource };
                world.unit_mut(index).goal.target = gather;
                world.enter_move_to_storage(index);
                let unit = world.units()[crate::map::index(index)];
                assert_eq!(unit.goal.target, world.build_target(site), "the build goal in front");
                assert!(!unit.goal.player, "not the player's order");
                assert_eq!(unit.queued.len(), 1, "one site only");
                let kept = Target::Gather {
                    resource: Some(tree),
                    storage: Some(site),
                    mode: Mode::Storage,
                };
                assert_eq!(
                    world.goals_queued(&unit)[0].target,
                    kept,
                    "the gather goal waits behind"
                );
            },
        );
    }

    /// Two sites in sight are visited from the region table's last to its first, whatever order
    /// they were made in: the one in the lower cell, made second, is visited last, so it is
    /// built first and kept as the storage.
    #[test]
    fn two_sites_are_visited_from_the_last_cell() {
        super::super::with_citizen_script(
            |fixture| {
                fixture.classes[2].line_of_sight = 4.0;
                let town = crate::classes::Class { tile_size: 1, ..fixture.classes[4] };
                fixture.classes.resize(36, crate::classes::Class::default());
                fixture.classes[35] = town;
            },
            |world| {
                let [far, near] = [(6.5, 6.5), (3.5, 3.5)].map(|(x, y)| {
                    let id = world.spawn(0, 35, x, y, Some(1)).unwrap();
                    let at = world.index_of(id).unwrap();
                    world.unit_mut(at).foundation = true;
                    id
                });
                let citizen = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
                let mut sites = [0u32; super::DIVERSIONS_MAX];
                let index = world.index_of(citizen).unwrap();
                let count = world.unfinished_town_sites(index, &mut sites);
                assert_eq!(&sites[..count], &[far, near]);
            },
        );
    }
}
