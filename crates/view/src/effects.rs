//! Effects: particles, their emitters and the bursts that spawn them, as the original's effect
//! manager runs them (`notes/rendering.md` 10.9). Presentation only: an effect reads the
//! simulation's state (where a building burns, where a unit died, where a shot landed) and
//! never feeds back, so nothing here touches the simulation or its checksum. Randomness comes
//! from a generator of our own seeded per effect, never from the game's synchronized one.
//!
//! The kinds come from `dbgfxeffects` records ([`Kind::read`]); the pools have fixed capacity
//! and drop what does not fit, as the original's effects drop below the detail level.

use crate::scene::Camera;
use render::command::List;
use render::raster::{
    Address, Blend, Compare, Cull, Depth, Filter, Fog, Source, State, Texture, Vertex,
};
use rts_engine::scalar::{cos, sin, sqrt};

/// A `dbgfxeffects` record's size.
pub const RECORD_BYTES: usize = 232;
/// Particles alive at once; a spawn into a full pool is dropped.
pub const PARTICLES_MAX: usize = 2048;
/// Emitters running at once.
pub const EMITTERS_MAX: usize = 256;
/// The quads a draw call takes at most, and the scratch it needs.
pub const BATCH_QUADS_MAX: usize = 512;
pub const BATCH_VERTICES_MAX: usize = BATCH_QUADS_MAX * 4;
pub const BATCH_INDICES_MAX: usize = BATCH_QUADS_MAX * 6;
/// How deep a chain of effects spawning effects may go (multi-effects of multi-effects).
const CHAIN_MAX: usize = 8;
/// Particles one emission or burst makes at most.
const BURST_MAX: u32 = 64;

/// The update's step is the frame's milliseconds times 0.001 (`DAT_00827ac4`).
const STEP_PER_MILLISECOND: f32 = 0.001;
/// Elapsed times closer to zero than this are no step at all (`DAT_0082b140`, `DAT_00827ac0`).
const STEP_IGNORED_MILLISECONDS: f32 = 1.0e-4;
/// The wind: `(0, 0.001, 0)` turned by the wind's yaw, times a record's wind factor.
const WIND_SPEED: f32 = 0.001;
/// A trail puff's rise a millisecond (`DAT_0082aea0`).
const TRAIL_RISE: f32 = f32::from_bits(0x3951_b717);
const TAU: f32 = core::f32::consts::TAU;

const _: () = assert!(BATCH_VERTICES_MAX <= u16::MAX as usize + 1, "u16 indices reach them");
const _: () = assert!(PARTICLES_MAX < u32::MAX as usize && EMITTERS_MAX < PARTICLES_MAX);
const _: () = assert!(STEP_PER_MILLISECOND > 0.0 && STEP_IGNORED_MILLISECONDS > 0.0);

/// A particle record (`effect_type` 46, `EEE2DParticle`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParticleKind {
    /// The drawn size at birth and at death, in tiles (the quad's side).
    pub radius_start: f32,
    pub radius: f32,
    pub lifetime_milliseconds: u32,
    /// Opacity at birth, fading linearly to 0 at death (`+0xac`).
    pub alpha: f32,
    /// A particle's brightness is drawn from `brightness ± brightness_spread`, clamped to 0..1.
    pub brightness: f32,
    pub brightness_spread: f32,
    pub rise_speed: f32,
    pub colour: [f32; 3],
    pub gravity: f32,
    pub wind_factor: f32,
    pub bounce: f32,
    pub drag: f32,
    pub collides: bool,
    /// Additive (`+0xdc` set) or alpha blended.
    pub additive: bool,
    /// Drawn unturned (`+0x90` set) rather than at a random roll.
    pub upright: bool,
    /// The `dbgraphics` position whose texture it draws with, or −1.
    pub graphic: i32,
    /// A ripple (`effect_type` 34): the quad lies flat on the ground rather than facing the
    /// camera, and stays opaque to half its life and then fades twice as fast as a particle
    /// (`EEE2DWaterRipple::DrawPass5` 004e11c1).
    pub flat: bool,
    /// How the size runs from `radius_start` to `radius` over its life.
    pub ease: Ease,
    /// A flat quad turned by the camera's yaw (`EEE2DShockwave::Draw` 004df572:
    /// `SetOrientationYPR(camera yaw, 0, 0)`) rather than lying square to the map.
    pub turned: bool,
    /// Lit as the units are (`SetLightingPresetUnits_00504ba4`): its colour a material's under
    /// the ambient and the sun on a face toward the camera.
    pub lit: bool,
    /// Only where the alpha is above this is it drawn: its graphic's alpha reference
    /// ([`Kind::set_alpha_above`]).
    pub alpha_above: u8,
}

/// How a quad's size runs over its life `p`: linearly, or a shockwave's quartic
/// (`EEE2DShockwave::Draw` 004df572: `1 − (1 − p)⁴` outward, `(1 − p)⁴` inward when its
/// record's byte `+0xdc` is set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ease {
    #[default]
    Linear,
    Outward,
    Inward,
}

impl Ease {
    /// The share of the way from the start's size to the end's at progress `p`.
    pub fn share(self, p: f32) -> f32 {
        let q = (1.0 - p) * (1.0 - p);
        match self {
            Ease::Linear => p,
            Ease::Outward => 1.0 - q * q,
            Ease::Inward => q * q,
        }
    }
}

/// A sprite record (`effect_type` 6 and 7, `EEEAnimated...` class `FUN_004da371`: a flat picture
/// whose texture frames play once through, as the sparks and the blood of a hit do).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteKind {
    /// The quad's side in tiles (record `+0x7c`, which the effect keeps at `+0x50` and the draw
    /// puts in the quad model's scale at `+0x128`).
    pub radius: f32,
    /// The `dbgraphics` position whose texture it draws with, or −1.
    pub graphic: i32,
    /// The graphic's first animation: its first and last texture frame, the milliseconds each
    /// shows, and whether it starts over at the end (`FUN_004da894` ends it otherwise).
    pub first_frame: u32,
    pub last_frame: u32,
    pub frame_milliseconds: u32,
    pub looping: bool,
    /// How far above the place it is made at it shows: half its side for a lightning
    /// (`EEE2DLightning::Initialize` 004dbc3d), none for the others.
    pub lift: f32,
    /// A linear projectile's speed in tiles a millisecond (`EEE2DLinearProjectile`, type 48:
    /// the Time Warp's and the Ion Pulse Cannon's shots), 0 for a sprite that stands.
    pub speed: f32,
    /// Blood (type 7, `EEE2DImpactBlood::Draw` 004dab41): blended by alpha rather than added,
    /// its material the red at `DAT_008d2150` (0.8, 0, 0), lit as the units are.
    pub blood: bool,
    /// Its graphic's alpha reference ([`Kind::set_alpha_above`]).
    pub alpha_above: u8,
}

/// Blood's material colour (`DAT_008d2150`, stored by the initializer 004daae9).
const BLOOD_COLOUR: [f32; 3] = [0.8, 0.0, 0.0];

impl Default for SpriteKind {
    fn default() -> SpriteKind {
        SpriteKind {
            radius: 1.0,
            graphic: -1,
            first_frame: 0,
            last_frame: 0,
            frame_milliseconds: 100,
            looping: false,
            lift: 0.0,
            speed: 0.0,
            blood: false,
            alpha_above: 0,
        }
    }
}

impl SpriteKind {
    /// The particle record that draws a sprite through the particles' quad: white, opaque,
    /// additive (blend one and one, `FUN_004da572`), unturned, the same size from birth to death;
    /// blood blended and lit in its own colour.
    fn as_particle(&self) -> ParticleKind {
        ParticleKind {
            alpha_above: self.alpha_above,
            radius_start: self.radius,
            radius: self.radius,
            lifetime_milliseconds: 1,
            alpha: 1.0,
            brightness: 1.0,
            colour: if self.blood { BLOOD_COLOUR } else { [1.0; 3] },
            additive: !self.blood,
            lit: self.blood,
            upright: true,
            graphic: self.graphic,
            ..ParticleKind::default()
        }
    }
}

/// A ripple record (`effect_type` 34, `EEE2DWaterRipple`): a flat picture on the water that grows
/// from `radius_start` to `radius` over its lifetime and fades out, made again on the unit that
/// carries it, the sooner the faster it goes ([`RippleKind::wait`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RippleKind {
    /// How the ripple looks, as a flat particle (`flat` set).
    pub shape: ParticleKind,
    /// The wait between one ripple and the next at top speed (record `+0x84`, `EEGraphicEffect`
    /// `+0x6c`).
    pub delay_milliseconds: u32,
    /// The wait at rest (record `+0x88`, `+0x70`).
    pub still_milliseconds: u32,
}

impl RippleKind {
    /// The wait before the next ripple of a unit at `share` of its top speed
    /// (`FUN_00624d47` 00624d47): the wait at rest less that share of what the top speed saves.
    /// The original subtracts the two as unsigned words and loads the difference as a 64-bit
    /// integer, so a record whose wait at rest is the shorter one saves about 2^32.
    pub fn wait(&self, share: f32) -> f32 {
        assert!(share.is_finite(), "a share of the top speed");
        assert!(self.shape.flat, "a ripple's record");
        let saved = self.still_milliseconds.wrapping_sub(self.delay_milliseconds);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "shown")]
        let wait =
            (f64::from(self.still_milliseconds) - f64::from(saved) * f64::from(share)) as f32;
        wait
    }
}

/// A particle emitter record (`effect_type` 58, `EEE3DParticleEmitter`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EmitterKind {
    /// How long a free-standing emitter runs; one kept by a source runs while it is kept.
    pub lifetime_milliseconds: u32,
    /// Milliseconds between emissions: `interval ± spread / 2`.
    pub interval_milliseconds: i32,
    pub interval_spread_milliseconds: i32,
    /// Particles per emission.
    pub count: u32,
    /// Each particle starts up to half this from the emitter on each axis.
    pub spread: f32,
    /// Particles start at the emitter's height (`+0xdf` set).
    pub flat: bool,
    /// Launch direction (from vertical, and about it) and speed, each `value ± spread / 2`.
    pub pitch: [f32; 2],
    pub yaw: [f32; 2],
    pub speed: [f32; 2],
    pub child: Option<u16>,
    /// The tag kind it burns at on a unit (`EEGraphicEffect +0x70`, the record's `+0x88`):
    /// `EEEDamagedEffect` counts its unit's tag points of its first child's kind (5, fires).
    pub tag_kind: u32,
    /// How it moves itself where nothing carries it (`Move` 004ec4f0). Its rise is the record's
    /// `+0x30`, the very word its yaw's spread is.
    pub motion: Motion,
    /// On a unit it stays at the unit (`+0x84`, the byte that makes a particle additive).
    pub fixed: bool,
    /// On a unit it runs until the unit is Dead, however long (`+0x85`, the byte that makes it
    /// collide); or ends with the unit's hit points (`+0x86`, the record's 0xe0).
    pub until_dead: bool,
    pub while_alive: bool,
}

/// What moves a particle, a debris piece or an emitter (`FUN_004dde48`, `FUN_004eb498`,
/// `EEE3DParticleEmitter::Move` 004ec4f0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub gravity: f32,
    pub wind_factor: f32,
    pub bounce: f32,
    pub drag: f32,
    pub rise_speed: f32,
    pub collides: bool,
}

impl Motion {
    /// Moves `position` and `velocity` by `step` (milliseconds × 0.001) in `wind`: drag slows
    /// it, gravity pulls its vertical velocity, and it moves by its velocity, its rise and the
    /// wind times its wind factor. One that collides and reaches the ground moving into it stops
    /// there and bounces off the ground's normal, losing all but `bounce` of the speed along it.
    /// Returns false for one that collides and has left the map.
    fn advance(
        &self,
        (position, velocity): (&mut [f32; 3], &mut [f32; 3]),
        (step, wind): (f32, [f32; 3]),
        ground: Ground<'_>,
    ) -> bool {
        let v = velocity;
        v[0] -= self.drag * v[0] * step;
        v[1] -= self.drag * v[1] * step;
        v[2] += (-self.gravity - self.drag * v[2]) * step;
        let mut at = [0.0f32; 3];
        for axis in 0..3 {
            at[axis] = position[axis] + v[axis] * step + self.wind_factor * wind[axis] * step;
        }
        at[2] += self.rise_speed * step;
        if self.collides {
            let Some((height, normal)) = ground(at[0], at[1]) else { return false };
            let into = normal[0] * v[0] + normal[1] * v[1] + normal[2] * v[2];
            let length = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
            if at[2] <= height && into < 0.0 && length > 0.0 {
                at[2] = height;
                let push = (-1.0 - self.bounce) * into / length;
                for axis in 0..3 {
                    v[axis] += normal[axis] * push;
                }
            }
        }
        assert!(at.iter().all(|x| x.is_finite()), "it stays somewhere");
        assert!(v.iter().all(|x| x.is_finite()), "and moves at a speed");
        *position = at;
        true
    }
}

impl ParticleKind {
    /// The record's motion.
    fn motion(&self) -> Motion {
        Motion {
            gravity: self.gravity,
            wind_factor: self.wind_factor,
            bounce: self.bounce,
            drag: self.drag,
            rise_speed: self.rise_speed,
            collides: self.collides,
        }
    }
}

/// What a record does, as far as the port goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    /// A record not ported (or not an effect).
    #[default]
    None,
    Particle(ParticleKind),
    /// A ripple on the water (`effect_type` 34).
    Ripple(RippleKind),
    /// A missile's fire trail (`effect_type` 14): one puff every wait while it flies.
    Trail(RippleKind),
    /// A shockwave (`effect_type` 18, `EEE2DShockwave`): a flat additive picture on the ground,
    /// turned by the camera's yaw, growing quartically from `radius_start` to `radius` over its
    /// lifetime (or shrinking back) and fading as a ripple does.
    Shockwave(ParticleKind),
    /// A flat picture that plays its texture frames once (`effect_type` 6 and 7).
    Sprite(SpriteKind),
    Emitter(EmitterKind),
    /// Spawns its first and second children at the same place (`effect_type` 59).
    Multi {
        first: Option<u16>,
        second: Option<u16>,
    },
    /// A ring of particles around a dying unit (`effect_type` 30, `EEE3DDestructionSmoke`):
    /// `count` per `per_radius` of the unit's half model scale, moving outward by `outward`.
    Destruction {
        per_radius: f32,
        count: u32,
        outward: f32,
        child: Option<u16>,
    },
    /// Fires on a damaged unit (`effect_type` 62, `EEEDamagedEffect`): below `threshold` of its
    /// hit points, its first and second children burn at a share of its fire points.
    Damaged {
        threshold: f32,
        first: Option<u16>,
        second: Option<u16>,
    },
    /// A unit's light glows (`effect_type` 13, `EEE2DLightGlow`): an additive quad of side
    /// `radius` at each of the model's light tags, in the tag's colour, while its blinking
    /// shows it ([`crate::tags::Blink`]); drawn by [`draw_glows`].
    Glow {
        radius: f32,
        graphic: i32,
    },
    /// Smoke from a damaged vehicle or aircraft (`effect_type` 44, `EEE3DDamageSmoke`): below
    /// `threshold` of its hit points it puffs its child at the unit, jittered by `jitter`, every
    /// `intervals[0]` milliseconds at no hit points to `intervals[1]` at the threshold.
    Smoke {
        threshold: f32,
        jitter: f32,
        intervals: [u32; 2],
        child: Option<u16>,
    },
    /// A smoke plume (`effect_type` 11) or velocity particle (12) ([`crate::smoke`]).
    Plume(crate::smoke::PlumeKind),
    /// A muzzle smoke (`effect_type` 20) ([`crate::smoke`]).
    Muzzle(crate::smoke::MuzzleKind),
    /// An effect drawn as its graphic's model: the water splash (27), the teleport (63) and the
    /// beams (64) ([`crate::model_effects`]).
    Model(crate::model_effects::ModelKind),
    /// Rain or snow over an area (types 42 and 61), kept by the caller ([`crate::weather`]).
    Weather(crate::weather::WeatherKind),
    /// A smoke generator (`EEE3DSmokeGenerator`, type 43): for `lifetime` milliseconds at its
    /// place, its child each `delay`, each axis moved by `(0.5 − r) · jitter`.
    Generator {
        lifetime: f32,
        delay: f32,
        jitter: f32,
        child: Option<u16>,
    },
}

