//! The GPU device: the command list (`render::command`) carried out on a GPU, the same for every
//! GPU interface ([`Api`]: OpenGL, set up by `crate::opengl`, and Metal, by `crate::metal`),
//! with each draw's state lowered by `render::gpu`. The interfaces are bound by the platform
//! layer with calls of the same names and shapes (`platform::Gl`, `platform::Metal`), so most
//! calls go to either through one `match` (`on!`); the few that differ (textures, meshes, the
//! shader constants) are [`Api`]'s own. Everything else is here once: textures uploaded on first
//! use and kept by where their texels live (the game's textures are loaded once and never
//! move), a list's own vertices uploaded with it, retained meshes (`render::command::Mesh`: the
//! terrain's and water's blocks, the units' model frames) uploaded once and kept by id until
//! their version changes, and a ground mesh's light map (`render::command::Ground`) uploaded
//! when its version moves.
//!
//! Over the scene go the interface, recorded as quads (`crate::quads`) and drawn by
//! `Device::draw_interface` in runs that share a texture and a state, with only new pictures,
//! new glyphs and changed snapshots uploaded; then the pointer (`Device::pointer`), a command
//! list of one quad. The frame is then shown on the window from the GPU (`Device::present`),
//! with nothing read back.

use platform::{
    GL_VERTEX_WORDS, Gl, GlBlend, GlCull, GlMesh, GlPipeline, GlPrimitive, GlProgram, GlSampler,
    GlTexture, GlWrap,
};
#[cfg(target_os = "macos")]
use platform::{Metal, MetalMesh, MetalTexture};
use render::command::{
    Command, Ground, List, Mesh, Pools, Recorded, START_TRANSFORM, Tween, Viewport,
};
use render::gpu::{self, Blending, Culling, FRAGMENT_VECTORS, VERTEX_VECTORS};
use render::raster::{Address, Blend, Cull, Depth, Filter, Source, State, Texture, Transform};
use render::raster::{Vertex, line_points};
use std::collections::BTreeMap;

/// A GPU interface, with the shaders that stand in for Direct3D 7's fixed-function pipeline
/// compiled.
pub enum Api {
    /// An OpenGL context and its programs: the plain one, and on OpenGL 3.2 the triangles' one
    /// that draws the rasterizer's pixels and the interface quads' one that picks texels by
    /// software's mapping (`crate::opengl`), with which is in use. Its driver keeps frames in
    /// flight apart, so replacing a texture's rows is cheap; Metal waits for the GPU first, so
    /// there textures that change every frame (the light map, snapshots) are made afresh instead.
    OpenGl { gl: Box<Gl>, plain: GlShader, more: Option<Box<GlMore>>, using: GlUse },
    /// A Metal device.
    #[cfg(target_os = "macos")]
    Metal(Box<Metal>),
}

/// An OpenGL program and the locations of its vertex and fragment constants (`u_vertex`,
/// `u_fragment`).
#[derive(Debug)]
pub struct GlShader {
    pub program: GlProgram,
    pub locations: (i32, i32),
}

/// OpenGL 3.2's programs beyond the plain one: the triangles' and the interface quads'.
#[derive(Debug)]
pub struct GlMore {
    pub corners: GlShader,
    pub quads: GlShader,
}

/// Which of OpenGL's programs is in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlUse {
    Plain,
    Corners,
    Quads,
}

/// A texture on either interface.
#[derive(Debug)]
pub enum GpuTexture {
    OpenGl(GlTexture),
    #[cfg(target_os = "macos")]
    Metal(MetalTexture),
}

/// A retained mesh on either interface.
#[derive(Debug)]
pub enum GpuMesh {
    OpenGl(GlMesh),
    #[cfg(target_os = "macos")]
    Metal(MetalMesh),
}

/// `$call` on the interface `$api` holds, its context or device named `$gpu`: for the calls
/// both bind with the same name and shape.
macro_rules! on {
    ($api:expr, $gpu:ident => $call:expr) => {
        match $api {
            Api::OpenGl { gl: $gpu, .. } => $call,
            #[cfg(target_os = "macos")]
            Api::Metal($gpu) => $call,
        }
    };
}

impl GpuTexture {
    /// How many mip levels it has.
    fn levels(&self) -> u32 {
        let levels = match self {
            GpuTexture::OpenGl(texture) => texture.levels(),
            #[cfg(target_os = "macos")]
            GpuTexture::Metal(texture) => texture.levels(),
        };
        assert!(levels >= 1, "at least the full size");
        assert!(levels <= 16, "a mip chain of a bounded texture");
        assert!(
            levels <= 15 || matches!(self, GpuTexture::OpenGl(_)),
            "Metal's chains are shorter"
        );
        levels
    }
}

impl GpuMesh {
    /// How many indices it holds.
    fn index_count(&self) -> u32 {
        let count = match self {
            GpuMesh::OpenGl(mesh) => mesh.index_count(),
            #[cfg(target_os = "macos")]
            GpuMesh::Metal(mesh) => mesh.index_count(),
        };
        assert!(count <= 1 << 26, "a bounded mesh");
        assert!(count % 3 == 0, "whole triangles");
        count
    }
}

/// A texture of one interface given to the other: a bug in the device, which makes each
/// texture with the interface it draws with.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "one interface without Metal"))]
const OTHER_INTERFACE: &str = "a texture or mesh of this interface";

