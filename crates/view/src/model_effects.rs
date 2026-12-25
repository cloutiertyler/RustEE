//! Effects drawn as models rather than as quads (`notes/rendering.md` 10.9): the water splash
//! (`effect_type` 27, `EEE3DWaterSplash`), the teleport (63, `EEE3DTeleport`) and the beams (64,
//! `EEE3DTracerBeam`). Each draws its record's graphic's model (`dbgraphics` `graphic_model`,
//! the graphic `+0x26c` that `LoadGraphicModels_004d29bc` loads) with the graphic's texture on
//! every material (`GEMaterial::SetTexture` / `GEModel::SetTexture` with the graphic `+0x1fc`).
//!
//! Splashes and teleports live in the particle pool ([`crate::effects::Effects`]) as particles
//! of a [`crate::effects::Kind::Model`] record; a beam joins two places the caller gives every
//! frame, so it is kept by the caller as a [`Beam`]. Presentation only, as every effect.

use crate::effects::{Kind, Particle, fog_share};
use crate::model::{Dress, Pose, Sun, draw_model_tree_dressed};
use crate::scene::Camera;
use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Blend, Depth, State, Texture, Vertex};
use rts_engine::scalar::{atan2, cos, sin, sqrt};

/// A beam's model is stretched along its length by the length times 1.15 (`DAT_00826c90`, read
/// by `EEE3DTracerBeam::Draw` 004f2e1e for each vertex's `y` and texture `v`).
pub const BEAM_STRETCH: f32 = 1.15;
/// A splash stays opaque until its eased progress reaches 0.9 (`DAT_00825530`) and then fades
/// ten times as fast (`DAT_00825ad0`) (`EEE3DWaterSplash::Draw` 004f7bdd).
pub const SPLASH_FADE_FROM: f32 = 0.9;
pub const SPLASH_FADE_RATE: f32 = 10.0;
/// A model scaled to nothing is scaled by this instead (`0x3727c5ac`, the draw's stand-in for 0).
const SCALE_LEAST: f32 = f32::from_bits(0x3727_c5ac);
/// A tracer's record `+0x8c` times this is its speed in tiles a millisecond (`DAT_00825f50`,
/// 0.00001, the tracers' constructor 004f35a8, which divides it by the line's length to step
/// its progress, `EEE3DTracers::Update` 004f3d0a).
pub(crate) const TRACER_SPEED_PER_UNIT: f32 = f32::from_bits(0x3727_c5ac);
/// The frame's seconds as milliseconds (`DAT_008265c4`).
const MILLISECONDS_PER_SECOND: f32 = 1000.0;

const _: () = assert!(SPLASH_FADE_FROM < 1.0 && SPLASH_FADE_RATE * (1.0 - SPLASH_FADE_FROM) > 0.99);
const _: () = assert!(BEAM_STRETCH > 1.0 && SCALE_LEAST > 0.0);

/// A model effect's record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelKind {
    /// The `dbgraphics` position whose model and texture it draws, or −1.
    pub graphic: i32,
    /// The record's `+0x78` and `+0x7c` (`EEGraphicEffect` `+0x1c` and `+0x18`).
    pub radius_start: f32,
    pub radius: f32,
    /// The record's `+0x8c` (`EEGraphicEffect +0x74`).
    pub lifetime_milliseconds: u32,
    /// The height of the graphic's model, which a teleport stands below or above its unit by
    /// (times its radius); filled in by a caller that has the models, 1 until then.
    pub height: f32,
    /// Its graphic's alpha reference ([`crate::effects::Kind::set_alpha_above`]).
    pub alpha_above: u8,
    pub look: Look,
}

/// What a model effect does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// The water splash (`EEE3DWaterSplash`): grows and flattens over its life.
    Splash,
    /// The teleport (`EEE3DTeleport`): rises out of the ground (`down` clear, the "out") or sinks
    /// into it (`down` set, the "in", the record's byte `+0xdc`) at `speed` tiles a second (the
    /// record's `+0xb0`), and makes its two children at its unit as it starts, moving up or down at
    /// `child_speed` (`+0xac`).
    Teleport { speed: f32, down: bool, children: [Option<u16>; 2], child_speed: f32 },
    /// A beam (`EEE3DTracerBeam`) between two places.
    Beam(BeamLook),
    /// A tracer (`EEE3DTracers`, types 33 and 38: the tracers, the lasers, the towers' shots): its
    /// model flies once along a shot's line, from the weapon to the target's aim point, at
    /// `speed` tiles a millisecond (the record's `+0x8c` times 0.00001, `DAT_00825f50`), facing
    /// along it, and ends at the far end ([`tracer_matrix`]). The record's byte `+0xdc` would
    /// draw it in its player's colour rather than its texture; no record of the user's sets it
    /// **[gap: not ported]**.
    ///
    /// The shells (`EEE3DShells`, type 38) fly alike but draw blended by alpha and lit as the
    /// units are (`blended`, `DrawPass5` 004ef0d6), fading by their opacity.
    Tracer { speed: f32, blended: bool },
    /// A debris piece (`EEE3DParticle`, type 57: the burning debris, the buildings' rubble, the
    /// artillery's): its graphic's model moved as a particle is (the record read as one), turned
    /// once at random, growing from `radius_start` to `radius` ([`draw_debris`]).
    Debris(crate::effects::ParticleKind),
    /// A swarm crossing a line (`EEE3DLinearProjectile`, type 37: the famine's flies): its model
    /// at its line's point, its `orbital` parts turning, blended, fading over the last fifth
    /// (`DrawPass5` 004e95b8). Each takes its lifetime times a random 7/8 to 9/8
    /// (`FUN_004e921c`).
    Swarm,
    /// The additive pass (`EEE3DAdditivePass`, type 39): its unit's own model drawn again over
    /// itself, one and one, with the record's graphic's texture ([`draw_passes`]).
    Additive,
    /// A 3D icon (`EEE3DIcon`, type 2): the rally flags and waypoints of a selection's goals,
    /// kept by the caller ([`crate::goal_marks`]).
    Icon(IconLook),
    /// An effect standing on a unit (types 35, 36, 66 and 69: the disease, the hurricane, the
    /// virus, the shield), kept by the caller ([`crate::unit_effects`]).
    OnUnit(crate::unit_effects::UnitLook),
    /// The nuclear explosion (`EEE3DNuclearExplosion`, type 40), drawn by [`crate::blasts::draw`].
    Nuclear(crate::blasts::NuclearLook),
    /// The blast wave (`EEE3DBlastWave`, type 24), growing, or shrinking when the record's byte
    /// `+0xdc` is set ([`crate::blasts`]).
    Blast { inward: bool },
}

