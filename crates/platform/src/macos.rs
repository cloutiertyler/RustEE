//! macOS: AppKit through the Objective-C runtime's C interface, and Core Graphics for frames.
//!
//! Messages are sent with `objc_msgSend` cast to each call's exact signature, as the runtime
//! requires on arm64 and x86_64 alike. Each frame is copied into its own buffer, wrapped in a
//! `CGImage` whose data provider frees the buffer when Core Animation lets go of it, and set as
//! the content view's layer contents.

use crate::window_drag::{Area, Grip, SIDE_MIN, dragged};
use crate::{Button, Error, Event};
use std::ffi::c_void;

pub(crate) type Id = *mut c_void;
pub(crate) type Sel = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Point {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub(crate) origin: Point,
    pub(crate) size: Point,
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const u8) -> Id;
    fn sel_registerName(name: *const u8) -> Sel;
    pub(crate) fn objc_msgSend();
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGDataProviderCreateWithData(
        info: *mut c_void,
        data: *const c_void,
        size: usize,
        release: extern "C" fn(*mut c_void, *const c_void, usize),
    ) -> *mut c_void;
    fn CGDataProviderRelease(provider: *mut c_void);
    #[allow(clippy::too_many_arguments, reason = "Core Graphics' own signature")]
    fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        bitmap_info: u32,
        provider: *mut c_void,
        decode: *const f64,
        interpolate: bool,
        intent: i32,
    ) -> *mut c_void;
    fn CGImageRelease(image: *mut c_void);
    /// Moves the system's cursor to a point in global display coordinates (from the top-left
    /// of the main display), without an event.
    fn CGWarpMouseCursorPosition(point: Point) -> i32;
    /// Joins (1) or parts (0) the mouse and the cursor: parted, the mouse's movement still
    /// arrives as event deltas but the cursor stays where it is.
    fn CGAssociateMouseAndMouseCursorPosition(connected: i32) -> i32;
    /// One of an event's integer fields (`kCGMouseEventDeltaX` 4, `kCGMouseEventDeltaY` 5: the
    /// mouse's motion since the last move event, in whole counts).
    fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    /// Where an event happened, in global display coordinates (y down from the main screen's top).
    fn CGEventGetLocation(event: *mut c_void) -> Point;
    /// A display's modes as a new array of `CGDisplayMode`s (no options: the system's usual
    /// list), which the caller releases.
    fn CGDisplayCopyAllDisplayModes(display: u32, options: *const c_void) -> *const c_void;
    fn CGDisplayModeGetWidth(mode: *const c_void) -> usize;
    fn CGDisplayModeGetHeight(mode: *const c_void) -> usize;
    fn CGDisplayModeGetRefreshRate(mode: *const c_void) -> f64;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

/// The most display modes read from one screen.
const DISPLAY_MODES_MAX: isize = 1024;

/// `kCGImageAlphaNoneSkipFirst | kCGBitmapByteOrder32Little`: `0x00RRGGBB` words.
const BITMAP_INFO: u32 = 6 | (2 << 12);
/// `NSWindowStyleMaskTitled | Closable | Miniaturizable | Resizable`.
const STYLE: u64 = 1 | 2 | 4 | 8;
/// `NSWindowStyleMaskFullScreen`: the window takes its whole screen.
const FULL_SCREEN_STYLE: u64 = 1 << 14;
/// `NSEventModifierFlagCommand`: a key with it is a shortcut, not a game key.
const COMMAND_FLAG: u64 = 1 << 20;
/// The smallest content a window may be resized to, in points.
const CONTENT_MIN: Point = Point { x: 320.0, y: 240.0 };
/// `NSBackingStoreBuffered`.
const BUFFERED: u64 = 2;
/// `NSEventTypeLeftMouseDown` and its neighbours.
const LEFT_DOWN: u64 = 1;
const LEFT_UP: u64 = 2;
const RIGHT_DOWN: u64 = 3;
const RIGHT_UP: u64 = 4;
const MOVED: u64 = 5;
const LEFT_DRAGGED: u64 = 6;
const RIGHT_DRAGGED: u64 = 7;
const KEY_DOWN: u64 = 10;
const KEY_UP: u64 = 11;
/// A modifier key went down or up (`NSEventTypeFlagsChanged`).
const FLAGS_CHANGED: u64 = 12;
/// `NSEventTypeScrollWheel`: the wheel turned or the trackpad scrolled.
const SCROLL_WHEEL: u64 = 22;
/// `NSEventTypeOtherMouseDown`, `Up` and `Dragged`: buttons past the second.
const OTHER_DOWN: u64 = 25;
const OTHER_UP: u64 = 26;
const OTHER_DRAGGED: u64 = 27;
/// The middle button's `buttonNumber` among the other buttons.
const MIDDLE_BUTTON_NUMBER: i64 = 2;
/// The virtual key codes of H and M: with Command, hide the program and put the window in the
/// Dock, as in every Mac program (the port has no menu bar to do it).
const KEY_H: u16 = 4;
const KEY_M: u16 = 46;
/// `NSWindowOcclusionStateVisible`: some of the window can be seen.
const OCCLUSION_VISIBLE: u64 = 1 << 1;
/// `NSWindowCloseButton`, `NSWindowMiniaturizeButton` and `NSWindowZoomButton`.
const TITLE_BUTTONS: [u64; 3] = [0, 1, 2];
/// The points along a title bar's edges and around its buttons that stay AppKit's: resizing and
/// the buttons.
const TITLE_MARGIN: f64 = 6.0;
/// The points inside the content's sides and bottom that size the window (as AppKit's own do),
/// and how far along an edge its corners reach.
const EDGE_MARGIN: f64 = 4.0;
const CORNER: f64 = 16.0;
const _: () = assert!(CORNER > TITLE_MARGIN && TITLE_MARGIN >= EDGE_MARGIN, "corners reach past");
const _: () = assert!(
    CONTENT_MIN.x == SIDE_MIN.0 as f64 && CONTENT_MIN.y == SIDE_MIN.1 as f64,
    "the smallest window by an edge and by AppKit"
);
/// `NSEventModifierFlagShift`, `NSEventModifierFlagControl` and `NSEventModifierFlagOption`.
const SHIFT_FLAG: u64 = 1 << 17;
const CONTROL_FLAG: u64 = 1 << 18;
const OPTION_FLAG: u64 = 1 << 19;
/// Events polled per call at most, a bound on the loop.
const EVENTS_MAX: u32 = 4096;

pub(crate) fn class(name: &[u8]) -> Id {
    assert_eq!(name.last(), Some(&0), "names are NUL-terminated");
    // SAFETY: `name` is a NUL-terminated byte string; the runtime only reads it.
    unsafe { objc_getClass(name.as_ptr()) }
}

pub(crate) fn sel(name: &[u8]) -> Sel {
    assert_eq!(name.last(), Some(&0), "names are NUL-terminated");
    // SAFETY: as for `class`.
    unsafe { sel_registerName(name.as_ptr()) }
}

/// A selector kept where it is sent, so that its name is looked up the first time only: the
/// runtime gives a name one selector for as long as the program runs, and finding it again (a
/// hash and a comparison of the text) was about a tenth of the draw stage in a profile.
pub(crate) struct Selector(std::sync::atomic::AtomicPtr<c_void>);

impl Selector {
    /// Not looked up yet.
    pub(crate) const fn unknown() -> Selector {
        Selector(std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()))
    }

    /// The selector named `name`, the same name at every call.
    pub(crate) fn named(&self, name: &[u8]) -> Sel {
        use std::sync::atomic::Ordering;
        let kept = self.0.load(Ordering::Acquire);
        if !kept.is_null() {
            return kept;
        }
        let found = sel(name);
        assert!(!found.is_null(), "every name has a selector");
        self.0.store(found, Ordering::Release);
        found
    }
}

/// `objc_msgSend` cast to one signature.
macro_rules! send {
    ($receiver:expr, $selector:literal $(, $argument:expr => $kind:ty)* ; $returns:ty) => {{
        let function: unsafe extern "C" fn(Id, Sel $(, $kind)*) -> $returns =
            // SAFETY: `objc_msgSend` is called with the receiver, the selector and the method's
            // arguments in their declared C types, which is how the runtime expects it.
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        static SELECTOR: $crate::macos::Selector = $crate::macos::Selector::unknown();
        let selector = SELECTOR.named($selector);
        // SAFETY: the receiver is a live object of a class that implements the selector with
        // exactly this signature (AppKit's documented methods).
        unsafe { function($receiver, selector $(, $argument)*) }
    }};
}
pub(crate) use send;

/// The characters a key-down event typed, as `Text` events: its `characters` read as UTF-8,
/// control characters and the function keys' private-use codes left out.
fn typed(event: Id, events: &mut Vec<Event>) {
    let characters = send!(event, b"characters\0"; Id);
    if characters.is_null() {
        return;
    }
    let bytes = send!(characters, b"UTF8String\0"; *const std::ffi::c_char);
    if bytes.is_null() {
        return;
    }
    // SAFETY: `UTF8String` returns a NUL-terminated buffer that lives as long as the string,
    // inside this autorelease pool; it is copied out at once.
    let text = unsafe { std::ffi::CStr::from_ptr(bytes) }.to_string_lossy().into_owned();
    let before = events.len();
    for c in text.chars().filter(|c| !c.is_control() && !('\u{f700}'..='\u{f8ff}').contains(c)) {
        events.push(Event::Text(c));
    }
    assert!(events.len() >= before, "characters are only added");
    assert!(events.len() - before <= text.chars().count(), "one event per character at most");
}

