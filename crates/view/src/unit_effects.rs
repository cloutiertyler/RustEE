//! The 3D effects that stand on a unit (`notes/rendering.md` 10.6.2): the disease
//! (`EEE3DDisease`, effect type 35: the plague's and the famine's vermin and flies), the virus
//! (`EEE3DVirus`, 66: the Nano Virus on a machine), the shield (`EEE3DShield`, 69: the Shield
//! Battery's) and the hurricane (`EEE3DHurricane`, 36: the hurricane's and the anti-matter
//! storm's funnels on their storm units). Each draws its record's graphic's model
//! (`LoadGraphicModels_004d29bc`, the graphic's `+0x26c`) with the graphic's texture (`+0x1fc`)
//! at its unit, scaled by the record's radius (`+0x18`, the model's `+0x128`), depth tested and
//! written (3), blended by alpha (4, 5), lit as the units are (`SetLightingPresetUnits_00504ba4`),
//! its colour from the material (`SetShadingColorSource(0)`). Presentation only.
//!
//! - **Frames** (the disease, the virus, the hurricane): its graphic's animation 13 (the start
//!   frame `+0x384`, the count `+0x49c`, the milliseconds a frame `+0x3f4`, as `EEE3DIcon` takes
//!   it). Each update its carry gains the frame's milliseconds and, at a frame's time or more,
//!   the frame moves on by the quotient rounded to nearest (`fistp`), wrapped to the count, the
//!   steps' time taken from the carry; drawn at that frame (`SetGraphicsCurrentFrame`), untweened.
//!   Each update also steps the graphic's spinning parts ([`crate::orbitals`]), which the draw
//!   turns.
//! - **The disease** (`Initialize` 004e3816, `Update` 004e3c55, `DrawPass5` 004e391b): while its
//!   unit has hit points (`+0x3c > 0`) its progress gains the frame's milliseconds over the
//!   record's lifetime (`+0x74`) and it lives until that passes 1 (`_DAT_008254dc`), standing at
//!   its unit's place (the unit's transformation's translation, `PrepareDraw` 004e374e). Whole
//!   until 0.9 (`_DAT_00825530`), then `(1 − p) · 10` (`_DAT_00825ad0`).
//! - **The virus** (`Initialize` 004f400e, `Update` 004f44fd, `DrawPass5` 004f40e0): as the
//!   disease, but it stands at its unit's first `blast_wave` tag (kind 18) at its frame through
//!   its transformation scaled by its scale, or at its unit's place without one
//!   (`PlaceEffectAtUnitTagPoint_004ef319`); its texture runs across: a scroll gains the frame's
//!   milliseconds times the record's `+0x24` and wraps into [0, 1] (1 taken away past 1, added
//!   below 0), added to every `u` of the model's first vertex array (`GEModel + 0x104`, the root's)
//!   for the draw. It sets no colour source.
//! - **The shield** (`Initialize` 004ef4a5, `Update` 004ef85d, `DrawPass5` 004ef512): at the
//!   blast-wave tag as the virus; no frames. Its scroll swings between the record's `+0x28` and
//!   `+0x2c` by `+0x24` a millisecond (turning down once above `+0x2c`, up once below `+0x28`),
//!   added to every `v` of the root's vertices. Its opacity starts at `+0x34`; each update the
//!   unit has lost hit points since the last it is `+0x38`, else it falls by `+0x30` (an update's
//!   step, whatever the frame's length) to no lower than `+0x34`; until progress 0.9, then
//!   `(1 − p) · 10`. Its lifetime is the record's; the battery's `End` takes it away
//!   (`EECCMorale::End` 004abba1, `FUN_004fbeb2` of the instance's `+0x74`).
//! - **The hurricane** (`Initialize` 004e7f9b, `Update` 004e83d8, `Draw` 004e80a9): its share
//!   starts at 0.1 (`0x3dcccccd`); while its storm has hit points it grows by 0.0005
//!   (`_DAT_0082b90c`) a millisecond to 1 and the funnel follows the storm; once the storm has
//!   none it shrinks by as much to 0.1 and then ends, where the storm last stood. Its lifetime
//!   only counts (its progress is compared with the lifetime times 0.3, `_DAT_008254e8`, which a
//!   share of a lifetime never reaches). A countdown loses the frame's milliseconds and at 0 or
//!   below, when the record has a first child, makes that child at a spawn point
//!   (`GetSpawnPoint` 004e7ed2, the anti-matter storm's sparks at its model's `impact` tags) and
//!   draws the next as `(0.5 − r) · (+0x64) + (+0x60)`. Drawn at scale radius × share, unfaded,
//!   culling clockwise (`SetCulling(1)`).
//! - **The pulse wave** (`EEE2DPulseWave`, effect type 47: the Ion Pulse Cannon's on each machine
//!   it shakes; `Initialize` 004def2e, `Update` 004df1e8, `Draw` 004def54): a level quad, the
//!   horizontal plane `DAT_008d2664`, 0.2 above its unit's place and turned by the camera's yaw,
//!   of side `lerp(+0x1c, +0x18)` by its strength, its graphic's texture, one and one, depth
//!   tested only, lit by the fog's share, and from progress 0.9 by `2 · (1 − p)` of it
//!   ([`draw_pulses`]). Its strength starts at the record's `+0x2c` and each update gains `+0x24`
//!   to no more than that; a loss of hit points sets it back there, and it then falls by `+0x24`
//!   an update to `+0x28` before it grows again. It lives its lifetime or its unit's.
//!
//! Each draws only where its alpha is above its graphic's reference (`+0x300`): half for the
//! disease's rats, whose textures are soft at the edges. The disease's sounds (`FUN_0053bfa4` at its animation's sound frames) are the app's
//! `effect_sounds`; no graphic of the virus's has one.