/// A 3D icon's record (`EEE3DIcon`, type 2; `EEGraphicEffect` `004d11b5` copies the record).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IconLook {
    /// Drawn solid (the record's byte `+0xdc`, the effect's `+0x84`) rather than glowing.
    pub solid: bool,
    /// The scale's step a frame between the two radii (`+0xc4`, the effect's `+0x3c`).
    pub step: f32,
    /// Its opacity (`+0xc8`, the effect's `+0x40`).
    pub opacity: f32,
    /// What its place is moved by (`+0xac`, `+0xb0`, `+0xb4`; the effect's `+0x24..+0x2c`).
    pub offset: [f32; 3],
    /// Its graphic's animation 13: the start frame, the count, the milliseconds a frame
    /// (graphic `+0x384`, `+0x49c`, `+0x3f4`); filled in by a caller that has the graphics,
    /// none until then.
    pub first_frame: u32,
    pub frames: u32,
    pub frame_milliseconds: u32,
}

/// Where a beam leaves its unit, by the record's word `+0x90` (`FUN_004f295f`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BeamStart {
    /// 0: the weapon mount its next shot leaves from; the aim point of a unit without one.
    #[default]
    Mount,
    /// 1: the first impact tag of its animation; its own origin without one.
    Impact,
    /// Any other: its aim point.
    Aim,
}

impl BeamStart {
    /// The start the record's word names.
    fn read(word: i32) -> BeamStart {
        match word {
            0 => BeamStart::Mount,
            1 => BeamStart::Impact,
            _ => BeamStart::Aim,
        }
    }
}

/// A beam record's look (`EEE3DTracerBeam::Initialize` 004f2de8, `Update` 004f347d).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeamLook {
    /// The place on its unit it leaves from.
    pub start: BeamStart,
    /// How fast its texture runs along it: `+0xac` per millisecond over its length.
    pub scroll_rate: f32,
    /// Its width's growth a millisecond (`+0xb0`), from `widths[1]` to past it, then back to
    /// `widths[0]` (`+0xb4`, `+0xb8`).
    pub width_rate: f32,
    pub widths: [f32; 2],
    /// It ends after its lifetime only when the record's byte `+0xdc` is clear.
    pub lasting: bool,
    /// Blended one and one, lit by the fog's share, when the record's byte `+0xdd` is set; else
    /// blended by its alpha.
    pub additive: bool,
}

/// The largest magnitude a record's real keeps: far past any speed, size or rate it holds.
const REAL_LIMIT: f32 = 1.0e12;

fn real(record: &[u8], offset: usize) -> f32 {
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("four bytes");
    let value = f32::from_le_bytes(bytes);
    assert!(offset >= 0x68, "numbers follow the name");
    // A number the frame arithmetic would overflow (a damaged record) is held to 0, as one that
    // is not a number is.
    if value.is_finite() && value.abs() <= REAL_LIMIT { value } else { 0.0 }
}

fn integer(record: &[u8], offset: usize) -> i32 {
    let bytes: [u8; 4] = record[offset..offset + 4].try_into().expect("four bytes");
    assert!(offset % 4 == 0, "aligned words");
    i32::from_le_bytes(bytes)
}

fn child(record: &[u8], offset: usize) -> Option<u16> {
    let found = u16::try_from(integer(record, offset)).ok().filter(|v| *v > 0);
    assert!((0x9c..=0xa4).contains(&offset), "the child slots");
    found
}

impl ModelKind {
    /// The model effect a `dbgfxeffects` record makes (types 2, 24, 27, 33, 35, 36, 38, 39, 40,
    /// 47, 57, 63, 64, 66 and 69); `None` for others.
    pub fn read(record: &[u8]) -> Option<ModelKind> {
        assert!(record.len() >= crate::effects::RECORD_BYTES, "a whole record");
        let look = match integer(record, 0x6c) {
            27 => Look::Splash,
            63 => Look::Teleport {
                speed: real(record, 0xb0),
                down: record[0xdc] != 0,
                children: [child(record, 0x9c), child(record, 0xa0)],
                child_speed: real(record, 0xac),
            },
            64 => Look::Beam(BeamLook {
                start: BeamStart::read(integer(record, 0x90)),
                scroll_rate: real(record, 0xac),
                width_rate: real(record, 0xb0),
                widths: [real(record, 0xb4), real(record, 0xb8)],
                lasting: record[0xdc] == 0,
                additive: record[0xdd] != 0,
            }),
            37 => Look::Swarm,
            39 => Look::Additive,
            40 => Look::Nuclear(crate::blasts::NuclearLook {
                smoke_milliseconds: real(record, 0xac),
                scroll_milliseconds: real(record, 0xb0),
            }),
            24 => Look::Blast { inward: record[0xdc] != 0 },
            2 => Look::Icon(IconLook {
                solid: record[0xdc] != 0,
                step: real(record, 0xc4),
                opacity: real(record, 0xc8),
                offset: [real(record, 0xac), real(record, 0xb0), real(record, 0xb4)],
                ..IconLook::default()
            }),
            57 => Look::Debris(crate::effects::particle_kind(record)),
            sort @ (35 | 36 | 47 | 66 | 69) => {
                use crate::unit_effects::{Sort, UnitLook};
                let sort = match sort {
                    35 => Sort::Disease,
                    36 => Sort::Hurricane,
                    47 => Sort::Pulse,
                    66 => Sort::Virus,
                    _ => Sort::Shield,
                };
                let reals = [0xac, 0xb0, 0xb4, 0xb8, 0xbc, 0xc0].map(|at| real(record, at));
                let timing = [integer(record, 0x90), integer(record, 0x94)];
                Look::OnUnit(UnitLook::read(sort, reals, child(record, 0x9c), timing))
            }
            #[allow(clippy::cast_precision_loss, reason = "fild of the record's word")]
            sort @ (33 | 38) => Look::Tracer {
                blended: sort == 38,
                speed: u32::from_le_bytes(record[0x8c..0x90].try_into().expect("four")) as f32
                    * TRACER_SPEED_PER_UNIT,
            },
            _ => return None,
        };
        let kind = ModelKind {
            graphic: integer(record, 0x74),
            radius_start: real(record, 0x78),
            radius: real(record, 0x7c),
            lifetime_milliseconds: u32::try_from(integer(record, 0x8c)).unwrap_or(0),
            height: 1.0,
            alpha_above: 0,
            look,
        };
        assert!(kind.radius.is_finite() && kind.radius_start.is_finite(), "sizes are numbers");
        assert!(kind.lifetime_milliseconds <= i32::MAX.unsigned_abs(), "from an i32");
        Some(kind)
    }
}

