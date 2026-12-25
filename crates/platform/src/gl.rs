//! OpenGL, bound directly through a table of entry points, behind a safe interface that moves
//! vertices, indices, textures, shader constants and pixels across the boundary and makes no
//! drawing decisions of its own (those are `crates/app`'s GL backend and `render::gpu`'s).
//!
//! Only the subset common to OpenGL 3.2 core, OpenGL 2.1 with shaders and OpenGL ES 2.0 is
//! used: shaders, vertex and index buffers, 2D textures, framebuffer objects. No fixed-function
//! call and no `glBegin`. Shaders are written once with the macros [`Gl::prelude`] defines for
//! the context's language version. The context and the entry points' addresses are the system's
//! part (`macos_gl` on macOS: an `NSOpenGLContext`; `windows_gl` on Windows: WGL); everything
//! else here is the same on every system, so Linux (GLX or EGL) needs only its own context and
//! loader.
//!
//! The frame is always drawn into a framebuffer object of the frame's size, whose colour is a
//! texture: a context on a window shows the finished frame by drawing that texture as one quad
//! into the window ([`Gl::present`]), on the GPU, and it can be read back when asked
//! ([`Gl::read`]). A window's frames wait for the display's refresh unless told not to.

use crate::Error;
use std::ffi::c_void;

type Enum = u32;

const DEPTH_BUFFER_BIT: u32 = 0x0100;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const POINTS: Enum = 0x0000;
const LINES: Enum = 0x0001;
const TRIANGLES: Enum = 0x0004;
const TRIANGLE_STRIP: Enum = 0x0005;
const ONE: Enum = 1;
const SRC_ALPHA: Enum = 0x0302;
const ONE_MINUS_SRC_ALPHA: Enum = 0x0303;
const LESS: Enum = 0x0201;
const LEQUAL: Enum = 0x0203;
const FRONT: Enum = 0x0404;
const BACK: Enum = 0x0405;
const CW: Enum = 0x0900;
const CULL_FACE: Enum = 0x0B44;
const DEPTH_TEST: Enum = 0x0B71;
const BLEND: Enum = 0x0BE2;
const UNPACK_ALIGNMENT: Enum = 0x0CF5;
const PACK_ALIGNMENT: Enum = 0x0D05;
const TEXTURE_2D: Enum = 0x0DE1;
const UNSIGNED_BYTE: Enum = 0x1401;
const UNSIGNED_SHORT: Enum = 0x1403;
const FLOAT: Enum = 0x1406;
const RGBA: Enum = 0x1908;
const VENDOR: Enum = 0x1F00;
const RENDERER: Enum = 0x1F01;
const VERSION: Enum = 0x1F02;
const NEAREST: i32 = 0x2600;
const LINEAR: i32 = 0x2601;
const NEAREST_MIPMAP_NEAREST: i32 = 0x2700;
const LINEAR_MIPMAP_NEAREST: i32 = 0x2701;
const NEAREST_MIPMAP_LINEAR: i32 = 0x2702;
const LINEAR_MIPMAP_LINEAR: i32 = 0x2703;
const TEXTURE_MAG_FILTER: Enum = 0x2800;
const TEXTURE_MIN_FILTER: Enum = 0x2801;
const TEXTURE_WRAP_S: Enum = 0x2802;
const TEXTURE_WRAP_T: Enum = 0x2803;
const REPEAT: i32 = 0x2901;
const RGBA8: Enum = 0x8058;
const _: () = assert!(RGBA8 > 0 && RGBA8 < 0x1_0000, "an internal format OpenGL takes");
const CLAMP_TO_EDGE: i32 = 0x812F;
const TEXTURE_MAX_LEVEL: Enum = 0x813D;
const DEPTH_COMPONENT24: Enum = 0x81A6;
const DEPTH_COMPONENT32F: Enum = 0x8CAC;
const DEPTH_CLAMP: Enum = 0x864F;
const GEOMETRY_SHADER: Enum = 0x8DD9;
const MIRRORED_REPEAT: i32 = 0x8370;
const TEXTURE0: Enum = 0x84C0;
const ARRAY_BUFFER: Enum = 0x8892;
const ELEMENT_ARRAY_BUFFER: Enum = 0x8893;
const STREAM_DRAW: Enum = 0x88E0;
const STATIC_DRAW: Enum = 0x88E4;
const FRAGMENT_SHADER: Enum = 0x8B30;
const VERTEX_SHADER: Enum = 0x8B31;
const COMPILE_STATUS: Enum = 0x8B81;
const LINK_STATUS: Enum = 0x8B82;
const FRAMEBUFFER_COMPLETE: Enum = 0x8CD5;
const COLOR_ATTACHMENT0: Enum = 0x8CE0;
const DEPTH_ATTACHMENT: Enum = 0x8D00;
const FRAMEBUFFER: Enum = 0x8D40;
const TIME_ELAPSED: Enum = 0x88BF;
const QUERY_RESULT: Enum = 0x8866;
const SYNC_GPU_COMMANDS_COMPLETE: Enum = 0x9117;
const SYNC_FLUSH_COMMANDS_BIT: u32 = 0x1;
const RENDERBUFFER: Enum = 0x8D41;

/// Declares the entry-point table and its loader: every function by its C name and signature.
macro_rules! functions {
    ($($name:ident($($argument:ty),*) $(-> $returns:ty)?;)*) => {
        /// The OpenGL entry points this layer calls, by address.
        #[allow(non_snake_case, reason = "OpenGL's own names")]
        struct Functions {
            $($name: unsafe extern "C" fn($($argument),*) $(-> $returns)?,)*
        }

        impl Functions {
            /// Looks every entry point up with `lookup` (a NUL-terminated name to an address).
            fn load(lookup: &dyn Fn(&[u8]) -> *const c_void) -> Result<Functions, Error> {
                Ok(Functions {
                    $($name: {
                        let address = lookup(concat!(stringify!($name), "\0").as_bytes());
                        if address.is_null() {
                            return Err(Error::System);
                        }
                        // SAFETY: the system's loader gave this address for this OpenGL entry
                        // point, whose C signature is the one declared here.
                        unsafe {
                            std::mem::transmute::<
                                *const c_void,
                                unsafe extern "C" fn($($argument),*) $(-> $returns)?,
                            >(address)
                        }
                    },)*
                })
            }
        }
    };
}

functions! {
    glGetString(Enum) -> *const u8;
    glGetError() -> Enum;
    glViewport(i32, i32, i32, i32);
    glClearColor(f32, f32, f32, f32);
    glClearDepth(f64);
    glClear(u32);
    glEnable(Enum);
    glDisable(Enum);
    glBlendFunc(Enum, Enum);
    glDepthFunc(Enum);
    glDepthMask(u8);
    glDepthRange(f64, f64);
    glCullFace(Enum);
    glFrontFace(Enum);
    glGenTextures(i32, *mut u32);
    glDeleteTextures(i32, *const u32);
    glBindTexture(Enum, u32);
    glTexImage2D(Enum, i32, i32, i32, i32, i32, Enum, Enum, *const c_void);
    glTexSubImage2D(Enum, i32, i32, i32, i32, i32, Enum, Enum, *const c_void);
    glTexParameteri(Enum, Enum, i32);
    glPixelStorei(Enum, i32);
    glActiveTexture(Enum);
    glCreateShader(Enum) -> u32;
    glShaderSource(u32, i32, *const *const u8, *const i32);
    glCompileShader(u32);
    glGetShaderiv(u32, Enum, *mut i32);
    glGetShaderInfoLog(u32, i32, *mut i32, *mut u8);
    glDeleteShader(u32);
    glCreateProgram() -> u32;
    glAttachShader(u32, u32);
    glBindAttribLocation(u32, u32, *const u8);
    glLinkProgram(u32);
    glGetProgramiv(u32, Enum, *mut i32);
    glGetProgramInfoLog(u32, i32, *mut i32, *mut u8);
    glUseProgram(u32);
    glGetUniformLocation(u32, *const u8) -> i32;
    glUniform4fv(i32, i32, *const f32);
    glUniform1i(i32, i32);
    glGenBuffers(i32, *mut u32);
    glBindBuffer(Enum, u32);
    glBufferData(Enum, isize, *const c_void, Enum);
    glDeleteBuffers(i32, *const u32);
    glEnableVertexAttribArray(u32);
    glDisableVertexAttribArray(u32);
    glVertexAttribPointer(u32, i32, Enum, u8, i32, *const c_void);
    glDrawArrays(Enum, i32, i32);
    glDrawElements(Enum, i32, Enum, *const c_void);
    glReadPixels(i32, i32, i32, i32, Enum, Enum, *mut c_void);
    glFinish();
    glFlush();
    glGenFramebuffers(i32, *mut u32);
    glBindFramebuffer(Enum, u32);
    glGenRenderbuffers(i32, *mut u32);
    glBindRenderbuffer(Enum, u32);
    glRenderbufferStorage(Enum, Enum, i32, i32);
    glFramebufferRenderbuffer(Enum, Enum, Enum, u32);
    glFramebufferTexture2D(Enum, Enum, Enum, u32, i32);
    glCheckFramebufferStatus(Enum) -> Enum;
    glDeleteFramebuffers(i32, *const u32);
    glDeleteRenderbuffers(i32, *const u32);
}

