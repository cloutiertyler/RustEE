//! The game plays on its main thread: AppKit wants it, so the game cannot move to a thread with a
//! larger stack. The program asks the linker for 32 MB there (`build.rs`), on macOS and Windows
//! alike. A world held by value in `play` once took 5 MB of that frame, and with the world's
//! construction beneath it the main thread, 8 MB then, overflowed on Waterloo.
//!
//! These tests run the game's own executable (the dev build, whose frames are larger than the
//! release build's) on Waterloo for a few benchmark frames, headless, and requires it to exit
//! cleanly, and the scenario editor on a copy of it the same way. That the parts with the largest
//! frames still fit in 8 MB, `editor::tests` checks on threads of that size: making a world,
//! saving and loading it, and a whole army's order. Skipped without the user's game data.

use std::path::Path;
use std::process::Command;

const WATERLOO: &str = "game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn";

/// `cargo endurance`'s own game: eight seats on a huge map (`xtask`'s `GAME_DEFAULT`).
const EIGHT_SEATS: &str = "map=0;size=4;start=5;end=13;resources=2;victory=1;wonders=3;\
    population=1200;variant=0;difficulty=1;speed=1;seed=2024;\
    lobby=0.000000.5,5,5,5,5,5,5,5.11111111;\
    slots=H.0.0.0/C.1.1.0/C.2.2.0/C.3.3.0/C.4.4.0/C.5.5.0/C.6.6.0/C.7.7.0";

#[test]
fn waterloo_plays_on_the_main_threads_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join(WATERLOO).is_file() || !root.join("game/data/db").is_dir() {
        eprintln!("no game data; skipping");
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_empire-earth"))
        .current_dir(&root)
        .args(["--scenario", WATERLOO, "--bench", "5", "--renderer", "software"])
        .output()
        .expect("the game runs");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!errors.contains("overflowed its stack"), "{errors}");
    assert!(output.status.success(), "{:?}: {errors}", output.status);
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("a frame"), "a benchmark report: {report}");
}

/// A random map with every seat taken, as a LAN game has it: built by `agreed_game::world`, not
/// by the scenario's own start, so its frames are others.
#[test]
fn a_full_random_map_plays_on_the_main_threads_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join("game/data/db").is_dir() {
        eprintln!("no game data; skipping");
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_empire-earth"))
        .current_dir(&root)
        .args(["--random-map", EIGHT_SEATS, "--bench", "5", "--renderer", "software"])
        .output()
        .expect("the game runs");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!errors.contains("overflowed its stack"), "{errors}");
    assert!(output.status.success(), "{:?}: {errors}", output.status);
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("a frame"), "a benchmark report: {report}");
}

#[test]
fn the_editor_opens_waterloo_on_the_main_threads_stack() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join(WATERLOO).is_file() || !root.join("game/data/db").is_dir() {
        eprintln!("no game data; skipping");
        return;
    }
    // A copy, so the user's scenario is never the one the editor holds open.
    let copy = std::env::temp_dir().join(format!("main-stack-{}.scn", std::process::id()));
    std::fs::copy(root.join(WATERLOO), &copy).expect("a copy of Waterloo");
    let output = Command::new(env!("CARGO_BIN_EXE_empire-earth"))
        .current_dir(&root)
        .arg("--edit")
        .arg(&copy)
        .args(["--bench", "3"])
        .output()
        .expect("the editor runs");
    let _ = std::fs::remove_file(&copy);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(!errors.contains("overflowed its stack"), "{errors}");
    assert!(output.status.success(), "{:?}: {errors}", output.status);
}
