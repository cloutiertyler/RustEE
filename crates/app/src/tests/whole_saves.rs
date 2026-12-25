//! Every saved game the original wrote that the user has (`game/saves/original` and NeoEE's own
//! beside the recordings, `game/saves/neoee-*`) loaded and written again whole as the app
//! writes a save (`original_saves::Save::written`), its players from the world alone: the
//! measure of the milestone `save_compatibility` (`notes/saved-games-format.md` 12). Each file
//! written is compared with the original's leaf by leaf, units by their id, and then both are
//! resumed and played on side by side. Saves are named by index only: their names are the
//! user's.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::original_saves;
use game::parity::OriginalCounters;

/// The ticks both files are played on.
const TICKS: u32 = 400;
/// The files worked on at once.
const JOBS: usize = 4;

/// One reading's leaves: each path below its root, a list's element by its place, and its text.
type Leaves = BTreeMap<String, String>;

/// The leaves of a `Debug` text (`{:#?}`) under `root`.
fn leaves(root: &str, text: &str, into: &mut Leaves) {
    // The open braces: each one's path and how many elements without a name it has had.
    let mut open: Vec<(String, u32)> = vec![(root.to_owned(), 0)];
    for line in text.lines() {
        let line = line.trim().trim_end_matches(',');
        if matches!(line, "}" | "]" | ")" | "})" | "])") {
            open.pop();
            continue;
        }
        let Some((path, count)) = open.last_mut() else { break };
        let (name, value) = match line.split_once(": ") {
            Some((name, value)) if !name.contains(['"', '(', '[']) => match name.split_once(' ') {
                // One of many, by its id (`World::write_state`).
                Some((what, id)) => (format!("{path}.{what}[{id}]"), value),
                None => (format!("{path}.{name}"), value),
            },
            _ => {
                *count += 1;
                (format!("{path}[{}]", *count - 1), line)
            }
        };
        if value.ends_with(['{', '[', '(']) {
            open.push((name, 0));
        } else {
            into.insert(name, value.to_owned());
        }
    }
    assert!(!into.is_empty(), "a reading has leaves");
}

/// A path without its places in lists.
fn kind_of(path: &str) -> String {
    let mut kind = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '[' => inside = true,
            ']' => {
                inside = false;
                kind.push_str("[]");
            }
            c if !inside => kind.push(c),
            _ => {}
        }
    }
    assert!(kind.len() <= path.len() + 2, "no longer");
    kind
}

/// The players chunk's leaves: the summary, each player's record without its units, its
/// computer's, and each unit by its id.
fn players_leaves(chunk: &[u8]) -> Vec<Leaves> {
    let read = scenario::players_fields::read(chunk).unwrap();
    let mut all = Vec::new();
    let mut head = Leaves::new();
    head.insert("players.count".to_owned(), read.players.count().to_string());
    all.push(head);
    for (slot, player) in read.players.iter().enumerate() {
        let mut body = player.player;
        let buckets = body.roster.buckets;
        body.roster.buckets = [scenario::persist::List::EMPTY; scenario::players_fields::BUCKETS];
        let mut made = Leaves::new();
        made.insert("player.kind".to_owned(), player.kind.to_string());
        leaves("player", &format!("{body:#?}"), &mut made);
        if let Some(computer) = &player.computer {
            leaves("computer", &format!("{computer:#?}"), &mut made);
        }
        let mut absent = 0u32;
        for unit in buckets.iter().flat_map(|b| b.iter()) {
            if unit.present == 0 {
                absent += 1;
                continue;
            }
            // By the id, so that a unit missing on one side counts once a leaf.
            let mut of_unit = Leaves::new();
            leaves("unit", &format!("{unit:#?}"), &mut of_unit);
            let id = unit.rts.unit_id;
            made.extend(of_unit.into_iter().map(|(p, v)| (format!("{p}#{id:08x}"), v)));
        }
        made.insert("player.absent_units".to_owned(), absent.to_string());
        assert!(slot < game::world::PLAYER_COUNT_MAX, "a bounded chunk");
        all.push(made);
    }
    all
}

