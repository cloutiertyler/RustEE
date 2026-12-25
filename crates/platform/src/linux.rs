//! Linux (64-bit): a window through Xlib (`libX11`, which Wayland desktops serve too, through
//! XWayland), its events polled without blocking, and frames shown with `XPutImage`.
//!
//! Run on Ubuntu 24.04 (arm64, in a virtual machine) under Xvfb (`notes/platform.md` 7.9): the
//! menus and a random map played with the mouse and keys, frames shown; the events' offsets are
//! tested through the real Xlib on a window never mapped. Not yet on a desktop with a window
//! manager. The libraries are opened as the window is (`dlopen`), so building needs no
//! development package, and a machine without X gets an error.
//!
//! Monitors are XRandR's and the scale the desktop's `Xft.dpi` (`crate::linux_screens`); text is
//! typed through Xlib's input method (`crate::linux_text`). A confined pointer is held in the
//! window by a grab and moved by the mouse's own counts (`crate::linux_mouse`, `crate::mouse`),
//! as the original's is; without XInput 2, or with a device that reports places, it is the
//! system's. What it does not do: input methods for Chinese, Japanese or Korean.

use crate::linux_mouse::Mice;
use crate::linux_screens::{Monitor, modes, monitors};
use crate::linux_text::Text;
use crate::{Button, Error, Event, Key};
use std::ffi::{CStr, c_char, c_void};

type Display = *mut c_void;
type Id = u64;