/// The vertex arrays OpenGL 3.2 core requires and the others lack, loaded only for it.
struct VertexArrays {
    generate: Generate,
    bind: Bind,
}

/// `glGenVertexArrays` and `glBindVertexArray`.
type Generate = unsafe extern "C" fn(i32, *mut u32);
type Bind = unsafe extern "C" fn(u32);

/// OpenGL 3.2's fences (`glFenceSync`, `glClientWaitSync`, `glDeleteSync`), with which a frame
/// drawn with no window waits for the frame before it rather than for itself
/// ([`Gl::present`]), and the last frame's fence, `None` before one.
struct Fences {
    fence: FenceSync,
    wait: ClientWaitSync,
    delete: DeleteSync,
    last: Option<*const c_void>,
}

/// `glFenceSync`, `glClientWaitSync` and `glDeleteSync`.
type FenceSync = unsafe extern "C" fn(Enum, u32) -> *const c_void;
type ClientWaitSync = unsafe extern "C" fn(*const c_void, u32, u64) -> Enum;
type DeleteSync = unsafe extern "C" fn(*const c_void);
/// `glBeginQuery`, `glEndQuery` and `glGetQueryObjectui64v`.
type BeginQuery = unsafe extern "C" fn(Enum, u32);
type EndQuery = unsafe extern "C" fn(Enum);
type QueryResult = unsafe extern "C" fn(u32, Enum, *mut u64);

/// The timer queries of OpenGL 3.3 (`GL_ARB_timer_query`), loaded where the driver has them,
/// that time a frame's work on the GPU itself: what a frame costs there, whatever the CPU does
/// meanwhile. `query` is the query's name; `running` whether it has begun and not ended, and
/// `ended` whether one has ended whose time is still to be read.
struct Timer {
    generate: Generate,
    begin: BeginQuery,
    end: EndQuery,
    result: QueryResult,
    /// Two queries in turn, `current` the one the next frame uses: the other may still be on
    /// the GPU while a frame is drawn, and each frame reads the older one's time.
    queries: [u32; 2],
    current: usize,
    on: bool,
    running: bool,
    /// Whether each query has ended with a time not yet read.
    ended: [bool; 2],
}

/// GLSL lines defining `PRECISE`: the qualifier that keeps the compiler from fusing or
/// reordering what a value is computed from, where the driver has `GL_ARB_gpu_shader5`, else
/// nothing.
macro_rules! precise {
    () => {
        "#ifdef GL_ARB_gpu_shader5\n#extension GL_ARB_gpu_shader5 : enable\n\
         #define PRECISE precise\n#else\n#define PRECISE\n#endif\n"
    };
}

/// The lines a geometry shader starts with: GLSL 1.50, OpenGL 3.2 core's.
const GEOMETRY_PRELUDE: &str = concat!("#version 150\n", precise!(), "#define CORE 1\n");

/// Which OpenGL the context speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlProfile {
    /// OpenGL 3.2 core: GLSL 1.50, vertex arrays required.
    Core32,
    /// OpenGL 2.1: GLSL 1.20.
    Legacy21,
}

/// Every vertex is nine 32-bit words, the original's single format (FVF `0x152`): a position
/// (three floats), a normal (three floats), a colour (`0xAARRGGBB`, read as four normalized
/// bytes B, G, R, A), and a texture coordinate (two floats). Shaders take them as the
/// attributes `a_position`, `a_normal`, `a_colour` and `a_uv`.
pub const GL_VERTEX_WORDS: usize = 9;
const ATTRIBUTES: [(&[u8], i32, Enum, u8, usize); 4] = [
    (b"a_position\0", 3, FLOAT, 0, 0),
    (b"a_normal\0", 3, FLOAT, 0, 12),
    (b"a_colour\0", 4, UNSIGNED_BYTE, 1, 24),
    (b"a_uv\0", 2, FLOAT, 0, 28),
];
/// The next frame's position and normal for a mesh drawn between two frames
/// (`render::command::Tween`), from a second vertex buffer in the same format: `a_next_position`
/// and `a_next_normal`, bound after [`ATTRIBUTES`]. A draw without a tween points them at its
/// own vertices.
const NEXT_ATTRIBUTES: [(&[u8], i32, Enum, u8, usize); 2] =
    [(b"a_next_position\0", 3, FLOAT, 0, 0), (b"a_next_normal\0", 3, FLOAT, 0, 12)];
const VERTEX_BYTES: usize = GL_VERTEX_WORDS * 4;
const _: () = assert!(VERTEX_BYTES == 36, "the original's vertex size");

/// A linked shader program.
#[derive(Debug)]
pub struct GlProgram {
    id: u32,
}

/// How a texture is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlWrap {
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlSampler {
    pub wrap: GlWrap,
    pub linear: bool,
    /// Sample the nearest of the texture's levels; with one level this is ignored.
    pub mipmaps: bool,
    /// Blend the two levels around instead of the nearest, with `mipmaps`.
    pub blended: bool,
}

/// A texture on the GPU: `0xAARRGGBB` texels uploaded as bytes B, G, R, A (shaders swizzle).
#[derive(Debug)]
pub struct GlTexture {
    id: u32,
    levels: u32,
    sampler: Option<GlSampler>,
}

impl GlTexture {
    /// How many mip levels it has.
    pub fn levels(&self) -> u32 {
        assert!(self.levels >= 1, "at least the full size");
        assert!(self.id != 0, "a texture made");
        self.levels
    }
}

/// A retained mesh on the GPU: a vertex and an index buffer of its own, kept across frames.
#[derive(Debug)]
pub struct GlMesh {
    buffers: (u32, u32),
    vertex_count: u32,
    index_count: u32,
}

impl GlMesh {
    /// How many indices it holds.
    pub fn index_count(&self) -> u32 {
        assert!(self.buffers.0 != 0 && self.buffers.1 != 0, "buffers made");
        assert!(self.index_count == 0 || self.vertex_count > 0, "indices index vertices");
        self.index_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlBlend {
    Off,
    /// `source · a + destination · (1 − a)`.
    Alpha,
    /// `source · a + destination`.
    Additive,
}

/// Which screen winding to drop, as seen on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlCull {
    Off,
    Clockwise,
    CounterClockwise,
}

/// The fixed settings of a draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlPipeline {
    pub blend: GlBlend,
    pub depth_test: bool,
    pub depth_write: bool,
    pub less_equal: bool,
    pub cull: GlCull,
    pub depth_range: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlPrimitive {
    Triangles,
    Lines,
    Points,
}

/// The system's side of a context: making it current, showing what was drawn, and how big the
/// window's view is.
pub(crate) trait Surface {
    fn make_current(&self);
    /// Shows the default framebuffer (double-buffered contexts on a window).
    fn flush(&self);
    /// The drawable's size in pixels, if the context is on a window.
    fn window_size(&self) -> Option<(u32, u32)>;
}

/// An OpenGL context with a frame of its own to draw into.
pub struct Gl {
    surface: Box<dyn Surface>,
    functions: Functions,
    profile: GlProfile,
    size: (u32, u32),
    framebuffer: u32,
    /// The frame's renderbuffers: a spare name and the depth.
    renderbuffers: [u32; 2],
    /// The vertex and index buffers, and what was last uploaded to them: the vertex count and
    /// a copy of the indices, to check every draw stays inside the vertices it names.
    buffers: (u32, u32),
    vertex_count: u32,
    indices: Vec<u16>,
    /// The frame's colour, a texture the window is shown from.
    colour: u32,
    /// The presenting quad's program and buffer, made on first use.
    presenter: Option<(GlProgram, u32)>,
    /// Bytes read back, kept so that reading allocates once.
    read_bytes: Vec<u8>,
    /// The GPU's own clock for a frame, where the driver has timer queries.
    timer: Option<Timer>,
    /// OpenGL 3.2's fences, where the context speaks it.
    fences: Option<Fences>,
}

impl core::fmt::Debug for Gl {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(self.size.0 > 0 && self.size.1 > 0, "a frame with pixels");
        f.debug_struct("Gl").field("profile", &self.profile).field("size", &self.size).finish()
    }
}