fn word(record: &[u8], offset: usize) -> u32 {
    assert!(offset % 4 == 0, "aligned words");
    assert!(offset + 4 <= RECORD_BYTES, "inside the record");
    assert!(record.len() >= RECORD_BYTES, "a whole record");
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("four bytes");
    u32::from_le_bytes(bytes)
}

/// The float at `offset`; one that is not a number reads as 0.
fn real(record: &[u8], offset: usize) -> f32 {
    let bits = f32::from_bits(word(record, offset));
    assert!(offset >= 0x68, "numbers follow the name");
    let value = if bits.is_finite() { bits } else { 0.0 };
    assert!(value.is_finite(), "a number");
    value
}

fn integer(record: &[u8], offset: usize) -> i32 {
    let value = i32::from_le_bytes(word(record, offset).to_le_bytes());
    assert_eq!(u32::from_le_bytes(value.to_le_bytes()), word(record, offset), "the same bits");
    assert!(offset >= 0x68, "numbers follow the name");
    value
}

/// A child reference: a later record by position; 0 and −1 are none.
fn child(record: &[u8], offset: usize) -> Option<u16> {
    let value = integer(record, offset);
    let found = u16::try_from(value).ok().filter(|v| *v > 0);
    assert!(found.is_none() || value > 0, "only positive positions");
    assert!((0x9c..=0xa4).contains(&offset), "the three child slots");
    found
}

impl Kind {
    /// Gives a record its graphic's alpha reference, a byte (`dbgraphics`
    /// `alpha_test_reference_percent` of 255, truncated): every effect's draw sets it
    /// (`SetAlphaTestingRefValue` with the graphic's `+0x300`), so a texel whose alpha is no
    /// greater is not drawn. The kinds that draw nothing of their own have none, and the light
    /// glows' graphics are all at 0.
    pub fn set_alpha_above(&mut self, reference: u8) {
        match self {
            Kind::Particle(shape)
            | Kind::Shockwave(shape)
            | Kind::Plume(crate::smoke::PlumeKind { shape, .. })
            | Kind::Muzzle(crate::smoke::MuzzleKind { shape, .. }) => shape.alpha_above = reference,
            Kind::Ripple(ripple) | Kind::Trail(ripple) => ripple.shape.alpha_above = reference,
            Kind::Sprite(sprite) => sprite.alpha_above = reference,
            Kind::Model(model) => model.alpha_above = reference,
            _ => {}
        }
    }

    /// The `dbgraphics` position a record draws with, if it draws.
    pub fn graphic(&self) -> Option<i32> {
        let graphic = match self {
            Kind::Particle(shape)
            | Kind::Shockwave(shape)
            | Kind::Plume(crate::smoke::PlumeKind { shape, .. })
            | Kind::Muzzle(crate::smoke::MuzzleKind { shape, .. }) => shape.graphic,
            Kind::Ripple(ripple) | Kind::Trail(ripple) => ripple.shape.graphic,
            Kind::Sprite(sprite) => sprite.graphic,
            Kind::Model(model) => model.graphic,
            _ => return None,
        };
        (graphic >= 0).then_some(graphic)
    }

    /// What the `dbgfxeffects` record `record` (232 bytes) does; unported types are
    /// [`Kind::None`]. The fields' meanings are per type (`notes/rendering.md` 10.9).
    #[allow(clippy::cast_precision_loss, reason = "fild of milliseconds")]
    pub fn read(record: &[u8]) -> Kind {
        if record.len() < RECORD_BYTES {
            return Kind::None;
        }
        let first = child(record, 0x9c);
        let second = child(record, 0xa0);
        let kind = match integer(record, 0x6c) {
            46 => Kind::Particle(particle_kind(record)),
            34 => Kind::Ripple(ripple_kind(record)),
            // `EEGraphicEffect` keeps `+0xdc` at `+0x84`, which `FUN_004da894` reads as "starts
            // over at the end". The frames come from the graphic (`SpriteKind`), so a caller that
            // has the graphics fills them in.
            // Muzzle flashes (type 9, `EEE2DMuzzleFlash`) draw and update through the sprite's
            // own functions (their vtable slots 6 and 19 jump to `FUN_004da572` and
            // `FUN_004da894`); only where they are made differs.
            6 | 7 | 9 => Kind::Sprite(SpriteKind {
                radius: real(record, 0x7c),
                graphic: integer(record, 0x74),
                looping: word(record, 0xdc) & 0xff != 0,
                blood: integer(record, 0x6c) == 7,
                ..SpriteKind::default()
            }),
            // A lightning (`EEE2DLightning`: `Update` 004dbf84 plays the graphic's frames once
            // and ends past the last, as the sprite's does; `Draw` 004dbd79 draws the shared quad
            // scaled by the record's `+0x7c`, blend one and one, depth test only, its ambient the
            // fog's share) stands half its side above where it is made (`Initialize` 004dbc3d).
            8 => Kind::Sprite(SpriteKind {
                radius: real(record, 0x7c),
                graphic: integer(record, 0x74),
                lift: real(record, 0x7c) * 0.5,
                ..SpriteKind::default()
            }),
            22 => Kind::Muzzle(crate::smoke::MuzzleKind::breath(record)),
            42 | 61 => Kind::Weather(crate::weather::WeatherKind {
                snow: integer(record, 0x6c) == 61,
                lifetime_milliseconds: word(record, 0x8c) as f32,
                fall: real(record, 0xac),
                height: real(record, 0xb0),
                density: real(record, 0xb4),
                sounds: if integer(record, 0x6c) == 61 {
                    [None; 3]
                } else {
                    [0x90, 0x94, 0x98]
                        .map(|at| u16::try_from(integer(record, at)).ok().filter(|s| *s > 0))
                },
            }),
            43 => Kind::Generator {
                lifetime: word(record, 0x8c) as f32,
                delay: word(record, 0x84) as f32,
                jitter: real(record, 0xac),
                child: first,
            },
            18 => Kind::Shockwave(shockwave_kind(record)),
            // A plasma pulse (`EEE2DPlasmaPulse`: `Update` 004dec3e follows its unit and ends
            // with its hit points; `Draw` 004dea38 draws the shared quad of side `+0x7c`, blend one
            // and one, its ambient the fog's share, at texture frame `+0x68`, which only
            // `Initialize` 004de9bf sets, to 0): drawn as a glow ([`draw_glows`]) on its shot.
            10 => Kind::Sprite(SpriteKind {
                radius: real(record, 0x7c),
                graphic: integer(record, 0x74),
                looping: true,
                ..SpriteKind::default()
            }),
            // `EEE2DLightGlow::Draw` (004db78a) sizes each glow by `EEGraphicEffect +0x18`,
            // the record's `+0x7c`.
            // A linear projectile (`EEE2DLinearProjectile`: `Initialize` 004dc771, `Update`
            // 004dca77, `Draw` 004dc86d): a sprite that flies once along its line, its graphic's
            // frames going round, at `+0x8c` times 0.00001 (`DAT_00825f50`) tiles a millisecond.
            #[allow(clippy::cast_precision_loss, reason = "fild of the record's word")]
            48 => Kind::Sprite(SpriteKind {
                radius: real(record, 0x7c),
                graphic: integer(record, 0x74),
                looping: true,
                speed: word(record, 0x8c) as f32 * crate::model_effects::TRACER_SPEED_PER_UNIT,
                ..SpriteKind::default()
            }),
            14 => Kind::Trail(trail_kind(record)),
            13 => Kind::Glow { radius: real(record, 0x7c), graphic: integer(record, 0x74) },
            11 | 12 => {
                Kind::Plume(crate::smoke::PlumeKind::read(record, integer(record, 0x6c) == 12))
            }
            20 => Kind::Muzzle(crate::smoke::MuzzleKind::read(record)),
            58 => Kind::Emitter(emitter_kind(record)),
            59 => Kind::Multi { first, second },
            30 => Kind::Destruction {
                per_radius: real(record, 0xac),
                count: u32::try_from(integer(record, 0x90)).unwrap_or(0).min(BURST_MAX),
                outward: real(record, 0xb0),
                child: first,
            },
            62 => Kind::Damaged { threshold: real(record, 0xb0), first, second },
            // The record's words as `EEGraphicEffect` (004d11b5) keeps them: `+0xac` at `+0x24`,
            // `+0xb0` at `+0x28`, `+0x84` and `+0x88` at `+0x6c` and `+0x70`.
            44 => Kind::Smoke {
                threshold: real(record, 0xb0),
                jitter: real(record, 0xac),
                intervals: [word(record, 0x84), word(record, 0x88)],
                child: first,
            },
            2 | 24 | 27 | 33 | 35..=40 | 47 | 57 | 63 | 64 | 66 | 69 => {
                crate::model_effects::ModelKind::read(record).map_or(Kind::None, Kind::Model)
            }
            _ => Kind::None,
        };
        assert!(record.len() >= RECORD_BYTES, "a whole record was read");
        assert!(!matches!(kind, Kind::Destruction { count, .. } if count > BURST_MAX));
        assert!(first.is_none_or(|c| c > 0) && second.is_none_or(|c| c > 0), "later records");
        kind
    }
}

pub(crate) fn particle_kind(record: &[u8]) -> ParticleKind {
    let kind = ParticleKind {
        radius_start: real(record, 0x78),
        radius: real(record, 0x7c),
        lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
        alpha: real(record, 0xac),
        brightness: real(record, 0xb0),
        brightness_spread: real(record, 0xb4),
        rise_speed: real(record, 0xb8),
        colour: [real(record, 0xbc), real(record, 0xc0), real(record, 0xc4)],
        gravity: real(record, 0xc8),
        wind_factor: real(record, 0xcc),
        bounce: real(record, 0xd0),
        drag: real(record, 0xd4),
        collides: record[0xdd] != 0,
        additive: record[0xdc] != 0,
        upright: integer(record, 0x90) != 0,
        graphic: integer(record, 0x74),
        ..ParticleKind::default()
    };
    assert!(kind.radius_start.is_finite(), "sizes are numbers");
    assert!(kind.radius.is_finite(), "sizes are numbers");
    assert!(kind.colour.iter().all(|c| c.is_finite()), "colours are numbers");
    assert!(kind.drag.is_finite() && kind.gravity.is_finite(), "forces are numbers");
    assert!(kind.lifetime_milliseconds <= i32::MAX.unsigned_abs(), "a lifetime from an i32");
    kind
}

/// A ripple record's look (`EEE2DWaterRipple::Update` 004e12f1 divides the frame's milliseconds by
/// the lifetime at record `+0x8c`; `DrawPass5` 004e11c1 grows the size from `+0x78` to `+0x7c`).
fn ripple_kind(record: &[u8]) -> RippleKind {
    let shape = ParticleKind {
        radius_start: real(record, 0x78),
        radius: real(record, 0x7c),
        lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
        alpha: 1.0,
        brightness: 1.0,
        colour: [1.0; 3],
        upright: true,
        graphic: integer(record, 0x74),
        flat: true,
        ..ParticleKind::default()
    };
    let kind = RippleKind {
        shape,
        delay_milliseconds: word(record, 0x84),
        still_milliseconds: word(record, 0x88),
    };
    assert!(kind.shape.radius.is_finite() && kind.shape.radius_start.is_finite(), "sizes");
    assert!(kind.shape.flat && !kind.shape.additive, "a flat, blended picture");
    kind
}

/// A fire trail record's puff (`EEE2DFireTrail`, type 14): a glow facing the camera, rolled at
/// random, its side from `+0x78` to `+0x7c` and fading over the lifetime at `+0x8c`.
fn trail_kind(record: &[u8]) -> RippleKind {
    let shape = ParticleKind {
        radius_start: real(record, 0x78),
        radius: real(record, 0x7c),
        lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
        alpha: 1.0,
        brightness: 1.0,
        colour: [1.0; 3],
        additive: true,
        graphic: integer(record, 0x74),
        ..ParticleKind::default()
    };
    let kind = RippleKind {
        shape,
        delay_milliseconds: word(record, 0x84),
        still_milliseconds: word(record, 0x88),
    };
    assert!(kind.shape.radius.is_finite() && kind.shape.radius_start.is_finite(), "sizes");
    assert!(kind.shape.additive && !kind.shape.flat, "a glow facing the camera");
    kind
}

/// A shockwave record's look (`EEE2DShockwave::Draw` 004df572, `Update` 004df7d1): the plane's
/// scale runs from `+0x78` to `+0x7c` by the quartic [`Ease`] its byte `+0xdc` picks, over the
/// lifetime at `+0x8c`; additive, white, opaque to half its life and fading twice as fast after.
fn shockwave_kind(record: &[u8]) -> ParticleKind {
    let kind = ParticleKind {
        radius_start: real(record, 0x78),
        radius: real(record, 0x7c),
        lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
        alpha: 1.0,
        brightness: 1.0,
        colour: [1.0; 3],
        additive: true,
        upright: true,
        graphic: integer(record, 0x74),
        flat: true,
        ease: if record[0xdc] == 0 { Ease::Outward } else { Ease::Inward },
        turned: true,
        ..ParticleKind::default()
    };
    assert!(kind.radius.is_finite() && kind.radius_start.is_finite(), "sizes");
    assert!(kind.flat && kind.additive, "a flat, glowing picture");
    kind
}

fn emitter_kind(record: &[u8]) -> EmitterKind {
    let kind = EmitterKind {
        lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
        interval_milliseconds: integer(record, 0x90),
        interval_spread_milliseconds: integer(record, 0x94),
        count: u32::try_from(integer(record, 0x98)).unwrap_or(0).min(BURST_MAX),
        spread: real(record, 0xd8),
        flat: record[0xdf] != 0,
        pitch: [real(record, 0xac), real(record, 0xb0)],
        yaw: [real(record, 0xb4), real(record, 0xb8)],
        speed: [real(record, 0xbc), real(record, 0xc0)],
        child: child(record, 0x9c),
        tag_kind: word(record, 0x88),
        motion: Motion {
            gravity: real(record, 0xc8),
            wind_factor: real(record, 0xcc),
            bounce: real(record, 0xd0),
            drag: real(record, 0xd4),
            rise_speed: real(record, 0xb8),
            collides: record[0xdd] != 0,
        },
        fixed: record[0xdc] != 0,
        until_dead: record[0xdd] != 0,
        while_alive: record[0xe0] != 0,
    };
    assert!(kind.count <= BURST_MAX, "a bounded emission");
    assert!(kind.spread.is_finite(), "a spread");
    assert!(kind.pitch.iter().chain(&kind.yaw).all(|a| a.is_finite()), "angles are numbers");
    assert!(kind.speed.iter().all(|s| s.is_finite()), "speeds are numbers");
    assert!(kind.child.is_none_or(|c| c > 0), "a child is a later record");
    kind
}

/// The effects' own random generator (xorshift32), seeded per effect: the game's synchronized
/// generator must never be drawn by presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Random(u32);

impl Random {
    pub fn new(seed: u32) -> Random {
        // Spread the seed's bits so that neighbouring seeds start far apart; never zero.
        let mixed = (seed ^ 0x9e37_79b9).wrapping_mul(0x85eb_ca6b) ^ (seed >> 13);
        let random = Random(if mixed == 0 { 0x6d2b_79f5 } else { mixed });
        assert_ne!(random.0, 0, "xorshift needs a nonzero state");
        assert!(seed != 0 || random.0 != 0);
        random
    }

    /// A number in `0..1`.
    pub fn fraction(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        #[allow(clippy::cast_precision_loss, reason = "24 bits are exact in f32")]
        let value = (x >> 8) as f32 * (1.0 / 16_777_216.0);
        assert_ne!(self.0, 0, "xorshift never reaches zero");
        assert!((0.0..1.0).contains(&value), "a fraction");
        value
    }

    /// `centre ± spread / 2`, as the emitter draws its values: `(0.5 − r) · spread + centre`.
    fn around(&mut self, [centre, spread]: [f32; 2]) -> f32 {
        let value = (0.5 - self.fraction()) * spread + centre;
        assert!(value.is_finite() || !spread.is_finite() || !centre.is_finite());
        // f32 rounding of the product and the sum can carry the result past the exact bound by
        // a few units in the last place of the larger operand, so the slack scales with them.
        let slack = (centre.abs() + spread.abs()) * 4.0 * f32::EPSILON;
        assert!((value - centre).abs() <= spread.abs() * 0.5 + slack || !value.is_finite());
        value
    }
}

