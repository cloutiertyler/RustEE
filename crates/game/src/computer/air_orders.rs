//! How an air sub-group orders its airplanes (`EECPASGAir`, vtable 00826610), read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`
//! (`notes/computer_players.md` 5.2.28).
//!
//! An airplane at rest is inside its Airport, off the map. The base's orders refuse a unit off
//! the map (0045cbea), but the air's `OrderUnit` (00442ad8) takes one that has a holder
//! (`+0x1d8`): the goal goes into its queue, and the Airport launches it on that goal
//! (`crate::behavior::launches`, AirplaneAvailableForLaunch). So a group sends its airplanes
//! out of their Airports by giving them somewhere to go:
//!
//! - **MoveToLocation** (slot 63, 00443271): every available member from the back. Off the map,
//!   an airplane (unit class 3) takes the action 8000 (`SetAction` alone) and then the goal; on
//!   the map one taking off,
//!   taxiing, descending or braking (1000, 1002, 1003, 1012 to 1015) is passed over, an airplane
//!   on the ground takes the goal with Takeoff (1000), and anything else with PrepareToMove
//!   (8000). The goal's point is the tile's corner, with no half tile added, at height 0, and a
//!   task that is active outside mode 3 forbids it to stop and fight on the way (goal `+0x30`).
//! - **OrderUnitToPoint** (slot 64, 0044355f): the same for one airplane, at the tile's middle.
//! - **OrderUnitAttack** (slot 7, 004423a0): a target inside something is replaced by its
//!   holder. Off the map, the action 2016 and the attack goal; on the map the same actions are
//!   passed over
//!   unless the airplane stands on the ground, and so is one whose class flies by the clock
//!   (stats `+0x130`) with none left (`+0x28c`). Unit kinds 12 and 23 take a location goal at
//!   the target's tile instead of an attack.
//! - Neither counts among the think's orders, as the base's do: 00442ad8 has no counter.
//! - **Slot 124** (00442b2b): with the task inactive every target is let go, and with no request
//!   held an airplane out has its flight time ended, which sends it home.
//! - **EnterState1002** (00442c2a): the available members' flight times are ended too, or their
//!   Airports' goal queues emptied, and their own.
//! - **Disband** (slot 26, 0044265a), whenever the group removes the sub-group: each member's goal
//!   queue is emptied, and all four of its Airport's (or its holder's). The flight times are left.
//! - **Slot 102** (00443952), run whenever the sub-group's members change (slot 96): two ranges
//!   and then a fraction for each Bomber against families 36 and 32, and each other airplane
//!   but a transport against family 20, that its ammunition hurts. They pick entries for a list on the member
//!   (`+0x14`) that nothing reads, so only the draws are made.
//!
//! The member's mark `+0x81`, which these set, is never read.

use super::groups::{MEMBERS_MAX, Member, SubGroup};
use crate::behavior::aircraft::flight;
use crate::behavior::{Facing, Goal, Point, Target, action};
use crate::transport::Ferry;
use crate::world::World;

/// The airplanes' unit class (`class+0x4b4`).
const AIRPLANE: i32 = 3;
/// The actions an airplane finishes before it takes another order.
const BUSY: [u16; 7] = [
    flight::TAKEOFF,
    flight::TAXI,
    flight::CONTINUE_TO_TAXI,
    flight::DESCEND,
    flight::CONTINUE_TO_DESCEND,
    flight::BRAKE,
    flight::CONTINUE_TO_BRAKE,
];
/// The unit kinds (`+0x4cc`) sent to their target's tile rather than at it.
const SENT_TO_TILE: [i32; 2] = [12, 23];
/// The unit kind of the Bombers (`EECPASGUAirBomber`; every other airplane's record is an
/// `EECPASGUAirFighter`, 00455395).
const KIND_BOMBER: i32 = 14;
/// The families slot 102 weighs a Bomber's ammunition against, and any other airplane's
/// (`DAT_008d200c`'s rows `+0x90`, `+0x80` and `+0x50`).
const BOMBER_FAMILIES: [i32; 2] = [36, 32];
const FIGHTER_FAMILY: i32 = 20;
const _: () = assert!(BUSY.len() == 7 && BUSY[0] == 1000, "seven flight actions");
const _: () = assert!(SENT_TO_TILE[0] != KIND_BOMBER && SENT_TO_TILE[1] != KIND_BOMBER);

