//! The briefing screen's openings (form 19, "Scenario Intro Screen", `notes/interface.md` 5.2):
//! the intro screen's manager's flags (`EEUISCIFormManager` `+0xa1`, `+0xa4`), which say how the
//! form was opened and so whether Start shows, whether the opening plays the movie and its sound
//! or shows the Briefing page, and whether that page scrolls to its end; the scroll of its text;
//! and, beside it, the options form's opening: the buttons it hides by who runs the server and
//! whether the game is over the network, and Pause Game's caption.

use crate::session::Session;

/// The briefing's state between frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Briefing {
    /// The manager's `+0xa1`: the options form's Game Briefing opened it over the running game
    /// (`ShowSCIFormAndPauseGame_00662f64`), which hides Start (`EEUIESIEOpen::ProcessEvent`
    /// 005d73f9 shows its form index 5 only while the flag is clear).
    pub in_game: bool,
    /// The scenario's first showing, before play: the campaign screen's Start Game opens the
    /// form with the manager's flags clear (`EEUISCIFormManager::Clear` 005d6860) before the
    /// scenario loads, so game time waits for Start **[port: the port builds the world first
    /// and holds its time]**.
    pub before_play: bool,
    /// The manager's `+0xa4`: the Briefing page's next showing scrolls its text to the end
    /// (`EEUIESIEBriefing::ProcessEvent` 005d6dd5 sets the slider to the lines less one, which
    /// the slider clamps to its range, and clears the flag).
    pub to_end: bool,
    /// The text's lines, the page that shows and the first line shown.
    pub lines: view::controls::ListBox,
    /// A press held on the text's scroll bar.
    pub scrolling: view::scroll::Scrolling,
    /// Where the mouse was last seen over the form.
    pub mouse: (i32, i32),
    /// When the top bar's briefing button and the large alert began to blink, in the session's
    /// milliseconds (the main game form's `+0x5e2`, `FUN_005d6cfe`).
    pub blinking: Option<u64>,
    /// A trigger has just changed a page: its sound ([`PAGE_SOUND`]) is due.
    pub sounding: bool,
}

impl Default for Briefing {
    fn default() -> Briefing {
        Briefing {
            in_game: false,
            before_play: false,
            to_end: false,
            lines: view::controls::ListBox::new(0, 1),
            scrolling: view::scroll::Scrolling::default(),
            mouse: (0, 0),
            blinking: None,
            sounding: false,
        }
    }
}

/// The sound a trigger's change to the briefing plays (`EESMEffect::Execute` 005ad29b).
pub const PAGE_SOUND: u16 = 0x1b7;

impl Briefing {
    /// A trigger changed one of the pages: the button and the alert blink until the form
    /// closes (`FUN_005d6cfe(1)`), and the sound is due.
    pub fn changed(&mut self, now: u64) {
        (self.blinking, self.sounding) = (self.blinking.or(Some(now)), true);
        assert!(self.blinking.is_some_and(|since| since <= now), "blinking by now");
        assert!(self.sounding, "heard");
    }

    /// The buttons' opacity now, while they blink; their records' half period is the
    /// civilization buttons', 500 ms.
    pub fn blink(&self, now: u64) -> Option<f32> {
        let elapsed = now.saturating_sub(self.blinking?);
        let opacity = crate::hud::blink_opacity_over(elapsed, crate::hud::CIV_BLINK_MS);
        assert!((0.0..=1.0).contains(&opacity), "an opacity");
        Some(opacity)
    }
}

/// Whether the scenario has anything to brief (`EEUISCIFormManager::HasMedia` 005d6cc1): one
/// of its three texts (the briefing, the history and the hints, the manager's `+0x68`, `+0x2c`
/// and `+0x18`), or its map picture, movie or sound opens.
pub fn has_media(story: &crate::sim::Story) -> bool {
    let texts = story.pages.iter().any(|p| !p.is_empty());
    let media = story.map.is_some() || story.movie || story.sound.is_some();
    assert!(story.pages.len() == 3, "three texts");
    texts || media
}

