//! The platform layer: a window that shows a framebuffer, and the input that reaches it.
//!
//! This is the one crate allowed `unsafe` (AGENTS.md, "The platform exemption"). It binds the
//! operating system's own interfaces directly, with no third-party crates, and makes no game
//! decisions: frames go in as pixels, input comes out as [`Event`]s. Only `crates/app` may
//! depend on it.
//!
//! macOS is bound first (AppKit through the Objective-C runtime, the frame shown as a
//! `CGImage` on the window's layer, or drawn with OpenGL through [`Gl`] or with Metal). Windows
//! is bound through Win32 (`user32`, `gdi32`, `winmm`, `opengl32`): a window whose frames GDI's
//! `StretchDIBits` shows, or OpenGL through WGL. Linux is bound through Xlib, GLX and
//! ALSA, opened at run time (`dlopen`): software frames shown with `XPutImage`, or OpenGL
//! through GLX. Other systems return [`Error::Unsupported`].
//!
//! # Modules
//!
//! The crate root is the safe interface: [`Window`], [`Event`], [`Audio`], [`Clock`], [`Gl`]
//! and, on macOS, `Metal`. Every module below is private.
//!
//! - `adapters`: the machine's network adapters, as the original lists them.
//! - `gl`: OpenGL through a table of entry points, behind a safe interface.
//! - `held_keys`: the keys down, let go when the window loses the keyboard.
//! - `linux`: a window through Xlib, with frames drawn in software.
//! - `linux_audio`: sound output through ALSA.
//! - `linux_fonts`: font files on Linux, found by face name in the system's font folders.
//! - `linux_gl`: OpenGL contexts on Linux (GLX).
//! - `linux_mouse`: the mice's own counts on Linux, through XInput 2's raw motion.
//! - `linux_screens`: the monitors (XRandR) and the desktop's scale (`Xft.dpi`).
//! - `linux_text`: typed characters through Xlib's input method, dead keys and Compose.
//! - `local_time`: the wall clock in the person's own time zone.
//! - `macos`: AppKit through the Objective-C runtime, and Core Graphics frames.
//! - `macos_activity`: keeping the Mac awake and the program at full speed while a game runs.
//! - `macos_audio`: sound output through Core Audio's AudioQueue.
//! - `macos_clock`: the monotonic clock (`mach_absolute_time`).
//! - `macos_delegate`: AppKit's questions: may the window close, may the program quit, is full
//!   screen beginning or over.
//! - `macos_decode`: compressed sound files (MP3) decoded by the system's codecs.
//! - `macos_gl`: OpenGL contexts on macOS (`NSOpenGLContext`).
//! - `metal`: Metal on macOS: a device, pipelines, textures, buffers, and a `CAMetalLayer`.
//! - `macos_hid`: the mice's own counts on macOS, through the HID manager, before the system's
//!   acceleration.
//! - `macos_tell`: a box for the person before there is a window, and a file for what is printed.
//! - `mouse`: the original's pointer speed, a confined pointer moved by the mouse's counts.
//! - `output_watch`: when a sound output that stopped is opened again.
//! - `raw_counts`: the HID values' conversion to counts, and which counts move the pointer.
//! - `windows`: a Win32 window, its messages and input, and GDI frames.
//! - `window_drag`: a window dragged by its title bar and edges without the system's own loop.
//! - `windows_process`: what the process asks of Windows: no console of its own, a message box,
//!   full speed while the game's window is open, no sleep while a game runs in it.
//! - `windows_audio`: sound output through `waveOut`, on a thread of its own.
//! - `windows_clock`: the monotonic clock (`QueryPerformanceCounter`).
//! - `windows_gl`: OpenGL contexts on Windows (WGL).

mod adapters;
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
mod gl;
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
mod held_keys;
// Built for the tests on macOS too, which has `dlopen` as Linux does.
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_audio;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_fonts;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_gl;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_mouse;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_screens;
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_text;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_activity;
#[cfg(target_os = "macos")]
mod macos_delegate;
#[cfg(target_os = "macos")]
mod macos_gl;
#[cfg(target_os = "macos")]
mod metal;
#[cfg(target_os = "macos")]
pub use metal::{METAL_CONSTANTS_MAX, Metal, MetalMesh, MetalTexture};
mod local_time;
mod mouse;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod raw_counts;
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
mod window_drag;

pub use local_time::local_seconds;

pub use adapters::{
    ADAPTERS_MAX, Interface, addresses as network_addresses, interfaces as network_interfaces,
    list as network_adapters,
};
pub use gl::{
    GL_VERTEX_WORDS, Gl, GlBlend, GlCull, GlMesh, GlPipeline, GlPrimitive, GlProfile, GlProgram,
    GlSampler, GlTexture, GlWrap,
};
#[cfg(target_os = "macos")]
mod macos_audio;
#[cfg(target_os = "macos")]
mod macos_clock;
#[cfg(target_os = "macos")]
mod macos_decode;
#[cfg(target_os = "macos")]
mod macos_hid;
#[cfg(target_os = "macos")]
mod macos_tell;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod output_watch;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
mod windows_audio;
#[cfg(target_os = "windows")]
mod windows_clock;
#[cfg(target_os = "windows")]
mod windows_gl;
#[cfg(target_os = "windows")]
mod windows_process;

#[cfg(target_os = "linux")]
use {linux as system, linux_audio as system_audio};
#[cfg(target_os = "macos")]
use {macos as system, macos_audio as system_audio, macos_clock as system_clock};
#[cfg(target_os = "windows")]
use {windows as system, windows_audio as system_audio, windows_clock as system_clock};

/// A key, by the platform's virtual key code (on macOS, `NSEvent.keyCode`; elsewhere Windows'
/// virtual keys, `VK_*`).
pub type Key = u16;

