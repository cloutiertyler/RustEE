//! What a condition answers while auto waypoints lead goal queue 0, and what the transitions do
//! with it (read from the disassembly; `notes/actions.md` 2 and 4).
//!
//! A unit has two goals: the **head** of its queue (`u+0x1f0`) and its **order** (`u+0x1ec`), the
//! first goal that is no auto waypoint. `EEUnitClass::EvaluateCondition` (0061b677) asks the
//! order and never the head: its slot 25 hook first, a true answer being 2 when the order is not
//! the head and 1 otherwise, then its own cases, which answer 1. The transitions
//! (`EvaluateTransition_00618ccb`) carry a 2 from the condition an any-of stopped at, or from any
//! condition an all-of asked before the one that failed, with whichever target they take. On it
//! `RunGoalAcquisition` (005f0f7e) skips the auto waypoints (`SkipAutoWaypointGoals` 005ee965),
//! which activates the order, and evaluates the action that leaves the unit in once more; that
//! second evaluation moves it only with a plain 1. So a unit whose target comes into range, dies
//! or turns friendly while it walks its auto waypoints drops them and turns to its target.
//!
//! In the port the auto waypoints are the unit's chain (`crate::routes::Chain`) and its goal the
//! head's location goal, with the order kept in the chain. The order is put in the goal's place
//! while a condition that reads it is asked ([`World::condition`]), so the hooks need not know.

use super::{Goal, action};
use crate::world::World;

/// UnitFacingNotRequired (9014).
const UNIT_FACING_NOT_REQUIRED: u16 = 9014;

/// The conditions only a goal's slot 25 hook answers true: an attack's (0060b5cb) and a ground
/// attack's (0060ac49), an exploration's (0060f568), the facings (0062871e, 006153a3), the loads'
/// and unload's (00613b1a, 00614615, 00614b6c, 00615fc4), a cast's (0060ea58), a healing's
/// (00612e0e), and the citizens' (00611420, 0060d4fd: BuildingDestroyed 2001 is the build
/// goal's alone and CannotPathToTarget 8011 the gather goal's). The class's own cases between them
/// (AttackMoveEnabled, EnemyWithinMinimumRange, the attacker's, the stance's, GoalIsNotAttack)
/// are left out, and so is EnemyUnitInLOS (5015), which an attack's hook and the class answer
/// alike and no script asks.
fn hooked(id: u16) -> bool {
    let holds = matches!(
        id,
        2001 | 2003
            | 2013
            | 2022..=2028
            | 2031..=2034
            | 2036
            | 2038
            | 2042
            | 2046
            | 2053..=2056
            | 4000..=4040
            | 5005
            | 5007
            | 5008
            | 5019
            | 8011
            | 9014
            | 9015
            | 11003
            | 12000..=12013
            | 12015
            | 12016
            | 15007
            | 18001..=18006
    );
    assert!(!holds || !own_case(id), "a hook's or the class's");
    assert!(!holds || id > 2000, "a condition");
    holds
}

/// The class's own cases that read the order (`u+0x1ec` in 0061b677): AttackMoveEnabled,
/// EnemyWithinMinimumRange, EnemyInsideInitialContactLOS, the goal's kinds and whose it is, and
/// UnitIdleOrAttackingDefenselessBuilding; and the citizens' GoalIsRepairSite (5011 in 005ffb75),
/// which GetNextMoveWaypoint asks at every point of a builder's path, so that a site come into
/// sight is made for at once, the auto waypoints left dropped.
fn own_case(id: u16) -> bool {
    let holds = matches!(
        id,
        2029 | 2035 | 2048 | 2057 | 5009 | 5010 | 5011 | 5016 | 5017 | 5020
            ..=5023 | 9013 | 11001 | 12014
    );
    assert!(!holds || id != 9016, "ShouldMoveToNextAutoWaypoint reads the head");
    assert!(!holds || id > 2000, "a condition");
    holds
}

/// What a transition gives: the action to take, and whether a goal's hook answered for an order
/// behind auto waypoints (`EvaluateTransition_00618ccb`'s 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outcome {
    next: u16,
    skips: bool,
}

