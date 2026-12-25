//! A ship's sinking (`notes/movement.md` 6.1, `notes/actions.md` 3.4): a dying unit on the
//! naval model tips toward its bow or stern and goes down, and its death is over once its model
//! is under the water.
//!
//! - **Who sinks.** Dying (6000) sets physics action 2 (`PlayDeathEffects_00620122`), which
//!   `EEPhysicsModel::RunPhysicsAction` (00549f82) runs as the model's slot 12 from the class's
//!   update (`EEUCBasicPriest::UpdateUnit` 00600664 and kin), for a unit on the map. On the
//!   naval model (`crate::physics::Model::Naval`) that is `EEPMNaval::UpdateSinking` (0054f49b).
//!   A naval building collapses as every building does (`crate::death`).
//! - **The tip** (0054f49b, read from the disassembly). The forward axis `(0, 1, 0)` through the
//!   held transformation gives the yaw (`UMArcTan2(−f.x, f.y)`, stored) and the pitch
//!   (`UMArcCos(−f.z) − π/2`, kept on the stack). Facing between −π/4 and 3π/4 with a pitch rate
//!   (`u+0x180`) not below 0, the ship noses up toward 0.4π (`DAT_0082d0cc`) while below it;
//!   otherwise it noses down toward −0.4π (`DAT_0082d080`) while above it, through the naval
//!   pitch controller (slot 6, `EEPMNaval::UpdatePitch` 0054f6c8). It rolls by half the pitch's
//!   size, toward one side facing past π/4 or before −3π/4 and the other between, unless its
//!   class's model scale (`+0x42c`) is above 3 (`DAT_00825ac4`), and the orientation is rebuilt
//!   from the three (`SetOrientationYPR`). Its height falls by `|pitch| / π · top speed
//!   (class +0x430) · dt`.
//! - **The end** (condition 6000, the same code in `EEUCNaval`'s and `EEUCNavalTransport`'s slot
//!   39, `EvaluateConditionBelowGround_006066a1`, `EEUCNavalCitizen::EvaluateCondition` 00606ef0
//!   and `EEUCNavalPriest::EvaluateCondition` 006071af, read from the disassembly): the unit's
//!   transformation composed with its model's frame transformation, scaled by the unit's scale
//!   (`+0x174`) and given the unit's position back, takes the frame's bounding box
//!   (`GEBoundingBox::Transform`); the death is over when the box's top is below 0.
//! - **The warships** (unit class 4). Their Dying entry (`EEUCNaval::EnterAction` 006063de)
//!   clears the three rates and the speed, as the submarines' below does.
//!
//! - **The aircraft carriers** (unit class 21, `EEUCNavalBuilding`). They end as the boats do
//!   (`EvaluateCondition` 00606cc0, its slot 56 `IsModelBelowZero` 00606b3a) and sink twice a
//!   tick: `EEUCNavalBuilding::UpdateUnit` (00606d22) runs the physics action and then the
//!   building's update (00601c1f), which runs it again while it is 2. That update, for a class
//!   with no attack, is the production's and steps no animation.
//!
//! - **The submarines and sea animals** (unit classes 10 and 27, `crate::submerged`). Their
//!   Dying entry (`EEUCSubmergedNaval::EnterAction` 006088a7, both tables' slot 29) clears the
//!   three rates (`u+0x17c` to `+0x184`) and the speed and stops them. Their slot 12
//!   (`EEPMSubmergedNaval::UpdateSinking` 00551af6, the sea animals' through the thunk
//!   00551359, read from the disassembly) is the ships' but for four things: the pitch rate
//!   does not choose the way they tip, only the facing does; they tip to a tenth of π
//!   (`DAT_0082d0ec`, `DAT_0082d0e8`), and a nose at or past it is steered back down where a
//!   ship's holds (the branch at 00551bdd leads into the other facings' test); the pitch goes through the base's controller
//!   (`EEPhysicsModel::UpdatePitch` 005480a2, `crate::flight::pitch_turn`), held to the class's
//!   top angular speed; and they roll by five times the pitch's size (`DAT_00825acc`,
//!   `DAT_0082c714`), whatever the model's scale. Their death is over
//!   (`EEUCSubmergedNaval::EvaluateCondition` 00608ac7) once their height is below the terrain
//!   mesh's at their place (`PointWithTerrainHeight_004c0201`); never off the mesh, which
//!   gives their own height back.
//!
//! **[port]** The held transformation is `SetOrientationYPR(yaw, pitch, roll)` of the unit's
//! yaw, its attitude's pitch and the roll the sinking gives that pitch, which is recomputed
//! rather than kept: `(|p| · ±0.5)` stored equals `|p stored| · ±0.5`, so it is exact after
//! a sinking step; before the first one the original's roll is the hull's 0 ([`shown`]). Every
//! reader of the body's transformation takes both (`World::placement`): the soldier whose
//! target died that tick picks his next spot from its tilted aim point. Without the models the end is the death animation's.

