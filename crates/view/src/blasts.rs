//! Two explosions drawn with models (`notes/rendering.md` 10.6.3): the nuclear explosion
//! (`EEE3DNuclearExplosion`, effect type 40: the ICBM's and the nuclear bomb's death) and the
//! blast wave (`EEE3DBlastWave`, 24: the nuclear submarine's missile's). Presentation only.
//!
//! - **The nuclear explosion** (`Initialize` 004ea90a, `Update` 004eaf5f, `Draw` 004ea9e7) stands
//!   on the ground where it goes off. Its flash's progress `p` gains the frame's milliseconds
//!   over the record's lifetime and stays at 1; its smoke's, `q`, over the record's `+0xac`, and
//!   the effect ends once that passes 1. The smoke is two models of its graphic, animation 11's
//!   (the stem) at scale `r₀`, narrowed across by `(r₀ − s) / r₀`, and animation 9's (the cap) at
//!   `r₀ + s`, where `r₀` is the record's start radius and `s = (1 − (1 − q)²) · r₀ / 2`; both in
//!   animation 9's texture, which runs up the stem and down the cap by the frame's milliseconds
//!   over `+0xb0` times their opacity, `1 − q²`; depth tested and written, blended by alpha,
//!   open on both sides, lit as the units are. Over them the flash: a quad facing the camera of
//!   side the record's radius, animation 0's texture, one and one, its light `(1 − p²)` of the
//!   fog's share, through a viewport of depth 0 to 0, so nothing hides it.
//! - **The blast wave** (`Update` 004e253b, `Draw` 004e228b): its graphic's model where it is
//!   made, its progress the frame's milliseconds over its lifetime, ending past 1; its scale the
//!   record's radius times `1 − (1 − p)⁴` (a tenth at least), or, with the record's byte
//!   `+0xdc`, its radius times `(1 − p)⁴`, at least a tenth; one and one, depth tested only, both
//!   sides, lit white by the fog's share, whole to half its life and then `2 · (1 − p)`.

use crate::effects::{Kind, Particle, channel, fog_share};
use crate::model::{Pose, Sun, draw_model_tree_dressed};
use crate::model_effects::{Look, ModelKind, white};
use crate::scene::Camera;
use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Address, Blend, Cull, Depth, Fog, State, Texture, Transform, Vertex};

/// The least scale of a blast wave (`DAT_008254f0`): a share of its radius growing, a size
/// shrinking.
const BLAST_LEAST: f32 = 0.1;
/// The share of the start radius the smoke spreads by (`DAT_00824ad0`).
const SPREAD: f32 = 0.5;
const _: () = assert!(BLAST_LEAST > 0.0 && SPREAD < 1.0);

/// A nuclear explosion's record beyond its sizes: how long its smoke lasts (`+0xac`) and how
/// long its texture takes to run once along it (`+0xb0`), in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NuclearLook {
    pub smoke_milliseconds: f32,
    pub scroll_milliseconds: f32,
}

/// What a nuclear explosion draws with: its stem's and its cap's models, the texture of both,
/// and the flash's.
#[derive(Clone, Copy, Debug)]
pub struct Smoke<'m, 't> {
    pub stem: Model<'m>,
    pub cap: Model<'m>,
    pub smoke: Option<Texture<'t>>,
    pub flash: Option<Texture<'t>>,
}

/// One frame of a nuclear explosion, `elapsed` milliseconds: its flash's progress is the
/// particle's, its smoke's its first tilt and its texture's run its roll. Returns whether it
/// lives.
pub fn step_nuclear(
    kind: &ModelKind,
    look: &NuclearLook,
    blast: &mut Particle,
    elapsed: f32,
) -> bool {
    assert!(elapsed >= 0.0, "time runs forward");
    #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
    let lifetime = kind.lifetime_milliseconds.max(1) as f32;
    blast.progress = (blast.progress + elapsed / lifetime).min(1.0);
    let smoke = blast.tilt[0] + elapsed / look.smoke_milliseconds.max(1.0);
    if smoke > 1.0 {
        return false;
    }
    blast.tilt[0] = smoke;
    // The draw moves the texture on by the opacity's share of the frame's run.
    let run = (1.0 - smoke * smoke) * (elapsed / look.scroll_milliseconds.max(1.0));
    blast.roll += run;
    // Held within one picture: the texture wraps **[port: the original's runs on]**.
    if blast.roll >= 1.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, reason = "wrapped")]
        let whole = blast.roll as i32 as f32;
        blast.roll -= whole;
    }
    assert!((0.0..=1.0).contains(&blast.progress), "a share of its life");
    assert!(blast.roll >= 0.0, "the texture runs one way");
    true
}