use crate::model::{Dress, MODEL_INDICES_MAX, Pose, Spin, Sun, draw_model_dressed, node_level};
use crate::model_effects::{Look, ModelKind, Shape};
use crate::orbitals::Spinners;
use crate::scene::Camera;
use model::Model;
use render::command::List;
use render::math::Matrix;
use render::raster::{Blend, Cull, Depth, State, Texture, Vertex};

/// The share past which the disease, the virus and the shield fade (`_DAT_00825530`), and how
/// fast (`_DAT_00825ad0`).
pub const FADE_FROM: f32 = 0.9;
pub const FADE_RATE: f32 = 10.0;
/// The hurricane's least share and its growth a millisecond (`0x3dcccccd`, `_DAT_0082b90c`).
pub const HURRICANE_LEAST: f32 = f32::from_bits(0x3dcc_cccd);
pub const HURRICANE_GROWTH: f32 = f32::from_bits(0x3a03_126f);
/// The share of its lifetime past which the hurricane stands whole (`_DAT_008254e8`).
const HURRICANE_WHOLE_AFTER: f32 = 0.3;
/// Milliseconds to seconds for the spinning parts (the clock's `+0x8c` against `+0x98`).
const SECONDS_PER_MILLISECOND: f32 = 0.001;

const _: () = assert!(FADE_FROM < 1.0 && FADE_RATE * (1.0 - FADE_FROM) > 0.99);
const _: () = assert!(HURRICANE_LEAST > 0.0 && HURRICANE_GROWTH > 0.0);

/// Which of the five.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Disease,
    Virus,
    Shield,
    Hurricane,
    Pulse,
}

/// A unit effect's record (`EEGraphicEffect` 004d11b5 copies its words): the scroll's rate and
/// bounds, the shield's opacities, the hurricane's child and its interval, and the graphic's
/// animation 13.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitLook {
    pub sort: Sort,
    /// `+0x24..+0x38` (records 0xac..0xc0).
    pub rate: f32,
    pub low: f32,
    pub high: f32,
    pub fall: f32,
    pub base: f32,
    pub flash: f32,
    /// The first child (`+0xc`, record 0x9c), and its interval and spread in milliseconds
    /// (`+0x60`, `+0x64`; records 0x90, 0x94).
    pub child: Option<u16>,
    pub interval: i32,
    pub spread: i32,
    /// Its graphic's animation 13, filled in by a caller that has the graphics (none until then).
    pub first_frame: u32,
    pub frames: u32,
    pub frame_milliseconds: u32,
}

