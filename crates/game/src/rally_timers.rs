//! The timers of an airport's goal queues 1 to 3 (`EEGoalQueueContainer+0x1c..+0x24` at
//! `unit+0x94 + 0x28·i`): its commands for fighters, bombers and the rest, timed
//! (`notes/actions.md` 11.1, `notes/command_panel.md` 10) **[sure, read from the code of
//! 004b7c6d, 004bd8c9, 005f5b43, 005f5dcf and 005f5b29]**.
//!
//! A timed airport command (`EEMSetAirportCommand` 12 to 15) starts a minute on each queue it
//! fills. `EEMIncrementRallyTimer` (0x8e) starts a minute or adds one, on each selected Airport
//! whose queue holds a goal. Nothing in the simulation reads these timers: only an airplane's
//! update ends a queue by its timer, and on its own queues (`crate::queue_one`). The panel's
//! three timed-rally buttons show them, and a saved game keeps them.

use crate::world::World;

/// The aircraft carriers' objects, which keep an airport's queues but do not take the message
/// (it asks for object 0x42, the Airport).
const CARRIERS: [u16; 2] = [0x7e, 0x7f];
/// What a timed command and the message each give a timer (`push 60000`).
pub const RALLY_MILLISECONDS: u32 = 60_000;
/// The queues a timer runs on: the fighters', the bombers' and the rest's (queues 1 to 3).
pub const TIMERS: usize = 3;

/// A running timer's start and duration, in game milliseconds.
pub type Timer = (u32, u32);

impl World<'_> {
    /// `EEMIncrementRallyTimer::Execute` (004b7c6d) on one of the sender's airports: the timer
    /// of goal queue `queue` (1 to 3), if that holds a goal, starts at the game's clock unless
    /// it runs, and lasts a minute more (`StartOrExtendTimer_005f5b43`). The buttons send no
    /// other queue; the message's other values do nothing here **[port]**.
    pub(crate) fn order_rally_timer(&mut self, player: u8, airport: u32, queue: u8) {
        let Some(index) = self.owned(player, airport) else { return };
        let kind = usize::from(queue).wrapping_sub(1);
        let unit = self.units()[crate::map::index(index)];
        let held = unit.sorties.get(kind).is_some_and(crate::behavior::Goal::is_some);
        if !self.class_of(&unit).airport || CARRIERS.contains(&unit.class) || !held {
            return;
        }
        let now = self.game_milliseconds();
        let (start, duration) = unit.rally_timers[kind].unwrap_or((now, 0));
        let timer = (start, duration.wrapping_add(RALLY_MILLISECONDS));
        self.unit_mut(index).rally_timers[kind] = Some(timer);
        assert!(start <= now, "started at or before the clock");
        assert!((1..=3).contains(&queue), "one of the commands' queues");
    }

    /// A timed airport command's timer on unit `index`'s queue of `kind`: reset
    /// (`ResetTimer_005f5dcf`), then a minute from now.
    pub(crate) fn rally_timer_restart(&mut self, index: u32, kind: usize) {
        let now = self.game_milliseconds();
        self.unit_mut(index).rally_timers[kind] = Some((now, RALLY_MILLISECONDS));
        assert!(kind < TIMERS, "one of the commands' queues");
        assert!(self.units()[crate::map::index(index)].alive, "a living airport");
    }

    /// What is left of unit `unit`'s timer on its queue of `kind` (`GetTimerRemaining_005f5b29`):
    /// start plus duration less the game's clock, wrapping below 0 once it has run out, and 0
    /// with no timer.
    pub fn rally_timer_left(&self, unit: u32, kind: usize) -> u32 {
        assert!(kind < TIMERS, "one of the commands' queues");
        let timer = self.unit(unit).and_then(|u| u.rally_timers[kind]);
        let left = timer.map_or(0, |(start, duration)| {
            duration.wrapping_sub(self.game_milliseconds()).wrapping_add(start)
        });
        assert!(timer.is_some() || left == 0, "nothing runs");
        left
    }
}

#[cfg(test)]
mod tests {
    use super::RALLY_MILLISECONDS;
    use crate::command::{Action, Command};
    use crate::world::World;

    /// The message does nothing for a queue without a command; with one it starts a minute, and
    /// again adds another to the same start; command 12 restarts its queue's timer; the timer
    /// runs on below 0, and another player's message does nothing.
    #[test]
    fn a_rally_timer_starts_extends_and_runs_out() {
        crate::behavior::aircraft::tests::with_airfield(|world| {
            let airport = world.spawn(1, 6, 5.5, 3.5, None).unwrap();
            let mut sequence = 0;
            let mut order = |world: &mut World<'_>, player: u8, action: Action| {
                sequence += 1;
                world.submit(Command { tick: world.tick(), player, sequence, action }).unwrap();
                world.step();
            };
            let more = |queue| Action::IncrementRallyTimer { airport, queue };
            order(world, 1, more(1));
            assert_eq!(world.unit(airport).unwrap().rally_timers, [None; 3], "no command");
            let command = |command| Action::AirportCommand {
                airport,
                command,
                tile: (2, 2),
                target: None,
                append: false,
            };
            order(world, 1, command(8));
            assert_eq!(world.unit(airport).unwrap().rally_timers, [None; 3], "not timed");
            let start = world.game_milliseconds();
            order(world, 1, more(1));
            order(world, 2, more(1));
            order(world, 1, more(0));
            order(world, 1, more(4));
            let once = [Some((start, RALLY_MILLISECONDS)), None, None];
            assert_eq!(world.unit(airport).unwrap().rally_timers, once, "a minute");
            order(world, 1, more(1));
            let twice = Some((start, 2 * RALLY_MILLISECONDS));
            assert_eq!(world.unit(airport).unwrap().rally_timers[0], twice, "another");
            let left = 2 * RALLY_MILLISECONDS - (world.game_milliseconds() - start);
            assert_eq!(world.rally_timer_left(airport, 0), left);
            assert_eq!(world.rally_timer_left(airport, 1), 0, "the bombers' is not running");
            let start = world.game_milliseconds();
            order(world, 1, command(15));
            let all = [Some((start, RALLY_MILLISECONDS)); 3];
            assert_eq!(world.unit(airport).unwrap().rally_timers, all, "15 restarts all three");
            let start = world.game_milliseconds();
            let tile = (3, 2);
            let behind =
                Action::AirportCommand { airport, command: 14, tile, target: None, append: true };
            order(world, 1, behind);
            let again = Some((start, RALLY_MILLISECONDS));
            assert_eq!(world.unit(airport).unwrap().rally_timers[0], again, "appended, anew");
            assert_eq!(world.tail_goals(airport, 1).count(), 1, "behind the first");
            // A command that replaces the queue's stops its timer (`Clear_005f5ac9`).
            order(world, 1, command(9));
            let stopped = world.unit(airport).unwrap().rally_timers;
            assert!(stopped[1].is_none() && stopped[2].is_some(), "the bombers' alone");
            while world.game_milliseconds() <= start + RALLY_MILLISECONDS {
                world.step();
            }
            assert!(world.rally_timer_left(airport, 2) > u32::MAX / 2, "run on below 0");
            assert!(world.unit(airport).unwrap().sorties[2].is_some(), "its command stays");
        });
    }
}