pub(crate) fn string(text: &str) -> Id {
    let mut bytes: Vec<u8> = text.bytes().filter(|b| *b != 0).collect();
    bytes.push(0);
    assert!(bytes.len() <= text.len() + 1, "the text and its end");
    let made =
        send!(class(b"NSString\0"), b"stringWithUTF8String:\0", bytes.as_ptr() => *const u8; Id);
    assert!(!made.is_null(), "NSString takes UTF-8");
    made
}

/// Runs `body` inside an autorelease pool, so that AppKit's temporaries are freed.
pub(crate) fn pooled<T>(body: impl FnOnce() -> T) -> T {
    // SAFETY: pushing a pool has no preconditions; the matching pop below closes it.
    let pool = unsafe { objc_autoreleasePoolPush() };
    assert!(!pool.is_null(), "the runtime gives a pool");
    let result = body();
    // SAFETY: `pool` came from the push above, on this thread, and is popped once.
    unsafe { objc_autoreleasePoolPop(pool) };
    result
}

/// `NSWindowCollectionBehaviorFullScreenPrimary`: the window can take the whole screen.
const FULL_SCREEN_PRIMARY: usize = 1 << 7;
/// `kCGMouseEventDeltaX` and `kCGMouseEventDeltaY`.
const MOUSE_DELTA_X: u32 = 4;
const MOUSE_DELTA_Y: u32 = 5;

/// The window sized by its edges: what is held, the content's area and the pointer's place when
/// it was pressed, and where the pointer has come to, all in points with y down.
#[derive(Clone, Copy, Debug)]
struct Sizing {
    grip: Grip,
    press: Press,
    area: Area,
    from: Point,
    to: Point,
}

/// What a grip was found from ([`edges`]): where AppKit says the press was in the window, from its
/// bottom left, the window's size and its content's height. Kept while the edge is held so that a
/// window's debug form says why it is.
#[derive(Clone, Copy, Debug)]
struct Press {
    at: Point,
    size: Point,
    content: f64,
}

impl Press {
    fn grip(self) -> Option<Grip> {
        assert!(self.content <= self.size.y, "the content is within the frame");
        assert!(self.at.x.is_finite() && self.at.y.is_finite(), "a place in the window");
        edges((self.at.x, self.at.y), (self.size.x, self.size.y), self.content)
    }
}

#[derive(Debug)]
pub struct Window {
    app: Id,
    window: Id,
    closed: bool,
    /// Whether `NSCursor hide` is in force, so each hide is paired with one unhide.
    cursor_hidden: bool,
    /// Whether the program asked for the arrow hidden (it is hidden too while confined).
    hide_asked: bool,
    /// Whether the program asked for the cursor confined, and whether it is now: the mouse
    /// parted from the cursor, which waits hidden inside the window.
    confine_asked: bool,
    confined: bool,
    /// The confined pointer, in frame pixels, and the original's law that moves it.
    pointer: (f64, f64),
    counts: crate::mouse::Counts,
    /// The mice's own counts while confined (`macos_hid`), which of them move the pointer, and
    /// the system's deltas seen since the last poll, the stand-in when the device is refused.
    hid: Option<crate::macos_hid::Hid>,
    source: crate::raw_counts::Source,
    event_counts: (i64, i64),
    /// Whether the application is active with this its key window.
    focused: bool,
    /// Events to report at the next poll: the pointer's place when it is confined.
    pending: Vec<Event>,
    /// The keys reported down, let go when the focus goes.
    keys: crate::held_keys::HeldKeys,
    /// The content area the hidden cursor was last put in the middle of, while confined.
    parked: Option<Rect>,
    /// What keeps the Mac awake while a game runs.
    activity: Option<crate::macos_activity::Activity>,
    /// The edge held by the mouse, from its press until the button comes up.
    sizing: Option<Sizing>,
    /// The title bar's button held by the mouse (close, minimize or full screen), from its press
    /// until the button comes up.
    pressed: Option<Id>,
}

impl Drop for Window {
    /// Gives the mouse back its cursor and shows the arrow, and takes the window off the screen: a
    /// game from the network lobby opens a window of its own after the lobby's.
    fn drop(&mut self) {
        assert!(!self.window.is_null(), "an open window");
        if self.confined {
            // SAFETY: joining the mouse and cursor takes a plain flag.
            unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
            self.confined = false;
        }
        self.hide_asked = false;
        self.sync_cursor();
        // Closed but not released: a renderer may still hold the window's view.
        pooled(|| {
            let nothing = std::ptr::null_mut::<c_void>();
            send!(self.window, b"setDelegate:\0", nothing => Id; ());
            send!(self.window, b"orderOut:\0", nothing => Id; ());
            send!(self.window, b"close\0"; ());
        });
        assert!(!self.cursor_hidden, "the arrow shows again");
        assert!(!self.confined, "the mouse is free");
    }
}

/// The black AppKit gives letterbox bars and the window's background.
fn black() -> Id {
    let colour = send!(class(b"NSColor\0"), b"blackColor\0"; Id);
    assert!(!colour.is_null(), "AppKit has black");
    colour
}

impl Window {
    pub fn open(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        let window = Window::unshown(title, width, height)?;
        pooled(|| {
            let app = window.app;
            // NSApplicationActivationPolicyRegular: a dock icon and a menu bar.
            let _ = send!(app, b"setActivationPolicy:\0", 0i64 => i64; i8);
            let nothing = std::ptr::null_mut::<c_void>();
            send!(window.window, b"makeKeyAndOrderFront:\0", nothing => Id; ());
            send!(app, b"finishLaunching\0"; ());
            send!(app, b"activateIgnoringOtherApps:\0", true => bool; ());
        });
        assert!(!window.closed, "just opened");
        assert!(!window.window.is_null(), "a window to show");
        Ok(window)
    }

    /// The window, made but not on the screen, the program not yet in the Dock.
    pub fn unshown(title: &str, width: u32, height: u32) -> Result<Window, Error> {
        pooled(|| {
            let app = send!(class(b"NSApplication\0"), b"sharedApplication\0"; Id);
            if app.is_null() {
                return Err(Error::System);
            }
            let frame = Rect {
                origin: Point { x: 120.0, y: 120.0 },
                size: Point { x: f64::from(width), y: f64::from(height) },
            };
            let allocated = send!(class(b"NSWindow\0"), b"alloc\0"; Id);
            let window = send!(allocated, b"initWithContentRect:styleMask:backing:defer:\0",
                frame => Rect, STYLE => u64, BUFFERED => u64, false => bool; Id);
            if window.is_null() {
                return Err(Error::System);
            }
            send!(window, b"setReleasedWhenClosed:\0", false => bool; ());
            send!(window, b"setTitle:\0", string(title) => Id; ());
            // The window may take the whole screen (NSWindowCollectionBehaviorFullScreenPrimary).
            send!(window, b"setCollectionBehavior:\0", FULL_SCREEN_PRIMARY => usize; ());
            let view = send!(window, b"contentView\0"; Id);
            assert!(!view.is_null(), "a window has a content view");
            send!(view, b"setWantsLayer:\0", true => bool; ());
            let layer = send!(view, b"layer\0"; Id);
            if layer.is_null() {
                return Err(Error::System);
            }
            // Pixels stay sharp when the window is scaled (kCAFilterNearest), in one step from
            // the frame to the screen's pixels, Retina or not; the frame keeps its aspect, centred
            // on black (kCAGravityResizeAspect), however the window is shaped.
            send!(layer, b"setMagnificationFilter:\0", string("nearest") => Id; ());
            send!(layer, b"setContentsGravity:\0", string("resizeAspect") => Id; ());
            let black_cg = send!(black(), b"CGColor\0"; Id);
            send!(layer, b"setBackgroundColor:\0", black_cg => Id; ());
            send!(window, b"setBackgroundColor:\0", black() => Id; ());
            send!(window, b"setContentMinSize:\0", CONTENT_MIN => Point; ());
            send!(window, b"setAcceptsMouseMovedEvents:\0", true => bool; ());
            // After a crash AppKit would ask whether to bring the windows back, before the game.
            send!(window, b"setRestorable:\0", false => bool; ());
            let delegate = crate::macos_delegate::delegate();
            if delegate.is_null() {
                return Err(Error::System);
            }
            crate::macos_delegate::reset();
            send!(window, b"setDelegate:\0", delegate => Id; ());
            send!(app, b"setDelegate:\0", delegate => Id; ());
            assert!(!app.is_null() && !window.is_null());
            Ok(Window {
                app,
                window,
                closed: false,
                cursor_hidden: false,
                hide_asked: false,
                confine_asked: false,
                confined: false,
                pointer: (0.0, 0.0),
                counts: crate::mouse::Counts::default(),
                hid: None,
                source: crate::raw_counts::Source::default(),
                event_counts: (0, 0),
                focused: true,
                pending: Vec::new(),
                keys: crate::held_keys::HeldKeys::default(),
                parked: None,
                activity: None,
                sizing: None,
                pressed: None,
            })
        })
    }

