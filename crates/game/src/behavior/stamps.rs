//! The goal's time stamp and the elapsed conditions (`EEUnitClass::EnterAction` 0061ad41 and
//! `EvaluateCondition` 0061b677, read with the disassembly; `notes/actions.md` 3.2).
//!
//! Every entry that reaches `EnterAction`'s common exit writes the game time (`EEPhysics+0xd0`)
//! into the head goal's `+0x0c` (goal slot 24, `004c208f`), unless the game is ending
//! (`DAT_00918e99`, which no tick of play sets). The actions with no case of their own leave
//! through the switch's default and stamp nothing ([`stamps`]). Slot 13 (`004c2081`) reads the
//! stamp back for OneSecondElapsed (5024), TwoSecondsElapsed (5025), ThreeSecondsElapsed (5026)
//! and OneAndAHalfSecondsElapsed (5029): under an order goal (`u+0x1ec`) each holds once
//! `now − stamp`, as an unsigned difference, reaches 1000, 2000, 3000 or 1500 milliseconds;
//! with no goal none holds. The prophets' scripts ask them in CastCalamity, which its own entry
//! stamped.
//!
//! The port keeps the stamp on the unit for its head goal ([`Unit::goal_stamp`]) rather than on
//! each goal: a new goal starts at 0 as the constructor (006283ab) leaves `+0x0c`, and a goal
//! that comes back to the head is stamped again by the activation's entry before any condition
//! can read it **[port: a goal resumed through InitialAttackState (2016), which stamps nothing,
//! would read its own older stamp; no script asks the elapsed conditions under an attack
//! goal]**.

use super::{Target, action};
use crate::units::Unit;
use crate::world::World;

/// The elapsed conditions (`FUN_00617cfc`) and the milliseconds each waits for.
const ONE_SECOND_ELAPSED: u16 = 5024;
const TWO_SECONDS_ELAPSED: u16 = 5025;
const THREE_SECONDS_ELAPSED: u16 = 5026;
const ONE_AND_A_HALF_SECONDS_ELAPSED: u16 = 5029;
const ELAPSED: [(u16, u32); 4] = [
    (ONE_SECOND_ELAPSED, 1000),
    (TWO_SECONDS_ELAPSED, 2000),
    (THREE_SECONDS_ELAPSED, 3000),
    (ONE_AND_A_HALF_SECONDS_ELAPSED, 1500),
];
const _: () = assert!(ELAPSED[3].1 == 0x5dc, "the original's 1500");

/// The action ids whose entry reaches the common exit (0061ad41's cases that do not return):
/// single ids and closed ranges.
const STAMPED: [(u16, u16); 19] = [
    (2001, 2002),
    (2012, 2013),
    (2017, 2017),
    (2019, 2024),
    (2026, 2031),
    (4030, 4031),
    (5000, 5002),
    (6000, 6005),
    (8000, 8000),
    (8019, 8022),
    (9000, 9000),
    (9002, 9002),
    (9006, 9006),
    (10003, 10003),
    (10006, 10006),
    (11001, 11002),
    (12000, 12008),
    (12010, 12012),
    (16000, 16002),
];

/// Whether entering `entered` stamps the head goal: its case in 0061ad41 reaches the common
/// exit. The default case (LookForEnemies 2015, InitialAttackState 2016, UnderAttack 2018,
/// ShouldIReturnToInitialContactLocation 2025, AttackEnemyBuilding 2000, ReacquireLoadContainer
/// 12009 and every id no case names) returns before it.
pub(crate) fn stamps(entered: u16) -> bool {
    let stamped = STAMPED.iter().any(|(first, last)| (*first..=*last).contains(&entered));
    assert!(!stamped || entered >= 2001, "no stamped action lies below Attack");
    assert!(!(stamped && matches!(entered, 2015 | 2016 | 2018 | 2025 | 12009)), "the default");
    stamped
}

/// Whether the elapsed condition `id` holds for `unit` at `now`, or `None` when `id` is not one
/// (`EvaluateCondition` 0061b677, cases 0x13a0, 0x13a1, 0x13a2 and 0x13a5).
pub(crate) fn elapsed(unit: &Unit, id: u16, now: u32) -> Option<bool> {
    let (_, wait) = ELAPSED.iter().find(|(elapsed, _)| *elapsed == id)?;
    // With no order goal the case returns false before it reads the clock.
    if unit.order_goal().target == Target::None {
        return Some(false);
    }
    let holds = now.wrapping_sub(unit.goal_stamp) >= *wait;
    assert!(*wait >= 1000 && *wait <= 3000, "a second to three");
    assert!(!holds || now.wrapping_sub(unit.goal_stamp) >= 1000, "at least a second");
    Some(holds)
}