impl Api {
    /// The interface's name, for messages.
    fn name(&self) -> &'static str {
        let name = match self {
            Api::OpenGl { .. } => "OpenGL",
            #[cfg(target_os = "macos")]
            Api::Metal(_) => "Metal",
        };
        assert!(!name.is_empty(), "a name");
        assert!(name.is_ascii(), "a plain name");
        name
    }

    /// Whether the interface's quads carry software's mapping to the shaders
    /// (`view::interface::Mapping`): Metal's vertex function reads it, OpenGL 3.2's quads'
    /// program does; OpenGL 2.1 interpolates the corners' texture coordinates.
    fn maps_quads(&self) -> bool {
        let maps = match self {
            Api::OpenGl { more, .. } => more.is_some(),
            #[cfg(target_os = "macos")]
            Api::Metal(_) => true,
        };
        assert!(maps || matches!(self, Api::OpenGl { .. }), "Metal maps them");
        assert!(!self.name().is_empty(), "an interface");
        maps
    }

    /// The driver as it describes itself (OpenGL's with its profile).
    fn describe(&self) -> String {
        let described = match self {
            Api::OpenGl { gl, .. } => format!("{:?}, {}", gl.profile(), gl.describe()),
            #[cfg(target_os = "macos")]
            Api::Metal(metal) => metal.describe(),
        };
        assert!(described.starts_with(self.name()) || matches!(self, Api::OpenGl { .. }), "named");
        assert!(!described.is_empty(), "a driver describes itself");
        assert!(described.len() < 1 << 16, "a line, not a flood");
        described
    }

    /// Starts a frame (OpenGL's program in use).
    fn begin(&mut self) {
        match self {
            Api::OpenGl { gl, plain, using, .. } => {
                assert!(plain.locations.0 >= 0 && plain.locations.1 >= 0, "its constants");
                gl.begin();
                gl.use_program(&plain.program);
                gl.depth_clamp(false);
                *using = GlUse::Plain;
            }
            #[cfg(target_os = "macos")]
            Api::Metal(metal) => metal.begin(),
        }
        assert!(on!(&*self, gpu => gpu.size()).0 > 0, "a frame with pixels");
    }

    /// Uploads a texture's levels, from the full size down.
    fn texture(&mut self, levels: &[(u32, u32, &[u32])]) -> Result<GpuTexture, platform::Error> {
        assert!(!levels.is_empty(), "a texture has its full size");
        assert!(levels.len() <= 16, "a bounded mip chain");
        let made = match self {
            Api::OpenGl { gl, .. } => gl.texture(levels).map(GpuTexture::OpenGl),
            #[cfg(target_os = "macos")]
            Api::Metal(metal) => metal.texture(levels).map(GpuTexture::Metal),
        };
        let every = made.as_ref().is_ok_and(|t| t.levels() as usize == levels.len());
        assert!(made.is_err() || every, "every level uploaded");
        made
    }

    /// Replaces rows `top..top + rows` of a `size` texture's full-size level with `texels`.
    fn replace_rows(
        &mut self,
        texture: &GpuTexture,
        size: (u32, u32),
        (top, rows): (u32, u32),
        texels: &[u32],
    ) -> Result<(), platform::Error> {
        assert!(top + rows <= size.1, "rows of the texture");
        assert_eq!(texels.len() as u64, u64::from(size.0) * u64::from(rows), "the rows' texels");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(texture, GpuTexture::OpenGl(_)),
            "a texture of this interface"
        );
        match (self, texture) {
            (Api::OpenGl { gl, .. }, GpuTexture::OpenGl(t)) => {
                gl.replace_rows(t, size, (top, rows), texels)
            }
            #[cfg(target_os = "macos")]
            (Api::Metal(metal), GpuTexture::Metal(t)) => metal.replace_rows(t, (top, rows), texels),
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }

    /// Frees a texture (Metal's lives on while a frame in flight samples it).
    fn delete_texture(&mut self, texture: GpuTexture) {
        assert!(texture.levels() >= 1, "a texture made");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(texture, GpuTexture::OpenGl(_)),
            "a texture of this interface"
        );
        match (self, texture) {
            (Api::OpenGl { gl, .. }, GpuTexture::OpenGl(t)) => gl.delete_texture(t),
            #[cfg(target_os = "macos")]
            (Api::Metal(_), GpuTexture::Metal(t)) => drop(t),
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }

    /// Uploads a retained mesh: vertices of [`GL_VERTEX_WORDS`] words, and indices.
    fn mesh(&mut self, words: &[u32], indices: &[u16]) -> Result<GpuMesh, platform::Error> {
        assert_eq!(words.len() % GL_VERTEX_WORDS, 0, "whole vertices");
        assert!(indices.len() <= u32::MAX as usize, "indices counted in u32");
        let made = match self {
            Api::OpenGl { gl, .. } => gl.mesh(words, indices).map(GpuMesh::OpenGl),
            #[cfg(target_os = "macos")]
            Api::Metal(metal) => metal.mesh(words, indices).map(GpuMesh::Metal),
        };
        let every = made.as_ref().is_ok_and(|m| m.index_count() as usize == indices.len());
        assert!(made.is_err() || every, "every index kept");
        made
    }

    /// Frees a retained mesh.
    fn delete_mesh(&mut self, mesh: GpuMesh) {
        assert!(mesh.index_count() <= 1 << 26, "a mesh made");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(mesh, GpuMesh::OpenGl(_)),
            "a mesh of this interface"
        );
        match (self, mesh) {
            (Api::OpenGl { gl, .. }, GpuMesh::OpenGl(m)) => gl.delete_mesh(m),
            #[cfg(target_os = "macos")]
            (Api::Metal(_), GpuMesh::Metal(m)) => drop(m),
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }

    /// Draws a retained mesh's indices `first..first + count`.
    /// Draws a retained mesh's indices `first..first + count`, between its frame and `next`'s
    /// when tweened (`render::command::Tween`).
    fn draw_mesh(
        &mut self,
        (mesh, next): (&GpuMesh, Option<&GpuMesh>),
        (first, count): (u32, u32),
    ) -> Result<(), platform::Error> {
        assert!(count % 3 == 0, "whole triangles");
        assert!(first + count <= mesh.index_count(), "inside the mesh");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(mesh, GpuMesh::OpenGl(_)),
            "a mesh of this interface"
        );
        match (self, mesh, next) {
            (Api::OpenGl { gl, .. }, GpuMesh::OpenGl(m), None) => {
                gl.draw_mesh(m, None, (first, count))
            }
            (Api::OpenGl { gl, .. }, GpuMesh::OpenGl(m), Some(GpuMesh::OpenGl(n))) => {
                gl.draw_mesh(m, Some(n), (first, count))
            }
            #[cfg(target_os = "macos")]
            (Api::Metal(metal), GpuMesh::Metal(m), None) => {
                metal.draw_mesh(m, None, (first, count))
            }
            #[cfg(target_os = "macos")]
            (Api::Metal(metal), GpuMesh::Metal(m), Some(GpuMesh::Metal(n))) => {
                metal.draw_mesh(m, Some(n), (first, count))
            }
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }

    /// Sets the pipeline settings and the shader constants for the draws that follow.
    fn prepare(
        &mut self,
        pipeline: &GlPipeline,
        vertex: &[[f32; 4]; VERTEX_VECTORS],
        fragment: &[[f32; 4]; FRAGMENT_VECTORS],
    ) {
        assert!(pipeline.depth_range.0 <= pipeline.depth_range.1, "a depth range upward");
        assert!(!pipeline.depth_write || pipeline.depth_test, "writes only when testing");
        assert!(vertex.iter().flatten().all(|v| !v.is_nan()), "constants that are numbers");
        assert!(fragment.iter().flatten().all(|v| !v.is_nan()), "constants that are numbers");
        match self {
            Api::OpenGl { gl, plain, more, using } => {
                // Triangles in the world go through the program that draws the rasterizer's
                // pixels and the interface's quads through the one that maps them as software
                // does, where there are those; 2D points and lines through the plain one.
                let (screen, quads) = (vertex[gpu::PIXEL][2] > 0.5, vertex[gpu::PIXEL][3] > 0.5);
                let wanted = match (more.as_deref(), screen, quads) {
                    (Some(_), false, _) => GlUse::Corners,
                    (Some(_), true, true) => GlUse::Quads,
                    _ => GlUse::Plain,
                };
                let shader = match (more.as_deref(), wanted) {
                    (Some(more), GlUse::Corners) => &more.corners,
                    (Some(more), GlUse::Quads) => &more.quads,
                    _ => &*plain,
                };
                if wanted != *using {
                    gl.use_program(&shader.program);
                    gl.depth_clamp(wanted == GlUse::Corners);
                    *using = wanted;
                }
                let locations = shader.locations;
                gl.pipeline(pipeline);
                gl.uniform_vectors(locations.0, vertex);
                gl.uniform_vectors(locations.1, fragment);
            }
            #[cfg(target_os = "macos")]
            Api::Metal(metal) => {
                metal.pipeline(pipeline);
                metal.constants(vertex, fragment);
            }
        }
    }

    /// Binds `texture` for the fragment stage, sampled by `sampler`.
    fn bind_texture(&mut self, texture: &mut GpuTexture, sampler: GlSampler) {
        assert!(texture.levels() >= 1, "a texture made");
        assert!(!sampler.mipmaps || texture.levels() >= 1, "mipmaps of a texture");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(texture, GpuTexture::OpenGl(_)),
            "a texture of this interface"
        );
        match (self, texture) {
            (Api::OpenGl { gl, .. }, GpuTexture::OpenGl(t)) => gl.bind_texture(Some(t), sampler),
            #[cfg(target_os = "macos")]
            (Api::Metal(metal), GpuTexture::Metal(t)) => metal.bind_texture(Some(t), sampler),
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }

    /// Binds `texture` as the map the vertex stage reads (the fog of war's light).
    fn bind_map(&mut self, texture: &GpuTexture) {
        assert_eq!(texture.levels(), 1, "a map has one level");
        assert_eq!(
            matches!(self, Api::OpenGl { .. }),
            matches!(texture, GpuTexture::OpenGl(_)),
            "a texture of this interface"
        );
        match (self, texture) {
            (Api::OpenGl { gl, .. }, GpuTexture::OpenGl(t)) => gl.bind_map(t),
            #[cfg(target_os = "macos")]
            (Api::Metal(metal), GpuTexture::Metal(t)) => metal.bind_map(t),
            #[cfg(target_os = "macos")]
            _ => unreachable!("{OTHER_INTERFACE}"),
        }
    }
}

