//! The messages the simulation sends as the local player's input (`notes/economy.md` 3.2.1).
//!
//! A few places in the original's tick do not act at once but hand a message to the
//! communications object as though the person had given it (`DAT_0091984c` slot 6,
//! `NESynchronousServer::ProcessLocalUserInput`, for every slot, 0xff): a Granary or an
//! Improved Granary laid (`CreateBuildingFoundation_0062ef8a`) or finished
//! (`SetConstructionFinished_005eff65`) sends `EEMReplantFarms` (0x81) naming itself
//! (`EEMReplantFarms::EEMReplantFarms_005f355f`). Every peer runs the same tick, so every peer
//! sends one; the messages ride the next communications tick like any order, and each lays the
//! farms the square still has room for (`World::order_replant`). Only the first finds room.
//!
//! The world cannot send: it keeps the messages here, and the edge that owns the person's
//! orders takes them ([`World::take_local_inputs`]) and sends them as its own. They are no part
//! of the simulation's state: never saved, never in the checksum. Once the list is full the
//! newest are dropped.
//!
//! When each runs must depend on the ticks alone, never on how a driver batches them. The
//! original's server puts an input into the next communications tick it sends
//! (lle:`ProcessLocalUserInput` 10054578, `SendCommunicationsTick` 10054ab8), so the soonest it
//! runs is before the next physics tick. A game with no host between it and its world keeps to
//! that: a message a tick sent is submitted before another tick runs
//! ([`World::send_local_inputs`], or the app's `Selection::send_local_inputs` at the end of a
//! frame, whose ticks end at the first that sent one, [`World::awaits_sending`]). Over a network
//! every peer sends its own to the host, which puts them in a tick for everyone. A replay, a
//! capture and the parity harness send none: the orders they play already hold them.

use crate::command::{Action, Command};
use crate::world::World;

/// The messages kept for the edge to send, at most.
pub const LOCAL_INPUTS_MAX: usize = 32;

/// The messages the simulation has sent as the local player's since the edge last took them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalInputs {
    granaries: [u32; LOCAL_INPUTS_MAX],
    count: u32,
    /// The whole map's sight toggles the cheat code 4 sent (`crate::cheats`), after the
    /// granaries.
    world_visible: u32,
}