impl UnitLook {
    /// The look of a record of type `effect_type` (35, 36, 66 or 69) from its words.
    pub fn read(sort: Sort, reals: [f32; 6], child: Option<u16>, timing: [i32; 2]) -> UnitLook {
        let [rate, low, high, fall, base, flash] = reals;
        let look = UnitLook {
            sort,
            rate,
            low,
            high,
            fall,
            base,
            flash,
            child,
            interval: timing[0],
            spread: timing[1],
            first_frame: 0,
            frames: 0,
            frame_milliseconds: 0,
        };
        assert!(reals.iter().all(|v| v.is_finite()), "numbers");
        assert!(child.is_none_or(|c| c > 0), "a child is a record");
        look
    }
}

/// Its unit as the frame sees it: where the effect stands on it, and its hit points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub place: [f32; 3],
    pub hit_points: i32,
}

/// What an update asks of the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stepped {
    /// It ends.
    Ends,
    /// It lives on.
    Lives,
    /// It lives on, and makes its child at a spawn point (the hurricane), then draws its next
    /// countdown ([`Attached::rearm`]).
    Spawns(u16),
}

/// One effect on a unit, as its class keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attached {
    pub kind: u16,
    pub unit: u32,
    /// Where it stands.
    pub place: [f32; 3],
    frame: u32,
    carried: f32,
    progress: f32,
    /// The shield's and the hurricane's opacity or share.
    opacity: f32,
    /// The virus's and the shield's scroll, and whether the shield's runs down.
    scroll: f32,
    falling: bool,
    /// The shield's unit's hit points at its last update.
    hit_points: i32,
    /// The hurricane's countdown to its next child, in milliseconds.
    countdown: f32,
    pub spinners: Spinners,
}

impl Attached {
    /// A new effect of record `kind` on `unit` (`Initialize`): at its frame 0 of animation 13,
    /// its spinners at rest, the shield at its base opacity, the hurricane at its least share.
    pub fn new(
        kind: u16,
        look: &UnitLook,
        (unit, now): (u32, Now),
        spinners: Spinners,
    ) -> Attached {
        let opacity = match look.sort {
            Sort::Shield => look.base,
            Sort::Pulse => look.high,
            Sort::Hurricane => HURRICANE_LEAST,
            Sort::Disease | Sort::Virus => 1.0,
        };
        let attached = Attached {
            kind,
            unit,
            place: now.place,
            frame: look.first_frame,
            carried: 0.0,
            progress: 0.0,
            opacity,
            scroll: 0.0,
            falling: false,
            hit_points: now.hit_points,
            countdown: 0.0,
            spinners,
        };
        assert!(now.place.iter().all(|v| v.is_finite()), "placed");
        assert_eq!(attached.progress, 0.0, "a new effect");
        attached
    }

    /// Its progress through its lifetime.
    pub fn progress(&self) -> f32 {
        assert!(self.progress >= 0.0, "progress runs forward");
        assert!(self.opacity.is_finite(), "an opacity");
        self.progress
    }

