//! Ballistic projectiles in flight (`EEUCProjectile`, unit classes 9 and 11; `notes/combat.md`
//! 2.5.2): arrows, shells and bombs flown turn by turn along their arc, landing on what they
//! cross, on the ground or in the water.
//!
//! **Launch** (`LaunchProjectile_0062028b`, `EEUCProjectile::InitializeFlight` 00607e2b). The
//! projectile appears at the launcher's muzzle: the muzzle tag point's offset times the stats'
//! model scale (`stats+0x98`), through the launcher's transformation. A building's
//! faces the aim point (the difference normalized, `UMArcTan2(−x, y)`); any other launcher's is
//! the launcher's transformation turned by that facing less the yaw read back from it
//! (`Revolve`, `World::spawn_rows`); a bomb keeps the launcher's. The flight's yaw is read back
//! from the projectile's forward axis (`UMArcTan2`). The launch
//! angle solves the arc from the muzzle to the aim point ([`crate::shots::launch_angle`]), 45°
//! when nothing reaches, and the launch speed is the launcher's (`stats+0xc0`).
//!
//! **Flight** (`EEPMProjectile::UpdateMovement` 00550695). Each update the projectile stands at
//! the launch point plus, turned by the yaw, `(0, v·cosθ·t, v·sinθ·t − t²·g·½)`, `t` the
//! flight's milliseconds (`+0x28c`) times 0.001 and `g` the projectile class's acceleration;
//! the place before the move is kept (`+0x118`) as the start of the step.
//!
//! **A turn** (`TickUnit_00547e0e`, as any unit's): first the script's transitions
//! (`RunGoalAcquisition_005f0f7e`), at the place and facing the turn before left, then the
//! class's update (`EEUCProjectile::UpdateUnit` 0060811b): the move, then the milliseconds grow
//! by the tick's. So its first turn tests it at the muzzle and its first move keeps it there,
//! and a hit is found the turn after the move that reaches it. Its slot 46 (`+0xb8`), which the
//! port took for the script until 2026-12-20, is the missile's effect timer: every arrow struck
//! a tick early (neoee-31, tick 1071).
//!
//! The first turn's step runs from the muzzle to where the class made the projectile:
//! `CreateUnitAtTile` (0061ed60) puts it at the centre of the muzzle's tile on the ground, where
//! `InitializeUnit` (00607dae) takes `+0x118`, before the launch sets its transformation
//! ([`World::projectile_origin`]).
//!
//! **Landing** (`projectile.tai`'s Advance: ProjectileHitUnit, ProjectileHitGround,
//! ProjectileHitWater, UnitNotOnMap, in that order, then UnitTargetNoLongerValid):
//! - *A unit crossed* (`FindReplacementTargetNearOldTarget_0061f6a4`, from
//!   `EEUCProjectile::EvaluateCondition` 00607f80 condition 14000): first the target of its
//!   attack goal, then the units of its grid cell in turn (targetable, not the launcher, of a
//!   player its owner is at war with, alive, not a projectile, not a building unless the
//!   projectile is a bomb, not object 315), each first within the sum of the two model scales
//!   of the projectile's place, then struck by its step. The one found becomes its target, and
//!   it lands on it.
//! - *The ground* (`EEUCProjectile::HasHitGround` 006078f9): unless it is a bomb launched 3.0 or
//!   more high still in its first second, it lands when it is at or below the ground under it:
//!   on its target when the target is a building or a wall whose footprint holds the
//!   projectile's tile, otherwise as a blast on the ground, which hurts by splash only. A blast
//!   on the ground or the water first takes a ground goal in place of the target's, so the
//!   projectile's remains lie there (`crate::remains`).
//! - *The water* (`EEUCProjectile::HasHitWater` 00607a5c): past its first second (a bomb at
//!   once), at height 0 or below over terrain its class may not enter, a blast there.
//! - A target that died or boarded a transport sends it to SelectNewTarget
//!   (`EEUCProjectile::EnterAction` 00607b11): a dead target leaves a ground goal on its tile, a
//!   carried one passes the shot to its transport. The script returns to Advance on the next
//!   update (NewTargetSelected, 14004, always true), so that update tests no landing.
//!
//! With the models (`crate::models`), the muzzle is the launcher's weapon mount, the aim point
//! the target's attack tag point (`GetAimPoint_00633413`), and the hit test the engine's
//! physical models (`crate::struck`). Without them **[port]**: the muzzle is the default offset
//! `(0, 0, 0.5)` times the model scale; a unit's aim point is its position raised by half its
//! model scale; a unit is struck when the step passes within half its model scale of that aim
//! point; and the grid cell searched is the port's (`crate::lookup`, units within
//! [`CELL_REACH`] in slot order), with no walls. A flight still going after a minute lands
//! where it is **[port]**.

use crate::scalar::{X87, atan2, cos, sin};
use crate::shots::{GROUND, Shot};
use crate::turrets::Rows;
use crate::units::Unit;
use crate::world::World;

/// The unit class of dropped projectiles, the bombs (`class+0x4b4` 0xb).
pub const BOMB_KIND: i32 = 11;
/// The launch height from which a thrown projectile ignores the ground for its first second
/// (`DAT_00831948`).
const HIGH_LAUNCH: f32 = 3.0;
/// The milliseconds of that first second (`param_2[0xa3] < 0x3e9`).
const FIRST_SECOND_MS: i32 = 1000;
/// The default muzzle height in model units, when a model has no muzzle tag point
/// (`LaunchProjectile_0062028b`, `local_20 = 0.5`).
const MUZZLE_HEIGHT: f32 = 0.5;
/// Milliseconds to seconds (`DAT_00826808`).
const MILLISECOND: f32 = 0.001;
/// The unit classes a thrown projectile passes through: buildings but the kind 25
/// (`0061f6a4`: 2, 0x13, 0x18 and 0x1d).
const PASSED_KINDS: [i32; 4] = [2, 19, 24, 29];
/// The object no projectile strikes in passing (`class+0x4b8 != 0x13b`).
const UNSTRUCK_OBJECT: u16 = 315;
/// How far from the projectile the port looks for units it may cross **[port: the original
/// walks its grid cell]**: beyond the largest sum of two model scales in the install.
const CELL_REACH: f32 = 4.0;

/// Words a flight takes in a save.
pub const BALLISTIC_WORDS: usize = 23;

const _: () = assert!(HIGH_LAUNCH > 0.0 && FIRST_SECOND_MS > 0);
const _: () = assert!(CELL_REACH > MUZZLE_HEIGHT);

/// A ballistic projectile's flight: where it was launched from (`+0x10c`), its yaw (`+0x188`)
/// and launch angle (`+0x18c`), its launch speed, its transformation as its last move left it
/// (`+0x130`), where it was before that (`+0x118`), the milliseconds it has flown (`+0x28c`),
/// and whether its script is in SelectNewTarget.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ballistic {
    pub launch: [f32; 3],
    pub yaw: f32,
    pub angle: f32,
    pub speed: f32,
    pub rows: Rows,
    pub previous: [f32; 3],
    pub elapsed_milliseconds: i32,
    pub selecting: bool,
}

