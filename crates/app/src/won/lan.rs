//! The LAN screen in play (`notes/neoee_host.md` 9): the lobby's scripts built once from
//! the
//! user's install, NeoEE's dreXmod theme layered over its base when present, and the screen
//! driven by the person and the network. The game list is a browser's (`lan::browse`); Host
//! Game opens a hosted lobby (`lan::host::WonLobby` over `lockstep::original_won::LanHost`);
//! Join Game joins the selected game (`lan::join` over `lockstep::original_won_join::LanGuest`).
//! The room's tab then shows the room's real state through Empire Earth's own panel
//! (`won::room::RoomPanel`), its chat and its people, and the person's changes go to the room
//! as the original's controls send them.
//!
//! After Start the screen connects to the game over the original's protocol (`won::game`):
//! the host opens the game port and waits for everyone, a joiner joins its host's game; when
//! the host starts loading, the game to build is handed to the app ([`LanSession::take_started`]),
//! which builds the world and plays it (`won::playing`).

use super::build::{Build, FontSpec};
use super::dialogs::{self, Answer, Kind, Modal, Purpose, Texts};
use super::draw::{Art, Canvas, Painter};
use super::game::{Back, Connecting, GAME_PORT, Started};
use super::input::{Action, Input, screen_rect};
use super::lan_folders::Folders;
use super::options::Options;
use super::room::Follow;
use super::room::{Person, RoomPanel};
use super::scroll;
use super::tree::{Align, Id, NODES_MAX, Rect, Tree};
use lan::browse::{Browser, Listed};
use lan::host::WonLobby;
use lan::join;
use lockstep::original_room as room;
use lockstep::original_won::{JOIN_WRONG_PASSWORD, Notice as HostNotice};
use lockstep::original_won_join::{self as won_join, Claim, LanGuest, Notice, Phase};
use platform::{Button, Event, KEY_BACKSPACE, KEY_ESCAPE, KEY_RETURN};
use std::cell::RefCell;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};

mod chat;
mod direct;
mod files;
mod games;
mod header;
mod modals;
mod options_page;

/// The LAN screen's image among the recorder's snapshots: apart from the interface's own,
/// which are addresses and small numbers.
const LAN_SNAPSHOT: u64 = 0x574f_4e00_0000_0001;
/// The snapshot's versions, counted across every session: a recorder may still hold the image
/// a closed session drew, and a new session's drawing must not be taken for it.
static LAN_SNAPSHOT_VERSIONS: AtomicU64 = AtomicU64::new(0);
/// The chat lines the room keeps showing.
const CHAT_LINES_MAX: usize = 200;
/// The message of a join by address the host never answered (`EEClient::ShowConnectFailure`
/// 004afee1, reason 0).
const CONNECT_FAILED: u32 = 0x271c;
/// The sets of folders one process opens the lobby on, at most: the install's, and a test's.
const FOLDERS_MAX: usize = 8;
/// The room's map list when the user's scripts are not found **[port]**.
const GENERATORS_DEFAULT: u32 = 16;

/// Where the person is on the network.
#[derive(Debug)]
enum Network {
    /// Between two of the others, while sockets close and open.
    Idle,
    /// On the game list, browsing.
    Browsing(Box<Browser>),
    /// Hosting a game.
    Hosting(Box<WonLobby>),
    /// In a game another hosts, whose lobby is at `address`.
    Joined { lobby: Box<join::Lobby>, guest: Box<LanGuest<'static>>, address: SocketAddr },
    /// After Start: joining the game itself (`won::game`).
    Connecting(Box<Connecting>),
}

/// The components the session drives, found by name once.
#[derive(Clone, Copy, Debug, Default)]
struct Parts {
    tabs: Option<Id>,
    games: Option<Id>,
    join: Option<Id>,
    host: Option<Id>,
    refresh: Option<Id>,
    start: Option<Id>,
    leave: Option<Id>,
    send: Option<Id>,
    kick: Option<Id>,
    /// The top bar's Logout (`BackButton`, control id `ID_Logout`): back to the main menu.
    logout: Option<Id>,
    game_label: Option<Id>,
    summary: Option<Id>,
    chat_input: Option<Id>,
    chat_output: Option<Id>,
    team_input: Option<Id>,
    team_output: Option<Id>,
    team_send: Option<Id>,
    people: Option<Id>,
    room_tab: Option<usize>,
    list_tab: Option<usize>,
}

/// What the list says when macOS keeps the game off the local network (`lan::browse::Browser`'s
/// `refused`): no game is found and none hosted here is seen **[port]**.
const LAN_REFUSED: &str = "macOS is keeping Empire Earth off the local network, so games cannot be \
                           found or seen. Allow it in System Settings, Privacy & Security, Local \
                           Network, then start the game again.";

/// What the host's room says after [`UNHEARD`] with no sign of another computer **[port: the
/// original says nothing]**.
const NOBODY_HEARD: &str = "Nobody on the network has been heard from yet. If others cannot see \
                            this game, allow Empire Earth through this computer's firewall: the \
                            system may be asking in a window behind this one.";
/// How long a host waits before it says so.
const UNHEARD: std::time::Duration = std::time::Duration::from_secs(60);

/// The LAN screen and what it is connected to.
pub struct LanSession {
    build: Build<'static>,
    art: &'static Art<'static>,
    screen: Id,
    parts: Parts,
    panel: RoomPanel,
    input: Input,
    person: Person,
    name: String,
    generators: Vec<String>,
    network: Network,
    listed: Vec<Listed>,
    /// The game last joined or being joined, asked again when it refuses the password.
    joining: Option<Listed>,
    /// The list's open rows and their details.
    opened: games::Opened,
    /// Every game heard of: the header's filters and order make `listed` of them.
    heard: Vec<Listed>,
    header: header::Header,
    chat: Vec<String>,
    /// The Team Chat tab's lines.
    team_chat: Vec<String>,
    /// Who last whispered to this player, for `/r`.
    whisperer: Option<String>,
    colours: [u32; 16],
    /// The last pointer position, for a click's row in a list.
    pointer: (i32, i32),
    /// The list whose scroll bar's thumb the button holds, and how far below the thumb's top.
    held_thumb: Option<(Id, i32)>,
    /// The part of a horizontal scroll bar pressed, and the list control it belongs to.
    held_across: Option<(Id, scroll::Part)>,
    canvas: Canvas,
    /// The snapshot version of the drawing in `canvas` (0 before the first), for the recorder.
    version: u64,
    /// What the drawing in `canvas` was drawn from: a frame that finds the same draws nothing.
    drawn: Option<Look>,
    /// Where the user's files are.
    here: std::path::PathBuf,
    /// The game started, for the app to build and play.
    started: Option<Started>,
    /// The lobby of the host whose game this joiner is in, kept while it connects.
    host_lobby: Option<SocketAddr>,
    /// Logout was pressed with no game open: the app closes the screen.
    closed: bool,
    /// The game port the host opens (the original's, but any for tests).
    game_port: u16,
    /// The lobby's ports (the original's, but free ones for tests).
    ports: lan::Ports,
    /// The dialog over the screen, if one is shown, and its own pointer state.
    modal: Option<Modal>,
    modal_input: Input,
    /// The sounds the lobby's controls made since the app last took them (`take_sounds`).
    sounds: Vec<String>,
    /// The room as the lobby's event sounds last saw it, and when all-ready last sounded.
    heard_room: Option<crate::interface_sounds::Room>,
    ready_sounded: Option<std::time::Instant>,
    /// The files the file dialog lists, in its list's order, and the row last clicked and when,
    /// for a double click.
    file_clicked: Option<(i32, std::time::Instant)>,
    files: Vec<std::path::PathBuf>,
    /// The game's name as the room's label shows it (`Game: name`).
    game_name: String,
    /// What the lobby remembers (`won::options`), and the folder its file is kept under.
    options: Options,
    options_dir: Option<std::path::PathBuf>,
    option_parts: options_page::OptionParts,
    /// The host's file server while its room plays a file, and the port it opens (the
    /// original's `EEFileTransferPort`, but any for tests).
    serving: Option<lan::transfer::Server>,
    /// The file the host chose for its room: it plays that one, and a scenario's seats are
    /// counted again at Start.
    chosen: Option<std::path::PathBuf>,
    transfer_port: u16,
    /// A joiner's transfer of the room's file, the folder it goes to, and the clock its
    /// progress is paced by.
    fetch: Option<files::Fetch>,
    /// The room's map type that this computer cannot make, once the person has been told.
    missing_map: Option<String>,
    downloads: std::path::PathBuf,
    clock: std::time::Instant,
    /// Whether the person was told that the system keeps the game off the network.
    refusal_told: bool,
    /// Whether the person was told that their game files are not the known ones.
    files_told: bool,
    /// How long this room waits for a sign of anyone before it tells its host; none once told.
    unheard: Option<std::time::Duration>,
    /// The Direct Connect tab's page.
    direct: direct::Page,
}

impl std::fmt::Debug for LanSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanSession")
            .field("name", &self.name)
            .field("network", &self.network)
            .finish_non_exhaustive()
    }
}

/// The pointer's part of a look: component states, the open list and the open chooser.
type InputLook = (
    std::collections::BTreeMap<Id, super::skin::State>,
    Option<super::input::OpenList>,
    Option<super::input::Chooser>,
    Option<Id>,
);

/// What the screen's pixels were drawn from (`LanSession::draw`).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Look {
    size: (i32, i32),
    nodes: Vec<super::tree::Node>,
    bars: (bool, bool),
    input: InputLook,
    modal: Option<(Id, InputLook)>,
    /// The build's and the rule files' numbers.
    numbers: String,
}

impl Look {
    fn of(session: &LanSession) -> Look {
        let tree = &session.build.tree;
        let modal = session.modal.as_ref();
        let look = Look {
            size: (session.canvas.width, session.canvas.height),
            nodes: tree.nodes.clone(),
            bars: (tree.lower_bar_hidden, tree.banners_hidden),
            input: LanSession::input_look(&session.input),
            modal: modal.map(|m| (m.dialog, LanSession::input_look(&session.modal_input))),
            numbers: crate::fingerprint_shown::line(),
        };
        assert_eq!(look.nodes.len(), tree.nodes.len(), "every component");
        assert!(look.size.0 >= 1 && look.size.1 >= 1, "a canvas with pixels");
        look
    }

    /// Whether `session` would draw what this look drew, compared in place, cheapest first.
    fn holds(&self, session: &LanSession) -> bool {
        let tree = &session.build.tree;
        let modal = session.modal.as_ref();
        self.size == (session.canvas.width, session.canvas.height)
            && self.bars == (tree.lower_bar_hidden, tree.banners_hidden)
            && self.input == LanSession::input_look(&session.input)
            && self.modal == modal.map(|m| (m.dialog, LanSession::input_look(&session.modal_input)))
            && self.numbers == crate::fingerprint_shown::line()
            && self.nodes == tree.nodes
    }
}

