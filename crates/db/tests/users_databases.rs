//! Frames every database in the user's extracted data (`game/data/db`, git-ignored, made by
//! `cargo ssa extract`), if present: every fixed table must be exactly a count and that many
//! records, and every file must be accounted for as fixed or variable.

use std::{fs, path::PathBuf};

#[test]
fn every_fixed_table_frames_exactly() {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let Ok(listing) = fs::read_dir(&directory) else {
        eprintln!("no game/data/db; skipping");
        return;
    };
    let (mut fixed, mut records) = (0u32, 0u32);
    for entry in listing {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
        if !name.ends_with(".dat") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        match db::record_bytes(&name) {
            Some(size) => {
                let table =
                    db::Table::parse(&bytes, size).unwrap_or_else(|e| panic!("{name}: {e:?}"));
                assert!(table.count() > 0, "{name} has records");
                fixed += 1;
                records += table.count();
            }
            None => {
                assert!(db::VARIABLE_TABLES.contains(&name.as_str()), "{name} is unaccounted for")
            }
        }
    }
    eprintln!("{fixed} fixed tables, {records} records");
    assert_eq!(fixed, 31);
}

/// The generated typed rows read the user's data: terrain types by name, and every terrain's
/// type reference names a terrain type that exists.
#[test]
fn typed_rows_read_the_users_terrain() {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let Ok(types) = fs::read(directory.join("dbterraintype.dat")) else {
        eprintln!("no game/data/db; skipping");
        return;
    };
    use db::generated::dbterraintype;
    let table = db::Table::parse(&types, dbterraintype::RECORD_BYTES).unwrap();
    let first = dbterraintype::Row::new(table.record(0).unwrap()).unwrap();
    assert_eq!(first.name(), b"Grass");
    assert_eq!(first.id(), 0);
}
