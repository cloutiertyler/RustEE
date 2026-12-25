//! The cast goal (`EEUGCastCalamity`, goal type 11; `notes/calamities.md` 3.2): a caster
//! ordered to cast a power walks into range, faces its target and casts. The prophets' scripts
//! drive it: PrepareToMove leads on to FaceEnemyUnit once in range, FaceEnemyUnit to
//! CalamityPreCast once facing, CalamityPreCast to CastCalamity while the cast is still allowed,
//! and CastCalamity, which casts on entry, back to Idle after a second or a second and a half,
//! which drops the goal.
//!
//! The goal answers its own conditions (`EvaluateCondition` 0060ea58): EnemyUnitDestroyed (its
//! target unit dead or off the map), UnitInWeaponRange (the power's range, plus a prophet's own,
//! both rounded, to the target unit on the ground, or else in space to the tile's centre; Teleport
//! measures from the caster itself, so it is always in range), FacingEnemyUnit (within 2.5° of the
//! target unit or the tile's centre, Teleport's too) and CalamityTargetStillValid (`CanCast` 0060e793: the caster has the
//! power's cost and the tile lies on the map, explored and under no immunity that refuses it).
//! The base switch answers GoalIsCalamity, and OneSecondElapsed and OneAndAHalfSecondsElapsed
//! from the time CastCalamity's entry stamped on the goal (`EEUnitClass::EvaluateCondition`
//! 0061b677, `goal+0x0c`; `super::stamps`). CalamityPreCast calls the class's slot 12, which
//! only the volcano overrides, clearing its site.
//!
//! OwnerIsHuman and OwnerIsComputer read the owner as the base switch does, so a computer player's prophet goes
//! to PostCalamityFlee after its cast.

use super::{Goal, Target, action};
use crate::scalar::X87;
use crate::units::Unit;
use crate::world::World;

/// The cast goal's action ids (`FUN_00619030`).
pub mod cast {
    pub const CAST_CALAMITY: u16 = 2017;
    pub const PREPARE_TO_CAST_CALAMITY: u16 = 2028;
    pub const POST_CALAMITY_FLEE: u16 = 2029;
    pub const CALAMITY_PRE_CAST: u16 = 2030;
}

/// The cast goal's actions.
pub(super) const CAST_ACTIONS: [u16; 4] = [
    cast::CAST_CALAMITY,
    cast::PREPARE_TO_CAST_CALAMITY,
    cast::POST_CALAMITY_FLEE,
    cast::CALAMITY_PRE_CAST,
];

// Condition ids (`FUN_00617cfc`).
const ENEMY_UNIT_DESTROYED: u16 = 2003;
const UNIT_IN_WEAPON_RANGE: u16 = 2013;
const FACING_ENEMY_UNIT: u16 = 2027;
const OWNER_IS_HUMAN: u16 = 5013;
const OWNER_IS_COMPUTER: u16 = 5014;
const GOAL_IS_CALAMITY: u16 = 5020;
const CALAMITY_TARGET_STILL_VALID: u16 = 15007;

/// No target unit: a cast on a place.
pub const NO_TARGET: u32 = u32::MAX;
/// The tile of a goal on a unit that names none (the original's −10000), as a trigger's cast
/// makes it ([`crate::triggers`]): off every map, so [`World::can_still_cast`] refuses it.
pub(crate) const NO_TILE: (u16, u16) = (4095, 4095);
const _: () = assert!(NO_TILE.0 as u32 >= crate::map::SIDE_MAX, "off every map");

