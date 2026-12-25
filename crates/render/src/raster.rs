//! Triangle rasterization with the fixed-function state the original used (`notes/rendering.md`
//! 12.1): clipping to the near and far planes, the viewport and its depth range, culling in
//! screen space, pixel centres at integer coordinates as Direct3D 7 samples them with a top-left
//! fill rule, perspective-correct colour and texture coordinates, texture stage 0, alpha test,
//! depth test and write, linear vertex fog, and three blend modes.

use crate::math::Matrix;

/// The largest target side, a bound on every pixel loop.
pub const SIDE_MAX: u32 = 4096;
/// Vertices a clipped triangle can become: three, plus one per clipping plane.
const CLIPPED_MAX: usize = 5;

/// One vertex in the original's single format (FVF `0x152`): position, normal, colour, UV.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// `0xAARRGGBB`.
    pub colour: u32,
    pub uv: [f32; 2],
}

/// A colour and depth target: a frame `width × height` pixels, of which the buffers hold the
/// band of `rows` rows from row `top`, row by row from the top (the whole frame by
/// [`Target::new`]). The viewport always maps to the whole frame, so a pixel comes out the same
/// whichever band holds it: a frame can be drawn as strips, each on its own, and the strips put
/// together are the frame drawn whole.
#[derive(Debug)]
pub struct Target<'a> {
    pub width: u32,
    pub height: u32,
    pub top: u32,
    pub rows: u32,
    /// `0x00RRGGBB`.
    pub colour: &'a mut [u32],
    pub depth: &'a mut [f32],
}

impl<'a> Target<'a> {
    /// The whole frame.
    pub fn new(width: u32, height: u32, colour: &'a mut [u32], depth: &'a mut [f32]) -> Target<'a> {
        let target = Target::band((width, height), (0, height), colour, depth);
        assert_eq!(target.top, 0, "from the top");
        assert_eq!(target.rows, height, "every row");
        target
    }

    /// The band of `rows` rows from `top` of a `width × height` frame; `colour` and `depth`
    /// hold exactly those rows.
    pub fn band(
        (width, height): (u32, u32),
        (top, rows): (u32, u32),
        colour: &'a mut [u32],
        depth: &'a mut [f32],
    ) -> Target<'a> {
        assert!(width <= SIDE_MAX && height <= SIDE_MAX, "a bounded frame");
        assert!(top.checked_add(rows).is_some_and(|end| end <= height), "a band of the frame");
        assert_eq!(colour.len() as u64, u64::from(width) * u64::from(rows), "the band's pixels");
        assert_eq!(depth.len(), colour.len(), "a depth per pixel");
        Target { width, height, top, rows, colour, depth }
    }

    /// The frame and band this target holds, as a command list is recorded for it.
    pub fn viewport(&self) -> crate::command::Viewport {
        let viewport =
            crate::command::Viewport::band((self.width, self.height), (self.top, self.rows));
        assert_eq!(viewport.top + viewport.rows, self.top + self.rows, "the same band");
        assert_eq!(self.colour.len() as u64, u64::from(self.width) * u64::from(self.rows));
        viewport
    }

    /// The buffer index of frame pixel `(px, py)`, if the band holds it.
    fn index(&self, (px, py): (i32, i32)) -> Option<usize> {
        let x = u32::try_from(px).ok().filter(|x| *x < self.width)?;
        let y = u32::try_from(py).ok().filter(|y| (self.top..self.top + self.rows).contains(y))?;
        assert!(y >= self.top && y - self.top < self.rows, "a row of the band");
        let index = crate::index(y - self.top) * crate::index(self.width) + crate::index(x);
        assert!(index < self.colour.len(), "inside the band");
        Some(index)
    }
}

/// A texture: `0xAARRGGBB` texels, row by row from the top.
#[derive(Clone, Copy, Debug)]
pub struct Texture<'a> {
    pub width: u32,
    pub height: u32,
    pub texels: &'a [u32],
    /// Its smaller mip levels, largest first (each half the one before); empty for none.
    pub levels: &'a [Texture<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    /// The source replaces the destination.
    Opaque,
    /// `source · a + destination · (1 − a)`.
    Alpha,
    /// `source · a + destination`.
    Additive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Off,
    /// Test, no write.
    Test,
    TestWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Less,
    LessEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    None,
    /// Drop triangles that wind clockwise on screen (the engine's back faces, 9.1).
    Clockwise,
    CounterClockwise,
}

/// Where a colour or alpha comes from (texture stage 0's three operations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Diffuse,
    Texture,
    Modulate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    Wrap,
    Mirror,
    Clamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Point,
    Bilinear,
}

/// Linear fog by camera depth: `f = (end − d) / (end − start)`, clamped at each pixel, then
/// `colour · f + fog · (1 − f)` after texturing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub colour: u32,
    pub start: f32,
    pub end: f32,
}

/// Direct3D 7's fixed-function vertex lighting as the game uses it (`notes/rendering.md` 6):
/// the global ambient, at most one directional light, and a material whose diffuse and ambient
/// colours are the same. Each vertex's colour becomes `ambient × material + max(0, N·−D) ×
/// light × material`, clamped to 1, with N the normal carried into camera space and renormalized
/// (`NORMALIZENORMALS`); its alpha is the material's. Specular and emissive are black. With
/// `vertex_colour` (colour source "vertex") the vertex's own colour and alpha stand in for the
/// material. The lit colours are then interpolated across the triangle (Gouraud).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// The global ambient (`D3DRENDERSTATE_AMBIENT`), red, green, blue in 0..1.
    pub ambient: [f32; 3],
    /// The directional light: the direction its light travels, in the camera space the draw's
    /// `world_view` produces (any length), and its diffuse colour. `None` for none.
    pub sun: Option<([f32; 3], [f32; 3])>,
    /// The material's diffuse (and ambient) colour and its alpha.
    pub material: [f32; 4],
    /// Colour source "vertex": the vertex's colour replaces the material's.
    pub vertex_colour: bool,
}

impl Lighting {
    /// The lit colour of a vertex with camera-space normal `normal` and colour `vertex` (rgba,
    /// 0..1).
    fn shade(&self, normal: [f32; 3], vertex: [f32; 4]) -> [f32; 4] {
        let material = if self.vertex_colour { vertex } else { self.material };
        let length_squared = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
        let facing = match self.sun {
            // A zero normal faces nothing: only the ambient reaches it.
            Some((direction, _)) if length_squared > 0.0 => {
                let size = direction[0] * direction[0]
                    + direction[1] * direction[1]
                    + direction[2] * direction[2];
                let dot = -(normal[0] * direction[0]
                    + normal[1] * direction[1]
                    + normal[2] * direction[2]);
                if size > 0.0 { (dot / sqrt(length_squared * size)).max(0.0) } else { 0.0 }
            }
            _ => 0.0,
        };
        let light = self.sun.map_or([0.0; 3], |(_, colour)| colour);
        let lit: [f32; 4] = core::array::from_fn(|i| {
            if i == 3 {
                material[3].clamp(0.0, 1.0)
            } else {
                ((self.ambient[i] + facing * light[i]) * material[i]).clamp(0.0, 1.0)
            }
        });
        assert!((0.0..=1.0).contains(&facing), "a cosine, never negative");
        assert!(self.sun.is_some() || facing == 0.0, "no light, no direct part");
        lit
    }
}

/// The square root by Newton's method from a bit-level first guess: `no_std` has no `sqrt`, and
/// a fixed number of steps keeps it deterministic and bounded. Exact enough for unit vectors.
fn sqrt(value: f32) -> f32 {
    assert!(value >= 0.0, "a root of a non-negative number");
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let mut root = f32::from_bits((value.to_bits() >> 1) + 0x1fbd_1df5);
    for _ in 0..4 {
        root = 0.5 * (root + value / root);
    }
    assert!(root > 0.0, "a positive root of a positive number");
    assert!((root * root - value).abs() <= value * 1.0e-5, "the root squares back");
    root
}

/// The state one draw uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub blend: Blend,
    pub depth: Depth,
    pub compare: Compare,
    /// Alpha test: keep pixels whose alpha is greater than this; `None` keeps all.
    pub alpha_above: Option<u8>,
    pub cull: Cull,
    pub colour: Source,
    pub alpha: Source,
    pub address: Address,
    pub filter: Filter,
    pub fog: Option<Fog>,
    /// The viewport's depth range, `[minimum, maximum]`.
    pub depth_range: (f32, f32),
    /// Mipmapping with the nearest level (`MIPFILTER` point), and its bias in levels
    /// (`MIPMAPLODBIAS`, to a quarter of a level; the game draws terrain with −1, most models
    /// too and some ships with −0.5).
    pub mip: bool,
    /// The two levels around the triangle's own blended rather than the nearest one
    /// (`MIPFILTER` linear, the "Trilinear Filter" option, `DAT_00919459`); needs `mip`.
    pub mip_linear: bool,
    pub mip_bias: f32,
    /// Vertex lighting (`D3DRENDERSTATE_LIGHTING`), or `None` to take the vertices' colours
    /// as they are.
    pub lighting: Option<Lighting>,
}