impl LocalInputs {
    /// How many messages wait.
    pub fn len(&self) -> u32 {
        assert!(self.count as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        assert!(self.world_visible as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        self.count + self.world_visible
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        let empty = self.len() == 0;
        assert!(!empty || self.actions().next().is_none(), "nothing to send");
        empty
    }

    /// The messages, in the order they were sent.
    pub fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        let count = crate::map::index(self.count);
        assert!(count <= LOCAL_INPUTS_MAX, "a bounded list");
        assert!(self.world_visible as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        let replants = self.granaries[..count].iter().map(|&granary| Action::Replant { granary });
        replants.chain((0..self.world_visible).map(|_| Action::ToggleWorldVisible))
    }
}

impl World<'_> {
    /// Sends `EEMReplantFarms` naming the granary `granary` as the local player's input
    /// (`FUN_005f355f(id)` then `ProcessLocalUserInput(message, 0xff)`). Dropped when the list
    /// is full ([`LOCAL_INPUTS_MAX`]).
    pub(crate) fn post_replant(&mut self, granary: u32) {
        let inputs = &mut self.local_inputs;
        let before = inputs.count;
        if (inputs.count as usize) < LOCAL_INPUTS_MAX {
            inputs.granaries[crate::map::index(inputs.count)] = granary;
            inputs.count += 1;
        }
        assert!(inputs.count as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        assert!(inputs.count == before + 1 || before as usize == LOCAL_INPUTS_MAX, "kept");
    }

    /// Sends `EEMMakeWorldVisible` (0x55) as the local player's input (`CheatMakeWorldVisible`
    /// 00520e33); dropped when the list is full.
    pub(crate) fn post_world_visible(&mut self) {
        let inputs = &mut self.local_inputs;
        let before = inputs.world_visible;
        if (inputs.world_visible as usize) < LOCAL_INPUTS_MAX {
            inputs.world_visible += 1;
        }
        assert!(inputs.world_visible as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        assert!(inputs.world_visible >= before, "kept");
    }

    /// Whether the ticks run so far left something the person's seat sends before another runs:
    /// a local input, or the answer to a civilization request
    /// ([`World::take_civilization_answers`]), which the seat turns into its purchase.
    pub fn awaits_sending(&self) -> bool {
        let answers = self.civilizations.requests.answers_waiting();
        assert!(answers <= crate::civilization_request::ANSWERS_MAX, "a bounded outbox");
        let awaits = !self.local_inputs.is_empty() || answers > 0;
        assert!(self.local_inputs.len() as usize <= 2 * LOCAL_INPUTS_MAX, "two bounded lists");
        awaits
    }

    /// Submits the local inputs sent since they were last taken as `player`'s orders for the
    /// tick about to run, numbered on from `sequence`: what a driver with no host does after
    /// each tick. Returns how many were submitted. A replant is its granary's owner's whoever
    /// sends it.
    pub fn send_local_inputs(&mut self, player: u8, sequence: &mut u32) -> u32 {
        let (inputs, tick, first) = (self.take_local_inputs(), self.tick(), *sequence);
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a sender's slot");
        for action in inputs.actions() {
            // One the world refuses (no such player, a full queue) is lost, as an order is.
            let _ = self.submit(Command { tick, player, sequence: *sequence, action });
            *sequence = sequence.wrapping_add(1);
        }
        assert_eq!(sequence.wrapping_sub(first), inputs.len(), "each its own number");
        assert!(self.local_inputs.is_empty(), "sending posts nothing");
        inputs.len()
    }

    /// The messages the simulation has sent as the local player's since they were last taken,
    /// for the edge to send as the person's orders; the list is emptied.
    pub fn take_local_inputs(&mut self) -> LocalInputs {
        let taken = core::mem::take(&mut self.local_inputs);
        assert!(self.local_inputs.is_empty(), "emptied");
        assert!(taken.len() as usize <= LOCAL_INPUTS_MAX, "a bounded list");
        taken
    }
}

#[cfg(test)]
mod tests {
    //! The messages the tick sends as the local player's input (`notes/economy.md` 3.2.1), in
    //! a fixture world: `EEMReplantFarms` (0x81) per granary laid or finished.
    extern crate std;
    use super::*;
    use crate::world::tests::Fixture;

    /// Checks that posted messages come out in the order sent, as `Action::Replant` naming the
    /// granary, and that taking them empties the list (the edge owns them from then on).
    #[test]
    fn messages_are_taken_in_the_order_sent_and_once() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert!(world.take_local_inputs().is_empty(), "none at the start");
        world.post_replant(7);
        world.post_replant(3);
        world.post_replant(7);
        let taken = world.take_local_inputs();
        assert_eq!(taken.len(), 3);
        let granaries: std::vec::Vec<u32> = taken
            .actions()
            .map(|action| match action {
                Action::Replant { granary } => granary,
                other => panic!("not a replant: {other:?}"),
            })
            .collect();
        assert_eq!(granaries, [7, 3, 7], "each message, repeats too");
        assert!(world.take_local_inputs().is_empty(), "taken once");
    }

    /// A driver with no host sends what a tick left as orders for the very next tick, numbered
    /// on from its own orders, and then nothing awaits sending.
    #[test]
    fn messages_are_sent_for_the_next_tick() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        assert!(!world.awaits_sending(), "nothing at the start");
        world.step();
        world.post_replant(7);
        world.post_world_visible();
        assert!(world.awaits_sending(), "two messages wait");
        let mut sequence = 5;
        assert_eq!(world.send_local_inputs(1, &mut sequence), 2);
        assert!(!world.awaits_sending(), "sent");
        assert_eq!(sequence, 7, "a number each");
        let command = |sequence, action| Command { tick: 1, player: 1, sequence, action };
        let expected =
            [command(5, Action::Replant { granary: 7 }), command(6, Action::ToggleWorldVisible)];
        assert_eq!(world.pending_commands(), expected, "for the tick about to run");
        assert_eq!(world.send_local_inputs(1, &mut sequence), 0, "once");
        world.step();
        assert!(world.sees_all(1), "and run in it");
    }

    /// Once [`LOCAL_INPUTS_MAX`] wait, the newest are dropped and the oldest kept; nothing
    /// the simulation computes changes, so the checksum does not depend on it.
    #[test]
    fn a_full_list_drops_the_newest() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        let before = world.checksum();
        for n in 0..u32::try_from(LOCAL_INPUTS_MAX + 5).unwrap() {
            world.post_replant(n);
        }
        assert_eq!(world.checksum(), before, "no part of the state");
        let taken = world.take_local_inputs();
        assert_eq!(crate::map::index(taken.len()), LOCAL_INPUTS_MAX);
        let last = taken.actions().last().unwrap();
        let newest = u32::try_from(LOCAL_INPUTS_MAX - 1).unwrap();
        assert_eq!(last, Action::Replant { granary: newest }, "the oldest 32 kept");
        // Taken, the list takes messages again.
        world.post_replant(99);
        assert_eq!(world.take_local_inputs().len(), 1);
    }
}
