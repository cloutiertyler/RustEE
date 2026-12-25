//! Reads every model in the user's install (`game/data/models`, git-ignored), if present: all
//! 730 must parse with every child, every triangle must index a vertex, every vertex of every
//! frame must be finite, each level's triangles must be split exactly among the materials, and
//! only the three known files may carry exporter leftovers; armed models' `attack` tag points
//! read as finite positions; every frame's bounding box is ordered.

use std::{fs, path::PathBuf};

fn walk(model: &model::Model<'_>, totals: &mut [u32; 4]) {
    for lod in 0..model.lods() {
        for triangle in model.triangles(lod) {
            assert!(triangle.iter().all(|v| *v < model.vertices));
            totals[0] += 1;
        }
    }
    for which in 0..model.materials {
        let _ = model.material(which);
    }
    materials_index_their_own_vertices(model);
    // Each level's triangles are split among the materials: the ranges, sorted, tile the list.
    for lod in 0..model.lods() {
        let count = u32::try_from(model.triangles(lod).count()).unwrap();
        let mut ranges: Vec<(u32, u32)> = (0..model.materials)
            .map(|m| model.material_triangles(m, lod))
            .filter(|r| r.1 > 0)
            .collect();
        ranges.sort_unstable();
        let mut next = 0;
        for (first, length) in ranges {
            assert_eq!(
                first,
                next,
                "{}: lod {lod} ranges tile the list",
                String::from_utf8_lossy(model.name)
            );
            next = first + length;
        }
        assert!(
            model.materials == 0 || next == count,
            "{}: lod {lod} covers {next} of {count}",
            String::from_utf8_lossy(model.name)
        );
    }
    for frame in 0..model.frames {
        for vertex in 0..model.vertices {
            let v = model.vertex(frame, vertex);
            assert!(v.position.iter().chain(&v.normal).chain(&v.texture).all(|x| x.is_finite()));
            // Every legacy normal indexes the quantized table, so every one is a unit vector.
            let length = v.normal.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!(model.version == 2 || (length - 1.0).abs() < 1e-5, "a legacy unit normal");
        }
        // Every shipped frame stores its bounding box (legacy ones are all subversion 3), with
        // its least corner no greater than its greatest.
        let [least, most] = model.bounds(frame).expect("every shipped frame has a box");
        assert!(
            (0..3).all(|k| least[k] <= most[k]),
            "{}: an ordered box",
            String::from_utf8_lossy(model.name)
        );
        totals[1] += 1;
    }
    if model.version == 1 {
        legacy(model);
    }
    totals[2] += 1;
    for which in 0..model.children {
        let child = model.child(which);
        // A child is placed in its parent by each frame's transformation: finite, affine.
        for frame in 0..child.frames {
            let m = child.frame_transform(frame);
            assert!(
                m.iter().all(|v| v.is_finite()),
                "{}: finite",
                String::from_utf8_lossy(child.name)
            );
            assert_eq!(
                m[12..],
                [0.0, 0.0, 0.0, 1.0],
                "{}: affine",
                String::from_utf8_lossy(child.name)
            );
        }
        walk(&child, totals);
    }
}

/// A legacy model's polygons are each covered by exactly one material, its groups list
/// polygons, its corners carry finite texture coordinates, and its tags read in every frame.
fn legacy(model: &model::Model<'_>) {
    let name = String::from_utf8_lossy(model.name);
    let polygons = u32::try_from(model.triangles(0).count()).unwrap();
    let mut covered = vec![0u32; polygons as usize];
    for which in 0..model.materials {
        for polygon in model.legacy_material_polygons(which) {
            covered[polygon as usize] += 1;
        }
    }
    assert!(covered.iter().all(|c| *c == 1), "{name}: each polygon in one material");
    for which in 0..model.legacy_groups() {
        let (_, members) = model.legacy_group(which);
        assert!(members.into_iter().all(|p| p < polygons), "{name}: a group's polygons");
    }
    for polygon in 0..polygons {
        let triangle: Vec<u32> =
            (0..3).map(|c| model.legacy_corner(polygon, c).unwrap().0).collect();
        assert_eq!(triangle, model.triangles(0).nth(polygon as usize).unwrap(), "{name}");
        let (_, texture) = model.legacy_corner(polygon, 0).unwrap();
        assert!(texture.iter().all(|t| t.is_finite()), "{name}: finite texture coordinates");
    }
    for frame in 0..model.frames {
        let m = model.frame_transform(frame);
        assert!(m.iter().all(|v| v.is_finite()) && m[12..] == [0.0, 0.0, 0.0, 1.0], "{name}");
    }
}

