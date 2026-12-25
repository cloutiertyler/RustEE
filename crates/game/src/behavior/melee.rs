//! Where a hand-to-hand attacker goes (`notes/combat.md` 2.1.2): the melee branch of the attack
//! goal's destination (`EEUGAttackUnit::GetDestination` 0062cf6a).
//!
//! For a class that fights hand to hand (`class+0x61a`), the destination is, in order:
//!
//! 1. the attacker's own position, when it already reaches its target (`FUN_00631935`):
//!    `4·d² < ((1.42·0.05 + r + r')·1.42)²` (`FUN_00631501`), `d²` the squared distance of the
//!    two positions with both heights 0 (`SquaredDistanceToAimPoint_00633541`, whose melee
//!    branch reads the target's position, not its aim point), `r` and `r'` the classes' inner
//!    collision spheres (`class+0x474`), a wall's taken as 1.0;
//! 2. a free spot beside the target (`FUN_00632cf4`): for a target that does not move, its
//!    standing tiles and the first with room (`FUN_0062c315`, `HasUsableApproachTile_0062c697`,
//!    `crate::behavior::approach`); a target that moves takes the first free one of eight
//!    points round it (`FUN_0063234d`, `crate::behavior::moving_spot`);
//! 3. else the target is given up (`HandleUnreachableTarget_0062cd76`): marked unreachable for
//!    30 seconds, and the units round its tile searched for another
//!    (`FUN_00630013` with `EEFOFindNewTargetNearOldTarget::Accept` 0063db46); the first taken
//!    becomes the goal's target and the unit enters CheckRange
//!    (`GiveUpOnUnreachableTarget_0062cd12`). Either way the caller goes on with the point as
//!    the search left it: for a target that moves its position, height and all
//!    (`FUN_0063234d` at 00632829); for one that does not, the last point the room test tried
//!    (`FUN_0062bfca` writes `param_9` before it tests), the height as it came; the point
//!    untouched when no tile reached the test.
//!
//! A target in a chain (a gate's part) is given up for another part of its chain first, then
//! the search runs round the chain's last part, or a gate's nearer post, with a box of 1. The
//! free spot keeps the tiles on the attacker's side of a wall or gate target
//! (`FUN_00632a8b`, `crate::behavior::wall_side`), and the search passes over a foundation not
//! yet begun and a gate's open door (the unit's and its class's slot 22,
//! `+0x58`). PrepareToMove and RepathAroundObstacle give a target up; the port's own replanning
//! of a path cut short leads to the target's tile instead **[port]**.

use super::{Goal, Target, action};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The reach's factor (`DAT_00833ae0`, 1.42 as an `f32`).
const REACH_SCALE: f32 = f32::from_bits(0x3fb5_c28f);
/// The reach's slack before the factor (`DAT_00825508`, 0.05 as an `f32`).
const REACH_SLACK: f32 = f32::from_bits(0x3d4c_cccd);
/// The squared distance is taken four times (`DAT_00825988`).
const FOUR: f32 = 4.0;
/// A wall target's sphere in the reach (`fld1` in `FUN_00631935`).
const WALL_SPHERE: f32 = 1.0;
/// The search's limit on the squared distance to the old target (`0x41c80000`, 5 tiles).
const NEAR_OLD_TARGET_SQUARED: f32 = 25.0;
/// The search's box round a target in no chain, in tiles.
const BOX_ALONE: i32 = 2;
/// The search's box round a chain's last part or a gate's post, in tiles.
const BOX_CHAINED: i32 = 1;
/// The unit class of gates (`class+0x4b4` 0x19).
const GATE_CLASS: i32 = 25;
/// Objects only a building or a player with `+0x9b4` set may attack (`FUN_006319bc`).
pub(super) const GUARDED_OBJECTS: [u16; 2] = [0x5a, 0x1ff];

const _: () = assert!(REACH_SCALE > 1.41 && REACH_SCALE < 1.43);
const _: () = assert!(REACH_SLACK > 0.049 && REACH_SLACK < 0.051);

