//! The command list: what a frame draws, as the slice of fixed-function Direct3D 7 the original
//! used (`notes/rendering.md`), recorded once and executed by a backend. The software
//! rasterizer ([`crate::software`]) is the reference backend; GPU backends (OpenGL and Metal)
//! lower the same commands through [`crate::gpu`].
//!
//! A list is caller-provided storage: commands, a vertex pool, an index pool and a pool of 2D
//! points. Draws refer to runs of the pools by [`Span`], so the list holds no pointers into the
//! caller's scratch and can be handed to another backend as it is. State is recorded only when
//! it changes, as the original's `GERasterizer` filters redundant state (1.2). When the pools are
//! full the list hands what it holds to its sink (the backend), empties, and carries on: a frame
//! is then several lists in a row, each starting from the default state, which is how the
//! original's ring vertex buffer wraps with discard (8.1). Nothing here allocates.
//!
//! Retained meshes ([`Mesh`]) are the exception to copying: their vertices and indices live in the
//! caller's storage across frames, and a draw of one ([`List::draw_mesh`]) names them by id and
//! version, so a GPU backend uploads them once. A ground mesh carries a treatment ([`Ground`]):
//! the shore's and the water's waves and the fog of war, applied by the backend as it draws, so
//! the mesh itself never changes from frame to frame.
//!
//! A list may be recorded for a band of the frame's rows ([`Viewport::band`]): recorders skip
//! what cannot reach the band, so a band's list is the whole frame's list less draws that cover
//! none of its pixels, and executes to the same pixels there.

use crate::math::IDENTITY;
use crate::raster::{Point2, SIDE_MAX, State, Texture, Transform, Vertex};

/// A run of one of a list's pools: its first element and how many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub first: u32,
    pub count: u32,
}

impl Span {
    /// The run as a slice index range.
    pub fn range(&self) -> core::ops::Range<usize> {
        let first = crate::index(self.first);
        let range = first..first + crate::index(self.count);
        assert!(range.start <= range.end, "a forward run");
        assert_eq!(range.len(), crate::index(self.count), "its count");
        range
    }
}

/// The frame a list draws into: `width × height` pixels, of which the list is recorded for the
/// band of `rows` rows from `top` (the whole frame by [`Viewport::whole`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub top: u32,
    pub rows: u32,
}

impl Viewport {
    pub fn whole(width: u32, height: u32) -> Viewport {
        let whole = Viewport::band((width, height), (0, height));
        assert!(whole.is_whole(), "every row");
        assert_eq!((whole.width, whole.height), (width, height), "the frame asked for");
        whole
    }

    pub fn band((width, height): (u32, u32), (top, rows): (u32, u32)) -> Viewport {
        assert!(width <= SIDE_MAX && height <= SIDE_MAX, "a bounded frame");
        assert!(top.checked_add(rows).is_some_and(|end| end <= height), "a band of the frame");
        assert!(rows <= height, "no more rows than the frame");
        Viewport { width, height, top, rows }
    }

    /// Whether the band is the whole frame.
    pub fn is_whole(&self) -> bool {
        assert!(self.top + self.rows <= self.height, "a band of the frame");
        let whole = self.top == 0 && self.rows == self.height;
        assert!(!whole || self.rows == self.height, "every row");
        whole
    }
}

/// A retained mesh: vertices and indices that live longer than a frame (the terrain, built once
/// a map), which a GPU backend uploads once and keeps under `id`, uploading again only when
/// `version` changes, rather than copying them into every list. The software backend reads
/// them where they are. Indices count from the mesh's first vertex.
#[derive(Clone, Copy, Debug)]
pub struct Mesh<'t> {
    pub id: u32,
    pub version: u32,
    pub vertices: &'t [Vertex],
    pub indices: &'t [u16],
}

/// What a backend does to a ground mesh's vertices as it draws them, so that the mesh itself
/// never changes from frame to frame (`notes/rendering.md` 8.4, `TransformToCamera`):
///
/// - The shore's wave: a vertex lower than `wave[2]` drops by `sin(normal[0] + wave[0]) ×
///   wave[1]`, its normal's x carrying its own phase (the ground has no normals: it is unlit).
/// - The fog of war: `light`, if any, holds a brightness for each grid point in each texel's low
///   byte (255 full), `width` points a row; a vertex at grid point `(x, y)` (its position) has
///   its colour scaled by that point's brightness. `light_version` changes whenever the texels
///   do, so a GPU backend knows to upload them again.
#[derive(Clone, Copy, Debug)]
pub struct Ground<'t> {
    pub wave: [f32; 3],
    pub light: Option<Texture<'t>>,
    pub light_version: u32,
}

