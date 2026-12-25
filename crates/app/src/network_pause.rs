//! Stopping a game as the original does (`notes/interface.md` 9.3): only the peer running the
//! server pauses (`NESynchronousServer::PauseGame`, sent to everyone and waited for), on the
//! person's F3 or Pause Game, at the game's end, and, while one person plays, as an in-game
//! screen opens; the main game form's return unpauses unless the person paused; and "GAME
//! PAUSED" shows while the communications object says the game stands paused, on every peer.
//!
//! A game the port plays alone keeps the session's own pauses, the person's
//! (`Session::paused`) and an open screen's ([`Watch::screen`]), which the original's
//! single-player server answers at once.

use crate::session::Session;

/// The in-game screens whose opening pauses a running game one person plays
/// (`PauseNetworkGameForDialog_0052f7f6`, which pauses only while the communications object's
/// `+0x2e`, "more than one player", is clear, 0052f815): the options form (`EEUIEMGOEOpenOptionsScreen::
/// ProcessEvent` 005d0bbf), the save screen (`EEUIESLSaveScreen::ProcessEvent` 005d663f), the
/// load screen (`EEUIESLLoadScreen::ProcessEvent` 005d6427), the Game Settings screen
/// (`EEUIEGSEInGameOpen::ProcessEvent` 005c66f6), the Civilization Builder (00668d2d), the
/// predefined civilizations (`EEUIEPDCSFormOpen::ProcessEvent` 005d54e7) and the chat log
/// (`EEUIECLEOpenChatLog::ProcessEvent` 005c2e1a). The load screen does not open at all while
/// several people play (005d6427 tests `+0x2e` first). The save screen opens without that test
/// and pauses whoever plays ([`pauses_everyone`]).
pub const PAUSING_FORMS: [i32; 7] = [
    crate::hud::OPTIONS_FORM,
    crate::saves::SAVE_FORM,
    crate::saves::LOAD_FORM,
    crate::menus::SETTINGS_FORM,
    crate::civ_builder::BUILDER_FORM,
    crate::predefined_civ::FORM,
    crate::hud::CHAT_LOG_FORM,
];

/// Whether `form` opening now pauses: [`PAUSING_FORMS`], and the scenario's briefing opened over
/// the game (`ShowSCIFormAndPauseGame` 00662f64), not the one before play.
fn pauses(session: &Session, form: i32) -> bool {
    let briefing = form == crate::hud::BRIEFING_FORM && session.briefing.in_game;
    let pauses = briefing || PAUSING_FORMS.contains(&form);
    assert!(!pauses || form != crate::hud::CHAT_FORM, "the chat line never");
    assert!(!briefing || !session.briefing.before_play, "one opening at a time");
    pauses
}

/// Whether `form` pauses a game several people play too: the save screen alone, which pauses its
/// server unless it stands paused already and never asks how many play
/// (`EEUIESLSaveScreen::ProcessEvent` 005d663f calls `NESynchronousServer::PauseGame` itself).
/// The options form offers Save Game to the server with several people (005d0bbf: index 7 asks
/// only slot 4), so a host who saves stops everyone's game until the screen closes.
fn pauses_everyone(form: i32) -> bool {
    let everyone = form == crate::saves::SAVE_FORM;
    assert!(!everyone || PAUSING_FORMS.contains(&form), "a form that pauses");
    everyone
}

/// What the pause remembers between frames: the form open at the last frame, to see one open
/// or the main game form return, and whether the game's end has paused the server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Watch {
    form_before: Option<i32>,
    end_paused: bool,
    /// An open screen pauses a game played alone.
    pub screen: bool,
    /// An open screen asked the server to pause, which takes a tick and everyone's answers: a
    /// screen closed before that still ends the pause once it stands **[port]**.
    pub asked: bool,
}

/// The person's pause, F3 (the action of vtable 00830e94, whose `Execute` 004064f1 runs only on
/// the server with players) and the options form's Pause Game: with the person's flag
/// (`DAT_00918ea2`) set it unpauses and clears it, else pauses and sets it. A joiner of a game
/// over the original's protocol asks its host instead (0x39), as NeoEE's client does **[port:
/// the 1.13 client's F3 does nothing]**; a joiner of the port's own protocol cannot pause.
pub fn toggle(session: &mut Session) {
    let before = session.paused;
    match session.network.as_mut() {
        None => {
            session.paused = !session.paused;
            // Unpausing unpauses the server, whatever paused it: the game goes on under the form.
            session.pause_watch.screen &= session.paused;
        }
        Some(peer) if peer.hosts_pause() => {
            peer.set_paused(!before);
            session.paused = !before;
        }
        Some(peer) => _ = peer.request_pause(),
    }
    assert!(session.network.as_ref().is_none_or(|p| p.hosts_pause()) || session.paused == before);
    assert!(session.network.is_some() || session.paused != before, "alone, it flips");
}

