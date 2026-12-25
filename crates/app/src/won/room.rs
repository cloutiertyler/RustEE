//! Empire Earth's controls on the game room's tab (`notes/neoee_host.md` 9): the options
//! panel (`EELobbyGameOptionsCtrl`) and the player rows (`EELobbyPlayerOptionsCtrl`) bound to
//! the room's state (`lockstep::original_room::Room`), as the original binds them.
//!
//! - **Binding** (`InitComponent` 0067ae6b and 0068029a): each of the sixteen options has its
//!   control by name (`InitGameSettingsControlTable_0067ad51`: eleven combo boxes, then five
//!   check boxes), numbered from 1. Each of the eight rows has six controls named with the
//!   row's number from 1 (`UserNameCombo1`, `TeamCombo1`, `ColorButton1`, `CitizenCombo1`,
//!   `ObserveCheck1`, `FileTransferLabel1`), numbered `6·row + 1` on. The unit limit's list is
//!   filled with 50 to 1200 by 50, the map type's with the random-map scripts, and the victory
//!   check is hidden.
//! - **Showing the state** (`UpdateOption` 0067b0a2, `UpdateAll` 0067b15d, `UpdatePlayer`
//!   00680416): see [`RoomPanel::update_all`] and [`RoomPanel::update_player`].
//! - **Changes** (`OptionChanged` 0067b434, `PlayerOptionChanged` 006807e3): a control the
//!   person changed becomes the room's `set_option` or `change_player_option`; a joiner's option
//!   control is put back.
//!
//! The panel holds component ids only: the tree is the screen's, the room the network's.

use super::input::{Action, Input};
use super::lan_folders::ADDED_ROW;
use super::tree::{Id, Tree};
use lockstep::original_room::{self as room, Room, Sink};

/// The options' controls, in option order (0067ad51).
pub const OPTION_CONTROLS: [&str; 16] = [
    "GameTypeCombo",
    "MapSizeCombo",
    "MapTypeCombo",
    "ResourcesCombo",
    "StartingEpochCombo",
    "EndingEpochCombo",
    "GameVariantCombo",
    "DifficultyLevelCombo",
    "GameSpeedCombo",
    "GameUnitLimitCombo",
    "WondersCombo",
    "RevealMapCheck",
    "UseCustomCivsCheck",
    "LockTeamsCheck",
    "LockSpeedCheck",
    "VictoryCheck",
];

/// The last row a theme may add past the room's eight.
pub const EXTRA_ROWS_MAX: usize = 16;

/// What stays free under the last row in the panel, as the scripts leave above the first.
const PANEL_MARGIN: i32 = 5;

/// The first option shown by a check box; those before are combo boxes (0067ad51).
pub const FIRST_CHECK: u8 = 11;
/// The options whose lists NeoEE made longer, with all of NeoEE's names (`GameOptionsCtrl.cfg`
/// `Resources6`, `7`, `GameVariant3` to `5`).
const NEOEE_CHOICES: [(u8, &[&str]); 2] = [
    (
        room::RESOURCES,
        &[
            "Tournament - Low",
            "Tournament - Defensive",
            "Standard - Low",
            "Standard - High",
            "Deathmatch",
            "Unlimited",
            "None",
        ],
    ),
    (room::VARIANT, &["Tournament", "Standard", "Hyperactive", "Extreme", "Hybrid"]),
];

/// A row's controls, by the room's slot option each shows (0068029a); the last shows the
/// game file's download.
pub const ROW_CONTROLS: [&str; 6] = [
    "UserNameCombo",
    "TeamCombo",
    "ColorButton",
    "CitizenCombo",
    "ObserveCheck",
    "FileTransferLabel",
];

/// The name's colour of an absent player (0xff0000: red, the lobby's colours being `0xRRGGBB`
/// as its scripts write them **[likely]**) and of the others (0x8000000e: the colour scheme's
/// standard colour 14, `Text`), 00680416.
pub const ABSENT_NAME_COLOUR: u32 = 0xff_0000;
pub const SYSTEM_NAME_COLOUR: u32 = 0x8000_000e;

/// What a control of the room stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Game option `n`.
    Option(u8),
    /// Slot `row`'s option `option` (state, team, colour, citizens, observer, download).
    Player { row: u8, option: u8 },
}

/// What the person's side must do after a change the panel cannot finish itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Nothing.
    None,
    /// The host chose "saved game" in the game type: the file dialog opens (0067b2b2 runs
    /// `EELobbyFileDialog`); its answer goes to [`RoomPanel::saved_game_chosen`].
    ChooseSavedGame,
    /// The host chose "scenario" (dreXmod's third game type): the file dialog lists scenarios.
    ChooseScenario,
}

/// The room tab's controls (`EELobbyGameOptionsCtrl` with its `EELobbyPlayerOptionsCtrl`).
#[derive(Clone, Debug, Default)]
pub struct RoomPanel {
    pub options: [Option<Id>; 16],
    pub rows: [[Option<Id>; 6]; 8],
    /// Rows past the eighth that a theme's scripts add (dreXmod's players extension makes ten,
    /// `PlayerOptionsCtrl.cfg`): slots of a room that has them ([`Room::rows`]), else nobody's
    /// ([`RoomPanel::show_extra_rows`]).
    pub extra: Vec<[Option<Id>; 6]>,
    /// The further rows are the port's own (`lan_folders`), shown only in a room that has them.
    pub added: bool,
    /// How far below a row the next one stands, as the scripts lay them out; 0 when the rows
    /// have no containers of their own.
    pub row_step: i32,
    /// `CampaignInfoLabel`, `CampaignInfoBox1` (the map's size and type) and
    /// `CampaignInfoBox2` (the game file's description), 0067ae6b.
    pub info: [Option<Id>; 3],
    /// How many map types this computer has.
    pub maps: usize,
    /// The room has been joined or made (component event 0x186bd sets `+0x94`): until then a
    /// control's change is not the room's.
    pub active: bool,
}

/// NeoEE's map types in the order of its list (`sRandomMapGenerators`, read from the emulated
/// NeoEE's memory: sorted by the name shown, which for `_X` and `_Z` is another), by script name.
/// A room sends only a map's place in the host's list.
const NEOEE_MAPS: [&str; 35] = [
    "Continental",
    "Highlands",
    "Large Islands",
    "Mediterranean",
    "Plains",
    "Small Islands",
    "Tournament Islands",
    "_X",
    "_Z",
    "_Dryterranean",
    "_Drytinental",
    "_Large Oases",
    "_Neo 1v1 Map Pool",
    "_Neo Continental",
    "_Neo DuPlains",
    "_Neo Large Islands",
    "_Neo Mediterranean",
    "_Neo Plains",
    "_Neo Savannah",
    "_New Plains",
    "_No Resources",
    "_Small Oases",
    "_Tortured Rivers",
    "_Tunisia Oasis",
    "_Tweek My CA Micro",
    "_Twisted For Grens",
    "_Uniquely Random",
    "_Vicious Isthmi",
    "_zBG_Death Gulch",
    "_zContinents-DrOrange",
    "_zRandom Islands",
    "_zRandom Land",
    "_zTropic Island",
    "_zzPerfect Island3",
    "_zzPerfect Island4",
];