    pub fn poll(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        pooled(|| {
            let before = events.len();
            events.append(&mut self.pending);
            let distant_past = send!(class(b"NSDate\0"), b"distantPast\0"; Id);
            assert!(!distant_past.is_null());
            let mode = string("kCFRunLoopDefaultMode");
            let view = send!(self.window, b"contentView\0"; Id);
            let bounds = send!(view, b"bounds\0"; Rect);
            let fit = crate::fit(frame, (bounds.size.x, bounds.size.y));
            self.move_pointer(frame, events);
            for _ in 0..EVENTS_MAX {
                let event = send!(self.app, b"nextEventMatchingMask:untilDate:inMode:dequeue:\0",
                    u64::MAX => u64, distant_past => Id, mode => Id, true => bool; Id);
                if event.is_null() {
                    break;
                }
                let kind = send!(event, b"type\0"; u64);
                let flags = send!(event, b"modifierFlags\0"; u64);
                if kind == KEY_DOWN && flags & COMMAND_FLAG != 0 {
                    let code = send!(event, b"keyCode\0"; u16);
                    if !self.put_away(code) {
                        events.push(Event::Shortcut(code));
                    }
                    continue;
                }
                if self.press_title_button(event, kind) {
                    continue;
                }
                if self.size_by_edge(event, kind) {
                    continue;
                }
                if matches!(kind, LEFT_DOWN | RIGHT_DOWN) && self.on_title_bar(event) {
                    // The title bar is AppKit's: no click of the game's.
                    if !self.drag_by_title(event, kind) {
                        send!(self.app, b"sendEvent:\0", event => Id; ());
                    }
                    continue;
                }
                // A confined button's edge is where the pointer is after the motion queued
                // before it, as DirectInput's buffer has them in order. Left to the next poll,
                // that motion puts a press where the cursor was a frame ago, and a release after
                // it looks like a drag: a right click made on the move orders the units there.
                if is_button_edge(kind) {
                    self.move_pointer(frame, events);
                }
                if let Some(translated) = self.translate(event, kind, (frame, fit, bounds.size.y)) {
                    events.push(translated);
                }
                if kind == KEY_DOWN {
                    typed(event, events);
                }
                // Keys are the game's alone: AppKit would beep at keys nobody handles. So is a
                // press on the content of a window that has the keyboard: close to an edge AppKit
                // would begin to size the window, and not return until the button came up.
                let own = kind == LEFT_DOWN
                    && self.focused
                    && send!(event, b"window\0"; Id) == self.window;
                if kind != KEY_DOWN && kind != KEY_UP && !own {
                    send!(self.app, b"sendEvent:\0", event => Id; ());
                }
            }
            assert!(events.len() >= before, "events are only added");
            self.follow_edge();
            send!(self.app, b"updateWindows\0"; ());
            self.keys.follow(&events[before..]);
            self.refocus(frame, events);
            self.park_again();
            // A window off the screen may only be in the Dock or hidden with the program: it
            // closes when the person asks (`macos_delegate`).
            if crate::macos_delegate::take_close_asked() && !self.closed {
                self.closed = true;
                events.push(Event::Closed);
            }
        });
        assert!(!self.window.is_null());
    }

    /// Command-H hides the program and Command-M puts the window in the Dock; false for any other
    /// key.
    fn put_away(&mut self, code: u16) -> bool {
        let nothing = std::ptr::null_mut::<c_void>();
        match code {
            KEY_H => send!(self.app, b"hide:\0", nothing => Id; ()),
            KEY_M => send!(self.window, b"miniaturize:\0", nothing => Id; ()),
            _ => return false,
        }
        assert!(code == KEY_H || code == KEY_M, "the two");
        assert!(!self.window.is_null(), "an open window");
        true
    }

    /// Whether a button event is on a title bar: above this window's content, or in the window
    /// of its own that shows the bar in full screen.
    fn on_title_bar(&self, event: Id) -> bool {
        assert!(!event.is_null(), "a press");
        let of = send!(event, b"window\0"; Id);
        if of.is_null() {
            return false;
        }
        let at = send!(event, b"locationInWindow\0"; Point);
        let view = send!(self.window, b"contentView\0"; Id);
        let content = send!(view, b"bounds\0"; Rect);
        assert!(content.size.y >= 0.0, "a size");
        of != self.window || at.y >= content.size.y
    }

    /// Sizes the window by its edges, and returns whether `event` was part of that and so not
    /// the game's nor AppKit's. AppKit's own sizing does not return until the button comes up,
    /// and a network game would stand still with it; here each poll takes the pointer's last
    /// place ([`Window::follow_edge`]) and the frames go on.
    fn size_by_edge(&mut self, event: Id, kind: u64) -> bool {
        assert!(!event.is_null(), "an event");
        if !matches!(kind, LEFT_DOWN | LEFT_DRAGGED | LEFT_UP) {
            return false;
        }
        let quartz = send!(event, b"CGEvent\0"; Id);
        if quartz.is_null() {
            return false;
        }
        // SAFETY: `quartz` is the event's own Quartz event, alive while `event` is.
        let at = unsafe { CGEventGetLocation(quartz) };
        if kind == LEFT_DOWN {
            self.sizing = self.edge_at(event).map(|(grip, press)| {
                let (x, y, width, height) = self.content_rect();
                let top = -(y + height);
                let area = (points(x), points(top), points(x + width), points(top + height));
                Sizing { grip, press, area, from: at, to: at }
            });
            if self.sizing.is_some() && !self.focused {
                let nothing = std::ptr::null_mut::<c_void>();
                send!(self.window, b"makeKeyAndOrderFront:\0", nothing => Id; ());
                send!(self.app, b"activateIgnoringOtherApps:\0", true => bool; ());
            }
            return self.sizing.is_some();
        }
        let Some(sizing) = self.sizing.as_mut() else { return false };
        sizing.to = at;
        if kind == LEFT_UP {
            self.follow_edge();
            self.sizing = None;
        }
        assert!(kind == LEFT_DRAGGED || self.sizing.is_none(), "let go with the button");
        true
    }

    /// The edges a press takes hold of, if it is on one of this window's, and what says so.
    fn edge_at(&self, event: Id) -> Option<(Grip, Press)> {
        assert!(!event.is_null(), "a press");
        let own = send!(event, b"window\0"; Id) == self.window;
        if !own || self.confined || self.closed || self.is_fullscreen() {
            return None;
        }
        let at = send!(event, b"locationInWindow\0"; Point);
        let frame = send!(self.window, b"frame\0"; Rect);
        let content = self.content_rect();
        assert!(content.3 <= frame.size.y, "the content is within the frame");
        let press = Press { at, size: frame.size, content: content.3 };
        press.grip().map(|grip| (grip, press))
    }

    /// Puts the edge held where the pointer has come to. The edge is let go when the window has
    /// taken the whole screen meanwhile.
    fn follow_edge(&mut self) {
        let Some(sizing) = self.sizing else { return };
        if self.is_fullscreen() || crate::macos_delegate::changing() {
            self.sizing = None;
            return;
        }
        assert_eq!(sizing.press.grip(), Some(sizing.grip), "the edges pressed stay the ones held");
        let moved = (points(sizing.to.x - sizing.from.x), points(sizing.to.y - sizing.from.y));
        let (left, top, right, bottom) = dragged(sizing.area, sizing.grip, moved);
        assert!(right > left && bottom > top, "a window with room");
        let size = (f64::from(right - left), f64::from(bottom - top));
        let wanted = (f64::from(left), f64::from(-bottom), size.0, size.1);
        if wanted != self.content_rect() {
            self.place(wanted);
        }
        assert!(self.sizing.is_some(), "held until the button comes up");
    }

    /// Starts moving the window by its title bar for a plain press there, and returns whether it
    /// did. The window server moves it (`performWindowDragWithEvent:`, which returns at once);
    /// left to AppKit, the press would hold the program, and a network game with it, until the
    /// button came up. The buttons, the edges, a double click and a window in full screen stay
    /// AppKit's.
    fn drag_by_title(&self, event: Id, kind: u64) -> bool {
        assert!(!event.is_null(), "a press");
        if kind != LEFT_DOWN || self.is_fullscreen() || send!(event, b"clickCount\0"; i64) != 1 {
            return false;
        }
        let at = send!(event, b"locationInWindow\0"; Point);
        let frame = send!(self.window, b"frame\0"; Rect);
        let buttons = TITLE_BUTTONS.map(|kind| {
            let button = send!(self.window, b"standardWindowButton:\0", kind => u64; Id);
            let place = Rect { origin: Point { x: 0.0, y: 0.0 }, size: Point { x: 0.0, y: 0.0 } };
            let place = if button.is_null() { place } else { send!(button, b"frame\0"; Rect) };
            (place.origin.x, place.size.x)
        });
        let drags = title_drags((at.x, at.y), (frame.size.x, frame.size.y), &buttons);
        if drags {
            send!(self.window, b"performWindowDragWithEvent:\0", event => Id; ());
        }
        assert!(!drags || at.x > 0.0, "inside the bar");
        drags
    }

    /// Presses the title bar's buttons for the mouse, and returns whether `event` was part of
    /// that and so not the game's nor AppKit's. Left to AppKit, a press on one tracks the mouse
    /// and does not return until the button comes up, and a network game would stand still with
    /// it. Here the button lights while the pointer is on it, and is clicked (`performClick:`,
    /// which does not wait for the mouse) when the mouse comes up there, as AppKit would.
    fn press_title_button(&mut self, event: Id, kind: u64) -> bool {
        assert!(!event.is_null(), "an event");
        let at = |button: Id| {
            let to = std::ptr::null_mut::<c_void>();
            let bounds = send!(button, b"bounds\0"; Rect);
            let place = send!(button, b"convertRect:toView:\0", bounds => Rect, to => Id; Rect);
            let at = send!(event, b"locationInWindow\0"; Point);
            let window = send!(button, b"window\0"; Id);
            let (x, y) = (at.x - place.origin.x, at.y - place.origin.y);
            window == send!(event, b"window\0"; Id)
                && (0.0..place.size.x).contains(&x)
                && (0.0..place.size.y).contains(&y)
        };
        match (kind, self.pressed) {
            (LEFT_DOWN, _) => {
                self.pressed = None;
                if !self.on_title_bar(event) || send!(event, b"clickCount\0"; i64) < 1 {
                    return false;
                }
                self.pressed = TITLE_BUTTONS.into_iter().find_map(|kind| {
                    let button = send!(self.window, b"standardWindowButton:\0", kind => u64; Id);
                    let usable = !button.is_null()
                        && send!(button, b"isHidden\0"; i8) == 0
                        && send!(button, b"isEnabled\0"; i8) != 0;
                    (usable && at(button)).then_some(button)
                });
                if let Some(button) = self.pressed {
                    send!(button, b"highlight:\0", true => bool; ());
                }
                self.pressed.is_some()
            }
            (LEFT_DRAGGED, Some(button)) => {
                assert!(!button.is_null(), "a button held since the press");
                send!(button, b"highlight:\0", at(button) => bool; ());
                true
            }
            (LEFT_UP, Some(button)) => {
                assert!(!button.is_null(), "a button held since the press");
                self.pressed = None;
                send!(button, b"highlight:\0", false => bool; ());
                if at(button) {
                    let nothing = std::ptr::null_mut::<c_void>();
                    send!(button, b"performClick:\0", nothing => Id; ());
                }
                assert!(self.pressed.is_none(), "let go");
                true
            }
            _ => false,
        }
    }

