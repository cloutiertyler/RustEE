//! The lobby's dialogs over its screens (`notes/neoee_host.md` 9, section "Dialogs"): the
//! confirmation (`OkCancelDialog.cfg`), the status and error box (`StatusDialog.cfg`), the
//! connecting dialog (`EELobbyConnectDialog.cfg`) and the file dialog
//! (`EELobbyFileDialog.cfg`), each built by the lobby's master script as a hidden top-level
//! container and shown here, centred on the screen, with the texts the lobby's code gives them.
//!
//! The original sizes a dialog from what it holds: `GenericDialog.cfg`'s `Size:` is the wider
//! of the close box's right edge and the content, plus the dialog back's side pads and 20, by
//! the content's height plus the separator's bottom, the back's top and bottom pads and 20. The
//! `Size:` is evaluated twice: the first time the close box is where the title row puts it, and
//! the second time `CloseButton,SameRight,this,-10-Back.RightPad` has put it 30 inside the width
//! the first pass gave, which is wider than the content, so a dialog is 30 wider than one pass
//! says. `original-lan-dissolve-confirm.png` shows exactly that: its buttons are 100 wide with
//! 20 between them, its box is 310 wide (220 + 40 + 20 + 30). The body label wraps in the
//! content area, 30 wider than the buttons.

use super::build::{Build, FontSpec, Value};
use super::lan::descendant;
use super::tree::{Id, Rect};

/// The gap the scripts leave between the body text and the buttons, and between the title bar
/// and the content (`Layout: OKButton,Below,BodyLabel,0,10`, `DialogComponent,Below,Sep,0,10`).
const GAP: i32 = 10;
/// The width the confirmation's buttons have at least (the screenshot's OK and Cancel are
/// 102 and 100 wide) **[likely]**.
const BUTTON_WIDTH_MIN: i32 = 100;
/// The width the body label wraps at when its height is first set, which the label keeps
/// (`Label::SetAdjustHeightToFitText` 006e5190 sets the height from the wrapped text's height
/// plus the label's vertical pads, which are 0, and only when asked): the screenshot's body is
/// 84 high, five lines of the text's 16.8, where at the final width it is two. Any width from
/// 72 to 95 wraps "Are you sure you want to dissolve the game?" in five lines in the
/// original's font **[inferred: the width at that moment is not read]**.
const BODY_FIRST_WRAP_WIDTH: i32 = 80;
/// The extra the dialog's `Size:` adds to its width and height (`GenericDialog.cfg`).
const MARGIN: i32 = 20;
/// The list's rows a connecting dialog or a file dialog shows at most.
pub const ROWS_MAX: usize = 256;

/// Which of the lobby's dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// OK and Cancel under a question.
    OkCancel,
    /// A message and one button.
    Status,
    /// The connecting dialog: a list of what is connected, and Cancel.
    Connect,
    /// The file dialog: a list of files, Delete, Load and Cancel.
    File,
    /// The Options page's Add button's dialog (`LANNameDialog.cfg`): an input box for a
    /// name over OK and Cancel.
    LanName,
    /// The Options page's Change button's dialog (`LANPortDialog.cfg`, "Specify Port..."): an
    /// input box for the broadcast port, two lines of instructions with the game's port, and
    /// OK and Cancel.
    LanPort,
    /// Host Game's dialog (`CreateGameDialog.cfg`, "Host Game..."): the game's name, its skill
    /// level, who may join (open, a password; invited or asked only on the Internet), the
    /// password, and Create Game and Cancel.
    CreateGame,
    /// Join Game on a protected game (`PasswordDialog.cfg`, "Enter Password..."): an input box
    /// over OK and Cancel, laid out as the name dialog's.
    Password,
    /// The Direct Connect page's Add (`DirectConnectDialog.cfg`, "Direct Connection
    /// Data..."): a name and an address over Add and Cancel.
    DirectConnect,
}

impl Kind {
    /// The top-level container the lobby's master script names it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::OkCancel => "OkCancelDialog",
            Kind::Status => "StatusDialog",
            Kind::Connect => "EELobbyConnectDialog",
            Kind::File => "EELobbyFileDialog",
            Kind::LanName => "LANNameDialog",
            Kind::LanPort => "LANPortDialog",
            Kind::CreateGame => "CreateGameDialog",
            Kind::Password => "PasswordDialog",
            Kind::DirectConnect => "DirectConnectDialog",
        }
    }
}

