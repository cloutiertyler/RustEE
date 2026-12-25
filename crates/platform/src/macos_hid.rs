//! The mouse's own counts on macOS, through the HID manager: each pointing device's relative X
//! and Y as the hardware reports them, before the system's pointer acceleration, which is what
//! DirectInput's exclusive mouse gives the original (`ISMouse::RefreshXY` 1004c7ed;
//! `notes/platform.md` 6.1). The system's own mouse events (`kCGMouseEventDeltaX`) have the
//! acceleration applied, so a confined pointer driven by them moves faster the faster the hand
//! does; the original's does not.
//!
//! The manager is scheduled on the thread's run loop, so its callbacks run inside
//! [`Hid::take`]'s own run-loop pass and nowhere else; the counts they leave are summed
//! (`raw_counts::Tally`) and handed over once a poll. Opening it can be refused (reading input
//! devices asks the person's permission on recent systems): then [`Hid::open`] gives nothing and
//! the window keeps the system's deltas (`raw_counts::Source`).

use crate::raw_counts::{Tally, axis_of};
use std::ffi::c_void;
use std::sync::Mutex;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDManagerCreate(allocator: *const c_void, options: u32) -> *mut c_void;
    fn IOHIDManagerSetDeviceMatching(manager: *mut c_void, matching: *const c_void);
    fn IOHIDManagerRegisterInputValueCallback(
        manager: *mut c_void,
        callback: extern "C" fn(*mut c_void, i32, *mut c_void, *mut c_void),
        context: *mut c_void,
    );
    fn IOHIDManagerScheduleWithRunLoop(
        manager: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
    );
    fn IOHIDManagerUnscheduleFromRunLoop(
        manager: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
    );
    fn IOHIDManagerOpen(manager: *mut c_void, options: u32) -> i32;
    fn IOHIDManagerClose(manager: *mut c_void, options: u32) -> i32;
    fn IOHIDValueGetElement(value: *mut c_void) -> *mut c_void;
    fn IOHIDValueGetIntegerValue(value: *mut c_void) -> isize;
    fn IOHIDElementGetUsagePage(element: *mut c_void) -> u32;
    fn IOHIDElementGetUsage(element: *mut c_void) -> u32;
    fn IOHIDElementIsRelative(element: *mut c_void) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    fn CFRunLoopGetCurrent() -> *const c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, after_source: u8) -> i32;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFNumberCreate(allocator: *const c_void, kind: isize, value: *const c_void)
    -> *const c_void;
    fn CFRelease(object: *const c_void);
}

/// `kCFNumberSInt32Type`.
const NUMBER_SINT32: isize = 3;
/// The generic desktop page and its mouse usage, which the manager's devices are matched by.
const USAGE_PAGE_DESKTOP: i32 = 1;
const USAGE_MOUSE: i32 = 2;
const _: () = assert!(USAGE_PAGE_DESKTOP as u32 == crate::raw_counts::PAGE_GENERIC_DESKTOP);

/// The counts the manager's callback leaves, shared with it through its context pointer.
type Shared = Mutex<Tally>;

/// An open HID manager reading the mice.
#[derive(Debug)]
pub(crate) struct Hid {
    manager: *mut c_void,
    shared: *const Shared,
}

/// The manager's input-value callback: relative X and Y values go to the tally.
extern "C" fn on_value(
    context: *mut c_void,
    _result: i32,
    _sender: *mut c_void,
    value: *mut c_void,
) {
    if context.is_null() || value.is_null() {
        return;
    }
    // SAFETY: `value` is the callback's own live `IOHIDValueRef`, valid for the call.
    let element = unsafe { IOHIDValueGetElement(value) };
    if element.is_null() {
        return;
    }
    // SAFETY: `element` belongs to `value`, alive for the call.
    let (page, usage, relative) = unsafe {
        (
            IOHIDElementGetUsagePage(element),
            IOHIDElementGetUsage(element),
            IOHIDElementIsRelative(element) != 0,
        )
    };
    let Some(axis) = axis_of(page, usage, relative) else { return };
    assert_eq!(page, crate::raw_counts::PAGE_GENERIC_DESKTOP, "only the generic desktop counts");
    assert!(relative, "only relative values count");
    // SAFETY: as above, for the value.
    let count = i64::try_from(unsafe { IOHIDValueGetIntegerValue(value) }).unwrap_or(0);
    assert!(matches!(axis, crate::raw_counts::Axis::X | crate::raw_counts::Axis::Y), "an axis");
    // SAFETY: `context` is the `Shared` that `Hid::open` leaked and `Drop` frees only after
    // unscheduling the manager, so no callback runs once it is gone; the callback runs on the
    // polling thread, inside `take`, and only reads through a shared reference.
    let shared = unsafe { &*context.cast::<Shared>() };
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add(axis, count);
}

