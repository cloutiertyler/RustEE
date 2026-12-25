//! The user's own saved games (`game/saves/**/*.ees`, git-ignored), when present, resumed as
//! `--saved-game` resumes them (`sim::Sim::for_scenario`, then `Sim::resume_saved_game` and
//! `Sim::world`) with the person in slot 1 and computer players in the others, and played for a
//! few seconds. A game saved in play must not end there: no player takes a result the file did
//! not give it. A file saved after its game was decided (a player already holds victory, which
//! ends the game at the next judgement, `FUN_00531913`) is at its end and may. Saves are named
//! here by index only: their names are the user's.

use std::path::{Path, PathBuf};

/// How long each save is played: four seconds of 50 ms ticks.
const TICKS: u32 = 80;

/// How many tests the saves are shared among.
const PARTS: usize = 4;

/// Every `.ees` file under `folder`, three levels deep, sorted by path.
fn saves(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for entry in folders.iter().flat_map(std::fs::read_dir).flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                next.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")) {
                found.push(path);
            }
        }
        folders = next;
    }
    found.sort();
    assert!(found.iter().all(|p| p.starts_with(folder)), "under the folder");
    found
}

/// Each player's result, a byte per slot: 0 none, 1 victory, 2 defeat.
fn results(world: &game::world::World<'_>) -> Vec<u8> {
    (0..world.player_count()).map(|p| world.result_of(p)).collect()
}

/// Loads every save as the app does and plays [`TICKS`] ticks: no player takes a result the
/// file did not give it unless the file already held a victory. The neutral slots past the
/// players in use (a scenario file's 17 against the game's few) take none either.
fn the_users_saved_games_do_not_end_on_load(part: usize) {
    assert!(part < PARTS, "part {part} of {PARTS}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = saves(&root.join("game/saves"));
    if found.is_empty() || !root.join("game/data/db").exists() {
        eprintln!("no game/saves or game data; skipping");
        return;
    }
    let (mut ended, mut decided) = (Vec::new(), 0u32);
    for (index, path) in found.iter().enumerate().skip(part).step_by(PARTS) {
        let (before, after) = play(&root, path);
        let at_its_end = before.contains(&1);
        eprintln!("save {index}: results {before:?} -> {after:?}");
        decided += u32::from(at_its_end);
        if !at_its_end && after != before {
            ended.push(index);
        }
    }
    eprintln!("part {part}: {} saves, {decided} saved after their game was decided", found.len());
    assert!(ended.is_empty(), "saves {ended:?} ended on load");
}

/// One test per part, so a test runner that runs tests side by side (`cargo nextest run`) can
/// play the saves together: part `k` takes every [`PARTS`]th save from the `k`th.
macro_rules! in_parts {
    ($($name:ident $part:literal)*) => {
        $( #[test] fn $name() { the_users_saved_games_do_not_end_on_load($part); } )*
    };
}

in_parts! {
    the_users_saved_games_do_not_end_on_load_0 0
    the_users_saved_games_do_not_end_on_load_1 1
    the_users_saved_games_do_not_end_on_load_2 2
    the_users_saved_games_do_not_end_on_load_3 3
}

/// No living unit of a world just loaded stands above its class's hit points: the saved ratios
/// are taken of the maxima the techs, the civilizations and the variant leave
/// (`World::convert_loaded_ratios`), not of the plain ones and then raised with them.
fn healthy(world: &game::world::World<'_>) {
    let living = || world.units().iter().filter(|u| u.alive);
    let over = |u: &&game::units::Unit| u.hit_points > world.kind(u.owner, u.class).hit_points;
    let found: Vec<String> = living()
        .filter(over)
        .map(|u| {
            let most = world.kind(u.owner, u.class).hit_points;
            format!("player {} class {}: {} of {most}", u.owner, u.class, u.hit_points)
        })
        .collect();
    assert!(living().count() > 0, "a game in play");
    assert!(found.is_empty(), "{} above their maximum: {found:?}", found.len());
}

/// Plays one save from where it was saved; each player's result as loaded and after.
fn play(root: &Path, path: &Path) -> (Vec<u8>, Vec<u8>) {
    let text = path.to_str().unwrap();
    let (simulation, data, _) = crate::sim::Sim::for_scenario(root, Some(text)).unwrap();
    let (mut simulation, data) = (simulation.unwrap(), data.unwrap());
    simulation.resume_saved_game(&std::fs::read(path).unwrap()).unwrap();
    let setup = (simulation.difficulty(), simulation.map_characteristics());
    let mut world = simulation.world().unwrap();
    let (start, before) = (world.tick(), results(&world));
    healthy(&world);
    // The in-game form takes its art from this without a check (`FUN_0064df36`).
    let graphic = world.player(1).map(|p| p.interface_graphic);
    assert!(graphic.is_none_or(|g| g >= 0), "the person has an interface graphic");
    let mut computers = crate::sim::computers_for((&world, &data), 1 << 1, setup.0);
    computers.set_map_characteristics(setup.1);
    let mut tape = crate::tape::Tape::Off;
    for _ in 0..TICKS {
        let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
        let mut players =
            lockstep::Scenario { computers: Some(&mut computers), triggers: None, events: None };
        crate::sim::advance(&mut world, &mut players, due, &mut tape).unwrap();
        if world.over() {
            break;
        }
    }
    assert!(world.tick() > start, "the game was played");
    (before, results(&world))
}