    /// One update of `elapsed` milliseconds, its unit as it is now (`None`: gone).
    pub fn step(
        &mut self,
        kind: &ModelKind,
        look: &UnitLook,
        elapsed: f32,
        now: Option<Now>,
    ) -> Stepped {
        assert!(elapsed >= 0.0 && elapsed.is_finite(), "time runs forward");
        #[allow(clippy::cast_precision_loss, reason = "a lifetime in milliseconds")]
        let lifetime = kind.lifetime_milliseconds as f32;
        let living = now.filter(|n| n.hit_points > 0);
        let stepped = match look.sort {
            Sort::Hurricane => return self.blow(look, (elapsed, lifetime), now),
            Sort::Disease | Sort::Virus => {
                let Some(now) = living else { return Stepped::Ends };
                self.progress += elapsed / lifetime;
                if self.progress > 1.0 {
                    return Stepped::Ends;
                }
                if look.sort == Sort::Virus {
                    self.scroll += elapsed * look.rate;
                    if self.scroll > 1.0 {
                        self.scroll -= 1.0;
                    }
                    if self.scroll < 0.0 {
                        self.scroll += 1.0;
                    }
                }
                self.place = now.place;
                self.advance(look, elapsed);
                Stepped::Lives
            }
            Sort::Pulse => {
                let Some(now) = living else { return Stepped::Ends };
                self.progress += elapsed / lifetime;
                if self.progress > 1.0 {
                    return Stepped::Ends;
                }
                self.place = now.place;
                self.beat(look, now.hit_points);
                Stepped::Lives
            }
            Sort::Shield => {
                let Some(now) = living else { return Stepped::Ends };
                self.progress += elapsed / lifetime;
                self.swing(look, elapsed);
                if self.progress > 1.0 {
                    return Stepped::Ends;
                }
                self.place = now.place;
                self.opacity = if now.hit_points < self.hit_points {
                    look.flash
                } else {
                    (self.opacity - look.fall).max(look.base)
                };
                self.hit_points = now.hit_points;
                Stepped::Lives
            }
        };
        assert!(self.place.iter().all(|v| v.is_finite()), "placed");
        assert!(self.progress.is_finite(), "a progress");
        stepped
    }

    /// The pulse wave's strength (004df1e8), its unit's hit points now `hit_points`.
    fn beat(&mut self, look: &UnitLook, hit_points: i32) {
        if self.falling {
            self.opacity = (self.opacity - look.rate).max(look.low);
            self.falling = self.opacity > look.low;
        } else if hit_points < self.hit_points {
            self.falling = true;
            self.opacity = look.high;
        } else {
            self.opacity = (self.opacity + look.rate).min(look.high);
        }
        self.hit_points = hit_points;
        assert!(self.opacity.is_finite(), "a strength");
        assert!(!self.falling || self.opacity >= look.low, "falls to the least");
    }

    /// The shield's scroll's swing (004ef85d): it turns down once above `high`, up once below
    /// `low`, and moves by `rate` a millisecond.
    fn swing(&mut self, look: &UnitLook, elapsed: f32) {
        if !self.falling {
            if look.high < self.scroll {
                self.falling = true;
            }
        } else if self.scroll < look.low {
            self.falling = false;
        }
        let step = look.rate * elapsed;
        self.scroll = if self.falling { self.scroll - step } else { step + self.scroll };
        assert!(self.scroll.is_finite(), "a scroll");
        assert!(step >= 0.0 || look.rate < 0.0, "a step");
    }

    /// The hurricane's update (004e83d8).
    fn blow(
        &mut self,
        look: &UnitLook,
        (elapsed, lifetime): (f32, f32),
        now: Option<Now>,
    ) -> Stepped {
        let Some(now) = now.filter(|n| n.hit_points != 0) else {
            if self.opacity <= HURRICANE_LEAST {
                return Stepped::Ends;
            }
            self.opacity = (self.opacity - elapsed * HURRICANE_GROWTH).max(HURRICANE_LEAST);
            return Stepped::Lives;
        };
        self.progress += elapsed / lifetime;
        let grown = elapsed * HURRICANE_GROWTH + self.opacity;
        self.opacity = if lifetime * HURRICANE_WHOLE_AFTER <= self.progress || grown > 1.0 {
            1.0
        } else {
            grown
        };
        self.place = now.place;
        self.countdown -= elapsed;
        let spawn = look.child.filter(|_| self.countdown <= 0.0);
        self.advance(look, elapsed);
        assert!(self.opacity <= 1.0 && self.opacity >= HURRICANE_LEAST, "a share");
        assert!(self.place.iter().all(|v| v.is_finite()), "placed");
        spawn.map_or(Stepped::Lives, Stepped::Spawns)
    }

    /// The hurricane's next countdown after a child, by the effects' draw `r`:
    /// `(0.5 − r) · spread + interval` (`URandomGenerateThunk_004f8c9c`, never the game's).
    pub fn rearm(&mut self, look: &UnitLook, r: f32) {
        assert!((0.0..1.0).contains(&r), "a draw");
        #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
        let (spread, interval) = (look.spread as f32, look.interval as f32);
        self.countdown = (0.5 - r) * spread + interval;
        assert!(self.countdown.is_finite(), "a countdown");
    }

