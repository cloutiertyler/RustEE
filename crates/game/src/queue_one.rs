//! An airplane's goal queue 1 (`u+0xbc`, the second `EEGoalQueueContainer` of the four at
//! `u+0x94`, 0x28 bytes each) and its timer (`notes/actions.md` 11.1, `notes/movement.md`
//! 4.1.9) **[sure, read from the code of 005db641, 004bc873, 00600a5c, 0060147b, 005fe6aa,
//! 005f5aa2 and 005f5b43]**.
//!
//! A held airplane's queue 1 is where its orders wait for the launch: a move
//! (`IssueMoveGoals_005db641`, 005db6c4) and a scramble (`EEMScrambleAircraft::Execute`
//! 004bc873) put their location goal in queues 0 and 1 and start queue 1's timer, a rally
//! (`EEMSetRallyGoal::Execute` 004be00d) its goals in both. The airport takes a held airplane
//! whose queue 1 holds a goal and empties its queue 0 (`AirplaneAvailableToLaunch_00600a5c`),
//! and the launch (`LaunchNextAirplane_0060147b`) appends a copy of each of queue 1's goals to
//! queue 0 in order, before any command of the airport's: a goal the airplane can take
//! (slot 0x70) cloned, an attack on a target gone a move to the target's tile. Queue 1 itself
//! stays until its timer ends it: the airplane's update (`EEUCAirplane::UpdateUnit` 005fe6aa,
//! the call at 005fe811, every tick it is updated, whatever its action) asks each queue whose
//! timer runs (`+0x24`) and which holds a goal; once the timer's start (`+0x1c`) plus its
//! duration (`+0x20`) has reached the game's clock (unsigned), the queue is emptied and the
//! timer reset (`ExpireTimer_005f5aa2`). The move's timer is 1 ms long and the scramble's
//! 1000 ms, both started while the airplane is held, which is not updated, so the move's queue
//! 1 is emptied on the airplane's first update after its launch. A rally starts no timer, so
//! a rallied airplane's queue 1 lasts and every launch copies it again.
//!
//! The port keeps a rally's queue 1 as `Unit::rally` and the first goal any other order puts in
//! it as `Unit::queue_one` **[port: one queue in the original]**; whatever is appended behind
//! either waits in `crate::queue_tails`, in order.

use crate::behavior::Goal;
use crate::world::World;

/// The timer a move starts on a held airplane's queue 1 (`StartOrExtendTimer_005f5b43(1)` at
/// 005db8e8), in milliseconds.
pub const MOVE_MILLISECONDS: u32 = 1;
/// The timer a scramble starts (004bc90a).
pub const SCRAMBLE_MILLISECONDS: u32 = 1000;
/// The most goals queue 1 holds before its tail (`crate::queue_tails`): a rally's, or the first
/// goal of another order.
pub const QUEUE_ONE_MAX: usize = crate::rally::RALLIES_MAX;

