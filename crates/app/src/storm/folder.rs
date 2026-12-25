//! A storm's own `game` folder: a copy of the person's in the temporary folder, so that what the
//! storm saves, deletes and sets is never theirs. On a Mac the copies share the originals' bytes
//! (`clonefile`, which `std::fs::copy` uses), so one takes a second and no room.

#![cfg(test)]

use std::path::{Path, PathBuf};

/// What a game needs of the person's folder.
const COPIED: [&str; 3] = ["data", "installed", "campaigns"];

/// The repository, whose `game/` holds the person's files.
pub fn root() -> PathBuf {
    let asked = super::asked("ROOT").map(PathBuf::from);
    asked.unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

/// Whether the person's files are there, on a system whose copies cost nothing.
pub fn has_game() -> bool {
    let game = root().join("game");
    cfg!(target_os = "macos")
        && game.join("data/db").exists()
        && game.join("data/textures").exists()
        && root().join(crate::skirmish::SCRIPTS).exists()
}

/// A folder holding a copy of `game`, removed when it is let go.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(root: &Path) -> std::io::Result<Folder> {
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("ee-storm-{}-{number}", std::process::id());
        let folder = Folder(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        for name in COPIED {
            let from = root.join("game").join(name);
            if from.exists() {
                copy(&from, &folder.0.join("game").join(name))?;
            }
        }
        // The game's strings, wherever the person's files have them.
        let strings = folder.0.join("game/installed/Empire Earth/Language.dll");
        if let (false, Some(bytes)) = (strings.exists(), crate::hud::language_dll(root)) {
            std::fs::create_dir_all(strings.parent().expect("a folder"))?;
            std::fs::write(&strings, bytes)?;
        }
        Ok(folder)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let (from, name) = entry.map(|e| (e.path(), e.file_name()))?;
        if from.is_dir() {
            copy(&from, &to.join(name))?;
        } else {
            std::fs::copy(&from, to.join(name))?;
        }
    }
    Ok(())
}