/// A nuclear explosion's smoke at `q` of its life, its record's start radius `start`: the stem's
/// scale across and up, the cap's scale, and their opacity.
pub fn smoke_look(start: f32, q: f32) -> ([f32; 2], f32, f32) {
    assert!((0.0..=1.0).contains(&q), "a share of its life");
    let rest = 1.0 - q;
    let spread = (1.0 - rest * rest) * start * SPREAD;
    let opacity = 1.0 - q * q;
    assert!((0.0..=1.0).contains(&opacity), "an opacity");
    ([start - spread, start], spread + start, opacity)
}

/// A blast wave's scale at progress `p` of a record of radius `radius`, shrinking when `inward`,
/// and its light before the fog.
pub fn wave_look(radius: f32, inward: bool, p: f32) -> (f32, f32) {
    assert!((0.0..=1.0).contains(&p), "within its life");
    let rest = (1.0 - p) * (1.0 - p);
    let quartic = rest * rest;
    let scale = if inward {
        (quartic * radius).max(BLAST_LEAST)
    } else {
        (1.0 - quartic).max(BLAST_LEAST) * radius
    };
    let light = if p < 0.5 { 1.0 } else { (1.0 - p) * 2.0 };
    assert!((0.0..=1.0).contains(&light), "a light");
    (scale, light)
}

/// The smoke's state: depth tested and written (3), blended by alpha (4, 5), both sides.
fn smoke_state(state: State) -> State {
    let made = State { depth: Depth::TestWrite, blend: Blend::Alpha, cull: Cull::None, ..state };
    assert_eq!(made.depth, Depth::TestWrite, "written");
    assert_eq!(made.cull, Cull::None, "both sides");
    made
}

/// The blast wave's state: depth tested only (2), one and one, both sides, the fog folded into
/// its light.
pub(crate) fn wave_state(state: State) -> State {
    let made =
        State { depth: Depth::Test, blend: Blend::Additive, cull: Cull::None, fog: None, ..state };
    assert_eq!(made.depth, Depth::Test, "never written");
    assert!(made.fog.is_none(), "folded");
    made
}

/// A placement at `at`, scaled `across` in `x` and `y` and `up` in `z`.
fn scaled(at: [f32; 3], across: f32, up: f32) -> Matrix {
    let mut m = Matrix::translation(at[0], at[1], at[2]);
    (m.0[0], m.0[5], m.0[10]) = (across, across, up);
    assert!(m.0.iter().all(|v| v.is_finite()), "a finite placement");
    assert!(across.is_finite() && up.is_finite(), "a size");
    m
}

/// A blast wave's placement, light and state for [`crate::model_effects::draw`].
pub(crate) fn wave(
    (wave, radius, inward): (&Particle, f32, bool),
    (sun, share): (&Sun, f32),
) -> (Matrix, Sun) {
    let (scale, light) = wave_look(radius, inward, wave.progress);
    (scaled(wave.position, scale, scale), white(sun, light * share))
}

/// Records every nuclear explosion in `particles` from `camera` into `list`, with what `models`
/// gives its record, its smoke lit by `sun` (the units' light). `indices` is scratch of at least
/// [`crate::model::MODEL_INDICES_MAX`]. Returns the triangles recorded.
pub fn draw<'m, 't>(
    particles: &[Particle],
    kinds: &[Kind],
    models: &dyn Fn(u16) -> Option<Smoke<'m, 't>>,
    (camera, sun): (&Camera, &Sun),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= crate::model::MODEL_INDICES_MAX, "room for a model's triangles");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let mut written = 0u32;
    for blast in particles {
        let Some(Kind::Model(kind)) = kinds.get(usize::from(blast.kind)).copied() else {
            continue;
        };
        if !matches!(kind.look, Look::Nuclear(_)) {
            continue;
        }
        let Some(drawn) = models(blast.kind) else { continue };
        let ([across, up], cap, opacity) = smoke_look(kind.radius_start, blast.tilt[0]);
        let run = blast.roll;
        for (model, world, way) in [
            (&drawn.stem, scaled(blast.position, across, up), run),
            (&drawn.cap, scaled(blast.position, cap, cap), -run),
        ] {
            let skin = |_: &Model<'_>, _: u32| drawn.smoke;
            let scroll = |vertices: &mut [Vertex]| {
                for vertex in vertices {
                    vertex.uv[1] += way;
                }
            };
            written += draw_model_tree_dressed(
                model,
                (&world, Pose::still(0)),
                &transform,
                (&skin, [1.0; 3], opacity),
                (sun, (&smoke_state, &scroll)),
                list,
                indices,
            );
        }
        written += flash(blast, kind.radius, (&transform, camera.fog()), drawn.flash, list);
    }
    assert!(particles.len() <= crate::effects::PARTICLES_MAX, "within the pool");
    assert!(written == 0 || !particles.is_empty(), "explosions drawn");
    written
}

