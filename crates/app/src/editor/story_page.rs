//! The Story/Instructions tab (`EESEInstructions`): the scenario's texts, its briefing's files and
//! the export and import of its words for translation.
//!
//! **The original [sure].** The constructor (00560ec7) lays the tab out on the 800 × 600 design: a
//! row of three labels at y 2 over three file combo boxes at y 22, 150 wide at x 20, 325 and 630:
//! the instructions' map (string 0x503f, the `.jpg` files of `data\Scenarios\`), the movie (0x5040,
//! the `.bik` files of `data\Movies\`) and the sound over the instructions (0x5041, the `.mp3`
//! files of `data\Sounds\`). Below, 760 wide, a label over a 120-high box of several lines each:
//! the instructions (0x5045, y 62 and 80), the hints (0x5047, 202 and 220) and the history
//! (0x504b, 342 and 360); an Aftermath label and box (0x5046, 386 and 404) are built and hidden.
//! At the foot, Import (0x7707, y 494) and Export (0x7708, y 516), 150 × 20, and beside them the
//! localization file's name (0x7709): a label and a box of one line and at most 256 characters,
//! 400 wide at x 200.
//!
//! A combo lists string 0x4e29, `<NONE>`, then the files' names without their last four
//! characters, in the order of their bytes (`EEUIFileComboBox::CreateEntries` 0064c023 over a
//! `std::set`); the three are filled again each time the tab shows (0056262a). Showing the tab
//! fills the controls (`UpdateControlsFromData` 005623ab) and leaving it reads them back
//! (`UpdateDataFromControls` 00562653): the map is the scenario's text 6, the movie 3, the sound 4,
//! the instructions 5, the aftermath 0, the hints 1 and the history 2 (the manager's `+0x174` in
//! steps of 0x14). A name no file has stays in the combo's own label with `<NONE>` chosen behind it
//! (`SelectFile` 0064c10e returns 3), and is read back from there. The file name box holds the
//! scenario's localization file (`+0xac`) without its extension when `data\Scenarios\` has it.
//!
//! Export (`EESEIEExport::ProcessEvent` 00560838) and Import (`EESEIEImport::ProcessEvent`
//! 00560d00) take the name in that box, `.lcl` after it, in `data\Scenarios\`. An empty name is
//! refused (0x271f). Export asks before writing over a file (0x2722); Import needs one (0x2723) and
//! asks whether to replace the scenario's texts (0x2730). Export then says it is done (0x2729),
//! adding that the scenario wants saving when the file's name is not the one it had (0x272a), and
//! keeps the name (`EESEIAExport::Execute` 00560627); Import says so too (0x272f), or asks again
//! over its check's errors (0x2731) and goes in as far as it can (`EESEIAImport::Execute`
//! 00560a0d, `exchange`).
//!
//! **Find text** (`EESEEFindText::ProcessEvent` 0059f0a0, the event 0x3f1 of the four text
//! boxes): a text that starts with `///` is a list of string ids, digits split by commas and read
//! across the box's lines; each becomes its string of the language DLL, one after another, and the
//! box holds them instead. Another character ends the list; an id left at the end counts. Nothing
//! changes when the list gives no text. The port expands as the box is left **[likely: when the
//! edit box posts 0x3f1 is the engine's]** ([`find_text`]).
//!
//! **The port's [port].** A text is written when its box is left (a press elsewhere, another tab),
//! each one step of the history, and Escape drops what was typed; typing goes at the end, and the
//! wheel scrolls the box or the open list under the mouse. The movies are in the folder the
//! briefing reads them from (`sim::briefing_media`).

use super::Editing;
use super::exchange::{FILE_ERROR, Refused};
use super::notice::Notice;
use super::panel::{Action, Control, Widget, button, centred, rect, to_design};
use super::trigger_form::{COMBO_ROWS, list_lines};
use platform::{Button, Event, KEY_BACKSPACE, KEY_ESCAPE, KEY_RETURN};
use std::path::{Path, PathBuf};