impl Gl {
    /// A context drawing only into its own `width × height` frame, with no window.
    pub fn offscreen(width: u32, height: u32) -> Result<Gl, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        #[cfg(target_os = "macos")]
        {
            let (surface, profile, lookup) = crate::macos_gl::context(None, false)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(target_os = "windows")]
        {
            let (surface, profile, lookup) = crate::windows_gl::context(None, false)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(target_os = "linux")]
        {
            let (surface, profile, lookup) = crate::linux_gl::context(None, false)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        Err(Error::Unsupported)
    }

    /// A context on `window`, drawing a `width × height` frame and showing it there with
    /// [`Gl::present`], each frame waiting for the display's refresh when `vsync`. Call it on
    /// the main thread.
    pub fn on_window(
        window: &crate::Window,
        width: u32,
        height: u32,
        vsync: bool,
    ) -> Result<Gl, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        #[cfg(target_os = "macos")]
        {
            let view = window.inner.content_view();
            let (surface, profile, lookup) = crate::macos_gl::context(Some(view), vsync)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(target_os = "windows")]
        {
            let handles = window.inner.handle();
            let (surface, profile, lookup) = crate::windows_gl::context(Some(handles), vsync)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(target_os = "linux")]
        {
            let handles = window.inner.handles();
            let (surface, profile, lookup) = crate::linux_gl::context(Some(handles), vsync)?;
            let gl = Gl::made(Box::new(surface), profile, &lookup, (width, height))?;
            assert_eq!(gl.size, (width, height), "the frame asked for");
            assert!(gl.framebuffer != 0 && gl.buffers.0 != 0, "its own frame and buffers");
            Ok(gl)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = (window, vsync);
            Err(Error::Unsupported)
        }
    }

    /// Loads the entry points and makes the frame's framebuffer, buffers and vertex array.
    fn made(
        surface: Box<dyn Surface>,
        profile: GlProfile,
        lookup: &dyn Fn(&[u8]) -> *const c_void,
        size: (u32, u32),
    ) -> Result<Gl, Error> {
        surface.make_current();
        let functions = Functions::load(lookup)?;
        let mut gl = Gl {
            surface,
            functions,
            profile,
            size,
            framebuffer: 0,
            renderbuffers: [0; 2],
            buffers: (0, 0),
            vertex_count: 0,
            indices: Vec::new(),
            colour: 0,
            presenter: None,
            read_bytes: Vec::new(),
            timer: timer(lookup),
            fences: None,
        };
        if profile == GlProfile::Core32 {
            gl.fences = fences(lookup);
            let arrays = vertex_arrays(lookup)?;
            let mut array = 0u32;
            // SAFETY: the context is current; one name is written into `array`.
            unsafe {
                (arrays.generate)(1, &raw mut array);
                (arrays.bind)(array);
            }
        }
        (gl.framebuffer, gl.colour, gl.renderbuffers) = gl.frame_buffer()?;
        let mut names = [0u32; 2];
        // SAFETY: the context is current; two names are written into `names`.
        unsafe { (gl.functions.glGenBuffers)(2, names.as_mut_ptr()) };
        gl.buffers = (names[0], names[1]);
        assert!(gl.framebuffer != 0, "a framebuffer of our own");
        assert!(names.iter().all(|n| *n != 0), "buffers made");
        gl.check()?;
        Ok(gl)
    }

    /// The frame's framebuffer object and its colour: an RGBA8 texture, sampled at the nearest
    /// texel and clamped, and a depth renderbuffer (32-bit float on OpenGL 3.2, else 24-bit).
    fn frame_buffer(&mut self) -> Result<(u32, u32, [u32; 2]), Error> {
        let f = &self.functions;
        let (width, height) = (to_i32(self.size.0), to_i32(self.size.1));
        let (mut framebuffer, mut renderbuffers, mut colour) = (0u32, [0u32; 2], 0u32);
        // SAFETY: the context is current; the names are written into locals, each object is
        // bound before it is set up, and the colour texture is made with no texels to copy.
        let status = unsafe {
            (f.glGenFramebuffers)(1, &raw mut framebuffer);
            (f.glGenRenderbuffers)(2, renderbuffers.as_mut_ptr());
            (f.glBindFramebuffer)(FRAMEBUFFER, framebuffer);
            (f.glGenTextures)(1, &raw mut colour);
            (f.glActiveTexture)(TEXTURE0);
            (f.glBindTexture)(TEXTURE_2D, colour);
            let (format, kind) = (to_i32(RGBA8), UNSIGNED_BYTE);
            (f.glTexImage2D)(TEXTURE_2D, 0, format, width, height, 0, RGBA, kind, std::ptr::null());
            for (parameter, value) in [
                (TEXTURE_MIN_FILTER, NEAREST),
                (TEXTURE_MAG_FILTER, NEAREST),
                (TEXTURE_WRAP_S, CLAMP_TO_EDGE),
                (TEXTURE_WRAP_T, CLAMP_TO_EDGE),
                (TEXTURE_MAX_LEVEL, 0),
            ] {
                (f.glTexParameteri)(TEXTURE_2D, parameter, value);
            }
            (f.glFramebufferTexture2D)(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, colour, 0);
            (f.glBindRenderbuffer)(RENDERBUFFER, renderbuffers[1]);
            // Single precision on OpenGL 3.2, as the rasterizer keeps depth and as a fragment
            // that writes the rasterizer's depth needs, so that ties compare as there.
            let depth = if self.profile == GlProfile::Core32 {
                DEPTH_COMPONENT32F
            } else {
                DEPTH_COMPONENT24
            };
            (f.glRenderbufferStorage)(RENDERBUFFER, depth, width, height);
            (f.glFramebufferRenderbuffer)(
                FRAMEBUFFER,
                DEPTH_ATTACHMENT,
                RENDERBUFFER,
                renderbuffers[1],
            );
            (f.glCheckFramebufferStatus)(FRAMEBUFFER)
        };
        if status != FRAMEBUFFER_COMPLETE || framebuffer == 0 || colour == 0 {
            return Err(Error::System);
        }
        assert!(renderbuffers[1] != 0, "a depth renderbuffer made");
        assert!(renderbuffers[0] != 0, "a spare renderbuffer name");
        Ok((framebuffer, colour, renderbuffers))
    }

    /// An error if OpenGL has recorded one since the last check.
    fn check(&self) -> Result<(), Error> {
        // SAFETY: the context is current; `glGetError` takes nothing.
        let error = unsafe { (self.functions.glGetError)() };
        assert!(error == 0 || error >= 0x0500, "an OpenGL error code");
        assert!(error < 0x0600, "one of OpenGL's error codes, 0x05xx");
        if error == 0 { Ok(()) } else { Err(Error::System) }
    }

    pub fn profile(&self) -> GlProfile {
        assert!(self.framebuffer != 0, "a made context");
        assert!(self.size.0 > 0, "with a frame");
        self.profile
    }

    /// Draws frames of `width × height` from now on (a new resolution): the frame's
    /// framebuffer, colour and depth are made again at the new size, the old ones deleted.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        if (width, height) == self.size {
            return Ok(());
        }
        self.surface.make_current();
        let f = &self.functions;
        // SAFETY: the context is current; each name was made by this context and is deleted
        // once, the default framebuffer bound first so none is in use.
        unsafe {
            (f.glBindFramebuffer)(FRAMEBUFFER, 0);
            (f.glDeleteFramebuffers)(1, &raw const self.framebuffer);
            (f.glDeleteTextures)(1, &raw const self.colour);
            (f.glDeleteRenderbuffers)(2, self.renderbuffers.as_ptr());
        }
        self.size = (width, height);
        (self.framebuffer, self.colour, self.renderbuffers) = self.frame_buffer()?;
        assert!(self.framebuffer != 0 && self.colour != 0, "a frame made again");
        assert_eq!(self.size, (width, height), "the size asked for");
        self.check()
    }

    pub fn size(&self) -> (u32, u32) {
        assert!(self.size.0 > 0 && self.size.1 > 0, "a frame with pixels");
        assert!(self.size.0 <= 8192 && self.size.1 <= 8192, "a bounded frame");
        self.size
    }

    /// The driver's vendor, renderer and version strings.
    pub fn describe(&self) -> String {
        self.surface.make_current();
        let read = |name: Enum| {
            // SAFETY: the context is current; `glGetString` returns a static NUL-terminated
            // string or null.
            let text = unsafe { (self.functions.glGetString)(name) };
            if text.is_null() {
                return String::new();
            }
            // SAFETY: a non-null result is a NUL-terminated string that lives with the context.
            unsafe { std::ffi::CStr::from_ptr(text.cast()) }.to_string_lossy().into_owned()
        };
        let described = format!("{} {} ({})", read(VENDOR), read(RENDERER), read(VERSION));
        assert!(!described.is_empty(), "a description");
        assert!(described.len() < 1 << 16, "a line, not a flood");
        described
    }

    /// The lines a shader starts with for this context's language: its version, and the macros
    /// `ATTRIBUTE`, `VARYING`, `TEXTURE` (sample with a bias) and `FRAGMENT_COLOUR`, so one source
    /// serves GLSL 1.50, 1.20 and ES 1.00; `CORE` where the language is 1.50, with
    /// `noperspective`, `textureLod` and `textureSize` in the fragment stage; and `PRECISE`, the
    /// qualifier that forbids the compiler fusing or reordering what a value is computed from,
    /// where the driver has it (`GL_ARB_gpu_shader5`), else nothing.
    pub fn prelude(&self, fragment: bool) -> &'static str {
        let prelude = match (self.profile, fragment) {
            (GlProfile::Core32, false) => {
                concat!(
                    "#version 150\n",
                    precise!(),
                    "#define CORE 1\n#define ATTRIBUTE in\n\
                 #define VARYING out\n#define TEXTURE_LOD textureLod\n"
                )
            }
            (GlProfile::Core32, true) => {
                concat!(
                    "#version 150\n",
                    precise!(),
                    "#define CORE 1\n#define VARYING in\n\
                 #define TEXTURE texture\nPRECISE out vec4 fragment_colour;\n\
                 #define FRAGMENT_COLOUR fragment_colour\n"
                )
            }
            (GlProfile::Legacy21, false) => {
                "#version 120\n#define PRECISE\n#define ATTRIBUTE attribute\n\
                 #define VARYING varying\n#define TEXTURE_LOD texture2DLod\n"
            }
            (GlProfile::Legacy21, true) => {
                "#version 120\n#define PRECISE\n#define VARYING varying\n\
                 #define TEXTURE texture2D\n#define FRAGMENT_COLOUR gl_FragColor\n"
            }
        };
        assert!(prelude.starts_with("#version "), "the version comes first");
        assert_eq!(prelude.contains("FRAGMENT_COLOUR"), fragment, "the output a stage writes");
        prelude
    }

    /// Compiles and links a program from a vertex and a fragment shader (each after
    /// [`Gl::prelude`]), with the vertex attributes bound in [`GL_VERTEX_WORDS`]' order.
    pub fn program(&mut self, vertex: &str, fragment: &str) -> Result<GlProgram, String> {
        assert!(vertex.contains("main") && fragment.contains("main"), "two whole shaders");
        self.surface.make_current();
        let shaders = vec![
            self.shader(VERTEX_SHADER, &format!("{}{vertex}", self.prelude(false)))?,
            self.shader(FRAGMENT_SHADER, &format!("{}{fragment}", self.prelude(true)))?,
        ];
        self.link(&shaders)
    }

    /// As [`Gl::program`], with a geometry shader between the two stages (after
    /// [`GEOMETRY_PRELUDE`]), which OpenGL 3.2 core has and OpenGL 2.1 lacks: an error there.
    pub fn program_with_geometry(
        &mut self,
        vertex: &str,
        geometry: &str,
        fragment: &str,
    ) -> Result<GlProgram, String> {
        assert!(geometry.contains("main"), "a whole geometry shader");
        if self.profile != GlProfile::Core32 {
            return Err("no geometry stage before OpenGL 3.2".to_owned());
        }
        self.surface.make_current();
        let shaders = vec![
            self.shader(VERTEX_SHADER, &format!("{}{vertex}", self.prelude(false)))?,
            self.shader(GEOMETRY_SHADER, &format!("{GEOMETRY_PRELUDE}{geometry}"))?,
            self.shader(FRAGMENT_SHADER, &format!("{}{fragment}", self.prelude(true)))?,
        ];
        assert_eq!(shaders.len(), 3, "three stages");
        self.link(&shaders)
    }

    /// Links compiled `shaders` into a program, the vertex attributes bound in
    /// [`GL_VERTEX_WORDS`]' order; the shaders are deleted either way.
    fn link(&mut self, shaders: &[u32]) -> Result<GlProgram, String> {
        assert!((2..=3).contains(&shaders.len()), "two or three stages");
        let f = &self.functions;
        let mut linked = 0i32;
        // SAFETY: the context is current; the shaders were compiled above; attribute names are
        // NUL-terminated; the status is written into a local.
        let id = unsafe {
            let id = (f.glCreateProgram)();
            for shader in shaders {
                (f.glAttachShader)(id, *shader);
            }
            for (index, (name, ..)) in (0u32..).zip(ATTRIBUTES.iter().chain(&NEXT_ATTRIBUTES)) {
                (f.glBindAttribLocation)(id, index, name.as_ptr());
            }
            (f.glLinkProgram)(id);
            (f.glGetProgramiv)(id, LINK_STATUS, &raw mut linked);
            for shader in shaders {
                (f.glDeleteShader)(*shader);
            }
            id
        };
        if linked == 0 {
            let mut log = vec![0u8; 4096];
            let mut length = 0i32;
            // SAFETY: the log is written into `log`, at most its length.
            unsafe { (f.glGetProgramInfoLog)(id, 4096, &raw mut length, log.as_mut_ptr()) };
            log.truncate(usize::try_from(length).unwrap_or(0).min(4096));
            return Err(format!("link: {}", String::from_utf8_lossy(&log)));
        }
        assert!(id != 0, "a program name");
        assert!(shaders.iter().all(|s| *s != id), "a program is not a shader");
        Ok(GlProgram { id })
    }

    fn shader(&self, kind: Enum, source: &str) -> Result<u32, String> {
        assert!(
            kind == VERTEX_SHADER || kind == FRAGMENT_SHADER || kind == GEOMETRY_SHADER,
            "a stage this layer uses"
        );
        let f = &self.functions;
        let length = i32::try_from(source.len()).map_err(|_| "a shader too long".to_owned())?;
        let pointer = source.as_ptr();
        let mut compiled = 0i32;
        // SAFETY: the context is current; the source is passed with its length, so it needs no
        // terminator; the status is written into a local.
        let id = unsafe {
            let id = (f.glCreateShader)(kind);
            (f.glShaderSource)(id, 1, &raw const pointer, &raw const length);
            (f.glCompileShader)(id);
            (f.glGetShaderiv)(id, COMPILE_STATUS, &raw mut compiled);
            id
        };
        if compiled == 0 {
            let mut log = vec![0u8; 4096];
            let mut written = 0i32;
            // SAFETY: the log is written into `log`, at most its length.
            unsafe { (f.glGetShaderInfoLog)(id, 4096, &raw mut written, log.as_mut_ptr()) };
            log.truncate(usize::try_from(written).unwrap_or(0).min(4096));
            return Err(format!("compile: {}", String::from_utf8_lossy(&log)));
        }
        assert!(id != 0, "a shader name");
        Ok(id)
    }

    /// A uniform's location in `program`, by name.
    pub fn uniform(&self, program: &GlProgram, name: &str) -> Option<i32> {
        let mut terminated: Vec<u8> = name.bytes().filter(|b| *b != 0).collect();
        terminated.push(0);
        // SAFETY: the context is current; the name is NUL-terminated.
        let location =
            unsafe { (self.functions.glGetUniformLocation)(program.id, terminated.as_ptr()) };
        assert!(program.id != 0, "a linked program");
        assert_eq!(terminated.last(), Some(&0), "a terminated name");
        (location >= 0).then_some(location)
    }

    pub fn use_program(&mut self, program: &GlProgram) {
        assert!(program.id != 0, "a linked program");
        // SAFETY: the context is current; the program was linked by this context.
        unsafe { (self.functions.glUseProgram)(program.id) };
        assert!(self.framebuffer != 0, "a made context");
    }

    /// Sets a `vec4` array uniform of the program in use.
    pub fn uniform_vectors(&mut self, location: i32, values: &[[f32; 4]]) {
        let count = i32::try_from(values.len()).expect("a few vectors");
        assert!(location >= 0, "a uniform's location");
        assert!(count > 0, "some vectors");
        // SAFETY: `values` holds `count` vectors of four floats, read during the call.
        unsafe { (self.functions.glUniform4fv)(location, count, values.as_ptr().cast()) };
    }

    pub fn uniform_int(&mut self, location: i32, value: i32) {
        assert!(location >= 0, "a uniform's location");
        assert!(value >= 0, "a texture unit");
        // SAFETY: the context is current; an integer uniform of the program in use.
        unsafe { (self.functions.glUniform1i)(location, value) };
    }

    /// Uploads a texture: its levels from the full size down, each `width × height` texels of
    /// `0xAARRGGBB`, each level half the one before (rounded down, at least 1).
    pub fn texture(&mut self, levels: &[(u32, u32, &[u32])]) -> Result<GlTexture, Error> {
        let Some(&(width, height, _)) = levels.first() else { return Err(Error::BadFrame) };
        for (level, (w, h, texels)) in (0u32..).zip(levels) {
            let expected = ((width >> level).max(1), (height >> level).max(1));
            if (*w, *h) != expected || texels.len() as u64 != u64::from(*w) * u64::from(*h) {
                return Err(Error::BadFrame);
            }
        }
        let f = &self.functions;
        let mut id = 0u32;
        // SAFETY: the context is current; every level's texels were checked to hold its
        // `w × h` words, read as bytes during the call.
        unsafe {
            (f.glGenTextures)(1, &raw mut id);
            (f.glActiveTexture)(TEXTURE0);
            (f.glBindTexture)(TEXTURE_2D, id);
            (f.glPixelStorei)(UNPACK_ALIGNMENT, 4);
            for (level, (w, h, texels)) in (0i32..).zip(levels) {
                let (w, h) = (to_i32(*w), to_i32(*h));
                let data = texels.as_ptr().cast();
                (f.glTexImage2D)(
                    TEXTURE_2D,
                    level,
                    to_i32(RGBA),
                    w,
                    h,
                    0,
                    RGBA,
                    UNSIGNED_BYTE,
                    data,
                );
            }
            let top = i32::try_from(levels.len() - 1).expect("a few levels");
            (f.glTexParameteri)(TEXTURE_2D, TEXTURE_MAX_LEVEL, top);
        }
        self.check()?;
        assert!(id != 0, "a texture name");
        assert!(levels.len() <= 16, "a mip chain of a bounded texture");
        Ok(GlTexture { id, levels: u32::try_from(levels.len()).expect("a few"), sampler: None })
    }

    /// Frees a texture.
    pub fn delete_texture(&mut self, texture: GlTexture) {
        assert!(texture.id != 0, "a texture made by this context");
        self.surface.make_current();
        // SAFETY: the context is current; one name is read from `texture.id`.
        unsafe { (self.functions.glDeleteTextures)(1, &raw const texture.id) };
        assert!(texture.levels >= 1, "a texture had a level");
    }

    /// Replaces rows `top..top + rows` of a texture's full-size level with `texels`, those rows'
    /// texels (`width` a row), where the texture is `width` wide and at least that tall.
    pub fn replace_rows(
        &mut self,
        texture: &GlTexture,
        (width, height): (u32, u32),
        (top, rows): (u32, u32),
        texels: &[u32],
    ) -> Result<(), Error> {
        let fits = top.checked_add(rows).is_some_and(|end| end <= height);
        if !fits || texels.len() as u64 != u64::from(width) * u64::from(rows) || rows == 0 {
            return Err(Error::BadFrame);
        }
        let f = &self.functions;
        // SAFETY: the context is current; `texels` holds the `width × rows` words replaced, and
        // the rows lie inside the texture, checked above.
        unsafe {
            (f.glActiveTexture)(TEXTURE0);
            (f.glBindTexture)(TEXTURE_2D, texture.id);
            (f.glPixelStorei)(UNPACK_ALIGNMENT, 4);
            let (w, y, h, data) = (to_i32(width), to_i32(top), to_i32(rows), texels.as_ptr());
            (f.glTexSubImage2D)(TEXTURE_2D, 0, 0, y, w, h, RGBA, UNSIGNED_BYTE, data.cast());
        }
        assert!(texture.id != 0, "a texture");
        assert!(top + rows <= height, "inside the texture");
        self.check()
    }

    /// Binds `texture` to unit 0 sampled by `sampler`, or none.
    pub fn bind_texture(&mut self, texture: Option<&mut GlTexture>, sampler: GlSampler) {
        let f = &self.functions;
        let Some(texture) = texture else {
            // SAFETY: the context is current; 0 unbinds.
            unsafe { (f.glBindTexture)(TEXTURE_2D, 0) };
            return;
        };
        assert!(texture.levels >= 1, "a texture with a level");
        // SAFETY: the context is current; the texture was made by this context.
        unsafe { (f.glBindTexture)(TEXTURE_2D, texture.id) };
        if texture.sampler == Some(sampler) {
            return;
        }
        let mipmaps = sampler.mipmaps && texture.levels > 1;
        let minify = match (sampler.linear, mipmaps) {
            (false, false) => NEAREST,
            (true, false) => LINEAR,
            (false, true) if sampler.blended => NEAREST_MIPMAP_LINEAR,
            (true, true) if sampler.blended => LINEAR_MIPMAP_LINEAR,
            (false, true) => NEAREST_MIPMAP_NEAREST,
            (true, true) => LINEAR_MIPMAP_NEAREST,
        };
        let wrap = match sampler.wrap {
            GlWrap::Repeat => REPEAT,
            GlWrap::Mirror => MIRRORED_REPEAT,
            GlWrap::Clamp => CLAMP_TO_EDGE,
        };
        // SAFETY: the texture is bound; these are its sampling parameters.
        unsafe {
            (f.glTexParameteri)(TEXTURE_2D, TEXTURE_MIN_FILTER, minify);
            (f.glTexParameteri)(
                TEXTURE_2D,
                TEXTURE_MAG_FILTER,
                if sampler.linear { LINEAR } else { NEAREST },
            );
            (f.glTexParameteri)(TEXTURE_2D, TEXTURE_WRAP_S, wrap);
            (f.glTexParameteri)(TEXTURE_2D, TEXTURE_WRAP_T, wrap);
        }
        texture.sampler = Some(sampler);
        assert!(texture.id != 0, "a texture");
        assert!(!mipmaps || texture.levels > 1, "mipmaps only with levels");
    }

    /// Starts drawing a frame: the context current, the frame's framebuffer bound, the viewport
    /// on the whole frame.
    pub fn begin(&mut self) {
        self.surface.make_current();
        let (width, height) = (to_i32(self.size.0), to_i32(self.size.1));
        // SAFETY: the context is current; the framebuffer was made by it.
        unsafe {
            (self.functions.glBindFramebuffer)(FRAMEBUFFER, self.framebuffer);
            (self.functions.glViewport)(0, 0, width, height);
        }
        if let Some(timer) = self.timer.as_mut().filter(|t| t.on && !t.running) {
            if timer.queries[0] == 0 {
                // SAFETY: the context is current; two names are written into the queries.
                unsafe { (timer.generate)(2, timer.queries.as_mut_ptr()) };
            }
            // SAFETY: the context is current; the query was made by it, no other is running
            // (`running` is clear), and its last frame has finished (`present` waited for it).
            unsafe { (timer.begin)(TIME_ELAPSED, timer.queries[timer.current]) };
            assert!(timer.queries[timer.current] != 0, "a query made by the context");
            timer.running = true;
            timer.ended[timer.current] = false;
        }
        assert!(width > 0 && height > 0, "a frame with pixels");
        assert!(self.framebuffer != 0, "drawing into our own frame");
    }

    /// Times each frame's work on the GPU from the next [`Gl::begin`] to its present, when `on`
    /// and the driver has timer queries. Returns whether it can.
    pub fn time_gpu(&mut self, on: bool) -> bool {
        if let Some(timer) = self.timer.as_mut() {
            timer.on = on;
        }
        assert!(!on || self.timer.as_ref().is_none_or(|t| t.on), "on as asked");
        assert!(self.framebuffer != 0, "a made context");
        self.timer.is_some()
    }

    /// The nanoseconds the GPU spent on the older of the last two frames presented while
    /// timing (waiting for it to finish if it has not: with no window, `present` already has),
    /// or none.
    pub fn gpu_nanoseconds(&mut self) -> Option<u64> {
        let timer = self.timer.as_mut().filter(|t| t.ended[t.current])?;
        let mut nanoseconds = 0u64;
        // SAFETY: the context is current (a frame was presented with it); the query has ended,
        // and its result, one 64-bit count, is written into `nanoseconds`.
        unsafe { (timer.result)(timer.queries[timer.current], QUERY_RESULT, &raw mut nanoseconds) };
        timer.ended[timer.current] = false;
        assert!(timer.queries[timer.current] != 0, "a query that ran");
        assert!(!timer.ended[timer.current] && !timer.running, "read once");
        assert!(nanoseconds < 1 << 62, "a frame's time, not garbage");
        Some(nanoseconds)
    }

    /// With no window, a frame presented is sent to the GPU and the one before it waited for,
    /// as a window's double buffering lets a frame be drawn while the last is shown: what a
    /// frame then costs is the slower of its CPU's work and its GPU's. Without fences (OpenGL
    /// 2.1) it waits for the frame itself.
    fn finish_last(&mut self) {
        let Some(fences) = self.fences.as_mut() else {
            self.finish();
            return;
        };
        // SAFETY: the context is current; the fence is made after the frame's commands, which
        // are flushed so that it can signal, and the last frame's fence, made by this context
        // and not yet deleted, is waited for (with no time limit) and then deleted.
        unsafe {
            let fence = (fences.fence)(SYNC_GPU_COMMANDS_COMPLETE, 0);
            assert!(!fence.is_null(), "a fence made");
            (self.functions.glFlush)();
            if let Some(last) = fences.last.replace(fence) {
                (fences.wait)(last, SYNC_FLUSH_COMMANDS_BIT, u64::MAX);
                (fences.delete)(last);
            }
        }
        assert!(self.fences.as_ref().is_some_and(|f| f.last.is_some()), "this frame's fence");
        assert!(self.framebuffer != 0, "a frame");
    }

    /// Clears the frame to `colour` (`0x00RRGGBB`) and the depth to `depth`.
    pub fn clear(&mut self, colour: u32, depth: f32) {
        let channel =
            |shift: u32| f32::from(u8::try_from(colour >> shift & 0xff).expect("a byte")) / 255.0;
        assert!((0.0..=1.0).contains(&depth), "a depth in the range");
        assert!(colour >> 24 == 0, "frames keep no alpha");
        let f = &self.functions;
        // SAFETY: the context is current; clearing takes plain values.
        unsafe {
            (f.glDepthMask)(1);
            (f.glClearColor)(channel(16), channel(8), channel(0), 1.0);
            (f.glClearDepth)(f64::from(depth));
            (f.glClear)(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT);
        }
    }

    /// Sets blending, depth and culling for the draws that follow.
    pub fn pipeline(&mut self, pipeline: &GlPipeline) {
        assert!(pipeline.depth_range.0 <= pipeline.depth_range.1, "a range upward");
        let f = &self.functions;
        let (near, far) = (f64::from(pipeline.depth_range.0), f64::from(pipeline.depth_range.1));
        // SAFETY: the context is current; these calls take plain values.
        unsafe {
            match pipeline.blend {
                GlBlend::Off => (f.glDisable)(BLEND),
                GlBlend::Alpha => {
                    (f.glEnable)(BLEND);
                    (f.glBlendFunc)(SRC_ALPHA, ONE_MINUS_SRC_ALPHA);
                }
                GlBlend::Additive => {
                    (f.glEnable)(BLEND);
                    (f.glBlendFunc)(SRC_ALPHA, ONE);
                }
            }
            if pipeline.depth_test {
                (f.glEnable)(DEPTH_TEST)
            } else {
                (f.glDisable)(DEPTH_TEST)
            }
            (f.glDepthMask)(u8::from(pipeline.depth_write));
            (f.glDepthFunc)(if pipeline.less_equal { LEQUAL } else { LESS });
            (f.glDepthRange)(near, far);
            // The frame is drawn upside down (`render::gpu`), so what winds clockwise on screen
            // winds counter-clockwise in OpenGL's window: front faces wind clockwise there, and
            // culling the back drops what is clockwise on screen.
            (f.glFrontFace)(CW);
            match pipeline.cull {
                GlCull::Off => (f.glDisable)(CULL_FACE),
                GlCull::Clockwise => {
                    (f.glEnable)(CULL_FACE);
                    (f.glCullFace)(BACK);
                }
                GlCull::CounterClockwise => {
                    (f.glEnable)(CULL_FACE);
                    (f.glCullFace)(FRONT);
                }
            }
        }
        assert!(!pipeline.depth_write || pipeline.depth_test, "writes only when testing");
        assert!((0.0..=1.0).contains(&pipeline.depth_range.1), "a range inside 0 to 1");
    }

    /// Clamps fragments' depth to the range instead of clipping triangles at the near and far
    /// planes (OpenGL 3.2's `DEPTH_CLAMP`), for a program that clips them itself; OpenGL 2.1
    /// keeps clipping.
    pub fn depth_clamp(&mut self, on: bool) {
        if self.profile != GlProfile::Core32 {
            return;
        }
        let f = &self.functions;
        // SAFETY: the context is current; the capability is OpenGL 3.2 core's.
        unsafe { if on { (f.glEnable)(DEPTH_CLAMP) } else { (f.glDisable)(DEPTH_CLAMP) } }
        assert!(self.framebuffer != 0, "a made context");
        assert_eq!(self.profile, GlProfile::Core32, "a capability of OpenGL 3.2");
    }

    /// Uploads the vertices (nine words each, [`GL_VERTEX_WORDS`]) and indices the next draws
    /// use, replacing the last.
    pub fn upload(&mut self, words: &[u32], indices: &[u16]) {
        assert_eq!(words.len() % GL_VERTEX_WORDS, 0, "whole vertices");
        let bytes = isize::try_from(words.len() * 4).expect("a frame's vertices");
        let index_bytes = isize::try_from(indices.len() * 2).expect("a frame's indices");
        let f = &self.functions;
        // SAFETY: the context is current; each buffer is bound and filled from a slice of the
        // stated size, copied during the call.
        unsafe {
            (f.glBindBuffer)(ARRAY_BUFFER, self.buffers.0);
            (f.glBufferData)(ARRAY_BUFFER, bytes, words.as_ptr().cast(), STREAM_DRAW);
            (f.glBindBuffer)(ELEMENT_ARRAY_BUFFER, self.buffers.1);
            (f.glBufferData)(
                ELEMENT_ARRAY_BUFFER,
                index_bytes,
                indices.as_ptr().cast(),
                STREAM_DRAW,
            );
        }
        self.vertex_count = u32::try_from(words.len() / GL_VERTEX_WORDS).expect("a frame's");
        self.indices.clear();
        self.indices.extend_from_slice(indices);
        assert_eq!(self.indices.len(), indices.len(), "the copy to check draws against");
        assert_eq!(self.vertex_count as usize * GL_VERTEX_WORDS, words.len(), "every vertex");
    }

    /// Uploads a retained mesh: vertices (nine words each, [`GL_VERTEX_WORDS`]) and indices into
    /// buffers of its own, kept until [`Gl::delete_mesh`]. Fails if an index reaches past the
    /// vertices.
    pub fn mesh(&mut self, words: &[u32], indices: &[u16]) -> Result<GlMesh, Error> {
        let vertex_count =
            u32::try_from(words.len() / GL_VERTEX_WORDS).map_err(|_| Error::BadFrame)?;
        let index_count = u32::try_from(indices.len()).map_err(|_| Error::BadFrame)?;
        if words.len() % GL_VERTEX_WORDS != 0
            || indices.iter().any(|i| u32::from(*i) >= vertex_count)
        {
            return Err(Error::BadFrame);
        }
        let bytes = isize::try_from(words.len() * 4).map_err(|_| Error::BadFrame)?;
        let index_bytes = isize::try_from(indices.len() * 2).map_err(|_| Error::BadFrame)?;
        let mut names = [0u32; 2];
        let f = &self.functions;
        // SAFETY: the context is current; two names are written into `names`, and each buffer
        // is bound and filled from a slice of the stated size, copied during the call.
        unsafe {
            (f.glGenBuffers)(2, names.as_mut_ptr());
            (f.glBindBuffer)(ARRAY_BUFFER, names[0]);
            (f.glBufferData)(ARRAY_BUFFER, bytes, words.as_ptr().cast(), STATIC_DRAW);
            (f.glBindBuffer)(ELEMENT_ARRAY_BUFFER, names[1]);
            (f.glBufferData)(
                ELEMENT_ARRAY_BUFFER,
                index_bytes,
                indices.as_ptr().cast(),
                STATIC_DRAW,
            );
        }
        let mesh = GlMesh { buffers: (names[0], names[1]), vertex_count, index_count };
        assert!(names.iter().all(|n| *n != 0), "buffers made");
        assert!(mesh.index_count as usize == indices.len(), "every index kept");
        self.check()?;
        Ok(mesh)
    }

    /// Frees a retained mesh's buffers.
    pub fn delete_mesh(&mut self, mesh: GlMesh) {
        assert!(mesh.buffers.0 != 0 && mesh.buffers.1 != 0, "buffers made by this context");
        self.surface.make_current();
        let names = [mesh.buffers.0, mesh.buffers.1];
        // SAFETY: the context is current; two names made by it are read from `names`.
        unsafe { (self.functions.glDeleteBuffers)(2, names.as_ptr()) };
        assert!(names[0] != names[1], "two buffers");
    }

    /// Draws triangles from a retained mesh: its indices `first..first + count`. Fails, drawing
    /// nothing, if they reach past what the mesh holds (its indices were checked at upload).
    /// With `next`, the mesh is drawn between its frame and `next`'s (the same vertices in the
    /// next frame), the shader moving each vertex by the tween's fraction.
    pub fn draw_mesh(
        &mut self,
        mesh: &GlMesh,
        next: Option<&GlMesh>,
        (first, count): (u32, u32),
    ) -> Result<(), Error> {
        let end = first.checked_add(count).ok_or(Error::BadFrame)?;
        if end > mesh.index_count || count == 0 || count % 3 != 0 {
            return Err(Error::BadFrame);
        }
        if next.is_some_and(|n| n.vertex_count != mesh.vertex_count) {
            return Err(Error::BadFrame);
        }
        self.attributes(mesh.buffers.0, (0, mesh.vertex_count));
        if let Some(next) = next {
            self.next_attributes(next.buffers.0, 0);
        }
        let f = &self.functions;
        // SAFETY: the context is current with the mesh's buffers bound; its indices all lie
        // inside its vertices (checked when it was made), and the run lies inside its indices.
        unsafe {
            (f.glBindBuffer)(ELEMENT_ARRAY_BUFFER, mesh.buffers.1);
            let offset = (first as usize * 2) as *const c_void;
            (f.glDrawElements)(TRIANGLES, to_i32(count), UNSIGNED_SHORT, offset);
        }
        assert!(end <= mesh.index_count, "inside the mesh's indices");
        assert!(mesh.vertex_count > 0, "a mesh with vertices");
        Ok(())
    }

    /// Binds `texture` to texture unit 1, sampled at the nearest texel and clamped, for a
    /// shader to read a map from (the fog of war's light, `render::gpu::GROUND_LIGHT`); unit 0
    /// is left active.
    pub fn bind_map(&mut self, texture: &GlTexture) {
        assert!(texture.id != 0, "a texture made by this context");
        assert!(texture.levels >= 1, "with a level");
        let f = &self.functions;
        // SAFETY: the context is current; the texture was made by it and is bound to unit 1
        // before its sampling parameters are set, then unit 0 is made active again.
        unsafe {
            (f.glActiveTexture)(TEXTURE0 + 1);
            (f.glBindTexture)(TEXTURE_2D, texture.id);
            for (parameter, value) in [
                (TEXTURE_MIN_FILTER, NEAREST),
                (TEXTURE_MAG_FILTER, NEAREST),
                (TEXTURE_WRAP_S, CLAMP_TO_EDGE),
                (TEXTURE_WRAP_T, CLAMP_TO_EDGE),
            ] {
                (f.glTexParameteri)(TEXTURE_2D, parameter, value);
            }
            (f.glActiveTexture)(TEXTURE0);
        }
    }

    /// Points the next frame's attributes ([`NEXT_ATTRIBUTES`]) at vertex `first` of the vertex
    /// buffer `buffer`.
    fn next_attributes(&mut self, buffer: u32, first: u32) {
        let f = &self.functions;
        let base = first as usize * VERTEX_BYTES;
        assert!(buffer != 0, "a vertex buffer");
        let after = u32::try_from(ATTRIBUTES.len()).expect("a few attributes");
        // SAFETY: the context is current; the pointers are byte offsets into `buffer`, which
        // OpenGL reads only when drawing, and a draw reads no further into it than into the
        // buffer [`Gl::attributes`] bound (the same vertex count, checked by the caller).
        unsafe {
            (f.glBindBuffer)(ARRAY_BUFFER, buffer);
            for (index, (_, size, kind, normalized, offset)) in (after..).zip(NEXT_ATTRIBUTES) {
                (f.glEnableVertexAttribArray)(index);
                let pointer = (base + offset) as *const c_void;
                let stride = to_i32(u32::try_from(VERTEX_BYTES).expect("small"));
                (f.glVertexAttribPointer)(index, size, kind, normalized, stride, pointer);
            }
        }
        assert_eq!(after as usize, ATTRIBUTES.len(), "after the vertex's own");
    }

    /// Points the vertex attributes at vertex `first` of the vertex buffer `buffer`, which
    /// holds `count` vertices, the next frame's ([`NEXT_ATTRIBUTES`]) at the same vertices.
    fn attributes(&mut self, buffer: u32, (first, count): (u32, u32)) {
        let f = &self.functions;
        let base = first as usize * VERTEX_BYTES;
        assert!(first <= count, "inside the buffer's vertices");
        assert!(buffer != 0, "a vertex buffer");
        // SAFETY: the context is current and the vertex buffer bound; the attribute pointers
        // are byte offsets into it, which OpenGL reads only when drawing, and every draw is
        // checked to stay inside the buffer's vertices.
        unsafe {
            (f.glBindBuffer)(ARRAY_BUFFER, buffer);
            for (index, (_, size, kind, normalized, offset)) in (0u32..).zip(ATTRIBUTES) {
                (f.glEnableVertexAttribArray)(index);
                let pointer = (base + offset) as *const c_void;
                let stride = to_i32(u32::try_from(VERTEX_BYTES).expect("small"));
                (f.glVertexAttribPointer)(index, size, kind, normalized, stride, pointer);
            }
        }
        self.next_attributes(buffer, first);
        assert!(base <= count as usize * VERTEX_BYTES, "a byte offset inside");
    }

    /// Draws `primitive` from the uploaded vertices `first..first + count`, by the uploaded
    /// indices `index_first..index_first + index_count` (counted from `first`), or in order.
    /// Fails, drawing nothing, if it would reach outside what was uploaded.
    pub fn draw(
        &mut self,
        primitive: GlPrimitive,
        (first, count): (u32, u32),
        indices: Option<(u32, u32)>,
    ) -> Result<(), Error> {
        let end = first.checked_add(count).ok_or(Error::BadFrame)?;
        if end > self.vertex_count || count == 0 {
            return Err(Error::BadFrame);
        }
        if let Some((index_first, index_count)) = indices {
            let range = index_first as usize..index_first as usize + index_count as usize;
            let within = self.indices.get(range).ok_or(Error::BadFrame)?;
            if within.iter().any(|i| u32::from(*i) >= count) {
                return Err(Error::BadFrame);
            }
        }
        let mode = match primitive {
            GlPrimitive::Triangles => TRIANGLES,
            GlPrimitive::Lines => LINES,
            GlPrimitive::Points => POINTS,
        };
        self.attributes(self.buffers.0, (first, self.vertex_count));
        let f = &self.functions;
        // SAFETY: the context is current with the buffers bound (the index buffer again, since a
        // retained mesh's may be); the vertices and every index were checked above to lie inside
        // what was uploaded.
        unsafe {
            (f.glBindBuffer)(ELEMENT_ARRAY_BUFFER, self.buffers.1);
            match indices {
                Some((index_first, index_count)) => {
                    let offset = (index_first as usize * 2) as *const c_void;
                    (f.glDrawElements)(mode, to_i32(index_count), UNSIGNED_SHORT, offset);
                }
                None => (f.glDrawArrays)(mode, 0, to_i32(count)),
            }
        }
        assert!(end <= self.vertex_count, "inside the uploaded vertices");
        assert!(indices.is_none_or(|(_, n)| n as usize <= self.indices.len()), "uploaded indices");
        Ok(())
    }

    /// Reads the frame back into `pixels`, row by row from the top, each `0x00RRGGBB`.
    pub fn read(&mut self, pixels: &mut [u32]) -> Result<(), Error> {
        let (width, height) = self.size;
        if pixels.len() as u64 != u64::from(width) * u64::from(height) {
            return Err(Error::BadFrame);
        }
        self.surface.make_current();
        let mut bytes = std::mem::take(&mut self.read_bytes);
        bytes.resize(pixels.len() * 4, 0);
        let f = &self.functions;
        // SAFETY: the context is current with the frame's framebuffer bound; `bytes` holds the
        // frame's `width × height` RGBA pixels with rows packed (alignment 1).
        unsafe {
            (f.glBindFramebuffer)(FRAMEBUFFER, self.framebuffer);
            (f.glPixelStorei)(PACK_ALIGNMENT, 1);
            let (w, h) = (to_i32(width), to_i32(height));
            (f.glReadPixels)(0, 0, w, h, RGBA, UNSIGNED_BYTE, bytes.as_mut_ptr().cast());
        }
        // OpenGL's rows run from the bottom, and the frame is drawn upside down: its first row
        // is the frame's top.
        let row = width as usize;
        for (y, line) in pixels.chunks_exact_mut(row).enumerate() {
            let source = &bytes[y * row * 4..][..row * 4];
            for (pixel, rgba) in line.iter_mut().zip(source.chunks_exact(4)) {
                *pixel = u32::from(rgba[0]) << 16 | u32::from(rgba[1]) << 8 | u32::from(rgba[2]);
            }
        }
        assert!(pixels.iter().all(|p| p >> 24 == 0), "frame pixels keep no alpha");
        assert_eq!(bytes.len(), pixels.len() * 4, "four bytes a pixel");
        self.read_bytes = bytes;
        self.check()
    }

    /// Waits until everything drawn so far is finished.
    pub fn finish(&mut self) {
        self.surface.make_current();
        // SAFETY: the context is current; `glFinish` takes nothing.
        unsafe { (self.functions.glFinish)() };
        assert!(self.framebuffer != 0, "a frame");
        assert!(self.buffers.1 != 0, "buffers made");
    }

    /// Shows the finished frame on the window, scaled with the nearest pixel to the largest
    /// place in the window's pixels that keeps its aspect, centred on black ([`crate::fit`]),
    /// as one quad drawn from the frame's colour texture: the frame was drawn upside down
    /// (`render::gpu`), so the quad turns it the right way up. Nothing is read back. Without a
    /// window it sends the frame and waits for the one before it to finish, as a window's
    /// double buffering keeps one frame in flight, so that whoever times frames times the
    /// GPU's work too (`Gl::finish_last`).
    pub fn present(&mut self) -> Result<(), Error> {
        self.surface.make_current();
        // The frame's timer query ends, if one runs, and the next frame takes the other.
        if let Some(timer) = self.timer.as_mut().filter(|t| t.running) {
            // SAFETY: the context is current; the query begun in `begin` is running.
            unsafe { (timer.end)(TIME_ELAPSED) };
            timer.running = false;
            timer.ended[timer.current] = true;
            timer.current ^= 1;
            assert!(timer.ended[timer.current ^ 1], "the frame's time to read");
        }
        assert!(self.timer.as_ref().is_none_or(|t| !t.running), "ended");
        let Some((view_width, view_height)) = self.surface.window_size() else {
            self.finish_last();
            return Ok(());
        };
        assert!(view_width > 0 && view_height > 0, "a view with pixels");
        assert!(view_width <= 1 << 15 && view_height <= 1 << 15, "a screen's view");
        if self.presenter.is_none() {
            self.presenter = Some(self.presenter()?);
        }
        let (program, buffer) = self.presenter.take().expect("made above");
        self.use_program(&program);
        let fitted = crate::fit(self.size, (f64::from(view_width), f64::from(view_height)));
        let (x, top, width, height) = fitted.pixels(self.size);
        // OpenGL's viewport rises from the bottom: the bar below is what is left under it.
        let bottom = view_height.saturating_sub(top + height);
        assert!(x + width <= view_width + 1 && top + height <= view_height + 1, "inside the view");
        let f = &self.functions;
        // SAFETY: the context is current; the window's framebuffer is cleared to black for the
        // bars, then the quad's buffer, four vertices of four floats (position, texture
        // coordinate), is drawn as a strip into it from the frame's colour texture, which is not
        // the framebuffer drawn into.
        unsafe {
            (f.glBindFramebuffer)(FRAMEBUFFER, 0);
            (f.glViewport)(0, 0, to_i32(view_width), to_i32(view_height));
            (f.glClearColor)(0.0, 0.0, 0.0, 1.0);
            (f.glClear)(COLOR_BUFFER_BIT);
            (f.glViewport)(to_i32(x), to_i32(bottom), to_i32(width), to_i32(height));
            (f.glDisable)(BLEND);
            (f.glDisable)(DEPTH_TEST);
            (f.glDisable)(CULL_FACE);
            (f.glActiveTexture)(TEXTURE0);
            (f.glBindTexture)(TEXTURE_2D, self.colour);
            (f.glBindBuffer)(ARRAY_BUFFER, buffer);
            for index in 1..4 {
                (f.glDisableVertexAttribArray)(index);
            }
            (f.glEnableVertexAttribArray)(0);
            (f.glVertexAttribPointer)(0, 4, FLOAT, 0, 16, std::ptr::null());
            (f.glDrawArrays)(TRIANGLE_STRIP, 0, 4);
        }
        self.surface.flush();
        self.presenter = Some((program, buffer));
        assert!(self.presenter.is_some(), "kept for the next frame");
        assert!(self.colour != 0, "the frame's colour shown");
        self.check()
    }

    /// The presenting quad: a program that shows a texture, and its four corners.
    fn presenter(&mut self) -> Result<(GlProgram, u32), Error> {
        let vertex = "ATTRIBUTE vec4 a_position;\nVARYING vec2 v_uv;\n\
            void main() { v_uv = a_position.zw; gl_Position = vec4(a_position.xy, 0.0, 1.0); }\n";
        let fragment = "uniform sampler2D u_frame;\nVARYING vec2 v_uv;\n\
            void main() { FRAGMENT_COLOUR = vec4(TEXTURE(u_frame, v_uv, 0.0).rgb, 1.0); }\n";
        let program = self.program(vertex, fragment).map_err(|_| Error::System)?;
        // Screen corners, (x, y, u, v): the frame's first row, at the texture's bottom, is the
        // window's top.
        let corners: [f32; 16] =
            [-1.0, -1.0, 0.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0];
        let mut buffer = 0u32;
        let f = &self.functions;
        // SAFETY: the context is current; the corners are copied into the new buffer.
        unsafe {
            (f.glGenBuffers)(1, &raw mut buffer);
            (f.glBindBuffer)(ARRAY_BUFFER, buffer);
            (f.glBufferData)(ARRAY_BUFFER, 64, corners.as_ptr().cast(), STREAM_DRAW);
        }
        self.use_program(&program);
        if let Some(location) = self.uniform(&program, "u_frame") {
            self.uniform_int(location, 0);
        }
        assert!(buffer != 0, "a buffer made");
        assert!(program.id != 0, "a program made");
        Ok((program, buffer))
    }
}