/// A new splash or teleport of record `record` at `at` (`EEE3DWaterSplash` 004f7aa0 keeps the
/// point it is made at; `EEE3DTeleport` 004f1e10 stands at its unit, below it by its height for
/// the "out" and at it for the "in"). Returns the particle and where its children start.
pub fn begin(record: u16, kind: &ModelKind, at: [f32; 3]) -> (Particle, [f32; 3]) {
    let [x, y, z] = at;
    let rise = kind.radius * kind.height;
    let (place, children) = match kind.look {
        Look::Teleport { down: false, .. } => ([x, y, z - rise], at),
        Look::Teleport { down: true, .. } => (at, [x, y, z + rise]),
        Look::Splash
        | Look::Swarm
        | Look::Beam(_)
        | Look::Additive
        | Look::Tracer { .. }
        | Look::Debris(_)
        | Look::Icon(_)
        | Look::Nuclear(_)
        | Look::Blast { .. }
        | Look::OnUnit(_) => (at, at),
    };
    let particle =
        Particle { kind: record, position: place, brightness: 1.0, ..Particle::default() };
    assert!(place.iter().chain(&children).all(|v| v.is_finite()), "placed somewhere");
    assert_eq!(particle.progress, 0.0, "a new effect");
    (particle, children)
}

/// One frame of a splash or teleport, `elapsed` milliseconds: returns whether it lives.
///
/// - The splash (`EEE3DWaterSplash::Update` 004f7db8): its progress grows by the frame's
///   milliseconds over its lifetime and it ends once past 1.
/// - The teleport (`EEE3DTeleport::Update` 004f227e): its age grows by the frame's milliseconds
///   and it ends once past its lifetime; while it lives it rises (or, the "in", sinks) by its
///   speed times the frame's seconds.
pub fn step(kind: &ModelKind, effect: &mut Particle, elapsed: f32) -> bool {
    assert!(elapsed >= 0.0, "time runs forward");
    #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
    let lifetime = kind.lifetime_milliseconds as f32;
    let alive = match kind.look {
        Look::Splash | Look::Blast { .. } => {
            effect.progress += elapsed / lifetime.max(1.0);
            effect.progress <= 1.0
        }
        Look::Swarm => {
            effect.age_milliseconds += elapsed;
            effect.progress += elapsed / (lifetime * effect.tilt[0]).max(1.0);
            effect.progress <= 1.0
        }
        Look::Teleport { speed, down, .. } => {
            effect.age_milliseconds += elapsed;
            let alive = effect.age_milliseconds <= lifetime;
            if alive {
                let seconds = elapsed / MILLISECONDS_PER_SECOND;
                effect.position[2] += if down { -speed * seconds } else { speed * seconds };
                effect.progress = (effect.age_milliseconds / lifetime.max(1.0)).clamp(0.0, 1.0);
            }
            alive
        }
        Look::Tracer { speed, .. } => {
            let length = distance([0.0; 3], effect.velocity);
            let rate = if length > 0.0 { speed / length } else { f32::INFINITY };
            effect.progress += elapsed * rate;
            effect.progress <= 1.0
        }
        Look::Nuclear(look) => crate::blasts::step_nuclear(kind, &look, effect, elapsed),
        // A debris piece moves in `crate::effects`' particle step, which has the ground.
        Look::Beam(_) | Look::Additive | Look::Debris(_) | Look::Icon(_) | Look::OnUnit(_) => false,
    };
    assert!(effect.position.iter().all(|v| v.is_finite()), "a place");
    assert!(effect.progress >= 0.0, "progress never runs back");
    alive
}

/// A splash's look at progress `p` (`EEE3DWaterSplash::Draw` 004f7bdd): the eased progress
/// `e = 1 − (1 − p)²`, the model's scale `lerp(radius_start, radius, e)` (the least scale for
/// none), its height squashed to `1 − p²` of it, and its opacity: whole below `e` 0.9, then
/// `(1 − e) · 10`.
pub fn splash_look(kind: &ModelKind, p: f32) -> (f32, f32, f32) {
    let squash = 1.0 - p * p;
    let rest = 1.0 - p;
    let eased = 1.0 - rest * rest;
    let scale = kind.radius_start + (kind.radius - kind.radius_start) * eased;
    let scale = if scale == 0.0 { SCALE_LEAST } else { scale };
    let opacity = if eased >= SPLASH_FADE_FROM { (1.0 - eased) * SPLASH_FADE_RATE } else { 1.0 };
    assert!((0.0..=1.0).contains(&eased) || !(0.0..=1.0).contains(&p), "eased within its life");
    assert!(scale != 0.0, "never scaled to nothing");
    (scale, squash, opacity)
}

/// A kept beam: its record, its two ends this frame, and its running state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Beam {
    pub kind: u16,
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Where its texture has run to along it, 0 to 1 (`+0x88`).
    pub scroll: f32,
    /// Its width (`+0xa0`), from the record's upper width at its start.
    pub width: f32,
    /// Its progress over its lifetime (`+0x90`), for a beam that ends.
    pub progress: f32,
}

impl Beam {
    /// A new beam of `kind` (`EEE3DTracerBeam::Initialize` 004f2de8: its width starts at the
    /// record's upper width).
    pub fn new(record: u16, look: &BeamLook) -> Beam {
        let beam = Beam { kind: record, width: look.widths[1], ..Beam::default() };
        assert_eq!(beam.scroll, 0.0, "the texture starts unmoved");
        assert!(beam.width.is_finite(), "a width");
        beam
    }