use crate::classes::Class;
use crate::physics::Model;
use crate::scalar::{HALF_PI, X87, atan2};
use crate::submerged::submerged;
use crate::time::Step;
use crate::units::Unit;
use crate::world::World;

/// The pitch a sinking ship tips toward, nose up or down (`DAT_0082d0cc`, `DAT_0082d080`).
const TIP: f32 = f32::from_bits(0x3fa0_d97c);
/// The pitch a sinking submarine or sea animal tips toward (`DAT_0082d0ec`, and
/// `DAT_0082d0e8` its negation).
const SUBMERGED_TIP: f32 = f32::from_bits(0x3ea0_d97c);
/// Its roll's share of the pitch (`DAT_00825acc`, `DAT_0082c714`).
const SUBMERGED_ROLL_SHARE: f32 = 5.0;
/// Facings that tip it nose up: from −π/4 (`DAT_0082c5c0`) to 3π/4 (`DAT_0082d0d0`).
const NOSE_UP_FROM: f32 = f32::from_bits(0xbf49_0fdb);
const NOSE_UP_TO: f32 = f32::from_bits(0x4016_cbe4);
/// Facings that roll it one way: before −3π/4 (`DAT_0082d0c8`) or past π/4 (`DAT_0082b668`).
const ROLL_BEFORE: f32 = f32::from_bits(0xc016_cbe4);
const ROLL_PAST: f32 = f32::from_bits(0x3f49_0fdb);
/// A model scale above this does not roll (`DAT_00825ac4`).
const ROLL_SCALE_MAX: f32 = 3.0;
/// The roll's share of the pitch (`DAT_00824ad0`, `DAT_0082ab5c`).
const ROLL_SHARE: f32 = 0.5;
/// 1/π (`DAT_0082d0a0`): the height falls by the pitch over π times the top speed.
const INVERSE_PI: f32 = f32::from_bits(0x3ea2_f983);
/// The unit classes whose death ends under the water: the warships (4), naval priests (14),
/// naval transports (18), the naval buildings, which are the aircraft carriers (21), and naval
/// citizens, the fishing boats (22).
const ENDS_UNDER_WATER: [i32; 5] = [WARSHIP, 14, 18, 21, 22];
/// The warships' unit class (`EEUCNaval`, vtable 008333e8).
pub(crate) const WARSHIP: i32 = 4;
/// The aircraft carriers' unit class (`EEUCNavalBuilding`, vtable 00832da8).
pub(crate) const NAVAL_BUILDING: i32 = 21;

const _: () = assert!(TIP > 0.0 && TIP < HALF_PI, "a tip short of upright");
const _: () = assert!(NOSE_UP_FROM < 0.0 && NOSE_UP_TO > 0.0 && ROLL_BEFORE < -ROLL_PAST);

/// The naval pitch controller (`EEPMNaval::UpdatePitch` 0054f6c8, read from the disassembly):
/// the error `aim − current` stored; its state (`EEPMNaval` slot 10, 0054f7c7) accelerates while
/// `|error|` is above `(n + 1)·n·0.5·dt²·a`, `n = T·|rate| / a` on the stack, with `a` the
/// class's angular acceleration (`+0x43c`) and `T` the ticks a second; accelerating adds `a·dt`
/// toward the error and holds the rate to the class's top speed (`+0x430`) on that side;
/// braking takes `a·dt` off toward 0 and stops at 0. The new pitch is the unrounded rate times
/// `dt` plus `current`, stored. Returns the pitch and the rate, stored.
fn naval_pitch((current, rate): (f32, f32), class: &Class, aim: f32, step: &Step) -> (f32, f32) {
    let dt = step.seconds;
    let (accel, top) = (class.angular_acceleration, class.maximum_velocity);
    let error = aim - current;
    let n = X87::load(step.ticks_per_second) * X87::load(rate).abs() / accel;
    let brake = (n + 1.0) * n * 0.5 * (X87::load(dt) * dt) * accel;
    // `fcompp`: the error's size against the unrounded braking angle.
    let accelerate = X87::load(error).abs() > brake;
    let change = X87::load(accel) * dt;
    let next = match (accelerate, error >= 0.0) {
        (true, true) => {
            let faster = change + rate;
            if faster > top { X87::load(top) } else { faster }
        }
        (true, false) => {
            let faster = rate - change;
            if faster >= -top { faster } else { X87::load(-top) }
        }
        (false, true) => {
            let slower = rate - change;
            if slower >= 0.0 { slower } else { X87::load(0.0) }
        }
        (false, false) => {
            let slower = X87::load(1.0) * accel * dt + rate;
            if slower <= 0.0 { slower } else { X87::load(0.0) }
        }
    };
    let pitch = (next * dt + current).store();
    assert!(pitch.is_finite(), "a pitch");
    assert!(next.store().is_finite(), "a rate");
    (pitch, next.store())
}