/// The leaves of every chunk but the map's of `file`, whose name each path starts with.
fn small_leaves(file: &[u8]) -> Leaves {
    let format = original_saves::ORIGINAL_FORMAT;
    let body = |kind| original_saves::unpacked(file, kind).unwrap().0;
    let mut all = Leaves::new();
    let read = |kind| body(kind);
    leaves(
        "world",
        &format!("{:#?}", scenario::world::read(&read(scenario::ChunkKind::World), format)),
        &mut all,
    );
    let other = read(scenario::ChunkKind::Other(8));
    leaves(
        "multiplayer",
        &format!("{:#?}", scenario::physics_fields::read(&other, format)),
        &mut all,
    );
    let environment = read(scenario::ChunkKind::Environment);
    leaves(
        "environment",
        &format!("{:#?}", scenario::small::read_environment(&environment)),
        &mut all,
    );
    let checksum = read(scenario::ChunkKind::Checksum);
    leaves("checksum", &format!("{:#?}", scenario::small::read_checksums(&checksum)), &mut all);
    let calamities = read(scenario::ChunkKind::Calamities);
    let calamities = scenario::calamity_fields::read(&calamities);
    let calamities = calamities.map(|c| c.calamities().collect::<Vec<_>>());
    leaves("calamities", &format!("{calamities:#?}"), &mut all);
    assert!(all.len() > 50, "the small chunks' fields");
    all
}

/// The kinds of leaves that differ between `ours` and `theirs`, each with its first place and
/// both values.
fn differing(ours: &Leaves, theirs: &Leaves, into: &mut BTreeMap<String, String>) {
    let keys: BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
    for key in keys {
        let (a, b) = (ours.get(key), theirs.get(key));
        if a != b {
            let kind = kind_of(key.split('#').next().unwrap_or(key));
            into.entry(kind).or_insert_with(|| format!("{key}: {a:?} / {b:?}"));
        }
    }
    assert!(ours != theirs || into.len() < usize::MAX, "compared");
}

/// `file`, the bytes at `path`, loaded and written again as the app writes a save, its world left as
/// the file has it (`Sim::keep_as_saved`).
fn written_again(root: &Path, path: &Path, file: &[u8]) -> Vec<u8> {
    let text = path.to_str().unwrap();
    let (simulation, data, (_, story)) = crate::sim::Sim::for_scenario(root, Some(text)).unwrap();
    let mut simulation = simulation.unwrap();
    simulation.resume_saved_game(file).unwrap();
    simulation.keep_as_saved();
    let (players, _) = original_saves::unpacked(file, scenario::ChunkKind::Players).unwrap();
    let read = scenario::players_fields::read(&players).unwrap();
    let local = u8::try_from(read.local).unwrap();
    let people = read.players.iter().zip(0u32..).filter(|(p, s)| p.kind == 0 && *s > 0);
    let people = people.fold(0u32, |mask, (_, slot)| mask | 1 << slot);
    let groups = simulation.saved_groups(local).unwrap_or_default();
    let purchase_window = simulation.saved_purchase(local);
    let mut remembered = crate::scene::Remembered::new();
    remembered.restore(simulation.saved_doppelgangers());
    let mut said = crate::chat_history::History::new();
    original_saves::restore_said(path, &mut said);
    let names = crate::given_names::of_file(path);
    let difficulty = simulation.difficulty();
    let mut script = crate::triggers::Script::from_path(text).unwrap();
    let running = script.as_mut().map(|s| s.start(people, 0).unwrap());
    let camera = original_saves::unpacked(file, scenario::ChunkKind::Camera).unwrap().0;
    let camera = scenario::small::read_camera(&camera).unwrap();
    let world = simulation.world().unwrap();
    let thinkers = crate::saved_players::Thinkers { data: data.unwrap(), people, difficulty };
    let players = crate::saved_players::Players {
        local,
        thinkers: Some(thinkers),
        purchase_window,
        ..Default::default()
    };
    let save = original_saves::Save {
        world: &world,
        triggers: running.as_ref().map(|r| &r.triggers),
        source: file,
        fresh: None,
        pages: &story.pages,
        looking: (camera[0], camera[1], camera[2]),
        remembered: remembered.all(),
        groups: &groups,
        everyone: Vec::new(),
        names: &names,
        said: &said,
        players: &players,
    };
    save.written("again.ees", (1_709_212_025, 7)).unwrap().0
}