impl Hid {
    /// Opens a manager on the mice, or none when the system refuses it.
    pub(crate) fn open() -> Option<Hid> {
        let matching = mouse_matching();
        if matching.is_null() {
            return None;
        }
        // SAFETY: a null allocator is the default one; no options.
        let manager = unsafe { IOHIDManagerCreate(std::ptr::null(), 0) };
        if manager.is_null() {
            // SAFETY: `matching` was created above and is released once.
            unsafe { CFRelease(matching) };
            return None;
        }
        let shared: *const Shared = Box::into_raw(Box::new(Mutex::new(Tally::default())));
        // SAFETY: `manager` and `matching` are live; the manager keeps its own reference to the
        // matching dictionary, so ours is released after. `on_value` has the callback's
        // signature, and `shared` stays alive until `Drop` (after the manager is closed).
        let opened = unsafe {
            IOHIDManagerSetDeviceMatching(manager, matching);
            CFRelease(matching);
            IOHIDManagerRegisterInputValueCallback(manager, on_value, shared.cast_mut().cast());
            IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
            IOHIDManagerOpen(manager, 0)
        };
        if opened != 0 {
            // SAFETY: undoing the scheduling above on the same run loop and mode, then freeing
            // what `Box::into_raw` made, once; the manager is released.
            unsafe {
                IOHIDManagerUnscheduleFromRunLoop(
                    manager,
                    CFRunLoopGetCurrent(),
                    kCFRunLoopDefaultMode,
                );
                CFRelease(manager);
                drop(Box::from_raw(shared.cast_mut()));
            }
            return None;
        }
        assert!(!shared.is_null(), "a tally");
        assert!(!manager.is_null(), "an open manager");
        Some(Hid { manager, shared })
    }

    /// The counts the mice have reported since the last call: one pass of the run loop runs the
    /// callbacks that are waiting, then the tally is emptied.
    pub(crate) fn take(&mut self) -> (i64, i64) {
        assert!(!self.manager.is_null() && !self.shared.is_null(), "an open manager");
        // SAFETY: the default mode on this thread's run loop, for no time, returning after one
        // source: the manager's callbacks run here and nowhere else.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 1) };
        // SAFETY: `shared` is live until `Drop`, and `&mut self` means no other taker.
        let shared = unsafe { &*self.shared };
        let taken = shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        assert!(taken.0.abs() < 1 << 40 && taken.1.abs() < 1 << 40, "a bounded sum");
        taken
    }
}

impl Drop for Hid {
    fn drop(&mut self) {
        assert!(!self.manager.is_null(), "an open manager");
        assert!(!self.shared.is_null(), "its tally, freed once below");
        // SAFETY: the manager was scheduled on this thread's run loop in `open` (the window
        // is polled and dropped on one thread); it is unscheduled and closed before the tally
        // its callback reads is freed, each once.
        unsafe {
            IOHIDManagerUnscheduleFromRunLoop(
                self.manager,
                CFRunLoopGetCurrent(),
                kCFRunLoopDefaultMode,
            );
            IOHIDManagerClose(self.manager, 0);
            CFRelease(self.manager);
            drop(Box::from_raw(self.shared.cast_mut()));
        }
        self.manager = std::ptr::null_mut();
    }
}

/// The matching dictionary for pointing devices: usage page 1 (generic desktop), usage 2
/// (mouse). Owned by the caller; null when it cannot be made.
fn mouse_matching() -> *const c_void {
    let number = |value: i32| -> *const c_void {
        // SAFETY: `value` lives through the call, which copies it.
        unsafe { CFNumberCreate(std::ptr::null(), NUMBER_SINT32, (&raw const value).cast()) }
    };
    let (page, usage) = (number(USAGE_PAGE_DESKTOP), number(USAGE_MOUSE));
    let values = [page, usage];
    assert!(page.is_null() || page != usage, "two numbers of their own");
    // The keys are autoreleased strings, kept alive by the pool until the dictionary has its own.
    let made = crate::macos::pooled(|| {
        let keys = [
            crate::macos::string("DeviceUsagePage").cast_const(),
            crate::macos::string("DeviceUsage").cast_const(),
        ];
        if page.is_null() || usage.is_null() {
            return std::ptr::null();
        }
        // SAFETY: two keys and two values live through the call, which retains them under the
        // standard type callbacks.
        unsafe {
            CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                2,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast(),
            )
        }
    });
    assert!(made.is_null() || !values.iter().any(|n| n.is_null()), "made of two numbers");
    for number in values.into_iter().filter(|n| !n.is_null()) {
        // SAFETY: each number was created above and is released once; the dictionary has its own.
        unsafe { CFRelease(number) };
    }
    made
}
