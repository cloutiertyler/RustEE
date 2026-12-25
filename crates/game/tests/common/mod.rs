//! What the user-data tests share: the turret table read from the user's models, as the edges
//! read it (`crates/app/src/sim.rs`, `tools/xtask/src/play_command.rs`, through
//! `view::turrets`, which `game` cannot depend on).

use game::classes::Class;
use game::turrets::{TURRETS_MAX, Table, Turret};
use std::{fs, path::Path};

/// Every graphic's turrets: the base model of each graphic a present class draws with or a tech
/// effect installs (`dbgraphics`' `graphic_model`, under `data/models` of `game`), its `turret_`
/// parts.
/// `None` without the user's files.
pub fn turrets(game: &Path, classes: &[Class]) -> Option<Box<Table>> {
    let graphics = fs::read(game.join("data/db/dbgraphics.dat")).ok()?;
    let mut names: Vec<String> = Vec::new();
    db::variable::frame("dbgraphics.dat", &graphics, &mut |piece| {
        if piece.kind == "graphic_model" {
            let text = String::from_utf8_lossy(piece.record.bytes);
            let path = text.split('\0').next().unwrap_or("");
            names.push(path.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase());
        }
    })
    .ok()?;
    let mut effects = vec![game::effects::Effect::default(); game::effects::EFFECT_COUNT_MAX];
    let effects_file = fs::read(game.join("data/db/dbeffects.dat")).ok()?;
    game::effects::load_effects(&effects_file, &mut effects).ok()?;
    let installed = game::media::installed_graphics(&effects).filter_map(|g| u32::try_from(g).ok());
    let used: std::collections::BTreeSet<u32> = classes
        .iter()
        .filter(|c| c.present)
        .filter_map(|c| u32::try_from(c.graphic).ok())
        .chain(installed)
        .collect();
    let mut table = Box::new(Table::new());
    for graphic in used {
        let Some(name) = names.get(graphic as usize).filter(|n| !n.is_empty()) else { continue };
        let Ok(bytes) = fs::read(game.join(format!("data/models/{name}.cem"))) else { continue };
        let (model, _) = model::Model::parse(&bytes).ok()?;
        let mut parts = [model::TurretPart::default(); TURRETS_MAX];
        let count = model::turret_parts(&model, &mut parts) as usize;
        assert!(count <= TURRETS_MAX, "{name}: a bounded graphic");
        let turrets: Vec<Turret> = parts[..count]
            .iter()
            .map(|p| Turret { point: p.point, rotation: p.rotation })
            .collect();
        if !turrets.is_empty() {
            table.add(graphic, &turrets).unwrap();
        }
    }
    Some(table)
}