/// The roll a sinking ship of `class` takes at `yaw` and `pitch` (0054f5e4..0054f642).
fn roll_of(class: &Class, yaw: f32, pitch: X87) -> f32 {
    let submerged = submerged(class.unit_class);
    if !submerged && class.model_scale > ROLL_SCALE_MAX {
        return 0.0;
    }
    let size = if submerged { SUBMERGED_ROLL_SHARE } else { ROLL_SHARE };
    let share = if (ROLL_BEFORE..=ROLL_PAST).contains(&yaw) { -size } else { size };
    let roll = (pitch.abs() * share).store();
    assert!(roll.is_finite(), "a roll");
    assert!(roll == 0.0 || roll.is_sign_negative() == (share < 0.0), "toward its side");
    roll
}

/// Whether units of `class` sink as they die: ships and what moves under water, no building.
fn sinking_class(class: &Class) -> bool {
    let naval = crate::physics::model(class.unit_class) == Model::Naval;
    let sinking = (naval || submerged(class.unit_class)) && !crate::units::is_building(class);
    assert!(!sinking || crate::collision::on_water(class.unit_class), "from the water");
    assert!(!sinking || !crate::physics::airborne(class.unit_class), "no flier sinks");
    sinking
}

/// The pitch and roll a body that sank, or is sinking, shows; `None` for any other unit.
pub(crate) fn shown(unit: &Unit, class: &Class) -> Option<(f32, f32)> {
    if unit.alive || !crate::death::FAMILY.contains(&unit.action) || !sinking_class(class) {
        return None;
    }
    let pitch = unit.attitude.pitch;
    // Killed and not yet updated, it still lies as its last step left it, without a roll. Its
    // rate is 0 from its entry until its first sinking step, and later only as it brakes at its
    // tip.
    let tip = if submerged(class.unit_class) { SUBMERGED_TIP } else { TIP };
    let waits = unit.attitude.pitch_rate == 0.0 && pitch.abs() < tip * 0.5;
    let roll = if waits { 0.0 } else { roll_of(class, unit.yaw, X87::load(pitch)) };
    // One long step can carry it past upright: its next one reads the angle back within a quarter
    // turn, and nothing in the original bounds it before that (0054f49b).
    assert!(pitch.is_finite(), "a pitch");
    assert!(roll.is_finite(), "a roll");
    Some((pitch, roll))
}

/// The pitch a sinking step reads back from a transformation whose forward axis falls by
/// `forward` (`+0x174`'s tenth number): `UMArcCos(-f.z) - π/2`, stored.
pub(crate) fn pitch_read(forward: f32) -> f32 {
    assert!(forward.is_finite(), "an axis");
    let pitch = (rts_engine::trig::arc_cos(-forward.clamp(-1.0, 1.0)) - HALF_PI).store();
    let pitch = pitch.clamp(-HALF_PI, HALF_PI);
    assert!(pitch.is_finite(), "a pitch");
    pitch
}

/// The least a building raised from a ruin leans: a tick's collapse gives a ruin 0.0035 at the
/// default speed, while a level building's transformation is off by a few units in the last place
/// (-3.6e-7 in the campaigns' files), which is no lean.
const LEAN_MIN: f32 = 1e-4;

/// The pitch a sinking hull or a fallen building of `class` goes on from, as its record gives
/// it, or a garrison building raised from a ruin stands with (`World::fallen_garrison_turn`), or
/// `None` for any other unit: the angle `kept` (`+0x18c`) when it makes the transformation's own
/// `forward`, else the one read back. A living ship's is its bob's (`World::naval_pitch`).
pub(crate) fn pitch_saved(unit: &Unit, class: &Class, (kept, forward): (f32, f32)) -> Option<f32> {
    let garrison = crate::units::is_building(class) && class.garrison_capacity > 0;
    let raised = unit.alive && garrison && forward.abs() >= LEAN_MIN;
    let tilted = raised || shown(unit, class).is_some() || crate::death::tips(unit, class);
    if !forward.is_finite() || !tilted {
        return None;
    }
    let same = |pitch: f32| crate::scalar::sin(pitch).to_bits() == forward.to_bits();
    let kept = (kept.is_finite() && kept.abs() <= HALF_PI && same(kept)).then_some(kept);
    let pitch = kept.unwrap_or_else(|| pitch_read(forward));
    assert!(!unit.alive || raised, "a body, or one raised from it");
    assert!(pitch.abs() <= HALF_PI, "at most upright");
    Some(pitch)
}

