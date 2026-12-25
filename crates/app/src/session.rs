//! What the person is doing with the running game, outside the simulation: which form is open
//! over it (options, diplomacy, chat), whether play is paused, how much game time has run, and whether they
//! asked to quit.

use std::time::Duration;

/// The platform's monotonic clock, started now: `mach_absolute_time` on macOS, which cannot
/// refuse its timebase on a running system.
pub fn clock() -> platform::Clock {
    let clock = platform::Clock::start().expect("the system's monotonic clock");
    let first = clock.nanoseconds();
    assert!(first < 60_000_000_000, "a clock started just now");
    assert!(clock.elapsed().as_nanos() >= u128::from(first), "and it runs forward");
    clock
}

/// The chat form's radio buttons (form 18, `dbuicontrols` positions) and the chat type each
/// stands for, as `EEUIECEOpenChat::ProcessEvent` (005c2496) checks them from the player's
/// `+0x9e0`: form index 2 allies, 3 all, 4 enemies, 5 custom.
pub const CHAT_RADIOS: [(u32, u8); 4] = [(415, 1), (416, 0), (417, 2), (418, 3)];
/// The chat type Tab goes to from `kind`, or with Shift goes back to: the chat form binds both to
/// walk its four radio buttons in form order, round the ends (the handler at 005c23eb, vtable
/// 00830960, added by `EEUIECEOpenChat::ProcessEvent` 005c2496 with its byte `+0xc` for back).
pub fn chat_tab(kind: u8, back: bool) -> u8 {
    let at = CHAT_RADIOS.iter().position(|r| r.1 == kind).expect("one of the four types");
    let next = (at + if back { CHAT_RADIOS.len() - 1 } else { 1 }) % CHAT_RADIOS.len();
    assert!(next != at, "another radio button");
    assert!(CHAT_RADIOS[next].1 <= 3, "a type of the four");
    CHAT_RADIOS[next].1
}

/// What opening the chat form does to its four radio buttons (`EEUIECEOpenChat::ProcessEvent`
/// 005c2496): a player still in has the radio of the chat type (`+0x9e0`) checked and all four
/// shown; a player who is out (`+0x467`) has the "all" radio (type 0) checked and all four
/// hidden. Returns the type checked and whether the radios are hidden.
pub fn chat_radio_state(person_out: bool, chat_kind: u8) -> (u8, bool) {
    assert!(chat_kind <= 3, "one of the four types");
    let state = if person_out { (0, true) } else { (chat_kind, false) };
    assert!(state.0 <= 3, "a type of the four");
    assert!(CHAT_RADIOS.iter().any(|&(_, kind)| kind == state.0), "a radio holds it");
    state
}

/// The prefixes before the language DLL's are read: the English strings 0x1c06, 0x1c03,
/// 0x1c04 and 0x1c05 (`notes/interface.md` 3), and no out string.
const CHAT_PREFIXES: [&str; 5] = [crate::chat_log::TO_ALL, "(Allies)", "(Enemies)", "(Custom)", ""];

/// The longest chat line, in characters, until the chat form's text box gives its own.
const LINE_CHARACTERS_MAX: u32 = 120;
const _: () = assert!(LINE_CHARACTERS_MAX > 0);

/// What a game over the network shows of its lag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lag {
    /// The lagging slots, a bit each from slot 1 at bit 0, as the host last reported them
    /// (`EEMLagStatus::Execute` 004b805e keeps the message's word in `DAT_00918e94`), which the
    /// main game form's lag icons show (`crate::form_update::lag_icons`).
    pub slots: u16,
}

