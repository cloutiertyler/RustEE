//! Smoke drawn as blended quads beside the particles (`notes/rendering.md` 10.9): the smoke
//! plume (`effect_type` 11, `EEE2DSmokePlume`), the velocity particle (12,
//! `EEE2DVelocityParticle`, the plume with a push that dies away) and the muzzle smoke (20,
//! `EEE2DSmokeMuzzleBlast`, a puff thrown along a shot's line, drawn as up to three quads).
//! Each adds its quads to the blended particle batch (`FUN_004f931c`), white times its
//! brightness, so [`crate::effects::draw`] draws them with the particles.

use crate::effects::{Particle, ParticleKind, Random};
use rts_engine::scalar::sqrt;

/// The plume's drift by the wind is the wind times its progress times a quarter of the frame's
/// milliseconds (`DAT_00825450`, read by `EEE2DSmokePlume::Update` 004e04b7).
const PLUME_WIND_PER_MILLISECOND: f32 = 0.25;
/// The velocity particle's wind step: an eighth of the frame's milliseconds (`DAT_0082b380`,
/// `EEE2DVelocityParticle::Update` 004e088e).
const VELOCITY_WIND_PER_MILLISECOND: f32 = 0.125;
/// The muzzle smoke's wind step, a tenth of the frame's milliseconds (`DAT_00827810`), and the
/// rise it adds to the wind's height (`DAT_0082b2b0`) (`EEE2DSmokeMuzzleBlast::Update` 004e0053).
const MUZZLE_WIND_PER_MILLISECOND: f32 = 0.1;
const MUZZLE_RISE: f32 = f32::from_bits(0x39b7_8034);
/// The muzzle smoke's second and third quads: their sizes' shares of the first's (`DAT_00825538`
/// 0.7, `DAT_00827918` 0.55) and their rolls past it (`DAT_0082b2ac` π/3, `DAT_0082b2a8` 2π/3)
/// (`EEE2DSmokeMuzzleBlast::Draw` 004dfdd8).
const MUZZLE_SHARES: [f32; 3] = [1.0, f32::from_bits(0x3f33_3333), f32::from_bits(0x3f0c_cccd)];
const MUZZLE_ROLLS: [f32; 3] = [0.0, f32::from_bits(0x3f86_0a92), f32::from_bits(0x4006_0a92)];
/// A shot aimed high has its smoke thrown toward a point this far above its target
/// (`DAT_0082b24c`, the muzzle smoke's constructor 004df853).
pub const HIGH_AIM_LIFT: f32 = 15.0;
const TAU: f32 = core::f32::consts::TAU;
const MILLISECONDS_PER_SECOND: f32 = 1000.0;

const _: () = assert!(MUZZLE_RISE > 0.0 && MUZZLE_RISE < 0.001, "a slow rise");
const _: () = assert!(MUZZLE_SHARES[1] > MUZZLE_SHARES[2] && MUZZLE_ROLLS[2] > MUZZLE_ROLLS[1]);
const _: () = assert!(PLUME_WIND_PER_MILLISECOND > VELOCITY_WIND_PER_MILLISECOND);

/// A smoke plume or velocity particle record (`effect_type` 11 or 12).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlumeKind {
    /// Its look as a blended particle: its size from the record's `+0x78` to `+0x7c` over its
    /// lifetime (`+0x8c`), its opacity at birth `+0x80`, its brightness drawn from
    /// `+0xac ± +0xb0`, and its rise speed a millisecond `+0xb4`, slowing with its progress.
    pub shape: ParticleKind,
    /// A velocity particle's push lasts this many milliseconds of its life (the record's
    /// `+0x90`); `None` for a plume, which has none.
    pub push_milliseconds: Option<f32>,
}

/// A muzzle smoke record (`effect_type` 20).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MuzzleKind {
    /// Its size from the record's `+0x78` to `+0x7c` over its lifetime `+0x8c`, its graphic.
    pub shape: ParticleKind,
    /// Its speed along the shot's line at birth, a second (`+0xac`), slowing quadratically to
    /// none at `slowing_milliseconds` (`+0xb0`).
    pub speed: f32,
    pub slowing_milliseconds: f32,
    /// Its opacity runs from `fade` at birth to none at death (`+0xb4`).
    pub fade: f32,
    /// The second and third quads stand this far back along the line (`+0x80`), each showing
    /// once its age passes one and two times `delay_milliseconds` (`+0x84`).
    pub spacing: f32,
    pub delay_milliseconds: u32,
    /// The second and third quads' shares of the first's size, the wind's share a millisecond
    /// and the rise on top of the wind.
    pub shares: [f32; 3],
    pub wind: f32,
    pub rise: f32,
}