/// One particle in flight.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    /// Its record's position.
    pub kind: u16,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub age_milliseconds: f32,
    /// Age over lifetime, 0 to 1.
    pub progress: f32,
    pub roll: f32,
    pub brightness: f32,
    /// A sprite's current texture frame (its age is the milliseconds it has carried since the
    /// frame began).
    pub frame: u32,
    /// A debris piece's pitch and roll, its yaw being `roll` (`EEE3DParticle` `+0x9c`, `+0xa0`,
    /// `+0x98`).
    pub tilt: [f32; 2],
}

/// One running emitter: kept by a source (`key` nonzero) or running out its lifetime.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emitter {
    kind: u16,
    key: u64,
    position: [f32; 3],
    velocity: [f32; 3],
    /// The unit it is on, 0 for none ([`Effects::spawn_on`]), and whether that ended it.
    unit: u32,
    over: bool,
    age_milliseconds: f32,
    countdown_milliseconds: f32,
    random: Random,
    kept: bool,
    /// A damage smoke's unit's hit-point share (`Kind::Smoke`), as last kept.
    share: f32,
}

impl Emitter {
    /// Its record.
    pub fn kind(&self) -> u16 {
        assert!(self.age_milliseconds >= 0.0, "an age");
        assert!(self.random.0 != 0, "made, not an empty slot");
        self.kind
    }

    /// What keeps it: 0 for a free-standing one.
    pub fn key(&self) -> u64 {
        assert!(self.age_milliseconds >= 0.0, "an age");
        assert!(self.random.0 != 0, "made, not an empty slot");
        self.key
    }

    /// Where it stands.
    pub fn position(&self) -> [f32; 3] {
        assert!(self.position.iter().all(|v| v.is_finite()), "somewhere");
        assert!(self.random.0 != 0, "made, not an empty slot");
        self.position
    }

    /// Whether the last update, of `elapsed` milliseconds, was its first.
    pub fn began(&self, elapsed: f32) -> bool {
        assert!(elapsed >= 0.0, "time runs forward");
        assert!(self.age_milliseconds >= 0.0, "an age");
        self.age_milliseconds > 0.0 && self.age_milliseconds <= elapsed
    }
}

impl Default for Emitter {
    fn default() -> Emitter {
        let emitter = Emitter {
            kind: 0,
            key: 0,
            position: [0.0; 3],
            velocity: [0.0; 3],
            unit: 0,
            over: false,
            age_milliseconds: 0.0,
            countdown_milliseconds: 0.0,
            random: Random(1),
            kept: false,
            share: 1.0,
        };
        assert_ne!(emitter.random.0, 0, "a usable generator");
        assert!(!emitter.kept, "an empty slot");
        emitter
    }
}

/// Something to spawn: record `kind` at `at`, moving at `velocity`, for a unit of model scale
/// `scale` (destruction rings), with its own random seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spawn {
    pub kind: u16,
    pub at: [f32; 3],
    pub velocity: [f32; 3],
    pub scale: f32,
    pub seed: u32,
}

/// The ground under a point: its height and its normal, or `None` off the map.
pub type Ground<'g> = &'g dyn Fn(f32, f32) -> Option<(f32, [f32; 3])>;

/// How a unit carrying emitters is now ([`Effects::follow`]): where they stand on it, whether
/// it has hit points, and whether it is Dead (action 6003), its body's death played out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Host {
    pub at: [f32; 3],
    pub hit_points: bool,
    pub dead: bool,
}

/// What [`Effects`] keeps beside its storage: how much of each pool is in use, the spawns
/// dropped, and the wind.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub particles: u32,
    pub emitters: u32,
    pub dropped: u32,
    pub wind_yaw: f32,
}

/// The effect pools, in storage the caller provides: their lengths are the capacities.
#[derive(Debug)]
pub struct Effects<'p> {
    particles: &'p mut [Particle],
    particle_count: u32,
    emitters: &'p mut [Emitter],
    emitter_count: u32,
    /// The unit what is being spawned is on, 0 for none ([`Effects::spawn_on`]).
    carrier: u32,
    /// The wind's direction, radians about the vertical (`EEPhysics::UpdateWindAndSun_00547b6b`
    /// walks it at random, a step a tick: `game::world::World::wind_yaw`).
    pub wind_yaw: f32,
    /// Spawns dropped because a pool was full.
    pub dropped: u32,
}

impl<'p> Effects<'p> {
    /// Empty pools of `particles.len()` particles (at most [`PARTICLES_MAX`]) and
    /// `emitters.len()` emitters (at most [`EMITTERS_MAX`]).
    pub fn new(particles: &'p mut [Particle], emitters: &'p mut [Emitter]) -> Effects<'p> {
        assert!(particles.len() <= PARTICLES_MAX, "a bounded particle pool");
        assert!(emitters.len() <= EMITTERS_MAX, "a bounded emitter pool");
        let effects = Effects {
            particles,
            particle_count: 0,
            emitters,
            emitter_count: 0,
            carrier: 0,
            wind_yaw: 0.0,
            dropped: 0,
        };
        assert_eq!(effects.particle_count, 0, "empty pools");
        assert_eq!(effects.emitter_count, 0);
        effects
    }

    /// The pools as [`Effects::counts`] left them, for a caller that keeps the storage between
    /// frames.
    pub fn resume(
        particles: &'p mut [Particle],
        emitters: &'p mut [Emitter],
        counts: Counts,
    ) -> Effects<'p> {
        let mut effects = Effects::new(particles, emitters);
        assert!(counts.particles as usize <= effects.particles.len(), "counted in the pool");
        assert!(counts.emitters as usize <= effects.emitters.len(), "counted in the pool");
        effects.particle_count = counts.particles;
        effects.emitter_count = counts.emitters;
        effects.dropped = counts.dropped;
        effects.wind_yaw = counts.wind_yaw;
        assert_eq!(effects.counts(), counts, "resumed as left");
        effects
    }

    /// The pools' bookkeeping, for [`Effects::resume`].
    pub fn counts(&self) -> Counts {
        let counts = Counts {
            particles: self.particle_count,
            emitters: self.emitter_count,
            dropped: self.dropped,
            wind_yaw: self.wind_yaw,
        };
        assert!(counts.particles as usize <= self.particles.len(), "within the pool");
        assert!(counts.emitters as usize <= self.emitters.len(), "within the pool");
        counts
    }

    /// The particles in flight.
    pub fn particles(&self) -> &[Particle] {
        let count = self.particle_count as usize;
        assert!(count <= self.particles.len(), "within the pool");
        assert!(self.emitter_count as usize <= self.emitters.len(), "within the pool");
        &self.particles[..count]
    }

    /// The emitters running.
    pub fn emitters(&self) -> &[Emitter] {
        let count = self.emitter_count as usize;
        assert!(count <= self.emitters.len(), "within the pool");
        assert!(self.emitters[..count].iter().all(|e| e.random.0 != 0), "each one made");
        &self.emitters[..count]
    }

    /// How many emitters run.
    pub fn emitter_count(&self) -> u32 {
        assert!(self.emitter_count as usize <= self.emitters.len(), "within the pool");
        assert!(self.particle_count as usize <= self.particles.len(), "within the pool");
        self.emitter_count
    }

    /// Spawns `spawn` on unit `unit`, as [`Effects::spawn`] does: the emitters it makes, both of
    /// an effect made of several (`EEE3DMultiEffect::Initialize` 004ea745 makes each child on the
    /// same unit), are the unit's and follow it ([`Effects::follow`]).
    pub fn spawn_on(&mut self, kinds: &[Kind], spawn: Spawn, unit: u32) -> u32 {
        assert_ne!(unit, 0, "a unit");
        assert_eq!(self.carrier, 0, "one spawn at a time");
        self.carrier = unit;
        let made = self.spawn(kinds, spawn);
        self.carrier = 0;
        made
    }

    /// Hands the emitters on unit `old` to `new`, which replaces it (`EEEffect::ReplaceUnit`
    /// 004f9a02): they go on from where they were.
    pub fn replace_unit(&mut self, (old, new): (u32, u32)) {
        assert_ne!(old, new, "a replacement is another unit");
        assert!(old != 0 && new != 0, "units");
        let count = self.emitter_count as usize;
        self.emitters[..count].iter_mut().filter(|e| e.unit == old).for_each(|e| e.unit = new);
    }

    /// Tells every emitter on a unit how its unit is, before [`Effects::update`] (`EEE3D
    /// ParticleEmitter::Update` 004ec812): `host` answers for a unit id and the emitter's tag
    /// kind, `None` once the unit is gone. A fixed one goes where its unit does and keeps its
    /// last place without it; one until its unit is Dead, or while it has hit points, ends so.
    pub fn follow(&mut self, kinds: &[Kind], host: &dyn Fn(u32, u32) -> Option<Host>) {
        let count = self.emitter_count as usize;
        for emitter in self.emitters[..count].iter_mut().filter(|e| e.unit != 0) {
            let Some(Kind::Emitter(kind)) = kinds.get(usize::from(emitter.kind)) else { continue };
            let found = host(emitter.unit, kind.tag_kind);
            if let Some(host) = found.filter(|_| kind.fixed) {
                assert!(host.at.iter().all(|v| v.is_finite()), "a unit somewhere");
                emitter.position = host.at;
            }
            emitter.over = if kind.until_dead {
                found.is_none_or(|h| h.dead)
            } else {
                kind.while_alive && !found.is_some_and(|h| h.hit_points)
            };
        }
        assert!(count <= self.emitters.len(), "within the pool");
    }

    /// Spawns `spawn` and whatever it spawns at once (a multi-effect's children, a destruction
    /// ring's particles), depth first with an explicit stack. Returns the particles made.
    pub fn spawn(&mut self, kinds: &[Kind], spawn: Spawn) -> u32 {
        let mut stack = [(spawn, 0u8); CHAIN_MAX];
        let (mut depth, mut made) = (1usize, 0u32);
        let mut random = Random::new(spawn.seed);
        while depth > 0 {
            depth -= 1;
            let (spawn, level) = stack[depth];
            let record = spawn.kind;
            match kinds.get(usize::from(record)).copied().unwrap_or_default() {
                Kind::Particle(kind) => {
                    made += u32::from(self.add_particle(record, &kind, spawn, &mut random));
                }
                Kind::Sprite(kind) => {
                    made += u32::from(self.add_sprite(record, &kind, spawn));
                }
                Kind::Trail(trail) => {
                    made += u32::from(self.add_particle(record, &trail.shape, spawn, &mut random));
                }
                Kind::Ripple(_) | Kind::Shockwave(_) => {
                    made += u32::from(self.add_ripple(record, spawn));
                }
                Kind::Plume(kind) => {
                    let plume = kind.begin(record, (spawn.at, spawn.velocity), &mut random);
                    made += u32::from(self.push(plume));
                }
                Kind::Muzzle(_) => {
                    let line = (spawn.at, spawn.velocity);
                    let smoke = crate::smoke::MuzzleKind::begin(record, line, &mut random);
                    made += u32::from(self.push(smoke));
                }
                Kind::Emitter(_) | Kind::Generator { .. } => {
                    let seed = random.fraction().to_bits();
                    self.add_emitter((record, 0), (spawn.at, spawn.velocity), seed);
                }
                Kind::Model(kind) => {
                    let (added, children) = self.add_model((record, &kind), spawn, &mut random);
                    made += u32::from(added);
                    for next in children.into_iter().flatten() {
                        if usize::from(level) + 1 < CHAIN_MAX && depth < CHAIN_MAX {
                            stack[depth] = (next, level + 1);
                            depth += 1;
                        }
                    }
                }
                Kind::Multi { first, second } => {
                    for next in [second, first].into_iter().flatten() {
                        if usize::from(level) + 1 < CHAIN_MAX && depth < CHAIN_MAX {
                            stack[depth] = (Spawn { kind: next, ..spawn }, level + 1);
                            depth += 1;
                        }
                    }
                }
                Kind::Destruction { per_radius, count, outward, child: Some(child) } => {
                    let ring = (per_radius, count, outward);
                    made += self.destruction(kinds, child, ring, spawn, &mut random);
                }
                // A damaged unit's fires and smoke run on the unit (`Effects::burn`, `smoke`), its
                // glows with it (`draw_glows`); a storm and a pulse wave are their caller's.
                Kind::Destruction { child: None, .. }
                | Kind::Damaged { .. }
                | Kind::Glow { .. }
                | Kind::Smoke { .. }
                | Kind::Weather(_)
                | Kind::None => {}
            }
            assert!(depth <= CHAIN_MAX, "a bounded chain");
            assert!(usize::from(level) < CHAIN_MAX, "a bounded depth");
        }
        assert!(made <= (BURST_MAX + 1) * 8, "a bounded spawn");
        assert!(self.particle_count as usize <= self.particles.len(), "within the pool");
        assert!(self.emitter_count as usize <= self.emitters.len(), "within the pool");
        made
    }

    /// A particle of `kind` at `spawn`, rolled and brightened from `random` (`EEE2DParticle::
    /// Initialize` 004ddd5e); false when the pool is full.
    fn add_particle(
        &mut self,
        record: u16,
        kind: &ParticleKind,
        spawn: Spawn,
        random: &mut Random,
    ) -> bool {
        let roll = if kind.upright { 0.0 } else { random.fraction() * TAU };
        let low = kind.brightness - kind.brightness_spread;
        let brightness = (2.0 * kind.brightness_spread * random.fraction() + low).clamp(0.0, 1.0);
        if self.particle_count as usize >= self.particles.len() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.particles[self.particle_count as usize] = Particle {
            kind: record,
            position: spawn.at,
            velocity: spawn.velocity,
            age_milliseconds: 0.0,
            progress: 0.0,
            roll,
            brightness,
            frame: 0,
            tilt: [0.0; 2],
        };
        self.particle_count += 1;
        assert_eq!(self.particles[self.particle_count as usize - 1].kind, record, "the one added");
        assert!(spawn.at.iter().all(|x| x.is_finite()), "born somewhere");
        assert!((0.0..=1.0).contains(&brightness), "a brightness");
        assert!((0.0..TAU).contains(&roll), "a roll within a turn");
        assert!(self.particle_count as usize <= self.particles.len());
        true
    }

    /// A sprite of `kind` at `spawn`, at its first frame (`FUN_004da522`: the frame is the
    /// graphic's first and nothing is carried); false when the pool is full.
    fn add_sprite(&mut self, record: u16, kind: &SpriteKind, spawn: Spawn) -> bool {
        if self.particle_count as usize >= self.particles.len() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        let [x, y, z] = spawn.at;
        self.particles[self.particle_count as usize] = Particle {
            kind: record,
            position: [x, y, z + kind.lift],
            velocity: if kind.speed > 0.0 { spawn.velocity } else { [0.0; 3] },
            age_milliseconds: 0.0,
            progress: 0.0,
            roll: 0.0,
            brightness: 1.0,
            frame: kind.first_frame,
            tilt: [0.0; 2],
        };
        self.particle_count += 1;
        assert!(spawn.at.iter().all(|x| x.is_finite()), "born somewhere");
        assert!(kind.first_frame <= kind.last_frame, "frames run forward");
        assert!(self.particle_count as usize <= self.particles.len());
        true
    }

    /// A ripple at `spawn`, at the start of its life (`EEE2DWaterRipple::Initialize` 004e1165:
    /// it keeps the place it is made at); false when the pool is full.
    fn add_ripple(&mut self, record: u16, spawn: Spawn) -> bool {
        if self.particle_count as usize >= self.particles.len() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.particles[self.particle_count as usize] =
            Particle { kind: record, position: spawn.at, brightness: 1.0, ..Particle::default() };
        self.particle_count += 1;
        assert!(spawn.at.iter().all(|x| x.is_finite()), "born somewhere");
        assert_eq!(self.particles[self.particle_count as usize - 1].progress, 0.0, "a new ripple");
        assert!(self.particle_count as usize <= self.particles.len());
        true
    }

    /// Adds `particle`, made by its kind, to the pool; false when the pool is full.
    fn push(&mut self, particle: Particle) -> bool {
        if self.particle_count as usize >= self.particles.len() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.particles[self.particle_count as usize] = particle;
        self.particle_count += 1;
        assert!(particle.position.iter().all(|x| x.is_finite()), "born somewhere");
        assert!(self.particle_count as usize <= self.particles.len(), "within the pool");
        true
    }

    /// A splash or teleport of `kind` at `spawn` ([`crate::model_effects::begin`]); returns
    /// whether it was added, and a teleport's two children to spawn where it says, moving up or
    /// down at its child speed (`EEE3DTeleport` 004f1e10 makes them through
    /// `CreateEffectAtPointWithVelocity_004fbb82`). A beam is kept by its caller, not spawned.
    fn add_model(
        &mut self,
        (record, kind): (u16, &crate::model_effects::ModelKind),
        spawn: Spawn,
        random: &mut Random,
    ) -> (bool, [Option<Spawn>; 2]) {
        use crate::model_effects::Look;
        if matches!(kind.look, Look::Beam(_)) {
            return (false, [None; 2]);
        }
        if self.particle_count as usize >= self.particles.len() {
            self.dropped = self.dropped.saturating_add(1);
            return (false, [None; 2]);
        }
        let (mut effect, start) = crate::model_effects::begin(record, kind, spawn.at);
        // A tracer keeps the shot's line as its velocity ([`crate::model_effects::tracer_matrix`]).
        if matches!(kind.look, Look::Tracer { .. } | Look::Swarm) {
            effect.velocity = spawn.velocity;
        }
        // A swarm's own time, a random 7/8 to 9/8 of its record's, and its parts' phase.
        if matches!(kind.look, Look::Swarm) {
            effect.tilt = [(random.fraction() - 0.5) * 0.25 + 1.0, random.fraction() * 10.0];
        }
        // A debris piece is launched as a particle is, and turned at random once
        // (`EEE3DParticle::Initialize` 004eb33c: yaw, pitch and roll `r · 2π` each unless the
        // record's `+0x90` is set, then a brightness `((s + b) − (b − s)) · r + (b − s)` from
        // `+0xb0` and `+0xb4`, held to 0..1).
        if let Look::Debris(shape) = kind.look {
            effect.velocity = spawn.velocity;
            let mut turn = || if shape.upright { 0.0 } else { random.fraction() * TAU };
            effect.roll = turn();
            effect.tilt = [turn(), turn()];
            let (b, s) = (shape.brightness, shape.brightness_spread);
            let low = b - s;
            effect.brightness = (((s + b) - low) * random.fraction() + low).clamp(0.0, 1.0);
        }
        self.particles[self.particle_count as usize] = effect;
        self.particle_count += 1;
        let mut children = [None; 2];
        if let Look::Teleport { down, children: records, child_speed, .. } = kind.look {
            let velocity = [0.0, 0.0, if down { -child_speed } else { child_speed }];
            for (slot, child) in children.iter_mut().zip(records) {
                let seed = random.fraction().to_bits();
                *slot = child.map(|kind| Spawn { kind, at: start, velocity, scale: 1.0, seed });
            }
        }
        assert!(self.particle_count as usize <= self.particles.len(), "within the pool");
        assert_eq!(self.particles[self.particle_count as usize - 1].kind, record, "the one added");
        (true, children)
    }

    /// A new emitter of record `kind` at `at` moving at `velocity`, on the unit being spawned on
    /// if any, drawing from a generator seeded by `seed`; its
    /// countdown starts at zero, so it emits on its first update. Dropped when the pool is full.
    fn add_emitter(
        &mut self,
        (kind, key): (u16, u64),
        (at, velocity): ([f32; 3], [f32; 3]),
        seed: u32,
    ) {
        if self.emitter_count as usize >= self.emitters.len() {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.emitters[self.emitter_count as usize] = Emitter {
            kind,
            key,
            position: at,
            velocity,
            unit: self.carrier,
            over: false,
            age_milliseconds: 0.0,
            countdown_milliseconds: 0.0,
            random: Random::new(seed),
            kept: true,
            share: 1.0,
        };
        self.emitter_count += 1;
        assert!(self.emitter_count as usize <= self.emitters.len());
        assert!(at.iter().all(|v| v.is_finite()), "an emitter somewhere");
        assert_eq!(self.emitters[self.emitter_count as usize - 1].key, key, "the one added");
    }

    /// The destruction ring (`EEE3DDestructionSmoke::Initialize` 004e3423): around a radius of
    /// half the unit's model scale, `count` particles per `per_radius` of it, each at
    /// `(1 − r·r′)` of the radius at a random bearing, moving outward at `outward` times its
    /// offset.
    fn destruction(
        &mut self,
        kinds: &[Kind],
        child: u16,
        (per_radius, count, outward): (f32, u32, f32),
        spawn: Spawn,
        random: &mut Random,
    ) -> u32 {
        let radius = spawn.scale * 0.5;
        if per_radius <= 0.0 || radius <= 0.0 {
            return 0;
        }
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let wanted = (radius / per_radius * count as f32 + 0.5).clamp(0.0, BURST_MAX as f32);
        let Some(Kind::Particle(kind)) = kinds.get(usize::from(child)).copied() else { return 0 };
        let mut made = 0u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
        for _ in 0..wanted as u32 {
            let distance = (1.0 - random.fraction() * random.fraction()) * radius;
            let bearing = random.fraction() * TAU;
            let (dx, dy) = (distance * cos(bearing), distance * sin(bearing));
            let at = [spawn.at[0] + dx, spawn.at[1] + dy, spawn.at[2]];
            let ring = Spawn { at, velocity: [dx * outward, dy * outward, 0.0], ..spawn };
            made += u32::from(self.add_particle(child, &kind, ring, random));
        }
        assert!(made <= BURST_MAX, "a bounded ring");
        assert!(radius > 0.0, "a ring with a radius");
        assert!(per_radius > 0.0, "a density");
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let at_most = wanted + 0.5;
        #[allow(clippy::cast_precision_loss, reason = "small counts")]
        let within = made as f32 <= at_most;
        assert!(within, "no more particles than wanted");
        made
    }
}