/// The keys the platform names, by their codes on this system (macOS `kVK_*`).
#[cfg(target_os = "macos")]
pub const KEY_ESCAPE: Key = 53;
/// Return, which ends a line of text.
#[cfg(target_os = "macos")]
pub const KEY_RETURN: Key = 36;
/// Delete (backspace), which takes back the last character typed.
#[cfg(target_os = "macos")]
pub const KEY_BACKSPACE: Key = 51;
/// Shift and Control, reported as keys going down and up (either side's).
#[cfg(target_os = "macos")]
pub const KEY_SHIFT: Key = 56;
#[cfg(target_os = "macos")]
pub const KEY_CONTROL: Key = 59;
/// Alt (Option on a Mac), reported as Shift and Control are.
#[cfg(target_os = "macos")]
pub const KEY_ALT: Key = 58;
#[cfg(not(target_os = "macos"))]
pub const KEY_ALT: Key = 0x12;
/// The digit keys 1 to 9 on the main keyboard.
#[cfg(target_os = "macos")]
pub const KEY_DIGITS: [Key; 9] = [18, 19, 20, 21, 23, 22, 26, 28, 25];
/// The digit key 0 on the main keyboard, the tenth saved group's.
#[cfg(target_os = "macos")]
pub const KEY_ZERO: Key = 29;
#[cfg(target_os = "macos")]
pub const KEY_LEFT: Key = 123;
#[cfg(target_os = "macos")]
pub const KEY_RIGHT: Key = 124;
#[cfg(target_os = "macos")]
pub const KEY_DOWN: Key = 125;
#[cfg(target_os = "macos")]
pub const KEY_UP: Key = 126;
/// `=`, the unshifted `+`.
#[cfg(target_os = "macos")]
pub const KEY_PLUS: Key = 24;
#[cfg(target_os = "macos")]
pub const KEY_MINUS: Key = 27;
/// Forward delete (Delete on a full keyboard).
#[cfg(target_os = "macos")]
pub const KEY_DELETE: Key = 117;
#[cfg(not(target_os = "macos"))]
pub const KEY_DELETE: Key = 0x2e;
/// Home and End, which move a text box's caret to the start and the end of its line
/// (`UIEditBox::ProcessHomeKey`, `ProcessEndKey`).
#[cfg(target_os = "macos")]
pub const KEY_HOME: Key = 115;
#[cfg(target_os = "macos")]
pub const KEY_END: Key = 119;
#[cfg(not(target_os = "macos"))]
pub const KEY_HOME: Key = 0x24;
#[cfg(not(target_os = "macos"))]
pub const KEY_END: Key = 0x23;
const _: () = assert!(KEY_HOME != KEY_END && KEY_HOME != KEY_DELETE, "distinct editing keys");
/// Tab, which moves a form's focus (`UIForm::Tab`; with Shift, `ShiftTab`).
#[cfg(target_os = "macos")]
pub const KEY_TAB: Key = 48;
#[cfg(not(target_os = "macos"))]
pub const KEY_TAB: Key = 0x09;
/// The space bar, which the scenario editor's elevation brush reads while it is held.
#[cfg(target_os = "macos")]
pub const KEY_SPACE: Key = 49;
#[cfg(not(target_os = "macos"))]
pub const KEY_SPACE: Key = 0x20;
const _: () = assert!(KEY_DELETE != KEY_BACKSPACE, "Delete is not the chat's Backspace");
/// The letters and the bracket the window's shortcuts use (with Command, [`Event::Shortcut`]).
#[cfg(target_os = "macos")]
pub const KEY_F: Key = 3;
#[cfg(target_os = "macos")]
pub const KEY_L: Key = 37;
#[cfg(target_os = "macos")]
pub const KEY_RIGHT_BRACKET: Key = 30;
/// Q: with Command, quits (the Mac's convention; the port's addition).
#[cfg(target_os = "macos")]
pub const KEY_Q: Key = 12;
#[cfg(not(target_os = "macos"))]
pub const KEY_Q: Key = 0x51;
const _: () = assert!(KEY_Q != KEY_F && KEY_Q != KEY_L, "distinct shortcut keys");
/// T: with Command, steps the game's clock, whose F11 macOS keeps (the port's addition).
#[cfg(target_os = "macos")]
pub const KEY_T: Key = 17;
#[cfg(not(target_os = "macos"))]
pub const KEY_T: Key = 0x54;
const _: () = assert!(KEY_T != KEY_Q && KEY_T != KEY_L, "distinct shortcut keys");
#[cfg(not(target_os = "macos"))]
pub const KEY_F: Key = 0x46;
#[cfg(not(target_os = "macos"))]
pub const KEY_L: Key = 0x4c;
#[cfg(not(target_os = "macos"))]
pub const KEY_RIGHT_BRACKET: Key = 0xdd;
const _: () = assert!(KEY_F != KEY_L && KEY_L != KEY_RIGHT_BRACKET, "distinct shortcut keys");
#[cfg(not(target_os = "macos"))]
pub const KEY_ESCAPE: Key = 0x1b;
#[cfg(not(target_os = "macos"))]
pub const KEY_RETURN: Key = 0x0d;
#[cfg(not(target_os = "macos"))]
pub const KEY_BACKSPACE: Key = 0x08;
#[cfg(not(target_os = "macos"))]
pub const KEY_SHIFT: Key = 0x10;
#[cfg(not(target_os = "macos"))]
pub const KEY_CONTROL: Key = 0x11;
#[cfg(not(target_os = "macos"))]
pub const KEY_DIGITS: [Key; 9] = [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39];
#[cfg(not(target_os = "macos"))]
pub const KEY_ZERO: Key = 0x30;
#[cfg(not(target_os = "macos"))]
pub const KEY_LEFT: Key = 0x25;
#[cfg(not(target_os = "macos"))]
pub const KEY_RIGHT: Key = 0x27;
#[cfg(not(target_os = "macos"))]
pub const KEY_DOWN: Key = 0x28;
#[cfg(not(target_os = "macos"))]
pub const KEY_UP: Key = 0x26;
#[cfg(not(target_os = "macos"))]
pub const KEY_PLUS: Key = 0xbb;
#[cfg(not(target_os = "macos"))]
pub const KEY_MINUS: Key = 0xbd;

const _: () = assert!(KEY_DIGITS.len() == 9, "the digits 1 to 9");
const _: () = assert!(KEY_ZERO != KEY_DIGITS[0] && KEY_ZERO != KEY_DIGITS[8], "0 is its own key");

/// The named keys' codes, which must be distinct for the game to tell them apart.
const NAMED_KEYS: [Key; 22] = [
    KEY_ALT,
    KEY_TAB,
    KEY_ESCAPE,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_DOWN,
    KEY_UP,
    KEY_PLUS,
    KEY_MINUS,
    KEY_RETURN,
    KEY_BACKSPACE,
    KEY_SHIFT,
    KEY_CONTROL,
    KEY_DIGITS[0],
    KEY_DIGITS[1],
    KEY_DIGITS[2],
    KEY_DIGITS[3],
    KEY_DIGITS[4],
    KEY_DIGITS[5],
    KEY_DIGITS[6],
    KEY_DIGITS[7],
    KEY_DIGITS[8],
];
const _: () = {
    let mut i = 0;
    while i < NAMED_KEYS.len() {
        let mut j = i + 1;
        while j < NAMED_KEYS.len() {
            assert!(NAMED_KEYS[i] != NAMED_KEYS[j], "named keys are distinct");
            j += 1;
        }
        i += 1;
    }
};

/// Each key's DirectInput scan code (the PC keyboard's set 1, with `0x80` on the extended keys),
/// which the game's hot keys name (`dbuihotkey` `key_code`, `UIForm::AddHotKey`), by its macOS
/// virtual key code at the same place on a US keyboard: the same keys as the Windows table below
/// (F1 to F12, Help standing for Insert, Home, End and the page keys among them), and the
/// keypad's Enter.
#[cfg(target_os = "macos")]
#[rustfmt::skip]
const SCAN_CODES: &[(Key, u8)] = &[
    (0x00, 0x1e), (0x01, 0x1f), (0x02, 0x20), (0x03, 0x21), (0x04, 0x23), (0x05, 0x22),
    (0x06, 0x2c), (0x07, 0x2d), (0x08, 0x2e), (0x09, 0x2f), (0x0b, 0x30), (0x0c, 0x10),
    (0x0d, 0x11), (0x0e, 0x12), (0x0f, 0x13), (0x10, 0x15), (0x11, 0x14), (0x12, 0x02),
    (0x13, 0x03), (0x14, 0x04), (0x15, 0x05), (0x16, 0x07), (0x17, 0x06), (0x18, 0x0d),
    (0x19, 0x0a), (0x1a, 0x08), (0x1b, 0x0c), (0x1c, 0x09), (0x1d, 0x0b), (0x1e, 0x1b),
    (0x1f, 0x18), (0x20, 0x16), (0x21, 0x1a), (0x22, 0x17), (0x23, 0x19), (0x24, 0x1c),
    (0x25, 0x26), (0x26, 0x24), (0x27, 0x28), (0x28, 0x25), (0x29, 0x27), (0x2a, 0x2b),
    (0x2b, 0x33), (0x2c, 0x35), (0x2d, 0x31), (0x2e, 0x32), (0x2f, 0x34), (0x30, 0x0f),
    (0x31, 0x39), (0x32, 0x29), (0x33, 0x0e), (0x35, 0x01), (0x45, 0x4e), (0x4c, 0x9c),
    (0x4e, 0x4a), (0x7a, 0x3b), (0x78, 0x3c), (0x63, 0x3d), (0x76, 0x3e), (0x60, 0x3f),
    (0x6d, 0x44), (0x67, 0x57), (0x75, 0xd3), (0x7b, 0xcb), (0x7c, 0xcd), (0x7e, 0xc8),
    (0x7d, 0xd0), (0x74, 0xc9), (0x61, 0x40), (0x62, 0x41), (0x64, 0x42), (0x65, 0x43),
    (0x6f, 0x58), (0x72, 0xd2), (0x73, 0xc7), (0x77, 0xcf), (0x79, 0xd1),
];