/// A line's height in a text box, on the design.
pub(super) const LINE: f32 = 14.0;
/// The localization file's extension (008ac5c4), and how much of a file's name a list drops.
const EXTENSION: &str = ".lcl";
const EXTENSION_CHARACTERS: usize = 4;
const _: () = assert!(EXTENSION.len() == EXTENSION_CHARACTERS, "dropped whole");
/// The most characters the file name box takes (0x100), and a text box in the port.
const FILE_NAME_MAX: usize = 0x100;
const TEXT_MAX: usize = 1 << 14;
/// The most files a combo lists.
const FILES_MAX: usize = 4096;

/// A file combo: its place in the row, its scenario text, and the files it lists.
struct Combo {
    text: u32,
    left: f32,
    caption: u32,
    folder: &'static str,
    extension: &'static str,
}

/// The instructions' map, the movie and the sound over the instructions, from the left.
const COMBOS: [Combo; 3] = [
    Combo {
        text: 6,
        left: 20.0,
        caption: 0x503f,
        folder: crate::saves::SCENARIOS_FOLDER,
        extension: ".jpg",
    },
    Combo {
        text: 3,
        left: 325.0,
        caption: 0x5040,
        folder: "game/installed/Empire Earth/Data/Movies",
        extension: ".bik",
    },
    Combo { text: 4, left: 630.0, caption: 0x5041, folder: "game/data/sounds", extension: ".mp3" },
];

/// The shown text boxes: the scenario text of each, its caption and its label's top; the box is
/// 18 below and 120 high.
const BOXES: [(u32, u32, f32); 3] = [(5, 0x5045, 62.0), (1, 0x5047, 202.0), (2, 0x504b, 342.0)];

/// The strings of the tab with what they say without the user's: the captions, the two buttons,
/// the file name's label, `<NONE>`, and the messages.
const STRINGS: [(u32, &str); 27] = [
    (0x503f, "Scen Inst. Map"),
    (0x5040, "Movie"),
    (0x5041, "Inst. Sound Over"),
    (0x5045, "Scenario Instructions"),
    (0x5047, "Hints"),
    (0x504b, "History"),
    (IMPORT, "Import"),
    (EXPORT, "Export"),
    (FILE_NAME, "Localization Text File Name"),
    (NONE, "<NONE>"),
    (NO_NAME, "You must enter a file name."),
    (REPLACE_FILE, "Replace the file?"),
    (NOT_FOUND, "File not found"),
    (FILE_ERROR, "File error"),
    (EXPORTED, "File exported"),
    (RENAMED, "The scenario will need to be saved again."),
    (IMPORTED, "File imported"),
    (REPLACE_TEXTS, "Importing the file replaces all text in the scenario. Continue?"),
    (ERRORS, "The file has errors. Replace the text?"),
    (0x2749, "The file has an invalid version number."),
    (0x272b, "{%s} is an invalid token"),
    (0x272c, "(%d) is an invalid effect id for token {%s}"),
    (0x272d, "{%s} is an invalid effect type"),
    (0x272e, "The effect name (%s) is not the scenario's (%s)"),
    (0x2745, "{%s} is an invalid condition type"),
    (0x2746, "(%d) is an invalid condition id for token {%s}"),
    (0x2748, "Invalid player number (%d)"),
];
const IMPORT: u32 = 0x7707;
const EXPORT: u32 = 0x7708;
const FILE_NAME: u32 = 0x7709;
const NONE: u32 = 0x4e29;
const NO_NAME: u32 = 0x271f;
const REPLACE_FILE: u32 = 0x2722;
const NOT_FOUND: u32 = 0x2723;
const EXPORTED: u32 = 0x2729;
const RENAMED: u32 = 0x272a;
const IMPORTED: u32 = 0x272f;
const REPLACE_TEXTS: u32 = 0x2730;
const ERRORS: u32 = 0x2731;
/// A condition's name that is not the scenario's, the one message past the table.
const CONDITION_NAME: u32 = 0x2747;

/// The tab's strings, from the user's language DLL.
#[derive(Clone, Debug)]
pub(super) struct Words(std::collections::BTreeMap<u32, String>);

impl Words {
    pub(super) fn load(string: &dyn Fn(u32) -> Option<String>) -> Words {
        let own = [(CONDITION_NAME, "The condition name (%s) is not the scenario's (%s)")];
        let all = STRINGS.iter().chain(&own).map(|(id, plain)| {
            let text = string(*id).filter(|t| !t.is_empty());
            (*id, text.unwrap_or_else(|| (*plain).to_owned()))
        });
        let words = Words(all.collect());
        assert_eq!(words.0.len(), STRINGS.len() + own.len(), "each string once");
        assert!(words.0.values().all(|t| !t.is_empty()), "every one says something");
        words
    }

