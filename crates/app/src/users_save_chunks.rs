//! The user's saved games written by the original (`game/saves/original`, and NeoEE's own saves
//! beside the recordings, `game/saves/neoee-*`), when present: each resumed as `--saved-game`
//! resumes it, then the chunks `crate::original_saves` writes from the world alone (with what
//! the game holds beside it, restored at the load as the app restores it) compared with the
//! file's own, field by field, then byte for byte. Saves are named by index only: their names
//! are the user's.

use std::path::{Path, PathBuf};

use crate::original_saves::{self, Beside};

/// The `.ees` files of the user's original and NeoEE saves, sorted.
fn saves(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in ["original", "neoee-2026-12-20", "neoee-2026-12-20-fight", "neoee-live"] {
        for entry in std::fs::read_dir(root.join("game/saves").join(folder)).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")) {
                found.push(path);
            }
        }
    }
    found.sort();
    assert!(found.iter().all(|p| p.starts_with(root)), "under the root");
    found
}

/// The first offset where `ours` and `theirs` differ, or `None` when they are the same bytes.
fn first_difference(ours: &[u8], theirs: &[u8]) -> Option<usize> {
    let shorter = ours.len().min(theirs.len());
    let at = (0..shorter).find(|i| ours[*i] != theirs[*i]);
    let found = at.or((ours.len() != theirs.len()).then_some(shorter));
    assert!(found.is_some() || ours == theirs, "the same bytes when no difference");
    found
}

/// The named fields of a chunk's reading that differ, as `name: ours / theirs`.
fn fields_differing(ours: &str, theirs: &str) -> String {
    let split = |text: &str| -> Vec<String> {
        text.split([',', '{', '}']).map(|part| part.trim().to_owned()).collect()
    };
    let (a, b) = (split(ours), split(theirs));
    let differing: Vec<String> =
        a.iter().zip(&b).filter(|(x, y)| x != y).map(|(x, y)| format!("{x} / {y}")).collect();
    if differing.is_empty() {
        "the same fields, other bytes".to_owned()
    } else {
        differing.join("; ")
    }
}

/// A chunk's fields as text, for [`fields_differing`].
fn reading(kind: scenario::ChunkKind, body: &[u8]) -> String {
    let format = original_saves::ORIGINAL_FORMAT;
    match kind {
        scenario::ChunkKind::World => format!("{:?}", scenario::world::read(body, format)),
        scenario::ChunkKind::Other(8) => {
            format!("{:?}", scenario::physics_fields::read(body, format))
        }
        scenario::ChunkKind::Environment => {
            format!("{:?}", scenario::small::read_environment(body))
        }
        scenario::ChunkKind::Checksum => format!("{:?}", scenario::small::read_checksums(body)),
        scenario::ChunkKind::Calamities => {
            let chunk = scenario::calamity_fields::read(body);
            let calamities = chunk.map(|c| c.calamities().collect::<Vec<_>>());
            format!("{calamities:?}")
        }
        _ => format!("{body:?}"),
    }
}

/// What the game holds beside the world, as the app restores it at the load of `file`: the map
/// seed, the zoom, the chat log's lines and the main form's bytes, and the physics this machine
/// ran (which the port's own loop does not keep; `notes/saved-games-format.md` 3).
fn restored_beside(
    file: &[u8],
) -> (u32, f32, crate::chat_history::History, [u8; 2], scenario::physics_fields::Fields) {
    let (generic, _) = original_saves::unpacked(file, scenario::ChunkKind::Generic).unwrap();
    let (world, version) = original_saves::unpacked(file, scenario::ChunkKind::World).unwrap();
    let settings = scenario::world::read(&world, version).unwrap();
    let mut said = crate::chat_history::History::new();
    said.restore(&settings);
    let (physics, version) = original_saves::unpacked(file, scenario::ChunkKind::Other(8)).unwrap();
    let machine = scenario::physics_fields::read(&physics, version).unwrap();
    let seed = scenario::small::read_generic(&generic).unwrap();
    (seed, settings.zoom, said, settings.interface, machine)
}

/// The world chunk written from `world`, with the last town id of `file`. A load numbers the
/// towns it rebuilds after the file's last id (`game::world_options`), as the original's does, so
/// the world's counter is past the file's by the ids the load gave: that much is checked, and
/// the rest of the chunk is compared.
fn with_file_counter(world: &game::world::World<'_>, beside: &Beside<'_>, file: &[u8]) -> Vec<u8> {
    let (theirs, version) = original_saves::unpacked(file, scenario::ChunkKind::World).unwrap();
    let counter = scenario::world::read(&theirs, version).unwrap().town_counter;
    let mut ours = original_saves::world_chunk(world, beside).unwrap();
    let mut played = game::original::played(world);
    assert!(played.town_counter >= counter, "the load's towns numbered after the file's");
    played.town_counter = counter;
    scenario::world::set_settings(&mut ours, version, played).unwrap();
    ours
}

