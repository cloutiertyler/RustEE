//! The LAN screen's dialogs in play (`notes/neoee_host.md` 9, "Dialogs"): the questions
//! Dissolve
//! Game and Leave Game ask, the boxes that say why a game ended or refused a join, the
//! connecting dialog after Start, and the file dialog for a game type of a scenario or a saved
//! game. The dialogs themselves are the lobby's scripts' ([`super::super::dialogs`]); this is
//! what the screen puts in them and does with their answers.

use super::*;
use lockstep::original_room::{self, Connection, Sink};
use lockstep::original_won::Outbox;

/// Where saved games are, under the install (`EELobbyFileDialog::ListFiles` 006779db takes the
/// folder and the extension `.ees`, 008aa0d0).
pub(super) const SAVED_GAMES: &str = super::super::game::DOWNLOADS;
const SAVED_EXTENSION: &str = ".ees";
const SCENARIO_EXTENSION: &str = ".scn";
/// The port dialog's input box holds five characters (`LANPortDialog.cfg`, `MaxChars: 5`).
const PORT_CHARS_MAX: usize = 5;
/// Host Game's name box holds 80 characters and its password box 32
/// (`CreateGameDialog.cfg`'s `MaxChars`), as Join Game's does (`PasswordDialog.cfg`'s).
const CREATE_NAME_CHARS_MAX: usize = 80;
const CREATE_PASSWORD_CHARS_MAX: usize = 32;
/// The Direct Connect dialog's boxes (`DirectConnectDialog.cfg`'s `MaxChars`).
const DIRECT_NAME_CHARS_MAX: usize = 80;
const DIRECT_ADDRESS_CHARS_MAX: usize = 256;

impl LanSession {
    /// Shows a dialog of `kind` for `purpose`.
    pub(super) fn show_modal(&mut self, kind: Kind, purpose: Purpose, texts: &Texts) {
        let size = (self.canvas.width, self.canvas.height);
        if let Some(mut modal) = dialogs::open(&mut self.build, kind, texts, size) {
            modal.purpose = purpose;
            self.modal_input = Input::default();
            self.modal = Some(modal);
        }
        assert!(
            self.modal.is_some() || self.build.tree.child(self.build.root, kind.name()).is_none()
        );
    }

    /// Host Game: its dialog opens over the list (`FUN_007db590`), keeping what it held the
    /// last time in this visit to the lobby (it resets with `FUN_007e18c0(0)`, which leaves the
    /// texts, and only entering the lobby clears them, `FUN_007db290`), the name box focused.
    /// Pressed from a room, it asks to dissolve or leave that first (007dbde0, 007db590's first
    /// call); the original then goes on to the dialog, the port to the list **[port]**.
    pub(super) fn open_create_dialog(&mut self) {
        if matches!(self.network, Network::Hosting(_) | Network::Joined { .. }) {
            self.ask_to_leave();
            return;
        }
        let texts = Texts {
            title: dialogs::scoped(&self.build, "CreateGameDialog", "Title"),
            ..Texts::default()
        };
        self.show_modal(Kind::CreateGame, Purpose::Host, &texts);
        let Some(dialog) = self.modal.as_ref().map(|m| m.dialog) else {
            // Scripts with no such dialog: the game is named as before **[port]**.
            let game = format!("{}'s game", self.name);
            self.host_with(&game, 0, "");
            return;
        };
        assert!(!matches!(self.network, Network::Hosting(_)), "one game at a time");
        dialogs::update_create(&mut self.build, dialog);
        // `RequestFocus: true`: the name box has the keys as the dialog opens.
        self.modal_input.focus = descendant(&self.build.tree, dialog, "GameNameInput");
        assert!(self.modal.as_ref().is_some_and(|m| m.kind == Kind::CreateGame), "shown");
    }

    /// Join Game on a protected game asks for its password first, in an empty box (007cefae:
    /// 007e3730 clears it, 00744110 shows the dialog, 007e2d10 reads it).
    pub(super) fn open_password_dialog(&mut self) {
        assert!(self.joining.is_some(), "a game to join");
        let texts = Texts {
            title: dialogs::scoped(&self.build, "PasswordDialog", "Title"),
            ..Texts::default()
        };
        self.show_modal(Kind::Password, Purpose::Password, &texts);
        let input = self
            .modal
            .as_ref()
            .and_then(|m| descendant(&self.build.tree, m.dialog, "PasswordInput"));
        if let Some(input) = input {
            self.build.tree.node_mut(input).props.text.clear();
        }
        // `RequestFocus: true`: the box has the keys as the dialog opens.
        self.modal_input.focus = input;
    }

    /// A character typed into the password box (none: Backspace), held to its `MaxChars`.
    fn password_typed(&mut self, character: Option<char>) {
        let tree = &mut self.build.tree;
        let length = |tree: &Tree, focus: Option<Id>| {
            focus.map_or(0, |i| tree.node(i).props.text.chars().count())
        };
        match character {
            Some(character) if length(tree, self.modal_input.focus) < CREATE_PASSWORD_CHARS_MAX => {
                self.modal_input.typed(tree, character);
            }
            Some(_) => {}
            None => self.modal_input.erased(tree),
        }
        assert!(length(tree, self.modal_input.focus) <= CREATE_PASSWORD_CHARS_MAX, "bounded");
    }

