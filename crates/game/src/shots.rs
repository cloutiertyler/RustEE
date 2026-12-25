//! Hits, splash and projectiles (`notes/combat.md` 1.4, 1.6, 2.5).
//!
//! A hit damages its target by the combat tables, then every unit within the attacker's
//! area-effect radius of the blast (the attacker for a direct weapon, the landing point for a
//! projectile) takes the same formula's damage with no falloff (`EEUnitClass_cpp_0061dae6`):
//! other players' units, allies included, in full; the attacker's own units only when its
//! class has a friendly splash factor, which scales their share before rounding.
//!
//! A ranged attacker whose class fires a projectile launches a shot instead of hitting. Its
//! launch speed is that of a 45° arc over its range (`EEUnitClassUpgrade::SetRange` 0062814d:
//! `sqrt(g · range / 2c²)`, `g` the projectile class's acceleration, `c` the table cosine of
//! π/4, so not quite `sqrt(g · range)`); the launch angle solves the ballistic equation for the
//! distance and the rise to the target (`FUN_0062cbb3`), the lower of the two angles unless the
//! class shoots over obstacles, and 45° when there is no solution. The projectile then flies its
//! arc turn by turn and lands on what it strikes, on the ground or in the water
//! (`crate::ballistic`). There is no miss roll, as in the original: a projectile misses a target
//! that has walked off its arc. Missiles and torpedoes fly turn by turn too
//! (`crate::missiles`).

use crate::combat::Stance;
use crate::player_events::Struck;
use crate::scalar::{X87, ceiling, cos, round_ties_even};
use crate::units::Unit;
use crate::world::World;

/// Shots in flight at once. The original has no such limit (`LaunchProjectile_0062028b` makes a
/// unit of the projectile's class, on its owner's growing vector), so the sky is far larger than
/// the largest volleys, and past it the game stops: a shot left out would draw nothing from the
/// synchronized generator and be missing from the checksum.
pub const SHOTS_MAX: usize = 2048;
/// The units one blast reaches, trees and buildings among them. The original walks the tiles'
/// lists (0061dae6), however many they hold; past this the game stops.
const BLAST_MAX: usize = 4096;
/// The target of a shot aimed at the ground: no unit has this id.
pub const GROUND: u32 = u32::MAX;
/// The angle a shot takes when no arc reaches its target (`DAT_0082b668`, π/4).
const FALLBACK_ANGLE: f32 = core::f32::consts::FRAC_PI_4;
/// The longest flight, in ticks: over a minute of game time at the shortest step a host grants
/// (255 ticks a second), where 1200 ticks are 10 s at the original host's 120. A nearly vertical
/// arc is cut short here, and a missile still flying lands where it is **[port: the original
/// bounds no flight]**.
pub(crate) const FLIGHT_TICKS_MAX: i32 = 20_000;
const _: () = assert!(FLIGHT_TICKS_MAX >= 60 * 255, "a minute at the shortest step");

/// `damage` as a unit held by morale calamities takes it (`FUN_005edca4`, `notes/combat.md`
/// 1.7): `(heartened, shaken)` count the calamities raising and lowering its morale. Raised, it
/// loses `round(0.8 × damage)`; lowered, it gains `round(0.6 × damage)`; both shares come from
/// the damage as it arrived, after area morale.
pub fn under_calamities(damage: u32, (heartened, shaken): (u8, u8)) -> u32 {
    let share = |part: f32| {
        #[allow(clippy::cast_precision_loss, reason = "damage of a few thousand")]
        let share = round_ties_even(damage as f32 * part);
        u32::try_from(share).expect("a share of a damage is not negative")
    };
    let cut = if heartened > 0 { share(0.8) } else { 0 };
    let added = if shaken > 0 { share(0.6) } else { 0 };
    assert!(cut <= damage, "no more than the damage taken away");
    assert!(added <= damage, "at most the damage again");
    let taken = damage - cut + added;
    assert!(heartened > 0 || taken >= damage, "only a raised morale lessens it");
    assert!(shaken > 0 || taken <= damage, "only a lowered morale adds to it");
    taken
}

/// The launch speed of a projectile of acceleration `gravity` from a class of `range`
/// (`EEUnitClassUpgrade::SetRange` 0062814d): `g · range / (c² + c²)` on the stack, `c` the
/// cosine of π/4 from the table (0.707107), its root in double, stored.
pub fn launch_speed(gravity: f32, range: f32) -> f32 {
    assert!(gravity > 0.0 && range > 0.0, "a weight and a reach");
    let cosine = X87::load(cos(FALLBACK_ANGLE));
    let speed = (X87::load(gravity) * range / (cosine * cosine + cosine * cosine)).sqrt().store();
    assert!(speed > 0.0 && speed.is_finite(), "a speed");
    speed
}

/// The launch speed a class of `range` gives its projectile (`EEUnitClassUpgrade::SetRange`
/// 0062814d, stored at stats `+0xc0`): a dropped projectile (unit class 11, the bombs) falls
/// at its own class's maximum velocity (`class+0x430`); any other is [`launch_speed`] from its
/// class's acceleration (`class+0x438`). A class without a projectile has none (0), which the
/// callers never reach.
pub fn class_launch_speed(projectile: &crate::classes::Class, range: f32) -> f32 {
    let speed = if projectile.unit_class == DROPPED_CLASS {
        projectile.maximum_velocity
    } else {
        launch_speed(projectile.acceleration, range)
    };
    assert!(speed.is_finite(), "a speed");
    assert!(projectile.unit_class == DROPPED_CLASS || speed > 0.0, "a thrown shot flies");
    speed
}

/// The unit class of projectiles that are dropped rather than thrown (`class+0x4b4` 0xb).
const DROPPED_CLASS: i32 = 11;
/// The unit classes of land citizens, who spoil no carcass, and of land units, animals among
/// them.
const CITIZEN_CLASS: i32 = 6;
const GAME_CLASS: i32 = 5;
/// The resource type of food.
const FOOD: i32 = 2;
/// What a carcass keeps when a soldier felled the animal (`DAT_00825450`).
const CARCASS_SHARE: f32 = 0.25;

/// The angle (radians above level) a projectile launched at `speed` takes to land `distance`
/// tiles away (a double root, unrounded, as the original's `sqrt` returns it) and `rise`
/// higher (target's height less the shooter's, on the stack) (`SolveProjectileTrajectory`
/// 0062cbb3): the two roots of the ballistic equation, the higher one when `high`. `None` when
/// no arc reaches (the original then fires at 45°). Straight above or below its muzzle a target
/// makes both tangents 0/0, and `UMArcTan` (`lle` 1007dda4), finding `-1/x` not finite, gives
/// −π/2 for each: the shot goes straight down.
///
/// The x87 order: the distance is stored but squared unrounded; `k = −g d² / 2v²` is stored
/// but used unrounded in the discriminant `d² − 4k(k − rise)`; the root of that, `2k` and each
/// tangent are stored; each angle is `UMArcTan` of its tangent; the lower is stored, the higher
/// is kept on the stack; the chosen one is stored.
pub fn launch_angle(gravity: f32, speed: f32, distance: X87, rise: X87, high: bool) -> Option<f32> {
    assert!(gravity > 0.0 && speed > 0.0, "a projectile with a weight and a speed");
    assert!(distance >= 0.0 && distance.double().is_finite() && rise.double().is_finite());
    if distance == 0.0 {
        return Some(-crate::scalar::HALF_PI);
    }
    let stored = distance.store();
    let squared = distance * distance;
    let k = -(X87::load(gravity) * squared / (X87::load(speed) * speed * 2.0));
    let discriminant = squared - (k - rise) * k * 4.0;
    let k_stored = k.store();
    if discriminant.double().is_nan()
        || discriminant < 0.0
        || k_stored == 0.0
        || !k_stored.is_finite()
    {
        return None;
    }
    let root = discriminant.sqrt().store();
    let twice = k_stored + k_stored;
    let first = arc_tan_of((X87::load(root) - stored) / twice).store();
    let second = arc_tan_of((-X87::load(stored) - root) / twice);
    let (low, high_angle) = if X87::load(first) > second {
        (second.store(), X87::load(first))
    } else {
        (first, second)
    };
    assert!(X87::load(low) <= high_angle, "ordered");
    let angle = if high { high_angle.store() } else { low };
    assert!(angle.abs() <= core::f32::consts::FRAC_PI_2 + 1.0e-4, "an angle above level");
    Some(angle)
}

/// `UMArcTan` of a tangent stored to `f32` as its argument.
fn arc_tan_of(tangent: X87) -> X87 {
    let argument = tangent.store();
    assert!(argument.is_finite(), "a finite tangent");
    rts_engine::trig::arc_tan(argument)
}

/// Who fired, from where, with which class's stats.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Source {
    pub id: u32,
    pub owner: u8,
    pub class: u16,
    pub x: f32,
    pub y: f32,
    /// The launcher's body height at launch (`+0x210`), which the elevation factor reads.
    pub z: f32,
    /// The tile (`+0x1c`, `+0x20`) the launcher stood on when it was rebuilt as a new unit
    /// ([`World::rebuild_as_new`]), its id going to nobody: the original's projectile keeps the
    /// old, dead unit (`+0x1e0`, a counted reference), whose tile its blow's event sees.
    pub rebuilt_at: Option<(u16, u16)>,
    /// Whether the launcher was in high mode (`+0x342`) when it was rebuilt as another unit, or
    /// its projectiles put it there since: the projectile still asks the old unit it holds
    /// (`World::struck_unit`, 0061f6a4). False while a unit has the launcher's id, a deleted one
    /// too, whose own says ([`crate::units::Unit::high`]).
    pub gone_high: bool,
}

/// A projectile in flight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shot {
    /// The projectile's own unit id, its owner's next serial as it was made (the original's
    /// projectiles are complex units; `crate::remains`).
    pub id: u32,
    /// The projectile's class (the launcher's `class+0x3fc`, or the explosion class).
    pub projectile: u16,
    pub source: Source,
    /// The unit it flies at, or [`GROUND`].
    pub target: u32,
    /// The tick it lands on, and the tick it was launched on.
    pub due: u32,
    pub launched: u32,
    /// Where it was aimed: the ground point, or where its target stood at launch.
    pub point: (f32, f32),
    /// Its place on the active list (`crate::active`): projectiles are units there, added at
    /// the end of their launch's tick by owner in index order, each owner's in launch order
    /// (`crate::active::WAITING` until then), and joining at the next tick's start; 0 once
    /// landed.
    pub activation: u32,
    /// A missile's or torpedo's flight, flown turn by turn; `due` is then the latest it lands.
    pub missile: Option<crate::missiles::Missile>,
    /// A ballistic projectile's flight (`crate::ballistic`); `due` is then the latest it lands.
    pub ballistic: Option<crate::ballistic::Ballistic>,
    /// The projectile's attack goals that count toward its owner's war as they end
    /// (`crate::war`): [`WAR_LAUNCHED`], the goal its launch made on a unit, and
    /// [`WAR_CROSSED`], the one it pushed on a unit it crossed; each set when its target, as
    /// the goal ends, is not a herd animal.
    pub war: u8,
    /// Its place on the world's list (`crate::unit_list`), and 1; 0 for none.
    pub list_place: u16,
    /// The graphic whose model it still has when its class was given another in the tick it was
    /// made (`World::replace_graphic`), 0 for its class's.
    pub made_graphic: i32,
    /// What only a save in the original's format reads (`crate::shot_entries`).
    pub kept: Kept,
}

/// A projectile's fields that no rule of the port reads but the original's record holds
/// (`EEComplexUnit::Save` 005e6c29, `notes/saved-games-format.md` 6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kept {
    /// The bob phase its `Reset` drew (`+0x220`, [`World::reset_drawn`]).
    pub bob_phase: f32,
    /// Its attack goal's tile (`EEUGAttackUnit+0x34`, `+0x38`): its target's tile (`+0x1c`,
    /// `+0x20`) when the goal was made (0060ad45) or given another target (`SetTarget`
    /// 0060b544).
    pub goal_tile: (i32, i32),
    /// Its ground goal's point (`EEUGAttackGround`): the point a ground shot was launched at
    /// (`LaunchProjectile_0062028b`'s fourth argument), or the corner of the tile its dead
    /// target stood on at the tile's lowest height (SelectNewTarget's entry 00607b11).
    pub ground: [f32; 3],
    /// The units it felled (`u+0x332`), which only its record shows.
    pub kills: u16,
    /// A ballistic projectile's own speed (`+0x238`), which `InitializeFlight` (00607e2b) sets
    /// to the cosine of its angle times its launch speed and nothing changes after: the
    /// movement reads the launcher's stats anew (`crate::ballistic`), and what is left of a
    /// ground shot sinks at it (`crate::remains`).
    pub speed: f32,
}

/// [`Shot::war`]'s bit for the goal made at the launch.
pub const WAR_LAUNCHED: u8 = 1;
/// [`Shot::war`]'s bit for the goal pushed on a unit crossed.
pub const WAR_CROSSED: u8 = 2;

