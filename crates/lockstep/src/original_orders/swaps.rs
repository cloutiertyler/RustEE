//! The decoder's selections and saved groups follow the world's unit swaps
//! (`EEPlayer::ReplaceUnitsInGroups` 00558fa5, `notes/players.md` 18).
//!
//! At a tick's end every player but the world's walks the swaps queued in the tick, each pair
//! in order (`EEPhysics::ApplyUnitReplacements_00547025`, `game::unit_swaps`): its selection
//! (`+0x9bc`) and each of its twenty saved groups (`+0x964`), when it holds the old unit, lets
//! it go (slot 10, `EEGroup::RemoveUnit` 005f6e9e, the others kept in order) and, when the old
//! and the new unit have one owner (`+0x18`), takes the new one at its end (slot 1: the
//! selection's `EESelectedGroup::AddUnit` 005f9329, a saved group's `EEGroup::AddUnit`
//! 005f62fd). A list holds only its player's own units, so the owners agree when the new unit
//! is the list's player's.
//!
//! The world swaps its own selection ([`game::world::World::replace_in_selections`]); the
//! decoder keeps each player's selection and saved groups apart ([`Selections`]), from which it
//! expands the next orders, so it repoints them the same way from the world's log of the swaps
//! it applied ([`game::world::World::unit_swaps_logged`]) before the next tick's messages: a
//! wall piece rebuilt as a gate's part, or a building upgraded by a full garrison, is ordered
//! and recalled under its new id, as in the original. Nothing is sent: the world changed its
//! selection itself.
//!
//! The world changes a selection in other ways between two ticks' messages too; before the
//! messages the decoder takes the world's as it stands ([`Selections::follow`]).

use super::{SAVED_GROUPS, SELECTED_MAX, SLOTS, Selections};

impl Selections {
    /// Every swap the world applied since the last call, in order, repointed in each player's
    /// selection and saved groups (see the module's note). Returns how many pairs were walked.
    pub fn follow_swaps(&mut self, world: &game::world::World<'_>) -> u32 {
        let logged = world.unit_swaps_logged();
        let kept = u32::try_from(game::unit_swaps::SWAPS_MAX).expect("a bounded log");
        let first = self.swaps_seen.min(logged).max(logged.saturating_sub(kept));
        for n in first..logged {
            let Some(swap) = world.unit_swap_logged(n) else { continue };
            self.replace_unit(swap.old, swap.new, swap.owner);
        }
        self.swaps_seen = logged;
        assert!(logged - first <= kept, "at most the log's length");
        assert_eq!(self.swaps_seen, logged, "every logged swap seen");
        logged - first
    }

    /// The selections of the ticks run since the last inputs: the swaps, then, with no command
    /// of the last inputs still waiting, each player's selection and viewed unit as the world
    /// now has them. The original keeps one selection, which the world changes between messages:
    /// the sort before an order (005f95d3), the upkeep's sweep (005f960d), and a unit that
    /// changes hands, boards, lands in its airport or goes to rot (00559e80).
    pub fn follow(&mut self, world: &game::world::World<'_>) {
        if !self.loaded_taken {
            self.take_loaded(world);
        }
        self.follow_swaps(world);
        self.sweep_saved(world);
        if !world.pending_commands().is_empty() {
            return;
        }
        for (slot, player) in (0..SLOTS as usize).zip(0u8..) {
            let held = world.selection(player);
            assert!(held.len() <= SELECTED_MAX as usize, "a bounded selection");
            self.units[slot][..held.len()].copy_from_slice(held);
            self.counts[slot] = u16::try_from(held.len()).expect("a bounded selection");
            self.last_saved[slot] = world.selection_group(player);
            self.viewed[slot] = world.viewed_unit(player).unwrap_or(game::viewed::NONE);
            assert_eq!(self.selected(player), held, "the world's");
        }
    }

