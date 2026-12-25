//! The calamities in play of every saved game the user played in the original
//! (`game/saves/original`, named by index only), restored as the port's (`game::calamity_restore`)
//! with the user's `dbcalamity` and `dbgfxeffects`: every record maps, with its contagion's units,
//! and its whole-millisecond clocks within half a millisecond of the saved `f32` ones.

use std::{fs, path::PathBuf};

use game::calamity::{CALAMITY_CLASSES_MAX, Class, load_classes};
use game::calamity_restore::{contagion_of, from_original};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game")
}

#[test]
fn every_saved_calamity_restores() {
    let db = root().join("data/db");
    let (Ok(calamities), Ok(graphics)) =
        (fs::read(db.join("dbcalamity.dat")), fs::read(db.join("dbgfxeffects.dat")))
    else {
        eprintln!("no game/data; skipping");
        return;
    };
    let mut classes = vec![Class::default(); CALAMITY_CLASSES_MAX];
    load_classes((&calamities, &graphics), 2.86, &mut classes).unwrap();
    let mut paths: Vec<PathBuf> = fs::read_dir(root().join("saves/original"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    let (mut restored, mut infected) = (0u32, 0u32);
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let Ok(parsed) = scenario::Scenario::parse(&bytes) else { continue };
        let chunks = parsed.chunks().flatten();
        for chunk in chunks.filter(|c| c.kind == scenario::ChunkKind::Calamities) {
            let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
            let length = chunk.read_into(&mut body).unwrap();
            body.truncate(length as usize);
            let read = scenario::calamity_fields::read(&body).unwrap();
            for (at, saved) in (0u32..).zip(read.calamities()) {
                let position = u8::try_from(saved.class_index).unwrap();
                let class = classes[usize::from(position)];
                let contagion = contagion_of(&read, at, &saved);
                let made = from_original(&saved, contagion.as_ref(), (position, &class));
                let (calamity, truncated) = made.unwrap_or_else(|| panic!("save {index}: {at}"));
                assert_eq!(truncated, 0, "save {index}: every infected unit held");
                let elapsed = f64::from(calamity.elapsed) - f64::from(saved.float_68);
                assert!(elapsed.abs() <= 0.5, "save {index}: the elapsed time");
                assert_eq!(calamity.caster, saved.id_84, "save {index}: its caster");
                let units = contagion.map_or(0, |c| c.units().count());
                assert_eq!(calamity.afflicted().len(), units, "save {index}: its contagion's");
                restored += 1;
                infected += u32::try_from(units).unwrap();
            }
        }
    }
    eprintln!("{} saves: {restored} calamities, {infected} infected units", paths.len());
}