/// NeoEE's map types whose maps the port is known to make otherwise than NeoEE from the same
/// seed (`notes/random_maps.md` 6.1): a game on one would be out of sync from the first tick.
const NOT_ALIKE: [&str; 7] = [
    "_Tweek My CA Micro",
    "_Uniquely Random",
    "_Vicious Isthmi",
    "_X",
    "_zBG_Death Gulch",
    "_zRandom Land",
    "_zTropic Island",
];

/// Whether the port makes `script`'s maps otherwise than NeoEE does.
pub fn made_otherwise(script: &str) -> bool {
    let otherwise = NOT_ALIKE.iter().any(|name| name.eq_ignore_ascii_case(script));
    assert!(!otherwise || script.starts_with('_'), "none of the standard seven");
    assert!(NOT_ALIKE.iter().all(|name| NEOEE_MAPS.contains(name)), "NeoEE's names");
    otherwise
}

/// The scripts under `here` in the order of a room's map types: NeoEE's own in its list's
/// order, since a room sends only a place in the list, then any others by name.
pub fn map_types(here: &std::path::Path) -> Vec<String> {
    let mut names = crate::skirmish::map_types(here);
    let count = names.len();
    let place = |name: &str| {
        let found = NEOEE_MAPS.iter().position(|n| n.eq_ignore_ascii_case(name));
        found.unwrap_or(NEOEE_MAPS.len())
    };
    // Stable, so the others stay by name.
    names.sort_by_key(|name| place(name));
    assert_eq!(names.len(), count, "the same scripts");
    assert!(names.windows(2).all(|w| place(&w[0]) <= place(&w[1])), "in order");
    names
}

/// The room's map type when a game on it cannot go on here: one this computer lacks, or one
/// the port makes otherwise ([`made_otherwise`]). `maps` are this computer's.
pub fn refused_map(room: &Room, maps: &[String]) -> Option<String> {
    if room.plays_file() {
        return None;
    }
    if let Some(place) = room.missing_map() {
        return Some(missing_map_name(place));
    }
    let place = usize::try_from(room.option(room::MAP_TYPE)).ok()?;
    let name = maps.get(place).filter(|name| made_otherwise(name)).cloned();
    assert!(name.is_none() || room.missing_map().is_none(), "one reason");
    assert!(name.as_ref().is_none_or(|n| !n.is_empty()), "named");
    name
}

/// The name of a map type this computer lacks, by its place in the host's list: NeoEE's, or
/// its number past those.
pub fn missing_map_name(place: u32) -> String {
    let name = usize::try_from(place).ok().and_then(|at| NEOEE_MAPS.get(at));
    let text = name.map_or_else(|| format!("map type {}", place + 1), |n| (*n).to_owned());
    assert!(!text.is_empty(), "something to show");
    assert!(name.is_none_or(|n| *n == text), "NeoEE's own name");
    text
}

/// How the message about a map this computer lacks, or would make otherwise, begins.
pub const MISSING_MAP: &str = "This computer cannot make the host's map type";

/// What a person reads whose computer cannot make the host's map; a host that sent no name
/// gives none.
pub fn missing_map_text(name: &str) -> String {
    let name = if name.is_empty() { "one without a name" } else { name };
    let text = format!("{MISSING_MAP}, {name}. The host must choose another.");
    assert!(text.starts_with(MISSING_MAP), "how the list knows it");
    assert!(text.contains(name), "named");
    text
}

/// The local person's part in what the rows allow.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
    /// The names of the clients seated in each slot, as the lobby's player records hold them
    /// (`EELobbyPlayerSlot` 0067ff40: the seated client's name, else an absent player's
    /// kept name, else none).
    pub names: [String; room::ROWS as usize],
    /// The person's lobby record's byte `+10` (`FUN_0074c650`): while it is set, the person's
    /// own row is locked **[likely: the ready flag the WON room keeps per client; a ready
    /// player's choices are final]**.
    pub ready: bool,
}

impl RoomPanel {
    /// Finds the controls under the game options panel and fills the lists the code fills
    /// (0067ae6b, 0068029a). `generators` are the random-map scripts' names, in the room's
    /// map type order (`EELobbyFillMapTypeCombo` 0067f066).
    pub fn bind(tree: &mut Tree, game_options: Id, generators: &[String]) -> RoomPanel {
        let mut panel = RoomPanel::default();
        for (slot, name) in panel.options.iter_mut().zip(OPTION_CONTROLS) {
            *slot = tree.find(game_options, name);
        }
        let info = ["CampaignInfoLabel", "CampaignInfoBox1", "CampaignInfoBox2"];
        for (slot, name) in panel.info.iter_mut().zip(info) {
            *slot = tree.find(game_options, name);
        }
        if let Some(players) = tree.find(game_options, "PlayerOptions") {
            for (row, controls) in panel.rows.iter_mut().enumerate() {
                for (slot, name) in controls.iter_mut().zip(ROW_CONTROLS) {
                    *slot = tree.find(players, &format!("{name}{}", row + 1));
                }
            }
            for row in 9..=EXTRA_ROWS_MAX {
                let controls = ROW_CONTROLS.map(|name| tree.find(players, &format!("{name}{row}")));
                if controls[0].is_none() {
                    break;
                }
                panel.extra.push(controls);
            }
            let holders = panel.holders(tree);
            let named = |id: &Id| tree.node(*id).name.starts_with(ADDED_ROW);
            panel.added = holders.get(usize::from(room::SLOTS)).is_some_and(named);
            if let [first, second, ..] = holders[..] {
                panel.row_step = tree.node(second).rect.y - tree.node(first).rect.y;
            }
        }
        // The base game's lists stop at its own choices, but the room takes NeoEE's too (NeoEE's
        // host starts a new room on Unlimited resources), and a box whose value is past its list
        // draws blank: NeoEE's names are added to a shorter list **[port]**.
        for (option, names) in NEOEE_CHOICES {
            let Some(combo) = panel.options[usize::from(option)] else { continue };
            let items = &mut tree.node_mut(combo).props.items;
            let kept = items.len().min(names.len());
            items.extend(names[kept..].iter().map(|&name| name.to_owned()).filter(|_| kept > 0));
            assert!(kept == 0 || items.len() >= names.len(), "every choice has a name");
        }
        if let Some(limit) = panel.options[usize::from(room::UNIT_LIMIT)] {
            // `sprintf("%d")` from 50 in steps of 50, to 4000 as NeoEE has it (0067b002; base
            // 1.13 stops below 0x4b1).
            let last = room::UNITS_MAX / 50;
            let items: Vec<String> = (1..=last).map(|step| (step * 50).to_string()).collect();
            assert_eq!(items.last().map(String::as_str), Some("4000"), "to 4000");
            tree.node_mut(limit).props.items = items;
        }
        if let Some(map_type) = panel.options[usize::from(room::MAP_TYPE)] {
            tree.node_mut(map_type).props.items = generators.to_vec();
            panel.maps = generators.len();
        }
        if let Some(victory) = panel.options[usize::from(room::VICTORY)] {
            tree.node_mut(victory).props.visible = false;
        }
        assert!(panel.options.iter().all(|o| o.is_none_or(|id| (id as usize) < tree.nodes.len())));
        panel
    }

