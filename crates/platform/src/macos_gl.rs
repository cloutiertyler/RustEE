//! OpenGL contexts on macOS: an `NSOpenGLPixelFormat` and an `NSOpenGLContext` through the
//! Objective-C runtime, OpenGL 3.2 core where the system has it and legacy 2.1 otherwise, and
//! the entry points looked up in `OpenGL.framework` with `dlsym`. Apple deprecated OpenGL in
//! macOS 10.14 but still ships it, on Apple silicon too; Metal comes later.

use crate::Error;
use crate::gl::{GlProfile, Surface};
use crate::macos::{Id, Rect, Sel, class, objc_msgSend, pooled, send};
use std::ffi::{c_char, c_void};

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const OPENGL: &[u8] = b"/System/Library/Frameworks/OpenGL.framework/OpenGL\0";
/// `RTLD_LAZY | RTLD_LOCAL`.
const OPEN_MODE: i32 = 1 | 4;
/// `NSOpenGLPixelFormatAttribute` values.
const DOUBLE_BUFFER: u32 = 5;
const COLOUR_SIZE: u32 = 8;
const ALPHA_SIZE: u32 = 11;
const DEPTH_SIZE: u32 = 12;
const ACCELERATED: u32 = 73;
const PROFILE: u32 = 99;
const PROFILE_LEGACY: u32 = 0x1000;
const PROFILE_CORE_3_2: u32 = 0x3200;
/// `NSOpenGLContextParameterSwapInterval`: 1 shows each frame at the display's next refresh
/// (vertical sync), 0 at once.
const SWAP_INTERVAL: i64 = 222;

/// An `NSOpenGLContext`, on a window's view or on none.
pub(crate) struct MacSurface {
    context: Id,
    view: Option<Id>,
}

impl Surface for MacSurface {
    fn make_current(&self) {
        assert!(!self.context.is_null(), "a context");
        assert!(self.view.is_none_or(|v| !v.is_null()), "a live view, if any");
        send!(self.context, b"makeCurrentContext\0"; ());
    }

    fn flush(&self) {
        assert!(!self.context.is_null(), "a context");
        assert!(self.view.is_some(), "only a context on a window shows anything");
        pooled(|| send!(self.context, b"flushBuffer\0"; ()));
    }

    fn window_size(&self) -> Option<(u32, u32)> {
        let view = self.view?;
        let bounds = pooled(|| {
            // The view's size can change (full screen): the context follows it. Its drawable
            // is the view's backing pixels (two a point on Retina), so the frame is scaled to
            // the screen's pixels in one step, never drawn at points and scaled up again.
            send!(self.context, b"update\0"; ());
            let points = send!(view, b"bounds\0"; Rect);
            send!(view, b"convertRectToBacking:\0", points => Rect; Rect)
        });
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a view's points"
        )]
        let size = (bounds.size.x.max(1.0) as u32, bounds.size.y.max(1.0) as u32);
        assert!(size.0 > 0 && size.1 > 0, "a view with pixels");
        Some(size)
    }
}

impl Drop for MacSurface {
    fn drop(&mut self) {
        assert!(!self.context.is_null(), "a context to release");
        pooled(|| {
            send!(class(b"NSOpenGLContext\0"), b"clearCurrentContext\0"; ());
            if self.view.is_some() {
                send!(self.context, b"clearDrawable\0"; ());
            }
            send!(self.context, b"release\0"; ());
        });
    }
}

/// A context, its profile, and a lookup of OpenGL's entry points (by NUL-terminated name).
pub(crate) type Made<L> = (MacSurface, GlProfile, L);

/// A context (on `view`, if given, showing frames at the display's refresh when `vsync`), its
/// profile, and a lookup of OpenGL's entry points.
pub(crate) fn context(
    view: Option<Id>,
    vsync: bool,
) -> Result<Made<impl Fn(&[u8]) -> *const c_void>, Error> {
    assert!(view.is_some() || !vsync, "only a window's frames wait for the display");
    // SAFETY: the path is NUL-terminated; `dlopen` only reads it.
    let library = unsafe { dlopen(OPENGL.as_ptr().cast(), OPEN_MODE) };
    if library.is_null() {
        return Err(Error::Unsupported);
    }
    let lookup = move |name: &[u8]| -> *const c_void {
        assert_eq!(name.last(), Some(&0), "names are NUL-terminated");
        // SAFETY: the library handle is live (never closed) and the name NUL-terminated.
        unsafe { dlsym(library, name.as_ptr().cast()) }.cast_const()
    };
    for (profile, version) in
        [(GlProfile::Core32, PROFILE_CORE_3_2), (GlProfile::Legacy21, PROFILE_LEGACY)]
    {
        if let Some(context) = pooled(|| made(version, view, vsync)) {
            let surface = MacSurface { context, view };
            assert!(!surface.context.is_null(), "a context made");
            surface.make_current();
            return Ok((surface, profile, lookup));
        }
    }
    Err(Error::System)
}

/// An accelerated context of profile `version`, on `view` if given, with vertical sync when
/// `vsync`; none if the system has no such pixel format.
fn made(version: u32, view: Option<Id>, vsync: bool) -> Option<Id> {
    let buffering = if view.is_some() { DOUBLE_BUFFER } else { 0 };
    let attributes: [u32; 11] = [
        PROFILE,
        version,
        COLOUR_SIZE,
        24,
        ALPHA_SIZE,
        8,
        DEPTH_SIZE,
        24,
        ACCELERATED,
        buffering,
        0,
    ];
    assert_eq!(attributes.last(), Some(&0), "the list ends with 0");
    let allocated = send!(class(b"NSOpenGLPixelFormat\0"), b"alloc\0"; Id);
    let format = send!(allocated, b"initWithAttributes:\0", attributes.as_ptr() => *const u32; Id);
    if format.is_null() {
        return None;
    }
    let allocated = send!(class(b"NSOpenGLContext\0"), b"alloc\0"; Id);
    let context = send!(allocated, b"initWithFormat:shareContext:\0",
        format => Id, std::ptr::null_mut::<c_void>() => Id; Id);
    send!(format, b"release\0"; ());
    if context.is_null() {
        return None;
    }
    if let Some(view) = view {
        send!(view, b"setWantsBestResolutionOpenGLSurface:\0", true => bool; ());
        send!(context, b"setView:\0", view => Id; ());
    }
    let interval = i32::from(vsync);
    assert!(interval == 0 || interval == 1, "at once, or at each refresh");
    send!(context, b"setValues:forParameter:\0",
        &raw const interval => *const i32, SWAP_INTERVAL => i64; ());
    assert!(!context.is_null(), "a context made");
    Some(context)
}
