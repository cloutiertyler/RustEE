//! Each player record of the user's saved games written from the world the app loads from them
//! (`game::save_player`, `World::player_record`, the units' buckets taken from the file: they are
//! the units' part), compared with the file's own record field by field: the census of how much
//! of `EEPlayer::Save` (0055aaa8) the port writes as the original does
//! (`notes/saved-games-format.md` 10). Saves are named by index only: their names are the user's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A player record's top-level fields as their `Debug` text, by name, its units' buckets left
/// out.
fn record_fields(body: &scenario::players_fields::PlayerBody<'_>) -> BTreeMap<String, String> {
    let mut body = *body;
    body.roster.buckets = [scenario::persist::List::EMPTY; scenario::players_fields::BUCKETS];
    let mut fields = BTreeMap::<String, String>::new();
    let mut name = String::new();
    for line in format!("{body:#?}").lines().skip(1) {
        let top = line.strip_prefix("    ").filter(|rest| !rest.starts_with(' '));
        if let Some((field, _)) = top.and_then(|rest| rest.split_once(':')) {
            name = field.to_string();
        }
        let text = fields.entry(name.clone()).or_default();
        text.push_str(line.trim());
        text.push('\n');
    }
    assert!(fields.len() > 20, "every step of the record");
    assert!(!fields.contains_key("roster") || !fields["roster"].contains("Unit {"), "no units");
    fields
}

/// The first line two `Debug` texts differ on.
fn first_difference(file: &str, port: &str) -> String {
    assert!(file != port, "two texts that differ");
    let lines = file.lines().zip(port.lines()).enumerate();
    let found = match lines.clone().find(|(_, (a, b))| a != b) {
        Some((at, (a, b))) => format!("line {at}: file {a} port {b}"),
        None => format!("lengths: file {} port {}", file.lines().count(), port.lines().count()),
    };
    assert!(!found.is_empty(), "a place named");
    found
}

/// The fields whose differences are known (`notes/saved-games-format.md` 10): the goal-id counter
/// the port does not keep (step 5); the pairs of statistics rows 13 to 16, of which the port keeps
/// how often they rose (step 9); `+0xb10` and `+0xb14`, running counts that a load counts
/// afresh in both games, so the port writes the fresh count where the file holds the count its
/// game ran to (step 10); the war state of two players (step 14); the repair sites naming units
/// the port lacks (step 19); the herds and step 24's floats, which the original's load changes
/// as the port's does, so a file holds them as they were before; and the units off the map
/// (step 25), which the port does not keep. Every other field of every player is the file's.
const GAPS: [&str; 8] = [
    "goal_counter",
    "statistics",
    "words_b10",
    "word_a28",
    "list_19",
    "objectives",
    "floats",
    "list_25",
];

/// The original's saved games under `game/saves/original`, sorted.
fn saves(root: &Path) -> Vec<PathBuf> {
    let folder = root.join("game/saves/original");
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    found.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")));
    found.sort();
    assert!(found.windows(2).all(|pair| pair[0] < pair[1]), "each once, in order");
    assert!(found.iter().all(|path| path.starts_with(root)), "under the checkout");
    found
}

/// Every saved game loaded as the app loads one (`Sim::resume_saved_game`), each player's record
/// written from the world and compared with the file's: the fields that differ are counted and
/// the first three of each shown.
#[test]
fn every_saved_game_s_players_write_from_the_world() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = saves(&root);
    if found.is_empty() || !root.join("game/data/db").exists() {
        eprintln!("no game/saves/original or game data; skipping");
        return;
    }
    let mut differing = BTreeMap::<String, u32>::new();
    let (mut players, mut exact) = (0u32, 0u32);
    for (index, path) in found.iter().enumerate() {
        let file = std::fs::read(path).unwrap();
        let (chunk, _) =
            crate::original_saves::unpacked(&file, scenario::ChunkKind::Players).unwrap();
        let read = scenario::players_fields::read(&chunk).unwrap();
        let text = path.to_str().unwrap();
        let (simulation, _, _) = crate::sim::Sim::for_scenario(&root, Some(text)).unwrap();
        let mut simulation = simulation.unwrap();
        simulation.resume_saved_game(&file).unwrap();
        simulation.keep_as_saved();
        let world = simulation.world().unwrap();
        for (slot, player) in (0u8..).zip(read.players.iter()) {
            if world.player(slot).is_none() {
                continue;
            }
            let roster = player.player.roster;
            let identity = game::save_player::Identity {
                name: roster.name,
                color: roster.color,
                civilization_name: player.player.civilization_name,
            };
            let shown = shown_by_file(&player.player);
            let mut room = vec![0u8; 1 << 24];
            let made = world.player_record(slot, (identity, &shown), &roster, &mut room).unwrap();
            let (file_fields, port_fields) = (record_fields(&player.player), record_fields(&made));
            players += 1;
            let mut same = true;
            for (name, text) in &file_fields {
                let port = &port_fields[name];
                if port != text {
                    same = false;
                    let count = differing.entry(name.clone()).or_default();
                    *count += 1;
                    if *count <= 3 {
                        let at = first_difference(text, port);
                        eprintln!("save {index} player {slot} {name}: {at}");
                    }
                }
            }
            exact += u32::from(same);
        }
    }
    eprintln!("{players} players, {exact} exact; fields differing: {differing:?}");
    assert!(players > 0, "players compared");
    let unknown: Vec<&String> = differing.keys().filter(|f| !GAPS.contains(&f.as_str())).collect();
    assert!(unknown.is_empty(), "fields that matched before differ: {unknown:?}");
}

