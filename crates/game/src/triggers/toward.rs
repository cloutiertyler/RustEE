//! Object kind 5, object toward object (`OrderObjectToObject_005b1f5b`; the editor's
//! `EESETSETObjectToObject` edits its target `+0x168` and order `+0x160`), read from the code
//! (`notes/trigger_object_effects.md` 3).
//!
//! 1. **The movers.** The effect's object is resolved, then its target object. The movers are
//!    the living complex units (a mine or a tree listed with them takes no target) on the map, or airplanes in an Airport (object 66; not a carrier's), that take
//!    commands or are frozen; each is taken over (`to_area::take_over`: let go by its computer
//!    player, unfrozen and back on its class's deletable byte), whatever its target.
//! 2. **The deal.** Mover `i` goes with target `i mod n`, `n` the smaller count; targets past
//!    it, and those off the map, are passed by. Target by target and owner by owner (players 0
//!    to 15), the movers make a new active group with its own short line, the idle fliers among
//!    them refuelled and rearmed as they join.
//! 3. **The order.** 7 on are casts ([`super::cast_toward`]). 1 (patrol) and 2 (move) go
//!    straight to the walk. The others look at the target first, and the first that fits is all
//!    the group does:
//!    - **gather**: the group's first citizen, or its first fishing boat, may gather it
//!      (`CanGatherTarget_00616255`): the citizens and boats gather, the rest walk to it
//!      (`SplitOffOtherUnitsToMoveToTile_005deb70`, with its draw);
//!    - **attack**: the target's owner is at war and the first member is no fishing boat: order
//!      0 attacks with those that can, the rest walking (`FUN_005de545`); the other orders walk;
//!    - **heal**: the first member heals it (`CanHealUnit_00630e07`): every member that does
//!      takes the heal goal, its queue emptied; the rest stay;
//!    - and for the owner's own target: order 5 at a class with garrison room **garrisons** the
//!      citizens, the rest walking; order 3 at a transport **boards** those it takes, but when
//!      any is left over the whole group walks to the meeting place instead
//!      (`World::load_toward`); a damaged or unfinished building is **built**, the site
//!      first in each worker's queue, the rest walking; a drop site, a Dock or a Navy Yard
//!      takes the workers' loads (**drop off**), the rest walking; a path point is
//!      **patrolled** from that point.
//! 4. **The walk**, for the members that can move (`FUN_005dee09`): order 1 patrols between the
//!    first member and the target; 0 and 2 to 5 walk to the target's tile as one group, order 0
//!    without engaging, and a group led by an idle airplane takes off instead; 6 does nothing.
//!
//! The acknowledgement's sound for a local player's workers (`PlaySoundForLocalPlayer_0053bb1d`)
//! is not played **[port]**. A group past [`MEMBERS_MAX`] members is ordered as several **[port]**.

use super::cast_toward::cast_on;
use super::to_area;
use super::{Effect, Triggers};
use crate::active_groups::NEVER_GROUPED;
use crate::behavior::action;
use crate::command::{Action, Command};
use crate::group_move::MEMBERS_MAX;
use crate::selection_orders::{ATTACK as ATTACK_ORDER, GATHER as GATHER_ORDER, Group};
use crate::world::World;

/// The orders (`+0x160`) told apart; 2 and 4 walk, and so do the others with nothing to do at
/// their target.
const ATTACK: u32 = 0;
const PATROL: u32 = 1;
const MOVE: u32 = 2;
const BOARD: u32 = 3;
const GARRISON: u32 = 5;
/// The last order that is not a cast; nothing at the walk.
const LAST_ORDER: u32 = 6;
/// The players whose groups are walked (`DAT_00918374`'s sixteen).
const OWNERS: u8 = 16;
/// Citizens and fishing boats (unit classes 6 and 22), who gather.
const CITIZEN: i32 = 6;
const FISHING_BOAT: i32 = 22;
/// Airplanes (unit class 3).
const AIRPLANE: i32 = 3;
/// The Airport, the only container whose airplanes are movers.
const AIRPORT: u16 = 0x42;
/// The Dock and the Navy Yard, which take loads besides the drop sites.
const HARBOURS: [u16; 2] = [0x24, 0x41];
/// The path point.
const PATH_POINT: u16 = 0xdf;

