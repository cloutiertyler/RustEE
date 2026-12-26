//! A save an older build of the port made, read by this one: a campaign's scenario with computer
//! players, before its first tick and with buildings waiting to be placed. The saves are the
//! user's and are not in the repository: the ignored test here writes them, run on the older
//! build, into the folder `EE_OLDER_SAVES` names (`game/saves/older` without it), and the other
//! reads them. Skips without the files.

use game::computer::{Computers, Difficulty};
use game::world::World;
use std::fs;
use std::path::PathBuf;
use world_builder::arena::Arena;
use world_builder::scenario_game::{Choices, ScenarioFile};
use world_builder::tables::{NationFiles, Tables};

/// The generator's first word, the same for the writer and the reader.
const SEED: u32 = 1;
/// A world passes through several frames by value in a debug build.
const STACK_BYTES: usize = 256 << 20;
/// The version of the saves read, the first published build's.
const OLDER: u32 = 347;
/// Files whose computer players ask for the old walls, and keep numbers of their own.
const SCENARIOS: [&str; 2] = ["trojan war", "band of brothers"];
/// When each is saved: held as its file gave it, and in play.
const TICKS: [u32; 2] = [0, 400];
/// How long the game plays on after the load.
const AFTER_TICKS: u32 = 200;

/// The folder that holds `game/`.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Where the older saves are.
fn folder() -> PathBuf {
    std::env::var_os("EE_OLDER_SAVES").map_or(root().join("game/saves/older"), PathBuf::from)
}

/// The campaigns' file whose name holds `name`.
fn scenario_named(name: &str) -> Option<Vec<u8>> {
    let campaigns = fs::read_dir(root().join("game/campaigns")).into_iter().flatten().flatten();
    let folders = campaigns.filter_map(|c| fs::read_dir(c.path().join("scenarios")).ok());
    let mut paths: Vec<PathBuf> = folders.flatten().flatten().map(|e| e.path()).collect();
    paths.sort();
    let named = |path: &&PathBuf| {
        path.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains(name))
    };
    paths.iter().find(named).map(|path| fs::read(path).unwrap())
}

/// Hands `then` the world of the scenario `bytes` at its start, with its computer players.
fn started<T>(
    tables: &Tables,
    bytes: &[u8],
    then: impl FnOnce(&mut World<'_>, &mut Computers<'_>) -> T,
) -> T {
    let file = ScenarioFile::read(&root(), bytes).unwrap();
    let mut arena = Arena::new(file.side);
    let nations = NationFiles::of(tables);
    let choices = Choices::plain(SEED);
    let mut world =
        world_builder::scenario_game::world((tables, &mut arena), &file, choices).unwrap();
    let mask = world.computer_slots() & !0b1;
    let (attributes, roster) = (&tables.attributes, tables.roster);
    let mut computers = Computers::new(&world, mask, attributes, roster, Difficulty::Medium);
    computers.set_nations(nations.nations());
    then(&mut world, &mut computers)
}

fn saved(world: &World<'_>) -> Vec<u8> {
    let mut bytes = vec![0u8; 1 << 26];
    let length = game::save::save(world, &mut bytes).unwrap();
    bytes.truncate(length as usize);
    bytes
}

/// The buildings `world`'s computer players wait to place.
fn waiting(world: &World<'_>, computers: &Computers<'_>) -> u32 {
    let outlooks = (1..world.player_count()).filter_map(|p| computers.outlook(world, p));
    outlooks.map(|outlook| outlook.building_requests).sum()
}

/// What a build makes of a save it has loaded: the checksum, and the buildings that wait.
fn stood(world: &World<'_>, computers: &Computers<'_>) -> String {
    format!("{} {}", world.checksum(), waiting(world, computers))
}

/// `run` on a thread with the stack a world wants.
fn with_stack(run: fn()) {
    std::thread::Builder::new().stack_size(STACK_BYTES).spawn(run).unwrap().join().unwrap();
}

