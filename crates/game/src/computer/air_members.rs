//! The airplanes of an air sub-group: the member records a Bomber (`EECPASGUAirBomber`, vtable
//! 008251bc) and any other airplane (`EECPASGUAirFighter`, vtable 008252c0) get in place of the
//! base's (`EECPAttackSubGroupUnit`, `computer::groups`), by `FUN_00455331`, read in the
//! disassembly (`notes/computer_players.md` 5.2.29).
//!
//! **`UpdateState`** (slot 27; the Bomber's 00406bf9, the fighter's 00406e73) has its own states 0
//! and 700 and the base's others; the fighter's puts a record whose airplane is off the map in
//! 700 first, the Bomber's does not, so a Bomber in its Airport goes on from 0. An airplane is
//! **free** with no goal (`+0x1f0`), not circling (1008), flight time left (`+0x28c`) or a holder
//! (`+0x1d8`), and an active task.
//!
//! - 0: with an enemy listed (condition 3) → 800. Else a free airplane is sent to the task's
//!   location (slot 64 of the sub-group); a free Bomber whose task has a target unit of a player
//!   its own is at war with is ordered at that target instead (slot 7), and keeps 0.
//! - 700: an airplane off the map with no holder waits. Any other, when free, is sent to the
//!   task's location, and returns to 0.
//!
//! So an airplane is sent out again every second it stands idle in its Airport.
//!
//! **`UpdateTarget`** (slot 5): the fighter's is the base's. The Bomber's (00406b25) gives no order
//! while the target it has is alive within ten tiles (`DAT_00825238`, 100.0, squared), whatever
//! the search found: it finishes its run. An aircraft carrier's (`EECPASGUAircraftCarrier`, vtable
//! 00825240) and a transport's (`EECPASGUTransport`, 00825a24) are 00651420, `return 0`: they
//! never look for a target.
//!
//! **`PullBack`** (slot 7) does nothing for either airplane (005248d4).

use super::groups::{self, Member, Step, SubGroup};
use crate::behavior::aircraft::flight;
use crate::transport::Ferry;
use crate::units::Unit;
use crate::world::World;

/// The Bombers' unit kind (`class+0x4cc` 14) and the aircraft carriers' (15), the ones
/// `FUN_00455331` tests among the airplanes and the ships.
const KIND_BOMBER: i32 = 14;
pub(super) const KIND_CARRIER: i32 = 15;
/// How near a Bomber's living target keeps it, squared (`DAT_00825238`).
const COMMITTED_SQUARED: f32 = 100.0;
const _: () = assert!(COMMITTED_SQUARED == 10.0 * 10.0, "ten tiles");
const _: () = assert!(KIND_BOMBER != KIND_CARRIER, "two kinds");

/// The record kinds this module runs (`FUN_00455331`'s 1 and 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Airplane {
    Bomber,
    Fighter,
}

/// The airplane's record `FUN_00455331` makes for `unit`: none for a transport, for a flying
/// cyber that casts ([`super::prophets::role`]) or for a helicopter (the class's slot 23).
pub(super) fn airplane(world: &World<'_>, unit: &Unit) -> Option<Airplane> {
    let class = world.class_of(unit);
    let flies = crate::flight::flies(class.unit_class)
        && !crate::transport::KINDS.contains(&class.unit_class)
        && !super::claim::HELICOPTER_CLASSES.contains(&class.unit_class)
        && super::prophets::role(world, unit).is_none();
    let kind = match class.unit_kind {
        KIND_BOMBER => Airplane::Bomber,
        _ => Airplane::Fighter,
    };
    assert!(!flies || !crate::collision::on_water(class.unit_class), "ships come first");
    assert!(class.unit_kind != KIND_BOMBER || kind == Airplane::Bomber, "by the unit kind");
    flies.then_some(kind)
}

