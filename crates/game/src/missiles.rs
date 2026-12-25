//! Missiles and torpedoes in flight (`EEUCMissile`, unit class 12; `EEUCTorpedo`, unit class
//! 20; `notes/combat.md` 2.5.1), flown in three dimensions on the engine's transformations and
//! quaternions (`rts_engine::transformation`), every operation in the original's order.
//!
//! - **Launch** (`LaunchProjectile_0062028b`, `EEUCMissile::InitializeFlight` 00606109). The
//!   missile appears at the launcher's muzzle, on a copy of the launcher's transformation: a
//!   building (unit class 2) sets it level toward the aim point (`SetOrientationYPR(facing, 0,
//!   0)`); any other turns it by the facing less the yaw read back from its forward axis,
//!   wrapped into `[−π, π]` (`Revolve`). The facing is `UMArcTan2(−x, y)` of the way to the aim
//!   point, normalized. Then it is turned up by the launcher's pitch (`class+0x478`): the
//!   transformation after `SetOrientationYPR(0, pitch, 0)` (`Apply` 100468a9). Its boost is the
//!   launcher's (`class+0x588`), its speed 0. Its attack goal (`EEUGAttackUnit` 0060ad45) keeps
//!   the target's tile centre at height 0 as its point (`+0x20..+0x28`), which nothing moves
//!   after; a ground goal keeps the aimed point.
//! - **Boost** (`EEPMMissile::Accelerate` 0054e6ce), while the boost is at least 1: the speed
//!   `acceleration · dt + speed` stored, held to the top speed; the forward axis times
//!   `speed · dt` through the rotation, added to the place.
//! - **Steering** (`FUN_0054e790`), after it: the way to the aim point (`GetAimPoint_00633413`:
//!   the goal's target's, or the ground goal's point) normalized; the wanted orientation
//!   `SetOrientationYPR(UMArcTan2(−x, y), UMArcCos(−z) − π/2, 0)`; both orientations as
//!   quaternions (`ConvertFrom`); the step `t` is 1, or the turn rate times `dt` over the
//!   largest difference of their components (compared unrounded, each larger one stored);
//!   the slerp (`Slerp`) back to a transformation (`ConvertTo`) at the missile's place. The
//!   cosine of the angle between the new forward axis and the way, held to `[−1, 1]`, gives
//!   `a = UMArcCos · (1/π)`, and the wanted speed `max(1 − a·a, 0.25)` times the top speed;
//!   the speed moves toward it by `acceleration · dt`, and the missile steps along its forward
//!   axis.
//! - **Landing** (Advance: ProjectileHitUnit, ProjectileHitGround, ProjectileHitWater in turn).
//!   *A unit crossed* (`EEUCMissile::EvaluateCondition` 0060619b, 14000): the projectiles' search
//!   (`FindReplacementTargetNearOldTarget_0061f6a4`, `World::crossed_unit`) with the missile's
//!   own transformation and step. *The ground* (`EEUCMissile::HasHitGround` 00605c01): under an
//!   attack goal, within 1.5 of the goal's point in three dimensions (`DistanceToSquared`
//!   against `DAT_00831860` = 2.25), nothing: it flies on without following the ground, until
//!   it strikes a unit; otherwise, the boost spent (exactly 0), the ground under it
//!   (`PointWithTerrainHeight_004c0201`) plus an offset (0.3, `DAT_0083185c`, under an attack
//!   goal whose target's footprint does not hold its tile, `FUN_00605d3c`, which walks a wall's
//!   or gate's chain from its head along its parts; else 0) above its
//!   height, over ground not below 0, and not launched by object 0x43: it is set on the ground
//!   (`AlignToGround_005ee7d7`: the yaw of its forward axis kept, the class's tilts), the offset
//!   added to its height, and it has hit only under a ground goal. *The water*
//!   (`EEUCMissile::HasHitWater` 00605e0c): at height 0 or below over a tile its class may not
//!   enter, a ground goal there.
//! - A torpedo runs aground where the ground under it is at or above the water
//!   (`EEUCTorpedo::HasHitGround` 00608c1a) and never rises above it (`EEUCTorpedo::UpdateUnit`
//!   00608ce9: a second commit, which past the map's edge gives it a tile that isn't one,
//!   `World::shot_tile`). The water's test is always false for it, over whatever tile (its evaluator,
//!   00608cae, answers 0x36b2 with no).
//! - **A target lost** (dead, or in a container: UnitTargetNoLongerValid, 0x36b3) and **a target
//!   off the map** (UnitNotOnMap, the attack goal's hook 0060b5cb case 0x7e6: carried or
//!   garrisoned, which Advance asks first, so a target that boards is this case) go where the
//!   class's script sends them (`behavior_group_name`).
//!   The trail missiles and the flame and Cyclops missiles run Projectile: off the map they
//!   impact; a lost target sends them to SelectNewTarget, whose entry (`EEUCMissile::
//!   EnterAction` 00605e9b) follows the transport of a living target and enters Dying (an
//!   impact where it is) for a dead one. A missile that followed its target stays in
//!   SelectNewTarget for the next update, which moves it but makes none of Advance's tests
//!   (`Missile::selecting`); NewTargetSelected (0x36b4) then returns it to Advance. The ICBM
//!   and the nuclear submarine's missile run Nuke Missile, which sends both to Dead:
//!   **removed with no impact**. The Torpedo's script sends a lost target to Dying and has no
//!   UnitNotOnMap. An impact on a target off the map strikes that target there, aboard its
//!   transport (`World::target_off_map`), beside the blast where the missile is. The move
//!   before it, the boost spent, already steers at the target's place off the map,
//!   ([`OFF_MAP`], [`OFF_MAP`]) at its old height (`TakeUnitOffMap_005ef8a8`).
//! - `EEUCMissile::UpdateUnit` (00606302) moves it, runs its script, then counts the boost
//!   down by the tick's milliseconds (at least 1), floored at 0.
//!
//! The launcher's transformation is `World::placement`: its yaw, the ground's tilt for a class
//! that takes it, a ship's hull bob.
//!
//! - The water's landing (a missile's) and the run aground (a torpedo's) give the shot a ground
//!   goal, so it lies there and rots, its hit points kept, counted in the checksum
//!   (`World::ground_goal`, `crate::remains`).
//!
//! Deviation **[port]**: a flight past a minute lands where it is.

use crate::scalar::{HALF_PI, X87, atan2};
use crate::shots::{GROUND, Shot};
use crate::world::World;
use rts_engine::transformation::{
    IDENTITY, Quaternion, Rows, apply_vector, compose, normalize_vector, position,
    set_orientation_ypr, translate,
};
use rts_engine::trig::{arc_cos, arc_tan2};

/// Where a unit off the map stands on both axes (`TakeUnitOffMap_005ef8a8`, `DAT_0082c730`).
pub(crate) const OFF_MAP: f32 = -10_000.0;
/// A missile's `unit_class` (`EEUCMissile`).
pub const MISSILE_KIND: i32 = 12;
/// A torpedo's `unit_class` (`EEUCTorpedo`, derived from the missile).
pub const TORPEDO_KIND: i32 = 20;
/// The squared distance from its goal's point within which a missile stops following the ground
/// (`DAT_00831860`).
const REACH_SQUARED: f32 = 2.25;
/// How far above the ground a missile follows it toward a unit (`DAT_0083185c`).
const GROUND_OFFSET: f32 = f32::from_bits(0x3e99_999a);
/// One over π, the slowing of a turning missile (`DAT_0082d0a0`).
const SLOWING: f32 = f32::from_bits(0x3ea2_f983);
/// The least share of its top speed a turning missile keeps (`DAT_0082d09c`).
const SLOWEST_SHARE: f32 = 0.25;
/// The launcher object whose missiles never follow the ground (`class+0x4b8 == 0x43`).
const LEVEL_LAUNCHER: u16 = 0x43;
/// The launchers' unit class set level toward the aim point (`class+0x4b4 == 2`).
const LEVEL_KIND: i32 = 2;
/// Words a missile's flight takes in a save.
pub const MISSILE_WORDS: usize = 21;

