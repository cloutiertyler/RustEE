//! The computer players' economies in the user's original saved games, against what the
//! original's rule wants and against what the port makes of the same games
//! (`notes/computer_players.md` 3.7). The worlds are built as the app builds them
//! (`world_builder::scenario_game`), effects and unit scripts included: without the effects no
//! Settlement becomes a Town Center. Skips without the user's files.

use game::classes::Class;
use game::computer::{Computers, Difficulty};
use game::units::Unit;
use game::world::World;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use world_builder::arena::Arena;
use world_builder::scenario_game::{Choices, ScenarioFile};
use world_builder::tables::{NationFiles, Tables};

/// The synchronized generator of a save is its own; this only fills the choice.
const SEED: u32 = 1;
/// A world passes through several frames by value in a debug build.
const STACK_BYTES: usize = 256 << 20;

/// The folder that holds `game/`.
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The user's games the original saved (`game/saves/original`), sorted, known by index only.
fn original_saves() -> Vec<PathBuf> {
    let original = |bytes: &[u8]| {
        let own =
            bytes.starts_with(&game::save::GAME_MAGIC) || bytes.starts_with(&game::save::MAGIC);
        let Ok(parsed) = scenario::Scenario::parse(bytes) else { return false };
        let kinds: Vec<scenario::ChunkKind> = parsed.chunks().flatten().map(|c| c.kind).collect();
        let needed =
            [scenario::ChunkKind::Map, scenario::ChunkKind::Players, scenario::ChunkKind::World];
        !own && needed.iter().all(|k| kinds.contains(k))
    };
    let saves = fs::read_dir(root().join("game/saves/original")).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = saves.map(|e| e.path()).collect();
    paths.retain(|path| fs::read(path).is_ok_and(|bytes| original(&bytes)));
    paths.sort();
    paths
}

/// Resumes the saved game `bytes` as the app does, and hands `then` its world and the computer
/// players the file seats (hard, as the user's games were).
fn resumed<T>(
    tables: &Tables,
    bytes: &[u8],
    then: &mut dyn FnMut(&mut World<'_>, &mut Computers<'_>, u32) -> T,
) -> T {
    let mut file = ScenarioFile::read(&root(), bytes).unwrap();
    file.resume(bytes).unwrap();
    let mut arena = Arena::new(file.side);
    let nations = NationFiles::of(tables);
    let built = (tables, &mut arena);
    let mut world =
        world_builder::scenario_game::world(built, &file, Choices::plain(SEED)).unwrap();
    let mask = world.computer_slots() & !0b1;
    let mut computers =
        Computers::new(&world, mask, &tables.attributes, tables.roster, Difficulty::Hard);
    computers.set_nations(nations.nations());
    then(&mut world, &mut computers, mask)
}

/// A player's counts on the map: citizens, fishing boats, fighters, finished buildings.
fn counted(world: &World<'_>, classes: &[Class], player: u8) -> [usize; 4] {
    let kind = |u: &Unit| &classes[usize::from(u.class)];
    let owned = || world.units().iter().filter(move |u| u.alive && u.owner == player);
    let building = |u: &Unit| game::units::is_building(kind(u));
    let fights = |u: &&Unit| kind(u).threat_value > 0 && ![6, 22].contains(&kind(u).unit_class);
    [
        owned().filter(|u| kind(u).unit_class == 6).count(),
        owned().filter(|u| kind(u).unit_class == 22).count(),
        owned().filter(|u| !building(u)).filter(fights).count(),
        owned().filter(|u| building(u) && !u.foundation).count(),
    ]
}

/// How many of each class a player holds, by class: foundations apart, past 10,000.
fn held_classes(world: &World<'_>, player: u8) -> std::collections::BTreeMap<u32, u32> {
    let mut held = std::collections::BTreeMap::new();
    for unit in world.units().iter().filter(|u| u.alive && u.owner == player) {
        let key = u32::from(unit.class) + if unit.foundation { 10_000 } else { 0 };
        *held.entry(key).or_default() += 1;
    }
    held
}

/// One line on a player's economy.
fn economy(world: &World<'_>, tables: &Tables, player: u8) -> String {
    let slot = world.player(player).unwrap();
    format!(
        "epoch {}, population {}, counts {:?}, stock {:?}",
        slot.epoch,
        world.population_used(player),
        counted(world, &tables.classes, player),
        &slot.stockpile[2..]
    )
}

