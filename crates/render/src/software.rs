//! The software backend: executes a command list ([`crate::command`]) with the rasterizer
//! ([`crate::raster`]) into a colour and depth target. It is the reference every other backend
//! is compared with, and the fallback where no GPU driver works.

use crate::command::{Command, Ground, List, Pools, Recorded, START_TRANSFORM};
use crate::raster::{State, Target, Texture, Vertex, draw_lines, draw_points, draw_triangles};

/// Executes `recorded` into `target`, which must be the frame the list was recorded for, or a
/// band of it inside the list's band. Returns the pixels written.
pub fn execute(recorded: &Recorded<'_, '_>, target: &mut Target<'_>) -> u64 {
    let viewport = recorded.viewport;
    assert_eq!((viewport.width, viewport.height), (target.width, target.height), "its frame");
    assert!(
        target.top >= viewport.top && target.top + target.rows <= viewport.top + viewport.rows,
        "a band the list was recorded for"
    );
    assert!(recorded.commands.len() <= crate::index(u32::MAX), "a bounded list");
    let mut state = State::USUAL;
    let mut transform = START_TRANSFORM;
    let mut texture: Option<Texture<'_>> = None;
    let (mut written, mut shapes) = (0u64, 0u64);
    for command in recorded.commands {
        match *command {
            Command::Clear { colour, depth } => {
                target.colour.fill(colour);
                target.depth.fill(depth);
            }
            Command::State(set) => state = set,
            Command::Transform(set) => transform = set,
            Command::Texture(set) => texture = set,
            Command::Triangles { vertices, indices } => {
                let (vertices, indices) =
                    (&recorded.vertices[vertices.range()], &recorded.indices[indices.range()]);
                shapes += vertices.len().max(indices.len()) as u64;
                written += u64::from(draw_triangles(
                    target,
                    &state,
                    &transform,
                    vertices,
                    indices,
                    texture.as_ref(),
                ));
            }
            Command::Mesh { mesh, indices, ground, tween } => {
                let indices = &mesh.indices[indices.range()];
                shapes += indices.len() as u64;
                let texture = texture.as_ref();
                written += match (ground, tween) {
                    (_, Some(tween)) => draw_tweened(
                        target,
                        (&state, &transform, texture),
                        (mesh.vertices, indices),
                        &tween,
                    ),
                    (None, None) => u64::from(draw_triangles(
                        target,
                        &state,
                        &transform,
                        mesh.vertices,
                        indices,
                        texture,
                    )),
                    (Some(ground), None) => draw_ground(
                        target,
                        (&state, &transform, texture),
                        (mesh.vertices, indices),
                        &ground,
                    ),
                };
            }
            Command::Lines(points) => {
                shapes += points.range().len() as u64;
                written += u64::from(draw_lines(target, &state, &recorded.points[points.range()]));
            }
            Command::Points(points) => {
                shapes += points.range().len() as u64;
                written += u64::from(draw_points(target, &state, &recorded.points[points.range()]));
            }
        }
    }
    assert!(
        // The triangles of one draw may lie over each other, nearer after farther.
        written <= u64::from(target.width) * u64::from(target.rows) * shapes,
        "each triangle, line and point writes a pixel at most once"
    );
    assert!(target.depth.len() == target.colour.len(), "a depth per pixel");
    written
}

/// Triangles a ground draw treats and draws at a time, from a buffer on the stack.
const GROUND_BATCH_TRIANGLES: usize = 64;
/// The corners a ground draw remembers having treated, by index modulo this.
const TREATED_RECENT: usize = 8;
const _: () = assert!(TREATED_RECENT >= 4, "a quad's corners at least");

