//! Turrets (`notes/combat.md` 2.8): the parts of a unit's model that turn toward its target on
//! their own, so that the body need not face it to fire.
//!
//! A graphic's turrets are the parts of its base model whose names start `turret_`, gathered
//! when the graphic loads (`EEGraphicObject::CollectParts` 004d1ad4), each with the origin and
//! the accumulated rotation it has in the model. The simulation reads them, so the edge reads
//! each graphic's model (`crates/model`) and hands the turrets in
//! as a plain [`Table`] (`World::set_turrets`); every peer reads the same files, so every peer
//! holds the same table. Without one, no unit has turrets.
//!
//! A unit keeps an angle per turret (`EEComplexUnit+0x204`, sized by `ResizeTurretAngles`
//! 005ea12d to the graphic's turret count when its model is set, all 0), about the turret's own
//! axes. Each update of its class (`EEUCLand`, `EEUCNaval`, `EEUCBasicPriest` and the armed
//! building's, through `FUN_0060086a`) turns every turret toward the target of its goal by at
//! most its stats' turret speed (`stats+0xb8`) times the tick (`FUN_0062428c`), or, without
//! one, back toward 0 (`FUN_00622050`). A unit with turrets tests its firing arc on its turrets
//! (`IsPointInsideTurretFiringArc_0061fee0`), and its body does not turn to face
//! (`EEPhysicsModel::DecayAngularVelocity_00548920` instead of `UpdateYaw`).
//!
//! Both read the unit's whole transformation (`+0x130`, copied at 006242a9 and passed at
//! 0061ffd1; `World::placement`): a ship's turret stands and points through its hull's bob,
//! which pitches it, and only then are the heights dropped.
//! Every float follows the original's x87 order (`notes/parity.md` 8); signed zeros in the
//! level matrix are taken as `+0`, which changes no comparison and no arc tangent.

use crate::scalar::{X87, cos, sin};
use crate::units::Unit;
use crate::world::World;

/// The most turrets a graphic may have; the install's most is 5 (`nav_aagunboat_08`).
pub const TURRETS_MAX: usize = 8;
/// The most graphics the table describes; `dbgraphics` has 858.
pub const GRAPHIC_COUNT_MAX: usize = 1024;
/// The most turrets in the table, over all graphics; the install has 52 in 35 models.
pub const PARTS_MAX: usize = 256;

const PI: f32 = crate::scalar::PI;
/// A whole turn (`DAT_00828018`).
const TWO_PI: f32 = core::f32::consts::TAU;
/// Lengths `GEVector::Normalize` (`lle` 10001a71) leaves as a zero vector: within this of 0
/// (`lle` 0x100944dc and 0x100944e0).
const LENGTH_MIN: f32 = f32::from_bits(0x38d1_b717);
/// Half the firing arc in the turret arc test (`DAT_00824ad0`).
const HALF: f32 = 0.5;

const _: () = assert!(TURRETS_MAX <= u8::MAX as usize, "a count in a byte");
const _: () = assert!(PARTS_MAX <= u16::MAX as usize, "a part index in a word");
const _: () = assert!(TWO_PI.to_bits() == 0x40c9_0fdb && PI.to_bits() == 0x4049_0fdb);

/// One turret of a graphic: its origin in the model (unscaled), and its accumulated rotation
/// row by row (`x' = r0·x + r1·y + r2·z`), as `CollectParts` records them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turret {
    pub point: [f32; 3],
    pub rotation: [f32; 9],
}

/// Where a graphic's turrets lie in the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Span {
    first: u16,
    count: u8,
}

/// Why the edge's turrets could not go into the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A graphic beyond [`GRAPHIC_COUNT_MAX`].
    Graphic,
    /// A graphic with more than [`TURRETS_MAX`] turrets.
    TooMany,
    /// More than [`PARTS_MAX`] turrets in all.
    Full,
    /// The graphic was given its turrets already.
    Twice,
    /// A point or rotation that is not a finite number.
    NotFinite,
}

/// Every graphic's turrets: fixed capacity, filled by the edge before play and then only read.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    spans: [Span; GRAPHIC_COUNT_MAX],
    parts: [Turret; PARTS_MAX],
    count: u16,
}

impl Default for Table {
    fn default() -> Self {
        Self::new()
    }
}

impl Table {
    /// A table with no turrets.
    pub const fn new() -> Self {
        let none = Turret { point: [0.0; 3], rotation: [0.0; 9] };
        Table {
            spans: [Span { first: 0, count: 0 }; GRAPHIC_COUNT_MAX],
            parts: [none; PARTS_MAX],
            count: 0,
        }
    }

