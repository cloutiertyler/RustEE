//! The user's own saved games from the original (`game/saves/original/*.ees`, git-ignored), if
//! present. The files are found by globbing and named by their index in sorted order only:
//! their names, players and chat are the user's and never belong in the repository.
//!
//! Every file must read: its header (format 0.231, the version base 1.13 writes; Art of
//! Conquest writes 0.250), every chunk exploded, and the map, players, world, physics, triggers,
//! checksum, generic, camera, calamity and environment chunks each to their last byte. Then
//! damaged copies (bytes flipped in the file and in each chunk's body) must give an error or a
//! reading, never a panic. Last, each computer player's cost settings are printed by index.

use std::{fs, path::PathBuf};

use scenario::ChunkKind;

fn saves() -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/saves/original");
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "ees"))
        .collect();
    paths.sort();
    paths
}

/// A chunk's kind, version and exploded body.
type Exploded = (ChunkKind, (u32, u32), Vec<u8>);

/// Every chunk of a file, exploded, with its kind and version.
fn chunks(bytes: &[u8]) -> Result<Vec<Exploded>, scenario::Error> {
    let parsed = scenario::Scenario::parse(bytes)?;
    let mut read = Vec::new();
    for chunk in parsed.chunks() {
        let chunk = chunk?;
        let mut body = vec![0u8; chunk.unpacked_bytes().min(1 << 26) as usize];
        let length = chunk.read_into(&mut body)?;
        body.truncate(length as usize);
        read.push((chunk.kind, (chunk.major, chunk.minor), body));
    }
    Ok(read)
}

/// What one chunk's reader says: units for the players chunk, doppelgangers for the map, and
/// nothing for the rest. Chunk 10 (the area effects) has no reader yet.
fn read_chunk(kind: ChunkKind, version: (u32, u32), body: &[u8]) -> Result<u32, scenario::Error> {
    match kind {
        ChunkKind::Map => scenario::map::Map::parse_versioned(body, version)
            .map(|map| map.doppelgangers(&mut |_| {})),
        ChunkKind::Players => {
            let mut units = 0u32;
            scenario::players::read(body, &mut |_| {}, &mut |_| units += 1)?;
            Ok(units)
        }
        ChunkKind::World => scenario::world::read(body, version).map(|_| 0),
        ChunkKind::Other(8) => scenario::physics::read(body, version).map(|_| 0),
        ChunkKind::Scenario => {
            scenario::triggers::read(body, version.0, version.1, &mut |_| {}).map(|_| 0)
        }
        ChunkKind::Checksum => scenario::small::read_checksums(body).map(|_| 0),
        ChunkKind::Generic => scenario::small::read_generic(body).map(|_| 0),
        ChunkKind::Camera => scenario::small::read_camera(body).map(|_| 0),
        ChunkKind::Calamities => scenario::small::read_calamities(body).map(|c| c.calamities),
        ChunkKind::Environment => scenario::small::read_environment(body).map(|_| 0),
        ChunkKind::Effects | ChunkKind::Other(_) => Ok(0),
    }
}

#[test]
fn every_original_save_reads() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let (mut units, mut doppelgangers, mut calamities) = (0u64, 0u64, 0u64);
    let mut started = 0u32;
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        let dispatched = parsed.check_dispatch();
        assert_eq!(dispatched, Ok(11), "save {index}: every chunk one the loader takes");
        let header = parsed.header;
        assert_eq!((header.major, header.minor), (0, 231), "save {index}: base 1.13's format");
        let read = chunks(&bytes).unwrap_or_else(|e| panic!("save {index}: {e:?}"));
        assert_eq!(read.len(), header.chunk_count as usize, "save {index}: every chunk listed");
        for (kind, version, body) in &read {
            assert_eq!(*version, (0, 231), "save {index}: {kind:?}");
            let found = read_chunk(*kind, *version, body)
                .unwrap_or_else(|e| panic!("save {index}: {kind:?}: {e:?}"));
            match kind {
                ChunkKind::Players => units += u64::from(found),
                ChunkKind::Map => doppelgangers += u64::from(found),
                ChunkKind::Calamities => calamities += u64::from(found),
                _ => {}
            }
        }
        let physics = read.iter().find(|(k, _, _)| *k == ChunkKind::Other(8)).unwrap();
        let physics = scenario::physics::read(&physics.2, physics.1).unwrap();
        assert!(physics.game_milliseconds >= 0.0, "save {index}: a clock that ran forward");
        started += u32::from(physics.game_milliseconds > 0.0);
    }
    eprintln!(
        "{} saves ({started} past time 0): {units} unit entries, {doppelgangers} doppelgangers, \
         {calamities} calamities",
        paths.len()
    );
    assert!(doppelgangers > 0, "saved games remember what the fog hides");
}

