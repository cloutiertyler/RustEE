//! The attack goal's conditions that no script of the data reaches under it
//! (`EEUGAttackUnit::EvaluateCondition` 0060b5cb; `notes/combat.md` 2.1): ReadyToFireAgain
//! (2031), UnitOnTileBorderingTarget (2032), TargetIsNotDefensiveBuilding (2046), and
//! EnemyUnitInLOS (5015), which the base evaluator (0061b677) answers under any goal by the same
//! test (`EnemyUnitInLOS_0062f730`).
//!
//! - **ReadyToFireAgain** under an attack goal: the stats' reload (`+0x138`) at most the reload
//!   countdown (`u+0x2a0`), which holds only before the countdown, set at the reload or a half
//!   longer in high mode, has lost a reload's worth: in the port's whole ticks, the countdown
//!   at least the reload's ticks. Under a ground goal (`EEUGAttackGround::EvaluateCondition`
//!   0060ac49) it is the countdown at 0.
//! - **UnitOnTileBorderingTarget** (`IsUnitAdjacentToTarget_005f1089`): only for a unit whose
//!   range is exactly 1 (`DAT_008254dc`); its tile is the target's, or one of the ring of
//!   tiles round the target's footprint from its low corner (`EEGetSquareRingOfSize` 00630c3b,
//!   then `EEGetCornerTiles` 00631425). A tile inside a larger footprint but its corner is not.
//! - **TargetIsNotDefensiveBuilding**: the target's class answers slot 21 (a building, read as
//!   UnitIdleOrAttackingDefenselessBuilding's port reads it: a class that cannot move) and its
//!   attack (`stats+0xd8`) is 0.
//! - **EnemyUnitInLOS**, only when the scan countdown (`u+0x2ac`) is out: walking the world's
//!   unit list, sorted by tile x, from the unit's neighbours backward and forward until a tile
//!   column lies beyond `(sight + 4)²` (`DAT_00825988`, squared on the stack, stored), a unit of
//!   another player at war with the owner (and not the world's), of a targetable class, with 2
//!   or more hit points, visible to the owner and whose footprint tile nearest the unit lies
//!   within the sight. The visibility is asked, through the original's own slip, of the walk's
//!   first neighbour on each side (`local_18`, `local_24` are read once), not of the candidate;
//!   that neighbour can be a projectile, which the list holds too and the walk passes over
//!   (`crate::unit_list`).

use super::Target;
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The condition ids (`FUN_00617cfc`).
const READY_TO_FIRE_AGAIN: u16 = 2031;
const UNIT_ON_TILE_BORDERING_TARGET: u16 = 2032;
const TARGET_IS_NOT_DEFENSIVE_BUILDING: u16 = 2046;
const ENEMY_UNIT_IN_LOS: u16 = 5015;
/// The range of a unit that fights hand to hand (`DAT_008254dc`).
const MELEE_RANGE: f32 = 1.0;
/// What EnemyUnitInLOS adds to the sight before squaring it for the list walk
/// (`DAT_00825988`).
const WALK_MARGIN: f32 = 4.0;
/// The world's player, whose units are no one's enemy (player index 0).
const WORLD_PLAYER: u8 = 0;

