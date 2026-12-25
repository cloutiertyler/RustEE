//! Healers' part of the scripts (`Healer.tai`, included by Land Healer Patrolling and the
//! healing heroes; `notes/actions.md` 10): every few seconds a healer looks within its sight for
//! a hurt friendly unit it may heal, takes a heal goal on it (`EEUGHealUnit`), walks within its
//! healing range, and gives it its healing points once a second until it is whole.
//! It first turns in place until it faces its patient, as an attacker does (FacingHealee).

use super::{Goal, Target};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// Healer action ids (`FUN_00619030`).
pub mod healer {
    pub const LOOK_FOR_HEALEE: u16 = 16000;
    pub const HEAL_UNIT: u16 = 16001;
    pub const TURN_TO_FACE_HEALEE: u16 = 16002;
}

/// The healer's actions.
pub(super) const HEALER_ACTIONS: [u16; 3] =
    [healer::LOOK_FOR_HEALEE, healer::HEAL_UNIT, healer::TURN_TO_FACE_HEALEE];

// Condition ids (`FUN_00617cfc`).
const HEAL_SEARCH_TIME_ELAPSED: u16 = 18000;
const TARGET_NEEDS_HEALING: u16 = 18001;
const HEALEE_IN_HEALING_RANGE: u16 = 18002;
const GOAL_IS_HEAL: u16 = 18003;
const FACING_HEALEE: u16 = 18004;
const HEALEE_DESTROYED: u16 = 18005;
const HEALEE_NO_LONGER_VISIBLE: u16 = 18006;

/// The unit set of the healers (`dbunitset` 129): `EEUnitClass` sets `class+0x624` from it, and
/// only its classes count their search down and heal (`EEUCLand::UpdateUnit` 00605347).
pub const HEALERS: i32 = 129;

/// Milliseconds a heal goal gathers before it heals (`EEUGHealUnit` slot 29, 00612ef8: more
/// than 1000).
const HEAL_PERIOD_MS: u32 = 1000;
/// The most a heal goal ever holds: just past the period plus one tick, a step being under a
/// minute.
pub const ELAPSED_MAX: u32 = HEAL_PERIOD_MS + 60_000;
const _: () = assert!(ELAPSED_MAX > HEAL_PERIOD_MS);

