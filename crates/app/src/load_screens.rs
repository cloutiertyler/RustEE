//! The single-player menus' two file screens as the original fills and loads them
//! (`notes/interface.md` 18): the scenario screen (form 20) and the saved game screen (form 13).
//!
//! Each opens in two steps. The form's open event (`EEUIESCLEOpen::ProcessEvent` 005d7f7a,
//! `EEUIESPLEOpen::ProcessEvent` 005d88d5) builds a load-screen event with the screen's extension
//! (`DAT_00919718`, `.scn`; `DAT_00919728`, `.ees`) and folder (`data\` and `Scenarios\` or
//! `Saved Games\`) and posts it (`PostThreadMessage40e_00661cf8`); that event
//! (`EEUIESCLLoadScreen::ProcessEvent` 005d7bce, `EEUIESPLLoadScreen::ProcessEvent` 005d849c)
//! points the form's file list box (form 20's index 3, form 13's index 4) at the startup volume
//! and directory joined with the folder (`FSBasicFile::SetVolume`, `SetDirectory`,
//! `FSPath::AddDirectory`, `UIFileListBox::SetSearchPaths`), fills it (`CreateEntries`), and
//! selects the remembered name when it is listed (`UIListBox::FindString`, then the list's slot
//! 0x90 with 1 and 0), moving the slider to that line when the list has one (`+0x10c`,
//! `UISlider::SetCurrentRangeValue`). The remembered name is the options' (the session's
//! `DAT_00919388` for the scenario screen; `DAT_00919374`'s for the saved game screen, or
//! `DAT_00919384`'s in the scenario editor, which is `DAT_00919388`), kept between runs as the
//! registry's `Last Scenario File` and `Last Game File` **[likely: the options' offsets are not
//! matched to the registry names]**.
//!
//! Load (and a double press) opens the selected name with the extension in the folder
//! (`EEOpenSaveGameFile` 005408fc). The scenario screen's (`EEUIESCLELoadFile::ProcessEvent`
//! 005d7d4a) reads its header (`EEPSaveGameHeader::LoadFromFile` 0053f60a), and either failing
//! shows "the file is damaged" (0x1bf1); otherwise it hands the header to the briefing form's
//! manager, keeps the name without its extension and opens the briefing (form 19,
//! `PostThreadMessage40d_00661e5d`). The saved game screen's (`EEUIESPLELoadFile::ProcessEvent`
//! 005d862d) does nothing when the file is not found or does not open, refuses through
//! `ShowLobbyRefusalMessage_0065c6a9` with 0x1bf1 when the check fails
//! (`ValidateSavedGameFile_0054139e`, [`scenario::check::saved_game`]), and otherwise sets the
//! lobby's defaults, the game kind 2 (`DAT_00918bf4`), keeps the name, makes a local server and
//! posts it the start of loading (`EEMStartLoading`).
//!
//! The port's startup directory is the user's `game/`. Its install keeps the original's folders
//! in `installed/Empire Earth/Data/`, which the port searches after `data/` **[port]**, and when
//! neither holds a file of the screen's extension the screen lists every one under `game/`, as
//! the port did before **[port: the user's scenarios and saves live elsewhere under `game/`]**.
//! The port's own saves ([`crate::saves::EXTENSION`]) load only into a running world, from the
//! in-game load screen, so this screen lists the original's alone.
//! The menus start the game as a new run of the program (`crate::menus::Outcome::Start`), which
//! makes the game's server and loads; the briefing opens first for a scenario (`--briefing`).

use std::path::{Path, PathBuf};

/// One of the two screens: the extension its list takes, its folder under the startup
/// directory's `data`, and the option that keeps its remembered name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folder {
    pub extension: &'static str,
    pub folder: &'static str,
    pub option: &'static str,
}

/// The scenario screen's (`EEUIESCLEOpen` 005d7f7a: `s_Scenarios__008a4058`).
pub const SCENARIOS: Folder =
    Folder { extension: "scn", folder: "Scenarios", option: "Last Scenario File" };