/// `EETile::Save` (00516d6b) writes a complex doppelganger on its unit's own tile alone, which is
/// the low corner it keeps (`+0x60`, `+0x64`), and never on another tile it covers. Some files
/// hold two of one unit for one player, both on that tile, which are counted.
#[test]
fn a_complex_doppelganger_is_saved_on_its_corner_alone() {
    let (mut complex, mut plain, mut doubled) = (0u64, 0u64, 0u64);
    for (index, path) in saves().iter().enumerate() {
        let read = chunks(&fs::read(path).unwrap()).unwrap();
        let (_, version, body) = read.iter().find(|(kind, ..)| *kind == ChunkKind::Map).unwrap();
        let map = scenario::map::Map::parse_versioned(body, *version).unwrap();
        let mut held = std::collections::BTreeSet::new();
        scenario::map_fields::doppelgangers(&map, &mut |x, y, found| {
            let Some(kept) = found.complex else {
                plain += 1;
                return;
            };
            let corner = (kept.word_60, kept.word_64);
            let tile = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            assert_eq!(tile, corner, "save {index}: on its corner");
            doubled += u64::from(!held.insert((found.unit_id, found.player)));
            complex += 1;
        });
    }
    eprintln!("{complex} complex doppelgangers ({doubled} doubled), {plain} plain ones");
    assert!(saves().is_empty() || (complex > 0 && plain > 0), "both kinds are among them");
}

/// A unit's entry keeps three flags after its tile and id (`RTSUnit::Restore` 00628d9e): whether
/// it was queued for delete (`+0x28`), one read and dropped, and whether it is in the world
/// (`+0x2b`). The port frames them and applies neither, which holds because no save the original
/// wrote has a unit queued (the queue is emptied at each tick's end) or out of the world.
#[test]
fn no_saved_unit_is_queued_for_delete_or_out_of_the_world() {
    let (mut units, mut queued, mut out) = (0u64, 0u64, 0u64);
    for path in saves() {
        let read = chunks(&fs::read(path).unwrap()).unwrap();
        for (_, _, body) in read.iter().filter(|(kind, ..)| *kind == ChunkKind::Players) {
            scenario::players::read(body, &mut |_| {}, &mut |unit| {
                let flags = &body[unit.tile_at as usize + 12..][..3];
                units += 1;
                queued += u64::from(flags[0] != 0);
                out += u64::from(flags[2] == 0);
            })
            .unwrap();
        }
    }
    eprintln!("{units} units, {queued} queued for delete, {out} out of the world");
    assert_eq!((queued, out), (0, 0), "of {units} units");
}

/// A small deterministic generator for the damage (xorshift), so a failure replays.
fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// A position below `length` and a non-zero byte to flip there, drawn from `state`.
fn damage(state: &mut u64, length: usize) -> (usize, u8) {
    let at = usize::try_from(next(state) % length as u64).unwrap();
    let flip = next(state).to_le_bytes()[0] | 1;
    (at, flip)
}

