//! The save screen over the scenario editor (`EESEASaveScenario::Execute` 0059a706): the same form
//! as a game's (`crate::saves`, form 3), over the scenarios in `data\Scenarios\` with the edited
//! one's name selected and in the box (`EEUIESLSaveScreen::ProcessEvent` 005d663f, `+0x13c` set:
//! `DAT_00919384`). Save refuses an empty name (0x271f) and asks before writing over a scenario
//! (0x2743, `EEUIESLESaveFile::ProcessEvent` 005d60cd); Delete asks 0x271d. The editor writes the
//! file the screen decides on.
//!
//! Load (`EESEELoadScenario::ProcessEvent` 0059f396) opens the load screen, form 4, over the same
//! folder (`data\Scenarios\`, as `+0x13c` is set in the editor), its Load choosing the line
//! selected and its Delete asking as the save screen's.

use crate::hud::Hud;
use crate::message_box::{MessageBox, Then, string};
use crate::saves::{self, Press, Screen};
use crate::session::Session;
use std::path::{Path, PathBuf};

/// The editor's Save: the name of the scenario being edited (`DAT_00919384`) and the screen
/// while it is open.
pub struct Saving {
    name: String,
    dialog: Option<Dialog>,
    /// The scenario the load screen chose, until the editor takes it.
    chosen: Option<PathBuf>,
}

/// What the editor asked for this frame: one of the two screens, or neither.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Asked {
    #[default]
    Nothing,
    Save,
    Load,
}

impl Saving {
    /// For the scenario at `path`.
    pub fn over(path: &str) -> Saving {
        let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned());
        let saving = Saving { name: stem.unwrap_or_default(), dialog: None, chosen: None };
        assert!(saving.dialog.is_none(), "not asked for yet");
        assert!(saving.name.len() <= path.len(), "a part of the path");
        saving
    }

    /// Whether a screen is open.
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// The scenario the load screen chose, if it has just done so.
    pub fn take_chosen(&mut self) -> Option<PathBuf> {
        let chosen = self.chosen.take();
        assert!(chosen.is_none() || self.dialog.is_none(), "the screen closed on it");
        chosen
    }

    /// A frame: a screen opens when one was `asked` for, and while it is open takes the events
    /// and keys, the editor behind it getting none. What it decides to write goes to `write`,
    /// the editor's own save; a failure is said over the screen, which stays.
    pub fn frame<'a>(
        &mut self,
        (root, asked): (&Path, Asked),
        input: crate::Input<'a>,
        write: &dyn Fn(&str) -> Result<String, String>,
    ) -> crate::Input<'a> {
        if asked != Asked::Nothing && self.dialog.is_none() {
            self.dialog = Dialog::open(root, &self.name, asked == Asked::Load);
            if self.dialog.is_none() {
                eprintln!("the save or load form could not be read");
            }
            return input;
        }
        let Some(dialog) = &mut self.dialog else { return input };
        match dialog.input(input.events) {
            Outcome::Open => {}
            Outcome::Closed => self.dialog = None,
            Outcome::Load(file) => (self.dialog, self.chosen) = (None, Some(file)),
            Outcome::Save(file) => {
                let made = file.parent().map_or(Ok(()), std::fs::create_dir_all);
                let target = file.to_string_lossy();
                match made.map_err(|e| format!("{target}: {e}")).and_then(|()| write(&target)) {
                    Ok(saved) => {
                        println!("saved {saved}");
                        self.name = Saving::over(&target).name;
                        self.dialog = None;
                    }
                    Err(error) => dialog.refuse(error),
                }
            }
        }
        crate::Input { events: &[], held: &[], ..input }
    }

    /// Draws the screen over the editor's frame, when it is open.
    pub fn draw(&self, size: (u32, u32), pixels: &mut [u32]) {
        if let Some(dialog) = &self.dialog {
            dialog.draw(size, pixels);
        }
        assert!(pixels.len() == (size.0 * size.1) as usize, "a whole frame");
    }
}