    /// Moves the confined pointer by the counts that came since it was last moved (at each poll
    /// and before each button's edge): the mice's own
    /// (`macos_hid`), unaccelerated as DirectInput's are, or, with that refused, the events'
    /// whole deltas. The counts are kept for the grab scroll ([`Window::take_counts`]) and the
    /// pointer stays where it is while frozen.
    fn move_pointer(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        let seen = std::mem::take(&mut self.event_counts);
        assert_eq!(self.event_counts, (0, 0), "the deltas are taken once");
        if !self.confined {
            return;
        }
        let device = self.hid.as_mut().map_or((0, 0), crate::macos_hid::Hid::take);
        let counts = self.source.choose(device, seen);
        assert!(counts == (0, 0) || counts == device || counts == seen, "one source's counts");
        if counts == (0, 0) {
            return;
        }
        let before = self.pointer;
        self.pointer = self.counts.report(self.pointer, counts, frame);
        if self.pointer != before {
            events.push(self.pointer_event());
        }
        assert!(self.pointer.0 < f64::from(frame.0) && self.pointer.1 < f64::from(frame.1));
    }

    /// Holds the confined pointer where it is while the grab scroll's button is down
    /// (`RTSMouse`'s `+0xa4`), the counts still coming ([`Window::take_counts`]).
    pub fn set_pointer_frozen(&mut self, frozen: bool) {
        assert!(!self.window.is_null(), "an open window");
        self.counts.set_frozen(frozen);
        assert!(!frozen || self.confine_asked || !self.confined, "frozen only while confined");
    }

    /// Puts the confined pointer in the middle of the frame, reported at the next poll.
    pub fn centre_pointer(&mut self, frame: (u32, u32)) {
        assert!(self.confined, "only a confined pointer is the game's to move");
        self.pointer = (f64::from(frame.0 / 2), f64::from(frame.1 / 2));
        self.pending.push(self.pointer_event());
        assert!(self.pointer.0 < f64::from(frame.0) && self.pointer.1 < f64::from(frame.1));
    }

    /// The mouse's counts since the last call while confined, which the grab scroll moves the
    /// camera by (`EEUIEGrabScroll::ProcessEvent` 005c8f00); none while no count has come.
    pub fn take_counts(&mut self) -> Option<(i64, i64)> {
        assert!(!self.window.is_null(), "an open window");
        let counts = if self.confined { self.counts.take() } else { None };
        assert!(counts.is_none() || self.confined, "counts only while confined");
        assert!(!self.confined || self.confine_asked, "confined only when asked");
        counts
    }

    /// Reports a change of focus, releasing a confined cursor on losing it.
    fn refocus(&mut self, frame: (u32, u32), events: &mut Vec<Event>) {
        let active = send!(self.app, b"isActive\0"; i8) != 0;
        let key = send!(self.window, b"isKeyWindow\0"; i8) != 0;
        let focused = active && key && !self.closed;
        if focused == self.focused {
            return;
        }
        self.focused = focused;
        if !focused {
            self.keys.let_go(events);
        }
        events.push(Event::Focus(focused));
        if focused {
            let flags = send!(class(b"NSEvent\0"), b"modifierFlags\0"; u64);
            let held = [
                (crate::KEY_SHIFT, flags & SHIFT_FLAG != 0),
                (crate::KEY_CONTROL, flags & CONTROL_FLAG != 0),
                (crate::KEY_ALT, flags & OPTION_FLAG != 0),
            ];
            self.keys.take_up(&held, events);
        }
        if !focused && self.confined {
            self.release(frame);
        }
        assert!(!self.confined || self.focused, "confined only with focus");
        assert!(events.contains(&Event::Focus(focused)), "reported");
    }

    /// Whether none of the window can be seen: in the Dock, hidden, covered, on another Space, or
    /// the screen asleep. Nothing need be shown then, and no display paces the frames.
    pub fn hidden(&self) -> bool {
        assert!(!self.window.is_null(), "an open window");
        pooled(|| is_hidden(self.window))
    }

    /// Whether the window is on its way into or out of full screen, when it can neither be
    /// placed nor switched.
    pub fn changing(&self) -> bool {
        assert!(!self.window.is_null(), "an open window");
        crate::macos_delegate::changing()
    }

    /// Keeps the Mac and its screen awake, and the program at full speed behind other windows, or
    /// lets them rest again.
    pub fn set_awake(&mut self, awake: bool) {
        if awake != self.activity.is_some() {
            self.activity = if awake { crate::macos_activity::Activity::begin() } else { None };
        }
        assert!(awake || self.activity.is_none(), "let go when asked");
        assert!(!self.window.is_null(), "an open window");
    }

    /// Whether the window takes its whole screen.
    pub fn is_fullscreen(&self) -> bool {
        assert!(!self.window.is_null(), "an open window");
        let style = pooled(|| send!(self.window, b"styleMask\0"; u64));
        let full = style & FULL_SCREEN_STYLE != 0;
        assert!(!full || style >= FULL_SCREEN_STYLE, "the flag is in the style");
        full
    }

    /// The content area in screen points, (x, y, width, height) from the main screen's
    /// bottom-left.
    pub fn content_rect(&self) -> (f64, f64, f64, f64) {
        assert!(!self.window.is_null(), "an open window");
        let content = pooled(|| {
            let frame = send!(self.window, b"frame\0"; Rect);
            send!(self.window, b"contentRectForFrameRect:\0", frame => Rect; Rect)
        });
        assert!(content.size.x >= 0.0 && content.size.y >= 0.0, "a size");
        (content.origin.x, content.origin.y, content.size.x, content.size.y)
    }

    /// Puts the content area at `(x, y, width, height)` in screen points.
    pub fn place(&mut self, (x, y, width, height): (f64, f64, f64, f64)) {
        assert!(width >= 1.0 && height >= 1.0, "a content area with room");
        pooled(|| {
            let content = Rect { origin: Point { x, y }, size: Point { x: width, y: height } };
            let frame = send!(self.window, b"frameRectForContentRect:\0", content => Rect; Rect);
            send!(self.window, b"setFrame:display:\0", frame => Rect, true => bool; ());
        });
        assert!(!self.window.is_null(), "an open window");
    }

    /// Centres the window in `visible` (a screen's usable area), shrunk to it if larger.
    pub fn centre_on(&mut self, visible: (f64, f64, f64, f64)) {
        assert!(visible.2 > 0.0 && visible.3 > 0.0, "a screen with room");
        pooled(|| {
            let frame = send!(self.window, b"frame\0"; Rect);
            let size = Point { x: frame.size.x.min(visible.2), y: frame.size.y.min(visible.3) };
            let origin = Point {
                x: visible.0 + (visible.2 - size.x) / 2.0,
                y: visible.1 + (visible.3 - size.y) / 2.0,
            };
            let placed = Rect { origin, size };
            send!(self.window, b"setFrame:display:\0", placed => Rect, true => bool; ());
        });
        assert!(!self.window.is_null(), "an open window");
    }

    /// The screens attached, the main one (with the menu bar) first.
    pub fn screens(&self) -> Vec<crate::Screen> {
        assert!(!self.window.is_null(), "AppKit is running");
        let found = pooled(|| {
            let screens = send!(class(b"NSScreen\0"), b"screens\0"; Id);
            if screens.is_null() {
                return Vec::new();
            }
            let count = send!(screens, b"count\0"; u64).min(64);
            (0..count)
                .map(|index| {
                    let screen = send!(screens, b"objectAtIndex:\0", index => u64; Id);
                    let rect = |r: Rect| (r.origin.x, r.origin.y, r.size.x, r.size.y);
                    crate::Screen {
                        frame: rect(send!(screen, b"frame\0"; Rect)),
                        visible: rect(send!(screen, b"visibleFrame\0"; Rect)),
                        scale: send!(screen, b"backingScaleFactor\0"; f64).max(1.0),
                    }
                })
                .collect::<Vec<_>>()
        });
        assert!(found.len() <= 64, "a few screens");
        found
    }