    /// The frame's and the spinners' step.
    fn advance(&mut self, look: &UnitLook, elapsed: f32) {
        let carried = elapsed + self.carried;
        #[allow(clippy::cast_precision_loss, reason = "milliseconds a frame")]
        let time = look.frame_milliseconds as f32;
        // A still animation (no frames or no time a frame) only carries **[port]**.
        if look.frames == 0 || look.frame_milliseconds == 0 || carried < time {
            self.carried = carried;
        } else {
            let steps = rts_engine::scalar::round_ties_even(carried / time).max(0).unsigned_abs();
            self.frame = (steps.wrapping_add(self.frame)) % look.frames;
            #[allow(clippy::cast_precision_loss, reason = "milliseconds")]
            let spent = look.frame_milliseconds.wrapping_mul(steps) as f32;
            self.carried = carried - spent;
        }
        self.spinners.step(elapsed * SECONDS_PER_MILLISECOND);
        assert!(look.frames == 0 || self.frame < look.frames || self.frame == look.first_frame);
        assert!(self.carried.is_finite(), "a carry");
    }

    /// How it is drawn: its scale, its opacity, and its scroll on the root's texture
    /// coordinates (`[u, v]`).
    pub fn look(&self, kind: &ModelKind, look: &UnitLook) -> (f32, f32, [f32; 2]) {
        let faded = if self.progress < FADE_FROM { 1.0 } else { (1.0 - self.progress) * FADE_RATE };
        let drawn = match look.sort {
            Sort::Disease => (kind.radius, faded, [0.0; 2]),
            Sort::Virus => (kind.radius, faded, [self.scroll, 0.0]),
            Sort::Shield => {
                let opacity = if self.progress < FADE_FROM { self.opacity } else { faded };
                (kind.radius, opacity, [0.0, self.scroll])
            }
            Sort::Hurricane => (kind.radius * self.opacity, 1.0, [0.0; 2]),
            Sort::Pulse => {
                let side = kind.radius_start + (kind.radius - kind.radius_start) * self.opacity;
                let light =
                    if self.progress < FADE_FROM { 1.0 } else { (1.0 - self.progress) * 2.0 };
                (side, light, [0.0; 2])
            }
        };
        assert!(drawn.0.is_finite() && drawn.1.is_finite(), "a scale and an opacity");
        assert!(drawn.2.iter().all(|v| v.is_finite()), "a scroll");
        drawn
    }

    /// Its frame now.
    pub fn frame(&self) -> u32 {
        assert!(self.carried.is_finite(), "a carry");
        assert!(self.frame < u32::MAX, "a frame");
        self.frame
    }
}

/// The state a unit effect draws in: depth tested and written (3), blended by alpha (4, 5); the
/// hurricane culls clockwise.
fn state_of(state: State, sort: Sort) -> State {
    let cull = if sort == Sort::Hurricane { Cull::Clockwise } else { state.cull };
    let made = State { depth: Depth::TestWrite, blend: Blend::Alpha, cull, ..state };
    assert_eq!(made.depth, Depth::TestWrite, "written");
    assert_eq!(made.blend, Blend::Alpha, "blended by alpha");
    made
}

/// How far above its unit's place a pulse wave lies (`DAT_008254ec`).
const PULSE_LIFT: f32 = 0.2;