/// `player`'s member that is available: not standing by and with hit points (`IsUnavailable`
/// 004447a1). Returns its index.
fn available(world: &World<'_>, player: u8, member: &Member) -> Option<u32> {
    assert!(player != 0, "the world has no groups");
    if member.standby {
        return None;
    }
    let index = world.index_of(member.id)?;
    let unit = &world.units()[crate::map::index(index)];
    let ours = unit.alive && unit.owner == player && unit.hit_points > 0;
    assert!(unit.id == member.id, "the member's own unit");
    ours.then_some(index)
}

/// Whether the unit at `index` takes a goal (`OrderUnit` 00442ad8): not frozen, and on the map
/// or inside something.
fn takes_goals(world: &World<'_>, index: u32) -> bool {
    let unit = &world.units()[crate::map::index(index)];
    assert!(unit.alive, "a member lives");
    assert!(unit.hit_points > 0, "an available member");
    !unit.frozen && (!unit.held || matches!(unit.ferry, Ferry::Carried { .. }))
}

/// `player`'s member that can take an air order: available, and one that takes a goal.
fn orderable(world: &World<'_>, player: u8, member: &Member) -> Option<u32> {
    let index = available(world, player, member)?;
    assert!(player != 0, "the world has no groups");
    takes_goals(world, index).then_some(index)
}

/// Whether the unit at `index` is an airplane off the map.
fn inside(world: &World<'_>, index: u32) -> bool {
    let unit = &world.units()[crate::map::index(index)];
    let inside = unit.held && world.class_of(unit).unit_class == AIRPLANE;
    assert!(!inside || unit.held, "off the map");
    assert!(!inside || unit.alive, "a member lives");
    inside
}

/// Gives the unit at `index` `goal` over the one at the head of its queue (`PushUnitGoal`
/// 005f05bd in 00442ad8, then `SetAction`; [`super::order_unit`]). On the
/// map it takes off from the ground, or prepares to move. Inside its Airport it only changes its
/// action, to PrepareToMove or, for an attack, 2016 (00443271, 0044355f, 004423a0): no longer
/// Idle, it keeps its place in the takeoff queue when the Airport's goals are cleared
/// (`ClearQueuedAirplanes_00542bc2`). The waypoints its entry lays are Takeoff's to lay again.
///
/// An airplane off the map changes its action before `OrderUnit` looks at it, so one that a Time
/// Warp holds, frozen and inside nothing, keeps the new action though the goal is refused
/// (`SetAction` at 004433d9, 00443648 and 00442463, before slot 57's call): put back, it flies
/// straight on where it circled.
fn give(world: &mut World<'_>, index: u32, goal: Goal) {
    let inside = inside(world, index);
    let id = world.units()[crate::map::index(index)].id;
    if !takes_goals(world, index) {
        if inside {
            let attacks = matches!(goal.target, Target::Unit { .. });
            let taken =
                if attacks { action::INITIAL_ATTACK_STATE } else { action::PREPARE_TO_MOVE };
            world.unit_mut(index).action = taken;
        }
        return;
    }
    world.push_goal(index, goal, false);
    if inside {
        let attacks = matches!(goal.target, Target::Unit { .. });
        let taken = if attacks { action::INITIAL_ATTACK_STATE } else { action::PREPARE_TO_MOVE };
        world.unit_mut(index).action = taken;
        if attacks {
            world.raise_to_cruise(index);
        }
        return;
    }
    let unit = world.units()[crate::map::index(index)];
    let airplane = world.class_of(&unit).unit_class == AIRPLANE;
    let entered = if airplane && world.on_the_ground(index) {
        flight::TAKEOFF
    } else {
        action::PREPARE_TO_MOVE
    };
    world.enter(index, entered);
    assert_eq!(world.units()[crate::map::index(index)].id, id, "the unit's own slot");
}

/// A goal at the corner of `tile`, at height 0; with `engage` it may stop to fight.
fn corner(tile: (u16, u16), engage: bool) -> Goal {
    let point = Point::exact(f32::from(tile.0), f32::from(tile.1), 0.0);
    let facing = Facing::NONE.with_engage(engage);
    let target = Target::Location { x: tile.0, y: tile.1, point, facing };
    assert_eq!(point.at(tile), (f32::from(tile.0), f32::from(tile.1)), "the corner");
    assert_eq!(facing.engage, engage, "its byte");
    Goal { target, player: true, attempts: 0 }
}

