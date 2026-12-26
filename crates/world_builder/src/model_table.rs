//! The model table the simulation reads (`game::models`), from the user's models: every graphic, its base model (`dbgraphics`' `graphic_model`) and its
//! fourteen animations' (`graphic_animation_model`, the base model's where empty), read from
//! `game/data/models`. A file that is missing or unreadable is no model, as the original's
//! failed load leaves a null model.
//!
//! The table borrows the files and the parsed models for the whole run, so they are leaked:
//! every command that builds a world builds the table once.

use game::classes::Class;
use game::models::{
    ANIMATIONS, Graphic, LOADERS_MAX, Mount, NO_SHARED, NONE, SHARED_MAX, Shared, Table,
    VARIANTS_MAX,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The most mounts the table holds over every graphic.
const MOUNTS_MAX: usize = 1 << 16;

/// A graphic's model file names: the base model, then each animation's (empty for none).
type Names = (String, [String; ANIMATIONS]);

/// The model names of every graphic in `graphics` (`dbgraphics.dat`), by position.
fn names(graphics: &[u8]) -> Result<Vec<Names>, String> {
    let base = crate::files::base;
    let mut names: Vec<Names> = Vec::new();
    let mut animation = 0usize;
    db::variable::frame("dbgraphics.dat", graphics, &mut |piece| match piece.kind {
        "graphic_model" => {
            names.push((base(piece.record.bytes), Default::default()));
            animation = 0;
        }
        "graphic_animation_model" => {
            if let Some(last) = names.last_mut().filter(|_| animation < ANIMATIONS) {
                last.1[animation] = base(piece.record.bytes);
            }
            animation += 1;
        }
        _ => {}
    })
    .map_err(|e| format!("dbgraphics: {e:?}"))?;
    assert!(names.len() <= game::models::GRAPHIC_COUNT_MAX, "graphics the table can name");
    assert!(names.iter().all(|n| !n.0.contains(['\\', '/'])), "base names");
    Ok(names)
}

/// The model files `graphics` names, each once, in small letters and without their extension:
/// those the table opens.
pub fn file_names(graphics: &[u8]) -> Result<BTreeSet<String>, String> {
    let every = names(graphics)?.into_iter().flat_map(|(base, others)| {
        std::iter::once(base).chain(others).filter(|name| !name.is_empty())
    });
    let every: BTreeSet<String> = every.collect();
    assert!(every.iter().all(|n| *n == n.to_lowercase()), "in small letters");
    assert!(!every.contains(""), "names");
    Ok(every)
}

/// Builds the table for the graphics `classes` draw with, reading `root/game/data/models`.
pub fn model_table(
    root: &Path,
    graphics: &[u8],
    classes: &[Class],
) -> Result<&'static Table<'static>, String> {
    let names = names(graphics)?;
    // Every graphic, not only those the present classes start with: a tech may install
    // another (an upgrade's graphic), a foundation shows its construction object's, and every
    // peer must hold the same table. A graphic no present class starts with that cannot be
    // described is left without models rather than failing the table.
    let used: BTreeSet<u32> = classes
        .iter()
        .filter(|c| c.present)
        .filter_map(|c| u32::try_from(c.graphic).ok())
        .collect();
    let every = 0..u32::try_from(names.len()).map_err(|_| "too many graphics".to_owned())?;
    let mut files: BTreeMap<String, u16> = BTreeMap::new();
    let mut models: Vec<model::Model<'static>> = Vec::new();
    let mut load = |name: &str| -> Result<u16, String> {
        if name.is_empty() {
            return Ok(NONE);
        }
        if let Some(at) = files.get(name) {
            return Ok(*at);
        }
        let path = root.join(format!("game/data/models/{name}.cem"));
        // Converted, and with the frame map its first load gives it (`game::model_skips`).
        let at = match crate::model_files::read(root, name) {
            Some(bytes) => {
                let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                let (parsed, _) =
                    model::Model::parse(bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
                models.push(parsed);
                u16::try_from(models.len() - 1).map_err(|_| "too many models".to_owned())?
            }
            None => NONE,
        };
        files.insert(name.to_owned(), at);
        Ok(at)
    };
    let mut described = vec![Graphic::default(); names.len()];
    let mut indices: Vec<(usize, u16, [u16; ANIMATIONS])> = Vec::new();
    for graphic in every {
        let Some((base_name, animation_names)) = names.get(graphic as usize) else { continue };
        let mut read = || -> Result<(u16, [u16; ANIMATIONS]), String> {
            let base = load(base_name)?;
            let mut animations = [base; ANIMATIONS];
            for (slot, name) in animations.iter_mut().zip(animation_names) {
                if !name.is_empty() {
                    *slot = load(name)?;
                }
            }
            Ok((base, animations))
        };
        match read() {
            Ok((base, animations)) => indices.push((graphic as usize, base, animations)),
            Err(e) if used.contains(&graphic) => return Err(e),
            Err(_) => {}
        }
    }
    let (shared, shared_of) = shared_variants(root, graphics, &files, &mut models)?;
    let models: &'static [model::Model<'static>] = Box::leak(models.into_boxed_slice());
    let mut mounts = vec![Mount::default(); MOUNTS_MAX];
    let mut used_mounts = 0usize;
    for (graphic, base, animations) in indices {
        let first = u32::try_from(used_mounts).map_err(|_| "too many mounts".to_owned())?;
        let found =
            game::models::describe(models, base, animations, first, &mut mounts[used_mounts..]);
        let (description, written) = match found {
            Ok(found) => found,
            Err(e) if used.contains(&u32::try_from(graphic).unwrap_or(u32::MAX)) => {
                return Err(format!("graphic {graphic}: {e:?}"));
            }
            Err(_) => continue,
        };
        described[graphic] = description;
        used_mounts += written;
    }
    mounts.truncate(used_mounts);
    let mut table = Table::new(
        models,
        Box::leak(described.into_boxed_slice()),
        Box::leak(mounts.into_boxed_slice()),
    );
    table.shared = Box::leak(shared.into_boxed_slice());
    table.shared_of = Box::leak(shared_of.into_boxed_slice());
    table.stalks = crate::tables::farm_stalks(root)?;
    assert!(table.graphics.len() <= game::models::GRAPHIC_COUNT_MAX);
    assert!(table.mounts.len() <= MOUNTS_MAX);
    Ok(Box::leak(Box::new(table)))
}

/// The order-dependent files' variants (`game::models::Shared`): for each file
/// [`crate::model_files::shared_files`] finds and the table loaded, its other maps' versions
/// appended to `models`, and each loading graphic's variant; with each model's place among
/// them (`Table::shared_of`).
fn shared_variants(
    root: &Path,
    graphics: &[u8],
    files: &BTreeMap<String, u16>,
    models: &mut Vec<model::Model<'static>>,
) -> Result<(Vec<Shared>, Vec<u8>), String> {
    let mut shared: Vec<Shared> = Vec::new();
    for file in crate::model_files::shared_files(graphics) {
        let Some(&first) = files.get(&file.name).filter(|at| **at != NONE) else { continue };
        if shared.len() == SHARED_MAX {
            return Err("too many order-dependent model files".to_owned());
        }
        let mut entry = Shared { variant_count: 1, ..Shared::default() };
        entry.variants[0] = first;
        let path = root.join(format!("game/data/models/{}.cem", file.name));
        for map in file.maps.iter().skip(1).take(VARIANTS_MAX - 1) {
            let raw = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut bytes = crate::model_files::converted(raw);
            if model::skip_frames(&mut bytes, map).is_err() {
                eprintln!("{}: a frame map does not fit; loaded without it", path.display());
            }
            let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
            let (parsed, _) =
                model::Model::parse(bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
            models.push(parsed);
            let at = u16::try_from(models.len() - 1).map_err(|_| "too many models".to_owned())?;
            entry.variants[usize::from(entry.variant_count)] = at;
            entry.variant_count += 1;
        }
        for &(graphic, variant) in file.loaders.iter().filter(|l| l.1 < entry.variant_count) {
            if usize::from(entry.loader_count) < LOADERS_MAX {
                entry.loaders[usize::from(entry.loader_count)] = (graphic, variant);
                entry.loader_count += 1;
            }
        }
        shared.push(entry);
    }
    let mut shared_of = vec![NO_SHARED; models.len()];
    for (slot, entry) in shared.iter().enumerate() {
        shared_of[usize::from(entry.variants[0])] = u8::try_from(slot).expect("within SHARED_MAX");
    }
    assert!(shared.len() <= SHARED_MAX, "a bounded list");
    assert!(shared.iter().all(|s| s.variant_count >= 1), "a variant each");
    Ok((shared, shared_of))
}

/// [`model_table`] once per data folder, kept for the process like the scripts.
pub fn cached(
    root: &Path,
    graphics: &[u8],
    classes: &[Class],
) -> Result<&'static Table<'static>, String> {
    type Loaded = BTreeMap<std::path::PathBuf, &'static Table<'static>>;
    static LOADED: std::sync::Mutex<Loaded> = std::sync::Mutex::new(Loaded::new());
    let mut loaded = LOADED.lock().map_err(|_| "the models' lock".to_string())?;
    if let Some(table) = loaded.get(root) {
        return Ok(table);
    }
    let table = model_table(root, graphics, classes)?;
    loaded.insert(root.to_path_buf(), table);
    assert!(loaded.contains_key(root), "kept");
    assert!(!table.graphics.is_empty(), "graphics described");
    Ok(table)
}