/// What the melee branch of the destination found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Melee {
    /// Within reach: the attacker's own position.
    Here((f32, f32)),
    /// A free spot beside the target.
    Spot((f32, f32)),
    /// The target's tile: a target that moves, whose points are not ported **[gap]**, or
    /// nothing found where the caller may not give the target up.
    TargetTile,
    /// Neither, and the target was given up (the goal may have a new one): the point the
    /// search left in the caller's buffer, which the unit still steers for.
    GivenUp((f32, f32, f32)),
}

/// `FUN_00631501`: `(1.42·0.05 + own + other)·1.42` on the stack, its square against
/// `4·d²`, strictly.
pub(crate) fn within_reach(distance_squared: f32, own: f32, other: f32) -> bool {
    assert!(distance_squared >= 0.0, "a square");
    assert!(own.is_finite() && other.is_finite(), "spheres from the classes");
    let reach = (X87::load(REACH_SCALE) * REACH_SLACK + own + other) * REACH_SCALE;
    let scaled = X87::load(distance_squared) * FOUR;
    scaled < reach * reach
}

/// The squared distance of two positions with both heights 0, as `GE3DPoint::DistanceToSquared`
/// (`lle` 10001dac) sums it (`(dx² + dy²) + dz²`, `dz` 0), stored as the `f32` the reach test
/// takes (`SquaredDistanceToAimPoint_00633541`'s melee branch).
pub(crate) fn flat_distance_squared(from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (X87::load(to.0) - from.0, X87::load(to.1) - from.1);
    let squared = (X87::load(0.0) + dy * dy + dx * dx).store();
    assert!(squared >= 0.0, "a square");
    assert!(squared.is_finite(), "positions on the map");
    squared
}

