//! Each player's selection as the simulation keeps it (`EESelectedGroup`, `EEPlayer+0x9bc`),
//! and its order when an order builds groups from it (`SortGroupUnitsIfDirty_005f95d3`,
//! `notes/movement.md` 4.1.5).
//!
//! **The vector.** The original's selection is lockstep state: every peer runs the selection
//! messages. A unit joins through the selection's slot 1 (005f9375, `EESelectedGroup::AddUnit`
//! 005f9329 with its flag 1), which appends it and sets `+0x44`, the dirty flag; every path
//! adds through it (select units 0x4e and add units 0x4f through `SelectUnits_0055b3fb` and
//! `AddUnitsToSelection_00554887`, select unit 0x48 and its kin through
//! `AddUnitToSelection_00554e85`, select these units 0x96, a saved group's add 0x82 and select
//! 0x84 through `SetFromPlacedUnits_005f652a`), each only for a unit not yet in it. A unit
//! leaves through slot 10, erased in place, and the flag stays. `Clear` (slot 9, 005f94e4)
//! empties it and clears the flag, but a cleared selection is empty and the next unit sets the
//! flag again, so the flag reads the same as "a unit was added since the last sort". The
//! player's upkeep sweeps it (`EESelectedGroup::RemoveInvalidUnits` 005f960d, from
//! `EEPlayer::UpdateUpkeep` 0055c802 before the active groups): a member stays with any one of
//! three, being in the world (`+0x2b`), standing on a tile (`+0x14`) or being an airplane (unit
//! class 3) held by a container. A unit aboard a transport is still in the world, so the sweep
//! leaves it: boarding takes a unit out of the selection (`TakeUnitOffMap_005ef8a8`,
//! `World::leaves_selections`), but one selected while it is aboard stays selected.
//!
//! The port keeps the vector ([`Selected`]) from the selection's changes as the world receives
//! them, `Action::Select` and `Action::Unselect`: the app sends them as its selection changes,
//! and the original's selection messages decode to them (`lockstep::original_orders`). A unit
//! is appended only when it is the player's own, as `AddUnitToSelection` takes only the
//! player's own.
//!
//! **The dying stay, the rotting leave.** `+0x2b` is `mIsValid`, clear only from a unit's
//! deletion on, and a kill (00616c31) takes nothing out of a selection. So a body stays selected
//! while it is Dying and ResourcesRotting, and leads the selection when it is first: a move onto
//! a building then goes to the edge nearest the body (`World::point_off_footprint`). As it
//! enters UnitRotting (6002, `EEUnitClass::EnterAction` 0061b25e) it leaves its owner's
//! selection (`RemoveUnitFromSelection_00559e80`, `World::rotting_leaves_selection`): a load
//! ordered by a player whose only selected unit has got so far does nothing (mixed game 5002,
//! tick 11,207). A message can still select a body that rots, and only its deletion or another
//! message takes that one out.
//! The groups leave it out by its hit points.
//!
//! **What never rots stays.** Deleting a unit clears `+0x2b` alone (00628b8e) and leaves its tile
//! `+0x14`, so the sweep's second test keeps every unit deleted where it stood. An unfinished
//! building goes from Dying to Dead without UnitRotting: once its player deletes it, it stays
//! selected, and leads, until a message changes the selection. So a load that names another
//! unit still runs with only the deleted site selected (mixed game 5089, tick 6,837). Only a
//! unit deleted off the map leaves in the sweep.
//!
//! **The sort.** `BuildFromSelection_005dd18b` with `param_3` 0 first calls
//! `SortGroupUnitsIfDirty_005f95d3`: with the flag set, `std::sort` (`FUN_005f9c29`) with the
//! comparator `FUN_005f91bc`, then the flag cleared. The orders that call it so are the move
//! (004b9d7b), gather (004b6cbe), build (004b3d85), build wall (004b420a), repair (004bb27c),
//! patrol (004ba255), add patrol point (004b2f61), attack ground (004b35b1), drop off
//! (004b586f) and smart farmers (004be8b4), each only past its own tests ([`World::sort_for`]).
//! The move sorts in its own run ([`World::selection_order`]), and so do the orders run on the
//! selection's list (`World::execute_listed`, since 2026-12-14) and the build; the decoder of the
//! original's messages also sends `Action::SortSelection` ahead of their members' actions,
//! which leaves the run's own sort nothing to do, and is the only sort of the orders the port
//! lacks.
//!
//! **The comparator** (`FUN_005f91bc`, `a` before `b`): of one class (`u+0x2c`), a unit whose
//! hit points over its stats' maximum (`+0x144`) are above 0.1 (`00831634`) before one at or
//! below it, else the lower id (`u+0x24`); of two classes, the shorter range (stats `+0x9c`),
//! then, when neither class fights hand to hand (`class+0x61a`), the smaller scale (stats
//! `+0x98`), else the stronger attack (stats `+0xd8`), and last the lower object id
//! (`class+0x4b8`). It orders any two units but, across a hand-to-hand class and others, not
//! always transitively, so the sort is the library's own (`crate::stl_sort`) and its result can
//! depend on the order the units were selected in.

