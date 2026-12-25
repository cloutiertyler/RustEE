//! Metal on macOS, through the Objective-C runtime the window already uses: a device, its
//! command queue, render pipeline and depth states, textures, samplers and buffers, a frame of
//! its own to draw into, and a `CAMetalLayer` on the window's view to show it. Like the OpenGL
//! binding (`crate::gl`), it moves vertices, indices, textures, shader constants and pixels across
//! the boundary and makes no drawing decision: the shaders, their constants and every draw's
//! settings are the caller's (`crates/app`'s Metal backend over `render::gpu`).
//!
//! The calls read like OpenGL's: settings are given, then draws use them. Metal records draws
//! into a render pass whose clearing is chosen when the pass starts, so settings are kept here
//! and handed to the pass at each draw (only those that changed), and a clear ends the pass:
//! the next starts by clearing. A frame's passes go into one command buffer, sent to the GPU
//! when the frame is shown, waited for or read.
//!
//! The frame is a `BGRA8Unorm` texture, so its texels are `0xAARRGGBB` words as the software
//! frame's, and a 32-bit float depth texture. It is drawn the right way up: Metal's window space
//! is Direct3D's, rows downward, pixel centres at halves, and the same top-left rule.
//! Shown on a window, it is drawn as one quad into the layer's next drawable, fitted to the
//! view's pixels ([`crate::fit`]), which waits for the display's refresh when asked.

use crate::Error;
use crate::gl::{GL_VERTEX_WORDS, GlBlend, GlCull, GlPipeline, GlPrimitive, GlSampler, GlWrap};
use crate::macos::{Id, Rect, Sel, class, objc_msgSend, pooled, send, string};
use std::ffi::c_void;

#[link(name = "Metal", kind = "framework")]
unsafe extern "C" {
    /// The system's default GPU, retained, or null where Metal has none.
    fn MTLCreateSystemDefaultDevice() -> Id;
}

#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// `MTLPixelFormat`: the frame's colour (bytes B, G, R, A), textures' (bytes as given, which
/// shaders swizzle as OpenGL's do), and the depth.
const BGRA8: usize = 80;
const RGBA8: usize = 70;
const DEPTH32: usize = 252;
/// `MTLTextureUsage`: sampled, and drawn into.
const SHADER_READ: usize = 1;
const RENDER_TARGET: usize = 4;
/// `MTLStorageMode`: managed (a copy on each side, the system keeping them in step), private.
const MANAGED: usize = 1;
const PRIVATE: usize = 2;
/// `MTLLoadAction` and `MTLStoreAction`.
const LOAD: usize = 1;
const CLEAR: usize = 2;
const STORE: usize = 1;
/// `MTLBlendFactor`.
const ONE: usize = 1;
const SOURCE_ALPHA: usize = 4;
const ONE_MINUS_SOURCE_ALPHA: usize = 5;
/// `MTLCompareFunction`.
const LESS: usize = 1;
const LESS_EQUAL: usize = 3;
const ALWAYS: usize = 7;
/// `MTLCullMode` and `MTLWinding`.
const CULL_NONE: usize = 0;
const CULL_FRONT: usize = 1;
const CULL_BACK: usize = 2;
const COUNTER_CLOCKWISE: usize = 1;
/// `MTLPrimitiveType`.
const POINT: usize = 0;
const LINE: usize = 1;
const TRIANGLE: usize = 3;
const TRIANGLE_STRIP: usize = 4;
/// `MTLSamplerMinMagFilter`, `MTLSamplerMipFilter` and `MTLSamplerAddressMode`.
const LINEAR: usize = 1;
const MIP_NEAREST: usize = 1;
const CLAMP: usize = 0;
const REPEAT: usize = 2;
const MIRROR: usize = 3;
/// `kCALayerWidthSizable | kCALayerHeightSizable`: the layer follows its host's size.
const SIZABLE: u32 = 2 | 16;
/// Bytes a vertex: the original's single format (`crate::GL_VERTEX_WORDS`).
const VERTEX_BYTES: usize = GL_VERTEX_WORDS * 4;
const _: () = assert!(VERTEX_BYTES == 36, "the original's vertex size");
/// Shader constants a stage takes at most, as four-float vectors (Metal's inline limit is 4 KiB).
pub const METAL_CONSTANTS_MAX: usize = 32;
const _: () = assert!(METAL_CONSTANTS_MAX * 16 <= 4096, "constants passed inline");
/// The largest texture side Metal takes on every Mac.
const TEXTURE_SIDE_MAX: u32 = 16_384;

/// `MTLOrigin` and `MTLSize`: three `NSUInteger`s.
#[repr(C)]
#[derive(Clone, Copy)]
struct Triple {
    x: usize,
    y: usize,
    z: usize,
}

/// `MTLRegion`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Region {
    origin: Triple,
    size: Triple,
}

/// `MTLClearColor`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ClearColour {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

/// `MTLViewport`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Viewport {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    near: f64,
    far: f64,
}

/// `CGSize`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: f64,
    height: f64,
}

/// An object this side holds a reference to, released when dropped.
struct Owned(Id);

impl Owned {
    /// Takes a reference the caller already owns (from `new…`, `alloc`, or a C function that
    /// returns it retained); none for null.
    fn take(id: Id) -> Option<Owned> {
        assert!(id.is_null() || id.is_aligned(), "an object pointer");
        // Made only for an object: `then_some(Owned(id))` would make one for null too and drop
        // it at once, releasing nothing (a failed compile panicked here, 2026-11-28).
        (!id.is_null()).then(|| Owned(id))
    }

    /// Retains an object owned elsewhere (an autoreleased result); none for null.
    fn retain(id: Id) -> Option<Owned> {
        if id.is_null() {
            return None;
        }
        let retained = send!(id, b"retain\0"; Id);
        assert_eq!(retained, id, "retain returns its receiver");
        Some(Owned(id))
    }

    fn id(&self) -> Id {
        assert!(!self.0.is_null(), "a live object");
        assert!(self.0.is_aligned(), "an object pointer");
        self.0
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        assert!(!self.0.is_null(), "a live object");
        assert!(self.0.is_aligned(), "an object pointer");
        send!(self.0, b"release\0"; ());
    }
}

impl core::fmt::Debug for Owned {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Owned({:p})", self.0)
    }
}

/// A texture on the GPU: `0xAARRGGBB` texels as bytes B, G, R, A, read by shaders as the
/// channels R, G, B, A (they swizzle, as OpenGL's do).
#[derive(Debug)]
pub struct MetalTexture {
    texture: Owned,
    levels: u32,
    size: (u32, u32),
}

impl MetalTexture {
    /// How many mip levels it has.
    pub fn levels(&self) -> u32 {
        assert!(self.levels >= 1, "at least the full size");
        assert!(self.size.0 > 0 && self.size.1 > 0, "a texture with texels");
        self.levels
    }
}

/// A retained mesh on the GPU: a vertex and an index buffer of its own, kept across frames.
#[derive(Debug)]
pub struct MetalMesh {
    vertices: Owned,
    indices: Owned,
    vertex_count: u32,
    index_count: u32,
}

impl MetalMesh {
    /// How many indices it holds.
    pub fn index_count(&self) -> u32 {
        assert!(self.index_count == 0 || self.vertex_count > 0, "indices index vertices");
        assert!(!self.indices.id().is_null(), "an index buffer");
        self.index_count
    }
}

/// Frames in flight whose lists' vertices a ring of buffers keeps apart.
const RING: usize = 3;
/// The smallest buffer a frame's lists are written into, in bytes; it grows to a frame's need.
const ARENA_BYTES_MIN: usize = 1 << 20;
/// Where each list starts in its buffer: Metal's most demanding alignment for a buffer's offset.
const ARENA_ALIGN: usize = 256;
const _: () = assert!(ARENA_BYTES_MIN % ARENA_ALIGN == 0 && RING >= 2, "a ring of whole steps");

/// One frame's buffer in the ring: the lists' vertices and indices written one after another
/// from its start, and the command buffer that last drew from it, waited for before the ring
/// comes round to it again. Filling it allocates nothing once it has grown to a frame's lists.
#[derive(Debug, Default)]
struct Arena {
    buffer: Option<Owned>,
    capacity: usize,
    used: usize,
    fence: Option<Owned>,
}

