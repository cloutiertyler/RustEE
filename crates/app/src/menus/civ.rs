//! The Game Tools menu (form 9) and the Civilization Builder's forms (`notes/interface.md` 15):
//! the builder (7) with its naming (15), saving (16) and loading (17) dialogs over it, and the
//! predefined civilization chooser (35, `crate::predefined_civ`). The civilization and its files
//! are `crate::civ_builder`'s; this is the forms' behaviour.
//!
//! The Game Tools menu's Civilization Builder button (`EEUIEOpenCivBuilder`) opens the builder as
//! the scenario editor's mode does (`CivBuilderOpen` 00668967 with no player: the Save, Load
//! and Exit buttons shown, Accept Changes and the points left hidden, `EEUIECBShowOrHideButtons::
//! ProcessEvent` 00668c29 and `HidePoints` 00667082), so the points only count what is spent.

use super::Menus;
use crate::civ_builder::{self as civ, Builder, Catalog, Line};
use crate::hud::BONUS_LIST_TEXT;
use crate::interface_sounds::{CIV_MOVED, CIV_REFUSED};
use view::controls::{ListBox, TextBox};

/// The Game Tools menu's Civilization Builder button (the menu itself, its Campaign Editor
/// and its Return button are `crate::campaign_editor_screen`'s).
pub const CIVILIZATION_BUILDER: u32 = 2982;
use crate::campaign_editor_screen::TOOLS_FORM;

/// The answers to the questions the dialogs ask, the port's own numbers for a Yes
/// **[port]**: past every control position, as `crate::saves::OVERWRITE_CONFIRMED` is.
pub const OVERWRITE_CONFIRMED: u32 = 0x0002_0000 | civ::SAVE_OK;
pub const DELETE_CONFIRMED: u32 = 0x0002_0000 | civ::SAVE_DELETE;
pub const ACCEPT_CONFIRMED: u32 = 0x0002_0000 | civ::ACCEPT_BUTTON;
const _: () = assert!(OVERWRITE_CONFIRMED > 0xffff && DELETE_CONFIRMED > 0xffff);
const _: () = assert!(ACCEPT_CONFIRMED > 0xffff);

/// "You have not spent all your civilization points, are you sure you wish to save and exit?"
/// (`AskAccept` 0066903a).
pub const POINTS_LEFT_QUESTION: u32 = 0x7463;
/// "Custom Civilization", the name an unnamed civilization takes as it is accepted
/// (`CivBuilderAcceptChanges` 0066908d).
pub const CUSTOM_NAME: u32 = 0x771c;

/// What a game's builder knows of the game it is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InGame {
    pub mode: civ::Mode,
    /// The lists take no selection: the builder was open before (`DAT_0094351e`, the player's
    /// `+0xb45`, whose negation `CivBuilderFillUpgradeLists` 006670e8 gives both lists).
    pub locked: bool,
    /// The civilization may still change (slot `0xc`, 0066535e: with other people, while it is
    /// the default one; alone, while the game is not decided).
    pub editable: bool,
    /// More than one person plays (the communications object's `+0x2e`).
    pub multiplayer: bool,
}

/// How a game's builder closed (`CivBuilderClose` 00667d16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// Nothing is sent.
    Unchanged,
    /// The choices are applied.
    Accepted,
}

/// The forms the builder session shows over the main menu.
pub const FORMS: [i32; 5] =
    [TOOLS_FORM, civ::BUILDER_FORM, civ::NAME_FORM, civ::SAVE_FORM, civ::LOAD_FORM];

/// The builder session: the civilization, both lists and the dialogs' boxes.
#[derive(Debug)]
pub struct Session {
    pub builder: Builder,
    pub available: ListBox,
    pub bought: ListBox,
    available_lines: Vec<Line>,
    bought_lines: Vec<Line>,
    scrolling: [view::scroll::Scrolling; 2],
    /// The name box of the naming and saving dialogs.
    pub typing: TextBox,
    /// The civilization files the saving and loading dialogs list, and their list.
    pub files: Vec<String>,
    pub file_list: ListBox,
    /// The last click on the loading form's list: the line and when, for a double press
    /// (`crate::presses::BUTTON_DOUBLE_MILLISECONDS`).
    last_file_click: Option<(u32, u64)>,
    /// The bonus list (0 the available, 1 the bought) a press is held on, whose release over it
    /// moves the bonus the press selected.
    pressed_list: Option<usize>,
    /// The builder's sounds since the menus last took them (`crate::interface_sounds`).
    pub sounds: Vec<String>,
    /// The game the builder is over; none from the Game Tools menu.
    pub game: Option<InGame>,
    /// A game's builder closed.
    pub closed: Option<Closed>,
    /// A file was loaded, whose name stays (`DAT_0094351f`).
    loaded: bool,
    /// The scenario editor opened the builder (`DAT_0094351d`, `FUN_00668925`): Exit closes it
    /// back to the editor, which takes each file saved (`saved`) to the players using it
    /// (`CivBuilderWriteCivilizationFile_00668089`).
    pub editor: bool,
    /// The file the builder last wrote, until the editor takes it.
    pub saved: Option<std::path::PathBuf>,
}

