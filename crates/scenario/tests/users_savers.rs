//! The original's savers against what it wrote: every campaign scenario in the user's data
//! (`game/campaigns`) and every saved game the user played in the original
//! (`game/saves/original`, named by index only), when present. Each header read in full
//! (`scenario::header`) and written again must be the file's header byte for byte, and each
//! checksum, generic, camera, map, players, scenario, world, multiplayer, effects,
//! calamities and environment chunk read and written again must be the chunk's unpacked body byte for byte. Then the whole file is assembled from those writers and
//! the other chunks as they were, and must read back to the same bodies.

use std::{collections::HashMap, fs, path::PathBuf};

use scenario::{Chunk, ChunkKind, Scenario, map_fields::Doppelganger};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

fn files() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for campaign in fs::read_dir(root().join("campaigns")).into_iter().flatten().flatten() {
        let folder = campaign.path().join("scenarios");
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().extension().is_some_and(|e| e == "scn") {
                paths.push(entry.path());
            }
        }
    }
    for entry in fs::read_dir(root().join("saves/original")).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|e| e == "ees") {
            paths.push(entry.path());
        }
    }
    paths.sort();
    paths
}

/// The unpacked body of a chunk.
fn body(chunk: &Chunk<'_>) -> Vec<u8> {
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    let length = chunk.read_into(&mut body).unwrap();
    body.truncate(length as usize);
    body
}

/// The chunk written again by its saver, or `None` for a kind without one.
fn rewritten(kind: ChunkKind, version: (u32, u32), body: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; body.len() + 64];
    let length = match kind {
        ChunkKind::Checksum => {
            let read = scenario::small::read_checksums(body).unwrap();
            scenario::small::write_checksums_read(&read, &mut out)
        }
        ChunkKind::Generic => {
            scenario::small::write_generic(scenario::small::read_generic(body).unwrap(), &mut out)
        }
        ChunkKind::Camera => {
            scenario::small::write_camera(scenario::small::read_camera(body).unwrap(), &mut out)
        }
        ChunkKind::Other(8) => {
            let fields = scenario::physics_fields::read(body, version).unwrap();
            scenario::physics_fields::write(&fields, &mut out)
        }
        ChunkKind::Calamities => {
            let chunk = scenario::calamity_fields::read(body).unwrap();
            scenario::calamity_fields::write(&chunk, &mut out)
        }
        ChunkKind::World => {
            let settings = scenario::world::read(body, version).unwrap();
            scenario::world::write(&settings, version, &mut out)
        }
        ChunkKind::Map => {
            let map = scenario::map::Map::parse_versioned(body, version).unwrap();
            let header = scenario::map_fields::Header::of(&map);
            let mut source = FileMap::of(&map);
            let (all, complex) = source.counts();
            let length = scenario::map_fields::bytes(&header, all, complex).unwrap() as usize;
            out.resize(length, 0);
            scenario::map_fields::write(&header, &mut source, &mut out)
        }
        ChunkKind::Scenario => return Some(triggers_again(body, version)),
        ChunkKind::Players => {
            let chunk = scenario::players_fields::read(body).unwrap();
            out.resize(scenario::players_fields::bytes(&chunk).unwrap() as usize, 0);
            scenario::players_fields::write(&chunk, &mut out)
        }
        ChunkKind::Effects => {
            let effects = scenario::effect_fields::read(body, version).unwrap();
            out.resize(scenario::effect_fields::bytes(&effects).unwrap() as usize, 0);
            scenario::effect_fields::write(&effects, &mut out)
        }
        ChunkKind::Environment => {
            let read = scenario::small::read_environment(body).unwrap();
            scenario::small::write_environment(&read, &mut out)
        }
        _ => return None,
    };
    out.truncate(length.unwrap() as usize);
    Some(out)
}

/// The scenario chunk read into its pools and written again by `triggers::write`.
fn triggers_again(body: &[u8], (major, minor): (u32, u32)) -> Vec<u8> {
    use scenario::triggers::{self, Record};
    let (mut t, mut c, mut e) = (Vec::new(), Vec::new(), Vec::new());
    let (mut o, mut a, mut p) = (Vec::new(), Vec::new(), Vec::new());
    let mut extra = Vec::new();
    let summary = triggers::read(body, major, minor, &mut |record| match record {
        Record::Trigger(x) => t.push(x),
        Record::Condition(x) => c.push(x),
        Record::Effect(x) => e.push(x),
        Record::Object(x) => o.push(x),
        Record::Area(x) => a.push(x),
        Record::Pending(x) => p.push(x),
        Record::Extra(x) => extra.push(x),
    })
    .unwrap();
    let pools = triggers::Pools {
        triggers: &t,
        conditions: &c,
        effects: &e,
        objects: &o,
        areas: &a,
        pending: &p,
        extra: &extra,
    };
    let mut written = vec![0u8; triggers::write::bytes(&pools, &summary).unwrap() as usize];
    let length = triggers::write(&pools, &summary, &mut written).unwrap();
    assert_eq!(length as usize, written.len(), "as measured");
    written
}