/// Draws a ground mesh's triangles (`indices` into `vertices`) with the ground's treatment
/// (`command::Ground`): each corner copied, dropped by the shore's wave and dimmed by the fog
/// of war's light, then drawn as the rasterizer draws any triangle. Returns the pixels written.
fn draw_ground(
    target: &mut Target<'_>,
    (state, transform, texture): (&State, &crate::raster::Transform, Option<&Texture<'_>>),
    (vertices, indices): (&[Vertex], &[u16]),
    ground: &Ground<'_>,
) -> u64 {
    assert!(indices.len() % 3 == 0, "whole triangles");
    assert!(ground.light.is_none_or(|l| l.width > 0 && l.height > 0), "a light map with points");
    let mut batch = [Vertex::default(); GROUND_BATCH_TRIANGLES * 3];
    let mut slots = [0u16; GROUND_BATCH_TRIANGLES * 3];
    let mut written = 0u64;
    for run in indices.chunks(GROUND_BATCH_TRIANGLES * 3) {
        // Each corner treated once while recent corners repeat (a quad's two triangles share
        // two), and the batch drawn indexed, so that the rasterizer's transform cache meets the
        // shared corners again: the same values, transformed fewer times.
        let mut recent = [(u32::MAX, 0u16); TREATED_RECENT];
        let (mut used, mut kept) = (0usize, 0usize);
        for index in run {
            let Some(vertex) = vertices.get(usize::from(*index)) else { continue };
            let seen = recent[usize::from(*index) % TREATED_RECENT];
            let slot = if seen.0 == u32::from(*index) {
                seen.1
            } else {
                batch[kept] = treated(vertex, ground);
                let slot = u16::try_from(kept).expect("a batch's corners");
                recent[usize::from(*index) % TREATED_RECENT] = (u32::from(*index), slot);
                kept += 1;
                slot
            };
            slots[used] = slot;
            used += 1;
        }
        // A corner past the vertices drops its triangle's alignment: draw whole ones only.
        let whole = if used == run.len() { used } else { 0 };
        let drawn = (&batch[..kept], &slots[..whole]);
        written += if whole == 0 {
            0
        } else {
            u64::from(draw_triangles(target, state, transform, drawn.0, drawn.1, texture))
        };
    }
    assert!(written <= u64::from(target.width) * u64::from(target.rows) * indices.len() as u64);
    written
}

/// Draws a mesh's triangles (`indices` into `vertices`) between its frame and `tween`'s next
/// (`command::Tween`): each corner's position and normal moved the fraction of the way, as
/// `view::model` blends a pose, then drawn as the rasterizer draws any triangle. Returns the
/// pixels written.
fn draw_tweened(
    target: &mut Target<'_>,
    (state, transform, texture): (&State, &crate::raster::Transform, Option<&Texture<'_>>),
    (vertices, indices): (&[Vertex], &[u16]),
    tween: &crate::command::Tween<'_>,
) -> u64 {
    assert!(indices.len() % 3 == 0, "whole triangles");
    assert_eq!(vertices.len(), tween.next.vertices.len(), "the same vertices in two frames");
    let fraction = tween.fraction;
    let mut batch = [Vertex::default(); GROUND_BATCH_TRIANGLES * 3];
    let mut written = 0u64;
    for run in indices.chunks(GROUND_BATCH_TRIANGLES * 3) {
        let mut used = 0usize;
        for index in run {
            let at = usize::from(*index);
            let (Some(from), Some(to)) = (vertices.get(at), tween.next.vertices.get(at)) else {
                continue;
            };
            let mix = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] {
                core::array::from_fn(|k| a[k] + (b[k] - a[k]) * fraction)
            };
            batch[used] = Vertex {
                position: mix(from.position, to.position),
                normal: mix(from.normal, to.normal),
                ..*from
            };
            used += 1;
        }
        let whole = if used == run.len() { used } else { 0 };
        written +=
            u64::from(draw_triangles(target, state, transform, &batch[..whole], &[], texture));
    }
    assert!(written <= u64::from(target.width) * u64::from(target.rows) * indices.len() as u64);
    written
}

/// A ground vertex as drawn: dropped by the wave below its line, its colour scaled by its grid
/// point's light.
fn treated(vertex: &Vertex, ground: &Ground<'_>) -> Vertex {
    let [phase, amplitude, below] = ground.wave;
    let mut drawn = *vertex;
    if vertex.position[2] < below {
        drawn.position[2] -= crate::math::sin(vertex.normal[0] + phase) * amplitude;
    }
    if let Some(light) = ground.light {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "grid points")]
        let (x, y) = (vertex.position[0].max(0.0) as u32, vertex.position[1].max(0.0) as u32);
        let at = crate::index(y.min(light.height - 1)) * crate::index(light.width)
            + crate::index(x.min(light.width - 1));
        let bright = light.texels.get(at).map_or(255, |t| t & 0xff);
        let scale = |shift: u32| (vertex.colour >> shift & 0xff) * bright / 255;
        drawn.colour = (vertex.colour & 0xff00_0000) | scale(16) << 16 | scale(8) << 8 | scale(0);
    }
    assert!(drawn.position[2] <= vertex.position[2] + amplitude.abs(), "dropped by the wave");
    assert_eq!(drawn.colour >> 24, vertex.colour >> 24, "the alpha kept");
    drawn
}