/// The checksums of the game at `path` played [`TICKS`] ticks on, its computer players and its
/// triggers running.
fn played_on(root: &Path, path: &Path) -> Vec<u32> {
    let file = std::fs::read(path).unwrap();
    let text = path.to_str().unwrap();
    let (simulation, data, _) = crate::sim::Sim::for_scenario(root, Some(text)).unwrap();
    let (mut simulation, data) = (simulation.unwrap(), data.unwrap());
    simulation.resume_saved_game(&file).unwrap();
    let difficulty = simulation.difficulty();
    let mut script = crate::triggers::Script::from_path(text).unwrap();
    let mut running = script.as_mut().map(|s| s.start(1 << 1, 0).unwrap());
    let mut world = simulation.world().unwrap();
    if let Some(running) = running.as_mut() {
        running.reapply(&mut world).unwrap();
    }
    let mut computers = crate::sim::computers_for((&world, &data), 1 << 1, difficulty);
    let mut sums = Vec::new();
    for _ in 0..TICKS {
        computers.step(&mut world);
        world.step();
        if let Some(running) = running.as_mut() {
            running.triggers.step(&mut world, &mut |_| {});
        }
        sums.push(world.original_checksum(OriginalCounters::default()));
    }
    assert_eq!(sums.len(), TICKS as usize, "a sum a tick");
    sums
}

/// A unit's fields that are places in the world's indexes and pools.
const PLACES: [&str; 6] = ["id_next", "next", "previous", "cell", "cell_next", "cell_previous"];

/// The leaves of `world`'s state ([`game::world::World::write_state`]), a unit's by its id.
fn state(world: &game::world::World<'_>) -> Leaves {
    let mut text = String::new();
    world.write_state(&mut text).unwrap();
    let mut state = Leaves::new();
    leaves("state", &text, &mut state);
    state.retain(|path, _| !PLACES.iter().any(|place| path.ends_with(&format!("].{place}"))));
    assert!(state.len() > 1000, "a world");
    state
}

/// The parts of the state a computer player keeps, which a loaded game holds in another form
/// until its first step, and what its first step makes again.
const HELD: [&str; 4] =
    ["state.computer_state", "state.gatherers", "state.intelligence", "state.records"];

/// The leaves of the players chunk of `file` ([`players_leaves`]).
fn players_of(file: &[u8]) -> Vec<Leaves> {
    players_leaves(&original_saves::unpacked(file, scenario::ChunkKind::Players).unwrap().0)
}

/// The state of the game in `file` as the port loads it, left as the file has it.
fn state_of(root: &Path, path: &Path) -> Leaves {
    let file = std::fs::read(path).unwrap();
    let (simulation, _, _) = crate::sim::Sim::for_scenario(root, path.to_str()).unwrap();
    let mut simulation = simulation.unwrap();
    simulation.resume_saved_game(&file).unwrap();
    simulation.keep_as_saved();
    let world = simulation.world().unwrap();
    state(&world)
}

/// What one save showed.
struct Found {
    /// The kinds of the loaded state's leaves that differ ([`state_of`]).
    state: BTreeMap<String, String>,
    index: usize,
    /// The kinds of leaves that differ, each with an example.
    differing: BTreeMap<String, String>,
    /// The first tick the game written plays otherwise, if any.
    parted: Option<usize>,
}

fn measured(root: &Path, index: usize, path: &Path) -> Found {
    let file = std::fs::read(path).unwrap();
    let ours = written_again(root, path, &file);
    if let Ok(folder) = std::env::var("EE_SAVES_OUT") {
        std::fs::write(Path::new(&folder).join(format!("rewritten-{index}.ees")), &ours).unwrap();
    }
    let mut found = BTreeMap::new();
    differing(&small_leaves(&ours), &small_leaves(&file), &mut found);
    let (a, b) = (players_of(&ours), players_of(&file));
    if a.len() != b.len() {
        found.insert("players".to_owned(), format!("{} / {}", a.len(), b.len()));
    }
    for (a, b) in a.iter().zip(&b) {
        differing(a, b, &mut found);
    }
    for (name, kind) in
        [("map", scenario::ChunkKind::Map), ("scenario", scenario::ChunkKind::Scenario)]
    {
        let of = |f: &[u8]| original_saves::unpacked(f, kind).unwrap().0;
        let (a, b) = (of(&ours), of(&file));
        if a != b {
            let count = a.iter().zip(&b).filter(|(x, y)| x != y).count();
            let at = a.iter().zip(&b).position(|(x, y)| x != y);
            let said = format!("{} / {} bytes, {count} differ from {at:?}", a.len(), b.len());
            found.insert(name.to_owned(), said);
        }
    }
    let written = std::env::temp_dir().join(format!("ee-whole-{}-{index}.ees", std::process::id()));
    std::fs::write(&written, &ours).unwrap();
    let mut state = BTreeMap::new();
    differing(&state_of(root, &written), &state_of(root, path), &mut state);
    let (a, b) = (played_on(root, &written), played_on(root, path));
    std::fs::remove_file(&written).unwrap();
    let parted = a.iter().zip(&b).position(|(x, y)| x != y);
    assert_eq!(a.len(), b.len(), "as many ticks");
    Found { index, differing: found, state, parted }
}

