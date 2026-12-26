//! A window made but never put on the screen (`Window::unshown`), so nobody at the machine sees
//! anything: what AppKit does with it when it is asked to close, when the program is asked to
//! quit, and how frames go while it cannot be seen. AppKit insists on the main thread, which
//! the usual test harness does not give, so this file has a `main` of its own (`harness =
//! false`) that answers the two ways `cargo test` and `cargo nextest` call it.

#[cfg(target_os = "macos")]
use std::ffi::c_void;

const NAME: &str = "an_unseen_window_closes_when_asked_and_never_waits";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| arguments.iter().any(|a| a == flag);
    if has("--list") {
        if !has("--ignored") {
            println!("{NAME}: test");
        }
        return;
    }
    let filter = arguments.iter().find(|a| !a.starts_with('-'));
    if has("--ignored") || filter.is_some_and(|f| !NAME.contains(f.as_str())) {
        return;
    }
    #[cfg(target_os = "macos")]
    check();
    println!("test {NAME} ... ok");
}

#[cfg(target_os = "macos")]
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
    fn sel_registerName(name: *const u8) -> *mut c_void;
    fn objc_msgSend();
}

/// Sends the message `selector` with one object to `receiver`, for an object.
#[cfg(target_os = "macos")]
fn send(receiver: *mut c_void, selector: &[u8], argument: *mut c_void) -> *mut c_void {
    assert_eq!(selector.last(), Some(&0), "NUL-terminated");
    type Message = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
    // SAFETY: `objc_msgSend` is called in the signature of the methods this file sends, which
    // take one object at most and return an object or nothing.
    let message: Message = unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    // SAFETY: a live receiver that has the method, as above.
    unsafe { message(receiver, sel_registerName(selector.as_ptr()), argument) }
}

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventGetLocation(event: *mut c_void) -> Point;
    fn CGEventGetUnflippedLocation(event: *mut c_void) -> Point;
}

/// `NSPoint` and `CGPoint`.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Point(f64, f64);

/// `NSRect`: the origin, then the size.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Rect(f64, f64, f64, f64);

/// A left button event (`kind`: 1 down, 2 up, 6 dragged) at `at`, in points from the bottom left
/// of the window numbered `window`. Nothing is told the system, and nobody's mouse moves.
#[cfg(target_os = "macos")]
fn button_event(kind: u64, at: (f64, f64), window: isize) -> *mut c_void {
    type Make = unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        u64,
        Point,
        u64,
        f64,
        isize,
        *mut c_void,
        isize,
        isize,
        f32,
    ) -> *mut c_void;
    let name = b"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:\
                 eventNumber:clickCount:pressure:\0";
    let null = std::ptr::null_mut();
    // SAFETY: the message is sent in its method's own signature, to a class AppKit has.
    let event = unsafe {
        let make: Make = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let class = objc_getClass(c"NSEvent".as_ptr());
        let selector = sel_registerName(name.as_ptr());
        make(class, selector, kind, Point(at.0, at.1), 0, 0.0, window, null, 0, 1, 1.0)
    };
    assert!(!event.is_null(), "an event");
    event
}

/// Puts `window`'s frame, whose content is `content` tall, in the top left corner of the main
/// screen, where a made event's place in the window and on the screen are the same.
///
/// A Quartz event holds both places, from the top left, and AppKit reads `locationInWindow` from
/// the one in the window. The window server writes both for a real press. For a made one AppKit
/// writes them itself, and on macOS 26.7.3 (GitHub's Mac, 2026-12-26) an event that had been
/// through the queue came back with its screen place for both: pressed at (399, 150) of a window
/// 332 tall whose corner was at (120, 120), it read (519, 332 - 498). In the corner the event says
/// what a real one would, whichever of the two is read.
#[cfg(target_os = "macos")]
fn to_corner(window: &mut platform::Window, native: *mut c_void, content: f64) {
    type Frame = unsafe extern "C" fn(*mut c_void, *mut c_void) -> Rect;
    let frame = || {
        // SAFETY: `frame` takes nothing and returns a rectangle, sent to the live window.
        unsafe {
            let frame: Frame = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            frame(native, sel_registerName(c"frame".as_ptr().cast()))
        }
    };
    let (width, title) = (frame().2, frame().3 - content);
    assert!(title > 0.0, "a title bar");
    let screen = window.screens()[0].frame;
    window.place((0.0, screen.3 - title - content, width, content));
    let placed = frame();
    assert_eq!((placed.0, placed.1 + placed.3), (0.0, screen.3), "in the corner: {placed:?}");
}