/// The saved game screen's (`EEUIESPLEOpen` 005d88d5: `s_Saved_Games__008a406c`).
pub const SAVED_GAMES: Folder =
    Folder { extension: "ees", folder: "Saved Games", option: "Last Game File" };
/// What either Load shows when the file does not read or the check refuses it.
pub const DAMAGED: u32 = 0x1bf1;
/// What a game whose file does not open shows (`CreateGame_0052599b`).
pub const COULD_NOT_OPEN: u32 = 0x1bf0;
/// Every string a load that fails after the menus closed shows ([`not_loaded`]).
pub const REFUSALS: [u32; 2] = [COULD_NOT_OPEN, DAMAGED];
/// The most files a list takes.
const LISTED_MAX: usize = 4096;

const _: () = assert!(DAMAGED == 0x1bf1 && LISTED_MAX > 0);

/// The folders the screen's list searches under `startup` (the user's `game/`): the original's
/// `data\` and the folder, then the install's own **[port]**.
pub fn search_paths(startup: &Path, screen: Folder) -> [PathBuf; 2] {
    let paths = [
        startup.join("data").join(screen.folder),
        startup.join("installed/Empire Earth/Data").join(screen.folder),
    ];
    assert!(paths.iter().all(|p| p.starts_with(startup)), "under the startup directory");
    assert!(paths[0] != paths[1], "two folders");
    paths
}

/// Whether `path` is one of the screen's files, by its extension.
fn listed(path: &Path, screen: Folder) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(screen.extension))
}

/// The screen's files (`UIFileListBox::CreateEntries`): every file of its extension in its
/// search paths, ordered as `FSPath::ListFiles`'s set orders them, by the bytes of the whole file
/// name (`strcmp`), each name once; when none is found, every such file under `startup`, by path
/// **[port]**.
pub fn files(startup: &Path, screen: Folder) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in search_paths(startup, screen) {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        let named = entries.filter_map(Result::ok).map(|e| e.path());
        found.extend(named.filter(|p| p.is_file() && listed(p, screen)).take(LISTED_MAX));
    }
    found.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then_with(|| a.cmp(b)));
    found.dedup_by(|a, b| a.file_name() == b.file_name());
    if found.is_empty() {
        found = everywhere(startup, screen);
    }
    found.truncate(LISTED_MAX);
    assert!(found.len() <= LISTED_MAX, "a bounded list");
    assert!(found.iter().all(|p| listed(p, screen)), "of the screen's extension");
    found
}

/// Every file of the screen's extension under `folder`, sorted by path; at most a few thousand
/// folders walked **[port]**.
fn everywhere(folder: &Path, screen: Folder) -> Vec<PathBuf> {
    let (mut found, mut stack) = (Vec::new(), vec![folder.to_path_buf()]);
    for _ in 0..4096 {
        let Some(next) = stack.pop() else { break };
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_dir() {
                stack.push(path);
            } else if listed(&path, screen) {
                found.push(path);
            }
        }
    }
    found.sort();
    assert!(found.windows(2).all(|w| w[0] < w[1]), "sorted, each once");
    assert!(found.iter().all(|p| p.starts_with(folder)), "under the folder");
    found
}

/// The name a list shows for `path`: its file name without the extension.
pub fn name(path: &Path) -> String {
    let shown = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    assert!(!shown.contains('/'), "a file's name, not a path");
    assert!(shown.len() <= path.as_os_str().len(), "no longer than the path");
    shown
}

/// The remembered name selected in `list` when it is among `names` (`FindString`, the list's
/// slot 0x90), and the slider moved to its line when the list scrolls
/// (`SetCurrentRangeValue`, which clamps). Returns whether a line was selected.
pub fn select_remembered(
    list: &mut view::controls::ListBox,
    names: &[String],
    remembered: Option<&str>,
) -> bool {
    let at = remembered.and_then(|r| names.iter().position(|n| n == r));
    let Some(line) = at.and_then(|a| u32::try_from(a).ok()) else { return false };
    list.select(line);
    if list.scrolls() {
        list.set_top(line);
    }
    assert_eq!(list.selected(), Some(line), "the remembered line selected");
    assert!(list.top() <= line, "and shown");
    true
}

