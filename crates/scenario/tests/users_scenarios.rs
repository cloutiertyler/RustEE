//! Reads every campaign scenario in the user's extracted data (`game/campaigns`, git-ignored,
//! made with `cargo ssa extract`), if present: every chunk must unpack to its stated size, every
//! map must frame exactly, and every tile's terrain must be a used `dbterrain` record.

use std::{fs, path::PathBuf};

fn scenarios() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/campaigns");
    let mut paths = Vec::new();
    for campaign in fs::read_dir(root).into_iter().flatten().flatten() {
        let directory = campaign.path().join("scenarios");
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "scn") {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    paths
}

/// The positions of `dbterrain` records that are in use (slot not -1).
fn used_terrains() -> Option<Vec<bool>> {
    use db::generated::dbterrain_terrain::Row;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db/dbterrain.dat");
    let bytes = fs::read(path).ok()?;
    let mut used = Vec::new();
    db::variable::frame("dbterrain.dat", &bytes, &mut |piece| {
        if piece.kind == "terrain" {
            used.push(Row::new(piece.record).expect("a terrain block").slot() != -1);
        }
    })
    .expect("dbterrain frames");
    Some(used)
}

#[test]
fn every_campaign_map_reads_exactly() {
    let paths = scenarios();
    let Some(used) = used_terrains().filter(|_| !paths.is_empty()) else {
        eprintln!("no game/campaigns or game/data; skipping");
        return;
    };
    let (mut tiles_total, mut counters_total) = (0u32, 0u32);
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let bytes = fs::read(path).unwrap();
        let scenario =
            scenario::Scenario::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let mut map = None;
        for chunk in scenario.chunks() {
            let chunk = chunk.unwrap_or_else(|e| panic!("{name}: {e:?}"));
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            let written = chunk.read_into(&mut body).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(written as usize, body.len(), "{name}");
            if chunk.kind == scenario::ChunkKind::Map {
                map = Some(body);
            }
        }
        let body = map.unwrap_or_else(|| panic!("{name}: no map chunk"));
        let map = scenario::map::Map::parse(&body).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let tiles = map.tiles(&mut |tile| assert!(tile.elevation.is_finite(), "{name}"));
        let cells = map.terrain(&mut |cell| {
            let ok = used.get(usize::from(cell.terrain)).copied().unwrap_or(false);
            assert!(ok, "{name}: tile {},{} has terrain {}", cell.x, cell.y, cell.terrain);
        });
        assert_eq!(tiles, cells, "{name}");
        map.vertices(&mut |vertex| assert!(vertex.height.is_finite(), "{name}"));
        // The counters each tile records, which the game's start turns into explored tiles
        // (`RTSMap::SeedPlayerVisibilityFromTiles` 00519022).
        let (mut low_bytes, mut players) = (0u32, 0u32);
        let counters = map.counters(&mut |_, _, player, counter| {
            assert!(player < map.tile_players(), "{name}");
            low_bytes += u32::from(counter & 0xff != 0);
            players |= 1 << player;
        });
        if counters > 0 {
            eprintln!(
                "{name}: {counters} counters ({low_bytes} with a low byte), players {players:#x}"
            );
        }
        counters_total += counters;
        tiles_total += tiles;
    }
    eprintln!("{} scenarios, {tiles_total} tiles, {counters_total} counters", paths.len());
    assert_eq!(paths.len(), 37);
}

/// Every campaign scenario, its chunks unpacked and written back stored, reads as the same
/// scenario: the same header, the same chunks in order with the same unpacked bodies.
#[test]
fn every_campaign_scenario_writes_back() {
    for path in scenarios() {
        let bytes = fs::read(&path).unwrap();
        let original = scenario::Scenario::parse(&bytes).unwrap();
        let mut bodies = Vec::new();
        for chunk in original.chunks() {
            let chunk = chunk.unwrap();
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap();
            bodies.push((chunk, body));
        }
        let stored: Vec<scenario::Chunk<'_>> =
            bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
        let needed = 4
            + original.header_bytes.len()
            + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
        let mut output = vec![0u8; needed];
        let length = scenario::write(original.header_bytes, &stored, &mut output).unwrap();
        assert_eq!(length as usize, needed, "exactly the parts");
        let written = scenario::Scenario::parse(&output[..length as usize]).unwrap();
        assert_eq!(written.header, original.header, "{}", path.display());
        let reread: Vec<_> = written.chunks().map(Result::unwrap).collect();
        assert_eq!(reread.len(), stored.len(), "{}", path.display());
        for (again, (chunk, body)) in reread.iter().zip(&bodies) {
            assert_eq!(
                (again.major, again.minor, again.kind),
                (chunk.major, chunk.minor, chunk.kind)
            );
            assert!(again.packed().is_none(), "stored");
            assert_eq!(again.body, body.as_slice(), "{}", path.display());
        }
        let small = scenario::write(original.header_bytes, &stored, &mut output[..10]);
        assert_eq!(small, Err(scenario::Error::OutputSmall));
    }
}