/// A goal at the middle of `tile`, at height 0, that may not stop to fight.
fn middle(tile: (u16, u16)) -> Goal {
    let mut goal = corner(tile, false);
    let middle = Point::exact(f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5, 0.0);
    if let Target::Location { point, .. } = &mut goal.target {
        *point = middle;
    }
    assert!(goal.is_some(), "somewhere to go");
    assert_eq!(middle.at(tile).0, f32::from(tile.0) + 0.5, "the middle");
    goal
}

/// Slot 63 (`MoveToLocation` 00443271): sends `player`'s members to `tile`.
pub(super) fn send(world: &mut World<'_>, player: u8, sub: &SubGroup, tile: (u16, u16)) {
    let side = world.map().side();
    assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "a tile of the map");
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    let engage = !(sub.active && sub.mode != 3);
    for member in sub.members.iter().rev() {
        let Some(index) = available(world, player, member) else { continue };
        let unit = world.units()[crate::map::index(index)];
        if unit.action == 0 {
            // A unit no script drives takes the plain order **[port]**.
            world.order_move(player, member.id, tile);
        } else if inside(world, index) || !BUSY.contains(&unit.action) {
            give(world, index, corner(tile, engage));
        }
    }
}

/// Slot 64 (`OrderUnitToPoint` 0044355f) as `AddUnit` (0045973a) calls it for an airplane that
/// joins from inside its Airport: one member sent to the middle of `tile`, forbidden to stop.
pub(super) fn send_one(world: &mut World<'_>, player: u8, member: &Member, tile: (u16, u16)) {
    let side = world.map().side();
    assert!(u32::from(tile.0) < side && u32::from(tile.1) < side, "a tile of the map");
    assert!(member.id != 0, "a member");
    let Some(index) = available(world, player, member) else { return };
    let action = world.units()[crate::map::index(index)].action;
    if action == 0 || (!inside(world, index) && BUSY.contains(&action)) {
        return;
    }
    give(world, index, middle(tile));
}

/// Slot 71's walk (`EnterState6007` 0045df96, which the air keeps) through the air's own slot 57
/// (00442ad8): the member goes to the middle of `tile` and may not stop to fight, its action
/// PrepareToMove whatever it was doing, inside its Airport too. Whether it took the goal.
pub(super) fn march(world: &mut World<'_>, player: u8, member: &Member, tile: (u16, u16)) -> bool {
    assert!(u32::from(tile.0) < world.map().side(), "a tile of the map");
    assert!(u32::from(tile.1) < world.map().side(), "a tile of the map");
    let Some(index) = orderable(world, player, member) else { return false };
    if world.units()[crate::map::index(index)].action == 0 {
        world.order_move(player, member.id, tile);
        return true;
    }
    let goal = middle(tile);
    if inside(world, index) {
        give(world, index, goal);
    } else {
        super::order_unit::push(world, index, (goal, action::PREPARE_TO_MOVE), false);
    }
    true
}

/// Slot 7 (`OrderUnitAttack` 004423a0), `target` already its holder when it is inside one.
pub(super) fn attack(world: &mut World<'_>, player: u8, member: &Member, target: u32) {
    assert!(member.target == Some(target), "the target recorded first");
    assert!(target != member.id, "nobody attacks itself");
    let Some(index) = available(world, player, member) else { return };
    let Some(aimed) = world.unit(target).copied() else { return };
    let unit = world.units()[crate::map::index(index)];
    if unit.action == 0 {
        world.order_attack(player, member.id, target);
        return;
    }
    // The object's tile (`+0x1c`, `+0x20`), a building's footprint's low corner.
    let (x, y) = world.anchor(&aimed);
    let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
    let mut goal = Goal { target: Target::Unit { id: target, tile }, player: true, attempts: 0 };
    if !inside(world, index) {
        let class = *world.class_of(&unit);
        let spent = class.flight_milliseconds != 0 && unit.flight_milliseconds == 0;
        if (BUSY.contains(&unit.action) || spent) && !world.on_the_ground(index) {
            return;
        }
        if SENT_TO_TILE.contains(&class.unit_kind) {
            goal = corner(tile, true);
        }
    }
    give(world, index, goal);
}

