//! Rain and snow (`notes/weather.md` 6): `EEE3DRain` (effect type 42) and `EEE3DSnow` (61) on
//! their base `EEE3DStorm`, made over a scenario's area by a graphic effect trigger
//! (`FUN_004fbd2a`). Presentation only: every draw comes from the effects' own generator
//! (`DAT_008d2638`), never the synchronized one.
//!
//! A storm stands at the mean of its area's tiles, its radius the greatest distance along an
//! axis from there (`EEE3DStorm::Initialize` 004f033d), and shows while the person sees the tile
//! of its middle (`EEEffect3D::PrepareDraw` 004fa919). Each physics tick
//! (`EEE3DRain::Update` 004ee24b, `EEE3DSnow::Update` 004f0a46):
//!
//! - it makes drops: with `a` its age before the tick, `n` its tiles and `d` the record's density
//!   (`+0xb4`), up to the ramp's end (rain 6500 ms, snow 500) it has made
//!   `round(n · min(a, ramp) · d · 0.001 · share)` in all (share 0.4 for rain, 0.2 for snow), and
//!   past it `round(n · (a − ramp) · 0.001 · d)` more: the tick makes the difference from what it
//!   made already, at most 65, none while 1400 are falling and none once its lifetime is over;
//! - each falls by the record's fall (`+0xac`) times the seconds. A raindrop below the ground
//!   goes, making the record 13 ("Land Ripple") where it stood one time in 32 over water; a
//!   flake rolls by 2.5° a tick, takes a new drift one tick in 20 and moves 0.005 along it.
//!
//! A drop starts at the record's height (`+0xb0`) over a random point of a random tile and ends
//! at the height of that tile's corner, or at 0 over water.
//!
//! The rain's model is one triangle 0.04 wide and 0.6 high, coloured (0.71, 0.87, 1) at 0.47
//! (`EEE3DRain::LoadGraphics` 004eda86); a flake's a quad 0.054 by 0.047 (004efeee), white at 0.8
//! and fading within a tile of the camera. Both face the camera by its yaw alone, lit by the
//! clouds' ambient (`DAT_00912594`), blended by alpha, depth tested only (`Draw` 004edf01,
//! 004f04b0).

use crate::effects::{Random, particle_state};
use crate::scene::Camera;
use render::command::List;
use render::raster::{Address, State, Texture, Vertex};
use rts_engine::scalar::{cos, round_ties_even, sin, sqrt};

/// The drops one storm holds: the 1400 past which it makes none and a tick's 65.
pub const DROPS_MAX: usize = 1472;
/// What the record of rain's splashes is (`0xd`, "Land Ripple").
pub const RIPPLE_RECORD: u16 = 13;
/// A physics tick's milliseconds (`EEPhysics+0x98`).
pub const TICK_MILLISECONDS: f32 = 50.0;
const FALLING_MAX: u32 = 1400;
const TICK_DROPS_MAX: u32 = 65;
/// Seconds in a millisecond (`_DAT_00827ac4`).
const SECONDS: f32 = 0.001;
/// A flake's roll a tick (`_DAT_0082bd84`, 2.5°), its chance of a new drift and its drift's
/// share a tick.
const ROLL_PER_TICK: f32 = f32::from_bits(0x3d32_b8c2);
const DRIFT_CHANCE: f32 = 0.05;
const DRIFT_PER_TICK: f32 = 0.005;
const TAU: f32 = core::f32::consts::TAU;

const _: () = assert!(FALLING_MAX as usize + TICK_DROPS_MAX as usize <= DROPS_MAX);
const _: () = assert!(ROLL_PER_TICK > 0.0436 && ROLL_PER_TICK < 0.0437, "2.5 degrees");

/// A rain or snow record.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherKind {
    pub snow: bool,
    pub lifetime_milliseconds: f32,
    /// Tiles a second, downward negative (`+0xac`).
    pub fall: f32,
    /// The height drops start at (`+0xb0`).
    pub height: f32,
    /// Drops a tile a second (`+0xb4`).
    pub density: f32,
    /// The rain's sounds (`dbsounds` positions): its loop and its two rumbles (`+0x90`, `+0x94`,
    /// `+0x98`); none for snow.
    pub sounds: [Option<u16>; 3],
}