    /// One frame of `elapsed` milliseconds (`EEE3DTracerBeam::Update` 004f347d): the texture
    /// runs by `elapsed · scroll_rate / length`, wrapped into 0..1 (once each way); the width
    /// grows by `elapsed · width_rate`, back to the lower width once past the upper; a beam
    /// that ends gains `elapsed / lifetime` of progress and ends past 1. Returns whether it lives.
    pub fn step(&mut self, kind: &ModelKind, look: &BeamLook, elapsed: f32) -> bool {
        let length = distance(self.from, self.to);
        let mut scroll = if length > 0.0 {
            elapsed * look.scroll_rate / length + self.scroll
        } else {
            self.scroll
        };
        if scroll > 1.0 {
            scroll -= 1.0;
        }
        if scroll < 0.0 {
            scroll += 1.0;
        }
        self.scroll = scroll;
        let width = elapsed * look.width_rate + self.width;
        self.width = if width > look.widths[1] { look.widths[0] } else { width };
        #[allow(clippy::cast_precision_loss, reason = "lifetimes in milliseconds")]
        let lifetime = kind.lifetime_milliseconds.max(1) as f32;
        let mut alive = true;
        if look.lasting {
            self.progress += elapsed / lifetime;
            alive = self.progress <= 1.0;
        }
        assert!(self.scroll.is_finite() && self.width.is_finite(), "a running beam");
        assert!(alive || look.lasting, "only a lasting beam ends");
        alive
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d: [f32; 3] = core::array::from_fn(|i| b[i] - a[i]);
    let length = sqrt(d[0] * d[0] + d[1] * d[1] + d[2] * d[2]);
    assert!(length >= 0.0 || length.is_nan(), "a length");
    length
}

/// Where a beam's model stands (`FUN_004f295f`): at the middle of its two ends, turned so that
/// its `y` axis runs from the first to the second (`SetOrientationYPR(atan2(−dx, dy), acos(−dz) −
/// π/2, 0)` of the unit direction, the pitch here as `atan2(dz, √(dx² + dy²))`, the same angle),
/// scaled by its radius (`SetScale`) and stretched along `y` by its length times
/// [`BEAM_STRETCH`]. Returns the matrix and the length.
pub fn beam_matrix(beam: &Beam, radius: f32) -> (Matrix, f32) {
    let d: [f32; 3] = core::array::from_fn(|i| beam.to[i] - beam.from[i]);
    let length = distance(beam.from, beam.to);
    let middle: [f32; 3] = core::array::from_fn(|i| beam.from[i] + d[i] * 0.5);
    let rotation = line_rotation(d);
    let scales = [radius, radius * length * BEAM_STRETCH, radius];
    let mut m = Matrix::translation(middle[0], middle[1], middle[2]);
    for row in 0..3 {
        for column in 0..3 {
            m.0[row * 4 + column] = rotation[row * 3 + column] * scales[column];
        }
    }
    assert!(m.0.iter().all(|v| v.is_finite()), "a finite placement");
    assert!(length >= 0.0, "a length");
    (m, length)
}

/// Where a tracer's model stands (`EEE3DTracers::Update` 004f3d0a, the constructor 004f35a8):
/// at its line's point at its progress (`GE3DLine::GetPointAt`: the start, kept as the
/// effect's position, plus the line, kept as its velocity, times the progress **[likely]**),
/// turned once at its start as a beam is (`SetOrientationYPR(atan2(−dx, dy), acos(−dz) − π/2,
/// 0)` of the unit line), scaled by its radius. Returns the matrix and the point.
pub fn tracer_matrix(effect: &Particle, radius: f32) -> (Matrix, [f32; 3]) {
    let line = effect.velocity;
    let point: [f32; 3] = core::array::from_fn(|i| effect.position[i] + line[i] * effect.progress);
    let rotation = line_rotation(line);
    let mut m = Matrix::translation(point[0], point[1], point[2]);
    for row in 0..3 {
        for column in 0..3 {
            m.0[row * 4 + column] = rotation[row * 3 + column] * radius;
        }
    }
    assert!(m.0.iter().all(|v| v.is_finite()), "a finite placement");
    assert!(point.iter().all(|v| v.is_finite()), "a point on its line");
    (m, point)
}

/// The turn that makes a model's `y` axis run along `d` (`SetOrientationYPR(yaw, pitch, 0)`, the
/// turn about the vertical after the pitch about x), row by row; none for no length.
fn line_rotation(d: [f32; 3]) -> [f32; 9] {
    let length = distance([0.0; 3], d);
    let (yaw, pitch) = if length > 0.0 {
        let u = d.map(|v| v / length);
        (atan2(-u[0], u[1]), atan2(u[2], sqrt(u[0] * u[0] + u[1] * u[1])))
    } else {
        (0.0, 0.0)
    };
    let (sy, cy, sp, cp) = (sin(yaw), cos(yaw), sin(pitch), cos(pitch));
    let rotation = [cy, -sy * cp, sy * sp, sy, cy * cp, -cy * sp, 0.0, sp, cp];
    assert!(rotation.iter().all(|v| v.is_finite()), "a turn");
    assert!(length >= 0.0 || length.is_nan(), "a length");
    rotation
}

/// Records one debris piece (`EEE3DParticle::Draw` 004eb951): its graphic's model at its place,
/// turned by its yaw, pitch and roll (`SetOrientationYPR`, the roll about the model's own `y`
/// after the pitch **[likely]**), scaled by `lerp(radius_start, radius, p)`, its materials in the
/// record's colour (`+0xbc` to `+0xc4`; the original colours the first material and sets it
/// back to white after **[port: every material]**), with the graphic's texture, depth tested
/// only (2), fog off. A blended record (byte `+0xdc` clear): blend (4, 5), the units' light
/// (`SetLightingPresetUnits_00504ba4`) with its ambient the piece's brightness, at opacity
/// `(1 − p)` of the record's `+0xac`. An additive one: one and one, lit white with its ambient
/// `(1 − p) ·` brightness `·` the fog's share at its place, at opacity `+0xac`. Returns the
/// triangles recorded.
fn draw_debris<'t>(
    piece: &Particle,
    (model, texture, shape): (&Model<'_>, Option<Texture<'t>>, &crate::effects::ParticleKind),
    (transform, (sun, fog)): (&render::raster::Transform, (&Sun, Option<render::raster::Fog>)),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let p = piece.progress;
    let size = shape.radius_start + (shape.radius - shape.radius_start) * p;
    let world = turned_matrix(piece.position, [piece.roll, piece.tilt[0], piece.tilt[1]], size);
    let (light, opacity) = if shape.additive {
        let share = fog_share(fog, transform.world_view.apply(piece.position)[2]);
        (white(sun, (1.0 - p) * piece.brightness * share), shape.alpha)
    } else {
        (Sun { ambient: [piece.brightness; 3], ..*sun }, (1.0 - p) * shape.alpha)
    };
    let (additive, colour) = (shape.additive, shape.colour);
    let above = Some(shape.alpha_above);
    let dress =
        move |state: State| State { alpha_above: above, ..debris_state(state, additive, colour) };
    let skin = |_: &Model<'_>, _: u32| texture;
    let written = draw_model_tree_dressed(
        model,
        (&world, Pose::still(0)),
        transform,
        (&skin, [1.0; 3], opacity),
        (&light, (&dress, &|_| {})),
        list,
        indices,
    );
    assert!((0.0..=1.0).contains(&p), "progress within its life");
    assert!(size.is_finite(), "a size");
    written
}

/// A debris piece's state: depth tested only, fog off, one and one or blended by alpha, its
/// materials in the record's colour at the opacity the draw gave them.
fn debris_state(state: State, additive: bool, colour: [f32; 3]) -> State {
    let lighting = state.lighting.map(|mut lighting| {
        let [r, g, b] = colour;
        lighting.material = [r, g, b, lighting.material[3]];
        lighting
    });
    let blend = if additive { Blend::Additive } else { Blend::Alpha };
    let made = State { depth: Depth::Test, blend, fog: None, lighting, ..state };
    assert!(made.fog.is_none(), "drawn without fog");
    assert_eq!(made.depth, Depth::Test, "never written");
    made
}