impl Arena {
    /// Room for `bytes` more: the buffer and the byte they start at. A full buffer is replaced
    /// by one twice as large (the command buffers that read the old one keep it alive).
    fn reserve(&mut self, device: Id, bytes: usize) -> Result<(Id, usize), Error> {
        let aligned = bytes.max(4).next_multiple_of(ARENA_ALIGN);
        if self.buffer.is_none() || self.used + aligned > self.capacity {
            let capacity = (self.capacity * 2).max(aligned).max(ARENA_BYTES_MIN);
            let made = send!(device, b"newBufferWithLength:options:\0",
                capacity => usize, 0usize => usize; Id);
            self.buffer = Some(Owned::take(made).ok_or(Error::System)?);
            (self.capacity, self.used) = (capacity, 0);
        }
        let at = self.used;
        self.used += aligned;
        assert!(self.used <= self.capacity, "inside the buffer");
        assert!(at % ARENA_ALIGN == 0, "an aligned start");
        Ok((self.buffer.as_ref().map(Owned::id).expect("made above"), at))
    }
}

/// Copies `bytes` into the shared buffer `buffer` from byte `at`, which [`Arena::reserve`]
/// gave room for.
fn write(buffer: Id, at: usize, bytes: &[u8]) -> Result<(), Error> {
    let length = send!(buffer, b"length\0"; usize);
    let contents = send!(buffer, b"contents\0"; *mut c_void);
    if contents.is_null() || at + bytes.len() > length {
        return Err(Error::System);
    }
    // SAFETY: the buffer is shared memory of `length` bytes; `at..at + bytes.len()` lies inside
    // it (checked) and is a part [`Arena::reserve`] handed out since the last command buffer to
    // read this buffer finished, so nothing reads it while it is written.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), contents.cast::<u8>().add(at), bytes.len());
    }
    assert!(at + bytes.len() <= length, "inside the buffer");
    Ok(())
}

/// What the draws that follow use, kept until a pass takes it.
#[derive(Debug)]
struct Settings {
    pipeline: GlPipeline,
    vertex: [[f32; 4]; METAL_CONSTANTS_MAX],
    fragment: [[f32; 4]; METAL_CONSTANTS_MAX],
    /// How many of each are set.
    counts: (usize, usize),
    texture: Option<Owned>,
    sampler: usize,
    map: Option<Owned>,
}

/// What the open pass has been given, so that only changes are handed to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Applied {
    pipeline: Option<usize>,
    depth: Option<usize>,
    cull: Option<usize>,
    range: Option<(u32, u32)>,
    constants: bool,
    texture: bool,
    map: bool,
    buffer: Option<(Id, usize)>,
    /// The next frame's vertices (`buffer(2)`), for a mesh drawn between two frames.
    next: Option<(Id, usize)>,
    /// The index buffer the vertex function reads (`buffer(3)`), and from which byte.
    indices: Option<(Id, usize)>,
}

/// The window's side: the view and the layer added to its layer, and the view's size in pixels
/// as last shown.
#[derive(Debug)]
struct Surface {
    view: Id,
    layer: Owned,
    shown: (u32, u32),
    /// The pipeline that draws the frame into the layer.
    present: Owned,
}

/// A Metal device with a frame of its own to draw into.
pub struct Metal {
    device: Owned,
    queue: Owned,
    size: (u32, u32),
    /// The frame's colour and depth textures.
    colour: Owned,
    depth: Owned,
    /// The caller's program as pipelines, by blending: off, alpha, additive.
    pipelines: Vec<Owned>,
    /// Depth states by `test × 4 + write × 2 + less_equal`, and samplers by [`sampler_index`].
    depth_states: Vec<Owned>,
    samplers: Vec<Owned>,
    white: MetalTexture,
    surface: Option<Surface>,
    /// The command buffer being filled, the open pass, and the last command buffer sent.
    commands: Option<Owned>,
    encoder: Option<Owned>,
    sent: Option<Owned>,
    /// With no window, the last frame presented's last command buffer, waited for as the next
    /// frame is presented (`Metal::present`).
    presented: Option<Owned>,
    /// A clear asked for since the last pass ended: the next pass starts with it.
    clear: Option<(u32, f32)>,
    settings: Settings,
    applied: Applied,
    /// Where the lists' vertices and indices are written: a buffer a frame in flight, used in
    /// turn ([`Arena`]), and which is this frame's.
    arenas: [Arena; RING],
    ring: usize,
    /// The list's buffer and where its vertices and its indices start in it, the vertices
    /// uploaded, and a copy of the indices to check every draw stays inside the vertices it names.
    list: Option<(Id, usize, usize)>,
    vertex_count: u32,
    indices: Vec<u16>,
    /// A buffer the frame is copied into to read it back, and the 32-bit indices' scratch.
    readback: Option<Owned>,
    wide: Vec<u32>,
}

impl core::fmt::Debug for Metal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        assert!(self.size.0 > 0 && self.size.1 > 0, "a frame with pixels");
        f.debug_struct("Metal").field("size", &self.size).finish()
    }
}

/// A sampler's place in [`Metal::samplers`]: by wrap, filter and mipmaps. Blending two levels
/// has none: the shaders read and blend the texels themselves (`GlSampler::blended`).
fn sampler_index(sampler: GlSampler) -> usize {
    let wrap = match sampler.wrap {
        GlWrap::Repeat => 0,
        GlWrap::Mirror => 1,
        GlWrap::Clamp => 2,
    };
    let index = wrap * 4 + usize::from(sampler.linear) * 2 + usize::from(sampler.mipmaps);
    assert!(index < 12, "twelve samplers");
    assert_eq!(index % 2 == 1, sampler.mipmaps, "mipmaps in the low bit");
    index
}

/// The text of an `NSError`, or a fallback.
fn error_text(error: Id, fallback: &str) -> String {
    if error.is_null() {
        return fallback.to_owned();
    }
    let described = send!(error, b"localizedDescription\0"; Id);
    let text = utf8(described).unwrap_or_else(|| fallback.to_owned());
    assert!(!text.is_empty() || fallback.is_empty(), "some text");
    text
}

/// An `NSString` as Rust text.
fn utf8(text: Id) -> Option<String> {
    if text.is_null() {
        return None;
    }
    let bytes = send!(text, b"UTF8String\0"; *const std::ffi::c_char);
    if bytes.is_null() {
        return None;
    }
    // SAFETY: `UTF8String` returns a NUL-terminated buffer that lives as long as the string,
    // inside the caller's autorelease pool; it is copied out at once.
    let copied = unsafe { std::ffi::CStr::from_ptr(bytes) }.to_string_lossy().into_owned();
    assert!(copied.len() < 1 << 20, "a description, not a flood");
    Some(copied)
}

/// A new object of `class` (`[class new]`), owned.
fn new(name: &[u8]) -> Result<Owned, Error> {
    let made = Owned::take(send!(class(name), b"new\0"; Id)).ok_or(Error::System)?;
    assert!(!made.id().is_null(), "an object made");
    assert_eq!(name.last(), Some(&0), "a NUL-terminated class name");
    Ok(made)
}

/// A texture of `size` with `levels` levels, in `format`, for `usage`, kept in `storage`.
fn texture(
    device: Id,
    (format, usage, storage): (usize, usize, usize),
    (width, height): (u32, u32),
    levels: u32,
) -> Result<Owned, Error> {
    let fits = width.max(height) <= TEXTURE_SIDE_MAX && width > 0 && height > 0;
    if !fits || levels == 0 || levels > 32 - width.max(height).leading_zeros() {
        return Err(Error::BadFrame);
    }
    let mipmapped = levels > 1;
    let descriptor = send!(class(b"MTLTextureDescriptor\0"),
        b"texture2DDescriptorWithPixelFormat:width:height:mipmapped:\0",
        format => usize, width as usize => usize, height as usize => usize, mipmapped => bool;
        Id);
    if descriptor.is_null() {
        return Err(Error::System);
    }
    send!(descriptor, b"setMipmapLevelCount:\0", levels as usize => usize; ());
    send!(descriptor, b"setUsage:\0", usage => usize; ());
    send!(descriptor, b"setStorageMode:\0", storage => usize; ());
    let made = send!(device, b"newTextureWithDescriptor:\0", descriptor => Id; Id);
    let made = Owned::take(made).ok_or(Error::System)?;
    assert!(levels <= 15, "levels of a texture Metal takes");
    Ok(made)
}