    /// Every saved group lets go of the units its player's upkeep took out of it (005f912f, in
    /// `EEPlayer::UpdateUpkeep` 0055c802): the dead and those of another owner, so that neither
    /// comes back with it. A unit that dies after its owner's upkeep goes a tick early **[port]**.
    fn sweep_saved(&mut self, world: &game::world::World<'_>) {
        for (index, player) in (0..SLOTS as usize).zip(0u8..) {
            for group in 0..SAVED_GROUPS as usize {
                let count = usize::from(self.group_counts[index][group]);
                let mut kept = 0;
                for at in 0..count {
                    let unit = self.groups[index][group][at];
                    if world.stays_in_saved_group(player, unit) {
                        self.groups[index][group][kept] = unit;
                        kept += 1;
                    }
                }
                self.group_counts[index][group] = u16::try_from(kept).expect("no more than before");
                assert!(kept <= count, "a sweep only takes away");
            }
        }
        assert!(self.group_counts.iter().flatten().all(|c| u32::from(*c) <= SELECTED_MAX));
    }

    /// Each player's saved groups and formations as the file the world was loaded from has them
    /// (`game::saved_selections`), before the first message: the file's selections are the
    /// world's own, which [`Selections::follow`] takes. A new game has none.
    fn take_loaded(&mut self, world: &game::world::World<'_>) {
        assert!(!self.loaded_taken, "once a game");
        self.loaded_taken = true;
        for loaded in world.loaded_groups() {
            let (index, group) = (usize::from(loaded.player), usize::from(loaded.group));
            let count = usize::from(self.group_counts[index][group]);
            // The load refuses a group longer than a selection.
            let at = game::room::place("units of a saved group", count, SELECTED_MAX as usize);
            self.groups[index][group][at] = loaded.unit;
            self.group_counts[index][group] += 1;
        }
        for (slot, player) in (0..SLOTS as usize).zip(0u8..) {
            let (kinds, last) = world.group_formations(player);
            let kind = |word: u32| u8::try_from(word).expect("a formation's type");
            self.formations[slot] = kind(kinds[0]);
            for (saved, word) in self.saved_formations[slot].iter_mut().zip(&kinds[1..]) {
                *saved = kind(*word);
            }
            self.last_saved[slot] = u8::try_from(last).unwrap_or(super::NO_SAVED);
        }
        assert!(self.last_saved.iter().all(|g| *g == super::NO_SAVED || *g < 20), "a group");
    }

    /// The host is lost and this peer elects another (`EEAServerMigration::Execute` 0040529a):
    /// every player's selection empties, in the world too, and every slot's stamp is 0 again
    /// (`EEClient::ResetFastSelection` 004b0fe7; a new host's server starts with its own at 0,
    /// 004c459a). Saved groups, formations and viewed units stay.
    pub fn migrated(&mut self, world: &mut game::world::World<'_>) {
        self.follow(world);
        world.empty_selections();
        self.start_again();
        assert!(world.selection(1).is_empty(), "the world's are empty too");
        assert!(self.selected(1).is_empty(), "as its selections here");
    }

    /// [`Selections::migrated`] for what is kept here.
    pub(crate) fn start_again(&mut self) {
        self.counts = [0; SLOTS as usize];
        self.stamps = [0; SLOTS as usize];
        assert!((0u8..).take(SLOTS as usize).all(|slot| self.selected(slot).is_empty()));
        assert_eq!(self.stamps[0], 0, "every stamp");
    }

    /// One pair, old unit `old` replaced by `new`, whose owner at the tick's end was `owner`:
    /// every player's selection, then its saved groups in order.
    fn replace_unit(&mut self, old: u32, new: u32, owner: u8) {
        assert_ne!(old, new, "a replacement is another unit");
        for index in 1..SLOTS as usize {
            let joins = usize::from(owner) == index;
            if self.selected(u8::try_from(index).expect("a slot")).contains(&old) {
                self.remove(index, old);
                if joins {
                    // A full selection keeps the units it has, as the port's bound requires.
                    self.add(index, new);
                }
            }
            for group in 0..SAVED_GROUPS as usize {
                self.replace_in_saved(index, group, (old, new), joins);
            }
            assert!(!self.selected(u8::try_from(index).expect("a slot")).contains(&old), "gone");
        }
    }

