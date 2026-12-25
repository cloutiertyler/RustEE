//! Goal queue 0 behind its head (`u+0x94`, a deque of goals; the head is `Unit::goal`): each
//! unit's waiting goals, nearest first, kept in one arena the world owns rather than in the
//! unit table, so a unit record holds only where its run lies and how long it is, while a
//! queue can grow as long as the original's.
//!
//! The original's deque has no bound. `AppendGoal_004412d4` pushes at the back through the
//! deque's `push_back` (`FUN_00402314`) without testing its length, `PushUnitGoal_005f05bd`
//! pushes the interrupted goal at the front the same way, and neither the commands that append
//! (the shift flag `+0xb5` of `EEActiveGroup::DispatchGoal` 005dd463) nor the computer players'
//! rallies test it either. The user's saved games hold queues of up to 35 goals behind a head;
//! the port's bounds sit far past them: a unit holds up to [`QUEUED_MAX`] goals behind its
//! head, all units together [`GOALS_MAX`] **[port]**. A goal past either stops the game
//! with both counts told: lost in silence, it would part the port from NeoEE without a word. A
//! load refuses a file that holds more.
//!
//! Each queue is a contiguous run of the arena, named by its start ([`Queued`]). As in
//! `crate::queues`, a queue that grows moves to the arena's top unless it is there already;
//! when the top reaches the end, the arena is packed again in the order the runs lie, with the
//! growing queue last. Where a run lies is never saved, hashed or compared: whether a goal fits
//! depends only on the queue's length and the goals held in all, so play is the same wherever
//! the runs lie, and the goals are hashed and saved in queue order as they were when every unit
//! carried its own.
//!
//! Beside each goal lies its point ([`Spot`]): a gather goal is made with one
//! (`EEUGGather::EEUGGather` 0060f6a4 writes `+0x20..+0x28`), so a gather goal queued behind
//! another keeps the point it was made with, and the interrupted head pushed back keeps the
//! point it had (`crate::behavior::gather_conditions`). An interrupted attack goal keeps the
//! point its GetDestination stored the same way (`EEUGAttackUnit` `+0x20..+0x28`), which the
//! slide past a comrade reads when it is at the head again (`crate::pair_rules`; sea game 833,
//! tick 14,436). Every other goal has none, but the first waypoint of an interrupted walk that
//! leads to a gather or an attack: that goal, one of its own in the original's queue, is the
//! port's `Chain::order`, so its points lie beside the waypoint.

use crate::behavior::{Goal, Target};
use crate::units::Unit;
use crate::world::World;

/// The most goals that wait behind a unit's head **[port]**. A computer player's ship whose
/// walks were interrupted again and again gained 64 goals each thousand ticks (party 7110, its
/// 08000025 from tick 8,069 to 13,530: `crate::laid_waypoints`), which three hours of game at
/// the defaults, 216,000 ticks, would make 13,824.
pub const QUEUED_MAX: usize = 16_383;
/// The most goals all queues hold at once **[port]**: four such ships, or eight people who each
/// send 120 units through thirty points (28,800) and two of them; one of the user's saved games
/// holds 1,585.
pub const GOALS_MAX: usize = 65_534;

const _: () = assert!(QUEUED_MAX <= u16::MAX as usize, "a length in a half word");
const _: () = assert!(QUEUED_MAX > 64 * 216, "three hours of interrupted walks");
const _: () = assert!(GOALS_MAX < u16::MAX as usize, "a start in a u16");
const _: () = assert!(GOALS_MAX > 4 * QUEUED_MAX, "four whole queues fit");
const _: () = assert!(GOALS_MAX > 5 * 1585, "far past the most goals in the saves");
const _: () = assert!(size_of::<Queued>() == 4, "the unit record keeps four bytes of it");

/// A waiting goal's point (`+0x20..+0x28`): a gather goal's, or the one an interrupted attack
/// goal last stored (slot 31, `0060b9e8`), none before its first; none for every other goal.
pub type Spot = Option<(f32, f32, f32)>;
/// A waiting gather goal's standing point (`+0x2c`, `+0x30`), the last its GetDestination
/// (0060f76d) found, else where it was made, on its point (0060f6a4); a waiting build goal's
/// point (`+0x20`, 0060bec0), none while it is only where its site stands; a loaded attack
/// goal's, the origin (`crate::restore::saved_standing`); none for every other.
/// The head's is the unit's `approach`. The height the goal was made with (`+0x34`) is not kept
/// **[gap: a standing point's is 0 once GetDestination has found one]**.
pub type Standing = Option<(f32, f32)>;

/// The standing point of a goal made at `spot`.
fn made_at(spot: Spot) -> Standing {
    let standing = spot.map(|(x, y, _)| (x, y));
    assert!(standing.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
    standing
}

/// Where a unit's waiting goals lie in the arena: the run's start (0 for none) and length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Queued {
    at: u16,
    count: u16,
}

impl Queued {
    /// Whether no goal waits.
    pub fn is_empty(&self) -> bool {
        assert!(self.count > 0 || self.at == 0, "an empty queue lies nowhere");
        assert!(usize::from(self.count) <= QUEUED_MAX, "a bounded queue");
        self.count == 0
    }

