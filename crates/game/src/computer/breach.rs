//! A land attack sub-group's breach (state 2002, `notes/computer_players.md` 5.2.24): the
//! wall, gate or building on its way that it attacks, kept as the point `+0x234`, read in the
//! decompilation and the disassembly of the user's `Empire Earth.exe`.
//!
//! **The point** (slot 122, `PlanRouteAcrossSubsectors` 00449c96, which condition 1007 negates):
//! with no point, the next leg's (the route's front, `FUN_0044cd5e` on `+0x60`) when legs are
//! left, else none. The point's sub-sector and the units' (the position, slot 16 forced) must
//! both exist and differ. Unless the point's sub-sector holds a target (slot 140), a nearer one is
//! looked for: beside the units' sub-sector (`PointerListContains_0041e7c3` on its neighbours),
//! nothing when the link passes (`AreAIAreasLinked_0042eae8` with the members' mask, walls and
//! gates cleared: no corner records, or one with a side of an allowed kind), else the link's
//! corner records (`EEAIPathSubSector::GetLinks` of the units' sub-sector keyed by the point's,
//! from the last) give the first side holding a target whose other side is not of an allowed
//! kind other than a building, wall or gate; farther off, a breach search (`World::bounded_route`,
//! cap 10) from the units to the point's sub-sector centre is walked from its start: the first
//! sub-sector holding a target, or, where the route passes from one sub-sector into a neighbour,
//! a side of that link's corner records as above. The point found must then be on the map, seen
//! by the player (`TileIsVisibleToPlayer_0044e46e`) and inside the members' box grown by
//! `min(+0x198, 20)` with its low sides held at 0 (`InflateRect_0041da0d(r, 1)`,
//! `IntRectContainsPoint_0040ddc6`). The weights of both searches are fifteen 1.0s, entry 2 being
//! 0.0 when the mask allows water (`+0x166`); the `FillRouteWeights(0.0)` before is overwritten.
//!
//! **A target** (slot 140, `TileHasTargetBuilding_00448564`): a building, wall or gate sub-sector
//! (kinds 12 to 14) on whose centre tile a unit with hit points, in the tile's list order, is a
//! wall piece (`class+0x612`), a gate the player may not pass (`FUN_0042e9de`), or a blocking
//! building (`class+0x600`, its class's slot 21) whose foundation is begun (unit slot 22), and is
//! of a player the sub-group's is at war with.
//!
//! **Condition 5006** (`AreUnitsMostlyIdle_0044c5c9`): the members, from the last, with fewer
//! than seven waypoints left (`+0x8c`), or idle (action 5000), or in actions 9001 to 9005; of
//! more than four members at least 0.7 of them (an `f32` quotient, `DAT_00826c94`), else all.
//!
//! **Condition 5002** (`FindClosestReachablePoint_00446d69`): with a point whose coordinates are
//! both non-zero, the first list's enemies (from the last) standing on the point's tile or its
//! sub-sector; when a member (from the last) can attack one of them (slot 11 of
//! `EECPAttackSubGroupUnit`, `CanAttackTarget` 00463b0d: the target's class can be damaged, its
//! family's entry for the member's ammunition is not 0.0, and the member has not marked it
//! unreachable, `IsTargetMarkedUnreachable_005ec9bb` with 1) that it has not marked unreachable,
//! it holds; else, on a wall sub-sector, the point moves to the wall's tile nearest the units
//! (`U2DSparseArrayPointContainer::GetClosestPoint`), holding when it moved.
//!
//! **Condition 5007** (`PlanSubsectorRoute_0044a450`): false with no point; true until `+0x244`
//! has passed; then the goal is the first of the next three legs whose sub-sector exists and
//! holds no target, else the task's location; with the units' sub-sector and the goal's both
//! there and different, a breach search (cap 12) to the goal holds when the point's sub-sector is
//! on it holding a target, or is such a side of a link the route passes (the other side not of
//! an allowed kind as above); the check then waits 5 s more.
//!
//! Both searches go through slot 33 (0045bc05), which counts each with the commander's orders
//! (`+0x2c`, 0045bc49), as slot 94 counts a route query.
//!
//! The mask is the members' as slot 20 makes it now ([`super::land_route::mask`]). The original
//! reads its cache (`+0x164`), which slot 96 refreshes at every change that leaves a member, and
//! slot 94 only copies before widening (0044bc57's `memcpy`): a sub-group with nobody left, which
//! goes on searching until it is freed, has its last members'. A member's slot 11 is its own: a
//! caster's and a Priest's answer as theirs ([`can_attack`]).

