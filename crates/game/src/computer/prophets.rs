//! The casters of an attack sub-group: the records a Prophet (`EECPASGUProphet`), a cyber caster
//! (`EECPASGUMechProphet`) and a hero (`EECPASGUHero`) get in place of the base member
//! (`EECPAttackSubGroupUnit`, `computer::groups`), by `FUN_00455331` ([`role`]).
//!
//! A caster holds one analyzer for each power of its class (`computer::analyzers`, built by
//! `BuildAnalyzers` 0040bee7 and the factories 0040bc19 and 00408af5). Entering 300 it evaluates
//! those whose cost it holds and whose precondition passes, in the class's order, and casts the
//! best through `OrderUnit` with a cast goal and action 8000 (`UpdateTarget` 0040c03c); a cyber
//! or a hero that casts nothing attacks as the base does (00408d37). The retry is
//! `U(10000, 20000)` ms on (`SetState` 0040c34c).
//!
//! `UpdateState` (0040c58d; the hero's 004071a5 calls it; the cyber's 00408d8c asks 905 first)
//! has its own states 300 and 905 and the base's others. 300: nothing listed → 0; the cast no
//! longer castable, or in danger → 800 and no more; `ShouldRetreat` (slot 29) → 905; the retry
//! due → 300 again. 905, whose entry pulls back: no
//! enemy → 0; no retreat → 800; a short path → 905 again. These two leave the member's one
//! second deadline (`+0x70`) alone, so they run at the sub-group's every update.
//!
//! `Reposition` (slot 32, 0040c390) runs when the cast is done: PostCalamityFlee (2029,
//! `NotifyComputerPlayerOrIdle_005edf00`) hands the caster to it, and it walks 4 to 12 tiles off
//! from where the calamity fell: from its target unit where it is, dead or alive.

use super::analyzers::{
    Analyzer, CYBER_SET, Choice, Scene, castable, counters, hurts, kind_of, squared,
};
use super::groups::{self, Member, Step, SubGroup};
use crate::behavior::Target;
use crate::classes::POWERS_MAX;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// What another power must score above the current cast's to replace it (`DAT_00825980`).
const SWITCH_FACTOR: f32 = 2.59;
/// The retry's wait in ms (0040c34c).
const RETRY_MS: (u32, u32) = (10_000, 20_000);
/// The share of hit points at which a caster retreats whatever its courage (`DAT_00825998`),
/// and how near an enemy threatens it, squared (`DAT_0082599c`); a hero's (`DAT_00825450`,
/// `DAT_0082544c`).
const HURT_SHARE: f32 = 0.4;
const NEAR_SQUARED: f32 = 36.0;
const HERO_SHARE: f32 = 0.25;
const HERO_NEAR_SQUARED: f32 = 49.0;
/// A step's tries, and its distances in tiles (0040c390).
const STEP_TRIES: u32 = 13;
const STEP_TILES: (f32, f32) = (4.0, 12.0);
/// The random turn's bound, in hundredths of a turn.
const STEP_TURN: f32 = 20.0;

const _: () = assert!(POWERS_MAX <= 16, "a skip flag each in a u16");
const _: () = assert!(RETRY_MS.0 < RETRY_MS.1 && STEP_TILES.0 < STEP_TILES.1, "ranges");

/// The record kinds this module runs (`FUN_00455331`'s 8, 10 and 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Prophet,
    Cyber,
    Hero,
}

/// The kind of record `FUN_00455331` makes for `unit`, when a caster's: transports, ships and
/// aircraft have their own, but for a flying cyber that casts; then object 216 among the
/// classes that cast, or a cyber; a priest's; a hero's.
pub(super) fn role(world: &World<'_>, unit: &Unit) -> Option<Role> {
    let class = world.class_of(unit);
    let cyber = || world.rules.catalog.in_set(CYBER_SET, unit.class);
    let hero = class.unit_kind == super::casters::HERO_KIND;
    let transport = crate::transport::KINDS.contains(&class.unit_class);
    if transport || crate::collision::on_water(class.unit_class) {
        return None;
    }
    if crate::flight::flies(class.unit_class) {
        return (class.casts_powers && cyber()).then_some(Role::Cyber);
    }
    if class.casts_powers && !hero {
        if unit.class == super::casters::PROPHET {
            return Some(Role::Prophet);
        }
        if cyber() {
            return Some(Role::Cyber);
        }
    }
    let priestly = matches!(class.unit_class, 13 | 14 | 26)
        && (unit.class == super::casters::PRIEST || cyber());
    assert!(!transport, "a transport has its own");
    assert!(class.unit_class != 0 || !hero, "a hero is a unit");
    (hero && !priestly).then_some(Role::Hero)
}

/// The number of the record `FUN_00455331` makes for `unit`, which the record keeps at `+0x54`
/// and leads with in a saved game, whose load makes it by that number (`FUN_00455442` from
/// 0045cfea): 1 a bomber, 2 an aircraft carrier, 3 any other airplane, 4 a transport, 5 a ship,
/// 6 a priest, 7 a cyber priest, 8 a prophet, 9 a hero, 10 a cyber caster, 11 a helicopter, and
/// 0, the plain one, for the rest.
pub(super) fn record_kind(world: &World<'_>, unit: &Unit) -> i32 {
    use super::air_members::{Airplane, KIND_CARRIER, airplane};
    let class = world.class_of(unit);
    let priestly = matches!(class.unit_class, 13 | 14 | 26);
    let kind = if crate::transport::KINDS.contains(&class.unit_class) {
        4
    } else if crate::collision::on_water(class.unit_class) {
        if class.unit_kind == KIND_CARRIER { 2 } else { 5 }
    } else if let Some(role) = role(world, unit) {
        match role {
            Role::Prophet => 8,
            Role::Cyber => 10,
            Role::Hero => 9,
        }
    } else if let Some(airplane) = airplane(world, unit) {
        if airplane == Airplane::Bomber { 1 } else { 3 }
    } else if crate::flight::flies(class.unit_class) {
        11
    } else if priestly && unit.class == super::casters::PRIEST {
        6
    } else if priestly && world.rules.catalog.in_set(CYBER_SET, unit.class) {
        7
    } else {
        0
    };
    assert!((0..=11).contains(&kind), "a kind the factory makes");
    assert!(!matches!(kind, 6 | 7) || priestly, "a priest's");
    kind
}

