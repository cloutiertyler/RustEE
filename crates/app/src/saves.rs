//! The in-game Save Game and Load Game screens (`notes/interface.md` 12): the options form's Save
//! Game opens the save screen (form 3, `EEUIEMGOESaveGame::ProcessEvent` 005d07b3 and
//! `EEUIESLSaveScreen::ProcessEvent` 005d663f), Play Saved Game the load screen (form 4,
//! `EEUIEMGOELoadSavedGame::ProcessEvent` 005d0715 and `EEUIESLLoadScreen::ProcessEvent` 005d6427).
//! Each lists the saved games in a file list box; the save screen's edit box takes the name, and a
//! click on a listed game copies its name there (`EEUIESLDisplayNewFile::ProcessEvent` 005d6810).
//! Save (`EEUIESLESaveFile::ProcessEvent` 005d60cd) refuses an empty name (0x271f) and asks before
//! writing over a game of that name (0x2743); Load (`EEUIESLELoadFile::ProcessEvent` 005d5f89)
//! opens the selected game.
//!
//! The games are the original's saved games, `.ees` in its folder, `data\Saved Games\` below the
//! startup directory, which is the user's `game/` for the port ([`FOLDER`]): a game started from a
//! file is written in the original's format over that file (`crate::original_saves`), and a
//! saved game loads as the original's does, as a new game (`--saved-game`). A random map has no
//! file behind it, so its save is written over one made from the world and its map's seed
//! (`crate::original_saves::fresh_source`), in the original's format too. The port's own format
//! ([`EXTENSION`]) is for a game with neither, and for the copy a LAN game's room resumes from
//! (`crate::lan_saves`) **[port]**; such a save loads back into the running world. No world here: `main` saves and loads.

use std::path::PathBuf;

/// The save screen (form 3) and its buttons, by `dbuicontrols` position.
pub const SAVE_FORM: i32 = 3;
pub const SAVE_BUTTON: u32 = 137;
pub const SAVE_CANCEL: u32 = 138;
/// The load screen (form 4) and its buttons.
pub const LOAD_FORM: i32 = 4;
pub const LOAD_BUTTON: u32 = 143;
pub const LOAD_CANCEL: u32 = 144;
/// What the save asks or says: no name typed (0x271f, shown in a message box) and a game of that
/// name already saved (0x2743, a question whose Yes writes over it).
pub const NO_NAME: u32 = 0x271f;
pub const OVERWRITE: u32 = 0x2743;
/// The answer that writes over a saved game: not a control of the form, the port's own number
/// for the question's Yes **[port]**.
pub const OVERWRITE_CONFIRMED: u32 = 0x0001_0000 | SAVE_BUTTON;
/// The Delete buttons of the save (136, event 12) and load (142, event 11) screens, which share
/// the handler at vtable 0083509c (`FUN_005d5f39`): it asks string 0x271d, and the Yes callback
/// (`FUN_005d5f2c`) has the file list box delete the selected file (`UIFileListBox::
/// DeleteSelectedFile` **[likely: the import is read through its name]**). The port's own
/// number for the Yes **[port]**.
pub const SAVE_DELETE: u32 = 136;
pub const LOAD_DELETE: u32 = 142;
pub const DELETE_QUESTION: u32 = 0x271d;
pub const DELETE_CONFIRMED: u32 = 0x0002_0000 | SAVE_DELETE;
/// Where the saved games are (the original's `data\Saved Games\` under the git-ignored
/// `game/`), the original's extension (`DAT_00919728`) and the port's own.
pub const FOLDER: &str = "game/data/Saved Games";
pub const ORIGINAL_EXTENSION: &str = "ees";
pub const EXTENSION: &str = "eesv";
/// Where the save screen puts a scenario, and its extension (`DAT_00919718`): what the screen
/// lists and writes when the scenario editor opened it, or a game the editor plays
/// (`EEUIManager+0x13c`; `EESEASaveScenario::Execute` 0059a706, `EEUIEMGOESaveGame` 005d07b3).
pub const SCENARIOS_FOLDER: &str = "game/data/Scenarios";
pub const SCENARIO_EXTENSION: &str = "scn";

/// What a save screen lists and writes: its folder and its files' extensions, the original's
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub folder: &'static str,
    pub extensions: &'static [&'static str],
}

