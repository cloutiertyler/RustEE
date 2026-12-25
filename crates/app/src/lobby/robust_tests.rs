//! The setup screen's loader on an install that is missing, partly there or has a cut table:
//! `Lobby::load` gives none or a lobby, never a panic. Tests that need the install skip, with
//! a note, when `game/` is absent.

use super::*;
use crate::data_fixtures::{bare, cuts, database, mirror, noise};

/// The databases the loader reads, directly or through the skirmish tables.
const TABLES: [&str; 11] = [
    "dbuicontrols.dat",
    "dbuifonts.dat",
    "dbstartingresources.dat",
    "dbgamevariant.dat",
    "dbpremadecivs.dat",
    "dbcolortable.dat",
    "dbterrain.dat",
    "dbobjects.dat",
    "dbunitset.dat",
    "dbcliffterrain.dat",
    "dbworld.dat",
];

/// No install, an empty one, and one of noise: no lobby.
#[test]
fn an_install_without_its_tables_has_no_lobby() {
    let missing = std::env::temp_dir().join("ee-tests5-no-such-root");
    assert!(Lobby::load(&missing, 1).is_none());
    let empty = bare("lobby-empty", &[]);
    assert!(Lobby::load(empty.path(), 1).is_none());
    for seed in 0..6u64 {
        let content: Vec<Vec<u8>> = TABLES
            .iter()
            .map(|_| noise(seed, [0, 9, 200, 4000][usize::try_from(seed % 4).unwrap()]))
            .collect();
        let files: Vec<(&str, &[u8])> =
            TABLES.iter().zip(&content).map(|(n, b)| (*n, b.as_slice())).collect();
        let root = bare("lobby-noise", &files);
        assert!(Lobby::load(root.path(), 1).is_none(), "noise is not a lobby (seed {seed})");
    }
}

/// Each of the user's tables cut short in turn: a lobby that can still start, or none.
#[test]
fn the_users_tables_cut_short_do_not_panic() {
    for table in TABLES {
        let Some(bytes) = database(table) else {
            eprintln!("no game data; skipping");
            return;
        };
        for cut in cuts(bytes.len()) {
            let Some(root) = mirror("lobby-cut", &[(table, &bytes[..cut])]) else { return };
            if let Some(lobby) = Lobby::load(root.path(), 3) {
                assert!(lobby.setup.check().is_ok(), "{table} cut at {cut}");
            }
        }
    }
}

/// The same seed makes the same lobby: the setup's first settings agree, and a different seed
/// is still a lobby that can start.
#[test]
fn a_seed_makes_one_lobby() {
    let Some(root) = mirror("lobby-seed", &[]) else { return };
    let (Some(first), Some(again), Some(other)) =
        (Lobby::load(root.path(), 5), Lobby::load(root.path(), 5), Lobby::load(root.path(), 6))
    else {
        eprintln!("no setup tables; skipping");
        return;
    };
    assert_eq!(first.setup.settings, again.setup.settings);
    assert!(other.setup.check().is_ok());
}
