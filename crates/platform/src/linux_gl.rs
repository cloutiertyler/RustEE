//! OpenGL contexts on Linux (GLX, `libGL.so.1`, opened at run time as Xlib is): a frame buffer
//! configuration that draws to the window's own visual, an OpenGL 3.2 core context made with
//! `glXCreateContextAttribsARB` where the server offers it (a legacy context otherwise), on a
//! `GLXWindow` of the game's window, or on a small pbuffer of a display connection of its own when
//! there is no window. Entry points come from `glXGetProcAddressARB`, which with the vendor
//! neutral `libGL` answers for every OpenGL function, and from the library itself otherwise.
//!
//! Run under Xvfb with Mesa's llvmpipe in the Ubuntu virtual machine (`notes/platform.md` 7.10).

use crate::Error;
use crate::gl::{GlProfile, Surface};
use crate::linux::{functions, library};
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

type Display = *mut c_void;
type Id = u64;
type Config = *mut c_void;
type Context = *mut c_void;
type ErrorHandler = unsafe extern "C" fn(Display, *mut c_void) -> i32;

functions!(Xlib {
    open = c"XOpenDisplay": (*const c_char) -> Display;
    close = c"XCloseDisplay": (Display) -> i32;
    screen = c"XDefaultScreen": (Display) -> i32;
    visual = c"XDefaultVisual": (Display, i32) -> *mut c_void;
    visual_id = c"XVisualIDFromVisual": (*mut c_void) -> Id;
    sync = c"XSync": (Display, i32) -> i32;
    on_error = c"XSetErrorHandler": (Option<ErrorHandler>) -> Option<ErrorHandler>;
    geometry = c"XGetGeometry": (Display, Id, *mut Id, *mut i32, *mut i32, *mut u32, *mut u32,
        *mut u32, *mut u32) -> i32;
    free = c"XFree": (*mut c_void) -> i32;
});

functions!(Glx {
    extensions = c"glXQueryExtensionsString": (Display, i32) -> *const c_char;
    choose = c"glXChooseFBConfig": (Display, i32, *const i32, *mut i32) -> *mut Config;
    attribute = c"glXGetFBConfigAttrib": (Display, Config, i32, *mut i32) -> i32;
    new_context = c"glXCreateNewContext": (Display, Config, i32, Context, i32) -> Context;
    destroy_context = c"glXDestroyContext": (Display, Context) -> ();
    make_current = c"glXMakeContextCurrent": (Display, Id, Id, Context) -> i32;
    swap = c"glXSwapBuffers": (Display, Id) -> ();
    window = c"glXCreateWindow": (Display, Config, Id, *const i32) -> Id;
    destroy_window = c"glXDestroyWindow": (Display, Id) -> ();
    pbuffer = c"glXCreatePbuffer": (Display, Config, *const i32) -> Id;
    destroy_pbuffer = c"glXDestroyPbuffer": (Display, Id) -> ();
    procedure = c"glXGetProcAddressARB": (*const c_char) -> *const c_void;
});

type CreateContextAttributes =
    unsafe extern "C" fn(Display, Config, Context, i32, *const i32) -> Context;
type SwapIntervalExt = unsafe extern "C" fn(Display, Id, i32);
type SwapIntervalMesa = unsafe extern "C" fn(u32) -> i32;

const GLX_DOUBLEBUFFER: i32 = 5;
const GLX_RED_SIZE: i32 = 8;
const GLX_GREEN_SIZE: i32 = 9;
const GLX_BLUE_SIZE: i32 = 10;
const GLX_DEPTH_SIZE: i32 = 12;
const GLX_VISUAL_ID: i32 = 0x800b;
const GLX_DRAWABLE_TYPE: i32 = 0x8010;
const GLX_RENDER_TYPE: i32 = 0x8011;
const GLX_X_RENDERABLE: i32 = 0x8012;
const GLX_RGBA_TYPE: i32 = 0x8014;
const GLX_PBUFFER_HEIGHT: i32 = 0x8040;
const GLX_PBUFFER_WIDTH: i32 = 0x8041;
const GLX_WINDOW_BIT: i32 = 0x1;
const GLX_PBUFFER_BIT: i32 = 0x4;
const GLX_RGBA_BIT: i32 = 0x1;
const GLX_CONTEXT_MAJOR_VERSION: i32 = 0x2091;
const GLX_CONTEXT_MINOR_VERSION: i32 = 0x2092;
const GLX_CONTEXT_PROFILE_MASK: i32 = 0x9126;
const GLX_CONTEXT_CORE_PROFILE_BIT: i32 = 0x1;
/// A pbuffer's side: it is never shown, and draws only into framebuffer objects.
const HIDDEN_SIDE: i32 = 16;
/// Configurations looked through at most.
const CONFIGS_MAX: usize = 1024;

