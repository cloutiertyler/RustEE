//! Object kind 5's casts (`OrderObjectToObject_005b1f5b`, orders 7 on; `notes/triggers.md`
//! 4.1), read from the code at 005b26a0..005b276d.
//!
//! The movers are dealt to the targets in turn (mover `i` to target `i mod n`). For each target
//! standing on the map (its tile not the unset −10000), owner by owner (players 0 to 15), the
//! owner's movers dealt to it make a new active group (`EEActiveGroup::EEActiveGroup` 005db37c,
//! with its own short line, `crate::formation_objects`), as every order of the effect makes
//! them. Then, for the casts, the power is the `dbcalamity` record at `order − 6`; only a class
//! cast on a unit (slot 5 answering 3, `EEUnitCalamityClass`) is cast. Each group member that
//! the class's slot 19 lets cast on the target (`World::unit_power_fits`) takes the cast goal
//! of the first tech it may cast among the owner's techs granting the power that the owner may
//! research now (`CollectAllEpochTechIds_005bbad8`, node slot 1; `UnitMayCast_005befcb`):
//! `EEUGCastCalamity(member, target, −10000, −10000, tech, 1)`, its queue advanced, the goal
//! pushed over what came up (`World::advance_and_push`), PrepareToMove (8000) entered. No group goal is dispatched. The port's goal names
//! the power rather than the tech (`behavior::Target::Cast`), so any such tech will do.
//!
//! The goal's tile stays (−10000, −10000): its constructor keeps it as given (0060e2ff) and
//! nothing writes it after. So the member walks into reach of the target and faces it, and there
//! CalamityTargetStillValid (0060e793) asks `CanCast` (004a8952) of that tile, which is on no
//! map, and the script goes Idle: the order never casts. A player's cast names the target's tile
//! and does.

use crate::behavior::{Goal, Target, action};
use crate::world::World;

/// The group `group` casts power `power` (a `dbcalamity` position) on the unit at
/// `target_index`, each member that may (the module's notes).
pub(super) fn cast_on(world: &mut World<'_>, group: &[u32], target_index: u32, power: u32) {
    let Ok(power) = u8::try_from(power) else { return };
    let Some(class) = world.calamity_class(power).copied() else { return };
    if class.kind == 0 || !class.on_unit() {
        return;
    }
    let mut ordered = 0usize;
    for &index in group {
        let (unit, target) = (
            world.units()[crate::map::index(index)],
            world.units()[crate::map::index(target_index)],
        );
        // The group holds the members with hit points; an unscripted one keeps no goal
        // **[port]**.
        if unit.hit_points < 1
            || unit.action == 0
            || !world.unit_power_fits(&class, unit.id, &target)
        {
            continue;
        }
        let granting = world.techs().iter().any(|tech| {
            tech.calamity == i32::from(power)
                && world.available(unit.owner, tech)
                && tech.produced_by(unit.class)
        });
        if !granting {
            continue;
        }
        let (x, y) = crate::behavior::casts::NO_TILE;
        let goal = Goal {
            target: Target::Cast { target: target.id, x, y, power },
            player: true,
            attempts: 0,
        };
        world.advance_and_push(index, goal);
        world.enter(index, action::PREPARE_TO_MOVE);
        ordered += 1;
    }
    assert!(ordered <= group.len(), "only members are ordered");
    assert!(class.on_unit(), "a unit power");
}
