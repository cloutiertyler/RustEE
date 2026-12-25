//! The OpenGL backend: the GPU device (`crate::device`) over the platform layer's OpenGL
//! binding (`platform::Gl`). Two small shaders stand in for Direct3D 7's fixed-function
//! pipeline: the vertex shader transforms, lights and fogs each vertex as the rasterizer does,
//! and moves a ground mesh's shore and darkens it by the fog of war's light map (texture unit
//! 1); the fragment shader runs texture stage 0, the alpha test and the fog's mix. Blending,
//! depth and culling are pipeline settings. The frame is drawn upside down (`render::gpu`) and
//! shown on the window from the GPU, with nothing read back.
//!
//! On OpenGL 3.2 triangles in the world go through a second program that draws the rasterizer's
//! pixels, as Metal's shaders do (`crate::metal`, `notes/rendering.md` 15): a geometry shader
//! clips each triangle as `raster::clip` does, maps the corners to pixels and gives every
//! fragment its fan triangle's corners (`CORNERS_GEOMETRY`), and the fragment shader covers,
//! interpolates, samples and writes depth as `raster::fill` and `raster::pixel` do
//! (`CORNERS_FRAGMENT`). Values are `PRECISE` where the driver has the qualifier, so that the
//! compiler fuses no multiply into an add. 2D points, lines and the interface's quads, and all of
//! OpenGL 2.1, keep the GPU's own interpolation.
//!
//! The software backend stays the reference: `tests` draws Waterloo through both and compares.

use crate::device::{Api, Device, GlMore, GlShader, GlUse};
use platform::{Gl, GlProfile, GlProgram};
use render::gpu;

/// GLSL functions for division and square roots correctly rounded, as the rasterizer's are:
/// GLSL lets a driver divide within 2.5 units in the last place (an AMD Radeon's 1 / w and
/// Apple's interface mapping moved texels and levels by it, 2026-11-28). Where the driver has
/// `GL_ARB_gpu_shader5`, the quotient or root and its two neighbours are each checked by an
/// exact `fma` remainder and the nearest kept; elsewhere the language's own.
macro_rules! exact {
    () => {
        "
#ifdef GL_ARB_gpu_shader5
float divided(float a, float b) {
    precise float q = a / b;
    if (isinf(q) || isnan(q) || q == 0.0 || isinf(b) || b == 0.0) {
        return q;
    }
    uint bits = floatBitsToUint(q);
    precise float below = uintBitsToFloat(bits - 1u);
    precise float above = uintBitsToFloat(bits + 1u);
    precise float r = abs(fma(-q, b, a));
    precise float r_below = abs(fma(-below, b, a));
    precise float r_above = abs(fma(-above, b, a));
    if (r_below < r) {
        q = below;
        r = r_below;
    }
    if (r_above < r) {
        q = above;
    }
    return q;
}
float rooted(float x) {
    precise float s = sqrt(x);
    if (!(x > 0.0) || isinf(x)) {
        return s;
    }
    uint bits = floatBitsToUint(s);
    precise float below = uintBitsToFloat(bits - 1u);
    precise float above = uintBitsToFloat(bits + 1u);
    precise float r = abs(fma(-s, s, x));
    precise float r_below = abs(fma(-below, below, x));
    precise float r_above = abs(fma(-above, above, x));
    if (r_below < r) {
        s = below;
        r = r_below;
    }
    if (r_above < r) {
        s = above;
    }
    return s;
}
#else
float divided(float a, float b) {
    return a / b;
}
float rooted(float x) {
    return sqrt(x);
}
#endif
"
    };
}

/// The vertex shader: `render::gpu`'s conventions (rows of matrices, the half-pixel move, the
/// depth remap, colours as B, G, R, A bytes), and `raster::Lighting::shade` and the rasterizer's
/// vertex fog.
const VERTEX_SHADER: &str = "
ATTRIBUTE vec3 a_position;
ATTRIBUTE vec3 a_normal;
ATTRIBUTE vec4 a_colour;
ATTRIBUTE vec2 a_uv;
ATTRIBUTE vec3 a_next_position;
ATTRIBUTE vec3 a_next_normal;
uniform vec4 u_vertex[19];
uniform sampler2D u_light;
PRECISE VARYING vec4 v_colour;
VARYING vec2 v_uv;
VARYING float v_fog;
#ifdef CORE
noperspective out vec2 v_flat_uv;
// For the geometry stage (`CORNERS_GEOMETRY`): the clip position as the rasterizer has it and
// the fog factor its vertex has, kept at full precision.
PRECISE out vec4 v_clip;
PRECISE out float v_clip_fog;
// For the interface quads' geometry stage (`QUADS_GEOMETRY`): the corner's normal, where a
// quad's mapping is.
out vec3 v_normal;
#endif
float row(vec4 m, vec3 p) {
    return ((m.x * p.x + m.y * p.y) + m.z * p.z) + m.w;
}
float settle(float pixel) {
    float centre = floor(pixel + 0.5);
    float off = pixel - centre;
    if (abs(off) >= SNAP) {
        return pixel;
    }
    return off == 0.0 ? centre : centre + sign(off) * NUDGE;
}
void main() {
    // A mesh between two frames moves toward the next (`render::command::Tween`).
    vec4 tween = u_vertex[18];
    vec3 normal = a_normal;
    vec3 position = a_position;
    if (tween.y > 0.5) {
        position = a_position + (a_next_position - a_position) * tween.x;
        normal = a_normal + (a_next_normal - a_normal) * tween.x;
    }
    // A ground mesh's shore drops by the wave below its line (`render::command::Ground`).
    vec4 ground = u_vertex[16];
    if (ground.w > 0.5 && position.z < ground.z) {
        position.z -= sin(a_normal.x + ground.x) * ground.y;
    }
    vec3 camera = vec3(row(u_vertex[0], position), row(u_vertex[1], position),
                       row(u_vertex[2], position));
    vec4 pixel = u_vertex[8];
    vec4 size = u_vertex[15];
    vec4 clip;
    vec2 screen;
    if (pixel.z > 0.5) {
        clip = vec4(0.0, 0.0, position.z, 1.0);
        screen = position.xy;
    } else {
        clip = vec4(row(u_vertex[4], camera), row(u_vertex[5], camera),
                    row(u_vertex[6], camera), row(u_vertex[7], camera));
        float inverse_w = divided(1.0, clip.w);
        screen = vec2((clip.x * inverse_w + 1.0) * 0.5 * size.x,
                      (1.0 - clip.y * inverse_w) * 0.5 * size.y);
    }
#ifdef CORE
    v_clip = clip;
    v_normal = a_normal;
#endif
    if (clip.w > 0.0) {
        // A corner on a pixel centre, or within rounding of one, is put where the rasterizer
        // has it; a position near a centre in one axis alone is an edge's, and left alone.
        vec2 settled = vec2(settle(screen.x), settle(screen.y));
        vec2 off = abs(screen - floor(screen + 0.5));
        if (off.x < SNAP && off.y < SNAP) {
            screen = settled;
        }
        vec2 window = (screen + 0.5) * 2.0 * pixel.xy - 1.0;
        clip.xy = window * clip.w;
    } else {
        clip.x += clip.w * pixel.x;
        clip.y = clip.w * pixel.y - clip.y;
    }
    clip.z = 2.0 * clip.z - clip.w;
    gl_Position = clip;
    gl_PointSize = 1.0;
    // The colour's bytes, each times a 255th as the rasterizer converts them (`channels`).
    vec4 bytes = floor(a_colour.zyxw * 255.0 + 0.5);
    // The fog of war's light at the vertex's grid point, read from its map on unit 1: each
    // colour byte times the light's byte over 255, rounded down, before lighting
    // (`software::treated`).
    vec4 light = u_vertex[17];
    if (light.z > 0.5) {
        vec2 at = (floor(max(a_position.xy, 0.0)) + 0.5) * light.xy;
        float bright = floor(TEXTURE_LOD(u_light, at, 0.0).r * 255.0 + 0.5);
        vec3 lit = bytes.rgb * bright + 0.5;
        bytes.rgb = floor(vec3(divided(lit.r, 255.0), divided(lit.g, 255.0),
                               divided(lit.b, 255.0)));
    }
    vec4 colour = bytes * (1.0 / 255.0);
    vec4 lighting = u_vertex[10];
    if (lighting.x > 0.5) {
        vec4 material = lighting.y > 0.5 ? colour : u_vertex[14];
        vec3 n = vec3(dot(u_vertex[0].xyz, normal), dot(u_vertex[1].xyz, normal),
                      dot(u_vertex[2].xyz, normal));
        vec3 d = u_vertex[12].xyz;
        float length2 = dot(n, n);
        float size = dot(d, d);
        float facing = 0.0;
        if (lighting.z > 0.5 && length2 > 0.0 && size > 0.0) {
            facing = max(divided(-dot(n, d), rooted(length2 * size)), 0.0);
        }
        vec3 lit = (u_vertex[11].xyz + facing * u_vertex[13].xyz) * material.xyz;
        colour = clamp(vec4(lit, material.w), 0.0, 1.0);
    }
    v_colour = colour;
    v_uv = a_uv;
#ifdef CORE
    v_flat_uv = a_uv;
#endif
    vec4 fog = u_vertex[9];
    v_fog = fog.x > 0.5 ? divided(fog.z - camera.z, fog.z - fog.y) : 1.0;
#ifdef CORE
    v_clip_fog = v_fog;
#endif
}
";

