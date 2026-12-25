//! The one unit a player looks at that is not in its selection (`EEPlayer+0x9d8`, the viewed
//! unit; `notes/network_messages.md` 3.3.3, `notes/triggers.md` 4.6).
//!
//! **What it is.** Selecting another player's unit does not put it in the player's selected
//! group (`+0x9bc`): `EEPlayer::AddUnitToSelection` (00554e85) makes it the viewed unit
//! through `SetViewedUnit` (0055bb9f), which empties the group first. It is lockstep state, set
//! by the selection messages on every peer. The simulation reads it in one place, the scenario
//! objects' selection test (`EESMObject::Resolve` 005b5cae), which takes a player's viewed unit
//! as selected; the cheat that kills a player's units spares it too (005208fc).
//!
//! **Set** by select unit (0x48), toggle (0x49) and always add (0x76) on a unit of another
//! player ([`World::viewable`]), when the player's group is empty.
//!
//! **Cleared** (`SetViewedUnit(0, 1)`, which leaves the group as it is):
//! - as every select unit, select units (0x4e), add units (0x4f), control's box (0x50) and
//!   unselect all (0x4b) begins, and as a unit joins the group through `AddUnitToSelection`
//!   (`lockstep::original_orders` sends [`NONE`] for these); the saved groups' messages and
//!   0x96 leave it;
//! - by remove unit (0x4a) on the viewed unit, or on any simple unit
//!   (`RemoveUnitFromSelection_00559e80`);
//! - for every player whose viewed unit leaves the map (`TakeUnitOffMap_005ef8a8`: boarding,
//!   landing in an airport, a garrison, a calamity's lift, a trigger), where the unit also
//!   leaves its owner's selection at once ([`World::leaves_selections`]);
//! - for its owner as it starts rotting away ([`World::rotting_leaves_selection`]);
//! - when the player goes to war with its owner from a peace both kept
//!   (`SetDiplomaticStanceToward` 0055b8e1, [`World::stop_viewing`]);
//! - for players 1 up as a cinematic starts (`UnselectAll` 0055c618);
//! - in the player's upkeep (0055c802) when only the view still holds the unit: here, when the
//!   unit table no longer has it ([`World::sweep_viewed`]).

use crate::units::is_complex;
use crate::world::{PLAYER_COUNT_MAX, World};

/// No viewed unit; as a command's unit, `SetViewedUnit(0, 1)`.
pub const NONE: u32 = u32::MAX;

/// The path point, taken without the other tests (`SelectUnit` 0055b2e2).
const PATH_POINT: u16 = 0xdf;
/// The volcano, never taken.
const VOLCANO: u16 = 0x16e;
/// The object whose remains are not taken for their resource.
const NO_REMAINS: u16 = 0x2a;

/// Each player's viewed unit, by id, or [`NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewed(pub(crate) [u32; PLAYER_COUNT_MAX]);

impl Viewed {
    pub const EMPTY: Viewed = Viewed([NONE; PLAYER_COUNT_MAX]);
}