impl World<'_> {
    /// Whether `unit`, dying, sinks: a ship or an underwater unit, not a building, on the map.
    /// Fish (object 0x13b) do not: `EEUCNaval::UpdateUnit` (0060686f) gives them the update of
    /// `FUN_006067a4`, which runs no physics action and only counts the rot timer down.
    pub(crate) fn sinks(&self, unit: &Unit) -> bool {
        let fish = unit.class == crate::struck::UNSTRUCK_OBJECT;
        let sinks = sinking_class(self.class_of(unit)) && !unit.held && !fish;
        assert!(!sinks || !unit.alive, "only the dying sink");
        assert!(!sinks || unit.z.is_finite(), "a height to sink from");
        sinks
    }

    /// A dying ship's sinking in a tick: one step, or two for an aircraft carrier, whose update
    /// (00606d22) runs its physics action and then the building's update, which runs it again.
    pub(crate) fn sink_bodies(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(!unit.alive, "a body");
        let carrier = self.class_of(&unit).unit_class == NAVAL_BUILDING;
        self.sink_step(index);
        if carrier {
            self.sink_step(index);
        }
        assert!(self.units()[crate::map::index(index)].id == unit.id, "the same body");
    }

    /// The Dying entry of a warship (006063de), submarine or sea animal (006088a7): its rates
    /// and speed are 0 and its waypoints gone. A transformation a stop had levelled
    /// (`Unit::kept_yaw`) is the one it sinks from.
    pub(crate) fn begin_sinking(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(!unit.alive, "a dying unit");
        let unit_class = self.class_of(&unit).unit_class;
        if !(submerged(unit_class) || unit_class == WARSHIP) || unit.held {
            return;
        }
        let sinking = self.unit_mut(index);
        (sinking.yaw_rate, sinking.attitude.pitch_rate, sinking.speed) = (0.0, 0.0, 0.0);
        (sinking.waypoint_count, sinking.waypoint_next) = (0, 0);
        if sinking.kept_yaw.take().is_some() {
            sinking.attitude.pitch = 0.0;
        }
        assert_eq!(sinking.waypoints_left(), 0, "stopped");
    }

    /// A submarine's or sea animal's `DyingAnimationFinished` (00608ac7): its height is below
    /// the terrain mesh's at its place.
    pub(crate) fn below_floor(&self, unit: &Unit) -> bool {
        assert!(submerged(self.class_of(unit).unit_class), "under water");
        let tile = (crate::flight::floor_tile(unit.x), crate::flight::floor_tile(unit.y));
        if self.map().tile(tile.0, tile.1).is_none() {
            return false;
        }
        let floor = self.map().height_at(unit.x, unit.y).unwrap_or(unit.z);
        assert!(floor.is_finite(), "a height");
        floor > unit.z
    }

    /// One tick of a dying ship (`EEPMNaval::UpdateSinking` 0054f49b) or underwater unit
    /// (`EEPMSubmergedNaval::UpdateSinking` 00551af6); see the module's description. Its place on the map stays; its yaw, pitch, pitch rate and height change.
    pub(crate) fn sink_step(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(self.sinks(&unit), "a sinking ship");
        let class = self.rules.classes[usize::from(unit.class)];
        let step = *self.time_step();
        let held = crate::models::oriented(unit.yaw, unit.attitude.pitch, 0.0, [0.0; 3]);
        // The forward axis is the second column, which the roll does not touch.
        let (fx, fy, fz) = (held[1], held[5], held[9]);
        let yaw = atan2(-fx, fy);
        let mut pitch = rts_engine::trig::arc_cos(-fz) - HALF_PI;
        let mut rate = unit.attitude.pitch_rate;
        let under = submerged(class.unit_class);
        let nose_up = (NOSE_UP_FROM..=NOSE_UP_TO).contains(&yaw) && (under || rate >= 0.0);
        let tip = if under { SUBMERGED_TIP } else { TIP };
        // At its tip a ship holds; an underwater unit falls through to the other facings'
        // branch (the `jae 00551bf1` at 00551bdd), which turns it back down.
        let up = nose_up && (!under || pitch < tip);
        let aim = if up { tip } else { -tip };
        let short = if up { pitch < tip } else { pitch > -tip };
        if short {
            let held = (pitch.store(), rate);
            let (next, next_rate) = if under {
                crate::flight::pitch_turn(held, self.rates_of(&unit).turning(), aim, &step)
            } else {
                naval_pitch(held, &class, aim, &step)
            };
            (pitch, rate) = (X87::load(next), next_rate);
        }
        let roll = roll_of(&class, yaw, pitch);
        let stored = pitch.store();
        let fall = X87::load(stored).abs() * INVERSE_PI * class.maximum_velocity * step.seconds;
        let z = (X87::load(unit.z) - fall).store();
        let ship = self.unit_mut(index);
        (ship.yaw, ship.attitude.pitch, ship.attitude.pitch_rate, ship.z) = (yaw, stored, rate, z);
        assert!(z <= unit.z || stored == 0.0, "it only goes down");
        assert!(roll.is_finite() && yaw.abs() <= crate::scalar::PI, "an orientation");
    }

    /// A ship's `DyingAnimationFinished` (a warship's and a transport's 006066a1, a naval
    /// priest's 006071af, a fishing boat's 00606ef0, and an aircraft carrier's 00606cc0 with its
    /// `IsModelBelowZero` 00606b3a, the same code): its
    /// frame's bounding box, through its transformation and model, lies below the water. `None`
    /// for any other unit, or without the models or the box.
    pub(crate) fn under_water(&self, unit: &Unit) -> Option<bool> {
        let class = self.class_of(unit);
        if !ENDS_UNDER_WATER.contains(&class.unit_class) {
            return None;
        }
        let body = self.body_of(unit)?;
        let bounds = body.model.bounds(body.frame)?;
        let base = &self.rules.classes[usize::from(unit.class)];
        let roll = roll_of(base, unit.yaw, X87::load(unit.attitude.pitch));
        let position = [unit.x, unit.y, unit.z];
        let held = crate::models::oriented(unit.yaw, unit.attitude.pitch, roll, position);
        let frame = crate::physical::rows_of(&body.model.frame_transform(body.frame));
        let mut rows = crate::physical::scaled(
            &crate::physical::compose(&held, &frame),
            [unit.scale, unit.scale, unit.scale],
        );
        (rows[3], rows[7], rows[11]) = (unit.x, unit.y, unit.z);
        let [min, max] = bounds;
        let placed = crate::physical::Bounds { min, max }.transformed(&rows);
        assert!(placed.min[2] <= placed.max[2], "an ordered box");
        assert!(body.frame < body.model.frames, "a frame of its model");
        Some(placed.max[2] < 0.0)
    }
}

