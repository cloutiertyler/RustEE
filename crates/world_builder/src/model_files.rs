//! The models' files (`game/data/models/*.cem`) as the engine holds them once loaded: a legacy
//! one made into the current layout (`GEModel::ConvertLegacyModel`, `model::convert_legacy`),
//! with its vertices split by texture coordinate and its owner's colour on a material of its
//! own. Everything that draws a model, and the simulation's model table, takes it from here.

/// The converted bytes of `file`, or `file` itself when it holds no legacy model or does not
/// parse (which the caller then finds).
pub fn converted(file: Vec<u8>) -> Vec<u8> {
    let Ok(Some(needs)) = model::conversion_needs(&file) else { return file };
    let mut words = vec![0u32; needs.words as usize];
    let mut out = vec![0u8; needs.bytes as usize];
    let Ok(length) = model::convert_legacy(&file, &mut words, &mut out) else { return file };
    assert!(length <= needs.bytes, "inside what was asked for");
    assert!(length > 0, "a model");
    out.truncate(length as usize);
    out
}

/// The model `name` (a base name), converted and with its frame map applied ([`held`]);
/// `None` when there is no such file.
pub fn read(root: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    assert!(name.len() < 260, "a file name");
    assert!(!name.contains(['\\', '/']), "a base name");
    let file = std::fs::read(root.join(format!("game/data/models/{name}.cem"))).ok()?;
    Some(held(root, name, converted(file)))
}

/// `file`, the converted model `name`, as the engine holds it once loaded with the frame map
/// it is first loaded with (`model::skip_frames`, [`file_skips`]): the frames of the
/// animations played at half their frames show their neighbours'. A file the map cannot be
/// applied to is kept as it is.
fn held(root: &std::path::Path, name: &str, mut file: Vec<u8>) -> Vec<u8> {
    let skips = skips_for(root, name);
    if skips.is_empty() {
        return file;
    }
    let before = file.len();
    if model::skip_frames(&mut file, &skips).is_err() {
        eprintln!("model {name}: its frame map does not fit; loaded without it");
    }
    assert_eq!(file.len(), before, "rewritten in place");
    file
}

/// The frame map model `name` loads with, from `root`'s `dbgraphics` ([`file_skips`], read
/// once per data folder and kept for the process).
fn skips_for(root: &std::path::Path, name: &str) -> Vec<model::Skip> {
    type Loaded = std::collections::BTreeMap<std::path::PathBuf, FileSkips>;
    static LOADED: std::sync::Mutex<Loaded> = std::sync::Mutex::new(Loaded::new());
    let Ok(mut loaded) = LOADED.lock() else { return Vec::new() };
    let maps = loaded.entry(root.to_path_buf()).or_insert_with(|| {
        let graphics = std::fs::read(root.join("game/data/db/dbgraphics.dat")).unwrap_or_default();
        file_skips(&graphics)
    });
    let skips = maps.get(name).cloned().unwrap_or_default();
    assert!(skips.windows(2).all(|w| w[0].frame < w[1].frame), "sorted, once each");
    assert!(skips.len() <= game::model_skips::SKIPS_MAX, "a bounded map");
    skips
}

/// Each model file's frame map, by base name.
pub type FileSkips = std::collections::BTreeMap<String, Vec<model::Skip>>;

/// The frame map each model file is first loaded with when every graphic of `graphics`
/// (`dbgraphics.dat`) loads its models in table order, as `LoadGraphicModels_004d29bc` loads
/// one graphic's (`game::model_skips`): the base model with map 14, the extra model with
/// none, then each animation's own model, with its map when the animation plays at half its
/// frames and none otherwise. The engine keeps one model per file, so the first load settles
/// it. The original loads graphics as the game needs them; the table order stands in for
/// that **[port]**, and differs only for the 14 files graphics load with different maps.
pub fn file_skips(graphics: &[u8]) -> FileSkips {
    let mut settled = FileSkips::new();
    for loads in graphic_loads(graphics) {
        for (name, skips) in loads {
            settled.entry(name).or_insert(skips);
        }
    }
    assert!(settled.keys().all(|k| !k.is_empty()), "named files only");
    assert!(settled.values().all(|s| s.len() <= game::model_skips::SKIPS_MAX), "bounded maps");
    settled
}

/// A model file graphics load with different frame maps (`game::models::Shared`): each
/// distinct map in the order graphics first load the file in table order (the first is
/// [`file_skips`]'), and each graphic that loads it with the map its load makes.
#[derive(Debug, PartialEq, Eq)]
pub struct SharedFile {
    pub name: String,
    pub maps: Vec<Vec<model::Skip>>,
    pub loaders: Vec<(u16, u8)>,
}