/// What the pipeline was last prepared for within a list: its own vertices' triangles, its 2D
/// points, or retained meshes with a ground's wave bits, light version and light (or none),
/// and a tween's fraction bits (or none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prepared {
    List,
    Points,
    Mesh(Option<([u32; 3], u32, bool)>, Option<u32>),
}

/// A texture's identity: where its texels live, how many, and its size.
type Key = (usize, usize, u32, u32);

/// A GPU device, drawing into its interface's own frame.
pub struct Device {
    api: Api,
    /// Every texture uploaded, by [`Key`]; `None` where the upload failed (drawn untextured).
    textures: BTreeMap<Key, Option<GpuTexture>>,
    /// A white texel, bound when a draw has no texture (the shader does not sample it, but a
    /// sampler with nothing bound troubles some drivers).
    white: GpuTexture,
    /// Every retained mesh uploaded (`render::command::Mesh`), by id, with the version uploaded.
    meshes: BTreeMap<u32, (u32, GpuMesh)>,
    /// The ground's light map (`render::command::Ground`): which texels and version it holds.
    light: Option<(Key, u32, GpuTexture)>,
    words: Vec<u32>,
    /// Each line list of the list being drawn as the points uploaded for it: where its own
    /// points begin, and the place and count of its pixels' points.
    lines: Vec<(u32, u32, u32)>,
    /// The interface's glyph atlas pages (`crate::quads::Page`) and snapshot images, as
    /// uploaded: an image with its size.
    glyph_pages: Vec<GpuTexture>,
    images: BTreeMap<u64, (u32, u32, GpuTexture)>,
    /// Indices for runs of interface quads, two triangles each, counted from a run's first.
    quad_indices: Vec<u16>,
}

impl core::fmt::Debug for Device {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(self.glyph_pages.len() <= crate::quads::PAGES_MAX as usize, "a bounded atlas");
        assert!(self.words.len() % GL_VERTEX_WORDS == 0, "whole vertices");
        f.debug_struct("Device")
            .field("api", &self.api.name())
            .field("textures", &self.textures.len())
            .finish()
    }
}

impl Device {
    /// A device over `api`, whose shaders are compiled: the white texel made and bound as the
    /// map, so that the vertex stage's sampler never reads an empty unit.
    pub fn with(mut api: Api) -> Result<Device, String> {
        let white = api
            .texture(&[(1, 1, &[0xffff_ffff])])
            .map_err(|e| format!("{} texture: {e:?}", api.name()))?;
        api.bind_map(&white);
        let device = Device {
            api,
            textures: BTreeMap::new(),
            white,
            words: Vec::new(),
            lines: Vec::new(),
            meshes: BTreeMap::new(),
            light: None,
            glyph_pages: Vec::new(),
            images: BTreeMap::new(),
            quad_indices: quad_indices(),
        };
        assert_eq!(device.white.levels(), 1, "one white texel");
        assert!(device.textures.is_empty(), "no texture uploaded before its first draw");
        assert!(device.meshes.is_empty() && device.light.is_none(), "nothing retained yet");
        Ok(device)
    }
}

impl Device {
    /// Draws `width × height` frames from now on: the backend's frame made again at that size.
    pub fn resize(&mut self, (width, height): (u32, u32)) -> Result<(), String> {
        on!(&mut self.api, gpu => gpu.resize(width, height))
            .map_err(|e| format!("{} resize: {e:?}", self.api.name()))?;
        assert_eq!(self.size(), (width, height), "the size asked for");
        assert!(width > 0 && height > 0, "a frame with pixels");
        assert!(width <= render::raster::SIDE_MAX && height <= render::raster::SIDE_MAX);
        Ok(())
    }

    /// The frame's width and height.
    pub fn size(&self) -> (u32, u32) {
        let size = on!(&self.api, gpu => gpu.size());
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        assert!(size.0 <= render::raster::SIDE_MAX && size.1 <= render::raster::SIDE_MAX);
        size
    }

    /// The driver, as it describes itself.
    pub fn describe(&self) -> String {
        let described = self.api.describe();
        assert!(!described.is_empty(), "a driver describes itself");
        assert!(
            described.starts_with("Metal")
                || described.contains("Core32")
                || described.contains("Legacy21"),
            "says which interface it is"
        );
        assert!(described.len() < 1 << 16, "a line, not a flood");
        described
    }

    /// Starts a frame.
    pub fn begin(&mut self) {
        self.api.begin();
        assert_eq!(self.white.levels(), 1, "the white texel kept");
        assert!(self.size().0 > 0, "a frame with pixels");
        assert!(self.words.len() % GL_VERTEX_WORDS == 0, "whole vertices");
        assert!(!self.quad_indices.is_empty(), "the interface's indices kept");
    }

    /// Starts a frame with no scene, cleared to `colour`: a command list of one clear, as the
    /// software menu's frame is filled before its forms draw over it.
    pub fn begin_cleared(&mut self, colour: u32) {
        assert!(colour >> 24 == 0, "targets keep no alpha");
        self.begin();
        let (width, height) = self.size();
        let mut commands = [Command::Clear { colour, depth: 1.0 }; 4];
        let pools =
            Pools { commands: &mut commands, vertices: &mut [], indices: &mut [], points: &mut [] };
        let mut sink = |recorded: &Recorded<'_, '_>| self.execute(recorded);
        let mut list = List::new(Viewport::whole(width, height), pools, &mut sink);
        list.clear(colour, 1.0);
        assert_eq!(list.finish(), 0, "a clear draws no triangles");
        assert!(self.size().0 > 0, "a frame with pixels");
    }

