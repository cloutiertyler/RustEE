//! Conditions (`EEUnitClass::virtual_39` and the goals' slot-25 hooks; `notes/actions.md` 2).
//! A condition the port does not answer is false, as the original's switch answers ids it does
//! not list.

use super::{Goal, Target};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

// Condition ids (`FUN_00617cfc`).
const ENEMY_UNIT_DESTROYED: u16 = 2003;
pub(super) const UNIT_IN_WEAPON_RANGE: u16 = 2013;
const UNIT_NOT_ON_MAP: u16 = 2022;
/// The attack goal's target is out of sight (`EEUGAttackUnit::EvaluateCondition` 0060b5cb, case
/// 0x7e7), for the tracking scripts (`Stationary Target Tracking.tai`).
const ENEMY_UNIT_LEFT_LOS: u16 = 2023;
/// Someone valid hit the unit (`u+0x1dc` and `EEComplexUnit::HasValidAttacker`, case 0x7f5).
const AM_I_UNDER_ATTACK: u16 = 2037;
/// The attack goal's target is of family 3, the buildings (0060b5cb, case 0x7f6).
const ENEMY_IS_BUILDING: u16 = 2038;
/// The family of buildings (`class+0x4c4`).
const BUILDING_FAMILY: i32 = 3;
const ENEMY_UNIT_MOVING: u16 = 2025;
const ENEMY_NO_LONGER_VISIBLE: u16 = 2026;
/// The line of fire to the attack goal's target is blocked (0060b5cb, case 0x7fa).
const BLOCKED_BY_WALL: u16 = 2042;
const FACING_ENEMY_UNIT: u16 = 2027;
const INSIDE_FIRING_ARCH: u16 = 2028;
const ATTACKER_IS_RANGED: u16 = 2033;
const ENEMY_UNIT_MOVED: u16 = 2034;
const ENEMY_WITHIN_MINIMUM_RANGE: u16 = 2035;
const CEASE_FIRE: u16 = 2036;
const ATTACKER_IN_RETALIATION_RANGE: u16 = 2039;
const ATTACKER_IS_REACHABLE: u16 = 2040;
const CAN_DAMAGE_ATTACKER: u16 = 2041;
/// The recorded attacker's family is not the buildings' (case 0x7fb).
const ATTACKER_IS_NOT_BUILDING: u16 = 2043;
const RELOADED: u16 = 2044;
/// The volcano picks its next lava point (`EEUCBuilding_cpp_00600c6c`).
const CHOOSE_RANDOM_VOLCANO_TARGET: u16 = 2030;
/// An attack-ground goal's reload is over (`EEUGAttackGround::EvaluateCondition` 0060ac49).
const READY_TO_FIRE_AGAIN: u16 = 2031;
const CAN_FLEE: u16 = 2045;
const CAN_I_TARGET_ENEMIES: u16 = 2047;
const ENEMY_INSIDE_CONTACT_LOS: u16 = 2048;
const RETURNS_TO_CONTACT: u16 = 2049;
const CAN_I_MOVE_FREELY: u16 = 2050;
const CAN_I_PURSUE: u16 = 2051;
const HAS_CONTACT: u16 = 2052;
const ENEMY_HAS_NOT_MOVED: u16 = 2056;
const IDLE_OR_DEFENSELESS: u16 = 2057;
const ENEMY_UNIT_SPOTTED: u16 = 5004;
const ENEMY_UNIT_REACHABLE: u16 = 5005;
const GOAL_IS_LOCATION: u16 = 5009;
const GOAL_IS_UNIT: u16 = 5010;
const GOAL_IS_PLAYER_INITIATED: u16 = 5016;
const GOAL_IS_ATTACK_LOCATION: u16 = 5023;
const LOCATION_INSIDE_FIRING_ARCH: u16 = 2053;
const LOCATION_IN_WEAPON_RANGE: u16 = 2054;
/// The attack goal's target is an open gate's door (`crate::chains`).
const TARGET_IS_SPECIAL_ENEMY: u16 = 2055;
const ALWAYS_TRUE: u16 = 5018;
/// Fewer hit points than at the unit's last update (`u+0x29c` above `u+0x3c`, case 5000).
const TAKING_LIGHT_DAMAGE: u16 = 5000;
/// The unit's position has no tile of the map (case 0x13a3).
const LOCATION_OFF_MAP: u16 = 5027;
/// The unit stands further than `dbworld` row 78 from its tile's centre (case 0x13a4).
const LOCATION_WAY_OFF_MAP: u16 = 5028;
const GOAL_IS_NOT_PLAYER_INITIATED: u16 = 5021;
const UNIT_HAS_GOAL: u16 = 5022;
const RESOURCE_DEPLETED: u16 = 4008;
const MOVE_PREPARATION_COMPLETE: u16 = 8000;
/// The unit's top speed is above [`MOVING_SPEED_MIN`] (case 0x1f4c of the base switch, 0061b677).
const CAN_I_MOVE: u16 = 8012;
/// The top speed CanIMove must pass (`_DAT_008254f0`, 0.1).
const MOVING_SPEED_MIN: f32 = 0.1;
const ARRIVED_AT_MOVE_WAYPOINT: u16 = 9004;
const NEXT_WAYPOINT_RETRIEVED: u16 = 9005;
const NO_MORE_WAYPOINTS: u16 = 9006;
const UNIT_FACING_NOT_REQUIRED: u16 = 9014;
const COMPLETED_UNIT_FACING: u16 = 9015;
const ONE_WAYPOINT_REMAINING: u16 = 9017;
const SHOULD_MOVE_TO_NEXT_AUTO_WAYPOINT: u16 = 9016;
const GOAL_IS_NOT_ATTACK: u16 = 12014;
const SHOULD_I_RUN: u16 = 20000;
/// The goal is a move that may fight on the way (case 0x7ed of the switch at 0061b6e7).
const ATTACK_MOVE_ENABLED: u16 = 2029;

/// The unit classes (`class+0x4b4`) whose class object answers true in slot 4 (`004b129c`,
/// where the others' answer `004b129f`, false), read from the vtable each class takes in the
/// class factory (`EEUnitClass_cpp_0062188d`): the airplane (3, `EEUCAirplane` 008334c8, but
/// not class 28's 00832274), the ships (4), the land units (5, 8 and 15, `EEUCLand` 00832194;
/// 23, 008326e0), the helicopters (7) and their transports (17, 008329d0), the submarines
/// (10 and 27), and the priests (13, 14 and 26). The citizens (6), the land and naval
/// transports (16, 18), the Fortress (29), the buildings, the carriers and the rest answer
/// false.
const ATTACK_MOVERS: [i32; 13] = [3, 4, 5, 7, 8, 10, 13, 14, 15, 17, 23, 26, 27];
const SHOULD_I_RETALIATE: u16 = 20001;
const CAN_I_SEE_ENEMY: u16 = 20002;
/// The unit has been blocked past a random threshold (`notes/movement.md` 3.1), and the repath
/// that follows has run.
const OBSTACLE_DETECTED: u16 = 9000;
const REPATH_COMPLETED: u16 = 9003;
/// The blocked time ObstacleDetected waits for, `uniform(0.75, 1.25) × 4000` ms.
const OBSTACLE_MS: u32 = 4000;
/// ObstacleDetected's threshold scales (`DAT_00832064`, `DAT_00832068`).
const OBSTACLE_MELEE_SCALE: f32 = 0.5;
const OBSTACLE_BUILDER_SCALE: f32 = 1.5;
/// The citizens' unit classes (`class+0x4b4` 6 and 22).
const CITIZEN_CLASSES: [i32; 2] = [6, 22];

/// Path attempts an attack goal's reachability test allows (`EEUGAttackUnit_cpp_0060b1ea`).
const REACH_ATTEMPTS_MAX: u8 = 25;