/// Whether `unit`'s record looks for a target (slot 5): a transport's and an aircraft carrier's
/// do not.
pub(super) fn looks(world: &World<'_>, unit: &Unit) -> bool {
    let class = world.class_of(unit);
    let transport = crate::transport::KINDS.contains(&class.unit_class);
    let carrier = crate::collision::on_water(class.unit_class) && class.unit_kind == KIND_CARRIER;
    assert!(class.unit_class >= 0, "a class of unit");
    assert!(unit.id != u32::MAX, "a real unit");
    !transport && !carrier
}

/// Whether a Bomber keeps to the living target it has, within ten tiles of it (00406baf): the
/// squared distance stays on the stack to the comparison (`UnitSquaredDistance2D_00406d5e`).
pub(super) fn committed(world: &World<'_>, unit: &Unit, target: Option<u32>) -> bool {
    if airplane(world, unit) != Some(Airplane::Bomber) {
        return false;
    }
    let Some(held) = target.and_then(|id| world.unit(id)) else { return false };
    let near = super::analyzers::squared(unit, held) <= COMMITTED_SQUARED;
    assert!(held.id != unit.id, "nobody attacks itself");
    assert!(target == Some(held.id), "its own target");
    held.alive && held.hit_points > 0 && near
}

/// Whether the airplane has nothing to do and can do something (the module's notes).
fn free(unit: &Unit, sub: &SubGroup) -> bool {
    let holder = matches!(unit.ferry, Ferry::Carried { .. });
    let idle = !unit.goal.is_some() && unit.action != flight::CIRCLE;
    let free = idle && (unit.flight_milliseconds > 0 || holder) && sub.active;
    assert!(!free || sub.active, "only for a task");
    assert!(!free || unit.alive, "a living airplane");
    free
}

