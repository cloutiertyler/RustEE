//! Malformed scenario and saved-game files: seeded noise, mutants and cut copies of real files
//! (the user's `game/`, skipped when absent) and of a synthetic one. Two levels: whole files
//! (the header, the chunk framing, the compressed bodies) and each kind of chunk body alone,
//! unpacked, so the mutants reach the readers behind the framing: the map, the players, the
//! triggers, the world, the physics, the effects and the small chunks. Every input must come
//! back as `Err` or as something that reads end to end; none may panic.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use scenario::{ChunkKind, Scenario, blank, elevation, map, players, triggers};
use std::{collections::BTreeMap, fs, path::PathBuf};

const SEEDS: u32 = 15000;
/// Bodies larger than this are not unpacked in a test: a damaged size field may claim gigabytes.
const BODY_MAX: u32 = 32 << 20;

fn game() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

/// A small scenario of ours: both chunks, the map packed.
fn synthetic() -> Vec<u8> {
    let mut scratch = vec![0u8; blank::scratch_bytes(8, 8).unwrap() as usize];
    let mut file = vec![0u8; scratch.len() * 2];
    let length =
        blank::scenario(b"Test", ((8, 8), 3, 1), &|_, _| 0, &mut scratch, &mut file).unwrap();
    file.truncate(length as usize);
    file
}

/// The smallest real scenarios, then the synthetic one.
fn files() -> Vec<Vec<u8>> {
    let mut paths: Vec<(u64, PathBuf)> = Vec::new();
    for campaign in fs::read_dir(game().join("campaigns")).into_iter().flatten().flatten() {
        for entry in fs::read_dir(campaign.path().join("scenarios")).into_iter().flatten().flatten()
        {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "scn") {
                paths.push((fs::metadata(&path).map_or(u64::MAX, |m| m.len()), path));
            }
        }
    }
    paths.sort();
    let mut files: Vec<Vec<u8>> =
        paths.iter().take(6).filter_map(|(_, p)| fs::read(p).ok()).collect();
    files.extend(fs::read(game().join("parity.scn")).ok());
    files.push(synthetic());
    files
}

/// Every chunk's unpacked body of `bytes`, by kind code, with its version.
fn chunks_of(bytes: &[u8]) -> Vec<(i32, (u32, u32), Vec<u8>)> {
    let mut found = Vec::new();
    let Ok(scenario) = Scenario::parse(bytes) else { return found };
    for chunk in scenario.chunks().map_while(Result::ok) {
        if chunk.unpacked_bytes() > BODY_MAX {
            continue;
        }
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        if chunk.read_into(&mut body).is_ok() {
            found.push((chunk.kind.code(), (chunk.major, chunk.minor), body));
        }
    }
    found
}

fn read_file(bytes: &[u8]) {
    let _ = scenario::header::read(bytes);
    let Ok(scenario) = Scenario::parse(bytes) else { return };
    let _ = scenario::header::read(scenario.header_bytes);
    for chunk in scenario.chunks().take(70) {
        let Ok(chunk) = chunk else { break };
        let size = chunk.unpacked_bytes();
        if size > 1 << 22 {
            // Too large to allocate for a test; a smaller output must be refused.
            let mut small = vec![0u8; 16];
            assert!(chunk.read_into(&mut small).is_err());
            continue;
        }
        let mut body = vec![0u8; size as usize];
        let _ = chunk.read_into(&mut body);
        let mut small = vec![0u8; (size / 2) as usize];
        let _ = chunk.read_into(&mut small);
    }
}

#[test]
fn damaged_files_never_panic() {
    let corpus = files();
    fuzz::cases("scenario file", SEEDS, &corpus, read_file);
}

/// What each kind of chunk body is read with. The version is the one the file held.
fn read_chunk(code: i32, version: (u32, u32), body: &[u8]) {
    match ChunkKind::from_code(code) {
        ChunkKind::Map => {
            for version in [version, (0, 0xe7), (0, 0xe5), (0, 0xbd)] {
                let Ok(parsed) = map::Map::parse_versioned(body, version) else { continue };
                let _ = parsed.tiles(&mut |_| {});
                let _ = parsed.counters(&mut |_, _, _, _| {});
                let _ = parsed.doppelgangers(&mut |_| {});
                let _ = parsed.terrain(&mut |_| {});
                let _ = parsed.vertices(&mut |_| {});
            }
            read_mesh(body);
        }
        ChunkKind::Players => read_players(body),
        ChunkKind::Scenario => {
            let _ = triggers::read(body, version.0, version.1, &mut |_| {});
            let _ = triggers::read(body, 0, 0xe7, &mut |_| {});
        }
        ChunkKind::World => {
            let _ = scenario::world::read(body, version);
        }
        ChunkKind::Effects => {
            let _ = scenario::effect_fields::read(body, version);
        }
        ChunkKind::Calamities => {
            let _ = scenario::calamity_fields::read(body);
            let _ = scenario::small::read_calamities(body);
        }
        ChunkKind::Environment => {
            let _ = scenario::small::read_environment(body);
        }
        ChunkKind::Checksum => {
            let _ = scenario::small::read_checksums(body).map(|c| c.entries().count());
        }
        ChunkKind::Generic => {
            let _ = scenario::small::read_generic(body);
        }
        ChunkKind::Camera => {
            let _ = scenario::small::read_camera(body);
        }
        ChunkKind::Other(_) => {
            let _ = scenario::physics::read(body, version);
            let _ = scenario::physics_fields::read(body, version);
        }
    }
}