unsafe extern "C" {
    fn dlopen(name: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// `RTLD_NOW`.
const RTLD_NOW: i32 = 2;

/// Opens the library `name`, which stays open for the process's life.
pub(crate) fn library(name: &CStr) -> Result<*mut c_void, Error> {
    assert!(!name.is_empty(), "a library's name");
    // SAFETY: the name is NUL-terminated; a system library's own start-up code is trusted.
    let opened = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
    assert!(name.to_bytes().starts_with(b"lib"), "a library's file");
    if opened.is_null() { Err(Error::Unsupported) } else { Ok(opened) }
}

/// An open library's function `name`; an error without it.
///
/// # Safety
///
/// `F` must be a function pointer of the C function's own signature.
pub(crate) unsafe fn function<F: Copy>(library: *mut c_void, name: &CStr) -> Result<F, Error> {
    assert!(!library.is_null(), "an open library");
    assert_eq!(size_of::<F>(), size_of::<*mut c_void>(), "a function's address");
    // SAFETY: the library is open and the name NUL-terminated.
    let address = unsafe { dlsym(library, name.as_ptr()) };
    if address.is_null() {
        return Err(Error::Unsupported);
    }
    // SAFETY: the sizes are the same, and the caller vouches for the signature.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

/// Declares a table of a library's functions and how it is loaded.
macro_rules! functions {
    ($table:ident { $($field:ident = $name:literal: ($($argument:ty),*) -> $result:ty;)* }) => {
        #[derive(Clone, Copy)]
        struct $table { $($field: unsafe extern "C" fn($($argument),*) -> $result,)* }
        impl $table {
            fn load(library: *mut c_void) -> Result<$table, Error> {
                // SAFETY: each signature is the library's own for that name.
                Ok($table { $($field: unsafe { $crate::linux::function(library, $name) }?,)* })
            }
        }
    };
}
pub(crate) use functions;

functions!(X11 {
    open = c"XOpenDisplay": (*const c_char) -> Display;
    close = c"XCloseDisplay": (Display) -> i32;
    screen = c"XDefaultScreen": (Display) -> i32;
    root = c"XDefaultRootWindow": (Display) -> Id;
    width = c"XDisplayWidth": (Display, i32) -> i32;
    height = c"XDisplayHeight": (Display, i32) -> i32;
    depth = c"XDefaultDepth": (Display, i32) -> i32;
    visual = c"XDefaultVisual": (Display, i32) -> *mut c_void;
    context = c"XDefaultGC": (Display, i32) -> *mut c_void;
    make = c"XCreateSimpleWindow": (Display, Id, i32, i32, u32, u32, u32, Id, Id) -> Id;
    destroy = c"XDestroyWindow": (Display, Id) -> i32;
    title = c"XStoreName": (Display, Id, *const c_char) -> i32;
    select = c"XSelectInput": (Display, Id, i64) -> i32;
    map = c"XMapRaised": (Display, Id) -> i32;
    atom = c"XInternAtom": (Display, *const c_char, i32) -> Id;
    protocols = c"XSetWMProtocols": (Display, Id, *mut Id, i32) -> i32;
    pending = c"XPending": (Display) -> i32;
    next = c"XNextEvent": (Display, *mut Record) -> i32;
    send = c"XSendEvent": (Display, Id, i32, i64, *mut Record) -> i32;
    flush = c"XFlush": (Display) -> i32;
    place = c"XMoveResizeWindow": (Display, Id, i32, i32, u32, u32) -> i32;
    translate = c"XTranslateCoordinates":
        (Display, Id, Id, i32, i32, *mut i32, *mut i32, *mut Id) -> i32;
    warp = c"XWarpPointer": (Display, Id, Id, i32, i32, u32, u32, i32, i32) -> i32;
    grab = c"XGrabPointer": (Display, Id, i32, u32, i32, i32, Id, Id, Id) -> i32;
    ungrab = c"XUngrabPointer": (Display, Id) -> i32;
    lookup = c"XLookupString": (*mut Record, *mut u8, i32, *mut Id, *mut c_void) -> i32;
    repeat = c"XkbSetDetectableAutoRepeat": (Display, i32, *mut i32) -> i32;
    bitmap = c"XCreateBitmapFromData": (Display, Id, *const u8, u32, u32) -> Id;
    cursor = c"XCreatePixmapCursor":
        (Display, Id, Id, *mut Colour, *mut Colour, u32, u32) -> Id;
    define = c"XDefineCursor": (Display, Id, Id) -> i32;
    undefine = c"XUndefineCursor": (Display, Id) -> i32;
    image = c"XCreateImage":
        (Display, *mut c_void, u32, i32, i32, *mut u8, u32, u32, i32, i32) -> *mut c_void;
    put = c"XPutImage":
        (Display, Id, *mut c_void, *mut c_void, i32, i32, i32, i32, u32, u32) -> i32;
    free = c"XFree": (*mut c_void) -> i32;
    reset_saver = c"XResetScreenSaver": (Display) -> i32;
});

/// `XColor`, all black.
#[repr(C)]
#[derive(Default)]
struct Colour {
    pixel: Id,
    red: u16,
    green: u16,
    blue: u16,
    flags: u8,
    pad: u8,
}

/// `XEvent`: a union of 24 `long`s, read field by field at the 64-bit layout's offsets.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Record {
    bytes: [u8; RECORD_BYTES],
}

const RECORD_BYTES: usize = 192;
const _: () = assert!(size_of::<Record>() == 24 * 8, "XEvent");
const _: () = assert!(size_of::<Colour>() == 16, "XColor");

const KEY_PRESS: i32 = 2;
const KEY_RELEASE: i32 = 3;
const BUTTON_PRESS: i32 = 4;
const BUTTON_RELEASE: i32 = 5;
const MOTION: i32 = 6;
const FOCUS_IN: i32 = 9;
const FOCUS_OUT: i32 = 10;
const EXPOSE: i32 = 12;
const CONFIGURE: i32 = 22;
const CLIENT_MESSAGE: i32 = 33;
/// The fields' offsets: `XKeyEvent`, `XButtonEvent` and `XMotionEvent`'s place, the first two's
/// code; `XConfigureEvent`'s size; `XClientMessageEvent`'s window, kind, format and data.
const AT_X: usize = 64;
const AT_Y: usize = 68;
const AT_CODE: usize = 84;
const AT_WIDTH: usize = 56;
const AT_HEIGHT: usize = 60;
const AT_WINDOW: usize = 32;
const AT_KIND: usize = 40;
const AT_FORMAT: usize = 48;
const AT_DATA: usize = 56;
/// The events asked for: keys and buttons both ways, motion, exposure, structure and focus.
const EVENTS: i64 = 0x1 | 0x2 | 0x4 | 0x8 | 0x40 | 0x8000 | 0x2_0000 | 0x20_0000;
/// `SubstructureNotifyMask | SubstructureRedirectMask`, for a request to the window manager.
const TO_MANAGER: i64 = 0x8_0000 | 0x10_0000;
/// Buttons both ways and motion, while the pointer is grabbed.
const GRABBED: u32 = 0x4 | 0x8 | 0x40;
/// `GrabModeAsync` and `ZPixmap`.
const ASYNC: i32 = 1;
const Z_PIXMAP: i32 = 2;
/// Events read a poll at most.
const EVENTS_MAX: u32 = 4096;
/// The largest side a window is taken to have.
const SIDE_MAX: u32 = 16_384;

impl Record {
    const EMPTY: Record = Record { bytes: [0; RECORD_BYTES] };

    fn int(&self, at: usize) -> i32 {
        assert!(at + 4 <= RECORD_BYTES, "inside the record");
        assert_eq!(at % 4, 0, "aligned");
        i32::from_ne_bytes(std::array::from_fn(|i| self.bytes[at + i]))
    }

    fn long(&self, at: usize) -> u64 {
        assert!(at + 8 <= RECORD_BYTES, "inside the record");
        assert_eq!(at % 8, 0, "aligned");
        u64::from_ne_bytes(std::array::from_fn(|i| self.bytes[at + i]))
    }

    /// The record as Xlib's functions take an `XEvent`.
    fn pointer(&mut self) -> *mut c_void {
        let pointer = self.bytes.as_mut_ptr().cast::<c_void>();
        assert!(!pointer.is_null(), "a record");
        assert_eq!(pointer as usize % 8, 0, "aligned as XEvent is");
        pointer
    }

    fn set(&mut self, at: usize, value: &[u8]) {
        assert!(at + value.len() <= RECORD_BYTES, "inside the record");
        assert!(value.len() == 4 || value.len() == 8, "an int or a long");
        self.bytes[at..at + value.len()].copy_from_slice(value);
    }
}

/// A confined pointer's place in whole frame pixels (it is on the frame, 8192 at most).
fn on_frame((x, y): (f64, f64)) -> (i32, i32) {
    #[allow(clippy::cast_possible_truncation, reason = "clamped to a frame's side")]
    let found = (x.floor().clamp(0.0, 8192.0) as i32, y.floor().clamp(0.0, 8192.0) as i32);
    assert!(found.0 >= 0 && found.1 >= 0, "on the frame");
    found
}

/// A monitor's place from the bottom-left of a screen `height` high, as `Screen` gives it.
fn rising(monitor: Monitor, height: f64) -> (f64, f64, f64, f64) {
    assert!(monitor.width > 0 && monitor.height > 0, "a monitor with room");
    let y = height - f64::from(monitor.y) - f64::from(monitor.height);
    let found = (f64::from(monitor.x), y, f64::from(monitor.width), f64::from(monitor.height));
    assert!(found.2 > 0.0 && found.3 > 0.0, "still room");
    found
}

/// The key at X keycode `code`: X numbers keys as the kernel does, plus 8, and the kernel's
/// numbers are the PC's scan codes but for the keys that came later (its extended ones).
fn key_of(code: i32) -> Option<Key> {
    let kernel = u8::try_from(code.checked_sub(8)?).ok()?;
    let scan = match kernel {
        29 | 97 => return Some(crate::KEY_CONTROL),
        42 | 54 => return Some(crate::KEY_SHIFT),
        56 | 100 => return Some(crate::KEY_ALT),
        96 => return Some(crate::KEY_RETURN),
        // Home, Up, Page Up; Left, Right; End, Down, Page Down, Insert, Delete.
        102..=104 => kernel - 102 + 0xc7,
        105 => 0xcb,
        106 => 0xcd,
        107..=111 => kernel - 107 + 0xcf,
        _ => kernel,
    };
    let found = crate::SCAN_CODES.iter().find(|(_, c)| *c == scan).map(|(key, _)| *key);
    assert!(scan != 0 || found.is_none(), "no key is 0");
    assert!(found.is_none() || kernel < 112, "a key the game names");
    found
}

/// `pixels` (a frame of `size`) as a window of `view` shows it: scaled with the nearest pixel to
/// fit, its aspect kept, on black.
fn scaled(pixels: &[u32], size: (u32, u32), view: (u32, u32)) -> Vec<u32> {
    assert_eq!(pixels.len() as u64, u64::from(size.0) * u64::from(size.1), "a whole frame");
    // Within these, two sides multiplied stay within 32 bits.
    assert!(view.0 <= SIDE_MAX && view.1 <= SIDE_MAX, "a window's size");
    assert!(size.0 <= SIDE_MAX && size.1 <= SIDE_MAX, "a frame's size");
    if size == view {
        return pixels.to_vec();
    }
    let mut shown = vec![0u32; view.0 as usize * view.1 as usize];
    let fitted = crate::fit(size, (f64::from(view.0), f64::from(view.1)));
    let (x, y, width, height) = fitted.pixels(size);
    let columns: Vec<usize> =
        (0..width.min(view.0.saturating_sub(x))).map(|at| (at * size.0 / width) as usize).collect();
    for at in 0..height.min(view.1.saturating_sub(y)) {
        let row = (at * size.1 / height) as usize;
        let source = &pixels[row * size.0 as usize..][..size.0 as usize];
        let target = ((y + at) * view.0 + x) as usize;
        for (to, column) in shown[target..].iter_mut().zip(&columns) {
            *to = source[*column];
        }
    }
    shown
}

/// The keyboard and mouse as the window's events leave them, apart from X so that it is tested.
#[derive(Debug, Default)]
struct Held {
    keys: Vec<Key>,
    /// The buttons down: 1 the left, 2 the right, 4 the middle.
    buttons: u8,
    mouse_at: (i32, i32),
}

impl Held {
    /// A key down, its repeat (X sends presses alone while it is held) or up. Alt-Return, and
    /// Control-Alt with any key but a modifier, are the port's own shortcuts.
    fn key(&mut self, key: Key, down: bool) -> Event {
        let held = self.keys.contains(&key);
        self.keys.retain(|k| *k != key);
        if down {
            self.keys.push(key);
        }
        let alt = self.keys.contains(&crate::KEY_ALT);
        let control = self.keys.contains(&crate::KEY_CONTROL);
        let modifier = [crate::KEY_ALT, crate::KEY_CONTROL, crate::KEY_SHIFT].contains(&key);
        let shortcut = alt && !modifier && (control || key == crate::KEY_RETURN);
        assert_eq!(self.keys.contains(&key), down, "followed");
        assert!(self.keys.len() <= crate::SCAN_CODES.len() + 3, "once each");
        match (down, held) {
            (false, _) => Event::KeyUp(key),
            (true, _) if shortcut => Event::Shortcut(key),
            (true, true) => Event::KeyRepeat(key),
            (true, false) => Event::KeyDown(key),
        }
    }

    /// The mouse's move, button or wheel (buttons 4 and 5) at its place.
    fn mouse(&mut self, kind: i32, number: i32) -> Option<Event> {
        let (x, y) = self.mouse_at;
        if kind == MOTION {
            return Some(Event::MouseMoved { x, y });
        }
        let down = kind == BUTTON_PRESS;
        assert!(down || kind == BUTTON_RELEASE, "a mouse's event");
        let (button, bit) = match number {
            1 => (Button::Left, 1),
            2 => (Button::Middle, 4),
            3 => (Button::Right, 2),
            4 if down => return Some(Event::Wheel { delta_y_thousandths: 1000, precise: false }),
            5 if down => return Some(Event::Wheel { delta_y_thousandths: -1000, precise: false }),
            _ => return None,
        };
        self.buttons = if down { self.buttons | bit } else { self.buttons & !bit };
        assert!(self.buttons < 8, "three buttons");
        Some(if down { Event::MouseDown { button, x, y } } else { Event::MouseUp { button, x, y } })
    }

    /// The focus is lost: every key and button held comes up.
    fn let_go(&mut self, events: &mut Vec<Event>) {
        events.extend(self.keys.drain(..).map(Event::KeyUp));
        let (x, y) = self.mouse_at;
        for (bit, button) in [(1, Button::Left), (2, Button::Right), (4, Button::Middle)] {
            if self.buttons & bit != 0 {
                events.push(Event::MouseUp { button, x, y });
            }
        }
        self.buttons = 0;
        assert!(self.keys.is_empty(), "no key held");
        assert_eq!(self.buttons, 0, "no button held");
    }
}

/// An X window showing frames.
pub struct Window {
    x: X11,
    display: Display,
    window: Id,
    root: Id,
    /// `WM_DELETE_WINDOW`, `_NET_WM_STATE` and `_NET_WM_STATE_FULLSCREEN`.
    atoms: [Id; 3],
    blank: Id,
    size: (u32, u32),
    fullscreen: bool,
    focused: bool,
    confined: bool,
    hidden: bool,
    hide_asked: bool,
    held: Held,
    pending: Vec<Event>,
    /// The last frame, shown again when the window is uncovered.
    frame: (Vec<u32>, (u32, u32)),
    /// The input method, none where the system has none (keys then type Latin-1).
    text: Option<Text>,
    /// The desktop's scale: window pixels to a point.
    scale: f64,
    /// The mice's raw motion, the original's law that moves the confined pointer by it, the
    /// pointer's place in frame pixels, and whether counts have come since it was confined.
    mice: Option<Mice>,
    counts: crate::mouse::Counts,
    pointer: (f64, f64),
    raw: bool,
    /// Whether the screen is kept from sleeping, and when the saver was last put off.
    awake: Option<std::time::Instant>,
}

impl std::fmt::Debug for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        assert!(!self.display.is_null(), "an open display");
        assert!(self.window != 0, "a window");
        f.debug_struct("Window").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        assert!(!self.display.is_null(), "an open display");
        assert!(self.window != 0, "a window");
        // The method is closed while its display is open.
        self.text = None;
        // SAFETY: the display and the window are this one's, let go once, any grab with them.
        unsafe {
            (self.x.destroy)(self.display, self.window);
            (self.x.close)(self.display);
        }
    }
}