/// Texture stage 0's sources (`pick`) and, on OpenGL 3.2, texels fetched and weighed as the
/// rasterizer weighs them (`filtered`): shared by both fragment shaders.
macro_rules! filtering {
    () => {
        concat!(
            exact!(),
            "
float pick(float source, float diffuse, float texel) {
    return source < 0.5 ? diffuse : (source < 1.5 ? texel : diffuse * texel);
}
#ifdef CORE
// `raster::address`: the texel `at` names in a row or column of `size` texels, wrapped (1),
// clamped (2) or mirrored. The remainder is the Euclidean one: on a power of two, as the
// game's textures mostly are, its low bits (an integer division costs a GPU dozens of
// instructions, and each of a bilinear sample's four texels took four).
int euclidean(int at, int size) {
    if ((size & (size - 1)) == 0) {
        return at & (size - 1);
    }
    int r = at % size;
    return r < 0 ? r + size : r;
}
int wrapped(int at, int size, int mode) {
    if (mode == 1) {
        return euclidean(at, size);
    }
    if (mode == 2) {
        return clamp(at, 0, size - 1);
    }
    int period = euclidean(at, 2 * size);
    return period < size ? period : 2 * size - 1 - period;
}
// A texel's bytes times a 255th, as the rasterizer converts them (`channels`): a driver may
// convert a byte to a float otherwise.
vec4 converted(vec4 texel) {
    return floor(texel * 255.0 + 0.5) * (1.0 / 255.0);
}
vec4 fetched(ivec2 at, int chosen, ivec2 size, int mode) {
    ivec2 texel = ivec2(wrapped(at.x, size.x, mode), wrapped(at.y, size.y, mode));
    return converted(texelFetch(u_texture, texel, chosen));
}
vec4 texel_at(int column, int row, int chosen) {
    return converted(texelFetch(u_texture, ivec2(column, row), chosen));
}
// `raster::sample`: the nearest texel, or the four around the point weighed in single
// precision in the rasterizer's order.
vec4 filtered(vec2 uv, int chosen, int code) {
    int mode = code & 3;
    ivec2 size = textureSize(u_texture, chosen);
    float x = uv.x * float(size.x) - 0.5;
    float y = uv.y * float(size.y) - 0.5;
    if ((code & 4) != 0) {
        return fetched(ivec2(int(floor(x + 0.5)), int(floor(y + 0.5))), chosen, size, mode);
    }
    float x0 = floor(x);
    float y0 = floor(y);
    float fx = x - x0;
    float fy = y - y0;
    ivec2 at = ivec2(int(x0), int(y0));
    // Each of the two columns and two rows addressed once for the four texels.
    int column0 = wrapped(at.x, size.x, mode);
    int column1 = wrapped(at.x + 1, size.x, mode);
    int row0 = wrapped(at.y, size.y, mode);
    int row1 = wrapped(at.y + 1, size.y, mode);
    vec4 a = texel_at(column0, row0, chosen);
    vec4 b = texel_at(column1, row0, chosen);
    vec4 c = texel_at(column0, row1, chosen);
    vec4 d = texel_at(column1, row1, chosen);
    vec4 top = a + (b - a) * fx;
    vec4 bottom = c + (d - c) * fx;
    return top + (bottom - top) * fy;
}
// `raster::Levels::sample`: the level `chosen` names, or with `lod.z` 2 it and the next one
// blended by its fraction, up to the texture's last (`code >> 3`).
vec4 leveled(vec2 uv, float chosen, vec4 lod) {
    int code = int(lod.w);
    int last = code >> 3;
    int near = min(int(chosen), last);
    float part = chosen - floor(chosen);
    vec4 texel = filtered(uv, near, code & 7);
    if (lod.z < 1.5 || near >= last || part == 0.0) {
        return texel;
    }
    return texel + (filtered(uv, near + 1, code & 7) - texel) * part;
}
#endif
"
        )
    };
}

