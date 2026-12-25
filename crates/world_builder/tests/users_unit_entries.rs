//! Every unit entry of the user's saved games written again from the world alone
//! (`World::save_entry`, `notes/saved-games-format.md` 6): each save is resumed as the app
//! resumes it (`world_builder::scenario_game`, the civilizations and the variant applied, so that
//! each class's maximum is the original's) and kept as its file has it (`Choices::as_saved`),
//! then each entry is written from the world, a fresh unit's entry with the unit's state over
//! it and no byte of the file, and compared with the file's field by field and byte for byte.
//! The saves are the original's (`game/saves/original`) and NeoEE's (`game/saves/neoee-*`),
//! named here by index only. Skips without the user's files.
//!
//! The test reports the fields that differ, with how many entries and the first; the matching
//! entries are counted. `SAVE_UNITS_KEY=field` prints every entry that differs in one field.

use scenario::persist::Field;
use scenario::players_fields::Unit as Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use world_builder::arena::Arena;
use world_builder::scenario_game::{Choices, ScenarioFile};
use world_builder::tables::Tables;

/// A world passes through several frames by value in a debug build.
const STACK_BYTES: usize = 256 << 20;
/// How many tests the saves are shared among.
const PARTS: usize = 8;
/// The lists, whose elements count together whatever their place.
const LISTS: [&str; 11] = [
    "points",
    "goal_queues",
    "goals",
    "waypoints",
    "production",
    "list_2",
    "occupants",
    "floats",
    "list_11",
    "list_13",
    "passengers",
];

/// The folder that holds `game/`.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every saved game the original wrote under `game/saves`, two levels deep, sorted.
fn saves() -> Vec<PathBuf> {
    let folder = root().join("game/saves");
    let mut found = Vec::new();
    let mut folders = vec![folder];
    for _ in 0..2 {
        let mut next = Vec::new();
        for entry in folders.iter().flat_map(fs::read_dir).flatten().flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() && (name == "original" || name.starts_with("neoee-")) {
                next.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")) {
                found.push(path);
            }
        }
        folders = next;
    }
    found.sort();
    found
}

/// The chunk of `kind` in a file, unpacked.
fn unpacked(file: &[u8], kind: scenario::ChunkKind) -> Vec<u8> {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == kind).unwrap();
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    body
}

/// Each field of a unit entry by its path, as its pretty `Debug` form names it: a named field
/// by its name, an element of a list or array by its place, so that two entries compare field
/// by field whatever their lists' lengths.
fn entry_fields(entry: &Entry<'_>) -> BTreeMap<String, String> {
    let text = format!("{entry:#?}");
    let mut path: Vec<(String, usize)> = Vec::new();
    let mut fields = BTreeMap::new();
    for line in text.lines().skip(1) {
        let trimmed = line.trim().trim_end_matches(',');
        if trimmed == "}" || trimmed == "]" || trimmed == ")" {
            path.pop();
            continue;
        }
        let (name, value) = match trimmed.split_once(": ") {
            Some((name, value)) if !name.contains(' ') && !name.contains('(') => {
                (name.to_string(), value.to_string())
            }
            _ => {
                let element = path.last_mut().map_or(0, |(_, count)| {
                    *count += 1;
                    *count - 1
                });
                (element.to_string(), trimmed.to_string())
            }
        };
        let above: Vec<&str> = path.iter().map(|(n, _)| n.as_str()).collect();
        let full =
            if above.is_empty() { name.clone() } else { format!("{}.{name}", above.join(".")) };
        if value.ends_with('{') || value.ends_with('[') || value.ends_with('(') {
            let head = value.trim_end_matches(['{', '[', '(']).trim();
            if head.chars().next().is_some_and(char::is_lowercase) {
                fields.insert(format!("{full}#"), head.to_string());
            }
            path.push((name, 0));
        } else {
            fields.insert(full, value);
        }
    }
    fields
}

/// A field's path with the places in lists (and the complex part's `Some`) collapsed, so a
/// field counts once whatever its place.
fn key_of(name: &str) -> String {
    let parts: Vec<&str> = name.split('.').collect();
    let keyed = (0..parts.len()).map(|at| {
        let listed = at > 0 && LISTS.contains(&parts[at - 1]);
        let some = at == 1 && parts[0] == "complex_unit";
        if listed || some { "#" } else { parts[at] }
    });
    keyed.collect::<Vec<_>>().join(".")
}

/// The bytes of a unit entry as the persist layer writes it.
fn entry_bytes(entry: &Entry<'_>) -> Vec<u8> {
    let mut out = vec![0u8; 1 << 20];
    let mut copy = *entry;
    let mut output = scenario::persist::Output::new(&mut out);
    copy.persist(&mut output).unwrap();
    let length = output.written() as usize;
    out.truncate(length);
    out
}

