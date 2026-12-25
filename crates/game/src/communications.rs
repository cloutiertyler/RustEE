//! The communications phase: a tick's messages, each run as it is taken (`notes/parity.md` 5.1).
//!
//! `EEPhysics::ProcessCommunicationsTick` (005470b0) takes a communications tick only when no
//! granted physics tick is left. It sets the grant and the rate, then runs every message the
//! tick carries in the order the host sent them, whoever sent each, finishing one before it
//! looks at the next; only then does `EEPhysics::Update` (00546c63) run the physics ticks
//! granted, and with none granted it returns, the messages having run all the same. So what a
//! message means is read from the world the ones before it left, the last of two conflicting
//! messages wins, and the next communications tick's checksum, taken before that tick's
//! messages, shows what a tick without physics changed.
//!
//! [`World::execute_message`] is one message's `Execute`. Play over the original's protocol
//! calls it (`lockstep::original_feed`). Orders kept for a tick to come ([`World::submit`]: the
//! port's own lockstep, single player and saves) stay in the queue, which
//! [`World::step_with`] empties in this same phase, by player and number.
//!
//! What a step prepares for its commands it prepares once, at the first message since the last
//! physics tick ([`World::begin_commands`]): the tiles' blockers, counted as that tick left
//! them, and a new game's teams. The units a message makes wait for the end of the next physics
//! tick, as the original's wait on their owner's pending vector (`player+0x14`), also when the
//! tick of the message grants none; until then [`World::units_waiting`] holds and the
//! checksum's walk of the world's list does not meet them.

use crate::command::{Action, Command};
use crate::probe::Section;
use crate::world::World;