/// Each key's DirectInput scan code, as above, by its Windows virtual key (`VK_*`, US layout):
/// the letters, the digits, the punctuation, Escape, Backspace, Tab, Return, Space, F1 to F12,
/// the keypad's minus and plus, and the editing and arrow keys (extended, `0x80` set).
#[cfg(not(target_os = "macos"))]
#[rustfmt::skip]
const SCAN_CODES: &[(Key, u8)] = &[
    (0x41, 0x1e), (0x42, 0x30), (0x43, 0x2e), (0x44, 0x20), (0x45, 0x12), (0x46, 0x21),
    (0x47, 0x22), (0x48, 0x23), (0x49, 0x17), (0x4a, 0x24), (0x4b, 0x25), (0x4c, 0x26),
    (0x4d, 0x32), (0x4e, 0x31), (0x4f, 0x18), (0x50, 0x19), (0x51, 0x10), (0x52, 0x13),
    (0x53, 0x1f), (0x54, 0x14), (0x55, 0x16), (0x56, 0x2f), (0x57, 0x11), (0x58, 0x2d),
    (0x59, 0x15), (0x5a, 0x2c), (0x31, 0x02), (0x32, 0x03), (0x33, 0x04), (0x34, 0x05),
    (0x35, 0x06), (0x36, 0x07), (0x37, 0x08), (0x38, 0x09), (0x39, 0x0a), (0x30, 0x0b),
    (0xbd, 0x0c), (0xbb, 0x0d), (0x08, 0x0e), (0x09, 0x0f), (0xdb, 0x1a), (0xdd, 0x1b),
    (0x0d, 0x1c), (0xba, 0x27), (0xde, 0x28), (0xc0, 0x29), (0xdc, 0x2b), (0xbc, 0x33),
    (0xbe, 0x34), (0xbf, 0x35), (0x20, 0x39), (0x1b, 0x01), (0x70, 0x3b), (0x71, 0x3c),
    (0x72, 0x3d), (0x73, 0x3e), (0x74, 0x3f), (0x75, 0x40), (0x76, 0x41), (0x77, 0x42),
    (0x78, 0x43), (0x79, 0x44), (0x7a, 0x57), (0x7b, 0x58), (0x6d, 0x4a), (0x6b, 0x4e),
    (0x2e, 0xd3), (0x2d, 0xd2), (0x24, 0xc7), (0x23, 0xcf), (0x21, 0xc9), (0x22, 0xd1),
    (0x25, 0xcb), (0x27, 0xcd), (0x26, 0xc8), (0x28, 0xd0),
];

/// The DirectInput scan code of `key`, if the platform knows where it is.
pub fn scan_code(key: Key) -> Option<u8> {
    let found = SCAN_CODES.iter().find(|(k, _)| *k == key).map(|(_, code)| *code);
    assert!(found != Some(0), "scan code 0 is no key");
    assert!(found.is_none_or(|c| !(0x80..0x9c).contains(&c)), "a set-1 code");
    let modifier = key == KEY_SHIFT || key == KEY_CONTROL || key == KEY_ALT;
    assert!(found != Some(0x0f) || key == KEY_TAB, "Tab is the tab key");
    assert!(found.is_none() || !modifier, "modifiers are not hot keys");
    found
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    /// The middle button (the wheel pressed): AppKit's "other" button number 2.
    Middle,
}

/// The largest wheel delta reported, in thousandths, either way: far beyond any real turn or
/// swipe in one event, so the conversion below never overflows.
pub const WHEEL_THOUSANDTHS_MAX: i32 = 1_000_000_000;

/// A wheel event's vertical delta (on macOS, `scrollingDeltaY`) in whole thousandths, rounded,
/// clamped to [`WHEEL_THOUSANDTHS_MAX`] either way; a delta that is not a number is none.
pub fn wheel_thousandths(delta: f64) -> i32 {
    if !delta.is_finite() {
        return if delta.is_nan() {
            0
        } else if delta > 0.0 {
            WHEEL_THOUSANDTHS_MAX
        } else {
            -WHEEL_THOUSANDTHS_MAX
        };
    }
    let limit = f64::from(WHEEL_THOUSANDTHS_MAX);
    let scaled = (delta * 1000.0).round().clamp(-limit, limit);
    assert!(scaled.abs() <= limit, "clamped");
    #[allow(clippy::cast_possible_truncation, reason = "clamped to the i32 range above")]
    let thousandths = scaled as i32;
    assert!(thousandths == 0 || (thousandths > 0) == (delta > 0.0), "the delta's sign");
    thousandths
}

/// How a frame is fitted into a view (`fit`): scaled as large as fits with its aspect kept and
/// centred, the rest of the view left black (letterboxed or pillarboxed). `scale` is view units
/// a frame pixel and `offset` the frame's top-left corner in the view, from its top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f64,
    pub offset: (f64, f64),
}

/// The largest side a view or frame may have, in pixels or points: far past any screen.
pub const VIEW_SIDE_MAX: f64 = 65_536.0;

/// How a `frame` (pixels) fits a `view` (points or pixels): the one scale both sides take, so
/// that pixels stay square, and the centring offset. A view with no area fits nothing (scale 0).
pub fn fit(frame: (u32, u32), view: (f64, f64)) -> Fit {
    assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
    let usable = |side: f64| if side.is_finite() { side.clamp(0.0, VIEW_SIDE_MAX) } else { 0.0 };
    let (width, height) = (usable(view.0), usable(view.1));
    let (frame_width, frame_height) = (f64::from(frame.0), f64::from(frame.1));
    let scale = (width / frame_width).min(height / frame_height);
    let offset = ((width - frame_width * scale) / 2.0, (height - frame_height * scale) / 2.0);
    assert!(scale >= 0.0 && scale.is_finite(), "a scale");
    assert!(offset.0 >= -1.0e-9 && offset.1 >= -1.0e-9, "inside the view");
    assert!(offset.0 < 1.0e-9 || offset.1 < 1.0e-9, "bars on two sides at most");
    Fit { scale, offset }
}

impl Fit {
    /// A view point as a frame position (outside the frame where the view's bars are).
    pub fn to_frame(&self, (x, y): (f64, f64)) -> (f64, f64) {
        assert!(self.scale >= 0.0, "a scale");
        if self.scale == 0.0 {
            return (-1.0, -1.0);
        }
        let found = ((x - self.offset.0) / self.scale, (y - self.offset.1) / self.scale);
        assert!(found.0.is_finite() || !x.is_finite(), "a position for a position");
        found
    }