const _: () = assert!(REACH_SQUARED > 0.0 && SLOWEST_SHARE < 1.0 && GROUND_OFFSET > 0.0);
/// The conditions of Advance whose outcome differs between the missiles' scripts (ids of
/// `FUN_00617cfc`): off the map (2022), and the target dead or aboard a transport (0x36b3).
const UNIT_NOT_ON_MAP: u16 = 2022;
const UNIT_TARGET_NO_LONGER_VALID: u16 = 14003;
/// The projectiles' SelectNewTarget (14000), whose entry (`EEUCMissile::EnterAction` 00605e9b)
/// follows a target aboard a transport and otherwise enters Dying.
const SELECT_NEW_TARGET: u16 = 14000;

/// What a missile's script does when its target is lost or it leaves the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lost {
    /// Nothing changes: it flies on (after a target taken over, when one was).
    Flies,
    /// Dying (6000): it impacts where it is (`UnitFireWeaponOnce_0061e11c` in the entry).
    Impacts,
    /// Dead (6003): it is removed with no impact.
    Vanishes,
}

/// A missile's flight: its transformation (`+0x130`), its place before the last move
/// (`+0x118`), its attack goal's point (`+0x20..+0x28`), its speed in tiles a second (`+0x238`),
/// the milliseconds of boost left (`+0x28c`), and whether its script is in SelectNewTarget (a
/// Projectile missile that followed its target onto a transport, for one update).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Missile {
    pub rows: Rows,
    pub previous: [f32; 3],
    pub goal: [f32; 3],
    pub speed: f32,
    pub boost_milliseconds: i32,
    pub selecting: bool,
}

impl Missile {
    /// Where it is.
    pub fn position(&self) -> [f32; 3] {
        position(&self.rows)
    }

    /// The way it points: its forward axis `(0, 1, 0)` through its rotation.
    pub fn forward(&self) -> [f32; 3] {
        let forward = apply_vector(&self.rows, [0.0, 1.0, 0.0]);
        assert!(forward.iter().all(|v| v.abs() <= 1.0 + 1.0e-5), "a unit axis");
        forward
    }

    /// Its values as words, in the order a save writes them.
    pub fn words(&self) -> [u32; MISSILE_WORDS] {
        let mut words = [0u32; MISSILE_WORDS];
        for (word, value) in words.iter_mut().zip(self.rows.iter().chain(&self.previous)) {
            *word = value.to_bits();
        }
        for (word, value) in words[15..18].iter_mut().zip(&self.goal) {
            *word = value.to_bits();
        }
        words[18] = self.speed.to_bits();
        words[19] = u32::from_ne_bytes(self.boost_milliseconds.to_ne_bytes());
        words[20] = u32::from(self.selecting);
        assert_eq!(words[0], self.rows[0].to_bits(), "the rows first");
        words
    }

    /// The flight [`Missile::words`] wrote, if every value is finite, the boost not negative and
    /// the flag a flag.
    pub fn from_words(words: [u32; MISSILE_WORDS]) -> Option<Missile> {
        let float = |at: usize| f32::from_bits(words[at]);
        let boost_milliseconds = i32::from_ne_bytes(words[19].to_ne_bytes());
        if (0..19).any(|at| !float(at).is_finite()) || boost_milliseconds < 0 || words[20] > 1 {
            return None;
        }
        let mut rows = [0.0f32; 12];
        for (at, value) in rows.iter_mut().enumerate() {
            *value = float(at);
        }
        let missile = Missile {
            rows,
            previous: [float(12), float(13), float(14)],
            goal: [float(15), float(16), float(17)],
            speed: float(18),
            boost_milliseconds,
            selecting: words[20] == 1,
        };
        assert_eq!(missile.words(), words, "the same words back");
        Some(missile)
    }
}

/// Whether a projectile of `unit_class` flies as a missile.
pub fn is_missile(unit_class: i32) -> bool {
    let missile = unit_class == MISSILE_KIND || unit_class == TORPEDO_KIND;
    assert!(!missile || unit_class > 0, "a missile has a class");
    assert!(!missile || !crate::flight::flies(unit_class), "a missile is no flier");
    missile
}

/// One boost step (`EEPMMissile::Accelerate` 0054e6ce): the speed `acceleration · dt + speed`
/// stored, held to the top speed, and a step of `speed · dt` stored along the forward axis.
/// `dt` is the step's seconds (`DAT_00919774+0x8c`).
pub fn boost(missile: &mut Missile, acceleration: f32, top: f32, dt: f32) {
    assert!(missile.speed.is_finite() && acceleration.is_finite() && top.is_finite());
    assert!(dt > 0.0, "a step that advances");
    let mut speed = (X87::load(acceleration) * dt + missile.speed).store();
    if top < speed {
        speed = top;
    }
    missile.speed = speed;
    let step = (X87::load(speed) * dt).store();
    let moved = apply_vector(&missile.rows, [0.0, step, 0.0]);
    translate(&mut missile.rows, moved);
    assert!(missile.rows[3].is_finite() && missile.rows[7].is_finite(), "a place");
}

/// The step `t` the slerp takes (`FUN_0054e790`): 1 when the largest difference of the two
/// quaternions' components is at most `turn` (the turn rate times `dt`, stored), else `turn`
/// over it, stored. The first difference stays unrounded; each later one that is larger
/// replaces it stored, as the code keeps them.
fn slerp_step(current: Quaternion, wanted: Quaternion, turn: f32) -> f32 {
    let pairs = [(wanted.y, current.y), (wanted.z, current.z), (wanted.w, current.w)];
    let mut largest = (X87::load(wanted.x) - current.x).abs();
    for (a, b) in pairs {
        let difference = (X87::load(a) - b).abs();
        if difference > largest {
            largest = X87::load(difference.store());
        }
    }
    assert!(turn >= 0.0, "a turn rate that turns forward");
    let t = if largest <= turn { 1.0 } else { (turn / largest).store() };
    assert!(t > 0.0 && t <= 1.0, "a step toward the wanted orientation");
    t
}

/// The speed a steering missile moves to (`FUN_0054e790`, from 0054ea03): the cosine of the
/// angle between its new forward axis and `way`, held to `[−1, 1]` and stored, its arc cosine
/// times `1/π` as `a`, the share `max(1 − a·a, 0.25)` times the top speed; the speed moves
/// toward that by `acceleration · dt`, stopping there.
fn steered_speed(
    forward: [f32; 3],
    way: [f32; 3],
    speed: f32,
    (acceleration, top): (f32, f32),
    dt: f32,
) -> f32 {
    let cosine = X87::load(forward[2]) * way[2]
        + X87::load(forward[1]) * way[1]
        + X87::load(forward[0]) * way[0];
    let cosine = if cosine > 1.0 {
        X87::load(1.0)
    } else if cosine < -1.0 {
        X87::load(-1.0)
    } else {
        cosine
    };
    let a = arc_cos(cosine.store()) * SLOWING;
    let mut share = 1.0 - a * a;
    if share < SLOWEST_SHARE {
        share = X87::load(SLOWEST_SHARE);
    }
    let wanted = share * top;
    let change = X87::load(acceleration) * dt;
    let next = if wanted <= X87::load(speed) {
        let slowed = speed - change;
        if slowed >= wanted { slowed.store() } else { wanted.store() }
    } else {
        let quickened = change + speed;
        if quickened <= wanted { quickened.store() } else { wanted.store() }
    };
    assert!(next.is_finite(), "a speed");
    next
}

