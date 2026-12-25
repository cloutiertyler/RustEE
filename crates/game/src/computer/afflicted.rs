//! What the calamities' sick do in an attack sub-group, read in the decompilation and the
//! disassembly (`EECPAttackSubGroupUnit`; `notes/computer_players.md` 5.2.31). A contagion marks
//! the units it holds (`u+0x250`, [`World::afflictions`]: plague 1, famine 2, fire 4).
//!
//! - **The sick go among the enemy** (state 301): a marked unit that is attacking looks for a
//!   listed enemy it could infect ([`prey`]: slot 3, 00461ec5) and walks up to it (slots 1 and
//!   15, 00461827 and 00463eac), until that enemy falls, is carried, or stands where its own
//!   side's temple shields it (slot 19, 00464207).
//! - **The healthy step aside** (state 901): a unit within eight tiles of a marked enemy that
//!   could infect it ([`threatened`]: slot 28, 00463beb) runs for its player's nearest temple or
//!   away from the nearest such enemy ([`shelter`], the first half of `PullBack` 00462981).

use super::groups::{Step, SubGroup, UNIT_ATTACK, UNIT_IDLE, UNIT_INFECT, UNIT_SHUN};
use crate::behavior::Point;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The contagions' marks and the `dbcalamity` positions whose unit sets say whom each takes
/// (`IsTargetOfCalamityFlag_0061e45d`): the plague, the famine and the fire. It knows two more,
/// 8 (position 17) and 0x10 (position 19), which no calamity of the game's data sets.
const CONTAGIONS: [(u32, u8); 3] = [(1, 7), (2, 8), (4, 10)];
/// The temple's object (0x27), whose area shields from calamities (`EEGetAreaEffectBounds` 3).
const TEMPLE: u16 = 0x27;
const IMMUNITY: i32 = 3;
/// The last temple of the record within 16 tiles (`DAT_00827908`).
const TEMPLE_SQUARED: f32 = 256.0;
/// A marked enemy within eight tiles threatens (`DAT_00827920`).
const THREAT_SQUARED: f32 = 64.0;
/// Tries for a spot under the temple (`EEFOFindLocation`'s count).
const SPOT_TRIES: u32 = 15;

/// The contagions marked in `flags` that `unit` does not have and can catch
/// (`CollectCalamityFlagsTargetingUnit_005e9131`).
fn catches(world: &World<'_>, unit: &Unit, flags: u32) -> u32 {
    if flags == 0 {
        return 0;
    }
    let missing = flags & !world.afflictions(unit.id);
    let mut caught = 0;
    for (flag, position) in CONTAGIONS.into_iter().filter(|(flag, _)| missing & flag != 0) {
        let class = world.calamity_class(position);
        if class.is_some_and(|c| world.rules.catalog.in_set(c.unit_set, unit.class)) {
            caught |= flag;
        }
    }
    assert!(caught & !flags == 0, "only what is about");
    assert!(caught & !missing == 0, "nothing twice");
    caught
}

/// Whether an area on `unit`'s tile refuses `player`'s calamities
/// (`TileInAreaEffect_00663cba(3, …)`, [`World::immune_at`]).
fn shielded(world: &World<'_>, unit: &Unit, player: u8) -> bool {
    let size = world.class_of(unit).tile_size.clamp(1, 16);
    let (x, y) = unit.corner(size);
    let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
    assert!(u32::from(tile.0) <= unit.tile().0 || unit.off_map.is_some(), "its low corner");
    !unit.held && world.immune_at(tile, player)
}