/// Slot 124 past its request (00442b2b): the members' flight times ended when the sub-group
/// held no request and its task is inactive, which its caller has tested.
pub(super) fn ground(world: &mut World<'_>, sub: &SubGroup) {
    assert!(!sub.active, "an inactive task");
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    for member in sub.members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        if !world.units()[crate::map::index(index)].held {
            world.unit_mut(index).flight_milliseconds = 0;
        }
    }
}

/// EnterState1002 (slot 88, 00442c2a), run as the state is entered: over `player`'s available
/// members, from the back, the flight time ended, or the holder's goals emptied, and their own
/// goals. The air transports' own (00445363) is `transport_group`'s.
pub(super) fn send_home(world: &mut World<'_>, player: u8, sub: &SubGroup) {
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    assert!(player != 0, "the world has no groups");
    let members = &sub.members[..];
    for member in members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        let unit = world.units()[crate::map::index(index)];
        if member.standby || unit.hit_points == 0 || unit.owner != player {
            continue;
        }
        match unit.ferry {
            Ferry::Carried { transport } => {
                if let Some(holder) = world.index_of(transport) {
                    world.clear_goals(holder);
                }
            }
            _ => world.unit_mut(index).flight_milliseconds = 0,
        }
        world.clear_goals(index);
    }
    assert!(sub.state == super::groups::DISBAND, "as it disbands");
}

/// `Disband` (slot 26, 0044265a) before the base's, run as the group removes the sub-group,
/// whatever its state: the goals of every member, from the back, and of its Airport or holder. It
/// leaves the flight times: only a sub-group that entered 1002 has ended them ([`send_home`]), and
/// one removed because it was empty may have been joined since.
pub(super) fn disband(world: &mut World<'_>, sub: &SubGroup) {
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    for member in sub.members.iter().rev() {
        let Some(index) = world.index_of(member.id) else { continue };
        world.clear_goals(index);
        let unit = world.units()[crate::map::index(index)];
        let holder = match unit.ferry {
            Ferry::Carried { transport } => Some(transport),
            _ => None,
        };
        let Some(home) = unit.airport.or(holder).and_then(|id| world.index_of(id)) else {
            continue;
        };
        for kind in (0..3).rev() {
            world.replace_sorties(home, kind, Goal::default());
        }
        world.clear_goals(home);
    }
    assert!(sub.occupied(), "one still there");
}

/// Slot 102 (00443952): the draws made as the sub-group's members change.
pub(super) fn refresh(world: &mut World<'_>, sub: &SubGroup) {
    assert!(sub.members.len() <= MEMBERS_MAX, "a bounded sub-group");
    let before = world.random_state();
    let _ = world.random_range(0.15, 0.4);
    let _ = world.random_range(0.35, 0.7);
    for _ in 0..entries(world, sub.members.iter().map(|m| m.id)) {
        let _ = world.random_quotient();
    }
    assert_ne!(world.random_state(), before, "drawn");
}

/// How many draws slot 102 (00443952) makes with `members`: its two ranges and one an entry.
pub(super) fn draws(world: &World<'_>, members: impl Iterator<Item = u32>) -> u32 {
    let entries = entries(world, members);
    let draws = 2 + entries;
    assert!(draws >= 2, "the ranges whoever the members are");
    assert!(draws > entries, "no count so long");
    draws
}

/// How many entries slot 102 lists for `members`, a fraction drawn for each.
fn entries(world: &World<'_>, members: impl Iterator<Item = u32>) -> u32 {
    let mut entries = 0u32;
    for id in members {
        let Some(unit) = world.unit(id).copied() else { continue };
        let class = *world.class_of(&unit);
        assert!(unit.id == id, "found by its id");
        // Only the Bombers' records (kind 1) and the fighters' (3) are listed (00443a9c): a
        // transport's, a helicopter's and a casting cyber's are neither (`FUN_00455331`).
        let Some(airplane) = super::air_members::airplane(world, &unit) else { continue };
        let hurts = |family: &i32| {
            let none = crate::combat::Handicap::None;
            world.rules.combat.family_fraction(*family, class.ammo_type, none) > 0.0
        };
        entries += if airplane == super::air_members::Airplane::Bomber {
            BOMBER_FAMILIES.iter().map(|f| u32::from(hurts(f))).sum::<u32>()
        } else {
            u32::from(hurts(&FIGHTER_FAMILY))
        };
    }
    assert!(BOMBER_FAMILIES.len() == 2, "two entries at most each");
    entries
}