/// A model's placement at `at`, turned by `SetOrientationYPR(yaw, pitch, roll)` and scaled by
/// `scale`: the turn about the vertical after the pitch about `x`, after the roll about `y`.
fn turned_matrix(at: [f32; 3], [yaw, pitch, roll]: [f32; 3], scale: f32) -> Matrix {
    let (sy, cy, sp, cp, sr, cr) =
        (sin(yaw), cos(yaw), sin(pitch), cos(pitch), sin(roll), cos(roll));
    let m = [cy, -sy * cp, sy * sp, sy, cy * cp, -cy * sp, 0.0, sp, cp];
    let mut placed = Matrix::translation(at[0], at[1], at[2]);
    for row in 0..3 {
        let (a, b, c) = (m[row * 3], m[row * 3 + 1], m[row * 3 + 2]);
        let turned = [cr * a - sr * c, b, sr * a + cr * c];
        for (column, value) in turned.iter().enumerate() {
            placed.0[row * 4 + column] = value * scale;
        }
    }
    assert!(placed.0.iter().all(|v| v.is_finite()), "a finite placement");
    assert!(scale.is_finite(), "a scale");
    placed
}

/// A model, and the texture every material of it takes, for a record.
pub type Shape<'m, 't> = (Model<'m>, Option<Texture<'t>>);

/// Records every splash and teleport in `particles` and every beam in `beams` that `pass` draws
/// (every one without a pass; the beams are the water's) from `camera` into `list`, each its record's model through `models`. `sun` is the units' light (a splash
/// is lit as the units are, `SetLightingPresetUnits_00504ba4`); teleports and beams are lit white
/// (`SetLightingPresetWhite`), their ambient the fog's share at their depth
/// (`SetEffectAmbientColor_0050fb71`). `indices` is scratch of at least
/// [`crate::model::MODEL_INDICES_MAX`]. Returns the triangles recorded.
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub fn draw<'m, 't>(
    (particles, beams, pass): (&[Particle], &[Beam], Option<crate::effects::Pass>),
    kinds: &[Kind],
    models: &dyn Fn(u16) -> Option<Shape<'m, 't>>,
    camera: &Camera,
    sun: &Sun,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= crate::model::MODEL_INDICES_MAX, "room for a model's triangles");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let mut written = 0u32;
    for effect in particles {
        let drawn = |k: &Kind| pass.is_none_or(|p| crate::effects::Pass::of(k) == p);
        let found = kinds.get(usize::from(effect.kind)).copied().filter(drawn);
        let Some(Kind::Model(kind)) = found else { continue };
        let Some((model, texture)) = models(effect.kind) else { continue };
        if let Look::Debris(shape) = kind.look {
            let lit = (sun, fog);
            let shape = crate::effects::ParticleKind { alpha_above: kind.alpha_above, ..shape };
            let shape = (&model, texture, &shape);
            written += draw_debris(effect, shape, (&transform, lit), list, indices);
            continue;
        }
        let depth = transform.world_view.apply(effect.position)[2];
        let (world, opacity, light, dress): (Matrix, f32, Sun, fn(State) -> State) = match kind.look
        {
            Look::Splash => {
                let (scale, squash, opacity) = splash_look(&kind, effect.progress);
                let mut m = standing(effect.position, scale);
                m.0[10] *= squash;
                (m, opacity, *sun, splash_state)
            }
            Look::Teleport { .. } => {
                let m = standing(effect.position, kind.radius);
                (m, 1.0, white(sun, fog_share(fog, depth)), teleport_state)
            }
            Look::Tracer { blended: true, .. } => {
                let (m, _) = tracer_matrix(effect, kind.radius);
                let left = faded(effect.progress);
                (m, left, *sun, splash_state)
            }
            Look::Tracer { .. } => {
                let (m, point) = tracer_matrix(effect, kind.radius);
                let share = fog_share(fog, transform.world_view.apply(point)[2]);
                // Whole to half its way, then fading twice as fast (004f3a86).
                let light = faded(effect.progress) * share;
                (m, 1.0, white(sun, light), beam_glow)
            }
            Look::Blast { inward } => {
                let share = fog_share(fog, depth);
                let (m, light) = crate::blasts::wave((effect, kind.radius, inward), (sun, share));
                (m, 1.0, light, crate::blasts::wave_state)
            }
            Look::Swarm => {
                let place = (effect, kind.radius, kind.alpha_above);
                written += draw_swarm(place, (&model, texture), (&transform, sun), list, indices);
                continue;
            }
            Look::Beam(_)
            | Look::Additive
            | Look::Debris(_)
            | Look::Icon(_)
            | Look::Nuclear(_)
            | Look::OnUnit(_) => continue,
        };
        let skin = |_: &Model<'_>, _: u32| texture;
        let above = Some(kind.alpha_above);
        let dress = move |state: State| dress(State { alpha_above: above, ..state });
        let plain: Dress<'_> = (&dress, &|_| {});
        written += draw_model_tree_dressed(
            &model,
            (&world, Pose::still(0)),
            &transform,
            (&skin, [1.0; 3], opacity),
            (&light, plain),
            list,
            indices,
        );
    }
    for beam in beams {
        let Some(Kind::Model(kind)) = kinds.get(usize::from(beam.kind)).copied() else {
            continue;
        };
        let (Look::Beam(look), Some((model, texture))) = (kind.look, models(beam.kind)) else {
            continue;
        };
        let (world, length) = beam_matrix(beam, kind.radius);
        let depth = transform.world_view.apply(beam.from)[2];
        let light = white(sun, fog_share(fog, depth));
        let along = length * BEAM_STRETCH;
        // Each vertex's texture `v` runs along the beam, its `u` by the beam's width and on by
        // its scroll (004f2e1e: the coordinates read, scaled and written back, then offset).
        let remap = |vertices: &mut [Vertex]| {
            for vertex in vertices {
                let [u, v] = vertex.uv;
                vertex.uv = [u * beam.width + beam.scroll, v * along];
            }
        };
        let state: fn(State) -> State = if look.additive { beam_glow } else { beam_blend };
        let above = Some(kind.alpha_above);
        let state = move |drawn: State| state(State { alpha_above: above, ..drawn });
        let skin = |_: &Model<'_>, _: u32| texture;
        written += draw_model_tree_dressed(
            &model,
            (&world, Pose::still(0)),
            &transform,
            (&skin, [1.0; 3], 1.0),
            (&light, (&state, &remap)),
            list,
            indices,
        );
    }
    assert!(particles.len() <= crate::effects::PARTICLES_MAX, "within the pool");
    written
}

/// Whole to half the life `p`, then fading twice as fast: what is left, taken twice.
fn faded(p: f32) -> f32 {
    let left = if p < 0.5 { 1.0 } else { (1.0 - p) + (1.0 - p) };
    assert!(p >= 0.0, "a life");
    assert!(left <= 1.0, "a share");
    left.max(0.0)
}

/// A model standing unturned at `at`, scaled by `scale`.
fn standing(at: [f32; 3], scale: f32) -> Matrix {
    let mut world = Matrix::translation(at[0], at[1], at[2]);
    (world.0[0], world.0[5], world.0[10]) = (scale, scale, scale);
    assert!(scale.is_finite(), "a size");
    assert!(world.0.iter().all(|v| v.is_finite()), "a finite placement");
    world
}

