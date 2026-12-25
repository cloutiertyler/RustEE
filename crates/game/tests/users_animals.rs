//! Which classes are animals of `dbanimals`, against the user's data (`game/data/db`,
//! git-ignored), if present. The original asks the class's animal record (class `+0x5d0`, the
//! index `EEAnimal::Find` 004cfad2 gives for the class's object, 1000 for none);
//! `game::classes::mark_animals` marks exactly the objects the records name. Two classes of the
//! forest animals' family or of the sea animals' unit class (27), objects 374 and 375, are named
//! by no record, so a test by family and unit class, as the port first read it, is not the
//! original's: their workers are held to the game rule's six.

use std::collections::BTreeSet;
use std::{fs, path::PathBuf};

/// The forest animals' family (`game::behavior::places`) and the sea animals' unit class.
const ANIMAL_FAMILY: i32 = 17;
const SEA_ANIMAL_CLASS: i32 = 27;

#[test]
fn the_animals_are_the_objects_dbanimals_names() {
    let db = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let (Ok(objects), Ok(animals)) =
        (fs::read(db.join("dbobjects.dat")), fs::read(db.join("dbanimals.dat")))
    else {
        return;
    };
    let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
    game::classes::load(&objects, &mut classes).unwrap();
    let records = game::classes::mark_animals(&animals, &mut classes).unwrap();
    let table = db::Table::parse(&animals, db::generated::dbanimals::RECORD_BYTES).unwrap();
    let mut named = BTreeSet::new();
    for position in 0..table.count() {
        let row = db::generated::dbanimals::Row::new(table.record(position).unwrap()).unwrap();
        named.insert(usize::try_from(row.unit_type()).unwrap());
    }
    let marked: BTreeSet<usize> = (0..classes.len()).filter(|&at| classes[at].animal).collect();
    assert_eq!(records, table.count());
    assert_eq!(marked, named, "exactly the named objects");
    let by_family: BTreeSet<usize> = (0..classes.len())
        .filter(|&at| {
            let class = &classes[at];
            class.present && (class.family == ANIMAL_FAMILY || class.unit_class == SEA_ANIMAL_CLASS)
        })
        .collect();
    let extra: Vec<usize> = by_family.difference(&marked).copied().collect();
    assert_eq!(extra, [374, 375], "the classes a family test would take for animals");
    assert!(marked.is_subset(&by_family), "every animal is of the family or the sea class");
}