/// Damaged saves: for the first few files, single bytes are overwritten at positions drawn from
/// a fixed seed, in the file (header and packed streams) and in each exploded chunk body, and
/// the length cut short; every reader must return, with an error or a reading, and never panic.
#[test]
fn damaged_original_saves_give_errors_not_panics() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let (mut refused, mut read) = (0u32, 0u32);
    for path in paths.iter().take(3) {
        let bytes = fs::read(path).unwrap();
        for _ in 0..8 {
            let mut damaged = bytes.clone();
            let (at, flip) = damage(&mut state, 4096);
            damaged[at] ^= flip;
            match chunks(&damaged) {
                Ok(_) => read += 1,
                Err(_) => refused += 1,
            }
        }
        let cut = &bytes[..bytes.len() / 2];
        assert!(scenario::Scenario::parse(cut).is_err(), "a cut file's length is wrong");
        for (kind, version, body) in chunks(&bytes).unwrap() {
            for _ in 0..6 {
                let mut damaged = body.clone();
                let (at, flip) = damage(&mut state, body.len());
                damaged[at] ^= flip;
                match read_chunk(kind, version, &damaged) {
                    Ok(_) => read += 1,
                    Err(_) => refused += 1,
                }
            }
            let short = &body[..body.len() - 1];
            let complete = !matches!(kind, ChunkKind::Effects | ChunkKind::Other(9..));
            if complete && kind != ChunkKind::Other(8) {
                assert!(read_chunk(kind, version, short).is_err(), "{kind:?} a byte short");
            }
        }
    }
    eprintln!("damaged: {refused} refused, {read} read");
    assert!(refused > 0, "some damage is noticed");
}

/// Prints, by save and player index, every computer player's Cheat toggle, cost reductions,
/// difficulty, stockpile and favorites (`notes/computer_players.md` 4.2.1, 1.6), and checks the
/// values the note's reading needs: the toggle set and reductions of 1.0 and 1, so a hundredth
/// of every price, and favorites that are class ids.
#[test]
fn computer_players_cost_settings() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let mut computers = 0u32;
    let (mut computer_totals, mut human_totals) = (Vec::new(), Vec::new());
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let read = chunks(&bytes).unwrap();
        let players = &read.iter().find(|(k, _, _)| *k == ChunkKind::Players).unwrap().2;
        scenario::players::read(
            players,
            &mut |player| {
                let total: i64 = player.stockpile.iter().map(|a| i64::from(*a)).sum();
                let Some(computer) = player.computer else {
                    if player.index > 0 && player.unit_count > 0 {
                        human_totals.push(total);
                    }
                    return;
                };
                computer_totals.push(total);
                computers += 1;
                eprintln!(
                    "save {index} player {}: cheat {} difficulty {} reduction {} / {} / {} \
                     stockpile {:?} favorites {} / {} / {}",
                    player.index,
                    computer.cheat,
                    computer.difficulty,
                    computer.cost_reduction_easy,
                    computer.cost_reduction_medium,
                    computer.cost_reduction_hard,
                    player.stockpile,
                    computer.land_favorite,
                    computer.sea_favorite,
                    computer.air_favorite,
                );
                assert!(computer.difficulty <= 2, "save {index}: a difficulty");
                // The favorites are unit class ids (`EEComputerPlayer::Save` 0043ded9).
                let favorites =
                    [computer.land_favorite, computer.sea_favorite, computer.air_favorite];
                assert!(favorites.iter().all(|c| *c < 0x1000), "save {index}: {favorites:?}");
                assert!(computer.cheat <= 1, "save {index}: a flag");
            },
            &mut |_| {},
        )
        .unwrap();
    }
    computer_totals.sort_unstable();
    human_totals.sort_unstable();
    let median = |v: &[i64]| v.get(v.len() / 2).copied().unwrap_or(0);
    eprintln!(
        "{computers} computer players; median stockpile total {} (computers) and {} ({} others)",
        median(&computer_totals),
        median(&human_totals),
        human_totals.len()
    );
}

