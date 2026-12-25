//! F4 in play (`EEUIEMGInGameLoadAndSave::ProcessEvent` 00649d51, vtable 008347e4, its `+0xc`
//! set by the modifier the main game form binds it with, 0064c8b0): bare, a quick save named
//! `QuickSave` with the date and time; with Shift the last quick save loaded, with Control the last
//! automatic save, the names the options keep as `Last Quick Save` and `Last Auto Save` (the
//! options' `+0x438` and `+0x44c`, `DAT_009192e0` and `DAT_009192f4`). Over the network the
//! host saves for everybody, and a client is told that only the host can (0x77c9); a replay playing refuses the loads (0x77c8); a load
//! that fails shows its message box (0x2723).
//!
//! The port writes its own save format in its own folder (`crate::saves`), and names the save by
//! the local clock, as the original does with `GetLocalTime` ([`now`]).

/// What the key's binding asks (`+0xc`: 0, 1 or 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Key {
    Save = 0,
    LoadQuick = 1,
    LoadAuto = 2,
}

/// What F4 does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The game saved under this name, which becomes the last quick save.
    Save(String),
    /// The saved game of this name loaded.
    Load(String),
    /// A line of `Language.dll` on the chat log, nothing else.
    Said(u32),
    /// The load's message box: no game was found to load (`FUN_005408fc` failed).
    NotLoaded,
}

/// Over the network on a client (the communicator is not the server's, `+0x10` its slot 4, but
/// `+0xc` its slot 3).
pub const NOT_OVER_THE_NETWORK: u32 = 0x77c9;
/// A replay plays (the communicator's `+0x2e`).
pub const NOT_IN_A_REPLAY: u32 = 0x77c8;
/// The load failed.
pub const NOT_LOADED: u32 = 0x2723;
/// The options' names for the two saves.
pub const LAST_QUICK_SAVE: &str = "Last Quick Save";
pub const LAST_AUTO_SAVE: &str = "Last Auto Save";
/// The quick save's name before its date (`s_QuickSave_008b68bc`).
const PREFIX: &str = "QuickSave";

const _: () = assert!(NOT_OVER_THE_NETWORK != NOT_IN_A_REPLAY);

/// What `key` does in a game over the network that refuses it or not, a replay playing or not, at `seconds`
/// since 1970 (UTC), with the last quick and automatic saves' names as the options keep them.
pub fn decide(
    key: Key,
    (network, replaying): (bool, bool),
    seconds: u64,
    (quick, auto): (Option<&str>, Option<&str>),
) -> Outcome {
    if network {
        return Outcome::Said(NOT_OVER_THE_NETWORK);
    }
    let remembered = match key {
        Key::Save => return Outcome::Save(name(seconds)),
        _ if replaying => return Outcome::Said(NOT_IN_A_REPLAY),
        Key::LoadQuick => quick,
        Key::LoadAuto => auto,
    };
    let outcome = match remembered.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => Outcome::Load(name.to_owned()),
        None => Outcome::NotLoaded,
    };
    assert!(!replaying || key == Key::Save || outcome == Outcome::Said(NOT_IN_A_REPLAY));
    assert!(!network, "the network refused above");
    outcome
}

/// The quick save's name at `seconds` since 1970: `%s %4d.%02d.%02d - %02dh.%02dm.%02ds`
/// (`s__s__4d__02d__02d____02dh__02dm___008ab7fc`, read from the binary; its last `%s` is the
/// extension, which the port's saves add themselves).
pub fn name(seconds: u64) -> String {
    let made = stamped(PREFIX, seconds);
    assert!(made.starts_with(PREFIX), "the quick save's prefix");
    made
}

/// `prefix` and the date and time at `seconds` since 1970, as the format above writes them (the
/// automatic save's name shares it, `AutoSaveGame_00545b79`).
pub fn stamped(prefix: &str, seconds: u64) -> String {
    let days = seconds / 86_400;
    let within = seconds % 86_400;
    let (year, month, day) = civil(days);
    let (hour, minute, second) = (within / 3600, within / 60 % 60, within % 60);
    let made =
        format!("{prefix} {year:4}.{month:02}.{day:02} - {hour:02}h.{minute:02}m.{second:02}s");
    assert!(hour < 24 && minute < 60 && second < 60, "a time of day");
    assert!((1..=12).contains(&month) && (1..=31).contains(&day), "a date");
    made
}

/// The clock on the person's wall now, in seconds since 1970 as [`stamped`] and [`asctime`] show
/// it (`GetLocalTime`); the UTC one where the system does not give a local time.
pub fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let utc = since.map_or(0, |d| d.as_secs());
    let local = platform::local_seconds().unwrap_or(utc);
    assert!(local.abs_diff(utc) < 86_400, "within a day of UTC");
    local
}