/// X errors seen while a context is made: `glXCreateContextAttribsARB` reports a version the
/// server refuses as an X error, which Xlib's default handler answers by ending the process.
static ERRORS: AtomicU32 = AtomicU32::new(0);

/// Counts an X error instead of ending the process.
unsafe extern "C" fn count_error(_display: Display, _event: *mut c_void) -> i32 {
    ERRORS.fetch_add(1, Ordering::Relaxed);
    0
}

/// A GLX context, current on a `GLXWindow` of the game's window or on a pbuffer of its own.
pub(crate) struct LinuxSurface {
    x: Xlib,
    glx: Glx,
    display: Display,
    /// The X window, when the context draws on one (none for a pbuffer).
    window: Option<Id>,
    drawable: Id,
    context: Context,
}

impl Surface for LinuxSurface {
    fn make_current(&self) {
        assert!(!self.context.is_null(), "a context");
        assert!(self.drawable != 0, "a drawable");
        // SAFETY: the display, the drawable and the context are this surface's, live with it.
        let made = unsafe {
            (self.glx.make_current)(self.display, self.drawable, self.drawable, self.context)
        };
        assert_ne!(made, 0, "the context made current again");
    }

    fn flush(&self) {
        assert!(self.window.is_some(), "only a context on a window shows anything");
        assert!(self.drawable != 0, "a drawable");
        // SAFETY: the drawable is the window's, double-buffered.
        unsafe { (self.glx.swap)(self.display, self.drawable) };
    }

    fn window_size(&self) -> Option<(u32, u32)> {
        let window = self.window?;
        let (mut root, mut x, mut y, mut width, mut height) = (0u64, 0i32, 0i32, 0u32, 0u32);
        let (mut border, mut depth) = (0u32, 0u32);
        // SAFETY: the display and the window are live; the answers are written into locals.
        let known = unsafe {
            (self.x.geometry)(
                self.display,
                window,
                &raw mut root,
                &raw mut x,
                &raw mut y,
                &raw mut width,
                &raw mut height,
                &raw mut border,
                &raw mut depth,
            )
        };
        let size = if known == 0 { (1, 1) } else { (width.max(1), height.max(1)) };
        assert!(size.0 > 0 && size.1 > 0, "a view with pixels");
        Some(size)
    }
}

impl Drop for LinuxSurface {
    fn drop(&mut self) {
        assert!(!self.context.is_null(), "a context to destroy");
        assert!(self.drawable != 0, "a drawable to destroy");
        // SAFETY: nothing is made current, then the context and the drawable made here are
        // destroyed once; a pbuffer's display connection is this surface's own, closed last.
        unsafe {
            (self.glx.make_current)(self.display, 0, 0, std::ptr::null_mut());
            (self.glx.destroy_context)(self.display, self.context);
            if self.window.is_some() {
                (self.glx.destroy_window)(self.display, self.drawable);
            } else {
                (self.glx.destroy_pbuffer)(self.display, self.drawable);
                (self.x.close)(self.display);
            }
        }
    }
}

/// A context, its profile, and a lookup of OpenGL's entry points (by NUL-terminated name).
pub(crate) type Made<L> = (LinuxSurface, GlProfile, L);

/// A context on `window` (the display it was made on and its id), or on a pbuffer of a display
/// connection of its own, showing frames at the display's refresh when `vsync`; its profile,
/// and a lookup of OpenGL's entry points.
pub(crate) fn context(
    window: Option<(Display, Id)>,
    vsync: bool,
) -> Result<Made<impl Fn(&[u8]) -> *const c_void>, Error> {
    assert!(window.is_some() || !vsync, "only a window's frames wait for the display");
    let x = Xlib::load(library(c"libX11.so.6")?)?;
    let gl_library = library(c"libGL.so.1")?;
    let glx = Glx::load(gl_library)?;
    let display = match window {
        Some((display, _)) => display,
        // SAFETY: a null name opens the display the environment names.
        None => unsafe { (x.open)(std::ptr::null()) },
    };
    if display.is_null() {
        return Err(Error::Unsupported);
    }
    let made = made(&x, &glx, display, window.map(|(_, id)| id));
    let Some((drawable, context, profile)) = made else {
        if window.is_none() {
            // SAFETY: the connection was opened above and nothing of it is kept.
            unsafe { (x.close)(display) };
        }
        return Err(Error::Unsupported);
    };
    let surface =
        LinuxSurface { x, glx, display, window: window.map(|(_, id)| id), drawable, context };
    assert!(surface.drawable != 0, "a drawable");
    assert_eq!(surface.window.is_some(), window.is_some(), "on the window asked for");
    surface.make_current();
    if let Some(id) = surface.window {
        swap_interval(&surface, vsync);
        assert!(id != 0, "a window");
    }
    let lookup = move |name: &[u8]| -> *const c_void {
        assert_eq!(name.last(), Some(&0), "names are NUL-terminated");
        // SAFETY: the name is NUL-terminated; the library stays open for the process's life.
        let found = unsafe { (glx.procedure)(name.as_ptr().cast()) };
        if !found.is_null() {
            return found;
        }
        let name = CStr::from_bytes_with_nul(name).expect("one NUL, at the end");
        // SAFETY: the signature is a pointer's; the caller casts it to the function's own.
        unsafe { crate::linux::function::<*const c_void>(gl_library, name) }
            .unwrap_or(std::ptr::null())
    };
    Ok((surface, profile, lookup))
}

