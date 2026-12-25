//! Malformed unit AI scripts: seeded noise, mutants and cut copies of the user's real `.tai`
//! files (`game/data/unit ai scripts`, skipped when absent) and of a synthetic one, with
//! includes that resolve to other damaged scripts, to the script itself (an include loop), or
//! to nothing, and with storage too small for the table. Every input must come back as `Err`
//! or as a table whose every action, transition and condition reads; none may panic.

#[path = "../../lockstep/src/fuzz.rs"]
mod fuzz;

use std::{fs, path::PathBuf};

const SEEDS: u32 = 6000;

const SYNTHETIC: &str = "#include(\"base.tai\")\nIdle\n{\n anyof( IsIdle, HasTarget ) true(Attack) false(Idle)\n allof( A, B )\n remove()\n}\nAttack {\n HasTarget true(Idle) }\n";

fn scripts() -> Vec<Vec<u8>> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/unit ai scripts");
    let mut files: Vec<Vec<u8>> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "tai"))
        .filter_map(|p| fs::read(p).ok())
        .collect();
    files.sort();
    files.push(SYNTHETIC.as_bytes().to_vec());
    files
}

fn read_table(root: &[u8], included: &[u8], sizes: [usize; 3], looping: bool) {
    let mut actions = vec![tai::Action::default(); sizes[0]];
    let mut transitions = vec![tai::Transition::default(); sizes[1]];
    let mut conditions = vec![0u16; sizes[2]];
    let storage = tai::Storage {
        actions: &mut actions,
        transitions: &mut transitions,
        conditions: &mut conditions,
    };
    let mut resolve = |name: &[u8]| {
        if looping {
            Some(root)
        } else if name.first().is_some_and(|b| b % 2 == 0) {
            Some(included)
        } else {
            None
        }
    };
    let Ok(table) = tai::load(root, &mut resolve, storage) else { return };
    for action in table.actions() {
        let _ = table.action(action.id);
        for transition in table.transitions(action) {
            let _ = table.conditions(transition);
        }
    }
}

#[test]
fn damaged_scripts_never_panic() {
    let corpus = scripts();
    fuzz::cases("script", SEEDS, &corpus, |bytes| {
        let other = fuzz::case(u32::try_from(bytes.len()).unwrap(), &corpus);
        read_table(bytes, &other, [64, 256, 1024], false);
        // Storage that runs out partway is an error, not a panic.
        read_table(bytes, &other, [2, 3, 4], false);
        read_table(bytes, &other, [1, 0, 0], false);
    });
}

#[test]
fn include_loops_and_deep_nests_end_in_an_error() {
    let looping = b"#include(\"a.tai\")\nIdle { }";
    let mut actions = vec![tai::Action::default(); 8];
    let mut transitions = vec![tai::Transition::default(); 8];
    let mut conditions = vec![0u16; 8];
    let storage = tai::Storage {
        actions: &mut actions,
        transitions: &mut transitions,
        conditions: &mut conditions,
    };
    let result = tai::load(looping, &mut |_| Some(&looping[..]), storage);
    assert_eq!(result.unwrap_err(), tai::Error::TooDeep);
    fuzz::cases("include loop", 500, &scripts(), |bytes| {
        read_table(bytes, bytes, [64, 256, 1024], true);
    });
}
