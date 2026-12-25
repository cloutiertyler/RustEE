//! The Metal backend (macOS): the GPU device (`crate::device`) over the platform layer's Metal
//! binding (`platform::Metal`), with shaders in the Metal Shading Language compiled when the
//! device starts. They are the OpenGL shaders (`crate::opengl`) written again, line for line:
//! the vertex function transforms, lights and fogs each vertex as the rasterizer does, and moves
//! a ground mesh's shore and darkens it by the fog of war's light map (the vertex function's
//! `texture(0)`); the fragment function runs texture stage 0 with the rasterizer's mip level a
//! triangle, the alpha test and the fog's mix. Blending, depth and culling are pipeline settings.
//!
//! Two of `render::gpu`'s conventions come out differently from OpenGL's, because Metal's window
//! space is Direct3D's: rows run downward and the top-left rule is the rasterizer's own, so the
//! frame is drawn the right way up (OpenGL's is drawn upside down), and clip depth is already
//! `0 ≤ z ≤ w` (no remap). The half-pixel move and the snapping of positions near a pixel
//! centre are the same. Textures are uploaded as their bytes (B, G, R, A), which the shaders swizzle as
//! OpenGL's do; the frame is `BGRA8Unorm`, so it reads back as `0xAARRGGBB` words.
//!
//! Beyond OpenGL's shaders, Metal's reproduce the rasterizer pixel for pixel (2026-11-28). The
//! GPU snaps corners to its sub-pixel grid and interpolates from the snapped triangle, which on
//! a minified texture moves the sample by a level on half the terrain's pixels, and gives seam
//! pixels to either triangle by its own rounding. So each triangle draw reads its index buffer
//! in the vertex function (drawn unindexed, `platform::Metal::draw`), every vertex carries its
//! triangle's three corners as flat values, and the fragment function does what
//! `raster::fill` and `raster::pixel` do at the pixel's integer position: the edge weights, the
//! top-left rule (the triangle widened by `REACH` so the GPU reaches every such pixel, and the
//! rest discarded), perspective-correct attributes, the depth it writes, and the triangle's mip
//! level (`raster::level_for`). Texels are fetched and weighed in the shader
//! (`raster::sample`), blending reads the frame's colour (`fragment_alpha`,
//! `fragment_additive`) and every channel is rounded to the rasterizer's byte. A triangle across
//! the near or far plane, or behind the camera, is clipped by the fragment function as
//! `raster::clip` clips it, from its corners in clip space, and the pixel interpolated from the
//! fan triangle that covers it (`clipped_at`), the GPU drawing a triangle over the fan's box.
//! 2D points and lines keep the GPU's own interpolation.
//!
//! The software backend stays the reference: `tests` draws through both and compares.

use crate::device::{Api, Device};
use platform::Metal;
use render::gpu::{self, FRAGMENT_VECTORS, VERTEX_VECTORS};

const _: () = assert!(VERTEX_VECTORS <= platform::METAL_CONSTANTS_MAX, "vertex constants fit");
const _: () = assert!(FRAGMENT_VECTORS <= platform::METAL_CONSTANTS_MAX, "fragment ones too");

/// The shaders: `render::gpu`'s conventions as `crate::opengl`'s shaders follow them, but for
/// the two above. `SNAP` and `NUDGE` are defined before this source.
const SHADERS: &str = "
#pragma METAL fp contract(off)
#include <metal_stdlib>
using namespace metal;

struct Vertex {
    packed_float3 position;
    packed_float3 normal;
    uchar4 colour;
    packed_float2 uv;
};

struct Varyings {
    float4 position [[position]];
    float point_size [[point_size]];
    float4 colour;
    float2 uv;
    float2 flat_uv [[center_no_perspective]];
    float fog;
    float4 a_place [[flat]];
    float4 b_place [[flat]];
    float4 c_place [[flat]];
    float4 a_front [[flat]];
    float4 b_front [[flat]];
    float4 c_front [[flat]];
    float4 a_back [[flat]];
    float4 b_back [[flat]];
    float4 c_back [[flat]];
    float mode [[flat]];
    float4 map_x [[flat]];
    float4 map_y [[flat]];
    float map_flags [[flat]];
};