impl State {
    /// The game's usual state: opaque, depth test and write less-or-equal, alpha above 0,
    /// clockwise culling, texture times diffuse, bilinear, wrap, no fog, depth 0..1.
    pub const USUAL: State = State {
        blend: Blend::Opaque,
        depth: Depth::TestWrite,
        compare: Compare::LessEqual,
        alpha_above: Some(0),
        cull: Cull::Clockwise,
        colour: Source::Modulate,
        alpha: Source::Modulate,
        address: Address::Wrap,
        filter: Filter::Bilinear,
        fog: None,
        depth_range: (0.0, 1.0),
        mip: false,
        mip_linear: false,
        mip_bias: 0.0,
        lighting: None,
    };
}

/// A vertex after the transform: clip position, the fog factor at it, and its attributes as
/// floats (colour and alpha 0..1). The factor is reckoned at the vertex and clamped only at each
/// pixel, so a long triangle is fogged by each pixel's own depth, as a picture of NeoEE shows
/// (`notes/rendering.md` 7), and not between its corners' clamped factors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Clip {
    position: [f32; 4],
    fog: f32,
    rgba: [f32; 4],
    uv: [f32; 2],
}

#[inline]
fn channels(colour: u32) -> [f32; 4] {
    let byte = |shift: u32| {
        f32::from(u8::try_from(colour >> shift & 0xff).expect("a byte")) * (1.0 / 255.0)
    };
    // A byte times 1/255 lies in 0..=1, so the hot path that converts every texel need not
    // check each one.
    [byte(16), byte(8), byte(0), byte(24)]
}

fn lerp_clip(a: &Clip, b: &Clip, t: f32) -> Clip {
    assert!((0.0..=1.0).contains(&t), "between the two");
    let mix = |x: f32, y: f32| x + (y - x) * t;
    let mut out = Clip { fog: mix(a.fog, b.fog), ..Clip::default() };
    for i in 0..4 {
        out.position[i] = mix(a.position[i], b.position[i]);
        out.rgba[i] = mix(a.rgba[i], b.rgba[i]);
    }
    out.uv = [mix(a.uv[0], b.uv[0]), mix(a.uv[1], b.uv[1])];
    assert!(t != 0.0 || out.position == a.position, "t = 0 is the first");
    out
}

/// Clips a polygon against `0 ≤ z` (near) and `z ≤ w` (far), Sutherland–Hodgman, into `out`.
fn clip(polygon: &[Clip], out: &mut [Clip; CLIPPED_MAX]) -> usize {
    assert!(polygon.len() <= CLIPPED_MAX);
    // A polygon wholly between the planes, nearly every one, comes out as it went in: each
    // plane's pass below would keep every corner in order and make none.
    let inside = |c: &Clip| c.position[2] >= 0.0 && c.position[3] - c.position[2] >= 0.0;
    if polygon.iter().all(inside) {
        out[..polygon.len()].copy_from_slice(polygon);
        assert!(polygon.is_empty() || polygon.len() >= 3, "nothing, or a polygon");
        return polygon.len();
    }
    let mut current = [Clip::default(); CLIPPED_MAX];
    let mut count = polygon.len();
    current[..count].copy_from_slice(polygon);
    let planes: [fn(&Clip) -> f32; 2] = [|c| c.position[2], |c| c.position[3] - c.position[2]];
    for distance in planes {
        let mut next = [Clip::default(); CLIPPED_MAX];
        let mut kept = 0usize;
        for i in 0..count {
            let (a, b) = (&current[i], &current[(i + 1) % count]);
            let (da, db) = (distance(a), distance(b));
            if da >= 0.0 && kept < CLIPPED_MAX {
                next[kept] = *a;
                kept += 1;
            }
            if (da >= 0.0) != (db >= 0.0) && kept < CLIPPED_MAX {
                next[kept] = lerp_clip(a, b, da / (da - db));
                kept += 1;
            }
        }
        (current, count) = (next, kept);
    }
    out[..count].copy_from_slice(&current[..count]);
    assert!(count <= CLIPPED_MAX);
    assert!(count == 0 || count >= 3, "nothing, or a polygon");
    assert!(
        out[..count].iter().all(|c| c.position[3] >= 0.0 || c.position[2] < 0.0),
        "clipped corners face the camera"
    );
    count
}

/// A vertex on screen: pixel position, depth after the range, `1/w`, and its attributes over
/// `w`, ready for perspective-correct interpolation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Screen {
    x: f32,
    y: f32,
    z: f32,
    inverse_w: f32,
    /// Fog factor, red, green, blue, alpha, u, v; each over w.
    over_w: [f32; 7],
}

fn to_screen(c: &Clip, target: &Target<'_>, state: &State) -> Screen {
    let w = c.position[3];
    assert!(w > 0.0, "clipping keeps w positive");
    let inverse_w = 1.0 / w;
    #[allow(clippy::cast_precision_loss, reason = "targets are at most 4096 wide")]
    let (width, height) = (target.width as f32, target.height as f32);
    let (minimum, maximum) = state.depth_range;
    let attributes = [c.fog, c.rgba[0], c.rgba[1], c.rgba[2], c.rgba[3], c.uv[0], c.uv[1]];
    let screen = Screen {
        x: (c.position[0] * inverse_w + 1.0) * 0.5 * width,
        y: (1.0 - c.position[1] * inverse_w) * 0.5 * height,
        z: minimum + c.position[2] * inverse_w * (maximum - minimum),
        inverse_w,
        over_w: attributes.map(|a| a * inverse_w),
    };
    assert!(screen.inverse_w.is_finite());
    assert!(screen.inverse_w > 0.0, "in front of the camera");
    assert!(screen.z.is_finite() && screen.x.is_finite() && screen.y.is_finite());
    screen
}

/// `value` floored to an integer; values are pixel and texel positions, well inside `i32`.
#[inline]
fn floor(value: f32) -> i32 {
    assert!(value.abs() < 1.0e9, "positions stay small");
    #[allow(clippy::cast_possible_truncation, reason = "checked small")]
    let truncated = value as i32;
    #[allow(clippy::cast_precision_loss, reason = "checked small")]
    let adjusted = if (truncated as f32) > value { truncated - 1 } else { truncated };
    adjusted
}

/// The column or row `coordinate` reads of a texture `size` texels across, by the address mode.
/// Inlined, and with no assertion: this runs for every texel fetched. `draw_triangles` checks
/// once a draw that the texture has texels and is at most [`SIDE_MAX`] across.
#[inline(always)]
fn address(coordinate: i32, size: u32, mode: Address) -> u32 {
    #[allow(clippy::cast_possible_wrap, reason = "textures are at most SIDE_MAX across")]
    let n = size as i32;
    // A side that is a power of two wraps by its low bits, which equal `rem_euclid` for every
    // coordinate, negative ones too (two's complement), without an integer division.
    let power = size.is_power_of_two();
    // Each mode computes only its own mapping: this runs for every texel fetched.
    let mapped = match mode {
        Address::Wrap if power => coordinate & (n - 1),
        Address::Wrap => coordinate.rem_euclid(n),
        Address::Clamp => coordinate.clamp(0, n - 1),
        Address::Mirror => {
            let period =
                if power { coordinate & (2 * n - 1) } else { coordinate.rem_euclid(2 * n) };
            if period < n { period } else { 2 * n - 1 - period }
        }
    };
    // Every mode maps into 0..n, so the cast keeps it; the texel's index is still bounds
    // checked where it is read. No assertion here: this runs for every texel fetched.
    #[allow(clippy::cast_sign_loss, reason = "each mode maps into 0..n")]
    let mapped = mapped as u32;
    mapped
}

/// The texel colour at `(u, v)`, as floats 0..1, point or bilinear.
#[inline]
fn sample(texture: &Texture<'_>, u: f32, v: f32, state: &State) -> [f32; 4] {
    #[allow(clippy::cast_precision_loss, reason = "textures are small")]
    let (x, y) = (u * texture.width as f32 - 0.5, v * texture.height as f32 - 0.5);
    // A texel by its addressed column and row.
    let texel = |ax: u32, ay: u32| channels(texture.texels[crate::index(ay * texture.width + ax)]);
    let column = |tx: i32| address(tx, texture.width, state.address);
    let row = |ty: i32| address(ty, texture.height, state.address);
    match state.filter {
        Filter::Point => texel(column(floor(x + 0.5)), row(floor(y + 0.5))),
        Filter::Bilinear => {
            let (x0, y0) = (floor(x), floor(y));
            #[allow(clippy::cast_precision_loss, reason = "small texel positions")]
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            // Each of the two columns and two rows addressed once for the four texels.
            let (left, right, top, bottom) = (column(x0), column(x0 + 1), row(y0), row(y0 + 1));
            let (a, b, c, d) =
                (texel(left, top), texel(right, top), texel(left, bottom), texel(right, bottom));
            core::array::from_fn(|i| {
                let top = a[i] + (b[i] - a[i]) * fx;
                let bottom = c[i] + (d[i] - c[i]) * fx;
                top + (bottom - top) * fy
            })
        }
    }
}

