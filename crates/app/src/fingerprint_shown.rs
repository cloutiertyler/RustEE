//! The two numbers people compare before a LAN game (`notes/neoee_host.md` 15): the build's, made
//! as the program was compiled (`crate::fingerprint`, `build.rs`), and the rule files', read
//! once on a thread of its own, since the models alone are 80 MB. Both are shown on this
//! screen alone and never sent. The same reading finds the files that are no copy RustEE knows
//! (`crate::known_files`), which the LAN room tells the person.

use crate::fingerprint::{Fingerprint, files};
use crate::known_files::{self, File};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use world_builder::rule_files::Kind;

/// The build's number.
pub const BUILD: &str = env!("EE_BUILD");

/// What the reading found, once done.
#[derive(Debug, PartialEq, Eq)]
struct Read {
    /// The rule files' number.
    number: String,
    /// What the person is told about them, if anything.
    warning: Option<String>,
}

static READ: OnceLock<Read> = OnceLock::new();
/// Whether the reading has started.
static STARTED: OnceLock<()> = OnceLock::new();

/// The files under `here` that decide a game (`world_builder::rule_files`): each one's kind, name
/// in small letters (Windows keeps no difference) and place, by kind and name.
pub fn files_of(here: &Path) -> Vec<(Kind, String, PathBuf)> {
    let mut all = Vec::new();
    for kind in Kind::ALL {
        let (folder, extension) = kind.place();
        let found = files(&here.join(folder), extension);
        let mut found: Vec<_> = found.into_iter().map(|(n, p)| (n.to_lowercase(), p)).collect();
        found.retain(|(name, _)| kind.decides(name));
        found.sort();
        all.extend(found.into_iter().map(|(name, path)| (kind, name, path)));
    }
    assert!(all.iter().all(|f| !f.1.is_empty()), "named");
    assert!(all.is_sorted_by_key(|f| f.0), "a kind at a time");
    all
}

/// Reads the rule files under `here`, each once: the number of them all, from each one's kind,
/// name and bytes, "none" without any, and what the person is told of them.
fn read(here: &Path) -> Read {
    let mut fingerprint = Fingerprint::NEW;
    let mut found = Vec::new();
    for (kind, name, path) in files_of(here) {
        // A file that does not read counts as an empty one: another number than its own.
        let file = File::new(kind, &name, &std::fs::read(path).unwrap_or_default());
        assert_eq!(file.kind, kind, "counted as what it is");
        fingerprint.file(kind.place().1, file.bytes.to_le_bytes());
        found.push(file);
    }
    // Without any the menus have said what is missing (`crate::game_folder`).
    let (number, warning) = if found.is_empty() {
        ("none".to_owned(), None)
    } else {
        (fingerprint.text(), known_files::warning(&known_files::differing(&found)))
    };
    assert!(!number.is_empty(), "something to say");
    assert!(found.is_empty() || number.len() == 9, "two fours");
    Read { number, warning }
}

/// Starts reading the rule files under `here` on a thread, once a process, and prints both
/// numbers when it ends.
pub fn start(here: &Path) {
    if STARTED.set(()).is_err() {
        return;
    }
    let here = here.to_path_buf();
    let reading = move || {
        let found = read(&here);
        eprintln!("Build {BUILD}, data {}", found.number);
        let _ = READ.set(found);
    };
    let spawned = std::thread::Builder::new().name("fingerprint".to_owned()).spawn(reading);
    if let Err(e) = spawned {
        eprintln!("Build {BUILD}; the data files' number was not read: {e}");
    }
    assert!(STARTED.get().is_some(), "once");
    assert_eq!(BUILD.len(), 9, "two fours");
}

/// What the LAN screen shows: "Build 3F2A-91C0, data 77B1-04DE", the second as it is read.
pub fn line() -> String {
    let data = READ.get().map_or("being read", |found| found.number.as_str());
    let line = format!("Build {BUILD}, data {data}");
    assert!(line.contains(BUILD), "the build's number");
    assert!(line.len() < 64, "short enough to read aloud");
    line
}