impl Window {
    pub fn open(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        Window::make(title, width, height, true)
    }

    /// A window as [`Window::open`] makes it, never mapped, so nothing is seen: for tests.
    pub fn unshown(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        Window::make(title, width, height, false)
    }

    fn make(title: &str, width: u32, height: u32, shown: bool) -> Result<Window, Error> {
        assert!(width > 0 && height > 0, "a frame with pixels");
        assert!(width <= SIDE_MAX && height <= SIDE_MAX, "a window's size");
        let name = std::ffi::CString::new(title).map_err(|_| Error::System)?;
        let x11 = library(c"libX11.so.6")?;
        let x = X11::load(x11)?;
        // SAFETY: a null name opens the display the environment names.
        let display = unsafe { (x.open)(std::ptr::null()) };
        if display.is_null() {
            return Err(Error::System);
        }
        let scale = crate::linux_screens::scale(x11, display);
        // The content's size in points is the frame's, in the desktop's pixels.
        let pixels = |side: u32| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            let found = (f64::from(side) * scale).round().min(f64::from(SIDE_MAX)) as u32;
            found.max(1)
        };
        let (width, height) = (pixels(width), pixels(height));
        // SAFETY: the display is open; every identifier used was just given by it; the strings
        // are NUL-terminated, and the arrays live through their calls.
        let (window, root, atoms, blank) = unsafe {
            let root = (x.root)(display);
            if (x.depth)(display, (x.screen)(display)) < 24 {
                (x.close)(display);
                return Err(Error::Unsupported);
            }
            let window = (x.make)(display, root, 0, 0, width, height, 0, 0, 0);
            let atom = |name: &CStr| (x.atom)(display, name.as_ptr(), 0);
            let mut atoms = [
                atom(c"WM_DELETE_WINDOW"),
                atom(c"_NET_WM_STATE"),
                atom(c"_NET_WM_STATE_FULLSCREEN"),
            ];
            let nothing = (x.bitmap)(display, window, [0u8].as_ptr(), 1, 1);
            let (mut black, mut also) = (Colour::default(), Colour::default());
            let blank = (x.cursor)(display, nothing, nothing, &raw mut black, &raw mut also, 0, 0);
            (x.title)(display, window, name.as_ptr());
            (x.select)(display, window, EVENTS);
            (x.protocols)(display, window, atoms.as_mut_ptr(), 1);
            (x.repeat)(display, 1, std::ptr::null_mut());
            if shown {
                (x.map)(display, window);
            }
            (x.flush)(display);
            (window, root, atoms, blank)
        };
        assert!(window != 0, "a window made");
        let text = Text::open(x11, display, window);
        let mice = Mice::open(x11, display, root);
        Ok(Window {
            mice,
            counts: crate::mouse::Counts::default(),
            pointer: (0.0, 0.0),
            raw: false,
            text,
            scale,
            awake: None,
            x,
            display,
            window,
            root,
            atoms,
            blank,
            size: (width, height),
            fullscreen: false,
            focused: true,
            confined: false,
            hidden: false,
            hide_asked: false,
            held: Held::default(),
            pending: Vec::new(),
            frame: (Vec::new(), (0, 0)),
        })
    }

    /// The display the window was made on and its id, for a GLX context to draw on it.
    pub(crate) fn handles(&self) -> (Display, Id) {
        assert!(!self.display.is_null(), "an open display");
        assert!(self.window != 0, "a window");
        (self.display, self.window)
    }

    pub fn poll(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        let before = events.len();
        events.append(&mut self.pending);
        for _ in 0..EVENTS_MAX {
            let mut record = Record::EMPTY;
            // SAFETY: the display is open; an event is waiting when one is taken, so the call
            // does not block, and it fills at most the record's 192 bytes.
            unsafe {
                if (self.x.pending)(self.display) <= 0 {
                    break;
                }
                (self.x.next)(self.display, &raw mut record);
            }
            if let Some(counts) = self.mice.as_mut().and_then(|m| m.counts(record.pointer())) {
                self.moved(counts, frame, events);
                continue;
            }
            let composing = self.text.as_ref().is_some_and(|t| t.filter(record.pointer()));
            self.take(&record, frame, events);
            if !composing {
                self.typed(&mut record, events);
            }
        }
        self.keep_awake();
        assert!(events.len() >= before, "events are only added");
    }

    /// Moves a confined pointer by the mouse's `counts`, as the original's law does.
    fn moved(&mut self, counts: (i64, i64), frame: (u32, u32), events: &mut Vec<Event>) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        if !self.confined {
            return;
        }
        self.raw = true;
        self.pointer = self.counts.report(self.pointer, counts, frame);
        let (x, y) = on_frame(self.pointer);
        self.held.mouse_at = (x, y);
        events.push(Event::MouseMoved { x, y });
        assert!(x >= 0 && y >= 0, "on the frame");
    }

    /// The characters a key press types: the input method's, or without one Latin-1's.
    fn typed(&self, record: &mut Record, events: &mut Vec<Event>) {
        assert!(!self.display.is_null(), "an open display");
        if record.int(0) != KEY_PRESS {
            return;
        }
        if let Some(text) = &self.text {
            events.extend(text.lookup(record.pointer()).into_iter().map(Event::Text));
            return;
        }
        let (mut byte, mut symbol) = (0u8, 0u64);
        let none = std::ptr::null_mut();
        // SAFETY: the record is a key event; one byte is written at most.
        let count =
            unsafe { (self.x.lookup)(&raw mut *record, &raw mut byte, 1, &raw mut symbol, none) };
        assert!(count <= 1, "room for one");
        assert!(count >= 0, "a count");
        let typed = (count == 1).then(|| char::from(byte)).filter(|c| !c.is_control());
        events.extend(typed.map(Event::Text));
    }

    /// Puts the screen saver (and the screen's power saving) off, once a second while a game
    /// runs. A desktop with its own idle watch may sleep all the same.
    fn keep_awake(&mut self) {
        assert!(!self.display.is_null(), "an open display");
        let Some(last) = self.awake else { return };
        if last.elapsed().as_secs() >= 1 {
            // SAFETY: the display is open.
            unsafe { (self.x.reset_saver)(self.display) };
            self.awake = Some(std::time::Instant::now());
        }
        assert!(self.awake.is_some(), "still kept awake");
    }

    /// Reads one event into `events`.
    fn take(&mut self, record: &Record, frame: (u32, u32), events: &mut Vec<Event>) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        match record.int(0) {
            kind @ (KEY_PRESS | KEY_RELEASE) => {
                let key = key_of(record.int(AT_CODE));
                events.extend(key.map(|key| self.held.key(key, kind == KEY_PRESS)));
            }
            kind @ (BUTTON_PRESS | BUTTON_RELEASE | MOTION) => {
                let view = (f64::from(self.size.0), f64::from(self.size.1));
                let at = (f64::from(record.int(AT_X)), f64::from(record.int(AT_Y)));
                let mut place = crate::fit(frame, view).to_frame(at);
                if self.confined {
                    place = crate::glide(place, (0.0, 0.0), 1.0, frame);
                }
                let led = self.confined && self.raw;
                if led {
                    // The counts place the pointer; the system's own place is not it.
                    if kind == MOTION {
                        return;
                    }
                    place = self.pointer;
                } else if self.confined {
                    self.pointer = place;
                }
                #[allow(clippy::cast_possible_truncation, reason = "clamped")]
                let whole = |v: f64| v.floor().clamp(-1.0e6, 1.0e6) as i32;
                self.held.mouse_at = (whole(place.0), whole(place.1));
                events.extend(self.held.mouse(kind, record.int(AT_CODE)));
            }
            kind @ (FOCUS_IN | FOCUS_OUT) if self.focused != (kind == FOCUS_IN) => {
                self.focused = kind == FOCUS_IN;
                if !self.focused {
                    self.held.let_go(events);
                    self.free();
                }
                events.push(Event::Focus(self.focused));
            }
            CONFIGURE => {
                let side = |at| u32::try_from(record.int(at)).unwrap_or(1).clamp(1, SIDE_MAX);
                self.size = (side(AT_WIDTH), side(AT_HEIGHT));
            }
            EXPOSE => self.show(),
            CLIENT_MESSAGE if record.long(AT_DATA) == self.atoms[0] => events.push(Event::Closed),
            _ => {}
        }
        assert!(self.size.0 > 0 && self.size.1 > 0, "a window with room");
    }

    /// Frees a confined pointer.
    fn free(&mut self) {
        if self.confined {
            // SAFETY: the display is open; 0 is the current time.
            unsafe { (self.x.ungrab)(self.display, 0) };
            self.confined = false;
        }
        self.sync_cursor();
        assert!(!self.confined, "free");
        assert_eq!(self.hidden, self.hide_asked, "the arrow as asked again");
    }

    /// Hides or shows the arrow over the window as asked and as confinement needs.
    fn sync_cursor(&mut self) {
        let hidden = self.hide_asked || self.confined;
        if hidden != self.hidden {
            self.hidden = hidden;
            // SAFETY: the display, the window and the blank cursor are this one's.
            unsafe {
                if hidden {
                    (self.x.define)(self.display, self.window, self.blank);
                } else {
                    (self.x.undefine)(self.display, self.window);
                }
            }
        }
        assert_eq!(self.hidden, hidden, "kept");
        assert!(!self.confined || self.hidden, "hidden while confined");
    }

    pub fn set_cursor_hidden(&mut self, hidden: bool) {
        assert!(self.window != 0, "an open window");
        self.hide_asked = hidden;
        self.sync_cursor();
        assert!(!hidden || self.hidden, "hidden when asked");
    }

    pub fn set_cursor_confined(&mut self, confine: bool, frame: (u32, u32)) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        if !confine || !self.focused {
            self.free();
            return;
        }
        if !self.confined {
            let (display, window) = (self.display, self.window);
            // SAFETY: the display and the window are this one's; the pointer is held inside the
            // window, its events still sent here, with no cursor of the grab's own.
            let status =
                unsafe { (self.x.grab)(display, window, 1, GRABBED, ASYNC, ASYNC, window, 0, 0) };
            self.confined = status == 0;
            if self.confined {
                let (x, y) = self.held.mouse_at;
                self.pointer = crate::glide((f64::from(x), f64::from(y)), (0.0, 0.0), 1.0, frame);
                self.raw = false;
                self.counts.restart();
            }
        }
        self.sync_cursor();
        assert!(!self.confined || self.focused, "confined only with focus");
    }

    pub fn cursor_confined(&self) -> bool {
        assert!(!self.confined || self.focused, "confined only with focus");
        assert!(!self.confined || self.hidden, "and hidden");
        self.confined
    }

    /// The sensitivity the confined pointer's law applies (`crate::mouse`).
    pub fn set_pointer_speed(&mut self, sensitivity: f32) {
        assert!(sensitivity.is_finite(), "a speed");
        assert!(self.window != 0, "an open window");
        self.counts.set_sensitivity(sensitivity);
    }

    /// Holds the confined pointer where it is while the grab scroll's button is down.
    pub fn set_pointer_frozen(&mut self, frozen: bool) {
        assert!(self.window != 0, "an open window");
        assert!(!self.display.is_null(), "on an open display");
        self.counts.set_frozen(frozen);
    }

    /// The mouse's counts since the last call while confined; none while none has come.
    pub fn take_counts(&mut self) -> Option<(i64, i64)> {
        assert!(self.window != 0, "an open window");
        assert!(!self.display.is_null(), "on an open display");
        if self.confined && self.raw { self.counts.take() } else { None }
    }

    pub fn centre_pointer(&mut self, frame: (u32, u32)) {
        assert!(self.confined, "only a confined pointer is the game's to move");
        let (x, y) = (int(self.size.0 / 2), int(self.size.1 / 2));
        // SAFETY: the display and the window are this one's.
        unsafe { (self.x.warp)(self.display, 0, self.window, 0, 0, 0, 0, x, y) };
        let (x, y) = (int(frame.0 / 2), int(frame.1 / 2));
        self.pointer = (f64::from(x), f64::from(y));
        self.held.mouse_at = (x, y);
        self.pending.push(Event::MouseMoved { x, y });
        assert!(x >= 0 && y >= 0, "on the frame");
    }

    pub fn is_fullscreen(&self) -> bool {
        assert!(!self.display.is_null(), "an open display");
        assert!(self.window != 0, "an open window");
        self.fullscreen
    }

    /// Asks the window manager to take the window into or out of full screen.
    pub fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        let mut record = Record::EMPTY;
        record.set(0, &CLIENT_MESSAGE.to_ne_bytes());
        record.set(AT_WINDOW, &self.window.to_ne_bytes());
        record.set(AT_KIND, &self.atoms[1].to_ne_bytes());
        record.set(AT_FORMAT, &32i32.to_ne_bytes());
        record.set(AT_DATA, &u64::from(self.fullscreen).to_ne_bytes());
        record.set(AT_DATA + 8, &self.atoms[2].to_ne_bytes());
        // SAFETY: the display is open; the record is a whole client message, copied by the call.
        unsafe {
            (self.x.send)(self.display, self.root, 0, TO_MANAGER, &raw mut record);
            (self.x.flush)(self.display);
        }
        assert_eq!(record.int(0), CLIENT_MESSAGE, "as asked");
        assert_eq!(record.long(AT_DATA), u64::from(self.fullscreen), "in or out");
    }

    pub fn set_frame_size(&mut self, (_, frame): ((u32, u32), (u32, u32)), resize_window: bool) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        if resize_window && !self.fullscreen {
            let (_, _, width, height) = self.monitor_area();
            let room = (width / self.scale, height / self.scale);
            let (width, height) = crate::content_for(frame, room);
            let (x, y, ..) = self.content_rect();
            self.place((x, y, width * self.scale, height * self.scale));
        }
        assert!(self.size.0 > 0 && self.size.1 > 0, "a window with room");
    }

    /// The screen, all of X's monitors together.
    fn whole_screen(&self) -> (f64, f64, f64, f64) {
        assert!(!self.display.is_null(), "an open display");
        // SAFETY: the display is open.
        let (width, height) = unsafe {
            let screen = (self.x.screen)(self.display);
            ((self.x.width)(self.display, screen), (self.x.height)(self.display, screen))
        };
        assert!(width > 0 && height > 0, "a screen with room");
        (0.0, 0.0, f64::from(width), f64::from(height))
    }

    /// The monitors, the primary one first, placed from the whole screen's bottom-left; the
    /// whole screen as one where XRandR does not say.
    pub fn screens(&self) -> Vec<crate::Screen> {
        let whole = self.whole_screen();
        let mut frames: Vec<(f64, f64, f64, f64)> =
            monitors(self.display, self.root).iter().map(|m| rising(*m, whole.3)).collect();
        if frames.is_empty() {
            frames.push(whole);
        }
        let scale = self.scale;
        assert!(frames.iter().all(|f| f.2 > 0.0 && f.3 > 0.0), "screens with room");
        assert!(scale >= 1.0, "a scale");
        frames.into_iter().map(|frame| crate::Screen { frame, visible: frame, scale }).collect()
    }

    /// The monitor the window's middle is on, or the first.
    fn monitor_area(&self) -> (f64, f64, f64, f64) {
        let screens = self.screens();
        assert!(!screens.is_empty(), "the whole X screen at least");
        let (x, y, width, height) = self.content_rect();
        let middle = (x + width / 2.0, y + height / 2.0);
        let on = |f: (f64, f64, f64, f64)| {
            (f.0..f.0 + f.2).contains(&middle.0) && (f.1..f.1 + f.3).contains(&middle.1)
        };
        let found = screens.iter().find(|s| on(s.frame)).unwrap_or(&screens[0]).frame;
        assert!(found.2 > 0.0 && found.3 > 0.0, "a screen with room");
        found
    }

    pub fn display_modes(&self, index: u32) -> Vec<crate::DisplayMode> {
        let screens = self.screens();
        let Some(screen) = screens.get(index as usize) else { return Vec::new() };
        let (_, _, width, height) = screen.frame;
        assert!(width < 1.0e6 && height < 1.0e6, "a screen's size");
        assert!(width >= 1.0 && height >= 1.0, "with room");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole")]
        let (width, height) = (width as u32, height as u32);
        let found = modes(self.display, self.root, (width, height));
        if found.is_empty() {
            return vec![crate::DisplayMode { width, height, refresh_hz: 0, bits: 32 }];
        }
        found
    }

    /// The content's place from the screen's bottom-left, as the other systems give it.
    pub fn content_rect(&self) -> (f64, f64, f64, f64) {
        let (mut x, mut y, mut child) = (0i32, 0i32, 0u64);
        let (display, from, to) = (self.display, self.window, self.root);
        assert!(from != 0 && to != 0, "an open window on its screen");
        // SAFETY: the display and the windows are live; the place is written into locals.
        unsafe {
            let translate = self.x.translate;
            translate(display, from, to, 0, 0, &raw mut x, &raw mut y, &raw mut child);
        }
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        assert!(width > 0.0 && height > 0.0, "a window with room");
        (f64::from(x), self.whole_screen().3 - f64::from(y) - height, width, height)
    }

    pub fn place(&mut self, (x, y, width, height): (f64, f64, f64, f64)) {
        assert!(width >= 1.0 && height >= 1.0, "a content area with room");
        #[allow(clippy::cast_possible_truncation, reason = "clamped")]
        let whole = |v: f64| v.round().clamp(-32_000.0, 32_000.0) as i32;
        let side = |v: f64| whole(v).unsigned_abs().clamp(1, SIDE_MAX);
        let (x, y) = (whole(x), whole(self.whole_screen().3 - y - height));
        let (width, height) = (side(width), side(height));
        // SAFETY: the display and the window are this one's.
        unsafe { (self.x.place)(self.display, self.window, x, y, width, height) };
        assert!(width > 0 && height > 0, "a window with room");
    }

    pub fn centre_on(&mut self, visible: (f64, f64, f64, f64)) {
        assert!(visible.2 >= 1.0 && visible.3 >= 1.0, "a screen with room");
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let (width, height) = (width.min(visible.2), height.min(visible.3));
        let x = visible.0 + (visible.2 - width) / 2.0;
        let y = visible.1 + (visible.3 - height) / 2.0;
        self.place((x, y, width, height));
        assert!(x >= visible.0 && y >= visible.1, "on the screen");
    }

    pub fn view_size(&self) -> (f64, f64, f64) {
        assert!(self.size.0 <= SIDE_MAX && self.size.1 <= SIDE_MAX, "a window's size");
        assert!(self.size.0 > 0 && self.size.1 > 0, "a window with room");
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        (width / self.scale, height / self.scale, self.scale)
    }

    /// X does not say when a window is covered, and `present` waits for no display anyway.
    pub fn hidden(&self) -> bool {
        assert!(self.window != 0, "an open window");
        assert!(!self.display.is_null(), "on an open display");
        false
    }

    /// Keeps the screen saver off while a game runs, or lets it come ([`Window::keep_awake`]).
    pub fn set_awake(&mut self, awake: bool) {
        assert!(self.window != 0, "an open window");
        assert!(!self.display.is_null(), "on an open display");
        match (awake, self.awake) {
            (false, _) => self.awake = None,
            (true, None) => {
                let past = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(1));
                self.awake = Some(past.unwrap_or_else(std::time::Instant::now));
            }
            (true, Some(_)) => {}
        }
    }

    pub fn visible(&self) -> (bool, (f64, f64, f64, f64)) {
        assert!(self.window != 0, "an open window");
        assert!(!self.display.is_null(), "on an open display");
        (true, self.content_rect())
    }

    pub fn present(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "a whole frame");
        self.frame.0.clear();
        self.frame.0.extend_from_slice(pixels);
        self.frame.1 = (width, height);
        self.show();
        assert_eq!(self.frame.0.len(), pixels.len(), "kept");
        Ok(())
    }

    /// Shows the last frame, if there is one.
    fn show(&self) {
        let (pixels, size) = &self.frame;
        if pixels.is_empty() {
            return;
        }
        let mut shown = scaled(pixels, *size, self.size);
        let (width, height) = self.size;
        assert_eq!(shown.len() as u64, u64::from(width) * u64::from(height), "a whole window");
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        let (x, display, data) = (&self.x, self.display, shown.as_mut_ptr().cast::<u8>());
        // SAFETY: the display and the window are live; `shown` holds `width * height` 32-bit
        // pixels for as long as the image names them. The image's own record is freed with
        // `XFree`, not `XDestroyImage`, which would free the pixels too.
        unsafe {
            let screen = (x.screen)(display);
            let (visual, context) = ((x.visual)(display, screen), (x.context)(display, screen));
            let depth = (x.depth)(display, screen).unsigned_abs();
            let row = int(width) * 4;
            let image =
                (x.image)(display, visual, depth, Z_PIXMAP, 0, data, width, height, 32, row);
            if !image.is_null() {
                (x.put)(display, self.window, context, image, 0, 0, 0, 0, width, height);
                (x.free)(image);
            }
            (x.flush)(display);
        }
    }
}