/// The person's session with a running game.
#[derive(Debug)]
pub struct Session {
    /// The form open over the game, by `dbuiforms` id; it takes every click while open.
    pub open: Option<i32>,
    /// The point the camera looked at as the frame began, which a saved game keeps.
    pub looking: (f32, f32, f32),
    /// What the next click on the world does after a placement or power button.
    pub aim: Option<crate::panel::Aim>,
    /// The command panel's squares as last rebuilt (`crate::command_squares`).
    pub squares: crate::command_squares::Squares,
    /// The person's pause (`DAT_00918ea2`): F3 and Pause Game set it (`crate::network_pause`).
    pub paused: bool,
    /// What the pause over the network remembers between frames.
    pub pause_watch: crate::network_pause::Watch,
    /// When the game ended for the person, by [`Session::now_ms`]: the options button blinks
    /// from then, on the real clock (`UIBlinkingButton`'s poll), the game's being stopped.
    pub ended_ms: Option<u64>,
    pub quit: bool,
    /// Each player's lobby team, by slot, for those with one ([`crate::sim::Sim::player_teams`]).
    pub teams: std::collections::BTreeMap<u8, u8>,
    /// Whether the in-game form shows its statistics group (control group 2) in place of the
    /// command panel's (group 1): the statistics event sets it, and a press on the world with
    /// units selected puts the panel back (`NormalModeMouse_00659656` calls `FUN_0064e9ad(1)`).
    pub statistics: bool,
    /// The chat line being typed while the chat form is open: the chat form's text box.
    pub typing: view::controls::TextBox,
    /// The lines said, the newest 40 kept for the chat log form (`crate::chat_history`).
    pub said: crate::chat_history::History,
    /// The chat log form's text: its lines and page, a press held on its bar, the mouse, and
    /// whether the next showing scrolls to the last line (`005c2e1a`).
    pub chat_scroll: crate::chat_history::Scroll,
    /// The chat lines on the main game form, each for its time (`crate::chat_log`).
    pub chat_log: crate::chat_log::Log,
    /// The tool tips of the in-game panel and of the form over it (`crate::tool_tips`).
    pub tips: crate::tool_tips::Tips,
    /// What each player remembers of units lost to the fog, drawn under it.
    pub remembered: crate::scene::Remembered,
    /// The person's selection and saved groups as of the last frame, for a saved game.
    pub control_groups: crate::control_groups::Groups,
    /// What the fog hid and the saved groups as the game began, which Restart Game goes back
    /// to: a saved game's own, none for a new game.
    pub begun_with: (Vec<scenario::map_fields::Doppelganger>, crate::control_groups::Groups),
    /// The purchase's flags the game began with (`crate::civ_in_game::State::flags`).
    pub civ_begun: [u8; 2],
    /// The units drawn, kept between the world's ticks (`crate::scene::live_kept`).
    pub live_kept: crate::scene::LiveKept,
    /// The fire, smoke and explosions on screen, loaded on the first frame of a running game.
    pub effects: Option<crate::effects::Live>,
    /// The game's running sounds (`crate::game_sounds`), made on the first frame of play.
    pub sounds: Option<crate::game_sounds::Live>,
    /// The diplomacy form's allied check boxes the person has changed, by player: sent as
    /// stance commands on OK, dropped when the form closes otherwise.
    pub allied: std::collections::BTreeMap<u8, bool>,
    /// The tributes the person has set on the diplomacy form, paid as they are set, and the
    /// form's stock labels (`crate::tributes`): paid on OK, given back when the form closes
    /// otherwise.
    pub tributes: crate::tributes::Tributes,
    /// The players' names and civilizations from the scenario, for the diplomacy form.
    pub labels: crate::sim::Labels,
    /// The campaign scenario being played, whose win the player's progress keeps
    /// (`crate::campaign_progress`); none outside a campaign.
    pub campaign: Option<crate::campaign_progress::Game>,
    /// The game's starting resources by stockpile slot 2 to 6, which the end's record counts
    /// in what was spent (`crate::sim::Sim::starting_resources`).
    pub starting: [i32; 5],
    /// A new host was just elected, which empties the person's selection too
    /// (`crate::presentation::hold_input`).
    pub unselect: bool,
    /// A unit to select once the interface shows (`--select`), for captures of the panel.
    pub select_asked: Vec<u32>,
    /// The world's state as the game began, for Restart Game; taken on the first frame.
    pub start: Vec<u8>,
    /// What the ticks are recorded to or played from (`--record`, `--replay`), and the path
    /// asked for, set up with the start.
    pub tape: crate::tape::Tape,
    pub tape_asked: Option<(bool, String)>,
    /// What the game started from, in words, for a recording's settings record.
    pub tape_settings: String,
    /// The command line words that build it again, for the recording.
    pub tape_arguments: Vec<String>,
    /// The scenario's name and pages, for the briefing screen, and the page shown.
    pub story: crate::sim::Story,
    pub page: usize,
    /// The keypad's speeds (`dbworld` rows 43 and 44, `game::speed::SpeedTable`): + and −
    /// send the next as a `GameSpeed` command, which the world's step follows. None while the
    /// lobby's Lock Speed (`DAT_00918812`) holds it: the keypad then changes nothing.
    pub speeds: Option<game::speed::SpeedTable>,
    /// How long a chat line shows, `dbworld` row 25's integer (`EEMInGameChat::Execute`
    /// 004b78c7); a game message shows three times as long (`AddChatLogEntry_00661f79`).
    pub chat_milliseconds: u64,
    /// The modifiers held, for the hot keys (`crate::hotkeys`).
    pub held: crate::hotkeys::Modifiers,
    /// Whether the music plays (the settings screen's option, `crate::preferences`).
    pub music_on: bool,
    /// The options in force (`crate::preferences`): read as the game starts, and put in force
    /// again by the Game Settings screen's OK over the game (`crate::settings_screen`).
    pub options: crate::preferences::Preferences,
    /// The options the game changed this frame, for the file (`crate::kept_options`).
    pub kept: Vec<(&'static str, u32)>,
    /// Restore Defaults' question was answered Yes: the screen over the game fills its form
    /// with the defaults (`settings_screen::RESTORE_QUESTION`).
    pub restore_confirmed: bool,
    /// The options as the Game Settings screen over the game opened with, which Cancel puts
    /// back; none while it is closed.
    pub settings_opened: Option<crate::preferences::Preferences>,
    /// The network adapters the screen's combo lists, as it opened.
    pub adapters: Vec<String>,
    /// Time played: real time while unpaused, by the platform's high-resolution clock. The
    /// world's ticks are due at its rate of this (20 a second); the game speed is the world's,
    /// in how much game time each tick covers (`game::speed`), not in how many ticks run.
    played: Played,
    /// The clock started when the session began (the caret blinks from it), and its reading at
    /// the last frame, in nanoseconds.
    clock: platform::Clock,
    last: u64,
    /// When set, each frame plays this many nanoseconds of real time instead of the clock's,
    /// so a benchmark runs the same ticks on every run (`cargo bench-frame`).
    pub fixed_frame: Option<u64>,
    /// The fixed frames played so far, in nanoseconds: with [`Session::fixed_frame`] set, the
    /// session's clock (blinking, fades, the caret) runs by these and not by the real clock, so a
    /// benchmark draws the same frames on every run.
    fixed_played: u64,
    /// What the scenario's triggers show beyond the chat line: the cinematic mode, fades, camera
    /// moves, flares and the game's end (`crate::presentation`).
    pub presentation: crate::presentation::Presentation,
    /// The interface sounds, as `dbsounds` positions, the game's events asked for since the
    /// frame last played them (`crate::interface_sounds`).
    pub records: Vec<u16>,
    /// The files to play this frame by base name (the network's sounds), taken by the frame.
    pub files: Vec<String>,
    /// How many of the rules' announced noises (`game::noises`) the frame has heard.
    pub noises_seen: u32,
    /// The game over the network, when it is one (`crate::won::peer`): the world then steps by
    /// the host's turns, never pauses and keeps one speed.
    pub network: Option<crate::won::peer::Peer>,
    /// The chat lines the person sent, for the other players, until the network takes them.
    pub outgoing: Vec<String>,
    /// The chat lines the person sent, until they are given to the world as chat commands
    /// (`game::chat`: the original's in-game chat is an ordered message every peer executes,
    /// and the triggers' chat conditions read it).
    pub spoken: Vec<String>,
    /// The message box over everything, which takes every click while it shows
    /// (`crate::message_box`).
    pub message: Option<crate::message_box::MessageBox>,
    /// The lag of a game over the network ([`Lag`]).
    pub lag: Lag,
    /// The removal strings of a game over the network (`crate::dropped`), read with the lag line.
    pub dropped: crate::dropped::Lines,
    /// The person's chat type (`EEPlayer+0x9e0`: 0 everyone, 1 allies, 2 enemies, 3 custom),
    /// chosen by the chat form's radio buttons ([`CHAT_RADIOS`]); the custom recipients, a bit
    /// each by world player (`EEPlayer+0xb2c + index`), chosen by the diplomacy form's chat
    /// boxes; and whether the network has yet to be told of a change.
    pub chat_kind: u8,
    /// Whether Shift is held, for the chat form's Tab ([`chat_tab`]).
    pub shift: bool,
    pub chat_custom: u32,
    pub audience_asked: bool,
    /// The person is out of the game (`EEPlayer+0x467`), which the chat form's opening reads.
    pub person_out: bool,
    /// The game began in the scenario editor's test play (`EEUIManager+0x13c`).
    pub from_editor: bool,
    /// What the menus started the game from, which decides the screen it goes back to
    /// (`crate::game_flow`); none for a game the menus do not go back to (over the network,
    /// the editor's test play, a headless run).
    pub flow_source: Option<crate::game_flow::Source>,
    /// The menu screen the person left the game for: the program's next run shows it.
    pub leave_to: Option<crate::game_flow::Menu>,
    /// The game was set up from a scenario's file (the options' `+0x409`, `DAT_00918819`,
    /// `game::scenario_game`), which the options form's opening reads to hide Resign.
    pub scenario_game: bool,
    /// The diplomacy form's chat boxes the person has changed, by player: applied on OK,
    /// dropped when the form closes otherwise.
    pub chat_boxes: std::collections::BTreeMap<u8, bool>,
    /// What a chat line is prefixed with: each chat type's string (`Language.dll` 0x1c06,
    /// 0x1c03, 0x1c04, 0x1c05), and last the out string (0x1c22), read once a game starts.
    pub chat_prefixes: [String; 5],
    /// The passengers the person asked out from the icon bar, watched for the holder's refusal
    /// (`crate::icon_bar::Unloading`).
    pub unloading: Vec<crate::icon_bar::Unloading>,
    /// What the command panel's aims keep between frames (`crate::aim_mouse`).
    pub aiming: crate::aim_mouse::Aiming,
    /// The alert's last sound, which a new alert does not interrupt (`EEPPlayerEventList`
    /// `+0x20`).
    pub alert_voice: Option<sound::Handle>,
    /// How many of the world's alerts the person has been shown (`game::alerts`).
    pub alerts_seen: u32,
    /// How many diplomacy lines (tributes and stance changes) the view has put on the chat log.
    pub diplomacy_seen: u32,
    /// How many begun Wonders the view has told of (`game::alerts::WonderLine`).
    pub wonders_seen: u32,
    /// The Civilization Builder over the game (`crate::civ_in_game`).
    pub civ: crate::civ_in_game::State,
    /// How many of the computer players' chat lines the person has been shown, and each
    /// computer player's interaction manager, which picks their words (`game::computer::chat`).
    pub computer_lines_seen: u32,
    pub interactions: [game::computer::chat::Interaction; game::world::PLAYER_COUNT_MAX],
    /// The ghost of the building being placed, under the cursor (`crate::placement`).
    pub ghost: Option<crate::placement::Ghost>,
    /// The wall pieces a gate placement marked at its start (`game::chains::GateMark`), until
    /// it ends (`main::mark_gate_pieces`).
    pub gate_marks: Option<Vec<game::chains::GateMark>>,
    /// The wall being placed (`EEUIBuildWall`): the tile its last click took (state 1), where
    /// the next wall starts, and its preview (`crate::wall_preview`).
    pub wall: crate::wall_preview::Builder,
    /// The unit the camera follows, after the period (`crate::camera_keys`).
    pub follow: Option<crate::camera_keys::Follow>,
    /// When a panel button last posted its refusal's text, by [`Session::now_ms`]: the text
    /// shows at most once a `dbworld` row 75 period (`EEUIFMGStatusButton` `+0x118`).
    pub refused_ms: Option<u64>,
    /// The save or load screen open (`crate::saves`), and the name the game was last saved
    /// under or loaded from, which those screens select.
    pub saves: Option<crate::saves::Screen>,
    pub save_name: Option<String>,
    /// The automatic save's counter (`crate::autosave`, `EEPhysics+0xcc`).
    pub autosave: crate::autosave::Timer,
    /// How much the port's bounds had kept from the computer players' groups
    /// (`World::groups_left_out`) when the log last told.
    pub left_out_told: u32,
    /// Where the shared and automatic saves go when not to the saved games' folder: a long
    /// game's own folder (`crate::endurance`), so a measurement never touches the user's.
    pub saves_to: Option<std::path::PathBuf>,
    /// The file the game started from (a scenario or a saved game), which Save writes over in
    /// the original's format (`crate::original_saves`); none for a random map.
    pub source: Option<std::path::PathBuf>,
    /// A random map's seed (the generic chunk's word), for a save in the original's format
    /// written with no file to start from (`crate::original_saves::fresh_source`).
    pub map_seed: Option<u32>,
    /// A random map's set-up and making, from which a save in the original's format builds its
    /// header's options and its map chunk (`crate::save_options::Fresh`).
    pub fresh: Option<Box<crate::save_options::Fresh>>,
    /// The names and computer players a save's players chunk takes beside the world.
    pub players: Box<crate::saved_players::Players>,
    /// What a LAN game on a random map was started from, which goes in front of its saves.
    pub table: Option<crate::lan_saves::Table>,
    /// The post-game summary, open after the game-over screen (`crate::summary`), and the
    /// statistics sampled for its time line.
    pub summary: Option<crate::summary::Screen>,
    pub history: crate::summary::History,
    /// The end of the game's record, made as the summary opens (`game::score`).
    pub record: Option<game::score::Summary>,
    /// The game clock label's mode, which F11 steps, and the frame rate it can show
    /// (`crate::clock`).
    pub clock_mode: crate::clock::Mode,
    /// F5's see-through mode, 0 to 2 (`DAT_00919448`, `crate::see_through`).
    pub see_through: u8,
    /// The physics' once-a-second check of the shift mode (`crate::shift_mode`).
    pub shift_check: crate::shift_mode::Check,
    pub frame_rate: crate::clock::FrameRate,
    /// Whether a flare is being aimed (Alt+F, the UI mode 0x12 and the mouse mode 0x16): the
    /// next press on the world, or release on the minimap, sends it (`main::flare_aim`).
    pub flaring: bool,
    /// The world's tick up to which its flares have been shown (`game::flares`).
    pub flares_seen: u32,
    /// The briefing's Movie button was pressed, and the voice its sound plays while it does
    /// (`DAT_00941390`, which the next press stops first).
    pub briefing_asked: bool,
    pub briefing_voice: Option<sound::Handle>,
    /// The briefing's movie while it plays, its sound to follow (`main::briefing_movie`).
    pub movie: Option<crate::movies::Playing>,
    /// The briefing's movie ended or was skipped: its sound is due.
    pub movie_over: bool,
    /// How the briefing was opened and its text's scroll (`crate::briefing`).
    pub briefing: crate::briefing::Briefing,
    /// The area effect's outline for the person's selection, made each game frame
    /// (`crate::area_lines`).
    pub area_outline: Vec<view::area_lines::Segment>,
}

/// The game time a session has played, and what it was before the last [`Session::tick`],
/// which bounds the frame's ticks (`crate::sim::ticks_within`); none before the first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Played {
    now: Duration,
    before: Option<Duration>,
}