/// The options form's Game Briefing (the event of vtable 00830f44, `ShowSCIFormAndPauseGame_
/// 00662f64`) and, over the game, the top bar's briefing button and its large alert (events 122
/// and 212, of vtable 008353f8 with the same `ProcessEvent` 00649ad5): only on the server of a
/// game that is not a multiplayer session, and only when
/// the scenario has something to brief, the manager's `+0xa2` cleared and `+0xa1` set, the
/// server paused and the form opened. Over the network, or with nothing to brief, the options
/// form stays as it is. Whether it opened.
pub fn open_in_game(session: &mut Session) -> bool {
    if !runs_server(session) || multiplayer(session) || !has_media(&session.story) {
        return false;
    }
    session.briefing.in_game = true;
    session.briefing.before_play = false;
    open(session);
    assert!(session.open == Some(crate::hud::BRIEFING_FORM), "the briefing opens");
    assert!(session.briefing.to_end, "and its Briefing page will scroll to the end");
    true
}

/// The scenario's first showing before play, as the campaign screen's Start Game opens the form
/// (`EEUIECSSEStartScenario` 005c1f05): the manager's flags clear, so the opening plays the
/// movie and its sound and Start shows. A scenario with nothing to brief skips the form (the
/// opening posts the event of vtable 00831168 at once). Whether it opened.
pub fn open_before_play(session: &mut Session) -> bool {
    if !has_media(&session.story) {
        return false;
    }
    session.briefing.in_game = false;
    session.briefing.before_play = true;
    open(session);
    assert!(session.open == Some(crate::hud::BRIEFING_FORM), "the briefing opens");
    assert!(!session.briefing.to_end, "the first showing starts at the top");
    true
}

/// The form's opening (`EEUIESIEOpen::ProcessEvent` 005d73f9): with `+0xa1` clear it posts the
/// Movie event (the movie, then the sound and the Briefing page: `crate::session::Session::
/// button`'s Movie, which plays nothing when neither opened); with it set, the Briefing event,
/// scrolled to the end (`+0xa4`).
fn open(session: &mut Session) {
    session.open = Some(crate::hud::BRIEFING_FORM);
    session.page = 0;
    session.briefing.lines = view::controls::ListBox::new(0, 1);
    session.briefing.scrolling = view::scroll::Scrolling::default();
    if session.briefing.in_game {
        session.briefing.to_end = true;
        // A Movie the first showing asked for and nothing took is not the Briefing event's.
        session.briefing_asked = false;
    } else {
        session.briefing.to_end = false;
        session.briefing_asked = session.story.movie || session.story.sound.is_some();
    }
    assert_eq!(session.page, 0, "the Briefing page");
    assert!(!session.briefing.in_game || !session.briefing_asked, "in game, no movie");
}

/// The form closes (Start, Back; the close at 005d6efe clears `+0xa1` and `+0xa2` and stops
/// the buttons' blinking): the game goes on.
pub fn close(session: &mut Session) {
    session.briefing.in_game = false;
    session.briefing.before_play = false;
    session.briefing.to_end = false;
    session.briefing.blinking = None;
    assert!(!session.briefing.before_play, "play begins");
    assert!(!session.briefing.in_game, "cleared");
}

/// Where the briefing's Back leaves for before play (`EEUIESIEBack::ProcessEvent` 005d6d55 with
/// `+0xa1` and `+0xa2` clear): back to the menus, the campaign's play campaign form or the
/// scenario screen (`crate::game_flow::after_briefing_back`), for a game the menus started and
/// go back to. `None` over the game, and for a game started otherwise, where Back starts it
/// **[port]**.
pub fn back_before_play(session: &Session) -> Option<crate::game_flow::Menu> {
    let briefing = &session.briefing;
    if !briefing.before_play || briefing.in_game || session.flow_source.is_none() {
        return None;
    }
    let campaign = session.flow_source == Some(crate::game_flow::Source::Campaign);
    let menu = crate::game_flow::after_briefing_back(campaign);
    assert!(session.flow_source.is_some(), "the menus started the game");
    assert!(!briefing.in_game, "before play, not over the game");
    Some(menu)
}