/// A size, at most [`SIDE_MAX`], as C's `int`.
fn int(value: u32) -> i32 {
    assert!(value <= SIDE_MAX, "a size X takes");
    let value = i32::try_from(value).expect("checked above");
    assert!(value >= 0, "still a size");
    value
}

#[cfg(test)]
mod tests {
    use super::{
        AT_CODE, AT_DATA, AT_FORMAT, AT_HEIGHT, AT_KIND, AT_WIDTH, AT_WINDOW, AT_X, AT_Y,
        BUTTON_PRESS, BUTTON_RELEASE, CLIENT_MESSAGE, CONFIGURE, FOCUS_OUT, Held, KEY_PRESS,
        KEY_RELEASE, Monitor, Record, Window, key_of, rising, scaled,
    };
    use crate::{Button, Event};

    /// Sends `record` to the window from its own connection, as the X server would deliver it
    /// to a client that selected `mask` (0 for a client message), and flushes it.
    fn post(window: &Window, mut record: Record, mask: i64) {
        record.set(AT_WINDOW, &window.window.to_ne_bytes());
        let (display, target) = (window.display, window.window);
        // SAFETY: the display and the window are the test's own; the record is a whole event,
        // copied by the call.
        let sent = unsafe { (window.x.send)(display, target, 0, mask, &raw mut record) };
        // SAFETY: the display is open.
        unsafe { (window.x.flush)(display) };
        assert_ne!(sent, 0, "the event was sent");
    }