impl Session {
    /// Whether the main game form (0xb) is the current form, the last on the interface's stack
    /// (`UIManager::GetCurrentForm`): no form is open over it, no message box (a form of its own)
    /// and not the summary, which takes its place.
    pub fn game_form_current(&self) -> bool {
        self.open.is_none() && self.message.is_none() && self.summary.is_none()
    }

    /// The game time played before this frame, none on the first.
    pub fn played_before(&self) -> Option<Duration> {
        assert!(self.played.before.is_none_or(|b| b <= self.played.now), "time runs forward");
        self.played.before
    }

    #[allow(clippy::too_many_lines, reason = "one line for each field of the session")]
    pub fn new() -> Session {
        let made = Session {
            open: None,
            looking: (0.0, 0.0, 0.0),
            aim: None,
            squares: crate::command_squares::Squares::default(),
            paused: false,
            pause_watch: crate::network_pause::Watch::default(),
            ended_ms: None,
            quit: false,
            teams: std::collections::BTreeMap::new(),
            statistics: false,
            typing: view::controls::TextBox::new(LINE_CHARACTERS_MAX, false),
            said: crate::chat_history::History::new(),
            chat_scroll: crate::chat_history::Scroll::default(),
            chat_log: crate::chat_log::Log::new(),
            tips: crate::tool_tips::Tips::default(),
            remembered: crate::scene::Remembered::new(),
            control_groups: crate::control_groups::Groups::default(),
            begun_with: Default::default(),
            civ_begun: [0; 2],
            live_kept: crate::scene::LiveKept::default(),
            effects: None,
            sounds: None,
            allied: std::collections::BTreeMap::new(),
            tributes: crate::tributes::Tributes::default(),
            labels: crate::sim::Labels::new(),
            campaign: None,
            starting: [0; 5],
            unselect: false,
            select_asked: Vec::new(),
            start: Vec::new(),
            tape: crate::tape::Tape::Off,
            tape_asked: None,
            tape_settings: String::new(),
            tape_arguments: Vec::new(),
            story: crate::sim::Story::default(),
            page: 0,
            speeds: Some(game::speed::SpeedTable::DEFAULT),
            chat_milliseconds: crate::chat_log::CHAT_MILLISECONDS,
            held: crate::hotkeys::Modifiers::default(),
            music_on: true,
            options: crate::preferences::Preferences::original(),
            kept: Vec::new(),
            restore_confirmed: false,
            settings_opened: None,
            adapters: Vec::new(),
            played: Played::default(),
            clock: clock(),
            last: 0,
            fixed_played: 0,
            fixed_frame: None,
            presentation: crate::presentation::Presentation::new(),
            records: Vec::new(),
            files: Vec::new(),
            noises_seen: 0,
            network: None,
            outgoing: Vec::new(),
            spoken: Vec::new(),
            message: None,
            lag: Lag::default(),
            dropped: crate::dropped::Lines::default(),
            chat_kind: 0,
            shift: false,
            chat_custom: lockstep::original_chat::CUSTOM_ALL,
            audience_asked: false,
            person_out: false,
            from_editor: false,
            flow_source: None,
            leave_to: None,
            scenario_game: false,
            chat_boxes: std::collections::BTreeMap::new(),
            chat_prefixes: CHAT_PREFIXES.map(str::to_owned),
            unloading: Vec::new(),
            aiming: crate::aim_mouse::Aiming::default(),
            alert_voice: None,
            alerts_seen: 0,
            diplomacy_seen: 0,
            wonders_seen: 0,
            civ: crate::civ_in_game::State::default(),
            computer_lines_seen: 0,
            interactions: interactions(),
            ghost: None,
            gate_marks: None,
            wall: crate::wall_preview::Builder::default(),
            follow: None,
            refused_ms: None,
            saves: None,
            save_name: None,
            autosave: crate::autosave::Timer::default(),
            left_out_told: 0,
            saves_to: None,
            source: None,
            map_seed: None,
            fresh: None,
            players: Box::default(),
            table: None,
            summary: None,
            history: crate::summary::History::default(),
            record: None,
            clock_mode: crate::clock::Mode::Hidden,
            see_through: 0,
            shift_check: crate::shift_mode::Check::default(),
            frame_rate: crate::clock::FrameRate::default(),
            flaring: false,
            flares_seen: 0,
            briefing_asked: false,
            briefing: crate::briefing::Briefing::default(),
            briefing_voice: None,
            movie: None,
            movie_over: false,
            area_outline: Vec::new(),
        };
        assert!(!made.paused && !made.quit, "a session starts playing");
        assert!(matches!(made.tape, crate::tape::Tape::Off), "nothing recorded or watched yet");
        assert!(made.tape_arguments.is_empty(), "no game named yet");
        made
    }