impl World<'_> {
    /// Whether `attacker` reaches `target` hand to hand (`FUN_00631935` with no distance
    /// given): [`within_reach`] on [`flat_distance_squared`], the classes' inner spheres, a
    /// wall target's taken as 1.0.
    pub(crate) fn melee_reaches(&self, attacker: &Unit, target: &Unit) -> bool {
        let squared = flat_distance_squared((attacker.x, attacker.y), (target.x, target.y));
        let own = self.rules.classes[usize::from(attacker.class)].inner_collision_sphere;
        let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, target.class);
        let other = if wall {
            WALL_SPHERE
        } else {
            self.rules.classes[usize::from(target.class)].inner_collision_sphere
        };
        assert!(attacker.id != target.id, "a unit never targets itself");
        assert!(own >= 0.0 && other >= 0.0, "spheres are never negative");
        within_reach(squared, own, other)
    }

    /// The melee branch of the attack goal's destination for unit `index` attacking the unit
    /// at `target` (0062cf6a), with the point its caller passed in `buffer`: with one it gives
    /// the target up when nothing is found, and answers the buffer as the search left it.
    pub(crate) fn melee_destination(
        &mut self,
        index: u32,
        target: u32,
        buffer: Option<(f32, f32, f32)>,
    ) -> Melee {
        let unit = self.units()[crate::map::index(index)];
        let aimed = self.units()[crate::map::index(target)];
        assert!(self.class_of(&unit).melee, "a hand-to-hand attacker");
        if self.melee_reaches(&unit, &aimed) {
            return Melee::Here((unit.x, unit.y));
        }
        // `FUN_00632cf4`: a target whose stats move (`stats+0xac`) takes eight points round it.
        let moves = self.class_of(&aimed).maximum_velocity > 0.0;
        let mut last = buffer.unwrap_or((0.0, 0.0, 0.0));
        let found = if moves {
            self.moving_spot(&unit, &aimed)
        } else {
            self.melee_standing_point(&unit, target, &mut last)
        };
        if let Some(point) = found {
            return Melee::Spot(point);
        }
        if buffer.is_none() {
            return Melee::TargetTile;
        }
        let left = if moves {
            let [x, y, z] = self.spot_centre_raised(&aimed);
            (x, y, z)
        } else {
            last
        };
        self.give_up_target(index, target);
        assert!(self.units()[crate::map::index(index)].alive, "the living give up");
        Melee::GivenUp(left)
    }

    /// `HandleUnreachableTarget_0062cd76`: mark the target unreachable, then look for another.
    /// A target in no chain: the units within 2 tiles of the tile it keeps, its footprint's low
    /// corner (`+0x1c`, `+0x20`, 0062cda1). A target in a chain (a
    /// gate's part, `crate::chains`): from the part after the chain's head, each part that has
    /// one after it and that the unit has not given up (class slot `+0x58` answered false, as
    /// in the search; `IsTargetMarkedUnreachable_005ec9bb` without the tile test) becomes the
    /// target at once (`GiveUpOnUnreachableTarget_0062cd12`); failing them, the units within 1
    /// tile of the chain's last part, or for a gate (unit class 25) of whichever post is
    /// nearer the unit (part 0, `FUN_006030ea`, or the last, `FUN_0060310e`: the last only when
    /// strictly nearer than part 0's distance stored, `UnitSquaredDistance2D_00406d5e` from the
    /// unit: the two differences squared and added on the stack, the same whichever unit is in
    /// ECX). Returns whether one was found.
    fn give_up_target(&mut self, index: u32, target: u32) -> bool {
        self.mark_unreachable(index, target);
        let chained = self.chain_container(target).is_some() || self.chain_next(target).is_some();
        let (around, size) = if chained {
            let head = self.chain_head(target);
            let mut part = self.chain_next(head).unwrap_or(head);
            for _ in 0..crate::chains::GATE_PARTS * 2 {
                let Some(after) = self.chain_next(part) else { break };
                // The part's class slot 22 (`+0x58`): a gate's open door is passed over.
                if !self.open_door(part) && !self.marked_unreachable(index, part, false) {
                    self.take_new_target(index, part);
                    return true;
                }
                part = after;
            }
            (self.chain_post(index, target, part), BOX_CHAINED)
        } else {
            (target, BOX_ALONE)
        };
        // Taken off the map, it keeps the tile (-10000, -10000), with nobody about.
        if self.units()[crate::map::index(around)].held {
            return false;
        }
        let (x, y) = self.anchor(&self.units()[crate::map::index(around)]);
        let tile = (i32::try_from(x).expect("on the map"), i32::try_from(y).expect("on the map"));
        let found = self.find_near_old_target(index, around, tile, size);
        // No find only logs `>>> SHAWN %d could not find a target`.
        assert!(found.is_none_or(|f| f != index), "never itself");
        if let Some(found) = found {
            self.take_new_target(index, found);
        }
        found.is_some()
    }

    /// The part of `target`'s chain whose surroundings `HandleUnreachableTarget_0062cd76`
    /// searches: `last`, the chain's last part, or for a gate the nearer of its two posts.
    fn chain_post(&self, index: u32, target: u32, last: u32) -> u32 {
        if self.class_of(&self.units()[crate::map::index(target)]).unit_class != GATE_CLASS {
            return last;
        }
        let first_post = self.chain_container(self.chain_last(self.chain_head(last)));
        let Some(first_post) = first_post else { return last };
        let other_post = self.chain_last(self.chain_head(first_post));
        let unit = self.units()[crate::map::index(index)];
        let distance = |at: u32| {
            let post = self.units()[crate::map::index(at)];
            let (dx, dy) = (X87::load(post.x) - unit.x, X87::load(post.y) - unit.y);
            dy * dy + dx * dx
        };
        let first = distance(first_post).store();
        let chosen = if distance(other_post) < X87::load(first) { other_post } else { first_post };
        assert!(chosen != index, "never the unit itself");
        assert!(crate::map::index(chosen) < self.units().len(), "a unit of the table");
        chosen
    }

    /// `FUN_00630013` with `EEFOFindNewTargetNearOldTarget::Accept` (0063db46), the targeting
    /// table not asked (its sixth argument set): the units whose anchor tile lies within `size`
    /// tiles of `tile`, in the region table's order (`FUN_0063a1ac`), that have hit points and
    /// stand within 5 tiles of the old target (squared, unrounded, `UnitSquaredDistance2D_00406d5e`);
    /// the first another player's at war with the unit's owner, not frozen, the world's only
    /// while it attacks the unit, of a class it may attack, seen by the owner, attackable, and,
    /// when the unit has given targets up, not one of them.
    fn find_near_old_target(
        &mut self,
        index: u32,
        old: u32,
        tile: (i32, i32),
        size: i32,
    ) -> Option<u32> {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        assert!(crate::map::index(old) < self.units().len(), "a unit slot");
        let unit = self.units()[crate::map::index(index)];
        let before = self.units()[crate::map::index(old)];
        let mut found = [0u32; crate::regions::FOUND_MAX];
        let mut near = |_: u32, candidate: &Unit| {
            let dy = X87::load(candidate.y) - before.y;
            let dx = X87::load(candidate.x) - before.x;
            candidate.hit_points > 0 && dy * dy + dx * dx < X87::load(NEAR_OLD_TARGET_SQUARED)
        };
        let box_x = (tile.0 - size, tile.0 + size);
        let box_y = (tile.1 - size, tile.1 + size);
        let count = self.units_in_box(box_x, box_y, &mut near, &mut found);
        for &candidate_index in &found[..count] {
            let candidate = self.units()[crate::map::index(candidate_index)];
            if !self.new_target_allowed(&unit, &candidate) {
                continue;
            }
            if unit.unreachable.count != 0 && self.marked_unreachable(index, candidate_index, false)
            {
                continue;
            }
            return Some(candidate_index);
        }
        assert!(count <= crate::regions::FOUND_MAX, "a bounded search");
        None
    }

    /// The search's tests of a candidate that need no lookup of the unit's own state
    /// (`FUN_00630013`): owner, war, frozen (`+0x33b`), the world's (`FUN_0062d611`), the class
    /// (`FUN_006319bc`), sight (`IsUnitVisibleToPlayer_00631b64` with 1) and attack
    /// (`CanAttackTarget_004c02a3`, `World::can_attack_target`).
    pub(super) fn new_target_allowed(&self, unit: &Unit, candidate: &Unit) -> bool {
        if candidate.owner == unit.owner || !self.at_war(unit.owner, candidate.owner) {
            return false;
        }
        if candidate.frozen || !self.scannable_owner(unit, candidate) {
            return false;
        }
        if !self.special_targetable(unit, candidate) {
            return false;
        }
        // The candidate's slot 22 (`+0x58`, a foundation not yet begun), then, once it is
        // seen, its class's (a gate's open door).
        if crate::sight::waiting_to_begin(candidate)
            || !crate::triggers::conditions::visible_to(self, candidate, unit.owner, true)
        {
            return false;
        }
        if self.index_of(candidate.id).is_some_and(|at| self.open_door(at)) {
            return false;
        }
        let able = self.can_attack_target(unit, candidate);
        assert!(candidate.id != unit.id, "another player's unit");
        assert!(!able || candidate.owner != unit.owner, "an enemy");
        able
    }

    /// `GiveUpOnUnreachableTarget_0062cd12`: the goal's target becomes `found` (when it differs),
    /// the time blocked (`+0x248`) and the path's order code (`+0x330`) are cleared, the unit
    /// stops (`StopMoving` 005e9770) and enters CheckRange (2013) through its class. The goal
    /// changes through its slot 27 (0060b931), which leaves the tile it recorded (`+0x34`,
    /// `+0x38`): the old target's, until a destination is asked again (`RecordTargetTile`
    /// 0060b9d8). So if the goal waits behind another first, EnemyUnitMoved holds once it leads.
    /// The goal is the unit's order (`+0x1ec`; 0062cdb6, 00622635): auto waypoints heading the
    /// queue stay there ([`World::turn_order`]).
    pub(super) fn take_new_target(&mut self, index: u32, found: u32) {
        let candidate = self.units()[crate::map::index(found)];
        let count = self.sidesteps(&self.units()[crate::map::index(index)]);
        let unit = self.units()[crate::map::index(index)];
        if unit.chain.head(&unit.goal).is_some() {
            self.turn_order(index, candidate.id);
        } else {
            self.turn_head(index, &candidate);
        }
        let unit = self.unit_mut(index);
        unit.blocked_ms = 0.0;
        unit.order_code = 0;
        // The blocker is let go too (`SetWaypointBlocker(0)`, `crate::behavior::repath`).
        unit.blocker = None;
        self.sidesteps_follow(index, count);
        self.stop(index);
        self.enter(index, action::CHECK_RANGE);
        assert_eq!(self.units()[crate::map::index(index)].waypoint_count, 0, "stopped");
    }

    /// [`World::take_new_target`] while auto waypoints head unit `index`'s queue: the attack
    /// they lead to has `target` now, with the tile it recorded, and they lead to it still. So
    /// the next one reached finds EnemyUnitMoved true, and the unit drops them and attacks.
    fn turn_order(&mut self, index: u32, target: u32) {
        let chain = &mut self.unit_mut(index).chain;
        let before = chain.order;
        if let Target::Unit { tile, .. } = before.target {
            let turned = Target::Unit { id: target, tile };
            chain.rerouted(&before.target, &turned);
            chain.order.target = turned;
        }
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.chain.head(&unit.goal).is_some(), "the waypoint leads still");
        assert_eq!(unit.chain.order.attempts, before.attempts, "the same goal");
    }

    /// [`World::take_new_target`] for an attack that heads unit `index`'s queue.
    fn turn_head(&mut self, index: u32, candidate: &Unit) {
        let tile = match self.units()[crate::map::index(index)].goal.target {
            Target::Unit { tile, .. } => tile,
            _ => self.attack_tile(candidate),
        };
        // The waypoints waiting behind an attack know it by its target alone. When another
        // attack comes to have that target they are laid down behind the one they follow.
        let unit = self.units()[crate::map::index(index)];
        let other = unit.chain.behind && !unit.chain.routed(&unit.goal.target);
        if other && unit.chain.routed(&Target::Unit { id: candidate.id, tile }) {
            self.lay_waypoints_down(index);
        }
        let unit = self.unit_mut(index);
        if !matches!(unit.goal.target, Target::Unit { id, .. } if id == candidate.id) {
            let waits = unit.chain.behind && unit.chain.routed(&unit.goal.target);
            unit.goal = Goal { target: Target::Unit { id: candidate.id, tile }, ..unit.goal };
            if waits {
                // Waypoints waiting behind the attack wait behind it still: it is one goal.
                unit.chain.routed = Some(crate::routes::route_key(&unit.goal.target));
            }
        }
        let now = self.units()[crate::map::index(index)];
        assert!(matches!(now.goal.target, Target::Unit { id, .. } if id == candidate.id));
        assert!(now.chain.head(&now.goal).is_none(), "no waypoint leads");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;

    /// The reach as `FUN_00631501` computes it, in double precision (the x87 stack holds every
    /// step exactly here): in reach strictly below the square, out at it and beyond.
    #[test]
    fn the_reach_is_the_originals_formula() {
        let (own, other) = (0.5f32, 0.75f32);
        let reach =
            (f64::from(REACH_SCALE) * f64::from(REACH_SLACK) + f64::from(own) + f64::from(other))
                * f64::from(REACH_SCALE);
        #[allow(clippy::cast_possible_truncation, reason = "a test of the edge")]
        let edge = (reach * reach / 4.0) as f32;
        let below = edge.next_down();
        assert!(within_reach(below, own, other), "within");
        assert!(!within_reach(edge.next_up(), own, other), "beyond");
        assert!(within_reach(0.0, 0.0, 0.0), "standing together");
        // Every step stays on the stack: 1.42·0.05 is not stored.
        assert!((reach - 1.876).abs() < 0.001, "about 1.876 for these spheres");
    }

    /// The squared distance ignores height and is stored once as an `f32`.
    #[test]
    fn the_distance_is_flat() {
        assert_eq!(flat_distance_squared((1.0, 2.0), (4.0, 6.0)), 25.0);
        let d = flat_distance_squared((0.1, 0.2), (0.3, 0.7));
        #[allow(clippy::cast_possible_truncation, reason = "the store")]
        let expected = ((f64::from(0.7f32) - f64::from(0.2f32)).powi(2)
            + (f64::from(0.3f32) - f64::from(0.1f32)).powi(2)) as f32;
        assert_eq!(d, expected);
    }

    /// `FUN_00631a09`'s lists: projectiles and the listed objects are never targets.
    #[test]
    fn projectiles_are_never_targets() {
        assert!(crate::struck::targetable(5, 1));
        assert!(!crate::struck::targetable(9, 1) && !crate::struck::targetable(20, 1));
        assert!(!crate::struck::targetable(5, 0x1dd) && !crate::struck::targetable(5, 0x294));
        assert!(crate::struck::targetable(5, 0x1de));
    }

    /// A hand-to-hand fighter beside its target stays where it is; one far off goes to a spot
    /// beside a target that does not move.
    #[test]
    fn a_fighter_in_reach_stays() {
        let mut fixture = Fixture::sized(8);
        fixture.players = 3;
        fixture.classes[1].melee = true;
        fixture.classes[1].inner_collision_sphere = 0.3;
        fixture.classes[4].maximum_velocity = 0.0;
        fixture.classes[4].inner_collision_sphere = 1.0;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        // 0.7 apart is beyond: 4·0.49 against ((0.071 + 0.6)·1.42)², about 0.91.
        let beyond = world.spawn(2, 1, 5.5, 6.2, None).unwrap();
        let d = world.index_of(beyond).unwrap();
        let a0 = world.index_of(fighter).unwrap();
        assert!(!world.melee_reaches(
            &world.units()[crate::map::index(a0)],
            &world.units()[crate::map::index(d)]
        ));
        let near = world.spawn(2, 1, 5.9, 5.5, None).unwrap();
        let (a, b) = (world.index_of(fighter).unwrap(), world.index_of(near).unwrap());
        assert_eq!(world.melee_destination(a, b, None), Melee::Here((5.5, 5.5)));
        let far = world.spawn(2, 4, 9.5, 9.5, None).unwrap();
        let c = world.index_of(far).unwrap();
        assert!(matches!(world.melee_destination(a, c, None), Melee::Spot(_)));
    }

    /// Giving a target up marks it and takes the first enemy within 5 tiles of it that the
    /// search allows, entering CheckRange; a unit of the same owner is passed over.
    #[test]
    fn a_target_given_up_is_replaced_nearby() {
        let mut fixture = Fixture::sized(8);
        fixture.players = 3;
        fixture.classes[1].melee = true;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let old = world.spawn(2, 1, 10.5, 10.5, None).unwrap();
        let _friend = world.spawn(1, 1, 11.5, 10.5, None).unwrap();
        let other = world.spawn(2, 1, 11.5, 11.5, None).unwrap();
        let (a, b) = (world.index_of(fighter).unwrap(), world.index_of(old).unwrap());
        let tile = (10, 10);
        world.unit_mut(a).goal =
            Goal { target: Target::Unit { id: old, tile }, player: false, attempts: 0 };
        assert!(world.give_up_target(a, b), "found another");
        let unit = world.units()[crate::map::index(a)];
        assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == other));
        assert_eq!(unit.action, action::CHECK_RANGE);
        assert_eq!(unit.unreachable.count, 1, "the old target is marked");
    }

    /// The search round a target given up starts from the tile it keeps (`+0x1c`, `+0x20`,
    /// 0062cda1 to 0062cdb6), a building's low corner and not its middle: round a three-tile
    /// building on tiles 15 to 17 it covers tiles 13 to 17, so the enemy on tile 18 is out of it
    /// and the one on tile 13 is in.
    #[test]
    fn the_search_starts_from_a_building_s_corner() {
        let mut fixture = Fixture::sized(16);
        fixture.players = 3;
        fixture.classes[1].melee = true;
        fixture.classes[4].tile_size = 3;
        let mut world = fixture.world(4);
        world.set_war(1, 2, true);
        let fighter = world.spawn(1, 1, 11.5, 11.5, None).unwrap();
        let old = world.spawn(2, 4, 16.5, 16.5, None).unwrap();
        let (a, b) = (world.index_of(fighter).unwrap(), world.index_of(old).unwrap());
        assert_eq!(world.anchor(&world.units()[crate::map::index(b)]), (15, 15), "its corner");
        let goal =
            Goal { target: Target::Unit { id: old, tile: (15, 15) }, player: false, attempts: 0 };
        world.unit_mut(a).goal = goal;
        let _past = world.spawn(2, 1, 18.5, 18.5, None).unwrap();
        assert!(!world.give_up_target(a, b), "two past the middle, three past the corner");
        let before = world.spawn(2, 1, 13.5, 13.5, None).unwrap();
        world.unit_mut(a).goal = goal;
        assert!(world.give_up_target(a, b), "two before the corner");
        let unit = world.units()[crate::map::index(a)];
        assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == before));
    }

    /// A target given up leaves the point its search wrote, which the attacker goes on toward: a
    /// target that could move but whose eight points are all taken, its own position with its
    /// height (`FUN_0063234d` at 00632829); one that cannot, the last point the room test tried
    /// (`FUN_0062bfca`), the caller's height kept; and one no tile round which can be stood on,
    /// the caller's point as it came.
    #[test]
    fn a_target_given_up_leaves_the_point_searched() {
        let buffer = Some((1.25, 2.25, 0.125));
        let run = |moves: bool, blocked: bool| {
            let mut fixture = Fixture::sized(20);
            fixture.players = 3;
            fixture.classes[1].melee = true;
            fixture.classes[1].path_obstacle = true;
            fixture.classes[1].inner_collision_sphere = 0.5;
            fixture.classes[4].maximum_velocity = if moves { 1.0 } else { 0.0 };
            // One tile that nobody stands on, so that its ring is the eight tiles filled below.
            (fixture.classes[4].tile_size, fixture.classes[4].blocks) = (1, true);
            fixture.classes[4].inner_collision_sphere = 0.5;
            let mut world = fixture.world(4);
            world.set_war(1, 2, true);
            let fighter = world.spawn(1, 1, 14.5, 20.5, None).unwrap();
            let target = world.spawn(2, 4, 20.5, 20.5, None).unwrap();
            world.count_blockers();
            for x in 19..=21u16 {
                for y in 19..=21u16 {
                    if (x, y) == (20, 20) {
                        continue;
                    }
                    if blocked {
                        world.map_mut().add_blocker((u32::from(x), u32::from(y)), 1, false);
                        continue;
                    }
                    // Four friends a tile, at its quarters, leave no room on it.
                    for (dx, dy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let at = (f32::from(x) + dx, f32::from(y) + dy);
                        world.spawn(1, 1, at.0, at.1, None).unwrap();
                    }
                }
            }
            let (a, t) = (world.index_of(fighter).unwrap(), world.index_of(target).unwrap());
            world.unit_mut(t).z = 0.75;
            let tile = (20, 20);
            world.unit_mut(a).goal =
                Goal { target: Target::Unit { id: target, tile }, player: false, attempts: 0 };
            let found = world.melee_destination(a, t, buffer);
            let marked = world.units()[crate::map::index(a)].unreachable.count;
            assert_eq!(marked, 1, "marked: {found:?}, moves {moves}, blocked {blocked}");
            found
        };
        assert_eq!(run(true, false), Melee::GivenUp((20.5, 20.5, 0.75)), "where it stands");
        assert_eq!(run(false, true), Melee::GivenUp((1.25, 2.25, 0.125)), "nothing tried");
        let Melee::GivenUp((x, y, z)) = run(false, false) else { panic!("no room") };
        assert!((19.0..=22.0).contains(&x) && (19.0..=22.0).contains(&y), "beside: {x} {y}");
        assert_eq!(z, 0.125, "the caller's height");
    }

    /// A fighter held up on its way to an auto waypoint gives up the attack the waypoint leads
    /// to (`RepathAroundObstacle` hands 0062cd12 the unit's order, `+0x1ec`): the waypoint stays
    /// at the head, and the attack behind it has the new target and the old one's tile (slot 27,
    /// 0060b931), so EnemyUnitMoved holds and the waypoint reached is the last. In a friend's
    /// saved game a ram did so at a wall: NeoEE's kept (74, 73), the first wall's tile, and it
    /// attacked in the turn it reached the waypoint, a tick before the port's.
    #[test]
    fn a_target_given_up_leaves_the_waypoint_that_leads_to_it() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let soldier = world.spawn(1, 1, 24.5, 28.5, None).unwrap();
        let old = world.spawn(2, 1, 44.5, 40.5, None).unwrap();
        let new = world.spawn(2, 1, 26.5, 30.5, None).unwrap();
        let index = world.index_of(soldier).unwrap();
        let attack =
            |id| Goal { target: Target::Unit { id, tile: (44, 40) }, player: false, attempts: 0 };
        world.push_goal(index, attack(old), false);
        assert!(world.push_group_waypoints(index, &[[42.5, 44.5, 0.0]], false), "in front");
        let before = world.units()[crate::map::index(index)];
        assert!(!world.condition(index, 2034), "the old target stands where it was");
        world.take_new_target(index, world.index_of(new).unwrap());
        let after = world.units()[crate::map::index(index)];
        assert_eq!(after.goal, before.goal, "the waypoint leads still");
        assert_eq!(after.chain.head(&after.goal), Some((42, 44)));
        assert_eq!(after.chain.order.target, attack(new).target, "to the new target");
        assert!(after.chain.routed(&attack(new).target), "and asks for no second route");
        assert!(world.condition(index, 2034), "EnemyUnitMoved, by the old target's tile");
    }

    /// A fighter whose attack was interrupted, with auto waypoints waiting behind it, and whose
    /// new attack changes its target (`GiveUpOnUnreachableTarget_0062cd12`) to the interrupted
    /// one's: the original's queue 0 holds two attacks on that unit, then the waypoint, then the
    /// attack it leads to, and they come up in that order. The port took the waypoint for the
    /// first attack's (NeoEE's sea game 851: the Pikeman 0x04001183 has target 0x03000016 for
    /// both at tick 34,551, and at 34,763, back from a flight, attacks before it walks).
    #[test]
    fn waypoints_stay_behind_the_attack_they_follow_when_another_takes_its_target() {
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(3);
        let soldier = world.spawn(1, 1, 24.5, 28.5, None).unwrap();
        let old = world.spawn(2, 1, 44.5, 40.5, None).unwrap();
        let new = world.spawn(2, 1, 26.5, 30.5, None).unwrap();
        let index = world.index_of(soldier).unwrap();
        let attack =
            |id, tile| Goal { target: Target::Unit { id, tile }, player: false, attempts: 0 };
        world.unit_mut(index).action = action::IDLE;
        world.push_goal(index, attack(old, (44, 40)), false);
        world.goal_push_back(index, attack(old, (44, 40)), None);
        world.push_group_waypoints(index, &[[42.5, 44.5, 0.0]], true);
        world.push_goal(index, attack(new, (26, 30)), true);
        assert!(world.units()[crate::map::index(index)].chain.behind, "waiting behind the first");
        world.take_new_target(index, world.index_of(old).unwrap());
        // Each goal as it comes up: whether it attacks the old target, or walks.
        let mut attacks = [false; 4];
        for (at, attacks) in attacks.iter_mut().enumerate() {
            let goal = world.units()[crate::map::index(index)].goal;
            *attacks = matches!(goal.target, Target::Unit { id, .. } if id == old);
            let walks = matches!(goal.target, Target::Location { x: 42, y: 44, .. });
            assert!(*attacks != walks, "one or the other, at {at}: {goal:?}");
            world.advance_goal(index);
        }
        assert_eq!(attacks, [true, true, false, true], "the waypoint third");
        assert!(!world.units()[crate::map::index(index)].goal.is_some(), "and no more");
    }
}