/// This machine's interface as the file says it was (`game::save_player::Presentation`): what
/// the app keeps beside the world, which this census leaves out by taking it from the file.
fn shown_by_file<'a>(
    body: &scenario::players_fields::PlayerBody<'a>,
) -> game::save_player::Presentation<'a> {
    let shown = game::save_player::Presentation {
        chat_recipients: body.diplomacy.map(|stance| stance.flag),
        chat_type: body.word_9e0,
        selected_units: body.selected_units,
        saved_units: body.saved_groups.map(|group| group.units),
        purchase_window: [body.bytes[1], body.bytes[2]],
    };
    assert_eq!(shown.chat_type, body.word_9e0, "the file's");
    shown
}

/// A computer player's record's fields as their `Debug` text, by name, the managers and the
/// tuning block field by field (`civilization.word_e`).
fn computer_fields(record: &scenario::computer_fields::Computer<'_>) -> BTreeMap<String, String> {
    const OPENED: [&str; 3] = ["combat", "civilization", "tuning"];
    let mut fields = BTreeMap::<String, String>::new();
    let (mut name, mut parent) = (String::new(), String::new());
    for line in format!("{record:#?}").lines().skip(1) {
        let depth = line.len() - line.trim_start().len();
        let named = line.trim().split_once(':').map(|(field, _)| field.to_string());
        match (depth, named) {
            (4, Some(field)) => {
                parent.clone_from(&field);
                name = field;
            }
            (8, Some(field)) if OPENED.contains(&parent.as_str()) => {
                name = format!("{parent}.{field}");
            }
            _ => {}
        }
        let text = fields.entry(name.clone()).or_default();
        text.push_str(line.trim());
        text.push('\n');
    }
    assert!(fields.len() > 40, "every field of the record");
    assert!(fields.contains_key("tuning.words"), "the tuning block field by field");
    fields
}

/// The computer players' fields the port writes that may differ from the file's as loaded
/// (`notes/saved-games-format.md` 11): the build manager's base `+0x12c`, which the
/// original's load drops and makes anew, and a unit request the load drops.
const COMPUTER_GAPS: [&str; 2] = ["civilization.place_tile", "civilization.classes"];

/// A sub-group and its members each say their kind twice, before the record and in it (`+0x1d4`,
/// `+0x54`). The original's load makes the object by the first and then takes the second, by
/// which its next save writes: where they differ, that save can't be read.
fn kinds_said_twice(record: &scenario::computer_fields::Computer<'_>) {
    for group in record.combat.groups.iter() {
        for sub in group.subgroups.iter() {
            assert_eq!(sub.common.word_c, sub.kind, "a sub-group's kind");
            assert_eq!(sub.transport.is_some(), matches!(sub.kind, 3 | 4), "a transport's part");
            for member in sub.common.members.iter() {
                assert_eq!(member.word_54, member.kind, "a member's kind");
            }
        }
    }
}