    /// A frame position as a view point.
    pub fn to_view(&self, (x, y): (f64, f64)) -> (f64, f64) {
        assert!(self.scale >= 0.0, "a scale");
        let found = (self.offset.0 + x * self.scale, self.offset.1 + y * self.scale);
        assert!(found.0 >= self.offset.0 || x < 0.0, "right of the bar for a frame position");
        found
    }

    /// The frame's place in whole view pixels, (x, y, width, height) from the view's top-left,
    /// rounded to the nearest pixel so the bars on either side differ by one at most.
    pub fn pixels(&self, frame: (u32, u32)) -> (u32, u32, u32, u32) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let whole = |value: f64| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let rounded = value.round().clamp(0.0, VIEW_SIDE_MAX) as u32;
            rounded
        };
        let size = (whole(f64::from(frame.0) * self.scale), whole(f64::from(frame.1) * self.scale));
        let placed = (whole(self.offset.0), whole(self.offset.1), size.0, size.1);
        assert!(f64::from(placed.0) <= VIEW_SIDE_MAX && f64::from(placed.1) <= VIEW_SIDE_MAX);
        assert!(f64::from(placed.2) <= VIEW_SIDE_MAX, "a view's width at most");
        placed
    }
}

/// Where a confined pointer goes (frame pixels) when the mouse moves by `delta` view points,
/// the view showing the frame at `scale` points a pixel: as far as the mouse moved, held inside
/// the frame so that its edges, where the view scrolls, are always reachable.
pub fn glide(at: (f64, f64), delta: (f64, f64), scale: f64, frame: (u32, u32)) -> (f64, f64) {
    assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
    let last = (f64::from(frame.0 - 1), f64::from(frame.1 - 1));
    let step = |d: f64| if d.is_finite() && scale > 0.0 { d / scale } else { 0.0 };
    let inside = |v: f64, high: f64| if v.is_finite() { v.clamp(0.0, high) } else { 0.0 };
    let moved = (inside(at.0 + step(delta.0), last.0), inside(at.1 + step(delta.1), last.1));
    assert!((0.0..=last.0).contains(&moved.0), "inside the frame's width");
    assert!((0.0..=last.1).contains(&moved.1), "inside the frame's height");
    moved
}

/// A window's content size, in points, for a frame of `frame` pixels on a screen whose usable
/// area is `room` points: the frame's own size when it fits, else scaled down, aspect kept, to
/// the room left under a title bar of [`TITLE_BAR_POINTS`].
pub fn content_for(frame: (u32, u32), room: (f64, f64)) -> (f64, f64) {
    assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
    let room = (room.0.clamp(1.0, VIEW_SIDE_MAX), (room.1 - TITLE_BAR_POINTS).max(1.0));
    let (width, height) = (f64::from(frame.0), f64::from(frame.1));
    let scale = (room.0 / width).min(room.1 / height).min(1.0);
    let content = ((width * scale).floor().max(1.0), (height * scale).floor().max(1.0));
    assert!(content.0 <= room.0 && content.1 <= room.1.max(1.0), "inside the room");
    assert!(content.0 <= width && content.1 <= height, "never larger than the frame");
    content
}

/// The points a window's title bar takes above its content, kept free when sizing a window.
pub const TITLE_BAR_POINTS: f64 = 32.0;

/// A screen: its whole area and the part windows may use (without the menu bar and the Dock),
/// as (x, y, width, height) in points from the bottom-left of the main screen, and its backing
/// scale (2 on a Retina screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub frame: (f64, f64, f64, f64),
    pub visible: (f64, f64, f64, f64),
    pub scale: f64,
}

/// One display mode a screen offers (`DX7Screen::EnumVideoModeCallback`'s record): its size in
/// pixels (points on macOS, as the frame is sized there), its refresh rate in hertz (0 when the
/// system gives none) and its bits a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub bits: u32,
}

/// Input and window changes, in the order they happened. Positions are in frame pixels from the
/// top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The window was closed.
    Closed,
    /// A key went down. A key held reports this once, as DirectInput's buffered keyboard reports
    /// only changes to the original (`ISKeyboard::Refresh` 1004becc): the system's own repeats
    /// are [`Event::KeyRepeat`].
    KeyDown(Key),
    KeyUp(Key),
    /// The system repeated a held key (its typematic repeat; its characters still type, as
    /// `WM_CHAR` repeats for the original). No game key takes it; the app retimes text editing
    /// keys by the original's own repeat instead.
    KeyRepeat(Key),
    MouseMoved {
        x: i32,
        y: i32,
    },
    MouseDown {
        button: Button,
        x: i32,
        y: i32,
    },
    MouseUp {
        button: Button,
        x: i32,
        y: i32,
    },
    /// A character typed (after the key that typed it), for text entry; control characters and
    /// function keys type none.
    Text(char),
    /// A key pressed with Command (macOS) held: the port's own window shortcuts, never a game
    /// key, so it is reported apart and types nothing.
    Shortcut(Key),
    /// The window gained (`true`) or lost the keyboard and mouse: the application became or
    /// stopped being the active one with this window its key window. A confined cursor is
    /// released on losing them ([`Window::set_cursor_confined`]).
    Focus(bool),
    /// The wheel turned or the trackpad scrolled: the vertical delta in thousandths, positive
    /// away from the person (the content moving down, as AppKit reports it). A mouse wheel's
    /// delta is in lines, one a notch; a `precise` delta is a trackpad's, in points.
    Wheel {
        delta_y_thousandths: i32,
        precise: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// This operating system has no platform layer yet.
    Unsupported,
    /// The system refused to make the window or its parts.
    System,
    /// A frame's size does not match its pixels, or is zero.
    BadFrame,
}

/// A window showing frames of `width × height` pixels.
#[derive(Debug)]
pub struct Window {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    inner: system::Window,
    width: u32,
    height: u32,
}