/// What the Game Tools menu and its builder hold: the tables, and the session once opened.
#[derive(Debug, Default)]
pub struct Tools {
    pub catalog: Option<Catalog>,
    pub session: Option<Session>,
    /// The predefined civilization chooser, once opened (`crate::predefined_civ`).
    pub predefined: Option<crate::predefined_civ::Screen>,
    /// The custom campaigns screen, once opened.
    pub custom: Option<crate::custom_campaign::Screen>,
    /// The form a campaign screen's Back returns to.
    pub campaign_from: Option<i32>,
    /// A notice shown over the custom campaigns form closes the form behind it.
    pub close_after_notice: bool,
    /// The form the predefined chooser returns to, and the premade civilization it chose.
    pub predefined_from: i32,
    pub predefined_choice: Option<String>,
    /// The campaign editor's Scenario Editor button was pressed and its questions answered: the
    /// menus open the scenario editor.
    pub edit_requested: bool,
}

impl Session {
    fn new(catalog: &Catalog, builder: Builder, page: u32) -> Session {
        let mut made = Session {
            available_lines: Vec::new(),
            bought_lines: Vec::new(),
            available: ListBox::new(0, page),
            bought: ListBox::new(0, page),
            builder,
            scrolling: [view::scroll::Scrolling::default(); 2],
            typing: TextBox::new(civ::NAME_CHARACTERS_MAX, false),
            files: Vec::new(),
            file_list: ListBox::new(0, 1),
            last_file_click: None,
            pressed_list: None,
            sounds: Vec::new(),
            game: None,
            closed: None,
            loaded: false,
            editor: false,
            saved: None,
        };
        made.refresh(catalog);
        made
    }

    /// Makes both lists from the civilization, keeping each one's scroll and selection where
    /// they still hold (`CivBuilderFillUpgradeLists` 006670e8).
    fn refresh(&mut self, catalog: &Catalog) {
        self.available_lines = self.builder.available(catalog);
        self.bought_lines = self.builder.bought_lines(catalog);
        self.available = rebuilt(&self.available, &self.available_lines);
        self.bought = rebuilt(&self.bought, &self.bought_lines);
        assert_eq!(self.available.count() as usize, self.available_lines.len(), "a line a line");
        assert_eq!(self.bought.count() as usize, self.bought_lines.len(), "a line a line");
    }

    /// The code of the bonus selected in a list, if a bonus is.
    fn selected_code(list: &ListBox, lines: &[Line]) -> Option<u16> {
        match lines.get(list.selected()? as usize)? {
            Line::Bonus { code } => Some(*code),
            Line::Heading { .. } => None,
        }
    }

    /// Moves the selected bonus between the lists (`CivBuilderMoveToBought` 00667af4 and
    /// `CivBuilderMoveToAvailable` 00667b45): a bonus in the available list is bought, one in
    /// the bought list returned. Returns whether one moved.
    fn move_selected(&mut self, catalog: &Catalog, from_available: bool) -> bool {
        // `BuyUpgrade` and `ReturnUpgrade` do nothing once the civilization may not change.
        if self.game.is_some_and(|g| !g.editable) {
            return false;
        }
        let (list, lines) = if from_available {
            (&self.available, &self.available_lines)
        } else {
            (&self.bought, &self.bought_lines)
        };
        let code = Session::selected_code(list, lines);
        let moved = code.is_some_and(|code| {
            if from_available {
                self.builder.buy(catalog, code)
            } else {
                self.builder.give_back(catalog, code)
            }
        });
        // A move plays the bought sound either way; a bonus that cannot be bought plays the
        // refusal (`BuyUpgrade` 00668ddc), and a click that names no bonus is silent.
        match (moved, code) {
            (true, _) => crate::interface_sounds::queue(&mut self.sounds, CIV_MOVED),
            (false, Some(_)) if from_available => {
                crate::interface_sounds::queue(&mut self.sounds, CIV_REFUSED);
            }
            (false, _) => {}
        }
        if moved {
            self.refresh(catalog);
            let (list, lines) = if from_available {
                (&mut self.available, &self.available_lines)
            } else {
                (&mut self.bought, &self.bought_lines)
            };
            // The selection stays where it was, off a heading.
            if let Some(at) = list.selected() {
                settle(list, lines, at, true);
            }
        }
        assert!(self.available.count() as usize == self.available_lines.len(), "refreshed");
        moved
    }