const _: () = assert!(LAST_ORDER > GARRISON && BOARD > MOVE, "the orders in order");
const _: () = assert!(OWNERS as usize <= crate::world::PLAYER_COUNT_MAX, "player slots");

impl Triggers<'_> {
    /// Object kind 5 (the module's notes). The movers resolve first and the targets second, as
    /// the binary calls `Resolve` (005b2054, 005b205d), the targets into the nearby list so the
    /// movers' stay.
    pub(super) fn order_toward(&mut self, effect: &Effect, world: &mut World<'_>) {
        let (_, listed) = self.resolve(effect.object, world);
        let (_, kept) = self.resolve_in::<1>(effect.toward_object, world);
        let movers = self.movers(listed, world);
        let n = movers.min(kept);
        let mut rest = Group::EMPTY;
        for target in 0..n {
            let target_index = self.storage.nearby[crate::map::index(target)];
            if world.units()[crate::map::index(target_index)].held {
                continue;
            }
            for owner in 0..OWNERS {
                let mut group = Group::EMPTY;
                for at in (target..movers).step_by(crate::map::index(n)) {
                    let position = self.storage.scratch[crate::map::index(at)];
                    let unit = world.units()[crate::map::index(position)];
                    let joins = unit.alive && unit.class != NEVER_GROUPED;
                    if unit.owner != owner || !joins {
                        continue;
                    }
                    group.push(position);
                    if group.count == MEMBERS_MAX {
                        let members = (owner, &mut group, &mut rest);
                        order_group(world, effect.order, members, target_index);
                        group = Group::EMPTY;
                    }
                }
                if group.count > 0 {
                    order_group(world, effect.order, (owner, &mut group, &mut rest), target_index);
                }
            }
        }
        assert!(n <= movers, "a target for each mover counted");
        assert!(movers <= listed, "only listed units move");
    }

    /// Of the first `listed` units of the scratch, those kind 5 orders (005b1f5b's first loop),
    /// kept in their order at its front (the module's notes, 1). Returns how many.
    fn movers(&mut self, listed: u32, world: &mut World<'_>) -> u32 {
        let mut movers = 0u32;
        for at in 0..listed {
            let position = self.storage.scratch[crate::map::index(at)];
            let unit = world.units()[crate::map::index(position)];
            let placed = !unit.held || in_airport(world, position);
            if !unit.alive || unit.hit_points == 0 || !placed {
                continue;
            }
            if !to_area::take_over(world, position) {
                continue;
            }
            self.storage.scratch[crate::map::index(movers)] = position;
            movers += 1;
        }
        assert!(movers <= listed, "only listed units");
        assert!(crate::map::index(listed) <= self.storage.scratch.len(), "listed in the scratch");
        movers
    }
}

/// Whether unit `index` is an airplane in an Airport (`+0x1d8`'s object 66).
fn in_airport(world: &World<'_>, index: u32) -> bool {
    let unit = world.units()[crate::map::index(index)];
    let crate::transport::Ferry::Carried { transport } = unit.ferry else { return false };
    let inside = world.unit(transport).is_some_and(|host| host.class == AIRPORT);
    let held = inside && world.held_airplane(index);
    assert!(!held || unit.held, "a passenger is off the map");
    assert!(!held || unit.alive, "a listed unit lives");
    held
}

/// Owner `owner`'s `group` carries out `order` toward the unit at `target_index` (the module's
/// notes, 2 to 4).
fn order_group(
    world: &mut World<'_>,
    order: u32,
    (owner, group, rest): (u8, &mut Group, &mut Group),
    target_index: u32,
) {
    if let Some(slot) = world.group_build(owner, group.members()) {
        let line = world.moves.formations.own_line();
        world.moves.formations.groups[usize::from(slot - 1)] = line;
    }
    for &index in group.members() {
        world.rearm_idle_flier(index);
    }
    if order > LAST_ORDER {
        cast_on(world, group.members(), target_index, order - LAST_ORDER);
        return;
    }
    let looks = !matches!(order, PATROL | MOVE);
    if looks && act_on_target(world, order, (owner, group, rest), target_index) {
        return;
    }
    walk(world, order, (owner, group), target_index);
    assert!(group.count >= 1, "a group with members");
    assert!(order <= LAST_ORDER, "an order of the group");
}