/// A shared buffer holding `bytes` (at least four, as Metal takes no empty buffer).
fn buffer(device: Id, bytes: &[u8]) -> Result<Owned, Error> {
    let pad = [0u8; 4];
    let bytes = if bytes.is_empty() { &pad[..] } else { bytes };
    let made = send!(device, b"newBufferWithBytes:length:options:\0",
        bytes.as_ptr().cast::<c_void>() => *const c_void, bytes.len() => usize, 0usize => usize;
        Id);
    let made = Owned::take(made).ok_or(Error::System)?;
    assert!(!bytes.is_empty(), "a buffer with bytes");
    assert!(bytes.len() % 4 == 0, "words or indices, whole");
    Ok(made)
}

/// Words as their bytes, for a buffer.
fn bytes_of(words: &[u32]) -> &[u8] {
    // SAFETY: a `u32` slice is `4 × len` initialized bytes with no padding, and `u8` has no
    // alignment to meet; the bytes borrow the words.
    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) };
    assert_eq!(bytes.len(), words.len() * 4, "four bytes a word");
    assert!(core::ptr::eq(bytes.as_ptr(), words.as_ptr().cast()), "the words themselves");
    bytes
}

/// A library compiled from Metal Shading Language source, with fast math off so that the
/// shaders round as they are written.
fn library(device: Id, source: &str) -> Result<Owned, String> {
    let options = new(b"MTLCompileOptions\0").map_err(|e| format!("options: {e:?}"))?;
    send!(options.id(), b"setFastMathEnabled:\0", false => bool; ());
    let mut error: Id = std::ptr::null_mut();
    let made = send!(device, b"newLibraryWithSource:options:error:\0",
        string(source) => Id, options.id() => Id, &raw mut error => *mut Id; Id);
    let made = Owned::take(made).ok_or_else(|| error_text(error, "the shaders did not compile"));
    assert!(made.is_ok() || !source.is_empty(), "an empty source fails");
    made
}

/// A function of `library` by name.
fn function(library: Id, name: &str) -> Result<Owned, String> {
    let found = send!(library, b"newFunctionWithName:\0", string(name) => Id; Id);
    assert!(!library.is_null(), "a library to look in");
    let found = Owned::take(found).ok_or_else(|| format!("no function {name}"));
    assert!(!name.is_empty(), "a function's name");
    found
}

/// A pipeline of `vertex` and `fragment` into the frame's colour, with `blend`, and the depth
/// when `depth`.
fn pipeline_state(
    device: Id,
    (vertex, fragment): (Id, Id),
    blend: GlBlend,
    depth: bool,
) -> Result<Owned, String> {
    let descriptor = new(b"MTLRenderPipelineDescriptor\0").map_err(|e| format!("{e:?}"))?;
    send!(descriptor.id(), b"setVertexFunction:\0", vertex => Id; ());
    send!(descriptor.id(), b"setFragmentFunction:\0", fragment => Id; ());
    let attachments = send!(descriptor.id(), b"colorAttachments\0"; Id);
    let colour = send!(attachments, b"objectAtIndexedSubscript:\0", 0usize => usize; Id);
    assert!(!colour.is_null(), "a colour attachment to describe");
    send!(colour, b"setPixelFormat:\0", BGRA8 => usize; ());
    if blend != GlBlend::Off {
        let destination = if blend == GlBlend::Alpha { ONE_MINUS_SOURCE_ALPHA } else { ONE };
        send!(colour, b"setBlendingEnabled:\0", true => bool; ());
        send!(colour, b"setSourceRGBBlendFactor:\0", SOURCE_ALPHA => usize; ());
        send!(colour, b"setSourceAlphaBlendFactor:\0", SOURCE_ALPHA => usize; ());
        send!(colour, b"setDestinationRGBBlendFactor:\0", destination => usize; ());
        send!(colour, b"setDestinationAlphaBlendFactor:\0", destination => usize; ());
    }
    if depth {
        send!(descriptor.id(), b"setDepthAttachmentPixelFormat:\0", DEPTH32 => usize; ());
    }
    let mut error: Id = std::ptr::null_mut();
    let made = send!(device, b"newRenderPipelineStateWithDescriptor:error:\0",
        descriptor.id() => Id, &raw mut error => *mut Id; Id);
    let made = Owned::take(made).ok_or_else(|| error_text(error, "no pipeline"));
    assert!(!vertex.is_null() && !fragment.is_null(), "two functions");
    made
}

/// The eight depth states, by `test × 4 + write × 2 + less_equal`: with no test, every
/// fragment passes and none writes, as Direct3D's depth off.
fn depth_states(device: Id) -> Result<Vec<Owned>, Error> {
    let mut states = Vec::with_capacity(8);
    for index in 0..8usize {
        let (test, write, less_equal) = (index & 4 != 0, index & 2 != 0, index & 1 != 0);
        let descriptor = new(b"MTLDepthStencilDescriptor\0")?;
        let compare = match (test, less_equal) {
            (false, _) => ALWAYS,
            (true, true) => LESS_EQUAL,
            (true, false) => LESS,
        };
        send!(descriptor.id(), b"setDepthCompareFunction:\0", compare => usize; ());
        let writes = test && write;
        send!(descriptor.id(), b"setDepthWriteEnabled:\0", writes => bool; ());
        let made = send!(device, b"newDepthStencilStateWithDescriptor:\0", descriptor.id() => Id;
            Id);
        states.push(Owned::take(made).ok_or(Error::System)?);
    }
    assert_eq!(states.len(), 8, "a state a combination");
    assert!(states.iter().all(|s| !s.id().is_null()), "states made");
    Ok(states)
}

/// The twelve samplers, by [`sampler_index`].
fn samplers(device: Id) -> Result<Vec<Owned>, Error> {
    let mut made = Vec::with_capacity(12);
    for (wrap, address) in
        [(GlWrap::Repeat, REPEAT), (GlWrap::Mirror, MIRROR), (GlWrap::Clamp, CLAMP)]
    {
        for (linear, mipmaps) in [(false, false), (false, true), (true, false), (true, true)] {
            let descriptor = new(b"MTLSamplerDescriptor\0")?;
            let filter = usize::from(linear) * LINEAR;
            send!(descriptor.id(), b"setMinFilter:\0", filter => usize; ());
            send!(descriptor.id(), b"setMagFilter:\0", filter => usize; ());
            let mip = if mipmaps { MIP_NEAREST } else { 0 };
            send!(descriptor.id(), b"setMipFilter:\0", mip => usize; ());
            send!(descriptor.id(), b"setSAddressMode:\0", address => usize; ());
            send!(descriptor.id(), b"setTAddressMode:\0", address => usize; ());
            let state =
                send!(device, b"newSamplerStateWithDescriptor:\0", descriptor.id() => Id; Id);
            assert_eq!(
                made.len(),
                sampler_index(GlSampler { wrap, linear, mipmaps, blended: false })
            );
            made.push(Owned::take(state).ok_or(Error::System)?);
        }
    }
    assert_eq!(made.len(), 12, "a sampler a combination");
    Ok(made)
}

/// The presenting quad's shaders: a strip of four corners over the viewport, sampling the frame
/// at the nearest texel.
const PRESENT_SHADERS: &str = "
#include <metal_stdlib>
using namespace metal;
struct Shown { float4 position [[position]]; float2 uv; };
vertex Shown vertex_main(uint id [[vertex_id]]) {
    float2 uv = float2(float(id & 1u), float((id >> 1) & 1u));
    Shown shown;
    shown.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    shown.uv = uv;
    return shown;
}
fragment float4 fragment_main(Shown in [[stage_in]], texture2d<float> frame [[texture(0)]],
                              sampler nearest [[sampler(0)]]) {
    return float4(frame.sample(nearest, in.uv).rgb, 1.0);
}
";

