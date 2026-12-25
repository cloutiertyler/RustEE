//! The in-game chat log (`EEUserInterface::AddChatLogEntry` 00661e91,
//! `EEUIFMainGame::DisplayChatLine` 0064dd8d, `EEUICChatLine` 006410d8..0064120f): the six chat
//! line controls of the main game form ("SRMChat Line 2" to "7", `dbuicontrols` 430..435), each
//! showing one line for its entry's time.
//!
//! An entry has a speaker (the game, or a player whose name shows first, bold, in the player's
//! colour), a text and a duration. A player's chat line lasts `dbworld` row 25's milliseconds
//! (`EEMInGameChat::Execute` 004b78c7, 6500 in the user's data) and reads "(All) " and the
//! words; a game message (`AddChatLogEntry_00661f79`) is white with no speaker and lasts three
//! times as long. A line is placed below the lowest line showing, or in the top slot when none
//! shows; when the bottom slot shows a line, the lines under the lowest empty slot move up into
//! it, or all move up and the top one is lost, and the new line takes the bottom
//! (`DisplayChatLine`). A text wider than its line is cut where it fits (`UIGetStringCutOffIndex`)
//! and the rest, less one leading space, follows as a line of its own with no speaker, for the
//! same time. A line is drawn while more than one millisecond of its time is left
//! (`EEUICChatLine::DrawTextA`).
//!
//! The port keeps the entries and lays the slots out again for each frame
//! ([`Log::slots`]), which gives the same slots as placing each line as it arrives.

/// Chat line controls on the main game form.
pub const SLOTS: usize = 6;
/// The entries kept: older ones drop out once they could no longer show.
const ENTRIES_MAX: usize = 64;
/// `dbworld` row 25's integer in the user's data: a chat line's milliseconds
/// (`DAT_00917bb8 + 0x2cc`); game messages last three times as long.
pub const CHAT_MILLISECONDS: u64 = 6500;
/// The `dbworld` row whose integer is how long a chat line shows.
pub const CHAT_ROW: u32 = 25;
/// What the in-game chat puts before a line sent to everyone (`Language.dll` 0x1c06).
pub const TO_ALL: &str = "(All)";
const _: () = assert!(SLOTS == 6 && ENTRIES_MAX > SLOTS);

/// Who speaks a line: the game (white, no name), the person, or another player by slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    Game,
    /// The network's game line, under "--GAME--" in white (`AddChatLogEntry` 00661e91 from
    /// `OnPlayerDropped`, `crate::dropped`).
    Tagged,
    Person,
    Player(u8),
}

/// One entry of the log, as posted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub speaker: Speaker,
    pub text: String,
    pub at_ms: u64,
    pub duration_ms: u64,
}

/// One slot's line: its speaker (none on a continuation), its words, and when it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub speaker: Option<Speaker>,
    pub text: String,
    pub until_ms: u64,
}

/// The log's entries, oldest first.
#[derive(Clone, Debug, Default)]
pub struct Log {
    entries: Vec<Entry>,
}

impl Log {
    pub fn new() -> Log {
        Log { entries: Vec::new() }
    }

    /// Posts an entry (`AddChatLogEntry`) at `at_ms`, dropping from the front the entries that
    /// were gone before the next one came, which can no longer change the slots.
    pub fn post(&mut self, speaker: Speaker, text: &str, at_ms: u64, duration_ms: u64) {
        assert!(duration_ms > 0, "a line shows for a while");
        assert!(self.entries.last().is_none_or(|e| e.at_ms <= at_ms), "in time order");
        self.entries.push(Entry { speaker, text: text.to_owned(), at_ms, duration_ms });
        while self.entries.len() > 1 {
            let (first, next) = (&self.entries[0], &self.entries[1]);
            let stale = first.at_ms + first.duration_ms <= next.at_ms;
            if !stale && self.entries.len() <= ENTRIES_MAX {
                break;
            }
            self.entries.remove(0);
        }
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded log");
        assert!(!self.entries.is_empty(), "the entry kept");
    }

    /// The lines kept.
    #[cfg(test)]
    pub fn posted(&self) -> usize {
        self.entries.len()
    }

    /// The words of the lines kept, oldest first.
    #[cfg(test)]
    pub fn texts(&self) -> Vec<String> {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded log");
        assert!(self.entries.iter().all(|e| e.duration_ms > 0), "each shown for a while");
        self.entries.iter().map(|e| e.text.clone()).collect()
    }

    /// The six slots at `now_ms`, top first. `fits(speaker, text)` is how many characters of
    /// `text` fit on a line after the speaker's name (at least one).
    pub fn slots(
        &self,
        now_ms: u64,
        fits: &dyn Fn(Option<Speaker>, &str) -> usize,
    ) -> [Option<Line>; SLOTS] {
        let mut slots: [Option<Line>; SLOTS] = Default::default();
        for entry in &self.entries {
            expire(&mut slots, entry.at_ms);
            let until_ms = entry.at_ms + entry.duration_ms;
            let mut speaker = Some(entry.speaker);
            let mut rest: &str = &entry.text;
            // A line takes at least one character, so the text runs out within its length.
            for _ in 0..=entry.text.chars().count() {
                let wanted = fits(speaker, rest).max(1);
                let cut = rest.char_indices().nth(wanted).map_or(rest.len(), |(i, _)| i);
                let line = Line { speaker, text: rest[..cut].to_owned(), until_ms };
                place(&mut slots, line);
                rest = &rest[cut..];
                rest = rest.strip_prefix(' ').unwrap_or(rest);
                speaker = None;
                if rest.is_empty() {
                    break;
                }
            }
        }
        expire(&mut slots, now_ms);
        assert!(slots.iter().flatten().all(|l| l.until_ms > now_ms + 1), "live lines only");
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded log");
        slots
    }
}