/// One drop or flake.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drop {
    pub position: [f32; 3],
    /// Where it ends, and whether that is water.
    pub ground: f32,
    pub wet: bool,
    drift: [f32; 2],
    roll: f32,
}

/// One storm over a box of tiles; its drops are in storage its caller keeps for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Storm {
    pub record: u16,
    least: (u16, u16),
    greatest: (u16, u16),
    tiles: u32,
    age: f32,
    made: i32,
    falling: u32,
    random: Random,
}

/// The ground at a tile's corner: its height, and whether the tile is water.
pub type Corner<'c> = &'c dyn Fn(u32, u32) -> (f32, bool);

impl WeatherKind {
    /// When the making of drops stops growing, and the share of the density it grows by.
    fn ramp(&self) -> (f32, f32) {
        let ramp = if self.snow { (500.0, 0.2) } else { (6500.0, 0.4) };
        assert!(ramp.0 > 0.0, "a ramp");
        assert!(ramp.1 > 0.0 && ramp.1 < 1.0, "a share");
        ramp
    }

    /// The drops a storm of `tiles` tiles has made by the age `age`, before its own counts
    /// round.
    fn made_by(&self, tiles: u32, age: f32) -> i32 {
        let (end, share) = self.ramp();
        #[allow(clippy::cast_precision_loss, reason = "a map's tiles")]
        let per_second = tiles as f32 * self.density;
        let grown = round_ties_even(per_second * age.min(end) * share * SECONDS);
        let steady = if age > end {
            round_ties_even((per_second * (age - end) * SECONDS).max(0.0))
        } else {
            0
        };
        assert!(age >= 0.0, "an age");
        assert!(steady >= 0, "never fewer");
        grown.saturating_add(steady)
    }
}

impl Storm {
    /// A storm of record `record` over the box `least` to `greatest`, `tiles` tiles listed.
    pub fn new(
        record: u16,
        (least, greatest): ((u16, u16), (u16, u16)),
        tiles: u32,
        seed: u32,
    ) -> Storm {
        assert!(least.0 <= greatest.0 && least.1 <= greatest.1, "a box of tiles");
        assert!(tiles > 0, "tiles to rain on");
        let random = Random::new(seed);
        Storm { record, least, greatest, tiles, age: 0.0, made: 0, falling: 0, random }
    }

    /// The middle the storm stands at: the mean of its tiles.
    pub fn middle(&self) -> (f32, f32) {
        let mean = |a: u16, b: u16| (f32::from(a) + f32::from(b)) * 0.5;
        let middle = (mean(self.least.0, self.greatest.0), mean(self.least.1, self.greatest.1));
        assert!(middle.0 >= f32::from(self.least.0), "within the box");
        assert!(middle.1 >= f32::from(self.least.1), "within the box");
        middle
    }

    /// Its age in game milliseconds.
    pub fn age(&self) -> f32 {
        assert!(self.age >= 0.0 && self.age.is_finite(), "an age");
        self.age
    }

    /// How many drops are falling.
    pub fn falling(&self) -> u32 {
        assert!(self.falling as usize <= DROPS_MAX, "within its storage");
        assert!(self.age >= 0.0, "an age");
        self.falling
    }

    /// How many drops this tick makes.
    fn due(&self, kind: &WeatherKind) -> u32 {
        if self.age >= kind.lifetime_milliseconds || self.falling > FALLING_MAX {
            return 0;
        }
        let due = kind.made_by(self.tiles, self.age).saturating_sub(self.made).unsigned_abs();
        let due = due.min(TICK_DROPS_MAX);
        assert!(due <= TICK_DROPS_MAX, "a bounded tick");
        assert!((self.falling + due) as usize <= DROPS_MAX, "room for them");
        due
    }