    /// A new session over a scenario whose players are `labels`.
    pub fn with_labels((labels, story): crate::sim::Intro) -> Session {
        let (count, length) = (labels.len(), story.pages[0].len());
        let made = Session { labels, story, ..Session::new() };
        assert_eq!(made.story.pages[0].len(), length, "the briefing kept");
        assert!(made.start.is_empty(), "the start is taken on the first frame");
        assert_eq!(made.labels.len(), count, "the labels kept");
        assert!(made.open.is_none() && !made.quit, "a session starts playing");
        made
    }

    /// A session that records or plays back the replay `tape` asks for (`--record`,
    /// `--replay`), once the start is known.
    pub fn with_tape(intro: crate::sim::Intro, tape: Option<(bool, String)>) -> Session {
        let mut made = Session::with_labels(intro);
        made.tape_asked = tape;
        assert!(matches!(made.tape, crate::tape::Tape::Off), "nothing recorded or played yet");
        assert!(made.tape_asked.as_ref().is_none_or(|(_, p)| !p.is_empty()), "a path");
        made
    }

    /// Advances the game clock by the real time since the last frame, unless paused, and returns
    /// the game time played.
    pub fn tick(&mut self) -> Duration {
        if let Some(fixed) = self.fixed_frame {
            // Fixed frames set in play go on from the clock's reading at the last frame.
            self.fixed_played = self.fixed_played.max(self.last).saturating_add(fixed);
        }
        let now = self.clock_nanoseconds();
        assert!(now >= self.last, "the clock is monotonic");
        let before = self.played.now;
        self.played.before = Some(before);
        // The time since the last frame by the session's clock, real or fixed: fixed frames
        // play their own time, and a load between frames (`start_at`) none of its own.
        let real = now - self.last;
        assert!(self.fixed_frame.is_none_or(|f| f > 0), "a fixed frame takes some time");
        assert!(self.fixed_frame.is_none_or(|f| real >= f), "at least the fixed frame");
        // The game's end stops the world: `EEPhysics::EndGame_00545d2a` sets the physics' stop
        // flag (`+0xe6`) and pauses the synchronous server. Over the network the peers' ticks go
        // on until the host's pause, and the world only keeps time (`World::step_with`).
        if self.presentation.over.is_some() && self.ended_ms.is_none() {
            self.ended_ms = Some(now / 1_000_000);
        }
        let ended = self.presentation.over.is_some() && self.network.is_none();
        // A recording goes on to its last tick, past the end its person was shown.
        let ended = ended && !self.tape.plays_on();
        // The briefing holds the game before play and over it (`crate::briefing::holds_time`).
        let held = crate::briefing::holds_time(self);
        // An in-game screen stops a game played alone (`crate::network_pause::frame`).
        let held = held || self.pause_watch.screen;
        if !self.paused && !ended && !held {
            self.played.now += Duration::from_nanos(real);
        }
        self.last = now;
        self.frame_rate.frame(now);
        assert!(self.played.now >= before, "game time runs forward");
        // Not more than the session's own clock has run: a game loaded brings its time with it.
        assert!(self.played.now - before <= Duration::from_nanos(real), "at most the real time");
        assert!(!self.paused || self.played.now == before, "and stands still while paused");
        assert!(!ended || self.played.now == before, "or once the game is over");
        self.played.now
    }

    /// The session over a world that just became another: Restart Game's start, or a saved game
    /// loaded into it. The time played is the new world's, so its ticks are due from its own
    /// tick on (neither run in a hurry to catch up nor waited for); the statistics sampled
    /// after it are forgotten (`EEStatisticsHistory::Reset` 0055e261, from `SetUpGame`), and so
    /// are the end, the messages and the purchase of the game before. The pause ends with the
    /// server that held it (`EEUserInterface::RestartGame` 006619c9 makes another).
    pub fn take_up(&mut self, world: &game::world::World<'_>) {
        self.history.back_to(world.tick());
        let shown = crate::presentation::Presentation::new();
        let before = std::mem::replace(&mut self.presentation, shown);
        // What the user's files and options said holds for any world.
        self.presentation.name_by_file(before.file_names().clone());
        self.presentation.focus_points = before.focus_points;
        self.presentation.levels_dropped = before.levels_dropped;
        self.start_at(world);
        (self.ended_ms, self.summary, self.record) = (None, None, None);
        (self.paused, self.pause_watch.screen) = (false, false);
        self.civ = crate::civ_in_game::State::default();
        // What was aimed, placed, watched or ticked in a box was over the world before.
        (self.aim, self.ghost, self.gate_marks, self.follow) = (None, None, None, None);
        self.wall = crate::wall_preview::Builder::default();
        self.flaring = false;
        self.unloading.clear();
        self.allied.clear();
        self.chat_boxes.clear();
        assert!(self.presentation.over.is_none() && !self.paused, "a game under way");
    }

    /// Takes the time played to be `world`'s own, so its ticks are due from its own tick on: 0
    /// for a game at its start, and a saved game's the program opened with (`--saved-game`) as
    /// for one loaded in play. Without it the world stands still until the session has played as
    /// long as the game had before it was saved. The time the load took is nobody's: the next
    /// frame plays from now on. The original deletes its server for a load and starts another once
    /// the world stands (`LoadSavedGame` 0065ff88), and its physics owe no more than the ticks
    /// that one has granted (`RTSPhysics::Main` 005532fb).
    pub fn start_at(&mut self, world: &game::world::World<'_>) {
        let (tick, rate) = (world.tick(), world.time_step().rate.max(1));
        let due = (u64::from(tick) * 1000).div_ceil(u64::from(rate));
        self.played = Played { now: Duration::from_millis(due), before: None };
        let now = self.clock_nanoseconds();
        assert!(now >= self.last, "the clock is monotonic");
        self.last = now;
        self.presentation.set_time(self.played.now);
        assert!(due * u64::from(rate) / 1000 >= u64::from(tick), "no tick is waited for");
        assert!(tick > 0 || self.played.now.is_zero(), "a game at its start has played nothing");
    }

    /// Milliseconds since the session began, by its clock: the time a game over the network
    /// paces its turns and its connections by.
    pub fn now_ms(&self) -> u64 {
        let now = self.clock_nanoseconds() / 1_000_000;
        assert!(now < u64::MAX / 2, "a session shorter than ages");
        assert!(self.clock_nanoseconds() >= now * 1_000_000, "whole milliseconds");
        now
    }