    fn get(&self, id: u32) -> &str {
        let text = self.0.get(&id).map_or("", String::as_str);
        assert!(!text.is_empty(), "a string of the tab");
        text
    }
}

/// What a press on the tab does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Press {
    /// Types into a scenario text's box, or into the file name's.
    Type(u32),
    TypeFile,
    /// Opens or closes a combo's list, by its place in the row; chooses a line of it; scrolls
    /// the open one.
    Open(usize),
    Choose(usize, u32),
    Scroll(i32),
    Import,
    Export,
}

/// What a question's Yes does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Question {
    Export(PathBuf),
    /// Imports the file, checked first unless the check's errors were accepted.
    Import(PathBuf, bool),
}

/// The box being typed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Text(u32),
    File,
}

/// What the tab holds besides the scenario: the box typed into with its text, the combo open with
/// its first line in view, each combo's files, each box's first line in view, the file name, the
/// mouse on the design, and the message to show.
#[derive(Clone, Debug, Default)]
pub(super) struct Choice {
    typing: Option<(Place, String)>,
    open: Option<(usize, u32)>,
    files: [Vec<String>; 3],
    first: [u32; 3],
    file: String,
    mouse: (f32, f32),
    pub(super) notice: Option<Notice>,
}

/// The names without their last four characters of the files of `folder` ending in `extension`,
/// whatever its case, in the order of their bytes (`CreateEntries` 0064c023); none without the
/// folder.
pub(super) fn files(folder: &Path, extension: &str) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.to_lowercase().ends_with(extension))
        .take(FILES_MAX)
        .collect();
    names.sort_unstable();
    for name in &mut names {
        name.truncate(name.len() - extension.len());
    }
    assert!(extension.len() == EXTENSION_CHARACTERS, "four characters dropped");
    assert!(names.len() <= FILES_MAX, "a bounded list");
    names
}

impl Choice {
    /// The tab shows: the combos list the files below `root` as they are now, and the file name is
    /// the scenario's `localization` file's when the scenarios' folder has it.
    pub(super) fn show(&mut self, root: &Path, localization: &str) {
        for (list, combo) in self.files.iter_mut().zip(&COMBOS) {
            *list = files(&root.join(combo.folder), combo.extension);
        }
        let there = !localization.is_empty()
            && root.join(crate::saves::SCENARIOS_FOLDER).join(localization).is_file();
        let kept = localization.chars().count().saturating_sub(EXTENSION_CHARACTERS);
        self.file = localization.chars().take(if there { kept } else { 0 }).collect();
        (self.typing, self.open, self.first) = (None, None, [0; 3]);
        assert!(self.typing.is_none() && self.open.is_none(), "nothing under way");
        assert!(there || self.file.is_empty(), "only a file that is there");
    }

    /// The box's place in [`BOXES`] under the mouse.
    fn hovered(&self) -> Option<usize> {
        let (x, y) = self.mouse;
        assert!(x.is_finite() && y.is_finite(), "a point");
        BOXES.iter().position(|(_, _, top)| {
            let r = rect(20.0, top + 18.0, 760.0, 120.0);
            x >= r.left && x < r.right && y >= r.top && y < r.bottom
        })
    }

    /// The wheel or a list's buttons: `lines` down (or up) in the open list, else in the box under
    /// the mouse, whose last line is at most one to each hundred characters and each newline.
    fn scroll(&mut self, lines: i32, texts: &dyn Fn(u32) -> String) {
        if let Some((combo, first)) = self.open.as_mut() {
            let count = u32::try_from(self.files[*combo].len() + 1).expect("bounded");
            *first = first.saturating_add_signed(lines).min(count.saturating_sub(COMBO_ROWS));
        } else if let Some(at) = self.hovered() {
            let text = texts(BOXES[at].0);
            let most = text.len() / 100 + text.matches('\n').count();
            let most = u32::try_from(most).unwrap_or(u32::MAX);
            self.first[at] = self.first[at].saturating_add_signed(lines).min(most);
        }
        assert!(self.open.is_none_or(|(combo, _)| combo < COMBOS.len()), "a combo of the row");
        assert!(lines != 0, "some lines");
    }
}

