//! Every player's selection and saved groups as a saved game holds them.
//!
//! They are lockstep state: a load gives each player its own back, on every machine
//! (`EEPlayer::Load` 005575f3 steps 13 and 16 read the ids into `+0x9bc` and the twenty groups
//! at `+0x964`; `EEGroup::RepairPointers` 005f6f62, once the units are there, empties each group
//! and adds the units it finds, in the file's order, through slot 1, which marks a selection
//! unsorted). So the first order a person gives after a load can go with no selection message
//! before it, on what was selected as the game was saved, and select saved group (0x84) names a
//! group made before the save. A peer that starts with none runs neither.
//!
//! The selection goes to the world's own ([`crate::selection_order::Selected`]). The world has
//! no saved groups: `lockstep::original_orders::Selections` keeps them, and takes them from here
//! ([`World::loaded_groups`]) before the first message it reads.

use crate::formation_objects::SAVED_GROUPS;
use crate::group_move::MEMBERS_MAX;
use crate::player_records::Refused;
use crate::world::{PLAYER_COUNT_MAX, World};

/// The most units all players' saved groups hold together in a file **[port]**; a file with more
/// is refused, since a peer that dropped some would order fewer units than the others.
pub const LOADED_MAX: usize = 4096;

/// One unit of a saved group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub player: u8,
    pub group: u8,
    pub unit: u32,
}

/// The saved groups' units of the file the world was loaded from, player by player, group by
/// group, each group's in its order. Written by a load alone.
#[derive(Clone, Copy, Debug)]
pub struct LoadedGroups {
    entries: [Loaded; LOADED_MAX],
    count: u16,
}

const _: () = assert!(LOADED_MAX <= u16::MAX as usize, "the count's two bytes");

impl LoadedGroups {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub const EMPTY: LoadedGroups =
        LoadedGroups { entries: [Loaded { player: 0, group: 0, unit: 0 }; LOADED_MAX], count: 0 };

    /// The units kept, in order.
    pub(crate) fn kept(&self) -> &[Loaded] {
        assert!(usize::from(self.count) <= LOADED_MAX, "a bounded list");
        let kept = &self.entries[..usize::from(self.count)];
        assert!(kept.iter().all(|e| usize::from(e.group) < SAVED_GROUPS), "one of the twenty");
        kept
    }

    /// Keeps `entry` at the end; refused past the bound, or for no such player or group.
    pub(crate) fn push(&mut self, entry: Loaded) -> Result<(), Refused> {
        let named =
            usize::from(entry.player) < PLAYER_COUNT_MAX && usize::from(entry.group) < SAVED_GROUPS;
        let free = self.entries.get_mut(usize::from(self.count)).filter(|_| named);
        *free.ok_or(Refused)? = entry;
        self.count += 1;
        assert_eq!(self.kept().last(), Some(&entry), "at the end");
        assert!(usize::from(self.count) <= LOADED_MAX, "within the bound");
        Ok(())
    }
}

impl World<'_> {
    /// `player`'s selection as its record lists it, once the units are placed; refused when the
    /// record lists more than a selection holds.
    pub(crate) fn restore_selection(
        &mut self,
        player: u8,
        units: impl Iterator<Item = u32>,
    ) -> Result<(), Refused> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        // A changed selection leaves its saved group (005f9383), but the file's word of the group it
        // came from is read with it (`EESelectedGroup::Save` 005f9583's third) and stands.
        let from = self.selection_group(player);
        for (at, unit) in units.enumerate() {
            if at >= MEMBERS_MAX {
                return Err(Refused);
            }
            self.selection_add(player, unit);
        }
        self.moves.formations.last_saved[usize::from(player)] = from;
        assert_eq!(self.selection_group(player), from, "as the file has it");
        assert!(self.selection(player).len() <= MEMBERS_MAX, "a bounded selection");
        Ok(())
    }

    /// The units of `player`'s saved group `group` as its record lists them, those not in the
    /// file left out; refused past [`LOADED_MAX`], and past what a selection holds
    /// ([`MEMBERS_MAX`]), as one it is recalled into.
    pub(crate) fn restore_saved_group(
        &mut self,
        player: u8,
        group: u8,
        units: impl Iterator<Item = u32>,
    ) -> Result<(), Refused> {
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player slot");
        assert!(usize::from(group) < SAVED_GROUPS, "one of the twenty");
        let mut count = 0usize;
        for unit in units {
            if self.look_up(unit).is_some() {
                count += 1;
                if count > MEMBERS_MAX {
                    return Err(Refused);
                }
                self.moves.loaded_groups.push(Loaded { player, group, unit })?;
            }
        }
        Ok(())
    }

    /// The saved groups' units of the file this world was loaded from; none in a new game.
    pub fn loaded_groups(&self) -> &[Loaded] {
        let kept = self.moves.loaded_groups.kept();
        assert!(kept.len() <= LOADED_MAX, "a bounded list");
        assert!(kept.iter().all(|e| usize::from(e.player) < PLAYER_COUNT_MAX), "a player slot");
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::Loaded;
    extern crate std;
    use crate::world::tests::Fixture;

    /// The saved groups a load brought survive a save, whatever else it ends with, and a save
    /// without any has none: a unit the file does not hold was left out as the file was read,
    /// and one of another player's kept, as the original keeps it.
    #[test]
    fn loaded_groups_are_saved() {
        let mut first = Fixture::sized(32);
        let mut played = first.world(9);
        let own = played.spawn(1, 1, 20.5, 20.5, None).unwrap();
        let other = played.spawn(0, 1, 22.5, 20.5, None).unwrap();
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut second = Fixture::sized(32);
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert!(loaded.loaded_groups().is_empty(), "no group");
        played.restore_saved_group(1, 12, [own, 999_999, other].into_iter()).unwrap();
        assert!(played.restore_selection(1, [own].into_iter()).is_ok());
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        let entry = |unit| Loaded { player: 1, group: 12, unit };
        assert_eq!(loaded.loaded_groups(), [entry(own), entry(other)]);
        assert_eq!(loaded.selection(1), [own]);
        let cut = crate::save::load(&mut loaded, &bytes[..length - 1]);
        assert!(cut.is_err(), "cut short");
    }

    /// The selection still comes from the saved group the file names once its units are put back
    /// (`EESelectedGroup::Load`), though a selection changed in play no longer does (005f9383).
    #[test]
    fn a_loaded_selection_keeps_its_saved_group() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(9);
        let own = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        world.restore_group_formations(1, (0, 3), &[0; 20]);
        assert!(world.restore_selection(1, [own].into_iter()).is_ok());
        assert_eq!((world.selection_group(1), world.selection(1)), (3, &[own][..]));
        let another = world.spawn(1, 1, 22.5, 20.5, None).unwrap();
        world.selection_add(1, another);
        assert_eq!(world.selection_group(1), crate::formation_objects::NO_SAVED_GROUP);
    }
}