/// A retained mesh drawn between two of its frames (`GEModel::SetFractionalFramePosition`,
/// `notes/rendering.md` 8.1): `next` is the same vertices in the next frame, and each vertex's
/// position and normal are moved `fraction` of the way to the next's, `a + (b − a) × fraction`,
/// its colour and texture coordinate kept, as `view::model` blends a pose on the CPU. A GPU
/// backend does it in its vertex stage with both meshes bound.
#[derive(Clone, Copy, Debug)]
pub struct Tween<'t> {
    pub next: Mesh<'t>,
    pub fraction: f32,
}

/// One command. Draws use the state, transform and texture last set in the same list; a list
/// starts from [`State::USUAL`], the identity transform and no texture.
#[derive(Clone, Copy, Debug)]
pub enum Command<'t> {
    /// A retained mesh's triangle list: its indices `indices`, with the ground's treatment if
    /// any, or moved toward its next frame if tweened.
    Mesh {
        mesh: Mesh<'t>,
        indices: Span,
        ground: Option<Ground<'t>>,
        tween: Option<Tween<'t>>,
    },
    /// Clears the colour to `colour` (`0x00RRGGBB`) and the depth to `depth`.
    Clear {
        colour: u32,
        depth: f32,
    },
    State(State),
    Transform(Transform),
    Texture(Option<Texture<'t>>),
    /// A triangle list: the pool's vertices `vertices`, and indices `indices` counted from the
    /// first of them; with no indices, every three vertices are a triangle.
    Triangles {
        vertices: Span,
        indices: Span,
    },
    /// A 2D line list and a 2D point list from the point pool (`raster::draw_lines`).
    Lines(Span),
    Points(Span),
}

/// What a list holds, for a backend to execute.
#[derive(Clone, Copy, Debug)]
pub struct Recorded<'r, 't> {
    pub viewport: Viewport,
    pub commands: &'r [Command<'t>],
    pub vertices: &'r [Vertex],
    pub indices: &'r [u16],
    pub points: &'r [Point2],
}

/// The storage a list records into.
#[derive(Debug)]
pub struct Pools<'b, 't> {
    pub commands: &'b mut [Command<'t>],
    pub vertices: &'b mut [Vertex],
    pub indices: &'b mut [u16],
    pub points: &'b mut [Point2],
}

/// The backend a list hands its commands to when full and when flushed. It returns what it
/// counts as drawn (the software backend: pixels written; a GPU backend: triangles).
pub type Sink<'s, 't> = &'s mut dyn FnMut(&Recorded<'_, 't>) -> u64;

/// Commands one draw adds at most: its state, transform, texture and the draw.
const DRAW_COMMANDS: u32 = 4;

/// A command list being recorded.
pub struct List<'b, 's, 't> {
    viewport: Viewport,
    pools: Pools<'b, 't>,
    /// Commands, vertices, indices and points used.
    used: [u32; 4],
    /// The state, transform and texture this list has set, or `None` before it sets them.
    state: Option<State>,
    transform: Option<Transform>,
    texture: Option<Option<Texture<'t>>>,
    /// See [`List::blend_levels`].
    blend_levels: bool,
    sink: Sink<'s, 't>,
    /// Hand the list on before a new draw once it holds this many vertices (see
    /// [`List::flush_above`]).
    flush_vertices: u32,
    drawn: u64,
    draws: u64,
    dropped: u64,
}

impl core::fmt::Debug for List<'_, '_, '_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(crate::index(self.used[0]) <= self.pools.commands.len(), "within the commands");
        f.debug_struct("List").field("viewport", &self.viewport).field("used", &self.used).finish()
    }
}

/// Whether two textures are the same texture: the same texels in memory, the same size.
pub fn same_texture(a: Option<&Texture<'_>>, b: Option<&Texture<'_>>) -> bool {
    let same = match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            core::ptr::eq(a.texels, b.texels)
                && (a.width, a.height) == (b.width, b.height)
                && core::ptr::eq(a.levels, b.levels)
        }
        _ => false,
    };
    assert!(!same || a.is_some() == b.is_some(), "a texture is not none");
    assert!(!same || a.is_none_or(|t| t.width > 0 || t.texels.is_empty()), "a texture's size");
    same
}

