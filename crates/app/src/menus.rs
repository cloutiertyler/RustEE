//! The menus before a game (`notes/interface.md` 8, 10, 11): the main menu (form 12) and the
//! screens its buttons lead to, each a form from the user's interface databases, with the one
//! showing.

use std::collections::BTreeMap;
use view::interface::Canvas;

/// The single-player menu (form 6), the main menu's Single Player button, and the
/// single-player menu's Main Menu button.
pub const SINGLE_PLAYER_FORM: i32 = 6;
pub const SINGLE_PLAYER: u32 = 350;
pub const BACK_TO_MAIN: u32 = 363;
/// The main menu's Multiplayer button, which opens the WON lobby's LAN screen.
pub const MULTIPLAYER: u32 = 351;
/// The refusal of a player's name that fails [`valid_name`].
const PLAYER_NAME_INVALID: u32 = 0x2714;
/// The scenario screen (form 20, "Scenario Load Screen"), the single-player menu's Play
/// Scenario button, and the screen's Load and Cancel buttons.
pub const SCENARIO_FORM: i32 = 20;
pub const PLAY_SCENARIO: u32 = 359;
pub const LOAD_SCENARIO: u32 = 560;
/// The single-player menu's Load Saved Game button ("SP Load Saved Game Button"): it opens the
/// saved game screen (form 13, [`SAVED_FORM`]).
pub const LOAD_SAVED_GAME: u32 = 361;
/// A saved game's extension, as the user's saves are named.
pub const SAVED_GAME_EXTENSION: &str = "ees";
pub const CANCEL_SCENARIO: u32 = 561;
/// The saved game screen (form 13, "Single Player Load Game Screen"): the single-player menu's
/// Load Saved Game button opens it (event 38, vtable 00835560's `ProcessEvent` 005d8156 asks
/// `UIManager::GetFormByID(0xd)` and swaps to it) **[sure]**, and its controls are Load (393,
/// event 41), the list (394, a double press is event 42, the same handler), Cancel (390, event 43,
/// 005d88c0 pops back to the menu) and Delete (392, event 44, the question 0x271d) (`notes/
/// interface.md` 18).
pub const SAVED_FORM: i32 = 13;
/// The play campaign form's Play Saved Game button (403, event 90) opens the same screen as the
/// single-player menu's (the factory at 0065b684 gives event 90 the vtable 00835560 too), and
/// Cancel pops back to whichever form opened it.
pub const PLAY_SAVED_GAME: u32 = 403;
/// The single-player menu's "SP Learning Scenarios Button" (362): event 93 (`EEUIEPCELearningCampaign`
/// 005d1ec2) describes the learning campaign and starts it with the list-all flag set
/// (`StartCampaign` 005d1aab's last argument 1) **[sure]**; event 37, its other binding, is a
/// handler that does nothing (00628e89).
pub const LEARNING_CAMPAIGN: u32 = 362;
const LEARNING_CAMPAIGN_NAME: &str = "EELearningCampaign";
pub const SAVED_LOAD: u32 = 393;
pub const SAVED_CANCEL: u32 = 390;
pub const SAVED_DELETE: u32 = 392;
/// The question Delete asks before it removes the selected game (`FUN_005d5f39`, string 0x271d),
/// and the port's own number for its Yes **[port]**.
pub const SAVED_DELETE_QUESTION: u32 = 0x271d;
const SAVED_DELETE_CONFIRMED: u32 = 0x0004_0000 | SAVED_DELETE;
const _: () = assert!(SAVED_DELETE_CONFIRMED > 0xffff, "past every control position");
/// Restore Defaults' question answered Yes, as a control past every position.
const RESTORE_CONFIRMED: u32 = 0x0008_0000 | crate::preferences::RESTORE_DEFAULTS;
const _: () = assert!(RESTORE_CONFIRMED > 0xffff && RESTORE_CONFIRMED != SAVED_DELETE_CONFIRMED);
/// The scenario screen's file list ("SL Load File List").
#[cfg(test)]
pub const LIST_CONTROL: u32 = 558;
/// The random-map setup screen (form 26, `crate::lobby`).
pub const SETUP_FORM: i32 = crate::lobby::SETUP_FORM;
/// The play campaign form (form 8), the single-player menu's Play Campaign button, and the
/// form's Back to Single Player button.
pub const PLAY_CAMPAIGN_FORM: i32 = 8;
pub const PLAY_CAMPAIGN: u32 = 358;
pub const BACK_TO_SINGLE_PLAYER: u32 = 404;
/// The campaign screen (form 33, "Campaign Scenario Select Form"): its Start Game and Back
/// buttons.
pub const CAMPAIGN_FORM: i32 = 33;
pub const START_CAMPAIGN_SCENARIO: u32 = 2958;
/// What the campaign screen shows when a campaign or its scenario does not open, "the file
/// couldn't be opened" (`EEUIECSSEStartScenario` 005c1f05, `FillCampaignScenarioSelectForm`
/// 005c11b7).
const UNOPENED: u32 = 0x1bf0;
pub const CAMPAIGN_BACK: u32 = 2959;
/// The game settings screen (form 5) and the main menu's Game Settings button.
pub const SETTINGS_FORM: i32 = 5;
pub const GAME_SETTINGS: u32 = 353;

/// The old campaign forms the shipped game never opens: "Choose Campaign Screen" (form 10) and
/// "Campaign Screen" (form 14). Nothing binds their controls (`notes/interface.md` 14), so they
/// are drawn for the comparison only and are not among the forms shown.
#[cfg(test)]
pub const CHOOSE_CAMPAIGN_FORM: i32 = 10;
#[cfg(test)]
pub const OLD_CAMPAIGN_FORM: i32 = 14;

/// The custom campaign chooser (form 34, `crate::custom_campaign`), the play campaign form's
/// Custom Campaign button opens it.
pub const CUSTOM_FORM: i32 = crate::custom_campaign::FORM;

/// The forms the menus show: the main menu and its screens, the Game Tools menu and the campaign
/// editor, then the Civilization Builder and its dialogs (`civ`), the custom campaign chooser
/// and the predefined civilization chooser (`chooser`).
pub const SHOWN: [i32; 16] = [
    crate::hud::MAIN_MENU_FORM,
    crate::campaign_editor_screen::TOOLS_FORM,
    crate::campaign_editor_screen::FORM,
    SINGLE_PLAYER_FORM,
    SCENARIO_FORM,
    SAVED_FORM,
    SETUP_FORM,
    PLAY_CAMPAIGN_FORM,
    CAMPAIGN_FORM,
    SETTINGS_FORM,
    crate::civ_builder::BUILDER_FORM,
    crate::civ_builder::NAME_FORM,
    crate::civ_builder::SAVE_FORM,
    crate::civ_builder::LOAD_FORM,
    CUSTOM_FORM,
    crate::predefined_civ::FORM,
];

/// The forms the Civilization Builder shows over a game: the builder, its loading dialog and
/// the predefined civilizations.
const GAME_FORMS: [i32; 3] =
    [crate::civ_builder::BUILDER_FORM, crate::civ_builder::LOAD_FORM, crate::predefined_civ::FORM];

/// The forms of the Civilization Builder the scenario editor opens: the builder and its naming,
/// saving and loading dialogs.
const EDITOR_FORMS: [i32; 4] = [
    crate::civ_builder::BUILDER_FORM,
    crate::civ_builder::NAME_FORM,
    crate::civ_builder::SAVE_FORM,
    crate::civ_builder::LOAD_FORM,
];

/// What a press asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Stay in the menus.
    Stay,
    Quit,
    /// Start the scenario at this path.
    Start(std::path::PathBuf),
    /// Start a random map with these settings (`crate::setup`).
    StartRandom(crate::setup::Settings),
    /// Open the scenario editor on this scenario (`crate::new_map`, `--edit`).
    Edit(std::path::PathBuf),
}