impl Effects<'_> {
    /// Keeps the emitter of record `kind` that source `key` (nonzero) runs at `at` for this
    /// frame, starting it if it is new. An emitter not kept before [`Effects::update`] stops.
    pub fn keep(&mut self, kinds: &[Kind], (kind, key): (u16, u64), at: [f32; 3]) {
        assert_ne!(key, 0, "kept emitters have a key");
        if !matches!(kinds.get(usize::from(kind)), Some(Kind::Emitter(_) | Kind::Smoke { .. })) {
            return;
        }
        let count = self.emitter_count as usize;
        if let Some(found) =
            self.emitters[..count].iter_mut().find(|e| e.key == key && e.kind == kind)
        {
            found.kept = true;
            found.position = at;
            return;
        }
        #[allow(clippy::cast_possible_truncation, reason = "a seed from the key's bits")]
        let seed = (key ^ key >> 32) as u32 ^ u32::from(kind) << 16;
        self.add_emitter((kind, key), (at, [0.0; 3]), seed);
        assert!(self.emitter_count as usize >= count, "kept emitters are only added");
        assert!(self.emitter_count as usize <= count + 1, "one at most");
        assert!(
            self.emitter_count as usize == count || self.emitters[count].key == key,
            "the new emitter carries its key"
        );
    }

    /// A damaged unit's fires (`EEEDamagedEffect::Update` 004f8048): at a hit-point share
    /// `share` at or below the record's threshold, `⌈(1 − share / threshold) · points⌉` of its
    /// fire points burn, each running the record's two emitters. `key` names the unit.
    pub fn burn(
        &mut self,
        kinds: &[Kind],
        (kind, key): (u16, u32),
        share: f32,
        points: &[[f32; 3]],
    ) {
        let Some(Kind::Damaged { threshold, first, second }) =
            kinds.get(usize::from(kind)).copied()
        else {
            return;
        };
        if threshold <= 0.0 || share > threshold || share <= 0.0 || points.is_empty() {
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "a few points")]
        let wanted = (1.0 - share / threshold) * points.len() as f32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0..=points")]
        let fires = (rts_engine::scalar::ceiling(wanted).max(0) as usize).min(points.len());
        for (index, at) in points.iter().take(fires.min(64)).enumerate() {
            let base = u64::from(key) << 16 | (index as u64) << 2;
            for (which, emitter) in [first, second].into_iter().enumerate() {
                if let Some(emitter) = emitter {
                    self.keep(kinds, (emitter, base | which as u64 | 1 << 40), *at);
                }
            }
        }
        assert!(fires <= points.len(), "a fire per point at most");
        assert!(share <= threshold, "only the damaged burn");
        assert!(share > 0.0, "the dead do not burn");
        assert!(fires >= 1 || wanted <= 0.0, "a damaged unit burns somewhere");
    }

    /// Keeps the damage smoke of record `kind` (`Kind::Smoke`) on the unit `key` names, at
    /// `points` (its model's damage trail tags, or its place without any), with its hit-point
    /// share `share`, for this frame (`EEE3DDamageSmoke::Update` 004e30fc runs on the unit while
    /// the unit lives and carries it, puffing at every point each time it is due; the points'
    /// emitters here share their clock).
    pub fn smoke(
        &mut self,
        kinds: &[Kind],
        (kind, key): (u16, u32),
        share: f32,
        points: &[[f32; 3]],
    ) {
        if !matches!(kinds.get(usize::from(kind)), Some(Kind::Smoke { .. })) {
            return;
        }
        let base = u64::from(key) << 16 | 1 << 41;
        for (index, at) in (0u64..64).zip(points) {
            let key = base | index;
            self.keep(kinds, (kind, key), *at);
            let count = self.emitter_count as usize;
            if let Some(found) =
                self.emitters[..count].iter_mut().find(|e| e.key == key && e.kind == kind)
            {
                found.share = share;
            }
        }
        assert!(base >> 41 & 1 == 1, "a smoke's key apart from the fires'");
        assert!(share.is_finite() || share.is_nan(), "a share");
    }

    /// Advances every effect by `elapsed` milliseconds of game time: emitters not kept since the
    /// last update stop, free-standing ones run out their lifetime, every emitter due emits,
    /// and every particle moves and ages; the dead leave their pools.
    pub fn update(&mut self, kinds: &[Kind], elapsed: f32, ground: Ground<'_>) {
        assert!(elapsed.is_finite(), "a time");
        assert!(elapsed >= 0.0, "time runs forward");
        if elapsed < STEP_IGNORED_MILLISECONDS {
            return;
        }
        let before = self.emitter_count;
        let mut index = 0usize;
        while index < self.emitter_count as usize {
            let emitter = self.emitters[index];
            let lifetime = match kinds.get(usize::from(emitter.kind)) {
                #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
                Some(Kind::Emitter(kind)) => kind.lifetime_milliseconds as f32,
                Some(Kind::Generator { lifetime, .. }) => *lifetime,
                _ => 0.0,
            };
            let outlasts = emitter.unit != 0
                && matches!(kinds.get(usize::from(emitter.kind)),
                    Some(Kind::Emitter(kind)) if kind.until_dead);
            let aged = emitter.age_milliseconds > lifetime && !outlasts;
            let expired = if emitter.key == 0 { aged || emitter.over } else { !emitter.kept };
            if expired {
                self.emitter_count -= 1;
                self.emitters[index] = self.emitters[self.emitter_count as usize];
            } else {
                index += 1;
            }
        }
        // Emitters spawned by this frame's emissions start next frame.
        let running = self.emitter_count as usize;
        assert!(self.emitter_count <= before, "expiry only removes");
        let wind = [-sin(self.wind_yaw) * WIND_SPEED, cos(self.wind_yaw) * WIND_SPEED, 0.0];
        for index in 0..running {
            self.step_emitter(kinds, index, (elapsed, wind), ground);
            self.emitters[index].kept = false;
        }
        let mut index = 0usize;
        while index < self.particle_count as usize {
            let alive = step_particle(kinds, &mut self.particles[index], (elapsed, wind), ground);
            if alive {
                index += 1;
            } else {
                self.particle_count -= 1;
                self.particles[index] = self.particles[self.particle_count as usize];
            }
        }
        assert!(self.particle_count as usize <= self.particles.len());
        assert!(self.emitter_count as usize <= self.emitters.len());
        assert!(running <= self.emitter_count as usize, "emitters were only added");
        assert!(
            self.emitters[..running].iter().all(|e| !e.kept),
            "every emitter must be kept again"
        );
    }

    /// One emitter's frame (`EEE3DParticleEmitter::Update` 004ec812): it ages; one no source and
    /// no unit carries moves itself (`Move` 004ec4f0), and ends where it leaves the map; and when its
    /// countdown runs out it emits `count` particles, each jittered by the spread and launched
    /// along a random direction, then draws its next interval.
    fn step_emitter(
        &mut self,
        kinds: &[Kind],
        index: usize,
        (elapsed, wind): (f32, [f32; 3]),
        ground: Ground<'_>,
    ) {
        let found = kinds.get(usize::from(self.emitters[index].kind)).copied();
        if let Some(Kind::Smoke { threshold, jitter, intervals, child }) = found {
            self.step_smoke(index, elapsed, (threshold, jitter, intervals, child), kinds);
            return;
        }
        if let Some(Kind::Generator { delay, jitter, child, .. }) = found {
            self.step_generator(index, elapsed, (delay, jitter, child), kinds);
            return;
        }
        let Some(Kind::Emitter(kind)) = found else {
            return;
        };
        let mut emitter = self.emitters[index];
        emitter.age_milliseconds += elapsed;
        if emitter.key == 0 && (emitter.unit == 0 || !kind.fixed) {
            let place = (&mut emitter.position, &mut emitter.velocity);
            let step = elapsed * STEP_PER_MILLISECOND;
            if !kind.motion.advance(place, (step, wind), ground) {
                self.emitters[index].over = true;
                return;
            }
        }
        emitter.countdown_milliseconds -= elapsed;
        if emitter.countdown_milliseconds <= 0.0 {
            for _ in 0..kind.count {
                let random = &mut emitter.random;
                let mut at = emitter.position;
                at[0] = random.around([at[0], kind.spread]);
                at[1] = random.around([at[1], kind.spread]);
                if !kind.flat {
                    at[2] = random.around([at[2], kind.spread]);
                }
                let (pitch, yaw) = (random.around(kind.pitch), random.around(kind.yaw));
                let speed = random.around(kind.speed);
                let velocity = [
                    sin(pitch) * cos(yaw) * speed,
                    sin(pitch) * sin(yaw) * speed,
                    cos(pitch) * speed,
                ];
                let seed = random.fraction().to_bits();
                if let Some(child) = kind.child {
                    self.spawn(kinds, Spawn { kind: child, at, velocity, scale: 1.0, seed });
                }
            }
            #[allow(clippy::cast_precision_loss, reason = "intervals in milliseconds")]
            let spread =
                [kind.interval_milliseconds as f32, kind.interval_spread_milliseconds as f32];
            emitter.countdown_milliseconds = emitter.random.around(spread);
        }
        assert!(emitter.age_milliseconds >= elapsed, "an emitter ages");
        assert!(index < self.emitter_count as usize, "a running emitter");
        assert_eq!(emitter.kind, self.emitters[index].kind, "the same emitter");
        assert_eq!(emitter.key, self.emitters[index].key, "under the same key");
        self.emitters[index] = emitter;
    }
}

