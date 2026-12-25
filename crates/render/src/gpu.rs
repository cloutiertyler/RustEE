//! The command list lowered for a programmable GPU, the same for every GPU API: what a draw's
//! state becomes as shader constants and fixed pipeline settings. OpenGL and Metal execute it
//! (`crates/app/src/device.rs`), each with a vertex and a fragment shader that reproduce the
//! fixed-function pipeline the original drew with (`notes/rendering.md` 6, 7, 12.1): the
//! transform, vertex lighting and fog in the vertex stage; texture stage 0, the alpha test and
//! fog's mix in the fragment stage; blending, depth and culling as pipeline settings.
//!
//! Conventions the shaders follow, so that a GPU frame lines up with the software one:
//!
//! - Matrices go as their four rows (`math::Matrix` is row by row for column vectors), so a
//!   shader takes `dot(row, v)` and needs no transpose.
//! - Direct3D 7 samples pixel centres at integer coordinates; GPUs sample at half-integers.
//!   The vertex stage maps each position to pixels with the rasterizer's own arithmetic (in its
//!   order, from [`SIZE`]) and moves it half a pixel right and down to line them up.
//! - Which triangle a pixel on a shared edge or corner belongs to is Direct3D's top-left rule.
//!   A GPU applies the same rule in its own raster space, which OpenGL's window turns upside
//!   down: so the GPU draws the frame upside down (row 0 at the bottom of its framebuffer),
//!   where its rule is the rasterizer's, and the frame is turned the right way up when shown.
//!   Metal's window space is Direct3D's, rows downward, so it draws the frame the right way up.
//! - A position within [`SNAP`] of a pixel centre is put [`NUDGE`] to the side the rasterizer
//!   has it on (or on the centre, where it has it exactly there), so that the GPU's sub-pixel
//!   snapping cannot carry it across and give an edge's pixel to the other triangle.
//! - Depth is Direct3D's `0 ≤ z ≤ w`; OpenGL's clip depth is `−w ≤ z ≤ w`, so its vertex stage
//!   writes `2z − w`, and the viewport's depth range maps it back. Metal's is Direct3D's already.
//! - Colours and texels are `0xAARRGGBB` words, which little-endian bytes lay out as B, G, R,
//!   A: shaders read them as four normalized bytes and swizzle (`.zyxw`).

use crate::command::{Ground, Viewport};
use crate::raster::{Address, Blend, Compare, Cull, Depth, Filter, Source, State, Transform};

/// How near a pixel centre a position must be, in pixels, to be put to its side ([`NUDGE`]).
pub const SNAP: f32 = 1.0 / 512.0;
/// How far from the centre such a position is put: two steps of the finest sub-pixel grid GPUs
/// snap to (Direct3D 10's eight bits), so that snapping keeps it on its side.
pub const NUDGE: f32 = 1.0 / 128.0;
const _: () = assert!(SNAP < NUDGE, "a nudge leaves the snapping band");
/// How far a GPU that decides coverage in its fragment stage, as the rasterizer does, moves
/// each edge of a triangle out, in pixels, so that it reaches every pixel the rasterizer could
/// give the triangle: a few steps of the finest sub-pixel grid GPUs snap to.
pub const REACH: f32 = 1.0 / 32.0;
/// The most a corner moves for it, where a sharp corner's edges meet far out.
pub const REACH_MAX: f32 = 0.5;
const _: () = assert!(NUDGE < REACH && REACH < REACH_MAX, "past the snapping, within a pixel");

/// The vertex stage's constants, as four-float vectors.
pub const VERTEX_VECTORS: usize = 19;
/// The fragment stage's constants: few, for the smallest GPUs (OpenGL ES 2.0 promises 16).
pub const FRAGMENT_VECTORS: usize = 4;

