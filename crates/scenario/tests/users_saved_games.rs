//! The world and multiplayer chunks (kinds 7 and 8) of every campaign scenario in the user's
//! data (`game/campaigns`, git-ignored), and every file in the user's `Saved Games` folder, if
//! any: each chunk must read to its last byte. The world chunk must agree with the header's game
//! options (the same settings, kept twice), and the physics with the world chunk's game speed.

use std::{fs, path::PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

fn files_in(directory: PathBuf, extension: Option<&str>) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| extension.is_none_or(|e| path.extension().is_some_and(|x| x == e)))
        .collect();
    paths.sort();
    paths
}

fn campaign_scenarios() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for campaign in fs::read_dir(root().join("campaigns")).into_iter().flatten().flatten() {
        paths.extend(files_in(campaign.path().join("scenarios"), Some("scn")));
    }
    paths.sort();
    paths
}

/// The unpacked body and version of the file's chunk of `kind`.
fn chunk(bytes: &[u8], kind: scenario::ChunkKind) -> Option<(Vec<u8>, (u32, u32))> {
    let parsed = scenario::Scenario::parse(bytes).unwrap();
    let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == kind)?;
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    Some((body, (chunk.major, chunk.minor)))
}

#[test]
fn every_campaign_world_and_physics_chunk_reads_exactly() {
    let paths = campaign_scenarios();
    if paths.is_empty() {
        eprintln!("no game/campaigns; skipping");
        return;
    }
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let bytes = fs::read(path).unwrap();
        let header = scenario::Scenario::parse(&bytes).unwrap().header;
        let (body, version) = chunk(&bytes, scenario::ChunkKind::World).unwrap();
        let world =
            scenario::world::read(&body, version).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(world.population_limit, header.options[7], "{name}: word 7, the limit");
        assert_eq!(world.wonders_needed, header.options[8], "{name}: word 8, the wonders");
        assert_eq!(world.victory_allowed, header.flags[0] != 0, "{name}: flag 0, victory");
        assert_eq!(world.entry_count, 0, "{name}");
        for team in 0..world.team_count {
            world.team(team, &mut |member| assert!((1..17).contains(&member), "{name}"));
        }
        let (body, version) = chunk(&bytes, scenario::ChunkKind::Other(8)).unwrap();
        let physics =
            scenario::physics::read(&body, version).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(physics.game_milliseconds, 0.0, "{name}: a scenario starts at time 0");
        assert_eq!(physics.interval_milliseconds, 1000 / physics.rate, "{name}");
        let rate = physics.rate as f32;
        let step = 1000.0 * world.game_speed / rate;
        assert!((physics.milliseconds_per_tick - step).abs() < 1e-3, "{name}: the speed's step");
        let per_second = rate / world.game_speed;
        assert!((physics.ticks_per_game_second - per_second).abs() < 1e-3, "{name}");
        eprintln!(
            "{name}: {} teams, limit {}, speed {}, rate {}, tick {}",
            world.team_count,
            world.population_limit,
            world.game_speed,
            physics.rate,
            physics.physics_tick
        );
    }
    assert_eq!(paths.len(), 37);
}

/// Every file in the user's `Saved Games` folder (the original's saved games share the scenario
/// container) reads: its header, its players and units, its world and physics.
#[test]
fn every_saved_game_reads() {
    let folder = root().join("installed/Empire Earth/Data/Saved Games");
    let paths = files_in(folder, None);
    if paths.is_empty() {
        eprintln!("no saved games in game/installed; skipping");
        return;
    }
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy();
        let bytes = fs::read(path).unwrap();
        scenario::Scenario::parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (players, _) = chunk(&bytes, scenario::ChunkKind::Players).unwrap();
        let mut units = 0u32;
        let summary = scenario::players::read(&players, &mut |_| {}, &mut |_| units += 1)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (body, version) = chunk(&bytes, scenario::ChunkKind::World).unwrap();
        scenario::world::read(&body, version).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let (body, version) = chunk(&bytes, scenario::ChunkKind::Other(8)).unwrap();
        let physics = scenario::physics::read(&body, version).unwrap();
        assert!(physics.game_milliseconds >= 0.0, "{name}: a clock that ran forward");
        // The tiles' visibility counters, which the game's start turns into explored tiles.
        let (body, _) = chunk(&bytes, scenario::ChunkKind::Map).unwrap();
        let map = scenario::map::Map::parse(&body).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let counters = map.counters(&mut |_, _, _, _| {});
        eprintln!(
            "{name}: {} players, {units} units, at {} ms, {counters} counters over {} players",
            summary.players,
            physics.game_milliseconds,
            map.tile_players()
        );
    }
}

/// The world chunk's flags against the header's game options, over every campaign scenario and
/// every saved game the user played in the original (`game/saves/original`). The game-state
/// record holds the options 8 bytes in (its `+0x408` is the options' `+0x400`, victory), so
/// `EEWorld::SetUpGame` (0052e7c8) sets the world's `+0xb9f` from the options' `+0x401` (teams
/// locked, the header's `flags[1]`) and `+0xb9a` from `+0x404` (cheat codes, `flags[4]`); the
/// saving constructor (0053fc80) writes those two back into the chunk, and the water byte 0.
/// So the chunk's bytes are the header's, and a load may take them from either
/// (`game::world_options`).
#[test]
fn the_world_chunks_flags_agree_with_the_header() {
    let mut paths = campaign_scenarios();
    paths.extend(files_in(root().join("saves/original"), Some("ees")));
    if paths.is_empty() {
        eprintln!("no game/campaigns or game/saves/original; skipping");
        return;
    }
    let mut flags = [[0u32; 2]; 3];
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let header = scenario::header::read(parsed.header_bytes).unwrap();
        let (body, version) = chunk(&bytes, scenario::ChunkKind::World).unwrap();
        let world = scenario::world::read(&body, version).unwrap();
        assert!(!world.water_flag, "file {index}: the water byte is written 0");
        assert_eq!(world.teams_locked, header.options.flags[1], "file {index}: teams locked");
        assert_eq!(world.cheats_allowed, header.options.flags[4], "file {index}: cheat codes");
        let values = [world.unit_improvements, world.teams_locked, world.cheats_allowed];
        for (count, value) in flags.iter_mut().zip(values) {
            assert!(value <= 1, "file {index}: a flag");
            count[usize::from(value)] += 1;
        }
    }
    eprintln!("{} files; improvements, teams locked, cheats as [0, 1]: {flags:?}", paths.len());
    assert!(paths.len() >= 37, "the campaigns at least");
}

/// Every saved game the user played in the original (`game/saves/original`) passes the check
/// the load screens make before loading one (`CheckSaveGameHeader` 005414d4,
/// `scenario::check::saved_game`), and so does every campaign scenario: the editor saves a
/// scenario through the same `Save`, with every chunk kind a saved game holds.
#[test]
fn every_saved_game_passes_the_load_check() {
    let saves = files_in(root().join("saves/original"), Some("ees"));
    if saves.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    for (index, path) in saves.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        assert_eq!(scenario::check::saved_game(&parsed), Ok(()), "saved game {index}");
    }
    for path in campaign_scenarios() {
        let bytes = fs::read(&path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(scenario::check::saved_game(&parsed), Ok(()), "{name}");
    }
}