/// The line of `names` chosen for `text`: its place after `<NONE>`, or `<NONE>`'s
/// (`EEUIFileComboBox::SelectFile` 0064c10e).
fn chosen(names: &[String], text: &str) -> u32 {
    let at = names.iter().position(|name| name == text).map_or(0, |at| at + 1);
    assert!(at <= names.len(), "a line of the list");
    assert!(at == 0 || names[at - 1] == text, "the name's own line");
    u32::try_from(at).expect("bounded")
}

/// The tab's controls for the scenario's seven `texts`, the open list's lines last.
pub(super) fn controls(texts: &[String; 7], choice: &Choice, words: &Words) -> Vec<Control> {
    let mut all = Vec::new();
    let widget = |r, text: &str, press, (widget, on): (Widget, bool)| {
        Control { widget, ..button(r, "", Action::Story(press), on) }.titled(text)
    };
    for (at, combo) in COMBOS.iter().enumerate() {
        all.push(centred((combo.left, 2.0, 149.0), words.get(combo.caption)));
        let text = &texts[combo.text as usize];
        let shown = if text.is_empty() { words.get(NONE) } else { text };
        let open = choice.open.is_some_and(|(open, _)| open == at);
        let r = rect(combo.left, 22.0, 150.0, 18.0);
        all.push(widget(r, shown, Press::Open(at), (Widget::ComboBox, open)));
    }
    for (at, (slot, caption, top)) in BOXES.iter().enumerate() {
        all.push(centred((20.0, *top, 759.0), words.get(*caption)));
        let typed = choice.typing.as_ref().filter(|(place, _)| *place == Place::Text(*slot));
        let text = typed.map_or(texts[*slot as usize].clone(), |(_, t)| format!("{t}_"));
        // The box being typed into shows its end, where the typing goes.
        let first = if typed.is_some() { u32::MAX } else { choice.first[at] };
        let looks = (Widget::TextBox(first), typed.is_some());
        all.push(widget(rect(20.0, top + 18.0, 760.0, 120.0), &text, Press::Type(*slot), looks));
    }
    let buttons = [(494.0, IMPORT, Press::Import), (516.0, EXPORT, Press::Export)];
    for (top, caption, press) in buttons {
        let r = rect(20.0, top, 150.0, 20.0);
        all.push(button(r, words.get(caption), Action::Story(press), false));
    }
    all.push(centred((200.0, 494.0, 399.0), words.get(FILE_NAME)));
    let typed = choice.typing.as_ref().filter(|(place, _)| *place == Place::File);
    let name = typed.map_or(choice.file.clone(), |(_, t)| format!("{t}_"));
    let looks = (Widget::EditBox, typed.is_some());
    all.push(widget(rect(200.0, 516.0, 400.0, 20.0), &name, Press::TypeFile, looks));
    if let Some((at, first)) = choice.open {
        let names = std::iter::once(words.get(NONE)).chain(choice.files[at].iter().map(|n| &**n));
        let lines: Vec<(u32, String)> = (0..).zip(names.map(str::to_owned)).collect();
        let now = chosen(&choice.files[at], &texts[COMBOS[at].text as usize]);
        let choose = |line| Action::Story(Press::Choose(at, line));
        let scroll = |by| Action::Story(Press::Scroll(by));
        let anchor = rect(COMBOS[at].left, 22.0, 150.0, 18.0);
        list_lines(&lines, (Some(now), first), anchor, (&choose, &scroll), &mut all);
    }
    assert!(all.len() >= 16, "three combos, three boxes, two buttons and the name, labelled");
    assert!(all.iter().all(|c| c.rect.bottom <= 567.0), "above the tab buttons");
    all
}