/// One steering step toward `aim` (`FUN_0054e790`), with the projectile's acceleration, top
/// speed and turn rate, over a step of `dt` seconds.
pub fn steer(
    missile: &mut Missile,
    aim: [f32; 3],
    (acceleration, top, turn): (f32, f32, f32),
    dt: f32,
) {
    assert!(aim.iter().all(|v| v.is_finite()), "a point to steer to");
    let turn = (X87::load(turn) * dt).store();
    let at = missile.position();
    let way = [0, 1, 2].map(|k| (X87::load(aim[k]) - at[k]).store());
    let way = normalize_vector(way);
    let yaw = arc_tan2(-way[0], way[1]).store();
    let pitch = (arc_cos(-way[2]) - HALF_PI).store();
    let mut wanted = IDENTITY;
    set_orientation_ypr(&mut wanted, yaw, pitch, 0.0);
    let current = Quaternion::from_rows(&missile.rows);
    let target = Quaternion::from_rows(&wanted);
    let t = slerp_step(current, target, turn);
    let mut rows = current.slerp(target, t).to_rows();
    (rows[3], rows[7], rows[11]) = (at[0], at[1], at[2]);
    let forward = apply_vector(&rows, [0.0, 1.0, 0.0]);
    missile.speed = steered_speed(forward, way, missile.speed, (acceleration, top), dt);
    let step = (X87::load(missile.speed) * dt).store();
    let moved = apply_vector(&rows, [0.0, step, 0.0]);
    translate(&mut rows, moved);
    missile.rows = rows;
    assert!(missile.rows.iter().all(|v| v.is_finite()), "a finite flight");
}