fn read_mesh(body: &[u8]) {
    let mut copy = body.to_vec();
    let Ok(mesh) = scenario::mesh::Mesh::open(&mut copy) else { return };
    for (x, y) in [(0, 0), (1, 1), (7, 7), (100, 100), (u32::MAX, 0), (0, u32::MAX)] {
        let _ = (mesh.terrain(x, y), mesh.water(x, y), mesh.height(x, y), mesh.shade(x, y));
    }
    // The editor's operations on a map that is not what they expect.
    let _ = map::set_terrain(&mut copy, (1, 1), (3, 0));
    let _ = map::set_terrain(&mut copy, (u32::MAX, u32::MAX), (3, 0));
    let _ = elevation::paint(&mut copy, (2, 2, 3), 5, elevation::Mode::Land);
    let _ = elevation::paint(&mut copy, (u32::MAX, 0, u32::MAX), -5, elevation::Mode::Land);
}

fn read_players(body: &[u8]) {
    let mut first = None;
    let summary = players::read(
        body,
        &mut |player| {
            if let Some(computer) = player.computer {
                let _ = computer.personnel(body).take(64).count();
            }
            let _ = player.tech_states().take(64).count();
            let _ = player.power_codes().take(64).count();
        },
        &mut |unit| {
            first.get_or_insert(unit.unit_id);
        },
    );
    let _ = scenario::players_fields::read(body);
    let id = first.unwrap_or(0x0100_0001);
    let mut copy = body.to_vec();
    let _ = players::move_unit(&mut copy, id, (1, -1));
    let _ = players::move_unit(&mut copy, id, (i32::MIN, i32::MAX));
    let _ = players::set_stockpile(&mut copy, 1, 2, 5);
    let _ = players::set_stance(&mut copy, 1, 2, 1);
    let _ = players::set_epoch(&mut copy, 1, 3);
    let mut out = vec![0u8; body.len() + 64];
    let _ = players::remove_unit(body, id, &mut out);
    let _ = players::rename_player(body, 1, b"Name", &mut out);
    let _ = players::set_techs_disabled(body, 1, &[(1001, true), (1002, false)], &mut out);
    let _ = summary;
}

#[test]
fn damaged_chunk_bodies_never_panic() {
    // The real chunk bodies by kind, a few of each (the largest kinds are the map's).
    let mut by_kind: BTreeMap<i32, Vec<(u32, u32)>> = BTreeMap::new();
    let mut bodies: BTreeMap<i32, Vec<Vec<u8>>> = BTreeMap::new();
    for file in files() {
        for (code, version, body) in chunks_of(&file) {
            by_kind.entry(code).or_default().push(version);
            bodies.entry(code).or_default().push(body);
        }
    }
    assert!(bodies.contains_key(&4) && bodies.contains_key(&5), "a map and players at least");
    for (code, corpus) in &bodies {
        let version = by_kind[code][0];
        let name = format!("chunk kind {code}");
        fuzz::cases(&name, SEEDS, corpus, |bytes| read_chunk(*code, version, bytes));
    }
}

/// A map whose heights are not finite is refused when the mesh opens, for the reader and for the
/// editor's brush alike: both hold finite heights as an invariant, and a damaged file could
/// otherwise trip it (found by the fuzz above).
#[test]
fn a_map_with_a_non_finite_height_is_refused() {
    let mut scratch = vec![0u8; blank::scratch_bytes(8, 8).unwrap() as usize];
    let mut file = vec![0u8; scratch.len() * 2];
    let length =
        blank::scenario(b"Test", ((8, 8), 3, 1), &|_, _| 0, &mut scratch, &mut file).unwrap();
    file.truncate(length as usize);
    let (_, _, mut body) = chunks_of(&file).into_iter().find(|c| c.0 == 4).unwrap();
    {
        let mut mesh = scenario::mesh::Mesh::open(&mut body).unwrap();
        let set = (0..20).any(|x| (0..20).any(|y| mesh.set_height(x, y, 1234.5)));
        assert!(set, "a vertex of the mesh");
    }
    let marker = 1234.5f32.to_le_bytes();
    let at = body.windows(4).position(|w| w == marker).unwrap();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        body[at..at + 4].copy_from_slice(&bad.to_le_bytes());
        assert!(scenario::mesh::Mesh::open(&mut body.clone()).is_err());
        assert!(elevation::paint(&mut body.clone(), (2, 2, 1), 3, elevation::Mode::Land).is_err());
    }
}