/// A float channel 0..1 as a byte, rounded.
/// No assertion: this runs for every channel of every fragment, and the clamp bounds it.
fn byte(value: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..255")]
    let b = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    b
}

/// The fragment's colour and alpha from texture stage 0 and fog, or `None` if alpha test drops it.
#[inline]
fn shade(attributes: &[f32; 7], texture: Option<Levels<'_>>, state: &State) -> Option<[f32; 4]> {
    let diffuse = [attributes[1], attributes[2], attributes[3], attributes[4]];
    // When alpha is the vertex's alone the alpha test does not depend on the texture: decide it
    // before sampling, the same decision the test below would make, so that the transparent
    // parts of blending passes cost no texture fetch.
    if state.alpha == Source::Diffuse
        && state.alpha_above.is_some_and(|r| byte(diffuse[3]) <= u32::from(r))
    {
        return None;
    }
    let texel = texture.map_or([1.0; 4], |t| t.sample(attributes[5], attributes[6], state));
    let pick = |source: Source, i: usize| match source {
        Source::Diffuse => diffuse[i],
        Source::Texture => texel[i],
        Source::Modulate => diffuse[i] * texel[i],
    };
    let mut rgba: [f32; 4] =
        core::array::from_fn(|i| pick(if i == 3 { state.alpha } else { state.colour }, i));
    if let Some(reference) = state.alpha_above {
        if byte(rgba[3]) <= u32::from(reference) {
            return None;
        }
    }
    if let Some(fog) = state.fog {
        let (f, fog_rgba) = (attributes[0].clamp(0.0, 1.0), channels(fog.colour));
        for i in 0..3 {
            rgba[i] = rgba[i] * f + fog_rgba[i] * (1.0 - f);
        }
    }
    // That fog has a range is checked once a draw (`draw_triangles`), not per fragment.
    Some(rgba)
}

/// Writes a shaded fragment over `destination` by the blend mode.
#[inline]
fn blend(destination: u32, rgba: [f32; 4], mode: Blend) -> u32 {
    // Opaque writes the fragment as it is: the pixel below is not read. So does a blend whose
    // fragment is whole, which comes to the same colours.
    let mode = if mode == Blend::Alpha && rgba[3] == 1.0 { Blend::Opaque } else { mode };
    let below = if mode == Blend::Opaque { [0.0; 4] } else { channels(destination) };
    let mix = |i: usize| match mode {
        Blend::Opaque => rgba[i],
        Blend::Alpha => rgba[i] * rgba[3] + below[i] * (1.0 - rgba[3]),
        Blend::Additive => rgba[i] * rgba[3] + below[i],
    };
    // Three bytes: the target keeps no alpha. Per fragment, so not asserted.
    byte(mix(0)) << 16 | byte(mix(1)) << 8 | byte(mix(2))
}

/// The camera transform and the projection a draw goes through. Fog depth is the camera-space
/// z after `world_view` (and the swap, which the caller includes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub world_view: Matrix,
    pub projection: Matrix,
}

#[inline]
fn edge(a: &Screen, b: &Screen, x: f32, y: f32) -> f32 {
    // Called per pixel: the positions' finiteness is checked once per vertex in `to_screen`.
    (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x)
}

/// The most [`edge`] can be off by from rounding: each difference and product rounds within
/// half an epsilon of its result and the last difference within half an epsilon of its operands,
/// so `1.5 ε (|Δx (y − a.y)| + |Δy (x − a.x)|)`, doubled for margin. It grows with the
/// coordinates: a triangle clipped at the front plane can project hundreds of thousands of pixels
/// off the target, where a two-pixel-wide sliver's area is lost in it.
fn edge_rounding(a: &Screen, b: &Screen, x: f32, y: f32) -> f32 {
    let terms = ((b.x - a.x) * (y - a.y)).abs() + ((b.y - a.y) * (x - a.x)).abs();
    let bound = 3.0 * f32::EPSILON * terms;
    assert!(bound >= 0.0 || bound.is_nan(), "a size");
    assert!(terms >= 0.0 || terms.is_nan(), "a sum of sizes");
    bound
}

/// Whether the triangle's area measured from its first corner (`edge(b, c, a)`, the first weight
/// there times the area) is `area`, within a thousandth and both measurements' rounding: that is,
/// whether its weights sum to one, as far as single precision can tell.
fn sums_to_one([a, b, c]: [&Screen; 3], area: f32, inverse_area: f32) -> bool {
    assert!(area > 0.0 && inverse_area > 0.0, "a wound triangle with area");
    let other = edge(b, c, a.x, a.y);
    let rounding = edge_rounding(b, c, a.x, a.y) + edge_rounding(a, b, c.x, c.y);
    let close = (other * inverse_area - 1.0).abs() < 1.0e-3
        || (other - area).abs() <= 1.0e-3 * area + rounding;
    assert!(rounding >= 0.0 || rounding.is_nan(), "a size");
    close
}

/// Whether edge `a → b` of a clockwise triangle is a top or left edge, owning pixels on it.
fn top_left(a: &Screen, b: &Screen) -> bool {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let owns = (dy == 0.0 && dx > 0.0) || dy < 0.0;
    assert!(!owns || dx != 0.0 || dy != 0.0, "a point owns nothing");
    assert!(!(dy == 0.0 && dx < 0.0) || !owns, "a bottom edge owns nothing");
    owns
}

/// The mip levels a triangle samples: one, or (`State::mip_linear`) it and the next smaller
/// with the next one's weight.
#[derive(Clone, Copy)]
struct Levels<'t> {
    near: &'t Texture<'t>,
    next: Option<(&'t Texture<'t>, f32)>,
}

impl Levels<'_> {
    /// The texel colour at `(u, v)`, the two levels' blended by the next one's weight.
    #[inline]
    fn sample(&self, u: f32, v: f32, state: &State) -> [f32; 4] {
        let near = sample(self.near, u, v, state);
        let Some((next, part)) = self.next else { return near };
        let far = sample(next, u, v, state);
        core::array::from_fn(|i| near[i] + (far[i] - near[i]) * part)
    }
}

/// The most of the next level a blend takes: short of one, so that a level and its part added
/// in single precision (as the shaders carry them) never round up to the next level.
const PART_MAX: f32 = 0.999;

/// How far past its level a triangle is, 0 to 1, for `ratio` texels a pixel left after
/// quartering, 1 to 4: `½ log₂(ratio)` within 0.008, exact at 1, 2 and 4, by one division that
/// every backend makes alike. 0 under a texel a pixel.
fn level_part(ratio: f32) -> f32 {
    if ratio.is_nan() || ratio <= 1.0 {
        return 0.0;
    }
    let part = (2.0 * (ratio - 1.0) / (ratio + 2.0)).min(PART_MAX);
    assert!((0.0..1.0).contains(&part), "within its level");
    assert!(ratio > 1.0, "more texels than pixels");
    part
}

/// `4^bias`, the bias taken to the nearest quarter of a level: a power of the square root of 2,
/// exact for whole and half levels.
fn bias_share(bias: f32) -> f32 {
    assert!(bias.abs() < 16.0, "a bias of a few levels");
    #[allow(clippy::cast_possible_truncation, reason = "at most 64 quarters")]
    let quarters = (bias * 4.0 + if bias < 0.0 { -0.5 } else { 0.5 }) as i32;
    let step = if quarters < 0 { 0.5 } else { 2.0 };
    let mut share = if quarters % 2 == 0 { 1.0 } else { core::f32::consts::FRAC_1_SQRT_2 };
    // An odd count's half step down is made up by a whole one when the bias is upward.
    for _ in 0..quarters.abs() / 2 + i32::from(quarters > 0 && quarters % 2 != 0) {
        share *= step;
    }
    assert!(share > 0.0 && share.is_finite(), "a share of the texels");
    share
}