    /// Screen `index`'s display modes, in the system's order: each mode's size in points (a
    /// Retina mode's pixels over its scale, as the frame is sized) and its refresh rate, at 32
    /// bits a pixel, the only depth macOS draws in. Empty with no such screen.
    pub fn display_modes(&self, index: u32) -> Vec<crate::DisplayMode> {
        assert!(!self.window.is_null(), "AppKit is running");
        let found = pooled(|| {
            let screens = send!(class(b"NSScreen\0"), b"screens\0"; Id);
            if screens.is_null() || u64::from(index) >= send!(screens, b"count\0"; u64) {
                return Vec::new();
            }
            let screen = send!(screens, b"objectAtIndex:\0", u64::from(index) => u64; Id);
            let description = send!(screen, b"deviceDescription\0"; Id);
            let key = string("NSScreenNumber");
            let number = send!(description, b"objectForKey:\0", key => Id; Id);
            if number.is_null() {
                return Vec::new();
            }
            let display = send!(number, b"unsignedIntValue\0"; u32);
            // SAFETY: a display id from AppKit and no options; the array is released below.
            let modes = unsafe { CGDisplayCopyAllDisplayModes(display, std::ptr::null()) };
            if modes.is_null() {
                return Vec::new();
            }
            // SAFETY: `modes` is the live array just copied.
            let count = unsafe { CFArrayGetCount(modes) }.clamp(0, DISPLAY_MODES_MAX);
            let read = (0..count)
                .filter_map(|i| {
                    // SAFETY: `i` is below the array's count; the mode lives with the array.
                    let mode = unsafe { CFArrayGetValueAtIndex(modes, i) };
                    if mode.is_null() {
                        return None;
                    }
                    // SAFETY: `mode` is a live `CGDisplayMode` of the array.
                    let (width, height, rate) = unsafe {
                        (
                            CGDisplayModeGetWidth(mode),
                            CGDisplayModeGetHeight(mode),
                            CGDisplayModeGetRefreshRate(mode),
                        )
                    };
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "clamped"
                    )]
                    let refresh_hz = rate.round().clamp(0.0, 1000.0) as u32;
                    Some(crate::DisplayMode {
                        width: u32::try_from(width).ok()?,
                        height: u32::try_from(height).ok()?,
                        refresh_hz,
                        bits: 32,
                    })
                })
                .collect::<Vec<_>>();
            // SAFETY: the array came from a Copy function and is released once.
            unsafe { CFRelease(modes) };
            read
        });
        assert!(found.len() <= DISPLAY_MODES_MAX as usize, "a bounded list");
        assert!(found.iter().all(|m| m.bits == 32), "macOS draws in 32 bits");
        found
    }

    /// Shows a frame of a new size; a window not in full screen takes its size if asked, scaled
    /// down to fit the screen it is on.
    pub fn set_frame_size(&mut self, (old, frame): ((u32, u32), (u32, u32)), resize_window: bool) {
        assert!(frame.0 > 0 && frame.1 > 0, "a frame with pixels");
        assert!(old.0 > 0 && old.1 > 0, "the frame before had pixels");
        // The pointer keeps its place on the picture as the frame's pixels change.
        let (x, y) = self.pointer;
        let scaled =
            (x * f64::from(frame.0) / f64::from(old.0), y * f64::from(frame.1) / f64::from(old.1));
        self.pointer = crate::glide(scaled, (0.0, 0.0), 1.0, frame);
        if self.confined {
            self.pending.push(self.pointer_event());
        }
        if !resize_window || self.is_fullscreen() {
            return;
        }
        let room = pooled(|| {
            let screen = send!(self.window, b"screen\0"; Id);
            if screen.is_null() {
                return None;
            }
            let room = send!(screen, b"visibleFrame\0"; Rect);
            let (x, y) = crate::content_for(frame, (room.size.x, room.size.y));
            send!(self.window, b"setContentSize:\0", Point { x, y } => Point; ());
            Some(room)
        });
        // AppKit grows a window down from its top: bring one that left the screen's room back.
        let Some(room) = room else { return };
        let placed = pooled(|| send!(self.window, b"frame\0"; Rect));
        let outside = placed.origin.y < room.origin.y
            || placed.origin.x < room.origin.x
            || placed.origin.x + placed.size.x > room.origin.x + room.size.x;
        if outside {
            self.centre_on((room.origin.x, room.origin.y, room.size.x, room.size.y));
        }
        assert!(room.size.x >= 0.0 && room.size.y >= 0.0, "a screen's room");
    }

    /// The content view's size in points and the window's backing scale
    /// (`backingScaleFactor`, 2 on a Retina screen).
    pub fn view_size(&self) -> (f64, f64, f64) {
        assert!(!self.window.is_null(), "an open window");
        let (bounds, scale) = pooled(|| {
            let view = send!(self.window, b"contentView\0"; Id);
            assert!(!view.is_null(), "a window has a content view");
            (send!(view, b"bounds\0"; Rect), send!(self.window, b"backingScaleFactor\0"; f64))
        });
        let usable = |v: f64| if v.is_finite() { v.clamp(0.0, crate::VIEW_SIDE_MAX) } else { 0.0 };
        let size = (usable(bounds.size.x), usable(bounds.size.y), usable(scale).max(1.0));
        assert!(size.0 >= 0.0 && size.1 >= 0.0, "a size");
        assert!(size.2 >= 1.0, "a backing scale");
        size
    }

    /// Switches the window into or out of full screen (`toggleFullScreen:`).
    pub fn toggle_fullscreen(&mut self) {
        assert!(!self.window.is_null(), "an open window");
        pooled(|| {
            send!(self.window, b"toggleFullScreen:\0", std::ptr::null_mut::<c_void>() => Id; ());
        });
        assert!(!self.closed, "an open window switches");
    }

    /// Hides or shows the system's arrow; it stays hidden while the cursor is confined.
    pub fn set_cursor_hidden(&mut self, hidden: bool) {
        assert!(!self.window.is_null(), "an open window");
        self.hide_asked = hidden;
        self.sync_cursor();
        assert!(!hidden || self.cursor_hidden, "hidden when asked");
    }

    /// Hides or shows the arrow as asked and as confinement needs (`NSCursor hide` / `unhide`,
    /// which count, so each hide is paired with exactly one unhide here).
    fn sync_cursor(&mut self) {
        let hidden = self.hide_asked || self.confined;
        if hidden == self.cursor_hidden {
            return;
        }
        pooled(|| {
            let cursor = class(b"NSCursor\0");
            assert!(!cursor.is_null(), "AppKit has NSCursor");
            if hidden {
                send!(cursor, b"hide\0"; ());
            } else {
                send!(cursor, b"unhide\0"; ());
            }
        });
        self.cursor_hidden = hidden;
        assert_eq!(self.cursor_hidden, hidden, "the state follows the call");
    }

    /// Confines the cursor (`confine`, with focus) or frees it, for a frame of `frame` pixels.
    pub fn set_cursor_confined(&mut self, confine: bool, frame: (u32, u32)) {
        assert!(!self.window.is_null(), "an open window");
        self.confine_asked = confine;
        let wanted = confine && self.focused && !self.closed;
        if wanted != self.confined {
            if wanted {
                self.engage(frame);
            } else {
                self.release(frame);
            }
        }
        self.sync_cursor();
        assert_eq!(self.confined, wanted, "confined as asked, with focus");
    }

    /// The sensitivity the confined pointer's law applies (`crate::mouse`).
    pub fn set_pointer_speed(&mut self, sensitivity: f32) {
        assert!(!self.window.is_null(), "an open window");
        self.counts.set_sensitivity(sensitivity);
        assert!(!self.confined || self.confine_asked, "confined only when asked");
    }

    pub fn cursor_confined(&self) -> bool {
        assert!(!self.confined || self.confine_asked, "confined only when asked");
        assert!(!self.confined || self.focused, "confined only with focus");
        self.confined
    }

    /// Parts the mouse from the cursor: the pointer starts where the cursor is (held inside the
    /// frame), and the cursor waits, hidden, in the middle of the window, so that clicks land on
    /// the window and the menu bar and the Dock, at the screen's edges, never show.
    fn engage(&mut self, frame: (u32, u32)) {
        assert!(!self.confined, "confined once");
        let (x, y, width, height) = self.content_rect();
        let fit = crate::fit(frame, (width, height));
        let mouse = pooled(|| send!(class(b"NSEvent\0"), b"mouseLocation\0"; Point));
        let at = fit.to_frame((mouse.x - x, y + height - mouse.y));
        self.pointer = crate::glide(at, (0.0, 0.0), fit.scale, frame);
        self.park(Rect { origin: Point { x, y }, size: Point { x: width, y: height } });
        // SAFETY: parting the mouse and cursor takes a plain flag.
        unsafe { CGAssociateMouseAndMouseCursorPosition(0) };
        self.confined = true;
        self.counts.restart();
        self.event_counts = (0, 0);
        self.hid = crate::macos_hid::Hid::open();
        self.source = if self.hid.is_some() {
            crate::raw_counts::Source::default()
        } else {
            crate::raw_counts::Source::refused()
        };
        self.pending.push(self.pointer_event());
        assert!(self.pointer.0 < f64::from(frame.0) && self.pointer.1 < f64::from(frame.1));
    }

    /// Joins the mouse and the cursor again, the cursor where the frame's pointer was (as the
    /// original puts Windows' cursor at its own, `SetCursorPos` in `FUN_0067dfc6`).
    fn release(&mut self, frame: (u32, u32)) {
        assert!(self.confined, "released once");
        self.warp_to_pointer(frame);
        // SAFETY: joining the mouse and cursor takes a plain flag; after a warp it also ends the
        // short pause the system puts on mouse events.
        unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        self.confined = false;
        self.parked = None;
        self.hid = None;
        self.sync_cursor();
        assert!(!self.confined, "free");
    }

    /// Puts the hidden cursor in the middle of `content`, in screen points.
    fn park(&mut self, content: Rect) {
        let middle = Point {
            x: content.origin.x + content.size.x / 2.0,
            y: content.origin.y + content.size.y / 2.0,
        };
        self.warp(middle);
        self.parked = Some(content);
        assert!(middle.x.is_finite() && middle.y.is_finite(), "a place");
        assert!(middle.x >= content.origin.x && middle.y >= content.origin.y, "inside");
    }

    /// Follows the window with the hidden cursor when it has moved, changed size or screen, or
    /// gone into full screen: left behind, the cursor would click on whatever lies there.
    fn park_again(&mut self) {
        if !self.confined {
            return;
        }
        let (x, y, width, height) = self.content_rect();
        let content = Rect { origin: Point { x, y }, size: Point { x: width, y: height } };
        if self.parked != Some(content) {
            self.park(content);
        }
        assert!(self.parked == Some(content), "with the window");
        assert!(!self.window.is_null(), "an open window");
    }

    /// The confined pointer as a move event.
    fn pointer_event(&self) -> Event {
        #[allow(clippy::cast_possible_truncation, reason = "inside a frame of 8192 at most")]
        let (x, y) = (self.pointer.0.floor() as i32, self.pointer.1.floor() as i32);
        assert!(x >= 0 && y >= 0, "inside the frame");
        assert!(x <= 8192 && y <= 8192, "a frame's pixel");
        Event::MouseMoved { x, y }
    }

    /// Moves the system's cursor to the middle of the pointer's frame pixel on the screen.
    fn warp_to_pointer(&self, frame: (u32, u32)) {
        let (x, y, width, height) = self.content_rect();
        assert!(frame.0 > 0 && frame.1 > 0, "a frame on the window");
        let fit = crate::fit(frame, (width, height));
        let (vx, vy) = fit.to_view((self.pointer.0 + 0.5, self.pointer.1 + 0.5));
        self.warp(Point { x: x + vx, y: y + height - vy });
        assert!(vx >= 0.0 && vy >= 0.0, "inside the content");
    }

    /// Moves the system's cursor to `at`, in Cocoa's screen points, which run up from the main
    /// screen's bottom where the display's run down from its top.
    fn warp(&self, at: Point) {
        let main_height = self.screens().first().map_or(0.0, |s| s.frame.3);
        let global = Point { x: at.x, y: main_height - at.y };
        assert!(global.x.is_finite() && global.y.is_finite(), "a point on the screens");
        // SAFETY: warping takes a point by value.
        unsafe { CGWarpMouseCursorPosition(global) };
        assert!(!self.window.is_null(), "an open window");
    }

    /// An AppKit event as an [`Event`], its position in frame pixels: where it is in the window
    /// (from the view's top-left, through the frame's `fit`), or, confined, the pointer, moved
    /// by the mouse's deltas.
    fn translate(
        &mut self,
        event: Id,
        kind: u64,
        (_, fit, view_height): ((u32, u32), crate::Fit, f64),
    ) -> Option<Event> {
        assert!(!event.is_null());
        let moved = matches!(kind, MOVED | LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED);
        if self.confined && moved {
            // The event's whole deltas, after the system's acceleration: used only when the
            // mice's own counts cannot be read (`macos_hid`).
            let quartz = send!(event, b"CGEvent\0"; Id);
            if quartz.is_null() {
                return None;
            }
            // SAFETY: `quartz` is the event's own Quartz event, alive while `event` is.
            let counts = unsafe {
                (
                    CGEventGetIntegerValueField(quartz, MOUSE_DELTA_X),
                    CGEventGetIntegerValueField(quartz, MOUSE_DELTA_Y),
                )
            };
            // Kept for the next poll's [`Window::move_pointer`], which chooses the counts.
            self.event_counts = (
                self.event_counts.0.saturating_add(counts.0),
                self.event_counts.1.saturating_add(counts.1),
            );
            return None;
        }
        let at = if self.confined {
            self.pointer
        } else {
            let at = send!(event, b"locationInWindow\0"; Point);
            let of = send!(event, b"window\0"; Id);
            // An event of no window (the mouse over the menu bar) is placed on the screen, one of
            // another window (the bar full screen shows at the top) in that window.
            let at = if of == self.window {
                at
            } else {
                let (x, y, _, _) = self.content_rect();
                let none = Point { x: 0.0, y: 0.0 };
                let from = if of.is_null() { none } else { send!(of, b"frame\0"; Rect).origin };
                Point { x: from.x + at.x - x, y: from.y + at.y - y }
            };
            fit.to_frame((at.x, view_height - at.y))
        };
        #[allow(clippy::cast_possible_truncation, reason = "window coordinates are small")]
        let position =
            (at.0.floor().clamp(-1.0e6, 1.0e6) as i32, at.1.floor().clamp(-1.0e6, 1.0e6) as i32);
        let translated = translate(event, kind, position);
        assert!(!self.confined || position.0 >= 0, "a confined pointer is on the frame");
        translated
    }

    /// The window's content view, which an OpenGL context draws into (`crate::gl`).
    pub(crate) fn content_view(&self) -> Id {
        assert!(!self.window.is_null(), "an open window");
        let view = pooled(|| send!(self.window, b"contentView\0"; Id));
        assert!(!view.is_null(), "a window has a content view");
        view
    }

    pub fn visible(&self) -> (bool, (f64, f64, f64, f64)) {
        assert!(!self.window.is_null(), "an open window");
        pooled(|| {
            let shown = send!(self.window, b"isVisible\0"; i8) != 0;
            let frame = send!(self.window, b"frame\0"; Rect);
            assert!(frame.size.x >= 0.0 && frame.size.y >= 0.0, "a size");
            (shown, (frame.origin.x, frame.origin.y, frame.size.x, frame.size.y))
        })
    }

    pub fn present(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        assert_eq!(pixels.len() as u64, u64::from(width) * u64::from(height), "the caller checked");
        let frame: Box<Vec<u32>> = Box::new(pixels.to_vec());
        let (data, bytes) = (frame.as_ptr().cast::<c_void>(), frame.len() * 4);
        let info = Box::into_raw(frame).cast::<c_void>();
        // SAFETY: `data` points at `bytes` bytes owned by the boxed vector behind `info`, which
        // stays alive until `release` frees it, when the provider is destroyed.
        let provider = unsafe { CGDataProviderCreateWithData(info, data, bytes, release) };
        if provider.is_null() {
            release(info, data, bytes);
            return Err(Error::System);
        }
        // SAFETY: creating a colour space has no preconditions.
        let space = unsafe { CGColorSpaceCreateDeviceRGB() };
        let (w, h) = (width as usize, height as usize);
        // SAFETY: the provider holds `w × h` 32-bit pixels in rows of `w × 4` bytes, matching the
        // format given; a null decode array means none.
        let image = unsafe {
            CGImageCreate(
                w,
                h,
                8,
                32,
                w * 4,
                space,
                BITMAP_INFO,
                provider,
                std::ptr::null(),
                false,
                0,
            )
        };
        // SAFETY: each was created above and is released once; the image keeps its own
        // references to the provider and the colour space.
        unsafe {
            CGDataProviderRelease(provider);
            CGColorSpaceRelease(space);
        }
        if image.is_null() {
            return Err(Error::System);
        }
        assert!(w > 0 && h > 0);
        pooled(|| {
            let view = send!(self.window, b"contentView\0"; Id);
            let layer = send!(view, b"layer\0"; Id);
            send!(layer, b"setContents:\0", image => Id; ());
        });
        // SAFETY: the layer retains the image it shows; this releases our reference only.
        unsafe { CGImageRelease(image) };
        assert!(bytes == pixels.len() * 4);
        Ok(())
    }
}