impl World<'_> {
    /// The transformation a projectile appears with (`LaunchProjectile_0062028b`): the
    /// launcher's (`+0x130`: its yaw, and the ground's tilt for a class that takes it,
    /// `World::placement`, as its muzzle is placed), at the muzzle, turned toward `aim` as the
    /// module says. From a turret, the barrel's own ([`World::turret_rows`]).
    pub(crate) fn spawn_rows(&self, attacker: &crate::units::Unit, aim: [f32; 3]) -> Rows {
        if let Some(rows) = self.turret_rows(attacker) {
            return rows;
        }
        let class = self.class_of(attacker);
        let mut rows = self.placement(attacker);
        let muzzle = self.muzzle(attacker).unwrap_or_else(|| {
            let lift = (X87::load(0.5) * class.model_scale).store();
            let mut body = rows;
            (body[3], body[7], body[11]) = (attacker.x, attacker.y, attacker.z);
            crate::turrets::apply(&body, [0.0, 0.0, lift], true)
        });
        (rows[3], rows[7], rows[11]) = (muzzle[0], muzzle[1], muzzle[2]);
        let way =
            [(X87::load(aim[0]) - muzzle[0]).store(), (X87::load(aim[1]) - muzzle[1]).store(), 0.0];
        let way = normalize_vector(way);
        let facing = atan2(-way[0], way[1]);
        if class.unit_class == LEVEL_KIND {
            set_orientation_ypr(&mut rows, facing, 0.0, 0.0);
        } else {
            let forward = apply_vector(&rows, [0.0, 1.0, 0.0]);
            let mut turn = X87::load(facing) - arc_tan2(-forward[0], forward[1]);
            if turn < -crate::scalar::PI {
                turn = turn + 2.0 * crate::scalar::PI;
            } else if turn > crate::scalar::PI {
                turn = turn - 2.0 * crate::scalar::PI;
            }
            let mut revolve = IDENTITY;
            set_orientation_ypr(&mut revolve, turn.store(), 0.0, 0.0);
            rows = compose(&rows, &revolve);
        }
        assert!(rows[3] == muzzle[0] && rows[7] == muzzle[1], "at the muzzle");
        rows
    }

    /// The flight a missile of projectile class `projectile` starts from `attacker` toward
    /// `aim`, at `target` (a unit id or [`GROUND`]) (`EEUCMissile::InitializeFlight` 00606109);
    /// `None` for any other projectile.
    pub(crate) fn missile_flight(
        &self,
        attacker: &crate::units::Unit,
        projectile: i32,
        aim: [f32; 3],
        target: u32,
    ) -> Option<Missile> {
        let at = usize::try_from(projectile).ok().filter(|p| *p > 0)?;
        let kind = self.rules.classes.get(at)?.unit_class;
        if !is_missile(kind) {
            return None;
        }
        let launcher = self.class_of(attacker);
        let spawn = self.spawn_rows(attacker, aim);
        let mut pitch = IDENTITY;
        set_orientation_ypr(&mut pitch, 0.0, launcher.missile_pitch, 0.0);
        let rows = compose(&spawn, &pitch);
        // The attack goal's point: its target's tile centre, at height 0 (0060ad45).
        #[allow(clippy::cast_precision_loss, reason = "a tile of the map")]
        let goal = match self.unit(target).filter(|_| target != GROUND) {
            Some(unit) => {
                let (x, y) = self.anchor(unit);
                [x as f32 + 0.5, y as f32 + 0.5, 0.0]
            }
            None => aim,
        };
        let missile = Missile {
            rows,
            previous: self.made_at(attacker, [rows[3], rows[7], rows[11]]),
            goal,
            speed: 0.0,
            boost_milliseconds: launcher.missile_boost_milliseconds,
            selecting: false,
        };
        assert!(attacker.alive, "the living launch");
        assert!(missile.rows.iter().all(|v| v.is_finite()), "from the launcher");
        Some(missile)
    }

    /// Missile shot `at`'s turn (`TickUnit_00547e0e`): its script first, where the turn before
    /// left it (it lands on a unit crossed, the ground or the water, else asks whether its
    /// target still stands), then its update (`EEUCMissile::UpdateUnit` 00606302).
    pub(crate) fn missile_turn(&mut self, at: usize) {
        let shot = self.shots[at];
        let Some(missile) = shot.missile else { return };
        assert!(shot.activation != 0, "a missile in flight");
        let torpedo =
            self.kind(shot.source.owner, self.projectile_of(&shot)).unit_class == TORPEDO_KIND;
        let selecting = missile.selecting;
        if selecting {
            // SelectNewTarget's NewTargetSelected (0x36b4) always holds: back to Advance, whose
            // tests wait for the next update.
            self.shots[at].missile.as_mut().expect("a missile").selecting = false;
        } else if let Some(landing) = self.missile_advance(at, torpedo) {
            self.missile_lands(at, landing);
            return;
        }
        // UnitNotOnMap, as its script takes it: the attack goal's target off the map
        // ([`World::target_off_map`]), whom its impact strikes there. A missile itself past the
        // map's edge flies on: no condition asks where it is. A torpedo's script has no
        // UnitNotOnMap: it goes on to ask whether its target is in a container.
        let off = self.target_off_map(&self.shots[at]);
        let lost = if selecting {
            // A flight past a minute lands where it is **[port]**.
            if self.tick() >= self.shots[at].due { Lost::Impacts } else { Lost::Flies }
        } else if off.is_some() && !torpedo {
            match self.on_advance(self.projectile_of(&shot), UNIT_NOT_ON_MAP) {
                crate::death::DEAD => Lost::Vanishes,
                _ => Lost::Impacts,
            }
        } else if self.tick() >= self.shots[at].due {
            Lost::Impacts
        } else {
            self.missile_target_lost(at, torpedo)
        };
        match lost {
            Lost::Flies => {}
            // Its attack goal is still at its head: one off the map is struck wherever it is.
            Lost::Impacts => return self.missile_lands(at, off.filter(|_| !selecting)),
            Lost::Vanishes => {
                self.shots[at].activation = 0;
                return;
            }
        }
        self.missile_update(at, torpedo);
        assert!(self.shots[at].activation != 0, "still in flight");
    }

    /// The missile's update (`EEUCMissile::UpdateUnit` 00606302): the move, a boost or a
    /// steering step, then the boost counted down by the tick's milliseconds, at least 1.
    fn missile_update(&mut self, at: usize, torpedo: bool) {
        let shot = self.shots[at];
        let mut missile = shot.missile.expect("still a missile");
        // Only the three fields are read: a whole class is too large to copy onto the stack.
        let stats = self.kind(shot.source.owner, self.projectile_of(&shot));
        let (acceleration, top, turn) =
            (stats.acceleration, stats.maximum_velocity, stats.maximum_angular_velocity);
        let aim = self.missile_aim(&shot, &missile);
        missile.previous = missile.position();
        if missile.boost_milliseconds < 1 {
            steer(&mut missile, aim, (acceleration, top, turn), self.time_step().seconds);
        } else {
            boost(&mut missile, acceleration, top, self.time_step().seconds);
        }
        let left = missile.boost_milliseconds;
        if left != 0 {
            missile.boost_milliseconds = (left - self.step_milliseconds_signed().max(1)).max(0);
        }
        // `EEUCTorpedo::UpdateUnit` (00608ce9): a torpedo above the water is put back on it.
        if torpedo && missile.rows[11] > 0.0 {
            missile.rows[11] = 0.0;
        }
        self.shots[at].missile = Some(missile);
        // The move commits its tile, which may resort it on the world's list.
        self.projectile_moved(shot.list_place, self.shot_tile(&self.shots[at]));
        assert!(missile.boost_milliseconds >= 0, "a count");
        assert!(missile.rows.iter().all(|v| v.is_finite()), "a finite flight");
    }

    /// Advance's landings in the script's order, `Some(target)` when one holds: a unit
    /// crossed, the ground (or a torpedo aground), the water.
    fn missile_advance(&mut self, at: usize, torpedo: bool) -> Option<Option<u32>> {
        let missile = self.shots[at].missile.expect("a missile");
        assert!(self.shots[at].activation != 0, "a missile in flight");
        assert!(missile.rows.iter().all(|v| v.is_finite()), "a finite flight");
        if self.strikes_replaced(at, &missile.rows, missile.previous) {
            return Some(None);
        }
        if let Some(index) = self.crossed_unit(at, &missile.rows, missile.previous) {
            return Some(Some(self.crossed_goal(at, index, missile.position())));
        }
        let place = missile.position();
        if torpedo {
            // `EEUCTorpedo::HasHitGround` (00608c1a): at or below the ground under it, which is
            // not below the water. Past the map's edge that ground is its own height.
            let under = self.ground_under(place);
            if place[2] <= under && under >= 0.0 {
                self.ground_goal(at);
                return Some(None);
            }
        } else if let Some(landing) = self.missile_hit_ground(at) {
            return Some(landing);
        }
        // `EEUCMissile::HasHitWater` (00605e0c), which a torpedo never asks: its own evaluator
        // (00608cae) answers no to ProjectileHitWater (0x36b2).
        // It reads the missile's place afresh, which HasHitGround may just have set on a shore's
        // ground (00605ce7), so one that dipped under the water before a beach flies on.
        let z = self.shots[at].missile.expect("a missile").rows[11];
        if !torpedo && z <= 0.0 && self.shot_kept_out(&self.shots[at]) {
            self.ground_goal(at);
            return Some(None);
        }
        assert!(place.iter().all(|v| v.is_finite()), "a place");
        None
    }

    /// Whether the footprint of target `index`'s chain holds the tile of `place`
    /// (`IsTileUnderUnitFootprint_00605d3c`): from the chain's head (`+0x1cc` followed up)
    /// along its parts (`+0x1d0`), each part's tile for a one-tile class, else the tiles of its
    /// footprint (`class+0x58c` on each axis from its corner `+0x1c`, `+0x20`), until one does.
    /// A unit of no chain is its own head and only part.
    fn chain_footprint_holds(&self, index: u32, tile: (i32, i32)) -> bool {
        let head = self.chain_head(index);
        let mut part = Some(head);
        // A chain holds each unit once, so it ends within the table.
        for _ in 0..self.unit_count {
            let Some(at) = part else { return false };
            let unit = self.units[crate::map::index(at)];
            let size = self.class_of(&unit).tile_size;
            assert!(size <= crate::map::SIDE_MAX, "a footprint within a map");
            if crate::ballistic::footprint_holds(&unit, size, tile) {
                return true;
            }
            part = self.chain_next(at);
        }
        assert!(part.is_none(), "a chain ends within the table");
        assert!(head < self.unit_count, "the head is a unit");
        false
    }

    /// ProjectileHitGround for missile shot `at` (`EEUCMissile::HasHitGround` 00605c01, the
    /// module's notes): `Some` when it lands, under a ground goal alone, after following the
    /// ground when it is low.
    fn missile_hit_ground(&mut self, at: usize) -> Option<Option<u32>> {
        let shot = self.shots[at];
        let mut missile = shot.missile.expect("a missile");
        let place = missile.position();
        let target = self.index_of(shot.target).filter(|_| shot.target != GROUND);
        if shot.target != GROUND {
            let (dx, dy, dz) = (
                X87::load(place[0]) - missile.goal[0],
                X87::load(place[1]) - missile.goal[1],
                X87::load(place[2]) - missile.goal[2],
            );
            // Near its goal's point it only stops following the ground (00605c73 sets the flag
            // 00605c86 leaves by); what it answers is `[ebp+0xb]`, still 0.
            if dx * dx + dy * dy + dz * dz <= REACH_SQUARED {
                return None;
            }
        }
        if missile.boost_milliseconds != 0 {
            return None;
        }
        let over_target =
            target.is_some_and(|t| self.chain_footprint_holds(t, self.shot_tile(&shot)));
        let offset = if shot.target != GROUND && !over_target { GROUND_OFFSET } else { 0.0 };
        let ground = self.ground_under(place);
        let level = shot.source.class == LEVEL_LAUNCHER;
        if X87::load(ground) + offset <= place[2] || ground < 0.0 || level {
            return None;
        }
        // `AlignToGround_005ee7d7`: on the ground, the yaw of its forward axis kept.
        let shell = self.kind(shot.source.owner, self.projectile_of(&shot));
        // The slope is sampled along the missile's own axes, so a steep one samples near.
        let (yaw, pitch, roll) = self.aligned(&missile.rows, (place[0], place[1]), shell.tilts);
        let mut rows = missile.rows;
        (rows[3], rows[7], rows[11]) = (place[0], place[1], ground);
        set_orientation_ypr(&mut rows, yaw, pitch, roll);
        rows[11] = (X87::load(rows[11]) + offset).store();
        missile.rows = rows;
        self.shots[at].missile = Some(missile);
        assert!(rows[11] >= ground, "on or above the ground");
        (shot.target == GROUND).then_some(None)
    }

    /// The projectile class shot `shot`'s launcher fires.
    fn projectile_of(&self, shot: &Shot) -> u16 {
        let projectile = self.kind(shot.source.owner, shot.source.class).projectile;
        assert!(projectile >= 0, "a launcher with a projectile");
        let class = u16::try_from(projectile).expect("a missile has a projectile class");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        class
    }

    /// Where a missile steers (`GetAimPoint_00633413`): its goal's target's aim point, or its
    /// ground goal's point.
    fn missile_aim(&self, shot: &Shot, missile: &Missile) -> [f32; 3] {
        let aim = match self.unit(shot.target) {
            Some(unit) if shot.target != GROUND && unit.held => {
                self.struck_point(&crate::units::Unit { x: OFF_MAP, y: OFF_MAP, ..*unit })
            }
            Some(unit) if shot.target != GROUND => self.struck_point(unit),
            _ => missile.goal,
        };
        assert!(aim.iter().all(|v| v.is_finite()), "a point");
        aim
    }

    /// The action the first of Advance's transitions testing `condition` leads to in the
    /// script of missile class `class` (`behavior_group_name`): Projectile (the trail missiles,
    /// the flame and Cyclops missiles) takes UnitNotOnMap to Dying and UnitTargetNoLongerValid
    /// to SelectNewTarget; Nuke Missile (the ICBM and the nuclear submarine's) takes both to
    /// Dead; Torpedo takes the target to Dying. Without a script, Projectile's, or Torpedo's for
    /// a torpedo.
    fn on_advance(&self, class: u16, condition: u16) -> u16 {
        let torpedo = self.rules.classes[usize::from(class)].unit_class == TORPEDO_KIND;
        let fallback = match condition {
            UNIT_TARGET_NO_LONGER_VALID if !torpedo => SELECT_NEW_TARGET,
            _ => crate::death::DYING,
        };
        let group = self.rules.classes[usize::from(class)].behavior_group;
        let table = self.behaviors.and_then(|b| b.tables.get(usize::from(group)));
        let next = table
            .and_then(|t| t.action(crate::behavior::action::ADVANCE).map(|a| (t, a)))
            .and_then(|(t, a)| {
                let mut testing = t.transitions(a).iter();
                testing.find(|r| t.conditions(r).contains(&condition)).map(|r| r.on_true)
            })
            .unwrap_or(fallback);
        assert!(condition == UNIT_NOT_ON_MAP || condition == UNIT_TARGET_NO_LONGER_VALID);
        assert!(next != 0 || table.is_some(), "the fallback names an action");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        next
    }

    /// UnitTargetNoLongerValid for missile shot `at` (0x36b3, `EEUCMissile::EvaluateCondition`
    /// 0060619b: an attack goal whose target is dead or aboard a transport), and what its
    /// script does then (`World::on_advance`): SelectNewTarget's entry (00605e9b) passes the
    /// shot to the transport of a living target and makes a dead one's impact; Dying impacts;
    /// Dead removes it.
    fn missile_target_lost(&mut self, at: usize, torpedo: bool) -> Lost {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        if shot.target == GROUND {
            return Lost::Flies;
        }
        // A target made anew this tick has its new id already, and its goals turn to it only at
        // the tick's end (`crate::unit_swaps`): until then the missile's names the old unit,
        // killed, and its script answers as for any dead target.
        let found = self.unit(shot.target).map(|t| (t.standing(), t.held, t.ferry));
        let (alive, held, ferry) = found.unwrap_or((false, false, crate::transport::Ferry::None));
        let carried = match (held, ferry) {
            (true, crate::transport::Ferry::Carried { transport }) => Some(transport),
            _ => None,
        };
        if alive && carried.is_none() {
            return Lost::Flies;
        }
        assert!(!alive || carried.is_some(), "dead, or aboard a transport");
        let lost = match self.on_advance(self.projectile_of(&shot), UNIT_TARGET_NO_LONGER_VALID) {
            crate::death::DEAD => Lost::Vanishes,
            SELECT_NEW_TARGET if alive => {
                // The script stays in SelectNewTarget for the next update.
                let transport = carried.expect("aboard a transport");
                self.shots[at].target = transport;
                self.shot_retargeted(at, transport);
                self.shots[at].missile.as_mut().expect("a missile").selecting = true;
                Lost::Flies
            }
            _ => Lost::Impacts,
        };
        assert!(lost != Lost::Flies || alive, "only a living target is followed");
        assert!(self.shots[at].target != GROUND, "an attack goal keeps a target");
        assert!(!torpedo || lost != Lost::Flies || self.behaviors.is_some(), "Torpedo's impacts");
        lost
    }

    /// Missile shot `at` lands where it is: on `target` when it struck it, or lost it off the
    /// map ([`World::target_off_map`]), else as a blast on the ground there.
    fn missile_lands(&mut self, at: usize, target: Option<u32>) {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        let missile = shot.missile.expect("a missile");
        self.shots[at].activation = 0;
        // One aboard a transport is struck there: only `TakeDamage`'s alert asks for the map.
        let target = target.filter(|t| self.units()[crate::map::index(*t)].standing());
        let [x, y, _] = missile.position();
        assert!(x.is_finite() && y.is_finite(), "where it lands");
        assert!(target.is_none_or(|t| t < self.unit_count), "a unit of the table");
        self.shot_lands(shot.source, target, (x, y));
        self.leave_remains(at, (x, y), shot.activation);
        assert_eq!(self.shots[at].activation, 0, "landed");
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, reason = "doubles rounded as the stores round")]
mod tests {
    use super::*;