impl Effects<'_> {
    /// One smoke generator's frame (`EEE3DSmokeGenerator::Update` 004efb3a): it ages and carries
    /// the frame's milliseconds, and once it carries its delay it puffs its child, each axis
    /// moved by `(0.5 − r) · jitter`, and carries the rest.
    fn step_generator(
        &mut self,
        index: usize,
        elapsed: f32,
        (delay, jitter, child): (f32, f32, Option<u16>),
        kinds: &[Kind],
    ) {
        let mut generator = self.emitters[index];
        generator.age_milliseconds += elapsed;
        generator.countdown_milliseconds += elapsed;
        if generator.countdown_milliseconds >= delay {
            generator.countdown_milliseconds -= delay;
            let random = &mut generator.random;
            let at = generator.position.map(|c| (0.5 - random.fraction()) * jitter + c);
            let seed = random.fraction().to_bits();
            if let Some(child) = child {
                let spawn = Spawn { kind: child, at, velocity: [0.0; 3], scale: 1.0, seed };
                self.spawn(kinds, spawn);
            }
        }
        assert!(generator.countdown_milliseconds >= 0.0, "what it carries");
        assert!(index < self.emitter_count as usize, "a running generator");
        self.emitters[index] = generator;
    }

    /// One damage smoke's frame (`EEE3DDamageSmoke::Update` 004e30fc): the frame's milliseconds
    /// are added to what it has carried; at or above the threshold it puffs nothing; below it the
    /// interval is `round(share / threshold · (at_threshold − at_none) + at_none)` milliseconds,
    /// and once it has carried that much it puffs its child once at the unit, each coordinate
    /// moved by `(0.5 − r) · jitter`, standing still, and carries the rest. A model with damage
    /// trail tag points has one of these at each ([`Effects::smoke`]).
    fn step_smoke(
        &mut self,
        index: usize,
        elapsed: f32,
        (threshold, jitter, [at_none, at_threshold], child): (f32, f32, [u32; 2], Option<u16>),
        kinds: &[Kind],
    ) {
        let mut smoke = self.emitters[index];
        smoke.age_milliseconds += elapsed;
        let share = smoke.share;
        if share < threshold {
            #[allow(clippy::cast_precision_loss, reason = "intervals in milliseconds")]
            let span = at_threshold.wrapping_sub(at_none) as f32;
            #[allow(clippy::cast_precision_loss, reason = "intervals in milliseconds")]
            let interval =
                rts_engine::scalar::round_ties_even(share / threshold * span + at_none as f32)
                    as f32;
            if interval <= smoke.age_milliseconds {
                let random = &mut smoke.random;
                let at = smoke.position.map(|c| random.around([c, jitter]));
                let seed = random.fraction().to_bits();
                if let Some(child) = child {
                    let spawn = Spawn { kind: child, at, velocity: [0.0; 3], scale: 1.0, seed };
                    self.spawn(kinds, spawn);
                }
                smoke.age_milliseconds -= interval;
            }
        } else {
            // The original's effect ends here and a new one starts with nothing carried.
            smoke.age_milliseconds = 0.0;
        }
        assert!(smoke.age_milliseconds.is_finite(), "carried milliseconds");
        assert!(index < self.emitter_count as usize, "a running smoke");
        assert_eq!(smoke.key, self.emitters[index].key, "the same smoke");
        self.emitters[index] = smoke;
    }
}

/// One particle's frame (`FUN_004dde48`, called from `EEE2DParticle::PrepareDraw` 004dda4a):
/// it ages, and dies past its lifetime; otherwise it moves ([`Motion::advance`]), and one that
/// collides and leaves the map dies. Returns whether it lives.
fn step_particle(
    kinds: &[Kind],
    particle: &mut Particle,
    (elapsed, wind): (f32, [f32; 3]),
    ground: Ground<'_>,
) -> bool {
    let kind = match kinds.get(usize::from(particle.kind)).copied() {
        Some(Kind::Particle(kind)) => kind,
        // A debris piece moves as a particle does (`FUN_004eb498`, the 3D particle's twin of
        // `FUN_004dde48`).
        Some(Kind::Model(crate::model_effects::ModelKind {
            look: crate::model_effects::Look::Debris(kind),
            ..
        })) => kind,
        Some(Kind::Sprite(kind)) => return step_sprite(&kind, particle, elapsed),
        Some(Kind::Ripple(ripple)) => return step_ripple(&ripple.shape, particle, elapsed, ground),
        Some(Kind::Shockwave(shape)) => return step_shockwave(&shape, particle, elapsed),
        Some(Kind::Trail(trail)) => return step_trail(&trail.shape, particle, elapsed, wind),
        Some(Kind::Model(kind)) => return crate::model_effects::step(&kind, particle, elapsed),
        Some(Kind::Plume(kind)) => return kind.step(particle, elapsed, wind),
        Some(Kind::Muzzle(kind)) => return kind.step(particle, elapsed, wind),
        _ => return false,
    };
    particle.age_milliseconds += elapsed;
    #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
    let lifetime = kind.lifetime_milliseconds as f32;
    if particle.age_milliseconds > lifetime {
        return false;
    }
    let step = elapsed * STEP_PER_MILLISECOND;
    let place = (&mut particle.position, &mut particle.velocity);
    if !kind.motion().advance(place, (step, wind), ground) {
        return false;
    }
    particle.progress = (particle.age_milliseconds / lifetime).clamp(0.0, 1.0);
    assert!(lifetime > 0.0, "only a lasting particle lives");
    assert!(step > 0.0, "a step forward");
    assert!(particle.age_milliseconds <= lifetime, "alive within its lifetime");
    assert!((0.0..=1.0).contains(&particle.progress), "progress within its life");
    true
}

/// One sprite's frame (`FUN_004da894`): the frame's milliseconds are added to what it has
/// carried; once that reaches the frame time, the frame advances by the frames it holds, counted
/// to nearest (`fistp`, 004da960), and the rest stays carried, below 0 when the count was rounded
/// up. Past the last frame it ends, or, if it loops, starts again at the first. Returns whether
/// it lives. The lightning's update (`EEE2DLightning::Update` 004dbf84) steps the same way.
fn step_sprite(kind: &SpriteKind, sprite: &mut Particle, elapsed: f32) -> bool {
    if kind.speed > 0.0 {
        return step_shot(kind, sprite, elapsed);
    }
    assert!(kind.first_frame <= kind.last_frame, "frames run forward");
    assert!(sprite.frame >= kind.first_frame, "never before the first frame");
    let time = kind.frame_milliseconds.max(1);
    #[allow(clippy::cast_precision_loss, reason = "frame times in milliseconds")]
    let time = time as f32;
    let mut carried = sprite.age_milliseconds + elapsed;
    if time <= carried {
        let frames = rts_engine::scalar::round_ties_even(carried / time).max(0).unsigned_abs();
        carried -= frames as f32 * time;
        sprite.frame = sprite.frame.saturating_add(frames);
        if sprite.frame > kind.last_frame {
            if !kind.looping {
                return false;
            }
            sprite.frame = kind.first_frame;
        }
    }
    sprite.age_milliseconds = carried;
    assert!(carried >= -time || carried.is_nan(), "at most a frame ahead of its time");
    assert!(sprite.frame <= kind.last_frame, "a frame the graphic has");
    true
}

/// One linear projectile's frame (`EEE2DLinearProjectile::Update` 004dca77): its share of the
/// way (the sprite's first tilt) grows by the frame's milliseconds times its speed over its
/// line's length (its velocity), and it ends past the far end; while it flies, its texture
/// frame moves on by the whole frames it has carried, rounded to nearest (`fistp`), going round
/// its graphic's count. Returns whether it lives.
fn step_shot(kind: &SpriteKind, shot: &mut Particle, elapsed: f32) -> bool {
    assert!(kind.speed > 0.0, "one that flies");
    let line = shot.velocity;
    let length = sqrt(line[0] * line[0] + line[1] * line[1] + line[2] * line[2]);
    let step = if length > 0.0 { elapsed * kind.speed / length } else { f32::INFINITY };
    if shot.tilt[0] + step > 1.0 {
        return false;
    }
    shot.tilt[0] += step;
    for (at, along) in shot.position.iter_mut().zip(line) {
        *at += along * step;
    }
    let time = kind.frame_milliseconds.max(1) as f32;
    let carried = shot.age_milliseconds + elapsed;
    shot.age_milliseconds = carried;
    if time <= carried {
        let frames = rts_engine::scalar::round_ties_even(carried / time).max(0).unsigned_abs();
        shot.frame = shot.frame.wrapping_add(frames) % (kind.last_frame.max(kind.first_frame) + 1);
        shot.age_milliseconds = carried - frames as f32 * time;
    }
    assert!((0.0..=1.0).contains(&shot.tilt[0]), "on its line");
    assert!(shot.frame <= kind.last_frame.max(kind.first_frame), "a frame the graphic has");
    true
}

/// One trail puff's frame (`EEE2DFireTrail::Update` 004da278): its progress grows by the frame's
/// milliseconds over its lifetime and it ends past 1; while it lives it moves by the wind (a
/// step a frame, not a millisecond) and rises by 0.0002 (`DAT_0082aea0`) a millisecond.
fn step_trail(shape: &ParticleKind, puff: &mut Particle, elapsed: f32, wind: [f32; 3]) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
    let lifetime = shape.lifetime_milliseconds.max(1) as f32;
    puff.progress += elapsed / lifetime;
    if puff.progress > 1.0 {
        return false;
    }
    for (at, drift) in puff.position.iter_mut().zip(wind) {
        *at += drift;
    }
    puff.position[2] += elapsed * TRAIL_RISE;
    assert!(puff.position.iter().all(|v| v.is_finite()), "a place");
    assert!((0.0..=1.0).contains(&puff.progress), "within its life");
    true
}

/// One ripple's frame (`EEE2DWaterRipple::Update` 004e12f1): its progress grows by the frame's
/// milliseconds over its lifetime and it ends once that passes one; while it lives it stays only
/// where the tile under it is below the water line (`FUN_004ac74e`: the tile's height under
/// zero, the tile found by flooring the position), and one that finds dry land or the map's edge
/// ends. It lies on the water from its first frame, whatever height it was made at (`+0x80` set
/// to 0): a ship's ripple tags are below the water line. Returns whether it lives.
fn step_ripple(
    shape: &ParticleKind,
    ripple: &mut Particle,
    elapsed: f32,
    ground: Ground<'_>,
) -> bool {
    assert!(shape.flat, "a ripple lies flat");
    assert!(elapsed >= 0.0, "time runs forward");
    #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
    let lifetime = shape.lifetime_milliseconds.max(1) as f32;
    ripple.progress += elapsed / lifetime;
    if ripple.progress > 1.0 {
        return false;
    }
    // `f32::floor` is not in `core`: truncate, and step down for a negative fraction.
    let floor = |v: f32| {
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, reason = "a tile")]
        let whole = v as i32 as f32;
        if whole > v { whole - 1.0 } else { whole }
    };
    ripple.position[2] = 0.0;
    let tile = ripple.position.map(floor);
    let wet = ground(tile[0], tile[1]).is_some_and(|(height, _)| height < 0.0);
    assert!(!wet || ripple.progress <= 1.0, "a living ripple is within its life");
    assert!(ripple.progress >= 0.0, "progress never runs back");
    wet
}

/// One shockwave's frame (`EEE2DShockwave::Update` 004df7d1): its progress grows by the frame's
/// milliseconds over its lifetime, and it ends once that passes one. Returns whether it lives.
fn step_shockwave(shape: &ParticleKind, wave: &mut Particle, elapsed: f32) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
    let lifetime = shape.lifetime_milliseconds.max(1) as f32;
    wave.progress += elapsed / lifetime;
    let alive = wave.progress <= 1.0;
    assert!(wave.progress >= 0.0, "progress never runs back");
    assert!(shape.flat, "a shockwave lies on the ground");
    alive
}

/// A colour channel 0..1 as a byte, rounded and clamped.
pub(crate) fn channel(value: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
    let byte = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    assert!(byte <= 255, "a byte");
    assert!(!value.is_nan() || byte == 0, "a number");
    byte
}

/// A particle's vertex colour, `0xAARRGGBB` (`FUN_004f931c` and `FUN_004f8e65`): its fade is
/// `(1 − progress)` of the record's alpha. Blended particles carry the fade as alpha and their
/// colour times their brightness; additive ones carry alpha 1 and fold the fade into the colour.
pub fn particle_colour(kind: &ParticleKind, particle: &Particle) -> u32 {
    // A ripple stays whole to half its life and then fades twice as fast (`004e11c1`).
    let fade = if kind.flat {
        if particle.progress < 0.5 { 1.0 } else { (1.0 - particle.progress) * 2.0 }
    } else {
        (1.0 - particle.progress) * kind.alpha
    };
    let (scale, alpha) =
        if kind.additive { (fade * particle.brightness, 1.0) } else { (particle.brightness, fade) };
    let [r, g, b] = kind.colour.map(|c| channel(c * scale));
    let colour = channel(alpha) << 24 | r << 16 | g << 8 | b;
    assert!(!kind.additive || colour >> 24 == 255, "additive particles are opaque in alpha");
    assert!((0.0..=1.0).contains(&particle.progress), "progress within its life");
    assert!(fade.is_finite(), "a fade");
    assert!(particle.progress < 1.0 || kind.additive || colour >> 24 == 0, "faded out at death");
    colour
}

/// The four corners of a particle's quad, facing the camera: a square whose side grows from
/// `radius_start` to `radius` over its life, turned by its roll in the screen's plane, with
/// texture coordinates (0,0) at the top left (`FUN_004f931c`: the quad in the camera's x–z
/// plane, oriented by the camera's yaw and pitch and the particle's roll).
pub(crate) fn quad(
    kind: &ParticleKind,
    particle: &Particle,
    axes: ([f32; 3], [f32; 3]),
    fogged: f32,
) -> [Vertex; 4] {
    assert!((0.0..=1.0).contains(&fogged), "a share of the colour kept");
    let size =
        kind.radius_start + (kind.radius - kind.radius_start) * kind.ease.share(particle.progress);
    let half = size * 0.5;
    let (s, c) = (sin(particle.roll), cos(particle.roll));
    let (right, up) = match (kind.flat, kind.turned) {
        (true, false) => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        // The camera's right laid on the ground, and square to it there.
        (true, true) => {
            let [x, y, _] = axes.0;
            let length = sqrt(x * x + y * y);
            let (c, s) = if length > 0.0 { (x / length, y / length) } else { (1.0, 0.0) };
            ([c, s, 0.0], [-s, c, 0.0])
        }
        (false, _) => axes,
    };
    let r: [f32; 3] = core::array::from_fn(|i| (c * right[i] + s * up[i]) * half);
    let u: [f32; 3] = core::array::from_fn(|i| (c * up[i] - s * right[i]) * half);
    let colour = dim(particle_colour(kind, particle), fogged);
    let p = particle.position;
    let corner = |x: f32, z: f32, uv: [f32; 2]| Vertex {
        position: core::array::from_fn(|i| p[i] + x * r[i] + z * u[i]),
        normal: [0.0, 0.0, 1.0],
        colour,
        uv,
    };
    let corners = [
        corner(-1.0, 1.0, [0.0, 0.0]),
        corner(1.0, 1.0, [1.0, 0.0]),
        corner(1.0, -1.0, [1.0, 1.0]),
        corner(-1.0, -1.0, [0.0, 1.0]),
    ];
    assert!(size.is_finite(), "a size");
    assert!(corners.iter().all(|v| v.position.iter().all(|x| x.is_finite())), "finite corners");
    assert!(corners.iter().all(|v| v.colour == colour), "one colour for the quad");
    assert!((0.0..=1.0).contains(&particle.progress), "a size between the two radii");
    corners
}

/// `colour`'s red, green and blue times `share`, its alpha kept.
fn dim(colour: u32, share: f32) -> u32 {
    if share >= 1.0 {
        return colour;
    }
    #[allow(clippy::cast_precision_loss, reason = "bytes")]
    let scale = |shift: u32| channel(((colour >> shift) & 0xff) as f32 / 255.0 * share) << shift;
    assert!(share >= 0.0, "a share, never negative");
    let dimmed = (colour & 0xff00_0000) | scale(16) | scale(8) | scale(0);
    assert_eq!(dimmed >> 24, colour >> 24, "the alpha kept");
    assert!(dimmed >> 16 & 0xff <= colour >> 16 & 0xff, "red never grows");
    assert!(dimmed & 0xff <= colour & 0xff, "blue never grows");
    assert!(share > 0.0 || dimmed & 0x00ff_ffff == 0, "fully fogged, black: adds nothing");
    dimmed
}