/// What a dialog is for, which says what its buttons do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Dissolve Game's "are you sure?": OK closes the game.
    Dissolve,
    /// A joiner's Leave Game's: OK leaves it.
    Leave,
    /// A message: any button dismisses it.
    Message,
    /// The connecting dialog after Start: Cancel leaves for the list.
    Connecting,
    /// A joiner waiting for the host's answer: Cancel gives up.
    Joining,
    /// The file dialog for a game type: a scenario's, or a saved game's.
    File { scenario: bool },
    /// Delete in the file dialog's "are you sure?" about this file: OK deletes it.
    DeleteFile(std::path::PathBuf),
    /// A name to add to the options page's list: OK takes the input box's text.
    AddName,
    /// A broadcast port for the options page: OK takes the input box's number.
    SetPort,
    /// A game to save on the Direct Connect page: Add takes its name and address.
    AddDirect,
    /// Host Game: Create Game hosts a game under the dialog's name.
    Host,
    /// The password of the game being joined: OK joins it with the box's text.
    Password,
    /// The game refused the password: once this message is read, it is asked for again.
    WrongPassword,
}

/// A dialog shown: its container, what it is, where it is on the screen.
#[derive(Clone, Debug)]
pub struct Modal {
    pub dialog: Id,
    pub kind: Kind,
    pub purpose: Purpose,
    pub rect: Rect,
}

/// What the person answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Cancel,
    Load,
    Delete,
}

/// The texts a dialog shows.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    pub title: String,
    pub body: String,
    /// The one button's text of a message (`OK`), or the connecting dialog's.
    pub button: String,
    /// The list's rows, for the connecting and file dialogs.
    pub rows: Vec<String>,
}

/// A resource string by key (`@Key`), from the lobby's scopes: the first scope that has it.
pub fn string(build: &Build<'_>, key: &str) -> String {
    let key = key.to_ascii_lowercase();
    let found = build.resources.values().find_map(|scope| match scope.get(&key) {
        Some(Value::Text(text)) => Some(text.clone()),
        _ => None,
    });
    found.unwrap_or_default()
}

