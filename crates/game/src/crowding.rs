//! The crowding count (`u+0x318`): how many computer attack goals were made on a unit, which
//! a computer's attacker reads to spread its sub-group over the enemies it lists
//! (`crate::computer::targeting`, the last factor of slot 2 at 00461854).
//!
//! It is a counter, not a census. `EEUGAttackUnit`'s constructor (0060ad45) raises it on the
//! target it is given when the attacker's owner is not human (player slot 29, `IsHuman`) and the
//! attacker's class lacks `class+0x620` (the projectiles' classes); the destructor (0060ae77)
//! lowers it, when not already 0, on the goal's target *then*, under the same test made then.
//! Between the two, a goal may change its target in place (`SetTarget` 0060b544, from
//! `GiveUpOnUnreachableTarget_0062cd12`, the airplanes' secondary target, a converted target,
//! the gate part a goal on a gate is turned to as it is made or later), which moves nothing, so the first target keeps
//! its raise and the second loses one it never had. A goal read from a saved game is made by
//! the plain constructor (00628755), which raises nothing, and each unit of a loaded game has the
//! count it was saved with (`EEComplexUnit::Save` 005e6c29 writes `+0x318`, `Restore` 005e191d
//! reads it back, `crate::restore_state`), which the goals' destruction lowers, that of a queue the
//! load empties because one of its goals names a unit that is gone among them
//! (`World::restore_wars`). So
//! the count is kept, saved with the port's own games, and moved only where the original makes
//! or destroys an attack goal:
//!
//! - made: a goal given to a unit (`World::push_goal`, `World::append_goal`,
//!   `World::give_order`), and an airport's command given to the airplane it launches;
//! - destroyed: a head goal replaced without being kept, the queue cleared
//!   (`ClearGoalQueue_005e9664`) or advanced past it (`AdvanceGoalQueue_005eae25`),
//!   and every goal of a unit as it is killed (`EEComplexUnit::Kill` 005ed43f
//!   clears all its goal queues). The goal an auto waypoint leads to (`crate::routes::Chain`)
//!   waits in the original's queue behind the waypoints, so it is destroyed with the waypoint
//!   at the head.
//!
//! A unit built anew for another owner or class takes the old one's count with it
//! (`EEComplexUnit::CopyFrom` 005e979b copies `+0x318`), though the goals that raised it name the
//! old unit and lower that one as they end. For another owner, its goals' clones count twice over:
//! made as the old unit's, destroyed as the new one's ([`World::cloned_goals_end`]). The goals an
//! airport keeps as its commands for each kind of airplane
//! (`Unit::sorties`, its goal queues 1 to 3) are goals of the airport: each raises the count when
//! it is made and lowers it when it is replaced or the airport is killed
//! ([`World::set_sortie`]), and each airplane's copy counts again as its own goal.

use crate::behavior::{Goal, Target};
use crate::goal_queues::Spot;
use crate::units::Unit;
use crate::world::World;