/// What orders 0 and 3 to 6 do at the unit at `target_index` before any walk (the module's
/// notes, 3): whether one of them took the group.
fn act_on_target(
    world: &mut World<'_>,
    order: u32,
    (owner, group, rest): (u8, &Group, &mut Group),
    target_index: u32,
) -> bool {
    let target = world.units()[crate::map::index(target_index)];
    let leader = world.units()[crate::map::index(group.members()[0])];
    let gathers = |kind: i32| {
        let first = group.members().iter().find(|index| {
            let unit = world.units()[crate::map::index(**index)];
            world.class_of(&unit).unit_class == kind
        });
        first.is_some_and(|index| {
            world.gatherable_unseen(&world.units()[crate::map::index(*index)], &target)
        })
    };
    if gathers(CITIZEN) || gathers(FISHING_BOAT) {
        let workers = leave_workers(world, (owner, group), target_index);
        dispatch(world, (owner, &workers), GATHER_ORDER, target.id);
        return true;
    }
    let fisher = world.class_of(&leader).unit_class == FISHING_BOAT;
    if world.at_war(owner, target.owner) && !fisher {
        if order == ATTACK {
            attack(world, (owner, group), target_index);
        }
        return order == ATTACK;
    }
    if world.healable(&leader, &target) {
        for &index in group.members() {
            let unit = world.units()[crate::map::index(index)];
            if unit.action != 0 && world.healable(&unit, &target) {
                world.clear_goals(index);
                world.heal_goal(index, target.id);
            }
        }
        return true;
    }
    assert!(group.count >= 1, "a group with members");
    assert!(!target.held, "a target on the map");
    target.owner == owner && act_on_own(world, order, (owner, group, rest), target_index)
}

/// [`act_on_target`] at a target of the owner's own: garrison, board, build, drop off or patrol.
fn act_on_own(
    world: &mut World<'_>,
    order: u32,
    (owner, group, rest): (u8, &Group, &mut Group),
    target_index: u32,
) -> bool {
    let target = world.units()[crate::map::index(target_index)];
    let class = *world.class_of(&target);
    let stats = world.kind(owner, target.class);
    let (room, full) = (stats.garrison_capacity, stats.hit_points);
    assert_eq!(target.owner, owner, "the owner's own");
    if order == GARRISON && room > 0 {
        let mut workers = leave_workers(world, (owner, group), target_index);
        let count = workers.count;
        world.garrison_toward(target_index, &mut workers.units[..count]);
        return true;
    }
    if order == BOARD {
        return world.load_toward(owner, group.members(), target_index, rest);
    }
    if crate::units::is_building(&class) && target.hit_points < full {
        let workers = leave_workers(world, (owner, group), target_index);
        for &index in workers.members() {
            world.order_site(index, target.id, true);
        }
        return true;
    }
    if world.drop_site_class(&target) || HARBOURS.contains(&target.class) {
        let workers = leave_workers(world, (owner, group), target_index);
        for &index in workers.members() {
            let unit = world.units()[crate::map::index(index)].id;
            world.order_drop_off(owner, unit, target.id);
        }
        return true;
    }
    if target.class != PATH_POINT {
        return false;
    }
    if let Some((slot, from)) = world.point_place(target.id) {
        let mut members = group.units;
        let count = world.keep_mobile(&mut members[..group.count]);
        for &index in &members[..count] {
            if world.units()[crate::map::index(index)].action != 0 {
                world.dispatch_patrol(index, slot, Some(from));
            }
        }
    }
    assert!(target.alive, "a target in the world");
    true
}