impl World<'_> {
    /// Unit `index` attacks unit `target_index` (`UnitFireWeaponOnce_0061e11c`): its reload
    /// starts unless the attack's start already started it, and the target is hit now or a
    /// projectile is launched at it. The target may have died since the swing began, or be deleted
    /// (a slot is never used again): it is fired at all the same, and only its damage comes to
    /// nothing.
    pub(crate) fn strike(&mut self, index: u32, target_index: u32) {
        let (attacker, defender) =
            (self.units[crate::map::index(index)], self.units[crate::map::index(target_index)]);
        assert!(attacker.alive, "only the living fight");
        assert!(!(defender.alive && defender.deleted), "the deleted are dead");
        let class = self.class_of(&attacker);
        let (converts, reload) = (class.conversion_chance > 0.0, class.reload_milliseconds);
        // The timer starts, and grows by half in high mode (`crate::ammunition`).
        self.start_reload(index);
        // A priest's attack is a conversion attempt (notes/combat.md 4.2).
        if converts {
            self.attempt_conversion(index, target_index);
            return;
        }
        let source = source(&attacker);
        let point = (defender.x, defender.y);
        let aim = self.struck_point(&defender);
        self.note_strike(index, defender.id, aim);
        if !self.launch(&attacker, defender.id, point, aim) {
            if let Some(struck) = self.direct_struck(&attacker, &defender, target_index) {
                self.land(source, Some(struck), (attacker.x, attacker.y), true);
            }
        }
        // A bomber spends a round, then the next mount fires next (0061e398 to 0061e3c3).
        self.spend_ammunition(index);
        self.next_mount(index);
        assert!(self.shot_count <= SHOTS_MAX);
        let timer = self.units[crate::map::index(index)].reload_milliseconds;
        assert!(timer != 0 || reload == 0, "it reloads");
    }

    /// Whom a direct weapon's hit from `attacker` on `defender` (at `target_index`) lands on
    /// (`UnitFireWeaponOnce_0061e11c`): a class with no projectile, a range above 1 and that
    /// may not shoot high (`stats+0x15c`) asks the line of fire (`FUN_00637f5a`); blocked, the
    /// hit lands on the wall in the way when it is an enemy's, and on no one when nothing or a
    /// friend's wall stands there (whose ground effect or hit effect only shows). Otherwise
    /// the defender.
    fn direct_struck(&self, attacker: &Unit, defender: &Unit, target_index: u32) -> Option<u32> {
        let class = self.class_of(attacker);
        if class.projectile > 0 || class.range <= 1.0 || class.shoots_high {
            return Some(target_index);
        }
        let Some(found) = self.line_of_fire(attacker, defender) else { return Some(target_index) };
        if !found.blocked {
            return Some(target_index);
        }
        let blocker = found.blocker?;
        let owner = self.units[crate::map::index(blocker)].owner;
        let enemy = owner != attacker.owner && self.at_war(attacker.owner, owner);
        assert!(blocker < self.unit_count, "a unit of the world");
        assert!(class.range > 1.0, "a weapon that reaches past its tile");
        enemy.then_some(blocker)
    }

    /// Unit `index` attacks the ground at `aim` (`EEUGAttackGround`, AttackLocation): its
    /// reload starts unless already running, and a projectile is launched there, or a direct
    /// weapon's blast lands on it now. Only the splash hurts anyone. `aim` is the goal's own
    /// point with its height ([`World::ground_goal_point`]), which `GetAimPoint_00633413` reads
    /// through goal slot 10: 0 over a bed below the water for a player's order, and the tile's
    /// lowest corner for a volcano's lava, not the ground's height there.
    pub(crate) fn strike_ground(&mut self, index: u32, aim: [f32; 3]) {
        let point = (aim[0], aim[1]);
        let attacker = self.units[crate::map::index(index)];
        assert!(attacker.alive, "only the living fight");
        assert!(point.0.is_finite() && point.1.is_finite(), "a point on the map");
        let class = self.class_of(&attacker);
        let (direct, reload) = (class.projectile <= 0, class.reload_milliseconds);
        self.start_reload(index);
        self.note_strike(index, GROUND, aim);
        if !self.launch(&attacker, GROUND, point, aim) {
            // A direct weapon's blast centres on the attacker, not the point: with no
            // projectile class (`+0x3fc`) and no target (`GetAimPoint_00633413` gives none for
            // the ground), `UnitFireWeaponOnce_0061e11c` goes to `UnitApplyHitAndSplash_0061de61`,
            // whose `ApplySplashDamage_0061dae6` walks the tiles round the source's own tile
            // (`+0x1c`, `+0x20`) and measures from it (`UnitSquaredDistance2D_00406d5e`)
            // **[sure]**. A class with a projectile that the port cannot fly (no speed, as the
            // volcano's lava) lands at the point at once, standing for the flight there
            // **[port]**.
            let center = if direct { (attacker.x, attacker.y) } else { point };
            self.land(source(&attacker), None, center, true);
        }
        self.spend_ammunition(index);
        self.next_mount(index);
        let timer = self.units[crate::map::index(index)].reload_milliseconds;
        assert!(timer != 0 || reload == 0, "it reloads");
    }

    /// Launches a projectile from `attacker` at `target` (a unit id or [`GROUND`]) aimed at
    /// `point`, its aim point `aim`; false for a direct weapon, which hits at once.
    fn launch(&mut self, attacker: &Unit, target: u32, point: (f32, f32), aim: [f32; 3]) -> bool {
        let class = self.class_of(attacker);
        // Whatever its range (0061e1e2 asks for a projectile alone): the range above 1 is asked
        // only of a class without one ([`World::direct_struck`]).
        let missile = self.missile_flight(attacker, class.projectile, aim, target);
        let ballistic = match missile {
            Some(_) => None,
            None => {
                let Some(thrown) = self.throw(attacker) else { return false };
                Some(self.ballistic_flight(attacker, aim, thrown))
            }
        };
        crate::room::place("shots in flight", self.shot_count, SHOTS_MAX);
        // The projectile is made as a unit of its class, with the factory's draws.
        let projectile = u16::try_from(self.class_of(attacker).projectile).unwrap_or(0);
        let present = self.rules.classes.get(usize::from(projectile)).is_some_and(|c| c.present);
        let bob_phase = if projectile > 0 && present {
            self.projectile_made(attacker.owner, projectile).1
        } else {
            0.0
        };
        let launched = self.tick();
        let due = launched + FLIGHT_TICKS_MAX.unsigned_abs();
        let source = source(attacker);
        // Made during a tick, it joins after its owner adds it at the end (`crate::active`).
        let activation = self.defer_shot(source.owner);
        let id = self.take_id(source.owner);
        // The goal is made with the projectile where it was made (its transformation is set
        // before, 00620598).
        let at = match (&missile, &ballistic) {
            (Some(missile), _) => missile.position(),
            (None, Some(ballistic)) => ballistic.at(),
            (None, None) => [attacker.x, attacker.y, attacker.z],
        };
        let target = self.projectile_goal_target(target, (at[0], at[1]));
        let war = self.launch_goal(source.owner, target);
        let goal_tile = self.goal_tile_of(target);
        let ground = if target == GROUND { aim } else { [0.0; 3] };
        self.shots[self.shot_count] = Shot {
            id,
            projectile,
            source,
            target,
            due,
            launched,
            point,
            activation,
            missile,
            ballistic,
            war,
            list_place: 0,
            made_graphic: 0,
            kept: Kept {
                bob_phase,
                goal_tile,
                ground,
                kills: 0,
                speed: ballistic.map_or(0.0, |f| crate::ballistic::struck(&f).1),
            },
        };
        let tile = self.shot_tile(&self.shots[self.shot_count]);
        // Its place on the world's list is found from its launcher (00620579, 00623bda).
        let launcher = self.index_of(attacker.id);
        self.shots[self.shot_count].list_place = self.list_projectile(tile, launcher);
        self.shot_count += 1;
        assert!(missile.is_none() || ballistic.is_none(), "one kind of flight");
        assert!(self.shot_count <= SHOTS_MAX);
        true
    }

    /// The tile an attack goal on unit `target` keeps (`EEUGAttackUnit+0x34`, `+0x38`, from the
    /// target's `+0x1c`, `+0x20` in 0060ad45 and `SetTarget` 0060b544); `(0, 0)` for the ground
    /// or a unit gone.
    pub(crate) fn goal_tile_of(&self, target: u32) -> (i32, i32) {
        let found = self.unit_or_replaced(target).filter(|_| target != GROUND);
        let Some(unit) = found else { return (0, 0) };
        if unit.held {
            return (scenario::players::OFF_MAP, scenario::players::OFF_MAP);
        }
        let tile = crate::original::tile_of(self, &unit, true);
        assert!(target != GROUND, "a unit's tile");
        assert_eq!(unit.id, target, "the target's own");
        tile
    }

    /// The ground goal SelectNewTarget's entry (00607b11) pushes for shot `at`, whose target is
    /// dead: the corner of the tile the target stands on (or its goal's tile, the target gone),
    /// at the tile's stored lowest height (`+0x10`), 0 off the grid.
    pub(crate) fn ground_at_dead_target(&mut self, at: usize) {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        let found = self.unit_or_replaced(shot.target);
        let tile = match found.filter(|u| !u.held && shot.target != GROUND) {
            Some(unit) => crate::original::tile_of(self, &unit, true),
            None => shot.kept.goal_tile,
        };
        let side = self.map().side();
        let on = u32::try_from(tile.0).ok().zip(u32::try_from(tile.1).ok());
        let height = on
            .filter(|(x, y)| *x < side && *y < side)
            .map_or(0.0, |(x, y)| self.map().lowest(x, y));
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let ground = [tile.0 as f32, tile.1 as f32, height];
        self.shots[at].kept.ground = ground;
        assert!(height.is_finite(), "a height");
        assert!(self.shots[at].kept.ground[0].is_finite(), "a point");
    }

    /// The attack goal the launch gives a projectile aimed at unit `target`
    /// (`LaunchProjectile_0062028b` makes an `EEUGAttackUnit`, 0060ad45, with the projectile as
    /// attacker): `owner`'s war count raised (`crate::war`); returns the shot's
    /// [`Shot::war`]. A ground shot's goal (`EEUGAttackGround`) raises nothing.
    pub(crate) fn launch_goal(&mut self, owner: u8, target: u32) -> u8 {
        let found = self.unit_or_replaced(target).filter(|_| target != GROUND);
        let Some(found) = found else { return 0 };
        let counts = self.unit_counts_for_war(&found);
        if counts {
            self.war_goal_raised(owner);
        }
        let war = if counts { WAR_LAUNCHED } else { 0 };
        assert!(found.id == target, "the unit aimed at");
        assert!(war <= WAR_LAUNCHED, "the launch's goal only");
        war
    }

    /// The unit an attack goal of a projectile at `at` is made on when asked for unit `target`
    /// (a unit id or [`GROUND`]; 0060adb3 to 0060ade8, as [`World::attack_goal_aimed`] for a
    /// unit's goal): a chain's head gives way to the part `PickGateChainPart_006311a8` picks
    /// from the projectile's own place. A projectile is never a priest, which would keep it.
    pub(crate) fn projectile_goal_target(&self, target: u32, at: (f32, f32)) -> u32 {
        assert!(at.0.is_finite() && at.1.is_finite(), "a place");
        let Some(index) = self.index_of(target).filter(|_| target != GROUND) else { return target };
        if self.chain_next(index).is_none() || self.chain_container(index).is_some() {
            return target;
        }
        let Some(part) = self.pick_gate_part_from(at, index) else { return target };
        assert!(self.chain_holds(index, part), "a part of the chain given");
        self.units[crate::map::index(part)].id
    }

    /// The attack goal shot `at`'s projectile, now at `place`, pushes on unit `index`, which it
    /// crossed (`PushUnitGoal_005f05bd` of an `EEUGAttackUnit` from 00607f80 and 0060619b,
    /// 14000): its owner's war count raised, [`WAR_CROSSED`] kept for its end, and the goal it
    /// had ended ([`World::shot_goal_replaced`]). Returns the
    /// unit the goal is on, which the projectile's end strikes: `index`, or a part of the chain
    /// it heads ([`World::projectile_goal_target`]).
    pub(crate) fn crossed_goal(&mut self, at: usize, index: u32, place: [f32; 3]) -> u32 {
        assert!(at < self.shot_count, "a live shot");
        assert!(index < self.unit_count, "a unit of the table");
        let crossed = self.units[crate::map::index(index)].id;
        let aimed = self.projectile_goal_target(crossed, (place[0], place[1]));
        let index = self.index_of(aimed).unwrap_or(index);
        self.shots[at].target = aimed;
        self.shots[at].kept.goal_tile = self.goal_tile_of(aimed);
        let owner = self.shots[at].source.owner;
        self.war_goal_made(owner, index);
        // Made before the goal it takes the place of ends, so the count never falls between.
        self.shot_goal_replaced(at);
        if self.counts_for_war(index) {
            self.shots[at].war = WAR_CROSSED;
        }
        index
    }

    /// Shot `at`'s projectile is given another goal in place of the one it has
    /// (`PushUnitGoal_005f05bd` with `keep` 0, as every push on a projectile is: 00607b11,
    /// 006078f9, 00607a5c, 00605e0c, 00608c1a, and the crossings of 00607f80 and 0060619b): the
    /// old one is destroyed there, lowering its owner's count (`crate::war`), not kept until the
    /// projectile or what is left of it goes.
    pub(crate) fn shot_goal_replaced(&mut self, at: usize) {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        self.shots[at].war = 0;
        self.shot_goals_end(shot.source.owner, shot.war);
        assert_eq!(self.shots[at].war, 0, "nothing left to end");
    }

    /// Shot `at` is given a ground goal in place of its target's ([`World::shot_goal_replaced`]).
    pub(crate) fn shot_grounded(&mut self, at: usize) {
        self.shot_goal_replaced(at);
        self.shots[at].target = GROUND;
        assert_eq!(self.shots[at].target, GROUND, "no unit is aimed at");
    }

    /// Shot `at`'s launch goal retargeted in place to unit `transport`
    /// (`EEUGAttackUnit::SetTarget_0060b544`, a target carried off): its end now tests the
    /// transport's family.
    pub(crate) fn shot_retargeted(&mut self, at: usize, transport: u32) {
        assert!(at < self.shot_count, "a live shot");
        let counts = self.index_of(transport).is_some_and(|t| self.counts_for_war(t));
        self.shots[at].kept.goal_tile = self.goal_tile_of(transport);
        let war = self.shots[at].war & !WAR_LAUNCHED;
        self.shots[at].war = war | if counts { WAR_LAUNCHED } else { 0 };
        assert!(self.shots[at].war & WAR_CROSSED == war & WAR_CROSSED, "the other goal kept");
    }

    /// UnitNotOnMap (2022) for shot `shot`: only an attack goal's hook answers it
    /// (`EEUGAttackUnit::EvaluateCondition` 0060b5cb case 0x7e6, the base evaluator 0061b677
    /// asking the goal first and having no case of its own): the goal's target stands off the
    /// map (its tile x −10000, the port's held). A ground shot's goal answers false. Returns the
    /// target's slot: no ground goal is pushed, so Dying (6000) fires at the attack goal still
    /// at the head, `GetAimPoint_00633413` answers its target wherever it is, and
    /// `UnitApplyHitAndSplash_0061de61` hits it aboard its transport, for full damage.
    pub(crate) fn target_off_map(&self, shot: &Shot) -> Option<u32> {
        let target = self.index_of(shot.target).filter(|_| shot.target != GROUND);
        let off = target.filter(|t| self.units[crate::map::index(*t)].held);
        assert!(off.is_none() || shot.target != GROUND, "a unit target");
        assert!(off.is_none_or(|t| t < self.unit_count), "a unit of the table");
        off
    }

    /// The attack goals in `war` (a [`Shot::war`]) of a projectile of `owner` end now, another
    /// goal in their place; one's last end with it (`World::projectile_goals_queued`).
    fn shot_goals_end(&mut self, owner: u8, war: u8) {
        assert!(war <= WAR_LAUNCHED | WAR_CROSSED, "two goals at most");
        self.war_goal_ended(owner, war & WAR_LAUNCHED != 0);
        self.war_goal_ended(owner, war & WAR_CROSSED != 0);
    }

    /// The launch speed, the projectile's weight and whether the arc is the high one, for a
    /// ballistic projectile from `attacker`; `None` for a direct weapon.
    pub(crate) fn throw(&self, attacker: &Unit) -> Option<(f32, f32, bool)> {
        let class = self.class_of(attacker);
        let projectile = usize::try_from(class.projectile).ok().filter(|p| *p > 0)?;
        assert!(attacker.alive);
        let shell = self.rules.classes.get(projectile)?;
        let gravity = shell.acceleration;
        // A range of 0 gives no speed (`SetRange` 0062814d), and nothing in range either.
        if class.range <= 0.0 || gravity <= 0.0 {
            return None;
        }
        let speed = class_launch_speed(shell, class.range);
        if speed <= 0.0 {
            return None; // A bomb class without a speed; none ships [port].
        }
        // The high arc for a class that ignores the line of fire, or a high shooter's high attack
        // (`SolveProjectileTrajectory_0062cbb3`: high mode and animation 8).
        let swing = attacker.animation == crate::animation::IDLE_ALTERNATE;
        let high = attacker.high && class.shoots_high && swing;
        assert!(speed > 0.0, "a real arc");
        Some((speed, gravity, class.ignores_line_of_fire || high))
    }

    /// Shot `at`'s turn in the tick, as the original's projectile updates among the units: it
    /// lands when due; before that, a shot at a unit checks its target (below). A landed shot
    /// is marked (its stamp cleared) and leaves the list in [`World::clear_landed`].
    pub(crate) fn shot_turn(&mut self, at: usize) {
        assert!(at < self.shot_count, "a shot in flight");
        assert!(self.shots[at].activation != 0, "a shot not yet landed");
        if self.shots[at].missile.is_some() {
            self.missile_turn(at);
            return;
        }
        if self.shots[at].ballistic.is_some() {
            self.ballistic_turn(at);
            return;
        }
        if self.shots[at].target != GROUND {
            self.recheck_target(at);
        }
        let shot = self.shots[at];
        if shot.activation == 0 || shot.due > self.tick() {
            return;
        }
        self.shots[at].activation = 0;
        // A shot with neither flight: `launch` gives every shot a missile's or a ballistic
        // flight, which land by their own turns, so none reaches here in play; this landing at
        // the due tick stands in for a flight **[port]**. A target off the map with no
        // container (lifted out by a calamity) is not hit there and the shot falls where it was
        // aimed. A frozen one (`+0x33b`) is hit, and its `TakeDamage` (006172bc) takes nothing
        // (`World::harm`).
        let target = self.index_of(shot.target).filter(|t| {
            let unit = &self.units[crate::map::index(*t)];
            unit.standing() && !unit.held
        });
        let place = match target {
            Some(target) => {
                let unit = self.units[crate::map::index(target)];
                self.land(shot.source, Some(target), (unit.x, unit.y), false);
                (unit.x, unit.y)
            }
            None => {
                self.land(shot.source, None, shot.point, false);
                shot.point
            }
        };
        self.leave_remains(at, place, shot.activation);
    }

    /// UnitTargetNoLongerValid for shot `at` aimed at a unit (`EEUCProjectile::EvaluateCondition`
    /// 00607f80, 0x36b3): a target aboard a transport passes the shot to the transport
    /// (SelectNewTarget's `SetTarget` on the container, `u+0x1d8`); a dead one makes a
    /// projectile's shot a ground shot at its aim point (00607b11 pushes an attack-ground goal
    /// on the dead unit's tile, but the arc was solved at launch, so it lands where it was
    /// aimed).
    fn recheck_target(&mut self, at: usize) {
        let shot = self.shots[at];
        // Asked of every shot in flight each tick: only the target's three fields are read.
        let Some((alive, held, ferry)) =
            self.unit(shot.target).map(|t| (t.standing(), t.held, t.ferry))
        else {
            self.shot_grounded(at);
            return;
        };
        if alive {
            if let (true, crate::transport::Ferry::Carried { transport }) = (held, ferry) {
                self.shots[at].target = transport;
                self.shot_retargeted(at, transport);
            }
            return;
        }
        self.shot_grounded(at);
        assert_eq!(self.shots[at].target, GROUND, "a dead target leaves only the ground");
        assert!(shot.missile.is_none(), "missiles ask in their own turn");
    }

    /// A projectile's impact (Dying's entry, 6000, firing through `UnitFireWeaponOnce_0061e11c`
    /// with the projectile as attacker): `target` hit, then the splash around `center`.
    pub(crate) fn shot_lands(&mut self, source: Source, target: Option<u32>, center: (f32, f32)) {
        assert!(center.0.is_finite() && center.1.is_finite(), "a point on the map");
        assert!(target.is_none_or(|t| t < self.unit_count), "a unit of the table");
        self.land(source, target, center, false);
    }

    /// After the units' turns: the shots that landed leave, the rest keep launch order.
    pub(crate) fn clear_landed(&mut self) {
        let now = self.tick();
        let mut kept = 0usize;
        assert!(self.shot_count <= SHOTS_MAX);
        for at in 0..self.shot_count {
            let shot = self.shots[at];
            if shot.activation != 0 {
                self.shots[kept] = shot;
                kept += 1;
            } else {
                // Deleted at the tick's end, its goals with it (`crate::war`), and it leaves
                // the world's list then (`crate::unit_list`).
                self.projectile_goals_queued(shot.source.owner, shot.war);
                self.projectile_gone(shot.id, shot.list_place);
                self.shot_leaves(&shot);
            }
        }
        assert!(kept <= self.shot_count);
        self.shot_count = kept;
        assert!(self.shots[..kept].iter().all(|s| s.due > now || s.activation > self.joined));
    }

    /// The splash of one hit around `center`, then (0061de61, 0061dec5 before 0061df0d) the hit
    /// on `target_index`, if any: those beside the target are struck, and die, before it, and
    /// nobody its death puts out of it is. A `direct` hit (not a projectile's) counts its kills
    /// on the attacker.
    fn land(
        &mut self,
        source: Source,
        target_index: Option<u32>,
        center: (f32, f32),
        direct: bool,
    ) {
        // Lava on a unit immune to calamities only shows the immunity graphic, and its splash
        // is lost with it (`EEUnitClass_cpp_0061de61`).
        if target_index.is_some_and(|t| self.spared_by_lava(source, t)) {
            return;
        }
        let radius = self.kind(source.owner, source.class).area_effect;
        if radius > 0.0 {
            self.splash(source, target_index, center, (radius, direct));
        }
        // A target dead before, or that the splash's deaths took with them, has no hit points
        // left to lose (`TakeDamage` 006172bc returns at once), but a weapon that does anything
        // to its kind still counts it for a direct hit (0061e0b7: its hit points are below 1).
        let dead = target_index.filter(|t| !self.blow_reaches(*t));
        if let Some(dead) = dead.filter(|t| self.damage_from(source, *t) > 0) {
            self.count_kill(source.id, dead, direct);
        }
        if let Some(target_index) = target_index.filter(|_| dead.is_none()) {
            if let Some(damage) = self.blow_from(source, target_index, direct) {
                self.wound_from(target_index, damage, source, direct);
                self.count_kill(source.id, target_index, direct);
                if damage > 0 {
                    self.spoil_carcass(source, target_index, round_ties_even);
                }
            }
        }
        assert!(radius >= 0.0 || radius.is_nan());
    }

    /// Every targetable unit ([`crate::struck::targetable`]) within `radius` of `center`, but the
    /// target, in the order the original walks the tiles round it ([`World::blast_place`]):
    /// other players' in full, the attacker's own only by its class's friendly splash factor.
    fn splash(
        &mut self,
        source: Source,
        target: Option<u32>,
        center: (f32, f32),
        (radius, direct): (f32, bool),
    ) {
        assert!(center.0.is_finite() && center.1.is_finite());
        let share = self.kind(source.owner, source.class).friendly_splash;
        // The walk is over the tiles' own lists, so a wound that kills, and moves units (a
        // garrison put out), changes what is still ahead of it: the list is then made again
        // past the place reached, and nobody is struck twice.
        let mut found = [0u32; BLAST_MAX];
        let mut struck = [crate::contacts::END; BLAST_MAX];
        let mut struck_count = 0usize;
        let mut count = self.blast_list(center, radius, None, &mut found);
        let (mut at, mut moves) = (0usize, self.lookups.cell_changes);
        let mut previous = None;
        for _ in 0..self.unit_count.saturating_mul(2) {
            if self.lookups.cell_changes != moves {
                count = self.blast_list(center, radius, previous, &mut found);
                (at, moves) = (0, self.lookups.cell_changes);
            }
            let Some(index) = found[..count].get(at).copied() else { break };
            at += 1;
            previous = self.blast_place(center, radius, index);
            if struck[..struck_count].contains(&index) {
                continue;
            }
            let unit = self.units[crate::map::index(index)];
            let own = unit.owner == source.owner;
            if Some(index) == target || unit.deleted || unit.held || unit.frozen {
                continue;
            }
            // Nothing spares the launcher itself: its own share reaches it too.
            if own && share <= 0.0 {
                continue;
            }
            // The objects never a target are passed over (`IsTargetableClass_00631a09`, at
            // 0061dc24): a volcano is not hurt by its own lava.
            let class = self.class_of(&unit);
            let targetable = crate::struck::targetable(class.unit_class, unit.class);
            if !targetable || class.combat_type.is_none() {
                continue;
            }
            crate::room::push("units struck by a blast", &mut struck, &mut struck_count, index);
            if self.spared_by_lava(source, index) {
                continue;
            }
            // A body still on its tile's list takes nothing (`TakeDamage` 006172bc), but a
            // direct weapon's blast counts it as one more felled (0061dae6 tests the hit points
            // after the call alone).
            if !self.blow_reaches(index) {
                if direct && self.damage_from(source, index) > 0 {
                    self.count_kill(source.id, index, direct);
                }
                continue;
            }
            let damage = if own {
                self.own_splash_from(source, index, share)
            } else {
                self.damage_from(source, index)
            };
            // A weapon that does nothing to its kind never reaches `TakeDamage` (0061dcf6): no
            // hook is called and no scan countdown cleared.
            if damage == 0 {
                continue;
            }
            self.wound_from(index, damage, source, direct);
            self.count_kill(source.id, index, direct);
            self.spoil_carcass(source, index, ceiling);
        }
        assert!(radius > 0.0);
        assert!(at <= count, "only units there were at the blast");
        assert!(share >= 0.0, "a share is never negative");
    }

    /// Where the blast's walk (0061dae6, 0061db41 on) meets unit `index`: the tiles from the
    /// blast's less `ceil(radius)` to it plus as much, x outer and y inner, each tile's list
    /// newest first (`crate::contacts`). The first tile that lists the unit, then its place on
    /// the list; `None` for a unit on none of them.
    fn blast_place(&self, center: (f32, f32), radius: f32, index: u32) -> Option<(i32, u32)> {
        let hot = &self.hot[crate::map::index(index)];
        let listed = self.units[crate::map::index(index)].listed;
        if hot.tile == crate::contacts::END || listed == 0 {
            return None;
        }
        // No blast reaches across a map: the widest is a few tiles.
        #[allow(clippy::cast_possible_wrap, reason = "back from the original's unsigned tiles")]
        let floor = |at: f32| crate::flight::floor_tile(at) as i32;
        let reach = -floor(-radius.clamp(0.0, 1024.0));
        let low = (floor(center.0) - reach, floor(center.1) - reach);
        let side = 2 * reach + 1;
        assert!((1..=2049).contains(&side), "a bounded square");
        let anchor = (
            i32::try_from(hot.tile % 512).expect("a tile") - low.0,
            i32::try_from(hot.tile / 512).expect("a tile") - low.1,
        );
        let last = i32::from(hot.footprint) - 1;
        let meets = |from: i32| from < side && from + last >= 0;
        let first = anchor.0.max(0) * side + anchor.1.max(0);
        (meets(anchor.0) && meets(anchor.1)).then_some((first, u32::MAX - listed))
    }

    /// The units whose centres lie in a blast and whose place in its walk
    /// ([`World::blast_place`]) comes after `after`, in that order, written to `found`; returns
    /// how many. The game stops when they are more than `found` holds.
    fn blast_list(
        &self,
        center: (f32, f32),
        radius: f32,
        after: Option<(i32, u32)>,
        found: &mut [u32; BLAST_MAX],
    ) -> usize {
        assert!(radius > 0.0, "a blast");
        let keep = |at: u32, hot: &crate::lookup::Hot| {
            in_blast((hot.x, hot.y), center, radius)
                && self.blast_place(center, radius, at).is_some_and(|p| after.is_none_or(|a| p > a))
        };
        let blast = crate::lookup::around(center, radius);
        let near = if radius.is_finite() { self.near((blast, blast), found, keep) } else { None };
        let count = near.unwrap_or_else(|| {
            let mut count = 0usize;
            for at in 0..self.unit_count {
                if keep(at, &self.hot[crate::map::index(at)]) {
                    crate::room::push("units in a blast", found, &mut count, at);
                }
            }
            count
        });
        found[..count].sort_unstable_by_key(|at| self.blast_place(center, radius, *at));
        assert!(count <= found.len(), "the buffer bounds the blast");
        count
    }

    /// Whether `source` throws the volcano's lava (`dbobjects` 367) and unit `index` stands in
    /// an area that makes it immune to calamities: the lava then spares it
    /// (`EEComplexUnit::FindAreaEffectOfKind_005ec289(3)` in `EEUnitClass_cpp_0061de61` and
    /// `0061dae6`).
    fn spared_by_lava(&self, source: Source, index: u32) -> bool {
        let lava = self.kind(source.owner, source.class).projectile == crate::calamity::LAVA_OBJECT;
        let unit = self.units[crate::map::index(index)];
        let spared = lava && unit.shielded & crate::areas::CALAMITY_IMMUNE != 0;
        assert!(!spared || lava, "only lava spares the immune");
        assert!(index < self.unit_count, "a unit of the world");
        spared
    }

    /// Whether a blow on unit `index` hurts anything: a living unit, or a dead one after a
    /// living head in its chain. `TakeDamage` (006172bc) hands a chained unit's damage to the
    /// unit before it (`+0x1cc`) before it looks at its hit points, and a part that dies alone
    /// stays in its chain until its body is deleted: a shell in the air when its owner deletes
    /// a runway piece lands on the falling piece and hurts the airport (deathmatch 1160,
    /// branches 7 and 8 at tick 11,000).
    fn blow_reaches(&self, index: u32) -> bool {
        assert!(index < self.unit_count, "a unit of the table");
        let alive = |at: u32| self.units[crate::map::index(at)].alive;
        alive(index) || alive(self.chain_head(index))
    }

    /// The direct hit of `source` on unit `index` (`UnitApplyHitAndSplash_0061de61`): `None`
    /// when its weapon does nothing to that kind (the factor at or below 0, 0061dfae), so
    /// `TakeDamage` is never called. A friend (its own player's, or one its player is not at war
    /// with) takes 0 all the same, through `TakeDamage`, unless the attacker's body is in a herd
    /// (`+0x200`, 0061e06b), when it takes a tenth rounded up: a projectile's never is, and a
    /// blow `by_hand` asks the unit's.
    fn blow_from(&self, source: Source, index: u32, by_hand: bool) -> Option<u32> {
        let hit = self.damage_from(source, index);
        if hit == 0 {
            return None;
        }
        let owner = self.units[crate::map::index(index)].owner;
        if self.at_war(source.owner, owner) {
            return Some(hit);
        }
        let herded = by_hand && self.herd_of(source.id).is_some();
        let dealt = if herded { crate::combat::friendly(hit) } else { 0 };
        assert!(dealt <= hit, "never more than an enemy takes");
        assert!(herded || dealt == 0, "friends are spared");
        Some(dealt)
    }

    /// A soldier spoils the animal it fells (0061e0c3 to 0061e10e, a splash's 0061ddce to
    /// 0061de20): a land unit (unit class 5) holding food (`+0x38` 2) that `source`'s blow
    /// brought to 0 hit points keeps a quarter of it (`+0x40` times `DAT_00825450`, stored),
    /// `round`ed, unless the class that struck is a citizen's (6).
    fn spoil_carcass(&mut self, source: Source, index: u32, round: fn(f32) -> i32) {
        let citizen = self.kind(source.owner, source.class).unit_class == CITIZEN_CLASS;
        let felled = self.units[crate::map::index(index)];
        let class = self.class_of(&felled);
        let game = class.unit_class == GAME_CLASS && self.resource_type_of(&felled) == FOOD;
        if citizen || felled.hit_points > 0 || !game {
            return;
        }
        let left = (X87::load_double(f64::from(felled.amount)) * CARCASS_SHARE).store();
        let kept = u32::try_from(round(left)).expect("a share of an amount");
        self.units[crate::map::index(index)].amount = kept;
        assert!(kept <= felled.amount, "a share of what it held");
        assert!(!felled.alive, "only a felled animal is spoiled");
    }

    /// The damage `source` does to an enemy unit `index` (`notes/combat.md` 1.4), 0 when its
    /// weapon does nothing to that kind; a splash does the same to an ally.
    fn damage_from(&self, source: Source, index: u32) -> u32 {
        let defender = self.units[crate::map::index(index)];
        assert!(!(defender.alive && defender.deleted), "a unit of the world, or what was one");
        if !self.damageable(defender.class) {
            return 0;
        }
        let (attacker_class, defender_class) =
            (self.kind(source.owner, source.class), self.class_of(&defender));
        let elevation = self.source_elevation(source, &defender);
        let damage = self.rules.combat.damage(
            attacker_class,
            defender_class,
            elevation,
            self.handicap(source.owner, defender.owner),
            Stance::Enemy,
        );
        assert!(elevation.is_finite(), "a factor");
        assert!(damage == 0 || attacker_class.combat_type.is_some(), "a weapon");
        damage
    }

    /// The splash `source` does to unit `index` of its own player: `share` of the hit.
    fn own_splash_from(&self, source: Source, index: u32, share: f32) -> u32 {
        let defender = self.units[crate::map::index(index)];
        assert_eq!(defender.owner, source.owner, "only the attacker's own");
        if !self.damageable(defender.class) {
            return 0;
        }
        let (attacker_class, defender_class) =
            (self.kind(source.owner, source.class), self.class_of(&defender));
        let elevation = self.source_elevation(source, &defender);
        let damage = self.rules.combat.own_splash(attacker_class, defender_class, elevation, share);
        assert!(damage == 0 || share > 0.0, "a share deals it");
        damage
    }

    /// The elevation factor of `source`'s blow on `defender`, from where it was fired.
    fn source_elevation(&self, source: Source, defender: &Unit) -> f32 {
        let attacker = Unit {
            x: source.x,
            y: source.y,
            z: source.z,
            owner: source.owner,
            class: source.class,
            ..Unit::default()
        };
        let (attacker_class, defender_class) =
            (self.kind(source.owner, source.class), self.class_of(defender));
        let elevation = self.elevation(&attacker, defender, attacker_class, defender_class);
        assert!(elevation.is_finite() && elevation >= 0.0, "a factor");
        elevation
    }

    /// After a direct hit on unit `index`: below one hit point, the attacker's kill counter
    /// (`u+0x332`) counts one more, wrapping as the original's 16 bits do.
    fn count_kill(&mut self, attacker: u32, index: u32, direct: bool) {
        let fallen = self.units[crate::map::index(index)].hit_points < 1;
        if !direct || !fallen {
            return;
        }
        let Some(at) = self.index_of(attacker) else { return };
        let unit = &mut self.units[crate::map::index(at)];
        unit.kills = unit.kills.wrapping_add(1);
        assert_eq!(unit.id, attacker, "the attacker's counter");
        assert!(fallen && direct, "a direct hit that felled");
    }

    /// Takes `damage` from unit `index`: dead at zero, else told who hit it.
    pub(crate) fn wound(&mut self, index: u32, damage: u32, attacker: u32) {
        self.wound_by(index, damage, attacker, None);
    }

    /// [`World::wound`] with `TakeDamage`'s attacking player (its third argument, 006172bc)
    /// named by the caller: the owner's hit hook and the kill statistic take it, where `None`
    /// takes the attacker's own player. A gather strike names player 0 (00611801).
    pub(crate) fn wound_by(&mut self, index: u32, damage: u32, attacker: u32, by: Option<u8>) {
        self.wound_with(index, damage, Blow { attacker, by, blamed: true, struck: Struck::Itself });
    }

    /// [`World::wound`] by a shot of `source`. A projectile's blow is its launcher's (`+0x1e0`),
    /// but an explosion object ([`World::explode`]) is given none, so `TakeDamage` (006172bc)
    /// asks `IsTargetableClass_00631a09` of the explosion's own class, a projectile's, and
    /// nobody is blamed: the victim only looks round at its next chance. In siege battle 260 a
    /// catapult beside a rider that blew up stood on; the port sent it after the body. The player
    /// that struck is the projectile's own, whatever became of its launcher: one rebuilt while
    /// its shot flew still has the kill counted (rich 962).
    /// A `direct` hit is the attacker's own, with no projectile.
    fn wound_from(&mut self, index: u32, damage: u32, source: Source, direct: bool) {
        let kind = self.kind(source.owner, source.class).unit_class;
        let blamed = crate::struck::targetable(kind, source.class);
        let Source { id: attacker, owner, rebuilt_at, .. } = source;
        let struck = if direct { Struck::Itself } else { Struck::Shot { rebuilt_at } };
        self.wound_with(index, damage, Blow { attacker, by: Some(owner), blamed, struck });
    }

    /// [`World::wound_by`] with the whole blow named.
    fn wound_with(&mut self, index: u32, damage: u32, blow: Blow) {
        // A chained unit's damage goes to the unit before it, and so to its chain's head (a
        // gate's middle part): `TakeDamage` forwards first of all (006172bc, `crate::chains`).
        let index = self.chain_head(index);
        let hit = &self.units[crate::map::index(index)];
        if !hit.alive || hit.spent() {
            return;
        }
        let morale = self.morale_received(&self.units[crate::map::index(index)]);
        let hit = &self.units[crate::map::index(index)];
        assert!(hit.alive);
        let arrived = damage;
        // Morale takes a tenth of the damage away per point (EEAEMorale::ModifyEventValue).
        let damage = crate::areas::under_morale(damage, morale);
        let damage = under_calamities(damage, (hit.heartened, hit.shaken));
        assert!(hit.heartened > 0 || hit.shaken > 0 || damage <= arrived, "no counter, no change");
        self.harm_by(index, damage, blow);
    }

    /// The explosion object a unit of an exploding class leaves as it dies (`FUN_006238f3`,
    /// from `EEComplexUnit::Kill` 005ed43f): a projectile of the class's explosion class
    /// (`class+0x408`), its owner the dying unit's, made where the unit stood with an
    /// attack-ground goal on that very point. It enters Advance (10003) and joins the active
    /// list at the next tick's start. It flies as any thrown projectile
    /// (`EEUCProjectile::UpdateUnit` 0060811b, `World::ballistic_turn`) from that point, but
    /// nothing solves its arc (its class's `InitializeFlight`, slot 42, is not called, so its
    /// yaw and angle stay 0) and its speed is 0: `EEPMProjectile::UpdateMovement` (00550695)
    /// takes the launch speed of its launcher's stats (`+0x1c0`, set to its own class) and of
    /// its own class (`stats+0xc0`, which `SetRange` sets only for a class with a projectile;
    /// the Mech Fury's bomb, object 662, has none). But its first turn's script comes before its
    /// first move and finds it where `CreateUnitAtTile` (0061ed60) made it, the centre of the
    /// dying unit's tile on the ground, so it lands there at once (`HasHitGround` 006078f9: the
    /// bomb class, 11, skips the first second's wait). Its blast (`area_effect`, 2 tiles for the bomb,
    /// attack 1000) hurts every other player's unit in reach, the dead unit's own only by the
    /// bomb's friendly share. Every kill but a replacement's leaves one ([`crate::units::Killed`]),
    /// a disbanded unit's and a drowned passenger's too. `dying` is the unit as it was before
    /// its kill. A height at or below the ground's zero is raised to 0.3 (`0x3e99999a`).
    pub(crate) fn explode(&mut self, index: u32, dying: &Unit) {
        assert!(!self.units[crate::map::index(index)].alive, "the dying explode");
        assert_eq!(self.units[crate::map::index(index)].id, dying.id, "as it was before its kill");
        // A unit aboard another explodes at its holder's point (`u+0x1d8`'s transformation,
        // 006238f3); one held off the map by anything else has no place on it **[port]**.
        let holder = match dying.ferry {
            crate::transport::Ferry::Carried { transport } => self.unit(transport).copied(),
            _ => None,
        };
        let place = if dying.held { holder.as_ref() } else { Some(dying) };
        let Some((x, y, z)) = place.map(|u| (u.x, u.y, u.z)) else { return };
        let explosion = self.class_of(dying).explosion;
        let present = self.rules.classes.get(usize::from(explosion)).is_some_and(|c| c.present);
        if explosion == 0 || !present {
            return;
        }
        crate::room::place("shots in flight", self.shot_count, SHOTS_MAX);
        let z = if z > 0.0 { z } else { 0.3 };
        // Made through the explosion class's slot 12, with the factory's draws.
        let bob_phase = self.projectile_made(dying.owner, explosion).1;
        let (id, owner) = (dying.id, dying.owner);
        let source =
            Source { id, owner, class: explosion, x, y, z, rebuilt_at: None, gone_high: false };
        let launched = self.tick();
        let activation = self.defer_shot(dying.owner);
        let (due, point) = (launched + FLIGHT_TICKS_MAX.unsigned_abs(), (x, y));
        // Made at the centre of the unit's tile on the ground; only its launch point is the
        // unit's own place.
        let body = holder.as_ref().filter(|_| dying.held).unwrap_or(dying);
        let (corner_x, corner_y) = body.corner(self.class_of(body).tile_size.clamp(1, 16));
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let made = self.projectile_origin((corner_x as f32, corner_y as f32));
        let still = crate::ballistic::Ballistic {
            launch: [x, y, z],
            yaw: 0.0,
            angle: 0.0,
            speed: 0.0,
            // `CreateUnitAtTile`'s facing, half a turn, at the place it makes the unit.
            rows: crate::models::oriented(crate::scalar::PI, 0.0, 0.0, made),
            previous: made,
            elapsed_milliseconds: 0,
            selecting: false,
        };
        let (missile, ballistic) = (None, Some(still));
        let (id, projectile) = (self.take_id(dying.owner), explosion);
        let target = GROUND;
        let shot = Shot {
            id,
            projectile,
            source,
            target,
            due,
            launched,
            point,
            activation,
            missile,
            ballistic,
            war: 0,
            list_place: 0,
            made_graphic: 0,
            kept: Kept { bob_phase, ..Kept::default() },
        };
        let list_place = self.list_projectile(self.shot_tile(&shot), None);
        self.shots[self.shot_count] = Shot { list_place, ..shot };
        self.shot_count += 1;
        // Its class's effect 2 plays at once, for the view (`crate::strikes`).
        self.strikes.push_blast(explosion, [x, y, z]);
        assert!(self.shot_count <= SHOTS_MAX, "a bounded sky");
        assert!(x.is_finite() && y.is_finite(), "where the unit fell");
        assert!(z > 0.0, "above the ground's zero");
    }

    /// `damage` to the unit at `index` with no morale (a calamity's damage kind 2 skips it,
    /// `notes/calamities.md` 6), killing it at 0 hit points.
    pub(crate) fn harm(&mut self, index: u32, damage: u32, attacker: u32) {
        self.harm_by(
            index,
            damage,
            Blow { attacker, by: None, blamed: true, struck: Struck::Itself },
        );
    }

    /// [`World::harm`] with the attacking player named (see [`World::wound_by`]).
    fn harm_by(&mut self, index: u32, damage: u32, blow: Blow) {
        let Blow { attacker, by, blamed, struck } = blow;
        // The owner's hook on every hit, the lethal one too, before the hit points fall (slot
        // 33, 006173xx): a computer player's notes it (`crate::computer::Hit`).
        let index = self.chain_head(index);
        // One that stands with no hit points takes nothing and tells nobody (006172bc returns
        // below 1), so nothing destroys it.
        let hit = &self.units[crate::map::index(index)];
        if !hit.alive || hit.spent() {
            return;
        }
        // A unit a scenario holds (`+0x33b`) is invulnerable: `TakeDamage` only shows the hit
        // (`CreateEffect_004fae07` with the class's `+0x398` or `+0x39c`, a picture) and takes
        // nothing, the owner's hook not called either (006172bc). So is every unit while a
        // cinematic plays (`DAT_00918ea0`): nobody is hurt in a campaign's movies.
        if self.units[crate::map::index(index)].frozen || self.cinematic {
            return;
        }
        // Who struck it is remembered and an idle unit turns on it before anything the blow does,
        // a lethal one's victim too (00617380 to 00617431).
        if blamed {
            self.attacked(index, attacker);
        }
        // A land transport or a Fortress the blow takes to a tenth lets its passengers out,
        // before the hook (slot 35, `crate::unload_all`).
        self.shed_at_tenth(index, damage);
        self.note_hit(index, (attacker, by), damage);
        // Then the owner's attack event, which sees the attacker (`crate::player_events`).
        self.raise_attack_event(index, attacker, struck);
        let hit = &mut self.units[crate::map::index(index)];
        assert!(hit.alive && !hit.frozen, "a unit that takes damage");
        let before = hit.hit_points;
        hit.hit_points = hit.hit_points.saturating_sub(damage);
        assert!(hit.hit_points <= before, "a hit never heals");
        let simple =
            matches!(self.class_of(&self.units[crate::map::index(index)]).unit_class, 0 | 1);
        if self.units[crate::map::index(index)].hit_points == 0 && simple {
            // An object of unit class 0 or 1 (a tree) only loses its hit points: no `Kill`, no
            // death counted (006172bc, 00617598..006175a8; [`World::fell`]).
            self.fell(index);
        } else if self.units[crate::map::index(index)].hit_points == 0 {
            self.kill(index);
            self.count_death(index, attacker, by);
        } else {
            // Damage leaving a bomber 1 hit point grounds it (`crate::ammunition`).
            self.damaged_to(index, self.units[crate::map::index(index)].hit_points);
            // Whoever struck it, the blow clears a complex unit's target-scan countdown
            // (`+0x2ac`, 006176c6): it looks for an enemy at its next chance, not in up to the
            // two seconds its class waits between looks.
            let struck = self.units[crate::map::index(index)];
            if crate::units::is_complex(self.class_of(&struck), struck.class) {
                self.units[crate::map::index(index)].scan_milliseconds = 0;
            }
        }
        assert!(
            self.units[crate::map::index(index)].alive
                == (self.units[crate::map::index(index)].hit_points > 0)
        );
    }
}