/// Every saved game's computer players' records written from the world the app loads from them
/// (`game::computer::Computers::computer_record`), compared with the file's field by field: the
/// census of how much of `EEComputerPlayer::Save` (0043ded9) the port writes as the original
/// does (`notes/saved-games-format.md` 11). The fields the writer still takes from the file
/// compare equal by construction; the note lists them.
#[test]
fn every_saved_game_s_computer_players_write_from_the_world() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = saves(&root);
    if found.is_empty() || !root.join("game/data/db").exists() {
        eprintln!("no game/saves/original or game data; skipping");
        return;
    }
    let mut differing = BTreeMap::<String, u32>::new();
    let mut redrawn = 0u32;
    let mut unwritten = BTreeMap::<String, u32>::new();
    let mut leaf_differences = BTreeMap::<String, (u32, u32)>::new();
    let (mut players, mut exact) = (0u32, 0u32);
    for (index, path) in found.iter().enumerate() {
        let file = std::fs::read(path).unwrap();
        let (chunk, _) =
            crate::original_saves::unpacked(&file, scenario::ChunkKind::Players).unwrap();
        let read = scenario::players_fields::read(&chunk).unwrap();
        let text = path.to_str().unwrap();
        let (simulation, data, _) = crate::sim::Sim::for_scenario(&root, Some(text)).unwrap();
        let (mut simulation, data) = (simulation.unwrap(), data.unwrap());
        simulation.resume_saved_game(&file).unwrap();
        simulation.keep_as_saved();
        let difficulty = simulation.difficulty();
        let world = simulation.world().unwrap();
        let computers = crate::sim::computers_for((&world, &data), 0, difficulty);
        for (slot, player) in (0u8..).zip(read.players.iter()) {
            let Some(saved) = player.computer.as_ref() else { continue };
            if slot == 0 || world.player(slot).is_none() {
                continue;
            }
            let mut room = vec![0u8; 1 << 22];
            let made = computers.computer_record(&world, slot, (saved, &mut room)).unwrap();
            let mut made = made.expect("a computer player in a computer player's slot");
            // The favourites the load draws again where a class passes (`RefreshForNewEpoch`
            // 0043d330 under `CreatePlayers_0052f327`): counted, then the file's.
            let favorites = |r: &scenario::computer_fields::Computer<'_>| {
                [r.land_favorite, r.closing[26], r.closing[27]]
            };
            redrawn += u32::from(favorites(saved) != favorites(&made));
            made.land_favorite = saved.land_favorite;
            made.closing[26..28].copy_from_slice(&saved.closing[26..28]);
            let saved = &as_loaded(saved);
            let mut blank_room = vec![0u8; 1 << 22];
            let blank = scenario::persist::Field::blank();
            let alone = computers.computer_record(&world, slot, (&blank, &mut blank_room)).unwrap();
            let mut alone = alone.expect("the same computer player");
            alone.land_favorite = saved.land_favorite;
            alone.closing[26..28].copy_from_slice(&saved.closing[26..28]);
            let alone_fields = computer_fields(&alone);
            for (name, text) in &computer_fields(saved) {
                if !PARTS.contains(&name.as_str()) && alone_fields[name] != *text {
                    *unwritten.entry(name.clone()).or_default() += 1;
                }
            }
            kinds_said_twice(saved);
            kinds_said_twice(&alone);
            count_leaves(saved, &alone, (index, slot), &mut leaf_differences);
            let (file_fields, port_fields) = (computer_fields(saved), computer_fields(&made));
            players += 1;
            let mut same = true;
            for (name, text) in file_fields.iter().filter(|(n, _)| !PARTS.contains(&n.as_str())) {
                let port = &port_fields[name];
                if port != text {
                    same = false;
                    let count = differing.entry(name.clone()).or_default();
                    *count += 1;
                    if *count <= 3 {
                        let at = first_difference(text, port);
                        eprintln!("save {index} computer {slot} {name}: {at}");
                    }
                }
            }
            exact += u32::from(same);
        }
    }
    eprintln!(
        "{players} computer players, {exact} exact, {redrawn} with favourites redrawn; fields \
         differing: {differing:?}"
    );
    eprintln!("from a blank record, fields differing: {unwritten:?}");
    for (kind, (differ, seen)) in leaf_differences.iter().filter(|(_, c)| c.0 > 0) {
        eprintln!("leaf {kind}: differs in {differ} of {seen}");
    }
    assert!(players > 0, "computer players compared");
    let unknown: Vec<&String> =
        differing.keys().filter(|f| !COMPUTER_GAPS.contains(&f.as_str())).collect();
    assert!(unknown.is_empty(), "fields the port writes that differ: {unknown:?}");
    let unlisted: Vec<&String> =
        unwritten.keys().filter(|f| !COMPUTER_GAPS.contains(&f.as_str())).collect();
    assert!(unlisted.is_empty(), "fields made from a blank record that differ: {unlisted:?}");
    let leaf_gaps: Vec<&String> = leaf_differences
        .iter()
        .filter(|(kind, (differ, _))| *differ > 0 && !LEAF_GAPS.iter().any(|g| kind.starts_with(g)))
        .map(|(kind, _)| kind)
        .collect();
    assert!(leaf_gaps.is_empty(), "leaves written from the world that differ: {leaf_gaps:?}");
    let personnel = leaf_differences.get("combat.personnel[]");
    assert!(personnel.is_some_and(|(differ, seen)| *differ == 0 && *seen > 0), "the set kept");
}

