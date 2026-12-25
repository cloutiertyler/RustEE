//! macOS's high-resolution monotonic clock: `mach_absolute_time` counts ticks since boot (not
//! while asleep), and `mach_timebase_info` gives the ticks' length as a ratio of nanoseconds.
//! Both live in libSystem, which every program links.

/// `mach_timebase_info_data_t`: a tick is `numer / denom` nanoseconds.
#[repr(C)]
struct TimebaseInfo {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut TimebaseInfo) -> i32;
}

/// `KERN_SUCCESS`.
const SUCCESS: i32 = 0;

/// The timebase as (numerator, denominator), or none when the kernel refuses it or gives a
/// zero in either part.
pub fn timebase() -> Option<(u32, u32)> {
    let mut info = TimebaseInfo { numer: 0, denom: 0 };
    // SAFETY: `info` is a live, writable `mach_timebase_info_data_t` for the call's duration;
    // the kernel only writes its two fields.
    let result = unsafe { mach_timebase_info(&raw mut info) };
    if result != SUCCESS || info.numer == 0 || info.denom == 0 {
        return None;
    }
    assert!(info.numer > 0, "checked above");
    assert!(info.denom > 0, "checked above");
    Some((info.numer, info.denom))
}

/// The current tick count.
pub fn ticks() -> u64 {
    // SAFETY: `mach_absolute_time` takes nothing and has no preconditions.
    let now = unsafe { mach_absolute_time() };
    assert!(now > 0, "the machine has been up for a while");
    now
}