    /// What a component stands for, if it is one of the room's controls.
    pub fn control(&self, id: Id) -> Option<Control> {
        if let Some(option) = self.options.iter().position(|&o| o == Some(id)) {
            let option = u8::try_from(option).expect("sixteen");
            return Some(Control::Option(option));
        }
        for (row, controls) in self.rows.iter().chain(&self.extra).enumerate() {
            if let Some(option) = controls.iter().position(|&c| c == Some(id)) {
                let row = u8::try_from(row).expect("sixteen");
                let option = u8::try_from(option).expect("six");
                return Some(Control::Player { row, option });
            }
        }
        None
    }

    /// Shows option `option`'s value in its control (0067b0a2): the unit limit as its entry
    /// (`limit / 50 − 1`), another combo box its value as the entry, a check box checked for
    /// any value but 0.
    pub fn update_option(&self, tree: &mut Tree, room: &Room, option: u8) {
        let Some(Some(id)) = self.options.get(usize::from(option)) else { return };
        let value = room.option(option);
        let props = &mut tree.node_mut(*id).props;
        if option == room::UNIT_LIMIT {
            props.selected = room::unit_limit_index(value);
        } else if option < FIRST_CHECK {
            props.selected = i32::try_from(value).unwrap_or(-1);
        } else {
            props.checked = value != 0;
        }
        // The host's map, where this computer lacks it, is shown by name all the same **[port]**.
        if option == room::MAP_TYPE {
            props.items.truncate(self.maps);
            if let Some(place) = room.missing_map() {
                props.selected = i32::try_from(props.items.len()).unwrap_or(-1);
                props.items.push(format!("{} (not here)", missing_map_name(place)));
            }
        }
        assert!(option < room::OPTIONS, "one of sixteen");
    }

    /// Shows every option, then enables the controls (0067b15d): the game type for the host,
    /// the others for the host while the room plays a random map (a game file brings its own
    /// settings). A game file shows its description where the map's size and type were.
    pub fn update_all(&self, tree: &mut Tree, room: &Room) {
        for option in 0..room::OPTIONS {
            self.update_option(tree, room, option);
        }
        let plays_file = room.plays_file();
        for (option, id) in self.options.iter().enumerate() {
            let Some(id) = *id else { continue };
            let enabled = if option == 0 { room.host() } else { room.host() && !plays_file };
            tree.node_mut(id).props.enabled = enabled;
        }
        // The original hides this box from everyone (0067ae6b), leaving its option as the host's
        // last game had it, which is always on. The port shows the host what it starts
        // **[port]**.
        if let Some(victory) = self.options[usize::from(room::VICTORY)] {
            tree.node_mut(victory).props.visible = room.host();
        }
        let [label, box1, box2] = self.info;
        for (id, shown) in [(box1, !plays_file), (box2, plays_file)] {
            if let Some(id) = id {
                tree.node_mut(id).props.visible = shown;
            }
        }
        if let (true, Some(label)) = (plays_file, label) {
            let name = room.file().map(|f| utf16_text(f.name())).unwrap_or_default();
            tree.node_mut(label).props.text = name;
        }
        assert!(!plays_file || room.option(room::GAME_TYPE) != room::ROOM_RANDOM_MAP);
    }

    /// The containers of the rows, in order, each its name control's.
    fn holders(&self, tree: &Tree) -> Vec<Id> {
        let names = self.rows.iter().chain(&self.extra).filter_map(|controls| controls[0]);
        let holders: Vec<Id> = names.filter_map(|name| tree.holder(name)).collect();
        assert!(holders.len() <= EXTRA_ROWS_MAX, "a row each");
        assert!(self.extra.len() <= EXTRA_ROWS_MAX - 8, "bounded");
        holders
    }

    /// Shows the rows the room has, and stands ten or more closer together where a small window
    /// has no room for them at the scripts' own step **[port]**: at 1024 by 768 the base's panel
    /// ends under its eighth row.
    fn place_rows(&self, tree: &mut Tree, room: &Room) {
        let holders = self.holders(tree);
        let shown = if self.added { usize::from(room.rows()) } else { holders.len() };
        for &holder in holders.iter().skip(usize::from(room::SLOTS)) {
            tree.node_mut(holder).props.visible = !self.added || shown > usize::from(room::SLOTS);
        }
        let (Some(&first), true) = (holders.first(), self.row_step > 0) else { return };
        let Some(list) = tree.holder(first) else { return };
        let Some(panel) = tree.holder(list) else { return };
        let top = tree.node(first).rect;
        let room_below = tree.node(panel).rect.height - tree.node(list).rect.y - top.bottom();
        let steps = i32::try_from(shown).expect("sixteen") - 1;
        let fits = (room_below - PANEL_MARGIN) / steps.max(1);
        let step = if shown > usize::from(room::SLOTS) && fits > 0 {
            self.row_step.min(fits)
        } else {
            self.row_step
        };
        let mut y = top.y;
        for &holder in &holders {
            tree.node_mut(holder).rect.y = y;
            y += step;
        }
        assert!(step > 0 && step <= self.row_step, "down the panel, never further apart");
    }

    /// Row `row`'s controls, the eight's or a theme's further one.
    fn row(&self, row: u8) -> Option<&[Option<Id>; 6]> {
        assert!(self.extra.len() <= EXTRA_ROWS_MAX - 8, "bounded");
        let controls = self.rows.iter().chain(&self.extra).nth(usize::from(row));
        assert!(controls.is_some() || row >= room::SLOTS, "eight rows at least");
        controls
    }