/// Whether none of `window` can be seen.
pub(crate) fn is_hidden(window: Id) -> bool {
    if window.is_null() {
        return false;
    }
    send!(window, b"occlusionState\0"; u64) & OCCLUSION_VISIBLE == 0
}

/// A length in whole points.
fn points(length: f64) -> i32 {
    assert!(length.is_finite(), "a place on the screens");
    #[allow(clippy::cast_possible_truncation, reason = "`as` stops at the ends of an i32")]
    let whole = length.round() as i32;
    assert!(whole == i32::MAX || whole == i32::MIN || (f64::from(whole) - length).abs() <= 0.5);
    whole
}

/// The edges a press at `at` (window points from the bottom left) takes hold of in a window of
/// `size` whose content is `content` high, the title bar above it: one, or two near a corner.
/// None inside.
fn edges(at: (f64, f64), size: (f64, f64), content: f64) -> Option<Grip> {
    assert!(content <= size.1, "the content is within the window");
    let side = if at.1 >= content { TITLE_MARGIN } else { EDGE_MARGIN };
    let beside = |reach: f64| (at.0 <= reach, at.0 >= size.0 - reach);
    let above = |reach: f64| (at.1 >= size.1 - reach, at.1 <= reach);
    let (mut left, mut right) = beside(side);
    let (mut top, mut bottom) = (above(TITLE_MARGIN).0, above(EDGE_MARGIN).1);
    if left || right {
        (top, bottom) = above(CORNER);
    } else if top || bottom {
        (left, right) = beside(CORNER);
    }
    // A window is far wider and higher than two corners; were it not, one side of each pair.
    (right, bottom) = (right && !left, bottom && !top);
    let held = left || right || top || bottom;
    assert!(!(left && right) && !(top && bottom), "one side of a pair");
    held.then_some(Grip::Edges { left, top, right, bottom })
}

/// Whether a press at `at` (window points from the bottom left) on the title bar of a window of
/// `size` is a plain one that moves the window: not at the window's edges, which resize it, nor
/// on its buttons, each given by its left edge and width, which are pressed
/// ([`Window::press_title_button`]). Between them it moves the window, as AppKit's bar does.
fn title_drags(at: (f64, f64), size: (f64, f64), buttons: &[(f64, f64)]) -> bool {
    let inside =
        at.0 > TITLE_MARGIN && at.0 < size.0 - TITLE_MARGIN && at.1 < size.1 - TITLE_MARGIN;
    let on_buttons = buttons.iter().any(|b| b.1 > 0.0 && at.0 >= b.0 && at.0 <= b.0 + b.1);
    assert!(buttons.len() <= TITLE_BUTTONS.len(), "the three at most");
    assert!(!inside || at.0 > 0.0, "inside is past the left edge");
    inside && !on_buttons
}