/// `text` in lines no wider than `room`, `wide` the width of a character, as the original's box
/// breaks them (`UIEditBox::AddChar`, low-level engine 1006a916): at a newline; before the
/// character that does not fit, when it is a space or no space came before it on the line; else
/// after the last space. A tab is four spaces and a carriage return nothing.
pub(super) fn wrapped(text: &str, room: f32, wide: &dyn Fn(char) -> f32) -> Vec<String> {
    let text: Vec<char> = text.replace('\r', "").replace('\t', "    ").chars().collect();
    let (mut lines, mut start, mut at) = (Vec::new(), 0, 0);
    let (mut across, mut space) = (0.0f32, None);
    while at < text.len() {
        let c = text[at];
        across += wide(c);
        let cut = if c == '\n' {
            Some((at, at + 1))
        } else if across > room && at > start {
            let cut = space.filter(|_| !c.is_whitespace()).unwrap_or(at);
            Some((cut, cut))
        } else {
            None
        };
        if let Some((end, next)) = cut {
            lines.push(text[start..end].iter().collect());
            (start, at, across, space) = (next, next, 0.0, None);
            continue;
        }
        at += 1;
        if c.is_whitespace() {
            space = Some(at);
        }
    }
    lines.push(text[start..].iter().collect());
    assert!(lines.len() <= text.len() + 1, "a character a line at least");
    assert!(start <= text.len(), "inside the text");
    lines
}

/// An event on the tab before its presses: the mouse followed, the wheel, and while a box is typed
/// into the keys (Return a new line in a text, the end of the file name; Escape drops the typing)
/// and a press, which writes it and goes on to what it presses. Whether the event is used up.
pub(super) fn handle(event: &Event, editing: &mut Editing, choice: &mut Choice) -> bool {
    match *event {
        Event::MouseMoved { x, y } => {
            choice.mouse = to_design((x, y), crate::display::frame());
            return false;
        }
        Event::Wheel { delta_y_thousandths, .. } if delta_y_thousandths != 0 => {
            let lines = if delta_y_thousandths > 0 { -1 } else { 1 };
            choice.scroll(lines, &|slot| editing.story(slot));
            return true;
        }
        Event::KeyDown(KEY_ESCAPE) if choice.typing.is_none() && choice.open.is_some() => {
            choice.open = None;
            return true;
        }
        _ => {}
    }
    let Some((place, typed)) = choice.typing.as_mut() else { return false };
    let most = if *place == Place::File { FILE_NAME_MAX } else { TEXT_MAX };
    match *event {
        Event::MouseDown { button: Button::Left, .. } => {
            editing.finish_story(choice);
            return false;
        }
        Event::Text(c) if !c.is_control() && typed.chars().count() < most => typed.push(c),
        Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => drop(typed.pop()),
        Event::KeyDown(KEY_RETURN) if *place == Place::File => editing.finish_story(choice),
        Event::KeyDown(KEY_RETURN) if typed.chars().count() < most => typed.push('\n'),
        Event::KeyDown(KEY_ESCAPE) => choice.typing = None,
        _ => {}
    }
    assert!(choice.typing.as_ref().is_none_or(|(_, t)| t.chars().count() <= TEXT_MAX), "bounded");
    assert!(choice.file.chars().count() <= FILE_NAME_MAX, "a short name");
    true
}

/// The prefix that makes a text a list of string ids (`DAT_008af024`).
const FIND_PREFIX: &str = "///";

/// `EESEEFindText::ProcessEvent` (0059f0a0): the strings a text naming them by id stands for,
/// none when it does not start with [`FIND_PREFIX`] or they give no text. `string` is the
/// language DLL's string of an id.
pub(super) fn find_text(text: &str, string: &dyn Fn(u32) -> String) -> Option<String> {
    let list = text.strip_prefix(FIND_PREFIX)?;
    let mut found = String::new();
    let mut number = String::new();
    // `atoi` of the digits gathered: 0 for none; an id past `u32` wraps **[port]**.
    let flush = |number: &mut String, found: &mut String| {
        let id =
            number.bytes().fold(0u32, |n, d| n.wrapping_mul(10).wrapping_add(u32::from(d - b'0')));
        found.push_str(&string(id));
        number.clear();
    };
    for c in list.chars() {
        match c {
            // The end of a line goes on to the next (the box's line list, `+0x12c`).
            '\n' => {}
            '0'..='9' => number.push(c),
            ',' => flush(&mut number, &mut found),
            _ => break,
        }
    }
    if !number.is_empty() {
        flush(&mut number, &mut found);
    }
    assert!(number.is_empty(), "every id taken");
    assert!(found.len() < 1 << 24, "a bounded text");
    (!found.is_empty()).then_some(found)
}

