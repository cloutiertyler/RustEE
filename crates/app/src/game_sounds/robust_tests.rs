//! The sound tables from databases that are missing, cut short or noise: the user's
//! `dbsounds`, `dbobjects`, `dbeffects`, `dbambientsounds`, `dbmusic` and `dbcalamity` come
//! from an install the port does not control, so a bad file must leave a table empty or short,
//! never panic. Tests that need the install skip, with a note, when `game/` is absent.

use super::*;
use crate::data_fixtures::{bare, cuts, database, mirror, noise};

const TABLES: [&str; 6] = [
    "dbsounds.dat",
    "dbobjects.dat",
    "dbeffects.dat",
    "dbambientsounds.dat",
    "dbmusic.dat",
    "dbcalamity.dat",
];

/// A record cues its sound at the volume and pan it is given, with its own instance limit
/// and category, one-shot at the normal priority, whatever the record's other fields say.
#[test]
fn a_cue_carries_its_records_limits() {
    let entry =
        Entry { name: "bow".to_owned(), share: 0.5, instances: 3, category: 2, looping: true };
    let cue = entry.cue(0x207, (80, -40));
    assert_eq!((cue.sound, cue.instances_max, cue.volume, cue.pan), (0x207, 3, 80, -40));
    assert_eq!(cue.category, 2);
    assert!(!cue.looping, "a cue is one-shot; the ambient beds loop themselves");
    assert_eq!(cue.priority, sound::PRIORITY_NORMAL);
    let none = Entry { instances: 0, category: 0, looping: false, ..entry };
    assert_eq!(none.cue(0, (0, 0)).instances_max, 0, "zero instances refuses the sound");
}

/// With no install, every table is empty and every lookup answers none.
#[test]
fn no_install_leaves_the_tables_empty() {
    let missing = std::env::temp_dir().join("ee-tests5-no-such-root");
    assert!(load_sounds(&missing).is_empty());
    let library = Library::load(&missing, [1u16, 2, 3].into_iter());
    assert!(library.sounds.is_empty() && library.ambient.is_empty() && library.songs.is_empty());
    assert!(library.names().is_empty());
    assert!(library.entry(0).is_none() && library.entry(u16::MAX).is_none());
    assert!(library.kind(2).is_none());
    assert!(Library::default().names().is_empty());
}

/// Empty files, zeros, ones and seeded noise of several lengths in every table at once.
#[test]
fn noise_in_every_table_does_not_panic() {
    for seed in 0..24u64 {
        let length = [0usize, 1, 7, 64, 500, 5000][usize::try_from(seed % 6).unwrap()];
        let content: Vec<Vec<u8>> = TABLES
            .iter()
            .enumerate()
            .map(|(i, _)| match seed % 4 {
                0 => noise(seed * 31 + i as u64, length),
                1 => vec![0; length],
                2 => vec![0xff; length],
                _ => noise(seed, length.max(1)).into_iter().map(|b| b & 0x0f).collect(),
            })
            .collect();
        let files: Vec<(&str, &[u8])> =
            TABLES.iter().zip(&content).map(|(n, b)| (*n, b.as_slice())).collect();
        let root = bare("sounds-noise", &files);
        let library = Library::load(root.path(), (0..300u16).chain([u16::MAX]));
        let _ = library.names();
        for position in [0u16, 1, 0x207, 0x3c2, u16::MAX] {
            let _ = library.entry(position);
        }
    }
}

/// Each of the user's tables cut short in turn, the rest as they are.
#[test]
fn the_users_tables_cut_short_do_not_panic() {
    for table in TABLES {
        let Some(bytes) = database(table) else {
            eprintln!("no game data; skipping");
            return;
        };
        for cut in cuts(bytes.len()) {
            let Some(root) = mirror("sounds-cut", &[(table, &bytes[..cut])]) else { return };
            let library = Library::load(root.path(), (0..120u16).chain([42, 500]));
            let _ = library.names();
        }
    }
}

/// With the install, the interface sounds the game plays on a choice and a pick are named
/// records, and every record the class sounds name is inside the table.
#[test]
fn the_users_interface_sounds_are_records() {
    let Some(root) = mirror("sounds-whole", &[]) else { return };
    let library = Library::load(root.path(), 0..400u16);
    if library.sounds.is_empty() {
        eprintln!("no sounds table; skipping");
        return;
    }
    for position in [CHOSEN, PICKED, NO_AIRPLANE] {
        let entry = library.entry(position).unwrap_or_else(|| panic!("record {position:#x}"));
        assert!(entry.share > 0.0, "{position:#x} is audible");
    }
    for name in library.names() {
        assert!(!name.is_empty() && !name.contains(['/', '\\']), "{name:?}");
    }
}