/// Writes the saves, each with what the build that writes it makes of it beside it: of the save
/// loaded, since a unit that waits for its path at the save asks again on loading, and that world
/// saved once more.
#[test]
#[ignore = "writes the saves the other test reads; run it on the older build"]
fn write_the_saves() {
    with_stack(|| {
        let tables = Tables::load(&root(), 1.0).unwrap();
        fs::create_dir_all(folder()).unwrap();
        for name in SCENARIOS {
            let bytes = scenario_named(name).expect("the campaigns' files");
            let mut saves = Vec::new();
            started(&tables, &bytes, |world, computers| {
                for tick in TICKS {
                    while world.tick() < tick {
                        world.step_with(&mut |w| computers.step(w));
                    }
                    eprintln!("{name}, tick {tick}: {} searches wait", world.paths().queue().len());
                    saves.push((tick, saved(world)));
                }
            });
            for (tick, save) in saves {
                let path = folder().join(format!("{}-{name}-{tick}", game::save::VERSION));
                let (sum, again) = started(&tables, &bytes, |world, computers| {
                    game::save::load(world, &save).unwrap();
                    (stood(world, computers), saved(world))
                });
                eprintln!("{name}, tick {tick}: {sum}");
                fs::write(path.with_extension("eesv"), save).unwrap();
                fs::write(path.with_extension("again"), again).unwrap();
                fs::write(path.with_extension("txt"), sum).unwrap();
            }
        }
    });
}

/// Each save loads into the world the older build loads from it: the checksum it wrote beside it, the same
/// buildings waiting, and the bytes that build saves of it but for the version. Saved again and
/// loaded, it plays on as the first does, where no search waited to be asked for again.
#[test]
fn an_older_build_s_save_is_read_as_it_wrote_it() {
    with_stack(|| {
        let mut read = 0u32;
        let mut tables = None;
        for (name, tick) in SCENARIOS.iter().flat_map(|name| TICKS.map(|tick| (name, tick))) {
            let path = folder().join(format!("{OLDER}-{name}-{tick}"));
            let Ok(older) = fs::read(path.with_extension("eesv")) else { continue };
            let Some(bytes) = scenario_named(name) else { continue };
            let expected = fs::read_to_string(path.with_extension("txt")).unwrap();
            let tables = tables.get_or_insert_with(|| Tables::load(&root(), 1.0).unwrap());
            assert_eq!(older[4..8], OLDER.to_le_bytes(), "the version it was written with");
            let play = |save: &[u8], again: &mut Vec<u8>| {
                started(tables, &bytes, |world, computers| {
                    game::save::load(world, save).unwrap();
                    assert_eq!(world.tick(), tick, "where it was saved");
                    let stood = stood(world, computers);
                    *again = saved(world);
                    let mut sums = Vec::new();
                    for _ in 0..AFTER_TICKS {
                        world.step_with(&mut |w| computers.step(w));
                        sums.push((world.checksum(), world.random_state()));
                    }
                    (stood, sums)
                })
            };
            let mut again = Vec::new();
            let (stood, sums) = play(&older, &mut again);
            assert_eq!(stood, expected, "{name}, tick {tick}: the older build's checksum");
            assert_eq!(again[4..8], game::save::VERSION.to_le_bytes(), "this build's");
            let theirs = fs::read(path.with_extension("again")).unwrap();
            assert_eq!(again.len(), theirs.len(), "{name}, tick {tick}: as long");
            let differs = (8..theirs.len()).find(|at| again[*at] != theirs[*at]);
            assert_eq!(differs, None, "{name}, tick {tick}: the first byte that differs");
            if theirs == older {
                let (_, resaved) = play(&again, &mut Vec::new());
                assert!(sums == resaved, "{name}, tick {tick}: they play on alike");
            }
            eprintln!("{name}, tick {tick}: {stood}, {} bytes", older.len());
            read += 1;
        }
        eprintln!("{read} saves of version {OLDER} read");
    });
}
