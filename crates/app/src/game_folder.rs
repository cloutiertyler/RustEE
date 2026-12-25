//! Where the folder `game`, which holds the person's own copy of Empire Earth, is found, and what
//! is missing from it. Every path of the program is relative to the folder that holds `game`, so
//! the program goes there first: the folder it was started from, as from a terminal; else the one
//! it lies in, as when it is opened from the Finder or Windows' Explorer (for a Mac application,
//! the folder the `.app` lies in); else, on a Mac, `Library/Application Support/Empire Earth` in
//! the person's own folder.
//!
//! What is missing is said in a terminal if there is one, and in a box if not, since a program
//! opened from the Finder has nowhere else to say it; what it prints goes to `game/log.txt` then.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// A file of the rules that every copy has: with it, a folder `game` is one to play from.
const SIGN: &str = "game/data/db/dbobjects.dat";
/// Where a program without a terminal prints, and the file before it once it grows long.
const LOG: &str = "game/log.txt";
const LOG_BEFORE: &str = "game/log-before.txt";
const LOG_BYTES_MAX: u64 = 4 << 20;

/// What the game cannot be played without, as folders of the person's files, each with the
/// extension its files have and what it holds. All are packed in `data.ssa`.
const UNPACKED: [(&str, &str, &str); 6] = [
    ("game/data/db", "dat", "the rules"),
    ("game/data/civilizations", "civ", "the civilizations"),
    ("game/data/models", "cem", "the models"),
    ("game/data/sounds", "wav", "the sounds"),
    ("game/data/textures", "sst", "the pictures"),
    ("game/data/unit ai scripts", "tai", "the units' behaviour"),
];

/// Where the program looked for `game`, in order, and the one it went to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    looked: Vec<PathBuf>,
    at: Option<PathBuf>,
}

/// The folders that may hold `game`, the first the best: `here` (the folder the program was
/// started from), the one the program at `program` lies in, and the place under `home`.
fn places(here: &Path, program: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut places = vec![here.to_path_buf()];
    if let Some(folder) = program.and_then(Path::parent) {
        // NAME.app/Contents/MacOS/PROGRAM: the folder the application lies in.
        let application = folder
            .parent()
            .and_then(Path::parent)
            .filter(|a| a.extension().is_some_and(|e| e == "app") && folder.ends_with("MacOS"));
        places.extend(application.map_or(Some(folder), Path::parent).map(Path::to_path_buf));
        // As `cargo build` leaves it, with the source folder's own `game`.
        if folder.ends_with("target/release") {
            places.extend(folder.ancestors().nth(2).map(Path::to_path_buf));
        }
    }
    if cfg!(target_os = "macos") {
        places.extend(home.map(|h| h.join("Library/Application Support/Empire Earth")));
    }
    let mut kept: Vec<PathBuf> = Vec::new();
    for place in places {
        if !kept.contains(&place) {
            kept.push(place);
        }
    }
    assert!(!kept.is_empty() && kept.len() <= 4, "four places at most");
    assert!(kept[0] == here, "where it was started from comes first");
    kept
}

/// The place to play from: the first with the rules, else the first with a folder `game`.
fn chosen(places: &[PathBuf]) -> Option<&PathBuf> {
    assert!(!places.is_empty(), "somewhere to look");
    let found = places
        .iter()
        .find(|p| p.join(SIGN).is_file())
        .or_else(|| places.iter().find(|p| p.join("game").is_dir()));
    assert!(found.is_none_or(|f| f.join("game").is_dir()), "with a folder `game`");
    found
}

/// Goes to the folder that holds `game`, and says where it looked. With no terminal to print to,
/// what is printed from here on goes to the log there.
pub fn enter() -> Found {
    let here = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let program = std::env::current_exe().ok();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let looked = places(&here, program.as_deref(), home.as_deref());
    let at = chosen(&looked).cloned();
    if let Some(folder) = at.as_ref().filter(|f| **f != here)
        && let Err(error) = std::env::set_current_dir(folder)
    {
        eprintln!("{}: {error}", folder.display());
    }
    BY_HAND.store(opened_by_hand(program.as_deref()), Ordering::Relaxed);
    if at.is_some() && by_hand() {
        let long = std::fs::metadata(LOG).is_ok_and(|m| m.len() > LOG_BYTES_MAX);
        if long {
            let _ = std::fs::rename(LOG, LOG_BEFORE);
        }
        platform::print_to(Path::new(LOG));
    }
    assert!(!looked.is_empty(), "looked somewhere");
    assert!(at.as_ref().is_none_or(|a| looked.contains(a)), "found where it looked");
    Found { looked, at }
}

/// Whether the program was opened by hand, with no terminal that shows what it prints.
static BY_HAND: AtomicBool = AtomicBool::new(false);