    /// Nanoseconds since the session began: the platform's clock, or the fixed frames played
    /// while each frame plays a fixed time ([`Session::fixed_frame`]).
    fn clock_nanoseconds(&self) -> u64 {
        // Fixed frames set in play go on from the clock's reading at the last frame.
        let fixed = self.fixed_frame.map(|_| self.fixed_played.max(self.last));
        // The real clock after fixed frames are dropped goes on from the last frame, not behind.
        let now = fixed.unwrap_or_else(|| self.clock.nanoseconds().max(self.last));
        assert!(fixed.is_none_or(|f| f == now), "the fixed frames' time when fixed");
        now
    }

    /// Acts on a button of the open form, by its `dbuicontrols` position: Return to Game, OK
    /// and Cancel close it, Pause Game stops game time, Exit quits.
    pub fn button(&mut self, control: u32) {
        // The load screen's Load of an `.ees` has started the next run of the program already,
        // and this one ends (`main::load_selected`).
        let leaving = self.quit;
        match control {
            crate::hud::RETURN_TO_GAME
            | crate::hud::DIPLOMACY_OK
            | crate::hud::DIPLOMACY_CANCEL => {
                self.open = None;
            }
            crate::hud::PAUSE => crate::network_pause::toggle(self),
            crate::hud::GAME_BRIEFING => _ = crate::briefing::open_in_game(self),
            // Each page sets the label's text anew, which starts it at its top **[likely:
            // `UITextLabel::SetText` is not read]**.
            page if crate::hud::BRIEFING_PAGES.contains(&page) => {
                self.page = crate::hud::BRIEFING_PAGES.iter().position(|p| *p == page).unwrap_or(0);
                self.briefing.lines = view::controls::ListBox::new(0, 1);
            }
            // The Movie button, shown only when the movie or the sound opened: the movie
            // (`EEUIESIEMovie::ProcessEvent` 005d717b), then the sound and the Briefing page
            // (`EEUIESIESoundOver::ProcessEvent` 005d7226 posts `EEUIESIEBriefing`).
            crate::hud::BRIEFING_MOVIE if self.story.movie || self.story.sound.is_some() => {
                self.briefing_asked = true;
                self.page = 0;
            }
            // The Map page, when the scenario's map picture opened (the opening enables the
            // button only then, `EEUIESIEOpen::ProcessEvent` 005d73f9).
            crate::hud::BRIEFING_MAP if self.story.map.is_some() => {
                self.page = crate::hud::MAP_PAGE;
            }
            crate::hud::BRIEFING_START | crate::hud::BRIEFING_BACK => {
                let back = control == crate::hud::BRIEFING_BACK;
                let leaving = if back { crate::briefing::back_before_play(self) } else { None };
                self.open = None;
                crate::briefing::close(self);
                if let Some(menu) = leaving {
                    self.leave_to = Some(menu);
                    self.quit = true;
                }
            }
            crate::hud::CHAT_LOG_CLOSE => self.open = None,
            crate::hud::PREVIOUS_MESSAGES => crate::chat_history::open(self),
            crate::hud::SAVE_GAME => self.open = Some(crate::saves::SAVE_FORM),
            // With several people nothing loads (`main::options_action` says so).
            crate::hud::PLAY_SAVED_GAME if !crate::briefing::multiplayer(self) => {
                self.open = Some(crate::saves::LOAD_FORM);
            }
            crate::briefing::PLAY_SCENARIO if crate::briefing::load_scenario_leaves(self) => {
                self.open = None;
                self.leave_to = Some(crate::game_flow::Menu::Scenarios);
                self.quit = true;
            }
            crate::hud::PLAY_SAVED_GAME
            | crate::hud::RESIGN
            | crate::hud::RESTART_GAME
            | crate::saves::SAVE_CANCEL
            | crate::saves::LOAD_CANCEL => {
                self.open = None;
            }
            crate::hud::EXIT => self.quit = true,
            _ => {}
        }
        assert!(
            self.quit == leaving
                || matches!(
                    control,
                    crate::hud::EXIT | crate::hud::BRIEFING_BACK | crate::briefing::PLAY_SCENARIO
                ),
            "only Exit, Load Scenario, or the briefing's Back before play, quits"
        );
        assert!(self.page <= crate::hud::MAP_PAGE, "one of the three pages or the map");
        let log = control != crate::hud::PREVIOUS_MESSAGES;
        assert!(log || self.open == Some(crate::hud::CHAT_LOG_FORM), "the log opens");
        assert!(
            control != crate::hud::GAME_BRIEFING
                || self.open == Some(crate::hud::BRIEFING_FORM)
                || !crate::briefing::has_media(&self.story)
                || !crate::briefing::runs_server(self)
                || crate::briefing::multiplayer(self),
            "the briefing opens when there is something to brief"
        );
        assert!(
            !matches!(control, crate::hud::BRIEFING_START | crate::hud::BRIEFING_BACK)
                || self.open.is_none(),
            "and closes"
        );
        assert!(
            !matches!(control, crate::hud::RESIGN | crate::hud::RESTART_GAME)
                || self.open.is_none(),
            "the menu closes"
        );
        assert!(
            control != crate::hud::SAVE_GAME || self.open == Some(crate::saves::SAVE_FORM),
            "Save Game opens the save screen"
        );
        assert!(
            control != crate::hud::RETURN_TO_GAME || self.open.is_none(),
            "Return to Game closes"
        );
    }

    /// Typing while the chat form is open, into its text box (`view::controls::TextBox`):
    /// characters go in at the caret up to the box's limit, Backspace and Delete take one from
    /// either side of it, Left and Right move it, and Return sends the line (to the screen, and
    /// in a game over the network to the other players) and closes the form. Tab chooses who
    /// hears it ([`chat_tab`]).
    pub fn type_text(&mut self, events: &[platform::Event]) {
        let before = self.shift;
        self.shift = events.iter().fold(before, |held, e| match *e {
            platform::Event::KeyDown(platform::KEY_SHIFT) => true,
            platform::Event::KeyUp(platform::KEY_SHIFT) => false,
            _ => held,
        });
        let naming = self.open == Some(crate::saves::SAVE_FORM);
        if self.open != Some(crate::hud::CHAT_FORM) && !naming {
            return;
        }
        for event in events {
            match *event {
                platform::Event::Text(c) => {
                    self.typing.insert(c);
                }
                platform::Event::KeyDown(platform::KEY_BACKSPACE)
                | platform::Event::KeyRepeat(platform::KEY_BACKSPACE) => {
                    self.typing.backspace();
                }
                platform::Event::KeyDown(platform::KEY_DELETE)
                | platform::Event::KeyRepeat(platform::KEY_DELETE) => {
                    self.typing.delete();
                }
                platform::Event::KeyDown(platform::KEY_LEFT)
                | platform::Event::KeyRepeat(platform::KEY_LEFT) => self.typing.left(),
                platform::Event::KeyDown(platform::KEY_RIGHT)
                | platform::Event::KeyRepeat(platform::KEY_RIGHT) => self.typing.right(),
                // The save screen's name box keeps Return; Save writes **[port]**.
                platform::Event::KeyDown(platform::KEY_TAB) if !naming => {
                    self.choose_audience(chat_tab(self.chat_kind, self.shift));
                }
                platform::Event::KeyDown(platform::KEY_RETURN) if !naming => {
                    self.send();
                    break;
                }
                _ => {}
            }
        }
        assert!(self.typing.text().len() <= self.typing.limit() as usize, "a bounded line");
        assert!(self.said.len() <= crate::chat_history::ENTRIES_MAX, "a bounded history");
    }