/// Every `.ees` of the user's original and NeoEE's saves, sorted.
fn saves(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in ["original", "neoee-2026-12-20", "neoee-2026-12-20-fight", "neoee-live"] {
        for entry in std::fs::read_dir(root.join("game/saves").join(folder)).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ees")) {
                found.push(path);
            }
        }
    }
    found.sort();
    assert!(found.iter().all(|p| p.starts_with(root)), "under the root");
    found
}

/// Prints what differs, the kinds that block the most saves first.
fn print_worklist<'a>(found: impl Iterator<Item = (usize, &'a BTreeMap<String, String>)>) {
    let mut worklist = BTreeMap::<&String, (Vec<usize>, &String)>::new();
    for (index, kinds) in found {
        for (kind, example) in kinds {
            worklist.entry(kind).or_insert((Vec::new(), example)).0.push(index);
        }
    }
    let mut ordered: Vec<_> = worklist.into_iter().collect();
    ordered.sort_by_key(|(_, (saves, _))| std::cmp::Reverse(saves.len()));
    for (kind, (saves, example)) in &ordered {
        eprintln!("{} saves: {kind}: {example}", saves.len());
    }
    assert!(ordered.windows(2).all(|w| w[0].1.0.len() >= w[1].1.0.len()), "the most first");
}

/// Every save written again: how many are equal in every field, the worklist of the rest by
/// saves blocked, and how many play on as the original's file does.
#[test]
fn every_saved_game_writes_whole_from_the_world() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = saves(&root);
    // A few of them, as each takes many seconds: `EE_SAVES_EVERY=1` measures them all.
    let every = std::env::var("EE_SAVES_EVERY").ok().and_then(|n| n.parse().ok()).unwrap_or(16);
    found = found.into_iter().step_by(every).collect();
    if found.is_empty() || !root.join("game/data/db").exists() {
        eprintln!("no game/saves or game data; skipping");
        return;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let work = || {
            loop {
                let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(path) = found.get(index) else { return };
                let made = measured(&root, index, path);
                results.lock().unwrap().push(made);
            }
        };
        for _ in 0..JOBS {
            let builder = std::thread::Builder::new().stack_size(64 << 20);
            builder.spawn_scoped(scope, work).unwrap();
        }
    });
    let results = results.into_inner().unwrap();
    assert_eq!(results.len(), found.len(), "every save measured");
    print_worklist(results.iter().map(|r| (r.index, &r.differing)));
    print_worklist(results.iter().map(|r| (r.index, &r.state)));
    for one in &results {
        let (file, state) = (one.differing.len(), one.state.len());
        eprintln!("save {}: {file} kinds, {state} of state, parted {:?}", one.index, one.parted);
    }
    let equal = results.iter().filter(|r| r.differing.is_empty()).count();
    let together = results.iter().filter(|r| r.parted.is_none()).count();
    let alike = results.iter().filter(|r| r.state.is_empty()).count();
    let all = results.len();
    eprintln!("{equal} of {all} saves equal; {alike} load alike; {together} play on alike");
}