impl Editing {
    /// The box being typed into is left: its text goes into the scenario, as one edit when it
    /// changed, a list of string ids expanded ([`find_text`]), or the file's name is kept.
    pub(super) fn finish_story(&mut self, choice: &mut Choice) {
        match choice.typing.take() {
            Some((Place::Text(slot), text)) => {
                let text = self.found_text(&text).unwrap_or(text);
                if text != self.story(slot) {
                    self.set_story(slot, &text);
                }
            }
            Some((Place::File, name)) => choice.file = name,
            _ => {}
        }
        assert!(choice.typing.is_none(), "left");
        assert!(choice.file.chars().count() <= FILE_NAME_MAX, "a short name");
    }

    /// The strings `text` names by id, from the user's language DLL (`find_text`).
    fn found_text(&self, text: &str) -> Option<String> {
        if !text.starts_with(FIND_PREFIX) {
            return None;
        }
        let dll = crate::hud::language_dll(self.live.root());
        let found = find_text(text, &|id| crate::message_box::string(dll.as_deref(), id));
        assert!(found.as_ref().is_none_or(|f| !f.is_empty()), "some text");
        found
    }

    /// A press on the tab, over the scenarios' `folder`.
    pub(super) fn press_story(
        &mut self,
        press: Press,
        choice: &mut Choice,
        (folder, words): (&Path, &Words),
    ) {
        assert!(choice.typing.is_none(), "a press leaves the box first");
        let open = if matches!(press, Press::Scroll(_)) { choice.open } else { choice.open.take() };
        match press {
            Press::Type(slot) => choice.typing = Some((Place::Text(slot), self.story(slot))),
            Press::TypeFile => choice.typing = Some((Place::File, choice.file.clone())),
            Press::Open(at) if open.is_none_or(|(was, _)| was != at) => {
                let now = chosen(&choice.files[at], &self.story(COMBOS[at].text));
                let most = u32::try_from(choice.files[at].len() + 1).expect("bounded");
                let first = now.saturating_sub(COMBO_ROWS / 2);
                choice.open = Some((at, first.min(most.saturating_sub(COMBO_ROWS))));
            }
            Press::Open(_) => {}
            Press::Choose(at, line) => {
                let name = line.checked_sub(1).map(|line| choice.files[at].get(line as usize));
                let name = name.map_or(Some(words.get(NONE)), |name| name.map(String::as_str));
                let slot = COMBOS[at].text;
                if let Some(name) = name.filter(|name| *name != self.story(slot)) {
                    self.set_story(slot, name);
                }
            }
            Press::Scroll(by) => choice.scroll(by, &|slot| self.story(slot)),
            Press::Import | Press::Export => {
                let file = folder.join(format!("{}{EXTENSION}", choice.file));
                let question = match (press, file.is_file()) {
                    _ if choice.file.is_empty() => Err(NO_NAME),
                    (Press::Import, true) => Ok((REPLACE_TEXTS, Question::Import(file, false))),
                    (Press::Import, false) => Err(NOT_FOUND),
                    (_, true) => Ok((REPLACE_FILE, Question::Export(file))),
                    (_, false) => return self.answer_story(Question::Export(file), choice, words),
                };
                choice.notice = Some(match question {
                    Ok((text, yes)) => Notice { text: words.get(text).to_owned(), yes: Some(yes) },
                    Err(text) => Notice { text: words.get(text).to_owned(), yes: None },
                });
            }
        }
        assert!(choice.open.is_none_or(|(at, _)| at < COMBOS.len()), "a combo of the row");
        assert!(choice.typing.is_none() || choice.open.is_none(), "one thing at a time");
    }

