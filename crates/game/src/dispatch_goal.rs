//! `EEActiveGroup::DispatchGoal` (005dd463)'s patrol branch, the gather's replace and the
//! priest's attack, as the original gives them to each member (`notes/movement.md` 4.1.11)
//! **[sure, read from the code and the disassembly of 005dd463, 005f05bd, 0061573b,
//! 0055274c, 0055d8ca, 00622017, 004c02a3 and the class constructor 0061c35b]**. The airplanes',
//! the Airport's and the carriers' branches are `crate::air_dispatch`'s.
//!
//! - **Patrol (group action 8013, 0x1f4d),** for a member that takes commands. The goal's point
//!   is its current point (`+0x24`), or with none the group's last point (`FUN_0055d8ca`). A
//!   held airplane takes launch goals to a location there (`EEUGLocation(point, 1, 1)`: the
//!   player's, no engaging; the point's whole position, its height with it), both queues emptied whatever the shift. A member whose class has no
//!   patrol (`class+0x623`, set by the class constructor when one of its first eight command
//!   buttons is Patrol, 18, and its action table has GetNextPatrolPoint, 8020), unless its
//!   computer player holds it (`u+0x341`) and its table has 8020 after all, has that location
//!   pushed (`PushUnitGoal_005f05bd`, no queue emptied) and enters PrepareToMove (8000). The rest
//!   have a clone of the patrol goal pushed and enter GetNextPatrolPoint (8020) at once, without
//!   the goal's activation. The clone (the goal's slot 4, `EEUGPatrol::Clone` 00615588, read in
//!   the disassembly 2026-12-12) stands on the point **before** the goal's
//!   (`PreviousPoint` 00552879), so 8020's next is the goal's own: a town's patrol, which starts
//!   at the point nearest the unit or its leader (`CreatePatrolGroupsForUnits_0055c631`,
//!   `EEMPatrol::Execute` 004ba255), walks to that point first. `PreviousPoint` of no point is
//!   the first, so a goal with no current point (`EEMAddPatrolPoint` 004b2f61, the trigger's
//!   patrol at 005b3ef7) walks to the group's second point, the goal's tile for the trigger,
//!   or to a lone point, unless the unit stands on it (0061573b's one-point test). Before an
//!   open chain's first there is none, and 8020 of none takes the first.
//! - **Gather (4004, 0xfa4).** In the member's zone, unless its head goal already gathers from
//!   the resource (`World::gathers_already`) or the order is shifted behind a head goal (then
//!   appended): a head gather on a resource whose type (`+0x38`) is not 3 and whose family is
//!   not 0x11 gives up its worker place (`SetWorkerPlace_005f007a(0)`); the gather is pushed in
//!   place of the head, the goals behind kept, and MoveToWaitingArea (4023) entered.
//! - **Attack (2001, 0x7d1), a priest** (unit classes 13, 14, 26): when it may convert the
//!   target (class slot 55, `+0xdc`, `World::convertible`), the attack replaces queue 0 and the
//!   priest enters ConvertEnemyUnit (2004); else, when it can attack the target at all
//!   (`CanAttackTarget_004c02a3`), as any member, InitialAttackState (2016); else it is left as
//!   it was. Shifted behind a head goal, the first two append the attack.
//!
//! Group action 7001 (0x1b59, Disband: `Finish` 005dd2aa on the group) is never dispatched:
//! no code stores it as a group's action (each of the 25 calls of 005dd463 follows a constant
//! store to `+0x6c`, or `EEMLoadTransport`'s 8000 in a register), so it needs nothing.

use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::units::Unit;
use crate::world::World;

/// The airplanes' unit class (`class+0x4b4`).
const AIRPLANE: i32 = 3;
/// The priests' unit classes.
const PRIESTS: [i32; 3] = [13, 14, 26];
/// The resource type (`+0x38`) whose head gather keeps its place: wood.
const KEEPS_PLACE_TYPE: i32 = 3;
/// The family of the animals hunted for food, whose head gather keeps its place.
const HUNTED_FAMILY: i32 = 0x11;
/// GetNextPatrolPoint.
const GET_NEXT_PATROL_POINT: u16 = crate::patrol::GET_NEXT_PATROL_POINT;

const _: () = assert!(GET_NEXT_PATROL_POINT == 0x1f54, "the original's id");