/// Records each pulse wave among `effects` from `camera` into `list` as one level quad, its
/// record's texture through `texture`. Returns the quads recorded.
pub fn draw_pulses<'t>(
    effects: &[Attached],
    (kinds, texture): (&[crate::effects::Kind], &dyn Fn(u16) -> Option<Texture<'t>>),
    camera: &Camera,
    list: &mut List<'_, '_, 't>,
) -> u32 {
    use crate::effects::{Particle, ParticleKind, fog_share, particle_state, quad};
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let (fog, view) = (camera.fog(), transform.world_view.0);
    let axes = ([view[0], view[1], view[2]], [view[4], view[5], view[6]]);
    let plain = particle_state(true, fog);
    let mut drawn = 0u32;
    for effect in effects {
        let Some(crate::effects::Kind::Model(kind)) = kinds.get(usize::from(effect.kind)) else {
            continue;
        };
        let Look::OnUnit(look) = kind.look else { continue };
        if look.sort != Sort::Pulse {
            continue;
        }
        let (side, light, _) = effect.look(kind, &look);
        let shape = ParticleKind {
            radius_start: side,
            radius: side,
            alpha: 1.0,
            colour: [1.0; 3],
            additive: true,
            flat: true,
            turned: true,
            ..ParticleKind::default()
        };
        let [x, y, z] = effect.place;
        let wave =
            Particle { position: [x, y, z + PULSE_LIFT], brightness: light, ..Particle::default() };
        let share = fog_share(fog, transform.world_view.apply(effect.place)[2]);
        let corners = quad(&shape, &wave, axes, share);
        let picture = texture(effect.kind);
        let state = State { alpha_above: Some(kind.alpha_above), ..plain };
        let order = [0, 1, 2, 0, 2, 3];
        drawn +=
            u32::from(list.draw_triangles(&state, &transform, &corners, &order, picture.as_ref()));
    }
    assert!(drawn as usize <= effects.len(), "a quad a wave at most");
    assert_eq!(plain.fog, None, "the fog folded into its light");
    drawn
}

/// Records each of `effects` from `camera` into `list`, each its record's model and texture
/// through `models`, lit by `sun` (the units' light). `indices` is scratch of at least
/// [`MODEL_INDICES_MAX`]. Returns the triangles recorded.
pub fn draw<'m, 't>(
    effects: &[Attached],
    kinds: &[crate::effects::Kind],
    models: &dyn Fn(u16) -> Option<Shape<'m, 't>>,
    (camera, sun): (&Camera, &Sun),
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    assert!(indices.len() >= MODEL_INDICES_MAX, "room for a model's triangles");
    let viewport = list.viewport();
    let transform = camera.transform(viewport.width, viewport.height);
    let mut written = 0u32;
    for effect in effects {
        let Some(crate::effects::Kind::Model(kind)) = kinds.get(usize::from(effect.kind)).copied()
        else {
            continue;
        };
        let (Look::OnUnit(look), Some((model, texture))) = (kind.look, models(effect.kind)) else {
            continue;
        };
        let (scale, opacity, [du, dv]) = effect.look(&kind, &look);
        let [x, y, z] = effect.place;
        let mut world = Matrix::translation(x, y, z);
        (world.0[0], world.0[5], world.0[10]) = (scale, scale, scale);
        let sort = look.sort;
        let above = Some(kind.alpha_above);
        let dress = move |state: State| State { alpha_above: above, ..state_of(state, sort) };
        let scroll = move |vertices: &mut [Vertex]| {
            for vertex in vertices {
                vertex.uv = [vertex.uv[0] + du, vertex.uv[1] + dv];
            }
        };
        let spinners = effect.spinners;
        let spin = |node: &Model<'_>| spinners.angle_of(&model, node).map(crate::model::Own::Yaw);
        let pose = Pose::still(effect.frame());
        written += draw_tree(
            &model,
            (&world, pose, texture, opacity),
            &transform,
            (sun, (&dress, &scroll)),
            &spin,
            list,
            indices,
        );
    }
    assert!(written < u32::MAX, "a count of triangles");
    written
}