impl<'a> World<'a> {
    /// Runs one message of `player`'s now, as the actions it stands for, in order. `players`
    /// answers what an action asked of the computer players (a flare, a death) before the next
    /// action runs, as in a step ([`crate::participants`]). The clock stays where the last physics
    /// tick left it. A player the game does not have gives nothing.
    pub fn execute_message(
        &mut self,
        player: u8,
        actions: &[Action],
        players: &mut dyn FnMut(&mut World<'a>),
    ) {
        assert!(!self.added.ticking, "between physics ticks, one message at a time");
        if self.player(player).is_none() || actions.is_empty() {
            return;
        }
        let tick = self.tick();
        self.begin_commands(players);
        self.mark(Section::Commands, true);
        for (sequence, action) in (0u32..).zip(actions) {
            self.apply(Command { tick, player, sequence, action: *action });
            self.answer_now(players);
        }
        // The message's point was its own (`crate::clicked_point`).
        self.clicks = crate::clicked_point::NONE;
        self.mark(Section::Commands, false);
        self.added.ticking = false;
        assert_eq!(self.tick(), tick, "a message does not step the world");
    }

    /// Opens the communications phase, or goes on with it: what a tick's commands read is
    /// prepared at the first since the last physics tick, and the players lend their kit.
    pub(crate) fn begin_commands(&mut self, players: &mut dyn FnMut(&mut World<'a>)) {
        if !self.commanded {
            // Blockers are counted before anything plans a path this tick.
            self.mark(Section::Pathing, true);
            self.refresh_blockers();
            // The path areas are cut as the game is set up (`FUN_00427d42`, from
            // `EEWorld::SetUpGame_0052e7c8`), before any command: the upkeep joins what the
            // first commands build to its neighbours of the kind, where a cut made after them
            // would leave a gate one path area a piece.
            self.ensure_sub_sectors();
            self.mark(Section::Pathing, false);
            // A game whose file listed no teams forms them before its first tick, from the
            // stances it starts with (`FUN_0052df23`, from `EEWorld::SetUpGame_0052e7c8`).
            if !self.teams.formed {
                self.form_teams();
            }
            self.commanded = true;
        }
        self.added.ticking = true;
        self.lend_kit(players);
        assert!(self.teams.formed, "teams before the first command");
        assert!(self.added.ticking, "what a command makes waits for the tick's end");
    }

    /// Whether units made by messages wait for the next physics tick's end to be placed and
    /// listed. Never after a physics tick of a game not over; a save does not carry them, so the
    /// caller saves once they are in.
    pub fn units_waiting(&self) -> bool {
        let waiting = self.added.count > 0
            || self.unit_list.waiting().next().is_some()
            || !self.queued_unit_swaps().is_empty()
            || self.owner_lists.pending_count > 0;
        assert!(!waiting || self.commanded || self.over || self.added.ticking, "only so");
        waiting
    }

    /// Whether unit `id` was made by a message and waits on its owner's pending vector, which
    /// the original's checksum and dump do not meet. Projectiles tell it themselves
    /// ([`crate::active::WAITING`]).
    pub(crate) fn unit_waits(&self, id: u32) -> bool {
        let slots = self.unit_list.waiting().filter(|s| *s < self.unit_count);
        let mut units = slots.map(|s| &self.units[crate::map::index(s)]);
        let waits = units.any(|unit| unit.id == id);
        assert!(!waits || self.unit(id).is_some(), "made, so found");
        assert!(!waits || self.unit_list.waiting().next().is_some(), "among those waiting");
        waits
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::command::{Action, Command};
    use crate::world::World;
    use crate::world::tests::Fixture;

    fn nobody(_: &mut World<'_>) {}

    /// Two players beside the world's, on a map with room.
    fn wide() -> Fixture {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        fixture
    }

    /// Two players' speed changes between the same two physics ticks: the last to come is the
    /// game's, whoever sent it, and it is the speed of the tick after them.
    #[test]
    fn the_last_speed_change_to_come_wins() {
        for (first, second) in [(1u8, 2u8), (2, 1)] {
            let mut fixture = wide();
            let mut world = fixture.world(1);
            let speed_of = |player: u8| if player == 1 { 1.5f32 } else { 2.0 };
            for player in [first, second] {
                let action = Action::GameSpeed { speed: speed_of(player).to_bits() };
                world.execute_message(player, &[action], &mut nobody);
                assert_eq!(world.speed(), speed_of(player), "run at once");
            }
            world.step();
            let expected = if second == 1 { 75 } else { 100 };
            assert_eq!(world.now_milliseconds(), expected, "{first} then {second}");
        }
    }

    /// The path areas stand before the first command runs, as the original cuts them in its
    /// set-up: a message before the first tick finds every tile in one.
    #[test]
    fn the_path_areas_are_cut_before_the_first_command() {
        let mut fixture = wide();
        let mut world = fixture.world(1);
        assert_eq!(world.path_area_at((16, 16)), 0, "none as the world is made");
        let action = Action::GameSpeed { speed: 1.5f32.to_bits() };
        world.execute_message(1, &[action], &mut nobody);
        assert_eq!(world.tick(), 0, "no tick yet");
        assert_ne!(world.path_area_at((16, 16)), 0, "cut");
    }

    /// A message runs with no physics tick after it: the state changes, the clock and the
    /// generator do not, and nothing is left in the queue.
    #[test]
    fn a_message_needs_no_physics_tick() {
        let mut fixture = wide();
        let mut world = fixture.world(1);
        world.step();
        let (tick, random, clock) = (world.tick(), world.random_state(), world.now_milliseconds());
        assert!(world.at_war(1, 2), "at war from the start");
        world.execute_message(1, &[Action::SetStance { other: 2, war: false }], &mut nobody);
        assert!(!world.at_war(1, 2), "at peace at once");
        let after = (world.tick(), world.random_state(), world.now_milliseconds());
        assert_eq!(after, (tick, random, clock), "time stands still");
        assert!(world.pending_commands().is_empty(), "nothing waits");
        let before = world.checksum();
        world.execute_message(9, &[Action::Resign], &mut nobody);
        assert_eq!(world.checksum(), before, "nobody's message is nothing");
    }

    /// One player's messages run just before a step leave the world a step leaves whose queue
    /// held the same commands: the two ways to give orders share one phase.
    #[test]
    fn messages_before_a_step_equal_its_queued_commands() {
        let (mut first, mut second) = (wide(), wide());
        let (mut queued, mut told) = (first.world(3), second.world(3));
        let units: std::vec::Vec<u32> = [&mut queued, &mut told]
            .map(|world| {
                let one = world.spawn(1, 1, 20.5, 20.5, None).unwrap();
                let two = world.spawn(1, 1, 24.5, 22.5, None).unwrap();
                world.step();
                std::vec![one, two]
            })
            .concat();
        assert_eq!(units[..2], units[2..], "the same units in both");
        let mut sequence = 0;
        for round in 0..30u16 {
            for unit in &units[..2] {
                let action = Action::Move { unit: *unit, goal: (10 + round % 7, 30 - round % 5) };
                let tick = queued.tick();
                queued.submit(Command { tick, player: 1, sequence, action }).unwrap();
                sequence += 1;
                told.execute_message(1, &[action], &mut nobody);
            }
            queued.step();
            told.step();
            assert_eq!(queued.checksum(), told.checksum(), "round {round}");
        }
    }

    /// A unit made by a message waits for the next physics tick's end, whether the message's
    /// own tick granted one or not: until then it is on no list and the original's checksum
    /// does not see it.
    #[test]
    fn a_unit_made_by_a_message_waits_for_a_physics_tick() {
        let mut fixture = wide();
        let mut world = fixture.world(1);
        world.spawn(1, 1, 20.5, 20.5, None).unwrap();
        world.step();
        assert!(!world.units_waiting(), "a tick leaves nobody waiting");
        let before = world.original_checksum(crate::parity::OriginalCounters::default());
        world.begin_commands(&mut nobody);
        let made = world.spawn(1, 1, 26.5, 26.5, None).unwrap();
        world.added.ticking = false;
        assert!(world.units_waiting(), "made, not added");
        let after = world.original_checksum(crate::parity::OriginalCounters::default());
        assert_eq!(after, before, "on no list yet");
        world.step();
        assert!(!world.units_waiting(), "added at the tick's end");
        assert!(world.unit(made).is_some_and(|u| u.alive), "and alive");
    }
}