impl Window {
    /// Opens a window whose content is `width × height` pixels.
    pub fn open(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let inner = system::Window::open(title, width, height)?;
            assert!(width <= 8192 && height <= 8192, "checked above");
            let window = Window { inner, width, height };
            assert_eq!(window.size(), (width, height), "opened as asked");
            Ok(window)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = title;
            Err(Error::Unsupported)
        }
    }

    /// A window as [`Window::open`] makes it, but never put on the screen: for tests, which must
    /// not disturb whoever is at the machine. On macOS and Linux (never mapped on its X server).
    pub fn unshown(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let inner = system::Window::unshown(title, width, height)?;
            assert!(width <= 8192 && height <= 8192, "checked above");
            assert!(width > 0 && height > 0, "a frame with pixels");
            Ok(Window { inner, width, height })
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            let _ = title;
            Err(Error::Unsupported)
        }
    }

    /// Whether none of the window can be seen (in the Dock, hidden, covered, on another Space,
    /// the screen asleep; on Windows only minimized): no display paces its frames then.
    pub fn hidden(&self) -> bool {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let hidden = self.inner.hidden();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let hidden = false;
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        hidden
    }

    /// Whether the window is on its way into or out of full screen, which takes macOS about a
    /// second: it can neither be moved nor switched again until then.
    pub fn changing(&self) -> bool {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(target_os = "macos")]
        let changing = self.inner.changing();
        #[cfg(not(target_os = "macos"))]
        let changing = false;
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        changing
    }

    /// Keeps the machine and its screen awake, and the program at full speed behind other
    /// windows, while a game runs (`true`), or lets them rest. On Windows an open window is at
    /// full speed anyway.
    pub fn set_awake(&mut self, awake: bool) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_awake(awake);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = awake;
        assert!(self.width <= 8192 && self.height <= 8192, "the frame keeps its size");
    }

    /// The frame size the window was opened with.
    pub fn size(&self) -> (u32, u32) {
        assert!(self.width > 0 && self.height > 0);
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        (self.width, self.height)
    }

    /// Takes the events that arrived since the last call, without waiting, into `events`.
    pub fn poll(&mut self, events: &mut Vec<Event>) {
        let before = events.len();
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.poll((self.width, self.height), events);
        assert!(events.len() >= before, "polling only adds");
    }

    /// Switches the window into or out of full screen; the frame keeps its size and is scaled to
    /// the screen.
    pub fn toggle_fullscreen(&mut self) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.toggle_fullscreen();
        assert!(self.width <= 8192 && self.height <= 8192, "the frame keeps its size");
    }

    /// Whether the window takes its whole screen.
    pub fn is_fullscreen(&self) -> bool {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let full = self.inner.is_fullscreen();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let full = false;
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        full
    }

    /// Changes the frame size the window shows (a new resolution) to `width × height`. The
    /// window keeps its size unless `resize_window`, when a window not in full screen takes the
    /// frame's size, scaled down to fit its screen ([`content_for`]). Frames are scaled to the
    /// window with their aspect kept ([`fit`]) either way.
    pub fn set_frame_size(
        &mut self,
        width: u32,
        height: u32,
        resize_window: bool,
    ) -> Result<(), Error> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::BadFrame);
        }
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        let old = (self.width, self.height);
        (self.width, self.height) = (width, height);
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_frame_size((old, (width, height)), resize_window);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = old;
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = resize_window;
        assert_eq!(self.size(), (width, height), "the frame asked for");
        Ok(())
    }

    /// Confines the cursor to the frame, or frees it. While confined (and only while the window
    /// has focus) the system's cursor stays hidden and inside the window, and the mouse's own
    /// counts move the position events report by the original's law, held inside the frame
    /// ([`Window::set_pointer_speed`]): what the original has from DirectInput's exclusive mouse. Losing focus releases it at once, the
    /// system's cursor reappearing where the frame's pointer was; asking again re-confines.
    pub fn set_cursor_confined(&mut self, confined: bool) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_cursor_confined(confined, (self.width, self.height));
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = confined;
        assert!(!self.cursor_confined() || confined, "confined only when asked");
    }

    /// The mouse sensitivity a confined pointer moves by: the options' value (the slider over
    /// 100), held at the form's least, 0.01. A confined pointer moves by the mouse's own counts
    /// through the original's law (`RTSMouse::UpdateFromDevice` 00510e5d): on Windows raw input's
    /// relative counts, on macOS the mice's own counts through the HID manager (the events' whole deltas when it is refused). Until set, the options' default,
    /// 0.3125.
    pub fn set_pointer_speed(&mut self, sensitivity: f32) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_pointer_speed(sensitivity);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = sensitivity;
        assert!(self.width <= 8192 && self.height <= 8192, "the frame keeps its size");
    }

    /// Holds the confined pointer where it is while the grab scroll's middle button is down
    /// (`RTSMouse`'s `+0xa4`, which `UpdateFromDevice` 00510e5d tests): the mouse's counts
    /// still come ([`Window::take_counts`]). Let go with `false`.
    pub fn set_pointer_frozen(&mut self, frozen: bool) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_pointer_frozen(frozen);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = frozen;
        assert!(self.width <= 8192 && self.height <= 8192, "the frame keeps its size");
    }

    /// Puts a confined pointer in the middle of the frame, each side halved as a whole number:
    /// `FinishCinematic_005a1c33` writes the screen's halves into `RTSMouse` and clamps it. The
    /// next poll reports it. Nothing while the cursor is the system's own.
    pub fn centre_pointer(&mut self) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        if self.inner.cursor_confined() {
            self.inner.centre_pointer((self.width, self.height));
        }
    }

    /// The mouse's own counts since the last call, while the cursor is confined and they come:
    /// DirectInput's relative counts for the original (read by `EEUIEGrabScroll::ProcessEvent`
    /// 005c8f00), here raw input's on Windows and the HID manager's, before the system's
    /// acceleration, on macOS. Right and down are positive. None when none are available (not
    /// confined, no device read), so the caller follows the pointer's own travel instead.
    pub fn take_counts(&mut self) -> Option<(i64, i64)> {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let counts = self.inner.take_counts();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let counts = None;
        assert!(counts.is_none() || self.cursor_confined(), "counts only while confined");
        counts
    }

    /// Whether the cursor is confined now (asked for, and the window has focus).
    pub fn cursor_confined(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let confined = self.inner.cursor_confined();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let confined = false;
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        assert!(self.width <= 8192 && self.height <= 8192, "a bounded frame");
        confined
    }

    /// The window's content area (x, y, width, height) in screen points from the bottom-left
    /// of the main screen, to remember; none in full screen, which has no place of its own.
    pub fn placement(&self) -> Option<(f64, f64, f64, f64)> {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let placed = (!self.inner.is_fullscreen()).then(|| self.inner.content_rect());
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let placed = None;
        assert!(placed.is_none_or(|p: (f64, f64, f64, f64)| p.2 >= 0.0 && p.3 >= 0.0), "a size");
        placed
    }

    /// Puts the window's content area at `placement` (as [`Window::placement`] gives it).
    pub fn place(&mut self, placement: (f64, f64, f64, f64)) {
        let sides = 1.0..=VIEW_SIDE_MAX;
        if !sides.contains(&placement.2) || !sides.contains(&placement.3) {
            return;
        }
        assert!(placement.2 >= 1.0 && placement.3 >= 1.0, "a content area with room");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.place(placement);
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
    }

    /// The screens attached, the main one first.
    pub fn screens(&self) -> Vec<Screen> {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let found = self.inner.screens();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let found = Vec::new();
        assert!(found.len() <= 64, "a few screens");
        assert!(found.iter().all(|s| s.scale > 0.0), "each with a backing scale");
        found
    }

    /// Screen `index`'s display modes (its place in [`Window::screens`]), in the system's
    /// order, each refresh rate its own; empty with no such screen or no platform layer.
    pub fn display_modes(&self, index: u32) -> Vec<DisplayMode> {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let found = self.inner.display_modes(index);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let found = {
            let _ = index;
            Vec::new()
        };
        assert!(found.len() <= 4096, "a card's modes");
        assert!(found.iter().all(|m| m.bits > 0), "each with a depth");
        found
    }

    /// Moves the window, keeping its size where it fits, to the middle of screen `index`, so
    /// that full screen takes that screen. False, doing nothing, with no such screen or in full
    /// screen.
    pub fn move_to_screen(&mut self, index: u32) -> bool {
        let screens = self.screens();
        let Some(screen) = screens.get(index as usize) else { return false };
        if self.is_fullscreen() {
            return false;
        }
        assert!(screen.visible.2 > 0.0 && screen.visible.3 > 0.0, "a screen with room");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.centre_on(screen.visible);
        assert!(!self.is_fullscreen(), "moved as a window");
        true
    }

    /// The size of the window's content in points (width, height) and the backing scale of the
    /// screen it is on (2 on a Retina screen: a point is 2 × 2 device pixels). A frame that
    /// follows the window takes its size from this (`app::display`). None without a window.
    pub fn view_size(&self) -> Option<(f64, f64, f64)> {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let found = Some(self.inner.view_size());
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let found = None::<(f64, f64, f64)>;
        assert!(
            found.is_none_or(|(w, h, s): (f64, f64, f64)| w >= 0.0 && h >= 0.0 && s >= 1.0),
            "a size and a scale"
        );
        found
    }

    /// Hides the system's arrow over the window while the game draws its own pointer, or shows
    /// it again.
    pub fn set_cursor_hidden(&mut self, hidden: bool) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.set_cursor_hidden(hidden);
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let _ = hidden;
        assert!(self.width <= 8192 && self.height <= 8192, "the frame keeps its size");
    }

    /// Whether the window is on screen, and its frame (x, y, width, height) in screen points from
    /// the bottom-left of the main screen.
    pub fn visible(&self) -> (bool, (f64, f64, f64, f64)) {
        assert!(self.width > 0 && self.height > 0, "an open window has a size");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        let state = self.inner.visible();
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        let state = (false, (0.0, 0.0, 0.0, 0.0));
        assert!(state.1.2 >= 0.0 && state.1.3 >= 0.0);
        state
    }

    /// Shows a frame: `pixels` row by row from the top, each `0x00RRGGBB`.
    pub fn present(&mut self, pixels: &[u32]) -> Result<(), Error> {
        let expected = u64::from(self.width) * u64::from(self.height);
        if pixels.len() as u64 != expected {
            return Err(Error::BadFrame);
        }
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        self.inner.present(pixels, self.width, self.height)?;
        assert_eq!(pixels.len() as u64, expected);
        assert!(expected > 0, "frames have pixels");
        Ok(())
    }
}