/// `BuildAnalyzers` (0040bee7): an analyzer for each power in the class's list that the
/// factory knows, in the order the list is walked (the original keeps them reversed and walks
/// them from the back), with its place there and the power's `dbcalamity` position.
fn analyzers(
    world: &World<'_>,
    unit: &Unit,
    role: Role,
) -> impl Iterator<Item = (usize, u8, Analyzer)> + use<> {
    let class = world.rules.classes[usize::from(unit.class)];
    let mut built = [None; POWERS_MAX];
    let count = usize::from(class.power_count);
    assert!(count <= POWERS_MAX, "a bounded list");
    for (place, tech) in class.powers[..count].iter().enumerate() {
        let Some(tech) = world.techs().get(usize::from(*tech)) else { continue };
        let Some(kind) = kind_of(tech.calamity, role == Role::Cyber) else { continue };
        let Ok(position) = u8::try_from(tech.calamity) else { continue };
        let Some(power) = world.calamity_class(position).filter(|c| c.kind != 0) else { continue };
        built[place] = Some((place, position, Analyzer { kind, power: *power }));
    }
    assert!(built.iter().flatten().count() <= count, "one a power at most");
    built.into_iter().flatten()
}

/// The first half of a caster's `CanAttackTarget` (slot 11, 0040c6e5, all three kinds): one of
/// its analyzers' powers affects `target`. False for any other unit.
///
/// The analyzers are built by the record's first update (0040c58d calls slot 34 while it holds
/// none), not by its constructor, and this test builds none. So the first scan of a sub-group a
/// caster has just joined, which runs before its members' updates, finds nothing its powers
/// affect. A record's first update is always in the base's states, which set its next time
/// (`+0x70`, 0 until then and in no file): that says whether the analyzers are there.
pub(super) fn affects(world: &World<'_>, member: &Member, unit: &Unit, target: &Unit) -> bool {
    assert_eq!(member.id, unit.id, "the member's unit");
    let Some(role) = role(world, unit) else { return false };
    if member.due_ms == 0 {
        return false;
    }
    let affected = analyzers(world, unit, role).any(|(_, _, a)| a.affects(world, target));
    assert!(usize::from(world.class_of(unit).power_count) <= POWERS_MAX, "a bounded list");
    assert!(!affected || world.class_of(unit).power_count > 0, "by a power");
    affected
}

/// A hit point share as the original leaves it on the stack (`fild`, `fidiv`).
fn share(world: &World<'_>, unit: &Unit) -> X87 {
    let full = world.kind(unit.owner, unit.class).hit_points.max(1);
    #[allow(clippy::cast_precision_loss, reason = "hit points, exact in f32")]
    let share = X87::load(unit.hit_points as f32) / (full as f32);
    assert!(full > 0, "hit points");
    assert!(share >= 0.0, "a share");
    share
}

/// `IsInDanger` (slot 12; the hero's 00407074 adds its own retreat test): under a quarter of
/// its hit points with an attacker, or a listed enemy attacking it.
fn in_danger(world: &World<'_>, sub: &SubGroup, unit: &Unit, role: Role) -> bool {
    let hunted = || {
        sub.listed()
            .iter()
            .filter_map(|id| world.unit(*id))
            .any(|enemy| enemy.id != unit.id && groups::aims_at(enemy, unit.id))
    };
    let hurt = share(world, unit) < 0.25f32 && (unit.attacker.is_some() || hunted());
    let danger = hurt || (role == Role::Hero && hero_retreats(world, sub, unit));
    assert!(!hurt || danger, "hurt is danger");
    assert!(usize::from(sub.enemy_count) <= groups::ENEMIES_MAX, "a bounded list");
    danger
}

/// Any member's `IsInDanger` (slot 12): a caster's or hero's own, or the base's.
pub(super) fn endangered(world: &World<'_>, sub: &SubGroup, id: u32) -> bool {
    let Some(unit) = world.unit(id) else { return false };
    let danger = match role(world, unit) {
        Some(role) => in_danger(world, sub, unit, role),
        None => groups::in_danger(world, sub, id),
    };
    assert!(unit.id == id, "the unit asked for");
    assert!(sub.carrier == 0, "land's: a transport's unit has its own");
    danger
}

/// Whether a listed enemy that can hurt `unit` stands within `near` squared tiles, or within
/// twice its range (compared with the square, as read).
fn threatens(world: &World<'_>, unit: &Unit, enemy: &Unit, near: f32) -> bool {
    if !hurts(world, enemy, unit) {
        return false;
    }
    let away = squared(unit, enemy);
    let range = world.kind(enemy.owner, enemy.class).range;
    let threat = away <= near || away <= X87::load(range) + range;
    assert!(near > 0.0, "a distance");
    assert!(!threat || away >= 0.0, "a square");
    threat
}