    /// The lines of the list `position`, for drawing: `(is a heading, words)`.
    fn rows(
        &self,
        catalog: &Catalog,
        strings: Option<&[u8]>,
        available: bool,
    ) -> Vec<(bool, [String; 3])> {
        let lines = if available { &self.available_lines } else { &self.bought_lines };
        let rows = self.builder.rows(catalog, lines, (strings, available));
        rows.into_iter().map(|r| (matches!(r.line, Line::Heading { .. }), r.text)).collect()
    }
}

/// `old`'s list over `lines`: its page, its scroll and its selection where they still hold.
fn rebuilt(old: &ListBox, lines: &[Line]) -> ListBox {
    let count = u32::try_from(lines.len()).unwrap_or(0).min((1 << 20) - 1);
    let mut made = ListBox::new(count, old.page());
    made.set_top(old.top());
    if let Some(selected) = old.selected() {
        made.select(selected.min(count.saturating_sub(1)));
    }
    assert_eq!(made.count(), count, "a line a line");
    made
}

/// Selects line `at` of `lines`, or the nearest bonus line in the direction of travel when it
/// is a heading (`EECBUIListBox::ChangeSelectionIndex` 00665ba2 moves a selection off the header
/// rows), the other way when there is none that way.
fn settle(list: &mut ListBox, lines: &[Line], at: u32, down: bool) {
    let bonus = |l: &u32| matches!(lines.get(*l as usize), Some(Line::Bonus { .. }));
    let count = u32::try_from(lines.len()).unwrap_or(0);
    let forward = (at..count).find(bonus);
    let backward = (0..=at.min(count.saturating_sub(1))).rev().find(bonus);
    let found = if down { forward.or(backward) } else { backward.or(forward) };
    if let Some(line) = found {
        list.select(line);
    }
    assert!(list.selected().is_none_or(|s| bonus(&s)), "a bonus selected");
}

/// A frame's Up and Down keys on a bonus list: the selection moves a bonus, over the headings.
fn bonus_keys(list: &mut ListBox, lines: &[Line], events: &[platform::Event]) {
    for event in events {
        let down = match *event {
            platform::Event::KeyDown(platform::KEY_DOWN) => true,
            platform::Event::KeyDown(platform::KEY_UP) => false,
            _ => continue,
        };
        let Some(selected) = list.selected() else {
            settle(list, lines, 0, true);
            continue;
        };
        let next = if down { selected + 1 } else { selected.saturating_sub(1) };
        if (down && next < list.count()) || (!down && selected > 0) {
            settle(list, lines, next, down);
        }
    }
    assert!(list.selected().is_none_or(|s| s < list.count()), "a line of the list");
}

/// Types a frame's characters into `typing`: characters in at the caret, Backspace and Delete,
/// Left and Right.
pub fn type_into(typing: &mut TextBox, events: &[platform::Event]) {
    for event in events {
        match *event {
            platform::Event::Text(c) => {
                typing.insert(c);
            }
            platform::Event::KeyDown(platform::KEY_BACKSPACE)
            | platform::Event::KeyRepeat(platform::KEY_BACKSPACE) => {
                typing.backspace();
            }
            platform::Event::KeyDown(platform::KEY_DELETE)
            | platform::Event::KeyRepeat(platform::KEY_DELETE) => {
                typing.delete();
            }
            platform::Event::KeyDown(platform::KEY_LEFT)
            | platform::Event::KeyRepeat(platform::KEY_LEFT) => typing.left(),
            platform::Event::KeyDown(platform::KEY_RIGHT)
            | platform::Event::KeyRepeat(platform::KEY_RIGHT) => typing.right(),
            _ => {}
        }
    }
    assert!(typing.text().len() <= typing.limit() as usize, "a bounded name");
}

impl Menus {
    /// The tables the builder lists are made from, with the session over them.
    fn civ(&mut self) -> Option<(&Catalog, &mut Session)> {
        let tools = &mut self.tools;
        Some((tools.catalog.as_ref()?, tools.session.as_mut()?))
    }

    /// The default name a new civilization has (string 0x7454, `ResetToStart` 006652de).
    fn default_name(&self) -> String {
        let strings = self.forms.get(&civ::BUILDER_FORM).and_then(crate::hud::Hud::strings);
        crate::message_box::string(strings, civ::DEFAULT_NAME)
    }