    /// The standard step's seconds.
    const DT: f32 = crate::time::Step::STANDARD.seconds;

    /// A missile at `at`, its rotation `yaw` and `pitch` (`SetOrientationYPR`).
    fn flying(yaw: f32, pitch: f32, at: [f32; 3], speed: f32) -> Missile {
        let mut rows = IDENTITY;
        set_orientation_ypr(&mut rows, yaw, pitch, 0.0);
        (rows[3], rows[7], rows[11]) = (at[0], at[1], at[2]);
        Missile { rows, previous: at, goal: at, speed, boost_milliseconds: 0, selecting: false }
    }

    /// The boost (0054e6ce): a torpedo (acceleration 50, top speed 1.7) reaches its top speed on
    /// its first tick, `50 · 0.05 + 0` held to 1.7, and steps `f32(1.7 · 0.05)` along +y; a
    /// pitched launch climbs by that step times the table's sine of the pitch, the product
    /// stored (the vector `Apply`: `(0·m20 + 0·m22) + step·m21`).
    #[test]
    fn the_boost_steps_along_the_pitched_axis() {
        let mut level = flying(0.0, 0.0, [0.0; 3], 0.0);
        boost(&mut level, 50.0, 1.7, DT);
        assert_eq!(level.speed, 1.7);
        let step = (f64::from(1.7f32) * f64::from(DT)) as f32;
        assert_eq!(level.position(), [0.0, step, 0.0]);
        let pitch = 1.0f32.to_radians();
        let mut climbing = flying(0.0, pitch, [0.0; 3], 1.7);
        boost(&mut climbing, 50.0, 1.7, DT);
        let sine = rts_engine::trig::cos(HALF_PI - pitch);
        let cosine = rts_engine::trig::cos(pitch);
        let [_, y, z] = climbing.position();
        assert_eq!(z, (f64::from(step) * f64::from(sine)) as f32, "the climb");
        assert_eq!(y, (f64::from(step) * f64::from(cosine)) as f32, "the ground step");
        // The ICBM's slow acceleration: 0.2 a second, `f32(0.2 · 0.05)` a tick.
        let mut icbm = flying(0.0, 0.0, [0.0; 3], 0.0);
        boost(&mut icbm, 0.2, 4.7, DT);
        assert_eq!(icbm.speed, (f64::from(0.2f32) * f64::from(DT)) as f32);
    }

    /// Steering straight at the aim point (0054e790): the wanted orientation is the current
    /// one (yaw `UMArcTan2(−0, 1)` = 0, pitch `UMArcCos(−0) − π/2` = 0), so the slerp's step is 1
    /// and its linear branch gives the target back; the cosine of 1 keeps the whole top speed,
    /// which the missile speeds toward by `acceleration · dt`.
    #[test]
    fn steering_straight_ahead_keeps_the_course() {
        let mut ahead = flying(0.0, 0.0, [5.0, 5.0, 1.0], 2.0);
        steer(&mut ahead, [5.0, 15.0, 1.0], (4.0, 2.5, 2.0), DT);
        assert_eq!(ahead.speed, (f64::from(4.0f32) * f64::from(DT) + 2.0) as f32);
        let forward = ahead.forward();
        assert_eq!((forward[0], forward[2]), (0.0, 0.0), "no turn: {forward:?}");
        assert!((forward[1] - 1.0).abs() < 1.0e-6, "{forward:?}");
        let [x, y, z] = ahead.position();
        assert_eq!((x, z), (5.0, 1.0), "straight on");
        assert!((y - (5.0 + 2.2 * DT)).abs() < 1.0e-5, "{y}");
    }