/// The fragment shader: texture stage 0's colour and alpha (diffuse, texture or both
/// multiplied), the alpha test on the byte the rasterizer rounds to, then the fog.
///
/// The mip level, where the language has `textureLod` (OpenGL 3.2), is the rasterizer's
/// (`raster::level_for`): one a triangle, from the texel area over the pixel area of the mapping
/// through its three corners, quartered down, plus the bias. The texture coordinates carried
/// without perspective (`v_flat_uv`) are that mapping, so their derivatives are its own, the same
/// at every pixel of the triangle. OpenGL 2.1 picks a level a pixel, biased half a level back.
const FRAGMENT_SHADER: &str = concat!(
    "
#ifdef QUADS
// The quads' geometry stage hands the vertex shader's values on under its own names, with the
// quad's mapping (`QUADS_GEOMETRY`).
#define v_colour q_colour
#define v_uv q_uv
#define v_fog q_fog
#define v_flat_uv q_flat_uv
flat in vec4 q_map_x;
flat in vec4 q_map_y;
flat in float q_map_flags;
#endif
uniform vec4 u_fragment[4];
uniform sampler2D u_texture;
VARYING vec4 v_colour;
VARYING vec2 v_uv;
VARYING float v_fog;
#ifdef CORE
noperspective in vec2 v_flat_uv;
#endif
",
    filtering!(),
    "
#ifdef QUADS
// `view::interface::Mapping::texel` at the pixel, and the colour software takes there. The frame is drawn upside down, so the
// window's rows are software's.
vec4 mapped() {
    int flags = int(q_map_flags + 0.5) - 1;
    float x = gl_FragCoord.x - 0.5;
    float y = gl_FragCoord.y - 0.5;
    PRECISE float across = divided(x + 0.5 - q_map_x.x, q_map_x.y);
    PRECISE float down = divided(y + 0.5 - q_map_y.x, q_map_y.y);
    PRECISE float a = (flags & 4) != 0 ? down : across;
    PRECISE float b = (flags & 4) != 0 ? across : down;
    if ((flags & 1) != 0) {
        a = 1.0 - a;
    }
    if ((flags & 2) != 0) {
        b = 1.0 - b;
    }
    PRECISE float u = q_map_x.z + a * q_map_x.w;
    PRECISE float v = q_map_y.z + b * q_map_y.w;
    ivec2 size = textureSize(u_texture, 0);
    // The four texels around the point, weighed in 256ths as software weighs them
    // (`view::interface::sampled`).
    vec2 most = vec2(size - 1);
    vec2 fixed_at = floor(clamp(vec2(u, v) - 0.5, vec2(0.0), most) * 256.0 + 0.5);
    vec2 first = floor(fixed_at / 256.0);
    vec2 part = (fixed_at - first * 256.0) / 256.0;
    vec2 next = min(first + 1.0, most);
    vec4 above = mix(converted(texelFetch(u_texture, ivec2(first.x, first.y), 0)), converted(texelFetch(u_texture, ivec2(next.x, first.y), 0)), part.x);
    vec4 below = mix(converted(texelFetch(u_texture, ivec2(first.x, next.y), 0)), converted(texelFetch(u_texture, ivec2(next.x, next.y), 0)), part.x);
    return mix(above, below, part.y);
}
#endif
vec4 sampled() {
#ifdef QUADS
    if (q_map_flags > 0.5) {
        return mapped();
    }
#endif
    vec4 lod = u_fragment[2];
#ifdef CORE
    int code = int(lod.w);
    float level = 0.0;
    if (lod.z > 0.5) {
        vec2 size = vec2(textureSize(u_texture, 0));
        vec2 across = dFdx(v_flat_uv) * size;
        vec2 down = dFdy(v_flat_uv) * size;
        float ratio = abs(across.x * down.y - across.y * down.x);
        for (int i = 0; i < 16 && ratio >= 4.0; i++) {
            ratio *= 0.25;
            level += 1.0;
        }
        // `raster::level_part`.
        if (lod.z > 1.5 && ratio > 1.0) {
            level += min(2.0 * (ratio - 1.0) / (ratio + 2.0), 0.999);
        }
        level = max(level + lod.y, 0.0);
    }
    if (code > 0) {
        return leveled(v_uv, level, lod);
    }
    return textureLod(u_texture, v_uv, level);
#else
    return TEXTURE(u_texture, v_uv, lod.x);
#endif
}
void main() {
    vec4 stage = u_fragment[1];
    vec4 texel = vec4(1.0);
    if (stage.w > 0.5) {
        texel = sampled().zyxw;
    }
    vec4 rgba = vec4(pick(stage.x, v_colour.r, texel.r), pick(stage.x, v_colour.g, texel.g),
                     pick(stage.x, v_colour.b, texel.b), pick(stage.y, v_colour.a, texel.a));
    if (stage.z >= 0.0 && floor(clamp(rgba.a, 0.0, 1.0) * 255.0 + 0.5) <= stage.z) {
        discard;
    }
    vec4 fog = u_fragment[0];
    if (fog.w > 0.5) {
        float f = clamp(v_fog, 0.0, 1.0);
        rgba.rgb = rgba.rgb * f + fog.rgb * (1.0 - f);
    }
    // The byte the rasterizer rounds each channel to (`raster::byte`), so that the frame's
    // conversion, whatever its precision, stores that byte, where nothing blends after.
    if (u_fragment[3].x < 0.5) {
        rgba = floor(clamp(rgba, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
    }
    FRAGMENT_COLOUR = rgba;
}
"
);

/// The geometry shader of OpenGL 3.2's triangle program, which draws the rasterizer's pixels as
/// Metal's does (`crate::metal`, `notes/rendering.md` 15). It has each triangle's three corners
/// as the vertex shader leaves them (the clip position, the camera depth, the lit colour, the
/// texture coordinates) and does what `raster::draw_triangles` does with them: clips the triangle
/// at the near and far planes (`raster::clip`, Sutherland–Hodgman, `0 ≤ z` then `z ≤ w`, each
/// cut by `a + (b − a) t`), maps each corner to pixels, depth, fog and attributes over `w`
/// (`raster::to_screen`), and fans the polygon from its first corner. Each fan triangle with
/// area goes out widened by `REACH` (the fragment shader decides coverage), its corners as flat
/// values and its mip level (`raster::level_for`), which the fragment shader interpolates from at
/// the pixel's integer position. A triangle with a corner where `w ≤ 0` after clipping is not
/// drawn (the rasterizer draws it from a corner at the origin).
const CORNERS_GEOMETRY: &str = "
layout(triangles) in;
layout(triangle_strip, max_vertices = 9) out;
uniform vec4 u_vertex[19];
uniform sampler2D u_texture;
in vec4 v_clip[];
in float v_clip_fog[];
in vec4 v_colour[];
in vec2 v_uv[];
PRECISE flat out vec4 g_a_place;
PRECISE flat out vec4 g_b_place;
PRECISE flat out vec4 g_c_place;
PRECISE flat out vec4 g_a_front;
PRECISE flat out vec4 g_b_front;
PRECISE flat out vec4 g_c_front;
PRECISE flat out vec4 g_a_back;
PRECISE flat out vec4 g_b_back;
PRECISE flat out vec4 g_c_back;
PRECISE flat out float g_level;
struct Clip {
    vec4 position;
    float fog;
    vec4 rgba;
    vec2 uv;
};
// A corner on screen: its pixel position and 1 / w; its fog factor and colour over w; its
// alpha and texture coordinates over w, and its depth after the range (`raster::Screen`).
struct Screen {
    vec4 place;
    vec4 front;
    vec4 back;
};
Clip lerp_clip(Clip a, Clip b, float t) {
    Clip made;
    made.fog = a.fog + (b.fog - a.fog) * t;
    made.position = a.position + (b.position - a.position) * t;
    made.rgba = a.rgba + (b.rgba - a.rgba) * t;
    made.uv = a.uv + (b.uv - a.uv) * t;
    return made;
}
float distance_to(Clip c, int plane) {
    return plane == 0 ? c.position.z : c.position.w - c.position.z;
}
Screen to_screen(Clip c) {
    vec4 size = u_vertex[15];
    float inverse_w = divided(1.0, c.position.w);
    Screen made;
    float x = (c.position.x * inverse_w + 1.0) * 0.5 * size.x;
    float y = (1.0 - c.position.y * inverse_w) * 0.5 * size.y;
    float z = size.z + c.position.z * inverse_w * (size.w - size.z);
    made.place = vec4(x, y, inverse_w, 1.0);
    made.front = vec4(c.fog, c.rgba.r, c.rgba.g, c.rgba.b) * inverse_w;
    made.back = vec4(vec3(c.rgba.a, c.uv) * inverse_w, z);
    return made;
}
float edge2(vec2 a, vec2 b, vec2 c) {
    return (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
}
// Corner `v` between `before` and `after` moved out so that both its edges move `REACH` away
// from the triangle (`turn` the sign of its area), at most `REACH_MAX` in all.
vec2 widened(vec2 before, vec2 v, vec2 after, float turn) {
    vec2 into = v - before;
    vec2 out_of = after - v;
    float lengths = length(into) * length(out_of);
    if (turn == 0.0 || !(lengths > 0.0)) {
        return v;
    }
    vec2 first = turn * vec2(into.y, -into.x) / length(into);
    vec2 second = turn * vec2(out_of.y, -out_of.x) / length(out_of);
    vec2 miter = (first + second) / max(1.0 + dot(first, second), 1.0e-3) * REACH;
    float reach = length(miter);
    return reach > REACH_MAX ? v + miter * (REACH_MAX / reach) : v + miter;
}
// `raster::level_for` before the bias: the texels the corners' coordinates span over the
// triangle's pixels, quartered down.
float level_of(Screen s[3], float area) {
    vec2 size = vec2(textureSize(u_texture, 0));
    vec2 uv[3];
    for (int i = 0; i < 3; i++) {
        uv[i] = vec2(divided(s[i].back.y, s[i].place.z), divided(s[i].back.z, s[i].place.z));
    }
    float texels = abs((uv[1].x - uv[0].x) * (uv[2].y - uv[0].y)
                       - (uv[2].x - uv[0].x) * (uv[1].y - uv[0].y)) * size.x * size.y;
    float ratio = divided(texels, abs(area));
    float level = 0.0;
    for (int i = 0; i < 16; i++) {
        if (isnan(ratio) || ratio < 4.0) {
            break;
        }
        ratio *= 0.25;
        level += 1.0;
    }
    // `raster::level_part`, for the blend of two levels; the nearest one truncates it.
    if (ratio > 1.0) {
        level += min(2.0 * (ratio - 1.0) / (ratio + 2.0), 0.999);
    }
    return level;
}
void emit(Clip c[3], Screen s[3], float area) {
    vec4 pixel = u_vertex[8];
    // A triangle whose box holds no pixel centre (a whole number here), or lies off the target,
    // draws nothing, since no centre is inside its edges: many of a distant unit's. The
    // hundredth of a pixel keeps any that the edges' rounding could let through.
    vec2 low = min(min(s[0].place.xy, s[1].place.xy), s[2].place.xy) - 0.01;
    vec2 high = max(max(s[0].place.xy, s[1].place.xy), s[2].place.xy) + 0.01;
    if (any(greaterThan(ceil(low), floor(high))) || any(lessThan(high, vec2(0.0)))
        || any(greaterThan(low * pixel.xy, vec2(1.0)))) {
        return;
    }
    float level = level_of(s, area);
    for (int k = 0; k < 3; k++) {
        vec2 screen = widened(s[(k + 2) % 3].place.xy, s[k].place.xy, s[(k + 1) % 3].place.xy,
                              sign(area));
        vec2 window = (screen + 0.5) * 2.0 * pixel.xy - 1.0;
        float w = c[k].position.w;
        gl_Position = vec4(window * w, 2.0 * c[k].position.z - w, w);
        g_a_place = s[0].place;
        g_b_place = s[1].place;
        g_c_place = s[2].place;
        g_a_front = s[0].front;
        g_b_front = s[1].front;
        g_c_front = s[2].front;
        g_a_back = s[0].back;
        g_b_back = s[1].back;
        g_c_back = s[2].back;
        g_level = level;
        EmitVertex();
    }
    EndPrimitive();
}
void draw(Clip c0, Clip c1, Clip c2) {
    if (c0.position.w <= 0.0 || c1.position.w <= 0.0 || c2.position.w <= 0.0) {
        return;
    }
    Clip c[3] = Clip[3](c0, c1, c2);
    Screen s[3] = Screen[3](to_screen(c0), to_screen(c1), to_screen(c2));
    float area = edge2(s[0].place.xy, s[1].place.xy, s[2].place.xy);
    if (area == 0.0 || isnan(area) || isinf(area)) {
        return;
    }
    emit(c, s, area);
}
void main() {
    // Nearly every triangle is wholly between the near and far planes: the clipping below would
    // return it as it is, at the cost of its arrays, a seventh of the frame's GPU time.
    vec3 near = vec3(v_clip[0].z, v_clip[1].z, v_clip[2].z);
    vec3 far = vec3(v_clip[0].w, v_clip[1].w, v_clip[2].w) - near;
    if (all(greaterThanEqual(near, vec3(0.0))) && all(greaterThanEqual(far, vec3(0.0)))) {
        draw(Clip(v_clip[0], v_clip_fog[0], v_colour[0], v_uv[0]),
             Clip(v_clip[1], v_clip_fog[1], v_colour[1], v_uv[1]),
             Clip(v_clip[2], v_clip_fog[2], v_colour[2], v_uv[2]));
        return;
    }
    Clip polygon[5];
    int count = 3;
    for (int k = 0; k < 3; k++) {
        polygon[k] = Clip(v_clip[k], v_clip_fog[k], v_colour[k], v_uv[k]);
    }
    for (int plane = 0; plane < 2; plane++) {
        Clip next[5];
        int kept = 0;
        for (int i = 0; i < count; i++) {
            Clip a = polygon[i];
            Clip b = polygon[(i + 1) % count];
            float da = distance_to(a, plane);
            float db = distance_to(b, plane);
            if (da >= 0.0 && kept < 5) {
                next[kept] = a;
                kept++;
            }
            if ((da >= 0.0) != (db >= 0.0) && kept < 5) {
                next[kept] = lerp_clip(a, b, divided(da, da - db));
                kept++;
            }
        }
        for (int i = 0; i < kept; i++) {
            polygon[i] = next[i];
        }
        count = kept;
    }
    for (int i = 1; i + 1 < count; i++) {
        draw(polygon[0], polygon[i], polygon[i + 1]);
    }
}
";

/// The geometry shader of OpenGL 3.2's interface quads' program: each triangle passed on as it
/// is, with its quad's mapping (`crate::device`'s `push_quad`) as flat values for the fragment
/// shader to pick every pixel's texel by, as software does. A quad's corners go as two
/// triangles, `0 1 2` and `2 1 3`: the second corner is every triangle's second, and the third
/// is the first triangle's third and the second's first, told apart by its normal (the fourth
/// corner's is zero).
const QUADS_GEOMETRY: &str = "
layout(triangles) in;
layout(triangle_strip, max_vertices = 3) out;
in vec4 v_colour[];
in vec2 v_uv[];
in float v_fog[];
noperspective in vec2 v_flat_uv[];
in vec3 v_normal[];
out vec4 q_colour;
out vec2 q_uv;
out float q_fog;
noperspective out vec2 q_flat_uv;
flat out vec4 q_map_x;
flat out vec4 q_map_y;
flat out float q_map_flags;
void main() {
    // Chosen by value, not by a computed index: Mesa's llvmpipe read `v_normal[third]` as
    // another corner's (2026-12-21), and every mapped picture lost its rows.
    bool last = v_normal[2].y > 0.0;
    vec3 third_normal = last ? v_normal[2] : v_normal[0];
    float third_u = last ? v_uv[2].x : v_uv[0].x;
    bool mapped = v_normal[1].y > 0.0 && third_normal.y > 0.0;
    for (int k = 0; k < 3; k++) {
        gl_Position = gl_in[k].gl_Position;
        q_colour = v_colour[k];
        q_uv = v_uv[k];
        q_fog = v_fog[k];
        q_flat_uv = v_flat_uv[k];
        q_map_x = vec4(v_normal[1], v_uv[1].x);
        q_map_y = vec4(third_normal, third_u);
        q_map_flags = mapped ? v_uv[1].y : 0.0;
        EmitVertex();
    }
    EndPrimitive();
}
";

/// The fragment shader of OpenGL 3.2's triangle program: `raster::fill` and `raster::pixel` at
/// the pixel's integer position, from the corners the geometry shader gives every fragment
/// (`CORNERS_GEOMETRY`): the rasterizer's edge weights, its inside test and top-left rule (the
/// rest discarded), perspective-correct attributes, the depth it writes and the triangle's mip
/// level, then texture stage 0, the alpha test and the fog as `FRAGMENT_SHADER` has them. The
/// frame is drawn upside down (`render::gpu`), so the window's rows are the rasterizer's.
const CORNERS_FRAGMENT: &str = concat!(
    "
uniform vec4 u_fragment[4];
uniform sampler2D u_texture;
flat in vec4 g_a_place;
flat in vec4 g_b_place;
flat in vec4 g_c_place;
flat in vec4 g_a_front;
flat in vec4 g_b_front;
flat in vec4 g_c_front;
flat in vec4 g_a_back;
flat in vec4 g_b_back;
flat in vec4 g_c_back;
flat in float g_level;
",
    filtering!(),
    "
// Precise, so that no driver fuses a product into the difference (`raster::edge` rounds each):
// AMD's did, and a model's layers at nearly one depth then hid each other otherwise.
float edge(vec4 a, vec4 b, float x, float y) {
    PRECISE float first = (b.x - a.x) * (y - a.y);
    PRECISE float second = (b.y - a.y) * (x - a.x);
    PRECISE float difference = first - second;
    return difference;
}
void main() {
    vec4 p[3] = vec4[3](g_a_place, g_b_place, g_c_place);
    vec4 f[3] = vec4[3](g_a_front, g_b_front, g_c_front);
    vec4 k[3] = vec4[3](g_a_back, g_b_back, g_c_back);
    float area = edge(p[0], p[1], p[2].x, p[2].y);
    // Wound clockwise as the rasterizer winds it, so that the weights are positive inside.
    if (area < 0.0) {
        vec4 t = p[1]; p[1] = p[2]; p[2] = t;
        t = f[1]; f[1] = f[2]; f[2] = t;
        t = k[1]; k[1] = k[2]; k[2] = t;
    }
    float inverse_area = divided(1.0, abs(area));
    float x = gl_FragCoord.x - 0.5;
    float y = gl_FragCoord.y - 0.5;
    PRECISE float weights[3] = float[3](edge(p[1], p[2], x, y), edge(p[2], p[0], x, y),
                                        edge(p[0], p[1], x, y));
    bool inside = true;
    for (int i = 0; i < 3; i++) {
        vec4 a = p[(i + 1) % 3];
        vec4 c = p[(i + 2) % 3];
        float dx = c.x - a.x;
        float dy = c.y - a.y;
        bool owns = (dy == 0.0 && dx > 0.0) || dy < 0.0;
        inside = inside && (weights[i] > 0.0 || (weights[i] == 0.0 && owns));
    }
    if (!inside) {
        discard;
    }
    PRECISE float b[3] = float[3](weights[0] * inverse_area, weights[1] * inverse_area,
                                  weights[2] * inverse_area);
    PRECISE float depth = ((0.0 + b[0] * k[0].w) + b[1] * k[1].w) + b[2] * k[2].w;
    float inverse_w = ((0.0 + b[0] * p[0].z) + b[1] * p[1].z) + b[2] * p[2].z;
    float w = divided(1.0, inverse_w);
    float attributes[7];
    for (int a = 0; a < 7; a++) {
        float sum = 0.0;
        for (int i = 0; i < 3; i++) {
            float value = a < 4 ? f[i][a] : k[i][a - 4];
            sum += b[i] * value;
        }
        attributes[a] = sum * w;
    }
    vec4 colour = vec4(attributes[1], attributes[2], attributes[3], attributes[4]);
    vec2 uv = vec2(attributes[5], attributes[6]);
    vec4 stage = u_fragment[1];
    // When alpha is the vertex's alone, the alpha test below is decided before any texel is
    // fetched, as `raster::shade` decides it: the transparent parts of blending passes cost no
    // filtering.
    if (stage.y < 0.5 && stage.z >= 0.0
        && floor(clamp(colour.a, 0.0, 1.0) * 255.0 + 0.5) <= stage.z) {
        discard;
    }
    vec4 texel = vec4(1.0);
    if (stage.w > 0.5) {
        vec4 lod = u_fragment[2];
        int code = int(lod.w);
        float chosen = lod.z > 0.5 ? max(g_level + lod.y, 0.0) : 0.0;
        if (code > 0) {
            texel = leveled(uv, chosen, lod).zyxw;
        } else {
            texel = textureLod(u_texture, uv, chosen).zyxw;
        }
    }
    vec4 rgba = vec4(pick(stage.x, colour.r, texel.r), pick(stage.x, colour.g, texel.g),
                     pick(stage.x, colour.b, texel.b), pick(stage.y, colour.a, texel.a));
    if (stage.z >= 0.0 && floor(clamp(rgba.a, 0.0, 1.0) * 255.0 + 0.5) <= stage.z) {
        discard;
    }
    vec4 fog = u_fragment[0];
    if (fog.w > 0.5) {
        float factor = clamp(attributes[0], 0.0, 1.0);
        rgba.rgb = rgba.rgb * factor + fog.rgb * (1.0 - factor);
    }
    if (u_fragment[3].x < 0.5) {
        rgba = floor(clamp(rgba, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
    }
    FRAGMENT_COLOUR = rgba;
    gl_FragDepth = depth;
}
"
);

/// OpenGL's program compiled and linked on `gl`, its samplers on units 0 (the texture) and 1
/// (the ground's light map), as the device's interface.
fn api(mut gl: Gl, exact: Exact) -> Result<Api, String> {
    let vertex_source = format!(
        "#define SNAP {:?}\n#define NUDGE {:?}\n{}{VERTEX_SHADER}",
        gpu::SNAP,
        gpu::NUDGE,
        exact!()
    );
    assert!(vertex_source.starts_with("#define SNAP"), "the snapping constants first");
    let program = gl.program(&vertex_source, FRAGMENT_SHADER)?;
    let plain = shader(&mut gl, program)?;
    // Apple's OpenGL runs on Metal and emulates the geometry stage: the programs that use one
    // drew Waterloo's scene in 284 ms rather than 2.8 (2026-11-28), and Metal, the default
    // renderer there, draws the rasterizer's pixels itself. So there they are only for
    // comparisons, unless asked for.
    let emulated = gl.describe().starts_with("Apple");
    let wanted = exact == Exact::Always || !emulated;
    let more = if gl.profile() == GlProfile::Core32 && wanted {
        match more(&mut gl, &vertex_source) {
            Ok(made) => Some(Box::new(made)),
            Err(error) => {
                eprintln!("OpenGL 3.2's programs: {error}");
                None
            }
        }
    } else {
        None
    };
    gl.use_program(&plain.program);
    assert!(plain.locations.0 != plain.locations.1, "two arrays apart");
    Ok(Api::OpenGl { gl: Box::new(gl), plain, more, using: GlUse::Plain })
}

/// OpenGL 3.2's triangle and interface quads' programs, each with a geometry stage.
fn more(gl: &mut Gl, vertex_source: &str) -> Result<GlMore, String> {
    let geometry = format!(
        "#define REACH {:?}\n#define REACH_MAX {:?}\n{}{CORNERS_GEOMETRY}",
        gpu::REACH,
        gpu::REACH_MAX,
        exact!()
    );
    let program = gl.program_with_geometry(vertex_source, &geometry, CORNERS_FRAGMENT)?;
    let corners = shader(gl, program)?;
    let fragment = format!("#define QUADS 1\n{FRAGMENT_SHADER}");
    let program = gl.program_with_geometry(vertex_source, QUADS_GEOMETRY, &fragment)?;
    let quads = shader(gl, program)?;
    assert!(corners.locations.0 >= 0 && quads.locations.0 >= 0, "their constants");
    assert!(fragment.starts_with("#define QUADS"), "the quads' fragment shader");
    Ok(GlMore { corners, quads })
}

/// `program`'s constants' locations, its samplers set to units 0 (the texture) and 1 (the
/// ground's light map).
fn shader(gl: &mut Gl, program: GlProgram) -> Result<GlShader, String> {
    let vertex = gl.uniform(&program, "u_vertex").ok_or("no u_vertex")?;
    let fragment = gl.uniform(&program, "u_fragment").ok_or("no u_fragment")?;
    gl.use_program(&program);
    if let Some(sampler) = gl.uniform(&program, "u_texture") {
        gl.uniform_int(sampler, 0);
    }
    if let Some(sampler) = gl.uniform(&program, "u_light") {
        gl.uniform_int(sampler, 1);
    }
    assert!(vertex >= 0 && fragment >= 0, "both constant arrays");
    assert!(vertex != fragment, "two arrays apart");
    Ok(GlShader { program, locations: (vertex, fragment) })
}

/// Whether OpenGL 3.2's programs that draw the rasterizer's pixels and map the interface as
/// software does are made: where the driver runs a geometry stage natively, or always.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exact {
    Native,
    #[cfg_attr(not(test), allow(dead_code, reason = "the comparisons ask for it"))]
    Always,
}

/// A device drawing `width × height` frames with no window, or why OpenGL could not start.
pub fn offscreen(width: u32, height: u32) -> Result<Device, String> {
    offscreen_with(width, height, Exact::Native)
}

/// [`offscreen`], making the exact programs as `exact` says.
#[cfg_attr(not(test), allow(dead_code, reason = "the comparisons ask for it"))]
pub fn offscreen_with(width: u32, height: u32, exact: Exact) -> Result<Device, String> {
    let gl = Gl::offscreen(width, height).map_err(|e| format!("OpenGL: {e:?}"))?;
    let device = Device::with(api(gl, exact)?)?;
    assert_eq!(device.size(), (width, height), "the frame asked for");
    assert!(format!("{device:?}").contains("OpenGL"), "the OpenGL interface");
    assert!(
        device.describe().contains("Core32") || device.describe().contains("Legacy21"),
        "a profile"
    );
    Ok(device)
}

/// A device drawing `width × height` frames and showing them on `window`, each waiting for the
/// display's refresh when `vsync`, or why OpenGL could not start there.
pub fn on_window(
    window: &platform::Window,
    (width, height): (u32, u32),
    vsync: bool,
) -> Result<Device, String> {
    let gl = Gl::on_window(window, width, height, vsync)
        .map_err(|e| format!("OpenGL on the window: {e:?}"))?;
    let device = Device::with(api(gl, Exact::Native)?)?;
    assert_eq!(device.size(), (width, height), "the frame asked for");
    assert!(format!("{device:?}").contains("OpenGL"), "the OpenGL interface");
    assert!(
        device.describe().contains("Core32") || device.describe().contains("Legacy21"),
        "a profile"
    );
    Ok(device)
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::device::Device;
    use render::command::{Command, List, Pools, Recorded, Viewport};
    use render::math::{IDENTITY, perspective};
    use render::raster::{Blend, Cull, Depth, Fog, Lighting, Source, State, Target, Texture};
    use render::raster::{Transform, Vertex};

    /// Which GPU backend a comparison draws through.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Gpu {
        OpenGl,
        #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "compared on macOS"))]
        Metal,
    }

    /// Whether OpenGL here is Mesa's llvmpipe, which runs the shaders on the CPU through LLVM
    /// (a Linux machine with no GPU driver, as under Xvfb): it rounds a few pixels otherwise,
    /// within a level or two, and the comparisons take its own bounds.
    pub(crate) fn llvmpipe() -> bool {
        let found = super::offscreen(8, 8).is_ok_and(|d| d.describe().contains("llvmpipe"));
        assert!(!found || cfg!(not(target_os = "macos")), "Apple's OpenGL is its own");
        found
    }

    /// A device of `gpu` drawing `width × height` frames offscreen, or `None` where it cannot
    /// start (no context or no device on this machine).
    pub(crate) fn device(gpu: Gpu, width: u32, height: u32) -> Option<Device> {
        let made: Result<Device, String> = match gpu {
            Gpu::OpenGl => super::offscreen_with(width, height, super::Exact::Always),
            #[cfg(target_os = "macos")]
            Gpu::Metal => crate::metal::offscreen(width, height),
            #[cfg(not(target_os = "macos"))]
            Gpu::Metal => Err("no Metal".to_owned()),
        };
        made.ok()
    }

    /// Two frames' difference: the largest channel apart, the mean, the share of pixels past a
    /// tolerance ([`difference`]).
    pub(crate) type Difference = (u32, f64, f64);

    /// Per-channel differences between two frames: the largest, the mean over every channel,
    /// and the share of pixels with a channel more than `tolerance` apart.
    pub(crate) fn difference(a: &[u32], b: &[u32], tolerance: u32) -> Difference {
        assert_eq!(a.len(), b.len(), "frames of one size");
        let (mut largest, mut sum, mut beyond) = (0u32, 0u64, 0u64);
        for (x, y) in a.iter().zip(b) {
            let channels = [16, 8, 0].map(|s| (x >> s & 0xff).abs_diff(y >> s & 0xff));
            largest = largest.max(channels[0].max(channels[1]).max(channels[2]));
            sum += u64::from(channels[0] + channels[1] + channels[2]);
            beyond += u64::from(channels.iter().any(|c| *c > tolerance));
        }
        #[allow(clippy::cast_precision_loss, reason = "a frame's pixels")]
        let (mean, share) = (sum as f64 / (a.len() * 3) as f64, beyond as f64 / a.len() as f64);
        (largest, mean, share)
    }

    /// Writes two frames compared and where they differ to `folder` as `{name}-software.bmp`,
    /// `{name}-gpu.bmp` and `{name}-difference.bmp` (each channel's difference times eight),
    /// for eyes.
    pub(crate) fn save_compared(
        folder: &std::path::Path,
        name: &str,
        size: (u32, u32),
        (software, drawn): (&[u32], &[u32]),
    ) {
        assert_eq!(software.len(), drawn.len(), "frames of one size");
        assert_eq!(software.len(), (size.0 * size.1) as usize, "frames of the size");
        std::fs::create_dir_all(folder).unwrap();
        let apart: Vec<u32> = software
            .iter()
            .zip(drawn)
            .map(|(a, b)| {
                let channel = |s: u32| ((a >> s & 0xff).abs_diff(b >> s & 0xff) * 8).min(255) << s;
                channel(16) | channel(8) | channel(0)
            })
            .collect();
        let save = |kind: &str, pixels: &[u32]| {
            let path = folder.join(format!("{name}-{kind}.bmp"));
            crate::hud::tests::save_bmp(&path, size, pixels);
        };
        save("software", software);
        save("gpu", drawn);
        save("difference", &apart);
    }

    /// Records with `record` and draws it through software and `gpu`: the software frame and
    /// the GPU's, or `None` for the GPU where it cannot start (headless machines).
    pub(crate) fn both<'t>(
        gpu: Gpu,
        (width, height): (u32, u32),
        record: &dyn Fn(&mut List<'_, '_, 't>),
    ) -> (Vec<u32>, Option<Vec<u32>>) {
        let size = (width * height) as usize;
        let (mut software, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
        let mut commands = vec![Command::Clear { colour: 0, depth: 1.0 }; 256];
        let (mut vertices, mut indices) = (vec![Vertex::default(); 1 << 16], vec![0u16; 1 << 17]);
        let mut points =
            vec![render::raster::Point2 { x: 0.0, y: 0.0, z: 0.0, colour: 0 }; 1 << 15];
        let mut target = Target::new(width, height, &mut software, &mut depth);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut points,
        };
        render::software::draw(&mut target, pools, |list| record(list));
        let Some(mut device) = device(gpu, width, height) else { return (software, None) };
        eprintln!("{gpu:?}: {}", device.describe());
        device.begin();
        let mut sink = |recorded: &Recorded<'_, 't>| device.execute(recorded);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut points,
        };
        let mut list = List::new(Viewport::whole(width, height), pools, &mut sink);
        record(&mut list);
        assert!(list.finish() > 0, "triangles drawn");
        let mut drawn = vec![0u32; size];
        device.read(&mut drawn).unwrap();
        (software, Some(drawn))
    }

    /// The fixed-function features the game draws with, on a few triangles through both
    /// backends: a textured, mipmapped quad under fog in perspective, a lit triangle, an
    /// alpha-blended one, an additive one and an alpha-tested texture. The frames agree within a
    /// few levels a channel; edges, where the two rasterize a pixel differently, may differ more.
    /// Skipped where OpenGL cannot start.
    #[test]
    fn opengl_draws_the_features_as_software_does() {
        let (software, opengl) = features(Gpu::OpenGl);
        let Some(opengl) = opengl else {
            eprintln!("no OpenGL context; skipping");
            return;
        };
        let (largest, mean, share) = difference(&software, &opengl, 8);
        eprintln!(
            "features: max {largest}, mean {mean:.3}, {:.2}% of pixels past 8",
            share * 100.0
        );
        // OpenGL 3.2 draws the rasterizer's pixels (max 0 on Apple silicon, 2026-11-28); OpenGL
        // 2.1 interpolates as the GPU does and picks a level a pixel, so the grazing ground
        // differs and only the looser bound holds. Mesa's llvmpipe (Linux, 2026-12-21): max 1,
        // mean 0.015, no pixel past 8.
        let core = super::offscreen(8, 8).is_ok_and(|d| d.describe().contains("Core32"));
        let (mean_max, share_max) = match (core, llvmpipe()) {
            (true, false) => (0.01, 0.0005),
            (true, true) => (0.03, 0.0005),
            (false, _) => (2.5, 0.05),
        };
        assert!(mean < mean_max, "close on average: {mean}");
        assert!(share < share_max, "few pixels apart: {share}");
    }

    /// The features' scene through software and `gpu` at 160 x 120.
    pub(crate) fn features(gpu: Gpu) -> (Vec<u32>, Option<Vec<u32>>) {
        let texels: Vec<u32> = (0..64u32 * 64)
            .map(|i| if (i % 64 / 8 + i / 64 / 8) % 2 == 0 { 0xffe0_c080 } else { 0x2040_6080 })
            .collect();
        let half: Vec<u32> = vec![0xff90_8070; 32 * 32];
        let levels = [Texture { width: 32, height: 32, texels: &half, levels: &[] }];
        let texture = Texture { width: 64, height: 64, texels: &texels, levels: &levels };
        let at = |x: f32, y: f32, z: f32, colour: u32, uv: [f32; 2]| Vertex {
            position: [x, y, z],
            normal: [0.0, 0.0, -1.0],
            colour,
            uv,
        };
        let ground = [
            at(-4.0, -1.0, 2.0, 0xffff_ffff, [0.0, 0.0]),
            at(4.0, -1.0, 2.0, 0xffff_ffff, [4.0, 0.0]),
            at(-4.0, -1.0, 20.0, 0xffff_ffff, [0.0, 8.0]),
            at(4.0, -1.0, 20.0, 0xffff_ffff, [4.0, 8.0]),
        ];
        let flat = |x: f32, y: f32, colour: u32| at(x, y, 0.5, colour, [x, y]);
        let lit = [
            flat(-0.9, 0.9, 0xff00_0000),
            flat(-0.1, 0.9, 0xff00_0000),
            flat(-0.9, 0.1, 0xff00_0000),
        ];
        let blended = [
            flat(-0.5, 0.6, 0x80ff_2000),
            flat(0.4, 0.7, 0x8020_ff00),
            flat(0.0, -0.2, 0x802000ff),
        ];
        let added =
            [flat(0.1, 0.9, 0x80ff_ff00), flat(0.9, 0.9, 0x80ff_ff00), flat(0.5, 0.2, 0x80ff_ff00)];
        let projection = perspective(1.0, 0.75, 1.0, 100.0);
        let fogged = Transform { world_view: IDENTITY, projection };
        let screen = Transform { world_view: IDENTITY, projection: IDENTITY };
        let fog = Fog { colour: 0xff60_80a0, start: 5.0, end: 18.0 };
        let sun = Lighting {
            ambient: [0.3; 3],
            sun: Some(([0.3, -0.2, 1.0], [0.6, 0.5, 0.4])),
            material: [0.9, 0.6, 0.3, 1.0],
            vertex_colour: false,
        };
        let open = State { cull: Cull::None, ..State::USUAL };
        let compared = both(gpu, (160, 120), &|list| {
            list.clear(0x0020_2830, 1.0);
            let ground_state = State { fog: Some(fog), mip: true, mip_bias: -1.0, ..open };
            list.draw_triangles(
                &ground_state,
                &fogged,
                &ground,
                &[0, 1, 2, 2, 1, 3],
                Some(&texture),
            );
            list.draw_triangles(&State { lighting: Some(sun), ..open }, &screen, &lit, &[], None);
            let alpha = State { blend: Blend::Alpha, depth: Depth::Test, ..open };
            list.draw_triangles(&alpha, &screen, &blended, &[], None);
            let additive = State { blend: Blend::Additive, depth: Depth::Off, ..open };
            list.draw_triangles(&additive, &screen, &added, &[], None);
            let tested = State { alpha: Source::Texture, alpha_above: Some(0x80), ..open };
            let quad = [
                flat(0.3, -0.3, 0xffff_ffff),
                flat(0.9, -0.3, 0xffff_ffff),
                flat(0.3, -0.9, 0xffff_ffff),
            ];
            list.draw_triangles(&tested, &screen, &quad, &[], Some(&texture));
        });
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game");
        if let (software, Some(drawn)) = (&compared.0, &compared.1) {
            if root.exists() {
                let folder = root.join("compare/features");
                save_compared(&folder, &format!("{gpu:?}"), (160, 120), (software, drawn));
            }
        }
        compared
    }

    /// Triangles the rasterizer clips (`raster::clip`), through software and `gpu` at 160 x 120:
    /// a textured, mipmapped, fogged ground from behind the camera to past the far plane, so that
    /// its triangles cross both planes and some have corners where `w ≤ 0`, and a lit, blended
    /// triangle leaning through the near plane. The frames are written to `game/compare/clipped/`.
    pub(crate) fn clipped(gpu: Gpu, trilinear: bool) -> (Vec<u32>, Option<Vec<u32>>) {
        let texels: Vec<u32> = (0..32u32 * 32)
            .map(|i| if (i % 32 / 4 + i / 32 / 4) % 2 == 0 { 0xffd0_b070 } else { 0xff30_5070 })
            .collect();
        let half: Vec<u32> = vec![0xff80_9060; 16 * 16];
        let levels = [Texture { width: 16, height: 16, texels: &half, levels: &[] }];
        let texture = Texture { width: 32, height: 32, texels: &texels, levels: &levels };
        let at = |x: f32, y: f32, z: f32, colour: u32, uv: [f32; 2]| Vertex {
            position: [x, y, z],
            normal: [0.3, 0.8, -0.5],
            colour,
            uv,
        };
        // Rows of ground from 6 behind the camera to 80 ahead (the far plane is at 40).
        let mut ground = Vec::new();
        let mut indices: Vec<u16> = Vec::new();
        let depths = [-6.0f32, -0.5, 0.7, 3.0, 9.0, 25.0, 80.0];
        for (row, depth) in (0u16..).zip(depths) {
            for (column, x) in (0u16..).zip([-9.0f32, -2.5, 3.0, 9.0]) {
                let shade =
                    0xff00_0000 | (u32::from(row) * 0x20_1810 + u32::from(column) * 0x0c_2030);
                ground.push(at(x, -0.6 + 0.05 * f32::from(column), depth, shade, [x, depth]));
            }
            if row > 0 {
                for column in 0..3u16 {
                    let (a, b) = ((row - 1) * 4 + column, row * 4 + column);
                    indices.extend_from_slice(&[a, a + 1, b, b, a + 1, b + 1]);
                }
            }
        }
        let leaning = [
            at(-0.6, 0.3, -0.4, 0x80ff_4020, [0.0, 0.0]),
            at(0.9, 0.6, 4.0, 0x8020_ff40, [1.0, 0.0]),
            at(0.2, -0.5, 1.5, 0x804020ff, [0.0, 1.0]),
        ];
        let projection = perspective(1.0, 0.75, 1.0, 40.0);
        let camera = Transform { world_view: IDENTITY, projection };
        let fog = Fog { colour: 0xff60_80a0, start: 5.0, end: 35.0 };
        let sun = Lighting {
            ambient: [0.4; 3],
            sun: Some(([0.3, -0.6, 1.0], [0.6, 0.5, 0.4])),
            material: [0.9, 0.7, 0.5, 0.8],
            vertex_colour: true,
        };
        let open = State { cull: Cull::None, ..State::USUAL };
        let compared = both(gpu, (160, 120), &|list| {
            list.clear(0x0020_2830, 1.0);
            list.blend_levels(trilinear);
            let ground_state = State { fog: Some(fog), mip: true, ..open };
            list.draw_triangles(&ground_state, &camera, &ground, &indices, Some(&texture));
            let lit =
                State { lighting: Some(sun), blend: Blend::Alpha, depth: Depth::Test, ..open };
            list.draw_triangles(&lit, &camera, &leaning, &[], None);
        });
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game");
        if let (software, Some(drawn)) = (&compared.0, &compared.1) {
            if root.exists() {
                let folder = root.join(if trilinear {
                    "compare/clipped-blended"
                } else {
                    "compare/clipped"
                });
                save_compared(&folder, &format!("{gpu:?}"), (160, 120), (software, drawn));
            }
        }
        compared
    }

    /// The clipped triangles ([`clipped`]) through OpenGL against software: OpenGL 3.2 clips
    /// and interpolates them as the rasterizer does (`CORNERS_GEOMETRY`), so the frames agree
    /// within a level of rounding; OpenGL 2.1 only on average. Skipped where OpenGL cannot start.
    #[test]
    fn opengl_draws_clipped_triangles_as_software_does() {
        let (software, opengl) = clipped(Gpu::OpenGl, false);
        assert!(software.iter().filter(|p| **p != 0x0020_2830).count() > 3000, "drawn");
        let Some(opengl) = opengl else {
            eprintln!("no OpenGL context; skipping");
            return;
        };
        let (largest, mean, share) = difference(&software, &opengl, 8);
        eprintln!("OpenGl clipped: max {largest}, mean {mean:.4}, {share:.5} past 8");
        let core = super::offscreen(8, 8).is_ok_and(|d| d.describe().contains("Core32"));
        let (mean_max, share_max) = if core { (0.01, 0.0005) } else { (2.5, 0.05) };
        assert!(mean < mean_max, "close on average: {mean}");
        assert!(share < share_max, "few pixels apart: {share}");
    }

    /// The clipped ground with the two mip levels around blended (the "Trilinear Filter"
    /// option), through OpenGL against software: held to the nearest level's bounds. Skipped
    /// where OpenGL cannot start.
    #[test]
    fn opengl_blends_mip_levels_as_software_does() {
        let (software, Some(opengl)) = clipped(Gpu::OpenGl, true) else {
            eprintln!("no OpenGL context; skipping");
            return;
        };
        assert!(software != clipped(Gpu::OpenGl, false).0, "blending shows");
        let (largest, mean, share) = difference(&software, &opengl, 8);
        eprintln!("OpenGl blended: max {largest}, mean {mean:.4}, {share:.5} past 8");
        let core = super::offscreen(8, 8).is_ok_and(|d| d.describe().contains("Core32"));
        let (mean_max, share_max) = if core { (0.01, 0.0005) } else { (2.5, 0.05) };
        assert!(mean < mean_max, "close on average: {mean}");
        assert!(share < share_max, "few pixels apart: {share}");
    }

    /// Waterloo drawn as the game draws it (textured terrain, its units) from the top-down and
    /// the perspective cameras at 800 x 600, in software and through `gpu`: for each camera its
    /// name and the frames' difference (largest, mean, share of pixels past 16). `None` without
    /// the user's data or the GPU.
    pub(crate) fn waterloo(gpu: Gpu) -> Option<Vec<(&'static str, Difference)>> {
        waterloo_with(gpu, false)
    }

    /// [`waterloo`], with the in-game HUD (`crate::hud::IN_GAME_FORM`) and its minimap drawn
    /// over the scene when `hud`, as the game's frame has it: in software over the pixels,
    /// through the GPU as quads over its frame. The frames are written to `game/compare/waterloo/`.
    pub(crate) fn waterloo_with(gpu: Gpu, hud: bool) -> Option<Vec<(&'static str, Difference)>> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/textures").exists() {
            eprintln!("no game data; skipping");
            return None;
        }
        if device(gpu, 8, 8).is_none() {
            eprintln!("no {gpu:?}; skipping");
            return None;
        }
        let mut world = crate::scene::World::load(&root, scenario.to_str().unwrap()).unwrap();
        let colours = world.colours.clone();
        let loaded = crate::scene::Textures::load(&root, &world);
        let levels = loaded.level_textures();
        let textures = loaded.textures(&levels);
        let sets = loaded.sets(&textures);
        let bytes = std::fs::read(&scenario).unwrap();
        let units = crate::scene::Units::load(&root, &bytes).unwrap();
        let models = crate::scene::models_of(&units);
        let image_levels = crate::scene::image_level_textures(&units);
        let images = crate::scene::textures_of(&units, &image_levels);
        let shown = crate::scene::Models::of(&models, &images, Some(&units));
        // With the HUD, the minimap over it as the game draws it (`main::overlay`): the
        // simulation's world under player 1's fog, its markers, and the view's outline.
        let mut simulation =
            hud.then(|| crate::sim::Sim::from_path(&root, scenario.to_str().unwrap()).unwrap());
        let map = world.map().unwrap();
        #[allow(clippy::cast_precision_loss)]
        let side = map.side() as f32;
        let (width, height) = (800u32, 600u32);
        let cameras = [
            ("top-down", view::scene::Camera::top_down((side / 2.0, side / 2.0, 0.0), 4.0)),
            ("perspective", view::scene::Camera::perspective((side / 2.0, side / 2.0), 0.0, 1.0)),
        ];
        let form = hud.then(|| crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap());
        let running = simulation.as_mut().map(|s| s.world().unwrap());
        let players = crate::scene::player_palette(&[]);
        let mut found = Vec::new();
        for (name, camera) in cameras {
            let draw = |on_gpu: bool| {
                let mut frame = crate::scene::Frame::new(width, height);
                if on_gpu {
                    frame.use_gpu(device(gpu, width, height).unwrap());
                }
                let mut pixels = vec![0u32; (width * height) as usize];
                let inputs = (&sets[..], Some(&shown));
                frame.draw(&map, (&colours, &[]), inputs, &camera, (width, height), &mut pixels);
                let Some(form) = &form else {
                    assert_eq!(frame.read(&mut pixels), on_gpu, "the GPU's frame is read back");
                    return pixels;
                };
                let quads = frame.quads();
                assert_eq!(quads.is_some(), on_gpu, "quads over a GPU's frame");
                let mut canvas = view::interface::Canvas { pixels: &mut pixels, quads };
                assert!(form.draw(width, height, false, &mut canvas) > 0, "the HUD drawn");
                if let Some(running) = running.as_deref() {
                    let palette =
                        view::Palette { terrain: &colours, players: &players, tints: &[] };
                    let seen = (running, 1, &[][..]);
                    let size = (width, height);
                    let covered = form.draw_minimap(seen, palette, (&camera, size), &mut canvas);
                    assert!(covered > 10_000, "the minimap drawn: {covered}");
                }
                assert_eq!(frame.present(&mut pixels, None, true), on_gpu, "shown and read back");
                pixels
            };
            let (software, drawn) = (draw(false), draw(true));
            if !hud {
                // The GPU path's recording (retained meshes, one list) executed in software is
                // software's frame: what remains is the backend's.
                let size = (width * height) as usize;
                let (mut retained, mut depth) = (vec![0u32; size], vec![1.0f32; size]);
                let mut target = Target::new(width, height, &mut retained, &mut depth);
                let mut sink =
                    |recorded: &Recorded<'_, '_>| render::software::execute(recorded, &mut target);
                let mut frame = crate::scene::Frame::new(width, height);
                let inputs = (&sets[..], Some(&shown));
                let at = (width, height);
                frame.record_retained(&map, (&colours, &[]), inputs, &camera, at, &mut sink);
                let (largest, mean, _) = difference(&software, &retained, 16);
                eprintln!("{name}: the GPU's recording in software: max {largest}, mean {mean:.4}");
                assert!(largest <= 1, "{name}: the recordings draw the same frame");
            }
            let shot = format!("{gpu:?}-{name}{}", if hud { "-hud" } else { "" });
            let folder = root.join("game/compare/waterloo");
            save_compared(&folder, &shot, (width, height), (&software, &drawn));
            let (largest, mean, share) = difference(&software, &drawn, 16);
            eprintln!(
                "{gpu:?} {name}: max {largest}, mean {mean:.3}, {:.2}% past 16",
                share * 100.0
            );
            found.push((name, (largest, mean, share)));
        }
        Some(found)
    }

    /// Waterloo as the game draws it (textured terrain, its units, top-down and in perspective
    /// with fog) through both backends at 800 x 600: the frames agree but for a few pixels.
    /// Skipped without the user's data or an OpenGL context.
    #[test]
    fn opengl_draws_waterloo_as_software_does() {
        let Some(found) = waterloo(Gpu::OpenGl) else { return };
        // OpenGL 3.2 draws the rasterizer's pixels (`CORNERS_GEOMETRY`): on Apple silicon
        // (2026-11-28) max 1 from both cameras, mean 0.000. An AMD Radeon under Windows: max 1
        // in perspective, mean 0.008 (top-down a few pixels more), where the water blends:
        // its fixed-function blender rounds `src a + dst (1 - a)` otherwise, and OpenGL 3.2
        // cannot read the frame in the fragment stage to blend as the rasterizer does (Metal
        // does). The looser bounds are OpenGL 2.1's, which interpolates as the GPU does
        // (top-down mean 0.61, 0.84% of pixels past 16; in perspective mean 0.04). Mesa's
        // llvmpipe (Linux, 2026-12-21): top-down mean 0.071 and in perspective 0.054, under
        // 0.01% of pixels past 16.
        let core = super::offscreen(8, 8).is_ok_and(|d| d.describe().contains("Core32"));
        let bounds = match (core, llvmpipe()) {
            (true, false) => [(0.02, 0.0002), (0.02, 0.0002)],
            (true, true) => [(0.1, 0.0002), (0.08, 0.0002)],
            (false, _) => [(0.7, 0.01), (0.08, 0.0005)],
        };
        for ((name, (_, mean, share)), (mean_max, share_max)) in found.into_iter().zip(bounds) {
            assert!(mean < mean_max, "{name}: close on average: {mean}");
            assert!(share < share_max, "{name}: few pixels apart: {share}");
        }
    }

    /// A corner exactly on a pixel centre, shared by eight triangles of eight colours, and edges
    /// along rows and columns of pixel centres, through software and `gpu`.
    pub(crate) fn fan(gpu: Gpu) -> (Vec<u32>, Option<Vec<u32>>) {
        let ndc = |x: f32, y: f32| [x / 16.0 * 2.0 - 1.0, 1.0 - y / 16.0 * 2.0];
        let colours = [
            0xffff_0000u32,
            0xff00_ff00,
            0xff00_00ff,
            0xffff_ff00,
            0xff00_ffff,
            0xffff_00ff,
            0xff80_8080,
            0xffff_ffff,
        ];
        let ring = [
            (13.0, 8.0),
            (13.0, 13.0),
            (8.0, 13.0),
            (3.0, 13.0),
            (3.0, 8.0),
            (3.0, 3.0),
            (8.0, 3.0),
            (13.0, 3.0),
        ];
        let mut fan = Vec::new();
        for (k, colour) in colours.iter().enumerate() {
            for (x, y) in [(8.0, 8.0), ring[k], ring[(k + 1) % 8]] {
                let [nx, ny] = ndc(x, y);
                fan.push(Vertex { position: [nx, ny, 0.5], colour: *colour, ..Vertex::default() });
            }
        }
        let state = State { cull: Cull::None, ..State::USUAL };
        both(gpu, (16, 16), &|list| {
            list.clear(0, 1.0);
            list.draw_triangles(&state, &render::command::START_TRANSFORM, &fan, &[], None);
        })
    }

    /// Every pixel of the fan goes to the same triangle in both backends: Direct3D's top-left
    /// rule, which OpenGL applies to the frame drawn upside down.
    #[test]
    fn opengl_gives_shared_pixels_to_the_rasterizers_triangles() {
        let (software, opengl) = fan(Gpu::OpenGl);
        assert_eq!(software[8 * 16 + 8], 0x00ff_0000, "the corner is the triangle below right");
        assert!(software.iter().filter(|p| **p != 0).count() > 50, "the fan is drawn");
        let Some(opengl) = opengl else {
            eprintln!("no OpenGL context; skipping");
            return;
        };
        assert_eq!(software, opengl, "every pixel the same triangle's");
    }

    /// The pointer over a frame, through software and `gpu`.
    pub(crate) fn pointer(gpu: Gpu) -> (Vec<u32>, Option<Vec<u32>>) {
        let scene = 0x0040_8020u32;
        let arrow: Vec<u32> =
            (0..4u32 * 4).map(|i| if i % 4 <= i / 4 { 0xffff_0000 } else { 0 }).collect();
        let pointer = Texture { width: 4, height: 4, texels: &arrow, levels: &[] };
        let (software, drawn) = both(gpu, (64, 64), &|list| {
            list.clear(scene, 1.0);
            assert_eq!(crate::device::record_pointer(list, (&pointer, (40, 30))), 1);
        });
        assert_eq!(software[30 * 64 + 40], 0x00ff_0000, "the pointer's hot spot");
        assert_eq!(software[30 * 64 + 43], scene, "a keyed texel leaves the frame");
        (software, drawn)
    }

    /// The pointer over a frame, by both backends: keyed texels leave the frame, the rest
    /// replace it, at the pointer's pixel.
    #[test]
    fn the_pointer_draws_keyed_at_its_pixel() {
        let (software, opengl) = pointer(Gpu::OpenGl);
        let Some(opengl) = opengl else {
            eprintln!("no OpenGL context; skipping");
            return;
        };
        assert_eq!(software, opengl, "the GPU's pointer is the rasterizer's");
    }

    /// Draws the in-game form `panels`, then the options form `options` over a backdrop with
    /// its captions, over a patterned `width × height` frame, in software or recorded into
    /// `batch`.
    fn draw_form(
        (panels, options): (&crate::hud::Hud, &crate::hud::Hud),
        (width, height): (u32, u32),
        pixels: &mut [u32],
        batch: Option<&mut crate::quads::Batch>,
    ) {
        let quads = batch.map(|b| b as &mut dyn view::interface::Quads);
        let mut canvas = view::interface::Canvas { pixels, quads };
        let written = panels.draw(width, height, true, &mut canvas);
        options.draw_backdrop((width, height), &mut canvas);
        options.draw(width, height, false, &mut canvas);
        let captions = options.draw_captions((width, height), &mut canvas);
        assert!(written > 0 && captions > 0, "the forms draw");
    }

    /// The in-game form and its captions drawn in software and through `gpu` (recorded as
    /// quads) over the same patterned frame: the difference (largest, mean, share past 8).
    /// Also checks the quads replayed in software against software. `None` without the user's
    /// data or the GPU.
    pub(crate) fn interface(gpu: Gpu) -> Option<Difference> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return None;
        }
        let panels = crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap();
        let options = crate::hud::Hud::load(&root, crate::hud::OPTIONS_FORM).unwrap();
        let hud = (&panels, &options);
        let (width, height) = (800u32, 600u32);
        let pattern: Vec<u32> =
            (0..width * height).map(|i| i.wrapping_mul(2_654_435_761) >> 8).collect();
        let mut software = pattern.clone();
        draw_form(hud, (width, height), &mut software, None);
        let mut batch = crate::quads::Batch::default();
        batch.keep = true;
        batch.begin((width, height));
        let mut untouched = pattern.clone();
        draw_form(hud, (width, height), &mut untouched, Some(&mut batch));
        assert_eq!(untouched, pattern, "recording leaves the pixels alone");
        assert!(batch.quads.len() > 10 && batch.glyph_count() > 0, "pictures and text");
        let mut replayed = pattern.clone();
        batch.replay(&mut replayed);
        let (largest, mean, share) = difference(&software, &replayed, 8);
        eprintln!("replay: max {largest}, mean {mean:.4}, {:.3}% past 8", share * 100.0);
        assert!(mean < 0.5, "the replay is software's on average: {mean}");
        assert!(share < 0.03, "but for texels at a tie: {share}");
        let Some(mut device) = device(gpu, width, height) else {
            eprintln!("no {gpu:?}; skipping");
            return None;
        };
        let opaque: Vec<u32> = pattern.iter().map(|p| p | 0xff00_0000).collect();
        let background = Texture { width, height, texels: &opaque, levels: &[] };
        device.begin();
        device.pointer(Some((&background, (0, 0))));
        assert!(device.draw_interface(&mut batch) > 0, "the quads drawn");
        let mut drawn = vec![0u32; (width * height) as usize];
        device.read(&mut drawn).unwrap();
        let found = difference(&software, &drawn, 8);
        eprintln!("{gpu:?}: max {}, mean {:.4}, {:.3}% past 8", found.0, found.1, found.2 * 100.0);
        Some(found)
    }

    /// The menu forms the main menu leads to, each drawn by [`menu`]: the main menu, Single
    /// Player, Play Scenario, the game setup, Play Campaign, the campaign's scenarios, the
    /// settings.
    pub(crate) const MENU_FORMS: [i32; 7] = [
        crate::hud::MAIN_MENU_FORM,
        crate::menus::SINGLE_PLAYER_FORM,
        crate::menus::SCENARIO_FORM,
        crate::menus::SETUP_FORM,
        crate::menus::PLAY_CAMPAIGN_FORM,
        crate::menus::CAMPAIGN_FORM,
        crate::menus::SETTINGS_FORM,
    ];

    /// The menus' frame (`crate::main_menu` with no input) showing `form`, drawn in software
    /// and through `gpu` (a cleared frame, the form recorded as quads over it, as the app's menu
    /// frame does): the difference (largest, mean, share past 8). Both frames are written to
    /// `game/compare/menu/`. `None` without the form or the GPU.
    pub(crate) fn menu(
        gpu: Gpu,
        (menus, root): (&mut crate::menus::Menus, &std::path::Path),
        form: i32,
    ) -> Option<Difference> {
        let (width, height) = crate::display::frame();
        let input = crate::Input {
            held: &[],
            mouse: (-1, -1),
            events: &[],
            turns: crate::hand::Turns::default(),
        };
        menus.form(form)?;
        menus.showing = form;
        let mut software = vec![0x00ab_cdefu32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut software);
        assert!(crate::main_menu(menus, (input, 0), &mut canvas), "the menu stays");
        let mut device = device(gpu, width, height)?;
        let mut batch = crate::quads::Batch::default();
        batch.begin((width, height));
        let mut untouched = vec![0u32; (width * height) as usize];
        let quads = Some(&mut batch as &mut dyn view::interface::Quads);
        let mut canvas = view::interface::Canvas { pixels: &mut untouched, quads };
        let input = crate::Input { events: &[], ..input };
        assert!(crate::main_menu(menus, (input, 0), &mut canvas), "the menu stays");
        assert!(batch.quads.len() > 4, "the form's pictures and captions recorded");
        device.begin_cleared(0);
        assert!(device.draw_interface(&mut batch) > 0, "the quads drawn");
        let mut drawn = vec![0u32; (width * height) as usize];
        device.read(&mut drawn).unwrap();
        let folder = root.join("game/compare/menu");
        std::fs::create_dir_all(&folder).unwrap();
        let name = format!("{form}-{gpu:?}.bmp");
        crate::hud::tests::save_bmp(&folder.join(name), (width, height), &drawn);
        let name = format!("{form}-software.bmp");
        crate::hud::tests::save_bmp(&folder.join(name), (width, height), &software);
        let found = difference(&software, &drawn, 8);
        let (largest, mean, share) = found;
        eprintln!("{gpu:?} form {form}: max {largest}, mean {mean:.4}, {share:.5} past 8");
        Some(found)
    }

    /// Every menu form through `gpu` against software ([`menu`]): the same pictures, lists and
    /// captions within blending's rounding but for texels at a tie, as the in-game forms. The
    /// forms checked; none without the user's data or the GPU.
    pub(crate) fn menus_agree(gpu: Gpu) -> u32 {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return 0;
        }
        let Some(mut menus) = crate::menus::Menus::load(&root, 1) else { return 0 };
        let mut checked = 0u32;
        for form in MENU_FORMS {
            let Some((_, mean, share)) = menu(gpu, (&mut menus, &root), form) else { continue };
            assert!(mean < 0.6, "form {form} close on average: {mean}");
            assert!(share < 0.025, "form {form}: few pixels apart: {share}");
            checked += 1;
        }
        assert!(checked as usize <= MENU_FORMS.len(), "each form once");
        checked
    }

    /// The menus through OpenGL, against software. Skipped without the user's data or an
    /// OpenGL context.
    #[test]
    fn opengl_draws_the_menus_as_software_does() {
        let checked = menus_agree(Gpu::OpenGl);
        eprintln!("{checked} menu forms checked");
    }

    /// The in-game form drawn by `gpu` over a frame of the scene's colour at each of the seam
    /// checks' sizes (`crate::hud::tests::SEAM_SIZES`, whole and fractional scales): at each,
    /// the GPU's seam pixels where software's frame is covered, the scene showing through a
    /// line the rasterizer fills. The first size's frame is written to
    /// `game/compare/seams/{gpu}-800x600.bmp`. `None` without the user's data or the GPU.
    pub(crate) fn seams(gpu: Gpu) -> Option<Vec<((u32, u32), u32)>> {
        use crate::hud::tests::{SEAM_SIZES, SEE_THROUGH, seam_pixels};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return None;
        }
        let hud = crate::hud::Hud::load(&root, crate::hud::IN_GAME_FORM).unwrap();
        let mut found = Vec::new();
        for (width, height) in SEAM_SIZES {
            let mut software = vec![SEE_THROUGH; (width * height) as usize];
            hud.draw(width, height, false, &mut view::interface::Canvas::new(&mut software));
            let mut batch = crate::quads::Batch::default();
            batch.begin((width, height));
            let mut untouched = vec![SEE_THROUGH; (width * height) as usize];
            let quads = Some(&mut batch as &mut dyn view::interface::Quads);
            hud.draw(
                width,
                height,
                false,
                &mut view::interface::Canvas { pixels: &mut untouched, quads },
            );
            let mut device = device(gpu, width, height)?;
            let opaque = vec![SEE_THROUGH | 0xff00_0000; (width * height) as usize];
            let background = Texture { width, height, texels: &opaque, levels: &[] };
            device.begin();
            device.pointer(Some((&background, (0, 0))));
            assert!(device.draw_interface(&mut batch) > 0, "the quads drawn");
            let mut drawn = vec![0u32; (width * height) as usize];
            device.read(&mut drawn).unwrap();
            // Where a picture's edge fades out, software may leave the scene's colour a level
            // off where the GPU's blend rounds it to the colour itself: that is no seam.
            let excused = |x: u32, y: u32| {
                let found = software[(y * width + x) as usize];
                (0..3).all(|c| {
                    let channel = |p: u32| (p >> (8 * c)) & 0xff;
                    channel(found).abs_diff(channel(SEE_THROUGH)) <= 1
                })
            };
            found.push(((width, height), seam_pixels(&drawn, (width, height), &excused)));
            if (width, height) == SEAM_SIZES[0] {
                let name = format!("game/compare/seams/{gpu:?}-{width}x{height}.bmp");
                crate::hud::tests::save_bmp(&root.join(name), (width, height), &drawn);
            }
        }
        assert_eq!(found.len(), SEAM_SIZES.len(), "every size drawn");
        Some(found)
    }

    /// The in-game form through OpenGL leaves no seam software fills, at whole and fractional
    /// scales. Skipped without the user's data or an OpenGL context.
    #[test]
    fn opengl_draws_the_interface_without_seams() {
        let Some(found) = seams(Gpu::OpenGl) else { return };
        for ((width, height), count) in found {
            assert_eq!(count, 0, "no seams at {width} x {height}");
        }
    }

    /// The in-game form and its captions, drawn in software, recorded as quads and replayed in
    /// software, and recorded and drawn by OpenGL, over the same patterned frame. The replay is
    /// software's pixel for pixel (it samples by the same mapping, in the other order of
    /// operations, so a texel boundary's rounding may move a pixel or two); OpenGL's agrees
    /// within a level or two of blending's rounding but for a few such pixels. Skipped without
    /// the user's data; the OpenGL part where no context can be made.
    #[test]
    fn the_interface_draws_on_the_gpu_as_in_software() {
        let Some((_, mean, share)) = interface(Gpu::OpenGl) else { return };
        // What differs is texels at a tie (a pixel's centre on a texel's edge, which each takes
        // by its own rounding) and blending's rounding.
        assert!(mean < 0.6, "close on average: {mean}");
        assert!(share < 0.025, "few pixels apart: {share}");
    }
}
