//! Typed text on Linux through Xlib's own input method (`@im=none`): dead keys and the Compose
//! key give the accented character, as UTF-8, where `XLookupString` gives Latin-1 and no
//! composing. No input method server (IBus, fcitx) is used, so there is no writing of Chinese,
//! Japanese or Korean, which the English port does not need, and no key arrives twice.

use crate::Error;
use crate::linux::{function, functions};
use std::ffi::{CStr, c_char, c_void};

type Display = *mut c_void;
type Id = u64;

/// `LC_CTYPE` in glibc.
const LC_CTYPE: i32 = 0;
/// `XIMPreeditNothing | XIMStatusNothing`: the method draws nothing of its own.
const STYLE: u64 = 0x0008 | 0x0400;
/// `XLookupChars` and `XLookupBoth`: the lookup gave characters.
const CHARS: i32 = 2;
const BOTH: i32 = 4;
/// Bytes of one key's text at most.
const TEXT_BYTES: usize = 64;
/// The bytes of `TEXT_BYTES`, as Xlib takes them.
const TEXT_ROOM: i32 = 64;
const _: () = assert!(TEXT_BYTES == TEXT_ROOM as usize);

unsafe extern "C" {
    fn setlocale(category: i32, locale: *const c_char) -> *const c_char;
}

type CreateContext = unsafe extern "C" fn(*mut c_void, ...) -> *mut c_void;

functions!(Method {
    modifiers = c"XSetLocaleModifiers": (*const c_char) -> *const c_char;
    open = c"XOpenIM": (Display, *mut c_void, *mut c_char, *mut c_char) -> *mut c_void;
    close = c"XCloseIM": (*mut c_void) -> i32;
    destroy = c"XDestroyIC": (*mut c_void) -> ();
    focus = c"XSetICFocus": (*mut c_void) -> ();
    filter = c"XFilterEvent": (*mut c_void, Id) -> i32;
    lookup = c"Xutf8LookupString":
        (*mut c_void, *mut c_void, *mut u8, i32, *mut u64, *mut i32) -> i32;
});

/// Takes the person's locale for characters once in the process, or `C.UTF-8` where it is the
/// plain C locale, whose compose tables are empty.
fn take_locale() {
    const { assert!(LC_CTYPE == 0, "glibc's character category") };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: a NUL-terminated name; called once, as the first window opens, before the
        // game starts threads that might read the locale. Rust's library reads none.
        let taken = unsafe { setlocale(LC_CTYPE, c"".as_ptr()) };
        let plain = taken.is_null() || {
            // SAFETY: `setlocale` returns a NUL-terminated name, its own to keep.
            let name = unsafe { CStr::from_ptr(taken) };
            name == c"C" || name == c"POSIX"
        };
        if plain {
            // SAFETY: as above.
            unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) };
        }
    });
    assert!(ONCE.is_completed(), "taken");
}

/// A window's input method and context.
pub(crate) struct Text {
    x: Method,
    method: *mut c_void,
    context: *mut c_void,
}

impl Text {
    /// The input method of `display` for `window`; none where there is none to open.
    pub(crate) fn open(x11: *mut c_void, display: Display, window: Id) -> Option<Text> {
        assert!(!x11.is_null() && !display.is_null(), "an open library and display");
        assert!(window != 0, "a window");
        take_locale();
        let x = Method::load(x11).ok()?;
        // SAFETY: the signature is Xlib's own, variadic as `XCreateIC` is.
        let create = unsafe { function::<CreateContext>(x11, c"XCreateIC") }.ok()?;
        // SAFETY: the display is open; the names are NUL-terminated; the context's arguments
        // are name and value pairs ended by a null name, the values as Xlib's types.
        let (method, context) = unsafe {
            (x.modifiers)(c"@im=none".as_ptr());
            let method =
                (x.open)(display, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            if method.is_null() {
                return None;
            }
            let context = create(
                method,
                c"inputStyle".as_ptr(),
                STYLE,
                c"clientWindow".as_ptr(),
                window,
                c"focusWindow".as_ptr(),
                window,
                std::ptr::null::<c_char>(),
            );
            if context.is_null() {
                (x.close)(method);
                return None;
            }
            (x.focus)(context);
            (method, context)
        };
        Some(Text { x, method, context })
    }

    /// Whether the method takes `record` (an `XEvent`) as part of a character it is composing:
    /// nothing is then typed by it, though the key still is the game's.
    pub(crate) fn filter(&self, record: *mut c_void) -> bool {
        assert!(!record.is_null(), "an event");
        assert!(!self.method.is_null(), "an open method");
        // SAFETY: `record` is a whole `XEvent` the caller holds; 0 is `None`, any window.
        unsafe { (self.x.filter)(record, 0) != 0 }
    }

    /// The characters a key press `record` types: a composed one too, which arrives as a press
    /// with no key.
    pub(crate) fn lookup(&self, record: *mut c_void) -> Vec<char> {
        assert!(!record.is_null(), "an event");
        let mut bytes = [0u8; TEXT_BYTES];
        let (mut symbol, mut status) = (0u64, 0i32);
        // SAFETY: the context is open; `record` is a key press; at most `TEXT_ROOM` bytes are
        // written into `bytes`.
        let count = unsafe {
            (self.x.lookup)(
                self.context,
                record,
                bytes.as_mut_ptr(),
                TEXT_ROOM,
                &raw mut symbol,
                &raw mut status,
            )
        };
        if status != CHARS && status != BOTH {
            return Vec::new();
        }
        let count = usize::try_from(count).unwrap_or(0).min(TEXT_BYTES);
        let text = String::from_utf8_lossy(&bytes[..count]);
        let found: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        assert!(found.len() <= TEXT_BYTES, "a bounded text");
        found
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        assert!(!self.context.is_null() && !self.method.is_null(), "open");
        // SAFETY: the context and method are this one's, closed once, before the display.
        unsafe {
            (self.x.destroy)(self.context);
            (self.x.close)(self.method);
        }
    }
}
