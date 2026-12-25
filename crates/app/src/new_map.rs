//! The blank map the Game Tools menu's Scenario Editor opens on (`notes/interface.md` 15).
//!
//! The original's Scenario Editor button (event 187, control 232) has no handler of its own to
//! read, but the campaign editor's Scenario Editor button (`EEUIECEScenarioEditorOpen` 005c0103)
//! ends in `OpenScenarioEditor_005c016b`: `EnsureScenarioEditorForm_0065b9f5` makes the editor's
//! form and `EEUIManager::StartScenarioEditor` 0065c75d starts a new game of the default name
//! (`EEName`), 15 slots and no scenario file. The port's editor edits a scenario file
//! (`--edit`), so the menus write a flat blank one, as the editor's Map tab does, and the editor
//! opens on it **[port]**: its size and terrain are the Map tab's defaults.

use std::path::{Path, PathBuf};

/// The sides of the blank map in tiles and its terrain, the Map tab's defaults (64 by 64,
/// terrain 3, a plain flat ground) **[port]**.
pub const SIDE: u32 = 64;
pub const TERRAIN: u8 = 3;
/// Where it is written under the install's `game/` folder.
pub const FILE: &str = "game/editor/new-map.scn";

/// Writes the blank map under `root` and returns its path.
pub fn write(root: &Path) -> Result<PathBuf, String> {
    let scratch_bytes = scenario::blank::scratch_bytes(SIDE, SIDE).map_err(|e| format!("{e:?}"))?;
    let mut scratch = vec![0u8; scratch_bytes as usize];
    let mut out = vec![0u8; scratch.len() * 2 + 4096];
    let colours = crate::skirmish::colour_table(root).unwrap_or_default();
    let length = scenario::blank::coloured_scenario(
        (b"New Map", &colours),
        ((SIDE, SIDE), TERRAIN, 1),
        &|_, _| 0,
        &mut scratch,
        &mut out,
    )
    .map_err(|e| format!("new map: {e:?}"))?;
    out.truncate(length as usize);
    let path = root.join(FILE);
    let folder = path.parent().ok_or_else(|| "no folder".to_owned())?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    std::fs::write(&path, &out).map_err(|e| format!("{}: {e}", path.display()))?;
    assert!(path.starts_with(root), "under the install");
    assert_eq!(out.len(), length as usize, "the whole scenario written");
    Ok(path)
}

#[cfg(test)]
mod tests {
    /// The blank map is written under the root as a scenario whose leading length counts the
    /// rest, and writing it again gives the same bytes.
    #[test]
    fn the_blank_map_is_written() {
        let root = std::env::temp_dir().join(format!("ee-new-map-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = super::write(&root).unwrap();
        assert!(path.ends_with("game/editor/new-map.scn"), "its place");
        let bytes = std::fs::read(&path).unwrap();
        let leading = u32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert_eq!(leading as usize + 4, bytes.len(), "the leading length counts the rest");
        assert_eq!(super::write(&root).unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "one file, one content");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A root that cannot hold the folder (a file where the folder would be) is an error,
    /// not a panic, and leaves no map.
    #[test]
    fn an_unwritable_root_is_an_error() {
        let root = std::env::temp_dir().join(format!("ee-new-map-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("game"), b"in the way").unwrap();
        let error = super::write(&root).expect_err("the folder cannot be made");
        assert!(error.contains("game"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The blank map reads back as a scenario of the map's size.
    #[test]
    fn the_blank_map_reads_back() {
        let root = std::env::temp_dir().join(format!("ee-new-map-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bytes = std::fs::read(super::write(&root).unwrap()).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).expect("a scenario the reader takes");
        assert!(parsed.header_bytes.len() < bytes.len());
        let _ = std::fs::remove_dir_all(&root);
    }
}