/// Sound output: interleaved signed 16-bit stereo at one rate, played as it is pushed.
pub struct Audio {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    inner: system_audio::Audio,
}

impl core::fmt::Debug for Audio {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        assert_eq!(self.inner.queued() % 2, 0, "whole frames wait");
        f.write_str("Audio")
    }
}

impl Audio {
    /// Opens the system's sound output at `rate` frames a second. On macOS and Windows one that
    /// does not open yet is no error: the samples go unheard, in time, and it is tried again.
    pub fn open(rate: u32) -> Result<Audio, Error> {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let inner = system_audio::Audio::open(rate)?;
            assert!(rate > 0, "an open output has a rate");
            Ok(Audio { inner })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = rate;
            Err(Error::Unsupported)
        }
    }

    /// Queues samples to play; returns how many were taken (whole frames).
    pub fn push(&mut self, samples: &[i16]) -> usize {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let taken = self.inner.push(samples);
            assert!(taken <= samples.len() && taken % 2 == 0, "whole frames of what was given");
            taken
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            let _ = samples;
            0
        }
    }

    /// How many times the samples ran out while they played; none where that is not counted
    /// (only macOS counts yet).
    pub fn underruns(&self) -> Option<u64> {
        #[cfg(target_os = "macos")]
        let counted = Some(self.inner.underruns());
        #[cfg(not(target_os = "macos"))]
        let counted = None;
        counted
    }

    /// Samples waiting to play.
    pub fn queued(&self) -> usize {
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        {
            let queued = self.inner.queued();
            assert_eq!(queued % 2, 0, "whole frames wait");
            assert!(queued <= 1 << 20, "a bounded queue");
            queued
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
        {
            0
        }
    }
}

/// Tells the person `text` under `title` in a box of the system's, and waits until it is
/// answered: for what must be said before there is a window, by a program started without a
/// terminal. False where no box can be shown.
pub fn tell(title: &str, text: &str) -> bool {
    if title.is_empty() || text.is_empty() || title.len() + text.len() > 1 << 16 {
        return false;
    }
    #[cfg(target_os = "macos")]
    let told = macos_tell::tell(title, text);
    #[cfg(target_os = "windows")]
    let told = windows_process::tell(title, text);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let told = false;
    assert!(!title.is_empty() && !text.is_empty(), "something was said");
    assert!(title.len() + text.len() <= 1 << 16, "bounded");
    told
}

/// Sends everything this program and those it starts print to the end of the file at `path`:
/// a program started without a terminal has its output thrown away. False, changing nothing,
/// when the file does not open, and on Windows when the console is not this process's alone
/// ([`own_console`]), which is let go with it.
pub fn print_to(path: &std::path::Path) -> bool {
    if path.as_os_str().is_empty() {
        return false;
    }
    #[cfg(target_os = "macos")]
    let sent = macos_tell::print_to(path);
    #[cfg(target_os = "windows")]
    let sent = windows_process::print_to(path);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let sent = false;
    assert!(!path.as_os_str().is_empty(), "a file");
    assert!(!sent || path.exists(), "the file is there");
    sent
}

/// Whether the program stands on a console the system made for it alone, as Windows does for one
/// started by a double click in its Explorer. Never on the other systems.
pub fn own_console() -> bool {
    #[cfg(target_os = "windows")]
    let own = windows_process::own_console();
    #[cfg(not(target_os = "windows"))]
    let own = false;
    assert!(!own || cfg!(target_os = "windows"), "only Windows makes one");
    own
}

/// The TrueType file of a font face the system has, by its name (`Arial`, `Tahoma`), regular or
/// bold: the game ships no fonts and asks the system for its faces by name. On macOS the path
/// where the supplemental faces live (whether or not the file is there); on Windows the file
/// the system's font table names (`HKLM\...\Fonts`, `Arial Bold (TrueType)`), under the fonts
/// folder; on Linux the file in the system's or the user's font folders, Arial, Times New Roman
/// and Courier New standing in as their Liberation faces (`linux_fonts`); none elsewhere, or for
/// a face the system lacks or a name with a path in it.
pub fn font_file(face: &str, bold: bool) -> Option<String> {
    if face.is_empty() || face.len() > 256 || face.contains(['/', '\\', '\0']) {
        return None;
    }
    #[cfg(target_os = "macos")]
    let found = Some(if bold {
        format!("/System/Library/Fonts/Supplemental/{face} Bold.ttf")
    } else {
        format!("/System/Library/Fonts/Supplemental/{face}.ttf")
    });
    #[cfg(target_os = "windows")]
    let found = windows::font_file(face, bold);
    #[cfg(target_os = "linux")]
    let found = linux_fonts::font_file(face, bold);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let found = {
        let _ = bold;
        None::<String>
    };
    assert!(found.as_ref().is_none_or(|f| f.to_ascii_lowercase().ends_with(".ttf")), "TrueType");
    assert!(found.as_ref().is_none_or(|f| f.len() < 4096), "a path of sane length");
    found
}