/// Whether the GLX extensions of `display`'s screen include `name`.
fn has_extension(glx: &Glx, display: Display, screen: i32, name: &str) -> bool {
    assert!(!display.is_null(), "an open display");
    assert!(!name.is_empty() && !name.contains(' '), "one extension's name");
    // SAFETY: the display is open; the answer is a NUL-terminated string the library keeps.
    let list = unsafe { (glx.extensions)(display, screen) };
    if list.is_null() {
        return false;
    }
    // SAFETY: a non-null answer is NUL-terminated.
    let list = unsafe { CStr::from_ptr(list) }.to_string_lossy();
    list.split_ascii_whitespace().any(|found| found == name)
}

/// A double-buffered RGB configuration with depth that draws to the window's visual (the
/// display's default, which the window was made with), or a pbuffer configuration without a
/// window; none if the server has none.
fn config(x: &Xlib, glx: &Glx, display: Display, screen: i32, window: bool) -> Option<Config> {
    assert!(!display.is_null(), "an open display");
    assert!(screen >= 0, "a screen of the display");
    let drawable = if window { GLX_WINDOW_BIT } else { GLX_PBUFFER_BIT };
    let attributes = [
        GLX_X_RENDERABLE,
        1,
        GLX_DRAWABLE_TYPE,
        drawable,
        GLX_RENDER_TYPE,
        GLX_RGBA_BIT,
        GLX_RED_SIZE,
        8,
        GLX_GREEN_SIZE,
        8,
        GLX_BLUE_SIZE,
        8,
        GLX_DEPTH_SIZE,
        24,
        GLX_DOUBLEBUFFER,
        i32::from(window),
        0,
    ];
    assert_eq!(attributes.last(), Some(&0), "the list ends with 0");
    let mut count = 0i32;
    // SAFETY: the display is open and the list ends with 0; the count is written to a local.
    let configs = unsafe { (glx.choose)(display, screen, attributes.as_ptr(), &raw mut count) };
    if configs.is_null() {
        return None;
    }
    let count = usize::try_from(count).unwrap_or(0).min(CONFIGS_MAX);
    // SAFETY: the display is open; the default visual is the screen's own.
    let wanted = unsafe { (x.visual_id)((x.visual)(display, screen)) };
    // SAFETY: the library gave `count` configurations at `configs`, freed below with `XFree`.
    let all = unsafe { std::slice::from_raw_parts(configs, count) };
    let chosen = all.iter().copied().find(|&config| {
        let mut visual = 0i32;
        // SAFETY: the configuration is one the server gave; the answer is written to a local.
        unsafe { (glx.attribute)(display, config, GLX_VISUAL_ID, &raw mut visual) };
        !window || u64::try_from(visual).is_ok_and(|v| v == wanted)
    });
    // SAFETY: the array was allocated by the library and is freed once; the configurations
    // themselves are the server's and outlive it.
    unsafe { (x.free)(configs.cast()) };
    assert!(chosen.is_none_or(|c| !c.is_null()), "a configuration");
    chosen
}