    /// The Direct Connect page's Add: its dialog, both boxes empty and the name's focused
    /// (007cda50 clears them with 007e2ce0, `NameInput`'s `RequestFocus: true`).
    pub(super) fn open_direct_dialog(&mut self) {
        let texts = Texts {
            title: dialogs::scoped(&self.build, "DirectConnectDialog", "Title"),
            ..Texts::default()
        };
        self.show_modal(Kind::DirectConnect, Purpose::AddDirect, &texts);
        let Some(dialog) = self.modal.as_ref().map(|m| m.dialog) else { return };
        for name in ["NameInput", "AddressInput"] {
            if let Some(input) = descendant(&self.build.tree, dialog, name) {
                self.build.tree.node_mut(input).props.text.clear();
            }
        }
        self.modal_input.focus = descendant(&self.build.tree, dialog, "NameInput");
        assert!(self.modal.as_ref().is_some_and(|m| m.kind == Kind::DirectConnect), "shown");
        assert!(self.modal_input.focus.is_some(), "a box to type the name in");
    }

    /// A character typed into the Direct Connect dialog's focused box (none: Backspace).
    fn direct_typed(&mut self, modal: &Modal, character: Option<char>) {
        let tree = &mut self.build.tree;
        let focus = self.modal_input.focus;
        let name = descendant(tree, modal.dialog, "NameInput");
        let most = if focus == name { DIRECT_NAME_CHARS_MAX } else { DIRECT_ADDRESS_CHARS_MAX };
        let length = focus.map_or(0, |i| tree.node(i).props.text.chars().count());
        match character {
            Some(character) if length < most => self.modal_input.typed(tree, character),
            Some(_) => {}
            None => self.modal_input.erased(tree),
        }
        assert_eq!(modal.kind, Kind::DirectConnect, "its dialog");
        let length = focus.map_or(0, |i| tree.node(i).props.text.chars().count());
        assert!(length <= DIRECT_ADDRESS_CHARS_MAX, "bounded");
    }

    /// Whether Host Game's Create Game is enabled (`FUN_007e1ad0`).
    pub(super) fn create_is_enabled(&self, modal: &Modal) -> bool {
        let create = descendant(&self.build.tree, modal.dialog, "CreateButton");
        let enabled = create.is_some_and(|c| self.build.tree.node(c).props.enabled);
        assert_eq!(modal.kind, Kind::CreateGame, "Host Game's dialog");
        assert!(create.is_none_or(|c| c != modal.dialog), "a part of it");
        enabled
    }

    /// A character typed into Host Game's focused box (none: Backspace), held to the box's
    /// `MaxChars` (80 for the name, 32 for the password), then Create Game and the password's
    /// row follow it.
    fn create_typed(&mut self, modal: &Modal, character: Option<char>) {
        let tree = &mut self.build.tree;
        let focus = self.modal_input.focus;
        let password = descendant(tree, modal.dialog, "PasswordInput");
        assert_eq!(modal.kind, Kind::CreateGame, "Host Game's dialog");
        let most = if focus.is_some() && focus == password {
            CREATE_PASSWORD_CHARS_MAX
        } else {
            CREATE_NAME_CHARS_MAX
        };
        match character {
            Some(character) => {
                let length = focus.map_or(0, |i| tree.node(i).props.text.chars().count());
                if length < most {
                    self.modal_input.typed(tree, character);
                }
            }
            None => self.modal_input.erased(tree),
        }
        dialogs::update_create(&mut self.build, modal.dialog);
        let length = focus.map_or(0, |i| self.build.tree.node(i).props.text.chars().count());
        assert!(length <= CREATE_NAME_CHARS_MAX, "bounded");
    }

    /// A message box: a title, a text and an OK button.
    pub(super) fn message(&mut self, title: &str, body: &str) {
        let texts = Texts {
            title: title.to_owned(),
            body: body.to_owned(),
            button: dialogs::string(&self.build, "OK"),
            rows: Vec::new(),
        };
        self.show_modal(Kind::Status, Purpose::Message, &texts);
        assert!(self.modal.as_ref().is_none_or(|m| m.kind == Kind::Status), "the message shows");
    }

    /// A message box from the lobby's strings by key, both in one scope.
    pub(super) fn message_by_key(&mut self, scope: &str, title: &str, body: &str) {
        let (title, body) =
            (dialogs::scoped(&self.build, scope, title), dialogs::scoped(&self.build, scope, body));
        self.message(&title, &body);
    }

    /// Dissolve Game (the host) and Leave Game (a joiner) ask first.
    pub(super) fn ask_to_leave(&mut self) {
        let (purpose, title, body) = match &self.network {
            Network::Hosting(_) => (Purpose::Dissolve, "DissolveGame", "DissolveGameConfirm"),
            Network::Joined { .. } => (Purpose::Leave, "LeaveGame", "LeaveGameConfirm"),
            _ => return,
        };
        let texts = Texts {
            title: dialogs::string(&self.build, title),
            body: dialogs::string(&self.build, body),
            ..Texts::default()
        };
        self.show_modal(Kind::OkCancel, purpose, &texts);
    }

    /// The host dissolves the game: its joiners are told, and the screen goes back to the list.
    pub(super) fn dissolve(&mut self) {
        if let Network::Hosting(lobby) = &mut self.network {
            lobby.dissolve();
        }
        self.back_to_list("you dissolved the game");
    }