impl<'b, 's, 't> List<'b, 's, 't> {
    pub fn new(viewport: Viewport, pools: Pools<'b, 't>, sink: Sink<'s, 't>) -> List<'b, 's, 't> {
        assert!(pools.commands.len() >= crate::index(DRAW_COMMANDS), "room for a draw's commands");
        assert!(pools.commands.len() <= crate::index(u32::MAX), "counted in u32");
        assert!(pools.vertices.len() <= crate::index(u32::MAX), "counted in u32");
        assert!(
            pools.indices.len() <= crate::index(u32::MAX)
                && pools.points.len() <= crate::index(u32::MAX)
        );
        assert!(viewport.top + viewport.rows <= viewport.height, "a band of the frame");
        List {
            viewport,
            pools,
            used: [0; 4],
            state: None,
            transform: None,
            texture: None,
            blend_levels: false,
            sink,
            flush_vertices: u32::MAX,
            drawn: 0,
            draws: 0,
            dropped: 0,
        }
    }

    /// Whether the mipmapped draws that follow blend two levels (`State::mip_linear`), whatever
    /// their own state says: the original's option is the texture manager's, for every texture
    /// at once (`GETextureManager::UpdateMIPFilterMode`).
    pub fn blend_levels(&mut self, on: bool) {
        assert!(crate::index(self.used[0]) <= self.pools.commands.len(), "within the commands");
        self.blend_levels = on;
        assert_eq!(self.blend_levels, on, "kept until it is changed");
    }

    pub fn blends_levels(&self) -> bool {
        self.blend_levels
    }

    /// `state` as this list draws with it: its levels blended when the list blends them.
    fn blended(&self, state: &State) -> State {
        let mip_linear = state.mip && (state.mip_linear || self.blend_levels);
        assert!(!mip_linear || state.mip, "levels blended only where there are levels");
        State { mip_linear, ..*state }
    }

    pub fn viewport(&self) -> Viewport {
        assert!(self.viewport.top + self.viewport.rows <= self.viewport.height, "a band");
        assert!(self.viewport.width <= SIDE_MAX, "a bounded frame");
        self.viewport
    }

    /// Hands the list to the sink before each new draw once it holds `vertices` vertices or
    /// more, rather than only when full. The software backend draws best a little at a time,
    /// while each draw's vertices are still in the processor's cache; a GPU backend wants few,
    /// large lists and leaves this off. The pixels are the same either way.
    pub fn flush_above(&mut self, vertices: u32) {
        assert!(vertices > 0, "a threshold of some vertices");
        self.flush_vertices = vertices;
        assert_eq!(self.flush_vertices, vertices);
    }

    /// Flushes if the list holds its threshold of vertices: before a draw, never inside one.
    fn flush_if_above(&mut self) {
        assert!(self.flush_vertices > 0, "a threshold of some vertices");
        if self.used[1] >= self.flush_vertices {
            self.flush();
        }
        assert!(self.used[1] < self.flush_vertices || self.used == [0; 4], "below the threshold");
    }

    /// What the sink has counted as drawn so far (the software backend: pixels written).
    pub fn drawn(&self) -> u64 {
        assert!(self.draws > 0 || self.drawn == 0 || self.used == [0; 4], "drawn by draws");
        self.drawn
    }

    /// Draws recorded, and draws dropped because they were larger than the pools.
    pub fn draws(&self) -> u64 {
        assert!(crate::index(self.used[0]) <= self.pools.commands.len(), "within the commands");
        self.draws
    }

    pub fn dropped(&self) -> u64 {
        assert!(crate::index(self.used[1]) <= self.pools.vertices.len(), "within the vertices");
        self.dropped
    }

    /// Whether `commands`, `vertices`, `indices` and `points` more fit now.
    fn fits(&self, wanted: [u32; 4]) -> bool {
        let capacity = [
            self.pools.commands.len(),
            self.pools.vertices.len(),
            self.pools.indices.len(),
            self.pools.points.len(),
        ];
        let fits =
            (0..4).all(|k| u64::from(self.used[k]) + u64::from(wanted[k]) <= capacity[k] as u64);
        assert!(crate::index(self.used[0]) <= capacity[0], "within the commands");
        assert!(crate::index(self.used[1]) <= capacity[1], "within the vertices");
        fits
    }

    /// Makes room for `wanted` (as [`List::fits`]), flushing if it must. False if even an
    /// empty list could not hold it: the draw is dropped and counted.
    fn room(&mut self, wanted: [u32; 4]) -> bool {
        assert!(wanted.iter().all(|w| *w < u32::MAX), "a bounded request");
        if self.fits(wanted) {
            return true;
        }
        self.flush();
        let fits = self.fits(wanted);
        if !fits {
            self.dropped += 1;
        }
        assert!(fits || self.used == [0; 4], "dropped only by an empty list");
        fits
    }

    fn push(&mut self, command: Command<'t>) {
        let at = crate::index(self.used[0]);
        assert!(at < self.pools.commands.len(), "room was made");
        self.pools.commands[at] = command;
        self.used[0] += 1;
        assert_eq!(crate::index(self.used[0]), at + 1, "one more command");
        assert!(crate::index(self.used[0]) <= self.pools.commands.len());
    }

    /// Records the state, transform and texture a draw uses, those that changed.
    fn set(&mut self, state: &State, transform: Option<&Transform>, texture: Option<&Texture<'t>>) {
        assert!(self.fits([DRAW_COMMANDS - 1, 0, 0, 0]), "room was made for the settings");
        let state = self.blended(state);
        if self.state != Some(state) {
            self.state = Some(state);
            self.push(Command::State(state));
        }
        if let Some(transform) = transform.filter(|t| self.transform.as_ref() != Some(*t)) {
            self.transform = Some(*transform);
            self.push(Command::Transform(*transform));
        }
        let unchanged = self.texture.as_ref().is_some_and(|t| same_texture(t.as_ref(), texture));
        if !unchanged {
            self.texture = Some(texture.copied());
            self.push(Command::Texture(texture.copied()));
        }
        assert!(self.state.is_some() && self.texture.is_some(), "the draw's settings are set");
        assert!(transform.is_none() || self.transform.is_some(), "the transform is set");
    }

    /// Clears the colour and the depth.
    pub fn clear(&mut self, colour: u32, depth: f32) {
        assert!(colour >> 24 == 0, "targets keep no alpha");
        assert!((0.0..=1.0).contains(&depth), "a depth in the range");
        if self.room([1, 0, 0, 0]) {
            self.push(Command::Clear { colour, depth });
        }
        assert!(self.used[0] >= 1 || self.dropped > 0, "recorded, or counted as dropped");
    }

    /// Records a triangle list, as `raster::draw_triangles` draws it. False if it was dropped.
    pub fn draw_triangles(
        &mut self,
        state: &State,
        transform: &Transform,
        vertices: &[Vertex],
        indices: &[u16],
        texture: Option<&Texture<'t>>,
    ) -> bool {
        let (Ok(vertex_count), Ok(index_count)) =
            (u32::try_from(vertices.len()), u32::try_from(indices.len()))
        else {
            self.dropped += 1;
            return false;
        };
        let Some(span) = self.reserve(vertex_count, (index_count, 1)) else { return false };
        self.vertices_mut(span).copy_from_slice(vertices);
        let drawn = self.draw_reserved(state, transform, span, indices, texture);
        assert!(drawn, "the reservation holds the draw");
        assert_eq!(span.count, vertex_count, "every vertex");
        drawn
    }

    /// Reserves `count` vertices for draws that will use at most `indices` indices in all over
    /// `draws` draws, flushing if it must. Fill them with [`List::vertices_mut`] and draw them
    /// with [`List::draw_reserved`] before recording anything else.
    pub fn reserve(&mut self, count: u32, (indices, draws): (u32, u32)) -> Option<Span> {
        let commands = draws.checked_mul(DRAW_COMMANDS)?;
        assert!(draws > 0 || count == 0, "vertices are reserved for draws");
        self.flush_if_above();
        if !self.room([commands, count, indices, 0]) {
            return None;
        }
        let span = Span { first: self.used[1], count };
        self.used[1] += count;
        assert!(crate::index(self.used[1]) <= self.pools.vertices.len(), "within the pool");
        assert!(span.first + span.count == self.used[1], "the newest vertices");
        Some(span)
    }

    /// The reserved vertices, to fill.
    pub fn vertices_mut(&mut self, span: Span) -> &mut [Vertex] {
        assert!(span.first + span.count <= self.used[1], "reserved vertices");
        assert!(crate::index(self.used[1]) <= self.pools.vertices.len());
        assert!(crate::index(span.count) <= self.pools.vertices.len(), "a span of the pool");
        &mut self.pools.vertices[span.range()]
    }

    /// Draws reserved vertices with `indices` counted from the first of them (none: every
    /// three are a triangle). False if the reservation no longer holds it.
    pub fn draw_reserved(
        &mut self,
        state: &State,
        transform: &Transform,
        span: Span,
        indices: &[u16],
        texture: Option<&Texture<'t>>,
    ) -> bool {
        let count = u32::try_from(indices.len()).unwrap_or(u32::MAX);
        assert!(crate::index(span.count) <= self.pools.vertices.len(), "a span of the pool");
        if span.first + span.count > self.used[1] || !self.fits([DRAW_COMMANDS, 0, count, 0]) {
            self.dropped += 1;
            return false;
        }
        self.set(state, Some(transform), texture);
        let first = self.used[2];
        self.pools.indices[crate::index(first)..crate::index(first + count)]
            .copy_from_slice(indices);
        self.used[2] += count;
        self.push(Command::Triangles { vertices: span, indices: Span { first, count } });
        self.draws += 1;
        assert!(crate::index(self.used[2]) <= self.pools.indices.len(), "within the pool");
        assert!(self.state == Some(self.blended(state)), "drawn with its state");
        true
    }

    /// Records a draw of a retained mesh's indices `indices` (a run of `mesh.indices`), with the
    /// ground's treatment if any. Nothing is copied into the pools. False if it was dropped.
    pub fn draw_mesh(
        &mut self,
        (state, transform, texture): (&State, &Transform, Option<&Texture<'t>>),
        mesh: Mesh<'t>,
        indices: Span,
        ground: Option<Ground<'t>>,
    ) -> bool {
        assert!(
            crate::index(indices.first) + crate::index(indices.count) <= mesh.indices.len(),
            "a run"
        );
        assert!(indices.count % 3 == 0, "whole triangles");
        assert!(ground.is_none_or(|g| g.wave.iter().all(|w| w.is_finite())), "a finite wave");
        assert!(
            ground.is_none_or(|g| g
                .light
                .is_none_or(|l| l.texels.len() as u64 == u64::from(l.width) * u64::from(l.height))),
            "a light map has a texel a grid point"
        );
        assert!(mesh.vertices.len() <= 1 << 16, "a mesh 16-bit indices can reach");
        self.flush_if_above();
        if !self.room([DRAW_COMMANDS, 0, 0, 0]) {
            return false;
        }
        self.set(state, Some(transform), texture);
        self.push(Command::Mesh { mesh, indices, ground, tween: None });
        self.draws += 1;
        assert!(matches!(
            self.pools.commands[crate::index(self.used[0]) - 1],
            Command::Mesh { .. }
        ));
        assert!(self.state == Some(self.blended(state)), "drawn with its state");
        true
    }

    /// Records a draw of a retained mesh's indices `indices` between its frame and `tween`'s
    /// next ([`Tween`]): the two meshes hold the same vertices in two frames. Nothing is copied
    /// into the pools. False if it was dropped.
    pub fn draw_mesh_tweened(
        &mut self,
        (state, transform, texture): (&State, &Transform, Option<&Texture<'t>>),
        mesh: Mesh<'t>,
        indices: Span,
        tween: Tween<'t>,
    ) -> bool {
        assert!(
            crate::index(indices.first) + crate::index(indices.count) <= mesh.indices.len(),
            "a run"
        );
        assert!(indices.count % 3 == 0, "whole triangles");
        assert_eq!(mesh.vertices.len(), tween.next.vertices.len(), "the same vertices, moved");
        assert!((0.0..=1.0).contains(&tween.fraction), "a share of the way");
        self.flush_if_above();
        if !self.room([DRAW_COMMANDS, 0, 0, 0]) {
            return false;
        }
        self.set(state, Some(transform), texture);
        self.push(Command::Mesh { mesh, indices, ground: None, tween: Some(tween) });
        self.draws += 1;
        assert!(self.state == Some(self.blended(state)), "drawn with its state");
        true
    }

    /// Records a 2D line list or point list (`raster::draw_lines`, `raster::draw_points`).
    pub fn draw_points(&mut self, state: &State, points: &[Point2], lines: bool) -> bool {
        let Ok(count) = u32::try_from(points.len()) else { return false };
        self.flush_if_above();
        if !self.room([DRAW_COMMANDS, 0, 0, count]) {
            return false;
        }
        self.set(state, None, None);
        let span = Span { first: self.used[3], count };
        self.pools.points[span.range()].copy_from_slice(points);
        self.used[3] += count;
        self.push(if lines { Command::Lines(span) } else { Command::Points(span) });
        self.draws += 1;
        assert!(crate::index(self.used[3]) <= self.pools.points.len(), "within the pool");
        assert!(!lines || count % 2 == 0, "lines come in pairs of points");
        true
    }

    /// What the list holds now.
    pub fn recorded(&self) -> Recorded<'_, 't> {
        let [commands, vertices, indices, points] = self.used.map(crate::index);
        let recorded = Recorded {
            viewport: self.viewport,
            commands: &self.pools.commands[..commands],
            vertices: &self.pools.vertices[..vertices],
            indices: &self.pools.indices[..indices],
            points: &self.pools.points[..points],
        };
        assert!(recorded.commands.len() <= self.pools.commands.len());
        assert!(recorded.vertices.len() <= self.pools.vertices.len(), "within the vertices");
        recorded
    }

    /// Hands what the list holds to the sink and empties it.
    pub fn flush(&mut self) {
        if self.used == [0; 4] {
            return;
        }
        let [commands, vertices, indices, points] = self.used.map(crate::index);
        let recorded = Recorded {
            viewport: self.viewport,
            commands: &self.pools.commands[..commands],
            vertices: &self.pools.vertices[..vertices],
            indices: &self.pools.indices[..indices],
            points: &self.pools.points[..points],
        };
        self.drawn += (self.sink)(&recorded);
        (self.used, self.state, self.transform, self.texture) = ([0; 4], None, None, None);
        assert!(self.used == [0; 4], "empty");
        assert!(self.state.is_none() && self.texture.is_none(), "the next list starts afresh");
    }

    /// Flushes and returns what the sink counted in all.
    pub fn finish(mut self) -> u64 {
        self.flush();
        assert_eq!(self.used, [0; 4], "nothing left behind");
        assert!(self.state.is_none(), "the last list handed on");
        self.drawn
    }
}

/// The transform a list starts with.
pub const START_TRANSFORM: Transform = Transform { world_view: IDENTITY, projection: IDENTITY };

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Command, List, Pools, Recorded, Viewport};
    use crate::raster::{State, Texture, Transform, Vertex};
    use std::vec;
    use std::vec::Vec;

    /// State, transform and texture are recorded only when they change; a list too small for
    /// the next draw hands what it holds to the sink and starts again from nothing, so the
    /// next list sets its state afresh; a draw larger than the pools is dropped and counted,
    /// after the list before it is handed on.
    #[test]
    fn lists_filter_state_and_flush_when_full() {
        let texels = [0xffff_ffffu32];
        let texture = Texture { width: 1, height: 1, texels: &texels, levels: &[] };
        let transform = super::START_TRANSFORM;
        let triangle = [Vertex::default(); 3];
        let mut flushed: Vec<Vec<&'static str>> = Vec::new();
        let mut sink = |recorded: &Recorded<'_, '_>| {
            let names = recorded.commands.iter().map(|c| match c {
                Command::Clear { .. } => "clear",
                Command::State(_) => "state",
                Command::Transform(_) => "transform",
                Command::Texture(_) => "texture",
                Command::Triangles { .. } | Command::Mesh { .. } => "triangles",
                Command::Lines(_) | Command::Points(_) => "points",
            });
            flushed.push(names.collect());
            recorded.vertices.len() as u64
        };
        let (mut commands, mut vertices) =
            (vec![Command::Clear { colour: 0, depth: 1.0 }; 8], vec![Vertex::default(); 7]);
        let (mut indices, mut points) = (vec![0u16; 8], vec![]);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut points,
        };
        let mut list = List::new(Viewport::whole(4, 4), pools, &mut sink);
        let state = State::USUAL;
        assert!(list.draw_triangles(&state, &transform, &triangle, &[], Some(&texture)));
        assert!(list.draw_triangles(&state, &transform, &triangle, &[], Some(&texture)));
        assert!(list.draw_triangles(&state, &transform, &triangle, &[0, 1, 2], None));
        assert!(!list.draw_triangles(&state, &transform, &[Vertex::default(); 9], &[], None));
        assert_eq!((list.draws(), list.dropped()), (3, 1));
        let other = Transform { projection: crate::math::SWAP, ..transform };
        assert!(list.draw_triangles(&state, &other, &triangle, &[], None));
        assert_eq!(list.finish(), 12, "every vertex reached the sink");
        assert_eq!(flushed[0], ["state", "transform", "texture", "triangles", "triangles"]);
        assert_eq!(flushed[1], ["state", "transform", "texture", "triangles"]);
        assert_eq!(flushed[2], ["state", "transform", "texture", "triangles"], "afresh");
        assert_eq!(flushed.len(), 3);
    }
}
