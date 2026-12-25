//! Reads every civilization file in the user's install (`game/data/civilizations`,
//! git-ignored), if present: each must parse exactly, its name must be its file's, and every
//! bonus must be a civilization power (`category << 6 | slot`, `FUN_006699f0`) naming a
//! category (a position among the used `dbcivilization` records) and one of its 37 slots with a value.

use db::civilization::Civilization;
use db::generated::dbcivilization::{RECORD_BYTES, Row};
use std::{fs, path::PathBuf};

#[test]
fn every_civilization_picks_real_powers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data");
    let (Ok(table), Ok(folder)) =
        (fs::read(root.join("db/dbcivilization.dat")), fs::read_dir(root.join("civilizations")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let table = db::Table::parse(&table, RECORD_BYTES).unwrap();
    // The manager keeps only records with a positive index (`FUN_00669292`); a category is a
    // position in that list.
    let used: Vec<u32> = (0..table.count())
        .filter(|p| Row::new(table.record(*p).unwrap()).unwrap().index() > 0)
        .collect();
    let mut files: Vec<PathBuf> = folder
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "civ"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 21, "the install has 21 civilizations");
    let mut bonuses = 0;
    for path in &files {
        let bytes = fs::read(path).unwrap();
        let civilization = Civilization::parse(&bytes).unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(String::from_utf8_lossy(civilization.name).to_lowercase(), stem);
        for power in civilization.bonuses() {
            let (category, slot) = (usize::try_from(power >> 6).unwrap(), power & 63);
            let position = *used.get(category).unwrap_or_else(|| panic!("{stem}: {power}"));
            let record = table.record(position).unwrap();
            assert!((1..=37).contains(&slot), "{stem}: power {power} has no slot");
            let offset = 0x78 + (u32::try_from(slot).unwrap() - 1) * 8;
            let value = f32::from_bits(record.u32_at(offset).unwrap());
            assert!(value != 0.0, "{stem}: power {power} has no value");
            bonuses += 1;
        }
    }
    eprintln!("{} civilizations, {bonuses} bonuses, all real powers", files.len());
}