/// The bold face's TrueType file of the face whose regular file is `regular` (a path
/// [`font_file`] gave): the chat writes its speakers in their face's bold. On macOS the
/// supplemental faces are named `Tahoma.ttf` and `Tahoma Bold.ttf`; on Windows the files follow
/// no rule (`tahoma.ttf` and `tahomabd.ttf`), so the system's font table is asked which face
/// `regular` is and where that face's bold is; on Linux it is the file beside `regular` named as
/// it is with `Bold` or `bd`. None for a file that is not TrueType, a face the
/// table does not hold, or one with no bold, and on other systems.
pub fn bold_font_file(regular: &str) -> Option<String> {
    let lower = regular.to_ascii_lowercase();
    if regular.len() > 4096 || regular.contains('\0') || !lower.ends_with(".ttf") {
        return None;
    }
    #[cfg(target_os = "macos")]
    let found = Some(if regular.ends_with(" Bold.ttf") {
        regular.to_owned()
    } else {
        format!("{} Bold.ttf", &regular[..regular.len() - 4])
    });
    #[cfg(target_os = "windows")]
    let found = windows::bold_font_file(regular);
    #[cfg(target_os = "linux")]
    let found = linux_fonts::bold_font_file(regular);
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    let found = None::<String>;
    assert!(found.as_ref().is_none_or(|f| f.to_ascii_lowercase().ends_with(".ttf")), "TrueType");
    assert!(found.as_ref().is_none_or(|f| f.len() < 8192), "a path of sane length");
    found
}

/// Decodes a compressed sound file held in memory (an MP3, as the campaigns' voices are) into
/// interleaved signed 16-bit stereo at `rate` frames a second, with the system's codecs.
pub fn decode_sound(bytes: &[u8], rate: u32) -> Result<Vec<i16>, Error> {
    assert!(rate > 0, "a rate to decode at");
    #[cfg(target_os = "macos")]
    {
        let samples = macos_decode::decode(bytes, rate)?;
        assert_eq!(samples.len() % 2, 0, "whole stereo frames");
        assert!(!bytes.is_empty(), "decoded from something");
        Ok(samples)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = bytes;
        Err(Error::Unsupported)
    }
}

/// Converts `ticks` of a timebase that runs `numerator / denominator` nanoseconds a tick into
/// nanoseconds, rounding down and saturating (at `u64::MAX` nanoseconds, over 580 years).
///
/// On Apple silicon the timebase is 125 / 3 (24 MHz ticks); on Intel it is 1 / 1. The product is
/// taken in 128 bits so that neither ratio overflows over any span a program runs.
pub fn ticks_to_nanoseconds(ticks: u64, numerator: u32, denominator: u32) -> u64 {
    assert!(numerator > 0, "a timebase runs forward");
    assert!(denominator > 0, "a timebase has a denominator");
    let wide = u128::from(ticks) * u128::from(numerator) / u128::from(denominator);
    let nanoseconds = u64::try_from(wide).unwrap_or(u64::MAX);
    assert!(numerator < denominator || nanoseconds >= ticks, "no slower than one a tick");
    assert!(numerator > denominator || nanoseconds <= ticks, "no faster than one a tick");
    nanoseconds
}

/// A monotonic high-resolution clock, in nanoseconds since it was started. On macOS it reads
/// `mach_absolute_time` scaled by `mach_timebase_info`; it never runs backward and does not
/// move with the wall clock. Elsewhere it falls back to the standard library's monotonic clock.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    timebase: (u32, u32),
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    origin: u64,
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    origin: std::time::Instant,
}