/// The last steps of an age that could wrap a part's angle often are taken in this many parts.
const SWARM_STEPS: u16 = 16;

/// Draws a swarm: its model at its line's point, its orbital parts turned by its age and its
/// own phase (the original starts each part at a random angle; the port starts them together at
/// a random phase **[port]**), lit by the units' ambient alone
/// (`SetLightingPresetFixedAmbient_005048bf`), blended, whole to 0.8 of its way and then
/// `(1 − p) · 5` (`_DAT_00825acc`).
fn draw_swarm<'t>(
    (effect, radius, above): (&Particle, f32, u8),
    (model, texture): (&Model<'_>, Option<Texture<'t>>),
    (transform, sun): (&render::raster::Transform, &Sun),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let at: [f32; 3] =
        core::array::from_fn(|i| effect.position[i] + effect.velocity[i] * effect.progress);
    let world = standing(at, radius);
    let mut spinners = crate::orbitals::Spinners::of(model);
    let seconds = effect.age_milliseconds / MILLISECONDS_PER_SECOND + effect.tilt[1];
    for _ in 0..SWARM_STEPS {
        spinners.step(seconds / f32::from(SWARM_STEPS));
    }
    let spin = |node: &Model<'_>| spinners.angle_of(model, node).map(crate::model::Own::Yaw);
    let p = effect.progress;
    let opacity = if p < 0.8 { 1.0 } else { ((1.0 - p) * 5.0).clamp(0.0, 1.0) };
    let light = Sun { direct: [0.0; 3], ..*sun };
    let state = move |drawn: State| splash_state(State { alpha_above: Some(above), ..drawn });
    assert!(seconds >= 0.0, "an age");
    assert!(at.iter().all(|v| v.is_finite()), "a point on its line");
    crate::unit_effects::draw_tree(
        model,
        (&world, Pose::still(0), texture, opacity),
        transform,
        (&light, (&state, &|_| {})),
        &spin,
        list,
        indices,
    )
}

/// The passes drawn at most in one frame, one a shot in flight.
pub const PASSES_MAX: usize = 1024;

/// An additive pass (`EEE3DAdditivePass`, effect type 39) over a unit: its record `kind`, the
/// unit's model (`model`, an index into the caller's models), the unit's world matrix and its
/// animation frame, which the pass copies from the unit every frame (`PrepareDraw` 004e1c9e:
/// the frame `+0x178`, the animation `+0x260`; `Update` 004e1fd3: the transformation `+0x130`
/// and the scale; it ends with the unit's hit points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub kind: u16,
    pub model: u16,
    pub world: Matrix,
    pub frame: u32,
}

/// Records each pass of `passes` from `camera` into `list` (`EEE3DAdditivePass::DrawPass5`
/// 004e1db9): the unit's model again at its place and frame, every material textured with the
/// record's graphic's texture (`texture`, `PTR_0082374c` with the graphic's `+0x1fc`), depth
/// tested only (2), blended one and one, fog off, lit white with the fog's share at its place
/// as its ambient (`SetLightingPresetWhite`, `SetEffectAmbientColor_0050fb71`). `models` are the
/// units' models; `indices` is scratch of at least [`crate::model::MODEL_INDICES_MAX`]. Returns
/// the triangles recorded.
pub fn draw_passes<'m, 't>(
    passes: &[Pass],
    (models, texture): (&[Model<'m>], &dyn Fn(u16) -> Option<Texture<'t>>),
    (camera, sun): (&Camera, &Sun),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= crate::model::MODEL_INDICES_MAX, "room for a model's triangles");
    assert!(passes.len() <= PASSES_MAX, "a bounded number of passes");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let fog = camera.fog();
    let mut written = 0u32;
    for pass in passes {
        let Some(model) = models.get(usize::from(pass.model)).filter(|m| m.frames > 0) else {
            continue;
        };
        let frame = pass.frame.min(model.frames - 1);
        let place = [pass.world.0[3], pass.world.0[7], pass.world.0[11]];
        let depth = transform.world_view.apply(place)[2];
        let light = white(sun, fog_share(fog, depth));
        let picture = texture(pass.kind);
        let skin = |_: &Model<'_>, _: u32| picture;
        let state: fn(State) -> State = beam_glow;
        let plain: Dress<'_> = (&state, &|_| {});
        written += draw_model_tree_dressed(
            model,
            (&pass.world, Pose::still(frame)),
            &transform,
            (&skin, [1.0; 3], 1.0),
            (&light, plain),
            list,
            indices,
        );
    }
    assert!(written < u32::MAX, "a count of triangles");
    written
}

/// The light `SetLightingPresetWhite` (0050496b) leaves with the effect's ambient: white at the
/// fog's `share`, no sun.
pub(crate) fn white(sun: &Sun, share: f32) -> Sun {
    let light = Sun { ambient: [share; 3], direct: [0.0; 3], ..*sun };
    assert!((0.0..=1.0).contains(&share), "a share");
    assert!(light.direct == [0.0; 3], "no sun");
    light
}

/// The splash's state (004f7bdd): depth tested, not written (2); blended by alpha (4, 5).
fn splash_state(state: State) -> State {
    let made = State { depth: Depth::Test, blend: Blend::Alpha, ..state };
    assert_eq!(made.depth, Depth::Test, "never written");
    made
}

/// The teleport's state (`EEE3DTeleport::DrawPass4` 004f20af): depth tested and written (3),
/// at the terrain pass's near end of the depth range ([`crate::effects::Pass::Terrain`]),
/// blended by alpha (4, 5), its opacity left to its texture (`GEModel::SetOpacity(0)`, read as
/// the engine's "none set" **[likely]**), and its alpha test off, so that every texel of it
/// writes its depth.
fn teleport_state(state: State) -> State {
    let made =
        State { depth: Depth::TestWrite, blend: Blend::Alpha, depth_range: (0.0, 0.0), ..state };
    let made = State { alpha_above: None, ..made };
    assert_eq!(made.blend, Blend::Alpha, "blended");
    made
}

/// A beam with the record's byte `+0xdd` set (004f2e1e): depth tested only, one and one, the
/// fog folded into its light rather than drawn.
fn beam_glow(state: State) -> State {
    let made = State { depth: Depth::Test, blend: Blend::Additive, fog: None, ..state };
    assert!(made.fog.is_none(), "folded");
    made
}

