//! OpenGL contexts on Windows (WGL, `opengl32`): a pixel format set on the window's own device
//! context, a legacy context made first to reach `wglCreateContextAttribsARB`, then an OpenGL
//! 3.2 core context where the driver has one (legacy 2.1 otherwise). Entry points come from
//! `wglGetProcAddress`, and OpenGL 1.1's, which it does not give, from `opengl32` itself. A
//! context with no window draws on a hidden window of its own, never shown.

use crate::Error;
use crate::gl::{GlProfile, Surface};
use crate::windows::{Handle, Rectangle, create, destroy, device_context};
use std::ffi::c_void;

/// `PIXELFORMATDESCRIPTOR`.
#[repr(C)]
#[derive(Default)]
struct PixelFormat {
    size: u16,
    version: u16,
    flags: u32,
    pixel_type: u8,
    colour_bits: u8,
    red_bits: u8,
    red_shift: u8,
    green_bits: u8,
    green_shift: u8,
    blue_bits: u8,
    blue_shift: u8,
    alpha_bits: u8,
    alpha_shift: u8,
    accumulation_bits: u8,
    accumulation_red_bits: u8,
    accumulation_green_bits: u8,
    accumulation_blue_bits: u8,
    accumulation_alpha_bits: u8,
    depth_bits: u8,
    stencil_bits: u8,
    auxiliary_buffers: u8,
    layer_type: u8,
    reserved: u8,
    layer_mask: u32,
    visible_mask: u32,
    damage_mask: u32,
}

#[link(name = "opengl32")]
unsafe extern "system" {
    fn wglCreateContext(context: Handle) -> Handle;
    fn wglDeleteContext(context: Handle) -> i32;
    fn wglMakeCurrent(device: Handle, context: Handle) -> i32;
    fn wglGetProcAddress(name: *const u8) -> *const c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn ChoosePixelFormat(device: Handle, format: *const PixelFormat) -> i32;
    fn SetPixelFormat(device: Handle, format: i32, descriptor: *const PixelFormat) -> i32;
    fn GetPixelFormat(device: Handle) -> i32;
    fn SwapBuffers(device: Handle) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *const c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClientRect(window: Handle, rectangle: *mut Rectangle) -> i32;
}

type CreateContextAttributes = unsafe extern "system" fn(Handle, Handle, *const i32) -> Handle;
type SwapInterval = unsafe extern "system" fn(i32) -> i32;

const PFD_DRAW_TO_WINDOW: u32 = 0x4;
const PFD_SUPPORT_OPENGL: u32 = 0x20;
const PFD_DOUBLEBUFFER: u32 = 0x1;
const WGL_CONTEXT_MAJOR_VERSION: i32 = 0x2091;
const WGL_CONTEXT_MINOR_VERSION: i32 = 0x2092;
const WGL_CONTEXT_PROFILE_MASK: i32 = 0x9126;
const WGL_CONTEXT_CORE_PROFILE_BIT: i32 = 0x1;
/// A hidden window's size: it is never shown, and draws only into framebuffer objects.
const HIDDEN_SIDE: u32 = 16;
const _: () = assert!(size_of::<PixelFormat>() == 40, "PIXELFORMATDESCRIPTOR's size");

/// A WGL context on a window's device context; with `owned`, a hidden window of its own.
pub(crate) struct WinSurface {
    window: Handle,
    device: Handle,
    context: Handle,
    owned: bool,
}

impl Surface for WinSurface {
    fn make_current(&self) {
        assert!(!self.context.is_null(), "a context");
        assert!(!self.device.is_null(), "a device context");
        // SAFETY: both are live for the surface's life.
        unsafe { wglMakeCurrent(self.device, self.context) };
    }

    fn flush(&self) {
        assert!(!self.owned, "only a context on a window shows anything");
        assert!(!self.device.is_null(), "a device context");
        // SAFETY: the device context is the window's, double-buffered.
        unsafe { SwapBuffers(self.device) };
    }

    fn window_size(&self) -> Option<(u32, u32)> {
        if self.owned {
            return None;
        }
        assert!(!self.window.is_null(), "a window to measure");
        let mut area = Rectangle::default();
        // SAFETY: the window is live; `area` receives its client rectangle.
        unsafe { GetClientRect(self.window, &raw mut area) };
        let size = (
            u32::try_from(area.right - area.left).unwrap_or(0).max(1),
            u32::try_from(area.bottom - area.top).unwrap_or(0).max(1),
        );
        assert!(size.0 > 0 && size.1 > 0, "a view with pixels");
        Some(size)
    }
}

impl Drop for WinSurface {
    fn drop(&mut self) {
        assert!(!self.context.is_null(), "a context to delete");
        // SAFETY: no context is made current, then this one, made here, is deleted once.
        unsafe {
            wglMakeCurrent(std::ptr::null_mut(), std::ptr::null_mut());
            wglDeleteContext(self.context);
        }
        if self.owned {
            destroy(self.window);
        }
    }
}

/// A context, its profile, and a lookup of OpenGL's entry points (by NUL-terminated name).
pub(crate) type Made<L> = (WinSurface, GlProfile, L);