impl World<'_> {
    /// Whether the unit's class heals: it is in the healers' unit set and has healing points.
    pub(crate) fn heals(&self, unit: &Unit) -> bool {
        let class = self.class_of(unit);
        let heals = class.healing_points > 0 && self.rules.catalog.in_set(HEALERS, unit.class);
        assert!(!heals || class.healing_points > 0);
        assert!(usize::from(unit.class) < self.rules.classes.len(), "a known class");
        heals
    }

    /// Whether `target` is hurt and still standing (`EEComplexUnit::IsHurt_005edc82`: hit points
    /// above 0 and below the maximum, construction finished (`+0x340`)). An unfinished
    /// foundation is short of its maximum but not hurt. Where the unit is is not tested: a
    /// garrisoned or carried unit is hurt too, so TargetNeedsHealing (`EEUGHealUnit::
    /// EvaluateCondition` 00612e0e) answers true for it.
    fn hurt(&self, target: &Unit) -> bool {
        let full = self.class_of(target).hit_points;
        let standing = target.alive && !target.foundation;
        let hurt = standing && target.hit_points > 0 && target.hit_points < full;
        assert!(!hurt || target.hit_points < full);
        assert!(!hurt || !target.foundation, "a foundation is built, not healed");
        assert!(!hurt || target.alive, "the dead are not healed");
        hurt
    }

    /// Whether `healer` would heal `target` now (TargetNeedsHealing, `EEUGHealUnit`'s condition
    /// 18001): hurt, at or below the healer's threshold share of its full health, and the
    /// healer's own or of a player not at war with the healer's.
    fn needs_healing(&self, healer: &Unit, target: &Unit) -> bool {
        if !self.hurt(target) {
            return false;
        }
        let full = self.class_of(target).hit_points;
        // The original divides in the FPU's double precision and compares with the float.
        let share = f64::from(target.hit_points) / f64::from(full);
        let threshold = f64::from(self.class_of(healer).heal_threshold);
        let friend = target.owner == healer.owner || !self.at_war(target.owner, healer.owner);
        let needs = share <= threshold && friend;
        assert!(share < 1.0, "a hurt unit is below full health");
        assert!(!needs || friend, "only friends are healed");
        needs
    }

    /// Whether the healer would choose `target` in its search (`FUN_00630e07`): a class with a
    /// healable set, a target other than itself that needs healing, of a class in that set.
    pub(crate) fn healable(&self, healer: &Unit, target: &Unit) -> bool {
        let set = self.class_of(healer).healable_set;
        let chosen = set != 0
            && target.id != healer.id
            && self.needs_healing(healer, target)
            && self.rules.catalog.in_set(set, target.class);
        assert!(!chosen || target.id != healer.id, "a healer does not choose itself");
        assert!(!chosen || target.alive);
        chosen
    }

    /// `EEUGHealUnit`'s slot 28 (00612fac, read with the disassembly) for `healer` healing
    /// `target`: whether it would heal it now (`CanHealUnit_00630e07`). `AdvanceGoalQueue`
    /// (005eae25) pops a heal goal that comes up without it. False when the patient is gone.
    pub(super) fn heal_valid(&self, healer: &Unit, target: u32) -> bool {
        let patient = self.unit(target);
        let valid = patient.is_some_and(|patient| self.healable(healer, patient));
        assert!(!valid || patient.is_some_and(|p| p.alive), "a living patient");
        assert!(!valid || target != healer.id, "a healer does not heal itself");
        valid
    }

    /// `HealeeInHealingRange_00612c2f`: the squared distance between the two positions, heights
    /// included (`GE3DPoint::DistanceToSquared`, `lle` 10001dac, x, y and then the height), at
    /// most the healer's class's healing range (`class+0x4a0`) squared, neither rounded. One off
    /// the map stands at (−10000, −10000) (`Unit::place_seen`), so a medic walks on past the
    /// spot a Teleport lifted its patient from (caster battle 22, tick 825).
    fn in_healing_range(&self, healer: &Unit, healee: &Unit) -> bool {
        let range = X87::load(self.class_of(healer).healing_range);
        let away = |from: f32, to: f32| {
            let apart = X87::load(to) - from;
            apart * apart
        };
        let (from, to) = (healer.place_seen(), healee.place_seen());
        let squared = away(from[0], to[0]) + away(from[1], to[1]) + away(from[2], to[2]);
        assert!(squared >= 0.0, "a square");
        assert!(healer.alive, "the living heal");
        squared <= range * range
    }

    /// Answers a healer condition, or `None` when the id is not one. HealSearchTimeElapsed is
    /// the base switch's (`EEUnitClass::EvaluateCondition`); the rest are the heal goal's
    /// (`EEUGHealUnit::EvaluateCondition` 00612e0e), false under any other goal.
    pub(super) fn healer_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        if !(HEAL_SEARCH_TIME_ELAPSED..=HEALEE_NO_LONGER_VISIBLE).contains(&id) {
            return None;
        }
        let unit = self.units()[crate::map::index(index)];
        if id == HEAL_SEARCH_TIME_ELAPSED {
            let class = self.class_of(&unit);
            return Some(class.heal_search_seconds != 0.0 && unit.heal_search == 0.0);
        }
        let Target::Heal { id: healee, .. } = unit.goal.target else { return Some(false) };
        // The goal's pointer: one replaced this tick is the old one, dead where it stood.
        let target = self.unit_or_replaced(healee);
        let holds = match id {
            TARGET_NEEDS_HEALING => target.is_some_and(|t| self.needs_healing(&unit, &t)),
            HEALEE_IN_HEALING_RANGE => target.is_some_and(|t| self.in_healing_range(&unit, &t)),
            GOAL_IS_HEAL => true,
            // `IsUnitFacingTarget_0061fc51` (0x4654): a medic turns to its patient first.
            FACING_HEALEE => target.is_some_and(|t| {
                let [x, y, _] = t.place_seen();
                self.faces(&unit, (x, y))
            }),
            HEALEE_DESTROYED => target.is_none_or(|t| !t.alive || t.hit_points == 0),
            // Only a person's healer asks (player slot 29, 0x4656): whether the owner sees the
            // healee (`IsUnitVisibleToPlayer_00631b64` with 1). A computer player's never does.
            HEALEE_NO_LONGER_VISIBLE => target.is_some_and(|t| {
                self.is_human(unit.owner)
                    && !crate::triggers::conditions::visible_to(self, &t, unit.owner, true)
            }),
            _ => unreachable!("the range is checked above"),
        };
        assert!(unit.alive, "the living are asked");
        assert!(!holds || id != TARGET_NEEDS_HEALING || target.is_some());
        assert!(holds || id != GOAL_IS_HEAL, "a heal goal is one");
        Some(holds)
    }

    /// The healer actions' entries; `None` when the action is not one of the healer's.
    pub(super) fn healer_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        match entered {
            healer::LOOK_FOR_HEALEE => self.look_for_healee(index),
            // TurnToFaceHealee (`EEUGHealUnit::EnterAction` 00612ca3) and HealUnit
            // (`EEUnitClass::virtual_51` 00621019): the healer stops and starts its animation
            // ([`World::healer_animation`]); its physics action turns it (`set_physics`). The healing
            // effect, a picture only, is not ported.
            healer::TURN_TO_FACE_HEALEE | healer::HEAL_UNIT => {
                self.healer_animation(index, entered);
                self.stop(index);
            }
            _ => return None,
        }
        assert!(HEALER_ACTIONS.contains(&entered));
        assert!(
            entered == healer::LOOK_FOR_HEALEE
                || self.units()[crate::map::index(index)].waypoints_left() == 0,
            "a healer stands to heal"
        );
        assert_eq!(self.units()[crate::map::index(index)].action, entered, "entered in place");
        Some(None)
    }

    /// The healer's animation on entering TurnToFaceHealee or HealUnit: turning, the walk (13)
    /// unless the healee is faced or the walk plays (`EEUGHealUnit::EnterAction` 00612ca3,
    /// `IsUnitFacingTarget_0061fc51`); healing, the graphic's animation 3 when the healee is in
    /// healing range (`EEUnitClass::HealUnit_00621019`, `HealeeInHealingRange_00612c2f`).
    fn healer_animation(&mut self, index: u32, entered: u16) {
        use crate::animation::{HEAL, WALK};
        let unit = self.units()[crate::map::index(index)];
        let Target::Heal { id, .. } = unit.goal.target else { return };
        let Some(healee) = self.unit_or_replaced(id) else { return };
        let start = if entered == healer::TURN_TO_FACE_HEALEE {
            let [x, y, _] = healee.place_seen();
            let faced = self.faces(&unit, (x, y));
            (!faced && unit.animation != WALK).then_some(WALK)
        } else {
            self.in_healing_range(&unit, &healee).then_some(HEAL)
        };
        if let Some(which) = start {
            self.start_animation(index, which, false);
        }
        assert!(HEALER_ACTIONS.contains(&entered), "a healer's action");
        assert!(start.is_none_or(|w| self.units()[crate::map::index(index)].animation == w));
    }

    /// LookForHealee's entry (`EEUnitClass::EnterAction` 0061ad41, case 16000): the first
    /// healable unit within sight (`FindHealee_00620a68`) gets a heal goal, a patrol, move
    /// or explore goal waiting behind it; the search countdown starts again either way.
    fn look_for_healee(&mut self, index: u32) {
        let healer = self.units()[crate::map::index(index)];
        let sight = self.class_of(&healer).line_of_sight;
        // `FindHealee_00620a68`: the units of the circle (`FindUnitsInCircle_00635f39`) from the
        // last listed, the first it would heal that stands in its zone or a touching area
        // (`InSameZone_005ecad0`).
        let mut near = [0u32; crate::regions::FOUND_MAX];
        let count = self.units_in_circle((healer.x, healer.y), sight, &mut near);
        let found = near[..count].iter().rev().find_map(|at| {
            let target = &self.units()[crate::map::index(*at)];
            (self.healable(&healer, target) && self.in_same_zone(&healer, target))
                .then_some(target.id)
        });
        if let Some(patient) = found.and_then(|id| self.unit(id)).copied() {
            let keep = matches!(
                healer.goal.target,
                Target::Patrol { .. } | Target::Location { .. } | Target::Explore { .. }
            );
            let goal = Goal { target: Target::heal(&patient), player: false, attempts: 0 };
            self.push_goal(index, goal, keep);
        }
        self.unit_mut(index).heal_search = self.class_of(&healer).heal_search_seconds;
        assert!(self.units()[crate::map::index(index)].heal_search >= 0.0, "a countdown");
        assert!(found != Some(healer.id), "a healer never heals itself");
        assert!(found.is_none() || matches!(self.unit_mut(index).goal.target, Target::Heal { .. }));
    }

    /// Player `player` orders its healer `unit` to heal `target` (`EEMHealUnit::Execute`
    /// 004b74e0): the selection, as groups, takes a heal goal of the player's own on the target
    /// (`EEUGHealUnit(target, 1)`, replacing) and is dispatched into HealUnit (group action
    /// 16001), whose conditions walk it within range or let it go when the target needs no
    /// healing. Only a scripted unit that heals takes it. Like the original, which looks the
    /// target up by id (`LookUpObjectById_0053b889`) and pushes the goal for whatever it finds,
    /// the order takes a dead or held target and the healer itself; the goal's conditions
    /// (HealeeDestroyed, TargetNeedsHealing) let it go.
    pub(crate) fn order_heal(&mut self, player: u8, unit: u32, target: u32) {
        let Some(index) = self.reached(player, unit) else { return };
        let healer = self.units()[crate::map::index(index)];
        if healer.action == 0 || !self.heals(&healer) || self.unit(target).is_none() {
            return;
        }
        self.heal_goal(index, target);
        let ordered = self.units()[crate::map::index(index)];
        assert!(self.heals(&ordered), "only a healer takes the plain order");
        let fresh =
            matches!(ordered.goal.target, Target::Heal { id, elapsed: 0, .. } if id == target);
        assert!(fresh, "a fresh goal");
    }

    /// Unit `index` takes the player's heal goal on `target` (`EEUGHealUnit(target, 1)`,
    /// replacing its head, `PushUnitGoal_005f05bd(goal, 0, 0)`) and enters HealUnit (16001),
    /// as `EEActiveGroup::DispatchGoal` (005dd463, group action 0x3e81) gives it.
    pub(crate) fn heal_goal(&mut self, index: u32, target: u32) {
        let patient = self.unit(target).copied().expect("the callers found the target");
        let goal = Goal { target: Target::heal(&patient), player: true, attempts: 0 };
        self.push_goal(index, goal, false);
        self.enter(index, healer::HEAL_UNIT);
        let ordered = self.units()[crate::map::index(index)];
        assert!(ordered.goal.player, "the player's own goal");
        assert!(matches!(ordered.goal.target, Target::Heal { id, .. } if id == target));
        assert!(ordered.alive, "the living heal");
    }

    /// Whether the interface lets unit `healer` be aimed at unit `target` to heal it
    /// (`HealModeMouse_00659391`, `UnitSetContains_004a7618`): the target's class is in the
    /// healer's heal set. False when either is gone.
    pub fn may_heal(&self, healer: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(healer), self.unit(target)) else { return false };
        let set = self.class_of(by).healable_set;
        let may = set != 0 && self.rules.catalog.in_set(set, on.class);
        assert!(!may || set != 0, "a heal set");
        assert!(usize::from(on.class) < self.rules.classes.len(), "a known class");
        may
    }

    /// Whether a right click on `target` has the selection's first unit `healer` heal it
    /// (`EEAMouseClick::IssueRightClickOrder` 00403cf1): a healer (`class+0x624`), the target
    /// alive, both on the map (`+8`), and the healer's search would choose the target
    /// (`CanHealUnit_00630e07`). False when either is gone.
    pub fn right_click_heals(&self, healer: u32, target: u32) -> bool {
        let (Some(by), Some(on)) = (self.unit(healer), self.unit(target)) else { return false };
        let placed = by.alive && on.alive && !by.held && !on.held;
        let heals = placed && on.hit_points > 0 && self.heals(by) && self.healable(by, on);
        assert!(!heals || healer != target, "a healer does not heal itself");
        assert!(!heals || on.hit_points > 0, "only the living");
        heals
    }

    /// A healer's update (`EEUCLand::UpdateUnit` 00605347 for a class in the healers' set): the
    /// search countdown, then the heal goal's update.
    pub(crate) fn healer_work(&mut self, index: u32) {
        if !self.heals(&self.units()[crate::map::index(index)]) {
            return;
        }
        let unit = self.units()[crate::map::index(index)];
        // `FUN_00600822`: seconds less the tick's milliseconds × 0.001, in the FPU's double
        // precision, stored as a float, floored at 0.
        if unit.heal_search > 0.0 {
            let tick = f64::from(self.time_step().milliseconds);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "stored as a float, as the original"
            )]
            let left = (f64::from(unit.heal_search) - tick * f64::from(0.001f32)) as f32;
            self.unit_mut(index).heal_search = if left < 0.0 { 0.0 } else { left };
        }
        if unit.action == healer::HEAL_UNIT {
            self.heal_tick(index);
        }
        assert!(self.units()[crate::map::index(index)].heal_search >= 0.0, "floored at 0");
        assert!(self.units()[crate::map::index(index)].heal_search <= unit.heal_search);
    }

    /// The heal goal's update (`EEUGHealUnit` slot 29, 00612ef8; read from the disassembly):
    /// toward a living target of the healer's own or a player not at war with it, the tick's
    /// milliseconds gather; past a second, the target gains the healer's healing points, up to
    /// its maximum, and a second is taken off, once however long the tick was (00612f8a), so
    /// ticks of over a second leave more than one gathered. Nothing gathers while a cinematic plays
    /// (`DAT_00918ea0`, 00612f32).
    fn heal_tick(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let Target::Heal { id, elapsed, place } = unit.goal.target else { return };
        let Some(at) = self.index_of(id) else { return };
        let target = self.units()[crate::map::index(at)];
        let friend = target.owner == unit.owner || !self.at_war(target.owner, unit.owner);
        if self.cinematic || !target.alive || target.hit_points == 0 || !friend {
            return;
        }
        let gathered = elapsed + self.step_milliseconds().max(1);
        let mut elapsed = gathered;
        if elapsed > HEAL_PERIOD_MS {
            let full = self.class_of(&target).hit_points;
            let healed = target.hit_points.saturating_add(self.class_of(&unit).healing_points);
            self.unit_mut(at).hit_points = healed.min(full);
            elapsed -= HEAL_PERIOD_MS;
        }
        self.unit_mut(index).goal.target = Target::Heal { id, elapsed, place };
        assert!(gathered <= HEAL_PERIOD_MS || elapsed + HEAL_PERIOD_MS == gathered, "once");
        assert!(elapsed > 0, "time gathers, and a heal leaves the remainder");
        // A patient above its maximum comes down to it (00612f7e..00612f85), so the floor is the
        // lesser of the two.
        let floor = target.hit_points.min(self.class_of(&target).hit_points);
        assert!(self.units()[crate::map::index(at)].hit_points >= floor, "no harm");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::{Behaviors, Stance, action};
    use super::*;
    use crate::world::tests::Fixture;
    use std::vec;

    /// The game's Healer script with the land movement and patrol it is included with, cut to
    /// what these tests need.
    const SCRIPT: &[u8] = b"
        Idle { HealSearchTimeElapsed true(LookForHealee) }
        LookForHealee {
            GoalIsHeal true(TurnToFaceHealee)
            GoalIsLocation true(Advance) false(ShouldIReturnToInitialContactLocation)
        }
        TurnToFaceHealee {
            anyof(HealeeDestroyed,UnitNotOnMap,HealeeNoLongerVisible) true(ShouldIReturnToInitialContactLocation)
            HealeeInHealingRange false(PrepareToMove)
            FacingHealee true(HealUnit)
        }
        HealUnit {
            TargetNeedsHealing false(ShouldIReturnToInitialContactLocation)
            anyof(HealeeDestroyed,UnitNotOnMap,HealeeNoLongerVisible) true(ShouldIReturnToInitialContactLocation)
            HealeeInHealingRange false(PrepareToMove)
        }
        PrepareToMove { NoMoreWaypoints true(TurnToUnitFacing) MovePreparationComplete true(Advance) }
        Advance { ArrivedAtMoveWaypoint true(GetNextMoveWaypoint) }
        GetNextMoveWaypoint {
            HealeeInHealingRange true(TurnToFaceHealee)
            NextWaypointRetrieved true(Advance) false(TurnToUnitFacing)
        }
        TurnToUnitFacing { UnitFacingNotRequired true(ReacquireGoal) }
        ReacquireGoal { GoalIsHeal true(TurnToFaceHealee) UnitHasGoal false(Idle) }
        ShouldIReturnToInitialContactLocation {
            allof(HasValidInitialContactLocation,ReturnsToInitialContactLocation,GoalIsNotPlayerInitiated) true(ReturnToInitialContactLocation) false(Idle)
        }
        ReturnToInitialContactLocation { AlwaysTrue true(PrepareToMove) }
    ";

    /// The healing range is taken in space, its edge counting as in.
    #[test]
    fn the_healing_range_counts_the_height() {
        let mut fixture = Fixture::new();
        fixture.classes[1].healing_range = 2.0;
        let mut world = fixture.world(1);
        let ids = [4.5, 6.5].map(|x| world.spawn(1, 1, x, 6.5, None).unwrap());
        let [mut healer, healee] = ids.map(|id| *world.unit(id).unwrap());
        healer.z = healee.z;
        assert!(world.in_healing_range(&healer, &healee), "the edge");
        healer.z = healee.z + 0.5;
        assert!(!world.in_healing_range(&healer, &healee), "above it, out of range");
    }

    /// A patient replaced this tick is the old one, dead where it stood, for the goal that holds
    /// it: destroyed (00612e0e), yet in healing range (00612c2f asks no life), so a medic walking
    /// up turns to it at its next waypoint, and it leads him there (00612c20).
    #[test]
    fn a_patient_replaced_this_tick_is_still_in_range() {
        let mut fixture = Fixture::new();
        fixture.classes[1].healing_range = 2.0;
        fixture.classes.resize(6, crate::classes::Class::default());
        fixture.classes[5] = fixture.classes[2];
        let mut world = fixture.world(1);
        let medic = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let citizen = world.spawn(1, 2, 5.5, 6.5, Some(1)).unwrap();
        let index = world.index_of(medic).unwrap();
        let target = Target::heal(world.unit(citizen).unwrap());
        world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
        world.added.ticking = true;
        world.convert_units(1, 2, 5);
        assert!(world.index_of(citizen).is_none(), "rebuilt under a new id");
        assert_eq!(world.healer_condition(index, HEALEE_IN_HEALING_RANGE), Some(true));
        assert_eq!(world.healer_condition(index, HEALEE_DESTROYED), Some(true), "dead");
        assert_eq!(world.healer_condition(index, TARGET_NEEDS_HEALING), Some(false));
        let unit = *world.unit(medic).unwrap();
        assert_eq!(world.destination(&unit), Some((5, 6)), "where it stood");
    }

    /// A patient off the map is out of healing range wherever it was lifted, standing at
    /// (−10000, −10000) (`TakeUnitOffMap_005ef8a8`; `HealeeInHealingRange_00612c2f` measures to
    /// `+0x13c`), and in range again back on the map; two off the map stand on one point.
    #[test]
    fn a_patient_off_the_map_is_out_of_healing_range() {
        let mut fixture = Fixture::new();
        fixture.classes[1].healing_range = 2.0;
        let mut world = fixture.world(1);
        let ids = [5.5, 6.5].map(|x| world.spawn(1, 1, x, 6.5, None).unwrap());
        let [mut healer, mut healee] = ids.map(|id| *world.unit(id).unwrap());
        assert!(world.in_healing_range(&healer, &healee), "a tile off");
        healee.held = true;
        assert!(!world.in_healing_range(&healer, &healee), "lifted");
        healer.held = true;
        assert!(world.in_healing_range(&healer, &healee), "both off the map");
    }

    /// Runs `body` with class 1 a healer (23 points a second, range 2, a search every second,
    /// any hurt share, sight 6) following the script, among three players with 1 and 2 at war;
    /// classes 1 and 2 are healable (unit set 74) and the healer is in the healers' set (129).
    pub(crate) fn with_healer(body: impl FnOnce(&mut World<'_>)) {
        with_healer_class(|_| {}, body);
    }

    /// [`with_healer`], the medics' class given to `adjust` before the world is made.
    fn with_healer_class(
        adjust: impl FnOnce(&mut crate::classes::Class),
        body: impl FnOnce(&mut World<'_>),
    ) {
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
        let medic = &mut fixture.classes[1];
        (medic.healing_points, medic.healable_set, medic.attack) = (23, 74, 0.0);
        (medic.healing_range, medic.heal_search_seconds, medic.heal_threshold) = (2.0, 1.0, 1.0);
        medic.line_of_sight = 6.0;
        adjust(medic);
        // The citizens neither fight nor follow a script.
        (fixture.classes[2].behavior_group, fixture.classes[2].attack) = (1, 0.0);
        fixture.classes[4].behavior_group = 1;
        fixture.sets = vec![[0u64; crate::effects::SET_WORDS]; 130];
        fixture.sets[74][0] = 1 << 1 | 1 << 2;
        fixture.sets[usize::try_from(HEALERS).unwrap()][0] = 1 << 1;
        let mut world = fixture.world(5);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        body(&mut world);
    }

    fn run(world: &mut World<'_>, ticks: u32) {
        for _ in 0..ticks {
            world.step();
        }
    }

    /// A healer's heal goal updates at the end of its class's update, after its transitions
    /// (the head's slot 29 after 00600822 in `EEUCLand::UpdateUnit` 00605347): the tick it
    /// enters HealUnit already gathers that tick's milliseconds.
    #[test]
    fn a_heal_gathers_its_first_tick_as_it_enters() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            world.spawn(1, 2, 4.5, 6.5, Some(full - 40)).unwrap();
            let mut gathered = None;
            for _ in 0..200u32 {
                world.step();
                let unit = *world.unit(medic).unwrap();
                if unit.action == healer::HEAL_UNIT {
                    if let Target::Heal { elapsed, .. } = unit.goal.target {
                        gathered = Some(elapsed);
                    }
                    break;
                }
            }
            assert_eq!(gathered, Some(world.step_milliseconds()), "this tick's already");
        });
    }

    /// A medic whose patient stands behind it turns in place first and heals only once it faces
    /// it (FacingHealee 18004, `IsUnitFacingTarget_0061fc51`).
    #[test]
    fn a_medic_turns_to_its_patient_before_it_heals() {
        // It turns a tenth of a circle a second at most.
        let slow = |medic: &mut crate::classes::Class| {
            (medic.maximum_angular_velocity, medic.angular_acceleration) = (0.6, 10.0);
            medic.acceleration = 10.0;
        };
        with_healer_class(slow, |world| {
            let medic = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(medic).unwrap();
            // Facing -x, its patient on +x.
            world.unit_mut(index).yaw = core::f32::consts::FRAC_PI_2;
            let full = world.rules.classes[2].hit_points;
            let patient = world.spawn(1, 2, 6.5, 6.5, Some(full - 40)).unwrap();
            let mut turned = 0u32;
            for _ in 0..200u32 {
                world.step();
                let unit = *world.unit(medic).unwrap();
                if unit.action == healer::HEAL_UNIT {
                    break;
                }
                turned += u32::from(unit.action == healer::TURN_TO_FACE_HEALEE);
                assert_eq!(world.unit(patient).unwrap().hit_points, full - 40, "not yet");
            }
            let unit = *world.unit(medic).unwrap();
            assert_eq!(unit.action, healer::HEAL_UNIT);
            assert!(turned > 1, "it took its time to turn: {turned}");
            let at = *world.unit(patient).unwrap();
            assert!(world.faces(&unit, (at.x, at.y)), "faced when it heals");
        });
    }

    /// The world's first unit has id 0 and is a patient like any other (`CanHealUnit_00630e07`
    /// never asks its id): a healer of a player its owner is not at war with takes it on.
    #[test]
    fn the_unit_of_id_0_is_healed() {
        with_healer(|world| {
            let patient = world.spawn(0, 2, 6.5, 6.5, Some(5)).unwrap();
            assert_eq!(patient, 0, "the first unit");
            let medic = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(medic).unwrap();
            assert!(!world.at_war(0, 1), "no war yet");
            assert!(world.heal_valid(world.unit(medic).unwrap(), patient), "one to heal");
            world.heal_goal(index, patient);
            let goal = world.unit(medic).unwrap().goal.target;
            assert!(matches!(goal, Target::Heal { id: 0, .. }), "its goal");
            for _ in 0..21u32 {
                world.heal_tick(index);
            }
            assert_eq!(world.unit(patient).unwrap().hit_points, 28, "a second's points");
        });
    }

    /// HealeeNoLongerVisible is asked of a person's healer alone (player slot 29, 00612e0e), and
    /// a cinematic holds the healing (`DAT_00918ea0`, 00612f32).
    #[test]
    fn a_computers_healer_loses_no_patient_to_the_dark() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let patient = world.spawn(1, 2, 4.5, 6.5, Some(5)).unwrap();
            let index = world.index_of(medic).unwrap();
            world.heal_goal(index, patient);
            let at = world.index_of(patient).unwrap();
            world.unit_mut(at).held = true;
            assert_eq!(world.healer_condition(index, HEALEE_NO_LONGER_VISIBLE), Some(true));
            crate::crowding::tests::played_by_computer(world, 1);
            assert_eq!(world.healer_condition(index, HEALEE_NO_LONGER_VISIBLE), Some(false));
            world.unit_mut(at).held = false;
            world.cinematic = true;
            for _ in 0..100u32 {
                world.heal_tick(index);
            }
            assert_eq!(world.unit(patient).unwrap().hit_points, 5, "held");
            world.cinematic = false;
            for _ in 0..21u32 {
                world.heal_tick(index);
            }
            assert_eq!(world.unit(patient).unwrap().hit_points, 28, "a second's points");
        });
    }

    /// The medic's animations: once in HealUnit with the healee in range it plays the graphic's
    /// animation 3 (`EEUnitClass::HealUnit_00621019`), and TurnToFaceHealee walks (13) only
    /// while the healee is not faced (`EEUGHealUnit::EnterAction` 00612ca3).
    #[test]
    fn a_medic_heals_with_its_heal_animation() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            world.spawn(1, 2, 4.5, 6.5, Some(full - 40)).unwrap();
            let mut healing = None;
            for _ in 0..200u32 {
                world.step();
                let unit = *world.unit(medic).unwrap();
                if unit.action == healer::HEAL_UNIT {
                    healing = Some(unit.animation);
                    break;
                }
            }
            assert_eq!(healing, Some(crate::animation::HEAL), "the heal animation");
            let index = world.index_of(medic).unwrap();
            // Faced (the healee lies along +x, a yaw of -pi/2): TurnToFaceHealee leaves the
            // animation; turned away, it walks.
            world.unit_mut(index).yaw = -core::f32::consts::FRAC_PI_2;
            world.healer_animation(index, healer::TURN_TO_FACE_HEALEE);
            assert_eq!(world.unit(medic).unwrap().animation, crate::animation::HEAL);
            world.unit_mut(index).yaw = core::f32::consts::FRAC_PI_2;
            world.healer_animation(index, healer::TURN_TO_FACE_HEALEE);
            assert_eq!(world.unit(medic).unwrap().animation, crate::animation::WALK);
        });
    }

    /// FacingHealee (18004, `IsUnitFacingTarget_0061fc51`): a medic looking away from a citizen
    /// within its reach turns in place first, healing only once within 2.5 degrees of it; and
    /// HealeeNoLongerVisible (18006) holds for a person's medic whose owner no longer sees the
    /// healee, never for a computer player's (the owner's slot 29).
    #[test]
    fn a_medic_turns_before_it_heals() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 4.5, 6.5, Some(full - 40)).unwrap();
            let index = world.index_of(medic).unwrap();
            // A class with no angular speed turns at once; this one turns at 2 radians a
            // second, so half a turn takes some 31 ticks.
            let medics = world.stats_mut(1, 1);
            (medics.maximum_angular_velocity, medics.angular_acceleration) = (2.0, 100.0);
            // The citizen lies along +x, a yaw of -pi/2; the medic looks the other way.
            world.unit_mut(index).yaw = core::f32::consts::FRAC_PI_2;
            let mut turning = 0;
            for _ in 0..400u32 {
                world.step();
                let unit = *world.unit(medic).unwrap();
                turning += u32::from(unit.action == healer::TURN_TO_FACE_HEALEE);
                if unit.action == healer::HEAL_UNIT {
                    break;
                }
            }
            let unit = *world.unit(medic).unwrap();
            assert_eq!(unit.action, healer::HEAL_UNIT, "healing in the end");
            assert!(turning > 20, "some ticks of turning first: {turning}");
            assert!(world.faces(&unit, (4.5, 6.5)), "faced as it starts");
            assert_eq!(world.healer_condition(index, FACING_HEALEE), Some(true));
            world.unit_mut(index).yaw = 0.0;
            assert_eq!(world.healer_condition(index, FACING_HEALEE), Some(false), "a side look");
            let lost = |world: &mut World<'_>| {
                world.healer_condition(index, HEALEE_NO_LONGER_VISIBLE).expect("a heal goal")
            };
            assert!(!lost(world), "in sight");
            let at = world.index_of(citizen).unwrap();
            world.unit_mut(at).held = true;
            assert!(lost(world), "gone from the map, unseen");
            crate::crowding::tests::played_by_computer(world, 1);
            assert!(!lost(world), "a computer player's never asks");
        });
    }

    /// A medic finds a hurt citizen of its own four tiles off once its search comes round,
    /// walks within reach, and heals it 23 points a second, to exactly full; then it idles with
    /// no goal. The first second of healing lands only after more than a second in HealUnit.
    #[test]
    fn a_medic_walks_up_and_heals_to_full() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 7.5, 6.5, Some(full - 40)).unwrap();
            let mut first_heal = None;
            for tick in 0..600u32 {
                world.step();
                let hp = world.unit(citizen).unwrap().hit_points;
                if first_heal.is_none() && hp > full - 40 {
                    first_heal = Some((tick, hp));
                }
            }
            let (tick, hp) = first_heal.expect("healed");
            assert_eq!(hp, full - 40 + 23, "one second's points");
            assert!(tick > 20, "after the search and more than a second: {tick}");
            assert_eq!(world.unit(citizen).unwrap().hit_points, full, "to full, no further");
            let medic = *world.unit(medic).unwrap();
            assert!(medic.x > 4.0, "it walked toward the citizen");
            assert_eq!(medic.goal, Goal::default(), "nothing left to heal");
            // Idle, or looking again on its search's beat.
            assert!([action::IDLE, healer::LOOK_FOR_HEALEE].contains(&medic.action));
        });
    }

    /// A patient taken aboard while its medic turns to it leaves the medic walking, not idle: the
    /// heal goal's point is the patient's position with no test of its place (00612c20), -10000
    /// off the map, and the path request brings that to the map's nearest tile
    /// (`SnapPointToMapTile_004a668a`). NeoEE's sea game 843, played on past its orders: at tick
    /// 16,016 its medic prepared to move and the port's stood Idle.
    #[test]
    fn a_medic_walks_on_when_its_patient_is_taken_aboard() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 6.5, 6.5, Some(full - 40)).unwrap();
            let [index, patient] = [medic, citizen].map(|id| world.index_of(id).unwrap());
            // A person's medic gives up a patient it no longer sees (0x4656); a computer's does not.
            crate::crowding::tests::played_by_computer(world, 1);
            let target = Target::heal(world.unit(citizen).unwrap());
            world.take_off_map(patient, (6.5, 6.5));
            let unit = world.unit_mut(index);
            unit.goal = Goal { target, player: false, attempts: 0 };
            unit.action = healer::TURN_TO_FACE_HEALEE;
            let corner = crate::group_move::goal_tile(world.map(), [-10_000.0, -10_000.0, 0.0]);
            let corner = (u32::from(corner.0), u32::from(corner.1));
            let after = world.units()[crate::map::index(index)];
            assert_eq!(world.destination(&after), Some(corner), "the map's nearest tile");
            let point = world.destination_point(&after, corner);
            assert_eq!(point.0, (-10_000.0, -10_000.0), "the patient's own point");
            let aim = world.turn_aim(&after, crate::physics::Model::Land);
            assert_eq!(aim, Some((-10_000.0, -10_000.0)), "and where it turns meanwhile");
            run(world, 40);
            let after = world.units()[crate::map::index(index)];
            assert!(matches!(after.goal.target, Target::Heal { id, .. } if id == citizen), "kept");
            assert!(after.x < 5.0 || after.y < 6.0, "on its way to the corner: {after:?}");
        });
    }

    /// A patient above its class's maximum comes down to it at the heal, as the original's does
    /// (`EEUGHealUnit` slot 29, 00612f7e..00612f85: the lesser of the sum and the maximum is
    /// stored whatever the patient had).
    #[test]
    fn a_heal_brings_a_patient_down_to_its_maximum() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 4.5, 6.5, Some(full + 40)).unwrap();
            let [medic, at] = [medic, citizen].map(|id| world.index_of(id).unwrap());
            world.units[crate::map::index(at)].hit_points = full + 40;
            let before = Target::Heal { id: citizen, elapsed: HEAL_PERIOD_MS, place: [0; 3] };
            world.unit_mut(medic).goal.target = before;
            world.heal_tick(medic);
            assert_eq!(world.unit(citizen).unwrap().hit_points, full, "its maximum");
        });
    }

    /// A tick of over a second (a cinematic's speed at a slow rate) heals once and takes one
    /// second off, leaving the rest gathered (00612f5e to 00612f8a: a test, not a loop).
    #[test]
    fn a_tick_of_over_a_second_heals_once() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let citizen = world.spawn(1, 2, 4.5, 6.5, Some(5)).unwrap();
            let medic = world.index_of(medic).unwrap();
            world.unit_mut(medic).goal.target =
                Target::Heal { id: citizen, elapsed: 900, place: [0; 3] };
            world.set_speed(25.6);
            world.set_rate(5);
            let step = world.step_milliseconds();
            assert!(step > 2 * HEAL_PERIOD_MS, "a long tick: {step}");
            world.heal_tick(medic);
            assert_eq!(world.unit(citizen).unwrap().hit_points, 28, "one second's points");
            let left =
                Target::Heal { id: citizen, elapsed: 900 + step - HEAL_PERIOD_MS, place: [0; 3] };
            assert_eq!(world.units[crate::map::index(medic)].goal.target, left);
        });
    }

    /// A medic does not heal an enemy, a whole unit, a class outside its healable set (the
    /// town center, class 4), or a hurt ally beyond its sight; it does heal a hurt unit of a
    /// player it is not at war with.
    #[test]
    fn medics_choose_whom_they_heal() {
        with_healer(|world| {
            let full = world.rules.classes[2].hit_points;
            world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            let enemy = world.spawn(2, 2, 4.5, 6.5, Some(full - 30)).unwrap();
            let whole = world.spawn(1, 2, 3.5, 7.5, None).unwrap();
            let hall_full = world.rules.classes[4].hit_points;
            let hall = world.spawn(1, 4, 4.5, 4.5, Some(hall_full - 50)).unwrap();
            let far = world.spawn(1, 2, 10.5, 6.5, Some(full - 30)).unwrap();
            run(world, 300);
            assert_eq!(world.unit(enemy).unwrap().hit_points, full - 30, "no enemy");
            assert_eq!(world.unit(whole).unwrap().hit_points, full, "nothing to heal");
            assert_eq!(world.unit(hall).unwrap().hit_points, hall_full - 50, "not its kind");
            assert_eq!(world.unit(far).unwrap().hit_points, full - 30, "out of sight");
            world.set_war(1, 2, false);
            world.set_war(2, 1, false);
            run(world, 300);
            assert!(world.unit(enemy).unwrap().hit_points > full - 30, "a friend now");
        });
    }

    /// A medic ordered to heal a hurt citizen beyond its sight takes the player's heal goal at
    /// once, walks up and heals it; the order is refused for a class that does not heal, for
    /// another player's medic and for an id nothing has, but not for the medic itself or a dead
    /// target, which `EEMHealUnit::Execute` (004b74e0) gives the goal like any other.
    #[test]
    fn a_medic_heals_when_ordered() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 10.5, 6.5, Some(full - 40)).unwrap();
            assert!(world.may_heal(medic, citizen), "a citizen is in the medic's set");
            assert!(!world.may_heal(citizen, medic), "a citizen heals nobody");
            world.order_heal(1, citizen, medic);
            world.order_heal(2, medic, citizen);
            world.order_heal(1, medic, 999);
            assert_eq!(world.unit(medic).unwrap().goal, Goal::default(), "refused");
            assert_eq!(world.unit(citizen).unwrap().goal, Goal::default(), "not a healer");
            world.order_heal(1, medic, medic);
            let itself = world.unit(medic).unwrap().goal.target;
            assert!(matches!(itself, Target::Heal { id, .. } if id == medic), "itself");
            let dead = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            let at = world.index_of(dead).unwrap();
            world.unit_mut(at).alive = false;
            world.order_heal(1, medic, dead);
            let target = world.unit(medic).unwrap().goal.target;
            assert!(matches!(target, Target::Heal { id, .. } if id == dead), "the dead");
            world.unit_mut(at).alive = true;
            world.order_heal(1, medic, citizen);
            let ordered = *world.unit(medic).unwrap();
            assert!(ordered.goal.player, "the player's own goal");
            assert!(matches!(ordered.goal.target, Target::Heal { id, .. } if id == citizen));
            run(world, 600);
            assert_eq!(world.unit(citizen).unwrap().hit_points, full, "healed to full");
        });
    }

    /// A heal goal that comes up as the one before it ends is asked its slot 28 (00612fac,
    /// `CanHealUnit_00630e07`): a patient still hurt is healed, one made whole in the meantime
    /// has the goal popped, and the medic is left with none (`AdvanceGoalQueue_005eae25`; an
    /// emulated game of NeoEE, battle seed 16, tick 10,902).
    #[test]
    fn a_waiting_heal_goes_when_its_patient_is_whole() {
        with_healer(|world| {
            let medic = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
            let full = world.rules.classes[2].hit_points;
            let citizen = world.spawn(1, 2, 10.5, 6.5, Some(full - 40)).unwrap();
            let at = world.index_of(medic).unwrap();
            let patient = world.index_of(citizen).unwrap();
            for whole in [false, true] {
                world.unit_mut(patient).hit_points = full - 40;
                world.order_heal(1, medic, citizen);
                let walk = Goal { target: Target::location(2, 2), ..Goal::default() };
                world.push_goal(at, walk, true);
                if whole {
                    world.unit_mut(patient).hit_points = full;
                }
                let start = world.advance_goal(at);
                assert_eq!(start.is_none(), whole, "the goal that comes up is asked");
                assert_eq!(world.unit(medic).unwrap().goal.is_some(), !whole, "or popped");
            }
        });
    }

    /// The heal message on a selection (`EEMHealUnit::Execute` 004b74e0, `DispatchGoal`'s
    /// branch 0x3e81): a medic that would heal the target now takes the heal goal and
    /// HealUnit; a medic that would not (the target whole) walks to the target's place on a
    /// location goal the player did not initiate, no engaging, and PrepareToMove; one draw for
    /// the land group either way, and nothing else draws.
    #[test]
    fn a_heal_order_walks_the_members_that_cannot_heal() {
        use crate::command::{Action, Command};
        with_healer(|world| {
            let full = world.rules.classes[2].hit_points;
            let first = world.spawn(1, 1, 2.5, 6.5, None).unwrap();
            let second = world.spawn(1, 1, 2.5, 8.5, None).unwrap();
            let hurt = world.spawn(1, 2, 9.5, 6.5, Some(full - 40)).unwrap();
            let whole = world.spawn(1, 2, 9.5, 8.5, None).unwrap();
            let order = |world: &mut World<'_>, units: &[u32], target: u32| {
                let marks = crate::group_move::LAST;
                let action = Action::Member { order: 0x92, unit: units[1], a: target, b: 0, marks };
                let command = Command { tick: world.tick(), player: 1, sequence: 0, action };
                let before = world.random_state();
                let drawn = world.execute_listed(command, units, (target, 0));
                let mut probe = rts_engine::random::Random::with_state(before);
                probe.next_in_series();
                (drawn, probe.state() == world.random_state())
            };
            assert_eq!(order(world, &[first, second], hurt), (1, true), "one draw, the group's");
            for medic in [first, second] {
                let unit = *world.unit(medic).unwrap();
                assert_eq!(unit.goal.target, Target::heal(world.unit(hurt).unwrap()));
                assert_eq!(unit.action, healer::HEAL_UNIT, "dispatched into HealUnit");
            }
            assert_eq!(order(world, &[first, second], whole), (1, true), "one draw, the group's");
            let target = world.unit(whole).copied().unwrap();
            for medic in [first, second] {
                let unit = *world.unit(medic).unwrap();
                let point = super::super::Point::exact(target.x, target.y, target.z);
                let facing = super::super::Facing::NONE;
                let walk = Target::Location { x: 9, y: 8, point, facing };
                assert_eq!(unit.goal.target, walk, "the target's place");
                assert!(!unit.goal.player, "not the player's own");
                assert_eq!(unit.action, action::PREPARE_TO_MOVE, "walking");
            }
        });
    }

    /// `IsHurt_005edc82`: a citizen short of its maximum is hurt; the same hit points on an
    /// unfinished foundation (its `+0x340` clear) are not, and neither is a citizen at full
    /// health; one off the map (garrisoned or carried) is, as IsHurt tests no place.
    #[test]
    fn a_foundation_is_not_hurt() {
        with_healer(|world| {
            let full = world.rules.classes[2].hit_points;
            let id = world.spawn(1, 2, 6.5, 6.5, Some(full - 5)).unwrap();
            let unit = *world.unit(id).unwrap();
            assert!(world.hurt(&unit), "short of its maximum");
            assert!(!world.hurt(&Unit { foundation: true, ..unit }), "a foundation is not hurt");
            assert!(!world.hurt(&Unit { hit_points: full, ..unit }), "full health");
            assert!(world.hurt(&Unit { held: true, ..unit }), "off the map, hurt all the same");
        });
    }

    /// A healer partway through healing saves and loads into a fresh world with the same
    /// checksum, and both go on alike.
    #[test]
    fn healing_survives_a_save() {
        with_healer(|played| {
            played.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let full = played.rules.classes[2].hit_points;
            played.spawn(1, 2, 6.5, 6.5, Some(full - 45)).unwrap();
            run(played, 50);
            let healer = played.units()[0];
            assert!(matches!(healer.goal.target, Target::Heal { elapsed, .. } if elapsed > 0));
            let mut bytes = vec![0u8; 1 << 20];
            let length = crate::save::save(played, &mut bytes).unwrap() as usize;
            with_healer(|loaded| {
                crate::save::load(loaded, &bytes[..length]).unwrap();
                assert_eq!(loaded.units()[0].goal, healer.goal, "the goal as saved");
                for _ in 0..100 {
                    crate::digest::assert_alike(loaded, played);
                    played.step();
                    loaded.step();
                }
            });
        });
    }
}