/// The files whose frame map depends on which graphic loads them first.
pub fn shared_files(graphics: &[u8]) -> Vec<SharedFile> {
    let mut files: Vec<SharedFile> = Vec::new();
    for (graphic, loads) in graphic_loads(graphics).into_iter().enumerate() {
        let Ok(graphic) = u16::try_from(graphic) else { break };
        for (name, skips) in loads {
            let at = match files.iter().position(|f| f.name == name) {
                Some(at) => at,
                None => {
                    files.push(SharedFile { name, maps: Vec::new(), loaders: Vec::new() });
                    files.len() - 1
                }
            };
            let file = &mut files[at];
            let variant = match file.maps.iter().position(|m| *m == skips) {
                Some(variant) => variant,
                None => {
                    file.maps.push(skips);
                    file.maps.len() - 1
                }
            };
            file.loaders.push((graphic, u8::try_from(variant).unwrap_or(u8::MAX)));
        }
    }
    files.retain(|f| f.maps.len() > 1);
    assert!(files.iter().all(|f| f.loaders.len() >= f.maps.len()), "a loader a map at least");
    assert!(files.iter().all(|f| !f.name.is_empty()), "named files");
    files
}

/// Each graphic's loads, by `dbgraphics` position, as `LoadGraphicModels_004d29bc` makes them
/// (`game::model_skips`): the base model with map 14, the extra model with none, then each
/// animation's own model, with its map when the animation plays at half its frames and none
/// otherwise, each file once a graphic (its first load's map). A record that does not read
/// loads nothing.
fn graphic_loads(graphics: &[u8]) -> Vec<Vec<(String, Vec<model::Skip>)>> {
    use game::model_skips::{BASE_MAP, SKIPS_MAX, animations, skip_list};
    use game::models::ANIMATIONS;
    let mut buffer = vec![model::Skip::default(); SKIPS_MAX];
    let mut all = Vec::new();
    for graphic in graphic_models(graphics) {
        let mut loads: Vec<(String, Vec<model::Skip>)> = Vec::new();
        let mut load = |name: &str, skips: &[model::Skip]| {
            if !name.is_empty() && !loads.iter().any(|(n, _)| n == name) {
                loads.push((name.to_owned(), skips.to_vec()));
            }
        };
        let maps: [u8; ANIMATIONS] = std::array::from_fn(|n| {
            let own = &graphic.animations[n];
            let first = graphic.animations.iter().position(|o| o == own).unwrap_or(n);
            if own.is_empty() { BASE_MAP } else { u8::try_from(first).expect("an animation") }
        });
        if let Some(row) =
            db::generated::dbgraphics_graphic::Row::new(db::Record { bytes: &graphic.block })
        {
            let read = animations(&row, maps);
            let count = skip_list(&read, BASE_MAP, &mut buffer);
            load(&graphic.base, &buffer[..count]);
            load(&graphic.extra, &[]);
            for (n, own) in graphic.animations.iter().enumerate() {
                let count =
                    if read[n].skips() { skip_list(&read, maps[n], &mut buffer) } else { 0 };
                load(own, &buffer[..count]);
            }
        }
        all.push(loads);
    }
    assert!(all.iter().flatten().all(|(n, _)| !n.is_empty()), "named files only");
    assert!(all.len() <= game::models::GRAPHIC_COUNT_MAX, "a graphic each");
    all
}

/// One graphic's model file names (base names, empty for none) and its record's block.
struct GraphicModels {
    base: String,
    extra: String,
    animations: [String; game::models::ANIMATIONS],
    block: Vec<u8>,
}

/// Every graphic of `graphics` (`dbgraphics.dat`), in table order; none when it does not frame.
fn graphic_models(graphics: &[u8]) -> Vec<GraphicModels> {
    let base = crate::files::base;
    let mut made: Vec<GraphicModels> = Vec::new();
    let mut animation = 0usize;
    let framed = db::variable::frame("dbgraphics.dat", graphics, &mut |piece| {
        let record = piece.record.bytes;
        match piece.kind {
            "graphic_model" => {
                let animations = Default::default();
                let extra = String::new();
                made.push(GraphicModels { base: base(record), extra, animations, block: vec![] });
                animation = 0;
            }
            "graphic_animation_model" => {
                if let Some(last) = made.last_mut().filter(|_| animation < 14) {
                    last.animations[animation] = base(record);
                }
                animation += 1;
            }
            "graphic_extra_model" => {
                made.last_mut().into_iter().for_each(|g| g.extra = base(record))
            }
            "graphic" => made.last_mut().into_iter().for_each(|g| g.block = record.to_vec()),
            _ => {}
        }
    });
    if framed.is_err() {
        return Vec::new();
    }
    assert!(made.iter().all(|g| g.base.len() < 260), "file names");
    assert!(made.len() <= game::models::GRAPHIC_COUNT_MAX, "graphics a table can name");
    made
}