    /// A key or button event of `kind` with `code` at `(x, y)` in the window.
    fn input(kind: i32, code: i32, (x, y): (i32, i32)) -> Record {
        let mut record = Record::EMPTY;
        record.set(0, &kind.to_ne_bytes());
        record.set(AT_X, &x.to_ne_bytes());
        record.set(AT_Y, &y.to_ne_bytes());
        record.set(AT_CODE, &code.to_ne_bytes());
        // `same_screen`, after the code.
        record.set(AT_CODE + 4, &1i32.to_ne_bytes());
        record
    }

    /// Polls until `count` events have come, or a second has passed.
    fn wait_for(window: &mut Window, frame: (u32, u32), count: usize) -> Vec<Event> {
        let mut events = Vec::new();
        for _ in 0..100 {
            window.poll(frame, &mut events);
            if events.len() >= count {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        events
    }

    /// A window made on the X server named by `DISPLAY` but never mapped (so nothing is seen, as
    /// under Xvfb in a test run) reads its events through the real Xlib at the offsets this file
    /// takes for `XEvent`: a key typed and let go, a click placed on a frame twice the window's
    /// size, the wheel, a new size, the focus lost with a key held, and the window manager's
    /// close. Frames are put on it at another size, and the pointer cannot be grabbed by a window
    /// nobody sees. Skipped where there is no X server or no `libX11`.
    #[test]
    fn an_unseen_window_reads_its_events_through_xlib() {
        let Ok(mut window) = Window::unshown("Unseen", 320, 240) else {
            eprintln!("no X server here; skipping");
            return;
        };
        let frame = (640, 480);
        let (q, escape) = (24, 9);
        post(&window, input(KEY_PRESS, q, (0, 0)), 0x1);
        post(&window, input(KEY_RELEASE, q, (0, 0)), 0x2);
        post(&window, input(BUTTON_PRESS, 1, (10, 20)), 0x4);
        post(&window, input(BUTTON_PRESS, 5, (10, 20)), 0x4);
        let events = wait_for(&mut window, frame, 5);
        let key = key_of(q).expect("Q");
        let (button, x, y) = (Button::Left, 20, 40);
        let wheel = Event::Wheel { delta_y_thousandths: -1000, precise: false };
        let expected = [
            Event::KeyDown(key),
            Event::Text('q'),
            Event::KeyUp(key),
            Event::MouseDown { button, x, y },
            wheel,
        ];
        assert_eq!(events, expected);

        let mut configure = Record::EMPTY;
        configure.set(0, &CONFIGURE.to_ne_bytes());
        configure.set(AT_WIDTH, &400i32.to_ne_bytes());
        configure.set(AT_HEIGHT, &300i32.to_ne_bytes());
        post(&window, configure, 0x2_0000);
        post(&window, input(KEY_PRESS, escape, (0, 0)), 0x1);
        let mut focus = Record::EMPTY;
        focus.set(0, &FOCUS_OUT.to_ne_bytes());
        post(&window, focus, 0x20_0000);
        let mut close = Record::EMPTY;
        close.set(0, &CLIENT_MESSAGE.to_ne_bytes());
        close.set(AT_KIND, &window.atoms[1].to_ne_bytes());
        close.set(AT_FORMAT, &32i32.to_ne_bytes());
        close.set(AT_DATA, &window.atoms[0].to_ne_bytes());
        post(&window, close, 0);
        let events = wait_for(&mut window, frame, 5);
        let (escape_key, released) = (key_of(escape).expect("Escape"), Button::Left);
        let expected = [
            Event::KeyDown(escape_key),
            Event::KeyUp(escape_key),
            Event::MouseUp { button: released, x, y },
            Event::Focus(false),
            Event::Closed,
        ];
        assert_eq!(events, expected);
        assert_eq!(window.view_size(), (400.0, 300.0, 1.0), "the new size");

        window.present(&vec![0x00ff_8000; 640 * 480], 640, 480).expect("a frame");
        window.present(&[0x0000_00ff; 4], 2, 2).expect("and a small one");
        assert_eq!(window.frame.1, (2, 2), "the last frame is kept to show again");
        window.focused = true;
        window.set_cursor_confined(true, frame);
        assert!(!window.cursor_confined(), "a window nobody sees cannot hold the pointer");
        window.set_cursor_hidden(true);
        assert!(window.hidden, "the arrow is hidden over it");
    }

    /// A monitor's place counts from the bottom of the whole screen, and an unseen window's
    /// screens are the X server's monitors, sized as they are, at a scale of 1 where the desktop
    /// asks for none.
    #[test]
    fn monitors_are_screens_from_the_bottom() {
        let second = Monitor { x: 1920, y: 100, width: 1280, height: 720, primary: false };
        assert_eq!(rising(second, 1080.0), (1920.0, 260.0, 1280.0, 720.0));
        let Ok(window) = Window::unshown("Unseen", 320, 240) else {
            eprintln!("no X server here; skipping");
            return;
        };
        let screens = window.screens();
        assert!(!screens.is_empty(), "a screen at least");
        eprintln!("screens: {screens:?}");
        let modes = window.display_modes(0);
        assert!(!modes.is_empty(), "a mode at least");
        eprintln!("modes: {modes:?}, the input method: {}", window.text.is_some());
        assert!(window.display_modes(99).is_empty(), "no such screen");
    }

    /// X's keycodes lead to the keys at their places: Escape 9, Q 24, the arrows, either
    /// Control, the keypad's Enter; a key the game does not name is none.
    #[test]
    fn keycodes_are_the_keys_at_their_places() {
        let expected = [
            (9, Some(crate::KEY_ESCAPE)),
            (10, Some(crate::KEY_DIGITS[0])),
            (36, Some(crate::KEY_RETURN)),
            (104, Some(crate::KEY_RETURN)),
            (37, Some(crate::KEY_CONTROL)),
            (105, Some(crate::KEY_CONTROL)),
            (50, Some(crate::KEY_SHIFT)),
            (64, Some(crate::KEY_ALT)),
            (110, Some(crate::KEY_HOME)),
            (111, Some(crate::KEY_UP)),
            (113, Some(crate::KEY_LEFT)),
            (114, Some(crate::KEY_RIGHT)),
            (115, Some(crate::KEY_END)),
            (116, Some(crate::KEY_DOWN)),
            (119, Some(crate::KEY_DELETE)),
            (0, None),
            (8, None),
            (255, None),
            (i32::MIN, None),
        ];
        for (code, key) in expected {
            assert_eq!(key_of(code), key, "keycode {code}");
        }
        assert_eq!(key_of(24).and_then(crate::scan_code), Some(0x10), "Q");
    }

    /// An event's fields are read where they were written.
    #[test]
    fn records_read_back() {
        let mut record = Record::EMPTY;
        record.set(0, &2i32.to_ne_bytes());
        record.set(AT_CODE, &24i32.to_ne_bytes());
        record.set(AT_WIDTH, &u64::MAX.to_ne_bytes());
        assert_eq!((record.int(0), record.int(AT_CODE)), (2, 24));
        assert_eq!((record.long(AT_WIDTH), record.int(AT_WIDTH)), (u64::MAX, -1));
    }

    /// Keys go down once, repeat and come up; Alt-Return is a shortcut; the wheel is two of X's
    /// buttons; what is held is let go with the focus.
    #[test]
    fn keys_and_buttons_are_followed() {
        let (mut held, alt, enter) = (Held::default(), crate::KEY_ALT, crate::KEY_RETURN);
        assert_eq!(held.key(enter, true), Event::KeyDown(enter));
        assert_eq!(held.key(enter, true), Event::KeyRepeat(enter));
        assert_eq!(held.key(enter, false), Event::KeyUp(enter));
        assert_eq!(held.key(alt, true), Event::KeyDown(alt));
        assert_eq!(held.key(enter, true), Event::Shortcut(enter));
        held.mouse_at = (3, 4);
        let (button, x, y) = (Button::Right, 3, 4);
        assert_eq!(held.mouse(BUTTON_PRESS, 3), Some(Event::MouseDown { button, x, y }));
        let wheel = Event::Wheel { delta_y_thousandths: -1000, precise: false };
        assert_eq!(held.mouse(BUTTON_PRESS, 5), Some(wheel));
        assert_eq!(held.mouse(BUTTON_RELEASE, 5), None);
        let mut events = Vec::new();
        held.let_go(&mut events);
        let up = Event::MouseUp { button, x, y };
        assert_eq!(events, [Event::KeyUp(alt), Event::KeyUp(enter), up]);
    }

    /// A frame fits its window with black bars, every pixel a pixel of the frame; a window too
    /// small for a pixel shows what it can.
    #[test]
    fn frames_scale_into_the_window() {
        let frame = [1, 2, 3, 4];
        assert_eq!(scaled(&frame, (2, 2), (2, 2)), frame);
        assert_eq!(scaled(&frame, (2, 2), (4, 2)), [0, 1, 2, 0, 0, 3, 4, 0], "bars");
        let double = scaled(&frame, (2, 2), (4, 4));
        assert_eq!(double, [1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]);
        for view in [(1, 1), (1, 9), (9, 1), (7, 3)] {
            let shown = scaled(&frame, (2, 2), view);
            assert_eq!(shown.len() as u64, u64::from(view.0) * u64::from(view.1), "{view:?}");
        }
    }
}
