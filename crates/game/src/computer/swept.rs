//! The end of a think (`EEComputerPlayer::Think` 0043f91a, disassembled at 0043fb00..0043fb7f;
//! `notes/computer_players.md` 1.4): the units the path manager's thirty-second sweep handed to
//! the computer player (slot 43, 0043f4ed, the vector at `+0xb7c`), and those the think itself
//! let go (`FUN_00430d40`, `Computers::let_units_go`), are killed, last handed
//! first, each through its slot 24 `Kill(1, 0, 0)` as by damage, then the list is emptied. The
//! combat manager's `+0x64` is cleared around the kills and put back, so its
//! `RecordAttackOnUnit` (0046fd28, which returns at once while it is clear) takes none of them;
//! the port has no such record yet. It runs whether or not the player is defeated, after either
//! branch of the think, so only the scheduler's Active toggle holds it.

use super::{Computer, Computers};
use crate::world::World;

/// Units every computer player's list may hold at once. The original's list is a vector with
/// no limit; a unit goes on it once a sweep, and its player's think empties it, so it holds a
/// sweep's units, a few each think: this many is every unit a world can hold. Past it a unit is
/// not listed (port-only, never reached).
pub const LISTED_MAX: usize = crate::units::UNIT_COUNT_MAX as usize;

/// Every computer player's list of the units the path manager gave up on (each its own
/// `+0xb7c`), kept as one list in the order handed, each entry its player and the unit's id:
/// a player's own entries, in this order, are its list. Held with the world's large tables.
#[derive(Debug)]
pub struct Listed {
    entries: [(u8, u32); LISTED_MAX],
    length: u32,
}

impl Listed {
    /// No unit listed.
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world's tables")]
    pub(crate) const EMPTY: Listed = Listed { entries: [(0, 0); LISTED_MAX], length: 0 };

    /// Empties every list, as a new world starts.
    pub(crate) fn reset(&mut self) {
        self.length = 0;
        assert!(self.entries().is_empty(), "nothing listed");
    }

    /// What decides later play (`crate::world::fields`): the entries listed.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Listed { entries: _, length } = self;
        let entries = self.entries();
        assert_eq!(entries.len(), crate::map::index(*length), "every entry listed");
        assert!(entries.len() <= LISTED_MAX, "a bounded list");
        entries
    }

    /// Every entry, in the order handed.
    pub(crate) fn entries(&self) -> &[(u8, u32)] {
        let entries = &self.entries[..crate::map::index(self.length)];
        assert!(entries.len() <= LISTED_MAX, "a bounded list");
        entries
    }

    /// Lists unit `id` for `player` (slot 43, 0043f4ed). The game stops past [`LISTED_MAX`].
    pub(crate) fn push(&mut self, player: u8, id: u32) {
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        let at = crate::map::index(self.length);
        self.entries[crate::room::place("units a think gathers", at, LISTED_MAX)] = (player, id);
        self.length += 1;
        assert!(crate::map::index(self.length) <= LISTED_MAX, "a bounded list");
    }

    /// Whether `player`'s list holds unit `id`.
    pub(crate) fn holds(&self, player: u8, id: u32) -> bool {
        let held = self.entries().contains(&(player, id));
        assert!(!held || self.length > 0, "a listed unit");
        held
    }

    /// The `at`-th entry from the start, if any.
    fn get(&self, at: usize) -> Option<(u8, u32)> {
        self.entries().get(at).copied()
    }

    /// Takes `player`'s entries out, the others keeping their order.
    pub(crate) fn empty(&mut self, player: u8) {
        let length = crate::map::index(self.length);
        let mut kept = 0usize;
        for at in 0..length {
            if self.entries[at].0 != player {
                self.entries[kept] = self.entries[at];
                kept += 1;
            }
        }
        self.length = u32::try_from(kept).expect("a bounded list");
        assert!(self.entries().iter().all(|(p, _)| *p != player), "the player's list emptied");
    }

    /// The list as words for the save and the checksum: the count, then each entry's player
    /// and id.
    pub(crate) fn visit(&self, visit: &mut dyn FnMut(u32)) {
        visit(self.length);
        for (player, id) in self.entries() {
            visit(u32::from(*player));
            visit(*id);
        }
        assert!(crate::map::index(self.length) <= LISTED_MAX, "a bounded list");
    }
}

impl Computers<'_> {
    /// Kills the units `computer` was handed (`+0xb7c`), last first, and empties the list.
    /// A unit no longer alive is passed over: the original holds a counted reference, and its
    /// `Kill` (005ed43f) does everything inside `if (this+0x3c != 0)`, so on a unit with no hit
    /// points left it does nothing **[sure]**. Returns how many died.
    pub(super) fn kill_swept(computer: &mut Computer, world: &mut World<'_>) -> u32 {
        let player = computer.player;
        let count = world.swept.entries().len();
        let mut killed = 0u32;
        // The combat manager's `+0x64` is saved and cleared around the kills, so they are not
        // counted as attacks (`RecordAttackOnUnit_0046fd28` returns at once).
        world.combat.hits.muted = true;
        for at in (0..count).rev() {
            let Some((owner, id)) = world.swept.get(at) else { continue };
            if owner != player {
                continue;
            }
            let Some(index) = world.index_of(id) else { continue };
            let unit = world.units()[crate::map::index(index)];
            if !unit.alive || unit.hit_points == 0 {
                continue;
            }
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            // A builder's lost site is filed again inside its `Kill` (`computer::site_handoff`).
            super::site_handoff::take_refiled(computer, world);
            killed += 1;
        }
        world.combat.hits.muted = false;
        world.swept.empty(player);
        assert!(killed as usize <= count, "each handed unit once");
        assert!(!world.swept.entries().iter().any(|(p, _)| *p == player), "the list emptied");
        killed
    }
}

#[cfg(test)]
mod tests {
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::world::tests::Fixture;

    /// The think's end (0043fb00): computer 1 was handed two fighters and one that has died
    /// since; the two living die, last handed first, the dead one is passed over, and the list
    /// is empty after. Run through the scheduler's step, a handed unit dies at its player's
    /// next think.
    #[test]
    fn handed_units_die_at_the_end_of_the_think() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let mut computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Medium);
        computers.lend_cost_reduction(&mut world);
        let first = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let gone = world.spawn(1, 1, 6.5, 5.5, None).unwrap();
        let second = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let index = world.index_of(gone).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let mut computer = computers.computer(&world, 1);
        // Another player's entry between them stays, in its place.
        let other = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
        for (player, id) in [(1, first), (1, gone), (2, other), (1, second)] {
            world.swept.push(player, id);
        }
        assert_eq!(Computers::kill_swept(&mut computer, &mut world), 2, "the two alive");
        for id in [first, second] {
            assert!(world.unit(id).is_some_and(|u| !u.alive), "killed");
        }
        assert_eq!(world.swept.entries(), [(2, other)], "player 1's emptied, player 2's kept");
        assert!(world.unit(other).is_some_and(|u| u.alive), "not player 1's to kill");
        world.swept.empty(2);
        let third = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        world.swept.push(1, third);
        computers.put(&mut world, computer);
        for _ in 0..60 {
            world.step();
            computers.step(&mut world);
        }
        assert!(world.unit(third).is_some_and(|u| !u.alive), "killed at the next think");
        assert_eq!(computers.swept_for_test(&world, 1).count(), 0, "emptied by the think");
    }
}