/// `SetGoal_005dd436` and `DispatchGoal` 005dd463 of `order` at `target` on the members a split
/// kept (005b27f2 for a gather, 005b288c for an attack, both on to 005b323e). They stay in the
/// effect's group, which nothing finishes, as the members of a message's order stay in theirs:
/// so they claim their places in it and walk past one another at rest.
fn dispatch(world: &mut World<'_>, (owner, kept): (u8, &Group), order: u8, target: u32) {
    let Some(&first) = kept.members().first() else { return };
    let slot = world.units()[crate::map::index(first)].group;
    let grouped = |index: &u32| world.units()[crate::map::index(*index)].group == slot;
    assert!(kept.members().iter().all(grouped), "the split left them in one group");
    let slot = (slot != crate::active_groups::NO_GROUP).then_some(slot);
    let command = command(world, (owner, first), target);
    let left = world.dispatch_group((slot, kept.members()), (command, order), (target, 0));
    assert!(left <= kept.count, "members only leave");
}

/// The command a trigger's member `index` of `owner` stands for, for the orders that a
/// message's member takes too: `dispatch_member` puts the order itself in.
fn command(world: &World<'_>, (owner, index): (u8, u32), target: u32) -> Command {
    let unit = world.units()[crate::map::index(index)];
    assert_eq!(unit.owner, owner, "the group's owner's");
    assert!(unit.alive, "a member lives");
    let action = Action::Gather { unit: unit.id, target };
    Command { tick: world.tick(), player: owner, sequence: 0, action }
}

/// `SplitOffOtherUnitsToMoveToTile_005deb70` on the group: the citizens and fishing boats that
/// take commands, returned; the rest walk to the target's tile as a group of their own and draw.
fn leave_workers(world: &mut World<'_>, (owner, group): (u8, &Group), target_index: u32) -> Group {
    let target = world.units()[crate::map::index(target_index)];
    let tile = world.anchor_tile(&target);
    let (workers, mut movers, point) = world.split_workers(group, tile);
    leave_behind(world, group, &workers);
    let aim = (crate::selection_orders::as_floats(tile), point);
    let draws = world.walk_split_off(owner, &mut movers, aim);
    assert!(draws <= 1, "the movers' acknowledgement");
    assert!(workers.count + movers.count <= group.count, "a split of the group");
    workers
}

/// Takes the members of `group` that a split did not keep out of the active group, those that
/// cannot walk away too (005deb70 and 005de545 remove each, the group's slot 10).
fn leave_behind(world: &mut World<'_>, group: &Group, kept: &Group) {
    assert!(kept.count <= group.count, "a split of the group");
    for &index in group.members().iter().filter(|index| !kept.members().contains(index)) {
        world.group_leave(index);
        assert_eq!(world.units()[crate::map::index(index)].group, 0, "out of it");
    }
}

/// Order 0 at a target at war (005b1f5b at its 0x7d1): those that can attack it do, and the
/// rest with the sight for it walk there first, with their draw (`FUN_005de545`). At a gate's
/// head they attack the part nearest the first of those left (its 005b287f, 0060ad45).
fn attack(world: &mut World<'_>, (owner, group): (u8, &Group), target_index: u32) {
    let target = world.units()[crate::map::index(target_index)];
    let aim = world.attack_aim(&target);
    let (attackers, mut movers) = world.split_attack(group, &target);
    leave_behind(world, group, &attackers);
    let draws = world.walk_split_off(owner, &mut movers, aim);
    let first = attackers.members().first().map(|&at| world.units()[crate::map::index(at)].id);
    let part = first.map_or(target.id, |first| world.attacked_part(first, &target));
    if let Some(first) = first {
        world.group_attack_goal_made(first, target.id);
    }
    dispatch(world, (owner, &attackers), ATTACK_ORDER, part);
    assert!(draws <= 1, "the movers' acknowledgement");
    assert!(target.owner != owner, "an enemy");
}

