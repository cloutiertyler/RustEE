//! The chat log form's history (`EEUIECLEFormManager`, `EEUIECLEOpenChatLog::ProcessEvent`
//! 005c2e1a): the newest 40 lines said, each with its speaker, listed on the form (Page Up or
//! Previous Messages) one to a line, with the last line in view.

use crate::chat_log::Speaker;
use crate::session::Session;

/// The entries the history keeps (`AddEntry` 005c2b74 drops from the front while the count is
/// over 0x28).
pub const ENTRIES_MAX: usize = 40;
const _: () = assert!(ENTRIES_MAX == 0x28);

/// The strings the form builds a line from, in the data segment (`0x008af98c` to `0x008af99c`,
/// wide): a game line, the person's own line and another's.
const GAME_PREFIX: &str = "  - ";
const OWN_OPEN: &str = "  <";
const OWN_CLOSE: &str = "> ";
const OTHER_OPEN: &str = "  [";
const OTHER_CLOSE: &str = "] ";
/// The language DLL's string the form shows when nothing was said (`0x7bdb`).
pub const EMPTY_STRING: u32 = 0x7bdb;

/// Who said a kept line: a speaker of this game, or the name a saved game's file gives
/// (`LoadColoredStringEntries_005c2c10`; empty for the game's own lines).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Live(Speaker),
    Named(String),
}

/// What the chat log form keeps of a line, as a saved game writes it
/// (`SaveColoredStringEntries_005c2ce9`): its kind (`+0x34`), the speaker's name (`+0xc`) and
/// words (`+0x20`) as bytes, its colour (`+0`) and how long it showed (`+0x38`).
#[derive(Clone, Debug, PartialEq)]
pub struct Marks {
    pub kind: u32,
    pub label: Vec<u8>,
    pub colour: [f32; 3],
    pub words: Vec<u8>,
    pub shown: u32,
}

impl Marks {
    /// A line said in this game: kind 1, the game's own (`notes/saved-games-format.md` 2), no
    /// name, white, not yet timed, its words a byte a character **[port: the original's name,
    /// colour and time for a line said in play are a gap]**.
    pub fn live(text: &str) -> Marks {
        let words: Vec<u8> =
            text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
        assert_eq!(words.len(), text.chars().count(), "a byte a character");
        Marks { kind: 1, label: Vec::new(), colour: [1.0; 3], words, shown: 0 }
    }
}

/// The lines said, oldest first, at most [`ENTRIES_MAX`], each with its [`Marks`].
#[derive(Clone, Debug, Default)]
pub struct History {
    entries: Vec<(Said, String)>,
    marks: Vec<Marks>,
}

impl History {
    pub fn new() -> History {
        // One past the most, for the newest line before the oldest goes.
        let history = History {
            entries: Vec::with_capacity(ENTRIES_MAX + 1),
            marks: Vec::with_capacity(ENTRIES_MAX + 1),
        };
        assert!(history.entries.capacity() > ENTRIES_MAX, "room for the line about to drop out");
        history
    }

    /// `FUN_005c2b74`: adds the line as the newest and drops the oldest past 40.
    pub fn add(&mut self, speaker: Speaker, text: &str) {
        self.add_said(Said::Live(speaker), text, Marks::live(text));
    }

    /// The lines an original saved game's world chunk keeps (`LoadColoredStringEntries_005c2c10`):
    /// the history is cleared, then each entry's name (the entry's `+0xc`) and words (`+0x20`)
    /// are added in the file's order. The form shows neither the entry's colour nor its two
    /// words (its kind `+0x34` and how long it showed, `+0x38`).
    pub fn restore(&mut self, settings: &scenario::world::Settings<'_>) {
        self.entries.clear();
        self.marks.clear();
        for entry in settings.entries() {
            let name = crate::triggers::text(entry.label);
            let marks = Marks {
                kind: entry.first,
                label: entry.label.to_vec(),
                colour: entry.colour,
                words: entry.text.to_vec(),
                shown: entry.last,
            };
            self.add_said(Said::Named(name), &crate::triggers::text(entry.text), marks);
        }
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        assert!(self.entries.len() as u64 <= u64::from(settings.entry_count), "the file's lines");
    }

    /// Adds a line by `said` (`AddEntry` 005c2b74).
    fn add_said(&mut self, said: Said, text: &str, marks: Marks) {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        self.entries.push((said, text.to_owned()));
        self.marks.push(marks);
        if self.entries.len() > ENTRIES_MAX {
            self.entries.remove(0);
            self.marks.remove(0);
        }
        assert_eq!(self.entries.len(), self.marks.len(), "marks for every line");
        assert!(self.entries.len() <= ENTRIES_MAX, "kept the newest 40");
        assert!(self.entries.last().is_some_and(|(_, t)| t == text), "the newest last");
    }

    pub fn len(&self) -> usize {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        self.entries.is_empty()
    }