use crate::behavior::Target;
use crate::group_move::MEMBERS_MAX;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The ratio of hit points to the maximum at or below which a unit sorts after the healthy
/// (`DAT_00831634`).
const WOUNDED: f32 = f32::from_bits(0x3dcc_cccd);
/// The path point (object 0xdf), which neither patrol order sorts for.
const PATH_POINT: u16 = 0xdf;
/// Unit class 3: airplanes, which an order's list may name while they are held.
const AIRPLANE: i32 = 3;

/// The orders whose `Execute` sorts the selection (`BuildFromSelection_005dd18b` with
/// `param_3` 0), by message type: gather, build, repair, build wall, drop off, add patrol
/// point, patrol, smart farmers, attack ground; and the move, which sorts in its own run.
pub const SORTING_ORDERS: [u8; 10] = [0x4d, 0x51, 0x56, 0x57, 0x59, 0x61, 0x72, 0x73, 0x8f, 0x9f];
/// The move's message type (`EEMPathTo`).
const MOVE: u8 = 0x4d;

/// Each player's selection in the original's order (`EESelectedGroup`'s vector) and its
/// dirty flag (`+0x44`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selected {
    pub(crate) order: [[u32; MEMBERS_MAX]; PLAYER_COUNT_MAX],
    pub(crate) count: [u16; PLAYER_COUNT_MAX],
    pub(crate) dirty: [bool; PLAYER_COUNT_MAX],
}

impl Selected {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: Selected = Selected {
        order: [[0; MEMBERS_MAX]; PLAYER_COUNT_MAX],
        count: [0; PLAYER_COUNT_MAX],
        dirty: [false; PLAYER_COUNT_MAX],
    };

    /// What decides later play (`crate::world::fields`): each player's selection, up to its
    /// count, and its dirty flag.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Selected { order, count, dirty } = self;
        let selections: [&[u32]; PLAYER_COUNT_MAX] = core::array::from_fn(|at| self.of(at));
        assert_eq!(order.len(), selections.len(), "a selection a player");
        assert!(selections.iter().zip(count).all(|(s, c)| s.len() == usize::from(*c)));
        (selections, dirty)
    }

    /// Player `player`'s selection, in its order.
    pub(crate) fn of(&self, player: usize) -> &[u32] {
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(self.count[player]) <= MEMBERS_MAX, "a bounded selection");
        &self.order[player][..usize::from(self.count[player])]
    }

    /// Appends `id` to `player`'s selection unless it is there; true when it joined. The game stops
    /// when the selection is full.
    fn append(&mut self, player: usize, id: u32) -> bool {
        assert!(player < self.count.len(), "a slot of the list");
        let count = usize::from(self.count[player]);
        if self.of(player).contains(&id) {
            return false;
        }
        crate::room::place("units a player selected", count, MEMBERS_MAX);
        self.order[player][count] = id;
        self.count[player] += 1;
        assert_eq!(self.of(player).last(), Some(&id), "at the end");
        assert_eq!(usize::from(self.count[player]), count + 1, "one more");
        true
    }

    /// Erases `id` from `player`'s selection, the rest kept in order.
    fn erase(&mut self, player: usize, id: u32) {
        assert!(player < self.count.len(), "a slot of the list");
        let count = usize::from(self.count[player]);
        let Some(at) = self.of(player).iter().position(|u| *u == id) else { return };
        self.order[player].copy_within(at + 1..count, at);
        self.count[player] -= 1;
        assert!(!self.of(player).contains(&id), "erased");
        assert_eq!(usize::from(self.count[player]), count - 1, "one fewer");
    }
}

