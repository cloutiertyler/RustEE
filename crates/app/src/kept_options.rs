//! What the original changes among its options while it runs, with no settings screen
//! (`notes/options.md` 5), and what of it one run of this program hands the next:
//!
//! - **The camera's zoom mode.** The original's camera keeps it (`+0xf4`) through every game of a
//!   run: only a cinematic's mode 3 becomes the normal one as a game starts (0051e3fa), and the
//!   run itself starts in the normal one (0051cb92). Here each game is a new run of the program,
//!   so the mode is handed over in its environment **[port]**.
//! - **`ZoomStyle`** (`009193c4`): the mode F2 last chose (0064a284), which the camera takes as the
//!   scenario editor closes (0058e27a) and nothing else reads.
//! - **`Last Open Post Game Stats Page`** (`00919440`): the summary's tab (`crate::summary`).
//!
//! The original writes its options with the next save of them all; the port writes each at once
//! **[port]**, over the file as it stands. A run with no window, and a test, writes nothing.

use std::cell::Cell;
use view::scene::ZoomMode;

/// The options' names.
pub const ZOOM_STYLE: &str = "ZoomStyle";
pub const SUMMARY_TAB: &str = "Last Open Post Game Stats Page";
/// The most options one frame changes.
const KEPT_MAX: usize = 64;
/// The environment's name for the zoom mode a run starts in.
const ZOOM_VARIABLE: &str = "RUSTEE_ZOOM_MODE";

thread_local! {
    /// This run's zoom mode (`00918dc4`), once asked for. The interface runs on one thread, and
    /// each test on its own.
    static ZOOM: Cell<Option<ZoomMode>> = const { Cell::new(None) };
}

/// The mode the original counts as `number` (0 normal, 1 epic, 2 isometric); any other is the
/// normal one, as F2 steps on from it (0064a20d).
fn mode_of(number: u32) -> ZoomMode {
    let mode = match number {
        1 => ZoomMode::Epic,
        2 => ZoomMode::Isometric,
        _ => ZoomMode::Normal,
    };
    assert!(number > 2 || number_of(mode) == number, "there and back");
    mode
}

/// `mode` as the original counts it.
fn number_of(mode: ZoomMode) -> u32 {
    let number = match mode {
        ZoomMode::Normal => 0,
        ZoomMode::Epic => 1,
        ZoomMode::Isometric => 2,
    };
    assert!(number < 3, "one of three");
    number
}

/// The zoom mode a game of this run starts in.
pub fn zoom_mode() -> ZoomMode {
    let mode = ZOOM.with(Cell::get).unwrap_or_else(|| {
        let handed = std::env::var(ZOOM_VARIABLE).ok();
        mode_of(handed.and_then(|text| text.parse().ok()).unwrap_or(0))
    });
    ZOOM.with(|zoom| zoom.set(Some(mode)));
    assert_eq!(ZOOM.with(Cell::get), Some(mode), "kept");
    mode
}

/// Keeps `mode` for the games to come, in this run and those it starts.
pub fn set_zoom_mode(mode: ZoomMode) {
    ZOOM.with(|zoom| zoom.set(Some(mode)));
    assert_eq!(zoom_mode(), mode, "the run's");
}

/// Hands this run's zoom mode to the run `command` starts.
pub fn hand_on(command: &mut std::process::Command) {
    command.env(ZOOM_VARIABLE, number_of(zoom_mode()).to_string());
    assert!(command.get_envs().any(|(name, _)| name == ZOOM_VARIABLE), "handed");
}

/// F2 chose `mode` in a game: the run's from now on, and the option.
pub fn zoom_chosen(session: &mut crate::session::Session, mode: ZoomMode) {
    set_zoom_mode(mode);
    note(session, ZOOM_STYLE, number_of(mode));
    assert_eq!(session.options.extra.number(ZOOM_STYLE), number_of(mode), "F2's");
    assert_eq!(zoom_mode(), mode, "the camera's");
}

/// Changes the option `name` of the game's own copy and notes it for [`write_noted`].
pub fn note(session: &mut crate::session::Session, name: &'static str, value: u32) {
    session.options.extra.set_number(name, value);
    session.kept.retain(|(kept, _)| *kept != name);
    session.kept.push((name, value));
    assert!(session.kept.len() < KEPT_MAX, "an option once");
    assert_eq!(session.options.extra.number(name), value, "in force");
}