/// The saved games, and the scenarios.
pub const GAMES: Place = Place { folder: FOLDER, extensions: &[ORIGINAL_EXTENSION, EXTENSION] };
pub const SCENARIOS: Place = Place { folder: SCENARIOS_FOLDER, extensions: &[SCENARIO_EXTENSION] };

/// The save screen's place: the scenarios when the editor is behind it, else the saved games.
pub fn place(from_editor: bool) -> Place {
    let place = if from_editor { SCENARIOS } else { GAMES };
    assert!(!place.extensions.is_empty(), "a kind of file");
    assert!(place.folder.starts_with("game/data/"), "below the startup directory");
    place
}

/// The longest name a save takes, and the most saves listed.
pub const NAME_CHARACTERS_MAX: u32 = 64;
const LISTED_MAX: usize = 4096;

const _: () = assert!(OVERWRITE_CONFIRMED > 0xffff, "past every control position");
const _: () = assert!(DELETE_CONFIRMED > 0xffff && DELETE_CONFIRMED != OVERWRITE_CONFIRMED);
const _: () = assert!(NAME_CHARACTERS_MAX > 0 && LISTED_MAX > 0);

/// An open save or load screen: the saved games' names, sorted, and the list showing them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub names: Vec<String>,
    pub list: view::controls::ListBox,
    /// The extensions of the files listed.
    extensions: &'static [&'static str],
}

impl Screen {
    /// The screen over the saved games in `folder`, as [`Screen::over`].
    #[cfg(test)]
    pub fn open(folder: &std::path::Path, page: u32, current: Option<&str>) -> Screen {
        let screen = Screen::over((folder, GAMES.extensions), page, current);
        assert_eq!(screen.extensions, GAMES.extensions, "saved games");
        assert!(screen.list.page() >= 1, "a line at least");
        screen
    }

    /// The screen over the files in `folder` with `extensions`, `page` lines showing, the one named
    /// `current` selected when it is listed (the original selects the current game's name with
    /// `FindString`).
    pub fn over(
        (folder, extensions): (&std::path::Path, &'static [&'static str]),
        page: u32,
        current: Option<&str>,
    ) -> Screen {
        let names = names_with(folder, extensions);
        let count = u32::try_from(names.len()).expect("a bounded list");
        let mut list = view::controls::ListBox::new(count, page.max(1));
        if let Some(at) = current.and_then(|c| names.iter().position(|n| n == c)) {
            list.select(u32::try_from(at).expect("a listed line"));
        }
        assert_eq!(list.count() as usize, names.len(), "a line a game");
        assert!(names.windows(2).all(|w| w[0] <= w[1]), "sorted");
        Screen { names, list, extensions }
    }

    /// Deletes the selected game's file from `folder` and lists the rest, nothing selected (the
    /// list box refills after `DeleteSelectedFile`). Returns whether a file was removed.
    pub fn delete_selected(&mut self, folder: &std::path::Path) -> bool {
        let Some(name) = self.selected().map(str::to_owned) else { return false };
        let files = self.extensions.iter().filter_map(|e| path_with(folder, &name, e));
        let Some(file) = files.into_iter().find(|p| p.exists()) else { return false };
        let removed = std::fs::remove_file(&file).is_ok();
        let page = self.list.page();
        *self = Screen::over((folder, self.extensions), page, None);
        assert!(!removed || !file.exists(), "a removed game is gone");
        assert!(self.list.selected().is_none(), "nothing selected after");
        removed
    }

    /// The selected game's name.
    pub fn selected(&self) -> Option<&str> {
        let name = self.list.selected().and_then(|l| self.names.get(l as usize));
        assert!(name.is_none() || self.list.count() > 0, "a selection in a list");
        name.map(String::as_str)
    }
}

/// The names of the saved games in `folder`, sorted, at most [`LISTED_MAX`]; none when the
/// folder cannot be read.
#[cfg(test)]
pub fn names(folder: &std::path::Path) -> Vec<String> {
    names_with(folder, GAMES.extensions)
}

/// The names of the files in `folder` with one of `extensions`, sorted, at most
/// [`LISTED_MAX`]; none when the folder cannot be read.
fn names_with(folder: &std::path::Path, extensions: &[&str]) -> Vec<String> {
    crate::save_writer::finish();
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| extensions.iter().any(|x| e == *x)))
        .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .take(LISTED_MAX)
        .collect();
    found.sort();
    // A name saved in both formats is listed once.
    found.dedup();
    assert!(found.len() <= LISTED_MAX, "a bounded list");
    assert!(found.iter().all(|n| !n.is_empty()), "named files");
    found
}