/// The states 0 and 700 of an airplane's `UpdateState` (00406bf9, 00406e73); false for the
/// others, which are the base's.
pub(super) fn update(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    member: &mut Member,
    airplane: Airplane,
) -> bool {
    let Some(unit) = world.unit(member.id).copied() else { return false };
    assert!(unit.id == member.id, "the member's own unit");
    if airplane == Airplane::Fighter && unit.held {
        member.state = groups::UNIT_AWAY;
    }
    match member.state {
        groups::UNIT_AWAY => {
            if unit.held && !matches!(unit.ferry, Ferry::Carried { .. }) {
                return true;
            }
            if free(&unit, sub) {
                super::air_orders::send_one(world, step.player, member, sub.location);
            }
            groups::enter_member(world, step, sub, member, groups::UNIT_IDLE);
        }
        groups::UNIT_IDLE if sub.enemy_count > 0 => {
            groups::enter_member(world, step, sub, member, groups::UNIT_LOOK);
        }
        groups::UNIT_IDLE if free(&unit, sub) => {
            let hostile = |id: &u32| {
                world
                    .unit(*id)
                    .is_some_and(|t| t.owner != step.player && world.at_war(step.player, t.owner))
            };
            let target = sub.target.filter(|_| airplane == Airplane::Bomber).filter(hostile);
            if let Some(target) = target {
                groups::order_unit_attack(world, step, member, (target, None));
            } else {
                super::air_orders::send_one(world, step.player, member, sub.location);
            }
        }
        groups::UNIT_IDLE => {}
        _ => return false,
    }
    assert!(member.state != groups::UNIT_AWAY, "it returned");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::Target;
    use crate::behavior::aircraft::tests::{land_one, spawn_circling, with_airfield};
    use crate::computer::groups::Head;
    use crate::computer::groups::tests::step;
    use crate::computer::intelligence::AIR;

    /// The fixture's airplane and its class.
    const PLANE: u16 = 5;

    fn group(id: u32) -> SubGroup {
        let head = Head { active: true, kind: 8, mode: 2, location: (9, 9), ..Head::EMPTY };
        SubGroup::manned(head, &[id])
    }

    /// 00406e73: a landed fighter is put in 700, sent out to the task's location as it has
    /// nothing to do, and returned to 0; with its goal held it is not sent again, and with the
    /// task inactive it is never sent.
    #[test]
    fn an_idle_fighter_is_sent_out_of_its_airport() {
        with_airfield(|world| {
            let (plane, _) = land_one(world);
            let mut step = step(AIR, 50_000);
            for (active, sent) in [(false, false), (true, true)] {
                let mut sub = group(plane);
                sub.active = active;
                let mut member = sub.members[0];
                let unit = *world.unit(plane).unwrap();
                assert_eq!(airplane(world, &unit), Some(Airplane::Fighter));
                assert!(update(world, &mut step, &mut sub, &mut member, Airplane::Fighter));
                assert_eq!((member.state, member.target), (groups::UNIT_IDLE, None));
                let goal = world.unit(plane).unwrap().goal;
                assert_eq!(matches!(goal.target, Target::Location { x: 9, y: 9, .. }), sent);
                assert!(!free(world.unit(plane).unwrap(), &sub), "nothing more to do");
            }
        });
    }

    /// 00406bf9: an idle Bomber with nothing listed goes at its task's target while its player is
    /// at war with the target's, and to the location otherwise, and stays in 0 either way; an
    /// enemy listed, a building as much as any, sends it to 800.
    #[test]
    fn an_idle_bomber_goes_at_the_tasks_target() {
        with_airfield(|world| {
            world.stats_mut(1, PLANE).unit_kind = KIND_BOMBER;
            let (plane, _) = land_one(world);
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let index = world.index_of(plane).unwrap();
            let mut step = step(AIR, 50_000);
            for war in [true, false] {
                world.set_war(1, 2, war);
                world.clear_goals(index);
                let mut sub = group(plane);
                sub.target = Some(enemy);
                let mut member = sub.members[0];
                let unit = *world.unit(plane).unwrap();
                assert_eq!(airplane(world, &unit), Some(Airplane::Bomber));
                assert!(update(world, &mut step, &mut sub, &mut member, Airplane::Bomber));
                assert_eq!(member.state, groups::UNIT_IDLE, "still 0");
                assert_eq!(member.target, war.then_some(enemy));
                let goal = world.unit(plane).unwrap().goal.target;
                let attacks = matches!(goal, Target::Unit { id, .. } if id == enemy);
                assert_eq!(attacks, war, "{goal:?}");
            }
            let mut sub = group(plane);
            (sub.enemies[0], sub.enemy_count) = (enemy, 1);
            let mut member = sub.members[0];
            assert!(update(world, &mut step, &mut sub, &mut member, Airplane::Bomber));
            assert_eq!(member.state, groups::UNIT_LOOK);
            assert!(
                !update(world, &mut step, &mut sub, &mut member, Airplane::Bomber),
                "the base's"
            );
        });
    }

    /// 00406b25: a Bomber keeps a living target within ten tiles of it, at ten exactly too; a
    /// fighter never does. A carrier and a transport look for none (00651420).
    #[test]
    fn a_bomber_finishes_its_run_on_a_near_target() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (1.5, 6.5));
            let enemy = world.spawn(2, 2, 11.5, 6.5, Some(10)).unwrap();
            let unit = *world.unit(plane).unwrap();
            assert!(!committed(world, &unit, Some(enemy)), "a fighter");
            world.stats_mut(1, PLANE).unit_kind = KIND_BOMBER;
            assert!(committed(world, &unit, Some(enemy)), "ten tiles");
            assert!(!committed(world, &unit, None));
            let nearer = Unit { x: 1.4, ..unit };
            assert!(!committed(world, &nearer, Some(enemy)), "farther");
            let index = world.index_of(enemy).unwrap();
            world.unit_mut(index).hit_points = 0;
            assert!(!committed(world, &unit, Some(enemy)), "dead");
            assert!(looks(world, &unit));
            let stats = world.stats_mut(1, PLANE);
            (stats.unit_class, stats.unit_kind) = (4, KIND_CARRIER);
            assert!(!looks(world, &unit), "an aircraft carrier");
            world.stats_mut(1, PLANE).unit_class = crate::transport::KINDS[0];
            assert!(!looks(world, &unit), "a transport");
        });
    }
}