/// Writes what a frame noted to the options' file under `here`.
pub fn write_noted(here: &std::path::Path, headless: bool, session: &mut crate::session::Session) {
    if session.kept.is_empty() {
        return;
    }
    let noted = std::mem::take(&mut session.kept);
    write((here, headless), &noted);
    assert!(session.kept.is_empty(), "written once");
    assert!(!noted.is_empty(), "something was noted");
}

/// Writes `values` over the options in the file under `here`, leaving the rest as they stand.
fn write((here, headless): (&std::path::Path, bool), values: &[(&'static str, u32)]) {
    assert!(!values.is_empty() && values.len() < KEPT_MAX, "something to write");
    if headless || cfg!(test) {
        return;
    }
    let mut options = crate::preferences::Preferences::load(here);
    for (name, value) in values {
        options.extra.set_number(name, *value);
    }
    assert!(values.iter().all(|(name, value)| options.extra.number(name) == *value), "all set");
    if let Err(error) = options.save(here) {
        eprintln!("options: {error}");
    }
}

/// Runs the editor's `keys` over its `camera`; a zoom mode F2 chose there is kept as in a game.
pub fn in_editor<T>(
    place: (&std::path::Path, bool),
    camera: &mut view::scene::Camera,
    keys: impl FnOnce(&mut view::scene::Camera) -> T,
) -> T {
    let before = camera.zoom_mode;
    let answer = keys(camera);
    if camera.zoom_mode != before {
        set_zoom_mode(camera.zoom_mode);
        write(place, &[(ZOOM_STYLE, number_of(camera.zoom_mode))]);
    }
    assert!(camera.zoom_mode == before || zoom_mode() == camera.zoom_mode, "kept");
    answer
}

/// The scenario editor closes: the camera takes the mode F2 last chose in any run, `ZoomStyle`
/// of `options` (`EEUIFScenarioEditor::Close` 0058e27a).
pub fn editor_closed(options: &crate::preferences::Preferences) {
    let chosen = mode_of(options.extra.number(ZOOM_STYLE));
    set_zoom_mode(chosen);
    assert_eq!(zoom_mode(), chosen, "the next game's");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run starts in the normal mode; what F2 chose is the run's from then on, is handed to the
    /// run it starts, and is the option the editor's close puts back, an odd one as normal.
    #[test]
    fn the_zoom_mode_outlives_a_game() {
        assert_eq!(zoom_mode(), ZoomMode::Normal, "a run's start");
        let mut session = crate::session::Session::new();
        zoom_chosen(&mut session, ZoomMode::Epic);
        zoom_chosen(&mut session, ZoomMode::Isometric);
        assert_eq!(
            (zoom_mode(), session.kept.as_slice()),
            (ZoomMode::Isometric, &[(ZOOM_STYLE, 2)][..])
        );
        let mut command = std::process::Command::new("nothing");
        hand_on(&mut command);
        let handed: Vec<_> = command.get_envs().collect();
        assert_eq!(handed, [(ZOOM_VARIABLE.as_ref(), Some("2".as_ref()))]);
        set_zoom_mode(ZoomMode::Normal); // a cinematic's end
        editor_closed(&session.options);
        assert_eq!(zoom_mode(), ZoomMode::Isometric, "F2's again");
        session.options.extra.set_number(ZOOM_STYLE, 7);
        editor_closed(&session.options);
        assert_eq!(zoom_mode(), ZoomMode::Normal);
        write_noted(std::path::Path::new("."), true, &mut session);
        assert!(session.kept.is_empty());
    }

    /// The editor's F2 is kept as a game's is, and its other keys change nothing.
    #[test]
    fn the_editors_f2_is_kept() {
        let mut camera = view::scene::Camera::perspective((4.0, 4.0), 0.0, 1.0);
        let here = (std::path::Path::new("."), true);
        assert!(in_editor(here, &mut camera, |_| true));
        assert_eq!(zoom_mode(), ZoomMode::Normal);
        in_editor(here, &mut camera, |c| c.set_zoom_mode(ZoomMode::Epic));
        assert_eq!(zoom_mode(), ZoomMode::Epic);
    }
}
