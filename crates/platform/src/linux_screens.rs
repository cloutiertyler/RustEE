//! The monitors and the screen scale of an X session: XRandR's monitors (`libXrandr`), so that
//! several screens are told apart, and the desktop's `Xft.dpi` resource, which HiDPI desktops
//! set and which every X toolkit sizes by.

use crate::linux::{function, functions, library};
use crate::{DisplayMode, Error};
use std::ffi::{CStr, c_char, c_void};

type Display = *mut c_void;
type Id = u64;

/// Monitors, and modes of one of them, listed at most.
const MONITORS_MAX: usize = 16;
const MODES_MAX: usize = 1024;
/// `XRRMonitorInfo` and `XRRModeInfo` as laid out on 64 bits.
#[repr(C)]
#[derive(Clone, Copy)]
struct MonitorInfo {
    name: Id,
    primary: i32,
    automatic: i32,
    outputs_count: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    width_millimetres: i32,
    height_millimetres: i32,
    outputs: *const Id,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ModeInfo {
    id: Id,
    width: u32,
    height: u32,
    dot_clock: u64,
    h_sync_start: u32,
    h_sync_end: u32,
    h_total: u32,
    h_skew: u32,
    v_sync_start: u32,
    v_sync_end: u32,
    v_total: u32,
    name: *const c_char,
    name_length: u32,
    flags: u64,
}

/// `XRRScreenResources`.
#[repr(C)]
struct Resources {
    timestamp: u64,
    configured: u64,
    crtc_count: i32,
    crtcs: *const Id,
    output_count: i32,
    outputs: *const Id,
    mode_count: i32,
    modes: *const ModeInfo,
}

const _: () = assert!(size_of::<MonitorInfo>() == 56, "XRRMonitorInfo");
const _: () = assert!(size_of::<ModeInfo>() == 80, "XRRModeInfo");
const _: () = assert!(size_of::<Resources>() == 64, "XRRScreenResources");

functions!(Randr {
    monitors = c"XRRGetMonitors": (Display, Id, i32, *mut i32) -> *mut MonitorInfo;
    free_monitors = c"XRRFreeMonitors": (*mut MonitorInfo) -> ();
    resources = c"XRRGetScreenResourcesCurrent": (Display, Id) -> *mut Resources;
    free_resources = c"XRRFreeScreenResources": (*mut Resources) -> ();
});

/// A monitor's place on the X screen (y down) and whether it is the primary one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Monitor {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) primary: bool,
}

/// The monitors of the screen `root` is on, the primary one first; empty without XRandR (the
/// caller then takes the whole X screen as one).
pub(crate) fn monitors(display: Display, root: Id) -> Vec<Monitor> {
    assert!(!display.is_null() && root != 0, "an open display and its root");
    let Ok(randr) = load() else { return Vec::new() };
    let mut count = 0i32;
    // SAFETY: the display is open and `count` is written; the array is read within the count
    // and freed once.
    let found = unsafe {
        let infos = (randr.monitors)(display, root, 1, &raw mut count);
        if infos.is_null() {
            return Vec::new();
        }
        let count = usize::try_from(count).unwrap_or(0).min(MONITORS_MAX);
        let infos_slice = std::slice::from_raw_parts(infos, count);
        let found: Vec<Monitor> = infos_slice
            .iter()
            .filter(|m| m.width > 0 && m.height > 0)
            .map(|m| Monitor {
                x: m.x,
                y: m.y,
                width: m.width.unsigned_abs(),
                height: m.height.unsigned_abs(),
                primary: m.primary != 0,
            })
            .collect();
        (randr.free_monitors)(infos);
        found
    };
    assert!(found.iter().all(|m| m.width > 0 && m.height > 0), "monitors with room");
    primary_first(found)
}

/// `monitors` with the primary one first, the others as they were.
fn primary_first(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    let count = monitors.len();
    monitors.sort_by_key(|m| !m.primary);
    assert_eq!(monitors.len(), count, "none lost");
    assert!(count <= MONITORS_MAX, "a few monitors");
    monitors
}