impl World<'_> {
    /// Gives caster `index` the cast goal on `target` (a unit id or [`NO_TARGET`]) at `tile`
    /// for the power at `dbcalamity` position `power`, as `EEMCastCalamity::Execute` (004b455d)
    /// does: the goal replaces the queue, player-initiated, and the caster enters PrepareToMove.
    /// False, with nothing done, for a caster whose script has no CastCalamity.
    pub(crate) fn order_cast_goal(
        &mut self,
        index: u32,
        target: u32,
        tile: (u16, u16),
        power: u8,
    ) -> bool {
        let unit = self.units()[crate::map::index(index)];
        let scripted = unit.action != 0
            && self.table(&unit).is_some_and(|t| t.action(cast::CAST_CALAMITY).is_some());
        if !scripted {
            return false;
        }
        let (x, y) = tile;
        let goal = Goal { target: Target::Cast { target, x, y, power }, player: true, attempts: 0 };
        self.push_goal(index, goal, false);
        self.enter(index, action::PREPARE_TO_MOVE);
        assert!(self.units()[crate::map::index(index)].alive, "a cast order kills nobody");
        assert!(u32::from(x) < self.map().side() && u32::from(y) < self.map().side());
        true
    }

    /// Answers a condition under a cast goal, or the conditions only it and the base switch
    /// answer; `None` when the id is not one.
    pub(super) fn cast_condition(&mut self, index: u32, id: u16) -> Option<bool> {
        // Asked for every condition of every scripted unit: the goal alone is read first, and
        // only a cast goal goes further.
        let goal = match self.units()[crate::map::index(index)].goal.target {
            Target::Cast { target, x, y, power } => Some((target, (x, y), power)),
            _ => None,
        };
        let owner = self.units()[crate::map::index(index)].owner;
        match (id, goal) {
            (GOAL_IS_CALAMITY, _) => return Some(goal.is_some()),
            // The base switch's, for every unit: the owner's human and computer player objects
            // (`owner+0x9b8`, `owner+0x9b4`), neither for nature.
            (OWNER_IS_HUMAN, _) => return Some(self.is_human(owner)),
            (OWNER_IS_COMPUTER, _) => return Some(self.is_computer(owner)),
            (_, None) => return None,
            _ => {}
        }
        let unit = self.units()[crate::map::index(index)];
        let holds = match (id, goal) {
            (ENEMY_UNIT_DESTROYED, Some((target, ..))) => {
                target != NO_TARGET && self.unit(target).is_none_or(|t| !t.alive || t.held)
            }
            (UNIT_IN_WEAPON_RANGE, Some(_)) => self.cast_in_range(&unit),
            (FACING_ENEMY_UNIT, Some(_)) => self.cast_faces(&unit),
            (CALAMITY_TARGET_STILL_VALID, Some((_, tile, power))) => {
                self.can_still_cast(&unit, tile, power)
            }
            _ => return None,
        };
        assert!(unit.alive, "the living are asked");
        assert!(unit.goal.is_some(), "a cast goal is asked about");
        Some(holds)
    }

    /// The cast goal's entries; `None` when the action is not one of its own.
    pub(super) fn cast_entry(&mut self, index: u32, entered: u16) -> Option<Option<u16>> {
        let casting =
            matches!(self.units()[crate::map::index(index)].goal.target, Target::Cast { .. });
        match entered {
            // FaceEnemyUnit under a cast goal (`EnterAction` 0060e837, case 0x7dc): physics
            // action 1 and the walk (13), which `StartAnimation` does not restart while it
            // plays, whether or not the target is already faced; then the unit stops.
            action::FACE_ENEMY_UNIT if casting => {
                self.start_animation(index, crate::animation::WALK, false);
                self.stop(index);
            }
            // CastCalamity (`EnterAction` 0060e837, `Cast_0060e411`): physics action 1, the cast
            // animation (11), then the cast, which holds (physics action 6, `set_physics`) and
            // stops the caster first. The entry's exit stamps the goal (`super::stamps`).
            cast::CAST_CALAMITY => {
                self.stop(index);
                self.start_animation(index, crate::animation::CAST, false);
                if let Target::Cast { target, x, y, power } =
                    self.units()[crate::map::index(index)].goal.target
                {
                    self.cast_from_goal(index, target, (x, y), power);
                }
            }
            // CalamityPreCast calls the class's slot 12 (`FUN_0060e3c1`), which only the
            // volcano overrides (`EECCVolcano::Place` 004adde3): the units on its object's
            // footprint at the goal's tile are asked off, forced.
            cast::CALAMITY_PRE_CAST => {
                let unit = self.units()[crate::map::index(index)];
                if let Target::Cast { x, y, power, .. } = unit.goal.target {
                    let class = self.calamity_class(power).copied();
                    let object = class
                        .filter(|c| c.kind == crate::calamity::KIND_VOLCANO)
                        .and_then(|c| u16::try_from(c.object).ok());
                    if let Some(object) = object {
                        self.clear_footprint_at(object, unit.owner, (x, y));
                    }
                }
            }
            // PostCalamityFlee (0061ad41 case 2029, `NotifyComputerPlayerOrIdle_005edf00`): a
            // computer player's caster that its attack groups hold (`FUN_0045125d`) is handed
            // back to its sub-group's record (slot 32, `crate::computer::prophets`), which walks
            // it off; any other of a computer player's goes Idle at once. A person's does
            // nothing.
            cast::POST_CALAMITY_FLEE => {
                use crate::computer::prophets::{AfterCast, reposition};
                let owner = self.units()[crate::map::index(index)].owner;
                if self.is_computer(owner) {
                    match reposition(self, index) {
                        AfterCast::Idle => return Some(Some(action::IDLE)),
                        AfterCast::Walk(x, y) => {
                            self.walk_from_cast(index, (x, y));
                            return Some(Some(action::PREPARE_TO_MOVE));
                        }
                        AfterCast::Stay => {}
                    }
                }
            }
            cast::PREPARE_TO_CAST_CALAMITY => {}
            _ => return None,
        }
        assert!(CAST_ACTIONS.contains(&entered) || entered == action::FACE_ENEMY_UNIT);
        // Time Warp sends the unit it takes Idle as it starts (`World::begin_warp`), and that may
        // be the caster: `enter` leaves it there.
        let now = self.units()[crate::map::index(index)].action;
        assert!(
            now == entered || entered == cast::CAST_CALAMITY,
            "only a cast moves its caster on"
        );
        Some(None)
    }

    /// The location goal `Reposition` (0040c390) gives a caster: the exact point, alone in the
    /// queue (`PushUnitGoal_005f05bd`), as a player's order.
    fn walk_from_cast(&mut self, index: u32, (x, y): (f32, f32)) {
        assert!(x >= 0.0 && y >= 0.0, "a point of the map");
        assert!(self.units()[crate::map::index(index)].alive, "the living walk");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let target = Target::Location {
            x: x as u16,
            y: y as u16,
            point: super::Point::exact(x, y, 0.0),
            facing: super::Facing::NONE,
        };
        self.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
    }

    /// Where the cast goal of `unit` aims (the goal's slot 10, 0060e80b): its target unit, or
    /// the tile's centre, Teleport's as any other power's. The goal holds the unit itself
    /// (`+0x24`), so one that has died is aimed at where it lies ([`World::target_place`]).
    pub(crate) fn cast_point(&self, unit: &Unit) -> Option<(f32, f32)> {
        let Target::Cast { target, x, y, .. } = unit.goal.target else { return None };
        let point = if target == NO_TARGET {
            Some((f32::from(x) + 0.5, f32::from(y) + 0.5))
        } else {
            self.body_named(target).map(|t| self.target_place(&t))
        };
        assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
        assert!(unit.goal.is_some(), "a goal aims");
        point
    }

    /// Where the cast goal of `unit` aimed once the cast is done: [`World::cast_point`], but a
    /// target that died or went inside since is still read where the original has it, one off the
    /// map at ([`crate::missiles::OFF_MAP`], [`crate::missiles::OFF_MAP`]), as the goal's slot 10
    /// asks nothing of the unit it holds (0060e80b); one deleted since, the tile it was cast on
    /// **[port: the original's goal still holds the unit]**.
    pub(crate) fn cast_point_after(&self, unit: &Unit) -> Option<(f32, f32)> {
        let Target::Cast { target, x, y, .. } = unit.goal.target else { return None };
        let aimed = if target == NO_TARGET { None } else { self.unit_or_replaced(target) };
        let tile = (f32::from(x) + 0.5, f32::from(y) + 0.5);
        let point = aimed.map_or(tile, |t| self.target_place(&t));
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(unit.goal.is_some(), "a goal aims");
        Some(point)
    }

    /// Where the cast goal of `unit` leads and what its range is measured to
    /// (`GoalTargetPosition_0060e605`, the goal's slot 2 and its range test): its target unit;
    /// for Teleport (tech 0x77c) the caster itself, which so never walks; else the tile's
    /// centre on the ground. The target unit is read where it stands or lies, dead or alive, one
    /// off the map far away. A flier's cruise altitude (`+0x210`), when above 0, is the height.
    pub(super) fn cast_stand_point(&self, unit: &Unit) -> Option<[f32; 3]> {
        let Target::Cast { target, x, y, power } = unit.goal.target else { return None };
        let teleport =
            self.calamity_class(power).is_some_and(|c| c.kind == crate::calamity::KIND_TELEPORT);
        let mut point = [0.0; 3];
        if target != NO_TARGET {
            point = self.body_named(target)?.place_seen();
        } else if teleport {
            point = [unit.x, unit.y, unit.z];
        } else if !self.tile_centre((i32::from(x), i32::from(y)), &mut point) {
            return None;
        }
        if unit.attitude.altitude > 0.0 {
            point[2] = unit.attitude.altitude;
        }
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        assert!(unit.goal.is_some(), "a goal leads");
        Some(point)
    }

    /// The tile the cast goal of `unit` leads to ([`World::cast_stand_point`]).
    pub(crate) fn cast_destination(&self, unit: &Unit) -> Option<(u32, u32)> {
        let side = self.map().side();
        let [x, y, z] = self.cast_stand_point(unit)?;
        if x == crate::missiles::OFF_MAP && y == crate::missiles::OFF_MAP {
            // A target off the map: the request brings its place onto the map (004a668a).
            let (x, y) = crate::group_move::goal_tile(self.map(), [x, y, z]);
            return Some((u32::from(x), u32::from(y)));
        }
        let point = (x, y);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let tile = (point.0.max(0.0) as u32, point.1.max(0.0) as u32);
        let on_map = tile.0 < side && tile.1 < side;
        // A target flying past the map's edge (`crate::off_map`) may stand below 0 on an axis;
        // the tile is held there, as the path request holds it (`FUN_004a668a`).
        assert!(point.0.is_finite() && point.1.is_finite(), "a point");
        assert!(!on_map || tile.0 < side, "a tile of the map");
        on_map.then_some(tile)
    }

    /// UnitInWeaponRange under a cast goal (condition 2013 of 0060ea58): the squared distance,
    /// unrounded, at most the power's reach squared. To a target unit it is on the ground
    /// (`DistanceToUnit_00489d06`), which asks nothing of its life: a target that died as the
    /// order ran is in range where it lies, so its caster faces it and there finds it destroyed;
    /// to a place in space (`GE3DPoint::DistanceToSquared`,
    /// `lle` 10001dac, x, y and then the height).
    fn cast_in_range(&self, unit: &Unit) -> bool {
        let Target::Cast { target, power, .. } = unit.goal.target else { return false };
        let Some(class) = self.calamity_class(power).copied() else { return false };
        let reach = X87::load(self.cast_reach(unit, &class));
        let squared = if target == NO_TARGET {
            let Some([x, y, z]) = self.cast_stand_point(unit) else { return false };
            let (dx, dy, dz) =
                (X87::load(unit.x) - x, X87::load(unit.y) - y, X87::load(unit.z) - z);
            dx * dx + dy * dy + dz * dz
        } else {
            let Some(aimed) = self.body_named(target) else { return false };
            if aimed.held {
                return false;
            }
            self.distance_to_unit(unit, &aimed)
        };
        let within = squared <= reach * reach;
        assert!(reach >= 0.0, "a reach");
        assert!(class.kind != 0, "a power the port runs");
        within
    }

    /// FacingEnemyUnit under a cast goal (condition 2027 of 0060ea58): the target unit
    /// (`IsUnitFacingTarget_0061fc51`) or the tile's centre (`IsPointInsideFiringArc_0061fcaf`)
    /// within 2.5° of the facing, both asked with mode 0 (0060eafb), which leaves the class's
    /// firing arc out.
    fn cast_faces(&self, unit: &Unit) -> bool {
        let Some(point) = self.cast_point(unit) else { return false };
        let faces = self.faces(unit, point);
        assert!(point.0.is_finite() && point.1.is_finite(), "a point to face");
        assert!(unit.goal.is_some(), "a goal is faced");
        faces
    }

    /// CalamityTargetStillValid (`CanCast` 0060e793, the class's base `CanCast` 004a8952): the
    /// caster holds the power's cost and the tile lies on the map, explored by the caster's
    /// player and under no calamity immunity that refuses it (`World::cast_allowed`).
    fn can_still_cast(&self, unit: &Unit, tile: (u16, u16), power: u8) -> bool {
        let Some(class) = self.calamity_class(power) else { return false };
        let side = self.map().side();
        let valid = unit.alive
            && unit.mana >= class.cost
            && u32::from(tile.0) < side
            && u32::from(tile.1) < side
            && self.cast_allowed(unit.owner, class, tile);
        assert!(!valid || unit.mana >= class.cost, "the cost is held");
        assert!(class.kind != 0 || !valid || class.cost == 0, "a known power");
        valid
    }
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::super::{Behaviors, Stance};
    use super::*;
    use crate::calamity::{Class, KIND_EXTRA_DAMAGE, KIND_TIME_WARP, PROPHET_SET};
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;
    use std::vec;
    use std::vec::Vec;

    /// The game's prophet script, with its movement include cut to what a walk needs.
    const SCRIPT: &[u8] = b"
        Idle { AmIUnderAttack true(UnderAttack) }
        UnderAttack { AlwaysTrue true(ReacquireGoal) }
        FaceEnemyUnit {
            EnemyUnitDestroyed true(Idle)
            allof(GoalIsCalamity,FacingEnemyUnit) true(CalamityPreCast)
        }
        CalamityPreCast { CalamityTargetStillValid true(CastCalamity) false(Idle) }
        PrepareToCastCalamity { AlwaysTrue true(CastCalamity) }
        ReacquireGoal {
            EnemyUnitDestroyed true(Idle)
            allof(GoalIsCalamity,UnitInWeaponRange) true(CalamityPreCast)
            GoalIsCalamity true(PrepareToMove)
        }
        CastCalamity {
            allof(OwnerIsHuman,OneAndAHalfSecondsElapsed) true(Idle)
            allof(OwnerIsComputer,OneAndAHalfSecondsElapsed) true(PostCalamityFlee)
        }
        PrepareToMove {
            allof(GoalIsCalamity,UnitInWeaponRange) true(FaceEnemyUnit)
            NoMoreWaypoints true(TurnToUnitFacing)
            MovePreparationComplete true(Advance)
        }
        GetNextMoveWaypoint {
            EnemyUnitDestroyed true(Idle)
            allof(GoalIsCalamity,NextWaypointRetrieved,UnitInWeaponRange) true(FaceEnemyUnit)
            NextWaypointRetrieved true(Advance) false(TurnToUnitFacing)
        }
        PostCalamityFlee { AlwaysTrue true(Idle) }
        Advance { ArrivedAtMoveWaypoint true(GetNextMoveWaypoint) }
        TurnToUnitFacing { UnitFacingNotRequired true(ReacquireGoal) }
        ReacquireGoal { AlwaysTrue true(Idle) }
    ";

    /// A power reaching one tile (plus the prophet's own two): a battle cry with no graphics,
    /// lasting 90 s, or Time Warp on the citizen (set 84) lasting 3 s.
    pub(crate) fn power(kind: i32) -> Class {
        Class {
            kind,
            cost: 40,
            unit_set: if kind == KIND_TIME_WARP { 84 } else { 86 },
            range: 1.0,
            radius: 1.0,
            duration_milliseconds: if kind == KIND_TIME_WARP { 3000 } else { 90_000 },
            wait_milliseconds: if kind == KIND_TIME_WARP { 500 } else { 0 },
            object: -1,
            ..Class::default()
        }
    }

    /// Runs `body` on a world whose class 1, a prophet with 100 power and range 2, follows the
    /// script, with tech 9900 granting `class`, at war with player 2.
    fn with_prophet<T>(class: Class, body: impl FnOnce(&mut World<'_>) -> T) -> T {
        with_prophet_at(class, 0, body)
    }

    /// [`with_prophet`] with `class` at `dbcalamity` position `position`, the positions before
    /// it holding no class the port runs (kind 0), and tech 9900 granting it.
    pub(crate) fn with_prophet_at<T>(
        class: Class,
        position: u8,
        body: impl FnOnce(&mut World<'_>) -> T,
    ) -> T {
        with_caster(class, position, |_| {}, body)
    }

    /// [`with_prophet_at`], the fixture given to `adjust` (the tech is its last) before the
    /// world is made.
    pub(crate) fn with_caster<T>(
        class: Class,
        position: u8,
        adjust: impl FnOnce(&mut Fixture),
        body: impl FnOnce(&mut World<'_>) -> T,
    ) -> T {
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 64],
            vec![tai::Transition::default(); 128],
            vec![0u16; 256],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table = tai::load(SCRIPT, &mut |_| None, storage).unwrap();
        assert!(super::super::scriptable(&table), "the cast actions are ported");
        let (mut idle_actions, mut idle_transitions, mut idle_conditions) =
            (vec![tai::Action::default(); 4], vec![tai::Transition::default(); 4], vec![0u16; 4]);
        let storage = tai::Storage {
            actions: &mut idle_actions,
            transitions: &mut idle_transitions,
            conditions: &mut idle_conditions,
        };
        let tables = [table, tai::load(b"", &mut |_| None, storage).unwrap()];
        let stances = [Stance::default()];
        let mut fixture = Fixture::sized(10);
        fixture.players = 3;
        // A radius, so a warped unit finds room to come back (`FUN_0062e201`).
        fixture.classes[2].inner_collision_sphere = 0.5;
        let prophet = &mut fixture.classes[1];
        (prophet.mana_maximum, prophet.range, prophet.attack) = (100, 2.0, 0.0);
        for other in 2..5 {
            fixture.classes[other].behavior_group = 1;
        }
        let mut sets = vec![[0u64; crate::effects::SET_WORDS]; 146];
        sets[usize::try_from(PROPHET_SET).unwrap()][0] = 1 << 1;
        (sets[84][0], sets[86][0]) = (1 << 2, 1 << 2);
        fixture.sets = sets;
        fixture.calamities = vec![Class::default(); usize::from(position)];
        fixture.calamities.push(class);
        let tech = crate::techs::Tech {
            id: 9900,
            kind: crate::techs::POWER_KIND,
            calamity: i32::from(position),
            // Made by the fighter, the caster (`UnitMayCast_005befcb`).
            producers: [1, 0, 0, 0],
            producer_count: 1,
            ..crate::techs::Tech::default()
        };
        fixture.techs.push(tech);
        adjust(&mut fixture);
        let mut world = fixture.world(5);
        // Casts need the tile explored (`CanCast` 004a8952).
        world.set_sees_all(1, true);
        world.set_behaviors(Behaviors { tables: &tables, stances: &stances });
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        body(&mut world)
    }

    fn order(world: &mut World<'_>, action: Action) {
        // The caster is selected, as its panel shows the power.
        if let Action::Cast { unit, .. } | Action::CastOn { unit, .. } = action {
            world.selection_add(1, unit);
        }
        let tick = world.tick();
        world.submit(Command { tick, player: 1, sequence: tick, action }).unwrap();
    }

    /// Each tick's checksum, the prophet's action and power, and the calamities alive.
    type Trace = Vec<(u64, u16, u32, usize)>;

    /// A prophet ordered to cast on a place twelve tiles away: the tick it cast and its trace.
    fn cast_far(world: &mut World<'_>) -> (u32, Trace) {
        let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
        order(world, Action::Cast { unit: prophet, tech: 9900, tile: (16, 10) });
        let mut trace = Vec::new();
        let mut cast_at = 0;
        for tick in 1..=300 {
            world.step();
            let unit = *world.unit(prophet).unwrap();
            if cast_at == 0 && !world.calamities().is_empty() {
                cast_at = tick;
                let (dx, dy) = (16.5 - unit.x, 10.5 - unit.y);
                assert!(dx * dx + dy * dy <= 9.0, "cast from within three tiles: {}", unit.x);
                assert_eq!(unit.action, cast::CAST_CALAMITY, "in CastCalamity");
                assert_eq!(unit.animation, crate::animation::CAST, "playing the cast (11)");
                assert_eq!(unit.mana, 60, "the cost paid at the cast");
            }
            trace.push((world.checksum(), unit.action, unit.mana, world.calamities().len()));
        }
        (cast_at, trace)
    }

    /// A cast at a place is faced within 2.5°, not within the class's arc (0060eafb asks
    /// `IsPointInsideFiringArc_0061fcaf` with mode 0), and its range counts the height
    /// (`GE3DPoint::DistanceToSquared`).
    #[test]
    fn a_place_is_faced_closely_and_reached_in_space() {
        with_prophet(power(KIND_EXTRA_DAMAGE), |world| {
            let id = world.spawn(1, 1, 8.5, 10.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::Cast { target: NO_TARGET, x: 11, y: 10, power: 0 };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            let mut unit = world.units()[crate::map::index(index)];
            // The place lies on +x: yaw −π/2 faces it.
            unit.yaw = -core::f32::consts::FRAC_PI_2 + 0.1;
            assert!(world.inside_arc(&unit, (11.5, 10.5)), "in the 20° arc");
            assert!(!world.cast_faces(&unit), "but not faced");
            unit.yaw = -core::f32::consts::FRAC_PI_2 + 0.03;
            assert!(world.cast_faces(&unit));
            assert!(world.cast_in_range(&unit), "three tiles off, the edge of its reach");
            unit.z += 0.5;
            assert!(!world.cast_in_range(&unit), "above it");
        });
    }

    /// Teleport is always in range, its caster never walking (0060e605, tech 0x77c), but the
    /// caster turns to the place first as for any power (slot 10, 0060e80b).
    #[test]
    fn a_teleport_is_turned_to_and_not_walked_to() {
        with_prophet(power(crate::calamity::KIND_TELEPORT), |world| {
            let id = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let target = Target::Cast { target: NO_TARGET, x: 16, y: 10, power: 0 };
            world.push_goal(index, Goal { target, player: true, attempts: 0 }, false);
            let mut unit = world.units()[crate::map::index(index)];
            assert!(world.cast_in_range(&unit));
            assert_eq!(world.cast_destination(&unit), Some((4, 10)), "its own tile");
            assert_eq!(world.cast_point(&unit), Some((16.5, 10.5)), "aimed at the place");
            unit.yaw = core::f32::consts::FRAC_PI_2;
            assert!(!world.cast_faces(&unit), "its back to it");
            unit.yaw = -core::f32::consts::FRAC_PI_2;
            assert!(world.cast_faces(&unit));
        });
    }

    /// A scripted caster's Teleport freezes it where it stands, its action and goal kept
    /// (004ac171), and brings it down at the place, thawed; then it goes Idle and drops the
    /// goal. The freeze used to send it Idle inside the cast, which stopped a late game on
    /// 2026-12-20.
    #[test]
    fn a_scripted_caster_teleports() {
        let teleport = Class {
            duration_milliseconds: 2000,
            wait_milliseconds: 500,
            hit_point_share: 0.5,
            ..power(crate::calamity::KIND_TELEPORT)
        };
        // A radius, so the caster finds room to come down (`FUN_0062e201`).
        let room = |fixture: &mut Fixture| fixture.classes[1].inner_collision_sphere = 0.5;
        with_caster(teleport, 0, room, |world| {
            let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
            order(world, Action::Cast { unit: prophet, tech: 9900, tile: (16, 10) });
            let (mut cast, mut away) = (false, false);
            for _ in 0..300 {
                world.step();
                let unit = *world.unit(prophet).unwrap();
                if !cast && !world.calamities().is_empty() {
                    cast = true;
                    assert!(unit.frozen, "frozen as it casts");
                    assert_eq!(unit.action, cast::CAST_CALAMITY, "still casting");
                    assert!(matches!(unit.goal.target, Target::Cast { .. }), "its goal kept");
                    assert_eq!(unit.mana, 60, "the cost paid");
                }
                away |= unit.held;
            }
            assert!(cast && away, "it cast and left the map");
            let unit = *world.unit(prophet).unwrap();
            assert!(unit.alive && !unit.held && !unit.frozen, "back and thawed");
            assert_eq!(unit.tile(), (16, 10), "at the place");
            assert_eq!((unit.action, unit.goal), (action::IDLE, Goal::default()), "done");
            assert!(world.calamities().is_empty(), "over");
        });
    }

    /// A prophet ordered to cast out of reach walks into it, faces the place and casts, then
    /// goes idle a second and a half later with its goal dropped. Twice, the same trace.
    #[test]
    fn a_prophet_walks_into_range_and_casts() {
        let (cast_at, trace) = with_prophet(power(KIND_EXTRA_DAMAGE), cast_far);
        assert!(cast_at > 20, "it walked first: tick {cast_at}");
        let idle = trace[cast_at as usize..].iter().position(|t| t.1 == action::IDLE).unwrap();
        assert_eq!(idle, 29, "idle 1500 ms after the cast");
        assert_eq!(trace.last().map(|t| (t.2, t.3)), Some((60, 1)), "one cast only");
        let again = with_prophet(power(KIND_EXTRA_DAMAGE), cast_far);
        assert_eq!((cast_at, trace), again, "one order, one trace");
        with_prophet(power(KIND_EXTRA_DAMAGE), |world| {
            cast_far(world);
            let prophet = world.units().iter().find(|u| u.class == 1).unwrap();
            assert_eq!(prophet.goal, Goal::default(), "the goal dropped");
        });
    }

    /// OwnerIsHuman and OwnerIsComputer are the base switch's for every unit, cast goal or not
    /// (`EEUnitClass::EvaluateCondition` 0061b677: `owner+0x9b8`, `owner+0x9b4`): a person's
    /// prophet is human and no computer's, and so is a unit of the world's own player, which is an
    /// `EEHumanPlayer` (`World::is_human`), so the hook that runs first answers as the base does.
    #[test]
    fn the_owner_conditions_read_the_owner() {
        with_prophet(power(KIND_EXTRA_DAMAGE), |world| {
            let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
            let wild = world.spawn(0, 2, 5.5, 10.5, None).unwrap();
            let (prophet, wild) = (world.index_of(prophet).unwrap(), world.index_of(wild).unwrap());
            assert!(world.condition(prophet, OWNER_IS_HUMAN), "a person's");
            assert!(!world.condition(prophet, OWNER_IS_COMPUTER), "no computer's");
            assert!(world.condition(wild, OWNER_IS_HUMAN), "nature's is one too");
            assert!(!world.condition(wild, OWNER_IS_COMPUTER), "nor a computer");
        });
    }

    /// A prophet ordered to cast on a unit out of reach casts once it is in reach; one whose
    /// target dies on the way drops the goal without casting or paying.
    #[test]
    fn a_cast_on_a_unit_follows_it_and_ends_with_it() {
        for dies in [false, true] {
            with_prophet(power(KIND_TIME_WARP), |world| {
                let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
                let victim = world.spawn(2, 2, 14.5, 10.5, None).unwrap();
                let tile = (14, 10);
                order(world, Action::CastOn { unit: prophet, tech: 9900, target: victim, tile });
                for tick in 0..200 {
                    if dies && tick == 5 {
                        let index = world.index_of(victim).unwrap();
                        world.harm(index, 1000, prophet);
                    }
                    world.step();
                }
                let unit = *world.unit(prophet).unwrap();
                // The thawed citizen fights back, so the prophet may be answering it.
                assert!(!CAST_ACTIONS.contains(&unit.action), "done casting: {}", unit.action);
                assert_eq!(unit.goal, Goal::default(), "the goal dropped");
                assert_eq!(unit.mana, if dies { 100 } else { 60 }, "paid only for a cast");
                let (x, ..) = (unit.x, unit.y);
                assert!(dies || x > 10.0, "it walked up to its target: {x}");
                assert!(dies || x < 5.0 || world.unit(victim).unwrap().alive, "the target lives");
            });
        }
    }

    /// A target that dies before the cast begins is still in range where it lies (0060ea58 asks
    /// `DistanceToUnit_00489d06` of the unit the goal holds): a caster near it goes to
    /// FaceEnemyUnit, which finds it destroyed and leaves it Idle where it stood. NeoEE's prophet
    /// 0600004e stood still beside a building just fallen, where the port's walked towards it
    /// (state comparison, powers, seed 1203, tick 23,028). A target off the map is out of range.
    #[test]
    fn a_target_that_died_is_in_range_where_it_lies() {
        with_prophet(power(KIND_TIME_WARP), |world| {
            let prophet = world.spawn(1, 1, 8.5, 10.5, None).unwrap();
            let victim = world.spawn(2, 2, 10.5, 10.5, None).unwrap();
            let action =
                Action::CastOn { unit: prophet, tech: 9900, target: victim, tile: (10, 10) };
            order(world, action);
            let index = world.index_of(victim).unwrap();
            world.harm(index, 1000, prophet);
            assert!(!world.unit(victim).unwrap().alive, "dead as the order runs");
            let at = crate::map::index(world.index_of(prophet).unwrap());
            let mut casting = world.units()[at];
            casting.goal.target = Target::Cast { target: victim, x: 10, y: 10, power: 0 };
            assert!(world.cast_in_range(&casting), "two tiles off");
            assert_eq!(world.cast_point(&casting), Some((10.5, 10.5)), "aimed at the body");
            assert_eq!(world.cast_destination(&casting), Some((10, 10)), "and led to it");
            for _ in 0..40 {
                world.step();
            }
            let unit = *world.unit(prophet).unwrap();
            assert_eq!((unit.x, unit.y), (8.5, 10.5), "it never walks");
            assert_eq!((unit.goal, unit.mana), (Goal::default(), 100), "the goal dropped, unpaid");
            world.unit_mut(index).held = true;
            assert!(!world.cast_in_range(&casting), "off the map");
        });
    }

    /// A power ordered on a unit already dead but still listed is taken (004b455d, 004afd31):
    /// the first selected prophet alone gets the goal in a new group, and drops it, standing
    /// where it was and with its power unspent. On a unit deleted or gone nobody takes it.
    #[test]
    fn a_power_ordered_on_the_dead_is_taken_and_dropped() {
        use crate::calamity::{KIND_FIRE, KIND_MORALE, KIND_PLAGUE};
        for kind in [KIND_FIRE, KIND_PLAGUE, KIND_MORALE, KIND_TIME_WARP] {
            with_prophet(power(kind), |world| {
                let prophets = [8.5, 9.5].map(|y| world.spawn(1, 1, 8.5, y, None).unwrap());
                let victim = world.spawn(2, 2, 10.5, 10.5, None).unwrap();
                let index = world.index_of(victim).unwrap();
                world.harm(index, 1000, prophets[0]);
                assert!(!world.unit(victim).unwrap().alive, "kind {kind}: dead but listed");
                prophets.iter().for_each(|&id| {
                    world.selection_add(1, id);
                });
                let goals = |world: &World<'_>| {
                    prophets.map(|id| world.unit(id).unwrap().order_goal().is_some())
                };
                world.order_cast_on(1, prophets[0], 9900, (0x00ff_fff0, (10, 10)));
                assert_eq!(goals(world), [false, false], "kind {kind}: nobody there");
                world.unit_mut(index).deleted = true;
                world.order_cast_on(1, prophets[0], 9900, (victim, (10, 10)));
                assert_eq!(goals(world), [false, false], "kind {kind}: deleted");
                world.unit_mut(index).deleted = false;
                world.order_cast_on(1, prophets[0], 9900, (victim, (10, 10)));
                assert_eq!(goals(world), [true, false], "kind {kind}: the first takes it");
                let caster = *world.unit(prophets[0]).unwrap();
                assert_eq!(world.group_members(caster.group).1, 1, "alone in the cast's group");
                for _ in 0..40 {
                    world.step();
                }
                assert_eq!(goals(world), [false, false], "kind {kind}: dropped");
                let after = *world.unit(prophets[0]).unwrap();
                assert_eq!((after.x, after.y, after.mana), (8.5, 8.5, 100), "still, unpaid");
                assert!(world.calamities().is_empty(), "kind {kind}: nothing cast");
            });
        }
    }

    /// A cast puts its caster in a new group of its own, out of the one it was in, on a place
    /// or on a unit (`EEMCastCalamity::Execute` 004b455d): it claims points there. A cast
    /// refused leaves the group as it was.
    #[test]
    fn a_caster_joins_the_casts_own_group() {
        for on_unit in [false, true] {
            let kind = if on_unit { KIND_TIME_WARP } else { KIND_EXTRA_DAMAGE };
            with_prophet(power(kind), |world| {
                let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
                let friend = world.spawn(1, 1, 5.5, 12.5, None).unwrap();
                let victim = world.spawn(2, 2, 14.5, 10.5, None).unwrap();
                let indices = [prophet, friend].map(|id| world.index_of(id).unwrap());
                let old = world.group_build(1, &indices).unwrap();
                let cast = |tech| {
                    if on_unit {
                        Action::CastOn { unit: prophet, tech, target: victim, tile: (14, 10) }
                    } else {
                        Action::Cast { unit: prophet, tech, tile: (16, 10) }
                    }
                };
                order(world, cast(9901));
                world.step();
                assert_eq!(world.unit(prophet).unwrap().group, old, "no such power: it stays");
                order(world, cast(9900));
                world.step();
                let unit = *world.unit(prophet).unwrap();
                assert!(unit.goal.is_some(), "on its way to cast");
                assert_ne!(unit.group, crate::active_groups::NO_GROUP, "in a group");
                assert_ne!(unit.group, old, "the cast's own");
                assert_eq!(world.group_members(unit.group).1, 1, "alone in it");
                assert_eq!(world.unit(friend).unwrap().group, old, "its friend stays");
            });
        }
    }

    /// The cast goal is saved and loaded mid-walk: the loaded world runs on in step.
    #[test]
    fn a_saved_cast_goal_runs_on() {
        let bytes = with_prophet(power(KIND_EXTRA_DAMAGE), |world| {
            let prophet = world.spawn(1, 1, 4.5, 10.5, None).unwrap();
            order(world, Action::Cast { unit: prophet, tech: 9900, tile: (16, 10) });
            for _ in 0..10 {
                world.step();
            }
            let goal = world.unit(prophet).unwrap().order_goal().target;
            assert!(matches!(goal, Target::Cast { target: NO_TARGET, x: 16, y: 10, power: 0 }));
            let mut bytes = vec![0u8; 1 << 22];
            let length = crate::save::save(world, &mut bytes).unwrap() as usize;
            bytes.truncate(length);
            let mut sums = Vec::new();
            for _ in 0..150 {
                world.step();
                sums.push(world.checksum());
            }
            (bytes, sums)
        });
        let sums = with_prophet(power(KIND_EXTRA_DAMAGE), |world| {
            world.spawn(1, 1, 4.5, 10.5, None).unwrap();
            crate::save::load(world, &bytes.0).unwrap();
            (0..150)
                .map(|_| {
                    world.step();
                    world.checksum()
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(sums, bytes.1, "the same ticks after the load");
    }
}
