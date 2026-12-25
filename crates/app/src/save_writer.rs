//! Saved games packed and written beside the game: a save gathers the world's chunks between two
//! ticks, on the game's thread, and their packing and the file's writing, which take longer,
//! run on a thread of their own, so that a save holds no frame. One runs at a time, each after
//! the one before it; whatever reads the saved games' folder waits for them ([`finish`]), and
//! so does the program's end. A file is written under another name and renamed when it is
//! whole, so that a crash leaves the save it would have replaced.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

/// The last writing under way, which waits for those before it, and what went wrong since
/// [`failures`] was last asked.
struct Writing {
    last: Option<JoinHandle<()>>,
    failed: Vec<String>,
}

static WRITING: Mutex<Writing> = Mutex::new(Writing { last: None, failed: Vec::new() });
/// Failures kept at most, for a player who never looks.
const FAILED_MAX: usize = 16;

fn writing() -> MutexGuard<'static, Writing> {
    let held = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(held.failed.len() <= FAILED_MAX, "a bounded list");
    held
}

/// Runs `job` after those given before it; what it fails with is kept for [`failures`].
pub fn after(job: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let mut held = writing();
    let before = held.last.take();
    held.last = Some(std::thread::spawn(move || {
        if let Some(before) = before {
            let _ = before.join();
        }
        if let Err(error) = job() {
            eprintln!("saved game: {error}");
            let mut held = writing();
            if held.failed.len() < FAILED_MAX {
                held.failed.push(error);
            }
        }
    }));
    assert!(held.last.is_some(), "under way");
    assert!(held.failed.len() <= FAILED_MAX, "a bounded list");
}

/// Waits until every file given so far is written.
pub fn finish() {
    let last = writing().last.take();
    if let Some(last) = last {
        assert_ne!(last.thread().id(), std::thread::current().id(), "a writer waits for no other");
        let _ = last.join();
    }
}

/// What went wrong since the last call.
pub fn failures() -> Vec<String> {
    let failed = std::mem::take(&mut writing().failed);
    assert!(failed.len() <= FAILED_MAX, "a bounded list");
    assert!(failed.iter().all(|f| !f.is_empty()), "each says why");
    failed
}

/// Writes `bytes` to `path`, whole or not at all.
pub fn whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(said)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    let part = path.with_file_name(name);
    std::fs::write(&part, bytes).map_err(said)?;
    std::fs::rename(&part, path).map_err(said)?;
    assert!(!bytes.is_empty(), "a header at least");
    assert_ne!(part, path, "another name");
    assert_eq!(part.parent(), path.parent(), "in the same folder, so that the rename is one step");
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Files given one after another are all written, in order, once waited for; one that
    /// cannot be is said once. The trim given after an automatic save that failed still runs, and
    /// with no new file beside them the newest kept are the whole ones (004b890f).
    #[test]
    fn saves_are_written_in_order() {
        let folder = std::env::temp_dir().join(format!("ee-writer-{}", std::process::id()));
        let path = folder.join("a.ees");
        for byte in 1..=5u8 {
            let path = path.clone();
            super::after(move || super::whole(&path, &[byte; 100]));
        }
        super::finish();
        assert_eq!(std::fs::read(&path).unwrap(), [5u8; 100], "the last one's");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "no part left");
        let under = path.join("no folder.ees");
        super::after(move || super::whole(&under, &[1]));
        super::finish();
        let said = super::failures();
        assert!(said.iter().any(|s| s.contains("no folder")), "said: {said:?}");
        assert!(!super::failures().iter().any(|s| s.contains("no folder")), "once");
        let saves = folder.join("saves");
        let names = ["AutoSave 1.ees", "AutoSave 2.ees", "AutoSave 3.ees"].map(|n| saves.join(n));
        for name in &names {
            super::whole(name, &[1]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let failing = names[0].join("AutoSave 4.ees");
        super::after(move || super::whole(&failing, &[1]));
        let trimmed = saves.clone();
        super::after(move || {
            crate::autosave::trim(&trimmed, 2);
            Ok(())
        });
        super::finish();
        assert_eq!(names.map(|n| n.exists()), [false, true, true], "trimmed after the failure");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