/// Every campaign scenario written back with its chunks packed reads back to the same bodies:
/// each chunk is packed ("PK01", the size, a DCL stream) and explodes to the original body, and
/// the packed file is smaller than the stored one.
#[test]
fn every_campaign_scenario_writes_back_packed() {
    for path in scenarios() {
        let bytes = fs::read(&path).unwrap();
        let original = scenario::Scenario::parse(&bytes).unwrap();
        let mut bodies = Vec::new();
        for chunk in original.chunks() {
            let chunk = chunk.unwrap();
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            chunk.read_into(&mut body).unwrap();
            bodies.push((chunk, body));
        }
        let stored: Vec<scenario::Chunk<'_>> =
            bodies.iter().map(|(c, b)| scenario::Chunk { body: b, ..*c }).collect();
        let stored_bytes = 4
            + original.header_bytes.len()
            + bodies.iter().map(|(_, b)| 16 + b.len()).sum::<usize>();
        let mut output = vec![0u8; stored_bytes * 2 + 4096];
        let length = scenario::write_packed(original.header_bytes, &stored, &mut output).unwrap();
        let written = scenario::Scenario::parse(&output[..length as usize]).unwrap();
        assert_eq!(written.header, original.header, "{}", path.display());
        for (again, (chunk, body)) in written.chunks().map(Result::unwrap).zip(&bodies) {
            assert_eq!(again.kind, chunk.kind);
            assert!(again.packed().is_some(), "packed");
            let mut unpacked = vec![0u8; again.unpacked_bytes() as usize];
            again.read_into(&mut unpacked).unwrap();
            assert_eq!(&unpacked, body, "{}", path.display());
        }
        assert!((length as usize) < stored_bytes, "packing shrinks {}", path.display());
    }
}

/// Painting one tile of each campaign map changes that tile's terrain and no other, and the
/// map still frames; a tile off the map is refused.
#[test]
fn painting_a_tile_changes_only_it() {
    for path in scenarios().into_iter().take(8) {
        let bytes = fs::read(&path).unwrap();
        let scenario = scenario::Scenario::parse(&bytes).unwrap();
        let chunk = scenario
            .chunks()
            .map(Result::unwrap)
            .find(|c| c.kind == scenario::ChunkKind::Map)
            .unwrap();
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).unwrap();
        let before = terrain_of(&body);
        let (x, y, old) = before[before.len() / 2];
        let new = old.0.wrapping_add(1);
        assert!(scenario::map::set_terrain(&mut body, (x, y), (new, 0)).unwrap());
        let after = terrain_of(&body);
        for (was, now) in before.iter().zip(&after) {
            if (was.0, was.1) == (x, y) {
                assert_eq!(now.2, (new, 0), "the painted tile");
            } else {
                assert_eq!(was, now, "{}: another tile changed", path.display());
            }
        }
        assert!(!scenario::map::set_terrain(&mut body, (100_000, 0), (new, 0)).unwrap());
    }
}

fn terrain_of(body: &[u8]) -> Vec<(u32, u32, (u8, u8))> {
    let map = scenario::map::Map::parse(body).unwrap();
    let mut cells = Vec::new();
    map.terrain(&mut |t| cells.push((t.x, t.y, (t.terrain, t.variant))));
    cells
}

/// The elevation brush on each campaign map: a land dab in the middle leaves a map that still
/// frames, with the dab's vertices at the level's height.
#[test]
fn the_elevation_brush_works_on_every_map() {
    use scenario::elevation::{Mode, SCALE, paint};
    for path in scenarios() {
        let bytes = fs::read(&path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let chunk = parsed
            .chunks()
            .map(Result::unwrap)
            .find(|c| c.kind == scenario::ChunkKind::Map)
            .unwrap();
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).unwrap();
        let map = scenario::map::Map::parse(&body).unwrap();
        let middle = (map.side_a + map.side_b) / 2;
        paint(&mut body, (middle, middle, 2), 6, Mode::Land).unwrap();
        let map = scenario::map::Map::parse(&body).unwrap();
        let mut on = 0;
        map.vertices(&mut |v| {
            if (middle - 2..=middle + 3).contains(&v.x) && (middle - 2..=middle + 3).contains(&v.y)
            {
                assert_eq!(v.height, 6.0 * (SCALE / 2.0), "{}", path.display());
                on += 1;
            }
        });
        assert_eq!(on, 36, "the dab's six by six vertices");
    }
}