/// The vertex-array entry points (OpenGL 3.2 core only).
fn vertex_arrays(lookup: &dyn Fn(&[u8]) -> *const c_void) -> Result<VertexArrays, Error> {
    let (generate, bind) = (lookup(b"glGenVertexArrays\0"), lookup(b"glBindVertexArray\0"));
    if generate.is_null() || bind.is_null() {
        return Err(Error::System);
    }
    assert!(!generate.is_null(), "an address");
    assert!(!bind.is_null(), "an address");
    // SAFETY: the loader gave these addresses for `glGenVertexArrays` and `glBindVertexArray`,
    // whose C signatures are the ones declared.
    let arrays = unsafe {
        VertexArrays {
            generate: std::mem::transmute::<*const c_void, Generate>(generate),
            bind: std::mem::transmute::<*const c_void, Bind>(bind),
        }
    };
    Ok(arrays)
}

/// The timer queries' entry points, where the driver has them (OpenGL 3.3 or
/// `GL_ARB_timer_query`), off until asked for.
fn timer(lookup: &dyn Fn(&[u8]) -> *const c_void) -> Option<Timer> {
    let names: [&[u8]; 4] =
        [b"glGenQueries\0", b"glBeginQuery\0", b"glEndQuery\0", b"glGetQueryObjectui64v\0"];
    let addresses = names.map(lookup);
    if addresses.iter().any(|a| a.is_null()) {
        return None;
    }
    assert!(addresses.iter().all(|a| !a.is_null()), "every entry point");
    // SAFETY: the loader gave these addresses for `glGenQueries`, `glBeginQuery`, `glEndQuery`
    // and `glGetQueryObjectui64v`, whose C signatures are the ones declared.
    let timer = unsafe {
        Timer {
            generate: std::mem::transmute::<*const c_void, Generate>(addresses[0]),
            begin: std::mem::transmute::<*const c_void, BeginQuery>(addresses[1]),
            end: std::mem::transmute::<*const c_void, EndQuery>(addresses[2]),
            result: std::mem::transmute::<*const c_void, QueryResult>(addresses[3]),
            queries: [0; 2],
            current: 0,
            on: false,
            running: false,
            ended: [false; 2],
        }
    };
    assert!(!timer.on && timer.queries == [0; 2], "off until asked");
    Some(timer)
}