/// The mip level a triangle samples: with `t` texels of area over `p` pixels,
/// `floor(½ log₂(t / p) + bias)`, clamped to the levels the texture has; computed by
/// quartering the ratio times [`bias_share`], without a logarithm. Level 0 when mipmapping is off. With
/// `State::mip_linear` the next level too, by the logarithm's fraction ([`level_part`]), where
/// the texture has one and the biased level is not before the first.
fn level_for<'t>(
    texture: &'t Texture<'t>,
    triangle: &[Screen; 3],
    pixels: f32,
    state: &State,
) -> Levels<'t> {
    if !state.mip || texture.levels.is_empty() || pixels <= 0.0 {
        return Levels { near: texture, next: None };
    }
    let uv = |s: &Screen| (s.over_w[5] / s.inverse_w, s.over_w[6] / s.inverse_w);
    let ([ua, va], [ub, vb], [uc, vc]) = (
        <[f32; 2]>::from(uv(&triangle[0])),
        <[f32; 2]>::from(uv(&triangle[1])),
        <[f32; 2]>::from(uv(&triangle[2])),
    );
    #[allow(clippy::cast_precision_loss, reason = "texture sizes")]
    let texels = ((ub - ua) * (vc - va) - (uc - ua) * (vb - va)).abs()
        * texture.width as f32
        * texture.height as f32;
    // A level of bias is four times the texels a pixel.
    let mut ratio = texels / pixels * bias_share(state.mip_bias);
    let mut level = 0i32;
    for _ in 0..16 {
        if ratio.is_nan() || ratio < 4.0 {
            break;
        }
        ratio *= 0.25;
        level += 1;
    }
    let most = i32::try_from(texture.levels.len()).unwrap_or(i32::MAX);
    let chosen = level.min(most);
    assert!((0..=most).contains(&chosen), "a level the texture has");
    assert!(level <= 16, "a bounded descent");
    assert!(ratio < 4.0 || level == 16 || ratio.is_nan(), "quartered down to a level");
    assert!(texture.levels.iter().all(|l| l.width <= texture.width), "levels shrink");
    let at = |level: i32| match usize::try_from(level - 1) {
        Ok(smaller) => &texture.levels[smaller],
        Err(_) => texture,
    };
    let part = if state.mip_linear { level_part(ratio) } else { 0.0 };
    let between = part > 0.0 && chosen < most;
    Levels { near: at(chosen), next: between.then(|| (at(chosen + 1), part)) }
}

/// Fills one screen triangle; returns the pixels written.
fn fill(
    target: &mut Target<'_>,
    state: &State,
    triangle: [Screen; 3],
    texture: Option<&Texture<'_>>,
) -> u32 {
    let [a, b, c] = triangle;
    let area = edge(&a, &b, c.x, c.y);
    let culled = match state.cull {
        Cull::None => false,
        Cull::Clockwise => area > 0.0,
        Cull::CounterClockwise => area < 0.0,
    };
    if culled || area == 0.0 || !area.is_finite() {
        return 0;
    }
    // Wind every triangle clockwise, so that inside is positive on every edge.
    let [a, b, c] = if area > 0.0 { [a, b, c] } else { [a, c, b] };
    let area = area.abs();
    assert!(area > 0.0);
    #[allow(clippy::cast_precision_loss, reason = "targets are at most 4096 wide")]
    let (width, height) = (target.width as f32, target.height as f32);
    let x0 = floor(a.x.min(b.x).min(c.x).max(0.0));
    let y0 = floor(a.y.min(b.y).min(c.y).max(0.0));
    let x1 = floor(a.x.max(b.x).max(c.x).min(width - 1.0)) + 1;
    let y1 = floor(a.y.max(b.y).max(c.y).min(height - 1.0)) + 1;
    // Only the band's rows: the same pixels as the whole frame's, the others skipped.
    let band_top = i32::try_from(target.top).expect("a bounded frame");
    let band_end = band_top + i32::try_from(target.rows).expect("a bounded frame");
    let (y0, y1) = (y0.max(band_top), y1.min(band_end));
    assert!(band_end <= i32::try_from(target.height).expect("bounded"), "the band is on the frame");
    if y0 >= y1 || x0 >= x1 {
        // Off this band (or the frame): nothing to fill, and no mip level to choose.
        return 0;
    }
    let texture = texture.map(|t| level_for(t, &triangle, area, state));
    let owns = [top_left(&b, &c), top_left(&c, &a), top_left(&a, &b)];
    let inverse_area = 1.0 / area;
    assert!(inverse_area.is_finite() && inverse_area > 0.0, "a triangle with area");
    // Weights are edge values over the area, so they sum to one for every pixel: check it once,
    // at the triangle's first corner, instead of per pixel. Slivers under a pixel's area compute
    // their area two ways with rounding far above any tolerance, so only larger ones are held to
    // it, and only within the edge function's own rounding (`sums_to_one`).
    assert!(area < 1.0 || sums_to_one([&a, &b, &c], area, inverse_area), "weights sum to one");
    assert!(x0 >= 0 && y0 >= band_top, "the box starts on the band");
    let mut written = 0u32;
    let edges = [(&b, &c), (&c, &a), (&a, &b)];
    for py in y0..y1.min(y0.saturating_add(i32::try_from(SIDE_MAX).expect("small"))) {
        #[allow(clippy::cast_precision_loss, reason = "pixel positions are small")]
        let (from, to) = row_span(&edges, py as f32, (x0, x1));
        for px in from..to.min(x0 + i32::try_from(SIDE_MAX).expect("small")) {
            #[allow(clippy::cast_precision_loss, reason = "pixel positions are small")]
            let (x, y) = (px as f32, py as f32);
            let weights = [edge(&b, &c, x, y), edge(&c, &a, x, y), edge(&a, &b, x, y)];
            let inside = weights.iter().zip(owns).all(|(w, own)| *w > 0.0 || (*w == 0.0 && own));
            if inside {
                let barycentric = weights.map(|w| w * inverse_area);
                written +=
                    u32::from(pixel(target, state, (px, py), [&a, &b, &c], barycentric, texture));
            }
        }
    }
    assert!(u64::from(written) <= u64::from(target.width) * u64::from(target.height));
    written
}

/// The columns of row `y`, within `x0..x1`, that can be inside every edge of `edges` as [`edge`]
/// computes them: a column left out is one where some edge's exact value lies below the most
/// its single-precision value can be rounded up by ([`edge_rounding`]'s bound at the box's far
/// side, with a pixel's margin), so its computed value is negative and the test fails there
/// too. The pixels drawn are the same; the columns surely outside are not tested.
fn row_span(edges: &[(&Screen, &Screen); 3], y: f32, (x0, x1): (i32, i32)) -> (i32, i32) {
    let (mut from, mut to) = (f64::from(x0), f64::from(x1));
    for (p, q) in edges {
        let (across, down) = (f64::from(q.x - p.x), f64::from(q.y - p.y));
        if down == 0.0 {
            continue;
        }
        let rise = across * (f64::from(y) - f64::from(p.y));
        let reach =
            (f64::from(x0) - f64::from(p.x)).abs().max((f64::from(x1) - f64::from(p.x)).abs());
        let slack = 8.0 * f64::from(f32::EPSILON) * (rise.abs() + down.abs() * reach);
        // Where the exact edge value meets −slack (`down × (x − p.x) = rise + slack`): inside
        // lies left of it going down, right of it going up.
        let crossing = f64::from(p.x) + (rise + slack) / down;
        // Truncated toward zero (no `floor` without `std`), so three columns of margin cover
        // the rounding either way.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "saturates"
        )]
        let whole = crossing.clamp(-1.0e9, 1.0e9) as i64 as f64;
        if down > 0.0 {
            to = to.min(whole + 3.0);
        } else {
            from = from.max(whole - 3.0);
        }
    }
    #[allow(clippy::cast_possible_truncation, reason = "clamped to the box")]
    let span = (from.max(f64::from(x0)) as i32, to.min(f64::from(x1)).max(f64::from(x0)) as i32);
    assert!(span.0 >= x0 && span.1 <= x1, "within the box");
    span
}