    /// The title and text of a refused join, read from the original's code. A join reply's
    /// status 2 shows `LobbyGameStatus`'s `InvalidPassword` and 3 shows `LANLogic`'s
    /// `RegisterTitle` over `InvalidSubnet` (`FUN_007cf2xx`, the LAN join's switch at 007cf300,
    /// jump table 007cf700); status 1 shows nothing. The room's status goes through the table at
    /// 00792ffc (2 `GameFull`, 3 `GameInProgress`, 4 `UnpackFailure`, 5 `NotInvited`, 6
    /// `CaptainRejectedYou`, 7 `InvalidPassword`, 8 `DuplicateName`) under `JoinGameErrorTitle`
    /// (007dbab5). Any other room status goes to Empire Earth's own table (006797a3): no slot of
    /// that name in the saved game, another version's string, another version's number, and
    /// `JoinResponse`'s `Unknown` for the rest.
    pub(super) fn refusal_texts(&self, status: u16, room: bool) -> Option<(String, String)> {
        let scoped = |scope: &str, key: &str| dialogs::scoped(&self.build, scope, key);
        let error = scoped("GameStagingLogic", "JoinGameErrorTitle");
        let status_key = match (room, status) {
            (true, 2) => Some("GameFull"),
            (true, 3) => Some("GameInProgress"),
            (true, 4) => Some("UnpackFailure"),
            (true, 5) => Some("NotInvited"),
            (true, 6) => Some("CaptainRejectedYou"),
            (true, 7) | (false, 2) => Some("InvalidPassword"),
            (true, 8) => Some("DuplicateName"),
            _ => None,
        };
        if let Some(key) = status_key {
            return Some((error, scoped("LobbyGameStatus", key)));
        }
        let own_key = match (room, status) {
            (true, original_room::JOIN_NOT_IN_SAVED_GAME) => Some("NotInSavedGame"),
            (true, original_room::JOIN_OTHER_VERSION) => Some("InvalidVersion"),
            (true, original_room::JOIN_OTHER_NUMBER) => Some("CorruptBinaries"),
            _ => None,
        };
        if let Some(key) = own_key {
            return Some((error, dialogs::string(&self.build, key)));
        }
        match (room, status) {
            (false, 3) => {
                Some((scoped("LANLogic", "RegisterTitle"), scoped("LANLogic", "InvalidSubnet")))
            }
            (false, 1) => None,
            _ => Some((error, scoped("JoinResponse", "Unknown"))),
        }
    }

    /// The pointer and keys while a dialog is shown: only it takes them.
    pub(super) fn modal_event(&mut self, event: &Event) {
        let Some(modal) = self.modal.clone() else { return };
        let at = |x: i32, y: i32| (x - modal.rect.x, y - modal.rect.y);
        let tree = &mut self.build.tree;
        let clicked = match *event {
            Event::MouseMoved { x, y } => {
                self.pointer = (x, y);
                self.modal_input.moved(tree, modal.dialog, at(x, y));
                None
            }
            Event::MouseDown { button: Button::Left, x, y } => {
                self.pointer = (x, y);
                let before = self.modal_input.focus;
                self.modal_input.pressed(tree, modal.dialog, at(x, y));
                // A press beside the boxes leaves the keys with the box that has them **[port]**.
                self.modal_input.focus = self.modal_input.focus.or(before);
                None
            }
            Event::MouseUp { button: Button::Left, x, y } => {
                self.pointer = (x, y);
                self.modal_input.released(tree, modal.dialog, at(x, y))
            }
            Event::Wheel { delta_y_thousandths, precise } => {
                let corner = (modal.rect.x, modal.rect.y);
                self.wheeled(modal.dialog, corner, (delta_y_thousandths, precise));
                return;
            }
            Event::KeyDown(KEY_ESCAPE) if modal.kind != Kind::Connect => {
                self.answered(&modal, Answer::Cancel);
                return;
            }
            Event::KeyDown(KEY_RETURN) => {
                let answer = match modal.kind {
                    Kind::OkCancel => Some(Answer::Ok),
                    Kind::Status => Some(Answer::Cancel),
                    Kind::File => Some(Answer::Load),
                    Kind::LanName | Kind::Password | Kind::DirectConnect => Some(Answer::Ok),
                    // Return is Create Game's, the default button, which waits for a name.
                    Kind::CreateGame => self.create_is_enabled(&modal).then_some(Answer::Ok),
                    // Return is the default button's, which waits for a good port.
                    Kind::LanPort => self.port_is_good().then_some(Answer::Ok),
                    Kind::Connect => None,
                };
                if let Some(answer) = answer {
                    self.answered(&modal, answer);
                }
                return;
            }
            Event::Text(character) if modal.kind == Kind::LanName => {
                self.modal_input.typed(tree, character);
                None
            }
            Event::Text(character) if modal.kind == Kind::CreateGame => {
                self.create_typed(&modal, Some(character));
                None
            }
            Event::Text(character) if modal.kind == Kind::DirectConnect => {
                self.direct_typed(&modal, Some(character));
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE)
                if modal.kind == Kind::DirectConnect =>
            {
                self.direct_typed(&modal, None);
                None
            }
            Event::Text(character) if modal.kind == Kind::Password => {
                self.password_typed(Some(character));
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE)
                if modal.kind == Kind::Password =>
            {
                self.password_typed(None);
                None
            }
            Event::Text(character) if modal.kind == Kind::LanPort => {
                // `PortInput`'s `MaxChars: 5`.
                let length = self.modal_input.focus.map_or(0, |i| tree.node(i).props.text.len());
                if length < PORT_CHARS_MAX {
                    self.modal_input.typed(tree, character);
                }
                self.check_port();
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE)
                if modal.kind == Kind::LanName =>
            {
                self.modal_input.erased(tree);
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE)
                if modal.kind == Kind::CreateGame =>
            {
                self.create_typed(&modal, None);
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE)
                if modal.kind == Kind::LanPort =>
            {
                self.modal_input.erased(tree);
                self.check_port();
                None
            }
            _ => None,
        };
        if clicked.is_some() {
            let click = crate::interface_sounds::LOBBY_CLICK.to_lowercase();
            crate::interface_sounds::queue(&mut self.sounds, &click);
        }
        if modal.kind == Kind::CreateGame && matches!(clicked, Some(Action::Toggled { .. })) {
            dialogs::update_create(&mut self.build, modal.dialog);
        }
        let chosen = matches!(clicked, Some(Action::Clicked(_)));
        if let Some(Action::Clicked(id)) = clicked {
            let name = self.build.tree.node(id).name.to_ascii_lowercase();
            match name.as_str() {
                "okbutton" | "createbutton" | "addbutton" => self.answered(&modal, Answer::Ok),
                "cancelbutton" | "closebutton" => self.answered(&modal, Answer::Cancel),
                "loadbutton" => self.answered(&modal, Answer::Load),
                "deletebutton" => self.answered(&modal, Answer::Delete),
                "filelist" => self.pick_file(&modal, id),
                _ => {}
            }
        }
        // An answer may ask the next question: a wrong password's message leads back to the
        // password (007cef92's loop), a game that could not be hosted to why.
        let same = self.modal.as_ref().is_some_and(|m| m.dialog == modal.dialog);
        assert!(chosen || same, "a dialog stays until it is answered");
    }

