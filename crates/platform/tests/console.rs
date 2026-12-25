//! A program started by a double click, on Windows: alone on the console Windows made for it, it
//! lets the console go, what it prints goes to its log, and it can still start other programs
//! (the menus start a game as a new run of the program, which is given this one's handles).
//!
//! The test runs itself again on a console of its own that has no window (`CREATE_NO_WINDOW`),
//! so nothing shows on anybody's screen.
#![cfg(windows)]

use std::io::Write;
use std::os::windows::io::IntoRawHandle;
use std::os::windows::process::CommandExt;
use std::process::Command;

const LOG: &str = "EE_CONSOLE_TEST_LOG";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetStdHandle(which: u32, handle: *mut std::ffi::c_void) -> i32;
}

/// Points the output and the errors at the process's own console, as a double click leaves them:
/// a test's are a pipe, which this process was given.
fn print_to_the_console() {
    for which in [u32::MAX - 10, u32::MAX - 11] {
        let console = std::fs::OpenOptions::new().read(true).write(true).open("CONOUT$");
        let handle = console.expect("a console, though without a window").into_raw_handle();
        // SAFETY: the handle is the console's, left open for the life of the process.
        assert!(unsafe { SetStdHandle(which, handle.cast()) } != 0, "its output");
    }
}

#[test]
fn a_console_of_its_own_is_let_go() {
    if let Some(log) = std::env::var_os(LOG) {
        // The second run, alone on its console.
        print_to_the_console();
        assert!(platform::own_console(), "its own");
        assert!(platform::print_to(std::path::Path::new(&log)), "alone, and let go");
        assert!(!platform::print_to(std::path::Path::new(&log)), "there is none left");
        writeln!(std::io::stdout(), "said to the output").expect("printing never fails");
        writeln!(std::io::stderr(), "said to the errors").expect("printing never fails");
        let started = Command::new("cmd").args(["/c", "echo said by another"]).status();
        assert!(started.expect("other programs still start").success());
        return;
    }
    let log = std::env::temp_dir().join(format!("ee console {}.txt", std::process::id()));
    let _ = std::fs::remove_file(&log);
    let ran = Command::new(std::env::current_exe().expect("this test"))
        .args(["--exact", "a_console_of_its_own_is_let_go", "--nocapture"])
        .env(LOG, &log)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .expect("it runs again");
    let said = std::fs::read_to_string(&log).expect("a log");
    let _ = std::fs::remove_file(&log);
    assert!(ran.success(), "{ran:?}: {said}");
    assert!(said.contains("said to the output"), "{said}");
    assert!(said.contains("said to the errors"), "{said}");
    assert!(said.contains("said by another"), "a program it started: {said}");
}