impl Metal {
    /// A device drawing only into its own `width × height` frame, with no window.
    pub fn offscreen(width: u32, height: u32) -> Result<Metal, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        let metal = pooled(|| Metal::made((width, height)))?;
        assert_eq!(metal.size, (width, height), "the frame asked for");
        assert!(metal.surface.is_none(), "no window");
        Ok(metal)
    }

    /// A device on `window`, drawing a `width × height` frame and showing it there with
    /// [`Metal::present`] through a `CAMetalLayer` over the window's view, each frame waiting for
    /// the display's refresh when `vsync`. Call it on the main thread.
    pub fn on_window(
        window: &crate::Window,
        width: u32,
        height: u32,
        vsync: bool,
    ) -> Result<Metal, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        let view = window.inner.content_view();
        let metal = pooled(|| {
            let mut metal = Metal::made((width, height))?;
            metal.surface = Some(metal.surface(view, vsync)?);
            Ok::<Metal, Error>(metal)
        })?;
        assert_eq!(metal.size, (width, height), "the frame asked for");
        assert!(metal.surface.is_some(), "on the window");
        Ok(metal)
    }

    /// The device, its queue, the frame, the depth states, the samplers and a white texel.
    fn made(size: (u32, u32)) -> Result<Metal, Error> {
        // SAFETY: a C function with no arguments; it returns a retained device or null.
        let device = Owned::take(unsafe { MTLCreateSystemDefaultDevice() });
        let device = device.ok_or(Error::Unsupported)?;
        let queue = Owned::take(send!(device.id(), b"newCommandQueue\0"; Id));
        let queue = queue.ok_or(Error::System)?;
        let (colour, depth) = frame(device.id(), size)?;
        let white = texture(device.id(), (RGBA8, SHADER_READ, MANAGED), (1, 1), 1)?;
        replace(white.id(), (0, (0, 0)), (1, 1), &[0xffff_ffff]);
        let white = MetalTexture { texture: white, levels: 1, size: (1, 1) };
        let pipeline = GlPipeline {
            blend: GlBlend::Off,
            depth_test: false,
            depth_write: false,
            less_equal: true,
            cull: GlCull::Off,
            depth_range: (0.0, 1.0),
        };
        let settings = Settings {
            pipeline,
            vertex: [[0.0; 4]; METAL_CONSTANTS_MAX],
            fragment: [[0.0; 4]; METAL_CONSTANTS_MAX],
            counts: (0, 0),
            texture: None,
            sampler: 0,
            map: None,
        };
        let metal = Metal {
            depth_states: depth_states(device.id())?,
            samplers: samplers(device.id())?,
            device,
            queue,
            size,
            colour,
            depth,
            pipelines: Vec::new(),
            white,
            surface: None,
            commands: None,
            encoder: None,
            sent: None,
            presented: None,
            clear: None,
            settings,
            applied: Applied::default(),
            arenas: Default::default(),
            ring: 0,
            list: None,
            vertex_count: 0,
            indices: Vec::new(),
            readback: None,
            wide: Vec::new(),
        };
        assert_eq!(metal.samplers.len(), 12, "every sampler");
        assert_eq!(metal.depth_states.len(), 8, "every depth state");
        Ok(metal)
    }

    /// A `CAMetalLayer` over `view`'s own layer, following its size, with its presenting
    /// pipeline.
    fn surface(&self, view: Id, vsync: bool) -> Result<Surface, Error> {
        let host = send!(view, b"layer\0"; Id);
        let layer = Owned::retain(send!(class(b"CAMetalLayer\0"), b"layer\0"; Id));
        let (Some(layer), false) = (layer, host.is_null()) else { return Err(Error::System) };
        send!(layer.id(), b"setDevice:\0", self.device.id() => Id; ());
        send!(layer.id(), b"setPixelFormat:\0", BGRA8 => usize; ());
        send!(layer.id(), b"setFramebufferOnly:\0", true => bool; ());
        send!(layer.id(), b"setOpaque:\0", true => bool; ());
        send!(layer.id(), b"setDisplaySyncEnabled:\0", vsync => bool; ());
        send!(layer.id(), b"setAutoresizingMask:\0", SIZABLE => u32; ());
        send!(host, b"addSublayer:\0", layer.id() => Id; ());
        let shaders = library(self.device.id(), PRESENT_SHADERS).map_err(|_| Error::System)?;
        let vertex = function(shaders.id(), "vertex_main").map_err(|_| Error::System)?;
        let fragment = function(shaders.id(), "fragment_main").map_err(|_| Error::System)?;
        let functions = (vertex.id(), fragment.id());
        let present = pipeline_state(self.device.id(), functions, GlBlend::Off, false)
            .map_err(|_| Error::System)?;
        assert!(!view.is_null(), "a view to show on");
        assert!(layer.id() != host, "a layer of its own over the view's");
        Ok(Surface { view, layer, shown: (0, 0), present })
    }

    /// Compiles the caller's shaders, Metal Shading Language with the functions `vertex_main`
    /// and `fragment_main`, into the pipelines every draw uses (one a blending). Where the
    /// source has `fragment_alpha` or `fragment_additive`, that blending's pipeline runs it with
    /// the pipeline's blending off: the function blends itself, reading the frame's colour.
    pub fn program(&mut self, source: &str) -> Result<(), String> {
        assert!(source.contains("vertex_main") && source.contains("fragment_main"), "two stages");
        let device = self.device.id();
        let pipelines = pooled(|| {
            let library = library(device, source)?;
            let vertex = function(library.id(), "vertex_main")?;
            let blendings = [
                (GlBlend::Off, "fragment_main"),
                (GlBlend::Alpha, "fragment_alpha"),
                (GlBlend::Additive, "fragment_additive"),
            ];
            let mut made = Vec::with_capacity(blendings.len());
            for (blend, name) in blendings {
                let own = blend != GlBlend::Off && source.contains(name);
                let fragment = function(library.id(), if own { name } else { "fragment_main" })?;
                let fixed = if own { GlBlend::Off } else { blend };
                made.push(pipeline_state(device, (vertex.id(), fragment.id()), fixed, true)?);
            }
            Ok::<Vec<Owned>, String>(made)
        })?;
        self.pipelines = pipelines;
        assert_eq!(self.pipelines.len(), 3, "a pipeline a blending");
        Ok(())
    }

    /// The GPU's name.
    pub fn describe(&self) -> String {
        let name = pooled(|| utf8(send!(self.device.id(), b"name\0"; Id)));
        let described = format!("Metal, {}", name.unwrap_or_else(|| "a GPU".to_owned()));
        assert!(described.starts_with("Metal"), "says what it is");
        described
    }

    pub fn size(&self) -> (u32, u32) {
        assert!(self.size.0 > 0 && self.size.1 > 0, "a frame with pixels");
        assert!(self.size.0 <= 8192 && self.size.1 <= 8192, "a bounded frame");
        self.size
    }

    /// Draws frames of `width × height` from now on (a new resolution): the frame made again.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        if (width, height) == self.size {
            return Ok(());
        }
        pooled(|| self.submit(false));
        let (colour, depth) = pooled(|| frame(self.device.id(), (width, height)))?;
        (self.colour, self.depth, self.size, self.readback) =
            (colour, depth, (width, height), None);
        assert_eq!(self.size, (width, height), "the size asked for");
        assert!(self.encoder.is_none(), "no pass on the old frame");
        Ok(())
    }
}

/// The frame's colour (`BGRA8Unorm`, drawn into and sampled to be shown) and depth textures.
fn frame(device: Id, size: (u32, u32)) -> Result<(Owned, Owned), Error> {
    let colour = texture(device, (BGRA8, SHADER_READ | RENDER_TARGET, PRIVATE), size, 1)?;
    let depth = texture(device, (DEPTH32, RENDER_TARGET, PRIVATE), size, 1)?;
    assert!(colour.id() != depth.id(), "two textures");
    assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
    Ok((colour, depth))
}