    /// Draws `pointer`'s texture with its top-left corner at the given pixel, over everything:
    /// a command list recorded by [`record_pointer`]. Returns the triangles drawn.
    pub fn pointer(&mut self, pointer: Option<(&Texture<'_>, (i32, i32))>) -> u64 {
        let (width, height) = self.size();
        let Some(pointer) = pointer else { return 0 };
        // One draw: the pools are on the stack, so that a frame allocates nothing.
        let mut commands = [Command::Clear { colour: 0, depth: 1.0 }; 8];
        let (mut vertices, mut indices) = ([Vertex::default(); 8], [0u16; 12]);
        let pools = Pools {
            commands: &mut commands,
            vertices: &mut vertices,
            indices: &mut indices,
            points: &mut [],
        };
        let mut sink = |recorded: &Recorded<'_, '_>| self.execute(recorded);
        let mut list = List::new(Viewport::whole(width, height), pools, &mut sink);
        let drawn = record_pointer(&mut list, pointer);
        let triangles = list.finish();
        assert!(drawn == 1, "the pointer's quad");
        assert!(pointer.0.width > 0 && pointer.0.height > 0, "a pointer with texels");
        assert!(triangles <= 2, "one quad");
        triangles
    }

    /// Draws the interface recorded in `batch` over the frame: first uploading what it holds
    /// that the GPU does not (pictures seen for the first time, new glyphs' rows of the atlas,
    /// changed snapshots), then its quads in order, a draw for each run of quads that sample
    /// the same texture with the same state. Returns the triangles drawn.
    pub fn draw_interface(&mut self, batch: &mut crate::quads::Batch) -> u64 {
        assert_eq!(batch.size(), self.size(), "recorded for this frame");
        self.upload_interface(batch);
        let (width, height) = self.size();
        let maps = self.api.maps_quads();
        self.words.clear();
        self.words.reserve(batch.quads.len() * 4 * GL_VERTEX_WORDS);
        for quad in &batch.quads {
            let size = texture_size(batch, quad.source);
            push_quad(&mut self.words, (quad, maps), size, (width, height));
        }
        if batch.quads.is_empty() {
            return 0;
        }
        let runs = interface_runs(&batch.quads);
        assert!(runs.len() <= batch.quads.len(), "a run holds a quad at least");
        let longest = runs.iter().map(|r| r.1).max().unwrap_or(0);
        let indices = std::mem::take(&mut self.quad_indices);
        on!(&mut self.api, gpu => gpu.upload(&self.words, &indices[..longest as usize * 6]));
        let mut triangles = 0u64;
        for &(first, count) in &runs {
            let quad = batch.quads[first as usize];
            self.prepare_interface(&interface_state(quad.source, quad.mode), quad.source);
            let drawn = on!(&mut self.api, gpu => gpu.draw(
                GlPrimitive::Triangles,
                (first * 4, count * 4),
                Some((0, count * 6)),
            ));
            triangles += u64::from(count * 2) * u64::from(drawn.is_ok());
        }
        self.quad_indices = indices;
        assert!(triangles <= 2 * batch.quads.len() as u64, "two triangles a quad");
        assert!(longest <= RUN_QUADS, "runs the indices reach");
        assert_eq!(self.words.len(), batch.quads.len() * 4 * GL_VERTEX_WORDS, "four corners each");
        assert!(!self.quad_indices.is_empty(), "the indices kept");
        triangles
    }

    /// Shows the frame on the window, or, with none, waits for it to finish.
    pub fn present(&mut self) -> Result<(), String> {
        let presented = on!(&mut self.api, gpu => gpu.present())
            .map_err(|e| format!("{} present: {e:?}", self.api.name()));
        assert!(self.size().0 > 0, "a frame with pixels");
        assert_eq!(self.white.levels(), 1, "the white texel kept");
        assert!(!self.quad_indices.is_empty(), "the interface's indices kept");
        presented
    }

    /// The GPU's own time for the last frame presented, in nanoseconds, where the backend can
    /// time it (OpenGL's timer queries), timing from the next frame on; none elsewhere or
    /// before a timed frame. It waits for the frame to finish.
    pub fn gpu_nanoseconds(&mut self) -> Option<u64> {
        let gl = match &mut self.api {
            Api::OpenGl { gl, .. } => gl,
            #[cfg(target_os = "macos")]
            Api::Metal(_) => return None,
        };
        let timed = gl.time_gpu(true);
        let nanoseconds = gl.gpu_nanoseconds();
        assert!(timed || nanoseconds.is_none(), "timed only where it can be");
        assert!(nanoseconds.is_none_or(|n| n < 1 << 62), "a frame's time");
        nanoseconds
    }

    /// Waits until everything drawn so far is finished.
    pub fn wait(&mut self) {
        on!(&mut self.api, gpu => gpu.finish());
        assert!(self.size().0 > 0, "a frame with pixels");
        assert_eq!(self.white.levels(), 1, "the white texel kept");
        assert!(!self.quad_indices.is_empty(), "the interface's indices kept");
    }

    /// Reads the finished frame into `pixels`.
    pub fn read(&mut self, pixels: &mut [u32]) -> Result<(), String> {
        let (width, height) = self.size();
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "the frame's size");
        assert!(!pixels.is_empty(), "a frame with pixels");
        let read = on!(&mut self.api, gpu => gpu.read(pixels))
            .map_err(|e| format!("{} read: {e:?}", self.api.name()));
        assert!(read.is_err() || pixels.iter().all(|p| p >> 24 == 0), "frame pixels");
        read
    }

    /// Executes one list. Returns the triangles drawn.
    pub fn execute(&mut self, recorded: &Recorded<'_, '_>) -> u64 {
        let viewport = recorded.viewport;
        assert!(viewport.is_whole(), "the GPU draws whole frames");
        assert!(recorded.indices.len() <= u32::MAX as usize, "indices counted in u32");
        assert_eq!((viewport.width, viewport.height), self.size(), "its frame");
        let point_base = self.upload_list(recorded);
        assert_eq!(point_base as usize, recorded.vertices.len(), "after the vertices");
        let (mut state, mut transform, mut texture) = (State::USUAL, START_TRANSFORM, None);
        let mut prepared: Option<Prepared> = None;
        let (mut triangles, mut retained) = (0u64, 0u64);
        for command in recorded.commands {
            match *command {
                Command::Clear { colour, depth } => {
                    on!(&mut self.api, gpu => gpu.clear(colour, depth))
                }
                Command::State(set) => (state, prepared) = (set, None),
                Command::Transform(set) => (transform, prepared) = (set, None),
                Command::Texture(set) => (texture, prepared) = (set, None),
                Command::Triangles { vertices, indices } if vertices.count > 0 => {
                    if prepared != Some(Prepared::List) {
                        self.prepare(&state, &transform, texture.as_ref(), (viewport, false));
                        prepared = Some(Prepared::List);
                    }
                    let by = (indices.count > 0).then_some((indices.first, indices.count));
                    let primitive = GlPrimitive::Triangles;
                    let run = (vertices.first, vertices.count);
                    let drawn = on!(&mut self.api, gpu => gpu.draw(primitive, run, by));
                    let count = if indices.count > 0 { indices.count } else { vertices.count };
                    triangles += u64::from(count / 3) * u64::from(drawn.is_ok());
                }
                Command::Triangles { .. } => {}
                Command::Mesh { mesh, indices, ground, tween } if indices.count > 0 => {
                    // Meshes drawn one after another with the same state and ground share one
                    // preparation: the terrain's passes run across many blocks.
                    let treated = ground
                        .map(|g| (g.wave.map(f32::to_bits), g.light_version, g.light.is_some()));
                    let wanted = Prepared::Mesh(treated, tween.map(|t| t.fraction.to_bits()));
                    let fresh = prepared != Some(wanted);
                    assert!(mesh.vertices.len() <= 1 << 16, "a mesh 16-bit indices reach");
                    let drawn = self.draw_mesh(
                        (&mesh, indices, ground.as_ref(), tween.as_ref()),
                        (&state, &transform, texture.as_ref()),
                        fresh,
                    );
                    prepared = Some(wanted);
                    retained += u64::from(indices.count / 3) * u64::from(drawn);
                }
                Command::Mesh { .. } => {}
                Command::Lines(points) | Command::Points(points) if points.count > 0 => {
                    if prepared != Some(Prepared::Points) {
                        // The rasterizer's 2D points take their colours as given: unlit.
                        let unlit = State { lighting: None, ..state };
                        self.prepare(&unlit, &START_TRANSFORM, None, (viewport, true));
                        prepared = Some(Prepared::Points);
                    }
                    let run = if matches!(command, Command::Lines(_)) {
                        let found = self.lines.iter().find(|(first, ..)| *first == points.first);
                        found.map_or((0, 0), |(_, start, count)| (*start, *count))
                    } else {
                        (point_base + points.first, points.count)
                    };
                    if run.1 > 0 {
                        let _ = on!(&mut self.api, gpu => gpu.draw(GlPrimitive::Points, run, None));
                    }
                }
                Command::Lines(_) | Command::Points(_) => {}
            }
        }
        assert!(self.words.len() % GL_VERTEX_WORDS == 0, "whole vertices");
        assert!(triangles <= (recorded.indices.len() + recorded.vertices.len()) as u64, "bounded");
        triangles += retained;
        triangles
    }
}