/// A beam without it: depth tested only, blended by alpha.
fn beam_blend(state: State) -> State {
    let made = State { depth: Depth::Test, blend: Blend::Alpha, ..state };
    assert_eq!(made.depth, Depth::Test, "never written");
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: i32) -> [u8; crate::effects::RECORD_BYTES] {
        let mut bytes = [0u8; crate::effects::RECORD_BYTES];
        bytes[0x6c..0x70].copy_from_slice(&kind.to_le_bytes());
        bytes[0x74..0x78].copy_from_slice(&208i32.to_le_bytes());
        bytes[0x78..0x7c].copy_from_slice(&0.05f32.to_le_bytes());
        bytes[0x7c..0x80].copy_from_slice(&0.75f32.to_le_bytes());
        bytes[0x8c..0x90].copy_from_slice(&3000i32.to_le_bytes());
        bytes
    }

    /// The Water Splash record (2: radius 0.05 to 0.75 over 3000 ms) as 004f7bdd draws it: at
    /// the start the least size, whole and unsquashed; at 0.6 of its life the size eased to
    /// 0.84 of the way, squashed to 0.64; past an eased 0.9 (progress about 0.684) it fades ten
    /// times as fast; at its end flat and gone.
    #[test]
    fn a_splash_grows_flattens_and_fades() {
        let kind = ModelKind::read(&record(27)).expect("a splash");
        assert_eq!(kind.look, Look::Splash);
        let (scale, squash, opacity) = splash_look(&kind, 0.0);
        assert_eq!((scale, squash, opacity), (0.05, 1.0, 1.0));
        let (scale, squash, opacity) = splash_look(&kind, 0.6);
        assert!((scale - (0.05 + 0.7 * 0.84)).abs() < 1.0e-6 && (squash - 0.64).abs() < 1.0e-6);
        assert_eq!(opacity, 1.0, "whole below an eased 0.9");
        let (_, _, opacity) = splash_look(&kind, 0.8);
        assert!((opacity - (1.0 - 0.96) * 10.0).abs() < 1.0e-5, "fading");
        let (_, squash, opacity) = splash_look(&kind, 1.0);
        assert_eq!((squash, opacity), (0.0, 0.0), "flat and gone");
        let (mut splash, _) = begin(2, &kind, [3.0, 4.0, 0.0]);
        assert!(step(&kind, &mut splash, 1500.0) && splash.progress == 0.5);
        assert!(!step(&kind, &mut splash, 1600.0), "over past its life");
    }

    /// A teleport "out" (149: speed 0.2, children up at 0.15) starts below its unit by its
    /// radius times the model's height and rises 0.2 a second; the "in" (180) starts at it and
    /// sinks, its children above it; both end after 6000 ms.
    #[test]
    fn a_teleport_rises_out_and_sinks_in() {
        let mut out = record(63);
        out[0x8c..0x90].copy_from_slice(&6000i32.to_le_bytes());
        out[0xb0..0xb4].copy_from_slice(&0.2f32.to_le_bytes());
        out[0xac..0xb0].copy_from_slice(&0.15f32.to_le_bytes());
        let mut kind = ModelKind::read(&out).expect("a teleport");
        kind.height = 2.0;
        let (mut effect, children) = begin(149, &kind, [5.0, 5.0, 1.0]);
        assert_eq!(effect.position, [5.0, 5.0, 1.0 - 0.75 * 2.0], "below by its height");
        assert_eq!(children, [5.0, 5.0, 1.0], "the children at the unit");
        assert!(step(&kind, &mut effect, 1000.0));
        assert!((effect.position[2] - (-0.5 + 0.2)).abs() < 1.0e-6, "risen a fifth");
        let mut into = out;
        into[0xdc] = 1;
        let kind_in = ModelKind { height: 2.0, ..ModelKind::read(&into).expect("a teleport") };
        let (mut sinking, children) = begin(180, &kind_in, [5.0, 5.0, 1.0]);
        assert_eq!((sinking.position[2], children[2]), (1.0, 2.5), "at it, children above");
        assert!(step(&kind_in, &mut sinking, 1000.0) && sinking.position[2] < 1.0, "sinks");
        assert!(!step(&kind_in, &mut sinking, 5001.0), "over after 6000 ms");
    }

    /// The Mech Priest Healing Beam (150: scroll 0.0015, width 1 to 1.5 at 0.001 a millisecond,
    /// `+0xdc` set so it lasts) runs its texture along its length, wrapped only once past 1;
    /// widens from 1.5 back to 1 once past it; does not end; and stands at the middle of its
    /// ends with its `y` axis along them, stretched by the length times 1.15.
    #[test]
    fn a_beam_runs_widens_and_spans_its_ends() {
        let mut bytes = record(64);
        bytes[0xac..0xb0].copy_from_slice(&0.0015f32.to_le_bytes());
        bytes[0xb0..0xb4].copy_from_slice(&0.001f32.to_le_bytes());
        bytes[0xb4..0xb8].copy_from_slice(&1.0f32.to_le_bytes());
        bytes[0xb8..0xbc].copy_from_slice(&1.5f32.to_le_bytes());
        bytes[0xdc] = 1;
        bytes[0xdd] = 1;
        let kind = ModelKind::read(&bytes).expect("a beam");
        let Look::Beam(look) = kind.look else { panic!("a beam") };
        assert!(!look.lasting && look.additive);
        let mut beam = Beam { from: [0.0; 3], to: [0.0, 3.0, 0.0], ..Beam::new(150, &look) };
        assert_eq!(beam.width, 1.5);
        assert!(beam.step(&kind, &look, 1000.0), "it lasts");
        assert!((beam.scroll - 0.5).abs() < 1.0e-6, "1000 × 0.0015 / 3");
        assert_eq!(beam.width, 1.0, "past 1.5, back to 1");
        assert!(beam.step(&kind, &look, 1000.0) && beam.scroll == 1.0, "1 is not past 1");
        assert!(beam.step(&kind, &look, 1000.0) && (beam.scroll - 0.5).abs() < 1.0e-5, "wrapped");
        let (m, length) = beam_matrix(&beam, 0.5);
        assert_eq!(length, 3.0);
        assert_eq!((m.0[3], m.0[7], m.0[11]), (0.0, 1.5, 0.0), "at the middle");
        let along = m.rotate([0.0, 1.0, 0.0]);
        assert!((along[1] - 0.5 * 3.0 * 1.15).abs() < 1.0e-5 && along[0].abs() < 1.0e-6);
        let upward = Beam { to: [0.0, 0.0, 2.0], ..beam };
        let up = beam_matrix(&upward, 1.0).0.rotate([0.0, 1.0, 0.0]);
        assert!((up[2] - 2.0 * 1.15).abs() < 1.0e-5 && up[1].abs() < 1.0e-5, "straight up");
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
        /// A real in `-range..range`.
        fn real(&mut self, range: f32) -> f32 {
            (self.below(2_000_001) as f32 / 1_000_000.0 - 1.0) * range
        }
    }

    /// Records of random bytes (with the effect type set to each model effect's) read into
    /// finite effects, and splashes, teleports and beams made from them run a thousand
    /// frames of any step without a panic: no number the file holds reaches a place or size
    /// that is not finite.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn damaged_records_run_without_a_panic() {
        extern crate std;
        let mut rng = Rng(0x0e55_0001);
        for round in 0..1500u32 {
            let mut bytes = [0u8; crate::effects::RECORD_BYTES];
            for byte in &mut bytes {
                *byte = match rng.below(6) {
                    0 => 0xff,
                    1 => 0,
                    _ => rng.next() as u8,
                };
            }
            let kind_type = [27i32, 63, 64, 5, -1][(round % 5) as usize];
            bytes[0x6c..0x70].copy_from_slice(&kind_type.to_le_bytes());
            let Some(kind) = ModelKind::read(&bytes) else {
                assert!(kind_type != 27 && kind_type != 63 && kind_type != 64);
                continue;
            };
            assert!(kind.radius.is_finite() && kind.radius_start.is_finite());
            let at = [rng.real(500.0), rng.real(500.0), rng.real(50.0)];
            match kind.look {
                Look::Beam(look) => {
                    let mut beam = Beam::new(7, &look);
                    beam.from = at;
                    beam.to = [rng.real(500.0), rng.real(500.0), rng.real(50.0)];
                    for _ in 0..200 {
                        let elapsed = rng.real(100.0).abs();
                        let _ = beam.step(&kind, &look, elapsed);
                        let (matrix, _) = beam_matrix(&beam, rng.real(5.0).abs());
                        assert!(matrix.0.iter().all(|v| v.is_finite() || v.abs() > 1.0e30));
                    }
                }
                _ => {
                    let (mut effect, _) = begin(7, &kind, at);
                    for _ in 0..200 {
                        let elapsed = rng.real(100.0).abs();
                        if !step(&kind, &mut effect, elapsed) {
                            break;
                        }
                        let (scale, squash, opacity) = splash_look(&kind, effect.progress);
                        assert!(scale != 0.0 && squash.is_finite() && opacity.is_finite());
                    }
                }
            }
        }
    }

    /// A beam of no length (both ends the same) stands unturned and does not scroll; a
    /// beam's two ends swapped give the opposite turn but the same length and middle; a zero
    /// lifetime still ends a lasting beam in one frame instead of dividing by zero.
    #[test]
    fn degenerate_beams_hold() {
        let look =
            BeamLook { scroll_rate: 1.0, widths: [1.0, 2.0], lasting: true, ..BeamLook::default() };
        assert_eq!(BeamStart::read(0), BeamStart::Mount);
        assert_eq!(BeamStart::read(1), BeamStart::Impact);
        assert_eq!(BeamStart::read(2), BeamStart::Aim);
        let mut bytes = record(64);
        bytes[0x8c..0x90].copy_from_slice(&0i32.to_le_bytes());
        let kind = ModelKind::read(&bytes).expect("a beam");
        let mut point = Beam { from: [1.0; 3], to: [1.0; 3], ..Beam::new(9, &look) };
        assert!(point.step(&kind, &look, 0.0), "nothing elapsed, still lives");
        assert_eq!(point.scroll, 0.0, "no length, no scroll");
        assert!(!point.step(&kind, &look, 2.0), "a lifetime of 0 counts as 1 ms");
        let (matrix, length) = beam_matrix(&point, 1.0);
        assert_eq!(length, 0.0);
        assert_eq!((matrix.0[3], matrix.0[7], matrix.0[11]), (1.0, 1.0, 1.0));
        let forward = Beam { from: [0.0; 3], to: [1.0, 2.0, 2.0], ..point };
        let back = Beam { from: forward.to, to: forward.from, ..point };
        let (a, la) = beam_matrix(&forward, 1.0);
        let (b, lb) = beam_matrix(&back, 1.0);
        assert_eq!(la, lb);
        assert_eq!(la, 3.0);
        assert!((a.0[3] - b.0[3]).abs() < 1.0e-6 && (a.0[11] - b.0[11]).abs() < 1.0e-6);
    }

    /// A tracer of speed 2,600 (26 tiles a second) on a line 2.6 long is a tenth of its way
    /// after 10 ms and ends past 100 ms, its model at the line's point and facing along it.
    #[test]
    fn a_tracer_flies_its_line_once() {
        let mut bytes = record(33);
        bytes[0x8c..0x90].copy_from_slice(&2600u32.to_le_bytes());
        let kind = ModelKind::read(&bytes).expect("a tracer");
        assert!(matches!(kind.look, Look::Tracer { .. }), "a tracer");
        let (mut tracer, _) = begin(19, &kind, [1.0, 1.0, 1.0]);
        tracer.velocity = [0.0, 2.6, 0.0];
        assert!(step(&kind, &mut tracer, 10.0), "under way");
        assert!((tracer.progress - 0.1).abs() < 1.0e-5, "a tenth of the way");
        let (m, point) = tracer_matrix(&tracer, 0.5);
        assert!((point[1] - 1.26).abs() < 1.0e-5, "at its point");
        assert!((m.0[5] - 0.5).abs() < 1.0e-6 && m.0[1].abs() < 1.0e-6, "facing along y");
        assert!(!step(&kind, &mut tracer, 91.0), "past its end");
    }

    /// A debris record (type 57) reads as a model effect that moves as a particle: thrown up at
    /// 2 a second under a gravity of 4, it rises, falls back and, colliding, stops on the ground.
    #[test]
    fn debris_flies_as_a_particle_and_lands() {
        let mut bytes = record(57);
        bytes[0xc8..0xcc].copy_from_slice(&4.0f32.to_le_bytes());
        bytes[0xdd] = 1;
        let kind = ModelKind::read(&bytes).expect("debris");
        let Look::Debris(shape) = kind.look else { panic!("debris") };
        assert!(shape.collides && shape.gravity == 4.0, "a falling, colliding piece");
        let kinds = [Kind::None, Kind::Model(kind)];
        let (mut particles, mut emitters) =
            ([Particle::default(); 4], [crate::effects::Emitter::default(); 1]);
        let mut effects = crate::effects::Effects::new(&mut particles, &mut emitters);
        let spawn = crate::effects::Spawn {
            kind: 1,
            at: [4.0, 4.0, 0.0],
            velocity: [0.0, 0.0, 2.0],
            scale: 1.0,
            seed: 5,
        };
        assert_eq!(effects.spawn(&kinds, spawn), 1, "one piece");
        let ground = |_: f32, _: f32| Some((0.0, [0.0, 0.0, 1.0]));
        effects.update(&kinds, 250.0, &ground);
        let risen = effects.particles()[0].position[2];
        assert_eq!(risen, 0.25, "risen by its slowed speed");
        for _ in 0..8 {
            effects.update(&kinds, 250.0, &ground);
        }
        let piece = effects.particles()[0];
        assert_eq!(piece.position[2], 0.0, "on the ground");
        assert!(piece.tilt.iter().any(|t| *t != 0.0), "turned at random");
    }
}