/// A blow as `TakeDamage` (006172bc) is given it.
#[derive(Clone, Copy, Debug)]
struct Blow {
    /// The unit that struck, or whose shot did.
    attacker: u32,
    /// The attacking player where the caller names one ([`World::wound_by`]).
    by: Option<u8>,
    /// Whether the victim may turn on the attacker ([`World::wound_from`]).
    blamed: bool,
    /// What it was struck with, which its event asks ([`World::raise_attack_event`]).
    struck: Struck,
}

/// The source of a blow struck by `attacker` now.
fn source(attacker: &Unit) -> Source {
    assert!(attacker.alive, "the living strike");
    let source = Source {
        id: attacker.id,
        owner: attacker.owner,
        class: attacker.class,
        x: attacker.x,
        y: attacker.y,
        z: attacker.z,
        rebuilt_at: None,
        gone_high: false,
    };
    assert!(source.x.is_finite() && source.y.is_finite(), "from a place on the map");
    source
}

/// Whether a unit at `at` lies within a blast of `radius` around `center`
/// (`ApplySplashDamage_0061dae6`, 61dc0d): the squared distance kept on the stack
/// (`FUN_00406d5e`: the differences, squares and sum unrounded) against `r²` stored (61db25).
fn in_blast(at: (f32, f32), center: (f32, f32), radius: f32) -> bool {
    let (dx, dy) = (X87::load(at.0) - center.0, X87::load(at.1) - center.1);
    let square = (X87::load(radius) * radius).store();
    assert!(square >= 0.0 || square.is_nan(), "a square");
    assert!(dx.double().is_finite() && dy.double().is_finite(), "points on the map");
    dx * dx + dy * dy <= square
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{GROUND, X87, in_blast, launch_angle};
    use crate::command::{Action, Command};
    use crate::world::tests::Fixture;

    /// The blast's reach compares the unrounded squared distance with the stored square of the
    /// radius: it always agrees with the double computation, and for some points on the edge it
    /// disagrees with the `f32` sum the port used before.
    #[test]
    #[allow(clippy::cast_possible_truncation, reason = "the reference rounds as the store does")]
    fn the_blast_reach_keeps_the_sum_unrounded() {
        let (center, radius) = ((10.3f32, 7.7f32), 1.7f32);
        let mut differing = 0u32;
        for step in 0..20_000u16 {
            let angle = f32::from(step) * 0.000_314;
            let (cos, sin) = (crate::scalar::cos(angle), crate::scalar::sin(angle));
            let at = (center.0 + radius * cos, center.1 + radius * sin);
            let dx = f64::from(at.0) - f64::from(center.0);
            let dy = f64::from(at.1) - f64::from(center.1);
            let square = f64::from((f64::from(radius) * f64::from(radius)) as f32);
            let reached = in_blast(at, center, radius);
            assert_eq!(reached, dx * dx + dy * dy <= square, "{at:?}");
            let (fx, fy) = (at.0 - center.0, at.1 - center.1);
            differing += u32::from(reached != (fx * fx + fy * fy <= radius * radius));
        }
        assert!(differing > 0, "the f32 sum shows on the edge");
    }

    /// An archer (the fixture's fighter given range 4, a projectile and a splash radius) shoots
    /// at an enemy with another beside it: no damage lands on the tick it fires, the target is
    /// hit when the flight ends, and the splash hurts its neighbour too.
    #[test]
    fn projectiles_fly_and_splash() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].line_of_sight = 6.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].area_effect = 1.5;
        fixture.classes[3].acceleration = 2.0;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        world.reloaded(archer);
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        let beside = world.spawn(1, 1, 8.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let full = world.unit(target).unwrap().hit_points;
        world
            .submit(Command {
                tick: 0,
                player: 0,
                sequence: 0,
                action: Action::Attack { unit: archer, target },
            })
            .unwrap();
        let mut fired = None;
        for tick in 0..40 {
            world.step();
            if fired.is_none() && world.shot_count > 0 {
                fired = Some(tick);
                assert_eq!(world.unit(target).unwrap().hit_points, full, "nothing landed yet");
            }
        }
        assert!(fired.is_some(), "the archer fired");
        assert!(world.unit(target).unwrap().hit_points < full, "the shot landed");
        assert!(world.unit(beside).unwrap().hit_points < full, "and splashed its neighbour");
    }

    /// An archer's shot at an enemy with a neighbour (`fly`), with the target killed mid-flight
    /// when `kill` and the projectile a missile (kind 12, top speed 1, turning 10 radians a
    /// second) when `missile`: each tick's checksum, shot count, the neighbours' hit points and
    /// the target's.
    fn fly(kill: bool, missile: bool) -> std::vec::Vec<(u64, usize, u32, u32)> {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].area_effect = 1.5;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[3].unit_class = if missile { 12 } else { 9 };
        fixture.classes[3].maximum_velocity = 1.0;
        fixture.classes[3].maximum_angular_velocity = 10.0;
        // One shot only: the archer does not reload within the test.
        fixture.classes[1].reload_milliseconds = 500_000;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        // Beside the target, and beside the flight's middle.
        let beside = world.spawn(1, 1, 7.5, 7.5, None).unwrap();
        let middle = world.spawn(1, 1, 5.5, 7.0, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        let (ticks, killed) = if missile { (80, 15) } else { (60, 8) };
        let mut trace = std::vec::Vec::new();
        for tick in 0..ticks {
            if kill && tick == killed {
                world.harm(t, 1000, archer);
            }
            world.step();
            let hurt = |id: u32| world.unit(id).unwrap().hit_points;
            let neighbours = hurt(beside) + 1000 * hurt(middle);
            trace.push((world.checksum(), world.shots().len(), neighbours, hurt(target)));
        }
        trace
    }

    /// A shot whose target dies in flight still lands: the projectile becomes a ground shot
    /// that falls on along its arc, a little past the target's aim point, and splashes the
    /// neighbour there; a missile impacts at once where it flies, splashing the unit under the
    /// flight's middle instead. Each runs the same twice.
    #[test]
    fn shots_land_when_their_target_dies() {
        let full = 50 + 1000 * 50;
        let (alive, dead) = (fly(false, false), fly(true, false));
        assert_eq!(alive.last().unwrap().2, 50 - 10 + 1000 * 50, "the live target's splash");
        let struck = alive.iter().position(|step| step.1 == 0).unwrap();
        assert!((20..30).contains(&struck), "3 tiles at about 2.6 a second: {struck}");
        assert_eq!(alive[struck].3, 40, "the target is struck");
        let landed = dead.iter().position(|step| step.1 == 0).unwrap();
        assert!((struck..struck + 6).contains(&landed), "on into the ground: {struck} {landed}");
        assert_eq!(dead[landed].2, 40 + 1000 * 50, "the neighbour splashed at the aim point");
        assert_eq!(dead, fly(true, false), "one flight, one trace");
        let missile = fly(true, true);
        let impact = missile.iter().position(|step| step.1 == 0).unwrap();
        assert_eq!(impact, 15, "a missile impacts at once, on the tick its target dies");
        assert_eq!(missile[impact].2, 50 + 1000 * 40, "under the flight's middle");
        assert_eq!(missile.last().unwrap().2, missile[impact].2, "nothing lands later");
        assert_ne!(missile[impact].2, full, "something was hit");
        assert_eq!(missile, fly(true, true), "one flight, one trace");
        // Alive, the missile flies on until it strikes its target, 3 tiles away; coming within
        // 1.5 tiles of it lands nothing (`EEUCMissile::HasHitGround` 00605c01).
        let reached = fly(false, true);
        let hit = reached.iter().position(|step| step.1 == 0).unwrap();
        assert!((45..70).contains(&hit), "3 tiles at about a tile a second: {hit}");
        assert_eq!(reached[hit].3, 40, "the target is hit");
        assert_eq!(reached[hit - 1].3, 50, "not before");
    }

    /// The kill counter (`u+0x332`): a direct blow that fells a unit counts one on the
    /// attacker, a blow that does not fell counts nothing, and a projectile's kill counts
    /// nothing on its archer. A save keeps the count.
    #[test]
    fn direct_kills_count_on_the_attacker() {
        let archers = || {
            let mut fixture = Fixture::new();
            fixture.classes[2].range = 4.0;
            fixture.classes[2].projectile = 3;
            fixture.classes[2].reload_milliseconds = 500_000;
            fixture.classes[3].acceleration = 2.0;
            fixture
        };
        let (mut fixture, mut other) = (archers(), archers());
        let mut world = fixture.world(7);
        let soldier = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let archer = world.spawn(0, 2, 4.5, 4.5, None).unwrap();
        // The third out of every sight, so that it stands still under the archer's shot.
        let [first, second, third] = [(5.5, 6.5), (5.5, 7.5), (7.5, 3.5)]
            .map(|(x, y)| world.spawn(1, 1, x, y, None).unwrap());
        world.set_war(0, 1, true);
        let index = |world: &crate::world::World<'_>, id: u32| world.index_of(id).unwrap();
        world.strike(index(&world, soldier), index(&world, first));
        assert_eq!(world.unit(soldier).unwrap().kills, 0, "a wound only");
        for target in [first, second] {
            world.harm(index(&world, target), world.unit(target).unwrap().hit_points - 1, archer);
            world.strike(index(&world, soldier), index(&world, target));
        }
        assert_eq!(world.unit(soldier).unwrap().kills, 2, "two felled");
        let at = index(&world, third);
        world.unit_mut(at).hit_points = 1;
        world.strike(index(&world, archer), at);
        for _ in 0..40 {
            world.step();
        }
        assert!(!world.unit(third).unwrap().alive, "the shot felled it");
        assert_eq!(world.unit(archer).unwrap().kills, 0, "counted on the projectile");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.unit(soldier).unwrap().kills, 2, "saved");
        crate::digest::assert_loaded(&loaded, &mut world);
    }

    /// A target carried off in flight is off the map, which the projectile's Advance asks
    /// before UnitTargetNoLongerValid (UnitNotOnMap, the attack goal's hook, 0060b5cb case
    /// 0x7e6): the projectile dies where it is, its goal still on the target, so it strikes the
    /// passenger aboard (`TakeDamage` 006172bc skips only the alert at tile −10000) and not the
    /// transport, and its goal ends with it. A passenger it fells leaves its transport.
    #[test]
    fn a_shot_at_a_target_carried_off_strikes_it_aboard() {
        for hit_points in [50u32, 1] {
            carried_off(hit_points);
        }
    }

    /// A shot whose launcher a tech rebuilt while it flew shows the victim's owner the tile the
    /// old launcher stood on, though the new one has walked on since: the projectile holds the
    /// old, dead unit (006172bc, 006174a6). NeoEE's game powers 963 has it at tick 5,631, where
    /// the port showed the victim's own tile. A save made in between keeps the tile.
    #[test]
    fn a_rebuilt_launchers_shot_shows_where_the_old_one_stood() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[1].projectile = 3;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        assert_eq!(world.shots[0].source.rebuilt_at, None, "its launcher lives");
        world.added.ticking = true;
        world.rebuild_as_new(a, 0, 1);
        world.add_pending_units();
        world.added.ticking = false;
        assert!(world.index_of(archer).is_none(), "the old id names nobody");
        world.unit_mut(a).x = 2.5;
        world.moved(a);
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap();
        for loaded in [false, true] {
            if loaded {
                crate::save::load(&mut world, &bytes[..crate::map::index(length)]).unwrap();
            }
            let source = world.shots[0].source;
            assert_eq!(source.rebuilt_at, Some((4, 6)), "where it stood");
            world.land(source, Some(t), (7.5, 6.5), false);
            let event = world.events(1).all()[0];
            assert_eq!((event.at, event.seen), ((7, 6), (4, 6)), "the old launcher's tile");
            let killed = world.player_state(0).statistics.last(crate::statistics::UNITS_KILLED);
            world.wound_from(t, 1_000_000, source, false);
            assert!(!world.units()[t as usize].alive, "struck down");
            let after = world.player_state(0).statistics.last(crate::statistics::UNITS_KILLED);
            assert_eq!(after, killed + 1, "the shooter's player's");
        }
    }

    /// A shot whose launcher has gone aboard another since shows the holder's tile (006174b5).
    #[test]
    fn a_launcher_aboard_is_seen_at_its_holder() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let carrier = world.spawn(0, 1, 2.5, 3.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        let aboard = world.unit_mut(a);
        aboard.held = true;
        aboard.ferry = crate::transport::Ferry::Carried { transport: carrier };
        let source = super::Source { id: archer, class: 1, ..super::Source::default() };
        world.wound_from(t, 1, source, false);
        assert_eq!(world.events(1).all()[0].seen, (2, 3), "the holder's tile");
    }

    /// [`a_shot_at_a_target_carried_off_strikes_it_aboard`] for a passenger of `hit_points`.
    fn carried_off(hit_points: u32) {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        // Beside its passenger, under the arc's end.
        let carrier = world.spawn(1, 1, 7.6, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        world.step();
        assert_eq!(world.shots().len(), 1, "in flight");
        let aboard = world.unit_mut(t);
        aboard.held = true;
        aboard.hit_points = hit_points;
        aboard.ferry = crate::transport::Ferry::Carried { transport: carrier };
        world.moved(t);
        world.rostered(t);
        world.request_leave(t);
        world.step();
        assert!(world.shots().iter().all(|s| s.source.owner != 0), "it died at once");
        assert_eq!(world.war(0).attack_goals, 0, "its goal ended with it");
        for _ in 0..80 {
            world.step();
        }
        assert_eq!(world.unit(carrier).unwrap().hit_points, 50, "the transport is not hit");
        let left = world.unit(target).map_or(0, |t| t.hit_points);
        assert!(left < hit_points, "its passenger is: {left} of {hit_points}");
        assert_eq!(world.aboard(carrier).0, u32::from(left > 0), "aboard while it lives");
        // Killed there, it takes no more turns: it stays Dying for good (005ed43f).
        let dying = world.unit(target).expect("never deleted");
        assert_eq!(dying.action == crate::death::DYING, left == 0, "its body stays");
    }

    /// A projectile's attack goal counts toward its owner's war while it flies (`crate::war`):
    /// the launch raises the count and puts the owner at war, the deletion at the impact lowers
    /// it again. A shot whose target dies on the way is given a ground goal in the attack goal's
    /// place at its next turn (`PushUnitGoal_005f05bd` with `keep` 0), so the count falls then,
    /// while it still flies.
    #[test]
    fn a_shot_holds_a_war_goal_while_it_flies() {
        for kill in [false, true] {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].acceleration = 2.0;
            fixture.classes[3].rot_milliseconds = 500;
            // A projectile holds no resource, so its remains rot away.
            fixture.classes[3].resource_amount = 0;
            fixture.classes[1].reload_milliseconds = 500_000;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
            world.strike(a, t);
            assert_eq!(world.shots()[0].war, super::WAR_LAUNCHED, "the launch's goal counts");
            assert_eq!((world.war(0).state, world.war(0).attack_goals), (2, 1), "at war");
            if kill {
                world.harm(t, 1000, archer);
            }
            let mut ended = None;
            for tick in 0..400 {
                world.step();
                // The target shoots back: only player 0's projectiles count for player 0.
                let flying = world.shots().iter().any(|s| s.source.owner == 0)
                    || world.remains().iter().any(|r| r.owner == 0);
                let aimed = world.shots().iter().any(|s| s.source.owner == 0 && s.target != GROUND);
                assert_eq!(world.war(0).attack_goals, i32::from(aimed), "tick {tick}");
                assert!(!(kill && aimed), "grounded by its next turn");
                // On its owner's list while it or its remains last, and no longer.
                assert_eq!(world.listed_point_count(0), u32::from(flying), "tick {tick}");
                if !flying && ended.is_none() {
                    ended = Some(tick);
                }
            }
            assert!(ended.is_some(), "the shot and its remains are gone");
            // The target's own shot back puts player 0 at war again (`World::note_hit`), so
            // only the count is asked.
            assert_eq!(world.war(0).attack_goals, 0, "every goal ended");
        }
    }

    /// A projectile that strikes holds its attack goal until the tick's deletions, after the
    /// computer players' turns: one planning in that tick still counts it and is still at war. In
    /// NeoEE's LAN game 422 player 8 planned at 3,045,600 ms, in the tick its only projectile
    /// struck, with a count of 1, and the port's with 0, for a player no longer at war.
    #[test]
    fn a_shot_that_strikes_holds_its_war_goal_through_the_players_turns() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].acceleration = 2.0;
        fixture.classes[1].reload_milliseconds = 500_000;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, t) = (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        let flying = |world: &crate::world::World<'_>| {
            world.shots().iter().any(|s| s.source.owner == 0 && s.activation != 0)
                || world.remains().iter().any(|r| r.owner == 0)
        };
        let mut held = 0;
        for tick in 0..400 {
            let mut last = None;
            world.step_with(&mut |world| {
                last = Some((flying(world), world.war(0).attack_goals, world.war(0).state));
            });
            let (still, goals, state) = last.expect("the players' turns");
            if !still && goals == 1 {
                assert_eq!(state, crate::war::AT_WAR, "tick {tick}");
                assert_eq!(world.war(0).attack_goals, 0, "it ends with the tick");
                held += 1;
            }
        }
        assert_eq!(held, 1, "the tick it went");
    }

    /// A bomb (unit class 11, as "Bomb - WW2") falls at its own maximum velocity whatever the
    /// range; an arrow (class 9) is thrown at the ballistic speed of its acceleration and the
    /// range (0062814d).
    #[test]
    fn bombs_fall_at_their_own_speed() {
        let bomb = crate::classes::Class {
            unit_class: 11,
            maximum_velocity: 1.0,
            acceleration: 1.0,
            ..crate::classes::Class::default()
        };
        assert_eq!(super::class_launch_speed(&bomb, 7.0), 1.0);
        let arrow = crate::classes::Class { unit_class: 9, ..bomb };
        assert_eq!(super::class_launch_speed(&arrow, 7.0), super::launch_speed(1.0, 7.0));
        assert!(super::launch_speed(1.0, 7.0) > 2.0, "thrown faster than the bomb falls");
    }

    /// The launch angle on level ground: near the full range (`v² ≈ g · range`) both roots
    /// meet near a tangent of 1, where the original's arc tangent series gives 0.7238, not
    /// 45°; closer, the low arc is flatter and the high arc steeper; beyond, nothing reaches.
    #[test]
    fn launch_angles_solve_the_arc() {
        let (gravity, range) = (2.0f32, 4.0f32);
        let speed = super::launch_speed(gravity, range);
        assert!((speed - 8f32.sqrt()).abs() < 2.0e-6, "the table cosine of 45° is not quite √½");
        assert!(speed < 8f32.sqrt(), "0.707107² · 2 is above 1");
        let at = |distance: f32, rise: f32, high: bool| {
            launch_angle(gravity, speed, X87::load(distance), X87::load(rise), high)
        };
        let full = at(range * 0.9999, 0.0, false).unwrap();
        assert!((full - 0.7238).abs() < 2.0e-2, "the series near a tangent of 1: {full}");
        let low = at(2.0, 0.0, false).unwrap();
        let high = at(2.0, 0.0, true).unwrap();
        assert!(low < full && high > full, "{low} {high}");
        // sin 2θ = g d / v² = 0.5, so the low arc is 15° and the high one 75°.
        assert!((low - 15f32.to_radians()).abs() < 1.0e-3, "{low}");
        assert!((high - 75f32.to_radians()).abs() < 1.0e-3, "{high}");
        assert_eq!(at(5.0, 0.0, false), None, "out of reach");
        let uphill = at(2.0, 1.0, false).unwrap();
        assert!(uphill > low, "a shot uphill climbs more steeply");
        // Over its own muzzle, `(√0 − 0) / −0` is no number, and `UMArcTan` gives −π/2 for it.
        for (rise, high) in [(0.0, false), (3.0, false), (-3.0, true)] {
            assert_eq!(at(0.0, rise, high), Some(-crate::scalar::HALF_PI), "straight down");
        }
    }

    /// A shot at half its range lands sooner on the low arc than on the high one, which a
    /// class that shoots over obstacles takes.
    #[test]
    fn lobbing_classes_fly_longer() {
        let flight = |lobs: bool| {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].ignores_line_of_fire = lobs;
            fixture.classes[1].reload_milliseconds = 500_000;
            fixture.classes[3].acceleration = 2.0;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
            let target = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let (archer, target) =
                (world.index_of(archer).unwrap(), world.index_of(target).unwrap());
            world.strike(archer, target);
            assert_eq!(world.shot_count, 1, "a shot in flight");
            let id = world.shots()[0].source.id;
            // Until the archer's shot lands (the target's reply is another shot).
            (1..200u32).find(|_| {
                world.step();
                world.shots().iter().all(|shot| shot.source.id != id)
            })
        };
        let (low, high) = (flight(false).unwrap(), flight(true).unwrap());
        // The low arc's level speed is 2·√2·cos 15° ≈ 2.73 tiles a second: 2 tiles take about
        // 15 ticks; the high arc's, 2·√2·cos 75° ≈ 0.73: about 55.
        assert!((13..=17).contains(&low), "{low}");
        assert!((52..=57).contains(&high), "{high}");
    }

    /// A blast meets the units on the tiles round it, x outer and y inner, and on one tile the
    /// newest first (0061dae6), whatever order they were made in; a wide building on the first
    /// of its tiles, and a unit past a place reached only once.
    #[test]
    fn a_blast_walks_its_tiles() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(7);
        let spots = [(7.5, 5.5), (5.5, 6.5), (5.5, 4.5), (5.3, 4.5), (6.5, 5.5), (9.5, 5.5)];
        let [east, north, south, newest, middle, _] = spots.map(|(x, y)| {
            let id = world.spawn(1, 1, x, y, None).unwrap();
            world.index_of(id).unwrap()
        });
        let mut found = [0u32; super::BLAST_MAX];
        let (center, radius) = ((6.5, 5.5), 2.0);
        let count = world.blast_list(center, radius, None, &mut found);
        assert_eq!(&found[..count], &[newest, south, north, middle, east]);
        let reached = world.blast_place(center, radius, north);
        let count = world.blast_list(center, radius, reached, &mut found);
        assert_eq!(&found[..count], &[middle, east], "those still ahead");
    }

    /// A blow on the falling body of a chain's part hurts the chain's living head, as one on the
    /// living part does (`TakeDamage` 006172bc hands it on before it asks the hit points): by
    /// its own hit and by a blast, once for each. With its head dead too it hurts nobody. In
    /// NeoEE an Airport loses 72 hit points to a mortar the tick after its owner deletes its
    /// runway piece (deathmatch 1160, branch 8, tick 13052: 10328 to 10256).
    #[test]
    fn a_blow_on_a_dead_part_hurts_its_chains_head() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let plain = fixture.classes[1];
        fixture.classes[1].area_effect = 1.0;
        fixture.classes.push(plain);
        let bare = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let source = world.spawn(1, 1, 3.5, 5.5, None).unwrap();
        let source = super::source(world.unit(source).unwrap());
        let [head, part] = [6.5, 8.5].map(|x| world.spawn(2, bare, x, 5.5, None).unwrap());
        let [first, last] = [head, part].map(|id| world.index_of(id).unwrap());
        world.set_container(last, Some(first));
        let left = |world: &crate::world::World<'_>| world.unit(head).unwrap().hit_points;
        world.land(source, Some(last), (3.5, 8.5), false);
        assert_eq!((left(&world), world.unit(part).unwrap().hit_points), (40, 50), "alive");
        world.unit_mut(last).hit_points = 0;
        world.kill(last);
        assert!(!world.unit(part).unwrap().alive && world.unit(head).unwrap().alive);
        world.land(source, Some(last), (3.5, 8.5), false);
        assert_eq!(left(&world), 30, "the blow on the body");
        world.land(source, None, (8.5, 5.5), false);
        assert_eq!(left(&world), 20, "a blast on it");
        world.unit_mut(first).hit_points = 0;
        world.kill(first);
        world.land(source, Some(last), (8.5, 5.5), false);
        assert_eq!(world.unit(part).unwrap().hit_points, 0, "and nobody after that");
    }

    /// A blast passes over the objects never a target (`IsTargetableClass_00631a09`, asked at
    /// 0061dc24), its owner's or another's: the volcano (366) and the calamities' objects. In
    /// NeoEE a volcano whose lava struck an animal beside it kept its hit points, where the
    /// port's lost its own share (late game 92044, tick 8763).
    #[test]
    fn a_blast_passes_over_what_is_never_a_target() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].area_effect = 2.0;
        fixture.classes[1].friendly_splash = 0.25;
        let plain = crate::classes::Class { area_effect: 0.0, ..fixture.classes[1] };
        fixture.classes.resize(368, plain);
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let source = world.spawn(1, 1, 3.5, 5.5, None).unwrap();
        let source = super::source(world.unit(source).unwrap());
        let ids = [(1, 366), (2, 366), (1, 365), (2, 365)]
            .map(|(owner, class)| world.spawn_made(owner, class, (8.5, 5.5)).unwrap());
        let before = ids.map(|id| world.unit(id).unwrap().hit_points);
        world.land(source, None, (8.5, 5.5), false);
        let hurt = ids.map(|id| world.unit(id).map_or(0, |unit| unit.hit_points));
        assert_eq!(hurt[..2], before[..2], "the volcanoes are passed over");
        assert!(hurt[2] < before[2], "its own by its share");
        assert!(hurt[3] < hurt[2], "another's in full");
    }

    /// A blast's own-player share: a launcher whose class has no friendly splash factor spares
    /// its own units, and one with a factor of a half hurts them by half the hit, rounded,
    /// itself with them (nothing in 0061dae6 leaves it out); another player's beside the target
    /// takes it in full.
    #[test]
    fn friendly_splash_takes_its_share() {
        let blast = |share: f32| {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].area_effect = 2.0;
            fixture.classes[1].friendly_splash = share;
            let mut world = fixture.world(7);
            let attacker = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            let target = world.spawn(2, 1, 5.5, 4.5, None).unwrap();
            let own = world.spawn(1, 1, 4.5, 5.5, None).unwrap();
            let ally = world.spawn(2, 1, 3.5, 4.5, None).unwrap();
            world.set_war(1, 2, true);
            let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
            world.strike(a, t);
            let lost = |id: u32| 50 - world.unit(id).unwrap().hit_points;
            assert_eq!(lost(attacker), lost(own), "the launcher as its own");
            (lost(target), lost(own), lost(ally))
        };
        assert_eq!(blast(0.0), (10, 0, 10), "its own spared");
        assert_eq!(blast(0.5), (10, 5, 10), "half to its own");
        assert_eq!(blast(0.04), (10, 1, 10), "at least one point");
    }

    /// A direct hit on a friend takes nothing (0061e09c: the attacker is in no herd), but goes
    /// through `TakeDamage`, so the friend looks round at once; a weapon that does nothing to
    /// its target's kind never gets that far (0061dfae), and the enemy keeps its countdown.
    #[test]
    fn a_friend_is_spared_and_a_harmless_weapon_not_felt() {
        let struck = |war: bool, attack: f32| {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            fixture.classes[1].attack = attack;
            let mut world = fixture.world(7);
            let attacker = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            let target = world.spawn(2, 2, 5.5, 4.5, None).unwrap();
            world.set_war(1, 2, war);
            let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
            world.unit_mut(t).scan_milliseconds = 900;
            let before = world.units()[crate::map::index(t)].hit_points;
            let source = super::source(&world.units()[crate::map::index(a)]);
            world.land(source, Some(t), (5.5, 4.5), true);
            let after = world.units()[crate::map::index(t)];
            (before - after.hit_points, after.scan_milliseconds)
        };
        assert_eq!(struck(true, 10.0), (10, 0), "an enemy is hurt");
        assert_eq!(struck(false, 10.0), (0, 0), "a friend is not, but felt it");
        assert_eq!(struck(true, 0.0), (0, 900), "nothing reached it");
    }

    /// An animal a soldier fells keeps a quarter of its food, to the nearest even by a blow
    /// (0061e0f4) and rounded up by a splash (0061ddf5); a citizen's blow leaves it whole, and
    /// an animal that lives keeps all of it.
    #[test]
    fn a_soldier_spoils_the_carcass() {
        let left = |kind: i32, attack: f32, splash: bool, food: u32| {
            let mut fixture = Fixture::new();
            fixture.players = 3;
            (fixture.classes[1].unit_class, fixture.classes[1].attack) = (kind, attack);
            fixture.classes[1].area_effect = if splash { 2.0 } else { 0.0 };
            fixture.classes[3].unit_class = super::GAME_CLASS;
            (fixture.classes[3].resource_type, fixture.classes[3].resource_amount) = (2, food);
            fixture.classes[3].combat_type = Some(0);
            fixture.classes[3].hit_points = 50;
            let mut world = fixture.world(7);
            let attacker = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
            let animal = world.spawn(0, 3, 5.5, 4.5, None).unwrap();
            world.set_war(1, 0, true);
            let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(animal).unwrap());
            let source = super::source(&world.units()[crate::map::index(a)]);
            world.land(source, (!splash).then_some(t), (5.5, 4.5), true);
            world.units()[crate::map::index(t)].amount
        };
        assert_eq!(left(5, 9000.0, false, 301), 75, "75.25 rounded");
        assert_eq!(left(5, 9000.0, true, 301), 76, "and rounded up");
        assert_eq!(left(6, 9000.0, false, 301), 301, "a citizen's kill is whole");
        assert_eq!(left(5, 1.0, false, 301), 301, "a living animal's food is whole");
    }

    /// A class with a projectile throws it whatever its range: `UnitFireWeaponOnce_0061e11c`
    /// asks for the projectile alone (`class+0x3fc`, 0061e1e2), and the range above 1 only of a
    /// class without one. So a range test solves the arc too: a diplomat (class 172) whose range
    /// of 2 had fallen to about a half found none to a gate 0.79 of a tile away and walked on,
    /// though the gate was within its range and radius together (NeoEE, emulated town battle
    /// 26, tick 5319, where `SolveProjectileTrajectory_0062cbb3` failed).
    #[test]
    fn a_short_range_still_throws() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].range = 0.5;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].acceleration = 1.8;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let attacker = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let target = world.spawn(2, 2, 5.0, 4.5, None).unwrap();
        let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
        let unit = world.units()[crate::map::index(a)];
        let (speed, gravity, high) = world.throw(&unit).expect("a thrown projectile");
        let arc =
            |distance: f32| launch_angle(gravity, speed, X87::load(distance), X87::load(0.0), high);
        assert_eq!(arc(0.791), None, "past half a tile there is no arc");
        assert!(arc(0.4).is_some(), "nearer there is");
        world.strike(a, t);
        assert_eq!(world.shot_count, 1, "thrown, not struck at once");
    }

    /// The splash comes before the blow (0061de61): of two that one hit fells, the one beside
    /// the target dies first, so its explosion (`FUN_006238f3`) is the first made.
    #[test]
    fn the_splash_kills_before_the_blow() {
        let mut fixture = Fixture::new();
        fixture.players = 3;
        let bomb = crate::classes::Class { unit_class: 11, projectile: -1, ..fixture.classes[1] };
        fixture.classes.push(bomb);
        fixture.classes[1].area_effect = 2.0;
        fixture.classes[2].explosion = 5;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        let attacker = world.spawn(1, 1, 4.5, 4.5, None).unwrap();
        let target = world.spawn(2, 2, 5.5, 4.5, Some(1)).unwrap();
        let beside = world.spawn(2, 2, 4.5, 5.5, Some(1)).unwrap();
        let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
        world.strike(a, t);
        let shots = &world.shots[..world.shot_count];
        let made: std::vec::Vec<u32> = shots.iter().map(|shot| shot.source.id).collect();
        assert_eq!(made, [beside, target], "the splash's dead first");
    }

    /// A unit that leaves an explosion object (`FUN_006238f3`): a fighter (1) leaving a bomb
    /// (class 5, a projectile of reach 2 and the Mech Fury bomb's acceleration, 0.25) is
    /// killed; the bomb is made at once at the centre of the unit's tile on the ground
    /// (`CreateUnitAtTile` 0061ed60; only its launch point `+0x10c` is the unit's, raised to
    /// 0.3). `TickUnit_00547e0e` runs its script before its move, and a bomb asks for the ground
    /// from its first turn (`HasHitGround` 006078f9), so that turn, the tick after the death,
    /// finds it on the ground and it lands. It hurts the enemy beside the wreck but not the one 4 tiles off, nor the dead unit's own
    /// (no friendly share). Two runs give one checksum.
    #[test]
    fn mech_fury_blasts_as_it_dies() {
        // Its first turn finds it on the ground where it was made (0061ed60).
        let expected = 1;
        let run = || {
            let mut fixture = Fixture::new();
            let bomb = crate::classes::Class {
                unit_class: 11,
                area_effect: 2.0,
                acceleration: 0.25,
                projectile: -1,
                ..fixture.classes[1]
            };
            fixture.classes.push(bomb);
            fixture.classes[1].explosion = 5;
            // The bystanders see nothing to fight while the bomb falls.
            fixture.classes[2].line_of_sight = 0.0;
            let mut world = fixture.world(7);
            world.set_war(0, 1, true);
            let mech = world.spawn(1, 1, 6.5, 6.5, None).unwrap();
            let own = world.spawn(1, 2, 5.5, 6.5, None).unwrap();
            let near = world.spawn(0, 2, 7.5, 6.5, None).unwrap();
            let far = world.spawn(0, 2, 6.5, 10.5, None).unwrap();
            let full = world.unit(near).unwrap().hit_points;
            let at = world.index_of(mech).unwrap();
            let enemy = world.index_of(near).unwrap();
            world.harm(at, 10_000, near);
            assert_eq!(world.shot_count, 1, "the bomb is made as the mech dies");
            let blast = crate::strikes::Blast { class: 5, at: [6.5, 6.5, 0.3] };
            let (mut kept, made) = world.blasts();
            assert_eq!((kept.next(), made), (Some(&blast), 1), "kept for the view as it is made");
            drop(kept);
            assert_eq!(world.unit(near).unwrap().hit_points, full, "it has not blasted yet");
            let mut updates = 0;
            while world.shot_count > 0 && updates < 100 {
                world.step();
                updates += 1;
            }
            assert_eq!(updates, expected, "it lands on its first turn");
            assert!(world.unit(near).is_some_and(|u| u.hit_points < full), "the enemy beside");
            let struck = world.unit(near).unwrap();
            assert_eq!((struck.attacker, struck.goal.is_some()), (None, false), "blames nobody");
            assert_eq!(world.unit(far).unwrap().hit_points, full, "out of reach");
            assert_eq!(world.unit(own).unwrap().hit_points, full, "no friendly share");
            assert!(world.units()[crate::map::index(enemy)].id == near);
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// A catapult ordered to attack the ground walks into range and lobs shots at the point:
    /// the enemies standing there take the splash, and the order goes on after they fall.
    #[test]
    fn catapults_bombard_the_ground() {
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 3.0;
        fixture.classes[1].line_of_sight = 6.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].area_effect = 1.0;
        fixture.classes[1].can_attack_ground = true;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].acceleration = 2.0;
        let mut world = fixture.world(7);
        crate::world::tests::form_keeping_stances(&mut world);
        let catapult = world.spawn(1, 1, 1.5, 6.5, None).unwrap();
        let standing = world.spawn(0, 2, 8.5, 6.5, None).unwrap();
        let (x, y) = (8u16, 6u16);
        let order = |unit| Command {
            tick: 0,
            player: 1,
            sequence: 0,
            action: Action::AttackGround { unit, tile: (x, y) },
        };
        world.submit(order(standing)).unwrap();
        world.step();
        assert_eq!(world.shot_count, 0, "a class that cannot attack the ground ignores it");
        world.submit(Command { tick: 1, ..order(catapult) }).unwrap();
        let full = world.unit(standing).unwrap().hit_points;
        let mut ground_shots = 0;
        for _ in 0..200 {
            world.step();
            ground_shots += world.shots().iter().filter(|s| s.target == GROUND).count();
        }
        assert!(ground_shots > 0, "shots aimed at the ground");
        let cx = world.unit(catapult).unwrap().x;
        // The range counts to the tile's corner (8, 6), half a tile off its row (005f0e42).
        let away = (8.0 - cx) * (8.0 - cx) + 0.25;
        assert!(away <= 9.0 + 1.0e-3, "it closed to its range: {cx}");
        assert!(world.unit(standing).is_none_or(|u| u.hit_points < full), "the blasts hurt it");
    }

    /// A shot at the ground is aimed at its goal's own point (`GetAimPoint_00633413`, goal slot
    /// 10 at 0060aaf0), height and all: over a bed half a tile below the water, a player's order aims at
    /// height 0 (`EEMAttackGround::Execute` 004b35b1 raises it, 004b3639 to 004b364f), and a
    /// goal with a height of its own, as a volcano's lava has, at that height. The launch angle
    /// is the one `launch_angle` gives for that rise, not for the bed's.
    #[test]
    fn a_shot_at_the_ground_keeps_its_goals_height() {
        use crate::behavior::{Goal, Point, Target};
        let mut fixture = Fixture::new();
        fixture.classes[1].range = 4.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].acceleration = 2.0;
        fixture.shape(|_, _| -0.5);
        let speed = super::launch_speed(2.0, 4.0);
        let goals = [(Point::Centre, 0.0f32), (Point::exact(7.5, 6.5, -0.25), -0.25)];
        for (point, height) in goals {
            let mut world = fixture.world(7);
            let archer = world.spawn(1, 1, 5.5, 6.5, None).unwrap();
            let index = world.index_of(archer).unwrap();
            assert_eq!(world.map.height_at(7.5, 6.5), Some(-0.5), "the bed");
            let target = Target::Ground { x: 7, y: 6, point };
            world.unit_mut(index).goal = Goal { target, player: true, attempts: 0 };
            world.release_shot(index);
            assert_eq!(world.shot_count, 1, "launched");
            let flight = world.shots()[0].ballistic.expect("an arc");
            let distance =
                crate::motion::waypoint_distance((flight.launch[0], flight.launch[1]), (7.5, 6.5));
            let angle = |z: f32| {
                let rise = X87::load(z) - flight.launch[2];
                launch_angle(2.0, speed, distance, rise, false).expect("in reach")
            };
            assert_eq!(flight.angle.to_bits(), angle(height).to_bits(), "aimed at {height}");
            assert_ne!(flight.angle.to_bits(), angle(-0.5).to_bits(), "not at the bed");
        }
    }

    /// A volley larger than a few hundred shots is all launched: the original makes a unit of
    /// every projectile (`LaunchProjectile_0062028b`) with no limit. 300 shots each of two
    /// players in one tick are all in flight, each added by its owner at the tick's end in the
    /// order it was launched, all fly on and land, and a save taken of them in flight loads.
    /// The port held 256 and let the rest strike at once.
    #[test]
    fn a_great_volley_is_all_in_the_air() {
        let archers = || {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 4.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].acceleration = 2.0;
            fixture
        };
        let (mut fixture, mut other) = (archers(), archers());
        let mut world = fixture.world(7);
        let one = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let two = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let (a, b) = (world.index_of(one).unwrap(), world.index_of(two).unwrap());
        world.added.ticking = true;
        for _ in 0..300 {
            world.strike_ground(b, [4.5, 2.5, 0.0]);
            world.strike_ground(a, [7.5, 2.5, 0.0]);
        }
        world.add_pending_units();
        world.place_queued_units();
        world.added.ticking = false;
        assert_eq!(world.shot_count, 600, "every one launched");
        let fired = world.shots()[0].launched;
        let owners: std::vec::Vec<u8> = world.shots().iter().map(|s| s.source.owner).collect();
        assert!(owners[..300].iter().all(|o| *o == 0), "player 0 adds its shots first");
        assert!(owners[300..].iter().all(|o| *o == 1), "then player 1 its own");
        let ordered = world.shots().windows(2).all(|w| w[0].activation < w[1].activation);
        assert!(ordered, "in stamp order");
        let launched = world
            .shots()
            .windows(2)
            .all(|w| w[0].source.owner != w[1].source.owner || w[0].id < w[1].id);
        assert!(launched, "each owner's as launched");
        world.step();
        let flying = world.shots().iter().filter(|s| s.launched == fired).count();
        assert_eq!(flying, 600, "all flying");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_loaded(&loaded, &mut world);
        for _ in 0..60 {
            world.step();
        }
        // The two archers shoot at each other meanwhile.
        assert!(world.shots().iter().all(|s| s.launched > fired), "all landed");
    }

    /// A direct weapon (no projectile) with an area effect struck at the ground hurts the
    /// units round the attacker, where `ApplySplashDamage_0061dae6` centres (on the source
    /// unit's tile, `UnitFireWeaponOnce_0061e11c` having no target), and not those at the point.
    #[test]
    fn a_direct_blast_at_the_ground_centres_on_the_attacker() {
        let run = || {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 6.0;
            fixture.classes[1].projectile = 0;
            fixture.classes[1].area_effect = 1.0;
            let mut world = fixture.world(3);
            let attacker = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
            let beside = world.spawn(0, 1, 5.0, 6.5, None).unwrap();
            let there = world.spawn(0, 1, 9.5, 6.5, None).unwrap();
            let full = world.unit(there).unwrap().hit_points;
            let index = world.index_of(attacker).unwrap();
            world.strike_ground(index, [9.5, 6.5, 0.0]);
            assert_eq!(world.shot_count, 0, "a direct weapon launches nothing");
            assert!(world.unit(beside).unwrap().hit_points < full, "the blast round the attacker");
            assert_eq!(world.unit(there).unwrap().hit_points, full, "nothing at the point");
            world.checksum()
        };
        assert_eq!(run(), run(), "deterministic");
    }

    /// A direct blast counts every body in its radius as felled again (`ApplySplashDamage_0061dae6`
    /// tests only that the hit points are below 1 after the blow): an enemy killed earlier, lying
    /// beside the target, adds one to the attacker's kill counter and loses nothing.
    #[test]
    fn a_direct_blast_counts_the_bodies_in_it() {
        for bodies in [0u16, 1] {
            let mut fixture = Fixture::new();
            fixture.classes[1].range = 6.0;
            fixture.classes[1].projectile = 0;
            fixture.classes[2].area_effect = 2.0;
            let mut world = fixture.world(3);
            let attacker = world.spawn(1, 2, 4.5, 6.5, None).unwrap();
            let target = world.spawn(0, 1, 5.5, 6.5, None).unwrap();
            let beside = world.spawn(0, 1, 5.5, 5.5, None).unwrap();
            world.set_war(1, 0, true);
            let body = world.index_of(beside).unwrap();
            if bodies > 0 {
                world.unit_mut(body).hit_points = 0;
                world.kill(body);
                assert!(!world.units()[crate::map::index(body)].deleted, "a body lies there");
            }
            let (a, t) = (world.index_of(attacker).unwrap(), world.index_of(target).unwrap());
            world.strike(a, t);
            assert!(world.unit(target).unwrap().hit_points > 0, "the target lives");
            assert_eq!(world.unit(attacker).unwrap().kills, bodies, "a body is counted");
        }
    }

    /// A unit a scenario holds takes no damage (`TakeDamage` 006172bc's `+0x33b` branch): a
    /// lethal blow leaves it whole, and once thawed the same blow kills it.
    #[test]
    fn a_frozen_unit_takes_no_damage() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let archer = world.spawn(0, 1, 4.5, 6.5, None).unwrap();
        let target = world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        let t = world.index_of(target).unwrap();
        let full = world.unit(target).unwrap().hit_points;
        world.freeze(t, true);
        world.harm(t, full, archer);
        assert_eq!(world.unit(target).unwrap().hit_points, full, "whole");
        assert!(world.unit(target).unwrap().alive, "alive");
        world.freeze(t, false);
        world.harm(t, full, archer);
        assert!(!world.units()[crate::map::index(t)].alive, "killed once thawed");
    }
}