/// A resource string by key in one named scope (a `Resource` block), for the keys the lobby's
/// code reads from a particular one: `StagingLogic` and `GameStagingLogic` both have
/// `KickedDetails`, with different texts.
pub fn scoped(build: &Build<'_>, scope: &str, key: &str) -> String {
    let found = build
        .resources
        .get(&scope.to_ascii_lowercase())
        .and_then(|table| table.get(&key.to_ascii_lowercase()));
    match found {
        Some(Value::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

/// An image's path by key in one named scope, as the lobby's code reads its icons
/// (`CodeImage:`); the images share their keys with strings (`PingFailed`).
pub fn image(build: &Build<'_>, scope: &str, key: &str) -> Option<String> {
    let table = build.resources.get(&scope.to_ascii_lowercase())?;
    let found = match table.get(&format!("image:{}", key.to_ascii_lowercase())) {
        Some(Value::Image(path)) => Some(path.clone()),
        _ => None,
    };
    assert!(!key.is_empty(), "a key");
    assert!(found.as_ref().is_none_or(|p| !p.is_empty()), "a path");
    found
}

/// A resource string by key as the component `from` sees it: its own scope first.
pub fn local(build: &Build<'_>, from: Id, key: &str) -> String {
    match build.lookup(from, key) {
        Some(Value::Text(text)) => text,
        _ => string(build, key),
    }
}

/// A dialog's part by name.
fn part(build: &Build<'_>, dialog: Id, name: &str) -> Option<Id> {
    descendant(&build.tree, dialog, name)
}

/// Sets a label's text and sizes it to the text, one line.
fn size_label(build: &mut Build<'_>, id: Id, text: &str) -> (i32, i32) {
    build.tree.node_mut(id).props.text = text.to_owned();
    let font = build.font(id, &build.tree.node(id).props.font);
    let size = (build.measure_width(&font, text), build.measure_height(&font));
    let rect = build.tree.node(id).rect;
    build.tree.resize(id, Rect { width: size.0, height: size.1, ..rect });
    assert!(size.1 >= 0, "a height");
    size
}

/// Sets a button's text and sizes it as the builder sizes a button of that text.
fn size_button(build: &mut Build<'_>, id: Id, text: &str) -> (i32, i32) {
    build.tree.node_mut(id).props.text = text.to_owned();
    let (width, height) = build.desired(id);
    let at_least = build.tree.node(id).props.at_least;
    let rect = build.tree.node(id).rect;
    let (width, height) = (width.max(at_least.0), height.max(at_least.1));
    build.tree.resize(id, Rect { width, height, ..rect });
    assert!(width >= 0 && height >= 0, "a size");
    (width, height)
}

/// Words laid into lines no wider than `width`.
pub fn wrap(build: &Build<'_>, font: &FontSpec, text: &str, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if !line.is_empty() && build.measure_width(font, &candidate) > width {
            lines.push(std::mem::take(&mut line));
            line = word.to_owned();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    assert!(lines.iter().all(|l| !l.is_empty()) || text.is_empty(), "no empty lines");
    assert!(lines.len() <= text.split(' ').count(), "a word a line at least");
    lines
}

/// Opens the dialog of `kind` with `texts` centred on a screen of `screen`, its parts sized
/// and laid out; the dialog's rectangle on the screen, or `None` if the scripts have no such
/// dialog.
pub fn open(build: &mut Build<'_>, kind: Kind, texts: &Texts, screen: (i32, i32)) -> Option<Modal> {
    let dialog = build.tree.child(build.root, kind.name())?;
    let title = part(build, dialog, "TitleLabel")?;
    let (title_width, title_height) = size_label(build, title, &texts.title);
    let content = match kind {
        Kind::OkCancel | Kind::Status => message_content(build, dialog, kind, texts)?,
        Kind::Connect | Kind::File => list_content(build, dialog, kind, texts)?,
        Kind::LanName => name_content(build, dialog, "LANNameInput")?,
        Kind::Password => name_content(build, dialog, "PasswordInput")?,
        Kind::LanPort => port_content(build, dialog, &texts.body)?,
        Kind::CreateGame => create_content(build, dialog)?,
        Kind::DirectConnect => direct_content(build, dialog)?,
    };
    let pads = build.skins.dialog_pads;
    let close = part(build, dialog, "CloseButton");
    let close_width = close.map_or(0, |c| build.tree.node(c).rect.width);
    let (pad_width, pad_height) = (pads[0] + pads[2], pads[1] + pads[3]);
    // The title row: the title at the back's left pad plus 10, then the close box 10 after it
    // (`GenericDialog.cfg`'s `CloseButton,SameTop Right,TitleLabel,10`), whose right edge the
    // dialog is at least as wide as.
    let close_right = 10 + pads[0] + title_width + 10 + close_width;
    // The first pass, then the second with the close box at the first pass's right edge less
    // 10 and the back's right pad.
    let first = close_right.max(content.0) + pad_width + MARGIN;
    let width = (first - 10 - pads[2]).max(content.0) + pad_width + MARGIN;
    let separator_bottom = 5 + pads[1] + title_height + 2;
    let height = content.1 + separator_bottom + pad_height + MARGIN;
    let rect = Rect { x: (screen.0 - width) / 2, y: (screen.1 - height) / 2, width, height };
    build.tree.resize(dialog, rect);
    build.tree.relayout(dialog);
    build.tree.settle();
    if kind == Kind::File {
        place_file_content(build, dialog);
    }
    if let Some(close) = close {
        let place = build.tree.node(close).rect;
        assert!(place.width >= 0, "a close box");
    }
    assert!(rect.width > 0 && rect.height > 0, "a dialog has a size");
    assert_eq!(build.tree.node(dialog).rect, rect, "sized as asked");
    Some(Modal { dialog, kind, purpose: Purpose::Message, rect })
}

/// The file dialog's parts in its content (`EELobbyFileDialog.cfg`): the help text at the
/// top, the list box centred under it, and Delete, Load and Cancel in a row under that, spaced
/// evenly (its `HorzSpaceEvenlyLayout`, which the layouts here do not run).
fn place_file_content(build: &mut Build<'_>, dialog: Id) {
    let Some(inner) = part(build, dialog, "DialogComponent") else { return };
    let width = build.tree.node(inner).rect.width;
    let at = |build: &Build<'_>, name: &str| {
        part(build, dialog, name).map(|id| (id, build.tree.node(id).rect))
    };
    let Some((boxed, box_rect)) = at(build, "ListBox") else { return };
    let help = at(build, "LoadGameHelpLabel");
    if let Some((help, help_rect)) = help {
        build.tree.resize(help, Rect { x: (width - help_rect.width) / 2, y: 0, ..help_rect });
    }
    let box_y = help.map_or(0, |h| h.1.height + GAP);
    build.tree.resize(boxed, Rect { x: (width - box_rect.width) / 2, y: box_y, ..box_rect });
    build.tree.settle();
    let buttons: Vec<(Id, Rect)> = ["DeleteButton", "LoadButton", "CancelButton"]
        .iter()
        .filter_map(|n| at(build, n))
        .collect();
    let total: i32 = buttons.iter().map(|b| b.1.width).sum();
    let space = (width - total) / i32::try_from(buttons.len() + 1).unwrap_or(1);
    let mut x = space;
    for (id, rect) in buttons {
        build.tree.resize(id, Rect { x, y: box_y + box_rect.height + GAP, ..rect });
        x += rect.width + space;
    }
    assert!(x <= width + space, "the buttons fit the row");
}

/// A question or a message: the body wrapped over the buttons; the content's size.
fn message_content(
    build: &mut Build<'_>,
    dialog: Id,
    kind: Kind,
    texts: &Texts,
) -> Option<(i32, i32)> {
    assert!(matches!(kind, Kind::OkCancel | Kind::Status), "a question or a message");
    let body =
        part(build, dialog, if kind == Kind::OkCancel { "BodyLabel" } else { "StatusLabel" })?;
    let cancel = part(build, dialog, "CancelButton")?;
    let cancel_text =
        if kind == Kind::OkCancel { string(build, "Cancel") } else { texts.button.clone() };
    let mut cancel_size = size_button(build, cancel, &cancel_text);
    let mut row = cancel_size.0.max(BUTTON_WIDTH_MIN);
    if kind == Kind::OkCancel {
        let ok = part(build, dialog, "OKButton")?;
        let ok_size = size_button(build, ok, &string(build, "OK"));
        let wide = ok_size.0.max(cancel_size.0).max(BUTTON_WIDTH_MIN);
        for (id, height) in [(ok, ok_size.1), (cancel, cancel_size.1)] {
            let rect = build.tree.node(id).rect;
            build.tree.resize(id, Rect { width: wide, height, ..rect });
        }
        row = wide * 2 + 20;
    } else {
        let rect = build.tree.node(cancel).rect;
        build.tree.resize(cancel, Rect { width: row, ..rect });
    }
    cancel_size.0 = row;
    let width = row;
    build.tree.node_mut(body).props.text.clone_from(&texts.body);
    let font = build.font(body, &build.tree.node(body).props.font);
    let lines = i32::try_from(wrap(build, &font, &texts.body, BODY_FIRST_WRAP_WIDTH).len())
        .unwrap_or(1)
        .max(1);
    let body_height = lines * build.measure_height(&font);
    let rect = build.tree.node(body).rect;
    build.tree.resize(body, Rect { width, height: body_height, ..rect });
    let inner = part(build, dialog, "DialogComponent")?;
    let height = body_height + GAP + cancel_size.1;
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width, height, ..place });
    assert!(width >= row && height >= cancel_size.1, "room for the buttons");
    Some((width, height))
}