/// Frees a frame's buffer when Core Graphics is done with it.
extern "C" fn release(info: *mut c_void, _data: *const c_void, _size: usize) {
    assert!(!info.is_null());
    // SAFETY: `info` is the pointer `Box::into_raw` made in `present`, released exactly once.
    drop(unsafe { Box::from_raw(info.cast::<Vec<u32>>()) });
}

/// An AppKit event as an [`Event`], with the position flipped to the top-left origin.
/// A modifier key's change as a key going down or up: the left and right keys report as one,
/// down while its flag is set. Option is the game's Alt; Command is not reported.
fn modifier(code: u16, flags: u64) -> Option<Event> {
    let (key, flag) = match code {
        56 | 60 => (crate::KEY_SHIFT, SHIFT_FLAG),
        59 | 62 => (crate::KEY_CONTROL, CONTROL_FLAG),
        58 | 61 => (crate::KEY_ALT, OPTION_FLAG),
        _ => return None,
    };
    assert!(
        key == crate::KEY_SHIFT || key == crate::KEY_CONTROL || key == crate::KEY_ALT,
        "a reported modifier"
    );
    assert!(flag.is_power_of_two(), "one flag");
    let made = if flags & flag != 0 { Event::KeyDown(key) } else { Event::KeyUp(key) };
    assert!(matches!(made, Event::KeyDown(k) | Event::KeyUp(k) if k == key), "the same key");
    Some(made)
}

/// A scroll-wheel event's vertical delta, as a [`Event::Wheel`]: `scrollingDeltaY` (lines for a
/// mouse wheel, points when `hasPreciseScrollingDeltas`, a trackpad's), and none when it moved
/// only sideways or by less than a thousandth.
fn wheel(event: Id) -> Option<Event> {
    assert!(!event.is_null());
    let delta = send!(event, b"scrollingDeltaY\0"; f64);
    let precise = send!(event, b"hasPreciseScrollingDeltas\0"; i8) != 0;
    let delta_y_thousandths = crate::wheel_thousandths(delta);
    if delta_y_thousandths == 0 {
        return None;
    }
    assert!(delta_y_thousandths.abs() <= crate::WHEEL_THOUSANDTHS_MAX, "clamped");
    Some(Event::Wheel { delta_y_thousandths, precise })
}

/// Whether an event of `kind` is a mouse button going down or up.
fn is_button_edge(kind: u64) -> bool {
    let edge = matches!(kind, LEFT_DOWN | LEFT_UP | RIGHT_DOWN | RIGHT_UP | OTHER_DOWN | OTHER_UP);
    assert!(!edge || kind != MOVED, "a motion is no edge");
    assert!(!edge || !matches!(kind, LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED), "nor a drag");
    edge
}

/// An AppKit event as an [`Event`], at `at` (frame pixels) if it has a position.
fn translate(event: Id, kind: u64, at: (i32, i32)) -> Option<Event> {
    let position = || at;
    assert!(!event.is_null());
    let translated = match kind {
        KEY_DOWN => {
            let key = send!(event, b"keyCode\0"; u16);
            // `isARepeat`: AppKit's repeat of a held key, reported apart (`Event::KeyRepeat`).
            if send!(event, b"isARepeat\0"; i8) != 0 {
                Event::KeyRepeat(key)
            } else {
                Event::KeyDown(key)
            }
        }
        KEY_UP => Event::KeyUp(send!(event, b"keyCode\0"; u16)),
        FLAGS_CHANGED => {
            modifier(send!(event, b"keyCode\0"; u16), send!(event, b"modifierFlags\0"; u64))?
        }
        MOVED | LEFT_DRAGGED | RIGHT_DRAGGED | OTHER_DRAGGED => {
            let (x, y) = position();
            Event::MouseMoved { x, y }
        }
        SCROLL_WHEEL => wheel(event)?,
        OTHER_DOWN | OTHER_UP => {
            // Only the middle button is reported; a fourth or fifth button is no game input.
            if send!(event, b"buttonNumber\0"; i64) != MIDDLE_BUTTON_NUMBER {
                return None;
            }
            let (x, y) = position();
            let button = Button::Middle;
            if kind == OTHER_DOWN {
                Event::MouseDown { button, x, y }
            } else {
                Event::MouseUp { button, x, y }
            }
        }
        LEFT_DOWN | RIGHT_DOWN | LEFT_UP | RIGHT_UP => {
            let (x, y) = position();
            let button =
                if kind == LEFT_DOWN || kind == LEFT_UP { Button::Left } else { Button::Right };
            if kind == LEFT_DOWN || kind == RIGHT_DOWN {
                Event::MouseDown { button, x, y }
            } else {
                Event::MouseUp { button, x, y }
            }
        }
        _ => return None,
    };
    assert!(at.0.unsigned_abs() <= 1_000_000, "a clamped position");
    Some(translated)
}

#[cfg(test)]
mod tests {
    //! AppKit's events made by hand (`NSEvent`'s factory methods, and Quartz events for the
    //! wheel and the middle button), with no window and no window server needed, read through
    //! the same messages `Window::poll` sends: so the bindings' signatures and AppKit's meaning
    //! of each field are checked without anyone at the keyboard.
    //!
    //! The program asks AppKit on its main thread alone; the tests have a thread each, so those
    //! that ask it for an event take turns ([`at_app_kit`]).

    use super::{Id, Point, Sel, Selector, class, objc_msgSend, pooled, sel};
    use crate::{Button, Event};
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::{Mutex, PoisonError};

    thread_local! {
        /// Whether this thread has its turn at AppKit.
        static HAS_TURN: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `body` in a pool while no other test is at AppKit. The first event made has HIToolbox
    /// register its types, with no lock of its own: two threads doing that at once crashed the
    /// process in 3 of 42 runs (`TypeManager::Register` and `Retain`, 2026-12-26).
    fn at_app_kit(body: impl FnOnce()) {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!HAS_TURN.replace(true), "one turn at a time, not one within another");
        pooled(body);
        assert!(HAS_TURN.replace(false), "the turn lasted as long as the pool");
        drop(turn);
    }

    /// The pointer's pending motion is taken up before every button's press and release, and
    /// before no motion or key: the order the poll keeps a confined click in.
    #[test]
    fn a_button_s_edge_waits_for_the_motion_before_it() {
        use super::{
            KEY_DOWN, LEFT_DOWN, LEFT_DRAGGED, LEFT_UP, MOVED, OTHER_DOWN, OTHER_UP, RIGHT_DOWN,
            RIGHT_DRAGGED, RIGHT_UP, is_button_edge,
        };
        for kind in [LEFT_DOWN, LEFT_UP, RIGHT_DOWN, RIGHT_UP, OTHER_DOWN, OTHER_UP] {
            assert!(is_button_edge(kind), "{kind}");
        }
        for kind in [MOVED, LEFT_DRAGGED, RIGHT_DRAGGED, KEY_DOWN] {
            assert!(!is_button_edge(kind), "{kind}");
        }
    }

    /// A kept selector is the runtime's own for its name, the first time and after.
    #[test]
    fn a_kept_selector_is_the_runtime_s() {
        let (first, second) = (Selector::unknown(), Selector::unknown());
        for _ in 0..3 {
            assert_eq!(first.named(b"length\0"), sel(b"length\0"));
            assert_eq!(second.named(b"retain\0"), sel(b"retain\0"));
        }
        assert_ne!(first.named(b"length\0"), second.named(b"retain\0"), "a name each");
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreateMouseEvent(
            source: *const c_void,
            kind: u32,
            at: Point,
            button: u32,
        ) -> *mut c_void;
        fn CGEventCreateScrollWheelEvent2(
            source: *const c_void,
            units: u32,
            wheels: u32,
            wheel_1: i32,
            wheel_2: i32,
            wheel_3: i32,
        ) -> *mut c_void;
        fn CFRelease(object: *const c_void);
    }

    /// A key event of `kind` (down, up, or a modifier's change) with `flags`, typing
    /// `characters`, as `+[NSEvent keyEventWithType:...]` makes it.
    fn key(kind: u64, code: u16, flags: u64, characters: &str, repeat: bool) -> Id {
        assert!(HAS_TURN.get(), "events are made in turn (`at_app_kit`)");
        let text = super::string(characters);
        let made = send!(class(b"NSEvent\0"),
            b"keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:\0",
            kind => u64, Point { x: 0.0, y: 0.0 } => Point, flags => u64, 0.0 => f64,
            0 => isize, std::ptr::null_mut() => Id, text => Id, text => Id, repeat => bool,
            code => u16; Id);
        assert!(!made.is_null(), "AppKit makes key events without a window");
        made
    }

    /// The Quartz event `quartz` as an `NSEvent` (none if it could not be made), released.
    fn from_quartz(quartz: *mut c_void) -> Option<Id> {
        assert!(HAS_TURN.get(), "events are made in turn (`at_app_kit`)");
        if quartz.is_null() {
            return None;
        }
        let made = send!(class(b"NSEvent\0"), b"eventWithCGEvent:\0", quartz => *mut c_void; Id);
        // SAFETY: `quartz` was created above this call by a `Create` function and is released
        // once; the `NSEvent` keeps its own reference.
        unsafe { CFRelease(quartz) };
        (!made.is_null()).then_some(made)
    }