impl Device {
    /// Uploads what `batch` holds that the GPU does not.
    fn upload_interface(&mut self, batch: &mut crate::quads::Batch) {
        for (key, held) in batch.pictures.iter_mut().filter(|(_, h)| !h.uploaded) {
            if !self.textures.contains_key(key) {
                let made = self.api.texture(&[(held.width, held.height, &held.texels)]);
                self.textures.insert(*key, made.ok());
            }
            held.uploaded = true;
            if !batch.keep {
                held.texels = Vec::new();
            }
        }
        for (number, page) in batch.pages.iter_mut().enumerate() {
            let Some((top, end)) = page.dirty.take() else { continue };
            let side = crate::quads::PAGE;
            if number >= self.glyph_pages.len() {
                match self.api.texture(&[(side, side, &page.texels)]) {
                    Ok(made) => self.glyph_pages.push(made),
                    Err(error) => eprintln!("{} glyphs: {error:?}", self.api.name()),
                }
                continue;
            }
            let rows = &page.texels[(top * side) as usize..(end * side) as usize];
            let texture = &self.glyph_pages[number];
            if let Err(error) = self.api.replace_rows(texture, (side, side), (top, end - top), rows)
            {
                eprintln!("{} glyphs: {error:?}", self.api.name());
            }
        }
        assert!(self.glyph_pages.len() <= batch.pages.len(), "a page uploaded for a page recorded");
        for (id, image) in batch.images.iter_mut().filter(|(_, i)| i.fresh) {
            image.fresh = false;
            let size = (image.width, image.height);
            if let Some((w, h, texture)) = self.images.get(id)
                && (*w, *h) == size
                && matches!(self.api, Api::OpenGl { .. })
                && self.api.replace_rows(texture, size, (0, size.1), &image.texels).is_ok()
            {
                continue;
            }
            if let Some((_, _, old)) = self.images.remove(id) {
                self.api.delete_texture(old);
            }
            if let Ok(made) = self.api.texture(&[(size.0, size.1, &image.texels)]) {
                self.images.insert(*id, (size.0, size.1, made));
            }
        }
        assert!(batch.pictures.values().all(|h| h.uploaded), "every picture taken");
        assert!(batch.images.values().all(|i| !i.fresh), "every image taken");
        assert!(batch.pages.iter().all(|p| p.dirty.is_none()), "every glyph taken");
        assert!(self.glyph_pages.len() <= crate::quads::PAGES_MAX as usize, "a bounded atlas");
    }

    /// Sets the pipeline, the constants and the texture for a run of interface quads.
    fn prepare_interface(&mut self, state: &State, source: crate::quads::Source) {
        use crate::quads::Source as From;
        let size = self.size();
        assert!(state.depth == Depth::Off && state.filter == Filter::Point, "a flat quad");
        let Device { api, textures, white, glyph_pages, images, .. } = self;
        let texture: Option<&mut GpuTexture> = match source {
            From::Plain => None,
            From::Picture(key) => textures.get_mut(&key).and_then(Option::as_mut),
            From::Glyphs(page) => glyph_pages.get_mut(page as usize),
            From::Image(id) => images.get_mut(&id).map(|(_, _, t)| t),
        };
        let viewport = Viewport::whole(size.0, size.1);
        // Positions are pixels: a corner on a pixel centre stays exactly there. The quads'
        // flag tells the shaders their corners may carry a mapping (`push_quad`).
        let mut lowered = gpu::lower(state, &START_TRANSFORM, viewport, (true, texture.is_some()));
        lowered.vertex[gpu::PIXEL][3] = 1.0;
        api.prepare(&pipeline(&lowered.pipeline), &lowered.vertex, &lowered.fragment);
        // The interface's pictures are bilinear, as the game's are; the shaders weigh a mapped
        // quad's texels themselves, so this is for OpenGL 2.1. Glyphs and images drawn a texel a
        // pixel take the nearest.
        let linear = matches!(source, From::Picture(_));
        let sampler = GlSampler { wrap: GlWrap::Clamp, linear, mipmaps: false, blended: false };
        assert!(!lowered.sampler.linear, "the shaders' own sampling is the nearest texel");
        assert!(source != From::Plain || lowered.pipeline.depth_range == (0.0, 1.0));
        api.bind_texture(texture.unwrap_or(white), sampler);
    }

    /// Uploads a list's own vertices, its 2D points at their pixel positions nudged as the
    /// engine does, then its lines as a point in each pixel the rasterizer gives them
    /// (`raster::line_points`: a GPU's own lines follow other rules), with its indices. Returns
    /// where the points start.
    fn upload_list(&mut self, recorded: &Recorded<'_, '_>) -> u32 {
        assert!(recorded.viewport.is_whole(), "the GPU draws whole frames");
        assert!(recorded.points.len() <= u32::MAX as usize, "points counted in u32");
        self.words.clear();
        self.words.reserve((recorded.vertices.len() + recorded.points.len()) * GL_VERTEX_WORDS);
        for vertex in recorded.vertices {
            push_vertex(&mut self.words, vertex);
        }
        let point_base = u32::try_from(recorded.vertices.len()).expect("a list's vertices");
        for point in recorded.points {
            let position = [point.x + 0.001, point.y + 0.001, point.z];
            push_vertex(
                &mut self.words,
                &Vertex { position, colour: point.colour, ..Vertex::default() },
            );
        }
        self.lines.clear();
        let size = (recorded.viewport.width, recorded.viewport.height);
        for command in recorded.commands {
            let Command::Lines(span) = command else { continue };
            let start = u32::try_from(self.words.len() / GL_VERTEX_WORDS).expect("a few");
            for pair in recorded.points[span.range()].chunks_exact(2) {
                line_points(pair[0], pair[1], size, |point| {
                    // Nudged as the rasterizer's points are, above.
                    let position = [point.x + 0.001, point.y + 0.001, point.z];
                    let colour = point.colour;
                    push_vertex(&mut self.words, &Vertex { position, colour, ..Vertex::default() });
                });
            }
            let end = u32::try_from(self.words.len() / GL_VERTEX_WORDS).expect("a few");
            self.lines.push((span.first, start, end - start));
        }
        on!(&mut self.api, gpu => gpu.upload(&self.words, recorded.indices));
        let uploaded = recorded.vertices.len() + recorded.points.len();
        assert!(self.words.len() >= uploaded * GL_VERTEX_WORDS, "every vertex uploaded");
        assert_eq!(point_base as usize, recorded.vertices.len(), "points after the vertices");
        point_base
    }