/// Once a frame, before the ticks: an in-game screen opening pauses a running game one person
/// plays and has not paused (`PauseNetworkGameForDialog_0052f7f6`: only on the server, only
/// while not paused); the main game form coming back unpauses unless the person paused
/// (`EEUIFMainGame::Activate` 0064dcbf); the game's end pauses once
/// (`EEPhysics::EndGame_00545d2a`). `over` is whether the world has decided the game.
pub fn frame(session: &mut Session, over: bool) {
    let open = session.open;
    let before = std::mem::replace(&mut session.pause_watch.form_before, open);
    let person = session.paused;
    let opened = open != before && open.is_some_and(|f| pauses(session, f));
    if opened && before.is_none() {
        // The main game form drops its mode as another form covers it (`Deactivate` 0064e113).
        (session.aim, session.wall.start, session.flaring) = (None, None, false);
    }
    let Some(peer) = session.network.as_mut() else {
        // The decided game stands still already, under its result.
        session.pause_watch.screen |= opened && !person && !over;
        session.pause_watch.screen &= open.is_some();
        assert!(open.is_some() || !session.pause_watch.screen, "the game's form unpauses");
        return;
    };
    if !peer.hosts_pause() {
        return;
    }
    match (before, open) {
        (_, Some(form))
            if opened && !peer.paused() && (!peer.multiplayer() || pauses_everyone(form)) =>
        {
            peer.set_paused(true);
            session.pause_watch.asked = true;
        }
        (before, None) if peer.paused() => {
            if !person && (before.is_some() || session.pause_watch.asked) {
                peer.set_paused(false);
            }
            session.pause_watch.asked = false;
        }
        _ => {}
    }
    if over && !session.pause_watch.end_paused {
        session.pause_watch.end_paused = true;
        peer.set_paused(true);
    }
    assert_eq!(session.pause_watch.form_before, open, "remembered");
    assert!(!over || session.pause_watch.end_paused, "the end pauses once");
}

/// Whether "GAME PAUSED" shows: over the network, while the communications object says the
/// game stands paused (`FUN_0064fd4e` reads its `+0x2d`); alone, while the person or an open
/// screen paused it.
pub fn shown(session: &Session) -> bool {
    let shown = match session.network.as_ref() {
        Some(peer) => peer.paused(),
        None => session.paused || session.pause_watch.screen,
    };
    assert!(shown || !session.paused || session.network.is_some(), "the person's pause shows");
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alone, F3 and Pause Game flip the session's pause and "GAME PAUSED" follows it; the
    /// frame's watch does nothing without a network.
    #[test]
    fn alone_the_person_pauses() {
        let mut session = Session::new();
        toggle(&mut session);
        assert!(session.paused && shown(&session));
        session.open = Some(crate::hud::OPTIONS_FORM);
        frame(&mut session, false);
        session.open = None;
        frame(&mut session, false);
        assert!(session.paused, "the form's return leaves the person's pause");
        toggle(&mut session);
        assert!(!session.paused && !shown(&session));
    }

    /// A game played alone stands still while an in-game screen is open and goes on when the
    /// game's own form returns (0052f7f6, 0064dcbf), unless the person paused it meanwhile; the
    /// chat line does not stop it, nor does a screen over a decided game.
    #[test]
    fn a_screen_pauses_a_game_played_alone() {
        let mut session = Session::new();
        session.fixed_frame = Some(20_000_000);
        for (form, stops) in [(crate::hud::OPTIONS_FORM, true), (crate::hud::CHAT_FORM, false)] {
            session.open = Some(form);
            frame(&mut session, false);
            assert_eq!(shown(&session), stops, "form {form}");
            let before = session.tick();
            assert_eq!(session.tick() == before, stops, "time under form {form}");
            session.open = None;
            frame(&mut session, false);
            assert!(!shown(&session), "the game goes on");
        }
        session.open = Some(crate::hud::OPTIONS_FORM);
        frame(&mut session, false);
        toggle(&mut session);
        session.open = None;
        frame(&mut session, false);
        assert!(shown(&session), "the person's own pause stays");
        toggle(&mut session);
        session.open = Some(crate::hud::OPTIONS_FORM);
        frame(&mut session, true);
        assert!(!shown(&session), "a decided game shows its result");
    }

    /// Unpausing under a screen starts the game again beneath it, and a screen opened from
    /// another pauses it once more; the chat log pauses as the other screens do.
    #[test]
    fn unpausing_under_a_screen_goes_on() {
        let mut session = Session::new();
        session.open = Some(crate::hud::OPTIONS_FORM);
        frame(&mut session, false);
        toggle(&mut session);
        assert!(session.paused && shown(&session));
        toggle(&mut session);
        assert!(!shown(&session), "unpaused under the options form");
        frame(&mut session, false);
        assert!(!shown(&session), "until a screen opens");
        session.open = Some(crate::saves::SAVE_FORM);
        frame(&mut session, false);
        assert!(shown(&session), "the save screen pauses again");
        session.open = None;
        frame(&mut session, false);
        session.open = Some(crate::hud::CHAT_LOG_FORM);
        frame(&mut session, false);
        assert!(shown(&session), "the chat log pauses");
    }

    /// The pausing forms are the options form and the in-game save and load screens.
    #[test]
    fn the_options_save_and_load_screens_pause() {
        assert!(PAUSING_FORMS.contains(&28) && PAUSING_FORMS.contains(&3));
        assert!(PAUSING_FORMS.contains(&4));
        assert!(!PAUSING_FORMS.contains(&crate::hud::CHAT_FORM), "chat does not");
    }
}