    /// A key going down is `KeyDown` by its virtual key code, held down it is `KeyRepeat`,
    /// up `KeyUp`; it types its characters, but not the arrows' private-use codes or Return.
    #[test]
    fn keys_become_downs_repeats_ups_and_text() {
        at_app_kit(|| {
            let down = key(super::KEY_DOWN, 0, 0, "a", false);
            assert_eq!(send!(down, b"type\0"; u64), super::KEY_DOWN);
            assert_eq!(super::translate(down, super::KEY_DOWN, (0, 0)), Some(Event::KeyDown(0)));
            let held = key(super::KEY_DOWN, 0, 0, "a", true);
            assert_eq!(super::translate(held, super::KEY_DOWN, (0, 0)), Some(Event::KeyRepeat(0)));
            let up = key(super::KEY_UP, 0, 0, "a", false);
            assert_eq!(super::translate(up, super::KEY_UP, (0, 0)), Some(Event::KeyUp(0)));
            let mut events = Vec::new();
            super::typed(down, &mut events);
            super::typed(key(super::KEY_DOWN, 1, 0, "\u{e9}", false), &mut events);
            super::typed(key(super::KEY_DOWN, crate::KEY_UP, 0, "\u{f700}", false), &mut events);
            super::typed(key(super::KEY_DOWN, crate::KEY_RETURN, 0, "\r", false), &mut events);
            assert_eq!(events, [Event::Text('a'), Event::Text('\u{e9}')], "printable text only");
        });
    }

    /// The sides, the bottom and the top take hold of their edge, also from just outside the
    /// window, and near a corner of both; the content and the title bar's middle of none. Where
    /// the title bar is plain, a press either moves the window or sizes it, never neither.
    #[test]
    fn the_edges_are_held_at_the_windows_rim() {
        let held = |x: f64, y: f64| match super::edges((x, y), (800.0, 628.0), 600.0) {
            Some(super::Grip::Edges { left, top, right, bottom }) => [left, top, right, bottom],
            _ => [false; 4],
        };
        for x in [-3.0, 0.0, 4.0] {
            assert_eq!(held(x, 300.0), [true, false, false, false], "{x}: left");
            assert_eq!(held(800.0 - x, 300.0), [false, false, true, false], "{x}: right");
            assert_eq!(held(400.0, x), [false, false, false, true], "{x}: bottom");
            assert_eq!(held(400.0, 628.0 - x), [false, true, false, false], "{x}: top");
        }
        assert_eq!(held(2.0, 12.0), [true, false, false, true], "bottom left, by the side");
        assert_eq!(held(788.0, 2.0), [false, false, true, true], "bottom right, by the bottom");
        assert_eq!(held(1.0, 620.0), [true, true, false, false], "top left");
        assert_eq!(held(799.0, 627.0), [false, true, true, false], "top right");
        for (x, y) in [(400.0, 300.0), (5.0, 300.0), (12.0, 12.0), (400.0, 612.0)] {
            assert_eq!(held(x, y), [false; 4], "{x}, {y}");
        }
        for x in 0..=800 {
            let at = (f64::from(x), 612.0);
            let moves = super::title_drags(at, (800.0, 628.0), &[]);
            assert!(moves != (held(at.0, at.1) != [false; 4]), "{x}: one of the two");
        }
    }

    /// A press on the title bar moves the window, except on the three buttons and within a few
    /// points of the window's edges; between the buttons, it moves it too.
    #[test]
    fn the_title_bar_drags_away_from_its_buttons_and_edges() {
        let buttons = [(7.0, 14.0), (27.0, 14.0), (47.0, 14.0)];
        let drags = |x: f64, y: f64| super::title_drags((x, y), (800.0, 628.0), &buttons);
        assert!(drags(400.0, 612.0) && drags(80.0, 612.0), "the bar");
        assert!(drags(24.0, 612.0) && drags(66.0, 612.0), "between and beside the buttons");
        for x in [2.0, 10.0, 21.0, 27.0, 50.0, 61.0, 797.0] {
            assert!(!drags(x, 612.0), "{x}: an edge or a button");
        }
        assert!(!drags(400.0, 625.0), "the top edge resizes");
        assert!(super::title_drags((20.0, 612.0), (800.0, 628.0), &[(0.0, 0.0); 3]), "no buttons");
    }

    /// A modifier's change is its key going down while its flag is set and up when it is
    /// clear, left and right alike; Option is Alt; Command and Caps Lock are not reported.
    #[test]
    fn modifiers_go_down_and_up_by_their_flags() {
        at_app_kit(|| {
            let cases = [
                (56, super::SHIFT_FLAG, crate::KEY_SHIFT),
                (60, super::SHIFT_FLAG, crate::KEY_SHIFT),
                (59, super::CONTROL_FLAG, crate::KEY_CONTROL),
                (62, super::CONTROL_FLAG, crate::KEY_CONTROL),
                (58, super::OPTION_FLAG, crate::KEY_ALT),
                (61, super::OPTION_FLAG, crate::KEY_ALT),
            ];
            for (code, flag, reported) in cases {
                let pressed = key(super::FLAGS_CHANGED, code, flag, "", false);
                let read = super::translate(pressed, super::FLAGS_CHANGED, (0, 0));
                assert_eq!(read, Some(Event::KeyDown(reported)), "{code} down");
                let released = key(super::FLAGS_CHANGED, code, 0, "", false);
                let read = super::translate(released, super::FLAGS_CHANGED, (0, 0));
                assert_eq!(read, Some(Event::KeyUp(reported)), "{code} up");
            }
            let command = key(super::FLAGS_CHANGED, 55, super::COMMAND_FLAG, "", false);
            assert_eq!(super::translate(command, super::FLAGS_CHANGED, (0, 0)), None);
            let caps = key(super::FLAGS_CHANGED, 57, 1 << 16, "", false);
            assert_eq!(super::translate(caps, super::FLAGS_CHANGED, (0, 0)), None);
        });
    }

    /// The left and right buttons go down and up where the event is; a move or a drag is a
    /// move; the middle button is `Middle` and a fourth button nothing.
    #[test]
    fn mouse_buttons_and_moves_are_reported_where_they_are() {
        at_app_kit(|| {
            let mouse = |kind: u64| -> Id {
                assert!(HAS_TURN.get(), "events are made in turn (`at_app_kit`)");
                let made = send!(class(b"NSEvent\0"),
                    b"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:\0",
                    kind => u64, Point { x: 5.0, y: 6.0 } => Point, 0 => u64, 0.0 => f64,
                    0 => isize, std::ptr::null_mut() => Id, 0 => isize, 1 => isize,
                    1.0 => f32; Id);
                assert!(!made.is_null(), "AppKit makes mouse events without a window");
                made
            };
            let at = (12, 34);
            let left = Button::Left;
            let right = Button::Right;
            let cases = [
                (super::LEFT_DOWN, Event::MouseDown { button: left, x: 12, y: 34 }),
                (super::LEFT_UP, Event::MouseUp { button: left, x: 12, y: 34 }),
                (super::RIGHT_DOWN, Event::MouseDown { button: right, x: 12, y: 34 }),
                (super::RIGHT_UP, Event::MouseUp { button: right, x: 12, y: 34 }),
                (super::MOVED, Event::MouseMoved { x: 12, y: 34 }),
                (super::LEFT_DRAGGED, Event::MouseMoved { x: 12, y: 34 }),
                (super::RIGHT_DRAGGED, Event::MouseMoved { x: 12, y: 34 }),
            ];
            for (kind, expected) in cases {
                let event = mouse(kind);
                assert_eq!(send!(event, b"type\0"; u64), kind);
                assert_eq!(super::translate(event, kind, at), Some(expected), "type {kind}");
            }
            let place = Point { x: 5.0, y: 6.0 };
            // SAFETY: no event source; a mouse event of a valid type and button.
            let middle =
                from_quartz(unsafe { CGEventCreateMouseEvent(std::ptr::null(), 25, place, 2) });
            // SAFETY: as above, the fourth button (number 3).
            let fourth =
                from_quartz(unsafe { CGEventCreateMouseEvent(std::ptr::null(), 25, place, 3) });
            let (Some(middle), Some(fourth)) = (middle, fourth) else {
                eprintln!("Quartz made no mouse events here; the middle button is not checked");
                return;
            };
            let down = Event::MouseDown { button: Button::Middle, x: 12, y: 34 };
            assert_eq!(super::translate(middle, super::OTHER_DOWN, at), Some(down));
            assert_eq!(super::translate(fourth, super::OTHER_DOWN, at), None, "no fourth");
        });
    }

    /// A wheel's lines and a trackpad's points both become thousandths, the trackpad's marked
    /// precise; the sign is the event's.
    #[test]
    fn the_wheel_turns_in_thousandths() {
        at_app_kit(|| {
            // SAFETY: no event source; one wheel turned by whole lines (unit 1), then by pixels
            // (unit 0), as a trackpad scrolls.
            let lines = from_quartz(unsafe {
                CGEventCreateScrollWheelEvent2(std::ptr::null(), 1, 1, -2, 0, 0)
            });
            // SAFETY: as above.
            let pixels = from_quartz(unsafe {
                CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, 30, 0, 0)
            });
            let (Some(lines), Some(pixels)) = (lines, pixels) else {
                eprintln!("Quartz made no wheel events here; the wheel is not checked");
                return;
            };
            assert_eq!(send!(lines, b"type\0"; u64), super::SCROLL_WHEEL);
            let Some(Event::Wheel { delta_y_thousandths, precise }) =
                super::translate(lines, super::SCROLL_WHEEL, (0, 0))
            else {
                panic!("a wheel event");
            };
            assert!(delta_y_thousandths < 0 && !precise, "{delta_y_thousandths} {precise}");
            let Some(Event::Wheel { delta_y_thousandths, precise }) =
                super::translate(pixels, super::SCROLL_WHEEL, (0, 0))
            else {
                panic!("a wheel event");
            };
            assert!(delta_y_thousandths > 0 && precise, "{delta_y_thousandths} {precise}");
        });
    }
}
