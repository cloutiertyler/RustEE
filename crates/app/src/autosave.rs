//! The automatic save (`notes/neoee_host.md` 12): every `AutoSave In Milliseconds` of play
//! the
//! communications server saves the game for everyone as `AutoSave` and the date, and each peer
//! that saves an automatic save then trims the folder to the newest `Number Of AutoSaves`.
//!
//! - **When.** At the end of each physics tick (`EEPhysics::Update` 00546c63's tail), only on the
//!   server (`DAT_0091984c` slot 4: the host of a game over the network, or the single player),
//!   with a non-zero interval (`DAT_0091943c`), the tick's milliseconds (`+0x54`) are added to
//!   `+0xcc`; once past the interval, and unless a replay plays (`DAT_00918ea0`) or the scenario
//!   manager's `+0x237` is set, the counter is cleared and the save is asked for
//!   (`FUN_00547676`: message 0x50a when `+0x34` is set, which `EEPhysics::HandleMessage`
//!   00546b26 answers with `AutoSaveGame_00545b79`). The counter keeps growing while the replay
//!   or the flag holds it back.
//! - **The save.** `AutoSaveGame_00545b79`, with `Number Of AutoSaves` (`DAT_00919438`) not 0:
//!   the name `AutoSave yyyy.mm.dd - HHh.MMm.SSs` and the extension, by the local clock, kept as
//!   the options' `Last Auto Save` (saved to the registry), sent to everyone in an
//!   `EEMLoadOrSaveGame` with `+0x1e` set and waited for (`SendToAllAndWait`, 15,000 and 12).
//! - **The trim.** `SaveGameFromMessage_004b890f`, after a request with `+0x1e` is saved:
//!   `TrimAutoSaves` (0054062b) on `AutoSave*.ees` in `data\Saved Games\`, keeping
//!   `Number Of AutoSaves` (see [`trim`]).
//!
//! The port's tick is `1000 / rate` milliseconds of real time **[likely: `+0x54` is not read
//! elsewhere]**; `+0x34` and `+0x237` are not modelled (taken as set and clear) **[gap]**. The
//! clock is the quick save's (`quick_save::now`).

use std::path::{Path, PathBuf};

/// The options that pace and bound the automatic saves (`registry_options`).
pub const INTERVAL_OPTION: &str = "AutoSave In Milliseconds";
pub const COUNT_OPTION: &str = "Number Of AutoSaves";
/// The name's prefix (`s_AutoSave_008a4de4`), and the pattern the trim lists: the prefix, `*`
/// (`DAT_008a4df0`) and the extension.
pub const PREFIX: &str = "AutoSave";
/// The most files the trim looks at.
const FILES_MAX: usize = 4096;

const _: () = assert!(FILES_MAX > 0);

/// The server's counter (`EEPhysics+0xcc`, zero as the game starts) and the tick it last saw,
/// none before the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timer {
    pub elapsed_ms: u32,
    pub tick: Option<u32>,
    /// The options' interval and count as last read, and the tick they were read at.
    pub read: Option<(u32, (u32, u32))>,
}

/// The ticks the options are kept before the file is read again: a second at the usual rate, so
/// that a change made in the options screen is taken up soon, and no tick waits for the disk.
const OPTIONS_TICKS: u32 = 20;

impl Timer {
    /// The interval and count at `tick`: those last read, or, once they are
    /// [`OPTIONS_TICKS`] old or a load went back before them, what `text` gives now.
    pub fn options(&mut self, tick: u32, text: impl FnOnce() -> String) -> (u32, u32) {
        let kept = self
            .read
            .filter(|(at, _)| tick.checked_sub(*at).is_some_and(|age| age < OPTIONS_TICKS));
        let (at, read) = kept.unwrap_or_else(|| (tick, options(&text())));
        self.read = Some((at, read));
        assert!(at <= tick, "read before now");
        assert!(tick - at < OPTIONS_TICKS, "not old");
        read
    }

    /// The ticks run since the last call, up to `tick`, each `tick_ms` long: whether the save is
    /// due. `interval_ms` 0 turns it off; `held` (a replay playing) keeps it from firing, not
    /// from counting. The first tick seen (a game started or loaded at that tick) and a tick
    /// before the last (a load) start the count from it.
    pub fn due(&mut self, tick: u32, tick_ms: u32, interval_ms: u32, held: bool) -> bool {
        let ran = self.tick.map_or(0, |last| tick.saturating_sub(last));
        self.tick = Some(tick);
        if interval_ms == 0 {
            return false;
        }
        self.elapsed_ms = self.elapsed_ms.saturating_add(ran.saturating_mul(tick_ms));
        let due = interval_ms < self.elapsed_ms && !held;
        if due {
            self.elapsed_ms = 0;
        }
        assert_eq!(self.tick, Some(tick), "caught up");
        assert!(!due || self.elapsed_ms == 0, "cleared when it fires");
        due
    }
}

/// The automatic save's name at `seconds` since 1970.
pub fn name(seconds: u64) -> String {
    let named = crate::quick_save::stamped(PREFIX, seconds);
    assert!(named.starts_with(PREFIX), "the prefix first");
    assert!(named.len() == PREFIX.len() + 25, "the date's fixed width");
    named
}

/// Whether `file` is one the trim lists: `AutoSave*` with the original's extension (or the
/// port's own, which a random map's takes **[port]**), the prefix
/// matched without regard to case as Windows matches a pattern.
fn listed(file: &Path) -> bool {
    let named = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let lower = named.to_ascii_lowercase();
    let prefix = PREFIX.to_ascii_lowercase();
    let kinds = [crate::saves::ORIGINAL_EXTENSION, crate::saves::EXTENSION];
    lower.starts_with(&prefix) && kinds.iter().any(|k| lower.ends_with(&format!(".{k}")))
}