    /// How many goals wait.
    pub fn len(&self) -> u32 {
        assert!(usize::from(self.count) <= QUEUED_MAX, "a bounded queue");
        assert!(self.count > 0 || self.at == 0, "an empty queue lies nowhere");
        u32::from(self.count)
    }

    /// The handle with where it lies forgotten, for comparing two worlds' units.
    pub(crate) fn placeless(self) -> Queued {
        let blank = Queued { at: 0, count: self.count };
        assert_eq!(blank.len(), self.len(), "the same length");
        blank
    }
}

/// The arena, and beside each place the unit slot of the last run placed to start there,
/// which packing reads to walk the runs in the order they lie.
#[derive(Debug)]
pub(crate) struct GoalQueues {
    goals: [Goal; GOALS_MAX],
    /// Each goal's point, beside it.
    spots: [Spot; GOALS_MAX],
    /// Each goal's standing point, beside it too.
    standing: [Standing; GOALS_MAX],
    owners: [u32; GOALS_MAX],
    /// The first place past the last run placed: a run at the top grows in place.
    top: u16,
    /// The goals the queues hold, wherever they lie.
    held: u16,
}

pub(crate) const NO_GOAL: Goal = Goal { target: Target::None, player: false, attempts: 0 };

impl GoalQueues {
    #[allow(clippy::large_stack_arrays, reason = "built once, as part of the world")]
    pub(crate) const EMPTY: GoalQueues = GoalQueues {
        goals: [NO_GOAL; GOALS_MAX],
        spots: [None; GOALS_MAX],
        standing: [None; GOALS_MAX],
        owners: [0; GOALS_MAX],
        top: 0,
        held: 0,
    };

    /// Puts the arena back as [`GoalQueues::EMPTY`], in place: it is 3 MB, more than a main
    /// thread's stack spares for a copy.
    pub(crate) fn reset(&mut self) {
        self.goals.fill(NO_GOAL);
        self.spots.fill(None);
        self.standing.fill(None);
        self.owners.fill(0);
        (self.top, self.held) = (0, 0);
        assert!(self.goals.iter().all(|goal| !goal.is_some()), "no goal held");
    }

    /// What decides later play (`crate::world::fields`): how many goals are held, against the
    /// arena's bound. Where the runs lie is no rule's, and each unit's goals are compared with
    /// it (`World::goals_queued`).
    pub(crate) fn decides(&self) -> impl core::fmt::Debug + PartialEq + '_ {
        let GoalQueues { goals: _, spots: _, standing: _, owners: _, top, held } = self;
        assert!(held <= top, "every goal below the top");
        assert!(usize::from(*held) <= GOALS_MAX, "goals of the arena");
        held
    }

    /// Counts one held too few, for a test that the count alone is noticed.
    #[cfg(test)]
    pub(crate) fn miscount(&mut self) {
        self.held -= 1;
    }

    /// Forgets every queue, for a load that gives them out again.
    pub(crate) fn clear(&mut self) {
        (self.top, self.held) = (0, 0);
        assert_eq!(self.top, 0);
        assert_eq!(self.held, 0);
    }
}