/// The name dialog (`LANNameDialog.cfg`): the input box as wide as the dialog's content, OK
/// and Cancel under it 10 apart, centred; the content's size. The buttons are as wide as the
/// message dialogs' (100 at least) and the input box is their two and the gap wide
/// **[inferred: no screenshot of the dialog]**.
fn name_content(build: &mut Build<'_>, dialog: Id, input: &str) -> Option<(i32, i32)> {
    let input = part(build, dialog, input)?;
    let ok = part(build, dialog, "OkButton")?;
    let cancel = part(build, dialog, "CancelButton")?;
    let ok_size = size_button(build, ok, &string(build, "OK"));
    let cancel_size = size_button(build, cancel, &string(build, "Cancel"));
    let wide = ok_size.0.max(cancel_size.0).max(BUTTON_WIDTH_MIN);
    let high = ok_size.1.max(cancel_size.1);
    for id in [ok, cancel] {
        let rect = build.tree.node(id).rect;
        build.tree.resize(id, Rect { width: wide, height: high, ..rect });
    }
    let width = wide * 2 + 20;
    let input_height = build.desired(input).1;
    let rect = build.tree.node(input).rect;
    build.tree.resize(input, Rect { width, height: input_height, ..rect });
    let inner = part(build, dialog, "DialogComponent")?;
    let height = input_height + GAP + high;
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width, height, ..place });
    assert!(width > 0 && height > 0, "a content");
    Some((width, height))
}

