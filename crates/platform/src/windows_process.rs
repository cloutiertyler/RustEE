//! What the process asks of Windows besides its window: standing on its own when Explorer
//! starts it (no console behind the game, its words in a file), a message box, and running at
//! full speed and awake while the game's window is open.
//!
//! The program is a console program, so that the tools and a terminal read what it prints.
//! Started by a double click, Windows makes a console for it alone: that console is let go, and
//! what it would have shown goes to a log file instead, where a person can find it afterwards.

use crate::windows::{Handle, Rectangle, wide};
use std::os::windows::io::IntoRawHandle;
use std::path::Path;

/// `PROCESS_POWER_THROTTLING_STATE`.
#[repr(C)]
struct PowerThrottling {
    version: u32,
    control: u32,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
    fn FreeConsole() -> i32;
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
    fn GetConsoleMode(handle: Handle, mode: *mut u32) -> i32;
    fn SetThreadExecutionState(flags: u32) -> u32;
    fn GetCurrentProcess() -> Handle;
    fn SetProcessInformation(
        process: Handle,
        class: u32,
        information: *const PowerThrottling,
        size: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: Handle, text: *const u16, caption: *const u16, kind: u32) -> i32;
    fn ClipCursor(rectangle: *const Rectangle) -> i32;
    fn DisableProcessWindowsGhosting();
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(milliseconds: u32) -> u32;
    fn timeEndPeriod(milliseconds: u32) -> u32;
}

/// `STD_INPUT_HANDLE`, `STD_OUTPUT_HANDLE` and `STD_ERROR_HANDLE`: -10, -11 and -12.
const INPUT: u32 = u32::MAX - 9;
const STANDARD: [u32; 3] = [INPUT, u32::MAX - 10, u32::MAX - 11];
/// `MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST`: seen over the game's own window.
const MESSAGE_KIND: u32 = 0x0005_0010;
/// The longest message shown, in characters: a box taller than the screen has no button.
const MESSAGE_CHARACTERS_MAX: usize = 2000;
/// `ES_CONTINUOUS`, and with `ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED`.
const AWAKE_NO_MORE: u32 = 0x8000_0000;
const AWAKE: u32 = AWAKE_NO_MORE | 0x3;
/// `ProcessPowerThrottling`, its version, and the controls for the execution speed and for
/// ignoring the timer's resolution.
const POWER_THROTTLING: u32 = 4;
const POWER_THROTTLING_VERSION: u32 = 1;
const EXECUTION_SPEED: u32 = 0x1;
const IGNORE_TIMER_RESOLUTION: u32 = 0x4;
const POWER_THROTTLING_BYTES: u32 = 12;
const _: () = assert!(size_of::<PowerThrottling>() == POWER_THROTTLING_BYTES as usize);
/// The timer's period while the game runs: waits are otherwise as coarse as 15.6 ms.
const TIMER_MILLISECONDS: u32 = 1;
/// Whether this process is alone on its console, one that Windows made for it (a double click):
/// false in a terminal, over ssh, and with no console at all.
pub(crate) fn own_console() -> bool {
    let mut processes = [0u32; 2];
    // SAFETY: `processes` has room for the two identifiers the call is told of.
    let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 2) };
    assert!(count != 1 || processes[0] == std::process::id(), "alone, this process");
    assert!(count != 1 || processes[1] == 0, "and no other");
    count == 1
}

/// When this process is alone on its console, lets the console go and sends what would have
/// been printed there to the end of the file at `log`. Whether it did: changing nothing when
/// the file does not open or the console is not its own.
pub(crate) fn print_to(log: &Path) -> bool {
    assert!(!log.as_os_str().is_empty(), "a log's path");
    if !own_console() {
        return false;
    }
    let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(log) else {
        return false;
    };
    // Only what would have gone to the console: a parent's pipe or file stays as it is.
    let shown = STANDARD.map(|which| {
        let mut mode = 0u32;
        // SAFETY: the handle is this process's own or none, and `mode` is writable.
        unsafe { GetConsoleMode(GetStdHandle(which), &raw mut mode) != 0 }
    });
    // SAFETY: letting the console go takes nothing.
    if unsafe { FreeConsole() } == 0 {
        return false;
    }
    for (which, _) in STANDARD.into_iter().zip(shown).filter(|(_, shown)| *shown) {
        // A handle of the console that went would fail the next program started from here,
        // which is given this one's: the input becomes none.
        let written = (which != INPUT).then(|| file.try_clone().ok()).flatten();
        let handle = written.map_or(std::ptr::null_mut(), IntoRawHandle::into_raw_handle);
        // SAFETY: the handle is a file this process holds open until it ends, or none, which
        // the standard library takes for a stream that goes nowhere.
        unsafe { SetStdHandle(which, handle) };
    }
    assert!(!own_console(), "it is gone");
    true
}