impl World<'_> {
    /// Unit `id` joins `player`'s selection (slot 1): appended, the flag set, when it is the
    /// player's own, not deleted and not there yet; a body still lying there joins too.
    pub(crate) fn selection_add(&mut self, player: u8, id: u32) {
        let own = self.selection_unit(id).is_some_and(|u| u.owner == player && !u.deleted);
        let player = usize::from(player);
        if own && self.moves.selected.append(player, id) {
            self.moves.selected.dirty[player] = true;
            self.moves.formations.forget_saved(player);
        }
        assert!(!own || self.moves.selected.count[player] > 0, "a selection with a unit");
        assert!(!own || self.moves.selected.of(player).contains(&id), "selected");
    }

    /// Unit `id` leaves `player`'s selection (slot 10, 005f9502); the flag stays, and the saved
    /// group it came from is forgotten, whether it held the unit or not.
    pub(crate) fn selection_remove(&mut self, player: u8, id: u32) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let dirty = self.moves.selected.dirty[usize::from(player)];
        self.moves.selected.erase(usize::from(player), id);
        self.moves.formations.forget_saved(usize::from(player));
        assert_eq!(self.moves.selected.dirty[usize::from(player)], dirty, "the flag stays");
        assert!(!self.moves.selected.of(usize::from(player)).contains(&id), "out of it");
    }

    /// Whether unit `id` stays in a selection through the upkeep's sweep (005f960d): not yet
    /// deleted (`+0x2b`, so a body stays until it rots, and so does a unit held off the map), or
    /// deleted on its tile, whose `+0x14` its deletion leaves (00628b8e); and still the
    /// player's own (a unit changing hands leaves every selection at once,
    /// `ChangeUnitOwner_00638670`).
    fn stays_selected(&self, player: u8, id: u32) -> bool {
        let Some(unit) = self.selection_unit(id) else { return false };
        let stays = (!unit.deleted || !unit.held) && unit.owner == player;
        assert!(!stays || !unit.deleted || !unit.held, "deleted off the map, it leaves");
        assert!(!stays || unit.owner == player, "the player's own");
        stays
    }

    /// Whether unit `id`, named by an order's list, is taken as selected when the world's
    /// selection lacks it: one that stays, but not one held off the map, unless an airplane. A
    /// list read from the original's messages can still name a unit that has boarded since it
    /// was selected, which left the original's selection as it boarded.
    fn joins_as_listed(&self, player: u8, id: u32) -> bool {
        let Some(unit) = self.selection_unit(id) else { return false };
        let airplane = self.class(unit.class).is_some_and(|c| c.unit_class == AIRPLANE);
        let there = !unit.deleted && (!unit.held || airplane);
        let joins = there && self.stays_selected(player, id);
        assert!(!joins || unit.owner == player, "the player's own");
        assert!(!joins || !unit.held || airplane, "on the map, or a parked airplane");
        joins
    }

    #[cfg(test)]
    /// Every player's selection drops the units that no longer stay (005f960d, in each
    /// player's upkeep before its active groups).
    pub(crate) fn sweep_selections(&mut self) {
        for player in 0..PLAYER_COUNT_MAX {
            self.sweep_selection(u8::try_from(player).expect("a slot"));
        }
        self.sweep_viewed();
        assert!(self.moves.selected.count.iter().all(|c| usize::from(*c) <= MEMBERS_MAX));
    }

    /// Player `owner`'s selection drops the units that no longer stay (005f960d, first in its
    /// upkeep).
    pub(crate) fn sweep_selection(&mut self, owner: u8) {
        let player = usize::from(owner);
        let count = usize::from(self.moves.selected.count[player]);
        let mut kept = 0;
        for at in 0..count {
            let id = self.moves.selected.order[player][at];
            if self.stays_selected(owner, id) {
                self.moves.selected.order[player][kept] = id;
                kept += 1;
            }
        }
        self.moves.selected.count[player] = u16::try_from(kept).expect("a bounded selection");
        if kept < count {
            self.moves.formations.forget_saved(player); // Slot 10 for each.
        }
        assert!(kept <= count, "a sweep only takes away");
        assert!(player < PLAYER_COUNT_MAX, "a player slot");
    }

    /// The selection's first unit (`GetGroupLeader_004039d7`): the vector's first, a
    /// body still lying there too, and a unit deleted on its tile. The original's sweep runs in
    /// the upkeep, so a unit held since, or selected aboard in the same tick's messages, is
    /// still first here.
    pub(crate) fn selection_leader(&self, player: u8) -> Option<u32> {
        let mut leader = self.moves.selected.of(usize::from(player)).iter().copied();
        let leads = |id: u32| self.selection_unit(id).is_some_and(|unit| unit.owner == player);
        let leader = leader.find(|id| leads(*id));
        assert!(leader.is_none_or(|id| self.selection_unit(id).is_some()), "a unit there");
        assert!(leader.is_none_or(leads), "the player's own");
        leader
    }

    /// Puts `units`, `player`'s selection as a peer or the interface holds it, in the order a
    /// saved group takes them in (`SaveSelectionAsGroup_005f9097`, which sorts the selection
    /// first when a unit joined it since its last sort): the world's own order when it holds
    /// the same units and has them sorted, else sorted now. The interface's may be longer than
    /// the world keeps.
    pub fn saved_group_order(&self, player: u8, units: &mut [u32]) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let held = self.moves.selected.of(usize::from(player));
        let same = held.len() == units.len() && held.iter().all(|id| units.contains(id));
        if same && !self.moves.selected.dirty[usize::from(player)] {
            units.copy_from_slice(held);
        } else {
            crate::stl_sort::sort_any_order(units, &|a, b| self.selection_before(*a, *b));
        }
        assert!(!same || units.iter().all(|id| held.contains(id)), "the same units");
    }

    /// `SortGroupUnitsIfDirty_005f95d3`: with the flag set, the selection is sorted and the
    /// flag cleared.
    pub(crate) fn sort_if_dirty(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let player = usize::from(player);
        if !self.moves.selected.dirty[player] {
            return;
        }
        let mut order = self.moves.selected.order[player];
        let count = usize::from(self.moves.selected.count[player]);
        self.sort_selection(&mut order[..count]);
        self.moves.selected.order[player] = order;
        self.moves.selected.dirty[player] = false;
        assert!(!self.moves.selected.dirty[player], "sorted");
        assert_eq!(usize::from(self.moves.selected.count[player]), count, "the same units");
    }

    /// An order of message type `order` on `player`'s selection, aimed at unit `target` (or
    /// `u32::MAX`), reaching `BuildFromSelection_005dd18b` with `param_3` 0 sorts it when
    /// dirty. Each `Execute` first needs the selection's leader and its own tests: gather
    /// (004b6cbe) a target with a resource left (`+0x40` above 0); repair (004bb27c), drop
    /// off (004b586f) and smart farmers (004be8b4) a target found (`FindUnitById_0053b889`,
    /// then an `EEUnit`); patrol (004ba255) a target and a leader that is not the path point;
    /// add patrol point (004b2f61) a leader that is not the path point and does not patrol
    /// already (its goal `+0x1f0` a patrol); build, build wall, attack ground and the move
    /// nothing more. Patrol with −1, for the leader's town, finds no target here: its run
    /// (`World::execute_patrol`) finds the town's point and sorts for itself.
    pub(crate) fn sort_for(&mut self, player: u8, order: u8, target: u32) {
        if usize::from(player) >= PLAYER_COUNT_MAX || !SORTING_ORDERS.contains(&order) {
            return;
        }
        let Some(leader) = self.selection_leader(player).and_then(|id| self.selection_unit(id))
        else {
            return;
        };
        let found = self.look_up(target).copied();
        let sorts = match order {
            0x51 => found.is_some_and(|t| t.amount > 0),
            0x57 | 0x61 | 0x8f => found.is_some(),
            0x73 => found.is_some() && leader.class != PATH_POINT,
            0x72 => {
                let patrols = matches!(leader.goal.target, Target::Patrol { .. });
                leader.class != PATH_POINT && !patrols
            }
            _ => true,
        };
        if sorts {
            self.sort_if_dirty(player);
        }
        assert!(!sorts || !self.moves.selected.dirty[usize::from(player)], "sorted when it sorts");
    }

    /// The members of `player`'s move (`listed`, the decoder's or the app's list) in its
    /// selection's order, into `out`, and the leader Execute reads before the sort. A listed
    /// unit the selection lacks that would stay in it joins first, as an added unit **[port:
    /// a move whose selection was never sent, as the world's own tests give it]**; then the
    /// selection sorts when dirty, and the members are the selection's units the move lists,
    /// in its order. Returns how many, and the leader.
    pub(crate) fn selection_order(
        &mut self,
        player: u8,
        listed: &[u32],
        out: &mut [u32; MEMBERS_MAX],
    ) -> (usize, Option<u32>) {
        self.selection_listed(player, listed, out, true)
    }

    /// [`World::selection_order`], sorting the selection first only when `sorts`: the orders
    /// whose `BuildFromSelection_005dd18b` takes `param_3` 1 (unload, attack unit, explore,
    /// heal) leave it unsorted.
    pub(crate) fn selection_listed(
        &mut self,
        player: u8,
        listed: &[u32],
        out: &mut [u32; MEMBERS_MAX],
        sorts: bool,
    ) -> (usize, Option<u32>) {
        assert!(listed.len() <= MEMBERS_MAX, "the {} units an order lists fit", listed.len());
        for &id in listed {
            if self.joins_as_listed(player, id) {
                self.selection_add(player, id);
            }
        }
        let leader = self.selection_leader(player);
        if sorts {
            self.sort_for(player, MOVE, u32::MAX);
        }
        let mut at = 0;
        for &id in self.moves.selected.of(usize::from(player)) {
            if listed.contains(&id) {
                out[at] = id;
                at += 1;
            }
        }
        assert!(at <= listed.len(), "only the listed units");
        assert!(leader.is_none_or(|id| self.selection_unit(id).is_some()), "a leader there");
        (at, leader)
    }

    /// Sorts `ids` by [`World::selection_before`] as the library's `std::sort` does
    /// (`FUN_005f9c29`, [`crate::stl_sort`]). The comparison is not always a strict weak order:
    /// two classes compare by scale when neither fights hand to hand and by attack when either
    /// does, so a hand-to-hand class and two others can each go before the next in a cycle,
    /// and then the library's steps, not the order, decide the result. Ids of no unit go last,
    /// as they were.
    fn sort_selection(&self, ids: &mut [u32]) {
        let count = ids.len();
        crate::stl_sort::sort_any_order(ids, &|a, b| self.selection_before(*a, *b));
        assert_eq!(ids.len(), count, "the same units");
        assert!(count <= MEMBERS_MAX, "a bounded selection");
    }

    /// Whether unit `a` sorts before unit `b` in a selection (`FUN_005f91bc`, the module's
    /// notes). A unit that is not in the table sorts after every one that is.
    pub(crate) fn selection_before(&self, a: u32, b: u32) -> bool {
        let (Some(first), Some(second)) = (self.selection_unit(a), self.selection_unit(b)) else {
            return self.selection_unit(a).is_some() && self.selection_unit(b).is_none();
        };
        let (first_stats, second_stats) = (self.class_of(&first), self.class_of(&second));
        let healthy = |hit_points: u32, maximum: u32| {
            #[allow(clippy::cast_precision_loss, reason = "`fild` of the counts")]
            let ratio = hit_points as f32 / maximum as f32;
            // Above the bound; an unordered ratio counts as above (`fcomp`, `jp` not taken).
            ratio.partial_cmp(&WOUNDED).is_none_or(|o| o == core::cmp::Ordering::Greater)
        };
        if first.class == second.class {
            let (a_healthy, b_healthy) = (
                healthy(first.hit_points, first_stats.hit_points),
                healthy(second.hit_points, second_stats.hit_points),
            );
            if a_healthy != b_healthy {
                return a_healthy;
            }
            return first.id < second.id;
        }
        let (a_range, b_range) = (first_stats.range, second_stats.range);
        if a_range != b_range {
            return a_range < b_range;
        }
        let melee = self.base_melee(first.class) || self.base_melee(second.class);
        let (a_key, b_key) = if melee {
            (second_stats.attack, first_stats.attack)
        } else {
            (first_stats.model_scale, second_stats.model_scale)
        };
        if a_key != b_key {
            return a_key < b_key;
        }
        assert_ne!(first.class, second.class, "two classes");
        first.class < second.class
    }

    /// Whether object `class` fights hand to hand (`class+0x61a`, the class itself).
    fn base_melee(&self, class: u16) -> bool {
        let melee = self.class(class).is_some_and(|c| c.melee);
        assert!(!melee || self.class(class).is_some(), "a class that is there");
        melee
    }
}

#[cfg(test)]
mod tests;
