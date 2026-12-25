//! The wall clock in the person's own time zone, which the standard library does not give:
//! `localtime_r` from the C library, which every Unix program links, and `GetLocalTime` from
//! `kernel32`.

/// The local date and time now, as the seconds from 1970-01-01 00:00 to it on a calendar without
/// time zones (so that formatting it as UTC shows what the clock on the wall shows); none when
/// the system does not say.
pub fn local_seconds() -> Option<u64> {
    let local = system_seconds()?;
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    // No zone is more than 14 hours from UTC; an answer further off is no local time.
    let near = local.abs_diff(utc) <= ZONE_SECONDS_MAX;
    assert!(local > 0 && utc > 0, "after 1970");
    near.then_some(local)
}

/// A little over the farthest time zone's distance from UTC (14 hours, or 15 with summer time).
const ZONE_SECONDS_MAX: u64 = 16 * 3600;

/// `struct tm` as macOS's and glibc's 64-bit C libraries lay it out.
#[cfg(unix)]
#[repr(C)]
struct Broken {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    weekday: i32,
    day_of_year: i32,
    summer_time: i32,
    seconds_east: i64,
    zone: *const std::ffi::c_char,
}

#[cfg(unix)]
unsafe extern "C" {
    fn localtime_r(time: *const i64, result: *mut Broken) -> *mut Broken;
}

#[cfg(unix)]
fn system_seconds() -> Option<u64> {
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    let utc = i64::try_from(utc.as_secs()).ok()?;
    let mut broken = Broken {
        second: 0,
        minute: 0,
        hour: 0,
        day: 0,
        month: 0,
        year: 0,
        weekday: 0,
        day_of_year: 0,
        summer_time: 0,
        seconds_east: 0,
        zone: std::ptr::null(),
    };
    // SAFETY: `utc` is a live `time_t` (64 bits on both systems) and `broken` a live, writable
    // `struct tm` for the call's duration; the function keeps neither pointer.
    let answered = unsafe { localtime_r(&raw const utc, &raw mut broken) };
    if answered.is_null() {
        return None;
    }
    assert!((0..24).contains(&broken.hour), "an hour of the day");
    assert!((0..60).contains(&broken.minute), "a minute of the hour");
    assert!((0..=60).contains(&broken.second), "a second, or a leap second");
    assert!((1..=31).contains(&broken.day), "a day of the month");
    u64::try_from(utc + broken.seconds_east).ok()
}

/// `SYSTEMTIME`: the year, month, weekday, day, hour, minute, second and milliseconds.
#[cfg(target_os = "windows")]
#[repr(C)]
struct SystemTime([u16; 8]);

/// `FILETIME`: hundreds of nanoseconds since 1601, the low word first.
#[cfg(target_os = "windows")]
#[repr(C)]
struct FileTime {
    low: u32,
    high: u32,
}

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut SystemTime);
    fn SystemTimeToFileTime(time: *const SystemTime, file: *mut FileTime) -> i32;
}

#[cfg(target_os = "windows")]
fn system_seconds() -> Option<u64> {
    /// The seconds from 1601 to 1970.
    const SECONDS_TO_1970: u64 = 11_644_473_600;
    let mut time = SystemTime([0; 8]);
    let mut file = FileTime { low: 0, high: 0 };
    // SAFETY: `time` and `file` are live, writable structures of the system's layouts for each
    // call's duration, and neither call keeps a pointer.
    let converted = unsafe {
        GetLocalTime(&raw mut time);
        SystemTimeToFileTime(&raw const time, &raw mut file)
    };
    if converted == 0 {
        return None;
    }
    assert!((1..=12).contains(&time.0[1]), "a month");
    assert!((1..=31).contains(&time.0[3]), "a day of the month");
    assert!(time.0[4] < 24, "an hour of the day");
    assert!(time.0[5] < 60, "a minute of the hour");
    let since_1601 = (u64::from(file.high) << 32 | u64::from(file.low)) / 10_000_000;
    since_1601.checked_sub(SECONDS_TO_1970)
}

#[cfg(not(any(unix, target_os = "windows")))]
fn system_seconds() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    /// The local time is the UTC one moved by a whole number of quarter hours, as every time
    /// zone in use is.
    #[test]
    fn the_local_time_is_a_zone_away_from_utc() {
        let local = super::local_seconds().expect("a system with time zones");
        let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let away = (utc.as_secs() + 86_400 - local) % 900;
        assert!(away <= 2 || away >= 898, "{away} seconds off a quarter hour");
        assert!(local.abs_diff(utc.as_secs()) <= super::ZONE_SECONDS_MAX);
    }
}