/// Empties the slots whose time has run out at `now_ms` (one millisecond or less left).
fn expire(slots: &mut [Option<Line>; SLOTS], now_ms: u64) {
    for slot in slots.iter_mut() {
        if slot.as_ref().is_some_and(|l| l.until_ms <= now_ms + 1) {
            *slot = None;
        }
    }
    assert!(slots.iter().flatten().all(|l| l.until_ms > now_ms + 1), "the gone emptied");
    assert_eq!(slots.len(), SLOTS, "six slots");
}

/// Places `line` as `DisplayChatLine` does.
fn place(slots: &mut [Option<Line>; SLOTS], line: Line) {
    let bottom = SLOTS - 1;
    if slots[bottom].is_none() {
        let lowest = slots.iter().rposition(Option::is_some);
        let at = lowest.map_or(0, |l| l + 1);
        assert!(at <= bottom, "below the lowest, inside the slots");
        slots[at] = Some(line);
        return;
    }
    // The lines under the lowest empty slot move up into it; with none empty, all move up.
    let hole = slots.iter().rposition(Option::is_none).unwrap_or(0);
    for index in hole..bottom {
        slots[index] = slots[index + 1].take();
    }
    slots[bottom] = Some(line);
    assert!(slots[bottom].is_some(), "the new line at the bottom");
}

#[cfg(test)]
mod tests {
    use super::{Log, Speaker};

    /// A chat line's time is `dbworld` row 25's integer, 6500 in the user's data, which the
    /// port keeps for want of the table. Skips without the user's data.
    #[test]
    fn the_chat_time_is_the_databases() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(found) = crate::hud::world_integer(&root, super::CHAT_ROW) else {
            eprintln!("no game data; skipping");
            return;
        };
        assert_eq!(u64::from(found), super::CHAT_MILLISECONDS);
    }

    /// Ten characters fit on a line.
    fn ten(_: Option<Speaker>, _: &str) -> usize {
        10
    }

    fn texts(log: &Log, now: u64) -> Vec<Option<String>> {
        log.slots(now, &ten).iter().map(|s| s.as_ref().map(|l| l.text.clone())).collect()
    }

    /// Lines fill from the top; the seventh pushes the first off; lines go when their time runs
    /// out and the others stay in their slots; a new line goes below the lowest one showing.
    #[test]
    fn lines_fill_scroll_and_expire() {
        let mut log = Log::new();
        for (i, at) in (0..7u64).zip((0..).step_by(100)) {
            log.post(Speaker::Game, &format!("line {i}"), at, 1000 + at * 10);
        }
        let shown = texts(&log, 700);
        assert_eq!(shown[0].as_deref(), Some("line 1"), "the first scrolled off");
        assert_eq!(shown[5].as_deref(), Some("line 6"));
        // "line 1" (posted at 100, 2000 ms) is gone at 2100; the rest stay where they are.
        let later = texts(&log, 2150);
        assert_eq!(later[0], None, "its slot empties");
        assert_eq!(later[1].as_deref(), Some("line 2"), "the others do not move");
        log.post(Speaker::Game, "late", 7700, 1000);
        let after = texts(&log, 7700);
        assert!(after.iter().all(|l| l.as_deref() != Some("line 2")), "long gone");
        assert_eq!(after[0].as_deref(), Some("late"), "all empty: the top slot");
    }

    /// With the bottom slot showing and a hole above it, the lines under the hole move up and
    /// the new line takes the bottom.
    #[test]
    fn a_full_bottom_closes_the_lowest_hole() {
        let mut log = Log::new();
        log.post(Speaker::Game, "a", 0, 10_000);
        log.post(Speaker::Game, "b", 1, 100);
        for (text, at) in [("c", 2), ("d", 3), ("e", 4), ("f", 5)] {
            log.post(Speaker::Game, text, at, 10_000);
        }
        assert_eq!(texts(&log, 500)[1], None, "b went");
        log.post(Speaker::Game, "g", 600, 10_000);
        let shown: Vec<_> = texts(&log, 600).into_iter().map(Option::unwrap).collect();
        assert_eq!(shown, ["a", "c", "d", "e", "f", "g"]);
    }

    /// A long text is cut where it fits and continues on the next line without its speaker,
    /// one leading space dropped.
    #[test]
    fn a_long_text_wraps_without_its_speaker() {
        let mut log = Log::new();
        log.post(Speaker::Player(2), "0123456789 abc", 0, 1000);
        let slots = log.slots(10, &ten);
        let first = slots[0].as_ref().unwrap();
        let second = slots[1].as_ref().unwrap();
        assert_eq!((first.speaker, first.text.as_str()), (Some(Speaker::Player(2)), "0123456789"));
        assert_eq!((second.speaker, second.text.as_str()), (None, "abc"));
        assert_eq!(first.until_ms, second.until_ms, "for the same time");
    }
}