    /// A click on the file dialog's list: the file under the pointer is selected.
    pub(super) fn pick_file(&mut self, modal: &Modal, list: Id) {
        let place = screen_rect(&self.build.tree, modal.dialog, list);
        let font = self.build.font(list, &self.build.tree.node(list).props.font);
        let row_height = self.build.measure_height(&font) + 2;
        let point = (self.pointer.0 - modal.rect.x, self.pointer.1 - modal.rect.y);
        if scroll::bar_clicked(&mut self.build, list, place, point) {
            return;
        }
        let down = scroll::list_bar(&self.build, list, place).map_or(0, |b| b.offset);
        let row = (point.1 - place.y + down) / row_height.max(1);
        let count = i32::try_from(self.files.len()).unwrap_or(0);
        let chosen = if (0..count).contains(&row) { row } else { -1 };
        self.build.tree.node_mut(list).props.selected = chosen;
        let now = std::time::Instant::now();
        let before = self.file_clicked.replace((chosen, now));
        let double = before.is_some_and(|(row, at)| {
            row == chosen && now.saturating_duration_since(at) < crate::select::DOUBLE_CLICK
        });
        if double && chosen >= 0 {
            self.file_clicked = None;
            self.answered(modal, Answer::Load);
        }
        assert!(row_height > 0, "rows have height");
    }

    /// Delete in the file dialog asks first (00677d6c, "Delete File?"). The port offers it for
    /// the saved games alone: the scenarios it lists are the user's original files too, which
    /// it never deletes **[port]**.
    fn ask_to_delete(&mut self, selected: i32) {
        let file = usize::try_from(selected).ok().and_then(|i| self.files.get(i)).cloned();
        let Some(file) = file else { return };
        let text = |key: &str| dialogs::scoped(&self.build, "EELobbyFileDialog", key);
        let texts =
            Texts { title: text("DeleteTitle"), body: text("DeleteDetails"), ..Texts::default() };
        assert!(file.file_name().is_some(), "a listed file");
        self.show_modal(Kind::OkCancel, Purpose::DeleteFile(file), &texts);
        assert!(self.files.len() <= dialogs::ROWS_MAX, "bounded");
    }

    /// The question's answer: the file is deleted on OK, and the file dialog shows the rest
    /// either way, nothing selected.
    fn delete_file(&mut self, file: &std::path::Path, sure: bool) {
        assert!(self.files.iter().any(|f| f == file), "a listed file");
        let folders = [SAVED_GAMES, crate::saves::FOLDER];
        assert!(folders.iter().any(|f| file.starts_with(self.here.join(f))), "a saved game");
        if sure && let Err(error) = std::fs::remove_file(file) {
            self.note(&format!("could not delete {}: {error}", file.display()));
        }
        self.open_file_dialog(false);
    }