/// Whether `name` names a file on every system: no separator, no control character and none of
/// the characters Windows refuses (`? * " < > |`), and not one of its device names (`CON`,
/// `NUL`, `COM1`, with or without an extension). A LAN game's file takes the host's name on
/// every machine, so a Mac or Linux host must not give one that a Windows machine cannot write.
pub(crate) fn portable(name: &str) -> bool {
    let bad = |c: char| matches!(c, '/' | '\\' | ':' | '?' | '*' | '"' | '<' | '>' | '|');
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let numbered = |prefix| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && ("1"..="9").contains(&n))
    };
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str());
    let found = !name.is_empty()
        && !name.chars().any(|c| bad(c) || c.is_control())
        && !(device || numbered("COM") || numbered("LPT"));
    assert!(!found || !name.contains(['/', '\\']), "one component");
    assert!(!found || !name.is_empty(), "something");
    found
}

/// The file a save named `name` goes to in `folder`, or none when the name cannot name a file:
/// empty or blank, too long, or holding a separator, a control character or a leading dot
/// **[port: the original's edit box limits are its record's]**. Games saved before [`portable`]
/// was asked of new names are still found by theirs.
pub fn path(folder: &std::path::Path, name: &str) -> Option<PathBuf> {
    path_with(folder, name, EXTENSION)
}

/// [`path`] with `extension`: a saved game's, the original's or the port's, or a scenario's.
pub fn path_with(folder: &std::path::Path, name: &str, extension: &str) -> Option<PathBuf> {
    let known = [EXTENSION, ORIGINAL_EXTENSION, SCENARIO_EXTENSION].contains(&extension);
    assert!(known, "a saved game's or a scenario's");
    let trimmed = name.trim();
    let bad = |c: char| matches!(c, '/' | '\\' | ':') || c.is_control();
    let long = trimmed.chars().count() > NAME_CHARACTERS_MAX as usize;
    if trimmed.is_empty() || long || trimmed.starts_with('.') || trimmed.chars().any(bad) {
        return None;
    }
    let made = folder.join(format!("{trimmed}.{extension}"));
    assert!(made.starts_with(folder), "inside the folder");
    assert!(made.extension().is_some_and(|e| e == extension), "a save's extension");
    Some(made)
}

/// The file the game named `name` in `folder` is, the original's first: a name saved in both
/// formats loads the original's.
pub fn stored(folder: &std::path::Path, name: &str) -> Option<PathBuf> {
    crate::save_writer::finish();
    let original = path_with(folder, name, ORIGINAL_EXTENSION).filter(|p| p.exists());
    let found = original.or_else(|| path(folder, name).filter(|p| p.exists()));
    assert!(found.as_ref().is_none_or(|p| p.starts_with(folder)), "inside the folder");
    found
}

/// What Save does with the name typed: refuses with no name, asks before writing over a saved
/// game, or writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    NoName,
    Exists(PathBuf),
    Write(PathBuf),
}

/// Save's decision for `typed` in `folder` (`EEUIESLESaveFile::ProcessEvent`: the empty test,
/// then `FSFileSpec::Open` finding the file).
pub fn press_save(folder: &std::path::Path, typed: &str, extension: &str) -> Press {
    let named = path_with(folder, typed, extension).filter(|_| portable(typed.trim()));
    let Some(file) = named else { return Press::NoName };
    let pressed = if file.exists() { Press::Exists(file) } else { Press::Write(file) };
    assert!(!matches!(&pressed, Press::Write(f) if f.exists()), "never over a game unasked");
    assert!(!typed.trim().is_empty(), "a name was typed");
    pressed
}

