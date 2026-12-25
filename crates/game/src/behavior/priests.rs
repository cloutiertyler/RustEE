//! Priests' part of the scripts (`EEUCBasicPriest`; `notes/actions.md` 8): a priest's attack
//! goal is a conversion goal, ConvertEnemyUnit makes the attempts (`crate::conversion`), and
//! the conditions the Priest script adds answer about the conversion and the mana.
//!
//! FindSafeLocation sends a computer player's priest to a point away from its enemies
//! (`crate::behavior::safe_location`). Simplified: the family table's say on whether a priest
//! can act on its attacker is read as "it converts".

use super::{Target, action};
use crate::units::Unit;
use crate::world::World;

/// Priest action ids (`FUN_00619030`).
pub mod priest {
    pub const CONVERT_ENEMY_UNIT: u16 = 2004;
    pub const FIND_SAFE_LOCATION: u16 = 11001;
}

/// The priest's actions.
pub(super) const PRIEST_ACTIONS: [u16; 2] =
    [priest::CONVERT_ENEMY_UNIT, priest::FIND_SAFE_LOCATION];

// Condition ids (`FUN_00617cfc`).
const AM_I_UNDER_ATTACK: u16 = 2037;
const SAFE_LOCATION_FOUND: u16 = 11001;
const ENEMY_UNIT_CONVERTED: u16 = 15001;
const GOAL_IS_CONVERSION: u16 = 15004;
const CONVERT_GOAL_STILL_VALID: u16 = 15006;
const ENOUGH_MANA_FOR_CONVERSION: u16 = 15008;
const ATTACKER_IS_LEGAL_CONVERSION_TARGET: u16 = 15009;
/// All of them.
const PRIEST_CONDITIONS: [u16; 7] = [
    AM_I_UNDER_ATTACK,
    SAFE_LOCATION_FOUND,
    ENEMY_UNIT_CONVERTED,
    GOAL_IS_CONVERSION,
    CONVERT_GOAL_STILL_VALID,
    ENOUGH_MANA_FOR_CONVERSION,
    ATTACKER_IS_LEGAL_CONVERSION_TARGET,
];