    /// What a dialog's answer does.
    pub(super) fn answered(&mut self, modal: &Modal, answer: Answer) {
        let selected = descendant(&self.build.tree, modal.dialog, "FileList")
            .map_or(-1, |l| self.build.tree.node(l).props.selected);
        match (&modal.purpose, answer) {
            (Purpose::Dissolve, Answer::Ok) => {
                self.modal = None;
                self.dissolve();
            }
            (Purpose::Leave, Answer::Ok) => {
                self.modal = None;
                self.leave("you left the game");
            }
            (Purpose::AddName, Answer::Ok) => {
                let text = descendant(&self.build.tree, modal.dialog, "LANNameInput")
                    .map(|i| self.build.tree.node(i).props.text.clone());
                self.modal = None;
                if let Some(text) = text {
                    self.add_name(&text);
                }
            }
            (Purpose::AddDirect, Answer::Ok) => {
                let text = |name: &str| {
                    descendant(&self.build.tree, modal.dialog, name)
                        .map(|i| self.build.tree.node(i).props.text.clone())
                };
                let entered = text("NameInput").zip(text("AddressInput"));
                self.modal = None;
                if let Some((name, address)) = entered {
                    self.add_direct(&name, &address);
                }
            }
            (Purpose::Host, Answer::Ok) => {
                let terms = dialogs::create_terms(&self.build, modal.dialog);
                if let Some((name, level, password)) =
                    terms.filter(|_| self.create_is_enabled(modal))
                {
                    self.modal = None;
                    self.host_with(&name, level, &password);
                }
            }
            (Purpose::Password, Answer::Ok) => {
                let text = descendant(&self.build.tree, modal.dialog, "PasswordInput")
                    .map(|i| self.build.tree.node(i).props.text.clone());
                self.modal = None;
                self.join_with(&text.unwrap_or_default());
            }
            (Purpose::WrongPassword, _) => {
                self.modal = None;
                self.open_password_dialog();
            }
            (Purpose::SetPort, Answer::Ok) => {
                let text = descendant(&self.build.tree, modal.dialog, "PortInput")
                    .map(|i| self.build.tree.node(i).props.text.clone());
                // A port out of range cannot be sent: OK waits for a good one.
                if let Some(port) = text.and_then(|t| self.good_port(&t)) {
                    self.modal = None;
                    self.set_broadcast_port(port);
                }
            }
            (Purpose::Connecting, Answer::Cancel) => {
                self.modal = None;
                self.stop_connecting();
            }
            (Purpose::Joining, Answer::Cancel) => {
                self.modal = None;
                self.back_to_list("you cancelled connecting");
            }
            (Purpose::File { .. }, Answer::Load) if selected < 0 => {}
            (Purpose::File { scenario }, Answer::Load) => {
                self.modal = None;
                let file = usize::try_from(selected).ok().and_then(|i| self.files.get(i).cloned());
                if let Some(file) = file {
                    self.choose_file(&file, *scenario);
                }
            }
            (Purpose::File { scenario: false }, Answer::Delete) => self.ask_to_delete(selected),
            (Purpose::DeleteFile(file), Answer::Ok) => self.delete_file(file, true),
            (Purpose::DeleteFile(file), Answer::Cancel) => self.delete_file(file, false),
            (Purpose::File { .. }, Answer::Cancel) => {
                self.modal = None;
                self.put_game_type_back();
            }
            (_, Answer::Cancel | Answer::Ok) => self.modal = None,
            _ => {}
        }
    }