/// The chunks written from the world of one save, by kind, beside the file's own.
fn chunks_of(root: &Path, path: &Path) -> Vec<(scenario::ChunkKind, Vec<u8>, Vec<u8>)> {
    let file = std::fs::read(path).unwrap();
    let text = path.to_str().unwrap();
    let (simulation, _, _) = crate::sim::Sim::for_scenario(root, Some(text)).unwrap();
    let mut simulation = simulation.unwrap();
    simulation.keep_as_saved();
    simulation.resume_saved_game(&file).unwrap();
    let world = simulation.world().unwrap();
    let (map_seed, zoom, said, interface, machine) = restored_beside(&file);
    let beside = Beside { zoom, said: &said, interface, machine: &machine };
    let (players, _) = original_saves::unpacked(&file, scenario::ChunkKind::Players).unwrap();
    let fields = scenario::players_fields::read(&players).unwrap();
    let names: Vec<Option<&[u8]>> =
        fields.players.iter().map(|p| Some(p.player.roster.name)).collect();
    let ours = [
        (scenario::ChunkKind::Generic, original_saves::generic_chunk(map_seed)),
        (
            scenario::ChunkKind::Checksum,
            original_saves::checksum_chunk(&world, &names, map_seed).unwrap(),
        ),
        (scenario::ChunkKind::Environment, original_saves::environment_chunk(&world)),
        (scenario::ChunkKind::Calamities, original_saves::calamities_chunk(&world).unwrap()),
        (scenario::ChunkKind::World, with_file_counter(&world, &beside, &file)),
        (scenario::ChunkKind::Other(8), original_saves::multiplayer_chunk(&world, &beside)),
    ];
    ours.into_iter()
        .map(|(kind, body)| {
            let (theirs, _) = original_saves::unpacked(&file, kind).unwrap();
            (kind, body, theirs)
        })
        .collect()
}

/// Whether the chunk of `kind` the port wrote, `ours`, agrees with the file's, `theirs`, in
/// every field the world holds: the whole chunk for the world and generic chunks; all but the
/// environment's `+0x50`, which the original's constructor never sets
/// (`original_saves::environment_chunk`); and in the multiplayer chunk the generator (for a game
/// saved past time 0, `notes/saved-games-format.md` 4), the clock, the area effects' beat, the
/// civilization timer's flags and the end, the rest being the machine's.
fn agrees(kind: scenario::ChunkKind, ours: &[u8], theirs: &[u8]) -> bool {
    match kind {
        scenario::ChunkKind::Environment => ours[..52] == theirs[..52] && ours.len() == 56,
        scenario::ChunkKind::Other(8) => {
            let format = original_saves::ORIGINAL_FORMAT;
            let (a, b) = (
                scenario::physics_fields::read(ours, format).unwrap(),
                scenario::physics_fields::read(theirs, format).unwrap(),
            );
            let started = b.ee.game_milliseconds > 0.0;
            let clock = a.ee.game_milliseconds.to_bits() == b.ee.game_milliseconds.to_bits();
            let beat = a.ee.float_9c.to_bits() == b.ee.float_9c.to_bits();
            let flags = (a.ee.bytes_e3, a.ee.byte_e6) == (b.ee.bytes_e3, b.ee.byte_e6);
            (!started || a.rts.random_state == b.rts.random_state) && clock && beat && flags
        }
        _ => ours == theirs,
    }
}

/// Every small chunk the port writes from the world as loaded from each of the user's saves
/// (left as saved, `Sim::keep_as_saved`) is compared with the file's own: each difference is
/// printed with its fields and its first offset, and counted by kind. The world, generic,
/// environment and multiplayer chunks must agree in every field the world holds ([`agrees`]).
/// The checksum chunk's word sums each player's unit count and population, which the port's
/// players do not hold as the file does (`game`'s `every_saved_game_keeps_the_checksum_of_its_
/// players`), and the calamities chunk's handles, rectangles and the units the original's load
/// drops (`game::calamity_save`) are counted, not required.
#[test]
fn the_small_chunks_write_from_the_world() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = saves(&root);
    if found.is_empty() || !root.join("game/data/db").exists() {
        eprintln!("no game/saves or game data; skipping");
        return;
    }
    let mut differing = std::collections::BTreeMap::<String, Vec<usize>>::new();
    let mut wrong = Vec::new();
    let mut compared = 0u32;
    for (index, path) in found.iter().enumerate() {
        for (kind, ours, theirs) in chunks_of(&root, path) {
            compared += 1;
            let Some(at) = first_difference(&ours, &theirs) else { continue };
            let fields = fields_differing(&reading(kind, &ours), &reading(kind, &theirs));
            eprintln!("save {index} {kind:?}: from byte {at}: {fields}");
            differing.entry(format!("{kind:?}")).or_default().push(index);
            let counted = matches!(kind, scenario::ChunkKind::Checksum)
                || matches!(kind, scenario::ChunkKind::Calamities);
            if !counted && !agrees(kind, &ours, &theirs) {
                wrong.push((index, kind));
            }
        }
    }
    for (kind, indexes) in &differing {
        eprintln!("{kind}: {} of {} saves differ: {indexes:?}", indexes.len(), found.len());
    }
    assert!(compared >= 6, "chunks compared");
    assert!(wrong.is_empty(), "chunks not written as the original: {wrong:?}");
}
