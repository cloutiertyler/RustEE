//! The original's building placement on the sender's selection (`EEMBuildUnit::Execute`
//! 004b3d85, message 0x56; `notes/citizens.md` 7.3), read from the disassembly **[sure]**.
//!
//! The person's interface sends it from placement mode 1 (`FUN_00401a41`): a point (the
//! ghost's, less half the footprint), the building's tech and the Shift flag. `Execute`, on the
//! sender's player:
//!
//! 1. With the selection (`+0x9bc`) leaderless (`GetGroupLeader_004039d7`), nothing.
//! 2. A new active group is built from the selection (`BuildFromSelection_005dd18b` with no
//!    kind: sorted when dirty, `crate::selection_order`; every selected unit in the world with
//!    hit points, each leaving the group it was in), then `KeepOnlyWorkerUnitsInGroup_005de807`
//!    keeps those that take commands (`+0x335`, the port's scripted units), with hit points,
//!    of unit class 6 or 22. With none left, nothing more.
//! 3. The class is the tech's object (the node in the player's tree `+0x9d4`, `+8`, `+0x6c`).
//!    A class that trains Citizens (`UnitMayCast_005befcb` on node 0x432) is refused while the
//!    player has a Citizen producer (`+0xb18`). Then `CanBuildTech` (slot 21: the tech, the
//!    Citizen 0x20, once, with the price, mode 3) and the placement test
//!    (`CanPlaceBuilding_00638d2a(player, class, x, y, 0, 1)`, the point's coordinates each
//!    truncated by `_ftol` 0053ba92) must pass, else nothing more.
//! 4. `CreateBuildingFoundation_0062ef8a` lays the foundation at the same tile
//!    ([`World::lay_foundation`]).
//! 5. For a Granary (0x34) or an Improved Granary (0x2ba), every free farm around it is listed
//!    (`FindFarmInRings_0062fc5f` from step 1, the counter carried), then sorted from the tile
//!    of the new group's leader (`StdSort_004c1114`, [`World::sort_granary_farms`]): finished
//!    farms first, then paid ones, then the nearest.
//! 6. Each member in turn: without Shift the site goes first in its build queue
//!    (`PutSiteFirstInBuildQueue_005e8a3b`); with it the site goes to the back
//!    (`AppendToBuildQueue_005e8b19`) and a member whose head goal (`+0x1f0`) is not a build
//!    (type 4) enters Idle (`SetAction(5000)` and its class's entry). Then, for a granary with
//!    farms listed, member `i` appends farm `i`, and each member past the farms a farm drawn
//!    (`FUN_005531c2(0, farms − 1)`, synchronized).
//! 7. With members left, one is drawn (`FUN_005531c2(0, n − 1)`) for the acknowledgement (the
//!    player's slot 35, the voice: presentation).
//!
//! A member leaving the group during its turn is noted (`FUN_0043ff71`), the loop stays at its
//! place, and after the loop each is put back in the order they left (the group's slot 0x48
//! with 1). Members do leave: `PutSiteFirstInBuildQueue` enters Idle (`SetAction(5000)` and
//! the class's entry) *before* it puts the site in the queue, so a member with at most one goal
//! and no other site queued leaves there (`EEPlayer::OnUnitCreated` 0055c567,
//! [`World::group_leave_idle`]); with Shift the site is appended first, so none does. Leaving
//! and coming back changes only the group's order, which nothing reads but the
//! acknowledgement's pick (presentation; the draw's bound is the group's size, the same after
//! the put back), and the leavers' claims. The port keeps the order's group
//! (`crate::active_groups`) and puts them back the same way ([`World::group_restore`]).

use crate::group_move::MEMBERS_MAX;
use crate::units::GRANARIES;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The building message's type, as the selection's sort knows it.
const BUILD: u8 = 0x56;
/// The citizens' unit classes (`KeepOnlyWorkerUnitsInGroup_005de807`): land citizens and
/// fishing boats.
const WORKER_CLASSES: [i32; 2] = [6, 22];
/// The Citizen's object, the producer `CanBuildTech` is asked for (0x20).
const CITIZEN: u16 = 0x20;
/// The most farms listed around a granary: its eight farm squares.
const FARMS_MAX: usize = 8;