/// The date and time at `seconds` since 1970 as a saved game's header holds it
/// (`FormatDateTime_00540939`: `asctime` of the local time, which [`now`] gives), its newline
/// included.
pub fn asctime(seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (days, within) = (seconds / 86_400, seconds % 86_400);
    let (year, month, day) = civil(days);
    let weekday = DAYS[usize::try_from(days % 7).expect("a day of the week")];
    let named = MONTHS[usize::try_from(month - 1).expect("a month")];
    let (hour, minute, second) = (within / 3600, within / 60 % 60, within % 60);
    let made = format!("{weekday} {named}{day:3} {hour:02}:{minute:02}:{second:02} {year}\n");
    assert!(hour < 24 && minute < 60 && second < 60, "a time of day");
    assert!(made.ends_with('\n') && made.len() >= 25, "asctime's width");
    made
}

/// The year, month and day `days` after 1970-01-01 in the proleptic Gregorian calendar (the
/// days-from-civil algorithm run backwards, in eras of 400 years).
fn civil(days: u64) -> (u64, u64, u64) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    assert!((1..=31).contains(&day), "a day of the month");
    assert!((1..=12).contains(&month), "a month");
    (year, month, day)
}

/// The save named under `option` in the options file's text, when it names one.
pub fn remembered(options: &str, option: &str) -> Option<String> {
    let registry = crate::registry_options::Registry::from_text(options);
    let found = registry.text(option).map(str::to_owned);
    assert!(option == LAST_QUICK_SAVE || option == LAST_AUTO_SAVE, "one of the two saves");
    found
}

/// The options file's text with `option` naming `saved`: its line replaced, or added at the end,
/// every other line as it was.
pub fn remembering(options: &str, option: &str, saved: &str) -> String {
    let prefix = format!("{}{option}=", crate::registry_options::LINE_PREFIX);
    let clean: String = saved.chars().filter(|c| !c.is_control()).collect();
    let mut text: String =
        options.lines().filter(|l| !l.starts_with(&prefix)).map(|l| format!("{l}\n")).collect();
    text.push_str(&format!("{prefix}{clean}\n"));
    assert_eq!(remembered(&text, option).as_deref(), Some(clean.as_str()), "read back");
    assert!(text.ends_with('\n'), "whole lines");
    text
}

#[cfg(test)]
mod tests {
    use super::{Key, Outcome, decide, name, remembered, remembering};

    /// The name is the binary's format at the moment given: 1970's first second, a leap day
    /// and the day this was written.
    #[test]
    fn the_quick_save_is_named_by_the_date_and_time() {
        assert_eq!(name(0), "QuickSave 1970.01.01 - 00h.00m.00s");
        // 2024-02-29 13:07:05 UTC.
        assert_eq!(name(1_709_212_025), "QuickSave 2024.02.29 - 13h.07m.05s");
        // 2026-11-28 23:59:59 UTC.
        assert_eq!(name(1_795_910_399), "QuickSave 2026.11.28 - 23h.59m.59s");
    }

    /// Over the network every variant is refused with 0x77c9; a replay refuses the loads with
    /// 0x77c8 but not the save; a load takes the options' name, and none (or a blank one) is the
    /// failed load's message box.
    #[test]
    fn f4_saves_and_loads_as_the_original_decides() {
        let names = (Some("QuickSave a"), Some(" "));
        for key in [Key::Save, Key::LoadQuick, Key::LoadAuto] {
            assert_eq!(decide(key, (true, false), 0, names), Outcome::Said(0x77c9));
        }
        let saved = decide(Key::Save, (false, true), 0, names);
        assert_eq!(saved, Outcome::Save(name(0)), "a replay may be saved");
        assert_eq!(decide(Key::LoadQuick, (false, true), 0, names), Outcome::Said(0x77c8));
        let quick = decide(Key::LoadQuick, (false, false), 0, names);
        assert_eq!(quick, Outcome::Load("QuickSave a".to_owned()));
        assert_eq!(decide(Key::LoadAuto, (false, false), 0, names), Outcome::NotLoaded, "blank");
        let none = decide(Key::LoadQuick, (false, false), 0, (None, None));
        assert_eq!(none, Outcome::NotLoaded);
    }

    /// The last quick save's line is replaced in the options' text, or added, and the other
    /// lines stay.
    #[test]
    fn the_last_quick_save_is_kept_in_the_options() {
        let text = "music=65\nreg.Last Quick Save=old\nreg.Player Name=Ann\n";
        let kept = remembering(text, super::LAST_QUICK_SAVE, "new");
        assert_eq!(kept, "music=65\nreg.Player Name=Ann\nreg.Last Quick Save=new\n");
        assert_eq!(remembered(&kept, super::LAST_QUICK_SAVE).as_deref(), Some("new"));
        assert_eq!(remembered(&kept, super::LAST_AUTO_SAVE), None);
        let added = remembering("", super::LAST_QUICK_SAVE, "first");
        assert_eq!(added, "reg.Last Quick Save=first\n");
    }
}