    /// The Game Tools menu's buttons, and the builder's and its dialogs': the form to show
    /// next. The scenario and campaign editors are opened elsewhere (`open_scenario_editor`).
    pub(super) fn tools_pressed(&mut self, control: u32) -> Option<i32> {
        let next = match (self.showing, control) {
            (_, OVERWRITE_CONFIRMED | DELETE_CONFIRMED) => self.confirmed(control),
            (civ::BUILDER_FORM, ACCEPT_CONFIRMED) => self.accept_changes(),
            (TOOLS_FORM, CIVILIZATION_BUILDER) => self.open_builder(),
            (civ::BUILDER_FORM, _) => self.builder_pressed(control),
            (civ::NAME_FORM, _) => self.name_pressed(control),
            (civ::SAVE_FORM, _) => self.save_pressed(control),
            (civ::LOAD_FORM, _) => self.load_pressed(control),
            _ => return None,
        };
        Some(next)
    }

    /// Opens the builder on a new civilization (`CivBuilderOpen` 00668967): the lists filled,
    /// the points left hidden.
    fn open_builder(&mut self) -> i32 {
        let builder = Builder::new(&self.default_name());
        self.open_builder_with(builder, None)
    }

    /// Opens the builder over a game (`CivBuilderBeginCreateCivilization` 00668d2d) on the
    /// person's civilization `held`; whether it opened.
    pub fn open_builder_in_game(&mut self, held: civ::Held, game: InGame) -> bool {
        let builder = Builder::in_game(held, &self.default_name());
        self.showing = self.open_builder_with(builder, Some(game));
        let open = self.showing == civ::BUILDER_FORM && self.tools.session.is_some();
        assert!(!open || self.tools.session.as_ref().is_some_and(|s| s.game == Some(game)));
        open
    }

    /// Opens the builder for the scenario editor's Civilization Builder button (0x11 of
    /// `CreateScenarioEditorMainButtons_0058e79a`): on a new civilization, as the Game Tools
    /// menu's (`CivBuilderOpen` 00668967 with no player), with the editor's flag set
    /// (`FUN_00668925`); whether it opened.
    pub fn open_builder_for_editor(&mut self) -> bool {
        self.showing = self.open_builder();
        let Some(session) = self.tools.session.as_mut() else { return false };
        session.editor = true;
        assert!(session.game.is_none(), "no game under the editor's builder");
        assert_eq!(self.showing, civ::BUILDER_FORM, "the builder shows");
        true
    }

    fn open_builder_with(&mut self, builder: Builder, game: Option<InGame>) -> i32 {
        let Some(catalog) = self.tools.catalog.as_ref() else { return self.showing };
        let size = crate::display::frame();
        let page = |form: &Self, position| {
            form.forms.get(&civ::BUILDER_FORM).map_or(1, |f| f.list_page_of(Some(position), size))
        };
        let (a, b) = (page(self, civ::AVAILABLE_LIST), page(self, civ::BOUGHT_LIST));
        let mut session = Session::new(catalog, builder, a.min(b));
        session.game = game;
        session.available = ListBox::new(session.available.count(), a);
        session.bought = ListBox::new(session.bought.count(), b);
        if let Some(form) = self.forms.get(&civ::BUILDER_FORM) {
            form.hide_captions(&game.map_or(civ::Mode::Tools, |g| g.mode).hidden());
        }
        self.tools.session = Some(session);
        assert!(self.tools.session.is_some(), "a session");
        civ::BUILDER_FORM
    }

    /// The builder's buttons: Save, Load, Exit, and the bonus lists' own clicks are the frame's.
    fn builder_pressed(&mut self, control: u32) -> i32 {
        match control {
            civ::EXIT_BUTTON if self.game_session().is_some() => self.close(Closed::Unchanged),
            civ::EXIT_BUTTON if self.tools.session.as_ref().is_some_and(|s| s.editor) => {
                self.close_for_editor()
            }
            civ::ACCEPT_BUTTON if self.game_session().is_some() => self.accept(),
            civ::EXIT_BUTTON => TOOLS_FORM,
            civ::LOAD_BUTTON => self.open_file_dialog(civ::LOAD_FORM),
            civ::SAVE_BUTTON => {
                let unnamed = self.tools.session.as_ref().is_some_and(|s| s.builder.unnamed);
                if unnamed {
                    self.open_name_dialog()
                } else {
                    self.open_file_dialog(civ::SAVE_FORM)
                }
            }
            civ::RENAME_BUTTON => self.open_name_dialog(),
            _ => self.showing,
        }
    }

    /// A game's builder session, if the builder is over one.
    fn game_session(&self) -> Option<(&Session, InGame)> {
        let session = self.tools.session.as_ref()?;
        session.game.map(|g| (session, g))
    }