impl World<'_> {
    /// Answers a priest condition (`EEUCBasicPriest::EvaluateCondition` 006004f4, and the base
    /// switch for AmIUnderAttack and SafeLocationFound), or `None` when the id is not one.
    pub(super) fn priest_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        // Asked for every condition of every scripted unit: the units are copied only for these.
        if !PRIEST_CONDITIONS.contains(&id) {
            return None;
        }
        let unit = self.units()[crate::map::index(index)];
        let target = match unit.goal.target {
            Target::Unit { id, .. } => self.unit(id).copied(),
            _ => None,
        };
        let attacker = unit.attacker.and_then(|a| self.body_named(a));
        let holds = match id {
            AM_I_UNDER_ATTACK => self.valid_attacker(index).is_some(),
            SAFE_LOCATION_FOUND => matches!(unit.goal.target, Target::Location { .. }),
            ENEMY_UNIT_CONVERTED => {
                target.is_some_and(|t| t.owner == unit.owner || !self.at_war(unit.owner, t.owner))
            }
            GOAL_IS_CONVERSION => matches!(unit.goal.target, Target::Unit { .. }),
            CONVERT_GOAL_STILL_VALID => target.is_some_and(|t| !t.frozen),
            // The original caps the cost at the attacker's maximum mana, not the priest's
            // (`ConversionManaCost_005ffeea` on `u+0x1dc`, 006004f4).
            ENOUGH_MANA_FOR_CONVERSION => {
                attacker.is_some_and(|a| unit.mana >= self.conversion_cost(&a))
            }
            ATTACKER_IS_LEGAL_CONVERSION_TARGET => {
                attacker.is_some_and(|a| self.convertible(&unit, &a))
            }
            _ => return None,
        };
        assert!(unit.alive, "the living are asked");
        assert!(!holds || id != ENEMY_UNIT_CONVERTED || target.is_some(), "a target to ask about");
        assert!(!holds || id != GOAL_IS_CONVERSION || unit.goal.is_some());
        Some(holds)
    }

    /// The priest actions' entries; `None` when the action is not one of the priest's.
    pub(super) fn priest_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        match entered {
            // ConvertEnemyUnit (`EEUCBasicPriest::EnterAction` 00600267): stand, scan afresh
            // later, and start the attempts' clock and accumulator unless they run already.
            priest::CONVERT_ENEMY_UNIT => {
                self.stop(index);
                // The conversion animation, the graphic's 9.
                self.start_animation(index, crate::animation::CONVERT, false);
                // The game clock (milliseconds) as it reads in the tick, or after the first step
                // before any tick ran: 0 is kept for "not started".
                let now = self.now_milliseconds().max(self.step_milliseconds().max(1));
                let unit = self.unit_mut(index);
                unit.scan_milliseconds = 0;
                if unit.conversion_start == 0 {
                    unit.conversion_start = now;
                    unit.timer_milliseconds = 0;
                    // The target's owner is told as of a blow, so it sees the priest's tile while
                    // the event is shown, even of a target that has fallen or been deleted.
                    self.raise_conversion_event(index);
                }
                let started = self.units()[crate::map::index(index)].conversion_start;
                assert!(started > 0, "the attempts' clock runs");
            }
            // FindSafeLocation (class slot 49, `EEUnitClass::FindSafeLocation_00620207`): only
            // a computer player's priest searches, and walks to the point it finds.
            priest::FIND_SAFE_LOCATION => {
                if let Some(next) = self.find_safe_location(index) {
                    assert_eq!(next, action::PREPARE_TO_MOVE, "a walk to the point");
                    return Some(Some(next));
                }
            }
            _ => return None,
        }
        assert!(PRIEST_ACTIONS.contains(&entered));
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "entered in place");
        assert!(self.units()[crate::map::index(index)].alive);
        Some(None)
    }

    /// A scripted priest's update (`EEUCBasicPriest::UpdateUnit` 00600664): in
    /// ConvertEnemyUnit an attempt; in any other action the attempts' clock stops.
    pub(crate) fn priest_work(&mut self, index: u32) {
        // Read in place: every unit with an action comes here every tick, and few are priests.
        let unit = &self.units()[crate::map::index(index)];
        if self.class_of(unit).conversion_chance <= 0.0 && unit.conversion_start == 0 {
            return;
        }
        let action = unit.action;
        if action == priest::CONVERT_ENEMY_UNIT {
            self.conversion_tick(index);
        } else {
            self.unit_mut(index).conversion_start = 0;
        }
        assert!(self.units()[crate::map::index(index)].alive, "an attempt kills nobody");
        assert!(
            action == priest::CONVERT_ENEMY_UNIT
                || self.units()[crate::map::index(index)].conversion_start == 0
        );
    }

    /// One update's conversion attempt (`EEUCBasicPriest::AttemptConversion_005fff1b`): with
    /// mana for the cost, a target now the priest's own or an ally's ends the goal; otherwise,
    /// once the start delay has passed, the update's milliseconds add up, and each full second
    /// makes one draw. While a cinematic plays (`DAT_00918ea0`) no time adds up.
    fn conversion_tick(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Some(target_index) = self.target_index(&unit) else { return };
        // Short of mana, nothing at all; a cost of 0 (a class with no mana) is always met.
        if unit.mana < self.conversion_cost(&unit) {
            return;
        }
        let target = self.units()[crate::map::index(target_index)];
        assert_ne!(target_index, index, "a priest never targets itself");
        assert!(target.alive && !target.held, "the goal's target stands on the map");
        // A target now the priest's player's or an ally's ends the goal: the goal queue
        // advances (`AdvanceGoalQueue(0)`, which itself activates a queued goal), Idle is set
        // when no goal is left (`SetAction(5000)`), and the action now set is entered (class
        // slot 29, 006000bc): a second time for a queued goal, so its walk counts two attempts.
        if target.owner == unit.owner || !self.at_war(unit.owner, target.owner) {
            self.advance_and_activate(index);
            let left = self.units()[crate::map::index(index)];
            let next = if left.goal.is_some() { left.action } else { action::IDLE };
            self.enter(index, next);
            return;
        }
        let waited = self.now_milliseconds().saturating_sub(unit.conversion_start);
        if self.cinematic || waited < self.class_of(&unit).conversion_delay_milliseconds {
            return;
        }
        // The step's seconds times 1000, truncated (005fffec, `_ftol` 0053ba92), where the other
        // integer timers take the step rounded (`+0xa4`): 12 ms of a 12.6 ms step, not 13.
        let tick = (crate::scalar::X87::load(self.time_step().seconds) * 1000.0).truncate();
        let summed = unit.timer_milliseconds.saturating_add(tick);
        if summed < 1000 {
            self.unit_mut(index).timer_milliseconds = summed;
            return;
        }
        match self.draw_conversion(index, target_index) {
            Some(converted) => {
                let tile = self.attack_tile(self.unit(converted).expect("just made"));
                // The goal follows the unit into its new owner's hands, so that
                // EnemyUnitConverted, not EnemyUnitDestroyed, answers next.
                let count = self.sidesteps(&self.units()[crate::map::index(index)]);
                self.unit_mut(index).goal.target = Target::Unit { id: converted, tile };
                self.sidesteps_follow(index, count);
            }
            None => self.unit_mut(index).timer_milliseconds = summed - 1000,
        }
        assert!(summed >= 1000, "a draw comes only with a full second");
        // One attempt a tick at most: a step of over a second (`World::long_step`) leaves more.
        assert!(self.units()[crate::map::index(index)].timer_milliseconds <= summed, "no later");
    }

    /// Whether priest `priest` may convert `target` (`EEUCBasicPriest::virtual_55` 00600381,
    /// `notes/combat.md` 4.2): an enemy at war, with hit points, not frozen, its resistance
    /// below one, by a priest with a chance; a target its class lets be targeted (not a
    /// scenario flare, unit set 138: class slot 26, 00605664) whose family the priest's
    /// ammunition acts on (the family table's entry is not 0, as `CanDamageAttacker` asks); a
    /// target of the priest's own unit class (another priest) only with the priest's stats flag
    /// `+0x15f`, and a building only with `+0x15e`, the techs that set attributes 36 and 37
    /// (`notes/economy.md` 5.3); mana for the cost; and, unless the priest or the target is a
    /// cyber (unit set 56, class `+0x622`), no conversion immunity received from an area effect
    /// (kind 4, `FUN_005ec271(4)`). A held unit and the world's are never targets **[port]**: the
    /// original reaches neither here.
    pub(crate) fn convertible(&self, priest: &Unit, target: &Unit) -> bool {
        let class = self.class_of(priest);
        let target_class = self.class_of(target);
        let catalog = &self.rules.catalog;
        let hostile = target.owner != priest.owner
            && target.owner != 0
            && self.at_war(priest.owner, target.owner);
        let able = class.conversion_chance > 0.0
            && !target.frozen
            && !target.held
            && target_class.conversion_resistance < 1.0
            && target.alive
            && target.hit_points > 0;
        let family = self.rules.combat.family_fraction(
            target_class.family,
            class.ammo_type,
            crate::combat::Handicap::None,
        );
        let targetable =
            !catalog.in_set(crate::conversion::FLARE_SET, target.class) && family != 0.0;
        let kind_allowed = target_class.unit_class != class.unit_class || class.converts_priests;
        let building_allowed = !crate::units::is_building(target_class) || class.converts_buildings;
        let paid = self.conversion_cost(priest) <= priest.mana;
        let cyber = catalog.in_set(crate::conversion::CYBER_SET, priest.class)
            || catalog.in_set(crate::conversion::CYBER_SET, target.class);
        let unshielded = cyber || target.shielded & crate::areas::CONVERSION_IMMUNE == 0;
        let eligible =
            hostile && able && targetable && kind_allowed && paid && building_allowed && unshielded;
        assert!(!eligible || target.id != priest.id, "a priest never converts itself");
        assert!(!eligible || (target.alive && priest.mana >= self.conversion_cost(priest)));
        eligible
    }

    /// Whether only a conversion immunity keeps priest `priest` from converting `target`
    /// (00600381's out byte: the tests before it all passed, neither is a cyber, and the target
    /// holds the immunity, `FUN_005ec271(4)`), for the protected conversion pointer.
    pub(crate) fn conversion_protected_by(&self, priest: &Unit, target: &Unit) -> bool {
        let immune = target.shielded & crate::areas::CONVERSION_IMMUNE != 0;
        let catalog = &self.rules.catalog;
        let cyber = catalog.in_set(crate::conversion::CYBER_SET, priest.class)
            || catalog.in_set(crate::conversion::CYBER_SET, target.class);
        let mut open = *target;
        open.shielded &= !crate::areas::CONVERSION_IMMUNE;
        let protected = immune && !cyber && self.convertible(priest, &open);
        assert!(!protected || !self.convertible(priest, target), "the immunity stops it");
        assert!(!protected || immune, "protected only by the immunity");
        protected
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::{Behaviors, Stance};
    use super::*;
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec;

    /// The game's priest script, with its movement include cut to what a short walk needs.
    const SCRIPT: &[u8] = b"
        Idle { CanISeeEnemy true(CheckRange) AmIUnderAttack true(UnderAttack) }
        FaceEnemyUnit {
            allof(AmIUnderAttack,GoalIsNotPlayerInitiated,CanFlee) true(RunFromAttacker)
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap,EnemyWithinMinimumRange) true(ShouldIReturnToInitialContactLocation)
            UnitInWeaponRange false(ShouldIFollowEnemyUnit)
            FacingEnemyUnit true(ConvertEnemyUnit)
        }
        ShouldIFollowEnemyUnit {
            anyof(CanIMoveFreely,GoalIsPlayerInitiated) false(ShouldIReturnToInitialContactLocation)
            anyof(CanIPursuePastInitialContactLOS,EnemyInsideInitialContactLOS,GoalIsPlayerInitiated) true(PrepareToMove) false(ShouldIReturnToInitialContactLocation)
        }
        ShouldIReturnToInitialContactLocation {
            allof(HasValidInitialContactLocation,ReturnsToInitialContactLocation,GoalIsNotPlayerInitiated) true(ReturnToInitialContactLocation) false(Idle)
        }
        ReturnToInitialContactLocation { AlwaysTrue true(PrepareToMove) }
        ReacquireGoal { GoalIsConversion true(ConvertEnemyUnit) GoalIsLocation true(Idle) UnitHasGoal false(Idle) }
        CheckRange {
            anyof(EnemyUnitDestroyed,CeaseFire,UnitNotOnMap,EnemyWithinMinimumRange) true(ShouldIReturnToInitialContactLocation)
            UnitInWeaponRange true(ConvertEnemyUnit) false(ShouldIFollowEnemyUnit)
        }
        ConvertEnemyUnit {
            EnemyUnitDestroyed true(ShouldIReturnToInitialContactLocation)
            EnemyUnitConverted true(FindSafeLocation)
            ConvertGoalStillValid false(ShouldIReturnToInitialContactLocation)
            UnitInWeaponRange false(ShouldIFollowEnemyUnit)
            EnemyUnitInsideFiringArch false(FaceEnemyUnit)
            Reloaded false(WaitForReload)
        }
        PrepareToMove { NoMoreWaypoints true(TurnToUnitFacing) MovePreparationComplete true(Advance) }
        Advance {
            EnemyUnitDestroyed true(ShouldIReturnToInitialContactLocation)
            EnemyUnitConverted true(FindSafeLocation)
            allof(GoalIsConversion,UnitInWeaponRange) true(ConvertEnemyUnit)
            ArrivedAtMoveWaypoint true(GetNextMoveWaypoint)
        }
        GetNextMoveWaypoint { NextWaypointRetrieved true(Advance) false(TurnToUnitFacing) }
        TurnToUnitFacing { UnitFacingNotRequired true(ReacquireGoal) }
        FindSafeLocation {
            CanITargetEnemies true(ShouldIReturnToInitialContactLocation)
            SafeLocationFound false(ShouldIReturnToInitialContactLocation)
        }
        WaitForReload {
            EnemyUnitDestroyed true(ShouldIReturnToInitialContactLocation)
            ConvertGoalStillValid false(ShouldIReturnToInitialContactLocation)
            Reloaded true(ConvertEnemyUnit)
        }
        InitialAttackState { GoalIsConversion true(ConvertEnemyUnit) AlwaysTrue true(ShouldIReturnToInitialContactLocation) }
        UnderAttack {
            allof(CanDamageAttacker,HasEnoughManaForConversion,IsAttackerInRetaliationRange,AttackerIsLegalConversionTarget,AttackerIsReachable) true(RetaliateAgainstAttacker)
            CanFlee true(RunFromAttacker)
            UnitHasGoal true(ReacquireGoal)
        }
        RunFromAttacker { AlwaysTrue true(PrepareToMove) }
        RetaliateAgainstAttacker { GoalIsUnit true(CheckRange) false(PrepareToMove) }
    ";

    /// Runs `body` with class 1 a certain converter (chance 1, a second's delay, 100 mana,
    /// range 2) following the script, among three players at war; the citizen (2) and the
    /// town center (4) follow no script.
    fn with_priest(body: impl FnOnce(&mut World<'_>)) {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(super::super::scriptable(&table));
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0u16; 4]);
        let storage = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let tables = [table, tai::load(b"", &mut |_| None, storage).unwrap()];
        let stances = [Stance { moves_freely: true, ..Stance::default() }];
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let priest = &mut fixture.classes[1];
        (priest.conversion_chance, priest.mana_maximum, priest.attack) = (1.0, 100, 0.0);
        (priest.conversion_delay_milliseconds, priest.range) = (1000, 2.0);
        // A land priest (unit class 13): it may not convert its own kind.
        priest.unit_class = 13;
        fixture.classes[2].behavior_group = 1;
        fixture.classes[4].behavior_group = 1;
        let mut world = fixture.world(5);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        body(&mut world);
    }

    fn order(world: &mut World<'_>, player: u8, action: Action) {
        let tick = world.tick();
        world.submit(Command { tick, player, sequence: tick, action }).unwrap();
    }

    /// A priest ordered onto an enemy out of range walks up, waits out its delay, converts the
    /// enemy on its first draw (a certain chance) and pays 50 mana; it then idles with no goal,
    /// and the converted unit is its player's.
    #[test]
    fn a_priest_walks_up_and_converts() {
        with_priest(|world| {
            let priest = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(30)).unwrap();
            order(world, 1, Action::Attack { unit: priest, target: enemy });
            world.cinematic = true;
            for _ in 0..400 {
                world.step();
            }
            assert_eq!(world.unit(enemy).unwrap().owner, 2, "nobody is converted in a cinematic");
            world.cinematic = false;
            let mut converted_at = None;
            let mut converting = None;
            for tick in 0..400 {
                world.step();
                let now = *world.unit(priest).unwrap();
                if converting.is_none() && now.action == priest::CONVERT_ENEMY_UNIT {
                    converting = Some(now.animation);
                }
                if converted_at.is_none() && !world.unit(enemy).unwrap().alive {
                    converted_at = Some(tick);
                }
            }
            assert!(converted_at.is_some(), "converted");
            assert_eq!(converting, Some(crate::animation::CONVERT), "the graphic's 9, converting");
            let new = world.units().iter().find(|u| u.alive && u.class == 2).copied().unwrap();
            assert_eq!((new.owner, new.hit_points), (1, 30), "the priest's player's now");
            let priest = *world.unit(priest).unwrap();
            assert_eq!(priest.mana, 50, "the cost paid");
            assert_eq!((priest.action, priest.goal), (action::IDLE, super::super::Goal::default()));
            assert_eq!(priest.conversion_start, 0, "the clock stopped");
        });
    }

    /// A priest that takes up a conversion tells its target's owner whatever became of the target
    /// (00600267 reads the goal's unit without asking): one deleted while the goal waited is told
    /// of where it lay, and one aboard a transport off the map. Either way the owner sees the
    /// priest's tile. The port once told of a standing target alone, so a computer player never
    /// saw the priest and its army stood idle (NeoEE, mixed game 5028, tick 10775).
    #[test]
    fn a_target_gone_is_told_of_all_the_same() {
        let off = scenario::players::OFF_MAP;
        for (state, at) in [("stands", (8, 6)), ("deleted", (8, 6)), ("held", (off, off))] {
            with_priest(|world| {
                let priest = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
                let enemy = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
                let target = world.index_of(enemy).unwrap();
                let gone = world.unit_mut(target);
                match state {
                    "deleted" => (gone.alive, gone.hit_points, gone.deleted) = (false, 0, true),
                    "held" => gone.held = true,
                    _ => {}
                }
                let index = world.index_of(priest).unwrap();
                let goal = Target::Unit { id: enemy, tile: (8, 6) };
                world.unit_mut(index).goal =
                    super::super::Goal { target: goal, player: false, attempts: 0 };
                assert!(world.events(2).is_empty(), "nothing told yet");
                world.enter(index, priest::CONVERT_ENEMY_UNIT);
                let events = world.events(2).all();
                assert_eq!(events.len(), 1, "{state}: told once");
                assert_eq!((events[0].at, events[0].seen), (at, (3, 6)), "{state}");
                assert!(events[0].shown, "{state}: the priest's tile is seen");
                assert!(world.map.visibility(2, 3, 6) >= 2, "{state}: by the target's owner");
            });
        }
    }

    /// The entry asks neither whose the target is nor where the priest stands (00600267): a
    /// priest sent at itself tells its own player, sees its own tile and converts nothing, and
    /// one aboard a transport that takes its group's order is seen off the map. The port once
    /// stopped at both, held to be impossible.
    #[test]
    fn a_priest_sent_at_itself_or_aboard_is_told_of() {
        let off = scenario::players::OFF_MAP;
        with_priest(|world| {
            let priest = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            order(world, 1, Action::Attack { unit: priest, target: priest });
            world.step();
            let events = world.events(1).all();
            assert_eq!(events.len(), 1, "its own player is told");
            assert_eq!((events[0].at, events[0].seen), ((3, 6), (3, 6)), "of its own tile");
            for _ in 0..200 {
                world.step();
            }
            let unit = *world.unit(priest).unwrap();
            assert!(unit.alive && unit.owner == 1, "itself still");
        });
        with_priest(|world| {
            let priest = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let enemy = world.spawn(2, 2, 8.5, 6.5, None).unwrap();
            let index = world.index_of(priest).unwrap();
            world.unit_mut(index).held = true;
            let target = Target::Unit { id: enemy, tile: (8, 6) };
            world.unit_mut(index).goal = super::super::Goal { target, player: true, attempts: 0 };
            world.enter(index, priest::CONVERT_ENEMY_UNIT);
            let events = world.events(2).all();
            assert_eq!(events.len(), 1, "the target's owner is told");
            assert_eq!((events[0].at, events[0].seen), ((8, 6), (off, off)), "of nobody seen");
        });
    }

    /// The attempts come once a second after the delay: a priest next to its target but
    /// short of mana makes no draw; with mana, its first draw comes after the delay and a
    /// full second (2000 ms, forty ticks), not before.
    #[test]
    fn conversions_wait_for_mana_the_delay_and_a_full_second() {
        for mana in [10, 100] {
            with_priest(|world| {
                let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let hall = world.spawn(2, 4, 6.5, 6.5, None).unwrap();
                let at = world.index_of(priest).unwrap();
                world.unit_mut(at).mana = mana;
                world.reloaded(priest);
                order(world, 1, Action::Attack { unit: priest, target: hall });
                let mut converted = 0;
                for tick in 1..=100 {
                    world.step();
                    if converted == 0 && !world.unit(hall).unwrap().alive {
                        converted = tick;
                    }
                }
                if mana < 50 {
                    assert_eq!(converted, 0, "no mana, no conversion");
                } else {
                    assert!((39..=42).contains(&converted), "after two seconds: {converted}");
                }
            });
        }
    }

    /// The attempts' second gathers the step's seconds times 1000 truncated (005fffec): 12 ms a
    /// tick where the step is 12.6 ms (rate 119 at speed 1.5), not the 13 it rounds to.
    #[test]
    fn a_fractional_step_gathers_truncated() {
        with_priest(|world| {
            world.set_rate(119);
            world.set_speed(1.5);
            assert_eq!(world.step_milliseconds(), 13, "the other timers' step");
            let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let hall = world.spawn(2, 4, 6.5, 6.5, None).unwrap();
            world.reloaded(priest);
            order(world, 1, Action::Attack { unit: priest, target: hall });
            let at = world.index_of(priest).unwrap();
            let gathered = (0..200).find_map(|_| {
                world.step();
                let unit = world.units()[crate::map::index(at)];
                let converting = unit.action == priest::CONVERT_ENEMY_UNIT;
                (converting && unit.timer_milliseconds > 0).then_some(unit.timer_milliseconds)
            });
            assert_eq!(gathered, Some(12), "truncated");
        });
    }

    /// A priest converting a target whose owner makes peace ends the goal at its attempt as
    /// `AttemptConversion_005fff1b` does: the goal queue advances, so a move queued behind
    /// the conversion is taken up (PrepareToMove), not dropped for Idle.
    #[test]
    fn peace_ends_a_conversion_and_resumes_the_queue() {
        with_priest(|world| {
            let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let hall = world.spawn(2, 4, 6.5, 6.5, None).unwrap();
            world.reloaded(priest);
            order(world, 1, Action::Attack { unit: priest, target: hall });
            let at = world.index_of(priest).unwrap();
            for _ in 0..10 {
                world.step();
            }
            assert_eq!(world.units()[crate::map::index(at)].action, priest::CONVERT_ENEMY_UNIT);
            world.order_move_queued(1, priest, (2, 2), true);
            world.set_war(1, 2, false);
            world.set_war(2, 1, false);
            // The script's EnemyUnitConverted would answer first in a tick; the attempt's own
            // test is for the peace made between the two.
            world.priest_work(at);
            let unit = world.units()[crate::map::index(at)];
            assert!(world.unit(hall).unwrap().alive, "not converted");
            assert!(
                matches!(unit.goal.target, Target::Location { x: 2, y: 2, .. }),
                "the queued move is the goal: {:?}",
                unit.goal
            );
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "no longer converting");
            // Entered by the advance (005eaf35) and again after it (006000bc).
            assert_eq!(unit.goal.tried(), 2, "two attempts counted");
        });
    }

    /// A priest that starts to convert raises an attack event for its target's owner
    /// (`EEUCBasicPriest::EnterAction` 00600267, the raise at 0060036e): the owner sees the
    /// priest's tile from that tick.
    #[test]
    fn a_conversion_shows_the_priest_to_its_target() {
        with_priest(|world| {
            let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let hall = world.spawn(2, 4, 6.5, 6.5, None).unwrap();
            world.reloaded(priest);
            order(world, 1, Action::Attack { unit: priest, target: hall });
            assert_eq!(world.events(2).len(), 0, "nothing yet");
            world.step();
            // The attempt that turns the priest round first has raised it already.
            assert!(!world.events(2).is_empty(), "as the attempt begins");
            let event = world.events(2).all()[0];
            // Each the tile the unit keeps (`+0x1c`): the building's is its low corner.
            assert_eq!((event.at, event.seen), ((5, 5), (5, 6)), "the target's and the priest's");
            assert!(event.shown, "its owner sees the priest");
            assert_eq!(world.events(1).len(), 0, "the priest's player is told nothing");
        });
    }

    /// A priest's WaitForReload sets the physics action and nothing else
    /// (`EEUCBasicPriest::EnterAction` 00600267, case 2021 at 006002af): the conversion's
    /// animation goes on.
    #[test]
    fn a_waiting_priest_keeps_its_animation() {
        with_priest(|world| {
            let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let at = world.index_of(priest).unwrap();
            let slot = crate::map::index(at);
            world.enter(at, priest::CONVERT_ENEMY_UNIT);
            let converting = world.units()[slot].animation;
            world.enter(at, action::WAIT_FOR_RELOAD);
            assert_eq!(world.units()[slot].action, action::WAIT_FOR_RELOAD);
            assert_eq!(world.units()[slot].animation, converting, "the same animation");
        });
    }

    /// An enemy citizen strikes an idle priest that can convert it: the priest turns on it
    /// (RetaliateAgainstAttacker), converts it before it dies, and the citizen is its player's.
    #[test]
    fn a_priest_converts_its_attacker() {
        with_priest(|world| {
            let priest = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let citizen = world.spawn(2, 2, 6.5, 6.5, None).unwrap();
            order(world, 2, Action::Attack { unit: citizen, target: priest });
            for _ in 0..100 {
                world.step();
            }
            assert!(world.unit(priest).unwrap().alive, "the priest lived");
            assert!(!world.unit(citizen).unwrap().alive, "the old citizen is gone");
            let new = world.units().iter().find(|u| u.alive && u.class == 2).copied();
            assert_eq!(new.map(|u| u.owner), Some(1), "the citizen is the priest's player's");
        });
    }
}