/// Puts a [`button_event`] at the end of this program's own queue.
#[cfg(target_os = "macos")]
fn post(app: *mut c_void, kind: u64, at: (f64, f64), window: isize) {
    type Post = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, bool);
    let event = button_event(kind, at, window);
    // SAFETY: the message is sent in its method's own signature, to the live application.
    unsafe {
        let post: Post = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        post(app, sel_registerName(c"postEvent:atStart:".as_ptr().cast()), event, false);
    }
}

/// What AppKit and Quartz say of a press at `at` that is made and not posted: its place in the
/// window as made, on the screens (from the top and from the bottom), and in the window again
/// once its Quartz event was asked for, as the platform asks.
#[cfg(target_os = "macos")]
fn readings(at: (f64, f64), window: isize) -> String {
    type Place = unsafe extern "C" fn(*mut c_void, *mut c_void) -> Point;
    let event = button_event(1, at, window);
    // SAFETY: `locationInWindow` takes nothing and returns a point, in registers on this
    // processor and as `NSPoint` on every other; the Quartz event lives as long as the event.
    unsafe {
        let place: Place = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let selector = sel_registerName(c"locationInWindow".as_ptr().cast());
        let made = place(event, selector);
        let quartz = send(event, b"CGEvent\0", std::ptr::null_mut());
        if quartz.is_null() {
            return format!("asked for {at:?}: in the window {made:?}, no Quartz event");
        }
        let (down, up) = (CGEventGetLocation(quartz), CGEventGetUnflippedLocation(quartz));
        let after = place(event, selector);
        format!(
            "asked for {at:?}: in the window {made:?}, then {after:?}; on screen {down:?}, {up:?}"
        )
    }
}

/// A window's right edge dragged by events of this program's
/// own: each poll returns with the button still held, the window follows, the game sees no
/// click, and after the button comes up the mouse is the game's again.
#[cfg(target_os = "macos")]
fn check_edges(app: *mut c_void) {
    use platform::{Event, Window};
    // Its first polls only: a window without the keyboard would come to the front at the press.
    let mut window = Window::unshown("Sized", 400, 300).expect("as the others");
    let windows = send(app, b"windows\0", std::ptr::null_mut());
    let last = send(windows, b"lastObject\0", std::ptr::null_mut());
    let number = send(last, b"windowNumber\0", std::ptr::null_mut()) as isize;
    assert!(number > 0, "the window server knows it");
    to_corner(&mut window, last, 300.0);
    let before = window.placement().expect("a window");
    let mut events = Vec::new();
    post(app, 1, (399.0, 150.0), number);
    post(app, 6, (449.0, 170.0), number);
    window.poll(&mut events);
    let wider = window.placement().expect("a window");
    // A failure says which it was: `sizing` holds the edges held, the place and sizes they were
    // found from, the area pressed and the pointer's way; then how a press's place reads here.
    assert_eq!(
        wider,
        (before.0, before.1, before.2 + 50.0, before.3),
        "held: {before:?}\n{window:?}\n{}\n{:?}",
        readings((399.0, 150.0), number),
        window.screens()
    );
    post(app, 2, (439.0, 150.0), number);
    window.poll(&mut events);
    let wider = window.placement().expect("a window");
    assert_eq!(wider, (before.0, before.1, before.2 + 40.0, before.3), "let go");
    let clicked = |e: &Event| matches!(e, Event::MouseDown { .. } | Event::MouseUp { .. });
    assert!(!events.iter().any(clicked), "no click of the game's: {events:?}");
    post(app, 6, (300.0, 150.0), number);
    window.poll(&mut events);
    assert_eq!(window.placement(), Some(wider), "no longer held");
}

/// The window's close button, its middle in window points, and whether it is lit.
#[cfg(target_os = "macos")]
fn close_button(window: *mut c_void) -> (*mut c_void, (f64, f64)) {
    type Bounds = unsafe extern "C" fn(*mut c_void, *mut c_void) -> Rect;
    type Convert = unsafe extern "C" fn(*mut c_void, *mut c_void, Rect, *mut c_void) -> Rect;
    type Button = unsafe extern "C" fn(*mut c_void, *mut c_void, u64) -> *mut c_void;
    // SAFETY: each message is sent in its method's own signature to the live window and its
    // button; `NSWindowCloseButton` is 0, and a null view is the window's own coordinates.
    unsafe {
        let button: Button = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let button = button(window, sel_registerName(c"standardWindowButton:".as_ptr().cast()), 0);
        assert!(!button.is_null(), "a titled window has one");
        let bounds: Bounds = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let bounds = bounds(button, sel_registerName(c"bounds".as_ptr().cast()));
        let convert: Convert = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let selector = sel_registerName(c"convertRect:toView:".as_ptr().cast());
        let place = convert(button, selector, bounds, std::ptr::null_mut());
        (button, (place.0 + place.2 / 2.0, place.1 + place.3 / 2.0))
    }
}