/// The leaves of the parts written from the world that may differ from the file's
/// (`notes/saved-games-format.md` 11), each a path's start: the unit manager's records and the
/// favourites' log, which nothing but the save reads, written empty; the aid, whose packages the
/// original's save keeps by a town id (`FindTownById` 0055706e) that the towns a load rebuilds do
/// not keep; the attack groups' ids and counter, their tasks and the objects of their locations,
/// their members' personality floats and `+0x54`, the words with no field in the port, and
/// sub-groups and orders the port's load drops (which shift the rest); the requests' towns (a
/// request made at a town names the new id of the town nearest its tile, as the original's repair
/// does, `RefreshHomeTown` 00481c6b), made times and the class of a slot the file leaves 0; and
/// the explorers' requests the load drops. Every other leaf (the requests' keys, items, shares,
/// areas and tiles, the personnel's counter and set, the groups' sub-groups, members, legs and
/// routes) is the file's.
const LEAF_GAPS: [&str; 14] = [
    "civilization.pairs_d",
    "civilization.signed_d",
    "pairs",
    "combat.aid_units",
    "combat.packages",
    "combat.words",
    "combat.groups[].word",
    "combat.groups[].task.",
    "combat.groups[].orders",
    "combat.groups[].subgroups",
    "combat.requests[].items[].words[]",
    "combat.requests[].tail",
    "combat.requests[].word",
    "exploration_list",
];

/// A computer player's record as the original's load leaves it, where its repair changes what
/// the port writes back (`RestoreAfterLoad_0046db0e`): an epoch timer past 4,000,000,000 (the
/// "no epoch" mark, which a timer already overdue when saved also reads as) sets the retime
/// mark `+0x79` and ends an advance `+0x78`.
fn as_loaded<'a>(
    saved: &scenario::computer_fields::Computer<'a>,
) -> scenario::computer_fields::Computer<'a> {
    let mut loaded = *saved;
    let civilization = &mut loaded.civilization;
    // The research manager's first update arms its timer `+0x110` again (`FUN_00486a74`: its
    // flag `+0x118` is not saved), so the time the file holds is never read.
    civilization.word_c = 0;
    // The resource manager's lists, bytes and timers that its first update makes again, as the
    // repair clears `+0x187` (`FUN_0048c977`); the bytes `+0x180..+0x186` have no reader found.
    civilization.lists_a = [scenario::persist::List::EMPTY; 7];
    civilization.flags_a = [0, 0, 0, 0, 0, 0, 0, 0, civilization.flags_a[8]];
    civilization.tail_a = [0; 4];
    if civilization.word_e > 0xee6b_2800 {
        civilization.flag_e = 1;
        civilization.flags_e[3] = 0;
    }
    assert!(civilization.word_e <= 0xee6b_2800 || civilization.flag_e == 1, "marked");
    assert_eq!(loaded.tuning, saved.tuning, "the tuning block as saved");
    loaded
}

/// The parts of a computer player's record the census compares leaf by leaf, from a blank
/// record: the personnel's requests and counter, the attack groups and their counter, the aid,
/// the explorers' requests, the unit manager's records and the favourites' log.
const PARTS: [&str; 11] = [
    "civilization.pairs_d",
    "civilization.signed_d",
    "combat.aid_units",
    "combat.groups",
    "combat.packages",
    "combat.personnel",
    "combat.personnel_word",
    "combat.requests",
    "combat.words",
    "exploration_list",
    "pairs",
];