/// The modes the server has that fit a monitor of `width × height`, each size and refresh once.
pub(crate) fn modes(display: Display, root: Id, (width, height): (u32, u32)) -> Vec<DisplayMode> {
    assert!(!display.is_null() && root != 0, "an open display and its root");
    let Ok(randr) = load() else { return Vec::new() };
    // SAFETY: the display is open; the resources are read within their count and freed once.
    let mut found: Vec<DisplayMode> = unsafe {
        let resources = (randr.resources)(display, root);
        if resources.is_null() {
            return Vec::new();
        }
        let count = usize::try_from((*resources).mode_count).unwrap_or(0).min(MODES_MAX);
        let modes = (*resources).modes;
        let found = if modes.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(modes, count)
                .iter()
                .filter(|m| m.width > 0 && m.width <= width && m.height > 0 && m.height <= height)
                .map(|m| DisplayMode {
                    width: m.width,
                    height: m.height,
                    refresh_hz: refresh(m.dot_clock, m.h_total, m.v_total),
                    bits: 32,
                })
                .collect()
        };
        (randr.free_resources)(resources);
        found
    };
    found.sort_by_key(|m| (m.width, m.height, m.refresh_hz));
    found.dedup();
    assert!(found.len() <= MODES_MAX, "a bounded list");
    found
}

/// The refresh rate of a mode of `dot_clock` hertz and `h_total × v_total` pixels a frame, to
/// the nearest hertz; 0 when the server says neither.
fn refresh(dot_clock: u64, h_total: u32, v_total: u32) -> u32 {
    let pixels = u64::from(h_total) * u64::from(v_total);
    let rounded = (dot_clock + pixels / 2).checked_div(pixels).unwrap_or(0);
    let found = u32::try_from(rounded).unwrap_or(0);
    assert!(pixels != 0 || found == 0, "nothing from nothing");
    assert!(dot_clock != 0 || found == 0, "no clock, no rate");
    found
}

fn load() -> Result<Randr, Error> {
    Randr::load(library(c"libXrandr.so.2")?)
}

/// The screen scale of an X resource database (`XResourceManagerString`): `Xft.dpi` over 96,
/// from 1 to 4; 1 when it does not say.
pub(crate) fn scale_of(resources: &str) -> f64 {
    assert!(u32::try_from(resources.len()).is_ok(), "a database of settings, not a file system");
    let dpi = resources
        .lines()
        .filter_map(|line| line.strip_prefix("Xft.dpi:"))
        .filter_map(|value| value.trim().parse::<f64>().ok())
        .next_back();
    let scale = dpi.filter(|d| d.is_finite()).map_or(1.0, |d| (d / 96.0).clamp(1.0, 4.0));
    assert!((1.0..=4.0).contains(&scale), "a scale");
    scale
}

/// The scale the desktop of `display` asks for.
pub(crate) fn scale(x11: *mut c_void, display: Display) -> f64 {
    assert!(!x11.is_null() && !display.is_null(), "an open library and display");
    type ResourceString = unsafe extern "C" fn(Display) -> *const c_char;
    // SAFETY: the signature is Xlib's own.
    let found = unsafe { function::<ResourceString>(x11, c"XResourceManagerString") };
    let Ok(string) = found else { return 1.0 };
    // SAFETY: the display is open; the string, if any, is NUL-terminated and Xlib's to keep.
    let resources = unsafe {
        let pointer = string(display);
        if pointer.is_null() {
            return 1.0;
        }
        CStr::from_ptr(pointer)
    };
    let scale = scale_of(&resources.to_string_lossy());
    assert!(scale >= 1.0, "never shrunk");
    scale
}

#[cfg(test)]
mod tests {
    use super::{Monitor, primary_first, refresh, scale_of};

    /// `Xft.dpi` gives the scale (192 is 2, 144 one and a half), the last line winning; nothing
    /// or nonsense is 1, and nothing shrinks or grows past 4.
    #[test]
    fn the_scale_comes_from_the_desktop() {
        assert_eq!(scale_of("Xft.dpi:\t192\n"), 2.0);
        assert_eq!(scale_of("Xcursor.size: 24\nXft.dpi: 144\n"), 1.5);
        assert_eq!(scale_of("Xft.dpi: 96\nXft.dpi: 192\n"), 2.0);
        assert_eq!(scale_of(""), 1.0);
        assert_eq!(scale_of("Xft.dpi: nan\n"), 1.0);
        assert_eq!(scale_of("Xft.dpi: 48\n"), 1.0);
        assert_eq!(scale_of("Xft.dpi: 100000\n"), 4.0);
    }

    /// A 60 Hz mode's clock and totals give 60; the primary monitor is listed first.
    #[test]
    fn modes_and_monitors_are_read_as_the_server_gives_them() {
        assert_eq!(refresh(148_500_000, 2200, 1125), 60);
        assert_eq!(refresh(1, 0, 0), 0);
        let at = |x, primary| Monitor { x, y: 0, width: 800, height: 600, primary };
        let found = primary_first(vec![at(0, false), at(800, true), at(1600, false)]);
        assert_eq!(found, [at(800, true), at(0, false), at(1600, false)]);
    }
}