/// What the person is told of their own files as they host or join a LAN game: none when every
/// one is a copy RustEE knows that plays as NeoEE's, or while they are still being read.
pub fn warning() -> Option<&'static str> {
    let warning = READ.get().and_then(|found| found.warning.as_deref());
    assert!(warning.is_none_or(|text| !text.is_empty()), "words");
    assert!(warning.is_none_or(|text| !text.contains('\n')), "a line of chat");
    warning
}

#[cfg(test)]
mod tests {
    use crate::fingerprint::{CRATES, Fingerprint, source};
    use std::path::Path;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("ee-print-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    /// A workspace of one small file a crate has the same number whatever its line endings and
    /// whatever else lies beside its source, and another once a line of `crates/game` changes
    /// or a file is renamed.
    #[test]
    fn the_source_number_follows_the_source() {
        let root = folder("source");
        let write = |name: &str, text: &str| {
            let path = root.join("crates").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        for name in CRATES {
            write(&format!("{name}/Cargo.toml"), "[package]\n");
            write(&format!("{name}/src/lib.rs"), "mod deep;\n");
        }
        write("game/src/deep/rules.rs", "const DAMAGE: u32 = 7;\n// the end\n");
        let number = || source(&root).unwrap().text();
        let first = number();
        assert_eq!(number(), first, "the same source");
        write("game/src/deep/rules.rs", "const DAMAGE: u32 = 7;\r\n// the end\r\n");
        write("game/src/.DS_Store", "a Mac's");
        write("view/src/lib.rs", "a crate no game depends on");
        assert_eq!(number(), first, "line endings and other files aside");
        write("game/src/deep/rules.rs", "const DAMAGE: u32 = 8;\n// the end\n");
        let changed = number();
        assert_ne!(changed, first, "one line of the rules");
        std::fs::rename(root.join("crates/game/src/deep"), root.join("crates/game/src/other"))
            .unwrap();
        assert_ne!(number(), changed, "a file elsewhere");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The program carries the number of the source in this checkout: `build.rs` ran for it.
    #[test]
    fn the_build_carries_its_sources_number() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(super::BUILD, source(&root).unwrap().text());
    }

    /// The rule files' number follows a file's name and bytes, whatever letters the name is
    /// written in, and says "none" where there are none. The user's own, printed to compare
    /// machines by.
    #[test]
    fn the_data_number_follows_the_rule_files() {
        let root = folder("data");
        let data_of = |root: &Path| super::read(root).number;
        assert_eq!(super::read(&root), super::Read { number: "none".to_owned(), warning: None });
        let db = root.join("game/data/db");
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("dbWorld.dat"), "one").unwrap();
        let first = data_of(&root);
        for beside in ["notes.log", "copy of dbworld.dat", "dbuicontrols.dat"] {
            std::fs::write(db.join(beside), "not a rule").unwrap();
        }
        assert_eq!(data_of(&root), first, "files no game is made from");
        let warning = super::read(&root).warning.expect("no copy known");
        assert!(warning.contains("unit stats"), "{warning}");
        std::fs::remove_file(db.join("dbWorld.dat")).unwrap();
        std::fs::write(db.join("DBWORLD.DAT"), "one").unwrap();
        assert_eq!(data_of(&root), first, "a name in other letters");
        std::fs::write(db.join("DBWORLD.DAT"), "two").unwrap();
        assert_ne!(data_of(&root), first, "other bytes");
        let _ = std::fs::remove_dir_all(&root);
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let begun = std::time::Instant::now();
        let found = super::read(&here);
        eprintln!("Build {}, data {} in {:?}", super::BUILD, found.number, begun.elapsed());
        assert!(found.number == "none" || found.warning.is_none(), "{:?}", found.warning);
        assert_ne!(Fingerprint::NEW.text(), first);
    }
}