    /// Gives `graphic` (a `dbgraphics` position) its turrets, in the model's order.
    pub fn add(&mut self, graphic: u32, turrets: &[Turret]) -> Result<(), Error> {
        let slot = self.spans.get_mut(crate::map::index(graphic)).ok_or(Error::Graphic)?;
        if turrets.len() > TURRETS_MAX {
            return Err(Error::TooMany);
        }
        if slot.count > 0 {
            return Err(Error::Twice);
        }
        let finite = |t: &Turret| t.point.iter().chain(&t.rotation).all(|v| v.is_finite());
        if !turrets.iter().all(finite) {
            return Err(Error::NotFinite);
        }
        let first = usize::from(self.count);
        if first + turrets.len() > PARTS_MAX {
            return Err(Error::Full);
        }
        self.parts[first..first + turrets.len()].copy_from_slice(turrets);
        *slot = Span {
            first: self.count,
            count: u8::try_from(turrets.len()).expect("at most TURRETS_MAX"),
        };
        self.count += u16::try_from(turrets.len()).expect("at most TURRETS_MAX");
        assert!(usize::from(self.count) <= PARTS_MAX, "within the table");
        assert_eq!(self.of(i32::try_from(graphic).expect("below the maximum")), turrets);
        Ok(())
    }

    /// The turrets of `graphic` (a `dbgraphics` position), none for a negative or unknown one.
    pub fn of(&self, graphic: i32) -> &[Turret] {
        let Some(span) =
            u32::try_from(graphic).ok().and_then(|g| self.spans.get(crate::map::index(g)))
        else {
            return &[];
        };
        let first = usize::from(span.first);
        let turrets = &self.parts[first..first + usize::from(span.count)];
        assert!(turrets.len() <= TURRETS_MAX, "a bounded span");
        assert!(first + turrets.len() <= usize::from(self.count), "inside the filled part");
        turrets
    }

    /// How many turrets the table holds, over all graphics.
    pub fn count(&self) -> u32 {
        let count = u32::from(self.count);
        assert!(crate::map::index(count) <= PARTS_MAX);
        assert_eq!(self.spans.iter().map(|s| u32::from(s.count)).sum::<u32>(), count);
        count
    }
}

/// A transformation's top three rows, row by row with the translation fourth
/// (`GETransformation`'s layout).
pub(crate) type Rows = [f32; 12];

/// `GETransformation::Apply` of a point (`lle` 10004ab4, `with: true`) or a vector (10004b0e):
/// `x' = (z·m02 + y·m01) + x·m00`, `y' = (x·m10 + z·m12) + y·m11`, `z' = (x·m20 + z·m22) + y·m21`
/// on the stack, plus the translation for a point, each stored.
pub(crate) fn apply(m: &Rows, v: [f32; 3], point: bool) -> [f32; 3] {
    let row = |r: usize, first: usize, second: usize, third: usize| {
        let sum = X87::load(v[first]) * m[r * 4 + first]
            + X87::load(v[second]) * m[r * 4 + second]
            + X87::load(v[third]) * m[r * 4 + third];
        if point { (sum + m[r * 4 + 3]).store() } else { sum.store() }
    };
    let out = [row(0, 2, 1, 0), row(1, 0, 2, 1), row(2, 0, 2, 1)];
    assert!(out.iter().all(|c| c.is_finite()), "finite transformations of finite points");
    out
}

/// `SetOrientationYPR(yaw, 0, 0)` (`lle` 100472d3) at `(x, y)`: rows `(c, −s, 0)`, `(s, c, 0)`
/// and `(0, 0, 1)`, with `c = UMCos(yaw)` and `s = UMCos(π/2 − yaw)`.
/// The zeros keep the signs the engine's products give them (`crate::models::oriented`): the
/// third column's `−s(0)·s + (−s(0)·c)·c(0)` is −0 for a sine and cosine of one sign, as the
/// original's saved games hold it.
///
/// A unit at a yaw of +0 keeps the identity it was made with, all its zeros +0, as neoee-30's
/// Town Centers at tick 40 hold it: nothing turned it, so nothing set its orientation **[likely:
/// the port does not keep whether one ever was]**.
pub(crate) fn level(yaw: f32, (x, y): (f32, f32)) -> Rows {
    if yaw.to_bits() == 0 {
        return [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, y, 0.0, 0.0, 1.0, 0.0];
    }
    let rows = crate::models::oriented(yaw, 0.0, 0.0, [x, y, 0.0]);
    let (c, s) = (cos(yaw), sin(yaw));
    assert!(rows[0] == c && rows[1] == -s && rows[4] == s && rows[5] == c, "turned by the yaw");
    assert!(rows[2] == 0.0 && rows[6] == 0.0 && rows[10] == 1.0, "level");
    rows
}

/// A turret's rotation as a transformation with no translation.
fn rotation_of(turret: &Turret) -> Rows {
    let r = turret.rotation;
    let rows = [r[0], r[1], r[2], 0.0, r[3], r[4], r[5], 0.0, r[6], r[7], r[8], 0.0];
    assert!(rows[3] == 0.0 && rows[7] == 0.0 && rows[11] == 0.0, "no translation");
    assert!(rows.iter().all(|v| v.is_finite()), "the table holds finite turrets");
    rows
}

