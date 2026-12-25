//! The standing ships a ship's tile search goes round (`notes/movement.md` 2.4.1): when a path
//! search starts, its goal blocks, in the search's passability cache, the tiles its unit avoids
//! (`crate::behavior::repath`) and, for a ship, the tiles under the ships standing in contact
//! with it.
//!
//! **When.** Both pathfinding goals' `Prepare` (the full search's 0041d3e5, the bounded one's
//! 00412948, through the base's 0041d5f3) call their slot 4 (0041d412), which asks slot 5
//! (`EEAIAStarPathfindingGoalBase::CollectPathBlockers` 0041d73a) for the list and marks each
//! tile blocked (`EEAIAStarStorage::MarkTile` 0042034e). `Prepare` runs once, as the machine
//! starts (`RunSearch_004a4fe1`), so a search cut into slices keeps the list it began with.
//!
//! **Who.** Slot 5 copies the unit's avoided tiles (`u+0x194`), then for a class on water
//! (`class+0x5d4` bit 2) walks its contact list (`u+0xc4`, newest first) through
//! `IsPathBlocker_0041d8a7`: a contact standing still (speed `+0x238` exactly 0), on water, not
//! the unit itself, submerged (unit class 10 or 27) exactly when the unit is, and not of the
//! unit's own group (`+0x1c8`) unless it is an aircraft carrier (objects 0x7e and 0x7f, read
//! from the group's convoy staying round them) blocks.
//!
//! **What.** `CollectBlockerTiles_0041d920` takes a contact whose class's sphere
//! (`class+0x474`) is at least the unit's, or which is still waiting out a head-on meeting
//! (`+0x320` later than the clock, `crate::head_on`): the tiles of its turned line or footprint
//! (`ListUnitFootprintTiles_0063305a`) with its sphere widened by 1, or by 2 in the local
//! search round an obstacle (the goal's `+0xa2`, `DAT_00825784`), each once, less the search's
//! goal tile. `EEAIPathBlockerCollector` (0041d812) only keeps the tiles already listed out,
//! which marking a tile twice does not need.

use crate::behavior::repath::AVOID_TILES_MAX;
use crate::units::Unit;
use crate::world::World;

/// How much wider than its sphere a blocker is in a search, and in the local search round an
/// obstacle (`fld1` at 0041d977, `DAT_00825784`).
const WIDENING: f32 = 1.0;
const LOCAL_WIDENING: f32 = 2.0;
/// The submerged unit classes (`class+0x4b4` 10 and 27).
const SUBMERGED: [i32; 2] = [10, 27];
/// The contacts the port looks at: more than the units that fit round one ship **[port]**.
const CONTACTS_MAX: usize = 1024;

const _: () = assert!(LOCAL_WIDENING > WIDENING && WIDENING > 0.0);
const _: () = assert!(CONTACTS_MAX <= AVOID_TILES_MAX, "a tile at least each");

impl World<'_> {
    /// Adds to `out`, holding `count` tiles, those under the ships that block unit `index`'s
    /// search toward `goal` as it starts (module docs); returns how many it holds then. `local`
    /// says the search is the one round an obstacle. Sorted and each once, as `out` was.
    pub(crate) fn add_ship_blockers(
        &self,
        index: u32,
        (goal, local): ((u32, u32), bool),
        out: &mut [(u16, u16); AVOID_TILES_MAX],
        count: usize,
    ) -> usize {
        assert!(count <= out.len(), "a list within its room");
        let unit = &self.units()[crate::map::index(index)];
        if !crate::collision::on_water(self.class_of(unit).unit_class) {
            return count;
        }
        let mut contacts = [0u32; CONTACTS_MAX];
        let listed = self.contacts_of(index, &mut contacts);
        let widening = if local { LOCAL_WIDENING } else { WIDENING };
        let side = self.map().side();
        let mut held = count;
        for &other in &contacts[..listed] {
            let ship = self.units()[crate::map::index(other)];
            if !self.blocks_ship(unit, &ship) {
                continue;
            }
            self.footprint_shape(&ship, widening).each_tile(&mut |(x, y)| {
                let tile = (u32::try_from(x), u32::try_from(y));
                let (Ok(x), Ok(y)) = tile else { return };
                if x < side && y < side && (x, y) != goal {
                    let tile = (u16::try_from(x).expect("map"), u16::try_from(y).expect("map"));
                    crate::room::push("tiles a search avoids", &mut out[..], &mut held, tile);
                }
            });
        }
        let kept =
            if held == count { count } else { crate::behavior::repath::sort_once(out, held) };
        assert!(kept <= held, "only duplicates go");
        kept
    }

    /// Whether the contact `ship` blocks `unit`'s search (`IsPathBlocker_0041d8a7`, and the
    /// size test of `CollectBlockerTiles_0041d920`).
    fn blocks_ship(&self, unit: &Unit, ship: &Unit) -> bool {
        assert_ne!(unit.id, ship.id, "a contact is another unit");
        let (own, class) = (self.class_of(unit), self.class_of(ship));
        let submerged = |kind: i32| SUBMERGED.contains(&kind);
        let stands = ship.speed == 0.0
            && crate::collision::on_water(class.unit_class)
            && submerged(class.unit_class) == submerged(own.unit_class);
        if !stands || grouped_with(unit.group, ship) {
            return false;
        }
        let wide = own.inner_collision_sphere <= class.inner_collision_sphere;
        assert!(class.inner_collision_sphere.is_finite(), "a class's sphere");
        wide || ship.head_on_until > self.milliseconds()
    }
}