/// A context on `window` (its handle and own device context), or on a hidden window of its own,
/// showing frames at the display's refresh when `vsync`; its profile, and a lookup of OpenGL's
/// entry points.
pub(crate) fn context(
    window: Option<(Handle, Handle)>,
    vsync: bool,
) -> Result<Made<impl Fn(&[u8]) -> *const c_void>, Error> {
    assert!(window.is_some() || !vsync, "only a window's frames wait for the display");
    let owned = window.is_none();
    let (window, device) = match window {
        Some(found) => found,
        None => {
            let hidden = create("OpenGL", 0, HIDDEN_SIDE, HIDDEN_SIDE)?;
            (hidden, device_context(hidden).inspect_err(|_| destroy(hidden))?)
        }
    };
    let made = made(device, vsync);
    let Some((context, profile)) = made else {
        if owned {
            destroy(window);
        }
        return Err(Error::System);
    };
    let surface = WinSurface { window, device, context, owned };
    surface.make_current();
    assert!(!surface.context.is_null(), "a context made");
    Ok((surface, profile, lookup))
}

/// Looks an entry point up: `wglGetProcAddress` for everything past OpenGL 1.1, `opengl32`'s
/// own exports for 1.1 (for which `wglGetProcAddress` gives null or a small sentinel).
fn lookup(name: &[u8]) -> *const c_void {
    assert_eq!(name.last(), Some(&0), "names are NUL-terminated");
    // SAFETY: a context is current (the lookup is used only while one is); the name is
    // NUL-terminated.
    let address = unsafe { wglGetProcAddress(name.as_ptr()) };
    let sentinel = matches!(address as isize, -1..=3);
    if !sentinel {
        return address;
    }
    // SAFETY: `opengl32` is loaded (this module links it); both names are NUL-terminated.
    let found =
        unsafe { GetProcAddress(GetModuleHandleA(c"opengl32.dll".as_ptr().cast()), name.as_ptr()) };
    assert!(sentinel, "only 1.1's entry points come from the library");
    found
}

/// Sets a double-buffered RGBA pixel format with depth on `device`, unless it has one already
/// (a window's format can be set once).
fn pixel_format(device: Handle) -> bool {
    assert!(!device.is_null(), "a device context");
    // SAFETY: `device` is a live device context.
    if unsafe { GetPixelFormat(device) } > 0 {
        return true;
    }
    let descriptor = PixelFormat {
        size: 40,
        version: 1,
        flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
        colour_bits: 32,
        alpha_bits: 8,
        depth_bits: 24,
        ..PixelFormat::default()
    };
    // SAFETY: `descriptor` describes the format wanted; the system picks the closest one.
    let chosen = unsafe { ChoosePixelFormat(device, &raw const descriptor) };
    // SAFETY: `chosen` is a format the system offered for this device context.
    let set = chosen > 0 && unsafe { SetPixelFormat(device, chosen, &raw const descriptor) } != 0;
    assert!(descriptor.size == 40, "the descriptor's size");
    set
}

/// A 3.2 core context on `device` where the driver makes one, else the legacy one, current,
/// with the swap interval set; none without a pixel format or a context.
fn made(device: Handle, vsync: bool) -> Option<(Handle, GlProfile)> {
    assert!(!device.is_null(), "a device context");
    if !pixel_format(device) {
        return None;
    }
    // SAFETY: `device` has a pixel format; a legacy context is made on it and made current.
    let legacy = unsafe { wglCreateContext(device) };
    if legacy.is_null() {
        return None;
    }
    // SAFETY: as above.
    if unsafe { wglMakeCurrent(device, legacy) } == 0 {
        // SAFETY: the context was made above, is not current and is deleted once.
        unsafe { wglDeleteContext(legacy) };
        return None;
    }
    let mut chosen = (legacy, GlProfile::Legacy21);
    let create = lookup(b"wglCreateContextAttribsARB\0");
    if !create.is_null() {
        // SAFETY: the driver gave this address for `wglCreateContextAttribsARB`, whose
        // signature is the one declared.
        let create =
            unsafe { std::mem::transmute::<*const c_void, CreateContextAttributes>(create) };
        let attributes = [
            WGL_CONTEXT_MAJOR_VERSION,
            3,
            WGL_CONTEXT_MINOR_VERSION,
            2,
            WGL_CONTEXT_PROFILE_MASK,
            WGL_CONTEXT_CORE_PROFILE_BIT,
            0,
        ];
        // SAFETY: the attribute list ends with 0; no context to share with.
        let core = unsafe { create(device, std::ptr::null_mut(), attributes.as_ptr()) };
        // SAFETY: the new context is made current, then the legacy one deleted.
        if !core.is_null() && unsafe { wglMakeCurrent(device, core) } != 0 {
            // SAFETY: the legacy context is no longer current and is deleted once.
            unsafe { wglDeleteContext(legacy) };
            chosen = (core, GlProfile::Core32);
        } else if !core.is_null() {
            // SAFETY: the core context could not be made current and is deleted once; the legacy
            // one, perhaps let go by the attempt, is made current again.
            unsafe {
                wglDeleteContext(core);
                wglMakeCurrent(device, legacy);
            }
        }
    }
    swap_interval(vsync);
    assert!(!chosen.0.is_null(), "a context");
    Some(chosen)
}

/// Sets the current context's swap interval (`wglSwapIntervalEXT`): 1 waits for the display's
/// refresh, 0 shows at once. A driver without the extension keeps its own setting.
fn swap_interval(vsync: bool) {
    let address = lookup(b"wglSwapIntervalEXT\0");
    if address.is_null() {
        return;
    }
    // SAFETY: the driver gave this address for `wglSwapIntervalEXT`, whose signature is the
    // one declared.
    let set = unsafe { std::mem::transmute::<*const c_void, SwapInterval>(address) };
    let interval = i32::from(vsync);
    assert!(interval == 0 || interval == 1, "at once, or at each refresh");
    // SAFETY: a context is current.
    unsafe { set(interval) };
    assert!(!address.is_null(), "an entry point called");
}