/// Whether game time waits: while the first showing is open, before play, and while the
/// options form's Game Briefing holds the game (`ShowSCIFormAndPauseGame_00662f64` pauses the
/// server, which only the main game form's return unpauses, `EEUIFMainGame::Activate` 0064dcbf).
pub fn holds_time(session: &Session) -> bool {
    let briefing = &session.briefing;
    let held = (briefing.before_play || briefing.in_game)
        && session.open == Some(crate::hud::BRIEFING_FORM)
        // Over the network its server pauses (`crate::network_pause`).
        && session.network.is_none();
    assert!(!(briefing.before_play && briefing.in_game), "one opening at a time");
    assert!(!held || session.network.is_none(), "only a game played alone");
    held
}

/// The briefing's buttons its opening hides (`EEUIESIEOpen::ProcessEvent` 005d73f9): Map
/// unless the map picture opened, Movie unless the movie or the sound did, and Start when the
/// options form opened it over the game (`+0xa1`).
pub fn hidden(story: &crate::sim::Story, briefing: &Briefing) -> Vec<u32> {
    let mut hidden = Vec::with_capacity(3);
    if story.map.is_none() {
        hidden.push(crate::hud::BRIEFING_MAP);
    }
    if !story.movie && story.sound.is_none() {
        hidden.push(crate::hud::BRIEFING_MOVIE);
    }
    if briefing.in_game {
        hidden.push(crate::hud::BRIEFING_START);
    }
    assert!(hidden.len() <= 3, "three buttons at most");
    assert_eq!(hidden.contains(&crate::hud::BRIEFING_START), briefing.in_game, "Start");
    hidden
}

/// The briefing page's text scrolls: its lines and page from the form's text area, the end
/// when the opening asked for it (`+0xa4`), then the wheel and the bar.
pub fn scroll(form: &crate::hud::Hud, events: &[platform::Event], now: u64, session: &mut Session) {
    if session.open != Some(crate::hud::BRIEFING_FORM) || session.page >= crate::hud::MAP_PAGE {
        return;
    }
    for event in events {
        if let platform::Event::MouseMoved { x, y }
        | platform::Event::MouseDown { x, y, .. }
        | platform::Event::MouseUp { x, y, .. } = *event
        {
            session.briefing.mouse = (x, y);
        }
    }
    let size = crate::display::frame();
    let text = &session.story.pages[session.page];
    let Some((count, page)) = form.text_area_lines(text, size) else { return };
    let top = session.briefing.lines.top();
    let mut lines = view::controls::ListBox::new(count, page);
    lines.set_top(top);
    if std::mem::take(&mut session.briefing.to_end) {
        lines.set_top(count.saturating_sub(1));
    }
    let briefing = &mut session.briefing;
    let input = (events, briefing.mouse, now);
    form.scroll_text_area(text, input, (&mut lines, &mut briefing.scrolling), size);
    briefing.lines = lines;
    assert!(briefing.lines.top() <= briefing.lines.range(), "within the scroll");
    assert!(!briefing.to_end, "the end asked once");
}

/// Whether this peer runs the game's server (the communications object's slot 4): alone, the
/// host, or a game over the original's protocol this peer hosts.
pub fn runs_server(session: &Session) -> bool {
    session.network.as_ref().is_none_or(crate::won::peer::Peer::runs_server)
}

/// The options form's Play Scenario button ("IGO Play Scenario Button", form index 6).
pub const PLAY_SCENARIO: u32 = 2977;

/// Whether the options form's Load Scenario button leaves the game for the scenario screen
/// (`EEUIEMGOELoadScenario::ProcessEvent` 005d0937, its second run: the first posts the event
/// again, `FUN_00661cf8`, so one click runs it twice): only on the server, with players, in a
/// game that is not a multiplayer session. The editor's own test game stays where it is, since
/// its window is the editor's.
pub fn load_scenario_leaves(session: &Session) -> bool {
    let leaves = runs_server(session) && !multiplayer(session) && !session.from_editor;
    assert!(!leaves || !multiplayer(session), "never with others in the game");
    leaves
}

