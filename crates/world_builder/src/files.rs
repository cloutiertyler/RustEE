//! The user's files: a database by name, a folder's files by stem, and the names the databases
//! give files.

use std::collections::BTreeMap;
use std::path::Path;

/// The most files a folder read whole may hold.
const FOLDER_FILES_MAX: usize = 10_000;

/// The database `name` (`dbobjects.dat`) under `root`. An empty file is a bad install's: an
/// error for the caller.
pub fn database(root: &Path, name: &str) -> Result<Vec<u8>, String> {
    assert!(name.ends_with(".dat"), "a database");
    let path = root.join("game/data/db").join(name);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{}: empty", path.display()));
    }
    assert!(path.ends_with(name), "the table asked for");
    Ok(bytes)
}

/// Every file of `folder` with `extension`, whatever its case, by its stem in lower case, as
/// the game finds a file whatever the case it is asked in. Windows holds one file of a name; a
/// file system that tells cases apart can hold two, and which of them is the game's nothing
/// says: two that differ are refused, and two alike are one. So the answer never depends on the
/// order the folder lists them in.
pub fn by_stem(folder: &Path, extension: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let said = |e: std::io::Error| format!("{}: {e}", folder.display());
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for entry in std::fs::read_dir(folder).map_err(said)?.take(FOLDER_FILES_MAX) {
        let path = entry.map_err(said)?.path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
            continue;
        }
        let Some(stem) = path.file_stem() else { continue };
        let stem = stem.to_string_lossy().to_lowercase();
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if files.get(&stem).is_some_and(|held| *held != bytes) {
            return Err(format!(
                "{}: two different files are named {stem}.{extension} but for their case",
                folder.display()
            ));
        }
        files.insert(stem, bytes);
    }
    assert!(files.keys().all(|stem| *stem == stem.to_lowercase()), "keys in lower case");
    assert!(files.len() <= FOLDER_FILES_MAX, "a bounded folder");
    Ok(files)
}

/// The file name a game path names: its last part, lower case.
pub fn base(path: &[u8]) -> String {
    let text = String::from_utf8_lossy(path);
    let path = text.split('\0').next().unwrap_or("");
    let name = path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    assert!(!name.contains(['\\', '/']), "one part");
    assert!(!name.contains('\0'), "names end at the first NUL");
    name
}

/// A name with case, spaces, dashes and underscores dropped, as the random maps' scripts' names
/// are matched to the databases'.
pub fn normalized(name: &[u8]) -> Vec<u8> {
    let text = name.split(|b| *b == 0).next().unwrap_or(&[]);
    let kept: Vec<u8> = text
        .iter()
        .filter(|b| !matches!(b, b' ' | b'-' | b'_'))
        .map(u8::to_ascii_lowercase)
        .collect();
    assert!(kept.len() <= text.len(), "only dropped from");
    assert!(kept.iter().all(|b| !b.is_ascii_uppercase() && *b != b' '), "normalized");
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of three scripts and another file: the scripts by stem in lower case; a second
    /// file of a name in another case is one file when alike and refused when not. Skips the
    /// second half where the file system holds one file of a name.
    #[test]
    fn a_folder_reads_alike_in_any_order() {
        let folder = std::env::temp_dir().join(format!("ee-by-stem-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, bytes) in [("Walk.tai", "w"), ("fight.TAI", "f"), ("a.txt", "no")] {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
        let files = by_stem(&folder, "tai").unwrap();
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(names, ["fight", "walk"]);
        assert_eq!(files["walk"], b"w");
        std::fs::write(folder.join("WALK.tai"), "w").unwrap();
        let apart = std::fs::read_dir(&folder).unwrap().count() == 4;
        assert_eq!(by_stem(&folder, "tai").unwrap().len(), 2, "two alike are one");
        std::fs::write(folder.join("WALK.tai"), "other").unwrap();
        let read = by_stem(&folder, "tai");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(read.is_err(), apart, "two that differ are refused");
        assert!(by_stem(&folder, "tai").is_err(), "no folder");
    }

    #[test]
    fn names_are_matched_without_their_dress() {
        assert_eq!(base(b"Models\\Men\\Citizen_01\0junk"), "citizen_01");
        assert_eq!(normalized(b"Dark Grass-Two_b\0x"), b"darkgrasstwob");
    }
}