    /// A question's Yes: writes or reads the file, and says how it went.
    pub(super) fn answer_story(&mut self, question: Question, choice: &mut Choice, words: &Words) {
        choice.notice = match question {
            Question::Export(file) => Some(self.export_story(&file, words)),
            Question::Import(file, force) => {
                let bytes = std::fs::read(&file).map_err(|_| Refused::File(FILE_ERROR));
                let string = |id| words.get(id).to_owned();
                let done = bytes.and_then(|bytes| {
                    self.import_text(&super::triggers::latin(&bytes), force, &string)
                });
                match done {
                    Ok(_) => Some(Notice { text: string(IMPORTED), yes: None }),
                    Err(Refused::File(text)) => Some(Notice { text: string(text), yes: None }),
                    Err(Refused::Errors(errors)) => {
                        let text = format!("{}\n\n{}\n\n", string(ERRORS), errors.join("\n\n"));
                        Some(Notice { text, yes: Some(Question::Import(file, true)) })
                    }
                }
            }
        };
        assert!(choice.notice.as_ref().is_some_and(|n| !n.text.is_empty()), "something said");
        assert!(choice.typing.is_none(), "nothing typed meanwhile");
    }

    /// Writes the texts to `file` and keeps its name; what to say.
    fn export_story(&mut self, file: &Path, words: &Words) -> Notice {
        let made = file.parent().map_or(Ok(()), std::fs::create_dir_all);
        let bytes = super::triggers::bytes_of(&self.export_text());
        if made.and_then(|()| std::fs::write(file, bytes)).is_err() {
            return Notice { text: words.get(FILE_ERROR).to_owned(), yes: None };
        }
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut text = words.get(EXPORTED).to_owned();
        if name != self.localization() {
            text = format!("{text}\n{}", words.get(RENAMED));
            self.set_localization(&name);
        }
        assert!(name.ends_with(EXTENSION), "a localization file");
        assert!(text.starts_with(words.get(EXPORTED)), "it is done");
        Notice { text, yes: None }
    }
}