    /// Shows slot `row` in its row (00680416).
    ///
    /// A person's slot (human or absent) shows the name (an absent one in blue), the observe
    /// check, and, unless observing, the colour button; the download below 100 % shows as a
    /// percentage. Any other slot shows its state's entry (open, computer, closed) and hides
    /// those three. Team and citizens show for a computer, and for a person who is not
    /// observing. Nothing changes while a game file is played. The state is the host's to
    /// change, but never its own row's; citizens are the host's; the team is the row's own
    /// person's, or the host's for a row without a person.
    pub fn update_player(&self, tree: &mut Tree, room: &Room, person: &Person, row: u8) {
        let Some(slot) = room.slot(row) else { return };
        let Some(controls) = self.row(row) else { return };
        let [name, team, colour, citizens, observe, download] = *controls;
        let options = slot.options;
        let state = options[usize::from(room::STATE)];
        let observer = options[usize::from(room::OBSERVER)] != 0;
        let plays_file = room.plays_file();
        let host = room.host();
        let own = room.own() == Some(row) && !person.ready;
        let person_row = state == room::HUMAN || state == room::ABSENT;
        let mut team_shown = state == room::COMPUTER;
        set(tree, team, |p| p.selected = i32::from(options[usize::from(room::TEAM)]));
        let citizens_entry = i32::from(options[usize::from(room::CITIZENS)]) - 1;
        set(tree, citizens, |p| p.selected = citizens_entry);
        if !room.told(row) {
            untold_row(tree, controls);
            return;
        }
        if person_row {
            team_shown = !observer;
            let seated = &person.names[usize::from(row)];
            let text = if slot.client != 0 && !seated.is_empty() {
                seated.clone()
            } else {
                utf16_or_ascii(room.absent_name(row))
            };
            let colour_of_name =
                if state == room::ABSENT { ABSENT_NAME_COLOUR } else { SYSTEM_NAME_COLOUR };
            set(tree, name, |p| {
                p.selected = -1;
                p.text.clone_from(&text);
                p.text_colour = Some(colour_of_name);
            });
            let editable = own && !plays_file;
            set(tree, observe, |p| (p.visible, p.enabled, p.checked) = (true, editable, observer));
            let chosen = i32::from(options[usize::from(room::COLOUR)]);
            set(tree, colour, |p| {
                (p.visible, p.enabled, p.selected) = (!observer, editable, chosen)
            });
            let percent = options[usize::from(room::DOWNLOAD)];
            set(tree, download, |p| {
                p.visible = percent < 100;
                p.text = format!("{percent}%");
            });
        } else {
            set(tree, name, |p| {
                (p.selected, p.text_colour) = (i32::from(state), Some(SYSTEM_NAME_COLOUR));
            });
            for id in [observe, colour, download] {
                set(tree, id, |p| p.visible = false);
            }
        }
        let name_enabled = host && room.own() != Some(row) && !plays_file;
        set(tree, name, |p| p.enabled = name_enabled);
        set(tree, citizens, |p| p.enabled = host && !plays_file);
        let team_enabled = (own || (host && !person_row)) && !plays_file;
        set(tree, team, |p| p.enabled = team_enabled);
        for id in [citizens, team] {
            set(tree, id, |p| p.visible = team_shown);
        }
        assert!(!name_enabled || host, "only the host changes a seat");
        assert!(!team_enabled || !plays_file, "a game file fixes the teams");
    }

    /// The theme's rows past the room's own: the executable's room reads and writes eight slots
    /// on the wire (the 0x67 state and the join reply loop eight, 0067a43b and 006799d9; a 0x65
    /// or 0x66 for a slot past them is refused), and NeoEE's joiner showed both extra rows "Open" in the port's eight-slot room
    /// (`original-lan-room-joiner.png`). A host's show "Open", disabled, as an open row shows:
    /// nobody can sit there. A joiner cannot know that of its host, and shows them as untold
    /// **[port]**.
    pub fn show_extra_rows(&self, tree: &mut Tree, room: &Room) {
        let filled = usize::from(room.rows() - room::SLOTS);
        for controls in self.extra.iter().skip(filled).copied() {
            if !room.host() {
                untold_row(tree, &controls);
                continue;
            }
            let [name, team, colour, citizens, observe, download] = controls;
            set(tree, name, |p| {
                (p.selected, p.enabled) = (i32::from(room::OPEN), false);
                p.text_colour = Some(SYSTEM_NAME_COLOUR);
            });
            for id in [team, colour, citizens, observe, download] {
                set(tree, id, |p| p.visible = false);
            }
        }
        self.place_rows(tree, room);
        assert!(self.extra.len() <= EXTRA_ROWS_MAX - 8, "bounded");
    }

    /// Every row (00680751).
    pub fn update_players(&self, tree: &mut Tree, room: &Room, person: &Person) {
        for row in 0..room.rows() {
            self.update_player(tree, room, person, row);
        }
    }

    /// The person changed option `option`'s control (0067b434): a joiner's control is put
    /// back; the host's game type goes through the file dialog or back to a random map; any
    /// other becomes the room's option, sent to everyone. The unit limit is its entry's
    /// `(entry + 1) · 50`; a combo box with no entry chosen changes nothing.
    pub fn option_changed(
        &self,
        tree: &mut Tree,
        room: &mut Room,
        option: u8,
        sink: &mut dyn Sink,
    ) -> Follow {
        let Some(Some(id)) = self.options.get(usize::from(option)) else { return Follow::None };
        if !self.active {
            return Follow::None;
        }
        if !room.host() {
            self.update_option(tree, room, option);
            return Follow::None;
        }
        let props = &tree.node(*id).props;
        if option == room::GAME_TYPE {
            return self.game_type_changed(tree, room, sink);
        }
        let value = if option < FIRST_CHECK {
            let Ok(entry) = u32::try_from(props.selected) else { return Follow::None };
            if option == room::UNIT_LIMIT { room::unit_limit_from_index(entry) } else { entry }
        } else {
            u32::from(props.checked)
        };
        room.set_option(option, value, true, sink);
        assert!(room.host(), "the host's option");
        Follow::None
    }

    /// The host's game type combo changed (0067b2b2): "saved game" opens the file dialog;
    /// the random map is taken at once, reopening absent seats.
    fn game_type_changed(&self, tree: &mut Tree, room: &mut Room, sink: &mut dyn Sink) -> Follow {
        let Some(id) = self.options[0] else { return Follow::None };
        match tree.node(id).props.selected {
            1 => Follow::ChooseSavedGame,
            2 => Follow::ChooseScenario,
            0 => {
                room.set_game_type(false, sink);
                Follow::None
            }
            _ => Follow::None,
        }
    }

    /// The file dialog's answer: a saved game chosen (the dialog's OK, 0x186a1) makes the room
    /// play it; otherwise the combo goes back to the game type the room had (0067b2b2).
    pub fn saved_game_chosen(
        &self,
        tree: &mut Tree,
        room: &mut Room,
        file: Option<room::GameFile>,
        sink: &mut dyn Sink,
    ) {
        match file {
            Some(file) => room.choose_file(false, file, sink),
            None => self.update_option(tree, room, room::GAME_TYPE),
        }
        assert!(room.host(), "the host chooses the file");
    }