/// The hero's `ShouldRetreat` (00407089): under a quarter of its hit points with a threatening
/// enemy listed.
fn hero_retreats(world: &World<'_>, sub: &SubGroup, unit: &Unit) -> bool {
    let hurt = share(world, unit) < HERO_SHARE;
    let retreats = hurt
        && sub
            .listed()
            .iter()
            .filter_map(|id| world.unit(*id))
            .any(|enemy| threatens(world, unit, enemy, HERO_NEAR_SQUARED));
    assert!(!retreats || hurt, "only the hurt");
    assert!(!retreats || sub.enemy_count > 0, "only from an enemy");
    retreats
}

/// `ShouldRetreat` (slot 29; 0040c74f, the hero's 00407089). A caster that could cast stays: the
/// analyzers are walked in the class's order, a flagged one (its last score was too low) losing
/// its flag and being passed over, and the first ready one ends the test. Then, with a listed
/// enemy threatening it, an unarmed caster retreats; one that can fight back retreats hurt
/// (at 0.4 of its hit points, or at 1 less its courage) when the enemy attacking it counters
/// it, hits harder, or hits as hard with more hit points, the last such enemy examined (the
/// list's first) deciding.
fn should_retreat(world: &World<'_>, sub: &SubGroup, member: &mut Member, role: Role) -> bool {
    let Some(unit) = world.unit(member.id).copied() else { return false };
    if role == Role::Hero {
        return hero_retreats(world, sub, &unit);
    }
    let scene = scene_of(world, sub, member, &unit, role);
    for (place, _, analyzer) in analyzers(world, &unit, role) {
        if member.skips >> place & 1 == 1 {
            member.skips &= !(1 << place);
        } else if analyzer.ready(world, &scene) {
            return false;
        }
    }
    let attack = world.kind(unit.owner, unit.class).attack;
    let (mut threatened, mut armed) = (false, attack != 0.0);
    for enemy in sub.listed().iter().rev().filter_map(|id| world.unit(*id)) {
        if threatens(world, &unit, enemy, NEAR_SQUARED) {
            threatened = true;
            if hurts(world, &unit, enemy) {
                armed = true;
                break;
            }
            armed = false;
        }
    }
    if !threatened || !armed {
        return threatened;
    }
    let left = share(world, &unit);
    if left > HURT_SHARE && left > X87::load(1.0) - member.courage.value() {
        return false;
    }
    let mut retreats = false;
    for enemy in sub.listed().iter().rev().filter_map(|id| world.unit(*id)) {
        let aims = matches!(enemy.goal.target, Target::Unit { id, .. } if id == unit.id);
        if !aims || !hurts(world, enemy, &unit) {
            continue;
        }
        let theirs = world.kind(enemy.owner, enemy.class).attack;
        retreats = counters(world, unit.class, enemy.class)
            || attack < theirs
            || (theirs.to_bits() == attack.to_bits() && unit.hit_points < enemy.hit_points);
    }
    assert!(threatened, "from an enemy");
    assert!(role != Role::Hero, "a hero has its own");
    retreats
}

/// What the analyzers read of the caster's record.
fn scene_of<'s>(
    world: &World<'_>,
    sub: &'s SubGroup,
    member: &Member,
    unit: &Unit,
    role: Role,
) -> Scene<'s> {
    let danger = in_danger(world, sub, unit, role);
    assert_eq!(unit.id, member.id, "the member's unit");
    assert!(sub.members.len() <= groups::MEMBERS_MAX, "a bounded sub-group");
    Scene { caster: *unit, boldness: member.boldness.value(), danger, sub }
}

/// The cast order `unit` follows (`+0x1ec`, a goal of type 11): the power's `dbcalamity`
/// position and the goal's tile.
fn cast_order(unit: &Unit) -> Option<(u8, (u16, u16))> {
    let order = match unit.order_goal().target {
        Target::Cast { x, y, power, .. } => Some((power, (x, y))),
        _ => None,
    };
    assert!(order.is_none() || unit.order_goal().is_some(), "an order");
    assert!(order.is_none_or(|(power, _)| power != u8::MAX), "a position");
    order
}

/// `IsCurrentCastValid` (slot 31, 0040bf71): the unit's cast order can still be cast at the
/// point it aims at now. The goal's slot 10 (0060e80b) asks nothing of its target, so a cast at
/// one that died stands until the body is deleted.
fn cast_valid(world: &World<'_>, unit: &Unit) -> bool {
    let Target::Cast { target, power, .. } = unit.order_goal().target else { return false };
    let Some(class) = world.calamity_class(power).filter(|c| c.kind != 0) else { return false };
    let mut aiming = *unit;
    aiming.goal = unit.order_goal();
    let Some((x, y)) = world.cast_point_after(&aiming) else { return false };
    let tile = (X87::load(x).truncate(), X87::load(y).truncate());
    let aimed = Some(target).filter(|id| *id != crate::behavior::casts::NO_TARGET);
    let valid = castable(world, unit, class, (tile, aimed));
    assert!(!valid || unit.mana >= class.cost, "the cost held");
    assert!(!valid || tile.0 >= 0 && tile.1 >= 0, "a tile of the map");
    valid
}

/// Condition 1 (slot 20): the cast is still valid; a hero whose order is no cast asks the base,
/// whether its target stands (00407167).
fn aimed(world: &World<'_>, member: &Member, unit: &Unit, role: Role) -> bool {
    let casting = cast_order(unit).is_some();
    let aimed = if role == Role::Hero && !casting {
        groups::standing(world, member.target)
    } else {
        cast_valid(world, unit)
    };
    assert!(!aimed || casting || role == Role::Hero, "only a hero aims otherwise");
    assert_eq!(unit.id, member.id, "the member's unit");
    aimed
}