/// Records a list with `record` over `pools`, recorded for `target`'s frame and band, and
/// executes it into `target` as it fills and at the end. Returns what `record` returned and the
/// pixels written.
pub fn draw<'t, R>(
    target: &mut Target<'_>,
    pools: Pools<'_, 't>,
    record: impl FnOnce(&mut List<'_, '_, 't>) -> R,
) -> (R, u64) {
    let viewport = target.viewport();
    let mut sink = |recorded: &Recorded<'_, 't>| execute(recorded, target);
    let mut list = List::new(viewport, pools, &mut sink);
    let result = record(&mut list);
    let dropped = list.dropped();
    let written = list.finish();
    assert_eq!(dropped, 0, "the pools hold every draw");
    assert!(viewport.rows > 0 || written == 0, "no rows, no pixels");
    (result, written)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::command::{Command, List, Pools, Viewport};
    use crate::math::IDENTITY;
    use crate::raster::{Blend, Cull, Depth, State, Target, Vertex, draw_triangles};
    use std::vec;

    /// Many triangles of one draw over each other, each nearer than the last, write every pixel
    /// many times: a rally point's flags in a frame of few draws ended the game.
    #[test]
    fn one_draw_may_cover_itself() {
        let (mut colour, mut depth) = (vec![0u32; 64], vec![1.0f32; 64]);
        let mut target = Target::new(8, 8, &mut colour, &mut depth);
        let scene: vec::Vec<Vertex> = (0..16u8)
            .flat_map(|n| {
                let z = 0.9 - f32::from(n) * 0.05;
                [(-1.0, 1.0), (3.0, 1.0), (-1.0, -3.0)]
                    .map(|(x, y)| Vertex { position: [x, y, z], ..Vertex::default() })
            })
            .collect();
        let state = State { cull: Cull::None, alpha_above: None, ..State::USUAL };
        let written = std::cell::Cell::new(0u64);
        let mut sink = |r: &crate::command::Recorded<'_, '_>| {
            let drawn = super::execute(r, &mut target);
            written.set(written.get() + drawn);
            drawn
        };
        let mut commands = [Command::Clear { colour: 0, depth: 1.0 }; 8];
        let (mut vertices, mut indices) = ([Vertex::default(); 48], [0u16; 48]);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut [],
        };
        let mut list = List::new(Viewport::whole(8, 8), pools, &mut sink);
        list.draw_triangles(&state, &crate::command::START_TRANSFORM, &scene, &[], None);
        list.finish();
        assert_eq!(written.get(), 16 * 64, "each of them over the whole frame");
    }

    /// A frame drawn through a command list, as whole and as uneven bands each executing its
    /// own list, is the frame drawn straight through the rasterizer, pixel for pixel: a clear,
    /// an opaque triangle and blended ones over it, with a pool small enough to flush midway.
    #[test]
    fn lists_draw_what_the_rasterizer_draws() {
        const W: u32 = 11;
        const H: u32 = 17;
        let at = |x: f32, y: f32, z: f32, colour: u32| Vertex {
            position: [x, y, z],
            colour,
            ..Vertex::default()
        };
        let scene = [
            at(-1.0, 1.0, 0.5, 0xff20_4060),
            at(0.9, 0.3, 0.5, 0xff20_4060),
            at(-0.7, -1.0, 0.5, 0xff20_4060),
            at(-0.2, 0.9, 0.3, 0x80ff_0000),
            at(1.4, -0.1, 0.2, 0x8000_ff00),
            at(0.1, -1.3, 0.4, 0x8000_00ff),
        ];
        let opaque = State { cull: Cull::None, alpha_above: None, ..State::USUAL };
        let blended = State { blend: Blend::Alpha, depth: Depth::Test, ..opaque };
        let transform = crate::command::START_TRANSFORM;
        let size = (W * H) as usize;
        let (mut straight, mut depth) = (vec![0x0012_3456u32; size], vec![1.0f32; size]);
        let mut target = Target::new(W, H, &mut straight, &mut depth);
        draw_triangles(&mut target, &opaque, &transform, &scene[..3], &[], None);
        draw_triangles(&mut target, &blended, &transform, &scene[3..], &[], None);
        let band = |top: u32, rows: u32| {
            let (mut colour, mut depth) =
                (vec![0u32; (W * rows) as usize], vec![0.5f32; (W * rows) as usize]);
            let mut target = Target::band((W, H), (top, rows), &mut colour, &mut depth);
            let mut sink = |r: &crate::command::Recorded<'_, '_>| super::execute(r, &mut target);
            let mut commands = [Command::Clear { colour: 0, depth: 1.0 }; 6];
            let (mut vertices, mut indices) = ([Vertex::default(); 4], [0u16; 4]);
            let pools = Pools {
                commands: &mut commands,
                vertices: &mut vertices,
                indices: &mut indices,
                points: &mut [],
            };
            let mut list = List::new(Viewport::band((W, H), (top, rows)), pools, &mut sink);
            list.clear(0x0012_3456, 1.0);
            assert!(list.draw_triangles(&opaque, &transform, &scene[..3], &[], None));
            assert!(list.draw_triangles(&blended, &transform, &scene[3..], &[], None));
            assert!(list.finish() > 0, "pixels written");
            colour
        };
        assert_eq!(band(0, H), straight, "the whole frame");
        let stacked: vec::Vec<u32> =
            [(0, 5), (5, 1), (6, 11)].into_iter().flat_map(|(top, rows)| band(top, rows)).collect();
        assert_eq!(stacked, straight, "bands, each its own list");
    }

    /// A retained mesh drawn through the list is the same triangles drawn straight, pixel for
    /// pixel; with a ground treatment whose wave is still and whose light is full, the same
    /// again; a light map darkening one corner's grid point darkens the pixels near it alone.
    #[test]
    fn meshes_draw_what_the_rasterizer_draws() {
        use crate::command::{Ground, Mesh, Span};
        const W: u32 = 16;
        let at = |x: f32, y: f32| Vertex {
            position: [x, y, 0.5],
            colour: 0xffc0_c0c0,
            ..Vertex::default()
        };
        // A unit square of grid points 0..2, the frame looking at it under a scale.
        let quad = [at(0.0, 0.0), at(2.0, 0.0), at(0.0, 2.0), at(2.0, 2.0)];
        let indices = [0u16, 1, 2, 2, 1, 3];
        let scale = crate::math::Matrix([
            1.0, 0.0, 0.0, -1.0, 0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let transform = crate::raster::Transform { world_view: scale, projection: IDENTITY };
        let state = State { cull: Cull::None, alpha_above: None, ..State::USUAL };
        let draw = |ground: Option<Ground<'_>>, through_list: bool| {
            let (mut colour, mut depth) = (vec![0u32; (W * W) as usize], vec![1.0f32; 256]);
            let mut target = Target::new(W, W, &mut colour, &mut depth);
            if through_list {
                let mut sink =
                    |r: &crate::command::Recorded<'_, '_>| super::execute(r, &mut target);
                let mut commands = [Command::Clear { colour: 0, depth: 1.0 }; 8];
                let pools = Pools {
                    commands: &mut commands,
                    vertices: &mut [],
                    indices: &mut [],
                    points: &mut [],
                };
                let mut list = List::new(Viewport::whole(W, W), pools, &mut sink);
                let mesh = Mesh { id: 1, version: 0, vertices: &quad, indices: &indices };
                let span = Span { first: 0, count: 6 };
                assert!(list.draw_mesh((&state, &transform, None), mesh, span, ground));
                list.finish();
            } else {
                draw_triangles(&mut target, &state, &transform, &quad, &indices, None);
            }
            colour
        };
        let straight = draw(None, false);
        assert!(straight.contains(&0x00c0_c0c0), "the square is drawn");
        assert_eq!(draw(None, true), straight, "a mesh is its triangles");
        let full = [0xffff_ffffu32; 9];
        let still = |texels: &'static [u32]| Ground {
            wave: [0.0, 0.0, -0.5],
            light: Some(crate::raster::Texture { width: 3, height: 3, texels, levels: &[] }),
            light_version: 0,
        };
        let full: &'static [u32] = std::boxed::Box::leak(std::boxed::Box::new(full));
        assert_eq!(draw(Some(still(full)), true), straight, "a still wave and full light");
        let mut dark = [0xffff_ffffu32; 9];
        dark[0] = 0xff00_0000;
        let dark: &'static [u32] = std::boxed::Box::leak(std::boxed::Box::new(dark));
        let dimmed = draw(Some(still(dark)), true);
        assert!(dimmed[W as usize + 1] < straight[W as usize + 1], "near the dark point");
        let far = (W * W) as usize - 1;
        assert_eq!(dimmed[far], straight[far], "the far triangle, which lacks that corner");
    }

    /// A mesh tweened halfway toward a next frame whose square is moved right draws what the
    /// rasterizer draws from the square moved halfway, pixel for pixel; at fraction 0 it is the
    /// first frame's square.
    #[test]
    fn tweened_meshes_draw_the_blended_frame() {
        use crate::command::{Mesh, Span, Tween};
        const W: u32 = 16;
        let at = |x: f32, y: f32| Vertex {
            position: [x, y, 0.5],
            colour: 0xffc0_c0c0,
            ..Vertex::default()
        };
        let first = [at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)];
        let moved = first.map(|v| at(v.position[0] + 1.0, v.position[1]));
        let halfway = first.map(|v| at(v.position[0] + 0.5, v.position[1]));
        let indices = [0u16, 1, 2, 2, 1, 3];
        let scale = crate::math::Matrix([
            0.5, 0.0, 0.0, -1.0, 0.0, -0.5, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let transform = crate::raster::Transform { world_view: scale, projection: IDENTITY };
        let state = State { cull: Cull::None, alpha_above: None, ..State::USUAL };
        let tweened = |fraction: f32| {
            let (mut colour, mut depth) = (vec![0u32; (W * W) as usize], vec![1.0f32; 256]);
            let mut target = Target::new(W, W, &mut colour, &mut depth);
            let mut sink = |r: &crate::command::Recorded<'_, '_>| super::execute(r, &mut target);
            let mut commands = [Command::Clear { colour: 0, depth: 1.0 }; 8];
            let pools = Pools {
                commands: &mut commands,
                vertices: &mut [],
                indices: &mut [],
                points: &mut [],
            };
            let mut list = List::new(Viewport::whole(W, W), pools, &mut sink);
            let mesh = Mesh { id: 1, version: 0, vertices: &first, indices: &indices };
            let next = Mesh { id: 2, version: 0, vertices: &moved, indices: &indices };
            let span = Span { first: 0, count: 6 };
            let tween = Tween { next, fraction };
            assert!(list.draw_mesh_tweened((&state, &transform, None), mesh, span, tween));
            list.finish();
            colour
        };
        let straight = |vertices: &[Vertex]| {
            let (mut colour, mut depth) = (vec![0u32; (W * W) as usize], vec![1.0f32; 256]);
            let mut target = Target::new(W, W, &mut colour, &mut depth);
            draw_triangles(&mut target, &state, &transform, vertices, &indices, None);
            colour
        };
        assert_eq!(tweened(0.5), straight(&halfway), "halfway between the frames");
        assert_eq!(tweened(0.0), straight(&first), "the first frame itself");
        assert_ne!(straight(&halfway), straight(&first), "the frames differ on screen");
    }
}
