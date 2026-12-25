//! Every projectile's entry of the user's saved games written again from the world alone
//! (`World::projectile_entry`, `notes/saved-games-format.md` 6): each save is resumed as the app
//! resumes it (`world_builder::scenario_game`) and kept as its file has it
//! (`Choices::as_saved`), its projectiles made shots in flight and remains as the original's
//! restore leaves them (`game::shot_entries`), then each projectile's entry is written from the
//! world, with no byte of the file, and compared with the file's field by field and byte for
//! byte. The saves are the original's (`game/saves/original`) and NeoEE's
//! (`game/saves/neoee-*`), named here by index only. Skips without the user's files.
//!
//! What no save can know is left out of the comparison: a goal's id, its creation time and
//! `+0xc` (`notes/saved-games-format.md` 6). Every other field must match. A projectile whose
//! attack goal names a unit saved dead hangs in the air from the load on, in Idle with no goal
//! (`ResolveReferences` 005e6024): its entry has that state, and all else as the file has it.
//! `SAVE_SHOTS_KEY=field` prints every entry that differs in one field.
//!
//! Each arrow, shell and bomb in the air is also checked against the speed the port launches
//! at: its record's `+0x238`, the level share of its launch speed (`InitializeFlight`
//! 00607e2b), must be the cosine of its angle times its launcher's speed as the loaded world has
//! the launcher's class for its owner (`shots::class_launch_speed`), unless an upgrade of that
//! class landed while it flew: then its owner's queue for the class has moved on to its next
//! level (`notes/saved-games-format.md` 6).

use scenario::persist::Field;
use scenario::players_fields::{GoalFields, Unit as Entry};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use world_builder::arena::Arena;
use world_builder::scenario_game::{Choices, ScenarioFile};
use world_builder::tables::Tables;

/// A world passes through several frames by value in a debug build.
const STACK_BYTES: usize = 256 << 20;
/// How many tests the saves are shared among.
const PARTS: usize = 4;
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

/// What one part found: projectile entries, those the same byte for byte, those the same but
/// for what no save can know, the unknowable fields that differ, those left hanging, and each other differing field's count and first example.
#[derive(Default)]
struct Found {
    entries: u32,
    same: u32,
    known_same: u32,
    unknowable: u32,
    hanging: u32,
    parted: BTreeMap<String, (u32, String)>,
    /// The ballistic projectiles in the air, and those launched before an upgrade landed.
    arcs: u32,
    arcs_upgraded: u32,
}

/// The fields of a goal no save can know: its id, its creation time and `+0xc`.
const UNKNOWABLE: [&str; 3] = ["base.id", "base.word_10", "base.word_c"];

/// Whether the load itself changes field `key` of a projectile it leaves hanging: its goals, its
/// action or its physics (`words_210`'s seventh).
fn hanging_changes(key: &str) -> bool {
    let physics = "complex_unit.#.words_210.6";
    assert_eq!(scenario::players_fields::ComplexUnit::PHYSICS_AT, 6, "the physics word");
    key.starts_with("complex_unit.#.goal_queues")
        || key == "complex_unit.#.word_1dc_before"
        || key == physics
}

/// Compares every projectile's entry of save `index` (the file `bytes`) with the one the world
/// writes.
fn compare(tables: &Tables, (index, bytes): (usize, &[u8]), found: &mut Found) {
    let players = unpacked(bytes, scenario::ChunkKind::Players);
    let read = scenario::players_fields::read(&players).unwrap();
    let mut file = ScenarioFile::read(&root(), bytes).unwrap();
    file.resume(bytes).unwrap();
    let mut arena = Arena::new(file.side);
    let choices = Choices { as_saved: true, ..Choices::plain(1) };
    let world = world_builder::scenario_game::world((tables, &mut arena), &file, choices).unwrap();
    let ids: BTreeSet<u32> = world.units().iter().map(|u| u.id).collect();
    let shown = std::env::var("SAVE_SHOTS_KEY").ok();
    let mut out = vec![0u8; 1 << 16];
    for player in read.players.iter() {
        for entry in player.player.roster.buckets.iter().flat_map(|bucket| bucket.iter()) {
            let Some(saved) = entry.complex_unit.filter(|_| entry.present != 0) else { continue };
            if ids.contains(&entry.rts.unit_id) {
                continue;
            }
            found.entries += 1;
            arc(&world, (index, &player.player), (entry.rts.unit_id, &saved), found);
            let length = world.projectile_entry(entry.rts.unit_id, &mut out).unwrap();
            let length = length.expect("every projectile of the file is the world's");
            // Its target saved dead: the load takes its goal and leaves it hanging in Idle.
            let goal = saved.goal_queues.iter().next().and_then(|q| q.goals.iter().next());
            let hangs = goal.is_some_and(|g| {
                matches!(g.fields, GoalFields::AttackUnit { target: u32::MAX, .. })
            });
            let length = length as usize;
            if entry_bytes(&entry) == out[..length] {
                found.same += 1;
                continue;
            }
            let mut written = Entry::blank();
            written.persist(&mut scenario::persist::Reader::new(&out[..length])).unwrap();
            let (theirs, ours) = (entry_fields(&entry), entry_fields(&written));
            if hangs {
                let after = written.complex_unit.expect("a complex unit");
                let goals = after.goal_queues.iter().map(|q| q.goals.count()).sum::<u32>();
                assert_eq!((after.word_1dc_before, goals), (5000, 0), "in Idle with no goal");
                found.hanging += 1;
            }
            let names: BTreeSet<&String> = theirs.keys().chain(ours.keys()).collect();
            let mut known = true;
            for name in names {
                let (file, world_value) = (theirs.get(name), ours.get(name));
                if file == world_value {
                    continue;
                }
                let key = key_of(name);
                if hangs && hanging_changes(&key) {
                    continue;
                }
                if UNKNOWABLE.iter().any(|u| key.ends_with(u)) {
                    found.unknowable += 1;
                    continue;
                }
                known = false;
                let example = format!(
                    "save {index} {:#x} class {} action {} {name}: file {file:?} world \
                     {world_value:?}",
                    entry.rts.unit_id, entry.class_id, saved.word_1dc_before
                );
                if shown.as_deref() == Some(key.as_str()) {
                    eprintln!("SHOW {example}");
                }
                found.parted.entry(key).or_insert((0, example)).0 += 1;
            }
            found.known_same += u32::from(known);
        }
    }
}

