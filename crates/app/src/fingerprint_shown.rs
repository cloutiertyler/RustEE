//! The two numbers people compare before a LAN game (`notes/neoee_host.md`): the build's,
//! made
//! as the program was compiled (`crate::fingerprint`, `build.rs`), and the rule files', read
//! once on a thread of its own, since the models alone are 80 MB. Both are shown on this
//! screen alone and never sent.

use crate::fingerprint::{Fingerprint, files};
use std::path::Path;
use std::sync::OnceLock;

/// The build's number.
pub const BUILD: &str = env!("EE_BUILD");

/// The user's files a world is made and played by, by folder and extension: the databases, the
/// civilizations, the unit AI scripts, the models (places on them are where shots leave and
/// units stand) and the random map scripts.
const RULES: [(&str, &str); 5] = [
    ("game/data/db", "dat"),
    ("game/data/civilizations", "civ"),
    ("game/data/unit ai scripts", "tai"),
    ("game/data/models", "cem"),
    (world_builder::map::SCRIPTS, "rmv"),
];

/// The rule files' number once read.
static DATA: OnceLock<String> = OnceLock::new();
/// Whether the reading has started.
static STARTED: OnceLock<()> = OnceLock::new();

/// The number of the rule files under `here`: each file's name in small letters (Windows keeps
/// no difference) and its bytes. "none" without any.
fn data_of(here: &Path) -> String {
    let mut fingerprint = Fingerprint::NEW;
    let mut count = 0u32;
    for (folder, extension) in RULES {
        let found = files(&here.join(folder), extension);
        let mut found: Vec<_> = found.into_iter().map(|(n, p)| (n.to_lowercase(), p)).collect();
        found.sort();
        for (name, path) in found {
            let name = format!("{extension}/{name}");
            // A file that does not read counts as an empty one: another number than its own.
            fingerprint.file(&name, std::fs::read(path).unwrap_or_default());
            count += 1;
        }
    }
    let text = if count == 0 { "none".to_owned() } else { fingerprint.text() };
    assert!(!text.is_empty(), "something to say");
    assert!(count == 0 || text.len() == 9, "two fours");
    text
}

/// Starts reading the rule files under `here` on a thread, once a process, and prints both
/// numbers when it ends.
pub fn start(here: &Path) {
    if STARTED.set(()).is_err() {
        return;
    }
    let here = here.to_path_buf();
    let read = move || {
        let data = data_of(&here);
        eprintln!("Build {BUILD}, data {data}");
        let _ = DATA.set(data);
    };
    let spawned = std::thread::Builder::new().name("fingerprint".to_owned()).spawn(read);
    if let Err(e) = spawned {
        eprintln!("Build {BUILD}; the data files' number was not read: {e}");
    }
    assert!(STARTED.get().is_some(), "once");
    assert_eq!(BUILD.len(), 9, "two fours");
}

/// What the LAN screen shows: "Build 3F2A-91C0, data 77B1-04DE", the second as it is read.
pub fn line() -> String {
    let data = DATA.get().map_or("being read", String::as_str);
    let line = format!("Build {BUILD}, data {data}");
    assert!(line.contains(BUILD), "the build's number");
    assert!(line.len() < 64, "short enough to read aloud");
    line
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
        assert_eq!(super::data_of(&root), "none");
        let db = root.join("game/data/db");
        std::fs::create_dir_all(&db).unwrap();
        std::fs::write(db.join("dbA.dat"), "one").unwrap();
        let first = super::data_of(&root);
        std::fs::write(db.join("notes.log"), "not a rule").unwrap();
        assert_eq!(super::data_of(&root), first);
        std::fs::remove_file(db.join("dbA.dat")).unwrap();
        std::fs::write(db.join("DBA.DAT"), "one").unwrap();
        assert_eq!(super::data_of(&root), first, "a name in other letters");
        std::fs::write(db.join("DBA.DAT"), "two").unwrap();
        assert_ne!(super::data_of(&root), first, "other bytes");
        let _ = std::fs::remove_dir_all(&root);
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let begun = std::time::Instant::now();
        let data = super::data_of(&here);
        eprintln!("Build {}, data {data} in {:?}", super::BUILD, begun.elapsed());
        assert_ne!(Fingerprint::NEW.text(), first);
    }
}