    /// The slerp's step when turning: from straight ahead (the quaternion `(−0, −0, −0, 1)` of
    /// the identity) toward a point due west (yaw π/2, the quaternion `(0, 0, √½, √½)`), the
    /// largest component difference is `z`'s, stored, so `t = f32(0.1 / f32(√½))` for a turn
    /// rate of 2 radians a second; the slerp turns by about `t · π/2`, more than the rate's
    /// 0.1, as the original's does. A missile turning a right angle keeps `1 − (½)²` of its top
    /// speed.
    #[test]
    fn the_slerp_step_is_the_rate_over_the_largest_difference() {
        let current = Quaternion::from_rows(&IDENTITY);
        assert_eq!((current.w, current.z), (1.0, 0.0));
        let mut west = IDENTITY;
        set_orientation_ypr(&mut west, HALF_PI, 0.0, 0.0);
        let wanted = Quaternion::from_rows(&west);
        let turn = (f64::from(2.0f32) * f64::from(DT)) as f32;
        let t = slerp_step(current, wanted, turn);
        assert_eq!(t, (f64::from(turn) / f64::from(wanted.z)) as f32, "{wanted:?}");
        let mut missile = flying(0.0, 0.0, [5.0, 5.0, 0.0], 1.0);
        steer(&mut missile, [-5.0, 5.0, 0.0], (0.0, 1.0, 2.0), DT);
        let forward = missile.forward();
        let yaw = atan2(-forward[0], forward[1]);
        assert!((yaw - t * HALF_PI).abs() < 2.0e-3, "{yaw} against {}", t * HALF_PI);
        let quarter = steered_speed([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.75, (0.0, 1.0), DT);
        assert_eq!(quarter, 0.75, "a right angle keeps three quarters");
        let behind = steered_speed([0.0, -1.0, 0.0], [0.0, 1.0, 0.0], 1.0, (1.0, 1.0), DT);
        assert_eq!(behind, 0.95, "slowing toward a quarter by the acceleration");
    }

    /// A save's words give the flight back; a negative boost or a value that is not finite is
    /// refused.
    #[test]
    fn flights_round_trip_through_words() {
        let missile = Missile { boost_milliseconds: 750, ..flying(0.3, 0.1, [1.0, 2.0, 3.0], 1.5) };
        assert_eq!(Missile::from_words(missile.words()), Some(missile));
        let mut words = missile.words();
        words[19] = u32::MAX;
        assert_eq!(Missile::from_words(words), None, "a negative boost");
        words[19] = 0;
        words[4] = f32::NAN.to_bits();
        assert_eq!(Missile::from_words(words), None, "not a number");
    }

    /// HasHitGround (00605c01) in a world: a missile reaches its goal's point within 1.5 in
    /// three dimensions (2.25 squared, the point at height 0), not 1.5 away on the plane and
    /// 1.2 up; with its boost spent and below the ground plus 0.3 away from its target it is
    /// set on the ground, 0.3 up, level at its yaw, and flies on.
    #[test]
    fn missiles_near_their_goal_stop_following_the_ground() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].range = 9.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].unit_class = MISSILE_KIND;
        fixture.classes[3].maximum_velocity = 1.0;
        let mut world = fixture.world(7);
        let launcher = world.spawn(0, 1, 2.5, 5.5, None).unwrap();
        let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(launcher).unwrap();
        world.strike(at, world.index_of(target).unwrap());
        let missile = world.shots()[0].missile.expect("a missile");
        assert_eq!(missile.goal, [9.5, 5.5, 0.0], "the target's tile centre at height 0");
        let place = |world: &mut World<'_>, at: [f32; 3]| {
            let mut m = world.shots[0].missile.unwrap();
            (m.rows[3], m.rows[7], m.rows[11]) = (at[0], at[1], at[2]);
            world.shots[0].missile = Some(m);
        };
        place(&mut world, [9.5, 7.0, 0.0]);
        assert!(world.missile_hit_ground(0).is_none(), "1.5 away: 2.25, it flies on");
        assert_eq!(world.shots()[0].missile.unwrap().rows[11], 0.0, "not following the ground");
        place(&mut world, [9.5, 6.5, 1.2]);
        assert!(world.missile_hit_ground(0).is_none(), "1 + 1.44 is past 2.25");
        place(&mut world, [5.5, 5.5, 0.2]);
        assert!(world.missile_hit_ground(0).is_none(), "under a unit goal it flies on");
        let followed = world.shots()[0].missile.unwrap();
        assert_eq!(followed.position(), [5.5, 5.5, GROUND_OFFSET], "0.3 above flat ground");
        assert_eq!(followed.rows[9], 0.0, "level");
    }

    /// A Projectile missile (no scripts: Projectile's own) whose target boards a transport
    /// finds it off the map: UnitNotOnMap (the attack goal's hook, 0060b5cb case 0x7e6) comes
    /// before UnitTargetNoLongerValid in Advance and takes it to Dying, so it impacts where it
    /// is at once rather than following the transport. Its boost holds the ground test off,
    /// and the goal is far, so only the lost target answers.
    #[test]
    fn a_missile_whose_target_boards_impacts_where_it_is() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].range = 9.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].unit_class = MISSILE_KIND;
        fixture.classes[3].maximum_velocity = 1.0;
        let mut world = fixture.world(7);
        let launcher = world.spawn(0, 1, 2.5, 5.5, None).unwrap();
        let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
        let transport = world.spawn(1, 1, 9.5, 8.5, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(launcher).unwrap();
        world.strike(at, world.index_of(target).unwrap());
        let mut missile = world.shots[0].missile.expect("a missile");
        missile.boost_milliseconds = 10_000;
        world.shots[0].missile = Some(missile);
        world.missile_turn(0);
        assert_ne!(world.shots[0].activation, 0, "it flies while its target stands");
        let boarded = world.index_of(target).unwrap();
        let full = world.unit(target).unwrap().hit_points;
        let aboard = world.unit_mut(boarded);
        (aboard.held, aboard.ferry) = (true, crate::transport::Ferry::Carried { transport });
        world.rostered(boarded);
        let (shot, missile) = (world.shots[0], world.shots[0].missile.unwrap());
        let aim = world.missile_aim(&shot, &missile);
        assert_eq!((aim[0], aim[1]), (OFF_MAP, OFF_MAP), "steered at its place off the map");
        world.missile_turn(0);
        assert_eq!(world.shots[0].activation, 0, "it impacts");
        let struck = world.unit(target).unwrap().hit_points;
        assert!(struck < full, "on its target, aboard: {struck} of {full}");
        assert_eq!(world.unit(transport).unwrap().hit_points, full, "not on the transport");
        assert_eq!(world.shots[0].target, world.unit(target).unwrap().id, "still its target's");
        assert!(!world.shots[0].missile.unwrap().selecting, "no SelectNewTarget");
    }

    /// A submarine's torpedo (kind 20, top speed 1.7) on a sea whose ground rises above the
    /// water from x = 6: it runs east toward a target on the far shore, kept on the water
    /// (00608ce9), and runs aground where the ground under it meets the water, about x = 5.7
    /// (00608c1a); its blast there hurts the unit standing at the shore but not the target. A
    /// save in flight loads into a world that runs the same.
    #[test]
    fn a_torpedo_runs_aground() {
        extern crate std;
        let mut fixture = sea();
        let mut world = fixture.world(7);
        let submarine = world.spawn(0, 1, 2.5, 6.5, None).unwrap();
        let target = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
        let shore = world.spawn(1, 2, 6.0, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(submarine).unwrap();
        world.unit_mut(at).yaw = -HALF_PI;
        world.strike(at, world.index_of(target).unwrap());
        assert!(world.shots()[0].missile.is_some(), "a torpedo flies as a missile");
        world.step();
        world.step();
        assert!(world.shots()[0].missile.unwrap().position()[2] <= 0.0, "on the water");
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut landed = None;
        for tick in 0..80 {
            world.step();
            if landed.is_none() && world.shots().is_empty() {
                landed = Some(tick);
                // Aground it has a ground goal (00608c1a), so it lies there with its hit points.
                assert_eq!(world.remains().len(), 1, "it lies where it ran aground");
                let whole = world.rules.classes[3].hit_points;
                assert_eq!(world.remains()[0].hit_points.unsigned_abs(), whole, "kept");
            }
        }
        // About 3 tiles at 1.7 a second, from its first tick: about 36 ticks.
        let landed = landed.expect("it ran aground");
        assert!((25..50).contains(&landed), "{landed}");
        let full = world.unit(target).unwrap().hit_points;
        assert!(world.unit(shore).unwrap().hit_points < full, "the blast at the shore");
        let mut other = sea();
        let mut loaded = other.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        for _ in 0..80 {
            loaded.step();
        }
        crate::digest::assert_alike(&loaded, &world);
    }

    /// A missile that comes down to the water under an attack goal is given a ground goal there
    /// (`EEUCMissile::HasHitWater` 00605e0c), so it lies in the water and rots with its hit
    /// points, counted in the checksum, where a torpedo runs on, even over a tile its class may
    /// not enter: its evaluator (00608cae) answers no to ProjectileHitWater. NeoEE's torpedo
    /// flew on over a coast's tile where the port's had landed (late game 92045, tick 8819).
    #[test]
    fn a_missile_in_the_water_lies_there() {
        let cases = [(MISSILE_KIND, false), (MISSILE_KIND, true), (TORPEDO_KIND, false)];
        for (kind, passes) in cases {
            let mut fixture = sea();
            fixture.classes[3].unit_class = kind;
            fixture.classes[3].passes = [passes; crate::map::TILE_CLASS_COUNT];
            let mut world = fixture.world(7);
            let launcher = world.spawn(0, 1, 2.5, 6.5, None).unwrap();
            let target = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let at = world.index_of(launcher).unwrap();
            world.strike(at, world.index_of(target).unwrap());
            world.shots[0].activation = 1;
            let missile = world.shots[0].missile.as_mut().unwrap();
            missile.boost_milliseconds = 0;
            (missile.rows[3], missile.rows[7], missile.rows[11]) = (3.5, 6.5, -0.1);
            missile.previous = missile.position();
            let landing = world.missile_advance(0, kind == TORPEDO_KIND);
            let lands = kind == MISSILE_KIND && !passes;
            assert_eq!(landing, lands.then_some(None), "in the water");
            assert_eq!(world.shots[0].target == GROUND, lands, "a ground goal there");
        }
    }

    /// A missile that dips under the water's height over ground above it, on a tile its class may
    /// not enter, is first set on that ground (HasHitGround 00605c01), and HasHitWater (00605e0c)
    /// reads its place after that: over the water's height, it flies on to its target. NeoEE's
    /// missile 04000b7e flew on to a runway on a shore from (26.06, 51.67, -0.05), where the
    /// port's had landed (state comparison, mixed orders, seed 1202, tick 13,864).
    #[test]
    fn a_missile_dipping_before_a_beach_flies_on() {
        let beach: fn(u32, u32) -> f32 = |_, _| 0.125;
        let water: fn(u32, u32) -> f32 = |_, _| -0.5;
        for (ground, lands) in [(beach, false), (water, true)] {
            let mut fixture = sea();
            fixture.shape(ground);
            fixture.classes[3].unit_class = MISSILE_KIND;
            fixture.classes[3].passes = [false; crate::map::TILE_CLASS_COUNT];
            let mut world = fixture.world(7);
            let launcher = world.spawn(0, 1, 2.5, 6.5, None).unwrap();
            let target = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
            world.set_war(0, 1, true);
            let at = world.index_of(launcher).unwrap();
            world.strike(at, world.index_of(target).unwrap());
            world.shots[0].activation = 1;
            let missile = world.shots[0].missile.as_mut().unwrap();
            missile.boost_milliseconds = 0;
            (missile.rows[3], missile.rows[7], missile.rows[11]) = (3.5, 6.5, -0.05);
            missile.previous = missile.position();
            assert!(world.shot_kept_out(&world.shots[0]), "a tile it may not enter");
            let landing = world.missile_advance(0, false);
            assert_eq!(landing, lands.then_some(None), "over the beach alone it flies");
            assert_eq!(world.shots[0].target == GROUND, lands, "a ground goal in the water");
            let flown = world.shots[0].missile.unwrap().rows[11];
            assert_eq!(flown > 0.0, !lands, "set on the beach's ground: {flown}");
        }
    }

    /// Past the map's edge a torpedo still under the water keeps the map's nearest tile
    /// (`FUN_0063854f`), and one its move brings above it is put back at height 0 by a commit
    /// that takes the floors of its place (00608ce9, 005f043b). NeoEE's torpedo 0500088e of hunt
    /// seed 10010 at (27.298, 13.202), just risen, stood on (27, 13) after tick 28,562, where
    /// the port's stayed on (28, 13); until then both had the nearest.
    #[test]
    fn a_torpedo_put_back_past_the_edge_takes_the_floors_of_its_place() {
        let mut fixture = sea();
        fixture.shape(|_, _| -1.0);
        let mut world = fixture.world(7);
        let submarine = world.spawn(0, 1, 6.5, 6.5, None).unwrap();
        let target = world.spawn(1, 2, 9.5, 6.5, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(submarine).unwrap();
        world.strike(at, world.index_of(target).unwrap());
        world.shots[0].activation = 1;
        assert!(world.map().tile(1, 1).is_none(), "outside the diamond");
        for (height, back) in [(-0.5, false), (-0.001, true)] {
            let mut missile = flying(0.0, 0.2, [1.3, 1.2, height], 1.7);
            missile.boost_milliseconds = 10_000;
            world.shots[0].missile = Some(missile);
            world.missile_update(0, true);
            let shot = world.shots[0];
            let [x, y, z] = shot.missile.unwrap().position();
            assert_eq!(z == 0.0, back, "put back on the water at {z}");
            assert_eq!((x as u32, y as u32), (1, 1), "still past the edge");
            let (column, row) = crate::closest_tile::closest_tile(world.map(), (x, y));
            let nearest = (i32::try_from(column).unwrap(), i32::try_from(row).unwrap());
            assert_ne!(nearest, (1, 1), "a tile of the map");
            assert_eq!(world.shot_tile(&shot), if back { (1, 1) } else { nearest });
        }
    }

    /// A wall's footprint for HasHitGround's offset (00605d3c) is its chain's: aimed at the
    /// head of a chain of three one-tile parts, the tile of the last part holds, from the middle
    /// part the head's too, and a tile beside the chain does not.
    #[test]
    fn a_walls_footprint_is_its_chains() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tile_size = 1;
        let mut world = fixture.world(5);
        let ids = [4.5, 5.5, 6.5].map(|x| world.spawn(1, 1, x, 4.5, None).unwrap());
        let [head, middle, last] = ids.map(|id| world.index_of(id).unwrap());
        world.set_container(middle, Some(head));
        world.set_container(last, Some(middle));
        assert!(world.chain_footprint_holds(head, (6, 4)), "the last part's tile");
        assert!(world.chain_footprint_holds(middle, (4, 4)), "from the head");
        assert!(!world.chain_footprint_holds(last, (7, 4)), "beside the chain");
        let alone = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let alone = world.index_of(alone).unwrap();
        assert!(world.chain_footprint_holds(alone, (8, 8)), "its own tile");
    }

    /// Each missile script's outcome of a lost target and of leaving the map, read from its
    /// Advance as the game's `projectile.tai`, `nuke missile.tai` and `torpedo.tai` write it:
    /// Projectile impacts off the map and selects a new target; Nuke Missile goes to Dead on
    /// both; Torpedo impacts on a lost target. Without scripts, Projectile's (Torpedo's for a
    /// torpedo).
    #[test]
    fn each_missile_script_takes_a_lost_target_its_own_way() {
        const SCRIPTS: [&[u8]; 3] = [
            b"Idle { AlwaysTrue true(Advance) }
              Advance {
                anyof(ProjectileHitUnit,ProjectileHitGround,ProjectileHitWater,UnitNotOnMap) true(Dying)
                UnitTargetNoLongerValid true(SelectNewTarget) }
              SelectNewTarget { NewTargetSelected true(Advance) }",
            b"Idle { AlwaysTrue true(Advance) }
              Advance {
                anyof(ProjectileHitUnit,ProjectileHitGround,ProjectileHitWater) true(Dying)
                anyof(UnitNotOnMap,UnitTargetNoLongerValid) true(Dead) }",
            b"Idle { AlwaysTrue true(Advance) }
              Advance {
                anyof(ProjectileHitUnit,ProjectileHitGround,ProjectileHitWater,UnitTargetNoLongerValid) true(Dying) }",
        ];
        let mut store = [(); 3]
            .map(|()| ([tai::Action::default(); 8], [tai::Transition::default(); 8], [0; 16]));
        let mut at = 0;
        let tables = store.each_mut().map(|(actions, transitions, conditions)| {
            at += 1;
            let storage = tai::Storage { actions, transitions, conditions };
            tai::load(SCRIPTS[at - 1], &mut |_| None, storage).unwrap()
        });
        let mut fixture = sea();
        let unscripted = |world: &World<'_>| {
            let lost = world.on_advance(3, UNIT_TARGET_NO_LONGER_VALID);
            (world.on_advance(2, UNIT_TARGET_NO_LONGER_VALID), lost)
        };
        let world = fixture.world(3);
        assert_eq!(unscripted(&world), (SELECT_NEW_TARGET, crate::death::DYING), "no scripts");
        for (class, group) in [(2usize, 0u16), (4, 1), (3, 2)] {
            fixture.classes[class].behavior_group = group;
        }
        fixture.classes[4].unit_class = MISSILE_KIND;
        let mut world = fixture.world(3);
        world.set_behaviors(crate::behavior::Behaviors { tables: &tables, stances: &[] });
        let both = |class| {
            (
                world.on_advance(class, UNIT_NOT_ON_MAP),
                world.on_advance(class, UNIT_TARGET_NO_LONGER_VALID),
            )
        };
        assert_eq!(both(2), (crate::death::DYING, SELECT_NEW_TARGET), "Projectile");
        assert_eq!(both(4), (crate::death::DEAD, crate::death::DEAD), "Nuke Missile");
        assert_eq!(both(3).1, crate::death::DYING, "Torpedo");
        // A target made anew this tick is a dead one to the missiles in flight at it.
        let launcher = world.spawn(0, 1, 2.5, 5.5, None).unwrap();
        let target = world.spawn(1, 1, 3.5, 8.5, None).unwrap();
        let (from, to) = (world.index_of(launcher).unwrap(), world.index_of(target).unwrap());
        world.strike(from, to);
        world.stats_mut(0, 1).projectile = 4;
        assert_eq!(world.missile_target_lost(0, false), Lost::Flies, "it stands");
        world.added.ticking = true;
        world.upgrade_garrison(to, 2);
        assert!(world.unit(target).is_none(), "under a new id");
        assert_eq!(world.missile_target_lost(0, false), Lost::Vanishes, "a nuke goes to Dead");
        world.stats_mut(0, 1).projectile = 3;
        assert_eq!(world.missile_target_lost(0, true), Lost::Impacts, "a torpedo to Dying");
    }

    /// A launcher that takes the ground's tilt (`class+0x5f3`) launches from its tilted
    /// transformation (`LaunchProjectile_0062028b` starts from `+0x130`): on a slope rising
    /// along +y, facing up it and aiming straight ahead, the spawn's forward axis climbs as its
    /// placement's does; the same launcher untilted launches level.
    #[test]
    fn a_tilted_launcher_launches_tilted() {
        let climb = |tilts: (bool, bool)| {
            let mut fixture = crate::world::tests::Fixture::new();
            #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
            fixture.shape(|_, y| y as f32 * 0.5);
            fixture.classes[1].tilts = tilts;
            let mut world = fixture.world(3);
            let launcher = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let unit = *world.unit(launcher).unwrap();
            let rows = world.spawn_rows(&unit, [5.5, 12.5, 0.0]);
            let placed = apply_vector(&world.placement(&unit), [0.0, 1.0, 0.0]);
            (apply_vector(&rows, [0.0, 1.0, 0.0])[2], placed[2])
        };
        let (tilted, placed) = climb((true, false));
        assert!(tilted > 0.3, "it climbs with the slope: {tilted}");
        assert!((tilted - placed).abs() < 1.0e-3, "as its placement: {placed}");
        assert_eq!(climb((false, false)).0, 0.0, "untilted, level");
    }

    /// An arrow's course is read back from the transformation it appears with
    /// (`LaunchProjectile_0062028b`, 00607e2b): from a soldier, the soldier's own turned by what
    /// is missing to the aim point, which keeps the tables' steps of the soldier's yaw; from a
    /// building, level toward the aim point whatever way the building faces.
    #[test]
    fn an_arrows_course_comes_through_its_launchers_yaw() {
        let course = |kind: i32, yaw: f32, aim: [f32; 3]| {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].unit_class = kind;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].unit_class = 9;
            let mut world = fixture.world(3);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).yaw = yaw;
            let unit = *world.unit(id).unwrap();
            let flight = world.ballistic_flight(&unit, aim, (9.0, 9.8, false));
            let forward = apply_vector(&world.spawn_rows(&unit, aim), [0.0, 1.0, 0.0]);
            assert_eq!(flight.yaw, atan2(-forward[0], forward[1]), "read back");
            flight.yaw
        };
        let mut differing = 0;
        for step in 0..40u8 {
            let aim = [8.5 + f32::from(step) * 0.037, 9.5, 0.0];
            let (one, other) = (course(1, 0.3, aim), course(1, 1.7, aim));
            assert!((one - other).abs() < 2.0e-3, "toward the same point");
            differing += u32::from(one != other);
            assert_eq!(course(LEVEL_KIND, 0.3, aim), course(LEVEL_KIND, 1.7, aim), "a tower");
        }
        assert!(differing > 0, "the soldier's facing shows in the course");
    }

    /// The sea of [`a_torpedo_runs_aground`] and its classes: a submarine (1) firing torpedoes
    /// (3), with a blast of half a tile (the launcher's reach, `notes/combat.md` 1.6).
    fn sea() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.shape(|x, _| if x >= 6 { 0.5 } else { -1.0 });
        fixture.classes[1].area_effect = 0.5;
        fixture.classes[1].range = 9.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].unit_class = TORPEDO_KIND;
        fixture.classes[3].maximum_velocity = 1.7;
        fixture.classes[3].acceleration = 50.0;
        fixture.classes[3].maximum_angular_velocity = 0.436;
        fixture
    }
}
