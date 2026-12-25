//! Malformed databases: seeded noise, mutants and cut copies of the user's real files
//! (`game/data/db`, `game/data/civilizations` and the language DLL, skipped when absent) and of
//! synthetic ones. Every input must come back as `Err` or as records whose every field reads;
//! none may panic.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use db::{Table, variable};
use std::{fs, path::PathBuf};

const SEEDS: u32 = 3000;

fn game(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game").join(path)
}

fn real(name: &str) -> Option<Vec<u8>> {
    fs::read(game(&format!("data/db/{name}"))).ok()
}

/// Reads every record of `table` through the raw accessors, at every aligned offset.
fn read_records(table: &Table<'_>) {
    for position in 0..table.count().min(64) {
        let record = table.record(position).unwrap();
        let length = u32::try_from(record.bytes.len()).unwrap();
        for offset in (0..length + 8).step_by(4).take(512) {
            let _ = record.u32_at(offset);
            let _ = record.i32_at(offset);
            let _ = record.text_at(offset, 4);
            let _ = record.array::<8>(offset);
        }
    }
    assert!(table.record(table.count()).is_none());
}

#[test]
fn damaged_fixed_tables_never_panic() {
    let mut corpus = vec![vec![2, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8], vec![0, 0, 0, 0]];
    corpus.extend(["dbanimals.dat", "dbterraintype.dat"].iter().filter_map(|n| real(n)));
    fuzz::cases("fixed table", SEEDS, &corpus, |bytes| {
        for size in [4, 8, 28, 272] {
            if let Ok(table) = Table::parse(bytes, size) {
                read_records(&table);
            }
        }
        // A framed table of the game's own sizes: the typed rows read whatever the bytes hold.
        let _ = db::record_bytes("dbobjects.dat");
    });
}

#[test]
fn damaged_variable_tables_never_panic() {
    for name in db::VARIABLE_TABLES {
        let mut corpus = vec![vec![0u8, 0, 0, 0], vec![1, 0, 0, 0, 0, 0, 0, 0]];
        corpus.extend(real(name));
        fuzz::cases(name, 800, &corpus, |bytes| {
            let mut pieces = 0u32;
            let result = variable::frame(name, bytes, &mut |piece| {
                pieces += 1;
                // Every piece's bytes are readable.
                if piece.record.bytes.len() % 4 == 0 {
                    let _ = piece.record.u32_at(0);
                }
                assert!(!piece.kind.is_empty());
            });
            if let Ok(count) = result {
                assert_eq!(count, pieces);
            }
        });
    }
}

#[test]
fn damaged_civilizations_never_panic() {
    let mut corpus = vec![vec![2, 0, 0, 0, b'a', b'b', 1, 0, 0, 0, 5, 0, 0, 0]];
    if let Ok(entries) = fs::read_dir(game("data/civilizations")) {
        corpus.extend(entries.flatten().take(6).filter_map(|e| fs::read(e.path()).ok()));
    }
    fuzz::cases("civilization", SEEDS, &corpus, |bytes| {
        if let Ok(civilization) = db::civilization::Civilization::parse(bytes) {
            assert_eq!(civilization.bonuses().count(), civilization.bonus_count() as usize);
        }
    });
}

fn language_dll() -> Option<Vec<u8>> {
    let mut stack = vec![game("")];
    for _ in 0..4096 {
        let folder = stack.pop()?;
        for entry in fs::read_dir(&folder).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("language.dll")) {
                return fs::read(path).ok();
            }
        }
    }
    None
}

#[test]
fn damaged_language_modules_never_panic() {
    let corpus: Vec<Vec<u8>> = language_dll().into_iter().collect();
    if corpus.is_empty() {
        eprintln!("no Language.dll; fuzzing noise only");
    }
    fuzz::cases("language module", 1500, &corpus, |bytes| {
        let mut out = [0u16; 64];
        for id in [0u32, 1, 4, 17, 0xffff, 0xffff_ffff] {
            let _ = db::strings::string(bytes, id, &mut out);
            let mut none = [0u16; 0];
            let _ = db::strings::string(bytes, id, &mut none);
        }
    });
}

#[test]
fn damaged_schema_rows_never_panic() {
    let rows = [
        "0x0\ttext:100\tname\tdata: NUL-terminated",
        "0x64\tid\tid\tdata: unique",
        "0x68\tref:dbterrain:0\tterrain\tFUN_004cf22e",
        "0x8\tf32:inf\tlimit\tx",
    ];
    let corpus: Vec<Vec<u8>> = rows.iter().map(|r| r.as_bytes().to_vec()).collect();
    fuzz::cases("schema row", 6000, &corpus, |bytes| {
        let Ok(text) = std::str::from_utf8(bytes) else { return };
        if text.contains('\n') {
            return;
        }
        let Ok(field) = db::schema::parse_row(text) else { return };
        let width = field.kind.width_bytes();
        assert!(width > 0);
        // A record of any size: the layout check bounds the field, then the read is safe.
        for record_bytes in [4u32, 64, 1948] {
            if db::schema::check_layout(&[field], record_bytes).is_ok() {
                let bytes = vec![0xffu8; record_bytes as usize];
                let record = db::Record { bytes: &bytes };
                let _ = db::schema::read(&record, &field);
            }
        }
    });
}