/// `GEVector::Normalize` (`lle` 10001a71) of a level vector: its length the double root of
/// `(x² + y²) + z²`, a zero vector within [`LENGTH_MIN`] of 0, else each component times the
/// length's reciprocal on the stack, stored.
pub(crate) fn normalized(x: f32, y: f32) -> (f32, f32) {
    let squared = X87::load(x) * x + X87::load(y) * y + X87::load(0.0) * 0.0;
    let length = X87::load_double(squared.double()).sqrt();
    let near = f64::from(LENGTH_MIN);
    if (-near..=near).contains(&length.double()) {
        return (0.0, 0.0);
    }
    let inverse = 1.0 / length;
    let unit = ((inverse * x).store(), (inverse * y).store());
    assert!(unit.0.abs() <= 1.0 + 1.0e-6 && unit.1.abs() <= 1.0 + 1.0e-6, "a unit vector");
    assert!(length.double() > 0.0, "a length");
    unit
}

/// `GEVector::Normalize` (`lle` 10001a71) of a vector: [`normalized`]'s rules in three
/// dimensions, the squares summed `(x² + y²) + z²`.
pub(crate) fn normalized3(v: [f32; 3]) -> [f32; 3] {
    let squared = X87::load(v[0]) * v[0] + X87::load(v[1]) * v[1] + X87::load(v[2]) * v[2];
    let length = X87::load_double(squared.double()).sqrt();
    let near = f64::from(LENGTH_MIN);
    if (-near..=near).contains(&length.double()) {
        return [0.0; 3];
    }
    let inverse = 1.0 / length;
    let unit = v.map(|c| (inverse * c).store());
    assert!(unit.iter().all(|c| c.abs() <= 1.0 + 1.0e-6), "a unit vector");
    assert!(length.double() > 0.0, "a length");
    unit
}

/// Where turret `turret` of a unit at `body` (its level transformation) stands: its origin
/// times the stats' model scale, each product stored, through the body as a point
/// (`FUN_0062428c` 0062441e, `IsPointInsideTurretFiringArc_0061fee0` 0061ffb2).
fn turret_point(body: &Rows, turret: &Turret, scale: f32) -> [f32; 3] {
    let scaled = turret.point.map(|v| (X87::load(scale) * v).store());
    let point = apply(body, scaled, true);
    assert!(point.iter().all(|v| v.is_finite()), "a turret stands somewhere");
    assert!(scale >= 0.0, "a scale");
    point
}

/// Which way turret `turret` points at `angle` on a body at `body`, level and normalized: the
/// forward axis `(0, 1, 0)` turned by `SetOrientationYPR(angle, 0, 0)`, by the turret's own
/// rotation and by the body's, each as a vector, then its height dropped.
fn turret_facing(body: &Rows, turret: &Turret, angle: f32) -> (f32, f32) {
    let turned = apply(&level(angle, (0.0, 0.0)), [0.0, 1.0, 0.0], false);
    let own = apply(&rotation_of(turret), turned, false);
    let world = apply(body, own, false);
    let facing = normalized(world[0], world[1]);
    assert!(angle.is_finite(), "a turret angle");
    facing
}

/// A difference of headings wrapped into `[−π, π]` by one turn, on the stack.
fn wrap(angle: X87) -> X87 {
    let wrapped = if angle < -PI {
        angle + TWO_PI
    } else if angle > PI {
        angle - TWO_PI
    } else {
        angle
    };
    assert!(wrapped.double().is_finite(), "a heading");
    wrapped
}

/// One tick of a turret at `angle` turning toward the heading `wanted`, from its heading now
/// `current` (unrounded), by at most `step` (`FUN_0062428c` 00624555 to 0062460e): the error
/// wrapped by a turn, then the angle moved by the error or the step, whichever is smaller,
/// wrapped again and stored.
fn turned(angle: f32, wanted: f32, current: X87, step: f32) -> f32 {
    let error = wrap(X87::load(wanted) - current);
    let moved = if error > 0.0 {
        if error > step { X87::load(angle) + step } else { error + angle }
    } else if error < 0.0 {
        let back = -error;
        if back > step { X87::load(angle) - step } else { angle - back }
    } else {
        X87::load(angle)
    };
    let stored = wrap(moved).store();
    assert!(stored.abs() <= PI + 1.0e-5, "within half a turn");
    assert!(step >= 0.0 || error == 0.0 || stored.is_finite(), "a finite angle");
    stored
}

/// One tick of a turret at `angle` coming back to rest at 0 by `step` (`FUN_00622050`), and
/// to exactly 0 when the step would pass it.
fn rested(angle: f32, step: f32) -> f32 {
    let rest = if angle > 0.0 {
        let back = X87::load(angle) - step;
        if back < 0.0 { 0.0 } else { back.store() }
    } else if angle < 0.0 {
        let back = X87::load(angle) + step;
        if back > 0.0 { 0.0 } else { back.store() }
    } else {
        angle
    };
    assert!(rest.abs() <= angle.abs() || step < 0.0, "toward rest");
    assert!(rest == 0.0 || rest.signum() == angle.signum(), "never past rest");
    rest
}

/// The turret speed's step for a tick: `stats+0xb8` times the tick's seconds, stored.
fn step_of(turret_speed: f32, dt: f32) -> f32 {
    let step = (X87::load(turret_speed) * dt).store();
    assert!(step.is_finite(), "a finite step");
    assert!(turret_speed != 0.0 || step == 0.0, "no speed, no step");
    step
}