/// A breath's shares (`EEE2DWinterBreath::Draw` 004e167e: `_DAT_00825798`, `_DAT_00825aa0`), its
/// wind and its rise (`Update` 004e1a87: `_DAT_0082b4f4`, `_DAT_0082b4f0`).
const BREATH_SHARES: [f32; 3] = [1.0, 0.95, 0.85];
const BREATH_WIND_PER_MILLISECOND: f32 = 0.04;
const BREATH_RISE: f32 = 0.0007;

fn word(record: &[u8], offset: usize) -> u32 {
    assert!(offset % 4 == 0 && offset + 4 <= record.len(), "an aligned word of the record");
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("four bytes");
    u32::from_le_bytes(bytes)
}

fn real(record: &[u8], offset: usize) -> f32 {
    let value = f32::from_bits(word(record, offset));
    let kept = if value.is_finite() && value.abs() <= 1.0e12 { value } else { 0.0 };
    assert!(kept.is_finite(), "a number");
    kept
}

fn milliseconds(record: &[u8], offset: usize) -> u32 {
    let value = word(record, offset);
    let kept = if value > i32::MAX.unsigned_abs() { 0 } else { value };
    assert!(kept <= i32::MAX.unsigned_abs(), "from an i32");
    kept
}

impl PlumeKind {
    /// Reads a plume (11) or velocity particle (12) record as `EEGraphicEffect` (004d11b5)
    /// keeps its words: `+0x78`, `+0x7c` at `+0x1c`, `+0x18`; `+0x80` at `+0x20`; `+0x8c` at
    /// `+0x74`; `+0x90` at `+0x60`; `+0xac`, `+0xb0`, `+0xb4` at `+0x24`, `+0x28`, `+0x2c`.
    pub fn read(record: &[u8], velocity: bool) -> PlumeKind {
        let shape = ParticleKind {
            radius_start: real(record, 0x78),
            radius: real(record, 0x7c),
            lifetime_milliseconds: milliseconds(record, 0x8c),
            alpha: real(record, 0x80),
            brightness: real(record, 0xac),
            brightness_spread: real(record, 0xb0),
            rise_speed: real(record, 0xb4),
            colour: [1.0; 3],
            graphic: i32::from_le_bytes(word(record, 0x74).to_le_bytes()),
            ..ParticleKind::default()
        };
        #[allow(clippy::cast_precision_loss, reason = "fild of the record's word")]
        let push = velocity.then(|| i32::from_le_bytes(word(record, 0x90).to_le_bytes()) as f32);
        let kind = PlumeKind { shape, push_milliseconds: push };
        assert!(!kind.shape.additive && !kind.shape.flat, "a blended, camera-facing quad");
        assert_eq!(kind.push_milliseconds.is_some(), velocity, "a push only for type 12");
        kind
    }

    /// A new plume at `at`, moving at `velocity` (only a velocity particle keeps it): its roll
    /// `r · 2π` (`DAT_00828018`) and then its brightness `((b + a) − (a − b)) · r + (a − b)`,
    /// `a` and `b` the record's `+0xac` and `+0xb0`, held to 0..1 (`EEE2DSmokePlume` 004e0197).
    pub fn begin(
        &self,
        record: u16,
        (at, velocity): ([f32; 3], [f32; 3]),
        random: &mut Random,
    ) -> Particle {
        let roll = random.fraction() * TAU;
        let (a, b) = (self.shape.brightness, self.shape.brightness_spread);
        let low = a - b;
        let drawn = ((b + a) - low) * random.fraction() + low;
        let brightness = drawn.clamp(0.0, 1.0);
        let moving = if self.push_milliseconds.is_some() { velocity } else { [0.0; 3] };
        let plume = Particle {
            kind: record,
            position: at,
            velocity: moving,
            roll,
            brightness,
            ..Particle::default()
        };
        assert!((0.0..=1.0).contains(&plume.brightness), "a brightness");
        assert!((0.0..TAU).contains(&plume.roll), "a roll within a turn");
        plume
    }