/// Whether the game is a multiplayer session (the communications object's `+0x2e`,
/// `NESynchronousCommunications::GetIsMultiplayerSession`): more than one person plays it
/// (`EEMStartLoading::Execute` 004bee57, `RestartGame` 004c45bd). A game one person hosts over
/// the network is not one.
pub fn multiplayer(session: &Session) -> bool {
    session.network.as_ref().is_some_and(crate::won::peer::Peer::multiplayer)
}

/// The options form's controls its opening hides (`EEUIEMGOEOpenOptionsScreen::ProcessEvent`
/// 005d0bbf): Save Game (form index 7) unless this peer runs the server (the communications
/// object's slot 4), and in a multiplayer session Restart Game, Play Saved Game and Play
/// Scenario (indexes 3, 5 and 6). Resign (index 1) hides for a player who is out or in a
/// scenario's game. Pause Game (index 2) shows on every peer; only its caption
/// follows the person's pause ([`pause_caption`]).
pub fn options_hidden(session: &Session) -> Vec<u32> {
    let mut hidden = Vec::with_capacity(5);
    // Resign (form index 1) hides for a player who is out (`EEPlayer+0x467`) or in a
    // scenario's game (`DAT_00918819`, `game::scenario_game`; 005d0bbf at its end).
    if session.person_out || session.scenario_game {
        hidden.push(crate::hud::RESIGN);
    }
    if !runs_server(session) {
        hidden.push(crate::hud::SAVE_GAME);
    }
    if multiplayer(session) {
        hidden.extend([crate::hud::RESTART_GAME, crate::hud::PLAY_SAVED_GAME, PLAY_SCENARIO]);
    }
    assert!(hidden.len() <= 5, "five buttons at most");
    assert!(!hidden.contains(&crate::hud::PAUSE), "Pause Game always shows");
    hidden
}

/// The caption Pause Game shows: string 0x77ca while the person's pause flag (`DAT_00918ea2`) is
/// set, as the options form's opening sets it (005d0bf3..005d0c2d), else its record's.
pub fn pause_caption(session: &Session, strings: Option<&[u8]>) -> Option<(u32, String)> {
    if !session.paused {
        return None;
    }
    let text = crate::message_box::string(strings, PAUSED_CAPTION);
    assert!(text.len() < 256, "a caption");
    Some((crate::hud::PAUSE, text)).filter(|(_, t)| !t.is_empty())
}

/// Pause Game's caption while the person paused (`Language.dll`).
pub const PAUSED_CAPTION: u32 = 0x77ca;

/// Exit's caption "Return to Editor" (0x7a19) in a game the scenario editor started, as the
/// options form's opening sets it when the manager's `+0x13c` is set (005d0bbf), which also binds
/// the button to `EEUIEMGOEReturnToEditor` (005d0661): it asks 0x273e, not Exit's 0x273b.
pub const EDITOR_CAPTION: u32 = 0x7a19;

/// The caption Exit shows: [`EDITOR_CAPTION`] in a game started from the editor, else its
/// record's.
pub fn exit_caption(session: &Session, strings: Option<&[u8]>) -> Option<(u32, String)> {
    if !session.from_editor {
        return None;
    }
    let text = crate::message_box::string(strings, EDITOR_CAPTION);
    assert!(text.len() < 256, "a caption");
    Some((crate::hud::EXIT, text)).filter(|(_, t)| !t.is_empty())
}

/// The tool tip Exit shows in a game started from the editor: its question's string, which
/// 005d0bbf puts in the control's help slot (`+0x8c`).
pub const EDITOR_TIP: u32 = 0x273e;
const _: () = assert!(EDITOR_TIP != EDITOR_CAPTION, "a tip apart from the caption");