/// `UpdateTarget` (slot 5, 0040c03c): every ready analyzer evaluated in the class's order, the
/// best above 0 (the first of equals) cast unless the current cast stands: the same power at
/// the same tile, or another within 2.59 times the score it has now (or with none). Whether a
/// cast was decided on, refused or not.
fn cast_best(world: &mut World<'_>, step: &mut Step, sub: &SubGroup, member: &mut Member) -> bool {
    let Some(unit) = world.unit(member.id).copied() else { return false };
    let Some(role) = role(world, &unit) else { return false };
    if unit.mana == 0 || !unit.alive {
        return false;
    }
    let scene = scene_of(world, sub, member, &unit, role);
    let current = cast_order(&unit).filter(|_| cast_valid(world, &unit));
    let mut best: Option<(u8, Choice)> = None;
    let mut standing = None;
    for (place, position, analyzer) in analyzers(world, &unit, role) {
        if !analyzer.ready(world, &scene) {
            continue;
        }
        let mut skip = member.skips >> place & 1 == 1;
        let found = analyzer.evaluate(world, &scene, &mut skip);
        member.skips = member.skips & !(1 << place) | u16::from(skip) << place;
        let Some(choice) = found else { continue };
        if current.is_some_and(|(power, _)| power == position) && standing.is_none() {
            standing = Some(choice.score);
        }
        if best.is_none_or(|(_, held)| choice.score > held.score) {
            best = Some((position, choice));
        }
    }
    let Some((position, choice)) = best else { return false };
    let kept = match current {
        Some((power, tile)) if power == position => tile == choice.tile,
        Some(_) => standing.is_none_or(|s| X87::load(s) * SWITCH_FACTOR >= choice.score),
        None => false,
    };
    if kept {
        return false;
    }
    if groups::available(world, step.player, unit.id) && !unit.frozen && unit.hit_points > 0 {
        let index = world.index_of(unit.id).expect("a living unit");
        if world.order_cast_goal(index, choice.target, choice.tile, position) {
            step.orders += 1;
        }
    }
    assert!(choice.score > 0.0, "a score above 0");
    assert!(world.calamity_class(position).is_some(), "a power the port runs");
    true
}

/// State 300's entry (0040c34c): the target, then the retry. A cyber or a hero that cast
/// nothing attacks as the base does when its script has AttackEnemyUnit (00408d37).
pub(super) fn enter_attack(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &SubGroup,
    member: &mut Member,
) {
    let cast = cast_best(world, step, sub, member);
    let fights = world.unit(member.id).is_some_and(|u| {
        matches!(role(world, u), Some(Role::Cyber | Role::Hero))
            && world.table(u).is_some_and(|t| t.action(ATTACK_ENEMY_UNIT).is_some())
    });
    if !cast && fights {
        groups::update_target(world, step, sub, member);
    }
    member.retarget_ms = step.now.saturating_add(world.random_integer(RETRY_MS.0, RETRY_MS.1));
    assert!(member.retarget_ms > step.now, "a retry ahead");
    assert_eq!(member.state, groups::UNIT_ATTACK, "in 300");
}

/// AttackEnemyUnit (0x7e0).
const ATTACK_ENEMY_UNIT: u16 = 2016;

/// `UpdateState` for a caster in 300 or 905 (the module's notes).
pub(super) fn update(
    world: &mut World<'_>,
    step: &mut Step,
    sub: &mut SubGroup,
    member: &mut Member,
    role: Role,
) {
    let Some(unit) = world.unit(member.id).copied() else { return };
    let caster = [groups::UNIT_ATTACK, groups::UNIT_RETREAT];
    assert!(caster.contains(&member.state), "the caster's own states");
    if sub.enemy_count == 0 {
        groups::enter_member(world, step, sub, member, groups::UNIT_IDLE);
        return;
    }
    if member.state == groups::UNIT_RETREAT {
        let next = if !should_retreat(world, sub, member, role) {
            Some(groups::UNIT_LOOK)
        } else {
            groups::short_path(world, member.id).then_some(groups::UNIT_RETREAT)
        };
        if let Some(state) = next {
            groups::enter_member(world, step, sub, member, state);
        }
        return;
    }
    // The cyber asks whether to retreat before it looks again, the others after.
    if role == Role::Cyber && should_retreat(world, sub, member, role) {
        groups::enter_member(world, step, sub, member, groups::UNIT_RETREAT);
        return;
    }
    // Either ends the update (0040c68c: `bl`, set by both, is tested again after `SetState`).
    if !aimed(world, member, &unit, role) || in_danger(world, sub, &unit, role) {
        groups::enter_member(world, step, sub, member, groups::UNIT_LOOK);
        return;
    }
    if role != Role::Cyber && should_retreat(world, sub, member, role) {
        groups::enter_member(world, step, sub, member, groups::UNIT_RETREAT);
    } else if step.now >= member.retarget_ms {
        groups::enter_member(world, step, sub, member, groups::UNIT_ATTACK);
    }
    assert!(sub.members.len() <= groups::MEMBERS_MAX, "a bounded sub-group");
}

/// What becomes of a computer player's caster whose cast is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum AfterCast {
    /// No attack group holds it as a caster: it goes Idle.
    Idle,
    /// It stays where it is: no tile was found.
    Stay,
    /// It walks to this point.
    Walk(f32, f32),
}