    /// One frame of `elapsed` milliseconds with the wind `wind`: its progress grows by
    /// `elapsed / lifetime` and it ends past 1. A plume (`EEE2DSmokePlume::Update` 004e04b7)
    /// drifts by the wind times its progress times a quarter of the milliseconds and rises by
    /// its rise speed times `(1 − progress)` times the milliseconds; a velocity particle
    /// (`EEE2DVelocityParticle::Update` 004e088e) drifts by the wind times an eighth of the
    /// milliseconds and moves by its velocity times `1 − progress · lifetime / push`, at least
    /// 0, once a frame, and rises likewise. Returns whether it lives.
    pub fn step(&self, plume: &mut Particle, elapsed: f32, wind: [f32; 3]) -> bool {
        assert!(elapsed >= 0.0, "time runs forward");
        #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
        let lifetime = self.shape.lifetime_milliseconds as f32;
        let progress = elapsed / lifetime + plume.progress;
        plume.progress = progress;
        if progress > 1.0 || progress.is_nan() {
            return false;
        }
        let p = &mut plume.position;
        match self.push_milliseconds {
            None => {
                let step = elapsed * PLUME_WIND_PER_MILLISECOND;
                let rise = (1.0 - progress) * self.shape.rise_speed * elapsed;
                p[0] += progress * wind[0] * step;
                p[1] += wind[1] * progress * step;
                p[2] = p[2] + wind[2] * progress * step + rise;
            }
            Some(push) => {
                let step = elapsed * VELOCITY_WIND_PER_MILLISECOND;
                let left = if push > 0.0 { 1.0 - progress * lifetime / push } else { 0.0 };
                let left = if left < 0.0 { 0.0 } else { left };
                let v = plume.velocity;
                p[0] = p[0] + wind[0] * step + v[0] * left;
                p[1] = p[1] + wind[1] * step + v[1] * left;
                p[2] = p[2]
                    + wind[2] * step
                    + v[2] * left
                    + self.shape.rise_speed * (1.0 - progress) * elapsed;
            }
        }
        assert!(plume.position.iter().all(|v| v.is_finite()), "a plume stays somewhere");
        assert!((0.0..=1.0).contains(&plume.progress), "progress within its life");
        true
    }
}

impl MuzzleKind {
    /// Reads a muzzle smoke record as `EEGraphicEffect` (004d11b5) keeps its words: `+0x78`,
    /// `+0x7c` at `+0x1c`, `+0x18`; `+0x80` at `+0x20`; `+0x84` at `+0x6c`; `+0x8c` at `+0x74`;
    /// `+0xac`, `+0xb0`, `+0xb4` at `+0x24`, `+0x28`, `+0x2c`.
    pub fn read(record: &[u8]) -> MuzzleKind {
        let shape = ParticleKind {
            radius_start: real(record, 0x78),
            radius: real(record, 0x7c),
            lifetime_milliseconds: milliseconds(record, 0x8c),
            alpha: 1.0,
            brightness: 1.0,
            colour: [1.0; 3],
            graphic: i32::from_le_bytes(word(record, 0x74).to_le_bytes()),
            ..ParticleKind::default()
        };
        let kind = MuzzleKind {
            shape,
            speed: real(record, 0xac),
            slowing_milliseconds: real(record, 0xb0),
            fade: real(record, 0xb4),
            spacing: real(record, 0x80),
            delay_milliseconds: milliseconds(record, 0x84),
            shares: MUZZLE_SHARES,
            wind: MUZZLE_WIND_PER_MILLISECOND,
            rise: MUZZLE_RISE,
        };
        assert!(!kind.shape.additive, "blended smoke");
        assert!(kind.speed.is_finite() && kind.spacing.is_finite(), "numbers");
        kind
    }

    /// Reads a winter breath's record (`EEE2DWinterBreath` 004e13cc, type 22): the muzzle smoke's
    /// words and law with a breath's shares, drift and rise.
    pub fn breath(record: &[u8]) -> MuzzleKind {
        let kind = MuzzleKind {
            shares: BREATH_SHARES,
            wind: BREATH_WIND_PER_MILLISECOND,
            rise: BREATH_RISE,
            ..MuzzleKind::read(record)
        };
        assert!(kind.shares[1] > kind.shares[2], "each quad smaller");
        assert!(kind.rise > 0.0, "a breath rises");
        kind
    }

    /// A new muzzle smoke at `at`, thrown along `line` (the shot's line, from the weapon to the
    /// target's aim point, or to the point aimed at), which it keeps as a unit direction, and
    /// a roll `r · 2π` (`EEE2DSmokeMuzzleBlast` 004df853 and 004dfb0d).
    pub fn begin(record: u16, (at, line): ([f32; 3], [f32; 3]), random: &mut Random) -> Particle {
        let length = sqrt(line[0] * line[0] + line[1] * line[1] + line[2] * line[2]);
        let direction = if length > 0.0 { line.map(|v| v / length) } else { [0.0; 3] };
        let roll = random.fraction() * TAU;
        let smoke = Particle {
            kind: record,
            position: at,
            velocity: direction,
            roll,
            ..Particle::default()
        };
        assert!((0.0..TAU).contains(&smoke.roll), "a roll within a turn");
        assert!(smoke.position.iter().all(|v| v.is_finite()), "born somewhere");
        smoke
    }