#[cfg(test)]
mod tests {
    //! The sinking's tip and fall against the instructions of 0054f49b and 0054f6c8, and a
    //! naval priest's body through its death in a fixture world.
    use super::*;
    use crate::world::tests::Fixture;

    /// A ship class: top speed 2, angular acceleration 1, model scale 1.
    fn ship() -> Class {
        Class {
            unit_class: 14,
            maximum_velocity: 2.0,
            angular_acceleration: 1.0,
            maximum_angular_velocity: 1.0,
            model_scale: 1.0,
            ..Class::default()
        }
    }

    /// From rest, the controller speeds the rate by `a·dt` toward the aim and moves the pitch
    /// by the new rate times `dt`; at the top speed it holds; braking stops at 0.
    #[test]
    fn the_naval_pitch_controller_accelerates_and_brakes() {
        let step = Step::STANDARD;
        let class = ship();
        let (pitch, rate) = naval_pitch((0.0, 0.0), &class, TIP, &step);
        assert_eq!(rate, 0.05, "a·dt");
        let expected = (X87::load(0.05) * step.seconds).store();
        assert_eq!(pitch, expected, "the rate times dt");
        let (_, held) = naval_pitch((0.0, 2.0), &class, TIP, &step);
        assert!(held <= 2.0, "held to the top speed");
        // Close to the aim with a rate, it brakes toward 0 and no further.
        let (_, braked) = naval_pitch((TIP - 0.001, 0.04), &class, TIP, &step);
        assert_eq!(braked, 0.0, "braking stops at 0");
        let (_, down) = naval_pitch((0.0, 0.0), &class, -TIP, &step);
        assert_eq!(down, -0.05, "toward a negative aim");
    }

    /// A ship facing +y (yaw 0) tips nose up and rolls the other way; facing past π/4 it rolls
    /// the first way; a model scaled past 3 does not roll.
    #[test]
    fn the_roll_follows_the_facing_and_the_scale() {
        let class = ship();
        let pitch = X87::load(0.4);
        assert_eq!(roll_of(&class, 0.0, pitch), -0.2);
        assert_eq!(roll_of(&class, 1.0, pitch), 0.2);
        assert_eq!(roll_of(&class, -2.5, -pitch), 0.2, "the size of the pitch");
        let big = Class { model_scale: 3.5, ..class };
        assert_eq!(roll_of(&big, 0.0, pitch), 0.0);
    }

    /// A naval priest killed on the water sinks: each tick its body tips toward 0.4π and goes
    /// down by `|pitch|/π · 2 · 0.05`, never rising, its place kept; without the models its death
    /// still ends by its animation.
    #[test]
    fn a_dying_ship_tips_and_goes_down() {
        let mut fixture = Fixture::new();
        let class = ship();
        let own = &mut fixture.classes[1];
        (own.unit_class, own.maximum_velocity) = (class.unit_class, class.maximum_velocity);
        (own.angular_acceleration, own.model_scale) = (class.angular_acceleration, 1.0);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let start = world.units()[crate::map::index(index)];
        assert!(world.sinks(&start), "a dying ship on the map");
        let mut previous = start;
        for _ in 0..40 {
            world.sink_step(index);
            let now = world.units()[crate::map::index(index)];
            assert!(now.z <= previous.z, "it goes down");
            assert!(now.attitude.pitch >= previous.attitude.pitch, "nose up");
            assert_eq!((now.x, now.y), (start.x, start.y), "its place kept");
            previous = now;
        }
        assert!(previous.attitude.pitch > 0.3, "well tipped: {}", previous.attitude.pitch);
        assert!(previous.z < start.z - 0.05, "well down: {}", previous.z);
        assert_eq!(world.under_water(&previous), None, "no models in the fixture");
    }

