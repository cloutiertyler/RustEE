//! How a sub-group gives one of its units an order (`EECPAttackSubGroup::OrderUnit`, slot 57,
//! 0045cbea; the air's own 00442ad8 pushes the same way; read in the disassembly).
//!
//! The goal goes on the front of the unit's goal queue (`PushUnitGoal` 005f05bd) and the unit
//! enters the action given (`SetAction` 005efcf0). Nothing empties the queue first, unlike a
//! person's order (`IssueMoveGoals_005db641`, `ClearGoalQueue` 005e9664), so:
//!
//! - without the flag to keep, only the goal at the head is replaced, with the auto waypoints
//!   that lead to it. The goals behind it stay, and the unit takes them up when the new one is
//!   done;
//! - with it, the head waits behind the new goal. Only the firing spot of an attack is given so
//!   (00459dc6): the unit walks to the spot first, and then attacks.
//!
//! The last rush gives its citizens their goals by the same push (0047562c, at 004757bc and
//! 0047586f).

use crate::behavior::{Goal, Point, Target, action};
use crate::world::World;

/// Puts `goal` on the front of the scripted unit at `index`'s queue, over the goal there or,
/// with `keep`, before it, and enters the action `first`.
pub(super) fn push(world: &mut World<'_>, index: u32, (goal, first): (Goal, u16), keep: bool) {
    assert!(goal.is_some(), "a goal to give");
    assert!(world.units()[crate::map::index(index)].action != 0, "a scripted unit");
    world.push_goal(index, goal, keep);
    world.enter(index, first);
}

/// Sends `player`'s unit `id` to `point` of `tile`, where it may not stop to fight, with action
/// 8000; `keep` as [`push`] has it. A unit that takes no orders (dead, frozen or off the map) is
/// left alone, and one no script drives takes the plain order **[port]**.
/// Whether the unit took it: 0045cbea counts an order with the think's (`+0x2c`) only then.
pub(super) fn walk(
    world: &mut World<'_>,
    (player, id): (u8, u32),
    (tile, point): ((u16, u16), Point),
    keep: bool,
) -> bool {
    let side = world.map().side();
    assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "a tile of the map");
    let Some(index) = world.owned_unfrozen(player, id) else { return false };
    if world.units()[crate::map::index(index)].action == 0 {
        world.order_move_to(player, id, (tile, point), keep);
        return true;
    }
    let facing = crate::behavior::Facing::NONE;
    let target = Target::Location { x: tile.0, y: tile.1, point, facing };
    let goal = Goal { target, player: true, attempts: 0 };
    push(world, index, (goal, action::PREPARE_TO_MOVE), keep);
    assert!(!facing.engage, "it walks past its enemies");
    true
}

/// Sends `player`'s unit `id` at `target`: the attack goal over its head, with action 2016 or,
/// for a class that converts, 2004.
/// Whether the unit took it, as [`walk`] says.
pub(super) fn attack(world: &mut World<'_>, (player, id): (u8, u32), target: u32) -> bool {
    assert!(id != target, "nobody attacks itself");
    let Some(index) = world.owned_unfrozen(player, id) else { return false };
    if world.units()[crate::map::index(index)].action == 0 {
        world.order_attack(player, id, target);
        return true;
    }
    let Some(aimed) = world.unit(target).copied().filter(|t| t.alive) else { return true };
    let target = Target::Unit { id: target, tile: world.attack_tile(&aimed) };
    let first = world.attack_start(index);
    push(world, index, (Goal { target, player: true, attempts: 0 }, first), false);
    assert_eq!(world.units()[crate::map::index(index)].id, id, "the unit ordered");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// A frozen unit takes no order of a computer player's sub-group (0045cbea reads `+0x33b`),
    /// but its player's own Stop sends it to Idle and his move gives it a goal, and it stays
    /// frozen (004bf2d7 reads no such flag).
    #[test]
    fn a_computers_order_passes_over_the_frozen_and_a_players_does_not() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let caster = world.spawn(1, 1, 18.5, 20.5, None).unwrap();
        let enemy = world.spawn(2, 1, 24.5, 20.5, None).unwrap();
        let index = world.index_of(caster).unwrap();
        world.unit_mut(index).action = action::IDLE;
        walk(&mut world, (1, caster), ((16, 22), Point::Centre), false);
        world.unit_mut(index).frozen = true;
        let before = world.unit(caster).unwrap().goal;
        assert!(before.is_some(), "on its way when it was frozen");
        walk(&mut world, (1, caster), ((20, 20), Point::Centre), false);
        attack(&mut world, (1, caster), enemy);
        assert!(world.unit(caster).unwrap().goal == before, "neither order is taken");
        world.order_stop(1, caster);
        let stopped = *world.unit(caster).unwrap();
        assert!(!stopped.goal.is_some(), "the player's Stop drops the goal");
        assert_eq!(stopped.action, action::IDLE, "idle");
        assert!(stopped.frozen, "and frozen still");
        world.order_move(1, caster, (16, 22));
        let sent = *world.unit(caster).unwrap();
        assert!(sent.goal.is_some() && sent.frozen, "the player's move waits for the thaw");
    }

    /// The queue of a unit given an attack with a firing spot and then sent elsewhere: the spot
    /// heads it with the attack behind; the later walk replaces the spot alone; and a second
    /// attack replaces that walk, the first attack still waiting.
    #[test]
    fn an_order_replaces_the_head_and_a_firing_spot_goes_before_the_attack() {
        let mut fixture = Fixture::sized(20);
        fixture.players = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 18.5, 20.5, None).unwrap();
        let first = world.spawn(2, 1, 24.5, 20.5, None).unwrap();
        let second = world.spawn(2, 1, 24.5, 24.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        world.unit_mut(index).action = action::IDLE;
        let head = |world: &World<'_>| world.unit(fighter).unwrap().goal.target;
        let waiting = |world: &World<'_>| {
            let unit = world.unit(fighter).unwrap();
            assert_eq!(unit.queued.len(), 1, "one goal waits: {:?}", unit.goal);
            world.goals_queued(unit)[0].target
        };
        attack(&mut world, (1, fighter), first);
        assert!(matches!(head(&world), Target::Unit { id, .. } if id == first), "the attack");
        walk(&mut world, (1, fighter), ((20, 20), Point::Centre), true);
        assert!(matches!(head(&world), Target::Location { x: 20, y: 20, .. }), "the spot first");
        assert!(matches!(waiting(&world), Target::Unit { id, .. } if id == first), "then it");
        walk(&mut world, (1, fighter), ((16, 22), Point::Centre), false);
        assert!(matches!(head(&world), Target::Location { x: 16, y: 22, .. }), "sent elsewhere");
        assert!(matches!(waiting(&world), Target::Unit { id, .. } if id == first), "still there");
        attack(&mut world, (1, fighter), second);
        assert!(matches!(head(&world), Target::Unit { id, .. } if id == second), "another");
        assert!(matches!(waiting(&world), Target::Unit { id, .. } if id == first), "and the old");
    }
}