/// Each of the user's original saved games, for what its computer players' economies stand at
/// (`notes/computer_players.md` 3.7): the citizens each has against those the original's rule
/// wants for the population target its people's populations give (0042f7a5, 0048eddb). Past
/// two hours most of them, though fighting kills citizens, stand within a fifth of that number,
/// so the rule as the port computes it is the one the original's economies grew by.
#[test]
fn the_originals_computers_hold_the_citizens_their_target_wants() {
    let paths = original_saves();
    if paths.is_empty() {
        return;
    }
    let tables = Tables::load(&root(), 1.0).unwrap();
    let (mut near, mut grown) = (0u32, 0u32);
    for (at, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        resumed(&tables, &bytes, &mut |world, computers, mask| {
            let mut text = format!("save {at}: minute {}", world.now_milliseconds() / 60_000);
            let players: Vec<u8> =
                (1..world.player_count()).filter(|p| world.population_used(*p) > 0).collect();
            for &p in &players {
                let who = if mask >> p & 1 == 1 { "computer" } else { "person" };
                write!(text, "\n  {who} {p}: {}", economy(world, &tables, p)).unwrap();
            }
            // Long enough for each computer player to have thought, and so set its target.
            for _ in 0..100 {
                world.step_with(&mut |w| computers.step(w));
            }
            for &p in &players {
                if let Some(outlook) = computers.outlook(world, p) {
                    write!(text, "\n  {p}: {outlook:?}").unwrap();
                    let late = world.now_milliseconds() >= 120 * 60_000;
                    let off = outlook.citizens.abs_diff(outlook.wanted);
                    grown += u32::from(late);
                    near += u32::from(late && 5 * off <= outlook.wanted);
                }
            }
            eprintln!("{text}");
        });
    }
    eprintln!("{near} of {grown} computer players past two hours within a fifth");
    assert!(2 * near > grown || grown == 0, "{near} of {grown} near the rule's number");
}

/// The first thinks after a load: a game the original saved, resumed and played by the port with
/// its computer players for [`BEFORE_TICKS`], then saved in the port's own format; the same file
/// resumed again into a fresh world, that save loaded over it, and both worlds played on for
/// [`AFTER_TICKS`] with their computer players. The unsaved world first works out again what a
/// load works out afresh by design (`game::save::rebuild_derived`: among it each computer
/// player's centers and forests at its next think). At the load the two must then be one in
/// every part of the digest but those a load changes by design: the paths and the units when a
/// search waited, which a load asks for again (`World::reissue_paths`), and past 2^24 ms the
/// clock, whose whole milliseconds a file rebuilds from its `f32` (`rts_engine::time::Clock`).
/// Then every tick the world's checksum (which holds the computer players' state), the
/// original's checksum and the generator must agree, unless one of those differences stood.
/// `EE_SAVES` picks the saves by index (`26,46,49` by default).
#[test]
fn computer_players_think_alike_after_a_load() {
    let paths = original_saves();
    if paths.is_empty() {
        return;
    }
    let tables = Tables::load(&root(), 1.0).unwrap();
    let picked = std::env::var("EE_SAVES").unwrap_or_else(|_| "26,46,49".into());
    let counters = game::parity::OriginalCounters::default();
    let state = |world: &World<'_>| {
        (world.checksum(), world.original_checksum(counters), world.random_state())
    };
    let play = |at: usize| {
        let bytes = fs::read(&paths[at]).unwrap();
        let mut saved = Vec::new();
        let mut waiting = 0usize;
        let mut at_save = None;
        let mut digest = None;
        let mut late = false;
        let unsaved = resumed(&tables, &bytes, &mut |world, computers, _| {
            for _ in 0..BEFORE_TICKS {
                world.step_with(&mut |w| computers.step(w));
            }
            saved = vec![0u8; 1 << 26];
            let length = game::save::save(world, &mut saved).unwrap();
            saved.truncate(length as usize);
            waiting = world.paths().queue().len();
            game::save::rebuild_derived(world);
            at_save = Some(state(world));
            digest = Some(game::digest::Digest::of(world));
            (0..AFTER_TICKS)
                .map(|_| {
                    world.step_with(&mut |w| computers.step(w));
                    state(world)
                })
                .collect::<Vec<_>>()
        });
        let parted = resumed(&tables, &bytes, &mut |world, computers, _| {
            game::save::load(world, &saved).unwrap();
            let loaded = game::digest::Digest::of(world);
            let before = digest.as_ref().expect("saved");
            let parts: Vec<_> = loaded.differing(before).collect();
            eprintln!("save {at}: at the load {parts:?} differ, {waiting} searches asked again");
            // Past 2^24 ms the file's `f32` clock may hold its whole milliseconds a little
            // below the game's (`rts_engine::time::Clock::at`), as the original's files do.
            late = world.now_milliseconds() >= 1 << 24;
            let by_design = |part: &game::digest::Part| match part {
                game::digest::Part::Paths | game::digest::Part::Units => waiting > 0,
                game::digest::Part::Clock => late,
                _ => false,
            };
            let expected = parts.iter().all(by_design);
            assert!(expected, "save {at}: at the load {parts:?} differ");
            unsaved.iter().position(|sums| {
                world.step_with(&mut |w| computers.step(w));
                state(world) != *sums
            })
        });
        if let Some(tick) = parted {
            eprintln!("save {at}: parts {tick} ticks after the load, {waiting} searches waited");
        }
        assert!(parted.is_none() || waiting > 0 || late, "save {at}: parts at tick {parted:?}");
    };
    std::thread::scope(|scope| {
        for at in picked.split(',').filter_map(|t| t.trim().parse::<usize>().ok()) {
            if at < paths.len() {
                let builder = std::thread::Builder::new().stack_size(STACK_BYTES);
                let play = &play;
                builder.spawn_scoped(scope, move || play(at)).unwrap();
            }
        }
    });
}