    /// The person changed slot `row`'s option `option` (006807e3): the state and team are
    /// their combo's entry, the colour the button's, the citizens the entry plus one, the
    /// observer the check; the room decides whether it may (`change_player_option`).
    pub fn player_option_changed(
        &self,
        tree: &Tree,
        room: &Room,
        row: u8,
        option: u8,
        sink: &mut dyn Sink,
    ) -> bool {
        let Some(Some(id)) = self.row(row).map(|c| c[usize::from(option)]) else {
            return false;
        };
        if option >= room::DOWNLOAD {
            return false;
        }
        let props = &tree.node(id).props;
        let entry = u8::try_from(props.selected).unwrap_or(0);
        let value = match option {
            room::STATE | room::TEAM | room::COLOUR => entry,
            room::CITIZENS => entry.wrapping_add(1),
            _ => u8::from(props.checked),
        };
        assert!(option < room::DOWNLOAD, "five options a person picks");
        room.change_player_option(row, option, value, sink)
    }
}

impl RoomPanel {
    /// What the person did on the room's controls (`HandleComponentEvent` 0067b514: a combo's
    /// choice or a check's click, events 0xf and 0x1b, is option `id − 1`; the rows' own
    /// handler likewise): the option or the row's option changes, as the room allows.
    pub fn act(
        &self,
        tree: &mut Tree,
        room: &mut Room,
        action: &Action,
        sink: &mut dyn Sink,
    ) -> Follow {
        let (id, colour) = match *action {
            Action::Selected { combo, .. } => (combo, None),
            Action::Toggled { id, .. } => (id, None),
            Action::Colour { button, colour } => (button, Some(colour)),
            _ => return Follow::None,
        };
        match self.control(id) {
            Some(Control::Option(option)) => self.option_changed(tree, room, option, sink),
            Some(Control::Player { row, option }) => {
                if let Some(colour) = colour {
                    tree.node_mut(id).props.selected = i32::from(colour);
                }
                if self.active {
                    self.player_option_changed(tree, room, row, option, sink);
                }
                Follow::None
            }
            None => Follow::None,
        }
    }

    /// A colour chooser opened on a row's button: every colour a row holds, the row's own
    /// included, is not offered (`EELobbyColorChooser::AddedToParent` 006771cf calls 0067948e
    /// with no row excepted, −1; NeoEE's picker shows the player's own colour's cell empty,
    /// `original-lan-colour-picker.png`).
    pub fn chooser_opened(&self, input: &mut Input, room: &Room) {
        let Some(chooser) = &mut input.chooser else { return };
        if let Some(Control::Player { .. }) = self.control(chooser.button) {
            chooser.taken = room.taken_colours(room::ROWS);
        }
        assert!(!chooser.taken.iter().all(|t| *t), "a colour is always free");
    }
}

/// The sixteen colours the colour buttons and chooser show, `0x00RRGGBB`
/// (`EELobbyGetPlayerColors` 0067f125): each of the game's player colours (`EEGetPlayerColor`
/// 00526b85, the colour table's records in order, `dbcolortable`) times 255.0, truncated
/// (`_ftol`) and held to 0..255; a colour the table lacks is white (`DAT_008cfa60`).
pub fn player_colours(table: &[[f32; 3]]) -> [u32; 16] {
    let mut colours = [0u32; 16];
    for (index, out) in colours.iter_mut().enumerate() {
        let colour = table.get(index).unwrap_or(&[1.0; 3]);
        // An `f32` times 255 is exact in an `f64`, as in the x87's extended precision.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "held to 0..255"
        )]
        let channel = |c: f32| ((f64::from(c) * 255.0) as i32).clamp(0, 255) as u32;
        *out = channel(colour[0]) << 16 | channel(colour[1]) << 8 | channel(colour[2]);
    }
    assert!(colours.iter().all(|c| *c <= 0xff_ffff), "plain colours");
    colours
}

/// The name of a row nothing has been said about.
const UNTOLD_ROW: &str = "Unknown";

/// A joiner's row whose holder it has not been told: no state's entry, so never "Open", and
/// nothing to change **[port]**.
fn untold_row(tree: &mut Tree, controls: &[Option<Id>; 6]) {
    let [name, team, colour, citizens, observe, download] = *controls;
    set(tree, name, |p| {
        (p.selected, p.enabled, p.text_colour) = (-1, false, Some(SYSTEM_NAME_COLOUR));
        UNTOLD_ROW.clone_into(&mut p.text);
    });
    for id in [team, colour, citizens, observe, download] {
        set(tree, id, |p| p.visible = false);
    }
    let props = |id: Option<Id>| id.map(|id| tree.node(id).props.clone());
    assert!(props(name).is_none_or(|p| !p.enabled && p.selected < 0), "nothing to choose");
    assert!(props(team).is_none_or(|p| !p.visible), "no team of nobody known");
}

/// Sets properties of a control that exists.
fn set(tree: &mut Tree, id: Option<Id>, change: impl FnOnce(&mut super::tree::Props)) {
    if let Some(id) = id {
        change(&mut tree.node_mut(id).props);
    }
}