    /// Puts a line the game says (a trigger's message, a victory) on the chat line, keeping the
    /// last few: white, with no speaker, for three chat lines' time
    /// (`EEUserInterface::AddChatLogEntry_00661f79`). Such a line is of kind 2, which thread
    /// message 0x418 shows and keeps out of the history.
    pub fn announce(&mut self, line: String) {
        assert!(!line.trim().is_empty(), "a line with something to say");
        let now = self.now_ms();
        let shown = 3 * self.chat_milliseconds;
        self.chat_log.post(crate::chat_log::Speaker::Game, &line, now, shown);
        assert!(shown > 0, "a line shows for a while");
    }

    /// A trigger's text (`EESMEffect::Execute` 005ad29b, kind 3): on the chat log for its own
    /// `seconds`, and in the history (an entry of kind 1); with no time it is a message box.
    pub fn tell_trigger(&mut self, line: &str, seconds: u32) {
        assert!(!line.trim().is_empty(), "a line with something to say");
        if seconds == 0 {
            self.message = Some(self.dropped.message_box(line.to_owned()));
            return;
        }
        let (now, shown) = (self.now_ms(), u64::from(seconds) * 1000);
        self.chat_log.post(crate::chat_log::Speaker::Game, line, now, shown);
        self.said.add(crate::chat_log::Speaker::Game, line);
        assert!(!self.said.is_empty(), "the line was kept");
    }

    /// Keeps the scenario messages that began to show since the last call in the history, with
    /// no speaker (the interface thread's message 0x422 shows one and adds its entry).
    pub fn keep_messages(&mut self) {
        let begun = self.presentation.take_begun();
        let any = !begun.is_empty();
        for line in begun {
            self.said.add(crate::chat_log::Speaker::Game, &line);
        }
        assert!(!any || !self.said.is_empty(), "the lines were kept");
    }

    /// A removal's line (`OnPlayerDropped` 004c34ad, 004b02fc): on the chat log under
    /// "--GAME--", white, for twice a chat line's time, and in the history.
    pub fn tell_dropped(&mut self, line: String) {
        assert!(!line.trim().is_empty(), "a line with something to say");
        let now = self.now_ms();
        let shown = 2 * self.chat_milliseconds;
        self.chat_log.post(crate::chat_log::Speaker::Tagged, &line, now, shown);
        self.said.add(crate::chat_log::Speaker::Tagged, &line);
        assert!(!self.said.is_empty(), "the line was kept");
    }

    /// Asks for the sound file `name` (a base name) to play this frame.
    pub fn play_file(&mut self, name: &str) {
        assert!(!name.is_empty(), "a sound has a name");
        assert!(self.files.len() <= crate::interface_sounds::QUEUE_MAX, "a bounded list");
        if self.files.len() < crate::interface_sounds::QUEUE_MAX {
            self.files.push(name.to_owned());
        }
        assert!(self.files.len() <= crate::interface_sounds::QUEUE_MAX, "still bounded");
    }

    /// Asks for the interface sound at `dbsounds` position `record` to play this frame.
    pub fn play_record(&mut self, record: u16) {
        assert!(self.records.len() <= crate::interface_sounds::QUEUE_MAX, "a bounded list");
        if self.records.len() < crate::interface_sounds::QUEUE_MAX {
            self.records.push(record);
        }
        assert!(self.records.len() <= crate::interface_sounds::QUEUE_MAX, "still bounded");
    }

    /// A chat line another player sent: on the chat log under the player's name, after
    /// `prefix` (`EEMInGameChat::Execute` 004b78c7, [`Session::chat_prefix`]), and in the
    /// history as "name: words".
    pub fn hear(&mut self, player: u8, prefix: &str, text: &str) {
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
        let now = self.now_ms();
        let line = if prefix.is_empty() { text.to_owned() } else { format!("{prefix} {text}") };
        let shown = self.chat_milliseconds;
        self.chat_log.post(crate::chat_log::Speaker::Player(player), &line, now, shown);
        self.said.add(crate::chat_log::Speaker::Player(player), &line);
        assert!(!self.said.is_empty(), "the line was kept");
    }

    /// A computer player's line (`FUN_00484fd8` → `AddChatLogEntry` 00661e91): on the chat log
    /// under the player's name for `duration_ms`, and in the history as "name: words".
    pub fn hear_computer(&mut self, player: u8, text: &str, duration_ms: u64) {
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
        assert!(duration_ms > 0, "a line shows for a while");
        let now = self.now_ms();
        self.chat_log.post(crate::chat_log::Speaker::Player(player), text, now, duration_ms);
        self.said.add(crate::chat_log::Speaker::Player(player), text);
        assert!(!text.is_empty(), "something said");
    }

    /// The prefix of a heard line (`EEMInGameChat::Execute` 004b78c7): the out string when the
    /// speaker is out, which the original reads into the same string as the channel's, after
    /// it **[likely: so it replaces it]**; else the channel's string; nothing for a type past
    /// the four.
    pub fn chat_prefix(&self, prefix: Option<u16>, out: bool) -> &str {
        let index = if out {
            4
        } else {
            match prefix {
                Some(0x1c06) => 0,
                Some(0x1c03) => 1,
                Some(0x1c04) => 2,
                Some(0x1c05) => 3,
                _ => return "",
            }
        };
        assert!(index < self.chat_prefixes.len(), "a kept prefix");
        assert!(out || index < 4, "a channel's");
        &self.chat_prefixes[index]
    }

    /// The chat form's radio buttons say chat type `kind`: the person's chat type becomes it,
    /// and in a game over the network the others are told (`EEMSelectPlayerChatType`).
    pub fn choose_audience(&mut self, kind: u8) {
        assert!(kind <= 3, "one of the four types");
        if kind != self.chat_kind {
            self.chat_kind = kind;
            self.audience_asked |= self.network.is_some();
        }
        assert_eq!(self.chat_kind, kind, "chosen");
    }

    /// The diplomacy form's OK with its chat boxes saying `custom` (a bit each by world
    /// player): the person's custom recipients become them, and in a game over the network the
    /// others are told (`EEMSelectCustomPlayerForChat` for each box changed,
    /// `EEUIEDSOKButton::ProcessEvent` 005c5995).
    pub fn choose_recipients(&mut self, custom: u32) {
        if custom != self.chat_custom {
            self.chat_custom = custom;
            self.audience_asked |= self.network.is_some();
        }
        assert_eq!(self.chat_custom, custom, "chosen");
        assert!(!self.audience_asked || self.network.is_some(), "only a game over the network");
    }

    /// Sends the typed line, empties the box and closes the chat form
    /// (`EEUIECESendMessage::ProcessEvent` 005c28d6, the close as UI event 0x419 through
    /// `FUN_00661db4`). Any line of one character or more goes, spaces too, to every peer
    /// (0xff), each of which decides by the speaker's chat type whether it is heard
    /// (`lockstep::original_chat`). The person's own line shows under their name as the
    /// others' do: over the network when its chat message comes back (`Session::hear`), as the
    /// original shows it, else at once.
    fn send(&mut self) {
        let line: String = self.typing.text().iter().collect();
        self.typing.clear();
        if !line.is_empty() {
            self.spoken.push(line.clone());
            if self.network.is_some() {
                self.outgoing.push(line);
            } else {
                let now = self.now_ms();
                let prefix = &self.chat_prefixes[usize::from(self.chat_kind).min(3)];
                let shown = format!("{prefix} {line}");
                let time = self.chat_milliseconds;
                self.chat_log.post(crate::chat_log::Speaker::Person, &shown, now, time);
                self.said.add(crate::chat_log::Speaker::Person, &shown);
            }
        }
        self.open = None;
        assert!(self.typing.text().is_empty(), "the box emptied");
        assert!(self.said.len() <= crate::chat_history::ENTRIES_MAX, "a bounded history");
        assert!(self.said.entries().iter().all(|(_, l)| !l.is_empty()), "no empty lines");
        assert!(self.open.is_none(), "the form closed");
    }