/// A map chunk's cells as a parsed file holds them, for `map_fields::write` to write again.
#[derive(Default)]
struct FileMap {
    tiles: HashMap<(u32, u32), (f32, Vec<u8>)>,
    doppelgangers: HashMap<(u32, u32), Vec<Doppelganger>>,
    terrain: HashMap<(u32, u32), (u8, u8)>,
    vertices: HashMap<(u32, u32), (f32, u8)>,
}

impl FileMap {
    fn of(map: &scenario::map::Map<'_>) -> FileMap {
        let mut file = FileMap::default();
        scenario::map_fields::tiles(map, &mut |x, y, elevation, block| {
            file.tiles.insert((x, y), (elevation, block.to_vec()));
        });
        scenario::map_fields::doppelgangers(map, &mut |x, y, record| {
            file.doppelgangers.entry((x, y)).or_default().push(record);
        });
        map.terrain(&mut |cell| {
            file.terrain.insert((cell.x, cell.y), (cell.terrain, cell.variant));
        });
        map.vertices(&mut |vertex| {
            file.vertices.insert((vertex.x, vertex.y), (vertex.height, vertex.shade));
        });
        file
    }

    fn counts(&self) -> (u32, u32) {
        let all = self.doppelgangers.values().map(Vec::len).sum::<usize>();
        let complex = self.doppelgangers.values().flatten().filter(|d| d.complex.is_some()).count();
        (u32::try_from(all).unwrap(), u32::try_from(complex).unwrap())
    }
}

impl scenario::map_fields::Source for FileMap {
    fn tile(&mut self, x: u32, y: u32, visibility: &mut [u8]) -> f32 {
        let (elevation, block) = &self.tiles[&(x, y)];
        visibility.copy_from_slice(block);
        *elevation
    }
    fn doppelganger_count(&mut self, x: u32, y: u32) -> u32 {
        u32::try_from(self.doppelgangers.get(&(x, y)).map_or(0, Vec::len)).unwrap()
    }
    fn doppelganger(&mut self, x: u32, y: u32, which: u32) -> Doppelganger {
        self.doppelgangers[&(x, y)][which as usize]
    }
    fn terrain(&mut self, x: u32, y: u32) -> (u8, u8) {
        self.terrain[&(x, y)]
    }
    fn vertex(&mut self, x: u32, y: u32) -> (f32, u8) {
        self.vertices[&(x, y)]
    }
}

#[test]
fn every_header_and_small_chunk_writes_back() {
    let paths = files();
    if paths.is_empty() {
        eprintln!("no game/campaigns or game/saves/original; skipping");
        return;
    }
    let mut written = 0u32;
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let parsed = Scenario::parse(&bytes).unwrap();
        let header = scenario::header::read(parsed.header_bytes)
            .unwrap_or_else(|e| panic!("file {index}: header {e:?}"));
        assert_eq!(header.name, parsed.header.name, "file {index}: the same name");
        assert_eq!(header.options.words, parsed.header.options, "file {index}: the same words");
        assert_eq!(header.kind_count, parsed.header.chunk_count, "file {index}: the same kinds");
        let mut out = vec![0u8; parsed.header_bytes.len() + 64];
        let length = scenario::header::write(&header, &mut out).unwrap() as usize;
        assert_eq!(out[..length], *parsed.header_bytes, "file {index}: the header");
        let chunks: Vec<Chunk<'_>> = parsed.chunks().map(Result::unwrap).collect();
        let mut bodies = Vec::new();
        for chunk in &chunks {
            let unpacked = body(chunk);
            let version = (chunk.major, chunk.minor);
            match rewritten(chunk.kind, version, &unpacked) {
                Some(again) => {
                    assert_eq!(again, unpacked, "file {index}: chunk {:?}", chunk.kind);
                    written += 1;
                    bodies.push(again);
                }
                None => bodies.push(unpacked),
            }
        }
        // The file again from the written header and bodies, stored, reads back the same.
        let stored: Vec<Chunk<'_>> =
            chunks.iter().zip(&bodies).map(|(chunk, body)| Chunk { body, ..*chunk }).collect();
        let total: usize = 4 + length + bodies.iter().map(|b| 16 + b.len()).sum::<usize>();
        let mut file = vec![0u8; total];
        let file_length = scenario::write(&out[..length], &stored, &mut file).unwrap();
        let again = Scenario::parse(&file[..file_length as usize]).unwrap();
        assert_eq!(again.header_bytes, parsed.header_bytes, "file {index}: header again");
        for (chunk, wanted) in again.chunks().zip(&bodies) {
            assert_eq!(body(&chunk.unwrap()), *wanted, "file {index}: a chunk again");
        }
    }
    eprintln!("{} files: headers and {written} small chunks written back", paths.len());
    assert!(written >= 11 * u32::try_from(paths.len()).unwrap(), "every chunk");
}

