//! A helicopter's crash (`EEPMHelicopter::UpdateCrash` 0054cc8c, `notes/movement.md` 6.3): the
//! dying helicopter, helicopter transport or helicopter priest spins and noses down, speeds up
//! and falls along its pitched facing until it is below the ground under it, and only then is
//! its death over.
//!
//! - **The entry.** Dying (6000) in `EEUCHelicopter::EnterAction` 0060462a (and the transport's
//!   0060510f and the priest's 00604bbe) stops it (`StopMoving`: its waypoints go) and sets its
//!   physics action to 2, which `EEPhysicsModel::RunPhysicsAction` 00549f82 runs every tick as
//!   the model's slot 12, the crash.
//! - **The end.** Their DyingAnimationFinished (condition 6000, `FUN_00604852` for the
//!   helicopter and the transport, read from both vtables' slot 39, and
//!   `EEUCHelicopterPriest::EvaluateCondition` 00604e10) holds when the height is below the
//!   lowest corner of its tile (`RTSTile+0x10`), not when an animation ends.
//! - **The held orientation.** The crash turns the transformation it holds by Revolve (the turn
//!   composed after it: `lle` 10046d98 and `Apply` 100468a9), so the pitch and roll the
//!   helicopter showed as it died stay in it, and the yaw read back from its forward axis is not
//!   the old yaw plus the turn. That transformation is the unit's (`+0x130`, committed by
//!   `CommitTransformation_005f043b` each tick): the dive's pitch steers the fall alone, so an
//!   attacker still aiming at the falling helicopter (`GetAimPoint_00633413`) and the frame see
//!   it level, turning. The port keeps the nine entries of its axes in the first nine waypoint
//!   heights ([`AXES`]), which a crashing helicopter has no other use for (its waypoints are
//!   gone) and which saves and the checksum keep.
//! - **The animations.** The entry starts the flying animation (13) in place of the base's death,
//!   and the step that reaches sea level the graphic's animation 5 (0054d038).
//!
//! What is not kept: the crash and splash graphics (`class+0x378`, `+0x394`) and the sound; they
//! are drawing's **[port]**.

use crate::behavior::physics::Physics;
use crate::flight::{floor_tile, forward_step};
use crate::scalar::{X87, atan2, cos, sin};
use crate::turrets::Rows;
use crate::world::World;

/// The places in a transformation's rows of the entries a crash keeps, in the order it keeps
/// them in the waypoint heights: the two-by-two block the yaw is read from first ([`Block`]).
const AXES: [usize; 9] = [0, 1, 4, 5, 2, 6, 8, 9, 10];
const _: () = assert!(AXES.len() <= crate::units::WAYPOINTS_MAX, "a height for each");

/// The crash's turn and pitch speed up 7.5 times the class's (`DAT_0082d094`).
const SPIN: f32 = 7.5;
/// The steepest dive (`DAT_0082d07c`, -π/2 as the binary holds it).
pub(crate) const DIVE: f32 = f32::from_bits(0xbfc9_0fdb);
/// A helicopter at or below sea level sinks this many tiles a second (`DAT_00824ad0`).
const SINK: f32 = 0.5;
const _: () = assert!(DIVE < 0.0 && SPIN > 1.0 && SINK > 0.0);

/// The top-left two-by-two block of a transformation's rotation, by rows: `[m00, m01, m10,
/// m11]` (`GETransformation` `+0x0`, `+0x4`, `+0x10`, `+0x14`).
pub(crate) type Block = [f32; 4];

/// The block `SetOrientationYPR` (`lle` 100472d3) makes of `yaw`, `pitch` and `roll`, as its
/// code computes it: `f1 = (−sp)(−sy)` kept on the stack, `f5 = (−sp)·cy` stored, then
/// `m00 = f1·sr + cr·cy`, `m01 = cp·(−sy)`, `m10 = f5·sr + cr·sy` and `m11 = cp·cy`, each
/// stored (read from the disassembly).
pub(crate) fn held_block(yaw: f32, pitch: f32, roll: f32) -> Block {
    let (cy, sy, cp, sp) = (cos(yaw), sin(yaw), cos(pitch), sin(pitch));
    let (cr, sr) = (cos(roll), sin(roll));
    let f1 = X87::load(-sp) * -sy;
    let f5 = -sp * cy;
    let block = [
        (f1 * sr + X87::load(cr) * cy).store(),
        cp * -sy,
        (X87::load(f5) * sr + X87::load(cr) * sy).store(),
        cp * cy,
    ];
    assert!(block.iter().all(|v| v.abs() <= crate::models::AXIS_MAX), "a rotation's entries");
    assert!(pitch != 0.0 || roll != 0.0 || block[0] == cy, "level, the turn about the vertical");
    block
}