/// One pixel inside a triangle: depth test, shading, alpha test, blend, depth write.
fn pixel(
    target: &mut Target<'_>,
    state: &State,
    (px, py): (i32, i32),
    vertices: [&Screen; 3],
    barycentric: [f32; 3],
    texture: Option<Levels<'_>>,
) -> bool {
    // `fill` keeps `(px, py)` on the band, so the index is the band's; the slices below still
    // check it, and nothing more is asserted per pixel.
    #[allow(clippy::cast_sign_loss, reason = "fill keeps to the band")]
    let index =
        crate::index(py as u32 - target.top) * crate::index(target.width) + crate::index(px as u32);
    let z = (0..3).map(|i| barycentric[i] * vertices[i].z).sum::<f32>();
    let stored = target.depth[index];
    let passes = match (state.depth, state.compare) {
        (Depth::Off, _) => true,
        (_, Compare::Less) => z < stored,
        (_, Compare::LessEqual) => z <= stored,
    };
    if !passes {
        return false;
    }
    let inverse_w = (0..3).map(|i| barycentric[i] * vertices[i].inverse_w).sum::<f32>();
    let w = 1.0 / inverse_w;
    // Every attribute at once, lane by lane, in the order a sum of the three would add them
    // (`b₀a₀ + b₁a₁ + b₂a₂`, then times `w`), which the compiler can make vector operations.
    let [b0, b1, b2] = barycentric;
    let (o0, o1, o2) = (&vertices[0].over_w, &vertices[1].over_w, &vertices[2].over_w);
    let mut attributes = [0.0f32; 7];
    for k in 0..7 {
        attributes[k] = (b0 * o0[k] + b1 * o1[k] + b2 * o2[k]) * w;
    }
    // When alpha is the vertices' alone, the alpha test `shade` makes first needs only the
    // alpha: make it here, before the texture is read.
    if state.alpha == Source::Diffuse
        && state.alpha_above.is_some_and(|r| byte(attributes[4]) <= u32::from(r))
    {
        return false;
    }
    let Some(rgba) = shade(&attributes, texture, state) else { return false };
    target.colour[index] = blend(target.colour[index], rgba, state.blend);
    if state.depth == Depth::TestWrite {
        target.depth[index] = z;
    }
    true
}

/// A point of a 2D line or point list (`Draw(GELine*)`, `Draw(GEPoint*)`; `notes/rendering.md`
/// 2.4): pixels from the top left, depth, and `0xAARRGGBB` colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point2 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub colour: u32,
}

/// The longest line drawn, in pixels along its major axis.
const LINE_PIXELS_MAX: i32 = 8192;

/// One untextured fragment at `(px, py)`: the depth test, then the colour through the alpha
/// test and blending, as a triangle's pixel. Off-target pixels are skipped.
fn plot(
    target: &mut Target<'_>,
    state: &State,
    (px, py): (i32, i32),
    z: f32,
    rgba: [f32; 4],
) -> bool {
    let Some(index) = target.index((px, py)) else { return false };
    let passes = match (state.depth, state.compare) {
        (Depth::Off, _) => true,
        (_, Compare::Less) => z < target.depth[index],
        (_, Compare::LessEqual) => z <= target.depth[index],
    };
    let attributes = [1.0, rgba[0], rgba[1], rgba[2], rgba[3], 0.0, 0.0];
    let Some(shaded) = passes.then(|| shade(&attributes, None, state)).flatten() else {
        return false;
    };
    target.colour[index] = blend(target.colour[index], shaded, state.blend);
    if state.depth == Depth::TestWrite {
        target.depth[index] = z;
    }
    assert!(index < target.colour.len(), "on the target");
    assert!(state.depth != Depth::TestWrite || target.depth[index] == z, "its depth kept");
    true
}

/// The pixels the line from `a` to `b` covers, both ends nudged by +0.001 pixel as the engine
/// does: the pixel centres along its major axis in `[start, end)`, a stand-in for Direct3D's
/// diamond-exit rule **[simplified]**. Each is given to `visit` with how far along the line it
/// is (0 at `a`, 1 at `b`). The rasterizer and the GPU's lowering both draw these pixels.
fn line_pixels(a: Point2, b: Point2, mut visit: impl FnMut((i32, i32), f32)) {
    let (x0, y0, x1, y1) = (a.x + 0.001, a.y + 0.001, b.x + 0.001, b.y + 0.001);
    let (dx, dy) = (x1 - x0, y1 - y0);
    if !(dx.is_finite() && dy.is_finite()) || (dx == 0.0 && dy == 0.0) {
        return;
    }
    let along_x = dx.abs() >= dy.abs();
    let (start, end, length) = if along_x { (x0, x1, dx) } else { (y0, y1, dy) };
    let (low, high) = (start.min(end), start.max(end));
    let first = floor(low - 0.5) + 1;
    let last = (floor(high - 0.5) + 1).min(first + LINE_PIXELS_MAX);
    assert!(last - first <= LINE_PIXELS_MAX, "a bounded span");
    assert!(along_x || dy != 0.0, "a line stepped along y has a height");
    for major in first..last {
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let t = ((major as f32 + 0.5) - start) / length;
        let minor = if along_x { y0 + t * dy } else { x0 + t * dx };
        let at = if along_x { (major, floor(minor)) } else { (floor(minor), major) };
        visit(at, t);
    }
}

/// A line's colour and depth `t` of the way from `a` to `b`.
fn along(a: Point2, b: Point2, t: f32) -> ([f32; 4], f32) {
    let (ca, cb) = (channels(a.colour), channels(b.colour));
    let rgba = core::array::from_fn(|k| ca[k] + (cb[k] - ca[k]) * t);
    (rgba, a.z + (b.z - a.z) * t)
}

/// The 2D points that draw the line from `a` to `b` as [`draw_lines`] does, one at each pixel it
/// covers (its whole-numbered place, as [`draw_points`] takes a point), inside `size` (a
/// target's width and height), for a GPU, whose own lines follow other rules. Each is given to
/// `emit`.
pub fn line_points(a: Point2, b: Point2, size: (u32, u32), mut emit: impl FnMut(Point2)) {
    assert!(size.0 > 0 && size.1 > 0, "a target with pixels");
    line_pixels(a, b, |(x, y), t| {
        let inside = u32::try_from(x).is_ok_and(|x| x < size.0)
            && u32::try_from(y).is_ok_and(|y| y < size.1);
        if !inside {
            return;
        }
        let (rgba, z) = along(a, b, t);
        let byte = |v: f32| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let found = (v * 255.0 + 0.5).clamp(0.0, 255.0) as u32;
            found
        };
        let colour = byte(rgba[3]) << 24 | byte(rgba[0]) << 16 | byte(rgba[1]) << 8 | byte(rgba[2]);
        #[allow(clippy::cast_precision_loss, reason = "pixel indices")]
        let (x, y) = (x as f32, y as f32);
        emit(Point2 { x, y, z, colour });
    });
}

/// Draws a 2D line list: every two `points` make a line ([`line_pixels`]), with colour and depth
/// interpolated. Returns the pixels written.
pub fn draw_lines(target: &mut Target<'_>, state: &State, points: &[Point2]) -> u32 {
    assert!(state.fog.is_none_or(|f| f.end != f.start), "fog has a range");
    assert_eq!(target.depth.len(), target.colour.len(), "a depth per pixel");
    assert!(points.len() % 2 == 0, "lines come in pairs of points");
    let mut written = 0u32;
    for pair in points.chunks_exact(2) {
        let (a, b) = (pair[0], pair[1]);
        line_pixels(a, b, |at, t| {
            let (rgba, z) = along(a, b, t);
            written += u32::from(plot(target, state, at, ranged(state, z), rgba));
        });
    }
    assert!(u64::from(written) <= (points.len() as u64 / 2) * (LINE_PIXELS_MAX as u64), "bounded");
    written
}

/// A 2D point's depth `z` in `state`'s depth range, as the viewport maps it (as `to_screen`
/// maps a triangle's): unchanged in the full range, `minimum` alone in a collapsed one.
fn ranged(state: &State, z: f32) -> f32 {
    let (minimum, maximum) = state.depth_range;
    let ranged = minimum + z * (maximum - minimum);
    assert!(minimum <= maximum, "a depth range runs upward");
    assert!(minimum < maximum || ranged == minimum || !z.is_finite(), "a collapsed range");
    ranged
}

/// Draws a 2D point list: each point colours the pixel it falls in. Returns the pixels written.
pub fn draw_points(target: &mut Target<'_>, state: &State, points: &[Point2]) -> u32 {
    assert!(state.fog.is_none_or(|f| f.end != f.start), "fog has a range");
    assert_eq!(target.depth.len(), target.colour.len(), "a depth per pixel");
    let mut written = 0u32;
    for point in points.iter().filter(|p| p.x.is_finite() && p.y.is_finite()) {
        let at = (floor(point.x + 0.001), floor(point.y + 0.001));
        let z = ranged(state, point.z);
        written += u32::from(plot(target, state, at, z, channels(point.colour)));
    }
    assert!(crate::index(written) <= points.len(), "a pixel per point at most");
    written
}

