//! Malformed models: seeded noise, mutants and cut copies of the user's real `.cem` files
//! (`game/data/models`, skipped when absent). `Model::parse` checks every count and index, and
//! every accessor trusts that: so a model that parses must read end to end without a panic,
//! and one that does not must return `Err`.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use model::Model;
use std::{fs, path::PathBuf};

const SEEDS: u32 = 30000;
/// Per-model work stays bounded for huge damaged counts.
const SAMPLE: u32 = 48;

fn models(count: usize) -> Vec<Vec<u8>> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    // Spread over the folder, so legacy and current layouts and parents with children all occur.
    let step = (paths.len() / count).max(1);
    paths.iter().step_by(step).filter_map(|p| fs::read(p).ok()).take(count).collect()
}

/// Every accessor, over every index the model says it has (a sample of the large ones).
fn read_model(model: &Model<'_>, depth: u32) {
    let spread = |count: u32| (0..count).step_by(((count / SAMPLE) as usize).max(1));
    let _ = model.centre();
    for frame in spread(model.frames) {
        let _ = (model.radius(frame), model.bounds(frame), model.frame_transform(frame));
        for vertex in spread(model.vertices) {
            let _ = model.vertex(frame, vertex);
        }
        for tag in 0..model.tag_count().min(16) {
            let _ = model.tag_position(frame, tag);
        }
        let _ = model.tag_point(frame, b"attack");
    }
    for tag in 0..model.tag_count().min(16) {
        let _ = model.tag_name(tag);
    }
    for lod in 0..model.lods().min(8) {
        let count = model.triangle_count(lod);
        for which in spread(count) {
            let triangle = model.triangle(lod, which);
            assert!(triangle.iter().all(|v| *v < model.vertices));
        }
        let _ = model.triangles(lod).take(SAMPLE as usize * 4).count();
        for polygon in spread(count) {
            for corner in 0..3 {
                let _ = model.legacy_corner(polygon, corner);
            }
        }
        for material in 0..model.materials.min(16) {
            let _ = model.material_triangles(material, lod);
        }
    }
    for material in 0..model.materials.min(16) {
        let _ = model.material(material);
        let _ = model.material_vertices(material);
        let _ = model.legacy_material_polygons(material).take(64).count();
    }
    for group in 0..model.legacy_groups().min(16) {
        let (_, polygons) = model.legacy_group(group);
        let _ = polygons.take(64).count();
    }
    if depth < 6 {
        for child in 0..model.children.min(8) {
            read_model(&model.child(child), depth + 1);
        }
    }
}

/// A legacy model that parses converts to a current one that reads end to end, or is refused.
fn convert(bytes: &[u8]) {
    let Ok(Some(needs)) = model::conversion_needs(bytes) else { return };
    // Damaged counts may ask for far more than any real model.
    if needs.bytes > 1 << 24 {
        return;
    }
    let mut words = vec![0; usize::try_from(needs.words).unwrap()];
    let mut out = vec![0; usize::try_from(needs.bytes).unwrap()];
    let length = model::convert_legacy(bytes, &mut words, &mut out).expect("the needs were read");
    out.truncate(usize::try_from(length).unwrap());
    let (made, trailing) = Model::parse(&out).expect("a current model");
    assert_eq!((made.version, trailing), (2, 0));
    read_model(&made, 0);
}

#[test]
fn damaged_models_never_panic() {
    let corpus = models(24);
    if corpus.is_empty() {
        eprintln!("no game/data/models; fuzzing noise only");
    }
    fuzz::cases("model", SEEDS, &corpus, |bytes| {
        let Ok((model, trailing)) = Model::parse(bytes) else { return };
        assert!(usize::try_from(trailing).unwrap() <= bytes.len());
        read_model(&model, 0);
        let mut parts = [model::TurretPart::default(); 8];
        let _ = model::turret_parts(&model, &mut parts);
        convert(bytes);
    });
}

#[test]
fn quantized_normals_past_the_table_are_refused() {
    for which in [0u16, 1, 10_085, 10_086, 10_087, 0x7fff, 0xffff] {
        assert_eq!(model::quantized_normal(which).is_some(), which < model::QUANTIZED_NORMALS);
    }
}
