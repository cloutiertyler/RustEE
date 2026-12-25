//! What AppKit asks the program itself: whether the window may close, whether the program may
//! quit, and when full screen begins and ends. One object answers as the window's and the
//! application's delegate, a class made at run time.
//!
//! Closing is only noted, for the next poll to report: the window hides for other reasons too
//! (put in the Dock, Command-H), which must not end a game. Quitting from the Dock, or as the
//! person logs out, would end the process on the spot (`terminate:` calls `exit`), with the
//! options unsaved and the others in a network game waiting; it is refused and noted the same way,
//! so the game leaves as it does by Command-Q.

use crate::macos::{Id, Sel, class, objc_msgSend, sel, send};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

unsafe extern "C" {
    fn objc_allocateClassPair(superclass: Id, name: *const std::ffi::c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(
        class: Id,
        name: Sel,
        method: *const c_void,
        types: *const std::ffi::c_char,
    ) -> i8;
}

/// The person asked to close the window or to quit, not yet reported.
static CLOSE_ASKED: AtomicBool = AtomicBool::new(false);
/// The window is on its way into or out of full screen.
static CHANGING: AtomicBool = AtomicBool::new(false);
/// The delegate, made once and kept for the process's life (delegates are not retained).
static DELEGATE: AtomicUsize = AtomicUsize::new(0);

/// A delegate method: its one argument, and its answer (a `BOOL` or an enumeration, 0 or 1).
type Method = extern "C" fn(Id, Sel, Id) -> usize;

/// `windowShouldClose:` (no) and `applicationShouldTerminate:` (`NSTerminateCancel`).
extern "C" fn close_asked(this: Id, selector: Sel, _sender: Id) -> usize {
    assert!(!this.is_null(), "nil is never sent a message");
    assert!(!selector.is_null(), "called by a name");
    CLOSE_ASKED.store(true, Ordering::Relaxed);
    0
}

/// `applicationSupportsSecureRestorableState:`, yes: AppKit warns of any other answer.
extern "C" fn yes(this: Id, selector: Sel, _sender: Id) -> usize {
    assert!(!this.is_null(), "nil is never sent a message");
    assert!(!selector.is_null(), "called by a name");
    1
}

extern "C" fn change_begins(this: Id, selector: Sel, _sender: Id) -> usize {
    assert!(!this.is_null(), "nil is never sent a message");
    assert!(!selector.is_null(), "called by a name");
    CHANGING.store(true, Ordering::Relaxed);
    0
}

extern "C" fn change_ends(this: Id, selector: Sel, _sender: Id) -> usize {
    assert!(!this.is_null(), "nil is never sent a message");
    assert!(!selector.is_null(), "called by a name");
    CHANGING.store(false, Ordering::Relaxed);
    0
}

const METHODS: [(&[u8], Method); 9] = [
    (b"windowShouldClose:\0", close_asked),
    (b"applicationShouldTerminate:\0", close_asked),
    (b"applicationSupportsSecureRestorableState:\0", yes),
    (b"windowWillEnterFullScreen:\0", change_begins),
    (b"windowWillExitFullScreen:\0", change_begins),
    (b"windowDidEnterFullScreen:\0", change_ends),
    (b"windowDidExitFullScreen:\0", change_ends),
    (b"windowDidFailToEnterFullScreen:\0", change_ends),
    (b"windowDidFailToExitFullScreen:\0", change_ends),
];

/// The delegate, its class registered on the first call (windows are made on the main thread);
/// null when the runtime refuses the class.
pub(crate) fn delegate() -> Id {
    let made = DELEGATE.load(Ordering::Relaxed);
    if made != 0 {
        return made as Id;
    }
    // SAFETY: a live superclass and a NUL-terminated name; null when the name is taken.
    let own =
        unsafe { objc_allocateClassPair(class(b"NSObject\0"), c"EmpireEarthDelegate".as_ptr(), 0) };
    if own.is_null() {
        return std::ptr::null_mut();
    }
    for (name, method) in METHODS {
        // SAFETY: the class is not yet registered; the method takes the receiver, the selector
        // and one object and answers in the integer register, as the type string says.
        let added =
            unsafe { class_addMethod(own, sel(name), method as *const c_void, c"Q@:@".as_ptr()) };
        assert!(added != 0, "a method once");
    }
    // SAFETY: allocated above, its methods added, registered once.
    unsafe { objc_registerClassPair(own) };
    let allocated = send!(own, b"alloc\0"; Id);
    let object = send!(allocated, b"init\0"; Id);
    assert!(!object.is_null(), "a plain object");
    DELEGATE.store(object as usize, Ordering::Relaxed);
    object
}

/// Forgets what a window before this one left.
pub(crate) fn reset() {
    CLOSE_ASKED.store(false, Ordering::Relaxed);
    CHANGING.store(false, Ordering::Relaxed);
    assert!(!changing(), "a new window is in neither state");
    assert!(!take_close_asked(), "and nobody has asked it to close");
}

/// Whether closing or quitting was asked for since the last call.
pub(crate) fn take_close_asked() -> bool {
    CLOSE_ASKED.swap(false, Ordering::Relaxed)
}

/// Whether the window is on its way into or out of full screen.
pub(crate) fn changing() -> bool {
    CHANGING.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::{Id, Sel, class, objc_msgSend, sel, send};

    /// AppKit's questions, put to the delegate by message as AppKit puts them: closing and
    /// quitting are refused and noted once, and full screen's beginning and end are followed.
    #[test]
    fn closing_and_quitting_are_refused_and_noted() {
        let delegate = super::delegate();
        assert!(!delegate.is_null(), "made");
        assert_eq!(super::delegate(), delegate, "once");
        super::reset();
        let nothing: Id = std::ptr::null_mut();
        assert_eq!(send!(delegate, b"windowShouldClose:\0", nothing => Id; i8), 0, "stays open");
        assert!(super::take_close_asked(), "noted");
        assert!(!super::take_close_asked(), "once");
        assert_eq!(send!(delegate, b"applicationShouldTerminate:\0", nothing => Id; u64), 0);
        assert!(super::take_close_asked(), "noted");
        for (begins, ends) in [
            (&b"windowWillEnterFullScreen:\0"[..], &b"windowDidEnterFullScreen:\0"[..]),
            (b"windowWillExitFullScreen:\0", b"windowDidExitFullScreen:\0"),
            (b"windowWillEnterFullScreen:\0", b"windowDidFailToEnterFullScreen:\0"),
        ] {
            for (name, changing) in [(begins, true), (ends, false)] {
                let knows = send!(delegate, b"respondsToSelector:\0", sel(name) => Sel; i8);
                assert!(knows != 0, "answers");
                let object = class(b"NSObject\0");
                send!(delegate, b"performSelector:withObject:\0",
                    sel(name) => Sel, object => Id; Id);
                assert_eq!(super::changing(), changing);
            }
        }
    }
}