/// Draws a triangle list: every three `indices` (or, with none, every three vertices) make a
/// triangle, transformed, clipped, culled and filled. Returns the pixels written.
pub fn draw_triangles(
    target: &mut Target<'_>,
    state: &State,
    transform: &Transform,
    vertices: &[Vertex],
    indices: &[u16],
    texture: Option<&Texture<'_>>,
) -> u32 {
    assert_eq!(target.colour.len() as u64, u64::from(target.width) * u64::from(target.rows));
    assert_eq!(target.depth.len(), target.colour.len());
    assert!(
        texture.is_none_or(|t| t.texels.len() as u64 == u64::from(t.width) * u64::from(t.height)),
        "a texel per pixel of the texture"
    );
    assert!(texture.is_none_or(|t| t.width > 0 && t.height > 0), "textures have texels");
    assert!(
        texture.is_none_or(|t| t.width <= SIDE_MAX && t.height <= SIDE_MAX),
        "textures fit `address`'s arithmetic"
    );
    assert!(state.depth_range.0 <= state.depth_range.1, "a depth range runs upward");
    assert!(transform.projection.0.iter().all(|v| v.is_finite()), "a finite projection");
    assert!(indices.is_empty() || !vertices.is_empty(), "indices need vertices to index");
    assert!(
        state.lighting.is_none_or(|l| l.ambient.iter().all(|c| c.is_finite())),
        "a finite ambient"
    );
    let clip_space = |vertex: &Vertex| {
        let camera = transform.world_view.apply(vertex.position);
        let position = transform.projection.apply([camera[0], camera[1], camera[2]]);
        let colour = channels(vertex.colour);
        let rgba = state.lighting.map_or(colour, |lighting| {
            lighting.shade(transform.world_view.rotate(vertex.normal), colour)
        });
        let fog = state.fog.map_or(1.0, |f| (f.end - camera[2]) / (f.end - f.start));
        Clip { position, fog, rgba, uv: vertex.uv }
    };
    assert!(state.fog.is_none_or(|f| f.end != f.start), "fog has a range");
    let count = if indices.is_empty() { vertices.len() / 3 } else { indices.len() / 3 };
    let corner = |t: usize, k: usize| {
        if indices.is_empty() { t * 3 + k } else { usize::from(indices[t * 3 + k]) }
    };
    assert!(count * 3 <= vertices.len().max(indices.len()), "whole triangles only");
    let mut written = 0u32;
    assert!(count <= usize::from(u16::MAX) * 3 || indices.is_empty());
    // The last few vertices transformed, by index: neighbouring triangles share corners (a
    // quad's two share two), and a vertex transforms the same every time it is used.
    let mut cache = [(usize::MAX, Clip::default()); TRANSFORMED_CACHE];
    for t in 0..count {
        let at: [usize; 3] = core::array::from_fn(|k| corner(t, k));
        if at.iter().any(|i| *i >= vertices.len()) {
            continue;
        }
        // A plain loop rather than `map`: this runs for every triangle, and how well a closure
        // passed to `map` inlines varies with the crate's other callers.
        let mut polygon = [Clip::default(); 3];
        for (corner, i) in polygon.iter_mut().zip(at) {
            let slot = &mut cache[i % TRANSFORMED_CACHE];
            if slot.0 != i {
                *slot = (i, clip_space(&vertices[i]));
            }
            assert_eq!(slot.0, i, "the vertex's own transform");
            *corner = slot.1;
        }
        let mut clipped = [Clip::default(); CLIPPED_MAX];
        let n = clip(&polygon, &mut clipped);
        let screen: [Screen; CLIPPED_MAX] =
            core::array::from_fn(|i| to_screen_or_default(&clipped[i], i < n, target, state));
        for i in 1..n.saturating_sub(1) {
            written += fill(target, state, [screen[0], screen[i], screen[i + 1]], texture);
        }
    }
    written
}

fn to_screen_or_default(c: &Clip, used: bool, target: &Target<'_>, state: &State) -> Screen {
    assert!(target.width > 0 && target.height > 0);
    assert!(!used || c.position[3] >= 0.0 || c.position[2] < 0.0, "clipped in front");
    if used && c.position[3] > 0.0 { to_screen(c, target, state) } else { Screen::default() }
}

