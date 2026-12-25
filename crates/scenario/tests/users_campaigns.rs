//! The campaigns in the user's install (`game/installed/Empire Earth/Data/Campaigns/*.ssa`,
//! git-ignored), if present: each archive's tags read as a campaign, its scenario list names
//! scenarios that are entries of the archive, in play order, and the list written again is the
//! same bytes. Then the smaller chunks (kinds 1, 2, 3, 11, 12) of every campaign scenario
//! (`game/campaigns`) read to their last byte, and the camera looks at a point on the map.

use std::{fs, path::PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

fn unpack(entry: &ssa::Entry<'_>) -> Vec<u8> {
    let mut body = vec![0u8; entry.unpacked_bytes() as usize];
    entry.read_into(&mut body).unwrap();
    body
}

#[test]
fn every_campaign_reads() {
    let folder = root().join("installed/Empire Earth/Data/Campaigns");
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "ssa"))
        .collect();
    if paths.is_empty() {
        eprintln!("no campaigns in game/installed; skipping");
        return;
    }
    paths.sort();
    let mut scenarios = 0;
    for path in &paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = fs::read(path).unwrap();
        let archive = ssa::Archive::parse(&bytes).unwrap();
        let campaign = scenario::campaign::Campaign::read(&archive)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(campaign.name, name.as_bytes(), "the name is the archive's");
        assert_eq!(campaign.password, None, "{name}: no shipped campaign is locked");
        let image = campaign.background_image.expect("every shipped campaign has a picture");
        let entries: Vec<ssa::Entry<'_>> = archive.entries().map(Result::unwrap).collect();
        let has = |wanted: &[u8]| entries.iter().any(|e| e.name.eq_ignore_ascii_case(wanted));
        let picture = [&b"scenarios\\"[..], scenario::campaign::PREFIX, image].concat();
        assert!(has(&picture), "{name}: the background picture is an entry");
        let list = entries.iter().find(|e| e.name == scenario::campaign::LIST_ENTRY).unwrap();
        let list = unpack(list);
        let names: Vec<&[u8]> =
            scenario::campaign::scenario_names(&list).map(Result::unwrap).collect();
        assert!((6..=8).contains(&names.len()), "{name}: {} scenarios", names.len());
        let mut entry = [0u8; scenario::campaign::ENTRY_BYTES_MAX as usize];
        for scenario_name in &names {
            let length = scenario::campaign::scenario_entry(scenario_name, &mut entry).unwrap();
            let wanted = &entry[..length as usize];
            let found = entries.iter().find(|e| e.name == wanted);
            let found =
                found.unwrap_or_else(|| panic!("{name}: {:?}", String::from_utf8_lossy(wanted)));
            scenario::Scenario::parse(&unpack(found)).unwrap();
            scenarios += 1;
        }
        let mut written = vec![0u8; list.len()];
        let length = scenario::campaign::write_scenario_names(&names, &mut written).unwrap();
        assert_eq!(&written[..length as usize], &list[..], "{name}: the list writes back");
        eprintln!(
            "{name}: {} scenarios, requires {:?}",
            names.len(),
            campaign.required_civilization.map(String::from_utf8_lossy)
        );
    }
    assert_eq!(paths.len(), 5);
    assert_eq!(scenarios, 37, "every campaign scenario in the user's data is listed");
}

fn fail(name: &str, kind: scenario::ChunkKind, error: scenario::Error) -> ! {
    panic!("{name}: {kind:?}: {error:?}")
}

#[test]
fn every_small_chunk_reads_exactly() {
    let mut paths = Vec::new();
    for campaign in fs::read_dir(root().join("campaigns")).into_iter().flatten().flatten() {
        let folder = campaign.path().join("scenarios");
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "scn") {
                paths.push(entry.path());
            }
        }
    }
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    paths.sort();
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        assert_eq!(parsed.check_dispatch(), Ok(11), "{name}: every chunk one the loader takes");
        let (mut width, mut height) = (0, 0);
        let mut camera = None;
        for chunk in parsed.chunks() {
            let chunk = chunk.unwrap();
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap();
            match chunk.kind {
                scenario::ChunkKind::Checksum => {
                    let read = scenario::small::read_checksums(&body)
                        .unwrap_or_else(|e| fail(&name, chunk.kind, e));
                    assert_eq!((read.verbose, read.count), (0, 1), "{name}");
                    assert!(read.entries().all(|(n, _)| n.is_empty()), "{name}: unnamed");
                }
                scenario::ChunkKind::Generic => {
                    scenario::small::read_generic(&body)
                        .unwrap_or_else(|e| fail(&name, chunk.kind, e));
                }
                scenario::ChunkKind::Camera => {
                    camera = Some(
                        scenario::small::read_camera(&body)
                            .unwrap_or_else(|e| fail(&name, chunk.kind, e)),
                    );
                }
                scenario::ChunkKind::Calamities => {
                    scenario::small::read_calamities(&body)
                        .unwrap_or_else(|e| fail(&name, chunk.kind, e));
                }
                scenario::ChunkKind::Environment => {
                    let read = scenario::small::read_environment(&body)
                        .unwrap_or_else(|e| fail(&name, chunk.kind, e));
                    assert_eq!(read.word_54, 5000, "{name}");
                    assert!(read.values.iter().all(|v| v.is_finite()), "{name}");
                }
                scenario::ChunkKind::Map => {
                    let map = scenario::map::Map::parse(&body)
                        .unwrap_or_else(|e| fail(&name, chunk.kind, e));
                    (width, height) = (map.side_a, map.side_b);
                }
                _ => {}
            }
        }
        // The map is a diamond (`map.rs`): a tile coordinate runs up to the sum of the sides.
        let [x, y, _] = camera.expect("every campaign file has a camera");
        let side = (width + height) as f32;
        assert!(x >= 0.0 && x <= side, "{name}: {x} across {width} by {height}");
        assert!(y >= 0.0 && y <= side, "{name}: {y} across {width} by {height}");
    }
    assert_eq!(paths.len(), 37);
}