/// Vertex constants: the camera transform's rows, the projection's rows, then one vector each.
pub const WORLD_VIEW: usize = 0;
pub const PROJECTION: usize = 4;
/// `[1 / width, 1 / height, screen, quads]`: `screen` 1 when positions are pixels (2D lines and
/// points, the interface's quads) rather than world positions; `quads` 1 for the interface's
/// quads, whose corners may carry software's picture mapping (`crates/app/src/device.rs`'s
/// `push_quad`), which `lower` leaves 0 for the caller to set.
pub const PIXEL: usize = 8;
/// `[on, start, end, 0]`.
pub const FOG: usize = 9;
/// `[on, vertex colour, sun, 0]`, then the ambient, the sun's direction and colour, and the
/// material (`raster::Lighting`).
pub const LIGHTING: usize = 10;
pub const AMBIENT: usize = 11;
pub const SUN_DIRECTION: usize = 12;
pub const SUN_COLOUR: usize = 13;
pub const MATERIAL: usize = 14;
/// `[width, height, nearest depth, farthest depth]`: the frame's size and the viewport's depth
/// range, for reproducing the rasterizer's own mapping of clip space to pixels and depth
/// (`raster::to_screen`) in the vertex stage.
pub const SIZE: usize = 15;
/// A ground mesh's treatment (`command::Ground`): `[phase, amplitude, below, on]` for the
/// shore's wave, then `[1 / points a row, 1 / rows, on, 0]` for the fog of war's light map,
/// which the vertex stage samples at the vertex's grid point (texture unit 1).
pub const GROUND_WAVE: usize = 16;
pub const GROUND_LIGHT: usize = 17;
/// A tweened mesh's blend (`command::Tween`): `[fraction, on, 0, 0]`; the next frame's
/// positions and normals come from a second vertex stream, which a draw without a tween points
/// at its own vertices.
pub const TWEEN: usize = 18;
const _: () = assert!(TWEEN < VERTEX_VECTORS, "the vertex constants fit");
const _: () = assert!(GROUND_LIGHT < TWEEN, "each constant its own vector");
const _: () = assert!(SIZE < GROUND_WAVE, "each constant its own vector");
const _: () = assert!(MATERIAL < SIZE, "each constant its own vector");

/// Fragment constants: the fog's colour (`[r, g, b, on]`); the texture stage (`[colour source,
/// alpha source, alpha reference or −1 for none, textured]`, sources 0 diffuse, 1 texture, 2
/// modulate); the level of detail and sampling (`[bias for a level a pixel, bias, mipmapped (1
/// the nearest level, 2 two levels blended), sampling]`: a backend that can pick the rasterizer's level a triangle adds the bias itself;
/// one that picks a level a pixel takes the first, half a level back). The sampling code is
/// [`sampling`]'s, plus [`SAMPLE_LEVEL_STEP`] times the texture's last mip level, which the
/// device adds when it binds the texture.
pub const FOG_COLOUR: usize = 0;
pub const STAGE: usize = 1;
pub const LOD: usize = 2;
/// `[blending, culling, 0, 0]`: blending 0 off, 1 alpha, 2 additive, for a shader that rounds its
/// colour to the rasterizer's bytes where nothing blends after it; culling 0 none, 1 what has a
/// positive area (`raster::fill`'s `Cull::Clockwise`), 2 a negative one, for a shader that culls
/// the triangles it clips itself.
pub const BLEND: usize = 3;
const _: () = assert!(BLEND < FRAGMENT_VECTORS, "the fragment constants fit");
const _: () = assert!(LOD < BLEND, "each constant its own vector");

/// How a draw's colour meets the target's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blending {
    Off,
    /// `source · a + destination · (1 − a)`.
    Alpha,
    /// `source · a + destination`.
    Additive,
}

/// Which screen winding a draw drops, as seen on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Culling {
    Off,
    Clockwise,
    CounterClockwise,
}

/// The fixed settings of a draw's pipeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pipeline {
    pub blending: Blending,
    pub depth_test: bool,
    pub depth_write: bool,
    /// Less-or-equal, or less.
    pub less_equal: bool,
    pub culling: Culling,
    pub depth_range: (f32, f32),
}

/// How the draw's texture is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sampler {
    pub address: Address,
    pub linear: bool,
    /// Sample the nearest mip level (`MIPFILTER` point), or only the largest.
    pub mipmaps: bool,
    /// Blend the two levels around (`MIPFILTER` linear).
    pub blended: bool,
}

/// A draw's state lowered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lowered {
    pub vertex: [[f32; 4]; VERTEX_VECTORS],
    pub fragment: [[f32; 4]; FRAGMENT_VECTORS],
    pub pipeline: Pipeline,
    pub sampler: Sampler,
}

fn channels(colour: u32) -> [f32; 4] {
    let byte =
        |shift: u32| f32::from(u8::try_from(colour >> shift & 0xff).expect("a byte")) / 255.0;
    let made = [byte(16), byte(8), byte(0), byte(24)];
    assert!(made.iter().all(|c| (0.0..=1.0).contains(c)), "channels are fractions");
    assert!(colour != 0xffff_ffff || made == [1.0; 4], "white is ones");
    made
}