    /// Accept Changes (`dbuicontrolevents` 60, 006656f1): with other people in the game and
    /// points left to spend, the question first; else at once.
    fn accept(&mut self) -> i32 {
        let Some((session, game)) = self.game_session() else { return self.showing };
        let left = session.builder.points_left().unwrap_or(0);
        if !game.multiplayer || !game.editable || left == 0 {
            return self.accept_changes();
        }
        let strings = self.forms.get(&civ::BUILDER_FORM).and_then(crate::hud::Hud::strings);
        let yes = crate::message_box::Then::Control(ACCEPT_CONFIRMED);
        let question = crate::message_box::MessageBox::question(strings, POINTS_LEFT_QUESTION, yes);
        self.messages.push(question);
        self.showing
    }

    /// `CivBuilderAcceptChanges` (0066908d): with something chosen that may still change, a
    /// civilization not named by a loaded file takes "Custom Civilization", and the choices are
    /// applied; else the builder just closes. A campaign's own name for it
    /// (`GetCampaignMapName` 00524e74) is the game's to put in its place.
    fn accept_changes(&mut self) -> i32 {
        let strings = self.forms.get(&civ::BUILDER_FORM).and_then(crate::hud::Hud::strings);
        let custom = crate::message_box::string(strings, CUSTOM_NAME);
        let Some(session) = self.tools.session.as_mut() else { return self.showing };
        let editable = session.game.is_some_and(|g| g.editable);
        if !editable || !session.builder.has_choices() {
            return self.close(Closed::Unchanged);
        }
        if !session.loaded {
            session.builder.rename(&custom);
        }
        self.close(Closed::Accepted)
    }

    /// `CivBuilderClose` (00667d16): the game over which the builder is takes it from here.
    fn close(&mut self, closed: Closed) -> i32 {
        if let Some(session) = self.tools.session.as_mut() {
            session.closed = Some(closed);
            assert!(session.game.is_some(), "a game's builder closes itself");
        }
        self.showing
    }

    /// Exit of the builder the scenario editor opened: it closes back to the editor
    /// (`EEUIFScenarioEditor`'s form shows again) **[likely: the Game Tools menu's Exit returns
    /// to that menu, and the editor's builder has no menu under it]**.
    fn close_for_editor(&mut self) -> i32 {
        if let Some(session) = self.tools.session.as_mut() {
            assert!(session.editor, "the editor's builder");
            assert!(session.game.is_none(), "no game under it");
            session.closed = Some(Closed::Unchanged);
        }
        self.showing
    }

    /// The naming form (`CivBuilderShowNameDialog` 0066749a): its box holds the civilization's
    /// name, selected so typing replaces it.
    fn open_name_dialog(&mut self) -> i32 {
        let limit = self.forms.get(&civ::NAME_FORM).and_then(crate::hud::Hud::text_box_limit);
        let Some((_, session)) = self.civ() else { return self.showing };
        session.typing = TextBox::new(limit.unwrap_or(civ::NAME_CHARACTERS_MAX), false);
        let name = session.builder.name.clone();
        for c in name.chars() {
            session.typing.insert(c);
        }
        civ::NAME_FORM
    }

    /// The saving and loading forms (`CivBuilderShowSaveDialog` 006675be and `ShowLoad`
    /// 00668cb2): the user's civilization files listed, the saving form's name box holding the
    /// last file name or the civilization's name.
    fn open_file_dialog(&mut self, form: i32) -> i32 {
        let limit = self.forms.get(&form).and_then(crate::hud::Hud::text_box_limit);
        let page = self.forms.get(&form).map_or(1, |f| f.list_page(crate::display::frame()));
        let folder = civ::folder(&self.root, crate::campaign_progress::PLAYER);
        let Some((_, session)) = self.civ() else { return self.showing };
        session.files = civ::names(&folder);
        let count = u32::try_from(session.files.len()).unwrap_or(0).min((1 << 20) - 1);
        session.file_list = ListBox::new(count, page);
        session.typing = TextBox::new(limit.unwrap_or(civ::NAME_CHARACTERS_MAX), false);
        if form == civ::SAVE_FORM {
            let last = session.builder.file_name.clone();
            for c in last.unwrap_or_else(|| session.builder.name.clone()).chars() {
                session.typing.insert(c);
            }
        }
        form
    }