impl World<'_> {
    /// `DispatchGoal`'s patrol (0x1f4d) for member `index` on patrol group `group` from point
    /// `current` (`None`: the goal has no current point), as the module says.
    pub(crate) fn dispatch_patrol(&mut self, index: u32, group: u8, current: Option<u16>) {
        let unit = self.units()[crate::map::index(index)];
        let chain = self.patrols[usize::from(group)];
        assert!(unit.action != 0, "a member that takes commands");
        assert!(chain.live && chain.count > 0, "a group with points");
        let at = current.unwrap_or(chain.count - 1);
        let from = self.patrols.points(group)[usize::from(at)];
        let (x, y) = from.tile;
        // `EEUGLocation` (00614d47) copies the point unit's whole position (005de288, 005de370:
        // its transformation's `+0x0c`, `+0x1c`, `+0x2c`), the height it was made at with it,
        // which a helicopter's straight flight cuts its line toward (`crate::flight_path`).
        let height = f32::from_bits(from.height);
        let place = Point::exact(f32::from(x) + 0.5, f32::from(y) + 0.5, height);
        let target = Target::Location { x, y, point: place, facing: Facing::NONE };
        let walk = Goal { target, player: true, attempts: 0 };
        let airplane = self.class_of(&unit).unit_class == AIRPLANE;
        if airplane && self.held_airplane(index) {
            self.launch_goals(index, walk, false);
            return;
        }
        if !self.patrols_as_class(&unit) {
            self.push_goal(index, walk, false);
            self.enter(index, action::PREPARE_TO_MOVE);
            return;
        }
        let start = chain.cloned_at(current);
        let point = start.unwrap_or(0);
        let target = Target::Patrol { group, point, forward: true, lost: None, unset: false };
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        match start {
            Some(_) => self.enter(index, GET_NEXT_PATROL_POINT),
            None => {
                // GetNextPatrolPoint's entry with no current point: the contact forgotten, the
                // first point taken (`FUN_0055274c` of none), the attempts reset and
                // PrepareToMove entered.
                self.unit_mut(index).contact = None;
                self.enter(index, action::PREPARE_TO_MOVE);
            }
        }
        let after = self.units()[crate::map::index(index)];
        assert!(!after.alive || after.goal.is_some(), "the member holds a goal");
    }

    /// `class+0x623` for `unit`, or its computer player's hold (`u+0x341`) with
    /// GetNextPatrolPoint in its table: whether the patrol branch gives it the patrol goal.
    fn patrols_as_class(&self, unit: &Unit) -> bool {
        let button = self.class_of(unit).patrol_button;
        let next = self.table(unit).is_some_and(|t| t.action(GET_NEXT_PATROL_POINT).is_some());
        let held = self.held_by_computer(unit.owner, unit.id);
        let patrols = next && (button || held);
        assert!(!patrols || next, "a patrol needs GetNextPatrolPoint");
        assert!(!patrols || button || held, "a button or a hold");
        patrols
    }

    /// `DispatchGoal`'s gather (0xfa4) replace for `player`'s member `index` on `resource`,
    /// shifted with `shift`: true when it took the member (in its zone, not shifted behind a
    /// head goal), false for the plain order, which appends it or walks to the resource.
    pub(crate) fn gather_replace(
        &mut self,
        player: u8,
        index: u32,
        (resource, shift): (u32, bool),
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        // The plain order's own filters (`World::order_gather_queued`).
        let Some(aimed) = self.look_up(resource).copied().filter(|r| r.amount > 0 && !r.held)
        else {
            return false;
        };
        let gatherer = self.class_of(&unit);
        let kind = self.resource_type_of(&aimed);
        let slot = crate::units::gather_slot((self.class_of(&aimed), aimed.class), kind, gatherer);
        if unit.action == 0 || unit.owner != player || slot.is_none() {
            return false;
        }
        let size = self.class_of(&aimed).tile_size.clamp(1, 16);
        let tile = aimed.corner(size);
        if !self.tile_in_unit_zone(&unit, tile) || (shift && unit.goal.is_some()) {
            return false;
        }
        if let Target::Gather { resource: Some(head), .. } = unit.goal.target {
            let releases = self.unit(head).is_some_and(|r| {
                let class = self.class_of(r);
                self.resource_type_of(r) != KEEPS_PLACE_TYPE && class.family != HUNTED_FAMILY
            });
            if releases {
                self.set_worker_place(index, None, false);
            }
        }
        self.set_pace(player, unit.id, 0);
        let mode = crate::behavior::Mode::Resource;
        let target = Target::Gather { resource: Some(resource), storage: None, mode };
        let behind = unit.queued.len();
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
        let pushed = self.units()[crate::map::index(index)];
        assert_eq!(pushed.goal.target, target, "the gather heads the queue");
        assert_eq!(pushed.queued.len(), behind, "the goals behind kept");
        self.enter(index, crate::behavior::citizen::MOVE_TO_WAITING_AREA);
        true
    }

    /// `DispatchGoal`'s attack (0x7d1) for a priest, `player`'s member `index`, on `target`,
    /// shifted with `shift`: true when it took the member (a priest that takes commands), false
    /// for any other member.
    pub(crate) fn dispatch_priest(
        &mut self,
        player: u8,
        index: u32,
        (target, shift): (u32, bool),
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let priest = PRIESTS.contains(&self.class_of(&unit).unit_class);
        if unit.action == 0 || !priest {
            return false;
        }
        let Some(aimed) = self.look_up(target).copied() else { return false };
        let first = if self.convertible(&unit, &aimed) {
            crate::behavior::priest::CONVERT_ENEMY_UNIT
        } else if self.can_attack_target(&unit, &aimed) {
            action::INITIAL_ATTACK_STATE
        } else {
            return true;
        };
        let tile = self.attack_tile(&aimed);
        let goal = Goal { target: Target::Unit { id: target, tile }, player: true, attempts: 0 };
        if !shift {
            self.set_pace(player, unit.id, 0);
        }
        if self.give_copied_order(index, goal, shift) {
            self.enter(index, first);
        }
        assert!(priest, "a priest");
        assert!(aimed.id == target, "the order's target");
        true
    }

    /// `CanAttackTarget_004c02a3` for `unit` on `target`: the unit's attack (stats `+0xd8`)
    /// above 0, the target's class one that can be damaged ([`World::damageable`]), and
    /// the family table for the target's family and the unit's ammunition above 0.
    pub(crate) fn can_attack_target(&self, unit: &Unit, target: &Unit) -> bool {
        let armed = self.kind(unit.owner, unit.class).attack > 0.0;
        let theirs = self.class_of(target);
        let fraction = self.rules.combat.family_fraction(
            theirs.family,
            self.class_of(unit).ammo_type,
            crate::combat::Handicap::None,
        );
        let can = armed && self.damageable(target.class) && fraction > 0.0;
        assert!(!can || armed, "only an armed unit");
        assert!(!can || fraction > 0.0, "the table lets it hurt");
        can
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Target, action};
    use crate::selection_orders::{ATTACK, GATHER};
    use crate::world::World;

    /// The patrol branch (0x1f4d) from `EEMAddPatrolPoint`'s goal with no current point: the
    /// fixture's soldier (Patrol among its buttons, GetNextPatrolPoint in its table) takes the
    /// patrol goal at the group's first point; a class without the button walks to the point
    /// on a location goal of the player's, in PrepareToMove, and patrols nothing. The goal
    /// keeps the point's height, as a gunship's of an emulated NeoEE game did (fleet game 333,
    /// tick 8573: its goal at (39.5, 22.5, −0.119684), the PathPoint's own position).
    #[test]
    fn a_class_without_patrols_walks_to_the_point() {
        let tweak = |fixture: &mut crate::world::tests::Fixture| {
            fixture.classes[2].patrol_button = false;
        };
        crate::behavior::tests::with_script_and(0, tweak, |world| {
            let soldier = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let walker = world.spawn(0, 2, 5.5, 6.5, None).unwrap();
            world.map_mut().set_heights((9, 7), (10, 8), 0.25);
            world.order_patrol(0, soldier, (9, 6));
            world.order_patrol(0, walker, (9, 7));
            let goal = world.unit(soldier).unwrap().goal;
            assert!(matches!(goal.target, Target::Patrol { point: 0, .. }), "{goal:?}");
            let walk = world.unit(walker).unwrap().goal;
            let Target::Location { x: 9, y: 7, point, .. } = walk.target else {
                panic!("a walk: {walk:?}")
            };
            assert_eq!(point, crate::behavior::Point::exact(9.5, 7.5, 0.25), "with its height");
            assert!(walk.player, "the player's own");
            assert_ne!(world.unit(walker).unwrap().action, action::IDLE, "it goes");
        });
    }

    /// The gather's replace (0xfa4): a citizen gathering one tree with a move queued behind
    /// it, ordered to another tree in its zone, has the head replaced by the new gather and
    /// keeps the move behind it, where the plain order emptied the queue.
    #[test]
    fn a_gather_replaces_the_head_and_keeps_the_goals_behind() {
        let mut fixture = crate::world::tests::Fixture::new();
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let index = world.index_of(citizen).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let tree = world.spawn(0, 3, 8.5, 7.5, None).unwrap();
        let other = world.spawn(0, 3, 9.5, 5.5, None).unwrap();
        world.order_gather(1, citizen, tree);
        let behind = Goal { target: Target::location(3, 3), player: true, attempts: 0 };
        world.append_goal(index, behind);
        assert!(world.dispatch_air(1, GATHER, index, (other, 0)), "the replace");
        let unit = *world.unit(citizen).unwrap();
        let Target::Gather { resource, .. } = unit.goal.target else { panic!("a gather") };
        assert_eq!(resource, Some(other), "the new tree heads the queue");
        assert_eq!(world.goals_queued(&unit), [behind], "the move still behind");
        assert!(!world.dispatch_air(1, GATHER, index, (tree, 1)), "shifted: the plain append");
    }

    /// The priest's attack (0x7d1): a priest that can neither convert the target nor attack it
    /// is left as it was; one that can attack it (an attack, a family that lets it hurt)
    /// takes the attack in InitialAttackState like any member.
    #[test]
    fn a_priest_that_cannot_convert_attacks_or_is_left_alone() {
        let tweak = |fixture: &mut crate::world::tests::Fixture| {
            fixture.classes[2].unit_class = 13;
            let unarmed = crate::classes::Class { attack: 0.0, ..fixture.classes[2] };
            fixture.classes.push(unarmed);
        };
        crate::behavior::tests::with_script_and(0, tweak, |world: &mut World<'_>| {
            let priest = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            let enemy = world.spawn(0, 1, 7.5, 6.5, None).unwrap();
            let index = world.index_of(priest).unwrap();
            let (unit, aimed) = (*world.unit(priest).unwrap(), *world.unit(enemy).unwrap());
            assert!(!world.convertible(&unit, &aimed), "no conversion chance");
            assert!(world.can_attack_target(&unit, &aimed), "armed as the fixture's soldier");
            assert!(world.dispatch_air(1, ATTACK, index, (enemy, 0)), "the priest's branch");
            let attacked = *world.unit(priest).unwrap();
            assert!(matches!(attacked.goal.target, Target::Unit { id, .. } if id == enemy));
            // Unarmed, it can do neither: nothing changes.
            let other = world.spawn(1, 5, 4.5, 7.5, None).unwrap();
            let at = world.index_of(other).unwrap();
            let before = *world.unit(other).unwrap();
            assert!(world.dispatch_air(1, ATTACK, at, (enemy, 0)), "taken, and left");
            assert_eq!(*world.unit(other).unwrap(), before, "left as it was");
        });
    }

    /// `PushUnitGoal_005f05bd(goal, 0, 0)` leaves the worker place (`u+0x1f8`) alone, every
    /// goal's slot 26 being empty, and `AdvanceGoalQueue` (005eae25) and `ClearGoalQueue`
    /// (005e9664) give it up: a citizen at work that is pushed a flight keeps its place, so
    /// nobody waiting is woken (a synchronized draw), until its queue advances.
    #[test]
    fn a_push_keeps_the_worker_place_and_an_advance_gives_it_up() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let tree = world.spawn(0, 3, 8.5, 7.5, None).unwrap();
                world.order_gather(1, citizen, tree);
                world.set_worker_place(index, Some(tree), false);
                assert_eq!(world.unit(citizen).unwrap().place, Some(tree), "at work");
                let drawn = world.random_state();
                let run = Goal { target: Target::location(3, 6), player: false, attempts: 0 };
                world.push_goal(index, run, false);
                assert_eq!(world.unit(citizen).unwrap().goal, run, "the gather is replaced");
                assert_eq!(world.unit(citizen).unwrap().place, Some(tree), "the place kept");
                assert_eq!(world.random_state(), drawn, "nobody woken");
                assert_eq!(world.advance_goal(index), None, "nothing waited");
                assert_eq!(world.unit(citizen).unwrap().place, None, "given up");
            },
        );
    }

    /// A plain move (`IssueMoveGoals_005db641`, 005dccee..005dcd03) advances the queue before
    /// it empties it, so the goal behind the head is activated and thrown away: an explore
    /// goal waiting there shuffles its rings, and a move with nothing waiting draws nothing.
    #[test]
    fn a_move_activates_the_goal_behind_the_head_first() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let mut drew = [false; 2];
                for (waits, drew) in [false, true].into_iter().zip(&mut drew) {
                    let soldier = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
                    let index = world.index_of(soldier).unwrap();
                    world.order_move(1, soldier, (8, 6));
                    if waits {
                        let target = Target::explore((6, 6));
                        let explore = Goal { target, player: true, attempts: 0 };
                        world.append_goal(index, explore);
                    }
                    let before = world.random_state();
                    let made = crate::group_move::Made { player: true, capped: false };
                    let to = ([4.5, 6.5, 0.0], crate::behavior::Facing::NONE);
                    world.send_member(1, index, to, (false, 0), made);
                    *drew = world.random_state() != before;
                    let unit = *world.unit(soldier).unwrap();
                    assert!(matches!(unit.goal.target, Target::Location { x: 4, y: 6, .. }));
                    assert!(unit.queued.is_empty(), "the move stands alone");
                    assert_eq!(unit.action, action::PREPARE_TO_MOVE, "and is prepared");
                }
                assert_eq!(drew, [false, true], "only the explorer's shuffle draws");
            },
        );
    }

    /// `DispatchGoal`'s gather (0xfa4) outside the zone never asks whether the member's class
    /// can gather the resource: a citizen that gathers no wood, sent with those that do, walks
    /// to the tree's anchor corner; a soldier, which the order's filter drops, is left alone.
    #[test]
    fn a_citizen_that_cannot_gather_walks_to_a_resource_out_of_its_zone() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].unit_class = 6;
        fixture.classes[2].gather_milliseconds = [0; crate::classes::GATHER_SLOTS];
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
        let soldier = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let tree = world.spawn(0, 3, 8.5, 7.5, None).unwrap();
        for unit in [citizen, soldier] {
            let index = world.index_of(unit).unwrap();
            world.unit_mut(index).action = action::IDLE;
            // The grid's corner, outside every area.
            (world.unit_mut(index).x, world.unit_mut(index).y) = (0.5, 0.5);
            world.order_gather(1, unit, tree);
        }
        let walker = *world.unit(citizen).unwrap();
        assert!(matches!(walker.goal.target, Target::Location { x: 8, y: 7, .. }), "to the tree");
        assert_eq!(walker.action, action::PREPARE_TO_MOVE);
        assert!(!world.unit(soldier).unwrap().goal.is_some(), "not a gatherer at all");
    }

    /// `PutSiteFirstInBuildQueue_005e8a3b` advances the queue in full (005eae25): with an
    /// attack no longer valid behind the head and two walks behind it, the attack and the
    /// first walk go before Idle's own advance, which takes up the second.
    #[test]
    fn a_new_site_drops_the_goals_the_original_drops() {
        crate::behavior::tests::with_script_and(
            0,
            |_| {},
            |world| {
                let citizen = world.spawn(1, 2, 6.5, 6.5, None).unwrap();
                let index = world.index_of(citizen).unwrap();
                let friend = world.spawn(1, 1, 8.5, 7.5, None).unwrap();
                let site = world.spawn(1, 4, 3.5, 3.5, None).unwrap();
                world.order_move(1, citizen, (8, 6));
                let invalid = Target::Unit { id: friend, tile: (8, 7) };
                for target in [invalid, Target::location(2, 6), Target::location(9, 6)] {
                    let goal = Goal { target, player: true, attempts: 0 };
                    world.append_goal(index, goal);
                }
                world.put_site_first(index, site);
                let unit = *world.unit(citizen).unwrap();
                assert_eq!(unit.goal.target, Target::location(9, 6), "the second valid goal");
                assert_eq!(unit.builds[0], site, "the site first");
            },
        );
    }
}