impl World<'_> {
    /// Whether condition `id` holds for unit `index`, its goal read as its order: behind auto
    /// waypoints, [`World::condition`] puts the order there first.
    pub(super) fn goal_condition(&mut self, index: u32, id: u16) -> bool {
        let unit = &self.units()[crate::map::index(index)];
        assert!(unit.alive);
        // ResourceDepleted asked of a resource itself (its Dying script) is the base switch's:
        // its own amount is gone (`u+0x40 == 0`).
        if id == RESOURCE_DEPLETED && self.class_of(unit).resource_amount > 0 {
            return unit.amount == 0;
        }
        // A load-garrison goal's hooks answer first, as a goal's do.
        if let Some(holds) = self.garrison_condition(index, id) {
            return holds;
        }
        // An unload goal's hook (`EEUGUnloadTransport::EvaluateCondition` 00615fc4).
        if let Some(holds) = self.unload_condition(index, id) {
            return holds;
        }
        // A load goal's hooks (00614b6c over 00613b1a), for the transport or a passenger.
        if let Some(holds) = self.load_condition(index, id) {
            return holds;
        }
        if let Some(holds) = self.gate_condition(index, id) {
            return holds;
        }
        // The cast goal answers first, as a goal's hook does (`EEUGCastCalamity` 0060ea58).
        if let Some(holds) = self.cast_condition(index, id) {
            return holds;
        }
        let unit = &self.units()[crate::map::index(index)];
        // The elapsed conditions read the head goal's stamp (`super::stamps`).
        if let Some(holds) = super::stamps::elapsed(unit, id, self.now_milliseconds()) {
            return holds;
        }
        // A helicopter's class answers MovePreparationComplete itself (`crate::hover`).
        if let Some(holds) = self.hover_condition(unit, id) {
            return holds;
        }
        if let Some(holds) = self.priest_condition(index, id) {
            return holds;
        }
        if let Some(holds) = self.citizen_condition(index, id) {
            return holds;
        }
        if let Some(holds) = self.healer_condition(index, id) {
            return holds;
        }
        if let Some(holds) = self.flight_condition(index, id) {
            return holds;
        }
        if let Some(holds) = self.airport_condition(index, id) {
            return holds;
        }
        // None of those changes the unit; the rest are answered from a copy of it.
        let unit = self.units()[crate::map::index(index)];
        if let Some(holds) = self.herd_condition(&unit, id) {
            return holds;
        }
        // The attack goal's rarer conditions, and EnemyUnitInLOS (`attack_conditions`).
        if let Some(holds) = self.attack_goal_condition(index, id, &unit) {
            return holds;
        }
        let holds = match id {
            ALWAYS_TRUE => true,
            GOAL_IS_LOCATION => matches!(unit.goal.target, Target::Location { .. }),
            GOAL_IS_UNIT => matches!(unit.goal.target, Target::Unit { .. }),
            GOAL_IS_PLAYER_INITIATED => unit.goal.is_some() && unit.goal.player,
            GOAL_IS_NOT_PLAYER_INITIATED => !(unit.goal.is_some() && unit.goal.player),
            UNIT_HAS_GOAL => unit.goal.is_some(),
            GOAL_IS_NOT_ATTACK => !attacks(&unit.goal),
            TAKING_LIGHT_DAMAGE => unit.seen_hit_points > unit.hit_points,
            LOCATION_OFF_MAP => self.position_off_map(&unit),
            LOCATION_WAY_OFF_MAP => self.way_off_map(&unit),
            // The head goal answers both (`crate::behavior::unit_facing`).
            UNIT_FACING_NOT_REQUIRED => self.facing_not_required(&unit),
            COMPLETED_UNIT_FACING => self.completed_unit_facing(index),
            FACING_ENEMY_UNIT | INSIDE_FIRING_ARCH | LOCATION_INSIDE_FIRING_ARCH => {
                self.faces_goal(&unit, id)
            }
            GOAL_IS_ATTACK_LOCATION => matches!(unit.goal.target, Target::Ground { .. }),
            LOCATION_IN_WEAPON_RANGE => match unit.goal.target {
                Target::Ground { x, y, .. } => self.ground_in_range(index, (x, y)),
                _ => false,
            },
            RELOADED => unit.reload_milliseconds == 0,
            TARGET_IS_SPECIAL_ENEMY => self.target_is_open_gate(&unit),
            CHOOSE_RANDOM_VOLCANO_TARGET => self.choose_lava_target(index),
            READY_TO_FIRE_AGAIN if matches!(unit.goal.target, Target::Ground { .. }) => {
                unit.reload_milliseconds == 0
            }
            // A building asks nothing until it is finished (`EEUCBuilding::EvaluateCondition`
            // 00601a4b, `+0x340`): its site runs its script, but looks for no enemy.
            ENEMY_UNIT_SPOTTED => !unit.foundation && self.target_scan(index),
            CAN_I_SEE_ENEMY => {
                (self.stance(&unit).engages || self.attack_move_pending(&unit))
                    && self.target_scan(index)
            }
            ATTACK_MOVE_ENABLED => self.attack_move_enabled(&unit),
            OBSTACLE_DETECTED => self.obstacle_detected(index, &unit),
            REPATH_COMPLETED => unit.blocked_ms == 0.0,
            SHOULD_MOVE_TO_NEXT_AUTO_WAYPOINT => self.should_move_to_next_auto_waypoint(index),
            // The getter's answer (`GetMaxSpeed_0046123f`, a group's pace when it keeps one)
            // must be above 0.1: a transport at a waypoint of its load moves on
            // (`Load Container.tai`'s PickedUpLoadableUnits), one short of its unload point
            // plans again (`Transport.tai`'s ReacquireGoal).
            CAN_I_MOVE => self.top_speed_of(&unit) > MOVING_SPEED_MIN,
            MOVE_PREPARATION_COMPLETE
            | NEXT_WAYPOINT_RETRIEVED
            | NO_MORE_WAYPOINTS
            | ARRIVED_AT_MOVE_WAYPOINT
            | ONE_WAYPOINT_REMAINING => self.movement(index, id),
            _ => match self.explore_condition(&unit, id) {
                Some(answer) => answer,
                None => match self.patrol_condition(&unit, id) {
                    Some(answer) => answer,
                    None => self.fighting(index, id, &unit),
                },
            },
        };
        assert!(self.units()[crate::map::index(index)].alive, "conditions never kill");
        assert!(id != 0 || !holds, "an unknown condition never holds");
        holds
    }

    /// FacingEnemyUnit, EnemyUnitInsideFiringArch (the attack goal's hook) and
    /// LocationInsideFiringArch (the ground goal's): the goal's target within 2.5° of the
    /// facing, or within half the firing arc (`IsPointInsideFiringArc_0061fcaf`); false under any
    /// other goal, whose hook does not answer. An airplane's own evaluator
    /// (`EEUCAirplane::EvaluateCondition` 005fe2d8) has no case for the three, so a fighter
    /// fires only with its target inside its arc, and circles back for it otherwise.
    fn faces_goal(&self, unit: &Unit, id: u16) -> bool {
        let ground = matches!(unit.goal.target, Target::Ground { .. });
        if ground != (id == LOCATION_INSIDE_FIRING_ARCH) {
            return false;
        }
        // A cast goal has a point to aim at, but answers only its own conditions (`casts`).
        if !ground && !matches!(unit.goal.target, Target::Unit { .. }) {
            return false;
        }
        let Some(point) = self.aim_point(unit) else { return false };
        assert!(point.0.is_finite() && point.1.is_finite(), "a point to face");
        let holds = if id == FACING_ENEMY_UNIT {
            self.faces(unit, point)
        } else {
            self.inside_arc(unit, point)
        };
        assert!(unit.goal.is_some(), "only a goal's target is faced");
        assert!(ground || matches!(unit.goal.target, Target::Unit { .. }), "an attack goal");
        holds
    }

    /// ObstacleDetected (`EEUnitClass::EvaluateCondition`, disassembly 0061bd3f..0061be2b): at
    /// once while the unit holds a blocker (`+0x20c`, `crate::behavior::repath`), with no
    /// draw; else whether its blocked time passes a random threshold, `uniform(0.75, 1.25) ×
    /// 4000` ms on the synchronized generator (`FUN_005531a8`; `notes/movement.md` 3.1),
    /// drawn at every such evaluation, as the original's is: traced on NeoEE, ReacquireGoal's
    /// transitions draw twice for a unit not blocked at all
    /// (`EEUnitAction::EvaluateTransition_00618ccb`, `notes/parity.md` 7.12). When it passes,
    /// the blocked time is cleared.
    ///
    /// The threshold is whole milliseconds: the unstored draw `fimul`'d by 4000, stored as
    /// `f32` and rounded by `fistp`; a moving hand-to-hand unit whose order attacks a unit
    /// halves it, a moving citizen (unit class 6 or 22) whose order builds takes one and a half
    /// times it (`DAT_00832064`, `DAT_00832068`), each product stored and rounded again.
    fn obstacle_detected(&mut self, index: u32, unit: &Unit) -> bool {
        if unit.blocker.is_some() {
            return true;
        }
        #[allow(clippy::cast_precision_loss, reason = "4000 is exact")]
        let product = self.random_range_unrounded(0.75, 1.25) * OBSTACLE_MS as f32;
        let mut threshold = crate::scalar::round_ties_even(product.store());
        let (least_ms, most_ms) = (OBSTACLE_MS * 3 / 4, OBSTACLE_MS * 5 / 4);
        assert!(threshold >= 0, "a positive threshold");
        let threshold_ms = threshold.unsigned_abs();
        assert!((least_ms..=most_ms).contains(&threshold_ms), "within the draw's range");
        let class = self.class_of(unit);
        let auto = unit.chain.head(&unit.goal).is_some();
        let order = if auto { unit.chain.order } else { unit.goal };
        let moving = unit.speed > 0.0;
        let factor = if class.melee && moving && matches!(order.target, Target::Unit { .. }) {
            Some(OBSTACLE_MELEE_SCALE)
        } else if CITIZEN_CLASSES.contains(&class.unit_class)
            && moving
            && matches!(order.target, Target::Build { .. })
        {
            Some(OBSTACLE_BUILDER_SCALE)
        } else {
            None
        };
        if let Some(factor) = factor {
            #[allow(clippy::cast_precision_loss, reason = "a threshold of milliseconds")]
            let scaled = (X87::load_double(f64::from(threshold_ms)) * factor).store();
            threshold = crate::scalar::round_ties_even(scaled);
        }
        // The threshold is `fild`'d whole and compared with the blocked time's `f32`.
        let passed = f64::from(unit.blocked_ms) > f64::from(threshold);
        if passed {
            self.unit_mut(index).blocked_ms = 0.0;
        }
        assert!(unit.blocked_ms > 0.0 || !passed, "an unblocked unit has met no obstacle");
        passed
    }

    /// Conditions about the goal's target, the stance and the attacker.
    fn fighting(&mut self, index: u32, id: u16, unit: &Unit) -> bool {
        // The goal's own unit (`+0x30`), dead where it stood when it was replaced this tick:
        // no case of 0060b5cb asks whether it lives.
        let target = self.goal_target(unit).and_then(|t| self.unit_or_replaced(t));
        let class = self.class_of(unit);
        let stance = self.stance(unit);
        let holds = match id {
            // Answered by an attack goal only (its slot-25 hook): false under any other goal.
            ENEMY_UNIT_DESTROYED => {
                matches!(unit.goal.target, Target::Unit { .. })
                    && target.is_none_or(|t| !t.standing() || t.held)
            }
            UNIT_NOT_ON_MAP => target.is_some_and(|t| t.held),
            // A friendly target (its own player's, or one its owner's stance table does not
            // hold hostile) unless the unit is in a herd (`u+0x200`, 0060b5cb case 0x7f4).
            CEASE_FIRE => {
                target.is_some_and(|t| t.owner == unit.owner || !self.at_war(unit.owner, t.owner))
                    && self.herd_of(unit.id).is_none()
            }
            BLOCKED_BY_WALL => self.blocked_by_wall(unit, target.as_ref()),
            // The target's body moving (`+0x238` above 0) outside half the firing arc
            // (`IsUnitFacingTarget_0061fc51` mode 1, at its position).
            ENEMY_UNIT_MOVING => {
                matches!(unit.goal.target, Target::Unit { .. })
                    && target.is_some_and(|t| t.speed > 0.0 && !self.inside_arc(unit, (t.x, t.y)))
            }
            UNIT_IN_WEAPON_RANGE => {
                let range = class.range;
                let target = self.target_index(unit);
                target.is_some_and(|t| {
                    let modelled = self.unit_in_weapon_range(index, t);
                    modelled.unwrap_or_else(|| self.within(index, t, range))
                })
            }
            ENEMY_WITHIN_MINIMUM_RANGE => self.within_minimum_range(unit, target.as_ref()),
            // For a human owner (player slot 29) or a unit that sees less far than it shoots:
            // the target is not visible to the owner (`IsUnitVisibleToPlayer_00631b64` with
            // 0, 0060b5cb case 0x7ea); never otherwise.
            ENEMY_NO_LONGER_VISIBLE => target.is_some_and(|t| {
                (self.is_human(unit.owner) || class.line_of_sight < class.range)
                    && !crate::triggers::conditions::visible_to(self, &t, unit.owner, false)
            }),
            // Seeing less far than it shoots, whether its owner no longer sees the target; else
            // whether its sight squared, unrounded, is below `DistanceToUnit_00489d06` (case
            // 0x7e7).
            ENEMY_UNIT_LEFT_LOS => target.is_some_and(|t| {
                if class.line_of_sight < class.range {
                    !crate::triggers::conditions::visible_to(self, &t, unit.owner, false)
                } else {
                    let sight = X87::load(class.line_of_sight);
                    sight * sight < self.distance_to_unit(unit, &t)
                }
            }),
            ENEMY_IS_BUILDING => {
                target.is_some_and(|t| self.class_of(&t).family == BUILDING_FAMILY)
            }
            // The attack goals' hooks answer it alone (0060b5cb and 0060ac49, case 0x7f1), about
            // the unit itself: a Prophet walking to cast, ranged as he is, never turns to face
            // his target by it.
            ATTACKER_IS_RANGED => {
                matches!(unit.goal.target, Target::Unit { .. } | Target::Ground { .. })
                    && class.range > 1.0
            }
            // The attack goal's too: neither holds under any other.
            ENEMY_UNIT_MOVED | ENEMY_HAS_NOT_MOVED => {
                // A target off the map has the tile (-10000, -10000) (`TakeUnitOffMap_005ef8a8`),
                // never the one recorded (0060b827, 0060b8b7): it has moved.
                let moved = match (unit.goal.target, target) {
                    (Target::Unit { tile, .. }, Some(t)) => {
                        let (x, y) = self.anchor(&t);
                        if t.held {
                            // Unless the goal was made while it was off the map already.
                            tile != super::INDOORS
                        } else {
                            (u32::from(tile.0), u32::from(tile.1)) != (x, y)
                        }
                    }
                    _ => false,
                };
                matches!(unit.goal.target, Target::Unit { .. }) && (id == ENEMY_UNIT_MOVED) == moved
            }
            ENEMY_UNIT_REACHABLE => self.enemy_unit_reachable(index, unit),
            ENEMY_INSIDE_CONTACT_LOS => self.inside_contact_sight(unit, target.as_ref()),
            HAS_CONTACT => unit.contact.is_some(),
            // A move that may fight on the way overrides the stance (0061b7dc, 0061b80a): it
            // keeps the unit from fleeing or going back to its contact point, and lets it
            // target, pursue and move freely. Each asks after the stance's own byte.
            CAN_FLEE => stance.flees && !self.attack_move_pending(unit),
            CAN_I_TARGET_ENEMIES => stance.engages || self.attack_move_pending(unit),
            RETURNS_TO_CONTACT => stance.returns_to_contact && !self.attack_move_pending(unit),
            CAN_I_PURSUE => stance.pursues_past_contact || self.attack_move_pending(unit),
            CAN_I_MOVE_FREELY => {
                stance.moves_freely
                    || if class.melee {
                        stance.melee_moves_freely
                    } else {
                        stance.ranged_moves_freely
                    }
                    || self.attack_move_pending(unit)
            }
            _ => self.attacker_condition(index, id, unit),
        };
        assert!(unit.alive);
        assert!(!holds || id != CAN_FLEE || stance.flees);
        holds
    }

    /// EnemyWithinMinimumRange (2035, case 0x7f3): under an attack goal, the squared flat
    /// distance from the unit to its target (`SquaredDistanceToAimPoint_00633541`: the
    /// target's position for a hand-to-hand class, `+0x61a`, else its aim point,
    /// `GetAimPoint_00633413`); under an attack-ground goal, the squared distance in three
    /// dimensions from the unit's position to the goal's point (`FUN_0060a86b`,
    /// `(dx² + dy²) + dz²` on the stack). Either below the class's minimum range squared
    /// (`class+0x41c`, multiplied on the stack). False under any other goal.
    fn within_minimum_range(&self, unit: &Unit, target: Option<&Unit>) -> bool {
        let class = self.class_of(unit);
        let squared = match unit.goal.target {
            Target::Unit { .. } => {
                let Some(target) = target else { return false };
                let aim = if class.melee {
                    (target.x, target.y)
                } else {
                    let point = self.struck_point(target);
                    (point[0], point[1])
                };
                crate::weapon_range::flat_squared((unit.x, unit.y), aim)
            }
            Target::Ground { x, y, point } => {
                let [px, py, pz] = self.ground_goal_point((x, y), point);
                let (dx, dy, dz) =
                    (X87::load(unit.x) - px, X87::load(unit.y) - py, X87::load(unit.z) - pz);
                dx * dx + dy * dy + dz * dz
            }
            _ => return false,
        };
        let minimum = X87::load(class.minimum_range) * class.minimum_range;
        assert!(squared >= 0.0, "a square");
        assert!(minimum >= 0.0, "a square");
        squared < minimum
    }

    /// EnemyInsideInitialContactLOS (2048, case 0x800): under an attack or attack-ground goal,
    /// the squared distance from the initial contact point (`u+0x118`) to the target's aim
    /// point or the goal's point, its height zeroed (`GE3DPoint::DistanceToSquared`, 0061b831 to
    /// 0061b880), at most the unit's sight squared (`stats+0xa4`, multiplied on the stack). The
    /// original reads `u+0x118` whether or not a contact is held; every script asks it after CheckRange,
    /// whose entry records one, so the port answers false with none **[port]**. The contact's own
    /// height counts: 0 for most units, but an airplane records the height it flew at
    /// (005fc3ef), so its square shortens how far it follows.
    fn inside_contact_sight(&self, unit: &Unit, target: Option<&Unit>) -> bool {
        let aim = match unit.goal.target {
            Target::Unit { .. } => {
                let Some(target) = target else { return false };
                let point = self.struck_point(target);
                (point[0], point[1])
            }
            Target::Ground { x, y, point } => {
                let point = self.ground_goal_point((x, y), point);
                (point[0], point[1])
            }
            _ => return false,
        };
        let Some(contact) = unit.contact else { return false };
        let from = [contact.0, contact.1, unit.contact_height];
        let squared = crate::physical::distance_squared(from, [aim.0, aim.1, 0.0]);
        let sight = self.class_of(unit).line_of_sight;
        let reach = X87::load(sight) * sight;
        assert!(squared >= 0.0, "a square");
        assert!(reach >= 0.0, "a square");
        squared <= reach
    }

    /// BlockedByWall (2042, the attack goal's hook 0060b5cb case 0x7fa): under an attack goal, a
    /// unit that may not shoot high (`stats+0x15c` clear) whose line of fire to its target
    /// (`FindLineOfFireBlocker_00637f5a`) is blocked. A target with no hit points left, or none,
    /// is never blocked (00637f5a's own test); without the models the line is clear.
    fn blocked_by_wall(&self, unit: &Unit, target: Option<&Unit>) -> bool {
        if !matches!(unit.goal.target, Target::Unit { .. }) || self.class_of(unit).shoots_high {
            return false;
        }
        let Some(target) = target.filter(|t| t.standing() && !t.held) else { return false };
        let blocked = self.line_of_fire(unit, target).is_some_and(|walk| walk.blocked);
        assert!(target.hit_points > 0, "a living target");
        assert!(!blocked || self.models.is_some(), "only the models block");
        blocked
    }

    /// `DistanceToUnit_00489d06`: from the unit's position to the target's body (its position),
    /// or for a target with no body (a simple object) its tile's corner, the differences and
    /// `dy·dy + dx·dx` unrounded on the stack.
    pub(crate) fn distance_to_unit(&self, unit: &Unit, target: &Unit) -> X87 {
        let complex = crate::units::is_complex(self.class_of(target), target.class);
        #[allow(clippy::cast_precision_loss, reason = "tiles of the map are exact")]
        let (x, y) = if complex {
            (X87::load(target.x), X87::load(target.y))
        } else {
            let (x, y) = self.anchor(target);
            (X87::load_double(f64::from(x)), X87::load_double(f64::from(y)))
        };
        let (dx, dy) = (X87::load(unit.x) - x, X87::load(unit.y) - y);
        let squared = dy * dy + dx * dx;
        assert!(squared >= 0.0, "a square");
        assert!(complex || target.tile().0 < self.map().side(), "a simple object on the map");
        squared
    }

    /// EnemyUnitReachable (5005, `EEUGAttackUnit::EnemyUnitReachable_0060b1ea`): the goal has
    /// tried at most 25 paths. When it fails, the unit gives the target up for 30 seconds
    /// unless it already has, the target and itself still where they stood
    /// (`crate::behavior::unreachable`). A hand-to-hand class (`class+0x61a`) first needs the
    /// target in its own zone (`InSameZone_005ecad0` of the unit, asked about the target,
    /// `crate::zones`: a bird over an edge line is out of a walker's, whose zone is its own to
    /// judge and not the bird's), then the path test (`CanPathToUnit_0062d696`, `crate::can_path`)
    /// must pass.
    fn enemy_unit_reachable(&mut self, index: u32, unit: &Unit) -> bool {
        // The goal's own unit (`+0x30`): one replaced earlier in the tick is still asked about,
        // dead where it stood.
        let target = self.goal_target(unit).and_then(|t| self.unit_or_replaced(t));
        let zoned = |t: &Unit| !self.class_of(unit).melee || self.in_same_zone(unit, t);
        let near = target.filter(zoned);
        let pathed = near.is_some_and(|t| self.can_path_to_body(index, &t).0);
        let reachable = pathed && unit.goal.tried() <= REACH_ATTEMPTS_MAX;
        if let Some(target) = target.filter(|_| !reachable) {
            if !self.marked_body_unreachable(index, &target, true) {
                self.mark_body_unreachable(index, &target);
            }
        }
        assert!(!reachable || target.is_some(), "only a known target is reached");
        assert!(unit.alive, "a living unit asks");
        reachable
    }

    /// AttackMoveEnabled (2029, case 0x7ed): the goal is a location goal, the unit's class
    /// answers true in slot 4 ([`ATTACK_MOVERS`]), and the goal's no-engage byte (`+0x30`) is
    /// clear. An auto waypoint at the head answers with its own byte, copied when it was made
    /// (`CreateAutoWaypointGoals_004a26e3`, `Chain::engages`).
    fn attack_move_enabled(&self, unit: &Unit) -> bool {
        let Target::Location { facing, .. } = unit.goal.target else { return false };
        let class = self.class_of(unit).unit_class;
        let enabled = ATTACK_MOVERS.contains(&class) && facing.engage;
        assert!(!enabled || unit.goal.is_some(), "a goal to move by");
        assert!(ATTACK_MOVERS.len() == 13, "the classes read");
        assert!(!enabled || facing.engage, "only with the byte clear");
        enabled
    }

    /// Whether a move that may fight on the way is pending (`IsAttackMovePending_0061c251`):
    /// some goal of queue 0, the head first and then those waiting behind it, is a location goal
    /// with its no-engage byte (`+0x30`) clear. A walk's auto waypoints, each with its own byte,
    /// and the goal they lead to are goals of the queue too, under way, interrupted or behind an
    /// attack (`Chain::order`, which the port keeps out of the queue).
    pub(crate) fn attack_move_pending(&self, unit: &Unit) -> bool {
        let engages =
            |goal: &Goal| matches!(goal.target, Target::Location { facing, .. } if facing.engage);
        let queued = self.goals_queued(unit);
        let front = queued.first().copied().unwrap_or_default();
        let walks = unit.chain.head(&unit.goal).is_some()
            || unit.chain.waits_behind(&unit.goal, &front)
            || self.chain_waits(unit);
        let pending = engages(&unit.goal)
            || queued.iter().any(engages)
            || (walks && (unit.chain.any_engages() || self.far_engages(&unit.chain)));
        assert!(queued.len() <= crate::goal_queues::QUEUED_MAX, "a bounded queue");
        assert!(!pending || unit.goal.is_some() || !queued.is_empty(), "a goal pending");
        assert!(unit.alive || !pending, "the dead have no move pending");
        pending
    }

    /// Conditions about who last hit the unit (`u+0x1dc`), and the retaliation tests (cases
    /// 0x7f5 to 0x7fb, 0x809, 20000 and 20001 of 0061b677). Only AmIUnderAttack, ShouldIRun and
    /// ShouldIRetaliate ask `HasValidAttacker` (which forgets a stale attacker), each at its own
    /// point of the test; the rest read the recorded attacker as it stands.
    /// Those three ask only whether the reference is set (0061b6fd, 0061c14f, 0061c020), and an
    /// attacker's body deleted since still sets it: so an attacker that is gone altogether is
    /// forgotten here too, which a computer player's danger test (00463b77) then sees.
    fn attacker_condition(&mut self, index: u32, id: u16, unit: &Unit) -> bool {
        let recorded = unit.attacker.and_then(|a| self.body_named(a));
        let stance = self.stance(unit);
        let order = unit.order_goal();
        let not_ordered = !(order.is_some() && order.player);
        let holds = match id {
            // Case 0x7f5: `u+0x1dc` set and still attacking.
            AM_I_UNDER_ATTACK => self.valid_attacker(index).is_some(),
            // Case 0x7f7: the recorded attacker within the retaliation range.
            ATTACKER_IN_RETALIATION_RANGE => {
                recorded.is_some_and(|a| self.retaliation_near(unit, &a))
            }
            // Case 0x7f8: the recorded attacker in the unit's zone (`InSameZone_005ecad0`, the
            // unit in ECX).
            ATTACKER_IS_REACHABLE => recorded.is_some_and(|a| self.in_same_zone(unit, &a)),
            // Case 0x7f9: the unit's ammunition can hurt the recorded attacker.
            CAN_DAMAGE_ATTACKER => recorded.is_some_and(|a| self.can_hurt(unit, &a)),
            // Case 0x7fb: the recorded attacker is not of the buildings' family.
            ATTACKER_IS_NOT_BUILDING => {
                recorded.is_some_and(|a| self.class_of(&a).family != BUILDING_FAMILY)
            }
            IDLE_OR_DEFENSELESS => self.idle_or_defenseless(unit),
            // Case 20000: the flee byte, then no move that may fight (0061c138), then the
            // attacker still attacking, then no order of the player's.
            SHOULD_I_RUN => {
                stance.flees
                    && !self.attack_move_pending(unit)
                    && self.valid_attacker(index).is_some()
                    && not_ordered
            }
            SHOULD_I_RETALIATE => self.should_retaliate(index, unit),
            _ => false,
        };
        assert!(!holds || id != SHOULD_I_RUN || stance.flees);
        assert!(!holds || recorded.is_some() || id == IDLE_OR_DEFENSELESS);
        holds
    }

    /// ShouldIRetaliate (case 20001 of 0061b677), in the original's order: the attacker still
    /// attacking (`HasValidAttacker`), the engage byte or a move that may fight, no order of the
    /// player's, the unit's ammunition able to hurt the attacker, a goal (when there is one)
    /// attacking a defenceless building, the attacker within the retaliation range, and in the
    /// unit's zone.
    fn should_retaliate(&mut self, index: u32, unit: &Unit) -> bool {
        let Some(attacker) = self.valid_attacker(index) else { return false };
        let stance = self.stance(unit);
        if !(stance.engages || self.attack_move_pending(unit)) {
            return false;
        }
        // The order behind any auto waypoints (`u+0x1ec`).
        let ordered = Unit { goal: unit.order_goal(), ..*unit };
        if ordered.goal.is_some() && ordered.goal.player {
            return false;
        }
        if !self.can_hurt(unit, &attacker) {
            return false;
        }
        if ordered.goal.is_some() && !self.attacks_defenceless_building(&ordered) {
            return false;
        }
        let holds = self.retaliation_near(unit, &attacker) && self.in_same_zone(unit, &attacker);
        assert!(!holds || stance.engages || self.attack_move_pending(unit));
        assert!(!holds || !(ordered.goal.is_some() && ordered.goal.player), "not the player's");
        holds
    }

    /// The attacker's class can be damaged ([`World::damageable`]) and the family table as read
    /// (`DAT_008d200c[family +0x4c4][ammunition +0x4c8]`) is not 0 at its family and the unit's ammunition (cases 0x7f9 and 20001).
    fn can_hurt(&self, unit: &Unit, attacker: &Unit) -> bool {
        let theirs = self.class_of(attacker);
        if !self.damageable(attacker.class) {
            return false;
        }
        let ammunition = self.class_of(unit).ammo_type;
        let fraction = self.rules.combat.family_fraction(
            theirs.family,
            ammunition,
            crate::combat::Handicap::None,
        );
        assert!(fraction.is_finite(), "a fraction of the table");
        assert!(theirs.combat_type.is_some(), "a class that can be damaged");
        fraction != 0.0
    }

    /// The squared flat distance to the attacker (`UnitSquaredDistance2D_00406d5e`) is under
    /// the retaliation range squared, compared unrounded (0061b95b, 0061c117): a computer player's (`owner+0x9b4`, its `+0xc40`) or the
    /// game's (`DAT_008d0530`), both `dbcpbehavior` attribute 48 squared. Set AI Variable 48
    /// writes a computer player's field as the trigger gives it, not squared (005b0581).
    /// An attacker that is aboard or indoors stands at (-10000, -10000) there
    /// (`TakeUnitOffMap_005ef8a8`), so one that shot from a ship is out of range.
    fn retaliation_near(&self, unit: &Unit, attacker: &Unit) -> bool {
        let off = crate::missiles::OFF_MAP;
        let place = |u: &Unit| if u.held { (off, off) } else { (u.x, u.y) };
        let squared = crate::weapon_range::flat_squared(place(unit), place(attacker));
        let set = self.ai_variables.float(unit.owner, super::RETALIATION_RANGE);
        let near = squared < set.unwrap_or(self.retaliation_range_squared);
        assert!(squared >= 0.0, "a square");
        assert_ne!(attacker.id, unit.id, "nobody attacks itself");
        near
    }

    /// UnitIdleOrAttackingDefenselessBuilding (case 0x809): no goal, or
    /// [`World::attacks_defenceless_building`].
    fn idle_or_defenseless(&self, unit: &Unit) -> bool {
        let holds = !unit.goal.is_some() || self.attacks_defenceless_building(unit);
        assert!(holds || unit.goal.is_some(), "no goal always holds");
        assert!(!holds || unit.alive, "the living ask");
        holds
    }

    /// The goal is an attack on a unit (type 2) whose class is a building's (slot 21,
    /// `vtable+0x54`) and whose attack (`stats+0xd8`) is 0.
    pub(super) fn attacks_defenceless_building(&self, unit: &Unit) -> bool {
        let Target::Unit { id, .. } = unit.goal.target else { return false };
        let Some(target) = self.unit_or_replaced(id) else { return false };
        let class = self.class_of(&target);
        let holds = crate::units::is_building(class) && class.attack == 0.0;
        assert!(!holds || class.attack == 0.0, "defenceless");
        assert!(matches!(unit.goal.target, Target::Unit { .. }), "an attack goal");
        holds
    }

    /// The last attacker (`u+0x1dc`) while it is still attacking this unit
    /// (`EEComplexUnit::HasValidAttacker` 005f1214, read with the disassembly); a stale one is
    /// forgotten. An attack goal (`EEUGAttackUnit`) on this unit holds when the attacker's
    /// weapon reaches it ([`World::unit_in_weapon_range`], the attacker in ECX) and either this
    /// unit's own class shoots over obstacles (`class+0x5e9`) or may shoot high
    /// (`stats+0x15c`), as the code reads them from `this`, or no line-of-fire blocker stands
    /// from the attacker to it (`FUN_00637f5a`). A ground goal (`EEUGAttackGround`) holds while
    /// this unit stands within the attacker's area effect (`stats+0xa0`) of its point, the
    /// squares summed unrounded. Life and place are not asked: a dead attacker's goals were
    /// dropped as it died. Any other goal forgets the attacker. The port's unscripted attacker is
    /// tested by the goal its order stands for ([`standing_attack`]), and without the models
    /// the weapon test is taken as passed **[port]**.
    pub(super) fn valid_attacker(&mut self, index: u32) -> Option<Unit> {
        let unit = self.units()[crate::map::index(index)];
        let found = unit.attacker.and_then(|a| self.index_of(a));
        let attacker = found.filter(|a| {
            let attacker = self.units()[crate::map::index(*a)];
            !attacker.deleted && attacker.alive
        });
        let kept = attacker.filter(|a| self.attacks_still(*a, index));
        if kept.is_none() {
            self.unit_mut(index).attacker = None;
        }
        let kept = kept.map(|a| self.units()[crate::map::index(a)]);
        assert!(kept.is_none_or(|a| Some(a.id) == unit.attacker));
        assert!(kept.is_some() || self.units()[crate::map::index(index)].attacker.is_none());
        kept
    }

    /// `HasValidAttacker`'s test of unit `attacker`'s goal against unit `index` (see
    /// [`World::valid_attacker`]). The weapon test leaves the attacker on the mount that
    /// reached (`+0x2e8`), and the line of fire after it starts from that mount: 00637f5a
    /// reads the unit itself (005f129f).
    fn attacks_still(&mut self, attacker: u32, index: u32) -> bool {
        let shooter = self.units()[crate::map::index(attacker)];
        let unit = self.units()[crate::map::index(index)];
        assert_ne!(attacker, index, "nobody attacks itself");
        match standing_attack(&shooter) {
            Target::Unit { id, .. } if id == unit.id => {
                if !self.unit_in_weapon_range(attacker, index).unwrap_or(true) {
                    return false;
                }
                let own = self.class_of(&unit);
                if own.ignores_line_of_fire || own.shoots_high {
                    return true;
                }
                let shooter = self.units()[crate::map::index(attacker)];
                let blocked = self.line_of_fire(&shooter, &unit).is_some_and(|w| w.blocked);
                !blocked
            }
            Target::Ground { x, y, point } => {
                let (px, py) = point.plane((x, y));
                let (dx, dy) = (X87::load(unit.x) - px, X87::load(unit.y) - py);
                let radius = self.class_of(&shooter).area_effect;
                let within = dx * dx + dy * dy <= X87::load(radius) * radius;
                assert!(radius.is_finite(), "an area effect");
                within
            }
            // Any other goal (or one on another unit) is no attack on this one.
            _ => false,
        }
    }

    pub(crate) fn target_index(&self, unit: &Unit) -> Option<u32> {
        let target = self.goal_target(unit).and_then(|t| self.index_of(t));
        let alive = target.filter(|t| {
            let target = self.units()[crate::map::index(*t)];
            target.standing() && !target.held
        });
        assert!(alive.is_none() || target.is_some());
        assert!(alive.is_none() || unit.goal.is_some());
        alive
    }

    /// `unit`'s attack target as its goal sees it. The attack goal's destination (0060af05), the
    /// fliers' PrepareToMove entries (`00604bbe`, `005fbba0`), the take-off (`005fb8e7`) and the
    /// steering (`005fd12f`) read the goal's unit (`+0x30`) with no test of its life: one killed
    /// is still made for where it lay, and so is one deleted since, for the goal holds a
    /// reference to it and its removal leaves its place (`EEUnit::RemoveFromWorld` 0061637d), and
    /// one aboard a transport stands off the map (`TakeUnitOffMap_005ef8a8`). One replaced
    /// earlier in the tick is read as the dead unit it was ([`World::unit_or_replaced`]).
    pub(crate) fn target_body(&self, unit: &Unit) -> Option<Unit> {
        let mut body = self.goal_target(unit).and_then(|t| self.body_named(t))?;
        if body.held {
            (body.x, body.y) = (crate::missiles::OFF_MAP, crate::missiles::OFF_MAP);
        }
        assert!(unit.goal.is_some(), "a goal's target");
        assert!(Some(body.id) == self.goal_target(unit), "the one it names");
        Some(body)
    }

    /// The waypoint conditions. A path is planned a few tiles at a time; when it runs out
    /// short of the destination the next part is planned at once, as the original finishes a
    /// pending path request when these conditions are tested.
    fn movement(&mut self, index: u32, id: u16) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let left = unit.waypoints_left();
        // NextWaypointRetrieved with at most one waypoint left, and NoMoreWaypoints with none,
        // finish the unit's waiting searches first (`EEUnitClass::EvaluateCondition`
        // 0061b677, `FinishPendingPathRequest` 005eb119; `crate::paths`). NoMoreWaypoints
        // leaves a graph search waiting alone when no tile search waits (`HasAutoPath`
        // 004a14ce and `IsUnitPathQueued_004a151c`, 0061bcf5).
        let finishes = match id {
            NEXT_WAYPOINT_RETRIEVED => left <= 1,
            NO_MORE_WAYPOINTS => {
                left == 0 && (!self.route_queued(unit.id) || self.path_queued(unit.id))
            }
            _ => false,
        };
        if finishes {
            self.finish_pending_path(index);
        }
        let after = self.units()[crate::map::index(index)];
        // The original keeps a whole path and plans nothing here: a path that ends short of
        // the goal (beside a blocked goal tile, or the nearest a partial search got) ends the
        // move. Only a path the port could not keep whole (`crate::unit_paths`) goes on, and
        // its next part is planned now **[port]**. Planning again after a path that ended
        // short gave the same one-tile path every few ticks, and the unit stood walking in
        // place at a wood's edge for as long as its goal lasted.
        let cut = after.path_cut && after.waypoint_count > 0;
        if after.waypoints_left() == 0
            && cut
            && matches!(id, NEXT_WAYPOINT_RETRIEVED | NO_MORE_WAYPOINTS)
        {
            if let Some(destination) = self.goal_destination(index).filter(|d| *d != unit.tile()) {
                self.plan_to(index, destination);
            }
        }
        let left = self.units()[crate::map::index(index)].waypoints_left();
        let holds = match id {
            MOVE_PREPARATION_COMPLETE | NEXT_WAYPOINT_RETRIEVED => left > 0,
            NO_MORE_WAYPOINTS => left == 0,
            ARRIVED_AT_MOVE_WAYPOINT => unit.arrived,
            // One waypoint and no search waiting (`IsUnitPathQueued_004a151c`).
            ONE_WAYPOINT_REMAINING => left == 1 && !self.path_queued(unit.id),
            _ => unreachable!("only waypoint conditions come here"),
        };
        // Both clear the path's order code when they hold (`notes/actions.md`, 9004 and 9006).
        if holds && matches!(id, NO_MORE_WAYPOINTS | ARRIVED_AT_MOVE_WAYPOINT) {
            self.unit_mut(index).order_code = 0;
        }
        assert!(crate::map::index(left) <= crate::paths::PATH_TILES, "a bounded path");
        assert!(unit.action != 0);
        holds
    }

    /// Where the goal leads: its tile, or its target unit's. A site, a drop site or a patient
    /// replaced this tick still leads to where the old one stood (`World::unit_or_replaced`).
    pub(crate) fn destination(&self, unit: &Unit) -> Option<(u32, u32)> {
        let destination = match unit.goal.target {
            Target::None => None,
            Target::Location { x, y, .. } => Some((u32::from(x), u32::from(y))),
            Target::Unit { id, .. } => {
                self.unit(id).filter(|t| t.standing() && !t.held).map(Unit::tile)
            }
            // The tile the building keeps, the load-garrison goal's rendezvous point
            // (`ComputeRendezvousPoint` 006141b6).
            Target::Garrison { .. } => Some(self.kept_tile(unit)),
            // The unload goal's slot 2 (00615aa4), which PrepareToMove (006222a8) asks: the
            // centre of the water point (`+0x24`), where a ship lies to set its passengers down,
            // not of the unload point (`+0x34`, slot 10 00615c6f). Off the map
            // `TileCentrePosition_0051200b` leaves the caller's zeroed point.
            Target::Unload { ends, .. } => {
                let [(x, y), _] = ends.points();
                let water = u32::try_from(x).ok().zip(u32::try_from(y).ok());
                let side = self.map().side();
                Some(water.filter(|t| t.0 < side && t.1 < side).unwrap_or((0, 0)))
            }
            // A load leads to the rendezvous tile, the transport's own or its passengers'
            // (`EEUGLoadContainer::GetDestination` 006132b4).
            Target::Board { x, y, .. } | Target::Load { x, y, .. } => {
                Some((u32::from(x), u32::from(y)))
            }
            // Waiting mode leads to the waiting spot (`EEUGGather::GetDestination` 0060f76d).
            Target::Gather { mode: super::Mode::Waiting, .. } if unit.spot.is_some() => {
                unit.spot.map(|(x, y, _)| super::places::spot_tile((x, y)))
            }
            Target::Gather { resource, storage, mode } => {
                let wanted = if mode == super::Mode::Storage { storage } else { resource };
                let wanted = wanted.and_then(|id| self.unit_or_replaced(id));
                wanted.filter(|t| !t.held).map(|t| t.tile())
            }
            // The site's position while the goal holds it, dead or not (0060bec0 asks slot +0x5c of
            // it with no life test): a citizen sent to repair a building already destroyed
            // (`crate::computer::repairs`) sets out to it all the same.
            Target::Build { site, .. } => self.unit_or_replaced(site).map(|site| site.tile()),
            // An exploration's place may lie off the map (`World::find_unexplored`), where
            // `TileCentrePosition_0051200b` leaves the caller's zeroed point: the map's corner,
            // which the path request brings to the map's nearest tile.
            Target::Explore { x, y, .. } => {
                let (x, y) = (u32::from(x), u32::from(y));
                Some(self.map().tile(x, y).map_or((0, 0), |_| (x, y)))
            }
            Target::Ground { x, y, .. } => Some((u32::from(x), u32::from(y))),
            Target::Patrol { group, point, lost, .. } => {
                Some(self.patrol_point((group, point), lost))
            }
            // The healee's position with no test of its life or place (00612c20): one carried off
            // the map stands at -10000, which the path request brings to the map's nearest tile
            // (`SnapPointToMapTile_004a668a`).
            Target::Heal { id, .. } => self.unit_or_replaced(id).map(|healee| {
                if !healee.held {
                    return healee.tile();
                }
                let (x, y) = crate::group_move::goal_tile(self.map(), healee.place_seen());
                (u32::from(x), u32::from(y))
            }),
            Target::Cast { .. } => self.cast_destination(unit),
        };
        assert!(destination.is_none() || unit.goal.is_some());
        assert!(destination.is_none_or(|(x, y)| x < self.map().side() && y < self.map().side()));
        destination
    }
}

