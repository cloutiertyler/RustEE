//! Loads every unit AI script in the user's install (`game/data/unit ai scripts`, git-ignored),
//! if present, as the game does: each with its includes, found by name without regard to case
//! (the game runs on a case-insensitive file system). Every name in them must be one the game
//! registers, so no condition or action resolves to 0. A `remove()` with nothing to remove leaves a
//! transition without targets, which never fires; the loader keeps those too.

use std::fs;
use std::path::PathBuf;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/unit ai scripts")
}

#[test]
fn every_script_loads_with_known_names() {
    let Ok(entries) = fs::read_dir(folder()) else {
        eprintln!("no game/data/unit ai scripts; skipping");
        return;
    };
    let mut files: Vec<(String, Vec<u8>)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "tai"))
        .map(|p| {
            let stem = p.file_stem().unwrap().to_string_lossy().to_lowercase();
            (stem, fs::read(&p).unwrap())
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 58, "the install has 58 scripts");
    let (mut actions_total, mut transitions_total) = (0usize, 0usize);
    for (name, bytes) in &files {
        let mut include = |wanted: &[u8]| {
            let wanted = String::from_utf8_lossy(wanted).to_lowercase();
            files.iter().find(|(n, _)| *n == wanted).map(|(_, b)| b.as_slice())
        };
        let (mut actions, mut transitions, mut conditions) = (
            vec![tai::Action::default(); 256],
            vec![tai::Transition::default(); 1024],
            vec![0u16; 4096],
        );
        let storage = tai::Storage {
            actions: &mut actions,
            transitions: &mut transitions,
            conditions: &mut conditions,
        };
        let table =
            tai::load(bytes, &mut include, storage).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        for action in table.actions() {
            assert_ne!(action.id, 0, "{name}: an unknown action name");
            for transition in table.transitions(action) {
                assert!(!table.conditions(transition).contains(&0), "{name}: unknown condition");
                for target in
                    [transition.on_true, transition.on_false].into_iter().filter(|t| *t != 0)
                {
                    assert!(tai::names::action_name(target).is_some(), "{name}: {target}");
                }
            }
        }
        actions_total += table.actions().len();
        transitions_total +=
            table.actions().iter().map(|a| table.transitions(a).len()).sum::<usize>();
    }
    eprintln!("{} scripts: {actions_total} actions, {transitions_total} transitions", files.len());
}