/// OpenGL 3.2's fence entry points, where the driver gives them.
fn fences(lookup: &dyn Fn(&[u8]) -> *const c_void) -> Option<Fences> {
    let names: [&[u8]; 3] = [b"glFenceSync\0", b"glClientWaitSync\0", b"glDeleteSync\0"];
    let addresses = names.map(lookup);
    if addresses.iter().any(|a| a.is_null()) {
        return None;
    }
    assert!(addresses.iter().all(|a| !a.is_null()), "every entry point");
    // SAFETY: the loader gave these addresses for `glFenceSync`, `glClientWaitSync` and
    // `glDeleteSync`, whose C signatures are the ones declared.
    let fences = unsafe {
        Fences {
            fence: std::mem::transmute::<*const c_void, FenceSync>(addresses[0]),
            wait: std::mem::transmute::<*const c_void, ClientWaitSync>(addresses[1]),
            delete: std::mem::transmute::<*const c_void, DeleteSync>(addresses[2]),
            last: None,
        }
    };
    assert!(fences.last.is_none(), "no frame yet");
    Some(fences)
}

/// A size or count, checked small, as OpenGL's `GLsizei`.
fn to_i32(value: u32) -> i32 {
    let converted = i32::try_from(value).expect("a size OpenGL takes");
    assert!(converted >= 0);
    assert_eq!(converted.unsigned_abs(), value, "the same number");
    converted
}
