//! The farm tables from databases that are missing, cut short or noise (`dbgfxeffects`,
//! `dbobjects`, `dbgraphics`): a bad file means fewer farms, never a panic. Tests that need
//! the install skip, with a note, when `game/` is absent.

use super::*;
use crate::data_fixtures::{bare, cuts, database, mirror, noise};

const TABLES: [&str; 3] = ["dbgfxeffects.dat", "dbobjects.dat", "dbgraphics.dat"];

/// A word is read little-endian, and zero past the end of the record.
#[test]
fn words_read_little_endian_or_zero_past_the_end() {
    let bytes = [1, 0, 0, 0, 0x78, 0x56, 0x34, 0x12, 9];
    assert_eq!(word(&bytes, 0), 1);
    assert_eq!(word(&bytes, 4), 0x1234_5678);
    assert_eq!(word(&bytes, 5), 0x0912_3456, "the last four bytes");
    assert_eq!(word(&bytes, 6), 0);
    assert_eq!(word(&[], 0), 0);
}

/// With no install there are no farms.
#[test]
fn no_install_has_no_farms() {
    let missing = std::env::temp_dir().join("ee-tests5-no-such-root");
    assert!(classes(&missing).is_empty());
    assert!(Farms::load(&missing, &crate::scene::Drops::default()).classes.is_empty());
}

/// Noise and short files in the three tables: no panic, and a farm only where the tables
/// agree on one.
#[test]
fn noise_in_every_table_does_not_panic() {
    for seed in 0..24u64 {
        let length = [0usize, 1, 7, 64, 500, 5000][usize::try_from(seed % 6).unwrap()];
        let content: Vec<Vec<u8>> = TABLES
            .iter()
            .enumerate()
            .map(|(i, _)| match seed % 3 {
                0 => noise(seed * 17 + i as u64, length),
                1 => vec![0; length],
                _ => vec![0xff; length],
            })
            .collect();
        let files: Vec<(&str, &[u8])> =
            TABLES.iter().zip(&content).map(|(n, b)| (*n, b.as_slice())).collect();
        let root = bare("farms-noise", &files);
        let found = classes(root.path());
        let farms = Farms::load(root.path(), &crate::scene::Drops::default());
        assert_eq!(found, farms.classes.keys().copied().collect(), "seed {seed}");
    }
}

/// Each of the user's tables cut short in turn: no panic, and the plate-hiding set always
/// names the same classes the loader draws as farms.
#[test]
fn the_users_tables_cut_short_do_not_panic() {
    for table in TABLES {
        let Some(bytes) = database(table) else {
            eprintln!("no game data; skipping");
            return;
        };
        for cut in cuts(bytes.len()) {
            let Some(root) = mirror("farms-cut", &[(table, &bytes[..cut])]) else { return };
            let found = classes(root.path());
            let farms = Farms::load(root.path(), &crate::scene::Drops::default());
            assert_eq!(found, farms.classes.keys().copied().collect(), "{table} cut at {cut}");
        }
    }
}

/// With the install, every farm's look is bounded as the drawing needs, and the classes the
/// scene hides are exactly the classes drawn.
#[test]
fn the_users_farms_have_bounded_looks() {
    let Some(root) = mirror("farms-whole", &[]) else { return };
    let farms = Farms::load(root.path(), &crate::scene::Drops::default());
    assert_eq!(classes(root.path()), farms.classes.keys().copied().collect());
    for (class, farm) in &farms.classes {
        assert!(farm.look.stalk_rows <= view::farm::STALK_ROWS_MAX, "class {class}");
        assert!((0.0..16.0).contains(&farm.look.stalk_height), "class {class}");
    }
}