/// How much of an additive particle's colour the fog leaves at camera depth `depth`
/// (`FUN_004f8dd9`): all of it inside the fog's start, none past its end, linearly between;
/// all of it without fog.
pub fn fog_share(fog: Option<Fog>, depth: f32) -> f32 {
    let Some(fog) = fog else { return 1.0 };
    assert!(fog.end > fog.start, "fog has a range");
    assert!(fog.start.is_finite() && fog.end.is_finite(), "a finite range");
    let share = ((fog.end - depth) / (fog.end - fog.start)).clamp(0.0, 1.0);
    assert!((0.0..=1.0).contains(&share) || depth.is_nan(), "a share");
    assert!(depth > fog.start || share == 1.0, "untouched before the fog starts");
    assert!(depth < fog.end || share == 0.0, "gone past its end");
    share
}

/// The state particles draw with (`ParticleSystemDrawBatch_004f9569` and `_004f9658`): culling
/// none, depth test without write, colour from the vertices, and blend one + one for additive
/// particles or source alpha over the rest for blended ones. Blended particles go through the
/// world fog `fog`; additive ones draw with fog off and fold it into their colour
/// ([`fog_share`]), since fogging toward a colour would brighten what they add.
pub fn particle_state(additive: bool, fog: Option<Fog>) -> State {
    let blend = if additive { Blend::Additive } else { Blend::Alpha };
    let state = State {
        blend,
        depth: Depth::Test,
        cull: Cull::None,
        address: Address::Clamp,
        fog: if additive { None } else { fog },
        ..State::USUAL
    };
    assert_eq!(state.depth, Depth::Test, "particles never write depth");
    assert_eq!(state.cull, Cull::None, "both faces");
    assert_eq!(state.colour, Source::Modulate, "texture times the vertex colour");
    assert_eq!(state.alpha, Source::Modulate, "texture alpha times the fade");
    assert_eq!(state.compare, Compare::LessEqual, "the game's depth compare");
    assert!(!additive || state.fog.is_none(), "additive particles fold fog into their colour");
    assert!(additive || state.fog == fog, "blended ones draw through it");
    assert_eq!(state.filter, Filter::Bilinear);
    state
}

/// The alpha reference of one batch of particles: the smallest of its particles' graphics'
/// (`AddBlendedParticleVertices_004f931c` and `AddAdditiveParticleVertices_004f8e65` keep it at
/// `008d2620` and `008d2630`), since a batch is one draw. Only particles (type 46) share the
/// batch; every other class draws by itself with its own. The port takes the frame's particles
/// of the blend as one batch, where the original begins another every 512 quads **[port]**.
fn batch_reference(kinds: &[Kind], particles: &[Particle], additive: bool) -> u8 {
    let references = particles.iter().filter_map(|p| match kinds.get(usize::from(p.kind)) {
        Some(Kind::Particle(kind)) if kind.additive == additive => Some(kind.alpha_above),
        _ => None,
    });
    references.min().unwrap_or(0)
}

/// The units' light on a face turned to the camera whose right and up are `axes`: the ambient
/// and the sun by its cosine, held to 1.
fn facing_light(camera: &Camera, (right, up): ([f32; 3], [f32; 3])) -> [f32; 3] {
    let sun = crate::model::Sun::units_at(camera.time_of_day);
    let cross = |i: usize, j: usize| right[i] * up[j] - right[j] * up[i];
    let face = [cross(1, 2), cross(2, 0), cross(0, 1)];
    // The face that looks up is the one the camera, above the ground, sees.
    let side = if face[2] < 0.0 { -1.0 } else { 1.0 };
    let cosine: f32 = (0..3).map(|i| face[i] * side * sun.toward[i]).sum();
    let light: [f32; 3] =
        core::array::from_fn(|i| (sun.ambient[i] + sun.direct[i] * cosine.max(0.0)).min(1.0));
    assert!(light.iter().all(|l| *l >= 0.0), "light adds");
    assert!(cosine.is_finite(), "an angle");
    light
}

/// Which of the frame's passes draws an effect: each class overrides one of the vtable slots the
/// passes call for the effects filed on their lists (`008d2c7c` on, one list a pass).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The terrain's (`EEROTerrain::Render` 00508390, slot 4), at the near end of the depth
    /// range, under everything drawn after: the teleport, the command confirmations, the
    /// marching lines, and the volcano, which puts the whole range back for itself.
    Terrain,
    /// The ground shadows' (`EEROGroundShadows::Render` 00506ad8, slot 2), after the shadows
    /// and under the units: the farms and the earthquake's crack.
    Shadows,
    /// The units' (`EEROUnits::Render` 0050d90e, slot 5), after the units and under the water:
    /// the water ripples, the additive pass, the disease, the virus, the shield, the shells and
    /// the swarms.
    Units,
    /// The water's (slot 6), over the water: every other class.
    Water,
}

impl Pass {
    /// The pass that draws a record's effect.
    pub fn of(kind: &Kind) -> Pass {
        use crate::model_effects::Look;
        use crate::unit_effects::Sort;
        let Kind::Model(model) = kind else {
            return if matches!(kind, Kind::Ripple(_)) { Pass::Units } else { Pass::Water };
        };
        let pass = match model.look {
            Look::Teleport { .. } => Pass::Terrain,
            Look::Additive | Look::Swarm | Look::Tracer { blended: true, .. } => Pass::Units,
            Look::OnUnit(look) => match look.sort {
                Sort::Disease | Sort::Virus | Sort::Shield => Pass::Units,
                Sort::Hurricane | Sort::Pulse => Pass::Water,
            },
            _ => Pass::Water,
        };
        assert!(pass != Pass::Shadows, "the farms and the crack are kept by the caller");
        assert!(
            pass != Pass::Terrain || matches!(model.look, Look::Teleport { .. }),
            "the one model effect the terrain's pass draws"
        );
        pass
    }
}

/// Records every particle in `particles` that `pass` draws (every one without a pass) from
/// `camera` into `list`: the blended ones first, then the additive ones (`FUN_004f9716` flushes the two batches in that order), each run of one
/// record's particles as one textured draw. `texture` gives a record's texture, if loaded.
/// A batch holds as many quads as `vertices` and `indices` have room for, up to
/// [`BATCH_QUADS_MAX`]. Returns the quads recorded.
pub fn draw<'t>(
    (particles, pass): (&[Particle], Option<Pass>),
    (kinds, texture): (&[Kind], &dyn Fn(u16, u32) -> Option<Texture<'t>>),
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let room = (vertices.len() / 4).min(indices.len() / 6).min(BATCH_QUADS_MAX);
    assert!(room >= 1, "room for a quad");
    assert!(room * 4 <= vertices.len(), "room for a batch's corners");
    assert!(room * 6 <= indices.len(), "room for a batch's triangles");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let view = transform.world_view.0;
    // The camera's right and up in the world: the first two rows of the view's rotation.
    let axes = ([view[0], view[1], view[2]], [view[4], view[5], view[6]]);
    let dot = axes.0[0] * axes.1[0] + axes.0[1] * axes.1[1] + axes.0[2] * axes.1[2];
    assert!(dot.abs() < 1.0e-4, "right and up are square to each other");
    let light = facing_light(camera, axes);
    let mut written = 0u32;
    for additive in [false, true] {
        let plain = particle_state(additive, fog);
        let shared = batch_reference(kinds, particles, additive);
        let state_of = |record: u16, above: u8| {
            let batched = matches!(kinds.get(usize::from(record)), Some(Kind::Particle(_)));
            State { alpha_above: Some(if batched { shared } else { above }), ..plain }
        };
        let mut state = plain;
        let mut quads = 0usize;
        let mut batch: Option<(u16, u32)> = None;
        for particle in particles {
            let kind = kinds.get(usize::from(particle.kind));
            if pass.is_some_and(|p| kind.is_none_or(|k| Pass::of(k) != p)) {
                continue;
            }
            let Some((pieces, count, frame)) = pieces(kinds, particle) else { continue };
            if pieces[0].0.additive != additive {
                continue;
            }
            for (kind, piece) in &pieces[..count] {
                if batch.is_some_and(|b| b != (particle.kind, frame)) || quads == room {
                    let picture = batch.and_then(|(r, f)| texture(r, f));
                    let (v, i) = (&vertices[..quads * 4], &indices[..quads * 6]);
                    let recorded = list.draw_triangles(&state, &transform, v, i, picture.as_ref());
                    written += u32::try_from(quads).expect("a batch") * u32::from(recorded);
                    quads = 0;
                }
                batch = Some((particle.kind, frame));
                state = state_of(particle.kind, kind.alpha_above);
                let depth = transform.world_view.apply(piece.position)[2];
                let fogged = if additive { fog_share(fog, depth) } else { 1.0 };
                let mut kind = *kind;
                if kind.lit {
                    kind.colour = core::array::from_fn(|i| kind.colour[i] * light[i]);
                }
                let corners = quad(&kind, piece, axes, fogged);
                vertices[quads * 4..quads * 4 + 4].copy_from_slice(&corners);
                let first = u16::try_from(quads * 4).expect("a batch's vertices fit u16");
                let corners = [0, 1, 2, 0, 2, 3].map(|k| first + k);
                indices[quads * 6..quads * 6 + 6].copy_from_slice(&corners);
                quads += 1;
                assert!(quads <= room, "a bounded batch");
            }
        }
        if quads > 0 {
            let picture = batch.and_then(|(r, f)| texture(r, f));
            let (v, i) = (&vertices[..quads * 4], &indices[..quads * 6]);
            let recorded = list.draw_triangles(&state, &transform, v, i, picture.as_ref());
            written += u32::try_from(quads).expect("a batch") * u32::from(recorded);
        }
    }
    assert!(written as usize <= particles.len() * 3, "three quads a particle at most");
    written
}

/// Up to three quads, each a look and a particle at its place; how many; the texture frame.
type Pieces = ([(ParticleKind, Particle); 3], usize, u32);

/// The quads `particle` draws as, each a particle record's look and a particle at its place,
/// and its texture frame: one for a particle, sprite, ripple, shockwave or plume, up to three for
/// a muzzle smoke ([`crate::smoke::MuzzleKind::pieces`]); `None` for what draws otherwise.
fn pieces(kinds: &[Kind], particle: &Particle) -> Option<Pieces> {
    let one = |kind: ParticleKind| [(kind, *particle); 3];
    let found = match kinds.get(usize::from(particle.kind)).copied()? {
        Kind::Particle(kind) => (one(kind), 1, 0),
        Kind::Sprite(kind) => (one(kind.as_particle()), 1, particle.frame),
        Kind::Ripple(ripple) | Kind::Trail(ripple) => (one(ripple.shape), 1, 0),
        Kind::Shockwave(shape) | Kind::Plume(crate::smoke::PlumeKind { shape, .. }) => {
            (one(shape), 1, 0)
        }
        Kind::Muzzle(kind) => {
            let (pieces, count) = kind.pieces(particle);
            (pieces, count, 0)
        }
        _ => return None,
    };
    assert!((1..=3).contains(&found.1), "a quad at least, three at most");
    assert!(found.0[..found.1].iter().all(|(k, _)| k.additive == found.0[0].0.additive));
    Some(found)
}

/// One light glow to draw: its record (a [`Kind::Glow`]), where it shines, and its colour
/// (0 to 1 per channel, the tag's [`crate::tags::Blink`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Glow {
    pub kind: u16,
    pub at: [f32; 3],
    pub colour: [f32; 3],
}

/// Records `glows` from `camera` into `list` as `EEE2DLightGlow::Draw` (004db78a) adds them to
/// the additive particle batch (`AddAdditiveParticleVertices_004f8e65`): each a camera-facing
/// quad of side the record's radius, unrolled, its colour the glow's times the fog's share at
/// its depth ([`fog_share`]), alpha 1, with the record's texture; each run of one record's glows
/// one draw. Additive blending adds the same whichever comes first, so drawing them after the
/// particles' additive batch leaves the picture as one batch would. Returns the quads recorded.
pub fn draw_glows<'t>(
    glows: &[Glow],
    (kinds, texture): (&[Kind], &dyn Fn(u16, u32) -> Option<Texture<'t>>),
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
    (vertices, indices): (&mut [Vertex], &mut [u16]),
) -> u32 {
    let room = (vertices.len() / 4).min(indices.len() / 6).min(BATCH_QUADS_MAX);
    assert!(room >= 1, "room for a quad");
    assert!(room * 4 <= vertices.len() && room * 6 <= indices.len(), "room for a batch");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let view = transform.world_view.0;
    let axes = ([view[0], view[1], view[2]], [view[4], view[5], view[6]]);
    let state = particle_state(true, fog);
    let (mut written, mut quads, mut batch) = (0u32, 0usize, None::<u16>);
    for glow in glows {
        let radius = match kinds.get(usize::from(glow.kind)).copied() {
            Some(Kind::Glow { radius, .. }) => radius,
            // A plasma pulse: a sprite held at its first texture frame.
            Some(Kind::Sprite(sprite)) => sprite.radius,
            _ => continue,
        };
        if batch.is_some_and(|b| b != glow.kind) || quads == room {
            let picture = batch.and_then(|r| texture(r, 0));
            let (v, i) = (&vertices[..quads * 4], &indices[..quads * 6]);
            let recorded = list.draw_triangles(&state, &transform, v, i, picture.as_ref());
            written += u32::try_from(quads).expect("a batch") * u32::from(recorded);
            quads = 0;
        }
        batch = Some(glow.kind);
        let kind = ParticleKind {
            radius_start: radius,
            radius,
            alpha: 1.0,
            brightness: 1.0,
            colour: glow.colour,
            additive: true,
            ..ParticleKind::default()
        };
        let lit = Particle { position: glow.at, brightness: 1.0, ..Particle::default() };
        let depth = transform.world_view.apply(glow.at)[2];
        let corners = quad(&kind, &lit, axes, fog_share(fog, depth));
        vertices[quads * 4..quads * 4 + 4].copy_from_slice(&corners);
        let first = u16::try_from(quads * 4).expect("a batch's vertices fit u16");
        indices[quads * 6..quads * 6 + 6].copy_from_slice(&[0, 1, 2, 0, 2, 3].map(|k| first + k));
        quads += 1;
    }
    if quads > 0 {
        let picture = batch.and_then(|r| texture(r, 0));
        let (v, i) = (&vertices[..quads * 4], &indices[..quads * 6]);
        let recorded = list.draw_triangles(&state, &transform, v, i, picture.as_ref());
        written += u32::try_from(quads).expect("a batch") * u32::from(recorded);
    }
    assert!(written as usize <= glows.len(), "a quad a glow at most");
    written
}

#[cfg(test)]
mod tests {
    /// A value drawn around a large centre stays within the spread, allowing for f32 rounding:
    /// an effect far across a big map once tripped the bound's fixed 1e-6 slack, so this draws
    /// many values around centres up to the largest map's size and checks none is refused.
    #[test]
    fn values_around_a_far_centre_pass_the_bound() {
        let mut random = super::Random::new(0x1234_5678);
        for centre in [0.0f32, 1.5, 250.25, 1023.9, 4096.0] {
            for spread in [0.0f32, 0.001, 0.5, 3.0] {
                for _ in 0..1000 {
                    let value = random.around([centre, spread]);
                    assert!((value - centre).abs() <= spread * 0.5 + 0.01, "near the centre");
                }
            }
        }
    }

    use super::{
        Ease, Effects, Emitter, EmitterKind, Host, Kind, Motion, Particle, ParticleKind,
        RECORD_BYTES, Spawn, SpriteKind, batch_reference, dim, draw, fog_share, particle_colour,
        particle_state, step_shockwave,
    };
    use crate::scene::Camera;
    use render::raster::{Target, Texture, Vertex};

    /// No ground under anything: nothing collides.
    fn flat(_: f32, _: f32) -> Option<(f32, [f32; 3])> {
        Some((-1000.0, [0.0, 0.0, 1.0]))
    }

    fn smoke() -> ParticleKind {
        ParticleKind {
            radius_start: 1.0,
            radius: 3.0,
            lifetime_milliseconds: 1000,
            alpha: 1.0,
            brightness: 1.0,
            colour: [1.0; 3],
            upright: true,
            graphic: -1,
            ..ParticleKind::default()
        }
    }

    fn at(kind: u16, at: [f32; 3], velocity: [f32; 3]) -> Spawn {
        Spawn { kind, at, velocity, scale: 1.0, seed: 7 }
    }