/// The sampling code's bit for the nearest texel rather than bilinear filtering.
pub const SAMPLE_POINT: u32 = 4;
/// The sampling code's step for each mip level past the first the bound texture has.
pub const SAMPLE_LEVEL_STEP: u32 = 8;
const _: () = assert!(SAMPLE_POINT > 3 && SAMPLE_LEVEL_STEP > SAMPLE_POINT, "fields apart");

/// How a shader that can fetch single texels samples the texture as the rasterizer does
/// (`raster::sample`), for the fragment constants' [`LOD`]: the address mode (1 wrap, 2 clamp,
/// 3 mirror), plus [`SAMPLE_POINT`] for the nearest texel. Hardware filtering weighs texels by
/// a few bits of fraction and rounds each step to its own precision, which leaves magnified
/// textures a level apart from the rasterizer's single precision on about half their pixels;
/// filtering in the shader from the four texels, in the rasterizer's order, does not.
fn sampling(state: &State) -> f32 {
    let address = match state.address {
        Address::Wrap => 1,
        Address::Clamp => 2,
        Address::Mirror => 3,
    };
    let point = if state.filter == Filter::Point { SAMPLE_POINT } else { 0 };
    let code = address + point;
    assert!((1..SAMPLE_LEVEL_STEP).contains(&code), "below the level field");
    assert_eq!(code & 3, address, "the address in the low bits");
    #[allow(clippy::cast_precision_loss, reason = "a code under 8")]
    let made = code as f32;
    made
}

fn source(source: Source) -> f32 {
    let code = match source {
        Source::Diffuse => 0.0,
        Source::Texture => 1.0,
        Source::Modulate => 2.0,
    };
    assert!((0.0..=2.0).contains(&code), "one of the three codes the shader knows");
    assert!(code != 0.0 || source == Source::Diffuse, "0 is diffuse alone");
    code
}

fn on(flag: bool) -> f32 {
    let value = if flag { 1.0 } else { 0.0 };
    assert!(value == 0.0 || value == 1.0, "a flag the shader tests against 0.5");
    assert_eq!(value > 0.5, flag, "read back as given");
    value
}

/// Lowers `state` and `transform` for a draw into `viewport`'s whole frame; `screen` for 2D
/// lines and points, whose positions are pixels; `textured` when a texture is bound.
pub fn lower(
    state: &State,
    transform: &Transform,
    viewport: Viewport,
    (screen, textured): (bool, bool),
) -> Lowered {
    assert!(viewport.width > 0 && viewport.height > 0, "a frame with pixels");
    assert!(state.depth_range.0 <= state.depth_range.1, "a depth range runs upward");
    assert!(!screen || state.lighting.is_none(), "2D points are not lit");
    let mut vertex = [[0.0f32; 4]; VERTEX_VECTORS];
    for row in 0..4 {
        vertex[WORLD_VIEW + row].copy_from_slice(&transform.world_view.0[row * 4..row * 4 + 4]);
        vertex[PROJECTION + row].copy_from_slice(&transform.projection.0[row * 4..row * 4 + 4]);
    }
    #[allow(clippy::cast_precision_loss, reason = "frames are at most 4096 wide")]
    let (width, height) = (viewport.width as f32, viewport.height as f32);
    vertex[PIXEL] = [1.0 / width, 1.0 / height, on(screen), 0.0];
    vertex[SIZE] = [width, height, state.depth_range.0, state.depth_range.1];
    if let Some(fog) = state.fog {
        vertex[FOG] = [1.0, fog.start, fog.end, 0.0];
    }
    if let Some(lighting) = state.lighting {
        let (direction, colour) = lighting.sun.unwrap_or(([0.0; 3], [0.0; 3]));
        vertex[LIGHTING] = [1.0, on(lighting.vertex_colour), on(lighting.sun.is_some()), 0.0];
        vertex[AMBIENT] = [lighting.ambient[0], lighting.ambient[1], lighting.ambient[2], 0.0];
        vertex[SUN_DIRECTION] = [direction[0], direction[1], direction[2], 0.0];
        vertex[SUN_COLOUR] = [colour[0], colour[1], colour[2], 0.0];
        vertex[MATERIAL] = lighting.material;
    }
    let mut fragment = [[0.0f32; 4]; FRAGMENT_VECTORS];
    if let Some(fog) = state.fog {
        let [r, g, b, _] = channels(fog.colour);
        fragment[FOG_COLOUR] = [r, g, b, 1.0];
    }
    let reference = state.alpha_above.map_or(-1.0, f32::from);
    fragment[STAGE] = [source(state.colour), source(state.alpha), reference, on(textured)];
    // The software backend picks the level `floor(log₂ ρ) + bias` per triangle; GPUs pick the
    // nearest, `round(log₂ ρ + bias)` per pixel: half a level less lines the two up.
    let bias = state.mip_bias - 0.5;
    let levels = state.mip_bias;
    fragment[LOD] = match (state.mip, state.mip_linear) {
        (true, false) => [bias, levels, 1.0, 0.0],
        // Both blend the levels around `log₂ ρ + bias`: no half level to make up.
        (true, true) => [levels, levels, 2.0, 0.0],
        (false, _) => [0.0; 4],
    };
    fragment[LOD][3] = if textured { sampling(state) } else { 0.0 };
    fragment[BLEND][0] = match state.blend {
        Blend::Opaque => 0.0,
        Blend::Alpha => 1.0,
        Blend::Additive => 2.0,
    };
    fragment[BLEND][1] = match state.cull {
        Cull::None => 0.0,
        Cull::Clockwise => 1.0,
        Cull::CounterClockwise => 2.0,
    };
    let lowered = Lowered { vertex, fragment, pipeline: pipeline(state), sampler: sampler(state) };
    assert!(lowered.vertex.iter().flatten().all(|v| v.is_finite()) || !finite(transform));
    assert!(state.fog.is_some() == (lowered.vertex[FOG][0] == 1.0), "fog on when the state has it");
    lowered
}