    /// One frame of `elapsed` milliseconds with the wind `wind` (`EEE2DSmokeMuzzleBlast::Update`
    /// 004e0053): its age grows and it ends past its lifetime; it drifts by the wind times a
    /// tenth of the milliseconds, rises by a little more on top, and moves along its line by
    /// `f² · seconds · speed`, `f = 1 − age / slowing` held at 0 from below. Returns whether it
    /// lives.
    pub fn step(&self, smoke: &mut Particle, elapsed: f32, wind: [f32; 3]) -> bool {
        assert!(elapsed >= 0.0, "time runs forward");
        let seconds = elapsed / MILLISECONDS_PER_SECOND;
        let age = elapsed + smoke.age_milliseconds;
        smoke.age_milliseconds = age;
        #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
        let lifetime = self.shape.lifetime_milliseconds as f32;
        if lifetime < age {
            return false;
        }
        let left = 1.0 - age / self.slowing_milliseconds;
        let left = if left < 0.0 || left.is_nan() { 0.0 } else { left };
        let speed = left * left * seconds * self.speed;
        let d = smoke.velocity;
        let p = &mut smoke.position;
        let rate = self.wind;
        p[0] = p[0] + wind[0] * elapsed * rate + d[0] * speed;
        p[1] = p[1] + wind[1] * elapsed * rate + d[1] * speed;
        p[2] = p[2] + d[2] * speed + (wind[2] + self.rise) * elapsed * rate;
        smoke.progress = if lifetime > 0.0 { (age / lifetime).clamp(0.0, 1.0) } else { 1.0 };
        assert!(smoke.position.iter().all(|v| v.is_finite()), "smoke stays somewhere");
        assert!(age <= lifetime, "alive within its lifetime");
        true
    }

    /// The quads a muzzle smoke draws (`EEE2DSmokeMuzzleBlast::Draw` 004dfdd8), each as a
    /// blended particle at progress 0 (its own size and opacity, white): the first at its place
    /// with its roll, of size `lerp(+0x78, +0x7c, p)` (`p` its age over its lifetime) and opacity
    /// `1 − ((1 − fade) + fade · p)`; once its age passes the delay, a second `spacing` back
    /// along its line, 0.7 the size and π/3 more roll; once past twice the delay, a third as far
    /// back again, 0.55 the size and 2π/3 more. Returns the pieces and how many there are.
    pub fn pieces(&self, smoke: &Particle) -> ([(ParticleKind, Particle); 3], usize) {
        #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
        let lifetime = self.shape.lifetime_milliseconds as f32;
        let p = if lifetime > 0.0 { smoke.age_milliseconds / lifetime } else { 1.0 };
        let shape = &self.shape;
        let size = shape.radius_start + (shape.radius - shape.radius_start) * p;
        let alpha = 1.0 - ((1.0 - self.fade) + self.fade * p);
        #[allow(clippy::cast_precision_loss, reason = "fild of a delay in milliseconds")]
        let delay = f64::from(self.delay_milliseconds);
        let age = f64::from(smoke.age_milliseconds);
        #[allow(clippy::cast_possible_truncation, reason = "stored as a float")]
        let showing = [true, (age - delay) as f32 >= 0.0, (age - (delay + delay)) as f32 >= 0.0];
        let back = -self.spacing;
        let mut at = smoke.position;
        let mut pieces = [(ParticleKind::default(), Particle::default()); 3];
        let mut count = 0usize;
        for piece in 0..3 {
            if !showing[piece] {
                break;
            }
            if piece > 0 {
                at = core::array::from_fn(|i| smoke.velocity[i] * back + at[i]);
            }
            let side = if piece == 0 { size } else { size * self.shares[piece] };
            let kind = ParticleKind { radius_start: side, radius: side, alpha, ..*shape };
            let roll = smoke.roll + MUZZLE_ROLLS[piece];
            let drawn = Particle { position: at, roll, brightness: 1.0, progress: 0.0, ..*smoke };
            pieces[count] = (kind, drawn);
            count += 1;
        }
        assert!((1..=3).contains(&count), "at least the first quad");
        assert!(pieces[..count].iter().all(|(k, _)| k.radius.is_finite()), "sizes");
        (pieces, count)
    }
}

#[cfg(test)]
mod tests {
    use super::{MuzzleKind, PlumeKind};
    use crate::effects::Random;