/// The drawable (a `GLXWindow` of `window`, or a pbuffer), a 3.2 core context where the server
/// makes one and a legacy one otherwise, and its profile; none without a configuration.
fn made(
    x: &Xlib,
    glx: &Glx,
    display: Display,
    window: Option<Id>,
) -> Option<(Id, Context, GlProfile)> {
    assert!(!display.is_null(), "an open display");
    // SAFETY: the display is open.
    let screen = unsafe { (x.screen)(display) };
    assert!(screen >= 0, "a screen of the display");
    let config = config(x, glx, display, screen, window.is_some())?;
    let mut chosen: Option<(Context, GlProfile)> = None;
    let create = if has_extension(glx, display, screen, "GLX_ARB_create_context_profile") {
        // SAFETY: the name is NUL-terminated.
        unsafe { (glx.procedure)(c"glXCreateContextAttribsARB".as_ptr()) }
    } else {
        std::ptr::null()
    };
    if !create.is_null() {
        // SAFETY: the server offers the extension, whose entry point has this signature.
        let create =
            unsafe { std::mem::transmute::<*const c_void, CreateContextAttributes>(create) };
        let attributes = [
            GLX_CONTEXT_MAJOR_VERSION,
            3,
            GLX_CONTEXT_MINOR_VERSION,
            2,
            GLX_CONTEXT_PROFILE_MASK,
            GLX_CONTEXT_CORE_PROFILE_BIT,
            0,
        ];
        // SAFETY: the display is open; X errors are counted, not fatal, while the context is
        // made, and every request is answered (`XSync`) before the handler is put back.
        let core = unsafe {
            ERRORS.store(0, Ordering::Relaxed);
            let before = (x.on_error)(Some(count_error));
            let core = create(display, config, std::ptr::null_mut(), 1, attributes.as_ptr());
            (x.sync)(display, 0);
            (x.on_error)(before);
            core
        };
        if !core.is_null() && ERRORS.load(Ordering::Relaxed) == 0 {
            chosen = Some((core, GlProfile::Core32));
        }
    }
    if chosen.is_none() {
        // SAFETY: the display is open and the configuration its server's; no context shared.
        let legacy =
            unsafe { (glx.new_context)(display, config, GLX_RGBA_TYPE, std::ptr::null_mut(), 1) };
        chosen = (!legacy.is_null()).then_some((legacy, GlProfile::Legacy21));
    }
    let (context, profile) = chosen?;
    let drawable = match window {
        // SAFETY: the window was made with the configuration's visual (the screen's default).
        Some(id) => unsafe { (glx.window)(display, config, id, std::ptr::null()) },
        None => {
            let sides = [GLX_PBUFFER_WIDTH, HIDDEN_SIDE, GLX_PBUFFER_HEIGHT, HIDDEN_SIDE, 0];
            // SAFETY: the configuration draws to pbuffers; the list ends with 0.
            unsafe { (glx.pbuffer)(display, config, sides.as_ptr()) }
        }
    };
    if drawable == 0 {
        // SAFETY: the context was made above and never made current.
        unsafe { (glx.destroy_context)(display, context) };
        return None;
    }
    assert!(drawable != 0, "a drawable made");
    assert!(!context.is_null(), "a context made");
    Some((drawable, context, profile))
}

/// Sets the swap interval of the surface's window: 1 waits for the display's refresh, 0 shows at
/// once (`GLX_EXT_swap_control`, else `GLX_MESA_swap_control`). A server with neither keeps
/// its own setting.
fn swap_interval(surface: &LinuxSurface, vsync: bool) {
    assert!(surface.window.is_some(), "a window's frames");
    let interval = i32::from(vsync);
    assert!(interval == 0 || interval == 1, "at once, or at each refresh");
    let (glx, display) = (&surface.glx, surface.display);
    // SAFETY: the display is open.
    let screen = unsafe { (surface.x.screen)(display) };
    if has_extension(glx, display, screen, "GLX_EXT_swap_control") {
        // SAFETY: the name is NUL-terminated; the server offers the extension.
        let address = unsafe { (glx.procedure)(c"glXSwapIntervalEXT".as_ptr()) };
        if !address.is_null() {
            // SAFETY: the entry point has this signature; the drawable is current.
            unsafe {
                let set = std::mem::transmute::<*const c_void, SwapIntervalExt>(address);
                set(display, surface.drawable, interval);
            }
        }
    } else if has_extension(glx, display, screen, "GLX_MESA_swap_control") {
        // SAFETY: as above.
        let address = unsafe { (glx.procedure)(c"glXSwapIntervalMESA".as_ptr()) };
        if !address.is_null() {
            // SAFETY: the entry point has this signature; a context is current.
            unsafe {
                let set = std::mem::transmute::<*const c_void, SwapIntervalMesa>(address);
                set(interval.unsigned_abs());
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Contexts with no window are made, used and let go many times over on the X server named by
    /// `DISPLAY`, each time with the profile of the first, and a frame cleared to a colour reads
    /// back as that colour. Skipped where there is no X server or no GLX.
    #[test]
    fn offscreen_contexts_are_made_again_and_again() {
        let Ok(first) = crate::Gl::offscreen(8, 8) else {
            eprintln!("no GLX here; skipping");
            return;
        };
        let profile = first.profile();
        eprintln!("{}", first.describe());
        drop(first);
        for round in 0..40 {
            let made = crate::Gl::offscreen(4, 4);
            let mut gl = made.unwrap_or_else(|e| panic!("round {round}: {e:?}"));
            assert_eq!(gl.profile(), profile, "round {round}");
            gl.begin();
            gl.clear(0x0012_3456, 1.0);
            let mut pixels = [0u32; 16];
            gl.read(&mut pixels).expect("read back");
            assert!(pixels.iter().all(|p| *p == 0x0012_3456), "round {round}: {pixels:x?}");
        }
    }
}