/// Writes a ground mesh's treatment into a draw's lowered vertex constants ([`GROUND_WAVE`],
/// [`GROUND_LIGHT`]); `None` leaves them off.
pub fn lower_ground(lowered: &mut Lowered, ground: Option<&Ground<'_>>) {
    lowered.vertex[GROUND_WAVE] = [0.0; 4];
    lowered.vertex[GROUND_LIGHT] = [0.0; 4];
    let Some(ground) = ground else { return };
    let [phase, amplitude, below] = ground.wave;
    assert!(phase.is_finite() && amplitude.is_finite(), "a finite wave");
    assert!(!below.is_nan(), "a line to compare heights with");
    lowered.vertex[GROUND_WAVE] = [phase, amplitude, below, 1.0];
    if let Some(light) = ground.light {
        assert!(light.width > 0 && light.height > 0, "a light map with points");
        #[allow(clippy::cast_precision_loss, reason = "a map's grid points")]
        let (width, height) = (light.width as f32, light.height as f32);
        lowered.vertex[GROUND_LIGHT] = [1.0 / width, 1.0 / height, 1.0, 0.0];
    }
    assert!(lowered.vertex[GROUND_WAVE][3] == 1.0, "the wave on for a ground");
    assert_eq!(lowered.vertex[GROUND_LIGHT][2] == 1.0, ground.light.is_some(), "light when given");
}

/// Writes a tweened mesh's fraction into a draw's lowered vertex constants ([`TWEEN`]); `None`
/// leaves the tween off.
pub fn lower_tween(lowered: &mut Lowered, fraction: Option<f32>) {
    lowered.vertex[TWEEN] = [0.0; 4];
    let Some(fraction) = fraction else { return };
    assert!((0.0..=1.0).contains(&fraction), "a share of the way");
    lowered.vertex[TWEEN] = [fraction, 1.0, 0.0, 0.0];
    assert_eq!(lowered.vertex[TWEEN][1], 1.0, "on when given");
}

fn finite(transform: &Transform) -> bool {
    let finite =
        transform.world_view.0.iter().chain(&transform.projection.0).all(|v| v.is_finite());
    assert!(!finite || transform.world_view.0[15].is_finite(), "every entry, the last too");
    assert!(transform.projection.0.len() == 16, "a 4 x 4 matrix");
    finite
}