impl World<'_> {
    /// The unit `player` views, if any.
    pub fn viewed_unit(&self, player: u8) -> Option<u32> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let id = self.moves.viewed.0[usize::from(player)];
        (id != NONE).then_some(id)
    }

    /// Whether `player` has unit `id` selected or views it, as the scenario objects' selection
    /// test asks (`EESMObject::Resolve` 005b5cae).
    pub fn selects_or_views(&self, player: u8, id: u32) -> bool {
        assert_ne!(id, NONE, "a unit");
        let viewed = self.viewed_unit(player) == Some(id);
        assert!(!viewed || !self.moves.viewed.0.iter().all(|v| *v == NONE), "somebody views it");
        viewed || self.selected_by(player, id)
    }

    /// Whether select unit by `player` takes unit `id` at all (`EEPlayer::SelectUnit`
    /// 0055b2e2 with its flag 1, before `AddUnitToSelection`): the path point always, the
    /// volcano never; a unit with hit points unless it is another's of which the player keeps a
    /// fog image (`HasEntryForPlayerAndId_0040e1b5`) without seeing the whole map (`+0x465`);
    /// and, failing that, one with a resource left that is not object 0x2a and has no fog image.
    pub fn select_unit_takes(&self, player: u8, id: u32) -> bool {
        let Some(unit) = self.look_up(id) else { return false };
        match unit.class {
            PATH_POINT => return true,
            VOLCANO => return false,
            _ => {}
        }
        let fogged = || crate::remembered::fog_image(self, unit, player);
        let seen =
            unit.hit_points > 0 && (self.sees_all(player) || unit.owner == player || !fogged());
        let remains = unit.amount >= 1 && unit.class != NO_REMAINS && !fogged();
        assert_ne!(unit.class, VOLCANO, "refused above");
        assert!(!(seen || remains) || !unit.deleted || unit.hit_points == 0, "a unit there");
        seen || remains
    }

    /// Whether select unit by `player` makes unit `id` its viewed unit, once its group is empty
    /// (`AddUnitToSelection` 00554e85 with its flag 1): another player's unit, or the world's,
    /// that the select takes.
    pub fn viewable(&self, player: u8, id: u32) -> bool {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        let others = self.unit(id).is_some_and(|u| u.owner != player);
        let viewable = others && self.select_unit_takes(player, id);
        assert!(!viewable || self.unit(id).is_some(), "a unit of the world");
        viewable
    }

    /// Whether unit `id` is a simple unit (no complex part, `+0x30`): a resource or an ambient.
    pub fn is_simple_unit(&self, id: u32) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        let simple = self.class(unit.class).is_some_and(|c| !is_complex(c, unit.class));
        assert_eq!(unit.id, id, "the unit asked for");
        assert!(!simple || unit.class != PATH_POINT, "the path point is complex");
        simple
    }

    /// `player` views unit `id` (`SetViewedUnit(unit, 1)`): its selection empties first.
    pub(crate) fn view_unit(&mut self, player: u8, id: u32) {
        assert!(self.unit(id).is_some_and(|u| u.owner != player), "another's unit");
        self.clear_selection(player);
        self.moves.viewed.0[usize::from(player)] = id;
        assert_eq!(self.viewed_unit(player), Some(id), "viewed");
        assert!(self.moves.selected.of(usize::from(player)).is_empty(), "a look, not a selection");
    }

    /// `player` views nothing (`SetViewedUnit(0, 1)`), its selection left as it is.
    pub(crate) fn view_nothing(&mut self, player: u8) {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        self.moves.viewed.0[usize::from(player)] = NONE;
        assert_eq!(self.viewed_unit(player), None, "nothing viewed");
    }

    /// `EESelectedGroup::Clear` (slot 9, 005f94e4) on `player`'s selection: every unit out, in
    /// the vector and by its bit, and the sort flag down.
    pub(crate) fn clear_selection(&mut self, player: u8) {
        let slot = usize::from(player);
        assert!(slot < PLAYER_COUNT_MAX, "a player slot");
        for unit in &mut self.units[..crate::map::index(self.unit_count)] {
            unit.selected &= !(1 << player);
        }
        self.moves.selected.count[slot] = 0;
        self.moves.selected.dirty[slot] = false;
        assert!(self.moves.selected.of(slot).is_empty(), "emptied");
    }

    /// Every player's selection empties (slot 9 of each `+0x9bc`), the world's player's too, as
    /// each peer does when it elects a new host (`EEAServerMigration::Execute` 0040529a,
    /// 0040536b to 00405389); the units viewed stay viewed.
    pub fn empty_selections(&mut self) {
        for player in (0u8..).take(PLAYER_COUNT_MAX) {
            self.clear_selection(player);
        }
        let units = &self.units[..crate::map::index(self.unit_count)];
        assert!(units.iter().all(|u| u.selected == 0), "nobody selects a unit");
        assert!(self.moves.selected.count.iter().all(|c| *c == 0), "every vector empty");
    }

    /// Unit `index` leaves the map (`TakeUnitOffMap_005ef8a8`): it leaves its owner's selection
    /// at once (`RemoveUnitFromSelection_00559e80`), an airplane landing in its airport too, and
    /// players 1 up who view it view nothing.
    pub(crate) fn leaves_selections(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        let (id, owner) = (unit.id, unit.owner);
        unit.selected &= !(1 << owner);
        self.selection_remove(owner, id);
        for player in 1..PLAYER_COUNT_MAX {
            if self.moves.viewed.0[player] == id {
                self.moves.viewed.0[player] = NONE;
            }
        }
        assert!(!self.moves.selected.of(usize::from(owner)).contains(&id), "out of it");
        assert!(!self.moves.viewed.0[1..].contains(&id), "nobody views it");
    }

    /// Body `index` starts rotting away (UnitRotting's entry, `EEUnitClass::EnterAction`
    /// 0061b25e): its owner's view lets go of it, or else its owner's selection
    /// (`RemoveUnitFromSelection_00559e80`), so that it leads no selection from then on. Another
    /// player's view keeps it.
    pub(crate) fn rotting_leaves_selection(&mut self, index: u32) {
        let unit = &mut self.units[crate::map::index(index)];
        assert!(!unit.alive, "a body rots");
        unit.selected = 0;
        let (id, owner) = (unit.id, unit.owner);
        if self.viewed_unit(owner) == Some(id) {
            self.view_nothing(owner);
        } else {
            self.selection_remove(owner, id);
        }
        assert!(self.viewed_unit(owner) != Some(id), "its owner views it no more");
    }

    /// `player` went to war with `other` from a peace both kept (0055b8e1): it stops viewing a
    /// unit of `other`'s.
    pub(crate) fn stop_viewing(&mut self, player: u8, other: u8) {
        assert_ne!(player, other, "two players");
        let viewed = self.viewed_unit(player).and_then(|id| self.unit(id));
        if viewed.is_some_and(|u| u.owner == other) {
            self.view_nothing(player);
        }
        let left = self.viewed_unit(player).and_then(|id| self.unit(id));
        assert!(left.is_none_or(|u| u.owner != other), "none of the other's");
    }

    /// Each player's upkeep (0055c802) drops a viewed unit that only the view still holds:
    /// one the unit table has no more.
    pub(crate) fn sweep_viewed(&mut self) {
        for player in 0..PLAYER_COUNT_MAX {
            let id = self.moves.viewed.0[player];
            if id != NONE && self.unit(id).is_none() {
                self.moves.viewed.0[player] = NONE;
            }
        }
        let gone = |id: &u32| *id != NONE && self.unit(*id).is_none();
        assert!(!self.moves.viewed.0.iter().any(gone), "only units there are viewed");
    }

    /// Folds the viewed units into the checksum when some player views one, so that a game
    /// without any keeps its checksum.
    pub(crate) fn hash_viewed(&self, digest: u64) -> u64 {
        if self.moves.viewed == Viewed::EMPTY {
            return digest;
        }
        let words = self.moves.viewed.0.iter().flat_map(|id| id.to_le_bytes());
        let digest = words.fold(digest, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        assert!(self.moves.viewed.0.iter().any(|id| *id != NONE), "somebody views something");
        digest
    }
}

#[cfg(test)]
mod tests;