/// The goal is an attack (type 2) or an attack-ground goal (type 3): GoalIsNotAttack's test
/// (case 0x2eee).
fn attacks(goal: &Goal) -> bool {
    let attacking = matches!(goal.target, Target::Unit { .. } | Target::Ground { .. });
    assert!(!attacking || goal.is_some(), "an attack is a goal");
    attacking
}

/// The attack `HasValidAttacker` tests a unit by: its goal, or, for the port's unscripted unit
/// (no action), the order that stands for the goal the original's unit would hold, an attack
/// order for `EEUGAttackUnit` and a bombard order for `EEUGAttackGround` **[port]**.
fn standing_attack(shooter: &Unit) -> Target {
    let stood = match shooter.order {
        _ if shooter.action != 0 => shooter.goal.target,
        crate::units::Order::Attack { target } => Target::Unit { id: target, tile: (0, 0) },
        crate::units::Order::AttackGround { point: (x, y) } => {
            Target::Ground { x, y, point: super::Point::Centre }
        }
        _ => shooter.goal.target,
    };
    let ordered = matches!(shooter.order, crate::units::Order::Attack { .. });
    assert!(shooter.action != 0 || !ordered || matches!(stood, Target::Unit { .. }));
    assert!(shooter.action == 0 || stood == shooter.goal.target, "a scripted unit's goal");
    stood
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{
        AM_I_UNDER_ATTACK, ATTACKER_IN_RETALIATION_RANGE, ATTACKER_IS_NOT_BUILDING,
        ATTACKER_IS_REACHABLE, ENEMY_WITHIN_MINIMUM_RANGE, GOAL_IS_NOT_ATTACK,
    };
    use crate::world::tests::Fixture;

    /// EnemyInsideInitialContactLOS measures from the contact point with its height
    /// (0061b86c, `GE3DPoint::DistanceToSquared`): with a sight of 5, an enemy 3 and then 4 away
    /// on the flat is inside from the ground (25 at most 25), and outside for an airplane that
    /// met it 2 up (29 over 25).
    #[test]
    fn an_airplane_s_contact_counts_its_height() {
        use super::{ENEMY_INSIDE_CONTACT_LOS, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        fixture.classes[1].line_of_sight = 5.0;
        let mut world = fixture.world(1);
        let target = world.spawn(1, 4, 5.5, 8.5, None).unwrap();
        let id = world.spawn(0, 1, 5.5, 4.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let aim = world.struck_point(world.unit(target).unwrap());
        for (height, inside) in [(0.0, true), (2.0, false)] {
            let unit = world.unit_mut(index);
            unit.goal.target = Target::Unit { id: target, tile: (5, 8) };
            unit.contact = Some((aim[0] - 3.0, aim[1] - 4.0));
            unit.contact_height = height;
            let answer = world.condition(index, ENEMY_INSIDE_CONTACT_LOS);
            assert_eq!(answer, inside, "met at a height of {height}");
        }
    }

    /// A fighter fires only inside its arc: the airplane's evaluator (005fe2d8) has no case for
    /// the facing conditions, so the goals' hooks test `IsPointInsideFiringArc_0061fcaf` for it
    /// as for any unit. A bomber's whole turn takes any direction, each under its own goal.
    #[test]
    fn an_airplane_fires_only_inside_its_arc() {
        use super::{FACING_ENEMY_UNIT, INSIDE_FIRING_ARCH, LOCATION_INSIDE_FIRING_ARCH, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 3;
        fixture.classes[1].firing_arc = 30.0f32.to_radians();
        fixture.classes[2].unit_class = 3;
        fixture.classes[2].firing_arc = core::f32::consts::TAU;
        let mut world = fixture.world(1);
        let target = world.spawn(1, 4, 5.5, 8.5, None).unwrap();
        for (class, around) in [(1, false), (2, true)] {
            let id = world.spawn(0, class, 5.5, 4.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let mut asks = |yaw: f32, condition: u16, target: Target| {
                let unit = world.unit_mut(index);
                (unit.yaw, unit.goal.target) = (yaw, target);
                let unit = world.units()[crate::map::index(index)];
                world.faces_goal(&unit, condition)
            };
            let enemy = Target::Unit { id: target, tile: (5, 8) };
            let ground = Target::Ground { x: 5, y: 8, point: crate::behavior::Point::Centre };
            let arch = INSIDE_FIRING_ARCH;
            assert!(asks(0.0, arch, enemy), "ahead");
            assert!(asks(0.2, arch, enemy), "within 15 degrees");
            assert_eq!(asks(0.4, arch, enemy), around, "23 degrees off");
            assert_eq!(asks(3.0, arch, enemy), around, "behind it");
            assert!(asks(0.0, FACING_ENEMY_UNIT, enemy), "facing");
            assert_eq!(asks(0.4, LOCATION_INSIDE_FIRING_ARCH, ground), around, "bombing");
            assert!(!asks(0.0, LOCATION_INSIDE_FIRING_ARCH, enemy), "the ground goal's alone");
        }
    }

    /// An attack goal keeps its target's own tile (`EEUGAttackUnit` 0060ad45: `+0x1c`, `+0x20`,
    /// a building's low corner) and that tile's centre at height 0 as its point, and
    /// EnemyUnitMoved (0060b5cb, case 0x7f2) compares the same: a Town Center of three tiles
    /// never "moves", as it would against the tile under its middle.
    #[test]
    fn a_building_attacked_has_not_moved_from_its_low_corner() {
        use super::{ENEMY_HAS_NOT_MOVED, ENEMY_UNIT_MOVED, Target};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(1);
        world.set_war(1, 0, true);
        world.set_sees_all(0, true);
        let hall = world.spawn(1, 4, 7.5, 6.5, None).unwrap();
        let fighter = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
        let index = world.index_of(fighter).unwrap();
        world.order_attack(0, fighter, hall);
        world.unit_mut(index).goal.target =
            Target::Unit { id: hall, tile: world.attack_tile(world.unit(hall).unwrap()) };
        world.build_head_made(index);
        let unit = world.units()[crate::map::index(index)];
        assert_eq!(unit.goal.target, Target::Unit { id: hall, tile: (6, 5) }, "the low corner");
        assert_eq!(world.head_point(&unit), (6.5, 5.5, 0.0), "the point it is made with");
        assert!(!world.condition(index, ENEMY_UNIT_MOVED), "a building stands");
        assert!(world.condition(index, ENEMY_HAS_NOT_MOVED));
        world.unit_mut(index).goal.target = Target::Unit { id: hall, tile: (7, 6) };
        assert!(world.condition(index, ENEMY_UNIT_MOVED), "its middle is another tile");
    }

    /// AttackerIsRangedUnit is asked of the goal's hook, and only the attacks' answer it
    /// (`EEUGAttackUnit::EvaluateCondition` 0060b5cb and `EEUGAttackGround`'s 0060ac49, case
    /// 0x7f1; a cast's 0060ea58 has no case for it and the class's 0061b677 neither). In game
    /// 178 of the late saves (tick 20,893) a Prophet at the end of his path to a cast turned to
    /// his target by `Generic Attack.tai`'s row for ranged units, where NeoEE's cast at once.
    /// EnemyUnitHasNotMovedOneTile (0x808) is the attack on a unit's alone.
    #[test]
    fn only_an_attack_asks_whether_the_unit_is_ranged() {
        use super::{ATTACKER_IS_RANGED, ENEMY_HAS_NOT_MOVED, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 6.0;
        let mut world = fixture.world(1);
        let enemy = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        let me = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        let point = crate::behavior::Point::Centre;
        let cast = Target::Cast { target: crate::command::NO_TARGET, x: 7, y: 6, power: 0 };
        for (target, ranged, still) in [
            (Target::Unit { id: enemy, tile: (7, 6) }, true, true),
            (Target::Ground { x: 7, y: 6, point }, true, false),
            (cast, false, false),
            (Target::None, false, false),
        ] {
            world.unit_mut(index).goal.target = target;
            assert_eq!(world.condition(index, ATTACKER_IS_RANGED), ranged, "{target:?}");
            assert_eq!(world.condition(index, ENEMY_HAS_NOT_MOVED), still, "{target:?}");
        }
    }

    /// `HasValidAttacker` (005f1214) keeps an attacker whose ground goal's point lies within
    /// its area effect of the unit (the squares summed unrounded, at most the radius squared)
    /// and forgets one whose point lies beyond, or whose goal is on someone else; an attacker
    /// that died is forgotten. Without the models the weapon test passes.
    #[test]
    fn an_attacker_is_kept_by_its_goal_on_the_unit() {
        use crate::behavior::{Goal, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].area_effect = 2.0;
        let mut world = fixture.world(3);
        let victim = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let shooter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let (victim, shooter_index) =
            (world.index_of(victim).unwrap(), world.index_of(shooter).unwrap());
        let aimed = |world: &mut crate::world::World<'_>, target: Target| {
            world.unit_mut(shooter_index).goal = Goal { target, player: true, attempts: 0 };
            world.unit_mut(victim).attacker = Some(shooter);
            world.valid_attacker(victim).map(|a| a.id)
        };
        assert_eq!(
            aimed(&mut world, Target::Ground { x: 8, y: 6, point: crate::behavior::Point::Centre }),
            Some(shooter),
            "2 away"
        );
        assert_eq!(
            aimed(&mut world, Target::Ground { x: 9, y: 6, point: crate::behavior::Point::Centre }),
            None,
            "3 away"
        );
        let victim_id = world.units()[victim as usize].id;
        let on_it = Target::Unit { id: victim_id, tile: (6, 6) };
        assert_eq!(aimed(&mut world, on_it), Some(shooter), "its goal on the unit");
        let elsewhere = Target::Unit { id: victim_id + 7, tile: (3, 6) };
        assert_eq!(aimed(&mut world, elsewhere), None, "a goal on another");
        world.unit_mut(shooter_index).alive = false;
        assert_eq!(aimed(&mut world, on_it), None, "a dead attacker");
        assert_eq!(world.units()[victim as usize].attacker, None, "forgotten");
    }

    /// `AmIUnderAttack`, `ShouldIRun` and `ShouldIRetaliate` ask `HasValidAttacker` (005f1214)
    /// whenever `u+0x1dc` is set (0061b6fd, 0061c14f, 0061c020), so each forgets an attacker
    /// whose body has been deleted. Until one of them is asked the unit holds it, and a stance
    /// that never flees does not get as far as asking.
    #[test]
    fn an_attacker_whose_body_is_gone_is_forgotten_when_asked() {
        use super::{AM_I_UNDER_ATTACK, SHOULD_I_RETALIATE, SHOULD_I_RUN};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let victim = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(victim).unwrap();
        let gone = victim + 7;
        assert!(world.unit(gone).is_none(), "deleted");
        for id in [AM_I_UNDER_ATTACK, SHOULD_I_RUN, SHOULD_I_RETALIATE] {
            world.unit_mut(index).attacker = Some(gone);
            let flees = world.stance(&world.units()[crate::map::index(index)]).flees;
            assert!(!world.condition(index, id), "nobody attacks it");
            let asked = id != SHOULD_I_RUN || flees;
            let held = world.units()[crate::map::index(index)].attacker;
            assert_eq!(held, (!asked).then_some(gone), "condition {id}");
        }
    }

    /// The line of fire `HasValidAttacker` (005f1214) asks after the weapon test starts from the
    /// mount that test found (005f0ce8 leaves it in `+0x2e8`): an attacker whose current mount
    /// looks into the ground, and whose next one sees over it, is kept, on that next mount.
    #[test]
    fn an_attacker_is_kept_from_the_mount_that_reaches() {
        use crate::behavior::{Goal, Target};
        use crate::models::{ANIMATIONS, DEPTH_MAX, Graphic, Mount, Table};
        let points = [[0.0, 0.0, -1.0], [0.0, 0.0, 2.0]];
        let file = crate::behavior::moving_spot::tests::tags(&points, 1);
        let models = [model::Model::parse(&file).unwrap().0];
        let graphics = [Graphic {
            base: 0,
            animations: [0; ANIMATIONS],
            mounts: [(0, 2); ANIMATIONS],
            ..Graphic::default()
        }];
        let mounts = [0, 1].map(|tag| Mount { path: [0; DEPTH_MAX], depth: 0, tag });
        let table = Table::new(&models, &graphics, &mounts);
        let mut fixture = Fixture::sized(32);
        (fixture.classes[1].graphic, fixture.classes[1].model_scale) = (0, 1.0);
        (fixture.classes[1].range, fixture.classes[1].projectile) = (10.0, 3);
        (fixture.classes[3].unit_class, fixture.classes[3].acceleration) = (9, 10.0);
        let mut world = fixture.world(3);
        world.set_models(&table);
        let victim = world.spawn(0, 1, 32.5, 32.5, None).unwrap();
        let shooter = world.spawn(1, 1, 26.5, 32.5, None).unwrap();
        let (at, from) = (world.index_of(victim).unwrap(), world.index_of(shooter).unwrap());
        let target = Target::Unit { id: victim, tile: (32, 32) };
        world.unit_mut(from).goal = Goal { target, player: true, attempts: 0 };
        world.unit_mut(at).attacker = Some(shooter);
        let blocked = |world: &crate::world::World<'_>| {
            let (unit, aimed) = (world.unit(shooter).unwrap(), world.unit(victim).unwrap());
            world.line_of_fire(unit, aimed).unwrap().blocked
        };
        assert!(blocked(&world), "the first mount looks into the ground");
        assert_eq!(world.valid_attacker(at).map(|a| a.id), Some(shooter), "kept");
        assert_eq!(world.unit(shooter).unwrap().weapon_mount, 1, "on the mount that reaches");
        assert!(!blocked(&world), "which sees its target");
    }

    /// The port's unscripted attacker (no action) is tested by the goal its order stands for,
    /// as `HasValidAttacker` (005f1214) tests the original's: an attack order on the unit as an
    /// `EEUGAttackUnit` goal on it, a bombard order as an `EEUGAttackGround` goal within the area
    /// effect; any other order, or an attack on another, forgets the attacker.
    #[test]
    fn an_ordered_attacker_is_kept_as_its_goal_would_be() {
        use crate::units::Order;
        let mut fixture = Fixture::new();
        fixture.classes[1].area_effect = 2.0;
        let mut world = fixture.world(3);
        let victim = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let shooter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let (victim, shooter_index) =
            (world.index_of(victim).unwrap(), world.index_of(shooter).unwrap());
        assert_eq!(world.units()[shooter_index as usize].action, 0, "unscripted");
        let ordered = |world: &mut crate::world::World<'_>, order: Order| {
            world.unit_mut(shooter_index).order = order;
            world.unit_mut(victim).attacker = Some(shooter);
            world.valid_attacker(victim).map(|a| a.id)
        };
        let victim_id = world.units()[victim as usize].id;
        assert_eq!(ordered(&mut world, Order::Attack { target: victim_id }), Some(shooter));
        let near = Order::AttackGround { point: (8, 6) };
        assert_eq!(ordered(&mut world, near), Some(shooter), "2 away");
        let far = Order::AttackGround { point: (9, 6) };
        assert_eq!(ordered(&mut world, far), None, "3 away");
        let other = Order::Attack { target: victim_id + 7 };
        assert_eq!(ordered(&mut world, other), None, "an attack on another");
        assert_eq!(ordered(&mut world, Order::Move { goal: (6, 6) }), None, "no attack");
        assert_eq!(world.units()[victim as usize].attacker, None, "forgotten");
    }

    /// The base switch reads the recorded attacker (`u+0x1dc`) as it stands for
    /// IsAttackerInRetaliationRange (case 0x7f7), AttackerIsReachable (0x7f8) and
    /// AttackerIsNotBuilding (0x7fb), so an attacker no longer attacking still answers them and
    /// stays recorded; AmIUnderAttack (0x7f5) asks `HasValidAttacker`, which forgets it, and
    /// then they all fail.
    #[test]
    fn the_recorded_attacker_is_read_as_it_stands() {
        use crate::behavior::{Goal, Target};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let victim = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let shooter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let (victim, shooter_index) =
            (world.index_of(victim).unwrap(), world.index_of(shooter).unwrap());
        let elsewhere = Target::Ground { x: 1, y: 1, point: crate::behavior::Point::Centre };
        world.unit_mut(shooter_index).goal = Goal { target: elsewhere, player: true, attempts: 0 };
        world.unit_mut(victim).attacker = Some(shooter);
        assert!(world.condition(victim, ATTACKER_IN_RETALIATION_RANGE), "3 tiles away");
        assert!(world.condition(victim, ATTACKER_IS_REACHABLE), "in the unit's zone");
        assert!(world.condition(victim, ATTACKER_IS_NOT_BUILDING), "not a building");
        assert_eq!(world.units()[victim as usize].attacker, Some(shooter), "kept");
        assert!(!world.condition(victim, AM_I_UNDER_ATTACK), "not attacking it");
        assert_eq!(world.units()[victim as usize].attacker, None, "forgotten");
        assert!(!world.condition(victim, ATTACKER_IN_RETALIATION_RANGE), "none recorded");
        assert!(!world.condition(victim, ATTACKER_IS_NOT_BUILDING), "none recorded");
    }

    /// The retaliation range is `dbcpbehavior` attribute 48 squared as the table loads
    /// (`FUN_004d070e`): 8 tiles, the retail value, takes an attacker 3 tiles away; 2.5 tiles
    /// (6.25) does not.
    #[test]
    fn the_retaliation_range_is_the_tables() {
        use crate::computer::{ATTRIBUTE_COUNT, Attribute};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let victim = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let shooter = world.spawn(1, 1, 3.5, 6.5, None).unwrap();
        let victim = world.index_of(victim).unwrap();
        world.unit_mut(victim).attacker = Some(shooter);
        let mut attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        attributes[48].third = 8.0;
        world.set_retaliation_range(&attributes);
        assert!(world.condition(victim, ATTACKER_IN_RETALIATION_RANGE), "3 tiles of 8");
        attributes[48].third = 2.5;
        world.set_retaliation_range(&attributes);
        assert!(!world.condition(victim, ATTACKER_IN_RETALIATION_RANGE), "3 tiles of 2.5");
    }

    /// An attacker aboard a ship stands at (-10000, -10000) in the original
    /// (`TakeUnitOffMap_005ef8a8`), though the port keeps it at its ship: it is out of the
    /// retaliation range (0061b943) and in nobody's zone (`InSameZone_005ecad0`), and it is
    /// kept as the recorded attacker by both tests, which only read it.
    #[test]
    fn an_attacker_aboard_is_out_of_the_retaliation_range() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        world.build_sub_sectors();
        let victim = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let shooter = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
        let (at, from) = (world.index_of(victim).unwrap(), world.index_of(shooter).unwrap());
        world.unit_mut(at).attacker = Some(shooter);
        assert!(world.condition(at, ATTACKER_IN_RETALIATION_RANGE), "a tile away");
        assert!(world.condition(at, ATTACKER_IS_REACHABLE), "on the same land");
        world.unit_mut(from).held = true;
        assert!(!world.condition(at, ATTACKER_IN_RETALIATION_RANGE), "off the map");
        assert!(!world.condition(at, ATTACKER_IS_REACHABLE), "in no zone");
        assert_eq!(world.units()[at as usize].attacker, Some(shooter), "still remembered");
    }

    /// Set AI Variable 48 sets how far a computer player's units hit back, as the square the
    /// original compares with (`+0xc40`, unsquared by the effect), and only that player's.
    #[test]
    fn a_trigger_sets_the_retaliation_range() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let first = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let second = world.spawn(0, 1, 3.5, 6.5, None).unwrap();
        let (first_index, second_index) =
            (world.index_of(first).unwrap(), world.index_of(second).unwrap());
        world.unit_mut(first_index).attacker = Some(second);
        world.unit_mut(second_index).attacker = Some(first);
        let player = world.units()[first_index as usize].owner;
        let near = |world: &mut crate::world::World<'_>, range: f32| {
            let values = crate::computer::variables::Values { first: 0, second: 0, float: range };
            assert!(world.ai_variables.set(player, 48, values, (1, 0)), "the case writes it");
            world.condition(first_index, ATTACKER_IN_RETALIATION_RANGE)
        };
        assert!(!near(&mut world, 9.0), "3 tiles is not under 3");
        assert!(near(&mut world, 9.5), "nor over it");
        assert!(!near(&mut world, 0.0), "none");
        assert!(world.condition(second_index, ATTACKER_IN_RETALIATION_RANGE), "the table's 8");
    }

    /// GoalIsNotAttack (case 0x2eee) fails under an attack-ground goal as under an attack; and
    /// EnemyWithinMinimumRange (case 0x7f3) under an attack-ground goal measures from the unit
    /// to the goal's point (the tile's centre at the ground's height) against the minimum range
    /// squared, and fails under a location goal.
    #[test]
    fn a_ground_goal_is_an_attack_with_a_minimum_range() {
        use crate::behavior::{Goal, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].minimum_range = 3.0;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert!(world.condition(index, GOAL_IS_NOT_ATTACK), "no goal");
        let aim = |world: &mut crate::world::World<'_>, target: Target| {
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            (
                world.condition(index, GOAL_IS_NOT_ATTACK),
                world.condition(index, ENEMY_WITHIN_MINIMUM_RANGE),
            )
        };
        assert_eq!(
            aim(&mut world, Target::Ground { x: 7, y: 6, point: crate::behavior::Point::Centre }),
            (false, true),
            "1 away"
        );
        assert_eq!(
            aim(&mut world, Target::Ground { x: 12, y: 6, point: crate::behavior::Point::Centre }),
            (false, false),
            "6 away"
        );
        let walk = Target::Location {
            x: 7,
            y: 6,
            point: crate::behavior::Point::Centre,
            facing: crate::behavior::Facing::NONE,
        };
        assert_eq!(aim(&mut world, walk), (true, false), "a walk");
    }

    /// Asks ObstacleDetected of unit 0 blocked for `blocked_ms`, which it then holds again.
    fn detected(world: &mut crate::world::World<'_>, blocked_ms: f32) -> bool {
        world.unit_mut(0).blocked_ms = blocked_ms;
        let unit = world.units()[0];
        let holds = world.obstacle_detected(0, &unit);
        world.unit_mut(0).blocked_ms = blocked_ms;
        holds
    }

    /// ObstacleDetected: never under 3000 ms blocked and always past 5000; between, one draw
    /// decides, so over many evaluations it comes out both ways. The draw is made at every
    /// evaluation, and a pass clears the blocked time.
    #[test]
    fn obstacles_are_detected_past_a_random_threshold() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        world.unit_mut(0).speed = 0.0;
        let state = |w: &crate::world::World<'_>| w.save_counters().1;
        let before = state(&world);
        assert!(!detected(&mut world, 0.0), "not blocked");
        assert!(!detected(&mut world, 3000.0), "within the least threshold");
        let unit = world.units()[0];
        world.unit_mut(0).blocked_ms = 5000.5;
        let blocked = world.units()[0];
        assert!(world.obstacle_detected(0, &blocked), "past the greatest");
        assert_eq!(world.units()[0].blocked_ms, 0.0, "a pass clears the time blocked");
        let mut expected = crate::random::Random::with_state(before);
        for _ in 0..3 {
            let _ = expected.generate();
        }
        assert_eq!(state(&world), expected.state(), "one draw at every evaluation");
        let answers: [bool; 64] = core::array::from_fn(|_| detected(&mut world, 4000.0));
        assert!(answers.iter().any(|a| *a) && answers.iter().any(|a| !*a), "both ways");
        assert!(unit.blocker.is_none(), "no blocker in the fixture");
    }

    /// A blocker (`+0x20c`) makes ObstacleDetected hold at once, with no draw
    /// (`EvaluateCondition` 0061bd3f jumps past the draw when it is set).
    #[test]
    fn a_blocker_is_an_obstacle_without_a_draw() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let other = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        world.unit_mut(0).blocker = Some(other);
        let before = world.save_counters().1;
        assert!(detected(&mut world, 0.0), "held by the blocker");
        assert_eq!(world.save_counters().1, before, "nothing drawn");
    }

    /// AttackMoveEnabled (2029) holds for a land unit whose location goal has its no-engage
    /// byte clear, not with the byte set, and never for a citizen (unit class 6, whose class
    /// answers false in slot 4); the pending test (`IsAttackMovePending_0061c251`) lets a unit
    /// whose stance does not engage target enemies, and keeps one that flees from fleeing.
    #[test]
    fn a_move_that_may_fight_overrides_the_stance() {
        use crate::behavior::{Facing, Goal, Point, Target};
        let mut fixture = Fixture::new();
        let mut citizen = fixture.classes[1];
        citizen.unit_class = 6;
        fixture.classes.push(citizen);
        let mut world = fixture.world(5);
        world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        world.spawn(0, 5, 7.5, 6.5, None).unwrap();
        let goal = |engage: bool| {
            let facing = Facing::NONE.with_engage(engage);
            let target =
                Target::Location { x: 9, y: 9, point: Point::exact(9.5, 9.5, 0.0), facing };
            Goal { target, player: true, attempts: 0 }
        };
        for (index, class) in [(0u32, 5), (1, 6)] {
            for engage in [false, true] {
                world.unit_mut(index).goal = goal(engage);
                let unit = world.units()[crate::map::index(index)];
                let enabled = world.condition(index, 2029);
                assert_eq!(enabled, engage && class == 5, "class {class}, engage {engage}");
                assert_eq!(world.attack_move_pending(&unit), engage, "pending with the byte clear");
                // On the way there by an auto waypoint, which stands for the goal it leads to.
                crate::routes::put_behind_waypoint(world.unit_mut(index), (8, 8));
                let unit = world.units()[crate::map::index(index)];
                assert_eq!(world.condition(index, 2029), enabled, "the order's byte");
                assert_eq!(world.attack_move_pending(&unit), engage, "the order counts");
                // An attack in front of that walk: the order still waits in the queue.
                let walk = unit.goal;
                world.goal_push_front(index, walk, None);
                let target = Target::Unit { id: 99, tile: (3, 3) };
                world.unit_mut(index).goal = Goal { target, player: false, attempts: 0 };
                let unit = world.units()[crate::map::index(index)];
                assert!(!world.condition(index, 2029), "an attack at the head");
                assert_eq!(world.attack_move_pending(&unit), engage, "the walk still counts");
                world.goals_clear(index);
                world.unit_mut(index).chain = crate::routes::Chain::default();
            }
        }
        assert!(super::ATTACK_MOVERS.contains(&5) && !super::ATTACK_MOVERS.contains(&6));
    }

    /// The pending test walks the whole goal queue (0061c251): a move that may fight, routed
    /// over an auto waypoint, is pending while the waypoint leads, and still when an attack met
    /// on the way goes in front of both. In hunted game 003 (tick 3579) a computer player's
    /// submarine under a stance that does not pursue followed so the enemy it met; the port's
    /// turned back.
    #[test]
    fn a_routed_move_that_may_fight_is_still_pending() {
        use crate::behavior::{Facing, Goal, Target};
        let mut fixture = Fixture::new();
        let mut world = fixture.world(5);
        world.spawn(0, 1, 5.5, 6.5, None).unwrap();
        let enemy = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        for engage in [false, true] {
            world.goals_clear(0);
            let mut target = Target::location(9, 9);
            if let Target::Location { facing, .. } = &mut target {
                *facing = Facing::NONE.with_engage(engage);
            }
            world.unit_mut(0).goal = Goal { target, player: false, attempts: 0 };
            crate::routes::put_behind_waypoint(world.unit_mut(0), (7, 7));
            let unit = world.units()[0];
            assert!(unit.chain.head(&unit.goal).is_some(), "the waypoint leads");
            assert_eq!(world.attack_move_pending(&unit), engage, "the order behind it");
            let attack = Target::Unit { id: enemy, tile: (8, 6) };
            world.push_goal(0, Goal { target: attack, player: false, attempts: 0 }, true);
            let unit = world.units()[0];
            assert!(matches!(unit.goal.target, Target::Unit { .. }), "the attack leads");
            assert_eq!(world.attack_move_pending(&unit), engage, "behind the attack too");
        }
    }

    /// EnemyUnitSpotted's scan (`FUN_0061ac11`): an enemy in sight across a channel of deep
    /// water would be the best, so `CanPathToUnit_0062d696` is asked
    /// (`GetTargetWeight_006399ca`); its search finds no way within range, so it is given up for
    /// 30 s (`MarkTargetUnreachable_005e8651`) and nothing is found; a farther one on the
    /// unit's own side, come since, is attacked.
    #[test]
    fn an_enemy_across_the_water_is_given_up() {
        use crate::behavior::Target;
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 12.0;
        fixture.classes[1].range = 1.0;
        fixture.classes[1].passes[usize::from(crate::map::TILE_CLASS_DEEP_WATER)] = false;
        let mut world = fixture.world(3);
        let side = world.map().side();
        for x in 20..23 {
            for y in 0..side {
                world.map_mut().set_class(x, y, crate::map::TILE_CLASS_DEEP_WATER);
            }
        }
        world.analyze_map();
        world.build_sub_sectors();
        let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
        let across = world.spawn(2, 1, 18.5, 24.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        assert!(!world.condition(index, super::ENEMY_UNIT_SPOTTED), "no way to it");
        let along = world.spawn(2, 1, 33.5, 24.5, None).unwrap();
        world.unit_mut(index).scan_milliseconds = 0;
        assert!(world.condition(index, super::ENEMY_UNIT_SPOTTED), "an enemy found");
        let unit = *world.unit(me).unwrap();
        assert!(
            matches!(unit.goal.target, Target::Unit { id, .. } if id == along),
            "the reachable one"
        );
        assert!(unit.unreachable.find(across).is_some(), "the one across the water given up");
        assert!(unit.unreachable.find(along).is_none(), "the reachable one not");
    }

    /// The attack goal's other questions (`EEUGAttackUnit::EvaluateCondition` 0060b5cb and
    /// EnemyInsideInitialContactLOS, 0061b831) are of the unit the goal holds too: a target
    /// replaced this tick is inside the contact's sight where it stood, so ShouldIFollow goes
    /// after it, and it is destroyed, with no hit points.
    #[test]
    fn a_target_replaced_this_tick_is_still_seen_from_the_contact() {
        use super::{ENEMY_INSIDE_CONTACT_LOS, ENEMY_IS_BUILDING, ENEMY_UNIT_DESTROYED, Target};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[2].family = super::BUILDING_FAMILY;
        let mut world = fixture.world(1);
        let soldier = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let old = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        world.step();
        let index = world.index_of(soldier).unwrap();
        let unit = world.unit_mut(index);
        unit.goal.target = Target::Unit { id: old, tile: (5, 5) };
        (unit.contact, unit.contact_point) = (Some((3.5, 3.5)), (3.5, 3.5));
        let asked = [ENEMY_INSIDE_CONTACT_LOS, ENEMY_IS_BUILDING, ENEMY_UNIT_DESTROYED];
        let living = asked.map(|id| world.goal_condition(index, id));
        assert_eq!(living, [true, true, false], "a living building in sight");
        world.added.ticking = true;
        world.convert_units(2, 2, 1);
        assert!(world.unit(old).is_none(), "another in its place");
        let replaced = asked.map(|id| world.goal_condition(index, id));
        assert_eq!(replaced, [true, true, true], "the old building, dead where it stood");
    }

    /// EnemyUnitReachable (0060b1ea) asks about the unit its goal holds (`+0x30`) and never
    /// whether it lives: a target replaced earlier in the tick is dead where it stood, and is
    /// reached. In the live game of 2026-12-23, tick 60,985, a wall piece was upgraded in the
    /// tick a rifleman looked at it again: NeoEE's went on to CheckRange (2013), the port's
    /// gave it up for Idle, two draws more. One it cannot reach is marked by its old id.
    #[test]
    fn a_target_replaced_this_tick_is_still_reached() {
        use super::{ENEMY_UNIT_REACHABLE, Target};
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let soldier = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let old = world.spawn(2, 2, 5.5, 5.5, None).unwrap();
        // On its owner's list from the tick's end, which an upgrade walks.
        world.step();
        let index = world.index_of(soldier).unwrap();
        world.unit_mut(index).goal.target = Target::Unit { id: old, tile: (5, 5) };
        assert!(world.goal_condition(index, ENEMY_UNIT_REACHABLE), "a living one");
        world.added.ticking = true;
        world.convert_units(2, 2, 1);
        assert!(world.unit(old).is_none(), "another in its place");
        assert!(world.unit_or_replaced(old).is_some(), "the old one read until the tick's end");
        assert!(world.goal_condition(index, ENEMY_UNIT_REACHABLE), "the old one, dead");
        assert!(world.unit(soldier).unwrap().unreachable.find(old).is_none(), "not given up");
        world.unit_mut(index).goal.attempts = u8::MAX;
        assert!(!world.goal_condition(index, ENEMY_UNIT_REACHABLE), "tried too often");
        assert!(world.unit(soldier).unwrap().unreachable.find(old).is_some(), "by its old id");
    }

    /// EnemyUnitReachable (0060b1ea at 0060b20e) asks InSameZone_005ecad0 of the attacker, about
    /// its target: a hand-to-hand walker cannot reach a bird over a tile outside its own area,
    /// though one step away and though the bird's own zone, a flier's, is the whole grid. Two
    /// riders after an eagle over the map's edge gave it up at once in NeoEE (mixed 5001, tick
    /// 5390) where the port looked again.
    #[test]
    fn a_walker_does_not_reach_a_bird_outside_its_zone() {
        use super::{ENEMY_UNIT_REACHABLE, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].melee = true;
        fixture.classes[2].unit_class = 3;
        let mut world = fixture.world(1);
        world.build_sub_sectors();
        let side = world.map().side();
        let (x, y) = (1..side)
            .flat_map(|y| (1..side).map(move |x| (x, y)))
            .find(|&(x, y)| world.area_at((x, y)) != 0 && world.area_at((x - 1, y)) == 0)
            .expect("a diamond's edge");
        #[allow(clippy::cast_precision_loss, reason = "small tiles")]
        let middle = |x: u32, y: u32| (x as f32 + 0.5, y as f32 + 0.5);
        let at = middle(x, y);
        let walker = world.spawn(0, 1, at.0, at.1, None).unwrap();
        let bird = world.spawn(1, 2, at.0, at.1, None).unwrap();
        let (index, over) = (world.index_of(walker).unwrap(), world.index_of(bird).unwrap());
        world.unit_mut(index).goal.target = Target::Unit { id: bird, tile: (0, 0) };
        assert!(world.goal_condition(index, ENEMY_UNIT_REACHABLE), "over its own area");
        (world.unit_mut(over).x, world.unit_mut(over).y) = middle(x - 1, y);
        let (own, other) = (world.units()[index as usize], world.units()[crate::map::index(over)]);
        assert!(world.in_same_zone(&other, &own), "the bird's zone holds the walker");
        assert!(!world.goal_condition(index, ENEMY_UNIT_REACHABLE), "the walker's, not the bird");
    }

    /// A target taken off the map (aboard a transport, garrisoned) has moved, whatever tile it
    /// left (`EEUGAttackUnit::EvaluateCondition` 0060b5cb, cases 0x7f2 at 0060b827 and 0x808 at
    /// 0060b8b7, against the tile -10000 `TakeUnitOffMap_005ef8a8` gives it): an airplane in Fly,
    /// whose first test it is, goes to CheckRange and not to its search for another target.
    #[test]
    fn a_target_taken_off_the_map_has_moved() {
        use crate::behavior::Target;
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        let [me, at] = [me, target].map(|id| world.index_of(id).unwrap());
        world.unit_mut(me).goal.target = Target::Unit { id: target, tile: (7, 6) };
        assert!(!world.condition(me, super::ENEMY_UNIT_MOVED), "where it was");
        assert!(world.condition(me, super::ENEMY_HAS_NOT_MOVED), "where it was");
        world.unit_mut(at).held = true;
        assert!(world.condition(me, super::ENEMY_UNIT_MOVED), "off the map");
        assert!(!world.condition(me, super::ENEMY_HAS_NOT_MOVED), "off the map");
    }

    /// The scan passes over a class `IsTargetableSpecialClass_006319bc` refuses
    /// (`GetTargetWeight_006399ca`): an enemy's scenario flare (object 477, "x Flare 2"),
    /// though nearer and of a combat type, is never a target, so the farther soldier is
    /// attacked; with the soldier gone nothing is found.
    #[test]
    fn a_flare_is_never_a_target() {
        use crate::behavior::Target;
        const FLARE: u16 = 477;
        let mut fixture = Fixture::sized(24);
        fixture.players = 3;
        fixture.classes[1].line_of_sight = 12.0;
        fixture.classes[1].range = 6.0;
        fixture.classes.resize(usize::from(FLARE) + 1, crate::classes::Class::default());
        fixture.classes[usize::from(FLARE)] = fixture.classes[1];
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
        let _ = world.spawn(2, FLARE, 27.5, 24.5, None).unwrap();
        let soldier = world.spawn(2, 1, 31.5, 24.5, None).unwrap();
        assert!(world.class(FLARE).is_some_and(|c| c.combat_type.is_some()), "a combat type");
        let index = world.index_of(me).unwrap();
        assert!(world.condition(index, super::ENEMY_UNIT_SPOTTED), "an enemy found");
        let unit = *world.unit(me).unwrap();
        assert!(matches!(unit.goal.target, Target::Unit { id, .. } if id == soldier), "{unit:?}");
        let mut world = fixture.world(3);
        let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
        let _ = world.spawn(2, FLARE, 27.5, 24.5, None).unwrap();
        let index = world.index_of(me).unwrap();
        assert!(!world.condition(index, super::ENEMY_UNIT_SPOTTED), "the flare alone: nothing");
        assert!(matches!(world.unit(me).unwrap().goal.target, Target::None), "no goal");
    }

    /// An enemy's hidden camera object (359, of the scenario flares, dbunitset 138) cannot be
    /// damaged (class slot 26, 00605664), though it has a combat type and its class may be
    /// targeted: `FamilyDamageFactor_004d5f2c` is 0 on it, so a scan passes it by
    /// (`GetTargetWeight_006399ca`), `CanAttackTarget_004c02a3` refuses it and an attack on it
    /// is no longer valid (0060b9ac). NeoEE's explorer 020000e1 walked past one in an emulated
    /// battle (seed 50 of theme 5, tick 6926), where the port attacked it. The same object
    /// outside the set is attacked.
    #[test]
    fn a_camera_object_cannot_be_damaged() {
        use crate::behavior::Target;
        const CAMERA: u16 = 359;
        for listed in [true, false] {
            let mut fixture = Fixture::sized(24);
            fixture.players = 3;
            fixture.classes[1].line_of_sight = 12.0;
            fixture.classes[1].range = 6.0;
            fixture.classes.resize(usize::from(CAMERA) + 1, crate::classes::Class::default());
            fixture.classes[usize::from(CAMERA)] = fixture.classes[1];
            fixture.sets = std::vec![[0u64; crate::effects::SET_WORDS]; 139];
            if listed {
                fixture.sets[138][usize::from(CAMERA) / 64] = 1 << (CAMERA % 64);
            }
            let mut world = fixture.world(3);
            let me = world.spawn(1, 1, 25.5, 24.5, None).unwrap();
            let camera = world.spawn(2, CAMERA, 27.5, 24.5, None).unwrap();
            let index = world.index_of(me).unwrap();
            let (unit, aimed) = (*world.unit(me).unwrap(), *world.unit(camera).unwrap());
            assert!(crate::struck::targetable(1, CAMERA), "a class that may be targeted");
            assert_eq!(world.damageable(CAMERA), !listed);
            assert_eq!(world.can_attack_target(&unit, &aimed), !listed);
            assert_eq!(world.attack_valid(&unit, camera), !listed);
            assert_eq!(world.condition(index, super::ENEMY_UNIT_SPOTTED), !listed);
            let goal = world.unit(me).unwrap().goal.target;
            let attacks = matches!(goal, Target::Unit { id, .. } if id == camera);
            assert_eq!(attacks, !listed, "{goal:?}");
        }
    }
}