    /// Draws a retained mesh's run of indices, uploading the mesh first if this version of it is
    /// new, and the ground's light map if it changed. False if it could not be drawn.
    fn draw_mesh(
        &mut self,
        (mesh, indices, ground, tween): (
            &Mesh<'_>,
            render::command::Span,
            Option<&Ground<'_>>,
            Option<&Tween<'_>>,
        ),
        (state, transform, texture): (&State, &Transform, Option<&Texture<'_>>),
        fresh: bool,
    ) -> bool {
        assert!(indices.first as usize + indices.count as usize <= mesh.indices.len(), "a run");
        if !self.upload_mesh(mesh) || tween.is_some_and(|t| !self.upload_mesh(&t.next)) {
            return false;
        }
        assert!(self.meshes.get(&mesh.id).is_some_and(|(v, _)| *v == mesh.version), "current");
        let span = (indices.first, indices.count);
        if !fresh {
            let Some((_, uploaded)) = self.meshes.get(&mesh.id) else { return false };
            let next = tween.and_then(|t| self.meshes.get(&t.next.id)).map(|(_, m)| m);
            assert!(indices.first + indices.count <= uploaded.index_count(), "inside the mesh");
            assert!(ground.is_none_or(|g| g.light.is_none() || self.light.is_some()), "mapped");
            return self.api.draw_mesh((uploaded, next), span).is_ok();
        }
        let light = ground.and_then(|g| g.light.map(|l| (l, g.light_version)));
        let mapped = light.is_some_and(|(texels, version)| self.upload_light(&texels, version));
        let ground = ground.map(|g| Ground { light: g.light.filter(|_| mapped), ..*g });
        assert!(!mapped || self.light.is_some(), "a light map kept when mapped");
        assert!(ground.is_none_or(|g| g.light.is_none() || mapped), "light only when uploaded");
        let size = self.size();
        self.prepare_with(
            state,
            transform,
            texture,
            (Viewport::whole(size.0, size.1), false),
            (ground.as_ref(), tween.map(|t| t.fraction)),
        );
        if let (true, Some((_, _, map))) = (mapped, self.light.as_ref()) {
            self.api.bind_map(map);
        }
        let Some((_, uploaded)) = self.meshes.get(&mesh.id) else { return false };
        let next = tween.and_then(|t| self.meshes.get(&t.next.id)).map(|(_, m)| m);
        assert!(indices.first + indices.count <= uploaded.index_count(), "inside the mesh");
        assert_eq!(next.is_some(), tween.is_some(), "the next frame uploaded with it");
        self.api.draw_mesh((uploaded, next), span).is_ok()
    }

    /// Uploads `mesh` unless this version of it already is, replacing an older one. False if it
    /// could not be uploaded.
    fn upload_mesh(&mut self, mesh: &Mesh<'_>) -> bool {
        if self.meshes.get(&mesh.id).is_some_and(|(version, _)| *version == mesh.version) {
            return true;
        }
        if let Some((_, old)) = self.meshes.remove(&mesh.id) {
            self.api.delete_mesh(old);
        }
        assert!(!self.meshes.contains_key(&mesh.id), "an older version gone");
        let mut words = std::mem::take(&mut self.words);
        words.clear();
        words.reserve(mesh.vertices.len() * GL_VERTEX_WORDS);
        for vertex in mesh.vertices {
            push_vertex(&mut words, vertex);
        }
        let made = self.api.mesh(&words, mesh.indices);
        assert_eq!(words.len(), mesh.vertices.len() * GL_VERTEX_WORDS, "every vertex");
        self.words = words;
        match made {
            Ok(made) => {
                assert_eq!(made.index_count() as usize, mesh.indices.len(), "every index kept");
                self.meshes.insert(mesh.id, (mesh.version, made));
                true
            }
            Err(error) => {
                eprintln!("{} mesh: {error:?}", self.api.name());
                false
            }
        }
    }

    /// Uploads the ground's light map unless these texels at this version already are. False if
    /// it could not be.
    fn upload_light(&mut self, light: &Texture<'_>, version: u32) -> bool {
        let key = key_of(light);
        let kept = self.light.as_ref().map(|(k, v, _)| (*k, *v));
        if kept == Some((key, version)) {
            return true;
        }
        assert_eq!(light.texels.len() as u64, u64::from(light.width) * u64::from(light.height));
        let size = (light.width, light.height);
        let replaced = match (&self.light, kept) {
            (Some((_, _, texture)), Some(k))
                if (k.0.2, k.0.3) == size && matches!(self.api, Api::OpenGl { .. }) =>
            {
                self.api.replace_rows(texture, size, (0, light.height), light.texels).is_ok()
            }
            _ => false,
        };
        if replaced {
            let (kept_key, kept_version, _) = self.light.as_mut().expect("replaced in place");
            (*kept_key, *kept_version) = (key, version);
            assert_eq!((kept_key.2, kept_key.3), size, "the same size, replaced in place");
            return true;
        }
        if let Some((_, _, old)) = self.light.take() {
            self.api.delete_texture(old);
        }
        let made = self.api.texture(&[(light.width, light.height, light.texels)]);
        self.light = made.ok().map(|texture| (key, version, texture));
        assert!(self.light.as_ref().is_none_or(|l| l.1 == version), "the version uploaded");
        self.light.is_some()
    }

    /// Sets the pipeline, the constants and the texture for the draws that follow.
    fn prepare(
        &mut self,
        state: &State,
        transform: &Transform,
        texture: Option<&Texture<'_>>,
        (viewport, screen): (Viewport, bool),
    ) {
        assert!(viewport.is_whole(), "the GPU draws whole frames");
        assert!(!screen || texture.is_none(), "2D points are untextured");
        self.prepare_with(state, transform, texture, (viewport, screen), (None, None));
    }

    /// [`Device::prepare`], with a ground mesh's treatment and a tween's fraction.
    fn prepare_with(
        &mut self,
        state: &State,
        transform: &Transform,
        texture: Option<&Texture<'_>>,
        (viewport, screen): (Viewport, bool),
        (ground, tween): (Option<&Ground<'_>>, Option<f32>),
    ) {
        let bound = texture.and_then(|t| self.texture(t));
        assert!(bound.is_none() || texture.is_some(), "a texture bound only when drawn with");
        let mut lowered = gpu::lower(state, transform, viewport, (screen, bound.is_some()));
        gpu::lower_ground(&mut lowered, ground);
        gpu::lower_tween(&mut lowered, tween);
        let uploaded = bound.and_then(|key| self.textures.get(&key)).and_then(Option::as_ref);
        if let Some(texture) = uploaded {
            // The shader clamps the level it fetches from to the texture's last one, as the
            // rasterizer clamps to the levels it has.
            #[allow(clippy::cast_precision_loss, reason = "at most 15 levels past the first")]
            let last = ((texture.levels() - 1) * gpu::SAMPLE_LEVEL_STEP) as f32;
            lowered.fragment[gpu::LOD][3] += last;
        }
        self.api.prepare(&pipeline(&lowered.pipeline), &lowered.vertex, &lowered.fragment);
        let sampler = GlSampler {
            wrap: match lowered.sampler.address {
                Address::Wrap => GlWrap::Repeat,
                Address::Mirror => GlWrap::Mirror,
                Address::Clamp => GlWrap::Clamp,
            },
            linear: lowered.sampler.linear,
            mipmaps: lowered.sampler.mipmaps,
            blended: lowered.sampler.blended,
        };
        let uploaded = bound.and_then(|key| self.textures.get_mut(&key)).and_then(Option::as_mut);
        assert!(uploaded.is_some() == bound.is_some(), "a bound texture was uploaded");
        assert!(!screen || bound.is_none(), "2D points are untextured");
        self.api.bind_texture(uploaded.unwrap_or(&mut self.white), sampler);
    }

    /// The texture's key, uploading it the first time it is seen; `None` if it cannot be.
    fn texture(&mut self, texture: &Texture<'_>) -> Option<Key> {
        let key = key_of(texture);
        if !self.textures.contains_key(&key) {
            assert_eq!(
                texture.texels.len() as u64,
                u64::from(texture.width) * u64::from(texture.height),
                "a texel a pixel"
            );
            let mut levels = vec![(texture.width, texture.height, texture.texels)];
            levels.extend(texture.levels.iter().map(|l| (l.width, l.height, l.texels)));
            assert!(levels.len() <= 16, "a bounded mip chain");
            // Levels that do not halve as OpenGL's do are left out: the full size alone.
            let uploaded = self.api.texture(&levels).or_else(|_| self.api.texture(&levels[..1]));
            self.textures.insert(key, uploaded.ok());
        }
        assert!(self.textures.contains_key(&key), "seen once, kept");
        assert!(texture.width > 0 && texture.height > 0, "a texture with texels");
        self.textures.get(&key).is_some_and(Option::is_some).then_some(key)
    }
}

/// A texture's [`Key`].
fn key_of(texture: &Texture<'_>) -> Key {
    let key =
        (texture.texels.as_ptr() as usize, texture.texels.len(), texture.width, texture.height);
    assert!(
        key.1 as u64 == u64::from(texture.width) * u64::from(texture.height),
        "a texel a pixel"
    );
    assert!(key.2 > 0 && key.3 > 0, "a texture with texels");
    assert!(key.0 != 0, "texels somewhere");
    key
}

/// The state the pointer's quad draws with: its texture's colour and alpha at the nearest texel,
/// clamped, no depth, no culling, blended by `blend`, and with alpha blending the transparent
/// texels dropped.
fn pointer_state(blend: Blend) -> State {
    let state = State {
        blend,
        depth: Depth::Off,
        cull: Cull::None,
        colour: Source::Texture,
        alpha: Source::Texture,
        alpha_above: (blend == Blend::Alpha).then_some(0),
        filter: Filter::Point,
        address: Address::Clamp,
        ..State::USUAL
    };
    assert!(state.fog.is_none() && state.lighting.is_none(), "drawn as it is");
    assert!(!state.mip, "one level");
    assert!(state.depth == Depth::Off, "over everything, whatever its depth");
    state
}

/// A screen quad: `texture` drawn over the pixels from `(left, top)`, a texel a pixel, each
/// pixel sampling its texel's centre so that the nearest texel is never in doubt. Positions are
/// clip space under the identity transform, for a `width × height` frame.
fn screen_quad(
    texture: &Texture<'_>,
    (left, top): (i32, i32),
    (width, height): (u32, u32),
) -> [Vertex; 4] {
    #[allow(clippy::cast_precision_loss, reason = "frames and textures are small")]
    let (w, h, tw, th) = (width as f32, height as f32, texture.width as f32, texture.height as f32);
    #[allow(clippy::cast_precision_loss, reason = "on-screen positions")]
    let (x0, y0) = (left as f32, top as f32);
    let corner = |dx: f32, dy: f32| {
        let (x, y) = (x0 + dx * tw, y0 + dy * th);
        let uv = [(dx * tw + 0.5) / tw, (dy * th + 0.5) / th];
        Vertex { position: [x / w * 2.0 - 1.0, 1.0 - y / h * 2.0, 0.0], uv, ..Vertex::default() }
    };
    let quad = [corner(0.0, 0.0), corner(1.0, 0.0), corner(0.0, 1.0), corner(1.0, 1.0)];
    assert!(quad.iter().all(|v| v.position.iter().all(|p| p.is_finite())), "finite corners");
    assert!(w > 0.0 && h > 0.0, "a frame with pixels");
    assert!(quad[1].position[0] > quad[0].position[0], "left to right");
    assert!(quad[2].position[1] < quad[0].position[1], "top to bottom, clip space up");
    quad
}

/// Records `pointer`'s texture at its pixel into `list`, with alpha blending. Returns the quads
/// recorded.
pub fn record_pointer<'t>(
    list: &mut List<'_, '_, 't>,
    (texture, at): (&Texture<'t>, (i32, i32)),
) -> u32 {
    let viewport = list.viewport();
    let size = (viewport.width, viewport.height);
    let quad = [0u16, 1, 2, 2, 1, 3];
    let pointed = screen_quad(texture, at, size);
    let state = pointer_state(Blend::Alpha);
    let drawn =
        u32::from(list.draw_triangles(&state, &START_TRANSFORM, &pointed, &quad, Some(texture)));
    assert!(drawn <= 1, "a pointer");
    assert!(texture.width > 0 && texture.height > 0, "a pointer with texels");
    assert!(viewport.is_whole(), "over the whole frame");
    drawn
}

/// Indices for a run of up to [`RUN_QUADS`] interface quads, counted from the run's first
/// vertex: each quad's corners top left, top right, bottom left, bottom right, two triangles.
fn quad_indices() -> Vec<u16> {
    let indices: Vec<u16> = (0..RUN_QUADS)
        .flat_map(|q| {
            let base = u16::try_from(q * 4).expect("a run 16-bit indices reach");
            [base, base + 1, base + 2, base + 2, base + 1, base + 3]
        })
        .collect();
    assert_eq!(indices.len(), RUN_QUADS as usize * 6, "six a quad");
    assert!(indices.iter().all(|i| u32::from(*i) < RUN_QUADS * 4), "inside the run");
    assert_eq!(indices[..6], [0, 1, 2, 2, 1, 3], "two triangles a quad");
    indices
}

/// Interface quads one draw takes at most: as many as 16-bit indices reach.
const RUN_QUADS: u32 = 1 << 14;
const _: () = assert!(RUN_QUADS * 4 <= 1 << 16, "16-bit indices");

/// Runs of `quads` drawn alike (the same texture, the same mode): each its first quad and how
/// many, at most [`RUN_QUADS`].
fn interface_runs(quads: &[crate::quads::Quad]) -> Vec<(u32, u32)> {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for (index, quad) in quads.iter().enumerate() {
        let index = u32::try_from(index).expect("a frame's quads");
        let alike = runs.last().is_some_and(|&(first, count)| {
            let head = &quads[first as usize];
            count < RUN_QUADS && head.source == quad.source && head.mode == quad.mode
        });
        match runs.last_mut() {
            Some(run) if alike => run.1 += 1,
            _ => runs.push((index, 1)),
        }
    }
    assert_eq!(runs.iter().map(|r| r.1 as usize).sum::<usize>(), quads.len(), "every quad");
    assert!(runs.iter().all(|r| r.1 >= 1 && r.1 <= RUN_QUADS), "bounded runs");
    assert!(runs.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0), "in order, end to end");
    runs
}

/// The state a run of interface quads draws with: over everything, no depth, no culling, the
/// nearest texel but for pictures (`Device::prepare_interface`), clamped. A plain quad is its colour; a glyph its colour times the atlas's
/// white, by the atlas's alpha; anything else its texture's times its colour, which is white
/// but for a faded picture (`Primitive::Faded`, whose alpha scales the texels'). Blending
/// blends by alpha and drops clear texels; the alpha threshold keeps texels above it, opaque.
fn interface_state(source: crate::quads::Source, mode: view::interface::Mode) -> State {
    use crate::quads::Source as From;
    use view::interface::Mode;
    let colour = match source {
        From::Plain => Source::Diffuse,
        From::Glyphs(_) | From::Picture(_) | From::Image(_) => Source::Modulate,
    };
    let (blend, alpha_above) = match mode {
        Mode::Replace => (Blend::Opaque, None),
        Mode::Blend => (Blend::Alpha, Some(0)),
        Mode::Above(threshold) => (Blend::Opaque, Some(threshold)),
    };
    let state = State {
        blend,
        depth: Depth::Off,
        cull: Cull::None,
        colour,
        alpha: colour,
        alpha_above,
        filter: Filter::Point,
        address: Address::Clamp,
        ..State::USUAL
    };
    assert!(state.fog.is_none() && state.lighting.is_none(), "drawn as it is");
    assert!(state.depth == Depth::Off, "over everything, whatever its depth");
    assert!(state.filter == Filter::Point, "pictures' filter is the mapping's");
    state
}

/// The size of the texture `source` samples in `batch`, to scale texel coordinates by.
fn texture_size(batch: &crate::quads::Batch, source: crate::quads::Source) -> (u32, u32) {
    use crate::quads::Source as From;
    let size = match source {
        From::Plain => (1, 1),
        From::Picture(key) => (key.2, key.3),
        From::Glyphs(_) => (crate::quads::PAGE, crate::quads::PAGE),
        From::Image(id) => batch.images.get(&id).map_or((1, 1), |i| (i.width, i.height)),
    };
    assert!(size.0 > 0 && size.1 > 0, "a texture with texels");
    assert!(size.0 <= 1 << 16 && size.1 <= 1 << 16, "a bounded texture");
    assert!(source != crate::quads::Source::Plain || size == (1, 1), "a plain quad's white");
    size
}

/// An interface quad's four corners as vertices: at their pixels, a pixel's centre on a whole
/// number as the vertex shader's half-pixel move has it (drawn as screen positions, so exactly
/// there, and Direct3D's top-left rule gives each edge's pixels as software does), each with
/// its texel coordinates over the texture's `size`. With `maps`, a quad with software's mapping
/// (`view::interface::Mapping`) carries it on its second and third corners, whose texture
/// coordinates the shaders then do not use: the second's normal is the target's left, width
/// and the region's left, its coordinates the span across and the orientation's flags (1, plus
/// 1 mirrored across, 2 mirrored down, 4 swapped); the third's the same down. Every quad's
/// second normal is otherwise zero, so a width there marks a mapped quad.
fn push_quad(
    words: &mut Vec<u32>,
    (quad, maps): (&crate::quads::Quad, bool),
    size: (u32, u32),
    (width, height): (u32, u32),
) {
    let before = words.len();
    let [x0, y0, x1, y1] = quad.pixels;
    assert!(x1 <= width && y1 <= height, "inside the frame");
    let [c0, c1, c2] = quad.corners;
    let c3 = [c1[0] + c2[0] - c0[0], c1[1] + c2[1] - c0[1]];
    #[allow(clippy::cast_precision_loss, reason = "frames and textures are small")]
    let (tw, th) = (size.0 as f32, size.1 as f32);
    let mapping = quad.mapping.filter(|_| maps);
    let flags = mapping.map_or(0.0, |m| {
        let o = m.orientation;
        1.0 + f32::from(u8::from(o.flip_x) + 2 * u8::from(o.flip_y) + 4 * u8::from(o.transpose))
    });
    let corners = [((x0, y0), c0), ((x1, y0), c1), ((x0, y1), c2), ((x1, y1), c3)];
    for (k, ((x, y), corner)) in corners.into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss, reason = "on-screen positions")]
        let position = [x as f32, y as f32, 0.0];
        let (normal, uv) = match (mapping, k) {
            (Some(m), 1) => ([m.target[0], m.target[2], m.source[0]], [m.source[2], flags]),
            (Some(m), 2) => ([m.target[1], m.target[3], m.source[1]], [m.source[3], flags]),
            _ => ([0.0; 3], [corner[0] / tw, corner[1] / th]),
        };
        let vertex = Vertex { position, normal, uv, colour: quad.colour };
        push_vertex(words, &vertex);
    }
    assert!(mapping.is_none_or(|m| m.target[2] > 0.0 && m.target[3] > 0.0), "a mapped area");
    assert_eq!(words.len() - before, 4 * GL_VERTEX_WORDS, "four corners");
    assert!(x0 < x1 && y0 < y1, "a quad with pixels");
    assert!(words.len() % GL_VERTEX_WORDS == 0, "whole vertices");
}