    /// A new drop over a random point of a random tile of the box.
    fn make(&mut self, kind: &WeatherKind, corner: Corner<'_>) -> Drop {
        let random = &mut self.random;
        let mut pick = |least: u16, greatest: u16| {
            let span = f32::from(greatest - least);
            let at = round_ties_even(random.fraction() * (span + 1.0) - 0.5).max(0);
            u32::from(least) + u32::try_from(at).unwrap_or(0).min(u32::from(greatest - least))
        };
        let (x, y) = (pick(self.least.0, self.greatest.0), pick(self.least.1, self.greatest.1));
        let (height, wet) = corner(x, y);
        #[allow(clippy::cast_precision_loss, reason = "a map's tiles")]
        let place = [x as f32 + random.fraction(), y as f32 + random.fraction(), kind.height];
        let mut drop = Drop {
            position: place,
            ground: if wet { 0.0 } else { height },
            wet,
            ..Drop::default()
        };
        if kind.snow {
            drop.drift = [random.fraction() * 2.0 - 1.0, random.fraction() * 2.0 - 1.0];
            drop.roll = random.fraction() * TAU;
        }
        assert!(x <= u32::from(self.greatest.0) && y <= u32::from(self.greatest.1), "in the box");
        assert!(drop.ground.is_finite(), "somewhere to land");
        drop
    }

    /// One physics tick over the drops kept in `drops`, whose ground is `corner`'s; each raindrop
    /// that leaves a ripple names its place to `ripple`. Returns whether the storm lives: rain
    /// ends with its lifetime, snow once its last flake lies after it.
    pub fn tick(
        &mut self,
        (kind, speed): (&WeatherKind, f32),
        drops: &mut [Drop],
        corner: Corner<'_>,
        ripple: &mut dyn FnMut([f32; 3]),
    ) -> bool {
        assert!(drops.len() >= DROPS_MAX, "a storm's storage");
        for _ in 0..self.due(kind) {
            let drop = self.make(kind, corner);
            drops[self.falling as usize] = drop;
            self.falling += 1;
            self.made = self.made.saturating_add(1);
        }
        // A flake falls, rolls and drifts at the pace of the clock on the wall: its step is
        // divided by the game's speed (`DAT_009183c0`, 004f082e), where the rain's is not.
        let pace = if kind.snow { 1.0 / speed } else { 1.0 };
        let fall = TICK_MILLISECONDS * SECONDS * kind.fall * pace;
        let mut at = 0usize;
        while at < self.falling as usize {
            let drop = &mut drops[at];
            drop.position[2] += fall;
            if kind.snow {
                let random = &mut self.random;
                drop.roll += ROLL_PER_TICK * pace;
                if random.fraction() < DRIFT_CHANCE * pace {
                    drop.drift = [random.fraction() * 2.0 - 1.0, random.fraction() * 2.0 - 1.0];
                }
                drop.position[0] += drop.drift[0] * DRIFT_PER_TICK * pace;
                drop.position[1] += drop.drift[1] * DRIFT_PER_TICK * pace;
            }
            if drop.position[2] >= drop.ground {
                at += 1;
                continue;
            }
            // `RandomIntInclusive(0, 15) == 0` (004f8c62): the draw times 16 to nearest, so one in 32.
            let landed = *drop;
            if !kind.snow && landed.wet && round_ties_even(self.random.fraction() * 16.0) == 0 {
                ripple([landed.position[0], landed.position[1], 0.0]);
            }
            self.falling -= 1;
            drops[at] = drops[self.falling as usize];
        }
        self.age += TICK_MILLISECONDS;
        let over = self.age >= kind.lifetime_milliseconds;
        assert!(self.falling as usize <= DROPS_MAX, "within its storage");
        !over || (kind.snow && self.falling > 0)
    }
}

/// How a storm's drops are drawn: as a blended particle, through the world's fog, the texture
/// repeating (`SetTextureAddress` with mode 0).
fn state(camera: &Camera) -> State {
    let made = State { address: Address::Wrap, ..particle_state(false, camera.fog()) };
    assert_eq!(made.depth, render::raster::Depth::Test, "never written");
    assert_eq!(made.address, Address::Wrap, "as the original sets it");
    made
}