impl Ballistic {
    /// Where it is.
    pub fn at(&self) -> [f32; 3] {
        let at = rts_engine::transformation::position(&self.rows);
        assert_eq!(at[0].to_bits(), self.rows[3].to_bits(), "the rows' translation");
        at
    }

    /// Its values as words, in the order a save writes them.
    pub fn words(&self) -> [u32; BALLISTIC_WORDS] {
        let mut words = [0u32; BALLISTIC_WORDS];
        let course = [self.yaw, self.angle, self.speed];
        let floats = self.launch.iter().chain(&course).chain(&self.rows).chain(&self.previous);
        for (word, value) in words.iter_mut().zip(floats) {
            *word = value.to_bits();
        }
        words[21] = u32::from_ne_bytes(self.elapsed_milliseconds.to_ne_bytes());
        words[22] = u32::from(self.selecting);
        assert_eq!(words[0], self.launch[0].to_bits(), "the launch point first");
        assert_eq!(words[20], self.previous[2].to_bits(), "then every float");
        words
    }

    /// The flight [`Ballistic::words`] wrote, if every value is a finite number, the count is
    /// not negative and the flag a flag.
    pub fn from_words(words: [u32; BALLISTIC_WORDS]) -> Option<Ballistic> {
        let float = |at: usize| f32::from_bits(words[at]);
        let elapsed = i32::from_ne_bytes(words[21].to_ne_bytes());
        if (0..21).any(|at| !float(at).is_finite()) || elapsed < 0 || words[22] > 1 {
            return None;
        }
        let flight = Ballistic {
            launch: [float(0), float(1), float(2)],
            yaw: float(3),
            angle: float(4),
            speed: float(5),
            rows: core::array::from_fn(|at| float(6 + at)),
            previous: [float(18), float(19), float(20)],
            elapsed_milliseconds: elapsed,
            selecting: words[22] == 1,
        };
        assert!(flight.rows.iter().all(|v| v.is_finite()), "checked above");
        assert_eq!(flight.words(), words, "the same words back");
        Some(flight)
    }

    /// The flight of the fourteen words saves held before version 270, its transformation only
    /// as a place: it takes its launch angle until its next move turns it.
    pub fn from_old_words(old: [u32; 14]) -> Option<Ballistic> {
        let float = |at: usize| f32::from_bits(old[at]);
        if !(0..12).all(|at| float(at).is_finite()) {
            return None;
        }
        let rows = crate::models::oriented(float(3), float(4), 0.0, [6, 7, 8].map(float));
        let mut words = [0u32; BALLISTIC_WORDS];
        words[..6].copy_from_slice(&old[..6]);
        for (word, value) in words[6..18].iter_mut().zip(&rows) {
            *word = value.to_bits();
        }
        words[18..].copy_from_slice(&old[9..]);
        assert_eq!(words[22], old[13], "the flag last");
        assert_eq!(words[18], old[9], "the place before after the rows");
        Ballistic::from_words(words)
    }
}

/// Where a flight stands after `flight.elapsed_milliseconds` (`EEPMProjectile::UpdateMovement`
/// 00550695), `gravity` the projectile class's acceleration (`class+0x438`). In the original's
/// order: `t` is the milliseconds times 0.001 stored; `v·cosθ·t` and `v·sinθ·t − t·t·g·0.5`, each
/// on the stack to its one store (005507b5 to 005507dc: both velocities are stored with `fst` for
/// the pitch and go on unrounded); the offset `(0, forward, up)` turned
/// by `SetOrientationYPR(yaw, 0, 0)` as a vector (`GETransformation::Apply`, each component
/// stored) and added to the launch point (`GE3DPoint::operator+=`).
pub fn position(flight: &Ballistic, gravity: f32) -> [f32; 3] {
    assert!(flight.elapsed_milliseconds >= 0, "a flight counts up");
    assert!(gravity.is_finite() && flight.speed.is_finite(), "a weight and a speed");
    #[allow(clippy::cast_precision_loss, reason = "fild of a count of milliseconds")]
    let t = (X87::load(flight.elapsed_milliseconds as f32) * MILLISECOND).store();
    let (cosine, sine) = (cos(flight.angle), sin(flight.angle));
    let forward = (X87::load(flight.speed) * cosine * t).store();
    let up = (X87::load(flight.speed) * sine * t - X87::load(t) * t * gravity * 0.5).store();
    let turn = crate::turrets::level(flight.yaw, (0.0, 0.0));
    let offset = crate::turrets::apply(&turn, [0.0, forward, up], false);
    let at = [0, 1, 2].map(|axis| flight.launch[axis] + offset[axis]);
    assert!(at.iter().all(|v| v.is_finite()), "a place in the air");
    at
}

/// What a flight leaves its projectile with where it struck: its transformation and its speed `+0x238`, which `InitializeFlight` (00607e2b, a bomb's 00600888) sets to
/// `UMCos(angle)` times the launch speed, stored, and the flight never changes. An explosion's
/// is 0.
pub fn struck(flight: &Ballistic) -> (Rows, f32) {
    let speed = (X87::load(cos(flight.angle)) * flight.speed).store();
    assert!(speed.abs() <= flight.speed.abs(), "the level share of the speed");
    assert!(flight.rows.iter().all(|v| v.is_finite()), "where it struck");
    (flight.rows, speed)
}

/// The pitch a flight's model takes after `flight.elapsed_milliseconds` (the end of
/// `EEPMProjectile::UpdateMovement` 00550695): its velocity `(0, v·cosθ, v·sinθ − t·g)`, each
/// stored, normalized (`GEVector::Normalize`, `lle` 10001a71: the double root of
/// `(x² + y²) + z²`, a zero vector within 1e-4 of 0, else each component times the
/// reciprocal, stored), then `UMArcCos(−z) − π/2`, stored.
pub fn pitch(flight: &Ballistic, gravity: f32) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "fild of a count of milliseconds")]
    let t = (X87::load(flight.elapsed_milliseconds as f32) * MILLISECOND).store();
    let level = (X87::load(flight.speed) * cos(flight.angle)).store();
    let rising = (X87::load(flight.speed) * sin(flight.angle)).store();
    let vertical = (X87::load(rising) - X87::load(t) * gravity).store();
    let squared = X87::load(0.0) * 0.0 + X87::load(level) * level + X87::load(vertical) * vertical;
    let length = X87::load_double(squared.double()).sqrt();
    let near = f64::from(f32::from_bits(0x38d1_b717));
    let z = if (-near..=near).contains(&length.double()) {
        0.0
    } else {
        ((X87::load(1.0) / length) * vertical).store()
    };
    let pitch = (rts_engine::trig::arc_cos(-z) - crate::scalar::HALF_PI).store();
    assert!(pitch.abs() <= crate::scalar::HALF_PI + 1.0e-5, "at most straight up or down");
    assert!(t >= 0.0, "a flight counts up");
    pitch
}