#[cfg(test)]
mod tests {
    use crate::computer::groups::Head;
    extern crate std;
    use super::*;
    use crate::behavior::aircraft::tests::{land_one, spawn_circling, until, with_airfield};

    /// A computer plays `player`: its airplanes keep their own goals when their Airport launches
    /// them, where a person's take the Airport's commands (`crate::behavior::launch_copies`).
    fn seat(world: &mut World<'_>, player: u8) {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
        let roster =
            Roster { citizen: 2, town_center: 4, house: None, barracks: None, soldiers: [None; 4] };
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let computers = Computers::new(world, 1 << player, &attributes, roster, Difficulty::Medium);
        let computer = computers.computer(world, player);
        world.computer_state.players[usize::from(player)] = Some(computer);
        assert!(world.is_computer(player), "a computer's airplanes");
    }

    fn group(ids: &[u32]) -> SubGroup {
        let mut sub = SubGroup::from(Head { active: true, kind: 1, mode: 2, ..Head::EMPTY });
        for id in ids {
            sub.members.push(Member { id: *id, ..Member::default() });
        }
        sub
    }

    /// Slot 102 (00443952) lists only the members whose record is a Bomber's or a fighter's
    /// (`FUN_00455331`'s kinds 1 and 3), so a member of another record, here an Airport, makes
    /// no draw beyond the two ranges, whatever its ammunition hurts.
    #[test]
    fn only_airplanes_draw_for_their_families() {
        with_airfield(|world| {
            let (_plane, airport) = land_one(world);
            let before = world.random;
            refresh(world, &group(&[airport]));
            let after = world.random_state();
            world.random = before;
            let _ = world.random_range(0.15, 0.4);
            let _ = world.random_range(0.35, 0.7);
            assert_eq!(world.random_state(), after, "the Airport is no airplane");
        });
    }