    fn record(words: &[(usize, u32)]) -> [u8; crate::effects::RECORD_BYTES] {
        let mut record = [0u8; crate::effects::RECORD_BYTES];
        for &(at, value) in words {
            record[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        record
    }

    /// The user's Black Smoke (record 92: 0.03 to 0.75 over 12 s, opacity 0.5, brightness
    /// 0.25 ± 0.15, rise 0.00017) read and stepped by hand: after 6 s in still air its progress
    /// is a half and it has risen by the sum of `(1 − p) · rise · dt` over the steps.
    #[test]
    fn a_plume_rises_slowing_as_it_ages() {
        let bytes = record(&[
            (0x6c, 11),
            (0x78, 0.03f32.to_bits()),
            (0x7c, 0.75f32.to_bits()),
            (0x80, 0.5f32.to_bits()),
            (0x8c, 12_000),
            (0xac, 0.25f32.to_bits()),
            (0xb0, 0.15f32.to_bits()),
            (0xb4, 0.000_17f32.to_bits()),
        ]);
        let kind = PlumeKind::read(&bytes, false);
        let mut random = Random::new(3);
        let mut plume = kind.begin(92, ([5.0, 5.0, 1.0], [9.0; 3]), &mut random);
        assert_eq!(plume.velocity, [0.0; 3], "a plume keeps no push");
        assert!((0.1..=0.4).contains(&plume.brightness), "0.25 ± 0.15");
        let mut expected = 1.0f32;
        let mut progress = 0.0f32;
        for _ in 0..60 {
            assert!(kind.step(&mut plume, 100.0, [0.0; 3]), "alive within its life");
            progress += 100.0 / 12_000.0;
            expected += (1.0 - progress) * 0.000_17 * 100.0;
        }
        assert!((plume.progress - 0.5).abs() < 1.0e-4, "half its life");
        assert_eq!(plume.position[2], expected, "risen by the slowing rise");
        assert_eq!(plume.position[..2], [5.0, 5.0], "no wind, no drift");
        assert!(!kind.step(&mut plume, 6_100.0, [0.0; 3]), "ended past its life");
    }

    /// A muzzle smoke thrown along x slows to a stop at its slowing age, and shows its second
    /// quad once its age passes the delay and its third past twice it, each further back.
    #[test]
    fn muzzle_smoke_slows_and_trails_its_quads() {
        let bytes = record(&[
            (0x6c, 20),
            (0x78, 0.05f32.to_bits()),
            (0x7c, 0.75f32.to_bits()),
            (0x80, 0.08f32.to_bits()),
            (0x84, 75),
            (0x8c, 8000),
            (0xac, 5.0f32.to_bits()),
            (0xb0, 200.0f32.to_bits()),
            (0xb4, 0.75f32.to_bits()),
        ]);
        let kind = MuzzleKind::read(&bytes);
        let mut random = Random::new(9);
        let mut smoke = MuzzleKind::begin(81, ([1.0, 1.0, 1.0], [4.0, 0.0, 0.0]), &mut random);
        assert_eq!(smoke.velocity, [1.0, 0.0, 0.0], "a unit direction");
        assert_eq!(kind.pieces(&smoke).1, 1, "one quad at birth");
        assert!(kind.step(&mut smoke, 50.0, [0.0; 3]));
        let moved = smoke.position[0] - 1.0;
        let left = 1.0f32 - 50.0 / 200.0;
        assert!((moved - left * left * 0.05 * 5.0).abs() < 1.0e-6, "thrown, slowing");
        assert!(kind.step(&mut smoke, 50.0, [0.0; 3]));
        assert_eq!(kind.pieces(&smoke).1, 2, "the second quad past the delay");
        assert!(kind.step(&mut smoke, 150.0, [0.0; 3]));
        let x = smoke.position[0];
        assert!(kind.step(&mut smoke, 100.0, [0.0; 3]));
        assert_eq!(smoke.position[0], x, "stopped past its slowing age");
        let (pieces, count) = kind.pieces(&smoke);
        assert_eq!(count, 3, "all three past twice the delay");
        assert!(pieces[1].1.position[0] < pieces[0].1.position[0], "the second behind");
        assert!(pieces[2].1.position[0] < pieces[1].1.position[0], "the third further");
        assert!(pieces[2].0.radius < pieces[1].0.radius, "and smaller");
        let alpha = 1.0 - ((1.0 - 0.75) + 0.75 * (350.0 / 8000.0));
        assert_eq!(pieces[0].0.alpha, alpha, "fading from 0.75");
    }
}