/// Replaces rows of level `level` of `texture` from `top`, `width × rows` texels.
fn replace(
    texture: Id,
    (level, (top, _)): (u32, (u32, u32)),
    (width, rows): (u32, u32),
    texels: &[u32],
) {
    assert_eq!(texels.len() as u64, u64::from(width) * u64::from(rows), "the rows' texels");
    assert!(width > 0 && rows > 0, "some texels");
    let region = Region {
        origin: Triple { x: 0, y: top as usize, z: 0 },
        size: Triple { x: width as usize, y: rows as usize, z: 1 },
    };
    send!(texture, b"replaceRegion:mipmapLevel:withBytes:bytesPerRow:\0",
        region => Region, level as usize => usize,
        texels.as_ptr().cast::<c_void>() => *const c_void,
        width as usize * 4 => usize; ());
}

impl Metal {
    /// Uploads a texture: its levels from the full size down, each `width × height` texels of
    /// `0xAARRGGBB`, each level half the one before (rounded down, at least 1).
    pub fn texture(&mut self, levels: &[(u32, u32, &[u32])]) -> Result<MetalTexture, Error> {
        let Some(&(width, height, _)) = levels.first() else { return Err(Error::BadFrame) };
        for (level, (w, h, texels)) in (0u32..).zip(levels) {
            let expected = ((width >> level).max(1), (height >> level).max(1));
            if (*w, *h) != expected || texels.len() as u64 != u64::from(*w) * u64::from(*h) {
                return Err(Error::BadFrame);
            }
        }
        let count = u32::try_from(levels.len()).map_err(|_| Error::BadFrame)?;
        let device = self.device.id();
        let made = pooled(|| {
            let made = texture(device, (RGBA8, SHADER_READ, MANAGED), (width, height), count)?;
            for (level, (w, h, texels)) in (0u32..).zip(levels) {
                replace(made.id(), (level, (0, 0)), (*w, *h), texels);
            }
            Ok::<Owned, Error>(made)
        })?;
        assert!((1..=15).contains(&count), "a mip chain Metal took");
        assert!(width <= TEXTURE_SIDE_MAX && height <= TEXTURE_SIDE_MAX, "a side Metal takes");
        Ok(MetalTexture { texture: made, levels: count, size: (width, height) })
    }

    /// Replaces rows `top..top + rows` of a texture's full-size level with `texels`, `width` a
    /// row. The GPU's work so far is finished first, so that no frame in flight sees the change.
    pub fn replace_rows(
        &mut self,
        texture: &MetalTexture,
        (top, rows): (u32, u32),
        texels: &[u32],
    ) -> Result<(), Error> {
        let (width, height) = texture.size;
        let fits = top.checked_add(rows).is_some_and(|end| end <= height);
        if !fits || texels.len() as u64 != u64::from(width) * u64::from(rows) || rows == 0 {
            return Err(Error::BadFrame);
        }
        pooled(|| {
            self.submit(true);
            replace(texture.texture.id(), (0, (top, 0)), (width, rows), texels);
        });
        assert!(self.commands.is_none(), "nothing in flight");
        assert!(top + rows <= height, "inside the texture");
        Ok(())
    }

    /// Uploads a retained mesh: vertices (nine words each, [`GL_VERTEX_WORDS`]) and indices into
    /// buffers of its own. Fails if an index reaches past the vertices.
    pub fn mesh(&mut self, words: &[u32], indices: &[u16]) -> Result<MetalMesh, Error> {
        let vertex_count =
            u32::try_from(words.len() / GL_VERTEX_WORDS).map_err(|_| Error::BadFrame)?;
        let index_count = u32::try_from(indices.len()).map_err(|_| Error::BadFrame)?;
        if words.len() % GL_VERTEX_WORDS != 0
            || indices.iter().any(|i| u32::from(*i) >= vertex_count)
        {
            return Err(Error::BadFrame);
        }
        let wide: Vec<u32> = indices.iter().map(|i| u32::from(*i)).collect();
        let device = self.device.id();
        let (vertices, indices) = pooled(|| {
            Ok::<_, Error>((buffer(device, bytes_of(words))?, buffer(device, bytes_of(&wide))?))
        })?;
        let mesh = MetalMesh { vertices, indices, vertex_count, index_count };
        assert_eq!(wide.len(), mesh.index_count as usize, "every index kept");
        assert!(mesh.vertices.id() != mesh.indices.id(), "two buffers");
        Ok(mesh)
    }

    /// Starts a frame: whatever was left of the last is sent on, and its lists' buffer kept
    /// until it finishes, while this frame writes into the next in the ring (waiting first for
    /// the frame that used it last, which is long done but for a GPU far behind).
    pub fn begin(&mut self) {
        pooled(|| {
            self.submit(false);
            let sent = self.sent.as_ref().and_then(|sent| Owned::retain(sent.id()));
            self.arenas[self.ring].fence = sent;
            self.ring = (self.ring + 1) % RING;
            if let Some(fence) = self.arenas[self.ring].fence.take() {
                send!(fence.id(), b"waitUntilCompleted\0"; ());
            }
            self.arenas[self.ring].used = 0;
        });
        assert!(self.ring < RING, "a buffer of the ring");
        assert!(self.encoder.is_none() && self.commands.is_none(), "a fresh frame");
        assert!(self.size.0 > 0, "a frame with pixels");
    }

    /// Clears the frame to `colour` (`0x00RRGGBB`) and the depth to `depth`: the pass open now
    /// ends, and the next starts by clearing.
    pub fn clear(&mut self, colour: u32, depth: f32) {
        assert!((0.0..=1.0).contains(&depth), "a depth in the range");
        assert!(colour >> 24 == 0, "frames keep no alpha");
        pooled(|| self.end_pass());
        self.clear = Some((colour, depth));
    }

    /// Sets blending, depth and culling for the draws that follow.
    pub fn pipeline(&mut self, pipeline: &GlPipeline) {
        assert!(pipeline.depth_range.0 <= pipeline.depth_range.1, "a range upward");
        assert!(!pipeline.depth_write || pipeline.depth_test, "writes only when testing");
        self.settings.pipeline = *pipeline;
    }

    /// Sets the vertex and the fragment stage's constants (`buffer(1)` of the vertex function,
    /// `buffer(0)` of the fragment function) for the draws that follow.
    pub fn constants(&mut self, vertex: &[[f32; 4]], fragment: &[[f32; 4]]) {
        assert!(vertex.len() <= METAL_CONSTANTS_MAX, "constants passed inline");
        assert!(fragment.len() <= METAL_CONSTANTS_MAX, "constants passed inline");
        self.settings.vertex[..vertex.len()].copy_from_slice(vertex);
        self.settings.fragment[..fragment.len()].copy_from_slice(fragment);
        self.settings.counts = (vertex.len(), fragment.len());
        self.applied.constants = false;
    }

    /// Binds `texture` (none: a white texel) to the fragment function's `texture(0)`, sampled
    /// by `sampler` (`sampler(0)`).
    pub fn bind_texture(&mut self, texture: Option<&MetalTexture>, sampler: GlSampler) {
        let id = texture.map_or(self.white.texture.id(), |t| t.texture.id());
        let mipmaps = sampler.mipmaps && texture.is_some_and(|t| t.levels > 1);
        let index = sampler_index(GlSampler { mipmaps, ..sampler });
        let same = self.settings.texture.as_ref().is_some_and(|t| t.id() == id);
        if !same || self.settings.sampler != index {
            self.settings.texture = Owned::retain(id);
            self.settings.sampler = index;
            self.applied.texture = false;
        }
        assert!(self.settings.texture.is_some(), "a texture bound");
        assert!(index < self.samplers.len(), "a sampler made");
    }

    /// Binds `texture` to the vertex function's `texture(0)`, sampled at the nearest texel and
    /// clamped (`sampler(0)`), for it to read a map from (the fog of war's light).
    pub fn bind_map(&mut self, texture: &MetalTexture) {
        let id = texture.texture.id();
        if self.settings.map.as_ref().is_none_or(|m| m.id() != id) {
            self.settings.map = Owned::retain(id);
            self.applied.map = false;
        }
        assert!(self.settings.map.is_some(), "a map bound");
        assert!(texture.levels >= 1, "with a level");
    }