/// The port dialog (`LANPortDialog.cfg`): "Broadcast Port: " and the input box on the first
/// row (the box grows to the content's right edge), the two instruction lines under it 10
/// down with the game's port after the second, and OK and Cancel 10 under that, 10 apart and
/// centred; the content's size. The buttons' widths are as the name dialog's **[inferred: no
/// screenshot of the dialog]**.
fn port_content(build: &mut Build<'_>, dialog: Id, game_port: &str) -> Option<(i32, i32)> {
    let input = part(build, dialog, "PortInput")?;
    let label = part(build, dialog, "PortLabel")?;
    let (first, second, game) = (
        part(build, dialog, "PortInstructions1")?,
        part(build, dialog, "PortInstructions2")?,
        part(build, dialog, "GamePortLabel")?,
    );
    let (ok, cancel) = (part(build, dialog, "OKButton")?, part(build, dialog, "CancelButton")?);
    let ok_size = size_button(build, ok, &string(build, "OK"));
    let cancel_size = size_button(build, cancel, &string(build, "Cancel"));
    let wide = ok_size.0.max(cancel_size.0).max(BUTTON_WIDTH_MIN);
    let high = ok_size.1.max(cancel_size.1);
    let label_text = string(build, "BroadcastPort");
    let label_size = size_label(build, label, &label_text);
    let first_text = string(build, "PortInstructions1");
    let first_size = size_label(build, first, &first_text);
    let second_text = string(build, "PortInstructions2");
    let second_size = size_label(build, second, &second_text);
    let game_size = size_label(build, game, game_port);
    let row_height = build.desired(input).1.max(label_size.1);
    let line = first_size.1.max(second_size.1).max(game_size.1);
    let width = first_size.0.max(second_size.0 + game_size.0).max(wide * 2 + 10);
    let at = |build: &Build<'_>, id: Id| build.tree.node(id).rect;
    let rect = Rect { x: 0, y: 0, width: label_size.0, height: row_height };
    build.tree.resize(label, rect);
    let rect =
        Rect { x: label_size.0 + 10, y: 0, width: width - label_size.0 - 10, height: row_height };
    build.tree.resize(input, rect);
    let first_y = row_height + 10;
    let rect = Rect { x: 0, y: first_y, ..at(build, first) };
    build.tree.resize(first, rect);
    let second_y = first_y + first_size.1;
    let rect = Rect { x: 0, y: second_y, ..at(build, second) };
    build.tree.resize(second, rect);
    let rect = Rect { x: second_size.0, y: second_y, ..at(build, game) };
    build.tree.resize(game, rect);
    let buttons_y = second_y + line + 10;
    let start = (width - (wide * 2 + 10)) / 2;
    assert!(start >= 0, "both buttons inside the content");
    for (id, x) in [(ok, start), (cancel, start + wide + 10)] {
        let rect = Rect { x, y: buttons_y, width: wide, height: high };
        build.tree.resize(id, rect);
    }
    let inner = part(build, dialog, "DialogComponent")?;
    let height = buttons_y + high;
    let rect = Rect { width, height, ..at(build, inner) };
    build.tree.resize(inner, rect);
    assert!(width > 0 && height > row_height, "a content");
    Some((width, height))
}