impl<'a> World<'a> {
    /// Whether condition `id` holds for unit `index`, read from its order.
    pub(crate) fn condition(&mut self, index: u32, id: u16) -> bool {
        let unit = &self.units()[crate::map::index(index)];
        let walking = unit.chain.count > 0 && unit.chain.head(&unit.goal).is_some();
        if !walking || !(hooked(id) || own_case(id)) {
            return self.goal_condition(index, id);
        }
        // Every order answers it: a location's facing waits for the last goal of the queue
        // (006153a3), which the auto waypoints before it make it not be.
        if id == UNIT_FACING_NOT_REQUIRED {
            return true;
        }
        let (head, order) = (unit.goal, unit.chain.order);
        assert!(order.is_some(), "auto waypoints lead to a goal");
        self.unit_mut(index).goal = order;
        let holds = self.goal_condition(index, id);
        let unit = self.unit_mut(index);
        // A hook may have written its goal.
        unit.chain.order = unit.goal;
        unit.goal = head;
        assert!(unit.chain.head(&unit.goal).is_some(), "the waypoint leads again");
        holds
    }

    /// The outcome of the first transition of unit `index`'s action that gives one
    /// (`AcquireGoal_00619ff5` over `EvaluateTransition_00618ccb`), `None` when none does.
    /// An action the unit's script lacks asks nothing: `SetAction` (005efcf0) keeps what the
    /// script gives for the id (`GetActionEntry_00622017`), nothing here, and
    /// `RunGoalAcquisition` (005f0fcd) returns at once until an order sets another. A Prophet
    /// sent to attack with others stands so, whoever strikes it: `prophet.tai` has no
    /// InitialAttackState.
    fn outcome(&mut self, index: u32) -> Option<Outcome> {
        let unit = &self.units()[crate::map::index(index)];
        let table: &'a tai::Table<'a> = self.table(unit)?;
        assert!(table.action(action::IDLE).is_some(), "a scripted unit's table has Idle");
        let current = table.action(unit.action)?;
        for transition in table.transitions(current) {
            let any = matches!(transition.kind, tai::Kind::AnyOf);
            let (mut holds, mut skips) = (!any, false);
            for id in table.conditions(transition) {
                let holding = self.condition(index, *id);
                let unit = &self.units()[crate::map::index(index)];
                skips |= holding && hooked(*id) && unit.chain.head(&unit.goal).is_some();
                if holding == any {
                    holds = any;
                    break;
                }
            }
            let next = if holds { transition.on_true } else { transition.on_false };
            if next != 0 {
                assert!(!skips || hooked_in(table.conditions(transition)), "a hook's answer");
                return Some(Outcome { next, skips });
            }
        }
        None
    }

    /// The transitions' part of `RunGoalAcquisition_005f0f7e`: the first outcome is entered; one
    /// that skips the auto waypoints activates the order instead and evaluates once more, and
    /// only a plain outcome then moves the unit. An activation that ends the order (a gather goal
    /// with no resource goes Idle, which clears the queue) leaves nothing to ask: the unit
    /// enters Idle and evaluates nothing until its next turn (005f1011), so a citizen's build
    /// queue waits a tick.
    pub(super) fn acquire(&mut self, index: u32) {
        let Some(first) = self.outcome(index) else { return };
        let taken = if first.skips {
            self.reach_order(index);
            if !self.units()[crate::map::index(index)].goal.is_some() {
                self.enter(index, action::IDLE);
                return;
            }
            self.outcome(index).filter(|again| !again.skips)
        } else {
            Some(first)
        };
        if let Some(taken) = taken {
            self.enter(index, taken.next);
        }
        assert!(taken.is_none_or(|t| !t.skips && t.next != 0), "a plain outcome");
    }

    /// `EEComplexUnit::SkipAutoWaypointGoals` (005ee965) with 0: the auto waypoints heading the
    /// queue are popped, and the order they led to is activated (goal slot 21) when it is still
    /// valid (slot 28); one that is not stays at the head as it is.
    pub(crate) fn reach_order(&mut self, index: u32) {
        let unit = &self.units()[crate::map::index(index)];
        if unit.chain.head(&unit.goal).is_none() {
            return;
        }
        let order: Goal = unit.chain.order;
        self.skip_auto_waypoints(index);
        assert_eq!(self.units()[crate::map::index(index)].goal, order, "the order heads it");
        if let Some(start) = self.goal_start(index).filter(|_| !self.starts_nothing(index)) {
            self.enter(index, start);
        }
        assert!(self.units()[crate::map::index(index)].alive, "an activation never kills");
    }
}

/// Whether any of `conditions` is a goal's hook's.
fn hooked_in(conditions: &[u16]) -> bool {
    let holds = conditions.iter().any(|id| hooked(*id));
    assert!(!holds || !conditions.is_empty());
    assert!(conditions.len() < 64, "a transition's few conditions");
    holds
}