#[cfg(target_os = "macos")]
fn lit(button: *mut c_void) -> bool {
    type Lit = unsafe extern "C" fn(*mut c_void, *mut c_void) -> i8;
    // SAFETY: `isHighlighted` takes nothing and returns a BOOL.
    unsafe {
        let lit: Lit = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        lit(button, sel_registerName(c"isHighlighted".as_ptr().cast())) != 0
    }
}

/// The title bar's close button pressed by events of this program's own: the poll returns
/// with the mouse still down (AppKit's own press would wait for it, and this test with it: a
/// watchdog ends a test that hangs), the button lights while the pointer is on it and goes dark
/// off it, letting go elsewhere does nothing, and a click closes the window as asked.
#[cfg(target_os = "macos")]
fn check_buttons(app: *mut c_void) {
    use platform::{Event, Window};
    let mut window = Window::unshown("Buttons", 400, 300).expect("as the others");
    let windows = send(app, b"windows\0", std::ptr::null_mut());
    let last = send(windows, b"lastObject\0", std::ptr::null_mut());
    let number = send(last, b"windowNumber\0", std::ptr::null_mut()) as isize;
    to_corner(&mut window, last, 300.0);
    let (button, middle) = close_button(last);
    assert!(middle.1 > 300.0, "in the title bar: {middle:?}");
    let watchdog = std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(20));
        eprintln!("a press on the title bar's button held the program");
        std::process::exit(1);
    });
    let mut events = Vec::new();
    post(app, 1, middle, number);
    window.poll(&mut events);
    assert!(lit(button), "pressed");
    post(app, 6, (200.0, 150.0), number);
    window.poll(&mut events);
    assert!(!lit(button), "the pointer left it");
    post(app, 2, (200.0, 150.0), number);
    window.poll(&mut events);
    assert!(!events.contains(&Event::Closed), "let go elsewhere: {events:?}");
    let clicked = |e: &Event| matches!(e, Event::MouseDown { .. } | Event::MouseUp { .. });
    assert!(!events.iter().any(clicked), "no click of the game's: {events:?}");
    post(app, 1, middle, number);
    post(app, 2, middle, number);
    window.poll(&mut events);
    assert!(!lit(button), "let go");
    assert_eq!(events.iter().filter(|e| **e == Event::Closed).count(), 1, "{events:?}");
    drop(watchdog);
}

#[cfg(target_os = "macos")]
fn check() {
    use platform::{Event, Metal, Window};
    let Ok(mut window) = Window::unshown("Unseen", 320, 240) else {
        eprintln!("no window server here; skipping");
        return;
    };
    let nothing = std::ptr::null_mut();
    let mut events = Vec::new();
    window.poll(&mut events);
    events.clear();
    window.poll(&mut events);
    assert!(!events.contains(&Event::Closed), "unseen is not closed: {events:?}");
    assert!(window.hidden(), "nothing of it can be seen");
    assert!(!window.changing(), "no full screen");

    // SAFETY: the class exists once AppKit is loaded.
    let class = unsafe { objc_getClass(c"NSApplication".as_ptr()) };
    let app = send(class, b"sharedApplication\0", nothing);
    // Quitting from the Dock or at logout: AppKit would end the process here, were it not
    // refused; the game is told to close instead, once.
    send(app, b"terminate:\0", nothing);
    window.poll(&mut events);
    assert_eq!(events.iter().filter(|e| **e == Event::Closed).count(), 1, "{events:?}");
    events.clear();
    window.poll(&mut events);
    assert!(!events.contains(&Event::Closed), "said once");

    // A second of frames through Metal and by pixels, which nobody sees, waits for no display.
    let clock = platform::Clock::start().expect("a clock");
    match Metal::on_window(&window, 320, 240, true) {
        Ok(mut metal) => {
            for _ in 0..60 {
                metal.begin();
                metal.clear(0, 1.0);
                metal.present().expect("an unseen frame is no failure");
            }
        }
        Err(error) => eprintln!("no Metal here ({error:?}); its frames are not checked"),
    }
    for _ in 0..60 {
        window.present(&vec![0; 320 * 240]).expect("a frame");
    }
    let taken = clock.elapsed();
    eprintln!("120 unseen frames in {taken:?}");
    assert!(taken < std::time::Duration::from_secs(5), "{taken:?}");

    window.set_awake(true);
    window.set_awake(false);
    drop(window);
    check_edges(app);
    check_buttons(app);
    // The next window starts clean.
    let mut next = Window::unshown("Next", 320, 240).expect("as the first");
    events.clear();
    next.poll(&mut events);
    assert!(!events.contains(&Event::Closed), "{events:?}");
}