    /// Each line's marks, oldest first, beside [`History::entries`].
    pub fn marks(&self) -> &[Marks] {
        assert_eq!(self.entries.len(), self.marks.len(), "marks for every line");
        &self.marks
    }

    /// The speakers and words, oldest first.
    pub fn entries(&self) -> &[(Said, String)] {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        &self.entries
    }

    /// The text of the form's label (`005c2e1a`): for each entry, a line ended by a newline,
    /// "  - words" with no name, "  <name> words" for the person's own and "  [name] words"
    /// for another's (the original compares the entry's name with the person's, which settles a
    /// loaded line);
    /// `empty` (string 0x7bdb) alone when there are none. `who` gives a speaker's name and
    /// whether it is the person.
    pub fn form_text(&self, who: &dyn Fn(Speaker) -> (String, bool), empty: &str) -> String {
        assert!(self.entries.len() <= ENTRIES_MAX, "a bounded history");
        if self.entries.is_empty() {
            return empty.to_owned();
        }
        let mut text = String::new();
        let person = who(Speaker::Person).0;
        for (said, words) in &self.entries {
            let (name, own) = match said {
                Said::Live(speaker) => who(*speaker),
                Said::Named(name) => (name.clone(), *name == person),
            };
            if name.is_empty() {
                text.push_str(GAME_PREFIX);
            } else if own {
                text.extend([OWN_OPEN, &name, OWN_CLOSE]);
            } else {
                text.extend([OTHER_OPEN, &name, OTHER_CLOSE]);
            }
            text.push_str(words);
            text.push('\n');
        }
        assert!(text.ends_with('\n'), "a newline ends each line");
        assert!(text.matches('\n').count() >= self.entries.len(), "a line each");
        text
    }
}

/// The form's text for `session`'s history: names from the session's labels, the person's
/// slot `person`, and the language DLL's string for an empty history.
pub fn form_text(session: &Session, person: u8, dll: Option<&[u8]>) -> String {
    let empty = crate::message_box::string(dll, EMPTY_STRING);
    let who = |speaker: Speaker| -> (String, bool) {
        let player = match speaker {
            Speaker::Game => return (String::new(), false),
            Speaker::Tagged => return (session.dropped.tag().to_owned(), false),
            Speaker::Person => person,
            Speaker::Player(slot) => slot,
        };
        let name =
            session.labels.get(&player).map_or_else(|| format!("Player {player}"), |l| l.0.clone());
        (name, player == person)
    };
    session.said.form_text(&who, &empty)
}

/// The form's text as it scrolls between frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    /// The label's lines, the page that shows and the first line shown.
    pub lines: view::controls::ListBox,
    /// A press held on the label's scroll bar.
    pub scrolling: view::scroll::Scrolling,
    /// Where the mouse was last seen.
    pub mouse: (i32, i32),
    /// The next showing scrolls to the last line: opening the form sets the slider to the
    /// line count less one (`005c2e1a`, `UISlider::SetCurrentRangeValue`), which clamps.
    pub to_end: bool,
}

impl Default for Scroll {
    fn default() -> Scroll {
        Scroll {
            lines: view::controls::ListBox::new(0, 1),
            scrolling: view::scroll::Scrolling::default(),
            mouse: (0, 0),
            to_end: false,
        }
    }
}

/// Opens the chat log form (`EEUIECLEOpenChatLog::ProcessEvent`): the form shows and its text
/// will be scrolled to the last line.
pub fn open(session: &mut Session) {
    session.open = Some(crate::hud::CHAT_LOG_FORM);
    session.chat_scroll.to_end = true;
    assert!(session.chat_scroll.to_end, "the end asked");
    assert_eq!(session.open, Some(crate::hud::CHAT_LOG_FORM), "the form open");
}

/// The chat log's text scrolls: its lines and page from the label, the last line when the
/// opening asked for it, then the wheel and the bar (as `briefing::scroll`).
pub fn scroll(
    form: &crate::hud::Hud,
    (events, now, person): (&[platform::Event], u64, u8),
    session: &mut Session,
) {
    if session.open != Some(crate::hud::CHAT_LOG_FORM) {
        return;
    }
    for event in events {
        if let platform::Event::MouseMoved { x, y }
        | platform::Event::MouseDown { x, y, .. }
        | platform::Event::MouseUp { x, y, .. } = *event
        {
            session.chat_scroll.mouse = (x, y);
        }
    }
    let size = crate::display::frame();
    let text = form_text(session, person, form.strings());
    let Some((count, page)) = form.text_area_lines(&text, size) else { return };
    let top = session.chat_scroll.lines.top();
    let mut lines = view::controls::ListBox::new(count, page);
    lines.set_top(top);
    if std::mem::take(&mut session.chat_scroll.to_end) {
        lines.set_top(count.saturating_sub(1));
    }
    let state = &mut session.chat_scroll;
    let input = (events, state.mouse, now);
    form.scroll_text_area(&text, input, (&mut lines, &mut state.scrolling), size);
    state.lines = lines;
    assert!(state.lines.top() <= state.lines.range(), "within the scroll");
    assert!(!state.to_end, "the end asked once");
}