/// Whether the program was opened by hand ([`enter`] finds out), with no terminal to read.
pub fn by_hand() -> bool {
    let by_hand = BY_HAND.load(Ordering::Relaxed);
    let known = cfg!(any(target_os = "macos", target_os = "windows"));
    assert!(!by_hand || known, "told only on the systems it is known of");
    by_hand
}

/// Whether the program is a Mac application started without a terminal, from the Finder or the
/// Dock, or by another that was; or alone on a console Windows made for it, as from the
/// Explorer.
fn opened_by_hand(program: Option<&Path>) -> bool {
    use std::io::IsTerminal;
    let application = program.is_some_and(|p| p.components().any(|c| c.as_os_str() == "Contents"));
    platform::own_console()
        || application && !std::io::stderr().is_terminal() && !std::io::stdout().is_terminal()
}

/// Shows `error`, which ended the program, in a box when there is no terminal to read it in; a
/// run without a window (a capture, a benchmark) never waits on one.
pub fn tell(error: &str, arguments: &[String]) {
    let unseen = ["--capture", "--bench", "--gallery", "--smoke-display"];
    if arguments.iter().any(|a| unseen.contains(&a.as_str())) || error.is_empty() {
        return;
    }
    assert!(!error.is_empty(), "something went wrong");
    if by_hand() {
        platform::tell("Empire Earth", error);
    }
}

/// Whether `folder` has a file with `extension`, or why it cannot be read.
fn has(folder: &Path, extension: &str) -> Result<bool, std::io::ErrorKind> {
    assert!(!extension.is_empty(), "some kind of file");
    assert!(!extension.contains('.'), "as `Path::extension` gives it");
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.kind()),
    };
    let with = |p: PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension));
    Ok(entries.flatten().any(|entry| with(entry.path())))
}

/// Checks the person's files under `root` before a window opens: an error says everything the
/// game cannot be played without that is missing and where it goes. What only some screens need
/// is printed when the menus open (`menus`), and the game goes on.
pub fn check(root: &Path, found: &Found, menus: bool) -> Result<(), String> {
    if found.at.is_none() {
        return Err(no_folder(found));
    }
    let mut missing = Vec::new();
    for (folder, extension, what) in UNPACKED {
        match has(&root.join(folder), extension) {
            Ok(true) => {}
            Ok(false) => missing.push(format!("{folder} ({what})")),
            Err(std::io::ErrorKind::PermissionDenied) => return Err(refused(found, folder)),
            Err(error) => missing.push(format!("{folder} ({what}): {error}")),
        }
    }
    if !missing.is_empty() {
        return Err(not_unpacked(found, &missing));
    }
    if menus {
        for line in lacking(root) {
            eprintln!("{line}");
        }
    }
    assert!(missing.is_empty(), "everything needed");
    assert!(found.at.is_some(), "in a folder that was found");
    Ok(())
}

/// What some screens need and `root` lacks, a line each: what is missing, and what will not work.
fn lacking(root: &Path) -> Vec<String> {
    let installed = root.join("game/installed/Empire Earth/Data");
    let needed = [
        ("Random Map Scripts", "rmv", "random maps, and most network games"),
        ("WONLobby Resources", "", "the LAN screen"),
        ("Music", "", "the music in a game"),
        ("Movies", "bik", "the opening movies"),
        ("Campaigns", "", "the campaigns"),
    ];
    let mut lines: Vec<String> = needed
        .iter()
        .filter(|(folder, extension, _)| {
            let folder = installed.join(folder);
            if extension.is_empty() {
                !folder.is_dir()
            } else {
                has(&folder, extension) != Ok(true)
            }
        })
        .map(|(folder, _, what)| {
            format!("Missing: game/installed/Empire Earth/Data/{folder}. Without it: no {what}.")
        })
        .collect();
    if crate::hud::language_dll(root).is_none() {
        lines.push(
            "Missing: game/installed/Empire Earth/Language.dll. Without it most buttons and \
             names have no words."
                .to_owned(),
        );
    }
    assert!(lines.len() <= needed.len() + 1, "a line each");
    assert!(lines.iter().all(|l| l.starts_with("Missing: game/")), "each says where");
    lines
}

/// No folder `game` anywhere: where it was looked for and what goes in it.
fn no_folder(found: &Found) -> String {
    let mut text = "The folder \"game\", with your copy of Empire Earth, was not found. Put it \
                    beside the program. Looked in:"
        .to_owned();
    for place in &found.looked {
        text.push_str(&format!("\n  {}", place.display()));
    }
    // macOS runs a downloaded application it has not yet been told to trust from a copy in a
    // folder of its own, away from everything that lay beside it.
    if found.looked.iter().any(|p| p.components().any(|c| c.as_os_str() == "AppTranslocation")) {
        text.push_str(
            "\n\nmacOS is running a copy of the program from another place, because it was \
             downloaded. Move Empire Earth.app to another folder in the Finder and back beside \
             \"game\", then open it again.",
        );
    }
    text.push_str("\n\ndocs/lan.md says what goes in it.");
    assert!(text.contains("game"), "names the folder");
    assert!(text.lines().count() > found.looked.len(), "a line for each place");
    text
}