/// The new turning rate and yaw of a body whose turrets aim for it, which therefore does not
/// turn to face (`EEPhysicsModel::DecayAngularVelocity_00548920`): the rate comes back toward
/// 0 by the angular acceleration times the tick, stored and floored at 0 once its unrounded
/// value passes it, held to the maximum angular velocity; the yaw is the heading of the body's
/// forward axis plus the rate times the tick, stored.
#[cfg(test)]
pub(crate) fn decayed(yaw: f32, rate: f32, acceleration: f32, top: f32, dt: f32) -> (f32, f32) {
    let forward = apply(&level(yaw, (0.0, 0.0)), [0.0, 1.0, 0.0], false);
    let heading = crate::scalar::atan2(-forward[0], forward[1]);
    decayed_from(heading, rate, acceleration, top, dt)
}

/// [`decayed`] from the `heading` already read back from the body's transformation, as a
/// helicopter's stop reads it through the orientation it shows (`crate::hover`).
pub(crate) fn decayed_from(
    heading: f32,
    rate: f32,
    acceleration: f32,
    top: f32,
    dt: f32,
) -> (f32, f32) {
    assert!(heading.is_finite() && rate.is_finite(), "a heading and a rate");
    let new_rate = if rate < 0.0 {
        let slowed = X87::load(acceleration) * dt + rate;
        let stored = if slowed > 0.0 { 0.0 } else { slowed.store() };
        if -top > stored { -top } else { stored }
    } else if rate > 0.0 {
        let slowed = X87::load(rate) - X87::load(acceleration) * dt;
        let stored = if slowed < 0.0 { 0.0 } else { slowed.store() };
        if top < stored { top } else { stored }
    } else {
        0.0
    };
    let new_yaw = (X87::load(new_rate) * dt + heading).store();
    assert!(new_rate.abs() <= rate.abs() || new_rate.abs() <= top, "never faster");
    assert!(new_yaw.is_finite(), "a heading");
    (new_yaw, new_rate)
}

impl<'a> World<'a> {
    /// Gives the world every graphic's turrets, read by the edge from the models
    /// (`crate::turrets`). Once, before play; a world without them has no turrets.
    pub fn set_turrets(&mut self, table: &'a Table) {
        assert!(self.turrets.is_none(), "turrets are given once, before play");
        self.turrets = Some(table);
        assert!(self.turrets.is_some());
    }