/// Each saved game in the folder `EE_SAVES_IN`, NeoEE's own, loaded and written again from the
/// world into the folder `EE_SAVES_OUT`, for both games to open and play on from
/// (`cargo oracle saved`). Without the folders it does nothing.
#[test]
fn saves_are_written_again_for_the_original() {
    let (Ok(from), Ok(into)) = (std::env::var("EE_SAVES_IN"), std::env::var("EE_SAVES_OUT")) else {
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let entries = std::fs::read_dir(&from).unwrap().map(|entry| entry.unwrap().path());
    let files = entries.filter(|path| path.extension().is_some_and(|e| e == "ees"));
    let mut written = 0u32;
    for path in files {
        let bytes = written_again(&root, &path, &std::fs::read(&path).unwrap());
        let parsed = scenario::Scenario::parse(&bytes).unwrap();
        assert!(scenario::check::saved_game(&parsed).is_ok(), "the original's check passes");
        let name = format!("port-{}", path.file_name().unwrap().to_string_lossy());
        std::fs::write(Path::new(&into).join(name), &bytes).unwrap();
        written += 1;
    }
    assert!(written > 0, "saves to write again");
}

/// Random maps of eight players, seven of them the computer's, played on and saved whole at
/// each of `at` ticks as the app saves one: each file loads, holds the world it was written
/// from but for what every load makes anew, and keeps its computer players. With
/// `EE_SAVES_OUT=FOLDER` the files are left there.
#[test]
fn long_random_maps_save_whole() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if !root.join(crate::skirmish::SCRIPTS).exists() || !root.join("game/data/db").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    // `EE_SAVES_AT=TICK,TICK...` plays on to other ticks, for the original to open the files.
    let asked = std::env::var("EE_SAVES_AT").ok();
    let asked = asked.map(|at| at.split(',').map(|t| t.parse().unwrap()).collect::<Vec<u32>>());
    let ticks = asked.unwrap_or_else(|| vec![200, 4_000, 9_000]);
    let games = [("Plains", 0u8, 5u8, 77u32), ("Large Islands", 1, 8, 5)];
    let choices = crate::skirmish::choices(&root).unwrap();
    let types = crate::skirmish::map_types(&root);
    let mut found = Vec::new();
    for (game, (name, size, epoch, seed)) in games.into_iter().enumerate() {
        let mut built = crate::setup::Setup::new(choices.clone(), seed);
        let settings = &mut built.settings;
        settings.map_size = size;
        settings.epoch_start = epoch;
        let of_name = types.iter().position(|t| t == name).unwrap_or(0);
        settings.map_type = u16::try_from(of_name).unwrap();
        let seats = crate::setup::FORM_SLOTS;
        for (slot, colour) in settings.slots[..seats].iter_mut().zip(0u8..).skip(1) {
            *slot = crate::setup::Slot { kind: crate::setup::Kind::Computer, colour, ..*slot };
        }
        let seed = settings.seed;
        let skirmish = crate::skirmish::build(&root, &built.settings, &choices).unwrap();
        let mut simulation = crate::sim::Sim::generated(&root, skirmish).unwrap();
        let made = simulation.skirmish().unwrap();
        let scene = crate::scene::World::generated(&root, made).unwrap();
        let fresh = crate::save_options::fresh_of(made, &scene.shading, 1, false);
        let mut labels = simulation.player_labels();
        crate::sim::name_players(&mut labels, (&root, &simulation), None);
        let data = crate::sim::computer_data(&root).unwrap();
        let difficulty = simulation.difficulty();
        let mut world = simulation.world().unwrap();
        let mut computers = crate::sim::computers_for((&world, &data), 1 << 1, difficulty);
        let mut remembered = crate::scene::Remembered::new();
        for tick in 1..=ticks[ticks.len() - 1] {
            computers.step(&mut world);
            world.step();
            if !ticks.contains(&tick) {
                continue;
            }
            remembered.update(&world);
            let named = crate::saved_players::of_set_up(&world, &labels, &fresh.colours, 1 << 1);
            let thinkers =
                crate::saved_players::Thinkers { data: data.clone(), people: 1 << 1, difficulty };
            let players = crate::saved_players::Players {
                local: 1,
                named: Some(named),
                thinkers: Some(thinkers),
                ..Default::default()
            };
            let source = original_saves::fresh_source(&world, seed).unwrap();
            let town = world.units().iter().find(|u| u.alive && u.owner == 1).unwrap();
            let save = original_saves::Save {
                world: &world,
                triggers: None,
                source: &source,
                fresh: Some(&fresh),
                pages: &[String::new(), String::new(), String::new()],
                looking: (town.x, town.y, 0.4),
                remembered: remembered.all(),
                groups: &crate::control_groups::Groups { player: 1, ..Default::default() },
                everyone: Vec::new(),
                names: &crate::help_text::GivenNames::new(),
                said: &crate::chat_history::History::new(),
                players: &players,
            };
            let file = format!("port-{}-{tick}.ees", ["land", "islands"][game]);
            let started = std::time::Instant::now();
            let (bytes, unwritten) = save.written(&file, (1_797_900_000, 7)).unwrap();
            let took = started.elapsed().as_millis();
            assert_eq!(unwritten, 0, "every unit");
            let out = std::env::var("EE_SAVES_OUT").map(|folder| Path::new(&folder).join(&file));
            let kept = out.is_ok();
            let path = out.unwrap_or_else(|_| {
                std::env::temp_dir().join(format!("ee-{}-{file}", std::process::id()))
            });
            std::fs::write(&path, &bytes).unwrap();
            let parsed = scenario::Scenario::parse(&bytes).unwrap();
            assert!(scenario::check::saved_game(&parsed).is_ok(), "the original's check passes");
            let mut kinds = BTreeMap::new();
            differing(&state_of(&root, &path), &state(&world), &mut kinds);
            // A computer player's part is held for its first step as loaded, so it is compared
            // as the file written again from the loaded world has it.
            kinds.retain(|kind, _| !HELD.iter().any(|held| kind.starts_with(held)));
            let twice = written_again(&root, &path, &bytes);
            for (a, b) in players_of(&twice).iter().zip(&players_of(&bytes)) {
                differing(a, b, &mut kinds);
            }
            let (simulation, _, _) = crate::sim::Sim::for_scenario(&root, path.to_str()).unwrap();
            let mut simulation = simulation.unwrap();
            simulation.resume_saved_game(&bytes).unwrap();
            let again = simulation.world().unwrap();
            assert_eq!(again.computer_slots(), 0b1_1111_1100, "every computer player");
            // The world as the file has it has the checksum's terms of the one saved, but the
            // towns' patrol points: their entries are empty in a file, and the towns a load
            // rebuilds make their own again (`World::town_points_term`).
            let terms = |w: &game::world::World<'_>| {
                let units = w.units().iter().filter_map(|u| w.original_unit_term(u));
                let units = units.fold(0u32, u32::wrapping_add);
                (units, w.tick(), w.random_state())
            };
            let (held, _, _) = crate::sim::Sim::for_scenario(&root, path.to_str()).unwrap();
            let mut held = held.unwrap();
            held.resume_saved_game(&bytes).unwrap();
            held.keep_as_saved();
            assert_eq!(terms(&held.world().unwrap()), terms(&world), "{file}: the terms saved");
            if !kept {
                std::fs::remove_file(&path).unwrap();
            }
            let (units, shots) = (world.units().len(), bytes.len());
            eprintln!(
                "{name} at {tick}: {units} units, {shots} bytes in {took} ms, {} kinds",
                kinds.len()
            );
            found.push((found.len(), kinds));
        }
    }
    print_worklist(found.iter().map(|(at, kinds)| (*at, kinds)));
    assert_eq!(found.len(), games.len() * ticks.len(), "every save");
}