    /// Whether the caret shows now: it blinks from the session's start, half a second on and
    /// half off (`view::controls::caret_on`).
    pub fn caret_on(&self) -> bool {
        let now = self.clock_nanoseconds();
        let milliseconds = now / 1_000_000;
        assert!(now >= self.last, "the clock is monotonic");
        assert!(milliseconds <= now, "whole milliseconds of nanoseconds");
        view::controls::caret_on(milliseconds)
    }

    /// Ends the mode under way, an aim, a wall's first end or the flare: the Cancel button, and
    /// any form pushed over the game, since `UIManager::Push` deactivates the game's form under
    /// it (`EEUIFMainGame::Deactivate` 0064e113: `SetMode(0)`, the mouse's own mode 0).
    pub fn end_mode(&mut self) {
        (self.aim, self.wall.start, self.flaring) = (None, None, false);
        assert!(self.aim.is_none() && !self.flaring, "no mode left");
    }

    /// Escape, when it did not skip a cinematic (`cinematic`): what [`Escape::of`] says, done.
    /// It never quits.
    pub fn escape(&mut self, cinematic: bool) -> Escape {
        let does = Escape::of(cinematic, self.open, self.aim.is_some() || self.flaring);
        match does {
            Escape::CloseChat => self.open = None,
            Escape::CancelMode => {
                self.aim = None;
                self.flaring = false;
            }
            Escape::Skip | Escape::NextMessage | Escape::Nothing => {}
        }
        assert!(does != Escape::CancelMode || self.aim.is_none(), "the mode ends");
        assert!(self.open != Some(crate::hud::CHAT_FORM), "chat never stays open");
        does
    }
}

/// What Escape does in a running game, as the original binds it. During a cinematic it skips
/// it (`crate::presentation::skip`). With the chat line open it closes it: opening chat binds
/// Escape to its own close event (`EEUIECEOpenChat::ProcessEvent` 005c2496, scan code 1, beside
/// Return to send and Tab). Over the game with no form open it is the main game form's
/// `EEUIEMGCancelUpdateState` (00649fee): with a mode under way (`+0x5c0`: placing a building,
/// aiming a power, picking a target) it clears the placement ghost and sets the mode to 0; with
/// none it posts thread message 0x508 to the physics' thread, whose handler (00546b26) shows the
/// scenario's next message in place of the one showing (`ShowNextDialogMessage_005a45ca`). No
/// other form binds Escape (the chat's is the game's only `AddHotKey` on scan code 1, and the
/// databases' hot keys are letters), so over the options or diplomacy it does nothing
/// **[likely]**. It never quits: that is the options form's Exit, or Command-Q.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    /// The cinematic showing ends.
    Skip,
    /// The chat line closes.
    CloseChat,
    /// The mode under way (a placement, a power, a target to pick) is dropped.
    CancelMode,
    /// The scenario message showing gives way to the next.
    NextMessage,
    /// Nothing happens.
    Nothing,
}

impl Escape {
    /// What Escape does with a cinematic showing (`cinematic`), the form `open` over the game,
    /// and a mode under way (`aiming`).
    pub fn of(cinematic: bool, open: Option<i32>, aiming: bool) -> Escape {
        let does = match open {
            _ if cinematic => Escape::Skip,
            Some(crate::hud::CHAT_FORM) => Escape::CloseChat,
            Some(_) => Escape::Nothing,
            None if aiming => Escape::CancelMode,
            None => Escape::NextMessage,
        };
        assert!(does != Escape::CloseChat || open == Some(crate::hud::CHAT_FORM), "chat");
        assert!(does != Escape::CancelMode || (aiming && open.is_none()), "a mode to cancel");
        does
    }
}

#[cfg(test)]
mod tests {
    /// Opening the chat form checks the radio of the person's chat type and shows the four; for
    /// a player who is out it checks "all" and hides them (`EEUIECEOpenChat::ProcessEvent`
    /// 005c2496, the `+0x467` branch and the switch on `+0x9e0` over form indexes 3, 2, 4, 5).
    #[test]
    fn the_chat_radios_follow_the_chat_type_or_hide_for_a_player_who_is_out() {
        assert_eq!(super::chat_radio_state(false, 1), (1, false));
        assert_eq!(super::chat_radio_state(false, 3), (3, false));
        assert_eq!(super::chat_radio_state(true, 2), (0, true), "all, hidden");
        let all = super::CHAT_RADIOS.iter().find(|r| r.1 == 0).unwrap();
        assert_eq!(all.0, 416, "the all radio is the second of the four");
    }

    use super::Session;
    use platform::Event;

    /// Pause stops game time; Return to Game closes the options; Escape leaves the options open
    /// and never quits; Exit quits.
    #[test]
    fn the_options_buttons_act() {
        let mut session = Session::new();
        session.open = Some(crate::hud::OPTIONS_FORM);
        session.button(crate::hud::PAUSE);
        let held = session.tick();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(session.tick(), held, "paused time stands still");
        session.button(crate::hud::PAUSE);
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(session.tick() > held, "and runs again");
        session.button(crate::hud::RETURN_TO_GAME);
        assert!(session.open.is_none() && !session.quit);
        session.open = Some(crate::hud::OPTIONS_FORM);
        assert_eq!(session.escape(false), super::Escape::Nothing, "the options bind no Escape");
        session.open = None;
        assert_eq!(session.escape(false), super::Escape::NextMessage);
        assert!(!session.quit, "Escape never quits");
        session.button(crate::hud::EXIT);
        assert!(session.quit, "Exit quits");
    }

    /// The load screen's Load of a game in the original's format has another run of the program
    /// play it and ends this one before the button itself acts, which must not stop the program
    /// (seen on 2026-12-23: the old run died of its own assertion as the new one opened).
    #[test]
    fn a_load_that_ends_the_run_is_no_fault() {
        let mut session = Session::new();
        session.open = Some(crate::saves::LOAD_FORM);
        session.quit = true;
        session.button(crate::saves::LOAD_BUTTON);
        assert!(session.quit, "the run still ends");
        assert_eq!(session.open, Some(crate::saves::LOAD_FORM), "nothing else done");
    }

    /// Escape skips a cinematic before anything else; closes the chat line, not other forms;
    /// cancels a placement or aim with nothing open; and otherwise does nothing.
    #[test]
    fn escape_does_what_the_original_binds() {
        use super::Escape;
        let chat = Some(crate::hud::CHAT_FORM);
        assert_eq!(Escape::of(true, chat, true), Escape::Skip, "a cinematic first");
        assert_eq!(Escape::of(false, chat, true), Escape::CloseChat);
        assert_eq!(Escape::of(false, Some(crate::hud::OPTIONS_FORM), true), Escape::Nothing);
        assert_eq!(Escape::of(false, Some(crate::hud::DIPLOMACY_FORM), false), Escape::Nothing);
        assert_eq!(Escape::of(false, None, true), Escape::CancelMode);
        assert_eq!(Escape::of(false, None, false), Escape::NextMessage, "never quits");
        let mut session = Session::new();
        session.open = chat;
        assert_eq!(session.escape(false), Escape::CloseChat);
        assert!(session.open.is_none() && !session.quit, "closed, still playing");
        session.aim = Some(crate::panel::Aim::Heal { unit: 7 });
        assert_eq!(session.escape(false), Escape::CancelMode);
        assert!(session.aim.is_none() && !session.quit, "the aim dropped");
    }