thread_local! {
    /// What [`resources`] has made, for the life of the process: one entry for each set of
    /// folders opened, so one in play.
    static RESOURCES: RefCell<Vec<(&'static Folders, &'static Art<'static>)>> =
        const { RefCell::new(Vec::new()) };
}

/// `folders` and the art read from them, made once and lent to every session on the same
/// folders: the art keeps the images, fonts and stretched backgrounds it has read, so opening the
/// screen again keeps no more of them and reads none again. The lobby runs on one thread, which
/// is where they are kept.
fn resources(folders: Folders) -> (&'static Folders, &'static Art<'static>) {
    RESOURCES.with_borrow_mut(|made| {
        if let Some(kept) = made.iter().find(|(kept, _)| **kept == folders) {
            return *kept;
        }
        let files: &'static Folders = Box::leak(Box::new(folders));
        let art: &'static Art<'static> = Box::leak(Box::new(Art::new(files)));
        made.push((files, art));
        assert!(made.iter().filter(|(kept, _)| *kept == files).count() == 1, "made once");
        assert!(made.len() <= FOLDERS_MAX, "the install's folders, not one a session");
        (files, art)
    })
}

/// The first component named `name` below `root`, through the names each container declares
/// or maps.
pub fn descendant(tree: &Tree, root: Id, name: &str) -> Option<Id> {
    let mut queue = std::collections::VecDeque::from([root]);
    for _ in 0..NODES_MAX {
        let at = queue.pop_front()?;
        for (key, &id) in &tree.node(at).names {
            if key.eq_ignore_ascii_case(name) {
                return Some(id);
            }
            queue.push_back(id);
        }
    }
    None
}

impl LanSession {
    /// Builds the LAN screen at `size` for the person named `name`, from the folders found
    /// under `here`, and starts browsing.
    pub fn open(
        here: &std::path::Path,
        name: &str,
        size: (u32, u32),
    ) -> Result<LanSession, String> {
        LanSession::open_on(here, (name, size), lan::Ports::ORIGINAL)
    }

    /// [`LanSession::open`] browsing and hosting on `ports` (the original's, or a test's).
    pub fn open_on(
        here: &std::path::Path,
        (name, size): (&str, (u32, u32)),
        ports: lan::Ports,
    ) -> Result<LanSession, String> {
        let folders = Folders::find(here).ok_or("no WONLobby Resources under game/")?;
        LanSession::open_with(folders, here, (name, size), ports)
    }

    /// [`LanSession::open_on`] drawn from the scripts in `folders`.
    fn open_with(
        folders: Folders,
        here: &std::path::Path,
        (name, size): (&str, (u32, u32)),
        ports: lan::Ports,
    ) -> Result<LanSession, String> {
        let defines = folders.defines(size);
        let (files, art) = resources(folders);
        let mut build = Build::new(files, art);
        build.defines.extend(defines);
        build.run_file(files.master())?;
        let screen = build.tree.child(build.root, "LanScreen").ok_or("no LanScreen")?;
        let generators = generators(here);
        // The name last used is the one in the lobby's list, else the name given; a person who
        // has given none plays as "Unknown" and up to four digits (007477e0), so that two such
        // people do not meet under one name, which a host refuses.
        let given = !name.is_empty() && name != crate::registry_options::UNKNOWN;
        let fresh = options_page::fresh_name();
        let mut options = Options::load(here, if given { name } else { &fresh });
        if options.names.is_empty() && given {
            options.name = name.to_owned();
        }
        if options.name.is_empty() || options.name == crate::registry_options::UNKNOWN {
            options.name = fresh;
        }
        assert!(!options.name.is_empty(), "a name to play under");
        assert!(options.name != crate::registry_options::UNKNOWN, "one of the person's own");
        let name = options.name.clone();
        let name = name.as_str();
        let table = crate::skirmish::colour_table(here).unwrap_or_default();
        let mut session = LanSession {
            build,
            art,
            screen,
            parts: Parts::default(),
            panel: RoomPanel::default(),
            input: Input::default(),
            person: Person::default(),
            name: name.to_owned(),
            generators,
            network: Network::Browsing(Box::new(browser_on(ports.broadcast)?)),
            listed: Vec::new(),
            joining: None,
            opened: games::Opened::default(),
            heard: Vec::new(),
            header: header::Header::default(),
            chat: Vec::new(),
            team_chat: Vec::new(),
            whisperer: None,
            colours: super::room::player_colours(&table),
            pointer: (0, 0),
            held_thumb: None,
            held_across: None,
            canvas: Canvas::new(1, 1),
            version: 0,
            drawn: None,
            here: here.to_path_buf(),
            started: None,
            host_lobby: None,
            closed: false,
            game_port: GAME_PORT,
            ports,
            modal: None,
            modal_input: Input::default(),
            sounds: Vec::new(),
            heard_room: None,
            ready_sounded: None,
            files: Vec::new(),
            file_clicked: None,
            game_name: String::new(),
            options,
            options_dir: Some(here.to_path_buf()),
            option_parts: options_page::OptionParts::default(),
            serving: None,
            chosen: None,
            transfer_port: lockstep::original::TRANSFER_PORT,
            fetch: None,
            missing_map: None,
            downloads: here.join(modals::SAVED_GAMES),
            clock: std::time::Instant::now(),
            refusal_told: false,
            files_told: false,
            unheard: None,
            direct: direct::Page::default(),
        };
        session.find_parts();
        session.find_option_parts();
        session.fill_options();
        session.bind_header();
        session.resize(size);
        session.ask_every_direct();
        session.show_network();
        let first = session.default_tab_index().or(session.parts.list_tab);
        session.switch_tab(first);
        assert!(session.parts.tabs.is_some() || session.build.tree.nodes.len() > 1, "built");
        assert_eq!(session.build.tree.node(screen).name, "LanScreen", "the LAN screen");
        Ok(session)
    }

    fn find_parts(&mut self) {
        let tree = &self.build.tree;
        let find = |name: &str| descendant(tree, self.screen, name);
        let tabs = tree.child(self.screen, "TabCtrl");
        let page_index = |page: &str| {
            let tabs = tree.node(tabs?).props.tabs.clone();
            tabs.iter().position(|t| tree.node(t.1).name.eq_ignore_ascii_case(page))
        };
        // The LAN tab's `ServerListCtrl ServerList` maps its list area under the same name. The
        // Direct Connect tab has the same names, so the list's parts are looked for on the LAN
        // page alone (the first match could be the other page's).
        let list_tab = page_index("LanTab").or_else(|| page_index("MainLanTab"));
        let page = list_tab
            .and_then(|at| tabs.and_then(|t| tree.node(t).props.tabs.get(at).map(|t| t.1)))
            .unwrap_or(self.screen);
        let on_page = |name: &str| descendant(tree, page, name);
        let games = on_page("ServerList").map(|c| descendant(tree, c, "ServerList").unwrap_or(c));
        let team = find("TeamChat");
        let of_team = |name: &str| team.and_then(|t| descendant(tree, t, name));
        self.parts = Parts {
            tabs,
            games,
            join: on_page("JoinGameButton"),
            host: on_page("HostGameButton"),
            refresh: on_page("RefreshListButton"),
            start: find("StartGameButton"),
            leave: find("LeaveGameButton"),
            send: find("SendButton"),
            kick: find("KickButton"),
            logout: find("BackButton"),
            game_label: find("GameLabel").map(|l| descendant(tree, l, "Label").unwrap_or(l)),
            summary: on_page("ServerListSummary"),
            chat_input: find("ChatInput"),
            chat_output: find("ChatOutput"),
            team_input: of_team("ChatInput"),
            team_output: of_team("ChatOutput"),
            team_send: of_team("SendButton"),
            people: find("UserList"),
            room_tab: page_index("GameTab"),
            list_tab,
        };
        let options = find("GameOptions");
        if let Some(games) = games {
            remove_columns(&mut self.build.tree, games, &["Address", "Ping"]);
            // NeoEE's LAN list is wider in these two than the script's `AddColumn: Icon,40` and
            // `AddColumn: Skill,50`: the separators are at 96, 217, 3569 and 3719 on a 3840
            // wide screen whose list starts at 11 (`original-lan-list.png`), so 85 and 121;
            // the name has 4 less than the rest, and the players' column stands past the right
            // edge **[measured: the rule that widens them is not read]**.
            set_column_widths(&mut self.build.tree, games, &[("Icon", 85), ("Skill", 121)]);
            self.build.tree.node_mut(games).props.centred_column = Some(header::PLAYERS);
        }
        // The Direct Connect tab's list, with its own measured widths
        // (`original-lan-direct-connect.png`: separators at 140 and 299, the list starting at
        // 11).
        self.direct = direct::Page::find(&self.build.tree, tabs);
        if let Some(list) = self.direct.list {
            set_column_widths(&mut self.build.tree, list, &[("Icon", 129), ("Skill", 159)]);
            self.build.tree.node_mut(list).props.centred_column = None;
        }
        // A button sized by `FitText:` alone shows its first text, as the lobby's code sets it.
        let fallback = dialogs::string(&self.build, "RefreshList");
        for refresh in self.parts.refresh.into_iter().chain(self.direct.refresh) {
            let props = &mut self.build.tree.node_mut(refresh).props;
            if props.text.is_empty() {
                props.text = props.fit_text.first().cloned().unwrap_or_default();
            }
            if props.text.is_empty() {
                props.text.clone_from(&fallback);
            }
        }
        if let Some(options) = options {
            self.panel = RoomPanel::bind(&mut self.build.tree, options, &self.generators);
        }
        assert!(self.parts.tabs.is_none_or(|t| (t as usize) < self.build.tree.nodes.len()));
    }

    /// The Options page's values, as the lobby's options code sets them when the page is bound
    /// (007a9530 finds the checks and the address labels by name): the machine's LAN address
    /// in both address labels (the public one needs the Internet's answer, which a LAN game
    /// does not ask **[port]**), the broadcast port, and every check on, as NeoEE shows them
    /// (`original-lan-options.png`) **[likely: the options' defaults were not read]**.
    fn fill_options(&mut self) {
        let address = self.own_address().to_string();
        let port = self.ports.broadcast.to_string();
        for (name, text) in [
            ("LocalAddressDetailLabel", address.as_str()),
            ("PublicAddressDetailLabel", address.as_str()),
            ("LANBroadcastDetailLabel", port.as_str()),
        ] {
            self.set_detail(name, text);
        }
        self.show_options();
        self.build.tree.settle();
    }

    /// Sets a detail label of the Options page and lays out what is placed against it.
    fn set_detail(&mut self, name: &str, text: &str) {
        let Some(label) = descendant(&self.build.tree, self.screen, name) else { return };
        let node = self.build.tree.node_mut(label);
        node.props.text = text.to_owned();
        node.props.fixed.0 = None;
        let width = self.build.desired(label).0;
        let rect = Rect { width, ..self.build.tree.node(label).rect };
        self.build.tree.resize(label, rect);
        // What is laid out against the label moves with its new width.
        if let Some(holder) = self.build.tree.holder(label) {
            self.build.tree.relayout(holder);
        }
    }

    /// The broadcast port's label shows the port the lobby uses (`7d0660`: `749680`, "%d").
    fn show_broadcast_port(&mut self) {
        let port = self.ports.broadcast.to_string();
        self.set_detail("LANBroadcastDetailLabel", &port);
        self.build.tree.settle();
    }

    /// The Options page's two frame groups: each frames its contained part with 10
    /// pixels round it (`MSEtchedFrameGroup::AddedToParent` 006ebbe0, its label empty and so
    /// no height), the common options at the page's top (50) and the network options 10 below,
    /// both centred across (`CommonOptions.cfg`'s layouts).
    fn place_option_frames(&mut self) {
        let Some(page) = descendant(&self.build.tree, self.screen, "OptionsTab") else { return };
        let page_width = self.build.tree.node(page).rect.width;
        let mut top = 50;
        for name in ["CommonOptionsFrame", "NetworkOptionsFrame"] {
            let Some(group) = self.build.tree.child(page, name) else { continue };
            // The size its scripts left it: the common options' as `CommonOptions.cfg` ends them,
            // since `LanOptions.cfg` adds the name's parts without a `SetDesiredSize`, and the
            // network options' with that file's `SetDesiredSize: 0,0`, their labels still
            // holding `DummyAddress`. Values set later move the parts, not the frame.
            let Rect { width, height, .. } = self.build.tree.node(group).rect;
            assert!(width >= 20 && height >= 20, "a frame around its part");
            let frame = Rect { x: (page_width - width) / 2, y: top, width, height };
            self.build.tree.resize(group, frame);
            top += frame.height + 10;
        }
        self.build.tree.settle();
    }

    /// Lays the screen out at `size` when it changed.
    fn resize(&mut self, (width, height): (u32, u32)) {
        let width = i32::try_from(width).unwrap_or(i32::MAX);
        let height = i32::try_from(height).unwrap_or(i32::MAX);
        if self.canvas.width == width && self.canvas.height == height {
            return;
        }
        let rect = Rect { x: 0, y: 0, width, height };
        self.build.tree.resize(self.screen, rect);
        self.build.tree.settle();
        if let Some(room) = self.room_state().cloned() {
            self.panel.show_extra_rows(&mut self.build.tree, &room);
        }
        self.canvas = Canvas::new(width, height);
        self.place_option_frames();
        assert_eq!(
            self.canvas.pixels.len() as u64,
            u64::from(width.unsigned_abs()) * u64::from(height.unsigned_abs())
        );
        assert_eq!(self.build.tree.node(self.screen).rect, rect, "the whole window");
    }
}

/// The user list's captain icon when the scripts name none for a game (dreXmod's
/// `UserListCtrl` `CodeImage: CaptainInGame`): the base's `CodeImage: Captain`.
const CAPTAIN_ICON: &str = "icons/captain.png";

/// Sets the widths of the named columns of a game list.
fn set_column_widths(tree: &mut Tree, list: Id, widths: &[(&str, i32)]) {
    let Some(control) = tree.holder(list) else { return };
    let Some(header) = tree.node(control).props.parts[0] else { return };
    let in_header: Vec<Id> = tree
        .node(header)
        .layouts
        .iter()
        .filter_map(|l| match l {
            super::tree::Layout::Columns { columns, .. } => Some(columns.iter().map(|c| c.0)),
            _ => None,
        })
        .flatten()
        .collect();
    let named: Vec<(Id, i32)> = widths
        .iter()
        .filter_map(|&(name, width)| {
            let found =
                in_header.iter().copied().find(|&c| tree.node(c).name.eq_ignore_ascii_case(name));
            found.map(|c| (c, width))
        })
        .collect();
    let mut grown = 0;
    for layout in &mut tree.node_mut(header).layouts {
        if let super::tree::Layout::Columns { columns, .. } = layout {
            for column in columns.iter_mut() {
                if let Some(&(_, width)) = named.iter().find(|n| n.0 == column.0) {
                    grown += width - column.1;
                    column.1 = width;
                }
            }
        }
    }
    for column in &mut tree.node_mut(control).props.columns {
        if let Some(&(_, width)) = named.iter().find(|n| n.0 == column.0) {
            column.1 = width;
        }
    }
    // The rest column keeps the width it had when the others were narrower, less 4, so the
    // content is wider than the header by the remainder: NeoEE's two lists show a horizontal
    // scroll bar, and their name columns are 3352 and 3162 wide **[measured]**.
    let extra = (grown - 4).max(0);
    let before = std::mem::replace(&mut tree.node_mut(header).props.column_extra, extra);
    let rows = tree.node(control).props.parts[1];
    if before == 0 && extra > 0 {
        // The bar stands at the foot, so the rows end above it.
        for layout in &mut tree.node_mut(control).layouts {
            if let super::tree::Layout::Child { target, offsets, .. } = layout
                && Some(*target) == rows
            {
                offsets[3] -= scroll::SIDE;
            }
        }
        tree.relayout(control);
    }
    tree.relayout(header);
    tree.settle();
    assert_eq!(named.len(), widths.len(), "every named column is in the list");
}

/// Takes the named columns out of a game list's header: the LAN list shows the game's name,
/// its starting epoch and its map type, as NeoEE's screenshot does, without the address, the
/// players and the ping an internet list has **[likely: from `original-lan-list.png`]**.
fn remove_columns(tree: &mut Tree, list: Id, names: &[&str]) {
    let Some(control) = tree.holder(list) else { return };
    let Some(header) = tree.node(control).props.parts[0] else { return };
    let gone: Vec<Id> = tree
        .node(header)
        .layouts
        .iter()
        .filter_map(|l| match l {
            super::tree::Layout::Columns { columns, .. } => Some(columns.clone()),
            _ => None,
        })
        .flatten()
        .map(|c| c.0)
        .filter(|&c| names.iter().any(|n| tree.node(c).name.eq_ignore_ascii_case(n)))
        .collect();
    for layout in &mut tree.node_mut(header).layouts {
        if let super::tree::Layout::Columns { columns, .. } = layout {
            columns.retain(|c| !gone.contains(&c.0));
        }
    }
    for &column in &gone {
        tree.node_mut(column).props.visible = false;
    }
    tree.node_mut(control).props.columns.retain(|c| !gone.contains(&c.0));
    tree.relayout(header);
    tree.settle();
    assert!(gone.iter().all(|&c| !tree.node(c).props.visible), "hidden");
}

/// The room's map types, in order: the random map manager's own list, as the lobby takes it
/// (`EELobbyFillMapTypeCombo` 0067f066, `EELobbyAddMapTypeOptions` 0067f0b9), which is also the
/// one the game after Start generates from; numbered names when the user has no scripts
/// **[port]**.
fn generators(here: &std::path::Path) -> Vec<String> {
    let mut names = super::room::map_types(here);
    if names.is_empty() {
        names = (1..=GENERATORS_DEFAULT).map(|n| format!("Map {n}")).collect();
    }
    assert!(!names.is_empty(), "a map at least");
    assert!(names.len() <= 256, "a folder's scripts");
    names
}

/// A frame: the network read, the person's input acted on, the screen drawn.
impl LanSession {
    /// One frame at `size`: what arrived, then `events`; the screen drawn into
    /// [`LanSession::pixels`].
    pub fn frame(&mut self, events: &[Event], size: (u32, u32)) {
        self.resize(size);
        self.poll();
        self.poll_files();
        for event in events {
            if let Some(action) = self.event(event) {
                self.act(action);
            }
        }
        self.draw();
        assert_eq!(self.canvas.width, i32::try_from(size.0).unwrap_or(0), "drawn at the size");
        assert!(self.chat.len() <= CHAT_LINES_MAX, "bounded");
    }

    /// The screen's pixels, `0x00RRGGBB`, a row after another, and its size.
    pub fn pixels(&self) -> (&[u32], (i32, i32)) {
        assert_eq!(
            self.canvas.pixels.len() as u64,
            (self.canvas.width as u64) * (self.canvas.height as u64)
        );
        assert!(self.canvas.width >= 1 && self.canvas.height >= 1, "a picture");
        (&self.canvas.pixels, (self.canvas.width, self.canvas.height))
    }

    /// Shows the drawn screen on the window's canvas of `size`: recorded as one image with a
    /// GPU, else copied into its pixels.
    pub fn present(&mut self, canvas: &mut view::interface::Canvas<'_>, size: (u32, u32)) {
        use view::interface::{Mode, Picture, Primitive, Snapshot};
        assert!(self.version > 0, "drawn before shown");
        let (pixels, (width, height)) = self.pixels();
        let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
        if let Some(quads) = canvas.quads.as_deref_mut() {
            // The recorder keeps the image it was last given: while the screen is not drawn
            // again it is shown as it is, without its texels made or sent to the device again.
            let snapshot = Snapshot { id: LAN_SNAPSHOT, version: self.version };
            if quads.record(Primitive::Image { snapshot, at: (0, 0), picture: None }) {
                return;
            }
            let texels: Vec<u32> = pixels.iter().map(|p| 0xff00_0000 | p).collect();
            let picture = Picture { width, height, texels: &texels };
            let image =
                Primitive::Image { snapshot, at: (0, 0), picture: Some((picture, Mode::Replace)) };
            quads.record(image);
            return;
        }
        let across = width.min(size.0) as usize;
        for row in 0..height.min(size.1) as usize {
            let from = &pixels[row * width as usize..][..across];
            canvas.pixels[row * size.0 as usize..][..across].copy_from_slice(from);
        }
        assert!(across <= size.0 as usize, "inside the window");
        assert!(self.version > 0, "counted");
    }

    /// Draws the screen when what it is drawn from changed since the last drawing: its layout
    /// and every component's properties, the pointer's states and open lists, the dialog over
    /// it, the two numbers at its foot, and the size. Nothing else reaches the painter (the
    /// scripts' skins, fonts and colours are fixed once built, and no control is animated), so
    /// an unchanged look draws the same pixels and is skipped.
    fn draw(&mut self) {
        if self.drawn.as_ref().is_some_and(|drawn| drawn.holds(self)) {
            assert!(self.version > 0, "drawn before");
            return;
        }
        self.paint();
        self.version = LAN_SNAPSHOT_VERSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        self.drawn = Some(Look::of(self));
        assert!(self.drawn.as_ref().is_some_and(|drawn| drawn.holds(self)), "the look drawn");
    }

    fn paint(&mut self) {
        let states = self.input.states();
        let painter = Painter { build: &self.build, art: self.art, states, colours: self.colours };
        let clip = Rect { x: 0, y: 0, width: self.canvas.width, height: self.canvas.height };
        self.canvas.pixels.fill(0);
        painter.draw(&mut self.canvas, self.screen, (0, 0), clip);
        LanSession::paint_numbers(&painter, &mut self.canvas, clip);
        if let Some(id) = self.input.focus.filter(|_| self.modal.is_none()) {
            let rect = screen_rect(&self.build.tree, self.screen, id);
            painter.caret(&mut self.canvas, id, rect, clip);
        }
        painter.overlay(&mut self.canvas, &self.input, clip);
        if let Some(modal) = &self.modal {
            let states = self.modal_input.states();
            let painter =
                Painter { build: &self.build, art: self.art, states, colours: self.colours };
            painter.draw(&mut self.canvas, modal.dialog, (0, 0), clip);
            if let Some(id) = self.modal_input.focus {
                let inner = screen_rect(&self.build.tree, modal.dialog, id);
                let (x, y) = (inner.x + modal.rect.x, inner.y + modal.rect.y);
                painter.caret(&mut self.canvas, id, Rect { x, y, ..inner }, clip);
            }
            // A combo's open list in the dialog (Host Game's skill level): its place is the
            // dialog's own, moved to the screen.
            if let Some(mut list) = self.modal_input.list {
                list.rect = Rect {
                    x: list.rect.x + modal.rect.x,
                    y: list.rect.y + modal.rect.y,
                    ..list.rect
                };
                let shown = Input { list: Some(list), ..Input::default() };
                painter.overlay(&mut self.canvas, &shown, clip);
            }
        }
        assert!(clip.width == self.canvas.width, "the whole canvas");
        assert!(self.build.tree.node(self.screen).props.visible || clip.height > 0, "shown");
    }

    /// The port's own line, the build's and the rule files' numbers, on a dark ground at the
    /// middle of the screen's foot, below the list and the room alike: 9 points on a screen
    /// 1080 high, as much of a taller one **[port]**.
    fn paint_numbers(painter: &Painter<'_, '_>, canvas: &mut Canvas, clip: Rect) {
        let points = (clip.height / 120).max(9);
        let font = FontSpec { face: "Arial".to_owned(), bold: false, italic: false, points };
        let numbers = crate::fingerprint_shown::line();
        let width = painter.build.measure_width(&font, &numbers) + 2 * points;
        let height = painter.build.measure_height(&font);
        let (x, y) = ((clip.width - width) / 2, clip.height - height);
        let ground = Rect { x, y, width, height };
        canvas.fill(ground, clip, 0);
        let place = (Align::Center, Align::Center);
        painter.text(canvas, &font, &numbers, 0xff_ffff, (ground, clip), place);
        assert!(points >= 9, "legible");
        assert!(ground.bottom() == clip.height, "at the foot");
    }

    /// The pointer's part of the look: the states it gives components and the list or chooser
    /// it holds open.
    fn input_look(input: &Input) -> InputLook {
        (input.states(), input.list, input.chooser, input.focus)
    }

    /// The person's event: what it did, if anything.
    fn event(&mut self, event: &Event) -> Option<Action> {
        if self.across_let_go(event) || self.thumb_let_go(event) {
            return None;
        }
        if self.modal.is_some() {
            self.modal_event(event);
            return None;
        }
        let (tree, root) = (&mut self.build.tree, self.screen);
        let action = match *event {
            Event::MouseMoved { x, y } => {
                self.pointer = (x, y);
                self.input.moved(tree, root, (x, y));
                None
            }
            Event::MouseDown { button: Button::Left, x, y } => {
                self.pointer = (x, y);
                self.input.pressed(tree, root, (x, y));
                None
            }
            Event::MouseUp { button: Button::Left, x, y } => {
                self.pointer = (x, y);
                let closed = self.input.chooser.is_none();
                self.input.foot = Some(self.canvas.height);
                let action = self.input.released(tree, root, (x, y));
                if closed && self.input.chooser.is_some() {
                    let room = self.room_state().cloned();
                    if let Some(room) = room {
                        self.panel.chooser_opened(&mut self.input, &room);
                    }
                }
                action
            }
            Event::Wheel { delta_y_thousandths, precise } => {
                if !self.input.wheeled(delta_y_thousandths, precise) {
                    self.wheeled(self.screen, (0, 0), (delta_y_thousandths, precise));
                }
                None
            }
            Event::Text(character) => {
                self.input.typed(tree, character);
                None
            }
            Event::KeyDown(KEY_BACKSPACE) | Event::KeyRepeat(KEY_BACKSPACE) => {
                self.input.erased(tree);
                None
            }
            Event::KeyDown(KEY_RETURN) => self.input.entered(tree),
            _ => None,
        };
        assert!(self.input.pressed.is_none_or(|id| (id as usize) < self.build.tree.nodes.len()));
        action
    }

    /// A horizontal scroll bar under `point`, and the list control it belongs to.
    fn across_under(&self, root: Id, point: (i32, i32)) -> Option<(Id, scroll::Bar)> {
        assert!((root as usize) < self.build.tree.nodes.len(), "a component");
        let under = super::input::hit(&self.build.tree, root, point)?;
        let owners = [Some(under), self.build.tree.holder(under)];
        owners.into_iter().flatten().find_map(|id| {
            let place = screen_rect(&self.build.tree, root, id);
            let bar = scroll::across_bar(&self.build.tree, id, place)?;
            scroll::turned(bar.rect).contains(point).then_some((id, bar))
        })
    }

    /// A horizontal scroll bar pressed, its thumb dragged, and let go: whether this event let
    /// one go, which is then no click on the list.
    fn across_let_go(&mut self, event: &Event) -> bool {
        let modal = self.modal.as_ref().map(|m| (m.dialog, (m.rect.x, m.rect.y)));
        let (root, corner) = modal.unwrap_or((self.screen, (0, 0)));
        match *event {
            Event::MouseDown { button: Button::Left, x, y } => {
                let point = (x - corner.0, y - corner.1);
                let open = self.input.list.is_some() || self.input.chooser.is_some();
                let found = if open { None } else { self.across_under(root, point) };
                self.held_across = found.map(|(id, bar)| (id, bar.part_at(point.0)));
                false
            }
            Event::MouseMoved { x, .. } => {
                if let Some((id, scroll::Part::Thumb(grip))) = self.held_across {
                    let place = screen_rect(&self.build.tree, root, id);
                    if let Some(bar) = scroll::across_bar(&self.build.tree, id, place) {
                        let offset = bar.dragged(grip, x - corner.0);
                        scroll::across_to(&mut self.build.tree, id, place, offset);
                    }
                }
                false
            }
            Event::MouseUp { button: Button::Left, x, y } => {
                let Some((id, held)) = self.held_across.take() else { return false };
                assert!((id as usize) < self.build.tree.nodes.len(), "a component");
                let point = (x - corner.0, y - corner.1);
                let found = self.across_under(root, point).filter(|(over, _)| *over == id);
                if let Some((_, bar)) = found.filter(|(_, bar)| bar.part_at(point.0) == held) {
                    let place = screen_rect(&self.build.tree, root, id);
                    let offset = bar.after(held, scroll::SIDE);
                    scroll::across_to(&mut self.build.tree, id, place, offset);
                }
                self.input.pressed = None;
                self.modal_input.pressed = None;
                true
            }
            _ => false,
        }
    }

    /// The thumb of a list's scroll bar taken, dragged and let go: whether this event let one
    /// go, which is then no click on what lies under the pointer.
    fn thumb_let_go(&mut self, event: &Event) -> bool {
        let modal = self.modal.as_ref().map(|m| (m.dialog, (m.rect.x, m.rect.y)));
        let (root, corner) = modal.unwrap_or((self.screen, (0, 0)));
        match *event {
            Event::MouseDown { button: Button::Left, x, y } => {
                let point = (x - corner.0, y - corner.1);
                let over = self.input.list.is_some() || self.input.chooser.is_some();
                let under = super::input::hit(&self.build.tree, root, point);
                let list = under.filter(|&id| !over && scroll::scrolls(&self.build, id));
                self.held_thumb = list.and_then(|id| {
                    let place = screen_rect(&self.build.tree, root, id);
                    let bar = scroll::list_bar(&self.build, id, place)?;
                    match bar.part_at(point.1) {
                        scroll::Part::Thumb(grip) if bar.rect.contains(point) => Some((id, grip)),
                        _ => None,
                    }
                });
                false
            }
            Event::MouseMoved { y, .. } => {
                if let Some((id, grip)) = self.held_thumb {
                    let place = screen_rect(&self.build.tree, root, id);
                    if let Some(bar) = scroll::list_bar(&self.build, id, place) {
                        let offset = bar.dragged(grip, y - corner.1);
                        scroll::scroll_to(&mut self.build, id, place, offset);
                    }
                }
                false
            }
            Event::MouseUp { button: Button::Left, .. } if self.held_thumb.is_some() => {
                self.held_thumb = None;
                self.input.pressed = None;
                self.modal_input.pressed = None;
                true
            }
            _ => false,
        }
    }

    /// The wheel turned over the list under the pointer, on the screen or dialog `root` whose
    /// corner is at `corner`: the list scrolls.
    fn wheeled(&mut self, root: Id, corner: (i32, i32), (delta, precise): (i32, bool)) {
        let point = (self.pointer.0 - corner.0, self.pointer.1 - corner.1);
        let under = super::input::hit(&self.build.tree, root, point);
        let Some(list) = under.filter(|&id| scroll::scrolls(&self.build, id)) else { return };
        let place = screen_rect(&self.build.tree, root, list);
        if let Some(bar) = scroll::list_bar(&self.build, list, place) {
            let moved = scroll::wheel_pixels(delta, precise, scroll::row_height(&self.build, list));
            scroll::scroll_to(&mut self.build, list, place, bar.offset + moved);
        }
        assert!(place.width >= 0 && place.height >= 0, "a place on the screen");
        assert!((list as usize) < self.build.tree.nodes.len(), "a component");
    }

    /// The room the person is in, if any.
    fn room_state(&self) -> Option<&room::Room> {
        match &self.network {
            Network::Hosting(lobby) => Some(lobby.host.room()),
            Network::Joined { guest, .. } => Some(guest.room()),
            Network::Idle | Network::Browsing(_) | Network::Connecting(_) => None,
        }
    }

    /// The sounds the lobby's controls made since the last call, as base names the menus'
    /// speaker plays: the skin's `ButtonClickSound` (`@ButtonClick`) on a button, check box or
    /// tab clicked **[likely: WON's button plays it when it activates]**.
    pub fn take_sounds(&mut self) -> Vec<String> {
        let taken = std::mem::take(&mut self.sounds);
        assert!(self.sounds.is_empty(), "taken whole");
        assert!(taken.len() <= crate::interface_sounds::QUEUE_MAX, "a bounded queue");
        taken
    }

    fn act(&mut self, action: Action) {
        if matches!(action, Action::Clicked(_) | Action::Toggled { .. } | Action::Tab { .. })
            && self.click_sounds_on()
        {
            let click = crate::interface_sounds::LOBBY_CLICK.to_lowercase();
            crate::interface_sounds::queue(&mut self.sounds, &click);
        }
        if self.options_action(&action) {
            self.show_network();
            return;
        }
        if self.header_action(&action) {
            self.show_network();
            return;
        }
        match action {
            Action::Clicked(id) => self.clicked(id),
            Action::Entered { id, text } if Some(id) == self.parts.chat_input => self.say(&text),
            Action::Entered { id, text } if Some(id) == self.parts.team_input => {
                self.say_typed(&text, true);
            }
            Action::Tab { .. } | Action::Entered { .. } => {}
            other => self.room_action(&other),
        }
        self.show_network();
        assert!(self.chat.len() <= CHAT_LINES_MAX, "bounded");
    }

    /// A change on the room's controls, made through the room as its owner's controls make it.
    fn room_action(&mut self, action: &Action) {
        let (panel, tree) = (&self.panel, &mut self.build.tree);
        let mut follow = Follow::None;
        let done = match &mut self.network {
            Network::Hosting(lobby) => lobby
                .control(|host, out| {
                    host.with_room(|room, sink| panel.act(tree, room, action, sink), out)
                })
                .map(|f| follow = f),
            Network::Joined { lobby, guest, .. } => guest
                .with_room(|room, sink| panel.act(tree, room, action, sink), lobby.as_mut())
                .map(|f| follow = f),
            Network::Idle | Network::Browsing(_) | Network::Connecting(_) => Ok(()),
        };
        match follow {
            Follow::ChooseSavedGame => self.open_file_dialog(false),
            Follow::ChooseScenario => self.open_file_dialog(true),
            Follow::None => {}
        }
        if let Err(error) = done {
            self.note(&format!("the room refused a change: {error:?}"));
        }
        assert!(self.chat.len() <= CHAT_LINES_MAX, "bounded");
    }

    fn clicked(&mut self, id: Id) {
        let parts = self.parts;
        if scroll::scrolls(&self.build, id) {
            let place = screen_rect(&self.build.tree, self.screen, id);
            if scroll::bar_clicked(&mut self.build, id, place, self.pointer) {
                return;
            }
        }
        if Some(id) == parts.games {
            self.pick_game(id);
        } else if Some(id) == parts.join {
            self.join();
        } else if Some(id) == parts.host {
            self.direct.here = false;
            self.open_create_dialog();
        } else if Some(id) == parts.refresh {
            if let Network::Browsing(browser) = &mut self.network {
                browser.refresh();
            }
        } else if Some(id) == self.direct.list {
            self.pick_direct(id);
        } else if Some(id) == self.direct.add {
            self.open_direct_dialog();
        } else if Some(id) == self.direct.remove {
            self.remove_direct();
        } else if Some(id) == self.direct.join {
            self.join_direct();
        } else if Some(id) == self.direct.host {
            self.direct.here = true;
            self.open_create_dialog();
        } else if Some(id) == self.direct.refresh {
            self.ask_every_direct();
        } else if Some(id) == parts.start {
            self.start_or_ready();
        } else if Some(id) == parts.leave {
            self.ask_to_leave();
        } else if Some(id) == parts.logout {
            self.logout();
        } else if Some(id) == parts.kick {
            self.kick();
        } else if Some(id) == parts.people {
            self.pick_person(id);
        } else if Some(id) == parts.send {
            let text = parts
                .chat_input
                .map(|i| std::mem::take(&mut self.build.tree.node_mut(i).props.text));
            self.say(&text.unwrap_or_default());
        } else if Some(id) == parts.team_send {
            let text = parts
                .team_input
                .map(|i| std::mem::take(&mut self.build.tree.node_mut(i).props.text));
            self.say_typed(&text.unwrap_or_default(), true);
        }
        assert!((id as usize) < self.build.tree.nodes.len(), "a component");
    }

    /// Logout, as the first WON screen's Back button leaves the lobby (`LoginScreenBack`,
    /// `notes/network_transport.md` 6): from the list the screen closes; inside a room the
    /// same question as Leave Game or Dissolve Game comes first, so the room is left on purpose.
    fn logout(&mut self) {
        if matches!(self.network, Network::Hosting(_) | Network::Joined { .. }) {
            self.ask_to_leave();
        } else {
            self.closed = true;
        }
    }

    /// Whether Logout closed the screen (once: the flag is cleared), for the app to return to
    /// the main menu.
    pub fn take_closed(&mut self) -> bool {
        std::mem::take(&mut self.closed)
    }

    /// A click on the user list: the person under the pointer is selected, for Kick.
    fn pick_person(&mut self, list: Id) {
        let place = screen_rect(&self.build.tree, self.screen, list);
        let row_height = scroll::row_height(&self.build, list);
        let down = scroll::list_bar(&self.build, list, place).map_or(0, |b| b.offset);
        let inset = scroll::rows_inset(&self.build, list);
        let row = (self.pointer.1 - place.y - inset + down).max(0) / row_height.max(1);
        let count = i32::try_from(self.build.tree.node(list).props.rows.len()).unwrap_or(0);
        self.build.tree.node_mut(list).props.selected = if row < count { row } else { -1 };
        assert!(row_height > 0, "rows have height");
    }

    /// The host removes the selected person from the game (the user list's Kick).
    fn kick(&mut self) {
        let Some(list) = self.parts.people else { return };
        let row = usize::try_from(self.build.tree.node(list).props.selected).ok();
        let Network::Hosting(lobby) = &mut self.network else { return };
        let Some(id) = row.and_then(|r| lobby.host.client_ids().nth(r)).filter(|&id| id != 1)
        else {
            return;
        };
        let name = lobby.host.client(id).map(|c| lan::narrow(c.0)).unwrap_or_default();
        if lobby.kick(id, &mut |_| {}) {
            self.build.tree.node_mut(list).props.selected = -1;
            // `ChatCtrl`'s `PlayerKicked`: "<l1> <c5>was kicked from the game."
            let template = dialogs::scoped(&self.build, "ChatCtrl", "PlayerKicked");
            self.markup(&template.replace("<l1>", &name));
        }
        assert!(self.build.tree.node(list).props.selected < 0, "nobody chosen");
    }

    /// A line in the room's chat, as the lobby shows a line from `name`.
    fn line(&mut self, name: &str, text: &str) {
        if self.chat.len() >= CHAT_LINES_MAX {
            self.chat.remove(0);
        }
        self.chat.push(if name.is_empty() { text.to_owned() } else { format!("{name}: {text}") });
        assert!(self.chat.len() <= CHAT_LINES_MAX, "bounded");
    }

    /// A line of the chat in the lobby's own colour markup (`<c1>` to `<c9>`), which the chat
    /// shows in the colours of `_LobbySkin.cfg`'s `ChatColors`. Only these lines are marked, so
    /// what a person types is never read as markup.
    fn markup(&mut self, text: &str) {
        self.line("", &format!("{}{text}", super::controls::MARKUP));
    }

    /// `name` joined this player's team, or left it: `ChatCtrl`'s `TeamMemberJoined`, "<l1>
    /// <c9>has joined your team.", and `TeamMemberLeft`.
    fn team_news(&mut self, name: &str, left: bool) {
        let key = if left { "TeamMemberLeft" } else { "TeamMemberJoined" };
        let template = dialogs::scoped(&self.build, "ChatCtrl", key);
        self.markup(&template.replace("<l1>", name));
    }

    /// The first line of a room's chat, `ChatCtrl`'s `EnteringRoom`: "Entering <game>".
    fn entering(&mut self, game: &str) {
        let template = dialogs::scoped(&self.build, "ChatCtrl", "EnteringRoom");
        self.markup(&template.replace("<s1>", game));
    }

    fn note(&mut self, text: &str) {
        self.line("", text);
    }
}

/// A browser asking on `port` of every network this machine is on.
fn browser_on(port: u16) -> Result<Browser, String> {
    let mut browser = Browser::open_on(port)?;
    browser.networks = crate::network_adapters::networks();
    assert!(browser.games.count() == 0, "nothing heard yet");
    assert!(browser.listed().is_empty(), "nothing listed");
    Ok(browser)
}

/// The network: hosting, joining, leaving, chat and what arrives.
impl LanSession {
    /// Hosts at once under "<name>'s game", as the tests host, without Host Game's dialog.
    #[cfg(test)]
    fn host(&mut self) {
        let game = format!("{}'s game", self.name);
        self.direct.here = false;
        self.host_named(&game);
    }

    /// Hosts a game named `game` (`-hostgame`'s name), open to all.
    fn host_named(&mut self, game: &str) {
        self.host_with(game, 0, "");
    }

    /// Hosts a game named `game` at skill `level` (0 to 4) behind `password` (none when empty):
    /// Host Game's Create Game (`FUN_007db590` after `CreateGameDialog` 007e1990).
    fn host_with(&mut self, game: &str, level: u8, password: &str) {
        assert!(!self.name.is_empty(), "hosted under a name");
        assert!(usize::from(level) < dialogs::SKILL_KEYS.len(), "a level of the dialog's");
        self.network = Network::Idle; // the browser's UDP 8585 closes for the lobby's
        let address = self.own_address();
        let game = game.to_owned();
        let count = u32::try_from(self.generators.len()).unwrap_or(GENERATORS_DEFAULT);
        match WonLobby::open_on(&self.name, &game, (address, self.ports), count) {
            Ok(mut lobby) => {
                // The ports as bound: the OS's choice when a test asked for any.
                self.ports = lobby.ports();
                lobby.networks = crate::network_adapters::networks();
                let version = lan::wide(&String::from_utf8_lossy(won_join::NEOEE_VERSION));
                lobby.host.require_version(&version, won_join::NEOEE_CONTENT);
                lobby.host.set_terms(level, &lan::wide(password));
                lobby.direct = self.direct.here;
                self.opening_options(&mut lobby);
                self.network = Network::Hosting(Box::new(lobby));
                self.unheard = Some(UNHEARD);
                self.chat.clear();
                self.team_chat.clear();
                self.game_name.clone_from(&game);
                self.entering(&game);
                self.switch_tab(self.parts.room_tab);
            }
            Err(error) => self.back_to_list(&format!("could not host: {error}")),
        }
        assert!(!matches!(self.network, Network::Idle), "settled");
    }

    /// Fills a new room's options from the last game's, as the original's lobby does
    /// (`game_options::Remembered::room_options`); without them every option would be 0: an
    /// ending epoch of Prehistoric, no units to speak of, and no victory.
    fn opening_options(&self, lobby: &mut WonLobby) {
        let remembered = crate::game_options::Remembered::load(&self.remembered_path());
        for (option, value) in remembered.room_options(&self.generators) {
            // One past its range stays as the room has it (`SetOption` 0067a244).
            _ = lobby.control(|host, out| host.set_option(option, value, out));
        }
        assert_eq!(lobby.host.room().option(room::VICTORY), 1, "somebody can win");
        assert!(lobby.host.room().option(room::ENDING_EPOCH) < 14, "an epoch");
    }

    /// The address this machine gives out: the chosen adapter's, or the one on the LAN.
    fn own_address(&self) -> Ipv4Addr {
        let here = self.options_dir.as_deref().unwrap_or(std::path::Path::new("."));
        let address = crate::network_adapters::own_address(here);
        assert!(!address.is_unspecified(), "a guest can come to it");
        assert!(!address.is_broadcast(), "one machine's");
        address
    }

    /// Where the last game's options are kept.
    fn remembered_path(&self) -> std::path::PathBuf {
        let here = self.options_dir.as_deref().unwrap_or(std::path::Path::new("."));
        here.join(crate::game_options::PATH)
    }

    /// Keeps a started random map's options for the next room, as the original's start saves its
    /// own **[port: where its LAN room does is not read]**. Only a room on the original's ports
    /// writes: a test's does not touch the player's file.
    fn remember_options(&self) {
        let Network::Hosting(lobby) = &self.network else { return };
        let room = lobby.host.room();
        if self.ports != lan::Ports::ORIGINAL || room.plays_file() {
            return;
        }
        let path = self.remembered_path();
        let kept = crate::game_options::Remembered::load(&path);
        // One that cannot be written costs the host only setting them again.
        _ = kept.after_room(&|option| room.option(option), &self.generators).save(&path);
        assert!(room.host(), "the host's choices");
    }

    fn join(&mut self) {
        // From a room, leaving it comes first (007dba30 begins with 007dbde0 too) **[port]**.
        if matches!(self.network, Network::Hosting(_) | Network::Joined { .. }) {
            self.ask_to_leave();
            return;
        }
        let selected = self.parts.games.map_or(-1, |g| self.build.tree.node(g).props.selected);
        let Some(game) = usize::try_from(selected).ok().and_then(|i| self.listed.get(i)).cloned()
        else {
            self.note("choose a game to join");
            return;
        };
        self.direct.here = false;
        self.join_listed(game);
    }

    /// Joins `game`, asking for its password first when it has one.
    fn join_listed(&mut self, game: Listed) {
        assert!(game.lobby.port() != 0, "a lobby to connect to");
        let protected = game.flags & 1 != 0;
        self.joining = Some(game);
        if protected {
            self.open_password_dialog();
        } else {
            self.join_with("");
        }
        assert!(self.modal.is_some() || !protected || self.joining.is_none(), "asked first");
    }

    /// Joins the game chosen, giving `password` (007cef92's loop: the connection and the join
    /// request, and after a refusal of the password the question again).
    fn join_with(&mut self, password: &str) {
        let Some(game) = self.joining.clone() else { return };
        match self.connect(game.lobby, password) {
            Ok(network) => {
                self.network = network;
                self.chat.clear();
                self.team_chat.clear();
                self.game_name.clone_from(&game.name);
                self.entering(&game.name);
            }
            Err(error) => self.note(&format!("could not join {:?}: {error}", game.name)),
        }
        assert!(!matches!(self.network, Network::Idle), "settled");
    }

    /// A joiner's connection to the lobby at `address`, claiming NeoEE's version as `cargo lan
    /// won-join` does (`notes/neoee_join.md` 1).
    fn connect(&self, address: SocketAddr, password: &str) -> Result<Network, String> {
        let leak = |bytes: Vec<u8>| -> &'static [u8] { Box::leak(bytes.into_boxed_slice()) };
        let claim = Claim {
            name: leak(lan::wide(&self.name)),
            password: leak(lan::wide(password)),
            version: leak(lan::wide(&String::from_utf8_lossy(won_join::NEOEE_VERSION))),
            number: won_join::NEOEE_CONTENT,
            ping: won_join::UNPINGED,
            hello: Some(won_join::DREXMOD_HELLO),
        };
        let count = u32::try_from(self.generators.len()).unwrap_or(GENERATORS_DEFAULT);
        let mut lobby = Box::new(join::Lobby::connect(address)?);
        let mut guest = Box::new(LanGuest::new(claim, count));
        guest.connect(lobby.as_mut()).map_err(|e| format!("{e:?}"))?;
        assert_eq!(guest.phase(), Phase::Joining, "asked");
        Ok(Network::Joined { lobby, guest, address })
    }

    /// Start (the host, once every person is ready) or Ready (a joiner).
    fn start_or_ready(&mut self) {
        let mut said = None;
        match &mut self.network {
            Network::Hosting(lobby) => {
                let host = &lobby.host;
                let waiting = host.client_ids().filter(|&id| id != 1).any(|id| {
                    host.client(id).is_some_and(|(_, record)| record.is_some_and(|r| !r.ready))
                });
                let scenario = room::ROOM_SCENARIO == lobby.host.room().option(room::GAME_TYPE);
                let saved = lobby.host.room().option(room::GAME_TYPE) == room::ROOM_SAVED_GAME;
                if let Some(name) = super::room::refused_map(lobby.host.room(), &self.generators) {
                    self.note(&super::room::missing_map_text(&name));
                    return;
                }
                if waiting {
                    said = Some("not everyone is ready".to_owned());
                } else if let Some(path) = self.chosen.clone().filter(|_| scenario)
                    && self.seats_too_few(&path)
                {
                    return;
                }
                if saved && !waiting {
                    self.say_who_is_missing();
                }
                if !waiting
                    && let Network::Hosting(lobby) = &mut self.network
                    && lobby.control(|host, out| host.start(out)).is_ok()
                {
                    self.remember_options();
                    self.connect_hosted();
                    return;
                }
            }
            Network::Joined { lobby, guest, .. } if guest.phase() == Phase::Seated => {
                let (_, you) = guest.ids();
                let ready = guest.record(you).is_some_and(|r| r.ready);
                let refused = super::room::refused_map(guest.room(), &self.generators);
                if let Some(name) = refused.filter(|_| !ready) {
                    said = Some(super::room::missing_map_text(&name));
                } else if !ready && !guest.room().may_be_ready() {
                    said = Some("the game file is not here yet".to_owned());
                } else if guest.ready(!ready, lobby.as_mut()).is_err() {
                    said = Some("the lobby did not take Ready".to_owned());
                }
            }
            _ => {}
        }
        if let Some(text) = said {
            self.note(&text);
        }
    }

    fn say(&mut self, text: &str) {
        self.say_typed(text, false);
        assert!(self.chat.len() <= CHAT_LINES_MAX, "bounded");
    }

    /// Leaves the room for the game list, with `why` in the chat.
    fn leave(&mut self, why: &str) {
        self.back_to_list(why);
    }

    fn back_to_list(&mut self, why: &str) {
        self.network = Network::Idle;
        (self.serving, self.fetch, self.chosen) = (None, None, None);
        self.missing_map = None;
        self.network = match browser_on(self.ports.broadcast) {
            Ok(browser) => Network::Browsing(Box::new(browser)),
            Err(_) => Network::Idle,
        };
        self.panel.active = false;
        self.note(why);
        let direct = self.direct.tab.filter(|_| self.direct.here);
        self.switch_tab(direct.or(self.parts.list_tab));
        assert!(!self.panel.active, "out of the room");
    }

    fn switch_tab(&mut self, index: Option<usize>) {
        let (Some(tabs), Some(index)) = (self.parts.tabs, index) else { return };
        let list = self.build.tree.node(tabs).props.tabs.clone();
        if index >= list.len() {
            return;
        }
        self.build.tree.node_mut(tabs).props.current_tab = index;
        for (at, (button, _)) in list.iter().enumerate() {
            self.build.tree.node_mut(*button).props.checked = at == index;
        }
        // The Game tab is for a game's room: dimmed outside one, as in NeoEE's screenshots.
        let in_room = matches!(self.network, Network::Hosting(_) | Network::Joined { .. });
        if let Some((button, _)) = self.parts.room_tab.and_then(|at| list.get(at)) {
            self.build.tree.node_mut(*button).props.enabled = in_room;
        }
        self.build.tree.relayout(tabs);
        self.build.tree.settle();
        assert_eq!(self.build.tree.node(tabs).props.current_tab, index, "shown");
    }
}

/// What Start leads to: the game over the original's protocol (`won::game`).
impl LanSession {
    /// The host started: the game port opens for the room's game, the lobby kept beside it.
    fn connect_hosted(&mut self) {
        let Network::Hosting(lobby) = std::mem::replace(&mut self.network, Network::Idle) else {
            return;
        };
        // The host stops serving its file as the game starts (`TryStartGameHook` 006790c9).
        self.serving = None;
        let address = self.own_address();
        match Connecting::host(&self.here, lobby, (address, self.game_port)) {
            Ok(mut connecting) => {
                connecting.downloads.clone_from(&self.downloads);
                connecting.chosen = self.chosen.take();
                self.network = Network::Connecting(Box::new(connecting));
                self.note(START_NOTE);
            }
            Err(error) => self.back_to_list(&format!("the game could not start: {error}")),
        }
        assert!(!matches!(self.network, Network::Hosting(_)), "the lobby handed on");
    }

    /// The host started: this joiner joins the game at its host's lobby address.
    fn connect_joined(&mut self) {
        let Network::Joined { lobby, guest, address } =
            std::mem::replace(&mut self.network, Network::Idle)
        else {
            return;
        };
        self.fetch = None;
        self.host_lobby = Some(address);
        let host = (address.ip(), self.game_port);
        let words = dialogs::scoped(&self.build, "RoutingLogic", "GameDissolvedDetails");
        match Connecting::guest(&self.here, Some((lobby, guest)), host, &self.name) {
            Ok(mut connecting) => {
                connecting.dissolved = Some(words).filter(|words| !words.is_empty());
                connecting.downloads.clone_from(&self.downloads);
                self.network = Network::Connecting(Box::new(connecting));
                self.note(START_NOTE);
            }
            Err(error) => {
                eprintln!("LAN: could not join the game: {error}");
                self.back_to_list(&format!("could not join the game: {error}"));
                self.message("", &format!("Could not join the game: {error}."));
            }
        }
        assert!(!matches!(self.network, Network::Joined { .. }), "the lobby handed on");
    }

    /// The original's command line (`ParseCommandLine_00522a36`): `-hostgame "PLAYER" "GAME"`
    /// hosts a game named GAME as PLAYER (`CommandLineHostGame_005227e4`, the join or host
    /// action with 0) and `-joinbyip "PLAYER" "ADDRESS"` joins the game at ADDRESS's game port
    /// as PLAYER, with no lobby (`CommandLineJoinByIp_0052290d`, the action with 2). The
    /// original's host by command line has no room to fill its blocks, so it refuses everybody
    /// (`notes/network_transport.md` 6); the port's host is this screen's room **[port]**.
    pub fn command(&mut self, player: &str, command: &crate::command_line::Network) {
        if !player.is_empty() {
            self.name = player.to_owned();
        }
        match command {
            crate::command_line::Network::Host(game) => self.host_named(game),
            crate::command_line::Network::JoinByIp(address) => self.join_by_ip(address),
        }
        assert!(!self.name.is_empty(), "a name to play by");
    }

    /// Joins the game at `address`'s game port with no lobby: the connection requests, then
    /// the host's blocks and its start as a lobby's joiner hears them. An address that is not
    /// one leaves the list with a note.
    fn join_by_ip(&mut self, address: &str) {
        let Ok(ip) = address.trim().parse::<std::net::IpAddr>() else {
            self.note(&format!("not an address: {address}"));
            return;
        };
        self.network = Network::Idle;
        match Connecting::guest(&self.here, None, (ip, self.game_port), &self.name) {
            Ok(mut connecting) => {
                connecting.downloads.clone_from(&self.downloads);
                self.network = Network::Connecting(Box::new(connecting));
                self.note(START_NOTE);
                self.tell_changed_files(crate::fingerprint_shown::warning());
            }
            Err(error) => self.back_to_list(&format!("could not join the game: {error}")),
        }
        assert!(!matches!(self.network, Network::Hosting(_)), "no room hosted");
        assert!(!matches!(self.network, Network::Joined { .. }), "no lobby joined");
    }

    /// The game started and connected, for the app to build and play; the screen is done.
    pub fn take_started(&mut self) -> Option<Started> {
        let started = self.started.take();
        assert!(self.started.is_none(), "taken once");
        assert!(started.as_ref().is_none_or(|s| s.own >= 1), "a world player");
        started
    }

    /// The connecting phase ends without a game: back to the room, or to the list
    /// ([`Connecting::give_up`]).
    fn stop_connecting(&mut self) {
        let network = std::mem::replace(&mut self.network, Network::Idle);
        let Network::Connecting(connecting) = network else {
            self.network = network;
            return;
        };
        match (connecting.give_up(), self.host_lobby) {
            (Back::Host(lobby), _) => self.network = Network::Hosting(lobby),
            (Back::Guest(lobby, guest), Some(address)) => {
                self.network = Network::Joined { lobby, guest, address };
            }
            _ => self.back_to_list("you cancelled connecting"),
        }
        if matches!(self.network, Network::Hosting(_) | Network::Joined { .. }) {
            self.switch_tab(self.parts.room_tab);
        }
        assert!(!matches!(self.network, Network::Connecting(_)), "given up");
        assert!(self.started.is_none(), "no game");
    }

    /// The connecting phase's look at the network: its notes into the chat, the game handed
    /// on once loading starts, a failure back to the list.
    fn poll_connecting(&mut self) {
        let Network::Connecting(connecting) = &mut self.network else { return };
        let result = connecting.poll();
        let (notes, cancelled) = (std::mem::take(&mut connecting.notes), connecting.cancelled());
        let (hosts, dismissed) = (connecting.hosts(), connecting.dismissed);
        for note in notes {
            eprintln!("LAN: {note}");
            self.note(&note);
        }
        match result {
            Ok(Some(started)) => {
                eprintln!("LAN: loading the game");
                self.note("loading the game");
                self.started = Some(started);
                self.network = Network::Idle;
                self.modal = None;
            }
            // The host cancelled: the dialog closes and the joiner is in the room again.
            Ok(None) if cancelled => {
                self.modal = None;
                self.stop_connecting();
            }
            Ok(None) => self.show_connecting(),
            // The host's map cannot be made: nobody was told to load, so everybody is back in
            // the room, and the host reads why.
            Err(error) if hosts => {
                self.modal = None;
                self.stop_connecting();
                self.note(&error);
                self.message("", &error);
            }
            // Whatever ended it is said in a box: the note alone goes to the room's chat, which
            // the list hides.
            Err(error) => {
                eprintln!("LAN: the join ended: {error}");
                self.modal = None;
                self.back_to_list(&error);
                if let Some(string) = dismissed {
                    // The host's word for it (00401743): "The host of this game has gone away!"
                    // or "The server has removed you from the game.", and nothing for a removal
                    // that says nothing.
                    let dll = crate::hud::language_dll(&self.here);
                    let lines = crate::host_lines::Lines::read(dll.as_deref());
                    if let Some(text) = lines.of_dismissal(string) {
                        self.message("", &text);
                    }
                } else if error.starts_with(super::room::MISSING_MAP) {
                    self.message("", &error);
                } else {
                    self.message("", &format!("Could not join the game: {error}."));
                }
                // A game joined by its address alone that never answered: message 0x271c of
                // `EEClient::ShowConnectFailure` (004afee1, reason 0), which the original keeps
                // for a case that never comes (`won::game::guest_poll`) **[port]**.
                if error == super::game::NO_ANSWER {
                    let dll = crate::hud::language_dll(&self.here);
                    let text = crate::message_box::string(dll.as_deref(), CONNECT_FAILED);
                    self.message("", &text);
                }
            }
        }
        assert!(self.started.is_none() || matches!(self.network, Network::Idle), "handed on");
    }
}

/// What Start says in the room's chat.
const START_NOTE: &str = "the game starts: connecting";

/// Lines of the room's chat, each with who said it (nobody for the room's own), and the people
/// who joined this player's team (false) or left it (true).
type Heard = (Vec<lan::Line>, Vec<(String, bool)>);

/// What reached the host since the last look: the chat, who took a seat, who changed teams.
fn heard_as_host(lobby: &mut WonLobby) -> Heard {
    let notices = lobby.poll(&mut |_| {}).unwrap_or_default();
    let chat = lobby.take_chat();
    let change = lobby.host.take_team_change();
    let host = &lobby.host;
    let name = |id: u16| host.client(id).map(|c| lan::narrow(c.0)).unwrap_or_default();
    let mut lines = chat;
    for notice in notices {
        if let HostNotice::Seated { id, .. } = notice {
            let text = format!("{} joined the game", name(id));
            lines.push(lan::Line { sender: 0, flags: 0, target: 0, text });
        }
    }
    let teams: Vec<_> = change.into_iter().map(|(id, left)| (name(id), left)).collect();
    assert!(teams.len() <= 1, "one change a look");
    assert!(host.room().host(), "the host's room");
    (lines, teams)
}

/// What arrived from the network.
impl LanSession {
    fn poll(&mut self) {
        if matches!(self.network, Network::Connecting(_)) {
            self.poll_connecting();
            return;
        }
        let mut lines: Vec<lan::Line> = Vec::new();
        let mut teams: Vec<(String, bool)> = Vec::new();
        let mut ended: Option<String> = None;
        let mut explained: Option<(&str, &str, &str)> = None;
        let mut joining = false;
        let refusal = std::cell::Cell::new(None::<(u16, bool)>);
        let (mut seated, mut named, mut start) = (false, false, false);
        match &mut self.network {
            Network::Idle | Network::Connecting(_) => {}
            Network::Browsing(_) => {
                self.poll_browser();
                self.show_network();
                return;
            }
            Network::Hosting(lobby) => {
                (lines, teams) = heard_as_host(lobby);
                let quiet = lobby.unheard();
                if self.unheard.is_some_and(|wait| quiet.is_some_and(|quiet| quiet >= wait)) {
                    self.unheard = None;
                    self.note(NOBODY_HEARD);
                }
            }
            Network::Joined { lobby, guest, .. } => match lobby.pump(guest) {
                Err(error) => {
                    // A host that closes the connection on a seated joiner has removed it.
                    if guest.phase() == Phase::Seated {
                        explained = Some(("StagingLogic", "KickedTitle", "KickedDetails"));
                    }
                    ended = Some(error);
                }
                Ok(heard) => {
                    for heard in heard {
                        lines.extend(heard.chat);
                        match heard.notice {
                            Notice::Seated { .. } => seated = true,
                            Notice::FileNamed => named = true,
                            Notice::TeamChanged { id, left } => {
                                teams.push((
                                    lobby.names.get(&id).cloned().unwrap_or_default(),
                                    left,
                                ));
                            }
                            Notice::Start => start = true,
                            // Started and cancelled between two looks.
                            Notice::ConnectCancelled => start = false,
                            Notice::Closed => {
                                ended = Some("the host closed the game".to_owned());
                                explained = Some((
                                    "RoutingLogic",
                                    "GameDissolvedTitle",
                                    "GameDissolvedDetails",
                                ));
                            }
                            Notice::Removed { banned } => {
                                ended = Some("the host removed you from the game".to_owned());
                                explained = Some(if banned {
                                    ("StagingLogic", "BannedTitle", "BannedDetails")
                                } else {
                                    ("StagingLogic", "KickedTitle", "KickedDetails")
                                });
                            }
                            Notice::Refused { status } => {
                                ended = Some(format!("the game refused the join ({status:#x})"));
                                refusal.set(Some((status, false)));
                            }
                            Notice::RoomRefused { status } => {
                                ended = Some(format!("the game refused the join ({status:#x})"));
                                refusal.set(Some((status, true)));
                            }
                            _ => {}
                        }
                    }
                    joining = guest.phase() == Phase::Joining;
                    named |= seated && guest.room().plays_file();
                }
            },
        }
        assert!(refusal.get().is_none() || ended.is_some(), "a refused join is over");
        assert!(explained.is_none() || ended.is_some(), "only an end is explained");
        for line in lines {
            // The screen's own notes come from nobody.
            if line.sender == 0 {
                self.line("", &line.text);
            } else {
                self.hear(&line);
            }
        }
        for (name, left) in teams {
            self.team_news(&name, left);
        }
        if seated {
            self.switch_tab(self.parts.room_tab);
        }
        if seated && self.modal.as_ref().is_some_and(|m| m.purpose == Purpose::Joining) {
            self.modal = None;
        }
        if let Some(why) = ended {
            self.modal = None;
            self.back_to_list(&why);
            if let Some((status, room)) = refusal.get() {
                if let Some((title, body)) = self.refusal_texts(status, room) {
                    self.message(&title, &body);
                }
                // A wrong password is asked for again once that is read (007cf322 sets the
                // question's flag, and 007cf357 goes round).
                let again =
                    self.joining.is_some() && (status, room) == (JOIN_WRONG_PASSWORD, false);
                if let Some(modal) = self.modal.as_mut().filter(|_| again) {
                    modal.purpose = Purpose::WrongPassword;
                }
            } else if let Some((scope, title, body)) = explained {
                self.message_by_key(scope, title, body);
            }
        } else if joining {
            self.show_joining();
        } else if start {
            self.connect_joined();
        } else if named {
            self.start_fetch();
        }
        self.show_network();
    }

    /// The game list as the browser heard it, games in progress only when the options say.
    fn poll_browser(&mut self) {
        let Network::Browsing(browser) = &mut self.network else { return };
        let changed = browser.poll();
        let refused = browser.refused && !self.refusal_told;
        if changed {
            let show = self.options.flag(crate::won::options::Flag::GamesInProgress);
            self.heard =
                browser.listed().into_iter().filter(|game| show || !game.in_progress).collect();
            self.arrange();
        }
        self.poll_filters();
        self.poll_details();
        self.poll_direct();
        if refused {
            self.refusal_told = true;
            self.note(LAN_REFUSED);
            self.message("Local Network", LAN_REFUSED);
        }
        assert!(matches!(self.network, Network::Browsing(_)), "still browsing");
        let show = self.options.flag(crate::won::options::Flag::GamesInProgress);
        assert!(show || self.listed.iter().all(|g| !g.in_progress), "filtered");
    }

    /// Shows what the network holds: the game list, or the room, its people and its chat.
    fn show_network(&mut self) {
        self.show_games();
        self.show_direct();
        let tree = &mut self.build.tree;
        if let Some(output) = self.parts.chat_output {
            tree.node_mut(output).props.rows = self.chat.iter().map(|l| vec![l.clone()]).collect();
        }
        if let Some(output) = self.parts.team_output {
            let rows = self.team_chat.iter().map(|l| vec![l.clone()]).collect();
            tree.node_mut(output).props.rows = rows;
        }
        let (names, people, own_ready, host, all_ready) = match &self.network {
            Network::Hosting(lobby) => {
                let host = &lobby.host;
                let name_of =
                    |id: u16| host.client(id).map(|c| lan::narrow(c.0)).unwrap_or_default();
                let names = slot_names(host.room(), &name_of);
                let ready = |id: u16| host.client(id).is_some_and(|c| c.1.is_some_and(|r| r.ready));
                let people: Vec<(String, bool)> =
                    host.client_ids().map(|id| (name_of(id), ready(id))).collect();
                let records: Vec<bool> = host
                    .client_ids()
                    .filter_map(|id| host.client(id).and_then(|c| c.1.map(|r| r.ready)))
                    .collect();
                (names, people, false, true, !records.is_empty() && records.iter().all(|r| *r))
            }
            Network::Joined { lobby, guest, .. } => {
                let name_of = |id: u16| lobby.names.get(&id).cloned().unwrap_or_default();
                let names = slot_names(guest.room(), &name_of);
                let ready = |id: u16| guest.record(id).is_some_and(|r| r.ready);
                let people: Vec<(String, bool)> =
                    guest.client_ids().map(|id| (name_of(id), ready(id))).collect();
                let (_, you) = guest.ids();
                let records: Vec<bool> =
                    guest.client_ids().filter_map(|id| guest.record(id).map(|r| r.ready)).collect();
                let all = !records.is_empty() && records.iter().all(|r| *r);
                (names, people, guest.record(you).is_some_and(|r| r.ready), false, all)
            }
            Network::Idle | Network::Browsing(_) | Network::Connecting(_) => {
                self.heard_room = None;
                return;
            }
        };
        self.sound_room(people.len(), all_ready);
        if let Some(list) = self.parts.people {
            // Whoever is ready has a tick (`GameUserListCtrl`'s `CodeImage: Ready`).
            // The captain is the first row, with the captain's icon (`UserListCtrl`'s
            // `CodeImage: Captain`, `original-lan-room-host.png`'s red star).
            // `UserListCtrl`'s scope, which the game's user list reads its icons from.
            let scope = self.build.resources.get("userlistctrl");
            let captain = match scope.and_then(|s| s.get("captainingame")) {
                Some(super::build::Value::Image(path)) => path.clone(),
                _ => CAPTAIN_ICON.to_owned(),
            };
            let ignored = match scope.and_then(|s| s.get("ignored")) {
                Some(super::build::Value::Image(path)) => Some(path.clone()),
                _ => None,
            };
            let tick =
                match self.build.resources.get("gameuserlistctrl").and_then(|s| s.get("ready")) {
                    Some(super::build::Value::Image(path)) => Some(path.clone()),
                    _ => None,
                };
            let tall = self.art.image(&captain).map_or(0, |image| image.height);
            let tree = &mut self.build.tree;
            let icons = people.iter().enumerate().map(|(row, (name, ready))| {
                let unheard = self.options.ignores(name).then(|| ignored.clone()).flatten();
                let ready = ready.then(|| tick.clone()).flatten();
                unheard.or_else(|| (row == 0).then(|| captain.clone())).or(ready)
            });
            tree.node_mut(list).props.row_icons = icons.collect();
            tree.node_mut(list).props.row_icon_height = tall;
            tree.node_mut(list).props.rows = people.into_iter().map(|(n, _)| vec![n]).collect();
        }
        self.person = Person { names, ready: own_ready };
        self.panel.active = true;
        let room = self.room_state().cloned().expect("in a room");
        self.panel.update_all(&mut self.build.tree, &room);
        self.panel.update_players(&mut self.build.tree, &room, &self.person);
        self.panel.show_extra_rows(&mut self.build.tree, &room);
        self.label_buttons(host, own_ready);
        self.show_room_parts(host);
        self.tell_missing_map(super::room::refused_map(&room, &self.generators), own_ready);
        self.tell_changed_files(crate::fingerprint_shown::warning());
        assert!(self.panel.active, "in the room");
    }

    /// Tells the person, once a visit to the screen, that their own game files are not copies
    /// RustEE knows, or not of the edition the room plays as (`warning`, none when they are or are still being read): a line of the room's
    /// chat that nobody else sees, and nothing is refused **[port]**. The original refuses to play
    /// with such a copy (00537fe5, `notes/network_transport.md` 6). A joiner reads it once
    /// seated, since a refused join shows no room.
    fn tell_changed_files(&mut self, warning: Option<&str>) {
        let Some(warning) = warning.filter(|_| !self.files_told) else { return };
        if matches!(&self.network, Network::Joined { guest, .. } if guest.phase() != Phase::Seated)
        {
            return;
        }
        assert!(!warning.is_empty(), "words");
        self.files_told = true;
        self.note(warning);
        assert!(!self.chat.is_empty(), "in the chat, with no box to click");
    }

    /// Tells the person once that the room's map type is one this computer cannot make
    /// (`missing`), and takes back a joiner's Ready, so that the host cannot start without this person **[port]**: the
    /// original says nothing and plays another map ([`room::Room::missing_map`]).
    fn tell_missing_map(&mut self, missing: Option<String>, ready: bool) {
        if missing == self.missing_map {
            return;
        }
        self.missing_map.clone_from(&missing);
        let Some(name) = missing else { return };
        if let Network::Joined { lobby, guest, .. } = &mut self.network
            && ready
        {
            _ = guest.ready(false, lobby.as_mut());
        }
        let text = super::room::missing_map_text(&name);
        self.note(&text);
        self.message("", &text);
        assert_eq!(self.missing_map, Some(name), "told once");
    }

    /// The lobby's event sounds for the room now (`crate::interface_sounds::room_sounds`),
    /// queued for the menus' speaker beside the clicks.
    fn sound_room(&mut self, people: usize, all_ready: bool) {
        let now = crate::interface_sounds::Room { people, all_ready };
        let since = self.ready_sounded.map(|at| at.elapsed().as_secs());
        let sounds = crate::interface_sounds::room_sounds(self.heard_room, now, since);
        for file in &sounds {
            if *file == crate::interface_sounds::ALL_READY {
                self.ready_sounded = Some(std::time::Instant::now());
            }
            if self.staging_sounds_on() {
                crate::interface_sounds::queue(&mut self.sounds, &file.to_lowercase());
            }
        }
        self.heard_room = Some(now);
        assert!(self.sounds.len() <= crate::interface_sounds::QUEUE_MAX, "a bounded queue");
    }

    /// The room's game label ("Game: name", `RoomLabelCtrl` with `Prefix: @Game`) and Kick,
    /// which only the host may press and only with another person chosen in the user list.
    fn show_room_parts(&mut self, host: bool) {
        let prefix = dialogs::string(&self.build, "Game");
        if let Some(label) = self.parts.game_label {
            self.build.tree.node_mut(label).props.text = format!("{prefix}: {}", self.game_name);
        }
        let chosen = self.parts.people.map_or(-1, |l| self.build.tree.node(l).props.selected);
        let people = self.parts.people.map_or(0, |l| self.build.tree.node(l).props.rows.len());
        let other = usize::try_from(chosen).is_ok_and(|row| row >= 1 && row < people);
        if let Some(kick) = self.parts.kick {
            self.build.tree.node_mut(kick).props.enabled = host && other;
        }
        assert!(host || self.parts.kick.is_none_or(|k| !self.build.tree.node(k).props.enabled));
    }

    /// The room's two buttons as the person's part makes them: Start Game and Dissolve Game for
    /// the host, Ready (Not Ready once ready) and Leave Game for a joiner (their `FitText:`).
    fn label_buttons(&mut self, host: bool, ready: bool) {
        let tree = &mut self.build.tree;
        if let Some(start) = self.parts.start {
            let texts = tree.node(start).props.fit_text.clone();
            let index = if host {
                0
            } else if ready {
                2
            } else {
                1
            };
            if let Some(text) = texts.get(index) {
                tree.node_mut(start).props.text.clone_from(text);
            }
        }
        if let Some(leave) = self.parts.leave {
            let texts = tree.node(leave).props.fit_text.clone();
            if let Some(text) = texts.get(usize::from(host)) {
                tree.node_mut(leave).props.text.clone_from(text);
            }
        }
        assert!(!host || !ready, "the host is never ready");
    }

    /// The game list's rows: each game's name, its starting epoch and its map type
    /// (`EELobbyGetMapTypeText` 0067c448: the type's name for a random map, `GameType2` for
    /// every other game).
    fn show_games(&mut self) {
        let Some(list) = self.parts.games else { return };
        let rows: Vec<Vec<String>> = self
            .listed
            .iter()
            .map(|game| {
                vec![
                    String::new(),
                    String::new(),
                    game.name.clone(),
                    self.epoch_text(game),
                    self.map_text(game),
                    header::players_text(game),
                ]
            })
            .collect();
        let (count, heard) = (rows.len(), self.heard.len());
        let beside = self.listed.iter().map(|game| self.game_row(game)).collect();
        let props = &mut self.build.tree.node_mut(list).props;
        (props.rows, props.game_rows) = (rows, beside);
        if let Some(summary) = self.parts.summary {
            let template = dialogs::string(&self.build, "ListSummary");
            let text =
                template.replace("<s1>", &count.to_string()).replace("<s2>", &heard.to_string());
            self.build.tree.node_mut(summary).props.text = text;
        }
        // Join Game waits for a game to be chosen, as NeoEE's greyed button does.
        let chosen = usize::try_from(self.build.tree.node(list).props.selected)
            .is_ok_and(|row| row < self.listed.len());
        if let Some(join) = self.parts.join {
            self.build.tree.node_mut(join).props.enabled = chosen;
        }
        assert!(self.build.tree.node(list).props.rows.len() == self.listed.len(), "a row a game");
    }

    /// A listed game's starting epoch, as the room's panel names it (0067c367).
    fn epoch_text(&self, game: &Listed) -> String {
        self.item_of(room::STARTING_EPOCH, game.options[0]).unwrap_or_default()
    }

    /// A listed game's map type: its name for a random map, else the saved game's text
    /// (0067c448).
    fn map_text(&self, game: &Listed) -> String {
        if game.options[1] == 0 {
            let place = game.options[2];
            let known = self.generators.get(usize::from(place)).cloned();
            known.unwrap_or_else(|| super::room::missing_map_name(u32::from(place)))
        } else {
            dialogs::scoped(&self.build, "GameOptionsCtrl", "GameType2")
        }
    }

    /// The text of option `option`'s combo entry `value`, as the room's panel lists them.
    fn item_of(&self, option: u8, value: u8) -> Option<String> {
        let combo = self.panel.options.get(usize::from(option)).copied().flatten()?;
        self.build.tree.node(combo).props.items.get(usize::from(value)).cloned()
    }
}

/// Each slot's person's name, by the client seated in it.
pub(super) fn slot_names(
    room: &room::Room,
    name_of: &dyn Fn(u16) -> String,
) -> [String; room::ROWS as usize] {
    let names: [String; room::ROWS as usize] = std::array::from_fn(|row| {
        let row = u8::try_from(row).expect("ten");
        room.slot(row).filter(|s| s.client != 0).map(|s| name_of(s.client)).unwrap_or_default()
    });
    assert_eq!(names.len(), usize::from(room::ROWS), "a name a slot");
    names
}

#[cfg(test)]
mod order_noise_tests;

#[cfg(test)]
pub(crate) mod party_tests;
#[cfg(test)]
mod storm_places;
#[cfg(test)]
pub(crate) use party_tests::order as party_order;

#[cfg(test)]
pub(crate) mod tests {
    use super::super::game_rows::Under;
    use super::*;

    /// The folder whose `game` the screens are drawn from: the checkout's, or the one
    /// `WON_LOOK_ROOT` names (NeoEE's lobby scripts, say).
    pub(super) fn here() -> std::path::PathBuf {
        let checkout = || std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::env::var_os("WON_LOOK_ROOT").map_or_else(checkout, Into::into)
    }

    /// Writes a session's screen as a BMP under `game/compare/ui-screens/`, or prints it as
    /// numbered base64 lines with `WON_PRINT_CAPTURE` set (as `won::tests` does).
    pub(crate) fn capture(session: &LanSession, name: &str) {
        let (pixels, (width, height)) = session.pixels();
        let mut rgb: Vec<[u8; 3]> =
            pixels.iter().map(|p| p.to_be_bytes()).map(|[_, r, g, b]| [r, g, b]).collect();
        let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
        let image = view::Image { width, height, pixels: &mut rgb };
        let mut out = vec![0u8; view::bmp_bytes(width, height) as usize];
        view::write_bmp(&image, &mut out);
        if std::env::var_os("WON_PRINT_CAPTURE").is_some() {
            let text = super::super::tests::base64(&out);
            for (index, chunk) in text.as_bytes().chunks(4096).enumerate() {
                eprintln!("CAPTURE {name} {index} {}", String::from_utf8_lossy(chunk));
            }
            return;
        }
        let folder = here().join("game/compare/ui-screens");
        let _ = std::fs::create_dir_all(&folder);
        std::fs::write(folder.join(name), out).unwrap();
    }

    fn frames(
        sessions: &mut [&mut LanSession],
        count: u32,
        size: (u32, u32),
        until: &dyn Fn(&[&mut LanSession]) -> bool,
    ) {
        for _ in 0..count {
            for at in 0..sessions.len() {
                sessions[at].frame(&[], size);
                share_game_port(sessions);
            }
            if until(sessions) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A test's host opens its game port where the OS chooses (its `game_port` 0), so no other
    /// program can take it first; once it is bound, every other session is told, before it
    /// hears the host's Start.
    pub(super) fn share_game_port(sessions: &mut [&mut LanSession]) {
        let hosted = |session: &LanSession| match &session.network {
            Network::Connecting(connecting) => connecting.game_port(),
            _ => None,
        };
        let Some(port) = sessions.iter().find_map(|s| hosted(s)) else { return };
        for session in sessions.iter_mut().filter(|s| hosted(s).is_none()) {
            session.game_port = port;
        }
        assert!(port != 0, "bound");
        assert!(sessions.iter().all(|s| hosted(s).is_some() || s.game_port == port), "told");
    }

    pub(super) fn seated(session: &LanSession) -> bool {
        matches!(&session.network, Network::Joined { guest, .. } if guest.phase() == Phase::Seated)
    }

    /// The game list's details, on the list of `joiner` whose first game is `host`'s.
    fn a_row_opens_and_closes(host: &mut LanSession, joiner: &mut LanSession, size: (u32, u32)) {
        let games = joiner.parts.games.expect("the game list");
        // A click in the first column opens the row, selects nothing, and the host's answer
        // shows its options and its people under it; the next click closes it.
        let place = screen_rect(&joiner.build.tree, joiner.screen, games);
        joiner.pointer = (place.x + 20, place.y + 5);
        // Each cell has a column, side by side: the columns the LAN list hides take none.
        let columns = super::super::controls::list_columns(&joiner.build.tree, games);
        assert_eq!(columns.len(), joiner.build.tree.node(games).props.rows[0].len());
        assert!(columns.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0), "{columns:?}");
        joiner.pick_game(games);
        let under = |s: &LanSession| {
            let games = s.parts.games.expect("the game list");
            s.build.tree.node(games).props.game_rows[0].under.clone()
        };
        let asked = dialogs::scoped(&joiner.build, "ServerListCtrl", "Querying");
        assert_eq!(under(joiner), Some(Under::Text(asked)));
        assert_eq!(joiner.build.tree.node(games).props.selected, -1);
        let mut both = [&mut *host, &mut *joiner];
        let answered = |s: &[&mut LanSession]| matches!(under(s[1]), Some(Under::Details(_)));
        frames(&mut both, 400, size, &answered);
        let Some(Under::Details(shown)) = under(joiner) else { panic!("no answer") };
        assert_eq!(shown.players, ["Host"]);
        let text = |key: &str| dialogs::scoped(&joiner.build, "GameOptionsCtrl", key);
        assert_eq!(shown.columns[0][0], text("GameType"));
        assert_eq!(shown.columns[1][0], text("GameType1"));
        // As the host's room opened (`LanSession::opening_options`).
        let opened = |option: u8| host.room_state().expect("the room").option(option);
        let size_name = format!("MapSize{}", opened(room::MAP_SIZE) + 1);
        assert_eq!(shown.columns[1][1], text(&size_name));
        assert_eq!(shown.columns[3][6], opened(room::WONDERS).to_string());
        assert!(!shown.players_label.is_empty());
        capture(joiner, "port-lan-list-details.bmp");
        // The details reach the picture: closing the row changes what is drawn under it.
        let drawn = |s: &LanSession| {
            let (pixels, (width, _)) = s.pixels();
            let (first, last) = (place.y + 30, place.y + 120);
            let at = |y: i32| usize::try_from(y * width).expect("on the screen");
            pixels[at(first)..at(last)].to_vec()
        };
        let open = drawn(joiner);
        joiner.pick_game(games);
        assert_eq!(under(joiner), None);
        joiner.frame(&[], size);
        assert_ne!(drawn(joiner), open, "the details were drawn");
    }

    /// The chat's lines about people joining and leaving one's team.
    fn team_changes_are_told(host: &mut LanSession, joiner: &mut LanSession, size: (u32, u32)) {
        // The joiner taking the host's team is news to the host, and the host leaving it then is
        // news to the joiner; nobody is told of their own change.
        let choose = |session: &mut LanSession, row: usize, team: i32| {
            let combo = session.panel.rows[row][1].expect("the team combo");
            session.build.tree.node_mut(combo).props.selected = team;
            session.room_action(&Action::Selected { combo, entry: team });
        };
        let news = |s: &LanSession, name: &str, text: &str| {
            s.chat.iter().any(|l| l.contains(name) && l.contains(text))
        };
        choose(host, 0, 1);
        let mut both = [&mut *host, &mut *joiner];
        let team =
            |s: &LanSession, slot| s.room_state().and_then(|r| r.slot(slot)).map(|s| s.options[1]);
        frames(&mut both, 300, size, &|s| team(s[1], 0) == Some(1));
        choose(joiner, 1, 1);
        let mut both = [&mut *host, &mut *joiner];
        frames(&mut both, 300, size, &|s| news(s[0], "Al", "has joined your team."));
        assert!(news(host, "Al", "has joined your team."), "{:?}", host.chat);
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| team(s[1], 1) == Some(1));
        choose(host, 0, 2);
        let mut both = [&mut *host, &mut *joiner];
        frames(&mut both, 300, size, &|s| news(s[1], "Host", "has left your team."));
        assert!(news(joiner, "Host", "has left your team."), "{:?}", joiner.chat);
        assert!(!news(joiner, "Al", "your team."), "{:?}", joiner.chat);
    }

    /// After [`team_changes_are_told`] the two are on different teams: a team line reaches its
    /// sender alone, marked "(Team)"; a whisper reaches both, each in its own words; `/r`
    /// answers it; a name nobody has is refused.
    fn team_lines_and_whispers_reach_their_own(
        host: &mut LanSession,
        joiner: &mut LanSession,
        size: (u32, u32),
    ) {
        assert!(joiner.parts.team_input.is_some(), "the Team Chat tab");
        let has = |s: &LanSession, words: &[&str]| {
            s.chat.iter().any(|l| words.iter().all(|w| l.contains(w)))
        };
        joiner.say_typed("ours", true);
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[1], &["(Team)", "ours"]));
        assert!(has(joiner, &["(Team)", "Al", "ours"]), "{:?}", joiner.chat);
        assert!(joiner.team_chat.iter().any(|l| l.contains("ours")), "the tab keeps it");
        joiner.say("/w Host psst");
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[0], &["psst"]));
        assert!(has(host, &["Al", "whispers to you", "psst"]), "{:?}", host.chat);
        assert!(!has(host, &["ours"]), "another team's line: {:?}", host.chat);
        host.say("/r what");
        assert!(has(host, &["You whisper to Al", "what"]), "{:?}", host.chat);
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[1], &["what"]));
        assert!(has(joiner, &["Host", "whispers to you", "what"]), "{:?}", joiner.chat);
        host.say("/w Nobody hello");
        assert!(has(host, &["Client not found: Nobody"]), "{:?}", host.chat);
    }

    /// Two LAN screens in one process over loopback, on the real ports: one hosts, the other
    /// finds the game in its list, joins and is seated; a chat line, the host's map size and
    /// the joiner's colour go through the room and show on both; the joiner says Ready and the
    /// host starts. Both rooms are captured. The lobby takes free ports, not the original's.
    /// Skipped without the user's lobby scripts.
    #[test]
    fn a_host_and_a_joiner_meet_in_the_room() {
        let size = (1920, 1080);
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
        // The start opens the game's UDP port where the OS chooses, never the original's 33334.
        host.game_port = 0;
        host.host();
        assert!(matches!(host.network, Network::Hosting(_)), "hosting: {:?}", host.chat);
        let mut joiner = LanSession::open_on(&here(), ("Al", size), host.ports).unwrap();
        joiner.game_port = 0;
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        assert_eq!(joiner.listed.first().map(|g| g.name.as_str()), Some("Host's game"));
        // A random map's row names its type, any other game's the saved game's text (0067c448).
        let games = joiner.parts.games.expect("the game list");
        let saved = dialogs::scoped(&joiner.build, "GameOptionsCtrl", "GameType2");
        assert!(!saved.is_empty(), "a text of the lobby's");
        for (game_type, shown) in
            [(0, joiner.generators[1].clone()), (1, saved.clone()), (2, saved)]
        {
            joiner.listed[0].options = [0, game_type, 1];
            joiner.show_games();
            assert_eq!(joiner.build.tree.node(games).props.rows[0][4], shown);
        }
        capture(&joiner, "port-lan-list-live.bmp");
        a_row_opens_and_closes(&mut host, &mut joiner, size);
        // The rest of the row's line selects the game.
        let place = screen_rect(&joiner.build.tree, joiner.screen, games);
        joiner.pointer = (place.x + 300, place.y + 5);
        joiner.pick_game(games);
        assert_eq!(joiner.build.tree.node(games).props.selected, 0);
        // A second click at once joins it.
        joiner.pick_game(games);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        assert!(seated(&joiner), "seated");
        joiner.say("hello");
        let map_size = host.panel.options[usize::from(room::MAP_SIZE)].expect("the map size");
        host.build.tree.node_mut(map_size).props.selected = 3;
        host.room_action(&Action::Selected { combo: map_size, entry: 3 });
        let colour = joiner.panel.rows[1][2].expect("the joiner's colour button");
        joiner.room_action(&Action::Colour { button: colour, colour: 6 });
        let mut both = [&mut host, &mut joiner];
        let held = |s: &LanSession| s.room_state().and_then(|r| r.slot(1)).map(|s| s.options[2]);
        frames(&mut both, 300, size, &|s| {
            s[0].chat.iter().any(|l| l == "Al: hello")
                && s[1].room_state().is_some_and(|r| r.option(room::MAP_SIZE) == 3)
                && held(s[0]) == Some(6)
                && held(s[1]) == Some(6)
        });
        assert!(host.chat.iter().any(|l| l == "Al: hello"), "{:?}", host.chat);
        assert_eq!(joiner.room_state().map(|r| r.option(room::MAP_SIZE)), Some(3));
        let rooms = (host.room_state().cloned(), joiner.room_state().cloned());
        assert_eq!(
            (held(&host), held(&joiner)),
            (Some(6), Some(6)),
            "{rooms:#?} {:?}",
            joiner.chat
        );
        assert_eq!(host.person.names[1], "Al", "the host shows the joiner's name");
        team_changes_are_told(&mut host, &mut joiner, size);
        team_lines_and_whispers_reach_their_own(&mut host, &mut joiner, size);
        emotes_show_and_the_ignored_are_not_heard(&mut host, &mut joiner, size);
        // Ready puts a tick beside the joiner's name on both screens, where nothing was.
        let ticked = |s: &LanSession| {
            let list = s.parts.people.expect("the user list");
            let icon = s.build.tree.node(list).props.row_icons.get(1).cloned().flatten();
            icon.is_some_and(|i| i.to_lowercase().contains("check"))
        };
        assert!(!ticked(&host) && !ticked(&joiner), "not ready yet");
        joiner.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 200, size, &|_| false);
        assert!(ticked(&host) && ticked(&joiner), "a tick on both");
        capture(&host, "port-lan-room-host-live.bmp");
        capture(&joiner, "port-lan-room-joiner-live.bmp");
        host.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 200, size, &|s| s[1].chat.iter().any(|l| l == START_NOTE));
        assert!(joiner.chat.iter().any(|l| l == START_NOTE), "{:?}", joiner.chat);
    }

    /// `/e` typed by one shows as an emote to both; `/ignore` drops that person's lines of
    /// every kind and marks them in the user list, `/ignore` alone lists them, and `/ignore`
    /// again hears them.
    fn emotes_show_and_the_ignored_are_not_heard(
        host: &mut LanSession,
        joiner: &mut LanSession,
        size: (u32, u32),
    ) {
        let has =
            |s: &LanSession, words: &[&str]| words.iter().all(|w| s.chat.join("|").contains(w));
        (host.options_dir, joiner.options_dir) = (None, None);
        let typed = |s: &mut LanSession, text: &str| s.say_typed(text, false);
        typed(joiner, "/e waves");
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[0], &["waves"]));
        assert!(has(host, &["Al", "waves"]) && !has(host, &["Al: ", "/e"]), "{:?}", host.chat);
        assert!(!host.chat.iter().any(|l| l.contains("Al: waves")), "{:?}", host.chat);
        typed(host, "/ignore al");
        assert!(host.options.ignores("Al"), "{:?}", host.chat);
        typed(joiner, "unheard");
        typed(joiner, "/me unseen");
        typed(joiner, "/w Host unwhispered");
        typed(host, "marker");
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[1], &["marker"]));
        for word in ["unheard", "unseen", "unwhispered"] {
            assert!(!has(host, &[word]), "{:?}", host.chat);
        }
        typed(host, "/ignore");
        assert!(has(host, &["Ignore List: ", "Al"]), "{:?}", host.chat);
        let list = host.parts.people.expect("the user list");
        let icon = host.build.tree.node(list).props.row_icons.get(1).cloned().flatten();
        assert!(icon.is_some_and(|i| i.to_lowercase().contains("ignored")), "the icon");
        typed(host, "/i Al");
        assert!(!host.options.ignores("Al"));
        typed(joiner, "again");
        frames(&mut [&mut *host, &mut *joiner], 300, size, &|s| has(s[0], &["again"]));
        assert!(has(host, &["again"]), "{:?}", host.chat);
    }

    /// The build's and the rule files' numbers stand at the foot of the game list and of the
    /// room, on this screen alone; captured for eyes.
    #[test]
    fn the_numbers_show_on_the_list_and_in_the_room() {
        for size in [(1920, 1080), (800, 600)] {
            let ports = lan::Ports::ANY;
            let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
            let lit = |session: &LanSession| {
                let (pixels, (width, height)) = session.pixels();
                let (width, height) =
                    (width.unsigned_abs() as usize, height.unsigned_abs() as usize);
                let foot = (height - height / 60..height).flat_map(|y| {
                    let row = &pixels[y * width + width * 2 / 5..y * width + width * 3 / 5];
                    row.iter().filter(|p| **p & 0x80_8080 == 0x80_8080)
                });
                foot.count()
            };
            host.frame(&[], size);
            capture(&host, &format!("port-lan-numbers-list-{}.bmp", size.0));
            assert!(lit(&host) > 100, "on the list: {}", lit(&host));
            host.host();
            host.frame(&[], size);
            capture(&host, &format!("port-lan-numbers-room-{}.bmp", size.0));
            assert!(lit(&host) > 100, "in the room: {}", lit(&host));
            assert!(host.chat.iter().all(|l| !l.contains("Build ")), "nothing sent or said");
        }
    }

    /// A person whose game files are not known copies reads so once, in the room they host, and a
    /// joiner in the room they join, once seated; the room stays open with no box over it, and the
    /// other person is told nothing. Known files, or files still being read, say nothing.
    #[test]
    fn changed_files_are_told_once_and_refuse_nobody() {
        let text = crate::known_files::warning(&crate::known_files::Differing {
            unknown: vec![],
            other: vec![world_builder::rule_files::Kind::Tables],
        });
        let text = text.expect("something differs");
        let size = (1920, 1080);
        let Some((mut host, mut joiner)) = ready_both(size) else { return };
        let told = |s: &LanSession| s.chat.iter().filter(|l| **l == text).count();
        host.tell_changed_files(None);
        assert_eq!((told(&host), host.files_told), (0, false), "nothing yet");
        for _ in 0..2 {
            joiner.tell_changed_files(Some(&text));
            frames(&mut [&mut host, &mut joiner], 3, size, &|_| false);
        }
        assert_eq!((told(&host), told(&joiner)), (0, 1), "the person alone, once");
        assert!(joiner.modal.is_none(), "nothing to click");
        assert!(seated(&joiner), "still in the room");
        host.tell_changed_files(Some(&text));
        assert_eq!(told(&host), 1);
        assert!(matches!(host.network, Network::Hosting(_)), "still hosting");
        host.frame(&[], size);
        capture(&host, "port-lan-changed-files.bmp");
    }

    /// The game list's horizontal bar: its right arrow and its thumb move the header's columns,
    /// which the rows follow, its foot stays clear of the rows, and nothing under it is clicked.
    #[test]
    fn the_game_list_scrolls_across() {
        let size = (1024, 768);
        let Ok(mut session) = LanSession::open_on(&here(), ("Guest", size), lan::Ports::ANY) else {
            return;
        };
        session.frame(&[], size);
        let list = session.parts.games.expect("a game list");
        let control = session.build.tree.holder(list).expect("its control");
        let header = session.build.tree.node(control).props.parts[0].expect("its header");
        let place = screen_rect(&session.build.tree, session.screen, control);
        let Some(bar) = scroll::across_bar(&session.build.tree, control, place) else {
            assert_eq!(session.build.tree.node(header).props.column_extra, 0, "all of it fits");
            return;
        };
        let rows = screen_rect(&session.build.tree, session.screen, list);
        let whole = scroll::turned(bar.rect);
        assert!(rows.bottom() <= whole.y, "{rows:?} over {whole:?}");
        let first = |s: &LanSession| super::super::controls::list_columns(&s.build.tree, list)[0].0;
        assert_eq!(first(&session), 0);
        let left = Button::Left;
        let press = |x: i32, to: i32| {
            let y = whole.y + 5;
            [
                Event::MouseMoved { x, y },
                Event::MouseDown { button: left, x, y },
                Event::MouseMoved { x: to, y },
                Event::MouseUp { button: left, x: to, y },
            ]
        };
        let arrow = whole.right() - 5;
        session.frame(&press(arrow, arrow), size);
        assert_eq!(first(&session), -scroll::SIDE.min(bar.most()), "an arrow's width");
        // Far enough in to be on the thumb where the arrow has moved it.
        let thumb = scroll::turned(bar.thumb()).x + 60;
        session.frame(&press(thumb, whole.right() * 2), size);
        assert_eq!(first(&session), -bar.most(), "dragged to the end");
        session.frame(&press(whole.right() - 30, 0), size);
        assert_eq!(first(&session), 0, "and back");
        assert_eq!(session.build.tree.node(list).props.selected, -1, "no game picked");
    }

    /// Captures the lobby at the screenshots' size, as NeoEE's: the list, then the room as
    /// host. For eyes (`game/compare/ui-screens/port-lan-look-*.bmp`); skipped without NeoEE's
    /// scripts.
    #[test]
    fn the_lobby_is_captured_at_the_size_of_neoees_screenshots() {
        let size = (3840, 2160);
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Unknown1500", size), ports) else {
            return;
        };
        host.frame(&[], size);
        capture(&host, "port-lan-look-list.bmp");
        host.host();
        host.frame(&[], size);
        capture(&host, "port-lan-look-room.bmp");
        // The dissolve confirmation, centred, with its two buttons.
        host.ask_to_leave();
        host.frame(&[], size);
        let modal = host.modal.clone().expect("the question is shown");
        assert_eq!(modal.purpose, Purpose::Dissolve);
        assert_eq!(modal.rect.x + modal.rect.width / 2, 1920, "centred across");
        assert!(modal.rect.width > 200 && modal.rect.width < 600, "{:?}", modal.rect);
        // The box is its buttons' row plus 90 (the back's pads 40, the script's 20 and the
        // second layout pass's 30), as the screenshot's 310 is 220 plus 90.
        let tree = &host.build.tree;
        let ok = descendant(tree, modal.dialog, "OKButton").map(|id| tree.node(id).rect);
        let cancel = descendant(tree, modal.dialog, "CancelButton").map(|id| tree.node(id).rect);
        let (ok, cancel) = (ok.expect("OK"), cancel.expect("Cancel"));
        assert_eq!(modal.rect.width, cancel.right() - ok.x + 90, "{modal:?} {ok:?} {cancel:?}");
        capture(&host, "port-lan-look-dissolve.bmp");
        // The strings the original's code reads: the kick from `StagingLogic` (007dbf90), the
        // refusals from `LobbyGameStatus` (00792ffc) and `LANLogic` (007cf4ae).
        let scoped = |scope: &str, key: &str| dialogs::scoped(&host.build, scope, key);
        assert_eq!(scoped("StagingLogic", "KickedTitle"), "Kicked");
        assert_eq!(scoped("StagingLogic", "KickedDetails"), "You were kicked from the game.");
        let full = host.refusal_texts(2, true).expect("room full");
        assert_eq!(full, ("Join Game Error".to_owned(), "The game is full.".to_owned()));
        // Empire Earth's own statuses (006797a3).
        for (status, text) in [
            (10_000, "You are not a member of the saved game."),
            (0x2712, "files are either corrupt or not the correct version."),
        ] {
            let refused = host.refusal_texts(status, true).expect("a refusal");
            assert!(refused.1.ends_with(text), "{refused:?}");
        }
        let subnet = host.refusal_texts(3, false).expect("other subnet");
        assert_eq!(subnet.1, "You are not on the same subnet as the host.");
        assert!(host.refusal_texts(1, false).is_none(), "status 1 says nothing");
        // Cancel keeps the room; Escape cancels.
        host.frame(&[Event::KeyDown(KEY_ESCAPE)], size);
        assert!(host.modal.is_none() && matches!(host.network, Network::Hosting(_)));
        host.message_by_key("LobbyGameStatus", "GameFull", "GameFull");
        host.frame(&[], size);
        capture(&host, "port-lan-look-message.bmp");
        host.modal = None;
        host.open_file_dialog(true);
        host.frame(&[], size);
        capture(&host, "port-lan-look-file.bmp");
    }

    /// The file dialog of saved games (00677d6c): Delete asks, Cancel keeps the file and OK
    /// deletes it and lists the rest; a double click on a row loads it, which a file that is no
    /// saved game answers with the lobby's error. Scenarios have no Delete. The files are the
    /// test's own.
    #[test]
    fn the_file_dialog_deletes_a_saved_game_once_sure_and_a_double_click_loads() {
        let size = (1920, 1080);
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
        host.host();
        let root = std::env::temp_dir().join(format!("ee-file-dialog-{}", std::process::id()));
        let folder = root.join(modals::SAVED_GAMES);
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["a.ees", "b.ees"] {
            std::fs::write(folder.join(name), b"not a game").unwrap();
        }
        host.here.clone_from(&root);
        host.open_file_dialog(false);
        let names = |host: &LanSession| host.files.len();
        assert_eq!(names(&host), 2);
        let answer = |host: &mut LanSession, answer| {
            let modal = host.modal.clone().expect("a dialog");
            host.answered(&modal, answer);
        };
        let list = |host: &LanSession| {
            let dialog = host.modal.as_ref().expect("a dialog").dialog;
            descendant(&host.build.tree, dialog, "FileList").expect("the list")
        };
        answer(&mut host, Answer::Delete);
        assert_eq!(host.modal.as_ref().unwrap().kind, Kind::File, "nothing chosen");
        for (sure, left) in [(Answer::Cancel, 2), (Answer::Ok, 1)] {
            let files = list(&host);
            host.build.tree.node_mut(files).props.selected = 0;
            answer(&mut host, Answer::Delete);
            assert_eq!(host.modal.as_ref().unwrap().kind, Kind::OkCancel, "asks first");
            answer(&mut host, sure);
            assert_eq!(host.modal.as_ref().unwrap().kind, Kind::File, "the files again");
            assert_eq!(names(&host), left);
        }
        assert!(!folder.join("a.ees").exists() && folder.join("b.ees").exists());
        let (modal, files) = (host.modal.clone().unwrap(), list(&host));
        let place = screen_rect(&host.build.tree, modal.dialog, files);
        host.pointer = (modal.rect.x + place.x + 5, modal.rect.y + place.y + 5);
        host.pick_file(&modal, files);
        assert_eq!(host.build.tree.node(files).props.selected, 0);
        assert_eq!(host.modal.as_ref().unwrap().kind, Kind::File, "one click chooses");
        host.pick_file(&modal, files);
        assert_eq!(host.modal.as_ref().unwrap().kind, Kind::Status, "two load");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Logout (the top bar's `BackButton`) from the list closes the screen for the main menu;
    /// inside a room it asks the Dissolve Game question first and the screen stays open.
    #[test]
    fn logout_closes_the_list_and_asks_in_a_room() {
        let size = (1920, 1080);
        let ports = lan::Ports::ANY;
        let Ok(mut screen) = LanSession::open_on(&here(), ("Al", size), ports) else { return };
        let logout = screen.parts.logout.expect("the Logout button");
        assert!(!screen.take_closed(), "open at first");
        screen.clicked(logout);
        assert!(screen.take_closed(), "Logout from the list closes the screen");
        assert!(!screen.take_closed(), "reported once");
        screen.host();
        screen.clicked(logout);
        assert!(!screen.take_closed(), "in a room the question comes first");
        assert!(screen.modal.is_some(), "Dissolve Game's question");
    }

    /// Joining a game behind a password asks for it first, in a box that shows a star for each
    /// letter; Cancel stays on the list, a wrong password is refused, explained and asked for
    /// again in an empty box, and the right one seats the joiner.
    #[test]
    fn a_protected_game_asks_for_its_password() {
        let size = (1024, 768);
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
        host.host_with("Locked", 0, "key");
        let mut joiner = LanSession::open_on(&here(), ("Al", size), host.ports).unwrap();
        frames(&mut [&mut host, &mut joiner], 400, size, &|s| !s[1].listed.is_empty());
        assert_eq!(joiner.listed[0].flags & 1, 1, "listed as protected");
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let modal = joiner.modal.clone().expect("the question");
        assert_eq!((modal.kind, modal.purpose), (Kind::Password, Purpose::Password));
        assert!(matches!(joiner.network, Network::Browsing(_)), "nothing sent yet");
        joiner.frame(&[Event::KeyDown(KEY_ESCAPE)], size);
        assert!(joiner.modal.is_none(), "cancelled");
        assert!(matches!(joiner.network, Network::Browsing(_)), "still on the list");
        joiner.join();
        let input = descendant(&joiner.build.tree, modal.dialog, "PasswordInput").expect("a box");
        assert_eq!(joiner.build.tree.node(input).props.password_char, Some('*'));
        let typed = |text: &str| {
            let keys = text.chars().map(Event::Text);
            keys.chain([Event::KeyDown(KEY_RETURN)]).collect::<Vec<Event>>()
        };
        joiner.frame(&[Event::Text('a')], size);
        let stars = joiner.pixels().0.to_vec();
        joiner.frame(&[Event::KeyDown(KEY_BACKSPACE), Event::Text('b')], size);
        assert_eq!(joiner.pixels().0, stars, "one letter looks as another");
        joiner.frame(&typed("ad"), size);
        frames(&mut [&mut host, &mut joiner], 400, size, &|s| {
            s[1].modal.as_ref().is_some_and(|m| m.purpose == Purpose::WrongPassword)
        });
        assert_eq!(joiner.modal.as_ref().map(|m| m.kind), Some(Kind::Status), "it is explained");
        joiner.frame(&[Event::KeyDown(KEY_RETURN)], size);
        assert_eq!(joiner.modal.as_ref().map(|m| m.kind), Some(Kind::Password), "asked again");
        assert_eq!(joiner.build.tree.node(input).props.text, "", "in an empty box");
        // Wrong once more, and the message's button clicked rather than Return pressed.
        joiner.frame(&typed("bad"), size);
        frames(&mut [&mut host, &mut joiner], 400, size, &|s| {
            s[1].modal.as_ref().is_some_and(|m| m.purpose == Purpose::WrongPassword)
        });
        let told = joiner.modal.clone().expect("explained again");
        let button = ["OkButton", "CancelButton", "CloseButton"]
            .iter()
            .find_map(|name| descendant(&joiner.build.tree, told.dialog, name))
            .expect("a button");
        click_on(&mut joiner, (told.dialog, (told.rect.x, told.rect.y)), button);
        assert_eq!(joiner.modal.as_ref().map(|m| m.kind), Some(Kind::Password), "asked again");
        joiner.frame(&typed("key"), size);
        frames(&mut [&mut host, &mut joiner], 400, size, &|s| seated(s[1]));
        assert!(seated(&joiner), "seated by the right password");
        assert!(joiner.modal.is_none(), "nothing left to answer");
    }

    /// The host kicks a joiner: it is removed from the room, and the joiner is told. Dissolve
    /// Game asks first, and the joiner's game list shows the dissolved game's dialog.
    #[test]
    fn a_kicked_joiner_is_told_and_a_dissolved_game_asks_first() {
        let size = (1920, 1080);
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
        host.host();
        let mut joiner = LanSession::open_on(&here(), ("Al", size), host.ports).unwrap();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        assert!(seated(&joiner), "seated");
        let people = host.parts.people.expect("the user list");
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 50, size, &|_| false);
        let kick = host.parts.kick.expect("Kick");
        assert!(!host.build.tree.node(kick).props.enabled, "nobody chosen");
        host.build.tree.node_mut(people).props.selected = 0;
        host.show_network();
        assert!(!host.build.tree.node(kick).props.enabled, "the host itself is not kicked");
        host.build.tree.node_mut(people).props.selected = 1;
        host.show_network();
        assert!(host.build.tree.node(kick).props.enabled, "a joiner chosen");
        host.clicked(kick);
        assert_eq!(host.build.tree.node(people).props.selected, -1);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| s[1].modal.is_some());
        let kicked = format!("{}Al <c5>was kicked from the game.", super::super::controls::MARKUP);
        assert!(host.chat.contains(&kicked), "{:?}", host.chat);
        let modal = joiner.modal.clone().expect("the joiner is told");
        assert_eq!(modal.purpose, Purpose::Message);
        let title = descendant(&joiner.build.tree, modal.dialog, "TitleLabel").unwrap();
        assert_eq!(joiner.build.tree.node(title).props.text, "Kicked");
        assert!(matches!(joiner.network, Network::Browsing(_)), "back on the list");
        assert_eq!(
            host.room_state().map(|r| r.slot(1).is_some_and(|s| s.client != 0)),
            Some(false)
        );
    }

    /// A free UDP port on this machine for the game.
    /// A joiner without the host's scenario fetches it (`notes/network_transport.md` 3d): the
    /// host chooses a scenario with players for two once the joiner is seated and serves it on a free port
    /// (never the original's 33335); the joiner may not say Ready while it is missing, then
    /// downloads it into its own folder byte for byte, its row's download percent reaches 100
    /// in the host's room, and Ready goes through. A second state naming the same file finds
    /// it here. Skipped without the user's lobby scripts or the scenario.
    #[test]
    fn a_joiner_fetches_the_hosts_scenario() {
        let size = (1280, 720);
        let Some(source) = scenario_for(2) else { return };
        let bytes = std::fs::read(&source).unwrap();
        let name = source.file_name().unwrap();
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), ports) else { return };
        host.transfer_port = 0;
        host.host();
        let mut joiner = LanSession::open_on(&here(), ("Al", size), host.ports).unwrap();
        let downloads = std::env::temp_dir().join(format!("app-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&downloads);
        joiner.downloads.clone_from(&downloads);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        assert!(seated(&joiner), "seated");
        // A file with one person's player is refused, and the room goes on without it.
        let single = here().join("game/parity.scn");
        if super::super::game::places_of(&single) == Some(1) {
            host.choose_file(&single, true);
            assert!(host.serving.is_none(), "refused: {:?}", host.chat);
            assert!(host.chat.iter().any(|l| l.contains("room for 1 of the 2")), "{:?}", host.chat);
            assert!(!host.room_state().unwrap().plays_file(), "the game type went back");
            host.modal = None;
        }
        host.choose_file(&source, true);
        assert!(host.serving.is_some(), "served: {:?}", host.chat);
        let percent = |s: &LanSession| s.room_state().and_then(|r| r.slot(1)).map(|s| s.options[5]);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| s[1].fetch.is_some());
        assert!(!joiner.room_state().unwrap().may_be_ready(), "{:?}", joiner.chat);
        joiner.start_or_ready();
        assert!(joiner.chat.iter().any(|l| l.contains("not here yet")), "{:?}", joiner.chat);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 600, size, &|s| percent(s[0]) == Some(100) && percent(s[1]) == Some(100));
        assert_eq!((percent(&host), percent(&joiner)), (Some(100), Some(100)), "{:?}", joiner.chat);
        assert_eq!(std::fs::read(downloads.join(name)).unwrap(), bytes, "byte for byte");
        assert!(joiner.room_state().unwrap().may_be_ready());
        joiner.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        let ready = |s: &LanSession| match &s.network {
            Network::Hosting(lobby) => {
                lobby.host.client(2).is_some_and(|(_, r)| r.is_some_and(|r| r.ready))
            }
            _ => false,
        };
        frames(&mut both, 400, size, &|s| ready(s[0]));
        assert!(ready(&host), "the joiner is ready");
        // Counted again at Start: the file now seats one.
        if super::super::game::places_of(&single) == Some(1) {
            let chosen = host.chosen.replace(single);
            host.start_or_ready();
            let refusals = host.chat.iter().filter(|l| l.contains("room for 1 of the 2")).count();
            assert_eq!(refusals, 2, "{:?}", host.chat);
            assert!(matches!(host.network, Network::Hosting(_)), "still in the room");
            (host.chosen, host.modal) = (chosen, None);
        }
        joiner.start_fetch();
        assert!(joiner.fetch.as_ref().is_some_and(|f| f.download.is_none()), "here already");
        let _ = std::fs::remove_dir_all(&downloads);
    }

    /// The scenario under `game/` or `game/liveprep/` with players for the fewest persons from
    /// `people` up; none prints that the test was skipped and why. Most files keep every player
    /// but the first for the computer (`+0x36`).
    pub(super) fn scenario_for(people: u8) -> Option<std::path::PathBuf> {
        let mut found: Vec<_> = ["game", "game/liveprep"]
            .iter()
            .filter_map(|folder| std::fs::read_dir(here().join(folder)).ok())
            .flat_map(|folder| folder.flatten().map(|file| file.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "scn"))
            .collect();
        found.sort();
        let count = found.len();
        let places = |p: &std::path::PathBuf| super::super::game::places_of(p).unwrap_or(0);
        let chosen = found.into_iter().filter(|p| places(p) >= people).min_by_key(places);
        if chosen.is_none() {
            eprintln!("SKIPPED: none of the {count} scenarios under game/ seats {people} people");
        }
        chosen
    }

    /// One of the user's saved games the original wrote with two people or more on two
    /// teams, and those two people's names; read at run time, so no name is written here.
    fn two_person_save() -> Option<(std::path::PathBuf, String, String)> {
        let folder = here().join("game/saves/original");
        let mut files: Vec<_> =
            std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
        files.sort();
        files.into_iter().find_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            let parsed = scenario::Scenario::parse(&bytes).ok()?;
            let header = scenario::header::read(parsed.header_bytes).ok()?;
            let blocks = &header.options.players[..8];
            let people: Vec<String> = blocks
                .iter()
                .filter(|b| b.word_0 == 1 && !b.name.is_empty())
                .map(|b| b.name.iter().map(|c| char::from(*c)).collect())
                .collect();
            let playing = blocks.iter().filter(|b| b.word_0 <= 1);
            let teams: std::collections::BTreeSet<u32> = playing.map(|b| b.words[2]).collect();
            let fits = people.len() >= 2 && (teams.len() >= 2 || teams.contains(&0));
            fits.then(|| (path.clone(), people[0].clone(), people[1].clone()))
        })
    }

    /// The host chooses one of the user's saved games in its room with a joiner seated, both
    /// named as two of its people: the room takes the game's players by name, the joiner
    /// downloads the file, and after Start both build the saved game from their own copies,
    /// each person on the player the file's blocks give them, the same people on both sides.
    /// Skipped without the user's saves and lobby scripts.
    #[test]
    fn a_saved_game_is_chosen_fetched_and_started() {
        let size = (1280, 720);
        let Some((source, first, second)) = two_person_save() else { return };
        let ports = lan::Ports::ANY;
        let Ok(mut host) = LanSession::open_on(&here(), (&first, size), ports) else { return };
        let folder = std::env::temp_dir().join(format!("app-saved-{}", std::process::id()));
        let (theirs, ours) = (folder.join("joiner"), folder.join("host"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&ours).unwrap();
        std::fs::copy(&source, ours.join("net.ees")).unwrap();
        (host.transfer_port, host.downloads) = (0, ours.clone());
        host.game_port = 0;
        host.host();
        let mut joiner = LanSession::open_on(&here(), (&second, size), host.ports).unwrap();
        (joiner.downloads, joiner.game_port) = (theirs.clone(), 0);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        host.choose_file(&ours.join("net.ees"), false);
        let room = host.room_state().unwrap();
        assert!(room.plays_file(), "{:?}", host.chat);
        assert_eq!(room.slot(1).unwrap().client, 2, "the joiner keeps the seat");
        let percent = |s: &LanSession| s.room_state().and_then(|r| r.slot(1)).map(|s| s.options[5]);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| s[1].fetch.is_some());
        let mut both = [&mut host, &mut joiner];
        let fetched = |s: &LanSession| s.fetch.as_ref().is_some_and(|f| f.download.is_none());
        frames(&mut both, 600, size, &|s| {
            fetched(s[1]) && percent(s[0]) == Some(100) && percent(s[1]) == Some(100)
        });
        assert_eq!(std::fs::read(theirs.join("net.ees")).unwrap(), std::fs::read(&source).unwrap());
        joiner.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        let ready = |s: &LanSession| match &s.network {
            Network::Hosting(lobby) => {
                lobby.host.client(2).is_some_and(|(_, r)| r.is_some_and(|r| r.ready))
            }
            _ => false,
        };
        frames(&mut both, 400, size, &|s| ready(s[0]));
        host.start_or_ready();
        assert!(matches!(host.network, Network::Connecting(_)), "{:?}", host.chat);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 4000, size, &|s| s[0].started.is_some() && s[1].started.is_some());
        let (hosted, joined) = (host.take_started().unwrap(), joiner.take_started().unwrap());
        assert_eq!(hosted.build, super::super::game::Build::SavedGame(ours.join("net.ees")));
        assert_eq!(joined.build, super::super::game::Build::SavedGame(theirs.join("net.ees")));
        assert_eq!(hosted.people, joined.people, "both agree who the people are");
        assert_ne!(hosted.own, joined.own, "two people, two players");
        assert_eq!(hosted.scenario_start(), joined.scenario_start(), "the file's generator");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Two LAN screens meet in the room as above, the joiner says Ready and the host starts;
    /// both connect over the original's game protocol (the join, the 0x68 the joiner reports,
    /// the host's start of loading) until each has the game to build. Returns both.
    pub(crate) fn start_both(size: (u32, u32)) -> Option<(Started, Started)> {
        let (mut host, mut joiner) = ready_both(size)?;
        host.start_or_ready();
        assert!(matches!(host.network, Network::Connecting(_)), "{:?}", host.chat);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 4000, size, &|s| s[0].started.is_some() && s[1].started.is_some());
        let (hosted, joined) = (host.take_started(), joiner.take_started());
        assert!(hosted.is_some(), "the host connected: {:?}", host.chat);
        assert!(joined.is_some(), "the joiner connected: {:?}", joiner.chat);
        Some((hosted.unwrap(), joined.unwrap()))
    }

    /// Each reaches a part of its build and sees how far the other is: the host's row first,
    /// then the joiner's.
    fn see_each_other_load((mut host, mut joiner): (Started, Started)) -> (Started, Started) {
        let names: Vec<&str> = host.progress.rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(names, ["Host", "Al"], "a row a person");
        assert_eq!(host.progress.rows, joiner.progress.rows, "the same rows");
        let mut seen = (Vec::new(), Vec::new());
        for _ in 0..2000 {
            seen.0 = host.progress.advance(&mut host.link, 40);
            seen.1 = joiner.progress.advance(&mut joiner.link, 60);
            if seen == (vec![40, 60], vec![40, 60]) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(seen, (vec![40, 60], vec![40, 60]), "both see both");
        (host, joiner)
    }

    /// Start opens the host's connecting dialog, a row a person: the host in the game, the
    /// joiner still on its way. Cancel puts both back in the room (0067c5d4), where the host
    /// can start again and both get the game.
    #[test]
    fn a_cancelled_start_puts_both_back_in_the_room() {
        let size = (1920, 1080);
        let Some((mut host, mut joiner)) = ready_both(size) else { return };
        host.start_or_ready();
        host.frame(&[], size);
        let Network::Connecting(connecting) = &host.network else {
            panic!("connecting: {:?}", host.chat)
        };
        let rows = connecting.rows();
        let expected = [("Host", room::Connection::Connected), ("Al", room::Connection::Waiting)];
        assert_eq!(rows, expected.map(|(name, state)| (name.to_owned(), state)));
        let dialog = host.modal.as_ref().expect("the connecting dialog").dialog;
        let list = descendant(&host.build.tree, dialog, "ConnectList").expect("its list");
        let props = &host.build.tree.node(list).props;
        assert_eq!(props.rows, [["Host".to_owned()], ["Al".to_owned()]]);
        assert!(props.row_icons.iter().all(Option::is_some), "{:?}", props.row_icons);
        assert_ne!(props.row_icons[0], props.row_icons[1], "a tick and a flashlight");
        capture(&host, "port-lan-look-connecting.bmp");
        host.stop_connecting();
        assert!(matches!(host.network, Network::Hosting(_)), "in the room: {:?}", host.chat);
        for _ in 0..50 {
            host.frame(&[], size);
            joiner.frame(&[], size);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(matches!(joiner.network, Network::Joined { .. }), "back: {:?}", joiner.chat);
        host.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 4000, size, &|s| s[0].started.is_some() && s[1].started.is_some());
        assert!(host.take_started().is_some(), "the host connected: {:?}", host.chat);
        assert!(joiner.take_started().is_some(), "the joiner connected: {:?}", joiner.chat);
    }

    /// A map the generator refuses is found before anybody loads: the host reads why in its
    /// room, the joiner is back in it, and neither has a game to build.
    #[test]
    fn a_map_that_cannot_be_made_starts_for_nobody() {
        let size = (1280, 720);
        let Some((mut host, mut joiner)) = ready_both(size) else { return };
        host.start_or_ready();
        let Network::Connecting(connecting) = &mut host.network else {
            panic!("connecting: {:?}", host.chat)
        };
        connecting.refuse_map();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| matches!(s[0].network, Network::Hosting(_)));
        frames(&mut both, 50, size, &|_| false);
        assert!(matches!(host.network, Network::Hosting(_)), "in the room: {:?}", host.chat);
        assert!(matches!(joiner.network, Network::Joined { .. }), "back: {:?}", joiner.chat);
        assert!(host.started.is_none() && joiner.started.is_none(), "nobody loads");
        assert!(host.modal.is_some(), "the host is told");
        let said = |line: &String| line.contains("This map cannot be made");
        assert!(host.chat.iter().any(|line| said(&format!("{line:?}"))), "{:?}", host.chat);
    }

    /// The host has a map type past the joiner's list, as a NeoEE host has `_Neo Continental`:
    /// the joiner reads its name in the room, is no longer ready, cannot be, and so holds the
    /// start; another map lets it play.
    #[test]
    fn a_joiner_reads_which_map_it_lacks() {
        let size = (1280, 720);
        let Some((mut host, mut joiner)) = ready_with(size, 28) else { return };
        let maps = u32::try_from(joiner.generators.len()).unwrap();
        let choose = |s: &mut LanSession, place: u32| {
            let Network::Hosting(lobby) = &mut s.network else { panic!("hosting") };
            let set = lobby.control(|host, out| host.set_option(room::MAP_TYPE, place, out));
            assert_eq!(set, Ok(true), "a map of the host's");
        };
        choose(&mut host, maps + 6);
        let mut both = [&mut host, &mut joiner];
        let unready = |s: &LanSession| match &s.network {
            Network::Joined { guest, .. } => guest.record(guest.ids().1).is_some_and(|r| !r.ready),
            _ => false,
        };
        frames(&mut both, 400, size, &|s| s[1].missing_map.is_some() && unready(s[1]));
        let name = crate::won::room::missing_map_name(maps + 6);
        assert!(joiner.chat.iter().any(|l| l.contains(&name)), "{:?}", joiner.chat);
        assert!(joiner.modal.is_some(), "a message");
        let combo = joiner.panel.options[usize::from(room::MAP_TYPE)].expect("combo");
        let props = &joiner.build.tree.node(combo).props;
        let shown = usize::try_from(props.selected).unwrap();
        assert!(props.items[shown].starts_with(&name), "{:?}", props.items);
        joiner.start_or_ready();
        assert!(unready(&joiner), "not ready without the map");
        host.start_or_ready();
        assert!(matches!(host.network, Network::Hosting(_)), "nobody starts");
        choose(&mut host, 1);
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| s[1].missing_map.is_none());
        joiner.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !unready(s[1]));
        assert!(!unready(&joiner), "ready: {:?}", joiner.chat);
    }

    /// A host whose game ends while a joiner it admitted still waits to load: the joiner is told
    /// and is on the list again, where it once waited in the dialog for good.
    #[test]
    fn a_joiner_dismissed_before_loading_is_told() {
        let size = (1280, 720);
        let Some((mut host, mut joiner)) = ready_both(size) else { return };
        host.start_or_ready();
        let admitted = (0..2000).any(|_| {
            host.frame(&[], size);
            share_game_port(&mut [&mut host, &mut joiner]);
            joiner.frame(&[], size);
            std::thread::sleep(std::time::Duration::from_millis(2));
            joiner.chat.iter().any(|line| line.contains("admitted"))
        });
        assert!(admitted, "admitted: {:?}", joiner.chat);
        assert!(joiner.started.is_none(), "not loading yet: {:?}", joiner.chat);
        let Network::Connecting(connecting) = &mut host.network else { panic!("connecting") };
        let hosted = connecting.hosted().expect("the host's link");
        hosted.server.host_leaves(&mut lockstep::original_server::Heard::default());
        for _ in 0..1000 {
            let Network::Connecting(connecting) = &mut host.network else { panic!("connecting") };
            connecting.hosted().expect("the host's link").poll();
            joiner.frame(&[], size);
            if matches!(joiner.network, Network::Browsing(_)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(matches!(joiner.network, Network::Browsing(_)), "waiting: {:?}", joiner.chat);
        let told = |line: &String| line.contains(crate::won::game::HOST_ENDED);
        assert!(joiner.chat.iter().any(told), "told: {:?}", joiner.chat);
        let dll = crate::hud::language_dll(&here());
        let gone = crate::host_lines::Lines::read(dll.as_deref())
            .of_dismissal(crate::host_lines::HOST_GONE)
            .expect("words");
        let dialog = joiner.modal.as_ref().expect("in a box over the list too").dialog;
        let label = descendant(&joiner.build.tree, dialog, "StatusLabel").expect("its text");
        let shown = &joiner.build.tree.node(label).props.text;
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(words(shown), words(&gone), "in the original's words");
    }

    /// A room nobody has come near says so once, when its time is up and not before, and one
    /// that somebody found never does.
    #[test]
    fn a_host_nobody_reaches_is_told_once() {
        let size = (1280, 720);
        let told = |s: &LanSession| s.chat.iter().filter(|l| l.contains(NOBODY_HEARD)).count();
        let Ok(mut host) = LanSession::open_on(&here(), ("Host", size), lan::Ports::ANY) else {
            return;
        };
        host.host();
        host.frame(&[], size);
        assert_eq!((told(&host), host.unheard), (0, Some(UNHEARD)), "not at once");
        host.unheard = Some(std::time::Duration::ZERO);
        for _ in 0..3 {
            host.frame(&[], size);
        }
        assert_eq!(told(&host), 1, "once: {:?}", host.chat);
        let Some((mut found, mut joiner)) = ready_both(size) else { return };
        found.unheard = Some(std::time::Duration::ZERO);
        for _ in 0..3 {
            found.frame(&[], size);
            joiner.frame(&[], size);
        }
        assert_eq!(told(&found), 0, "somebody is there: {:?}", found.chat);
    }

    /// `-joinbyip` (`LanSession::command`): the screen connects straight to the address's game
    /// port as the player named, with no lobby: a connection request (0x22, for every slot)
    /// reaches a socket standing in for the host, and the screen waits in its connecting
    /// dialog. A word that is no address leaves it on the list. Skipped without the lobby's
    /// scripts.
    #[test]
    fn joinbyip_sends_the_connection_request() {
        let size = (1280, 720);
        let Ok(mut screen) = LanSession::open_on(&here(), ("Al", size), lan::Ports::ANY) else {
            return;
        };
        screen.command("Tyler", &crate::command_line::Network::JoinByIp("not.an.ip".into()));
        assert!(!matches!(screen.network, Network::Connecting(_)), "no address, no game");
        let host = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        host.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        screen.game_port = host.local_addr().unwrap().port();
        screen.command("Tyler", &crate::command_line::Network::JoinByIp("127.0.0.1".into()));
        assert_eq!(screen.name, "Tyler", "the command's player");
        assert!(matches!(screen.network, Network::Connecting(_)), "{:?}", screen.chat);
        screen.frame(&[], size);
        let mut buffer = [0u8; 2048];
        let (length, _) = host.recv_from(&mut buffer).expect("a request");
        assert!(length > 4, "a datagram with a body");
        assert!(matches!(screen.network, Network::Connecting(_)), "{:?}", screen.chat);
    }

    /// Two LAN screens in a room, the joiner's colour changed and the joiner ready.
    fn ready_both(size: (u32, u32)) -> Option<(LanSession, LanSession)> {
        ready_with(size, 0)
    }

    /// [`ready_both`], the host with `more` map types than the joiner.
    fn ready_with(size: (u32, u32), more: u32) -> Option<(LanSession, LanSession)> {
        let ports = lan::Ports::ANY;
        let mut host = LanSession::open_on(&here(), ("Host", size), ports).ok()?;
        host.game_port = 0;
        host.generators.extend((0..more).map(|n| format!("_More {n}")));
        host.host();
        assert!(matches!(host.network, Network::Hosting(_)), "hosting: {:?}", host.chat);
        let mut joiner = LanSession::open_on(&here(), ("Al", size), host.ports).unwrap();
        joiner.game_port = 0;
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        let colour = joiner.panel.rows[1][2].expect("the joiner's colour button");
        joiner.room_action(&Action::Colour { button: colour, colour: 6 });
        joiner.start_or_ready();
        let mut both = [&mut host, &mut joiner];
        let ready = |s: &LanSession| match &s.network {
            Network::Hosting(lobby) => {
                lobby.host.client_ids().filter(|&id| id != 1).all(|id| {
                    lobby.host.client(id).is_some_and(|(_, r)| r.is_some_and(|r| r.ready))
                })
            }
            _ => false,
        };
        frames(&mut both, 300, size, &|s| {
            ready(s[0])
                && s[0].room_state().and_then(|r| r.slot(1)).is_some_and(|s| s.options[2] == 6)
        });
        Some((host, joiner))
    }

    /// The person hosts a game in the room and starts it against a computer player, with nobody
    /// else there. Returns the game to build.
    pub(crate) fn start_alone(size: (u32, u32)) -> Option<Started> {
        let ports = lan::Ports::ANY;
        let mut host = LanSession::open_on(&here(), ("Host", size), ports).ok()?;
        host.game_port = 0;
        host.host();
        assert!(matches!(host.network, Network::Hosting(_)), "hosting: {:?}", host.chat);
        let mut alone = [&mut host];
        frames(&mut alone, 100, size, &|s| s[0].panel.active);
        let kind = host.panel.rows[1][usize::from(room::STATE)].expect("the second row's type");
        host.build.tree.node_mut(kind).props.selected = i32::from(room::COMPUTER);
        host.room_action(&Action::Selected { combo: kind, entry: i32::from(room::COMPUTER) });
        let mut alone = [&mut host];
        frames(&mut alone, 400, size, &|s| {
            let slot = s[0].room_state().and_then(|r| r.slot(1));
            slot.is_some_and(|s| s.options[0] == room::COMPUTER)
        });
        let slot = host.room_state().and_then(|r| r.slot(1));
        assert!(slot.is_some_and(|s| s.options[0] == room::COMPUTER), "a computer player");
        host.start_or_ready();
        let mut alone = [&mut host];
        frames(&mut alone, 4000, size, &|s| s[0].started.is_some());
        let started = host.take_started();
        assert!(started.is_some(), "the host connected: {:?}", host.chat);
        started
    }

    /// One side of the test game: its world's sources and its computer players' data.
    pub(crate) struct Side {
        pub sim: crate::sim::Sim,
        data: crate::sim::ComputerData,
    }

    pub(crate) fn side(settings: &crate::setup::Settings) -> Side {
        let root = here();
        let choices = crate::skirmish::choices(&root).unwrap();
        let skirmish = crate::skirmish::build(&root, settings, &choices).unwrap();
        let (sim, data, _) = crate::sim::Sim::for_random(&root, skirmish).unwrap();
        let sim = sim.unwrap();
        Side { sim, data: data.unwrap() }
    }

    /// The app's host against the app's joiner, in one process over loopback: the LAN room
    /// starts the game, both build the random map the room agreed from the host's seed, and
    /// both play it over the original's protocol for a few hundred physics ticks, the host
    /// granting the ticks, each person ordering a unit and saying a line; midway the joiner asks
    /// for a pause, both stand still, and the host goes on. Every checksum the
    /// host's vote compared agreed, nobody was removed, and both worlds end on the same tick
    /// with the same checksum. The lobby and the game take free ports. Skipped without the
    /// user's lobby scripts and game data.
    #[test]
    fn the_apps_host_and_joiner_play_over_the_originals_protocol() {
        use crate::won::game::Build;
        use crate::won::peer::Peer;
        if !here().join("game/data/db").exists() {
            return;
        }
        let both = start_both((800, 600)).map(see_each_other_load);
        let Some((hosted, joined)) = both else { return };
        let (Build::Random(settings), Build::Random(theirs)) = (&hosted.build, &joined.build)
        else {
            panic!("a random map: {:?} {:?}", hosted.build, joined.build);
        };
        assert_eq!(settings, theirs, "both build the same game");
        assert_eq!((hosted.own, joined.own), (1, 2), "the host and the joiner play 1 and 2");
        assert_eq!(hosted.people, 0b110);
        let (mut host_side, mut guest_side) = (side(settings), side(settings));
        let difficulty = host_side.sim.difficulty();
        let mut host_world = host_side.sim.world().unwrap();
        let mut guest_world = guest_side.sim.world().unwrap();
        let people = hosted.people;
        let mut host_ai =
            crate::sim::computers_for((&host_world, &host_side.data), people, difficulty);
        let mut guest_ai =
            crate::sim::computers_for((&guest_world, &guest_side.data), people, difficulty);
        let mut host = Peer::original(crate::won::playing::Playing::new(hosted, (0, 0)));
        let mut guest = Peer::original(crate::won::playing::Playing::new(joined, (0, 0)));
        let mover = |world: &game::world::World<'_>, player: u8| {
            let unit = world.units().iter().find(|u| {
                u.alive && u.owner == player && world.kind(player, u.class).maximum_velocity > 0.0
            });
            unit.expect("a unit that moves").id
        };
        let (host_mover, guest_mover) = (mover(&host_world, 1), mover(&guest_world, 2));
        let (mut host_notes, mut guest_notes) = (Vec::new(), Vec::new());
        let started = std::time::Instant::now();
        // An order the first frame a tick of the period's is reached, not every frame on it.
        let (mut host_last, mut guest_last) = (0u32, 0u32);
        let order = |tick: u32, every: u32, last: &mut u32| -> Vec<game::command::Action> {
            if tick == 0 || tick % every != 0 || *last == tick {
                return Vec::new();
            }
            *last = tick;
            let unit = if every == 35 { host_mover } else { guest_mover };
            let step = u16::try_from(tick / every % 10).unwrap();
            vec![game::command::Action::Move { unit, goal: (6 + step, 6) }]
        };
        let (mut host_said, mut guest_said) = (false, false);
        let mut pause = Pause::Playing;
        for _ in 0..200_000u32 {
            let now = u64::try_from(started.elapsed().as_millis()).unwrap();
            let line: Vec<String> = if !host_said && host_world.tick() > 50 {
                host_said = true;
                vec!["host here".to_owned()]
            } else {
                Vec::new()
            };
            let actions = order(host_world.tick(), 35, &mut host_last);
            let mut scenario =
                lockstep::Scenario { computers: Some(&mut host_ai), triggers: None, events: None };
            host_notes.extend(host.step(now, (&mut host_world, &mut scenario), (&actions, &line)));
            let line: Vec<String> = if !guest_said && guest_world.tick() > 80 {
                guest_said = true;
                vec!["guest here".to_owned()]
            } else {
                Vec::new()
            };
            let actions = order(guest_world.tick(), 28, &mut guest_last);
            let mut scenario =
                lockstep::Scenario { computers: Some(&mut guest_ai), triggers: None, events: None };
            guest_notes.extend(guest.step(
                now,
                (&mut guest_world, &mut scenario),
                (&actions, &line),
            ));
            pause = pause_step(pause, (&mut host, &mut guest), host_world.tick(), now);
            if host_world.tick() >= 400 && guest_world.tick() >= 400 {
                break;
            }
            if started.elapsed() > std::time::Duration::from_secs(240) || host.over || guest.over {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Whoever is behind goes on alone, to the other's tick.
        for _ in 0..20_000u32 {
            let (ours, theirs) = (host_world.tick(), guest_world.tick());
            if ours == theirs || guest.over || host.over {
                break;
            }
            let now = u64::try_from(started.elapsed().as_millis()).unwrap();
            let behind = if theirs < ours { &mut guest_ai } else { &mut host_ai };
            let mut scenario =
                lockstep::Scenario { computers: Some(behind), triggers: None, events: None };
            if theirs < ours {
                guest_notes.extend(guest.step(now, (&mut guest_world, &mut scenario), (&[], &[])));
            } else {
                host_notes.extend(host.step(now, (&mut host_world, &mut scenario), (&[], &[])));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let worlds = (&*host_world, &*guest_world);
        check_played(worlds, (&host, &host_notes, &guest_notes), (host_mover, guest_mover));
        assert_eq!(pause, Pause::Resumed, "the pause came and went");
        let paused = crate::won::peer::Note::Paused(true);
        assert!(host_notes.contains(&paused) && guest_notes.contains(&paused), "both told");
    }

    /// The joiner is lost before anyone told its seat: as the game starts its player leaves the
    /// host's world, as it would on every other peer, and nobody seated does. Skipped without
    /// the user's lobby scripts and game data.
    #[test]
    fn a_person_lost_while_loading_leaves_at_the_start() {
        use crate::won::game::Build;
        if !here().join("game/data/db").exists() {
            return;
        }
        let Some((hosted, _joined)) = start_both((800, 600)) else { return };
        let Build::Random(settings) = &hosted.build else { panic!("{:?}", hosted.build) };
        let mut side = side(settings);
        let mut world = side.sim.world().unwrap();
        let mut feed = lockstep::original_feed::Feed::default();
        feed.keep_only_host(hosted.own);
        feed.people = hosted.people;
        assert_eq!(feed.absent_at_start((&mut world, &mut ()), 0b110), 0, "both sit");
        assert_eq!(feed.absent_at_start((&mut world, &mut ()), 0b010), 0b100, "one lost");
        world.step_with(&mut |_| ());
        let left = |player: u8| world.player(player).is_some_and(|p| p.resigned && p.defeated);
        assert!(left(2) && !left(1), "the lost person's player left");
        assert_eq!(feed.removed_count(), 1);
    }

    /// Where the loopback game's pause stands.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Pause {
        Playing,
        Asked,
        /// Both peers stand paused, since this host tick and millisecond.
        Held(u32, u64),
        Resumed,
    }

    /// The pause in the loopback game: past tick 150 the joiner asks (0x39); once both stand
    /// paused the host's ticks stop, and half a second on the host unpauses.
    fn pause_step(
        pause: Pause,
        (host, guest): (&mut crate::won::peer::Peer, &mut crate::won::peer::Peer),
        tick: u32,
        now: u64,
    ) -> Pause {
        match pause {
            Pause::Playing if tick > 150 => {
                assert!(!host.paused() && host.hosts_pause() && !guest.hosts_pause());
                assert!(guest.request_pause(), "the joiner asks");
                Pause::Asked
            }
            Pause::Asked if host.paused() && guest.paused() => Pause::Held(tick, now),
            // What was granted before the pause is still played out.
            Pause::Held(held, since) if tick != held && now < since + 400 => {
                assert!(tick < held + 14, "what was granted");
                Pause::Held(tick, since)
            }
            Pause::Held(held, since) if now >= since + 500 => {
                assert_eq!(tick, held, "no physics tick while paused");
                host.set_paused(false);
                Pause::Resumed
            }
            Pause::Held(held, _) => {
                assert_eq!(tick, held, "the host stands still");
                pause
            }
            other => other,
        }
    }

    /// What the loopback game must end with: the same tick and state on both, the host's
    /// votes agreed, nobody removed, the lines heard and the joiner's unit where both say.
    fn check_played(
        (host_world, guest_world): (&game::world::World<'_>, &game::world::World<'_>),
        (host, host_notes, guest_notes): (
            &crate::won::peer::Peer,
            &[crate::won::peer::Note],
            &[crate::won::peer::Note],
        ),
        (host_mover, guest_mover): (u32, u32),
    ) {
        use crate::won::peer::Note;
        let counters = game::parity::OriginalCounters::default();
        let (host_sum, guest_sum) =
            (host_world.original_checksum(counters), guest_world.original_checksum(counters));
        let (agreed, checksummed) = host.original_counts();
        assert!(host_world.tick() >= 400, "the game ran: {} {:?}", host_world.tick(), host_notes);
        let ended = |notes: &[Note]| {
            notes.iter().any(|n| matches!(n, Note::Removed { .. } | Note::Ended(_)))
        };
        assert!(!ended(host_notes) && !ended(guest_notes), "{host_notes:?} {guest_notes:?}");
        assert_eq!(host_world.tick(), guest_world.tick(), "the same tick");
        assert_eq!(host_sum, guest_sum, "the same state");
        assert!(checksummed >= 10, "checksums asked from tick 40: {checksummed}");
        // The last few ticks' reports were still on their way when the host stopped.
        assert!(agreed + 3 >= checksummed, "every checksum agreed: {agreed} of {checksummed}");
        assert!(agreed >= 10, "agreed from tick 40: {agreed}");
        let said = |notes: &[Note], text: &str| {
            notes.iter().any(|n| matches!(n, Note::Said { text: t, .. } if t == text))
        };
        assert!(said(host_notes, "guest here"), "{host_notes:?}");
        assert!(said(guest_notes, "host here"), "{guest_notes:?}");
        let moved = |world: &game::world::World<'_>, unit: u32| world.unit(unit).map(|u| u.tile());
        assert_eq!(
            moved(host_world, guest_mover),
            moved(guest_world, guest_mover),
            "the joiner's unit"
        );
        assert_ne!(moved(host_world, host_mover), None, "the host's unit");
    }

    /// Every screen NeoEE's screenshots show, at their size and at two smaller ones, as
    /// `lan-<screen>-<width>.bmp`: pictures for eyes only, written into the folder
    /// `WON_LOOK_CAPTURE` names, of the install `WON_LOOK_ROOT` names when it is set.
    #[test]
    fn every_screen_is_captured_for_the_side_by_side() {
        let Some(folder) = std::env::var_os("WON_LOOK_CAPTURE") else { return };
        let root = std::env::var_os("WON_LOOK_ROOT").map_or_else(here, Into::into);
        for size in
            [(1024, 768), (1280, 800), (1440, 900), (1728, 1084), (1920, 1080), (3840, 2160)]
        {
            capture_every_screen(&root, std::path::Path::new(&folder), size);
        }
    }

    fn capture_every_screen(root: &std::path::Path, folder: &std::path::Path, size: (u32, u32)) {
        let ports = lan::Ports::ANY;
        let opened = LanSession::open_on(root, ("Unknown1500", size), ports);
        let mut host = opened.expect("the LAN screen");
        let file = |name: &str| folder.join(format!("lan-{name}-{}.bmp", size.0));
        let save = |session: &LanSession, name: &str| {
            capture(session, file(name).to_str().expect("a plain path"));
        };
        let click = |s: &mut LanSession, (x, y): (i32, i32)| {
            let events = [
                Event::MouseMoved { x, y },
                Event::MouseDown { button: Button::Left, x, y },
                Event::MouseUp { button: Button::Left, x, y },
            ];
            s.frame(&events, size);
        };
        host.frame(&[], size);
        save(&host, "list");
        for (index, name) in [(1, "direct-connect"), (3, "options"), (4, "help")] {
            host.switch_tab(Some(index));
            host.frame(&[], size);
            save(&host, name);
        }
        host.switch_tab(host.parts.list_tab);
        host.host();
        host.frame(&[], size);
        let mut joiner = LanSession::open_on(root, ("Port", size), host.ports).unwrap();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| !s[1].listed.is_empty());
        let games = joiner.parts.games.expect("the game list");
        joiner.build.tree.node_mut(games).props.selected = 0;
        joiner.join();
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 400, size, &|s| seated(s[1]));
        let mut both = [&mut host, &mut joiner];
        frames(&mut both, 100, size, &|_| false);
        save(&host, "room-host");
        save(&joiner, "room-joiner");
        // The colour picker, from the host's colour button.
        let button = host.panel.rows[0][2].expect("colour button");
        let place = screen_rect(&host.build.tree, host.screen, button);
        click(&mut host, (place.x + place.width / 2, place.y + place.height / 2));
        save(&host, "colour-picker");
        host.input = Input::default();
        // The dropdown: the starting epoch's field.
        let combo = host.panel.options[usize::from(room::MAP_SIZE)].expect("combo");
        let place = screen_rect(&host.build.tree, host.screen, combo);
        click(&mut host, (place.x + place.width / 2, place.y + place.height / 2));
        save(&host, "dropdown");
        host.input = Input::default();
        // A list longer than its place, scrolled; and a chat that has filled its box.
        let combo = host.panel.options[usize::from(room::MAP_TYPE)].expect("combo");
        let place = screen_rect(&host.build.tree, host.screen, combo);
        click(&mut host, (place.x + place.width / 2, place.y + place.height / 2));
        host.frame(&[Event::Wheel { delta_y_thousandths: -1000, precise: false }], size);
        for n in 0..60 {
            host.line("Port", &format!("line {n}, which is long enough to say something"));
        }
        host.frame(&[], size);
        save(&host, "long-lists");
        host.input = Input::default();
        // The chat's thumb dragged to the top and let go there: the first lines show.
        let chat = host.parts.chat_output.expect("the chat");
        let place = screen_rect(&host.build.tree, host.screen, chat);
        // At 3840 by 2160 all sixty lines fit.
        if let Some(bar) = scroll::list_bar(&host.build, chat, place) {
            let (x, y) = (bar.thumb().x + 5, bar.thumb().y + 5);
            let drag = [
                Event::MouseDown { button: Button::Left, x, y },
                Event::MouseMoved { x, y: 0 },
                Event::MouseUp { button: Button::Left, x, y: 0 },
            ];
            host.frame(&drag, size);
            assert_eq!(scroll::list_bar(&host.build, chat, place).expect("a bar").offset, 0);
        }
        host.build.tree.node_mut(chat).props.scroll = 0;
        host.ask_to_leave();
        host.frame(&[], size);
        save(&host, "dissolve");
    }

    /// A person who has given no name (the options' Player Name is still "Unknown", or empty)
    /// plays as "Unknown" and a number, and one who has plays under it.
    #[test]
    fn a_person_with_no_name_is_unknown_with_a_number() {
        let size = (1024, 768);
        for given in ["Unknown", "", "Tyler"] {
            let Ok(session) = LanSession::open_on(&here(), (given, size), lan::Ports::ANY) else {
                return;
            };
            if !session.options.names.is_empty() {
                return; // this machine's own list of names comes first
            }
            if given == "Tyler" {
                assert_eq!(session.name, "Tyler");
            } else {
                let digits = session.name.strip_prefix("Unknown").expect("unnamed");
                assert!((1..=4).contains(&digits.len()), "{digits}");
                assert!(digits.bytes().all(|b| b.is_ascii_digit()), "{digits}");
            }
        }
    }

    /// A click in the middle of the component `id` under `root`, whose corner stands at `corner`.
    fn click_on(session: &mut LanSession, (root, corner): (Id, (i32, i32)), id: Id) {
        let rect = screen_rect(&session.build.tree, root, id);
        let (x, y) = (corner.0 + rect.x + rect.width / 2, corner.1 + rect.y + rect.height / 2);
        let events = [
            Event::MouseMoved { x, y },
            Event::MouseDown { button: Button::Left, x, y },
            Event::MouseUp { button: Button::Left, x, y },
        ];
        let size = session.pixels().1;
        let size = (size.0.unsigned_abs(), size.1.unsigned_abs());
        session.frame(&events, size);
    }

    /// The buttons shown under the screen: those reached through shown components alone, of
    /// a tab control the current page, and no list's column header (a list scrolls across).
    fn buttons_shown(session: &LanSession) -> Vec<Id> {
        let tree = &session.build.tree;
        let (mut queue, mut found) = (vec![session.screen], Vec::new());
        for _ in 0..NODES_MAX {
            let Some(at) = queue.pop() else { break };
            let node = tree.node(at);
            if !node.props.visible || node.kind.contains("Header") {
                continue;
            }
            if node.kind.contains("Button") {
                found.push(at);
            }
            let pages = node.props.tabs.iter().enumerate();
            let behind: Vec<Id> =
                pages.filter(|(at, _)| *at != node.props.current_tab).map(|(_, t)| t.1).collect();
            queue.extend(node.added.iter().filter(|id| !behind.contains(id)));
        }
        assert!(queue.is_empty(), "every component walked");
        found
    }

    /// In the room of a hosted game, at each window size up to a 16:10 laptop's and a 4K one,
    /// every button shown stands whole inside the window, and both the host and a joiner click
    /// the chat box, type and press Return, and read each other's line. Drawn to
    /// `game/compare/ui-screens/port-lan-room-typed-*.bmp`.
    #[test]
    fn the_room_is_whole_and_takes_typing_at_each_size() {
        for size in [(1280, 800), (1920, 1080), (2992, 1870), (3456, 2160)] {
            let ports = lan::Ports::ANY;
            let Ok(mut host) = LanSession::open_on(&here(), ("Ann", size), ports) else { return };
            (host.game_port, host.transfer_port, host.options_dir) = (0, 0, None);
            host.host();
            host.frame(&[], size);
            let mut joiner = LanSession::open_on(&here(), ("Bob", size), host.ports).unwrap();
            (joiner.game_port, joiner.options_dir) = (0, None);
            frames(&mut [&mut host, &mut joiner], 400, size, &|s| !s[1].listed.is_empty());
            let games = joiner.parts.games.expect("the game list");
            joiner.build.tree.node_mut(games).props.selected = 0;
            joiner.join();
            frames(&mut [&mut host, &mut joiner], 400, size, &|s| seated(s[1]));
            assert!(seated(&joiner), "{size:?}: seated");
            for (session, word) in [(&mut host, "fromhost"), (&mut joiner, "fromguest")] {
                let chat = session.parts.chat_input.expect("a chat box");
                let screen = session.screen;
                click_on(session, (screen, (0, 0)), chat);
                assert_eq!(session.input.focus, Some(chat), "{size:?}: the box takes the click");
                let before = session.pixels().0.to_vec();
                let typed: Vec<Event> = word.chars().map(Event::Text).collect();
                session.frame(&typed, size);
                assert_ne!(session.pixels().0, before, "{size:?}: the words show");
                session.frame(&[Event::KeyDown(KEY_RETURN)], size);
            }
            let has = |s: &LanSession, word: &str| s.chat.iter().any(|l| l.contains(word));
            frames(&mut [&mut host, &mut joiner], 300, size, &|s| {
                has(s[0], "fromguest") && has(s[1], "fromhost")
            });
            assert!(has(&host, "fromguest") && has(&joiner, "fromhost"), "{size:?}");
            for session in [&host, &joiner] {
                let buttons = buttons_shown(session);
                assert!(buttons.len() >= 3, "{size:?}: {}", buttons.len());
                for id in buttons {
                    let at = screen_rect(&session.build.tree, session.screen, id);
                    let inside = at.x >= 0 && at.y >= 0;
                    let whole = at.right() <= size.0.cast_signed();
                    let low = at.bottom() <= size.1.cast_signed();
                    let name = &session.build.tree.node(id).props.text;
                    assert!(inside && whole && low, "{size:?}: {name} {at:?}");
                }
            }
            capture(&host, &format!("port-lan-room-typed-{}.bmp", size.0));
        }
    }

    /// A room of ten shows all ten rows inside its panel, one under the other, from the base
    /// game's scripts as from NeoEE's and in small windows too; a room of eight from the base's
    /// scripts keeps its eight rows where they stood and shows no more.
    #[test]
    fn ten_rows_fit_the_panel() {
        let base = here().join("game/installed/Empire Earth/Data/WONLobby Resources");
        if !base.join("_LobbyMaster.cfg").exists() {
            eprintln!("no base scripts; skipping");
            return;
        }
        let plain = Folders { base, theme: None, extended: false };
        let themed = Folders::find(&here()).filter(|f| f.extended);
        for folders in [Some(plain), themed].into_iter().flatten() {
            for size in [(800, 600), (1024, 768), (1280, 800), (1920, 1080)] {
                let at = ("Ann", size);
                let added = !folders.extended;
                let opened =
                    LanSession::open_with(folders.clone(), &here(), at, lan::Ports::ANY).unwrap();
                rows_fit(opened, added, size);
            }
        }
    }

    fn rows_fit(mut session: LanSession, added: bool, size: (u32, u32)) {
        let tops = |s: &LanSession| -> Vec<(i32, i32, bool)> {
            let rows = s.panel.rows.iter().chain(&s.panel.extra);
            rows.map(|controls| {
                let name = controls[0].expect("a name");
                let place = screen_rect(&s.build.tree, s.screen, name);
                let holder = s.build.tree.holder(name).expect("a row");
                (place.y, place.bottom(), s.build.tree.node(holder).props.visible)
            })
            .collect()
        };
        assert_eq!((session.panel.extra.len(), session.panel.added), (2, added), "{size:?}");
        let before = tops(&session);
        let mut room = room::Room::new(false, 4);
        session.panel.show_extra_rows(&mut session.build.tree, &room);
        let eight = tops(&session);
        assert!(eight[8..].iter().all(|row| row.2 != added), "{size:?}: {eight:?}");
        if added {
            assert_eq!(eight[..8], before[..8], "{size:?}: the base's rows as they were");
        }
        room.extend();
        session.panel.show_extra_rows(&mut session.build.tree, &room);
        let ten = tops(&session);
        assert!(ten.iter().all(|row| row.2), "{size:?}: ten shown");
        assert!(ten.windows(2).all(|two| two[1].0 >= two[0].1), "{size:?}: apart: {ten:?}");
        if added {
            let left = |row: &[Option<Id>; 6]| {
                screen_rect(&session.build.tree, session.screen, row[0].unwrap()).x
            };
            let (ninth, tenth) = (left(&session.panel.extra[0]), left(&session.panel.extra[1]));
            assert_eq!([ninth, tenth], [left(&session.panel.rows[0]); 2], "{size:?}: one column");
            session.switch_tab(session.parts.room_tab);
            session.paint();
            capture(&session, &format!("port-lan-room-ten-{}.bmp", size.0));
        }
        let list = session.build.tree.holder(session.panel.extra[1][0].unwrap()).unwrap();
        let list = session.build.tree.holder(list).unwrap();
        let panel = session.build.tree.holder(list).unwrap();
        let end = screen_rect(&session.build.tree, session.screen, panel).bottom();
        assert!(ten[9].1 <= end, "{size:?}: {ten:?} in a panel that ends at {end}");
        session.panel.show_extra_rows(&mut session.build.tree, &room);
        assert_eq!(tops(&session), ten, "{size:?}: the same again");
    }

    /// A name added through the Options tab's Add button is the one the host plays and is
    /// listed under.
    #[test]
    fn a_name_added_in_options_is_the_hosts() {
        let size = (1920, 1080);
        let ports = lan::Ports::ANY;
        let Ok(mut session) = LanSession::open_on(&here(), ("Unknown", size), ports) else {
            return;
        };
        (session.game_port, session.transfer_port, session.options_dir) = (0, 0, None);
        session.options = Options::new("Unknown");
        session.show_options();
        session.frame(&[], size);
        let tabs = session.parts.tabs.expect("tabs");
        let options = session.build.tree.child(session.screen, "OptionsTab");
        let list = session.build.tree.node(tabs).props.tabs.clone();
        session.switch_tab(list.iter().position(|t| Some(t.1) == options));
        session.frame(&[], size);
        let page = options.expect("the Options page");
        let add = descendant(&session.build.tree, page, "AddButton").expect("Add");
        let screen = session.screen;
        click_on(&mut session, (screen, (0, 0)), add);
        let modal = session.modal.clone().expect("the name dialog");
        let typed: Vec<Event> = "Ann".chars().map(Event::Text).collect();
        session.frame(&typed, size);
        let ok = descendant(&session.build.tree, modal.dialog, "OkButton").expect("OK");
        click_on(&mut session, (modal.dialog, (modal.rect.x, modal.rect.y)), ok);
        assert_eq!(session.name, "Ann");
        session.switch_tab(session.parts.list_tab);
        session.frame(&[], size);
        let host = session.parts.host.expect("Host Game");
        click_on(&mut session, (screen, (0, 0)), host);
        let modal = session.modal.clone().expect("the game's dialog");
        session.frame(&[Event::Text('F')], size);
        let create = descendant(&session.build.tree, modal.dialog, "CreateButton").expect("Create");
        click_on(&mut session, (modal.dialog, (modal.rect.x, modal.rect.y)), create);
        session.frame(&[], size);
        assert!(matches!(session.network, Network::Hosting(_)), "hosting");
        assert_eq!(session.person.names[0], "Ann", "the room's first seat");
        assert!(!session.chat.iter().any(|l| l.contains("Unknown")), "{:?}", session.chat);
    }

    /// Host Game opens its dialog rather than hosting (`FUN_007db590`); Create Game waits for a
    /// name and, under Password Protect, a password; Create hosts under the typed name with the
    /// password, whose game says so in its summary; the room's chat box then takes a click
    /// through the frame drawn over it. A second Host Game finds the name kept.
    #[test]
    fn host_game_asks_the_name_and_hosts_under_it() {
        let size = (1024, 768);
        let Ok(mut session) = LanSession::open_on(&here(), ("Namer", size), lan::Ports::ANY) else {
            return;
        };
        (session.game_port, session.transfer_port) = (0, 0);
        session.frame(&[], size);
        let click = |session: &mut LanSession, rect: Rect| {
            let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
            let events = [
                Event::MouseMoved { x, y },
                Event::MouseDown { button: Button::Left, x, y },
                Event::MouseUp { button: Button::Left, x, y },
            ];
            session.frame(&events, size);
        };
        let button = session.parts.host.expect("Host Game");
        let place = screen_rect(&session.build.tree, session.screen, button);
        click(&mut session, place);
        let modal = session.modal.clone().expect("the dialog");
        assert_eq!(modal.kind, Kind::CreateGame);
        assert!(matches!(session.network, Network::Browsing(_) | Network::Idle), "not yet");
        let part = |session: &LanSession, name: &str| {
            descendant(&session.build.tree, modal.dialog, name).expect(name)
        };
        let on_screen = |session: &LanSession, name: &str| {
            let id = part(session, name);
            let rect = screen_rect(&session.build.tree, modal.dialog, id);
            Rect { x: rect.x + modal.rect.x, y: rect.y + modal.rect.y, ..rect }
        };
        assert!(!session.create_is_enabled(&modal), "no name yet");
        session.frame(&[Event::KeyDown(KEY_RETURN)], size);
        assert!(session.modal.is_some(), "Return waits for a name");
        // The box has the keys as the dialog opens, shown by its caret, and a click on its label
        // or on the dialog's back leaves them there.
        let name_box = part(&session, "GameNameInput");
        assert_eq!(session.modal_input.focus, Some(name_box), "focused as it opens");
        let ground =
            |session: &LanSession, id| session.build.tree.node(id).props.background.clone();
        let back = super::super::tree::Background::Colour(super::super::tree::Colour::Scheme(
            "back".to_owned(),
        ));
        assert_eq!(ground(&session, name_box), back, "a dark box");
        let (drawn, (width, _)) = session.pixels();
        let at = on_screen(&session, "GameNameInput");
        let inside = (at.y + at.height / 2) * width + at.x + at.width - 6;
        let pixel = drawn[usize::try_from(inside).expect("on the screen")];
        let [_, red, green, blue] = pixel.to_be_bytes();
        assert!(red < 64 && green < 64 && blue < 64, "drawn dark: {pixel:06x}");
        let chat = session.parts.chat_input.expect("a chat box");
        assert_eq!(
            ground(&session, chat),
            super::super::tree::Background::None,
            "the room's: none"
        );
        let label = on_screen(&session, "GameNameLabel");
        click(&mut session, label);
        assert_eq!(session.modal_input.focus, Some(name_box), "still");
        session.modal_input.focus = None;
        session.frame(&[], size);
        let dark = session.pixels().0.to_vec();
        let place = on_screen(&session, "GameNameInput");
        assert!(place.width >= 100 && place.height >= 10, "{place:?}");
        click(&mut session, place);
        assert_eq!(session.modal_input.focus, Some(name_box), "a click focuses it");
        assert_ne!(session.pixels().0, dark, "its caret shows");
        let empty = session.pixels().0.to_vec();
        let typed: Vec<Event> = "Fun".chars().map(Event::Text).collect();
        session.frame(&typed, size);
        assert_eq!(session.build.tree.node(name_box).props.text, "Fun");
        assert_ne!(session.pixels().0, empty, "the name shows");
        assert!(session.create_is_enabled(&modal), "a name");
        let radio = on_screen(&session, "PasswordRadio");
        click(&mut session, radio);
        assert!(session.build.tree.node(part(&session, "PasswordRadio")).props.checked);
        assert!(!session.build.tree.node(part(&session, "OpenToAllRadio")).props.checked);
        assert!(session.build.tree.node(part(&session, "PasswordInput")).props.visible);
        assert!(!session.create_is_enabled(&modal), "a password to give");
        let input = on_screen(&session, "PasswordInput");
        click(&mut session, input);
        session.frame(&[Event::Text('k')], size);
        assert_eq!(session.build.tree.node(part(&session, "PasswordInput")).props.text, "k");
        assert!(session.create_is_enabled(&modal), "a name and a password");
        let create = on_screen(&session, "CreateButton");
        click(&mut session, create);
        assert!(session.modal.is_none(), "closed");
        let Network::Hosting(lobby) = &session.network else { panic!("hosting") };
        assert_eq!(lobby.host.summary().flags & 1, 1, "behind a password");
        assert_eq!(lobby.host.password(), lan::wide("k"));
        assert_eq!(session.game_name, "Fun");
        session.frame(&[], size);
        let chat = session.parts.chat_input.expect("a chat box");
        let place = screen_rect(&session.build.tree, session.screen, chat);
        click(&mut session, place);
        assert_eq!(session.input.focus, Some(chat), "the chat box takes the keys");
        // Host Game from the room asks to dissolve it, and the next press opens the dialog.
        session.open_create_dialog();
        let asked = session.modal.as_ref().map(|m| m.purpose.clone());
        assert_eq!(asked, Some(Purpose::Dissolve), "the game is asked about first");
        session.modal = None;
        session.dissolve();
        session.open_create_dialog();
        let text = session.build.tree.node(part(&session, "GameNameInput")).props.text.clone();
        assert_eq!(text, "Fun", "kept for the next game");
    }

    /// The list and the room on an open lobby: frames with no event and nothing new from the
    /// network keep the drawing (its version counts them), and the pointer over a button, the
    /// room opened, a character typed and a new size each make another, of other pixels where
    /// the size is the same. A pointer moved within the button changes nothing.
    #[test]
    fn only_a_frame_that_changes_the_screen_draws_it() {
        let size = (1024, 768);
        let ports = lan::Ports::ANY;
        let Ok(mut session) = LanSession::open_on(&here(), ("Idle", size), ports) else {
            return;
        };
        let idle = |session: &mut LanSession, size: (u32, u32)| {
            let drawn = session.version;
            for _ in 0..5 {
                session.frame(&[], size);
            }
            assert_eq!(session.version, drawn, "an idle frame draws nothing");
        };
        session.frame(&[], size);
        assert!(session.version > 0, "the first frame draws");
        idle(&mut session, size);

        let button = session.parts.host.expect("Host Game");
        let rect = screen_rect(&session.build.tree, session.screen, button);
        let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
        let (drawn, before) = (session.version, session.pixels().0.to_vec());
        session.frame(&[Event::MouseMoved { x, y }], size);
        assert_eq!(session.input.hovered, Some(button), "over it");
        assert_ne!(session.version, drawn, "the button lights up");
        assert_ne!(session.pixels().0, before, "other pixels");
        let drawn = session.version;
        session.frame(&[Event::MouseMoved { x: x + 1, y }], size);
        assert_eq!(session.version, drawn, "still over it");

        session.host();
        session.frame(&[], size);
        assert_ne!(session.version, drawn, "the room");
        idle(&mut session, size);
        let drawn = session.version;
        session.input.focus = session.parts.chat_input;
        session.frame(&[Event::Text('a')], size);
        assert_ne!(session.version, drawn, "a character typed");
        idle(&mut session, size);
        let drawn = session.version;
        session.frame(&[], (1100, 800));
        assert_ne!(session.version, drawn, "a new size");
        idle(&mut session, (1100, 800));
    }

    /// The folders' art is made once however often the screen opens on them, and other folders
    /// have their own.
    #[test]
    fn the_same_folders_share_their_art() {
        let folders = |base: &str| Folders { base: base.into(), theme: None, extended: false };
        let (files, art) = resources(folders("one"));
        let (other, other_art) = resources(folders("two"));
        assert!(!std::ptr::eq(art, other_art) && files != other, "folders of their own");
        for _ in 0..20 {
            let again = resources(folders("one"));
            assert!(std::ptr::eq(again.0, files) && std::ptr::eq(again.1, art), "the same");
        }
        assert_eq!(RESOURCES.with_borrow(Vec::len), 2, "two folders, two kept");
    }

    /// The screen opened, drawn and closed again and again keeps no more images, fonts and
    /// stretched backgrounds than the first time, and a new session still draws its first frame
    /// itself, the same pixels.
    #[test]
    fn opening_the_screen_again_keeps_no_more() {
        let size = (1024, 768);
        let open = || LanSession::open_on(&here(), ("Again", size), lan::Ports::ANY);
        let Ok(mut first) = open() else { return };
        first.frame(&[], size);
        let (art, kept, pixels) = (first.art, first.art.kept(), first.pixels().0.to_vec());
        assert!(kept.0 > 0 && kept.1 > 0, "images and fonts were read: {kept:?}");
        drop(first);
        for _ in 0..3 {
            let Ok(mut again) = open() else { return };
            assert_eq!(again.version, 0, "nothing drawn yet");
            again.frame(&[], size);
            assert!(again.version > 0, "it draws its own first frame");
            assert!(std::ptr::eq(again.art, art), "the same art");
            assert!(again.pixels().0 == pixels, "the same screen");
            assert_eq!(again.art.kept(), kept, "nothing more kept");
        }
        assert_eq!(RESOURCES.with_borrow(Vec::len), 1, "one install, one kept");
    }

    /// With a GPU the screen's texels go to the recorder once a drawing: an idle frame shows
    /// the image held, a recorder that does not hold it (a new one) is given the texels again,
    /// and a second session's first drawing is not taken for the first session's.
    #[test]
    fn the_recorder_gets_the_texels_once_a_drawing() {
        let size = (1024, 768);
        let open = || LanSession::open_on(&here(), ("Idle", size), lan::Ports::ANY);
        let Ok(mut session) = open() else { return };
        // One frame shown: whether the recorder was given texels for the device to upload.
        let show = |session: &mut LanSession, batch: &mut crate::quads::Batch| {
            if let Some(image) = batch.images.get_mut(&LAN_SNAPSHOT) {
                image.fresh = false;
            }
            session.frame(&[], size);
            batch.begin(size);
            let mut canvas = view::interface::Canvas { pixels: &mut [], quads: Some(batch) };
            session.present(&mut canvas, size);
            assert_eq!(batch.quads.len(), 1, "the screen is shown every frame");
            let image = &batch.images[&LAN_SNAPSHOT];
            let shown = image.texels.iter().map(|t| t & 0xff_ffff);
            assert!(shown.eq(session.pixels().0.iter().copied()), "the screen's pixels");
            image.fresh
        };
        let mut batch = crate::quads::Batch::default();
        assert!(show(&mut session, &mut batch), "the first drawing");
        assert!(!show(&mut session, &mut batch), "held: nothing to upload");
        let mut other = crate::quads::Batch::default();
        assert!(show(&mut session, &mut other), "a recorder without it");
        assert!(!show(&mut session, &mut other), "which then holds it");
        session.host();
        assert!(show(&mut session, &mut batch), "another drawing");
        let Ok(mut second) = open() else { return };
        assert!(show(&mut second, &mut batch), "another session");
    }
}