float row(float4 m, float3 p) {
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

float4 lit(constant float4 *u, float4 colour, float3 normal) {
    float4 lighting = u[10];
    if (lighting.x <= 0.5) {
        return colour;
    }
    float4 material = lighting.y > 0.5 ? colour : u[14];
    float3 n = float3(dot(u[0].xyz, normal), dot(u[1].xyz, normal), dot(u[2].xyz, normal));
    float3 d = u[12].xyz;
    float length2 = dot(n, n);
    float size = dot(d, d);
    float facing = 0.0;
    if (lighting.z > 0.5 && length2 > 0.0 && size > 0.0) {
        facing = max(-dot(n, d) / sqrt(length2 * size), 0.0);
    }
    float3 shaded = (u[11].xyz + facing * u[13].xyz) * material.xyz;
    return clamp(float4(shaded, material.w), 0.0, 1.0);
}

// `raster::edge` on pixel positions.
float edge2(float2 a, float2 b, float2 c) {
    return (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
}

// Corner `v` between `before` and `after` moved out so that both its edges move `REACH` away
// from the triangle (`turn` the sign of its area), at most `REACH_MAX` in all; a corner with no
// edge to move stays.
float2 widened(float2 before, float2 v, float2 after, float turn) {
    float2 into = v - before;
    float2 out_of = after - v;
    float lengths = length(into) * length(out_of);
    if (turn == 0.0 || !(lengths > 0.0)) {
        return v;
    }
    float2 first = turn * float2(into.y, -into.x) / length(into);
    float2 second = turn * float2(out_of.y, -out_of.x) / length(out_of);
    float2 miter = (first + second) / max(1.0 + dot(first, second), 1.0e-3) * REACH;
    float reach = length(miter);
    return reach > REACH_MAX ? v + miter * (REACH_MAX / reach) : v + miter;
}

// One corner of a triangle as the rasterizer has it (`raster::draw_triangles`, `to_screen`):
// its clip position, its pixel position, and its fog factor, colour and texture coordinates.
struct Corner {
    float4 clip;
    float2 screen;
    float4 colour;
    float2 uv;
    float fog;
};

// A corner in clip space as `raster::clip` cuts it: its position, the fog factor
// its vertex has, its colour and its texture coordinates.
struct Clip {
    float4 position;
    float fog;
    float4 rgba;
    float2 uv;
};

struct Polygon {
    Clip corners[5];
    int count;
};

Clip lerp_clip(Clip a, Clip b, float t) {
    Clip made;
    made.fog = a.fog + (b.fog - a.fog) * t;
    made.position = a.position + (b.position - a.position) * t;
    made.rgba = a.rgba + (b.rgba - a.rgba) * t;
    made.uv = a.uv + (b.uv - a.uv) * t;
    return made;
}

// `raster::clip`: the triangle cut at `0 <= z`, then at `z <= w`, Sutherland-Hodgman.
Polygon clipped_polygon(Clip a, Clip b, Clip c) {
    Polygon polygon;
    polygon.corners[0] = a;
    polygon.corners[1] = b;
    polygon.corners[2] = c;
    polygon.count = 3;
    for (int plane = 0; plane < 2; plane++) {
        Polygon next;
        next.count = 0;
        for (int i = 0; i < polygon.count; i++) {
            Clip from = polygon.corners[i];
            Clip to = polygon.corners[(i + 1) % polygon.count];
            float da = plane == 0 ? from.position.z : from.position.w - from.position.z;
            float db = plane == 0 ? to.position.z : to.position.w - to.position.z;
            if (da >= 0.0 && next.count < 5) {
                next.corners[next.count] = from;
                next.count++;
            }
            if ((da >= 0.0) != (db >= 0.0) && next.count < 5) {
                next.corners[next.count] = lerp_clip(from, to, da / (da - db));
                next.count++;
            }
        }
        polygon = next;
    }
    return polygon;
}

// A triangle's corners as the fragment function interpolates from them (`raster::Screen`):
// each corner's pixel position and 1 / w; its fog factor and colour over w; its alpha and
// texture coordinates over w, and its depth after the range.
struct Triangle {
    float4 p[3];
    float4 f[3];
    float4 k[3];
};

// `raster::to_screen`, into corner `i` of `triangle`.
void screened(Clip c, constant float4 *u, thread Triangle &triangle, int i) {
    float4 size = u[15];
    float inverse_w = 1.0 / c.position.w;
    float x = (c.position.x * inverse_w + 1.0) * 0.5 * size.x;
    float y = (1.0 - c.position.y * inverse_w) * 0.5 * size.y;
    float z = size.z + c.position.z * inverse_w * (size.w - size.z);
    triangle.p[i] = float4(x, y, inverse_w, 1.0);
    triangle.f[i] = float4(c.fog, c.rgba.r, c.rgba.g, c.rgba.b) * inverse_w;
    triangle.k[i] = float4(float3(c.rgba.a, c.uv) * inverse_w, z);
}

Corner corner(Vertex v, Vertex next, constant float4 *u, texture2d<float> light_map,
              sampler nearest) {
    float3 a_position = float3(v.position);
    float3 a_normal = float3(v.normal);
    // A mesh between two frames moves toward the next (`render::command::Tween`).
    float4 tween = u[18];
    float3 normal = a_normal;
    float3 position = a_position;
    if (tween.y > 0.5) {
        position = a_position + (float3(next.position) - a_position) * tween.x;
        normal = a_normal + (float3(next.normal) - a_normal) * tween.x;
    }
    // A ground mesh's shore drops by the wave below its line (`render::command::Ground`).
    float4 ground = u[16];
    if (ground.w > 0.5 && position.z < ground.z) {
        position.z -= sin(a_normal.x + ground.x) * ground.y;
    }
    float3 camera = float3(row(u[0], position), row(u[1], position), row(u[2], position));
    float4 pixel = u[8];
    float4 size = u[15];
    Corner made;
    if (pixel.z > 0.5) {
        made.clip = float4(0.0, 0.0, position.z, 1.0);
        made.screen = position.xy;
    } else {
        made.clip = float4(row(u[4], camera), row(u[5], camera), row(u[6], camera),
                           row(u[7], camera));
        float inverse_w = 1.0 / made.clip.w;
        made.screen = float2((made.clip.x * inverse_w + 1.0) * 0.5 * size.x,
                             (1.0 - made.clip.y * inverse_w) * 0.5 * size.y);
    }
    float4 colour = float4(v.colour).zyxw;
    // The fog of war's light at the vertex's grid point, read from its map: each colour byte
    // times the light's byte over 255, rounded down, before lighting (`software::treated`).
    float4 light = u[17];
    if (light.z > 0.5) {
        float2 at = (floor(max(a_position.xy, 0.0)) + 0.5) * light.xy;
        float bright = floor(light_map.sample(nearest, at, level(0.0)).r * 255.0 + 0.5);
        colour.rgb = floor((colour.rgb * bright + 0.5) / 255.0);
    }
    made.colour = lit(u, colour / 255.0, normal);
    made.uv = float2(v.uv);
    float4 fog = u[9];
    made.fog = fog.x > 0.5 ? (fog.z - camera.z) / (fog.z - fog.y) : 1.0;
    return made;
}

Clip clip_of(Corner c) {
    Clip made;
    made.position = c.clip;
    made.fog = c.fog;
    made.rgba = c.colour;
    made.uv = c.uv;
    return made;
}

// Corner `k` of a triangle over the box the clipped fan of `corners` covers on screen (within
// two pixels of the frame), wound as the fan: its first corner's place, then the box's far
// corners doubled, so that the triangle holds the box. All three corners at the origin, which
// draws nothing, when the fan has no area.
float2 enclosing(Corner corners[3], constant float4 *u, uint k) {
    Polygon polygon = clipped_polygon(clip_of(corners[0]), clip_of(corners[1]),
                                      clip_of(corners[2]));
    float2 low = float2(1.0e30);
    float2 high = float2(-1.0e30);
    float turn = 0.0;
    for (int i = 1; i + 1 < polygon.count; i++) {
        Clip fan[3] = { polygon.corners[0], polygon.corners[i], polygon.corners[i + 1] };
        if (fan[0].position.w <= 0.0 || fan[1].position.w <= 0.0 || fan[2].position.w <= 0.0) {
            continue;
        }
        Triangle t;
        for (int j = 0; j < 3; j++) {
            screened(fan[j], u, t, j);
            low = min(low, t.p[j].xy);
            high = max(high, t.p[j].xy);
        }
        float area = edge2(t.p[0].xy, t.p[1].xy, t.p[2].xy);
        turn = turn == 0.0 && isfinite(area) ? sign(area) : turn;
    }
    float4 size = u[15];
    low = max(low, float2(-2.0));
    high = min(high, size.xy + 2.0);
    if (turn == 0.0 || low.x > high.x || low.y > high.y) {
        return float2(0.0);
    }
    float2 from = low - 1.0;
    float2 span = (high - from) * 2.0 + 1.0;
    float2 across = float2(from.x + span.x, from.y);
    float2 down = float2(from.x, from.y + span.y);
    float2 picked[3] = { from, turn > 0.0 ? across : down, turn > 0.0 ? down : across };
    return picked[k];
}

// A triangle draw reads its corners by the index buffer itself (`indexed` 1) or in order (0),
// so that each vertex knows its triangle's three corners: the fragment function interpolates
// as the rasterizer does from them, not from the GPU's snapped positions, whose sub-pixel
// grid moves a minified texture's samples by a level on half the terrain's pixels.
vertex Varyings vertex_main(uint id [[vertex_id]],
                            const device Vertex *vertices [[buffer(0)]],
                            constant float4 *u [[buffer(1)]],
                            const device Vertex *nexts [[buffer(2)]],
                            const device uint *indices [[buffer(3)]],
                            constant uint &indexed [[buffer(4)]],
                            texture2d<float> light_map [[texture(0)]],
                            sampler nearest [[sampler(0)]]) {
    float4 pixel = u[8];
    bool triangle = pixel.z < 0.5;
    uint own = indexed != 0u ? indices[id] : id;
    uint first = id - id % 3u;
    uint at[3] = { own, own, own };
    if (triangle) {
        for (uint k = 0u; k < 3u; k++) {
            at[k] = indexed != 0u ? indices[first + k] : first + k;
        }
    }
    Corner corners[3];
    for (uint k = 0u; k < 3u; k++) {
        corners[k] = corner(vertices[at[k]], nexts[at[k]], u, light_map, nearest);
    }
    uint k = triangle ? id % 3u : 0u;
    Corner mine = corners[k];
    float4 clip = mine.clip;
    float2 screen = mine.screen;
    // A triangle within the near and far planes is the rasterizer's as it is; one across
    // either (or behind the camera) is cut by them first (`raster::clip`).
    bool whole = triangle;
    for (uint i = 0u; i < 3u; i++) {
        float4 c = corners[i].clip;
        whole = whole && c.w > 0.0 && c.z >= 0.0 && c.w - c.z >= 0.0;
    }
    bool cut = triangle && !whole;
    if (whole) {
        // The fragment function decides coverage as the rasterizer does (`covers`), so the GPU
        // need only reach every pixel the rasterizer could give the triangle: each edge is
        // moved out by `REACH`, a few times the GPU's sub-pixel grid.
        screen = widened(corners[(k + 2u) % 3u].screen, screen, corners[(k + 1u) % 3u].screen,
                         sign(edge2(corners[0].screen, corners[1].screen, corners[2].screen)));
        float2 window = float2((screen.x + 0.5) * 2.0 * pixel.x - 1.0,
                               1.0 - (screen.y + 0.5) * 2.0 * pixel.y);
        clip.xy = window * clip.w;
    } else if (cut) {
        // The fragment function clips the triangle as the rasterizer does and draws its fan
        // (`clipped_at`); the GPU draws a triangle over the box the fan covers, within the
        // frame, wound as the fan is so that culling keeps or drops it alike.
        screen = enclosing(corners, u, k);
        float2 window = float2((screen.x + 0.5) * 2.0 * pixel.x - 1.0,
                               1.0 - (screen.y + 0.5) * 2.0 * pixel.y);
        clip = float4(window, 0.5, 1.0);
    } else if (clip.w > 0.0) {
        // A corner on a pixel centre, or within rounding of one, is put where the rasterizer
        // has it; a position near a centre in one axis alone is an edge's, and left alone.
        float2 settled = float2(settle(screen.x), settle(screen.y));
        float2 off = abs(screen - floor(screen + 0.5));
        if (off.x < SNAP && off.y < SNAP) {
            screen = settled;
        }
        float2 window = float2((screen.x + 0.5) * 2.0 * pixel.x - 1.0,
                               1.0 - (screen.y + 0.5) * 2.0 * pixel.y);
        clip.xy = window * clip.w;
    } else {
        clip.x += clip.w * pixel.x;
        clip.y -= clip.w * pixel.y;
    }
    Varyings out;
    // An interface quad (`u[8].w`) drawn by its corners `0 1 2 2 1 3` may carry software's
    // picture mapping on its second and third corners (`crate::device`'s `push_quad`).
    out.map_x = float4(0.0);
    out.map_y = float4(0.0);
    out.map_flags = 0.0;
    if (pixel.w > 0.5 && indexed != 0u) {
        uint base = own - own % 4u;
        Vertex second = vertices[base + 1u];
        Vertex third = vertices[base + 2u];
        if (second.normal[1] > 0.0 && third.normal[1] > 0.0) {
            out.map_x = float4(float3(second.normal), second.uv[0]);
            out.map_y = float4(float3(third.normal), third.uv[0]);
            out.map_flags = second.uv[1];
        }
    }
    out.position = clip;
    out.point_size = 1.0;
    out.colour = mine.colour;
    out.uv = mine.uv;
    out.flat_uv = mine.uv;
    out.fog = mine.fog;
    out.mode = whole ? 1.0 : (cut ? 2.0 : 0.0);
    // Each corner: whole, its pixel position and 1 / w, then its fog factor, colour and
    // texture coordinates over w (`raster::Screen`); cut, its clip position, fog factor,
    // colour and texture coordinates (`Clip`), for the fragment function to clip.
    float4 placed[3];
    float4 front[3];
    float4 back[3];
    for (uint k = 0u; k < 3u; k++) {
        Corner c = corners[k];
        if (cut) {
            placed[k] = c.clip;
            front[k] = float4(c.fog, c.colour.r, c.colour.g, c.colour.b);
            back[k] = float4(c.colour.a, c.uv, 0.0);
            continue;
        }
        float inverse_w = whole ? 1.0 / c.clip.w : 0.0;
        float4 size = u[15];
        float depth = size.z + c.clip.z * inverse_w * (size.w - size.z);
        placed[k] = float4(c.screen, inverse_w, whole ? 1.0 : 0.0);
        front[k] = float4(c.fog, c.colour.r, c.colour.g, c.colour.b) * inverse_w;
        back[k] = float4(float3(c.colour.a, c.uv) * inverse_w, depth);
    }
    out.a_place = placed[0];
    out.b_place = placed[1];
    out.c_place = placed[2];
    out.a_front = front[0];
    out.b_front = front[1];
    out.c_front = front[2];
    out.a_back = back[0];
    out.b_back = back[1];
    out.c_back = back[2];
    return out;
}

float edge(float4 a, float4 b, float x, float y) {
    return (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
}

// `raster::level_part`: how far past its level a triangle is, for the blend of two levels; the
// nearest one truncates it.
float level_part(float ratio) {
    return ratio > 1.0 ? min(2.0 * (ratio - 1.0) / (ratio + 2.0), 0.999) : 0.0;
}

// The fragment's fog factor, colour and texture coordinates as the rasterizer interpolates
// them (`raster::fill` and `pixel`): its own edge weights over the triangle's area at the
// pixel's integer position, perspective-correct from the corners' values over w. Also the
// rasterizer's mip level for the triangle (`raster::level_for`) by the texture's size.
struct Interpolated {
    float attributes[7];
    float level;
    bool covered;
    float depth;
};

Interpolated interpolated(Triangle t, float2 at, float2 size) {
    float4 p[3] = { t.p[0], t.p[1], t.p[2] };
    float4 f[3] = { t.f[0], t.f[1], t.f[2] };
    float4 k[3] = { t.k[0], t.k[1], t.k[2] };
    Interpolated made;
    // The level: the texels the corners' coordinates span over the pixels the triangle covers.
    float area = edge(p[0], p[1], p[2].x, p[2].y);
    float2 uv[3];
    for (uint i = 0u; i < 3u; i++) {
        uv[i] = k[i].yz / p[i].z;
    }
    float texels = abs((uv[1].x - uv[0].x) * (uv[2].y - uv[0].y)
                       - (uv[2].x - uv[0].x) * (uv[1].y - uv[0].y)) * size.x * size.y;
    float ratio = texels / abs(area);
    float level = 0.0;
    for (uint i = 0u; i < 16u; i++) {
        if (isnan(ratio) || ratio < 4.0) {
            break;
        }
        ratio *= 0.25;
        level += 1.0;
    }
    made.level = level + level_part(ratio);
    // Wound clockwise as the rasterizer winds it, so that the weights are positive inside.
    if (area < 0.0) {
        float4 t = p[1]; p[1] = p[2]; p[2] = t;
        t = f[1]; f[1] = f[2]; f[2] = t;
        t = k[1]; k[1] = k[2]; k[2] = t;
    }
    float inverse_area = 1.0 / abs(area);
    float x = at.x;
    float y = at.y;
    float weights[3] = { edge(p[1], p[2], x, y), edge(p[2], p[0], x, y), edge(p[0], p[1], x, y) };
    // The pixel is the triangle's if inside every edge, or on an edge it owns: a top or left one
    // (`raster::top_left`).
    bool inside = area != 0.0 && isfinite(area);
    for (uint i = 0u; i < 3u; i++) {
        float4 a = p[(i + 1u) % 3u];
        float4 c = p[(i + 2u) % 3u];
        float dx = c.x - a.x;
        float dy = c.y - a.y;
        bool owns = (dy == 0.0 && dx > 0.0) || dy < 0.0;
        inside = inside && (weights[i] > 0.0 || (weights[i] == 0.0 && owns));
    }
    made.covered = inside;
    float b[3] = { weights[0] * inverse_area, weights[1] * inverse_area,
                   weights[2] * inverse_area };
    made.depth = ((0.0 + b[0] * k[0].w) + b[1] * k[1].w) + b[2] * k[2].w;
    float inverse_w = ((0.0 + b[0] * p[0].z) + b[1] * p[1].z) + b[2] * p[2].z;
    float w = 1.0 / inverse_w;
    for (uint a = 0u; a < 7u; a++) {
        float sum = 0.0;
        for (uint i = 0u; i < 3u; i++) {
            float value = a < 4u ? f[i][a] : k[i][a - 4u];
            sum += b[i] * value;
        }
        made.attributes[a] = sum * w;
    }
    return made;
}

// The fan of the triangle cut by the near and far planes (`raster::clip`), from its corners in
// clip space, as `raster::draw_triangles` draws it: each fan triangle mapped to pixels
// (`raster::to_screen`), culled by its own area's sign as `cull` says (`render::gpu::BLEND`),
// and the first that covers the pixel at `at` interpolated there.
Interpolated clipped_at(Varyings in, constant float4 *u, float2 at, float2 size, float cull) {
    Clip c[3];
    float4 places[3] = { in.a_place, in.b_place, in.c_place };
    float4 fronts[3] = { in.a_front, in.b_front, in.c_front };
    float4 backs[3] = { in.a_back, in.b_back, in.c_back };
    for (int i = 0; i < 3; i++) {
        c[i].position = places[i];
        c[i].fog = fronts[i].x;
        c[i].rgba = float4(fronts[i].yzw, backs[i].x);
        c[i].uv = backs[i].yz;
    }
    Polygon polygon = clipped_polygon(c[0], c[1], c[2]);
    for (int i = 1; i + 1 < polygon.count; i++) {
        Clip fan[3] = { polygon.corners[0], polygon.corners[i], polygon.corners[i + 1] };
        if (fan[0].position.w <= 0.0 || fan[1].position.w <= 0.0 || fan[2].position.w <= 0.0) {
            continue;
        }
        Triangle t;
        for (int j = 0; j < 3; j++) {
            screened(fan[j], u, t, j);
        }
        float area = edge(t.p[0], t.p[1], t.p[2].x, t.p[2].y);
        bool culled = (cull > 0.5 && cull < 1.5 && area > 0.0) || (cull > 1.5 && area < 0.0);
        if (culled) {
            continue;
        }
        Interpolated made = interpolated(t, at, size);
        if (made.covered) {
            return made;
        }
    }
    Interpolated none;
    none.covered = false;
    none.level = 0.0;
    none.depth = 0.0;
    for (int a = 0; a < 7; a++) {
        none.attributes[a] = 0.0;
    }
    return none;
}

float pick(float source, float diffuse, float texel) {
    return source < 0.5 ? diffuse : (source < 1.5 ? texel : diffuse * texel);
}

int wrapped(int at, int size, int mode) {
    if (mode == 1) {
        return ((at % size) + size) % size;
    }
    if (mode == 2) {
        return clamp(at, 0, size - 1);
    }
    int period = ((at % (2 * size)) + 2 * size) % (2 * size);
    return period < size ? period : 2 * size - 1 - period;
}

float4 fetched(texture2d<float> image, int2 at, uint chosen, int2 size, int mode) {
    uint2 texel = uint2(wrapped(at.x, size.x, mode), wrapped(at.y, size.y, mode));
    return image.read(texel, chosen);
}

// `raster::sample`: the nearest texel, or the four around the point weighed in single
// precision in the rasterizer's order.
float4 filtered(texture2d<float> image, float2 uv, uint chosen, int code) {
    int mode = code & 3;
    int2 size = int2(image.get_width(chosen), image.get_height(chosen));
    float x = uv.x * float(size.x) - 0.5;
    float y = uv.y * float(size.y) - 0.5;
    if ((code & 4) != 0) {
        return fetched(image, int2(int(floor(x + 0.5)), int(floor(y + 0.5))), chosen, size, mode);
    }
    float x0 = floor(x);
    float y0 = floor(y);
    float fx = x - x0;
    float fy = y - y0;
    int2 at = int2(int(x0), int(y0));
    float4 a = fetched(image, at, chosen, size, mode);
    float4 b = fetched(image, at + int2(1, 0), chosen, size, mode);
    float4 c = fetched(image, at + int2(0, 1), chosen, size, mode);
    float4 d = fetched(image, at + int2(1, 1), chosen, size, mode);
    float4 top = a + (b - a) * fx;
    float4 bottom = c + (d - c) * fx;
    return top + (bottom - top) * fy;
}

// The texel at `uv`: at the rasterizer's level for the triangle (`level`, from the corners when
// the triangle is `whole` in front of the camera; else from the coordinates' derivatives).
float4 sampled(Varyings in, float2 uv, float level, bool whole, constant float4 *f,
               texture2d<float> image, sampler s) {
    float4 lod = f[2];
    int code = int(lod.w);
    float chosen = 0.0;
    if (lod.z > 0.5) {
        if (!whole) {
            float2 size = float2(image.get_width(), image.get_height());
            float2 across = dfdx(in.flat_uv) * size;
            float2 down = dfdy(in.flat_uv) * size;
            float ratio = abs(across.x * down.y - across.y * down.x);
            level = 0.0;
            for (uint i = 0u; i < 16u && ratio >= 4.0; i++) {
                ratio *= 0.25;
                level += 1.0;
            }
            level += level_part(ratio);
        }
        chosen = max(level + lod.y, 0.0);
    }
    if (code > 0) {
        uint last = uint(code >> 3);
        uint near = min(uint(chosen), last);
        float part = chosen - floor(chosen);
        float4 texel = filtered(image, uv, near, code & 7);
        // `raster::Levels::sample`: the next level blended in by the fraction.
        if (lod.z < 1.5 || near >= last || part == 0.0) {
            return texel;
        }
        return texel + (filtered(image, uv, near + 1u, code & 7) - texel) * part;
    }
    return image.sample(s, uv, metal::level(chosen));
}

// `view::interface::Mapping::texel` at the pixel, and the colour software takes there.
float4 mapped(Varyings in, texture2d<float> image) {
    int flags = int(in.map_flags + 0.5) - 1;
    float x = in.position.x - 0.5;
    float y = in.position.y - 0.5;
    float across = (x + 0.5 - in.map_x.x) / in.map_x.y;
    float down = (y + 0.5 - in.map_y.x) / in.map_y.y;
    float a = (flags & 4) != 0 ? down : across;
    float b = (flags & 4) != 0 ? across : down;
    if ((flags & 1) != 0) {
        a = 1.0 - a;
    }
    if ((flags & 2) != 0) {
        b = 1.0 - b;
    }
    float u = in.map_x.z + a * in.map_x.w;
    float v = in.map_y.z + b * in.map_y.w;
    // The four texels around the point, weighed in 256ths as software weighs them
    // (`view::interface::sampled`).
    float2 most = float2(float(image.get_width() - 1u), float(image.get_height() - 1u));
    float2 fixed_at = floor(clamp(float2(u, v) - 0.5, float2(0.0), most) * 256.0 + 0.5);
    float2 first = floor(fixed_at / 256.0);
    float2 part = (fixed_at - first * 256.0) / 256.0;
    float2 next = min(first + 1.0, most);
    float4 above = mix(image.read(uint2(first.x, first.y), 0), image.read(uint2(next.x, first.y), 0), part.x);
    float4 below = mix(image.read(uint2(first.x, next.y), 0), image.read(uint2(next.x, next.y), 0), part.x);
    return mix(above, below, part.y);
}

// A channel as the byte the rasterizer rounds it to (`raster::byte`), so that the frame's
// conversion, whatever its precision, stores that byte.
float4 bytes(float4 rgba) {
    return floor(clamp(rgba, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
}

// A fragment's colour, and its depth as the rasterizer interpolates it where the triangle is
// whole in front of the camera (else the GPU's).
struct Shaded {
    float4 colour [[color(0)]];
    float depth [[depth(any)]];
};

Shaded shade(Varyings in, constant float4 *f, constant float4 *u, texture2d<float> image,
             sampler s);

fragment Shaded fragment_main(Varyings in [[stage_in]],
                              constant float4 *f [[buffer(0)]],
                              constant float4 *u [[buffer(1)]],
                              texture2d<float> image [[texture(0)]],
                              sampler s [[sampler(0)]]) {
    Shaded shaded = shade(in, f, u, image, s);
    shaded.colour = bytes(shaded.colour);
    return shaded;
}

// Blending in the fragment function, in single precision as `raster::blend` does, from the
// frame's colour: the pipeline's own blending rounds the source and the sum to its precision.
fragment Shaded fragment_alpha(Varyings in [[stage_in]],
                               constant float4 *f [[buffer(0)]],
                               constant float4 *u [[buffer(1)]],
                               texture2d<float> image [[texture(0)]],
                               sampler s [[sampler(0)]],
                               float4 below [[color(0)]]) {
    Shaded shaded = shade(in, f, u, image, s);
    float4 rgba = shaded.colour;
    float a = rgba.a;
    shaded.colour =
        bytes(float4(rgba.rgb * a + below.rgb * (1.0 - a), a * a + below.a * (1.0 - a)));
    return shaded;
}

fragment Shaded fragment_additive(Varyings in [[stage_in]],
                                  constant float4 *f [[buffer(0)]],
                                  constant float4 *u [[buffer(1)]],
                                  texture2d<float> image [[texture(0)]],
                                  sampler s [[sampler(0)]],
                                  float4 below [[color(0)]]) {
    Shaded shaded = shade(in, f, u, image, s);
    float4 rgba = shaded.colour;
    float a = rgba.a;
    shaded.colour = bytes(float4(rgba.rgb * a + below.rgb, a * a + below.a));
    return shaded;
}

Shaded shade(Varyings in, constant float4 *f, constant float4 *u, texture2d<float> image,
             sampler s) {
    float4 stage = f[1];
    float depth = in.position.z;
    float4 colour = in.colour;
    float2 uv = in.uv;
    float fogged = in.fog;
    float level = 0.0;
    bool whole = in.mode > 0.5;
    if (whole) {
        float2 size = float2(image.get_width(), image.get_height());
        float2 pixel = in.position.xy - 0.5;
        Interpolated at;
        if (in.mode < 1.5) {
            Triangle t = { { in.a_place, in.b_place, in.c_place },
                           { in.a_front, in.b_front, in.c_front },
                           { in.a_back, in.b_back, in.c_back } };
            at = interpolated(t, pixel, size);
        } else {
            at = clipped_at(in, u, pixel, size, f[3].y);
        }
        if (!at.covered) {
            discard_fragment();
        }
        depth = at.depth;
        fogged = at.attributes[0];
        colour = float4(at.attributes[1], at.attributes[2], at.attributes[3], at.attributes[4]);
        uv = float2(at.attributes[5], at.attributes[6]);
        level = at.level;
    }
    float4 texel = float4(1.0);
    if (stage.w > 0.5 && in.map_flags > 0.5) {
        texel = mapped(in, image).zyxw;
    } else if (stage.w > 0.5) {
        texel = sampled(in, uv, level, whole, f, image, s).zyxw;
    }
    float4 rgba = float4(pick(stage.x, colour.r, texel.r), pick(stage.x, colour.g, texel.g),
                         pick(stage.x, colour.b, texel.b), pick(stage.y, colour.a, texel.a));
    if (stage.z >= 0.0 && floor(clamp(rgba.a, 0.0, 1.0) * 255.0 + 0.5) <= stage.z) {
        discard_fragment();
    }
    float4 fog = f[0];
    if (fog.w > 0.5) {
        float k = clamp(fogged, 0.0, 1.0);
        rgba.rgb = rgba.rgb * k + fog.rgb * (1.0 - k);
    }
    Shaded shaded;
    shaded.colour = rgba;
    shaded.depth = depth;
    return shaded;
}
";

/// The shaders with `render::gpu`'s snapping constants defined before them.
fn shaders() -> String {
    let source = format!(
        "#define SNAP {:?}\n#define NUDGE {:?}\n#define REACH {:?}\n#define REACH_MAX {:?}\n{SHADERS}",
        gpu::SNAP,
        gpu::NUDGE,
        gpu::REACH,
        gpu::REACH_MAX
    );
    assert!(source.contains("vertex_main") && source.contains("fragment_main"), "two stages");
    assert!(source.starts_with("#define SNAP"), "the constants first");
    assert!(!source.contains("gl_Position"), "Metal's language, not OpenGL's");
    source
}

/// A device drawing `width × height` frames with no window, or why Metal could not start.
pub fn offscreen(width: u32, height: u32) -> Result<Device, String> {
    let mut metal = Metal::offscreen(width, height).map_err(|e| format!("Metal: {e:?}"))?;
    metal.program(&shaders())?;
    let device = Device::with(Api::Metal(Box::new(metal)))?;
    assert_eq!(device.size(), (width, height), "the frame asked for");
    assert!(format!("{device:?}").contains("Metal"), "the Metal interface");
    assert!(device.describe().starts_with("Metal"), "Metal's device describes itself");
    Ok(device)
}

/// A device drawing `width × height` frames and showing them on `window` through a
/// `CAMetalLayer`, each waiting for the display's refresh when `vsync`, or why Metal could not
/// start there.
pub fn on_window(
    window: &platform::Window,
    (width, height): (u32, u32),
    vsync: bool,
) -> Result<Device, String> {
    let mut metal = Metal::on_window(window, width, height, vsync)
        .map_err(|e| format!("Metal on the window: {e:?}"))?;
    metal.program(&shaders())?;
    let device = Device::with(Api::Metal(Box::new(metal)))?;
    assert_eq!(device.size(), (width, height), "the frame asked for");
    assert!(format!("{device:?}").contains("Metal"), "the Metal interface");
    assert!(device.describe().starts_with("Metal"), "Metal's device describes itself");
    Ok(device)
}

#[cfg(test)]
mod tests {
    use crate::opengl::tests::{
        Gpu, clipped, difference, fan, features, interface, menus_agree, pointer, seams, waterloo,
    };

    /// The fixed-function features (`crate::opengl::tests::features`: a textured, mipmapped
    /// quad under fog in perspective, a lit triangle, an alpha-blended one, an additive one and
    /// an alpha-tested texture) through software and Metal: the same frame, but for a level of
    /// rounding. Metal covers, interpolates, samples, tests depth and blends each pixel as the
    /// rasterizer does, from the triangle's corners (the shaders' `covers` and `interpolated`).
    /// Skipped where Metal has no device.
    #[test]
    fn metal_draws_the_features_as_software_does() {
        let (software, metal) = features(Gpu::Metal);
        let Some(metal) = metal else {
            eprintln!("no Metal device; skipping");
            return;
        };
        let (largest, mean, share) = difference(&software, &metal, 8);
        eprintln!("Metal features: max {largest}, mean {mean:.4}, {:.3}% past 8", share * 100.0);
        assert!(largest <= 2, "within rounding everywhere: {largest}");
        assert!(mean < 0.01, "close on average: {mean}");
    }

    /// Waterloo as the game draws it, top-down and in perspective at 800 x 600, through
    /// software and Metal: the same frames but for a few pixels a level apart (on an Apple M4:
    /// seven pixels each, at most one level; 0.27 and 0.029 a channel on average, the seams' and
    /// minified textures' hundreds of thousands of pixels, before Metal interpolated as the
    /// rasterizer does). Skipped without the user's data or a Metal device.
    #[test]
    fn metal_draws_waterloo_as_software_does() {
        let Some(found) = waterloo(Gpu::Metal) else { return };
        assert_eq!(found.len(), 2, "both cameras");
        for (name, (largest, mean, share)) in found {
            assert!(largest <= 4, "{name}: within rounding everywhere: {largest}");
            assert!(mean < 0.005, "{name}: close on average: {mean}");
            assert!(share == 0.0, "{name}: no pixel apart past 16: {share}");
        }
    }

    /// Every pixel of a fan of eight triangles around a corner on a pixel centre goes to the
    /// same triangle as in software: Metal's window space is Direct3D's, rows downward, and its
    /// top-left rule the rasterizer's. Culling drops the same winding: a clockwise and a
    /// counter-clockwise triangle under clockwise culling leave the frames equal.
    #[test]
    fn metal_gives_shared_pixels_to_the_rasterizers_triangles() {
        let (software, metal) = fan(Gpu::Metal);
        assert!(software.iter().filter(|p| **p != 0).count() > 50, "the fan is drawn");
        let Some(metal) = metal else {
            eprintln!("no Metal device; skipping");
            return;
        };
        // Each pixel apart, with both colours: a neighbour's colour says the corners' arithmetic
        // differs, the clear colour that the GPU did not reach the pixel (`notes/rendering.md` 15.3).
        let apart: Vec<_> = (0..16u32 * 16)
            .zip(software.iter().zip(&metal))
            .filter(|(_, (s, m))| s != m)
            .map(|(at, (s, m))| (at % 16, at / 16, *s, *m))
            .collect();
        assert!(apart.is_empty(), "pixels (x, y, software, Metal) apart: {apart:x?}");
        assert_eq!(software.len(), 16 * 16, "the whole fan's frame");
        let (software, metal) = culled();
        assert!(software.contains(&0x0000_ff00), "the counter-clockwise one drawn");
        assert!(!software.contains(&0x00ff_0000), "the clockwise one culled");
        assert_eq!(Some(software), metal, "Metal culls the same one");
    }

    /// Two triangles, one wound each way on screen, under the usual state's culling.
    fn culled() -> (Vec<u32>, Option<Vec<u32>>) {
        use render::raster::{State, Vertex};
        let at = |x: f32, y: f32, colour: u32| Vertex {
            position: [x, y, 0.5],
            colour,
            ..Vertex::default()
        };
        let red = 0xffff_0000u32;
        let green = 0xff00_ff00u32;
        let triangles = [
            at(-0.9, 0.9, red),
            at(-0.1, 0.9, red),
            at(-0.9, 0.1, red),
            at(0.1, 0.9, green),
            at(0.1, 0.1, green),
            at(0.9, 0.9, green),
        ];
        let state = State::USUAL;
        crate::opengl::tests::both(Gpu::Metal, (32, 32), &|list| {
            list.clear(0, 1.0);
            list.draw_triangles(&state, &render::command::START_TRANSFORM, &triangles, &[], None);
        })
    }

    /// The pointer, keyed, at its pixel: Metal's frame is software's exactly.
    #[test]
    fn metal_draws_the_pointer_keyed_at_its_pixel() {
        let (software, metal) = pointer(Gpu::Metal);
        let Some(metal) = metal else {
            eprintln!("no Metal device; skipping");
            return;
        };
        assert_eq!(software, metal, "Metal's pointer is the rasterizer's");
    }

    /// The in-game form and its captions as quads through Metal, against software: within a
    /// level or two of blending's rounding but for texels at a tie, as OpenGL. Skipped without
    /// the user's data or a Metal device.
    #[test]
    fn metal_draws_the_interface_as_software_does() {
        let Some((_, mean, share)) = interface(Gpu::Metal) else { return };
        assert!(mean < 0.6, "close on average: {mean}");
        assert!(share < 0.025, "few pixels apart: {share}");
    }

    /// The menus through Metal, against software, as through OpenGL. Skipped without the
    /// user's data or a Metal device.
    #[test]
    fn metal_draws_the_menus_as_software_does() {
        let checked = menus_agree(Gpu::Metal);
        eprintln!("{checked} menu forms checked");
    }

    /// The in-game form through Metal leaves no seam software fills, at whole and fractional
    /// scales. Skipped without the user's data or a Metal device.
    #[test]
    fn metal_draws_the_interface_without_seams() {
        let Some(found) = seams(Gpu::Metal) else { return };
        for ((width, height), count) in found {
            assert_eq!(count, 0, "no seams at {width} x {height}");
        }
    }

    /// Shaders that do not compile, or compile without the functions a pipeline needs, are an
    /// error the caller can report (the app falls back to OpenGL), not a panic; the device then
    /// drops cleanly. Skipped where Metal has no device.
    #[test]
    fn metal_reports_shaders_that_do_not_compile() {
        let Ok(mut metal) = platform::Metal::offscreen(8, 8) else {
            eprintln!("no Metal device; skipping");
            return;
        };
        let broken = metal.program("vertex_main fragment_main: not the Metal Shading Language");
        let error = broken.expect_err("a compile error");
        eprintln!("the compiler said: {error}");
        assert!(!error.is_empty(), "the compiler's words");
        let missing =
            "#include <metal_stdlib>\nvertex float4 vertex_main() { return float4(0.0); }";
        let missing = format!("{missing}\n// fragment_main is not here");
        assert!(metal.program(&missing).is_err(), "no fragment function");
        drop(metal);
    }

    /// Triangles across the near and far planes and behind the camera (`clipped`) through
    /// software and Metal: the fragment function clips each as the rasterizer does and draws its
    /// fan (`clipped_at`), so the frames agree within a level. Skipped where Metal has no device.
    #[test]
    fn metal_draws_clipped_triangles_as_software_does() {
        let (software, metal) = clipped(Gpu::Metal, false);
        let Some(metal) = metal else {
            eprintln!("no Metal device; skipping");
            return;
        };
        let (largest, mean, share) = difference(&software, &metal, 8);
        eprintln!("Metal clipped: max {largest}, mean {mean:.4}, {share:.5} past 8");
        assert!(largest <= 2, "within rounding everywhere: {largest}");
        assert!(mean < 0.01, "close on average: {mean}");
    }

    /// The clipped ground with the two mip levels around blended (the "Trilinear Filter"
    /// option), through software and Metal: held to the nearest level's bounds. Skipped where
    /// Metal has no device.
    #[test]
    fn metal_blends_mip_levels_as_software_does() {
        let (software, Some(metal)) = clipped(Gpu::Metal, true) else {
            eprintln!("no Metal device; skipping");
            return;
        };
        assert!(software != clipped(Gpu::Metal, false).0, "blending shows");
        let (largest, mean, share) = difference(&software, &metal, 8);
        eprintln!("Metal blended: max {largest}, mean {mean:.4}, {share:.5} past 8");
        assert!(largest <= 2, "within rounding everywhere: {largest}");
        assert!(mean < 0.01, "close on average: {mean}");
    }

    /// The GPUs' figures side by side, for the record: run with `--nocapture` to read them.
    #[test]
    fn metal_and_opengl_differ_from_software_alike() {
        for gpu in [Gpu::OpenGl, Gpu::Metal] {
            if let (software, Some(drawn)) = features(gpu) {
                let (largest, mean, share) = difference(&software, &drawn, 8);
                eprintln!("{gpu:?} features: max {largest}, mean {mean:.4}, {share:.5} past 8");
                assert!(mean < 2.5, "{gpu:?}: close on average");
            }
            if let (software, Some(drawn)) = clipped(gpu, false) {
                let (largest, mean, share) = difference(&software, &drawn, 8);
                eprintln!("{gpu:?} clipped: max {largest}, mean {mean:.4}, {share:.5} past 8");
                assert!(mean < 2.5, "{gpu:?}: close on average");
            }
        }
    }
}