    /// The keypad's speeds are the user's `dbworld` rows 43 (least 0.5, most 2.5) and 44 (step
    /// 0.5), as the speed handler reads them; time played is real time, whatever the speed.
    #[test]
    fn the_speed_range_is_the_databases() {
        let mut session = Session::new();
        session.fixed_frame = Some(20_000_000);
        let before = session.tick();
        assert_eq!(session.tick() - before, std::time::Duration::from_millis(20), "real time");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(bytes) = std::fs::read(root.join("game/data/db/dbworld.dat")) else {
            eprintln!("no game data; skipping");
            return;
        };
        let table = game::speed::SpeedTable::read(&bytes).unwrap();
        assert_eq!(table, game::speed::SpeedTable::DEFAULT, "the user's values");
    }

    /// Tab walks the chat form's four recipients in form order and round the end, Shift+Tab back
    /// (005c23eb), and does nothing with the form closed.
    #[test]
    fn tab_walks_the_chat_types() {
        let mut session = Session::new();
        let tab = [Event::KeyDown(platform::KEY_TAB)];
        session.type_text(&tab);
        assert_eq!(session.chat_kind, 0, "chat is closed");
        session.open = Some(crate::hud::CHAT_FORM);
        let mut walked = Vec::new();
        for _ in 0..4 {
            session.type_text(&tab);
            walked.push(session.chat_kind);
        }
        assert_eq!(walked, [2, 3, 1, 0], "enemies, custom, allies, all");
        session.type_text(&[Event::KeyDown(platform::KEY_SHIFT), tab[0]]);
        assert_eq!(session.chat_kind, 1, "back to the allies");
        session.type_text(&tab);
        assert_eq!(session.chat_kind, 3, "Shift stays held");
        session.type_text(&[Event::KeyUp(platform::KEY_SHIFT)]);
        session.type_text(&tab);
        assert_eq!(session.chat_kind, 1, "and on again");
        assert!(session.typing.text().is_empty(), "nothing typed");
    }

    /// Typing goes into the chat line only while chat is open, at the caret; Backspace and Delete
    /// take a character from either side of it;
    /// Return sends the line and closes the form; an empty line is not sent.
    #[test]
    fn chat_takes_typing() {
        let mut session = Session::new();
        session.type_text(&[Event::Text('x')]);
        assert!(session.typing.text().is_empty(), "nothing typed with chat closed");
        session.open = Some(crate::hud::CHAT_FORM);
        let keys = [
            Event::Text('h'),
            Event::Text('i'),
            Event::Text('!'),
            Event::KeyDown(platform::KEY_BACKSPACE),
            Event::KeyDown(platform::KEY_LEFT),
            Event::Text('o'),
        ];
        session.type_text(&keys);
        assert_eq!(session.typing.text(), ['h', 'o', 'i'], "typed at the caret");
        session.type_text(&[Event::KeyDown(platform::KEY_DELETE)]);
        assert_eq!(session.typing.text(), ['h', 'o'], "Delete takes the one after");
        session.type_text(&[Event::KeyDown(platform::KEY_RETURN)]);
        let said: Vec<&str> = session.said.entries().iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(said, ["(All) ho"], "listed as the chat shows it, with the prefix");
        assert!(session.typing.text().is_empty() && session.open.is_none(), "sent and closed");
        session.open = Some(crate::hud::CHAT_FORM);
        session.type_text(&[Event::KeyDown(platform::KEY_RETURN)]);
        assert_eq!(session.said.len(), 1, "an empty line is not sent");
    }

    /// A saved game loaded soon after the program started: the game time played is the save's
    /// own, far more than the session's clock has run, and the frames after it play the time
    /// that passes, never the time the load took; and so when the start, an earlier time, is
    /// loaded back, as a mission opens or restarts. The session's clock runs by fixed frames of
    /// 50 ms, and a load moves it on by 120 ms with no frame played, so what is played does not
    /// depend on how busy the machine is.
    #[test]
    fn a_late_save_loaded_at_once_plays_on() {
        const FRAME: std::time::Duration = std::time::Duration::from_millis(50);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut world = simulation.world().unwrap();
        let start = crate::snapshot(&world, None);
        let first = world.tick();
        for _ in 0..400 {
            world.step();
        }
        let mut session = Session::new();
        session.fixed_frame = Some(u64::try_from(FRAME.as_nanos()).unwrap());
        // A load takes its time on the session's clock, and none of it is played.
        let load = |session: &mut Session| session.fixed_played += 120_000_000;
        let frames = |session: &mut Session, world: &game::world::World<'_>| {
            let rate = u64::from(world.time_step().rate);
            let due = (u64::from(world.tick()) * 1000).div_ceil(rate);
            let taken = std::time::Duration::from_millis(due);
            for frame in 1..=3 {
                let played = session.tick();
                assert!(played >= taken, "from the world's own time");
                assert_eq!(played - taken, FRAME * frame, "the frames' time, not the load's");
            }
        };
        // As the program opens with a saved game: the very next tick is due a tick later.
        load(&mut session);
        session.start_at(&world);
        frames(&mut session, &world);
        session.start_at(&world);
        let late = world.tick();
        let mut tape = crate::tape::Tape::Off;
        crate::sim::advance(&mut world, &mut (), session.tick(), &mut tape).unwrap();
        assert_eq!(world.tick(), late + 1, "the world goes on at once");
        load(&mut session);
        session.take_up(&world);
        frames(&mut session, &world);
        // Whatever speed it was saved at: the speed is in the game time a tick covers, and the
        // ticks come at the world's rate.
        for speed in [0.5, 2.5] {
            world.set_speed(speed);
            for _ in 0..10 {
                world.step();
            }
            let (saved, at) = (crate::snapshot(&world, None), world.tick());
            game::save::load_game(&mut world, None, &start).unwrap();
            game::save::load_game(&mut world, None, &saved).unwrap();
            assert_eq!((world.tick(), world.speed()), (at, speed), "as it was saved");
            load(&mut session);
            session.take_up(&world);
            frames(&mut session, &world);
            session.take_up(&world);
            for more in 1..=3 {
                crate::sim::advance(&mut world, &mut (), session.tick(), &mut tape).unwrap();
                assert_eq!(world.tick(), at + more, "a tick a frame at speed {speed}");
            }
        }
        game::save::load_game(&mut world, None, &start).unwrap();
        assert_eq!(world.tick(), first, "back at the start");
        load(&mut session);
        session.take_up(&world);
        frames(&mut session, &world);
        // Without the clock taken up at the load, the next frame would play the load's time.
        load(&mut session);
        let before = session.played.now;
        assert_eq!(
            session.tick() - before,
            FRAME + std::time::Duration::from_millis(120),
            "the load played"
        );
    }
}

/// Where the mouse rests among the in-game panel's help strings: a control's own string (by
/// its index among the panel's), a command panel square (by slot), an upgrade button (by
/// index) or the unit portrait, whose strings are built as they show (`crate::help_text`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hover {
    Help(usize),
    Square(u8),
    Upgrade(u8),
    /// The unit portrait, and whether in its upper half.
    Portrait(bool),
}

/// Each player slot's computer interaction manager, fresh.
fn interactions() -> [game::computer::chat::Interaction; game::world::PLAYER_COUNT_MAX] {
    let made: [game::computer::chat::Interaction; game::world::PLAYER_COUNT_MAX] =
        core::array::from_fn(|p| {
            game::computer::chat::Interaction::new(u8::try_from(p).expect("a slot"))
        });
    assert_eq!(made.len(), game::world::PLAYER_COUNT_MAX, "a manager a slot");
    made
}