/// The screen's remembered name in the options file's text, when it names one.
pub fn remembered(options: &str, screen: Folder) -> Option<String> {
    let registry = crate::registry_options::Registry::from_text(options);
    let found = registry.text(screen.option).map(str::to_owned).filter(|n| !n.is_empty());
    assert!(found.as_ref().is_none_or(|n| !n.contains('\n')), "a line's text");
    found
}

/// The options file's text with the screen's remembered name `name`: its line replaced, or
/// added at the end, every other line as it was.
pub fn remembering(options: &str, screen: Folder, name: &str) -> String {
    let prefix = format!("{}{}=", crate::registry_options::LINE_PREFIX, screen.option);
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut text: String =
        options.lines().filter(|l| !l.starts_with(&prefix)).map(|l| format!("{l}\n")).collect();
    text.push_str(&format!("{prefix}{clean}\n"));
    assert!(clean.is_empty() || remembered(&text, screen).as_deref() == Some(clean.as_str()));
    assert!(text.ends_with('\n'), "whole lines");
    text
}

/// What Load does with the selected file's bytes (`None` when it was not found or did not
/// open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    /// Nothing: the saved game screen's file was not found or did not open.
    Nothing,
    /// The message box with this string.
    Refuse(u32),
    /// The game starts.
    Start,
}

/// The scenario screen's Load (005d7d4a) on the selected file's bytes: a file that does not open
/// or whose header does not read is damaged (0x1bf1); the port reads the whole file, as the
/// game that starts on it will.
pub fn load_scenario(bytes: Option<&[u8]>) -> Load {
    let read = bytes.map(scenario::Scenario::parse);
    let load = match read {
        Some(Ok(_)) => Load::Start,
        Some(Err(_)) | None => Load::Refuse(DAMAGED),
    };
    assert!(load != Load::Nothing, "the scenario screen always answers");
    assert!(load == Load::Start || bytes.is_none_or(|b| scenario::Scenario::parse(b).is_err()));
    load
}

/// The saved game screen's Load (005d862d) on the selected file's bytes: nothing when it did not
/// open, 0x1bf1 when it does not read or the check refuses it, else the start.
pub fn load_saved_game(path: &Path, bytes: Option<&[u8]>) -> Load {
    let Some(bytes) = bytes else { return Load::Nothing };
    let checked = match scenario::Scenario::parse(bytes) {
        Ok(file) => scenario::check::saved_game(&file),
        Err(_) => Err(scenario::check::Refused::Header),
    };
    if let Err(refused) = checked {
        eprintln!("saved game {}: {refused:?}", path.display());
    }
    let load = if checked.is_ok() { Load::Start } else { Load::Refuse(DAMAGED) };
    assert!(load != Load::Nothing, "an opened file answers");
    assert!(checked.is_ok() == (load == Load::Start), "started only when checked");
    load
}

/// Which refusal the game's file `path` shows once its load failed (`CreateGame_0052599b`):
/// 0x1bf0 when it does not open, else 0x1bf1.
pub fn not_loaded(path: &Path) -> u32 {
    let opens = path.is_file() && std::fs::File::open(path).is_ok();
    let id = if opens { DAMAGED } else { COULD_NOT_OPEN };
    assert!(REFUSALS.contains(&id), "one of the two");
    assert!(opens == (id == DAMAGED), "a file that opens is damaged");
    id
}

#[cfg(test)]
mod tests {
    use super::{
        DAMAGED, Load, SAVED_GAMES, SCENARIOS, files, load_saved_game, load_scenario, name,
        remembered, remembering, select_remembered,
    };