/// The menu forms, and which shows.
pub struct Menus {
    forms: BTreeMap<i32, crate::hud::Hud>,
    pub showing: i32,
    /// The scenario files under `game/`, sorted, and the scenario screen's list of them: the
    /// line selected and the first shown.
    pub scenarios: Vec<std::path::PathBuf>,
    pub list: view::controls::ListBox,
    /// The left button held on the showing list's scroll bar.
    pub scrolling: view::scroll::Scrolling,
    /// The random-map setup screen's state, when the user's data has what it needs.
    pub lobby: Option<crate::lobby::Lobby>,
    /// The campaign the campaign screen shows, its list of scenarios, and the selected one's
    /// introduction.
    pub campaign: Option<crate::campaigns::Campaign>,
    pub campaign_list: view::controls::ListBox,
    pub introduction: String,
    /// The play campaign form's text: the campaign last pointed at ([`Menus::campaign_hover`]).
    pub pointed_campaign: Option<(u32, String)>,
    /// The list's lines as the player's progress makes them (`crate::campaign_progress`):
    /// each a scenario of the campaign by index and whether it is marked completed; and how
    /// many scenarios the progress counts completed.
    pub campaign_lines: Vec<(usize, bool)>,
    pub campaign_completed: u32,
    /// The campaign's background picture, drawn under the campaign screen's controls, and the
    /// difficulty its combo shows when no setup screen keeps one (`crate::campaign_screen`).
    pub campaign_picture: Option<crate::campaign_screen::Picture>,
    difficulty: u8,
    /// The options as kept, and the file the menus read and keep them in.
    pub preferences: crate::preferences::Preferences,
    /// The music volume the settings screen's slider has moved to, in force while it shows.
    pub live_music: Option<i32>,
    /// The settings screen's video tab: its rendering system and resolution lists.
    pub video: crate::video_tab::VideoTab,
    /// The network adapters the settings screen's combo lists, as the screen opened.
    adapters: Vec<String>,
    options: std::path::PathBuf,
    pub root: std::path::PathBuf,
    /// The player profile whose campaign progress the campaign screen lists
    /// (`crate::campaign_progress::PLAYER`; tests take one of their own).
    pub player: String,
    /// The single-player menu's Player Name box while that form shows (`name_box`).
    name: Option<view::controls::TextBox>,
    /// The menus' music, when the running game attaches it (tests leave it off).
    pub music: Option<crate::menu_music::MenuMusic>,
    /// The tool tip of the form showing (`crate::tool_tips`).
    tip: crate::tool_tips::Rest<(i32, usize)>,
    /// The logo and intro movies, playing before the main menu shows (`crate::movies`).
    pub intro: Option<crate::movies::Intro>,
    /// The sound volume slider moved since the left button went down on it, and the generator
    /// (`rand`'s own) that picks the test's sound.
    volume_moved: bool,
    volume_draws: u32,
    /// The last click on the scenario or saved game list (the line and when), for a double press,
    /// and the line it loaded, until the frame takes it ([`Menus::take_double_click`]).
    list_click: Option<(u32, u64)>,
    double_clicked: bool,
    /// The form the saved game screen was opened from, which its Cancel returns to.
    saved_from: i32,
    /// The message boxes over the form showing, the top one last (`crate::message_box`): each
    /// refusal the lobby or the menus show is a new box over those before
    /// (`ShowLobbyRefusalMessage_0065c6a9`), and OK closes the top one.
    pub messages: Vec<crate::message_box::MessageBox>,
    /// The WON LAN screen, when the person opened it (the main menu's Multiplayer, or `--lan`):
    /// it takes the whole window.
    pub lan: Option<crate::won::lan::LanSession>,
    /// The ports the LAN screen browses and hosts on: the original's, but a test's own.
    pub lan_ports: lan::Ports,
    /// The name the person had in the LAN game this run comes back from, which stands while the
    /// options hold none.
    pub played_as: Option<String>,
    /// The campaign editor's screen, once the game tools menu opened it.
    pub campaign_editor: Option<crate::campaign_editor_screen::Screen>,
    /// "Saving" is showing: the campaign saves on the next frame.
    saving: bool,
    /// The LAN game its room started and connected, until the app takes it to play.
    pub lan_started: Option<crate::won::game::Started>,
    /// The Game Tools menu's Civilization Builder, the predefined civilization chooser and the
    /// custom campaign chooser (`civ`, `chooser`).
    pub tools: civ::Tools,
}

impl Menus {
    /// The menus from the user's databases under `root`, the setup's random choices drawn from
    /// `seed`, with the options kept under `root`; `None` when the main menu is missing.
    pub fn load(root: &std::path::Path, seed: u32) -> Option<Menus> {
        let options = root.join(crate::preferences::PATH);
        let made = Menus::load_with(root, seed, &options);
        assert!(made.as_ref().is_none_or(|m| m.options == options), "the user's options");
        assert!(made.as_ref().is_none_or(|m| m.root == root), "the user's data");
        assert!(options.ends_with("options.txt"), "the options' file");
        made
    }

    /// As [`Menus::load`], with the options read from and kept in the file `options` (tests
    /// pass one of their own, never the user's).
    pub fn load_with(
        root: &std::path::Path,
        seed: u32,
        options: &std::path::Path,
    ) -> Option<Menus> {
        Menus::load_forms(root, (seed, options), &SHOWN)
    }

    /// The Civilization Builder's forms alone, for a game (`crate::civ_in_game`), the main menu's
    /// lobby and lists left out; `None` when one is missing.
    pub fn for_game(root: &std::path::Path) -> Option<Menus> {
        let options = root.join(crate::preferences::PATH);
        let made = Menus::load_forms(root, (0, &options), &GAME_FORMS)?;
        assert!(made.lobby.is_none(), "no lobby over a game");
        assert_eq!(made.showing, crate::civ_builder::BUILDER_FORM, "the builder first");
        (made.forms.len() == GAME_FORMS.len() && made.tools.catalog.is_some()).then_some(made)
    }

    /// The Civilization Builder's forms for the scenario editor (`crate::editor`), with its
    /// dialogs; `None` when one is missing.
    pub fn for_editor(root: &std::path::Path) -> Option<Menus> {
        let options = root.join(crate::preferences::PATH);
        let made = Menus::load_forms(root, (0, &options), &EDITOR_FORMS)?;
        assert!(made.lobby.is_none(), "no lobby over the editor");
        assert_eq!(made.showing, crate::civ_builder::BUILDER_FORM, "the builder first");
        (made.forms.len() == EDITOR_FORMS.len() && made.tools.catalog.is_some()).then_some(made)
    }

    /// The menus with `shown` forms, the first showing.
    fn load_forms(
        root: &std::path::Path,
        (seed, options): (u32, &std::path::Path),
        shown: &[i32],
    ) -> Option<Menus> {
        assert!(options.as_os_str().len() < 4096, "a path");
        assert!(!shown.is_empty(), "a form to show");
        let mut forms = BTreeMap::new();
        for form in shown.iter().copied() {
            if let Ok(hud) = crate::hud::Hud::load(root, form) {
                forms.insert(form, hud);
            }
        }
        let scenarios =
            crate::load_screens::files(&root.join("game"), crate::load_screens::SCENARIOS);
        let count = u32::try_from(scenarios.len()).unwrap_or(u32::MAX).min((1 << 20) - 1);
        let page = forms.get(&SCENARIO_FORM).map_or(1, |f| f.list_page(crate::display::frame()));
        let list = view::controls::ListBox::new(count, page);
        let showing = shown[0];
        let lobby = (showing == crate::hud::MAIN_MENU_FORM)
            .then(|| crate::lobby::Lobby::load(root, seed))
            .flatten();
        let made = Menus {
            forms,
            showing,
            scenarios,
            list,
            scrolling: view::scroll::Scrolling::default(),
            lobby,
            campaign: None,
            campaign_list: view::controls::ListBox::new(0, 1),
            introduction: String::new(),
            pointed_campaign: None,
            campaign_lines: Vec::new(),
            campaign_completed: 0,
            campaign_picture: None,
            difficulty: crate::preferences::Preferences::load_from(options).difficulty(),
            preferences: crate::preferences::Preferences::load_from(options),
            live_music: None,
            video: crate::video_tab::VideoTab::default(),
            adapters: Vec::new(),
            options: options.to_path_buf(),
            root: root.to_path_buf(),
            player: crate::campaign_progress::PLAYER.to_string(),
            name: None,
            music: None,
            tip: crate::tool_tips::Rest::default(),
            intro: None,
            volume_moved: false,
            volume_draws: seed,
            list_click: None,
            double_clicked: false,
            saved_from: SINGLE_PLAYER_FORM,
            messages: Vec::new(),
            lan: None,
            lan_ports: lan::Ports::ORIGINAL,
            played_as: None,
            campaign_editor: None,
            saving: false,
            lan_started: None,
            tools: civ::Tools {
                catalog: crate::civ_builder::Catalog::load(root),
                ..civ::Tools::default()
            },
        };
        if !made.forms.contains_key(&made.showing) {
            return None;
        }
        // The campaign screen's custom-campaign controls (group 1) stay hidden: the port
        // offers the shipped campaigns only.
        if let Some(form) = made.forms.get(&CAMPAIGN_FORM) {
            form.show_tab(Some(0));
        }
        assert!(made.forms.len() <= SHOWN.len(), "the menus loaded");
        assert_eq!(made.showing, shown[0], "starting on the first");
        assert!(
            made.forms
                .iter()
                .filter(|(id, _)| !civ::FORMS.contains(id))
                .all(|(_, f)| f.has_backgrounds()),
            "menus with art"
        );
        assert!(made.options == options, "the options' file kept");
        Some(made)
    }

    /// A frame of the menus' music: the form showing decides it (`UIForm::Activate`), at the
    /// music volume and option kept, and the music's speaker is fed.
    pub fn play_music(&mut self) {
        let Some(music) = self.music.as_mut() else { return };
        let live = self.live_music.filter(|_| self.showing == SETTINGS_FORM);
        let volume = u32::try_from(live.unwrap_or(self.preferences.music).clamp(0, 100));
        let volume = volume.unwrap_or(100);
        // The lobby's own option silences it there; closing the lobby puts it back (0067e74d).
        let heard = self.lan.as_ref().is_none_or(crate::won::lan::LanSession::lobby_music_on);
        let volume = if heard { volume } else { 0 };
        let asked = (volume * sound::FULL / 100, self.preferences.music_on);
        music.frame(self.showing, asked);
        assert!(asked.0 <= sound::FULL, "a volume within full");
        assert!(asked.1 || music.playing().is_none(), "music off is silent");
    }