#[cfg(test)]
mod tests {
    /// Over the user's install: nine files are loaded by graphics with different frame maps,
    /// the bazooka's by Bazooka Inf. (40), Stinger Soldier (287) and Grenade Launcher (851);
    /// the first map of each is the one the table order gives it.
    #[test]
    fn nine_files_depend_on_the_load_order() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(graphics) = std::fs::read(root.join("game/data/db/dbgraphics.dat")) else {
            return;
        };
        let shared = super::shared_files(&graphics);
        let names: Vec<&str> = shared.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names.len(), 9, "{names:?}");
        let bazooka = shared.iter().find(|f| f.name == "men_bazooka_10").expect("the bazooka");
        let graphics_of: Vec<u16> = bazooka.loaders.iter().map(|l| l.0).collect();
        assert_eq!(graphics_of, [40, 287, 851]);
        let first = super::file_skips(&graphics);
        assert!(shared.iter().all(|f| first[&f.name] == f.maps[0]), "the table order's first");
    }

    /// Over the user's install: every model file a graphic loads at half its frames takes its
    /// frame map (`model::skip_frames` succeeds on the converted file), the arquebusier's
    /// attack (frames 16 to 21, six: 17 and 19 back, 20 on to 21) among them, and its frame 17
    /// then shows frame 16's vertices.
    #[test]
    fn the_frame_maps_fit_the_models() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(graphics) = std::fs::read(root.join("game/data/db/dbgraphics.dat")) else {
            eprintln!("no game/data/db; skipping");
            return;
        };
        let maps = super::file_skips(&graphics);
        let mapped: Vec<_> = maps.iter().filter(|(_, m)| !m.is_empty()).collect();
        assert!(mapped.len() > 100, "most units' models: {}", mapped.len());
        for (name, map) in &mapped {
            let Ok(file) = std::fs::read(root.join(format!("game/data/models/{name}.cem"))) else {
                continue;
            };
            let mut bytes = super::converted(file);
            assert!(model::skip_frames(&mut bytes, map).is_ok(), "{name}");
        }
        let arquebus = &maps["men_arquebus_07"];
        let entry = |frame: u32| arquebus.iter().find(|s| s.frame == frame).map(|s| s.offset);
        assert_eq!(
            (entry(17), entry(19), entry(20), entry(21)),
            (Some(-1), Some(-1), Some(1), None)
        );
        let held = super::read(&root, "men_arquebus_07").expect("the arquebusier");
        let plain = super::converted(
            std::fs::read(root.join("game/data/models/men_arquebus_07.cem")).unwrap(),
        );
        let (held, plain) =
            (model::Model::parse(&held).unwrap().0, model::Model::parse(&plain).unwrap().0);
        assert_eq!(held.vertex(17, 0), plain.vertex(16, 0), "frame 17 shows frame 16");
        assert_eq!(held.vertex(16, 0), plain.vertex(16, 0), "frame 16 its own");
        assert_eq!(held.frame_transform(17), plain.frame_transform(17), "its own placement");
    }

    /// Every legacy model of the user's install converts, and the modern Town Center's materials
    /// come out as the engine makes them: the capital's part, the rest, and the owner's colour
    /// split from it, each with its own texture coordinates.
    #[test]
    fn the_legacy_models_convert() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(folder) = std::fs::read_dir(root.join("game/data/models")) else {
            eprintln!("no game/data/models; skipping");
            return;
        };
        let mut legacy = 0;
        for path in folder.flatten().map(|e| e.path()) {
            let file = std::fs::read(&path).unwrap();
            if file.get(4) != Some(&1) {
                continue;
            }
            legacy += 1;
            let bytes = super::converted(file);
            let (model, trailing) = model::Model::parse(&bytes).unwrap();
            assert_eq!((model.version, trailing), (2, 0), "{}", path.display());
        }
        assert_eq!(legacy, 11, "the install's legacy models");
        let bytes = super::read(&root, "bld_towncenter_10").expect("the Town Center");
        let (model, _) = model::Model::parse(&bytes).unwrap();
        let materials: Vec<(&[u8], u32, u32)> = (0..model.materials)
            .map(|m| {
                (model.material(m).name, model.material(m).frame, model.material_triangles(m, 0).1)
            })
            .collect();
        assert_eq!(materials, [(&b""[..], 0, 96), (b"", 1, 510), (b"player color", 1, 66)]);
        let mapped = |v| model.vertex(0, v).texture != [0.0; 2];
        assert!((0..model.vertices).filter(|v| mapped(*v)).count() > 900, "textured all over");
    }
}