/// Whether the step from `from` to `to` passes within `radius` of `centre` **[port: the stand-in
/// for `GEPhysicalModel::Intersects`]**: the nearest point of the segment, by its parameter
/// held to `[0, 1]`, in double precision.
pub fn step_strikes(from: [f32; 3], to: [f32; 3], centre: [f32; 3], radius: f32) -> bool {
    assert!(radius >= 0.0, "a radius");
    let d = [0, 1, 2].map(|axis| f64::from(to[axis]) - f64::from(from[axis]));
    let w = [0, 1, 2].map(|axis| f64::from(centre[axis]) - f64::from(from[axis]));
    let length = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let along = if length > 0.0 {
        ((w[0] * d[0] + w[1] * d[1] + w[2] * d[2]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let gap = [0, 1, 2].map(|axis| w[axis] - d[axis] * along);
    let squared = gap[0] * gap[0] + gap[1] * gap[1] + gap[2] * gap[2];
    assert!((0.0..=1.0).contains(&along), "a point of the step");
    squared <= f64::from(radius) * f64::from(radius)
}

/// What an update of a flight in Advance ends in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    /// On this unit.
    Unit(u32),
    /// As a blast where it is.
    Blast,
}

impl World<'_> {
    /// A unit's aim point: `GetAimPoint_00633413` with the models (`crate::models`); without
    /// them **[port]**, its position raised by half its model scale.
    pub(crate) fn struck_point(&self, unit: &Unit) -> [f32; 3] {
        if let Some(point) = self.modelled_aim_point(unit) {
            return point;
        }
        let scale = self.class_of(unit).model_scale;
        let raised = (X87::load(MUZZLE_HEIGHT) * scale).store();
        let point = [unit.x, unit.y, unit.z + raised];
        assert!(raised >= 0.0, "above its feet");
        assert!(point.iter().all(|v| v.is_finite()), "a point");
        point
    }

    /// The flight a ballistic projectile starts from `attacker` toward `aim`
    /// (`LaunchProjectile_0062028b`, `EEUCProjectile::InitializeFlight` 00607e2b), launched at
    /// `speed` with the projectile class's `gravity`; the higher arc when `high`.
    pub(crate) fn ballistic_flight(
        &self,
        attacker: &Unit,
        aim: [f32; 3],
        (speed, gravity, high): (f32, f32, bool),
    ) -> Ballistic {
        assert!(speed > 0.0 && gravity > 0.0, "a thrown or dropped projectile");
        let class = self.class_of(attacker);
        let shell = self.rules.classes[crate::map::index(u32::try_from(class.projectile).unwrap())];
        // The muzzle: its weapon mount with the models (`World::muzzle`); without them, the
        // default (0, 0, 0.5) times the model scale, through the launcher as a point.
        let launch = self.muzzle(attacker).unwrap_or_else(|| {
            let lift = (X87::load(MUZZLE_HEIGHT) * class.model_scale).store();
            let mut body = crate::turrets::level(attacker.yaw, (attacker.x, attacker.y));
            body[11] = attacker.z;
            crate::turrets::apply(&body, [0.0, 0.0, lift], true)
        });
        let distance = crate::motion::waypoint_distance((launch[0], launch[1]), (aim[0], aim[1]));
        let rise = X87::load(aim[2]) - launch[2];
        let (yaw, angle, speed) = if shell.unit_class == BOMB_KIND {
            self.bomb_release(attacker, speed)
        } else {
            let angle = crate::shots::launch_angle(gravity, speed, distance, rise, high)
                .unwrap_or(core::f32::consts::FRAC_PI_4);
            // Its facing, read back from the transformation it appears with: the barrel's from a
            // turret (00623a53), level toward the aim point from a building, and from any other
            // launcher its own turned by what is missing (`Revolve`), so the tables' steps of
            // the launcher's yaw stay in the arrow's course.
            let rows = self.spawn_rows(attacker, aim);
            let forward = crate::turrets::apply(&rows, [0.0, 1.0, 0.0], false);
            (atan2(-forward[0], forward[1]), angle, speed)
        };
        let flight = Ballistic {
            launch,
            yaw,
            angle,
            speed,
            // `InitializeFlight` ends with `SetOrientationYPR(yaw, angle, 0)`.
            rows: crate::models::oriented(yaw, angle, 0.0, launch),
            previous: self.made_at(attacker, launch),
            elapsed_milliseconds: 0,
            selecting: false,
        };
        assert!(yaw.abs() <= crate::scalar::PI, "a heading");
        assert!(angle.is_finite(), "an arc");
        flight
    }

    /// Where the projectile `attacker` launches at `muzzle` is made, the place it keeps as the
    /// one before its first move. A turret makes it with its transformation, at the muzzle
    /// (`LaunchProjectileUnitFromTurret_00623a53`, the class's slot 13, `CreateUnit` 0061eb9d);
    /// any other launcher on the muzzle's tile ([`World::projectile_origin`]), so only its shots
    /// strike what stands between that tile's centre and the muzzle.
    pub(crate) fn made_at(&self, attacker: &Unit, muzzle: [f32; 3]) -> [f32; 3] {
        assert!(muzzle.iter().all(|v| v.is_finite()), "a muzzle");
        if self.turret_rows(attacker).is_some() {
            return muzzle;
        }
        let made = self.projectile_origin((muzzle[0], muzzle[1]));
        assert!(made.iter().all(|v| v.is_finite()), "a place");
        made
    }

    /// Where the class makes a projectile launched from `point` (`LaunchProjectile_0062028b`
    /// asks `CreateUnitAtTile` 0061ed60 for the tile under the muzzle, the map's nearest for one
    /// off it): the tile's centre on the ground, which `InitializeUnit` (00607dae, a missile's
    /// 00606093) keeps as the place before the first move.
    pub(crate) fn projectile_origin(&self, point: (f32, f32)) -> [f32; 3] {
        let tile = self.waypoint_tile(point);
        let (x, y) = (f32::from(tile.0) + 0.5, f32::from(tile.1) + 0.5);
        let ground = self.map().height_at(x, y).unwrap_or(0.0);
        assert!(x > 0.0 && y > 0.0, "a tile of the map");
        assert!(ground.is_finite(), "a height");
        [x, y, ground]
    }

    /// A bomb's start (`EEUCBomb::InitializeFlight` 00600888): from the dropper's
    /// transformation (the projectile's own copy of it, `World::placement`), the forward axis
    /// `(0, 1, 0)` through its rotation gives the heading `UMArcTan2(−x, y)` and the pitch
    /// `UMArcCos(−z) − π/2` (`DAT_00825984`), each stored, a pitch above 0 taken as 0, so a bomb
    /// never leaves climbing. The flight's speed is the dropper's launch speed (stats `+0xc0`)
    /// whole, which `UpdateMovement` (00550695) reads there and multiplies by the cosine of the
    /// pitch itself; what `SetSpeed` keeps, that product, only its sinking reads ([`struck`]).
    /// No arc is solved: it falls from the dropper's course.
    fn bomb_release(&self, attacker: &Unit, launch_speed: f32) -> (f32, f32, f32) {
        assert!(launch_speed > 0.0, "a dropper's launch speed");
        let rows = self.placement(attacker);
        let forward = rts_engine::transformation::apply_vector(&rows, [0.0, 1.0, 0.0]);
        let yaw = rts_engine::trig::arc_tan2(-forward[0], forward[1]).store();
        let pitch = rts_engine::trig::arc_cos(-forward[2]) - crate::scalar::HALF_PI;
        let angle = if pitch > 0.0 { 0.0 } else { pitch.store() };
        assert!(angle <= 0.0, "never climbing");
        assert!(yaw.abs() <= crate::scalar::PI, "a heading");
        (yaw, angle, launch_speed)
    }

    /// Ballistic shot `at`'s turn (`TickUnit_00547e0e`): its script runs (Advance or
    /// SelectNewTarget), then its update (`EEUCProjectile::UpdateUnit` 0060811b) moves it and
    /// its milliseconds grow by the tick's.
    pub(crate) fn ballistic_turn(&mut self, at: usize) {
        let shot = self.shots[at];
        let Some(mut flight) = shot.ballistic else { return };
        assert!(shot.activation != 0, "a projectile in flight");
        if flight.selecting {
            // NewTargetSelected (14004) is always true: back to Advance for the next update.
            flight.selecting = false;
        } else if let Some(landing) = self.projectile_advance(at, &flight) {
            let target = match landing {
                Landing::Unit(index) => Some(index),
                Landing::Blast => None,
            };
            self.ballistic_lands(at, target);
            return;
        } else if self.target_no_longer_valid(at) {
            flight.selecting = true;
        }
        // A flight past a minute lands where it is [port].
        if self.tick() >= shot.due {
            self.ballistic_lands(at, None);
            return;
        }
        let gravity = self.rules.classes[usize::from(self.projectile_class(&shot))].acceleration;
        flight.previous = flight.at();
        // The movement alone reads the speed anew; the body's own (`+0x238`) stays the launch's.
        let now = Ballistic { speed: self.current_launch_speed(&shot, flight.speed), ..flight };
        let place = position(&now, gravity);
        flight.rows = crate::models::oriented(flight.yaw, pitch(&now, gravity), 0.0, place);
        // The step's whole milliseconds (`+0xa4`), 1 when they round to 0 (`0060811b`).
        let step = self.step_milliseconds_signed();
        flight.elapsed_milliseconds += if step == 0 { 1 } else { step };
        self.shots[at].ballistic = Some(flight);
        // The move commits its tile, which may resort it on the world's list.
        self.projectile_moved(shot.list_place, self.shot_tile(&self.shots[at]));
        assert!(flight.elapsed_milliseconds > 0, "time flies");
    }

    /// The speed shot `shot` flies at this update: `EEPMProjectile::UpdateMovement` (0055074c to
    /// 005507a7) reads the launch speed of its owner's stats for the launcher's class (`+0xc0`)
    /// every time, and `SetRange_0062814d` writes it anew when an upgrade changes the range, so
    /// the arrows in the air change with it. An explosion, its own launcher, and a class of no
    /// range keep `speed`.
    fn current_launch_speed(&self, shot: &Shot, speed: f32) -> f32 {
        let projectile = self.projectile_class(shot);
        let range = self.kind(shot.source.owner, shot.source.class).range;
        assert!(speed.is_finite(), "a speed");
        if projectile == shot.source.class || range <= 0.0 {
            return speed;
        }
        let shell = &self.rules.classes[usize::from(projectile)];
        crate::shots::class_launch_speed(shell, range)
    }

    /// The projectile class shot `shot`'s launcher fires, as its owner has it; an explosion
    /// ([`World::explode`]) is its own source and its own projectile (`FUN_006238f3` sets
    /// the launcher `+0x1c0` to its own class).
    pub(crate) fn projectile_class(&self, shot: &Shot) -> u16 {
        if shot.projectile != 0 && shot.projectile == shot.source.class {
            assert!(usize::from(shot.projectile) < self.rules.classes.len(), "a class");
            return shot.projectile;
        }
        let projectile = self.kind(shot.source.owner, shot.source.class).projectile;
        let class = u16::try_from(projectile).expect("a projectile class");
        assert!(usize::from(class) < self.rules.classes.len(), "a class of the rules");
        assert!(class > 0, "a projectile");
        class
    }

    /// Advance's transitions that end the flight, in the script's order: a unit crossed, the
    /// ground, the water, its target off the map.
    fn projectile_advance(&mut self, at: usize, flight: &Ballistic) -> Option<Landing> {
        assert!(at < self.shot_count, "a live shot");
        if self.strikes_replaced(at, &flight.rows, flight.previous) {
            return Some(Landing::Blast);
        }
        if let Some(index) = self.crossed_unit(at, &flight.rows, flight.previous) {
            // A goal on it only when its class may be a target (0060804b); else the projectile
            // ends with the goal it had.
            let unit = self.units()[crate::map::index(index)];
            let goal = crate::struck::targetable(self.class_of(&unit).unit_class, unit.class);
            let on = if goal { self.crossed_goal(at, index, flight.at()) } else { index };
            return Some(Landing::Unit(on));
        }
        let place = flight.at();
        let ground = self.ground_met(at, place);
        if let Some(landing) = self.hit_ground(at, flight, ground) {
            if landing == Landing::Blast {
                self.ground_goal(at);
            }
            return Some(landing);
        }
        if self.hit_water(at, flight) {
            self.ground_goal(at);
            return Some(Landing::Blast);
        }
        // UnitNotOnMap (2022): answered by the attack goal's hook alone (0060b5cb case 0x7e6),
        // its target's tile at −10000, so the target is off the map (carried, garrisoned,
        // `LoadOccupant_005e8715` takes it off); under a ground goal false. The projectile dies
        // where it is and strikes the target wherever that is ([`World::target_off_map`]).
        if let Some(index) = self.target_off_map(&self.shots[at]) {
            return Some(Landing::Unit(index));
        }
        assert!(self.shots[at].activation != 0, "still in flight");
        None
    }

    /// The ground shot `at` meets at `place` (006078f9): the mesh's on the map; past its edge
    /// the lowest corner (`RTSTile+0x10`) of the tile it counts on, the map's nearest, so it
    /// flies on until it has fallen that far.
    fn ground_met(&self, at: usize, place: [f32; 3]) -> f32 {
        assert!(at < self.shot_count, "a live shot");
        if self.tile_over((place[0], place[1])).is_some() {
            return self.ground_under(place);
        }
        let ground = self
            .nearest_tile((place[0], place[1]))
            .map_or(place[2], |(x, y)| self.map().lowest(x, y));
        assert!(ground.is_finite(), "a height");
        ground
    }

    /// The attack-ground goal shot `at` is given where it meets the ground or the water
    /// (`PushUnitGoal_005f05bd` from 006078f9 and 00607a5c; a missile's from 00605e0c, in the
    /// water, and a torpedo's from 00608c1a, aground): it takes the place of the goal on its
    /// target, so what is left of the shot dies and rots there as any ground shot's does
    /// (`crate::remains`), counted in the checksum until it is gone (neoee-31, tick 8078).
    pub(crate) fn ground_goal(&mut self, at: usize) {
        assert!(at < self.shot_count, "a live shot");
        self.shot_grounded(at);
        assert_eq!(self.shots[at].target, GROUND, "a ground goal");
    }

    /// ProjectileHitUnit (`FindReplacementTargetNearOldTarget_0061f6a4`): the unit the step of
    /// shot `at`'s projectile strikes, at `rows` after its move from `previous`, its goal's
    /// target first, then the units near it; the one found becomes the shot's target. A
    /// missile's (`EEUCMissile::EvaluateCondition` 0060619b, 14000) is the same search.
    pub(crate) fn crossed_unit(
        &mut self,
        at: usize,
        rows: &Rows,
        previous: [f32; 3],
    ) -> Option<u32> {
        // With the models, the original's test (`crate::struck`); without, the stand-in below.
        if let Some(found) = self.struck_unit(at, rows, previous) {
            return found;
        }
        let step = (previous, [rows[3], rows[7], rows[11]]);
        let shot = self.shots[at];
        let projectile = self.projectile_class(&shot);
        let shell = self.kind(shot.source.owner, projectile);
        let (own_scale, bomb) = (shell.model_scale, shell.unit_class == BOMB_KIND);
        if let Some(target) = self.index_of(shot.target).filter(|_| shot.target != GROUND) {
            let unit = self.units()[crate::map::index(target)];
            if !unit.held && self.strikes(step, &unit, own_scale) {
                return Some(target);
            }
        }
        let point = (step.1[0], step.1[1]);
        let mut found = [0u32; crate::lookup::NEAR_MAX];
        let rectangle = crate::lookup::around(point, CELL_REACH);
        // With more units about than the buffer holds, every slot in the same order, those the
        // search would list.
        let near = self.near((rectangle, rectangle), &mut found, |_, _| true);
        let places = near.map_or(self.unit_count, |count| u32::try_from(count).expect("a few"));
        for place in 0..places {
            let index = if near.is_some() { found[crate::map::index(place)] } else { place };
            if near.is_none() && !self.near_visits(index, rectangle) {
                continue;
            }
            let unit = self.units()[crate::map::index(index)];
            if !self.may_be_struck(&shot, &unit, bomb) {
                continue;
            }
            if self.strikes(step, &unit, own_scale) {
                self.shots[at].target = unit.id;
                assert!(unit.alive, "only the living are struck");
                return Some(index);
            }
        }
        None
    }

    /// Whether a unit of the projectile's grid cell may be struck in passing (`0061f6a4`).
    fn may_be_struck(&self, shot: &Shot, unit: &Unit, bomb: bool) -> bool {
        let class = self.class_of(unit);
        // One made in this tick is in no cell until its end (`World::place_queued_units`).
        let filed = unit.alive && unit.listed != 0;
        if class.combat_type.is_none() || unit.id == shot.source.id || !filed {
            return false;
        }
        // A frozen unit (`+0x33b`) is struck as any other: 0061f6a4 does not test it, and only
        // its `TakeDamage` (006172bc) takes nothing (`World::harm`).
        if unit.held || unit.owner == shot.source.owner {
            return false;
        }
        // `class+0x620`, set for the projectiles' own classes (9, 11, 12 and 20).
        let projectile = matches!(class.unit_class, 9 | 11 | 12 | 20);
        assert!(unit.alive && unit.owner != shot.source.owner, "a living unit of another");
        let passed = !bomb && PASSED_KINDS.contains(&class.unit_class);
        // One standing with no hit points is passed by: 0061f6a4 asks for more than 0 of
        // any but a wall, and a wall without any lets the projectile through (its slot 18, 005ec317).
        let may = self.at_war(shot.source.owner, unit.owner)
            && unit.hit_points > 0
            && !projectile
            && !passed
            && unit.class != UNSTRUCK_OBJECT;
        assert!(!may || unit.hit_points > 0, "a living unit");
        may
    }

    /// Whether the step `(previous, at)` strikes `unit`: within the sum of the two model scales
    /// of its position (the original's first test, `DistanceToSquared` against the square of
    /// the sum on the stack), then the step within half its model scale of its aim point
    /// **[port]**.
    pub(crate) fn strikes(
        &self,
        (previous, at): ([f32; 3], [f32; 3]),
        unit: &Unit,
        own_scale: f32,
    ) -> bool {
        let scale = self.class_of(unit).model_scale;
        let (dx, dy, dz) =
            (X87::load(at[0]) - unit.x, X87::load(at[1]) - unit.y, X87::load(at[2]) - unit.z);
        let reach = X87::load(own_scale) + scale;
        if dx * dx + dy * dy + dz * dz > reach * reach || scale <= 0.0 {
            return false;
        }
        let radius = (X87::load(MUZZLE_HEIGHT) * scale).store();
        let struck = step_strikes(previous, at, self.struck_point(unit), radius);
        assert!(radius > 0.0, "a unit with a model");
        struck
    }

    /// ProjectileHitGround (`EEUCProjectile::HasHitGround` 006078f9) over ground at `ground`.
    fn hit_ground(&self, at: usize, flight: &Ballistic, ground: f32) -> Option<Landing> {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        let bomb =
            self.kind(shot.source.owner, self.projectile_class(&shot)).unit_class == BOMB_KIND;
        let early = flight.elapsed_milliseconds < FIRST_SECOND_MS + 1;
        if !bomb && HIGH_LAUNCH <= flight.launch[2] && early {
            return None;
        }
        if flight.at()[2] > ground {
            return None;
        }
        // On a building or wall target whose footprint holds the projectile's tile.
        let target = self.index_of(shot.target).filter(|_| shot.target != GROUND);
        if let Some(index) = target {
            let unit = self.units()[crate::map::index(index)];
            let class = self.class_of(&unit);
            // A wall: `class+0x612`, the classes of unit set 9.
            let wall = self.rules.catalog.in_set(crate::repair_sites::WALL_SET, unit.class);
            let built = crate::units::is_building(class) || wall;
            if built && footprint_holds(&unit, class.tile_size, self.shot_tile(&shot)) {
                return Some(Landing::Unit(index));
            }
        }
        assert!(flight.at()[2] <= ground, "at or below the ground");
        Some(Landing::Blast)
    }

    /// ProjectileHitWater (`EEUCProjectile::HasHitWater` 00607a5c): past its first second, or
    /// a bomb, at height 0 or below over a tile its class may not enter.
    fn hit_water(&self, at: usize, flight: &Ballistic) -> bool {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        let shell = self.kind(shot.source.owner, self.projectile_class(&shot));
        let late = flight.elapsed_milliseconds > FIRST_SECOND_MS;
        if !late && shell.unit_class != BOMB_KIND {
            return false;
        }
        if flight.at()[2] > 0.0 {
            return false;
        }
        let wet = self.shot_kept_out(&shot);
        assert!(!wet || flight.at()[2] <= 0.0, "at or below the water");
        wet
    }

    /// Whether the tile shot `shot` stands on is of a terrain its class may not enter
    /// (`class+0x5d6 + tile+4`, 00607a5c and 00605e0c): water, for what does not swim.
    pub(crate) fn shot_kept_out(&self, shot: &Shot) -> bool {
        let shell = self.kind(shot.source.owner, self.projectile_class(shot));
        let (x, y) = self.shot_tile(shot);
        assert!(x >= 0 && y >= 0, "on the grid's side of zero");
        let tile = self.map().tile(x.unsigned_abs(), y.unsigned_abs());
        tile.is_some_and(|t| !shell.passes[usize::from(t.class)])
    }

    /// UnitTargetNoLongerValid for ballistic shot `at` (`EEUCProjectile::EvaluateCondition`
    /// 00607f80, 14003), and SelectNewTarget's entry when it holds
    /// (`EEUCProjectile::EnterAction` 00607b11): a dead target leaves a ground goal, a target
    /// aboard a transport passes the shot to the transport.
    fn target_no_longer_valid(&mut self, at: usize) -> bool {
        assert!(at < self.shot_count, "a live shot");
        let shot = self.shots[at];
        if shot.target == GROUND {
            return false;
        }
        let Some(target) = self.unit(shot.target).copied() else {
            self.ground_at_dead_target(at);
            self.shot_grounded(at);
            return true;
        };
        if target.hit_points < 1 {
            self.ground_at_dead_target(at);
            self.shot_grounded(at);
            return true;
        }
        if let (true, crate::transport::Ferry::Carried { transport }) = (target.held, target.ferry)
        {
            assert!(transport != shot.target, "a transport carries another unit");
            self.shots[at].target = transport;
            self.shot_retargeted(at, transport);
            return true;
        }
        assert!(self.shots[at].target == shot.target, "a valid target is kept");
        false
    }

    /// Ballistic shot `at` lands where it is: on `target` (a slot) when it struck it, else as a
    /// blast (Dying's entry, 6000, firing with the projectile as attacker).
    fn ballistic_lands(&mut self, at: usize, target: Option<u32>) {
        let shot = self.shots[at];
        let flight = shot.ballistic.expect("a ballistic shot");
        assert!(flight.at().iter().all(|v| v.is_finite()), "where it lands");
        self.shots[at].activation = 0;
        // One aboard a transport is struck there: only `TakeDamage`'s alert asks for the map.
        let target = target.filter(|t| self.units()[crate::map::index(*t)].standing());
        self.shot_lands(shot.source, target, (flight.at()[0], flight.at()[1]));
        self.leave_remains(at, (flight.at()[0], flight.at()[1]), shot.activation);
        assert_eq!(self.shots[at].activation, 0, "landed");
    }
}

/// Whether the footprint of `unit`, `size` tiles a side, holds a projectile's tile `tile`
/// (`006078f9`: the unit's tile `+0x1c`, `+0x20` up to the class's size `+0x58c`, unsigned).
pub(crate) fn footprint_holds(unit: &Unit, size: u32, tile: (i32, i32)) -> bool {
    let Some(tile) = u32::try_from(tile.0).ok().zip(u32::try_from(tile.1).ok()) else {
        return false;
    };
    if !(1..=16).contains(&size) {
        return false;
    }
    let (x, y) = unit.corner(size);
    let holds = (x..x + size).contains(&tile.0) && (y..y + size).contains(&tile.1);
    assert!(!holds || tile.0 >= x, "inside");
    holds
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frozen unit (`+0x33b`) of an enemy in a projectile's way may be struck: the search
    /// (0061f6a4) has no test of the byte, which only `TakeDamage` (006172bc) reads; one held
    /// off the map, or the launcher's own, may not.
    #[test]
    fn a_frozen_enemy_is_struck_in_passing() {
        use crate::shots::Source;
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        let archer = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let enemy = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        let at = world.index_of(enemy).unwrap();
        world.freeze(at, true);
        let launcher = *world.unit(archer).unwrap();
        let source = Source { id: archer, owner: 1, class: launcher.class, ..Source::default() };
        let shot = Shot { source, target: GROUND, ..Shot::default() };
        let frozen = *world.unit(enemy).unwrap();
        assert!(frozen.frozen, "frozen");
        assert!(world.may_be_struck(&shot, &frozen, false), "struck though frozen");
        let own = Shot { source: Source { owner: 2, ..source }, ..shot };
        assert!(!world.may_be_struck(&own, &frozen, false), "never its own side's");
        let spent = Unit { hit_points: 0, copied: true, ..frozen };
        assert!(!world.may_be_struck(&shot, &spent, false), "nor one with no hit points");
    }

    /// A projectile passing through more units than the search's list holds, all its own side's,
    /// still strikes the enemy made last among them.
    #[test]
    fn a_crowd_hides_no_enemy_in_a_projectiles_way() {
        use crate::shots::Source;
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 3;
        fixture.make_room(1024);
        fixture.classes[1].projectile = 3;
        let mut world = fixture.world(3);
        world.set_war(1, 2, true);
        for _ in 0..=crate::lookup::NEAR_MAX {
            world.spawn(1, 1, 7.5, 6.5, None).unwrap();
        }
        let enemy = world.spawn(2, 1, 7.5, 6.5, None).unwrap();
        let launcher = world.units()[0];
        let source = Source { id: launcher.id, owner: 1, class: 1, ..Source::default() };
        world.shots[0] = Shot { source, target: GROUND, ..Shot::default() };
        world.shot_count = 1;
        let aim = world.struck_point(world.unit(enemy).unwrap());
        let mut found = [0u32; crate::lookup::NEAR_MAX];
        let rectangle = crate::lookup::around((aim[0], aim[1]), CELL_REACH);
        assert_eq!(world.near((rectangle, rectangle), &mut found, |_, _| true), None, "a crowd");
        let mut rows = [0.0f32; 12];
        (rows[3], rows[7], rows[11]) = (aim[0], aim[1], aim[2]);
        let struck = world.crossed_unit(0, &rows, [aim[0] - 0.3, aim[1], aim[2]]);
        assert_eq!(struck, world.index_of(enemy), "the one enemy");
        assert_eq!(world.shots[0].target, enemy, "its target now");
    }

    /// A projectile that reaches its target in the tick the target changes hands ends there and
    /// wounds nobody: 0061f6a4 finds the old unit, dead, where it stood. One still on its way
    /// is given the ground instead, and flies on.
    #[test]
    fn a_shot_ends_on_a_target_given_away_in_its_tick() {
        let run = |arrived: bool| {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.players = 3;
            fixture.classes[1].range = 9.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].reload_milliseconds = 500_000;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].acceleration = 9.8;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 2.25, 5.25, None).unwrap();
            let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
            world.set_war(0, 1, true);
            let [at, aimed] = [archer, target].map(|id| world.index_of(id).unwrap());
            world.strike(at, aimed);
            world.ballistic_turn(0);
            let mut flight = world.shots[0].ballistic.unwrap();
            if arrived {
                let aim = world.struck_point(world.unit(target).unwrap());
                (flight.rows[3], flight.rows[7], flight.rows[11]) = (aim[0], aim[1], aim[2]);
                flight.previous = [aim[0] - 0.3, aim[1], aim[2]];
                world.shots[0].ballistic = Some(flight);
            }
            let full = world.unit(target).unwrap().hit_points;
            world.added.ticking = true;
            world.set_owner(aimed, 2);
            assert!(world.index_of(target).is_none(), "under a new id");
            world.ballistic_turn(0);
            assert_eq!(world.units()[aimed as usize].hit_points, full, "nobody is wounded");
            (world.shots[0].activation == 0, world.shots[0].target == GROUND)
        };
        assert_eq!(run(true), (true, false), "it ends on the old one");
        assert_eq!(run(false), (false, true), "it flies on to the ground");
    }

    /// A turn is the script, then the move (`TickUnit_00547e0e`): a projectile launched stands
    /// at its muzzle after its first turn, with the step from the centre of the tile it was made
    /// on behind it; the move that brings it onto its target strikes nobody, and the next turn's
    /// script does, where it stands.
    #[test]
    fn a_hit_is_found_the_turn_after_the_move() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].range = 9.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[1].reload_milliseconds = 500_000;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].acceleration = 9.8;
        let mut world = fixture.world(7);
        let archer = world.spawn(0, 1, 2.25, 5.25, None).unwrap();
        let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(archer).unwrap();
        world.strike(at, world.index_of(target).unwrap());
        let launched = world.shots[0].ballistic.expect("a thrown projectile");
        assert_eq!((launched.previous[0], launched.previous[1]), (2.5, 5.5), "made there");
        world.ballistic_turn(0);
        let first = world.shots[0].ballistic.unwrap();
        assert_eq!(first.at(), launched.launch, "its first move keeps it at the muzzle");
        let full = world.unit(target).unwrap().hit_points;
        let aim = world.struck_point(world.unit(target).unwrap());
        let mut turns = 0;
        while world.shots[0].activation != 0 {
            let before = world.shots[0].ballistic.unwrap();
            let gap = [0, 1, 2].map(|k| before.at()[k] - aim[k]);
            world.ballistic_turn(0);
            let landed = world.shots[0].activation == 0;
            assert_eq!(world.unit(target).unwrap().hit_points < full, landed, "struck as it lands");
            if landed {
                let place = world.shots[0].ballistic.unwrap().at();
                assert_eq!(place, before.at(), "where the turn before left it: {gap:?}");
            }
            turns += 1;
            assert!(turns < 200, "it lands");
        }
        assert!(turns > 3, "a flight of some turns: {turns}");
    }

    /// An arrow past the map's edge counts on the map's nearest tile (`FUN_0063854f`) and flies
    /// on until it has fallen to that tile's lowest corner (006078f9), where it lies as one on
    /// the map does.
    #[test]
    fn an_arrow_past_the_edge_falls_to_its_ground() {
        let mut fixture = crate::world::tests::Fixture::sized(16);
        fixture.classes[1].range = 9.0;
        fixture.classes[1].projectile = 3;
        fixture.classes[3].unit_class = 9;
        fixture.classes[3].acceleration = 9.8;
        let mut world = fixture.world(7);
        let middle = world.map().side() / 2;
        #[allow(clippy::cast_precision_loss, reason = "a small map")]
        let centre = middle as f32 + 0.5;
        let archer = world.spawn(0, 1, centre, centre, None).unwrap();
        let target = world.spawn(1, 1, centre + 2.0, centre, None).unwrap();
        world.set_war(0, 1, true);
        let at = world.index_of(archer).unwrap();
        world.strike(at, world.index_of(target).unwrap());
        world.shots[0].activation = 1;
        let place = (0.5, 0.5);
        assert!(world.tile_over(place).is_none(), "the square's corner is off the diamond");
        let (x, y) = world.nearest_tile(place).expect("the map's nearest");
        let ground = world.map().lowest(x, y);
        for (height, lands) in [(1.0, false), (0.0, true)] {
            let flight = world.shots[0].ballistic.as_mut().unwrap();
            (flight.rows[3], flight.rows[7], flight.rows[11]) = (place.0, place.1, ground + height);
            flight.previous = flight.at();
            let flight = *flight;
            let tile = world.shot_tile(&world.shots[0]);
            assert_eq!((tile.0.unsigned_abs(), tile.1.unsigned_abs()), (x, y), "its tile");
            let landing = world.projectile_advance(0, &flight);
            assert_eq!(landing, lands.then_some(Landing::Blast), "at {height} above it");
            assert_eq!(world.shots[0].target == GROUND, lands, "under a ground goal there");
        }
    }

    /// An arrow whose target walked off its arc comes down on the ground under an attack-ground
    /// goal (006078f9 pushes one), so its remains rot there for its class's time, where one that
    /// strikes its target is Dead at once (00607b11) and leaves nothing.
    #[test]
    fn an_arrow_that_misses_lies_where_it_fell() {
        let fall = |walks_off: bool| {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].range = 9.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[1].reload_milliseconds = 500_000;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].acceleration = 9.8;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 2.25, 5.25, None).unwrap();
            let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
            world.set_war(0, 1, true);
            let at = world.index_of(archer).unwrap();
            let aimed = world.index_of(target).unwrap();
            world.strike(at, aimed);
            if walks_off {
                world.relocate(aimed, 9.5, 9.5);
            }
            for _ in 0..200 {
                world.ballistic_turn(0);
                if world.shots[0].activation == 0 {
                    break;
                }
            }
            assert_eq!(world.shots[0].activation, 0, "it lands");
            let hurt = world.units()[crate::map::index(aimed)].hit_points;
            (world.remains().len(), hurt < fixture_hit_points(&world, aimed))
        };
        assert_eq!(fall(false), (0, true), "struck: gone with its attack goal");
        assert_eq!(fall(true), (1, false), "missed: it lies on the ground");
    }

    /// The whole hit points of unit `at`.
    fn fixture_hit_points(world: &World, at: u32) -> u32 {
        world.class_of(&world.units()[crate::map::index(at)]).hit_points
    }

    /// An upgrade of the launcher's range changes the arrows already in the air: the movement
    /// reads the launch speed of the owner's class at every update (0055074c to 005507a7;
    /// `SetRange_0062814d` wrote it anew), the angle staying the launch's, and the speed the
    /// body keeps (`+0x238`) the launch's too.
    #[test]
    fn a_longer_range_speeds_the_arrow_in_the_air() {
        let fly = |upgraded: bool| {
            let mut fixture = crate::world::tests::Fixture::new();
            fixture.classes[1].range = 9.0;
            fixture.classes[1].projectile = 3;
            fixture.classes[3].unit_class = 9;
            fixture.classes[3].acceleration = 9.8;
            let mut world = fixture.world(7);
            let archer = world.spawn(0, 1, 2.25, 5.25, None).unwrap();
            let target = world.spawn(1, 1, 9.5, 5.5, None).unwrap();
            world.set_war(0, 1, true);
            let at = world.index_of(archer).unwrap();
            world.strike(at, world.index_of(target).unwrap());
            world.ballistic_turn(0);
            world.ballistic_turn(0);
            if upgraded {
                // Attribute 36 is the range.
                let changed = world.change_class_attribute((0, 1), 36, (0, 4), false);
                assert!(changed.is_some() && world.kind(0, 1).range == 13.0, "a longer range");
            }
            world.ballistic_turn(0);
            world.shots[0].ballistic.unwrap()
        };
        let (plain, upgraded) = (fly(false), fly(true));
        assert!(upgraded.at()[0] > plain.at()[0], "farther along at once");
        assert_eq!(upgraded.speed, plain.speed, "the launch's own speed kept");
        assert_eq!(upgraded.angle, plain.angle, "the launch's angle kept");
    }

    /// A bomb from a dropper pitched down falls along the dropper's course at its whole launch
    /// speed: the cosine of the pitch is taken once, by the movement, so after a second it is
    /// `speed · cos(pitch)` ahead, not `speed · cos²(pitch)`.
    #[test]
    fn a_pitched_dropper_gives_its_bomb_the_whole_speed() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.players = 2;
        fixture.classes[1].unit_class = 4; // Naval, so it pitches.
        let mut world = fixture.world(2);
        let id = world.spawn(1, 1, 4.5, 6.5, None).unwrap();
        let mut dropper = *world.unit(id).unwrap();
        (dropper.yaw, dropper.attitude.pitch) = (0.0, -0.5);
        let (yaw, angle, speed) = world.bomb_release(&dropper, 2.0);
        assert_eq!(speed, 2.0, "whole");
        assert!((angle + 0.5).abs() < 1.0e-3, "down the dropper's nose: {angle}");
        let mut flight =
            Ballistic { launch: [5.0, 5.0, 9.0], yaw, angle, speed, ..Ballistic::default() };
        flight.elapsed_milliseconds = 1000;
        let at = position(&flight, 1.0);
        assert!((at[1] - 5.0 - 2.0 * 0.877_58).abs() < 2.0e-3, "the cosine once: {at:?}");
        dropper.attitude.pitch = 0.5;
        assert_eq!(world.bomb_release(&dropper, 2.0).1, 0.0, "never climbing");
    }

    /// The velocities go on unrounded into the place (005507b5 to 005507dc): over a second's
    /// flight the place is each product rounded once, and a velocity stored on the way would
    /// put it elsewhere on some milliseconds, forward and up alike.
    #[test]
    fn the_velocities_are_not_stored_on_the_way() {
        let (speed, angle, gravity) = (7.3f32, 0.61f32, 4.0f32);
        let (cosine, sine) = (cos(angle), sin(angle));
        let (mut forward_apart, mut up_apart) = (0u32, 0u32);
        for elapsed in 1..=1000i32 {
            let flight =
                Ballistic { angle, speed, elapsed_milliseconds: elapsed, ..Ballistic::default() };
            let at = position(&flight, gravity);
            #[allow(clippy::cast_precision_loss, reason = "a thousand at most")]
            let t = (X87::load(elapsed as f32) * MILLISECOND).store();
            let fall = X87::load(t) * t * gravity * 0.5;
            let (level, rising) = (X87::load(speed) * cosine, X87::load(speed) * sine);
            assert_eq!(at[1].to_bits(), (level * t).store().to_bits(), "forward at {elapsed}");
            assert_eq!(at[2].to_bits(), (rising * t - fall).store().to_bits(), "up at {elapsed}");
            let (level, rising) = (X87::load(level.store()), X87::load(rising.store()));
            forward_apart += u32::from(at[1].to_bits() != (level * t).store().to_bits());
            up_apart += u32::from(at[2].to_bits() != (rising * t - fall).store().to_bits());
        }
        assert!(forward_apart > 0, "a stored level velocity shows");
        assert!(up_apart > 0, "a stored rising velocity shows");
    }

    /// The arc: on the first update the flight is at the muzzle; level ground and a 45° arc of
    /// launch speed √2 with gravity 1 come back to the launch height after 2 seconds, one tile
    /// ahead along the yaw (the table's cosine of 45° is 0.707107, so a hair either way), and
    /// peak half a tile up halfway.
    #[test]
    fn the_arc_returns_to_its_height() {
        let speed = 2f32.sqrt();
        let mut flight = Ballistic {
            launch: [5.0, 5.0, 1.0],
            yaw: 0.0,
            angle: core::f32::consts::FRAC_PI_4,
            speed,
            ..Ballistic::default()
        };
        assert_eq!(position(&flight, 1.0), [5.0, 5.0, 1.0], "at the muzzle");
        flight.elapsed_milliseconds = 1000;
        let top = position(&flight, 1.0);
        assert!((top[1] - 6.0).abs() < 1.0e-4 && (top[2] - 1.5).abs() < 1.0e-4, "{top:?}");
        flight.elapsed_milliseconds = 2000;
        let end = position(&flight, 1.0);
        assert!((end[1] - 7.0).abs() < 1.0e-4 && (end[2] - 1.0).abs() < 1.0e-4, "{end:?}");
        assert!(end[0].abs() - 5.0 < 1.0e-6, "straight along +y");
        // A quarter turn to the left sends it along −x.
        flight.yaw = core::f32::consts::FRAC_PI_2;
        let left = position(&flight, 1.0);
        assert!((left[0] - 3.0).abs() < 1.0e-4 && (left[1] - 5.0).abs() < 1.0e-4, "{left:?}");
    }

    /// The stand-in strike: a step through a sphere strikes it, one beside it does not, and a
    /// step ending short of it does not.
    #[test]
    fn steps_strike_spheres() {
        let centre = [1.0, 1.0, 1.0];
        assert!(step_strikes([0.0, 0.0, 1.0], [2.0, 2.0, 1.0], centre, 0.1));
        assert!(!step_strikes([0.0, 0.5, 1.0], [2.0, 2.5, 1.0], centre, 0.3));
        assert!(!step_strikes([0.0, 0.0, 1.0], [0.5, 0.5, 1.0], centre, 0.5));
        assert!(step_strikes(centre, centre, centre, 0.0), "a point on its centre");
    }

    /// A save's words give the flight back, and bad words are refused.
    #[test]
    fn flights_round_trip_through_words() {
        let flight = Ballistic {
            launch: [1.0, 2.0, 3.0],
            yaw: 0.5,
            angle: 0.25,
            speed: 3.0,
            rows: crate::models::oriented(0.5, 0.25, 0.0, [1.5, 2.5, 3.5]),
            previous: [1.25, 2.25, 3.25],
            elapsed_milliseconds: 150,
            selecting: true,
        };
        assert_eq!(Ballistic::from_words(flight.words()), Some(flight));
        let mut bad = flight.words();
        bad[0] = f32::NAN.to_bits();
        assert_eq!(Ballistic::from_words(bad), None);
        let mut flag = flight.words();
        flag[22] = 2;
        assert_eq!(Ballistic::from_words(flag), None);
    }
}
