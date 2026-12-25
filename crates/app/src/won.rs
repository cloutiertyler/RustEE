//! The WON lobby's screens, which Empire Earth shows for LAN play (`notes/neoee_host.md`
//! 9):
//! the scripts under `Data\WONLobby Resources` read and run into components, laid out and
//! drawn as the lobby draws them. The LAN screen's tabs (the game list, the game room), the
//! dialogs, and Empire Earth's own controls on them (`WONAPI::EELobby*`) are built here from
//! the user's files, so a theme the user installs (NeoEE's) is drawn as it is written.

pub mod build;
pub mod controls;
pub mod dialogs;
pub mod draw;
pub mod game;
pub mod game_rows;
pub mod input;
pub mod lan;
pub mod lan_folders;
pub mod options;
pub mod peer;
pub mod playing;
pub mod progress;
pub mod props;
pub mod room;
pub mod script;
pub mod scroll;
pub mod skin;
pub mod tree;

use std::path::PathBuf;

/// The lobby's resource folder in the user's install, if present; the app reads NeoEE's
/// (`lan_folders`).
#[cfg(test)]
pub fn resource_folder(here: &std::path::Path) -> Option<PathBuf> {
    let candidates = [
        here.join("game/installed/Empire Earth/Data/WONLobby Resources"),
        here.join("game/data/WONLobby Resources"),
    ];
    let found = candidates.into_iter().find(|p| p.join("_LobbyMaster.cfg").exists());
    assert!(found.as_ref().is_none_or(|p| p.is_dir()), "a folder");
    found
}

/// The scripts and images of a folder, found whatever the case of the names the scripts
/// write, with either slash, `.\` dropped.
pub struct FolderFiles {
    pub root: PathBuf,
}

impl build::Files for FolderFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let cleaned = path.replace('\\', "/");
        let mut at = self.root.clone();
        for part in cleaned.split('/').filter(|p| !p.is_empty() && *p != ".") {
            // The game's scripts name `.\WONLobby Resources\...` from the data folder.
            if part.eq_ignore_ascii_case("WONLobby Resources") && at == self.root {
                continue;
            }
            let exact = at.join(part);
            if exact.exists() {
                at = exact;
                continue;
            }
            let entries = std::fs::read_dir(&at).ok()?;
            let found = entries.flatten().map(|e| e.path()).find(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(part))
            })?;
            at = found;
        }
        let bytes = std::fs::read(&at).ok()?;
        assert!(at.starts_with(&self.root), "inside the resources");
        Some(bytes)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod build_tests;
