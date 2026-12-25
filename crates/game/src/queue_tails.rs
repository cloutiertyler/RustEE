//! Goal queues 1 to 3 behind their heads (`u+0xbc`, `u+0xe4`, `u+0x10c`, the deques after goal
//! queue 0's): an Airport's and a carrier's commands for the airplanes they launch, whose heads
//! are `Unit::sorties`, and an airplane's queue 1, whose first goals are `Unit::queue_one` or
//! `Unit::rally` ([`crate::queue_one`]) **[sure, read from the code of 004412d4, 005e9664,
//! 005dd463, 005db641, 004bd8c9 and 0060147b]**.
//!
//! The original appends to these queues as to queue 0, with no bound: a shifted order for an
//! Airport, a carrier or a held airplane (`EEActiveGroup::DispatchGoal` 005dd463 and
//! `IssueMoveGoals_005db641`, `AppendGoal_004412d4(goal, k)`), an airport command whose append
//! flag is set (`EEMSetAirportCommand::Execute` 004bd8c9, `+0x20`) and an appending rally
//! click. Nothing ever advances them: a queue is only emptied (`ClearGoalQueue_005e9664`, or
//! its timer, which only an airplane's update asks), and every launch copies the whole queue in
//! order (`LaunchNextAirplane_0060147b`).
//!
//! Few units hold such a goal and fewer a second, so the port keeps the goals behind the heads
//! of every unit in one short list, oldest first, each with the unit's id and its queue; a
//! queue's own goals keep their order in it. The list holds [`TAILS_MAX`] **[port]**; a goal
//! past it stops the game, which would part from the original's without it.

use crate::behavior::Goal;
use crate::world::World;

/// The most goals all units hold behind the heads of their queues 1 to 3 **[port]**. None was
/// held in four games of one to three hours: only a person's shifted orders put one here.
pub const TAILS_MAX: usize = 4096;

const _: () = assert!(TAILS_MAX < u16::MAX as usize, "a count in a u16");

/// One waiting goal: the unit's id, the queue (1 to 3) and the goal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tail {
    pub unit: u32,
    pub queue: u8,
    pub goal: Goal,
}

const NO_TAIL: Tail = Tail { unit: 0, queue: 0, goal: crate::goal_queues::NO_GOAL };

/// Every goal waiting behind a head of queues 1 to 3, oldest first (see the module).
#[derive(Debug)]
pub(crate) struct Tails {
    entries: [Tail; TAILS_MAX],
    count: u16,
}

impl Tails {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: Tails = Tails { entries: [NO_TAIL; TAILS_MAX], count: 0 };

    /// What decides later play (`crate::world::fields`): the goals held.
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let Tails { entries: _, count } = self;
        let held = self.entries();
        assert_eq!(held.len(), usize::from(*count), "every goal held");
        assert!(held.len() <= TAILS_MAX, "a bounded list");
        held
    }

    /// The goals held, oldest first.
    pub(crate) fn entries(&self) -> &[Tail] {
        let held = &self.entries[..usize::from(self.count)];
        assert!(held.len() <= TAILS_MAX, "a bounded list");
        assert!(held.first().is_none_or(|t| t.goal.is_some()), "only goals wait");
        held
    }

    /// Forgets every goal, for a load that gives them out again.
    pub(crate) fn clear(&mut self) {
        self.count = 0;
        assert!(self.entries().is_empty(), "none held");
        assert_eq!(self.count, 0);
    }

    /// Adds `tail` last.
    pub(crate) fn push(&mut self, tail: Tail) {
        assert!((1..=3).contains(&tail.queue), "queue 0 has its own arena");
        assert!(tail.goal.is_some(), "only a goal waits");
        let at = usize::from(self.count);
        assert!(at < TAILS_MAX, "the goals of queues 1 to 3 are full: {at}, {TAILS_MAX} fit");
        self.entries[at] = tail;
        self.count += 1;
        assert_eq!(self.entries().last(), Some(&tail), "last");
    }

    /// Unit `old` is unit `new` from here, rebuilt in place: the copy made of it holds its goals
    /// (`EEComplexUnit::CopyFrom` 005e979b copies every queue, `crate::transfer`).
    pub(crate) fn follow(&mut self, old: u32, new: u32) {
        assert_ne!(old, new, "a new unit has an id of its own");
        for tail in self.entries.iter_mut().take(usize::from(self.count)) {
            if tail.unit == old {
                tail.unit = new;
            }
        }
        assert!(self.entries().iter().all(|t| t.unit != old), "none left to the old one");
    }

    /// Puts `goal` in the place of the goal held at `at`.
    pub(crate) fn set_goal(&mut self, at: usize, goal: Goal) {
        assert!(at < usize::from(self.count), "a goal held");
        assert!(goal.is_some(), "a goal still");
        self.entries[at].goal = goal;
    }

    /// Takes the first goal of unit `unit`'s queue `queue` out, none when nothing waits there.
    fn take(&mut self, unit: u32, queue: u8) -> Option<Goal> {
        let at = self.entries().iter().position(|t| t.unit == unit && t.queue == queue)?;
        let goal = self.entries[at].goal;
        self.entries.copy_within(at + 1..usize::from(self.count), at);
        self.count -= 1;
        assert!(goal.is_some(), "a goal held");
        assert!(usize::from(self.count) < TAILS_MAX, "one fewer");
        Some(goal)
    }
}