/// The ticks [`computer_players_think_alike_after_a_load`] plays before its save: 30 s.
const BEFORE_TICKS: u32 = 600;
/// The ticks it plays after: a minute, past every computer player's first thinks.
const AFTER_TICKS: u32 = 1200;

/// A game the original saved twice and more, resumed at each save and played by the port to the
/// minute of the next, its computer players' economies printed beside the next save's
/// (`notes/computer_players.md` 3.7). The people stand idle, so their populations, which the
/// computer players' targets follow, stay as they were. Long: run by name; `EE_PAIRS` picks
/// the saves by index (`46-47,49-50`).
#[test]
#[ignore = "minutes long: a report, run by name"]
fn a_saved_games_economies_grow_to_the_next_save() {
    let paths = original_saves();
    let pairs = std::env::var("EE_PAIRS").unwrap_or_else(|_| "26-27,46-47,47-48,49-50".into());
    let pair = |text: &str| -> Option<(usize, usize)> {
        let (from, to) = text.split_once('-')?;
        Some((from.parse().ok()?, to.parse().ok()?))
    };
    if paths.is_empty() {
        return;
    }
    let tables = Tables::load(&root(), 1.0).unwrap();
    let play = |from: usize, to: usize| {
        let (first, next) = (fs::read(&paths[from]).unwrap(), fs::read(&paths[to]).unwrap());
        let mut text = format!("== save {from} to {to}");
        let until = resumed(&tables, &next, &mut |world, _, mask| {
            for p in (1..world.player_count()).filter(|p| mask >> p & 1 == 1) {
                write!(text, "\n  next {p} holds {:?}", held_classes(world, p)).unwrap();
                write!(text, "\n  next {p}: {}", economy(world, &tables, p)).unwrap();
                write!(text, "\n  next {p} {}", mined(world, &tables, p)).unwrap();
            }
            world.now_milliseconds()
        });
        resumed(&tables, &first, &mut |world, computers, mask| {
            let seats: Vec<u8> = (1..world.player_count()).filter(|p| mask >> p & 1 == 1).collect();
            for &p in &seats {
                write!(text, "\n  first {p} holds {:?}", held_classes(world, p)).unwrap();
                write!(text, "\n  first {p} {}", mined(world, &tables, p)).unwrap();
            }
            let (mut minute, mut sequence) = (u32::MAX, 0u32);
            while world.now_milliseconds() <= until {
                world.send_local_inputs(1, &mut sequence);
                world.step_with(&mut |w| computers.step(w));
                if world.now_milliseconds() / 60_000 == minute {
                    continue;
                }
                minute = world.now_milliseconds() / 60_000;
                for &p in &seats {
                    let Some(o) = computers.outlook(world, p) else { continue };
                    write!(text, "\n{from}: {minute} p{p} {} {o:?}", economy(world, &tables, p))
                        .unwrap();
                    write!(text, "\n  {minute} {p} {}", mined(world, &tables, p)).unwrap();
                }
            }
            for &p in &seats {
                write!(text, "\n  port {p} holds {:?}", held_classes(world, p)).unwrap();
            }
        });
        eprintln!("{text}");
    };
    std::thread::scope(|scope| {
        for (from, to) in pairs.split(',').filter_map(pair) {
            if from.max(to) < paths.len() {
                let builder = std::thread::Builder::new().stack_size(STACK_BYTES);
                builder
                    .spawn_scoped(scope, {
                        let play = &play;
                        move || play(from, to)
                    })
                    .unwrap();
            }
        }
    });
}

/// Where `player`'s citizens gather stone, gold and iron: each site with how many are on their
/// way to it or at it, and how many of those move or work.
fn mined(world: &World<'_>, tables: &Tables, player: u8) -> String {
    let mut sites = std::collections::BTreeMap::<(i32, u32), (u32, (u32, u32), [u32; 3])>::new();
    for unit in world.units().iter().filter(|u| u.alive && u.owner == player) {
        let game::behavior::Target::Gather { resource: Some(id), .. } = unit.order_goal().target
        else {
            continue;
        };
        let Some(site) = world.unit(id) else { continue };
        let kind = tables.classes[usize::from(site.class)].resource_type;
        if (4..=6).contains(&kind) {
            let entry = sites.entry((kind, id)).or_insert((0, site.tile(), [0; 3]));
            entry.0 += 1;
            let free = entry.2.iter_mut().find(|a| **a == 0 || **a == u32::from(unit.action));
            if let Some(action) = free {
                *action = u32::from(unit.action);
            }
        }
    }
    format!("mined {sites:?}")
}