    /// Plays the sounds of the presses the forms took since the last frame, as each button went
    /// down (`UIButton::ButtonDown`), and the lobby's button clicks, through the menus' speaker;
    /// returns how many it played.
    pub fn play_presses(&mut self) -> usize {
        let mut names = self.take_sounds();
        if let Some(lan) = self.lan.as_mut() {
            names.extend(lan.take_sounds());
        }
        let Some(music) = self.music.as_mut() else { return 0 };
        let played = names.iter().filter(|name| music.play(name)).count();
        assert!(played <= names.len(), "a sound at most for each press");
        played
    }

    /// The form showing.
    pub fn current(&self) -> &crate::hud::Hud {
        let form = self.forms.get(&self.showing).expect("only loaded forms show");
        assert!(self.forms.contains_key(&self.showing), "a loaded form");
        assert!(form.has_backgrounds(), "with art");
        assert!(SHOWN.contains(&self.showing), "one of the menus");
        form
    }

    /// Acts on a button of the form showing: Single Player opens its menu, Play Scenario the
    /// scenario screen, Play Random Map the setup screen (with what it needs), Play Campaign
    /// the campaign form, a campaign's button the campaign screen, Game Settings the settings
    /// screen; Main Menu, Back and the Cancel buttons go back; Load and Start Game start the
    /// selected scenario, and Exit Game quits.
    pub fn press(&mut self, control: u32) -> Outcome {
        if let Some(outcome) = self.start(control) {
            return outcome;
        }
        if self.showing == crate::campaign_editor_screen::FORM {
            self.campaign_editor_pressed(control);
            return if std::mem::take(&mut self.tools.edit_requested) {
                self.open_scenario_editor()
            } else {
                Outcome::Stay
            };
        }
        let next = match control {
            MULTIPLAYER => self.open_multiplayer(),
            SINGLE_PLAYER | CANCEL_SCENARIO | crate::lobby::CANCEL | BACK_TO_SINGLE_PLAYER => {
                SINGLE_PLAYER_FORM
            }
            SAVED_CANCEL => self.saved_from,
            LEARNING_CAMPAIGN => {
                self.tools.campaign_from = Some(SINGLE_PLAYER_FORM);
                let opened = self.open_campaign(LEARNING_CAMPAIGN_NAME, true);
                if opened != CAMPAIGN_FORM {
                    self.tools.campaign_from = None;
                }
                opened
            }
            SAVED_DELETE | SAVED_DELETE_CONFIRMED => self.delete_saved_game(control),
            BACK_TO_MAIN | crate::campaign_editor_screen::TOOLS_RETURN => {
                crate::hud::MAIN_MENU_FORM
            }
            crate::campaign_editor_screen::GAME_TOOLS => crate::campaign_editor_screen::TOOLS_FORM,
            crate::campaign_editor_screen::TOOLS_CAMPAIGN_EDITOR => self.open_campaign_editor(),
            PLAY_SCENARIO => self.list_files(SCENARIO_FORM),
            LOAD_SAVED_GAME | PLAY_SAVED_GAME => {
                self.saved_from = if control == PLAY_SAVED_GAME {
                    PLAY_CAMPAIGN_FORM
                } else {
                    SINGLE_PLAYER_FORM
                };
                self.list_files(SAVED_FORM)
            }
            PLAY_CAMPAIGN => PLAY_CAMPAIGN_FORM,
            CAMPAIGN_BACK => self.tools.campaign_from.take().unwrap_or(PLAY_CAMPAIGN_FORM),
            crate::lobby::PLAY_RANDOM_MAP if self.lobby.is_some() => self.open_random_map(),
            crate::hud::EXIT_GAME => return Outcome::Quit,
            GAME_SETTINGS => self.open_settings(),
            crate::preferences::OK | crate::preferences::CANCEL => self.close_settings(control),
            // `EEUIEGSERestoreDefault` 005c6ecb asks first (string 0x2156, `FUN_0065c6e5`); its
            // Yes calls `ApplyDefaultGameSettingsToForm_005c7bca`, which fills the form from the
            // defaults object at `DAT_009133e8`.
            crate::preferences::RESTORE_DEFAULTS => {
                let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
                let yes = crate::message_box::Then::Control(RESTORE_CONFIRMED);
                let asked = crate::message_box::MessageBox::question(
                    strings,
                    crate::settings_screen::RESTORE_QUESTION,
                    yes,
                );
                self.messages.push(asked);
                self.showing
            }
            RESTORE_CONFIRMED => self.restore_defaults(),
            _ => match self.tools_pressed(control).or_else(|| self.chooser_pressed(control)) {
                Some(next) => next,
                None => self.campaign_pressed(control),
            },
        };
        if self.forms.contains_key(&next) {
            self.showing = next;
            self.scrolling = view::scroll::Scrolling::default();
        }
        assert!(self.forms.contains_key(&self.showing), "a loaded form shows");
        assert!(control != BACK_TO_MAIN || self.showing == crate::hud::MAIN_MENU_FORM);
        assert!(control != crate::lobby::CANCEL || self.showing == SINGLE_PLAYER_FORM, "back");
        assert!(self.showing != SETUP_FORM || self.lobby.is_some(), "a setup screen with a setup");
        assert!(self.showing != CAMPAIGN_FORM || self.campaign.is_some(), "a campaign to show");
        Outcome::Stay
    }

    /// Fills the settings form from the defaults, once the question is answered Yes: the video
    /// tab's lists and combo and the adapter combo too (`FUN_005c7e4a`, `FUN_005c8026` over the
    /// defaults object). Returns the form showing.
    fn restore_defaults(&mut self) -> i32 {
        let defaults = crate::preferences::Preferences::original();
        self.show_preferences(defaults);
        self.video.restore(&defaults, crate::display::frame());
        self.preferences.monitor = defaults.monitor;
        let adapter = defaults.extra.number(crate::network_adapters::OPTION);
        self.preferences.extra.set_number(crate::network_adapters::OPTION, adapter);
        assert_eq!(self.preferences.monitor, defaults.monitor, "the default monitor");
        assert!(self.forms.contains_key(&self.showing), "a loaded form shows");
        self.showing
    }

    /// The screen `form` (the scenario screen or the saved game screen) opened as its open event
    /// and load-screen event fill it (`crate::load_screens`): its folder's files, the remembered
    /// name selected and shown when listed.
    fn list_files(&mut self, form: i32) -> i32 {
        assert!(form == SCENARIO_FORM || form == SAVED_FORM, "a list screen");
        let screen = Self::screen_of(form);
        self.scenarios = crate::load_screens::files(&self.root.join("game"), screen);
        let count = u32::try_from(self.scenarios.len()).unwrap_or(u32::MAX).min((1 << 20) - 1);
        let page = self.forms.get(&form).map_or(1, |f| f.list_page(crate::display::frame()));
        self.list = view::controls::ListBox::new(count, page);
        self.list_click = None;
        let options = std::fs::read_to_string(&self.options).unwrap_or_default();
        let remembered = crate::load_screens::remembered(&options, screen);
        let names = self.scenario_names();
        crate::load_screens::select_remembered(&mut self.list, &names, remembered.as_deref());
        assert!(self.list.selected().is_none() || remembered.is_some(), "only the remembered");
        assert_eq!(self.list.count(), count, "a line a file");
        form
    }

    /// The file screen form `form` shows.
    fn screen_of(form: i32) -> crate::load_screens::Folder {
        assert!(form == SCENARIO_FORM || form == SAVED_FORM, "a list screen");
        if form == SAVED_FORM {
            crate::load_screens::SAVED_GAMES
        } else {
            crate::load_screens::SCENARIOS
        }
    }

    /// Load on the scenario or saved game screen (`EEUIESCLELoadFile` 005d7d4a,
    /// `EEUIESPLELoadFile` 005d862d, `crate::load_screens`): the selected file read and checked; a
    /// damaged one refused in a message box, and a good one's name kept for the screen's next
    /// opening before the game starts.
    fn load_file(&mut self, control: u32) -> Outcome {
        assert!(control == LOAD_SCENARIO || control == SAVED_LOAD, "a Load");
        let form = if control == SAVED_LOAD { SAVED_FORM } else { SCENARIO_FORM };
        let chosen = self.list.selected().and_then(|s| self.scenarios.get(s as usize)).cloned();
        let Some(path) = chosen else { return Outcome::Stay };
        let bytes = std::fs::read(&path).ok();
        let load = if form == SAVED_FORM {
            crate::load_screens::load_saved_game(&path, bytes.as_deref())
        } else {
            crate::load_screens::load_scenario(bytes.as_deref())
        };
        match load {
            crate::load_screens::Load::Nothing => Outcome::Stay,
            crate::load_screens::Load::Refuse(id) => {
                self.refuse(form, id);
                Outcome::Stay
            }
            crate::load_screens::Load::Start => {
                let screen = Self::screen_of(form);
                let options = std::fs::read_to_string(&self.options).unwrap_or_default();
                let name = crate::load_screens::name(&path);
                let kept = crate::load_screens::remembering(&options, screen, &name);
                if let Err(error) = std::fs::write(&self.options, kept) {
                    eprintln!("options: {error}");
                }
                Outcome::Start(path)
            }
        }
    }