#[cfg(test)]
mod tests {
    /// A save names a file in the folder with the save's extension; names that cannot name a
    /// file are refused, and Save asks before writing over one that exists.
    #[test]
    fn save_names_pick_files_and_ask_before_overwriting() {
        let folder = std::env::temp_dir().join(format!("ee-saves-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(super::press_save(&folder, "  ", super::EXTENSION), super::Press::NoName);
        assert_eq!(
            super::press_save(&folder, "../x", super::EXTENSION),
            super::Press::NoName,
            "no separators"
        );
        assert_eq!(super::press_save(&folder, ".hidden", super::EXTENSION), super::Press::NoName);
        for windows_refuses in ["Who wins?", "a*b", "\"x\"", "a<b", "a|b", "con", "NUL.old", "Lpt1"]
        {
            let pressed = super::press_save(&folder, windows_refuses, super::EXTENSION);
            assert_eq!(pressed, super::Press::NoName, "{windows_refuses}");
        }
        for fine in ["Console", "COM0", "nul1", "Tom's game (2)", "Caf\u{e9}"] {
            assert!(super::portable(fine), "{fine}");
        }
        let file = folder.join("Saturday.eesv");
        assert_eq!(
            super::press_save(&folder, "Saturday", super::EXTENSION),
            super::Press::Write(file.clone())
        );
        std::fs::write(&file, b"x").unwrap();
        std::fs::write(folder.join("Another.eesv"), b"x").unwrap();
        std::fs::write(folder.join("ignored.txt"), b"x").unwrap();
        assert_eq!(
            super::press_save(&folder, "Saturday ", super::EXTENSION),
            super::Press::Exists(file)
        );
        let screen = super::Screen::open(&folder, 5, Some("Saturday"));
        assert_eq!(screen.names, ["Another", "Saturday"], "sorted saves only");
        assert_eq!(screen.selected(), Some("Saturday"), "the current game selected");
        // The original's `.ees` of the same name is listed once and is the one loaded.
        let original = folder.join("Saturday.ees");
        std::fs::write(&original, b"x").unwrap();
        assert_eq!(super::names(&folder), ["Another", "Saturday"], "once");
        assert_eq!(super::stored(&folder, "Saturday"), Some(original.clone()));
        assert_eq!(super::stored(&folder, "Another"), Some(folder.join("Another.eesv")));
        assert_eq!(super::stored(&folder, "None"), None);
        let ees = super::press_save(&folder, "Saturday", super::ORIGINAL_EXTENSION);
        assert_eq!(ees, super::Press::Exists(original));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The editor's screen lists and deletes the scenarios alone, and Save names a `.scn`.
    #[test]
    fn the_editors_screen_is_over_the_scenarios() {
        let place = super::place(true);
        assert_eq!((place.folder, place.extensions), (super::SCENARIOS_FOLDER, &["scn"][..]));
        assert_eq!(super::place(false), super::GAMES);
        let folder = std::env::temp_dir().join(format!("ee-scenarios-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["Island.scn", "Delta.scn", "Delta.ees", "Old.eesv"] {
            std::fs::write(folder.join(name), b"x").unwrap();
        }
        let mut screen = super::Screen::over((&folder, place.extensions), 5, Some("Island"));
        assert_eq!(screen.names, ["Delta", "Island"], "no saved games");
        assert_eq!(screen.selected(), Some("Island"));
        let pressed = super::press_save(&folder, "Delta", super::SCENARIO_EXTENSION);
        assert_eq!(pressed, super::Press::Exists(folder.join("Delta.scn")));
        assert!(screen.list.select(0));
        assert!(screen.delete_selected(&folder));
        assert!(!folder.join("Delta.scn").exists() && folder.join("Delta.ees").exists());
        assert_eq!(screen.names, ["Island"], "still the scenarios");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// Delete removes the selected game's file and lists the rest with nothing selected; with
    /// nothing selected it removes nothing (`notes/interface.md` 12).
    #[test]
    fn delete_removes_the_selected_game() {
        let folder = std::env::temp_dir().join(format!("ee-saves-del-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["One", "Two", "Three"] {
            std::fs::write(folder.join(format!("{name}.eesv")), b"x").unwrap();
        }
        let mut screen = super::Screen::open(&folder, 5, None);
        assert!(!screen.delete_selected(&folder), "nothing selected, nothing removed");
        assert_eq!(screen.names.len(), 3);
        assert!(screen.list.select(1));
        assert_eq!(screen.selected(), Some("Three"), "sorted: One, Three, Two");
        assert!(screen.delete_selected(&folder));
        assert_eq!(screen.names, ["One", "Two"]);
        assert!(!folder.join("Three.eesv").exists());
        assert!(screen.selected().is_none(), "nothing selected after");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