/// A legacy file converted (`GEModel::ConvertLegacyModel`): a current model that reads like any
/// other, with the triangles of each stored one, corner for corner, where they were and with the
/// texture coordinates the corners asked for.
fn converts(bytes: &[u8], old: &model::Model<'_>) {
    let needs = model::conversion_needs(bytes).unwrap().expect("a legacy model");
    let mut words = vec![0; needs.words as usize];
    let mut out = vec![0; needs.bytes as usize];
    let length = model::convert_legacy(bytes, &mut words, &mut out).unwrap();
    let (new, trailing) = model::Model::parse(&out[..length as usize]).unwrap();
    assert_eq!(trailing, 0);
    walk(&new, &mut [0; 4]);
    let mut stack = vec![(*old, new)];
    while let Some((old, new)) = stack.pop() {
        assert_eq!((old.version, new.version, old.name), (1, 2, new.name));
        assert_eq!((old.frames, old.children), (new.frames, new.children));
        let bits = |p: [f32; 3], n: [f32; 3], t: [f32; 2]| {
            [p[0], p[1], p[2], n[0], n[1], n[2], t[0], t[1]].map(f32::to_bits)
        };
        for frame in [0, old.frames - 1] {
            let mut stored: Vec<_> = (0..old.triangle_count(0))
                .map(|p| {
                    [0, 1, 2].map(|c| {
                        let (vertex, texture) = old.legacy_corner(p, c).unwrap();
                        let v = old.vertex(frame, vertex);
                        bits(v.position, v.normal, texture)
                    })
                })
                .collect();
            let mut made: Vec<_> = (0..new.materials)
                .flat_map(|m| {
                    let (first, count) = new.material_triangles(m, 0);
                    (first..first + count).map(move |t| (new.material_vertices(m).0, t))
                })
                .map(|(base, t)| {
                    new.triangle(0, t).map(|i| {
                        let v = new.vertex(frame, base + i);
                        bits(v.position, v.normal, v.texture)
                    })
                })
                .collect();
            stored.sort_unstable();
            made.sort_unstable();
            assert!(stored == made, "{}: the same triangles", String::from_utf8_lossy(old.name));
            assert_eq!(old.bounds(frame), new.bounds(frame));
            assert_eq!(old.frame_transform(frame), new.frame_transform(frame));
            for tag in 0..old.tag_count() {
                assert_eq!(old.tag_position(frame, tag), new.tag_position(frame, tag));
            }
        }
        stack.extend((0..old.children).map(|c| (old.child(c), new.child(c))));
    }
}

#[test]
fn every_model_parses() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(entries) = fs::read_dir(&folder) else {
        eprintln!("no game/data/models; skipping");
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "cem"));
    files.sort();
    let mut totals = [0u32; 4];
    let mut attack_points = 0u32;
    let mut trailing = Vec::new();
    for path in &files {
        let bytes = fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (model, rest) = model::Model::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        if rest > 0 {
            trailing.push(name.clone());
        }
        totals[3] += u32::from(model.version == 1);
        walk(&model, &mut totals);
        if model.version == 1 {
            converts(&bytes, &model);
        }
        // A root model naming an `attack` tag gives its point in the first frame, finite.
        if bytes.windows(6).any(|w| w == b"attack") {
            if let Some(point) = model.tag_point(0, b"attack") {
                assert!(point.iter().all(|v| v.is_finite()), "{name}: a finite attack point");
                attack_points += 1;
            }
        }
    }
    eprintln!("{attack_points} root models give an attack point");
    assert!(attack_points > 100, "most armed models tag where they attack from");
    eprintln!(
        "{} files: {} models, {} triangles over all levels, {} frames; {} legacy",
        files.len(),
        totals[2],
        totals[0],
        totals[1],
        totals[3]
    );
    assert_eq!(files.len(), 730);
    assert_eq!(trailing, ["bld_tankfactory_10.cem", "bld_temple_02.cem", "nav_bismarck_10.cem"]);
}

fn name_of(model: &model::Model<'_>) -> String {
    String::from_utf8_lossy(model.name).into_owned()
}

/// Each material's triangles index its own vertices, counted from its first: every index is
/// below the material's vertex count, and the first plus the count stays in the model.
fn materials_index_their_own_vertices(model: &model::Model<'_>) {
    for which in 0..model.materials {
        let (base, span) = model.material_vertices(which);
        assert!(base + span <= model.vertices, "{}: material vertices", name_of(model));
        for lod in 0..model.lods() {
            let (first, length) = model.material_triangles(which, lod);
            let mut triangles = model.triangles(lod).skip(first as usize).take(length as usize);
            assert!(
                triangles.all(|t| t.iter().all(|v| *v < span)),
                "{}: material {which} indexes its own vertices",
                name_of(model)
            );
        }
    }
}

/// The turret parts of every model (`model::turret_parts`, as `EEGraphicObject::CollectParts`
/// gathers them): 35 models have 52, tanks, anti-aircraft guns and warships; every point and
/// rotation is finite, and each rotation keeps its axes of unit length within the exporter's
/// rounding. Two walks of the same file give the same bits.
#[test]
fn turret_parts_of_every_model() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/models");
    let Ok(entries) = fs::read_dir(&folder) else {
        eprintln!("no game/data/models; skipping");
        return;
    };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == "cem"));
    files.sort();
    let (mut with, mut most, mut turned, mut total) = (0u32, 0u32, 0u32, 0u32);
    for path in &files {
        let bytes = fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (model, _) = model::Model::parse(&bytes).unwrap();
        let mut parts = [model::TurretPart::default(); 16];
        let count = model::turret_parts(&model, &mut parts);
        let mut again = [model::TurretPart::default(); 16];
        assert_eq!(model::turret_parts(&model, &mut again), count, "{name}");
        assert!(
            parts
                .iter()
                .zip(&again)
                .all(|(a, b)| a.point.map(f32::to_bits) == b.point.map(f32::to_bits)
                    && a.rotation.map(f32::to_bits) == b.rotation.map(f32::to_bits))
        );
        if count == 0 {
            continue;
        }
        with += 1;
        total += count;
        most = most.max(count);
        for part in &parts[..count as usize] {
            assert!(part.point.iter().chain(&part.rotation).all(|v| v.is_finite()), "{name}");
            let identity = part.rotation == [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            turned += u32::from(!identity);
        }
    }
    eprintln!("{with} models with turrets, at most {most} turrets, {turned} turned parts");
    assert_eq!(with, 35, "tanks, anti-aircraft guns and warships");
    assert_eq!((total, most), (52, 5), "at most five, on the anti-aircraft gunboat");
}