/// `ScoreCalamityTargets_00461ec5` (slot 3): the listed enemy the marked `unit` goes among, or
/// none. From the list's last, those its own calamity could reach who lack a contagion it
/// carries. Unscored, the first of them (condition 301). Scored, each contagion they lack
/// draws: ten for each other enemy crowding them, 40 within five tiles, 20 within nine and 5
/// beyond, and `U(5, 25)`; the highest, the first scored of equals.
fn prey(world: &mut World<'_>, sub: &SubGroup, unit: &Unit, scored: bool) -> Option<u32> {
    let flags = world.afflictions(unit.id);
    let mut best: Option<(f32, u32)> = None;
    for at in (0..usize::from(sub.enemy_count)).rev() {
        let Some(enemy) = world.unit(sub.enemies[at]).copied() else { continue };
        let caught = catches(world, &enemy, flags);
        if caught == 0 || shielded(world, &enemy, unit.owner) {
            continue;
        }
        if !scored {
            return Some(enemy.id);
        }
        for _ in 0..caught.count_ones() {
            let crowd = (X87::load(f32::from(sub.crowds[at])) * 10.0f32).store();
            let squared = super::analyzers::squared(&enemy, unit);
            let near = if squared <= 25.0f32 {
                40.0f32
            } else if squared <= 81.0f32 {
                20.0
            } else {
                5.0
            };
            let worth = (X87::load(crowd) + near).store();
            let score = (world.random_range_unrounded(5.0, 25.0) + worth).store();
            if best.is_none_or(|(most, _)| score > most) {
                best = Some((score, enemy.id));
            }
        }
    }
    assert!(best.is_none() || scored, "only a score is kept");
    assert!(best.is_none_or(|(score, _)| score >= 10.0), "at least 5 and a draw of 5");
    best.map(|(_, id)| id)
}

/// Condition 902 (`IsThreatenedByAreaEffect_00463beb`, slot 28): the last scan found a marked
/// enemy (the makeup's `+0x2c`), and one of the list stands within eight tiles that could infect
/// `unit` where it stands.
fn threatened(world: &World<'_>, sub: &SubGroup, unit: &Unit) -> bool {
    let near = |enemy: &Unit| super::analyzers::squared(enemy, unit) <= THREAT_SQUARED;
    let threat = sub.afflicted
        && sub.listed().iter().rev().filter_map(|id| world.unit(*id)).any(|enemy| {
            let flags = world.afflictions(enemy.id);
            flags != 0
                && !shielded(world, unit, enemy.owner)
                && near(enemy)
                && catches(world, unit, flags) != 0
        });
    assert!(!threat || sub.afflicted, "the scan saw one");
    assert!(!threat || sub.enemy_count > 0, "by a listed enemy");
    threat
}

/// Condition 302 (`ShouldDropTarget`, slot 19, 00464207): the target is gone, dead or carried,
/// or the marked `unit`'s contagion cannot reach it where it stands.
fn dropped(world: &World<'_>, unit: &Unit, target: Option<u32>) -> bool {
    let Some(other) = target.and_then(|id| world.unit(id)) else { return true };
    let gone = !other.alive || other.hit_points == 0 || other.held;
    let safe = || world.afflictions(unit.id) != 0 && shielded(world, other, unit.owner);
    assert!(other.id != unit.id, "nobody hunts itself");
    let dropped = gone || safe();
    assert!(dropped || !other.held, "a target on the map");
    dropped
}

/// The state the unit `id` in `state` (300, 301 or 901) goes to for a calamity's sake, with
/// enemies listed (`UpdateState` 004637de): from 300, 301 when marked (condition 901) with prey
/// (301), else 901 when threatened (902). From 301, once its target is dropped, 301 again with
/// more prey, else 0. From 901, 301 with prey; marked and no longer threatened, 0; else once its
/// path is short (900), 901 again while threatened, else 0. `None` when nothing here moves it.
pub(super) fn next_state(
    world: &mut World<'_>,
    sub: &SubGroup,
    (id, state, target): (u32, u16, Option<u32>),
) -> Option<u16> {
    let unit = *world.unit(id)?;
    let marked = world.afflictions(id) != 0;
    if state == UNIT_INFECT && !dropped(world, &unit, target) {
        return None;
    }
    let hunts = marked && prey(world, sub, &unit, false).is_some();
    let next = match state {
        _ if hunts => Some(UNIT_INFECT),
        UNIT_ATTACK => threatened(world, sub, &unit).then_some(UNIT_SHUN),
        UNIT_INFECT => Some(UNIT_IDLE),
        _ if marked && !threatened(world, sub, &unit) => Some(UNIT_IDLE),
        _ if !super::groups::short_path(world, id) => None,
        _ if threatened(world, sub, &unit) => Some(UNIT_SHUN),
        _ => Some(UNIT_IDLE),
    };
    assert!([UNIT_ATTACK, UNIT_INFECT, UNIT_SHUN].contains(&state), "a state with escapes");
    assert!(next != Some(UNIT_INFECT) || marked, "only the sick infect");
    next
}