impl World<'_> {
    /// `StartOrExtendTimer_005f5b43` on unit `index`'s queue 1: a timer not running starts at
    /// the game's clock; either way its duration grows by `milliseconds`.
    pub(crate) fn queue_one_timer(&mut self, index: u32, milliseconds: u32) {
        let now = self.game_milliseconds();
        let unit = self.unit_mut(index);
        let (start, duration) = unit.queue_one_timer.unwrap_or((now, 0));
        unit.queue_one_timer = Some((start, duration.wrapping_add(milliseconds)));
        assert!(unit.queue_one_timer.is_some(), "running");
        assert_eq!(unit.queue_one_timer.map(|t| t.1), Some(duration.wrapping_add(milliseconds)));
        assert!(start <= now, "started at or before the clock");
        assert!(milliseconds > 0, "a timer that extends");
    }

    /// Empties unit `index`'s queue 1 (`ClearGoalQueue_005e9664(1)`) and stops its timer
    /// (`Clear_005f5ac9` ends in `ResetTimer_005f5dcf`), so an order that fills it again
    /// starts the time anew.
    pub(crate) fn queue_one_clear(&mut self, index: u32) {
        // Its goal is destroyed (`crate::crowding`): an attack's copy counted as made.
        let held = self.units()[crate::map::index(index)].queue_one;
        self.goal_dropped(index, &held);
        self.tail_clear(index, 1);
        let unit = self.unit_mut(index);
        unit.queue_one = Goal::default();
        unit.queue_one_timer = None;
        unit.rally = crate::rally::Rallies::default();
        assert!(!unit.queue_one.is_some(), "emptied");
        assert!(unit.rally.is_empty(), "and the rally's");
        assert!(unit.alive || !unit.queue_one.is_some(), "nothing waits for the dead");
    }

    /// Appends `goal` to unit `index`'s queue 1 (`AppendGoal_004412d4(goal, 1)`), a goal of its
    /// own (`crate::crowding`): first in an empty queue, else behind all it holds.
    pub(crate) fn queue_one_append(&mut self, index: u32, goal: Goal) {
        assert!(goal.is_some(), "a goal to append");
        let unit = self.units()[crate::map::index(index)];
        if self.queue_one_held(&unit) {
            self.tail_push(index, 1, goal);
        } else {
            self.attack_goal_copied(index, &goal);
            self.unit_mut(index).queue_one = goal;
        }
        let after = self.units()[crate::map::index(index)];
        assert!(self.queue_one_held(&after), "queue 1 holds a goal");
    }

    /// Whether unit `unit`'s queue 1 holds a goal.
    pub(crate) fn queue_one_held(&self, unit: &crate::units::Unit) -> bool {
        let held = unit.queue_one.is_some() || !unit.rally.is_empty();
        assert!(!unit.queue_one.is_some() || unit.rally.is_empty(), "one or the other");
        assert!(held || !unit.queue_one.is_some(), "a goal held");
        assert!(unit.rally.goals().len() <= QUEUE_ONE_MAX, "a bounded queue");
        held
    }

    /// The first goals of unit `unit`'s queue 1, first first, and how many; what was appended
    /// behind them waits in the tail (`crate::queue_tails`).
    pub(crate) fn queue_one_goals(
        &self,
        unit: &crate::units::Unit,
    ) -> ([Goal; QUEUE_ONE_MAX], usize) {
        let mut goals = [Goal::default(); QUEUE_ONE_MAX];
        if unit.queue_one.is_some() {
            goals[0] = unit.queue_one;
            return (goals, 1);
        }
        let rallies = unit.rally.goals();
        for (goal, rally) in goals.iter_mut().zip(rallies) {
            *goal = Goal { target: self.rally_target(*rally), player: true, attempts: 0 };
        }
        assert!(rallies.len() <= QUEUE_ONE_MAX, "a bounded queue");
        assert!(goals[..rallies.len()].iter().all(Goal::is_some), "each a goal");
        assert!(goals[rallies.len()..].iter().all(|g| !g.is_some()), "the rest empty");
        (goals, rallies.len())
    }

    /// The airplane update's timers (005fe7a6..005fe82a, `ExpireTimer_005f5aa2`): unit
    /// `index`'s queue 1, when its timer runs and it holds a goal, is emptied and the timer
    /// reset once the timer's end has reached the game's clock.
    pub(crate) fn queue_one_expire(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some((start, duration)) = unit.queue_one_timer else { return };
        if !self.queue_one_held(&unit) {
            return;
        }
        if duration.wrapping_add(start) <= self.game_milliseconds() {
            self.queue_one_clear(index);
        }
        let after = self.units()[crate::map::index(index)];
        assert!(after.queue_one_timer.is_some() || !self.queue_one_held(&after), "ended");
        assert!(after.alive, "a living airplane");
        assert!(!after.held, "only an airplane out is updated");
    }
}