/// `Reposition` (slot 32, 0040c390) for the unit at `index`, the cast goal still its own: the
/// angle from the cast's point to the unit turned by `U(-20, 20)` hundredths of a turn, then up
/// to 13 tries at a distance `U(4, 12)` along it, the first on the map and in the unit's own
/// land group ([`World::path_area_groups`]).
pub(crate) fn reposition(world: &mut World<'_>, index: u32) -> AfterCast {
    let unit = world.units()[crate::map::index(index)];
    let held = world.groups.views(unit.owner).any(|(_, sub)| sub.has_member(unit.id));
    if !held || role(world, &unit).is_none() {
        return AfterCast::Idle;
    }
    let Some(from) = world.cast_point_after(&unit) else { return AfterCast::Stay };
    let angle = groups::angle_to_point(from, (unit.x, unit.y));
    let angle = groups::turn_randomly(world, angle, STEP_TURN);
    let home = unit.tile();
    let body = world.path_area_groups(home).1;
    for _ in 0..STEP_TRIES {
        let distance = world.random_range(STEP_TILES.0, STEP_TILES.1);
        let (x, y) = groups::along(angle, distance, (unit.x, unit.y));
        let tile = (X87::load(x).truncate(), X87::load(y).truncate());
        let (Ok(tx), Ok(ty)) = (u32::try_from(tile.0), u32::try_from(tile.1)) else { continue };
        let side = world.map().side();
        if tx < side && ty < side && world.path_area_groups((tx, ty)).1 == body {
            // Under a tile past the map's edge truncates to tile 0 as well (`_ftol`): the port
            // walks to the edge itself **[port]**.
            return AfterCast::Walk(x.max(0.0), y.max(0.0));
        }
    }
    assert!(unit.alive, "the living walk");
    AfterCast::Stay
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::analyzers::{Analyzer, Kind, Scene, crowds, makeup};
    use super::super::groups::{self, Member, SubGroup, tests::step};
    use super::{
        AfterCast, Role, enter_attack, record_kind, reposition, role, should_retreat, update,
    };
    use crate::behavior::casts::tests::{power, with_caster};
    use crate::behavior::{Point, Target, action};
    use crate::calamity::KIND_MORALE;
    use crate::computer::groups::Head;
    use crate::world::World;
    use crate::world::tests::Fixture;

    /// The battle cry's position, one the morale analyzer judges.
    const CRY: u8 = 14;

    /// The number each class's record is saved by, which the original's load makes it by.
    #[test]
    fn a_record_s_number_is_its_factory_s() {
        // The unit class, the unit kind, whether it is in the cyber set and whether it casts.
        let kinds = [
            ((5, 0, false, false), 0),
            ((5, 27, false, true), 9),
            ((5, 0, true, true), 10),
            ((13, 0, true, false), 7),
            ((13, 34, false, false), 0),
            ((16, 0, false, false), 4),
            ((4, 0, false, false), 5),
            ((4, 15, false, false), 2),
            ((7, 0, false, false), 11),
            ((3, 14, false, false), 1),
            ((3, 0, false, false), 3),
        ];
        for ((unit_class, unit_kind, cyber, casts), number) in kinds {
            let mut fixture = Fixture::new();
            fixture.sets = std::vec![[0; crate::effects::SET_WORDS]; 146];
            fixture.sets[56][0] = u64::from(cyber) << 4;
            let class = &mut fixture.classes[4];
            (class.unit_class, class.unit_kind) = (unit_class, unit_kind);
            class.casts_powers = casts;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 4, 5.5, 6.5, None).unwrap();
            let unit = *world.unit(id).unwrap();
            assert_eq!(record_kind(&world, &unit), number, "unit class {unit_class}");
        }
    }

    /// The fighter a caster with the fixture's one power, a hero or a cyber (set 56), facing
    /// units and buildings (unit class 2) the power affects, with no ammunition that hurts.
    fn caster(cyber: bool) -> impl FnOnce(&mut Fixture) {
        move |fixture| {
            let power = u16::try_from(fixture.techs.len() - 1).unwrap();
            let caster = &mut fixture.classes[1];
            (caster.casts_powers, caster.powers[0], caster.power_count) = (true, power, 1);
            caster.ammo_type = -1;
            caster.unit_kind = if cyber { 0 } else { 27 };
            fixture.classes[4].unit_class = 2;
            fixture.sets[56][0] = u64::from(cyber) << 1;
            fixture.sets[86][0] |= 1 << 4;
        }
    }

    /// Player 1's caster alone in a land sub-group that lists player 2's `at`, scanned.
    fn sub_of(world: &mut World<'_>, at: &[(f32, f32)]) -> (u32, SubGroup) {
        let caster = world.spawn(1, 1, 10.5, 10.5, None).unwrap();
        let mut sub = SubGroup::crew(Head::EMPTY, 1);
        sub.members[0] = Member { id: caster, state: groups::UNIT_ATTACK, ..Member::default() };
        for (place, (x, y)) in at.iter().enumerate() {
            sub.enemies[place] = world.spawn(2, 2, *x, *y, None).unwrap();
            sub.enemy_count += 1;
        }
        sub.crowds = crowds(world, sub.listed());
        sub.makeup = makeup(world, sub.listed());
        (caster, sub)
    }

    /// A hero entering 300 casts its battle cry on the listed enemy most worth it, the one that
    /// has killed (5 kills are worth 0.3), and looks again 10 to 20 s on; cast again at once, it
    /// keeps its order. Its cast done, `Reposition` walks it 4 to 12 tiles away. Twice, the same
    /// game.
    #[test]
    fn a_hero_casts_at_the_worthiest_and_steps_away() {
        let run = || {
            with_caster(power(KIND_MORALE), CRY, caster(false), |world| {
                let at = [(14.5, 10.5), (15.5, 10.5), (17.5, 10.5)];
                let (caster, mut sub) = sub_of(world, &at);
                assert_eq!(sub.crowds[..3], [1, 1, 0], "the first two a tile apart");
                let killer = sub.enemies[1];
                let index = world.index_of(killer).unwrap();
                world.unit_mut(index).kills = 5;
                assert_eq!(role(world, world.unit(caster).unwrap()), Some(Role::Hero));
                let mut step = step(0, 1000);
                let mut member = sub.members[0];
                enter_attack(world, &mut step, &sub, &mut member);
                let order = world.unit(caster).unwrap().order_goal().target;
                let Target::Cast { target, x, y, power } = order else { panic!("{order:?}") };
                assert_eq!((target, (x, y), power), (killer, (15, 10), CRY), "at the killer");
                assert!((11_000..=21_000).contains(&member.retarget_ms), "the retry");
                assert_eq!(step.orders, 1, "one order");
                enter_attack(world, &mut step, &sub, &mut member);
                assert_eq!(step.orders, 1, "the same cast stands");

                sub.members[0] = member;
                world.groups.put((1, 0, 0), &sub);
                let index = world.index_of(caster).unwrap();
                let AfterCast::Walk(x, y) = reposition(world, index) else { panic!("no step") };
                let away = (x - 10.5) * (x - 10.5) + (y - 10.5) * (y - 10.5);
                assert!((15.9..=144.1).contains(&away), "{x} {y}");
                assert!(x < 14.5, "away from the cast: {x}");
                // The target killed since, it is still stepped away from, with the same draws.
                let killed = world.index_of(killer).unwrap();
                world.unit_mut(killed).alive = false;
                let before = world.random_state();
                let AfterCast::Walk(..) = reposition(world, index) else { panic!("no step") };
                assert_ne!(world.random_state(), before, "its turn and distance drawn");
                world.unit_mut(killed).alive = true;
                world.groups.put((1, 0, 0), &SubGroup::default());
                assert_eq!(reposition(world, index), AfterCast::Idle, "in no group");
                (world.checksum(), world.random_state(), x.to_bits(), y.to_bits())
            })
        };
        assert_eq!(run(), run(), "the same game twice");
    }

    /// A caster's own `CanAttackTarget` asks analyzers that its record's first update builds: until
    /// then (its next time still 0) a caster whose ammunition hurts nothing can attack nobody,
    /// so its sub-group's first scan drops every enemy; after it, whoever its power affects.
    #[test]
    fn a_caster_not_yet_updated_can_attack_nobody() {
        use super::super::breach::can_attack;
        with_caster(power(KIND_MORALE), CRY, caster(false), |world| {
            let (_, sub) = sub_of(world, &[(14.5, 10.5)]);
            let mut member = sub.members[0];
            assert_eq!(member.due_ms, 0, "a record as it is made");
            assert!(!can_attack(world, &member, sub.enemies[0]), "no analyzers yet");
            member.due_ms = 1000;
            assert!(can_attack(world, &member, sub.enemies[0]), "its power affects it");
        });
    }

    /// A computer player's caster entering PostCalamityFlee takes the step as a location goal at
    /// the exact point.
    #[test]
    fn post_calamity_flee_hands_the_caster_back() {
        with_caster(power(KIND_MORALE), CRY, caster(false), |world| {
            let (caster, sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
            let mut member = sub.members[0];
            enter_attack(world, &mut step(0, 1000), &sub, &mut member);
            world.groups.put((1, 0, 0), &sub);
            let attributes =
                [crate::computer::Attribute::default(); crate::computer::ATTRIBUTE_COUNT];
            let roster = crate::computer::Roster {
                citizen: 2,
                town_center: 4,
                house: None,
                barracks: None,
                soldiers: [None; 4],
            };
            let easy = crate::computer::Difficulty::Medium;
            let computers =
                crate::computer::Computers::new(world, 1 << 1, &attributes, roster, easy);
            world.computer_state.players[1] = Some(computers.computer(world, 1));
            let index = world.index_of(caster).unwrap();
            world.enter(index, 2029);
            let unit = *world.unit(caster).unwrap();
            assert_eq!(unit.action, action::PREPARE_TO_MOVE, "on its way");
            let walks = matches!(
                unit.order_goal().target,
                Target::Location { point: Point::Exact { .. }, .. }
            );
            assert!(walks, "{:?}", unit.order_goal());
        });
    }

    /// `ShouldRetreat`: a cyber that could cast stays, unless its analyzer is flagged, which
    /// costs the flag; without power, unarmed and with an enemy that can hurt it 3 tiles away it
    /// retreats, and 10 tiles away it does not. A hero retreats only under a quarter of its hit
    /// points. Unable to cast, a caster in 300 looks again (800), and in 905 pulls back again.
    #[test]
    fn casters_retreat_when_threatened_and_spent() {
        with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
            let (caster, sub) = sub_of(world, &[(13.5, 10.5), (13.5, 12.5)]);
            let mut member = sub.members[0];
            assert_eq!(role(world, world.unit(caster).unwrap()), Some(Role::Cyber));
            assert!(!should_retreat(world, &sub, &mut member, Role::Cyber), "it can cast");
            member.skips = 1;
            assert!(should_retreat(world, &sub, &mut member, Role::Cyber), "passed over");
            assert_eq!(member.skips, 0, "once");
            let index = world.index_of(caster).unwrap();
            world.unit_mut(index).mana = 0;
            assert!(should_retreat(world, &sub, &mut member, Role::Cyber), "spent");
            assert!(!should_retreat(world, &sub, &mut member, Role::Hero), "a healthy hero");
            world.unit_mut(index).hit_points = 10;
            assert!(should_retreat(world, &sub, &mut member, Role::Hero), "a hurt one");
            let mut sub = sub;
            let mut step = step(0, 1000);
            update(world, &mut step, &mut sub, &mut member, Role::Cyber);
            assert_eq!(member.state, groups::UNIT_RETREAT, "the cyber asks first");
            update(world, &mut step, &mut sub, &mut member, Role::Cyber);
            assert_eq!(member.state, groups::UNIT_RETREAT, "still threatened");
            sub.enemy_count = 0;
            update(world, &mut step, &mut sub, &mut member, Role::Cyber);
            assert_eq!(member.state, groups::UNIT_IDLE, "no enemy");
        });
        with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
            let (_, mut sub) = sub_of(world, &[(17.5, 10.5)]);
            let mut member = sub.members[0];
            member.skips = 1;
            assert!(!should_retreat(world, &sub, &mut member, Role::Cyber), "far away");
            member.skips = 1;
            update(world, &mut step(0, 1000), &mut sub, &mut member, Role::Cyber);
            assert_eq!(member.state, groups::UNIT_LOOK, "no cast to wait for");
        });
    }

    /// A cast at a unit that has died since still stands, on a place or on the unit: the caster
    /// waits out its retry and weighs its powers again, drawing the next wait, where one whose
    /// cast fell would only look again (NeoEE, powers 908, tick 44006: a hurricane at a unit
    /// killed that tick).
    #[test]
    fn a_cast_at_one_that_died_still_stands() {
        for kind in [crate::calamity::KIND_HURRICANE, KIND_MORALE] {
            with_caster(power(kind), CRY, caster(true), |world| {
                let (caster, mut sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
                let mut member = sub.members[0];
                let (index, victim) = (world.index_of(caster).unwrap(), sub.enemies[0]);
                assert!(world.order_cast_goal(index, victim, (14, 10), CRY), "cast");
                let killed = world.index_of(victim).unwrap();
                let before = super::cast_valid(world, world.unit(caster).unwrap());
                let body = world.unit_mut(killed);
                (body.alive, body.hit_points) = (false, 0);
                assert!(before, "power {kind} at a living unit");
                let after = super::cast_valid(world, world.unit(caster).unwrap());
                assert!(after, "power {kind} at a body");
                (sub.enemies[0], sub.enemy_count) = (sub.enemies[1], 1);
                (sub.crowds, sub.makeup) =
                    (crowds(world, sub.listed()), makeup(world, sub.listed()));
                (member.state, member.retarget_ms) = (groups::UNIT_ATTACK, 0);
                let drawn = world.random_state();
                update(world, &mut step(0, 1000), &mut sub, &mut member, Role::Cyber);
                assert_eq!(member.state, groups::UNIT_ATTACK, "power {kind}: not looking again");
                assert!(member.retarget_ms >= 11_000, "the next wait");
                assert_ne!(world.random_state(), drawn, "drawn");
            });
        }
    }

    /// A power cast on units at one that has died stands while its body lies, and falls once the
    /// body is deleted: the id finds nobody then (0053b889, 004afd31; NeoEE, rich game 3009, tick
    /// 20573: Fire at a building site its owner had deleted).
    #[test]
    fn a_cast_at_a_deleted_one_falls() {
        with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
            let (caster, sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
            let (index, victim) = (world.index_of(caster).unwrap(), sub.enemies[0]);
            assert!(world.order_cast_goal(index, victim, (14, 10), CRY), "cast");
            let killed = world.index_of(victim).unwrap();
            let body = world.unit_mut(killed);
            (body.alive, body.hit_points) = (false, 0);
            assert!(super::cast_valid(world, world.unit(caster).unwrap()), "at a body");
            world.unit_mut(killed).deleted = true;
            assert!(!super::cast_valid(world, world.unit(caster).unwrap()), "at nobody");
        });
    }

    /// A cast at a unit that has since gone inside another falls: the goal's point is off the
    /// map (NeoEE, a party game of 2026-12-23, after tick 32,964).
    #[test]
    fn a_cast_at_one_gone_inside_falls() {
        with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
            let (caster, sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
            let (index, victim) = (world.index_of(caster).unwrap(), sub.enemies[0]);
            assert!(world.order_cast_goal(index, victim, (14, 10), CRY), "cast");
            assert!(super::cast_valid(world, world.unit(caster).unwrap()), "in the open");
            let inside = world.index_of(victim).unwrap();
            world.unit_mut(inside).held = true;
            assert!(!super::cast_valid(world, world.unit(caster).unwrap()), "inside");
        });
    }

    /// A caster in danger (under a quarter of its hit points with an attacker) while its cast
    /// still stands goes to 800 and no further (0040c68c, 00408e1d): nothing is cast again and
    /// nothing drawn in that update, for a cyber, which here could still cast and so stays.
    #[test]
    fn a_caster_in_danger_only_looks_again() {
        with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
            let (caster, mut sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
            let mut member = sub.members[0];
            let mut step = step(0, 1000);
            enter_attack(world, &mut step, &sub, &mut member);
            let cast = world.unit(caster).unwrap().order_goal().target;
            assert!(matches!(cast, Target::Cast { .. }), "{cast:?}");
            (member.state, member.retarget_ms) = (groups::UNIT_ATTACK, 0);
            let (index, enemy) = (world.index_of(caster).unwrap(), sub.enemies[0]);
            (world.unit_mut(index).hit_points, world.unit_mut(index).attacker) = (1, Some(enemy));
            let before = world.random_state();
            update(world, &mut step, &mut sub, &mut member, Role::Cyber);
            assert_eq!(member.state, groups::UNIT_LOOK, "looks again");
            assert_eq!(world.random_state(), before, "no draw");
            assert_eq!(step.orders, 1, "no second order");
        });
    }

    /// Time Warp and the morale powers think more of an enemy whose attack order is at a unit of
    /// the sub-group (0045cf87): 0.13 and 0.18 at the caster itself, 0.2 and 0.23 at a marked
    /// member, nothing at a plain one (0040736f, 0040ba0d), against 0.04 and 0.06 a kill of
    /// another enemy (NeoEE, deathmatch 1145, tick 16261).
    #[test]
    fn an_enemy_attacking_the_sub_group_is_worth_more() {
        // The power, whether the one attacked is the caster or marked, the other's kills, and
        // whether the attacker is still the worthiest.
        let cases = [
            (Kind::TimeWarp, true, false, 3, true),
            (Kind::TimeWarp, true, false, 4, false),
            (Kind::TimeWarp, false, true, 4, true),
            (Kind::TimeWarp, false, true, 6, false),
            (Kind::TimeWarp, false, false, 1, false),
            (Kind::Morale, true, false, 2, true),
            (Kind::Morale, true, false, 4, false),
            (Kind::Morale, false, true, 3, true),
            (Kind::Morale, false, true, 4, false),
            (Kind::Morale, false, false, 1, false),
        ];
        for (kind, own, marked, kills, wins) in cases {
            with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
                let (caster, mut sub) = sub_of(world, &[(14.5, 10.5), (15.5, 10.5)]);
                let mate = world.spawn(1, 1, 8.5, 10.5, None).unwrap();
                sub.resize(2);
                sub.members[1] = Member { id: mate, marked, ..Member::default() };
                let (attacker, killer) = (sub.enemies[0], sub.enemies[1]);
                let at = world.index_of(attacker).unwrap();
                let id = if own { caster } else { mate };
                world.unit_mut(at).goal.target = Target::Unit { id, tile: (10, 10) };
                let at = world.index_of(killer).unwrap();
                world.unit_mut(at).kills = kills;
                let caster = *world.unit(caster).unwrap();
                let scene = Scene { caster, boldness: 0.5, danger: false, sub: &sub };
                let analyzer = Analyzer { kind, power: *world.calamity_class(CRY).unwrap() };
                let found = analyzer.evaluate(world, &scene, &mut false).expect("a target");
                let worthiest = if wins { attacker } else { killer };
                assert_eq!(found.target, worthiest, "{kind:?} {own} {marked} {kills}");
            });
        }
    }

    /// Every analyzer on a mixed list (three units, two of them together, and a building): each
    /// draws, aims at a listed enemy (Teleport and the Shield Battery at a unit of the
    /// sub-group), and gives the same twice. Fire's score is its draw times `1 + 0.75 c` with one
    /// neighbour each.
    #[test]
    fn every_analyzer_scores() {
        use Kind::{
            AntiMatter, Earthquake, Famine, Fire, Hurricane, Inferno, Morale, NanoVirus, Plague,
            Shield, Teleport, TimeWarp, Volcano,
        };
        for kind in [
            Earthquake, Hurricane, Plague, Famine, Volcano, Fire, Morale, Shield, TimeWarp,
            Teleport, Inferno, AntiMatter, NanoVirus,
        ] {
            let run = || {
                with_caster(power(KIND_MORALE), CRY, caster(true), |world| {
                    let at = [(14.5, 10.5), (15.5, 10.5), (17.5, 10.5)];
                    let (caster, mut sub) = sub_of(world, &at);
                    sub.enemies[3] = world.spawn(2, 4, 13.5, 14.5, None).unwrap();
                    sub.enemy_count = 4;
                    sub.crowds = crowds(world, sub.listed());
                    sub.makeup = makeup(world, sub.listed());
                    assert_eq!(sub.makeup[0], 1, "one building");
                    let caster = *world.unit(caster).unwrap();
                    let scene = Scene { caster, boldness: 0.5, danger: false, sub: &sub };
                    let power = *world.calamity_class(CRY).unwrap();
                    let analyzer = Analyzer { kind, power };
                    let before = world.random_state();
                    let mut skip = false;
                    let found = analyzer.evaluate(world, &scene, &mut skip);
                    assert_ne!(world.random_state(), before, "{kind:?} draws");
                    let listed = |id: u32| sub.listed().contains(&id) || id == caster.id;
                    assert!(found.is_none_or(|c| listed(c.target)), "{kind:?}: {found:?}");
                    (found, skip, world.random_state())
                })
            };
            let (found, skip, state) = run();
            assert_eq!((found, skip, state), run(), "{kind:?} twice");
            if kind == Fire {
                let score = found.expect("enemies to burn").score;
                assert!((0.75 * 1.75..=0.95 * 1.75).contains(&score), "{score}");
            }
            if [Earthquake, Volcano].contains(&kind) {
                let at = found.expect("a building").tile;
                assert_eq!(at, (12, 13), "{kind:?}: the building's corner");
            }
        }
    }
}