    /// Uploads the vertices (nine words each) and indices the next draws use, replacing the
    /// last: written after the frame's earlier lists in this frame's buffer of the ring, so that
    /// draws already recorded keep theirs.
    pub fn upload(&mut self, words: &[u32], indices: &[u16]) {
        assert_eq!(words.len() % GL_VERTEX_WORDS, 0, "whole vertices");
        let mut wide = std::mem::take(&mut self.wide);
        wide.clear();
        wide.extend(indices.iter().map(|i| u32::from(*i)));
        let device = self.device.id();
        let (vertices, indexes) = (bytes_of(words), bytes_of(&wide));
        let arena = &mut self.arenas[self.ring];
        let made = pooled(|| {
            let (buffer, at) = arena.reserve(device, vertices.len())?;
            write(buffer, at, vertices)?;
            let (same, index_at) = arena.reserve(device, indexes.len())?;
            write(same, index_at, indexes)?;
            // A buffer replaced between the two holds the vertices no longer: both again.
            if same != buffer {
                let (again, at) = arena.reserve(device, vertices.len())?;
                if again != same {
                    return Err(Error::System);
                }
                write(again, at, vertices)?;
                return Ok::<_, Error>((again, at, index_at));
            }
            Ok((buffer, at, index_at))
        });
        self.wide = wide;
        self.list = made.ok();
        self.applied.buffer = None;
        self.applied.next = None;
        self.applied.indices = None;
        let vertex_count = u32::try_from(words.len() / GL_VERTEX_WORDS).expect("a frame's");
        self.vertex_count = if self.list.is_some() { vertex_count } else { 0 };
        self.indices.clear();
        self.indices.extend_from_slice(indices);
        assert_eq!(self.indices.len(), indices.len(), "the copy to check draws against");
        assert!(self.list.is_some() || self.vertex_count == 0, "nothing drawn from a failure");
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
        if end > self.vertex_count || count == 0 || self.pipelines.is_empty() {
            return Err(Error::BadFrame);
        }
        if let Some((index_first, index_count)) = indices {
            let range = index_first as usize..index_first as usize + index_count as usize;
            let within = self.indices.get(range).ok_or(Error::BadFrame)?;
            if within.iter().any(|i| u32::from(*i) >= count) || index_count == 0 {
                return Err(Error::BadFrame);
            }
        }
        let kind = match primitive {
            GlPrimitive::Triangles => TRIANGLE,
            GlPrimitive::Lines => LINE,
            GlPrimitive::Points => POINT,
        };
        let Some((buffer, vertex_at, index_at)) = self.list else { return Err(Error::BadFrame) };
        pooled(|| {
            let encoder = self.apply();
            self.vertex_buffer(encoder, buffer, vertex_at + first as usize * VERTEX_BYTES);
            // The vertex function reads the indices itself, to know each triangle's corners.
            self.index_buffer(encoder, (buffer, index_at), indices.is_some());
            let (start, length) = indices.unwrap_or((0, count));
            send!(encoder, b"drawPrimitives:vertexStart:vertexCount:\0",
                kind => usize, start as usize => usize, length as usize => usize; ());
        });
        assert!(end <= self.vertex_count, "inside the uploaded vertices");
        assert!(self.encoder.is_some(), "drawn in a pass");
        Ok(())
    }

    /// Draws triangles from a retained mesh: its indices `first..first + count`. Fails, drawing
    /// nothing, if they reach past what the mesh holds (its indices were checked at upload).
    /// With `next`, the mesh is drawn between its frame and `next`'s (the same vertices in the
    /// next frame), the vertex function moving each vertex by the tween's fraction.
    pub fn draw_mesh(
        &mut self,
        mesh: &MetalMesh,
        next: Option<&MetalMesh>,
        (first, count): (u32, u32),
    ) -> Result<(), Error> {
        let end = first.checked_add(count).ok_or(Error::BadFrame)?;
        if end > mesh.index_count || count == 0 || count % 3 != 0 || self.pipelines.is_empty() {
            return Err(Error::BadFrame);
        }
        if next.is_some_and(|n| n.vertex_count != mesh.vertex_count) {
            return Err(Error::BadFrame);
        }
        pooled(|| {
            let encoder = self.apply();
            self.vertex_buffer(encoder, mesh.vertices.id(), 0);
            if let Some(next) = next {
                self.next_buffer(encoder, next.vertices.id(), 0);
            }
            self.index_buffer(encoder, (mesh.indices.id(), 0), true);
            send!(encoder, b"drawPrimitives:vertexStart:vertexCount:\0",
                TRIANGLE => usize, first as usize => usize, count as usize => usize; ());
        });
        assert!(end <= mesh.index_count, "inside the mesh's indices");
        assert!(mesh.vertex_count > 0, "a mesh with vertices");
        Ok(())
    }

    /// Points the vertex function's `buffer(3)` at the indices in `buffer` from byte `offset`,
    /// and tells it in `buffer(4)` whether the draw goes by those indices (1) or takes its
    /// vertices in order (0).
    fn index_buffer(&mut self, encoder: Id, (buffer, offset): (Id, usize), indexed: bool) {
        assert!(!buffer.is_null(), "an index buffer");
        assert!(offset % 4 == 0, "whole indices");
        if self.applied.indices != Some((buffer, offset)) {
            send!(encoder, b"setVertexBuffer:offset:atIndex:\0",
                buffer => Id, offset => usize, 3usize => usize; ());
            self.applied.indices = Some((buffer, offset));
        }
        let flag = u32::from(indexed);
        send!(encoder, b"setVertexBytes:length:atIndex:\0",
            (&raw const flag).cast::<c_void>() => *const c_void,
            4usize => usize, 4usize => usize; ());
        assert!(flag <= 1, "a flag");
    }

    /// Points the vertex function's `buffer(2)`, the next frame's vertices, at `buffer` from
    /// byte `offset`, unless it is.
    fn next_buffer(&mut self, encoder: Id, buffer: Id, offset: usize) {
        assert!(!buffer.is_null(), "a vertex buffer");
        assert!(offset % 4 == 0, "an aligned offset");
        if self.applied.next == Some((buffer, offset)) {
            return;
        }
        send!(encoder, b"setVertexBuffer:offset:atIndex:\0",
            buffer => Id, offset => usize, 2usize => usize; ());
        self.applied.next = Some((buffer, offset));
    }

    /// Points the vertex function's `buffer(0)` at `buffer` from byte `offset`, unless it is,
    /// and the next frame's `buffer(2)` at the same vertices.
    fn vertex_buffer(&mut self, encoder: Id, buffer: Id, offset: usize) {
        assert!(!buffer.is_null(), "a vertex buffer");
        assert!(offset % 4 == 0, "an aligned offset");
        self.next_buffer(encoder, buffer, offset);
        if self.applied.buffer == Some((buffer, offset)) {
            return;
        }
        if self.applied.buffer.is_some_and(|(b, _)| b == buffer) {
            send!(encoder, b"setVertexBufferOffset:atIndex:\0",
                offset => usize, 0usize => usize; ());
        } else {
            send!(encoder, b"setVertexBuffer:offset:atIndex:\0",
                buffer => Id, offset => usize, 0usize => usize; ());
        }
        self.applied.buffer = Some((buffer, offset));
    }
}

impl Metal {
    /// The command buffer being filled, made if there is none.
    fn command_buffer(&mut self) -> Id {
        assert!(self.encoder.is_none() || self.commands.is_some(), "a pass is in a buffer");
        if self.commands.is_none() {
            let made = Owned::retain(send!(self.queue.id(), b"commandBuffer\0"; Id));
            self.commands = Some(made.expect("a queue gives command buffers"));
        }
        let commands = self.commands.as_ref().map(Owned::id).expect("made above");
        assert!(!commands.is_null(), "a command buffer");
        commands
    }