    /// The naming form's OK (`EEUIECBAcceptChangeName::ProcessEvent` 00665518): an empty name
    /// changes nothing; a name goes on to the saving form. Cancel returns to the builder.
    fn name_pressed(&mut self, control: u32) -> i32 {
        match control {
            civ::NAME_CANCEL => civ::BUILDER_FORM,
            civ::NAME_OK => {
                let typed: String = self
                    .tools
                    .session
                    .as_ref()
                    .map_or_else(String::new, |s| s.typing.text().iter().collect());
                let Some((_, session)) = self.civ() else { return self.showing };
                if session.builder.rename(&typed) {
                    return self.open_file_dialog(civ::SAVE_FORM);
                }
                self.showing
            }
            _ => self.showing,
        }
    }

    /// The saving form (`EEUIECBAcceptSaveCivilization::ProcessEvent` 00665626): Save names a
    /// civilization still unnamed after its file, then writes it (`CivBuilderSaveAs` 0066743e).
    fn save_pressed(&mut self, control: u32) -> i32 {
        assert!(self.showing == civ::SAVE_FORM, "the save dialog's control");
        match control {
            civ::SAVE_CANCEL => civ::BUILDER_FORM,
            civ::SAVE_OK => self.save_now(false),
            civ::SAVE_DELETE => self.ask_delete(),
            _ => self.showing,
        }
    }

    fn save_now(&mut self, overwrite: bool) -> i32 {
        let typed: String = self
            .tools
            .session
            .as_ref()
            .map_or_else(String::new, |s| s.typing.text().iter().collect());
        let folder = civ::folder(&self.root, crate::campaign_progress::PLAYER);
        let Some(catalog) = self.tools.catalog.as_ref() else { return self.showing };
        let Some(session) = self.tools.session.as_mut() else { return self.showing };
        if session.builder.unnamed {
            session.builder.rename(&typed);
        }
        let result = civ::save(&session.builder, (catalog, &folder), &typed, overwrite);
        let file = typed.trim().to_owned();
        let strings = self.forms.get(&civ::SAVE_FORM).and_then(crate::hud::Hud::strings);
        match result {
            Ok(path) => {
                session.builder.file_name = Some(file);
                session.saved = Some(path);
                civ::BUILDER_FORM
            }
            Err(civ::Refusal::NoName) => {
                self.refuse(civ::SAVE_FORM, civ::NO_FILE_NAME);
                self.showing
            }
            Err(civ::Refusal::Reserved) => {
                let text =
                    crate::message_box::string(strings, civ::RESERVED_NAME).replace("%s", &file);
                self.messages.push(crate::message_box::MessageBox::message(strings, text, true));
                self.showing
            }
            Err(civ::Refusal::Exists) => {
                let yes = crate::message_box::Then::Control(OVERWRITE_CONFIRMED);
                self.messages.push(crate::message_box::MessageBox::question(
                    strings,
                    civ::OVERWRITE_QUESTION,
                    yes,
                ));
                self.showing
            }
            Err(civ::Refusal::Failed(id, error)) => {
                eprintln!("civilization: {error}");
                self.refuse(civ::SAVE_FORM, id);
                self.showing
            }
        }
    }

    /// Delete on the saving and loading forms (`CivBuilderAskDelete` 00668f57): the question
    /// (string 0x7456) first, with a file selected.
    fn ask_delete(&mut self) -> i32 {
        let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
        let selected =
            self.tools.session.as_ref().is_some_and(|s| s.file_list.selected().is_some());
        if selected {
            let yes = crate::message_box::Then::Control(DELETE_CONFIRMED);
            self.messages.push(crate::message_box::MessageBox::question(
                strings,
                civ::DELETE_QUESTION,
                yes,
            ));
        }
        self.showing
    }

    /// The loading form's buttons (`EEUIECBAcceptLoadCivilization::ProcessEvent` 00665587).
    fn load_pressed(&mut self, control: u32) -> i32 {
        assert!(self.showing == civ::LOAD_FORM, "the load dialog's control");
        match control {
            civ::LOAD_CANCEL => civ::BUILDER_FORM,
            civ::LOAD_DELETE => self.ask_delete(),
            civ::LOAD_OK => self.load_selected(),
            _ => self.showing,
        }
    }

    fn load_selected(&mut self) -> i32 {
        let folder = civ::folder(&self.root, crate::campaign_progress::PLAYER);
        let name = self.default_name();
        let Some(catalog) = self.tools.catalog.as_ref() else { return self.showing };
        let Some(session) = self.tools.session.as_mut() else { return self.showing };
        let Some(file) =
            session.file_list.selected().and_then(|l| session.files.get(l as usize)).cloned()
        else {
            return self.showing;
        };
        let path = folder.join(format!("{file}.{}", civ::EXTENSION));
        // In a game the file's codes are bought with the points the person has.
        let read = match session.game {
            Some(_) => civ::load_into(session.builder.clone(), catalog, &path),
            None => civ::load(catalog, &path, &name),
        };
        match read {
            Ok(loaded) => {
                session.loaded = true;
                session.builder = loaded;
                session.refresh(catalog);
                civ::BUILDER_FORM
            }
            Err(_) => {
                self.refuse(civ::LOAD_FORM, 0x1bf0);
                self.showing
            }
        }
    }

