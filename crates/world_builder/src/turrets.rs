//! Every graphic's turrets (`game::turrets`), from the user's models.

use crate::files;
use game::classes::Class;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The table: the base model (`dbgraphics`' `graphic_model`, under `game/data/models`) of each
/// graphic a class draws with or a tech effect installs (`game::media::installed_graphics`),
/// read for its `turret_` parts (`game::turret_models`). A missing model has none, as the scene
/// draws nothing for it. Built once per data folder and kept for the process, like the scripts.
pub fn cached(
    root: &Path,
    graphics: &[u8],
    (classes, effects): (&[Class], &[game::effects::Effect]),
) -> Result<&'static game::turrets::Table, String> {
    static LOADED: std::sync::Mutex<BTreeMap<PathBuf, &'static game::turrets::Table>> =
        std::sync::Mutex::new(BTreeMap::new());
    let mut loaded = LOADED.lock().map_err(|_| "the turrets' lock".to_string())?;
    if let Some(table) = loaded.get(root) {
        return Ok(table);
    }
    let mut names: Vec<String> = Vec::new();
    db::variable::frame("dbgraphics.dat", graphics, &mut |piece| {
        if piece.kind == "graphic_model" {
            names.push(files::base(piece.record.bytes));
        }
    })
    .map_err(|e| format!("dbgraphics: {e:?}"))?;
    let used: BTreeSet<u32> = classes
        .iter()
        .filter(|c| c.present)
        .filter_map(|c| u32::try_from(c.graphic).ok())
        .chain(game::media::installed_graphics(effects).filter_map(|g| u32::try_from(g).ok()))
        .collect();
    let mut table = Box::new(game::turrets::Table::new());
    for graphic in used {
        let Some(name) = names.get(graphic as usize).filter(|n| !n.is_empty()) else { continue };
        let path = root.join(format!("game/data/models/{name}.cem"));
        let Ok(bytes) = std::fs::read(&path) else { continue };
        game::turret_models::add(&mut table, graphic, &bytes)
            .map_err(|e| format!("{}: {e:?}", path.display()))?;
    }
    let table: &'static game::turrets::Table = Box::leak(table);
    loaded.insert(root.to_path_buf(), table);
    assert!(table.count() as usize <= game::turrets::PARTS_MAX, "a bounded table");
    assert!(names.len() <= game::turrets::GRAPHIC_COUNT_MAX, "graphics the table can name");
    Ok(table)
}