/// Exit's tool tip in a game started from the editor; none leaves its record's.
pub fn exit_tip(session: &Session, strings: Option<&[u8]>) -> Option<(u32, String)> {
    if !session.from_editor {
        return None;
    }
    let text = crate::message_box::string(strings, EDITOR_TIP);
    Some((crate::hud::EXIT, text)).filter(|(_, t)| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use crate::hud::{BRIEFING_FORM, BRIEFING_MAP, BRIEFING_MOVIE, BRIEFING_START, PAUSE};

    fn story() -> crate::sim::Story {
        let mut story = crate::sim::Story::default();
        story.pages[0] = "Take the bridge.".to_owned();
        story.sound = Some("British11_Introduction".to_owned());
        story
    }

    /// The options form's Game Briefing opens the form only with something to brief, with
    /// Start hidden and the Briefing page asked to scroll to its end; no movie plays
    /// (`ShowSCIFormAndPauseGame_00662f64`, `EEUIESIEOpen::ProcessEvent` 005d73f9).
    #[test]
    fn the_options_briefing_hides_start_and_scrolls_to_the_end() {
        let mut session = crate::session::Session::new();
        assert!(!super::open_in_game(&mut session), "nothing to brief");
        assert_eq!(session.open, None);
        session.story = story();
        assert!(super::open_in_game(&mut session));
        assert_eq!(session.open, Some(BRIEFING_FORM));
        assert!(session.briefing.to_end && !session.briefing_asked);
        assert!(super::holds_time(&session), "the server paused");
        let hidden = super::hidden(&session.story, &session.briefing);
        assert_eq!(hidden, [BRIEFING_MAP, BRIEFING_START], "Movie shows for the sound");
        super::close(&mut session);
        assert!(!super::hidden(&session.story, &session.briefing).contains(&BRIEFING_START));
    }

    /// A trigger's change to a page blinks the briefing button and its alert and sounds once,
    /// until the form closes (`FUN_005d6cfe`, 005d6efe); the top bar's press opens the form.
    #[test]
    fn a_changed_page_blinks_until_it_is_read() {
        let mut session = crate::session::Session::new();
        session.story = story();
        assert_eq!(session.briefing.blink(0), None, "nothing new");
        session.briefing.changed(100);
        session.briefing.changed(350);
        assert_eq!(session.briefing.blinking, Some(100), "on from the first");
        assert!(session.briefing.sounding, "its sound is due");
        assert!(session.briefing.blink(350).is_some_and(|o| o > 0.0 && o < 1.0));
        assert!(super::open_in_game(&mut session));
        assert!(session.briefing.blinking.is_some(), "until it closes");
        super::close(&mut session);
        assert_eq!(session.briefing.blink(900), None, "read");
    }

    /// The options form's Load Scenario button leaves a game played alone for the scenario
    /// screen and does nothing in the editor's test game (`005d0937`).
    #[test]
    fn load_scenario_leaves_a_single_player_game_for_the_scenario_screen() {
        let mut session = crate::session::Session::new();
        session.open = Some(crate::hud::OPTIONS_FORM);
        session.button(super::PLAY_SCENARIO);
        assert!(session.quit, "the game ends");
        assert_eq!(session.leave_to, Some(crate::game_flow::Menu::Scenarios));
        assert_eq!(session.open, None);
        let mut test_play = crate::session::Session::new();
        test_play.from_editor = true;
        test_play.button(super::PLAY_SCENARIO);
        assert!(!test_play.quit && test_play.leave_to.is_none(), "the editor stays");
    }

    /// The first showing plays the sound (the Movie event), keeps Start, and holds game time
    /// until it closes.
    #[test]
    fn the_first_showing_plays_the_sound_and_holds_time() {
        let mut session = crate::session::Session::new();
        assert!(!super::open_before_play(&mut session), "nothing to brief, no form");
        session.story = story();
        assert!(super::open_before_play(&mut session));
        assert!(session.briefing_asked && !session.briefing.to_end);
        assert!(super::holds_time(&session));
        assert!(!super::hidden(&session.story, &session.briefing).contains(&BRIEFING_MOVIE));
        session.button(BRIEFING_START);
        assert_eq!(session.open, None);
        assert!(!super::holds_time(&session) && !session.briefing.before_play);
    }

    /// Alone the person runs the server of a game that is not a multiplayer session, so the
    /// options form hides nothing; Pause Game's caption turns to string 0x77ca only while the
    /// person's pause is set.
    #[test]
    fn alone_the_options_form_hides_nothing() {
        let mut session = crate::session::Session::new();
        assert!(super::runs_server(&session) && !super::multiplayer(&session));
        assert!(super::options_hidden(&session).is_empty());
        assert_eq!(super::pause_caption(&session, None), None);
        session.paused = true;
        assert_eq!(super::pause_caption(&session, None), None, "no string table, no caption");
        assert!(!super::options_hidden(&session).contains(&PAUSE));
    }

    /// Resign hides only for a player who is out or in a scenario's game
    /// (`DAT_00918819`), as the options form's opening ends (005d0bbf), not in every game.
    #[test]
    fn resign_hides_for_a_player_who_is_out_or_in_a_scenario() {
        let mut session = crate::session::Session::new();
        assert!(!super::options_hidden(&session).contains(&crate::hud::RESIGN));
        session.person_out = true;
        assert!(super::options_hidden(&session).contains(&crate::hud::RESIGN));
        session.person_out = false;
        session.scenario_game = true;
        assert!(super::options_hidden(&session).contains(&crate::hud::RESIGN));
    }

    /// Exit says "Return to Editor" (string 0x7a19 of the language file) only in a game the
    /// editor started; without the strings, or in a plain game, it keeps its record's caption.
    #[test]
    fn exit_returns_to_the_editor_in_a_test_play() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let strings = crate::hud::language(&root);
        let mut session = crate::session::Session::new();
        assert_eq!(super::exit_caption(&session, strings.as_deref()), None, "a plain game");
        session.from_editor = true;
        assert_eq!(super::exit_caption(&session, None), None, "no string table, no caption");
        let Some(strings) = strings else {
            eprintln!("no game data; skipping");
            return;
        };
        let (control, text) = super::exit_caption(&session, Some(&strings)).expect("a caption");
        assert_eq!(control, crate::hud::EXIT);
        assert!(text.to_lowercase().contains("editor"), "{text}");
        let (control, tip) = super::exit_tip(&session, Some(&strings)).expect("a tip");
        assert_eq!(control, crate::hud::EXIT);
        assert!(tip != text && tip.to_lowercase().contains("editor"), "{tip}");
        session.from_editor = false;
        assert_eq!(super::exit_tip(&session, Some(&strings)), None, "Exit's own tip");
    }

    /// A xorshift64* generator: one seed, one sequence.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn below(&mut self, limit: u64) -> u64 {
            (self.next() >> 20) % limit
        }
    }

    /// Any order of the briefing's openings and closes, with and without something to brief,
    /// keeps its rules: one opening at a time, game time held only while the form is open, and
    /// Start hidden only for the options form's opening.
    #[test]
    fn random_openings_keep_the_rules() {
        let mut rng = Rng(0xb71e_0001);
        let mut session = crate::session::Session::new();
        for _ in 0..2000 {
            session.story = if rng.below(2) == 0 { story() } else { crate::sim::Story::default() };
            match rng.below(5) {
                0 => _ = super::open_in_game(&mut session),
                1 => _ = super::open_before_play(&mut session),
                2 => super::close(&mut session),
                3 => session.button(BRIEFING_START),
                _ => session.open = None,
            }
            let held = super::holds_time(&session);
            assert!(!held || session.open == Some(BRIEFING_FORM));
            let hidden = super::hidden(&session.story, &session.briefing);
            assert_eq!(hidden.contains(&BRIEFING_START), session.briefing.in_game);
            assert!(super::options_hidden(&session).is_empty(), "alone, nothing hidden");
        }
    }

    /// With only a map or a movie to show (no text) there is still something to brief; with
    /// nothing at all there is not.
    #[test]
    fn media_alone_is_something_to_brief() {
        let mut story = crate::sim::Story::default();
        assert!(!super::has_media(&story));
        story.movie = true;
        assert!(super::has_media(&story));
        story.movie = false;
        story.pages[2] = "hints".to_owned();
        assert!(super::has_media(&story), "a hint text alone");
    }
}