    /// A Yes to the overwrite or delete question.
    fn confirmed(&mut self, answer: u32) -> i32 {
        if answer == OVERWRITE_CONFIRMED {
            return self.save_now(true);
        }
        let folder = civ::folder(&self.root, crate::campaign_progress::PLAYER);
        let showing = self.showing;
        let Some((_, session)) = self.civ() else { return showing };
        let chosen =
            session.file_list.selected().and_then(|l| session.files.get(l as usize)).cloned();
        if let Some(file) = chosen {
            let path = folder.join(format!("{file}.{}", civ::EXTENSION));
            if let Err(error) = std::fs::remove_file(&path) {
                eprintln!("civilization: {}: {error}", path.display());
            }
            session.files = civ::names(&folder);
            let count = u32::try_from(session.files.len()).unwrap_or(0).min((1 << 20) - 1);
            session.file_list = ListBox::new(count, session.file_list.page());
        }
        showing
    }

    /// The form under the one showing, drawn first: the builder under its dialogs, and the play
    /// campaign form under the custom campaign chooser (each is a form pushed over the one
    /// before it).
    pub fn below(&self) -> Option<&crate::hud::Hud> {
        let under = match self.showing {
            civ::NAME_FORM | civ::SAVE_FORM | civ::LOAD_FORM => civ::BUILDER_FORM,
            super::CUSTOM_FORM => super::PLAY_CAMPAIGN_FORM,
            _ => return None,
        };
        self.forms.get(&under)
    }

    /// Draws what is under a dialog before it: the form, its captions, and for the builder its
    /// lists, with the dialog's place darkened so the lists do not show through its
    /// translucent fill **[guess: the original's dialog fill is not read]**.
    pub fn draw_below(&self, size: (u32, u32), pixels: &mut view::interface::Canvas<'_>) {
        let Some(below) = self.below() else { return };
        below.draw_over(size.0, size.1, (false, None), pixels);
        below.draw_captions_with(size, pixels, &[]);
        if self.showing != super::CUSTOM_FORM {
            self.draw_builder(below, size, pixels);
            if let Some(dialog) = self.forms.get(&self.showing) {
                for _ in 0..3 {
                    dialog.draw_backdrop(size, pixels);
                }
            }
        }
        assert!(self.tools.session.is_some() || self.showing == super::CUSTOM_FORM, "a session");
    }

    /// The builder's captions with its name and points, and its two lists.
    fn draw_builder(
        &self,
        form: &crate::hud::Hud,
        size: (u32, u32),
        pixels: &mut view::interface::Canvas<'_>,
    ) {
        let (Some(catalog), Some(session)) =
            (self.tools.catalog.as_ref(), self.tools.session.as_ref())
        else {
            return;
        };
        let strings = form.strings();
        let name = session.builder.name.as_str();
        form.draw_number((civ::NAME_LABEL, name, crate::hud::Align::Centre), size, pixels);
        let spent = session.builder.points_spent().to_string();
        form.draw_number((civ::SPENT_VALUE, &spent, crate::hud::Align::Centre), size, pixels);
        if let Some(left) = session.builder.points_left() {
            let left = left.max(0).to_string();
            let value = (civ::POINTS_LEFT_VALUE, left.as_str(), crate::hud::Align::Centre);
            form.draw_number(value, size, pixels);
        }
        for (position, list, available) in [
            (civ::AVAILABLE_LIST, &session.available, true),
            (civ::BOUGHT_LIST, &session.bought, false),
        ] {
            let rows = session.rows(catalog, strings, available);
            form.draw_bonus_list(position, (&rows, list, BONUS_LIST_TEXT), size, pixels);
        }
    }

    /// With the builder or one of its dialogs showing: a frame's clicks on the lists, the
    /// typing, and the drawing of what the form holds beyond its backgrounds and buttons.
    /// `(mouse, now)` are where the mouse is and the menus' clock in milliseconds.
    pub fn tools_frame(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut view::interface::Canvas<'_>,
    ) {
        self.name_frame(events, size, pixels);
        match self.showing {
            civ::BUILDER_FORM => self.builder_frame(events, (mouse, now), size, pixels),
            civ::NAME_FORM | civ::SAVE_FORM | civ::LOAD_FORM => {
                self.box_frame(events, now, size, pixels);
            }
            crate::predefined_civ::FORM => {
                self.predefined_frame(events, (mouse, now), size, pixels)
            }
            super::CUSTOM_FORM => self.custom_frame(events, (mouse, now), size, pixels),
            _ => {}
        }
    }