/// The Direct Connect dialog (`DirectConnectDialog.cfg`) by its script's layouts: "Name: "
/// over "Address: " (10 apart, each as high as its box), the boxes 10 past the wider of the
/// labels and as far as the content goes, then Add and Cancel 10 under, 10 apart and centred;
/// the content's size. The boxes are 100 wide at least, as an input box asks, and the buttons
/// as wide as the message dialogs' **[inferred: no screenshot of the dialog]**.
fn direct_content(build: &mut Build<'_>, dialog: Id) -> Option<(i32, i32)> {
    let named = |build: &Build<'_>, name: &str| part(build, dialog, name);
    let labels = [named(build, "NameLabel")?, named(build, "AddressLabel")?];
    let inputs = [named(build, "NameInput")?, named(build, "AddressInput")?];
    let (add, cancel) = (named(build, "AddButton")?, named(build, "CancelButton")?);
    let texts = ["Name", "Address"].map(|key| scoped(build, "DirectConnectDialog", key));
    let mut label_width = 0;
    for (label, text) in labels.iter().zip(texts) {
        label_width = label_width.max(size_label(build, *label, &text).0);
    }
    let add_size = size_button(build, add, &string(build, "Add"));
    let cancel_size = size_button(build, cancel, &string(build, "Cancel"));
    let wide = add_size.0.max(cancel_size.0).max(BUTTON_WIDTH_MIN);
    let high = add_size.1.max(cancel_size.1);
    let (input_width, row) = build.desired(inputs[0]);
    let width = (label_width + 10 + input_width.max(100)).max(wide * 2 + 10);
    for (at, (label, input)) in (0..).zip(labels.into_iter().zip(inputs)) {
        let y = at * (row + 10);
        build.tree.resize(label, Rect { x: 0, y, width: label_width, height: row });
        let x = label_width + 10;
        build.tree.resize(input, Rect { x, y, width: width - x, height: row });
    }
    let buttons_y = 2 * row + 20;
    let start = (width - (wide * 2 + 10)) / 2;
    assert!(start >= 0, "both buttons inside the content");
    for (id, x) in [(add, start), (cancel, start + wide + 10)] {
        build.tree.resize(id, Rect { x, y: buttons_y, width: wide, height: high });
    }
    let inner = part(build, dialog, "DialogComponent")?;
    let height = buttons_y + high;
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width, height, ..place });
    assert!(width > 0 && height > buttons_y, "a content");
    Some((width, height))
}

/// The skill levels Host Game's combo lists, in its order (`CreateGameDialog.cfg`'s
/// `TextItem`); the chosen one is the game's level, 0 to 4 (`FUN_007e1990`).
pub const SKILL_KEYS: [&str; 5] = ["Open", "Novice", "Intermediate", "Advanced", "Expert"];

/// Host Game's dialog (`CreateGameDialog.cfg`): its texts from the lobby's strings, its parts
/// sized, and the script's own layouts run on a content as wide as its widest row; the
/// content's size. On a LAN only the first two radio buttons show (`FUN_007e1920` shows
/// Invite Only and Ask To Join for the Internet's mode 2 alone), and the password's label and
/// box only while Password Protect is checked (`FUN_007e1b30`), though their row keeps its room
/// as the script lays it out. The input boxes are 100 wide at least, as an input box asks
/// (`InputBox::GetDesiredSize` 006e3630) **[inferred: no screenshot of the dialog]**.
fn create_content(build: &mut Build<'_>, dialog: Id) -> Option<(i32, i32)> {
    let own = |build: &Build<'_>, key: &str| scoped(build, "CreateGameDialog", key);
    let either = |build: &Build<'_>, key: &str| {
        let text = own(build, key);
        if text.is_empty() { string(build, key) } else { text }
    };
    let texts = [
        ("GameNameLabel", either(build, "GameName")),
        ("SkillLabel", either(build, "SkillLevel")),
        ("PasswordLabel", either(build, "Password")),
    ];
    let mut label_width = 0;
    let mut password_label_width = 0;
    for (name, text) in texts {
        let id = part(build, dialog, name)?;
        let (width, _) = size_label(build, id, &text);
        if name == "PasswordLabel" {
            password_label_width = width;
        } else {
            label_width = label_width.max(width);
        }
    }
    // `SameWidthLayout: GameNameLabel, SkillLabel`.
    for name in ["GameNameLabel", "SkillLabel"] {
        let id = part(build, dialog, name)?;
        let rect = build.tree.node(id).rect;
        build.tree.resize(id, Rect { width: label_width, ..rect });
    }
    let radios = [
        ("OpenToAllRadio", "OpenToPublic", true),
        ("PasswordRadio", "PasswordProtect", true),
        ("InviteOnlyRadio", "InviteOnly", false),
        ("AskToJoinRadio", "AskToJoin", false),
    ];
    let mut radio_width = 0;
    for (name, key, shown) in radios {
        let id = part(build, dialog, name)?;
        build.tree.node_mut(id).props.text = either(build, key);
        build.tree.node_mut(id).props.visible = shown;
        let (width, height) = build.desired(id);
        let rect = build.tree.node(id).rect;
        build.tree.resize(id, Rect { width, height, ..rect });
        if shown {
            radio_width = radio_width.max(width);
        }
    }
    let combo = part(build, dialog, "SkillCombo")?;
    build.tree.node_mut(combo).props.items =
        SKILL_KEYS.iter().map(|key| either(build, key)).collect();
    let (combo_width, combo_height) = build.desired(combo);
    let rect = build.tree.node(combo).rect;
    build.tree.resize(combo, Rect { width: combo_width, height: combo_height, ..rect });
    let mut input_width = 0;
    for name in ["GameNameInput", "PasswordInput"] {
        let id = part(build, dialog, name)?;
        let (width, height) = build.desired(id);
        input_width = input_width.max(width);
        let rect = build.tree.node(id).rect;
        build.tree.resize(id, Rect { width, height, ..rect });
    }
    let create = part(build, dialog, "CreateButton")?;
    let cancel = part(build, dialog, "CancelButton")?;
    let create_size = size_button(build, create, &either(build, "CreateGame"));
    let cancel_size = size_button(build, cancel, &string(build, "Cancel"));
    let wide = create_size.0.max(cancel_size.0).max(BUTTON_WIDTH_MIN);
    let high = create_size.1.max(cancel_size.1);
    for id in [create, cancel] {
        let rect = build.tree.node(id).rect;
        build.tree.resize(id, Rect { width: wide, height: high, ..rect });
    }
    let width = (label_width + 10 + input_width.max(combo_width))
        .max(password_label_width + 10 + input_width)
        .max(radio_width)
        .max(wide * 2 + 5);
    let inner = part(build, dialog, "DialogComponent")?;
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width, height: place.height.max(1), ..place });
    build.tree.relayout(inner);
    build.tree.settle();
    let height = build.tree.node(create).rect.bottom();
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width, height, ..place });
    assert!(width >= wide * 2 + 5, "both buttons in a row");
    assert!(height >= high, "room for the buttons");
    Some((width, height))
}

