//! A computer player's restart at the start of a loaded game (`RestartLoadedGame_0065f4c6`
//! calling the AI's slot 55, `notes/parity.md` 7.10): the personnel the file left in its pool
//! go into an attack group and are ordered off, with the draws that makes.
//!
//! **Twice, once to effect**. `EEWorld::SetUpGame` (0052e7c8) calls the same slot before the
//! start, for each player with an AI (`notes/world.md` 7); the slot's last step, the AI's slot
//! 36 (0043d7be: `[[this+0xb8c]+0x54]`, then a jump to 00482520), walks the pool only with the
//! game's start flag (0x918e97) up. That flag is raised by the start message before the load
//! (`notes/players.md` 9.13), and neoee-10's draw log has the pool's draws under `SetUpGame`
//! (returning to 004ceca1), not under `RestartLoadedGame`: so the set-up's call sends them
//! **[sure, from the trace]**, and the start's finds them grouped **[likely]**. The port makes the draws here, at
//! the start, after the towns' points; the trace's order is the same (the points' draws 41 to
//! 52, from the post-load `EEPlayer::Update` 0055a490, then the pool's 53 to 79), so nothing
//! between them tells the two places apart **[port: the place, not the order]**.
//!
//! **The chain** **[sure for the chain, read with an agent]**. `EEComputerPlayer`'s slot 55
//! refreshes its resource centres (no draw) and reaches `EECPPersonnel` (`FUN_00482520`), which
//! walks its pool in ascending unit id. A unit still the player's goes to `FUN_00482425`, which
//! acts only while the AI is active (`+0xef9`, saved) and puts it in a group of its area, as it
//! does for every fighter made in play (`computer::area_groups`): the first unit of a type there
//! makes a sub-group, with the draws of its enemy, its personality, its destination and its
//! aggressiveness; later ones join it, a personality's draws each, and are ordered to where it
//! stands.

use crate::computer::personnel::PENDING_MAX;
use crate::world::World;

/// Which players of the file have an AI (`EEPlayer+0x9b4`, which the set-up and the restart
/// test to choose the AI's slot 55 over the player's slot 36): those whose record carries a
/// computer player's words. Empty when the chunk does not read.
pub(crate) fn players_with_ai(players_chunk: &[u8]) -> [bool; crate::world::PLAYER_COUNT_MAX] {
    let mut with_ai = [false; crate::world::PLAYER_COUNT_MAX];
    let read = scenario::players::read(
        players_chunk,
        &mut |player| {
            if let Some(slot) = with_ai.get_mut(index_of(player.index)) {
                *slot = player.computer.is_some();
            }
        },
        &mut |_| {},
    );
    if read.is_err() {
        with_ai = [false; crate::world::PLAYER_COUNT_MAX];
    }
    assert!(read.is_ok() || with_ai.iter().all(|a| !a), "nothing from a chunk that fails");
    assert!(with_ai.len() == crate::world::PLAYER_COUNT_MAX, "a slot a player");
    with_ai
}

impl World<'_> {
    /// Runs `set_up`, the civilizations' set-up of a loaded file (`EEWorld::SetUpGame`
    /// 0052e7c8), while the population target of each of the file's computer players is the
    /// constructor's 0, as it is there (`+0xccc`, which no file holds): the population power
    /// (00669f60) takes its share of slot 31 (004311b9), so it adds nothing to a computer
    /// player's cap. The port seats the computers later, and would share out the full cap.
    pub fn with_file_s_computers(
        &mut self,
        players_chunk: &[u8],
        set_up: &mut dyn FnMut(&mut Self),
    ) {
        self.with_computers(&players_with_ai(players_chunk), set_up);
    }

    /// [`World::with_file_s_computers`] for the players of `with_ai`. A target the world has
    /// already stands, and an inactive player answers its own cap ([`World::population_cap`]).
    fn with_computers(
        &mut self,
        with_ai: &[bool; crate::world::PLAYER_COUNT_MAX],
        set_up: &mut dyn FnMut(&mut Self),
    ) {
        let mut lent = [false; crate::world::PLAYER_COUNT_MAX];
        for player in 1..self.player_count() {
            let slot = usize::from(player);
            let active = self.ai_toggle(player, crate::world::AI_ACTIVE);
            if with_ai[slot] && active && self.population_target[slot].is_none() {
                self.set_population_target(player, Some(0));
                lent[slot] = true;
            }
        }
        set_up(self);
        for player in (1..self.player_count()).filter(|p| lent[usize::from(*p)]) {
            assert_eq!(self.population_target[usize::from(player)], Some(0), "no think yet");
            self.set_population_target(player, None);
        }
        assert!(!lent[0], "the world is no computer");
    }

    /// Every computer player's restart at the start (the AI's slot 55, `RefreshResourceCenters`
    /// 0043d74b, called by `RestartLoadedGame_0065f4c6`), in player order, from the players
    /// chunk: the second call, the set-up's ([`World::restart_computer`] from
    /// `crate::set_up`) having walked the personnel's set and emptied it, so it offers nobody
    /// again.
    pub(crate) fn restart_computers(&mut self, players_chunk: &[u8]) {
        let players = self.players_in_use.min(self.player_count());
        for player in 1..players {
            self.restart_computer(players_chunk, player);
        }
        assert!(usize::from(players) <= crate::world::PLAYER_COUNT_MAX, "bounded");
    }

    /// Computer player `player`'s restart (the AI's slot 55): its attack groups refreshed, then
    /// the units no group took offered again. Nothing for a player with no AI in the players
    /// chunk.
    pub(crate) fn restart_computer(&mut self, players_chunk: &[u8], player: u8) {
        assert!(player >= 1, "the world has no AI");
        // A person on a file's computer seat has no AI to restart (`crate::seated`).
        let with_ai = self.loaded_with_ai(players_chunk);
        if !with_ai[usize::from(player)] {
            return;
        }
        // The slot's attack groups first (`FUN_004716bc`), then the personnel (slot 36).
        crate::computer::area_groups::refresh(self, player);
        self.restart_personnel(player);
        assert!(self.personnel[usize::from(player)].pending().is_empty(), "walked once");
    }

    /// `FUN_00482520`: each unit of `player`'s set of units no group took (`Pool::pending`, as the
    /// file held it), ascending, still the player's, not held for its computer (`+0x341`, a
    /// transport given its idle placement; one carried aboard something is offered all the same)
    /// and a member of no group, an area's among them (`FUN_0045125d`), to `FUN_00482425`. The
    /// set is then emptied (`TreeClear_0042e03e` at 004825b1), those that `FUN_00482425` put back
    /// with the rest and an inactive AI's too, so the start's walk after the set-up's finds
    /// nobody, and the next save holds only the units turned away since the load.
    fn restart_personnel(&mut self, player: u8) {
        let slot = usize::from(player);
        let mut ids = [0u32; PENDING_MAX];
        let count = self.personnel[slot].pending().len();
        ids[..count].copy_from_slice(self.personnel[slot].pending());
        assert!(ids[..count].is_sorted(), "ascending");
        for id in ids[..count].iter().copied() {
            let ours =
                self.unit(id).is_some_and(|u| u.alive && !u.computer_hold && u.owner == player);
            if ours && !crate::computer::groups::in_a_group(self, player, id) {
                let _ = crate::computer::area_groups::place_pooled(self, player, id);
            }
        }
        self.personnel[slot].set_pending(core::iter::empty());
    }
}