    /// Delete on the saved game screen (event 44, `FUN_005d5f39`, the handler the in-game
    /// screens' Delete shares): with a game selected it asks string 0x271d, and the question's
    /// Yes (`FUN_005d5f2c`) has the file list box delete the selected file (`UIFileListBox::
    /// DeleteSelectedFile`) and list the rest **[likely: the import is read through its name]**.
    /// With nothing selected the original's handler still asks; the port asks only with a
    /// selection, so Yes never has nothing to remove.
    fn delete_saved_game(&mut self, control: u32) -> i32 {
        assert!(control == SAVED_DELETE || control == SAVED_DELETE_CONFIRMED, "delete's");
        let chosen = self.list.selected().and_then(|s| self.scenarios.get(s as usize)).cloned();
        let Some(file) = chosen else { return self.showing };
        if control == SAVED_DELETE {
            let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
            let yes = crate::message_box::Then::Control(SAVED_DELETE_CONFIRMED);
            let question =
                crate::message_box::MessageBox::question(strings, SAVED_DELETE_QUESTION, yes);
            self.messages.push(question);
            return self.showing;
        }
        if let Err(error) = std::fs::remove_file(&file) {
            eprintln!("saved game: {error}");
        }
        let shown = self.list_files(SAVED_FORM);
        assert!(!self.scenarios.contains(&file) || file.exists(), "a deleted game is not listed");
        shown
    }

    /// Shows the refusal string `id` in a new message box over the others, its words read
    /// through form `form`'s language DLL.
    fn refuse(&mut self, form: i32, id: u32) {
        let count = self.messages.len();
        let strings = self.forms.get(&form).and_then(crate::hud::Hud::strings);
        self.messages.push(crate::message_box::MessageBox::refusal(strings, id));
        assert_eq!(self.messages.len(), count + 1, "a box more");
        assert!(id < 1 << 16, "a string id");
    }

