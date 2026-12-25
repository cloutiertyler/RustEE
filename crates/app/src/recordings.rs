//! Every LAN game records itself **[port]**: with no `--record` asked, the program keeps the game
//! as `game/recordings/LAN` and the date, and beside it a copy of the scenario or saved game it
//! started from, under the same name. An automatic save is soon trimmed or written over, and a
//! recording says nothing without the very file it began with. `notes/private/parity-runbook.md`
//! 17 says
//! how a recording leads to the first tick on which NeoEE went another way.

use std::path::{Path, PathBuf};

/// Where the recordings are kept, below the game's folder.
pub const FOLDER: &str = "game/recordings";
const PREFIX: &str = "LAN";
const EXTENSION: &str = "rec";
/// The games kept: an evening's many times over, at a few megabytes each.
const GAMES_MAX: usize = 60;
/// The most files looked at when the folder is trimmed.
const FILES_MAX: usize = 4096;

/// The recording's path for a LAN game starting at `seconds` since 1970, its folder made, the
/// oldest games' files gone and `started`, the file it starts from, copied beside it. The game
/// is never held up: whatever cannot be done is said on the terminal, and left out.
pub fn begin(here: &Path, seconds: u64, started: Option<&Path>) -> Option<String> {
    let folder = here.join(FOLDER);
    if let Err(error) = std::fs::create_dir_all(&folder) {
        eprintln!("recording: {}: {error}", folder.display());
        return None;
    }
    trim(&folder, GAMES_MAX - 1);
    let stem = crate::quick_save::stamped(PREFIX, seconds);
    let path = folder.join(format!("{stem}.{EXTENSION}"));
    if let Some(from) = started {
        let kind = from.extension().unwrap_or_default().to_string_lossy();
        let copy = folder.join(format!("{stem}.{kind}"));
        assert_ne!(copy, path, "a start is no recording");
        if let Err(error) = std::fs::copy(from, &copy) {
            eprintln!("recording: {}: {error}", copy.display());
        }
    }
    assert!(stem.starts_with(PREFIX), "named as the trim lists them");
    path.to_str().map(str::to_owned)
}

/// Deletes the files of all but the newest `keep` games in `folder`: those named as [`begin`]
/// names them, whose names sort by their dates.
fn trim(folder: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let named = |path: &PathBuf| {
        let stem = path.file_stem()?.to_str()?;
        let dated = stem.len() == PREFIX.len() + 25 && stem.starts_with(PREFIX);
        dated.then(|| stem.to_owned())
    };
    let files: Vec<(String, PathBuf)> = entries
        .flatten()
        .take(FILES_MAX)
        .filter_map(|entry| Some((named(&entry.path())?, entry.path())))
        .collect();
    let mut games: Vec<&String> = files.iter().map(|(stem, _)| stem).collect();
    games.sort();
    games.dedup();
    let old = &games[..games.len().saturating_sub(keep)];
    for (_, path) in files.iter().filter(|(stem, _)| old.contains(&stem)) {
        if let Err(error) = std::fs::remove_file(path) {
            eprintln!("recording: {}: {error}", path.display());
        }
    }
    assert!(games.len() <= files.len(), "a file a game at least");
    assert!(old.len() + keep >= games.len(), "the newest stay");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game's recording is named by its date with the file it began from beside it, and only
    /// the oldest games' files go when there are too many; other files in the folder stay.
    #[test]
    fn the_newest_games_are_kept_with_their_starts() {
        let here = std::env::temp_dir().join(format!("ee-recordings-{}", std::process::id()));
        let folder = here.join(FOLDER);
        std::fs::create_dir_all(&folder).unwrap();
        let start = here.join("AutoSave x.ees");
        std::fs::write(&start, b"the start").unwrap();
        std::fs::write(folder.join("mine.rec"), b"kept").unwrap();
        let mut paths = Vec::new();
        for day in 0..=GAMES_MAX as u64 {
            let path = begin(&here, 1_766_500_000 + day * 86_400, Some(&start)).unwrap();
            std::fs::write(&path, b"a game").unwrap();
            paths.push(PathBuf::from(path));
        }
        assert!(!paths[0].exists() && !paths[0].with_extension("ees").exists(), "the oldest went");
        for path in &paths[1..] {
            assert!(path.exists(), "{path:?}");
            assert_eq!(std::fs::read(path.with_extension("ees")).unwrap(), b"the start");
        }
        assert!(folder.join("mine.rec").exists(), "nobody else's file is touched");
        std::fs::remove_dir_all(&here).unwrap();
    }
}