/// What one part found: entries, those the same byte for byte, those without a unit in the
/// world, and each differing field's count and first example.
#[derive(Default)]
struct Found {
    entries: u32,
    same: u32,
    missing: u32,
    parted: BTreeMap<String, (u32, String)>,
}

/// Compares every unit entry of save `index` (the file `bytes`) with the one the world writes.
fn compare(tables: &Tables, (index, bytes): (usize, &[u8]), found: &mut Found) {
    let players = unpacked(bytes, scenario::ChunkKind::Players);
    let read = scenario::players_fields::read(&players).unwrap();
    let mut file = ScenarioFile::read(&root(), bytes).unwrap();
    file.resume(bytes).unwrap();
    let mut arena = Arena::new(file.side);
    let choices = Choices { as_saved: true, ..Choices::plain(1) };
    let world = world_builder::scenario_game::world((tables, &mut arena), &file, choices).unwrap();
    let ids: BTreeMap<u32, u32> = (0u32..).zip(world.units()).map(|(at, u)| (u.id, at)).collect();
    let shown = std::env::var("SAVE_UNITS_KEY").ok();
    let mut out = vec![0u8; 1 << 20];
    for player in read.players.iter() {
        let groups = player.player.groups;
        for entry in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
            if entry.present == 0 {
                continue;
            }
            found.entries += 1;
            let Some(&at) = ids.get(&entry.rts.unit_id) else {
                found.missing += 1;
                continue;
            };
            let length = world.save_entry(at, &groups, &mut out).unwrap() as usize;
            if entry_bytes(&entry) == out[..length] {
                found.same += 1;
                continue;
            }
            let mut written = Entry::blank();
            written.persist(&mut scenario::persist::Reader::new(&out[..length])).unwrap();
            let (theirs, ours) = (entry_fields(&entry), entry_fields(&written));
            let names: BTreeSet<&String> = theirs.keys().chain(ours.keys()).collect();
            let unit = &world.units()[at as usize];
            for name in names {
                let (file, world_value) = (theirs.get(name), ours.get(name));
                if file == world_value {
                    continue;
                }
                let key = key_of(name);
                let example = format!(
                    "save {index} unit {:#x} class {} {name}: file {file:?} world {world_value:?} \
                     (hp {} of {}, alive {}, held {}, action {}, at {} {} {})",
                    entry.rts.unit_id,
                    entry.class_id,
                    unit.hit_points,
                    world.kind(unit.owner, unit.class).hit_points,
                    unit.alive,
                    unit.held,
                    unit.action,
                    unit.x,
                    unit.y,
                    unit.z
                );
                if shown.as_deref() == Some(key.as_str()) {
                    eprintln!("SHOW {example}");
                }
                found.parted.entry(key).or_insert((0, example)).0 += 1;
            }
        }
    }
}

/// Part `part` of the saves: every [`PARTS`]th from the `part`th.
fn every_unit_entry_writes_from_the_world_alone(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let paths = saves();
    if paths.is_empty() || !Path::new(&root().join("game/data/db")).exists() {
        eprintln!("no saved games under game/saves or no game data; skipping");
        return;
    }
    let tables = Tables::load(&root(), 1.0).unwrap();
    let mut found = Found::default();
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new().stack_size(STACK_BYTES);
        let (tables, found, paths) = (&tables, &mut found, &paths);
        let run = move || {
            for (index, path) in paths.iter().enumerate().skip(part).step_by(PARTS) {
                compare(tables, (index, &fs::read(path).unwrap()), found);
            }
        };
        builder.spawn_scoped(scope, run).unwrap().join().unwrap();
    });
    eprintln!("ENTRIES {} SAME {} MISSING {}", found.entries, found.same, found.missing);
    for (name, (count, example)) in &found.parted {
        eprintln!("PARTED {count} {name}  [{example}]");
    }
}

/// One test per part, so that `cargo nextest run` runs the parts side by side.
macro_rules! in_parts {
    ($($name:ident $part:literal)*) => {
        $( #[test] fn $name() { every_unit_entry_writes_from_the_world_alone($part); } )*
    };
}

in_parts! {
    every_unit_entry_writes_from_the_world_alone_0 0
    every_unit_entry_writes_from_the_world_alone_1 1
    every_unit_entry_writes_from_the_world_alone_2 2
    every_unit_entry_writes_from_the_world_alone_3 3
    every_unit_entry_writes_from_the_world_alone_4 4
    every_unit_entry_writes_from_the_world_alone_5 5
    every_unit_entry_writes_from_the_world_alone_6 6
    every_unit_entry_writes_from_the_world_alone_7 7
}