    /// The files the file dialog lists: the user's scenarios, or saved games.
    fn list_files(&self, scenario: bool) -> Vec<std::path::PathBuf> {
        let (folders, extension): (Vec<std::path::PathBuf>, &str) = if scenario {
            (
                super::super::game::SCENARIO_FOLDERS.iter().map(|f| self.here.join(f)).collect(),
                SCENARIO_EXTENSION,
            )
        } else {
            // The port writes its saves beside its data, the install's folder holds what was
            // downloaded: a guest of the last game may host it from either.
            (
                vec![self.here.join(SAVED_GAMES), self.here.join(crate::saves::FOLDER)],
                SAVED_EXTENSION,
            )
        };
        let own = format!(".{}", crate::saves::EXTENSION);
        let listed = |name: &str| name.ends_with(extension) || (!scenario && name.ends_with(&own));
        let mut found: Vec<std::path::PathBuf> = folders
            .iter()
            .filter_map(|f| std::fs::read_dir(f).ok())
            .flat_map(|entries| entries.flatten().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| listed(&n.to_ascii_lowercase()))
            })
            .collect();
        // Of two of one name the latest written counts (a scenario's, the first folder's).
        let written = |p: &std::path::PathBuf| {
            let at = std::fs::metadata(p).and_then(|m| m.modified()).ok();
            std::cmp::Reverse(at.filter(|_| !scenario))
        };
        found.sort_by_key(|p| (p.file_name().map(|n| n.to_ascii_lowercase()), written(p)));
        found.dedup_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
        found.truncate(dialogs::ROWS_MAX);
        assert!(found.len() <= dialogs::ROWS_MAX, "bounded");
        found
    }

    /// The host picked "saved game" or "scenario" as the game type: the file dialog opens
    /// (`EELobbyFileDialog`, 0067b2b2).
    pub(super) fn open_file_dialog(&mut self, scenario: bool) {
        self.files = self.list_files(scenario);
        let rows = self
            .files
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_owned))
            .collect();
        let dialog = self.build.tree.child(self.build.root, Kind::File.name()).unwrap_or(0);
        let texts = Texts {
            title: dialogs::local(&self.build, dialog, "Title"),
            body: dialogs::local(&self.build, dialog, "LoadGameHelp").replace("\\n", " "),
            rows,
            ..Texts::default()
        };
        self.show_modal(Kind::File, Purpose::File { scenario }, &texts);
        if let Some(modal) = &self.modal
            && let Some(delete) = descendant(&self.build.tree, modal.dialog, "DeleteButton")
        {
            self.build.tree.node_mut(delete).props.enabled = !scenario;
        }
        assert!(self.files.len() <= dialogs::ROWS_MAX, "bounded");
    }

    /// The host cancelled the file dialog: the game type goes back to what the room had.
    fn put_game_type_back(&mut self) {
        let (panel, tree) = (&self.panel, &mut self.build.tree);
        if let Network::Hosting(lobby) = &mut self.network {
            let _ = lobby.control(|host, out| {
                host.with_room(|room, sink| panel.saved_game_chosen(tree, room, None, sink), out)
            });
        }
    }

    /// The host chose a game file: a scenario goes into the room as `cargo lan won-serve`
    /// puts one (its name, size and the header's last word), with its header's own options, which
    /// its game plays by; a saved game is [`LanSession::choose_saved_game`]'s.
    pub(super) fn choose_file(&mut self, path: &std::path::Path, scenario: bool) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        if !scenario {
            self.choose_saved_game(path);
            return;
        }
        let Some(file) = lobby_file(path) else {
            self.note(&format!("{name} is not a scenario the app can host"));
            self.put_game_type_back();
            return;
        };
        if self.seats_too_few(path) {
            self.put_game_type_back();
            return;
        }
        let port = self.serve_file(path);
        let mut file = file;
        file.port = port;
        if let Network::Hosting(lobby) = &mut self.network {
            let bytes = std::fs::read(path).unwrap_or_default();
            let parsed = scenario::Scenario::parse(&bytes).ok();
            let header = parsed.and_then(|p| scenario::header::read(p.header_bytes).ok());
            let own = header.as_ref().map(|h| files::saved_game_of(&h.options));
            let sent = lobby.control(|host, out| match &own {
                Some(own) => {
                    host.with_room(|room, sink| room.choose_scenario(own, file, sink), out)
                }
                None => host.choose_file(true, file, out),
            });
            if sent.is_err() {
                self.note("the room refused the scenario");
            } else {
                self.note(&format!("playing {name}"));
                self.chosen = Some(path.to_owned());
            }
        }
        assert!(!name.is_empty(), "a file has a name");
    }

    /// Whether the scenario at `path` has players for fewer people than sit in the room, and
    /// if so says how many it has. The original starts whatever the file holds and crashes on
    /// the person without a player (00526016), so the host is stopped when it chooses the file
    /// and again at Start **[port]**.
    pub(super) fn seats_too_few(&mut self, path: &std::path::Path) -> bool {
        let Network::Hosting(lobby) = &self.network else { return false };
        let (people, places) = (lobby.host.players(), super::super::game::places_of(path));
        let Some(places) = places.filter(|places| u16::from(*places) < people) else {
            return false;
        };
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let title = dialogs::scoped(&self.build, "EELobbyInterface", "LoadGameError");
        let said = format!("{name} has room for {places} of the {people} people here.");
        self.note(&said);
        self.message(&title, &said);
        assert!(places >= 1, "its first player is always a person's");
        true
    }

    /// The host chose a saved game (`LoadSelectedFile` 00677c4b, `EELobbyLoadSavedGame`
    /// 0067e901): a file whose header does not read says "Load Game Error" over "There was an
    /// error reading the file."; one that leaves a seated person out names them (the lobby's
    /// `PlayerNotInGame`); either way the game type goes back. Otherwise it is served and the
    /// room takes its players and options (`EELobbySetupSavedGame` 0067eb62).
    fn choose_saved_game(&mut self, path: &std::path::Path) {
        let bytes = std::fs::read(path).unwrap_or_default();
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(crate::saves::EXTENSION)) {
            self.choose_own_save(path, &bytes);
            return;
        }
        let parsed = scenario::Scenario::parse(&bytes).ok();
        let header = parsed.and_then(|p| scenario::header::read(p.header_bytes).ok());
        let (Some(header), Some(file), Network::Hosting(lobby)) =
            (header, lobby_file(path), &self.network)
        else {
            self.message_by_key("EELobbyInterface", "LoadGameError", "ErrorReadingFile");
            self.put_game_type_back();
            return;
        };
        let saved = files::saved_game_of(&header.options);
        let room = lobby.host.room();
        let names = seated_names(lobby);
        let seated: [&[u8]; 8] = core::array::from_fn(|slot| names[slot].as_slice());
        if let Err(refused) = room.check_saved_game(&saved, &seated) {
            let who = lan::narrow(&names[usize::from(refused.slot)]);
            let title = dialogs::scoped(&self.build, "EELobbyInterface", "LoadGameError");
            let body = dialogs::scoped(&self.build, "EELobbyInterface", "PlayerNotInGame");
            self.message(&title, &body.replace("<s1>", &who));
            self.put_game_type_back();
            return;
        }
        self.take_saved_game((path, file), &saved, &seated);
        assert!(names.len() == usize::from(room::SLOTS), "a name a slot");
    }

    /// The saved game at `path` goes into the room, served, with its players for the `seated`.
    fn take_saved_game(
        &mut self,
        (path, mut file): (&std::path::Path, room::GameFile),
        saved: &room::saved::SavedGame<'_>,
        seated: &[&[u8]; 8],
    ) {
        file.port = self.serve_file(path);
        let Network::Hosting(lobby) = &mut self.network else { return };
        let taken = lobby.control(|host, out| {
            host.with_room(|room, sink| room.load_saved_game(saved, seated, file, sink), out)
        });
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        match taken {
            Ok(Ok(())) => {
                self.chosen = Some(path.to_owned());
                self.note(&format!("playing the saved game {name}"));
            }
            _ => self.note("the room refused the saved game"),
        }
        assert!(!path.as_os_str().is_empty(), "a file");
        assert!(seated.len() == usize::from(room::SLOTS), "a name a slot");
    }

    /// The host chose a save in the port's own format (`crate::lan_saves`): the room takes its
    /// players and options as it takes a saved game's, a person it does not name in a missing
    /// one's place, and everyone reads that the original cannot open it. A save that cannot be
    /// resumed, or with fewer players than people here, is refused in plain words.
    fn choose_own_save(&mut self, path: &std::path::Path, bytes: &[u8]) {
        let Network::Hosting(lobby) = &self.network else { return };
        let names = seated_names(lobby);
        let people = people_of(&names);
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let table = crate::lan_saves::resumable(bytes).and_then(|table| {
            table.seated(&people).map_err(|who| {
                let places = table.settings.slots.iter().filter(|s| s.kind.person()).count();
                format!("it has {places} people, and {who} is one more")
            })
        });
        let (table, file) = match (table, lobby_file(path)) {
            (Ok(table), Some(file)) => (table, file),
            (Err(why), _) => return self.refuse_save(&name, &why),
            (Ok(_), None) => return self.refuse_save(&name, "its name cannot be sent"),
        };
        let bytes = table.name_bytes();
        let saved = table.room(&bytes);
        // As the saved players are named: the room finds each person's by it.
        let as_saved = names.each_ref().map(|name| saved_name(name));
        let seated: [&[u8]; 8] = core::array::from_fn(|slot| as_saved[slot].as_slice());
        self.take_saved_game((path, file), &saved, &seated);
        self.say("This save opens only in the new version of the game, not in NeoEE.");
        // `table` has the names of those here, so it misses the ones it still names.
        let missing = table.missing(&people).join(", ");
        if !missing.is_empty() {
            self.note(&format!("not here yet: {missing}"));
        }
        if let Some(twice) = table.repeated() {
            let order = "they take their places in the order they sit";
            self.note(&format!("more than one person is called {twice}: {order}"));
        }
        assert!(people.len() <= usize::from(room::SLOTS), "a person a slot");
        assert!(!name.is_empty(), "a listed file");
    }

    /// The host starts the port's own save it chose: who of its people is not here is said, as
    /// their side stays in the game with nobody playing it (`notes/neoee_host.md` 13.5).
    pub(super) fn say_who_is_missing(&mut self) {
        let Network::Hosting(lobby) = &self.network else { return };
        let Some(bytes) = self.chosen.as_ref().and_then(|path| std::fs::read(path).ok()) else {
            return;
        };
        let Ok((Some(table), _)) = crate::lan_saves::split(&bytes) else { return };
        let missing = table.missing(&people_of(&seated_names(lobby))).join(", ");
        if !missing.is_empty() {
            self.say(&format!("Starting without {missing}. Nobody plays their side."));
        }
        assert!(self.chosen.is_some(), "the file chosen");
        assert!(matches!(self.network, Network::Hosting(_)), "still the host");
    }

    /// The saved game `name` is not taken, `why` shown and the game type put back.
    fn refuse_save(&mut self, name: &str, why: &str) {
        let title = dialogs::scoped(&self.build, "EELobbyInterface", "LoadGameError");
        let said = format!("{name} cannot be played on: {why}.");
        self.note(&said);
        self.message(&title, &said);
        self.put_game_type_back();
        assert!(!why.is_empty(), "a reason");
        assert!(self.modal.is_some(), "shown");
    }

    /// The connecting dialog while the game connects after Start (`EELobbyConnectDialog::Run`
    /// 0067748c): a row a person, its icon the state it is in (a flashlight while it connects,
    /// a tick once it is in the game, a tombstone when it failed), and the button Cancel for
    /// the host, Leave Game for a joiner.
    pub(super) fn show_connecting(&mut self) {
        let Network::Connecting(connecting) = &self.network else { return };
        let (rows, host) = (connecting.rows(), connecting.hosts());
        let states: Vec<Connection> = rows.iter().map(|r| r.1).collect();
        // It ends by itself once everyone is in the game (`End` 00677687), and never opens for
        // a person alone.
        if states.iter().all(|s| *s == Connection::Connected) {
            self.modal = None;
            return;
        }
        let rows: Vec<String> = rows.into_iter().map(|r| r.0).collect();
        if self.modal.as_ref().is_none_or(|m| m.purpose != Purpose::Connecting) {
            let texts = Texts {
                title: dialogs::string(&self.build, "ConnectToGameTitle"),
                button: dialogs::string(&self.build, if host { "Cancel" } else { "LeaveGame" }),
                rows: rows.clone(),
                ..Texts::default()
            };
            self.show_modal(Kind::Connect, Purpose::Connecting, &texts);
        }
        let icons = states.iter().map(|state| {
            let (scope, key) = match state {
                Connection::Waiting => ("LobbyGlobal", "Searching"),
                Connection::Connected => ("GameUserListCtrl", "Ready"),
                Connection::Failed => ("ServerListCtrl", "PingFailed"),
            };
            dialogs::image(&self.build, scope, key)
        });
        let icons: Vec<Option<String>> = icons.collect();
        assert_eq!(icons.len(), rows.len(), "an icon a row");
        assert!(rows.len() <= usize::from(room::ROWS), "a row a seat");
        let list =
            self.modal.as_ref().and_then(|m| descendant(&self.build.tree, m.dialog, "ConnectList"));
        if let Some(list) = list {
            let props = &mut self.build.tree.node_mut(list).props;
            props.rows = rows.into_iter().map(|r| vec![r]).collect();
            props.row_icons = icons;
        }
    }

    /// While a joiner waits for the host's answer, the dialog says so.
    pub(super) fn show_joining(&mut self) {
        if self.modal.is_some() {
            return;
        }
        let texts = Texts {
            title: dialogs::string(&self.build, "ConnectToGameTitle"),
            body: dialogs::string(&self.build, "ConnectToGameDetails"),
            button: dialogs::string(&self.build, "Cancel"),
            rows: Vec::new(),
        };
        self.show_modal(Kind::Status, Purpose::Joining, &texts);
    }
}