/// The block after `Revolve(angle, 0, 0)` (`lle` 10046d98): the old transformation times the
/// turn `SetOrientationYPR(angle, 0, 0)`, whose entries are exactly `c`, `−s`, `s`, `c` and
/// the identity's (the table's sine of 0 is 0). Each new entry is `Apply` 100468a9's sum of
/// three products on the stack, stored; the third is `0·m_r2`, which adds nothing.
pub(crate) fn revolve(block: Block, angle: f32) -> Block {
    let (c, s) = (cos(angle), sin(angle));
    let row = |m0: f32, m1: f32| {
        let first = (X87::load(c) * m0 + X87::load(s) * m1).store();
        let second = (X87::load(-s) * m0 + X87::load(c) * m1).store();
        (first, second)
    };
    let (m00, m01) = row(block[0], block[1]);
    let (m10, m11) = row(block[2], block[3]);
    assert!(angle != 0.0 || (m00, m11) == (block[0], block[3]), "no turn, no change");
    assert!([m00, m01, m10, m11].iter().all(|v| v.is_finite()), "finite entries");
    [m00, m01, m10, m11]
}

/// The axes of `rows` as a crash keeps them ([`AXES`]).
fn held_axes(rows: &Rows) -> [f32; 9] {
    let held = AXES.map(|at| rows[at]);
    assert!(held.iter().all(|v| v.is_finite()), "finite axes");
    assert!(held[..2] == rows[..2], "the block first");
    held
}

/// `Revolve(angle, 0, 0)` on the axes a crash keeps: every row turns as the block's do, and the
/// third column stays (its sum is the entry times 1).
fn revolve_axes(held: [f32; 9], angle: f32) -> [f32; 9] {
    let [m00, m01, m10, m11, m02, m12, m20, m21, m22] = held;
    let [m00, m01, m10, m11] = revolve([m00, m01, m10, m11], angle);
    let [m20, m21, ..] = revolve([m20, m21, 0.0, 0.0], angle);
    let turned = [m00, m01, m10, m11, m02, m12, m20, m21, m22];
    assert!(turned.iter().all(|v| v.is_finite()), "finite axes");
    assert!(turned[8] == held[8], "about its own vertical");
    turned
}

/// The yaw the crash reads back from the block (0054cea2): the forward axis `(0, 1, 0)`
/// through it (`Apply` on a vector: `(m01, m11)`), then `UMArcTan2(−m01, m11)`.
pub(crate) fn block_yaw(block: Block) -> f32 {
    let yaw = atan2(-block[1], block[3]);
    assert!(yaw.is_finite(), "an angle");
    assert!(yaw.abs() <= crate::scalar::PI, "within half a turn");
    yaw
}

impl crate::units::Unit {
    /// Whether this unit's body is crashing (its physics action the crash's, `Physics::Crash`,
    /// which a living building raised from its ruin holds too, `World::raise_fallen`):
    /// read by the view, which plays the class's water splash (`class+0x394`) under a crashing
    /// helicopter at or below sea level over water (`EEPMHelicopter::UpdateCrash` 0054cc8c).
    pub fn crashing(&self) -> bool {
        let crashing = self.physics == Physics::Crash && !self.alive;
        assert!(!crashing || !self.alive, "only the dying crash");
        assert!(!crashing || self.corpse > 0 || self.held, "a crashing body remains");
        crashing
    }