    fn builder_frame(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut view::interface::Canvas<'_>,
    ) {
        let Some(form) = self.forms.get(&civ::BUILDER_FORM) else { return };
        let Some(catalog) = self.tools.catalog.as_ref() else { return };
        let Some(session) = self.tools.session.as_mut() else { return };
        for (slot, position, available) in
            [(0, civ::AVAILABLE_LIST, true), (1, civ::BOUGHT_LIST, false)]
        {
            let (list, lines) = if available {
                (&mut session.available, &session.available_lines)
            } else {
                (&mut session.bought, &session.bought_lines)
            };
            let held = form.scroll_list_of(
                Some(position),
                (events, mouse, now),
                list,
                &mut session.scrolling[slot],
                size,
            );
            let locked = session.game.is_some_and(|g| g.locked);
            let clicked = if held || locked {
                None
            } else {
                form.list_line_of(Some(position), events, list, size)
            };
            // A click selects the line under the mouse on the press (`UIListBox::
            // MouseLButtonDown` 10014ff6) and its release raises the list's button-up event
            // (1008, `MouseLButtonUp` 1001508a, `ButtonUp` 10014fc7), which dbuicontrolevents
            // binds to "CB Upgrade purchased" (event 57) on the available list and "CB Upgrade
            // returned" (58) on the bought one: one click moves the selected bonus.
            if let Some(line) = clicked {
                let down = list.selected().is_none_or(|s| line >= s);
                settle(list, lines, line, down);
                session.pressed_list = Some(slot);
            }
            let released = events.iter().find_map(|e| match *e {
                platform::Event::MouseUp { button: platform::Button::Left, x, y } => Some((x, y)),
                _ => None,
            });
            if let Some((x, y)) = released.filter(|_| session.pressed_list == Some(slot)) {
                session.pressed_list = None;
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside = form.list_rect_of(position, size).is_some_and(|(r, _)| {
                    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
                });
                if inside {
                    session.move_selected(catalog, available);
                }
            }
        }
        let (list, lines) = (&mut session.available, &session.available_lines);
        if session.game.is_none_or(|g| !g.locked) {
            bonus_keys(list, lines, events);
        }
        self.draw_builder(self.forms.get(&civ::BUILDER_FORM).expect("loaded above"), size, pixels);
    }

    /// The naming, saving and loading forms: typing into the name box (Return in it takes the
    /// form's OK: `dbuicontrolevents` 54 and 119, trigger 1009), a click on a listed file (which
    /// names it in the saving form's box: event 52, the list's selection change 1003; a double
    /// press on the loading form's list loads it: event 120, trigger 1004), and the box and list
    /// drawn.
    fn box_frame(
        &mut self,
        events: &[platform::Event],
        now: u64,
        size: (u32, u32),
        pixels: &mut view::interface::Canvas<'_>,
    ) {
        let showing = self.showing;
        let Some(form) = self.forms.get(&showing) else { return };
        let Some(session) = self.tools.session.as_mut() else { return };
        let mut pressed = None;
        if showing != civ::LOAD_FORM {
            type_into(&mut session.typing, events);
            let confirm = if showing == civ::NAME_FORM { civ::NAME_OK } else { civ::SAVE_OK };
            if events.iter().any(|e| matches!(e, platform::Event::KeyDown(platform::KEY_RETURN))) {
                pressed = Some(confirm);
            }
        }
        if showing != civ::NAME_FORM {
            if let Some(line) = form.list_line_at(events, &session.file_list, size) {
                session.file_list.select(line);
                let double = session.last_file_click.is_some_and(|(l, t)| {
                    l == line
                        && now.saturating_sub(t)
                            < u64::from(crate::presses::BUTTON_DOUBLE_MILLISECONDS)
                });
                session.last_file_click = if double { None } else { Some((line, now)) };
                if double && showing == civ::LOAD_FORM {
                    pressed = Some(civ::LOAD_OK);
                }
                if showing == civ::SAVE_FORM {
                    if let Some(file) = session.files.get(line as usize).cloned() {
                        session.typing.clear();
                        file.chars().for_each(|c| {
                            session.typing.insert(c);
                        });
                    }
                }
            }
            let names = session.files.clone();
            form.draw_list((&names, &session.file_list), size, pixels);
        }
        form.draw_text_box((&session.typing, true), size, pixels);
        if let Some(control) = pressed {
            self.press(control);
        }
    }
}

#[cfg(test)]
mod lists_tests;
#[cfg(test)]
mod tests;