/// The colour `rgb` of the material lit by `ambient`, at the opacity `alpha`.
fn lit(rgb: [f32; 3], ambient: [f32; 3], alpha: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    let colour = byte(alpha) << 24
        | byte(rgb[0] * ambient[0]) << 16
        | byte(rgb[1] * ambient[1]) << 8
        | byte(rgb[2] * ambient[2]);
    assert!((0.0..=1.0).contains(&alpha), "an opacity");
    assert!(ambient.iter().all(|a| *a >= 0.0), "a light");
    colour
}

/// Records the drops `drops` of a storm of `kind` into `list` from `camera`, batching through
/// `vertices` and `indices`. Returns how many it recorded.
pub fn draw<'t>(
    (kind, drops): (&WeatherKind, &[Drop]),
    texture: Option<&Texture<'t>>,
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let room = (vertices.len() / 4).min(indices.len() / 6).min(crate::effects::BATCH_QUADS_MAX);
    assert!(room >= 1, "room for a drop");
    assert!(drops.len() <= DROPS_MAX, "a storm's drops");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let state = state(camera);
    let ambient = crate::model::Sun::unlit_at(camera.time_of_day).ambient;
    let view = transform.world_view.0;
    // The camera's right laid on the ground: its yaw alone, the pitch left out.
    let length = sqrt(view[0] * view[0] + view[1] * view[1]);
    let right = if length > 0.0 { [view[0] / length, view[1] / length] } else { [1.0, 0.0] };
    let eye = camera.eye();
    let mut written = 0u32;
    for batch in drops.chunks(room) {
        let (mut corners, mut count) = (0usize, 0usize);
        for drop in batch {
            let (shape, sides, colour) = look(kind, drop, (eye, ambient));
            let (s, c) = (sin(drop.roll), cos(drop.roll));
            for (n, [x, z, u, v]) in shape[..sides].iter().copied().enumerate() {
                let (along, up) = (c * x + s * z, c * z - s * x);
                let [px, py, pz] = drop.position;
                vertices[corners + n] = Vertex {
                    position: [px + along * right[0], py + along * right[1], pz + up],
                    normal: [0.0, 0.0, 1.0],
                    colour,
                    uv: [u, v],
                };
            }
            let first = u16::try_from(corners).expect("a batch's vertices fit u16");
            for triangle in 2..sides {
                let n = u16::try_from(triangle).expect("four corners at most");
                indices[count..count + 3].copy_from_slice(&[first, first + n - 1, first + n]);
                count += 3;
            }
            corners += sides;
        }
        let (v, i) = (&vertices[..corners], &indices[..count]);
        let recorded = list.draw_triangles(&state, &transform, v, i, texture);
        written += u32::try_from(batch.len()).expect("a batch") * u32::from(recorded);
    }
    assert!(written as usize <= drops.len(), "each drop once at most");
    written
}