/// State 301's entry (`AcquireTarget` 00461827): the best prey becomes the target, and the unit
/// walks to its tile (`MoveToUnit` 00463eac without its flags: the tile's middle, not where its
/// path ends). With none the unit keeps what it had. Returns the new target.
pub(super) fn hunt(world: &mut World<'_>, step: &mut Step, sub: &SubGroup, id: u32) -> Option<u32> {
    let unit = *world.unit(id)?;
    let target = prey(world, sub, &unit, true)?;
    let enemy = *world.unit(target)?;
    if !enemy.held {
        let (x, y) = enemy.corner(world.class_of(&enemy).tile_size.clamp(1, 16));
        let tile = (u16::try_from(x).expect("on the map"), u16::try_from(y).expect("on the map"));
        let to = (tile, Point::Centre);
        let given = super::order_unit::walk(world, (step.player, id), to, false);
        step.orders += u32::from(given);
    }
    assert!(target != id, "nobody hunts itself");
    assert!(sub.listed().contains(&target), "a listed enemy");
    Some(target)
}

/// The first half of `PullBack` (00462981), state 901's alone: a spot under a temple of the
/// player's, else a step from the nearest listed enemy that could infect `unit`, through the
/// flee search (which goes a quarter turn aside, the original's slip). Whether the unit took it, which
/// one frozen does not (`OrderUnit` 0045cbea); otherwise the ordinary pull-back follows.
pub(super) fn shelter(world: &mut World<'_>, step: &mut Step, sub: &SubGroup, unit: &Unit) -> bool {
    assert!(unit.alive, "a member's unit");
    if let Some((tile, point)) = temple_spot(world, unit) {
        let to = (tile, point);
        let given = super::order_unit::walk(world, (step.player, unit.id), to, false);
        step.orders += u32::from(given);
        // Refused, the enemies below are tried all the same (00462bd5, 00462be7).
        if given {
            return true;
        }
    }
    // A multimap by the squared distance, the first kept of equals, filled from the list's last.
    let mut nearest: Option<(f32, (f32, f32))> = None;
    for enemy in sub.listed().iter().rev().filter_map(|id| world.unit(*id)) {
        if catches(world, unit, world.afflictions(enemy.id)) == 0 {
            continue;
        }
        let squared = super::analyzers::squared(enemy, unit).store();
        if nearest.is_none_or(|(least, _)| squared < least) {
            nearest = Some((squared, (enemy.x, enemy.y)));
        }
    }
    let Some((squared, from)) = nearest else { return false };
    let Some(found) = super::groups::flee(world, unit, from) else { return false };
    assert!(squared >= 0.0, "a square");
    // Refused too, the ordinary pull-back follows (00462dba, 00462dcc).
    super::groups::order_step(world, step, unit.id, found)
}

/// A spot in the box of the nearest temple's shield (`EEGetAreaEffectBounds` 00630a21: its tile
/// grown by the area's radius, rounded, never below 0), on the unit's own area of the map
/// (`EEFOFindLocation` 00633277, at most 15 tries of two draws, y first), each coordinate then
/// drawn `U(0.05, 0.95)` into the tile, y first. The temple must not stand on the unit's own
/// point, must share its area, and the *last* temple of the record, not the nearest, must lie
/// within 16 tiles: the original tests the distance it measured last.
fn temple_spot(world: &mut World<'_>, unit: &Unit) -> Option<((u16, u16), Point)> {
    let mut nearest: Option<(f32, u32)> = None;
    let mut last = 0.0f32;
    for temple in world.record(unit.owner, TEMPLE).filter_map(|id| world.unit(id)) {
        last = super::analyzers::squared(temple, unit).store();
        if nearest.is_none_or(|(least, _)| last < least) {
            nearest = Some((last, temple.id));
        }
    }
    let (_, temple) = nearest.filter(|(least, _)| *least != 0.0 && last <= TEMPLE_SQUARED)?;
    let temple = *world.unit(temple)?;
    spot_under(world, unit, &temple)
}