impl World<'_> {
    /// The attack goal's answer to `id` for unit `index`, or EnemyUnitInLOS under any goal;
    /// `None` for the conditions answered elsewhere.
    pub(super) fn attack_goal_condition(&self, index: u32, id: u16, unit: &Unit) -> Option<bool> {
        assert!(unit.alive, "only the living ask");
        let attacking = matches!(unit.goal.target, Target::Unit { .. });
        // The goal's own unit (`+0x30`), dead where it stood when it was replaced this tick:
        // no case of 0060b5cb asks whether it lives.
        let target = self.goal_target(unit).and_then(|t| self.unit_or_replaced(t));
        let holds = match id {
            READY_TO_FIRE_AGAIN if attacking => self.reload_fresh(unit),
            UNIT_ON_TILE_BORDERING_TARGET => {
                attacking && target.is_some_and(|t| self.borders_target(unit, &t))
            }
            TARGET_IS_NOT_DEFENSIVE_BUILDING => {
                attacking
                    && target.is_some_and(|t| {
                        let kind = self.class_of(&t);
                        kind.maximum_velocity <= 0.0 && kind.attack == 0.0
                    })
            }
            ENEMY_UNIT_IN_LOS => self.enemy_unit_in_sight(index),
            _ => return None,
        };
        assert!(!holds || id == ENEMY_UNIT_IN_LOS || attacking, "the attack goal's hook");
        Some(holds)
    }

    /// ReadyToFireAgain's `stats+0x138 <= u+0x2a0`, signed: the timer still holds a whole
    /// reload.
    fn reload_fresh(&self, unit: &Unit) -> bool {
        let reload = self.class_of(unit).reload_milliseconds;
        let full = i32::try_from(reload).unwrap_or(i32::MAX);
        let fresh = full <= unit.reload_milliseconds;
        assert!(full >= 0, "a reload is not negative");
        assert!(!fresh || unit.reload_milliseconds >= 0, "a fresh timer is not negative");
        fresh
    }

    /// `IsUnitAdjacentToTarget_005f1089`: a hand-to-hand unit on the target's tile or on the
    /// ring round its footprint, a corner between two walls left out (`EEGetCornerTiles`'s 0,
    /// 005f114a).
    fn borders_target(&self, unit: &Unit, target: &Unit) -> bool {
        if self.class_of(unit).range != MELEE_RANGE || unit.held || target.held {
            // A held target's tile is -10000 on both axes, which no ring reaches.
            return false;
        }
        let own = crate::original::tile_of(self, unit, true);
        let corner = crate::original::tile_of(self, target, true);
        if own == corner {
            return true;
        }
        let size = self.class_of(target).tile_size.clamp(1, 16);
        let mut ring = super::places::Ring::new();
        self.ring(corner, i32::try_from(size).expect("a small footprint"), true, &mut ring);
        let borders = ring.tiles().contains(&own);
        assert!(ring.tiles().len() >= 4 * crate::map::index(size), "the sides at least");
        borders
    }

    /// `EnemyUnitInLOS_0062f730` for unit `index`: the walk along the world's list
    /// (`crate::unit_list`), a step back then a step on, each side until it runs out or meets a
    /// column beyond the reach.
    fn enemy_unit_in_sight(&self, index: u32) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let list = &*self.unit_list;
        if unit.scan_milliseconds >= 1 || unit.held || !list.is_linked(index) {
            return false;
        }
        let from = crate::original::tile_of(self, &unit, true);
        let sight = self.class_of(&unit).line_of_sight;
        let reach = (X87::load(sight) + WALK_MARGIN) * (X87::load(sight) + WALK_MARGIN);
        let reach = reach.store();
        // The visibility asked of every candidate on a side is its first neighbour's, which
        // can be a projectile (`crate::unit_list`).
        let seen = |first: Option<u32>| {
            first.is_some_and(|at| {
                if crate::unit_list::UnitList::is_projectile(at) {
                    return self.projectile_visible_to(at, unit.owner);
                }
                let other = &self.units()[crate::map::index(at)];
                crate::triggers::conditions::visible_to(self, other, unit.owner, true)
            })
        };
        let (mut back, mut on) = (list.previous(index), list.next(index));
        let (seen_behind, seen_ahead) = (seen(back), seen(on));
        #[allow(clippy::cast_precision_loss, reason = "a tile column, squared, as the fild")]
        let inside = |at: u32| {
            let column = i64::from(from.0) - i64::from(list.key(at));
            (column * column) as f32 <= reach
        };
        // A projectile is never a target (`IsTargetableClass_00631a09`): the walk passes it.
        let found = |at: u32, sees: bool| {
            sees && !crate::unit_list::UnitList::is_projectile(at)
                && self.enemy_in_sight(&unit, at, from, sight)
        };
        for _ in 0..=list.len() {
            back = back.filter(|at| inside(*at));
            if let Some(at) = back {
                if found(at, seen_behind) {
                    return true;
                }
                back = list.previous(at);
            }
            on = on.filter(|at| inside(*at));
            if let Some(at) = on {
                if found(at, seen_ahead) {
                    return true;
                }
                on = list.next(at);
            }
            if back.is_none() && on.is_none() {
                break;
            }
        }
        assert!(back.is_none() && on.is_none(), "the walk ends with both sides");
        false
    }

    /// EnemyUnitInLOS's test of one candidate, but its visibility: another player's at war with
    /// the unit's owner, not the world's, targetable, with 2 hit points or more, and its
    /// footprint tile nearest `from` within `sight`.
    fn enemy_in_sight(&self, unit: &Unit, at: u32, from: (i32, i32), sight: f32) -> bool {
        let other = &self.units()[crate::map::index(at)];
        if other.owner == unit.owner
            || other.owner == WORLD_PLAYER
            || !self.at_war(unit.owner, other.owner)
        {
            return false;
        }
        let kind = self.class_of(other);
        if !crate::struck::targetable(kind.unit_class, other.class)
            || other.hit_points < 2
            || other.held
        {
            return false;
        }
        assert!(from.0 >= 0 && from.1 >= 0, "the unit stands on the map");
        let near = crate::computer::targeting::nearest_footprint_tile(
            self,
            other,
            (from.0.unsigned_abs(), from.1.unsigned_abs()),
        );
        let (dx, dy) = (i64::from(from.0) - near.0, i64::from(from.1) - near.1);
        #[allow(clippy::cast_precision_loss, reason = "a squared tile distance, as the fild")]
        let squared = (dx * dx + dy * dy) as f32;
        // Passed over when `sight · sight < distance` (the sight is finite, so not NaN).
        let within = X87::load(sight) * sight >= squared;
        assert!(!within || other.standing(), "something to shoot at");
        within
    }
}

#[cfg(test)]
mod tests {
    use crate::behavior::{Goal, Target};
    use crate::world::tests::Fixture;

    /// UnitOnTileBorderingTarget: a hand-to-hand unit on a tile of the ring round its target's
    /// footprint, or on the target's own tile, borders it; two tiles away it does not.
    #[test]
    fn a_melee_unit_borders_its_target() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(2);
        let target = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let near = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let far = world.spawn(1, 1, 7.5, 5.5, None).unwrap();
        for id in [near, far] {
            let at = world.index_of(id).unwrap();
            let goal =
                Goal { target: Target::Unit { id: target, tile: (5, 5) }, ..Goal::default() };
            world.unit_mut(at).goal = goal;
        }
        let melee = world.class_of(&world.units()[0]).range == super::MELEE_RANGE;
        let answer = |world: &crate::world::World<'_>, id: u32| {
            let at = world.index_of(id).unwrap();
            let unit = world.units()[crate::map::index(at)];
            world.attack_goal_condition(at, super::UNIT_ON_TILE_BORDERING_TARGET, &unit)
        };
        assert_eq!(answer(&world, near), Some(melee), "the ring's corner");
        assert_eq!(answer(&world, far), Some(false), "two tiles off");
    }
}