/// Host Game's dialog after a change: the password's label and box show while Password
/// Protect is checked (`FUN_007e1b30`), and Create Game is enabled only with a name and, under
/// a password, a password (`FUN_007e1ad0`).
pub fn update_create(build: &mut Build<'_>, dialog: Id) {
    let checked = |build: &Build<'_>, name: &str| {
        part(build, dialog, name).is_some_and(|id| build.tree.node(id).props.checked)
    };
    let text = |build: &Build<'_>, name: &str| {
        part(build, dialog, name).map(|id| build.tree.node(id).props.text.clone())
    };
    let protected = checked(build, "PasswordRadio");
    for name in ["PasswordLabel", "PasswordInput"] {
        if let Some(id) = part(build, dialog, name) {
            build.tree.node_mut(id).props.visible = protected;
        }
    }
    let named = text(build, "GameNameInput").is_some_and(|t| !t.is_empty());
    let password = text(build, "PasswordInput").is_some_and(|t| !t.is_empty());
    let ready = named && (!protected || password);
    if let Some(create) = part(build, dialog, "CreateButton") {
        build.tree.node_mut(create).props.enabled = ready;
    }
    assert!(!ready || named, "a name to host under");
    assert!(!ready || !protected || password, "a password to ask for");
}

/// What Host Game's dialog says to host: the name, the skill level (0 to 4) and the password,
/// empty unless Password Protect is checked (`FUN_007e1990`).
pub fn create_terms(build: &Build<'_>, dialog: Id) -> Option<(String, u8, String)> {
    let node = |name: &str| part(build, dialog, name).map(|id| build.tree.node(id));
    let name = node("GameNameInput")?.props.text.clone();
    let selected = node("SkillCombo").map_or(0, |c| c.props.selected);
    let level = u8::try_from(selected).ok().filter(|&l| usize::from(l) < SKILL_KEYS.len());
    let protected = node("PasswordRadio").is_some_and(|r| r.props.checked);
    let password =
        if protected { node("PasswordInput").map(|i| i.props.text.clone()) } else { None };
    let terms = (name, level.unwrap_or(0), password.unwrap_or_default());
    assert!(usize::from(terms.1) < SKILL_KEYS.len(), "a level of the combo");
    assert!(protected || terms.2.is_empty(), "a password only where one is asked for");
    Some(terms)
}