    /// The open pass into the frame, started if there is none: clearing if a clear was asked
    /// for, else keeping what the frame holds.
    fn encoder(&mut self) -> Id {
        if let Some(encoder) = &self.encoder {
            return encoder.id();
        }
        let commands = self.command_buffer();
        let pass = send!(class(b"MTLRenderPassDescriptor\0"), b"renderPassDescriptor\0"; Id);
        let colours = send!(pass, b"colorAttachments\0"; Id);
        let colour = send!(colours, b"objectAtIndexedSubscript:\0", 0usize => usize; Id);
        let depth = send!(pass, b"depthAttachment\0"; Id);
        send!(colour, b"setTexture:\0", self.colour.id() => Id; ());
        send!(depth, b"setTexture:\0", self.depth.id() => Id; ());
        send!(colour, b"setStoreAction:\0", STORE => usize; ());
        send!(depth, b"setStoreAction:\0", STORE => usize; ());
        let load = if self.clear.is_some() { CLEAR } else { LOAD };
        send!(colour, b"setLoadAction:\0", load => usize; ());
        send!(depth, b"setLoadAction:\0", load => usize; ());
        if let Some((rgb, value)) = self.clear.take() {
            assert!(rgb >> 24 == 0, "frames keep no alpha");
            let channel = |shift: u32| f64::from(rgb >> shift & 0xff) / 255.0;
            let cleared =
                ClearColour { red: channel(16), green: channel(8), blue: channel(0), alpha: 1.0 };
            send!(colour, b"setClearColor:\0", cleared => ClearColour; ());
            send!(depth, b"setClearDepth:\0", f64::from(value) => f64; ());
        }
        let made = send!(commands, b"renderCommandEncoderWithDescriptor:\0", pass => Id; Id);
        let encoder = Owned::retain(made).expect("a pass into the frame");
        // What winds counter-clockwise on screen faces the viewer, so culling the back drops
        // what is clockwise on screen, as Direct3D's default.
        send!(encoder.id(), b"setFrontFacingWinding:\0", COUNTER_CLOCKWISE => usize; ());
        let id = encoder.id();
        (self.encoder, self.applied) = (Some(encoder), Applied::default());
        assert!(self.commands.is_some(), "a pass inside a command buffer");
        assert!(self.clear.is_none(), "the clear taken by the pass");
        id
    }

    /// Ends the open pass, if any.
    fn end_pass(&mut self) {
        assert!(self.encoder.is_none() || self.commands.is_some(), "a pass is in a buffer");
        if let Some(encoder) = self.encoder.take() {
            send!(encoder.id(), b"endEncoding\0"; ());
        }
        assert!(self.encoder.is_none(), "no pass open");
    }

    /// Sends the frame's commands so far to the GPU (a clear asked for and not yet drawn over
    /// made first), and when `wait`, waits until the GPU has finished everything sent.
    fn submit(&mut self, wait: bool) {
        if self.clear.is_some() {
            self.encoder();
        }
        self.end_pass();
        if let Some(commands) = self.commands.take() {
            send!(commands.id(), b"commit\0"; ());
            self.sent = Some(commands);
        }
        if let (true, Some(sent)) = (wait, &self.sent) {
            send!(sent.id(), b"waitUntilCompleted\0"; ());
        }
        assert!(self.commands.is_none() && self.encoder.is_none(), "everything sent");
        assert!(self.clear.is_none(), "the clear made");
    }

    /// The open pass, with every setting the draws use handed to it (those that changed).
    fn apply(&mut self) -> Id {
        let encoder = self.encoder();
        let settings = &self.settings;
        let pipeline = settings.pipeline;
        let blend = match pipeline.blend {
            GlBlend::Off => 0,
            GlBlend::Alpha => 1,
            GlBlend::Additive => 2,
        };
        if self.applied.pipeline != Some(blend) {
            let state = self.pipelines[blend].id();
            send!(encoder, b"setRenderPipelineState:\0", state => Id; ());
        }
        let depth = usize::from(pipeline.depth_test) * 4
            + usize::from(pipeline.depth_write) * 2
            + usize::from(pipeline.less_equal);
        if self.applied.depth != Some(depth) {
            let state = self.depth_states[depth].id();
            send!(encoder, b"setDepthStencilState:\0", state => Id; ());
        }
        let cull = match pipeline.cull {
            GlCull::Off => CULL_NONE,
            GlCull::Clockwise => CULL_BACK,
            GlCull::CounterClockwise => CULL_FRONT,
        };
        if self.applied.cull != Some(cull) {
            send!(encoder, b"setCullMode:\0", cull => usize; ());
        }
        let range = (pipeline.depth_range.0.to_bits(), pipeline.depth_range.1.to_bits());
        if self.applied.range != Some(range) {
            self.viewport(encoder, pipeline.depth_range);
        }
        self.bind(encoder);
        self.applied.pipeline = Some(blend);
        (self.applied.depth, self.applied.cull, self.applied.range) =
            (Some(depth), Some(cull), Some(range));
        assert!(blend < self.pipelines.len(), "a pipeline made");
        assert!(depth < self.depth_states.len(), "a depth state made");
        encoder
    }

    /// The whole frame as the viewport, with the depth range `(near, far)`.
    fn viewport(&self, encoder: Id, (near, far): (f32, f32)) {
        assert!(near <= far, "a range upward");
        assert!((0.0..=1.0).contains(&far), "a range inside 0 to 1");
        let viewport = Viewport {
            x: 0.0,
            y: 0.0,
            width: f64::from(self.size.0),
            height: f64::from(self.size.1),
            near: f64::from(near),
            far: f64::from(far),
        };
        send!(encoder, b"setViewport:\0", viewport => Viewport; ());
    }

    /// Hands the constants, the texture and the map to the pass, those that changed.
    fn bind(&mut self, encoder: Id) {
        let settings = &self.settings;
        if !self.applied.constants {
            let (vertex, fragment) = settings.counts;
            let (vertex, fragment) =
                (&settings.vertex[..vertex.max(1)], &settings.fragment[..fragment.max(1)]);
            send!(encoder, b"setVertexBytes:length:atIndex:\0",
                vertex.as_ptr().cast::<c_void>() => *const c_void, vertex.len() * 16 => usize,
                1usize => usize; ());
            send!(encoder, b"setFragmentBytes:length:atIndex:\0",
                fragment.as_ptr().cast::<c_void>() => *const c_void, fragment.len() * 16 => usize,
                0usize => usize; ());
            // The vertex constants too, as the fragment function's `buffer(1)`: a fragment
            // function that clips its triangle itself maps the corners to pixels and fogs them.
            send!(encoder, b"setFragmentBytes:length:atIndex:\0",
                vertex.as_ptr().cast::<c_void>() => *const c_void, vertex.len() * 16 => usize,
                1usize => usize; ());
        }
        if !self.applied.texture {
            let texture = settings.texture.as_ref().map_or(self.white.texture.id(), Owned::id);
            let sampler = self.samplers[settings.sampler].id();
            send!(encoder, b"setFragmentTexture:atIndex:\0", texture => Id, 0usize => usize; ());
            send!(encoder, b"setFragmentSamplerState:atIndex:\0", sampler => Id, 0usize => usize;
                ());
        }
        if !self.applied.map {
            let map = settings.map.as_ref().map_or(self.white.texture.id(), Owned::id);
            let nearest = self.samplers[sampler_index(GlSampler {
                wrap: GlWrap::Clamp,
                linear: false,
                mipmaps: false,
                blended: false,
            })]
            .id();
            send!(encoder, b"setVertexTexture:atIndex:\0", map => Id, 0usize => usize; ());
            send!(encoder, b"setVertexSamplerState:atIndex:\0", nearest => Id, 0usize => usize; ());
        }
        (self.applied.constants, self.applied.texture, self.applied.map) = (true, true, true);
        assert!(self.encoder.is_some(), "handed to an open pass");
        assert!(self.settings.sampler < self.samplers.len(), "a sampler made");
    }

    /// Waits until everything drawn so far is finished.
    pub fn finish(&mut self) {
        pooled(|| self.submit(true));
        assert!(self.commands.is_none(), "everything sent");
        assert!(self.encoder.is_none(), "no pass open");
    }

