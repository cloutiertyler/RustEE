//! Reads every civilization file in the user's install (`game/data/civilizations`, git-ignored),
//! if present: all 21 parse, each with at least one power whose slot is one of the 37.

#[test]
fn every_civilization_file_reads() {
    let folder =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../game/data/civilizations");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        eprintln!("no game data; skipping");
        return;
    };
    let mut read = 0;
    for path in
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "civ"))
    {
        let bytes = std::fs::read(&path).unwrap();
        let civ = game::civilization::Civilization::parse(&bytes)
            .unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
        assert!(civ.powers().count() > 0, "a civilization buys powers");
        assert!(
            civ.powers().all(|p| (1..=game::civilization::SLOTS).contains(&p.slot)),
            "slots 1 to 37"
        );
        read += 1;
    }
    assert_eq!(read, 21, "the install's civilizations");
}