/// A list over buttons: the list box's fixed size (`Size: 300,300` and `500,300`), the rows in
/// the list, the buttons under it; the content's size.
fn list_content(
    build: &mut Build<'_>,
    dialog: Id,
    kind: Kind,
    texts: &Texts,
) -> Option<(i32, i32)> {
    let list_name = if kind == Kind::Connect { "ConnectList" } else { "FileList" };
    let list = part(build, dialog, list_name)?;
    let boxed = part(build, dialog, "ListBox")?;
    build.tree.node_mut(list).props.rows =
        texts.rows.iter().take(ROWS_MAX).map(|r| vec![r.clone()]).collect();
    let cancel = part(build, dialog, "CancelButton")?;
    let cancel_text =
        if kind == Kind::Connect { texts.button.clone() } else { string(build, "Cancel") };
    let cancel_size = size_button(build, cancel, &cancel_text);
    let box_size = build.tree.node(boxed).rect;
    let mut height = box_size.height + GAP + cancel_size.1;
    if kind == Kind::File {
        for (name, key) in [("DeleteButton", "Delete"), ("LoadButton", "Load")] {
            let button = part(build, dialog, name)?;
            let text = local(build, dialog, key);
            size_button(build, button, &text);
        }
        // Base 1.13's file dialog has no help text; NeoEE's has one above the list.
        if let Some(help) = part(build, dialog, "LoadGameHelpLabel") {
            let font = build.font(help, &build.tree.node(help).props.font);
            let help_text = texts.body.clone();
            build.tree.node_mut(help).props.text.clone_from(&help_text);
            let width = box_size.width - 20;
            let lines = i32::try_from(wrap(build, &font, &help_text, width).len()).unwrap_or(1);
            let help_height = lines * build.measure_height(&font);
            let rect = build.tree.node(help).rect;
            build.tree.resize(help, Rect { width, height: help_height, ..rect });
            height += help_height + GAP;
        }
    }
    let inner = part(build, dialog, "DialogComponent")?;
    let place = build.tree.node(inner).rect;
    build.tree.resize(inner, Rect { width: box_size.width, height, ..place });
    assert!(box_size.width > 0, "a list box has a width");
    Some((box_size.width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of words wraps at the width and keeps every word, in order.
    #[test]
    fn words_wrap_without_losing_any() {
        struct Eight;
        impl super::super::build::Measure for Eight {
            fn width(&self, _: &FontSpec, text: &str) -> i32 {
                i32::try_from(text.chars().count()).unwrap_or(0) * 8
            }
            fn height(&self, _: &FontSpec) -> i32 {
                16
            }
            fn image_size(&self, _: &str) -> Option<(i32, i32)> {
                None
            }
        }
        struct None_;
        impl super::super::build::Files for None_ {
            fn read(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
        }
        let build = Build::new(&None_, &Eight);
        let font = FontSpec { face: "x".to_owned(), bold: false, italic: false, points: 9 };
        let lines = wrap(&build, &font, "Are you sure you want to dissolve the game?", 222);
        assert_eq!(lines, ["Are you sure you want to", "dissolve the game?"]);
        assert_eq!(lines.join(" "), "Are you sure you want to dissolve the game?");
        assert!(wrap(&build, &font, "", 100).is_empty());
    }

    /// For any text and width, wrapping keeps every non-space character in order, never leaves
    /// an empty line, and no line is wider than the width unless it is one word.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a test generator's numbers"
    )]
    fn wrapping_keeps_the_letters_and_the_width() {
        struct Eight;
        impl super::super::build::Measure for Eight {
            fn width(&self, _: &FontSpec, text: &str) -> i32 {
                i32::try_from(text.chars().count()).unwrap_or(0) * 8
            }
            fn height(&self, _: &FontSpec) -> i32 {
                16
            }
            fn image_size(&self, _: &str) -> Option<(i32, i32)> {
                None
            }
        }
        struct Nothing;
        impl super::super::build::Files for Nothing {
            fn read(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
        }
        let build = Build::new(&Nothing, &Eight);
        let font = FontSpec { face: "x".to_owned(), bold: false, italic: false, points: 9 };
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |limit: u64| {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 20) % limit
        };
        for _ in 0..2000 {
            let words = next(12);
            let text: String = (0..words)
                .map(|_| "x".repeat(next(14) as usize) + if next(5) == 0 { "  " } else { " " })
                .collect();
            let width = i32::try_from(next(300)).unwrap() - 20;
            let lines = wrap(&build, &font, &text, width);
            let kept: String = lines.concat().chars().filter(|c| *c != ' ').collect();
            let all: String = text.chars().filter(|c| *c != ' ').collect();
            assert_eq!(kept, all, "{text:?} at {width}");
            for line in &lines {
                assert!(!line.is_empty());
                let one_word = !line.trim().contains(' ');
                assert!(one_word || build.measure_width(&font, line) <= width, "{line:?} {width}");
            }
        }
    }
}