    /// A folder of the test's own under the system's temporary folder, emptied first.
    fn folder(test: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("ee-load-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// The list takes the original's folder first and orders it by the bytes of the whole file
    /// name, so "a b.scn" comes before "a.scn" (a space below the dot) and capitals before
    /// lower case; other extensions are left out, and with nothing there the whole startup
    /// directory is searched.
    #[test]
    fn the_lists_take_their_folder_in_the_originals_order() {
        let startup = folder("order");
        let scenarios = startup.join("data/Scenarios");
        std::fs::create_dir_all(&scenarios).unwrap();
        for file in ["a.scn", "a b.scn", "B.scn", "c.ees", "notes.txt"] {
            std::fs::write(scenarios.join(file), b"x").unwrap();
        }
        let listed: Vec<String> = files(&startup, SCENARIOS).iter().map(|p| name(p)).collect();
        assert_eq!(listed, ["B", "a b", "a"]);
        let saved: Vec<String> = files(&startup, SAVED_GAMES).iter().map(|p| name(p)).collect();
        assert_eq!(saved, ["c"], "nothing in Saved Games: the whole directory, by path");
        std::fs::create_dir_all(startup.join("data/Saved Games")).unwrap();
        std::fs::write(startup.join("data/Saved Games/d.ees"), b"x").unwrap();
        std::fs::write(startup.join("data/Saved Games/e.eesv"), b"x").unwrap();
        let saved: Vec<String> = files(&startup, SAVED_GAMES).iter().map(|p| name(p)).collect();
        assert_eq!(saved, ["d"], "the folder's, not the port's own saves");
        let _ = std::fs::remove_dir_all(&startup);
    }

    /// A load that fails says whether the file opened at all.
    #[test]
    fn a_failed_load_names_its_reason() {
        let folder = folder("refused");
        let path = folder.join("a.ees");
        assert_eq!(super::not_loaded(&path), super::COULD_NOT_OPEN);
        std::fs::write(&path, b"not a game").unwrap();
        assert_eq!(super::not_loaded(&path), DAMAGED);
        assert_eq!(super::not_loaded(&folder), super::COULD_NOT_OPEN, "a folder is no game");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The remembered name is kept in the options' text, selected when it is listed and
    /// scrolled to; a name not listed selects nothing.
    #[test]
    fn the_remembered_name_is_selected_and_shown() {
        let text = remembering("reg.Player Name=x\n", SCENARIOS, "Ninth");
        assert_eq!(remembered(&text, SCENARIOS).as_deref(), Some("Ninth"));
        assert_eq!(remembered(&text, SAVED_GAMES), None, "each screen its own");
        assert!(text.starts_with("reg.Player Name=x\n"), "the other lines kept");
        let names: Vec<String> = (0..12).map(|i| format!("Name {i}")).collect();
        let mut list = view::controls::ListBox::new(12, 5);
        assert!(select_remembered(&mut list, &names, Some("Name 9")));
        assert_eq!((list.selected(), list.top()), (Some(9), 7), "the slider clamps to its range");
        assert!(select_remembered(&mut list, &names, Some("Name 2")));
        assert_eq!((list.selected(), list.top()), (Some(2), 2), "the slider on its line");
        let mut fresh = view::controls::ListBox::new(12, 5);
        assert!(!select_remembered(&mut fresh, &names, Some("Missing")));
        assert_eq!(fresh.selected(), None);
    }

    /// Load refuses a damaged file with 0x1bf1; the saved game screen does nothing for a file
    /// that did not open.
    #[test]
    fn load_refuses_a_damaged_file() {
        assert_eq!(load_scenario(Some(b"not a scenario")), Load::Refuse(DAMAGED));
        assert_eq!(load_scenario(None), Load::Refuse(DAMAGED));
        let path = std::path::Path::new("x.ees");
        assert_eq!(load_saved_game(path, None), Load::Nothing);
        assert_eq!(load_saved_game(path, Some(b"short")), Load::Refuse(DAMAGED));
    }
}
