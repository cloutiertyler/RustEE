//! The user's `dbaiunittargeting` (`game/data/db`, git-ignored), if present, reads as the three
//! rows the computer players start with (`game::computer::targeting::SHIPPED`), so a game that
//! never loads the table scores targets as one that does.

use game::computer::targeting::{SHIPPED, load};
use std::{fs, path::PathBuf};

#[test]
fn the_users_targeting_rows_are_the_shipped_ones() {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let Ok(table) = fs::read(db.join("dbaiunittargeting.dat")) else {
        eprintln!("no game/data; skipping");
        return;
    };
    let rows = load(&table).expect("three records");
    assert_eq!(rows, SHIPPED, "melee, short range and long range as 1.13 ships them");
    assert!(load(&table[..table.len() - 1]).is_err(), "a cut table is refused");
}