/// Each slot's seated person's name (UTF-16), empty for a slot without one.
fn seated_names(lobby: &WonLobby) -> [Vec<u8>; room::SLOTS as usize] {
    let room = lobby.host.room();
    let names: [Vec<u8>; room::SLOTS as usize] = core::array::from_fn(|slot| {
        let slot = u8::try_from(slot).expect("eight slots");
        let client = room.slot(slot).map_or(0, |s| s.client);
        lobby.host.client(client).map(|(name, _)| name.to_vec()).unwrap_or_default()
    });
    assert!(names.iter().any(|n| !n.is_empty()), "the host at least");
    assert!(names.iter().all(|n| n.len() % 2 == 0), "whole units");
    names
}

/// The people in `names` (by slot, UTF-16), as a save's table seats them.
fn people_of(names: &[Vec<u8>; room::SLOTS as usize]) -> Vec<crate::lan_saves::Seated> {
    let people: Vec<crate::lan_saves::Seated> = (0u8..)
        .zip(names)
        .filter(|(_, name)| !name.is_empty())
        .map(|(slot, name)| (slot, lan::narrow(name)))
        .collect();
    assert!(!people.is_empty(), "the host at least");
    assert!(people.len() <= names.len(), "a person a slot");
    people
}

/// `name` (UTF-16) as the room reads it back from a saved player's one byte a character.
fn saved_name(name: &[u8]) -> Vec<u8> {
    let narrow: Vec<u8> =
        lan::narrow(name).chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect();
    let mut wide = [0u8; room::NAME_BYTES_MAX as usize];
    let length = room::saved::widen(&narrow, &mut wide);
    assert!(length <= wide.len(), "within the name's bytes");
    assert!(name.is_empty() == (length == 0), "a name for a name");
    wide[..length].to_vec()
}