    /// The turrets of `unit`'s graphic, through its stats (`stats+0x68`, the graphic the unit's
    /// slot 21 returns); none without a table, for an object that is not a complex unit, or
    /// for a site still a foundation, whose graphic is the construction one.
    pub(crate) fn turrets_of(&self, unit: &Unit) -> &'a [Turret] {
        let Some(table) = self.turrets else { return &[] };
        if unit.foundation {
            return &[];
        }
        let turrets = table.of(self.class_of(unit).graphic);
        assert!(turrets.len() <= TURRETS_MAX, "a bounded graphic");
        assert!(turrets.len() <= unit.turret_angles.len(), "an angle for each");
        turrets
    }

    /// The point a unit's turrets aim at (`FUN_0062428c`): the target of an attack goal (type
    /// 2) where the goal's unit stands ([`World::target_body`]: one deleted since stays where it
    /// was, one taken off the map stands at (-10000, -10000), 006243a2), or a simple unit's tile
    /// corner, unshifted (`fild` of its tile, where the body turn adds 0.5); the point
    /// of a ground, cast or heal goal (types 3, 11 and 15, the goal's slot 10); an ordered
    /// attack's target in the same way. `None` under any other goal, when the turrets go back
    /// to rest.
    fn turret_aim(&self, unit: &Unit) -> Option<(f32, f32)> {
        use crate::behavior::Target;
        let body = |id: u32| self.unit(id).map(|t| (t.x, t.y));
        let point = if unit.action == 0 {
            match unit.order {
                crate::units::Order::Attack { target } => body(target),
                crate::units::Order::AttackGround { point: (x, y) } => {
                    Some((f32::from(x) + 0.5, f32::from(y) + 0.5))
                }
                _ => None,
            }
        } else {
            match unit.goal.target {
                Target::Unit { tile: (x, y), .. } => {
                    #[allow(clippy::cast_precision_loss, reason = "tile coordinates")]
                    let corner = |(x, y): (u32, u32)| (x as f32, y as f32);
                    let stands = |t: Unit| {
                        if self.made_complex(t.class) {
                            (t.x, t.y)
                        } else {
                            corner(self.anchor(&t))
                        }
                    };
                    self.target_body(unit)
                        .map(stands)
                        .or(Some(crate::behavior::recorded_corner((x, y))))
                }
                // The healee's own position (slot 10, 00612c20), wherever it is: aboard a transport,
                // far off the map.
                Target::Heal { id, .. } => self.body_named(id).map(|t| self.target_place(&t)),
                Target::Ground { .. } => self.aim_point(unit),
                Target::Cast { x, y, .. } => {
                    self.cast_point(unit).or(Some((f32::from(x) + 0.5, f32::from(y) + 0.5)))
                }
                _ => None,
            }
        };
        assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a finite aim");
        assert!(point.is_none() || unit.action != 0 || unit.order != crate::units::Order::Idle);
        point
    }

    /// One tick of unit `index`'s turrets (`FUN_0060086a`, after the class's physics action):
    /// each turns toward the aim of its goal by at most the tick's step (`FUN_0062428c`), or,
    /// with no aim, back toward rest while the unit has hit points (`FUN_00622050`).
    pub(crate) fn turret_turn(&mut self, index: u32) {
        // Most units have no turret: they leave before the unit is copied.
        if self.turrets_of(&self.units()[crate::map::index(index)]).is_empty() {
            return;
        }
        let unit = self.units()[crate::map::index(index)];
        let turrets = self.turrets_of(&unit);
        let class = *self.class_of(&unit);
        let step = step_of(class.turret_speed, self.time_step().seconds);
        let mut angles = unit.turret_angles;
        match self.turret_aim(&unit) {
            None if unit.hit_points > 0 => {
                for angle in &mut angles[..turrets.len()] {
                    *angle = rested(*angle, step);
                }
            }
            None => {}
            Some((tx, ty)) => {
                let body = self.placement(&unit);
                for (turret, angle) in turrets.iter().zip(&mut angles) {
                    let at = turret_point(&body, turret, class.model_scale);
                    let to = normalized(
                        (X87::load(tx) - at[0]).store(),
                        (X87::load(ty) - at[1]).store(),
                    );
                    let wanted = crate::scalar::atan2(-to.0, to.1);
                    let (fx, fy) = turret_facing(&body, turret, *angle);
                    let current = rts_engine::trig::arc_tan2(-fx, fy);
                    *angle = turned(*angle, wanted, current, step);
                }
            }
        }
        assert!(angles.iter().all(|a| a.is_finite()), "finite angles");
        self.unit_mut(index).turret_angles = angles;
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same unit");
    }

    /// Whether `point` lies within `limit` of every turret of `unit`
    /// (`IsPointInsideTurretFiringArc_0061fee0`): for each turret, the direction from it to the
    /// point and its own facing, both level and normalized; their dot product on the stack, held
    /// to `[−1, 1]` and stored; its arc cosine at most `limit`. The first turret that fails ends
    /// the test.
    fn turrets_within(&self, unit: &Unit, point: (f32, f32), limit: X87) -> bool {
        let turrets = self.turrets_of(unit);
        assert!(!turrets.is_empty(), "only a unit with turrets is tested on them");
        let class = self.class_of(unit);
        let body = self.placement(unit);
        let mut inside = true;
        for (turret, angle) in turrets.iter().zip(&unit.turret_angles) {
            if !inside {
                break;
            }
            let at = turret_point(&body, turret, class.model_scale);
            let to = normalized(
                (X87::load(point.0) - at[0]).store(),
                (X87::load(point.1) - at[1]).store(),
            );
            let facing = turret_facing(&body, turret, *angle);
            let dot =
                X87::load(0.0) * 0.0 + X87::load(facing.1) * to.1 + X87::load(to.0) * facing.0;
            let held = if dot > 1.0 {
                1.0
            } else if dot < -1.0 {
                -1.0
            } else {
                dot.store()
            };
            let angle = rts_engine::trig::arc_cos(held).abs();
            inside = angle.double() <= limit.double();
        }
        assert!(limit.double() >= 0.0, "a limit");
        inside
    }

    /// Whether `point` is inside the firing arc of every turret of `unit`: within half its
    /// class's arc (`class+0x45c` times 0.5 on the stack; EnemyUnitInsideFiringArch,
    /// LocationInsideFiringArch). Neither a whole-turn arc nor standing on the point is an
    /// exception: the turret test comes before them (`IsPointInsideFiringArc_0061fcaf`).
    pub(crate) fn turrets_inside_arc(&self, unit: &Unit, point: (f32, f32)) -> bool {
        let arc = crate::facing::firing_arc(self.class_of(unit).firing_arc);
        let limit = X87::load(arc) * HALF;
        let inside = self.turrets_within(unit, point, limit);
        assert!(limit.double() > 0.0, "every class has an arc");
        inside
    }

    /// Whether every turret of `unit` faces `point`: within 2.5° (FacingEnemyUnit).
    pub(crate) fn turrets_facing(&self, unit: &Unit, point: (f32, f32)) -> bool {
        let tolerance = X87::load(crate::facing::FACING_TOLERANCE);
        let faces = self.turrets_within(unit, point, tolerance);
        assert!(tolerance.double() > 0.0, "a tolerance");
        faces
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn straight(point: [f32; 3]) -> Turret {
        Turret { point, rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] }
    }

    /// The table keeps each graphic's turrets in order and refuses what does not fit: a second
    /// filling, too many turrets, an unknown graphic, a non-finite rotation.
    #[test]
    fn the_table_holds_each_graphics_turrets() {
        let mut table = Table::new();
        let pair = [straight([0.0, 0.1, 0.2]), straight([0.0, -0.3, 0.2])];
        table.add(7, &pair).unwrap();
        assert_eq!(table.of(7), &pair);
        assert!(table.of(6).is_empty() && table.of(-1).is_empty() && table.of(5000).is_empty());
        assert_eq!(table.add(7, &pair), Err(Error::Twice));
        assert_eq!(table.add(8, &[straight([0.0; 3]); TURRETS_MAX + 1]), Err(Error::TooMany));
        let graphic = u32::try_from(GRAPHIC_COUNT_MAX).unwrap();
        assert_eq!(table.add(graphic, &pair), Err(Error::Graphic));
        let mut bad = straight([0.0; 3]);
        bad.rotation[4] = f32::NAN;
        assert_eq!(table.add(9, &[bad]), Err(Error::NotFinite));
        assert_eq!(table.count(), 2);
    }

    /// A turret turns by the step toward its wanted heading and stops on it; across the back
    /// it turns the short way, wrapped; with no target it comes back to exactly 0.
    #[test]
    fn a_turret_turns_by_its_step() {
        assert_eq!(turned(0.0, 1.0, X87::load(0.0), 0.25), 0.25);
        assert_eq!(turned(0.9, 1.0, X87::load(0.9), 0.25), 1.0, "the rest of the way");
        assert_eq!(turned(0.5, -1.0, X87::load(0.5), 0.25), 0.25);
        // From 3.0 to −3.0 is 0.28 ahead, across π.
        let across = turned(3.0, -3.0, X87::load(3.0), 0.5);
        assert!((across + 3.0).abs() < 1.0e-6, "{across}");
        let past = turned(3.1, -3.1, X87::load(3.1), 0.5);
        assert!(past < 0.0 && past > -PI, "wrapped back into the turn: {past}");
        assert_eq!(rested(0.3, 0.25), 0.3f32 - 0.25);
        assert_eq!(rested(0.1, 0.25), 0.0);
        assert_eq!(rested(-0.1, 0.25), 0.0);
        assert_eq!(rested(0.0, 0.25), 0.0);
    }

    /// A body whose turrets aim for it does not turn: its rate comes back to 0 by its
    /// acceleration each tick and its yaw moves only by what is left, from the heading read back
    /// through the trigonometry tables (within a ten-thousandth or so of the yaw).
    #[test]
    fn the_body_coasts_to_a_stop() {
        let (yaw, rate) = decayed(0.5, 1.0, 4.0, 2.0, crate::units::TICK_SECONDS);
        assert_eq!(rate, 0.8);
        assert!((yaw - (0.5 + 0.8 * 0.05)).abs() < 5.0e-4, "{yaw}");
        let (_, stopped) = decayed(0.5, 0.1, 4.0, 2.0, crate::units::TICK_SECONDS);
        assert_eq!(stopped, 0.0, "floored at 0");
        let (_, held) = decayed(0.5, -3.0, 0.0, 2.0, crate::units::TICK_SECONDS);
        assert_eq!(held, -2.0, "held to the maximum");
        assert_eq!(decayed(0.5, 0.0, 4.0, 2.0, crate::units::TICK_SECONDS).1, 0.0);
    }

    /// A level unit's turret point is its scaled origin turned by the yaw and moved to the
    /// unit; a turret's facing at angle 0 is its own axis turned by the body: a turret mounted
    /// backward (rotated by π) faces −y on a body facing +y.
    #[test]
    fn turret_points_and_facings() {
        let body = level(0.0, (10.0, 20.0));
        let at = turret_point(&body, &straight([0.0, 1.0, 0.5]), 0.5);
        assert_eq!(at, [10.0, 20.5, 0.25]);
        let ahead = turret_facing(&body, &straight([0.0; 3]), 0.0);
        assert_eq!(ahead, (0.0, 1.0));
        let backward =
            Turret { point: [0.0; 3], rotation: [-1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0] };
        let behind = turret_facing(&body, &backward, 0.0);
        assert!(behind.1 == -1.0 && behind.0.abs() < 1.0e-6, "{behind:?}");
    }

    /// The fixture's fighter (class 1) with one turret on graphic 0: it turns a radian a
    /// second, its body two, and it reaches three tiles. The other classes draw no graphic.
    fn turret_fixture() -> crate::world::tests::Fixture {
        let mut fixture = crate::world::tests::Fixture::new();
        for class in &mut fixture.classes {
            class.graphic = -1;
        }
        let fighter = &mut fixture.classes[1];
        (fighter.graphic, fighter.turret_speed, fighter.model_scale) = (0, 1.0, 1.0);
        (fighter.maximum_angular_velocity, fighter.angular_acceleration) = (2.0, 8.0);
        fighter.range = 3.0;
        fixture
    }

    /// A turret fighter ordered to attack a citizen two tiles east: each tick its turret turns
    /// by the step (a radian a second) toward the target while the body keeps facing +y, it
    /// fires only once the target is inside half its 20° arc on the turret, and after the
    /// shot the turret holds on the target. Without the table the body turns instead. Two
    /// runs agree tick by tick, and a save carries the angles.
    #[test]
    fn a_turret_aims_and_the_body_stays() {
        let mut table = Table::new();
        table.add(0, &[straight([0.0, 0.0, 0.3])]).unwrap();
        let run = |world: &mut World<'_>| {
            world.set_war(1, 0, true);
            let tank = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let citizen = world.spawn(0, 2, 5.5, 3.5, None).unwrap();
            world.order_attack(1, tank, citizen);
            let mut seen = std::vec::Vec::new();
            for _ in 0..40 {
                world.step();
                let (t, c) = (*world.unit(tank).unwrap(), *world.unit(citizen).unwrap());
                seen.push((t.turret_angles[0], t.yaw, c.hit_points, world.checksum()));
            }
            seen
        };
        let mut fixture = turret_fixture();
        let mut world = fixture.world(3);
        world.set_turrets(&table);
        let seen = run(&mut world);
        let full = fixture_hit_points();
        for (tick, &(angle, yaw, _, _)) in seen.iter().enumerate().take(25) {
            #[allow(clippy::cast_precision_loss, reason = "a few ticks")]
            let expected = -0.05 * (tick + 1) as f32;
            assert!((angle - expected).abs() < 1.0e-4, "tick {tick}: {angle}");
            assert_eq!(yaw, 0.0, "the body keeps its facing");
        }
        let fired = seen.iter().position(|s| s.2 < full).expect("the turret fires");
        // Inside 10° of −π/2: from tick 28 (the turret at −1.40).
        assert!((27..=29).contains(&fired), "fired at tick {fired}");
        let last = seen.last().unwrap().0;
        assert!((last + PI / 2.0).abs() < 0.01, "held on the target: {last}");
        let mut other = turret_fixture();
        let mut again = other.world(3);
        again.set_turrets(&table);
        assert_eq!(seen, run(&mut again), "two runs agree, checksums and all");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut third = turret_fixture();
        let mut loaded = third.world(3);
        loaded.set_turrets(&table);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &world);
        let mut plain = turret_fixture();
        let mut untold = plain.world(3);
        let turned = run(&mut untold);
        assert!(turned[5].1 != 0.0 && turned[5].0 == 0.0, "no table: the body turns");
    }

    /// The citizen's hit points in the fixture.
    fn fixture_hit_points() -> u32 {
        let fixture = crate::world::tests::Fixture::new();
        fixture.classes[2].hit_points
    }

    /// The turret arc test: a backward turret (rotated by π) at angle 0 holds a point behind
    /// the body inside the arc and one ahead outside; every turret must hold it; a turret
    /// with no aim comes back to rest and stops there.
    #[test]
    fn every_turret_must_hold_the_point() {
        let mut table = Table::new();
        let backward =
            Turret { point: [0.0; 3], rotation: [-1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0] };
        table.add(0, &[backward]).unwrap();
        table.add(1, &[backward, straight([0.0; 3])]).unwrap();
        let mut fixture = turret_fixture();
        let mut world = fixture.world(3);
        world.set_turrets(&table);
        let tank = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let unit = *world.unit(tank).unwrap();
        assert!(world.inside_arc(&unit, (5.5, 3.5)), "behind, for a backward turret");
        assert!(!world.inside_arc(&unit, (5.5, 7.5)), "ahead is outside");
        assert!(world.faces(&unit, (5.5, 3.5)), "and faced within 2.5°");
        world.stats[fixture_classes() + 1].graphic = 1;
        let unit = *world.unit(tank).unwrap();
        assert!(!world.inside_arc(&unit, (5.5, 3.5)), "the forward turret does not hold it");
        let index = world.index_of(tank).unwrap();
        world.unit_mut(index).turret_angles[0] = 0.12;
        world.unit_mut(index).turret_angles[1] = -0.07;
        world.step();
        let angles = world.unit(tank).unwrap().turret_angles;
        assert_eq!((angles[0], angles[1]), (0.12f32 - 0.05, -0.07f32 + 0.05), "toward rest");
        world.step();
        let angles = world.unit(tank).unwrap().turret_angles;
        assert_eq!((angles[0], angles[1]), (0.12f32 - 0.05 - 0.05, 0.0), "and rests at 0");
    }

    /// A ship's turret turns on the body its hull's bob has pitched (`FUN_0062428c` copies
    /// `+0x130`, which 0054ecf5 rebuilt with the pitch): its heading now is the barrel's
    /// through the pitched rows, so a turret aimed abeam of the bow does not turn as one on a
    /// level hull does.
    #[test]
    fn a_ships_turret_turns_through_its_bob() {
        let mut table = Table::new();
        table.add(0, &[straight([0.0, 0.5, 0.4])]).unwrap();
        let aimed = |pitch: f32| {
            let mut fixture = turret_fixture();
            fixture.classes[1].unit_class = 4;
            fixture.classes[1].turret_speed = 100.0;
            let mut world = fixture.world(3);
            world.set_turrets(&table);
            world.set_war(1, 0, true);
            let ship = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let target = world.spawn(0, 2, 8.5, 9.5, None).unwrap();
            world.order_attack(1, ship, target);
            let index = world.index_of(ship).unwrap();
            world.unit_mut(index).attitude.pitch = pitch;
            let unit = *world.unit(ship).unwrap();
            let body = world.placement(&unit);
            world.turret_turn(index);
            let angle = world.unit(ship).unwrap().turret_angles[0];
            let scale = world.class_of(&unit).model_scale;
            let at = turret_point(&body, &world.turrets_of(&unit)[0], scale);
            let to = normalized((X87::load(8.5) - at[0]).store(), (X87::load(9.5) - at[1]).store());
            (angle, crate::scalar::atan2(-to.0, to.1))
        };
        let (level_angle, level_wanted) = aimed(0.0);
        let (angle, wanted) = aimed(0.3);
        assert!(level_angle != 0.0, "it turns at once");
        assert_ne!(wanted, level_wanted, "the turret itself stands elsewhere");
        assert_ne!(angle, level_angle, "and turns to another angle");
        assert!((angle - wanted).abs() < 2.0e-3, "onto its target: {angle} for {wanted}");
    }

    /// A target taken off the map, as one that boards a transport, stands at (-10000, -10000),
    /// and the turrets turn toward that place while the goal keeps it (`FUN_0062428c` reads
    /// the goal's unit at 006243a2 with no other test). Hunt game 40009 at ticks 7,429 and
    /// 7,430: a battleship's three turrets took up a heading of 2.355 for two ticks, and so
    /// bore on its next target two ticks before the port's did. A target deleted since stays
    /// where it was.
    #[test]
    fn the_turrets_aim_far_off_at_a_target_aboard() {
        use crate::behavior::{Goal, Target};
        let mut table = Table::new();
        table.add(0, &[straight([0.0, 0.0, 0.3])]).unwrap();
        let mut fixture = turret_fixture();
        let mut world = fixture.world(3);
        world.set_turrets(&table);
        let tank = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let prey = world.spawn(0, 2, 5.5, 3.5, None).unwrap();
        let (index, target) = (world.index_of(tank).unwrap(), world.index_of(prey).unwrap());
        let attack = Target::Unit { id: prey, tile: (5, 3) };
        world.unit_mut(index).action = crate::behavior::action::FACE_ENEMY_UNIT;
        world.unit_mut(index).goal = Goal { target: attack, player: true, attempts: 0 };
        let aim = |world: &World<'_>| world.turret_aim(&world.units()[crate::map::index(index)]);
        assert_eq!(aim(&world), Some((5.5, 3.5)), "where it stands");
        world.unit_mut(target).held = true;
        assert_eq!(aim(&world), Some((-10_000.0, -10_000.0)), "off the map");
        world.turret_turn(index);
        // From heading 0 the short way to 3π/4 is up; toward the prey (-π/2) it is down.
        let angle = world.unit(tank).unwrap().turret_angles[0];
        assert!((angle - 0.05).abs() < 1.0e-6, "a step toward it: {angle}");
        let gone = world.unit_mut(target);
        (gone.held, gone.alive, gone.deleted, gone.hit_points) = (false, false, true, 0);
        assert_eq!(aim(&world), Some((5.5, 3.5)), "deleted, still aimed at");
    }

    /// A medic's turret aims at its patient's position as an attacker's does at its target's (goal
    /// slot 10, 00612c20, asked at 006243ce with no test): one taken off the map stands at
    /// (-10000, -10000), so the turret turns toward that corner, a heading of 3π/4. Recorded game
    /// 516: medic 0x040001c3 kept such a patient to tick 22,940, and faced its next one, south-west
    /// of it, at 22,944 in NeoEE and at 22,952 in the port, which healed it later.
    #[test]
    fn a_medics_turret_aims_far_off_at_a_patient_aboard() {
        use crate::behavior::{Goal, Target};
        let mut table = Table::new();
        table.add(0, &[straight([0.0, 0.0, 0.3])]).unwrap();
        let mut fixture = turret_fixture();
        let mut world = fixture.world(3);
        world.set_turrets(&table);
        let medic = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let patient = world.spawn(1, 2, 5.5, 3.5, None).unwrap();
        let (index, at) = (world.index_of(medic).unwrap(), world.index_of(patient).unwrap());
        let heal = Target::heal(world.unit(patient).unwrap());
        world.unit_mut(index).action = crate::behavior::action::FACE_ENEMY_UNIT;
        world.unit_mut(index).goal = Goal { target: heal, player: true, attempts: 0 };
        let aim = |world: &World<'_>| world.turret_aim(&world.units()[crate::map::index(index)]);
        assert_eq!(aim(&world), Some((5.5, 3.5)), "where it stands");
        world.unit_mut(at).held = true;
        assert_eq!(aim(&world), Some((-10_000.0, -10_000.0)), "off the map");
        for _ in 0..60 {
            world.turret_turn(index);
        }
        let angle = world.unit(medic).unwrap().turret_angles[0];
        assert!((angle - 0.75 * PI).abs() < 1.0e-3, "3π/4 from heading 0: {angle}");
        assert!(world.faces(world.unit(medic).unwrap(), (2.5, 2.5)), "the next, south-west");
    }

    /// How many classes the fixture holds.
    fn fixture_classes() -> usize {
        crate::world::tests::Fixture::new().classes.len()
    }
}