/// UTF-16 little-endian text.
fn utf16_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// A slot's name: the room keeps the bytes as they came (the WON names are UTF-16).
fn utf16_or_ascii(bytes: &[u8]) -> String {
    let wide = bytes.len() % 2 == 0 && bytes.chunks_exact(2).all(|p| p[1] == 0);
    if wide { utf16_text(bytes) } else { String::from_utf8_lossy(bytes).into_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockstep::original_room::{Event, To};

    struct Sent(Vec<(To, Vec<u8>)>, Vec<Event>);

    impl Sink for Sent {
        fn send(&mut self, to: To, body: &[u8]) {
            self.0.push((to, body.to_vec()));
        }
        fn event(&mut self, event: Event) {
            self.1.push(event);
        }
    }

    /// A game options panel with every control the code looks for, as the scripts name them.
    fn panel_tree() -> (Tree, Id) {
        let mut tree = Tree::default();
        let options = tree.add("EELobbyGameOptionsCtrl", "GameOptions", None).unwrap();
        for (index, name) in OPTION_CONTROLS.iter().enumerate() {
            let kind = if index < usize::from(FIRST_CHECK) { "WONComboBox" } else { "WONCheckBox" };
            tree.add(kind, name, Some(options)).unwrap();
        }
        for name in ["CampaignInfoLabel", "CampaignInfoBox1", "CampaignInfoBox2"] {
            tree.add("Container", name, Some(options)).unwrap();
        }
        let players = tree.add("EELobbyPlayerOptionsCtrl", "PlayerOptions", Some(options)).unwrap();
        for row in 1..=8 {
            for name in ROW_CONTROLS {
                tree.add("WONComboBox", &format!("{name}{row}"), Some(players)).unwrap();
            }
        }
        (tree, options)
    }

    /// The base scripts' five resources and two variants get NeoEE's further names, so a room on
    /// Unlimited is not a blank box; a list a script leaves empty stays so.
    #[test]
    fn a_shorter_list_gets_neoees_names() {
        let (mut tree, options) = panel_tree();
        let found = |tree: &Tree, at: u8| {
            tree.find(options, OPTION_CONTROLS[usize::from(at)]).expect("a combo")
        };
        let resources = found(&tree, room::RESOURCES);
        let five = (1..=5).map(|n| format!("Resources{n}")).collect::<Vec<_>>();
        tree.node_mut(resources).props.items = five;
        let variant = found(&tree, room::VARIANT);
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        let items = &tree.node(resources).props.items;
        assert_eq!(items[4..], ["Resources5", "Unlimited", "None"]);
        assert!(tree.node(variant).props.items.is_empty());
        let mut room = Room::new(true, 4);
        assert!(room.set_option(room::RESOURCES, 5, true, &mut Sent(Vec::new(), Vec::new())));
        panel.update_option(&mut tree, &room, room::RESOURCES);
        assert_eq!(tree.node(resources).props.selected, 5);
    }

    #[test]
    fn binding_numbers_the_controls_and_fills_the_lists() {
        // 0067ae6b: the unit limit runs 50..4000 by 50, the map types are the scripts, the
        // victory check is hidden; 0068029a: each row's six controls by their numbered names.
        let (mut tree, options) = panel_tree();
        let maps = vec!["Continental".to_owned(), "Highlands".to_owned()];
        let panel = RoomPanel::bind(&mut tree, options, &maps);
        let limit = panel.options[usize::from(room::UNIT_LIMIT)].unwrap();
        assert_eq!(tree.node(limit).props.items.len(), 80);
        assert_eq!(tree.node(limit).props.items[0], "50");
        let map_type = panel.options[usize::from(room::MAP_TYPE)].unwrap();
        assert_eq!(tree.node(map_type).props.items, maps);
        assert!(!tree.node(panel.options[15].unwrap()).props.visible);
        let colour3 = panel.rows[2][2].unwrap();
        assert_eq!(tree.node(colour3).name, "ColorButton3");
        assert_eq!(panel.control(colour3), Some(Control::Player { row: 2, option: room::COLOUR }));
        assert_eq!(panel.control(limit), Some(Control::Option(room::UNIT_LIMIT)));
    }

    #[test]
    fn the_host_sees_its_row_and_a_computer_row_as_the_original_shows_them() {
        // 00680416 for the host's own slot 0 (a person: name, colour, observe) and a computer
        // in slot 1 (its state's entry, team and citizens, no colour), and 0067b15d's
        // enabling while a random map is played.
        let (mut tree, options) = panel_tree();
        let mut panel = RoomPanel::bind(&mut tree, options, &[]);
        panel.active = true;
        let mut room = Room::new(true, 4);
        room.seat_host(7);
        let mut sent = Sent(Vec::new(), Vec::new());
        assert!(room.change_player_option(1, room::STATE, room::COMPUTER, &mut sent));
        // The host applies its own 0x65 when it comes back (007cd790); here the panel only
        // shows the room, so the state is set through the room's receiving path.
        let body = sent.0.last().unwrap().1.clone();
        let ctx = room::Context { seated: &|_| true, dialog: false };
        room.receive((7, 0), &body, ctx, &mut sent).unwrap();
        panel.update_all(&mut tree, &room);
        panel.update_players(&mut tree, &room, &Person::default());
        let [name0, team0, colour0, _, observe0, download0] = panel.rows[0].map(Option::unwrap);
        assert!(!tree.node(name0).props.enabled, "the host's own seat is fixed");
        assert!(tree.node(team0).props.enabled && tree.node(colour0).props.enabled);
        assert!(tree.node(colour0).props.visible && tree.node(observe0).props.visible);
        assert!(!tree.node(download0).props.visible, "the file is here");
        let [name1, team1, colour1, citizens1, _, _] = panel.rows[1].map(Option::unwrap);
        assert_eq!(tree.node(name1).props.selected, i32::from(room::COMPUTER));
        assert!(tree.node(name1).props.enabled, "the host changes another seat");
        assert!(tree.node(team1).props.visible && tree.node(citizens1).props.visible);
        assert_eq!(tree.node(citizens1).props.selected, 4, "five citizens");
        assert!(!tree.node(colour1).props.visible);
        assert!(tree.node(panel.options[3].unwrap()).props.enabled);
    }

    #[test]
    fn a_joiner_cannot_change_options_and_its_change_is_put_back() {
        // 0067b434: without the host's rights the control shows the room's value again.
        let (mut tree, options) = panel_tree();
        let mut panel = RoomPanel::bind(&mut tree, options, &[]);
        panel.active = true;
        let mut room = Room::new(false, 4);
        let mut sent = Sent(Vec::new(), Vec::new());
        let combo = panel.options[usize::from(room::RESOURCES)].unwrap();
        tree.node_mut(combo).props.selected = 3;
        panel.option_changed(&mut tree, &mut room, room::RESOURCES, &mut sent);
        assert_eq!(tree.node(combo).props.selected, 0);
        assert!(sent.0.is_empty(), "nothing sent");
    }

    #[test]
    fn the_hosts_unit_limit_goes_out_as_units() {
        // 0067b434: entry 3 of the unit limit is (3 + 1) · 50 = 200 units, set and sent.
        let (mut tree, options) = panel_tree();
        let mut panel = RoomPanel::bind(&mut tree, options, &[]);
        panel.active = true;
        let mut room = Room::new(true, 4);
        let mut sent = Sent(Vec::new(), Vec::new());
        let combo = panel.options[usize::from(room::UNIT_LIMIT)].unwrap();
        tree.node_mut(combo).props.selected = 3;
        panel.option_changed(&mut tree, &mut room, room::UNIT_LIMIT, &mut sent);
        assert_eq!(room.option(room::UNIT_LIMIT), 200);
        assert_eq!(sent.0.len(), 1, "one 0x64");
        let follow = {
            let game_type = panel.options[0].unwrap();
            tree.node_mut(game_type).props.selected = 1;
            panel.option_changed(&mut tree, &mut room, room::GAME_TYPE, &mut sent)
        };
        assert_eq!(follow, Follow::ChooseSavedGame);
    }

    #[test]
    fn a_row_change_goes_to_the_room_and_a_cancelled_dialog_puts_the_type_back() {
        // 006807e3: the host picks "computer" in row 2's name combo, which goes out as a
        // 0x65 (state 1); a citizens entry of 6 is 7 citizens. 0067b2b2: the file dialog
        // cancelled shows the room's game type again.
        let (mut tree, options) = panel_tree();
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        let mut room = Room::new(true, 4);
        room.seat_host(7);
        let mut sent = Sent(Vec::new(), Vec::new());
        let name = panel.rows[1][0].unwrap();
        tree.node_mut(name).props.selected = i32::from(room::COMPUTER);
        assert!(panel.player_option_changed(&tree, &room, 1, room::STATE, &mut sent));
        let expected = vec![room::PLAYER_OPTION, 1, room::STATE, room::COMPUTER];
        assert_eq!(sent.0.last().map(|s| s.1.clone()), Some(expected));
        let citizens = panel.rows[1][3].unwrap();
        tree.node_mut(citizens).props.selected = 6;
        assert!(panel.player_option_changed(&tree, &room, 1, room::CITIZENS, &mut sent));
        assert_eq!(sent.0.last().map(|s| s.1[3]), Some(7));
        assert!(!panel.player_option_changed(&tree, &room, 1, room::DOWNLOAD, &mut sent));
        let game_type = panel.options[0].unwrap();
        tree.node_mut(game_type).props.selected = 1;
        panel.saved_game_chosen(&mut tree, &mut room, None, &mut sent);
        assert_eq!(tree.node(game_type).props.selected, 0);
    }

    /// `EELobbyGetPlayerColors` (0067f125): each channel is the table's float times 255,
    /// truncated and held to 0..255; a colour the table lacks is white.
    #[test]
    fn the_player_colours_truncate_and_clamp() {
        let colours = player_colours(&[[1.0, 0.5, 0.0], [2.0, -1.0, 0.999], [0.2, 0.4, 0.6]]);
        assert_eq!(colours[0], 0xff_7f_00, "0.5 · 255 = 127.5 truncates to 127");
        assert_eq!(colours[1], 0xff_00_fe, "held to the byte, 0.999 · 255 = 254.7");
        assert_eq!(colours[2], 0x33_66_99);
        assert!(colours[3..].iter().all(|c| *c == 0xff_ffff), "missing records are white");
        assert_eq!(player_colours(&[]), [0xff_ffff; 16], "white past the table");
    }

    /// The names the room keeps are UTF-16 little-endian from the wire, or plain bytes for a
    /// name typed locally: wide text with zero high bytes decodes as UTF-16, anything else as
    /// UTF-8, and an odd length is never wide.
    #[test]
    fn slot_names_decode_as_the_room_holds_them() {
        assert_eq!(utf16_text(&[b'H', 0, b'i', 0]), "Hi");
        assert_eq!(utf16_or_ascii(&[b'H', 0, b'i', 0]), "Hi");
        assert_eq!(utf16_or_ascii(b"Hi"), "Hi", "ascii that is not wide reads as itself");
        assert_eq!(utf16_or_ascii(b"abc"), "abc", "odd length");
        assert_eq!(utf16_or_ascii(&[]), "");
        // A UTF-16 character above 0xff has a nonzero high byte, so the name is not "wide" and
        // reads as the bytes (the heuristic keeps only Latin-1 names).
        assert_eq!(utf16_or_ascii(&[0x41, 0x03]), "A\u{3}");
        assert_eq!(utf16_text(&[0x41, 0x03]), "\u{341}", "the plain decoder reads it");
    }

    /// A control the room does not own is nothing; the option controls and the rows' six map
    /// to their option and row, and the unit limit's list is the only one with 24 entries.
    #[test]
    fn controls_map_to_options_and_rows() {
        let (mut tree, options) = panel_tree();
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        for option in 0..room::OPTIONS {
            let id = panel.options[usize::from(option)].unwrap();
            assert_eq!(panel.control(id), Some(Control::Option(option)));
        }
        for row in 0..8u8 {
            for option in 0..6u8 {
                let id = panel.rows[usize::from(row)][usize::from(option)].unwrap();
                assert_eq!(panel.control(id), Some(Control::Player { row, option }));
            }
        }
        assert_eq!(panel.control(options), None, "the panel itself");
        assert_eq!(panel.info.iter().flatten().count(), 3, "the three info labels");
        for id in panel.info.iter().flatten() {
            assert_eq!(panel.control(*id), None);
        }
    }

    /// A panel whose script lacks the controls binds none of them and shows nothing, without
    /// failing (`tree.find` finds none).
    #[test]
    fn an_empty_panel_binds_nothing_and_updates_nothing() {
        let mut tree = Tree::default();
        let options = tree.add("EELobbyGameOptionsCtrl", "GameOptions", None).unwrap();
        let panel = RoomPanel::bind(&mut tree, options, &["Continental".to_owned()]);
        assert!(panel.options.iter().all(Option::is_none));
        assert!(panel.rows.iter().flatten().all(Option::is_none));
        assert!(panel.extra.is_empty());
        let room = Room::new(true, 4);
        panel.update_all(&mut tree, &room);
        panel.update_players(&mut tree, &room, &Person::default());
        assert!(!panel.player_option_changed(
            &tree,
            &room,
            0,
            room::STATE,
            &mut Sent(Vec::new(), Vec::new())
        ));
    }

    /// The value of a combo is its entry, a check box is checked for any value but 0, and the
    /// unit limit shows its entry (`limit / 50 - 1`), not the limit (0067b0a2).
    #[test]
    fn options_show_as_entries_and_checks() {
        let (mut tree, options) = panel_tree();
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        let mut room = Room::new(true, 4);
        let mut sent = Sent(Vec::new(), Vec::new());
        room.set_option(room::RESOURCES, 2, true, &mut sent);
        room.set_option(room::UNIT_LIMIT, 300, true, &mut sent);
        room.set_option(room::REVEAL_MAP, 1, true, &mut sent);
        panel.update_all(&mut tree, &room);
        let get = |option: u8| tree.node(panel.options[usize::from(option)].unwrap()).props.clone();
        assert_eq!(get(room::RESOURCES).selected, 2);
        assert_eq!(get(room::UNIT_LIMIT).selected, 5, "300 units is the sixth entry");
        assert!(get(room::REVEAL_MAP).checked);
        assert!(!get(room::LOCK_TEAMS).checked);
    }

    /// The options are the host's to change, and only the game type while a game file is
    /// played; a joiner's are all disabled (0067b15d).
    #[test]
    fn only_the_host_can_change_the_options() {
        let (mut tree, options) = panel_tree();
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        let joiner = Room::new(false, 4);
        panel.update_all(&mut tree, &joiner);
        for id in panel.options.iter().flatten() {
            assert!(!tree.node(*id).props.enabled, "a joiner changes nothing");
        }
        let host = Room::new(true, 4);
        panel.update_all(&mut tree, &host);
        assert!(panel.options.iter().flatten().all(|id| tree.node(*id).props.enabled));
        assert!(tree.node(panel.info[1].unwrap()).props.visible, "the map's size and type");
        assert!(!tree.node(panel.info[2].unwrap()).props.visible, "not a file's description");
    }

    /// A theme's rows past the eighth bind in order up to 16 and stop at the first gap; each
    /// shows "Open", disabled, with its other controls hidden, in a room of eight, and a click on
    /// one changes nothing.
    #[test]
    fn extra_rows_show_open_and_belong_to_no_slot() {
        let (mut tree, options) = panel_tree();
        let players = tree.find(options, "PlayerOptions").unwrap();
        for row in [9, 10, 12] {
            for name in ROW_CONTROLS {
                tree.add("WONComboBox", &format!("{name}{row}"), Some(players)).unwrap();
            }
        }
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        assert_eq!(panel.extra.len(), 2, "rows 9 and 10; the gap before 12 ends it");
        let mut room = Room::new(true, 4);
        panel.show_extra_rows(&mut tree, &room);
        let mut sent = Sent(Vec::new(), Vec::new());
        assert!(!panel.player_option_changed(&tree, &room, 8, room::TEAM, &mut sent));
        assert!(sent.0.is_empty(), "no slot's");
        for [name, team, colour, citizens, observe, download] in panel.extra.iter().copied() {
            let name = tree.node(name.unwrap()).props.clone();
            assert_eq!(name.selected, i32::from(room::OPEN));
            assert!(!name.enabled);
            assert_eq!(name.text_colour, Some(SYSTEM_NAME_COLOUR));
            for id in [team, colour, citizens, observe, download].map(Option::unwrap) {
                assert!(!tree.node(id).props.visible);
            }
        }
        // A joiner has not been told what a host's further rows hold, so none says "Open".
        let joiner = Room::new(false, 4);
        panel.show_extra_rows(&mut tree, &joiner);
        for [name, team, colour, citizens, observe, download] in panel.extra.iter().copied() {
            let name = tree.node(name.unwrap()).props.clone();
            assert_eq!((name.selected, name.text.as_str()), (-1, UNTOLD_ROW));
            assert!(!name.enabled);
            for id in [team, colour, citizens, observe, download].map(Option::unwrap) {
                assert!(!tree.node(id).props.visible);
            }
        }
        // A room with dreXmod's two rows fills them like any other.
        room.extend();
        panel.update_players(&mut tree, &room, &Person::default());
        panel.show_extra_rows(&mut tree, &room);
        for row in 8..room::ROWS {
            let [name, team, ..] = panel.extra[usize::from(row - room::SLOTS)];
            assert!(tree.node(name.unwrap()).props.enabled, "the host may seat a computer");
            assert!(!tree.node(team.unwrap()).props.visible, "an open row has no team");
            let control = panel.control(team.unwrap());
            assert_eq!(control, Some(Control::Player { row, option: room::TEAM }));
        }
    }

    /// A control change made before the room is joined or made is not the room's, and a combo
    /// with no entry chosen (-1) changes nothing; a check box sends 1 or 0.
    #[test]
    fn an_inactive_panel_and_an_unchosen_entry_change_nothing() {
        let (mut tree, options) = panel_tree();
        let mut panel = RoomPanel::bind(&mut tree, options, &[]);
        let mut room = Room::new(true, 4);
        let mut sent = Sent(Vec::new(), Vec::new());
        let combo = panel.options[usize::from(room::RESOURCES)].unwrap();
        tree.node_mut(combo).props.selected = 2;
        panel.option_changed(&mut tree, &mut room, room::RESOURCES, &mut sent);
        assert!(sent.0.is_empty(), "not active yet");
        panel.active = true;
        tree.node_mut(combo).props.selected = -1;
        panel.option_changed(&mut tree, &mut room, room::RESOURCES, &mut sent);
        assert!(sent.0.is_empty(), "no entry");
        let check = panel.options[usize::from(room::LOCK_TEAMS)].unwrap();
        tree.node_mut(check).props.checked = true;
        panel.option_changed(&mut tree, &mut room, room::LOCK_TEAMS, &mut sent);
        assert_eq!(room.option(room::LOCK_TEAMS), 1);
        assert_eq!(sent.0.len(), 1);
    }

    /// What the person did becomes the room's change only for a room control: a click on
    /// anything else, or a typed line, changes nothing, and a colour pick shows on the button
    /// whether or not the room accepts it.
    #[test]
    fn actions_on_other_controls_do_nothing_and_a_colour_pick_shows() {
        let (mut tree, options) = panel_tree();
        let mut panel = RoomPanel::bind(&mut tree, options, &[]);
        panel.active = true;
        let mut room = Room::new(true, 4);
        room.seat_host(7);
        let mut sent = Sent(Vec::new(), Vec::new());
        let stray = Action::Clicked(options);
        assert_eq!(panel.act(&mut tree, &mut room, &stray, &mut sent), Follow::None);
        let line = Action::Entered { id: options, text: "hi".into() };
        assert_eq!(panel.act(&mut tree, &mut room, &line, &mut sent), Follow::None);
        let unbound = Action::Toggled { id: options, checked: true };
        assert_eq!(panel.act(&mut tree, &mut room, &unbound, &mut sent), Follow::None);
        assert!(sent.0.is_empty());
        let button = panel.rows[0][usize::from(room::COLOUR)].unwrap();
        let pick = Action::Colour { button, colour: 9 };
        panel.act(&mut tree, &mut room, &pick, &mut sent);
        assert_eq!(tree.node(button).props.selected, 9, "the button shows the pick");
    }

    /// A room refuses a map past this computer's list and one the port makes otherwise than
    /// NeoEE, by name, and neither while a game file is played.
    #[test]
    fn a_room_refuses_the_maps_it_cannot_make() {
        let maps = ["Continental", "_X", "_Neo Plains"].map(str::to_owned);
        let mut room = Room::new(true, 3);
        let mut sent = Sent(Vec::new(), Vec::new());
        assert_eq!(refused_map(&room, &maps), None, "Continental");
        assert!(room.set_option(room::MAP_TYPE, 1, true, &mut sent));
        assert_eq!(refused_map(&room, &maps).as_deref(), Some("_X"));
        assert!(room.set_option(room::MAP_TYPE, 2, true, &mut sent));
        assert_eq!(refused_map(&room, &maps), None, "made alike");
        assert!(NEOEE_MAPS[..7].iter().all(|name| !made_otherwise(name)));
        assert!(missing_map_text("_X").contains("_X"), "named");
    }

    /// The chooser a row's colour button opens offers no colour a row holds; a chooser from
    /// anything else, or none open, is left alone (`AddedToParent` 006771cf).
    #[test]
    fn a_rows_chooser_is_told_the_taken_colours() {
        let (mut tree, options) = panel_tree();
        let panel = RoomPanel::bind(&mut tree, options, &[]);
        let mut room = Room::new(true, 4);
        room.seat_host(7);
        let mut input = Input::default();
        panel.chooser_opened(&mut input, &room);
        assert!(input.chooser.is_none());
        let open = |button| super::super::input::Chooser {
            button,
            rect: super::super::tree::Rect { x: 0, y: 0, width: 120, height: 120 },
            hovered: -1,
            taken: [false; 16],
        };
        input.chooser = Some(open(options));
        panel.chooser_opened(&mut input, &room);
        assert_eq!(input.chooser.unwrap().taken, [false; 16], "not a row's button");
        let button = panel.rows[0][usize::from(room::COLOUR)].unwrap();
        input.chooser = Some(open(button));
        panel.chooser_opened(&mut input, &room);
        assert_eq!(input.chooser.unwrap().taken, room.taken_colours(room::ROWS));
    }
}