impl World<'_> {
    /// Whether `attacker`'s attack goals count (both 0060ad45 and 0060ae77): its owner is not
    /// human, and its class is not one of the projectiles' (`class+0x620`, set by the class
    /// constructor 0061c35b for unit classes 9, 11, 12 and 20).
    fn crowds(&self, attacker: &Unit) -> bool {
        self.crowds_for(attacker, self.is_human(attacker.owner))
    }

    /// [`World::crowds`] where the attacker's owner is known to be `human` or not, as in a load,
    /// whose computer players take their seats after its goals are resolved.
    fn crowds_for(&self, attacker: &Unit, human: bool) -> bool {
        let class = self.class_of(attacker).unit_class;
        let projectile = crate::cloak::UNDETECTING_UNIT_CLASSES.contains(&class);
        let crowds = !human && !projectile;
        assert!(!crowds || !human, "a computer's or the world's");
        assert!(!crowds || !projectile, "never a projectile's");
        crowds
    }

    /// `EEUGAttackUnit::EEUGAttackUnit` (0060ad45): an attack goal made for unit `index` raises
    /// its target's count, and its owner's attack goals (`crate::war`); any other goal raises
    /// nothing. Returns the goal as made, aimed by [`World::attack_goal_aimed`].
    #[must_use = "the goal made is the one to keep"]
    pub(crate) fn attack_goal_made(&mut self, index: u32, goal: Goal) -> Goal {
        let Target::Unit { id, .. } = goal.target else { return goal };
        let attacker = self.units[crate::map::index(index)];
        if !attacker.alive {
            return goal;
        }
        let Some(target) = self.index_of(id) else {
            self.war_goal_on_replaced(attacker.owner, id, true);
            return goal;
        };
        let made = self.attack_goal_aimed(index, goal);
        // Its family test reads the part the goal aims at (0060ae3e).
        let aimed = match made.target {
            Target::Unit { id, .. } => self.index_of(id).unwrap_or(target),
            _ => target,
        };
        assert!(matches!(made.target, Target::Unit { .. }), "aiming picks among units");
        self.attack_goal_counted(index, (target, aimed));
        made
    }

    /// [`World::attack_goal_made`] with the point the goal is made with (`+0x20..+0x28`), when
    /// that is not its target's: the constructor (0060ad45) points the goal at the part of a
    /// chain it picks (`+0x30`, and its tile `+0x34`, 0060adea to 0060ae16), but takes the point
    /// from the unit it was asked for (0060ae19 to 0060ae2d), that unit's tile's centre at height
    /// 0. So a goal made against the head of a gate or a wall aims at one part and stands on
    /// another's tile until its GetDestination (0060af05) stores a point of its own. An order's
    /// copies are asked for the part itself (0060b017), so theirs is that part's.
    pub(crate) fn attack_goal_asked(&mut self, index: u32, goal: Goal) -> (Goal, Spot) {
        let made = self.attack_goal_made(index, goal);
        let (Target::Unit { id: asked, .. }, Target::Unit { id: aimed, .. }) =
            (goal.target, made.target)
        else {
            return (made, None);
        };
        let Some(asked) = self.unit(asked).filter(|_| asked != aimed) else { return (made, None) };
        let (x, y) = self.attack_tile(asked);
        let point = (f32::from(x) + 0.5, f32::from(y) + 0.5, 0.0);
        assert!(point.0 >= 0.0 && point.1 >= 0.0, "a point of the map");
        assert_ne!(asked.id, aimed, "another part than the one it aims at");
        (made, Some(point))
    }

    /// The attack goal just made at unit `index`'s head keeps `asked` as its point, when it is
    /// not its target's ([`World::attack_goal_asked`]).
    pub(crate) fn asked_point_kept(&mut self, index: u32, asked: Spot) {
        let Some((x, y, z)) = asked else { return };
        let unit = self.unit_mut(index);
        assert!(matches!(unit.goal.target, Target::Unit { .. }), "an attack goal's");
        assert!(x >= 0.0 && y >= 0.0, "a point of the map");
        (unit.approach, unit.lead_height) = (Some((x, y)), Some(z));
    }

    /// A member's copy of its group's goal (`EEActiveGroup::DispatchGoal` 005dd463 clones it for
    /// each, 0060b017): constructed again, but with the group's leader still as its attacker, so
    /// it aims where the leader's did ([`World::attacked_part`]) whatever the member is. A
    /// priest at the head of a selection sent at an Airport keeps every member on the Airport,
    /// where a mech of its own would have shot the runway piece beside it **[sure: probed in
    /// NeoEE, mixed game 320 at tick 6,242]**. It raises the counts as any attack goal does.
    pub(crate) fn attack_goal_copied(&mut self, index: u32, goal: &Goal) {
        let Target::Unit { id, .. } = goal.target else { return };
        if !self.units[crate::map::index(index)].alive {
            return;
        }
        let Some(target) = self.index_of(id) else {
            self.war_goal_on_replaced(self.units[crate::map::index(index)].owner, id, true);
            return;
        };
        let before = self.units[crate::map::index(target)].crowding;
        self.attack_goal_counted(index, (target, target));
        let after = self.units[crate::map::index(target)];
        assert!(after.id == id, "aimed as the group's was");
        assert!(after.crowding - before <= 1, "counted once at most");
    }

    /// The counts an attack goal of living unit `index` raises as it is constructed: the
    /// crowding of the unit `given` it, then the owner's goals by the unit `aimed` at (the
    /// constructor's order).
    fn attack_goal_counted(&mut self, index: u32, (given, aimed): (u32, u32)) {
        let attacker = self.units[crate::map::index(index)];
        assert!(attacker.alive, "a dead unit makes no goal");
        if self.crowds(&attacker) {
            let unit = self.unit_mut(given);
            unit.crowding = unit.crowding.saturating_add(1);
            assert!(unit.crowding > 0, "raised");
        }
        self.war_goal_made(attacker.owner, aimed);
    }

    /// The goal an order gives a group to attack unit `aimed`, made with `leader` as its attacker
    /// (0060ad45, from `EEMAttackUnit::Execute` 004b3aa9 and the trigger order 005b1f5b) before
    /// each member takes a copy. It raises the counts as a unit's goal does, and never lowers
    /// them: `EEActiveGroup::DispatchGoal`, its copies given, writes null over its attacker
    /// (`+0x2c`, 005ddd9d), so when the group finishes (005dd2aa) the destructor finds none
    /// (0060ae85) and passes both counts by. NeoEE's player counts one attack goal more for good
    /// with every such order (game 97006, ticks 6,036 and 6,513).
    pub(crate) fn group_attack_goal_made(&mut self, leader: u32, aimed: u32) {
        let (Some(index), Some(target)) = (self.index_of(leader), self.index_of(aimed)) else {
            return;
        };
        let tile = self.attack_tile(&self.units[crate::map::index(target)]);
        let goal = Goal { target: Target::Unit { id: aimed, tile }, player: true, attempts: 0 };
        let made = self.attack_goal_made(index, goal);
        assert!(matches!(made.target, Target::Unit { .. }), "an attack on a unit");
        assert!(made.player, "an order's");
    }

    /// The target an attack goal of unit `index` on a chain's head is made with (0060adb3 to
    /// 0060ade8): a gate's door, or an Airport before its runway, gives way at once to the part
    /// `PickGateChainPart_006311a8` picks for the attacker, unless that is a priest (unit
    /// classes 13, 14 and 26). The count goes up on the head all the same. Any other goal stays
    /// as it is.
    pub(crate) fn attack_goal_aimed(&self, index: u32, goal: Goal) -> Goal {
        let Target::Unit { id, .. } = goal.target else { return goal };
        let Some(target) = self.index_of(id) else { return goal };
        let chained = self.chain_next(target).is_some() && self.chain_container(target).is_none();
        let attacker = self.units[crate::map::index(index)];
        let priest = matches!(self.class_of(&attacker).unit_class, 13 | 14 | 26);
        if !chained || priest || !attacker.alive {
            return goal;
        }
        let Some(part) = self.pick_gate_part(index, target).filter(|part| *part != index) else {
            return goal;
        };
        let picked = self.units[crate::map::index(part)];
        let tile = self.attack_tile(&picked);
        assert!(self.chain_holds(target, part), "a part of the chain given");
        assert!(picked.id != attacker.id, "never itself");
        Goal { target: Target::Unit { id: picked.id, tile }, ..goal }
    }

    /// `EEUGAttackUnit::~EEUGAttackUnit` (0060ae77): an attack goal of unit `index` destroyed
    /// lowers its owner's attack goals (`crate::war`), then the count of the unit it aims at
    /// now, unless that is 0. A dead unit's goals were destroyed as it was killed
    /// ([`World::goals_dropped`]), so it lowers nothing more.
    pub(crate) fn goal_dropped(&mut self, index: u32, goal: &Goal) {
        // A load goal or a passenger's clone of one takes its set with it (`crate::behavior`).
        self.load_goal_dropped(index, goal);
        let Target::Unit { id, .. } = goal.target else { return };
        let attacker = self.units[crate::map::index(index)];
        if !attacker.alive {
            return;
        }
        self.sidesteps_dropped(index, id);
        let Some(target) = self.index_of(id) else {
            self.war_goal_on_replaced(attacker.owner, id, false);
            return;
        };
        self.war_goal_dropped(attacker.owner, target);
        let computer = self.recording.stranding == Some(attacker.owner);
        let human = !computer && self.is_human(attacker.owner);
        self.crowding_lowered((&attacker, human), target);
    }

    /// The destructor's own count (0060aeaf): an attack goal of `attacker`, whose owner is
    /// `human` or not, aimed at the unit at `target` lowers that unit's, unless it is 0.
    pub(crate) fn crowding_lowered(&mut self, (attacker, human): (&Unit, bool), target: u32) {
        if !self.crowds_for(attacker, human) {
            return;
        }
        let unit = self.unit_mut(target);
        let before = unit.crowding;
        unit.crowding = before.saturating_sub(1);
        assert!(unit.crowding <= before, "only lowered");
        assert!(before == 0 || unit.crowding == before - 1, "by one");
    }

    /// The head goal of unit `index` is destroyed (the caller replaces it), with the goal its
    /// auto waypoints lead to when the head is one of them.
    pub(crate) fn head_dropped(&mut self, index: u32) {
        let unit = self.units[crate::map::index(index)];
        self.goal_dropped(index, &unit.goal);
        self.short_path_dropped(index, &unit.goal);
        if unit.chain.head(&unit.goal).is_some() {
            self.goal_dropped(index, &unit.chain.order);
            self.short_path_dropped(index, &unit.chain.order);
        }
        assert!(unit.chain.head(&unit.goal).is_none() || unit.chain.order.is_some());
        assert!(index < self.unit_count, "a unit of the table");
    }

    /// Every goal of unit `index` is destroyed, as `EEComplexUnit::Kill` (005ed43f) clears its
    /// goal queues: the head (with what its auto waypoints lead to) and those waiting behind.
    pub(crate) fn goals_dropped(&mut self, index: u32) {
        self.head_dropped(index);
        let unit = self.units[crate::map::index(index)];
        let count = self.goals_queued(&unit).len();
        for at in 0..count {
            let goal = self.goals_queued(&unit)[at];
            self.goal_dropped(index, &goal);
        }
        // An airport's commands are goal queues 1 to 3 (`Unit::sorties`).
        for (queue, sortie) in (1u8..).zip(unit.sorties) {
            self.goal_dropped(index, &sortie);
            self.tail_clear(index, queue);
        }
        assert!(count <= crate::goal_queues::QUEUED_MAX, "a bounded queue");
        assert_eq!(self.goals_queued(&unit).len(), count, "the goals stay where they are");
    }

    /// The goals of unit `index` as it passes to player `owner`, as unit `made` when that is in
    /// a slot of its own: `EEComplexUnit::CopyFrom` (005e979b) clones queue 0 into the new unit
    /// (goal slot 4) and tells each clone its unit (slot 15), and `ChangeUnitOwner_00638670`
    /// empties the new unit's queue (`ClearGoalQueue_005e9664`). Two of the original's own
    /// faults follow, which NeoEE's players see and the port keeps:
    ///
    /// - An attack goal's clone (0060b017) is constructed with the *old* unit as its attacker, so
    ///   the old owner's war count and the target's crowding go up (0060ad45), and destroyed as
    ///   the new unit's, so the *new* owner's go down (0060ae77). The old owner keeps an attack
    ///   goal that never ends, and the new one is a goal short, back to contact while one of its
    ///   units still attacks.
    /// - A build goal's clone leaves its site as the new owner's (slot 19, 0060cace), whose
    ///   manager sends one of its own citizens to the old owner's site or removes it
    ///   (`crate::computer::abandoned`).
    ///
    /// Called while `index` still is the old unit, its own goals not yet dropped. **[gap: the
    /// clones of an airport's commands, queues 1 to 3, raise the new owner's count in
    /// [`World::set_sortie`]]**
    #[allow(clippy::large_stack_arrays, reason = "one queue's, as a unit changes hands")]
    pub(crate) fn cloned_goals_end(&mut self, index: u32, (owner, made): (u8, Option<u32>)) {
        let old = self.units[crate::map::index(index)];
        assert!(old.alive, "the old unit still stands");
        assert_ne!(old.owner, owner, "another player's now");
        let waits = old.chain.head(&old.goal).is_some();
        let mut clones = [Goal::default(); crate::goal_queues::QUEUED_MAX + 2];
        clones[0] = old.goal;
        clones[1] = if waits { old.chain.order } else { Goal::default() };
        let queued = self.goals_queued(&old);
        clones[2..2 + queued.len()].copy_from_slice(queued);
        let clones = &mut clones[..2 + queued.len()];
        for goal in clones.iter_mut() {
            *goal = self.attack_goal_made(index, *goal);
        }
        // Slot 19 is asked of every goal of the queue before any is destroyed. The clone has
        // counted itself on no site; the old goal may have.
        let held = made.map_or([0; 1], |id| [id]);
        // ORIGINAL BUG: the site is still the old owner's.
        for goal in clones.iter() {
            let mut goal = *goal;
            if let Target::Build { work, .. } = &mut goal.target {
                work.counted = false;
            }
            self.site_left(owner, &goal, &held);
        }
        // ORIGINAL BUG: the clone is made as the old owner's and destroyed as the new one's.
        for goal in clones.iter() {
            self.heirs_attack_dropped((&old, owner), goal);
        }
    }

    /// The clone `goal` of an attack goal of `old` destroyed as its new `owner`'s (0060ae77).
    fn heirs_attack_dropped(&mut self, (old, owner): (&Unit, u8), goal: &Goal) {
        let Target::Unit { id, .. } = goal.target else { return };
        let Some(target) = self.index_of(id) else {
            self.war_goal_on_replaced(owner, id, false);
            return;
        };
        self.war_goal_dropped(owner, target);
        self.crowding_lowered((&Unit { owner, ..*old }, self.is_human(owner)), target);
        assert_ne!(old.owner, owner, "another player's");
        assert_ne!(old.id, id, "a unit never attacks itself");
    }

    /// Airport `index`'s command for airplanes of kind `kind` (`Unit::sorties`, goal queue
    /// `1 + kind`) becomes `goal` alone: the new goal is made (0060ad45) before those it
    /// replaces are destroyed (0060ae77), as the group's goal is made before
    /// `ClearGoalQueue_005e9664` empties the queue (`crate::queue_tails`).
    pub(crate) fn set_sortie(&mut self, index: u32, kind: usize, goal: Goal) {
        assert!(kind < 3, "three kinds of airplane");
        assert!(index < self.unit_count, "a unit of the table");
        let old = self.units[crate::map::index(index)].sorties[kind];
        // A copy: the command was made, and aimed, before (`World::attacked_part`).
        self.attack_goal_copied(index, &goal);
        self.goal_dropped(index, &old);
        self.tail_clear(index, u8::try_from(kind + 1).expect("at most 3"));
        self.unit_mut(index).sorties[kind] = goal;
        self.goal_made(index, u8::try_from(kind + 1).expect("at most 3"));
        assert!(self.units[crate::map::index(index)].sorties[kind] == goal, "kept");
        assert!(goal.is_some() || !self.units[crate::map::index(index)].sorties[kind].is_some());
    }

    /// `ClearGoalQueue_005e9664` on airport or carrier `index`'s command queue of kind `kind`,
    /// then `goal` (none for a clear alone) in it ([`World::set_sortie`]): the queue's timer
    /// goes with its commands (`Clear_005f5ac9` ends in `ResetTimer_005f5dcf`), and its Idle
    /// airplanes leave the takeoff queue (`ClearQueuedAirplanes_00542bc2`).
    pub(crate) fn replace_sorties(&mut self, index: u32, kind: usize, goal: Goal) {
        assert!(kind < crate::rally_timers::TIMERS, "three kinds of airplane");
        let _ = self.clear_queued_airplanes(index, Some(kind));
        self.unit_mut(index).rally_timers[kind] = None;
        self.set_sortie(index, kind, goal);
        assert!(self.units[crate::map::index(index)].rally_timers[kind].is_none(), "stopped");
    }

    /// A unit a saved game loads starts with no count (`EEComplexUnit::Reset` 005ecd26; its
    /// `Restore` 005e191d reads none).
    pub(crate) fn crowding_reset(&mut self, index: u32) {
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.unit_mut(index);
        unit.crowding = 0;
        assert_eq!(unit.crowding, 0, "a new unit's count");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::cast_possible_truncation, reason = "test counts and seeds are small")]
    use crate::behavior::{Goal, Target};
    extern crate std;
    use std::vec::Vec;

    /// Puts a computer at `player`, whose goals then count ([`World::crowds`]); it is asked
    /// nothing more.
    ///
    /// [`World::crowds`]: crate::world::World
    pub(crate) fn played_by_computer(world: &mut crate::world::World<'_>, player: u8) {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty};
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = crate::enemy_avoidance::tests::ROSTER;
        let slots = 1u32 << player;
        let computers = Computers::new(world, slots, &attributes, roster, Difficulty::Medium);
        let computer = computers.computer(world, player);
        world.computer_state.players[usize::from(player)] = Some(computer);
        assert!(!world.is_human(player), "a computer's now");
        assert!(player != 0, "the world is nobody's computer");
    }

    /// Player 2, a computer, in a world of three.
    const COMPUTER: u8 = 2;

    /// The count follows the goals' lives, as the constructor and destructor move it: an attack
    /// goal of a computer player raises its target, a second order replacing it moves the count to
    /// the new target, a human's orders move nothing, a goal kept behind another still counts,
    /// and a killed attacker's goals all lower. An in-place change of target moves nothing, and
    /// the goal's end then lowers the new target only down to 0.
    #[test]
    fn the_count_follows_the_attack_goals() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        played_by_computer(&mut world, COMPUTER);
        let human = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let first = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 7.5, None).unwrap();
        let computer = world.spawn(COMPUTER, 1, 6.5, 6.5, None).unwrap();
        let count = |world: &crate::world::World<'_>, id| world.unit(id).unwrap().crowding;
        let at = |world: &crate::world::World<'_>, id| world.index_of(id).unwrap();
        let attack = |id| Goal { target: Target::Unit { id, tile: (7, 5) }, ..Goal::default() };
        let index = at(&world, human);
        world.push_goal(index, attack(computer), false);
        assert_eq!(count(&world, computer), 0, "a human's goal counts nowhere");
        let index = at(&world, computer);
        world.push_goal(index, attack(first), false);
        assert_eq!(count(&world, first), 1, "made");
        world.push_goal(index, attack(second), true);
        assert_eq!((count(&world, first), count(&world, second)), (1, 1), "kept behind");
        world.push_goal(index, attack(first), false);
        assert_eq!((count(&world, first), count(&world, second)), (2, 0), "replaced");
        world.unit_mut(index).goal.target = Target::Unit { id: second, tile: (5, 7) };
        world.clear_goals(index);
        assert_eq!((count(&world, first), count(&world, second)), (1, 0), "lowered to 0 only");
        world.push_goal(index, attack(second), false);
        world.goals_dropped(index);
        assert_eq!(count(&world, second), 0, "a killed attacker's goals lower");
        assert_eq!(count(&world, human), 0, "never a target");
    }

    /// An airport's commands count as its own goals: a computer's airport sending each kind of
    /// airplane against one target raises it three times, a command moved to another target
    /// moves the count with it, a command cleared lowers it, and the airport's death lowers the
    /// rest.
    #[test]
    fn an_airports_commands_count() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        played_by_computer(&mut world, COMPUTER);
        let airport = world.spawn(COMPUTER, 1, 6.5, 6.5, None).unwrap();
        let first = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let second = world.spawn(1, 1, 5.5, 7.5, None).unwrap();
        let count = |world: &crate::world::World<'_>, id| world.unit(id).unwrap().crowding;
        let attack = |id| Goal { target: Target::Unit { id, tile: (7, 5) }, ..Goal::default() };
        let index = world.index_of(airport).unwrap();
        for kind in 0..3 {
            world.set_sortie(index, kind, attack(first));
        }
        assert_eq!(count(&world, first), 3, "one for each kind's queue");
        world.set_sortie(index, 1, attack(second));
        assert_eq!((count(&world, first), count(&world, second)), (2, 1), "moved");
        world.set_sortie(index, 0, Goal::default());
        assert_eq!(count(&world, first), 1, "cleared");
        world.goals_dropped(index);
        assert_eq!((count(&world, first), count(&world, second)), (0, 0), "killed");
    }

    /// A projectile's class (unit class 9, `class+0x620`) raises nothing on its target, nor
    /// lowers anything: both `0060ad45` and `0060ae77` skip it; a goal aimed at a unit that is
    /// not there, or a goal that is no attack, moves nothing; a killed attacker's goal given
    /// to `goal_dropped` after its death lowers nothing more.
    #[test]
    fn projectiles_and_other_goals_move_nothing() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 9;
        fixture.players = 3;
        let mut world = fixture.world(3);
        played_by_computer(&mut world, COMPUTER);
        let shell = world.spawn(COMPUTER, 1, 6.5, 6.5, None).unwrap();
        let soldier = world.spawn(COMPUTER, 2, 5.5, 5.5, None).unwrap();
        let target = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        let attack = |id| Goal { target: Target::Unit { id, tile: (7, 5) }, ..Goal::default() };
        let shell_at = world.index_of(shell).unwrap();
        world.push_goal(shell_at, attack(target), false);
        assert_eq!(world.unit(target).unwrap().crowding, 0, "a projectile never crowds");
        world.clear_goals(shell_at);
        assert_eq!(world.unit(target).unwrap().crowding, 0, "and lowers nothing");
        let at = world.index_of(soldier).unwrap();
        world.push_goal(at, Goal { target: Target::location(3, 3), ..Goal::default() }, false);
        world.push_goal(at, attack(0x7fff_fff0), false);
        assert_eq!(world.unit(target).unwrap().crowding, 0, "no such unit, a walk");
        world.push_goal(at, attack(target), false);
        assert_eq!(world.unit(target).unwrap().crowding, 1);
        world.units[crate::map::index(at)].alive = false;
        let goal = attack(target);
        world.goal_dropped(at, &goal);
        assert_eq!(world.unit(target).unwrap().crowding, 1, "a dead unit's goals were dropped");
    }

    /// A computer's unit that changes hands while it attacks, given away in place or converted
    /// into a new one, leaves its old owner an attack goal it no longer has and takes one from
    /// the new owner that it never had (0060b017, 0060ae77), and moves the target's count the
    /// same way. A second attacker of the new owner shows what follows: its owner is back to
    /// contact while it still attacks.
    #[test]
    fn a_unit_changing_hands_as_it_attacks_miscounts_the_war() {
        for converted in [false, true] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 4;
            let mut world = fixture.world(3);
            played_by_computer(&mut world, COMPUTER);
            let unit = world.spawn(COMPUTER, 1, 6.5, 6.5, None).unwrap();
            let ally = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let target = world.spawn(3, 1, 7.5, 5.5, None).unwrap();
            let attack = Target::Unit { id: target, tile: (7, 5) };
            let attack = Goal { target: attack, ..Goal::default() };
            for id in [unit, ally] {
                let index = world.index_of(id).unwrap();
                world.push_goal(index, attack, false);
            }
            assert_eq!([world.wars[1].attack_goals, world.wars[2].attack_goals], [1, 1]);
            let index = world.index_of(unit).unwrap();
            if converted {
                world.convert(index, 1).expect("room for it");
            } else {
                world.set_owner(index, 1);
            }
            let (new, old) = (world.wars[1], world.wars[2]);
            assert_eq!((new.attack_goals, new.state), (0, crate::war::CONTACT), "one short");
            assert_eq!((old.attack_goals, old.state), (1, crate::war::AT_WAR), "one too many");
            let crowding = world.unit(target).unwrap().crowding;
            assert_eq!(crowding, 1, "the computer's clone, which a person's end leaves");
        }
    }

    /// A unit a saved game loads starts at 0, and the count never goes below it: a
    /// destroyed goal on a target that was reset lowers nothing (`0060ae77` tests for 0).
    #[test]
    fn a_reset_count_stays_at_zero() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        played_by_computer(&mut world, COMPUTER);
        let attacker = world.spawn(COMPUTER, 1, 5.5, 5.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        let at = world.index_of(attacker).unwrap();
        let on = world.index_of(target).unwrap();
        let goal = Goal { target: Target::Unit { id: target, tile: (7, 5) }, ..Goal::default() };
        world.push_goal(at, goal, false);
        world.push_goal(at, goal, true);
        assert_eq!(world.unit(target).unwrap().crowding, 2, "two goals");
        world.crowding_reset(on);
        assert_eq!(world.unit(target).unwrap().crowding, 0);
        world.goals_dropped(at);
        assert_eq!(world.unit(target).unwrap().crowding, 0, "saturates at 0");
    }

    /// Seeded sequences of orders, shift-queued orders, pushes and clears over three computer
    /// attackers and three targets keep the count equal to the attack goals alive: for each
    /// target, the heads and queued goals aimed at it, over every attacker. Killing every
    /// attacker then leaves every count 0.
    #[test]
    fn the_count_is_the_attack_goals_alive() {
        for seed in 0..12u64 {
            let mut rng = crate::seeded::Seeded::new(seed);
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 3;
            let mut world = fixture.world(3);
            played_by_computer(&mut world, COMPUTER);
            let attackers: Vec<u32> = (0..3)
                .map(|n| world.spawn(COMPUTER, 1, 4.5 + n as f32, 4.5, None).unwrap())
                .collect();
            let targets: Vec<u32> =
                (0..3).map(|n| world.spawn(1, 1, 4.5 + n as f32, 8.5, None).unwrap()).collect();
            let alive = |world: &crate::world::World<'_>, target: u32| {
                let mut goals = 0u32;
                for id in &attackers {
                    let unit = world.unit(*id).unwrap();
                    let aimed =
                        |g: &Goal| matches!(g.target, Target::Unit { id, .. } if id == target);
                    goals += u32::from(aimed(&unit.goal));
                    goals += world.goals_queued(unit).iter().filter(|g| aimed(g)).count() as u32;
                }
                goals
            };
            for step in 0..60 {
                let index = world.index_of(attackers[rng.below(3) as usize]).unwrap();
                let id = targets[rng.below(3) as usize];
                let goal = if rng.below(4) == 0 {
                    Goal { target: Target::location(3, 3), ..Goal::default() }
                } else {
                    Goal { target: Target::Unit { id, tile: (5, 8) }, ..Goal::default() }
                };
                match rng.below(5) {
                    0 => {
                        world.give_order(index, goal, false);
                    }
                    1 => {
                        world.give_order(index, goal, true);
                    }
                    2 => world.push_goal(index, goal, rng.below(2) == 0),
                    3 => {
                        world.append_goal(index, goal);
                    }
                    _ => world.clear_goals(index),
                }
                for target in &targets {
                    let count = world.unit(*target).unwrap().crowding;
                    assert_eq!(count, alive(&world, *target), "seed {seed} step {step}");
                }
            }
            for id in &attackers {
                let index = world.index_of(*id).unwrap();
                world.goals_dropped(index);
            }
            for target in &targets {
                assert_eq!(world.unit(*target).unwrap().crowding, 0, "seed {seed}: all dropped");
            }
        }
    }
}