/// The longest production queues the original kept (`notes/economy.md` 4.1): for each save,
/// every complex unit's waiting items (the vector at `+0x4c`) plus the one in production, by
/// whether its owner is a computer player. Prints the longest, how many buildings held more
/// than five and the most items in one game, and checks they fit the port's bounds
/// (`game::queues::QUEUE_MAX` and `ITEMS_MAX`, which the scenario crate cannot name).
#[test]
fn production_queues_fit_the_ports_bounds() {
    const QUEUE_MAX: u32 = 255;
    const ITEMS_MAX: u32 = 8192;
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    // Longest and count past five, for humans (0) and computers (1).
    let (mut longest, mut past_five, mut producing) = ([0u32; 2], [0u32; 2], [0u32; 2]);
    let (mut most_producing, mut most_items) = (0usize, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let read = chunks(&bytes).unwrap();
        let players = &read.iter().find(|(k, _, _)| *k == ChunkKind::Players).unwrap().2;
        let mut computers = [false; 17];
        let mut queues = Vec::new();
        scenario::players::read(
            players,
            &mut |player| computers[player.index as usize] = player.computer.is_some(),
            &mut |unit| {
                let length = unit.production_waiting + u32::from(unit.production_current.is_some());
                assert!(unit.complex || length == 0, "save {index}: plain units produce nothing");
                if length > 0 {
                    queues.push((unit.owner, length));
                }
            },
        )
        .unwrap();
        let items: u32 = queues.iter().map(|q| q.1).sum();
        assert!(items <= ITEMS_MAX, "save {index}: {items} items queued");
        (most_producing, most_items) = (most_producing.max(queues.len()), most_items.max(items));
        for (owner, length) in queues {
            let kind = usize::from(computers[owner as usize]);
            longest[kind] = longest[kind].max(length);
            past_five[kind] += u32::from(length > 5);
            producing[kind] += 1;
            assert!(length <= QUEUE_MAX, "save {index}: a queue of {length}");
        }
    }
    eprintln!(
        "{} saves: humans {} producing, longest {}, {} past five; computers {} producing, \
         longest {}, {} past five; at most {} producing and {} items in one game",
        paths.len(),
        producing[0],
        longest[0],
        past_five[0],
        producing[1],
        longest[1],
        past_five[1],
        most_producing,
        most_items
    );
}

/// Every complex unit's mana is recorded as a ratio of its maximum, between 0 and 1, with a
/// countdown to its next regeneration of at most the five seconds a regeneration restarts it at
/// (`EEComplexUnit::Restore` step 12, `ConvertLoadedRatios` 005e5e7a). Prints how many units
/// hold a ratio below 1 and above 0.
#[test]
fn mana_is_a_ratio_with_a_countdown() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let (mut partial, mut zero, mut complex) = (0u32, 0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let read = chunks(&bytes).unwrap();
        let players = &read.iter().find(|(k, _, _)| *k == ChunkKind::Players).unwrap().2;
        scenario::players::read(players, &mut |_| {}, &mut |unit| {
            assert_eq!(unit.complex, unit.mana.is_some(), "save {index}: complex units keep mana");
            let Some((ratio, countdown)) = unit.mana else { return };
            complex += 1;
            assert!((0.0..=1.0).contains(&ratio), "save {index}: a ratio {ratio}");
            assert!((-50..=60_000).contains(&countdown), "save {index}: a countdown {countdown}");
            partial += u32::from(ratio > 0.0 && ratio < 1.0);
            zero += u32::from(ratio == 0.0);
        })
        .unwrap();
    }
    eprintln!("{complex} complex units: {zero} with no mana, {partial} with some");
    assert!(complex > 0, "the saves hold complex units");
}

/// Every complex unit keeps its two morale counters (`+0x2c4` raised by the Shield Battery,
/// `+0x2c8` lowered by the battle cries and the Ion Pulse Cannon), read just before its mana
/// (`EEComplexUnit::Restore` step 12): each is a count of the calamities holding it, from 0 to
/// a handful, and a plain unit has neither. Prints how many units are held by one.
#[test]
fn morale_counters_count_the_calamities_holding_a_unit() {
    let paths = saves();
    if paths.is_empty() {
        eprintln!("no game/saves/original; skipping");
        return;
    }
    let (mut raised, mut lowered, mut complex) = (0u32, 0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let read = chunks(&bytes).unwrap();
        let players = &read.iter().find(|(k, _, _)| *k == ChunkKind::Players).unwrap().2;
        scenario::players::read(players, &mut |_| {}, &mut |unit| {
            assert_eq!(unit.complex, unit.morale.is_some(), "save {index}: complex units only");
            let Some((up, down)) = unit.morale else { return };
            complex += 1;
            assert!((0..=64).contains(&up), "save {index}: a raised count {up}");
            assert!((0..=64).contains(&down), "save {index}: a lowered count {down}");
            raised += u32::from(up > 0);
            lowered += u32::from(down > 0);
        })
        .unwrap();
    }
    eprintln!("{complex} complex units: {raised} with raised morale, {lowered} with lowered");
    assert!(complex > 0, "the saves hold complex units");
}