/// Which of `files` (each with its last write time, in the folder's order) `TrimAutoSaves`
/// deletes to keep `keep`: each file in turn is put before the first kept one it was written
/// before (`FSFileSpec::operator<` compares the last write times, `CompareFileTime < 0`), and
/// whenever more than `keep` are kept the first, the oldest, is deleted. The result keeps the
/// `keep` newest; ties keep the order they came in.
pub fn trimmed<T: Clone>(files: &[(T, u64)], keep: u32) -> Vec<T> {
    let mut kept: Vec<(T, u64)> = Vec::new();
    let mut deleted = Vec::new();
    for (file, written) in files.iter().take(FILES_MAX) {
        let at = kept.iter().position(|(_, k)| *written < *k).unwrap_or(kept.len());
        kept.insert(at, (file.clone(), *written));
        if kept.len() > keep as usize {
            deleted.push(kept.remove(0).0);
        }
    }
    assert!(kept.len() <= keep as usize, "at most the count kept");
    assert!(kept.windows(2).all(|w| w[0].1 <= w[1].1), "oldest first");
    deleted
}

/// `TrimAutoSaves` (0054062b) on `folder`: the automatic saves beyond the newest `keep`
/// deleted. Returns the files deleted.
pub fn trim(folder: &Path, keep: u32) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let files: Vec<(PathBuf, u64)> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file() && listed(p))
        .take(FILES_MAX)
        .map(|p| {
            let written = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            let since = written.and_then(|w| w.duration_since(std::time::UNIX_EPOCH).ok());
            (p, since.map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)))
        })
        .collect();
    let deleted = trimmed(&files, keep);
    for file in &deleted {
        if let Err(error) = std::fs::remove_file(file) {
            eprintln!("{}: {error}", file.display());
        }
    }
    assert!(deleted.len() <= files.len(), "only listed files");
    assert!(deleted.iter().all(|f| f.starts_with(folder)), "in the folder");
    deleted
}

/// The interval and the count the options file's text gives, or the defaults (600,000 ms, 10).
pub fn options(text: &str) -> (u32, u32) {
    let registry = crate::registry_options::Registry::from_text(text);
    let interval = registry.dword(INTERVAL_OPTION).unwrap_or(600_000);
    let count = registry.dword(COUNT_OPTION).unwrap_or(10);
    assert!(INTERVAL_OPTION != COUNT_OPTION, "two options");
    assert!(text.len() < usize::MAX, "a text");
    (interval, count)
}

#[cfg(test)]
mod tests {
    use super::{Timer, name, options, trim, trimmed};

    /// The options are read again only once they are a second old, or after a load that went
    /// back before they were read.
    #[test]
    fn the_options_are_read_once_a_second() {
        let mut timer = Timer::default();
        let mut reads = 0u32;
        for tick in (100..160).chain([50, 51]) {
            let read = timer.options(tick, || {
                reads += 1;
                format!("reg.{}=5", super::COUNT_OPTION)
            });
            assert_eq!(read.0, 600_000, "the default interval");
        }
        assert_eq!(reads, 4, "at 100, 120, 140 and 50");
    }

    /// The counter fires only past the interval, counts while held without firing, fires as
    /// soon as the hold ends, and an interval of 0 never fires.
    #[test]
    fn the_timer_fires_past_its_interval() {
        let mut timer = Timer::default();
        assert!(!timer.due(500, 50, 1000, false), "the first tick seen starts the count");
        assert_eq!(timer.elapsed_ms, 0);
        timer.tick = Some(0);
        assert!(!timer.due(20, 50, 1000, false), "1000 is not past 1000");
        assert!(timer.due(21, 50, 1000, false), "1050 is");
        assert_eq!(timer.elapsed_ms, 0);
        assert!(!timer.due(60, 50, 1000, true), "held by a replay");
        assert_eq!(timer.elapsed_ms, 1950, "still counting");
        assert!(timer.due(60, 50, 1000, false), "fires when the hold ends");
        assert!(!Timer::default().due(10_000, 50, 0, false), "off");
    }

    /// The name is the quick save's stamp with the automatic save's prefix.
    #[test]
    fn the_name_carries_the_date() {
        assert_eq!(name(1_709_212_025), "AutoSave 2024.02.29 - 13h.07m.05s");
        assert_eq!(options("reg.Number Of AutoSaves=3\n"), (600_000, 3));
    }

    /// The trim keeps the newest by write time whatever order the folder lists them in, deletes
    /// the oldest, keeps none with a count of 0, and leaves other files alone.
    #[test]
    fn the_trim_keeps_the_newest() {
        // After a save that failed too, when no new file joined them (004b890f).
        assert_eq!(trimmed(&[("a", 1), ("b", 2)], 2), Vec::<&str>::new());
        let files = [("c", 30), ("a", 10), ("d", 40), ("b", 20), ("e", 50)];
        assert_eq!(trimmed(&files, 3), ["a", "b"]);
        assert_eq!(trimmed(&files, 5), Vec::<&str>::new());
        assert_eq!(trimmed(&files, 0), ["c", "a", "d", "b", "e"]);
        let folder = std::env::temp_dir().join(format!("ee-autosave-{}-trim", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for file in ["AutoSave 1.ees", "AutoSave 2.ees", "Other.ees", "autosave 3.ees"] {
            std::fs::write(folder.join(file), b"x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let deleted = trim(&folder, 2);
        assert_eq!(deleted, [folder.join("AutoSave 1.ees")], "the oldest automatic save");
        assert!(folder.join("Other.ees").exists(), "not an automatic save");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