/// The players chunk read field for field (`scenario::players_fields`) agrees with the reader
/// play uses (`scenario::players`): the same players with the same names, stockpiles, stances
/// and epochs, and the same units in the same order with the same classes, tiles, ids, hit
/// points, transformations and current goals.
#[test]
fn every_players_chunk_reads_the_same_both_ways() {
    let paths = files();
    let mut units_seen = 0u64;
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let parsed = Scenario::parse(&bytes).unwrap();
        let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == ChunkKind::Players);
        let body = body(&chunk.unwrap());
        let (mut players, mut units) = (Vec::new(), Vec::new());
        scenario::players::read(&body, &mut |p| players.push(p), &mut |u| units.push(u)).unwrap();
        let fields = scenario::players_fields::read(&body).unwrap();
        let mut at = 0usize;
        for (number, player) in fields.players.iter().enumerate() {
            let known = &players[number];
            let body = &player.player;
            assert_eq!(body.roster.name, known.name, "file {index}: a name");
            let stockpile: Vec<i32> = body.stockpile.iter().collect();
            assert_eq!(stockpile, known.stockpile, "file {index}: a stockpile");
            let stances: Vec<u32> = body.diplomacy.iter().map(|s| s.stance).collect();
            assert_eq!(stances, known.diplomacy, "file {index}: stances");
            let epoch = body.tree.tree.map(|tree| tree.epochs[0]);
            assert_eq!(epoch, known.epoch, "file {index}: the epoch");
            assert_eq!(player.computer.is_some(), known.computer.is_some(), "file {index}");
            if let (Some(computer), Some(known)) = (player.computer, known.computer) {
                assert_eq!(computer.tuning.flags[1], known.cheat, "file {index}: cheat");
                assert_eq!(computer.combat.personnel.count(), known.personnel_count);
            }
            for unit in body.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
                if unit.present == 0 {
                    continue;
                }
                let known = &units[at];
                at += 1;
                assert_eq!(unit.class_id, known.class_id, "file {index}: a class");
                assert_eq!(unit.rts.unit_id, known.unit_id, "file {index}: an id");
                assert_eq!(unit.rts.tile, [known.tile_x, known.tile_y], "file {index}: a tile");
                assert_eq!(unit.unit.hit_points.to_bits(), known.hit_points.to_bits());
                let transform = unit.complex_unit.map(|c| c.transformation);
                assert_eq!(transform, known.transform, "file {index}: a transformation");
                let first = unit
                    .complex_unit
                    .and_then(|c| c.goal_queues.iter().next())
                    .and_then(|queue| queue.goals.iter().next());
                assert_eq!(first.is_some(), known.goal.is_some(), "file {index}: a goal");
            }
        }
        assert_eq!(at, units.len(), "file {index}: every unit");
        units_seen += at as u64;
    }
    eprintln!("{} players chunks, {units_seen} units agree", paths.len());
}

/// The words of the original's files that name a unit by id hold -1 for none and never 0, which
/// it would look up as the world's first unit (`ResolveReferences` 005e6024). The place a
/// citizen gathers at (`+0x1f8`) alone holds 0 in old scenarios, and has a rule of its own
/// (`game`'s `World::saved_place`). Counted word by word: 0, -1 and a unit's id.
#[test]
fn the_games_files_write_minus_one_for_no_unit() {
    use scenario::players_fields::GoalFields;
    let mut counts = std::collections::BTreeMap::<&str, [u32; 3]>::new();
    for path in files() {
        let bytes = fs::read(path).unwrap();
        let parsed = Scenario::parse(&bytes).unwrap();
        let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == ChunkKind::Players);
        let body = body(&chunk.unwrap());
        let fields = scenario::players_fields::read(&body).unwrap();
        let buckets = fields.players.iter().flat_map(|p| p.player.roster.buckets);
        for unit in buckets.flat_map(|b| b.iter()).filter(|u| u.present != 0) {
            let Some(complex) = unit.complex_unit else { continue };
            let mut words = vec![
                ("container", complex.words_1cc[0]),
                ("next", complex.words_1cc[1]),
                ("airport", complex.words_1cc[2]),
                ("holder", complex.holder),
                ("place", complex.state.word_1f8),
                ("attacker", complex.attacker.word_1dc),
                ("reference", complex.attacker.word_1e0),
                ("gathered", complex.motion.word_d),
            ];
            for goal in complex.goal_queues.iter().flat_map(|q| q.goals.iter()) {
                match goal.fields {
                    GoalFields::AttackUnit { target, .. } => words.push(("attacked", target)),
                    GoalFields::BuildRepair { target, .. } => words.push(("built", target)),
                    GoalFields::Gather { target, site, .. } => {
                        words.extend([("resource", target), ("storage", site)]);
                    }
                    GoalFields::HealUnit { target: Some((id, _)), .. } => {
                        words.push(("healed", id));
                    }
                    _ => {}
                }
            }
            for (name, word) in words {
                let kind = [0, u32::MAX].iter().position(|none| *none == word).unwrap_or(2);
                counts.entry(name).or_default()[kind] += 1;
            }
        }
    }
    eprintln!("0, -1, an id: {counts:#?}");
    for (name, [zeros, ..]) in counts {
        assert!(name == "place" || zeros == 0, "{name}: {zeros} name the first unit");
    }
}