impl Control {
    /// The control with `text`, of any length.
    fn titled(self, text: &str) -> Control {
        Control { text: text.to_owned(), ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::super::panel::{Action, Widget};
    use super::super::tests::waterloo;
    use super::{Choice, Press, Question, Words, controls, files, wrapped};

    fn words() -> Words {
        Words::load(&|_| None)
    }

    /// Find text (0059f0a0): ids after `///`, split by commas and across lines, become their
    /// strings in order; another character ends the list, a last id counts, an empty id is
    /// string 0, and a text without the prefix or giving nothing is left alone.
    #[test]
    fn a_list_of_string_ids_becomes_the_strings() {
        let string = |id: u32| match id {
            0 => String::new(),
            12 => "Hold ".to_owned(),
            345 => "the farm.".to_owned(),
            _ => format!("<{id}>"),
        };
        let find = |text: &str| super::find_text(text, &string);
        assert_eq!(find("///12,345").as_deref(), Some("Hold the farm."));
        assert_eq!(find("///1\n2,345").as_deref(), Some("Hold the farm."), "across lines");
        assert_eq!(find("///12 345").as_deref(), Some("Hold "), "a space ends the list");
        assert_eq!(find("///,12").as_deref(), Some("Hold "), "an empty id is string 0");
        assert_eq!(find("12,345"), None, "no prefix");
        assert_eq!(find("///0"), None, "nothing found");
        assert_eq!(find("//12"), None);
    }

    /// Lines break as the original's box breaks them: at newlines, after the last space before
    /// what does not fit, before a space that does not fit, and inside a word with no space
    /// before it; an empty line stays.
    #[test]
    fn lines_break_as_the_edit_box_breaks_them() {
        let lines = |text: &str| wrapped(text, 5.0, &|_| 1.0);
        assert_eq!(lines("ab cd ef"), ["ab cd", " ef"], "the space goes to the next line");
        assert_eq!(lines("ab cdef"), ["ab ", "cdef"]);
        assert_eq!(lines("abcdefg"), ["abcde", "fg"]);
        assert_eq!(lines("a\r\n\nb"), ["a", "", "b"]);
        assert_eq!(lines("\ta"), ["    a"]);
        assert_eq!(lines(""), [""]);
    }

    /// The controls stand where the original's constructor puts them, each box with its own
    /// text: the instructions are text 5, the hints 1, the history 2, the map 6, the movie 3 and
    /// the sound 4; the aftermath (0) is hidden.
    #[test]
    fn the_tab_has_the_originals_layout() {
        let texts: [String; 7] = std::array::from_fn(|at| format!("text {at}"));
        let all = controls(&texts, &Choice::default(), &words());
        let at = |text: &str| {
            let found = all.iter().find(|c| c.text == text).expect(text);
            let r = found.rect;
            (r.left, r.top, r.right - r.left, r.bottom - r.top, found.widget)
        };
        assert_eq!(at("text 6"), (20.0, 22.0, 150.0, 18.0, Widget::ComboBox), "the map");
        assert_eq!(at("text 3"), (325.0, 22.0, 150.0, 18.0, Widget::ComboBox), "the movie");
        assert_eq!(at("text 4"), (630.0, 22.0, 150.0, 18.0, Widget::ComboBox), "the sound");
        assert_eq!(at("text 5"), (20.0, 80.0, 760.0, 120.0, Widget::TextBox(0)));
        assert_eq!(at("text 1"), (20.0, 220.0, 760.0, 120.0, Widget::TextBox(0)));
        assert_eq!(at("text 2"), (20.0, 360.0, 760.0, 120.0, Widget::TextBox(0)));
        assert!(!all.iter().any(|c| c.text == "text 0"), "the aftermath is hidden");
        assert!(all.iter().any(|c| c.action == Some(Action::Story(Press::Export))));
    }

    /// The files a combo lists: those of its extension, by the bytes of their names, without it.
    #[test]
    fn a_combo_lists_the_files_by_name() {
        let folder = std::env::temp_dir().join(format!("ee-story-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["beta.jpg", "Zeta.JPG", "alpha.jpg", "alpha.scn"] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        assert_eq!(files(&folder, ".jpg"), ["Zeta", "alpha", "beta"]);
        assert!(files(&folder.join("none"), ".jpg").is_empty(), "no folder");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// With the user's data, Waterloo's tab: the hints typed over are written when the box is
    /// left, a press on a list's line sets the map and the first line `<NONE>`, an export to a
    /// new name writes the file and keeps the name, a second asks first, and an import asks,
    /// then brings the file's texts in.
    #[test]
    fn the_tab_edits_and_exchanges_the_texts() {
        let Some((mut editing, copy)) = waterloo("story-page") else { return };
        let folder = std::env::temp_dir().join(format!("ee-story-page-{}", std::process::id()));
        let words = words();
        let (mut choice, over) = (Choice::default(), (folder.as_path(), &words));
        editing.press_story(Press::Type(1), &mut choice, over);
        choice.typing.as_mut().unwrap().1 = "Hold the farm.\nWait.".to_owned();
        editing.finish_story(&mut choice);
        assert_eq!(editing.story(1), "Hold the farm.\nWait.", "written when left");
        choice.files[0] = vec!["Belgium".to_owned()];
        editing.press_story(Press::Open(0), &mut choice, over);
        assert_eq!(choice.open, Some((0, 0)), "its list open");
        editing.press_story(Press::Choose(0, 1), &mut choice, over);
        assert_eq!((editing.story(6).as_str(), choice.open), ("Belgium", None));
        editing.press_story(Press::Choose(0, 0), &mut choice, over);
        assert_eq!(editing.story(6), "<NONE>");
        editing.press_story(Press::Export, &mut choice, over);
        assert!(choice.notice.take().is_some_and(|n| n.yes.is_none()), "no name, refused");
        choice.file = "Waterloo".to_owned();
        editing.press_story(Press::Import, &mut choice, over);
        assert!(choice.notice.take().is_some_and(|n| n.yes.is_none()), "no such file");
        editing.press_story(Press::Export, &mut choice, over);
        let file = folder.join("Waterloo.lcl");
        assert!(file.is_file(), "written without asking");
        assert_eq!(editing.localization(), "Waterloo.lcl", "its name kept");
        editing.press_story(Press::Export, &mut choice, over);
        let asked = choice.notice.take().and_then(|n| n.yes);
        assert_eq!(asked, Some(Question::Export(file.clone())), "asks to replace it");
        assert!(editing.set_story(1, "Other."));
        editing.press_story(Press::Import, &mut choice, over);
        let asked = choice.notice.take().and_then(|n| n.yes).expect("asks first");
        editing.answer_story(asked, &mut choice, &words);
        assert_eq!(editing.story(1), "Hold the farm.\nWait.", "the file's text");
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_file(copy);
    }
}