/// The tile of a point's coordinate as `_ftol` (0053ba92) truncates it, or none for a value no
/// tile has (the decoder refuses what is not finite).
fn truncated(bits: u32) -> Option<u16> {
    let value = f32::from_bits(bits);
    if !value.is_finite() || value < 0.0 || value >= f32::from(u16::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
    let tile = value as u16;
    assert!(f32::from(tile) <= value, "toward zero");
    assert!(value - f32::from(tile) < 1.0, "within the tile");
    Some(tile)
}

impl World<'_> {
    /// `EEMBuildUnit::Execute` (004b3d85) for `player`: the building tech `tech` makes, at the
    /// point `(x, y)` (two `f32` as bits), its site queued by the selection's citizens, at the
    /// back with `shift`. See the module.
    pub(crate) fn order_build_unit(
        &mut self,
        player: u8,
        (x, y): (u32, u32),
        tech: i32,
        shift: bool,
    ) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        if self.selection_leader(player).is_none() {
            return;
        }
        self.sort_for(player, BUILD, u32::MAX);
        let mut workers = [0u32; MEMBERS_MAX];
        let count = self.build_workers(player, &mut workers);
        if count == 0 {
            return;
        }
        let workers = &workers[..count];
        self.order_group(player, workers);
        let Some(site) = self.place_ordered(player, (x, y), tech) else { return };
        let site_class = self.unit(site).map(|u| u.class);
        let mut farms = [0u32; FARMS_MAX];
        let mut farm_count = 0usize;
        if site_class.is_some_and(|c| GRANARIES.contains(&c)) {
            let at = self.index_of(site).expect("just laid");
            let mut step = 1u32;
            while farm_count < FARMS_MAX {
                let Some(farm) = self.find_farm_in_rings(at, true, &mut step) else { break };
                farms[farm_count] = self.units()[crate::map::index(farm)].id;
                farm_count += 1;
            }
            self.sort_granary_farms(workers[0], &mut farms[..farm_count]);
        }
        for (at, &index) in workers.iter().enumerate() {
            if shift {
                self.append_site(index, site);
                let unit = self.units()[crate::map::index(index)];
                let builds = matches!(unit.goal.target, crate::behavior::Target::Build { .. });
                if unit.goal.is_some() && !builds {
                    self.enter(index, crate::behavior::action::IDLE);
                }
            } else {
                self.put_site_first(index, site);
            }
            if farm_count > 0 {
                let farm = if at < farm_count {
                    farms[at]
                } else {
                    let last = u32::try_from(farm_count - 1).expect("eight at most");
                    farms[crate::map::index(self.random_integer(0, last))]
                };
                self.append_site(index, farm);
            }
        }
        self.group_restore(player, workers, false);
        let last = u32::try_from(count - 1).expect("a selection's members");
        let drawn = self.random_integer(0, last);
        assert!(drawn <= last, "a member drawn for the acknowledgement");
        assert!(farm_count <= FARMS_MAX, "the farm squares");
    }

    /// The order's group: the selection's units in the world with hit points, in its (sorted)
    /// order, each taken out of its move's group, of which the scripted citizens and fishing
    /// boats stay (`BuildFromSelection_005dd18b`, `KeepOnlyWorkerUnitsInGroup_005de807`). Their
    /// indexes go to `workers`; returns how many.
    fn build_workers(&mut self, player: u8, workers: &mut [u32; MEMBERS_MAX]) -> usize {
        let selected = self.moves.selected.order[usize::from(player)];
        let selected = &selected[..usize::from(self.moves.selected.count[usize::from(player)])];
        let mut count = 0usize;
        for &id in selected {
            let Some(index) = self.owned(player, id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            if !unit.alive || unit.hit_points == 0 {
                continue;
            }
            self.group_leave(index);
            let kind = self.class_of(&unit).unit_class;
            if unit.action != 0 && WORKER_CLASSES.contains(&kind) {
                workers[count] = index;
                count += 1;
            }
        }
        assert!(count <= selected.len(), "workers come from the selection");
        assert!(workers[..count].iter().all(|i| self.units()[crate::map::index(*i)].action != 0));
        count
    }

    /// Steps 3 and 4: the tests, then the foundation laid at the point's tile; its id, or none
    /// when a test refuses.
    fn place_ordered(&mut self, player: u8, (x, y): (u32, u32), tech: i32) -> Option<u32> {
        let found = *crate::techs::find(self.rules.techs, tech)?;
        let class = u16::try_from(found.object).ok()?;
        if self.trains_citizens(class) && self.citizen_producers(player) > 0 {
            return None;
        }
        let limited = crate::can_build::Limited::Both;
        self.can_build_tech(player, (&found, Some(CITIZEN)), 1, true, limited).ok()?;
        let tile = (truncated(x)?, truncated(y)?);
        let placer = self.placer(Some(player), false);
        if !self.can_place(&placer, class, (i32::from(tile.0), i32::from(tile.1)), true) {
            return None;
        }
        let site = self.lay_foundation(player, (class, &found), tile)?;
        assert!(self.unit(site).is_some_and(|u| u.owner == player), "the player's site");
        assert_eq!(found.object, i32::from(class), "the tech's object");
        Some(site)
    }
}

#[cfg(test)]
mod tests;