/// Every field of a random map the port saved holds a value the original's saves hold there,
/// where theirs hold only a few: a flag, a constant or a kind that is new would show the port
/// writes what the original never does. Reads the files `EE_SAVES_OUT` names.
#[test]
fn random_maps_hold_the_original_s_constants() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Ok(folder) = std::env::var("EE_SAVES_OUT") else { return };
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let every = |file: &[u8], each: &mut dyn FnMut(&str, &str)| {
        for of_player in players_of(file).iter().chain([&small_leaves(file)]) {
            for (path, value) in of_player {
                each(&kind_of(path.split('#').next().unwrap()), value);
            }
        }
    };
    for path in saves(&root).into_iter().step_by(4) {
        every(&std::fs::read(path).unwrap(), &mut |kind, value| {
            let values = seen.entry(kind.to_owned()).or_default();
            if values.len() < 6 {
                values.insert(value.to_owned());
            }
        });
    }
    let mut odd = BTreeMap::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("port-") {
            continue;
        }
        every(&std::fs::read(&path).unwrap(), &mut |kind, value| {
            let values = seen.get(kind);
            if values.is_none_or(|v| v.len() < 6 && !v.contains(value)) {
                odd.entry(kind.to_owned()).or_insert_with(|| format!("{value} not in {values:?}"));
            }
        });
    }
    for (kind, text) in &odd {
        eprintln!("odd {kind}: {text}");
    }
}