/// The screen open over the editor: its form, the list, and a session holding the name typed
/// and the message box, as a game's does.
struct Dialog {
    form: Hud,
    session: Session,
    root: PathBuf,
    /// Whether it is the load screen, which has no box to type in.
    loading: bool,
}

/// What a frame's input decided.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Outcome {
    /// The screen stays.
    Open,
    /// Cancel or Escape.
    Closed,
    /// Write the scenario here; the screen closes.
    Save(PathBuf),
    /// Edit the scenario here instead; the screen closes.
    Load(PathBuf),
}

impl Dialog {
    /// The screen over the scenarios below `root`, `current` the edited one's name, to load when
    /// `loading`; none when the form cannot be read.
    fn open(root: &Path, current: &str, loading: bool) -> Option<Dialog> {
        let number = if loading { saves::LOAD_FORM } else { saves::SAVE_FORM };
        let form = Hud::load(root, number).ok()?;
        let mut session = Session::new();
        session.open = Some(number);
        session.from_editor = true;
        let limit = form.text_box_limit().unwrap_or(saves::NAME_CHARACTERS_MAX);
        session.typing.set_limit(limit.min(saves::NAME_CHARACTERS_MAX));
        let page = form.list_page(crate::display::frame());
        let place = saves::place(true);
        let folder = root.join(place.folder);
        session.saves = Some(Screen::over((&folder, place.extensions), page, Some(current)));
        let mut dialog = Dialog { form, session, root: root.to_path_buf(), loading };
        dialog.name(current);
        assert!(dialog.session.saves.is_some(), "a list");
        assert!(dialog.session.message.is_none(), "nothing asked yet");
        Some(dialog)
    }

    fn folder(&self) -> PathBuf {
        let folder = self.root.join(saves::place(true).folder);
        assert!(folder.ends_with("Scenarios"), "the scenarios'");
        folder
    }

    /// Puts `name` in the box.
    fn name(&mut self, name: &str) {
        self.session.typing.clear();
        for c in name.chars() {
            self.session.typing.insert(c);
        }
        assert!(self.session.typing.text().len() <= saves::NAME_CHARACTERS_MAX as usize);
    }