impl Clock {
    /// Starts a clock at zero now.
    pub fn start() -> Result<Clock, Error> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let timebase = system_clock::timebase().ok_or(Error::System)?;
            assert!(timebase.0 > 0 && timebase.1 > 0, "a usable timebase");
            let origin = system_clock::ticks();
            assert!(system_clock::ticks() >= origin, "ticks never go back");
            Ok(Clock { timebase, origin })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Ok(Clock { origin: std::time::Instant::now() })
        }
    }

    /// Nanoseconds since the clock started: never less than an earlier reading's.
    pub fn nanoseconds(&self) -> u64 {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let now = system_clock::ticks();
            assert!(self.timebase.0 > 0 && self.timebase.1 > 0, "a usable timebase");
            assert!(now >= self.origin, "the clock is monotonic");
            ticks_to_nanoseconds(now - self.origin, self.timebase.0, self.timebase.1)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            u64::try_from(self.origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
        }
    }

    /// The time since the clock started.
    pub fn elapsed(&self) -> std::time::Duration {
        let nanoseconds = self.nanoseconds();
        let elapsed = std::time::Duration::from_nanos(nanoseconds);
        assert_eq!(u128::from(nanoseconds), elapsed.as_nanos(), "exact");
        assert!(self.nanoseconds() >= nanoseconds, "a later reading is never earlier");
        elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, WHEEL_THOUSANDTHS_MAX, ticks_to_nanoseconds, wheel_thousandths};

    /// Each key has one scan code and each scan code one key; the named keys map where the
    /// game's hot keys expect them (Tab 0x0f, the arrows, the digits 1 to 9 from 0x02).
    #[test]
    fn keys_map_to_distinct_scan_codes() {
        let table = super::SCAN_CODES;
        for (at, (key, code)) in table.iter().enumerate() {
            assert!(table[at + 1..].iter().all(|(k, c)| k != key && c != code), "distinct");
        }
        assert_eq!(super::scan_code(super::KEY_TAB), Some(0x0f));
        assert_eq!(super::scan_code(super::KEY_UP), Some(0xc8));
        assert_eq!(super::scan_code(super::KEY_DOWN), Some(0xd0));
        for (n, key) in super::KEY_DIGITS.iter().enumerate() {
            assert_eq!(super::scan_code(*key), Some(0x02 + u8::try_from(n).unwrap()));
        }
        assert_eq!(super::scan_code(super::KEY_ZERO), Some(0x0b));
        assert_eq!(super::scan_code(super::KEY_SHIFT), None, "modifiers are not hot keys");
    }

    /// Apple silicon's 125 / 3 timebase makes 24 million ticks a second; Intel's 1 / 1 is
    /// nanoseconds already; a long span saturates instead of overflowing.
    #[test]
    fn timebase_ticks_become_nanoseconds() {
        assert_eq!(ticks_to_nanoseconds(24_000_000, 125, 3), 1_000_000_000, "a second");
        assert_eq!(ticks_to_nanoseconds(1_200_000, 125, 3), 50_000_000, "a 50 ms tick");
        assert_eq!(ticks_to_nanoseconds(1, 125, 3), 41, "rounded down");
        assert_eq!(ticks_to_nanoseconds(123_456_789, 1, 1), 123_456_789, "Intel");
        assert_eq!(ticks_to_nanoseconds(0, 125, 3), 0);
        assert_eq!(ticks_to_nanoseconds(u64::MAX, 125, 3), u64::MAX, "saturates");
        assert_eq!(ticks_to_nanoseconds(u64::MAX, 3, 125), 442_721_857_769_029_238, "no overflow");
    }

    /// The clock runs forward from zero and agrees with the standard library's to within a
    /// generous margin over a short sleep.
    #[test]
    fn the_clock_runs_forward_in_nanoseconds() {
        let clock = Clock::start().expect("a clock");
        let reference = std::time::Instant::now();
        let first = clock.nanoseconds();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let second = clock.nanoseconds();
        let slept = u64::try_from(reference.elapsed().as_nanos()).expect("short");
        assert!(second >= first, "monotonic");
        assert!(second - first >= 20_000_000, "at least the sleep");
        assert!(second.abs_diff(slept) < 50_000_000, "agrees with the system's clock");
    }

    /// Faces are found by name, bold apart from regular, and a name with a path in it is none
    /// (on Windows from the system's font table, where Arial is always installed).
    #[test]
    fn font_faces_are_found_by_name() {
        assert_eq!(super::font_file("../Arial", false), None, "no paths");
        assert_eq!(super::font_file("", false), None, "no name");
        #[cfg(target_os = "windows")]
        {
            let regular = super::font_file("Arial", false).expect("Arial is a system face");
            let bold = super::font_file("Arial", true).expect("and its bold");
            assert!(regular.to_ascii_lowercase().ends_with("\\fonts\\arial.ttf"), "{regular}");
            assert!(std::path::Path::new(&bold).exists() && regular != bold, "{bold}");
            assert_eq!(super::font_file("No Such Face Here", false), None);
        }
        #[cfg(target_os = "macos")]
        assert!(super::font_file("Arial", true).is_some_and(|f| f.ends_with("Arial Bold.ttf")));
    }

    /// A regular face's file leads to its bold's, which is the face's own bold by name (on
    /// Windows through the font table: `tahoma.ttf` to `tahomabd.ttf`); a bold file is its own
    /// bold, and a file that is not TrueType has none.
    #[test]
    fn bold_faces_are_found_from_regular_files() {
        assert_eq!(super::bold_font_file("arial.fon"), None, "not TrueType");
        assert_eq!(super::bold_font_file(""), None, "no file");
        #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
        for face in ["Arial", "Tahoma", "Times New Roman", "Courier New"] {
            let (Some(regular), Some(bold)) =
                (super::font_file(face, false), super::font_file(face, true))
            else {
                continue;
            };
            assert_eq!(super::bold_font_file(&regular).as_deref(), Some(bold.as_str()), "{face}");
            assert_eq!(super::bold_font_file(&bold).as_deref(), Some(bold.as_str()), "{face}");
        }
        #[cfg(target_os = "windows")]
        {
            let regular = super::font_file("Tahoma", false).expect("Tahoma is a system face");
            let bold = super::bold_font_file(&regular).expect("and has a bold");
            assert!(bold.to_ascii_lowercase().ends_with("\\fonts\\tahomabd.ttf"), "{bold}");
            assert_eq!(super::bold_font_file("C:\\nowhere\\no-such-face.ttf"), None);
        }
        #[cfg(target_os = "macos")]
        assert_eq!(
            super::bold_font_file("/System/Library/Fonts/Supplemental/Tahoma.ttf").as_deref(),
            Some("/System/Library/Fonts/Supplemental/Tahoma Bold.ttf")
        );
    }

    /// The sound output opens, takes whole frames of silence (nothing is heard), holds them
    /// queued until played, and closes; a machine without an output device skips.
    #[test]
    fn audio_takes_silence_and_closes() {
        let Ok(mut audio) = super::Audio::open(44_100) else { return };
        let silence = [0i16; 4096];
        assert_eq!(audio.push(&silence[..4095]), 4094, "whole stereo frames only");
        assert!(audio.queued() <= 4094, "no more than was pushed");
        assert_eq!(audio.queued() % 2, 0, "whole frames wait");
        drop(audio);
    }

    /// Wheel deltas become thousandths, rounded, signed as given, clamped, and NaN is none.
    #[test]
    fn wheel_deltas_become_thousandths() {
        assert_eq!(wheel_thousandths(1.0), 1000, "a notch, a line");
        assert_eq!(wheel_thousandths(-0.1), -100, "an accelerated fraction");
        assert_eq!(wheel_thousandths(2.4996), 2500, "rounded");
        assert_eq!(wheel_thousandths(0.0), 0);
        assert_eq!(wheel_thousandths(f64::NAN), 0, "not a number is no turn");
        assert_eq!(wheel_thousandths(1.0e300), WHEEL_THOUSANDTHS_MAX, "clamped");
        assert_eq!(wheel_thousandths(f64::NEG_INFINITY), -WHEEL_THOUSANDTHS_MAX, "clamped");
    }

    /// A 4:3 frame fills a 4:3 view; in a wide view it is pillarboxed, centred, and in a tall
    /// one letterboxed; view points map to frame pixels and back; a view with no area fits
    /// nothing; whole-pixel places round so the two bars differ by one pixel at most.
    #[test]
    fn frames_fit_views_with_their_aspect() {
        let exact = super::fit((800, 600), (1600.0, 1200.0));
        assert_eq!(exact, super::Fit { scale: 2.0, offset: (0.0, 0.0) }, "Retina's double");
        let wide = super::fit((800, 600), (1920.0, 1080.0));
        assert!((wide.scale - 1.8).abs() < 1.0e-12, "the height decides");
        assert!((wide.offset.0 - 240.0).abs() < 1.0e-9 && wide.offset.1 == 0.0, "pillarboxed");
        let tall = super::fit((1280, 1024), (1280.0, 1200.0));
        assert!((tall.scale - 1.0).abs() < 1.0e-12 && (tall.offset.1 - 88.0).abs() < 1.0e-9);
        assert_eq!(wide.to_frame((240.0, 0.0)), (0.0, 0.0), "the frame's corner");
        let back = wide.to_frame(wide.to_view((400.0, 300.0)));
        assert!((back.0 - 400.0).abs() < 1.0e-9 && (back.1 - 300.0).abs() < 1.0e-9, "round trip");
        assert!(wide.to_frame((100.0, 10.0)).0 < 0.0, "a bar is off the frame");
        assert_eq!(super::fit((800, 600), (0.0, 600.0)).scale, 0.0, "no area");
        assert_eq!(super::fit((800, 600), (f64::NAN, 600.0)).to_frame((1.0, 1.0)), (-1.0, -1.0));
        assert_eq!(wide.pixels((800, 600)), (240, 0, 1440, 1080));
        let odd = super::fit((800, 600), (1001.0, 600.0));
        let (x, _, width, _) = odd.pixels((800, 600));
        assert!((1001 - x - width).abs_diff(x) <= 1, "centred to a pixel");
    }

    /// A confined pointer moves by the mouse's points over the scale, stops at the frame's
    /// edges (its last pixel, where edge scrolling starts), and ignores a delta that is not a
    /// number.
    #[test]
    fn a_confined_pointer_glides_inside_the_frame() {
        let frame = (800, 600);
        assert_eq!(super::glide((100.0, 100.0), (10.0, -4.0), 2.0, frame), (105.0, 98.0));
        assert_eq!(super::glide((5.0, 5.0), (-100.0, -100.0), 1.0, frame), (0.0, 0.0));
        assert_eq!(super::glide((795.0, 595.0), (100.0, 100.0), 1.0, frame), (799.0, 599.0));
        assert_eq!(super::glide((10.0, 10.0), (f64::NAN, 1.0), 1.0, frame), (10.0, 11.0));
        assert_eq!(super::glide((10.0, 10.0), (5.0, 5.0), 0.0, frame), (10.0, 10.0), "no view");
    }

    /// A window takes its frame's size when the screen has room, and is scaled down with its
    /// aspect kept when it has not, leaving room for the title bar.
    #[test]
    fn windows_fit_their_screens() {
        assert_eq!(super::content_for((800, 600), (1440.0, 875.0)), (800.0, 600.0));
        let squeezed = super::content_for((1600, 1200), (1440.0, 875.0));
        assert_eq!(squeezed.1, 875.0 - super::TITLE_BAR_POINTS, "the height decides");
        assert!((squeezed.0 / squeezed.1 - 4.0 / 3.0).abs() < 0.01, "4:3 kept");
        assert_eq!(super::content_for((800, 600), (0.0, 0.0)), (1.0, 1.0), "no room at all");
    }
}