/// The folder is there without what `data.ssa` holds.
fn not_unpacked(found: &Found, missing: &[String]) -> String {
    assert!(!missing.is_empty(), "something is missing");
    let at = found.at.as_deref().unwrap_or(Path::new("."));
    let text = format!(
        "Some of Empire Earth's files are missing from\n  {}\n\nMissing:\n  {}\n\nThey are packed \
         in data.ssa, in the Data folder of your Empire Earth installation. Unpack it into \
         game/data, or copy game/data from a machine that has it (docs/lan.md).",
        at.display(),
        missing.join("\n  "),
    );
    assert!(missing.iter().all(|m| text.contains(m.as_str())), "all of them");
    text
}

/// The system does not let the program read the folder.
fn refused(found: &Found, folder: &str) -> String {
    assert!(!folder.is_empty(), "a folder");
    let at = found.at.as_deref().unwrap_or(Path::new("."));
    let mut text = format!("The program may not read {folder} in\n  {}", at.display());
    if cfg!(target_os = "macos") {
        text.push_str(
            "\n\nAllow it in System Settings, Privacy & Security, Files and Folders, or move the \
             folder out of Desktop, Documents and Downloads, which macOS protects.",
        );
    }
    assert!(text.contains(folder), "names the folder");
    text
}

#[cfg(test)]
mod tests {
    use super::{Found, SIGN, UNPACKED, check, chosen, lacking, places};
    use std::path::{Path, PathBuf};

    /// An empty folder of this test's own.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ee-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn write(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    /// The folder started from comes first, then the one the program or its `.app` lies in; a
    /// program in a plain folder named MacOS is no application.
    #[test]
    fn the_folder_beside_the_application_is_looked_in() {
        let here = Path::new("/");
        let application = Path::new("/Games/Empire Earth.app/Contents/MacOS/empire-earth");
        let looked = places(here, Some(application), None);
        assert_eq!(looked, [PathBuf::from("/"), PathBuf::from("/Games")]);
        let plain = places(here, Some(Path::new("/Games/MacOS/empire-earth")), None);
        assert_eq!(plain, [PathBuf::from("/"), PathBuf::from("/Games/MacOS")]);
        let beside = places(Path::new("/Games"), Some(application), None);
        assert_eq!(beside, [PathBuf::from("/Games")], "once");
        let built = places(here, Some(Path::new("/EE/target/release/empire-earth")), None);
        assert_eq!(built[1..], [PathBuf::from("/EE/target/release"), PathBuf::from("/EE")]);
        let home = places(here, None, Some(Path::new("/Users/me")));
        assert_eq!(home.len(), if cfg!(target_os = "macos") { 2 } else { 1 });
    }

    /// The first place with the rules is played from, over an earlier one whose `game` has none;
    /// with no rules anywhere the first `game` is taken, and with no `game` none.
    #[test]
    fn the_first_place_with_the_rules_is_chosen() {
        let root = folder("chosen");
        let both = [root.join("a"), root.join("b")];
        assert_eq!(chosen(&both), None);
        std::fs::create_dir_all(both[0].join("game")).unwrap();
        assert_eq!(chosen(&both), Some(&both[0]));
        write(both[1].join(SIGN));
        assert_eq!(chosen(&both), Some(&both[1]));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// With no folder, the error says every place looked in, and what to do about a copy macOS
    /// moved; with files missing, it names each and no other; with all of them, the game starts,
    /// and what only some screens need is listed apart.
    #[test]
    fn what_is_missing_is_named() {
        let moved = PathBuf::from("/private/var/folders/x/AppTranslocation/1F/d");
        let none = Found { looked: vec![PathBuf::from("/"), moved], at: None };
        let text = check(Path::new("."), &none, true).unwrap_err();
        assert!(text.contains("\n  /\n") && text.contains("AppTranslocation/1F/d"), "{text}");
        assert!(text.contains("Move Empire Earth.app"), "{text}");
        let root = folder("missing");
        let found = Found { looked: vec![root.clone()], at: Some(root.clone()) };
        for (folder, extension, _) in &UNPACKED[1..] {
            write(root.join(folder).join(format!("a.{extension}")));
        }
        let text = check(&root, &found, true).unwrap_err();
        assert!(text.contains("game/data/db (the rules)"), "{text}");
        assert!(!text.contains("game/data/models"), "only what is missing: {text}");
        write(root.join("game/data/db/dbobjects.dat"));
        assert_eq!(check(&root, &found, true), Ok(()));
        assert_eq!(lacking(&root).len(), 6, "{:?}", lacking(&root));
        write(root.join("game/installed/Empire Earth/Language.dll"));
        write(root.join("game/installed/Empire Earth/Data/Random Map Scripts/a.rmv"));
        let lines = lacking(&root);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[0].contains("WONLobby Resources") && lines[0].contains("LAN"), "{lines:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