    /// A frame's events on the screen, or on the message box over it.
    fn input(&mut self, events: &[platform::Event]) -> Outcome {
        let size = crate::display::frame();
        if let Some(shown) = self.session.message.clone() {
            let layout = shown.layout(size, 0);
            let button = events.iter().find_map(|e| match *e {
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                    #[allow(clippy::cast_precision_loss, reason = "pixels")]
                    let point = (x as f32, y as f32);
                    shown.button_at(&layout, point)
                }
                _ => None,
            });
            let Some(button) = button else { return Outcome::Open };
            self.session.message = None;
            return match shown.answer(button) {
                Then::Control(control) => self.press(control),
                Then::Close => Outcome::Open,
            };
        }
        if events.contains(&platform::Event::KeyDown(platform::KEY_ESCAPE)) {
            return Outcome::Closed;
        }
        if !self.loading {
            self.session.type_text(events);
        }
        let screen = self.session.saves.as_mut().expect("the list is open");
        let line = self.form.list_line_at(events, &screen.list, size);
        let chosen = line.filter(|l| screen.list.select(*l));
        if let Some(name) = chosen.and_then(|_| screen.selected().map(str::to_owned)) {
            self.name(&name);
        }
        self.form.track_press(events, size);
        let clicked = self.form.clicked(events, size);
        assert!(self.session.message.is_none(), "answered");
        clicked.map_or(Outcome::Open, |control| self.press(control))
    }

    /// A button of the screen, or a question's Yes.
    fn press(&mut self, control: u32) -> Outcome {
        let folder = self.folder();
        let strings = self.form.strings();
        match control {
            saves::SAVE_CANCEL | saves::LOAD_CANCEL => return Outcome::Closed,
            saves::LOAD_BUTTON => {
                let name = self.session.saves.as_ref().and_then(|s| s.selected());
                let file =
                    name.and_then(|n| saves::path_with(&folder, n, saves::SCENARIO_EXTENSION));
                if let Some(file) = file {
                    assert!(self.loading, "the load screen's button");
                    return Outcome::Load(file);
                }
            }
            saves::SAVE_DELETE | saves::LOAD_DELETE => {
                if self.session.saves.as_ref().is_some_and(|s| s.selected().is_some()) {
                    let yes = Then::Control(saves::DELETE_CONFIRMED);
                    self.session.message =
                        Some(MessageBox::question(strings, saves::DELETE_QUESTION, yes));
                }
            }
            saves::DELETE_CONFIRMED => {
                let screen = self.session.saves.as_mut().expect("the list is open");
                screen.delete_selected(&folder);
            }
            saves::SAVE_BUTTON | saves::OVERWRITE_CONFIRMED => {
                let typed: String = self.session.typing.text().iter().collect();
                match saves::press_save(&folder, &typed, saves::SCENARIO_EXTENSION) {
                    Press::NoName => {
                        let text = string(strings, saves::NO_NAME);
                        self.session.message = Some(MessageBox::message(strings, text, true));
                    }
                    Press::Exists(_) if control == saves::SAVE_BUTTON => {
                        let yes = Then::Control(saves::OVERWRITE_CONFIRMED);
                        self.session.message =
                            Some(MessageBox::question(strings, saves::OVERWRITE, yes));
                    }
                    Press::Exists(file) | Press::Write(file) => {
                        assert!(file.starts_with(&folder), "among the scenarios");
                        return Outcome::Save(file);
                    }
                }
            }
            _ => {}
        }
        assert!(self.session.open.is_some(), "the screen stays");
        Outcome::Open
    }

    /// Says why the scenario could not be written, over the screen.
    fn refuse(&mut self, why: String) {
        assert!(!why.is_empty(), "a reason");
        self.session.message = Some(MessageBox::message(self.form.strings(), why, true));
        assert!(self.session.message.is_some(), "shown");
    }

    /// Draws the screen, and the message box over it.
    fn draw(&self, (width, height): (u32, u32), pixels: &mut [u32]) {
        let mut canvas = view::interface::Canvas::new(pixels);
        self.form.draw(width, height, false, &mut canvas);
        let screen = self.session.saves.as_ref().expect("the list is open");
        let lines =
            self.form.draw_list((&screen.names, &screen.list), (width, height), &mut canvas);
        if !self.loading {
            let typed = (&self.session.typing, self.session.caret_on());
            self.form.draw_text_box(typed, (width, height), &mut canvas);
        }
        if let Some(shown) = &self.session.message {
            self.form.draw_message_box(shown, (width, height), &mut canvas);
        }
        assert!(lines as usize <= screen.names.len(), "a line a scenario at most");
        assert!(width > 0 && height > 0, "a frame");
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Dialog, Outcome, Saving};
    use crate::saves;

    /// The editor's frames around the screen: Save opens it under the scenario's name, the
    /// editor gets no events while it is open, a write that fails is said and keeps it, and
    /// Escape closes it. Skipped without the user's data.
    #[test]
    fn the_editor_waits_while_the_screen_is_open() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut saving = Saving::over("game/maps/Island.scn");
        let turns = || crate::hand::Turns::default();
        let keys = [platform::Event::Text('s')];
        let input = |events| crate::Input { held: &[1], mouse: (5, 5), events, turns: turns() };
        let never = |_: &str| -> Result<String, String> { panic!("nothing to write") };
        assert_eq!(saving.frame((&root, Asked::Nothing), input(&keys), &never).events.len(), 1);
        assert!(saving.dialog.is_none());
        saving.frame((&root, Asked::Save), input(&[]), &never);
        let dialog = saving.dialog.as_mut().expect("open");
        assert_eq!(dialog.session.typing.text().iter().collect::<String>(), "Island");
        // The scenarios are a folder of the test's own.
        let own = std::env::temp_dir().join(format!("ee-editor-saving-{}", std::process::id()));
        dialog.root.clone_from(&own);
        let left = saving.frame((&root, Asked::Nothing), input(&keys), &never);
        assert!(left.events.is_empty() && left.held.is_empty(), "the screen's keys");
        let dialog = saving.dialog.as_mut().unwrap();
        assert_eq!(dialog.session.typing.text().iter().collect::<String>(), "Islands");
        assert_eq!(
            dialog.press(saves::SAVE_BUTTON),
            Outcome::Save(dialog.folder().join("Islands.scn"))
        );
        dialog.refuse("no room".to_owned());
        let escape = [platform::Event::KeyDown(platform::KEY_ESCAPE)];
        saving.frame((&root, Asked::Nothing), input(&escape), &never);
        assert!(saving.dialog.is_some(), "the message first");
        saving.dialog.as_mut().unwrap().session.message = None;
        saving.frame((&root, Asked::Nothing), input(&escape), &never);
        assert!(saving.dialog.is_none(), "closed");
    }

    /// The editor's save screen: the edited scenario's name in the box, an empty name refused,
    /// a new name written among the scenarios, one that exists asked about first, and a click on
    /// a listed one naming it; drawn once over a frame. Skipped without the user's data.
    #[test]
    fn the_editor_saves_by_the_screen() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut dialog = Dialog::open(&root, "Island", false).expect("the save form");
        // The scenarios are a folder of the test's own.
        let own = std::env::temp_dir().join(format!("ee-editor-save-{}", std::process::id()));
        dialog.root.clone_from(&own);
        let folder = dialog.folder();
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(dialog.press(saves::SAVE_BUTTON), Outcome::Save(folder.join("Island.scn")));
        std::fs::write(folder.join("Island.scn"), b"x").unwrap();
        assert_eq!(dialog.press(saves::SAVE_BUTTON), Outcome::Open, "it asks first");
        assert!(dialog.session.message.take().is_some());
        let written = Outcome::Save(folder.join("Island.scn"));
        assert_eq!(dialog.press(saves::OVERWRITE_CONFIRMED), written);
        dialog.name("");
        assert_eq!(dialog.press(saves::SAVE_BUTTON), Outcome::Open);
        assert!(dialog.session.message.is_some(), "no name, refused");
        let size = crate::display::frame();
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        dialog.draw(size, &mut pixels);
        assert!(pixels.iter().any(|p| *p != 0), "drawn");
        dialog.session.message = None;
        let typed = [platform::Event::Text('d'), platform::Event::Text('e')];
        assert_eq!(dialog.input(&typed), Outcome::Open);
        assert_eq!(dialog.press(saves::SAVE_BUTTON), Outcome::Save(folder.join("de.scn")));
        assert_eq!(dialog.press(saves::SAVE_CANCEL), Outcome::Closed);
        let escape = [platform::Event::KeyDown(platform::KEY_ESCAPE)];
        assert_eq!(dialog.input(&escape), Outcome::Closed);
        std::fs::remove_dir_all(&own).unwrap();
    }

    /// The editor's load screen (0059f396): nothing chosen loads nothing, a listed scenario is the
    /// one to edit next, handed over once, and Cancel closes. Skipped without the user's data.
    #[test]
    fn the_editor_loads_by_the_screen() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut dialog = Dialog::open(&root, "", true).expect("the load form");
        let own = std::env::temp_dir().join(format!("ee-editor-load-{}", std::process::id()));
        dialog.root.clone_from(&own);
        let folder = dialog.folder();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Island.scn"), b"x").unwrap();
        let listed = |current| {
            let place = saves::place(true);
            saves::Screen::over((&folder, place.extensions), 5, current)
        };
        dialog.session.saves = Some(listed(Some("none")));
        assert_eq!(dialog.press(saves::LOAD_CANCEL), Outcome::Closed);
        dialog.session.saves = Some(listed(Some("Island")));
        let file = folder.join("Island.scn");
        assert_eq!(dialog.press(saves::LOAD_BUTTON), Outcome::Load(file.clone()));
        let mut saving = Saving::over("Other.scn");
        assert!(!saving.is_open() && saving.take_chosen().is_none());
        saving.chosen = Some(file.clone());
        assert_eq!((saving.take_chosen(), saving.take_chosen()), (Some(file), None));
        std::fs::remove_dir_all(&own).unwrap();
    }
}