    /// A frame's clicks while a message box shows over the menus: a release on its OK closes
    /// the top box, and nothing else takes a click, as the box is modal. Returns whether a box
    /// shows.
    pub fn answer_message(&mut self, events: &[platform::Event], size: (u32, u32)) -> bool {
        let Some(top) = self.messages.last() else { return false };
        let layout = top.layout(size, 0);
        let answered = events.iter().find_map(|e| match *e {
            platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let point = (x as f32, y as f32);
                top.button_at(&layout, point)
            }
            _ => None,
        });
        let then = answered.map(|b| top.answers[b as usize]);
        let released = answered.is_some();
        let count = self.messages.len();
        if released {
            self.messages.pop();
        }
        // A question's answer that acts sends its control back to the form (the campaign
        // editor's Yes and No, `EEUIECE*`'s callbacks; the Civilization Builder's overwrite and
        // delete questions); a notice that closes the custom campaign form behind it does so
        // (`FUN_0065c6a9`'s callback, 005c335a).
        if let Some(crate::message_box::Then::Control(control)) = then {
            let _ = self.press(control);
        }
        if released && std::mem::take(&mut self.tools.close_after_notice) {
            self.showing = PLAY_CAMPAIGN_FORM;
        }
        assert!(self.messages.len() + usize::from(released) >= count, "one box closes at most");
        assert!(count > 0, "a box showed");
        true
    }

    /// A frame of the form showing over a game, which is drawn under it: a message box's
    /// answer, the form with what is under it, its clicks, and the box over everything.
    pub fn frame_over_game(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        let modal = self.answer_message(events, size);
        let events = if modal { &[] } else { events };
        self.draw_below(size, pixels);
        let form = self.current();
        form.track_press(events, size);
        form.draw_over(size.0, size.1, (false, None), pixels);
        form.draw_captions_with(size, pixels, &[]);
        self.tools_frame(events, (mouse, now), size, pixels);
        if let Some(control) = self.current().clicked(events, size) {
            let outcome = self.press(control);
            assert_eq!(outcome, Outcome::Stay, "the builder starts no game");
        }
        self.draw_message(size, pixels);
        self.draw_tip((mouse, now), size, pixels);
        assert!(self.forms.contains_key(&self.showing), "one of the builder's forms");
    }

    /// Draws the tool tip of the control the mouse rests on in the form showing, none under a
    /// message box. `now` is the menus' clock in milliseconds. Returns the pixels written.
    pub fn draw_tip(
        &mut self,
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let Some(form) = self.forms.get(&self.showing) else { return 0 };
        let shown = ((self.showing, form), !self.messages.is_empty());
        let written =
            crate::tool_tips::show(&mut self.tip, shown, None, (mouse, now), size, pixels);
        assert!(self.messages.is_empty() || written == 0, "none under a box");
        assert!(written <= 2 * size.0 * size.1, "a small box");
        written
    }

    /// The presses' and the builder's sounds since they were last taken.
    pub fn take_sounds(&mut self) -> Vec<String> {
        let mut names: Vec<String> =
            self.forms.values().flat_map(crate::hud::Hud::take_press_sounds).collect();
        if let Some(session) = self.tools.session.as_mut() {
            names.append(&mut session.sounds);
        }
        assert!(names.iter().all(|n| !n.is_empty()), "a sound has a name");
        assert!(self.tools.session.as_ref().is_none_or(|s| s.sounds.is_empty()), "taken");
        names
    }

    /// Draws the top message box over the form showing, if any; returns the pixels written.
    pub fn draw_message(&self, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        let Some(top) = self.messages.last() else { return 0 };
        let form = self.forms.get(&self.showing);
        let drawn = form.map_or(0, |f| f.draw_message_box(top, size, pixels));
        assert!(drawn <= size.0 * size.1 * 4, "a box's pixels");
        assert!(!self.messages.is_empty(), "a box to draw");
        drawn
    }

    /// Load on the scenario screen and Start Game on the campaign screen: the selected
    /// scenario's path, or `Stay` with none selected; `None` for any other control.
    fn start(&mut self, control: u32) -> Option<Outcome> {
        let outcome = match control {
            crate::campaign_editor_screen::TOOLS_SCENARIO_EDITOR
                if self.showing == crate::campaign_editor_screen::TOOLS_FORM =>
            {
                self.open_scenario_editor()
            }
            LOAD_SCENARIO | SAVED_LOAD => self.load_file(control),
            START_CAMPAIGN_SCENARIO => {
                let line = self.campaign_list.selected().map(|s| s as usize);
                let index = line.and_then(|l| self.campaign_lines.get(l)).map(|(index, _)| *index);
                let written =
                    self.campaign.as_ref().zip(index).map(|(c, i)| c.write_out(&self.root, i));
                match written {
                    Some(Ok(path)) => Outcome::Start(path),
                    Some(Err(error)) => {
                        eprintln!("campaign: {error}");
                        let named = self.campaign.as_ref().zip(index);
                        let line = named.and_then(|(c, i)| c.scenarios.get(i));
                        let line = line.map(|name| crate::campaigns::line_of(name));
                        let strings =
                            self.forms.get(&CAMPAIGN_FORM).and_then(crate::hud::Hud::strings);
                        let text =
                            crate::campaigns::unopened_scenario(strings, &line.unwrap_or_default());
                        self.messages
                            .push(crate::message_box::MessageBox::message(strings, text, true));
                        Outcome::Stay
                    }
                    None => Outcome::Stay,
                }
            }
            _ => return None,
        };
        assert!(
            matches!(outcome, Outcome::Stay | Outcome::Start(_) | Outcome::Edit(_)),
            "a start, the editor or nothing"
        );
        assert!(
            control == LOAD_SCENARIO
                || control == SAVED_LOAD
                || control == START_CAMPAIGN_SCENARIO
                || control == crate::campaign_editor_screen::TOOLS_SCENARIO_EDITOR
        );
        Some(outcome)
    }

    /// A campaign's button on the play campaign form: loads that campaign and opens the
    /// campaign screen on its scenarios as the player's progress lists them, the last line
    /// selected (`EEUIECSSEFormOpen` 005c100c, `FillCampaignScenarioSelectForm_005c11b7`). Any
    /// other control keeps the form showing.
    fn campaign_pressed(&mut self, control: u32) -> i32 {
        let Some((_, name)) = crate::campaigns::BUTTONS.iter().find(|(c, _)| *c == control) else {
            return self.showing;
        };
        self.tools.campaign_from = None;
        self.open_campaign(name, false)
    }

    /// Opens campaign `name` on the campaign screen (a shipped campaign's button, the custom
    /// campaign chooser's OK, which the screen's Back returns to, or the learning campaign's),
    /// with the list-all flag `all` (`StartCampaign`'s last argument) listing every scenario.
    fn open_campaign(&mut self, name: &str, all: bool) -> i32 {
        let campaign = match crate::campaigns::Campaign::load(&self.root, name) {
            Ok(campaign) => campaign,
            Err(error) => {
                eprintln!("campaign: {error}");
                self.refuse_campaign(name, crate::campaigns::unopened(&self.root, name));
                return self.showing;
            }
        };
        let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
        if crate::campaigns::altered(strings, name, campaign.checksum()) {
            self.refuse_campaign(name, UNOPENED);
            return self.showing;
        }
        // The four shipped campaigns start with the flag clear (`StartCampaign` 005d1aab's
        // last argument); only the learning campaign lists every scenario.
        let checksum = campaign.checksum();
        let progress = crate::campaign_progress::Progress::load(
            &self.root,
            &self.player,
            &campaign.name,
            checksum,
        );
        let lines = campaign.lines();
        self.campaign_lines = crate::campaign_progress::listed(&lines, &progress.names(), all);
        self.campaign_completed = u32::try_from(progress.completed.len()).unwrap_or(u32::MAX);
        let count = u32::try_from(self.campaign_lines.len()).unwrap_or(0).min((1 << 20) - 1);
        let page =
            self.forms.get(&CAMPAIGN_FORM).map_or(1, |f| f.list_page(crate::display::frame()));
        self.campaign_list = view::controls::ListBox::new(count, page);
        self.campaign_picture = match campaign.background() {
            Ok(picture) => Some(picture),
            Err(error) => {
                eprintln!("campaign background: {error}");
                None
            }
        };
        // The filler selects the last line listed without the selection's event
        // (`SelectNextScenario` 005c1a82: `+0x90` with its notify argument 0), so the text area
        // keeps the campaign's description until a line is clicked, as the user's capture of
        // the original shows (`game/compare/ui-screens/original-campaign-greeks.png`).
        if let Some(line) = crate::campaign_progress::next_line(&self.campaign_lines, all) {
            self.campaign_list.select(u32::try_from(line).expect("a list's line"));
        }
        let total = u32::try_from(lines.len()).unwrap_or(0).min((1 << 20) - 1);
        let shown = crate::campaign_screen::progress(self.campaign_completed, total);
        if let Some(form) = self.forms.get(&CAMPAIGN_FORM) {
            let hidden = shown == crate::campaign_screen::Progress::Hidden;
            let label = [crate::campaign_screen::PROGRESS_LABEL];
            form.hide_captions(if hidden { &label } else { &[] });
        }
        self.introduction = campaign.description.clone();
        self.campaign = Some(campaign);
        assert!(self.campaign.is_some(), "a campaign loaded");
        assert!(self.campaign_list.count() == count, "a line per scenario");
        assert!(
            count == 0 || all || self.campaign_list.selected() == Some(count - 1),
            "the last selected, or with every scenario listed the next to play"
        );
        CAMPAIGN_FORM
    }

    /// Says that campaign `name` does not open: string `id`, then the file's path in quotes on a
    /// line of its own (`FillCampaignScenarioSelectForm_005c11b7`).
    fn refuse_campaign(&mut self, name: &str, id: u32) {
        let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
        let words = crate::message_box::string(strings, id);
        let text = format!("{words}\n\"Campaigns\\{name}.ssa\"");
        assert!(text.contains(name), "the file is named");
        self.messages.push(crate::message_box::MessageBox::message(strings, text, true));
        assert!(!self.messages.is_empty(), "said");
    }

    /// Opens the menus on `menu`, the screen a game went back to (`crate::game_flow`), by the
    /// presses that lead there from the main menu; the campaign screen as the summary's Exit
    /// opens it (`EEUIEPGSEExit::ProcessEvent` 005d3143): the campaign's list-all flag from its
    /// name (`game_flow::lists_all`) and its opening event, which lists the scenarios from the
    /// player's progress and selects the next to play. Its Back then returns where the
    /// campaign's own button opened it from. A screen that does not open leaves the menus
    /// where the presses reached (a campaign that does not open shows its refusal there).
    pub fn open_at(&mut self, menu: &crate::game_flow::Menu) {
        use crate::game_flow::Menu;
        assert_eq!(self.showing, crate::hud::MAIN_MENU_FORM, "from the main menu");
        if *menu == Menu::Main {
            return;
        }
        if *menu == Menu::Lan {
            self.showing = self.open_multiplayer();
            return;
        }
        self.press(SINGLE_PLAYER);
        let last = match menu {
            Menu::Main | Menu::Lan => return,
            Menu::Scenarios => PLAY_SCENARIO,
            Menu::SavedGames => LOAD_SAVED_GAME,
            Menu::Setup => crate::lobby::PLAY_RANDOM_MAP,
            Menu::PlayCampaign | Menu::Campaign(_) => PLAY_CAMPAIGN,
        };
        let learning = matches!(menu, Menu::Campaign(n) if n == LEARNING_CAMPAIGN_NAME);
        // The learning campaign's button is on the single-player menu itself.
        if !learning {
            self.press(last);
        }
        if let Menu::Campaign(name) = menu {
            let all = crate::game_flow::lists_all(name);
            let from = if learning { SINGLE_PLAYER_FORM } else { self.showing };
            let opened = self.open_campaign(name, all);
            self.tools.campaign_from = (opened == CAMPAIGN_FORM).then_some(from);
            if self.forms.contains_key(&opened) {
                self.showing = opened;
            }
        }
        assert!(self.forms.contains_key(&self.showing), "a loaded form shows");
        assert!(self.showing != CAMPAIGN_FORM || self.campaign.is_some(), "a campaign to show");
    }

    /// Why a game's file did not load, over the screen the menus opened on
    /// (`SetUpGameFromFile_004ceb70`).
    pub fn show_refusal(&mut self, id: u32) {
        assert!(crate::load_screens::REFUSALS.contains(&id), "a load's refusal");
        self.refuse(self.showing, id);
        assert!(!self.messages.is_empty(), "a box shows");
    }

    /// Selects the campaign screen's scenario `line` and shows its introduction.
    pub fn select_campaign_scenario(&mut self, line: u32) {
        if !self.campaign_list.select(line) && self.campaign_list.selected() != Some(line) {
            return;
        }
        let index = self.campaign_lines.get(line as usize).map(|(index, _)| *index);
        let introduction =
            self.campaign.as_ref().zip(index).map(|(c, index)| c.introduction(index));
        self.introduction = match introduction {
            Some(Ok(text)) => text,
            Some(Err(error)) => {
                eprintln!("campaign: {error}");
                String::new()
            }
            None => String::new(),
        };
        assert_eq!(self.campaign_list.selected(), Some(line), "selected");
        assert!(line < self.campaign_list.count(), "one of the campaign's scenarios");
        assert!(self.campaign.is_some() || self.introduction.is_empty(), "a campaign's text");
    }

    /// Opens the settings screen on the options kept, its first tab (video, the one whose
    /// record starts checked) showing.
    fn open_settings(&mut self) -> i32 {
        self.preferences = crate::preferences::Preferences::load_from(&self.options);
        self.adapters = platform::network_adapters();
        self.show_preferences(self.preferences);
        if let Some(form) = self.forms.get(&SETTINGS_FORM) {
            form.widgets.set_checked(crate::preferences::VIDEO_TAB, true);
            form.show_tab(Some(1));
            let size = crate::display::frame();
            let pages = (
                form.list_page_of(Some(crate::video_tab::RENDERER_LIST), size),
                form.list_page_of(Some(crate::video_tab::RESOLUTION_LIST), size),
            );
            let modes = crate::display::screen_modes(self.preferences.monitor);
            self.video = crate::video_tab::VideoTab::open(&self.preferences, &modes, size, pages);
        }
        assert!(self.preferences == crate::preferences::Preferences::load_from(&self.options));
        let video = self
            .forms
            .get(&SETTINGS_FORM)
            .and_then(|f| f.widgets.checked(crate::preferences::VIDEO_TAB));
        assert!(video != Some(false), "the video tab chosen");
        SETTINGS_FORM
    }

    /// Shows `preferences` in the settings screen's controls.
    fn show_preferences(&self, preferences: crate::preferences::Preferences) {
        if let Some(form) = self.forms.get(&SETTINGS_FORM) {
            preferences.show(form);
            let read = crate::preferences::Preferences::read(form, &preferences);
            assert_eq!(read, preferences, "shown");
        }
        assert!(self.forms.contains_key(&self.showing), "a loaded form shows");
    }

    /// OK keeps the options the screen holds (`EEUIEGSEOutOfGameOk` 005c6919 runs
    /// `FUN_005c76a2`, which saves them, and pops the form); Cancel drops them. Either returns
    /// to the main menu.
    fn close_settings(&mut self, control: u32) -> i32 {
        if self.showing != SETTINGS_FORM {
            return self.showing;
        }
        if let (crate::preferences::OK, Some(form)) = (control, self.forms.get(&SETTINGS_FORM)) {
            let read = crate::preferences::Preferences::read(form, &self.preferences);
            let vsync = form.widgets.checked(crate::video_tab::VSYNC_CHECK);
            let (read, chosen) = self.video.read(&read, vsync);
            if let Some(size) = chosen {
                crate::display::choose(size);
            }
            // The card combo's choice: `Screen ID`, and the window goes to that screen.
            let mut read = read;
            let screen = self.preferences.monitor;
            read.monitor = screen;
            read.extra.set_number(crate::video_card::OPTION, screen);
            crate::display::choose_screen(screen);
            self.preferences = read;
            if let Err(error) = self.preferences.save_to(&self.options) {
                eprintln!("options: {error}");
            }
        }
        // OK keeps the music's volume as moved; Cancel puts back the one saved before
        // (`EEUIEGSECancel` 005c64d1 sets the conductor's volume from `DAT_009193b4`).
        self.live_music = None;
        assert!(matches!(control, crate::preferences::OK | crate::preferences::CANCEL));
        assert!(
            control != crate::preferences::OK
                || self.forms.get(&SETTINGS_FORM).is_none_or(|f| {
                    crate::preferences::Preferences::read(f, &self.preferences) == self.preferences
                }),
            "OK keeps what shows"
        );
        crate::hud::MAIN_MENU_FORM
    }

    /// The settings screen's controls a frame's `events` changed: a tab shows its group, and
    /// the sliders follow the mouse. Returns the sliders changed.
    pub fn settings_frame(&mut self, events: &[platform::Event], size: (u32, u32)) -> u32 {
        let Some(form) = self.forms.get(&SETTINGS_FORM).filter(|_| self.showing == SETTINGS_FORM)
        else {
            return 0;
        };
        let changes = form.widget_clicks(events, size);
        let graphics = &self.preferences.graphics;
        let slid = crate::settings_screen::controls(form, &changes, events, (size, graphics));
        // The music slider sets the music's volume as it moves (`EEUIEGSEMusicVolumeSlider`).
        if let (_, Some(music)) = crate::settings_screen::live_volumes(&slid) {
            self.live_music = Some(music);
        }
        // The sound volume slider tests itself when let go: one of four sounds at random
        // (`EEUIEGSETestSoundVolume::ProcessEvent` 005c6f4b, `rand() % 4`).
        self.volume_moved |= slid.iter().any(|(p, _)| *p == crate::preferences::SOUND_SLIDER);
        let let_go = events
            .iter()
            .any(|e| matches!(e, platform::Event::MouseUp { button: platform::Button::Left, .. }));
        if let_go && std::mem::take(&mut self.volume_moved) {
            self.volume_draws = self.volume_draws.wrapping_mul(214_013).wrapping_add(2_531_011);
            let record = crate::interface_sounds::volume_test((self.volume_draws >> 16) & 0x7fff);
            if let Some(music) = self.music.as_mut() {
                music.play_record(record);
            }
        }
        assert!(changes.len() + slid.len() <= 2 * events.len(), "a change per event at most");
        assert_eq!(self.showing, SETTINGS_FORM, "the settings stay");
        u32::try_from(slid.len()).expect("a frame's events")
    }

    /// With the settings screen's video tab showing, its two lists take a frame's clicks and
    /// Up and Down (the resolution list's) and draw over the form in `pixels`. Returns the
    /// lines drawn.
    pub fn video_tab_frame(
        &mut self,
        events: &[platform::Event],
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let Some(form) = self.forms.get(&SETTINGS_FORM).filter(|_| self.showing == SETTINGS_FORM)
        else {
            return 0;
        };
        // The interface tab's network adapter combo (`FUN_005c8026`).
        let lines = crate::network_adapters::lines(form.strings(), &self.adapters);
        let extra = &mut self.preferences.extra;
        crate::network_adapters::click(form, extra, &lines, (events, size));
        crate::network_adapters::draw(form, extra, &lines, size, pixels);
        // The video tab's video card combo (`FUN_005c8216`): the machine's screens.
        let screens = crate::video_card::lines(&crate::display::screen_sizes());
        let before = self.preferences.monitor;
        let monitor = &mut self.preferences.monitor;
        crate::video_card::click(form, monitor, &screens, (events, size));
        crate::video_card::draw(form, *monitor, &screens, size, pixels);
        if self.preferences.monitor != before {
            let modes = crate::display::screen_modes(self.preferences.monitor);
            self.video.refill(&self.preferences, &modes, crate::display::frame());
        }
        use crate::video_tab::{RENDERER_LIST, RESOLUTION_LIST, VideoTab};
        let video = &mut self.video;
        if let Some(line) = form.list_line_of(Some(RENDERER_LIST), events, &video.renderers, size) {
            video.renderers.select(line);
        }
        if let Some(line) =
            form.list_line_of(Some(RESOLUTION_LIST), events, &video.resolutions, size)
        {
            video.resolutions.select(line);
        }
        if form.list_page_of(Some(RESOLUTION_LIST), size) > 0 && form.tab_shown() == Some(1) {
            list_keys(&mut video.resolutions, events);
        }
        let renderers = VideoTab::renderer_lines();
        let lines = video.resolution_lines();
        // A tab not yet opened through the main menu's button has empty lists.
        if video.renderers.count() as usize != renderers.len() {
            return 0;
        }
        let mut drawn =
            form.draw_list_of(Some(RENDERER_LIST), (&renderers, &video.renderers), size, pixels);
        drawn +=
            form.draw_list_of(Some(RESOLUTION_LIST), (&lines, &video.resolutions), size, pixels);
        assert!(drawn <= video.renderers.page() + video.resolutions.page(), "a page each");
        assert_eq!(self.showing, SETTINGS_FORM, "the settings stay");
        drawn
    }

    /// Dresses the setup screen's form for its lobby before it is drawn (`Lobby::dress`).
    pub fn dress_setup(&self) {
        if self.showing != SETUP_FORM {
            return;
        }
        assert!(self.lobby.is_some(), "a setup screen with a setup");
        if let (Some(lobby), Some(form)) = (self.lobby.as_ref(), self.forms.get(&SETUP_FORM)) {
            lobby.dress(form);
        }
    }

    /// With the setup screen showing, draws its slots and options over the form already drawn
    /// in `pixels` and acts on the clicks in `events`; the settings when Start begins a game.
    pub fn setup_frame(
        &mut self,
        events: &[platform::Event],
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> Option<crate::setup::Settings> {
        if self.showing != SETUP_FORM {
            return None;
        }
        let (Some(lobby), Some(form)) = (self.lobby.as_mut(), self.forms.get(&SETUP_FORM)) else {
            return None;
        };
        // A drop-down's list takes the frame's clicks while it is open or as it opens.
        let dropped = lobby.drop_clicks(form, events, size);
        let started = if dropped { None } else { lobby.click(events, size) };
        for problem in std::mem::take(&mut lobby.refusals) {
            let dll = form.strings();
            self.messages.push(crate::message_box::MessageBox::refusal(dll, problem.string_id()));
        }
        lobby.draw(form, size, pixels);
        assert!(started.is_none() || !events.is_empty(), "only a click starts");
        assert_eq!(self.showing, SETUP_FORM, "the setup screen stays");
        assert!(started.as_ref().is_none_or(|s| s.slots.iter().any(|s| s.kind.plays())), "players");
        started
    }

    /// The main menu's Multiplayer button. The original's handler (`EEUIEMSEMultiPlayer::
    /// ProcessEvent` 005d1653) asks `FUN_0067f2a5(0)`, which is 1 for that argument whatever the
    /// state, and so always queues the WON lobby (`FUN_0067dcef`); form 30 is pushed only in the
    /// branch that test never takes (`notes/interface.md` 8.1). So the lobby's LAN screen opens,
    /// as this person (the options' Player Name, or while there is none the name they had in the
    /// LAN game just left), and its Logout comes back here. Without the
    /// lobby's scripts (`Data\WONLobby Resources`) there is no network play: the main menu stays,
    /// with a message box saying why **[port: the original has no form to fall back on]**.
    fn open_multiplayer(&mut self) -> i32 {
        let mut name = name_box::player_name(&self.options);
        if let Some(before) = self.played_as.as_ref().filter(|n| !n.is_empty()) {
            if name == crate::registry_options::UNKNOWN {
                name.clone_from(before);
            }
        }
        let size = crate::display::frame();
        match crate::won::lan::LanSession::open_on(&self.root, (&name, size), self.lan_ports) {
            Ok(screen) => {
                self.lan = Some(screen);
                assert!(self.lan.is_some(), "the lobby's screen is open");
                return self.showing;
            }
            Err(error) => {
                let strings = self.forms.get(&self.showing).and_then(crate::hud::Hud::strings);
                let text = format!("The LAN lobby could not open: {error}");
                self.messages.push(crate::message_box::MessageBox::message(strings, text, true));
            }
        }
        assert!(self.lan.is_none(), "no lobby's screen");
        assert!(!self.messages.is_empty(), "said why");
        self.showing
    }

    /// With the scenario screen or the campaign screen showing, its list takes a frame's input
    /// (the wheel, the scroll bar, a click on a line, Up and Down) and draws over the form in
    /// `pixels`; the campaign screen also shows the selected scenario's introduction.
    /// `(mouse, now)` are where the mouse is and the menus' clock in milliseconds.
    pub fn list_frame(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> u32 {
        let campaign = self.showing == CAMPAIGN_FORM;
        let files = self.showing == SCENARIO_FORM || self.showing == SAVED_FORM;
        if !(campaign || files) {
            return 0;
        }
        let form = self.forms.get(&self.showing).expect("a loaded form shows");
        let list = if campaign { &mut self.campaign_list } else { &mut self.list };
        list.set_page(form.list_page(size));
        let held = form.scroll_list((events, mouse, now), list, &mut self.scrolling, size);
        let line = if held { None } else { form.list_line_at(events, list, size) };
        let before = list.selected();
        if let Some(line) = line {
            list.select(line);
        }
        if let (Some(line), true) = (line, files) {
            // A second press on the same line within the double-press time is the Load button's
            // event (events 42 and 102, trigger 1004).
            let double = self.list_click.is_some_and(|(l, t)| {
                l == line
                    && now.saturating_sub(t) < u64::from(crate::presses::BUTTON_DOUBLE_MILLISECONDS)
            });
            self.list_click = if double { None } else { Some((line, now)) };
            self.double_clicked |= double;
        }
        let list = if campaign { &mut self.campaign_list } else { &mut self.list };
        list_keys(list, events);
        let (selected, count) = (list.selected(), list.count());
        if campaign
            && selected != before
            && let Some(line) = selected
        {
            self.select_campaign_scenario(line);
        }
        let names = if campaign { self.campaign_names() } else { self.scenario_names() };
        let form = self.forms.get(&self.showing).expect("a loaded form shows");
        let list = if campaign { &self.campaign_list } else { &self.list };
        let drawn = form.draw_list((&names, list), size, pixels);
        if campaign {
            form.draw_text_area(&self.introduction, size, pixels);
        }
        assert!(selected.is_none_or(|s| s < count), "a listed line");
        assert!(drawn <= list.page(), "a page of lines");
        assert!(!campaign || self.campaign.is_some() || names.is_empty(), "a campaign's lines");
        drawn
    }

    /// Whether a double press on the scenario or saved game list came, and the Load button it
    /// stands for (`SL Load Load Game By DbClick`, `SP_Load Load Game By DbClick`): taken once.
    pub fn take_double_click(&mut self) -> Option<u32> {
        let double = std::mem::take(&mut self.double_clicked);
        let control = match self.showing {
            SCENARIO_FORM => LOAD_SCENARIO,
            SAVED_FORM => SAVED_LOAD,
            _ => return None,
        };
        assert!(!self.double_clicked, "taken");
        double.then_some(control)
    }

    /// What the form showing draws under its controls: the campaign screen's picture.
    pub fn underlay(&self) -> Option<view::interface::Picture<'_>> {
        let picture = (self.showing == CAMPAIGN_FORM).then_some(self.campaign_picture.as_ref());
        let found = picture.flatten().map(crate::campaign_screen::Picture::view);
        assert!(found.is_none() || self.showing == CAMPAIGN_FORM, "the campaign screen's");
        found
    }

    /// The difficulty kept for every game (`DAT_009193f0`): the setup screen's, which the
    /// campaign screen's combo shares (`FUN_005c1bcd` sets the combo to it).
    pub fn difficulty(&self) -> u8 {
        let kept = self.lobby.as_ref().map_or(self.difficulty, |l| l.setup.settings.difficulty);
        assert!(kept < crate::setup::DIFFICULTIES, "one of three");
        kept
    }

    /// Keeps the difficulty a game starts with for the next run: the option Computer Player
    /// Difficulty Level and the game options' own (the campaign screen's Start, 005c1ecc, writes
    /// both and saves them; the setup screen's list, 005cf60a). A test writes nothing.
    pub fn keep_difficulty(&mut self) {
        let level = u32::from(self.difficulty());
        self.preferences.extra.set_number(crate::preferences::DIFFICULTY_LEVEL, level);
        assert_eq!(u32::from(self.preferences.difficulty()), level, "kept");
        if cfg!(test) {
            return;
        }
        let mut stored = crate::preferences::Preferences::load_from(&self.options);
        if u32::from(stored.difficulty()) != level {
            stored.extra.set_number(crate::preferences::DIFFICULTY_LEVEL, level);
            if let Err(error) = stored.save_to(&self.options) {
                eprintln!("options: {error}");
            }
        }
        crate::game_options::Remembered::keep_difficulty(
            &self.root.join(crate::game_options::PATH),
            level,
        );
    }

    /// Sets the kept difficulty to `chosen`, the line chosen from the combo's list.
    fn choose_difficulty(&mut self, chosen: u8) {
        assert!(chosen < crate::setup::DIFFICULTIES, "one of three");
        self.difficulty = chosen;
        if let Some(lobby) = self.lobby.as_mut() {
            lobby.setup.settings.difficulty = chosen;
        }
        assert_eq!(self.difficulty(), chosen, "kept");
    }

    /// With the campaign screen showing: the difficulty combo takes the frame's clicks (its
    /// list opens, and a line chosen from it sets the difficulty), and the combo and the
    /// progress label draw over the form in `pixels`.
    pub fn campaign_frame(
        &mut self,
        events: &[platform::Event],
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        if self.showing != CAMPAIGN_FORM {
            return false;
        }
        let Some(form) = self.forms.get(&CAMPAIGN_FORM) else { return false };
        let choices: Vec<String> = (0..crate::setup::DIFFICULTIES)
            .map(|d| crate::campaign_screen::difficulty_text(form.strings(), d))
            .collect();
        let count = u32::from(crate::setup::DIFFICULTIES);
        let position = crate::campaign_screen::DIFFICULTY_COMBO;
        if let Some(chosen) = form.combo_events(position, count, events, size) {
            self.choose_difficulty(u8::try_from(chosen).expect("one of three"));
        }
        let form = self.forms.get(&CAMPAIGN_FORM).expect("checked above");
        let combo = (position, (choices.as_slice(), u32::from(self.difficulty())));
        let drawn = form.draw_combo(combo.0, combo.1, size, pixels);
        assert_eq!(self.showing, CAMPAIGN_FORM, "the screen stays");
        drawn
    }

    /// The play campaign form's description box: pointing at one of the four campaigns' buttons
    /// writes its description there, which stays until another is pointed at
    /// (`EEUIEPCEMouseOver::ProcessEvent` 005d1c1c on event 0x3f2 of controls 3 to 6, with the
    /// texts `GetCampaignDescription_005d1e10` read as the form opened, 005d1ca0; the port reads
    /// each as it is first pointed at). Returns whether a text shows.
    pub fn campaign_hover(
        &mut self,
        mouse: (i32, i32),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) -> bool {
        if self.showing != PLAY_CAMPAIGN_FORM {
            return false;
        }
        let Some(form) = self.forms.get(&PLAY_CAMPAIGN_FORM) else { return false };
        let under = form.button_under(mouse, size);
        let pointed = crate::campaigns::BUTTONS.iter().find(|(b, _)| under == Some(*b));
        let shown = self.pointed_campaign.as_ref().map(|(b, _)| *b);
        if let Some((button, name)) = pointed.filter(|(b, _)| shown != Some(*b)) {
            let read = crate::campaigns::Campaign::load(&self.root, name);
            self.pointed_campaign = Some((*button, read.map_or(String::new(), |c| c.description)));
        }
        assert!(pointed.is_none() || self.pointed_campaign.is_some(), "its description");
        let Some((_, text)) = self.pointed_campaign.as_ref() else { return false };
        let lines = form.draw_text_area(text, size, pixels);
        assert!(lines <= size.1, "a line a row at most");
        lines > 0
    }

    /// The text the form showing puts in one of its captions: on the campaign screen, the
    /// progress label's (`FillCampaignScenarioSelectForm_005c11b7` formats string 0x7c3d with
    /// the completed count and the campaign's, or shows 0x7c3e when all are done).
    pub fn caption_title(&self) -> Option<(u32, String)> {
        if self.showing != CAMPAIGN_FORM {
            return None;
        }
        let form = self.forms.get(&CAMPAIGN_FORM)?;
        let total = self.campaign.as_ref().map_or(0, |c| c.scenarios.len());
        let total = u32::try_from(total).unwrap_or(0).min((1 << 20) - 1);
        let shown = crate::campaign_screen::progress(self.campaign_completed, total);
        let text = crate::campaign_screen::progress_text(form.strings(), shown)?;
        assert!(self.campaign_completed > 0, "shown once a scenario is completed");
        assert!(text.len() < 1024, "a line");
        Some((crate::campaign_screen::PROGRESS_LABEL, text))
    }

    /// Every caption the form showing fills with its own text: the campaign screen's progress
    /// label.
    pub fn caption_titles(&self) -> Vec<(u32, String)> {
        let titles: Vec<(u32, String)> = self.caption_title().into_iter().collect();
        assert!(titles.len() <= 1, "a few");
        titles
    }

    /// The campaign screen's lines: each listed scenario's name less its `.scn`, a completed
    /// one's followed by a space and string 0x7c3f (`GetCompletedText` 005c1a28).
    pub fn campaign_names(&self) -> Vec<String> {
        let Some(campaign) = self.campaign.as_ref() else { return Vec::new() };
        let lines = campaign.lines();
        let strings = self.forms.get(&CAMPAIGN_FORM).and_then(crate::hud::Hud::strings);
        let mark = crate::message_box::string(strings, crate::campaign_screen::COMPLETED_STRING);
        let names: Vec<String> = self
            .campaign_lines
            .iter()
            .filter_map(|(index, done)| {
                let name = lines.get(*index)?;
                Some(if *done { format!("{name} {mark}") } else { name.clone() })
            })
            .collect();
        assert!(names.len() <= self.campaign_lines.len(), "a name a line");
        assert!(names.len() <= lines.len(), "a line a scenario at most");
        names
    }

    /// The scenarios' names, as the scenario screen lists them: their file names without the
    /// extension.
    pub fn scenario_names(&self) -> Vec<String> {
        let names: Vec<String> = self
            .scenarios
            .iter()
            .map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        assert_eq!(names.len(), self.scenarios.len(), "a name each");
        assert!(names.iter().all(|n| !n.to_ascii_lowercase().ends_with(".scn")), "no extension");
        assert!(names.iter().all(|n| !n.to_ascii_lowercase().ends_with(".ees")), "nor a save's");
        assert!(self.list.selected().is_none_or(|s| (s as usize) < names.len()), "among them");
        names
    }

    /// The Scenario Editor button of the game tools menu or the campaign editor
    /// (`OpenScenarioEditor_005c016b`): the editor on a new blank map (`crate::new_map`); when
    /// the map cannot be written, a notice says the file could not be opened (0x1bf0).
    fn open_scenario_editor(&mut self) -> Outcome {
        match crate::new_map::write(&self.root) {
            Ok(path) => Outcome::Edit(path),
            Err(error) => {
                eprintln!("scenario editor: {error}");
                self.refuse(self.showing, UNOPENED);
                Outcome::Stay
            }
        }
    }

    /// The game tools menu's Campaign Editor (`EEUIECEOpen`): the screen on a new campaign.
    fn open_campaign_editor(&mut self) -> i32 {
        let form = crate::campaign_editor_screen::FORM;
        let strings = self.forms.get(&form).and_then(crate::hud::Hud::strings);
        let string = |id: u32| crate::message_box::string(strings, id);
        let screen = crate::campaign_editor_screen::Screen::open(&self.root, &string);
        if let Some(hud) = self.forms.get(&form) {
            hud.show_tab(Some(screen.group()));
        }
        self.campaign_editor = Some(screen);
        assert!(self.campaign_editor.is_some(), "opened");
        assert!(form == 24, "the campaign editor's form");
        form
    }

    /// `UpdatePages` (005c070a): the form's tab group follows whether the campaign is unlocked.
    fn show_campaign_group(&self) {
        let form = crate::campaign_editor_screen::FORM;
        if let (Some(hud), Some(screen)) = (self.forms.get(&form), self.campaign_editor.as_ref()) {
            hud.show_tab(Some(screen.group()));
        }
    }

    /// A press on the campaign editor's screen, or an answer it asked for.
    fn campaign_editor_pressed(&mut self, control: u32) {
        let form = crate::campaign_editor_screen::FORM;
        let Some(screen) = self.campaign_editor.as_mut() else { return };
        let pressed = screen.press(control);
        self.campaign_editor_answer(pressed);
        self.show_campaign_group();
        assert!(self.showing == form || self.showing == crate::hud::MAIN_MENU_FORM, "stays");
    }

    /// What the campaign editor asked for: a message, a question, or leaving.
    fn campaign_editor_answer(&mut self, pressed: crate::campaign_editor_screen::Press) {
        use crate::campaign_editor_screen::{FORM, Press};
        let strings = self.forms.get(&FORM).and_then(crate::hud::Hud::strings);
        match pressed {
            Press::Stay => {}
            Press::Leave(to) => {
                if self.forms.contains_key(&to) {
                    self.showing = to;
                }
            }
            Press::Edit => self.tools.edit_requested = true,
            Press::Say(refusal) => {
                let text = refusal.text(&|id| crate::message_box::string(strings, id));
                self.messages.push(crate::message_box::MessageBox::message(strings, text, true));
            }
            // "Saving" has no OK: the save runs on the next frame and takes the box away
            // (`FUN_005bfad2` posts `EEUIECECampaignSaveContinued`).
            Press::Saving => {
                let text =
                    crate::message_box::string(strings, crate::campaign_editor_screen::SAVING);
                self.messages.push(crate::message_box::MessageBox::message(strings, text, false));
                self.saving = true;
            }
            Press::Ask { id, yes, no } => {
                use crate::message_box::{MessageBox, Then};
                let mut asked = MessageBox::question(strings, id, Then::Control(yes));
                asked.answers[1] = if no == 0 { Then::Close } else { Then::Control(no) };
                self.messages.push(asked);
            }
        }
        assert!(self.forms.contains_key(&self.showing), "a loaded form shows");
    }

    /// With the campaign editor showing: its four lists and its boxes take the frame's clicks,
    /// turns of the wheel and keys, and draw over the form. `mouse` is where the mouse is and
    /// `now` the menus' clock, for the lists' scroll bars.
    pub fn campaign_editor_frame(
        &mut self,
        (events, mouse, now): (&[platform::Event], (i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        use crate::campaign_editor_screen::{
            ASSETS, AVAILABLE, BACKGROUND, CAMPAIGNS, FORM, IN_CAMPAIGN,
        };
        if self.showing != FORM {
            return;
        }
        if std::mem::take(&mut self.saving) {
            self.messages.pop();
            if let Some(pressed) = self
                .campaign_editor
                .as_mut()
                .map(crate::campaign_editor_screen::Screen::continue_save)
            {
                self.campaign_editor_answer(pressed);
            }
            self.show_campaign_group();
        }
        let (Some(form), Some(screen)) = (self.forms.get(&FORM), self.campaign_editor.as_mut())
        else {
            return;
        };
        let mut chosen = None;
        for position in [CAMPAIGNS, AVAILABLE, IN_CAMPAIGN, ASSETS] {
            let page = form.list_page_of(Some(position), size);
            let (list, scrolling) = screen.list_mut(position);
            list.set_page(page);
            let input = (events, mouse, now);
            let held = form.scroll_list_of(Some(position), input, list, scrolling, size);
            let line = form.list_line_of(Some(position), events, list, size);
            if let Some(line) = line.filter(|_| !held) {
                if position == CAMPAIGNS {
                    chosen = Some(line);
                } else {
                    list.select(line);
                }
            }
        }
        let unlocked = screen.draft.unlocked();
        let count = u32::try_from(screen.pictures.len()).expect("a bounded list");
        if unlocked && let Some(line) = form.combo_events(BACKGROUND, count, events, size) {
            screen.picture = line;
        }
        crate::campaign_editor_screen::type_into(screen, form, events, size);
        for position in [CAMPAIGNS, AVAILABLE, IN_CAMPAIGN, ASSETS] {
            let (lines, list) = screen.lines(position);
            form.draw_list_of(Some(position), (lines, list), size, pixels);
        }
        crate::campaign_editor_screen::draw_boxes(screen, form, size, pixels);
        if unlocked {
            let choices = (screen.pictures.as_slice(), screen.picture);
            form.draw_combo(BACKGROUND, choices, size, pixels);
        }
        if let Some(refusal) = screen.notice.take() {
            let box_strings = form.strings();
            let text = refusal.text(&|id| crate::message_box::string(box_strings, id));
            self.messages.push(crate::message_box::MessageBox::message(box_strings, text, true));
        }
        if let Some(line) = chosen {
            let pressed = screen.choose_campaign(line);
            self.campaign_editor_answer(pressed);
            self.show_campaign_group();
        }
        assert!(self.showing == FORM || self.showing == crate::hud::MAIN_MENU_FORM, "stays");
    }

    /// The form `id`, if loaded.
    #[cfg(test)]
    pub fn form(&self, id: i32) -> Option<&crate::hud::Hud> {
        let found = self.forms.get(&id);
        assert!(found.is_none() || SHOWN.contains(&id), "one of the menus");
        assert!(found.is_none_or(crate::hud::Hud::has_backgrounds), "with art");
        found
    }
}

/// The keys a list takes while its form shows (`UIListBox::UpdateKeyboard` 10014e1b, and the
/// game's own instances' `ListBoxHandleKeys_006470cc`): Up and Down move the selection a line,
/// scrolling to keep it shown, and stop at the ends; Home and End go to the first and the last.
fn list_keys(list: &mut view::controls::ListBox, events: &[platform::Event]) {
    let before = list.selected();
    for event in events {
        match *event {
            platform::Event::KeyDown(platform::KEY_DOWN) => {
                list.down();
            }
            platform::Event::KeyDown(platform::KEY_UP) => {
                list.up();
            }
            platform::Event::KeyDown(platform::KEY_HOME) => {
                list.first();
            }
            platform::Event::KeyDown(platform::KEY_END) => {
                list.last();
            }
            _ => {}
        }
    }
    assert!(list.selected().is_none_or(|s| s < list.count()), "a line of the list");
    assert!(before.is_none() || list.selected().is_some(), "a selection stays");
    assert!(list.top() <= list.range(), "scrolled within");
}

/// `EEIsValidName` (004031e8): a name has characters, none of them a control character,
/// Delete, a quote, a double quote, a backslash or `@`; it neither starts nor ends with a space,
/// and has no two spaces in a row.
pub fn valid_name(name: &str) -> bool {
    let banned = |c: char| c < ' ' || matches!(c, '\x7f' | '\'' | '"' | '\\' | '@');
    let (first, last) = (name.chars().next(), name.chars().last());
    let spaced = |c: Option<char>| c.is_some_and(char::is_whitespace);
    let doubled =
        name.chars().zip(name.chars().skip(1)).any(|(a, b)| a.is_whitespace() && b.is_whitespace());
    let valid = !name.is_empty()
        && !name.chars().any(banned)
        && !spaced(first)
        && !spaced(last)
        && !doubled;
    assert!(!valid || !name.is_empty(), "a valid name has characters");
    assert!(!valid || !name.contains('@'), "and no at sign");
    valid
}

mod chooser;
pub(crate) mod civ;
#[cfg(test)]
mod look_tests;
pub(crate) mod name_box;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod name_tests {
    /// `EEIsValidName`'s rule: plain names pass; empty ones, the six banned characters,
    /// spaces at either end and two spaces in a row fail.
    #[test]
    fn names_pass_the_originals_check() {
        assert!(super::valid_name("Wellington"));
        assert!(super::valid_name("Old Nosey"));
        for bad in ["", " Lead", "Trail ", "Two  spaces", "a@b", "it's", "q\"", "back\\", "\t"] {
            assert!(!super::valid_name(bad), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod list_key_tests {
    /// End goes to a list's last line, Up one back, Home to the first, each scrolled to.
    #[test]
    fn home_and_end_go_to_the_ends() {
        let mut list = view::controls::ListBox::new(9, 4);
        list.select(2);
        let mut key = |key| {
            super::list_keys(&mut list, &[platform::Event::KeyDown(key)]);
            (list.selected(), list.top())
        };
        assert_eq!(key(platform::KEY_END), (Some(8), 5));
        assert_eq!(key(platform::KEY_UP), (Some(7), 5));
        assert_eq!(key(platform::KEY_HOME), (Some(0), 0));
    }
}