    /// Shows the finished frame on the window, scaled with the nearest pixel to the largest
    /// place in the view's pixels that keeps its aspect, centred on black ([`crate::fit`]), as
    /// one quad drawn from the frame into the layer's next drawable, and sends the frame. With
    /// no window it sends the frame and waits for the one before it to finish, as a window's
    /// drawables keep a frame in flight, so that whoever times frames times the GPU's work too.
    /// So it does while none of the window can be seen: a layer may then keep whoever asks for a
    /// drawable waiting (up to a second, its documented limit), and a network game with it.
    pub fn present(&mut self) -> Result<(), Error> {
        let unseen = |surface: &Surface| {
            pooled(|| crate::macos::is_hidden(send!(surface.view, b"window\0"; Id)))
        };
        if self.surface.as_ref().is_none_or(unseen) {
            pooled(|| {
                self.submit(false);
                let sent = self.sent.as_ref().and_then(|sent| Owned::retain(sent.id()));
                if let Some(last) = std::mem::replace(&mut self.presented, sent) {
                    send!(last.id(), b"waitUntilCompleted\0"; ());
                }
            });
            assert!(self.commands.is_none(), "the frame sent");
            assert!(self.presented.is_some() || self.sent.is_none(), "this frame kept");
            return Ok(());
        }
        let shown = pooled(|| {
            if self.clear.is_some() {
                self.encoder();
            }
            self.end_pass();
            let commands = self.command_buffer();
            let shown = self.show(commands);
            self.submit(false);
            shown
        });
        assert!(self.commands.is_none(), "the frame sent");
        assert!(self.surface.is_some(), "shown on the window");
        shown
    }

    /// Records the presenting quad into `commands`, into the layer's next drawable, and its
    /// presentation. A frame with no drawable to spare is not shown.
    fn show(&mut self, commands: Id) -> Result<(), Error> {
        let surface = self.surface.as_mut().expect("shown on a window");
        let points = send!(surface.view, b"bounds\0"; Rect);
        let pixels = send!(surface.view, b"convertRectToBacking:\0", points => Rect; Rect);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a view")]
        let view =
            (pixels.size.x.clamp(1.0, 32_768.0) as u32, pixels.size.y.clamp(1.0, 32_768.0) as u32);
        if view != surface.shown {
            // The layer follows its host's size; its drawable is the view's pixels, so the frame
            // is scaled to the screen's pixels in one step.
            send!(class(b"CATransaction\0"), b"begin\0"; ());
            send!(class(b"CATransaction\0"), b"setDisableActions:\0", true => bool; ());
            send!(surface.layer.id(), b"setFrame:\0", points => Rect; ());
            let scale = if points.size.x > 0.0 { pixels.size.x / points.size.x } else { 1.0 };
            send!(surface.layer.id(), b"setContentsScale:\0", scale => f64; ());
            let size = Size { width: f64::from(view.0), height: f64::from(view.1) };
            send!(surface.layer.id(), b"setDrawableSize:\0", size => Size; ());
            send!(class(b"CATransaction\0"), b"commit\0"; ());
            surface.shown = view;
        }
        let drawable = send!(surface.layer.id(), b"nextDrawable\0"; Id);
        if drawable.is_null() {
            return Err(Error::System);
        }
        let target = send!(drawable, b"texture\0"; Id);
        assert!(!target.is_null(), "a drawable has a texture");
        let pass = send!(class(b"MTLRenderPassDescriptor\0"), b"renderPassDescriptor\0"; Id);
        let colours = send!(pass, b"colorAttachments\0"; Id);
        let colour = send!(colours, b"objectAtIndexedSubscript:\0", 0usize => usize; Id);
        send!(colour, b"setTexture:\0", target => Id; ());
        send!(colour, b"setLoadAction:\0", CLEAR => usize; ());
        send!(colour, b"setStoreAction:\0", STORE => usize; ());
        let black = ClearColour { red: 0.0, green: 0.0, blue: 0.0, alpha: 1.0 };
        send!(colour, b"setClearColor:\0", black => ClearColour; ());
        let encoder = send!(commands, b"renderCommandEncoderWithDescriptor:\0", pass => Id; Id);
        let (x, y, width, height) =
            crate::fit(self.size, (f64::from(view.0), f64::from(view.1))).pixels(self.size);
        let fitted = Viewport {
            x: f64::from(x),
            y: f64::from(y),
            width: f64::from(width.max(1)),
            height: f64::from(height.max(1)),
            near: 0.0,
            far: 1.0,
        };
        let nearest = self.samplers[sampler_index(GlSampler {
            wrap: GlWrap::Clamp,
            linear: false,
            mipmaps: false,
            blended: false,
        })]
        .id();
        send!(encoder, b"setRenderPipelineState:\0", surface.present.id() => Id; ());
        send!(encoder, b"setViewport:\0", fitted => Viewport; ());
        let colour = self.colour.id();
        send!(encoder, b"setFragmentTexture:atIndex:\0", colour => Id, 0usize => usize; ());
        send!(encoder, b"setFragmentSamplerState:atIndex:\0", nearest => Id, 0usize => usize; ());
        send!(encoder, b"drawPrimitives:vertexStart:vertexCount:\0",
            TRIANGLE_STRIP => usize, 0usize => usize, 4usize => usize; ());
        send!(encoder, b"endEncoding\0"; ());
        send!(commands, b"presentDrawable:\0", drawable => Id; ());
        assert!(x + width <= view.0 + 1 && y + height <= view.1 + 1, "inside the view");
        Ok(())
    }

    /// Reads the frame back into `pixels`, row by row from the top, each `0x00RRGGBB`: the frame
    /// copied into a shared buffer on the GPU, waited for, and taken from there.
    pub fn read(&mut self, pixels: &mut [u32]) -> Result<(), Error> {
        let (width, height) = self.size;
        let count = u64::from(width) * u64::from(height);
        if pixels.len() as u64 != count {
            return Err(Error::BadFrame);
        }
        let bytes = width as usize * height as usize * 4;
        pooled(|| {
            if self.readback.is_none() {
                let made = send!(self.device.id(), b"newBufferWithLength:options:\0",
                    bytes => usize, 0usize => usize; Id);
                self.readback = Some(Owned::take(made).ok_or(Error::System)?);
            }
            if self.clear.is_some() {
                self.encoder();
            }
            self.end_pass();
            let commands = self.command_buffer();
            let readback = self.readback.as_ref().map(Owned::id).expect("made above");
            let blit = send!(commands, b"blitCommandEncoder\0"; Id);
            let (origin, size) = (
                Triple { x: 0, y: 0, z: 0 },
                Triple { x: width as usize, y: height as usize, z: 1 },
            );
            send!(blit, b"copyFromTexture:sourceSlice:sourceLevel:sourceOrigin:sourceSize:toBuffer:destinationOffset:destinationBytesPerRow:destinationBytesPerImage:\0",
                self.colour.id() => Id, 0usize => usize, 0usize => usize, origin => Triple,
                size => Triple, readback => Id, 0usize => usize, width as usize * 4 => usize,
                bytes => usize; ());
            send!(blit, b"endEncoding\0"; ());
            self.submit(true);
            let contents = send!(readback, b"contents\0"; *mut c_void);
            if contents.is_null() || !contents.cast::<u32>().is_aligned() {
                return Err(Error::System);
            }
            // SAFETY: the buffer is shared memory of `bytes` bytes, `width × height` words,
            // aligned (checked), which the GPU finished writing (waited for above) and nothing
            // else touches while this borrow lives.
            let words = unsafe { std::slice::from_raw_parts(contents.cast::<u32>(), pixels.len()) };
            for (pixel, word) in pixels.iter_mut().zip(words) {
                *pixel = word & 0x00ff_ffff;
            }
            Ok(())
        })?;
        assert!(pixels.iter().all(|p| p >> 24 == 0), "frame pixels keep no alpha");
        assert!(self.commands.is_none(), "the copy finished");
        Ok(())
    }
}

impl Drop for Metal {
    fn drop(&mut self) {
        pooled(|| {
            self.submit(true);
            if let Some(surface) = &self.surface {
                send!(surface.layer.id(), b"removeFromSuperlayer\0"; ());
            }
        });
        assert!(self.encoder.is_none(), "no pass left open");
        assert!(self.commands.is_none(), "everything sent before letting go");
    }
}