    /// 004426cc, by slot 124 (00442b2b) at state 0's entry: an air sub-group waits with nobody
    /// while its request has an open slot, then takes the request's airplanes in, sending
    /// nobody home, and its scan reaches two and a half times the farthest sight of them,
    /// truncated, when that is past 13 tiles.
    #[test]
    fn an_air_request_joins_at_state_0() {
        use crate::computer::groups::{self, GATHER, IDLE};
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            let class = world.units()[crate::map::index(index)].class;
            world.unit_mut(index).flight_milliseconds = 9_000;
            let mut step = groups::tests::step(crate::computer::intelligence::AIR, 1000);
            for (sight, farther) in [(5.0f32, 0u8), (5.5, 0), (7.0, 4), (12.0, 17)] {
                world.stats_mut(1, class).line_of_sight = sight;
                let mut sub = SubGroup::asking(Head::EMPTY, &[plane], &[]);
                (sub.active, sub.kind, sub.mode) = (true, 2, 2);
                sub.state = GATHER;
                let drawn = world.random_state();
                groups::enter(world, &mut step, &mut sub, IDLE);
                assert_ne!(world.random_state(), drawn, "its personality and slot 102's draws");
                assert_eq!(
                    (sub.count(), sub.requested, sub.held_count()),
                    (1, false, 0),
                    "taken in"
                );
                assert_eq!(sub.members[0].id, plane, "the airplane asked for");
                assert_eq!(sub.farther, farther, "a sight of {sight}");
                let flies = world.unit(plane).unwrap().flight_milliseconds;
                assert_eq!(flies, 9_000, "nobody is sent home");
            }
        });
    }

    /// An airplane that a Time Warp holds off the map, frozen and inside nothing, takes no goal
    /// from its sub-group (00442ad8), but its action has changed by then (`SetAction` before
    /// slot 57's call in 00443271, 0044355f and 004423a0). One frozen on the map changes nothing.
    #[test]
    fn an_airplane_off_the_map_changes_its_action_though_it_takes_no_goal() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let enemy = spawn_circling(world, (4.5, 6.5));
            let index = world.index_of(plane).unwrap();
            let owner = world.unit(plane).unwrap().owner;
            let member = Member { id: plane, target: Some(enemy), ..Member::default() };
            for (held, moved, attacked) in [
                (false, flight::CIRCLE, flight::CIRCLE),
                (true, action::PREPARE_TO_MOVE, action::INITIAL_ATTACK_STATE),
            ] {
                let unit = world.unit_mut(index);
                (unit.frozen, unit.held, unit.goal) = (true, held, Goal::default());
                unit.action = flight::CIRCLE;
                send(world, owner, &group(&[plane]), (9, 9));
                assert_eq!(world.unit(plane).unwrap().action, moved, "slot 63, held {held}");
                world.unit_mut(index).action = flight::CIRCLE;
                send_one(world, owner, &member, (9, 9));
                assert_eq!(world.unit(plane).unwrap().action, moved, "slot 64, held {held}");
                world.unit_mut(index).action = flight::CIRCLE;
                attack(world, owner, &member, enemy);
                assert_eq!(world.unit(plane).unwrap().action, attacked, "slot 7, held {held}");
                assert!(!world.unit(plane).unwrap().goal.is_some(), "no goal, held {held}");
            }
        });
    }

    /// A landed airplane sent by its sub-group (00443271, 00442ad8's exception for a unit with
    /// a holder) takes the tile's corner as its goal and its Airport launches it there. The
    /// base's orders refuse it, so a computer player's airplanes never left their Airports.
    #[test]
    fn a_sub_group_sends_its_airplanes_out_of_their_airport() {
        with_airfield(|world| {
            let (plane, _airport) = land_one(world);
            let owner = world.unit(plane).unwrap().owner;
            seat(world, owner);
            let sub = group(&[plane]);
            send(world, owner, &sub, (9, 9));
            let unit = *world.unit(plane).unwrap();
            let point = Point::exact(9.0, 9.0, 0.0);
            assert!(unit.held, "its Airport launches it");
            assert!(
                matches!(unit.goal.target, Target::Location { x: 9, y: 9, point: p, facing }
                    if p == point && !facing.engage),
                "the corner, with no fight on the way: {:?}",
                unit.goal
            );
            assert!(until(world, 400, |w| !w.unit(plane).unwrap().held), "launched");
            let out = *world.unit(plane).unwrap();
            assert!(matches!(out.goal.target, Target::Location { x: 9, y: 9, .. }), "on its way");
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).action = flight::CIRCLE;
            let member = Member { id: plane, ..Member::default() };
            send_one(world, owner, &member, (7, 8));
            let goal = world.unit(plane).unwrap().goal;
            let middle = Point::exact(7.5, 8.5, 0.0);
            assert!(
                matches!(goal.target, Target::Location { x: 7, y: 8, point: p, .. } if p == middle),
                "one that joins goes to the middle: {goal:?}"
            );
        });
    }

    /// Inside its Airport an airplane ordered to a tile takes action 8000 with the goal
    /// (00443271), and one ordered to attack 2016 (004423a0), so neither is Idle any more and
    /// both keep their place in the takeoff queue when the Airport's goals are cleared
    /// (`ClearQueuedAirplanes_00542bc2`). Marching on the sub-group's point (slot 71, 0045df96,
    /// through 00442ad8) sends it too.
    #[test]
    fn an_order_inside_the_airport_changes_the_action() {
        with_airfield(|world| {
            let (plane, airport) = land_one(world);
            let index = world.index_of(plane).unwrap();
            let owner = world.unit(plane).unwrap().owner;
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let sub = group(&[plane]);
            let host = world.index_of(airport).unwrap();
            assert!(world.request(index, host, crate::behavior::airports::traffic::TAKEOFF));
            send(world, owner, &sub, (9, 9));
            assert_eq!(world.unit(plane).unwrap().action, action::PREPARE_TO_MOVE);
            assert!(!world.clear_queued_airplanes(host, None), "it waits on");
            let member = Member { id: plane, target: Some(enemy), ..Member::default() };
            attack(world, owner, &member, enemy);
            let unit = *world.unit(plane).unwrap();
            assert_eq!(unit.action, action::INITIAL_ATTACK_STATE);
            assert!(unit.attitude.altitude >= world.class_of(&unit).flight.height, "raised");
            assert!(unit.held, "still inside");
            assert!(march(world, owner, &member, (8, 9)), "sent");
            let unit = *world.unit(plane).unwrap();
            let middle = Point::exact(8.5, 9.5, 0.0);
            assert!(matches!(unit.goal.target, Target::Location { point, .. } if point == middle));
            assert_eq!((unit.action, unit.held), (action::PREPARE_TO_MOVE, true));
            world.unit_mut(index).action = action::IDLE;
            assert!(world.clear_queued_airplanes(host, None), "an idle one is let go");
        });
    }

    /// The order to attack (004423a0): an airplane circling takes the attack with
    /// PrepareToMove, one taxiing is passed over, and so is one whose flight time is spent.
    #[test]
    fn an_attack_passes_over_a_busy_or_spent_airplane() {
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let enemy = world.spawn(2, 2, 8.5, 6.5, Some(10)).unwrap();
            let index = world.index_of(plane).unwrap();
            let owner = world.unit(plane).unwrap().owner;
            let member = Member { id: plane, target: Some(enemy), ..Member::default() };
            (world.unit_mut(index).speed, world.unit_mut(index).z) = (0.3, 5.0);
            let before = world.unit(plane).unwrap().goal;
            world.unit_mut(index).action = flight::TAXI;
            attack(world, owner, &member, enemy);
            assert_eq!(world.unit(plane).unwrap().goal, before, "taxiing");
            world.unit_mut(index).action = flight::CIRCLE;
            let left = world.unit(plane).unwrap().flight_milliseconds;
            world.unit_mut(index).flight_milliseconds = 0;
            attack(world, owner, &member, enemy);
            assert_eq!(world.unit(plane).unwrap().goal, before, "no flight time left");
            world.unit_mut(index).flight_milliseconds = left;
            attack(world, owner, &member, enemy);
            let goal = world.unit(plane).unwrap().goal;
            assert!(matches!(goal.target, Target::Unit { id, .. } if id == enemy), "{goal:?}");
        });
    }

    /// Entering 1002 (00442c2a) ends an airplane's flight time and empties its goals; so does an
    /// inactive task's slot 124 its flight time, with no request held (00442b2b).
    #[test]
    fn a_disbanding_air_sub_group_sends_its_airplanes_home() {
        use crate::computer::groups::{DISBAND, enter, tests::step};
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            world.unit_mut(index).flight_milliseconds = 9_000;
            let mut sub = group(&[plane]);
            sub.active = false;
            ground(world, &sub);
            assert_eq!(world.unit(plane).unwrap().flight_milliseconds, 0);
            world.unit_mut(index).flight_milliseconds = 9_000;
            world.unit_mut(index).goal = corner((3, 3), true);
            let mut step = step(crate::computer::intelligence::AIR, 1000);
            step.player = world.unit(plane).unwrap().owner;
            enter(world, &mut step, &mut sub, DISBAND);
            let unit = world.unit(plane).unwrap();
            assert_eq!((unit.flight_milliseconds, unit.goal.is_some()), (0, false));
        });
    }

    /// A sub-group removed out of any other state (`RemoveSubGroup` 00455790 runs slot 26,
    /// 0044265a, not slot 88) empties its airplane's goals and leaves its flight time: here in
    /// 4001, its removal posted while it was empty and an airplane taken in since (NeoEE, the
    /// party's save with seed 9102, 95 ticks after the load).
    #[test]
    fn a_removed_air_sub_group_leaves_the_flight_times() {
        use crate::computer::groups::{remove_sub, tests::step};
        let air = crate::computer::intelligence::AIR;
        with_airfield(|world| {
            let plane = spawn_circling(world, (6.5, 6.5));
            let index = world.index_of(plane).unwrap();
            let owner = world.unit(plane).unwrap().owner;
            world.unit_mut(index).flight_milliseconds = 9_000;
            world.unit_mut(index).goal = corner((3, 3), true);
            let mut sub = group(&[plane]);
            sub.state = 4001;
            world.groups.put((owner, 0, air), &sub);
            let mut step = step(air, 1000);
            (step.player, step.at) = (owner, air);
            remove_sub(world, &mut step, (0, air));
            let unit = world.unit(plane).unwrap();
            assert_eq!((unit.flight_milliseconds, unit.goal.is_some()), (9_000, false));
            assert!(!world.groups.view((owner, 0, air)).occupied(), "removed");
        });
    }

    /// Slot 102 draws its two ranges whoever the members are, so the stream moves as the
    /// original's does each time they change.
    #[test]
    fn a_change_of_members_draws() {
        with_airfield(|world| {
            let sub = group(&[]);
            let before = world.random;
            refresh(world, &sub);
            let after = world.random_state();
            world.random = before;
            let _ = world.random_range(0.15, 0.4);
            let _ = world.random_range(0.35, 0.7);
            assert_eq!(world.random_state(), after, "and no more without members");
        });
    }
}