/// A record's `Debug` text as its leaves, each by its path (`combat.groups[0].task.words[1]`).
fn leaves(record: &scenario::computer_fields::Computer<'_>) -> BTreeMap<String, String> {
    let mut leaves = BTreeMap::<String, String>::new();
    // Each open level: its name, the next element's index, and whether it holds elements.
    let mut stack: Vec<(String, usize, bool)> = Vec::new();
    for line in format!("{record:#?}").lines().skip(1) {
        let text = line.trim().trim_end_matches(',');
        if text.starts_with('}') || text.starts_with(']') || text.starts_with(')') {
            stack.pop();
            continue;
        }
        let named = text.split_once(": ").filter(|(n, _)| !n.contains(' ') && !n.contains('('));
        let (name, rest) = match named {
            Some((name, rest)) => (format!(".{name}"), rest),
            None => match stack.last_mut() {
                Some((_, next, true)) => {
                    *next += 1;
                    (format!("[{}]", *next - 1), text)
                }
                _ => (String::new(), text),
            },
        };
        let path: String =
            stack.iter().map(|(n, _, _)| n.as_str()).chain([name.as_str()]).collect();
        if rest.ends_with('{') {
            stack.push((name, 0, false));
        } else if rest.ends_with('[') || rest.ends_with('(') {
            stack.push((name, 0, true));
        } else {
            leaves.insert(path.trim_start_matches('.').to_string(), rest.to_string());
        }
    }
    assert!(stack.len() <= 1, "every level closed");
    assert!(leaves.len() > 100, "every leaf");
    leaves
}

/// The file's leaves with its requests' keys as their ranks from 1, as the port writes them: each
/// request's key and own id, the sub-groups' request ids (0 for one not found), the explorers'
/// list and the counter.
fn ranked(mut leaves: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut ranks = BTreeMap::<String, String>::new();
    for rank in 0usize.. {
        let Some(key) = leaves.get(&format!("combat.requests[{rank}].key")).cloned() else {
            leaves.insert("combat.personnel_word".to_string(), (rank + 1).to_string());
            break;
        };
        ranks.insert(key, (rank + 1).to_string());
        for field in ["key", "signed"] {
            leaves.insert(format!("combat.requests[{rank}].{field}"), (rank + 1).to_string());
        }
    }
    for (path, value) in &mut leaves {
        let request = path.ends_with(".common.signed[0]");
        if request || path.starts_with("exploration_list[") {
            *value = ranks.get(value.as_str()).cloned().unwrap_or_else(|| "0".to_string());
        }
    }
    assert!(leaves.contains_key("combat.personnel_word"), "the counter");
    leaves
}

/// A leaf's path with its indices left out, to count a kind of leaf.
fn kind_of(path: &str) -> String {
    let mut kind = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '[' => {
                inside = true;
                kind.push('[');
            }
            ']' => {
                inside = false;
                kind.push(']');
            }
            _ if inside => {}
            _ => kind.push(c),
        }
    }
    assert!(!inside, "every index closed");
    kind
}

/// Counts the leaves of the parts ([`PARTS`]) where the record written from a blank one differs
/// from the file's as loaded with its keys ranked, by kind: in how many records each differs,
/// and in how many it stands; the first two of a kind are printed.
fn count_leaves(
    saved: &scenario::computer_fields::Computer<'_>,
    alone: &scenario::computer_fields::Computer<'_>,
    (index, slot): (usize, u8),
    counts: &mut BTreeMap<String, (u32, u32)>,
) {
    let (file, port) = (ranked(leaves(saved)), leaves(alone));
    let in_parts = |path: &str| {
        PARTS.iter().any(|part| {
            let rest = path.strip_prefix(part);
            rest.is_some_and(|r| r.is_empty() || r.starts_with('[') || r.starts_with('.'))
        })
    };
    let paths: std::collections::BTreeSet<&String> =
        file.keys().chain(port.keys()).filter(|p| in_parts(p)).collect();
    let mut kinds = BTreeMap::<String, bool>::new();
    for path in paths {
        let (file_leaf, port_leaf) = (file.get(path), port.get(path));
        let differs = kinds.entry(kind_of(path)).or_default();
        if file_leaf != port_leaf && !*differs {
            *differs = true;
            if counts.get(&kind_of(path)).is_none_or(|c| c.0 < 2) {
                eprintln!(
                    "save {index} computer {slot} {path}: file {file_leaf:?} port {port_leaf:?}"
                );
            }
        }
    }
    for (kind, differs) in kinds {
        let count = counts.entry(kind).or_default();
        (count.0, count.1) = (count.0 + u32::from(differs), count.1 + 1);
    }
    assert!(counts.values().all(|c| c.0 <= c.1), "a share of the records");
}