impl World<'_> {
    /// The goals waiting behind `unit`'s head, nearest first.
    pub fn goals_queued(&self, unit: &Unit) -> &[Goal] {
        let start = usize::from(unit.queued.at);
        let goals = &self.goal_queues.goals[start..start + usize::from(unit.queued.count)];
        assert!(start + goals.len() <= usize::from(self.goal_queues.top), "below the top");
        assert!(!goals.is_empty() || unit.queued.at == 0, "an empty queue lies nowhere");
        goals
    }

    /// Moves unit `index`'s run to the arena's very end, for a test of what packing does next.
    #[cfg(test)]
    pub(crate) fn queue_to_the_end(&mut self, index: u32) {
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (usize::from(queued.at), usize::from(queued.count));
        let end = GOALS_MAX - length;
        assert!(length > 0 && start + length <= end, "a run with room to move");
        self.goal_queues.goals.copy_within(start..start + length, end);
        self.goal_queues.spots.copy_within(start..start + length, end);
        self.goal_queues.standing.copy_within(start..start + length, end);
        self.goal_queues.owners[end] = index;
        self.goal_queues.top = u16::try_from(GOALS_MAX).expect("bounded");
        self.units[crate::map::index(index)].queued.at = u16::try_from(end).expect("bounded");
        assert_eq!(self.goals_held(), u32::from(queued.count), "the only queue");
    }

    /// Fills every queue's room with the goals of new units, for a test of what goes on then.
    #[cfg(test)]
    pub(crate) fn fill_goal_queues(&mut self) {
        let middle = u16::try_from(self.map().side() / 2).unwrap();
        let target = Target::location(middle, middle);
        let goal = Goal { target, player: true, attempts: 0 };
        let at = f32::from(middle) + 0.5;
        for _ in 0..=GOALS_MAX / QUEUED_MAX {
            let more = QUEUED_MAX.min(GOALS_MAX - usize::from(self.goal_queues.held));
            if more == 0 {
                break;
            }
            let id = self.spawn(1, 1, at, at, None).unwrap();
            let index = self.index_of(id).unwrap();
            self.unit_mut(index).goal = goal;
            self.goals_open(index, 0, goal, more);
        }
        assert_eq!(self.goals_held() as usize, GOALS_MAX, "full");
    }

    /// The goals waiting behind the head of the unit at `index`, to change in place.
    pub(crate) fn goals_queued_mut(&mut self, index: u32) -> &mut [Goal] {
        let queued = self.units[crate::map::index(index)].queued;
        let start = usize::from(queued.at);
        let end = start + usize::from(queued.count);
        assert!(end <= usize::from(self.goal_queues.top), "below the top");
        assert!(end > start || queued.at == 0, "an empty queue lies nowhere");
        &mut self.goal_queues.goals[start..end]
    }

    /// The points of the goals waiting behind `unit`'s head, beside [`World::goals_queued`].
    pub fn spots_queued(&self, unit: &Unit) -> &[Spot] {
        let start = usize::from(unit.queued.at);
        let spots = &self.goal_queues.spots[start..start + usize::from(unit.queued.count)];
        assert!(start + spots.len() <= usize::from(self.goal_queues.top), "below the top");
        assert_eq!(spots.len(), self.goals_queued(unit).len(), "one point a goal");
        spots
    }

    /// The standing points of the goals waiting behind `unit`'s head, beside
    /// [`World::goals_queued`].
    pub fn standing_queued(&self, unit: &Unit) -> &[Standing] {
        let start = usize::from(unit.queued.at);
        let standing = &self.goal_queues.standing[start..start + usize::from(unit.queued.count)];
        assert!(start + standing.len() <= usize::from(self.goal_queues.top), "below the top");
        assert_eq!(standing.len(), self.goals_queued(unit).len(), "one a goal");
        standing
    }

    /// Gives the goal at place `at` of unit `index`'s queue the standing point it has (an
    /// interrupted goal's, a saved one's).
    pub(crate) fn goal_stands(&mut self, index: u32, at: u32, standing: Standing) {
        let queued = self.units[crate::map::index(index)].queued;
        assert!(at < queued.len(), "a goal of the queue");
        assert!(standing.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
        self.goal_queues.standing[usize::from(queued.at) + crate::map::index(at)] = standing;
    }

    /// The goal that comes up next behind `unit`'s head, none when nothing waits.
    pub fn goal_front(&self, unit: &Unit) -> Goal {
        let front = self.goals_queued(unit).first().copied().unwrap_or_default();
        assert!(front.is_some() == !unit.queued.is_empty(), "only goals wait");
        assert!(usize::from(unit.queued.count) <= QUEUED_MAX, "a bounded queue");
        front
    }

    /// The goals all queues hold.
    pub fn goals_held(&self) -> u32 {
        let held = u32::from(self.goal_queues.held);
        assert!(held <= u32::from(self.goal_queues.top), "every goal below the top");
        assert!(held as usize <= GOALS_MAX);
        held
    }

    /// Asserts that unit `index`'s queue takes `more` goals: the original's always does, so a
    /// goal without room must stop the game rather than be lost (see the module).
    fn goal_room(&self, index: u32, more: usize) {
        let unit = &self.units[crate::map::index(index)];
        let (id, waiting) = (unit.id, usize::from(unit.queued.count));
        let held = usize::from(self.goal_queues.held);
        assert!(
            waiting + more <= QUEUED_MAX,
            "unit {id:#010x}'s goal queue is full: {waiting} wait, {more} more, {QUEUED_MAX} fit"
        );
        assert!(
            held + more <= GOALS_MAX,
            "the goal queues are full: {held} held, {more} more for {id:#010x}, {GOALS_MAX} fit"
        );
    }

    /// Puts `goal`, with its point `spot`, first behind unit `index`'s head
    /// (`PushUnitGoal_005f05bd` with keep).
    pub(crate) fn goal_push_front(&mut self, index: u32, goal: Goal, spot: Spot) {
        assert!(goal.is_some(), "only a goal waits");
        self.goal_insert(index, 0, goal, spot);
        assert_eq!(self.goals_queued(&self.units[crate::map::index(index)])[0], goal, "first");
    }

    /// Puts `goal`, with its point `spot`, last (`AppendGoal_004412d4`).
    pub(crate) fn goal_push_back(&mut self, index: u32, goal: Goal, spot: Spot) {
        assert!(goal.is_some(), "only a goal waits");
        let count = usize::from(self.units[crate::map::index(index)].queued.count);
        self.goal_insert(index, count, goal, spot);
        // A repair of a ship is made with the ship's place, which it keeps while it waits.
        if let Some(point) = self.moving_site_point(&goal.target) {
            self.goal_stands(index, u32::try_from(count).expect("bounded"), Some(point));
        }
        let unit = &self.units[crate::map::index(index)];
        assert!(self.goals_queued(unit).last() == Some(&goal), "at the back");
    }

    /// Takes the front goal out of unit `index`'s queue with its point, none when nothing
    /// waits; a gather's standing point is the unit's again, and so is a build goal's (`+0x20`),
    /// an attack's with its height (`+0x20..+0x28`; none when it was never asked, whatever the
    /// goal before it stored), or that of the goal a walk's first waypoint leads to.
    pub(crate) fn goal_pop_front(&mut self, index: u32) -> (Goal, Spot) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        if self.units[crate::map::index(index)].queued.is_empty() {
            return (Goal::default(), None);
        }
        let waiting = self.units[crate::map::index(index)].queued.count;
        let queued = self.units[crate::map::index(index)].queued;
        let standing = self.goal_queues.standing[usize::from(queued.at)];
        let mut front = self.goal_remove(index, 0);
        let chain = &self.units[crate::map::index(index)].chain;
        let walked = !chain.behind && chain.leads_from(&front.0);
        let order = if walked { chain.order.target } else { front.0.target };
        if matches!(order, Target::Unit { .. }) {
            // The unit's `spot` is a gather's alone: the attack's point is its `approach`.
            let point = front.1.take();
            let unit = &mut self.units[crate::map::index(index)];
            unit.approach = point.map(|(x, y, _)| (x, y));
            unit.lead_height = point.map(|(_, _, z)| z);
            assert_eq!(unit.queued.count, waiting - 1, "one fewer");
            return front;
        }
        let own = matches!(front.0.target, Target::Gather { .. } | Target::Build { .. });
        if front.1.is_some() || standing.is_some() || own {
            // Its height is not kept while it waits: 0, as every standing point's is but a
            // moving resource's own **[port]**.
            let unit = &mut self.units[crate::map::index(index)];
            (unit.approach, unit.lead_height) = (standing, None);
        }
        assert!(front.0.is_some(), "a waiting goal");
        assert_eq!(self.units[crate::map::index(index)].queued.count, waiting - 1, "one fewer");
        front
    }

    /// The head goes and the front goal comes up in its place with its point
    /// (`AdvanceGoalQueue`): the head is destroyed (`crate::crowding`) and the new head, none
    /// when nothing waited, returned.
    pub(crate) fn goal_come_up(&mut self, index: u32) -> Goal {
        // The head's slot 19 is called before it is popped (`crate::computer::abandoned`).
        self.head_goal_leaves(index);
        self.garrison_head_leaves(index);
        let unit = self.units[crate::map::index(index)];
        if unit.chain.waits_behind(&unit.goal, &self.goal_front(&unit)) {
            self.lay_waypoints_down(index);
        }
        let (next, spot) = self.goal_pop_front(index);
        self.head_dropped(index);
        let unit = &mut self.units[crate::map::index(index)];
        unit.goal = next;
        unit.spot = spot;
        // A laid waypoint takes its walk up again (`crate::laid_waypoints`).
        self.take_waypoints_up(index);
        // A build or attack goal that waited has the point it kept, which came up with it.
        assert!(spot.is_none() || next.is_some(), "only a goal has a point");
        let head = self.units[crate::map::index(index)].goal;
        assert!(head == next || next.auto() && head.target == next.target, "the front came up");
        head
    }

    /// Takes the points beside the goal at place `at` of unit `index`'s queue, leaving it none.
    pub(crate) fn goal_points_taken(&mut self, index: u32, at: usize) -> (Spot, Standing) {
        let queued = self.units[crate::map::index(index)].queued;
        assert!(at < usize::from(queued.count), "a goal of the queue");
        let place = usize::from(queued.at) + at;
        let queues = &mut self.goal_queues;
        assert!(place < usize::from(queues.top), "below the top");
        (queues.spots[place].take(), queues.standing[place].take())
    }

    /// Empties unit `index`'s queue, destroying its goals (`crate::crowding`).
    pub(crate) fn goals_clear(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        for at in 0..usize::from(unit.queued.count) {
            let goal = self.goals_queued(&unit)[at];
            self.goal_dropped(index, &goal);
            self.short_path_dropped(index, &goal);
        }
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (queued.at, queued.count);
        if length > 0 && start + length == self.goal_queues.top {
            self.goal_queues.top = start;
        }
        self.goal_queues.held -= length;
        self.units[crate::map::index(index)].queued = Queued::default();
        assert!(self.goal_queues.held <= self.goal_queues.top, "the rest still held");
        assert!(self.units[crate::map::index(index)].queued.is_empty(), "emptied");
    }

    /// Unit `index` is deleted: the room its waiting goals took is given back, and the waypoints
    /// of its walk go. `EEComplexUnit::Kill` (005ed43f) empties the goal queues as a unit dies;
    /// the port keeps them for the dying actions, their ends already counted
    /// ([`World::goals_dropped`]), so this counts nothing. A slot is never used again, so kept
    /// goals held their room for the rest of the game, and a full arena loses the living's.
    pub(crate) fn deleted_goals_go(&mut self, index: u32) {
        assert!(self.units[crate::map::index(index)].deleted, "a body keeps its goals");
        self.dead_goals_go(index);
        assert!(self.units[crate::map::index(index)].queued.is_empty(), "no goal waits");
    }

    /// The goals that waited behind the head of unit `index` as it died, which the port kept, and
    /// the waypoints of its walk: gone, uncounted.
    pub(crate) fn dead_goals_go(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        assert!(!unit.alive || unit.deleted, "the dead's goals");
        let (start, length) = (unit.queued.at, unit.queued.count);
        if length > 0 && start + length == self.goal_queues.top {
            self.goal_queues.top = start;
        }
        self.goal_queues.held -= length;
        let unit = &mut self.units[crate::map::index(index)];
        unit.queued = Queued::default();
        unit.chain = crate::routes::Chain::default();
        assert!(self.goal_queues.held <= self.goal_queues.top, "the rest still held");
    }

    /// Puts `goal` in place of the goal at place `at` of unit `index`'s queue (a swap's
    /// `ReplaceUnit`, `crate::unit_swaps`).
    pub(crate) fn goal_queued_set(&mut self, index: u32, at: u32, goal: Goal) {
        let queued = self.units[crate::map::index(index)].queued;
        assert!(at < queued.len(), "a goal of the queue");
        assert!(goal.is_some(), "a goal");
        self.goal_queues.goals[usize::from(queued.at) + crate::map::index(at)] = goal;
    }

    /// Gives unit `index`, which holds no queue, the `goals` a load read for it with their
    /// `spots`, nearest first. The caller checked that they fit, as the load's edge does.
    pub(crate) fn goals_restore(&mut self, index: u32, goals: &[Goal], spots: &[Spot]) {
        assert!(goals.len() <= QUEUED_MAX, "the edge refused a longer queue");
        assert_eq!(goals.len(), spots.len(), "one point a goal");
        assert!(self.units[crate::map::index(index)].queued.is_empty(), "no queue yet");
        for (at, (goal, spot)) in goals.iter().zip(spots).enumerate() {
            self.goal_insert(index, at, *goal, *spot);
        }
        assert_eq!(self.goals_queued(&self.units[crate::map::index(index)]), goals, "restored");
    }

    /// Puts `goal` at place `at` of unit `index`'s queue, the goals from there moving back one.
    pub(crate) fn goal_insert(&mut self, index: u32, at: usize, goal: Goal, spot: Spot) {
        let length = usize::from(self.units[crate::map::index(index)].queued.count);
        assert!(at <= length, "a place in the queue or just past it");
        assert!(goal.is_some(), "a goal");
        self.goal_room(index, 1);
        let start = self.goals_to_top(index, 1);
        self.goal_queues.owners[start] = index;
        let goals = &mut self.goal_queues.goals;
        goals.copy_within(start + at..start + length, start + at + 1);
        goals[start + at] = goal;
        let spots = &mut self.goal_queues.spots;
        spots.copy_within(start + at..start + length, start + at + 1);
        spots[start + at] = spot;
        let standing = &mut self.goal_queues.standing;
        standing.copy_within(start + at..start + length, start + at + 1);
        standing[start + at] = made_at(spot);
        self.goal_queues.top += 1;
        self.goal_queues.held += 1;
        let queued = &mut self.units[crate::map::index(index)].queued;
        queued.at = u16::try_from(start).expect("a start below GOALS_MAX");
        queued.count += 1;
        assert!(usize::from(queued.count) <= QUEUED_MAX, "the bound kept");
        assert_eq!(self.goals_queued(&self.units[crate::map::index(index)])[at], goal, "placed");
    }

    /// Puts `goal` at place `at` of unit `index`'s queue `many` times over, without points, for
    /// the caller to set each ([`World::goal_queued_set`]): a run is laid in one move of the
    /// goals behind it.
    pub(crate) fn goals_open(&mut self, index: u32, at: usize, goal: Goal, many: usize) {
        let length = usize::from(self.units[crate::map::index(index)].queued.count);
        assert!(at <= length, "a place in the queue or just past it");
        assert!(goal.is_some() && many > 0, "goals to put");
        self.goal_room(index, many);
        let start = self.goals_to_top(index, many);
        let queues = &mut *self.goal_queues;
        queues.owners[start] = index;
        let (from, end) = (start + at, start + length);
        queues.goals.copy_within(from..end, from + many);
        queues.goals[from..from + many].fill(goal);
        queues.spots.copy_within(from..end, from + many);
        queues.spots[from..from + many].fill(None);
        queues.standing.copy_within(from..end, from + many);
        queues.standing[from..from + many].fill(None);
        let more = u16::try_from(many).expect("bounded");
        queues.top += more;
        queues.held += more;
        let queued = &mut self.units[crate::map::index(index)].queued;
        queued.at = u16::try_from(start).expect("a start below GOALS_MAX");
        queued.count += more;
        assert_eq!(usize::from(queued.count), length + many, "all of them");
    }

    /// Takes the first `many` goals out of unit `index`'s queue in one move of the rest. They
    /// are laid waypoints, whose points are none, so the unit's own stay as they are.
    pub(crate) fn goals_cut(&mut self, index: u32, many: usize) {
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (usize::from(queued.at), usize::from(queued.count));
        assert!(many <= length, "goals of the queue");
        let queues = &mut *self.goal_queues;
        assert!(queues.goals[start..start + many].iter().all(Goal::auto), "laid waypoints");
        queues.goals.copy_within(start + many..start + length, start);
        queues.spots.copy_within(start + many..start + length, start);
        queues.standing.copy_within(start + many..start + length, start);
        let fewer = u16::try_from(many).expect("bounded");
        if start + length == usize::from(queues.top) {
            queues.top -= fewer;
        }
        queues.held -= fewer;
        let count = queued.count - fewer;
        let at = if count == 0 { 0 } else { queued.at };
        self.units[crate::map::index(index)].queued = Queued { at, count };
        assert!(self.goal_queues.held <= self.goal_queues.top, "the rest still held");
    }

    /// Takes the goal at place `at` out of unit `index`'s queue with its point, the rest moving
    /// up.
    fn goal_remove(&mut self, index: u32, at: usize) -> (Goal, Spot) {
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (usize::from(queued.at), usize::from(queued.count));
        assert!(at < length, "a goal of the queue");
        let goals = &mut self.goal_queues.goals;
        let taken = goals[start + at];
        goals.copy_within(start + at + 1..start + length, start + at);
        let spot = self.goal_queues.spots[start + at];
        self.goal_queues.spots.copy_within(start + at + 1..start + length, start + at);
        self.goal_queues.standing.copy_within(start + at + 1..start + length, start + at);
        if start + length == usize::from(self.goal_queues.top) {
            self.goal_queues.top -= 1;
        }
        self.goal_queues.held -= 1;
        let queued = &mut self.units[crate::map::index(index)].queued;
        queued.count -= 1;
        if queued.count == 0 {
            queued.at = 0;
        }
        assert!(taken.is_some(), "a goal taken");
        assert_eq!(usize::from(self.units[crate::map::index(index)].queued.count), length - 1);
        (taken, spot)
    }

    /// Places unit `index`'s run at the arena's top with `more` free places past it, moving it
    /// there or packing the arena first; returns its start. The caller checked for room.
    fn goals_to_top(&mut self, index: u32, more: usize) -> usize {
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (usize::from(queued.at), usize::from(queued.count));
        let top = usize::from(self.goal_queues.top);
        let at_top = length > 0 && start + length == top;
        if at_top && top + more <= GOALS_MAX {
            return start;
        }
        if !at_top && top + length + more <= GOALS_MAX {
            // Moved whole to the top; the places it left lie unused until the next packing.
            self.goal_queues.goals.copy_within(start..start + length, top);
            self.goal_queues.spots.copy_within(start..start + length, top);
            self.goal_queues.standing.copy_within(start..start + length, top);
            self.goal_queues.top += queued.count;
            self.units[crate::map::index(index)].queued.at = u16::try_from(top).expect("bounded");
            self.goal_queues.owners[top] = index;
            assert!(usize::from(self.goal_queues.top) + more <= GOALS_MAX, "room for more");
            return top;
        }
        self.pack_goals(index);
        // An empty queue has no place of its own, so its start is the packed top.
        let start = usize::from(self.goal_queues.top) - length;
        let at = usize::from(self.units[crate::map::index(index)].queued.at);
        assert!(length == 0 || at == start, "packed last");
        assert!(usize::from(self.goal_queues.top) + more <= GOALS_MAX, "room for more");
        start
    }

    /// Packs every run to the arena's bottom in the order they lie, unit `last`'s moved to the
    /// top. A place's owner names a run still there when that unit's run starts at it.
    fn pack_goals(&mut self, last: u32) {
        self.goals_turned_to_the_top(last);
        let (end, mut cell, mut top) = (usize::from(self.goal_queues.top), 0usize, 0usize);
        for _ in 0..GOALS_MAX {
            if cell >= end {
                break;
            }
            let owner = self.goal_queues.owners[cell];
            let units = &self.units[..crate::map::index(self.unit_count)];
            let found = units.get(crate::map::index(owner)).map(|unit| unit.queued);
            let run = found.filter(|run| run.count > 0 && usize::from(run.at) == cell);
            let Some(run) = run else {
                cell += 1;
                continue;
            };
            let moved = usize::from(run.count);
            self.goal_queues.goals.copy_within(cell..cell + moved, top);
            self.goal_queues.spots.copy_within(cell..cell + moved, top);
            self.goal_queues.standing.copy_within(cell..cell + moved, top);
            self.goal_queues.owners[top] = self.goal_queues.owners[cell];
            self.units[crate::map::index(owner)].queued.at = u16::try_from(top).expect("bounded");
            (top, cell) = (top + moved, cell + moved);
        }
        self.goal_queues.top = u16::try_from(top).expect("bounded");
        assert_eq!(self.goal_queues.top, self.goal_queues.held, "packed: nothing unused below");
        assert!(top <= GOALS_MAX, "within the arena");
    }

    /// Turns the arena from unit `index`'s run up, so that the run lies last and every place
    /// past it as many lower, in place: a queue may be longer than the stack should hold.
    fn goals_turned_to_the_top(&mut self, index: u32) {
        let queued = self.units[crate::map::index(index)].queued;
        let (start, length) = (usize::from(queued.at), usize::from(queued.count));
        let top = usize::from(self.goal_queues.top);
        assert!(start + length <= top, "below the top");
        if length == 0 {
            return;
        }
        let queues = &mut *self.goal_queues;
        queues.goals[start..top].rotate_left(length);
        queues.spots[start..top].rotate_left(length);
        queues.standing[start..top].rotate_left(length);
        queues.owners[start..top].rotate_left(length);
        for unit in &mut self.units[..crate::map::index(self.unit_count)] {
            if unit.queued.count > 0 && unit.queued.at > queued.at {
                unit.queued.at -= queued.count;
            }
        }
        let at = u16::try_from(top - length).expect("bounded");
        self.units[crate::map::index(index)].queued.at = at;
        assert_eq!(usize::from(at) + length, top, "last");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{GOALS_MAX, QUEUED_MAX};
    use crate::behavior::{Goal, Target};
    use crate::world::tests::Fixture;
    use std::vec::Vec;

    fn at(x: u16) -> Goal {
        Goal { target: Target::location(x % 60, 7), player: x % 2 == 0, attempts: 0 }
    }

    /// The point kept beside goal `at(x)`: none for every third.
    fn spot(x: u16) -> super::Spot {
        (x % 3 != 0).then_some((f32::from(x), 0.5, 0.0))
    }

    /// Three units' queues grow in turn, at the front and the back, each moving to the top,
    /// until the arena is packed; every queue keeps its goals in order through the moves and
    /// the packing, each beside its point, popping and clearing give places back, a full queue refuses one more at the
    /// back, and one pushed at its front drops its last.
    #[test]
    fn queues_keep_their_goals_through_moves_and_packing() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let ids: Vec<u32> =
            (0..3u8).map(|i| world.spawn(1, 1, 2.5 + f32::from(i), 3.5, None).unwrap()).collect();
        let index: Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        let mut expected: [Vec<(Goal, super::Spot)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
        let mut packed = false;
        for round in 0..6000usize {
            let which = round % 3;
            if round % 7 == 6 && !expected[which].is_empty() {
                assert_eq!(world.goal_pop_front(index[which]), expected[which].remove(0));
            }
            let x = u16::try_from(round % 997).unwrap();
            let (goal, point) = (at(x), spot(x));
            let top = world.goal_queues.top;
            if round % 5 == 0 {
                world.goal_push_front(index[which], goal, point);
                expected[which].insert(0, (goal, point));
            } else {
                world.goal_push_back(index[which], goal, point);
                expected[which].push((goal, point));
            }
            packed |= world.goal_queues.top < top;
            // The queue pushed to each round, and all three now and then and around a packing.
            let all = round % 64 == 0 || world.goal_queues.top < top;
            for (slot, id) in ids.iter().enumerate().filter(|(slot, _)| all || *slot == which) {
                let unit = world.unit(*id).unwrap();
                let goals: Vec<Goal> = expected[slot].iter().map(|e| e.0).collect();
                let spots: Vec<super::Spot> = expected[slot].iter().map(|e| e.1).collect();
                assert_eq!(world.goals_queued(unit), &goals[..], "in order");
                assert_eq!(world.spots_queued(unit), &spots[..], "each beside its point");
                let standing: Vec<_> = spots.iter().map(|s| super::made_at(*s)).collect();
                assert_eq!(world.standing_queued(unit), &standing[..], "and its standing point");
            }
        }
        assert!(packed, "the arena was packed on the way");
        let total = expected.iter().map(Vec::len).sum::<usize>();
        assert_eq!(world.goals_held() as usize, total, "the goals held");
        world.goals_clear(index[1]);
        assert_eq!(world.goals_held() as usize, total - expected[1].len());
        assert!(world.unit(ids[1]).unwrap().queued.is_empty(), "cleared");
        while expected[0].len() < QUEUED_MAX {
            world.goal_push_back(index[0], at(3), None);
            expected[0].push((at(3), None));
        }
        let goals: Vec<Goal> = expected[0].iter().map(|e| e.0).collect();
        assert_eq!(world.goals_queued(world.unit(ids[0]).unwrap()), &goals[..], "to its bound");
        assert_eq!(world.goal_pop_front(index[1]), (Goal::default(), None), "nothing to pop");
    }

    /// A world with every queue's room taken, and a walker with a goal and none waiting, for the
    /// tests of what stops the game then.
    fn full_world(play: impl FnOnce(&mut crate::world::World<'_>, u32)) {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        let walker = world.spawn(1, 1, 24.5, 32.5, None).unwrap();
        world.fill_goal_queues();
        let index = world.index_of(walker).unwrap();
        world.push_goal(index, at(3), false);
        assert!(world.unit(walker).unwrap().queued.is_empty(), "none waits yet");
        play(&mut world, index);
    }

    /// The original's queues have no bound, so a goal appended with every place taken stops the
    /// game and tells the counts.
    #[test]
    #[should_panic(expected = "the goal queues are full: 65534 held, 1 more")]
    fn a_goal_appended_to_full_queues_stops_the_game() {
        full_world(|world, index| world.goal_push_back(index, at(4), None));
    }

    /// A head pushed back by a new goal has no place to wait in: the game stops too.
    #[test]
    #[should_panic(expected = "the goal queues are full: 65534 held, 1 more")]
    fn a_goal_interrupted_with_the_queues_full_stops_the_game() {
        full_world(|world, index| world.push_goal(index, at(4), true));
    }

    /// One unit's queue at its bound, the arena with room: a run of two more stops the game.
    #[test]
    #[should_panic(expected = "goal queue is full: 16383 wait, 2 more, 16383 fit")]
    fn a_unit_with_a_full_queue_stops_the_game() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 2.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.goals_open(index, 0, at(1), QUEUED_MAX);
        assert_eq!(world.goals_held() as usize, QUEUED_MAX, "to its bound");
        world.goals_open(index, 0, at(2).as_auto(), 2);
    }

    /// A run of laid waypoints goes in and out of a queue in one move each, with the arena
    /// packed on the way: the goals around it keep their order and their points, and so do the
    /// queues that lie before and after it.
    #[test]
    fn a_run_goes_in_and_out_in_one_move() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let ids: Vec<u32> =
            (0..3u8).map(|i| world.spawn(1, 1, 2.5 + f32::from(i), 3.5, None).unwrap()).collect();
        let index: Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        for (slot, x) in [(0, 1), (0, 2), (1, 4), (1, 5), (1, 7), (2, 8), (2, 10)] {
            world.goal_push_back(index[slot], at(x), spot(x));
        }
        let held = |world: &crate::world::World<'_>, slot: usize| -> Vec<Goal> {
            world.goals_queued(world.unit(ids[slot]).unwrap()).to_vec()
        };
        let laid = at(20).as_auto();
        // Every place past the runs lies unused, so the middle one's goals are turned to the
        // top and all are packed.
        world.goal_queues.top = u16::try_from(GOALS_MAX).unwrap();
        world.goals_open(index[1], 1, laid, 300);
        let mut whole = std::vec![at(4)];
        whole.extend([laid; 300]);
        whole.extend([at(5), at(7)]);
        assert_eq!(held(&world, 1), whole, "in the middle of its goals");
        let unit = *world.unit(ids[1]).unwrap();
        let spots = world.spots_queued(&unit);
        assert_eq!((spots[0], spots[1]), (spot(4), None), "a laid goal has no point");
        assert_eq!((spots[301], spots[302]), (spot(5), spot(7)), "each beside its point");
        assert_eq!(
            (held(&world, 0), held(&world, 2)),
            (std::vec![at(1), at(2)], std::vec![at(8), at(10)])
        );
        assert_eq!((world.goal_queues.top, world.goals_held()), (307, 307), "packed");
        assert_eq!(world.goal_pop_front(index[1]), (at(4), spot(4)));
        world.goals_cut(index[1], 300);
        assert_eq!(held(&world, 1), [at(5), at(7)], "the rest");
        let unit = *world.unit(ids[1]).unwrap();
        assert_eq!(world.spots_queued(&unit), &[spot(5), spot(7)], "beside their points");
        assert_eq!(world.goals_held(), 6, "the goals held");
    }

    /// A unit with no queue takes its first goal when the arena is full to its end, so packing
    /// makes the room: the goal goes past the other unit's run, which keeps its own.
    #[test]
    fn an_empty_queue_starts_past_the_packed_ones() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        let ids: Vec<u32> =
            (0..2u8).map(|i| world.spawn(1, 1, 2.5 + f32::from(i), 3.5, None).unwrap()).collect();
        let index: Vec<u32> = ids.iter().map(|id| world.index_of(*id).unwrap()).collect();
        world.goal_push_back(index[0], at(1), spot(1));
        world.goal_push_back(index[0], at(2), spot(2));
        // Every place past the run lies unused, as moves leave them.
        world.goal_queues.top = u16::try_from(GOALS_MAX).unwrap();
        world.goal_push_back(index[1], at(4), spot(4));
        assert_eq!(world.goals_queued(world.unit(ids[0]).unwrap()), &[at(1), at(2)], "kept");
        assert_eq!(world.goals_queued(world.unit(ids[1]).unwrap()), &[at(4)], "past them");
        assert_eq!((world.goal_queues.top, world.goals_held()), (3, 3), "packed");
    }

    /// Units with goals waiting are killed one after another for 600 ticks, others taking their
    /// places. At every tick's end the goals held are those of the units and bodies still there,
    /// and once the bodies are gone nothing is held. Kept goals of the deleted would have filled
    /// the arena in a long game.
    #[test]
    fn the_deleted_hold_no_goals() {
        let mut fixture = Fixture::new();
        fixture.classes[1].rot_milliseconds = 200;
        let mut world = fixture.world(5);
        let (mut standing, mut deleted) = (Vec::new(), 0);
        for tick in 0..600u32 {
            if tick < 400 && tick % 10 == 0 {
                let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).goal = at(1);
                for x in 2..7 {
                    world.goal_push_back(index, at(x), spot(x));
                }
                standing.push(index);
            }
            if tick % 10 == 5 && !standing.is_empty() {
                let index = standing.remove(0);
                world.unit_mut(index).hit_points = 0;
                world.kill(index);
            }
            world.step();
            let there = world.units().iter().filter(|u| !u.deleted);
            let owned: u32 = there.map(|u| u.queued.len()).sum();
            assert_eq!(world.goals_held(), owned, "at tick {tick}");
            deleted = world.units().iter().filter(|u| u.deleted).count();
        }
        assert_eq!((deleted, world.goals_held()), (40, 0), "all gone, and their goals");
    }
}