/// A scenario as the room names it: its file name, size and the word the header ends with
/// (`EELobbyGetSavedGameInfo` 0067e829; `IsFileHere` 00678232 compares it).
pub(super) fn lobby_file(path: &std::path::Path) -> Option<room::GameFile> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&crate::lan_saves::MAGIC) {
        let size = u32::try_from(bytes.len()).ok()?;
        let name = lan::wide(path.file_name()?.to_str()?);
        return room::GameFile::new(&name, size, crate::lan_saves::checksum(&bytes), 0).ok();
    }
    let parsed = scenario::Scenario::parse(&bytes).ok()?;
    let header = parsed.header_bytes;
    let tail: [u8; 4] = header.get(header.len().checked_sub(4)?..)?.try_into().ok()?;
    let name = lan::wide(path.file_name()?.to_str()?);
    let size = u32::try_from(bytes.len()).ok()?;
    let file = room::GameFile::new(&name, size, u32::from_le_bytes(tail), room::FILE_TRANSFER_PORT)
        .ok()?;
    assert!(header.len() < bytes.len(), "the header lies inside the file");
    Some(file)
}

/// Keeps the trait imports used by the room's closures.
const _: fn(&mut dyn Sink, &mut dyn Outbox) = |_, _| {};

#[cfg(test)]
mod tests {
    use super::lobby_file;

    /// A scenario of the user's, damaged (a byte or several changed, cut anywhere, empty,
    /// noise), is read for the lobby as a game file or refused, never a panic; the undamaged
    /// one is a game file. Skips the damage without `game/parity.scn`.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn damaged_scenarios_are_refused_not_fatal() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folder = std::env::temp_dir().join(format!("ee-modals-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.scn");
        assert!(lobby_file(&folder.join("missing.scn")).is_none(), "no file");
        std::fs::write(&path, b"").unwrap();
        assert!(lobby_file(&path).is_none(), "empty");
        std::fs::write(&path, [0x55u8; 300]).unwrap();
        assert!(lobby_file(&path).is_none(), "noise");
        if let Ok(good) = std::fs::read(root.join("game/parity.scn")) {
            std::fs::write(&path, &good).unwrap();
            assert!(lobby_file(&path).is_some(), "the user's scenario");
            let mut state = 0x1234_5678_9abc_def1u64;
            let mut next = move |limit: u64| {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 20) % limit
            };
            for round in 0..60 {
                let mut bytes = good.clone();
                for _ in 0..1 + next(8) {
                    let at = next(bytes.len().min(4096) as u64) as usize;
                    bytes[at] = next(256) as u8;
                }
                if round % 3 == 0 {
                    bytes.truncate(next(bytes.len() as u64) as usize);
                }
                std::fs::write(&path, &bytes).unwrap();
                let _ = lobby_file(&path);
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