/// `text` as a message box shows it: its first [`MESSAGE_CHARACTERS_MAX`] characters.
fn shown_text(text: &str) -> String {
    let shown: String = text.chars().take(MESSAGE_CHARACTERS_MAX).collect();
    assert!(text.starts_with(&shown), "the text's beginning");
    assert!(shown.chars().count() <= MESSAGE_CHARACTERS_MAX, "a box that fits a screen");
    shown
}

/// Shows `text` in a box titled `title` and waits for its button, the cursor freed first (a
/// game that failed may still hold it). Whether it was shown.
pub(crate) fn tell(title: &str, text: &str) -> bool {
    assert!(!title.is_empty(), "a title");
    assert!(!text.is_empty(), "something to say");
    let (title, text) = (wide(title), wide(&shown_text(text)));
    // SAFETY: a null rectangle frees the cursor; the box has no owner, and its NUL-terminated
    // strings outlive the call.
    unsafe {
        ClipCursor(std::ptr::null());
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MESSAGE_KIND) != 0
    }
}

/// The process at full speed while the game's window is open, and the machine awake while a
/// game or its room runs in it: a LAN
/// game waits for its slowest machine, also when that machine's player looks at another window.
#[derive(Debug)]
pub(crate) struct Running {
    timer: bool,
    awake: bool,
}

impl Running {
    /// Asks for a 1 ms timer, for no slowing down in the background (Windows 11 slows a process
    /// whose window is hidden, and its timer with it), and for no "Not responding" window while a long load answers no message.
    pub(crate) fn start() -> Running {
        // SAFETY: each call takes plain values.
        let timer = unsafe {
            DisableProcessWindowsGhosting();
            timeBeginPeriod(TIMER_MILLISECONDS) == 0
        };
        // Before Windows 11 the timer's control is unknown and refuses the whole call.
        let full = full_speed(EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION);
        let _ = full || full_speed(EXECUTION_SPEED);
        const { assert!(IGNORE_TIMER_RESOLUTION & EXECUTION_SPEED == 0, "two controls") };
        let running = Running { timer, awake: false };
        assert!(!running.awake, "until a game runs");
        running
    }

    /// Keeps the screen and the machine from going to sleep, or lets them again: a request of
    /// this thread's that ends with it, and no setting.
    pub(crate) fn set_awake(&mut self, awake: bool) {
        if awake != self.awake {
            // SAFETY: plain values.
            let before =
                unsafe { SetThreadExecutionState(if awake { AWAKE } else { AWAKE_NO_MORE }) };
            assert!(before != 0, "Windows knows these requests");
            self.awake = awake;
        }
        assert_eq!(self.awake, awake, "as asked");
    }
}

/// Takes the power `controls` out of Windows' hands and turns them off. Whether it agreed.
fn full_speed(controls: u32) -> bool {
    assert!(controls & EXECUTION_SPEED != 0, "the speed at least");
    let asked = PowerThrottling { version: POWER_THROTTLING_VERSION, control: controls, state: 0 };
    assert_eq!(asked.state, 0, "every control off");
    // SAFETY: this process's own handle, and a live structure with its size.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            POWER_THROTTLING,
            &raw const asked,
            POWER_THROTTLING_BYTES,
        ) != 0
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: plain values; the timer's period is given back once, if it was taken.
        unsafe {
            SetThreadExecutionState(AWAKE_NO_MORE);
            if self.timer {
                timeEndPeriod(TIMER_MILLISECONDS);
            }
        }
        (self.timer, self.awake) = (false, false);
        assert!(!self.awake, "the machine may sleep");
        assert!(!self.timer, "given back");
    }
}

#[cfg(test)]
mod tests {
    /// Windows takes every request made while the window is open, and gives them back; a long
    /// message is cut.
    #[test]
    fn the_process_runs_at_full_speed() {
        assert!(super::full_speed(super::EXECUTION_SPEED), "Windows 10 and 11 know this one");
        let mut running = super::Running::start();
        assert!(running.timer, "a 1 ms timer");
        for awake in [true, true, false, true] {
            running.set_awake(awake);
        }
        drop(running);
        assert_eq!(super::shown_text(&"\u{e9}".repeat(5000)).chars().count(), 2000);
        assert_eq!(super::shown_text("short"), "short");
    }

    /// The program starts on a PC without the Visual C++ runtime: this test, built as the
    /// program is, names none of its libraries (an import table holds their names as they are).
    /// The names looked for are put together here, so as not to be found in the test itself.
    #[test]
    fn no_visual_runtime_is_needed() {
        let program = std::env::current_exe().and_then(std::fs::read).expect("this test");
        let named = |name: &str| {
            let name = name.to_ascii_lowercase();
            program.windows(name.len()).any(|w| w.eq_ignore_ascii_case(name.as_bytes()))
        };
        assert!(named(&format!("kernel32.{}", "dll")), "a library it does use is found");
        for runtime in ["vcruntime140", "msvcp140", "api-ms-win-crt-runtime-l1-1-0"] {
            assert!(!named(&format!("{runtime}.{}", "dll")), "needs {runtime}");
        }
    }
}