    /// The transformation a falling helicopter holds (`+0x130`): the axes its
    /// crash kept, at its place. `None` for anything else, and for a body from a save of the
    /// port's that kept only the block (the third column all 0).
    pub(crate) fn fallen_rows(&self, class: &crate::classes::Class) -> Option<Rows> {
        let helicopter =
            crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter;
        let kept = &self.waypoint_heights;
        if self.physics != Physics::Crash || !helicopter || [kept[4], kept[5], kept[8]] == [0.0; 3]
        {
            return None;
        }
        let mut rows = [0.0; 12];
        for (entry, at) in kept.iter().zip(AXES) {
            rows[at] = *entry;
        }
        (rows[3], rows[7], rows[11]) = (self.x, self.y, self.z);
        assert!(!self.alive, "only the dying crash");
        assert_eq!(self.waypoints_left(), 0, "the heights are the crash's");
        Some(rows)
    }

    /// The pitch and roll of that transformation, for the frame.
    pub(crate) fn fallen_attitude(&self, class: &crate::classes::Class) -> Option<(f32, f32)> {
        let rows = self.fallen_rows(class)?;
        let across = crate::scalar::sqrt(rows[8] * rows[8] + rows[10] * rows[10]);
        let (pitch, roll) = (atan2(rows[9], across), atan2(rows[8], rows[10]));
        assert!(pitch.is_finite() && roll.is_finite(), "angles");
        assert!(pitch.abs() <= crate::scalar::HALF_PI + 1.0e-5, "a pitch");
        Some((pitch, roll))
    }

    /// Takes the axes of `matrix`, a file's transformation of a falling helicopter, as the ones
    /// its crash goes on turning (`EEComplexUnit::Restore` reads them as they are, 005e1b48).
    pub(crate) fn take_fallen(&mut self, matrix: &[f32; 16]) {
        assert!(!self.alive, "a body");
        assert_eq!(self.waypoints_left(), 0, "no path");
        let mut rows = [0.0; 12];
        rows.copy_from_slice(&matrix[..12]);
        if rows.iter().all(|v| v.is_finite()) {
            self.waypoint_heights[..9].copy_from_slice(&held_axes(&rows));
        }
    }
}