    /// The update against values worked by hand: drag 0.5, gravity 2 and rise 0.1 over one
    /// 100 ms step (a step of 0.1) from a velocity of (1, 0, 0); then the particle lives to its
    /// lifetime and dies just past it.
    #[test]
    fn particles_move_and_age_as_worked_by_hand() {
        let kind = ParticleKind { drag: 0.5, gravity: 2.0, rise_speed: 0.1, ..smoke() };
        let kinds = [Kind::Particle(kind)];
        let (mut particles, mut emitters) = ([Particle::default(); 4], [Emitter::default(); 2]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        assert_eq!(effects.spawn(&kinds, at(0, [0.0; 3], [1.0, 0.0, 0.0])), 1);
        effects.update(&kinds, 100.0, &flat);
        let p = effects.particles()[0];
        // v.x = 1 − 0.5·1·0.1; x = 0.95·0.1. v.z = (−2 − 0)·0.1; z = −0.2·0.1 + 0.1·0.1.
        assert!((p.velocity[0] - 0.95).abs() < 1.0e-6, "{:?}", p.velocity);
        assert!((p.position[0] - 0.095).abs() < 1.0e-6, "{:?}", p.position);
        assert!((p.velocity[2] + 0.2).abs() < 1.0e-6, "{:?}", p.velocity);
        assert!((p.position[2] + 0.01).abs() < 1.0e-6, "{:?}", p.position);
        assert!((p.progress - 0.1).abs() < 1.0e-6, "a tenth of its life");
        effects.update(&kinds, 900.0, &flat);
        assert_eq!(effects.particles().len(), 1, "alive at exactly its lifetime");
        effects.update(&kinds, 1.0, &flat);
        assert!(effects.particles().is_empty(), "dead just past it");
    }

    /// A colliding particle falling onto flat ground stops there and bounces up with half its
    /// speed for a bounce of 0.5 (−1 − 0.5 of the speed into the ground added along the normal).
    #[test]
    fn particles_bounce_off_the_ground() {
        let kind = ParticleKind { collides: true, bounce: 0.5, ..smoke() };
        let kinds = [Kind::Particle(kind)];
        let (mut particles, mut emitters) = ([Particle::default(); 2], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.spawn(&kinds, at(0, [0.0, 0.0, 0.05], [0.0, 0.0, -1.0]));
        let ground = |_: f32, _: f32| Some((0.0, [0.0, 0.0, 1.0]));
        effects.update(&kinds, 100.0, &ground);
        let p = effects.particles()[0];
        assert_eq!(p.position[2], 0.0, "on the ground");
        assert!((p.velocity[2] - 0.5).abs() < 1.0e-6, "{:?}", p.velocity);
        let off = |_: f32, _: f32| None;
        effects.update(&kinds, 100.0, &off);
        assert!(effects.particles().is_empty(), "off the map, gone");
    }

    /// The pools hold what they were given and drop the rest, counting it.
    #[test]
    fn the_pools_have_a_fixed_capacity() {
        let kinds = [Kind::Particle(smoke())];
        let (mut particles, mut emitters) = ([Particle::default(); 8], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let made: u32 = (0..11).map(|_| effects.spawn(&kinds, at(0, [0.0; 3], [0.0; 3]))).sum();
        assert_eq!(made, 8);
        assert_eq!(effects.particles().len(), 8, "full");
        assert_eq!(effects.dropped, 3, "the rest dropped");
        let emitting = [Kind::Emitter(EmitterKind { count: 1, ..EmitterKind::default() })];
        effects.keep(&emitting, (0, 1), [0.0; 3]);
        effects.keep(&emitting, (0, 2), [0.0; 3]);
        assert_eq!(effects.emitter_count(), 1, "one emitter slot");
        assert_eq!(effects.dropped, 4);
    }

    /// Records of each type land in the pass whose vtable slot their class overrides: the
    /// teleport (63) in the terrain's; the ripple (34), the additive pass (39), the swarm (37)
    /// and the shells (38) in the units'; the splash (27), the tracer (33), the beam (64) and a
    /// sprite (6) in the water's.
    #[test]
    fn each_effect_is_drawn_by_its_classs_pass() {
        use super::{Pass, RECORD_BYTES};
        let pass = |sort: i32| {
            let mut bytes = [0u8; RECORD_BYTES];
            bytes[0x6c..0x70].copy_from_slice(&sort.to_le_bytes());
            bytes[0x7c..0x80].copy_from_slice(&1.0f32.to_le_bytes());
            bytes[0x8c..0x90].copy_from_slice(&1000i32.to_le_bytes());
            let kind = Kind::read(&bytes);
            assert!(!matches!(kind, Kind::None), "type {sort} is read");
            Pass::of(&kind)
        };
        assert_eq!(pass(63), Pass::Terrain);
        assert_eq!([34, 39, 37, 38].map(pass), [Pass::Units; 4]);
        assert_eq!([27, 33, 64, 6].map(pass), [Pass::Water; 4]);
    }

    /// One additive particle, untextured, coloured (0.5, 0.25, 0) at full fade, drawn over a
    /// grey target: the pixels under it gain its colour (0x20 + 0x80, 0x20 + 0x40, 0x20) and
    /// those outside keep the grey; the depth buffer is untouched.
    #[test]
    fn an_additive_particle_adds_its_colour() {
        let kind = ParticleKind { additive: true, colour: [0.5, 0.25, 0.0], ..smoke() };
        let kinds = [Kind::Particle(kind)];
        let (mut particles, mut emitters) = ([Particle::default(); 1], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.spawn(&kinds, at(0, [8.0, 8.0, 0.0], [0.0; 3]));
        let p = effects.particles()[0];
        assert_eq!(particle_colour(&kind, &p), 0xff80_4000, "the fade is in the colour");
        let (mut colour, mut depth) = ([0x0020_2020u32; 256], [1.0f32; 256]);
        let mut target = Target::new(16, 16, &mut colour, &mut depth);
        let camera = Camera::top_down((8.0, 8.0, 0.0), 0.2);
        let mut vertices = [Vertex::default(); 8];
        let mut indices = [0u16; 12];
        let none = |_: u16, _: u32| None;
        let (_, written) = crate::testing::draw(&mut target, |list| {
            draw(
                (effects.particles(), None),
                (&kinds, &none),
                &camera,
                list,
                (&mut vertices, &mut indices),
            )
        });
        assert!(written > 16, "a quad of some pixels: {written}");
        assert_eq!(colour[8 * 16 + 8], 0x00a0_6020, "added at the centre");
        assert_eq!(colour[0], 0x0020_2020, "the corner is outside the quad");
        assert!(depth.iter().all(|d| *d == 1.0), "particles do not write depth");
    }

    /// A sprite of three frames, 200 ms each, as the blood of a hit (`Impact Blood`: graphic
    /// frames 0 to 2 at 200 ms). It shows each frame for its time, carries what is left over
    /// (a frame at 450 ms is the third, with 50 ms carried), and ends when the frame count passes
    /// the last, at 600 ms, as `FUN_004da894` does.
    #[test]
    fn a_sprite_plays_its_frames_once() {
        let sprite = SpriteKind { last_frame: 2, frame_milliseconds: 200, ..SpriteKind::default() };
        let kinds = [Kind::Sprite(sprite)];
        let (mut particles, mut emitters) = ([Particle::default(); 2], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        assert_eq!(effects.spawn(&kinds, at(0, [1.0, 2.0, 3.0], [0.0; 3])), 1);
        assert_eq!(effects.particles()[0].frame, 0, "at the first frame");
        effects.update(&kinds, 199.0, &flat);
        assert_eq!(effects.particles()[0].frame, 0, "still the first");
        effects.update(&kinds, 251.0, &flat);
        let p = effects.particles()[0];
        assert_eq!((p.frame, p.age_milliseconds), (2, 50.0), "450 ms in: the third, 50 carried");
        assert_eq!(p.position, [1.0, 2.0, 3.0], "a sprite stays where it was made");
        effects.update(&kinds, 149.0, &flat);
        assert_eq!(effects.particles().len(), 1, "alive at 599 ms");
        effects.update(&kinds, 1.0, &flat);
        assert!(effects.particles().is_empty(), "gone at 600 ms, past its last frame");
    }

    /// A frame that covers one and three quarters of a sprite's frames moves it on by two, the
    /// quarter owed (`fistp` at 004da960 rounds to nearest), and the next frame pays it back.
    #[test]
    fn a_sprite_counts_frames_to_nearest() {
        let sprite = SpriteKind { last_frame: 9, frame_milliseconds: 100, ..SpriteKind::default() };
        let kinds = [Kind::Sprite(sprite)];
        let (mut particles, mut emitters) = ([Particle::default(); 2], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        assert_eq!(effects.spawn(&kinds, at(0, [0.0; 3], [0.0; 3])), 1);
        effects.update(&kinds, 175.0, &flat);
        let p = effects.particles()[0];
        assert_eq!((p.frame, p.age_milliseconds), (2, -25.0), "two frames, a quarter owed");
        effects.update(&kinds, 100.0, &flat);
        let p = effects.particles()[0];
        assert_eq!((p.frame, p.age_milliseconds), (2, 75.0), "the next not yet due");
    }

    /// A looping sprite starts over at its first frame instead of ending; a sprite with one
    /// frame of 80 ms (`Impact Sparks`) shows for 80 ms and is gone.
    #[test]
    fn a_sprite_loops_or_ends() {
        let looping = SpriteKind {
            last_frame: 1,
            frame_milliseconds: 100,
            looping: true,
            ..SpriteKind::default()
        };
        let flash = SpriteKind { frame_milliseconds: 80, ..SpriteKind::default() };
        let kinds = [Kind::Sprite(looping), Kind::Sprite(flash)];
        let (mut particles, mut emitters) = ([Particle::default(); 4], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.spawn(&kinds, at(0, [0.0; 3], [0.0; 3]));
        effects.spawn(&kinds, at(1, [0.0; 3], [0.0; 3]));
        effects.update(&kinds, 79.0, &flat);
        assert_eq!(effects.particles().len(), 2, "both alive before 80 ms");
        effects.update(&kinds, 21.0, &flat);
        assert_eq!(effects.particles().len(), 1, "the flash is gone");
        assert_eq!(effects.particles()[0].frame, 1, "the loop is on its second frame");
        effects.update(&kinds, 100.0, &flat);
        assert_eq!(effects.particles()[0].frame, 0, "and starts over");
    }

    /// A sprite is an additive quad of the record's radius with the texture of its current
    /// frame: of two frames, one a solid red and one a solid green, the pixels under it carry
    /// the one the frame names.
    #[test]
    fn a_sprite_draws_its_current_frame() {
        let sprite = SpriteKind {
            radius: 1.0,
            last_frame: 1,
            frame_milliseconds: 100,
            ..SpriteKind::default()
        };
        let kinds = [Kind::Sprite(sprite)];
        let red = [0xffff_0000u32; 4];
        let green = [0xff00_ff00u32; 4];
        let texture = |frame: u32| Texture {
            width: 2,
            height: 2,
            texels: if frame == 0 { &red } else { &green },
            levels: &[],
        };
        let lookup = |_: u16, frame: u32| Some(texture(frame));
        let (mut particles, mut emitters) = ([Particle::default(); 1], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.spawn(&kinds, at(0, [8.0, 8.0, 0.0], [0.0; 3]));
        let camera = Camera::top_down((8.0, 8.0, 0.0), 0.2);
        let mut vertices = [Vertex::default(); 8];
        let mut indices = [0u16; 12];
        for (frame, expect) in [(0u32, 0x00ff_2020u32), (1, 0x0020_ff20)] {
            let (mut colour, mut depth) = ([0x0020_2020u32; 256], [1.0f32; 256]);
            let mut target = Target::new(16, 16, &mut colour, &mut depth);
            let mut now = *effects.particles().first().expect("a sprite");
            now.frame = frame;
            let (_, written) = crate::testing::draw(&mut target, |list| {
                let batch = [now];
                draw(
                    (&batch, None),
                    (&kinds, &lookup),
                    &camera,
                    list,
                    (&mut vertices, &mut indices),
                )
            });
            assert!(written > 16, "a quad of some pixels: {written}");
            assert_eq!(colour[8 * 16 + 8], expect, "frame {frame} added at the centre");
            assert_eq!(colour[0], 0x0020_2020, "the corner is outside the quad");
        }
    }

    /// A sprite record is read from `dbgfxeffects`: types 6 and 7, the quad's side from `+0x7c`,
    /// the graphic from `+0x74`, and the loop flag from the byte at `+0xdc`.
    #[test]
    fn a_sprite_record_is_read() {
        for kind in [6i32, 7] {
            let mut record = [0u8; RECORD_BYTES];
            record[0x6c..0x70].copy_from_slice(&kind.to_le_bytes());
            record[0x74..0x78].copy_from_slice(&210i32.to_le_bytes());
            record[0x7c..0x80].copy_from_slice(&0.25f32.to_le_bytes());
            let Kind::Sprite(sprite) = Kind::read(&record) else { panic!("a sprite") };
            assert_eq!((sprite.radius, sprite.graphic, sprite.looping), (0.25, 210, false));
            record[0xdc] = 1;
            let Kind::Sprite(sprite) = Kind::read(&record) else { panic!("a sprite") };
            assert!(sprite.looping, "the byte at 0xdc");
        }
    }

    /// An emitter on its own falls, bounces and ends off the map (004ec4f0); those on a unit go
    /// with it or move themselves, and end by its hit points or its death (004ec812, 004ea745).
    #[test]
    fn emitters_move_and_follow_their_units() {
        let (kinds, puff) = carried_kinds();
        let count = |effects: &Effects<'_>| effects.emitter_count();
        // Free, the debris emitter falls from 1 under a gravity of 2 and bounces at half speed;
        // off the map it ends at once.
        let (mut particles, mut emitters) = ([Particle::default(); 64], [Emitter::default(); 4]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let launch = Spawn { velocity: [1.0, 0.0, 0.0], ..at(1, [5.0, 5.0, 1.0], [0.0; 3]) };
        effects.spawn(&kinds, launch);
        let level = |_: f32, _: f32| Some((0.0, [0.0, 0.0, 1.0]));
        effects.update(&kinds, 500.0, &level);
        let first = effects.particles()[0];
        assert_eq!((first.kind, first.position), (puff, [5.5, 5.0, 0.5]), "it emits as it goes");
        effects.update(&kinds, 500.0, &level);
        effects.update(&kinds, 250.0, &level);
        let last = *effects.particles().last().unwrap();
        assert_eq!((last.position[0], last.position[2]), (6.25, 0.125), "off the ground again");
        let off = |_: f32, _: f32| None;
        effects.update(&kinds, 1.0, &off);
        effects.update(&kinds, 1.0, &off);
        assert_eq!(count(&effects), 0, "gone off the map");

        // An effect of two on a unit: the fixed one goes where its unit does, the other moves
        // itself; the first ends with the unit's hit points and the second only as it is Dead,
        // long past its lifetime.
        let (mut particles, mut emitters) = ([Particle::default(); 64], [Emitter::default(); 4]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.spawn_on(&kinds, at(3, [5.0, 5.0, 0.0], [0.0; 3]), 77);
        assert_eq!(count(&effects), 2, "both children");
        let host = |hit_points: bool, dead: bool| {
            move |unit: u32, _: u32| {
                (unit == 78).then_some(Host { at: [9.0, 9.0, 2.0], hit_points, dead })
            }
        };
        // The unit is replaced by another, which carries both on.
        effects.replace_unit((77, 78));
        effects.follow(&kinds, &host(true, false));
        effects.update(&kinds, 10.0, &flat);
        let puffed = |x: f32| effects.particles().iter().any(|p| p.position[0] == x);
        assert!(puffed(9.0) && puffed(5.0), "one at the unit and one where it was made");
        effects.follow(&kinds, &host(false, false));
        effects.update(&kinds, 5_000.0, &flat);
        assert_eq!(count(&effects), 1, "the burning goes on past its lifetime");
        effects.update(&kinds, 10.0, &flat);
        assert_eq!(count(&effects), 1);
        effects.follow(&kinds, &host(false, true));
        effects.update(&kinds, 10.0, &flat);
        assert_eq!(count(&effects), 0, "until it is dead");
    }

    /// The wind carries what it can: at a yaw of a quarter turn it blows toward −x.
    #[test]
    fn the_wind_blows_along_its_yaw() {
        let drifting = ParticleKind { wind_factor: 1000.0, gravity: 0.0, drag: 0.0, ..smoke() };
        let kinds = [Kind::Particle(drifting)];
        let (mut particles, mut emitters) = ([Particle::default(); 4], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        effects.wind_yaw = core::f32::consts::FRAC_PI_2;
        effects.spawn(&kinds, at(0, [5.0, 5.0, 1.0], [0.0; 3]));
        effects.update(&kinds, 100.0, &flat);
        let moved = effects.particles()[0].position;
        assert!((moved[0] - 4.9).abs() < 1.0e-4 && (moved[1] - 5.0).abs() < 1.0e-4, "{moved:?}");
    }

    /// A puff standing still, an emitter of it that falls and bounces, one fixed on its unit
    /// while that lives, and both together.
    fn carried_kinds() -> ([Kind; 4], u16) {
        let still = ParticleKind {
            lifetime_milliseconds: 60_000,
            gravity: 0.0,
            rise_speed: 0.0,
            ..ParticleKind::default()
        };
        let falling = EmitterKind {
            lifetime_milliseconds: 3_500,
            interval_milliseconds: 1,
            count: 1,
            child: Some(0),
            motion: Motion { gravity: 2.0, bounce: 0.5, collides: true, ..Motion::default() },
            until_dead: true,
            ..EmitterKind::default()
        };
        let on_unit = EmitterKind {
            fixed: true,
            while_alive: true,
            until_dead: false,
            lifetime_milliseconds: 90_000,
            ..falling
        };
        let both = Kind::Multi { first: Some(1), second: Some(2) };
        ([Kind::Particle(still), Kind::Emitter(falling), Kind::Emitter(on_unit), both], 0)
    }

    /// An emitter kept for a second spawns the same particles, in the same places, from the
    /// same key twice over; another key draws other numbers.
    #[test]
    fn a_fixed_seed_makes_a_fixed_sequence() {
        let emitter = EmitterKind {
            interval_milliseconds: 100,
            interval_spread_milliseconds: 20,
            count: 2,
            spread: 0.2,
            pitch: [0.5, 0.3],
            yaw: [0.0, 6.0],
            speed: [1.0, 0.5],
            child: Some(1),
            ..EmitterKind::default()
        };
        let kinds = [
            Kind::Emitter(emitter),
            Kind::Particle(ParticleKind { upright: false, brightness_spread: 0.3, ..smoke() }),
        ];
        let run = |key: u64| {
            let (mut particles, mut emitters) =
                ([Particle::default(); 64], [Emitter::default(); 4]);
            let mut effects = Effects::new(&mut particles, &mut emitters);
            for _ in 0..30 {
                effects.keep(&kinds, (0, key), [5.0, 5.0, 1.0]);
                effects.update(&kinds, 33.0, &flat);
            }
            let mut out = [Particle::default(); 64];
            let shown = effects.particles();
            out[..shown.len()].copy_from_slice(shown);
            (shown.len(), out)
        };
        let (first, again, other) = (run(9), run(9), run(10));
        assert_eq!(first, again, "one seed, one sequence");
        assert_ne!(first.1, other.1, "another seed, other numbers");
        // About a second at one emission per 90 to 110 ms, two particles each, a second's life.
        assert!((16..=24).contains(&first.0), "{} particles", first.0);
        assert!(first.1[..first.0].iter().all(|p| (p.position[0] - 5.0).abs() < 2.0));
    }

    /// Every kind that draws keeps its graphic's alpha reference, and particles of one blend are
    /// tested at the smallest of theirs, as the original's batch is: a note at a half beside
    /// smoke at none is tested at none, alone at a half; the other blend's do not count.
    #[test]
    fn a_batch_is_tested_at_its_smallest_reference() {
        let particle = |additive, above| {
            let shape = ParticleKind { additive, graphic: 4, ..ParticleKind::default() };
            let mut kind = Kind::Particle(shape);
            kind.set_alpha_above(above);
            assert_eq!(kind.graphic(), Some(4), "the graphic it draws");
            kind
        };
        let kinds = [particle(false, 127), particle(false, 0), particle(true, 90)];
        let of = |kind| Particle { kind, ..Particle::default() };
        assert_eq!(batch_reference(&kinds, &[of(0), of(2)], false), 127, "the note alone");
        assert_eq!(batch_reference(&kinds, &[of(0), of(1)], false), 0, "beside smoke");
        assert_eq!(batch_reference(&kinds, &[of(0), of(1), of(2)], true), 90, "the other blend");
        assert_eq!(batch_reference(&kinds, &[], true), 0, "an empty batch");
        let mut sprite = Kind::Sprite(SpriteKind::default());
        sprite.set_alpha_above(127);
        let Kind::Sprite(sprite) = sprite else { panic!("a sprite") };
        assert_eq!(sprite.as_particle().alpha_above, 127, "a sprite draws with its own");
        assert_eq!(Kind::None.graphic(), None, "nothing drawn");
    }

    /// A record's fields land where `Kind::read` looks for them.
    #[test]
    fn records_read_into_kinds() {
        let mut record = [0u8; RECORD_BYTES];
        let mut put = |offset: usize, bits: u32| {
            record[offset..offset + 4].copy_from_slice(&bits.to_le_bytes());
        };
        put(0x6c, 46);
        put(0x78, 0.5f32.to_bits());
        put(0x7c, 2.0f32.to_bits());
        put(0x8c, 20_000);
        put(0xb8, 0.05f32.to_bits());
        put(0xd4, 0.6f32.to_bits());
        put(0x74, 482);
        record[0xdc] = 1;
        let Kind::Particle(kind) = Kind::read(&record) else { panic!("a particle") };
        assert_eq!(
            (kind.radius_start, kind.radius, kind.lifetime_milliseconds),
            (0.5, 2.0, 20_000)
        );
        assert_eq!((kind.rise_speed, kind.drag, kind.graphic), (0.05, 0.6, 482));
        assert!(kind.additive && !kind.collides && !kind.upright);
        assert_eq!(Kind::read(&record[..100]), Kind::None, "too short");
    }

    /// A shockwave record (type 18, `EEE2DShockwave`) reads as a flat, turned, additive quad
    /// that grows by `1 − (1 − p)⁴` (its byte `+0xdc` clear) or shrinks by `(1 − p)⁴` (set); its
    /// progress runs by the frame over the lifetime and it ends past 1. A lightning (type 8)
    /// reads as a sprite raised by half its side, and a light glow (13) as a glow of `+0x7c`.
    #[test]
    fn shockwaves_lightning_and_glows_read_from_their_records() {
        let mut record = [0u8; RECORD_BYTES];
        let mut put = |offset: usize, bits: u32| {
            record[offset..offset + 4].copy_from_slice(&bits.to_le_bytes());
        };
        put(0x6c, 18);
        put(0x78, 0.05f32.to_bits());
        put(0x7c, 4.0f32.to_bits());
        put(0x8c, 1000);
        let Kind::Shockwave(wave) = Kind::read(&record) else { panic!("a shockwave") };
        assert!(wave.flat && wave.turned && wave.additive, "{wave:?}");
        assert_eq!(wave.ease, Ease::Outward);
        assert_eq!(wave.ease.share(0.5), 1.0 - 0.0625);
        assert_eq!(Ease::Inward.share(0.5), 0.0625);
        assert_eq!(Ease::Linear.share(0.25), 0.25);
        let mut moving = Particle { brightness: 1.0, ..Particle::default() };
        assert!(step_shockwave(&wave, &mut moving, 600.0), "alive at 0.6");
        assert!((moving.progress - 0.6).abs() < 1.0e-6);
        assert!(!step_shockwave(&wave, &mut moving, 600.0), "ended past 1");
        let mut inward = record;
        inward[0xdc] = 1;
        let Kind::Shockwave(shrinking) = Kind::read(&inward) else { panic!("a shockwave") };
        assert_eq!(shrinking.ease, Ease::Inward);
        let mut bolt = record;
        bolt[0x6c..0x70].copy_from_slice(&8u32.to_le_bytes());
        let Kind::Sprite(lightning) = Kind::read(&bolt) else { panic!("a lightning sprite") };
        assert_eq!((lightning.radius, lightning.lift), (4.0, 2.0));
        let mut glow = record;
        glow[0x6c..0x70].copy_from_slice(&13u32.to_le_bytes());
        assert_eq!(Kind::read(&glow), Kind::Glow { radius: 4.0, graphic: 0 });
    }

    /// A building at a tenth of its hit points under a threshold of a quarter burns at
    /// ⌈(1 − 0.4) · 4⌉ = 3 of its 4 points, two emitters each; healed, the fires go out.
    #[test]
    fn damaged_units_burn_by_their_share() {
        let emitter =
            EmitterKind { interval_milliseconds: 100, count: 1, ..EmitterKind::default() };
        let kinds = [
            Kind::Damaged { threshold: 0.25, first: Some(1), second: Some(2) },
            Kind::Emitter(emitter),
            Kind::Emitter(emitter),
        ];
        let (mut particles, mut emitters) = ([Particle::default(); 4], [Emitter::default(); 16]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let points = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]];
        effects.burn(&kinds, (0, 77), 0.1, &points);
        assert_eq!(effects.emitter_count(), 6);
        effects.update(&kinds, 10.0, &flat);
        effects.burn(&kinds, (0, 77), 0.1, &points);
        assert_eq!(effects.emitter_count(), 6, "kept, not doubled");
        effects.update(&kinds, 10.0, &flat);
        effects.burn(&kinds, (0, 77), 0.5, &points);
        effects.update(&kinds, 10.0, &flat);
        assert_eq!(effects.emitter_count(), 0, "above the threshold, out");
    }

    /// The world fog on particles: blended ones draw through it, additive ones with it off and
    /// their colour scaled by what it leaves (all inside 31, half at 33, none past 35), alpha
    /// kept.
    #[test]
    fn fog_dims_what_fire_adds() {
        let fog = render::raster::Fog { colour: 0xffb1_e3fa, start: 31.0, end: 35.0 };
        assert_eq!(fog_share(None, 100.0), 1.0, "no fog, no dimming");
        assert_eq!(fog_share(Some(fog), 10.0), 1.0);
        assert_eq!(fog_share(Some(fog), 33.0), 0.5);
        assert_eq!(fog_share(Some(fog), 40.0), 0.0);
        assert_eq!(dim(0xff80_4020, 0.5), 0xff40_2010);
        assert_eq!(dim(0xff80_4020, 0.0), 0xff00_0000);
        assert_eq!(particle_state(false, Some(fog)).fog, Some(fog), "smoke through the fog");
        assert_eq!(particle_state(true, Some(fog)).fog, None, "fire with the fog off");
    }

    /// A vehicle's damage smoke at a tenth of its hit points under a threshold of 0.3, puffing
    /// every 100 ms at none and 400 at the threshold: an interval of round(1/3 · 300 + 100) =
    /// 200 ms, so a puff on the frame that carries 200 ms and none before; healed above the
    /// threshold it carries time but puffs nothing; no longer kept, it goes.
    #[test]
    fn damaged_vehicles_smoke_faster_the_worse_they_are() {
        let kinds = [
            Kind::Smoke { threshold: 0.3, jitter: 0.2, intervals: [100, 400], child: Some(1) },
            Kind::Particle(smoke()),
        ];
        let (mut particles, mut emitters) = ([Particle::default(); 8], [Emitter::default(); 4]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        let at = [5.0, 5.0, 1.0];
        for _ in 0..3 {
            effects.smoke(&kinds, (0, 9), 0.1, &[at]);
            effects.update(&kinds, 50.0, &flat);
        }
        assert_eq!(effects.counts().particles, 0, "150 ms carried, under the 200");
        effects.smoke(&kinds, (0, 9), 0.1, &[at]);
        effects.update(&kinds, 50.0, &flat);
        assert_eq!(effects.counts().particles, 1, "a puff at 200 ms");
        let puff = effects.particles()[0];
        assert!(puff.position.iter().zip(at).all(|(p, a)| (p - a).abs() <= 0.1 + 1.0e-5), "near");
        for _ in 0..8 {
            effects.smoke(&kinds, (0, 9), 0.5, &[at]);
            effects.update(&kinds, 50.0, &flat);
        }
        assert_eq!(effects.counts().particles, 1, "healed: no more puffs");
        effects.update(&kinds, 50.0, &flat);
        assert_eq!(effects.emitter_count(), 0, "not kept, gone");
    }

    /// The wait between ripples falls from the one at rest to the one at top speed with the
    /// unit's share of it (00624d47): 900 ms still, 600 at half speed, 300 at full.
    #[test]
    fn ripples_come_sooner_at_speed() {
        let kind = ripple();
        assert_eq!([0.0, 0.5, 1.0].map(|share| kind.wait(share)), [900.0, 600.0, 300.0]);
    }

    fn ripple() -> super::RippleKind {
        super::RippleKind {
            shape: ParticleKind {
                radius_start: 0.05,
                radius: 1.5,
                lifetime_milliseconds: 1000,
                alpha: 1.0,
                brightness: 1.0,
                colour: [1.0; 3],
                upright: true,
                flat: true,
                ..ParticleKind::default()
            },
            delay_milliseconds: 300,
            still_milliseconds: 900,
        }
    }

    /// A ripple on water (`EEE2DWaterRipple` 004e12f1, 004e11c1): progress is the frame's
    /// milliseconds over its 1000, so it is opaque through half its life, then fades twice as
    /// fast (alpha 0.4 at 0.8), and ends once progress passes one; on land (a tile at or above
    /// zero) it ends at its first frame.
    #[test]
    fn ripples_hold_then_fade_and_die_on_dry_land() {
        let kinds = [Kind::Ripple(ripple())];
        let water = |_: f32, _: f32| Some((-0.5, [0.0, 0.0, 1.0]));
        let land = |_: f32, _: f32| Some((0.0, [0.0, 0.0, 1.0]));
        let (mut particles, mut emitters) = ([Particle::default(); 4], [Emitter::default(); 1]);
        let mut effects = Effects::new(&mut particles, &mut emitters);
        assert_eq!(effects.spawn(&kinds, at(0, [3.5, 4.5, -0.3], [0.0; 3])), 1);
        effects.update(&kinds, 400.0, &water);
        let p = effects.particles()[0];
        assert_eq!(p.position, [3.5, 4.5, 0.0], "raised to the water line");
        assert!((p.progress - 0.4).abs() < 1.0e-6, "{}", p.progress);
        assert_eq!(particle_colour(&ripple().shape, &p) >> 24, 255, "opaque before half");
        effects.update(&kinds, 400.0, &water);
        let p = effects.particles()[0];
        assert_eq!(particle_colour(&ripple().shape, &p) >> 24, 102, "0.4 at 0.8 of its life");
        effects.update(&kinds, 200.0, &water);
        assert_eq!(effects.particles().len(), 1, "alive at exactly its lifetime");
        effects.update(&kinds, 1.0, &water);
        assert!(effects.particles().is_empty(), "dead just past it");
        effects.spawn(&kinds, at(0, [3.5, 4.5, 0.0], [0.0; 3]));
        effects.update(&kinds, 10.0, &land);
        assert!(effects.particles().is_empty(), "a ripple on land ends");
        let off = |_: f32, _: f32| None;
        effects.spawn(&kinds, at(0, [3.5, 4.5, 0.0], [0.0; 3]));
        effects.update(&kinds, 10.0, &off);
        assert!(effects.particles().is_empty(), "and off the map");
    }

    /// A ripple's quad lies in the ground's plane at the ripple's height, whatever the camera,
    /// its side the size grown linearly from `radius_start` to `radius`.
    #[test]
    fn ripples_lie_flat_on_the_water() {
        let shape = ripple().shape;
        let ripple = Particle { position: [2.0, 3.0, -0.1], progress: 0.5, ..Particle::default() };
        let tilted = ([0.6, 0.0, 0.8], [0.0, 1.0, 0.0]);
        let corners = super::quad(&shape, &ripple, tilted, 1.0);
        assert!(corners.iter().all(|v| v.position[2] == -0.1), "one height");
        let side = corners[1].position[0] - corners[0].position[0];
        assert!((side - (0.05 + 1.45 * 0.5)).abs() < 1.0e-5, "{side}");
        assert_eq!(corners[0].uv, [0.0, 0.0], "top left first");
    }
}