    /// One tick of 1.6 s, as a game at a crawl has them, tips a boat 1.12 further than the 1.11
    /// it had: past upright, which its placement takes as it comes (the fleets' game of seed
    /// 5004 stopped there).
    #[test]
    fn a_long_tick_tips_a_boat_past_upright() {
        let mut fixture = Fixture::new();
        let class = ship();
        let own = &mut fixture.classes[1];
        (own.unit_class, own.maximum_velocity) = (class.unit_class, class.maximum_velocity);
        (own.angular_acceleration, own.model_scale) = (class.angular_acceleration, 1.0);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        world.unit_mut(index).attitude.pitch = -2.234_463_2;
        world.unit_mut(index).attitude.pitch_rate = -0.7;
        let body = world.units()[crate::map::index(index)];
        assert!(world.placement(&body).iter().all(|number| number.is_finite()), "a placement");
        world.sink_step(index);
        let next = world.units()[crate::map::index(index)].attitude.pitch;
        assert!(next.abs() <= HALF_PI, "read back within a quarter turn: {next}");
    }

    /// A ship killed with its bow up by its bob keeps its transformation until it first sinks,
    /// and from that step on the transformation everything reads (`World::placement`) is
    /// `SetOrientationYPR(yaw, pitch, roll)` (0054f5f0) with the roll half the pitch's size,
    /// away from +x facing +y: the z of its right axis is `cos(pitch)·sin(roll)`, against
    /// doubles. NeoEE's War Raft of mixed game 5013 showed one after its first step (tick 4158).
    #[test]
    fn a_sinking_ships_transformation_takes_its_roll() {
        let mut fixture = Fixture::new();
        let class = ship();
        let own = &mut fixture.classes[1];
        (own.unit_class, own.maximum_velocity) = (class.unit_class, class.maximum_velocity);
        (own.angular_acceleration, own.model_scale) = (class.angular_acceleration, 1.0);
        let mut world = fixture.world(1);
        let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).attitude.pitch = 0.03;
        let afloat = world.placement(&world.units()[crate::map::index(index)]);
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        let killed = world.placement(&world.units()[crate::map::index(index)]);
        assert_eq!(killed, afloat, "nothing moved yet");
        assert_eq!(killed[8], 0.0, "no roll");
        world.sink_step(index);
        let sunk = world.units()[crate::map::index(index)];
        let rows = world.placement(&sunk);
        let pitch = f64::from(sunk.attitude.pitch);
        assert!(pitch > 0.03, "tipped on");
        // Negative facing +y, as NeoEE's -0.0168635 at a heading of -1.65 and a pitch of 0.0335.
        let expected = (pitch * -0.5).sin() * pitch.cos();
        // The engine's sine comes from a table, coarser than a double's.
        assert!((f64::from(rows[8]) - expected).abs() < 2.0e-4, "{} {expected}", rows[8]);
        assert!((f64::from(rows[9]) - pitch.sin()).abs() < 2.0e-4, "and pitched");
    }

    /// The controller's four branches (0054f7c7): accelerating down is held to the negative top
    /// speed; near the aim, braking from a positive rate stops at 0 and from a negative rate
    /// toward 0 without passing it; a rate already past the braking angle keeps accelerating.
    #[test]
    fn the_pitch_controller_holds_the_top_and_brakes_each_way() {
        let step = Step::STANDARD;
        let class = ship();
        let quick = Class { angular_acceleration: 10.0, ..class };
        let (_, down) = naval_pitch((0.0, -1.9), &quick, -TIP, &step);
        assert_eq!(down, -2.0, "held to the negative top speed");
        let (_, braking) = naval_pitch((0.0, -2.0), &class, -TIP, &step);
        assert_eq!(braking, -1.95, "too fast to stop short: it brakes by a·dt");
        // Braking (error 0.001 under the braking angle 0.0018 for rate 0.04).
        let (_, up_brake) = naval_pitch((TIP - 0.001, 0.04), &class, TIP, &step);
        assert_eq!(up_brake, 0.0, "positive rate, error above: stops at 0");
        let (_, slow) = naval_pitch((TIP - 0.001, 0.1), &class, TIP, &step);
        assert!((slow - 0.05).abs() < 1e-6, "a faster rate comes down by a·dt: {slow}");
        let (_, down_brake) = naval_pitch((-TIP + 0.001, -0.04), &class, -TIP, &step);
        assert_eq!(down_brake, 0.0, "negative rate, error below: stops at 0");
        let (_, down_slow) = naval_pitch((-TIP + 0.001, -0.1), &class, -TIP, &step);
        assert!((down_slow + 0.05).abs() < 1e-6, "{down_slow}");
        // Far from the aim at full speed, it keeps accelerating, held to the top.
        let (pitch, rate) = naval_pitch((0.0, 1.9), &quick, TIP, &step);
        assert_eq!(rate, 2.0, "held to the top");
        assert!(pitch > 0.0);
    }

    /// The roll's edges (0054f5e4..0054f642): facing at either bound still rolls the first
    /// way (the bounds are inclusive), a model scale of exactly 3 still rolls, and a level hull
    /// does not roll.
    #[test]
    fn the_roll_bounds_are_inclusive() {
        let class = Class { model_scale: 3.0, ..ship() };
        let pitch = X87::load(0.4);
        assert_eq!(roll_of(&class, ROLL_PAST, pitch), -0.2, "at the upper bound");
        assert_eq!(roll_of(&class, ROLL_BEFORE, pitch), -0.2, "at the lower bound");
        assert_eq!(roll_of(&class, ROLL_PAST + 0.001, pitch), 0.2, "just past");
        assert_eq!(roll_of(&class, 0.0, X87::load(0.0)), 0.0, "level");
        assert_eq!(NOSE_UP_FROM, -ROLL_PAST, "-π/4 twice over");
    }

    /// Only a dying ship on the naval model sinks: a land unit, or a ship another holds, does
    /// not, and every ship, but no land unit, ends under the water.
    #[test]
    fn who_sinks_and_who_ends_under_the_water() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 14;
        fixture.classes[2].unit_class = 5;
        fixture.classes[3].unit_class = 4;
        let mut world = fixture.world(1);
        let mut dying = |class: u16, x: f32| {
            let id = world.spawn(1, class, x, 3.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            world.units()[crate::map::index(index)]
        };
        let ship = dying(1, 3.5);
        let walker = dying(2, 5.5);
        let other = dying(3, 7.5);
        assert!(world.sinks(&ship));
        assert!(!world.sinks(&walker), "a land unit");
        assert!(!world.sinks(&Unit { held: true, ..ship }), "held by another");
        assert_eq!(world.under_water(&walker), None, "not an ending of its class");
        assert!(world.sinks(&other), "a warship");
        assert_eq!((other.yaw_rate, other.speed), (0.0, 0.0), "its entry clears them");
        assert_eq!(ENDS_UNDER_WATER, [4, 14, 18, NAVAL_BUILDING, 22]);
        let sinking = |c: &i32| crate::physics::model(*c) == Model::Naval;
        assert!(ENDS_UNDER_WATER.iter().all(|c| sinking(c) || *c == NAVAL_BUILDING), "ships");
    }

    /// An aircraft carrier's body (unit class 21, no attack) takes two sinking steps a tick
    /// (00606d22, 00601c1f), where another ship takes one, and its animation does not step; fish
    /// (object 0x13b) take none (0060686f).
    #[test]
    fn a_carrier_sinks_twice_a_tick_and_fish_not_at_all() {
        let mut fixture = Fixture::new();
        fixture.classes[1] = Class { attack: 0.0, ..ship_of(fixture.classes[1]) };
        fixture.classes[2] = ship_of(fixture.classes[2]);
        fixture.classes[1].unit_class = NAVAL_BUILDING;
        let mut world = fixture.world(1);
        let bodies = [1u16, 2].map(|class| {
            let x = f32::from(class) * 3.0 + 0.5;
            let id = world.spawn(1, class, x, 3.5, None).unwrap();
            world.index_of(id).unwrap()
        });
        for index in bodies {
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            assert_eq!(world.units()[crate::map::index(index)].action, crate::death::DYING);
        }
        let [carrier, boat] = bodies;
        let twin = world.units()[crate::map::index(carrier)];
        world.sink_step(carrier);
        world.sink_step(carrier);
        let twice = world.units()[crate::map::index(carrier)];
        (world.unit_mut(carrier).z, world.unit_mut(carrier).attitude) = (twin.z, twin.attitude);
        let once = world.units()[crate::map::index(boat)];
        world.sink_bodies(carrier);
        world.sink_bodies(boat);
        let after = |world: &World<'_>, at: u32| world.units()[crate::map::index(at)];
        assert_eq!(after(&world, carrier).z, twice.z, "two steps");
        assert_eq!(after(&world, carrier).attitude.pitch, twice.attitude.pitch, "both");
        assert!(after(&world, boat).attitude.pitch < twice.attitude.pitch, "one step tips less");
        assert!(after(&world, boat).attitude.pitch > once.attitude.pitch, "but tips");
        let fish = Unit { class: crate::struck::UNSTRUCK_OBJECT, ..once };
        assert_ne!(fish.class, once.class);
        assert_eq!(crate::struck::UNSTRUCK_OBJECT, 0x13b, "fish have their own update");
    }

    /// A living carrier with no attack stands on its animation's first frame tick after tick
    /// (00606d22, 00624df8), where an armed one's steps.
    #[test]
    fn an_unarmed_carrier_s_animation_stands() {
        for (attack, steps) in [(0.0, false), (5.0, true)] {
            let mut fixture = Fixture::new();
            fixture.classes[1] = Class { attack, ..ship_of(fixture.classes[1]) };
            fixture.classes[1].unit_class = NAVAL_BUILDING;
            for animation in &mut fixture.classes[1].animations {
                (animation.start, animation.end, animation.looping) = (0, 9, true);
                (animation.frame_milliseconds, animation.loop_delay_milliseconds) = (50, 0);
            }
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
            let first = world.unit(id).unwrap().frame;
            let stepped = (0..4).any(|_| {
                world.step();
                world.unit(id).unwrap().frame != first
            });
            assert_eq!(stepped, steps, "attack {attack}");
        }
    }

    /// `class` as a ship of the fishing boats' class, top speed 2.
    fn ship_of(class: Class) -> Class {
        let ship = ship();
        Class {
            unit_class: 22,
            maximum_velocity: ship.maximum_velocity,
            angular_acceleration: ship.angular_acceleration,
            model_scale: 1.0,
            ..class
        }
    }

    /// A submarine (unit class 10) or shark (27) killed under way stops, and each tick tips by
    /// the base's pitch controller, rolls by five times the pitch and goes down by
    /// `|pitch|/π · top speed · dt`, against doubles; its death ends once it is below the floor.
    #[test]
    fn a_dying_submarine_sinks_below_the_floor() {
        for unit_class in [10, 27] {
            let mut fixture = Fixture::new();
            let own = &mut fixture.classes[1];
            (own.unit_class, own.maximum_velocity, own.acceleration) = (unit_class, 2.0, 1.0);
            (own.angular_acceleration, own.maximum_angular_velocity) = (1.0, 0.5);
            own.model_scale = 4.0;
            let mut world = fixture.world(1);
            let id = world.spawn(1, 1, 3.5, 3.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.speed, unit.yaw_rate, unit.attitude.pitch_rate) = (1.5, 0.4, 0.2);
            (unit.hit_points, unit.z, unit.yaw) = (0, 0.5, 0.0);
            world.kill(index);
            let dying = world.units()[crate::map::index(index)];
            assert_eq!((dying.speed, dying.yaw_rate, dying.attitude.pitch_rate), (0.0, 0.0, 0.0));
            assert!(world.sinks(&dying) && !world.below_floor(&dying));
            let (mut pitch, mut rate, mut z) = (0.0f64, 0.0f64, 0.5f64);
            let mut ticks = 0u32;
            while !world.below_floor(&world.units()[crate::map::index(index)]) && ticks < 400 {
                world.sink_step(index);
                if ticks < 8 {
                    rate = (rate + 0.05).min(0.5);
                    pitch += rate * 0.05;
                }
                let now = world.units()[crate::map::index(index)];
                if ticks < 8 {
                    z -= pitch / core::f64::consts::PI * 2.0 * 0.05;
                    assert!((f64::from(now.attitude.pitch) - pitch).abs() < 1.0e-3);
                    assert!((f64::from(now.z) - z).abs() < 1.0e-3, "{} {z}", now.z);
                    let (_, roll) = shown(&now, &ship()).unwrap_or_default();
                    assert!(roll <= 0.0, "toward one side");
                }
                assert!(now.attitude.pitch.abs() < SUBMERGED_TIP + 0.05, "about its tip");
                ticks += 1;
            }
            let sunk = world.units()[crate::map::index(index)];
            assert!(ticks > 20 && ticks < 400, "{ticks} ticks to the floor");
            assert!(sunk.z < 0.0, "below the fixture's floor at 0");
            let (pitch, roll) = shown(&sunk, world.class(1).unwrap()).expect("a sunk body");
            assert_eq!(roll, (X87::load(pitch).abs() * -5.0).store(), "five times, at scale 4");
        }
    }

    /// At its tip a submarine facing +y is steered back down (00551bdd into 00551bf1), and one
    /// facing away past its other tip holds; a ship at its own tip holds.
    #[test]
    fn a_submarine_past_its_tip_turns_back() {
        let mut fixture = Fixture::new();
        for (class, unit_class) in [(1, 10), (2, 14)] {
            let own = &mut fixture.classes[class];
            (own.unit_class, own.maximum_velocity) = (unit_class, 2.0);
            (own.angular_acceleration, own.maximum_angular_velocity) = (1.0, 0.5);
        }
        let mut world = fixture.world(1);
        let rate_after = |world: &mut World<'_>, class: u16, yaw: f32, pitch: f32| {
            let id = world.spawn(1, class, 3.5, 3.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            world.unit_mut(index).hit_points = 0;
            world.kill(index);
            let unit = world.unit_mut(index);
            (unit.yaw, unit.attitude.pitch, unit.attitude.pitch_rate) = (yaw, pitch, 0.0);
            world.sink_step(index);
            world.units()[crate::map::index(index)].attitude.pitch_rate
        };
        assert_eq!(rate_after(&mut world, 1, 0.0, 0.2), 0.05, "up toward its tip");
        assert_eq!(rate_after(&mut world, 1, 0.0, 0.33), -0.05, "past it, back down");
        assert_eq!(rate_after(&mut world, 1, -2.0, 0.2), -0.05, "facing away, down");
        assert_eq!(rate_after(&mut world, 1, -2.0, -0.33), 0.0, "past the lower tip, held");
        assert_eq!(rate_after(&mut world, 2, 0.0, 1.27), 0.0, "a ship holds");
    }
}