use super::groups::SubGroup;
use crate::subsectors::{KINDS, SubSector, kind};
use crate::world::World;

/// The breach searches' caps (slot 33's third argument): slot 122's and condition 5007's.
const POINT_CAP: u32 = 10;
const CHECK_CAP: u32 = 12;
/// How long condition 5007 waits between its searches (`+0x244 = now + 0x1388`).
pub const CHECK_MS: u32 = 5000;
/// Condition 5006's share (`DAT_00826c94`, 0.7) over more than four members.
const IDLE_SHARE: f32 = 0.7;
const SHARED_FROM: usize = 5;
/// Fewer waypoints than this left count a member as idle (`+0x8c < 7`).
const FEW_WAYPOINTS: u32 = 7;
/// The idle action, and the actions above 9000 and below 0x232e that count as idle.
const IDLE_ACTION: u16 = 5000;
const IDLE_ACTIONS: core::ops::Range<u16> = 9001..0x232e;
/// The legs condition 5007 looks ahead (`min(+0x70, 3)`).
const LOOKAHEAD: usize = 3;
/// The route tiles one search keeps (port-only bound: a search capped at 12 pops is shorter).
const ROUTE_MAX: usize = 32;
const _: () = assert!(CHECK_CAP < 32 && ROUTE_MAX == 32 && POINT_CAP < CHECK_CAP);
const _: () = assert!(super::enemies_near::RADIUS_MAX == 20);

/// A tile, `(x, y)`.
type Tile = (u16, u16);

/// A tile as the map reads it.
fn tile(t: (u16, u16)) -> (u32, u32) {
    (u32::from(t.0), u32::from(t.1))
}

/// The kinds a breach takes for structures (slot 140's and the corner tests'): a building, a
/// wall or a gate.
fn structure(kind: u8) -> bool {
    let structure = [kind::BUILDING, kind::WALL, kind::GATE].contains(&kind);
    assert!(!structure || kind >= kind::BUILDING, "the blocked kinds");
    structure
}

/// Slot 140 (`TileHasTargetBuilding_00448564`) on sub-sector `serial` for `player`.
pub(super) fn holds_target(world: &World<'_>, player: u8, serial: u16) -> bool {
    let Some(sub) = world.graph.get(serial).filter(|_| serial != 0) else { return false };
    if !structure(sub.kind) {
        return false;
    }
    let centre = tile(sub.center);
    if centre.0 >= world.map().side() || centre.1 >= world.map().side() {
        return false;
    }
    let mut listed = crate::lookup::tile_units();
    let count = world.listed_on(centre, &mut listed);
    for at in &listed[..count] {
        let unit = world.units()[crate::map::index(*at)];
        if unit.hit_points < 1 {
            continue;
        }
        let class = world.class_of(&unit);
        let qualifies = if world.is_wall_piece(unit.class) {
            true
        } else if class.unit_class == crate::behavior::gates::GATE_CLASS {
            !world.gate_passes(sub, player)
        } else {
            crate::units::is_building(class)
                && class.blocks
                && !crate::sight::waiting_to_begin(&unit)
        };
        if qualifies && unit.owner != player && world.at_war(player, unit.owner) {
            return true;
        }
    }
    assert!(count <= crate::lookup::TILE_UNITS_MAX, "a bounded list");
    assert!(structure(sub.kind), "only a structure holds a target");
    false
}

/// `AreAIAreasLinked_0042eae8` of sub-sector `from` with its neighbour `into` under `open` (the
/// mask with walls and gates cleared): true with no corner records keyed by `from` on `into`'s
/// side, or one with a side of an allowed kind.
fn linked(world: &World<'_>, open: &[bool; KINDS], (from, into): (u16, u16)) -> bool {
    let Some(target) = world.graph.get(into) else { return true };
    let kind_of = |serial: u16| world.graph.get(serial).map_or(0, |s| s.kind);
    let mut corners = target.corners().iter().filter(|c| c.neighbour == from).peekable();
    if corners.peek().is_none() {
        return true;
    }
    let passes = corners
        .rev()
        .any(|c| open[usize::from(kind_of(c.sides.0))] || open[usize::from(kind_of(c.sides.1))]);
    assert!(!open[usize::from(kind::WALL)] && !open[usize::from(kind::GATE)], "cleared");
    passes
}