/// Whether `ship` sails in the group `group` (`u+0x1c8`), as the sea searches ask: a carrier
/// never counts as one's own company (objects 0x7e and 0x7f).
pub(crate) fn grouped_with(group: u16, ship: &Unit) -> bool {
    let same = ship.group != crate::active_groups::NO_GROUP && ship.group == group;
    let company = same && !crate::graphical_goals::CARRIERS.contains(&ship.class);
    assert!(!company || group != crate::active_groups::NO_GROUP, "a group's own");
    assert!(same || !company, "company is of the same group");
    company
}

#[cfg(test)]
mod tests {
    //! Ships laid on the fixture's water by hand, with the tiles 0063305a lists for them.
    extern crate std;
    use super::{AVOID_TILES_MAX, grouped_with};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// Class 1 a ship (unit class 4) of sphere 1, class 2 a submarine (10) and class 3 a small
    /// ship of sphere 0.5, all on a path.
    fn ships() -> Fixture {
        let mut fixture = Fixture::sized(32);
        for (class, kind, sphere) in [(1, 4, 1.0), (2, 10, 1.0), (3, 4, 0.5)] {
            let ship = &mut fixture.classes[class];
            (ship.unit_class, ship.inner_collision_sphere) = (kind, sphere);
            (ship.path_obstacle, ship.tile_size) = (true, 1);
        }
        fixture
    }

    /// A ship of `class` at `(x, y)` facing +y; its slot.
    fn place(world: &mut World<'_>, class: u16, (x, y): (f32, f32)) -> u32 {
        let id = world.spawn(1, class, x, y, None).expect("room");
        let index = world.index_of(id).expect("its slot");
        world.unit_mut(index).yaw = 0.0;
        index
    }

    /// What unit `index`'s search toward `goal` finds blocked.
    fn blocked(world: &World<'_>, index: u32, goal: (u32, u32), local: bool) -> Vec<(u16, u16)> {
        let mut out = [(0, 0); AVOID_TILES_MAX];
        let count = world.add_ship_blockers(index, (goal, local), &mut out, 0);
        out[..count].to_vec()
    }

    /// A standing ship of sphere 1 facing +y beside another: its line is its sphere plus 1, so
    /// from 1 ahead of (33.5, 32.5) to 1 behind, tiles (33, 31) to (33, 33); plus 2 in the
    /// local search, 1.5 each way, the same three and one more. The goal's tile is left out.
    #[test]
    fn a_standing_ship_blocks_its_widened_line() {
        let mut fixture = ships();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32.5, 32.5));
        let other = place(&mut world, 1, (33.5, 32.5));
        let mut contacts = [0; 4];
        assert_eq!(world.contacts_of(mover, &mut contacts), 1, "in contact");
        assert_eq!(blocked(&world, mover, (50, 50), false), [(33, 31), (33, 32), (33, 33)]);
        assert_eq!(blocked(&world, mover, (33, 33), false), [(33, 31), (33, 32)], "not the goal");
        let wide = blocked(&world, mover, (50, 50), true);
        assert!(wide.len() > 3 && wide.contains(&(33, 34)), "half of three each way: {wide:?}");
        world.unit_mut(other).speed = 0.1;
        assert!(blocked(&world, mover, (50, 50), false).is_empty(), "under way");
    }

    /// Other depths, smaller ships and the unit's own group do not block; a smaller one does
    /// while it waits out a head-on meeting, and a carrier of the group does.
    #[test]
    fn small_ships_other_depths_and_the_group_do_not_block() {
        let mut fixture = ships();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32.5, 32.5));
        place(&mut world, 2, (33.5, 32.5));
        let goal = (50, 50);
        assert!(blocked(&world, mover, goal, false).is_empty(), "a submarine");
        let small = place(&mut world, 3, (31.5, 32.5));
        assert!(blocked(&world, mover, goal, false).is_empty(), "a small ship");
        world.unit_mut(small).head_on_until = world.milliseconds() + 1;
        assert!(!blocked(&world, mover, goal, false).is_empty(), "waiting");
        (world.unit_mut(mover).group, world.unit_mut(small).group) = (1, 1);
        assert!(blocked(&world, mover, goal, false).is_empty(), "its own group");
        let mut carrier = world.units()[crate::map::index(small)];
        assert!(grouped_with(1, &carrier) && !grouped_with(2, &carrier));
        carrier.class = crate::graphical_goals::CARRIERS[0];
        assert!(!grouped_with(1, &carrier), "a carrier is gone round");
        (world.unit_mut(mover).group, world.unit_mut(small).group) = (0, 0);
        assert!(!grouped_with(0, &world.units()[crate::map::index(small)]), "no group");
    }

    /// A search round a standing ship: straight up the column it stands across, the path leaves
    /// the line's tiles out, where it would go through them with the ship under way.
    #[test]
    fn a_search_goes_round_the_standing_ship() {
        let mut fixture = ships();
        let mut world = fixture.world(1);
        let mover = place(&mut world, 1, (32.5, 32.5));
        let other = place(&mut world, 1, (32.5, 33.5));
        let mut path = [(0, 0); crate::paths::PATH_TILES];
        let length = world.find_local_path(mover, (32, 32), (32, 40), &mut path);
        assert!(length > 8, "a way round");
        let listed = blocked(&world, mover, (32, 40), true);
        let crosses = |path: &[(u32, u32)]| {
            path[1..].iter().any(|(x, y)| {
                listed.contains(&(u16::try_from(*x).unwrap(), u16::try_from(*y).unwrap()))
            })
        };
        assert!(!listed.is_empty() && !crosses(&path[..crate::map::index(length)]));
        world.unit_mut(other).speed = 0.1;
        let length = world.find_local_path(mover, (32, 32), (32, 40), &mut path);
        assert_eq!(length, 9, "straight through a ship under way");
    }
}