/// A drop's corners (across, up, u, v), how many it has, and its colour lit by `ambient` seen
/// from `eye`.
fn look(
    kind: &WeatherKind,
    drop: &Drop,
    (eye, ambient): ([f32; 3], [f32; 3]),
) -> ([[f32; 4]; 4], usize, u32) {
    if !kind.snow {
        let streak = [[-0.02, 0.0, 0.0, 1.0], [0.02, 0.0, 1.0, 1.0], [0.0, 0.6, 0.5, 0.0]];
        let [a, b, c] = streak;
        return ([a, b, c, c], 3, lit([0.71, 0.87, 1.0], ambient, 0.47));
    }
    let away: f32 = (0..3).map(|i| (eye[i] - drop.position[i]) * (eye[i] - drop.position[i])).sum();
    let near = sqrt(away).min(1.0);
    let flake = [
        [-0.027, 0.047, 0.0, 0.0],
        [0.027, 0.047, 1.0, 0.0],
        [0.027, 0.0, 1.0, 1.0],
        [-0.027, 0.0, 0.0, 1.0],
    ];
    assert!((0.0..=1.0).contains(&near), "a share");
    assert!(kind.snow, "a flake");
    (flake, 4, lit([1.0; 3], ambient, 0.8 * near))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    const RAIN: WeatherKind = WeatherKind {
        sounds: [None; 3],
        snow: false,
        lifetime_milliseconds: 120_000.0,
        fall: -30.0,
        height: 25.0,
        density: 0.6,
    };
    const SNOW: WeatherKind =
        WeatherKind { snow: true, fall: -0.7, height: 10.0, density: 0.04, ..RAIN };

    /// Rain (the user's record 84) over a hundred tiles grows to 60 drops a second by the ramp's
    /// law, each falling 1.5 tiles a tick from 25 to the ground in 17 ticks, then ends with its
    /// lifetime whatever still falls.
    #[test]
    fn rain_grows_falls_and_ends() {
        let mut storm = Storm::new(84, ((4, 4), (13, 13)), 100, 7);
        let mut drops = vec![Drop::default(); DROPS_MAX];
        let corner = |_: u32, _: u32| (0.5, false);
        assert_eq!(storm.middle(), (8.5, 8.5), "the mean of the tiles");
        for tick in 0..130u32 {
            assert!(
                storm.tick((&RAIN, 1.0), &mut drops, &corner, &mut |_| panic!("no water")),
                "{tick}"
            );
        }
        // Made before tick 130, at the age 6450: round(100 · 6450 · 0.6 · 0.4 · 0.001).
        assert_eq!(storm.made, 155, "the ramp's law");
        for _ in 130..400 {
            storm.tick((&RAIN, 1.0), &mut drops, &corner, &mut |_| {});
        }
        // Steady: 3 a tick, 16 ticks in the air (25 − 16 · 1.5 is the last above 0.5).
        assert_eq!(storm.falling(), 48, "sixty a second, each in the air for sixteen ticks");
        let falling = &drops[..48];
        assert!(falling.iter().all(|d| (4.0..14.0).contains(&d.position[0])), "over the box");
        let mut ticks = 400;
        while storm.tick((&RAIN, 1.0), &mut drops, &corner, &mut |_| {}) {
            ticks += 1;
        }
        assert_eq!(ticks, 2399, "over on the tick its age reaches 120000");
    }

    /// A storm over a whole large map makes at most 65 drops a tick, stops past 1400 falling,
    /// and over water some of its drops leave a ripple at sea level.
    #[test]
    fn storms_are_bounded_and_ripple_on_water() {
        let mut storm = Storm::new(84, ((0, 0), (199, 199)), 40_000, 3);
        let mut drops = vec![Drop::default(); DROPS_MAX];
        let (mut ripples, mut most) = (0u32, 0u32);
        for _ in 0..600 {
            let before = storm.made;
            storm.tick((&RAIN, 1.0), &mut drops, &|_, _| (-3.0, true), &mut |at| {
                assert!(at[2].abs() < f32::EPSILON, "on the water");
                ripples += 1;
            });
            assert!(storm.made - before <= 65, "a bounded tick");
            most = most.max(storm.falling());
        }
        assert!(most > 1000 && most as usize <= DROPS_MAX, "{most} falling at most");
        assert!(ripples > 300, "{ripples} ripples");
    }

    /// Snow (record 172) drifts down far slower, rolling, and outlives its lifetime until the
    /// last flake lies.
    #[test]
    fn snow_outlives_its_lifetime() {
        let mut storm = Storm::new(172, ((2, 2), (11, 11)), 100, 5);
        let mut drops = vec![Drop::default(); DROPS_MAX];
        let brief = WeatherKind { lifetime_milliseconds: 5_000.0, ..SNOW };
        let mut ticks = 0u32;
        while storm
            .tick((&brief, 1.0), &mut drops, &|_, _| (0.0, false), &mut |_| panic!("no ripple"))
        {
            ticks += 1;
            assert!(ticks < 1000, "it ends");
        }
        // The last flake, made by 5 s, falls 10 tiles at 0.7 a second: 286 ticks more at most.
        assert!((300..=390).contains(&ticks), "{ticks} ticks");
        assert_eq!(storm.falling(), 0, "all lie");
    }
}