/// One effect's tree, as `view::model::draw_model_tree_spun` draws it, but with the scroll
/// (`dress.1`) on the root's vertices alone, as the original writes only the root's first vertex
/// array.
#[allow(clippy::too_many_arguments, reason = "a draw's inputs")]
pub(crate) fn draw_tree<'t>(
    model: &Model<'_>,
    (world, pose, texture, opacity): (&Matrix, Pose, Option<Texture<'t>>, f32),
    camera: &render::raster::Transform,
    (sun, (dress, scroll)): (&Sun, Dress<'_>),
    spin: Spin<'_>,
    list: &mut List<'_, '_, 't>,
    indices: &mut [u16],
) -> u32 {
    let mut written = 0u32;
    let mut root = true;
    let textures = [texture; crate::model::MATERIALS_MAX];
    crate::model::walk_tree_spun(model, (world, pose.frame), spin, &mut |node, placed| {
        let first = root;
        let level = node_level(&mut root, 0).min(node.lods() - 1);
        let count = (node.materials as usize).min(textures.len());
        let plain = |_: &mut [Vertex]| {};
        let remap: &dyn Fn(&mut [Vertex]) = if first { scroll } else { &plain };
        written += draw_model_dressed(
            node,
            (pose.wrapped(node.frames), level),
            placed,
            camera,
            (&textures[..count], [1.0; 3], opacity),
            (sun, (dress, remap)),
            list,
            &mut *indices,
        );
    });
    assert!(!root || model.frames == 0 || model.lods() == 0, "the root walked first");
    assert!(written < u32::MAX, "a count");
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(radius: f32, lifetime: u32, look: UnitLook) -> ModelKind {
        ModelKind {
            graphic: 1,
            radius_start: radius,
            radius,
            lifetime_milliseconds: lifetime,
            height: 1.0,
            alpha_above: 0,
            look: Look::OnUnit(look),
        }
    }

    fn look(sort: Sort) -> UnitLook {
        let reals = [0.00025, 0.05, 0.25, 0.01, 0.4, 0.9];
        UnitLook {
            first_frame: 3,
            frames: 4,
            frame_milliseconds: 70,
            ..UnitLook::read(sort, reals, None, [0, 0])
        }
    }

    const AT: Now = Now { place: [10.0, 20.0, 1.0], hit_points: 100 };

    /// The disease (004e3c55): its progress over its lifetime, its frames stepping by the
    /// rounded quotient, ending once past its lifetime or with its unit; whole to 0.9, then
    /// `(1 − p) · 10`.
    #[test]
    fn the_disease_lives_its_lifetime_on_a_living_unit() {
        let look = look(Sort::Disease);
        let kind = kind(0.62, 1000, look);
        let mut effect = Attached::new(39, &look, (7, AT), Spinners::NONE);
        assert_eq!(effect.frame(), 3, "animation 13's start");
        assert_eq!(effect.step(&kind, &look, 100.0, Some(AT)), Stepped::Lives);
        // 100 ms over 70 a frame: round(1.43) = 1 step, 30 carried.
        assert_eq!(effect.frame(), 0, "(1 + 3) mod 4");
        assert_eq!(effect.look(&kind, &look), (0.62, 1.0, [0.0; 2]));
        for _ in 0..8 {
            assert_eq!(effect.step(&kind, &look, 100.0, Some(AT)), Stepped::Lives);
        }
        let (_, faded, _) = effect.look(&kind, &look);
        assert!((faded - 1.0).abs() < 1.0e-4, "0.9: still whole, {faded}");
        assert_eq!(effect.step(&kind, &look, 50.0, Some(AT)), Stepped::Lives);
        let (_, faded, _) = effect.look(&kind, &look);
        assert!((faded - 0.5).abs() < 1.0e-3, "0.95: half, {faded}");
        assert_eq!(effect.step(&kind, &look, 60.0, Some(AT)), Stepped::Ends, "past 1");
        let mut dead = Attached::new(39, &look, (7, AT), Spinners::NONE);
        let gone = Now { hit_points: 0, ..AT };
        assert_eq!(dead.step(&kind, &look, 1.0, Some(gone)), Stepped::Ends, "with its unit");
        assert_eq!(dead.step(&kind, &look, 1.0, None), Stepped::Ends);
    }

    /// The shield (004ef85d): its scroll swings between 0.05 and 0.25 at 0.00025 a millisecond;
    /// a hit flashes it to 0.9, and each update after takes 0.01 off, down to 0.4.
    #[test]
    fn the_shield_swings_and_flashes() {
        let look = look(Sort::Shield);
        let kind = kind(0.5, 1_000_000, look);
        let mut effect = Attached::new(153, &look, (7, AT), Spinners::NONE);
        assert_eq!(effect.look(&kind, &look).1, 0.4, "its base");
        for _ in 0..9 {
            effect.step(&kind, &look, 120.0, Some(AT));
        }
        // Nine steps of 0.03 up: 0.27, past 0.25; it turns down at the next update.
        let (_, _, [_, v]) = effect.look(&kind, &look);
        assert!(v > 0.25 && v < 0.28, "{v}");
        effect.step(&kind, &look, 120.0, Some(AT));
        assert!(effect.look(&kind, &look).2[1] < v, "turned down");
        let hit = Now { hit_points: 90, ..AT };
        effect.step(&kind, &look, 10.0, Some(hit));
        assert_eq!(effect.look(&kind, &look).1, 0.9, "a hit flashes it");
        effect.step(&kind, &look, 10.0, Some(hit));
        assert!((effect.look(&kind, &look).1 - 0.89).abs() < 1.0e-6, "then fades a step");
        for _ in 0..100 {
            effect.step(&kind, &look, 1.0, Some(hit));
        }
        assert_eq!(effect.look(&kind, &look).1, 0.4, "to its base");
    }

    /// The hurricane (004e83d8): from a tenth, it grows by 0.0005 a millisecond to whole while
    /// its storm lives, then shrinks to a tenth and ends; its child comes as the countdown runs
    /// out.
    #[test]
    fn the_hurricane_grows_and_shrinks_with_its_storm() {
        let mut look = look(Sort::Hurricane);
        look.child = Some(199);
        let kind = kind(8.0, 30_000, look);
        let mut effect = Attached::new(41, &look, (7, AT), Spinners::NONE);
        assert_eq!(effect.look(&kind, &look).0, 8.0 * HURRICANE_LEAST, "a tenth");
        assert_eq!(effect.step(&kind, &look, 100.0, Some(AT)), Stepped::Spawns(199));
        effect.rearm(&look, 0.5);
        assert_eq!(effect.step(&kind, &look, 2000.0, Some(AT)), Stepped::Spawns(199));
        assert_eq!(effect.look(&kind, &look).0, 8.0, "whole");
        assert_eq!(effect.step(&kind, &look, 1000.0, None), Stepped::Lives, "shrinking");
        assert!((effect.look(&kind, &look).0 - 4.0).abs() < 1.0e-3, "half");
        assert_eq!(effect.step(&kind, &look, 1000.0, None), Stepped::Lives, "to a tenth");
        assert_eq!(effect.look(&kind, &look).0, 8.0 * HURRICANE_LEAST, "a tenth");
        assert_eq!(effect.step(&kind, &look, 1.0, None), Stepped::Ends, "then gone");
    }

    /// A pulse wave stands at its full strength, drops back from it when its unit is hurt to its
    /// least, an update at a time, and grows again; it ends with its unit.
    #[test]
    fn a_pulse_wave_beats_when_its_unit_is_hurt() {
        let look = UnitLook::read(Sort::Pulse, [0.25, 0.5, 1.0, 0.0, 0.0, 0.0], None, [0, 0]);
        let kind = ModelKind {
            graphic: 792,
            radius_start: 0.0,
            radius: 0.5,
            lifetime_milliseconds: 90_000,
            height: 1.0,
            alpha_above: 0,
            look: Look::OnUnit(look),
        };
        let now = |hit_points| Now { place: [1.0, 2.0, 3.0], hit_points };
        let mut wave = Attached::new(157, &look, (1, now(100)), Spinners::NONE);
        let mut sides = [0.0f32; 7];
        for (side, hit_points) in sides.iter_mut().zip([100, 90, 90, 90, 90, 90, 90]) {
            assert_eq!(wave.step(&kind, &look, 50.0, Some(now(hit_points))), Stepped::Lives);
            *side = wave.look(&kind, &look).0;
        }
        assert_eq!(sides, [0.5, 0.5, 0.375, 0.25, 0.375, 0.5, 0.5]);
        assert_eq!(wave.step(&kind, &look, 50.0, Some(now(0))), Stepped::Ends, "its unit dead");
    }
}
