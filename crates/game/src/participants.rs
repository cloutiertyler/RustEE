//! What the world asks of those who play it: the contract of the hook [`World::step_with`] and
//! [`World::execute_message`] call.
//!
//! The computer players and the triggers live outside the world, so the world calls a hook where
//! the original calls them. It calls for three different things, and [`World::asked`] says which:
//!
//! | [`Asked`] | When | How often | What the hook does |
//! | --- | --- | --- | --- |
//! | `Kit` | before the first command of a tick, or the first message, when the world holds no kit | once after a load | the computer players lend their kit and nothing else |
//! | `Answers` | inside the tick, right after what asked: a command, a message's action, the path sweep, the area effects, a unit's or a shot's turn, the calamities, the triggers | any number of times, none when nothing waits | the computer players run the answers waiting and nothing else: no think, no trigger pass |
//! | `Pass` | after the calamities, before the victory check (`notes/parity.md` 5.2, steps 12 and 13) | once a physics tick, none in a message or once the game is over | one computer player thinks when due, then the triggers run |
//!
//! The answers exist because the original's do not wait for a tick's place: its hooks run the
//! computer player's managers from the unit that dies (`EEComputerPlayer::OnUnitKilled` 0043f736
//! → 00471f8e → `RecordAttackOnUnit_0046fd28` → `RespondToAttack` 0047111d), the path sweep
//! (slot 43, 0043f4ed) and the flare (slot 38, 0043d724). With the kit, the world runs a death's
//! answer inside its `Kill` by itself (`crate::computer::kill_answer`) and the hook hears of it
//! no more.
//!
//! A hook changes the world only as the original's does; it never steps it. One that plays
//! nobody (`|_| {}`) leaves the answers waiting and is not asked again in the tick. Two keep the
//! contract: `Computers::step` and `Triggers::step`, each of which passes over what is not its
//! own, so a caller's hook runs the first, then the second, and asks nothing itself.

use crate::world::World;

/// What a call of the players' hook is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asked {
    /// Lend the world the kit that answers for the computer players.
    Kit,
    /// Run the answers waiting, and nothing else.
    Answers,
    /// The tick's ordinary pass: the computer player due thinks, then the triggers run.
    #[default]
    Pass,
}

impl<'a> World<'a> {
    /// What the players' hook is called for now. Outside a hook, the ordinary pass: players
    /// stepped by hand after the world's step do their whole tick.
    pub fn asked(&self) -> Asked {
        assert!(self.asked == Asked::Pass || self.added.ticking, "asked inside a step only");
        assert!(self.asked != Asked::Kit || self.answer_kit.is_none() || self.added.ticking);
        self.asked
    }

    /// Calls `players` for `asked`.
    fn ask(&mut self, asked: Asked, players: &mut dyn FnMut(&mut World<'a>)) {
        assert_eq!(self.asked, Asked::Pass, "one call at a time");
        let tick = self.tick();
        self.asked = asked;
        players(self);
        self.asked = Asked::Pass;
        assert_eq!(self.tick(), tick, "the players do not step the world");
    }

    /// The tick's ordinary pass.
    pub(crate) fn pass_players(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        assert!(self.added.ticking, "inside a physics tick");
        assert!(!self.hooked, "one pass a tick");
        self.hooked = true;
        self.ask(Asked::Pass, players);
        self.hooked = false;
    }

    /// Calls `players` to answer when something waits for them: an answer to an attack noted
    /// (`crate::computer::respond`), units the path sweep handed over this tick not yet
    /// taken, or a group a scenario effect asked for (`crate::computer::scenario_ai`, which
    /// the original makes inside the trigger pass, so after it here). The world's unit pass
    /// calls it after each unit's and each shot's turn, so an answer falls after the turn that
    /// asked for it rather than inside it **[port stand-in: the original answers inside the
    /// dying unit's `Kill`]**.
    pub(crate) fn answer_now(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        let tick = self.tick();
        if self.unanswered == tick || !self.answers_wait() {
            return;
        }
        self.ask(Asked::Answers, players);
        // A hook that is no computer player (`|_| {}`, or one that steps them after the world)
        // leaves the answers for `Computers::step`, and is not asked again this tick.
        if self.answers_wait() {
            self.unanswered = tick;
        }
    }

    /// Whether something waits for the computer players' answer.
    fn answers_wait(&self) -> bool {
        let swept = !self.paths.handed().is_empty() && self.swept_taken != self.tick();
        swept || self.combat.hits.waiting() || !self.scenario_orders.is_empty()
    }

    /// Asks the players to lend their kit (`crate::computer::kill_answer`) when they have
    /// started and the world holds none: in the first tick after a load, so that a death in it
    /// is answered inside its `Kill` as in an unbroken game.
    ///
    /// A game loaded from one of the original's files starts its computer players here too: the
    /// original's stand from the load on (`EEComputerPlayer::Restore`), so their units move
    /// through the first tick as a computer's. Started at the tick's pass, after the units, they
    /// moved as a person's: a citizen done building looked for the next site by itself
    /// (`EEUGBuildRepair::EnterTaskSmartCitizen`, slot 29).
    pub(crate) fn lend_kit(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        let state = &self.computer_state;
        let loaded = state.loaded.iter().any(Option::is_some);
        if self.answer_kit.is_some() || !(state.started || loaded) {
            return;
        }
        assert!(self.added.ticking, "inside a step");
        assert!(!self.hooked, "before anything asks");
        self.ask(Asked::Kit, players);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::Asked;
    use crate::command::Action;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// What the hook is called for, in order: a message runs no pass, a tick runs one, a tick of
    /// a game over none. Outside a hook the world asks for the ordinary pass.
    #[test]
    fn a_tick_has_one_pass_and_a_message_none() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let mut calls = std::vec::Vec::new();
        let mut hook = |w: &mut World<'_>| calls.push((w.tick(), w.asked()));
        let speed = Action::GameSpeed { speed: 1.5f32.to_bits() };
        world.execute_message(1, &[speed], &mut hook);
        world.step_with(&mut hook);
        world.step_with(&mut hook);
        world.over = true;
        world.step_with(&mut hook);
        assert_eq!(calls, [(1, Asked::Pass), (2, Asked::Pass)]);
        assert_eq!(world.asked(), Asked::Pass);
    }
}
