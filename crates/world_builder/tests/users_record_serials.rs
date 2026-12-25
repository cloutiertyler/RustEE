//! The serials of the map's records (`game::record_serials`, `game::rectangle_areas`) against the
//! user's files.
//!
//! A game NeoEE loaded and saved again names forests and choke points by serial in its attack
//! groups' locations, which checks the port's numbering of a file's records. The
//! campaigns' scenarios give their AI effects areas: each with a width and a height has its
//! rectangle area. Skips without the user's files.

use scenario::ChunkKind;
use scenario::computer_fields::GroupBase;
use scenario::triggers::Record;
use std::fs;
use std::path::{Path, PathBuf};
use world_builder::arena::Arena;
use world_builder::scenario_game::{Choices, ScenarioFile};
use world_builder::tables::Tables;

/// A world passes through several frames by value in a debug build.
const STACK_BYTES: usize = 256 << 20;
const CHOKE: i32 = 2;
const FOREST: i32 = 3;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The files with `extension` right in `folder`, sorted.
fn files(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let listed = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut found: Vec<PathBuf> = listed
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)))
        .collect();
    found.sort();
    found
}

fn unpacked(file: &[u8], kind: ChunkKind) -> (Vec<u8>, (u32, u32)) {
    let parsed = scenario::Scenario::parse(file).unwrap();
    let chunk = parsed.chunks().map(Result::unwrap).find(|c| c.kind == kind).unwrap();
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).unwrap();
    (body, (chunk.major, chunk.minor))
}

fn on_a_big_stack(run: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        let builder = std::thread::Builder::new().stack_size(STACK_BYTES);
        builder.spawn_scoped(scope, run).unwrap().join().unwrap();
    });
}

/// Every location of a save's attack groups and listed tasks.
fn locations(players: &[u8]) -> Vec<GroupBase> {
    let read = scenario::players_fields::read(players).unwrap();
    let mut bases = Vec::new();
    for computer in read.players.iter().filter_map(|player| player.computer) {
        bases.extend(computer.combat.tasks.iter().map(|task| task.base));
        for group in computer.combat.groups.iter() {
            bases.push(group.task.base);
            for sub in group.subgroups.iter() {
                bases.extend(sub.common.bases);
                bases.push(sub.common.task.base);
                bases.extend(sub.land.iter().flat_map(|land| land.bases));
            }
        }
    }
    bases
}

/// The saved games NeoEE wrote of a game it had loaded, each with the file it loaded, the port's
/// own written for it (`game/saves/for-neoee`). `RECORD_SERIALS_GAME` names another folder that
/// holds the two in place of `game`.
fn resumed() -> Vec<(PathBuf, PathBuf)> {
    let game = std::env::var_os("RECORD_SERIALS_GAME");
    let game = game.map_or_else(|| root().join("game"), PathBuf::from);
    let written = game.join("neoee-lab/saves/from-neoee");
    let loaded = files(&game.join("saves/for-neoee"), "ees").into_iter();
    let pairs = loaded.map(|loaded| {
        let name = format!("{}-neo.ees", loaded.file_stem().unwrap().to_string_lossy());
        (loaded, written.join(name))
    });
    pairs.filter(|(_, saved)| saved.exists()).collect()
}

/// A game NeoEE loaded and saved again names its choke points and forests by the serials the
/// load gave them, so each is the port's of the record at the location's tile in the file loaded.
/// They come after the areas, the hills, each player's towns and herds and the path areas, and
/// so check the count of all of those.
#[test]
fn a_loaded_game_s_serials_are_the_port_s() {
    let pairs = resumed();
    if pairs.is_empty() || !root().join("game/data/db").exists() {
        eprintln!("no saved games of NeoEE's or no game data; skipping");
        return;
    }
    on_a_big_stack(|| {
        let tables = Tables::load(&root(), 1.0).unwrap();
        let mut checked = 0u32;
        for (loaded, saved) in &pairs {
            let bytes = fs::read(loaded).unwrap();
            let mut file = ScenarioFile::read(&root(), &bytes).unwrap();
            file.resume(&bytes).unwrap();
            let mut arena = Arena::new(file.side);
            let choices = Choices { as_saved: true, ..Choices::plain(1) };
            let world =
                world_builder::scenario_game::world((&tables, &mut arena), &file, choices).unwrap();
            let chokes = world.serial_before_rectangles() - u32::from(world.choke_points().count());
            let forests = chokes - u32::from(world.forests().count());
            let players = unpacked(&fs::read(saved).unwrap(), ChunkKind::Players).0;
            for base in locations(&players).iter().filter(|base| base.word != 0) {
                let [x, y] = base.tile.map(|at| u32::try_from(at).unwrap_or(0));
                let (before, id) = match base.signed {
                    FOREST => (forests, world.forest_at((x, y)).unwrap_or(0)),
                    CHOKE => (chokes, world.choke_point_at((x, y))),
                    _ => continue,
                };
                assert_ne!(id, 0, "{}: a record at ({x}, {y})", saved.display());
                assert_eq!(base.word, before + u32::from(id), "{}", saved.display());
                checked += 1;
            }
        }
        eprintln!("{checked} serials of {} games agree", pairs.len());
    });
}

#[test]
fn every_area_of_an_ai_effect_with_a_size_has_a_rectangle() {
    if !root().join("game/data/db").exists() {
        eprintln!("no game data; skipping");
        return;
    }
    on_a_big_stack(|| {
        let tables = Tables::load(&root(), 1.0).unwrap();
        let campaigns = fs::read_dir(root().join("game/campaigns")).into_iter().flatten().flatten();
        let mut folders: Vec<PathBuf> = campaigns.map(|e| e.path().join("scenarios")).collect();
        folders.sort();
        for path in folders.iter().flat_map(|folder| files(folder, "scn")) {
            let bytes = fs::read(&path).unwrap();
            let (body, (major, minor)) = unpacked(&bytes, ChunkKind::Scenario);
            let (mut areas, mut asked) = (Vec::new(), Vec::new());
            scenario::triggers::read(&body, major, minor, &mut |record| match record {
                Record::Area(area) => areas.push((
                    area.id,
                    area.x_max > area.x_min && area.y_max > area.y_min,
                    area.anchor_x >= 0.0 && area.anchor_y >= 0.0,
                )),
                Record::Effect(effect) if effect.words.category == 6 && effect.ai_kind <= 2 => {
                    asked.push((effect.ai_kind, effect.ai_area));
                }
                _ => {}
            })
            .unwrap();
            let file = ScenarioFile::read(&root(), &bytes).unwrap();
            let mut arena = Arena::new(file.side);
            let world = world_builder::scenario_game::world(
                (&tables, &mut arena),
                &file,
                Choices::plain(1),
            )
            .unwrap();
            let made = world.rectangle_areas();
            let sized = areas.iter().filter(|area| area.1).count();
            assert_eq!(usize::from(made.count()), sized, "a record for each with a size");
            let mut kinds = [0u32; 3];
            for (kind, area) in &asked {
                let Some((id, has_size, anchored)) = areas.get((*area as usize).wrapping_sub(1))
                else {
                    continue;
                };
                if !anchored {
                    continue;
                }
                assert_eq!(made.of_scenario_area(*id).is_some(), *has_size, "area {area}");
                kinds[*kind as usize] += u32::from(*has_size);
            }
            if kinds != [0; 3] {
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                eprintln!("SCENARIO {name}: {} records, effects by kind {kinds:?}", made.count());
            }
        }
    });
}