impl World<'_> {
    /// The goals behind the first of unit `unit`'s goal queue `queue` (1 to 3), in order.
    pub(crate) fn tail_goals(&self, unit: u32, queue: u8) -> impl Iterator<Item = Goal> + '_ {
        assert!((1..=3).contains(&queue), "queue 0 has its own arena");
        assert!(self.queue_tails.entries().len() <= TAILS_MAX, "a bounded list");
        let held = self.queue_tails.entries().iter();
        held.filter(move |t| t.unit == unit && t.queue == queue).map(|t| t.goal)
    }

    /// Appends `goal` to unit `index`'s goal queue `queue` behind what it holds
    /// (`AppendGoal_004412d4`); the copy appended is a goal of its own (`crate::crowding`).
    pub(crate) fn tail_push(&mut self, index: u32, queue: u8, goal: Goal) {
        assert!(index < self.unit_count, "a unit of the table");
        assert!(goal.is_some(), "a goal to append");
        let unit = self.units[crate::map::index(index)].id;
        self.queue_tails.push(Tail { unit, queue, goal });
        self.attack_goal_copied(index, &goal);
        self.goal_made(index, queue);
    }

    /// The last goal of unit `index`'s goal queue `queue` is made now (`EEUnitGoal`'s
    /// constructor 006283ab, `+0x10`), kept for the units whose rings ask it
    /// (`crate::order_markers`): the Airports and the carriers.
    pub(crate) fn goal_made(&mut self, index: u32, queue: u8) {
        assert!(queue <= 3, "four goal queues");
        assert!(index < self.unit_count, "a unit of the table");
        if !self.class_of(&self.units[crate::map::index(index)]).airport {
            return;
        }
        let now = self.now_milliseconds();
        self.unit_mut(index).goals_made[usize::from(queue)] = now;
    }

    /// Empties what waits behind the first of unit `index`'s goal queue `queue`, first first
    /// (`EEGoalQueueContainer::Clear_005f5ac9`); each goal is destroyed.
    pub(crate) fn tail_clear(&mut self, index: u32, queue: u8) {
        assert!((1..=3).contains(&queue), "queue 0 has its own arena");
        let unit = self.units[crate::map::index(index)].id;
        for _ in 0..TAILS_MAX {
            let Some(goal) = self.queue_tails.take(unit, queue) else { break };
            self.goal_dropped(index, &goal);
        }
        self.unit_mut(index).loaded_commands[usize::from(queue) - 1] = 0;
        assert!(self.tail_goals(unit, queue).next().is_none(), "emptied");
    }

    /// Every goal unit `index`'s goal queue `queue` holds was made by a load: `held` of them.
    pub(crate) fn commands_loaded(&mut self, index: u32, queue: u8, held: usize) {
        assert!((1..=3).contains(&queue), "queue 0 has its own arena");
        assert!(held <= TAILS_MAX + crate::rally::RALLIES_MAX, "a queue's goals");
        let count = u8::try_from(held).unwrap_or(u8::MAX);
        self.unit_mut(index).loaded_commands[usize::from(queue) - 1] = count;
    }

    /// Whether a load made the goal at `at`, counted from the first, of `unit`'s goal queue
    /// `queue`.
    pub(crate) fn is_loaded_command(
        &self,
        unit: &crate::units::Unit,
        queue: u8,
        at: usize,
    ) -> bool {
        assert!((1..=3).contains(&queue), "queue 0 has its own arena");
        assert!(at < TAILS_MAX + crate::rally::RALLIES_MAX, "a queue's goal");
        at < usize::from(unit.loaded_commands[usize::from(queue) - 1])
    }

    /// Appends `goal` to airport or carrier `index`'s command queue `1 + kind`
    /// (`Unit::sorties`): an empty queue takes it as its head. True when it heads the queue.
    pub(crate) fn append_sortie(&mut self, index: u32, kind: usize, goal: Goal) -> bool {
        assert!(kind < 3, "three kinds of airplane");
        assert!(goal.is_some(), "a command");
        if !self.units[crate::map::index(index)].sorties[kind].is_some() {
            self.set_sortie(index, kind, goal);
            return true;
        }
        let queue = u8::try_from(kind + 1).expect("at most 3");
        self.tail_push(index, queue, goal);
        false
    }

    /// Continues an FNV-1a `hash` over the goals held, nothing when there are none, so states
    /// without hash as before.
    pub(crate) fn hash_tails(&self, mut hash: u64) -> u64 {
        let before = hash;
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for tail in self.queue_tails.entries() {
            write(&tail.unit.to_le_bytes());
            write(&[tail.queue]);
            crate::units::hash_goal(&tail.goal, &mut write);
        }
        assert!(!self.queue_tails.entries().is_empty() || hash == before, "nothing to hash");
        assert!(self.queue_tails.entries().len() <= TAILS_MAX, "a bounded list");
        hash
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::behavior::Target;
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    /// A goal past a full list stops the game: the original's deque takes it.
    #[test]
    #[should_panic(expected = "the goals of queues 1 to 3 are full: 4096, 4096 fit")]
    fn a_goal_past_a_full_list_stops_the_game() {
        let mut tails = std::boxed::Box::new(Tails::EMPTY);
        let goal = Goal { target: Target::location(3, 3), player: true, attempts: 0 };
        for unit in 1..=u32::try_from(TAILS_MAX).unwrap() + 1 {
            tails.push(Tail { unit, queue: 1, goal });
        }
    }

    /// Goals appended to an airport's queues wait behind their heads in order, each queue its
    /// own; a replaced command empties what waited behind it and leaves the other queues; a
    /// killed airport's are all destroyed, the attacks' counts with them.
    #[test]
    fn appended_commands_wait_in_order() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        // A computer's airport: a person's goals raise no count (`crate::crowding`).
        crate::crowding::tests::played_by_computer(&mut world, 2);
        let airport = world.spawn(2, 1, 6.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let index = world.index_of(airport).unwrap();
        let place = |x| Goal { target: Target::location(x, 3), player: true, attempts: 0 };
        let attack = Goal { target: Target::Unit { id: target, tile: (7, 5) }, ..place(1) };
        assert!(world.append_sortie(index, 0, place(1)), "an empty queue's head");
        assert!(!world.append_sortie(index, 0, attack), "behind it");
        assert!(!world.append_sortie(index, 0, place(3)), "behind both");
        assert!(world.append_sortie(index, 2, place(4)), "another queue's head");
        assert!(!world.append_sortie(index, 2, place(5)));
        let held = |world: &World<'_>, k| world.tail_goals(airport, k).collect::<Vec<_>>();
        assert_eq!(held(&world, 1), [attack, place(3)], "in order");
        assert_eq!(held(&world, 3), [place(5)], "its own");
        assert_eq!(world.unit(target).unwrap().crowding, 1, "the copy counts");
        world.set_sortie(index, 0, place(6));
        assert!(held(&world, 1).is_empty(), "replaced whole");
        assert_eq!(world.unit(target).unwrap().crowding, 0, "and destroyed");
        assert_eq!(held(&world, 3), [place(5)], "the other queue kept");
        world.goals_dropped(index);
        assert!(world.queue_tails.entries().is_empty(), "the dead hold none");
    }
}