/// How many transformed vertices `draw_triangles` keeps, by index modulo this: enough for the
/// corners a quad's or a fan's neighbouring triangles share.
const TRANSFORMED_CACHE: usize = 8;
const _: () = assert!(TRANSFORMED_CACHE >= 4, "a quad's corners at least");

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Blend, Cull, Depth, State, Target, Texture, Transform, Vertex, draw_triangles};
    use crate::math::{IDENTITY, perspective};
    use std::vec;

    const SIDE: u32 = 8;

    /// A vertex at clip-space `(x, y)` (−1..1, y up) and depth `z`, with a colour.
    fn at(x: f32, y: f32, z: f32, colour: u32) -> Vertex {
        Vertex { position: [x, y, z], colour, ..Vertex::default() }
    }

    fn flat() -> Transform {
        Transform { world_view: IDENTITY, projection: IDENTITY }
    }

    fn state() -> State {
        State { cull: Cull::None, alpha_above: None, ..State::USUAL }
    }

    /// Runs `draw` on a fresh 8 × 8 target cleared to black and far depth.
    fn render(draw: impl FnOnce(&mut Target<'_>)) -> [u32; 64] {
        let (mut colour, mut depth) = ([0u32; 64], [1.0f32; 64]);
        let mut target = Target::new(SIDE, SIDE, &mut colour, &mut depth);
        draw(&mut target);
        colour
    }

    /// The columns a row's span leaves out are outside the triangle as the per-pixel test sees
    /// it: over thousands of triangles of every size and slope (large ones far off the frame,
    /// slivers, flat and steep edges), no pixel of the box outside the span passes the test.
    #[test]
    fn row_spans_leave_out_only_pixels_outside() {
        use super::{Screen, edge, row_span, top_left};
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |range: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            #[allow(clippy::cast_precision_loss)]
            let unit = (seed >> 40) as f32 / (1u64 << 24) as f32;
            (unit - 0.25) * range
        };
        let mut checked = 0u64;
        for round in 0..4000 {
            let range = [40.0, 400.0, 4000.0, 3.0][round % 4];
            let point = |x: f32, y: f32| Screen { x, y, ..Screen::default() };
            let (a, b, c) = (
                point(next(range), next(range)),
                point(next(range), next(range)),
                point(next(range), next(range)),
            );
            let area = edge(&a, &b, c.x, c.y);
            if area == 0.0 || !area.is_finite() {
                continue;
            }
            let [a, b, c] = if area > 0.0 { [a, b, c] } else { [a, c, b] };
            let owns = [top_left(&b, &c), top_left(&c, &a), top_left(&a, &b)];
            let (x0, x1) = (0, 64);
            let edges = [(&b, &c), (&c, &a), (&a, &b)];
            for py in 0..48 {
                #[allow(clippy::cast_precision_loss)]
                let y = py as f32;
                let (from, to) = row_span(&edges, y, (x0, x1));
                for px in (x0..from).chain(to.max(from)..x1) {
                    #[allow(clippy::cast_precision_loss)]
                    let x = px as f32;
                    let w = [edge(&b, &c, x, y), edge(&c, &a, x, y), edge(&a, &b, x, y)];
                    let inside = w.iter().zip(owns).all(|(w, own)| *w > 0.0 || (*w == 0.0 && own));
                    assert!(!inside, "({px}, {py}) inside but left out of {from}..{to}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 1_000_000, "many pixels left out and checked: {checked}");
    }

    /// A frame drawn as uneven strips, each on its own band of rows, is the frame drawn whole,
    /// pixel for pixel: overlapping triangles at several depths, alpha blended, some crossing
    /// the strips' edges and some off the frame.
    #[test]
    fn strips_draw_the_whole_frame() {
        const W: u32 = 13;
        const H: u32 = 29;
        let scene = [
            at(-1.0, 1.0, 0.5, 0xff20_4060),
            at(0.9, 0.3, 0.5, 0xff20_4060),
            at(-0.7, -1.0, 0.5, 0xff20_4060),
            at(-0.2, 0.9, 0.3, 0x80ff_0000),
            at(1.4, -0.1, 0.2, 0x8000_ff00),
            at(0.1, -1.3, 0.4, 0x8000_00ff),
            at(-1.5, -0.2, 0.1, 0xffff_ff00),
            at(0.3, 0.25, 0.6, 0xff00_ffff),
            at(-0.4, -0.45, 0.6, 0xffff_00ff),
        ];
        let blended = State { blend: Blend::Alpha, ..state() };
        let draw = |target: &mut Target<'_>| {
            draw_triangles(target, &state(), &flat(), &scene[..3], &[], None);
            draw_triangles(target, &blended, &flat(), &scene[3..], &[], None);
        };
        let size = (W * H) as usize;
        let (mut whole, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
        draw(&mut Target::new(W, H, &mut whole, &mut depth));
        let (mut striped, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
        let mut top = 0;
        let (mut colours, mut depths) = (striped.as_mut_slice(), depth.as_mut_slice());
        for rows in [1u32, 7, 4, 11, 6] {
            let (colour, rest_colour) = colours.split_at_mut((rows * W) as usize);
            let (band_depth, rest_depth) = depths.split_at_mut((rows * W) as usize);
            draw(&mut Target::band((W, H), (top, rows), colour, band_depth));
            (colours, depths, top) = (rest_colour, rest_depth, top + rows);
        }
        assert_eq!(top, H, "the strips cover the frame");
        assert!(whole.iter().any(|p| *p != 0), "something was drawn");
        assert_eq!(striped, whole, "the strips are the frame");
    }

    /// Two triangles sharing a diagonal cover the whole target, every pixel exactly once: the
    /// top-left rule gives each shared-edge pixel to one triangle.
    #[test]
    fn a_quad_covers_every_pixel_once() {
        let quad = [
            at(-1.0, 1.0, 0.5, 0xff10_2030),
            at(1.0, 1.0, 0.5, 0xff10_2030),
            at(-1.0, -1.0, 0.5, 0xff10_2030),
            at(1.0, -1.0, 0.5, 0xff10_2030),
        ];
        let mut written = 0;
        let pixels = render(|t| {
            let additive = State { blend: Blend::Additive, depth: Depth::Off, ..state() };
            written = draw_triangles(t, &additive, &flat(), &quad, &[0, 1, 2, 2, 1, 3], None);
        });
        assert_eq!(written, 64, "every pixel");
        assert!(
            pixels.iter().all(|p| *p == 0x0010_2030),
            "and none twice (additive would show it)"
        );
    }

    /// The nearer of two overlapping triangles wins whatever the order; culling drops the
    /// winding it names.
    #[test]
    fn depth_and_culling() {
        let tri = |z: f32, colour: u32| {
            [at(-1.0, 1.0, z, colour), at(1.0, 1.0, z, colour), at(-1.0, -1.0, z, colour)]
        };
        for order in [[0.2f32, 0.6], [0.6, 0.2]] {
            let pixels = render(|t| {
                for z in order {
                    let colour = if z < 0.5 { 0xff00_ff00 } else { 0xffff_0000 };
                    draw_triangles(t, &state(), &flat(), &tri(z, colour), &[], None);
                }
            });
            assert_eq!(pixels[0], 0x0000_ff00, "near green over far red, order {order:?}");
        }
        // On screen (y down) this triangle runs right then down-left: clockwise.
        let clockwise = tri(0.5, 0xffff_ffff);
        let culled = render(|t| {
            draw_triangles(
                t,
                &State { cull: Cull::Clockwise, ..state() },
                &flat(),
                &clockwise,
                &[],
                None,
            );
        });
        assert!(culled.iter().all(|p| *p == 0));
        let kept = render(|t| {
            draw_triangles(
                t,
                &State { cull: Cull::CounterClockwise, ..state() },
                &flat(),
                &clockwise,
                &[],
                None,
            );
        });
        assert!(kept.iter().any(|p| *p != 0));
    }

    /// Alpha blending mixes by the source alpha; a texture modulates the diffuse colour, and
    /// bilinear filtering between two texels gives their mean at the middle.
    #[test]
    fn blending_and_texturing() {
        let half_white = [
            at(-1.0, 1.0, 0.5, 0x80ff_ffff),
            at(3.0, 1.0, 0.5, 0x80ff_ffff),
            at(-1.0, -3.0, 0.5, 0x80ff_ffff),
        ];
        let pixels = render(|t| {
            draw_triangles(
                t,
                &State { blend: Blend::Alpha, ..state() },
                &flat(),
                &half_white,
                &[],
                None,
            );
        });
        assert_eq!(pixels[0], 0x0080_8080, "half of white over black");
        let texels = [0xff00_0000u32, 0xffff_ffff];
        let texture = Texture { width: 2, height: 1, texels: &texels, levels: &[] };
        let mut screen = half_white;
        for v in &mut screen {
            v.colour = 0xffff_ffff;
            v.uv = [(v.position[0] + 1.0) / 2.0 * 0.5 + 0.25, 0.5];
        }
        let shaded = render(|t| {
            draw_triangles(t, &state(), &flat(), &screen, &[], Some(&texture));
        });
        let middle = shaded[(4 * SIDE + 4) as usize] & 0xff;
        assert!((100..=155).contains(&middle), "between black and white: {middle}");
    }

    /// A triangle crossing the near plane is clipped, not dropped, and draws deterministically.
    #[test]
    fn near_plane_clipping() {
        let projection = perspective(1.0, 1.0, 1.0, 100.0);
        let transform = Transform { world_view: IDENTITY, projection };
        let crossing = [
            at(-2.0, -2.0, 0.5, 0xffff_ffff),
            at(2.0, -2.0, 5.0, 0xffff_ffff),
            at(0.0, 2.0, 5.0, 0xffff_ffff),
        ];
        let first = render(|t| {
            draw_triangles(t, &state(), &transform, &crossing, &[], None);
        });
        assert!(first.iter().any(|p| *p != 0), "the part in front of the camera is drawn");
        assert_eq!(
            render(|t| {
                draw_triangles(t, &state(), &transform, &crossing, &[], None);
            }),
            first
        );
    }

    /// A 64 x 64 texture with two smaller levels, its whole drawn over a triangle of 32 square
    /// pixels: the texel area is 64 times the pixel area, three quarterings, so the triangle
    /// samples level 3, clamped to the two levels there are; level 0 with mipmapping off; a bias
    /// of -1 takes one level back.
    #[test]
    fn triangles_pick_their_mip_level() {
        let texels = [0u32; 64 * 64];
        let (half, quarter) = ([0u32; 32 * 32], [0u32; 16 * 16]);
        let levels = [
            Texture { width: 32, height: 32, texels: &half, levels: &[] },
            Texture { width: 16, height: 16, texels: &quarter, levels: &[] },
        ];
        let texture = Texture { width: 64, height: 64, texels: &texels, levels: &levels };
        let corner = |x: f32, y: f32, u: f32, v: f32| super::Screen {
            x,
            y,
            z: 0.5,
            inverse_w: 1.0,
            over_w: [0.0, 1.0, 1.0, 1.0, 1.0, u, v],
        };
        let triangle =
            [corner(0.0, 0.0, 0.0, 0.0), corner(8.0, 0.0, 1.0, 0.0), corner(0.0, 8.0, 0.0, 1.0)];
        // Twice the triangle's area, as the edge function gives it.
        let pixels = 64.0;
        let on = State { mip: true, ..State::USUAL };
        assert_eq!(
            super::level_for(&texture, &triangle, pixels, &on).near.width,
            16,
            "the smallest"
        );
        assert_eq!(
            super::level_for(&texture, &triangle, pixels, &State::USUAL).near.width,
            64,
            "off"
        );
        let back = State { mip: true, mip_bias: -2.0, ..State::USUAL };
        assert_eq!(
            super::level_for(&texture, &triangle, pixels, &back).near.width,
            32,
            "biased back"
        );
        // Blended: 64 texels a pixel is level 3 exactly, past the last; a triangle twice the
        // area is half a level before it, between the 32 and the 16 when biased back one.
        let blended = State { mip: true, mip_linear: true, mip_bias: -1.0, ..State::USUAL };
        let sharp = super::level_for(&texture, &triangle, pixels, &blended);
        assert!(sharp.near.width == 16 && sharp.next.is_none(), "the last has no next");
        let half = super::level_for(&texture, &triangle, 2.0 * pixels, &blended);
        assert_eq!((half.near.width, half.next.map(|n| (n.0.width, n.1))), (32, Some((16, 0.5))));
        let nearest = State { mip_linear: false, ..blended };
        assert!(super::level_for(&texture, &triangle, 128.0, &nearest).next.is_none(), "one");
        let before = State { mip_bias: -4.0, ..blended };
        let first = super::level_for(&texture, &triangle, 128.0, &before);
        assert!(first.near.width == 64 && first.next.is_none(), "before the first level");
        // Half a level of bias is half a level: 4 texels a pixel, the 32's own, biased half back.
        let half = State { mip_bias: -0.5, ..blended };
        let found = super::level_for(&texture, &triangle, 16.0 * pixels, &half);
        assert_eq!((found.near.width, found.next.map(|n| (n.0.width, n.1))), (64, Some((32, 0.5))));
    }

    /// A bias's share of the texels: a quarter a level, a half for half of one, and the root of
    /// that for a quarter.
    #[test]
    fn a_bias_is_a_power_of_four() {
        for (bias, share) in [
            (0.0, 1.0),
            (-1.0, 0.25),
            (-0.5, 0.5),
            (2.0, 16.0),
            (-0.75, 0.353_553_4),
            (0.25, core::f32::consts::SQRT_2),
        ] {
            assert!((super::bias_share(bias) - share).abs() < 1.0e-6, "{bias}");
        }
    }

    /// A horizontal line from (1, 1) to (5, 1) covers pixels 1 to 4 of row 1 (the end is not
    /// drawn), red fading to blue; a vertical one covers its column; a point its pixel; a line
    /// off the target writes nothing.
    #[test]
    fn lines_and_points_cover_their_pixels() {
        let (mut colour, mut depth) = ([0u32; 64], [1.0f32; 64]);
        let mut target = Target::new(8, 8, &mut colour, &mut depth);
        let state = State { depth: Depth::Off, cull: Cull::None, ..State::USUAL };
        let point = |x, y, colour| super::Point2 { x, y, z: 0.5, colour };
        let red_to_blue = [point(1.0, 1.0, 0xffff_0000), point(5.0, 1.0, 0xff00_00ff)];
        assert_eq!(super::draw_lines(&mut target, &state, &red_to_blue), 4);
        let down = [point(6.0, 2.0, 0xffff_ffff), point(6.0, 5.0, 0xffff_ffff)];
        assert_eq!(super::draw_lines(&mut target, &state, &down), 3);
        assert_eq!(super::draw_points(&mut target, &state, &[point(3.2, 6.7, 0xff00_ff00)]), 1);
        let off = [point(-9.0, -9.0, 0xffff_ffff), point(-3.0, -9.0, 0xffff_ffff)];
        assert_eq!(super::draw_lines(&mut target, &state, &off), 0);
        // A GPU's points for a line are its pixels, inside the target only.
        let mut found = 0;
        super::line_points(red_to_blue[0], red_to_blue[1], (16, 16), |p| {
            assert!(p.x % 1.0 == 0.0 && p.y % 1.0 == 0.0, "a pixel");
            found += 1;
        });
        assert_eq!(found, 4);
        let mut outside = 0;
        super::line_points(red_to_blue[0], red_to_blue[1], (1, 1), |_| outside += 1);
        assert!(outside <= 1, "clipped to the target");
        assert_eq!(
            colour[8 + 1] >> 16 & 0xff,
            223,
            "nearly red at the start: t = (1.5 - 1.001) / 4"
        );
        assert!(colour[8 + 4] & 0xff > 0x80, "bluer toward the end");
        assert_eq!(colour[8 + 5], 0, "the end pixel is not drawn");
        assert_eq!(colour[3 * 8 + 6], 0x00ff_ffff, "the vertical line");
        assert_eq!(colour[6 * 8 + 3], 0x0000_ff00, "the point");
    }

    /// Lit channels stay in 0..1 whatever the lights, the material and the normal, and no light
    /// gives the ambient's part alone: checked here over many rather than once a vertex.
    #[test]
    fn lit_channels_are_clamped() {
        let mut state = 0x1234_5678u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / 8_388_608.0 - 1.0
        };
        for round in 0..4_000 {
            let lighting = super::Lighting {
                ambient: core::array::from_fn(|_| next() * 3.0),
                sun: (round % 3 != 0).then(|| {
                    (core::array::from_fn(|_| next()), core::array::from_fn(|_| next() * 3.0))
                }),
                material: core::array::from_fn(|_| next() * 2.0),
                vertex_colour: round % 2 == 0,
            };
            let vertex: [f32; 4] = core::array::from_fn(|_| next().abs());
            let lit = lighting.shade(core::array::from_fn(|_| next()), vertex);
            assert!(lit.iter().all(|c| (0.0..=1.0).contains(c)), "{lighting:?} {lit:?}");
            if lighting.sun.is_none() {
                let material = if lighting.vertex_colour { vertex } else { lighting.material };
                let ambient = (lighting.ambient[0] * material[0]).clamp(0.0, 1.0);
                assert_eq!(lit[0], ambient, "the ambient alone");
            }
        }
    }

    /// Vertex lighting: a quad facing the camera, lit by a light travelling away from the camera
    /// onto it, is ambient plus light times the material, 0.25 + 0.5 of an orange material
    /// (255, 128, 0) giving (191, 96, 0); lit from behind it gets the ambient alone, (64, 32, 0);
    /// with colour source "vertex" the vertex colour (pure green) stands in for the material.
    /// Normals of any length are renormalized, and a zero normal takes the ambient alone.
    #[test]
    fn vertex_lighting_colours_the_triangles() {
        use super::Lighting;
        let facing = |normal: [f32; 3], colour: u32| {
            let corner = |x: f32, y: f32| Vertex { normal, ..at(x, y, 0.5, colour) };
            [corner(-1.0, 1.0), corner(3.0, 1.0), corner(-1.0, -3.0)]
        };
        let lighting = |direction: [f32; 3], vertex_colour: bool| Lighting {
            ambient: [0.25; 3],
            sun: Some((direction, [0.5; 3])),
            material: [1.0, 128.0 / 255.0, 0.0, 1.0],
            vertex_colour,
        };
        let lit = |normal, colour, light| {
            let state = State { lighting: Some(light), ..state() };
            render(|t| {
                draw_triangles(t, &state, &flat(), &facing(normal, colour), &[], None);
            })
        };
        let toward = [0.0, 0.0, -3.0];
        assert!(lit(toward, 0xff00_0000, lighting([0.0, 0.0, 2.0], false)) == [0x00bf_6000; 64]);
        assert!(lit(toward, 0xff00_0000, lighting([0.0, 0.0, -1.0], false)) == [0x0040_2000; 64]);
        assert!(lit([0.0; 3], 0xff00_0000, lighting([0.0, 0.0, 1.0], false)) == [0x0040_2000; 64]);
        let green = lit(toward, 0xff00_ff00, lighting([0.0, 0.0, 1.0], true));
        assert!(green == [0x0000_bf00; 64], "the vertex colour lit: {:x}", green[0]);
        let unlit = render(|t| {
            draw_triangles(t, &state(), &flat(), &facing(toward, 0xff12_3456), &[], None);
        });
        assert!(unlit == [0x0012_3456; 64], "without lighting the colour is the vertex's");
    }

    /// Lighting is Gouraud: a quad whose normals turn from facing the light (left) to facing
    /// away (right) shades from bright to the ambient across the screen, every row the same.
    #[test]
    fn lit_colours_interpolate_across_the_triangle() {
        use super::Lighting;
        let lighting = Lighting {
            ambient: [0.2; 3],
            sun: Some(([0.0, 0.0, 1.0], [0.8; 3])),
            material: [1.0; 4],
            vertex_colour: false,
        };
        let corner = |x: f32, y: f32, normal: [f32; 3]| Vertex { normal, ..at(x, y, 0.5, 0) };
        let (lit, away) = ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
        let quad = [
            corner(-1.0, 1.0, lit),
            corner(1.0, 1.0, away),
            corner(-1.0, -1.0, lit),
            corner(1.0, -1.0, away),
        ];
        let state = State { lighting: Some(lighting), ..state() };
        let pixels = render(|t| {
            draw_triangles(t, &state, &flat(), &quad, &[0, 1, 2, 2, 1, 3], None);
        });
        let row: [u32; 8] = core::array::from_fn(|x| pixels[3 * 8 + x] & 0xff);
        assert!(row.windows(2).all(|w| w[0] > w[1]), "darker to the right: {row:?}");
        // Pixel centres sit at whole coordinates: column x has 1 − 0.8 · x / 8 of the light.
        assert_eq!(row, [255, 230, 204, 179, 153, 128, 102, 77], "full light to near ambient");
        assert!(
            (0..8).all(|y| pixels[y * 8..y * 8 + 8].iter().zip(&row).all(|(p, r)| p & 0xff == *r))
        );
    }

    /// The weight-sum check holds where single precision can tell and not beyond: a triangle
    /// clipped at the front plane, its corners half a million pixels off the target and two of
    /// them nearly one, has an area under its rounding (Waterloo in perspective tripped the old
    /// check on it), while a wrong area on an ordinary triangle is still caught.
    #[test]
    fn weights_sum_to_one_within_rounding() {
        let at = |x: f32, y: f32| super::Screen { x, y, ..super::Screen::default() };
        let sliver =
            [at(380_705.06, 169_461.97), at(489_271.94, 217_708.52), at(489_271.8, 217_708.47)];
        let area = super::edge(&sliver[0], &sliver[1], sliver[2].x, sliver[2].y).abs();
        let [a, b, c] = &sliver;
        let wound = if super::edge(a, b, c.x, c.y) > 0.0 { [a, b, c] } else { [a, c, b] };
        assert!(area >= 1.0, "large enough to be held to the check");
        assert!(super::sums_to_one(wound, area, 1.0 / area), "within its rounding");
        let ordinary = [at(10.0, 10.0), at(90.0, 20.0), at(30.0, 70.0)];
        let [a, b, c] = &ordinary;
        let area = super::edge(a, b, c.x, c.y);
        assert!(area > 0.0, "wound clockwise on screen");
        assert!(super::sums_to_one([a, b, c], area, 1.0 / area), "an exact area");
        assert!(!super::sums_to_one([a, b, c], area * 1.01, 1.0 / (area * 1.01)), "a wrong one");
    }
}