    /// Saved group `group` of player `index`: the old unit erased in place, the new one
    /// appended when it `joins` (`EEGroup::AddUnit` appends without looking). A group can hold a
    /// unit twice, since nothing that adds to one looks; `EEGroup::RemoveUnit` (005f6e9e) then
    /// takes out the first alone, and the other stays, dead, until the sweep
    /// ([`Selections::sweep_saved`]).
    fn replace_in_saved(
        &mut self,
        index: usize,
        group: usize,
        (old, new): (u32, u32),
        joins: bool,
    ) {
        let count = usize::from(self.group_counts[index][group]);
        let members = &mut self.groups[index][group];
        let Some(at) = members[..count].iter().position(|u| *u == old) else { return };
        let copies = members[..count].iter().filter(|u| **u == old).count();
        members.copy_within(at + 1..count, at);
        let mut kept = count - 1;
        if joins && kept < SELECTED_MAX as usize {
            members[kept] = new;
            kept += 1;
        }
        self.group_counts[index][group] = u16::try_from(kept).expect("at most the selection's");
        assert!(kept <= count, "one out, at most one in");
        let left = self.groups[index][group][..kept].iter().filter(|u| **u == old).count();
        assert_eq!(left + 1, copies, "one of the old unit erased");
    }
}

#[cfg(test)]
mod tests {
    use super::super::Selections;

    /// A saved group message (`0x83` create, `0x84` select) for group `group`.
    fn saved(kind: u8, group: u8) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        bytes[1] = kind;
        bytes[5] = group;
        bytes
    }

    /// Player 1 selects units 10, 11 and 12 and saves them as group 3; unit 11 is replaced by
    /// 21, which stays player 1's, and unit 12 by 22, given to player 2. The selection and the
    /// group each lose both old units, keep their order, and take 21 alone at their end; a
    /// pair for a unit in neither changes nothing.
    #[test]
    fn a_replacement_takes_the_old_units_place_for_its_owner() {
        let mut selections = Selections::default();
        for unit in [10, 11, 12] {
            selections.add(1, unit);
        }
        let mut out = super::super::NO_ACTIONS;
        selections.apply(1, &saved(0x83, 3), &mut out).unwrap();
        assert_eq!(selections.saved(1, 3), &[10, 11, 12], "saved");
        selections.replace_unit(11, 21, 1);
        selections.replace_unit(12, 22, 2);
        selections.replace_unit(99, 23, 1);
        assert_eq!(selections.selected(1), &[10, 21], "the new unit at the end");
        assert_eq!(selections.saved(1, 3), &[10, 21], "and in the saved group");
        assert!(selections.selected(2).is_empty(), "the other owner's untouched");
        selections.apply(1, &saved(0x84, 3), &mut out).unwrap();
        assert_eq!(selections.selected(1), &[10, 21], "recalled with the new unit");
    }

    /// A saved group that holds a unit twice, as one read from a saved game can, lets go of its
    /// first copy alone when it is replaced (005f6e9e) and takes the new one once: the other
    /// copy is the sweep's. In the live game of 2026-12-24 this stopped the game.
    #[test]
    fn a_unit_held_twice_is_replaced_once() {
        let mut selections = Selections::default();
        selections.groups[1][3][..3].copy_from_slice(&[10, 11, 10]);
        selections.group_counts[1][3] = 3;
        selections.replace_unit(10, 20, 1);
        assert_eq!(selections.saved(1, 3), &[11, 10, 20], "the first out, the new one last");
        selections.replace_unit(11, 21, 2);
        assert_eq!(selections.saved(1, 3), &[10, 20], "another owner's does not join");
    }

    /// A full saved group lets the old unit go and still has room for the new one, at its end.
    #[test]
    fn a_full_group_keeps_its_count() {
        let mut selections = Selections::default();
        let max = super::SELECTED_MAX;
        for unit in 0..max {
            selections.add(4, 100 + unit);
        }
        let mut out = super::super::NO_ACTIONS;
        selections.apply(4, &saved(0x83, 0), &mut out).unwrap();
        selections.replace_unit(100, 900, 4);
        let group = selections.saved(4, 0);
        assert_eq!(group.len(), max as usize, "as many as before");
        assert_eq!(group.last(), Some(&900), "the new one last");
        assert_eq!(group.first(), Some(&101), "the old one gone");
    }
}