/// [`temple_spot`]'s spot under `temple`.
fn spot_under(world: &mut World<'_>, unit: &Unit, temple: &Unit) -> Option<((u16, u16), Point)> {
    let corner =
        |world: &World<'_>, of: &Unit| of.corner(world.class_of(of).tile_size.clamp(1, 16));
    let (middle, home) = (corner(world, temple), corner(world, unit));
    let home = world.area_at(home);
    if world.area_at(middle) != home {
        return None;
    }
    let areas = world.class_of(temple).area_effects;
    let shield = areas.into_iter().find_map(|id| {
        let area = usize::try_from(id).ok().and_then(|i| world.rules.catalog.areas.get(i));
        area.copied().filter(|a| a.kind == IMMUNITY)
    })?;
    let radius = world.effect_radius(shield, Some(temple)).store();
    let grown = rts_engine::scalar::round_ties_even(radius.clamp(0.0, 512.0));
    let (x, y) = (i32::try_from(middle.0).ok()?, i32::try_from(middle.1).ok()?);
    let area = (((x - grown).max(0), (y - grown).max(0)), (x + grown, y + grown));
    // A unit on no area (0) screens no tile out.
    let screen = |world: &World<'_>, tile| home == 0 || world.area_at(tile) == home;
    let tile = super::claim::find_location(world, area, SPOT_TRIES, screen)?;
    let into_y = world.random_range_unrounded(0.05, 0.95);
    let into_x = world.random_range_unrounded(0.05, 0.95);
    let at = ((into_x + f32::from(tile.0)).store(), (into_y + f32::from(tile.1)).store());
    assert!(at.0 >= f32::from(tile.0) && at.1 >= f32::from(tile.1), "inside the tile");
    assert!(i32::from(tile.0) <= x + grown && i32::from(tile.1) <= y + grown, "in the box");
    Some((tile, Point::exact(at.0, at.1, 0.0)))
}

#[cfg(test)]
mod tests {
    use crate::computer::groups::Head;
    extern crate std;
    use super::super::groups::{Member, SubGroup, UNIT_ATTACK, UNIT_IDLE, UNIT_INFECT, UNIT_SHUN};
    use super::super::groups::{enter_member, tests::step};
    use super::{next_state, shelter, spot_under};
    use crate::calamity::{Class, KIND_PLAGUE};
    use crate::units::Order;
    use crate::world::tests::Fixture;
    use std::vec;