/// A breach search from the units' tile `start` to `goal` (slot 33 with the breach planner):
/// the request numbered by the path manager's counter, the route's sub-sector centres into
/// `out`; how many, or `None` when either end has no sub-sector. Slot 33 (0045bc05) counts the
/// request with the commander's `orders` whatever comes of it (0045bc49), as every slot 94 does.
fn search(
    (world, orders): (&mut World<'_>, &mut u32),
    (player, enemy, cap): (u8, u8, u32),
    (start, goal): ((u16, u16), (u16, u16)),
    mask: [bool; KINDS],
    out: &mut [(u16, u16); ROUTE_MAX],
) -> Option<usize> {
    let mut weights = [1.0f32; super::land_route::WEIGHTS];
    if mask[usize::from(kind::WATER)] {
        weights[2] = 0.0;
    }
    let planner = super::land_route::Planner::breaching(&weights, (player, Some(enemy)), mask);
    // `QueueRouteQuery_004a15e7` numbers the request (the path manager's `+0xd0`).
    world.number_route_query();
    *orders += 1;
    let given = (mask, Some(planner));
    let found = world.bounded_route((player, cap), (tile(start), tile(goal)), given, out);
    assert!(found.is_none_or(|n| n <= ROUTE_MAX), "a bounded route");
    assert!(world.moves.requests.next_id != 0, "a request number");
    found
}

/// Slot 122 (`PlanRouteAcrossSubsectors` 00449c96) for `player` against `enemy`: true when it
/// finds the breach point (condition 1007 holds), which it keeps in `sub.breach`.
pub(super) fn plan(
    (world, orders): (&mut World<'_>, &mut u32),
    now: u32,
    sub: &mut SubGroup,
    (player, enemy): (u8, u8),
) -> bool {
    world.ensure_sub_sectors();
    if sub.breach == (0, 0) {
        if sub.legs == 0 {
            return false;
        }
        sub.breach = sub.route[0];
    }
    let target = world.sub_sector_at(tile(sub.breach));
    if target == 0 {
        return false;
    }
    let here = super::groups::position(world, now, sub, true);
    let units = world.sub_sector_at(tile(here));
    if units == 0 || units == target {
        return false;
    }
    if !holds_target(world, player, target) {
        let mask = super::land_route::mask(world, sub);
        let beside = world.graph.get(units).is_some_and(|s| s.neighbours().contains(&target));
        let side = if beside {
            let mut open = mask;
            (open[usize::from(kind::WALL)], open[usize::from(kind::GATE)]) = (false, false);
            if linked(world, &open, (units, target)) {
                return false;
            }
            corner_sides(world, player, &mask, (units, target), &Some)
        } else {
            let centre = world.graph.get(target).expect("a live sub-sector").center;
            let ends = ((here, centre), units);
            on_route((world, orders), (player, enemy, POINT_CAP), ends, mask, &Some).flatten()
        };
        let Some(side) = side else { return false };
        sub.breach = world.graph.get(side).expect("a found sub-sector").center;
    }
    let point = sub.breach;
    let side = world.map().side();
    if u32::from(point.0) >= side || u32::from(point.1) >= side || !seen(world, player, point) {
        return false;
    }
    let grown = |low: u16, high: u16, at: u16| {
        let radius = super::groups::SCAN_RADIUS.min(super::enemies_near::RADIUS_MAX);
        (i32::from(low) - radius).max(0) <= i32::from(at)
            && i32::from(at) <= i32::from(high) + radius
    };
    let inside = grown(sub.low.0, sub.high.0, point.0) && grown(sub.low.1, sub.high.1, point.1);
    assert!(point != (0, 0) || target != 0, "a point on a sub-sector");
    assert!(sub.low.0 <= sub.high.0 && sub.low.1 <= sub.high.1, "a box");
    inside
}

/// Runs a breach search from `start` to `goal` and walks its route from the units' sub-sector
/// `units`: each sub-sector holding a target, then, unless one was taken, each side of a passed
/// link's corner records ([`corner_sides`]), offered to `accept`, whose first answer is
/// returned. `None` when there is no route (no search, or a failed one); `Some(None)` when
/// nothing on it is accepted.
fn on_route(
    (world, orders): (&mut World<'_>, &mut u32),
    (player, enemy, cap): (u8, u8, u32),
    ((start, goal), units): ((Tile, Tile), u16),
    mask: [bool; KINDS],
    accept: &impl Fn(u16) -> Option<u16>,
) -> Option<Option<u16>> {
    let mut tiles = [(0u16, 0u16); ROUTE_MAX];
    let count = search((world, orders), (player, enemy, cap), (start, goal), mask, &mut tiles)?;
    if count == 0 {
        return None;
    }
    let mut previous = units;
    for at in &tiles[..count] {
        let here = world.sub_sector_at(tile(*at));
        if holds_target(world, player, here) {
            if let Some(found) = accept(here) {
                return Some(Some(found));
            }
        }
        let beside = world.graph.get(previous).is_some_and(|s| s.neighbours().contains(&here));
        if beside && previous != here {
            let side = corner_sides(world, player, &mask, (previous, here), accept);
            if side.is_some() {
                return Some(side);
            }
        }
        previous = here;
    }
    assert!(count <= ROUTE_MAX, "a bounded route");
    assert!(units != 0, "the units' sub-sector");
    Some(None)
}

/// The side a breach takes from the corner records of the link from sub-sector `from` into its
/// neighbour `into` (`GetLinks` of `from` keyed by `into`, from the last): a side holding a
/// target whose other side is not of a kind the `mask` allows other than a structure, the first
/// side before the second; the first that `accept` answers. Slot 122 takes the first found;
/// condition 5007 only the point's.
fn corner_sides(
    world: &World<'_>,
    player: u8,
    mask: &[bool; KINDS],
    (from, into): (u16, u16),
    accept: &impl Fn(u16) -> Option<u16>,
) -> Option<u16> {
    let source = world.graph.get(from)?;
    let kind_of = |serial: u16| world.graph.get(serial).map_or(0, |s| s.kind);
    let open = |serial: u16| {
        let kind = kind_of(serial);
        mask[usize::from(kind)] && !structure(kind)
    };
    for corner in source.corners().iter().filter(|c| c.neighbour == into).rev() {
        let (first, second) = corner.sides;
        for (side, other) in [(first, second), (second, first)] {
            if holds_target(world, player, side) && !open(other) {
                if let Some(found) = accept(side) {
                    return Some(found);
                }
            }
        }
    }
    assert!(from != into, "a link between two");
    None
}

/// Whether `player` sees the tile `point` (`TileIsVisibleToPlayer_0044e46e`): its counter at
/// least 2, or the whole map seen.
fn seen(world: &World<'_>, player: u8, point: (u16, u16)) -> bool {
    let (x, y) = tile(point);
    assert!(x < world.map().side() && y < world.map().side(), "a tile of the map");
    world.sees_all(player) || world.map().visibility(u32::from(player), x, y) >= 2
}

/// Condition 5006 (`AreUnitsMostlyIdle_0044c5c9`, see the module's notes).
pub(super) fn mostly_idle(world: &World<'_>, sub: &SubGroup) -> bool {
    let members = &sub.members[..];
    let idle = members
        .iter()
        .rev()
        .filter(|m| {
            world.unit(m.id).is_some_and(|u| {
                super::groups::recorded_waypoints(u) < FEW_WAYPOINTS
                    || u.action == IDLE_ACTION
                    || IDLE_ACTIONS.contains(&u.action)
            })
        })
        .count();
    let all = members.len();
    assert!(idle <= all, "members only");
    if idle != 0 && all >= SHARED_FROM {
        #[allow(clippy::cast_precision_loss, reason = "a few hundred members")]
        let share = idle as f32 / all as f32;
        return share >= IDLE_SHARE;
    }
    assert!(all <= super::groups::MEMBERS_MAX, "a bounded sub-group");
    idle == all
}

/// Slot 11 of a member (`EECPAttackSubGroupUnit::CanAttackTarget` 00463b0d) on `target`: the
/// target's class can be damaged (slot 26, a combat type), the family table's entry for the
/// member's ammunition (`DAT_008d200c[family][ammunition]`, with no handicap) is not 0.0, and
/// the member has not marked the target unreachable (with 1: neither has moved). A caster's
/// (0040c6e5) also passes any target one of its powers affects; a Priest's (00409b9b,
/// disassembled) must also be able to convert it.
pub(super) fn can_attack(
    world: &mut World<'_>,
    member: &super::groups::Member,
    target: u32,
) -> bool {
    let (Some(attacker), Some(aimed)) = (world.index_of(member.id), world.index_of(target)) else {
        return false;
    };
    let (unit, foe) =
        (world.units()[crate::map::index(attacker)], world.units()[crate::map::index(aimed)]);
    // A transport's record attacks nothing (slot 11 of 00825a24, 004b6f21).
    if crate::transport::KINDS.contains(&world.class_of(&unit).unit_class) {
        return false;
    }
    if super::prophets::affects(world, member, &unit, &foe) {
        return true;
    }
    let theirs = *world.class_of(&foe);
    if !world.damageable(foe.class) {
        return false;
    }
    let ammunition = world.class_of(&unit).ammo_type;
    let fraction = world.rules.combat.family_fraction(
        theirs.family,
        ammunition,
        crate::combat::Handicap::None,
    );
    if fraction == 0.0 {
        return false;
    }
    let marked = world.marked_unreachable(attacker, aimed, true);
    if !marked && super::targeting::priest(world, &unit) {
        return world.convertible(&unit, &foe);
    }
    assert!(fraction != 0.0, "the table lets it hurt");
    assert!(theirs.combat_type.is_some(), "a class that can be damaged");
    !marked
}

/// Condition 5002 (`FindClosestReachablePoint_00446d69`, see the module's notes) for `player`.
pub(super) fn closest_reachable(world: &mut World<'_>, now: u32, sub: &mut SubGroup) -> bool {
    let point = sub.breach;
    if point.0 == 0 || point.1 == 0 {
        return true;
    }
    let point_sub = world.sub_sector_at(tile(point));
    let mut standing = [0u32; super::groups::ENEMIES_MAX];
    let mut count = 0usize;
    for id in sub.listed().iter().rev() {
        let Some(unit) = world.unit(*id) else { continue };
        let at = world.anchor(unit);
        if at == tile(point) || world.sub_sector_at(at) == point_sub {
            standing[count] = *id;
            count += 1;
        }
    }
    for member in sub.members.iter().rev() {
        for enemy in standing[..count].iter().rev() {
            // `CanAttackTarget`, then `IsTargetMarkedUnreachable` asked again.
            if can_attack(world, member, *enemy) {
                let (attacker, aimed) = (world.index_of(member.id), world.index_of(*enemy));
                let (Some(attacker), Some(aimed)) = (attacker, aimed) else { continue };
                if !world.marked_unreachable(attacker, aimed, true) {
                    return true;
                }
            }
        }
    }
    let here = super::groups::position(world, now, sub, true);
    let wall = world.graph.get(point_sub).filter(|s| point_sub != 0 && s.kind == kind::WALL);
    let Some(wall) = wall.copied() else { return false };
    let nearest = nearest_tile(world, point_sub, &wall, here);
    assert!(count <= super::groups::ENEMIES_MAX, "a bounded list");
    if nearest != point {
        sub.breach = nearest;
        return true;
    }
    false
}

/// The tile of sub-sector `serial` nearest `point` (`U2DSparseArrayPointContainer::
/// GetClosestPoint` 100600ed on the sub-sector's tiles): `point` itself when one of them, else
/// the least squared distance, the highest column and then the lowest row among equals.
fn nearest_tile(world: &World<'_>, serial: u16, sub: &SubSector, point: (u16, u16)) -> (u16, u16) {
    if world.sub_sector_at(tile(point)) == serial {
        return point;
    }
    let (x0, y0, x1, y1) = world.graph.bounds(sub.sector, world.map().side());
    let mut best: Option<((u16, u16), u64)> = None;
    for x in (x0..=x1).rev() {
        for y in y0..=y1 {
            if world.sub_sector_at((x, y)) != serial {
                continue;
            }
            let at = (u16::try_from(x).expect("a tile"), u16::try_from(y).expect("a tile"));
            let squared = squared(at, point);
            if best.is_none_or(|(_, b)| squared < b) {
                best = Some((at, squared));
            }
        }
    }
    let (nearest, _) = best.expect("a sub-sector has a tile");
    assert!(world.sub_sector_at(tile(nearest)) == serial, "one of its tiles");
    nearest
}

/// Condition 5007 (`PlanSubsectorRoute_0044a450`, see the module's notes) for `player` against
/// `enemy`.
pub(super) fn still_on_route(
    (world, orders): (&mut World<'_>, &mut u32),
    now: u32,
    sub: &mut SubGroup,
    (player, enemy): (u8, u8),
) -> bool {
    if sub.breach == (0, 0) {
        return false;
    }
    if now <= sub.breach_ms {
        return true;
    }
    let holds = check((world, orders), now, sub, (player, enemy));
    sub.breach_ms = now.wrapping_add(CHECK_MS);
    assert!(sub.breach != (0, 0), "the point stays");
    holds
}

/// Condition 5007's search once its time has come.
fn check(
    (world, orders): (&mut World<'_>, &mut u32),
    now: u32,
    sub: &mut SubGroup,
    (player, enemy): (u8, u8),
) -> bool {
    let ahead = usize::from(sub.legs).min(LOOKAHEAD);
    let leg = sub.route[..ahead].iter().copied().find_map(|leg| {
        let serial = world.sub_sector_at(tile(leg));
        (serial != 0 && !holds_target(world, player, serial)).then_some((leg, serial))
    });
    let (goal, goal_sub) = match leg {
        Some(found) => found,
        None => (sub.location, world.sub_sector_at(tile(sub.location))),
    };
    if goal_sub == 0 {
        return true;
    }
    let here = super::groups::position(world, now, sub, true);
    let units = world.sub_sector_at(tile(here));
    if units == 0 {
        return true;
    }
    if units == goal_sub {
        return false;
    }
    let mask = super::land_route::mask(world, sub);
    let point_sub = world.sub_sector_at(tile(sub.breach));
    let accept = |s: u16| (s == point_sub).then_some(s);
    let ends = ((here, goal), units);
    let given = (player, enemy, CHECK_CAP);
    let found = on_route((world, orders), given, ends, mask, &accept);
    let Some(found) = found else { return true };
    assert!(found.is_none_or(|s| s == point_sub), "only the point's sub-sector");
    assert!(units != goal_sub, "searched only between two");
    found.is_some()
}

/// The squared distance between two tiles.
fn squared(a: (u16, u16), b: (u16, u16)) -> u64 {
    let (dx, dy) = (u64::from(a.0.abs_diff(b.0)), u64::from(a.1.abs_diff(b.1)));
    let squared = dx * dx + dy * dy;
    assert!(squared >= dx * dx, "no overflow");
    assert!(squared <= 2 * u64::from(u16::MAX).pow(2), "two coordinates");
    squared
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Condition 5006 (0044c5c9): of more than four members, a share of 0.7 at rest suffices
    /// (an `f32` quotient compared with `DAT_00826c94`); of four or fewer, all must be.
    #[test]
    fn units_at_rest_are_counted_by_share_above_four() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        let mut sub = SubGroup::crew(crate::computer::groups::Head::EMPTY, 5);
        for slot in 0..5u8 {
            let id = world.spawn(1, 1, 16.5 + f32::from(slot), 16.5, None).unwrap();
            sub.members[usize::from(slot)].id = id;
        }
        assert!(mostly_idle(&world, &sub), "all at rest");
        let busy = |world: &mut World<'_>, id: u32| {
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.waypoint_count, unit.waypoint_next, unit.action) = (10, 0, 1);
        };
        busy(&mut world, sub.members[0].id);
        assert!(mostly_idle(&world, &sub), "four of five, 0.8");
        busy(&mut world, sub.members[1].id);
        assert!(!mostly_idle(&world, &sub), "three of five, 0.6");
        sub.resize(4);
        assert!(!mostly_idle(&world, &sub), "four members: all or nothing");
        sub.resize(2);
        assert!(!mostly_idle(&world, &sub), "both busy");
    }

    /// Slot 122 (00449c96) finds nothing with no point and no leg left, and slot 140
    /// (00448564) holds nothing on a plain land sub-sector.
    #[test]
    fn no_point_without_a_leg_and_no_target_on_land() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let mut sub = SubGroup::default();
        let mut orders = 0;
        assert!(!plan((&mut world, &mut orders), 0, &mut sub, (1, 2)), "no point");
        assert_eq!(sub.breach, (0, 0), "none taken");
        let land = world.sub_sector_at((10, 10));
        assert!(land != 0, "a land sub-sector");
        assert!(!holds_target(&world, 1, land), "land holds no target");
        assert!(!holds_target(&world, 1, 0), "nor does no sub-sector");
        let holds = still_on_route((&mut world, &mut orders), 0, &mut sub, (1, 2));
        assert!(!holds, "5007 without a point");
        assert_eq!(orders, 0, "no search, so nothing counted");
        assert!(closest_reachable(&mut world, 0, &mut sub), "5002 without a point");
        assert_eq!(squared((3, 4), (0, 0)), 25);
    }

    /// Slot 33 (0045bc05) counts each breach search with the think's orders (0045bc49), whether
    /// or not it finds a route: the count spreads the times the members next choose a target.
    #[test]
    fn a_breach_search_counts_as_an_order() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        let mut world = fixture.world(1);
        world.ensure_sub_sectors();
        let mut out = [(0u16, 0u16); ROUTE_MAX];
        let mut orders = 3;
        for (cap, counted) in [(POINT_CAP, 4), (CHECK_CAP, 5)] {
            let number = world.moves.requests.next_id;
            let ends = ((2, 2), (12, 12));
            let given = (&mut world, &mut orders);
            let _ = search(given, (1, 2, cap), ends, [false; KINDS], &mut out);
            assert_eq!(orders, counted, "one more order");
            assert!(world.moves.requests.next_id != number, "and one more request");
        }
    }

    /// A Priest's slot 11 (00409b9b) asks slot 55 after the base's tests, and its slots 4 and 5
    /// (00409acd, 00409afe) the same of the target chosen: a citizen it may convert passes all,
    /// one that resists fully none; a fighter asks only the base. Its slot 25 (00409aaa) scores
    /// the share of hit points left.
    #[test]
    fn a_priest_attacks_only_what_it_converts() {
        use super::super::targeting::priest_takes;
        for resistance in [0.0f32, 1.0] {
            let mut fixture = crate::world::tests::Fixture::sized(16);
            fixture.players = 3;
            fixture.classes[1].conversion_chance = 1.0;
            fixture.classes[1].unit_class = 13;
            fixture.classes[1].mana_maximum = 100;
            fixture.classes[2].conversion_resistance = resistance;
            fixture.classes[2].combat_type = Some(1);
            let mut world = fixture.world(5);
            world.set_war(1, 2, true);
            world.set_war(2, 1, true);
            let priest = world.spawn(1, 1, 15.5, 15.5, None).unwrap();
            let target = world.spawn(2, 2, 16.5, 15.5, None).unwrap();
            let unit = *world.unit(priest).unwrap();
            let converts = resistance < 1.0;
            let record = super::super::groups::Member { id: priest, ..Default::default() };
            assert_eq!(can_attack(&mut world, &record, target), converts, "slot 11");
            assert_eq!(priest_takes(&world, &unit, target), converts, "slots 4 and 5");
            let citizen = *world.unit(target).unwrap();
            assert!(priest_takes(&world, &citizen, priest), "the base keeps any target");
        }
    }

    /// The Mech Tempest (object 267): a priest's unit class (13), but neither the Priest's
    /// object (1) nor a cyber, so the factory makes it the plain record (004553e2..0045540c). It
    /// is sent at an enemy that resists conversion fully, where a Priest is not (NeoEE, fleet
    /// game 381, tick 6,091).
    #[test]
    fn a_mech_tempest_attacks_as_a_fighter() {
        use super::super::targeting::{priest, priest_takes};
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.players = 3;
        for class in [1, 4] {
            fixture.classes[class].unit_class = 13;
        }
        fixture.classes[2].conversion_resistance = 1.0;
        let mut world = fixture.world(5);
        world.set_war(1, 2, true);
        let target = world.spawn(2, 2, 16.5, 15.5, None).unwrap();
        for (class, tempest) in [(1, false), (4, true)] {
            let id = world.spawn(1, class, 15.5, 15.5, None).unwrap();
            let unit = *world.unit(id).unwrap();
            assert_eq!(priest(&world, &unit), !tempest, "class {class}");
            assert_eq!(priest_takes(&world, &unit, target), tempest, "class {class}");
        }
    }
}