impl World<'_> {
    /// Whether unit `index` crashes when it dies: a helicopter, a helicopter transport or a
    /// helicopter priest (unit classes 7, 17, 26, the helicopter model), on the map.
    fn crashes(&self, index: u32) -> bool {
        assert!(crate::map::index(index) < self.units().len(), "a unit slot");
        assert!(index < self.unit_count, "a unit of the table");
        let unit = self.units()[crate::map::index(index)];
        let model = crate::physics::model(self.class_of(&unit).unit_class);
        let crashes = model == crate::physics::Model::Helicopter && !unit.held;
        assert!(!crashes || !unit.alive, "only the dying crash");
        assert!(!crashes || crate::flight::flies(self.class_of(&unit).unit_class), "a flier");
        assert!(
            !crashes || !crate::airplane_crash::crashes_as_airplane(self, &unit),
            "its own crash"
        );
        crashes
    }

    /// The Dying entry of a helicopter's kin (0060462a and its kin): its waypoints go
    /// (`StopMoving`), its physics action becomes the crash (2), and the orientation it showed
    /// becomes the one the crash turns. Its body lasts while it falls, so it keeps at least a
    /// millisecond of time until it lands.
    pub(crate) fn begin_crash(&mut self, index: u32) {
        if !self.crashes(index) {
            return;
        }
        let unit = self.units()[crate::map::index(index)];
        let (pitch, roll) = crate::flight::shown_attitude(&unit, self.class_of(&unit));
        let rows = crate::models::oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z]);
        let crashing = self.unit_mut(index);
        crashing.waypoint_count = 0;
        crashing.waypoint_next = 0;
        crashing.waypoint_heights = [0.0; crate::units::WAYPOINTS_MAX];
        crashing.waypoint_heights[..9].copy_from_slice(&held_axes(&rows));
        crashing.physics = Physics::Crash;
        crashing.corpse = crashing.corpse.max(1);
        self.start_animation(index, crate::animation::WALK, false);
        let crashing = self.units()[crate::map::index(index)];
        assert_eq!(crashing.waypoints_left(), 0, "stopped");
        assert!(crashing.corpse > 0, "a body while it falls");
    }

    /// One tick of the crash (`EEPMHelicopter::UpdateCrash` 0054cc8c), which stops it once it
    /// is below the lowest corner of its tile; its death's transitions do the rest
    /// (`crate::death`).
    pub(crate) fn crash_step(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.physics == Physics::Crash && !unit.alive, "a crashing body");
        let tile = unit.tile();
        if unit.z <= 0.0 {
            // At or below sea level it sinks level and still (0054d081): the orientation
            // becomes the identity, the height falls by half a tile a second.
            let dt = self.time_step().seconds;
            let z = (X87::load(unit.z) - X87::load(dt) * SINK).store();
            let sinking = self.unit_mut(index);
            (sinking.z, sinking.yaw) = (z, 0.0);
            let level = held_axes(&rts_engine::transformation::IDENTITY);
            sinking.waypoint_heights[..9].copy_from_slice(&level);
        } else {
            self.fall_step(index);
        }
        let fallen = self.units()[crate::map::index(index)];
        if self.below_ground(&fallen) {
            // 0054d0d9: below the ground it stops, and that is all this tick. The dying
            // condition is asked before the next step (`TickUnit_00547e0e` runs the
            // transitions, then the update), and the body then rots as any other's does.
            self.unit_mut(index).speed = 0.0;
        }
        let after = self.units()[crate::map::index(index)];
        assert!(after.z.is_finite() && after.speed >= 0.0, "a height and a speed");
        assert_eq!(after.physics, Physics::Crash, "until its death action changes");
        assert!(tile == after.tile() || self.map().tile(tile.0, tile.1).is_some(), "on the map");
    }

    /// A helicopter's DyingAnimationFinished (`FUN_00604852`, `EEUCHelicopterPriest`'s
    /// 00604e10): its height is below the lowest corner of its tile (`RTSTile+0x10`).
    pub(crate) fn below_ground(&self, unit: &crate::units::Unit) -> bool {
        let tile = unit.tile();
        assert!(self.map().tile(tile.0, tile.1).is_some(), "a body's tile");
        assert!(unit.z.is_finite(), "a height");
        unit.z < self.map().lowest(tile.0, tile.1)
    }

    /// The falling branch of the crash (0054cda7 to 0054d07f), as disassembled: the yaw rate
    /// and the pitch toward the dive, the held orientation turned, the speed raised, and the
    /// step along the pitched facing, kept only onto a tile of the map.
    fn fall_step(&mut self, index: u32) {
        let unit = self.units()[crate::map::index(index)];
        let class = *self.class_of(&unit);
        let dt = self.time_step().seconds;
        // The angular acceleration times 7.5 stays on the stack; the top rate is stored.
        let spin = X87::load(class.angular_acceleration) * SPIN * dt;
        let top = class.maximum_angular_velocity * SPIN;
        let yaw_rate = if !(class.flight.tilts_pitch && class.flight.tilts_roll) {
            let slowed = X87::load(unit.yaw_rate) - spin;
            if slowed < X87::load(0.0) { 0.0 } else { slowed.store() }
        } else if unit.yaw_rate >= 0.0 {
            let faster = spin + unit.yaw_rate;
            if faster > X87::load(top) { top } else { faster.store() }
        } else {
            let faster = (X87::load(unit.yaw_rate) - spin).store();
            if faster >= -top { faster } else { -top }
        };
        // The pitch (the rate's word, `u+0x180`) falls toward the dive, compared unrounded.
        let lowered = X87::load(unit.attitude.pitch_rate) - spin;
        let pitch = if lowered >= X87::load(DIVE) { lowered.store() } else { DIVE };
        let mut held = [0.0; 9];
        held.copy_from_slice(&unit.waypoint_heights[..9]);
        let held = revolve_axes(held, yaw_rate * dt);
        let yaw = block_yaw([held[0], held[1], held[2], held[3]]);
        let acceleration = self.rates_of(&unit).acceleration;
        let mut speed = (X87::load(acceleration) * dt + unit.speed).store();
        let top_speed = self.top_speed_of(&unit);
        if top_speed < speed {
            speed = top_speed;
        }
        let (x, y, z) = forward_step((unit.x, unit.y, unit.z), (yaw, pitch), speed, dt);
        let (tile_x, tile_y) = (floor_tile(x), floor_tile(y));
        // Off the map's tiles it keeps its place but falls (0054cfee).
        let onto = self.map().tile(tile_x, tile_y).is_some();
        let (x, y) = if onto { (x, y) } else { (unit.x, unit.y) };
        let crashing = self.unit_mut(index);
        (crashing.yaw, crashing.yaw_rate, crashing.attitude.pitch_rate) = (yaw, yaw_rate, pitch);
        crashing.attitude.pitch = pitch;
        crashing.speed = speed;
        crashing.waypoint_heights[..9].copy_from_slice(&held);
        if (x, y) != (unit.x, unit.y) {
            self.relocate(index, x, y);
        }
        self.unit_mut(index).z = z;
        if z <= 0.0 {
            // 0054d029: the step that reaches sea level starts the graphic's animation 5.
            self.start_animation(index, crate::animation::DECAY, false);
        }
        assert!(pitch >= DIVE && yaw_rate.abs() <= top.max(unit.yaw_rate.abs()), "held");
        assert!(speed >= 0.0, "a speed");
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// Level, the held block is the turn about the vertical, a turn composes as the sum of the
    /// angles to within the engine's tables, and the yaw read back is the yaw.
    #[test]
    fn a_level_block_turns_about_the_vertical() {
        let block = held_block(0.3, 0.0, 0.0);
        assert_eq!(block, [cos(0.3), -sin(0.3), sin(0.3), cos(0.3)]);
        assert!((block_yaw(block) - 0.3).abs() < 1.0e-2, "the yaw back, to the tables' step");
        let turned = block_yaw(revolve(block, 0.2));
        assert!((turned - 0.5).abs() < 1.0e-2, "turned by the angle: {turned}");
    }

    /// Pitched as it died, the helicopter's yaw read back after a turn is not the old yaw plus
    /// the turn: the turn is about its own tilted vertical (Revolve composes after).
    #[test]
    fn a_tilted_block_reads_back_another_yaw() {
        let block = held_block(0.0, -1.2, 0.0);
        let turned = block_yaw(revolve(block, 0.5));
        assert!((turned - 0.5).abs() > 0.05, "not the plain sum: {turned}");
        let rolled = held_block(0.0, 0.0, 0.4);
        assert!(rolled[0] != 1.0, "a roll leaves its mark in the block");
    }

    /// A helicopter shot down over flat ground at height 3 dives: its pitch falls to the dive,
    /// it speeds up to its top speed and moves on, and stops once below the ground. The step
    /// that stops it leaves it Dying; the turn after enters ResourcesRotting, then UnitRotting,
    /// then Dead, as any body's do. NeoEE's dump after the step that stopped one (a battle's
    /// Sea King, tick 1781) still lists it, with action 6000 and physics action 2, though the
    /// class has no decay animation to play.
    #[test]
    fn a_helicopter_dives_to_the_ground() {
        let mut fixture = crate::world::tests::Fixture::new();
        let helicopter = crate::classes::Class {
            unit_class: 7,
            maximum_velocity: 1.0,
            acceleration: 2.0,
            angular_acceleration: 1.0,
            maximum_angular_velocity: 1.0,
            flight: crate::flight::Build { height: 3.0, ..Default::default() },
            ..fixture.classes[1]
        };
        fixture.classes.push(helicopter);
        let class = u16::try_from(fixture.classes.len() - 1).unwrap();
        let mut world = fixture.world(5);
        let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        assert_eq!(world.unit(id).unwrap().z, 3.0, "at its flight height");
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert_eq!(world.unit(id).unwrap().physics, Physics::Crash, "physics action 2");
        let mut ticks = 0u32;
        while !world.below_ground(world.unit(id).unwrap()) && ticks < 400 {
            world.body_turn(index);
            ticks += 1;
        }
        let landed = *world.unit(id).unwrap();
        assert!(ticks > 1 && ticks < 400, "it falls for a while: {ticks} ticks");
        assert!(landed.z < 0.0, "below the flat ground at 0");
        assert_eq!(landed.speed, 0.0, "stopped");
        assert!(landed.attitude.pitch < -0.5, "nose down");
        assert_ne!((landed.x, landed.y), (8.5, 8.5), "it flew on as it fell");
        assert_eq!((landed.action, landed.physics), (crate::death::DYING, Physics::Crash));
        assert!(landed.corpse > 0, "still listed");
        let mut actions = std::vec::Vec::new();
        for _ in 0..10 {
            world.body_turn(index);
            let body = world.units()[crate::map::index(index)];
            actions.push(body.action);
            if body.corpse == 0 {
                break;
            }
        }
        actions.dedup();
        assert_eq!(actions, [6001, 6002, 6003], "rotting, rotting away, dead");
    }

    /// A falling helicopter keeps the transformation it died with, turned about its vertical
    /// (`UpdateCrash` 0054cc8c commits the revolved one, 0054d12a, never the dive's), and plays
    /// its flying animation (0060462a, case 6000). Seen in a party game (7020, ticks 17,890 to
    /// 17,892): a mech that had it in its sights planned its flight to a point off the one
    /// NeoEE aimed at, for the port aimed at a body tipped into its dive. The aim here is a point
    /// one tile above the unit: straight above it, however steeply it dives.
    #[test]
    fn a_falling_helicopter_is_aimed_at_level() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].unit_class = 7;
        fixture.classes[1].maximum_velocity = 1.0;
        fixture.classes[1].angular_acceleration = 1.0;
        fixture.classes[1].maximum_angular_velocity = 1.0;
        fixture.classes[1].flight.height = 3.0;
        let mut world = fixture.world(5);
        let id = world.spawn(1, 1, 8.5, 8.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.unit_mut(index).hit_points = 0;
        world.kill(index);
        assert_eq!(world.unit(id).unwrap().animation, crate::animation::WALK, "it flies on");
        world.body_turn(index);
        world.body_turn(index);
        let body = *world.unit(id).unwrap();
        assert!(body.attitude.pitch < -0.5 && body.z > 0.0, "diving: {}", body.attitude.pitch);
        let above = crate::turrets::apply(&world.placement(&body), [0.0, 0.0, 1.0], true);
        assert_eq!(above, [body.x, body.y, body.z + 1.0], "level");
        assert_eq!(crate::flight::shown_attitude(&body, world.class_of(&body)), (0.0, 0.0));
    }

    /// A helicopter's wreck on the ground, playing its decay animation, survives a save: the loaded world is alike and runs on in step until the
    /// body is gone. Saving while one lay there once gave a file no load would take.
    #[test]
    fn a_landed_wreck_survives_a_save() {
        let fixture = || {
            let mut fixture = crate::world::tests::Fixture::new();
            let mut helicopter = crate::classes::Class {
                unit_class: 7,
                maximum_velocity: 1.0,
                acceleration: 2.0,
                angular_acceleration: 1.0,
                maximum_angular_velocity: 1.0,
                flight: crate::flight::Build { height: 3.0, ..Default::default() },
                ..fixture.classes[1]
            };
            let decay = &mut helicopter.animations[usize::from(crate::animation::DECAY)];
            (decay.start, decay.end, decay.frame_milliseconds) = (0, 8, 100);
            fixture.classes.push(helicopter);
            fixture
        };
        let (mut first, mut second) = (fixture(), fixture());
        let class = u16::try_from(first.classes.len() - 1).unwrap();
        let mut played = first.world(5);
        let id = played.spawn(1, class, 8.5, 8.5, None).unwrap();
        let index = played.index_of(id).unwrap();
        played.unit_mut(index).hit_points = 0;
        played.kill(index);
        let wreck = |w: &World<'_>| w.units()[crate::map::index(index)];
        let mut ticks = 0u32;
        while wreck(&played).physics == Physics::Crash && ticks < 400 {
            played.step();
            ticks += 1;
        }
        assert_eq!(wreck(&played).animation, crate::animation::DECAY, "its body decays");
        let mut bytes = std::vec![0u8; 1 << 22];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        crate::digest::assert_alike(&loaded, &played);
        for _ in 0..60 {
            played.step();
            loaded.step();
            crate::digest::assert_alike(&loaded, &played);
        }
    }
}