impl World<'_> {
    /// The common exit of an entry of `entered` (0061ad41, `LAB_0061b60e`): the head goal, if
    /// any, takes the game time as its stamp (goal slot 24).
    pub(crate) fn stamp_goal(&mut self, index: u32, entered: u16) {
        let unit = self.units()[crate::map::index(index)];
        if !unit.alive || !stamps(entered) || !unit.goal.is_some() {
            return;
        }
        // PrepareToMove is a bird's and an airplane's own case (005fad13, 005fc48f), and it and
        // Stop are a helicopter's, a helicopter transport's and a helicopter priest's (0060462a,
        // 0060510f, 00604bbe), which end without the base's entry and stamp nothing.
        let unit_class = self.class_of(&unit).unit_class;
        let hovers = crate::physics::model(unit_class) == crate::physics::Model::Helicopter;
        let own = match entered {
            action::PREPARE_TO_MOVE => hovers || crate::physics::airborne(unit_class),
            action::STOP => hovers,
            _ => false,
        };
        if own {
            return;
        }
        let now = self.now_milliseconds();
        let stamped = self.unit_mut(index);
        stamped.goal_stamp = now;
        assert!(stamped.goal.is_some(), "only a goal is stamped");
        assert_eq!(stamped.goal_stamp, now, "the game time");
    }

    /// Whether Idle's entry leaves goal queue 0 as it is (0061ad41, case 5000): a citizen or a
    /// fishing boat (`class+0x4b4` 6 or 22) held by a container (`u+0x1d8`) with two goals or
    /// more in the queue keeps them for when it is let out.
    pub(crate) fn idle_keeps_goals(&self, unit: &Unit) -> bool {
        let unit_class = self.class_of(unit).unit_class;
        let citizen = unit_class == crate::units::CITIZEN_CLASS
            || unit_class == crate::units::FISHING_BOAT_CLASS;
        let held = matches!(unit.ferry, crate::transport::Ferry::Carried { .. });
        if !citizen || !held {
            return false;
        }
        // The deque's size (`FUN_005f3473(0)+0x10`): the head, the auto waypoints leading to
        // the order, and the goals waiting behind.
        let ahead = if unit.chain.head(&unit.goal).is_some() {
            crate::computer::idle_hook::waypoints(unit)
        } else {
            0
        };
        let goals = u32::from(unit.goal.is_some()) + ahead + unit.queued.len();
        assert!(held, "only a held unit keeps them");
        let most = crate::far_waypoints::WAYPOINTS_MAX + crate::goal_queues::QUEUED_MAX + 1;
        assert!(goals as usize <= most, "bounded");
        goals >= 2
    }

    /// Stop's entry (0061ad41, case 10006) for a class that does not override it: physics
    /// action 4, and the idle pair's draw picks the animation, started unheld (the helicopter's
    /// own entry is `crate::hover`'s).
    pub(crate) fn stop_entry(&mut self, index: u32) {
        assert_eq!(self.units()[crate::map::index(index)].action, action::STOP, "entered");
        let which = self.idle_pick(index);
        self.start_animation(index, which, false);
        let unit = self.units()[crate::map::index(index)];
        assert!(!unit.animation_held, "started unheld");
        assert!(
            unit.animation == crate::animation::IDLE
                || unit.animation == crate::animation::IDLE_ALTERNATE
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::Goal;

    /// The table matches 0061ad41's switch: the cases that return stamp nothing, the named ones
    /// do, and an id between them that no case names returns through the default.
    #[test]
    fn the_stamped_cases_are_the_switch() {
        for stamped in [2001, 2012, 2013, 2017, 2019, 2026, 2029, 5000, 6003, 8000, 9006, 10006] {
            assert!(stamps(stamped), "{stamped} reaches the exit");
        }
        for default in [2000, 2015, 2016, 2018, 2025, 2032, 5003, 9001, 10004, 12009, 16003] {
            assert!(!stamps(default), "{default} leaves through the default");
        }
        assert!(stamps(12000) && stamps(12008) && stamps(12010) && stamps(12012));
    }

    /// The elapsed conditions compare the unsigned difference with their wait, and none holds
    /// without a goal; a clock that went past the stamp's wrap still counts forward.
    #[test]
    fn the_elapsed_conditions_count_from_the_stamp() {
        let goal = Goal { target: Target::location(3, 4), player: true, attempts: 0 };
        let unit = Unit { goal, goal_stamp: 10_000, ..Unit::default() };
        assert_eq!(elapsed(&unit, ONE_SECOND_ELAPSED, 10_999), Some(false));
        assert_eq!(elapsed(&unit, ONE_SECOND_ELAPSED, 11_000), Some(true));
        assert_eq!(elapsed(&unit, ONE_AND_A_HALF_SECONDS_ELAPSED, 11_499), Some(false));
        assert_eq!(elapsed(&unit, ONE_AND_A_HALF_SECONDS_ELAPSED, 11_500), Some(true));
        assert_eq!(elapsed(&unit, TWO_SECONDS_ELAPSED, 12_000), Some(true));
        assert_eq!(elapsed(&unit, THREE_SECONDS_ELAPSED, 12_999), Some(false));
        let early = Unit { goal, goal_stamp: u32::MAX - 100, ..Unit::default() };
        assert_eq!(elapsed(&early, ONE_SECOND_ELAPSED, 900), Some(true), "wrapped forward");
        assert_eq!(elapsed(&Unit::default(), ONE_SECOND_ELAPSED, 50_000), Some(false));
        assert_eq!(elapsed(&unit, 5027, 50_000), None, "not an elapsed condition");
    }

    /// A soldier entering PrepareToMove under a goal is stamped with the game time; one that
    /// then enters LookForEnemies (the default case) keeps that stamp as time runs on; a new
    /// goal starts unstamped.
    #[test]
    fn entries_stamp_the_head_goal() {
        super::super::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                for _ in 0..5 {
                    world.step();
                }
                let goal = Goal { target: Target::location(9, 6), player: true, attempts: 0 };
                world.push_goal(index, goal, false);
                assert_eq!(world.units()[index as usize].goal_stamp, 0, "made unstamped");
                world.enter(index, action::PREPARE_TO_MOVE);
                let stamped = world.now_milliseconds();
                assert!(stamped > 0, "the clock has run");
                assert_eq!(world.units()[index as usize].goal_stamp, stamped);
                world.step();
                world.enter(index, 2015);
                assert_eq!(
                    world.units()[index as usize].goal_stamp,
                    stamped,
                    "the default stamps none"
                );
                assert!(world.now_milliseconds() > stamped, "time ran on");
            },
        );
    }

    /// PrepareToMove is a bird's own case (005fad13), and it and Stop are a helicopter's, a
    /// helicopter transport's and a helicopter priest's (0060462a, 0060510f, 00604bbe): none
    /// stamps. Party game 7020's mechs kept an earlier entry's stamp through 8000.
    #[test]
    fn a_fliers_own_entries_stamp_nothing() {
        use action::{PREPARE_TO_MOVE, STOP};
        let bird = crate::physics::AIR_ANIMAL;
        for (unit_class, entered, stamps) in [
            (bird, PREPARE_TO_MOVE, false),
            (5, PREPARE_TO_MOVE, true),
            (5, STOP, true),
            (7, PREPARE_TO_MOVE, false),
            (17, PREPARE_TO_MOVE, false),
            (26, PREPARE_TO_MOVE, false),
            (7, STOP, false),
            (7, action::IDLE, true),
        ] {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].unit_class = unit_class;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            (0..3).for_each(|_| world.step());
            world.unit_mut(index).goal =
                Goal { target: Target::location(9, 6), player: true, attempts: 0 };
            world.stamp_goal(index, entered);
            let stamp = world.unit(id).unwrap().goal_stamp;
            assert_eq!(stamp != 0, stamps, "unit class {unit_class} in {entered}: {stamp}");
        }
    }

    /// Stop's entry for a land unit stops it (physics action 4) and starts an idle animation
    /// unheld, drawn from the synchronized generator.
    #[test]
    fn stop_stops_with_an_idle_drawn() {
        super::super::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let index = world.index_of(id).unwrap();
                let before = world.random_state();
                world.enter(index, action::STOP);
                let unit = world.units()[index as usize];
                assert_eq!(unit.physics, super::super::Physics::Stop);
                assert!(!unit.animation_held, "unheld");
                assert!(matches!(
                    unit.animation,
                    crate::animation::IDLE | crate::animation::IDLE_ALTERNATE
                ));
                assert_ne!(world.random_state(), before, "one draw");
            },
        );
    }

    /// A citizen carried in a transport with a goal queued behind its head keeps both through
    /// Idle's entry; out of the transport, the same entry takes the head away.
    #[test]
    fn a_carried_citizen_keeps_its_goals_through_idle() {
        let citizen = |fixture: &mut crate::world::tests::Fixture| {
            fixture.classes[1].unit_class = crate::units::CITIZEN_CLASS;
        };
        super::super::tests::with_script_and(0, citizen, |world| {
            let id = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let first = Goal { target: Target::location(9, 6), player: true, attempts: 0 };
            let second = Goal { target: Target::location(3, 3), player: true, attempts: 0 };
            world.push_goal(index, first, false);
            world.goal_push_back(index, second, None);
            world.unit_mut(index).ferry = crate::transport::Ferry::Carried { transport: 7 };
            assert!(world.idle_keeps_goals(&world.units()[index as usize]));
            world.enter(index, action::IDLE);
            let unit = world.units()[index as usize];
            assert_eq!((unit.goal, unit.queued.len()), (first, 1), "both kept");
            world.unit_mut(index).ferry = crate::transport::Ferry::None;
            world.enter(index, action::IDLE);
            let unit = world.units()[index as usize];
            assert_eq!(unit.goal.target, second.target, "the next came up");
            assert_eq!(unit.queued.len(), 0, "and left the queue");
        });
    }
}