    /// A map whose plague (position 7) takes classes 1 and 2, with player 1's and player 2's
    /// fighters in class 1 and a temple's shield (class 4, an area of kind 3 for allies).
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(32);
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 8];
        sets[3][0] = 0b110;
        fixture.sets = sets;
        let plague = Class {
            kind: KIND_PLAGUE,
            unit_set: 3,
            duration_milliseconds: 300_000,
            pulse_milliseconds: 3000,
            ..Class::default()
        };
        fixture.calamities = vec![Class::default(); 8];
        fixture.calamities[7] = plague;
        fixture.areas = vec![crate::effects::Area::default(); 2];
        fixture.areas[1] = crate::effects::Area {
            kind: 3,
            shape: 2,
            players: 2,
            unit_set: -1,
            amount: 0,
            radius: 4.0,
            range: 0,
        };
        fixture.classes[4].area_effects = [1, 0, 0, 0];
        fixture.players = 3;
        fixture
    }

    fn sub_of(member: u32, enemies: &[u32]) -> SubGroup {
        let mut sub = SubGroup::crew(Head { afflicted: true, ..Head::EMPTY }, 1);
        sub.members[0] = Member { id: member, state: UNIT_ATTACK, ..Member::default() };
        sub.enemies[..enemies.len()].copy_from_slice(enemies);
        sub.enemy_count = u16::try_from(enemies.len()).unwrap();
        sub
    }

    /// A sick enemy is converted: the new unit copies its marks (`CopyFrom` 005e979b), and the
    /// plague lets the dead old one go before the tick's end would put the new one in its place
    /// (004af19e). So the new unit is marked for good though no plague holds it, and its new
    /// owner's computer player sends it among those it could infect (NeoEE, fleet game 516,
    /// tick 22,695: 06000244 goes to state 301 with none of its hit points lost).
    #[test]
    fn a_converted_unit_keeps_the_mark_of_a_plague_it_no_longer_has() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let sick = world.spawn(2, 1, 30.5, 32.5, None).unwrap();
        let enemy = world.spawn(2, 1, 40.5, 32.5, None).unwrap();
        world.trigger_calamity(7, (30, 32), Some(sick));
        let index = world.index_of(sick).unwrap();
        let mine = world.convert(index, 1).expect("room for it");
        assert_eq!(world.afflictions(mine), 1, "copied");
        world.step();
        assert!(world.calamities()[0].afflicted().is_empty(), "the dead one let go");
        assert_eq!(world.afflictions(mine), 1, "and nothing clears the copy's mark");
        let sub = sub_of(mine, &[enemy]);
        let next = next_state(&mut world, &sub, (mine, UNIT_ATTACK, Some(enemy)));
        assert_eq!(next, Some(UNIT_INFECT), "it goes among them");
    }

    /// Two plagues hold one enemy, and the first ends: it clears the one mark they share
    /// (004aee38), so the enemy, sick still, counts as healthy, and a sick fighter that had
    /// nobody to infect goes for it. Read in the code alone: no recorded game shows it.
    #[test]
    fn the_first_of_two_plagues_to_end_clears_the_mark() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let me = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let enemy = world.spawn(2, 1, 40.5, 32.5, None).unwrap();
        for (tile, unit) in [((40, 32), enemy), ((40, 32), enemy), ((30, 32), me)] {
            world.trigger_calamity(7, tile, Some(unit));
        }
        let sub = sub_of(me, &[enemy]);
        assert_eq!((world.afflictions(me), world.afflictions(enemy)), (1, 1), "both are sick");
        let next = next_state(&mut world, &sub, (me, UNIT_ATTACK, Some(enemy)));
        assert_eq!(next, None, "nobody to infect");
        world.calamities[0].elapsed = 300_000.0;
        world.step();
        assert_eq!(world.calamities().len(), 2, "the first is over");
        assert_eq!(world.calamities()[0].afflicted(), &[enemy], "the second holds it still");
        assert_eq!((world.afflictions(me), world.afflictions(enemy)), (1, 0), "but no mark");
        let next = next_state(&mut world, &sub, (me, UNIT_ATTACK, Some(enemy)));
        assert_eq!(next, Some(UNIT_INFECT), "so it is prey");
    }

    /// A sick fighter leaves its attack for the crowded, nearer enemy that is not sick yet, and
    /// walks to its tile; when that enemy dies it takes the other, and with nobody left to
    /// infect it returns to 0.
    #[test]
    fn the_sick_go_among_the_enemy() {
        let mut fixture = fixture();
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let me = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let near = world.spawn(2, 1, 33.5, 32.5, None).unwrap();
        let far = world.spawn(2, 1, 42.5, 32.5, None).unwrap();
        let mut sub = sub_of(me, &[near, far]);
        sub.crowds[0] = 2;
        assert_eq!(next_state(&mut world, &sub, (me, UNIT_ATTACK, Some(far))), None, "healthy");
        world.trigger_calamity(7, (30, 32), Some(me));
        assert_eq!(world.afflictions(me), 1, "the plague's mark");
        let next = next_state(&mut world, &sub, (me, UNIT_ATTACK, Some(far)));
        assert_eq!(next, Some(UNIT_INFECT), "condition 301");
        let mut step = step(super::super::intelligence::LAND, 1000);
        let mut member = sub.members[0];
        enter_member(&mut world, &mut step, &mut sub, &mut member, UNIT_INFECT);
        assert_eq!(member.target, Some(near), "2 x 10 + 40 against 5, with at most 25 drawn");
        assert_eq!(world.unit(me).unwrap().order, Order::Move { goal: (33, 32) });
        assert_eq!(next_state(&mut world, &sub, (me, UNIT_INFECT, Some(near))), None, "stands");
        world.trigger_calamity(7, (33, 32), Some(near));
        world.trigger_calamity(7, (42, 32), Some(far));
        let gone = next_state(&mut world, &sub, (me, UNIT_INFECT, None));
        assert_eq!(gone, Some(UNIT_IDLE), "all have it");
    }

    /// A healthy fighter within eight tiles of a sick enemy leaves its attack for 901 and steps
    /// aside from it; nine tiles off, or with the scan's mark clear, it fights on. Sick itself,
    /// with the sick enemy alone, it is past both.
    #[test]
    fn the_healthy_step_away_from_the_sick() {
        let mut fixture = fixture();
        let mut world = fixture.world(9);
        world.set_war(1, 2, true);
        let me = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let away = world.spawn(1, 1, 22.5, 32.5, None).unwrap();
        let sick = world.spawn(2, 1, 33.5, 32.5, None).unwrap();
        world.trigger_calamity(7, (33, 32), Some(sick));
        let mut sub = sub_of(me, &[sick]);
        let next = |world: &mut _, sub: &SubGroup, id| next_state(world, sub, (id, 300, None));
        assert_eq!(next(&mut world, &sub, me), Some(UNIT_SHUN), "three tiles off");
        assert_eq!(next(&mut world, &sub, away), None, "eleven tiles off");
        sub.afflicted = false;
        assert_eq!(next(&mut world, &sub, me), None, "the scan saw none");
        sub.afflicted = true;
        let mut step = step(super::super::intelligence::LAND, 1000);
        let unit = *world.unit(me).unwrap();
        assert!(shelter(&mut world, &mut step, &sub, &unit), "sent");
        let Order::Move { goal } = world.unit(me).unwrap().order else { panic!("a move") };
        // `FindFleePoint` (005ec141) goes along `AngleToPoint`'s angle, a quarter turn from the
        // line away, turned by at most 18 hundredths: three to eight tiles up the map here.
        assert!((33..=40).contains(&goal.1), "to the side: {goal:?}");
        assert!((22..=38).contains(&goal.0), "at most eight tiles: {goal:?}");
        // Frozen, it refuses the step (0045cbea, `+0x33b`), and the ordinary pull-back is next.
        let index = world.index_of(me).unwrap();
        world.unit_mut(index).frozen = true;
        assert!(!shelter(&mut world, &mut step, &sub, &unit), "refused");
        world.unit_mut(index).frozen = false;
        world.trigger_calamity(7, (30, 32), Some(me));
        let both = next_state(&mut world, &sub, (me, UNIT_SHUN, None));
        assert_eq!(both, Some(UNIT_IDLE), "sick as well, nothing to fear");
    }

    /// The spot under a temple lies in the box of its shield, on the unit's area, at a point
    /// inside its tile; a building with no such area gives none.
    #[test]
    fn a_temple_takes_the_healthy_in() {
        let mut fixture = fixture();
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 30.5, 32.5, None).unwrap();
        let temple = world.spawn(1, 4, 36.5, 32.5, None).unwrap();
        let (me, temple) = (*world.unit(me).unwrap(), *world.unit(temple).unwrap());
        for _ in 0..20 {
            let (tile, point) = spot_under(&mut world, &me, &temple).expect("a spot");
            assert!(tile.0.abs_diff(36) <= 5 && tile.1.abs_diff(32) <= 5, "in the box: {tile:?}");
            let crate::behavior::Point::Exact { x, y, .. } = point else { panic!("exact") };
            let into = (f32::from_bits(x).fract(), f32::from_bits(y).fract());
            assert!((0.04..0.96).contains(&into.0) && (0.04..0.96).contains(&into.1));
        }
        assert!(spot_under(&mut world, &me, &me).is_none(), "no shield");
    }
}
