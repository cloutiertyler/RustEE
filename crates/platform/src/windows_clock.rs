//! Windows' high-resolution monotonic clock: `QueryPerformanceCounter` counts ticks of
//! `QueryPerformanceFrequency` a second (10 MHz on current Windows), from `kernel32`.

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

/// The timebase as (numerator, denominator) nanoseconds a tick: a billion over the counter's
/// frequency. None when the system refuses it, or its frequency is zero or too large to be a
/// denominator.
pub fn timebase() -> Option<(u32, u32)> {
    let mut frequency = 0i64;
    // SAFETY: `frequency` is a live, writable integer for the call's duration.
    let succeeded = unsafe { QueryPerformanceFrequency(&raw mut frequency) } != 0;
    let frequency = u32::try_from(frequency).ok().filter(|f| succeeded && *f > 0)?;
    assert!(frequency > 0, "checked above");
    assert!(succeeded, "checked above");
    Some((1_000_000_000, frequency))
}

/// The current tick count.
pub fn ticks() -> u64 {
    let mut count = 0i64;
    // SAFETY: `count` is a live, writable integer for the call's duration; the call cannot fail
    // on Windows XP and later.
    unsafe { QueryPerformanceCounter(&raw mut count) };
    assert!(count >= 0, "the counter does not run backwards past zero");
    let now = u64::try_from(count).unwrap_or(0);
    assert!(now > 0, "the machine has been up for a while");
    now
}