#[cfg(test)]
mod tests {
    use super::{ENTRIES_MAX, History};
    use crate::chat_log::Speaker;

    fn who(speaker: Speaker) -> (String, bool) {
        match speaker {
            Speaker::Game => (String::new(), false),
            Speaker::Person => ("Me".to_owned(), true),
            Speaker::Player(slot) => (format!("P{slot}"), false),
            Speaker::Tagged => ("--GAME--".to_owned(), false),
        }
    }

    /// `AddEntry` 005c2b74 keeps the newest 0x28 entries, not six.
    #[test]
    fn forty_entries_are_kept() {
        let mut history = History::new();
        for i in 0..45 {
            history.add(Speaker::Game, &format!("line {i}"));
        }
        assert_eq!(history.len(), 40);
        assert_eq!(ENTRIES_MAX, 0x28);
        assert_eq!(history.entries()[0].1, "line 5", "the oldest five dropped");
        assert_eq!(history.entries()[39].1, "line 44");
    }

    /// `005c2e1a`: a line each with the string pieces at 0x8af98c to 0x8af99c, the empty string
    /// when nothing was said.
    #[test]
    fn the_form_lists_each_line_with_its_prefix() {
        let mut history = History::new();
        assert_eq!(history.form_text(&who, "Nothing"), "Nothing");
        history.add(Speaker::Game, "A wonder");
        history.add(Speaker::Person, "(All) hi");
        history.add(Speaker::Player(2), "hello");
        assert_eq!(
            history.form_text(&who, "Nothing"),
            "  - A wonder\n  <Me> (All) hi\n  [P2] hello\n"
        );
    }

    /// A saved game's lines come back in place of what was said: a world chunk with one line of
    /// the game's, one of the person's and one of another's lists them with their prefixes.
    #[test]
    fn a_saved_game_s_lines_come_back() {
        let mut entries = 3u32.to_le_bytes().to_vec();
        for (name, words) in [("", "A wonder"), ("Me", "hi"), ("Bob", "hello")] {
            entries.extend(1u32.to_le_bytes());
            let mut string = |text: &str| {
                entries.extend(u32::try_from(text.len() + 1).unwrap().to_le_bytes());
                entries.extend(text.bytes().chain([0]));
            };
            string(name);
            entries.extend([1.0f32; 3].iter().flat_map(|c| c.to_le_bytes()));
            let length = u32::try_from(words.len() + 1).unwrap().to_le_bytes();
            entries.extend(length);
            entries.extend(words.bytes().chain([0]));
            entries.extend(10_000u32.to_le_bytes());
        }
        // No teams, the twelve settings, the entries and the main form's two bytes.
        let chunk = [&[0u8; 4][..], &[0; 4 * 6 + 5 + 2], &entries, &[0; 2]].concat();
        let settings = scenario::world::read(&chunk, (0, 231)).unwrap();
        let mut history = History::new();
        history.add(Speaker::Game, "said before the load");
        history.restore(&settings);
        assert_eq!(history.len(), 3, "the file's lines alone");
        let text = history.form_text(&who, "Nothing");
        assert_eq!(text, "  - A wonder\n  <Me> hi\n  [Bob] hello\n");
    }

    /// Opening the form (Page Up, Previous Messages) asks for the last line, once; the session's
    /// lines take their names from its labels and the person's own line is in angle brackets.
    #[test]
    fn opening_asks_for_the_last_line_and_names_come_from_the_labels() {
        let mut session = crate::session::Session::new();
        session.labels.insert(2, ("Bob".to_owned(), String::new()));
        session.labels.insert(1, ("Me".to_owned(), String::new()));
        session.announce("The game says".to_owned());
        assert!(session.said.is_empty(), "a plain game line (kind 2) is not kept");
        session.tell_trigger("Read this", 0);
        assert!(session.said.is_empty() && session.message.is_some(), "no time: a message box");
        session.tell_trigger("A text", 5);
        session.presentation.queue_message("A scout speaks", 1, None);
        session.keep_messages();
        session.hear(2, "(Allies)", "attack");
        session.hear(1, "", "ok");
        super::open(&mut session);
        assert!(session.chat_scroll.to_end, "the end asked");
        assert_eq!(session.open, Some(crate::hud::CHAT_LOG_FORM));
        let text = super::form_text(&session, 1, None);
        assert_eq!(text, "  - A text\n  - A scout speaks\n  [Bob] (Allies) attack\n  <Me> ok\n");
        let empty = super::form_text(&crate::session::Session::new(), 1, None);
        assert_eq!(empty, "", "no lines: the language DLL's string 0x7bdb, empty without one");
    }
}