/// The flash over a nuclear explosion (`DAT_008d2668`, the unit quad the effects share, in the
/// camera's turn `DAT_0091831c`), of side `side`. Returns the triangles recorded.
fn flash<'t>(
    blast: &Particle,
    side: f32,
    (transform, fog): (&Transform, Option<Fog>),
    texture: Option<Texture<'t>>,
    list: &mut List<'_, '_, 't>,
) -> u32 {
    let light = 1.0 - blast.progress * blast.progress;
    let share = fog_share(fog, transform.world_view.apply(blast.position)[2]);
    let level = channel(light * share);
    let colour = 0xff00_0000 | level << 16 | level << 8 | level;
    let view = &transform.world_view.0;
    let half = side * 0.5;
    let corner = |x: f32, z: f32, uv: [f32; 2]| Vertex {
        position: core::array::from_fn(|i| {
            blast.position[i] + (x * view[i] + z * view[4 + i]) * half
        }),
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
    let state = State {
        blend: Blend::Additive,
        depth: Depth::Test,
        cull: Cull::None,
        address: Address::Clamp,
        depth_range: (0.0, 0.0),
        ..State::USUAL
    };
    assert!((0.0..=1.0).contains(&light), "a light");
    assert!(state.fog.is_none(), "the fog folded into its light");
    let texture = texture.as_ref();
    u32::from(list.draw_triangles(&state, transform, &corners, &[0, 1, 2, 0, 2, 3], texture)) * 2
}

#[cfg(test)]
mod tests {
    use super::{NuclearLook, smoke_look, step_nuclear, wave_look};
    use crate::effects::Particle;
    use crate::model_effects::{Look, ModelKind};

    /// The user's record 64: a flash of 6 seconds, smoke of 20, a texture run of 1.2.
    fn record() -> (ModelKind, NuclearLook) {
        let look = NuclearLook { smoke_milliseconds: 20_000.0, scroll_milliseconds: 1200.0 };
        let kind = ModelKind {
            graphic: 552,
            radius_start: 3.5,
            radius: 25.0,
            lifetime_milliseconds: 6000,
            height: 1.0,
            alpha_above: 0,
            look: Look::Nuclear(look),
        };
        (kind, look)
    }

    /// The flash is over after its lifetime and stays so; the smoke lives on to its own end.
    #[test]
    fn a_nuclear_explosion_flashes_then_smokes() {
        let (kind, look) = record();
        let mut blast = Particle::default();
        for _ in 0..70 {
            assert!(step_nuclear(&kind, &look, &mut blast, 100.0), "alive at seven seconds");
        }
        assert_eq!(blast.progress, 1.0, "the flash is over");
        assert!((blast.tilt[0] - 0.35).abs() < 1.0e-3, "the smoke is not: {}", blast.tilt[0]);
        assert!((0.0..1.0).contains(&blast.roll), "the texture wraps");
        let alive = (0..200).take_while(|_| step_nuclear(&kind, &look, &mut blast, 100.0)).count();
        assert!((129..=131).contains(&alive), "gone at twenty seconds: {alive}");
    }

    /// The stem narrows and the cap spreads by half the start radius over the smoke's life,
    /// fading out.
    #[test]
    fn the_smoke_spreads_and_fades() {
        assert_eq!(smoke_look(3.5, 0.0), ([3.5, 3.5], 3.5, 1.0));
        assert_eq!(smoke_look(3.5, 1.0), ([1.75, 3.5], 5.25, 0.0));
        let (_, cap, opacity) = smoke_look(3.5, 0.5);
        assert!((cap - (3.5 + 0.75 * 1.75)).abs() < 1.0e-5 && (opacity - 0.75).abs() < 1.0e-6);
    }

    /// A blast wave grows fast and then slowly, or shrinks, never under a tenth, and fades from
    /// half its life.
    #[test]
    fn a_blast_wave_eases_and_fades() {
        assert_eq!(wave_look(2.0, false, 0.0), (0.2, 1.0));
        assert_eq!(wave_look(2.0, false, 1.0), (2.0, 0.0));
        assert_eq!(wave_look(2.0, true, 1.0), (0.1, 0.0));
        assert_eq!(wave_look(2.0, false, 0.5), (2.0 * 0.9375, 1.0));
        assert!((wave_look(2.0, true, 0.75).1 - 0.5).abs() < 1.0e-6);
    }
}