/// A player index from the file as a slot of the pools, out of range when it is not one.
fn index_of(player: u32) -> usize {
    let slot = usize::try_from(player).unwrap_or(usize::MAX);
    assert!(slot == usize::MAX || u32::try_from(slot).is_ok(), "a small index");
    slot
}

#[cfg(test)]
mod tests {
    use crate::computer::groups;
    use crate::world::tests::Fixture;

    /// A file's computer player gets nothing from its nation's population power, whose share is
    /// of a target still 0 as the file loads; a person's is of its own cap. No target is left.
    #[test]
    fn a_loaded_computer_s_nation_adds_nothing_to_its_cap() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(9);
        world.set_population_limit(100);
        world.ai_toggles[1] |= crate::world::AI_ACTIVE;
        let mut category = crate::civilization::Category {
            unit_set: 1,
            ..crate::civilization::Category::default()
        };
        category.values[20] = 0.25;
        let slot = crate::civilization::POPULATION_SLOT;
        let power = crate::civilization::Power { category: 0, slot };
        let mut with_ai = [false; crate::world::PLAYER_COUNT_MAX];
        with_ai[1] = true;
        world.with_computers(&with_ai, &mut |world| {
            for player in [1, 2] {
                world.apply_civilization(player, core::iter::once(power), &[category]);
            }
        });
        assert_eq!(world.population_bonus[1..3], [0, 13], "the computer's and the person's");
        assert_eq!(world.population_target[1], None, "worked out by its first think");
    }

    /// `FUN_00482520` passes over a pooled unit its computer holds (`+0x341`, an idle
    /// transport's placement) and offers every other one in no group to its area, a unit
    /// carried aboard something included: of three soldiers, the held one guards nothing.
    #[test]
    fn a_unit_held_for_its_computer_is_not_offered_again() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(7);
        world.analyze_map();
        let ids: [u32; 3] = core::array::from_fn(|at| {
            let x = 20.5 + f32::from(u8::try_from(at).unwrap());
            world.spawn(1, 1, x, 28.5, None).unwrap()
        });
        world.hold_for_computer(ids[1]);
        world.personnel[1].set_pending(ids.into_iter());
        world.restart_personnel(1);
        assert!(groups::guards_area(&world, 1, ids[0]), "offered");
        assert!(!groups::guards_area(&world, 1, ids[1]), "held for its computer");
        assert!(groups::guards_area(&world, 1, ids[2]), "offered");
    }

    /// The restart empties the personnel's set (`FUN_00482520`, `TreeClear_0042e03e` at
    /// 004825b1) once it has offered each of it, however many: none of a hundred ids of units
    /// gone since the save stays listed, a living soldier with an id past theirs is still
    /// offered, and a unit `FUN_00482425` turns away, the AI inactive, goes with the rest.
    #[test]
    fn the_restart_offers_every_unit_and_empties_the_set() {
        for active in [true, false] {
            let mut fixture = Fixture::sized(32);
            let mut world = fixture.world(7);
            world.analyze_map();
            if !active {
                world.ai_toggles[1] &= !crate::world::AI_ACTIVE;
            }
            let soldier = world.spawn(1, 1, 20.5, 28.5, None).unwrap();
            assert!(soldier > 100, "past the gone ones");
            world.personnel[1].set_pending((1..=100).chain([soldier]));
            assert_eq!(world.personnel[1].pending().len(), 101, "all listed");
            world.restart_personnel(1);
            assert_eq!(groups::guards_area(&world, 1, soldier), active, "offered, if active");
            assert!(world.personnel[1].pending().is_empty(), "emptied");
        }
    }
}