/// Checks the launch speed of projectile `id`, its record `saved`, when it is an arrow, shell or
/// bomb in the air, against its launcher's as `world` has it for `player`.
fn arc(
    world: &game::world::World<'_>,
    (index, player): (usize, &scenario::players_fields::PlayerBody<'_>),
    (id, saved): (u32, &scenario::players_fields::ComplexUnit<'_>),
    found: &mut Found,
) {
    const ADVANCE: u32 = 10003;
    let Some(shot) = world.shots().iter().find(|s| s.id == id) else { return };
    if shot.ballistic.is_none() || saved.word_1dc_before != ADVANCE {
        return;
    }
    let (Some(shell), range) =
        (world.class(shot.projectile), world.kind(shot.source.owner, shot.source.class).range)
    else {
        return;
    };
    if shot.projectile == shot.source.class || range <= 0.0 {
        return;
    }
    found.arcs += 1;
    let launch = game::shots::class_launch_speed(shell, range);
    let speed = f32::from_bits(saved.words_210[scenario::players_fields::ComplexUnit::SPEED_AT]);
    let level = rts_engine::trig::cos(saved.orientations[1][1]) * launch;
    if (speed - level).abs() <= level.abs() * 1.0e-5 {
        return;
    }
    let queued = player.improvements.iter().any(|q| q.key == u32::from(shot.source.class));
    assert!(queued, "save {index}: {id:#x} launched at {speed}, its class at {level}");
    found.arcs_upgraded += 1;
}

/// Part `part` of the saves: every [`PARTS`]th from the `part`th.
fn every_projectile_entry_writes_from_the_world_alone(part: usize) {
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
    eprintln!(
        "ENTRIES {} SAME {} SAME_BUT_UNKNOWABLE {} UNKNOWABLE_FIELDS {} HANGING {} ARCS {} \
         LAUNCHED_BEFORE_AN_UPGRADE {}",
        found.entries,
        found.same,
        found.known_same,
        found.unknowable,
        found.hanging,
        found.arcs,
        found.arcs_upgraded
    );
    // The user's saves hold one such volley: eleven arrows of one player in the air as its
    // archers' second range level landed.
    assert!(found.arcs_upgraded <= 11, "few launched before an upgrade landed");
    for (name, (count, example)) in &found.parted {
        eprintln!("PARTED {count} {name}  [{example}]");
    }
    // A target the original saved alive may be dead in the port's world (a unit's own restore,
    // `crate::restore`), which writes it -1 as the original writes a dead one: that alone may
    // differ.
    let target = "complex_unit.#.goal_queues.#.goals.#.fields.target";
    assert!(found.parted.keys().all(|k| k == target), "only a dead target differs");
    assert!(found.parted.get(target).is_none_or(|(count, _)| *count <= 2), "a few targets");
    assert!(found.hanging <= 4, "few left hanging");
    assert!(found.same + found.known_same + 2 >= found.entries, "every entry");
}

/// One test per part, so that `cargo nextest run` runs the parts side by side.
macro_rules! in_parts {
    ($($name:ident $part:literal)*) => {
        $( #[test] fn $name() { every_projectile_entry_writes_from_the_world_alone($part); } )*
    };
}

in_parts! {
    every_projectile_entry_writes_from_the_world_alone_0 0
    every_projectile_entry_writes_from_the_world_alone_1 1
    every_projectile_entry_writes_from_the_world_alone_2 2
    every_projectile_entry_writes_from_the_world_alone_3 3
}