/// A vertex as nine words (`platform::GL_VERTEX_WORDS`).
fn push_vertex(words: &mut Vec<u32>, vertex: &Vertex) {
    let before = words.len();
    let [x, y, z] = vertex.position.map(f32::to_bits);
    let [nx, ny, nz] = vertex.normal.map(f32::to_bits);
    let [u, v] = vertex.uv.map(f32::to_bits);
    words.extend_from_slice(&[x, y, z, nx, ny, nz, vertex.colour, u, v]);
    assert_eq!(words.len() - before, GL_VERTEX_WORDS, "nine words a vertex");
    assert_eq!(words[before + 6], vertex.colour, "the colour as it is");
}

pub fn pipeline(lowered: &gpu::Pipeline) -> GlPipeline {
    let made = GlPipeline {
        blend: match lowered.blending {
            Blending::Off => GlBlend::Off,
            Blending::Alpha => GlBlend::Alpha,
            Blending::Additive => GlBlend::Additive,
        },
        depth_test: lowered.depth_test,
        depth_write: lowered.depth_write,
        less_equal: lowered.less_equal,
        cull: match lowered.culling {
            Culling::Off => GlCull::Off,
            Culling::Clockwise => GlCull::Clockwise,
            Culling::CounterClockwise => GlCull::CounterClockwise,
        },
        depth_range: lowered.depth_range,
    };
    assert_eq!(made.depth_test, lowered.depth_test, "the depth test kept");
    assert_eq!(made.depth_range, lowered.depth_range, "the range kept");
    assert_eq!(made.depth_write, lowered.depth_write, "the depth write kept");
    made
}
