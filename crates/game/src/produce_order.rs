//! The original's train-or-research message on the sender's selection
//! (`EEMResearchTechnology::Execute` 004bbe02, message 0x52; `notes/network_messages.md` 3.2),
//! read from the disassembly **[sure]**.
//!
//! The message names a unit and a tech, and a byte for five at once (Shift). The named unit
//! only says which buildings: it must be found with hit points (`FindUnitById_0053b889`, any
//! owner), and its object (`class+0x4b8`) picks, from the sender's selection (`+0x9bc`, in its
//! order), each unit with hit points of that object, or of the other when the object is a Town
//! Center (0x23) or a Capitol (0x29) (`FUN_00620ff4`), that is complex (`+0x30`) and finished
//! (`+0x340`).
//!
//! The tech's kind (`node+8`, `+0x48`, from the player's tree `+0x9d4`) splits two ways:
//!
//! - **Kinds 0, 2, 7 and 8** (research), and a limited unit (its object's class `+0x4cc` 27)
//!   while the options' `+0x409` is clear: one building only. Each picked building scores
//!   `production (+0x25c) + queue length (FUN_0049290c) != 100000`, which is 0 for a building
//!   with nothing in production and nothing waiting and 1 otherwise (`setne`), and the first
//!   with the lowest score is kept (`<`, from 10000). So the first idle building, or else the
//!   first, starts it once (`StartTrainingOrResearch_005e8908`), Shift or not.
//! - **Every other kind** (units, kind 1): each picked building starts it once, or five times
//!   with Shift.
//!
//! `StartTrainingOrResearch_005e8908` is [`World::order_train`] for a tech that makes an object
//! and [`World::order_research`] for one that does not; its second argument (the tech an epoch,
//! id 0 to 13) is the research's own test (`Tech::is_epoch`). The options' `+0x409` is a
//! scenario's game (`crate::scenario_game`).

use crate::units::LIMITED_UNIT_KIND;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The Town Center's and the Capitol's objects, which pick each other (`FUN_00620ff4`).
const TOWN_CENTER: u16 = 0x23;
const CAPITOL: u16 = 0x29;
/// The tech kinds started at one building (`+0x48`): research and its kin.
const ONE_BUILDING_KINDS: [i32; 4] = [0, 2, 7, 8];
/// How many times Shift starts a tech at each building (`(-(flag != 0) & 4) + 1`).
pub const FIVE: u32 = 5;

/// Whether a selected unit of object `object` is picked for a message naming a unit of
/// object `named` (`cmp class+0x4b8`, else `FUN_00620ff4`).
fn same_building(object: u16, named: u16) -> bool {
    let towns = [TOWN_CENTER, CAPITOL];
    let same = object == named || (towns.contains(&object) && towns.contains(&named));
    assert!(!same || object == named || towns.contains(&named), "only the towns stand in");
    assert!(same || object != named, "an object is its own building");
    same
}

impl World<'_> {
    /// `EEMResearchTechnology::Execute` (004bbe02) for `player`: tech `tech` at the selected
    /// buildings like unit `named`, five times with `five` where the kind allows.
    pub(crate) fn order_produce(&mut self, player: u8, named: u32, tech: i32, five: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let Some(named) = self.unit(named).filter(|u| u.hit_points > 0).map(|u| u.class) else {
            return;
        };
        // An unknown tech: the original's tree lookup has nothing to read **[port]**.
        let Some(found) = crate::techs::find(self.rules.techs, tech).copied() else { return };
        let limited = u16::try_from(found.object)
            .ok()
            .filter(|object| *object > 0)
            .and_then(|object| self.class(object))
            .is_some_and(|class| class.unit_kind == LIMITED_UNIT_KIND)
            && !self.scenario_game;
        let one_building = ONE_BUILDING_KINDS.contains(&found.kind) || limited;
        let repeats = if five { FIVE } else { 1 };
        // A copy: starting a tech changes the world, never the selection.
        let selected = self.moves.selected.order[usize::from(player)];
        let count = usize::from(self.moves.selected.count[usize::from(player)]);
        let mut best: Option<(u32, u32)> = None;
        for &id in &selected[..count] {
            if !self.picked(id, named) {
                continue;
            }
            if !one_building {
                for _ in 0..repeats {
                    self.start_tech(player, id, &found);
                }
                continue;
            }
            // Each repeat scores the same building again; the first lowest stays.
            let score = u32::from(self.busy(id));
            if best.is_none_or(|(_, kept)| score < kept) {
                best = Some((id, score));
            }
        }
        if let Some((id, _)) = best.filter(|_| one_building) {
            self.start_tech(player, id, &found);
        }
        assert!(best.is_none() || one_building, "a building kept only for one");
        assert!(count <= crate::group_move::MEMBERS_MAX, "a bounded selection");
    }

    /// `EEMRemoveTechnology::Execute` (004bbbb1) for `player`: every unit of its selection with
    /// hit points and complex of exactly the named unit's object (a Town Center is no Capitol
    /// here) drops an item of tech `tech` (`RemoveQueuedProduction` 005ef738), five times with
    /// `five`. The named unit must be found with hit points, any owner's.
    pub(crate) fn order_unproduce(&mut self, player: u8, named: u32, tech: i32, five: bool) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let Some(named) = self.unit(named).filter(|u| u.hit_points > 0).map(|u| u.class) else {
            return;
        };
        let repeats = if five { FIVE } else { 1 };
        // A copy: dropping an item changes the world, never the selection.
        let selected = self.moves.selected.order[usize::from(player)];
        let count = usize::from(self.moves.selected.count[usize::from(player)]);
        for &id in &selected[..count] {
            let same = self.unit(id).is_some_and(|u| u.hit_points > 0 && u.class == named);
            for _ in 0..if same { repeats } else { 0 } {
                self.order_dequeue(player, id, tech);
            }
        }
        assert!(count <= crate::group_move::MEMBERS_MAX, "a bounded selection");
    }

    /// Whether selected unit `id` is picked for a message naming object `named`: hit points,
    /// the same building, complex and finished.
    fn picked(&self, id: u32, named: u16) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        let Some(class) = self.class(unit.class) else { return false };
        let picked = unit.hit_points > 0
            && same_building(unit.class, named)
            && crate::units::is_complex(class, unit.class)
            && !unit.foundation;
        assert!(!picked || unit.hit_points > 0, "a living building");
        assert!(!picked || !unit.foundation, "a finished building");
        picked
    }

    /// Whether building `id` has something in production or waiting (the score's `setne`).
    fn busy(&self, id: u32) -> bool {
        let unit = self.unit(id).expect("a picked building");
        let busy = unit.queue_length > 0;
        assert!(!unit.foundation, "a finished building");
        assert!(usize::from(unit.queue_length) <= crate::units::QUEUE_MAX, "a bounded queue");
        busy
    }

    /// `StartTrainingOrResearch_005e8908` at building `id`: a unit or building for a tech that
    /// makes an object, else the research.
    fn start_tech(&mut self, player: u8, id: u32, tech: &crate::techs::Tech) {
        assert!(self.unit(id).is_some(), "a picked building");
        // Id 0 is a tech too, the first epoch: a message may name it, though no button does.
        assert!(tech.id >= 0, "a tech of the tree");
        match u16::try_from(tech.object) {
            Ok(object) => self.order_train(player, id, object),
            Err(_) => self.order_research(player, id, tech.id),
        }
    }
}

#[cfg(test)]
mod tests;