/// The walk (the module's notes, 4), to the target's tile.
fn walk(world: &mut World<'_>, order: u32, (owner, group): (u8, &mut Group), target_index: u32) {
    let target = world.units()[crate::map::index(target_index)];
    let tile = world.anchor_tile(&target);
    let (Ok(x), Ok(y)) = (u16::try_from(tile.0), u16::try_from(tile.1)) else { return };
    let count = world.keep_mobile(&mut group.units[..group.count]);
    if count == 0 {
        return;
    }
    let members = &mut group.units[..count];
    let point = [f32::from(x), f32::from(y), 0.0];
    let leader = world.units()[crate::map::index(members[0])];
    let flying = world.class_of(&leader).unit_class == AIRPLANE && leader.action == action::IDLE;
    let engage = order != ATTACK;
    match order {
        PATROL => to_area::patrol(world, owner, members, (x, y)),
        LAST_ORDER => {}
        _ if flying => {
            for &index in members.iter() {
                if world.held_airplane(index) {
                    world.launch_held_as(index, point, (false, engage), true);
                } else {
                    to_area::take_off_toward(world, index, point, engage);
                }
            }
        }
        _ => to_area::walk(world, owner, members, point, engage),
    }
    assert!(!target.held, "a target on the map");
    assert!(count <= MEMBERS_MAX, "a bounded group");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::behavior::citizens::tests::with_fixture;
    use crate::behavior::{Mode, Target};
    use crate::units::GRANARIES;
    use crate::world::tests::Fixture;

    /// Runs `order` with the units `ids` as one group of player 1 toward `target`.
    fn run(world: &mut World<'_>, order: u32, ids: &[u32], target: u32) {
        let mut group = Group::EMPTY;
        for &id in ids {
            group.push(world.index_of(id).unwrap());
        }
        let target_index = world.index_of(target).unwrap();
        let mut rest = Group::EMPTY;
        order_group(world, order, (1, &mut group, &mut rest), target_index);
    }

    /// Toward a resource (order 0) the group's citizen gathers it and its fighter walks to it;
    /// told to move (2), the citizen only walks.
    #[test]
    fn a_group_s_citizens_gather_the_resource() {
        for (order, gathers) in [(ATTACK, true), (4, true), (MOVE, false)] {
            with_fixture(
                |_: &mut Fixture| {},
                |world| {
                    world.set_war(1, 0, true);
                    let tree = world.spawn(0, 3, 8.5, 6.5, None).unwrap();
                    let citizen = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
                    let fighter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
                    run(world, order, &[fighter, citizen], tree);
                    let goal = world.unit(citizen).unwrap().goal;
                    let gathering = matches!(goal.target, Target::Gather { resource: Some(r), .. } if r == tree);
                    assert_eq!(gathering, gathers, "order {order}: {goal:?}");
                    let walk = world.unit(fighter).unwrap().goal.target;
                    assert!(matches!(walk, Target::Location { .. }), "the fighter walks: {walk:?}");
                },
            );
        }
    }

    /// Sent to gather or to attack, the units that do stay in the effect's group, as the
    /// original's do (005b27f2 and 005b288c set its goal, 005b323e dispatches it, and nothing
    /// finishes it).
    #[test]
    fn those_who_gather_or_attack_stay_one_group() {
        for enemy in [false, true] {
            with_fixture(
                |_| {},
                |world| {
                    world.set_war(1, 0, enemy);
                    let (kind, class) = if enemy { (1, 1) } else { (3, 2) };
                    let target = world.spawn(0, kind, 8.5, 6.5, None).unwrap();
                    let pair = [4.5, 5.5].map(|x| world.spawn(1, class, x, 5.5, None).unwrap());
                    for id in pair {
                        let index = world.index_of(id).unwrap();
                        world.unit_mut(index).action = action::IDLE;
                    }
                    run(world, ATTACK, &pair, target);
                    let groups = pair.map(|id| world.unit(id).unwrap().group);
                    assert_ne!(groups[0], crate::active_groups::NO_GROUP, "enemy {enemy}");
                    assert_eq!(groups[0], groups[1], "enemy {enemy}: one group");
                },
            );
        }
    }

    /// Toward an own building: a damaged one goes first in the citizens' build queues, a whole
    /// drop site takes their loads, and a fighter walks there either way.
    #[test]
    fn a_group_s_citizens_mend_or_fill_their_own_building() {
        for damaged in [true, false] {
            let prepare = |fixture: &mut Fixture| {
                fixture.classes[4].resource_type = 1;
            };
            with_fixture(prepare, |world| {
                let center = world.spawn(1, 4, 8.0, 7.0, None).unwrap();
                let citizen = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
                let fighter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
                let at = |world: &World<'_>, id: u32| world.index_of(id).unwrap();
                if damaged {
                    let index = at(world, center);
                    world.unit_mut(index).hit_points -= 1;
                }
                let index = at(world, citizen);
                (world.unit_mut(index).load, world.unit_mut(index).load_type) = (5, 3);
                run(world, 4, &[citizen, fighter], center);
                let worker = *world.unit(citizen).unwrap();
                let queued = worker.build_count == 1 && worker.builds[0] == center;
                let storing = matches!(
                    worker.goal.target,
                    Target::Gather { storage: Some(s), .. } if s == center
                );
                assert_eq!((queued, storing), (damaged, !damaged), "{:?}", worker.goal);
                let walk = world.unit(fighter).unwrap().goal.target;
                assert!(matches!(walk, Target::Location { .. }), "the fighter walks: {walk:?}");
            });
        }
    }

    /// Toward a hurt unit of its own side, a group led by a healer heals it: the healer takes
    /// the player's heal goal and the others of the group stay where they are; with the healer
    /// second, the group walks.
    #[test]
    fn a_group_led_by_a_healer_heals() {
        for first in [true, false] {
            crate::behavior::healers::tests::with_healer(|world| {
                let healer = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
                let citizen = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
                let hurt = world.spawn(1, 2, 8.5, 6.5, None).unwrap();
                let index = world.index_of(hurt).unwrap();
                world.unit_mut(index).hit_points -= 1;
                let group = if first { [healer, citizen] } else { [citizen, healer] };
                run(world, 4, &group, hurt);
                let goal = world.unit(healer).unwrap().goal;
                let heals = matches!(goal.target, Target::Heal { id, .. } if id == hurt);
                assert_eq!(heals, first, "{goal:?}");
                assert!(goal.player, "the player's goal");
                // Nothing scripts the citizen here: its walk is the plain order.
                let order = world.unit(citizen).unwrap().order;
                let walks = matches!(order, crate::units::Order::Move { .. });
                assert_eq!(walks, !first, "the citizen stays only while the healer heals");
            });
        }
    }

    /// Ordered to garrison (5) in a Capitol, a group's citizens take its goal's clone and the
    /// Capitol the player's goal, entering PrepareToMove; ordered to board (3) a transport that
    /// takes them all, the group's fighters take its load goal's clone; with a citizen it does
    /// not take among them, the whole group walks to it instead (`Finish` 005dd2aa keeps the
    /// members of the group the rest joins).
    #[test]
    fn a_group_garrisons_or_boards_unless_some_are_left_over() {
        use crate::behavior::loads::tests::{PASSENGER, TRANSPORT, storage, table};
        use crate::behavior::{Behaviors, Stance, garrisons};
        let (mut idle, mut riding, mut holding, mut carrying) =
            (storage(4), storage(32), storage(32), storage(32));
        let tables = [
            table(b"", &mut idle),
            table(PASSENGER, &mut riding),
            table(garrisons::tests::SCRIPT, &mut holding),
            table(TRANSPORT, &mut carrying),
        ];
        let stances = [Stance::default()];
        for (order, host_class, riders, boards) in
            [(GARRISON, 41, [2, 2], true), (BOARD, 42, [1, 1], true), (BOARD, 42, [1, 2], false)]
        {
            let mut fixture = Fixture::new();
            fixture.classes.resize(43, fixture.classes[4]);
            fixture.classes[41].garrison_capacity = 2;
            fixture.classes[41].garrison_tech = -1;
            fixture.classes[41].behavior_group = 2;
            fixture.classes[42] = crate::classes::Class {
                unit_class: crate::transport::KINDS[0],
                transport_capacity: 4,
                load_range: 1.5,
                unload_range: 2.0,
                attack: 0.0,
                combat_type: None,
                behavior_group: 3,
                ..fixture.classes[1]
            };
            for class in [1, 2] {
                fixture.classes[class].population = 1;
                fixture.classes[class].behavior_group = 1;
            }
            fixture.classes[1].fits[0] = true;
            fixture.classes[2].can_garrison = true;
            let mut world = fixture.world(2);
            world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
            let host = world.spawn(1, host_class, 8.5, 6.5, None).unwrap();
            let ids = [(riders[0], 3.5), (riders[1], 4.5)]
                .map(|(class, x)| world.spawn(1, class, x, 5.5, None).unwrap());
            run(&mut world, order, &ids, host);
            for id in ids {
                let goal = world.unit(id).unwrap().goal.target;
                let bound = matches!(goal, Target::Board { container, .. } if container == host);
                let walks = matches!(goal, Target::Location { .. });
                assert_eq!((bound, walks), (boards, !boards), "order {order}: {goal:?}");
            }
            let holder = *world.unit(host).unwrap();
            let holds = matches!(holder.goal.target, Target::Garrison { .. } | Target::Load { .. });
            assert!(holds, "the container's goal: {:?}", holder.goal);
            assert!(holder.goal.player, "the player's");
        }
    }

    /// The head goal of unit `id`.
    fn goal(world: &World<'_>, id: u32) -> Target {
        world.unit(id).unwrap().goal.target
    }

    /// Order 0 at a tree: the citizen gathers from it, and the fighter of its group walks to
    /// it, with one draw for the fighters split off and none for the citizens; order 2 only
    /// walks, drawing nothing.
    #[test]
    fn citizens_sent_to_a_resource_gather_it() {
        for order in [ATTACK, MOVE] {
            with_fixture(
                |_| {},
                |world| {
                    let tree = world.spawn(0, 3, 6.5, 6.5, None).unwrap();
                    let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
                    let fighter = world.spawn(1, 1, 5.5, 4.5, None).unwrap();
                    world.step();
                    let before = world.random_state();
                    run(world, order, &[fighter, citizen], tree);
                    let gather = Target::Gather {
                        resource: Some(tree),
                        storage: None,
                        mode: Mode::Resource,
                    };
                    let gathers = goal(world, citizen) == gather;
                    assert_eq!(
                        gathers,
                        order == ATTACK,
                        "order {order}: {:?}",
                        goal(world, citizen)
                    );
                    let fighter = world.unit(fighter).unwrap();
                    let walks = matches!(fighter.order, crate::units::Order::Move { .. })
                        || matches!(fighter.goal.target, Target::Location { .. });
                    assert!(walks, "order {order}: the fighter walks");
                    let mut probe = rts_engine::random::Random::with_state(before);
                    if order == ATTACK {
                        probe.next_in_series();
                    }
                    assert_eq!(world.random_state(), probe.state(), "order {order}: the draws");
                },
            );
        }
    }

    /// Order 0 at an own building: below its full hit points it goes first in the citizen's
    /// build queue; whole, and a drop site, it takes what the citizen carries; of another
    /// player at peace, the citizen walks to it.
    #[test]
    fn citizens_sent_to_a_building_repair_it_or_drop_off() {
        for (owner, damaged) in [(1u8, true), (1, false), (0, true)] {
            with_fixture(crate::behavior::farms::tests::with_farms, |world| {
                let granary = world.spawn(owner, GRANARIES[0], 9.0, 6.0, None).unwrap();
                let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
                world.step();
                let (at, of) = (world.index_of(granary).unwrap(), world.index_of(citizen).unwrap());
                (world.unit_mut(of).load, world.unit_mut(of).load_type) = (5, 2);
                if damaged {
                    world.unit_mut(at).hit_points -= 1;
                }
                world.set_war(1, 0, false);
                run(world, ATTACK, &[citizen], granary);
                let unit = *world.unit(citizen).unwrap();
                let repairs = unit.build_count == 1 && unit.builds[0] == granary;
                assert_eq!(repairs, owner == 1 && damaged, "owner {owner}, {damaged}");
                let storage =
                    Target::Gather { resource: None, storage: Some(granary), mode: Mode::Storage };
                assert_eq!(unit.goal.target == storage, owner == 1 && !damaged);
                let walks = matches!(unit.goal.target, Target::Location { .. });
                assert_eq!(walks, owner == 0, "owner {owner}, {damaged}: {unit:?}");
            });
        }
    }

    /// Order 0 at a gate's head goes at the part nearest the group's first unit, and every
    /// member at that one (005b287f makes the goal with it, 0060ad45).
    #[test]
    fn an_attack_on_a_gate_goes_at_the_part_nearest_the_first() {
        use crate::behavior::gates::tests::{gate_at, with_gate};
        with_gate(|world| {
            world.set_war(1, 2, true);
            let parts = gate_at(world, 2, (6, 5));
            let right = world.spawn(1, 1, 9.5, 6.5, None).unwrap();
            let left = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
            // The fixture gives soldiers no script, and one in no action takes no orders.
            for id in [right, left] {
                let index = world.index_of(id).unwrap();
                world.unit_mut(index).action = action::IDLE;
            }
            run(world, ATTACK, &[right, left], parts[2]);
            for id in [right, left] {
                let at = goal(world, id);
                assert!(matches!(at, Target::Unit { id, .. } if id == parts[4]), "{at:?}");
            }
        });
    }

    /// Order 0 at a unit its owner is at war with: an armed unit attacks, an unarmed one is
    /// left out altogether (`FUN_005de49c`).
    #[test]
    fn the_armed_attack_an_enemy_and_the_unarmed_do_nothing() {
        for attack in [5.0f32, 0.0] {
            with_fixture(
                |fixture| fixture.classes[2].attack = attack,
                |world| {
                    world.set_war(1, 0, true);
                    let enemy = world.spawn(0, 1, 6.5, 5.5, None).unwrap();
                    let citizen = world.spawn(1, 2, 4.5, 5.5, None).unwrap();
                    world.step();
                    let before = goal(world, citizen);
                    run(world, ATTACK, &[citizen], enemy);
                    let now = goal(world, citizen);
                    let attacks = matches!(now, Target::Unit { id, .. } if id == enemy);
                    assert_eq!(attacks, attack > 0.0, "attack {attack}");
                    assert!(attacks || now == before, "attack {attack}: left alone");
                },
            );
        }
    }

    /// A trigger's attack leaves the counts of the group's own goal up for good, since
    /// `DispatchGoal` 005ddd9d takes its attacker away before it is destroyed: a computer
    /// player's units given one and then stopped leave it one attack goal, at war, and their
    /// target crowded by one.
    #[test]
    fn a_group_s_attack_goal_stays_counted() {
        with_fixture(
            |fixture| fixture.classes[2].attack = 5.0,
            |world| {
                crate::crowding::tests::played_by_computer(world, 1);
                world.set_war(1, 0, true);
                let enemy = world.spawn(0, 1, 6.5, 5.5, None).unwrap();
                let fighters =
                    [(4.5, 5.5), (3.5, 5.5)].map(|(x, y)| world.spawn(1, 2, x, y, None).unwrap());
                world.step();
                assert_eq!(world.war(1).attack_goals, 0, "at peace");
                run(world, ATTACK, &fighters, enemy);
                assert_eq!(world.war(1).attack_goals, 3, "two copies and the group's own");
                assert_eq!(world.unit(enemy).unwrap().crowding, 3, "the same");
                for id in fighters {
                    let index = world.index_of(id).unwrap();
                    world.clear_goals(index);
                }
                let war = world.war(1);
                assert_eq!((war.state, war.attack_goals), (crate::war::AT_WAR, 1), "stays");
                assert_eq!(world.unit(enemy).unwrap().crowding, 1, "stays crowded");
            },
        );
    }
}
