//! Words for the person when there is no window yet and no terminal: a box the system shows
//! (`CFUserNotification`), and a file for what the program prints. A program started from the
//! Finder has its output thrown away.

use std::ffi::c_void;
use std::path::Path;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    #[allow(clippy::too_many_arguments, reason = "Core Foundation's own signature")]
    fn CFUserNotificationDisplayAlert(
        timeout: f64,
        flags: u64,
        icon: *const c_void,
        sound: *const c_void,
        localization: *const c_void,
        header: *const c_void,
        message: *const c_void,
        default_button: *const c_void,
        alternate_button: *const c_void,
        other_button: *const c_void,
        response: *mut u64,
    ) -> i32;
}

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
}

/// `kCFUserNotificationStopAlertLevel`.
const STOP: u64 = 0;

/// Shows `text` under `title` in a box and waits for its button. False when it cannot be shown.
pub(crate) fn tell(title: &str, text: &str) -> bool {
    assert!(!title.is_empty() && !text.is_empty(), "something to say");
    assert!(title.len() + text.len() <= 1 << 16, "as the caller checked");
    let mut response = 0u64;
    let shown = crate::macos::pooled(|| {
        let header = crate::macos::string(title).cast_const();
        let message = crate::macos::string(text).cast_const();
        let none = std::ptr::null();
        // SAFETY: `NSString` stands for `CFString`; both live in the pool through the call, which
        // blocks until the box is answered. Every null stands for a default.
        unsafe {
            CFUserNotificationDisplayAlert(
                0.0,
                STOP,
                none,
                none,
                none,
                header,
                message,
                none,
                none,
                none,
                &mut response,
            )
        }
    });
    shown == 0
}

/// Sends what the program and the programs it starts print (standard output and error) to the
/// end of the file at `path`. False, changing nothing, when the file does not open.
pub(crate) fn print_to(path: &Path) -> bool {
    use std::os::fd::AsRawFd;
    assert!(!path.as_os_str().is_empty(), "as the caller checked");
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(path) else {
        return false;
    };
    let from = file.as_raw_fd();
    assert!(from > 2, "not one of the standard three");
    // SAFETY: `from` is an open descriptor; 1 and 2 become copies of it, which stay open when
    // `file` closes its own.
    let (output, error) = unsafe { (dup2(from, 1), dup2(from, 2)) };
    output == 1 && error == 2
}