fn pipeline(state: &State) -> Pipeline {
    let made = Pipeline {
        blending: match state.blend {
            Blend::Opaque => Blending::Off,
            Blend::Alpha => Blending::Alpha,
            Blend::Additive => Blending::Additive,
        },
        depth_test: state.depth != Depth::Off,
        depth_write: state.depth == Depth::TestWrite,
        less_equal: state.compare == Compare::LessEqual,
        culling: match state.cull {
            Cull::None => Culling::Off,
            Cull::Clockwise => Culling::Clockwise,
            Cull::CounterClockwise => Culling::CounterClockwise,
        },
        depth_range: state.depth_range,
    };
    assert!(!made.depth_write || made.depth_test, "Direct3D writes depth only when it tests");
    assert!(made.depth_range.0 <= made.depth_range.1, "a depth range runs upward");
    assert_eq!(made.blending == Blending::Off, state.blend == Blend::Opaque, "opaque, no blend");
    assert_eq!(made.culling == Culling::Off, state.cull == Cull::None, "no culling, none");
    made
}

fn sampler(state: &State) -> Sampler {
    let made = Sampler {
        address: state.address,
        linear: state.filter == Filter::Bilinear,
        mipmaps: state.mip,
        blended: state.mip && state.mip_linear,
    };
    assert_eq!(made.mipmaps, state.mip, "mipmaps when the state asks");
    assert_eq!(made.address, state.address, "the address mode kept");
    assert_eq!(made.linear, state.filter == Filter::Bilinear, "the filter kept");
    made
}

#[cfg(test)]
mod tests {
    use super::{Blending, Culling, FOG, FOG_COLOUR, LOD, PIXEL, STAGE, lower};
    use crate::command::{START_TRANSFORM, Viewport};
    use crate::raster::{Blend, Cull, Depth, Fog, State};

    /// The usual state lowers to an opaque, depth-tested, clockwise-culled draw with no fog,
    /// texture times diffuse, alpha above 0; fog, blending and a mip bias carry through.
    #[test]
    fn states_lower_to_constants_and_settings() {
        let usual =
            lower(&State::USUAL, &START_TRANSFORM, Viewport::whole(800, 600), (false, true));
        assert_eq!(usual.pipeline.blending, Blending::Off);
        assert!(
            usual.pipeline.depth_test && usual.pipeline.depth_write && usual.pipeline.less_equal
        );
        assert_eq!(usual.pipeline.culling, Culling::Clockwise);
        assert_eq!(usual.vertex[FOG], [0.0; 4], "no fog");
        assert_eq!(usual.fragment[STAGE], [2.0, 2.0, 0.0, 1.0], "modulate, alpha above 0");
        assert_eq!(usual.fragment[super::BLEND], [0.0, 1.0, 0.0, 0.0], "opaque, clockwise culled");
        assert_eq!(usual.vertex[PIXEL], [1.0 / 800.0, 1.0 / 600.0, 0.0, 0.0]);
        assert_eq!(usual.vertex[super::SIZE], [800.0, 600.0, 0.0, 1.0], "the size, the range");
        let fog = Fog { colour: 0xff80_4020, start: 10.0, end: 20.0 };
        let state = State {
            blend: Blend::Additive,
            depth: Depth::Test,
            cull: Cull::None,
            fog: Some(fog),
            mip: true,
            mip_bias: -1.0,
            alpha_above: None,
            ..State::USUAL
        };
        let lowered = lower(&state, &START_TRANSFORM, Viewport::whole(8, 8), (false, false));
        assert_eq!(lowered.pipeline.blending, Blending::Additive);
        assert!(lowered.pipeline.depth_test && !lowered.pipeline.depth_write);
        assert_eq!(lowered.pipeline.culling, Culling::Off);
        assert_eq!(lowered.vertex[FOG], [1.0, 10.0, 20.0, 0.0]);
        assert_eq!(lowered.fragment[FOG_COLOUR][3], 1.0, "fog on");
        assert_eq!(lowered.fragment[STAGE][2], -1.0, "no alpha test");
        assert_eq!(lowered.fragment[LOD], [-1.5, -1.0, 1.0, 0.0], "a level a pixel or a triangle");
        assert_eq!(usual.fragment[LOD], [0.0, 0.0, 0.0, 1.0], "no mipmaps; bilinear, wrapped");
        let nearest = State { filter: crate::raster::Filter::Point, ..State::USUAL };
        let clamped = State { address: crate::raster::Address::Clamp, ..nearest };
        let lowered = lower(&clamped, &START_TRANSFORM, Viewport::whole(8, 8), (false, true));
        assert_eq!(lowered.fragment[LOD][3], 6.0, "the nearest texel, clamped");
    }
}
